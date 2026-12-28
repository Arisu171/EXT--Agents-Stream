use crate::editor_host::{self, Tab};
use crate::presence::{Stage, is_marked};
use crate::profiles::{Profile, Template};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const REVIEW_READY_TIMEOUT: Duration = Duration::from_secs(15);
const FORGET_TABS_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

/// Summary: What the tabs opened by one command need to know.
/// Notice: Travels as a file, because Windows Terminal splits command lines at every `;`.
#[derive(Serialize, Deserialize)]
pub struct TabSpec {
    pub folder: PathBuf,
    pub profile: Profile,
    pub commands: Vec<String>,
}

/// Summary: What a new terminal runs.
#[derive(Clone)]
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

/// Summary: Opens the tab of a session, and a review tab unless the folder has an open review.
/// Output: A message for the user, and whether a review tab was opened.
pub fn open_missing_tabs(
    home: &Path,
    folder: &Path,
    profile: &Profile,
    session: Option<&Session>,
) -> Result<(String, bool)> {
    let is_reviewed = is_marked(home, folder, Stage::Open);
    let mut is_external = false;
    if session.is_some() || !is_reviewed {
        is_external = !open_tabs(home, folder, profile, session, !is_reviewed)? && editor_host::is_editor_terminal();
    }
    let place = crate::review::name(folder);
    let mut text = match (session, is_reviewed) {
        (Some(session), true) => format!("Opened {}. The review of {place} is already open in another tab", session.title),
        (Some(session), false) => format!("Opened {} and the review of {place}", session.title),
        (None, true) => format!("The review of {place} is already open in another tab"),
        (None, false) => format!("Opened the review of {place}"),
    };
    if is_external {
        text += ", in Windows Terminal: this editor has no running Easier Codex extension";
    }
    Ok((text, !is_reviewed))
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

/// Summary: Opens a terminal tab, a review tab, or both, next to this terminal if possible.
/// Input: Without a `session` only the review tab is opened. `profile` is also the shell a review tab leaves behind.
/// Output: Whether the editor window of this terminal opened them. Windows Terminal did otherwise.
fn open_tabs(
    home: &Path,
    folder: &Path,
    profile: &Profile,
    session: Option<&Session>,
    has_review: bool,
) -> Result<bool> {
    let spec = TabSpec {
        folder: folder.to_owned(),
        profile: profile.clone(),
        commands: session.map(|s| s.commands.clone()).unwrap_or_default(),
    };
    let tabs = home.join("tabs");
    fs::create_dir_all(&tabs)?;
    forget_old_tabs(&tabs);
    let id = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    let file = tabs.join(format!("{id}.json"));
    fs::write(&file, serde_json::to_vec(&spec)?)?;

    let program = std::env::current_exe()?;
    let agent = session.map(|session| ("agent", session.title.clone()));
    let review = has_review.then(|| ("review", format!("Pending: {}", crate::review::name(folder))));
    let tab = |(role, title): (&str, String)| Tab {
        title,
        cwd: folder.to_owned(),
        program: program.clone(),
        args: vec!["__tab".into(), role.into(), file.to_string_lossy().into_owned()],
    };
    let tabs: Vec<Tab> = agent.into_iter().chain(review).map(tab).collect();
    if let Some(host) = editor_host::folder()
        && editor_host::open_tabs(&host, &id.to_string(), &tabs).unwrap_or(false)
    {
        return Ok(true);
    }
    open_in_windows_terminal(profile, &tabs)?;
    Ok(false)
}

/// Notice: `EASIER_WINDOW` names another window than the last used one, for the tests. The variables that mark an
/// editor terminal are removed, because the new tabs may inherit them.
fn open_in_windows_terminal(profile: &Profile, tabs: &[Tab]) -> Result<()> {
    let window = std::env::var("EASIER_WINDOW").unwrap_or_else(|_| "0".into());
    let looks = windows_terminal_profile(profile);
    let mut command = Command::new("wt.exe");
    command.args(["-w", &window]).env_remove(editor_host::VARIABLE).env_remove("TERM_PROGRAM");
    for (index, tab) in tabs.iter().enumerate() {
        if index > 0 {
            command.arg(";");
        }
        command.arg("new-tab");
        if let Some(looks) = &looks {
            command.args(["-p", &escaped(looks)]);
        }
        command.args(["--title", &escaped(&tab.title), "-d", &escaped(&tab.cwd.to_string_lossy())]);
        command.arg(escaped(&tab.program.to_string_lossy())).args(tab.args.iter().map(|arg| escaped(arg)));
    }
    if tabs.len() > 1 {
        command.args([";", "focus-tab", "--previous"]);
    }
    let status = command.status().context("Windows Terminal (wt.exe) was not found")?;
    if !status.success() {
        bail!("Windows Terminal could not open the tabs");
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

/// Summary: Runs the shell of the terminal tab.
/// Output: The exit code of the shell.
/// Notice: Startup commands wait until a review of the folder records edits, so the first edits of an agent are not missed.
pub fn run_agent_tab(spec_file: &Path) -> Result<i32> {
    let spec = read_spec(spec_file)?;
    let home = home_of(spec_file)?;
    if !spec.commands.is_empty() {
        println!("Preparing the review of {} ...", spec.folder.display());
        let started = Instant::now();
        while !is_marked(&home, &spec.folder, Stage::Ready) && started.elapsed() < REVIEW_READY_TIMEOUT {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    run_shell(&spec.folder, &spec.profile, &spec.commands)
}

/// Summary: Runs a shell in this console until it exits.
/// Notice: PowerShell and cmd take startup commands as arguments. Other shells get them typed in, on one line,
/// because a second line would become input of the first command.
pub fn run_shell(folder: &Path, profile: &Profile, commands: &[String]) -> Result<i32> {
    let mut command = Command::new(&profile.program);
    command.current_dir(folder);
    for (key, value) in &profile.env {
        match value {
            Some(value) => command.env(key, value),
            None => command.env_remove(key),
        };
    }
    let mut typed = None;
    match shell_of(profile).as_str() {
        _ if commands.is_empty() => {
            command.args(&profile.args);
        }
        "powershell" | "pwsh" => {
            command.args(profile.args.iter().filter(|arg| !arg.eq_ignore_ascii_case("-noexit")));
            command.args(["-NoExit", "-Command", &commands.join("; ")]);
        }
        "cmd" => {
            command.args(profile.args.iter().filter(|arg| !["/k", "/d"].contains(&arg.to_lowercase().as_str())));
            command.args(["/d", "/k"]);
            raw_arg(&mut command, &format!("\"{}\"", commands.join(" & ")));
        }
        _ => {
            command.args(&profile.args);
            typed = Some(commands.join("; "));
        }
    }
    console::keep_running_on_ctrl_c();
    let mut child = command.spawn().with_context(|| format!("cannot start {}", profile.name))?;
    if let Some(line) = typed {
        console::type_line(&line);
    }
    Ok(child.wait()?.code().unwrap_or(1))
}

#[cfg(windows)]
fn raw_arg(command: &mut Command, arg: &str) {
    std::os::windows::process::CommandExt::raw_arg(command, arg);
}

#[cfg(not(windows))]
fn raw_arg(command: &mut Command, arg: &str) {
    command.arg(arg);
}

#[cfg(windows)]
mod console {
    use windows_sys::Win32::System::Console::{
        GetStdHandle, INPUT_RECORD, INPUT_RECORD_0, KEY_EVENT, KEY_EVENT_RECORD, KEY_EVENT_RECORD_0, STD_INPUT_HANDLE,
        SetConsoleCtrlHandler, WriteConsoleInputW,
    };

    const VK_RETURN: u16 = 0x0d;

    unsafe extern "system" fn ignore(_event: u32) -> i32 {
        1
    }

    /// Notice: A handler is used instead of the ignore flag, because the shell would inherit the flag.
    pub fn keep_running_on_ctrl_c() {
        unsafe { SetConsoleCtrlHandler(Some(ignore), 1) };
    }

    /// Summary: Puts a line and Enter into the console input, as if the user had typed it.
    pub fn type_line(line: &str) {
        let units = line.encode_utf16().chain([u16::from(b'\r')]);
        let records: Vec<INPUT_RECORD> = units
            .flat_map(|unit| [(unit, 1), (unit, 0)])
            .map(|(unit, down)| INPUT_RECORD {
                EventType: KEY_EVENT as u16,
                Event: INPUT_RECORD_0 {
                    KeyEvent: KEY_EVENT_RECORD {
                        bKeyDown: down,
                        wRepeatCount: 1,
                        wVirtualKeyCode: if unit == u16::from(b'\r') { VK_RETURN } else { 0 },
                        wVirtualScanCode: 0,
                        uChar: KEY_EVENT_RECORD_0 { UnicodeChar: unit },
                        dwControlKeyState: 0,
                    },
                },
            })
            .collect();
        let mut written = 0;
        unsafe {
            WriteConsoleInputW(GetStdHandle(STD_INPUT_HANDLE), records.as_ptr(), records.len() as u32, &mut written)
        };
    }
}

#[cfg(not(windows))]
mod console {
    pub fn keep_running_on_ctrl_c() {}
    pub fn type_line(_line: &str) {}
}
