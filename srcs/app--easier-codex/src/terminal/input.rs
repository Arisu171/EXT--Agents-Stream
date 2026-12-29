use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::fmt;

const ESCAPE: u16 = 0x1b;
const FIRST_FUNCTION_KEY: u16 = 0x70;
/// Numbers of F5 to F12 in `ESC [ number ~`.
const LEGACY_NUMBERS: [u16; 8] = [15, 17, 18, 19, 20, 21, 23, 24];

/// Summary: A function key with modifiers that `easier` keeps for itself while a hosted program runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shortcut {
    number: u8,
    ctrl: bool,
    alt: bool,
    shift: bool,
}

/// Summary: The keys that leave a hosted terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shortcuts {
    /// Switches between the terminal and its pending files.
    pub switch: Shortcut,
    /// Goes to the first screen.
    pub home: Shortcut,
}

impl Default for Shortcuts {
    fn default() -> Self {
        let switch = Shortcut { number: 12, ctrl: false, alt: false, shift: false };
        Self { switch, home: Shortcut { shift: true, ..switch } }
    }
}

impl Shortcut {
    /// Summary: Reads a key such as `F12` or `Ctrl+Shift+F9`.
    pub fn parse(text: &str) -> Option<Self> {
        let mut key = Self { number: 0, ctrl: false, alt: false, shift: false };
        for part in text.split('+').map(|part| part.trim().to_lowercase()) {
            match part.as_str() {
                "ctrl" => key.ctrl = true,
                "alt" => key.alt = true,
                "shift" => key.shift = true,
                name => key.number = name.strip_prefix('f')?.parse().ok().filter(|number| (1..=12).contains(number))?,
            }
        }
        (key.number > 0).then_some(key)
    }

    pub fn is(&self, key: &KeyEvent) -> bool {
        key.code == KeyCode::F(self.number)
            && key.modifiers.contains(KeyModifiers::CONTROL) == self.ctrl
            && key.modifiers.contains(KeyModifiers::ALT) == self.alt
            && key.modifiers.contains(KeyModifiers::SHIFT) == self.shift
    }

    /// Summary: Compares with the sequence `ESC [ numbers last`, in the Windows form or the common one.
    fn is_sequence(&self, numbers: &[u16], last: u8) -> bool {
        let at = |index: usize| numbers.get(index).copied().unwrap_or(0);
        match last {
            b'_' => {
                let state = at(4);
                at(0) == FIRST_FUNCTION_KEY + u16::from(self.number) - 1
                    && (state & 0b1100 != 0) == self.ctrl
                    && (state & 0b0011 != 0) == self.alt
                    && (state & 0b1_0000 != 0) == self.shift
            }
            b'~' => {
                let bits = at(1).max(1) - 1;
                self.number >= 5
                    && at(0) == LEGACY_NUMBERS[usize::from(self.number) - 5]
                    && (bits & 1 != 0) == self.shift
                    && (bits & 2 != 0) == self.alt
                    && (bits & 4 != 0) == self.ctrl
            }
            _ => false,
        }
    }
}

impl fmt::Display for Shortcut {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        for (is_held, name) in [(self.ctrl, "Ctrl+"), (self.alt, "Alt+"), (self.shift, "Shift+")] {
            if is_held {
                f.write_str(name)?;
            }
        }
        write!(f, "F{}", self.number)
    }
}

/// Summary: Finds the shortcuts in the input for a hosted program.
/// Notice: Terminals that send the common sequences, such as the one of VS Code, arrive with every character of them
/// wrapped as a key of its own. These are unwrapped first, so the program gets the sequence it would get directly.
#[derive(Default)]
pub struct Input {
    wrapped: Vec<u16>,
    held: Vec<u16>,
}

impl Input {
    /// Input: Typed text as the console gives it. A sequence cut off at the end is held back for the next call.
    /// Output: What to send to the program, and the first shortcut that was pressed. Input after it is dropped.
    /// Notice: The release of a shortcut is dropped too, since the program never saw it being pressed.
    pub fn read(&mut self, units: &[u16], shortcuts: &[Shortcut]) -> (Vec<u8>, Option<Shortcut>) {
        let mut text = std::mem::take(&mut self.held);
        self.unwrap(units, &mut text);
        let mut kept: Vec<u16> = Vec::with_capacity(text.len());
        let mut index = 0;
        while index < text.len() {
            let Some(length) = sequence_length(&text[index..]) else {
                self.held = text.split_off(index);
                break;
            };
            let part = &text[index..index + length];
            index += length;
            let (numbers, last) = numbers_of(part);
            match shortcuts.iter().find(|shortcut| shortcut.is_sequence(&numbers, last)) {
                Some(shortcut) if last == b'~' || numbers.get(3) == Some(&1) => return (utf8(&kept), Some(*shortcut)),
                Some(_) => {}
                None => kept.extend(part),
            }
        }
        (utf8(&kept), None)
    }

    fn unwrap(&mut self, units: &[u16], text: &mut Vec<u16>) {
        let mut wrapped = std::mem::take(&mut self.wrapped);
        wrapped.extend(units);
        let mut index = 0;
        while index < wrapped.len() {
            let Some(length) = sequence_length(&wrapped[index..]) else {
                self.wrapped = wrapped.split_off(index);
                break;
            };
            let part = &wrapped[index..index + length];
            index += length;
            match numbers_of(part) {
                (numbers, b'_') if numbers[0] == 0 && numbers.len() > 3 => {
                    let count = if numbers[3] == 1 { numbers.get(5).copied().unwrap_or(1).max(1) } else { 0 };
                    text.extend(std::iter::repeat_n(numbers[2], count.into()));
                }
                _ => text.extend(part),
            }
        }
    }

    pub fn is_waiting(&self) -> bool {
        !self.held.is_empty() || !self.wrapped.is_empty()
    }

    /// Summary: Gives up waiting for the rest of a sequence.
    pub fn flush(&mut self) -> Vec<u8> {
        let mut text = std::mem::take(&mut self.held);
        text.append(&mut self.wrapped);
        utf8(&text)
    }
}

fn utf8(units: &[u16]) -> Vec<u8> {
    String::from_utf16_lossy(units).into_bytes()
}

/// Output: The length of the first character or key sequence. `None` when its end is missing.
/// Notice: A lone Escape, and Alt+[, are complete, because nothing may follow them.
fn sequence_length(text: &[u16]) -> Option<usize> {
    let is_number = |unit: &u16| matches!(*unit, 0x30..=0x3b);
    if (0xd800..0xdc00).contains(&text[0]) {
        return (text.len() > 1).then_some(2);
    }
    if text[0] != ESCAPE || text.get(1) != Some(&u16::from(b'[')) || !text.get(2).is_some_and(is_number) {
        return Some(1);
    }
    let numbers = text[2..].iter().take_while(|unit| is_number(unit)).count();
    (text.len() > 2 + numbers).then_some(3 + numbers)
}

fn numbers_of(sequence: &[u16]) -> (Vec<u16>, u8) {
    if sequence.len() < 4 {
        return (Vec::new(), 0);
    }
    let text = String::from_utf16_lossy(&sequence[2..sequence.len() - 1]);
    let numbers = text.split(';').map(|number| number.parse().unwrap_or(0)).collect();
    (numbers, u8::try_from(sequence[sequence.len() - 1]).unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(input: &mut Input, text: &str) -> (String, Option<String>) {
        let keys = Shortcuts::default();
        let units: Vec<u16> = text.encode_utf16().collect();
        let (bytes, shortcut) = input.read(&units, &[keys.switch, keys.home]);
        (String::from_utf8(bytes).unwrap(), shortcut.map(|shortcut| shortcut.to_string()))
    }

    #[test]
    fn finds_shortcuts_and_passes_everything_else() {
        let mut input = Input::default();
        let mut check = |text: &str, passed: &str, shortcut: Option<&str>| {
            assert_eq!(read(&mut input, text), (passed.to_owned(), shortcut.map(str::to_owned)), "{text:?}");
        };
        check("a\x1b[123;88;0;1;32;1_b", "a", Some("F12"));
        check("\x1b[123;88;0;0;32;1_b", "b", None);
        check("\x1b[123;88;0;1;16;1_", "", Some("Shift+F12"));
        check("\x1b[123;88;0;1;8;1_", "\x1b[123;88;0;1;8;1_", None);
        check("\x1b[24~", "", Some("F12"));
        check("\x1b[24;2~", "", Some("Shift+F12"));
        check("\x1b", "\x1b", None);
        check("\x1b[", "\x1b[", None);
        check("\x1b[A\x1b[13;28;13;1;8;1_đ🙂", "\x1b[A\x1b[13;28;13;1;8;1_đ🙂", None);
        check("x\x1b[123;88;0", "x", None);
        check(";1;0;1_", "", Some("F12"));
    }

    #[test]
    fn unwraps_the_common_sequences() {
        let wrap = |text: &str| -> String {
            text.encode_utf16().map(|unit| format!("\x1b[0;0;{unit};1;0;1_\x1b[0;0;{unit};0;0;1_")).collect()
        };
        let mut input = Input::default();
        assert_eq!(read(&mut input, &wrap("\x1b[24~")), (String::new(), Some("F12".into())));
        assert_eq!(read(&mut input, &wrap("\x1b[A\x1b[1;5D đ🙂")), ("\x1b[A\x1b[1;5D đ🙂".into(), None));
        assert_eq!(read(&mut input, &wrap("\x1b")), ("\x1b".into(), None));
        let cut = wrap("\x1b[24~");
        assert_eq!(read(&mut input, &cut[..100]), (String::new(), None));
        assert_eq!(read(&mut input, &cut[100..]).1, Some("F12".into()));
    }

    #[test]
    fn holds_back_only_unfinished_input() {
        let mut input = Input::default();
        assert_eq!(read(&mut input, "\x1b[2").0, "");
        assert_eq!(input.flush(), b"\x1b[2");
        let smile: Vec<u16> = "🙂".encode_utf16().collect();
        assert_eq!(input.read(&smile[..1], &[]).0, b"");
        assert_eq!(input.read(&smile[1..], &[]).0, "🙂".as_bytes());
    }

    #[test]
    fn reads_names() {
        for name in ["F12", "Shift+F12", "Ctrl+Alt+F5"] {
            assert_eq!(Shortcut::parse(name).unwrap().to_string(), name);
        }
        for name in ["", "F13", "F0", "Esc", "Shift", "Ctrl+A"] {
            assert_eq!(Shortcut::parse(name), None);
        }
    }
}
