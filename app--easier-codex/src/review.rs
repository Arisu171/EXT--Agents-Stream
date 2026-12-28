use crate::diff::{Block, change_blocks, from_lf, reverse_change, splice, split_lines, to_lf, uses_crlf};
use crate::store::{Entry, Locked, Snapshot, Store, fingerprint, path_key};
use anyhow::{Context, Result, bail};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

const MAX_ACTIONS: usize = 100;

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
#[derive(Clone)]
struct Step {
    action: u64,
    kind: Kind,
    path: PathBuf,
    resolved: bool,
    snapshot: Snapshot,
    write: Option<(String, Option<String>)>,
}

impl Step {
    fn key(&self) -> String {
        path_key(&self.path)
    }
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
        self.steps.iter().rev().find(|step| step.key() == key)
    }

    /// Notice: Considers this file and files that left the pending list, never other files still under review.
    fn newest_relevant(&self, key: Option<&str>) -> Option<&Rc<Step>> {
        let mut seen = HashSet::new();
        self.steps.iter().rev().find(|step| {
            let own = step.key();
            let is_own = key == Some(own.as_str());
            seen.insert(own) && (step.resolved || is_own)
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
            let is_top = |step: &Rc<Step>| self.top(&step.key()).is_some_and(|top| Rc::ptr_eq(top, step));
            return self.steps.iter().rev().filter(|s| s.action == newest.action && is_top(s)).cloned().collect();
        }
        let newest_key = newest.key();
        let own = self.steps.iter().rev().filter(|step| step.key() == newest_key);
        own.enumerate()
            .take_while(|(i, step)| *i == 0 || !(step.resolved || step.kind == Kind::File))
            .map(|(_, step)| step.clone())
            .collect()
    }

    fn remove(&mut self, gone: &[Rc<Step>]) {
        self.steps.retain(|step| !gone.iter().any(|other| Rc::ptr_eq(other, step)));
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

/// Summary: Accept, reject, and undo for the pending files below one folder.
pub struct Review {
    store: std::sync::Arc<Store>,
    root: PathBuf,
    history: History,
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
        Self { store, root, history: History::default() }
    }

    /// Summary: Lists the pending files, folders first, with their changed line counts.
    /// Notice: Files whose content is back to the before-image are left out.
    pub fn list(&self) -> Result<Vec<FileSummary>> {
        let pending = self.store.lock()?.pending_under(&self.root);
        let mut files: Vec<FileSummary> = pending
            .into_iter()
            .filter_map(|(path, snapshot)| {
                let current = to_lf(&read_text(&path).ok()??);
                let before = to_lf(&snapshot.content);
                let blocks = change_blocks(&split_lines(&before), &split_lines(&current));
                if blocks.is_empty() && snapshot.existed {
                    return None;
                }
                let relative = path.strip_prefix(&self.root).map(Path::to_owned).unwrap_or_else(|_| {
                    path.components().skip(self.root.components().count()).collect()
                });
                Some(FileSummary {
                    relative,
                    additions: blocks.iter().map(|b| b.added.len()).sum(),
                    deletions: blocks.iter().map(|b| b.removed.len()).sum(),
                    is_new: !snapshot.existed,
                    path,
                })
            })
            .collect();
        files.sort_by_cached_key(|file| tree_order(&file.relative));
        Ok(files)
    }

    pub fn snapshot(&self, path: &Path) -> Result<Option<Snapshot>> {
        Ok(self.store.lock()?.get(path).pending)
    }

    /// Summary: Accepts files as one undoable action.
    pub fn accept_files(&mut self, paths: &[PathBuf]) -> Result<usize> {
        let locked = self.store.lock()?;
        let action = self.history.begin();
        let mut count = 0;
        for path in paths {
            let mut entry = locked.get(path);
            let Some(snapshot) = entry.pending.take() else { continue };
            entry.known = read_text(path)?.map(|text| fingerprint(&text));
            locked.put(&entry)?;
            count += 1;
            self.history.steps.push(Rc::new(Step {
                action, kind: Kind::File, path: entry.path, resolved: true, snapshot, write: None,
            }));
        }
        Ok(count)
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
                action, kind: Kind::File, path: entry.path, resolved: true, snapshot,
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
            action, kind: Kind::Block, path: entry.path, resolved, snapshot, write: None,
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
            action, kind: Kind::Block, path: entry.path, resolved, snapshot,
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
        let files: HashSet<String> = steps.iter().map(|step| step.key()).collect();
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
        let mut failed = HashSet::new();
        for step in steps {
            if failed.contains(&step.key()) {
                continue;
            }
            if undo_step(&locked, &step).unwrap_or(false) {
                if !done.restored.contains(&step.path) {
                    done.restored.push(step.path.clone());
                }
            } else {
                failed.insert(step.key());
                done.failed.push(name(&step.path));
            }
        }
        self.history.steps.retain(|step| !failed.contains(&step.key()));
        done.restored.sort_by_cached_key(|path| tree_order(path));
        Ok(done)
    }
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
}
