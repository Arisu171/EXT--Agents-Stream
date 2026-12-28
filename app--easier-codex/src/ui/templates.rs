use super::{BLUE, BOLD, DIM, GREEN, LEAF, Pen, SELECTED, edit_line, is_alt, is_ctrl, text_width, typed_char};
use crate::buffer::{Buffer, Move, Pos, col_to_x, fold, x_to_col};
use crate::profiles::{Profile, Template, clean_commands, single_spaced};
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use std::time::{Duration, Instant};

/// Edits reach the session's templates at most this often while the user types.
const KEEP_EVERY: Duration = Duration::from_secs(2);
const LABEL_WIDTH: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Name,
    Shell,
    Commands,
}

/// Summary: What a key in a field asks the surrounding list to do.
pub enum Asked {
    Nothing,
    Above,
    Below,
    Close,
    Save,
}

/// Summary: The three fields below an open template.
/// Notice: `field` is `None` while the row of the template itself is selected.
pub struct TemplateEditor {
    pub id: String,
    pub is_new: bool,
    pub field: Option<Field>,
    name: Buffer,
    shell: String,
    commands: Buffer,
    is_changed: bool,
    kept_at: Instant,
}

impl TemplateEditor {
    pub fn new(template: &Template, is_new: bool) -> Self {
        let mut name = Buffer::new(&template.name);
        name.set_cursor(name.end());
        Self {
            id: template.id.clone(),
            is_new,
            field: Some(Field::Name),
            name,
            shell: template.profile_id.clone(),
            commands: Buffer::new(&template.commands.join("\n")),
            is_changed: false,
            kept_at: Instant::now(),
        }
    }

    pub fn template(&self) -> Template {
        Template {
            id: self.id.clone(),
            name: single_spaced(&self.name.text()),
            profile_id: self.shell.clone(),
            commands: clean_commands(self.commands.lines().iter().map(String::as_str)),
            is_draft: true,
        }
    }

    /// Summary: Returns the edited template when there are edits that were not returned before.
    pub fn take_changes(&mut self) -> Option<Template> {
        if !std::mem::take(&mut self.is_changed) {
            return None;
        }
        self.kept_at = Instant::now();
        Some(self.template())
    }

    pub fn is_due(&self) -> bool {
        self.is_changed && self.kept_at.elapsed() >= KEEP_EVERY
    }

    /// Summary: Selects the last line, for entering the fields from below.
    pub fn enter_last(&mut self) {
        self.field = Some(Field::Commands);
        self.commands.set_cursor(self.commands.end());
    }

    pub fn key(&mut self, key: &KeyEvent, profiles: &[Profile]) -> Asked {
        let Some(field) = self.field else { return Asked::Nothing };
        match key.code {
            KeyCode::Esc => return Asked::Close,
            _ if is_ctrl(key, 'c') => return Asked::Close,
            _ if is_ctrl(key, 'x') || is_ctrl(key, 's') => return Asked::Save,
            KeyCode::Up => return self.up(field),
            KeyCode::Down => return self.down(field),
            KeyCode::Enter if field == Field::Name => self.field = Some(Field::Shell),
            KeyCode::Enter if field == Field::Shell => self.field = Some(Field::Commands),
            _ => {}
        }
        match field {
            Field::Name if key.code == KeyCode::Left && self.name.cursor.col == 0 => return Asked::Above,
            Field::Name => Self::edit(&mut self.name, key, &mut self.is_changed),
            Field::Shell => match key.code {
                KeyCode::Left => self.step_shell(-1, profiles),
                KeyCode::Right => self.step_shell(1, profiles),
                _ => {
                    if let Some(letter) = typed_char(key) {
                        self.find_shell(letter, profiles);
                    }
                }
            },
            Field::Commands if key.code == KeyCode::Enter => {
                self.commands.insert("\n");
                self.is_changed = true;
            }
            Field::Commands => Self::edit(&mut self.commands, key, &mut self.is_changed),
        }
        Asked::Nothing
    }

    fn edit(buffer: &mut Buffer, key: &KeyEvent, is_changed: &mut bool) {
        let before = buffer.text();
        if is_alt(key, 'u') {
            buffer.undo();
        } else if is_alt(key, 'e') {
            buffer.redo();
        } else if key.code != KeyCode::Enter {
            edit_line(buffer, key);
        }
        *is_changed |= buffer.text() != before;
    }

    fn up(&mut self, field: Field) -> Asked {
        match field {
            Field::Name => return Asked::Above,
            Field::Shell => self.field = Some(Field::Name),
            Field::Commands if self.commands.cursor.line == 0 => self.field = Some(Field::Shell),
            Field::Commands => self.commands.go(Move::Up(1)),
        }
        Asked::Nothing
    }

    fn down(&mut self, field: Field) -> Asked {
        match field {
            Field::Name => self.field = Some(Field::Shell),
            Field::Shell => {
                self.field = Some(Field::Commands);
                self.commands.set_cursor(Pos::default());
            }
            Field::Commands if self.commands.cursor.line + 1 == self.commands.lines().len() => return Asked::Below,
            Field::Commands => self.commands.go(Move::Down(1)),
        }
        Asked::Nothing
    }

    fn set_shell(&mut self, profile: &Profile) {
        self.is_changed |= self.shell != profile.name;
        self.shell = profile.name.clone();
    }

    pub fn step_shell(&mut self, step: isize, profiles: &[Profile]) {
        self.field = Some(Field::Shell);
        if profiles.is_empty() {
            return;
        }
        let count = profiles.len() as isize;
        let index = match profiles.iter().position(|p| p.name == self.shell) {
            Some(index) => (index as isize + step).rem_euclid(count),
            None if step < 0 => count - 1,
            None => 0,
        };
        self.set_shell(&profiles[index as usize]);
    }

    /// Summary: Selects the next terminal whose name starts with a letter.
    fn find_shell(&mut self, letter: char, profiles: &[Profile]) {
        let current = profiles.iter().position(|p| p.name == self.shell).map_or(0, |index| index + 1);
        let mut following = profiles.iter().cycle().skip(current).take(profiles.len());
        if let Some(found) = following.find(|p| p.name.chars().next().map(fold) == Some(fold(letter))) {
            self.set_shell(found);
        }
    }

    /// Summary: The rows below the template: the field and its line of text.
    pub fn rows(&self) -> impl Iterator<Item = (Field, usize)> + use<> {
        let commands = (0..self.commands.lines().len()).map(|line| (Field::Commands, line));
        [(Field::Name, 0), (Field::Shell, 0)].into_iter().chain(commands)
    }

    pub fn is_current(&self, field: Field, line: usize) -> bool {
        self.field == Some(field) && (field != Field::Commands || self.commands.cursor.line == line)
    }

    fn buffer(&self, field: Field) -> Option<&Buffer> {
        match field {
            Field::Name => Some(&self.name),
            Field::Commands => Some(&self.commands),
            Field::Shell => None,
        }
    }

    /// Summary: The first visible byte of a line. A line that is too long follows the cursor.
    fn first_visible(&self, field: Field, line: usize, width: usize) -> usize {
        let Some(buffer) = self.buffer(field).filter(|_| self.is_current(field, line)) else { return 0 };
        let text = &buffer.lines()[line];
        let x = col_to_x(text, buffer.cursor.col);
        if x < width { 0 } else { x_to_col(text, x + 2 - width.max(2)) }
    }

    /// Summary: Moves the cursor to the clicked cell of a field.
    pub fn click(&mut self, field: Field, line: usize, x: usize, width: usize) {
        let first = self.first_visible(field, line, width);
        self.field = Some(field);
        let buffer = match field {
            Field::Name => &mut self.name,
            Field::Commands => &mut self.commands,
            Field::Shell => return,
        };
        let line = line.min(buffer.lines().len() - 1);
        let col = first + x_to_col(&buffer.lines()[line][first..], x);
        buffer.set_cursor(Pos { line, col });
    }

    /// Summary: Draws one field line.
    /// Output: The text area, and the arrows of the shell field.
    pub fn draw(
        &self,
        frame: &mut Frame,
        row: Rect,
        (field, line): (Field, usize),
        has_cursor: bool,
        profiles: &[Profile],
    ) -> (Rect, [Rect; 2]) {
        let is_current = self.is_current(field, line);
        let style = if is_current { Style::new().bg(SELECTED) } else { Style::new() };
        frame.buffer_mut().set_style(row, style);
        let mut pen = Pen::new(frame.buffer_mut(), row);
        let label = match field {
            Field::Name => "name",
            Field::Shell => "shell",
            Field::Commands => "cmds",
        };
        pen.put("      ", style);
        let is_first = line == 0;
        pen.put(if is_first { LEAF } else { " " }, style.patch(GREEN));
        pen.put(&format!(" {:<LABEL_WIDTH$}", if is_first { label } else { "" }), style.patch(DIM));
        let area = Rect::new(pen.x, row.y, row.right().saturating_sub(pen.x), 1);

        let Some(buffer) = self.buffer(field) else {
            let previous = pen.put("‹ ", style.patch(BLUE).patch(BOLD));
            pen.put(&self.shell, style);
            let next = pen.put(" ›", style.patch(BLUE).patch(BOLD));
            if !profiles.iter().any(|p| p.name == self.shell) {
                pen.put("  not found, the default terminal is used", style.patch(DIM));
            }
            return (area, [previous, next]);
        };
        let text = &buffer.lines()[line];
        let first = self.first_visible(field, line, area.width as usize);
        pen.put(&text[first..], style);
        if buffer.lines().len() == 1 && text.is_empty() {
            let hint = if field == Field::Name { "a name for open -t" } else { "one command per line" };
            pen.put(hint, style.patch(DIM));
        }
        if is_current && has_cursor {
            let x = area.x + text_width(&text[first..buffer.cursor.col.max(first)]);
            frame.set_cursor_position((x.min(row.right().saturating_sub(1)), row.y));
        }
        (area, [Rect::default(); 2])
    }
}
