// The app's state and actions, shared by the window and the hotkey thread: a hotkey must play
// even while the window is minimized and draws nothing.
use std::collections::{HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::thread;
use std::time::{Duration, Instant};

use crate::audio::decode;
use crate::audio::engine::{Engine, Event};
use crate::audio::mixer::CABLE;
use crate::hotkeys::Hotkeys;
use crate::images;
use crate::journal;
use crate::keys;
use crate::link;
use crate::model::{Action, Cable, FilterStatus, GlobalAction, Library, Sound, Taken};
use crate::online::{Remote, Server};
use crate::soundpad;
use crate::store;
use crate::talk::{self, Talk};
use crate::update::{self, Release, Stage};

mod audio;
mod library;
mod online;
mod play;
mod profiles;
#[cfg(test)]
mod tests;
mod transfer;
mod updates;

pub const VOLUME_STEP: f32 = 0.1;
const SAVE_DELAY: Duration = Duration::from_millis(400);
const PLAYS_DELAY: Duration = Duration::from_secs(30);
/// How often a running Bruitage looks for a newer version: it can stay in the notification area
/// for days, and would otherwise only learn of one at its next start.
const UPDATE_EVERY: Duration = Duration::from_secs(6 * 60 * 60);
/// How long sounds just removed can be put back.
pub const UNDO_FOR: Duration = Duration::from_secs(10);
/// How often the files marked missing are looked at again (see `recheck_missing`).
const MISSING_EVERY: Duration = Duration::from_secs(20);
/// The version CI gives the exe ("0.2.13"); None for a build from the sources.
pub const VERSION: Option<&str> = option_env!("SPI_VERSION");

#[derive(Clone, Copy)]
enum Save {
    Soon,
    Later,
}

fn save_due(pending: Option<Instant>, save: Save, now: Instant) -> Instant {
    match save {
        Save::Soon => now + SAVE_DELAY,
        Save::Later => pending.unwrap_or(now + PLAYS_DELAY),
    }
}

pub struct Toast {
    pub text: String,
    pub error: bool,
    pub at: Instant,
    pub undo: bool, // it offers to put back the sounds removed at `at`
}

/// The last sounds removed, while they can be put back. Their pictures and clips stay on the disk
/// until then.
struct Removed {
    at: Instant,
    taken: Taken,
}

#[derive(Default)]
pub struct FilterState {
    pub status: Option<FilterStatus>,
    pub busy: bool, // waiting for the UAC prompt or the script
}

/// The friends' shared library, as last read.
#[derive(Default)]
pub struct Online {
    pub items: Vec<Remote>,
    pub loading: bool,
    pub error: Option<String>,
    pub busy: HashSet<String>, // ids being fetched or removed
}

/// A picture of the shared library, kept here once fetched.
pub fn remote_image(id: &str) -> std::path::PathBuf {
    store::data_dir()
        .join("cache-en-ligne")
        .join(format!("{id}.png"))
}

/// What the window draws. Rebuilt only when the revision moved, not at every frame.
pub struct Snapshot {
    pub lib: Library,
    pub missing: HashSet<String>,        // sound ids whose file is gone
    pub failed_hotkeys: HashSet<String>, // accelerators another app holds
}

pub struct Core {
    lib: Mutex<Library>,
    missing: Mutex<HashSet<String>>,
    failed_hotkeys: Mutex<HashSet<String>>,
    revision: AtomicU64,      // moves with every change the window shows
    writable: bool, // false when library.json could not be read, or a later release wrote it: never overwrite it
    unsaved_told: AtomicBool, // the toast that says nothing is saved has been shown
    pub engine: Arc<Engine>,
    // The application sent to the others, by its exe. Never saved: it only starts by hand.
    app_source: Mutex<Option<String>>,
    last_app: Mutex<Option<String>>, // what the hotkey resumes
    listening: AtomicBool,           // you hear what the others receive; never saved
    pub filter: Mutex<FilterState>,
    pub online: Mutex<Online>,
    pub soundpad_count: Mutex<usize>, // sounds in Soundpad's list, shown while the library is empty
    pub update: Mutex<Option<Release>>, // a newer version published on GitHub
    installing: AtomicBool,           // it is being downloaded, or installed and about to start
    stage: Mutex<Option<Stage>>,      // where that is, while it is
    checking: AtomicBool,             // a check for a newer version, asked for, is under way
    update_error: Mutex<Option<String>>, // why the last update failed, until the next one starts
    restart: AtomicBool, // the update is in place: the window closes, the new exe starts
    next_random: Mutex<HashMap<String, String>>, // category id -> its hotkey's next sound, decoded ahead
    toasts: Mutex<Vec<Toast>>,
    new_pictures: Mutex<Vec<String>>, // sound ids whose picture the window must read again
    pub to_edit: Mutex<Option<String>>, // a sound just kept, for the window to open
    removed: Mutex<Option<Removed>>,
    transferring: AtomicBool, // the library is being exported, or another one brought in
    hotkeys: OnceLock<Hotkeys<Action>>,
    hotkeys_off: Mutex<bool>, // suspended: the keys go to the other applications; never saved
    talk: Mutex<Talk>,        // the "push to talk" key, while Bruitage holds it
    talk_thread: OnceLock<thread::Thread>,
    saves: Mutex<Option<Sender<Save>>>,
    write_lock: Mutex<()>,
    ctx: OnceLock<eframe::egui::Context>,
}

/// The files to delete with the `removed` sounds: clips in `dir` that no `kept` sound plays.
fn orphan_clips(removed: &[(usize, Arc<Sound>)], kept: &[Arc<Sound>], dir: &Path) -> Vec<String> {
    removed
        .iter()
        .map(|(_, s)| s)
        .filter(|s| store::is_in(&s.path, dir))
        .filter(|s| !kept.iter().any(|k| k.path.eq_ignore_ascii_case(&s.path)))
        .map(|s| s.path.clone())
        .collect()
}

/// What is sent for a sound: its file, or only the part kept.
fn shared_audio(sound: &Sound) -> Result<Vec<u8>, String> {
    // Only what the app would open as a sound is ever sent.
    if !store::is_audio_path(Path::new(&sound.path)) {
        return Err("ce fichier ne peut pas être partagé".into());
    }
    if sound.altered() {
        // What was cut away never leaves the computer, and the fades are part of what is heard.
        let pcm = decode::decode(&sound.path)?;
        let audio = pcm.wav_between(sound.start, sound.end, sound.fade_in, sound.fade_out);
        if audio.len() > link::MAX_SOUND_BYTES {
            return Err(too_long(sound).into());
        }
        return Ok(audio);
    }
    let size = std::fs::metadata(&sound.path)
        .map_err(|e| e.to_string())?
        .len();
    if size > link::MAX_SOUND_BYTES as u64 {
        return Err("fichier trop gros".into());
    }
    std::fs::read(&sound.path).map_err(|e| e.to_string())
}

/// Why a sound that is cut or faded cannot go out, when it is too long.
fn too_long(sound: &Sound) -> &'static str {
    if sound.only_faded() {
        "avec ses fondus, ce son part sans compression et dépasse la limite : retire-les pour l’envoyer tel quel"
    } else {
        "la partie gardée est trop longue"
    }
}

fn upload(server: &Server, sound: &Sound, audio: &[u8]) -> Result<(), String> {
    let id = server.upload(&sound.title, audio).map_err(|e| {
        if e == "fichier trop gros" && sound.only_faded() {
            "avec ses fondus, ce son part sans compression : il est trop long pour le serveur (environ 50 s au plus). Retire les fondus pour l’envoyer tel quel".into()
        } else if e == "fichier trop gros" && sound.altered() {
            "la partie gardée est trop longue pour le serveur (environ 50 s au plus)".into()
        } else {
            e
        }
    })?;
    if sound.image
        && let Some(png) = images::path(&sound.id).and_then(|p| std::fs::read(p).ok())
    {
        server.set_image(&id, &png)?;
    }
    Ok(())
}

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What `work` gives, or None if it panicked. For the threads that hold a flag (a check, an
/// installation under way) until they end: a panic must not leave them dead with it still up.
fn unwinding<T>(work: impl FnOnce() -> T) -> Option<T> {
    catch_unwind(AssertUnwindSafe(work)).ok()
}

impl Core {
    pub fn new() -> Arc<Core> {
        let loaded = store::load_library();
        Arc::new_cyclic(|weak: &Weak<Core>| {
            let events = weak.clone();
            let engine = Engine::new(Arc::new(move |e| {
                if let Some(core) = events.upgrade() {
                    core.on_engine_event(e);
                }
            }));
            let core = Core {
                lib: Mutex::new(loaded.lib),
                missing: Mutex::default(),
                failed_hotkeys: Mutex::default(),
                revision: AtomicU64::new(0),
                writable: loaded.writable,
                unsaved_told: AtomicBool::new(false),
                engine,
                app_source: Mutex::default(),
                last_app: Mutex::default(),
                listening: AtomicBool::new(false),
                filter: Mutex::default(),
                online: Mutex::default(),
                soundpad_count: Mutex::new(0),
                update: Mutex::default(),
                installing: AtomicBool::new(false),
                stage: Mutex::new(None),
                checking: AtomicBool::new(false),
                update_error: Mutex::new(None),
                restart: AtomicBool::new(false),
                next_random: Mutex::default(),
                toasts: Mutex::default(),
                new_pictures: Mutex::default(),
                to_edit: Mutex::default(),
                removed: Mutex::default(),
                transferring: AtomicBool::new(false),
                hotkeys: OnceLock::new(),
                hotkeys_off: Mutex::new(false),
                talk: Mutex::default(),
                talk_thread: OnceLock::new(),
                saves: Mutex::new(None),
                write_lock: Mutex::new(()),
                ctx: OnceLock::new(),
            };
            if let Some(w) = loaded.warning {
                core.toast(w, true);
            }
            core
        })
    }

    pub fn read<R>(&self, f: impl FnOnce(&Library) -> R) -> R {
        f(&lock(&self.lib))
    }

    /// Changes the library; the window picks the change up at its next frame.
    pub fn edit<R>(&self, f: impl FnOnce(&mut Library) -> R) -> R {
        let r = f(&mut lock(&self.lib));
        self.revision.fetch_add(1, Ordering::Relaxed);
        self.repaint();
        r
    }

    /// `edit`, then saves: what nearly every change made from the window does.
    pub fn change<R>(&self, f: impl FnOnce(&mut Library) -> R) -> R {
        let r = self.edit(f);
        self.save();
        r
    }

    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Relaxed)
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            lib: lock(&self.lib).clone(),
            missing: lock(&self.missing).clone(),
            failed_hotkeys: lock(&self.failed_hotkeys).clone(),
        }
    }

    /// Everything that needs the window: hotkeys, audio, background checks.
    pub fn start(self: &Arc<Core>, ctx: eframe::egui::Context) {
        let _ = self.ctx.set(ctx);
        let weak = Arc::downgrade(self);
        let _ = self.hotkeys.set(Hotkeys::start(move |action| {
            if let Some(core) = weak.upgrade() {
                if matches!(
                    action,
                    Action::Global(GlobalAction::NextProfile | GlobalAction::ToggleHotkeys)
                ) {
                    // Registering the keys again is asked of this very thread, which would wait
                    // for itself: it goes elsewhere.
                    thread::spawn(move || core.on_action(&action));
                } else {
                    core.on_action(&action);
                }
            }
        }));
        self.start_saver();
        self.start_talk();
        let (normalize, max_voices) = self.read(|l| (l.settings.normalize, l.settings.max_voices));
        self.engine.set_normalize(normalize);
        self.engine.set_max_voices(max_voices as usize);
        self.configure_audio();
        self.apply_hotkeys();
        // A mute is kept from one run to the next: say so, or "on ne t'entend pas" is a mystery.
        if self.read(|l| {
            let s = &l.settings;
            (matches!(s.cable_device, Cable::Device(_)) && s.mic_enabled && s.mic_muted)
                || s.mix.extra_mics.iter().any(|m| m.muted)
        }) {
            self.toast("Un micro est coupé : page Mixage, « Mon micro »", false);
        }
        let core = self.clone();
        thread::spawn(move || {
            // The auditions of the last run.
            let _ =
                std::fs::remove_dir_all(store::data_dir().join("cache-en-ligne").join("ecoute"));
            core.check_missing();
            core.preload_hotkey_sounds();
            core.start_missing_watch();
            if core.read(|l| l.sounds.is_empty())
                && let Ok(text) = store::read_text(&store::soundpad_file())
            {
                *lock(&core.soundpad_count) = soundpad::parse_soundpad_list(&text).sounds.len();
            }
            core.detect_cable();
            crate::autostart::follow_exe();
            update::clean();
            crate::installer::refresh();
            core.repaint();
            loop {
                // Not a file that this version could not read, or not wholly.
                if core.writable {
                    store::back_up_today();
                }
                core.check_update(false);
                thread::sleep(UPDATE_EVERY);
            }
        });
    }

    pub fn repaint(&self) {
        if let Some(ctx) = self.ctx.get() {
            ctx.request_repaint();
        }
    }

    pub fn toast(&self, text: impl Into<String>, error: bool) {
        lock(&self.toasts).push(Toast {
            text: text.into(),
            error,
            at: Instant::now(),
            undo: false,
        });
        self.repaint();
    }

    pub fn take_toasts(&self) -> Vec<Toast> {
        std::mem::take(&mut lock(&self.toasts))
    }

    fn on_engine_event(&self, e: Event) {
        match e {
            Event::Started {
                sound_id,
                duration,
                local,
            } => {
                if !local {
                    self.look_at_talk_key();
                }
                self.note_play(&sound_id, duration, !local);
            }
            Event::Length { sound_id, duration } => {
                self.note_play(&sound_id, Some(duration), false);
            }
            Event::Error(text) => self.toast(text, true),
            Event::Changed => self.repaint(),
        }
    }

    /// Counts a play, and keeps the length of the file, its leading silence cut.
    fn note_play(&self, sound_id: &str, duration: Option<f64>, played: bool) {
        // Auditions come at every handle let go: write only if there is something new.
        let known = duration.is_none()
            || self.read(|l| l.sound(sound_id).is_none_or(|s| s.duration == duration));
        if played || !known {
            self.edit(|lib| {
                if let Some(s) = lib.sound_mut(sound_id) {
                    s.plays += u64::from(played);
                    s.duration = duration.or(s.duration);
                }
            });
            self.ask_save(if known { Save::Later } else { Save::Soon });
        }
        self.repaint();
    }

    // ---------- Saving ----------

    fn start_saver(self: &Arc<Core>) {
        let (tx, rx) = mpsc::channel::<Save>();
        *lock(&self.saves) = Some(tx);
        let weak = Arc::downgrade(self);
        thread::Builder::new()
            .name("sauvegarde".into())
            .spawn(move || {
                while let Ok(first) = rx.recv() {
                    // Grouped: one write for a burst of changes (a slider being dragged...).
                    let mut due = save_due(None, first, Instant::now());
                    while let Ok(save) =
                        rx.recv_timeout(due.saturating_duration_since(Instant::now()))
                    {
                        due = save_due(Some(due), save, Instant::now());
                    }
                    let Some(core) = weak.upgrade() else { break };
                    core.save_now();
                }
            })
            .expect("thread sauvegarde");
    }

    /// Saves a little later, grouped with the changes that follow.
    pub fn save(&self) {
        self.ask_save(Save::Soon);
    }

    fn ask_save(&self, save: Save) {
        match lock(&self.saves).as_ref() {
            Some(tx) => {
                let _ = tx.send(save);
            }
            None => self.save_now(),
        }
    }

    pub fn save_now(&self) {
        if !self.writable {
            // Writing would erase the file on disk. The warning of the start is long gone by the
            // first change: this one says it again, once.
            if !self.unsaved_told.swap(true, Ordering::Relaxed) {
                self.toast(
                    "La bibliothèque est en lecture seule : ce que tu changes n’est pas enregistré.",
                    true,
                );
            }
            return;
        }
        let _w = lock(&self.write_lock);
        let snapshot = lock(&self.lib).clone();
        if let Err(e) = store::save_library(&snapshot) {
            journal::note(format!("sauvegarde impossible : {e}"));
            self.toast(format!("Sauvegarde impossible : {e}"), true);
        }
    }

    /// What to send with a bug report: nothing of the sounds, nor the invitation code.
    pub fn diagnostic(&self) -> String {
        let (settings, sounds) = self.read(|l| (l.settings.clone(), l.sounds.len()));
        let status = self.engine.status();
        let cable = match &settings.cable_device {
            Cable::Unset | Cable::Off => "rien".to_string(),
            Cable::Filter => "filtre micro".to_string(),
            Cable::Device(d) => format!("câble « {} »", d.label),
        };
        let filter = match lock(&self.filter).status.as_ref() {
            None => "inconnu".to_string(),
            Some(f) if !f.ok => format!("erreur {}", f.error),
            Some(f) if f.installed.is_empty() => "absent".to_string(),
            Some(f) if f.outdated => "installé, à mettre à jour".to_string(),
            Some(_) => "installé".to_string(),
        };
        format!(
            "Bruitage {}, {}\nSons : {sounds}\nEnvoi : {cable}\nFiltre : {filter}, {:?}\nSorties ouvertes : {:?}\nMicro ouvert : {}, appli rejouée : {}\nSorties : {}\nMicros : {}\n\n{}\n",
            VERSION.unwrap_or("compilé depuis les sources"),
            crate::winutil::windows_version(),
            self.engine.filter_live(),
            status.running,
            status.mic,
            status.app,
            status.outputs.join(", "),
            status.inputs.join(", "),
            journal::recent(),
        )
    }

    pub fn shutdown(&self) {
        lock(&self.talk).close();
        *lock(&self.saves) = None;
        self.settle_removal(None);
        self.save_now();
        self.engine.shutdown();
    }

    // ---------- Push to talk ----------

    /// The key to hold now: the one chosen, while a sound goes out to the others.
    fn key_to_hold(&self) -> Option<u32> {
        let key = self.read(|l| l.settings.key_to_hold())?;
        let out =
            self.engine.sends(CABLE) && self.engine.voices().iter().any(|v| !v.local && !v.paused);
        out.then_some(key)
    }

    /// The thread that holds the key. It sleeps until a sound starts, then looks until all of
    /// them have ended: a pause, a mute or a page of the mixing can change the answer meanwhile.
    fn start_talk(self: &Arc<Core>) {
        let core = self.clone();
        let thread = thread::Builder::new()
            .name("appuyer pour parler".into())
            .spawn(move || {
                loop {
                    let key = core.key_to_hold();
                    let holding = {
                        let mut talk = lock(&core.talk);
                        talk.tick(key);
                        talk.holding()
                    };
                    let chosen = core.read(|l| l.settings.talk_key.is_some());
                    if holding || (chosen && !core.engine.voices().is_empty()) {
                        thread::park_timeout(talk::TICK);
                    } else {
                        thread::park();
                    }
                }
            })
            .expect("thread appuyer pour parler");
        let _ = self.talk_thread.set(thread.thread().clone());
    }

    /// A sound started, or the key changed.
    pub fn look_at_talk_key(&self) {
        if let Some(thread) = self.talk_thread.get() {
            thread.unpark();
        }
    }

    // ---------- Hotkeys ----------

    /// Registers every hotkey of the library; those another app holds are reported. While they
    /// are suspended, only the one that brings them back.
    pub fn apply_hotkeys(&self) {
        let Some(hk) = self.hotkeys.get() else { return };
        // Held until Windows has them: two changes at once end with the keys of the last one.
        let off = lock(&self.hotkeys_off);
        let mut list = self.read(Library::hotkeys);
        if *off {
            list.retain(|h| h.action == Action::Global(GlobalAction::ToggleHotkeys));
        }
        let ok = hk.set(
            list.iter()
                .map(|h| (h.vk, h.mods, h.action.clone()))
                .collect(),
        );
        let failed: Vec<String> = list
            .iter()
            .zip(&ok)
            .filter(|(_, ok)| !**ok)
            .map(|(h, _)| h.accel.clone())
            .collect();
        if !failed.is_empty() {
            let names: Vec<String> = failed.iter().map(|a| keys::format_accelerator(a)).collect();
            self.toast(
                format!(
                    "Raccourci déjà pris par une autre application (Soundpad ouvert ?) : {}",
                    names.join(", ")
                ),
                true,
            );
        }
        *lock(&self.failed_hotkeys) = failed.into_iter().collect();
        self.revision.fetch_add(1, Ordering::Relaxed);
        self.repaint();
    }

    pub fn hotkeys_off(&self) -> bool {
        *lock(&self.hotkeys_off)
    }

    /// Gives every key back to the other applications, or takes them again. Returns whether they
    /// are suspended now. Not from the hotkeys' own thread: it would wait for itself.
    pub fn toggle_hotkeys(&self) -> bool {
        let off = {
            let mut off = lock(&self.hotkeys_off);
            *off = !*off;
            *off
        };
        self.apply_hotkeys();
        self.toast(
            if off {
                "Raccourcis suspendus : les touches reviennent aux autres applis"
            } else {
                "Raccourcis repris"
            },
            false,
        );
        off
    }

    /// While a hotkey is being typed: Windows would swallow keys that are registered.
    pub fn suspend_hotkeys(&self) {
        if let Some(hk) = self.hotkeys.get() {
            hk.set(Vec::new());
        }
    }
}
