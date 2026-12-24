// Taking the library to another computer, and bringing it in there. Off the window's thread: every
// audio file is copied.

use std::path::PathBuf;

use crate::transfer;

use super::*;

impl Core {
    /// Whether an export or an import is under way: one at a time.
    pub fn transferring(&self) -> bool {
        self.transferring.load(Ordering::Relaxed)
    }

    fn transfer(self: &Arc<Core>, work: impl FnOnce(&Arc<Core>) + Send + 'static) {
        if self.transferring.swap(true, Ordering::Relaxed) {
            return;
        }
        let core = self.clone();
        thread::spawn(move || {
            unwinding(|| work(&core));
            core.transferring.store(false, Ordering::Relaxed);
            core.repaint();
        });
    }

    /// Copies the library, its audio files and its pictures in a new folder of `parent`.
    pub fn export_library(self: &Arc<Core>, parent: PathBuf) {
        self.transfer(move |core| {
            core.toast("Export en cours…", false);
            let lib = core.read(Library::clone);
            match transfer::export(lib, &store::data_dir(), &parent) {
                Ok((dir, sounds, left)) => {
                    let mut text = format!("{} dans {}", count(sounds, "exporté"), dir.display());
                    if left > 0 {
                        text += &format!(". Sans fichier, donc laissés : {left}");
                    }
                    core.toast(text, false);
                }
                Err(e) => core.toast(format!("Export impossible : {e}"), true),
            }
        });
    }

    /// Adds what the exported folder `dir` holds to the library.
    pub fn import_library(self: &Arc<Core>, dir: PathBuf) {
        if !self.writable {
            return self.toast(
                "Import impossible : la bibliothèque est en lecture seule",
                true,
            );
        }
        self.transfer(move |core| {
            core.toast("Import en cours…", false);
            let known = core.read(|l| l.sounds.iter().map(|s| s.id.clone()).collect());
            let read = transfer::read(&dir).and_then(|mut lib| {
                let left = transfer::bring(&mut lib, &dir, &known, &store::data_dir())?;
                Ok((lib, left))
            });
            let (lib, left) = match read {
                Ok(read) => read,
                Err(e) => return core.toast(format!("Import impossible : {e}"), true),
            };
            let pictures = lib.sounds.iter().filter(|s| s.image).map(|s| s.id.clone());
            lock(&core.new_pictures).extend(pictures);
            let (added, skipped) = core.edit(|l| l.merge(lib));
            core.save_now();
            let mut text = count(added, "importé");
            if skipped > 0 {
                text += &format!(", {skipped} déjà là");
            }
            if left > 0 {
                text += &format!(". Sans fichier, donc laissés : {left}");
            }
            core.toast(text, false);
            // An empty library took the settings too.
            let (normalize, voices) = core.read(|l| (l.settings.normalize, l.settings.max_voices));
            core.engine.set_normalize(normalize);
            core.engine.set_max_voices(voices as usize);
            core.configure_audio();
            core.apply_hotkeys();
            core.check_missing();
        });
    }
}

fn count(sounds: usize, done: &str) -> String {
    let s = if sounds > 1 { "s" } else { "" };
    format!("{sounds} son{s} {done}{s}")
}
