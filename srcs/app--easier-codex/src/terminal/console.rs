use anyhow::{Result, bail};
use std::time::Duration;
use windows_sys::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::Storage::FileSystem::WriteFile;
use windows_sys::Win32::System::Console::{
    CONSOLE_SCREEN_BUFFER_INFO, DISABLE_NEWLINE_AUTO_RETURN, ENABLE_EXTENDED_FLAGS, ENABLE_PROCESSED_OUTPUT,
    ENABLE_QUICK_EDIT_MODE, ENABLE_VIRTUAL_TERMINAL_INPUT, ENABLE_VIRTUAL_TERMINAL_PROCESSING, ENABLE_WINDOW_INPUT,
    ENABLE_WRAP_AT_EOL_OUTPUT, GetConsoleMode, GetConsoleOutputCP, GetConsoleScreenBufferInfo,
    GetNumberOfConsoleInputEvents, GetStdHandle, INPUT_RECORD, KEY_EVENT, ReadConsoleInputW, STD_INPUT_HANDLE,
    STD_OUTPUT_HANDLE, SetConsoleMode, SetConsoleOutputCP, WINDOW_BUFFER_SIZE_EVENT,
};
use windows_sys::Win32::System::Threading::WaitForMultipleObjects;

const UTF8: u32 = 65001;
const RECORDS: usize = 1024;

pub enum Event {
    Nothing,
    /// Input as a terminal sends it, and whether the window size changed.
    Input(Vec<u16>, bool),
    ProgramEnded,
}

/// Summary: Passes input and output of this console through unchanged, until it is dropped.
/// Notice: Mouse input stays off, so the terminal keeps its own selection and scrolling unless the hosted program
/// asks for the mouse.
pub struct RawConsole {
    input: HANDLE,
    output: HANDLE,
    old_modes: (u32, u32),
    old_code_page: u32,
}

impl RawConsole {
    pub fn take() -> Result<Self> {
        unsafe {
            let (input, output) = (GetStdHandle(STD_INPUT_HANDLE), GetStdHandle(STD_OUTPUT_HANDLE));
            let mut old_modes = (0, 0);
            if GetConsoleMode(input, &mut old_modes.0) == 0 || GetConsoleMode(output, &mut old_modes.1) == 0 {
                bail!("this command needs an interactive terminal");
            }
            let console = Self { input, output, old_modes, old_code_page: GetConsoleOutputCP() };
            let input_mode =
                ENABLE_VIRTUAL_TERMINAL_INPUT | ENABLE_WINDOW_INPUT | ENABLE_EXTENDED_FLAGS | ENABLE_QUICK_EDIT_MODE;
            let output_mode = ENABLE_PROCESSED_OUTPUT
                | ENABLE_WRAP_AT_EOL_OUTPUT
                | ENABLE_VIRTUAL_TERMINAL_PROCESSING
                | DISABLE_NEWLINE_AUTO_RETURN;
            if SetConsoleMode(input, input_mode) == 0 || SetConsoleMode(output, output_mode) == 0 {
                bail!("this console does not support terminal sequences");
            }
            SetConsoleOutputCP(UTF8);
            Ok(console)
        }
    }

    /// Summary: Waits for input, a new window size, or the end of a program.
    /// Notice: Keys without a character were pressed before this console was taken, or are not known to the terminal.
    /// They are passed on in the form of the Windows input mode, which every pseudo console understands.
    pub fn wait(&self, program: HANDLE, limit: Duration) -> Event {
        let handles = [self.input, program];
        let woken = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, limit.as_millis() as u32) };
        if woken == WAIT_OBJECT_0 + 1 {
            return Event::ProgramEnded;
        }
        let records = self.read_all();
        if records.is_empty() {
            return Event::Nothing;
        }
        let mut is_resized = false;
        let mut text = Vec::new();
        for record in &records {
            match u32::from(record.EventType) {
                KEY_EVENT => {
                    let key = unsafe { record.Event.KeyEvent };
                    let unit = unsafe { key.uChar.UnicodeChar };
                    if key.bKeyDown != 0 && unit != 0 {
                        text.extend(std::iter::repeat_n(unit, key.wRepeatCount.max(1).into()));
                    } else if key.bKeyDown != 0 {
                        let (code, scan, state) = (key.wVirtualKeyCode, key.wVirtualScanCode, key.dwControlKeyState);
                        text.extend(format!("\x1b[{code};{scan};0;1;{state};1_").encode_utf16());
                    }
                }
                WINDOW_BUFFER_SIZE_EVENT => is_resized = true,
                _ => {}
            }
        }
        Event::Input(text, is_resized)
    }
}

impl RawConsole {
    /// Notice: Reads until nothing is left, so a key sequence is not cut in half.
    fn read_all(&self) -> Vec<INPUT_RECORD> {
        let mut records: Vec<INPUT_RECORD> = Vec::new();
        let (mut waiting, mut count) = (0, 0);
        while unsafe { GetNumberOfConsoleInputEvents(self.input, &mut waiting) } != 0 && waiting > 0 {
            records.reserve(RECORDS);
            let length = records.len();
            unsafe {
                let free = records.as_mut_ptr().add(length);
                if ReadConsoleInputW(self.input, free, RECORDS as u32, &mut count) == 0 {
                    break;
                }
                records.set_len(length + count as usize);
            }
        }
        records
    }
}

impl Drop for RawConsole {
    fn drop(&mut self) {
        unsafe {
            SetConsoleMode(self.input, self.old_modes.0);
            SetConsoleMode(self.output, self.old_modes.1);
            SetConsoleOutputCP(self.old_code_page);
        }
    }
}

/// Summary: Columns and rows of the window.
pub fn size() -> (u16, u16) {
    let mut info: CONSOLE_SCREEN_BUFFER_INFO = unsafe { std::mem::zeroed() };
    unsafe { GetConsoleScreenBufferInfo(GetStdHandle(STD_OUTPUT_HANDLE), &mut info) };
    let window = info.srWindow;
    ((window.Right - window.Left + 1).max(1) as u16, (window.Bottom - window.Top + 1).max(1) as u16)
}

/// Notice: Writes bytes directly, because `std::io::stdout` converts text and holds back incomplete lines.
pub fn write(mut bytes: &[u8]) {
    let output = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) };
    while !bytes.is_empty() {
        let mut written = 0;
        let is_written =
            unsafe { WriteFile(output, bytes.as_ptr(), bytes.len() as u32, &mut written, std::ptr::null_mut()) };
        if is_written == 0 || written == 0 {
            return;
        }
        bytes = &bytes[written as usize..];
    }
}
