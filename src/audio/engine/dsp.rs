// What an output does to the sound before it plays: the volumes, the added microphones, the
// ducking of the application under your voice, the limiter.

use super::*;

/// One output's chain: the voices, the volume of the sounds, then your voice, the added
/// microphones and the captured application (each only where it is sent, after that volume so it
/// never changes them), then the output's own volume and a limiter so stacked sounds squash
/// instead of clipping.
pub(super) struct BusDsp {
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
pub(super) struct Feed {
    pipe: Arc<MicPipe>,
    gain: f32,
    buf: Vec<[f32; 2]>,
}

impl Feed {
    pub(super) fn new(pipe: Arc<MicPipe>) -> Feed {
        Feed {
            pipe,
            gain: 0.0,
            buf: Vec::new(),
        }
    }

    /// Takes the next `frames` from the pipe, nothing if nothing feeds it. Returns their level.
    pub(super) fn pull(&mut self, frames: usize, rate: u32) -> f32 {
        self.buf.clear();
        if !self.pipe.active.load(Ordering::Relaxed) {
            return 0.0;
        }
        self.buf.resize(frames, [0.0; 2]);
        self.pipe.pull(&mut self.buf, rate);
        let sum: f32 = self.buf.as_flattened().iter().map(|s| s * s).sum();
        (sum / (2 * frames.max(1)) as f32).sqrt()
    }

    /// Adds what was pulled to the stereo `mix`.
    pub(super) fn add(&mut self, mix: &mut [f32], volume: f32, rate: u32) {
        let smooth = 1.0 - (-1.0 / (0.02 * rate as f32)).exp();
        for (f, s) in mix.as_chunks_mut::<2>().0.iter_mut().zip(&self.buf) {
            self.gain += (volume - self.gain) * smooth;
            f[0] += s[0] * self.gain;
            f[1] += s[1] * self.gain;
        }
    }
}

// While you speak, what the others hear besides your voice is lowered.
pub(super) const DUCK_GAIN: f32 = 0.25; // -12 dB
const VOICE_THRESHOLD: f32 = 0.02; // RMS, about -34 dB
const DUCK_HOLD_S: f32 = 0.4; // between two words
const DUCK_ATTACK_S: f32 = 0.03;
const DUCK_RELEASE_S: f32 = 0.35;

pub(super) struct Ducker {
    gain: f32,
    hold: u32, // frames left before coming back up
}

impl Default for Ducker {
    fn default() -> Ducker {
        Ducker { gain: 1.0, hold: 0 }
    }
}

impl Ducker {
    pub(super) fn run(&mut self, mix: &mut [f32], voice: f32, enabled: bool, rate: u32) {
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
    pub(super) fn new(bus: usize, rate: u32, sh: &Shared, voice: bool) -> BusDsp {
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

    pub(super) fn render(&mut self, out: &mut [f32], channels: usize) {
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
