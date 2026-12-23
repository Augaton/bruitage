// Files: the library, Soundpad's list, and the audio files dropped or picked.
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::OnceLock;

use serde_json::Value;

use crate::model::{Library, normalize_library};
use crate::winutil::write_synced;

pub const AUDIO_EXT: [&str; 10] = [
    "mp3", "wav", "ogg", "oga", "opus", "m4a", "aac", "flac", "webm", "aiff",
];
const MAX_SCAN_FILES: usize = 5000;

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

/// What the Electron version left in the data folder: Chromium's caches and its profile. None of
/// it is read by this app; the library, the sounds and the settings are elsewhere. "Local State"
/// is last: it is the mark of an old profile, so a clean-up cut short starts again.
const ELECTRON_LEFTOVERS: [&str; 33] = [
    "Cache",
    "Code Cache",
    "GPUCache",
    "DawnGraphiteCache",
    "DawnWebGPUCache",
    "GPUPersistentCache",
    "GrShaderCache",
    "ShaderCache",
    "Shared Dictionary",
    "SharedStorage",
    "Network",
    "blob_storage",
    "Local Storage",
    "Session Storage",
    "Service Worker",
    "IndexedDB",
    "WebStorage",
    "Dictionaries",
    "Crashpad",
    "DIPS",
    "DIPS-wal",
    "DIPS-shm",
    "Cookies",
    "Cookies-journal",
    "Network Persistent State",
    "TransportSecurity",
    "Trust Tokens",
    "Trust Tokens-journal",
    "declarative_performance_observer.db",
    "declarative_performance_observer.db-journal",
    "Preferences",
    "Variations",
    "Local State",
];

/// Removes those, by those names only, from a folder that has Chromium's "Local State" file:
/// any other folder is left as it is. A link is not followed, nor removed.
pub fn remove_electron_leftovers(dir: &Path) {
    if !dir.join("Local State").is_file() {
        return;
    }
    for name in ELECTRON_LEFTOVERS {
        let path = dir.join(name);
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let _ = if meta.is_dir() {
            fs::remove_dir_all(&path)
        } else {
            fs::remove_file(&path)
        };
    }
}

fn library_file() -> PathBuf {
    data_dir().join("library.json")
}

pub fn soundpad_file() -> PathBuf {
    app_data().join("Leppsoft").join("soundlist.spl")
}

pub struct Loaded {
    pub lib: Library,
    pub warning: Option<String>,
    pub writable: bool, // false: library.json is still there, unread; saving would erase it
}

/// The library. A file that is not JSON is kept aside; one that cannot be read at all (locked,
/// no access) stays where it is and nothing is saved over it. A good one is copied to
/// library.json.bak: the library as it was at launch, should something be removed by mistake.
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
        Ok(v) => {
            let _ = fs::write(file.with_extension("json.bak"), &text);
            let mut lib = normalize_library(&v);
            // Sounds saved from a link lived in the former folder, now moved.
            let (from, to) = (former_dir(), data_dir());
            if from != to {
                let (from, to) = (from.to_string_lossy(), to.to_string_lossy());
                let mut moved = false;
                for s in &mut lib.sounds {
                    if let Some(p) = move_prefix(&s.path, &from, &to) {
                        s.path = p;
                        moved = true;
                    }
                }
                if moved {
                    let _ = save_library(&lib);
                }
            }
            Loaded {
                lib,
                warning: None,
                writable: true,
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
    let file = library_file();
    fs::create_dir_all(data_dir())?;
    let text = serde_json::to_string_pretty(lib).map_err(io::Error::other)?;
    let tmp = file.with_extension("json.tmp");
    write_synced(&tmp, text.as_bytes())?;
    fs::rename(&tmp, &file)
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

    #[test]
    fn the_electron_leftovers_go_and_nothing_else() {
        let dir = std::env::temp_dir().join(format!("spi-electron-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let make = |files: &[&str]| {
            for f in files {
                let path = dir.join(f);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, "x").unwrap();
            }
        };
        let ours = [
            "library.json",
            "library.json.bak",
            "sons/a.mp3",
            "sons/clips/b.wav",
            "cache-en-ligne/c.png",
        ];
        // Not an old profile (no "Local State"): left whole, even a folder named like a cache.
        make(&ours);
        make(&["Cache/f", "Preferences"]);
        remove_electron_leftovers(&dir);
        assert!(dir.join("Cache/f").is_file() && dir.join("Preferences").is_file());
        // An old profile: its caches and files go, with the mark.
        make(&[
            "Local State",
            "Code Cache/js/g",
            "Local Storage/leveldb/h",
            "Network/Cookies",
            "DIPS",
        ]);
        remove_electron_leftovers(&dir);
        for gone in [
            "Cache",
            "Code Cache",
            "Local Storage",
            "Network",
            "DIPS",
            "Preferences",
            "Local State",
        ] {
            assert!(!dir.join(gone).exists(), "{gone}");
        }
        for kept in ours {
            assert!(dir.join(kept).is_file(), "{kept}");
        }
        let _ = fs::remove_dir_all(&dir);
    }
}
