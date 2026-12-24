// The library in a folder that can be carried to another computer, laid out like the data folder:
// library.json, the audio files in "sons", the pictures in "images". What such a folder holds may
// come from anyone: it is read like the rest of what comes from outside.
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;

use crate::images;
use crate::link;
use crate::model::{Library, newer_writer, normalize_library};
use crate::state::VERSION;
use crate::store;
use crate::winutil::today;

const SOUNDS: &str = "sons";

/// Writes `lib` and its files in a new folder of `parent`; `data` is where the pictures are.
/// Returns that folder, how many sounds it holds, and how many were left out, their file being
/// nowhere. A folder that could not be finished is deleted.
pub fn export(lib: Library, data: &Path, parent: &Path) -> Result<(PathBuf, usize, usize), String> {
    let dir = new_dir(parent, &format!("Bruitage {}", today()))?;
    match fill(&dir, lib, data) {
        Ok((kept, left)) => Ok((dir, kept, left)),
        Err(e) => {
            let _ = fs::remove_dir_all(&dir);
            Err(e)
        }
    }
}

/// A folder that was not there, "name (2)" when the name is taken.
fn new_dir(parent: &Path, name: &str) -> Result<PathBuf, String> {
    for n in 1..1000 {
        let dir = parent.join(if n == 1 {
            name.to_string()
        } else {
            format!("{name} ({n})")
        });
        match fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("trop de dossiers du même nom".into())
}

fn fill(dir: &Path, mut lib: Library, data: &Path) -> Result<(usize, usize), String> {
    // A key to the server, for whoever is given the folder; and another computer cannot read it.
    lib.settings.library_url.clear();
    lib.settings.library_code.clear();
    let sounds_dir = dir.join(SOUNDS);
    fs::create_dir(&sounds_dir).map_err(|e| e.to_string())?;
    let all = std::mem::take(&mut lib.sounds);
    let total = all.len();
    // Several sounds can play the same file: it goes once.
    let mut copied: HashMap<String, Option<PathBuf>> = HashMap::new();
    for mut s in all {
        let key = s.path.to_lowercase();
        if !copied.contains_key(&key) {
            copied.insert(key.clone(), copy_audio(Path::new(&s.path), &sounds_dir)?);
        }
        let Some(name) = copied[&key].as_deref().and_then(Path::file_name) else {
            continue;
        };
        let sound = Arc::make_mut(&mut s);
        sound.path = format!("{SOUNDS}/{}", name.to_string_lossy());
        sound.image = sound.image && copy_image(&sound.id, data, dir);
        lib.sounds.push(s);
    }
    // Last: without it, the folder is not a library.
    store::write_library(&lib, &dir.join("library.json")).map_err(|e| e.to_string())?;
    Ok((lib.sounds.len(), total - lib.sounds.len()))
}

/// Copies an audio file into `dir` under a free name. None when there is no such file, or not one
/// the app would open.
fn copy_audio(from: &Path, dir: &Path) -> Result<Option<PathBuf>, String> {
    if !store::is_audio_path(from) || !from.is_file() {
        return Ok(None);
    }
    let Ok(mut source) = fs::File::open(from) else {
        return Ok(None);
    };
    let text = |part: Option<&std::ffi::OsStr>| {
        part.map_or_else(String::new, |p| p.to_string_lossy().into_owned())
    };
    let stem = link::file_stem(&text(from.file_stem()));
    let (mut file, path) = link::new_file(dir, &stem, &text(from.extension()))?;
    if let Err(e) = io::copy(&mut source, &mut file) {
        drop(file);
        let _ = fs::remove_file(&path);
        return Err(format!("{} : {e}", from.display()));
    }
    Ok(Some(path))
}

/// Copies the picture of a sound from one data folder to another, drawn again on the way.
fn copy_image(id: &str, from: &Path, to: &Path) -> bool {
    let (Some(from), Some(to)) = (images::path_in(from, id), images::path_in(to, id)) else {
        return false;
    };
    fs::metadata(&from).is_ok_and(|m| m.len() <= images::MAX_BYTES as u64)
        && fs::read(&from).is_ok_and(|bytes| images::write(&to, &bytes).is_ok())
}

/// The library of a folder made by `export`. Its sounds still point into that folder.
pub fn read(dir: &Path) -> Result<Library, String> {
    let text = store::read_text(&dir.join("library.json"))
        .map_err(|_| "ce dossier n’a pas été exporté par Bruitage (library.json manque)")?;
    let raw: Value = serde_json::from_str(&text).map_err(|_| "library.json est abîmé")?;
    if let Some(saved) = newer_writer(&raw, VERSION) {
        return Err(format!(
            "ce dossier vient de Bruitage {saved}, plus récent : mets Bruitage à jour"
        ));
    }
    Ok(normalize_library(&raw))
}

/// Copies into the data folder `data` the files of the sounds that `lib`, read from `dir`, has and
/// that are not among the `known` ids; they point there from now on. Sounds without a file are
/// taken out: returns how many. On failure, nothing copied is left.
pub fn bring(
    lib: &mut Library,
    dir: &Path,
    known: &HashSet<String>,
    data: &Path,
) -> Result<usize, String> {
    let sounds_dir = data.join(SOUNDS);
    fs::create_dir_all(&sounds_dir).map_err(|e| e.to_string())?;
    let all = std::mem::take(&mut lib.sounds);
    let total = all.len();
    let mut copied: HashMap<String, Option<PathBuf>> = HashMap::new();
    for mut s in all {
        if known.contains(&s.id) {
            lib.sounds.push(s);
            continue;
        }
        // Only the name counts: a path leading elsewhere is not followed.
        let Some(name) = Path::new(&s.path).file_name() else {
            continue;
        };
        let key = name.to_string_lossy().to_lowercase();
        if !copied.contains_key(&key) {
            match copy_audio(&dir.join(SOUNDS).join(name), &sounds_dir) {
                Ok(path) => copied.insert(key.clone(), path),
                Err(e) => {
                    for path in copied.into_values().flatten() {
                        let _ = fs::remove_file(path);
                    }
                    return Err(e);
                }
            };
        }
        let Some(path) = &copied[&key] else { continue };
        let path = path.to_string_lossy().into_owned();
        let sound = Arc::make_mut(&mut s);
        sound.path = path;
        sound.image = sound.image && copy_image(&sound.id, dir, data);
        lib.sounds.push(s);
    }
    Ok(total - lib.sounds.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Sound;

    fn sound(id: &str, path: &Path) -> Arc<Sound> {
        let mut s = Sound::new(&path.to_string_lossy());
        s.id = id.into();
        s.into()
    }

    #[test]
    fn a_library_travels_with_its_files() {
        let root = std::env::temp_dir().join(format!("spi-transfer-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (old, new, away) = (root.join("old"), root.join("new"), root.join("away"));
        for d in ["old/images", "new", "away", "m1", "m2"] {
            fs::create_dir_all(root.join(d)).unwrap();
        }
        let (one, two) = (root.join("m1/a.mp3"), root.join("m2/a.mp3"));
        fs::write(&one, "one").unwrap();
        fs::write(&two, "two").unwrap();
        let mut png = io::Cursor::new(Vec::new());
        image::RgbaImage::new(4, 4)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        fs::write(old.join("images/s1.png"), png.into_inner()).unwrap();

        let mut lib = Library {
            sounds: vec![
                sound("s1", &one),
                sound("s2", &two),
                sound("s3", &one),
                sound("gone", &root.join("gone.mp3")),
            ],
            ..Library::default()
        };
        lib.sound_mut("s1").unwrap().image = true;
        lib.settings.library_url = "https://exemple.fr".into();
        lib.settings.library_code = "ab12".into();
        let (dir, kept, left) = export(lib, &old, &away).unwrap();
        assert_eq!((kept, left), (3, 1));
        let text = fs::read_to_string(dir.join("library.json")).unwrap();
        assert!(!text.contains("ab12") && !text.contains("exemple.fr"));
        assert!(!text.contains("m1"), "no path of this computer");
        assert_eq!(fs::read_dir(dir.join(SOUNDS)).unwrap().count(), 2);

        let mut back = read(&dir).unwrap();
        let known = HashSet::from(["s2".to_string()]);
        assert_eq!(bring(&mut back, &dir, &known, &new), Ok(0));
        let file = |id: &str| fs::read_to_string(&back.sound(id).unwrap().path).unwrap();
        assert_eq!((file("s1"), file("s3")), ("one".into(), "one".into()));
        assert_eq!(fs::read_dir(new.join(SOUNDS)).unwrap().count(), 1);
        assert!(back.sound("s1").unwrap().image && new.join("images/s1.png").exists());

        // A path that leads out of the folder brings nothing.
        fs::write(root.join("secret.mp3"), "x").unwrap();
        for path in ["../../secret.mp3", r"\\serveur\part\b.mp3", "..", ""] {
            let mut crafted = Library {
                sounds: vec![sound("x", Path::new(path))],
                ..Library::default()
            };
            assert_eq!(bring(&mut crafted, &dir, &known, &new), Ok(1), "{path}");
        }
        // A second export the same day goes beside the first; one that is not finished is no
        // library.
        let (other, ..) = export(Library::default(), &old, &away).unwrap();
        assert_ne!(other, dir);
        fs::remove_file(other.join("library.json")).unwrap();
        assert!(read(&other).is_err());
        fs::remove_dir_all(&root).unwrap();
    }
}
