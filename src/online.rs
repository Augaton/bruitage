// The library shared between friends (server/): list, fetch, send. HTTPS only, the invitation
// code in a header, and no redirect followed with it.
use serde::Deserialize;

use crate::images;
use crate::link::{self, Response};

const MAX_LIST_BYTES: usize = 4 * 1024 * 1024;

/// What a server or a site says is shown and saved: one line, not too long.
pub fn clean(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(100)
        .collect()
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Remote {
    pub id: String,
    pub title: String,
    pub author: String,
    pub image: bool,
    pub mine: bool,
}

pub struct Server {
    url: String,
    code: String,
}

impl Server {
    /// An invitation, as the server's console gives it: https://address#code.
    pub fn invited(text: &str) -> Result<Server, String> {
        let (url, code) = text
            .trim()
            .split_once('#')
            .ok_or("une invitation ressemble à https://adresse#code")?;
        Server::new(url, code)
    }

    /// The address and the code, to keep.
    pub fn parts(self) -> (String, String) {
        (self.url, self.code)
    }

    pub fn new(url: &str, code: &str) -> Result<Server, String> {
        let (url, code) = (url.trim().trim_end_matches('/'), code.trim());
        if !url
            .get(..8)
            .is_some_and(|s| s.eq_ignore_ascii_case("https://"))
        {
            return Err("l’adresse doit commencer par https://".into());
        }
        // Goes into a header: nothing that could add one.
        if code.is_empty() || !code.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err("code d’invitation invalide".into());
        }
        Ok(Server {
            url: url.into(),
            code: code.into(),
        })
    }

    fn send(&self, method: &str, path: &str, body: &[u8], max: usize) -> Result<Response, String> {
        let url = format!("{}/api/sounds{path}", self.url);
        link::send(method, &url, Some(&self.code), body, max)
    }

    pub fn list(&self) -> Result<Vec<Remote>, String> {
        let response = self.send("GET", "", &[], MAX_LIST_BYTES)?;
        let mut items: Vec<Remote> = serde_json::from_slice(&response.body)
            .map_err(|_| "ce n’est pas un serveur Bruitage")?;
        items.retain(|x| images::is_id(&x.id)); // ids go into addresses and file names
        for x in &mut items {
            (x.title, x.author) = (clean(&x.title), clean(&x.author));
        }
        Ok(items)
    }

    pub fn audio(&self, id: &str) -> Result<Response, String> {
        self.send("GET", &format!("/{id}/audio"), &[], link::MAX_SOUND_BYTES)
    }

    pub fn image(&self, id: &str) -> Result<Vec<u8>, String> {
        Ok(self
            .send("GET", &format!("/{id}/image"), &[], images::MAX_BYTES)?
            .body)
    }

    /// Returns the sound's id on the server.
    pub fn upload(&self, title: &str, audio: &[u8]) -> Result<String, String> {
        let path = format!("?title={}", encode(title));
        let response = self.send("POST", &path, audio, 1024)?;
        let id = String::from_utf8_lossy(&response.body).into_owned();
        images::is_id(&id)
            .then_some(id)
            .ok_or_else(|| "ce n’est pas un serveur Bruitage".into())
    }

    pub fn set_image(&self, id: &str, png: &[u8]) -> Result<(), String> {
        self.send("PUT", &format!("/{id}/image"), png, 1024)
            .map(|_| ())
    }

    pub fn delete(&self, id: &str) -> Result<(), String> {
        self.send("DELETE", &format!("/{id}"), &[], 1024)
            .map(|_| ())
    }
}

/// For a query string.
fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' => {
                char::from(b).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A real server behind HTTPS: SPI_TEST_SERVER=https://... SPI_TEST_CODE=...
    /// cargo test round_trip -- --ignored
    #[test]
    #[ignore]
    fn round_trip_with_a_server() {
        let var = |n: &str| std::env::var(n).unwrap();
        let server = Server::new(&var("SPI_TEST_SERVER"), &var("SPI_TEST_CODE")).unwrap();
        let audio = b"RIFF\x24\0\0\0WAVEfmt test";
        let id = server.upload("essai é & co", audio).unwrap();
        server.set_image(&id, b"\x89PNG\r\n\x1a\nrest").unwrap();
        let found = server.list().unwrap();
        let item = found.iter().find(|x| x.id == id).unwrap();
        assert!(item.title == "essai é & co" && item.mine && item.image);
        assert_eq!(server.audio(&id).unwrap().body, audio);
        assert_eq!(server.upload("copie", audio), Err("déjà présent".into()));
        server.delete(&id).unwrap();
        assert!(server.list().unwrap().iter().all(|x| x.id != id));
        let wrong = Server::new(&var("SPI_TEST_SERVER"), "faux").unwrap();
        assert_eq!(wrong.list(), Err("code d'invitation refusé".into()));
    }

    #[test]
    fn addresses_and_codes_are_checked() {
        assert!(Server::new("https://s.fr/", " ab12 ").is_ok());
        assert!(Server::new("http://s.fr", "ab12").is_err());
        assert!(Server::new("https://s.fr", "ab\r\nHost: x").is_err());
        assert!(Server::new("https://s.fr", "").is_err());
        assert_eq!(encode("a b&é"), "a%20b%26%C3%A9");
        assert_eq!(clean("a\nb"), "a b");
        assert_eq!(clean(&"é".repeat(5000)).chars().count(), 100);
        let invited = Server::invited(" https://s.fr:8443/#ab12\n")
            .unwrap()
            .parts();
        assert_eq!(invited, ("https://s.fr:8443".into(), "ab12".into()));
        assert!(Server::invited("https://s.fr").is_err());
        assert!(Server::invited("http://s.fr#ab12").is_err());
    }
}
