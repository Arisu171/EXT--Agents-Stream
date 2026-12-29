use super::Launch;
use anyhow::{Context, Result, bail};
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::fs::File;
use std::io::Write;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Console::{COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess,
    InitializeProcThreadAttributeList, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION, STARTF_USESTDHANDLES,
    STARTUPINFOEXW, UpdateProcThreadAttribute, WaitForSingleObject,
};

const RESIZE_QUIRK: u32 = 2;
const WIN32_INPUT_MODE: u32 = 4;

/// Summary: A program that runs in its own pseudo console. Dropping it ends the program.
pub struct Pty {
    console: HPCON,
    input: File,
    process: OwnedHandle,
}

fn pipe() -> Result<(OwnedHandle, OwnedHandle)> {
    let (mut read, mut write): (HANDLE, HANDLE) = (null_mut(), null_mut());
    if unsafe { CreatePipe(&mut read, &mut write, null(), 0) } == 0 {
        return Err(std::io::Error::last_os_error()).context("cannot create a pipe");
    }
    Ok(unsafe { (OwnedHandle::from_raw_handle(read), OwnedHandle::from_raw_handle(write)) })
}

fn wide(text: &std::ffi::OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

fn coord((cols, rows): (u16, u16)) -> COORD {
    COORD { X: cols.min(i16::MAX as u16) as i16, Y: rows.min(i16::MAX as u16) as i16 }
}

/// Summary: The environment of this process with the changes of a terminal profile.
fn environment(changes: &[(String, Option<String>)]) -> Vec<u16> {
    let mut variables: BTreeMap<String, (std::ffi::OsString, std::ffi::OsString)> =
        std::env::vars_os().map(|(key, value)| (key.to_string_lossy().to_uppercase(), (key, value))).collect();
    for (key, value) in changes {
        match value {
            Some(value) => variables.insert(key.to_uppercase(), (key.into(), value.into())),
            None => variables.remove(&key.to_uppercase()),
        };
    }
    let mut block: Vec<u16> = Vec::new();
    for (key, value) in variables.values() {
        block.extend(key.encode_wide().chain([u16::from(b'=')]).chain(value.encode_wide()).chain([0]));
    }
    block.push(0);
    block
}

impl Pty {
    /// Output: The running program, and the pipe with everything it prints.
    pub fn start(launch: &Launch, size: (u16, u16)) -> Result<(Self, File)> {
        let (input_read, input) = pipe()?;
        let (output, output_write) = pipe()?;
        let mut console: HPCON = 0;
        let flags = RESIZE_QUIRK | WIN32_INPUT_MODE;
        let result = unsafe {
            CreatePseudoConsole(coord(size), input_read.as_raw_handle(), output_write.as_raw_handle(), flags, &mut console)
        };
        if result < 0 {
            bail!("this version of Windows cannot host a terminal (error {result:#x})");
        }
        drop((input_read, output_write));
        match spawn(launch, console) {
            Ok(process) => Ok((Self { console, input: input.into(), process }, output.into())),
            Err(err) => {
                drop(output);
                unsafe { ClosePseudoConsole(console) };
                Err(err)
            }
        }
    }

    pub fn write(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.input.write_all(bytes)
    }

    /// Summary: A second handle for typing into the program from another thread.
    pub fn input(&self) -> std::io::Result<File> {
        self.input.try_clone()
    }

    pub fn resize(&self, size: (u16, u16)) {
        unsafe { ResizePseudoConsole(self.console, coord(size)) };
    }

    pub fn process(&self) -> HANDLE {
        self.process.as_raw_handle()
    }

    /// Notice: Only meaningful once the program has ended.
    pub fn exit_code(&self) -> u32 {
        let mut code = 0;
        unsafe { GetExitCodeProcess(self.process(), &mut code) };
        code
    }

    pub fn has_ended(&self) -> bool {
        unsafe { WaitForSingleObject(self.process(), 0) == WAIT_OBJECT_0 }
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        unsafe { ClosePseudoConsole(self.console) };
    }
}

/// Notice: Invalid standard handles keep the program from writing to a redirected output of `easier` itself.
fn spawn(launch: &Launch, console: HPCON) -> Result<OwnedHandle> {
    let mut line: Vec<u16> = [u16::from(b'"')].into_iter().chain(launch.program.as_os_str().encode_wide()).collect();
    line.push(u16::from(b'"'));
    if !launch.arguments.is_empty() {
        line.extend(format!(" {}", launch.arguments).encode_utf16());
    }
    line.push(0);
    let folder = wide(launch.folder.as_os_str());
    let env = environment(&launch.env);

    let mut size = 0;
    unsafe { InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut size) };
    let mut attributes = vec![0_usize; size.div_ceil(size_of::<usize>())];
    let list: *mut c_void = attributes.as_mut_ptr().cast();
    let mut startup: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.StartupInfo.hStdInput = INVALID_HANDLE_VALUE;
    startup.StartupInfo.hStdOutput = INVALID_HANDLE_VALUE;
    startup.StartupInfo.hStdError = INVALID_HANDLE_VALUE;
    startup.lpAttributeList = list;
    let mut started: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    let is_started = unsafe {
        InitializeProcThreadAttributeList(list, 1, 0, &mut size) != 0
            && UpdateProcThreadAttribute(
                list,
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                console as *const c_void,
                size_of::<HPCON>(),
                null_mut(),
                null(),
            ) != 0
            && CreateProcessW(
                null(),
                line.as_mut_ptr(),
                null(),
                null(),
                0,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
                env.as_ptr().cast(),
                folder.as_ptr(),
                &startup.StartupInfo,
                &mut started,
            ) != 0
    };
    let error = std::io::Error::last_os_error();
    unsafe { DeleteProcThreadAttributeList(list) };
    if !is_started {
        return Err(error).with_context(|| format!("cannot start {}", program_name(&launch.program)));
    }
    unsafe {
        drop(OwnedHandle::from_raw_handle(started.hThread));
        Ok(OwnedHandle::from_raw_handle(started.hProcess))
    }
}

fn program_name(program: &Path) -> String {
    program.file_name().unwrap_or(program.as_os_str()).to_string_lossy().into_owned()
}
