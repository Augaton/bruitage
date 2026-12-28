// The voices, shared by the control side (UI, hotkeys) and the output callbacks. Each output
// ("bus") reads every voice with its own cursor: the two devices run on separate clocks.
use std::sync::Arc;

use super::decode::{Pcm, RATE};
use crate::model::{HEADPHONES, MAX_EXTRA_MICS, OTHERS, OUTPUTS, Routes, VoiceEffect};

pub const MONITOR: usize = HEADPHONES; // what you hear
pub const CABLE: usize = OTHERS; // what the others hear
pub const BUSES: usize = OUTPUTS;

/// The sources, for the solo: the sounds, your voice, each added microphone, the application.
pub const STRIP_SOUNDS: usize = 0;
pub const STRIP_VOICE: usize = 1;
pub const STRIP_EXTRA: usize = 2;
pub const STRIP_APP: usize = STRIP_EXTRA + MAX_EXTRA_MICS;
pub const STRIPS: usize = STRIP_APP + 1;

const SMOOTH_S: f32 = 0.01; // gain changes, fades in and out
const LEVEL_S: f32 = 0.3; // the loudness of a long sound, once all of it is known
const SILENT: f32 = 1e-4;
const CUT_FADE: f64 = 240.0; // frames (5 ms): a cut in the middle of a sound does not click
/// How long "stop everything" takes to bring the sounds down (seconds).
pub const STOP_FADE: f32 = 0.3;

#[derive(Clone, Debug)]
pub struct VoiceInfo {
    pub id: u64,
    pub sound_id: String,
    pub title: String,
    pub position: f64, // seconds of source audio
    pub duration: f64,
    pub volume: f32,
    pub rate: f32,
    pub looping: bool,
    pub paused: bool,
    pub local: bool, // an audition
}

#[derive(Clone, Copy, Default)]
struct Cursor {
    pos: f64, // frames of source audio
    gain: f32,
    live: bool, // the bus was running when the voice started
    done: bool,
    looped: bool, // went back to the start once: the fade-in was for the first pass only
    ramp: f32,    // 1 down to 0 over a long stop; 1 otherwise
    level: f32,   // the gain that evens out the sound: a long one gets its own while it plays
}

struct Voice {
    id: u64,
    sound_id: String,
    title: String,
    pcm: Arc<Pcm>,
    volume: f32,
    rate: f32,
    looping: bool,
    paused: bool,
    stopping: bool, // fading out, then removed
    stop_fade: f32, // seconds a stop takes: 0, the short smoothing every gain change has
    fade_in: f64,   // frames, from the start of the part played
    fade_out: f64,  // frames, to its end; neither is heard while the voice loops (see render)
    local: bool,    // an audition: your ears only
    first: f64,     // the part to play, in frames
    end: f64,       // where it was asked to end; infinite: with the sound
    cursors: [Cursor; BUSES],
}

/// A sound asked for that is still being read: it can be stopped before it starts.
struct Pending {
    id: u64,
    sound_id: String,
    local: bool,
}

/// A sound that plays or is about to, as what is asked next sees it.
pub struct Active {
    pub id: u64,
    pub sound_id: String,
    pub local: bool,
}

/// How far a voice can be read now.
#[derive(Clone, Copy)]
struct Extent {
    ready: f64,
    last: f64, // infinite while the sound is being decoded and no end was asked for
    complete: bool,
}

impl Voice {
    fn extent(&self) -> Extent {
        let complete = self.pcm.complete();
        let ready = self.pcm.frames() as f64;
        Extent {
            ready,
            last: if complete {
                self.end.min(ready)
            } else {
                self.end
            },
            complete,
        }
    }

    /// Its length in frames, or the one its file announces.
    fn length(&self) -> f64 {
        let last = self.extent().last;
        let last = if last.is_finite() {
            last
        } else {
            self.pcm.expected_frames() as f64
        };
        (last - self.first).max(0.0)
    }

    fn finished(&self) -> bool {
        self.cursors.iter().filter(|c| c.live).all(|c| c.done)
    }

    fn primary(&self) -> &Cursor {
        self.cursors
            .iter()
            .find(|c| c.live)
            .unwrap_or(&self.cursors[0])
    }
}

/// What one output takes from each source: a volume, 0 for none.
pub struct Targets {
    pub sounds: f32,
    /// The sounds' volume here, sent or not: the chime and what you listen back follow it.
    pub level: f32,
    pub voice: f32,
    pub extras: [f32; MAX_EXTRA_MICS],
    pub app: f32,
    /// The output as a whole, 0 when it is muted.
    pub bus: f32,
    pub ducking: bool,
    pub filter_voice: f32, // your voice's level, as the filter reports it
}

/// Every volume and route the mixer reads, set together: a change is heard at once, and never
/// half of it. A muted source has the volume 0.
pub struct Levels {
    pub sounds: [f32; BUSES],  // the sounds, in each output
    pub outputs: [f32; BUSES], // each output as a whole
    pub mic: f32,
    pub extra_mics: Vec<f32>, // each added microphone, from the first slot
    pub app: f32,
    pub routes: Routes, // where each source goes
}

pub struct Mixer {
    voices: Vec<Voice>, // oldest first
    pending: Vec<Pending>,
    retired: Vec<Voice>, // removed by a callback: freed on the control side, not in real time
    next_id: u64,
    pub normalize: bool,
    pub max_voices: usize,
    pub running: [bool; BUSES],
    pub master: [f32; BUSES],     // the sounds, in each output
    pub routes: Routes,           // where each source goes
    pub bus_volume: [f32; BUSES], // each output as a whole
    pub bus_muted: [bool; BUSES],
    /// Sources heard alone in your headphones. Never the others' mix: a solo must not cut what
    /// the others hear.
    pub solo: [bool; STRIPS],
    pub mic_volume: f32,
    pub extra_volume: [f32; MAX_EXTRA_MICS], // of each added microphone; 0 when muted
    pub app_volume: f32,                     // 0 when muted
    pub denoise: bool,                       // asked of the microphone filter
    pub strength: u8,                        // of that reduction: 0 soft, 1 medium, 2 strong
    chime: Option<(bool, u32)>,              // rising or falling, frames already played
    pub ducking: bool,                       // lower what the others hear while you speak
    pub voice: f32,                          // your voice's level, as the filter reports it
    pub effect: Option<(VoiceEffect, u8)>,
}

impl Default for Mixer {
    fn default() -> Mixer {
        Mixer {
            voices: Vec::new(),
            retired: Vec::new(),
            next_id: 1,
            pending: Vec::new(),
            normalize: true,
            max_voices: 16,
            running: [false; BUSES],
            master: [0.8, 1.0, 1.0, 1.0],
            routes: Routes::default(),
            bus_volume: [1.0; BUSES],
            bus_muted: [false; BUSES],
            solo: [false; STRIPS],
            mic_volume: 1.0,
            extra_volume: [1.0; MAX_EXTRA_MICS],
            app_volume: 1.0,
            denoise: false,
            strength: 2,
            effect: None,
            chime: None,
            ducking: false,
            voice: 0.0,
        }
    }
}

impl Mixer {
    fn find(&mut self, id: u64) -> Option<&mut Voice> {
        self.voices.iter_mut().find(|v| v.id == id && !v.stopping)
    }

    pub fn voices(&self) -> Vec<VoiceInfo> {
        self.voices
            .iter()
            .filter(|v| !v.stopping)
            .map(|v| {
                let length = v.length();
                let pos = (v.primary().pos - v.first).clamp(0.0, length.max(1.0));
                VoiceInfo {
                    id: v.id,
                    sound_id: v.sound_id.clone(),
                    title: v.title.clone(),
                    position: pos / f64::from(RATE),
                    duration: length / f64::from(RATE),
                    volume: v.volume,
                    rate: v.rate,
                    looping: v.looping,
                    paused: v.paused,
                    local: v.local,
                }
            })
            .collect()
    }

    /// Announces a sound that will start once it is read, by the id its voice will have.
    pub fn prepare(&mut self, sound_id: &str, local: bool) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.pending.push(Pending {
            id,
            sound_id: sound_id.into(),
            local,
        });
        id
    }

    /// Whether that sound was still waited for: it no longer is.
    pub fn take_pending(&mut self, id: u64) -> bool {
        let before = self.pending.len();
        self.pending.retain(|p| p.id != id);
        self.pending.len() < before
    }

    pub fn active(&self) -> Vec<Active> {
        let playing = self.voices.iter().filter(|v| !v.stopping);
        playing
            .map(|v| (v.id, &v.sound_id, v.local))
            .chain(self.pending.iter().map(|p| (p.id, &p.sound_id, p.local)))
            .map(|(id, sound_id, local)| Active {
                id,
                sound_id: sound_id.clone(),
                local,
            })
            .collect()
    }

    /// Starts a voice: a new one, or the one `prepare` announced. Ok(None) when that one was
    /// stopped meanwhile.
    pub fn start(
        &mut self,
        sound_id: &str,
        title: &str,
        pcm: Arc<Pcm>,
        volume: f32,
        rate: f32,
        prepared: Option<u64>,
    ) -> Result<Option<u64>, String> {
        if prepared.is_some_and(|id| !self.take_pending(id)) {
            return Ok(None);
        }
        if !self.running.iter().any(|&r| r) {
            return Err("aucune sortie audio active".into());
        }
        loop {
            let playing: Vec<u64> = self
                .voices
                .iter()
                .filter(|v| !v.stopping)
                .map(|v| v.id)
                .collect();
            if playing.len() < self.max_voices.max(1) {
                break;
            }
            self.stop(playing[0]);
        }
        let id = prepared.unwrap_or(self.next_id);
        self.next_id = self.next_id.max(id + 1);
        let level = pcm.gain();
        let gain = volume * if self.normalize { level } else { 1.0 };
        let cursors = self.running.map(|live| Cursor {
            pos: 0.0,
            gain,
            live,
            done: false,
            looped: false,
            ramp: 1.0,
            level,
        });
        self.voices.push(Voice {
            id,
            sound_id: sound_id.into(),
            title: title.into(),
            pcm,
            volume,
            rate,
            looping: false,
            local: false,
            paused: false,
            stopping: false,
            stop_fade: 0.0,
            fade_in: 0.0,
            fade_out: 0.0,
            first: 0.0,
            end: f64::INFINITY,
            cursors,
        });
        Ok(Some(id))
    }

    /// Two short notes in your headphones, rising for "on", falling for "off".
    pub fn ring_chime(&mut self, rising: bool) {
        self.chime = Some((rising, 0));
    }

    /// Adds the chime to the stereo `out`, at `volume`.
    pub fn render_chime(&mut self, out: &mut [f32], out_rate: u32, volume: f32) {
        let Some((rising, mut at)) = self.chime else {
            return;
        };
        let note = out_rate * 7 / 100; // 70 ms each
        let (first, second) = if rising {
            (660.0, 880.0)
        } else {
            (880.0, 660.0)
        };
        for f in out.as_chunks_mut::<2>().0 {
            if at >= 2 * note {
                break;
            }
            let hz = if at < note { first } else { second };
            let t = (at % note) as f32;
            let envelope = (std::f32::consts::PI * t / note as f32).sin();
            let s = (std::f32::consts::TAU * hz * t / out_rate as f32).sin();
            let s = s * envelope * 0.2 * volume;
            f[0] += s;
            f[1] += s;
            at += 1;
        }
        self.chime = (at < 2 * note).then_some((rising, at));
    }

    /// Keeps only a part of a voice that just started, in seconds; `end` None is the end.
    pub fn trim(&mut self, id: u64, start: f64, end: Option<f64>) {
        if let Some(v) = self.find(id) {
            let reach = v.extent();
            let known = if reach.complete {
                reach.ready
            } else {
                f64::INFINITY
            };
            let first = (start * f64::from(RATE)).clamp(0.0, reach.ready);
            let last = end.map_or(f64::INFINITY, |e| (e * f64::from(RATE)).max(0.0));
            // A part that no longer fits the file (it was replaced): all of it.
            if last.min(known) - first >= 1.0 {
                (v.first, v.end) = (first.floor(), last.floor());
                for c in &mut v.cursors {
                    c.pos = v.first;
                }
            }
        }
    }

    /// The fades of a sound, in seconds, which the sound asks for: in from the start of the part
    /// played, out to its end. `render` cuts them to fit it: together they never exceed the part.
    pub fn set_fades(&mut self, id: u64, fade_in: f64, fade_out: f64) {
        if let Some(v) = self.find(id) {
            let rate = f64::from(RATE);
            v.fade_in = (fade_in * rate).max(0.0);
            v.fade_out = (fade_out * rate).max(0.0);
        }
    }

    /// Takes a voice that just started off every output but your headphones: an audition is for
    /// your ears, not for the others, nor for a stream.
    pub fn make_local(&mut self, id: u64) {
        if let Some(v) = self.find(id) {
            for (bus, c) in v.cursors.iter_mut().enumerate() {
                c.live &= bus == MONITOR;
            }
            v.local = true;
        }
        self.sweep();
    }

    /// What one output takes from each source, read once per block, under one lock. 0 for a
    /// source that is not sent there, or that a solo leaves out of your headphones.
    pub fn targets(&self, bus: usize) -> Targets {
        // A solo is a pre-fader listen: a soloed source is heard in your headphones whether or
        // not it is sent there, and the rest is not.
        let solo = bus == MONITOR && self.solo.iter().any(|&s| s);
        let take = |strip: usize, sent: crate::model::Sends, volume: f32| {
            let heard = if solo {
                self.solo[strip]
            } else {
                sent.has(bus)
            };
            if heard { volume } else { 0.0 }
        };
        Targets {
            sounds: take(STRIP_SOUNDS, self.routes.sounds, self.master[bus]),
            level: self.master[bus],
            voice: take(STRIP_VOICE, self.routes.voice, self.mic_volume),
            extras: std::array::from_fn(|i| {
                take(STRIP_EXTRA + i, self.routes.extras[i], self.extra_volume[i])
            }),
            app: take(STRIP_APP, self.routes.app, self.app_volume),
            bus: if self.bus_muted[bus] {
                0.0
            } else {
                self.bus_volume[bus]
            },
            ducking: self.ducking,
            filter_voice: self.voice,
        }
    }

    pub fn stop_local(&mut self, sound_id: &str) {
        self.pending
            .retain(|p| !(p.local && p.sound_id == sound_id));
        let ids: Vec<u64> = self
            .voices
            .iter()
            .filter(|v| v.local && v.sound_id == sound_id)
            .map(|v| v.id)
            .collect();
        for id in ids {
            self.stop(id);
        }
    }

    /// The sounds of the voices that ended, for the caller to drop once the mixer is unlocked:
    /// freeing a long sound takes time, which an output callback waiting on the lock has not.
    pub fn take_retired(&mut self) -> Vec<Arc<Pcm>> {
        self.retired.drain(..).map(|v| v.pcm).collect()
    }

    /// Fades the voice out; it disappears from voices() at once.
    pub fn stop(&mut self, id: u64) {
        self.take_pending(id);
        if let Some(v) = self.find(id) {
            v.stopping = true;
        }
        self.sweep();
    }

    /// Stops everything, the sounds going down over `seconds` (0: as quickly as a stop does).
    /// A pending start is cancelled all the same.
    pub fn fade_out_all(&mut self, seconds: f32) {
        self.pending.clear();
        for v in &mut self.voices {
            if !v.stopping {
                v.stopping = true;
                v.stop_fade = seconds.max(0.0);
            }
        }
        self.sweep();
    }

    pub fn set_paused(&mut self, id: u64, paused: bool) {
        if let Some(v) = self.find(id) {
            v.paused = paused;
        }
    }

    /// Pauses everything, or resumes everything when all voices are already paused.
    pub fn toggle_pause_all(&mut self) {
        let pause = self.voices.iter().any(|v| !v.stopping && !v.paused);
        for v in self.voices.iter_mut().filter(|v| !v.stopping) {
            v.paused = pause;
        }
    }

    pub fn seek(&mut self, id: u64, seconds: f64) {
        if let Some(v) = self.find(id) {
            let reach = v.extent();
            let most = (reach.last.min(reach.ready) - 480.0).max(v.first);
            let pos = (v.first + seconds * f64::from(RATE)).clamp(v.first, most);
            for c in &mut v.cursors {
                c.pos = pos;
                c.done = false;
                c.looped = false;
            }
        }
    }

    pub fn set_volume(&mut self, id: u64, volume: f32) {
        if let Some(v) = self.find(id) {
            v.volume = volume.clamp(0.0, 2.0);
        }
    }

    /// For the in-game volume hotkeys: every playing voice, by `delta`.
    pub fn nudge_volumes(&mut self, delta: f32) {
        for v in self.voices.iter_mut().filter(|v| !v.stopping) {
            v.volume = (((v.volume + delta) * 100.0).round() / 100.0).clamp(0.0, 2.0);
        }
    }

    pub fn set_rate(&mut self, id: u64, rate: f32) {
        if let Some(v) = self.find(id) {
            v.rate = rate.clamp(0.5, 2.0);
        }
    }

    /// A sound's volume, changed while it plays: each of its voices follows.
    pub fn set_sound_volume(&mut self, sound_id: &str, volume: f32) {
        for id in self.voices_of(sound_id) {
            self.set_volume(id, volume);
        }
    }

    /// A sound's speed, changed while it plays: each of its voices follows.
    pub fn set_sound_rate(&mut self, sound_id: &str, rate: f32) {
        for id in self.voices_of(sound_id) {
            self.set_rate(id, rate);
        }
    }

    fn voices_of(&self, sound_id: &str) -> Vec<u64> {
        self.voices
            .iter()
            .filter(|v| v.sound_id == sound_id)
            .map(|v| v.id)
            .collect()
    }

    pub fn set_loop(&mut self, id: u64, looping: bool) {
        if let Some(v) = self.find(id) {
            v.looping = looping;
        }
    }

    pub fn set_levels(&mut self, levels: Levels) {
        self.master = levels.sounds;
        self.bus_volume = levels.outputs;
        self.mic_volume = levels.mic;
        // A slot with no microphone in the settings keeps what it had: nothing is open there.
        for (slot, v) in self.extra_volume.iter_mut().zip(levels.extra_mics) {
            *slot = v;
        }
        self.app_volume = levels.app;
        self.routes = levels.routes;
    }

    /// A bus starts or stops: voices only play on the buses that were running when they started.
    pub fn set_running(&mut self, bus: usize, running: bool) {
        self.running[bus] = running;
        if !running {
            for v in &mut self.voices {
                v.cursors[bus].live = false;
            }
            self.sweep();
        }
    }

    /// Removes the voices that are over on every bus they play on.
    fn sweep(&mut self) {
        let mut i = 0;
        while i < self.voices.len() {
            let v = &self.voices[i];
            let silent = v.stopping
                && v.cursors
                    .iter()
                    .filter(|c| c.live && !c.done)
                    .all(|c| c.gain <= SILENT);
            if v.finished() || silent {
                self.retired.push(self.voices.remove(i));
            } else {
                i += 1;
            }
        }
    }

    /// Adds every voice to `out` (interleaved stereo at `out_rate`), for one bus.
    #[cfg(test)]
    pub fn render(&mut self, bus: usize, out: &mut [f32], out_rate: u32) {
        self.render_part(bus, out, out_rate, None);
    }

    /// The same, for the auditions only (`Some(true)`), for the sounds only (`Some(false)`), or
    /// for all (`None`). The two are mixed apart: an audition is heard whatever is sent where.
    pub fn render_part(&mut self, bus: usize, out: &mut [f32], out_rate: u32, local: Option<bool>) {
        let smooth = 1.0 - (-1.0 / (SMOOTH_S * out_rate as f32)).exp();
        let settle = 1.0 - (-((out.len() / 2) as f32) / (LEVEL_S * out_rate as f32)).exp();
        let step_base = f64::from(RATE) / f64::from(out_rate);
        let normalize = self.normalize;
        for v in &mut self.voices {
            if local.is_some_and(|only| v.local != only) {
                continue;
            }
            // A long stop keeps the gain and brings the voice down along a straight line (`ramp`);
            // a short one lets the gain smoothing do it.
            let fading = v.stopping && v.stop_fade > 0.0;
            let reach = v.extent();
            let (wanted, volume) = (v.pcm.gain(), v.volume);
            let quiet = (v.stopping && !fading) || v.paused;
            let ramp_step = if fading {
                1.0 / (v.stop_fade * out_rate as f32)
            } else {
                0.0
            };
            let step = step_base * f64::from(v.rate);
            let pcm = &v.pcm;
            let (first, last) = (v.first, reach.last);
            let (cut_in, cut_out) = (first > 0.0, v.end.is_finite() && last == v.end);
            let whole_in = v.fade_in.min(last - first);
            let whole_out = v.fade_out.min(last - first - whole_in);
            let c = &mut v.cursors[bus];
            if !c.live || c.done || reach.ready == 0.0 {
                continue;
            }
            c.level += (wanted - c.level) * settle;
            let target = match (quiet, normalize) {
                (true, _) => 0.0,
                (_, true) => volume * c.level,
                (_, false) => volume,
            };
            for frame in out.as_chunks_mut::<2>().0 {
                if fading {
                    c.ramp -= ramp_step;
                    if c.ramp <= 0.0 {
                        c.ramp = 0.0;
                        c.done = true;
                        break;
                    }
                }
                c.gain += (target - c.gain) * smooth;
                if target == 0.0 && c.gain <= SILENT {
                    c.gain = 0.0;
                    c.done |= v.stopping;
                    break; // paused: the cursor waits
                }
                if !reach.complete && c.pos + 1.0 >= reach.ready {
                    break; // read faster than it is decoded: the rest comes
                }
                let i0 = c.pos as usize;
                let frac = (c.pos - i0 as f64) as f32;
                let i1 = if i0 + 1 < last as usize {
                    i0 + 1
                } else if v.looping {
                    first as usize
                } else {
                    i0
                };
                let mut gain = c.gain * c.ramp;
                // The sound's own fades: in once, on the first pass; out only if it ends (a loop
                // fading at every turn would be a tremolo). A cut always gets its short fade.
                let user_in = if c.looped { 0.0 } else { whole_in };
                let user_out = if v.looping { 0.0 } else { whole_out };
                let fade_in = if cut_in {
                    user_in.max(CUT_FADE)
                } else {
                    user_in
                };
                let fade_out = if cut_out {
                    user_out.max(CUT_FADE)
                } else {
                    user_out
                };
                if fade_in > 0.0 {
                    gain *= ((c.pos - first) / fade_in).clamp(0.0, 1.0) as f32;
                }
                if fade_out > 0.0 {
                    gain *= ((last - c.pos) / fade_out).clamp(0.0, 1.0) as f32;
                }
                let (a, b) = (pcm.frame(i0), pcm.frame(i1));
                for ch in 0..2 {
                    frame[ch] += (a[ch] + (b[ch] - a[ch]) * frac) * gain;
                }
                c.pos += step;
                if c.pos >= last {
                    if v.looping {
                        c.pos = first + (c.pos - last) % (last - first);
                        c.looped = true;
                    } else {
                        c.done = true;
                        break;
                    }
                }
            }
        }
        self.sweep();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::FIRST_ADDED;

    fn pcm(frames: usize, value: f32) -> Arc<Pcm> {
        Arc::new(Pcm::new(&vec![value; frames * 2], 0.5))
    }

    fn mixer() -> Mixer {
        Mixer {
            running: [true, false, false, false],
            ..Mixer::default()
        }
    }

    #[test]
    fn levels_are_set_together_and_a_slot_without_a_microphone_keeps_its_volume() {
        use crate::model::Sends;
        let mut m = Mixer {
            extra_volume: [0.1, 0.2, 0.3, 0.4],
            ..Mixer::default()
        };
        let routes = Routes {
            app: Sends::NONE, // the default sends it to the others
            ..Routes::default()
        };
        m.set_levels(Levels {
            sounds: [0.1, 0.2, 0.3, 0.4],
            outputs: [0.5, 0.6, 0.7, 0.8],
            mic: 0.9,
            extra_mics: vec![0.0, 0.25],
            app: 0.75,
            routes,
        });
        assert_eq!(m.master, [0.1, 0.2, 0.3, 0.4]);
        assert_eq!(m.bus_volume, [0.5, 0.6, 0.7, 0.8]);
        assert_eq!(m.mic_volume, 0.9);
        assert_eq!(m.extra_volume, [0.0, 0.25, 0.3, 0.4]);
        assert_eq!(m.app_volume, 0.75);
        assert_eq!(m.routes, routes);
    }

    #[test]
    fn a_sound_changed_while_it_plays_changes_its_voices_and_only_those() {
        let mut m = mixer();
        let (a1, a2, b) = (
            m.start("a", "A", pcm(4800, 0.5), 1.0, 1.0, None)
                .unwrap()
                .unwrap(),
            m.start("a", "A", pcm(4800, 0.5), 1.0, 1.0, None)
                .unwrap()
                .unwrap(),
            m.start("b", "B", pcm(4800, 0.5), 1.0, 1.0, None)
                .unwrap()
                .unwrap(),
        );
        m.set_sound_rate("a", 1.5);
        m.set_sound_volume("a", 0.4);
        let of = |m: &Mixer, id| m.voices().into_iter().find(|v| v.id == id).unwrap();
        for id in [a1, a2] {
            let v = of(&m, id);
            assert_eq!((v.rate, v.volume), (1.5, 0.4));
        }
        let v = of(&m, b);
        assert_eq!(
            (v.rate, v.volume),
            (1.0, 1.0),
            "another sound is left alone"
        );
        // Out of range, like for one voice.
        m.set_sound_rate("a", 9.0);
        assert_eq!(of(&m, a1).rate, 2.0);
    }

    #[test]
    fn an_audition_never_reaches_the_others() {
        let mut m = Mixer {
            running: [true; BUSES],
            ..Default::default()
        };
        let id = m.start("s", "t", pcm(4800, 0.5), 1.0, 1.0, None).unwrap();
        m.make_local(id.unwrap());
        let mut heard = [[0f32; 960]; BUSES];
        for (bus, out) in heard.iter_mut().enumerate() {
            m.render(bus, out, RATE);
        }
        assert!(heard[MONITOR].iter().any(|&s| s != 0.0));
        // Not the others, and not an output added beside them (a stream, speakers).
        for out in &heard[CABLE..] {
            assert!(out.iter().all(|&s| s == 0.0));
        }
    }

    #[test]
    fn a_source_is_taken_only_where_it_is_sent() {
        use crate::model::Sends;
        let mut m = Mixer::default();
        m.routes.voice = Sends::OTHERS;
        let mut both = Sends::OTHERS;
        both.set(FIRST_ADDED, true);
        m.routes.app = both;
        m.routes.sounds = Sends::NONE;
        // Your voice goes to the others only; the application to them and to the first added one.
        assert_eq!(m.targets(MONITOR).voice, 0.0);
        assert_eq!(m.targets(CABLE).voice, 1.0);
        assert_eq!(m.targets(FIRST_ADDED).voice, 0.0);
        assert_eq!(m.targets(FIRST_ADDED).app, 1.0);
        assert_eq!(m.targets(FIRST_ADDED + 1).app, 0.0);
        // The sounds are sent nowhere; their volume is still known, for the chime.
        assert_eq!(m.targets(MONITOR).sounds, 0.0);
        assert_eq!(m.targets(MONITOR).level, 0.8);
    }

    #[test]
    fn a_solo_changes_your_headphones_only() {
        // The default routes: your voice goes to the others, not to your headphones.
        let mut m = Mixer::default();
        m.solo[STRIP_VOICE] = true;
        // In your headphones the voice alone, though it is not sent there; what the others hear
        // is untouched.
        assert_eq!(m.targets(MONITOR).voice, 1.0);
        assert_eq!(m.targets(MONITOR).sounds, 0.0);
        assert_eq!(m.targets(CABLE).sounds, 1.0);
        assert_eq!(m.targets(CABLE).voice, 1.0);
        m.solo = [false; STRIPS];
        assert_eq!(m.targets(MONITOR).sounds, 0.8);
    }

    #[test]
    fn a_muted_output_takes_nothing_but_keeps_its_volume() {
        let mut m = Mixer::default();
        m.bus_volume[CABLE] = 0.5;
        assert_eq!(m.targets(CABLE).bus, 0.5);
        m.bus_muted[CABLE] = true;
        assert_eq!(m.targets(CABLE).bus, 0.0);
        m.bus_muted[CABLE] = false;
        assert_eq!(m.targets(CABLE).bus, 0.5);
    }

    #[test]
    fn voices_play_to_the_end_then_disappear() {
        let mut m = mixer();
        let id = m
            .start("s", "t", pcm(1000, 0.4), 1.0, 1.0, None)
            .unwrap()
            .unwrap();
        let mut out = vec![0f32; 600 * 2];
        m.render(MONITOR, &mut out, RATE);
        assert!((out[0] - 0.2).abs() < 1e-4, "normalized: 0.4 * gain 0.5");
        assert_eq!(m.voices()[0].id, id);
        assert!((m.voices()[0].position - 600.0 / 48000.0).abs() < 1e-9);
        out.fill(0.0);
        m.render(MONITOR, &mut out, RATE);
        assert!(
            out[2 * 399] != 0.0 && out[2 * 400] == 0.0,
            "stops after the last frame"
        );
        assert!(m.voices().is_empty());
        assert_eq!(m.take_retired().len(), 1, "its sound, freed by the caller");
        assert!(m.take_retired().is_empty());
    }

    #[test]
    fn a_trimmed_voice_plays_only_its_part() {
        let mut m = mixer();
        let id = m
            .start("s", "t", pcm(48000, 0.4), 1.0, 1.0, None)
            .unwrap()
            .unwrap();
        m.trim(id, 0.25, Some(0.5));
        assert!((m.voices()[0].duration - 0.25).abs() < 1e-9);
        assert_eq!(m.voices()[0].position, 0.0);
        let mut out = vec![0f32; 6000 * 2];
        m.render(MONITOR, &mut out, RATE);
        assert!(
            out[0] == 0.0 && (out[2 * 1000] - 0.2).abs() < 1e-4,
            "fades in"
        );
        assert!((m.voices()[0].position - 0.125).abs() < 1e-9);
        m.set_loop(id, true);
        m.render(MONITOR, &mut out, RATE);
        assert!(m.voices()[0].position < 1e-9, "loops back to the cut start");
        m.set_loop(id, false);
        m.render(MONITOR, &mut vec![0f32; 12000 * 2], RATE);
        assert!(m.voices().is_empty(), "ends at the cut end");
        // Cuts that make no sense for this file are ignored.
        let id = m
            .start("s", "t", pcm(4800, 0.4), 1.0, 1.0, None)
            .unwrap()
            .unwrap();
        m.trim(id, 5.0, None);
        assert!((m.voices()[0].duration - 0.1).abs() < 1e-9);
    }

    #[test]
    fn a_chime_is_short_and_is_not_a_voice() {
        let mut m = Mixer::default();
        m.ring_chime(true);
        let mut out = vec![0f32; 4800 * 2];
        m.render_chime(&mut out, RATE, 1.0);
        assert!(out.iter().any(|&s| s.abs() > 0.1) && m.voices().is_empty());
        out.fill(0.0);
        m.render_chime(&mut out, RATE, 1.0);
        assert!(out[2 * 1920..].iter().all(|&s| s == 0.0), "140 ms in all");
        out.fill(0.0);
        m.render_chime(&mut out, RATE, 1.0);
        assert!(out.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn speed_and_output_rate_set_the_step() {
        let mut m = mixer();
        let id = m
            .start("s", "t", pcm(48000, 0.1), 1.0, 2.0, None)
            .unwrap()
            .unwrap();
        m.render(MONITOR, &mut vec![0f32; 4800 * 2], 24000);
        // 4800 output frames at 24 kHz, double speed: 4 x 4800 source frames.
        assert!((m.voices()[0].position - 19200.0 / 48000.0).abs() < 1e-9);
        m.seek(id, 0.5);
        assert!((m.voices()[0].position - 0.5).abs() < 1e-9);
    }

    #[test]
    fn stop_fades_out_and_the_voice_count_is_capped() {
        let mut m = mixer();
        m.max_voices = 2;
        let a = m
            .start("a", "a", pcm(48000, 0.5), 1.0, 1.0, None)
            .unwrap()
            .unwrap();
        m.start("b", "b", pcm(48000, 0.5), 1.0, 1.0, None).unwrap();
        m.start("c", "c", pcm(48000, 0.5), 1.0, 1.0, None).unwrap();
        let ids: Vec<String> = m.voices().into_iter().map(|v| v.sound_id).collect();
        assert_eq!(ids, ["b", "c"], "the oldest made room");
        assert!(m.voices().iter().all(|v| v.id != a));
        let waiting = m.prepare("d", false);
        m.fade_out_all(0.0);
        assert!(m.voices().is_empty());
        let mut out = vec![0f32; 4800 * 2];
        m.render(MONITOR, &mut out, RATE);
        assert!(out[0] > 0.0 && out[2 * 4799].abs() < 1e-3, "fade, no click");
        assert!(m.voices.is_empty(), "removed once silent");
        assert_eq!(
            m.start("d", "d", pcm(10, 0.5), 1.0, 1.0, Some(waiting)),
            Ok(None),
            "stop_all cancels pending starts"
        );
    }

    #[test]
    fn stopping_everything_brings_the_sounds_down_over_a_third_of_a_second() {
        let mut m = mixer();
        let playing = m
            .start("a", "a", pcm(96000, 0.4), 1.0, 1.0, None)
            .unwrap()
            .unwrap();
        let looping = m
            .start("b", "b", pcm(96000, 0.4), 1.0, 1.0, None)
            .unwrap()
            .unwrap();
        m.set_loop(looping, true);
        let paused = m
            .start("c", "c", pcm(96000, 0.4), 1.0, 1.0, None)
            .unwrap()
            .unwrap();
        m.set_paused(paused, true);
        let _ = playing;
        // A moment of playing: the paused voice has gone quiet, the other two are heard.
        m.render(MONITOR, &mut vec![0f32; 4800 * 2], RATE);
        let waiting = m.prepare("d", false);
        m.fade_out_all(STOP_FADE);
        assert!(m.voices().is_empty(), "gone from the list at once");
        // 0.1 s in: two thirds of the way left, on a straight line (two voices at 0.2 each).
        let mut out = vec![0f32; 4800 * 2];
        m.render(MONITOR, &mut out, RATE);
        let line = |frame: usize| 0.4 * (1.0 - frame as f32 / 14400.0);
        for frame in [0usize, 2400, 4799] {
            let heard = out[2 * frame];
            assert!(
                (heard - line(frame)).abs() < 0.02,
                "frame {frame}: {heard} against {}",
                line(frame)
            );
        }
        // Still there, going down: no cut, no click.
        assert!(m.voices.len() >= 2);
        let mut last = out[2 * 4799];
        for _ in 0..2 {
            out.fill(0.0);
            m.render(MONITOR, &mut out, RATE);
            assert!(out[0] <= last + 1e-4 && out[0] > 0.0 || m.voices.is_empty());
            last = out[2 * 4799];
        }
        // After 0.3 s every voice is removed: the playing one, the looping one, the paused one.
        out.fill(0.0);
        m.render(MONITOR, &mut out, RATE);
        assert!(m.voices.is_empty(), "removed once down");
        assert_eq!(m.take_retired().len(), 3);
        // And a sound still decoding does not start afterwards.
        let late = m.start("d", "d", pcm(10, 0.5), 1.0, 1.0, Some(waiting));
        assert_eq!(late, Ok(None));
    }

    #[test]
    fn a_single_stop_stays_short() {
        let mut m = mixer();
        let id = m
            .start("a", "a", pcm(96000, 0.4), 1.0, 1.0, None)
            .unwrap()
            .unwrap();
        m.stop(id);
        let mut out = vec![0f32; 4800 * 2];
        m.render(MONITOR, &mut out, RATE);
        assert!(m.voices.is_empty(), "down within 0.1 s");
        assert!(out[2 * 4799].abs() < 1e-3);
    }

    #[test]
    fn a_sound_fades_in_and_out_at_its_ends() {
        let mut m = mixer();
        let id = m
            .start("s", "t", pcm(48000, 0.4), 1.0, 1.0, None)
            .unwrap()
            .unwrap();
        m.set_fades(id, 0.2, 0.2);
        let mut out = vec![0f32; 48000 * 2];
        m.render(MONITOR, &mut out, RATE);
        let at = |t: f32| out[2 * (t * 48000.0) as usize];
        assert!(at(0.0).abs() < 1e-3, "starts silent");
        assert!((at(0.1) - 0.1).abs() < 0.005, "half way up: {}", at(0.1));
        assert!((at(0.2) - 0.2).abs() < 0.005 && (at(0.5) - 0.2).abs() < 1e-3);
        assert!((at(0.9) - 0.1).abs() < 0.005, "half way down: {}", at(0.9));
        assert!(at(0.999) < 0.01, "ends silent");
        // Fades that together are longer than the part shrink to fit it.
        let id = m
            .start("s", "t", pcm(4800, 0.4), 1.0, 1.0, None)
            .unwrap()
            .unwrap();
        m.set_fades(id, 5.0, 5.0);
        out.fill(0.0);
        m.render(MONITOR, &mut out[..4800 * 2], RATE);
        assert!(out[..4800 * 2].iter().all(|s| s.abs() <= 0.2 + 1e-3));
        assert!(out[2 * 2400] > 0.0 && out[2 * 2400] < 0.2);
    }

    #[test]
    fn a_looping_sound_fades_in_once_and_never_fades_out() {
        let mut m = mixer();
        let id = m
            .start("s", "t", pcm(4800, 0.4), 1.0, 1.0, None)
            .unwrap()
            .unwrap();
        m.set_fades(id, 0.05, 0.05);
        m.set_loop(id, true);
        let mut out = vec![0f32; 4800 * 2];
        m.render(MONITOR, &mut out, RATE);
        assert!(out[0].abs() < 1e-3, "first pass: fades in");
        // The end of the first pass is not faded, and the second pass is at full volume at once:
        // a loop that dipped at every turn would be a tremolo.
        assert!((out[2 * 4799] - 0.2).abs() < 0.01, "no fade-out in a loop");
        out.fill(0.0);
        m.render(MONITOR, &mut out, RATE);
        assert!((out[0] - 0.2).abs() < 0.01, "second pass: {}", out[0]);
        // Without the loop, the same sound fades out at its end.
        m.set_loop(id, false);
        out.fill(0.0);
        m.render(MONITOR, &mut out, RATE);
        assert!(out[2 * 4700] < 0.01 || m.voices.is_empty());
    }

    #[test]
    fn pause_holds_the_position_and_loop_wraps() {
        let mut m = mixer();
        let id = m
            .start("s", "t", pcm(6000, 0.5), 1.0, 1.0, None)
            .unwrap()
            .unwrap();
        m.set_paused(id, true);
        let mut out = vec![0f32; 4800 * 2];
        m.render(MONITOR, &mut out, RATE);
        let held = m.voices()[0].position;
        m.render(MONITOR, &mut out, RATE);
        assert_eq!(m.voices()[0].position, held);
        m.set_paused(id, false);
        m.set_loop(id, true);
        m.render(MONITOR, &mut out, RATE);
        assert_eq!(m.voices().len(), 1, "a looping voice never ends");
        assert!(m.voices()[0].position < held, "wrapped to the start");
        m.toggle_pause_all();
        assert!(m.voices()[0].paused);
        m.toggle_pause_all();
        assert!(!m.voices()[0].paused);
    }

    #[test]
    fn nothing_starts_without_an_output() {
        let mut m = Mixer::default();
        assert!(m.start("s", "t", pcm(10, 0.5), 1.0, 1.0, None).is_err());
        let mut m = mixer();
        m.start("s", "t", pcm(48000, 0.5), 1.0, 1.0, None).unwrap();
        m.set_running(MONITOR, false);
        assert!(
            m.voices().is_empty(),
            "a voice whose only bus stopped is gone"
        );
    }

    #[test]
    fn a_sound_still_being_read_can_be_stopped_like_one_that_plays() {
        let mut m = mixer();
        let playing = m.start("a", "a", pcm(4800, 0.5), 1.0, 1.0, None);
        let (b, c) = (m.prepare("b", false), m.prepare("c", true));
        let ids: Vec<u64> = m.active().iter().map(|a| a.id).collect();
        assert_eq!(ids, [playing.unwrap().unwrap(), b, c]);
        m.stop(b);
        m.stop_local("c");
        assert_eq!(m.active().len(), 1);
        for id in [b, c] {
            let late = m.start("x", "x", pcm(4800, 0.5), 1.0, 1.0, Some(id));
            assert_eq!(late, Ok(None));
        }
        let d = m.prepare("d", false);
        let started = m.start("d", "d", pcm(4800, 0.5), 1.0, 1.0, Some(d));
        assert_eq!(started, Ok(Some(d)), "it keeps its id");
        assert_eq!(m.active().len(), 2);
    }

    #[test]
    fn a_sound_played_faster_than_it_is_decoded_waits_for_the_rest() {
        let pcm = Arc::new(Pcm::part(&[0.4; 2000], 0.5, 3000));
        let mut m = mixer();
        let id = m
            .start("s", "t", pcm.clone(), 1.0, 1.0, None)
            .unwrap()
            .unwrap();
        assert!((m.voices()[0].duration - 3000.0 / 48000.0).abs() < 1e-9);
        let mut out = vec![0f32; 1500 * 2];
        m.render(MONITOR, &mut out, RATE);
        assert!((out[2 * 900] - 0.2).abs() < 1e-3 && out[2 * 1100] == 0.0);
        m.seek(id, 1.0);
        assert!(
            m.voices()[0].position < 1000.0 / 48000.0,
            "not where nothing is"
        );
        m.render(MONITOR, &mut out, RATE);
        assert_eq!(m.voices().len(), 1, "still there");
        pcm.finish_at(0.25);
        m.render(MONITOR, &mut out, RATE);
        assert!(m.voices().is_empty(), "ends where the sound does");
    }

    #[test]
    fn the_loudness_found_at_the_end_comes_in_smoothly() {
        let pcm = Arc::new(Pcm::part(&vec![0.4; 96000 * 2], 0.5, 96000));
        let mut m = mixer();
        m.start("s", "t", pcm.clone(), 1.0, 1.0, None).unwrap();
        let mut out = vec![0f32; 480 * 2];
        m.render(MONITOR, &mut out, RATE);
        assert!((out[958] - 0.2).abs() < 1e-3);
        pcm.finish_at(0.25);
        let mut last = out[958];
        for _ in 0..190 {
            out.fill(0.0);
            m.render(MONITOR, &mut out, RATE);
            assert!(last - out[958] < 0.01, "no jump");
            last = out[958];
        }
        assert!((last - 0.1).abs() < 2e-3, "{last}");
    }

    #[test]
    #[ignore = "timed: run in release"]
    fn speed_of_the_mixing() {
        let mut m = mixer();
        let sound = pcm(48000 * 60, 0.2);
        for _ in 0..16 {
            m.start("s", "t", sound.clone(), 0.1, 1.0, None).unwrap();
        }
        let mut out = vec![0f32; 480 * 2];
        let mut times: Vec<_> = (0..2000)
            .map(|_| {
                let start = std::time::Instant::now();
                m.render(MONITOR, &mut out, RATE);
                start.elapsed()
            })
            .collect();
        times.sort_unstable();
        println!("16 sons, 10 ms : {:?}", times[1000]);
        assert!(times[1000] < std::time::Duration::from_micros(1000));
    }
}
