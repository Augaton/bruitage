// File -> 48 kHz stereo PCM, the rate every output and the microphone filter run at.
use std::fs::File;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, OnceLock};

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Indexing, Resampler};
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

use crate::model::{Loudness, normalize_gain};

pub const RATE: u32 = 48000;
pub const AUDIO_EXT: [&str; 10] = [
    "mp3", "wav", "ogg", "oga", "opus", "m4a", "aac", "flac", "webm", "aiff",
];
const MAX_AUDIO_BYTES: u64 = 512 * 1024 * 1024;
const MAX_MINUTES: u64 = 20; // a small compressed file can unpack to hours: 230 MB at most
const RATES: std::ops::RangeInclusive<u32> = 8000..=384_000;
const SILENCE: f32 = 0.003_16; // -50 dBFS
const PRE_ROLL: usize = RATE as usize / 200; // 5 ms kept before the first sound, for the attack

/// Symphonia's decoders, and libopus for Opus (Discord voice messages, YouTube's webm), which
/// Symphonia does not decode.
static CODECS: LazyLock<CodecRegistry> = LazyLock::new(|| {
    let mut codecs = CodecRegistry::new();
    symphonia::default::register_enabled_codecs(&mut codecs);
    codecs.register_audio_decoder::<symphonia_adapter_libopus::OpusDecoder>();
    codecs
});

const CHUNK: usize = 1 << 16;
/// What is decoded before a long sound can start: enough to know roughly how loud it is.
const HEAD_START: usize = 10 * RATE as usize;
const MAX_CHUNKS: usize = (MAX_MINUTES as usize * 60 * RATE as usize).div_ceil(CHUNK) + 1;

/// Decoded sound: interleaved stereo at RATE, kept in 16 bits (half the memory of floats, CD
/// quality), and the gain that evens out its loudness. A long one can be played while the rest is
/// still being decoded: its chunks are only ever added.
pub struct Pcm {
    chunks: Box<[OnceLock<Box<[i16]>>]>,
    ready: AtomicUsize,
    complete: AtomicBool,
    gain: AtomicU32,
    expected: usize,
}

impl Pcm {
    #[cfg(test)]
    pub fn new(stereo: &[f32], gain: f32) -> Pcm {
        let samples: Vec<i16> = stereo.iter().map(|&s| to_i16(s)).collect();
        Pcm::whole(in_chunks(&samples), gain)
    }

    #[cfg(test)]
    pub fn part(stereo: &[f32], gain: f32, expected: usize) -> Pcm {
        Pcm {
            complete: AtomicBool::new(false),
            expected,
            ..Pcm::new(stereo, gain)
        }
    }

    #[cfg(test)]
    pub fn finish_at(&self, gain: f32) {
        self.set_gain(gain);
        self.end();
    }

    fn whole(chunks: Vec<Box<[i16]>>, gain: f32) -> Pcm {
        let ready = chunks.iter().map(|c| c.len() / 2).sum();
        Pcm {
            chunks: chunks.into_iter().map(OnceLock::from).collect(),
            ready: AtomicUsize::new(ready),
            complete: AtomicBool::new(true),
            gain: AtomicU32::new(gain.to_bits()),
            expected: ready,
        }
    }

    fn growing(expected: usize) -> Pcm {
        Pcm {
            chunks: (0..MAX_CHUNKS).map(|_| OnceLock::new()).collect(),
            ready: AtomicUsize::new(0),
            complete: AtomicBool::new(false),
            gain: AtomicU32::new(1f32.to_bits()),
            expected,
        }
    }

    fn add(&self, chunk: Box<[i16]>) -> Result<(), String> {
        let ready = self.frames();
        let frames = chunk.len() / 2;
        self.chunks
            .get(ready / CHUNK)
            .and_then(|slot| slot.set(chunk).ok())
            .ok_or_else(too_long)?;
        self.ready.store(ready + frames, Ordering::Release);
        Ok(())
    }

    fn end(&self) {
        self.complete.store(true, Ordering::Release);
    }

    /// Whether all of it is there. Read it before `frames`, which then is the final length.
    pub fn complete(&self) -> bool {
        self.complete.load(Ordering::Acquire)
    }

    pub fn gain(&self) -> f32 {
        f32::from_bits(self.gain.load(Ordering::Relaxed))
    }

    fn set_gain(&self, gain: f32) {
        self.gain.store(gain.to_bits(), Ordering::Relaxed);
    }

    /// A frame before `frames()`.
    pub fn frame(&self, i: usize) -> [f32; 2] {
        let Some(chunk) = self.chunks[i / CHUNK].get() else {
            return [0.0; 2];
        };
        let at = i % CHUNK * 2;
        [
            f32::from(chunk[at]) / 32767.0,
            f32::from(chunk[at + 1]) / 32767.0,
        ]
    }

    /// The frames decoded so far: all of them once `complete`.
    pub fn frames(&self) -> usize {
        self.ready.load(Ordering::Acquire)
    }

    /// The length its file announces, until it is known.
    pub fn expected_frames(&self) -> usize {
        self.expected.max(self.frames())
    }

    fn samples(&self) -> impl Iterator<Item = i16> {
        self.chunks
            .iter()
            .map_while(OnceLock::get)
            .flat_map(|c| c.iter().copied())
    }

    pub fn duration(&self) -> f64 {
        self.frames() as f64 / f64::from(RATE)
    }

    /// The loudest sample of each of `n` equal slices, 0 to 1, the loudest slice brought to 1.
    pub fn peaks(&self, n: usize) -> Vec<f32> {
        let size = self.frames().div_ceil(n.max(1)).max(1) * 2;
        let mut peaks = vec![0f32; (self.frames() * 2).div_ceil(size)];
        for (i, s) in self.samples().enumerate() {
            let peak = &mut peaks[i / size];
            *peak = peak.max(f32::from(s.unsigned_abs()));
        }
        let top = peaks.iter().copied().fold(1.0, f32::max);
        peaks.iter_mut().for_each(|p| *p /= top);
        peaks
    }

    /// The part from `start` to `end` seconds as a WAV file, faded over 5 ms where it was cut,
    /// and over `fade_in` and `fade_out` seconds at its ends, as the sound plays. A part that
    /// does not fit the sound gives all of it, as when playing.
    pub fn wav_between(
        &self,
        start: f64,
        end: Option<f64>,
        fade_in: f64,
        fade_out: f64,
    ) -> Vec<u8> {
        const FADE: usize = RATE as usize / 200;
        let frames = self.frames();
        let at = |t: f64| ((t * f64::from(RATE)).max(0.0) as usize).min(frames);
        let (mut first, mut last) = (at(start), end.map_or(frames, at));
        if last <= first {
            (first, last) = (0, frames);
        }
        let length = last - first;
        let seconds = |s: f64| ((s * f64::from(RATE)).max(0.0) as usize).min(length);
        let fade_in = seconds(fade_in);
        let fade_out = seconds(fade_out).min(length - fade_in);
        let (in_len, out_len) = (
            if first > 0 {
                fade_in.max(FADE)
            } else {
                fade_in
            },
            if last < frames {
                fade_out.max(FADE)
            } else {
                fade_out
            },
        );
        let mut stereo = Vec::with_capacity(length * 2);
        for i in first..last {
            let mut gain = 1.0;
            if in_len > 0 {
                gain *= ((i - first) as f32 / in_len as f32).min(1.0);
            }
            if out_len > 0 {
                gain *= ((last - i) as f32 / out_len as f32).min(1.0);
            }
            stereo.extend(self.frame(i).map(|s| s * gain));
        }
        wav(&stereo)
    }

    pub fn bytes(&self) -> usize {
        self.frames() * 4
    }
}

fn in_chunks(samples: &[i16]) -> Vec<Box<[i16]>> {
    samples.chunks(CHUNK * 2).map(Box::from).collect()
}

fn too_long() -> String {
    format!("son trop long (plus de {MAX_MINUTES} minutes)")
}

fn to_i16(s: f32) -> i16 {
    (s.clamp(-1.0, 1.0) * 32767.0).round() as i16
}

/// An audio file the app may open: on a drive (C:\...) or a network share (\\server\share\...),
/// with an audio extension. Device paths (\\.\pipe\x.mp3, \\?\...) are refused: opening one
/// from a crafted library could hang a thread or reach a device.
pub fn is_audio_path(p: &Path) -> bool {
    local_or_share(p)
        && p.is_absolute()
        && p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| AUDIO_EXT.contains(&e.to_lowercase().as_str()))
}

#[cfg(windows)]
fn local_or_share(p: &Path) -> bool {
    use std::path::{Component, Prefix};
    matches!(p.components().next(), Some(Component::Prefix(px)) if matches!(px.kind(), Prefix::Disk(_) | Prefix::UNC(..)))
}

#[cfg(not(windows))]
fn local_or_share(_: &Path) -> bool {
    true
}

/// Reads a whole audio file. A bug of the decoder on a damaged file is an error like any other: it
/// must not take down the thread that asked (the audio control, the preloader, a download).
pub fn decode(path: &str) -> Result<Arc<Pcm>, String> {
    decode_live(path, |_| {})
}

/// The same, and hands a long sound to `progress` as soon as it can start, then each time more of it
/// is there.
pub fn decode_live(path: &str, progress: impl FnMut(&Arc<Pcm>)) -> Result<Arc<Pcm>, String> {
    let mut kept = Kept::new(progress);
    let result = catch_unwind(AssertUnwindSafe(|| read(path, &mut kept)))
        .unwrap_or_else(|_| Err("fichier illisible".into()));
    match result {
        Ok(()) => kept.finish(),
        Err(e) => {
            if let Some(pcm) = &kept.live {
                pcm.end();
            }
            Err(e)
        }
    }
}

fn read<P: FnMut(&Arc<Pcm>)>(path: &str, kept: &mut Kept<P>) -> Result<(), String> {
    if !is_audio_path(Path::new(path)) {
        return Err("fichier audio refusé".into());
    }
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > MAX_AUDIO_BYTES {
        return Err(format!("fichier trop gros ({} Mo)", size / 1_000_000));
    }
    let file = File::open(path).map_err(|e| e.to_string())?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = Path::new(path).extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let mut format = symphonia::default::get_probe()
        .probe(
            &hint,
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|_| "format non reconnu".to_string())?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or("aucune piste audio")?;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or("aucune piste audio")?;
    let mut decoder = CODECS
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(|_| "codec non pris en charge".to_string())?;
    let track_id = track.id;
    let announced = track.num_frames;

    // Each packet is brought at once to what is kept, 16-bit stereo at RATE: the floats of a long
    // sound, at the rate of its file, would take five times the memory of the sound.
    let mut resampler: Option<Stream> = None;
    let (mut chunk, mut channels, mut rate, mut frames) = (Vec::<f32>::new(), 0usize, 0u32, 0u64);
    loop {
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e.to_string()),
        };
        if packet.track_id != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(buf) => {
                if channels == 0 {
                    channels = buf.spec().channels().count().max(1);
                    rate = buf.spec().rate();
                    if !RATES.contains(&rate) {
                        return Err(format!("fréquence non prise en charge ({rate} Hz)"));
                    }
                    if rate != RATE {
                        resampler = Some(Stream::new(rate)?);
                    }
                    // What the file says of its length may be wrong: it is only shown until the
                    // end is reached, and one too long is not started before it is refused.
                    if let Some(n) = announced {
                        let seconds = n as f64 / f64::from(rate);
                        kept.expected = (seconds * f64::from(RATE)) as usize;
                        kept.patient = seconds > (MAX_MINUTES * 60) as f64;
                    }
                }
                if buf.spec().channels().count() != channels {
                    continue; // a mid-stream layout change: not worth supporting
                }
                chunk.resize(buf.samples_interleaved(), 0.0);
                buf.copy_to_slice_interleaved(&mut chunk[..]);
                let part = to_stereo(&chunk, channels);
                frames += (part.len() / 2) as u64;
                if frames > MAX_MINUTES * 60 * u64::from(rate) {
                    return Err(too_long());
                }
                match &mut resampler {
                    Some(r) => r.push(&part, kept)?,
                    None => kept.push(&part)?,
                }
            }
            Err(Error::DecodeError(_)) => {} // a damaged packet: skip it
            Err(e) => return Err(e.to_string()),
        }
    }
    if frames == 0 {
        return Err("fichier vide".into());
    }
    if let Some(r) = resampler {
        r.finish(kept)?;
    }
    Ok(())
}

/// A sound being decoded, as it will be kept: without the silence some files start with, which
/// would delay it after the key press. A sound silent all along is kept whole.
struct Kept<P> {
    current: Vec<i16>,
    chunks: Vec<Box<[i16]>>,
    loudness: Option<Loudness>, // from the first sound on
    expected: usize,
    patient: bool,
    live: Option<Arc<Pcm>>,
    progress: P,
}

impl<P: FnMut(&Arc<Pcm>)> Kept<P> {
    fn new(progress: P) -> Kept<P> {
        Kept {
            current: Vec::new(),
            chunks: Vec::new(),
            loudness: None,
            expected: 0,
            patient: false,
            live: None,
            progress,
        }
    }

    /// Out of memory is an error here: `extend` alone would end the app.
    fn add(&mut self, stereo: &[f32]) -> Result<(), String> {
        self.current
            .try_reserve(stereo.len())
            .map_err(|_| "pas assez de mémoire pour ce son")?;
        self.current.extend(stereo.iter().map(|&s| to_i16(s)));
        Ok(())
    }

    /// Adds interleaved stereo at RATE.
    fn push(&mut self, stereo: &[f32]) -> Result<(), String> {
        let mut quiet = 0;
        if self.loudness.is_none() {
            let first = stereo.iter().position(|s| s.abs() > SILENCE);
            quiet = first.map_or(stereo.len(), |i| i / 2 * 2);
            self.add(&stereo[..quiet])?;
            if first.is_none() {
                return Ok(());
            }
            // The start is known now: PRE_ROLL before the first sound, for its attack.
            let silence = self.current.len().saturating_sub(PRE_ROLL * 2);
            self.current.drain(..silence);
            self.current.shrink_to(CHUNK * 2);
            let mut loudness = Loudness::new(2, RATE);
            for &s in &self.current {
                loudness.push(f32::from(s) / 32767.0);
            }
            self.loudness = Some(loudness);
        }
        let mut rest = &stereo[quiet..];
        if let Some(loudness) = &mut self.loudness {
            rest.iter().for_each(|&s| loudness.push(s));
        }
        while !rest.is_empty() {
            let (now, later) = rest.split_at(rest.len().min(CHUNK * 2 - self.current.len()));
            self.add(now)?;
            rest = later;
            if self.current.len() == CHUNK * 2 {
                let chunk = std::mem::take(&mut self.current).into_boxed_slice();
                self.chunk_done(chunk)?;
            }
        }
        Ok(())
    }

    fn chunk_done(&mut self, chunk: Box<[i16]>) -> Result<(), String> {
        if let Some(pcm) = &self.live {
            pcm.add(chunk)?;
            (self.progress)(pcm);
            return Ok(());
        }
        self.chunks.push(chunk);
        if self.patient || self.chunks.len() * CHUNK < HEAD_START {
            return Ok(());
        }
        let pcm = Arc::new(Pcm::growing(self.expected));
        pcm.set_gain(self.gain());
        for chunk in self.chunks.drain(..) {
            pcm.add(chunk)?;
        }
        (self.progress)(&pcm);
        self.live = Some(pcm);
        Ok(())
    }

    fn gain(&self) -> f32 {
        let loudness = self.loudness.clone().map(Loudness::finish);
        let (peak, rms) = loudness.unwrap_or_default();
        normalize_gain(peak, rms)
    }

    fn finish(mut self) -> Result<Arc<Pcm>, String> {
        let gain = self.gain();
        let rest = in_chunks(&self.current);
        let Some(pcm) = self.live else {
            self.chunks.extend(rest);
            return Ok(Arc::new(Pcm::whole(self.chunks, gain)));
        };
        let added = rest.into_iter().try_for_each(|chunk| pcm.add(chunk));
        pcm.set_gain(gain);
        pcm.end();
        added.map(|()| pcm)
    }
}

/// 48 kHz stereo as a 16-bit WAV file.
pub fn wav(stereo: &[f32]) -> Vec<u8> {
    let data = (stereo.len() * 2) as u32;
    let mut file = Vec::with_capacity(44 + stereo.len() * 2);
    file.extend(b"RIFF");
    file.extend((36 + data).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16u32.to_le_bytes()); // size of what follows, up to "data"
    file.extend(1u16.to_le_bytes()); // PCM
    file.extend(2u16.to_le_bytes()); // channels
    file.extend(RATE.to_le_bytes());
    file.extend((RATE * 4).to_le_bytes()); // bytes per second
    file.extend(4u16.to_le_bytes()); // bytes per frame
    file.extend(16u16.to_le_bytes()); // bits per sample
    file.extend(b"data");
    file.extend(data.to_le_bytes());
    for s in stereo {
        file.extend(to_i16(*s).to_le_bytes());
    }
    file
}

fn to_stereo(samples: &[f32], channels: usize) -> Vec<f32> {
    match channels {
        2 => samples.to_vec(),
        1 => samples.iter().flat_map(|&v| [v, v]).collect(),
        // Surround: front left and right only.
        _ => samples
            .chunks_exact(channels)
            .flat_map(|f| [f[0], f[1]])
            .collect(),
    }
}

/// Resampling to RATE of a sound that comes in pieces: what rubato's `process_all` does with a
/// whole one in memory.
struct Stream {
    fft: Fft<f32>,
    pending: Vec<f32>, // interleaved stereo not resampled yet
    out: Vec<f32>,
    delay: usize, // frames the resampler starts with that are not the sound
    taken: usize, // frames given to it
    made: usize,  // frames of the sound it gave back
}

impl Stream {
    fn new(rate: u32) -> Result<Stream, String> {
        let fft = Fft::<f32>::new(rate as usize, RATE as usize, 1024, 2, FixedSync::Input)
            .map_err(|e| e.to_string())?;
        Ok(Stream {
            out: vec![0.0; fft.output_frames_max() * 2],
            delay: fft.output_delay(),
            pending: Vec::new(),
            taken: 0,
            made: 0,
            fft,
        })
    }

    fn push<P: FnMut(&Arc<Pcm>)>(
        &mut self,
        stereo: &[f32],
        kept: &mut Kept<P>,
    ) -> Result<(), String> {
        self.pending.extend(stereo);
        let mut at = 0;
        loop {
            let need = self.fft.input_frames_next();
            if self.pending.len() / 2 - at < need {
                break;
            }
            self.step(at, need, usize::MAX, kept)?;
            at += need;
        }
        self.pending.drain(..at * 2);
        Ok(())
    }

    /// Resamples `frames` frames of `pending` from `at`, silence after them if there are fewer than
    /// it takes, and keeps at most `most` frames of what comes out.
    fn step<P: FnMut(&Arc<Pcm>)>(
        &mut self,
        at: usize,
        frames: usize,
        most: usize,
        kept: &mut Kept<P>,
    ) -> Result<(), String> {
        let input = InterleavedSlice::new(&self.pending[at * 2..], 2, self.pending.len() / 2 - at)
            .map_err(|e| e.to_string())?;
        let room = self.out.len() / 2;
        let mut output =
            InterleavedSlice::new_mut(&mut self.out, 2, room).map_err(|e| e.to_string())?;
        let partial = Indexing::new().partial_len(frames);
        let (_, made) = self
            .fft
            .process_into_buffer(&input, &mut output, Some(&partial))
            .map_err(|e| e.to_string())?;
        self.taken += frames;
        let skipped = self.delay.min(made);
        self.delay -= skipped;
        let end = made.min(skipped.saturating_add(most));
        self.made += end - skipped;
        kept.push(&self.out[skipped * 2..end * 2])
    }

    /// The last samples, then silence until everything given has come out.
    fn finish<P: FnMut(&Arc<Pcm>)>(mut self, kept: &mut Kept<P>) -> Result<(), String> {
        let rest = self.pending.len() / 2;
        let whole = (self.fft.resample_ratio() * (self.taken + rest) as f64).ceil() as usize;
        self.step(0, rest, whole.saturating_sub(self.made), kept)?;
        while self.made < whole {
            self.step(0, 0, whole - self.made, kept)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_clip_reads_back_and_has_a_shape() {
        // 1 s, quiet then loud.
        let stereo: Vec<f32> = (0..96000)
            .map(|i| if i % 2 == 0 { 0.5 } else { -0.5 } * if i < 48000 { 0.5 } else { 1.0 })
            .collect();
        let dir = std::env::temp_dir().join(format!("bruitage-wav-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("clip.wav");
        std::fs::write(&path, wav(&stereo)).unwrap();
        let pcm = decode(&path.to_string_lossy()).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(pcm.frames(), 48000);
        let peaks = pcm.peaks(4);
        assert_eq!(peaks.len(), 4);
        assert!((peaks[0] - 0.5).abs() < 0.01 && (peaks[3] - 1.0).abs() < 0.01);
    }

    #[test]
    fn only_the_part_kept_is_written() {
        let pcm = Pcm::new(&vec![0.5; 96000], 1.0); // 1 s
        let part = pcm.wav_between(0.25, Some(0.75), 0.0, 0.0);
        assert_eq!(part.len(), 44 + 24000 * 4);
        let sample = |i: usize| i16::from_le_bytes([part[44 + 4 * i], part[45 + 4 * i]]);
        assert_eq!(sample(0), 0); // faded in
        assert!((sample(12000) - 16384).abs() <= 2);
        assert_eq!(pcm.wav_between(5.0, None, 0.0, 0.0).len(), 44 + 48000 * 4); // does not fit: all
    }

    #[test]
    fn the_fades_of_a_sound_are_in_what_is_written() {
        let pcm = Pcm::new(&vec![0.5; 96000], 1.0); // 1 s, whole
        let part = pcm.wav_between(0.0, None, 0.25, 0.25);
        assert_eq!(part.len(), 44 + 48000 * 4);
        let sample = |i: usize| i16::from_le_bytes([part[44 + 4 * i], part[45 + 4 * i]]);
        assert_eq!(sample(0), 0);
        assert!(
            (sample(6000) - 8192).abs() <= 4,
            "half way up a 0.25 s fade"
        );
        assert!((sample(24000) - 16384).abs() <= 2, "full in the middle");
        assert!((sample(42000) - 8192).abs() <= 4, "half way down");
        // Fades longer than the sound shrink to fit it.
        let part = pcm.wav_between(0.0, None, 9.0, 9.0);
        assert!(part.len() == 44 + 48000 * 4);
    }

    #[test]
    fn resampling_keeps_length_and_pitch() {
        // 1 s of 1 kHz at 44.1 kHz -> 1 s at 48 kHz, same frequency.
        let input: Vec<f32> = (0..44100)
            .flat_map(|i| {
                let v = (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / 44100.0).sin() * 0.5;
                [v, v]
            })
            .collect();
        let out = streamed(&input, 44100, 1000);
        assert!(out.frames().abs_diff(48000) <= 2, "{} frames", out.frames());
        let left: Vec<f32> = (0..48000).map(|i| out.frame(i)[0]).collect();
        let crossings = left[4800..43200]
            .windows(2)
            .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
            .count();
        let freq = crossings as f32 / 2.0 / 0.8;
        assert!((freq - 1000.0).abs() < 5.0, "{freq} Hz");
    }

    #[test]
    fn refuses_what_is_not_an_audio_file() {
        assert_eq!(
            decode(r"\\.\pipe\x.mp3").err().as_deref(),
            Some("fichier audio refusé")
        );
        assert_eq!(
            decode(r"C:\Windows\win.ini").err().as_deref(),
            Some("fichier audio refusé")
        );
    }

    /// `stereo` decoded at `rate`, given `piece` frames at a time.
    fn streamed(stereo: &[f32], rate: u32, piece: usize) -> Arc<Pcm> {
        let mut kept = Kept::new(|_: &Arc<Pcm>| {});
        let mut stream = Stream::new(rate).unwrap();
        for p in stereo.chunks(piece * 2) {
            stream.push(p, &mut kept).unwrap();
        }
        stream.finish(&mut kept).unwrap();
        kept.finish().unwrap()
    }

    /// The pieces must not be heard: the same samples as when the whole sound is resampled at once.
    #[test]
    fn a_sound_resampled_in_pieces_is_the_one_resampled_whole() {
        for (rate, frames) in [
            (44_100, 30_000),
            (44_100, 100),
            (44_100, 1),
            (22_050, 2048),
            (8_000, 5_000),
            (96_000, 20_000),
            (384_000, 50_000),
            (11_111, 7_000),
        ] {
            let stereo: Vec<f32> = (0..frames)
                .flat_map(|i| {
                    [
                        (i as f32 * 0.05).cos() * 0.5,
                        (i as f32 * 0.031).cos() * 0.4,
                    ]
                })
                .collect();
            let mut fft =
                Fft::<f32>::new(rate as usize, RATE as usize, 1024, 2, FixedSync::Input).unwrap();
            let needed = fft.process_all_needed_output_len(frames);
            let mut out = vec![0f32; needed * 2];
            let input = InterleavedSlice::new(&stereo, 2, frames).unwrap();
            let mut output = InterleavedSlice::new_mut(&mut out, 2, needed).unwrap();
            let (_, made) = fft
                .process_all_into_buffer(&input, &mut output, frames, None)
                .unwrap();
            let mut whole = Kept::new(|_: &Arc<Pcm>| {});
            whole.push(&out[..made * 2]).unwrap();
            let whole = whole.finish().unwrap();
            for piece in [61, 1024, 100_000] {
                let pieces = streamed(&stereo, rate, piece);
                assert_eq!(pieces.frames(), whole.frames(), "{rate} Hz by {piece}");
                assert!(pieces.samples().eq(whole.samples()), "{rate} Hz by {piece}");
                assert!((pieces.gain() - whole.gain()).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn leading_silence_is_cut_but_the_attack_is_kept() {
        let kept = |stereo: &[f32], piece: usize| {
            let mut kept = Kept::new(|_: &Arc<Pcm>| {});
            stereo.chunks(piece).for_each(|p| kept.push(p).unwrap());
            kept.finish().unwrap()
        };
        let mut stereo = vec![0.0f32; 2 * 4800]; // 100 ms
        stereo.extend([0.0, 0.5, 0.0, 0.0]);
        for piece in [2, 480, 9600, 20_000] {
            let pcm = kept(&stereo, piece);
            assert_eq!(pcm.frames(), PRE_ROLL + 2, "by {piece}");
            assert_eq!(pcm.frame(PRE_ROLL), [0.0, to_i16(0.5) as f32 / 32767.0]);
        }
        assert_eq!(kept(&[0.001; 960], 100).frames(), 480, "silent all along");
        assert_eq!(kept(&[0.001; 960], 100).gain(), 1.0);
        assert_eq!(kept(&[0.5, 0.5], 2).frames(), 1);
    }

    #[test]
    fn opus_is_decoded_and_its_silence_cut() {
        // 0.3 s of silence, then 1 s of 440 Hz, stereo, Ogg Opus.
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/audio/testdata/tone.opus");
        let pcm = decode(path).unwrap();
        assert!((pcm.duration() - 1.0).abs() < 0.02, "{} s", pcm.duration());
    }

    #[test]
    fn mono_and_surround_become_stereo() {
        assert_eq!(to_stereo(&[1.0, 2.0], 1), vec![1.0, 1.0, 2.0, 2.0]);
        assert_eq!(
            to_stereo(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], 3),
            vec![1.0, 2.0, 4.0, 5.0]
        );
    }

    fn a_wav(name: &str, seconds: usize) -> std::path::PathBuf {
        let name = format!("bruitage-{name}-{}.wav", std::process::id());
        let path = std::env::temp_dir().join(name);
        let stereo: Vec<f32> = (0..seconds * RATE as usize)
            .flat_map(|i| [(i as f32 * 0.05).sin() * 0.5; 2])
            .collect();
        std::fs::write(&path, wav(&stereo)).unwrap();
        path
    }

    #[test]
    fn a_long_sound_can_start_before_it_is_all_decoded() {
        let path = a_wav("long", 30);
        let mut seen = Vec::new();
        let pcm = decode_live(&path.to_string_lossy(), |pcm| {
            seen.push((pcm.frames(), pcm.complete(), pcm.expected_frames()));
        })
        .unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(seen[0].0 >= HEAD_START && seen[0].0 < HEAD_START + CHUNK);
        assert!(seen.is_sorted() && seen.iter().all(|s| !s.1));
        assert_eq!(seen[0].2, 30 * RATE as usize, "its length is announced");
        assert!(pcm.complete());
        assert_eq!(pcm.frames(), 30 * RATE as usize);
        let last = pcm.frames() - 2;
        assert!((pcm.frame(last)[0] - (last as f32 * 0.05).sin() * 0.5).abs() < 1e-2);
    }

    #[test]
    fn a_short_sound_is_only_given_whole() {
        let path = a_wav("short", 5);
        let mut given = 0;
        let pcm = decode_live(&path.to_string_lossy(), |_| given += 1).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!((given, pcm.complete()), (0, true));
    }

    #[test]
    fn a_decode_that_fails_on_the_way_ends_what_was_started() {
        let mut started = None;
        let mut kept = Kept::new(|pcm: &Arc<Pcm>| started = Some(pcm.clone()));
        kept.push(&vec![0.5; HEAD_START * 4]).unwrap();
        let live = kept.live.clone().unwrap();
        assert!(!live.complete());
        for _ in 0..MAX_CHUNKS {
            if kept.push(&[0.5; CHUNK * 2]).is_err() {
                return;
            }
        }
        panic!("a sound without end is refused");
    }

    #[test]
    #[ignore = "timed: run in release"]
    fn speed_of_the_decoding() {
        let path = a_wav("speed", 300);
        let start = std::time::Instant::now();
        let mut first = None;
        decode_live(&path.to_string_lossy(), |_| {
            first.get_or_insert_with(|| start.elapsed());
        })
        .unwrap();
        let (first, all) = (first.unwrap(), start.elapsed());
        std::fs::remove_file(&path).unwrap();
        println!("5 min : prêt en {first:?}, décodé en {all:?}");
        assert!(first < std::time::Duration::from_millis(200));
        assert!(all < std::time::Duration::from_secs(3));
    }
}
