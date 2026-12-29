use anyhow::{Context, Result};
use std::ffi::{OsStr, OsString};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const FORGET_REVIEWED_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

/// Summary: The before-image of a pending file.
/// Notice: `existed` is false for a file the agent created, so rejecting it deletes the file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub content: String,
    pub existed: bool,
}

/// Summary: What is remembered about one file.
/// Notice: `known` is the hash of content on disk that needs no review. Every running watcher takes
/// that content as its baseline instead of reporting it as a new agent edit.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Entry {
    pub path: PathBuf,
    pub pending: Option<Snapshot>,
    pub known: Option<String>,
}

/// Summary: Pending files shared by every running `easier` process.
/// Notice: One JSON file per path. All access goes through `lock`, so tabs never overwrite each other.
pub struct Store {
    home: PathBuf,
}

/// Notice: Dropping it announces the changes, so a bulk action changes `Store::version` only once.
pub struct Locked<'a> {
    store: &'a Store,
    is_changed: AtomicBool,
    _file: File,
}

/// Summary: Tells whether a file changed since it was last read, without reading it.
pub type Stamp = (SystemTime, u64);

pub fn stamp(metadata: &fs::Metadata) -> Option<Stamp> {
    Some((metadata.modified().ok()?, metadata.len()))
}

/// Summary: The folder that holds all state of the command line tool.
/// Notice: `EASIER_HOME` overrides it, which keeps tests away from real reviews.
pub fn home_dir() -> PathBuf {
    if let Some(home) = std::env::var_os("EASIER_HOME") {
        return home.into();
    }
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).or_else(|| {
        std::env::home_dir().map(|home| home.join(".local").join("state"))
    });
    base.unwrap_or_else(std::env::temp_dir).join("easier-codex")
}

/// Summary: Identity of a path. On Windows, letter case and the kind of slash do not matter.
pub fn path_key(path: &Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) { text.to_lowercase().replace('/', "\\") } else { text.into_owned() }
}

pub fn is_under(path: &Path, root: &Path) -> bool {
    let (path, root) = (path_key(path), path_key(root));
    let root = root.trim_end_matches(std::path::MAIN_SEPARATOR);
    path.strip_prefix(root).is_some_and(|rest| rest.is_empty() || rest.starts_with(std::path::MAIN_SEPARATOR))
}

/// Summary: Fingerprint of a text (64-bit FNV-1a and length), stable across versions of this program.
pub fn fingerprint(text: &str) -> String {
    let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{hash:016x}-{:x}", text.len())
}

impl Store {
    pub fn open(home: PathBuf) -> Result<Self> {
        fs::create_dir_all(home.join("entries")).with_context(|| format!("cannot create {}", home.display()))?;
        Ok(Self { home })
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    pub fn lock(&self) -> Result<Locked<'_>> {
        let file = File::create(self.home.join("lock")).context("cannot open the review state")?;
        file.lock().context("cannot lock the review state")?;
        Ok(Locked { store: self, is_changed: AtomicBool::new(false), _file: file })
    }

    /// Summary: A value that changes whenever any process changes the pending files.
    pub fn version(&self) -> String {
        fs::read_to_string(self.home.join("version")).unwrap_or_default()
    }

    /// Input: A name from `Locked::entry_stamps`.
    pub fn read_entry(&self, name: &OsStr) -> Option<Entry> {
        serde_json::from_slice(&fs::read(self.home.join("entries").join(name)).ok()?).ok()
    }

    /// Summary: Removes entries that were reviewed long ago.
    /// Notice: Reads every old entry, which takes seconds with thousands of them. Call it away from the screen. The
    /// lock is taken only for removing.
    pub fn forget_reviewed(&self) -> Result<()> {
        let is_old = |name: &OsStr| {
            let file = fs::metadata(self.home.join("entries").join(name)).and_then(|m| m.modified());
            file.ok().and_then(|at| at.elapsed().ok()).is_some_and(|age| age > FORGET_REVIEWED_AFTER)
        };
        let is_done = |name: &OsStr| is_old(name) && self.read_entry(name).is_some_and(|entry| entry.pending.is_none());
        let names = fs::read_dir(self.home.join("entries"))?.flatten().map(|file| file.file_name());
        let done: Vec<OsString> = names.filter(|name| is_done(name)).collect();
        if done.is_empty() {
            return Ok(());
        }
        let _locked = self.lock()?;
        for name in done.iter().filter(|name| is_done(name)) {
            fs::remove_file(self.home.join("entries").join(name))?;
        }
        Ok(())
    }

    fn entry_file(&self, path: &Path) -> PathBuf {
        self.home.join("entries").join(format!("{}.json", fingerprint(&path_key(path))))
    }
}

impl Drop for Locked<'_> {
    fn drop(&mut self) {
        if self.is_changed.load(Ordering::Relaxed) {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
            let _ = fs::write(self.store.home.join("version"), format!("{}-{}", now.as_nanos(), std::process::id()));
        }
    }
}

impl Locked<'_> {
    pub fn get(&self, path: &Path) -> Entry {
        fs::read(self.store.entry_file(path))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_else(|| Entry { path: path.to_owned(), ..Entry::default() })
    }

    pub fn put(&self, entry: &Entry) -> Result<()> {
        let file = self.store.entry_file(&entry.path);
        if entry.pending.is_none() && entry.known.is_none() {
            let _ = fs::remove_file(&file);
        } else {
            let temporary = file.with_extension("tmp");
            fs::write(&temporary, serde_json::to_vec(entry)?).context("cannot write the review state")?;
            fs::rename(&temporary, &file).context("cannot write the review state")?;
        }
        self.is_changed.store(true, Ordering::Relaxed);
        Ok(())
    }

    /// Summary: Lists the entry files with their stamps, for reading only those that changed.
    pub fn entry_stamps(&self) -> Vec<(OsString, Stamp)> {
        let files = fs::read_dir(self.store.home.join("entries")).into_iter().flatten().flatten();
        files
            .filter(|file| Path::new(&file.file_name()).extension().is_some_and(|ext| ext == "json"))
            .filter_map(|file| Some((file.file_name(), stamp(&file.metadata().ok()?)?)))
            .collect()
    }

    /// Summary: Lists the pending files below a folder.
    pub fn pending_under(&self, root: &Path) -> Vec<(PathBuf, Snapshot)> {
        self.entries()
            .into_iter()
            .filter(|(_, entry)| is_under(&entry.path, root))
            .filter_map(|(_, entry)| Some((entry.path, entry.pending?)))
            .collect()
    }

    fn entries(&self) -> Vec<(PathBuf, Entry)> {
        let Ok(files) = fs::read_dir(self.store.home.join("entries")) else { return Vec::new() };
        files
            .flatten()
            .filter(|file| file.path().extension().is_some_and(|ext| ext == "json"))
            .filter_map(|file| Some((file.path(), serde_json::from_slice(&fs::read(file.path()).ok()?).ok()?)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forgets_only_old_reviewed_entries() {
        let home = std::env::temp_dir().join(format!("easier-store-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let store = Store::open(home.clone()).unwrap();
        let old = std::time::SystemTime::now() - FORGET_REVIEWED_AFTER * 2;
        let add = |name: &str, pending: Option<Snapshot>, is_old: bool| {
            let file = home.join("entries").join(name);
            let entry = Entry { path: name.into(), pending, known: None };
            fs::write(&file, serde_json::to_vec(&entry).unwrap()).unwrap();
            if is_old {
                File::options().write(true).open(&file).unwrap().set_modified(old).unwrap();
            }
        };
        add("old-done.json", None, true);
        add("old-pending.json", Some(Snapshot { content: String::new(), existed: true }), true);
        add("new-done.json", None, false);
        store.forget_reviewed().unwrap();
        let left = |name: &str| home.join("entries").join(name).exists();
        assert!(!left("old-done.json") && left("old-pending.json") && left("new-done.json"));
        fs::remove_dir_all(&home).unwrap();
    }
}
