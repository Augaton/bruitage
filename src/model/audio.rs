// What the audio side asks of the model: the loudness of a sound, and what playing it again does.

use super::*;

/// Peak and gated RMS of interleaved samples (50 ms blocks, blocks quieter than -50 dBFS
/// ignored, so silence around a short sound does not drag its loudness down).
pub fn analyse(samples: &[f32], channels: usize, rate: u32) -> (f32, f32) {
    let frames = samples.len() / channels.max(1);
    let block = ((rate as f64 * 0.05).round() as usize).max(1);
    let gate = 10f64.powf(-50.0 / 10.0);
    let mut peak = 0f32;
    let (mut gated_sum, mut gated_blocks) = (0f64, 0u32);
    let mut start = 0;
    while start < frames {
        let end = frames.min(start + block);
        let chunk = &samples[start * channels..end * channels];
        let mut sum = 0f64;
        for &v in chunk {
            sum += f64::from(v) * f64::from(v);
            peak = peak.max(v.abs());
        }
        let mean_square = sum / chunk.len() as f64;
        if mean_square > gate {
            gated_sum += mean_square;
            gated_blocks += 1;
        }
        start = end;
    }
    let rms = if gated_blocks > 0 {
        (gated_sum / f64::from(gated_blocks)).sqrt() as f32
    } else {
        0.0
    };
    (peak, rms)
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
