use crate::store::{fingerprint, path_key};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::Path;
use std::time::Duration;

const PROBES: usize = 3;
const PROBE_PAUSE: Duration = Duration::from_millis(10);

/// Summary: How far the review of a folder has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// A review screen of the folder exists.
    Open,
    /// It also records edits from now on.
    Ready,
}

fn lock_file(home: &Path, folder: &Path, stage: Stage) -> io::Result<File> {
    let reviews = home.join("reviews");
    fs::create_dir_all(&reviews)?;
    let extension = if stage == Stage::Open { "open" } else { "ready" };
    let file = reviews.join(format!("{}.{extension}", fingerprint(&path_key(folder))));
    OpenOptions::new().create(true).truncate(false).write(true).open(file)
}

/// Summary: Tells every `easier` process that a folder is under review, until the result is dropped.
/// Notice: The mark is a shared file lock. The system releases it when a process ends in any way, so a
/// closed tab never counts as open.
pub fn mark(home: &Path, folder: &Path, stage: Stage) -> io::Result<File> {
    let file = lock_file(home, folder, stage)?;
    file.lock_shared()?;
    Ok(file)
}

/// Summary: Tells whether any process has marked the folder.
/// Notice: Probes more than once, because the probe of another process looks like a mark for a moment.
pub fn is_marked(home: &Path, folder: &Path, stage: Stage) -> bool {
    let Ok(file) = lock_file(home, folder, stage) else { return false };
    for probe in 0..PROBES {
        if probe > 0 {
            std::thread::sleep(PROBE_PAUSE);
        }
        match file.try_lock() {
            Err(TryLockError::WouldBlock) => {}
            _ => return false,
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_last_as_long_as_one_holder() {
        let home = std::env::temp_dir().join(format!("easier-presence-{}", std::process::id()));
        let (folder, other) = (Path::new("C:\\a b\\X"), Path::new("C:\\a b"));
        assert!(!is_marked(&home, folder, Stage::Open));
        let first = mark(&home, folder, Stage::Open).unwrap();
        let second = mark(&home, folder, Stage::Open).unwrap();
        drop(first);
        assert!(is_marked(&home, folder, Stage::Open));
        assert_eq!(is_marked(&home, Path::new("c:/A b/x"), Stage::Open), cfg!(windows));
        assert!(!is_marked(&home, folder, Stage::Ready) && !is_marked(&home, other, Stage::Open));
        drop(second);
        assert!(!is_marked(&home, folder, Stage::Open));
        fs::remove_dir_all(home).unwrap();
    }
}
