use crate::editor_host::{self, Tab};
use crate::presence::{Stage, is_marked};
use crate::profiles::{Profile, Template};
use crate::terminal::Launch;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const REVIEW_READY_TIMEOUT: Duration = Duration::from_secs(15);
const FORGET_TABS_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

/// Summary: What a new tab needs to know. Without a session it only shows the review.
/// Notice: Travels as a file, because Windows Terminal splits command lines at every `;`.
#[derive(Serialize, Deserialize)]
pub struct TabSpec {
    pub folder: PathBuf,
    pub profile: Profile,
    pub session: Option<Session>,
}

/// Summary: What a new terminal runs.
#[derive(Clone, Serialize, Deserialize)]
pub struct Session {
    pub title: String,
    pub commands: Vec<String>,
}

impl Session {
    pub fn new(profile: &Profile, template: Option<&Template>) -> Self {
        let title = template.map_or(&profile.name, |template| &template.name).clone();
        Self { title, commands: template.map(|template| template.commands.clone()).unwrap_or_default() }
    }
}

/// Summary: Opens the tab of a session, which also holds the review of the folder. Without a session, opens a tab
/// with only the review, unless one is open anywhere.
/// Output: A message for the user, and whether a review tab was opened.
pub fn open_tab(home: &Path, folder: &Path, profile: &Profile, session: Option<&Session>) -> Result<(String, bool)> {
    let place = crate::review::name(folder);
    if session.is_none() && is_marked(home, folder, Stage::Open) {
        return Ok((format!("The review of {place} is already open in another tab"), false));
    }
    let is_external = !request_tab(home, folder, profile, session)? && editor_host::is_editor_terminal();
    let mut text = match session {
        Some(session) => format!("Opened a new tab in {place}: {}", session.title),
        None => format!("Opened the review of {place}"),
    };
    if is_external {
        text += ", in Windows Terminal: this editor has no running Easier Codex extension";
    }
    Ok((text, session.is_none()))
}

/// Summary: Tells whether tabs can be opened. Everything runs in the current terminal otherwise.
/// Notice: `wt.exe` is an app execution alias, which exists but cannot be followed like a normal link.
pub fn has_tabs() -> bool {
    editor_host::folder().is_some() || has_windows_terminal()
}

fn has_windows_terminal() -> bool {
    let paths = std::env::var_os("PATH").unwrap_or_default();
    cfg!(windows) && std::env::split_paths(&paths).any(|folder| folder.join("wt.exe").symlink_metadata().is_ok())
}

/// Summary: Opens a tab next to this terminal if possible.
/// Input: Without a `session` it is a review tab. `profile` is also the shell a review tab leaves behind.
/// Output: Whether the editor window of this terminal opened it. Windows Terminal did otherwise.
fn request_tab(home: &Path, folder: &Path, profile: &Profile, session: Option<&Session>) -> Result<bool> {
    let spec = TabSpec {
        folder: folder.to_owned(),
        profile: profile.clone(),
        session: session.cloned(),
    };
    let tabs = home.join("tabs");
    fs::create_dir_all(&tabs)?;
    forget_old_tabs(&tabs);
    let id = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    let file = tabs.join(format!("{id}.json"));
    fs::write(&file, serde_json::to_vec(&spec)?)?;

    let program = std::env::current_exe()?;
    let title = session.map_or_else(|| format!("Pending: {}", crate::review::name(folder)), |s| s.title.clone());
    let args = vec!["__tab".into(), file.to_string_lossy().into_owned()];
    let tab = Tab { title, cwd: folder.to_owned(), program, args };
    if let Some(host) = editor_host::folder()
        && editor_host::open_tabs(&host, &id.to_string(), std::slice::from_ref(&tab)).unwrap_or(false)
    {
        return Ok(true);
    }
    open_in_windows_terminal(profile, &tab)?;
    Ok(false)
}

/// Notice: `EASIER_WINDOW` names another window than the last used one, for the tests. The variables that mark an
/// editor terminal are removed, because the new tabs may inherit them.
fn open_in_windows_terminal(profile: &Profile, tab: &Tab) -> Result<()> {
    let window = std::env::var("EASIER_WINDOW").unwrap_or_else(|_| "0".into());
    let looks = windows_terminal_profile(profile);
    let mut command = Command::new("wt.exe");
    command.args(["-w", &window]).env_remove(editor_host::VARIABLE).env_remove("TERM_PROGRAM");
    command.arg("new-tab");
    if let Some(looks) = &looks {
        command.args(["-p", &escaped(looks)]);
    }
    command.args(["--title", &escaped(&tab.title), "-d", &escaped(&tab.cwd.to_string_lossy())]);
    command.arg(escaped(&tab.program.to_string_lossy())).args(tab.args.iter().map(|arg| escaped(arg)));
    let status = command.status().context("Windows Terminal (wt.exe) was not found")?;
    if !status.success() {
        bail!("Windows Terminal could not open the tab");
    }
    Ok(())
}

fn escaped(text: &str) -> String {
    text.replace(';', "\\;")
}

fn forget_old_tabs(tabs: &Path) {
    for file in fs::read_dir(tabs).into_iter().flatten().flatten() {
        let age = file.metadata().and_then(|m| m.modified()).ok().and_then(|at| at.elapsed().ok());
        if age.is_some_and(|age| age > FORGET_TABS_AFTER) {
            let _ = fs::remove_file(file.path());
        }
    }
}

/// Summary: Finds the Windows Terminal profile with the same shell, for its icon and colours.
/// Notice: Profiles that always run elevated are skipped, because they would open a separate window.
fn windows_terminal_profile(profile: &Profile) -> Option<String> {
    let base = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    let files = [
        "Packages/Microsoft.WindowsTerminal_8wekyb3d8bbwe/LocalState/settings.json",
        "Packages/Microsoft.WindowsTerminalPreview_8wekyb3d8bbwe/LocalState/settings.json",
        "Microsoft/Windows Terminal/settings.json",
    ];
    let text = files.iter().find_map(|file| fs::read_to_string(base.join(file)).ok())?;
    let settings = crate::settings::parse_jsonc(&text)?;
    let usual_name = match shell_of(profile).as_str() {
        "powershell" => "Windows PowerShell",
        "cmd" => "Command Prompt",
        _ => "",
    };
    let list = settings.get("profiles")?.get("list")?.as_array()?;
    list.iter()
        .filter(|item| !item.get("elevate").and_then(|v| v.as_bool()).unwrap_or(false))
        .filter_map(|item| item.get("name")?.as_str())
        .find(|name| *name == profile.name || *name == usual_name)
        .map(str::to_owned)
}

fn shell_of(profile: &Profile) -> String {
    profile.program.file_stem().unwrap_or_default().to_string_lossy().to_lowercase()
}

pub fn read_spec(file: &Path) -> Result<TabSpec> {
    let bytes = fs::read(file).context("this tab was opened by an older session; run `easier` again")?;
    Ok(serde_json::from_slice(&bytes)?)
}

/// Summary: The state folder of the `easier` that wrote a tab file.
pub fn home_of(spec_file: &Path) -> Result<PathBuf> {
    Ok(spec_file.parent().and_then(Path::parent).context("not a tab file")?.to_owned())
}

/// Summary: The command line that runs a session in a hosted terminal.
/// Notice: PowerShell and cmd take startup commands as arguments. Other shells get them typed in, on one line,
/// because a second line would become input of the first command. The path gets backslashes, because cmd reads the
/// slashes of its own path as options.
pub fn program_of(folder: &Path, profile: &Profile, session: &Session) -> Launch {
    let commands = &session.commands;
    let given = |skipped: &[&str]| -> Vec<String> {
        let args = profile.args.iter().filter(|arg| !skipped.contains(&arg.to_lowercase().as_str()));
        args.map(|arg| quoted(arg)).collect()
    };
    let mut typed = None;
    let arguments = match shell_of(profile).as_str() {
        _ if commands.is_empty() => given(&[]),
        "powershell" | "pwsh" => {
            let mut arguments = given(&["-noexit"]);
            arguments.extend(["-NoExit".into(), "-Command".into(), quoted(&commands.join("; "))]);
            arguments
        }
        "cmd" => {
            let mut arguments = given(&["/k", "/d"]);
            arguments.extend(["/d".into(), "/k".into(), format!("\"{}\"", commands.join(" & "))]);
            arguments
        }
        _ => {
            typed = Some(commands.join("; "));
            given(&[])
        }
    };
    Launch {
        title: session.title.clone(),
        program: profile.program.components().collect(),
        arguments: arguments.join(" "),
        folder: folder.to_owned(),
        env: profile.env.iter().map(|(key, value)| (key.clone(), value.clone())).collect(),
        typed,
    }
}

/// Summary: Quotes an argument the way Windows programs split their command line.
fn quoted(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '\n', '"']) {
        return arg.to_owned();
    }
    let mut text = String::from("\"");
    let mut slashes = 0;
    for c in arg.chars() {
        if c == '"' {
            text.push_str(&"\\".repeat(slashes + 1));
        }
        slashes = if c == '\\' { slashes + 1 } else { 0 };
        text.push(c);
    }
    text + &"\\".repeat(slashes) + "\""
}

/// Summary: Runs a plain shell in this console until it exits.
pub fn run_shell(folder: &Path, profile: &Profile) -> Result<i32> {
    let mut command = Command::new(&profile.program);
    command.current_dir(folder).args(&profile.args);
    for (key, value) in &profile.env {
        match value {
            Some(value) => command.env(key, value),
            None => command.env_remove(key),
        };
    }
    console::keep_running_on_ctrl_c();
    let mut child = command.spawn().with_context(|| format!("cannot start {}", profile.name))?;
    Ok(child.wait()?.code().unwrap_or(1))
}

#[cfg(windows)]
mod console {
    use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;

    unsafe extern "system" fn ignore(_event: u32) -> i32 {
        1
    }

    /// Notice: A handler is used instead of the ignore flag, because the shell would inherit the flag.
    pub fn keep_running_on_ctrl_c() {
        unsafe { SetConsoleCtrlHandler(Some(ignore), 1) };
    }
}

#[cfg(not(windows))]
mod console {
    pub fn keep_running_on_ctrl_c() {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_like_windows() {
        let cases = [("a", "a"), ("", "\"\""), ("a b\\", "\"a b\\\\\""), ("say \"hi\"", "\"say \\\"hi\\\"\""), ("a\\b", "a\\b")];
        for (arg, expected) in cases {
            assert_eq!(quoted(arg), expected);
        }
    }
}
