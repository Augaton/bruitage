// The audio engine: decoding cache, the two outputs, the microphone, another application's sound,
// and the filter feed.
// cpal streams cannot leave the thread that made them, so one "audio" thread owns them all;
// the rest of the app talks to it through a channel and to the voices through the mixer.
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

use super::decode::{self, Pcm, RATE};
use super::loopback;
use super::mixer::{BUSES, CABLE, MONITOR, Mixer, STOP_FADE, Targets, VoiceInfo};
use super::ring::{self, Ring};
use crate::model::{
    Cable, Device, FIRST_ADDED, FilterLive, MAX_EXTRA_MICS, MAX_OUTPUTS, Routes, Sends,
    is_cable_capture, resolve_device,
};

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
    /// used sounds go while the total is too large. Voices playing keep their own reference.
    fn settle(&mut self) {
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
            if total <= CACHE_LIMIT_BYTES {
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
        lock(&self.cache).settle();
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

// ---------- Audio thread ----------

#[derive(Clone, Default, PartialEq)]
struct Lists {
    outputs: Vec<String>,
    inputs: Vec<String>,
    default_out: String,
    default_in: String,
    cables_in: Vec<String>, // the capture sides of virtual cables, kept out of `inputs`
}

fn device_name(d: &cpal::Device) -> Option<String> {
    d.description().ok().map(|x| x.name().to_string())
}

fn device_lists(host: &cpal::Host) -> Lists {
    let names = |devices: Option<Vec<cpal::Device>>| {
        devices
            .unwrap_or_default()
            .iter()
            .filter_map(device_name)
            .collect::<Vec<_>>()
    };
    let (cables_in, inputs) = names(host.input_devices().ok().map(Iterator::collect))
        .into_iter()
        .partition(|n| is_cable_capture(n));
    Lists {
        outputs: names(host.output_devices().ok().map(Iterator::collect)),
        inputs,
        cables_in,
        default_out: host
            .default_output_device()
            .as_ref()
            .and_then(device_name)
            .unwrap_or_default(),
        default_in: host
            .default_input_device()
            .as_ref()
            .and_then(device_name)
            .unwrap_or_default(),
    }
}

#[derive(Clone, PartialEq, Debug)]
enum CableTarget {
    Off,
    Filter,
    Device(String),
}

// Held for as long as the cable output runs: dropping it stops it.
#[allow(dead_code)]
enum CableOut {
    Stream(cpal::Stream),
    Filter(FilterFeed),
}

#[derive(Default)]
struct Outputs {
    monitor: Option<String>, // device asked for, open or not
    monitor_stream: Option<cpal::Stream>,
    cable: Option<CableTarget>,
    cable_out: Option<CableOut>,
    added: [Option<String>; MAX_OUTPUTS], // the outputs added beside them: device asked for
    added_streams: [Option<cpal::Stream>; MAX_OUTPUTS],
    mic: Option<(String, Option<u8>)>, // device, noise suppression
    listen: Option<String>,            // the device recorded back
    listen_stream: Option<cpal::Stream>,
    mic_stream: Option<cpal::Stream>,
    extras: [Option<(String, Option<u8>)>; MAX_EXTRA_MICS], // opened beside it, and their noise reduction
    extra_streams: [Option<cpal::Stream>; MAX_EXTRA_MICS],
    app: Option<(String, u32)>, // exe, process id (0: not running), captured or not
    app_capture: Option<loopback::Capture>,
}

/// The running process of the application asked for, 0 if there is none. The one already held
/// is kept as long as it runs.
fn app_process(
    config: Option<&AudioConfig>,
    held: Option<&(String, u32)>,
) -> Option<(String, u32)> {
    let exe = config?.app.as_ref()?;
    if let Some((e, pid)) = held
        && e == exe
        && *pid != 0
        && loopback::is_running(exe, *pid)
    {
        return Some((exe.clone(), *pid));
    }
    // Not before it plays: of two copies of a program, the silent one would be kept. Never the
    // one that started this app: its tree holds this app's own sound.
    let pid = loopback::playing(&loopback::list(), exe).unwrap_or(0);
    Some((exe.clone(), pid))
}

fn run(rx: Receiver<Command>, sh: Shared) {
    let host = cpal::default_host();
    let mut out = Outputs::default();
    let mut config: Option<AudioConfig> = None;
    let mut known = Lists::default();
    loop {
        let command = rx.recv_timeout(POLL);
        let lists = device_lists(&host);
        match command {
            Ok(Command::Configure(c)) => config = Some(*c),
            Ok(Command::Reset) => {
                out = Outputs::default();
                for bus in 0..BUSES {
                    sh.set_running(bus, false);
                }
            }
            Ok(Command::Quit) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                // A stream that failed (device unplugged...) is rebuilt; so is anything whose
                // device came, went, or became the Windows default.
                let failed: Vec<bool> = sh
                    .failed
                    .iter()
                    .map(|f| f.swap(false, Ordering::Relaxed))
                    .collect();
                if failed[MONITOR] {
                    out.monitor = None;
                }
                if failed[CABLE] {
                    out.cable = None;
                }
                for (i, added) in out.added.iter_mut().enumerate() {
                    if failed[FIRST_ADDED + i] {
                        *added = None;
                    }
                }
                if failed[MIC_FAILED] {
                    out.listen = None;
                    out.mic = None;
                    out.extras = Default::default();
                    out.extra_streams = Default::default();
                    sh.extras.iter().for_each(|p| p.reset(false));
                }
                if failed[APP_FAILED] {
                    out.app = None;
                }
                // The application closed, or was started again.
                let app_moved = config.as_ref().is_some_and(|c| {
                    c.app.is_some() && sends_to_a_running_output(&sh, c.routes.app)
                }) && app_process(config.as_ref(), out.app.as_ref()) != out.app;
                if lists == known && !failed.contains(&true) && !app_moved {
                    continue;
                }
            }
        }
        known = lists;
        if let Some(c) = &config {
            apply(&host, c, &known, &mut out, &sh);
        }
        let status = Status {
            outputs: known.outputs.clone(),
            default_output: known.default_out.clone(),
            inputs: known.inputs.clone(),
            running: [false; BUSES],
            mic: out.mic_stream.is_some(),
            app: out.app_capture.is_some(),
            extra_choices: config.as_ref().map_or_else(Vec::new, |c| {
                extra_candidates(c, &known, filter_mode(&out), main_mic(&out))
            }),
        };
        *lock(&sh.status) = status;
        (sh.events)(Event::Changed);
    }
    drop(out);
    for bus in 0..BUSES {
        sh.set_running(bus, false);
    }
}

/// Whether a source sent to `sends` reaches an output that is open now.
fn sends_to_a_running_output(sh: &Shared, sends: Sends) -> bool {
    let running = lock(&sh.mixer).running;
    (0..BUSES).any(|bus| sends.has(bus) && running[bus])
}

/// The outputs to add beside the headphones and the others: those chosen and available, each
/// once and never one already used (the same device twice would play everything twice).
fn added_outputs(
    c: &AudioConfig,
    l: &Lists,
    monitor: &str,
    cable: &CableTarget,
) -> [Option<String>; MAX_OUTPUTS] {
    let mut used = vec![monitor.to_string()];
    if let CableTarget::Device(name) = cable {
        used.push(name.clone());
    }
    let mut outputs: [Option<String>; MAX_OUTPUTS] = Default::default();
    for (slot, device) in outputs.iter_mut().zip(&c.outputs) {
        let Some(name) = device
            .as_ref()
            .and_then(|d| resolve_device(&l.outputs, d))
            .filter(|n| !n.is_empty() && !used.contains(n))
        else {
            continue;
        };
        used.push(name.clone());
        *slot = Some(name);
    }
    outputs
}

fn apply(host: &cpal::Host, c: &AudioConfig, l: &Lists, out: &mut Outputs, sh: &Shared) {
    // Monitor: the saved device, else the Windows default.
    let monitor = resolve_device(&l.outputs, &c.monitor)
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| l.default_out.clone());
    if out.monitor.as_ref() != Some(&monitor) {
        out.monitor_stream = None;
        sh.set_running(MONITOR, false);
        match open_output(host, &monitor, MONITOR, sh) {
            Ok(s) => {
                out.monitor_stream = Some(s);
                sh.set_running(MONITOR, true);
            }
            Err(e) => sh.error(format!("Sortie casque inaccessible : {e}")),
        }
        out.monitor = Some(monitor.clone());
    }

    let cable = match &c.cable {
        Cable::Filter => CableTarget::Filter,
        Cable::Device(d) => resolve_device(&l.outputs, d)
            .filter(|n| !n.is_empty())
            .map_or(CableTarget::Off, CableTarget::Device),
        Cable::Off | Cable::Unset => CableTarget::Off,
    };
    if out.cable.as_ref() != Some(&cable) {
        out.mic_stream = None;
        out.mic = None;
        out.cable_out = None;
        sh.set_running(CABLE, false);
        match &cable {
            CableTarget::Off => {}
            CableTarget::Filter => {
                out.cable_out = Some(CableOut::Filter(FilterFeed::start(sh)));
                sh.set_running(CABLE, true);
            }
            CableTarget::Device(name) => match open_output(host, name, CABLE, sh) {
                Ok(s) => {
                    out.cable_out = Some(CableOut::Stream(s));
                    sh.set_running(CABLE, true);
                }
                Err(e) => sh.error(format!("Envoi aux autres impossible : {e}")),
            },
        }
        out.cable = Some(cable.clone());
    }

    // The outputs added beside them: a stream, speakers.
    let added = added_outputs(c, l, &monitor, &cable);
    for (i, name) in added.into_iter().enumerate() {
        if out.added[i] == name {
            continue;
        }
        let bus = FIRST_ADDED + i;
        out.added_streams[i] = None;
        sh.set_running(bus, false);
        if let Some(n) = &name {
            match open_output(host, n, bus, sh) {
                Ok(s) => {
                    out.added_streams[i] = Some(s);
                    sh.set_running(bus, true);
                }
                Err(e) => sh.error(format!("Sortie {} inaccessible : {e}", i + 3)),
            }
        }
        out.added[i] = name;
    }

    // What is captured is opened only while it goes to an output that runs, so that Windows does
    // not show the microphone in use for nothing.
    let goes = |sends: Sends| sends_to_a_running_output(sh, sends);

    // Your voice joins the sounds. With the filter it already is the real microphone: capturing
    // it would loop the sounds.
    let mic = (c.mic_enabled && !filter_mode(out) && goes(c.routes.voice)).then(|| {
        let name = resolve_device(&l.inputs, &c.mic)
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| l.default_in.clone());
        (name, c.noise_suppression)
    });
    if out.mic != mic {
        out.mic_stream = None;
        sh.mic.reset(false);
        if let Some((name, ns)) = &mic {
            match open_mic(host, name, *ns, &sh.mic, sh) {
                Ok(s) => {
                    out.mic_stream = Some(s);
                    sh.mic.reset(true);
                }
                Err(e) => sh.error(format!("Micro inaccessible : {e}")),
            }
        }
        out.mic = mic;
    }

    // Other microphones, mixed in beside it, as long as there is somewhere to send them.
    let mut wanted = extra_inputs(c, l, filter_mode(out), main_mic(out));
    for (input, sends) in wanted.iter_mut().zip(c.routes.extras) {
        if !goes(sends) {
            *input = None;
        }
    }
    for (i, input) in wanted.into_iter().enumerate() {
        if out.extras[i] == input {
            continue;
        }
        out.extra_streams[i] = None;
        sh.extras[i].reset(false);
        if let Some((n, noise)) = &input {
            match open_mic(host, n, *noise, &sh.extras[i], sh) {
                Ok(s) => {
                    out.extra_streams[i] = Some(s);
                    sh.extras[i].reset(true);
                }
                Err(e) => sh.error(format!("Micro « {n} » inaccessible : {e}")),
            }
        }
        out.extras[i] = input;
    }

    // What the others receive is what an application recording the microphone gets: with the
    // filter that microphone, with a virtual cable its other end.
    let listen = c
        .listen
        .then(|| match (&out.cable_out, &out.cable) {
            (Some(CableOut::Filter(_)), _) => Some(filtered_mic(&c.filtered, l)),
            (Some(CableOut::Stream(_)), Some(CableTarget::Device(name))) => {
                Some(other_end(name, &l.cables_in))
            }
            _ => None,
        })
        .flatten()
        .filter(|name| !name.is_empty());
    if out.listen != listen {
        out.listen_stream = None;
        sh.listen.reset(false);
        if let Some(name) = &listen {
            match open_mic(host, name, None, &sh.listen, sh) {
                Ok(s) => {
                    out.listen_stream = Some(s);
                    sh.listen.reset(true);
                }
                Err(e) => sh.error(format!("Impossible de t’écouter : {e}")),
            }
        }
        out.listen = listen;
    }

    // Only while it has somewhere to go.
    let app = app_process(Some(c), out.app.as_ref()).filter(|_| goes(c.routes.app));
    if out.app != app {
        out.app_capture = None;
        sh.app.reset(false);
        // Never two applications in the same clip, and nothing held once it stops.
        *lock(&sh.history) = VecDeque::new();
        if let Some((exe, pid)) = app.as_ref().filter(|(_, pid)| *pid != 0) {
            // Already 48 kHz stereo: only the mixing down of MicInput is used.
            let mut input = MicInput::new(RATE, 2, None, sh.app.clone());
            let history = sh.history.clone();
            let mut last = Instant::now();
            let push = move |data: &[f32]| {
                let now = Instant::now();
                {
                    let mut h = lock(&history);
                    let silence = silence_in(now - last, data.len());
                    if silence > 0 && !h.is_empty() {
                        remember(&mut h, &vec![0.0; silence], HISTORY);
                    }
                    remember(&mut h, data, HISTORY);
                }
                last = now;
                input.push(data);
            };
            match loopback::start(*pid, push, sh.failed[APP_FAILED].clone()) {
                Ok(capture) => {
                    out.app_capture = Some(capture);
                    sh.app.reset(true);
                }
                Err(e) => sh.error(format!(
                    "Impossible de capter le son de {} : {e}",
                    loopback::label(exe)
                )),
            }
        }
        out.app = app;
    }
}

fn filter_mode(out: &Outputs) -> bool {
    out.cable == Some(CableTarget::Filter)
}

/// The main microphone, when this app captures it (a virtual cable, voice mixed in).
fn main_mic(out: &Outputs) -> Option<&str> {
    out.mic.as_ref().map(|(name, _)| name.as_str())
}

/// The microphones that can be added: not the main one (captured already), and, with the
/// filter, not one that has it: its sound goes through the cable, capturing it would loop.
fn extra_candidates(
    c: &AudioConfig,
    l: &Lists,
    filter_mode: bool,
    main: Option<&str>,
) -> Vec<String> {
    l.inputs
        .iter()
        .filter(|n| Some(n.as_str()) != main && !(filter_mode && c.filtered.contains(n)))
        .cloned()
        .collect()
}

/// The added microphones to open, slot by slot, with their noise reduction: those chosen and
/// available, each once.
fn extra_inputs(
    c: &AudioConfig,
    l: &Lists,
    filter_mode: bool,
    main: Option<&str>,
) -> [Option<(String, Option<u8>)>; MAX_EXTRA_MICS] {
    let candidates = extra_candidates(c, l, filter_mode, main);
    let mut inputs: [Option<(String, Option<u8>)>; MAX_EXTRA_MICS] = Default::default();
    for (i, extra) in c.extra_mics.iter().take(MAX_EXTRA_MICS).enumerate() {
        let Some(name) = resolve_device(&candidates, &extra.device).filter(|n| !n.is_empty())
        else {
            continue;
        };
        if !inputs.iter().flatten().any(|(n, _)| *n == name) {
            inputs[i] = Some((name, extra.noise));
        }
    }
    inputs
}

/// The microphone to listen back with the filter: Windows' default one if it has the filter,
/// else the first that has it.
fn filtered_mic(filtered: &[String], l: &Lists) -> String {
    if filtered.contains(&l.default_in) {
        return l.default_in.clone();
    }
    filtered
        .iter()
        .find(|n| l.inputs.contains(n))
        .unwrap_or(&l.default_in)
        .clone()
}

/// The capture side of the virtual cable `output`: the one of the same driver, named in the
/// last parentheses ("CABLE Input (VB-Audio Virtual Cable)"), else any.
fn other_end(output: &str, captures: &[String]) -> String {
    let driver = output.rfind('(').map_or(output, |i| &output[i..]);
    captures
        .iter()
        .find(|n| n.ends_with(driver))
        .or_else(|| captures.first())
        .cloned()
        .unwrap_or_default()
}

fn find_device(
    devices: Result<impl Iterator<Item = cpal::Device>, cpal::Error>,
    name: &str,
) -> Result<cpal::Device, String> {
    if name.is_empty() {
        return Err("aucun périphérique".into());
    }
    devices
        .map_err(|e| e.to_string())?
        .find(|d| device_name(d).as_deref() == Some(name))
        .ok_or_else(|| format!("« {name} » introuvable"))
}

fn open_output(
    host: &cpal::Host,
    name: &str,
    bus: usize,
    sh: &Shared,
) -> Result<cpal::Stream, String> {
    let device = find_device(host.output_devices(), name)?;
    let make = |config: StreamConfig| {
        let mut dsp = BusDsp::new(bus, config.sample_rate, sh, true);
        let channels = usize::from(config.channels);
        let failed = sh.failed[bus].clone();
        device.build_output_stream::<f32, _, _>(
            config,
            {
                let failed = failed.clone();
                // A panic would silently kill the output: silence instead, and the stream is rebuilt.
                move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                    if catch_unwind(AssertUnwindSafe(|| dsp.render(data, channels))).is_err() {
                        data.fill(0.0);
                        failed.store(true, Ordering::Relaxed);
                    }
                }
            },
            move |err| {
                eprintln!("[audio] sortie {bus} : {err}");
                failed.store(true, Ordering::Relaxed);
            },
            None,
        )
    };
    // Windows converts 48 kHz stereo to whatever the device runs at; the device's own format
    // is the fallback.
    let stream = make(StreamConfig {
        channels: 2,
        sample_rate: RATE,
        buffer_size: BufferSize::Default,
    })
    .or_else(|_| {
        let d = device.default_output_config()?;
        make(StreamConfig {
            channels: d.channels(),
            sample_rate: d.sample_rate(),
            buffer_size: BufferSize::Default,
        })
    })
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}

fn open_mic(
    host: &cpal::Host,
    name: &str,
    noise_suppression: Option<u8>,
    fan: &Arc<Fan>,
    sh: &Shared,
) -> Result<cpal::Stream, String> {
    let device = find_device(host.input_devices(), name)?;
    let config = device.default_input_config().map_err(|e| e.to_string())?;
    let channels = usize::from(config.channels());
    let mut mic = MicInput::new(
        config.sample_rate(),
        channels,
        noise_suppression,
        fan.clone(),
    );
    let failed = sh.failed[MIC_FAILED].clone();
    let on_error = move |err| {
        eprintln!("[audio] micro : {err}");
        failed.store(true, Ordering::Relaxed);
    };
    let stream = match config.sample_format() {
        SampleFormat::F32 => device.build_input_stream::<f32, _, _>(
            config.config(),
            move |data: &[f32], _: &cpal::InputCallbackInfo| {
                let _ = catch_unwind(AssertUnwindSafe(|| mic.push(data)));
            },
            on_error,
            None,
        ),
        SampleFormat::I16 => {
            let mut buf = Vec::new();
            device.build_input_stream::<i16, _, _>(
                config.config(),
                move |data: &[i16], _: &cpal::InputCallbackInfo| {
                    buf.clear();
                    buf.extend(data.iter().map(|&s| f32::from(s) / 32768.0));
                    let _ = catch_unwind(AssertUnwindSafe(|| mic.push(&buf)));
                },
                on_error,
                None,
            )
        }
        other => return Err(format!("format {other:?} non pris en charge")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}

// ---------- Output processing ----------

/// One output's chain: the voices, the volume of the sounds, then your voice, the added
/// microphones and the captured application (each only where it is sent, after that volume so it
/// never changes them), then the output's own volume and a limiter so stacked sounds squash
/// instead of clipping.
struct BusDsp {
    bus: usize,
    rate: u32,
    mixer: Arc<Mutex<Mixer>>,
    levels: Arc<[Peak; BUSES]>,
    mic: Option<Feed>, // None with the filter: your voice is not Bruitage's to mix in
    mic_level: Arc<Peak>,
    extras: Vec<Feed>, // the added microphones
    extra_levels: Arc<[Peak; MAX_EXTRA_MICS]>,
    sounds_level: Arc<Peak>,
    app: Feed,
    app_level: Arc<Peak>,
    ducker: Ducker,
    listen: Option<Feed>, // headphones only
    master: f32,
    local: Vec<f32>, // the auditions, headphones only: heard whatever is sent where
    audition: f32,
    gain: f32, // the output as a whole
    env: f32,
    mix: Vec<f32>,
}

/// A pipe mixed into an output, with its own smoothed volume.
struct Feed {
    pipe: Arc<MicPipe>,
    gain: f32,
    buf: Vec<f32>,
}

impl Feed {
    fn new(pipe: Arc<MicPipe>) -> Feed {
        Feed {
            pipe,
            gain: 0.0,
            buf: Vec::new(),
        }
    }

    /// Takes the next `frames` from the pipe, nothing if nothing feeds it. Returns their level.
    fn pull(&mut self, frames: usize, rate: u32) -> f32 {
        self.buf.clear();
        if !self.pipe.active.load(Ordering::Relaxed) {
            return 0.0;
        }
        self.buf.resize(frames, 0.0);
        self.pipe.pull(&mut self.buf, rate);
        let sum: f32 = self.buf.iter().map(|s| s * s).sum();
        (sum / frames.max(1) as f32).sqrt()
    }

    /// Adds what was pulled to the stereo `mix`.
    fn add(&mut self, mix: &mut [f32], volume: f32, rate: u32) {
        let smooth = 1.0 - (-1.0 / (0.02 * rate as f32)).exp();
        for (f, &s) in mix.as_chunks_mut::<2>().0.iter_mut().zip(&self.buf) {
            self.gain += (volume - self.gain) * smooth;
            f[0] += s * self.gain;
            f[1] += s * self.gain;
        }
    }
}

// While you speak, what the others hear besides your voice is lowered.
const DUCK_GAIN: f32 = 0.25; // -12 dB
const VOICE_THRESHOLD: f32 = 0.02; // RMS, about -34 dB
const DUCK_HOLD_S: f32 = 0.4; // between two words
const DUCK_ATTACK_S: f32 = 0.03;
const DUCK_RELEASE_S: f32 = 0.35;

struct Ducker {
    gain: f32,
    hold: u32, // frames left before coming back up
}

impl Default for Ducker {
    fn default() -> Ducker {
        Ducker { gain: 1.0, hold: 0 }
    }
}

impl Ducker {
    fn run(&mut self, mix: &mut [f32], voice: f32, enabled: bool, rate: u32) {
        let frames = mix.len() / 2;
        if !enabled {
            self.hold = 0;
        } else if voice > VOICE_THRESHOLD {
            self.hold = (DUCK_HOLD_S * rate as f32) as u32;
        }
        let (target, time) = if self.hold > 0 {
            (DUCK_GAIN, DUCK_ATTACK_S)
        } else {
            (1.0, DUCK_RELEASE_S)
        };
        let smooth = 1.0 - (-1.0 / (time * rate as f32)).exp();
        for f in mix.as_chunks_mut::<2>().0 {
            self.gain += (target - self.gain) * smooth;
            f[0] *= self.gain;
            f[1] *= self.gain;
        }
        self.hold = self.hold.saturating_sub(frames as u32);
    }
}

impl BusDsp {
    /// `voice`: Bruitage mixes in your voice, as captured (a cable); not with the filter.
    fn new(bus: usize, rate: u32, sh: &Shared, voice: bool) -> BusDsp {
        let start = lock(&sh.mixer).targets(bus);
        // Whatever piled up in the pipes while this output was not running is stale.
        for fan in [&sh.mic, &sh.app, &sh.listen].into_iter().chain(&sh.extras) {
            fan.pipes[bus].flush();
        }
        BusDsp {
            bus,
            rate,
            mixer: sh.mixer.clone(),
            levels: sh.levels.clone(),
            mic: voice.then(|| Feed::new(sh.mic.pipes[bus].clone())),
            mic_level: sh.mic_level.clone(),
            extras: sh
                .extras
                .iter()
                .map(|fan| Feed::new(fan.pipes[bus].clone()))
                .collect(),
            extra_levels: sh.extra_levels.clone(),
            sounds_level: sh.sounds_level.clone(),
            app: Feed::new(sh.app.pipes[bus].clone()),
            app_level: sh.app_level.clone(),
            ducker: Ducker::default(),
            listen: (bus == MONITOR).then(|| Feed::new(sh.listen.pipes[bus].clone())),
            master: start.sounds,
            local: Vec::new(),
            audition: start.level,
            gain: start.bus,
            env: 0.0,
            mix: Vec::new(),
        }
    }

    fn render(&mut self, out: &mut [f32], channels: usize) {
        let channels = channels.max(1);
        let frames = out.len() / channels;
        self.mix.clear();
        self.mix.resize(frames * 2, 0.0);
        let t: Targets = {
            let mut m = lock(&self.mixer);
            m.render_part(self.bus, &mut self.mix, self.rate, Some(false));
            if self.bus == MONITOR {
                self.local.clear();
                self.local.resize(frames * 2, 0.0);
                m.render_part(self.bus, &mut self.local, self.rate, Some(true));
            }
            m.targets(self.bus)
        };
        let rate = self.rate as f32;
        let smooth = 1.0 - (-1.0 / (0.02 * rate)).exp();
        let release = (-1.0 / (0.15 * rate)).exp();
        // The level of the sounds is read before their volume, like a microphone's.
        let sum: f32 = self.mix.iter().map(|s| s * s).sum();
        let level = (sum / self.mix.len().max(1) as f32).sqrt();
        self.sounds_level.raise(level);
        // The volume of the sounds first: it must not change what is added after.
        for f in self.mix.as_chunks_mut::<2>().0 {
            self.master += (t.sounds - self.master) * smooth;
            f[0] *= self.master;
            f[1] *= self.master;
        }
        let level = self.app.pull(frames, self.rate);
        self.app_level.raise(level);
        self.app.add(&mut self.mix, t.app, self.rate);
        // Your voice: from the cable's microphone, or as the filter hears it. Added after the
        // lowering, which it never undergoes.
        let mut voice = match &mut self.mic {
            Some(feed) => {
                let level = feed.pull(frames, self.rate);
                self.mic_level.raise(level);
                // Muted, or not sent here, it does not lower the sounds either.
                if t.voice > 0.0 { level } else { 0.0 }
            }
            None => t.filter_voice,
        };
        // Whoever speaks lowers the sounds, unless muted: the level is read before the volume.
        for (i, feed) in self.extras.iter_mut().enumerate() {
            let level = feed.pull(frames, self.rate);
            self.extra_levels[i].raise(level);
            if t.extras[i] > 0.0 {
                voice = voice.max(level);
            }
        }
        // Your headphones are not lowered: you hear the sounds you play.
        if self.bus != MONITOR {
            self.ducker.run(&mut self.mix, voice, t.ducking, self.rate);
        }
        if let Some(feed) = &mut self.mic {
            feed.add(&mut self.mix, t.voice, self.rate);
        }
        for (feed, volume) in self.extras.iter_mut().zip(t.extras) {
            feed.add(&mut self.mix, volume, self.rate);
        }
        if let Some(feed) = &mut self.listen {
            // What comes back already holds your sounds: heard once, as the others hear them.
            if feed.pipe.active.load(Ordering::Relaxed) {
                self.mix.fill(0.0);
                feed.pull(frames, self.rate);
                feed.add(&mut self.mix, t.level, self.rate);
            }
        }
        // An audition is for your ears: at your headphones' volume for the sounds, sent or not.
        // Added after what you listen back to, which starts again from nothing: the others never
        // receive an audition, so it is not in what comes back.
        if self.bus == MONITOR {
            let heard = self.mix.as_chunks_mut::<2>().0.iter_mut();
            for (f, l) in heard.zip(self.local.as_chunks::<2>().0) {
                self.audition += (t.level - self.audition) * smooth;
                f[0] += l[0] * self.audition;
                f[1] += l[1] * self.audition;
            }
        }
        if self.bus == MONITOR {
            lock(&self.mixer).render_chime(&mut self.mix, self.rate, t.level);
        }
        let mut peak_out = 0f32;
        for (i, f) in out.chunks_exact_mut(channels).enumerate() {
            self.gain += (t.bus - self.gain) * smooth;
            let (mut l, mut r) = (self.mix[2 * i] * self.gain, self.mix[2 * i + 1] * self.gain);
            let peak = l.abs().max(r.abs());
            self.env = if peak > self.env {
                peak
            } else {
                self.env * release + peak * (1.0 - release)
            };
            let g = if self.env > LIMIT {
                LIMIT / self.env
            } else {
                1.0
            };
            l = (l * g).clamp(-1.0, 1.0);
            r = (r * g).clamp(-1.0, 1.0);
            peak_out = peak_out.max(l.abs()).max(r.abs());
            if channels == 1 {
                f[0] = (l + r) * 0.5;
            } else {
                f[0] = l;
                f[1] = r;
                f[2..].fill(0.0);
            }
        }
        self.levels[self.bus].raise(peak_out);
    }
}

// ---------- Microphone (virtual cable mode) ----------

const MIC_TARGET: f64 = 0.03 * RATE as f64; // buffered frames the reader aims for
const APP_TARGET: f64 = 0.06 * RATE as f64; // more margin: music shows every gap
const MIC_MAX: usize = (0.2 * RATE as f64) as usize;

/// Your voice or the captured application, mono at 48 kHz, from the capturing thread to the
/// cable's.
struct MicPipe {
    active: AtomicBool,
    target: f64, // buffered frames the reader aims for
    buf: Mutex<MicBuf>,
}

#[derive(Default)]
struct MicBuf {
    data: VecDeque<f32>,
    pos: f64,
    primed: bool, // enough buffered to start reading
}

impl MicPipe {
    fn new(target: f64) -> MicPipe {
        MicPipe {
            active: AtomicBool::new(false),
            target,
            buf: Mutex::default(),
        }
    }

    fn reset(&self, active: bool) {
        *lock(&self.buf) = MicBuf::default();
        self.active.store(active, Ordering::Relaxed);
    }

    /// Forgets what is buffered, and stays as active as it was.
    fn flush(&self) {
        *lock(&self.buf) = MicBuf::default();
    }

    fn push(&self, samples: &[f32]) {
        let mut b = lock(&self.buf);
        b.data.extend(samples);
        if b.data.len() > MIC_MAX {
            let excess = b.data.len() - self.target as usize;
            b.data.drain(..excess);
            b.pos = 0.0;
        }
    }

    /// Reads at `out_rate`, a little faster or slower to follow the drift between the
    /// microphone's clock and the output's.
    fn pull(&self, out: &mut [f32], out_rate: u32) {
        let mut b = lock(&self.buf);
        let fill = b.data.len() as f64 - b.pos;
        if !b.primed && fill < self.target {
            out.fill(0.0);
            return;
        }
        b.primed = true;
        let adjust = (1.0 + (fill - self.target) / self.target * 0.005).clamp(0.99, 1.01);
        let step = f64::from(RATE) / f64::from(out_rate) * adjust;
        for o in out.iter_mut() {
            let i0 = b.pos as usize;
            if i0 + 1 >= b.data.len() {
                *o = 0.0;
                b.primed = false; // ran dry: wait for a fresh margin
                continue;
            }
            let frac = (b.pos - i0 as f64) as f32;
            *o = b.data[i0] + (b.data[i0 + 1] - b.data[i0]) * frac;
            b.pos += step;
        }
        let used = (b.pos as usize).min(b.data.len());
        b.data.drain(..used);
        b.pos -= used as f64;
    }
}

/// One source's sound, a pipe for each output. A pipe has one reader, and each output reads at
/// the pace of its own device: so each gets its own copy, which the source writes once it is
/// resampled and cleaned. Which output takes it, and how loud, is the mixer's business: every
/// output reads its pipe all the time, so that sending the source there is instant and in step.
struct Fan {
    pipes: [Arc<MicPipe>; BUSES],
}

impl Fan {
    fn new(target: f64) -> Fan {
        Fan {
            pipes: std::array::from_fn(|_| Arc::new(MicPipe::new(target))),
        }
    }

    fn reset(&self, active: bool) {
        for p in &self.pipes {
            p.reset(active);
        }
    }

    fn push(&self, samples: &[f32]) {
        for p in &self.pipes {
            if p.active.load(Ordering::Relaxed) {
                p.push(samples);
            }
        }
    }
}

/// Closes the microphone when RNNoise hears no voice: what is left of keyboard clicks, doors and
/// hiss goes with it. native/gate.h does the same in the microphone filter: keep in step.
struct VoiceGate {
    gain: f32,      // closed until a voice comes
    hold: u32,      // frames of 10 ms it stays open after the last voiced one
    row: u32,       // voiced frames in a row
    late: Vec<f32>, // GATE_LATE frames held back: the gate opens ahead of the word
    at: usize,      // the oldest of them
}

const GATE_LATE: usize = 4;

impl Default for VoiceGate {
    fn default() -> VoiceGate {
        VoiceGate {
            gain: 0.0,
            hold: 0,
            row: 0,
            late: vec![0.0; GATE_LATE * DenoiseState::FRAME_SIZE],
            at: 0,
        }
    }
}

impl VoiceGate {
    /// `probability` is what RNNoise returned for `frame`. A click can pass for a voice during
    /// one frame, not three; once open, a lesser doubt keeps it open. Not `strict`, that lesser
    /// doubt is enough to open it. Leaves in `frame` the one given GATE_LATE calls ago, gated.
    fn run(&mut self, frame: &mut [f32], probability: f32, strict: bool) {
        let (sure, needed) = if strict { (0.9, 3) } else { (0.6, 1) };
        self.row = if probability >= sure { self.row + 1 } else { 0 };
        if self.row >= needed || (self.hold > 0 && probability >= 0.6) {
            self.hold = 30; // 300 ms: between two words
        } else {
            self.hold = self.hold.saturating_sub(1);
        }
        let target = if self.hold > 0 { 1.0 } else { 0.0 };
        // Opens in 2 ms, closes in 50 ms.
        let step = if target > self.gain {
            1.0 / 96.0
        } else {
            1.0 / 2400.0
        };
        let oldest = &mut self.late[self.at * DenoiseState::FRAME_SIZE..];
        for (x, late) in frame.iter_mut().zip(oldest) {
            self.gain += (target - self.gain) * step;
            std::mem::swap(x, late);
            *x *= self.gain;
        }
        self.at = (self.at + 1) % GATE_LATE;
        if target == 0.0 && self.gain < 1e-4 {
            self.gain = 0.0; // not down into denormals, slow to compute
        }
    }
}

/// The microphone callback's side: mono, 48 kHz, optional noise reduction (RNNoise).
struct MicInput {
    channels: usize,
    step: f64, // input samples per output sample
    pos: f64,
    prev: f32,
    mono: Vec<f32>,
    out: Vec<f32>,
    denoise: Option<(Box<DenoiseState<'static>>, Vec<f32>, Vec<f32>)>, // state, pending input, frame out
    gate: VoiceGate,
    strength: u8,
    fan: Arc<Fan>,
}

impl MicInput {
    fn new(rate: u32, channels: usize, noise_suppression: Option<u8>, fan: Arc<Fan>) -> MicInput {
        MicInput {
            channels: channels.max(1),
            step: f64::from(rate) / f64::from(RATE),
            pos: 0.0,
            prev: 0.0,
            mono: Vec::new(),
            out: Vec::new(),
            strength: noise_suppression.unwrap_or(0),
            denoise: noise_suppression.map(|_| {
                (
                    DenoiseState::new(),
                    Vec::new(),
                    vec![0.0; DenoiseState::FRAME_SIZE],
                )
            }),
            gate: VoiceGate::default(),
            fan,
        }
    }

    fn push(&mut self, data: &[f32]) {
        self.mono.clear();
        self.mono.extend(
            data.chunks_exact(self.channels)
                .map(|f| f.iter().sum::<f32>() / self.channels as f32),
        );
        self.out.clear();
        if self.step == 1.0 {
            self.out.extend_from_slice(&self.mono);
        } else if let Some(&last) = self.mono.last() {
            // Linear interpolation; index -1 is the last sample of the previous block.
            let n = self.mono.len();
            while self.pos < (n - 1) as f64 {
                let i0 = self.pos.floor() as isize;
                let frac = (self.pos - i0 as f64) as f32;
                let s0 = if i0 < 0 {
                    self.prev
                } else {
                    self.mono[i0 as usize]
                };
                let s1 = self.mono[(i0 + 1) as usize];
                self.out.push(s0 + (s1 - s0) * frac);
                self.pos += self.step;
            }
            self.pos -= n as f64;
            self.prev = last;
        }
        match &mut self.denoise {
            None => self.fan.push(&self.out),
            Some((state, pending, frame)) => {
                // RNNoise works on 10 ms frames of 16-bit-scaled samples.
                pending.extend(self.out.iter().map(|s| s * 32768.0));
                while pending.len() >= DenoiseState::FRAME_SIZE {
                    let probability =
                        state.process_frame(frame, &pending[..DenoiseState::FRAME_SIZE]);
                    // Soft: no gate at all.
                    if self.strength > 0 {
                        self.gate.run(frame, probability, self.strength >= 2);
                    }
                    pending.drain(..DenoiseState::FRAME_SIZE);
                    for s in frame.iter_mut() {
                        *s /= 32768.0;
                    }
                    self.fan.push(frame);
                }
            }
        }
    }
}

/// A silent application sends nothing: the samples of silence missing before a block of
/// `incoming` samples that came `gap` after the one before. Short gaps are only jitter.
fn silence_in(gap: Duration, incoming: usize) -> usize {
    if gap < Duration::from_millis(100) {
        return 0;
    }
    let frames = (gap.as_secs_f64() * f64::from(RATE)) as usize;
    frames
        .saturating_mul(2)
        .saturating_sub(incoming)
        .min(HISTORY)
        & !1
}

/// Appends to a history that keeps its last `limit` samples.
fn remember(history: &mut VecDeque<f32>, data: &[f32], limit: usize) {
    let data = &data[data.len().saturating_sub(limit)..];
    let excess = (history.len() + data.len()).saturating_sub(limit);
    history.drain(..excess);
    history.extend(data);
}

// ---------- Microphone filter feed ----------

/// Renders the cable bus at 48 kHz on its own clock and writes it into the filter's ring.
struct FilterFeed {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl FilterFeed {
    fn start(sh: &Shared) -> FilterFeed {
        let stop = Arc::new(AtomicBool::new(false));
        let mut dsp = BusDsp::new(CABLE, RATE, sh, false);
        let (live, events, quit) = (sh.filter_live.clone(), sh.events.clone(), stop.clone());
        let mixer = sh.mixer.clone();
        let thread = thread::Builder::new()
            .name("filtre micro".into())
            .spawn(move || {
                let name = ring::ring_name();
                let mut ring: Option<Ring> = None;
                let mut last_open: Option<Instant> = None;
                let mut state = FilterLive::NoMap;
                let start = Instant::now();
                let mut done: u64 = 0; // frames rendered
                let mut block = vec![0f32; FILTER_BLOCK * 2];
                while !quit.load(Ordering::Relaxed) {
                    if ring.is_none()
                        && last_open.is_none_or(|t| t.elapsed() >= Duration::from_millis(500))
                    {
                        last_open = Some(Instant::now());
                        ring = Ring::open(&name);
                    }
                    let due = (start.elapsed().as_secs_f64() * f64::from(RATE)) as u64;
                    if due > done + u64::from(RATE) {
                        done = due; // the PC slept: skip rather than catch up
                    }
                    if let Some(r) = ring.as_ref().filter(|r| r.ready()) {
                        let mut m = lock(&mixer);
                        r.set_denoise(m.denoise, m.strength);
                        m.voice = r.voice();
                    }
                    while done + FILTER_BLOCK as u64 <= due {
                        // As in the output callback: a panic would end this thread, and the
                        // microphone would be left without its filter. Silence instead.
                        if catch_unwind(AssertUnwindSafe(|| dsp.render(&mut block, 2))).is_err() {
                            block.fill(0.0);
                        }
                        if let Some(r) = ring.as_mut().filter(|r| r.ready()) {
                            r.write(&block);
                        }
                        done += FILTER_BLOCK as u64;
                    }
                    let next = ring.as_ref().map_or(FilterLive::NoMap, Ring::state);
                    if next != state {
                        state = next;
                        live.store(encode_live(state), Ordering::Relaxed);
                        events(Event::Changed);
                    }
                    thread::sleep(Duration::from_millis(10)); // the filter buffers far more than that
                }
                live.store(encode_live(FilterLive::NoMap), Ordering::Relaxed);
            })
            .expect("thread filtre micro");
        FilterFeed {
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for FilterFeed {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn encode_live(state: FilterLive) -> u32 {
    match state {
        FilterLive::NoMap => 0,
        FilterLive::Idle => 1,
        FilterLive::Live(rate) => rate.max(2),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_peak_keeps_the_highest_level_until_it_is_read() {
        let peak = Peak::default();
        assert_eq!(peak.take(), 0.0);
        for level in [0.2, 0.7, 0.1] {
            peak.raise(level);
        }
        assert_eq!(peak.peek(), 0.7);
        assert_eq!(peak.take(), 0.7);
        assert_eq!(peak.take(), 0.0, "read once, then it starts again");
    }

    #[test]
    fn a_level_that_is_not_above_zero_never_sticks_on_top() {
        let peak = Peak::default();
        peak.raise(0.3);
        for odd in [f32::NAN, -0.0, -0.5, 0.0, f32::NEG_INFINITY] {
            peak.raise(odd);
        }
        assert_eq!(peak.take(), 0.3);
        // On its own, a NaN is silence, not a level to show.
        peak.raise(f32::NAN);
        assert_eq!(peak.take(), 0.0);
    }

    #[test]
    fn a_silent_application_leaves_silence_in_the_history() {
        assert_eq!(silence_in(Duration::from_millis(10), 960), 0);
        assert_eq!(silence_in(Duration::from_secs(1), 960), 96000 - 960);
        assert_eq!(silence_in(Duration::from_secs(3600), 960), HISTORY);
    }

    #[test]
    fn the_history_keeps_only_the_latest() {
        let mut h = VecDeque::new();
        remember(&mut h, &[1.0, 2.0, 3.0], 4);
        remember(&mut h, &[4.0, 5.0], 4);
        assert_eq!(h, [2.0, 3.0, 4.0, 5.0]);
        remember(&mut h, &[6.0, 7.0, 8.0, 9.0, 10.0], 4);
        assert_eq!(h, [7.0, 8.0, 9.0, 10.0]);
    }

    #[test]
    fn the_gate_opens_for_a_voice_only() {
        let mut g = VoiceGate::default();
        let mut frame = |probability: f32, value: f32| {
            let mut f = [value; 480];
            g.run(&mut f, probability, true);
            f[479]
        };
        for _ in 0..10 {
            assert_eq!(frame(0.2, 0.5), 0.0, "noise");
            assert_eq!(frame(0.95, 0.5), 0.0, "one frame is a click");
        }
        for _ in 0..4 {
            frame(0.2, 0.1);
        }
        frame(0.95, 0.7); // the word starts
        frame(0.95, 0.5);
        frame(0.95, 0.5); // sure of it: the gate opens
        frame(0.7, 0.5);
        assert!(
            (frame(0.7, 0.5) - 0.7).abs() < 0.01,
            "its start comes out whole"
        );
        for _ in 0..28 {
            frame(0.0, 0.5);
        }
        assert!(frame(0.0, 0.5) > 0.4, "held 300 ms");
        for _ in 0..100 {
            frame(0.0, 0.5);
        }
        assert_eq!(frame(0.0, 0.5), 0.0, "then closed");
        let mut medium = VoiceGate::default();
        let mut last = 0.0;
        for _ in 0..6 {
            let mut f = [0.5; 480];
            medium.run(&mut f, 0.7, false);
            last = f[479];
        }
        assert!(last > 0.4, "medium opens on a lesser doubt");
    }

    #[test]
    fn a_cable_is_listened_to_at_its_other_end() {
        let captures = [
            "CABLE-A Output (VB-Audio Cable A)".to_string(),
            "CABLE Output (VB-Audio Virtual Cable)".to_string(),
        ];
        assert_eq!(
            other_end("CABLE Input (VB-Audio Virtual Cable)", &captures),
            captures[1]
        );
        assert_eq!(other_end("Autre chose", &captures), captures[0]);
        assert_eq!(other_end("CABLE Input", &[]), "");
    }

    #[test]
    fn the_sounds_are_lowered_while_you_speak() {
        let mut d = Ducker::default();
        let mut block = |voice: f32, enabled: bool, blocks: usize| {
            let mut last = 0.0;
            for _ in 0..blocks {
                let mut mix = [1.0f32; 960];
                d.run(&mut mix, voice, enabled, RATE);
                last = mix[958];
            }
            last
        };
        assert_eq!(block(0.001, true, 10), 1.0, "breathing is not speaking");
        assert!((block(0.2, true, 30) - DUCK_GAIN).abs() < 0.01);
        assert!(block(0.0, true, 20) < 0.3, "held between two words");
        assert!(block(0.0, true, 300) > 0.98, "then back up");
        assert!(block(0.2, false, 30) > 0.98, "off: untouched");
    }

    #[test]
    fn the_mic_pipe_primes_then_follows_the_writer() {
        let pipe = MicPipe::new(MIC_TARGET);
        let mut out = vec![1f32; 480];
        pipe.push(&[0.5; 480]);
        pipe.pull(&mut out, RATE);
        assert!(out.iter().all(|&s| s == 0.0), "not enough buffered yet");
        pipe.push(&[0.5; 1440]);
        pipe.pull(&mut out, RATE);
        assert!(out.iter().all(|&s| s == 0.5));
        // A writer far ahead is cut back to the target latency.
        pipe.push(&[0.25; 20000]);
        assert!(lock(&pipe.buf).data.len() <= MIC_TARGET as usize + 1);
    }

    #[test]
    fn mic_input_resamples_to_48k() {
        let fan = Arc::new(Fan::new(MIC_TARGET));
        fan.reset(true);
        let mut mic = MicInput::new(44100, 2, None, fan.clone());
        for _ in 0..10 {
            mic.push(&[0.3; 441 * 2]); // 10 ms of stereo at 44.1 kHz
        }
        let pipe = &fan.pipes[MONITOR];
        let n = lock(&pipe.buf).data.len();
        assert!((n as i64 - 4800).abs() <= 2, "{n} samples for 100 ms");
        assert!(
            lock(&pipe.buf)
                .data
                .iter()
                .skip(1)
                .all(|&s| (s - 0.3).abs() < 1e-6)
        );
    }

    #[test]
    fn a_captured_application_is_added_at_its_own_volume() {
        let pipe = Arc::new(MicPipe::new(MIC_TARGET));
        let mut feed = Feed::new(pipe.clone());
        let mut mix = vec![0.1f32; 960];
        feed.pull(480, RATE);
        feed.add(&mut mix, 1.0, RATE);
        assert!(mix.iter().all(|&s| s == 0.1), "nothing captured: untouched");
        pipe.reset(true);
        pipe.push(&[0.5; 9600]);
        for _ in 0..8 {
            mix.fill(0.1);
            feed.pull(480, RATE);
            feed.add(&mut mix, 0.5, RATE);
            pipe.push(&[0.5; 480]);
        }
        assert!((mix[959] - 0.35).abs() < 1e-2, "{}", mix[959]);
    }

    #[test]
    fn the_limiter_keeps_stacked_sounds_below_full_scale() {
        let sh = Shared::new(Arc::new(|_| {}));
        {
            let mut m = lock(&sh.mixer);
            m.running = [true, false, false, false];
            m.normalize = false;
            m.master = [1.0; BUSES];
            for _ in 0..4 {
                m.start("s", "t", Arc::new(Pcm::new(&[0.9; 9600], 1.0)), 1.0, 1.0, 0)
                    .unwrap();
            }
        }
        let mut dsp = BusDsp::new(MONITOR, RATE, &sh, false);
        let mut out = vec![0f32; 4800 * 2];
        dsp.render(&mut out, 2);
        assert!(out.iter().all(|s| s.abs() <= LIMIT + 1e-6));
        assert!((out[100] - LIMIT).abs() < 1e-3);
        let level = sh.levels[MONITOR].peek();
        assert!((level - LIMIT).abs() < 1e-3);
    }

    fn config(extra: &[&str], filtered: &[&str]) -> AudioConfig {
        AudioConfig {
            monitor: Device::default(),
            cable: Cable::Off,
            mic: Device::default(),
            mic_enabled: true,
            noise_suppression: None,
            app: None,
            listen: false,
            filtered: filtered.iter().map(|n| n.to_string()).collect(),
            extra_mics: extra
                .iter()
                .map(|n| ExtraInput {
                    device: Device::named(n),
                    noise: None,
                })
                .collect(),
            outputs: Default::default(),
            routes: Routes::default(),
        }
    }

    fn inputs(names: &[&str]) -> Lists {
        Lists {
            inputs: names.iter().map(|n| n.to_string()).collect(),
            ..Lists::default()
        }
    }

    #[test]
    fn the_added_microphones_are_those_chosen_and_usable() {
        let l = inputs(&["Principal", "Scène", "Invité", "Filtré"]);
        let slots = |c: &AudioConfig, filter: bool, main: Option<&str>| {
            extra_inputs(c, &l, filter, main).map(|n| n.map(|(name, _)| name).unwrap_or_default())
        };
        // Chosen and plugged in, in their slots; one unplugged leaves its slot empty.
        let c = config(&["Scène", "Absent", "Invité"], &[]);
        assert_eq!(slots(&c, false, None), ["Scène", "", "Invité", ""]);
        // The main microphone is captured already: never twice.
        assert_eq!(slots(&c, false, Some("Scène")), ["", "", "Invité", ""]);
        // Each device once, even if saved twice.
        let twice = config(&["Scène", "Scène"], &[]);
        assert_eq!(slots(&twice, false, None), ["Scène", "", "", ""]);
        // With the filter, one that has it would loop the sounds back: not in a cable's case.
        let looped = config(&["Filtré", "Scène"], &["Filtré"]);
        assert_eq!(slots(&looped, true, None), ["", "Scène", "", ""]);
        assert_eq!(slots(&looped, false, None), ["Filtré", "Scène", "", ""]);
        // The Windows default is the main microphone, not an added one.
        let mut default = config(&[], &[]);
        default.extra_mics.push(ExtraInput {
            device: Device::default(),
            noise: None,
        });
        assert_eq!(slots(&default, false, None), ["", "", "", ""]);
        // Each keeps its own noise reduction, so one voice can be cleaned and an instrument not.
        let mut mixed = config(&["Scène", "Invité"], &[]);
        mixed.extra_mics[1].noise = Some(1);
        assert_eq!(
            extra_inputs(&mixed, &l, false, None),
            [
                Some(("Scène".to_string(), None)),
                Some(("Invité".to_string(), Some(1))),
                None,
                None
            ]
        );
        // What the menu offers: all but the main one (and, with the filter, those that have it).
        assert_eq!(
            extra_candidates(&looped, &l, true, Some("Principal")),
            ["Scène", "Invité"]
        );
    }

    /// Writes 10 ms of each source, then renders the output: `blocks` times. The last block.
    fn feed_blocks(fans: &[(&Arc<Fan>, f32)], dsp: &mut BusDsp, blocks: usize) -> Vec<f32> {
        let mut out = vec![0f32; 480 * 2];
        for _ in 0..blocks {
            for (fan, value) in fans {
                fan.push(&[*value; 480]);
            }
            dsp.render(&mut out, 2);
        }
        out
    }

    fn primed(fan: &Arc<Fan>, value: f32) {
        fan.reset(true);
        fan.push(&[value; 9600]);
    }

    #[test]
    fn your_voice_the_replayed_application_and_the_added_microphones_are_all_heard() {
        let sh = Shared::new(Arc::new(|_| {}));
        {
            let mut m = lock(&sh.mixer);
            m.master = [1.0; BUSES];
            m.extra_volume = [0.5, 1.0, 0.0, 1.0];
        }
        for (pipe, value) in [
            (&sh.mic, 0.1),
            (&sh.app, 0.05),
            (&sh.extras[0], 0.2), // at half volume: 0.1
            (&sh.extras[1], 0.1),
            (&sh.extras[2], 0.3), // muted
        ] {
            primed(pipe, value);
        }
        let mut dsp = BusDsp::new(CABLE, RATE, &sh, true);
        let pipes = [
            (&sh.mic, 0.1),
            (&sh.app, 0.05),
            (&sh.extras[0], 0.2),
            (&sh.extras[1], 0.1),
            (&sh.extras[2], 0.3),
        ];
        let out = feed_blocks(&pipes, &mut dsp, 12);
        // 0.1 voice + 0.05 application + 0.1 + 0.1 added, the muted one nowhere.
        assert!((out[958] - 0.35).abs() < 1e-3, "{}", out[958]);
        assert!((out[959] - 0.35).abs() < 1e-3);
        // Every added microphone's level is measured before its volume, the muted one's too.
        let levels: Vec<f32> = sh.extra_levels.iter().map(Peak::peek).collect();
        assert!((levels[0] - 0.2).abs() < 1e-3 && (levels[1] - 0.1).abs() < 1e-3);
        assert!((levels[2] - 0.3).abs() < 1e-3 && levels[3] == 0.0);
    }

    #[test]
    fn an_added_microphone_lowers_the_sounds_unless_it_is_muted() {
        let sh = Shared::new(Arc::new(|_| {}));
        {
            let mut m = lock(&sh.mixer);
            m.running = [false, true, false, false];
            m.master = [1.0; BUSES];
            m.normalize = false;
            m.ducking = true;
            m.extra_volume = [1.0, 0.0, 1.0, 1.0];
            m.start(
                "s",
                "t",
                Arc::new(Pcm::new(&[0.4; 480_000], 1.0)), // 5 s
                1.0,
                1.0,
                0,
            )
            .unwrap();
        }
        // Slot 0 speaks, slot 1 speaks muted: only the first lowers the sounds.
        primed(&sh.extras[0], 0.2);
        primed(&sh.extras[1], 0.0);
        let mut dsp = BusDsp::new(CABLE, RATE, &sh, false);
        let speaking = feed_blocks(&[(&sh.extras[0], 0.2)], &mut dsp, 30);
        assert!(
            (speaking[958] - (0.4 * DUCK_GAIN + 0.2)).abs() < 1e-2,
            "{}",
            speaking[958]
        );
        // The same microphone muted: the sounds stay whole.
        lock(&sh.mixer).extra_volume = [0.0, 0.0, 1.0, 1.0];
        let silent = feed_blocks(&[(&sh.extras[0], 0.2)], &mut dsp, 300); // the hold, then the release
        assert!((silent[958] - 0.4).abs() < 1e-2, "{}", silent[958]);
    }

    #[test]
    fn a_muted_voice_does_not_lower_the_sounds_and_is_still_measured() {
        let sh = Shared::new(Arc::new(|_| {}));
        {
            let mut m = lock(&sh.mixer);
            m.running = [false, true, false, false];
            m.master = [1.0; BUSES];
            m.normalize = false;
            m.ducking = true;
            m.mic_volume = 0.0; // muted
            m.start(
                "s",
                "t",
                Arc::new(Pcm::new(&[0.4; 480_000], 1.0)),
                1.0,
                1.0,
                0,
            )
            .unwrap();
        }
        primed(&sh.mic, 0.2);
        let mut dsp = BusDsp::new(CABLE, RATE, &sh, true);
        let out = feed_blocks(&[(&sh.mic, 0.2)], &mut dsp, 40);
        assert!((out[958] - 0.4).abs() < 1e-2, "sounds whole: {}", out[958]);
        let level = sh.mic_level.peek();
        assert!((level - 0.2).abs() < 1e-3, "the meter still moves: {level}");
        // Back on, it speaks over them again.
        lock(&sh.mixer).mic_volume = 1.0;
        let out = feed_blocks(&[(&sh.mic, 0.2)], &mut dsp, 40);
        assert!(
            (out[958] - (0.4 * DUCK_GAIN + 0.2)).abs() < 1e-2,
            "{}",
            out[958]
        );
    }
    // ---------- Routing ----------

    /// Writes 10 ms of each source, then renders every output: `blocks` times. The last block of
    /// each.
    fn feed_each(
        fans: &[(&Arc<Fan>, f32)],
        dsps: &mut [&mut BusDsp],
        blocks: usize,
    ) -> Vec<Vec<f32>> {
        let mut outs = vec![vec![0f32; 480 * 2]; dsps.len()];
        for _ in 0..blocks {
            for (fan, value) in fans {
                fan.push(&[*value; 480]);
            }
            for (dsp, out) in dsps.iter_mut().zip(&mut outs) {
                dsp.render(out, 2);
            }
        }
        outs
    }

    fn quiet_mixer(sh: &Shared, running: [bool; BUSES]) {
        let mut m = lock(&sh.mixer);
        m.running = running;
        m.master = [1.0; BUSES];
        m.normalize = false;
    }

    fn five_seconds(sh: &Shared, value: f32) {
        lock(&sh.mixer)
            .start(
                "s",
                "t",
                Arc::new(Pcm::new(&vec![value; 480_000 * 2], 1.0)),
                1.0,
                1.0,
                0,
            )
            .unwrap();
    }

    #[test]
    fn an_audition_is_still_heard_while_you_listen_to_yourself() {
        // Listening back replaces the headphones' mix by what the others receive. An audition
        // (the preview of a sound) is not part of it: it must come on top, not be wiped out.
        let heard = |listening: bool| {
            let sh = Shared::new(Arc::new(|_| {}));
            quiet_mixer(&sh, [true; BUSES]);
            let id = lock(&sh.mixer)
                .start(
                    "s",
                    "t",
                    Arc::new(Pcm::new(&vec![0.3; 480_000 * 2], 1.0)),
                    1.0,
                    1.0,
                    0,
                )
                .unwrap()
                .unwrap();
            lock(&sh.mixer).make_local(id);
            let mut mine = BusDsp::new(MONITOR, RATE, &sh, true);
            let mut fans = Vec::new();
            if listening {
                sh.listen.reset(true);
                fans.push((&sh.listen, 0.1));
            }
            feed_each(&fans, &mut [&mut mine], 20)[0][958]
        };
        let alone = heard(false);
        assert!((alone - 0.3).abs() < 1e-2, "{alone}");
        let listening = heard(true);
        assert!((listening - (alone + 0.1)).abs() < 1e-2, "{listening}");
    }

    #[test]
    fn a_source_sent_to_two_outputs_is_heard_whole_on_both() {
        let sh = Shared::new(Arc::new(|_| {}));
        quiet_mixer(&sh, [true; BUSES]);
        lock(&sh.mixer).routes.voice = Sends::BOTH;
        let mut mine = BusDsp::new(MONITOR, RATE, &sh, true);
        let mut theirs = BusDsp::new(CABLE, RATE, &sh, true);
        sh.mic.reset(true);
        let out = feed_each(&[(&sh.mic, 0.1)], &mut [&mut mine, &mut theirs], 20);
        // Each output reads its own copy: neither takes the other's samples.
        assert!((out[0][958] - 0.1).abs() < 1e-3, "{}", out[0][958]);
        assert!((out[1][958] - 0.1).abs() < 1e-3, "{}", out[1][958]);
        assert!((out[0][100] - out[1][100]).abs() < 1e-3);
    }

    #[test]
    fn a_source_is_silent_where_it_is_not_sent_but_still_measured() {
        let sh = Shared::new(Arc::new(|_| {}));
        quiet_mixer(&sh, [true; BUSES]);
        // The default: your voice to the others only.
        let mut mine = BusDsp::new(MONITOR, RATE, &sh, true);
        let mut theirs = BusDsp::new(CABLE, RATE, &sh, true);
        sh.mic.reset(true);
        let out = feed_each(&[(&sh.mic, 0.1)], &mut [&mut mine, &mut theirs], 20);
        assert_eq!(out[0][958], 0.0);
        assert!((out[1][958] - 0.1).abs() < 1e-3);
        // Sent back to nobody, the level still shows: its meter does not lie about the micro.
        lock(&sh.mixer).routes.voice = Sends::NONE;
        sh.mic_level.take();
        let out = feed_each(&[(&sh.mic, 0.1)], &mut [&mut mine, &mut theirs], 30);
        assert!(out[1][958].abs() < 1e-3, "{}", out[1][958]);
        assert!((sh.mic_level.peek() - 0.1).abs() < 1e-3);
    }

    #[test]
    fn a_solo_leaves_the_others_mix_alone() {
        use super::super::mixer::STRIP_VOICE;
        let sh = Shared::new(Arc::new(|_| {}));
        quiet_mixer(&sh, [true; BUSES]);
        // The default routes: your voice goes to the others only.
        lock(&sh.mixer).solo[STRIP_VOICE] = true;
        lock(&sh.mixer).routes.sounds = Sends::BOTH;
        five_seconds(&sh, 0.4);
        let mut mine = BusDsp::new(MONITOR, RATE, &sh, true);
        let mut theirs = BusDsp::new(CABLE, RATE, &sh, true);
        sh.mic.reset(true);
        let out = feed_each(&[(&sh.mic, 0.1)], &mut [&mut mine, &mut theirs], 30);
        // Your headphones: the voice alone. The others: the sounds and the voice, as ever.
        assert!((out[0][958] - 0.1).abs() < 1e-3, "{}", out[0][958]);
        assert!((out[1][958] - 0.5).abs() < 1e-3, "{}", out[1][958]);
    }

    #[test]
    fn an_audition_is_heard_whatever_is_sent_where() {
        use super::super::mixer::STRIP_VOICE;
        let sh = Shared::new(Arc::new(|_| {}));
        quiet_mixer(&sh, [true, true, false, false]);
        {
            let mut m = lock(&sh.mixer);
            m.routes.sounds = Sends::OTHERS; // « Moi » is off on the sounds' strip
            m.solo[STRIP_VOICE] = true; // and another source is soloed
        }
        five_seconds(&sh, 0.4); // a sound for the others
        let pcm = Arc::new(Pcm::new(&vec![0.2; 480_000 * 2], 1.0));
        let id = lock(&sh.mixer)
            .start("a", "audition", pcm, 1.0, 1.0, 0)
            .unwrap()
            .unwrap();
        lock(&sh.mixer).make_local(id);
        let mut mine = BusDsp::new(MONITOR, RATE, &sh, true);
        let mut theirs = BusDsp::new(CABLE, RATE, &sh, true);
        let out = feed_each(&[], &mut [&mut mine, &mut theirs], 30);
        // Your headphones: the audition, though the sounds are not sent there and a solo is on.
        assert!((out[0][958] - 0.2).abs() < 1e-3, "{}", out[0][958]);
        // The others: the sound, never the audition.
        assert!((out[1][958] - 0.4).abs() < 1e-3, "{}", out[1][958]);
    }

    #[test]
    fn an_output_has_its_own_volume_and_mute() {
        let sh = Shared::new(Arc::new(|_| {}));
        quiet_mixer(&sh, [false, true, false, false]);
        five_seconds(&sh, 0.4);
        let mut theirs = BusDsp::new(CABLE, RATE, &sh, false);
        let at = |dsp: &mut BusDsp| feed_each(&[], &mut [dsp], 30)[0][958];
        assert!((at(&mut theirs) - 0.4).abs() < 1e-3);
        lock(&sh.mixer).bus_volume[CABLE] = 0.5;
        assert!((at(&mut theirs) - 0.2).abs() < 1e-3);
        // Muted, it is silent and its meter says so; the volume it had is kept.
        lock(&sh.mixer).bus_muted[CABLE] = true;
        at(&mut theirs);
        sh.levels[CABLE].take();
        assert!(at(&mut theirs).abs() < 1e-4);
        assert!(sh.levels[CABLE].peek() < 1e-4);
        lock(&sh.mixer).bus_muted[CABLE] = false;
        assert!((at(&mut theirs) - 0.2).abs() < 1e-3);
    }

    #[test]
    fn an_added_output_takes_only_what_is_sent_to_it() {
        let sh = Shared::new(Arc::new(|_| {}));
        quiet_mixer(&sh, [true, true, true, false]);
        let mut stream = Sends::OTHERS;
        stream.set(FIRST_ADDED, true);
        {
            let mut m = lock(&sh.mixer);
            m.routes.app = stream;
            // Your voice to the others only, the sounds to your headphones and them only.
            m.routes.voice = Sends::OTHERS;
            m.routes.sounds = Sends::BOTH;
        }
        five_seconds(&sh, 0.3);
        let mut added = BusDsp::new(FIRST_ADDED, RATE, &sh, true);
        let mut theirs = BusDsp::new(CABLE, RATE, &sh, true);
        sh.mic.reset(true);
        sh.app.reset(true);
        let out = feed_each(
            &[(&sh.mic, 0.1), (&sh.app, 0.05)],
            &mut [&mut added, &mut theirs],
            30,
        );
        // The stream hears the application, and neither your voice nor the sounds.
        assert!((out[0][958] - 0.05).abs() < 1e-3, "{}", out[0][958]);
        // The others hear all three.
        assert!((out[1][958] - 0.45).abs() < 1e-3, "{}", out[1][958]);
        assert!(sh.app_level.peek() > 0.04);
    }

    #[test]
    fn the_sounds_are_ducked_only_where_the_voice_goes() {
        let sh = Shared::new(Arc::new(|_| {}));
        quiet_mixer(&sh, [false, true, true, false]);
        {
            let mut m = lock(&sh.mixer);
            m.ducking = true;
            m.routes.sounds = Sends::from_bits(0b1110); // the others, and the first added one
            m.routes.voice = Sends::OTHERS;
        }
        five_seconds(&sh, 0.4);
        let mut theirs = BusDsp::new(CABLE, RATE, &sh, true);
        let mut added = BusDsp::new(FIRST_ADDED, RATE, &sh, true);
        sh.mic.reset(true);
        let out = feed_each(&[(&sh.mic, 0.2)], &mut [&mut theirs, &mut added], 40);
        assert!(
            (out[0][958] - (0.4 * DUCK_GAIN + 0.2)).abs() < 1e-2,
            "{}",
            out[0][958]
        );
        assert!(
            (out[1][958] - 0.4).abs() < 1e-2,
            "no voice here: {}",
            out[1][958]
        );
    }

    #[test]
    fn the_added_outputs_are_chosen_once_and_never_one_in_use() {
        let l = Lists {
            outputs: ["Casque", "Câble", "Enceintes", "Stream"]
                .map(String::from)
                .into(),
            ..Lists::default()
        };
        let cable = CableTarget::Device("Câble".into());
        let with = |slots: [Option<&str>; MAX_OUTPUTS]| {
            let mut c = config(&[], &[]);
            c.outputs = slots.map(|n| n.map(Device::named));
            added_outputs(&c, &l, "Casque", &cable)
        };
        let named = |a: Option<&str>, b: Option<&str>| [a.map(String::from), b.map(String::from)];
        assert_eq!(
            with([Some("Enceintes"), Some("Stream")]),
            named(Some("Enceintes"), Some("Stream"))
        );
        // The headphones' device or the cable's would play everything twice; one unplugged is gone.
        assert_eq!(with([Some("Casque"), Some("Câble")]), named(None, None));
        assert_eq!(
            with([Some("Absent"), Some("Stream")]),
            named(None, Some("Stream"))
        );
        // Each once: a slot keeps its place when the one before it is empty.
        assert_eq!(
            with([Some("Stream"), Some("Stream")]),
            named(Some("Stream"), None)
        );
        assert_eq!(
            with([None, Some("Enceintes")]),
            named(None, Some("Enceintes"))
        );
    }

    #[test]
    fn a_source_is_captured_only_when_it_reaches_an_output_that_runs() {
        let sh = Shared::new(Arc::new(|_| {}));
        lock(&sh.mixer).running = [true, false, true, false];
        let mut stream = Sends::NONE;
        stream.set(FIRST_ADDED, true);
        assert!(!sends_to_a_running_output(&sh, Sends::NONE));
        // The cable is not open: a microphone meant for it stays closed.
        assert!(!sends_to_a_running_output(&sh, Sends::OTHERS));
        assert!(sends_to_a_running_output(&sh, Sends::BOTH));
        assert!(sends_to_a_running_output(&sh, stream));
    }
}
