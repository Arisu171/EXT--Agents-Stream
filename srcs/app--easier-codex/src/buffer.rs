use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

pub const TAB_WIDTH: usize = 4;

/// Summary: A place in a text. `col` is a byte offset at a grapheme boundary.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pos {
    pub line: usize,
    pub col: usize,
}

/// Summary: One grapheme of a line and the terminal cells it covers.
pub struct Glyph<'a> {
    pub col: usize,
    pub text: &'a str,
    pub x: usize,
    pub width: usize,
}

pub fn glyphs(line: &str) -> impl Iterator<Item = Glyph<'_>> {
    let mut x = 0;
    line.grapheme_indices(true).map(move |(col, text)| {
        let width = if text == "\t" { TAB_WIDTH - x % TAB_WIDTH } else { text.width() };
        let glyph = Glyph { col, text, x, width };
        x += width;
        glyph
    })
}

pub fn col_to_x(line: &str, col: usize) -> usize {
    glyphs(line).take_while(|g| g.col < col).last().map_or(0, |g| g.x + g.width)
}

pub fn x_to_col(line: &str, x: usize) -> usize {
    glyphs(line).find(|g| x < g.x + g.width).map_or(line.len(), |g| g.col)
}

struct Edit {
    start: Pos,
    removed: String,
    inserted: String,
    cursor: Pos,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Left,
    Right,
    Up(usize),
    Down(usize),
    WordLeft,
    WordRight,
    Home,
    End,
    Top,
    Bottom,
}

/// Summary: An editable text with a cursor, a selection mark, and its own undo history.
/// Notice: Always holds at least one line. Line breaks are LF; the caller converts when saving.
pub struct Buffer {
    lines: Vec<String>,
    saved: Vec<String>,
    pub cursor: Pos,
    pub mark: Option<Pos>,
    goal_x: Option<usize>,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
    is_typing: bool,
    changed_from: usize,
}

impl Buffer {
    pub fn new(text: &str) -> Self {
        let lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
        Self {
            saved: lines.clone(),
            lines,
            cursor: Pos::default(),
            mark: None,
            goal_x: None,
            undo: Vec::new(),
            redo: Vec::new(),
            is_typing: false,
            changed_from: 0,
        }
    }

    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    pub fn is_modified(&self) -> bool {
        self.lines != self.saved
    }

    pub fn mark_saved(&mut self) {
        self.saved = self.lines.clone();
    }

    /// Summary: Returns the first line changed since the last call, or `None`.
    pub fn take_changed_line(&mut self) -> Option<usize> {
        let line = std::mem::replace(&mut self.changed_from, usize::MAX);
        (line != usize::MAX).then_some(line)
    }

    /// Summary: Replaces the whole text with the version on disk and forgets the undo history.
    /// Notice: The cursor stays on its line of text when lines were added or removed above it.
    pub fn reload(&mut self, text: &str) {
        let new: Vec<String> = text.split('\n').map(str::to_owned).collect();
        let same_start = self.lines.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let same_end = self.lines.iter().rev().zip(new.iter().rev()).take_while(|(a, b)| a == b).count();
        if self.cursor.line >= same_start && self.lines.len() - self.cursor.line <= same_end {
            self.cursor.line = new.len() - (self.lines.len() - self.cursor.line);
        }
        let cursor = self.cursor;
        *self = Self { changed_from: self.changed_from.min(same_start), ..Self::new(text) };
        self.cursor = self.clamp(cursor);
    }

    fn clamp(&self, pos: Pos) -> Pos {
        let line = pos.line.min(self.lines.len() - 1);
        let text = &self.lines[line];
        let col = if pos.col >= text.len() { text.len() } else { glyphs(text).take_while(|g| g.col <= pos.col).last().map_or(0, |g| g.col) };
        Pos { line, col }
    }

    pub fn end(&self) -> Pos {
        Pos { line: self.lines.len() - 1, col: self.lines[self.lines.len() - 1].len() }
    }

    pub fn slice(&self, start: Pos, end: Pos) -> String {
        if start.line == end.line {
            return self.lines[start.line][start.col..end.col].to_owned();
        }
        let mut out = self.lines[start.line][start.col..].to_owned();
        for line in &self.lines[start.line + 1..end.line] {
            out.push('\n');
            out.push_str(line);
        }
        out.push('\n');
        out.push_str(&self.lines[end.line][..end.col]);
        out
    }

    fn apply(&mut self, start: Pos, end: Pos, text: &str) -> Pos {
        let head = &self.lines[start.line][..start.col];
        let tail = &self.lines[end.line][end.col..];
        let joined = format!("{head}{text}{tail}");
        let new: Vec<String> = joined.split('\n').map(str::to_owned).collect();
        let last = start.line + new.len() - 1;
        let col = new[new.len() - 1].len() - tail.len();
        self.lines.splice(start.line..=end.line, new);
        self.changed_from = self.changed_from.min(start.line);
        Pos { line: last, col }
    }

    /// Summary: Replaces a range as one undoable edit and moves the cursor behind the new text.
    pub fn replace(&mut self, start: Pos, end: Pos, text: &str) {
        let removed = self.slice(start, end);
        if removed.is_empty() && text.is_empty() {
            return;
        }
        let cursor = self.cursor;
        self.cursor = self.apply(start, end, text);
        self.redo.clear();
        self.mark = None;
        self.goal_x = None;
        let continues = self.is_typing && removed.is_empty() && start == cursor && text != "\n";
        self.is_typing = removed.is_empty() && text.graphemes(true).count() == 1 && text != "\n";
        match self.undo.last_mut() {
            Some(last) if continues && self.is_typing => last.inserted.push_str(text),
            _ => self.undo.push(Edit { start, removed, inserted: text.to_owned(), cursor }),
        }
    }

    pub fn insert(&mut self, text: &str) {
        let (start, end) = self.selection().unwrap_or((self.cursor, self.cursor));
        self.replace(start, end, text);
    }

    pub fn undo(&mut self) -> bool {
        let Some(edit) = self.undo.pop() else { return false };
        let end = advance(edit.start, &edit.inserted);
        self.apply(edit.start, end, &edit.removed);
        self.set_cursor(edit.cursor);
        self.redo.push(edit);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(edit) = self.redo.pop() else { return false };
        let end = advance(edit.start, &edit.removed);
        let cursor = self.apply(edit.start, end, &edit.inserted);
        self.set_cursor(cursor);
        self.undo.push(edit);
        true
    }

    pub fn set_cursor(&mut self, pos: Pos) {
        self.cursor = self.clamp(pos);
        self.goal_x = None;
        self.is_typing = false;
        self.mark = None;
    }

    pub fn selection(&self) -> Option<(Pos, Pos)> {
        let mark = self.mark.filter(|mark| *mark != self.cursor)?;
        Some((mark.min(self.cursor), mark.max(self.cursor)))
    }

    pub fn go(&mut self, to: Move) {
        self.is_typing = false;
        let line = &self.lines[self.cursor.line];
        if let Move::Up(count) | Move::Down(count) = to {
            let x = *self.goal_x.get_or_insert_with(|| col_to_x(line, self.cursor.col));
            let last = self.lines.len() - 1;
            let target = match to {
                Move::Up(_) if self.cursor.line == 0 => return self.cursor.col = 0,
                Move::Up(_) => self.cursor.line.saturating_sub(count),
                _ if self.cursor.line == last => return self.cursor = self.end(),
                _ => (self.cursor.line + count).min(last),
            };
            self.cursor = Pos { line: target, col: x_to_col(&self.lines[target], x) };
            return;
        }
        self.goal_x = None;
        self.cursor = match to {
            Move::Left => self.before(self.cursor),
            Move::Right => self.after(self.cursor),
            Move::WordLeft => self.word_before(),
            Move::WordRight => self.word_after(),
            Move::Home => Pos { col: 0, ..self.cursor },
            Move::End => Pos { col: line.len(), ..self.cursor },
            Move::Top => Pos::default(),
            Move::Bottom => self.end(),
            Move::Up(_) | Move::Down(_) => self.cursor,
        };
    }

    fn before(&self, pos: Pos) -> Pos {
        match self.lines[pos.line][..pos.col].grapheme_indices(true).next_back() {
            Some((col, _)) => Pos { col, ..pos },
            None if pos.line > 0 => Pos { line: pos.line - 1, col: self.lines[pos.line - 1].len() },
            None => pos,
        }
    }

    fn after(&self, pos: Pos) -> Pos {
        match self.lines[pos.line][pos.col..].graphemes(true).next() {
            Some(text) => Pos { col: pos.col + text.len(), ..pos },
            None if pos.line + 1 < self.lines.len() => Pos { line: pos.line + 1, col: 0 },
            None => pos,
        }
    }

    fn word_before(&self) -> Pos {
        let line = &self.lines[self.cursor.line];
        let words = line.unicode_word_indices().map(|(col, _)| col);
        match words.take_while(|col| *col < self.cursor.col).last() {
            Some(col) => Pos { col, ..self.cursor },
            None if self.cursor.col > 0 => Pos { col: 0, ..self.cursor },
            None => self.before(self.cursor),
        }
    }

    fn word_after(&self) -> Pos {
        let line = &self.lines[self.cursor.line];
        let col = line.unicode_word_indices().map(|(col, _)| col).find(|col| *col > self.cursor.col);
        match col {
            Some(col) => Pos { col, ..self.cursor },
            None if self.cursor.col < line.len() => Pos { col: line.len(), ..self.cursor },
            None => self.after(self.cursor),
        }
    }

    pub fn backspace(&mut self) {
        let (start, end) = self.selection().unwrap_or((self.before(self.cursor), self.cursor));
        self.replace(start, end, "");
    }

    pub fn delete(&mut self) {
        let (start, end) = self.selection().unwrap_or((self.cursor, self.after(self.cursor)));
        self.replace(start, end, "");
    }

    pub fn delete_word_left(&mut self) {
        self.replace(self.word_before(), self.cursor, "");
    }

    pub fn delete_word_right(&mut self) {
        self.replace(self.cursor, self.word_after(), "");
    }

    /// Summary: Range that nano's cut and copy act on: the selection, or the whole cursor line.
    pub fn cut_range(&self) -> (Pos, Pos) {
        self.selection().unwrap_or_else(|| {
            let start = Pos { col: 0, ..self.cursor };
            let next = Pos { line: self.cursor.line + 1, col: 0 };
            (start, if next.line < self.lines.len() { next } else { self.end() })
        })
    }

    /// Summary: Finds a text without regard to case, starting at a position and wrapping around.
    pub fn find(&self, needle: &str, from: Pos) -> Option<(Pos, Pos)> {
        let needle: Vec<char> = needle.chars().map(fold).collect();
        if needle.is_empty() {
            return None;
        }
        let count = self.lines.len();
        (0..=count).find_map(|step| {
            let line = (from.line + step) % count;
            let text = &self.lines[line];
            let first = if step == 0 { from.col } else { 0 };
            text.char_indices().map(|(col, _)| col).filter(|col| *col >= first).find_map(|col| {
                let mut rest = text[col..].char_indices();
                let matches = needle.iter().all(|c| rest.next().is_some_and(|(_, found)| fold(found) == *c));
                let end = rest.next().map_or(text.len(), |(offset, _)| col + offset);
                matches.then_some((Pos { line, col }, Pos { line, col: end }))
            })
        })
    }
}

/// Summary: Lower case of a character when it is a single character, otherwise the character itself.
pub fn fold(c: char) -> char {
    let mut lower = c.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(one), None) => one,
        _ => c,
    }
}

fn advance(start: Pos, text: &str) -> Pos {
    match text.rfind('\n') {
        Some(last) => Pos { line: start.line + text.matches('\n').count(), col: text.len() - last - 1 },
        None => Pos { line: start.line, col: start.col + text.len() },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(line: usize, col: usize) -> Pos {
        Pos { line, col }
    }

    #[test]
    fn typing_undoes_as_one_step() {
        let mut b = Buffer::new("ab\ncd");
        b.set_cursor(at(0, 1));
        for c in ["x", "ê", "\n", "y"] {
            b.insert(c);
        }
        assert_eq!((b.text().as_str(), b.cursor), ("axê\nyb\ncd", at(1, 1)));
        b.undo();
        b.undo();
        assert_eq!(b.text(), "axêb\ncd");
        b.undo();
        assert_eq!((b.text().as_str(), b.is_modified(), b.undo()), ("ab\ncd", false, false));
        while b.redo() {}
        assert_eq!((b.text().as_str(), b.cursor), ("axê\nyb\ncd", at(1, 1)));
    }

    #[test]
    fn selection_and_line_cuts() {
        let mut b = Buffer::new("one\ntwo\nthree");
        b.mark = Some(at(0, 1));
        b.cursor = at(2, 2);
        assert_eq!(b.slice(at(0, 1), at(2, 2)), "ne\ntwo\nth");
        b.backspace();
        assert_eq!(b.text(), "oree");
        b.undo();
        b.set_cursor(at(2, 3));
        let (start, end) = b.cut_range();
        b.replace(start, end, "");
        assert_eq!((b.text().as_str(), b.cursor), ("one\ntwo\n", at(2, 0)));
    }

    #[test]
    fn moves_by_cells_and_words() {
        let mut b = Buffer::new("\tab\n漢字x\n\nfoo, bar");
        b.set_cursor(at(0, 1));
        b.go(Move::Down(1));
        assert_eq!(b.cursor, at(1, "漢字".len()));
        b.go(Move::Down(1));
        b.go(Move::Up(2));
        assert_eq!(b.cursor, at(0, 1));
        b.set_cursor(at(3, 0));
        b.go(Move::WordRight);
        assert_eq!(b.cursor, at(3, 5));
        b.go(Move::WordLeft);
        b.go(Move::WordLeft);
        assert_eq!(b.cursor, at(2, 0));
        assert_eq!((col_to_x("\tab", 2), x_to_col("漢字x", 3)), (5, 3));
    }

    #[test]
    fn finds_without_case_and_wraps() {
        let b = Buffer::new("Đường ab\nxAB");
        assert_eq!(b.find("đƯỜNG", at(1, 0)), Some((at(0, 0), at(0, "Đường".len()))));
        assert_eq!(b.find("ab", at(0, "Đường a".len())), Some((at(1, 1), at(1, 3))));
        assert_eq!(b.find("zz", at(0, 0)), None);
    }

    #[test]
    fn reload_keeps_the_cursor_on_its_text() {
        let mut b = Buffer::new("a\nb\nc\nd");
        b.set_cursor(at(2, 1));
        b.reload("new\na\nb\nc\nd");
        assert_eq!((b.cursor, b.is_modified()), (at(3, 1), false));
        b.reload("x");
        assert_eq!(b.cursor, at(0, 1));
    }
}
