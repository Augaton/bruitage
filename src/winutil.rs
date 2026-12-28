// What several parts of the app need from Windows, and that belongs to none of them: a SHA-256,
// the system's own PowerShell (never one found next to the exe or on the PATH), the folders
// the app starts programs from, and a file written so that it is really on the disk.
use std::fs::File;
use std::io::{self, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{
    BCRYPT_SHA256_ALG_HANDLE, BCryptHash, CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN,
    CryptProtectData, CryptUnprotectData,
};
use windows::Win32::System::SystemInformation::{
    GetLocalTime, GetSystemDirectoryW, GetWindowsDirectoryW, OSVERSIONINFOW,
};
use windows::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL,
};

pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// SHA-256 in upper-case hex, as Get-FileHash writes it.
pub fn sha256(data: &[u8]) -> String {
    let mut out = [0u8; 32];
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut out) };
    assert!(status.is_ok(), "SHA-256 indisponible ({status:?})");
    out.iter().map(|b| format!("{b:02X}")).collect()
}

/// `data` encrypted by Windows for this user on this computer (DPAPI), or the reverse. None when
/// Windows refuses: another user or computer made it.
pub fn protect(data: &[u8]) -> Option<Vec<u8>> {
    blob(data, |input, output| unsafe {
        CryptProtectData(
            input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            output,
        )
    })
}

pub fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
    blob(data, |input, output| unsafe {
        CryptUnprotectData(
            input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            output,
        )
    })
}

fn blob(
    data: &[u8],
    call: impl FnOnce(&CRYPT_INTEGER_BLOB, &mut CRYPT_INTEGER_BLOB) -> windows::core::Result<()>,
) -> Option<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(data.len()).ok()?,
        pbData: data.as_ptr().cast_mut(), // only read
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    call(&input, &mut output).ok()?;
    // SAFETY: on success, `output` is a buffer of that length, ours to copy then to free.
    unsafe {
        let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(output.pbData.cast())));
        Some(bytes)
    }
}

/// A folder Windows names, read with `read`; `fallback` when it cannot say.
fn folder(read: impl FnOnce(&mut [u16]) -> u32, fallback: &str) -> PathBuf {
    let mut buf = [0u16; 260];
    let n = read(&mut buf) as usize;
    if n > 0 && n < buf.len() {
        PathBuf::from(String::from_utf16_lossy(&buf[..n]))
    } else {
        PathBuf::from(fallback)
    }
}

/// The Windows folder (C:\Windows).
pub fn windows_dir() -> PathBuf {
    folder(|b| unsafe { GetWindowsDirectoryW(Some(b)) }, r"C:\Windows")
}

/// System32's PowerShell, never one found next to the exe or on the PATH.
pub fn powershell() -> PathBuf {
    let system = folder(
        |b| unsafe { GetSystemDirectoryW(Some(b)) },
        r"C:\Windows\System32",
    );
    system.join(r"WindowsPowerShell\v1.0\powershell.exe")
}

/// PowerShell running `script` as the user, without a window.
pub fn run_script(script: &str) -> Command {
    let mut command = Command::new(powershell());
    command
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            script,
        ])
        .creation_flags(CREATE_NO_WINDOW);
    command
}

/// Writes `bytes` to `path`, and returns once they are on the disk. For a file that is then
/// renamed over another: `fs::write` alone leaves the data in the system's cache, and a power cut
/// after the rename can leave an empty file in place of the old one and the new one both.
pub fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Today where the user is, "2026-12-24": sorted by name, such days are in order.
pub fn today() -> String {
    let now = unsafe { GetLocalTime() };
    format!("{:04}-{:02}-{:02}", now.wYear, now.wMonth, now.wDay)
}

pub fn now() -> String {
    let now = unsafe { GetLocalTime() };
    let time = (now.wHour, now.wMinute, now.wSecond);
    format!("{} {:02}:{:02}:{:02}", today(), time.0, time.1, time.2)
}

pub fn windows_version() -> String {
    let mut info = OSVERSIONINFOW {
        dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    if unsafe { RtlGetVersion(&mut info) }.is_err() {
        return "Windows inconnu".into();
    }
    let name = if info.dwBuildNumber >= 22000 { 11 } else { 10 };
    format!("Windows {name} ({})", info.dwBuildNumber)
}

/// For a thread that produces sound on time, as cpal does for its own: a game that takes the
/// whole processor must not cut it.
pub fn audio_priority() {
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) };
}

/// A PowerShell single-quoted string.
pub fn quote(p: &Path) -> String {
    format!("'{}'", p.to_string_lossy().replace('\'', "''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_synced_write_replaces_what_was_there() {
        let file = std::env::temp_dir().join(format!("bruitage-synced-{}", std::process::id()));
        write_synced(&file, b"a longer text than the next one").unwrap();
        write_synced(&file, b"short").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"short");
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn what_is_protected_comes_back_and_nothing_else_does() {
        let secret = protect(b"ab12").unwrap();
        assert!(!secret.windows(4).any(|w| w == b"ab12"));
        assert_eq!(unprotect(&secret).as_deref(), Some(&b"ab12"[..]));
        let mut altered = secret.clone();
        *altered.last_mut().unwrap() ^= 1;
        assert_eq!(unprotect(&altered), None);
        assert_eq!(unprotect(b"ab12"), None);
    }

    #[test]
    fn sha256_matches_the_standard() {
        assert_eq!(
            sha256(b"abc"),
            "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD"
        );
    }

    #[test]
    fn powershell_comes_from_system32() {
        let p = powershell();
        assert!(p.is_absolute() && p.exists(), "{}", p.display());
    }

    #[test]
    fn quotes_survive_an_apostrophe() {
        assert_eq!(
            quote(Path::new(r"C:\Users\O'Brien\x.ps1")),
            r"'C:\Users\O''Brien\x.ps1'"
        );
    }
}
