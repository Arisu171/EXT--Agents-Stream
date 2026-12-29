use crate::diff::to_lf;
use crate::review::name;
use crate::rules::{Rules, Text};
use crate::store::{Snapshot, Store, fingerprint, is_under, path_key};
use anyhow::{Context, Result, bail};
use notify::event::{EventKind, ModifyKind, RenameMode};
use notify::{RecursiveMode, Watcher};
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(100);
const READ_DELAY: Duration = Duration::from_millis(200);
const DELETE_SETTLE: Duration = Duration::from_millis(1000);
const GIT_POLL: Duration = Duration::from_millis(500);
const MAX_READ_ATTEMPTS: u8 = 5;

/// The extension's burst detection defaults: this many writes in the window are held back, because they may
/// be a git operation that is recognised a moment later.
const BURST_WINDOW: Duration = Duration::from_millis(300);
const BURST_THRESHOLD: usize = 8;
const BURST_HOLD: Duration = Duration::from_millis(2000);
const GIT_WRITES_LAST: Duration = Duration::from_millis(5000);

pub enum WatchEvent {
    Ready,
    Changed,
    BranchChanged(usize),
    Failed(String),
}

enum Baseline {
    Content(String),
    Skipped,
}

struct Due {
    path: PathBuf,
    at: Instant,
    created: bool,
    attempts: u8,
}

/// Summary: A running watcher. Dropping it stops the thread.
pub struct Watching {
    pub events: Receiver<WatchEvent>,
    _alive: Arc<()>,
}

/// Summary: Records every edit below a folder as pending until the returned value is dropped.
/// Output: `Ready` is sent once the baseline is complete; edits made before that may be missed.
/// Notice: Each process watches on its own. The shared store makes them agree, see `Entry::known`.
pub fn spawn(root: PathBuf, rules: Rules, store: Arc<Store>) -> Watching {
    let (events, receiver) = mpsc::channel();
    let alive = Arc::new(());
    let is_wanted = Arc::downgrade(&alive);
    std::thread::spawn(move || {
        if let Err(err) = run(root, rules, store, &events, &is_wanted) {
            let _ = events.send(WatchEvent::Failed(format!("{err:#}")));
        }
    });
    Watching { events: receiver, _alive: alive }
}

struct Watch<'a> {
    root: PathBuf,
    rules: Rules,
    store: Arc<Store>,
    events: &'a Sender<WatchEvent>,
    baseline: HashMap<String, Baseline>,
    due: HashMap<String, Due>,
    recent: VecDeque<Instant>,
    /// Repositories that git is rewriting, and until when their writes are not edits.
    git_writes: Vec<(PathBuf, Instant)>,
}

fn run(
    root: PathBuf,
    rules: Rules,
    store: Arc<Store>,
    events: &Sender<WatchEvent>,
    is_wanted: &Weak<()>,
) -> Result<()> {
    if root.parent().is_none() || std::env::home_dir().is_some_and(|home| path_key(&home) == path_key(&root)) {
        bail!("this folder is too broad, choose a project folder");
    }
    let (sender, changes) = mpsc::channel();
    let mut watcher = notify::recommended_watcher(move |event| {
        let _ = sender.send(event);
    })?;
    watcher.watch(&root, RecursiveMode::Recursive).with_context(|| format!("cannot watch {}", root.display()))?;

    let mut watch = Watch {
        root,
        rules,
        store,
        events,
        baseline: HashMap::new(),
        due: HashMap::new(),
        recent: VecDeque::new(),
        git_writes: Vec::new(),
    };
    watch.scan();
    let around = watch.root.ancestors().find(|folder| folder.join(".git").exists()).map(Path::to_owned);
    let repos: BTreeSet<PathBuf> = around.into_iter().chain(watch.rules.repos.clone()).collect();
    let mut repos: Vec<GitState> = repos.iter().filter_map(|repo| GitState::read(repo)).collect();
    for git in &repos {
        if git.head_changed_since_last_run(&watch.store) {
            watch.clear_pending(&git.root)?;
        }
    }
    watch.drop_stale_pending()?;
    events.send(WatchEvent::Ready)?;
    let _ = watch.store.forget_reviewed();

    let mut next_git_poll = Instant::now();
    while is_wanted.strong_count() > 0 {
        match changes.recv_timeout(POLL) {
            Ok(Ok(event)) => watch.collect(event),
            Ok(Err(_)) => watch.rescan(),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
        if Instant::now() >= next_git_poll {
            next_git_poll = Instant::now() + GIT_POLL;
            for git in &mut repos {
                watch.follow_git(git)?;
            }
        }
        watch.process_due()?;
    }
    Ok(())
}

impl Watch<'_> {
    fn collect(&mut self, event: notify::Event) {
        if event.need_rescan() {
            self.rescan();
            return;
        }
        let created = matches!(
            event.kind,
            EventKind::Create(_) | EventKind::Modify(ModifyKind::Name(RenameMode::To | RenameMode::Any))
        );
        if matches!(event.kind, EventKind::Access(_)) {
            return;
        }
        for path in event.paths {
            self.schedule(path, created);
        }
    }

    fn schedule(&mut self, path: PathBuf, created: bool) {
        if self.rules.is_excluded(&path, false) {
            return;
        }
        if name(&path) == ".gitignore" {
            self.rules.forget_ignore_files();
            self.scan();
        }
        let now = Instant::now();
        let key = path_key(&path);
        if let Some(due) = self.due.get_mut(&key) {
            due.created |= created;
            return;
        }
        self.recent.push_back(now);
        while self.recent.front().is_some_and(|at| now.duration_since(*at) > BURST_WINDOW) {
            self.recent.pop_front();
        }
        let is_burst = self.recent.len() >= BURST_THRESHOLD;
        let delay = if is_burst { BURST_HOLD } else { READ_DELAY };
        self.due.insert(key, Due { path, at: now + delay, created, attempts: 0 });
        if is_burst {
            self.due.values_mut().for_each(|due| due.at = due.at.max(now + delay));
        }
    }

    /// Summary: Takes every watched file without a baseline as it is now.
    fn scan(&mut self) {
        let root = self.root.clone();
        let files = self.rules.files_below(&root);
        let missing: Vec<&PathBuf> = files.iter().filter(|f| !self.baseline.contains_key(&path_key(f))).collect();
        let workers = std::thread::available_parallelism().map_or(4, usize::from).min(8);
        let rules = &self.rules;
        let found: Vec<(String, Baseline)> = std::thread::scope(|scope| {
            let chunks = missing.chunks(missing.len().div_ceil(workers).max(1));
            let threads: Vec<_> = chunks
                .map(|chunk| {
                    scope.spawn(move || {
                        let read = |path: &&PathBuf| match rules.read(path).ok()? {
                            Text::Content(text) => Some((path_key(path), Baseline::Content(text))),
                            Text::TooLarge => Some((path_key(path), Baseline::Skipped)),
                            Text::Binary => None,
                        };
                        chunk.iter().filter_map(read).collect::<Vec<_>>()
                    })
                })
                .collect();
            threads.into_iter().flat_map(|thread| thread.join().unwrap_or_default()).collect()
        });
        self.baseline.extend(found);
    }

    /// Notice: Runs after the system dropped events, so every file is compared with its baseline again.
    fn rescan(&mut self) {
        let root = self.root.clone();
        for path in self.rules.files_below(&root) {
            let created = !self.baseline.contains_key(&path_key(&path));
            self.schedule(path, created);
        }
    }

    fn drop_stale_pending(&mut self) -> Result<()> {
        let is_stale = |path: &Path, snapshot: &Snapshot| {
            let is_same = |text: String| snapshot.existed && to_lf(&text) == to_lf(&snapshot.content);
            !path.exists() || fs::read_to_string(path).is_ok_and(is_same)
        };
        let mut pending = self.store.lock()?.pending_under(&self.root);
        pending.retain(|(path, snapshot)| is_stale(path, snapshot));
        if pending.is_empty() {
            return Ok(());
        }
        let locked = self.store.lock()?;
        for (path, _) in pending {
            let mut entry = locked.get(&path);
            if entry.pending.as_ref().is_some_and(|snapshot| is_stale(&path, snapshot)) {
                entry.pending = None;
                locked.put(&entry)?;
            }
        }
        Ok(())
    }

    fn clear_pending(&mut self, repo: &Path) -> Result<usize> {
        let locked = self.store.lock()?;
        let mut pending = locked.pending_under(&self.root);
        pending.retain(|(path, _)| is_under(path, repo));
        for (path, _) in &pending {
            let mut entry = locked.get(path);
            entry.pending = None;
            locked.put(&entry)?;
        }
        Ok(pending.len())
    }

    fn follow_git(&mut self, git: &mut GitState) -> Result<()> {
        let (switched, rewritten) = git.poll();
        if switched || rewritten {
            let key = path_key(&git.root);
            self.git_writes.push((git.root.clone(), Instant::now() + GIT_WRITES_LAST));
            self.due.retain(|path, _| !is_under(Path::new(path), Path::new(&key)));
            self.baseline.retain(|path, _| !is_under(Path::new(path), Path::new(&key)));
            self.scan();
        }
        if switched {
            git.remember_head(&self.store);
            let cleared = self.clear_pending(&git.root)?;
            self.events.send(WatchEvent::BranchChanged(cleared))?;
        }
        Ok(())
    }

    fn process_due(&mut self) -> Result<()> {
        let now = Instant::now();
        let ready: Vec<String> = self.due.iter().filter(|(_, due)| due.at <= now).map(|(key, _)| key.clone()).collect();
        for key in ready {
            if let Some(due) = self.due.remove(&key) {
                self.process(due)?;
            }
        }
        Ok(())
    }

    fn process(&mut self, due: Due) -> Result<()> {
        let retry = |watch: &mut Self, due: Due, delay: Duration| {
            let again = Due { at: Instant::now() + delay, attempts: due.attempts + 1, ..due };
            watch.due.entry(path_key(&again.path)).or_insert(again);
        };
        let Ok(metadata) = fs::symlink_metadata(&due.path) else {
            if due.attempts == 0 {
                retry(self, due, DELETE_SETTLE);
                return Ok(());
            }
            return self.forget_deleted(&due.path);
        };
        if metadata.is_dir() {
            if due.created {
                for file in self.rules.files_below(&due.path) {
                    self.schedule(file, true);
                }
            }
            return Ok(());
        }
        if !metadata.is_file() || !self.rules.is_text_file(&due.path) {
            return Ok(());
        }
        let content = match self.rules.read(&due.path) {
            Ok(Text::Content(content)) => content,
            Ok(Text::TooLarge) => {
                self.baseline.insert(path_key(&due.path), Baseline::Skipped);
                return Ok(());
            }
            Ok(Text::Binary) => return Ok(()),
            Err(_) => {
                if due.attempts < MAX_READ_ATTEMPTS {
                    retry(self, due, READ_DELAY);
                }
                return Ok(());
            }
        };
        self.compare(&due.path, content, due.created)
    }

    /// Summary: Compares new content with the baseline and records a pending change when they differ.
    /// Notice: A changed file without a baseline only gets one. Calling it new would make reject delete a file
    /// that existed before the edit.
    fn compare(&mut self, path: &Path, content: String, created: bool) -> Result<()> {
        let key = path_key(path);
        self.git_writes.retain(|(_, until)| Instant::now() < *until);
        let is_git_write = self.git_writes.iter().any(|(repo, _)| is_under(path, repo));
        let locked = self.store.lock()?;
        let mut entry = locked.get(path);
        let is_known = entry.known.as_deref() == Some(&fingerprint(&content));
        let previous = self.baseline.insert(key, Baseline::Content(content.clone()));
        if let Some(pending) = &entry.pending {
            if pending.existed && to_lf(&pending.content) == to_lf(&content) {
                entry.pending = None;
                entry.known = Some(fingerprint(&content));
                locked.put(&entry)?;
            }
            self.events.send(WatchEvent::Changed)?;
            return Ok(());
        }
        if is_git_write || is_known {
            return Ok(());
        }
        entry.pending = match previous {
            Some(Baseline::Content(before)) if to_lf(&before) != to_lf(&content) => {
                Some(Snapshot { content: before, existed: true })
            }
            None if created => Some(Snapshot { content: String::new(), existed: false }),
            _ => return Ok(()),
        };
        entry.known = None;
        locked.put(&entry)?;
        self.events.send(WatchEvent::Changed)?;
        Ok(())
    }

    fn forget_deleted(&mut self, path: &Path) -> Result<()> {
        let prefix = path_key(path) + std::path::MAIN_SEPARATOR_STR;
        let key = path_key(path);
        self.baseline.retain(|known, _| *known != key && !known.starts_with(&prefix));
        let locked = self.store.lock()?;
        for (pending, _) in locked.pending_under(&self.root) {
            if is_under(&pending, path) && !pending.exists() {
                let mut entry = locked.get(&pending);
                entry.pending = None;
                locked.put(&entry)?;
                self.events.send(WatchEvent::Changed)?;
            }
        }
        Ok(())
    }
}

/// Summary: Follows one repository, to tell git operations from agent edits.
struct GitState {
    root: PathBuf,
    folder: PathBuf,
    head: String,
    last_log_line: String,
}

impl GitState {
    fn read(root: &Path) -> Option<Self> {
        let dot_git = root.join(".git");
        let folder = if dot_git.is_dir() {
            dot_git
        } else {
            let link = fs::read_to_string(&dot_git).ok()?;
            dot_git.parent()?.join(link.lines().find_map(|line| line.strip_prefix("gitdir:"))?.trim())
        };
        let mut state = Self { root: root.to_owned(), folder, head: String::new(), last_log_line: String::new() };
        state.head = state.read_head()?;
        state.last_log_line = state.read_last_log_line();
        Some(state)
    }

    fn read_head(&self) -> Option<String> {
        fs::read_to_string(self.folder.join("HEAD")).ok().map(|head| head.trim().to_owned())
    }

    fn read_last_log_line(&self) -> String {
        let log = fs::read(self.folder.join("logs/HEAD")).unwrap_or_default();
        String::from_utf8_lossy(&log).lines().rfind(|line| !line.trim().is_empty()).unwrap_or_default().to_owned()
    }

    /// Output: Whether the branch changed, and whether a pull, merge, rebase, or reset rewrote files.
    fn poll(&mut self) -> (bool, bool) {
        let head = self.read_head().unwrap_or_else(|| self.head.clone());
        let switched = head != self.head;
        self.head = head;
        let line = self.read_last_log_line();
        let action = line.split_once('\t').map(|(_, message)| message.trim().to_lowercase()).unwrap_or_default();
        let is_rewrite = ["pull", "merge", "rebase", "reset"].iter().any(|word| {
            action.strip_prefix(word).is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
        });
        let rewritten = is_rewrite && line != self.last_log_line;
        self.last_log_line = line;
        (switched, rewritten)
    }

    fn head_file(&self, store: &Store) -> PathBuf {
        store.home().join("heads").join(fingerprint(&path_key(&self.folder)))
    }

    fn remember_head(&self, store: &Store) {
        let _ = fs::create_dir_all(store.home().join("heads"));
        let _ = fs::write(self.head_file(store), &self.head);
    }

    fn head_changed_since_last_run(&self, store: &Store) -> bool {
        let last = fs::read_to_string(self.head_file(store)).ok();
        self.remember_head(store);
        last.is_some_and(|last| last != self.head)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review::{Review, UndoScope};
    use crate::settings::CheckSettings;

    struct Fixture {
        root: PathBuf,
        store: Arc<Store>,
        review: Review,
        _watching: Vec<Watching>,
    }

    impl Fixture {
        fn new(test: &str, watchers: usize) -> Self {
            let base = std::env::temp_dir().join(format!("easier-watch-{}-{test}", std::process::id()));
            let _ = fs::remove_dir_all(&base);
            let root = base.join("root");
            fs::create_dir_all(root.join("sub")).unwrap();
            fs::create_dir_all(root.join(".git/logs")).unwrap();
            fs::write(root.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
            for file in ["a.txt", "b.txt", "sub/c.txt"] {
                fs::write(root.join(file), "one\ntwo\n").unwrap();
            }
            fs::write(root.join("latin.txt"), b"caf\xe9\n").unwrap();
            let store = Arc::new(Store::open(base.join("home")).unwrap());
            let watching = (0..watchers)
                .map(|_| {
                    let rules = Rules::new(root.clone(), CheckSettings::default());
                    let watching = spawn(root.clone(), rules, store.clone());
                    assert!(matches!(watching.events.recv_timeout(Duration::from_secs(10)), Ok(WatchEvent::Ready)));
                    watching
                })
                .collect();
            Self { review: Review::new(store.clone(), root.clone()), root, store, _watching: watching }
        }

        fn write(&self, file: &str, text: &str) {
            fs::write(self.root.join(file), text).unwrap();
        }

        fn names(&self) -> Vec<String> {
            self.review.list().unwrap().iter().map(|f| f.relative.to_string_lossy().replace('\\', "/")).collect()
        }

        fn wait_for(&self, expected: &[&str]) {
            let deadline = Instant::now() + Duration::from_secs(8);
            while self.names() != expected {
                assert!(Instant::now() < deadline, "{:?} instead of {expected:?}", self.names());
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }

    fn settle() {
        std::thread::sleep(Duration::from_millis(900));
    }

    #[test]
    fn edits_become_pending_and_reviews_do_not_come_back() {
        let mut f = Fixture::new("basic", 2);
        f.write("a.txt", "one\nTWO\n");
        f.write("latin.txt", "changed\n");
        fs::create_dir(f.root.join("fresh")).unwrap();
        f.write("fresh/n.txt", "new\n");
        f.wait_for(&["fresh/n.txt", "a.txt"]);
        let (a, n) = (f.root.join("a.txt"), f.root.join("fresh/n.txt"));
        assert!(!f.review.snapshot(&n).unwrap().unwrap().existed);

        f.review.reject_files(&[a.clone(), n.clone()]).unwrap();
        settle();
        assert_eq!((f.names().len(), fs::read_to_string(&a).unwrap().as_str(), n.exists()), (0, "one\ntwo\n", false));
        f.review.undo(UndoScope::File, None).unwrap();
        settle();
        assert_eq!(f.names(), ["fresh/n.txt", "a.txt"]);
        f.review.accept_files(&[a.clone(), n]).unwrap();
        settle();
        assert!(f.names().is_empty());

        f.write("a.txt", "one\nTWO\nthree\n");
        f.wait_for(&["a.txt"]);
        assert_eq!(f.review.snapshot(&a).unwrap().unwrap().content, "one\nTWO\n");
        f.write("a.txt", "one\nTWO\n");
        settle();
        assert_eq!(f.review.snapshot(&a).unwrap(), None);
        f.review.save(&a, "mine\n").unwrap();
        settle();
        assert!(f.names().is_empty());
    }

    #[test]
    fn replaced_and_deleted_files_keep_the_right_before_image() {
        let f = Fixture::new("replace", 1);
        f.write("b.tmp", "one\nswapped\n");
        fs::rename(f.root.join("b.tmp"), f.root.join("b.txt")).unwrap();
        f.wait_for(&["b.txt"]);
        let b = f.root.join("b.txt");
        assert_eq!(f.review.snapshot(&b).unwrap().unwrap(), Snapshot { content: "one\ntwo\n".into(), existed: true });
        fs::remove_file(&b).unwrap();
        settle();
        settle();
        assert_eq!(f.review.snapshot(&b).unwrap(), None);
    }

    #[test]
    fn git_operations_are_not_agent_edits() {
        let f = Fixture::new("git", 1);
        f.write("a.txt", "agent\n");
        f.wait_for(&["a.txt"]);
        for i in 0..10 {
            f.write(&format!("pulled{i}.txt"), "x\n");
        }
        f.write(".git/logs/HEAD", "0 1 me\tpull: Fast-forward\n");
        std::thread::sleep(BURST_HOLD + Duration::from_millis(700));
        assert_eq!(f.names(), ["a.txt"]);
        f.write(".git/HEAD", "ref: refs/heads/other\n");
        f.wait_for(&[]);
        assert!(f.store.lock().unwrap().pending_under(&f.root).is_empty());
    }

    #[test]
    fn repositories_inside_the_folder_are_told_apart() {
        let mut f = Fixture::new("nested", 0);
        fs::create_dir_all(f.root.join("sub/.git")).unwrap();
        f.write("sub/.git/HEAD", "ref: refs/heads/main\n");
        let rules = Rules::new(f.root.clone(), CheckSettings::default());
        let watching = spawn(f.root.clone(), rules, f.store.clone());
        assert!(matches!(watching.events.recv_timeout(Duration::from_secs(10)), Ok(WatchEvent::Ready)));
        f._watching.push(watching);
        f.write("a.txt", "agent\n");
        f.write("sub/c.txt", "agent\n");
        f.wait_for(&["sub/c.txt", "a.txt"]);
        f.write("sub/.git/HEAD", "ref: refs/heads/other\n");
        f.wait_for(&["a.txt"]);
        f.write("b.txt", "agent\n");
        f.write("sub/c.txt", "from git\n");
        f.wait_for(&["a.txt", "b.txt"]);
        settle();
        assert_eq!(f.names(), ["a.txt", "b.txt"]);
    }

    #[test]
    fn too_broad_folders_are_refused() {
        let store = Arc::new(Store::open(std::env::temp_dir().join("easier-broad")).unwrap());
        let home = std::env::home_dir().unwrap();
        for folder in [home.ancestors().last().unwrap().to_owned(), home] {
            let watching = spawn(folder.clone(), Rules::new(folder, CheckSettings::default()), store.clone());
            assert!(matches!(watching.events.recv_timeout(Duration::from_secs(5)), Ok(WatchEvent::Failed(_))));
        }
    }
}
