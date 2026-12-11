// Installing for the current user: no administrator rights, and no second file to publish, the
// exe installs itself. It copies itself to %LOCALAPPDATA%\Programs\Bruitage\Bruitage.exe (a name
// that never changes, so that updates replace it in place), adds a Start menu shortcut and an
// entry in Windows' list of installed applications, whose uninstaller is `Bruitage.exe
// --uninstall`. The library and the settings stay in %APPDATA%\bruitage, installed or not.
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, IPersistFile,
};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_DWORD, REG_SZ, RegDeleteTreeW, RegSetKeyValueW,
};
use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::{
    IDYES, MB_DEFBUTTON2, MB_ICONINFORMATION, MB_ICONQUESTION, MB_ICONWARNING, MB_OK,
    MB_SETFOREGROUND, MB_YESNO, MESSAGEBOX_STYLE, MessageBoxW,
};
use windows::core::{Interface, PCWSTR, w};

use crate::filter::{self, FilterAction};
use crate::relaunch;
use crate::state::VERSION;
use crate::update::{beside, rename};

/// On the command line: what Windows runs from its list of installed applications.
pub const UNINSTALL: &str = "--uninstall";
const ABOUT: &str = "https://github.com/Augaton/bruitage";

/// Where everything of an installation goes.
struct Places {
    dir: PathBuf,      // the program
    shortcut: PathBuf, // in the Start menu
    key: String,       // under HKEY_CURRENT_USER: the entry of the list of installed applications
}

impl Places {
    fn exe(&self) -> PathBuf {
        self.dir.join("Bruitage.exe")
    }
}

fn places() -> Option<Places> {
    let local = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    let roaming = PathBuf::from(std::env::var_os("APPDATA")?);
    Some(Places {
        dir: local.join("Programs").join("Bruitage"),
        shortcut: roaming.join(r"Microsoft\Windows\Start Menu\Programs\Bruitage.lnk"),
        key: r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Bruitage".into(),
    })
}

/// The installed exe, where it would be.
pub fn exe() -> Option<PathBuf> {
    places().map(|p| p.exe())
}

/// The same file, however each path is written: in upper or lower case, with long or short
/// (`RUNNER~1`) names. Paths that do not exist are compared as written.
fn same(a: &Path, b: &Path) -> bool {
    let (a, b) = match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => (a, b),
        _ => (a.to_path_buf(), b.to_path_buf()),
    };
    a.to_string_lossy()
        .eq_ignore_ascii_case(&b.to_string_lossy())
}

/// This is the installed exe.
pub fn installed() -> bool {
    match (std::env::current_exe(), exe()) {
        (Ok(current), Some(installed)) => same(&current, &installed),
        _ => false,
    }
}

/// Whether to offer the installation: a published build, not a test profile (the new instance
/// would not inherit it), not the installed exe itself, and nothing installed yet: an exe
/// downloaded earlier and run again must never overwrite a newer installation.
fn can_offer(
    published: bool,
    test_profile: bool,
    is_installed_exe: bool,
    one_exists: bool,
) -> bool {
    published && !test_profile && !is_installed_exe && !one_exists
}

pub fn offered() -> bool {
    can_offer(
        VERSION.is_some(),
        std::env::var_os("SPI_USER_DATA").is_some(),
        installed(),
        installed_elsewhere(),
    )
}

/// An installation exists, and this is not it: another exe was run.
pub fn installed_elsewhere() -> bool {
    !installed() && exe().is_some_and(|e| e.exists())
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn wide_path(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain([0]).collect()
}

fn set_value(key: &str, name: &str, kind: u32, data: &[u8]) -> Result<(), String> {
    let (key, name) = (wide(key), wide(name));
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            kind,
            Some(data.as_ptr().cast()),
            data.len() as u32,
        )
    }
    .ok()
    .map_err(|e| e.message())
}

fn set_string(key: &str, name: &str, value: &str) -> Result<(), String> {
    let bytes: Vec<u8> = wide(value).iter().flat_map(|u| u.to_le_bytes()).collect();
    set_value(key, name, REG_SZ.0, &bytes)
}

fn set_number(key: &str, name: &str, value: u32) -> Result<(), String> {
    set_value(key, name, REG_DWORD.0, &value.to_le_bytes())
}

/// The entry of Windows' list of installed applications (Settings, Apps).
fn register(p: &Places, version: Option<&str>) -> Result<(), String> {
    let exe = p.exe();
    let kb = fs::metadata(&exe).map_or(0, |m| (m.len() / 1024) as u32);
    let strings = [
        ("DisplayName", "Bruitage".to_string()),
        ("DisplayIcon", exe.display().to_string()),
        ("InstallLocation", p.dir.display().to_string()),
        (
            "UninstallString",
            format!("\"{}\" {UNINSTALL}", exe.display()),
        ),
        ("URLInfoAbout", ABOUT.to_string()),
    ];
    for (name, value) in strings {
        set_string(&p.key, name, &value)?;
    }
    if let Some(v) = version {
        set_string(&p.key, "DisplayVersion", v)?;
    }
    for (name, value) in [("NoModify", 1), ("NoRepair", 1), ("EstimatedSize", kb)] {
        set_number(&p.key, name, value)?;
    }
    Ok(())
}

fn unregister(p: &Places) {
    let key = wide(&p.key);
    let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr())) };
}

/// A `.lnk` file that starts `target`.
fn shortcut(lnk: &Path, target: &Path) -> Result<(), String> {
    let message = |e: windows::core::Error| e.message();
    if let Some(folder) = lnk.parent() {
        fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    }
    let (target_w, lnk_w) = (wide_path(target), wide_path(lnk));
    let folder_w = target.parent().map(wide_path);
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED); // already done is fine
        let link: IShellLinkW =
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(message)?;
        link.SetPath(PCWSTR(target_w.as_ptr())).map_err(message)?;
        link.SetIconLocation(PCWSTR(target_w.as_ptr()), 0)
            .map_err(message)?;
        link.SetDescription(w!("Soundboard polyphonique"))
            .map_err(message)?;
        if let Some(folder) = &folder_w {
            link.SetWorkingDirectory(PCWSTR(folder.as_ptr()))
                .map_err(message)?;
        }
        link.cast::<IPersistFile>()
            .map_err(message)?
            .Save(PCWSTR(lnk_w.as_ptr()), true)
            .map_err(message)
    }
}

/// What the installation adds to what is always there: the exe, the Start menu shortcut and the
/// entry of the list of installed applications.
#[derive(Clone, Copy, Default)]
pub struct Options {
    pub desktop: bool, // a shortcut on the desktop
    pub boot: bool,    // started with Windows
}

/// The number of steps `install_with` reports: the exe, the Start menu shortcut, the entry of
/// the list of installed applications, the options.
pub const STEPS: usize = 4;

/// Copies `source` into the installation and registers it. Safe to repeat: it is also how an
/// installation is repaired. An exe already there is replaced, unless it is running. `done(n)`
/// is called once the n-th of the first three steps of `STEPS` is over.
fn install_steps(
    p: &Places,
    source: &Path,
    version: Option<&str>,
    done: &dyn Fn(usize),
) -> Result<PathBuf, String> {
    let exe = p.exe();
    fs::create_dir_all(&p.dir).map_err(|e| format!("{} : {e}", p.dir.display()))?;
    let staged = beside(&exe, ".new");
    // Read and written, not copied: a copy carries along the mark "downloaded from the Internet"
    // (a stream of the file), and SmartScreen would ask again at each start of the installed exe.
    let bytes = fs::read(source).map_err(|e| format!("lecture de l’exe : {e}"))?;
    fs::write(&staged, bytes).map_err(|e| format!("copie de l’exe : {e}"))?;
    if let Err(e) = rename(&staged, &exe) {
        let _ = fs::remove_file(&staged);
        return Err(format!(
            "{} ne peut pas être remplacé (est-il ouvert ?) : {e}",
            exe.display()
        ));
    }
    done(1);
    shortcut(&p.shortcut, &exe).map_err(|e| format!("raccourci du menu Démarrer : {e}"))?;
    done(2);
    register(p, version).map_err(|e| format!("liste des applications installées : {e}"))?;
    done(3);
    Ok(exe)
}

/// Installs this exe for the current user and returns the installed one, to start.
pub fn install() -> Result<PathBuf, String> {
    install_with(Options::default(), &|_| {})
}

/// The same, with the options; `done(n)` tells how far it is, out of `STEPS`. An option that
/// fails does not undo the installation: the program is there, and it can be set in the settings.
pub fn install_with(options: Options, done: &dyn Fn(usize)) -> Result<PathBuf, String> {
    let p = places().ok_or("dossiers de l’utilisateur introuvables")?;
    let source = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = install_steps(&p, &source, VERSION, done)?;
    if options.desktop
        && let Some(lnk) = desktop_shortcut()
    {
        let _ = shortcut(&lnk, &exe);
    }
    if options.boot {
        let _ = crate::autostart::set_for(&exe);
    }
    done(STEPS);
    Ok(exe)
}

/// The shortcut of the desktop, wherever Windows keeps it (OneDrive may have moved it).
fn desktop_shortcut() -> Option<PathBuf> {
    let folder = unsafe { SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None) }.ok()?;
    let path = unsafe { folder.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(folder.0.cast())) };
    path.map(|d| PathBuf::from(d).join("Bruitage.lnk"))
}

/// At start, from the installed exe: the entry of the list of installed applications shows the
/// version that runs, which an update changed.
pub fn refresh() {
    if installed()
        && let Some(p) = places()
    {
        let _ = register(&p, VERSION);
    }
}

/// What is left to do once this process has exited.
#[derive(Debug, PartialEq)]
enum Leftover {
    Nothing,
    Dir(PathBuf), // the program's folder holds the exe that is running
}

/// Removes the shortcut, the entry of the list, `data` if asked, and the program's folder: at
/// once, or, when `running` (this process) is in it, after this process has exited.
fn remove_from(
    p: &Places,
    data: Option<&Path>,
    running: Option<&Path>,
) -> Result<Leftover, String> {
    let _ = fs::remove_file(&p.shortcut);
    unregister(p);
    if let Some(data) = data
        && data
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("bruitage"))
        && data.exists()
    {
        fs::remove_dir_all(data).map_err(|e| format!("{} : {e}", data.display()))?;
    }
    if running.is_some_and(|r| r.starts_with(&p.dir)) {
        return Ok(Leftover::Dir(p.dir.clone()));
    }
    match fs::remove_dir_all(&p.dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("{} : {e}", p.dir.display()))
        }
        _ => Ok(Leftover::Nothing),
    }
}

fn message_box(text: &str, style: MESSAGEBOX_STYLE) -> bool {
    let text = wide(text);
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(text.as_ptr()),
            w!("Désinstaller Bruitage"),
            style | MB_SETFOREGROUND,
        ) == IDYES
    }
}

fn tell(text: &str, warning: bool) {
    message_box(
        text,
        MB_OK
            | if warning {
                MB_ICONWARNING
            } else {
                MB_ICONINFORMATION
            },
    );
}

fn ask(text: &str, default_no: bool) -> bool {
    let default = if default_no {
        MB_DEFBUTTON2
    } else {
        MESSAGEBOX_STYLE(0)
    };
    message_box(text, MB_YESNO | MB_ICONQUESTION | default)
}

/// Bruitage is open, here or in the notification area.
fn running() -> bool {
    match unsafe {
        OpenMutexW(
            SYNCHRONIZATION_SYNCHRONIZE,
            false,
            w!("Local\\BruitageInstance"),
        )
    } {
        Ok(handle) => {
            let _ = unsafe { CloseHandle(handle) };
            true
        }
        Err(_) => false,
    }
}

/// `Bruitage.exe --uninstall`: asks, then removes everything the installation added. The
/// library and the settings are kept unless the user says otherwise.
pub fn uninstall() {
    let Some(p) = places() else {
        return tell("Dossiers de l’utilisateur introuvables.", true);
    };
    if running() {
        return tell(
            "Bruitage est ouvert. Quitte-le d’abord (clic droit sur son icône, près de l’horloge, « Quitter »), puis relance la désinstallation.",
            true,
        );
    }
    if !ask(
        "Désinstaller Bruitage ?\n\nLe programme, son raccourci du menu Démarrer et son lancement avec Windows seront retirés.",
        false,
    ) {
        return;
    }
    let microphones = filter::status();
    if microphones.ok && !microphones.installed.is_empty() {
        let text = format!(
            "Le filtre micro est installé ({}).\n\nLe retirer aussi ? Windows demandera l’autorisation administrateur. Sans Bruitage, il ne pourra plus être retiré facilement.",
            microphones.installed.join(", ")
        );
        if ask(&text, false) {
            let after = filter::run(FilterAction::Uninstall);
            if !after.installed.is_empty() {
                return tell(
                    &format!(
                        "Le filtre micro n’a pas pu être retiré ({}). La désinstallation est annulée : retire-le dans les Réglages de Bruitage, puis recommence.",
                        after.error
                    ),
                    true,
                );
            }
        }
    }
    let data = std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("bruitage"));
    let remove_data = data.as_ref().is_some_and(|d| {
        d.exists()
            && ask(
                &format!(
                    "Supprimer aussi ta bibliothèque, tes sons gardés et tes réglages ?\n\n{}\n\nCette suppression est définitive. Non : ils sont conservés, et retrouvés si tu réinstalles Bruitage.",
                    d.display()
                ),
                true,
            )
    });
    let _ = crate::autostart::set(false);
    if let Some(lnk) = desktop_shortcut() {
        let _ = fs::remove_file(lnk);
    }
    let me = std::env::current_exe().ok();
    match remove_from(&p, data.as_deref().filter(|_| remove_data), me.as_deref()) {
        Ok(left) => {
            tell("Bruitage est désinstallé.", false);
            // After the message: the script waits a minute at most for this process to exit.
            if let Leftover::Dir(dir) = left {
                let _ = relaunch::remove_after_exit(&dir);
            }
        }
        Err(e) => tell(&format!("Désinstallation incomplète : {e}"), true),
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Registry::{RRF_RT_REG_SZ, RegGetValueW};

    use super::*;

    /// A whole installation in a folder of its own and a registry key of its own, never the
    /// real ones.
    fn scratch(name: &str) -> Places {
        let root =
            std::env::temp_dir().join(format!("bruitage-install-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Places {
            dir: root.join("Programs").join("Bruitage"),
            shortcut: root.join("Start Menu").join("Bruitage.lnk"),
            key: format!(r"Software\Bruitage-test-{name}-{}", std::process::id()),
        }
    }

    fn cleanup(p: &Places) {
        unregister(p);
        let _ = fs::remove_dir_all(p.dir.parent().and_then(Path::parent).unwrap());
    }

    fn read_string(key: &str, name: &str) -> Option<String> {
        let (key, name) = (wide(key), wide(name));
        let mut buf = [0u16; 1024];
        let mut size = size_of_val(&buf) as u32;
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                PCWSTR(key.as_ptr()),
                PCWSTR(name.as_ptr()),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut size),
            )
        }
        .ok()
        .ok()?;
        Some(
            String::from_utf16_lossy(&buf[..size as usize / 2])
                .trim_end_matches('\0')
                .to_string(),
        )
    }

    fn link_target(lnk: &Path) -> String {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            let file: IPersistFile = link.cast().unwrap();
            file.Load(
                PCWSTR(wide_path(lnk).as_ptr()),
                windows::Win32::System::Com::STGM_READ,
            )
            .unwrap();
            let mut buf = [0u16; 520];
            link.GetPath(&mut buf, std::ptr::null_mut(), 0).unwrap();
            String::from_utf16_lossy(&buf)
                .trim_end_matches('\0')
                .to_string()
        }
    }

    #[test]
    fn an_installation_has_its_exe_its_shortcut_and_its_entry() {
        let p = scratch("install");
        let source =
            std::env::temp_dir().join(format!("bruitage-source-{}.exe", std::process::id()));
        fs::write(&source, b"MZ the program").unwrap();
        let exe = install_steps(&p, &source, Some("0.10.30"), &|_| {}).unwrap();
        assert_eq!(exe, p.dir.join("Bruitage.exe"));
        assert_eq!(fs::read(&exe).unwrap(), b"MZ the program");
        assert!(!beside(&exe, ".new").exists());
        // The shortcut starts the installed exe.
        assert!(same(Path::new(&link_target(&p.shortcut)), &exe));
        // The entry of the list of installed applications can uninstall and tells the version.
        let key = |name: &str| read_string(&p.key, name).unwrap();
        assert_eq!(key("DisplayName"), "Bruitage");
        assert_eq!(key("DisplayVersion"), "0.10.30");
        assert_eq!(key("InstallLocation"), p.dir.display().to_string());
        assert_eq!(
            key("UninstallString"),
            format!("\"{}\" {UNINSTALL}", exe.display())
        );
        // Installing again, from a newer exe, replaces the program and changes nothing else.
        fs::write(&source, b"MZ a newer program").unwrap();
        install_steps(&p, &source, Some("0.10.31"), &|_| {}).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"MZ a newer program");
        assert_eq!(key("DisplayVersion"), "0.10.31");
        let _ = fs::remove_file(&source);
        cleanup(&p);
    }

    /// A file a browser downloaded carries the mark "from the Internet" in a stream of its own,
    /// and Windows asks SmartScreen about it at each start. A copy that kept it would bring the
    /// prompt back for the installed exe, right after the user chose to install.
    #[test]
    fn the_steps_are_reported_in_order() {
        let p = scratch("steps");
        let source =
            std::env::temp_dir().join(format!("bruitage-steps-{}.exe", std::process::id()));
        fs::write(&source, b"MZ").unwrap();
        let seen = std::cell::RefCell::new(Vec::new());
        install_steps(&p, &source, None, &|n| seen.borrow_mut().push(n)).unwrap();
        assert_eq!(*seen.borrow(), [1, 2, 3]);
        let _ = fs::remove_file(&source);
        cleanup(&p);
    }

    #[test]
    fn the_installed_exe_does_not_carry_the_downloaded_mark() {
        let p = scratch("mark");
        let source =
            std::env::temp_dir().join(format!("bruitage-source-mark-{}.exe", std::process::id()));
        fs::write(&source, b"MZ the program").unwrap();
        let mark = |path: &Path| fs::read(format!("{}:Zone.Identifier", path.display())).is_ok();
        fs::write(
            format!("{}:Zone.Identifier", source.display()),
            "[ZoneTransfer]
ZoneId=3
",
        )
        .unwrap();
        assert!(mark(&source), "the test file carries the mark");
        let exe = install_steps(&p, &source, None, &|_| {}).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"MZ the program");
        assert!(!mark(&exe), "the installed exe kept the mark");
        let _ = fs::remove_file(&source);
        cleanup(&p);
    }

    #[test]
    fn uninstalling_removes_what_was_added_and_keeps_the_library_unless_asked() {
        let p = scratch("remove");
        let source =
            std::env::temp_dir().join(format!("bruitage-source2-{}.exe", std::process::id()));
        fs::write(&source, b"MZ the program").unwrap();
        install_steps(&p, &source, None, &|_| {}).unwrap();
        let data = p.dir.parent().unwrap().join("data").join("bruitage");
        fs::create_dir_all(&data).unwrap();
        fs::write(data.join("library.json"), b"{}").unwrap();
        // Not asked: the library stays.
        let left = remove_from(&p, None, None).unwrap();
        assert_eq!(left, Leftover::Nothing);
        assert!(!p.dir.exists() && !p.shortcut.exists());
        assert_eq!(read_string(&p.key, "DisplayName"), None);
        assert!(data.join("library.json").exists());
        // Asked: it goes, but only a folder that is called bruitage.
        let elsewhere = p.dir.parent().unwrap().join("data").join("photos");
        fs::create_dir_all(&elsewhere).unwrap();
        remove_from(&p, Some(&elsewhere), None).unwrap();
        assert!(
            elsewhere.exists(),
            "a folder of another name is never removed"
        );
        remove_from(&p, Some(&data), None).unwrap();
        assert!(!data.exists());
        // A second uninstall, of what is already gone, is not an error.
        assert_eq!(remove_from(&p, None, None).unwrap(), Leftover::Nothing);
        let _ = fs::remove_file(&source);
        cleanup(&p);
    }

    #[test]
    fn the_running_exe_leaves_its_folder_to_be_removed_after_it_exits() {
        let p = scratch("running");
        let source =
            std::env::temp_dir().join(format!("bruitage-source3-{}.exe", std::process::id()));
        fs::write(&source, b"MZ the program").unwrap();
        let exe = install_steps(&p, &source, None, &|_| {}).unwrap();
        let left = remove_from(&p, None, Some(&exe)).unwrap();
        assert_eq!(left, Leftover::Dir(p.dir.clone()));
        assert!(exe.exists(), "left for the script that runs after the exit");
        assert!(!p.shortcut.exists());
        // Run from somewhere else (a downloaded copy): the folder goes at once.
        let portable = std::env::temp_dir().join("Bruitage-0.10.30.exe");
        assert_eq!(
            remove_from(&p, None, Some(&portable)).unwrap(),
            Leftover::Nothing
        );
        assert!(!p.dir.exists());
        let _ = fs::remove_file(&source);
        cleanup(&p);
    }

    #[test]
    fn the_installation_is_offered_only_when_there_is_none() {
        // (published, test profile, this is the installed exe, an installation exists)
        assert!(can_offer(true, false, false, false));
        assert!(
            !can_offer(false, false, false, false),
            "a build from the sources"
        );
        assert!(!can_offer(true, true, false, false), "a test profile");
        assert!(
            !can_offer(true, false, true, true),
            "the installed exe itself"
        );
        assert!(
            !can_offer(true, false, false, true),
            "an older download must not replace it"
        );
    }

    /// A runner's temp folder is written `RUNNER~1`, and COM gives a path back in full: the same
    /// file must still be the same file.
    #[test]
    fn a_short_name_and_a_long_name_are_the_same_file() {
        use windows::Win32::Storage::FileSystem::GetShortPathNameW;
        let dir = std::env::temp_dir().join(format!("bruitage-short-names-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let long = dir.join("a_file_with_a_long_name.exe");
        fs::write(&long, b"MZ").unwrap();
        let mut buf = [0u16; 520];
        let n = unsafe { GetShortPathNameW(PCWSTR(wide_path(&long).as_ptr()), Some(&mut buf)) };
        let short = PathBuf::from(String::from_utf16_lossy(&buf[..n as usize]));
        assert!(
            same(&long, &short),
            "{} / {}",
            long.display(),
            short.display()
        );
        // Another file, however alike, is another file.
        let other = dir.join("a_file_with_a_long_name2.exe");
        fs::write(&other, b"MZ").unwrap();
        assert!(!same(&long, &other));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_the_installed_exe_counts_as_installed() {
        let at = |s: &str| PathBuf::from(s);
        assert!(same(
            &at(r"C:\Users\Me\AppData\Local\Programs\Bruitage\Bruitage.exe"),
            &at(r"c:\users\me\appdata\local\programs\bruitage\bruitage.exe")
        ));
        assert!(!same(
            &at(r"C:\Users\Me\Downloads\Bruitage-0.10.30.exe"),
            &at(r"C:\Users\Me\AppData\Local\Programs\Bruitage\Bruitage.exe")
        ));
    }
}
