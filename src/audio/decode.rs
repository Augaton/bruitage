// File -> 48 kHz stereo PCM, the rate every output and the microphone filter run at.
use std::fs::File;
use std::path::Path;

use std::sync::LazyLock;

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Resampler};
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

use crate::model::{analyse, normalize_gain};

pub const RATE: u32 = 48000;
const MAX_AUDIO_BYTES: u64 = 512 * 1024 * 1024;
const MAX_MINUTES: u64 = 20; // a small compressed file can unpack to hours: memory stays bounded
/// The rate past which the minutes count for more: a silent 384 kHz file of a few hundred KB would
/// unpack to 4 GB in 20 minutes.
const FULL_RATE: u32 = 96_000;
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

/// Decoded sound: interleaved stereo at RATE, kept in 16 bits (half the memory of floats, CD
/// quality), and the gain that evens out its loudness.
pub struct Pcm {
    samples: Vec<i16>,
    pub gain: f32,
}

impl Pcm {
    pub fn new(stereo: &[f32], gain: f32) -> Pcm {
        Pcm {
            samples: stereo
                .iter()
                .map(|&s| (s.clamp(-1.0, 1.0) * 32767.0).round() as i16)
                .collect(),
            gain,
        }
    }

    pub fn frame(&self, i: usize) -> [f32; 2] {
        [
            f32::from(self.samples[2 * i]) / 32767.0,
            f32::from(self.samples[2 * i + 1]) / 32767.0,
        ]
    }

    pub fn frames(&self) -> usize {
        self.samples.len() / 2
    }

    pub fn duration(&self) -> f64 {
        self.frames() as f64 / f64::from(RATE)
    }

    /// The loudest sample of each of `n` equal slices, 0 to 1, the loudest slice brought to 1.
    pub fn peaks(&self, n: usize) -> Vec<f32> {
        let size = self.frames().div_ceil(n.max(1)).max(1) * 2;
        let mut peaks: Vec<f32> = self
            .samples
            .chunks(size)
            .map(|c| {
                c.iter()
                    .map(|s| s.unsigned_abs())
                    .max()
                    .map_or(0.0, f32::from)
            })
            .collect();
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
        self.samples.len() * 2
    }
}

/// Reads a whole audio file. A bug of the decoder on a damaged file is an error like any other: it
/// must not take down the thread that asked (the audio control, the preloader, a download).
pub fn decode(path: &str) -> Result<Pcm, String> {
    std::panic::catch_unwind(|| read(path)).unwrap_or_else(|_| Err("fichier illisible".into()))
}

fn read(path: &str) -> Result<Pcm, String> {
    if !crate::store::is_audio_path(Path::new(path)) {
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

    // Stereo from the first packet on, so a surround file does not take more memory.
    let (mut stereo, mut chunk, mut channels, mut rate) =
        (Vec::<f32>::new(), Vec::<f32>::new(), 0usize, 0u32);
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
                }
                if buf.spec().channels().count() != channels {
                    continue; // a mid-stream layout change: not worth supporting
                }
                chunk.resize(buf.samples_interleaved(), 0.0);
                buf.copy_to_slice_interleaved(&mut chunk[..]);
                let part = to_stereo(&chunk, channels);
                let limit = max_frames(rate);
                if ((stereo.len() + part.len()) / 2) as u64 > limit {
                    let minutes = limit / 60 / u64::from(rate);
                    return Err(format!("son trop long (plus de {minutes} minutes)"));
                }
                // Out of memory is an error here: `extend` alone would end the whole app.
                stereo
                    .try_reserve(part.len())
                    .map_err(|_| "pas assez de mémoire pour ce son")?;
                stereo.extend(part);
            }
            Err(Error::DecodeError(_)) => {} // a damaged packet: skip it
            Err(e) => return Err(e.to_string()),
        }
    }
    if stereo.is_empty() || rate == 0 {
        return Err("fichier vide".into());
    }
    let stereo = if rate == RATE {
        stereo
    } else {
        let resampled = resample(&stereo, rate)?;
        drop(stereo); // before the copy in 16 bits: hundreds of MB for a long sound
        resampled
    };
    // The silence some files start with would delay the sound after the key press.
    let stereo = &stereo[2 * leading_silence(&stereo)..];
    let (peak, rms) = analyse(stereo, 2, RATE);
    Ok(Pcm::new(stereo, normalize_gain(peak, rms)))
}

/// The longest sound accepted at `rate`, in frames.
fn max_frames(rate: u32) -> u64 {
    MAX_MINUTES * 60 * u64::from(rate.min(FULL_RATE))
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
        file.extend(((s.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
    }
    file
}

/// Frames of silence at the start of interleaved stereo, minus PRE_ROLL. A sound silent all
/// along is kept whole.
fn leading_silence(stereo: &[f32]) -> usize {
    stereo
        .iter()
        .position(|s| s.abs() > SILENCE)
        .map_or(0, |i| (i / 2).saturating_sub(PRE_ROLL))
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

fn resample(stereo: &[f32], rate: u32) -> Result<Vec<f32>, String> {
    let frames = stereo.len() / 2;
    let mut resampler = Fft::<f32>::new(rate as usize, RATE as usize, 1024, 2, FixedSync::Input)
        .map_err(|e| e.to_string())?;
    let needed = resampler.process_all_needed_output_len(frames);
    let mut out = vec![0f32; needed * 2];
    let input = InterleavedSlice::new(stereo, 2, frames).map_err(|e| e.to_string())?;
    let mut output = InterleavedSlice::new_mut(&mut out, 2, needed).map_err(|e| e.to_string())?;
    let (_, produced) = resampler
        .process_all_into_buffer(&input, &mut output, frames, None)
        .map_err(|e| e.to_string())?;
    out.truncate(produced * 2);
    Ok(out)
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
    fn a_high_rate_does_not_multiply_the_memory() {
        assert_eq!(max_frames(44_100), 20 * 60 * 44_100);
        assert_eq!(max_frames(96_000), 20 * 60 * 96_000);
        assert_eq!(max_frames(384_000), max_frames(96_000)); // 5 minutes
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
        let out = resample(&input, 44100).unwrap();
        assert!(
            (out.len() as i64 / 2 - 48000).abs() <= 2,
            "{} frames",
            out.len() / 2
        );
        let left: Vec<f32> = out.iter().step_by(2).copied().collect();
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

    #[test]
    fn leading_silence_is_cut_but_the_attack_is_kept() {
        let mut stereo = vec![0.0f32; 2 * 4800]; // 100 ms
        stereo.extend([0.5, 0.5, 0.0, 0.0]);
        assert_eq!(leading_silence(&stereo), 4800 - PRE_ROLL);
        assert_eq!(leading_silence(&[0.001; 960]), 0, "silent all along");
        assert_eq!(leading_silence(&[0.5, 0.5]), 0);
        assert_eq!(leading_silence(&[]), 0);
    }

    #[test]
    fn opus_is_decoded_and_its_silence_cut() {
        // 0.3 s of silence, then 1 s of 440 Hz, stereo, Ogg Opus.
        let path = concat!(env!("CARGO_MANIFEST_DIR"), r"\src\audio\testdata\tone.opus");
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
}
