// The audio engine: decoding cache, the outputs (two, and up to two more), the microphone,
// another application's sound, and the filter feed.
// cpal streams cannot leave the thread that made them, so one "audio" thread owns them all;
// the rest of the app talks to it through a channel and to the voices through the mixer.
// This file keeps the types the app sees, the cache, and `Engine` with what it shares with that
// thread. `devices.rs` is the thread itself, `dsp.rs` what an output does to the sound,
// `mic.rs` your voice and the captured application, `filter_feed.rs` the feed of the filter.

use std::collections::{HashMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, SampleFormat, StreamConfig};
use nnnoiseless::DenoiseState;

use crate::model::{
    Cable, Device, FIRST_ADDED, FilterLive, MAX_EXTRA_MICS, MAX_OUTPUTS, Routes, Sends,
    is_cable_capture, resolve_device,
};

use super::decode::{self, Pcm, RATE};
use super::loopback;
use super::mixer::{BUSES, CABLE, MONITOR, Mixer, STOP_FADE, Targets, VoiceInfo};
use super::ring::{self, Ring};

mod devices;
mod dsp;
mod filter_feed;
mod mic;
use devices::*;
use dsp::*;
use filter_feed::*;
use mic::*;

#[cfg(test)]
mod tests;

const CACHE_LIMIT_BYTES: usize = 768 * 1024 * 1024; // decoded PCM is large: ~11 MB per minute
const LIMIT: f32 = 0.708; // safety limiter threshold, -3 dBFS
const POLL: Duration = Duration::from_secs(2); // device list check
const FILTER_BLOCK: usize = 480; // 10 ms at 48 kHz
const HISTORY_S: usize = 15; // of the captured application, kept in case you want it
const HISTORY: usize = HISTORY_S * RATE as usize * 2; // stereo samples

pub enum Event {
    Started {
        sound_id: String,
        duration: f64,
        local: bool,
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

type Decoded = Arc<OnceLock<Result<Arc<Pcm>, String>>>;

#[derive(Default)]
struct Cache {
    entries: HashMap<String, (Decoded, u64)>, // path -> (result, last use)
    tick: u64,
}

impl Cache {
    fn get(&mut self, path: &str) -> Decoded {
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
            .retain(|_, (cell, _)| !matches!(cell.get(), Some(Err(_))));
        let size = |cell: &Decoded| match cell.get() {
            Some(Ok(p)) => p.bytes(),
            _ => 0, // still decoding
        };
        let mut total: usize = self.entries.values().map(|(c, _)| size(c)).sum();
        let mut by_age: Vec<(u64, String)> = self
            .entries
            .iter()
            .filter(|(_, (c, _))| size(c) > 0)
            .map(|(k, (_, t))| (*t, k.clone()))
            .collect();
        by_age.sort();
        for (_, path) in by_age {
            if total <= limit {
                break;
            }
            total -= size(&self.entries[&path].0);
            self.entries.remove(&path);
        }
    }
}

// ---------- Engine ----------

enum Command {
    Configure(Box<AudioConfig>),
    Reset, // reopen everything: the Windows audio service restarted
    Quit,
}

/// Where a stream error is reported: one flag per output (by its number), then the inputs.
const MIC_FAILED: usize = BUSES;
const APP_FAILED: usize = BUSES + 1;
const FAILURES: usize = BUSES + 2;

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
    failed: [Arc<AtomicBool>; FAILURES], // each output's, the microphones', the application's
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
    preload: Sender<String>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Engine {
    pub fn new(events: Events) -> Arc<Engine> {
        let shared = Shared::new(events);
        let (commands, rx) = mpsc::channel();
        let audio = shared.clone();
        let thread = thread::Builder::new()
            .name("audio".into())
            .spawn(move || run(rx, audio))
            .expect("thread audio");
        let (preload, preload_rx) = mpsc::channel::<String>();
        let engine = Arc::new(Engine {
            shared,
            cache: Mutex::default(),
            commands,
            preload,
            thread: Mutex::new(Some(thread)),
        });
        // Decodes ahead of time, one file after the other.
        let weak = Arc::downgrade(&engine);
        thread::Builder::new()
            .name("préchargement".into())
            .spawn(move || {
                while let Ok(path) = preload_rx.recv() {
                    let Some(engine) = weak.upgrade() else { break };
                    let cell = lock(&engine.cache).get(&path);
                    let _ = engine.decode(&path, &cell);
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

    /// Starts a voice once the file is decoded. Reports Event::Started or Event::Error.
    pub fn play(self: &Arc<Self>, req: PlayRequest) {
        let generation = self.mixer().generation;
        let cell = lock(&self.cache).get(&req.path);
        if let Some(result) = cell.get() {
            self.start(req, result.clone(), generation);
            return;
        }
        let engine = self.clone();
        thread::spawn(move || {
            let result = engine.decode(&req.path, &cell);
            engine.start(req, result, generation);
        });
    }

    fn decode(&self, path: &str, cell: &Decoded) -> Result<Arc<Pcm>, String> {
        let result = cell
            .get_or_init(|| decode::decode(path).map(Arc::new))
            .clone();
        lock(&self.cache).settle(CACHE_LIMIT_BYTES);
        result
    }

    fn start(&self, req: PlayRequest, decoded: Result<Arc<Pcm>, String>, generation: u64) {
        let started = decoded.and_then(|pcm| {
            let duration = pcm.duration();
            let (id, retired) = {
                let mut m = self.mixer();
                let id = m.start(
                    &req.sound_id,
                    &req.title,
                    pcm,
                    req.volume,
                    req.rate,
                    generation,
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
            Ok(Some(duration)) => (self.shared.events)(Event::Started {
                sound_id: req.sound_id,
                duration,
                local: req.local,
            }),
            Ok(None) => {} // "stop all" while the file was decoding
            Err(e) => self
                .shared
                .error(format!("Lecture impossible de « {} » : {e}", req.title)),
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
        let _ = self.preload.send(path.to_string());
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

    pub fn set_loop(&self, id: u64, looping: bool) {
        self.mixer().set_loop(id, looping);
    }

    pub fn set_normalize(&self, on: bool) {
        self.mixer().normalize = on;
    }

    pub fn set_max_voices(&self, n: usize) {
        self.mixer().max_voices = n;
    }

    pub fn set_bus_volume(&self, bus: usize, volume: f32) {
        self.mixer().master[bus] = volume;
    }

    pub fn set_mic_volume(&self, volume: f32) {
        self.mixer().mic_volume = volume;
    }

    /// The volume of each added microphone, 0 for a muted one.
    pub fn set_extra_volumes(&self, volumes: &[f32]) {
        let mut m = self.mixer();
        for (slot, v) in m.extra_volume.iter_mut().zip(volumes) {
            *slot = *v;
        }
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

    /// A short sound in your headphones only, to confirm a hotkey.
    pub fn chime(&self, rising: bool) {
        self.mixer().ring_chime(rising);
    }

    /// The application's volume, 0 when it is muted.
    pub fn set_app_volume(&self, volume: f32) {
        self.mixer().app_volume = volume;
    }

    /// Where each source goes.
    pub fn set_routes(&self, routes: Routes) {
        self.mixer().routes = routes;
    }

    /// Each output as a whole: its volume, and whether it is muted.
    pub fn set_output_volumes(&self, volumes: [f32; BUSES]) {
        self.mixer().bus_volume = volumes;
    }

    pub fn set_output_muted(&self, bus: usize, muted: bool) {
        self.mixer().bus_muted[bus] = muted;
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
