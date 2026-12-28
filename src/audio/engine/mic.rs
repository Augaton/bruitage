// Your voice and the captured application on the virtual cable: the pipe from the capturing
// thread, its gate, its filter, and the microphones added next to it.

use super::*;

pub(super) const MIC_TARGET: f64 = 0.03 * RATE as f64; // buffered frames the reader aims for
pub(super) const APP_TARGET: f64 = 0.06 * RATE as f64; // more margin: music shows every gap
const MIC_MAX: usize = (0.2 * RATE as f64) as usize;

/// Your voice or the captured application, stereo at 48 kHz, from the capturing thread to the
/// cable's.
pub(super) struct MicPipe {
    pub(super) active: AtomicBool,
    target: f64, // buffered frames the reader aims for
    pub(super) buf: Mutex<MicBuf>,
}

#[derive(Default)]
pub(super) struct MicBuf {
    pub(super) data: VecDeque<[f32; 2]>,
    pos: f64,
    primed: bool, // enough buffered to start reading
}

impl MicPipe {
    pub(super) fn new(target: f64) -> MicPipe {
        MicPipe {
            active: AtomicBool::new(false),
            target,
            buf: Mutex::default(),
        }
    }

    pub(super) fn reset(&self, active: bool) {
        *lock(&self.buf) = MicBuf::default();
        self.active.store(active, Ordering::Relaxed);
    }

    /// Forgets what is buffered, and stays as active as it was.
    pub(super) fn flush(&self) {
        *lock(&self.buf) = MicBuf::default();
    }

    pub(super) fn push(&self, frames: impl Iterator<Item = [f32; 2]>) {
        let mut b = lock(&self.buf);
        b.data.extend(frames);
        if b.data.len() > MIC_MAX {
            let excess = b.data.len() - self.target as usize;
            b.data.drain(..excess);
            b.pos = 0.0;
        }
    }

    /// Reads at `out_rate`, a little faster or slower to follow the drift between the
    /// microphone's clock and the output's.
    pub(super) fn pull(&self, out: &mut [[f32; 2]], out_rate: u32) {
        let mut b = lock(&self.buf);
        let fill = b.data.len() as f64 - b.pos;
        if !b.primed && fill < self.target {
            out.fill([0.0; 2]);
            return;
        }
        b.primed = true;
        let adjust = (1.0 + (fill - self.target) / self.target * 0.005).clamp(0.99, 1.01);
        let step = f64::from(RATE) / f64::from(out_rate) * adjust;
        for o in out.iter_mut() {
            let i0 = b.pos as usize;
            if i0 + 1 >= b.data.len() {
                *o = [0.0; 2];
                b.primed = false; // ran dry: wait for a fresh margin
                continue;
            }
            let frac = (b.pos - i0 as f64) as f32;
            let (from, to) = (b.data[i0], b.data[i0 + 1]);
            *o = std::array::from_fn(|c| from[c] + (to[c] - from[c]) * frac);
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
pub(super) struct Fan {
    pub(super) pipes: [Arc<MicPipe>; BUSES],
}

impl Fan {
    pub(super) fn new(target: f64) -> Fan {
        Fan {
            pipes: std::array::from_fn(|_| Arc::new(MicPipe::new(target))),
        }
    }

    pub(super) fn reset(&self, active: bool) {
        for p in &self.pipes {
            p.reset(active);
        }
    }

    /// Adds a microphone's sound, the same on both sides.
    pub(super) fn push(&self, mono: &[f32]) {
        self.push_frames(mono.iter().map(|&s| [s, s]));
    }

    pub(super) fn push_stereo(&self, stereo: &[f32]) {
        self.push_frames(stereo.as_chunks::<2>().0.iter().copied());
    }

    fn push_frames(&self, frames: impl Iterator<Item = [f32; 2]> + Clone) {
        for p in &self.pipes {
            if p.active.load(Ordering::Relaxed) {
                p.push(frames.clone());
            }
        }
    }
}

/// Closes the microphone when RNNoise hears no voice: what is left of keyboard clicks, doors and
/// hiss goes with it. native/gate.h does the same in the microphone filter: keep in step.
pub(super) struct VoiceGate {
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
    pub(super) fn run(&mut self, frame: &mut [f32], probability: f32, strict: bool) {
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
pub(super) struct MicInput {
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
    pub(super) fn new(
        rate: u32,
        channels: usize,
        noise_suppression: Option<u8>,
        fan: Arc<Fan>,
    ) -> MicInput {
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

    pub(super) fn push(&mut self, data: &[f32]) {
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
pub(super) fn silence_in(gap: Duration, incoming: usize) -> usize {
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
pub(super) fn remember(history: &mut VecDeque<f32>, data: &[f32], limit: usize) {
    let data = &data[data.len().saturating_sub(limit)..];
    let excess = (history.len() + data.len()).saturating_sub(limit);
    history.drain(..excess);
    history.extend(data);
}
