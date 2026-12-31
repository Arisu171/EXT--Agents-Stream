mod buffer;
mod command;
mod config;
mod diff;
#[path = "editorHost.rs"]
mod editor_host;
mod highlight;
mod install;
mod launch;
mod presence;
mod profiles;
mod review;
mod rules;
mod settings;
mod store;
mod terminal;
mod ui;
mod watch;

use anyhow::{Context, Result, bail};
use command::Request;
use config::Config;
use launch::Session;
use presence::{Stage, is_marked};
use profiles::{Catalog, Profile};
use std::cell::RefCell;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use store::Store;
use ui::Flow;
use ui::chat::{self, Chat, Exits, ReviewView};
use ui::folders::Folders;
use ui::pending::Pending;

const REVIEW_TAB_START: Duration = Duration::from_secs(5);

const USAGE: &str = "\
Easier Codex in the terminal: open agents in any folder and review their edits.

Usage:
  easier [folder]           choose a folder and open terminals in it
  easier new [folder]       open the default terminal in a new tab
  easier open [name]        open a terminal, or a template with -t, in a new tab
  easier edit [name]        change the launch templates
  easier diff [folder]      open the review of a folder
  easier pending [folder]   review a folder in this terminal
  easier install            add the easier command to your PATH
  easier uninstall          remove it again
  easier --version";

fn main() {
    match run() {
        Ok(code) => std::process::exit(code),
        Err(err) => {
            eprintln!("easier: {err:#}");
            std::process::exit(1);
        }
    }
}

fn run() -> Result<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["__tab", spec] => return run_tab(Path::new(spec)),
        ["install"] => install::install()?,
        ["uninstall"] => install::uninstall()?,
        ["--version" | "-V"] => println!("easier {}", env!("CARGO_PKG_VERSION")),
        ["--help" | "-h" | "help"] => println!("{USAGE}"),
        ["pending"] => review_folder(store::home_dir(), &folder_from(".")?)?,
        ["pending", folder] => review_folder(store::home_dir(), &folder_from(folder)?)?,
        ["diff"] => start_session(&folder_from(".")?, None)?,
        ["diff", folder] => start_session(&folder_from(folder)?, None)?,
        ["new"] => start_session(&folder_from(".")?, Some("open"))?,
        ["new", folder] => start_session(&folder_from(folder)?, Some("open"))?,
        ["open", name @ ..] => start_session(&folder_from(".")?, Some(&format!("open {}", name.join(" "))))?,
        ["edit"] => show_home(home_screen(folder_from(".")?)?.with_prompt("/edit "))?,
        ["edit", name @ ..] => {
            show_home(home_screen(folder_from(".")?)?.with_command(&format!("/edit {}", name.join(" "))))?;
        }
        [] => show_home(home_screen(folder_from(".")?)?)?,
        [folder] if !folder.starts_with('-') => show_home(home_screen(folder_from(folder)?)?)?,
        _ => bail!("unknown arguments\n\n{USAGE}"),
    }
    Ok(0)
}

/// Notice: The path is not resolved to its `\\?\` form, which cmd cannot use as a working folder.
fn folder_from(text: &str) -> Result<PathBuf> {
    let folder: PathBuf = std::path::absolute(text)?.components().collect();
    if !folder.is_dir() {
        bail!("{} is not a folder", folder.display());
    }
    Ok(folder)
}

fn open_store(home: PathBuf) -> Result<Arc<Store>> {
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        bail!("this command needs an interactive terminal");
    }
    Ok(Arc::new(Store::open(home)?))
}

fn home_screen(folder: PathBuf) -> Result<Folders> {
    Ok(Folders::new(open_store(store::home_dir())?, folder))
}

fn show_home(screen: Folders) -> Result<()> {
    let _title = ui::WindowTitle::set(ui::folders::TITLE);
    ui::run(Box::new(screen))
}

/// Summary: Does what `open` and `diff` do on the first screen, without showing it.
/// Input: `command` is an `open` command, or `None` to open only the review.
/// Notice: Returns once the review tab runs, so that the next command finds it.
fn start_session(folder: &Path, command: Option<&str>) -> Result<()> {
    let home = store::home_dir();
    let has_tabs = launch::has_tabs();
    if command.is_none() && !has_tabs {
        return review_folder(home, folder);
    }
    let catalog = Catalog::load();
    let (profile, session) = match command {
        None => (catalog.default_profile().context("no terminal was found")?, None),
        Some(command) => match command::resolve(command, &catalog) {
            Some(Request::Open(profile, template)) => (profile, Some(Session::new(profile, template))),
            _ if catalog.profiles.is_empty() => bail!("no terminal was found"),
            _ => bail!("the command {} does not exist", command.trim()),
        },
    };
    if let Some(session) = session.as_ref().filter(|_| !has_tabs) {
        return run_chat(home, folder, profile, session);
    }
    let (message, has_new_review) = launch::open_tab(&home, folder, profile, session.as_ref())?;
    println!("{message}");
    let started = Instant::now();
    while has_new_review && started.elapsed() < REVIEW_TAB_START && !is_marked(&home, folder, Stage::Open) {
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

fn review_folder(home: PathBuf, folder: &Path) -> Result<()> {
    ui::run(Box::new(Pending::new(open_store(home)?, folder.to_owned(), true)))
}

/// Summary: Runs a session and its review in this terminal, without the first screen.
fn run_chat(home: PathBuf, folder: &Path, profile: &Profile, session: &Session) -> Result<()> {
    let store = open_store(home)?;
    let exits = Exits { keys: Config::load(store.home()).0.shortcuts, has_home: false };
    let pending = Rc::new(RefCell::new(Pending::new(store, folder.to_owned(), false)));
    let chat = Chat::new(folder.to_owned(), profile.clone(), session.clone(), pending.clone());
    let review = ReviewView::new(pending, Some(chat.clone()), exits);
    ui::run_from(Box::new(review), Flow::Suspend(chat::show(chat, exits, true)))
}

/// Notice: Quitting a tab with only the review leaves a plain shell, so the tab stays useful.
fn run_tab(spec_file: &Path) -> Result<i32> {
    let spec = launch::read_spec(spec_file)?;
    let home = launch::home_of(spec_file)?;
    if let Some(session) = &spec.session {
        run_chat(home, &spec.folder, &spec.profile, session)?;
        return Ok(0);
    }
    review_folder(home, &spec.folder)?;
    launch::run_shell(&spec.folder, &spec.profile)
}
