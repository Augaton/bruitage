// The app's state and actions, shared by the window and the hotkey thread: a hotkey must play
// even while the window is minimized and draws nothing.
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, RandomState};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SendError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::System::SystemInformation::GetLocalTime;

use crate::audio::decode::{self, RATE};
use crate::audio::engine::{AudioConfig, Engine, Event, ExtraInput, PlayRequest};
use crate::audio::loopback;
use crate::audio::mixer::{CABLE, MONITOR};
use crate::filter::{self, FilterAction};
use crate::hotkeys::Hotkeys;
use crate::images;
use crate::keys;
use crate::link;
use crate::model::{
    Action, Cable, Device, FIRST_ADDED, FilterStatus, GlobalAction, Library, Mode, Settings, Sound,
    effective_mode, is_newer, is_virtual_cable, pick_random, plan_play, relink,
};
use crate::online::{Remote, Server};
use crate::soundpad;
use crate::store;
use crate::update::{self, Release, Stage};

pub const VOLUME_STEP: f32 = 0.1;
const SAVE_DELAY: Duration = Duration::from_millis(400);
/// How often a running Bruitage looks for a newer version: it can stay in the notification area
/// for days, and would otherwise only learn of one at its next start.
const UPDATE_EVERY: Duration = Duration::from_secs(6 * 60 * 60);
/// How often the files marked missing are looked at again (see `recheck_missing`).
const MISSING_EVERY: Duration = Duration::from_secs(20);
/// The version CI gives the exe ("0.2.13"); None for a build from the sources.
pub const VERSION: Option<&str> = option_env!("SPI_VERSION");

pub struct Toast {
    pub text: String,
    pub error: bool,
    pub at: Instant,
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
    revision: AtomicU64, // moves with every change the window shows
    writable: bool,      // false when library.json exists but could not be read: never overwrite it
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
    hotkeys: OnceLock<Hotkeys<Action>>,
    saves: Mutex<Option<Sender<()>>>,
    write_lock: Mutex<()>,
    ctx: OnceLock<eframe::egui::Context>,
}

/// The files to delete with the `removed` sounds: clips in `dir` that no `kept` sound plays.
fn orphan_clips(removed: &[Sound], kept: &[Sound], dir: &Path) -> Vec<String> {
    removed
        .iter()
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
                hotkeys: OnceLock::new(),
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
                if action == Action::Global(GlobalAction::NextProfile) {
                    // Registering the keys again is asked of this very thread, which would wait
                    // for itself: it goes elsewhere.
                    thread::spawn(move || core.on_action(&action));
                } else {
                    core.on_action(&action);
                }
            }
        }));
        self.start_saver();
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
            store::remove_electron_leftovers(&store::data_dir());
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
                // Auditions come at every handle let go: write only if there is something new.
                let known = local
                    && self.read(|l| {
                        l.sound(&sound_id)
                            .is_none_or(|s| s.duration == Some(duration))
                    });
                if !known {
                    self.change(|lib| {
                        if let Some(s) = lib.sound_mut(&sound_id) {
                            s.plays += u64::from(!local); // an audition is not a play
                            s.duration = Some(duration); // the file's own, its leading silence cut
                        }
                    });
                }
                self.repaint();
            }
            Event::Error(text) => self.toast(text, true),
            Event::Changed => self.repaint(),
        }
    }

    // ---------- Playing ----------

    pub fn on_action(&self, action: &Action) {
        match action {
            Action::Play(id) => self.trigger(id),
            Action::Random(category) => self.play_random(category),
            Action::Global(GlobalAction::StopAll) => self.stop_all(),
            Action::Global(GlobalAction::PauseAll) => self.engine.toggle_pause_all(),
            Action::Global(GlobalAction::VolUp) => self.engine.nudge_volumes(VOLUME_STEP),
            Action::Global(GlobalAction::VolDown) => self.engine.nudge_volumes(-VOLUME_STEP),
            Action::Global(GlobalAction::ToggleMic) => self.toggle_mics(),
            Action::Global(GlobalAction::NextProfile) => self.next_profile(),
            Action::Global(GlobalAction::ToggleApp) => {
                self.toggle_app();
                // In game the window is out of sight: say by ear which way it went.
                self.engine.chime(self.app_source().is_some());
            }
        }
        self.repaint();
    }

    /// Silences everything sent to the others: the sounds, and the captured application.
    pub fn stop_all(&self) {
        self.engine.stop_all();
        if self.app_source().is_some() {
            self.set_app_source(None);
        }
    }

    pub fn app_source(&self) -> Option<String> {
        lock(&self.app_source).clone()
    }

    /// Cuts the captured application, or captures the last one again.
    pub fn toggle_app(&self) {
        if self.app_source().is_some() {
            return self.set_app_source(None);
        }
        let last = lock(&self.last_app).clone();
        match last {
            Some(exe) => self.set_app_source(Some(exe)),
            None => self.toast("Choisis d’abord une appli à rejouer", false),
        }
    }

    pub fn set_app_source(&self, exe: Option<String>) {
        if exe.is_some() {
            *lock(&self.last_app) = exe.clone();
        }
        *lock(&self.app_source) = exe;
        self.configure_audio();
        self.repaint();
    }

    pub fn trigger(&self, sound_id: &str) {
        let Some((sound, mode, exclusive)) = self.read(|lib| {
            lib.sound(sound_id).map(|s| {
                (
                    s.clone(),
                    effective_mode(s, &lib.settings),
                    lib.settings.exclusive,
                )
            })
        }) else {
            return;
        };
        self.play(&sound, mode, exclusive, false);
    }

    /// The sounds a category's hotkey may play, as (id, path): those whose file is there.
    fn random_candidates(&self, category: &str) -> Vec<(String, String)> {
        let missing = lock(&self.missing).clone();
        self.read(|l| {
            let Some(c) = l.category(category) else {
                return Vec::new();
            };
            let members: HashSet<&String> = c.sound_ids.iter().collect();
            l.sounds
                .iter()
                .filter(|s| members.contains(&s.id) && !missing.contains(&s.id))
                .map(|s| (s.id.clone(), s.path.clone()))
                .collect()
        })
    }

    /// Picks the category's next sound now, and decodes it: the hotkey plays at once without
    /// decoding the whole category ahead.
    fn plan_random(&self, category: &str, candidates: &[(String, String)], last: Option<&str>) {
        let ids: Vec<&str> = candidates.iter().map(|(id, _)| id.as_str()).collect();
        let seed = RandomState::new().hash_one(Instant::now());
        let Some(i) =
            pick_random(&ids, last, seed).and_then(|id| ids.iter().position(|x| *x == id))
        else {
            return;
        };
        self.engine.preload(&candidates[i].1);
        lock(&self.next_random).insert(category.to_string(), candidates[i].0.clone());
    }

    /// A category's hotkey: the sound picked in advance, then the next one is picked, never the
    /// same twice in a row.
    fn play_random(&self, category: &str) {
        let candidates = self.random_candidates(category);
        let planned = lock(&self.next_random)
            .remove(category)
            .filter(|id| candidates.iter().any(|(x, _)| x == id));
        let id = match planned {
            Some(id) => id,
            None => {
                let ids: Vec<&str> = candidates.iter().map(|(id, _)| id.as_str()).collect();
                let seed = RandomState::new().hash_one(Instant::now());
                let Some(id) = pick_random(&ids, None, seed) else {
                    return;
                };
                id.to_string()
            }
        };
        self.trigger(&id);
        self.plan_random(category, &candidates, Some(&id));
    }

    /// The editor's "Listen": the settings being edited, from the start.
    pub fn preview(&self, sound: &Sound) {
        self.play(sound, Mode::Restart, false, true);
    }

    fn play(&self, sound: &Sound, mode: Mode, exclusive: bool, local: bool) {
        if lock(&self.missing).contains(&sound.id) {
            self.toast(format!("Fichier introuvable : {}", sound.path), true);
            return;
        }
        let voices = self.engine.voices();
        let same: Vec<u64> = voices
            .iter()
            .filter(|v| v.sound_id == sound.id && v.local == local)
            .map(|v| v.id)
            .collect();
        let all: Vec<u64> = voices.iter().map(|v| v.id).collect();
        let (stop, play) = plan_play(mode, &same, &all, exclusive);
        for id in stop {
            self.engine.stop(id);
        }
        if play {
            self.engine.play(PlayRequest {
                sound_id: sound.id.clone(),
                path: sound.path.clone(),
                title: sound.title.clone(),
                volume: sound.volume as f32,
                rate: sound.rate as f32,
                local,
                start: sound.start,
                end: sound.end,
                fade_in: sound.fade_in,
                fade_out: sound.fade_out,
            });
        }
    }

    // ---------- Saving ----------

    fn start_saver(self: &Arc<Core>) {
        let (tx, rx) = mpsc::channel::<()>();
        *lock(&self.saves) = Some(tx);
        let weak = Arc::downgrade(self);
        thread::Builder::new()
            .name("sauvegarde".into())
            .spawn(move || {
                while rx.recv().is_ok() {
                    // Grouped: one write for a burst of changes (a slider being dragged...).
                    loop {
                        match rx.recv_timeout(SAVE_DELAY) {
                            Ok(()) => continue,
                            Err(RecvTimeoutError::Timeout) => break,
                            Err(RecvTimeoutError::Disconnected) => break,
                        }
                    }
                    let Some(core) = weak.upgrade() else { break };
                    core.save_now();
                }
            })
            .expect("thread sauvegarde");
    }

    /// Saves a little later, grouped with the changes that follow.
    pub fn save(&self) {
        match lock(&self.saves).as_ref() {
            Some(tx) => {
                let _ = tx.send(());
            }
            None => self.save_now(),
        }
    }

    pub fn save_now(&self) {
        if !self.writable {
            return; // the file on disk could not be read: writing would erase it
        }
        let _w = lock(&self.write_lock);
        let snapshot = lock(&self.lib).clone();
        if let Err(e) = store::save_library(&snapshot) {
            self.toast(format!("Sauvegarde impossible : {e}"), true);
        }
    }

    pub fn shutdown(&self) {
        *lock(&self.saves) = None;
        self.save_now();
        self.engine.shutdown();
    }

    // ---------- Hotkeys ----------

    /// Registers every hotkey of the library; those another app holds are reported.
    pub fn apply_hotkeys(&self) {
        let Some(hk) = self.hotkeys.get() else { return };
        let list = self.read(Library::hotkeys);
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

    /// While a hotkey is being typed: Windows would swallow keys that are registered.
    pub fn suspend_hotkeys(&self) {
        if let Some(hk) = self.hotkeys.get() {
            hk.set(Vec::new());
        }
    }

    // ---------- Audio ----------

    pub fn configure_audio(&self) {
        let s = self.read(|l| l.settings.clone());
        self.apply_levels(&s);
        let noise = s.mix.mic_noise_suppression.then_some(s.mix.noise_strength);
        self.engine.set_voice_options(noise, s.mix.ducking);
        let (known, filtered) = {
            let filter = lock(&self.filter);
            let status = filter.status.as_ref();
            (
                status.is_some(),
                status.map_or_else(Vec::new, |st| st.installed.clone()),
            )
        };
        // With the filter, a microphone that has it must not be mixed in: it would loop the
        // sounds. Until the filter says which have it (a moment after start-up), none is.
        let extra_mics = if s.cable_device == Cable::Filter && !known {
            Vec::new()
        } else {
            let strength = s.mix.noise_strength;
            s.mix
                .extra_mics
                .iter()
                .map(|m| ExtraInput {
                    device: m.device.clone(),
                    noise: m.noise.then_some(strength),
                })
                .collect()
        };
        let (outputs, routes) = (s.extra_outputs.clone(), s.routes());
        self.engine.configure(AudioConfig {
            monitor: s.monitor_device,
            cable: s.cable_device,
            mic: s.mic_device,
            mic_enabled: s.mic_enabled,
            noise_suppression: noise,
            app: self.app_source(),
            listen: self.listening(),
            filtered,
            extra_mics,
            outputs,
            routes,
        });
    }

    /// Every volume, mute and route the mixer reads: nothing to rebuild, a change is heard at
    /// once. A muted source has the volume 0.
    fn apply_levels(&self, s: &Settings) {
        let live = |muted: bool, volume: f64| if muted { 0.0 } else { volume as f32 };
        self.engine
            .set_bus_volume(MONITOR, s.mix.monitor_volume as f32);
        self.engine.set_bus_volume(CABLE, s.mix.cable_volume as f32);
        for (i, v) in s.mix.out_volume.iter().enumerate() {
            self.engine.set_bus_volume(FIRST_ADDED + i, *v as f32);
        }
        self.engine
            .set_output_volumes(s.mix.bus_volume.map(|v| v as f32));
        self.engine
            .set_mic_volume(live(s.mic_muted, s.mix.mic_volume));
        let volumes: Vec<f32> = s
            .mix
            .extra_mics
            .iter()
            .map(|m| live(m.muted, m.volume))
            .collect();
        self.engine.set_extra_volumes(&volumes);
        self.engine
            .set_app_volume(live(s.app_muted, s.mix.app_volume));
        self.engine.set_routes(s.routes());
    }

    /// Puts a device in an added output's slot, or empties it.
    pub fn set_output(&self, slot: usize, device: Option<Device>) {
        self.edit(|lib| lib.set_output(slot, device));
        // A new output starts audible, whatever the last one in its slot was left as.
        self.engine.set_output_muted(FIRST_ADDED + slot, false);
        self.save();
        self.configure_audio();
    }

    pub fn refresh_levels(&self) {
        self.apply_levels(&self.read(|l| l.settings.clone()));
    }

    /// The key that cuts every microphone, or brings them back: told by a short sound, since in
    /// game the window is out of sight.
    fn toggle_mics(&self) {
        match self.edit(|lib| lib.settings.toggle_mics()) {
            Ok((cut, voice)) => {
                self.save();
                self.refresh_levels();
                if voice {
                    self.engine.chime(!cut);
                } else {
                    // Your voice goes on: a sound that says "cut" would be a lie.
                    self.toast(
                        if cut {
                            "Micros ajoutés coupés. Ta voix passe toujours : avec le filtre, coupe-la dans Windows ou dans ton appli."
                        } else {
                            "Micros ajoutés remis."
                        },
                        false,
                    );
                }
            }
            Err(reason) => self.toast(reason, false),
        }
    }

    // ---------- Profiles ----------

    /// What follows a change of profile: the mix of the new one reaches the audio, and the keys of
    /// the sounds it shows are the ones registered.
    fn profile_changed(&self) {
        self.save();
        self.configure_audio();
        self.apply_hotkeys();
    }

    pub fn switch_profile(&self, id: &str) -> bool {
        let switched = self.edit(|lib| lib.switch_profile(id)).is_some();
        if switched {
            self.profile_changed();
        }
        switched
    }

    /// The key that goes to the next profile: told by a short sound, since in game the window is
    /// out of sight.
    fn next_profile(&self) {
        let next = self.read(|l| l.next_profile().map(|p| (p.id.clone(), p.name.clone())));
        match next {
            Some((id, name)) => {
                if self.switch_profile(&id) {
                    self.engine.chime(true);
                    self.toast(format!("Profil : {name}"), false);
                }
            }
            None => self.toast(
                "Aucun autre profil : crée-en un dans la colonne de gauche",
                false,
            ),
        }
    }

    pub fn add_profile(&self, name: &str, hidden: Vec<String>) -> Result<(), &'static str> {
        self.edit(|lib| lib.add_profile(name, hidden))?;
        self.profile_changed();
        Ok(())
    }

    pub fn edit_profile(
        &self,
        id: &str,
        name: &str,
        hidden: Vec<String>,
    ) -> Result<(), &'static str> {
        self.edit(|lib| lib.edit_profile(id, name, hidden))?;
        self.profile_changed();
        Ok(())
    }

    pub fn remove_profile(&self, id: &str) {
        if self.edit(|lib| lib.remove_profile(id)) {
            self.profile_changed();
        }
    }

    pub fn listening(&self) -> bool {
        self.listening.load(Ordering::Relaxed)
    }

    pub fn set_listening(&self, on: bool) {
        self.listening.store(on, Ordering::Relaxed);
        self.configure_audio();
        self.repaint();
    }

    /// First start: the filter if it is installed, else a virtual cable if there is one.
    fn detect_cable(&self) {
        match self.read(|l| l.settings.cable_device.clone()) {
            Cable::Unset => {}
            Cable::Filter => return self.refresh_filter(),
            _ => return,
        }
        self.refresh_filter();
        let installed = lock(&self.filter)
            .status
            .as_ref()
            .is_some_and(|s| s.ok && !s.installed.is_empty());
        let cable = if installed {
            None
        } else {
            // The device list comes from the audio thread, a moment after start-up.
            let deadline = Instant::now() + Duration::from_secs(4);
            loop {
                let outputs = self.engine.status().outputs;
                if !outputs.is_empty() || Instant::now() > deadline {
                    break outputs.into_iter().find(|n| is_virtual_cable(n));
                }
                thread::sleep(Duration::from_millis(100));
            }
        };
        let chosen = self.edit(|lib| {
            if lib.settings.cable_device != Cable::Unset {
                return false; // chosen meanwhile
            }
            lib.settings.cable_device = match (&cable, installed) {
                (_, true) => Cable::Filter,
                (Some(name), false) => Cable::Device(Device::named(name)),
                (None, false) => return false,
            };
            true
        });
        if !chosen {
            return;
        }
        if let Some(name) = cable {
            self.toast(format!("Micro virtuel détecté : {name}"), false);
        }
        self.save();
        self.configure_audio();
    }

    /// Asks mic-filter.ps1 which microphones have the filter (about a second).
    pub fn refresh_filter(&self) {
        let status = filter::status();
        if status.outdated && self.read(|l| l.settings.cable_device == Cable::Filter) {
            self.toast(
                "Nouvelle version du filtre micro : Réglages, « Mettre à jour le filtre »",
                false,
            );
        }
        let before = lock(&self.filter)
            .status
            .replace(status.clone())
            .map(|s| s.installed);
        // The engine keeps the filter's microphones out of the ones it mixes in: it must know.
        if before.as_ref() != Some(&status.installed) {
            self.configure_audio();
        }
        self.repaint();
    }

    pub fn run_filter(self: &Arc<Core>, action: FilterAction) {
        lock(&self.filter).busy = true;
        let core = self.clone();
        thread::spawn(move || {
            let result = filter::run(action);
            lock(&core.filter).busy = false;
            if result.ok {
                lock(&core.filter).status = Some(result);
                core.toast(
                    if action == FilterAction::Install {
                        "Filtre installé sur ton micro."
                    } else {
                        "Filtre retiré : le micro est revenu à son état d’avant."
                    },
                    false,
                );
                // The script restarted the Windows audio service: every stream is reopened.
                core.engine.reset();
                core.configure_audio();
            } else {
                core.toast(
                    format!(
                        "Filtre micro : {}",
                        crate::model::filter_error(&result.error)
                    ),
                    true,
                );
            }
            core.repaint();
        });
    }

    // ---------- Library ----------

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
    fn start_missing_watch(self: &Arc<Core>) {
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
            let fresh: Vec<Sound> = paths
                .iter()
                .filter(|p| known.insert(p.to_lowercase()))
                .map(|p| Sound::new(p))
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
        images::remove(id);
        self.edit(|lib| {
            if let Some(s) = lib.sound_mut(id) {
                s.image = false;
            }
        });
        lock(&self.new_pictures).push(id.to_string());
        self.save();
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
    fn add_sound(&self, path: &Path, title: &str, duration: f64, category: Option<&str>) -> String {
        let path = path.to_string_lossy().into_owned();
        let id = self.edit(|lib| {
            let mut s = Sound::new(&path);
            s.title = title.to_string();
            s.duration = Some(duration);
            if let Some(c) = category.and_then(|c| lib.category_mut(c)) {
                c.sound_ids.push(s.id.clone());
            }
            let id = s.id.clone();
            lib.sounds.push(s);
            id
        });
        self.save_now();
        id
    }

    // ---------- Shared library ----------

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

    pub fn remove_sounds(&self, ids: &[String]) {
        let ids: HashSet<&String> = ids.iter().collect();
        let removed: Vec<Sound> = self.edit(|lib| {
            let (removed, kept) = std::mem::take(&mut lib.sounds)
                .into_iter()
                .partition(|s| ids.contains(&s.id));
            lib.sounds = kept;
            for c in &mut lib.categories {
                c.sound_ids.retain(|x| !ids.contains(x));
            }
            removed
        });
        if removed.is_empty() {
            return;
        }
        for v in self
            .engine
            .voices()
            .into_iter()
            .filter(|v| ids.contains(&v.sound_id))
        {
            self.engine.stop(v.id);
        }
        for s in &removed {
            self.engine.forget(&s.path);
            images::remove(&s.id);
        }
        self.save_now();
        // Never when the library on disk is left as it was: it still names these files.
        if self.writable {
            let dead = self.read(|l| orphan_clips(&removed, &l.sounds, &store::clips_dir()));
            for path in dead {
                if let Err(e) = std::fs::remove_file(&path)
                    && e.kind() != std::io::ErrorKind::NotFound
                {
                    self.toast(format!("Impossible d’effacer {path} : {e}"), true);
                }
            }
        }
        if removed.iter().any(|s| s.hotkey.is_some()) {
            self.apply_hotkeys();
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

    /// Asks GitHub for the latest release; a newer one is offered in the window. A build from
    /// the sources has no version and does not ask. `say`: the check was asked for, so its
    /// answer is told, whatever it is; otherwise only a newer version shows.
    fn check_update(&self, say: bool) {
        let Some(current) = VERSION else { return };
        match update::latest() {
            Ok(release) if is_newer(&release.version, current) => {
                if say {
                    self.toast(
                        format!("Bruitage {} est disponible", release.version),
                        false,
                    );
                }
                *lock(&self.update) = Some(release);
            }
            Ok(_) if say => self.toast(format!("Bruitage {current} est à jour"), false),
            Err(e) if say => self.toast(format!("Vérification impossible : {e}"), true),
            _ => {}
        }
        self.repaint();
    }

    /// The same, on a click: in the background, once at a time.
    pub fn check_update_now(self: &Arc<Core>) {
        if self.checking.swap(true, Ordering::SeqCst) {
            return;
        }
        let core = self.clone();
        thread::spawn(move || {
            let _ = unwinding(|| core.check_update(true));
            core.checking.store(false, Ordering::SeqCst);
            core.repaint();
        });
    }

    pub fn checking_update(&self) -> bool {
        self.checking.load(Ordering::SeqCst)
    }

    /// Where the update being installed is, while there is one.
    pub fn update_stage(&self) -> Option<Stage> {
        *lock(&self.stage)
    }

    /// Why the last update failed, for the window that offers it again.
    pub fn update_error(&self) -> Option<String> {
        lock(&self.update_error).clone()
    }

    /// The window offers it, and a click installs it: downloaded and checked in the background,
    /// then the window closes and the new exe starts.
    pub fn install_update(self: &Arc<Core>) {
        let Some(release) = lock(&self.update).clone() else {
            return;
        };
        if self.installing.swap(true, Ordering::SeqCst) {
            return;
        }
        *lock(&self.update_error) = None;
        let core = self.clone();
        thread::spawn(move || {
            let told = core.clone();
            let result = unwinding(|| {
                update::install(&release, &move |stage| {
                    *lock(&told.stage) = Some(stage);
                    told.repaint();
                })
            })
            .unwrap_or_else(|| Err("Mise à jour impossible : erreur inattendue".into()));
            match result {
                Ok(()) => core.restart.store(true, Ordering::SeqCst), // stays busy until it closes
                Err(e) => {
                    *lock(&core.stage) = None;
                    *lock(&core.update_error) = Some(e.clone());
                    core.installing.store(false, Ordering::SeqCst);
                    core.toast(e, true);
                }
            }
            core.repaint();
        });
    }

    /// Installs this exe for the current user, then starts the installed one: like an update,
    /// the window closes once it is done.
    pub fn install_app(self: &Arc<Core>) {
        if self.installing.swap(true, Ordering::SeqCst) {
            return;
        }
        let core = self.clone();
        thread::spawn(move || {
            let done = unwinding(|| {
                crate::installer::install()
                    .map_err(|e| format!("Installation impossible : {e}"))
                    .and_then(|exe| {
                        crate::relaunch::into(&exe).map_err(|e| {
                            format!("Bruitage est installé, mais la relance a échoué ({e}) : ouvre-le depuis le menu Démarrer.")
                        })
                    })
            })
            .unwrap_or_else(|| Err("Installation impossible : erreur inattendue".into()));
            match done {
                Ok(()) => core.restart.store(true, Ordering::SeqCst),
                Err(e) => {
                    core.installing.store(false, Ordering::SeqCst);
                    core.toast(e, true);
                }
            }
            core.repaint();
        });
    }

    pub fn installing_update(&self) -> bool {
        self.installing.load(Ordering::SeqCst)
    }

    /// The new exe is in place: the window must close now.
    pub fn restart_wanted(&self) -> bool {
        self.restart.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_unused_clips_are_deleted() {
        let dir = Path::new("data").join("clips");
        let sound = |path: &Path| Sound::new(&path.to_string_lossy());
        let clip = sound(&dir.join("a.wav"));
        let shared = sound(&dir.join("b.wav"));
        let elsewhere = sound(&Path::new("musique").join("c.wav"));
        let sneaky = sound(&dir.join("..").join("d.wav"));
        let kept = [shared.clone()];
        let removed = [clip.clone(), shared, elsewhere, sneaky];
        assert_eq!(orphan_clips(&removed, &kept, &dir), [clip.path]);
    }
}
