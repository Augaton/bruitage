// The library (sounds, categories, settings) and the pure logic around it. The JSON layout is
// the one of the Electron version, so an existing library.json keeps working.
use serde::{Serialize, Serializer};
use serde_json::Value;

mod audio;
mod devices;
mod json;
mod library;
mod settings;
#[cfg(test)]
mod tests;
mod text;
mod voice;

pub use audio::*;
pub use devices::*;
pub use json::*;
pub use library::*;
pub use settings::*;
pub use text::*;
pub use voice::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Default, // the general setting
    Overlap,
    Restart,
    Toggle,
}

impl Mode {
    fn parse(v: &Value) -> Option<Mode> {
        Some(match v.as_str()? {
            "default" => Mode::Default,
            "overlap" => Mode::Overlap,
            "restart" => Mode::Restart,
            "toggle" => Mode::Toggle,
            _ => return None,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Mode::Default => "Réglage général",
            Mode::Overlap => "Le superposer (plusieurs fois en même temps)",
            Mode::Restart => "Le redémarrer depuis le début",
            Mode::Toggle => "L’arrêter (bascule lecture / arrêt)",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sound {
    pub id: String,
    pub path: String,
    pub title: String,
    pub volume: f64,
    pub rate: f64,
    pub mode: Mode,
    pub hotkey: Option<String>,
    pub favorite: bool,
    pub plays: u64,
    pub duration: Option<f64>,
    pub image: bool, // it has a picture (images.rs)
    pub start: f64,  // the part to play, in seconds; the file stays whole
    pub end: Option<f64>,
    #[serde(skip_serializing_if = "no_fade")]
    pub fade_in: f64, // seconds the part takes to come up; 0: it starts at full volume
    #[serde(skip_serializing_if = "no_fade")]
    pub fade_out: f64, // seconds it takes to go down before its end
}

fn no_fade(seconds: &f64) -> bool {
    *seconds == 0.0
}

/// The longest fade a sound can ask for, in seconds.
pub const MAX_FADE: f64 = 5.0;

impl Sound {
    /// Whether what is played, or shared, differs from the whole file: cut, or faded.
    pub fn altered(&self) -> bool {
        self.start > 0.0 || self.end.is_some() || self.fade_in > 0.0 || self.fade_out > 0.0
    }

    /// Whole, but faded: shared, it goes out as an uncompressed WAV, much bigger than its file.
    pub fn only_faded(&self) -> bool {
        self.altered() && self.start == 0.0 && self.end.is_none()
    }

    pub fn new(path: &str) -> Sound {
        Sound {
            id: new_id(),
            path: path.to_string(),
            title: clean_title(&title_from_path(path)),
            volume: 1.0,
            rate: 1.0,
            mode: Mode::Default,
            hotkey: None,
            favorite: false,
            plays: 0,
            duration: None,
            image: false,
            start: 0.0,
            end: None,
            fade_in: 0.0,
            fade_out: 0.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Category {
    pub id: String,
    pub name: String,
    pub sound_ids: Vec<String>,
    pub hotkey: Option<String>, // plays one of its sounds at random
}

#[derive(Clone, Debug, PartialEq, Default, Serialize)]
pub struct Device {
    pub id: String, // "" = the Windows default
    pub label: String,
}

impl Device {
    pub fn named(name: &str) -> Device {
        Device {
            id: name.to_string(),
            label: name.to_string(),
        }
    }
}

pub const MIC_FILTER_ID: &str = "mic-filter";

/// Microphones that can be mixed in beside the main one.
pub const MAX_EXTRA_MICS: usize = 4;

/// The outputs: 0 is your headphones, 1 what the others hear, then the ones added beside them.
pub const OUTPUTS: usize = 4;
pub const HEADPHONES: usize = 0;
pub const OTHERS: usize = 1;
/// The first output added beside those two; the others follow.
pub const FIRST_ADDED: usize = 2;
pub const MAX_OUTPUTS: usize = OUTPUTS - FIRST_ADDED;

/// A set of outputs, one bit each: where a source is sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Sends(u8);

impl Sends {
    const VALID: u8 = (1 << OUTPUTS) - 1;
    pub const NONE: Sends = Sends(0);
    /// Your headphones and the others: where the sounds go unless told otherwise.
    pub const BOTH: Sends = Sends(0b11);
    /// What the others hear: where a microphone or an application goes unless told otherwise.
    pub const OTHERS: Sends = Sends(0b10);

    /// Bits that name no output are dropped.
    pub fn from_bits(bits: u8) -> Sends {
        Sends(bits & Sends::VALID)
    }

    pub fn has(self, output: usize) -> bool {
        output < OUTPUTS && self.0 & (1 << output) != 0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn set(&mut self, output: usize, on: bool) {
        if output < OUTPUTS {
            self.0 = (self.0 & !(1 << output)) | (u8::from(on) << output);
        }
    }

    pub fn and(self, other: Sends) -> Sends {
        Sends(self.0 & other.0)
    }
}

/// Where each source goes. What is captured is only opened when it goes to an output that exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Routes {
    pub sounds: Sends,
    pub voice: Sends,
    pub extras: [Sends; MAX_EXTRA_MICS],
    pub app: Sends,
}

impl Default for Routes {
    /// What Bruitage always did: the sounds to both, all the rest to the others only.
    fn default() -> Routes {
        Routes {
            sounds: Sends::BOTH,
            voice: Sends::OTHERS,
            extras: [Sends::OTHERS; MAX_EXTRA_MICS],
            app: Sends::OTHERS,
        }
    }
}

/// A microphone mixed into what the others hear, with its own volume and mute.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtraMic {
    pub device: Device, // always a named one: "the default" is the main microphone
    pub volume: f64,    // 0 to 2
    pub muted: bool,
    pub noise: bool, // cleaned of the noise around it, as a voice (off: an instrument would go too)
    pub sends: Sends,
}

impl ExtraMic {
    pub fn new(name: &str) -> ExtraMic {
        ExtraMic {
            device: Device::named(name),
            volume: 1.0,
            muted: false,
            noise: false,
            sends: Sends::OTHERS,
        }
    }
}

/// Where the sounds go for the others to hear.
#[derive(Clone, Debug, PartialEq)]
pub enum Cable {
    Unset, // never chosen: detected at start-up
    Off,
    Filter, // the real microphone, through the filter (native/)
    Device(Device),
}

impl Serialize for Cable {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Cable::Unset | Cable::Off => s.serialize_none(),
            Cable::Filter => Device {
                id: MIC_FILTER_ID.into(),
                label: "Mon micro, avec le filtre".into(),
            }
            .serialize(s),
            Cable::Device(d) => d.serialize(s),
        }
    }
}

// ---------- Untrusted JSON -> Library ----------

// ---------- Titles, search, time ----------

// ---------- Loudness ----------

// ---------- Devices ----------

// ---------- Ids ----------

#[cfg(windows)]
pub fn new_id() -> String {
    // A random GUID, written like crypto.randomUUID().
    let g = unsafe { windows::Win32::System::Com::CoCreateGuid() }.unwrap_or_default();
    let d4 = g.data4;
    format!(
        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        g.data1, g.data2, g.data3, d4[0], d4[1], d4[2], d4[3], d4[4], d4[5], d4[6], d4[7]
    )
}

#[cfg(not(windows))]
pub fn new_id() -> String {
    use std::hash::{BuildHasher, RandomState};
    let part = || RandomState::new().hash_one(0u8);
    let (a, b) = (part(), part());
    format!(
        "{:08x}-{:04x}-4{:03x}-8{:03x}-{:012x}",
        a >> 32,
        (a >> 16) & 0xffff,
        a & 0xfff,
        b >> 52,
        b & 0xffff_ffff_ffff
    )
}
