use super::{BLUE, DIM, GREEN, Hits, Pen, RED, YELLOW, edit_line, is_alt, is_click, is_ctrl, keep_end, text_width, typed_char, wheel};
use crate::buffer::{Buffer, Move, Pos, col_to_x, glyphs, x_to_col};
use crate::diff::{Block, change_blocks, from_lf, split_lines, to_lf, uses_crlf};
use crate::highlight::{Colors, Highlight};
use crate::review::{Review, read_text};
use anyhow::{Context, Result};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const BACKGROUND: Color = Color::Rgb(40, 44, 52);
const BAR: Color = Color::Rgb(28, 31, 38);
const TEXT: Color = Color::Rgb(200, 205, 214);
const LINE_NUMBER: Color = Color::Rgb(99, 109, 131);
const ADDED: Color = Color::Rgb(32, 66, 46);
const REMOVED: Color = Color::Rgb(82, 38, 44);
const SELECTION: Color = Color::Rgb(66, 86, 122);
const COLORING_TIME: Duration = Duration::from_millis(40);
const HORIZONTAL_MARGIN: usize = 4;

const HELP: &str = "\
Review
  Ctrl+Enter, F5         accept this change and go to the next one
  Shift+Enter, Shift+F5  accept the file and go to the next pending file
  Ctrl+Delete, F6        reject this change
  Shift+Delete, Shift+F6 reject the file
  F9, Shift+F9           undo the last reviewed change, or the whole file
  F7, Shift+F7           next, previous change
  Alt+L, Alt+H           next, previous pending file

File
  Ctrl+X, Ctrl+S         save
  Esc, Ctrl+O            back to the list

Editing, as in nano
  Ctrl+K, Ctrl+U         cut the line or selection, paste
  Alt+6                  copy the line or selection
  Alt+A, Shift+arrows    start or extend a selection
  Alt+U, Alt+E           undo, redo typing
  Ctrl+W, Alt+W          search, search again
  Ctrl+\\                 replace
  Ctrl+_, Alt+G          go to a line
  Ctrl+C                 show the cursor position
  Ctrl+A, Ctrl+E         start, end of the line
  Ctrl+Y, Ctrl+V         page up, page down
  Alt+\\, Alt+/           first, last line
  Ctrl+Left, Ctrl+Right  previous, next word
  Ctrl+D, Ctrl+H         delete right, left";

/// Summary: What the editor asks its owner to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Leave,
    Save,
    Overwrite,
    Discard,
    AcceptBlock,
    RejectBlock,
    UndoBlock,
    AcceptFile,
    RejectFile,
    UndoFile,
    NextBlock,
    PreviousBlock,
    NextFile,
    PreviousFile,
}

/// Summary: State of the pending list that the toolbar shows.
pub struct Toolbar {
    pub file: usize,
    pub files: usize,
    pub can_undo_block: bool,
    pub can_undo_file: bool,
}

enum Row {
    Line(usize),
    Removed { block: usize, index: usize },
}

enum Reveal {
    Caret,
    Block(usize),
}

enum Dialog {
    Search(Buffer),
    ReplaceFind(Buffer),
    ReplaceWith(String, Buffer),
    ReplaceOne(Replacing),
    GoToLine(Buffer),
    /// Asks whether to save before the action.
    SaveFirst(Action),
    /// Asks whether to replace a version on disk that was never shown.
    Overwrite,
    Help(usize),
}

struct Replacing {
    find: String,
    with: String,
    found: (Pos, Pos),
    origin: Pos,
    has_wrapped: bool,
    count: usize,
}

/// Summary: Full-screen editor of one file, with its pending changes drawn into the text.
/// Notice: The cursor is not placed when a file opens, so the change counter starts at 0.
pub struct Editor {
    pub path: PathBuf,
    title: String,
    buffer: Buffer,
    is_crlf: bool,
    disk: String,
    before: Option<String>,
    blocks: Vec<Block>,
    removed_colors: Vec<Option<Vec<Colors>>>,
    rows: Vec<Row>,
    line_rows: Vec<usize>,
    highlight: Highlight,
    is_colored: bool,
    has_caret: bool,
    hover: Option<usize>,
    drag_from: Option<Pos>,
    reveal: Option<Reveal>,
    top: usize,
    left: usize,
    body: Rect,
    gutter: u16,
    dialog: Option<Dialog>,
    last_search: String,
    clipboard: String,
    is_cutting: bool,
    is_shift_selecting: bool,
    after_save: Option<Action>,
    changed_outside: bool,
    message: Option<(String, Style)>,
    hits: Hits<Action>,
}

/// Summary: Result of comparing the editor with the disk.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Sync {
    Same,
    Reloaded,
    Deleted,
}

impl Editor {
    pub fn open(review: &Review, path: &Path, title: String) -> Result<Self> {
        let disk = read_text(path)?.with_context(|| format!("{title} no longer exists"))?;
        let text = to_lf(&disk);
        let mut editor = Self {
            path: path.to_owned(),
            title,
            buffer: Buffer::new(&text),
            is_crlf: uses_crlf(&disk),
            disk,
            before: review.snapshot(path)?.map(|s| to_lf(&s.content)),
            blocks: Vec::new(),
            removed_colors: Vec::new(),
            rows: Vec::new(),
            line_rows: Vec::new(),
            highlight: Highlight::new(path, text.lines().next().unwrap_or_default()),
            is_colored: false,
            has_caret: false,
            hover: None,
            drag_from: None,
            reveal: Some(Reveal::Block(0)),
            top: 0,
            left: 0,
            body: Rect::default(),
            gutter: 0,
            dialog: None,
            last_search: String::new(),
            clipboard: String::new(),
            is_cutting: false,
            is_shift_selecting: false,
            after_save: None,
            changed_outside: false,
            message: None,
            hits: Hits::default(),
        };
        editor.refresh_rows();
        Ok(editor)
    }

    pub fn say(&mut self, text: impl Into<String>, is_error: bool) {
        self.message = Some((text.into(), if is_error { RED } else { BLUE }));
    }

    pub fn is_modified(&self) -> bool {
        self.buffer.is_modified()
    }

    pub fn is_changed_outside(&self) -> bool {
        self.changed_outside
    }

    pub fn ask_save_before(&mut self, action: Action) {
        self.dialog = Some(Dialog::SaveFirst(action));
    }

    pub fn ask_overwrite(&mut self) {
        self.dialog = Some(Dialog::Overwrite);
    }

    pub fn text(&self) -> String {
        self.buffer.text()
    }

    pub fn is_crlf(&self) -> bool {
        self.is_crlf
    }

    pub fn save(&mut self, review: &Review) -> Result<()> {
        let content = from_lf(&self.buffer.text(), self.is_crlf);
        review.save(&self.path, &content)?;
        self.disk = content;
        self.changed_outside = false;
        self.buffer.mark_saved();
        Ok(())
    }

    pub fn discard(&mut self) {
        self.buffer.reload(&to_lf(&self.disk));
        self.refresh_rows();
    }

    /// Summary: Takes over what other programs and tabs changed.
    /// Notice: Unsaved typing is never replaced; the difference is reported when saving.
    pub fn sync(&mut self, review: &Review) -> Result<Sync> {
        let Some(disk) = read_text(&self.path)? else { return Ok(Sync::Deleted) };
        let before = review.snapshot(&self.path)?.map(|s| to_lf(&s.content));
        let mut found = Sync::Same;
        if before != self.before {
            self.before = before;
            found = Sync::Reloaded;
        }
        if disk != self.disk {
            if self.buffer.is_modified() {
                self.changed_outside = true;
            } else {
                self.is_crlf = uses_crlf(&disk);
                self.buffer.reload(&to_lf(&disk));
                self.disk = disk;
                found = Sync::Reloaded;
            }
        }
        if found == Sync::Reloaded {
            self.hover = None;
            self.refresh_rows();
        }
        Ok(found)
    }

    /// Summary: Compares the text with the before-image again and lays out the rows.
    fn refresh_rows(&mut self) {
        if let Some(line) = self.buffer.take_changed_line() {
            self.highlight.forget_from(line);
        }
        let lines = self.buffer.lines();
        self.blocks = match &self.before {
            Some(before) => {
                let current: Vec<&str> = lines.iter().map(String::as_str).collect();
                change_blocks(&split_lines(before), &current)
            }
            None => Vec::new(),
        };
        self.removed_colors = vec![None; self.blocks.len()];
        self.rows.clear();
        self.line_rows.clear();
        let mut next = 0;
        for line in 0..=lines.len() {
            while let Some(block) = self.blocks.get(next).filter(|block| block.mod_start == line) {
                self.rows.extend((0..block.removed.len()).map(|index| Row::Removed { block: next, index }));
                next += 1;
            }
            if line < lines.len() {
                self.line_rows.push(self.rows.len());
                self.rows.push(Row::Line(line));
            }
        }
        if self.hover.is_some_and(|block| block >= self.blocks.len()) {
            self.hover = None;
        }
    }

    fn block_line(&self, block: usize) -> usize {
        self.blocks[block].mod_start.min(self.buffer.lines().len() - 1)
    }

    /// Summary: The change that the counter shows and that accept and reject act on.
    /// Notice: The change below the mouse wins; otherwise it is the last one that starts at or above the cursor.
    pub fn current_block(&self) -> Option<usize> {
        self.hover.or_else(|| {
            let line = self.has_caret.then_some(self.buffer.cursor.line)?;
            (0..self.blocks.len()).rev().find(|block| self.block_line(*block) <= line)
        })
    }

    pub fn block(&self, index: usize) -> Option<&Block> {
        self.blocks.get(index)
    }

    pub fn block_count(&self) -> usize {
        self.blocks.len()
    }

    pub fn go_to_block(&mut self, block: usize) {
        if block < self.blocks.len() {
            self.buffer.set_cursor(Pos { line: self.block_line(block), col: 0 });
            self.has_caret = true;
            self.hover = None;
            self.reveal = Some(Reveal::Block(block));
        }
    }

    pub fn step_block(&mut self, forward: bool) {
        let count = self.blocks.len();
        if count == 0 {
            return;
        }
        self.go_to_block(match (self.current_block(), forward) {
            (None, true) => 0,
            (None, false) => count - 1,
            (Some(block), true) => (block + 1) % count,
            (Some(block), false) => (block + count - 1) % count,
        });
    }

    fn block_rows(&self, block: usize) -> (usize, usize) {
        let first = self.line_rows.get(self.blocks[block].mod_start).copied().unwrap_or(self.rows.len());
        (first - self.blocks[block].removed.len(), first + self.blocks[block].added.len())
    }

    fn block_of_row(&self, row: usize) -> Option<usize> {
        match self.rows.get(row)? {
            Row::Removed { block, .. } => Some(*block),
            Row::Line(line) => self.block_of_line(*line),
        }
    }

    fn block_of_line(&self, line: usize) -> Option<usize> {
        let after = self.blocks.partition_point(|block| block.mod_start <= line);
        let block = after.checked_sub(1)?;
        (line < self.blocks[block].mod_start + self.blocks[block].added.len()).then_some(block)
    }

    fn first_visible_line(&self) -> usize {
        let visible = self.rows.iter().skip(self.top);
        visible.filter_map(|row| if let Row::Line(line) = row { Some(*line) } else { None }).next().unwrap_or(0)
    }

    pub fn key(&mut self, key: KeyEvent) -> Option<Action> {
        self.message = None;
        if let Some(dialog) = self.dialog.take() {
            return self.dialog_key(dialog, key);
        }
        let was_cutting = std::mem::take(&mut self.is_cutting);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let action = match key.code {
            KeyCode::Esc => Action::Leave,
            _ if is_ctrl(&key, 'o') => Action::Leave,
            _ if is_ctrl(&key, 'x') || is_ctrl(&key, 's') => Action::Save,
            KeyCode::Enter if ctrl => Action::AcceptBlock,
            _ if is_ctrl(&key, 'j') => Action::AcceptBlock,
            KeyCode::Enter if shift || alt => Action::AcceptFile,
            KeyCode::Delete if ctrl => Action::RejectBlock,
            KeyCode::Delete if shift => Action::RejectFile,
            KeyCode::F(5) => if shift { Action::AcceptFile } else { Action::AcceptBlock },
            KeyCode::F(6) => if shift { Action::RejectFile } else { Action::RejectBlock },
            KeyCode::F(7) => if shift { Action::PreviousBlock } else { Action::NextBlock },
            KeyCode::F(9) => if shift { Action::UndoFile } else { Action::UndoBlock },
            _ if is_alt(&key, 'l') => Action::NextFile,
            _ if is_alt(&key, 'h') => Action::PreviousFile,
            _ => {
                self.edit_key(key, was_cutting);
                return None;
            }
        };
        Some(action)
    }

    fn edit_key(&mut self, key: KeyEvent, was_cutting: bool) {
        if is_ctrl(&key, 'g') || key.code == KeyCode::F(1) {
            self.dialog = Some(Dialog::Help(0));
            return;
        }
        if let Some(to) = self.movement(&key) {
            let extends = key.modifiers.contains(KeyModifiers::SHIFT) && !matches!(key.code, KeyCode::Char(_));
            self.move_caret(to, extends);
            return;
        }
        if is_ctrl(&key, 'w') {
            self.dialog = Some(Dialog::Search(Buffer::new("")));
        } else if is_ctrl(&key, '\\') || is_alt(&key, 'r') {
            self.dialog = Some(Dialog::ReplaceFind(Buffer::new("")));
        } else if is_alt(&key, 'w') {
            self.search_again();
        } else if is_ctrl(&key, '_') || is_ctrl(&key, '-') || is_ctrl(&key, '/') || is_alt(&key, 'g') {
            self.dialog = Some(Dialog::GoToLine(Buffer::new("")));
        } else if is_alt(&key, 'u') || is_ctrl(&key, 'z') {
            self.change_text(|buffer| buffer.undo());
        } else if is_alt(&key, 'e') {
            self.change_text(|buffer| buffer.redo());
        } else if !self.has_caret {
            if typed_char(&key).is_some() || matches!(key.code, KeyCode::Enter | KeyCode::Backspace | KeyCode::Tab) {
                self.say("Press an arrow key or click in the text to place the cursor", false);
            }
        } else {
            self.edit_at_caret(key, was_cutting);
        }
    }

    fn edit_at_caret(&mut self, key: KeyEvent, was_cutting: bool) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if is_ctrl(&key, 'k') || is_alt(&key, '6') {
            let (start, end) = self.buffer.cut_range();
            let text = self.buffer.slice(start, end);
            let is_cut = is_ctrl(&key, 'k');
            if was_cutting && is_cut { self.clipboard.push_str(&text) } else { self.clipboard = text }
            self.is_cutting = is_cut;
            if is_cut {
                self.change_text(|buffer| buffer.replace(start, end, ""));
            } else {
                self.buffer.mark = None;
                self.say("Copied", false);
            }
        } else if is_ctrl(&key, 'u') {
            let text = self.clipboard.clone();
            self.change_text(|buffer| buffer.insert(&text));
        } else if is_alt(&key, 'a') || is_ctrl(&key, '6') {
            let mark = if self.buffer.mark.is_some() { None } else { Some(self.buffer.cursor) };
            self.buffer.mark = mark;
            self.say(if mark.is_some() { "Mark set" } else { "Mark unset" }, false);
        } else if is_ctrl(&key, 'c') {
            let (cursor, count) = (self.buffer.cursor, self.buffer.lines().len());
            let col = self.buffer.lines()[cursor.line][..cursor.col].chars().count() + 1;
            self.say(format!("line {}/{count}, col {col}", cursor.line + 1), false);
        } else if key.code == KeyCode::Backspace && ctrl {
            self.change_text(Buffer::delete_word_left);
        } else if key.code == KeyCode::Backspace || is_ctrl(&key, 'h') {
            self.change_text(Buffer::backspace);
        } else if key.code == KeyCode::Delete || is_ctrl(&key, 'd') {
            self.change_text(Buffer::delete);
        } else if key.code == KeyCode::Enter || is_ctrl(&key, 'm') {
            self.change_text(|buffer| buffer.insert("\n"));
        } else if key.code == KeyCode::Tab {
            self.change_text(|buffer| buffer.insert("\t"));
        } else if let Some(c) = typed_char(&key) {
            self.change_text(|buffer| buffer.insert(&c.to_string()));
        }
    }

    fn change_text<T>(&mut self, change: impl FnOnce(&mut Buffer) -> T) {
        change(&mut self.buffer);
        self.has_caret = true;
        self.hover = None;
        self.reveal = Some(Reveal::Caret);
        self.refresh_rows();
    }

    fn movement(&self, key: &KeyEvent) -> Option<Move> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let page = (self.body.height as usize).saturating_sub(2).max(1);
        Some(match key.code {
            KeyCode::Left if ctrl => Move::WordLeft,
            KeyCode::Right if ctrl => Move::WordRight,
            KeyCode::Home if ctrl => Move::Top,
            KeyCode::End if ctrl => Move::Bottom,
            KeyCode::Left => Move::Left,
            KeyCode::Right => Move::Right,
            KeyCode::Up => Move::Up(1),
            KeyCode::Down => Move::Down(1),
            KeyCode::Home => Move::Home,
            KeyCode::End => Move::End,
            KeyCode::PageUp => Move::Up(page),
            KeyCode::PageDown => Move::Down(page),
            _ if is_ctrl(key, 'b') => Move::Left,
            _ if is_ctrl(key, 'f') => Move::Right,
            _ if is_ctrl(key, 'p') => Move::Up(1),
            _ if is_ctrl(key, 'n') => Move::Down(1),
            _ if is_ctrl(key, 'a') => Move::Home,
            _ if is_ctrl(key, 'e') => Move::End,
            _ if is_ctrl(key, 'y') => Move::Up(page),
            _ if is_ctrl(key, 'v') => Move::Down(page),
            _ if is_alt(key, '\\') => Move::Top,
            _ if is_alt(key, '/') => Move::Bottom,
            _ => return None,
        })
    }

    /// Notice: The first movement only shows the cursor, at the top of the visible text.
    fn move_caret(&mut self, to: Move, extends: bool) {
        self.hover = None;
        self.reveal = Some(Reveal::Caret);
        if !self.has_caret {
            self.has_caret = true;
            self.buffer.set_cursor(Pos { line: self.first_visible_line(), col: 0 });
            if !matches!(to, Move::Top | Move::Bottom) {
                return;
            }
        }
        if extends {
            self.buffer.mark = self.buffer.mark.or(Some(self.buffer.cursor));
            self.is_shift_selecting = true;
        } else if self.is_shift_selecting {
            self.buffer.mark = None;
            self.is_shift_selecting = false;
        }
        self.buffer.go(to);
    }

    fn search_again(&mut self) {
        if self.last_search.is_empty() {
            self.dialog = Some(Dialog::Search(Buffer::new("")));
            return;
        }
        let mut from = Pos { line: self.first_visible_line(), col: 0 };
        if self.has_caret {
            self.buffer.mark = None;
            self.buffer.go(Move::Right);
            from = self.buffer.cursor;
            self.buffer.go(Move::Left);
        }
        match self.buffer.find(&self.last_search, from) {
            Some((start, _)) => {
                self.buffer.set_cursor(start);
                self.has_caret = true;
                self.hover = None;
                self.reveal = Some(Reveal::Caret);
            }
            None => self.say(format!("\"{}\" not found", self.last_search), true),
        }
    }

    fn dialog_key(&mut self, dialog: Dialog, key: KeyEvent) -> Option<Action> {
        let is_cancel = key.code == KeyCode::Esc || is_ctrl(&key, 'c');
        let is_enter = key.code == KeyCode::Enter;
        let answer = typed_char(&key).map(|c| c.to_ascii_lowercase());
        match dialog {
            Dialog::Help(offset) => match key.code {
                KeyCode::Up => self.dialog = Some(Dialog::Help(offset.saturating_sub(1))),
                KeyCode::Down => self.dialog = Some(Dialog::Help(offset + 1)),
                _ => {}
            },
            Dialog::SaveFirst(action) => match answer {
                Some('y') => return Some(self.save_then(action)),
                Some('n') => {
                    self.after_save = Some(action);
                    return Some(Action::Discard);
                }
                _ if is_cancel => self.after_save = None,
                _ => self.dialog = Some(Dialog::SaveFirst(action)),
            },
            Dialog::Overwrite => match answer {
                Some('y') => return Some(Action::Overwrite),
                _ if is_cancel || answer == Some('n') => self.after_save = None,
                _ => self.dialog = Some(Dialog::Overwrite),
            },
            _ if is_cancel => {
                if let Dialog::ReplaceOne(state) = dialog {
                    self.end_replacing(&state);
                }
            }
            Dialog::Search(input) if is_enter => {
                if !input.text().is_empty() {
                    self.last_search = input.text();
                }
                self.search_again();
            }
            Dialog::ReplaceFind(input) if is_enter => {
                if !input.text().is_empty() {
                    self.last_search = input.text();
                }
                if !self.last_search.is_empty() {
                    self.dialog = Some(Dialog::ReplaceWith(self.last_search.clone(), Buffer::new("")));
                }
            }
            Dialog::ReplaceWith(find, input) if is_enter => {
                let line = self.first_visible_line();
                let origin = if self.has_caret { self.buffer.cursor } else { Pos { line, col: 0 } };
                let found = (origin, origin);
                let state = Replacing { find, with: input.text(), found, origin, has_wrapped: false, count: 0 };
                self.next_replacement(state, origin);
            }
            Dialog::GoToLine(input) if is_enter => {
                let text = input.text();
                let mut numbers = text.split([',', ' ', ':']).filter(|part| !part.is_empty()).map(str::parse::<usize>);
                match numbers.next() {
                    Some(Ok(line)) => {
                        let line = line.clamp(1, self.buffer.lines().len()) - 1;
                        let column = numbers.next().and_then(Result::ok).unwrap_or(1).max(1);
                        let col = self.buffer.lines()[line].char_indices().nth(column - 1);
                        let col = col.map_or(self.buffer.lines()[line].len(), |(at, _)| at);
                        self.buffer.set_cursor(Pos { line, col });
                        self.has_caret = true;
                        self.hover = None;
                        self.reveal = Some(Reveal::Caret);
                    }
                    _ => self.say("Enter a line number, or line,column", true),
                }
            }
            Dialog::Search(mut input) => {
                edit_line(&mut input, &key);
                self.dialog = Some(Dialog::Search(input));
            }
            Dialog::ReplaceFind(mut input) => {
                edit_line(&mut input, &key);
                self.dialog = Some(Dialog::ReplaceFind(input));
            }
            Dialog::ReplaceWith(find, mut input) => {
                edit_line(&mut input, &key);
                self.dialog = Some(Dialog::ReplaceWith(find, input));
            }
            Dialog::GoToLine(mut input) => {
                edit_line(&mut input, &key);
                self.dialog = Some(Dialog::GoToLine(input));
            }
            Dialog::ReplaceOne(mut state) => match answer {
                Some('y') => {
                    self.replace_found(&mut state);
                    let from = self.buffer.cursor;
                    self.next_replacement(state, from);
                }
                Some('n') => {
                    let from = state.found.1;
                    self.next_replacement(state, from);
                }
                Some('a') => {
                    loop {
                        self.replace_found(&mut state);
                        match self.find_replacement(&mut state, self.buffer.cursor) {
                            true => continue,
                            false => break,
                        }
                    }
                    self.end_replacing(&state);
                }
                _ => self.dialog = Some(Dialog::ReplaceOne(state)),
            },
        }
        None
    }

    fn save_then(&mut self, action: Action) -> Action {
        self.after_save = Some(action);
        Action::Save
    }

    /// Summary: The action that waited for the answer about unsaved text.
    pub fn take_waiting_action(&mut self) -> Option<Action> {
        self.after_save.take()
    }

    fn replace_found(&mut self, state: &mut Replacing) {
        let (start, end) = state.found;
        if start.line == state.origin.line && start < state.origin {
            state.origin.col = (state.origin.col + state.with.len()).saturating_sub(end.col - start.col);
        }
        let with = state.with.clone();
        self.change_text(|buffer| buffer.replace(start, end, &with));
        state.count += 1;
    }

    /// Output: false when every match from the origin around to the origin was visited.
    fn find_replacement(&mut self, state: &mut Replacing, from: Pos) -> bool {
        let Some(found) = self.buffer.find(&state.find, from) else { return false };
        if found.0 < from {
            if state.has_wrapped {
                return false;
            }
            state.has_wrapped = true;
        }
        state.found = found;
        !(state.has_wrapped && found.0 >= state.origin)
    }

    fn next_replacement(&mut self, mut state: Replacing, from: Pos) {
        if !self.find_replacement(&mut state, from) {
            self.end_replacing(&state);
            return;
        }
        self.buffer.set_cursor(state.found.1);
        self.buffer.mark = Some(state.found.0);
        self.has_caret = true;
        self.hover = None;
        self.reveal = Some(Reveal::Caret);
        self.dialog = Some(Dialog::ReplaceOne(state));
    }

    fn end_replacing(&mut self, state: &Replacing) {
        self.buffer.mark = None;
        self.say(format!("Replaced {} of \"{}\"", state.count, state.find), false);
    }

    pub fn mouse(&mut self, mouse: MouseEvent) -> Option<Action> {
        let is_in_body = self.body.contains((mouse.column, mouse.row).into());
        let row = self.top + mouse.row.saturating_sub(self.body.y) as usize;
        let steps = wheel(&mouse);
        if steps != 0 {
            if let Some(Dialog::Help(offset)) = &mut self.dialog {
                *offset = offset.saturating_add_signed(steps);
                return None;
            }
            self.top = self.top.saturating_add_signed(steps).min(self.rows.len().saturating_sub(1));
            self.reveal = None;
            let row = self.top + mouse.row.saturating_sub(self.body.y) as usize;
            self.hover = self.block_of_row(row).filter(|_| is_in_body);
            return None;
        }
        if self.dialog.is_some() {
            return None;
        }
        match mouse.kind {
            MouseEventKind::Moved => self.hover = self.block_of_row(row).filter(|_| is_in_body),
            MouseEventKind::Drag(MouseButton::Left) => {
                if let Some(from) = self.drag_from {
                    self.buffer.cursor = self.pos_at(mouse, row);
                    self.buffer.mark = Some(from);
                    self.is_shift_selecting = true;
                    self.reveal = Some(Reveal::Caret);
                }
            }
            MouseEventKind::Up(_) => self.drag_from = None,
            _ if is_click(&mouse) && is_in_body => {
                self.message = None;
                let pos = self.pos_at(mouse, row);
                self.buffer.set_cursor(pos);
                self.has_caret = true;
                self.drag_from = Some(pos);
                self.hover = self.block_of_row(row);
            }
            _ if is_click(&mouse) => {
                self.message = None;
                self.hover = None;
                return self.hits.at(&mouse);
            }
            _ => {}
        }
        None
    }

    fn pos_at(&self, mouse: MouseEvent, row: usize) -> Pos {
        let last = self.buffer.lines().len() - 1;
        match self.rows.get(row) {
            None => self.buffer.end(),
            Some(Row::Removed { block, .. }) => Pos { line: self.blocks[*block].mod_start.min(last), col: 0 },
            Some(Row::Line(line)) => {
                let x = mouse.column.saturating_sub(self.body.x + self.gutter) as usize + self.left;
                Pos { line: *line, col: x_to_col(&self.buffer.lines()[*line], x) }
            }
        }
    }

    fn apply_reveal(&mut self) {
        let height = self.body.height as usize;
        let width = self.body.width.saturating_sub(self.gutter) as usize;
        let cursor = self.buffer.cursor;
        match self.reveal.take() {
            Some(Reveal::Block(block)) if block < self.blocks.len() => {
                let (first, end) = self.block_rows(block);
                if first < self.top || end > self.top + height {
                    self.top = first.saturating_sub(height / 4);
                }
                self.left = 0;
            }
            Some(Reveal::Caret) => {
                super::scroll_to(&mut self.top, self.line_rows[cursor.line], height);
                let x = col_to_x(&self.buffer.lines()[cursor.line], cursor.col);
                if x < self.left {
                    self.left = x.saturating_sub(HORIZONTAL_MARGIN);
                } else if width > 0 && x >= self.left + width {
                    self.left = x + 1 + HORIZONTAL_MARGIN - width;
                }
            }
            _ => {}
        }
        self.top = self.top.min(self.rows.len().saturating_sub(1));
    }

    /// Output: true when some visible lines are still waiting for their colours.
    pub fn is_coloring(&self) -> bool {
        !self.is_colored
    }

    pub fn draw(&mut self, frame: &mut Frame, toolbar: &Toolbar) {
        let area = frame.area();
        self.hits.clear();
        if area.height < 5 || area.width < 20 {
            return;
        }
        frame.buffer_mut().set_style(area, Style::new().bg(BACKGROUND).fg(TEXT));
        self.gutter = self.buffer.lines().len().to_string().len() as u16 + 4;
        self.body = Rect::new(area.x, area.y + 1, area.width, area.height - 3);
        self.apply_reveal();
        self.draw_title(frame, Rect { height: 1, ..area });
        self.draw_body(frame);
        let bar = Rect::new(area.x, area.bottom() - 2, area.width, 1);
        self.draw_toolbar(frame, bar, toolbar);
        self.draw_status(frame, Rect { y: bar.y + 1, ..bar });
        if let Some(Dialog::Help(offset)) = &mut self.dialog {
            let lines: Vec<&str> = HELP.lines().collect();
            *offset = (*offset).min(lines.len().saturating_sub(self.body.height as usize));
            frame.buffer_mut().set_style(self.body, Style::reset().bg(BAR).fg(TEXT));
            for y in 0..self.body.height {
                let line = Rect { y: self.body.y + y, height: 1, ..self.body };
                let text = lines.get(*offset + y as usize).copied().unwrap_or_default();
                Pen::new(frame.buffer_mut(), line).put(&format!("  {text:<0$}", area.width as usize), Style::new().fg(TEXT));
            }
        } else if self.dialog.is_none() && self.has_caret {
            let cursor = self.buffer.cursor;
            let x = col_to_x(&self.buffer.lines()[cursor.line], cursor.col);
            let row = self.line_rows[cursor.line];
            let is_visible = row >= self.top && row < self.top + self.body.height as usize && x >= self.left;
            let x = (x.saturating_sub(self.left)) as u16 + self.body.x + self.gutter;
            if is_visible && x < self.body.right() {
                frame.set_cursor_position((x, self.body.y + (row - self.top) as u16));
            }
        }
    }

    fn draw_title(&self, frame: &mut Frame, area: Rect) {
        let bar = Style::new().bg(BAR).fg(TEXT);
        frame.buffer_mut().set_style(area, bar);
        let added: usize = self.blocks.iter().map(|b| b.added.len()).sum();
        let removed: usize = self.blocks.iter().map(|b| b.removed.len()).sum();
        let state = if self.changed_outside {
            " changed on disk "
        } else if self.is_modified() {
            " modified "
        } else {
            ""
        };
        let mut pen = Pen::new(frame.buffer_mut(), area);
        pen.put(&format!(" {} ", keep_end(&self.title, area.width.saturating_sub(34))), bar.patch(super::BOLD));
        pen.put(&format!(" +{added}"), bar.patch(GREEN));
        pen.put(&format!(" -{removed} "), bar.patch(RED));
        pen.put(state, bar.patch(YELLOW));
    }

    fn draw_body(&mut self, frame: &mut Frame) {
        let height = self.body.height as usize;
        let rows = self.top..(self.top + height).min(self.rows.len());
        let last_line = self.rows[rows.clone()].last().map_or(0, |row| match row {
            Row::Line(line) => *line + 1,
            Row::Removed { block, .. } => self.blocks[*block].mod_start,
        });
        let deadline = Instant::now() + COLORING_TIME;
        self.is_colored = self.highlight.prepare(self.buffer.lines(), self.first_visible_line(), last_line, deadline);
        let current = self.current_block();
        let selection = self.buffer.selection();
        for (y, index) in rows.enumerate() {
            let line = Rect::new(self.body.x, self.body.y + y as u16, self.body.width, 1);
            let block = self.block_of_row(index);
            let is_current = block.is_some() && block == current;
            let (background, sign, sign_style) = match (&self.rows[index], block) {
                (Row::Removed { .. }, _) => (REMOVED, "-", RED),
                (Row::Line(_), Some(_)) => (ADDED, "+", GREEN),
                (Row::Line(_), None) => (BACKGROUND, " ", DIM),
            };
            let style = Style::new().bg(background).fg(TEXT);
            frame.buffer_mut().set_style(line, style);
            let number = if let Row::Line(line) = &self.rows[index] { (line + 1).to_string() } else { String::new() };
            let mut pen = Pen::new(frame.buffer_mut(), line);
            pen.put(if is_current { "▌" } else { " " }, style.patch(BLUE));
            pen.put(&format!("{number:>0$} ", self.gutter as usize - 4), style.fg(LINE_NUMBER));
            pen.put(&format!("{sign} "), style.patch(sign_style));
            let area = Rect { x: line.x + self.gutter, width: line.width.saturating_sub(self.gutter), ..line };
            match self.rows[index] {
                Row::Line(number) => {
                    let text = &self.buffer.lines()[number];
                    draw_text(frame, area, self.left, text, self.highlight.line(number), style, |col| {
                        let at = Pos { line: number, col };
                        selection.is_some_and(|(start, end)| at >= start && at < end)
                    });
                }
                Row::Removed { block, index } => {
                    let texts = &self.blocks[block];
                    let is_ready = self.is_colored;
                    let colors = &mut self.removed_colors[block];
                    if colors.is_none() && is_ready {
                        *colors = Some(self.highlight.removed(&texts.removed, texts.mod_start));
                    }
                    let colors = colors.as_ref().map_or(&[][..], |lines| &lines[index]);
                    draw_text(frame, area, self.left, &texts.removed[index], colors, style, |_| false);
                }
            }
        }
    }

    fn draw_toolbar(&mut self, frame: &mut Frame, area: Rect, toolbar: &Toolbar) {
        let bar = Style::new().bg(BAR).fg(TEXT);
        frame.buffer_mut().set_style(area, bar);
        let current = self.current_block();
        let blocks = self.blocks.len();
        let is_pending = self.before.is_some();
        let count = |index: usize, total: usize| format!(" {index} / {total} ");
        let mut pen = Pen::new(frame.buffer_mut(), area);
        let mut button = |text: &str, style: Style, action: Option<Action>, is_enabled: bool| {
            let style = if is_enabled { bar.patch(style) } else { bar.fg(LINE_NUMBER) };
            let area = pen.put(text, style);
            if let Some(action) = action.filter(|_| is_enabled) {
                self.hits.add(area, action);
            }
        };
        button(" change ", DIM, None, true);
        button(" ‹ ", BLUE, Some(Action::PreviousBlock), blocks > 0);
        button(&count(current.map_or(0, |block| block + 1), blocks), Style::new(), None, true);
        button(" › ", BLUE, Some(Action::NextBlock), blocks > 0);
        button("  ✓ ", GREEN, Some(Action::AcceptBlock), current.is_some());
        button("  ✗ ", RED, Some(Action::RejectBlock), current.is_some());
        button("  ↺ ", YELLOW, Some(Action::UndoBlock), toolbar.can_undo_block);
        button("  │  file ", DIM, None, true);
        button(" ‹ ", BLUE, Some(Action::PreviousFile), toolbar.files > 0);
        button(&count(toolbar.file, toolbar.files), Style::new(), None, true);
        button(" › ", BLUE, Some(Action::NextFile), toolbar.files > 0);
        button("  ✓ ", GREEN, Some(Action::AcceptFile), is_pending);
        button("  ✗ ", RED, Some(Action::RejectFile), is_pending);
        button("  ↺ ", YELLOW, Some(Action::UndoFile), toolbar.can_undo_file);
    }

    fn draw_status(&self, frame: &mut Frame, area: Rect) {
        let bar = Style::new().bg(BAR).fg(TEXT);
        frame.buffer_mut().set_style(area, bar);
        let mut pen = Pen::new(frame.buffer_mut(), area);
        let last = if self.last_search.is_empty() { String::new() } else { format!(" [{}]", self.last_search) };
        let (label, input) = match &self.dialog {
            Some(Dialog::Search(input)) => (format!(" Search{last}: "), Some(input)),
            Some(Dialog::ReplaceFind(input)) => (format!(" Search to replace{last}: "), Some(input)),
            Some(Dialog::ReplaceWith(find, input)) => (format!(" Replace \"{find}\" with: "), Some(input)),
            Some(Dialog::GoToLine(input)) => (" Go to line, column: ".into(), Some(input)),
            Some(Dialog::ReplaceOne(_)) => (" Replace this one?  Y yes   N no   A all   Esc stop".into(), None),
            Some(Dialog::SaveFirst(_)) => (" Save the changes?  Y yes   N no   Esc cancel".into(), None),
            Some(Dialog::Overwrite) => {
                (" The file changed on disk. Overwrite it?  Y yes   N or Esc cancel".into(), None)
            }
            Some(Dialog::Help(_)) => (" ↑↓ scroll   any other key: close".into(), None),
            None => {
                match &self.message {
                    Some((text, style)) => pen.put(&format!(" {text}"), bar.patch(*style)),
                    None => pen.put(
                        " Ctrl+Enter accept   Shift+Enter accept file   F7 next   Ctrl+X save   Esc back   Ctrl+G help",
                        bar.fg(LINE_NUMBER),
                    ),
                };
                return;
            }
        };
        pen.put(&label, bar.patch(YELLOW));
        if let Some(input) = input {
            let text = &input.lines()[0];
            let room = area.right().saturating_sub(pen.x + 1) as usize;
            let cursor = col_to_x(text, input.cursor.col);
            let start = x_to_col(text, cursor.saturating_sub(room));
            let x = pen.x + text_width(&text[start..input.cursor.col]);
            pen.put(&text[start..], bar);
            frame.set_cursor_position((x.min(area.right() - 1), area.y));
        }
    }
}

fn draw_text(
    frame: &mut Frame,
    area: Rect,
    left: usize,
    text: &str,
    colors: &[(usize, Color)],
    style: Style,
    is_selected: impl Fn(usize) -> bool,
) {
    let mut colors = colors.iter().peekable();
    for glyph in glyphs(text) {
        while colors.next_if(|(end, _)| *end <= glyph.col).is_some() {}
        if glyph.x < left {
            continue;
        }
        let x = area.x as usize + glyph.x - left;
        if x + glyph.width > area.right() as usize {
            break;
        }
        let mut style = style;
        if let Some((_, color)) = colors.peek() {
            style = style.fg(*color);
        }
        if is_selected(glyph.col) {
            style = style.bg(SELECTION);
        }
        let shown = if glyph.text == "\t" { &"    "[..glyph.width] } else { super::printable(glyph.text) };
        frame.buffer_mut().set_string(x as u16, area.y, shown, style);
    }
}
