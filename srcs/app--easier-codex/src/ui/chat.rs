use super::pending::Pending;
use super::{Flow, Suspended, View};
use crate::launch::{self, Session};
use crate::profiles::Profile;
use crate::terminal::{Hosted, Left, Shortcuts};
use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent, MouseEvent};
use ratatui::Frame;
use std::cell::{Cell, RefCell};
use std::io::Write;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// A program that ends this soon most likely could not start.
const FAILS_WITHIN: Duration = Duration::from_secs(3);

pub type SharedPending = Rc<RefCell<Pending>>;

/// Summary: A terminal inside `easier`, with the review of its folder.
/// Notice: The program starts when the chat is shown for the first time, because only then the console is free.
pub struct Chat {
    pub title: String,
    pub folder: PathBuf,
    profile: Profile,
    session: Session,
    pending: SharedPending,
    terminal: RefCell<Option<Hosted>>,
    has_failed: Cell<bool>,
    failure: RefCell<Option<String>>,
}

/// Summary: The keys that leave a chat, and whether there is a first screen to go back to.
#[derive(Clone, Copy)]
pub struct Exits {
    pub keys: Shortcuts,
    pub has_home: bool,
}

impl Chat {
    pub fn new(folder: PathBuf, profile: Profile, session: Session, pending: SharedPending) -> Rc<Self> {
        let title = session.title.clone();
        Rc::new(Self { title, folder, profile, session, pending, terminal: RefCell::new(None), has_failed: Cell::new(false), failure: RefCell::default() })
    }

    /// Notice: Also true before the program starts, which happens when the chat is first shown.
    pub fn is_running(&self) -> bool {
        !self.has_failed.get() && self.terminal.borrow().as_ref().is_none_or(|terminal| !terminal.has_ended())
    }

    /// Summary: Why the program ended before it could be used, told once.
    pub fn take_failure(&self) -> Option<String> {
        self.failure.borrow_mut().take()
    }

    /// Notice: Startup commands wait until edits are recorded, so the first edits of an agent are not missed.
    fn start(&self) -> Result<Hosted> {
        if !self.session.commands.is_empty() {
            print!("Preparing the review of {} ...", self.folder.display());
            let _ = std::io::stdout().flush();
            self.pending.borrow_mut().wait_until_ready(launch::REVIEW_READY_TIMEOUT);
            print!("\r\x1b[K");
            let _ = std::io::stdout().flush();
        }
        Hosted::start(&launch::program_of(&self.folder, &self.profile, &self.session))
    }

    fn show(&self, exits: Exits) -> Result<Left> {
        let mut terminal = self.terminal.borrow_mut();
        let is_new = terminal.is_none();
        let terminal = match terminal.as_mut() {
            Some(terminal) => terminal,
            None => terminal.insert(self.start().inspect_err(|_| self.has_failed.set(true))?),
        };
        let keys = [exits.keys.switch, exits.keys.home];
        let count = if exits.has_home { 2 } else { 1 };
        let started = Instant::now();
        let left = terminal.show(&keys[..count], || !self.pending.borrow_mut().follow_until_ready())?;
        if let Some(reason) = terminal.failure().filter(|_| is_new && started.elapsed() < FAILS_WITHIN) {
            *self.failure.borrow_mut() = Some(format!("{} ended right away: {reason}", self.title));
        }
        Ok(left)
    }
}

/// Summary: Gives the terminal to a chat.
/// Output: What the view that asked for it does next. `is_in_review` tells whether that is the review of the chat.
/// Notice: When the program has ended, its review stays open as long as files are pending.
pub fn show(chat: Rc<Chat>, exits: Exits, is_in_review: bool) -> Suspended {
    Box::new(move || {
        let left = chat.show(exits)?;
        let has_review = match left {
            Left::By(key) => key == exits.keys.switch,
            Left::Ended => chat.pending.borrow_mut().has_files(),
        };
        Ok(match (has_review, is_in_review) {
            (true, true) | (false, false) => Flow::Stay,
            (true, false) => Flow::Open(Box::new(ReviewView::new(chat.pending.clone(), Some(chat), exits))),
            (false, true) => Flow::Quit,
        })
    })
}

/// Summary: The review of a folder inside `easier`. Leaving it goes back to its chat, or to the first screen.
pub struct ReviewView {
    pending: SharedPending,
    chat: Option<Rc<Chat>>,
    exits: Exits,
}

impl ReviewView {
    pub fn new(pending: SharedPending, chat: Option<Rc<Chat>>, exits: Exits) -> Self {
        Self { pending, chat, exits }
    }

    fn running_chat(&self) -> Option<Rc<Chat>> {
        self.chat.clone().filter(|chat| chat.is_running())
    }

    fn leave(&self) -> Flow {
        self.running_chat().map_or(Flow::Quit, |chat| Flow::Suspend(show(chat, self.exits, true)))
    }

    fn update_hint(&self) {
        let keys = self.exits.keys;
        let mut hint = match self.running_chat() {
            Some(_) => format!("{}/q terminal", keys.switch),
            None if self.exits.has_home => "q home".to_owned(),
            None => "q quit".to_owned(),
        };
        if self.exits.has_home && self.running_chat().is_some() {
            hint += &format!("   {} home", keys.home);
        }
        self.pending.borrow_mut().set_exit_hint(hint);
    }
}

impl View for ReviewView {
    fn draw(&mut self, frame: &mut Frame) {
        self.pending.borrow_mut().draw(frame);
    }

    fn key(&mut self, key: KeyEvent) -> Result<Flow> {
        if self.exits.has_home && self.exits.keys.home.is(&key) {
            return Ok(Flow::Quit);
        }
        let is_left = self.exits.keys.switch.is(&key) || key.code == KeyCode::Esc && self.pending.borrow().is_list();
        if is_left {
            return Ok(self.leave());
        }
        let flow = self.pending.borrow_mut().key(key)?;
        Ok(if matches!(flow, Flow::Quit) { self.leave() } else { flow })
    }

    fn mouse(&mut self, mouse: MouseEvent) -> Result<Flow> {
        self.pending.borrow_mut().mouse(mouse)
    }

    fn tick(&mut self) -> Result<Option<Flow>> {
        self.pending.borrow_mut().tick()
    }

    fn report(&mut self, problem: String) {
        self.pending.borrow_mut().report(problem);
    }

    fn shown(&mut self) {
        self.update_hint();
        self.pending.borrow_mut().shown();
    }
}
