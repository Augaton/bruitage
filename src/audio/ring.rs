// Writer side of the shared-memory ring the microphone filter reads (native/shared.h: keep the
// two in step). One writer, no locks: the samples are stored, then writePos is published.
use std::sync::atomic::{AtomicI64, AtomicU32, AtomicU64, Ordering};

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Memory::{
    FILE_MAP_READ, FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, OpenFileMappingW,
    UnmapViewOfFile,
};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::core::HSTRING;

use crate::model::{FilterLive, VoiceEffect};

const MAGIC: u32 = 0x4D49_5053; // "SPIM"
const VERSION: u32 = 1;
const RATE: u32 = 48000;
const CHANNELS: u32 = 2;
const CAPACITY: u32 = 32768; // frames, a power of two
const READER_STALE_MS: u64 = 1000;
const DENOISE: u32 = 1;
const DEFAULT_NAME: &str = "Global\\SoundpadImprovedMic";

#[repr(C)]
pub struct Header {
    magic: AtomicU32,
    version: u32,
    rate: u32,
    channels: u32,
    capacity: u32,
    reserved: [u32; 3],
    write_pos: AtomicI64,   // frames ever written, published after the samples
    writer_tick: AtomicU64, // GetTickCount64() of the last write
    reader_tick: AtomicU64, // GetTickCount64() of the last microphone buffer processed
    reader_rate: AtomicU32, // frame rate of that microphone
    flags: AtomicU32,       // to the filter: DENOISE
    voice: AtomicU32,       // from it: the level of your voice, RMS as a float's bits
    reserved2: [u32; 7],
}

pub const SIZE: usize = size_of::<Header>() + (CAPACITY * CHANNELS) as usize * 4;

/// The ring's name: SPI_MIC_SHM overrides it for tests ("Local\..." works without the APO's
/// SeCreateGlobalPrivilege).
pub fn ring_name() -> String {
    std::env::var("SPI_MIC_SHM")
        .ok()
        .filter(|n| !n.is_empty() && n.len() < 128)
        .unwrap_or_else(|| DEFAULT_NAME.into())
}

const EFFECT_SHIFT: u32 = 4;
const AMOUNT_SHIFT: u32 = 8;

/// native/shared.h: bit 0 asks for the reduction, bits 1 and 2 say how much softer than the
/// strongest, so that 0 there is the strongest.
fn flags(on: bool, strength: u8, effect: Option<(VoiceEffect, u8)>) -> u32 {
    let effect = effect.map_or(0, |(kind, amount)| {
        (kind.code() << EFFECT_SHIFT) | (u32::from(amount.min(100)) << AMOUNT_SHIFT)
    });
    let denoise = if on {
        DENOISE | (u32::from(2 - strength.min(2)) << 1)
    } else {
        0
    };
    denoise | effect
}

pub struct Ring {
    mapping: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
}

// The view is plain shared memory, accessed through atomics and a single writer.
unsafe impl Send for Ring {}

impl Ring {
    /// Opens the ring the filter created. None while the filter is not loaded.
    pub fn open(name: &str) -> Option<Ring> {
        unsafe {
            let mapping = OpenFileMappingW(
                (FILE_MAP_READ | FILE_MAP_WRITE).0,
                false,
                &HSTRING::from(name),
            )
            .ok()?;
            let view = MapViewOfFile(mapping, FILE_MAP_READ | FILE_MAP_WRITE, 0, 0, SIZE);
            if view.Value.is_null() {
                let _ = CloseHandle(mapping);
                return None;
            }
            Some(Ring { mapping, view })
        }
    }

    fn header(&self) -> &Header {
        unsafe { &*(self.view.Value as *const Header) }
    }

    pub fn ready(&self) -> bool {
        let h = self.header();
        h.magic.load(Ordering::Acquire) == MAGIC
            && h.version == VERSION
            && h.rate == RATE
            && h.channels == CHANNELS
            && h.capacity == CAPACITY
    }

    /// Writes interleaved stereo frames. The filter trusts the ring: values are clamped.
    pub fn write(&mut self, frames: &[f32]) {
        let mut frames = &frames[..frames.len() / 2 * 2];
        let cap = CAPACITY as usize;
        if frames.len() / 2 > cap {
            frames = &frames[frames.len() - cap * 2..];
        }
        let data = unsafe { (self.view.Value as *mut u8).add(size_of::<Header>()) as *mut f32 };
        let h = self.header();
        let w = h.write_pos.load(Ordering::Relaxed); // the only writer
        for (i, f) in frames.as_chunks::<2>().0.iter().enumerate() {
            let slot = ((w as usize + i) & (cap - 1)) * 2;
            for (c, &x) in f.iter().enumerate() {
                let x = if x.is_finite() {
                    x.clamp(-1.0, 1.0)
                } else {
                    0.0
                };
                unsafe { data.add(slot + c).write_volatile(x) };
            }
        }
        h.write_pos
            .store(w + (frames.len() / 2) as i64, Ordering::Release);
        h.writer_tick
            .store(unsafe { GetTickCount64() }, Ordering::Relaxed);
    }

    pub fn set_voice(&self, denoise: bool, strength: u8, effect: Option<(VoiceEffect, u8)>) {
        self.header()
            .flags
            .store(flags(denoise, strength, effect), Ordering::Relaxed);
    }

    /// The level of your voice on the microphone, 0 when nothing records it.
    pub fn voice(&self) -> f32 {
        if !matches!(self.state(), FilterLive::Live(_)) {
            return 0.0;
        }
        let v = f32::from_bits(self.header().voice.load(Ordering::Relaxed));
        if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    pub fn state(&self) -> FilterLive {
        if !self.ready() {
            return FilterLive::NoMap;
        }
        let h = self.header();
        let now = unsafe { GetTickCount64() };
        if now.saturating_sub(h.reader_tick.load(Ordering::Relaxed)) > READER_STALE_MS {
            FilterLive::Idle
        } else {
            FilterLive::Live(h.reader_rate.load(Ordering::Relaxed))
        }
    }
}

impl Drop for Ring {
    fn drop(&mut self) {
        unsafe {
            let _ = UnmapViewOfFile(self.view);
            let _ = CloseHandle(self.mapping);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows::Win32::System::Memory::{CreateFileMappingW, PAGE_READWRITE};

    #[test]
    fn layout_matches_shared_h() {
        assert_eq!(size_of::<Header>(), 96);
        assert_eq!(std::mem::offset_of!(Header, write_pos), 32);
        assert_eq!(std::mem::offset_of!(Header, reader_rate), 56);
        assert_eq!(std::mem::offset_of!(Header, flags), 60);
        assert_eq!(std::mem::offset_of!(Header, voice), 64);
        assert_eq!(SIZE, 96 + 32768 * 2 * 4);
    }

    #[test]
    fn flags_match_shared_h() {
        let denoise = |on, strength| flags(on, strength, None);
        assert_eq!(denoise(false, 2), 0);
        assert_eq!(
            (denoise(true, 2), denoise(true, 1), denoise(true, 0)),
            (1, 3, 5)
        );
        let robot = Some((VoiceEffect::Robot, 200));
        assert_eq!(flags(false, 0, robot), (3 << 4) | (100 << 8));
        assert_eq!(flags(true, 1, robot), 3 | (3 << 4) | (100 << 8));
    }

    /// native/shared.h, as text: the DLL is built from it, so this is what it will hold.
    const SHARED_H: &str = include_str!("../../native/shared.h");

    /// The value of `SPI_X = 0x4D495053,` in the header's enum. A name that is not there fails:
    /// a renamed constant would otherwise pass unnoticed.
    fn constant(name: &str) -> u64 {
        let value = SHARED_H
            .lines()
            .map(|line| line.split("//").next().unwrap_or(""))
            .find_map(|line| {
                let (left, right) = line.split_once('=')?;
                (left.trim() == name).then(|| right.trim().trim_end_matches(',').to_string())
            })
            .unwrap_or_else(|| panic!("{name} is not in native/shared.h"));
        match value.strip_prefix("0x") {
            Some(hex) => u64::from_str_radix(hex, 16),
            None => value.parse(),
        }
        .unwrap_or_else(|_| panic!("{name} = {value}: not a number"))
    }

    /// `struct SpiRing`: each field with its offset, as a C compiler lays it out on x64 (every
    /// field aligned to its size), and the size of the struct.
    fn c_layout() -> (Vec<(String, usize)>, usize) {
        let body = SHARED_H
            .split("struct SpiRing {")
            .nth(1)
            .and_then(|rest| rest.split("};").next())
            .expect("struct SpiRing is in native/shared.h");
        let code: Vec<&str> = body
            .lines()
            .map(|line| line.split("//").next().unwrap_or(""))
            .collect();
        let (mut at, mut align, mut fields) = (0usize, 1usize, Vec::new());
        for decl in code.join(" ").split(';').map(str::trim) {
            let Some((kind, names)) = decl.split_once(' ') else {
                continue;
            };
            let size = match kind {
                "uint32_t" | "float" => 4,
                "int64_t" | "uint64_t" => 8,
                other => panic!("a field of type {other}: teach this test its size"),
            };
            align = align.max(size);
            for name in names.split(',').map(str::trim) {
                let (name, count) = match name.split_once('[') {
                    // `[3]`, or `[SPI_CAPACITY * SPI_CHANNELS]`.
                    Some((name, rest)) => (
                        name,
                        rest.trim_end_matches(']')
                            .split('*')
                            .map(|t| t.trim().parse().unwrap_or_else(|_| constant(t.trim())))
                            .product::<u64>() as usize,
                    ),
                    None => (name, 1),
                };
                at = at.next_multiple_of(size);
                fields.push((name.to_string(), at));
                at += size * count;
            }
        }
        (fields, at.next_multiple_of(align))
    }

    /// The two sides read the same memory: if one moves a field or a number without the other,
    /// the filter would read garbage, or nothing, and say nothing.
    #[test]
    fn the_header_and_the_rust_side_agree_on_numbers_and_layout() {
        for (name, ours) in [
            ("SPI_MAGIC", MAGIC),
            ("SPI_VERSION", VERSION),
            ("SPI_RATE", RATE),
            ("SPI_CHANNELS", CHANNELS),
            ("SPI_CAPACITY", CAPACITY),
            ("SPI_DENOISE", DENOISE),
            ("SPI_EFFECT_SHIFT", EFFECT_SHIFT),
            ("SPI_AMOUNT_SHIFT", AMOUNT_SHIFT),
        ] {
            assert_eq!(constant(name), u64::from(ours), "{name}");
        }
        // How much softer than the strongest: 2 bits, from this one.
        let shift = constant("SPI_SOFTER_SHIFT");
        for strength in 0..=2u32 {
            let softer = u64::from(2 - strength) << shift;
            assert_eq!(
                u64::from(flags(true, strength as u8, None)),
                constant("SPI_DENOISE") | softer
            );
        }
        let ours = [
            ("magic", std::mem::offset_of!(Header, magic)),
            ("version", std::mem::offset_of!(Header, version)),
            ("rate", std::mem::offset_of!(Header, rate)),
            ("channels", std::mem::offset_of!(Header, channels)),
            ("capacity", std::mem::offset_of!(Header, capacity)),
            ("reserved", std::mem::offset_of!(Header, reserved)),
            ("writePos", std::mem::offset_of!(Header, write_pos)),
            ("writerTick", std::mem::offset_of!(Header, writer_tick)),
            ("readerTick", std::mem::offset_of!(Header, reader_tick)),
            ("readerRate", std::mem::offset_of!(Header, reader_rate)),
            ("flags", std::mem::offset_of!(Header, flags)),
            ("voice", std::mem::offset_of!(Header, voice)),
            ("reserved2", std::mem::offset_of!(Header, reserved2)),
            ("data", size_of::<Header>()),
        ];
        let (theirs, size) = c_layout();
        let theirs: Vec<(&str, usize)> = theirs.iter().map(|(n, at)| (n.as_str(), *at)).collect();
        assert_eq!(theirs, ours);
        assert_eq!(size, SIZE);
    }

    #[test]
    fn the_effects_have_the_filter_s_numbers() {
        let header = include_str!("../../native/voicefx.h");
        for (name, effect) in [
            ("FX_DEEP", VoiceEffect::Deep),
            ("FX_HIGH", VoiceEffect::High),
            ("FX_ROBOT", VoiceEffect::Robot),
            ("FX_RADIO", VoiceEffect::Radio),
            ("FX_ECHO", VoiceEffect::Echo),
            ("FX_MONSTER", VoiceEffect::Monster),
        ] {
            let line = format!("  {name} = {},", effect.code());
            assert!(header.lines().any(|l| l == line), "{line}");
        }
        assert!(header.contains(&format!("FX_COUNT = {},", VoiceEffect::ALL.len() + 1)));
    }

    #[test]
    fn the_default_name_is_the_one_the_filter_creates() {
        let in_c = format!("L\"{}\"", DEFAULT_NAME.replace('\\', "\\\\"));
        assert!(SHARED_H.contains(&in_c), "{in_c}");
    }

    #[test]
    fn writes_wrap_clamp_and_publish() {
        let name = format!("Local\\SpiRingTest{}", std::process::id());
        // Stands in for the filter: creates the section and fills the header, magic last.
        let section = unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                None,
                PAGE_READWRITE,
                0,
                SIZE as u32,
                &HSTRING::from(name.as_str()),
            )
        }
        .unwrap();
        let mut ring = Ring::open(&name).expect("open");
        assert!(!ring.ready());
        assert_eq!(ring.state(), FilterLive::NoMap);
        let h = unsafe { &mut *(ring.view.Value as *mut Header) };
        (h.version, h.rate, h.channels, h.capacity) = (VERSION, RATE, CHANNELS, CAPACITY);
        h.magic.store(MAGIC, Ordering::Release);
        assert!(ring.ready());
        assert_eq!(ring.state(), FilterLive::Idle);

        h.write_pos
            .store(i64::from(CAPACITY) - 1, Ordering::Relaxed);
        ring.write(&[0.5, -2.0, f32::NAN, 0.25, 9.0]); // the odd trailing sample is dropped
        let data = unsafe {
            std::slice::from_raw_parts(
                (ring.view.Value as *const u8).add(96) as *const f32,
                (CAPACITY * 2) as usize,
            )
        };
        assert_eq!(&data[(CAPACITY as usize - 1) * 2..], &[0.5, -1.0]);
        assert_eq!(&data[..2], &[0.0, 0.25]);
        assert_eq!(h.write_pos.load(Ordering::Acquire), i64::from(CAPACITY) + 1);

        h.reader_tick
            .store(unsafe { GetTickCount64() }, Ordering::Relaxed);
        h.reader_rate.store(44100, Ordering::Relaxed);
        assert_eq!(ring.state(), FilterLive::Live(44100));
        drop(ring);
        unsafe { CloseHandle(section) }.unwrap();
    }
}
