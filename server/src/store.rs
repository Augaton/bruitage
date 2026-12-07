// What the server keeps: db.json (friends and sounds) and files/<id>.<ext>. Ids are made here
// and looked up in the index, so a request never names a path.
use std::fs;
use std::io;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, PartialEq)]
pub enum Error {
    Unauthorized,
    Forbidden,
    NotFound,
    Duplicate,
    TooBig,
    Full,
    Format,
    Disk(String),
}

impl Error {
    pub fn disk(e: io::Error) -> Error {
        Error::Disk(e.to_string())
    }

    pub fn message(&self) -> &'static str {
        match self {
            Error::Unauthorized => "code d'invitation refusé",
            Error::Forbidden => "ce son n'est pas à toi",
            Error::NotFound => "introuvable",
            Error::Duplicate => "déjà présent",
            Error::TooBig => "fichier trop gros",
            Error::Full => "le serveur est plein",
            Error::Format => "format non reconnu",
            Error::Disk(_) => "erreur du serveur",
        }
    }
}

// A list of more would be larger than what the app accepts to read.
const MAX_SOUNDS: usize = 5000;

#[derive(Clone, Serialize, Deserialize)]
struct Friend {
    name: String,
    code_sha256: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct Entry {
    id: String,
    title: String,
    author: String,
    ext: String,
    size: u64,
    sha256: String,
    image: bool,
    #[serde(default)]
    image_size: u64,
    created: u64,
}

#[derive(Default, Serialize, Deserialize)]
struct Db {
    friends: Vec<Friend>,
    sounds: Vec<Entry>,
}

#[derive(Serialize)]
pub struct Listed {
    pub id: String,
    pub title: String,
    pub author: String,
    pub size: u64,
    pub image: bool,
    pub mine: bool,
}

pub struct Store {
    dir: PathBuf,
    db: Db,
    max_upload: usize,
    max_storage: u64,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn sha256(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn random() -> Result<String, Error> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| Error::Disk(e.to_string()))?;
    Ok(hex(&bytes))
}

/// The audio format, from the first bytes: the name the sender gave is not trusted.
fn audio_ext(b: &[u8]) -> Option<&'static str> {
    let at = |i: usize, magic: &[u8]| b.get(i..i + magic.len()) == Some(magic);
    Some(if at(0, b"ID3") {
        "mp3"
    } else if at(0, b"RIFF") && at(8, b"WAVE") {
        "wav"
    } else if at(0, b"OggS") {
        "ogg"
    } else if at(0, b"fLaC") {
        "flac"
    } else if at(4, b"ftyp") {
        "m4a"
    } else if at(0, &[0x1A, 0x45, 0xDF, 0xA3]) {
        "webm"
    } else if at(0, b"FORM") && at(8, b"AIF") {
        "aiff"
    } else if b.len() > 2 && b[0] == 0xFF && b[1] & 0xF6 == 0xF0 {
        "aac"
    } else if b.len() > 2 && b[0] == 0xFF && b[1] & 0xE0 == 0xE0 {
        "mp3"
    } else {
        return None;
    })
}

pub fn content_type(ext: &str) -> &'static str {
    match ext {
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "flac" => "audio/flac",
        "m4a" => "audio/mp4",
        "webm" => "audio/webm",
        "aiff" => "audio/aiff",
        "aac" => "audio/aac",
        _ => "application/octet-stream",
    }
}

/// One line, 100 characters at most.
fn clean(text: &str) -> String {
    let text: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    words.chars().take(100).collect()
}

impl Store {
    /// An index that cannot be read stops the server rather than being written over.
    pub fn open(dir: PathBuf, max_upload: usize, max_storage: u64) -> io::Result<Store> {
        fs::create_dir_all(dir.join("files"))?;
        let db = match fs::read(dir.join("db.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Db::default(),
            Err(e) => return Err(e),
        };
        Ok(Store {
            dir,
            db,
            max_upload,
            max_storage,
        })
    }

    /// Temp file then rename: a crash never leaves half an index.
    fn save(&self) -> Result<(), Error> {
        let tmp = self.dir.join("db.json.tmp");
        let text = serde_json::to_vec_pretty(&self.db).map_err(|e| Error::Disk(e.to_string()))?;
        fs::write(&tmp, text).map_err(Error::disk)?;
        fs::rename(tmp, self.dir.join("db.json")).map_err(Error::disk)
    }

    fn file(&self, id: &str, ext: &str) -> PathBuf {
        self.dir.join("files").join(format!("{id}.{ext}"))
    }

    pub fn user(&self, code: &str) -> Option<String> {
        let hash = sha256(code.as_bytes());
        self.db
            .friends
            .iter()
            .find(|f| f.code_sha256 == hash)
            .map(|f| f.name.clone())
    }

    pub fn users(&self) -> impl Iterator<Item = &str> {
        self.db.friends.iter().map(|f| f.name.as_str())
    }

    /// A new code for `name`; only its hash is kept.
    pub fn invite(&mut self, name: &str) -> Result<String, Error> {
        let name = clean(name);
        if name.is_empty() || self.users().any(|u| u.eq_ignore_ascii_case(&name)) {
            return Err(Error::Duplicate);
        }
        let code = random()?;
        self.db.friends.push(Friend {
            name,
            code_sha256: sha256(code.as_bytes()),
        });
        self.save()?;
        Ok(code)
    }

    pub fn revoke(&mut self, name: &str) -> Result<(), Error> {
        let before = self.db.friends.len();
        self.db
            .friends
            .retain(|f| !f.name.eq_ignore_ascii_case(name));
        if self.db.friends.len() == before {
            return Err(Error::NotFound);
        }
        self.save()
    }

    /// Newest first.
    pub fn list(&self, me: &str, query: &str) -> Vec<Listed> {
        let q = query.trim().to_lowercase();
        self.db
            .sounds
            .iter()
            .rev()
            .filter(|s| q.is_empty() || s.title.to_lowercase().contains(&q))
            .map(|s| Listed {
                id: s.id.clone(),
                title: s.title.clone(),
                author: s.author.clone(),
                size: s.size,
                image: s.image,
                mine: s.author == me,
            })
            .collect()
    }

    /// Bytes taken by the sounds and their pictures.
    fn used(&self) -> u64 {
        self.db.sounds.iter().map(|s| s.size + s.image_size).sum()
    }

    pub fn add(&mut self, me: &str, title: &str, bytes: &[u8]) -> Result<String, Error> {
        if bytes.len() > self.max_upload {
            return Err(Error::TooBig);
        }
        let ext = audio_ext(bytes).ok_or(Error::Format)?;
        let title = clean(title);
        if title.is_empty() {
            return Err(Error::Format);
        }
        let hash = sha256(bytes);
        if self.db.sounds.iter().any(|s| s.sha256 == hash) {
            return Err(Error::Duplicate);
        }
        if self.db.sounds.len() >= MAX_SOUNDS || self.used() + bytes.len() as u64 > self.max_storage
        {
            return Err(Error::Full);
        }
        let id = random()?;
        fs::write(self.file(&id, ext), bytes).map_err(Error::disk)?;
        self.db.sounds.push(Entry {
            id: id.clone(),
            title,
            author: me.to_string(),
            ext: ext.into(),
            size: bytes.len() as u64,
            sha256: hash,
            image: false,
            image_size: 0,
            created: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
        });
        self.save()?;
        Ok(id)
    }

    fn find(&self, id: &str) -> Result<usize, Error> {
        self.db
            .sounds
            .iter()
            .position(|s| s.id == id)
            .ok_or(Error::NotFound)
    }

    pub fn set_image(&mut self, me: &str, id: &str, png: &[u8]) -> Result<(), Error> {
        let i = self.find(id)?;
        if self.db.sounds[i].author != me {
            return Err(Error::Forbidden);
        }
        if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err(Error::Format);
        }
        let size = png.len() as u64;
        if self.used() - self.db.sounds[i].image_size + size > self.max_storage {
            return Err(Error::Full);
        }
        fs::write(self.file(id, "png"), png).map_err(Error::disk)?;
        self.db.sounds[i].image = true;
        self.db.sounds[i].image_size = size;
        self.save()
    }

    pub fn audio(&self, id: &str) -> Result<(PathBuf, String), Error> {
        let s = &self.db.sounds[self.find(id)?];
        Ok((self.file(&s.id, &s.ext), s.ext.clone()))
    }

    pub fn image(&self, id: &str) -> Result<PathBuf, Error> {
        let s = &self.db.sounds[self.find(id)?];
        s.image
            .then(|| self.file(&s.id, "png"))
            .ok_or(Error::NotFound)
    }

    /// `by`: the friend asking, who may only remove their own; None is the console.
    pub fn remove(&mut self, id: &str, by: Option<&str>) -> Result<(), Error> {
        let i = self.find(id)?;
        if by.is_some_and(|me| self.db.sounds[i].author != me) {
            return Err(Error::Forbidden);
        }
        let s = self.db.sounds.remove(i);
        self.save()?;
        let _ = fs::remove_file(self.file(&s.id, &s.ext));
        let _ = fs::remove_file(self.file(&s.id, "png"));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WAV: &[u8] = b"RIFF\x24\0\0\0WAVEfmt rest";
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest";

    fn temp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("bruitage-server-{name}-{}", std::process::id()))
    }

    #[test]
    fn invitations_sounds_and_owners() {
        let dir = temp("store");
        let mut s = Store::open(dir.clone(), 1000, 40).unwrap();
        let code = s.invite("Alice").unwrap();
        assert_eq!(s.user(&code).as_deref(), Some("Alice"));
        assert_eq!(s.user("nope"), None);
        assert_eq!(s.invite("alice"), Err(Error::Duplicate));

        assert_eq!(s.add("Alice", "x", b"<html>"), Err(Error::Format));
        let id = s.add("Alice", " vine\nboom ", WAV).unwrap();
        assert_eq!(s.add("Bob", "copie", WAV), Err(Error::Duplicate));
        assert_eq!(
            s.add("Bob", "autre", b"OggS 0123456789 0123456789"),
            Err(Error::Full)
        );
        assert_eq!(s.list("Bob", "BOOM")[0].title, "vine boom");
        assert!(!s.list("Bob", "")[0].mine);

        assert_eq!(s.set_image("Bob", &id, PNG), Err(Error::Forbidden));
        assert_eq!(s.set_image("Alice", &id, b"GIF89a"), Err(Error::Format));
        // Pictures count against the space too.
        let big = [PNG, &[0; 40]].concat();
        assert_eq!(s.set_image("Alice", &id, &big), Err(Error::Full));
        s.set_image("Alice", &id, PNG).unwrap();
        assert_eq!(s.remove(&id, Some("Bob")), Err(Error::Forbidden));
        assert_eq!(s.remove("../db.json", Some("Alice")), Err(Error::NotFound));

        // Reopened from disk, then removed by the console.
        let mut s = Store::open(dir.clone(), 1000, 40).unwrap();
        assert_eq!(s.user(&code).as_deref(), Some("Alice"));
        s.remove(&id, None).unwrap();
        assert_eq!(fs::read_dir(dir.join("files")).unwrap().count(), 0);
        s.revoke("Alice").unwrap();
        assert_eq!(s.user(&code), None);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_unreadable_index_is_not_written_over() {
        let dir = temp("broken");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("db.json"), "{").unwrap();
        assert!(Store::open(dir.clone(), 1, 1).is_err());
        assert_eq!(fs::read_to_string(dir.join("db.json")).unwrap(), "{");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn formats_are_read_from_the_bytes() {
        assert_eq!(audio_ext(b"ID3\x04"), Some("mp3"));
        assert_eq!(audio_ext(&[0xFF, 0xFB, 0x90]), Some("mp3"));
        assert_eq!(audio_ext(&[0xFF, 0xF1, 0x50]), Some("aac"));
        assert_eq!(audio_ext(b"\0\0\0\x20ftypM4A "), Some("m4a"));
        assert_eq!(audio_ext(b"MZ\x90\0"), None);
        assert_eq!(audio_ext(b""), None);
    }
}
