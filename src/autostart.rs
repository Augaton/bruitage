// Starting with Windows: a value in the current user's Run key, which launches the exe hidden
// in the notification area.
use std::path::{Path, PathBuf};

use crate::installer;
use crate::reg;

const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const NAME: &str = "Bruitage";
const FORMER_NAME: &str = "Soundpad Improved"; // the app's name before 0.4
/// On the command line: start hidden in the notification area.
pub const HIDDEN: &str = "--tray";

fn command_for(exe: &Path) -> String {
    format!("\"{}\" {HIDDEN}", exe.display())
}

fn command() -> Option<String> {
    Some(command_for(&std::env::current_exe().ok()?))
}

pub fn enabled() -> bool {
    reg::string(RUN, NAME).is_some()
}

pub fn set(on: bool) -> Result<(), String> {
    if on {
        write(&command().ok_or("chemin de l’appli introuvable")?)
    } else {
        reg::delete_value(RUN, NAME)
    }
}

/// Starts `exe` with Windows, rather than the exe that runs: the installation does it for the
/// installed one, whose file stays when the downloaded one is deleted.
pub fn set_for(exe: &Path) -> Result<(), String> {
    write(&command_for(exe))
}

fn write(command: &str) -> Result<(), String> {
    reg::set_string(RUN, NAME, command)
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
    let former = reg::string(RUN, FORMER_NAME).is_some();
    if former {
        let _ = reg::delete_value(RUN, FORMER_NAME);
    }
    if let Some(current) = command()
        && (former
            || reg::string(RUN, NAME)
                .is_some_and(|r| follows(&r, &current, installer::exe().as_deref())))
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
