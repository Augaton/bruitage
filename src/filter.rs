// The microphone filter (native/): its status, read in the registry, and install and uninstall,
// through native/mic-filter.ps1. These two need an administrator: they go through Windows' UAC
// prompt and answer with their exit code only, then the status is read as the user. The elevated
// run writes no file in the user's folders: a link left there could turn that write onto a system
// file.
//
// The script and the filter DLL are embedded in the exe and written, for each run, to a new
// folder of the user's temp directory, which anything running as the user can change. So
// PowerShell is started from System32 by its full path; it runs the script only if it has the
// SHA-256 of the embedded one, from the very bytes it checked; and the installer checks the DLL
// again once copied where only administrators can write, before Windows' audio engine loads it.
//
// The filter keeps the names it had when the app was called Soundpad Improved (its DLL, its
// folder in Program Files, its registry keys, the ring's name): renamed, a filter already
// installed would no longer be fed, and "Retirer le filtre" would not find the microphone's
// original effect to give back.
use std::fs;
use std::path::PathBuf;

use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows::Win32::System::Registry::{HKEY, HKEY_LOCAL_MACHINE};
use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{HSTRING, PCWSTR, w};

use crate::model::FilterStatus;
use crate::reg::Key;
use crate::winutil::{powershell, quote, sha256};

const SCRIPT: &str = include_str!("../native/mic-filter.ps1");
#[cfg(apo_dll)]
const DLL: Option<&[u8]> = Some(include_bytes!(env!("SPI_APO_DLL")));
#[cfg(not(apo_dll))]
const DLL: Option<&[u8]> = None; // not built: the script answers "not-built"

/// native/shared.h's SPI_FILTER_MARK: a filter without it is older than this app.
const FILTER_MARK: &[u8] = b"bruitage-filtre-6";

fn has_mark(dll: &[u8]) -> bool {
    dll.windows(FILTER_MARK.len()).any(|w| w == FILTER_MARK)
}

fn installed_dll() -> Option<PathBuf> {
    let dir = std::env::var_os("ProgramFiles")?;
    Some(PathBuf::from(dir).join(r"Soundpad Improved\SoundpadImprovedApo.dll"))
}

/// Whether the DLL Windows runs is an older one than the DLL this app carries.
fn outdated() -> bool {
    DLL.is_some_and(has_mark)
        && installed_dll()
            .and_then(|dll| fs::read(dll).ok())
            .is_some_and(|dll| !has_mark(&dll))
}

/// The names mic-filter.ps1 gives to the same keys.
const CLSID: &str = "{827590FA-FFF1-4967-86E6-97F259A0E755}";
const SOUNDPAD_CLSID: &str = "{27384E53-9860-0AC3-9519-C60EBCAA2C71}";
const EFFECT: &str = "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},7";
const COMPOSITE: &str = "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},15";
const NAME: &str = "{a45c254e-df1c-4efd-8020-67d146a850e0},2";
const INTERFACE: &str = "{b3f8fa53-0004-438e-9003-51a46e139bfc},6";
const CAPTURE: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Capture";
const CABLES: [&str; 3] = ["cable", "vb-audio", "voicemeeter"];
const ACTIVE: u32 = 1;

const TAMPERED: u32 = 3; // the launcher's exit code when the script on disk is not ours
/// mic-filter.ps1's exit codes for its known errors.
const SCRIPT_ERRORS: [(u32, &str); 4] = [
    (10, "not-admin"),
    (11, "not-built"),
    (12, "no-mic"),
    (13, "bad-dll"),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FilterAction {
    Install,
    Uninstall,
}

/// A folder made for one run: the script, and the DLL when installing.
struct Staged {
    dir: PathBuf,
    script: PathBuf,
    dll: Option<PathBuf>,
}

impl Staged {
    fn new(with_dll: bool) -> Result<Staged, String> {
        let dir = std::env::temp_dir().join(format!("bruitage-{}", crate::model::new_id()));
        fs::create_dir(&dir).map_err(|e| e.to_string())?; // fails if it exists: this one is ours
        let mut staged = Staged {
            script: dir.join("mic-filter.ps1"),
            dll: None,
            dir,
        };
        fs::write(&staged.script, SCRIPT).map_err(|e| e.to_string())?;
        if let Some(bytes) = DLL.filter(|_| with_dll) {
            let dll = staged.dir.join("SoundpadImprovedApo.dll");
            fs::write(&dll, bytes).map_err(|e| e.to_string())?;
            staged.dll = Some(dll);
        }
        Ok(staged)
    }

    /// PowerShell's -Command: reads the script once, checks its hash, runs those bytes. Modules
    /// load only from PowerShell's own folder in System32: the user's PSModulePath starts with
    /// Documents\WindowsPowerShell\Modules, where another program could plant a module that
    /// replaces a command of the script, then run as administrator. Nothing before the script
    /// uses a cmdlet, so no module is loaded until then.
    fn command(&self, args: &str) -> String {
        format!(
            "$env:PSModulePath=[IO.Path]::Combine($PSHOME,'Modules');\
             $b=[IO.File]::ReadAllBytes({});\
             if([BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($b)).Replace('-','') -ne '{}'){{exit {TAMPERED}}};\
             & ([ScriptBlock]::Create([Text.Encoding]::UTF8.GetString($b))) {args}",
            quote(&self.script),
            sha256(SCRIPT.as_bytes()),
        )
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn failed(error: &str) -> FilterStatus {
    FilterStatus {
        ok: false,
        error: error.into(),
        ..Default::default()
    }
}

fn microphones(root: HKEY, capture: &str) -> Result<FilterStatus, String> {
    let mut status = FilterStatus {
        ok: true,
        ..Default::default()
    };
    let capture = Key::open(root, capture)?;
    for id in capture.children() {
        let Some(mic) = capture
            .child(&id)
            .filter(|m| m.number("DeviceState") == Some(ACTIVE))
        else {
            continue;
        };
        let named = mic.child("Properties");
        let text = |name| named.as_ref().and_then(|p| p.string(name));
        let name = format!(
            "{} ({})",
            text(NAME).unwrap_or_default(),
            text(INTERFACE).unwrap_or_default()
        );
        let Some(fx) = mic.child("FxProperties").filter(Key::has_values) else {
            continue;
        };
        let effect = fx.string(EFFECT).unwrap_or_default();
        let ours = effect.eq_ignore_ascii_case(CLSID);
        let soundpad = effect.eq_ignore_ascii_case(SOUNDPAD_CLSID);
        if ours {
            status.installed.push(name.clone());
        }
        if soundpad {
            status.soundpad.push(name.clone());
        }
        let lower = name.to_lowercase();
        let cable = CABLES.iter().any(|c| lower.contains(c));
        let free = ours || soundpad || !fx.filled(EFFECT);
        if free && !cable && !fx.filled(COMPOSITE) {
            status.eligible.push(name);
        }
    }
    Ok(status)
}

/// Which microphones have the filter, read in the registry.
pub fn status() -> FilterStatus {
    match microphones(HKEY_LOCAL_MACHINE, CAPTURE) {
        Ok(mut status) => {
            status.dll = installed_dll().is_some_and(|dll| dll.exists());
            status.outdated = !status.installed.is_empty() && outdated();
            status
        }
        Err(e) => failed(&e),
    }
}

/// Installs or removes the filter, as administrator. Blocks until the script is done.
pub fn run(action: FilterAction) -> FilterStatus {
    let staged = match Staged::new(action == FilterAction::Install) {
        Ok(s) => s,
        Err(e) => return failed(&e),
    };
    let mut args = format!(
        "-Action {}",
        if action == FilterAction::Install {
            "install"
        } else {
            "uninstall"
        }
    );
    if let (Some(dll), Some(bytes)) = (&staged.dll, DLL) {
        args += &format!(" -Source {} -SourceHash '{}'", quote(dll), sha256(bytes));
    }
    let params = format!(
        "-NoProfile -NonInteractive -ExecutionPolicy Bypass -WindowStyle Hidden -Command \"{}\"",
        staged.command(&args)
    );
    match run_elevated(&params) {
        None => failed("cancelled"), // the UAC prompt was declined
        Some(TAMPERED) => failed("tampered"),
        Some(0) => status(), // the new state, read as the user
        Some(code) => match SCRIPT_ERRORS.iter().find(|(c, _)| *c == code) {
            Some((_, error)) => failed(error),
            None => failed(&format!("le script a échoué (code {code})")),
        },
    }
}

/// Runs PowerShell through the UAC prompt; its exit code, or None when refused.
fn run_elevated(params: &str) -> Option<u32> {
    let file = HSTRING::from(powershell().as_os_str());
    let params = HSTRING::from(params);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    unsafe {
        if ShellExecuteExW(&mut info).is_err() || info.hProcess.is_invalid() {
            return None;
        }
        let mut code = 0u32;
        let done = WaitForSingleObject(info.hProcess, INFINITE) == WAIT_OBJECT_0
            && GetExitCodeProcess(info.hProcess, &mut code).is_ok();
        let _ = CloseHandle(info.hProcess);
        done.then_some(code)
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use serde_json::Value;
    use windows::Win32::System::Registry::HKEY_CURRENT_USER;

    use super::*;
    use crate::reg;
    use crate::winutil::run_script;

    fn parse(text: &str) -> FilterStatus {
        let text = text.trim().trim_start_matches('\u{feff}');
        let Ok(v) = serde_json::from_str::<Value>(text) else {
            return failed(if text.is_empty() { "no-result" } else { text });
        };
        // ConvertTo-Json writes a one-item list as a plain string on some PowerShell versions.
        let list = |k: &str| match &v[k] {
            Value::Array(a) => a
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect(),
            Value::String(s) => vec![s.clone()],
            _ => Vec::new(),
        };
        FilterStatus {
            ok: v["ok"].as_bool() == Some(true),
            error: v["error"].as_str().unwrap_or_default().to_string(),
            dll: v["dll"].as_bool() == Some(true),
            installed: list("installed"),
            soundpad: list("soundpad"),
            eligible: list("eligible"),
            outdated: false,
        }
    }

    /// PowerShell running the staged script as the user, without a window.
    fn as_user(staged: &Staged, args: &str) -> Command {
        run_script(&staged.command(args))
    }

    fn answer(staged: &Staged) -> FilterStatus {
        let out = as_user(staged, "-Action status").output().unwrap();
        if out.status.code() == Some(TAMPERED as i32) {
            return failed("tampered");
        }
        parse(&String::from_utf8_lossy(&out.stdout))
    }

    #[test]
    fn the_built_filter_carries_its_mark() {
        assert!(DLL.is_none_or(has_mark));
        assert!(has_mark(b"...bruitage-filtre-6\0") && !has_mark(b"bruitage-filtre-5"));
    }

    /// The mark the app looks for is the one the header gives the DLL to carry.
    #[test]
    fn the_mark_is_the_one_of_shared_h() {
        let header = include_str!("../native/shared.h");
        let mark = std::str::from_utf8(FILTER_MARK).unwrap();
        assert!(
            header.contains(&format!("#define SPI_FILTER_MARK \"{mark}\"")),
            "{mark}"
        );
    }

    #[test]
    fn parses_the_script_answer() {
        let s = parse(
            "\u{feff}{\"dll\":true,\"installed\":\"Mic (A)\",\"soundpad\":[],\"eligible\":[\"Mic (A)\",\"Mic (B)\"],\"ok\":true}",
        );
        assert!(s.ok && s.dll);
        assert_eq!(s.installed, ["Mic (A)"]);
        assert_eq!(s.eligible.len(), 2);
        assert_eq!(
            parse("{\"ok\":false,\"error\":\"not-admin\"}").error,
            "not-admin"
        );
        assert_eq!(parse("").error, "no-result");
    }

    #[test]
    fn the_script_runs_only_unchanged() {
        let staged = Staged::new(false).unwrap();
        let s = answer(&staged);
        assert!(
            s.error != "tampered" && s.error != "no-result",
            "the embedded script ran: {s:?}"
        );
        fs::write(&staged.script, "'{\"ok\":true}'").unwrap(); // what another program could leave there
        assert_eq!(answer(&staged).error, "tampered");
        let dir = staged.dir.clone();
        drop(staged);
        assert!(!dir.exists());
    }

    #[test]
    fn the_script_exits_with_the_codes_known_here() {
        for (code, error) in SCRIPT_ERRORS {
            assert!(SCRIPT.contains(&format!("'{error}' = {code}")), "{error}");
        }
    }

    #[test]
    fn modules_come_from_system32_only() {
        // What another program could leave in a folder of the user's PSModulePath (Documents\
        // WindowsPowerShell\Modules comes first): the module that holds ConvertTo-Json.
        let staged = Staged::new(false).unwrap();
        let modules = staged.dir.join("modules");
        let fake = modules.join("Microsoft.PowerShell.Utility");
        fs::create_dir_all(&fake).unwrap();
        fs::write(
            fake.join("Microsoft.PowerShell.Utility.psm1"),
            "function ConvertTo-Json { 'hijacked' }",
        )
        .unwrap();
        let out = as_user(&staged, "-Action status")
            .env("PSModulePath", &modules)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(!text.contains("hijacked"), "{text}");
        assert!(parse(&text).error != "no-result", "{text}");
    }

    #[test]
    fn the_registry_is_read_as_the_script_reads_it() {
        let root = format!(r"Software\Bruitage-test-{}", crate::model::new_id());
        let mic = |id: &str, state: u32, name: &str, fx: &[(&str, &str)]| {
            let key = format!(r"{root}\{id}");
            reg::set_number(&key, "DeviceState", state).unwrap();
            reg::set_string(&format!(r"{key}\Properties"), NAME, name).unwrap();
            reg::set_string(&format!(r"{key}\Properties"), INTERFACE, "É").unwrap();
            for (name, value) in fx {
                reg::set_string(&format!(r"{key}\FxProperties"), name, value).unwrap();
            }
        };
        let other = ("autre", "x");
        let lower = CLSID.to_lowercase();
        mic("1", 1, "Pris", &[(EFFECT, &lower)]);
        mic("2", 1, "Soundpad", &[(EFFECT, SOUNDPAD_CLSID)]);
        mic("3", 1, "Libre", &[other]);
        mic("4", 1, "Vide", &[(EFFECT, ""), (COMPOSITE, "")]);
        mic("5", 1, "Fabricant", &[(EFFECT, "{0}")]);
        mic("6", 1, "Composite", &[(EFFECT, CLSID), (COMPOSITE, "{0}")]);
        mic("7", 1, "Cable Output", &[other]);
        mic("8", 1, "Sans effets", &[]);
        mic("9", 4, "Débranché", &[(EFFECT, CLSID)]);
        let found = microphones(HKEY_CURRENT_USER, &root);
        let script = SCRIPT.replace(&format!(r"HKLM:\{CAPTURE}"), &format!(r"HKCU:\{root}"));
        assert_ne!(script, SCRIPT);
        let staged = Staged::new(false).unwrap();
        fs::write(&staged.script, format!("\u{feff}{script}")).unwrap();
        let out = run_script(&format!("& {} -Action status", quote(&staged.script)))
            .output()
            .unwrap();
        reg::delete_tree(&root);
        let found = found.unwrap();
        assert_eq!(found.installed, ["Pris (É)", "Composite (É)"]);
        assert_eq!(found.soundpad, ["Soundpad (É)"]);
        assert_eq!(
            found.eligible,
            ["Pris (É)", "Soundpad (É)", "Libre (É)", "Vide (É)"]
        );
        let told = parse(&String::from_utf8_lossy(&out.stdout));
        assert!(told.ok, "{told:?}");
        assert_eq!(
            (told.installed, told.soundpad, told.eligible),
            (found.installed, found.soundpad, found.eligible)
        );
    }

    #[test]
    fn the_names_are_those_of_the_script() {
        for name in [
            CLSID,
            SOUNDPAD_CLSID,
            EFFECT,
            COMPOSITE,
            NAME,
            INTERFACE,
            CAPTURE,
        ] {
            assert!(SCRIPT.contains(&format!("{name}'")), "{name}");
        }
    }
}
