// What the audio side asks of the model: the loudness of a sound, and what playing it again does.

use super::*;

/// Peak and gated RMS of the samples of a sound, given as they come (50 ms blocks, blocks quieter
/// than -50 dBFS ignored, so silence around a short sound does not drag its loudness down).
#[derive(Clone)]
pub struct Loudness {
    block: usize, // samples of a block, every channel counted
    filled: usize,
    sum: f64,
    peak: f32,
    gated_sum: f64,
    gated_blocks: u32,
}

impl Loudness {
    pub fn new(channels: usize, rate: u32) -> Loudness {
        Loudness {
            block: ((f64::from(rate) * 0.05).round() as usize).max(1) * channels.max(1),
            filled: 0,
            sum: 0.0,
            peak: 0.0,
            gated_sum: 0.0,
            gated_blocks: 0,
        }
    }

    pub fn push(&mut self, v: f32) {
        self.sum += f64::from(v) * f64::from(v);
        self.peak = self.peak.max(v.abs());
        self.filled += 1;
        if self.filled == self.block {
            self.end_block();
        }
    }

    fn end_block(&mut self) {
        const GATE: f64 = 1e-5; // -50 dB, as a mean square
        let mean_square = self.sum / self.filled.max(1) as f64;
        if mean_square > GATE {
            self.gated_sum += mean_square;
            self.gated_blocks += 1;
        }
        (self.filled, self.sum) = (0, 0.0);
    }

    /// (peak, RMS)
    pub fn finish(mut self) -> (f32, f32) {
        if self.filled > 0 {
            self.end_block();
        }
        let rms = if self.gated_blocks > 0 {
            (self.gated_sum / f64::from(self.gated_blocks)).sqrt() as f32
        } else {
            0.0
        };
        (self.peak, rms)
    }
}

/// Gain that brings a sound to -18 dBFS RMS without pushing its peak past 0 dBFS, capped at +12 dB.
pub fn normalize_gain(peak: f32, rms: f32) -> f32 {
    if rms.is_nan() || peak.is_nan() || rms <= 0.0 || peak <= 0.0 {
        return 1.0;
    }
    (10f32.powf(-18.0 / 20.0) / rms).min(1.0 / peak).min(4.0)
}

// ---------- Playback decisions ----------

pub fn effective_mode(sound: &Sound, settings: &Settings) -> Mode {
    if sound.mode == Mode::Default {
        settings.default_mode
    } else {
        sound.mode
    }
}

/// Which voices to stop, and whether to start a new one, when a sound is triggered.
pub fn plan_play(mode: Mode, same_sound: &[u64], all: &[u64], exclusive: bool) -> (Vec<u64>, bool) {
    if mode == Mode::Toggle && !same_sound.is_empty() {
        return (same_sound.to_vec(), false);
    }
    if exclusive {
        return (all.to_vec(), true);
    }
    if mode == Mode::Restart {
        return (same_sound.to_vec(), true);
    }
    (Vec::new(), true)
}

/// A category's hotkey: one of its sounds at random (`seed` is any random number), never the
/// one played last time while there is another.
pub fn pick_random<'a>(ids: &[&'a str], last: Option<&str>, seed: u64) -> Option<&'a str> {
    let pool: Vec<&str> = ids
        .iter()
        .copied()
        .filter(|id| ids.len() < 2 || Some(*id) != last)
        .collect();
    if pool.is_empty() {
        return None;
    }
    Some(pool[(seed % pool.len() as u64) as usize])
}
