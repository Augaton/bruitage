// The audio engine: decoding cache, the outputs (two, and up to two more), the microphone,
// another application's sound, and the filter feed.
// cpal streams cannot leave the thread that made them, so one "audio" thread owns them all;
// the rest of the app talks to it through a channel and to the voices through the mixer.
// This file keeps the types the app sees, the cache, and `Engine` with what it shares with that
// thread. `devices.rs` is the thread itself, `system.rs` what it asks of Windows, `dsp.rs` what an output does to the sound,
// `mic.rs` your voice and the captured application, `filter_feed.rs` the feed of the filter.

use std::collections::{HashMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use nnnoiseless::DenoiseState;

use crate::model::{
    Cable, Device, FIRST_ADDED, FilterLive, MAX_EXTRA_MICS, MAX_OUTPUTS, Routes, Sends,
    VoiceEffect, app_label, is_cable_capture, resolve_device,
};

use super::decode::{self, Pcm, RATE};
use super::mixer::{Active, BUSES, CABLE, Levels, MONITOR, Mixer, STOP_FADE, Targets, VoiceInfo};

mod devices;
mod dsp;
#[cfg(windows)]
mod filter_feed;
mod mic;
#[cfg(windows)]
mod system;
use devices::*;
use dsp::*;
use mic::*;

#[cfg(test)]
mod tests;

const CACHE_LIMIT_BYTES: usize = 768 * 1024 * 1024; // decoded PCM is large: ~11 MB per minute
const LIMIT: f32 = 0.708; // safety limiter threshold, -3 dBFS
const FILTER_BLOCK: usize = 480; // 10 ms at 48 kHz
const HISTORY_S: usize = 15; // of the captured application, kept in case you want it
const HISTORY: usize = HISTORY_S * RATE as usize * 2; // stereo samples

pub enum Event {
    Started {
        sound_id: String,
        duration: Option<f64>, // None while the end of a long sound is being decoded
        local: bool,
    },
    Length {
        sound_id: String,
        duration: f64,
    },
    Error(String),
    Changed, // outputs, devices or the filter's state
}

pub type Events = Arc<dyn Fn(Event) + Send + Sync>;

/// A microphone mixed in beside the main one.
#[derive(Clone, PartialEq, Debug)]
pub struct ExtraInput {
    pub device: Device,
    pub noise: Option<u8>, // cleaned of noise as a voice, with this strength (0 to 2)
}

#[derive(Clone, PartialEq, Debug)]
pub struct AudioConfig {
    pub monitor: Device,
    pub cable: Cable,
    pub mic: Device,
    pub mic_enabled: bool,
    pub noise_suppression: Option<u8>, // its strength, 0 to 2
    pub app: Option<String>,           // the application sent to the others, by its exe
    pub listen: bool,                  // hear what the others receive, instead of your sounds
    pub filtered: Vec<String>,         // the microphones that have the filter
    pub extra_mics: Vec<ExtraInput>,   // microphones mixed in beside the main one
    pub outputs: [Option<Device>; MAX_OUTPUTS], // added beside the headphones and the others
    pub routes: Routes, // what is captured is only opened when it goes to an output that runs
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Status {
    pub outputs: Vec<String>,
    pub default_output: String, // the one Windows uses: the headphones, unless one is chosen
    pub inputs: Vec<String>, // virtual cables' capture side left out: it would loop the sounds back
    pub running: [bool; BUSES],
    pub mic: bool,
    pub app: bool,                  // an application's sound is being captured
    pub extra_choices: Vec<String>, // the microphones that can be added now
}

pub struct PlayRequest {
    pub sound_id: String,
    pub path: String,
    pub title: String,
    pub volume: f32,
    pub rate: f32,
    pub local: bool, // for your ears only: an audition
    pub start: f64,  // the part to play, in seconds
    pub end: Option<f64>,
    pub fade_in: f64, // seconds, 0: none
    pub fade_out: f64,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------- Decoding cache ----------

type Decoded = Result<Arc<Pcm>, String>;

#[derive(Default)]
enum Progress {
    #[default]
    Idle,
    Running(Option<Arc<Pcm>>), // what can be played already
    Over(Decoded),
}

/// What tells a file from the one that replaced it: when it was written, and its size.
type Stamp = Option<(SystemTime, u64)>;

fn stamp(path: &str) -> Stamp {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// The decoding of one file, done once for all those who wait for it.
#[derive(Default)]
struct Load {
    progress: Mutex<Progress>,
    news: Condvar,
    stamp: OnceLock<Stamp>,
}

impl Load {
    fn result(&self) -> Option<Decoded> {
        match &*lock(&self.progress) {
            Progress::Over(result) => Some(result.clone()),
            _ => None,
        }
    }

    fn tell(&self, progress: Progress) {
        *lock(&self.progress) = progress;
        self.news.notify_all();
    }

    fn idle(&self) -> bool {
        matches!(*lock(&self.progress), Progress::Idle)
    }

    /// Decodes the file, or waits for whoever does.
    fn run(&self, path: &str) -> Decoded {
        {
            let mut progress = lock(&self.progress);
            if !matches!(*progress, Progress::Idle) {
                drop(progress);
                return self.wait(|p| match p {
                    Progress::Over(result) => Some(result.clone()),
                    _ => None,
                });
            }
            *progress = Progress::Running(None);
        }
        let _ = self.stamp.set(stamp(path));
        let result = decode::decode_live(path, |pcm| {
            self.tell(Progress::Running(Some(pcm.clone())));
        });
        self.tell(Progress::Over(result.clone()));
        result
    }

    /// Waits until the sound can be played from `start` seconds.
    fn playable(&self, start: f64) -> Decoded {
        let needed = (start * f64::from(RATE)) as usize + RATE as usize;
        self.wait(|p| match p {
            Progress::Over(result) => Some(result.clone()),
            Progress::Running(Some(pcm)) if pcm.frames() >= needed => Some(Ok(pcm.clone())),
            _ => None,
        })
    }

    fn wait<R>(&self, ready: impl Fn(&Progress) -> Option<R>) -> R {
        let mut progress = lock(&self.progress);
        loop {
            if let Some(r) = ready(&progress) {
                return r;
            }
            progress = self.news.wait(progress).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Whether the file is no longer the one that was decoded. One that cannot be read now keeps
    /// its sound.
    fn outdated(&self, path: &str) -> bool {
        self.result().is_some()
            && stamp(path).is_some_and(|now| self.stamp.get() != Some(&Some(now)))
    }
}

#[derive(Default)]
struct Cache {
    entries: HashMap<String, (Arc<Load>, u64)>, // path -> (decoding, last use)
    tick: u64,
}

impl Cache {
    fn get(&mut self, path: &str) -> Arc<Load> {
        self.tick += 1;
        let e = self.entries.entry(path.to_string()).or_default();
        e.1 = self.tick;
        e.0.clone()
    }

    /// After a decode: failures are dropped (a later try decodes again), and the least recently
    /// used sounds go while the total is over `limit` bytes. Voices playing keep their own
    /// reference.
    fn settle(&mut self, limit: usize) {
        self.entries
            .retain(|_, (load, _)| !matches!(load.result(), Some(Err(_))));
        let mut done: Vec<(u64, String, usize)> = self
            .entries
            .iter()
            .filter_map(|(path, (load, used))| {
                let bytes = load.result()?.ok()?.bytes();
                Some((*used, path.clone(), bytes))
            })
            .collect();
        done.sort_unstable();
        let mut total: usize = done.iter().map(|(_, _, bytes)| bytes).sum();
        for (_, path, bytes) in done {
            if total <= limit {
                break;
            }
            total -= bytes;
            self.entries.remove(&path);
        }
    }
}

/// The files to decode ahead of time, one after the other.
#[derive(Default)]
struct Queue {
    paths: Mutex<(VecDeque<String>, bool)>, // and whether the engine is gone
    news: Condvar,
}

impl Queue {
    fn push(&self, path: &str, first: bool) {
        let mut q = lock(&self.paths);
        if first {
            q.0.retain(|p| p != path);
            q.0.push_front(path.to_string());
        } else if !q.0.iter().any(|p| p == path) {
            q.0.push_back(path.to_string());
        }
        drop(q);
        self.news.notify_one();
    }

    fn close(&self) {
        lock(&self.paths).1 = true;
        self.news.notify_one();
    }

    fn next(&self) -> Option<String> {
        let mut q = lock(&self.paths);
        loop {
            if q.1 {
                return None;
            }
            if let Some(path) = q.0.pop_front() {
                return Some(path);
            }
            q = self.news.wait(q).unwrap_or_else(|e| e.into_inner());
        }
    }
}

// ---------- Engine ----------

enum Command {
    Configure(Box<AudioConfig>),
    Reset, // reopen everything: the Windows audio service restarted
    Quit,
}

/// Where a stream error is reported: one flag per output (by its number), then one per source.
const MIC: usize = BUSES;
const LISTEN: usize = BUSES + 1;
const APP: usize = BUSES + 2;
const FIRST_EXTRA: usize = BUSES + 3;
const FAILURES: usize = FIRST_EXTRA + MAX_EXTRA_MICS;

/// A level (0..1) that the audio threads raise and the window reads: the highest one since the
/// last read. A float that is not negative orders like its bits, which is what lets an atomic
/// keep the maximum without a lock.
#[derive(Default)]
struct Peak(AtomicU32);

impl Peak {
    /// Raises it to `level` if that is higher. A level that is not above 0 (silence, a NaN from
    /// a misbehaving device, a negative number) changes nothing: by its bits, a NaN or a -0.0
    /// would stay on top of every real level until the next read.
    fn raise(&self, level: f32) {
        if level > 0.0 {
            self.0.fetch_max(level.to_bits(), Ordering::Relaxed);
        }
    }

    /// The highest level since the last call; it starts again from 0.
    fn take(&self) -> f32 {
        f32::from_bits(self.0.swap(0, Ordering::Relaxed))
    }

    /// The same, without starting again.
    #[cfg(test)]
    fn peek(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
}

#[derive(Clone)]
struct Shared {
    mixer: Arc<Mutex<Mixer>>,
    levels: Arc<[Peak; BUSES]>,  // what left each output since last read
    filter_live: Arc<AtomicU32>, // 0 not loaded, 1 idle, else the microphone's rate
    status: Arc<Mutex<Status>>,
    failed: [Arc<AtomicBool>; FAILURES], // each output's, each source's
    mic: Arc<Fan>,
    mic_level: Arc<Peak>, // the main microphone's level since last read
    extras: [Arc<Fan>; MAX_EXTRA_MICS], // the added microphones
    extra_levels: Arc<[Peak; MAX_EXTRA_MICS]>, // each one's level since last read
    sounds_level: Arc<Peak>, // the sounds' level since last read
    app: Arc<Fan>,        // the captured application, mixed down like your voice
    app_level: Arc<Peak>, // its level since last read
    listen: Arc<Fan>,     // what the others receive, recorded back for your headphones
    history: Arc<Mutex<VecDeque<f32>>>, // the captured application's last seconds, stereo
    events: Events,
}

impl Shared {
    fn new(events: Events) -> Shared {
        Shared {
            mixer: Arc::default(),
            levels: Arc::default(),
            filter_live: Arc::default(),
            status: Arc::default(),
            failed: Default::default(),
            mic: Arc::new(Fan::new(MIC_TARGET)),
            mic_level: Arc::default(),
            // With the filter they are read in bursts of 10 ms, like the application: same margin.
            extras: std::array::from_fn(|_| Arc::new(Fan::new(APP_TARGET))),
            extra_levels: Arc::default(),
            sounds_level: Arc::default(),
            app: Arc::new(Fan::new(APP_TARGET)),
            app_level: Arc::default(),
            listen: Arc::new(Fan::new(APP_TARGET)),
            history: Arc::default(),
            events,
        }
    }

    fn set_running(&self, bus: usize, running: bool) {
        lock(&self.mixer).set_running(bus, running);
    }

    fn error(&self, message: String) {
        (self.events)(Event::Error(message));
    }
}

pub struct Engine {
    shared: Shared,
    cache: Mutex<Cache>,
    commands: Sender<Command>,
    ahead: Arc<Queue>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Engine {
    #[cfg(windows)]
    pub fn new(events: Events) -> Arc<Engine> {
        Engine::with(events, system::Windows::new)
    }

    fn with<S: System>(events: Events, system: impl FnOnce() -> S + Send + 'static) -> Arc<Engine> {
        let shared = Shared::new(events);
        let (commands, rx) = mpsc::channel();
        let audio = shared.clone();
        let thread = thread::Builder::new()
            .name("audio".into())
            .spawn(move || control(&rx, &audio, &mut system(), PACE))
            .expect("thread audio");
        let ahead = Arc::new(Queue::default());
        let engine = Arc::new(Engine {
            shared,
            cache: Mutex::default(),
            commands,
            ahead: ahead.clone(),
            thread: Mutex::new(Some(thread)),
        });
        // Decodes ahead of time, one file after the other.
        let weak = Arc::downgrade(&engine);
        thread::Builder::new()
            .name("préchargement".into())
            .spawn(move || {
                while let Some(path) = ahead.next() {
                    let Some(engine) = weak.upgrade() else { break };
                    engine.refresh(&path);
                }
            })
            .expect("thread préchargement");
        engine
    }

    fn mixer(&self) -> MutexGuard<'_, Mixer> {
        lock(&self.shared.mixer)
    }

    pub fn configure(&self, config: AudioConfig) {
        let _ = self.commands.send(Command::Configure(Box::new(config)));
    }

    pub fn reset(&self) {
        let _ = self.commands.send(Command::Reset);
    }

    pub fn status(&self) -> Status {
        let mut s = lock(&self.shared.status).clone();
        s.running = self.mixer().running;
        s
    }

    pub fn shutdown(&self) {
        let _ = self.commands.send(Command::Quit);
        if let Some(t) = lock(&self.thread).take() {
            let _ = t.join();
        }
    }

    // ---------- Voices ----------

    /// Starts a voice once its file can be played: a long one while the rest is being decoded.
    /// Reports Event::Started or Event::Error.
    pub fn play(self: &Arc<Self>, req: PlayRequest) {
        let id = self.mixer().prepare(&req.sound_id, req.local);
        let load = lock(&self.cache).get(&req.path);
        if let Some(result) = load.result() {
            // Played as it was, without waiting for the disk; the next time, as it is now.
            self.ahead.push(&req.path, false);
            self.start(&req, result, id);
            return;
        }
        let engine = self.clone();
        thread::spawn(move || {
            if load.idle() {
                let (engine, load, path) = (engine.clone(), load.clone(), req.path.clone());
                thread::spawn(move || engine.decode(&path, &load));
            }
            let ready = load.playable(req.start);
            let growing = matches!(&ready, Ok(pcm) if !pcm.complete());
            if !engine.start(&req, ready, id) || !growing {
                return;
            }
            match engine.decode(&req.path, &load) {
                Ok(pcm) => (engine.shared.events)(Event::Length {
                    sound_id: req.sound_id,
                    duration: pcm.duration(),
                }),
                Err(e) => engine
                    .shared
                    .error(format!("Lecture interrompue de « {} » : {e}", req.title)),
            }
        });
    }

    fn decode(&self, path: &str, load: &Load) -> Decoded {
        let result = load.run(path);
        lock(&self.cache).settle(CACHE_LIMIT_BYTES);
        result
    }

    /// Decodes a file that is not, or that changed since.
    fn refresh(&self, path: &str) {
        let mut load = lock(&self.cache).get(path);
        if load.outdated(path) {
            let mut cache = lock(&self.cache);
            cache.entries.remove(path);
            load = cache.get(path);
        }
        let _ = self.decode(path, &load);
    }

    fn start(&self, req: &PlayRequest, decoded: Decoded, id: u64) -> bool {
        if decoded.is_err() && !self.mixer().take_pending(id) {
            return false; // stopped while the file was decoding
        }
        let started = decoded.and_then(|pcm| {
            let duration = pcm.complete().then(|| pcm.duration());
            let (id, retired) = {
                let mut m = self.mixer();
                let id = m.start(
                    &req.sound_id,
                    &req.title,
                    pcm,
                    req.volume,
                    req.rate,
                    Some(id),
                );
                if let Ok(Some(id)) = id {
                    m.trim(id, req.start, req.end);
                    m.set_fades(id, req.fade_in, req.fade_out);
                    if req.local {
                        m.make_local(id);
                    }
                }
                (id, m.take_retired())
            };
            drop(retired); // unlocked: see Mixer::take_retired
            Ok(id?.map(|_| duration))
        });
        match started {
            Ok(Some(duration)) => {
                (self.shared.events)(Event::Started {
                    sound_id: req.sound_id.clone(),
                    duration,
                    local: req.local,
                });
                true
            }
            Ok(None) => false,
            Err(e) => {
                crate::journal::note(format!("lecture impossible : {e}"));
                self.shared
                    .error(format!("Lecture impossible de « {} » : {e}", req.title));
                false
            }
        }
    }

    /// The shape of a sound and its length in seconds, for the editor to draw: decoded in the
    /// background, then `done` is called.
    pub fn waveform(
        self: &Arc<Self>,
        path: &str,
        done: impl FnOnce() + Send + 'static,
    ) -> Receiver<Result<(Vec<f32>, f64), String>> {
        const BARS: usize = 150;
        let (tx, rx) = mpsc::channel();
        let (engine, path) = (self.clone(), path.to_string());
        let cell = lock(&self.cache).get(&path);
        thread::spawn(move || {
            let shape = engine
                .decode(&path, &cell)
                .map(|pcm| (pcm.peaks(BARS), pcm.duration()));
            let _ = tx.send(shape);
            done();
        });
        rx
    }

    /// Stops the auditions of a sound, which only you hear.
    pub fn stop_local(&self, sound_id: &str) {
        self.mixer().stop_local(sound_id);
    }

    /// Decodes in the background so the first play starts at once.
    pub fn preload(&self, path: &str) {
        self.ahead.push(path, false);
    }

    /// The same, before all the others: this sound is about to be played.
    pub fn preload_first(&self, path: &str) {
        self.ahead.push(path, true);
    }

    pub fn forget(&self, path: &str) {
        lock(&self.cache).entries.remove(path);
    }

    pub fn voices(&self) -> Vec<VoiceInfo> {
        let (voices, retired) = {
            let mut m = self.mixer();
            (m.voices(), m.take_retired())
        };
        drop(retired); // unlocked: see Mixer::take_retired
        voices
    }

    /// The sounds that play, and those asked for that are still being read.
    pub fn active(&self) -> Vec<Active> {
        self.mixer().active()
    }

    pub fn stop(&self, id: u64) {
        self.mixer().stop(id);
    }

    /// "Stop everything", asked by the user: the sounds go down over a third of a second.
    pub fn stop_all(&self) {
        self.mixer().fade_out_all(STOP_FADE);
    }

    pub fn set_paused(&self, id: u64, paused: bool) {
        self.mixer().set_paused(id, paused);
    }

    pub fn toggle_pause_all(&self) {
        self.mixer().toggle_pause_all();
    }

    pub fn seek(&self, id: u64, seconds: f64) {
        self.mixer().seek(id, seconds);
    }

    pub fn set_volume(&self, id: u64, volume: f32) {
        self.mixer().set_volume(id, volume);
    }

    pub fn nudge_volumes(&self, delta: f32) {
        self.mixer().nudge_volumes(delta);
    }

    pub fn set_rate(&self, id: u64, rate: f32) {
        self.mixer().set_rate(id, rate);
    }

    pub fn set_sound_volume(&self, sound_id: &str, volume: f32) {
        self.mixer().set_sound_volume(sound_id, volume);
    }

    pub fn set_sound_rate(&self, sound_id: &str, rate: f32) {
        self.mixer().set_sound_rate(sound_id, rate);
    }

    pub fn set_loop(&self, id: u64, looping: bool) {
        self.mixer().set_loop(id, looping);
    }

    pub fn set_normalize(&self, on: bool) {
        self.mixer().normalize = on;
    }

    pub fn set_max_voices(&self, n: usize) {
        self.mixer().max_voices = n;
    }

    /// The main microphone's level (0..1) since the last call.
    pub fn take_mic_level(&self) -> f32 {
        self.shared.mic_level.take()
    }

    /// Each added microphone's level (0..1) since the last call.
    pub fn take_extra_levels(&self) -> [f32; MAX_EXTRA_MICS] {
        std::array::from_fn(|i| self.shared.extra_levels[i].take())
    }

    pub fn set_voice_options(&self, denoise: Option<u8>, ducking: bool) {
        let mut m = self.mixer();
        (m.denoise, m.strength) = (denoise.is_some(), denoise.unwrap_or(2));
        m.ducking = ducking;
    }

    pub fn set_voice_effect(&self, effect: Option<(VoiceEffect, u8)>) {
        self.mixer().effect = effect;
    }

    /// A short sound in your headphones only, to confirm a hotkey.
    pub fn chime(&self, rising: bool) {
        self.mixer().ring_chime(rising);
    }

    /// Every volume and route at once (see `Levels`).
    pub fn set_levels(&self, levels: Levels) {
        self.mixer().set_levels(levels);
    }

    pub fn set_output_muted(&self, bus: usize, muted: bool) {
        self.mixer().bus_muted[bus] = muted;
    }

    /// Whether an output is open and not muted.
    pub fn sends(&self, bus: usize) -> bool {
        let m = self.mixer();
        m.running[bus] && !m.bus_muted[bus]
    }

    pub fn output_muted(&self) -> [bool; BUSES] {
        self.mixer().bus_muted
    }

    /// Hears a source alone in the headphones (see `Mixer::solo`).
    pub fn set_solo(&self, strip: usize, on: bool) {
        self.mixer().solo[strip] = on;
    }

    pub fn solo(&self) -> [bool; super::mixer::STRIPS] {
        self.mixer().solo
    }

    /// The sounds' level (0..1) since the last call.
    pub fn take_sounds_level(&self) -> f32 {
        self.shared.sounds_level.take()
    }

    /// The captured application's level (0..1) since the last call.
    pub fn take_app_level(&self) -> f32 {
        self.shared.app_level.take()
    }

    /// The last seconds of the captured application, 48 kHz stereo; empty when none is.
    pub fn app_history(&self) -> Vec<f32> {
        lock(&self.shared.history).iter().copied().collect()
    }

    /// Peak level (0..1) that left the output since the last call.
    pub fn take_level(&self, bus: usize) -> f32 {
        self.shared.levels[bus].take()
    }

    pub fn filter_live(&self) -> FilterLive {
        match self.shared.filter_live.load(Ordering::Relaxed) {
            0 => FilterLive::NoMap,
            1 => FilterLive::Idle,
            rate => FilterLive::Live(rate),
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.ahead.close();
    }
}
