// What Core does with the friends' shared library: asking for it, taking sounds from it, sharing.

use std::path::Path;
use std::sync::Arc;
use std::thread;

use crate::audio::engine::PlayRequest;
use crate::images;
use crate::link;
use crate::model::Sound;
use crate::online::{Remote, Server};
use crate::store;

use super::*;

pub(super) fn forget_pictures(dir: &Path, items: &[Remote]) {
    let kept: HashSet<&str> = items
        .iter()
        .filter(|x| x.image)
        .map(|x| x.id.as_str())
        .collect();
    for file in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = file.path();
        let id = path.file_stem().and_then(|s| s.to_str());
        if path.extension().is_some_and(|e| e == "png")
            && id.is_some_and(|id| images::is_id(id) && !kept.contains(id))
        {
            let _ = std::fs::remove_file(&path);
        }
    }
}

impl Core {
    pub fn server(&self) -> Result<Server, String> {
        let (url, code) = self.read(|l| {
            (
                l.settings.library_url.clone(),
                l.settings.library_code.clone(),
            )
        });
        Server::new(&url, &code)
    }

    /// Runs `job` against the server on its own thread; its failure is told.
    fn with_server(
        self: &Arc<Core>,
        job: impl FnOnce(&Arc<Core>, Server) -> Result<(), String> + Send + 'static,
    ) {
        let core = self.clone();
        thread::spawn(move || {
            if let Err(e) = core.server().and_then(|server| job(&core, server)) {
                core.toast(format!("Bibliothèque en ligne : {e}"), true);
            }
            core.repaint();
        });
    }

    /// Reads the list, then the pictures not fetched yet.
    pub fn online_refresh(self: &Arc<Core>) {
        {
            let mut o = lock(&self.online);
            if o.loading {
                return;
            }
            o.loading = true;
            o.error = None;
        }
        let core = self.clone();
        thread::spawn(move || {
            let result = core.server().and_then(|s| s.list().map(|items| (s, items)));
            let mut o = lock(&core.online);
            o.loading = false;
            match result {
                Ok((server, items)) => {
                    o.items = items.clone();
                    drop(o);
                    core.repaint();
                    forget_pictures(&store::data_dir().join("cache-en-ligne"), &items);
                    for item in items.iter().filter(|x| x.image) {
                        let file = remote_image(&item.id);
                        if !file.exists()
                            && let Ok(bytes) = server.image(&item.id)
                            && images::write(&file, &bytes).is_ok()
                        {
                            core.repaint();
                        }
                    }
                }
                Err(e) => {
                    o.items.clear();
                    o.error = Some(e);
                    drop(o);
                    core.repaint();
                }
            }
        });
    }

    /// Fetches one sound of the list, once at a time, into `dir`.
    fn online_fetch(
        self: &Arc<Core>,
        item: Remote,
        dir: std::path::PathBuf,
        then: impl FnOnce(&Arc<Core>, &Remote, std::path::PathBuf, f64) + Send + 'static,
    ) {
        if !lock(&self.online).busy.insert(item.id.clone()) {
            return;
        }
        self.with_server(move |core, server| {
            let result = server.audio(&item.id).and_then(|audio| {
                let (path, duration) = link::keep(&dir, &item.title, "", &audio)?;
                then(core, &item, path, duration);
                Ok(())
            });
            lock(&core.online).busy.remove(&item.id);
            result
        });
    }

    /// The titles already fetched, lower case: what not to fetch twice.
    pub fn downloaded_titles(&self) -> std::collections::HashSet<String> {
        let dir = store::sounds_dir();
        self.read(|l| {
            l.sounds
                .iter()
                .filter(|s| Path::new(&s.path).starts_with(&dir))
                .map(|s| s.title.to_lowercase())
                .collect()
        })
    }

    fn online_keep(self: &Arc<Core>, item: &Remote, path: &Path, duration: f64) {
        let id = self.add_sound(path, &item.title, duration, None);
        if let Ok(bytes) = std::fs::read(remote_image(&item.id)) {
            self.set_image(&id, &bytes);
        }
    }

    pub fn online_add(self: &Arc<Core>, item: Remote) {
        if self
            .downloaded_titles()
            .contains(&item.title.to_lowercase())
        {
            return self.toast(
                format!("« {} » est déjà dans ta bibliothèque", item.title),
                false,
            );
        }
        self.online_fetch(item, store::sounds_dir(), |core, item, path, duration| {
            core.online_keep(item, &path, duration);
            core.engine.preload(&path.to_string_lossy());
            core.toast(format!("« {} » ajouté", item.title), false);
        });
    }

    /// One after the other: a failed sound does not stop the rest.
    pub fn online_add_all(self: &Arc<Core>, items: Vec<Remote>) {
        let items: Vec<Remote> = {
            let mut o = lock(&self.online);
            items
                .into_iter()
                .filter(|x| o.busy.insert(x.id.clone()))
                .collect()
        };
        self.with_server(move |core, server| {
            let (mut added, mut failed, mut error) = (0, 0, None);
            for item in &items {
                // Three in a row: the server is gone, not worth waiting for each of the others.
                if failed < 3
                    && !core
                        .downloaded_titles()
                        .contains(&item.title.to_lowercase())
                {
                    let kept = server.audio(&item.id).and_then(|audio| {
                        link::keep(&store::sounds_dir(), &item.title, "", &audio)
                    });
                    match kept {
                        Ok((path, duration)) => {
                            core.online_keep(item, &path, duration);
                            added += 1;
                            failed = 0;
                        }
                        Err(e) => {
                            failed += 1;
                            error = Some(e);
                        }
                    }
                }
                lock(&core.online).busy.remove(&item.id);
                core.repaint();
            }
            core.toast(format!("Sons ajoutés : {added}"), false);
            error.map_or(Ok(()), Err)
        });
    }

    /// Plays a sound of the list in your headphones only.
    pub fn online_listen(self: &Arc<Core>, item: Remote) {
        // One folder per sound: the decoding cache goes by path, two sounds must never share one.
        let dir = store::data_dir()
            .join("cache-en-ligne")
            .join("ecoute")
            .join(&item.id);
        self.online_fetch(item, dir, |core, item, path, _| {
            core.engine.play(PlayRequest {
                sound_id: format!("online:{}", item.id),
                path: path.to_string_lossy().into_owned(),
                title: item.title.clone(),
                volume: 1.0,
                rate: 1.0,
                local: true,
                start: 0.0,
                end: None,
                fade_in: 0.0,
                fade_out: 0.0,
            });
        });
    }

    pub fn online_delete(self: &Arc<Core>, id: String) {
        self.with_server(move |core, server| {
            server.delete(&id)?;
            lock(&core.online).items.retain(|x| x.id != id);
            Ok(())
        });
    }

    /// Sends one of your sounds, the part you kept and its picture, to the friends.
    pub fn share(self: &Arc<Core>, sound: Sound) {
        self.toast(format!("Envoi de « {} »…", sound.title), false);
        self.with_server(move |core, server| {
            upload(&server, &sound, &shared_audio(&sound)?)?;
            core.toast(format!("« {} » partagé", sound.title), false);
            Ok(())
        });
    }

    /// One after the other: a failed sound does not stop the rest.
    pub fn share_all(self: &Arc<Core>, sounds: Vec<Sound>) {
        self.toast(format!("Envoi de {} sons…", sounds.len()), false);
        self.with_server(move |core, server| {
            let (mut sent, mut already, mut failures) = (0, 0, 0);
            for sound in &sounds {
                // A bad file says nothing about the server: it does not count towards stopping.
                let audio = match shared_audio(sound) {
                    Ok(audio) => audio,
                    Err(e) => {
                        core.toast(format!("« {} » : {e}", sound.title), true);
                        continue;
                    }
                };
                match upload(&server, sound, &audio) {
                    Ok(()) => (sent, failures) = (sent + 1, 0),
                    Err(e) if e == "déjà présent" => (already, failures) = (already + 1, 0),
                    Err(e) => {
                        failures += 1;
                        core.toast(format!("« {} » : {e}", sound.title), true);
                        if failures == 3 {
                            core.toast("Envoi arrêté après 3 échecs de suite", true);
                            break; // the server is down or full
                        }
                    }
                }
            }
            let mut text = format!("{sent} son{} partagé{0}", if sent > 1 { "s" } else { "" });
            if already > 0 {
                text += &format!(", {already} déjà en ligne");
            }
            core.toast(text, false);
            Ok(())
        });
    }
}
