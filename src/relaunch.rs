// Starting the app again once the running instance has closed, through Explorer: Explorer is the
// parent of what the user opens by hand, so nothing that launched this app (a browser that ran
// the downloaded exe) is left above it; and an update or an installation starts the new exe the
// same way. Also removing the folder of an exe that is running, once it has exited.
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;

use crate::filter::{CREATE_NO_WINDOW, powershell, quote};

/// What every script starts with: waiting for the process `pid` to exit. The instance still
/// closing holds the app's mutex, and keeps its exe locked; a new one started, or a folder
/// removed, too early would fail.
fn after_exit(pid: u32) -> String {
    format!("Wait-Process -Id {pid} -Timeout 60 -ErrorAction SilentlyContinue; ")
}

/// The script that starts `start` through Explorer once `pid` has exited. Nothing is removed
/// here: whatever the new exe does, the old files stay until it has run.
fn script(pid: u32, start: &Path) -> String {
    format!(
        "{}Start-Process -FilePath explorer.exe -ArgumentList ('\"' + {} + '\"')",
        after_exit(pid),
        quote(start)
    )
}

/// The script that removes the folder `dir` once `pid` has exited, trying again for a few
/// seconds while something (an antivirus) still holds a file.
fn removal_script(pid: u32, dir: &Path) -> String {
    let dir = quote(dir);
    format!(
        "{}for ($i = 0; $i -lt 20 -and (Test-Path -LiteralPath {dir}); $i++) {{ \
         Remove-Item -LiteralPath {dir} -Recurse -Force -ErrorAction SilentlyContinue; \
         if (Test-Path -LiteralPath {dir}) {{ Start-Sleep -Milliseconds 300 }} }}",
        after_exit(pid)
    )
}

fn run(script: &str) -> Result<(), String> {
    Command::new(powershell())
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            script,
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
    into(&exe)
}

/// Starts `start`, the new version (or the installed copy), once this instance has closed. The
/// caller closes the window right after.
pub fn into(start: &Path) -> Result<(), String> {
    run(&script(std::process::id(), start))
}

/// Removes `dir` once this process has exited: its own exe is in it, and Windows will not
/// delete a running exe.
pub fn remove_after_exit(dir: &Path) -> Result<(), String> {
    run(&removal_script(std::process::id(), dir))
}

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::Duration;

    use super::*;
    use crate::audio::loopback::processes;

    /// A process id that no longer exists.
    fn dead_pid() -> u32 {
        let mut gone = Command::new("cmd").args(["/c", "exit"]).spawn().unwrap();
        let pid = gone.id();
        gone.wait().unwrap();
        pid
    }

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

    #[test]
    fn the_removal_waits_for_the_exit_and_quotes_the_folder() {
        let script = removal_script(9, Path::new(r"C:\Users\O'Neil\Programs\Bruitage"));
        assert!(script.starts_with("Wait-Process -Id 9 "), "{script}");
        assert!(
            script.contains(r"-LiteralPath 'C:\Users\O''Neil\Programs\Bruitage' -Recurse"),
            "{script}"
        );
    }

    /// Runs the real script on a folder of its own, after a process that is already gone.
    #[test]
    fn the_removal_really_removes_the_folder() {
        let dir = std::env::temp_dir().join("bruitage removal test");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub").join("a.txt"), b"a").unwrap();
        run(&removal_script(dead_pid(), &dir)).unwrap();
        for _ in 0..40 {
            if !dir.exists() {
                break;
            }
            thread::sleep(Duration::from_millis(250));
        }
        let gone = !dir.exists();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(gone, "the folder is still there");
    }

    /// Runs the real command: a program with a space in its path, started after a process that
    /// is already gone, must come up as a child of Explorer. Opens a console for a moment, hence
    /// ignored by default: `cargo test the_relaunch_really -- --ignored`.
    #[test]
    #[ignore = "starts a real program through Explorer"]
    fn the_relaunch_really_starts_the_program_under_explorer() {
        let dir = std::env::temp_dir().join("bruitage relaunch test");
        std::fs::create_dir_all(&dir).unwrap();
        // A copy of cmd.exe: it runs from anywhere, and its name is not that of any real program.
        let name = "relaunch probe.exe";
        let exe = dir.join(name);
        std::fs::copy(r"C:\Windows\System32\cmd.exe", &exe).unwrap();
        run(&script(dead_pid(), &exe)).unwrap();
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
