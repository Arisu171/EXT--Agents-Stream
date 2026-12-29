mod input;
mod screen;

#[cfg(windows)]
mod console;
#[cfg(windows)]
mod pty;

pub use input::{Shortcut, Shortcuts};
use std::path::PathBuf;

/// Summary: The program of a hosted terminal.
/// Notice: `arguments` is the finished rest of the command line, because cmd does not follow the usual quoting rules.
/// `typed` is a line that is typed into the program once it runs.
pub struct Launch {
    pub title: String,
    pub program: PathBuf,
    pub arguments: String,
    pub folder: PathBuf,
    pub env: Vec<(String, Option<String>)>,
    pub typed: Option<String>,
}

/// Summary: Why a hosted terminal is no longer shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Left {
    By(Shortcut),
    Ended,
}

#[cfg(windows)]
pub use hosted::Hosted;
#[cfg(not(windows))]
pub use unsupported::Hosted;

#[cfg(windows)]
mod hosted {
    use super::console::{self, Event, RawConsole};
    use super::input::Input;
    use super::pty::Pty;
    use super::screen::Screen;
    use super::{Launch, Left, Shortcut};
    use anyhow::Result;
    use std::fs::File;
    use std::io::{Read, Write};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::mpsc::{self, Receiver};
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
    use std::time::Duration;

    const CHUNK: usize = 64 * 1024;
    const BUSY_WAIT: Duration = Duration::from_millis(100);
    const IDLE_WAIT: Duration = Duration::from_secs(60);
    const LAST_OUTPUT: Duration = Duration::from_secs(2);

    static NEXT_ID: AtomicU64 = AtomicU64::new(1);
    /// The terminal whose output is still in the main screen of the real one.
    static LAST_SHOWN: AtomicU64 = AtomicU64::new(0);

    /// Summary: A terminal that runs inside this one. It keeps running while it is not shown.
    /// Notice: A thread reads its output, so the program never waits for `easier`.
    pub struct Hosted {
        id: u64,
        title: String,
        pty: Option<Pty>,
        size: (u16, u16),
        exit_code: u32,
        screen: Arc<Mutex<Screen>>,
        is_read: Receiver<()>,
    }

    fn lock(screen: &Mutex<Screen>) -> MutexGuard<'_, Screen> {
        screen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Notice: Prints while the screen is locked, so nothing is printed after the terminal was hidden.
    fn follow(mut output: File, mut input: File, screen: &Mutex<Screen>) {
        let mut chunk = vec![0; CHUNK];
        while let Ok(count @ 1..) = output.read(&mut chunk) {
            let answer = {
                let mut screen = lock(screen);
                let (shown, answer) = screen.read(&chunk[..count]);
                console::write(&shown);
                answer
            };
            if !answer.is_empty() {
                let _ = input.write_all(answer.as_bytes());
            }
        }
    }

    impl Hosted {
        pub fn start(launch: &Launch) -> Result<Self> {
            let size = console::size();
            let (mut pty, output) = Pty::start(launch, size)?;
            let input = pty.input()?;
            let screen = Arc::new(Mutex::new(Screen::new(size)));
            let (sender, is_read) = mpsc::channel();
            let shared = screen.clone();
            std::thread::spawn(move || {
                follow(output, input, &shared);
                let _ = sender.send(());
            });
            if let Some(line) = &launch.typed {
                pty.write(format!("{line}\r").as_bytes())?;
            }
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            Ok(Self { id, title: launch.title.clone(), pty: Some(pty), size, exit_code: 0, screen, is_read })
        }

        pub fn has_ended(&self) -> bool {
            self.pty.as_ref().is_none_or(Pty::has_ended)
        }

        /// Summary: The last line of a program that ended with an error.
        pub fn failure(&self) -> Option<String> {
            (self.pty.is_none() && self.exit_code != 0).then(|| lock(&self.screen).last_line())
        }

        /// Summary: Gives this console to the program until a shortcut is pressed or the program ends.
        /// Input: `idle` runs now and then, for as long as it returns true.
        pub fn show(&mut self, shortcuts: &[Shortcut], mut idle: impl FnMut() -> bool) -> Result<Left> {
            let console = RawConsole::take()?;
            self.fit();
            {
                let mut screen = lock(&self.screen);
                let is_last_shown = LAST_SHOWN.swap(self.id, Ordering::Relaxed) == self.id;
                console::write(screen.show(&self.title, is_last_shown).as_bytes());
            }
            let left = self.pass_input(&console, shortcuts, &mut idle);
            if matches!(left, Ok(Left::Ended)) {
                self.end();
            }
            let mut screen = lock(&self.screen);
            console::write(screen.hide().as_bytes());
            left
        }

        fn pass_input(
            &mut self,
            console: &RawConsole,
            shortcuts: &[Shortcut],
            idle: &mut dyn FnMut() -> bool,
        ) -> Result<Left> {
            let mut input = Input::default();
            let mut is_busy = true;
            loop {
                let Some(pty) = &mut self.pty else { return Ok(Left::Ended) };
                match console.wait(pty.process(), if is_busy { BUSY_WAIT } else { IDLE_WAIT }) {
                    Event::ProgramEnded => return Ok(Left::Ended),
                    Event::Nothing => {
                        pty.write(&input.flush())?;
                        is_busy = is_busy && idle();
                    }
                    Event::Input(units, is_resized) => {
                        let (bytes, shortcut) = input.read(&units, shortcuts);
                        pty.write(&bytes)?;
                        is_busy |= input.is_waiting();
                        if is_resized {
                            self.fit();
                        }
                        if let Some(shortcut) = shortcut {
                            return Ok(Left::By(shortcut));
                        }
                    }
                }
            }
        }

        /// Summary: Gives the program the size of the window.
        fn fit(&mut self) {
            let size = console::size();
            if let Some(pty) = self.pty.as_ref().filter(|_| size != self.size) {
                self.size = size;
                lock(&self.screen).resize(size);
                pty.resize(size);
            }
        }

        /// Notice: Waits for the last output, but not forever, because a program in the background may hold it open.
        fn end(&mut self) {
            if let Some(pty) = self.pty.take() {
                self.exit_code = pty.exit_code();
            }
            let _ = self.is_read.recv_timeout(LAST_OUTPUT);
        }
    }
}

#[cfg(not(windows))]
mod unsupported {
    use super::{Launch, Left, Shortcut};
    use anyhow::{Result, bail};

    /// Summary: Stands in for the hosted terminal on systems without a Windows pseudo console.
    pub struct Hosted;

    impl Hosted {
        pub fn start(_launch: &Launch) -> Result<Self> {
            bail!("terminals can only be opened on Windows")
        }

        pub fn has_ended(&self) -> bool {
            true
        }

        pub fn failure(&self) -> Option<String> {
            None
        }

        pub fn show(&mut self, _shortcuts: &[Shortcut], _idle: impl FnMut() -> bool) -> Result<Left> {
            Ok(Left::Ended)
        }
    }
}
