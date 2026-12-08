// Starting the app again once the running instance has closed, through Explorer: Explorer is the
// parent of what the user opens by hand, so nothing that launched this app (a browser that ran
// the downloaded exe) is left above it; and an update starts the new exe the same way.
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;

use crate::filter::{CREATE_NO_WINDOW, powershell, quote};

/// The PowerShell script that waits for the process `pid` to exit, then starts `start` through
/// Explorer. Waiting matters: the instance still closing holds the app's mutex, and a new one
/// started too early would just leave. Nothing is removed here: whatever the new exe does, the
/// old files stay until it has run.
fn script(pid: u32, start: &Path) -> String {
    format!(
        "Wait-Process -Id {pid} -Timeout 60 -ErrorAction SilentlyContinue;          Start-Process -FilePath explorer.exe -ArgumentList ('\"' + {} + '\"')",
        quote(start)
    )
}

fn spawn(pid: u32, start: &Path) -> Result<(), String> {
    Command::new(powershell())
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            &script(pid, start),
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(drop)
        .map_err(|e| e.to_string())
}

/// Starts this exe again, apart from what launched it, once this instance has closed. The
/// caller closes the window right after.
pub fn apart() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    start_after_exit(&exe)
}

/// Starts `start`, the new version, once this instance has closed. The caller closes the window
/// right after.
pub fn into(start: &Path) -> Result<(), String> {
    start_after_exit(start)
}

fn start_after_exit(start: &Path) -> Result<(), String> {
    spawn(std::process::id(), start)
}

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::Duration;

    use super::*;
    use crate::audio::loopback::processes;

    #[test]
    fn the_relaunch_waits_for_the_exit_and_quotes_the_path() {
        let exe = Path::new(r"C:\Users\O'Neil\Apps & more\Bruitage.exe");
        let script = script(4242, exe);
        // Waits for this very process, then hands the quoted path to Explorer.
        assert!(script.starts_with("Wait-Process -Id 4242 "), "{script}");
        assert!(script.contains("-FilePath explorer.exe"), "{script}");
        // The apostrophe is doubled inside the PowerShell string; the path stays in quotes.
        assert!(
            script.contains(r"'C:\Users\O''Neil\Apps & more\Bruitage.exe'"),
            "{script}"
        );
        assert!(script.contains(r#"('"' + 'C:"#), "{script}");
        assert!(script.ends_with(r#"+ '"')"#), "{script}");
    }

    /// Runs the real command: a program with a space in its path, started after a process that
    /// is already gone, must come up as a child of Explorer. Opens a console for a moment, hence ignored by default:
    /// `cargo test the_relaunch_really -- --ignored`.
    #[test]
    #[ignore = "starts a real program through Explorer"]
    fn the_relaunch_really_starts_the_program_under_explorer() {
        let mut gone = Command::new("cmd").args(["/c", "exit"]).spawn().unwrap();
        let dead = gone.id();
        gone.wait().unwrap();
        let dir = std::env::temp_dir().join("bruitage relaunch test");
        std::fs::create_dir_all(&dir).unwrap();
        // A copy of cmd.exe: it runs from anywhere, and its name is not that of any real program.
        let name = "relaunch probe.exe";
        let exe = dir.join(name);
        std::fs::copy(r"C:\Windows\System32\cmd.exe", &exe).unwrap();
        spawn(dead, &exe).unwrap();
        let mut found = None;
        for _ in 0..60 {
            thread::sleep(Duration::from_millis(250));
            let all = processes();
            found = all
                .iter()
                .find(|(_, (parent, e))| {
                    e.eq_ignore_ascii_case(name)
                        && all
                            .get(parent)
                            .is_some_and(|(_, p)| p.eq_ignore_ascii_case("explorer.exe"))
                })
                .map(|(pid, _)| *pid);
            if found.is_some() {
                break;
            }
        }
        if let Some(pid) = found {
            let _ = Command::new("taskkill")
                .args(["/F", "/PID", &pid.to_string()])
                .output();
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert!(found.is_some(), "no {name} started under explorer.exe");
    }
}
