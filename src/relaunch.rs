// Starting the app again once the running instance has closed, through Explorer: Explorer is the
// parent of what the user opens by hand, so nothing that launched this app (a browser that ran
// the downloaded exe) is left above it; and an update or an installation starts the new exe the
// same way. No script is involved: the running instance leaves a note in the data folder and asks
// Explorer to open the new exe at once; the new exe, finding the note, waits for the old instance
// to close (its mutex goes) before it takes over. Also removing the folder of an exe that is
// running, once it has exited, which does need a process that outlives it.
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::SystemInformation::GetWindowsDirectoryW;
use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
use windows::core::PCWSTR;

use crate::filter::{CREATE_NO_WINDOW, powershell, quote};

/// A note older than this is not about the start that finds it (the relaunch failed, or the app
/// was closed since): an ordinary double-click must never wait on it.
const FRESH: Duration = Duration::from_secs(60);
/// How long the new instance waits for the old one to close, at most.
const CLOSING: Duration = Duration::from_secs(30);

fn marker() -> PathBuf {
    crate::store::data_dir().join("relaunch.txt")
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The note "the next start is the relaunch of this instance": the time it was written.
fn leave_marker(path: &Path) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, now().to_string()).map_err(|e| e.to_string())
}

/// Whether an instance holds the mutex `name`.
fn held(name: &[u16]) -> bool {
    // SAFETY: `name` ends with a zero; the handle, if any, is closed at once.
    match unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, PCWSTR(name.as_ptr())) } {
        Ok(handle) => {
            let _ = unsafe { CloseHandle(handle) };
            true
        }
        Err(_) => false,
    }
}

/// At the start, before looking for another instance: if the one that started this was asking
/// for it (a fresh note), waits until it has closed, so that this one takes over instead of
/// waking it. `instance` is the name of the mutex an instance holds, zero-terminated.
pub fn wait_for_previous(instance: &[u16]) {
    wait_until(&marker(), instance, CLOSING);
}

fn wait_until(marker: &Path, instance: &[u16], limit: Duration) {
    let Ok(text) = std::fs::read_to_string(marker) else {
        return;
    };
    let _ = std::fs::remove_file(marker);
    let written: u64 = text.trim().parse().unwrap_or(0);
    if now().saturating_sub(written) > FRESH.as_secs() {
        return;
    }
    let end = Instant::now() + limit;
    while held(instance) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Explorer from the Windows folder, never one found next to the exe or on the PATH.
fn explorer() -> PathBuf {
    let mut buf = [0u16; 260];
    let n = unsafe { GetWindowsDirectoryW(Some(&mut buf)) } as usize;
    let windows = if n > 0 && n < buf.len() {
        PathBuf::from(String::from_utf16_lossy(&buf[..n]))
    } else {
        PathBuf::from(r"C:\Windows")
    };
    windows.join("explorer.exe")
}

/// Asks the running Explorer to open `start`: it becomes the parent of the new process.
fn open_with_explorer(start: &Path) -> Result<(), String> {
    Command::new(explorer())
        .arg(start)
        .spawn()
        .map(drop)
        .map_err(|e| e.to_string())
}

/// The script that removes the folder `dir` once `pid` has exited, trying again for a few
/// seconds while something (an antivirus) still holds a file.
fn removal_script(pid: u32, dir: &Path) -> String {
    let dir = quote(dir);
    format!(
        "Wait-Process -Id {pid} -Timeout 60 -ErrorAction SilentlyContinue; \
         for ($i = 0; $i -lt 20 -and (Test-Path -LiteralPath {dir}); $i++) {{ \
         Remove-Item -LiteralPath {dir} -Recurse -Force -ErrorAction SilentlyContinue; \
         if (Test-Path -LiteralPath {dir}) {{ Start-Sleep -Milliseconds 300 }} }}"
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
    let note = marker();
    leave_marker(&note)?;
    open_with_explorer(start).inspect_err(|_| {
        let _ = std::fs::remove_file(&note);
    })
}

/// Removes `dir` once this process has exited: its own exe is in it, and Windows will not
/// delete a running exe.
pub fn remove_after_exit(dir: &Path) -> Result<(), String> {
    run(&removal_script(std::process::id(), dir))
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use windows::Win32::System::Threading::CreateMutexW;

    use super::*;
    use crate::audio::loopback::processes;

    /// A process id that no longer exists.
    fn dead_pid() -> u32 {
        let mut gone = Command::new("cmd").args(["/c", "exit"]).spawn().unwrap();
        let pid = gone.id();
        gone.wait().unwrap();
        pid
    }

    /// A mutex name of its own, zero-terminated, as an instance of the app would hold.
    fn mutex_name(test: &str) -> Vec<u16> {
        format!("Local\\BruitageTest-{}-{test}", std::process::id())
            .encode_utf16()
            .chain([0])
            .collect()
    }

    /// Holds the mutex `name` for `hold`, in a thread of its own, and returns once it is held.
    fn instance(name: &[u16], hold: Duration) -> thread::JoinHandle<()> {
        let (name, (tx, rx)) = (name.to_vec(), mpsc::channel());
        let thread = thread::spawn(move || {
            let mutex = unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) }.unwrap();
            tx.send(()).unwrap();
            thread::sleep(hold);
            let _ = unsafe { CloseHandle(mutex) };
        });
        rx.recv().unwrap();
        thread
    }

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("bruitage-relaunch-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_fresh_note_makes_the_new_start_wait_for_the_old_instance_to_close() {
        let dir = scratch("wait");
        let note = dir.join("relaunch.txt");
        let name = mutex_name("wait");
        let old = instance(&name, Duration::from_millis(500));
        leave_marker(&note).unwrap();
        let began = Instant::now();
        wait_until(&note, &name, Duration::from_secs(10));
        let waited = began.elapsed();
        old.join().unwrap();
        assert!(!held(&name), "the old instance is gone");
        assert!(
            waited >= Duration::from_millis(300) && waited < Duration::from_secs(5),
            "waited {waited:?}"
        );
        assert!(!note.exists(), "the note is used once");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_ordinary_start_never_waits() {
        let dir = scratch("ordinary");
        let note = dir.join("relaunch.txt");
        let name = mutex_name("ordinary");
        let other = instance(&name, Duration::from_millis(1500));
        // No note: another instance is running, and this start must find out at once.
        let began = Instant::now();
        wait_until(&note, &name, Duration::from_secs(10));
        assert!(began.elapsed() < Duration::from_millis(400));
        // A note from long ago (a relaunch that never happened) is not about this start either,
        // and goes.
        std::fs::write(&note, (now() - 3600).to_string()).unwrap();
        wait_until(&note, &name, Duration::from_secs(10));
        assert!(began.elapsed() < Duration::from_millis(800));
        assert!(!note.exists());
        // Nor is a note that is no time at all.
        std::fs::write(&note, "not a time").unwrap();
        wait_until(&note, &name, Duration::from_secs(10));
        assert!(began.elapsed() < Duration::from_millis(1200));
        other.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_wait_gives_up_when_the_old_instance_never_closes() {
        let dir = scratch("giveup");
        let note = dir.join("relaunch.txt");
        let name = mutex_name("giveup");
        let stuck = instance(&name, Duration::from_millis(1500));
        leave_marker(&note).unwrap();
        let began = Instant::now();
        wait_until(&note, &name, Duration::from_millis(300));
        let waited = began.elapsed();
        assert!(
            waited >= Duration::from_millis(250) && waited < Duration::from_millis(1000),
            "waited {waited:?}"
        );
        stuck.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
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

    /// Runs the real command: a program with a space in its path, handed to Explorer, must come
    /// up as a child of Explorer. Opens a console for a moment, hence ignored by default:
    /// `cargo test the_relaunch_really -- --ignored`.
    #[test]
    #[ignore = "starts a real program through Explorer"]
    fn the_relaunch_really_starts_the_program_under_explorer() {
        let dir = std::env::temp_dir().join("bruitage relaunch test");
        std::fs::create_dir_all(&dir).unwrap();
        // A copy of cmd.exe: it runs from anywhere, and its name is not that of any real program.
        let name = "relaunch probe.exe";
        let exe = dir.join(name);
        std::fs::copy(r"C:\Windows\System32\cmd.exe", &exe).unwrap();
        open_with_explorer(&exe).unwrap();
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
