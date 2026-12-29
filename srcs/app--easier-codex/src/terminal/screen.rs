use std::collections::{BTreeMap, VecDeque};
use std::num::NonZeroU16;
use vt100::Callbacks;
use vt100::capture::{BasicFormattedCaptureState, RowContents};

const MAX_UNSEEN_ROWS: usize = 5000;
const MAX_TITLE: usize = 1024;

/// Private modes that are restored in another way, or that must not survive leaving the terminal.
const HANDLED_MODES: [u16; 17] = [1, 3, 6, 7, 9, 25, 47, 1000, 1002, 1003, 1005, 1006, 1047, 1048, 1049, 2004, 2026];

/// Undoes what a program may have set, so the views of `easier` find a normal terminal.
const RESET: &str = "\x1b[?2026l\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1005l\x1b[?1006l\x1b[?2004l\x1b[?1l\x1b>\x1b[r\x1b[m\x1b[?25h";

/// Summary: Where in an escape sequence the output is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Text,
    /// Inside a character of several bytes, with the number of missing bytes.
    Character(u8),
    Escape,
    /// After an escape character and an intermediate byte, such as in `ESC ( B`.
    Charset,
    Control,
    /// Inside OSC, DCS, and similar strings.
    String,
    StringEscape,
}

/// Summary: Finds the boundaries of escape sequences, and remembers modes and the title.
struct Scanner {
    place: Place,
    sequence: Vec<u8>,
    modes: BTreeMap<u16, bool>,
    title: Option<String>,
    questions: Vec<Question>,
    erased_history: bool,
}

/// Summary: A question of the program that the terminal answers.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Question {
    Cursor,
    Device,
}

impl Scanner {
    /// Output: How many bytes belong to complete sequences.
    fn read(&mut self, bytes: &[u8]) -> usize {
        let mut complete = 0;
        for (index, byte) in bytes.iter().copied().enumerate() {
            self.step(byte);
            if self.place == Place::Text {
                complete = index + 1;
            }
        }
        complete
    }

    fn step(&mut self, byte: u8) {
        self.place = match (self.place, byte) {
            (Place::String, 0x07) => {
                self.end_string();
                Place::Text
            }
            (Place::String, 0x1b) => Place::StringEscape,
            (Place::StringEscape, b'\\') => {
                self.end_string();
                Place::Text
            }
            (Place::String, _) => {
                if self.sequence.len() < MAX_TITLE {
                    self.sequence.push(byte);
                }
                Place::String
            }
            (_, 0x1b) => Place::Escape,
            (Place::Escape | Place::StringEscape, b'[') => {
                self.sequence.clear();
                Place::Control
            }
            (Place::Escape | Place::StringEscape, b']' | b'P' | b'X' | b'^' | b'_') => {
                self.sequence.clear();
                self.sequence.push(byte);
                Place::String
            }
            (Place::Escape | Place::StringEscape | Place::Charset, 0x20..=0x2f) => Place::Charset,
            (Place::Escape | Place::StringEscape | Place::Charset, _) => Place::Text,
            (Place::Control, 0x40..=0x7e) => {
                self.end_control(byte);
                Place::Text
            }
            (Place::Control, _) => {
                self.sequence.push(byte);
                Place::Control
            }
            (Place::Character(missing), 0x80..=0xbf) if missing > 1 => Place::Character(missing - 1),
            (Place::Text | Place::Character(_), 0xc2..=0xdf) => Place::Character(1),
            (Place::Text | Place::Character(_), 0xe0..=0xef) => Place::Character(2),
            (Place::Text | Place::Character(_), 0xf0..=0xf4) => Place::Character(3),
            (Place::Text | Place::Character(_), _) => Place::Text,
        };
    }

    fn end_control(&mut self, last: u8) {
        match (self.sequence.as_slice(), last) {
            ([b'?', modes @ ..], b'h' | b'l') => {
                for mode in String::from_utf8_lossy(modes).split(';').filter_map(|mode| mode.parse().ok()) {
                    self.modes.insert(mode, last == b'h');
                }
            }
            (b"6", b'n') => self.questions.push(Question::Cursor),
            (b"" | b"0", b'c') => self.questions.push(Question::Device),
            (b"3", b'J') => self.erased_history = true,
            _ => {}
        }
    }

    fn end_string(&mut self) {
        if let [b']', b'0' | b'2', b';', title @ ..] = self.sequence.as_slice() {
            self.title = Some(String::from_utf8_lossy(title).chars().filter(|c| !c.is_control()).collect());
        }
    }
}

/// Summary: One row that scrolled away, and whether it continues the row before it.
struct Row {
    text: String,
    is_continued: bool,
}

/// Summary: Collects the rows that scroll away while nobody sees them.
#[derive(Default)]
struct Unseen {
    is_visible: bool,
    rows: VecDeque<Row>,
    joined: BasicFormattedCaptureState,
}

impl Callbacks for Unseen {
    fn on_scroll(&mut self, contents: RowContents<'_>, alternate_screen: bool) {
        if self.is_visible || alternate_screen {
            return;
        }
        let (mut text, mut joined) = (String::new(), String::new());
        let _ = contents.write_formatted_basic(&mut text, &mut BasicFormattedCaptureState::new());
        let _ = contents.write_formatted_basic(&mut joined, &mut self.joined);
        if !text.contains('\x1b') {
            text.truncate(text.trim_end_matches(' ').len());
        }
        if self.rows.len() == MAX_UNSEEN_ROWS {
            self.rows.pop_front();
        }
        self.rows.push_back(Row { text, is_continued: !self.rows.is_empty() && !joined.starts_with('\n') });
    }
}

/// Summary: What a hosted program shows.
/// Notice: While it is visible, its output goes to the real terminal unchanged. The model only runs along, so the
/// terminal can be brought up to date after it was hidden.
pub struct Screen {
    model: vt100::Parser<Unseen>,
    scanner: Scanner,
    /// Output that ends within an escape sequence or character. It is passed on once it is complete.
    held: Vec<u8>,
    is_fresh: bool,
}

fn cells((cols, rows): (u16, u16)) -> (NonZeroU16, NonZeroU16) {
    (NonZeroU16::new(rows).unwrap_or(NonZeroU16::MIN), NonZeroU16::new(cols).unwrap_or(NonZeroU16::MIN))
}

impl Screen {
    pub fn new(size: (u16, u16)) -> Self {
        let (rows, cols) = cells(size);
        Self {
            model: vt100::Parser::new_with_callbacks(rows, cols, 0, Unseen::default()),
            scanner: Scanner {
                place: Place::Text,
                sequence: Vec::new(),
                modes: BTreeMap::new(),
                title: None,
                questions: Vec::new(),
                erased_history: false,
            },
            held: Vec::new(),
            is_fresh: true,
        }
    }

    pub fn is_visible(&self) -> bool {
        self.model.callbacks().is_visible
    }

    pub fn resize(&mut self, size: (u16, u16)) {
        let (rows, cols) = cells(size);
        self.model.set_size(rows, cols);
    }

    /// Summary: The last row with text.
    pub fn last_line(&self) -> String {
        let contents = self.model.screen().contents();
        contents.lines().rev().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default().to_owned()
    }

    /// Summary: Takes output of the program.
    /// Output: What to print now, and what to answer the program. Only one of them is ever filled.
    pub fn read(&mut self, bytes: &[u8]) -> (Vec<u8>, String) {
        self.scanner.erased_history = false;
        let complete = self.scanner.read(bytes);
        self.model.process(bytes);
        if self.scanner.erased_history {
            self.model.callbacks_mut().rows.clear();
        }
        let passed = if complete == 0 {
            self.held.extend(bytes);
            Vec::new()
        } else {
            let mut passed = std::mem::take(&mut self.held);
            passed.extend(&bytes[..complete]);
            self.held.extend(&bytes[complete..]);
            passed
        };
        let questions = std::mem::take(&mut self.scanner.questions);
        if self.is_visible() {
            return (passed, String::new());
        }
        let (row, col) = self.model.screen().cursor_position();
        let answer = |question| match question {
            Question::Cursor => format!("\x1b[{};{}R", row + 1, col + 1),
            Question::Device => "\x1b[?61;6;7;22;23;24;28;32;42c".to_owned(),
        };
        (Vec::new(), questions.into_iter().map(answer).collect())
    }

    /// Summary: Makes the program visible.
    /// Output: What brings the main screen of the terminal up to date. `is_last_shown` tells whether this program
    /// was the last one there.
    pub fn show(&mut self, title: &str, is_last_shown: bool) -> String {
        let mut text = String::from("\x1b[m");
        if std::mem::take(&mut self.is_fresh) || !is_last_shown {
            text += "\x1b[2J";
        }
        text += "\x1b[H\x1b[J";
        let unseen = self.model.callbacks_mut();
        unseen.is_visible = true;
        let rows = std::mem::take(&mut unseen.rows);
        let screen = self.model.screen();
        if !rows.is_empty() {
            for (index, row) in rows.iter().enumerate() {
                if index > 0 && !row.is_continued {
                    text += "\x1b[m\r\n";
                }
                text += &row.text;
            }
            text += "\x1b[m";
            text += &"\r\n".repeat(usize::from(screen.size().0.get()));
        }
        if screen.alternate_screen() {
            text += "\x1b[?1049h";
        }
        text += &screen.contents_formatted();
        text += &screen.input_mode_formatted();
        for (mode, _) in self.scanner.modes.iter().filter(|(mode, is_set)| **is_set && !HANDLED_MODES.contains(mode)) {
            text += &format!("\x1b[?{mode}h");
        }
        text += &format!("\x1b]0;{}\x07", self.scanner.title.as_deref().unwrap_or(title));
        text
    }

    /// Summary: Hides the program, which keeps running.
    /// Output: What gives the terminal back in its normal state.
    pub fn hide(&mut self) -> String {
        self.model.callbacks_mut().is_visible = false;
        let mut text = String::new();
        if self.model.screen().alternate_screen() {
            text += "\x1b[?1049l";
        }
        for (mode, _) in self.scanner.modes.iter().filter(|(mode, is_set)| **is_set && !HANDLED_MODES.contains(mode)) {
            text += &format!("\x1b[?{mode}l");
        }
        text + RESET
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (u16, u16) = (20, 5);

    /// Summary: A real terminal with scrollback, for checking what the user would see.
    fn terminal() -> vt100::Parser {
        let (rows, cols) = cells(SIZE);
        vt100::Parser::new(rows, cols, 1000)
    }

    fn everything(terminal: &mut vt100::Parser) -> Vec<String> {
        let length = terminal.screen().scrollback_len();
        let mut rows = Vec::new();
        for offset in (1..=length).rev() {
            terminal.screen_mut().set_scrollback(offset);
            rows.extend(terminal.screen().rows(0, SIZE.0).next());
        }
        terminal.screen_mut().set_scrollback(0);
        rows.extend(terminal.screen().rows(0, SIZE.0));
        rows.iter().map(|row| row.trim_end().to_owned()).collect()
    }

    fn feed(screen: &mut Screen, terminal: &mut vt100::Parser, text: &str) {
        let (shown, _) = screen.read(text.as_bytes());
        terminal.process(&shown);
    }

    #[test]
    fn nothing_is_lost_or_doubled_while_hidden() {
        let (mut screen, mut real, mut reference) = (Screen::new(SIZE), terminal(), terminal());
        real.process(screen.show("t", false).as_bytes());
        let lines = |from: usize, to: usize| (from..to).map(|i| format!("\x1b[3{}mline {i}\x1b[m\r\n", i % 8)).collect::<String>();
        let long = "wrapped text that is longer than one row\r\n";
        for (round, text) in [lines(0, 8), lines(8, 30) + long, lines(30, 31), lines(31, 90)].iter().enumerate() {
            reference.process(text.as_bytes());
            if round % 2 == 0 {
                feed(&mut screen, &mut real, text);
                continue;
            }
            real.process(screen.hide().as_bytes());
            real.process(b"\x1b[?1049h\x1b[2Jour own view\x1b[?1049l");
            feed(&mut screen, &mut real, text);
            real.process(screen.show("t", true).as_bytes());
        }
        assert_eq!(everything(&mut real), everything(&mut reference));
        assert_eq!(real.screen().cursor_position(), reference.screen().cursor_position());
    }

    #[test]
    fn full_screen_programs_and_modes_come_back() {
        let (mut screen, mut real) = (Screen::new(SIZE), terminal());
        real.process(screen.show("t", false).as_bytes());
        feed(&mut screen, &mut real, "shell\r\n\x1b[?1049h\x1b[?1003h\x1b[?1006h\x1b[?2004h\x1b[?1004h\x1b[2;3Hvim");
        let hidden = screen.hide();
        assert!(hidden.starts_with("\x1b[?1049l") && hidden.contains("\x1b[?1004l"));
        real.process(hidden.as_bytes());
        assert!(!real.screen().alternate_screen() && !real.screen().bracketed_paste());
        assert!(real.screen().contents().starts_with("shell"));

        let shown = screen.show("t", true);
        real.process(shown.as_bytes());
        assert!(real.screen().alternate_screen() && real.screen().bracketed_paste() && shown.contains("\x1b[?1004h"));
        assert_eq!(real.screen().mouse_protocol_mode(), vt100::MouseProtocolMode::AnyMotion);
        assert_eq!(real.screen().contents().trim(), "vim");
        assert_eq!(real.screen().cursor_position(), (1, 5));
    }

    #[test]
    fn sequences_are_only_passed_on_whole() {
        let mut screen = Screen::new(SIZE);
        screen.show("t", false);
        let text = "ế\x1b[31mđỏ\x1b]0;tên\x1b\\\x1b(B🙂\x1b]8;;http://x\x07z".as_bytes();
        let mut shown = Vec::new();
        for byte in text {
            let (part, _) = screen.read(&[*byte]);
            assert!(part.is_empty() || std::str::from_utf8(&part).is_ok_and(|part| part != "\x1b"));
            shown.extend(part);
        }
        assert_eq!(shown, text);
        screen.hide();
        assert!(screen.show("t", true).ends_with("\x1b]0;tên\x07"));
    }

    #[test]
    fn hidden_programs_get_answers() {
        let mut screen = Screen::new(SIZE);
        let (shown, answer) = screen.read(b"ab\x1b[6n\x1b[c");
        assert!(shown.is_empty() && answer.starts_with("\x1b[1;3R\x1b[?61;"));
        screen.show("t", false);
        let (shown, answer) = screen.read(b"\x1b[6n");
        assert!(shown == b"\x1b[6n" && answer.is_empty());
    }
}
