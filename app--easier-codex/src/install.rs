use anyhow::{Context, Result, bail};
use std::path::PathBuf;

/// Summary: Copies this program to the user's program folder and registers the `easier` command.
/// Notice: Only the user's own PATH changes, so no administrator rights are needed.
#[cfg(windows)]
pub fn install() -> Result<()> {
    let folder = program_folder()?;
    let target = folder.join("easier.exe");
    let source = std::env::current_exe()?;
    std::fs::create_dir_all(&folder)?;
    if !crate::store::path_key(&source).eq(&crate::store::path_key(&target)) {
        move_away(&target)?;
        std::fs::copy(&source, &target).with_context(|| format!("cannot write {}", target.display()))?;
    }
    let added = path::edit(|folders| {
        let is_listed = folders.iter().any(|f| path::is_same(f, &folder));
        if !is_listed {
            folders.push(folder.to_string_lossy().into_owned());
        }
        !is_listed
    })?;
    println!("Installed {}", target.display());
    println!("{}", if added { "Added its folder to your PATH." } else { "Its folder is already on your PATH." });
    println!("Open a new terminal and run: easier");
    Ok(())
}

#[cfg(windows)]
pub fn uninstall() -> Result<()> {
    let folder = program_folder()?;
    path::edit(|folders| {
        let before = folders.len();
        folders.retain(|f| !path::is_same(f, &folder));
        folders.len() != before
    })?;
    move_away(&folder.join("easier.exe"))?;
    let _ = std::fs::remove_dir(&folder);
    println!("Removed the easier command.");
    Ok(())
}

#[cfg(not(windows))]
pub fn install() -> Result<()> {
    bail!("copy this program to a folder on your PATH, for example ~/.local/bin/easier")
}

#[cfg(not(windows))]
pub fn uninstall() -> Result<()> {
    bail!("delete the copy of this program that is on your PATH")
}

#[cfg(windows)]
fn program_folder() -> Result<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA").context("LOCALAPPDATA is not set")?;
    Ok(PathBuf::from(base).join("Programs").join("easier-codex").join("bin"))
}

/// Notice: Windows cannot delete a running program but can rename it, so open tabs keep working after an update.
#[cfg(windows)]
fn move_away(program: &std::path::Path) -> Result<()> {
    if !program.exists() || std::fs::remove_file(program).is_ok() {
        return Ok(());
    }
    let id = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    let old = std::env::temp_dir().join(format!("easier-old-{id}.exe"));
    if std::fs::rename(program, &old).is_err() {
        bail!("cannot replace {}; close every easier tab and try again", program.display());
    }
    Ok(())
}

#[cfg(windows)]
mod path {
    use anyhow::{Context, Result};
    use std::path::Path;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
    };
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_EXPAND_SZ};
    use winreg::{RegKey, RegValue};

    pub fn is_same(entry: &str, folder: &Path) -> bool {
        entry.trim_end_matches('\\').eq_ignore_ascii_case(&folder.to_string_lossy())
    }

    /// Summary: Edits the folders of the user's PATH and tells running programs about it.
    /// Input: `change` returns whether it changed the list; nothing is written otherwise.
    /// Notice: The raw value is edited, so entries such as `%USERPROFILE%\bin` stay unexpanded.
    pub fn edit(change: impl FnOnce(&mut Vec<String>) -> bool) -> Result<bool> {
        let key = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags("Environment", KEY_READ | KEY_WRITE)
            .context("cannot open the user environment")?;
        let (text, kind) = match key.get_raw_value("Path") {
            Ok(value) => (key.get_value::<String, _>("Path").context("cannot read PATH")?, value.vtype),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => (String::new(), REG_EXPAND_SZ),
            Err(err) => return Err(err).context("cannot read PATH"),
        };
        let mut folders: Vec<String> = text.split(';').filter(|f| !f.is_empty()).map(str::to_owned).collect();
        if !change(&mut folders) {
            return Ok(false);
        }
        let units: Vec<u8> = folders.join(";").encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        key.set_raw_value("Path", &RegValue { bytes: units.into(), vtype: kind }).context("cannot write PATH")?;
        let name: Vec<u16> = "Environment\0".encode_utf16().collect();
        unsafe {
            SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                0,
                name.as_ptr() as isize,
                SMTO_ABORTIFHUNG,
                2000,
                std::ptr::null_mut(),
            )
        };
        Ok(true)
    }
}
