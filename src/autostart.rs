// Starting with Windows: a value in the current user's Run key, which launches the exe hidden
// in the notification area.
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::WIN32_ERROR;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::core::{PCWSTR, w};

use crate::installer;

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: PCWSTR = w!("Bruitage");
const FORMER_NAME: PCWSTR = w!("Soundpad Improved"); // the app's name before 0.4
/// On the command line: start hidden in the notification area.
pub const HIDDEN: &str = "--tray";

fn command_for(exe: &Path) -> String {
    format!("\"{}\" {HIDDEN}", exe.display())
}

fn command() -> Option<String> {
    Some(command_for(&std::env::current_exe().ok()?))
}

fn registered(name: PCWSTR) -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut size = size_of_val(&buf) as u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN,
            name,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    }
    .ok()
    .ok()?;
    let text = String::from_utf16_lossy(&buf[..size as usize / 2]);
    Some(text.trim_end_matches('\0').to_string())
}

pub fn enabled() -> bool {
    registered(NAME).is_some()
}

pub fn set(on: bool) -> Result<(), String> {
    if on {
        write(&command().ok_or("chemin de l’appli introuvable")?)
    } else {
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME) }
            .ok()
            .map_err(|e| e.message())
    }
}

/// Starts `exe` with Windows, rather than the exe that runs: the installation does it for the
/// installed one, whose file stays when the downloaded one is deleted.
pub fn set_for(exe: &Path) -> Result<(), String> {
    write(&command_for(exe))
}

fn write(command: &str) -> Result<(), String> {
    let command: Vec<u16> = command.encode_utf16().chain([0]).collect();
    let result: WIN32_ERROR = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            RUN,
            NAME,
            REG_SZ.0,
            Some(command.as_ptr().cast()),
            (command.len() * 2) as u32,
        )
    };
    result.ok().map_err(|e| e.message())
}

/// The entry follows the exe that runs, but for one thing: an entry that points to the installed
/// exe, still there, stays. A downloaded exe run by hand must not pull Windows' startup away
/// from the installation (and leave it pointing at a file that goes).
fn follows(registered: &str, current: &str, installed: Option<&Path>) -> bool {
    let command_path = |c: &str| {
        c.trim_start_matches('"')
            .split('"')
            .next()
            .map(PathBuf::from)
    };
    if registered == current {
        return false;
    }
    let keeps = installed.is_some_and(|i| {
        command_path(registered).is_some_and(|r| {
            r.to_string_lossy()
                .eq_ignore_ascii_case(&i.to_string_lossy())
        }) && i.exists()
    });
    !keeps
}

/// The exe is portable, and each version is a new file: the entry follows the one that runs.
/// An entry under the app's former name becomes one under its name.
pub fn follow_exe() {
    let former = registered(FORMER_NAME).is_some();
    if former {
        let _ = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, FORMER_NAME) };
    }
    if let Some(current) = command()
        && (former
            || registered(NAME).is_some_and(|r| follows(&r, &current, installer::exe().as_deref())))
    {
        let _ = set(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_entry_follows_the_exe_that_runs_unless_it_is_the_installed_one() {
        let installed = std::env::temp_dir().join("bruitage-autostart-test.exe");
        std::fs::write(&installed, b"MZ").unwrap();
        let cmd = |p: &Path| format!("\"{}\" {HIDDEN}", p.display());
        let downloaded = Path::new(r"C:\Users\me\Downloads\Bruitage-0.10.30.exe");
        let older = Path::new(r"C:\Users\me\Downloads\Bruitage-0.10.28.exe");
        // The entry already is the running exe: nothing to do.
        assert!(!follows(&cmd(downloaded), &cmd(downloaded), None));
        // A new download replaces an entry that pointed to an older download.
        assert!(follows(&cmd(older), &cmd(downloaded), Some(&installed)));
        // The installed exe, still there, keeps the entry, in whatever case Windows wrote it.
        let upper = cmd(&installed).to_uppercase();
        assert!(!follows(
            &cmd(&installed),
            &cmd(downloaded),
            Some(&installed)
        ));
        assert!(!follows(&upper, &cmd(downloaded), Some(&installed)));
        // The installed exe, gone: the entry would point nowhere, so it follows.
        std::fs::remove_file(&installed).unwrap();
        assert!(follows(
            &cmd(&installed),
            &cmd(downloaded),
            Some(&installed)
        ));
        // And a run of the installed exe itself takes an entry that pointed elsewhere.
        assert!(follows(
            &cmd(downloaded),
            &cmd(&installed),
            Some(&installed)
        ));
    }
}
