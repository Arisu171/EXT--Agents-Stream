use crate::diff::{Block, change_blocks, from_lf, reverse_change, splice, split_lines, to_lf, uses_crlf};
use crate::store::{Entry, Locked, Snapshot, Stamp, Store, fingerprint, is_under, path_key, stamp};
use anyhow::{Context, Result, bail};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

const MAX_ACTIONS: usize = 100;
const MIN_FILES_PER_THREAD: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Block,
    File,
}

/// Summary: One reversible review step on one file.
/// Notice:
/// - `snapshot` is the before-image as it was before the step.
/// - `write` is present only when the step changed the file: the text before, and after unless it was deleted.
/// - `resolved` marks the step that removed the file from the pending list.
/// - Steps of one bulk action share the same `action` number.
/// - `key` is the identity of `path`.
#[derive(Clone)]
struct Step {
    action: u64,
    kind: Kind,
    path: PathBuf,
    key: String,
    resolved: bool,
    snapshot: Snapshot,
    write: Option<(String, Option<String>)>,
}

/// Summary: In-memory undo stack for accept and reject, a port of the extension's `reviewHistory.ts`.
/// Notice: Steps of one file are only ever undone newest first, so a step finds the state it left behind.
#[derive(Default)]
struct History {
    steps: Vec<Rc<Step>>,
    last_action: u64,
}

impl History {
    fn begin(&mut self) -> u64 {
        let actions: HashSet<u64> = self.steps.iter().map(|step| step.action).collect();
        if actions.len() >= MAX_ACTIONS {
            let oldest = self.steps[0].action;
            self.steps.retain(|step| step.action != oldest);
        }
        self.last_action += 1;
        self.last_action
    }

    fn top(&self, key: &str) -> Option<&Rc<Step>> {
        self.steps.iter().rev().find(|step| step.key == key)
    }

    /// Notice: Considers this file and files that left the pending list, never other files still under review.
    fn newest_relevant(&self, key: Option<&str>) -> Option<&Rc<Step>> {
        let mut seen = HashSet::new();
        self.steps.iter().rev().find(|step| {
            seen.insert(step.key.as_str()) && (step.resolved || key == Some(step.key.as_str()))
        })
    }

    fn block_step(&self, key: Option<&str>) -> Option<Rc<Step>> {
        self.newest_relevant(key)
            .filter(|step| step.kind == Kind::Block)
            .or_else(|| self.top(key?).filter(|step| step.kind == Kind::Block))
            .cloned()
    }

    fn file_steps(&self, key: Option<&str>) -> Vec<Rc<Step>> {
        let Some(newest) = self.newest_relevant(key) else { return Vec::new() };
        if newest.kind == Kind::File {
            let mut seen = HashSet::new();
            let tops = self.steps.iter().rev().filter(|step| seen.insert(step.key.as_str()));
            return tops.filter(|step| step.action == newest.action).cloned().collect();
        }
        let own = self.steps.iter().rev().filter(|step| step.key == newest.key);
        own.enumerate()
            .take_while(|(i, step)| *i == 0 || !(step.resolved || step.kind == Kind::File))
            .map(|(_, step)| step.clone())
            .collect()
    }

    fn remove(&mut self, gone: &[Rc<Step>]) {
        let gone: HashSet<*const Step> = gone.iter().map(Rc::as_ptr).collect();
        self.steps.retain(|step| !gone.contains(&Rc::as_ptr(step)));
    }
}

pub struct FileSummary {
    pub path: PathBuf,
    pub relative: PathBuf,
    pub additions: usize,
    pub deletions: usize,
    pub is_new: bool,
}

#[derive(Default)]
pub struct Undone {
    pub restored: Vec<PathBuf>,
    pub failed: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum UndoScope {
    Block,
    File,
}

/// Summary: What the list shows of one store entry, and the stamps of the two files it was computed from.
/// Notice: `file` is `None` for entries that are not pending below the folder. `compared` is `None` when the file
/// could not be compared, so it is tried again the next time.
#[derive(Clone)]
struct Listed {
    entry: Stamp,
    file: Option<PathBuf>,
    is_new: bool,
    compared: Option<(Stamp, usize, usize)>,
}

/// Summary: Accept, reject, and undo for the pending files below one folder.
/// Notice: `listed` is keyed by entry file name. It keeps `list` fast with thousands of pending files.
pub struct Review {
    store: std::sync::Arc<Store>,
    root: PathBuf,
    history: History,
    listed: RefCell<HashMap<OsString, Listed>>,
}

/// Summary: Reads a file as text.
/// Output: `None` when it does not exist; an error when it cannot be read or is not UTF-8.
pub fn read_text(path: &Path) -> Result<Option<String>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(String::from_utf8(bytes).ok().with_context(|| format!("{} is not UTF-8", name(path)))?)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err).with_context(|| format!("cannot read {}", name(path))),
    }
}

pub fn name(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

/// Notice: The store entry is written first, so no watcher can see the new content without knowing it.
fn write_known(locked: &Locked, entry: &mut Entry, content: &str) -> Result<()> {
    entry.known = Some(fingerprint(content));
    locked.put(entry)?;
    fs::write(&entry.path, content).with_context(|| format!("cannot write {}", name(&entry.path)))
}

fn delete(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
            Err(err).with_context(|| format!("cannot delete {}", name(path)))
        }
        _ => Ok(()),
    }
}

impl Review {
    pub fn new(store: std::sync::Arc<Store>, root: PathBuf) -> Self {
        Self { store, root, history: History::default(), listed: RefCell::default() }
    }

    /// Summary: Lists the pending files, folders first, with their changed line counts.
    /// Notice: Files whose content is back to the before-image are left out. Only files that changed since the
    /// last call are read and compared again.
    pub fn list(&self) -> Result<Vec<FileSummary>> {
        let locked = self.store.lock()?;
        let entries = locked.entry_stamps();
        let mut listed = self.listed.borrow_mut();
        let known = &*listed;
        let (store, root) = (self.store.as_ref(), self.root.as_path());
        let current = in_parallel(&entries, |(name, at)| {
            Some((name.clone(), list_entry(store, root, name, *at, known.get(name))?))
        });
        drop(locked);
        *listed = current.into_iter().flatten().collect();

        let summarize = |found: &Listed| {
            let (path, (_, additions, deletions)) = (found.file.clone()?, found.compared?);
            if additions + deletions == 0 && !found.is_new {
                return None;
            }
            let relative = path.strip_prefix(&self.root).map(Path::to_owned).unwrap_or_else(|_| {
                path.components().skip(self.root.components().count()).collect()
            });
            Some(FileSummary { relative, additions, deletions, is_new: found.is_new, path })
        };
        let mut files: Vec<FileSummary> = listed.values().filter_map(summarize).collect();
        files.sort_by_cached_key(|file| tree_order(&file.relative));
        Ok(files)
    }

    pub fn snapshot(&self, path: &Path) -> Result<Option<Snapshot>> {
        Ok(self.store.lock()?.get(path).pending)
    }

    /// Summary: Accepts files as one undoable action.
    /// Output: Fails when a file cannot be accepted; the others are accepted and undoable.
    pub fn accept_files(&mut self, paths: &[PathBuf]) -> Result<usize> {
        let locked = self.store.lock()?;
        let accepted = in_parallel(paths, |path| {
            let mut entry = locked.get(path);
            let Some(snapshot) = entry.pending.take() else { return Ok(None) };
            entry.known = read_text(path)?.map(|text| fingerprint(&text));
            locked.put(&entry)?;
            Ok(Some((entry, snapshot)))
        });
        let action = self.history.begin();
        let mut count = 0;
        let mut problem = None;
        for result in accepted {
            let (entry, snapshot) = match result {
                Ok(Some(done)) => done,
                Ok(None) => continue,
                Err(err) => {
                    problem.get_or_insert(err);
                    continue;
                }
            };
            count += 1;
            self.history.steps.push(Rc::new(Step {
                action, kind: Kind::File, key: path_key(&entry.path), path: entry.path, resolved: true, snapshot, write: None,
            }));
        }
        problem.map_or(Ok(count), Err)
    }

    /// Summary: Rejects files as one undoable action, restoring or deleting them on disk.
    /// Output: Fails on the first file that cannot be restored; the files before it stay rejected and undoable.
    pub fn reject_files(&mut self, paths: &[PathBuf]) -> Result<usize> {
        let locked = self.store.lock()?;
        let action = self.history.begin();
        let mut count = 0;
        for path in paths {
            let mut entry = locked.get(path);
            let Some(snapshot) = entry.pending.clone() else { continue };
            let before = read_text(path)?;
            let after = if snapshot.existed {
                write_known(&locked, &mut entry, &snapshot.content)?;
                Some(snapshot.content.clone())
            } else {
                delete(path)?;
                entry.known = None;
                None
            };
            entry.pending = None;
            locked.put(&entry)?;
            count += 1;
            self.history.steps.push(Rc::new(Step {
                action, kind: Kind::File, key: path_key(&entry.path), path: entry.path, resolved: true, snapshot,
                write: before.map(|before| (before, after)),
            }));
        }
        Ok(count)
    }

    /// Summary: Accepts one change block of a file.
    /// Input: `current` is the LF text the block was computed from; it must already be saved.
    /// Output: true when it was the last block, so the file is no longer pending.
    pub fn accept_block(&mut self, path: &Path, current: &str, block: &Block) -> Result<bool> {
        let locked = self.store.lock()?;
        let mut entry = locked.get(path);
        let Some(snapshot) = entry.pending.clone() else { bail!("{} is no longer pending", name(path)) };
        let before = to_lf(&snapshot.content);
        let lines = split_lines(&before);
        let end = block.orig_start + block.removed.len();
        if lines.get(block.orig_start..end).is_none_or(|found| found != block.removed.as_slice()) {
            bail!("{} was reviewed in another tab", name(path));
        }
        let accepted = splice(&lines, block.orig_start, block.removed.len(), &block.added);
        let resolved = accepted == current;
        entry.known = read_text(path)?.map(|text| fingerprint(&text));
        entry.pending = (!resolved).then(|| Snapshot {
            existed: snapshot.existed || !accepted.is_empty(),
            content: from_lf(&accepted, uses_crlf(&snapshot.content)),
        });
        locked.put(&entry)?;
        let action = self.history.begin();
        self.history.steps.push(Rc::new(Step {
            action, kind: Kind::Block, key: path_key(&entry.path), path: entry.path, resolved, snapshot, write: None,
        }));
        Ok(resolved)
    }

    /// Summary: Rejects one change block and saves the file.
    /// Input: `current` is the LF text the block was computed from; `crlf` is the line ending to save with.
    /// Output: true when it was the last block, so the file is no longer pending.
    pub fn reject_block(&mut self, path: &Path, current: &str, crlf: bool, block: &Block) -> Result<bool> {
        let locked = self.store.lock()?;
        let mut entry = locked.get(path);
        let Some(snapshot) = entry.pending.clone() else { bail!("{} is no longer pending", name(path)) };
        let restored = splice(&split_lines(current), block.mod_start, block.added.len(), &block.removed);
        let resolved = restored == to_lf(&snapshot.content);
        let before = read_text(path)?;
        let after = if resolved && !snapshot.existed && restored.is_empty() {
            delete(path)?;
            entry.known = None;
            None
        } else {
            let content = from_lf(&restored, crlf);
            write_known(&locked, &mut entry, &content)?;
            Some(content)
        };
        if resolved {
            entry.pending = None;
        }
        locked.put(&entry)?;
        let action = self.history.begin();
        self.history.steps.push(Rc::new(Step {
            action, kind: Kind::Block, key: path_key(&entry.path), path: entry.path, resolved, snapshot,
            write: before.map(|before| (before, after)),
        }));
        Ok(resolved)
    }

    /// Summary: Saves text the user edited, without making it a pending change.
    pub fn save(&self, path: &Path, content: &str) -> Result<()> {
        let locked = self.store.lock()?;
        write_known(&locked, &mut locked.get(path), content)
    }

    /// Summary: Names what an undo would restore: a file name, or a file count for a bulk action.
    pub fn undo_label(&self, scope: UndoScope, path: Option<&Path>) -> Option<String> {
        let steps = self.steps_for(scope, path);
        let files: HashSet<&str> = steps.iter().map(|step| step.key.as_str()).collect();
        if files.len() > 1 { Some(format!("{} files", files.len())) } else { Some(name(&steps.first()?.path)) }
    }

    fn steps_for(&self, scope: UndoScope, path: Option<&Path>) -> Vec<Rc<Step>> {
        let key = path.map(path_key);
        match scope {
            UndoScope::Block => self.history.block_step(key.as_deref()).into_iter().collect(),
            UndoScope::File => self.history.file_steps(key.as_deref()),
        }
    }

    /// Summary: Undoes the last reviewed block, or the whole last review of a file or bulk action.
    /// Input: `path` is the file being looked at, if any; its own reviews are considered first.
    /// Notice: A file that cannot be restored is left untouched and loses its history, because its older steps
    /// could no longer find the state they left behind.
    pub fn undo(&mut self, scope: UndoScope, path: Option<&Path>) -> Result<Undone> {
        let steps = self.steps_for(scope, path);
        let locked = self.store.lock()?;
        self.history.remove(&steps);
        let mut done = Undone::default();
        let mut restored = HashSet::new();
        let mut failed = HashSet::new();
        for step in steps {
            if failed.contains(&step.key) {
                continue;
            }
            if undo_step(&locked, &step).unwrap_or(false) {
                if restored.insert(step.key.clone()) {
                    done.restored.push(step.path.clone());
                }
            } else {
                failed.insert(step.key.clone());
                done.failed.push(name(&step.path));
            }
        }
        self.history.steps.retain(|step| !failed.contains(&step.key));
        done.restored.sort_by_cached_key(|path| tree_order(path));
        Ok(done)
    }
}

/// Summary: Runs file work for many items on several threads, keeping the order of the results.
fn in_parallel<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let workers = std::thread::available_parallelism().map_or(4, usize::from).min(8);
    let size = items.len().div_ceil(workers).max(MIN_FILES_PER_THREAD);
    if items.len() <= size {
        return items.iter().map(work).collect();
    }
    let work = &work;
    std::thread::scope(|scope| {
        let start = |chunk: &'_ [T]| -> Vec<R> { chunk.iter().map(work).collect() };
        let threads: Vec<_> = items.chunks(size).map(|chunk| scope.spawn(move || start(chunk))).collect();
        threads.into_iter().flat_map(|thread| thread.join().expect("file worker panicked")).collect()
    })
}

/// Summary: Brings one entry of the list up to date.
/// Input: `old` is the result of the last call, which is kept as long as neither file has a new stamp.
/// Output: `None` when the entry cannot be read, so it is read again the next time.
fn list_entry(store: &Store, root: &Path, name: &OsStr, at: Stamp, old: Option<&Listed>) -> Option<Listed> {
    let old = old.filter(|old| old.entry == at);
    let mut entry = None;
    let mut found = match old {
        Some(old) => old.clone(),
        None => {
            let read = store.read_entry(name)?;
            let is_listed = read.pending.is_some() && is_under(&read.path, root);
            let file = is_listed.then(|| read.path.clone());
            let is_new = read.pending.as_ref().is_some_and(|snapshot| !snapshot.existed);
            entry = Some(read);
            Listed { entry: at, file, is_new, compared: None }
        }
    };
    let Some(path) = &found.file else { return Some(found) };
    let on_disk = fs::metadata(path).ok().as_ref().and_then(stamp);
    if on_disk.is_some() && found.compared.map(|(disk, ..)| disk) == on_disk {
        return Some(found);
    }
    found.compared = on_disk.and_then(|disk| {
        let snapshot = entry.or_else(|| store.read_entry(name))?.pending?;
        let current = to_lf(&read_text(path).ok()??);
        let before = to_lf(&snapshot.content);
        let blocks = change_blocks(&split_lines(&before), &split_lines(&current));
        Some((disk, blocks.iter().map(|b| b.added.len()).sum(), blocks.iter().map(|b| b.removed.len()).sum()))
    });
    Some(found)
}

fn undo_step(locked: &Locked, step: &Step) -> Result<bool> {
    let current = read_text(&step.path)?;
    let mut entry = locked.get(&step.path);
    match (&step.write, current) {
        (None, None) => return Ok(false),
        (None, Some(_)) => {}
        (Some((before, _)), None) => {
            if let Some(parent) = step.path.parent() {
                fs::create_dir_all(parent)?;
            }
            write_known(locked, &mut entry, before)?;
        }
        (Some((before, None)), Some(current)) => {
            if to_lf(&current) != to_lf(before) {
                return Ok(false);
            }
        }
        (Some((before, Some(after))), Some(current)) => {
            let Some(restored) = reverse_change(&current, before, after) else { return Ok(false) };
            if restored != current {
                write_known(locked, &mut entry, &restored)?;
            }
        }
    }
    entry.pending = Some(step.snapshot.clone());
    locked.put(&entry)?;
    Ok(true)
}

/// Summary: Sort key that lists folders before files at every level, ignoring case.
fn tree_order(path: &Path) -> Vec<(bool, String)> {
    let parts: Vec<String> = path.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect();
    let last = parts.len().saturating_sub(1);
    parts.into_iter().enumerate().map(|(i, part)| (i == last, part)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    const BEFORE: &str = "1\n2\n3\n4\n5\n6\n7\n8\n9\n";
    const CURRENT: &str = "1\nA\n3\n4\nB\n6\n7\nC\n9\n";

    struct Fixture {
        review: Review,
        root: PathBuf,
    }

    impl Fixture {
        fn new(test: &str) -> Self {
            let base = std::env::temp_dir().join(format!("easier-{}-{test}", std::process::id()));
            let _ = fs::remove_dir_all(&base);
            let root = base.join("root");
            fs::create_dir_all(&root).unwrap();
            let store = Arc::new(Store::open(base.join("home")).unwrap());
            Self { review: Review::new(store, root.clone()), root }
        }

        fn pending(&self, file: &str, before: &str, current: &str, existed: bool) -> PathBuf {
            let path = self.root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, current).unwrap();
            let snapshot = Snapshot { content: before.into(), existed };
            let entry = Entry { path: path.clone(), pending: Some(snapshot), known: None };
            self.review.store.lock().unwrap().put(&entry).unwrap();
            path
        }

        fn names(&self) -> Vec<String> {
            self.review.list().unwrap().iter().map(|f| f.relative.to_string_lossy().replace('\\', "/")).collect()
        }

        fn blocks(&self, path: &Path) -> (String, Vec<Block>) {
            let current = to_lf(&fs::read_to_string(path).unwrap());
            let before = to_lf(&self.review.snapshot(path).unwrap().unwrap().content);
            let blocks = change_blocks(&split_lines(&before), &split_lines(&current));
            (current, blocks)
        }
    }

    fn text(path: &Path) -> String {
        fs::read_to_string(path).unwrap()
    }

    #[test]
    fn list_counts_lines_and_puts_folders_first() {
        let f = Fixture::new("list");
        f.pending("b.txt", BEFORE, CURRENT, true);
        f.pending("src/z.txt", "", "x\ny\n", false);
        f.pending("same.txt", "x\r\n", "x\n", true);
        assert_eq!(f.names(), ["src/z.txt", "b.txt"]);
        let files = f.review.list().unwrap();
        assert_eq!((files[1].additions, files[1].deletions, files[0].is_new), (3, 3, true));
    }

    #[test]
    fn blocks_are_reviewed_and_undone_one_by_one() {
        let mut f = Fixture::new("blocks");
        let a = f.pending("a.txt", BEFORE, CURRENT, true);
        let (current, blocks) = f.blocks(&a);
        assert!(!f.review.accept_block(&a, &current, &blocks[0]).unwrap());
        let (current, blocks) = f.blocks(&a);
        assert!(!f.review.reject_block(&a, &current, false, &blocks[0]).unwrap());
        assert_eq!(text(&a), CURRENT.replace('B', "5"));
        let (current, blocks) = f.blocks(&a);
        assert_eq!(blocks.len(), 1);
        assert!(f.review.accept_block(&a, &current, &blocks[0]).unwrap());
        assert!(f.names().is_empty());

        assert_eq!(f.review.undo(UndoScope::Block, Some(&a)).unwrap().restored, [a.clone()]);
        assert_eq!(f.blocks(&a).1.len(), 1);
        f.review.undo(UndoScope::Block, Some(&a)).unwrap();
        assert_eq!((text(&a).as_str(), f.blocks(&a).1.len()), (CURRENT, 2));
        f.review.undo(UndoScope::Block, Some(&a)).unwrap();
        assert_eq!(f.blocks(&a).1.len(), 3);
        assert_eq!(f.review.undo_label(UndoScope::Block, Some(&a)), None);
    }

    #[test]
    fn file_undo_reverses_every_block_at_once() {
        let mut f = Fixture::new("file-undo");
        let a = f.pending("a.txt", BEFORE, CURRENT, true);
        let b = f.pending("b.txt", BEFORE, CURRENT, true);
        for _ in 0..3 {
            let (current, blocks) = f.blocks(&a);
            f.review.reject_block(&a, &current, false, &blocks[0]).unwrap();
        }
        assert_eq!((text(&a).as_str(), f.names()), (BEFORE, vec!["b.txt".to_owned()]));
        assert_eq!(f.review.undo_label(UndoScope::File, Some(&b)).as_deref(), Some("a.txt"));
        f.review.undo(UndoScope::File, Some(&b)).unwrap();
        assert_eq!((text(&a).as_str(), f.blocks(&a).1.len()), (CURRENT, 3));
    }

    #[test]
    fn bulk_actions_undo_together() {
        let mut f = Fixture::new("bulk");
        let a = f.pending("a.txt", BEFORE, "x\r\ny\r\n", true);
        let n = f.pending("d/n.txt", "", "new\r\n", false);
        f.review.reject_files(&[a.clone(), n.clone()]).unwrap();
        assert_eq!((text(&a).as_str(), n.exists(), f.names().len()), (BEFORE, false, 0));
        fs::remove_dir(n.parent().unwrap()).unwrap();
        assert_eq!(f.review.undo_label(UndoScope::File, None).as_deref(), Some("2 files"));
        assert_eq!(f.review.undo(UndoScope::File, None).unwrap().restored.len(), 2);
        assert_eq!((text(&a).as_str(), text(&n).as_str(), f.names().len()), ("x\r\ny\r\n", "new\r\n", 2));
        f.review.accept_files(&[a.clone(), n.clone()]).unwrap();
        assert!(f.names().is_empty());
        f.review.undo(UndoScope::File, None).unwrap();
        f.review.reject_files(&[n.clone()]).unwrap();
        assert!(!n.exists());
    }

    #[test]
    fn undo_never_overwrites_later_edits() {
        let mut f = Fixture::new("conflict");
        let a = f.pending("a.txt", BEFORE, CURRENT, true);
        f.review.reject_files(&[a.clone()]).unwrap();
        fs::write(&a, format!("{BEFORE}later\n")).unwrap();
        f.review.undo(UndoScope::File, None).unwrap();
        assert_eq!(text(&a), format!("{CURRENT}later\n"));
        f.review.reject_files(&[a.clone()]).unwrap();
        fs::write(&a, BEFORE.replace("2\n", "user\n")).unwrap();
        let undone = f.review.undo(UndoScope::File, None).unwrap();
        assert_eq!((undone.failed, undone.restored.len()), (vec!["a.txt".to_owned()], 0));
        assert_eq!(text(&a), BEFORE.replace("2\n", "user\n"));
    }

    #[test]
    fn rejecting_a_partly_accepted_new_file_keeps_the_accepted_part() {
        let mut f = Fixture::new("partial");
        let n = f.pending("n.txt", "", "one\n", false);
        let (current, blocks) = f.blocks(&n);
        if !f.review.accept_block(&n, &current, &blocks[0]).unwrap() {
            f.review.reject_files(&[n.clone()]).unwrap();
        }
        assert!(n.exists());
    }

    #[test]
    fn non_utf8_files_are_never_rewritten() {
        let mut f = Fixture::new("bytes");
        let a = f.pending("a.txt", BEFORE, CURRENT, true);
        fs::write(&a, b"caf\xe9\n").unwrap();
        assert!(f.review.reject_files(&[a.clone()]).is_err());
        assert_eq!(fs::read(&a).unwrap(), b"caf\xe9\n");
    }

    #[test]
    fn a_block_reviewed_elsewhere_is_refused() {
        let mut f = Fixture::new("race");
        let a = f.pending("a.txt", BEFORE, CURRENT, true);
        let (current, blocks) = f.blocks(&a);
        f.review.accept_block(&a, &current, &blocks[0]).unwrap();
        assert!(f.review.accept_block(&a, &current, &blocks[0]).is_err());
    }

    #[test]
    fn repeated_lists_follow_every_kind_of_change() {
        let f = Fixture::new("relist");
        let paths: Vec<PathBuf> = (0..200).map(|i| f.pending(&format!("{i:03}.txt"), BEFORE, CURRENT, true)).collect();
        let counts = |index: usize| {
            let files = f.review.list().unwrap();
            files.iter().find(|file| file.path == paths[index]).map(|file| (file.additions, file.deletions))
        };
        assert_eq!((f.names().len(), counts(7)), (200, Some((3, 3))));

        fs::write(&paths[7], CURRENT.replace('A', "2")).unwrap();
        assert_eq!((counts(7), counts(8)), (Some((2, 2)), Some((3, 3))));
        fs::write(&paths[7], BEFORE).unwrap();
        assert_eq!((counts(7), f.names().len()), (None, 199));
        fs::write(&paths[7], CURRENT).unwrap();
        fs::remove_file(&paths[8]).unwrap();
        assert_eq!((counts(7), counts(8)), (Some((3, 3)), None));

        let other = Review::new(f.review.store.clone(), f.root.clone());
        let before = f.review.store.version();
        { other }.accept_files(&paths[..5]).unwrap();
        assert_ne!(f.review.store.version(), before);
        assert_eq!((counts(4), f.names().len()), (None, 194));
        f.pending("004.txt", CURRENT, BEFORE, true);
        assert_eq!(counts(4), Some((3, 3)));
    }
}
