// Files: the library, Soundpad's list, and the audio files dropped or picked.
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::{Arc, OnceLock};

use serde_json::Value;

use crate::model::{Library, Saved, newer_writer, normalize_library};
use crate::state::VERSION;
use crate::winutil::{protect, today, unprotect, write_synced};

pub const AUDIO_EXT: [&str; 10] = [
    "mp3", "wav", "ogg", "oga", "opus", "m4a", "aac", "flac", "webm", "aiff",
];
const MAX_SCAN_FILES: usize = 5000;
/// The days whose copy of the library is kept: the last ones Bruitage was used.
const DAILY_COPIES: usize = 7;

fn app_data() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
}

/// %APPDATA%\bruitage. The folder of the app's former name, Soundpad Improved (also used by
/// its Electron version), is moved there once; while something holds it, it is used where it
/// is. SPI_USER_DATA isolates a test profile.
pub fn data_dir() -> PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        if let Some(dir) = std::env::var_os("SPI_USER_DATA") {
            return PathBuf::from(dir);
        }
        let (dir, former) = (app_data().join("bruitage"), former_dir());
        if !dir.exists() && former.exists() && fs::rename(&former, &dir).is_err() {
            return former;
        }
        dir
    })
    .clone()
}

fn former_dir() -> PathBuf {
    app_data().join("soundpad-improved")
}

/// `path` under the folder `from` -> the same file under `to`. The folder is compared without
/// regard to ASCII case, as Windows does.
fn move_prefix(path: &str, from: &str, to: &str) -> Option<String> {
    let rest = path.get(from.len()..)?;
    (path[..from.len()].eq_ignore_ascii_case(from) && rest.starts_with(['\\', '/']))
        .then(|| format!("{to}{rest}"))
}

/// Where sounds added from a link are saved.
pub fn sounds_dir() -> PathBuf {
    data_dir().join("sons")
}

/// Where "Garder 15 s" saves. Bruitage made these files: removing the sound deletes them.
pub fn clips_dir() -> PathBuf {
    sounds_dir().join("clips")
}

/// A file right in `dir`: not elsewhere, and not reached through "..".
pub fn is_in(path: &str, dir: &Path) -> bool {
    Path::new(path).parent() == Some(dir)
}

fn library_file() -> PathBuf {
    data_dir().join("library.json")
}

/// Where the copies of the library are, one per day.
pub fn backups_dir() -> PathBuf {
    data_dir().join("sauvegardes")
}

pub fn soundpad_file() -> PathBuf {
    app_data().join("Leppsoft").join("soundlist.spl")
}

/// Before an invitation code encrypted by Windows, in hex. A code as the server gives it has only
/// letters and digits: the two are never confused.
const SEALED: &str = "dpapi:";

/// The invitation code as library.json holds it: of no use to who is sent the file. Left as it is
/// if Windows cannot encrypt it, rather than lost: the server gives it once.
fn seal(code: &str) -> String {
    if code.is_empty() || code.starts_with(SEALED) {
        return code.into();
    }
    protect(code.as_bytes()).map_or_else(
        || code.into(),
        |bytes| {
            let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            format!("{SEALED}{hex}")
        },
    )
}

/// The code behind `seal`; one from before it (up to 0.13.5) is given back as it is. None when
/// another user or computer sealed it.
fn unseal(text: &str) -> Option<String> {
    let Some(hex) = text.strip_prefix(SEALED) else {
        return Some(text.into());
    };
    let (pairs, rest) = hex.as_bytes().as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    let digit = |b: u8| char::from(b).to_digit(16).map(|d| d as u8);
    let bytes: Option<Vec<u8>> = pairs
        .iter()
        .map(|&[a, b]| Some(digit(a)? << 4 | digit(b)?))
        .collect();
    String::from_utf8(unprotect(&bytes?)?).ok()
}

/// Seals the code of a library file written before codes were sealed. True if there was one.
fn seal_file(library: &mut Value) -> bool {
    let Some(Value::String(code)) = library.pointer_mut("/settings/libraryCode") else {
        return false;
    };
    let sealed = seal(code);
    let changed = sealed != *code;
    *code = sealed;
    changed
}

/// Keeps today's copy of the library, for a Bruitage that runs for days: the start only makes the
/// one of its own day.
pub fn back_up_today() {
    let _ = keep_daily(&library_file(), &backups_dir(), &today());
}

/// Copies `file` into `dir` as the library of `day`, unless that day has its copy already: the
/// first one is from before what was done that day. Only the last days are kept.
fn keep_daily(file: &Path, dir: &Path, day: &str) -> io::Result<()> {
    let copy = dir.join(format!("library-{day}.json"));
    if copy.exists() {
        return Ok(());
    }
    fs::create_dir_all(dir)?;
    // Renamed into place: half a copy would stand for that day.
    let tmp = copy.with_extension("json.tmp");
    write_synced(&tmp, &fs::read(file)?)?;
    fs::rename(&tmp, &copy)?;
    let mut days: Vec<PathBuf> = fs::read_dir(dir)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| is_daily(p))
        .collect();
    days.sort();
    for old in days.iter().rev().skip(DAILY_COPIES) {
        fs::remove_file(old)?;
    }
    Ok(())
}

/// A copy `keep_daily` made, and not a file the user put there or renamed to keep it.
fn is_daily(file: &Path) -> bool {
    let day = file
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_prefix("library-")?.strip_suffix(".json"));
    day.is_some_and(|d| {
        d.len() == 10
            && d.bytes().enumerate().all(|(i, b)| match i {
                4 | 7 => b == b'-',
                _ => b.is_ascii_digit(),
            })
    })
}

pub struct Loaded {
    pub lib: Library,
    pub warning: Option<String>,
    pub writable: bool, // false: library.json is still there, unread or not all known; saving would erase it
}

/// The library. A file that is not JSON is kept aside; one that cannot be read at all (locked,
/// no access) stays where it is and nothing is saved over it, nor over one that a later release
/// wrote: it holds what this one does not know. A good one is copied to library.json.bak: the
/// library as it was at launch, should something be removed by mistake. The first one of the day is
/// also kept in `backups_dir`, for a mistake seen some launches later.
pub fn load_library() -> Loaded {
    let file = library_file();
    let text = match fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Loaded {
                lib: Library::default(),
                warning: None,
                writable: true,
            };
        }
        Err(e) => {
            let warning = format!(
                "Bibliothèque illisible ({e}) : rien ne sera enregistré, pour ne pas l’écraser. Ferme et relance l’appli."
            );
            return Loaded {
                lib: Library::default(),
                warning: Some(warning),
                writable: false,
            };
        }
    };
    match serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) {
        Ok(mut v) => {
            // The copy must not keep in clear the code that the library is about to seal.
            let sealed = seal_file(&mut v);
            let copy = match serde_json::to_string_pretty(&v) {
                Ok(clean) if sealed => clean,
                _ => text,
            };
            let bak = file.with_extension("json.bak");
            if fs::write(&bak, copy).is_ok() {
                let _ = keep_daily(&bak, &backups_dir(), &today());
            }
            let mut lib = normalize_library(&v);
            let newer = newer_writer(&v, VERSION);
            let code = unseal(&lib.settings.library_code);
            let lost = code.is_none();
            lib.settings.library_code = code.unwrap_or_default();
            let mut changed = sealed;
            // Sounds saved from a link lived in the former folder, now moved.
            let (from, to) = (former_dir(), data_dir());
            if from != to {
                let (from, to) = (from.to_string_lossy(), to.to_string_lossy());
                for s in &mut lib.sounds {
                    if let Some(p) = move_prefix(&s.path, &from, &to) {
                        Arc::make_mut(s).path = p;
                        changed = true;
                    }
                }
            }
            if changed && newer.is_none() {
                let _ = save_library(&lib);
            }
            Loaded {
                lib,
                warning: newer.as_ref().map(|saved| {
                    format!(
                        "Cette bibliothèque a été enregistrée par Bruitage {saved}, plus récent que cette version ({}) : elle s’ouvre sans rien enregistrer, pour ne pas perdre ce que cette version ne connaît pas. Mets Bruitage à jour.",
                        VERSION.unwrap_or_default()
                    )
                }).or(lost.then(|| "Ton invitation à la bibliothèque en ligne ne vaut que sur le PC et le compte Windows où tu l’as collée : colle-la de nouveau dans « En ligne ».".into())),
                writable: newer.is_none(),
            }
        }
        Err(_) => {
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis());
            let aside = file.with_file_name(format!("library.illisible-{stamp}.json"));
            match fs::rename(&file, &aside) {
                Ok(()) => Loaded {
                    lib: Library::default(),
                    warning: Some(format!(
                        "Bibliothèque illisible, mise de côté dans {}",
                        aside.display()
                    )),
                    writable: true,
                },
                Err(e) => Loaded {
                    lib: Library::default(),
                    warning: Some(format!(
                        "Bibliothèque illisible ({e}) : rien ne sera enregistré."
                    )),
                    writable: false,
                },
            }
        }
    }
}

/// Written to a temp file first, and put on the disk before it replaces the library, so a crash
/// or a power cut never leaves half a library.
pub fn save_library(lib: &Library) -> io::Result<()> {
    fs::create_dir_all(data_dir())?;
    let mut lib = lib.clone();
    lib.settings.library_code = seal(&lib.settings.library_code);
    write_library(&lib, &library_file())
}

/// `lib` as it is, in `file`.
pub fn write_library(lib: &Library, file: &Path) -> io::Result<()> {
    let saved = Saved {
        library: lib,
        saved_by: VERSION,
    };
    let text = serde_json::to_string_pretty(&saved).map_err(io::Error::other)?;
    let tmp = file.with_extension("json.tmp");
    write_synced(&tmp, text.as_bytes())?;
    fs::rename(&tmp, file)
}

pub fn read_text(path: &Path) -> io::Result<String> {
    let text = fs::read_to_string(path)?;
    Ok(text
        .strip_prefix('\u{feff}')
        .map(str::to_string)
        .unwrap_or(text))
}

/// An audio file the app may open: on a drive (C:\...) or a network share (\\server\share\...),
/// with an audio extension. Device paths (\\.\pipe\x.mp3, \\?\...) are refused: opening one
/// from a crafted library could hang a thread or reach a device.
pub fn is_audio_path(p: &Path) -> bool {
    let local_or_share = matches!(p.components().next(), Some(Component::Prefix(px)) if matches!(px.kind(), Prefix::Disk(_) | Prefix::UNC(..)));
    local_or_share
        && p.is_absolute()
        && p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| AUDIO_EXT.contains(&e.to_lowercase().as_str()))
}

/// The ids, among (id, path) pairs, of the sounds whose file is not there: a path the app would
/// refuse to read counts as missing, without being touched.
pub fn missing_among(sounds: Vec<(String, String)>) -> HashSet<String> {
    sounds
        .into_iter()
        .filter(|(_, p)| !is_audio_path(Path::new(p)) || !Path::new(p).is_file())
        .map(|(id, _)| id)
        .collect()
}

/// Dropped or picked paths -> audio files, folders walked six levels deep.
pub fn expand_paths(paths: &[PathBuf]) -> Vec<String> {
    fn walk(p: &Path, depth: u32, out: &mut Vec<String>) {
        if out.len() >= MAX_SCAN_FILES {
            return;
        }
        let Ok(meta) = fs::metadata(p) else { return };
        if meta.is_file() && is_audio_path(p) {
            out.push(p.to_string_lossy().into_owned());
        } else if meta.is_dir() && depth < 6 {
            let mut entries: Vec<PathBuf> = fs::read_dir(p)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .collect();
            entries.sort();
            for e in entries {
                walk(&e, depth + 1, out);
            }
        }
    }
    let mut out = Vec::new();
    for p in paths.iter().filter(|p| p.is_absolute()) {
        walk(p, 0, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn move_prefix_follows_the_renamed_folder() {
        let (from, to) = (r"C:\Users\a\soundpad-improved", r"C:\Users\a\bruitage");
        assert_eq!(
            move_prefix(r"C:\USERS\a\Soundpad-Improved\sons\x.mp3", from, to).as_deref(),
            Some(r"C:\Users\a\bruitage\sons\x.mp3")
        );
        assert_eq!(
            move_prefix(r"C:\Users\a\soundpad-improved2\x.mp3", from, to),
            None
        );
        assert_eq!(move_prefix(r"D:\x.mp3", from, to), None);
        assert_eq!(move_prefix("C:", from, to), None);
    }

    #[test]
    fn the_invitation_code_is_sealed_in_the_file_and_read_back() {
        let sealed = seal("ab12");
        assert!(sealed.starts_with(SEALED) && !sealed.contains("ab12"));
        assert_eq!(unseal(&sealed).as_deref(), Some("ab12"));
        assert_eq!(seal(&sealed), sealed, "not sealed twice");
        assert_eq!((seal(""), unseal("")), (String::new(), Some(String::new())));
        assert_eq!(unseal("ab12").as_deref(), Some("ab12"), "an older file");
        // Another computer's, or damaged.
        for bad in ["dpapi:", "dpapi:0", "dpapi:zz", "dpapi:00ff", "dpapi:é"] {
            assert_eq!(unseal(bad), None, "{bad}");
        }

        let mut file = serde_json::json!({"settings": {"libraryCode": "ab12", "x": 1}, "y": 2});
        assert!(seal_file(&mut file));
        assert!(!file.to_string().contains("ab12"));
        assert_eq!((&file["settings"]["x"], &file["y"]), (&1.into(), &2.into()));
        assert!(!seal_file(&mut file));
        assert!(!seal_file(
            &mut serde_json::json!({"settings": {"libraryCode": ""}})
        ));
        assert!(!seal_file(&mut serde_json::json!([])));
    }

    #[test]
    fn one_copy_a_day_and_only_the_last_days() {
        let root = std::env::temp_dir().join(format!("spi-daily-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let (file, dir) = (root.join("library.json"), root.join("sauvegardes"));
        assert!(keep_daily(&file, &dir, "2026-12-01").is_err(), "no library");
        for day in 1..=9 {
            fs::write(&file, format!("matin {day}")).unwrap();
            keep_daily(&file, &dir, &format!("2026-12-0{day}")).unwrap();
            fs::write(&file, format!("soir {day}")).unwrap();
            keep_daily(&file, &dir, &format!("2026-12-0{day}")).unwrap();
            if day == 1 {
                fs::write(dir.join("library-a-garder.json"), "x").unwrap();
            }
        }
        let mut names: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        let mut expected: Vec<String> = (3..=9)
            .map(|d| format!("library-2026-12-0{d}.json"))
            .collect();
        expected.push("library-a-garder.json".into());
        assert_eq!(names, expected);
        let third = fs::read_to_string(dir.join("library-2026-12-03.json")).unwrap();
        assert_eq!(third, "matin 3", "as the day began");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn expand_walks_folders_and_keeps_audio_only() {
        let dir = std::env::temp_dir().join(format!("spi-expand-{}", std::process::id()));
        fs::create_dir_all(dir.join("sub")).unwrap();
        for f in ["a.MP3", "notes.txt", "sub/b.ogg"] {
            fs::write(dir.join(f), b"x").unwrap();
        }
        let found = expand_paths(std::slice::from_ref(&dir));
        assert_eq!(found.len(), 2);
        assert!(found[0].ends_with("a.MP3") && found[1].ends_with("b.ogg"));
        assert!(expand_paths(&[PathBuf::from("relative.mp3")]).is_empty());
        assert!(
            is_audio_path(Path::new(r"C:\a\b.Mp3"))
                && is_audio_path(Path::new(r"\\nas\sons\b.wav"))
        );
        for refused in [
            r"\\.\pipe\x.mp3",
            r"\\?\C:\a.mp3",
            r"C:\a\b.exe",
            r"\a.mp3",
            r"C:a.mp3",
        ] {
            assert!(!is_audio_path(Path::new(refused)), "{refused}");
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_sound_is_missing_until_its_file_is_there_and_is_audio() {
        let dir = std::env::temp_dir().join(format!("spi-missing-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let (there, text, gone) = (dir.join("a.wav"), dir.join("b.txt"), dir.join("c.wav"));
        fs::write(&there, "x").unwrap();
        fs::write(&text, "x").unwrap();
        let pairs = |paths: &[&Path]| -> Vec<(String, String)> {
            let numbered = paths.iter().enumerate();
            numbered
                .map(|(i, p)| (i.to_string(), p.display().to_string()))
                .collect()
        };
        let missing = missing_among(pairs(&[&there, &text, &gone]));
        assert_eq!(
            missing,
            HashSet::from(["1".to_string(), "2".to_string()]),
            "a file that is not there, and one that is not audio"
        );
        // A drive mounted late, a folder put back: the file is there, and the sound is not
        // missing any more.
        fs::write(&gone, "x").unwrap();
        assert!(missing_among(pairs(&[&gone])).is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }
}
