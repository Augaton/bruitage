// What Core does to the library of sounds: finding them again, adding, importing, removing, and
// their pictures.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, SendError};
use std::thread;

use windows::Win32::System::SystemInformation::GetLocalTime;

use crate::audio::decode::{self, RATE};
use crate::audio::loopback;
use crate::images;
use crate::link;
use crate::model::{Sound, relink};
use crate::soundpad;
use crate::store;

use super::*;

impl Core {
    pub fn check_missing(&self) {
        let sounds: Vec<(String, String)> = self.read(|l| {
            l.sounds
                .iter()
                .map(|s| (s.id.clone(), s.path.clone()))
                .collect()
        });
        *lock(&self.missing) = store::missing_among(sounds);
        self.revision.fetch_add(1, Ordering::Relaxed);
        self.repaint();
    }

    /// A file marked missing may be back: a drive mounted after the start (a network share, a USB
    /// key), a folder put back. Only those are looked at again, and the ones found stop being
    /// marked: a sound marked missing is refused, whatever its file has become.
    fn recheck_missing(&self) {
        let marked = lock(&self.missing).clone();
        if marked.is_empty() {
            return;
        }
        let asked: Vec<(String, String)> = self.read(|l| {
            let marked = l.sounds.iter().filter(|s| marked.contains(&s.id));
            marked.map(|s| (s.id.clone(), s.path.clone())).collect()
        });
        let still = store::missing_among(asked.clone());
        let back: HashSet<String> = asked
            .into_iter()
            .map(|(id, _)| id)
            .filter(|id| !still.contains(id))
            .collect();
        if back.is_empty() {
            return;
        }
        lock(&self.missing).retain(|id| !back.contains(id));
        self.revision.fetch_add(1, Ordering::Relaxed);
        self.repaint();
        self.preload_hotkey_sounds();
    }

    /// Looks again, now and then, at the files marked missing. Off the window's thread, since a
    /// drive that is gone can take long to answer.
    pub(super) fn start_missing_watch(self: &Arc<Core>) {
        let weak = Arc::downgrade(self);
        thread::Builder::new()
            .name("fichiers".into())
            .spawn(move || {
                loop {
                    thread::sleep(MISSING_EVERY);
                    let Some(core) = weak.upgrade() else { break };
                    core.recheck_missing();
                }
            })
            .expect("thread fichiers");
    }

    /// Sounds bound to a hotkey are played blind, in game: decoded ahead of time. For a
    /// category's hotkey, only the sound it plays next.
    pub fn preload_hotkey_sounds(&self) {
        let missing = lock(&self.missing).clone();
        let (paths, categories): (Vec<String>, Vec<String>) = self.read(|l| {
            (
                l.sounds
                    .iter()
                    .filter(|s| s.hotkey.is_some() && !missing.contains(&s.id))
                    .map(|s| s.path.clone())
                    .collect(),
                l.categories
                    .iter()
                    .filter(|c| c.hotkey.is_some())
                    .map(|c| c.id.clone())
                    .collect(),
            )
        });
        for p in paths {
            self.engine.preload(&p);
        }
        for c in categories {
            self.plan_random(&c, &self.random_candidates(&c), None);
        }
    }

    /// Adds files to the library (and to `category` when given). Known paths are skipped.
    pub fn add_paths(&self, paths: &[String], category: Option<&str>) {
        if paths.is_empty() {
            return;
        }
        let added = self.edit(|lib| {
            let mut known: HashSet<String> =
                lib.sounds.iter().map(|s| s.path.to_lowercase()).collect();
            let fresh: Vec<Arc<Sound>> = paths
                .iter()
                .filter(|p| known.insert(p.to_lowercase()))
                .map(|p| Arc::new(Sound::new(p)))
                .collect();
            let ids: Vec<String> = fresh.iter().map(|s| s.id.clone()).collect();
            lib.sounds.extend(fresh);
            if let Some(cat) = category.and_then(|c| lib.category_mut(c)) {
                cat.sound_ids.extend(ids.iter().cloned());
            }
            ids.len()
        });
        self.save_now();
        self.toast(
            match added {
                0 => "Ces sons sont déjà dans la bibliothèque".to_string(),
                1 => "1 son ajouté".to_string(),
                n => format!("{n} sons ajoutés"),
            },
            false,
        );
    }

    /// Downloads the sound behind a link (Voicemod Tuna, MyInstants, an audio file) and adds
    /// it. The answer comes on the receiver: its title, or why not; with nobody left to read it
    /// (the dialog was closed), it becomes a toast.
    pub fn add_link(
        self: &Arc<Core>,
        url: String,
        category: Option<String>,
    ) -> Receiver<Result<String, String>> {
        let (tx, rx) = mpsc::channel();
        let core = self.clone();
        thread::spawn(move || {
            let dir = store::sounds_dir();
            let known = |title: &str| {
                core.read(|l| {
                    l.sounds.iter().any(|s| {
                        s.title.eq_ignore_ascii_case(title) && Path::new(&s.path).starts_with(&dir)
                    })
                })
            };
            let result = link::download(&url, &dir, known).map(|d| {
                let id = core.add_sound(&d.path, &d.title, d.duration, category.as_deref());
                core.engine.preload(&d.path.to_string_lossy());
                if let Some(bytes) = d.image {
                    core.set_image(&id, &bytes);
                }
                d.title
            });
            match tx.send(result) {
                Ok(()) => {}
                Err(SendError(Ok(title))) => core.toast(format!("« {title} » ajouté"), false),
                Err(SendError(Err(e))) => core.toast(format!("Lien : {e}"), true),
            }
            core.repaint();
        });
        rx
    }

    pub fn take_new_pictures(&self) -> Vec<String> {
        std::mem::take(&mut lock(&self.new_pictures))
    }

    /// A picked picture file, read and shrunk off the window's thread.
    pub fn set_image_file(self: &Arc<Core>, id: String, file: std::path::PathBuf) {
        let core = self.clone();
        thread::spawn(move || {
            let small = std::fs::metadata(&file).is_ok_and(|m| m.len() <= images::MAX_BYTES as u64);
            match std::fs::read(&file) {
                Ok(bytes) if small => core.set_image(&id, &bytes),
                _ => core.toast("Image : fichier illisible ou trop gros", true),
            }
        });
    }

    /// Gives a sound its picture, or says why not.
    pub fn set_image(&self, id: &str, bytes: &[u8]) {
        if let Err(e) = images::save(id, bytes) {
            return self.toast(format!("Image : {e}"), true);
        }
        self.edit(|lib| {
            if let Some(s) = lib.sound_mut(id) {
                s.image = true;
            }
        });
        lock(&self.new_pictures).push(id.to_string());
        self.save();
    }

    pub fn remove_image(&self, id: &str) {
        // Not when the library on disk is left as it was: it still names this picture.
        if self.writable {
            images::remove(id);
        }
        self.edit(|lib| {
            if let Some(s) = lib.sound_mut(id) {
                s.image = false;
            }
        });
        lock(&self.new_pictures).push(id.to_string());
        self.save();
    }

    /// A sound's volume, kept, and heard at once in the voices of it that are playing: the
    /// setting is otherwise read only when a sound starts.
    pub fn set_sound_volume(&self, id: &str, volume: f64) {
        self.change(|lib| lib.sound_mut(id).map(|s| s.volume = volume));
        self.engine.set_sound_volume(id, volume as f32);
    }

    /// A sound's speed, kept, and heard at once like its volume.
    pub fn set_sound_rate(&self, id: &str, rate: f64) {
        self.change(|lib| lib.sound_mut(id).map(|s| s.rate = rate));
        self.engine.set_sound_rate(id, rate as f32);
    }

    /// Keeps the last seconds of the application being replayed as a new sound, then asks the
    /// window to open it so it can be cut.
    pub fn keep_app(self: &Arc<Core>) {
        let Some(exe) = self.app_source() else { return };
        let history = self.engine.app_history();
        let seconds = history.len() / (2 * RATE as usize);
        if seconds == 0 {
            return self.toast("Rien à garder pour l’instant".to_string(), true);
        }
        let core = self.clone();
        thread::spawn(move || {
            let app = loopback::label(&exe);
            let now = unsafe { GetLocalTime() };
            let title = format!("{app}, {} h {:02}", now.wHour, now.wMinute);
            let file = link::Response {
                content_type: "audio/wav".to_string(),
                body: decode::wav(&history),
            };
            match link::keep(&store::clips_dir(), &title, "", &file) {
                Ok((path, duration)) => {
                    let id = core.add_sound(&path, &title, duration, None);
                    *lock(&core.to_edit) = Some(id);
                    core.toast(format!("{seconds} s de {app} gardées"), false);
                }
                Err(e) => core.toast(format!("Impossible de garder le son : {e}"), true),
            }
        });
    }

    /// Returns the new sound's id.
    pub(super) fn add_sound(
        &self,
        path: &Path,
        title: &str,
        duration: f64,
        category: Option<&str>,
    ) -> String {
        let path = path.to_string_lossy().into_owned();
        let id = self.edit(|lib| {
            let mut s = Sound::new(&path);
            s.title = title.to_string();
            s.duration = Some(duration);
            if let Some(c) = category.and_then(|c| lib.category_mut(c)) {
                c.sound_ids.push(s.id.clone());
            }
            let id = s.id.clone();
            lib.sounds.push(s.into());
            id
        });
        self.save_now();
        id
    }
    pub fn import_soundpad(self: &Arc<Core>, file: &Path) {
        let text = match store::read_text(file) {
            Ok(t) => t,
            Err(e) => return self.toast(format!("Import impossible : {e}"), true),
        };
        let parsed = soundpad::parse_soundpad_list(&text);
        if parsed.sounds.is_empty() {
            return self.toast(format!("Aucun son trouvé dans {}", file.display()), true);
        }
        let (added, skipped) = self.edit(|lib| soundpad::merge_import(lib, &parsed));
        self.save_now();
        let mut text = if added == 1 {
            "1 son importé".to_string()
        } else {
            format!("{added} sons importés")
        };
        if skipped > 0 {
            text += &format!(", {skipped} déjà présents");
        }
        self.toast(text, false);
        let core = self.clone();
        thread::spawn(move || {
            core.apply_hotkeys();
            core.check_missing();
            core.preload_hotkey_sounds();
        });
    }

    /// Takes sounds out of the library. They can be put back for `UNDO_FOR`; what Bruitage made
    /// for them (pictures, clips) is only deleted after that.
    pub fn remove_sounds(self: &Arc<Core>, ids: &[String]) {
        let ids: HashSet<&String> = ids.iter().collect();
        let taken = self.edit(|lib| lib.take_sounds(&ids));
        let text = match taken.sounds.as_slice() {
            [] => return,
            [(_, s)] => format!("« {} » retiré", s.title),
            many => format!("{} sons retirés", many.len()),
        };
        for v in self
            .engine
            .voices()
            .into_iter()
            .filter(|v| ids.contains(&v.sound_id))
        {
            self.engine.stop(v.id);
        }
        for (_, s) in &taken.sounds {
            self.engine.forget(&s.path);
        }
        self.save_now();
        let had_hotkey = taken.sounds.iter().any(|(_, s)| s.hotkey.is_some());
        self.settle_removal(None); // one at a time: the removal before this one stands
        let at = Instant::now();
        *lock(&self.removed) = Some(Removed { at, taken });
        lock(&self.toasts).push(Toast {
            text,
            error: false,
            at,
            undo: true,
        });
        let weak = Arc::downgrade(self);
        thread::spawn(move || {
            // A little more than the button shows: it never offers what is no longer there.
            thread::sleep(UNDO_FOR + Duration::from_secs(1));
            if let Some(core) = weak.upgrade() {
                core.settle_removal(Some(at));
            }
        });
        if had_hotkey {
            self.apply_hotkeys();
        }
        self.repaint();
    }

    /// Whether the sounds removed at `at` can still be put back.
    pub fn undoable(&self, at: Instant) -> bool {
        lock(&self.removed).as_ref().is_some_and(|r| r.at == at)
    }

    /// Puts back the sounds removed at `at`.
    pub fn undo_removal(self: &Arc<Core>, at: Instant) {
        let Some(removed) = lock(&self.removed).take_if(|r| r.at == at) else {
            return;
        };
        self.edit(|lib| lib.put_back(removed.taken));
        self.save_now();
        let core = self.clone();
        thread::spawn(move || {
            core.apply_hotkeys();
            core.check_missing();
        });
    }

    /// The removal made at `at` (or whichever waits, with None) can no longer be undone: what
    /// Bruitage made for its sounds is deleted.
    pub(super) fn settle_removal(&self, at: Option<Instant>) {
        let settled = lock(&self.removed).take_if(|r| at.is_none_or(|at| r.at == at));
        // Never when the library on disk is left as it was: it still names these files.
        let Some(removed) = settled.filter(|_| self.writable) else {
            return;
        };
        let removed = removed.taken.sounds;
        for (_, s) in removed.iter().filter(|(_, s)| s.image) {
            // Not if an import brought the sound back meanwhile.
            if self.read(|l| l.sound(&s.id).is_none()) {
                images::remove(&s.id);
            }
        }
        let dead = self.read(|l| orphan_clips(&removed, &l.sounds, &store::clips_dir()));
        for path in dead {
            if let Err(e) = std::fs::remove_file(&path)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                self.toast(format!("Impossible d’effacer {path} : {e}"), true);
            }
        }
    }

    /// Looks in `folder` for the files of the missing sounds (moved, or a renamed drive), by
    /// their name, and points the sounds there. Files already in the library are left alone.
    pub fn relink(&self, folder: &Path) {
        let ids = lock(&self.missing).clone();
        if ids.is_empty() {
            return;
        }
        let (missing, known): (Vec<(String, String)>, HashSet<String>) = self.read(|l| {
            (
                l.sounds
                    .iter()
                    .filter(|s| ids.contains(&s.id))
                    .map(|s| (s.id.clone(), s.path.clone()))
                    .collect(),
                l.sounds.iter().map(|s| s.path.to_lowercase()).collect(),
            )
        });
        let files: Vec<String> = store::expand_paths(&[folder.to_path_buf()])
            .into_iter()
            .filter(|f| !known.contains(&f.to_lowercase()))
            .collect();
        let found = relink(&missing, &files);
        if !found.is_empty() {
            self.edit(|lib| {
                for (id, path) in &found {
                    if let Some(s) = lib.sound_mut(id) {
                        s.path = path.clone();
                    }
                }
            });
            self.save_now();
            self.check_missing();
            self.preload_hotkey_sounds();
        }
        let left = missing.len() - found.len();
        self.toast(
            match (found.len(), left) {
                (0, _) => format!(
                    "Aucun des sons introuvables n’est dans {}",
                    folder.display()
                ),
                (n, 0) => format!("{n} son{} retrouvé{0}", if n > 1 { "s" } else { "" }),
                (n, left) => format!(
                    "{n} retrouvé{}, {left} toujours introuvable{}",
                    if n > 1 { "s" } else { "" },
                    if left > 1 { "s" } else { "" }
                ),
            },
            found.is_empty(),
        );
    }
}
