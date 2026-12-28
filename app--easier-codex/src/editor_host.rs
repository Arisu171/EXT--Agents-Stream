use anyhow::Result;
use serde::Serialize;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Set by the extension in the terminals of its editor window. Names the folder in which it takes requests.
pub const VARIABLE: &str = "EASIER_TERMINAL_HOST";
const ANSWER_LIMIT: Duration = Duration::from_secs(3);

/// Summary: A tab to open. The first tab of a request gets the focus.
#[derive(Serialize)]
pub struct Tab {
    pub title: String,
    pub cwd: PathBuf,
    pub program: PathBuf,
    pub args: Vec<String>,
}

/// Summary: The request folder of the editor window this terminal belongs to.
/// Notice: The folder may outlive its window, so a request can stay without an answer.
pub fn folder() -> Option<PathBuf> {
    std::env::var_os(VARIABLE).map(PathBuf::from).filter(|folder| folder.is_dir())
}

/// Summary: Tells whether this terminal belongs to VS Code or an editor derived from it.
pub fn is_editor_terminal() -> bool {
    std::env::var_os(VARIABLE).is_some() || std::env::var("TERM_PROGRAM").is_ok_and(|program| program == "vscode")
}

/// Summary: Asks the editor window to open tabs next to this terminal.
/// Output: false when no extension took the request.
/// Notice: The extension takes a request by renaming its file, and this side takes it back by deleting the file.
/// Only one of both can succeed, so the tabs never open twice.
pub fn open_tabs(folder: &Path, id: &str, tabs: &[Tab]) -> Result<bool> {
    let request = folder.join(format!("{id}.json"));
    let draft = folder.join(format!("{id}.tmp"));
    fs::write(&draft, serde_json::to_vec(&serde_json::json!({ "tabs": tabs }))?)?;
    fs::rename(&draft, &request)?;
    let started = Instant::now();
    while started.elapsed() < ANSWER_LIMIT {
        if !request.exists() {
            return Ok(true);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(fs::remove_file(&request).is_err_and(|err| err.kind() == ErrorKind::NotFound))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unanswered_requests_are_taken_back() {
        let folder = std::env::temp_dir().join(format!("easier-host-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let tab = || Tab { title: "t".into(), cwd: "c".into(), program: "p".into(), args: vec!["a;b".into()] };
        assert!(!open_tabs(&folder, "1", &[tab()]).unwrap());
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);

        let answering = folder.clone();
        let editor = std::thread::spawn(move || {
            while fs::rename(answering.join("2.json"), answering.join("2.taken")).is_err() {
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        assert!(open_tabs(&folder, "2", &[tab()]).unwrap());
        editor.join().unwrap();
        assert!(fs::read_to_string(folder.join("2.taken")).unwrap().contains("\"args\":[\"a;b\"]"));
        fs::remove_dir_all(folder).unwrap();
    }
}
