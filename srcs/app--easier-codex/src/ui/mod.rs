pub mod chat;
pub mod editor;
pub mod folders;
pub mod pending;
mod templates;

use crate::buffer::{Buffer, Move, Pos, glyphs};
use anyhow::Result;
use crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseEvent,
    MouseEventKind,
};
use crossterm::terminal::{EnterAlternateScreen, LeaveAlternateScreen, SetTitle, disable_raw_mode, enable_raw_mode};
use crossterm::{cursor, execute};
use ratatui::backend::CrosstermBackend;
use ratatui::buffer::Buffer as Cells;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::{Frame, Terminal};
use std::io::Stdout;
use std::time::{Duration, Instant};

const TICK: Duration = Duration::from_millis(100);

pub const DIM: Style = Style::new().fg(Color::DarkGray);
pub const BLUE: Style = Style::new().fg(Color::Rgb(92, 156, 255));
pub const GREEN: Style = Style::new().fg(Color::Rgb(94, 190, 110));
pub const RED: Style = Style::new().fg(Color::Rgb(236, 100, 95));
pub const YELLOW: Style = Style::new().fg(Color::Rgb(224, 180, 80));
pub const BOLD: Style = Style::new().add_modifier(Modifier::BOLD);
pub const SELECTED: Color = Color::Rgb(38, 79, 120);
pub const SELECTED_DIM: Color = Color::Rgb(55, 60, 70);

/// Marker of a row that cannot be opened, as large as the arrows of the rows that can.
pub const LEAF: &str = "⬩";

pub enum Flow {
    Stay,
    Quit,
    Open(Box<dyn View>),
    /// Gives the terminal to other work, then does what it returns.
    Suspend(Suspended),
}

pub type Suspended = Box<dyn FnOnce() -> Result<Flow>>;

pub trait View {
    fn draw(&mut self, frame: &mut Frame);
    fn key(&mut self, key: KeyEvent) -> Result<Flow>;
    fn mouse(&mut self, mouse: MouseEvent) -> Result<Flow>;
    /// Summary: Follows changes that are not input.
    /// Output: `None` when nothing changed. Otherwise the screen is drawn again without waiting for input.
    fn tick(&mut self) -> Result<Option<Flow>>;
    /// Summary: Shows why suspended work failed.
    fn report(&mut self, _problem: String) {}
    /// Summary: Runs whenever the view comes to the front.
    fn shown(&mut self) {}
}

type Screen = Terminal<CrosstermBackend<Stdout>>;

fn restore_terminal() {
    let _ = execute!(std::io::stdout(), DisableMouseCapture, LeaveAlternateScreen, cursor::Show);
    let _ = disable_raw_mode();
}

/// Summary: Names the terminal tab until dropped, then gives it its old name back.
pub struct WindowTitle(String);

impl WindowTitle {
    pub fn set(title: &str) -> Self {
        let previous = Self::keep();
        let _ = execute!(std::io::stdout(), SetTitle(title));
        previous
    }

    /// Summary: Remembers the title without changing it, for a view that sets it again and again.
    pub fn keep() -> Self {
        Self(current_title())
    }
}

impl Drop for WindowTitle {
    fn drop(&mut self) {
        let _ = execute!(std::io::stdout(), SetTitle(&self.0));
    }
}

#[cfg(windows)]
fn current_title() -> String {
    let mut title = [0; 1024];
    let length = unsafe {
        windows_sys::Win32::System::Console::GetConsoleTitleW(title.as_mut_ptr(), title.len() as u32)
    };
    String::from_utf16_lossy(&title[..(length as usize).min(title.len())])
}

/// Notice: Unix terminals do not tell their title; an empty one lets the shell set its own again.
#[cfg(not(windows))]
fn current_title() -> String {
    String::new()
}

fn take_terminal() -> Result<()> {
    enable_raw_mode()?;
    execute!(std::io::stdout(), EnterAlternateScreen, EnableMouseCapture)?;
    enable_modified_enter();
    Ok(())
}

struct RestoreOnDrop;

impl Drop for RestoreOnDrop {
    fn drop(&mut self) {
        restore_terminal();
    }
}

/// Summary: Runs a full-screen view, and the views it opens, until the first one quits.
pub fn run(first: Box<dyn View>) -> Result<()> {
    run_from(first, Flow::Stay)
}

/// Input: `start` happens before the first view is drawn, as if the view had asked for it.
pub fn run_from(first: Box<dyn View>, start: Flow) -> Result<()> {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_terminal();
        default_hook(info);
    }));
    let _restore = RestoreOnDrop;
    take_terminal()?;
    let mut screen: Screen = Terminal::new(CrosstermBackend::new(std::io::stdout()))?;
    let mut views = vec![first];
    let mut is_dirty = true;
    let mut is_busy = false;
    let mut start = Some(start).filter(|start| !matches!(start, Flow::Stay));
    if start.is_none() {
        views[0].shown();
    }
    while let Some(view) = views.last_mut() {
        if is_dirty && start.is_none() {
            screen.draw(|frame| view.draw(frame))?;
        }
        is_dirty = false;
        let has_start = start.is_some();
        let mut flow = start.take().unwrap_or(Flow::Stay);
        let deadline = Instant::now() + if is_busy { Duration::ZERO } else { TICK };
        while matches!(flow, Flow::Stay) && event::poll(deadline.saturating_duration_since(Instant::now()))? {
            is_dirty = true;
            flow = match event::read()? {
                Event::Key(key) if key.kind != KeyEventKind::Release => view.key(plain_alt_gr(key))?,
                Event::Mouse(mouse) => view.mouse(mouse)?,
                _ => Flow::Stay,
            };
            if !event::poll(Duration::ZERO)? {
                break;
            }
        }
        let news = if has_start { None } else { view.tick()? };
        is_busy = news.is_some();
        is_dirty |= is_busy;
        if matches!(flow, Flow::Stay) {
            flow = news.unwrap_or(Flow::Stay);
        }
        if matches!(flow, Flow::Stay) {
            continue;
        }
        is_dirty = true;
        while let Flow::Suspend(work) = flow {
            restore_terminal();
            let result = work();
            take_terminal()?;
            screen.clear()?;
            while event::poll(Duration::ZERO)? {
                event::read()?;
            }
            flow = result.unwrap_or_else(|err| {
                view.report(format!("{err:#}"));
                Flow::Stay
            });
        }
        match flow {
            Flow::Quit => drop(views.pop()),
            Flow::Open(next) => views.push(next),
            Flow::Stay | Flow::Suspend(_) => {}
        }
        if let Some(view) = views.last_mut() {
            view.shown();
        }
    }
    Ok(())
}

/// Notice: Unix terminals report Ctrl+Enter and Shift+Enter only after this request. Windows always does.
#[cfg(not(windows))]
fn enable_modified_enter() {
    use crossterm::event::{KeyboardEnhancementFlags, PushKeyboardEnhancementFlags};
    let flags = KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES;
    let _ = execute!(std::io::stdout(), PushKeyboardEnhancementFlags(flags));
}

#[cfg(windows)]
fn enable_modified_enter() {}

/// Notice: Windows reports AltGr as Ctrl+Alt, so such a character is text and not a shortcut.
fn plain_alt_gr(mut key: KeyEvent) -> KeyEvent {
    if matches!(key.code, KeyCode::Char(_)) && key.modifiers.contains(KeyModifiers::CONTROL | KeyModifiers::ALT) {
        key.modifiers -= KeyModifiers::CONTROL | KeyModifiers::ALT;
    }
    key
}

pub fn is_ctrl(key: &KeyEvent, letter: char) -> bool {
    key.modifiers.contains(KeyModifiers::CONTROL) && matches!(key.code, KeyCode::Char(c) if c.eq_ignore_ascii_case(&letter))
}

pub fn is_alt(key: &KeyEvent, letter: char) -> bool {
    key.modifiers.contains(KeyModifiers::ALT) && matches!(key.code, KeyCode::Char(c) if c.eq_ignore_ascii_case(&letter))
}

pub fn typed_char(key: &KeyEvent) -> Option<char> {
    match key.code {
        KeyCode::Char(c) if !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => Some(c),
        _ => None,
    }
}

/// Summary: Handles the keys that edit text within a line.
/// Output: false when the key means nothing there.
pub fn edit_line(line: &mut Buffer, key: &KeyEvent) -> bool {
    let by_word = key.modifiers.contains(KeyModifiers::CONTROL) || key.modifiers.contains(KeyModifiers::ALT);
    match key.code {
        KeyCode::Left if by_word => line.go(Move::WordLeft),
        KeyCode::Right if by_word => line.go(Move::WordRight),
        KeyCode::Left => line.go(Move::Left),
        KeyCode::Right => line.go(Move::Right),
        KeyCode::Home => line.go(Move::Home),
        KeyCode::End => line.go(Move::End),
        KeyCode::Backspace if by_word => line.delete_word_left(),
        KeyCode::Backspace => line.backspace(),
        KeyCode::Delete if by_word => line.delete_word_right(),
        KeyCode::Delete => line.delete(),
        _ if is_ctrl(key, 'a') => line.go(Move::Home),
        _ if is_ctrl(key, 'e') => line.go(Move::End),
        _ if is_ctrl(key, 'w') => line.delete_word_left(),
        _ if is_ctrl(key, 'u') => line.replace(Pos { col: 0, ..line.cursor }, line.cursor, ""),
        _ if is_ctrl(key, 'k') => {
            let end = line.lines()[line.cursor.line].len();
            line.replace(line.cursor, Pos { col: end, ..line.cursor }, "");
        }
        _ => match typed_char(key) {
            Some(c) => line.insert(&c.to_string()),
            None => return false,
        },
    }
    true
}

/// Summary: Clickable areas of the last drawn frame. Later areas lie on top of earlier ones.
pub struct Hits<T>(Vec<(Rect, T)>);

impl<T: Copy> Default for Hits<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T: Copy> Hits<T> {
    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn add(&mut self, area: Rect, target: T) {
        self.0.push((area, target));
    }

    pub fn at(&self, mouse: &MouseEvent) -> Option<T> {
        let position = (mouse.column, mouse.row).into();
        self.0.iter().rev().find(|(area, _)| area.contains(position)).map(|(_, target)| *target)
    }
}

pub fn is_click(mouse: &MouseEvent) -> bool {
    matches!(mouse.kind, MouseEventKind::Down(event::MouseButton::Left))
}

/// Summary: Returns -3 or 3 rows for the mouse wheel, 0 for other events.
pub fn wheel(mouse: &MouseEvent) -> isize {
    match mouse.kind {
        MouseEventKind::ScrollUp => -3,
        MouseEventKind::ScrollDown => 3,
        _ => 0,
    }
}

/// Summary: Writes text pieces from left to right and clips them at `right`.
pub struct Pen<'a> {
    pub cells: &'a mut Cells,
    pub x: u16,
    pub y: u16,
    pub right: u16,
}

impl<'a> Pen<'a> {
    pub fn new(cells: &'a mut Cells, area: Rect) -> Self {
        Self { cells, x: area.x, y: area.y, right: area.right() }
    }

    /// Output: The area that was written.
    pub fn put(&mut self, text: &str, style: Style) -> Rect {
        let start = self.x;
        for glyph in glyphs(text) {
            let width = glyph.width as u16;
            if self.x + width > self.right {
                self.x = self.right;
                break;
            }
            if glyph.text == "\t" {
                self.cells.set_string(self.x, self.y, " ".repeat(glyph.width), style);
            } else {
                self.cells.set_string(self.x, self.y, printable(glyph.text), style);
            }
            self.x += width;
        }
        Rect::new(start, self.y, self.x - start, 1)
    }
}

/// Summary: Shows control characters as a dot.
pub fn printable(grapheme: &str) -> &str {
    match grapheme {
        _ if grapheme.chars().any(char::is_control) => "·",
        _ => grapheme,
    }
}

pub fn text_width(text: &str) -> u16 {
    glyphs(text).map(|g| g.width as u16).sum()
}

/// Summary: Shortens a text from the left, because the end of a path says the most.
pub fn keep_end(text: &str, width: u16) -> String {
    if text_width(text) <= width {
        return text.to_owned();
    }
    let mut start = text.len();
    let mut used = 1;
    for glyph in glyphs(text).collect::<Vec<_>>().iter().rev() {
        used += glyph.width as u16;
        if used > width {
            break;
        }
        start = glyph.col;
    }
    format!("…{}", &text[start..])
}

/// Summary: Moves a scroll offset as little as possible so that `row` is visible.
pub fn scroll_to(offset: &mut usize, row: usize, height: usize) {
    if row < *offset {
        *offset = row;
    } else if height > 0 && row >= *offset + height {
        *offset = row + 1 - height;
    }
}
