// The library (sounds, categories, settings) and the pure logic around it. The JSON layout is
// the one of the Electron version, so an existing library.json keeps working.
use std::collections::HashSet;

use serde::{Serialize, Serializer};
use serde_json::Value;

use crate::keys;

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

#[derive(Clone, Debug, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GlobalHotkeys {
    pub stop_all: Option<String>,
    pub pause_all: Option<String>,
    pub vol_up: Option<String>,
    pub vol_down: Option<String>,
    pub toggle_app: Option<String>,
    pub toggle_mic: Option<String>,
    pub next_profile: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum GlobalAction {
    StopAll,
    PauseAll,
    VolUp,
    VolDown,
    ToggleApp,
    ToggleMic,
    NextProfile,
}

impl GlobalAction {
    pub const ALL: [GlobalAction; 7] = [
        GlobalAction::StopAll,
        GlobalAction::PauseAll,
        GlobalAction::VolUp,
        GlobalAction::VolDown,
        GlobalAction::ToggleApp,
        GlobalAction::ToggleMic,
        GlobalAction::NextProfile,
    ];

    pub fn label(self) -> &'static str {
        match self {
            GlobalAction::StopAll => "Tout arrêter",
            GlobalAction::PauseAll => "Pause / reprise de tout",
            GlobalAction::VolUp => "Monter le volume des sons en cours",
            GlobalAction::VolDown => "Baisser le volume des sons en cours",
            GlobalAction::ToggleApp => "Couper / reprendre l’appli rejouée",
            GlobalAction::ToggleMic => "Couper / reprendre mes micros",
            GlobalAction::NextProfile => "Passer au profil suivant",
        }
    }
}

impl GlobalHotkeys {
    pub fn get(&self, a: GlobalAction) -> &Option<String> {
        match a {
            GlobalAction::StopAll => &self.stop_all,
            GlobalAction::PauseAll => &self.pause_all,
            GlobalAction::VolUp => &self.vol_up,
            GlobalAction::VolDown => &self.vol_down,
            GlobalAction::ToggleApp => &self.toggle_app,
            GlobalAction::ToggleMic => &self.toggle_mic,
            GlobalAction::NextProfile => &self.next_profile,
        }
    }

    pub fn get_mut(&mut self, a: GlobalAction) -> &mut Option<String> {
        match a {
            GlobalAction::StopAll => &mut self.stop_all,
            GlobalAction::PauseAll => &mut self.pause_all,
            GlobalAction::VolUp => &mut self.vol_up,
            GlobalAction::VolDown => &mut self.vol_down,
            GlobalAction::ToggleApp => &mut self.toggle_app,
            GlobalAction::ToggleMic => &mut self.toggle_mic,
            GlobalAction::NextProfile => &mut self.next_profile,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub monitor_device: Device,
    #[serde(skip_serializing_if = "is_unset")]
    pub cable_device: Cable,
    pub mic_device: Device,
    pub mic_enabled: bool,
    pub mic_muted: bool, // with a virtual cable: your voice is not sent
    pub mic_noise_suppression: bool,
    pub noise_strength: u8, // of that reduction: 0 soft, 1 medium, 2 strong
    pub ducking: bool,      // lower what the others hear while you speak
    pub mic_volume: f64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub extra_mics: Vec<ExtraMic>, // at most MAX_EXTRA_MICS, each device once
    pub monitor_volume: f64, // the sounds, in your headphones
    pub cable_volume: f64,   // the sounds, in what the others hear
    /// The sounds, in each added output.
    pub out_volume: [f64; MAX_OUTPUTS],
    /// Each output as a whole, whatever goes to it. 1 is untouched.
    pub bus_volume: [f64; OUTPUTS],
    /// The outputs added beside the headphones and the others, as devices: a slot stays where it
    /// is when the other one is removed, so what is sent to it keeps its meaning.
    #[serde(skip_serializing_if = "no_outputs")]
    pub extra_outputs: [Option<Device>; MAX_OUTPUTS],
    pub sounds_sends: Sends,
    pub mic_sends: Sends,
    pub app_sends: Sends,
    pub app_volume: f64, // the captured application, for the others
    pub app_muted: bool,
    pub normalize: bool,
    pub default_mode: Mode,
    pub exclusive: bool,
    pub max_voices: u32,
    pub hotkeys: GlobalHotkeys,
    pub close_to_tray: bool,
    pub tray_tip_shown: bool, // the notice "still running here" was shown once
    pub install_offered: bool, // the offer to install was made once
    pub library_url: String,  // the friends' shared library, "" = none
    pub library_code: String, // the invitation code for it
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>, // the profile in use; None while there is none
}

impl Settings {
    /// The outputs that exist: the headphones always, the others once there is a filter or a
    /// cable, and the added ones that have a device.
    pub fn outputs(&self) -> Sends {
        let mut set = Sends::NONE;
        set.set(HEADPHONES, true);
        set.set(
            OTHERS,
            matches!(self.cable_device, Cable::Filter | Cable::Device(_)),
        );
        for (i, device) in self.extra_outputs.iter().enumerate() {
            set.set(FIRST_ADDED + i, device.is_some());
        }
        set
    }

    /// Puts a device in an added output's slot, or empties it. An emptied slot is forgotten by
    /// everything that was sent to it: a device chosen for it later must not inherit them.
    pub fn set_output(&mut self, slot: usize, device: Option<Device>) {
        if slot >= MAX_OUTPUTS {
            return;
        }
        if device.is_none() {
            let mut mix = Mix::of(self);
            mix.forget_output(FIRST_ADDED + slot);
            mix.apply(self);
        }
        self.extra_outputs[slot] = device;
    }

    /// Where your voice goes, when Bruitage mixes it in. Never with the filter: it is Windows' own
    /// microphone then, and capturing it would loop the sounds.
    pub fn voice_sends(&self) -> Sends {
        if !self.mic_enabled || self.cable_device == Cable::Filter {
            return Sends::NONE;
        }
        self.mic_sends.and(self.outputs())
    }

    /// Where each source goes, for the audio side.
    pub fn routes(&self) -> Routes {
        let mut extras = [Sends::NONE; MAX_EXTRA_MICS];
        for (slot, m) in extras.iter_mut().zip(&self.extra_mics) {
            *slot = m.sends;
        }
        Routes {
            sounds: self.sounds_sends,
            voice: self.voice_sends(),
            extras,
            app: self.app_sends,
        }
    }

    /// The added microphones that go somewhere: the others are not even opened.
    fn mixed_mics(&self) -> impl Iterator<Item = &ExtraMic> {
        let outputs = self.outputs();
        self.extra_mics
            .iter()
            .filter(move |m| !m.sends.and(outputs).is_empty())
    }

    /// Whether there are microphones Bruitage mixes in (your voice, the added ones), and none of
    /// them is live.
    pub fn mics_cut(&self) -> bool {
        let voice = !self.voice_sends().is_empty();
        let live = (voice && !self.mic_muted) || self.mixed_mics().any(|m| !m.muted);
        (voice || self.mixed_mics().next().is_some()) && !live
    }

    /// Cuts every microphone that Bruitage mixes in, or brings them all back if none was live:
    /// your voice (unless it is the filter's), and the added ones. Returns whether they are cut
    /// now, and whether your voice is one of them: with the filter it is Windows' own microphone,
    /// out of reach, and only the added ones change.
    pub fn toggle_mics(&mut self) -> Result<(bool, bool), &'static str> {
        let voice = !self.voice_sends().is_empty();
        if !voice && self.mixed_mics().next().is_none() {
            return Err(match self.cable_device {
                Cable::Off | Cable::Unset => "Rien à couper : aucun envoi aux autres n’est réglé",
                Cable::Filter => {
                    "Rien à couper : avec le filtre, ton micro ne passe pas par Bruitage (coupe-le dans Windows ou dans ton appli)"
                }
                Cable::Device(_) => {
                    "Rien à couper : ta voix n’est pas mélangée par Bruitage, et aucun micro n’est ajouté"
                }
            });
        }
        let live = (voice && !self.mic_muted) || self.mixed_mics().any(|m| !m.muted);
        if voice {
            self.mic_muted = live;
        }
        for m in &mut self.extra_mics {
            m.muted = live;
        }
        Ok((live, voice))
    }
}

fn is_unset(c: &Cable) -> bool {
    *c == Cable::Unset
}

fn no_outputs(outputs: &[Option<Device>; MAX_OUTPUTS]) -> bool {
    outputs.iter().all(Option::is_none)
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            monitor_device: Device::default(),
            cable_device: Cable::Unset,
            mic_device: Device::default(),
            mic_enabled: true,
            mic_muted: false,
            mic_noise_suppression: false,
            noise_strength: 2,
            ducking: false,
            mic_volume: 1.0,
            extra_mics: Vec::new(),
            monitor_volume: 0.8,
            cable_volume: 1.0,
            out_volume: [1.0; MAX_OUTPUTS],
            bus_volume: [1.0; OUTPUTS],
            extra_outputs: Default::default(),
            sounds_sends: Sends::BOTH,
            mic_sends: Sends::OTHERS,
            app_sends: Sends::OTHERS,
            app_volume: 1.0,
            app_muted: false,
            normalize: true,
            default_mode: Mode::Overlap,
            exclusive: false,
            max_voices: 16,
            hotkeys: GlobalHotkeys::default(),
            close_to_tray: true,
            tray_tip_shown: false,
            install_offered: false,
            library_url: String::new(),
            library_code: String::new(),
            profile: None,
        }
    }
}

/// What a profile keeps of the mix: how loud each thing is, where it goes, which microphones are
/// added and how the voice is cleaned. Never a device (those are the machine's), nor the
/// application replayed.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Mix {
    pub monitor_volume: f64,
    pub cable_volume: f64,
    pub out_volume: [f64; MAX_OUTPUTS],
    pub bus_volume: [f64; OUTPUTS],
    pub sounds_sends: Sends,
    pub mic_sends: Sends,
    pub app_sends: Sends,
    pub mic_volume: f64,
    pub app_volume: f64,
    pub mic_noise_suppression: bool,
    pub noise_strength: u8,
    pub ducking: bool,
    pub extra_mics: Vec<ExtraMic>,
}

impl Mix {
    pub fn of(s: &Settings) -> Mix {
        Mix {
            monitor_volume: s.monitor_volume,
            cable_volume: s.cable_volume,
            out_volume: s.out_volume,
            bus_volume: s.bus_volume,
            sounds_sends: s.sounds_sends,
            mic_sends: s.mic_sends,
            app_sends: s.app_sends,
            mic_volume: s.mic_volume,
            app_volume: s.app_volume,
            mic_noise_suppression: s.mic_noise_suppression,
            noise_strength: s.noise_strength,
            ducking: s.ducking,
            extra_mics: s.extra_mics.clone(),
        }
    }

    /// Stops sending anything to output `bus`.
    fn forget_output(&mut self, bus: usize) {
        for sends in [
            &mut self.sounds_sends,
            &mut self.mic_sends,
            &mut self.app_sends,
        ]
        .into_iter()
        .chain(self.extra_mics.iter_mut().map(|m| &mut m.sends))
        {
            sends.set(bus, false);
        }
    }

    pub fn apply(&self, s: &mut Settings) {
        s.monitor_volume = self.monitor_volume;
        s.cable_volume = self.cable_volume;
        s.out_volume = self.out_volume;
        s.bus_volume = self.bus_volume;
        s.sounds_sends = self.sounds_sends;
        s.mic_sends = self.mic_sends;
        s.app_sends = self.app_sends;
        s.mic_volume = self.mic_volume;
        s.app_volume = self.app_volume;
        s.mic_noise_suppression = self.mic_noise_suppression;
        s.noise_strength = self.noise_strength;
        s.ducking = self.ducking;
        s.extra_mics = self.extra_mics.clone();
    }
}

/// The profile that always exists once there are any: the library as it was before the first.
pub const DEFAULT_PROFILE: &str = "default";
/// What the profile of that id is called.
const DEFAULT_PROFILE_NAME: &str = "Par défaut";
pub const MAX_PROFILES: usize = 20;

/// A setup for a game or a scene: its own mix, and the categories it puts aside. Switching to
/// one loads its mix and shows its sounds; the profile left keeps the mix it was left with.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub mix: Mix,
    /// Categories this profile does not show, and whose hotkeys it does not register. A category
    /// made later is shown: nothing disappears without being asked.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hidden_categories: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Library {
    pub version: u32,
    pub sounds: Vec<Sound>,
    pub categories: Vec<Category>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub profiles: Vec<Profile>,
    pub settings: Settings,
}

impl Default for Library {
    fn default() -> Library {
        Library {
            version: 1,
            sounds: Vec::new(),
            categories: Vec::new(),
            profiles: Vec::new(),
            settings: Settings::default(),
        }
    }
}

impl Library {
    pub fn sound(&self, id: &str) -> Option<&Sound> {
        self.sounds.iter().find(|s| s.id == id)
    }

    pub fn sound_mut(&mut self, id: &str) -> Option<&mut Sound> {
        self.sounds.iter_mut().find(|s| s.id == id)
    }

    pub fn category(&self, id: &str) -> Option<&Category> {
        self.categories.iter().find(|c| c.id == id)
    }

    pub fn category_mut(&mut self, id: &str) -> Option<&mut Category> {
        self.categories.iter_mut().find(|c| c.id == id)
    }

    /// Puts a device in an added output's slot, or empties it. An emptied slot is forgotten by
    /// every profile too: switching to one later must not send anything to a device chosen for
    /// that slot since.
    pub fn set_output(&mut self, slot: usize, device: Option<Device>) {
        let removed = device.is_none();
        self.settings.set_output(slot, device);
        if removed {
            for p in &mut self.profiles {
                p.mix.forget_output(FIRST_ADDED + slot);
            }
        }
    }

    // ---------- Profiles ----------

    pub fn active_profile(&self) -> Option<&Profile> {
        let id = self.settings.profile.as_deref()?;
        self.profiles.iter().find(|p| p.id == id)
    }

    /// Whether the profile in use shows this category (always, with none in use).
    pub fn category_shown(&self, id: &str) -> bool {
        self.active_profile()
            .is_none_or(|p| !p.hidden_categories.iter().any(|h| h == id))
    }

    /// The sounds the profile in use puts aside: those in some category, all of them hidden. A
    /// sound in no category is shown by every profile.
    pub fn hidden_sounds(&self) -> HashSet<&str> {
        let Some(profile) = self
            .active_profile()
            .filter(|p| !p.hidden_categories.is_empty())
        else {
            return HashSet::new();
        };
        let (mut kept, mut put_aside) = (HashSet::new(), HashSet::new());
        for c in &self.categories {
            let set = if profile.hidden_categories.contains(&c.id) {
                &mut put_aside
            } else {
                &mut kept
            };
            set.extend(c.sound_ids.iter().map(String::as_str));
        }
        put_aside.retain(|id| !kept.contains(id));
        put_aside
    }

    /// Puts what is on the mix back into the profile in use, which keeps it for its next turn.
    fn save_mix(&mut self) {
        if let Some(id) = self.settings.profile.clone()
            && let Some(p) = self.profiles.iter_mut().find(|p| p.id == id)
        {
            p.mix = Mix::of(&self.settings);
        }
    }

    /// Makes the profile `id` the one in use: the mix on the board goes back to the profile that
    /// was in use, and the mix of `id` is loaded. Its name, or None for no such profile.
    pub fn switch_profile(&mut self, id: &str) -> Option<String> {
        let target = self.profiles.iter().find(|p| p.id == id)?.clone();
        // "Cut my microphones" holds across a change of profile: the added microphones of the one
        // that comes in are not heard on the strength of their own flags.
        let cut = self.settings.mics_cut();
        self.save_mix();
        target.mix.apply(&mut self.settings);
        if cut {
            for m in &mut self.settings.extra_mics {
                m.muted = true;
            }
        }
        self.settings.profile = Some(target.id);
        Some(target.name)
    }

    /// The name, trimmed, if it can be one: not empty, and not another profile's.
    fn profile_name(&self, name: &str, except: Option<&str>) -> Result<String, &'static str> {
        let name: String = name.trim().chars().take(40).collect();
        if name.is_empty() {
            return Err("Donne un nom au profil");
        }
        let same = |p: &&Profile| p.name.to_lowercase() == name.to_lowercase();
        // The first profile brings "Par défaut" with it (see `add_profile`): the name is taken
        // before that profile is there.
        let default_to_come =
            self.profiles.is_empty() && name.to_lowercase() == DEFAULT_PROFILE_NAME.to_lowercase();
        if default_to_come
            || self
                .profiles
                .iter()
                .filter(same)
                .any(|p| Some(p.id.as_str()) != except)
        {
            return Err("Un autre profil porte déjà ce nom");
        }
        Ok(name)
    }

    /// A new profile, which starts as the mix now on the board, and becomes the one in use. The
    /// first one also keeps what there was before as the profile "Par défaut". Its id.
    pub fn add_profile(&mut self, name: &str, hidden: Vec<String>) -> Result<String, &'static str> {
        let name = self.profile_name(name, None)?;
        if self.profiles.len() >= MAX_PROFILES {
            return Err("Trop de profils : supprime-en un");
        }
        if self.profiles.is_empty() {
            self.profiles.push(Profile {
                id: DEFAULT_PROFILE.into(),
                name: DEFAULT_PROFILE_NAME.into(),
                mix: Mix::of(&self.settings),
                hidden_categories: Vec::new(),
            });
            self.settings.profile = Some(DEFAULT_PROFILE.into());
        }
        self.save_mix();
        let id = new_id();
        self.profiles.push(Profile {
            id: id.clone(),
            name,
            mix: Mix::of(&self.settings),
            hidden_categories: hidden,
        });
        self.settings.profile = Some(id.clone());
        Ok(id)
    }

    /// Renames a profile and changes the categories it puts aside. "Par défaut" shows everything.
    pub fn edit_profile(
        &mut self,
        id: &str,
        name: &str,
        hidden: Vec<String>,
    ) -> Result<(), &'static str> {
        if id == DEFAULT_PROFILE {
            return Err("Le profil « Par défaut » ne se modifie pas");
        }
        let name = self.profile_name(name, Some(id))?;
        let p = self
            .profiles
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or("Ce profil n’existe plus")?;
        p.name = name;
        p.hidden_categories = hidden;
        Ok(())
    }

    /// Removes a profile. If it was in use, "Par défaut" takes over, with its own mix; when no
    /// other profile is left, there are no profiles at all, and the mix stays as it is.
    pub fn remove_profile(&mut self, id: &str) -> bool {
        if id == DEFAULT_PROFILE || !self.profiles.iter().any(|p| p.id == id) {
            return false;
        }
        if self.settings.profile.as_deref() == Some(id) {
            self.switch_profile(DEFAULT_PROFILE);
        }
        self.profiles.retain(|p| p.id != id);
        if self.profiles.len() <= 1 {
            self.profiles.clear();
            self.settings.profile = None;
        }
        true
    }

    /// The profile after the one in use, round the list; None when there is no other.
    pub fn next_profile(&self) -> Option<&Profile> {
        if self.profiles.len() < 2 {
            return None;
        }
        let at = self
            .profiles
            .iter()
            .position(|p| Some(p.id.as_str()) == self.settings.profile.as_deref())
            .unwrap_or(0);
        self.profiles.get((at + 1) % self.profiles.len())
    }

    /// Every global hotkey the app needs, as (accelerator, vk, mods, action).
    /// Unparseable strings are skipped.
    pub fn hotkeys(&self) -> Vec<Hotkey> {
        let mut list = Vec::new();
        let mut add = |accel: &Option<String>, action: Action| {
            if let Some(accel) = accel
                && let Some((vk, mods)) = keys::parse_accelerator(accel)
            {
                list.push(Hotkey {
                    accel: accel.clone(),
                    vk,
                    mods,
                    action,
                });
            }
        };
        // What the profile in use puts aside gets no key: it is another game's.
        let hidden = self.hidden_sounds();
        for s in self
            .sounds
            .iter()
            .filter(|s| !hidden.contains(s.id.as_str()))
        {
            add(&s.hotkey, Action::Play(s.id.clone()));
        }
        for c in self
            .categories
            .iter()
            .filter(|c| self.category_shown(&c.id))
        {
            add(&c.hotkey, Action::Random(c.id.clone()));
        }
        for a in GlobalAction::ALL {
            add(self.settings.hotkeys.get(a), Action::Global(a));
        }
        list
    }

    /// Who already uses this hotkey, as a label, or None. `except` is the owner being edited.
    pub fn hotkey_owner(&self, accel: &str, except: &Action) -> Option<String> {
        let taken = |h: &Option<String>| h.as_deref().is_some_and(|h| keys::same_hotkey(h, accel));
        if let Some(s) = self
            .sounds
            .iter()
            .find(|s| !matches!(except, Action::Play(id) if *id == s.id) && taken(&s.hotkey))
        {
            return Some(format!("« {} »", s.title));
        }
        if let Some(c) = self
            .categories
            .iter()
            .find(|c| !matches!(except, Action::Random(id) if *id == c.id) && taken(&c.hotkey))
        {
            return Some(format!("la catégorie « {} »", c.name));
        }
        GlobalAction::ALL
            .into_iter()
            .find(|&a| *except != Action::Global(a) && taken(self.settings.hotkeys.get(a)))
            .map(|a| format!("« {} »", a.label()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    Play(String),   // sound id
    Random(String), // category id: one of its sounds
    Global(GlobalAction),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hotkey {
    pub accel: String,
    pub vk: u32,
    pub mods: u32,
    pub action: Action,
}

// ---------- Untrusted JSON -> Library ----------

fn num(v: Option<&Value>, min: f64, max: f64) -> Option<f64> {
    v.and_then(Value::as_f64)
        .filter(|x| x.is_finite())
        .map(|x| x.clamp(min, max))
}

fn string(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn device(v: Option<&Value>) -> Option<Device> {
    let o = v?.as_object()?;
    Some(Device {
        id: o.get("id")?.as_str()?.to_string(),
        label: o
            .get("label")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
    })
}

fn boolean(v: Option<&Value>) -> Option<bool> {
    v.and_then(Value::as_bool)
}

/// The extra microphones: named devices only, each once, as many as can be mixed.
fn extra_mics(v: Option<&Value>) -> Vec<ExtraMic> {
    let mut mics: Vec<ExtraMic> = Vec::new();
    for m in v.and_then(Value::as_array).into_iter().flatten() {
        let Some(device) = device(m.get("device")).filter(|d| !d.id.is_empty()) else {
            continue;
        };
        if mics.len() == MAX_EXTRA_MICS || mics.iter().any(|x| x.device.id == device.id) {
            continue;
        }
        mics.push(ExtraMic {
            device,
            volume: num(m.get("volume"), 0.0, 2.0).unwrap_or(1.0),
            muted: boolean(m.get("muted")) == Some(true),
            noise: boolean(m.get("noise")) == Some(true),
            sends: sends(m.get("sends"), Sends::OTHERS),
        });
    }
    mics
}

/// Where a source goes: a number of bits, one per output. Anything else is `default`.
fn sends(v: Option<&Value>, default: Sends) -> Sends {
    v.and_then(Value::as_u64)
        .and_then(|n| u8::try_from(n).ok())
        .map_or(default, Sends::from_bits)
}

/// One number per output, each from 0 to 2: what is missing or wrong is `default`'s.
fn levels<const N: usize>(v: Option<&Value>, default: [f64; N]) -> [f64; N] {
    let list = v.and_then(Value::as_array);
    std::array::from_fn(|i| num(list.and_then(|l| l.get(i)), 0.0, 2.0).unwrap_or(default[i]))
}

/// The added outputs: named devices only, each once. A slot that is not a device stays empty.
fn extra_outputs(v: Option<&Value>) -> [Option<Device>; MAX_OUTPUTS] {
    let list = v.and_then(Value::as_array);
    let mut outputs: [Option<Device>; MAX_OUTPUTS] = Default::default();
    for i in 0..MAX_OUTPUTS {
        let Some(d) = device(list.and_then(|l| l.get(i))).filter(|d| !d.id.is_empty()) else {
            continue;
        };
        if !outputs.iter().flatten().any(|x| x.id == d.id) {
            outputs[i] = Some(d);
        }
    }
    outputs
}

/// The mix as stored (in the settings, or in a profile): what is missing or wrong is `d`'s.
fn mix(m: &serde_json::Map<String, Value>, d: &Mix) -> Mix {
    Mix {
        monitor_volume: num(m.get("monitorVolume"), 0.0, 2.0).unwrap_or(d.monitor_volume),
        cable_volume: num(m.get("cableVolume"), 0.0, 2.0).unwrap_or(d.cable_volume),
        out_volume: levels(m.get("outVolume"), d.out_volume),
        bus_volume: levels(m.get("busVolume"), d.bus_volume),
        sounds_sends: sends(m.get("soundsSends"), d.sounds_sends),
        mic_sends: sends(m.get("micSends"), d.mic_sends),
        app_sends: sends(m.get("appSends"), d.app_sends),
        mic_volume: num(m.get("micVolume"), 0.0, 2.0).unwrap_or(d.mic_volume),
        app_volume: num(m.get("appVolume"), 0.0, 2.0).unwrap_or(d.app_volume),
        mic_noise_suppression: boolean(m.get("micNoiseSuppression")) == Some(true),
        noise_strength: num(m.get("noiseStrength"), 0.0, 2.0)
            .map_or(d.noise_strength, |n| n.round() as u8),
        ducking: boolean(m.get("ducking")) == Some(true),
        extra_mics: extra_mics(m.get("extraMics")),
    }
}

/// Data read from disk is untrusted: keep only well-formed fields, fill the rest with defaults.
pub fn normalize_library(raw: &Value) -> Library {
    let empty = serde_json::Map::new();
    let src = raw.as_object().unwrap_or(&empty);
    let sounds: Vec<Sound> = src
        .get("sounds")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|s| {
            let s = s.as_object()?;
            let id = s.get("id")?.as_str()?;
            let path = s.get("path")?.as_str()?;
            Some(Sound {
                id: id.to_string(),
                path: path.to_string(),
                title: string(s.get("title"))
                    .unwrap_or_else(|| clean_title(&title_from_path(path))),
                volume: num(s.get("volume"), 0.0, 2.0).unwrap_or(1.0),
                rate: num(s.get("rate"), 0.5, 2.0).unwrap_or(1.0),
                mode: s.get("mode").and_then(Mode::parse).unwrap_or(Mode::Default),
                hotkey: string(s.get("hotkey")),
                favorite: boolean(s.get("favorite")) == Some(true),
                plays: num(s.get("plays"), 0.0, 9.007_199_254_740_991e15).unwrap_or(0.0) as u64,
                duration: num(s.get("duration"), 0.0, 86400.0),
                image: boolean(s.get("image")) == Some(true),
                start: num(s.get("start"), 0.0, 86400.0).unwrap_or(0.0),
                end: num(s.get("end"), 0.0, 86400.0),
                fade_in: num(s.get("fadeIn"), 0.0, MAX_FADE).unwrap_or(0.0),
                fade_out: num(s.get("fadeOut"), 0.0, MAX_FADE).unwrap_or(0.0),
            })
        })
        .collect();
    let categories: Vec<Category> = src
        .get("categories")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let c = c.as_object()?;
            let sound_ids = c
                .get("soundIds")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|id| sounds.iter().any(|s| s.id == *id))
                .map(str::to_string)
                .collect();
            Some(Category {
                id: c.get("id")?.as_str()?.to_string(),
                name: c.get("name")?.as_str()?.to_string(),
                sound_ids,
                hotkey: string(c.get("hotkey")),
            })
        })
        .collect();

    let s = src
        .get("settings")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let d = Settings::default();
    let hk = s
        .get("hotkeys")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let cable_device = match s.get("cableDevice") {
        Some(Value::Null) => Cable::Off,
        v => match device(v) {
            Some(dev) if dev.id == MIC_FILTER_ID => Cable::Filter,
            Some(dev) => Cable::Device(dev),
            None => Cable::Unset,
        },
    };
    let mode = s
        .get("defaultMode")
        .and_then(Mode::parse)
        .filter(|m| *m != Mode::Default);
    let board = mix(s, &Mix::of(&d));
    let mut settings = Settings {
        monitor_device: device(s.get("monitorDevice")).unwrap_or(d.monitor_device),
        cable_device,
        mic_device: device(s.get("micDevice")).unwrap_or(d.mic_device),
        mic_enabled: boolean(s.get("micEnabled")).unwrap_or(d.mic_enabled),
        mic_muted: boolean(s.get("micMuted")) == Some(true),
        mic_noise_suppression: board.mic_noise_suppression,
        noise_strength: board.noise_strength,
        ducking: board.ducking,
        mic_volume: board.mic_volume,
        extra_mics: board.extra_mics,
        monitor_volume: board.monitor_volume,
        cable_volume: board.cable_volume,
        out_volume: board.out_volume,
        bus_volume: board.bus_volume,
        extra_outputs: extra_outputs(s.get("extraOutputs")),
        sounds_sends: board.sounds_sends,
        mic_sends: board.mic_sends,
        app_sends: board.app_sends,
        app_volume: board.app_volume,
        app_muted: boolean(s.get("appMuted")) == Some(true),
        normalize: boolean(s.get("normalize")).unwrap_or(d.normalize),
        default_mode: mode.unwrap_or(d.default_mode),
        exclusive: boolean(s.get("exclusive")) == Some(true),
        max_voices: num(s.get("maxVoices"), 1.0, 64.0).map_or(d.max_voices, |n| n.round() as u32),
        hotkeys: GlobalHotkeys {
            stop_all: string(hk.get("stopAll")),
            pause_all: string(hk.get("pauseAll")),
            vol_up: string(hk.get("volUp")),
            vol_down: string(hk.get("volDown")),
            toggle_app: string(hk.get("toggleApp")),
            toggle_mic: string(hk.get("toggleMic")),
            next_profile: string(hk.get("nextProfile")),
        },
        close_to_tray: boolean(s.get("closeToTray")).unwrap_or(d.close_to_tray),
        tray_tip_shown: boolean(s.get("trayTipShown")) == Some(true),
        install_offered: boolean(s.get("installOffered")) == Some(true),
        library_url: string(s.get("libraryUrl")).unwrap_or_default(),
        library_code: string(s.get("libraryCode")).unwrap_or_default(),
        profile: None,
    };
    let profiles = profiles(src.get("profiles"), &categories, &settings);
    // With profiles there is always one in use; without, none.
    settings.profile = (!profiles.is_empty()).then(|| {
        string(s.get("profile"))
            .filter(|id| profiles.iter().any(|p| p.id == *id))
            .unwrap_or_else(|| DEFAULT_PROFILE.into())
    });
    Library {
        version: 1,
        sounds,
        categories,
        profiles,
        settings,
    }
}

/// The profiles of a library file: well-formed ones, with unique ids and names, and "Par défaut"
/// first and always present when there are any.
fn profiles(raw: Option<&Value>, categories: &[Category], settings: &Settings) -> Vec<Profile> {
    let empty = serde_json::Map::new();
    let mut list: Vec<Profile> = Vec::new();
    for p in raw.and_then(Value::as_array).into_iter().flatten() {
        let Some(p) = p.as_object() else { continue };
        let (Some(id), Some(name)) = (string(p.get("id")), string(p.get("name"))) else {
            continue;
        };
        let name: String = name.trim().chars().take(40).collect();
        let taken = |list: &[Profile]| {
            list.iter()
                .any(|q| q.id == id || q.name.to_lowercase() == name.to_lowercase())
        };
        if name.is_empty() || taken(&list) || list.len() == MAX_PROFILES {
            continue;
        }
        let hidden_categories = p
            .get("hiddenCategories")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|h| categories.iter().any(|c| c.id == *h))
            .map(str::to_string)
            .collect();
        list.push(Profile {
            id,
            name,
            mix: mix(
                p.get("mix").and_then(Value::as_object).unwrap_or(&empty),
                &Mix::of(settings),
            ),
            hidden_categories,
        });
    }
    if list.is_empty() {
        return list;
    }
    match list.iter().position(|p| p.id == DEFAULT_PROFILE) {
        Some(at) => {
            let mut default = list.remove(at);
            default.hidden_categories.clear();
            list.insert(0, default);
        }
        None => list.insert(
            0,
            Profile {
                id: DEFAULT_PROFILE.into(),
                name: DEFAULT_PROFILE_NAME.into(),
                mix: Mix::of(settings),
                hidden_categories: Vec::new(),
            },
        ),
    }
    list
}

// ---------- Titles, search, time ----------

pub fn title_from_path(p: &str) -> String {
    let base = p.rsplit(['\\', '/']).next().unwrap_or("");
    match base.rfind('.') {
        Some(i) if i + 1 < base.len() => base[..i].to_string(),
        _ => base.to_string(),
    }
}

/// "kirby-falling-meme-scream-made-with-Voicemod" -> "kirby falling meme scream"
pub fn clean_title(raw: &str) -> String {
    let original = raw.trim();
    let mut t = original;
    // [-_ ]*made[-_ ]with[-_ ]voicemod at the end, any case.
    let lower = t.to_lowercase();
    if lower.len() == t.len() {
        for sep1 in ['-', '_', ' '] {
            for sep2 in ['-', '_', ' '] {
                let suffix = format!("made{sep1}with{sep2}voicemod");
                if lower.ends_with(&suffix) {
                    t = t[..t.len() - suffix.len()].trim_end_matches(['-', '_', ' ']);
                }
            }
        }
    }
    let mut t = t.trim().to_string();
    if !t.chars().any(char::is_whitespace) {
        t = t
            .split(['-', '_'])
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
    }
    if t.is_empty() {
        original.to_string()
    } else {
        t
    }
}

fn fold_accent(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'ď' => 'd',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
        'ĥ' => 'h',
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' => 'i',
        'ĵ' => 'j',
        'ķ' => 'k',
        'ĺ' | 'ļ' | 'ľ' => 'l',
        'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ō' | 'ŏ' | 'ő' => 'o',
        'ŕ' | 'ŗ' | 'ř' => 'r',
        'ś' | 'ŝ' | 'ş' | 'š' => 's',
        'ţ' | 'ť' => 't',
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
        'ŵ' => 'w',
        'ý' | 'ÿ' | 'ŷ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        _ => c,
    }
}

/// Case- and accent-insensitive form used by the search box ("Même" matches "meme").
pub fn search_key(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .map(fold_accent)
        .collect()
}

pub fn format_time(sec: f64) -> String {
    let s = if sec.is_finite() && sec > 0.0 {
        sec.floor() as u64
    } else {
        0
    };
    format!("{}:{:02}", s / 60, s % 60)
}

pub fn parse_duration(text: &str) -> Option<f64> {
    text.split(':').try_fold(0.0, |acc, p| {
        p.trim()
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .map(|n| acc * 60.0 + n)
    })
}

// ---------- Loudness ----------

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

// ---------- Library edits ----------

/// Moves the item at `from` next to the one at `target`: just before it, or just after it.
pub fn reorder<T>(list: &mut Vec<T>, from: usize, target: usize, after: bool) {
    if from == target || from >= list.len() || target >= list.len() {
        return;
    }
    let item = list.remove(from);
    let target = if from < target { target - 1 } else { target };
    list.insert(if after { target + 1 } else { target }, item);
}

fn path_parts(p: &str) -> Vec<String> {
    p.split(['\\', '/'])
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Missing sounds found again among `files`, as (sound id, new path). A file is recognized by
/// its name; between files of the same name, the one whose folders end like the old path's
/// wins. A file is given to one sound only.
pub fn relink(missing: &[(String, String)], files: &[String]) -> Vec<(String, String)> {
    let parts: Vec<Vec<String>> = files.iter().map(|f| path_parts(f)).collect();
    let mut taken = vec![false; files.len()];
    let mut found = Vec::new();
    for (id, old) in missing {
        let old = path_parts(old);
        let Some(name) = old.last() else { continue };
        let mut best: Option<(usize, usize)> = None; // (file, path parts in common)
        for (i, f) in parts.iter().enumerate() {
            if taken[i] || f.last() != Some(name) {
                continue;
            }
            let common = f
                .iter()
                .rev()
                .zip(old.iter().rev())
                .take_while(|(a, b)| a == b)
                .count();
            if best.is_none_or(|(_, c)| common > c) {
                best = Some((i, common));
            }
        }
        if let Some((i, _)) = best {
            taken[i] = true;
            found.push((id.clone(), files[i].clone()));
        }
    }
    found
}

// ---------- Devices ----------

/// Saved device -> current device name. "" is the Windows default. Names are compared to
/// the id first, then the label (ids saved by the Electron version were Chromium hashes).
pub fn resolve_device(names: &[String], saved: &Device) -> Option<String> {
    if saved.id.is_empty() {
        return Some(String::new());
    }
    names
        .iter()
        .find(|n| **n == saved.id)
        .or_else(|| names.iter().find(|n| **n == saved.label))
        .cloned()
}

pub fn is_virtual_cable(name: &str) -> bool {
    let n = name.to_lowercase();
    ["cable input", "vb-audio", "voicemeeter input"]
        .iter()
        .any(|k| n.contains(k))
}

/// The capture side of a virtual cable: mixing it back in would loop the sounds.
pub fn is_cable_capture(name: &str) -> bool {
    let n = name.to_lowercase();
    n.contains("cable output") || n.contains("vb-audio")
}

// ---------- Microphone filter (native/) ----------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FilterStatus {
    pub ok: bool,
    pub error: String,
    pub dll: bool,
    pub installed: Vec<String>,
    pub soundpad: Vec<String>,
    pub eligible: Vec<String>,
    pub outdated: bool, // the installed filter is older than this app's
}

/// What the app sees of the filter's ring (native/shared.h).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterLive {
    NoMap,     // not loaded: not installed, or no app records the microphone
    Idle,      // loaded, but no microphone processed for a second
    Live(u32), // a microphone at this rate receives the sounds
}

pub fn filter_error(code: &str) -> String {
    match code {
        "not-admin" => "Windows n’a pas donné les droits administrateur.".into(),
        "not-built" => "Filtre absent de cette version : compile native\\build.cmd (g++ de MSYS2), puis l’appli.".into(),
        "no-mic" => "Aucun micro compatible.".into(),
        "cancelled" => "Autorisation refusée.".into(),
        "tampered" => "Le script du filtre a été modifié sur le disque avant de s’exécuter : rien n’a été fait.".into(),
        "bad-dll" => "Le filtre a été modifié avant d’être installé : installation annulée.".into(),
        other => other.into(),
    }
}

fn quoted_list(names: &[String]) -> String {
    names
        .iter()
        .map(|n| format!("« {n} »"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Settings text about the filter. status: None while unknown.
pub fn filter_message(status: Option<&FilterStatus>, live: FilterLive) -> String {
    let Some(status) = status else {
        return "Vérification du filtre…".into();
    };
    if !status.ok {
        return format!("État du filtre inconnu : {}", filter_error(&status.error));
    }
    if status.installed.is_empty() {
        if status.eligible.is_empty() {
            return "Aucun micro compatible : le filtre se pose sur un micro branché qui n’a pas déjà un effet du fabricant.".into();
        }
        let soundpad = if status.soundpad.is_empty() {
            ""
        } else {
            " Il remplace celui de Soundpad : Soundpad n’enverra plus de son tant que ce filtre est là, et le retirer remet celui de Soundpad."
        };
        return format!(
            "Filtre non installé. Il se posera sur {}. Windows demandera l’autorisation, et le son du PC se coupera une seconde.{soundpad}",
            quoted_list(&status.eligible)
        );
    }
    let at = quoted_list(&status.installed);
    match live {
        FilterLive::Live(_) => {
            format!("Actif sur {at} : toutes les applis qui écoutent ce micro entendent les sons.")
        }
        FilterLive::Idle => {
            format!("Installé sur {at}. Aucune appli n’écoute ce micro en ce moment.")
        }
        FilterLive::NoMap => format!(
            "Installé sur {at}. Il se met en marche dès qu’une appli (Discord, un jeu…) écoute ce micro."
        ),
    }
}

// ---------- Updates ----------

fn version_numbers(v: &str) -> Option<Vec<u64>> {
    v.trim_start_matches('v')
        .split('.')
        .map(|n| n.parse().ok())
        .collect()
}

/// Whether the release `latest` ("v0.2.14") is newer than the running `current` ("0.2.13").
/// Anything but dotted numbers is never newer.
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (version_numbers(latest), version_numbers(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

// ---------- Ids ----------

pub fn new_id() -> String {
    // A random GUID, written like crypto.randomUUID().
    let g = unsafe { windows::Win32::System::Com::CoCreateGuid() }.unwrap_or_default();
    let d4 = g.data4;
    format!(
        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        g.data1, g.data2, g.data3, d4[0], d4[1], d4[2], d4[3], d4[4], d4[5], d4[6], d4[7]
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::HashSet;

    #[test]
    fn clean_title_strips_the_voicemod_suffix_and_slug_dashes() {
        assert_eq!(
            clean_title("kirby-falling-meme-scream-made-with-Voicemod"),
            "kirby falling meme scream"
        );
        assert_eq!(
            clean_title("3fs-fart-(slow)-made-with-Voicemod"),
            "3fs fart (slow)"
        );
        assert_eq!(clean_title("El Azhar - El Djihad"), "El Azhar - El Djihad");
        assert_eq!(clean_title("made-with-Voicemod"), "made-with-Voicemod");
        assert_eq!(
            title_from_path("C:\\soundpad\\ba dum tss.mp3"),
            "ba dum tss"
        );
        assert_eq!(title_from_path("/x/y/file.name.ogg"), "file.name");
    }

    #[test]
    fn time_and_search_helpers() {
        assert_eq!(format_time(0.0), "0:00");
        assert_eq!(format_time(203.9), "3:23");
        assert_eq!(format_time(f64::NAN), "0:00");
        assert_eq!(parse_duration("3:23"), Some(203.0));
        assert_eq!(parse_duration("1:02:03"), Some(3723.0));
        assert_eq!(parse_duration("abc"), None);
        assert_eq!(search_key("Même PAS"), "meme pas");
        assert_eq!(search_key("E\u{301}te\u{301}"), "ete");
    }

    #[test]
    fn hotkeys_list_sounds_and_global_actions_skipping_invalid_strings() {
        let lib = normalize_library(&json!({
            "sounds": [
                { "id": "a", "path": "C:\\a.mp3", "hotkey": "Pause" },
                { "id": "b", "path": "C:\\b.mp3", "hotkey": "Bogus+Key" },
                { "id": "c", "path": "C:\\c.mp3" },
            ],
            "settings": { "hotkeys": { "stopAll": "Ctrl+num0" } },
        }));
        assert_eq!(
            lib.hotkeys(),
            vec![
                Hotkey {
                    accel: "Pause".into(),
                    vk: 19,
                    mods: 0,
                    action: Action::Play("a".into())
                },
                Hotkey {
                    accel: "Ctrl+num0".into(),
                    vk: 96,
                    mods: 2,
                    action: Action::Global(GlobalAction::StopAll)
                },
            ]
        );
        assert_eq!(
            lib.hotkey_owner("pause", &Action::Global(GlobalAction::VolUp))
                .as_deref(),
            Some("« a »")
        );
        assert_eq!(lib.hotkey_owner("Pause", &Action::Play("a".into())), None);
        assert_eq!(
            lib.hotkey_owner("Control+num0", &Action::Play("a".into()))
                .as_deref(),
            Some("« Tout arrêter »")
        );
    }

    #[test]
    fn a_category_hotkey_plays_one_of_its_sounds_at_random() {
        let lib = normalize_library(&json!({
            "sounds": [{ "id": "a", "path": "C:\\a.mp3" }],
            "categories": [{ "id": "c", "name": "Memes", "soundIds": ["a"], "hotkey": "F13" }],
        }));
        assert_eq!(lib.hotkeys()[0].action, Action::Random("c".into()));
        assert_eq!(
            lib.hotkey_owner("F13", &Action::Play("a".into()))
                .as_deref(),
            Some("la catégorie « Memes »")
        );
        assert_eq!(lib.hotkey_owner("F13", &Action::Random("c".into())), None);

        assert_eq!(pick_random(&[], None, 7), None);
        assert_eq!(pick_random(&["a"], Some("a"), 7), Some("a"));
        for seed in 0..20 {
            assert_ne!(pick_random(&["a", "b", "c"], Some("b"), seed), Some("b"));
        }
        let picked: HashSet<&str> = (0..20)
            .filter_map(|seed| pick_random(&["a", "b", "c"], None, seed))
            .collect();
        assert_eq!(picked.len(), 3);
    }

    #[test]
    fn reorder_moves_an_item_before_or_after_another() {
        let moved = |from, target, after| {
            let mut v = vec!['a', 'b', 'c', 'd'];
            reorder(&mut v, from, target, after);
            v.into_iter().collect::<String>()
        };
        assert_eq!(moved(0, 2, false), "bacd");
        assert_eq!(moved(0, 2, true), "bcad");
        assert_eq!(moved(3, 1, false), "adbc");
        assert_eq!(moved(3, 0, true), "adbc");
        assert_eq!(moved(1, 1, true), "abcd");
        assert_eq!(moved(9, 1, true), "abcd");
    }

    #[test]
    fn relink_finds_files_by_name_preferring_the_same_folders() {
        let missing = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
            pairs
                .iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect()
        };
        let files: Vec<String> = [
            r"D:\Sons\memes\boom.mp3",
            r"D:\Sons\films\boom.mp3",
            r"D:\Sons\Wow.MP3",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(
            relink(
                &missing(&[
                    ("1", r"C:\Users\x\films\boom.mp3"),
                    ("2", r"C:\old\wow.mp3"),
                    ("3", r"C:\old\gone.mp3"),
                ]),
                &files
            ),
            missing(&[("1", r"D:\Sons\films\boom.mp3"), ("2", r"D:\Sons\Wow.MP3")])
        );
        // One file, two sounds of that name: the first one gets it.
        assert_eq!(
            relink(
                &missing(&[("1", r"C:\a\wow.mp3"), ("2", r"C:\b\wow.mp3")]),
                &files
            ),
            missing(&[("1", r"D:\Sons\Wow.MP3")])
        );
    }

    #[test]
    fn is_newer_compares_dotted_numbers() {
        assert!(is_newer("v0.2.14", "0.2.13"));
        assert!(is_newer("0.10.0", "0.9.99"));
        assert!(!is_newer("v0.2.13", "0.2.13"));
        assert!(!is_newer("v0.2.9", "0.2.13"));
        assert!(!is_newer("v0.3.0-beta", "0.2.13"));
        assert!(!is_newer("", "0.2.13"));
    }

    fn sine(amp: f32, seconds: usize) -> Vec<f32> {
        (0..seconds * 48000)
            .map(|i| amp * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 48000.0).sin())
            .collect()
    }

    #[test]
    fn analyse_measures_peak_and_gated_rms_ignoring_silence() {
        let tone = sine(0.5, 1);
        let stereo: Vec<f32> = tone.iter().flat_map(|&v| [v, v]).collect();
        let (peak, rms) = analyse(&stereo, 2, 48000);
        assert!((peak - 0.5).abs() < 1e-3);
        assert!((rms - 0.5 / 2f32.sqrt()).abs() < 2e-3);
        let mut padded = vec![0f32; 48000 * 4];
        padded[48000..96000].copy_from_slice(&tone);
        assert!(
            (analyse(&padded, 1, 48000).1 - rms).abs() < 2e-3,
            "silence must not lower loudness"
        );
        assert_eq!(analyse(&[0.0; 1000], 1, 48000), (0.0, 0.0));
        assert_eq!(analyse(&[], 2, 48000), (0.0, 0.0));
    }

    #[test]
    fn normalize_gain_targets_minus_18_dbfs_without_clipping_within_12_db() {
        let target = 10f32.powf(-18.0 / 20.0);
        assert!((normalize_gain(0.5, target) - 1.0).abs() < 1e-6);
        assert!(normalize_gain(1.0, 0.5) < 0.3);
        assert_eq!(normalize_gain(0.8, 0.01), 1.0 / 0.8);
        assert_eq!(normalize_gain(0.01, 0.001), 4.0);
        assert_eq!(normalize_gain(0.0, 0.0), 1.0);
    }

    #[test]
    fn plan_play_covers_every_mode() {
        assert_eq!(
            plan_play(Mode::Overlap, &[1], &[1, 2], false),
            (vec![], true)
        );
        assert_eq!(
            plan_play(Mode::Restart, &[1], &[1, 2], false),
            (vec![1], true)
        );
        assert_eq!(
            plan_play(Mode::Toggle, &[1], &[1, 2], false),
            (vec![1], false)
        );
        assert_eq!(plan_play(Mode::Toggle, &[], &[2], false), (vec![], true));
        assert_eq!(
            plan_play(Mode::Overlap, &[], &[2, 3], true),
            (vec![2, 3], true)
        );
        assert_eq!(
            plan_play(Mode::Toggle, &[3], &[2, 3], true),
            (vec![3], false)
        );
        let s = Settings {
            default_mode: Mode::Restart,
            ..Settings::default()
        };
        let mut sound = Sound::new("C:\\a.mp3");
        assert_eq!(effective_mode(&sound, &s), Mode::Restart);
        sound.mode = Mode::Toggle;
        assert_eq!(effective_mode(&sound, &s), Mode::Toggle);
    }

    #[test]
    fn resolve_device_falls_back_to_the_label() {
        let names = vec![
            "Casque (TONOR)".to_string(),
            "CABLE Input (VB-Audio Virtual Cable)".to_string(),
        ];
        let dev = |id: &str, label: &str| Device {
            id: id.into(),
            label: label.into(),
        };
        assert_eq!(
            resolve_device(&names, &dev("Casque (TONOR)", "x")).as_deref(),
            Some("Casque (TONOR)")
        );
        assert_eq!(
            resolve_device(&names, &dev("chromium-hash", "Casque (TONOR)")).as_deref(),
            Some("Casque (TONOR)")
        );
        assert_eq!(resolve_device(&names, &dev("", "")).as_deref(), Some(""));
        assert_eq!(resolve_device(&names, &dev("gone", "gone")), None);
        assert!(is_virtual_cable(&names[1]) && !is_virtual_cable(&names[0]));
    }

    #[test]
    fn filter_message_follows_install_state_then_the_ring() {
        let mic = "Microphone (TONOR TD510 Dynamic Mic)".to_string();
        let base = FilterStatus {
            ok: true,
            eligible: vec![mic.clone()],
            ..Default::default()
        };
        assert!(filter_message(None, FilterLive::NoMap).contains("Vérification"));
        let refused = FilterStatus {
            error: "cancelled".into(),
            ..Default::default()
        };
        assert!(filter_message(Some(&refused), FilterLive::NoMap).contains("Autorisation refusée"));
        let none = FilterStatus {
            eligible: vec![],
            ..base.clone()
        };
        assert!(filter_message(Some(&none), FilterLive::NoMap).contains("Aucun micro compatible"));
        let fresh = filter_message(Some(&base), FilterLive::NoMap);
        assert!(
            fresh.contains("non installé")
                && fresh.contains("TONOR")
                && !fresh.contains("Soundpad")
        );
        let sp = FilterStatus {
            soundpad: vec![mic.clone()],
            ..base.clone()
        };
        assert!(
            filter_message(Some(&sp), FilterLive::NoMap).contains("remplace celui de Soundpad")
        );
        let on = FilterStatus {
            dll: true,
            installed: vec![mic],
            ..base
        };
        assert!(
            filter_message(Some(&on), FilterLive::Live(48000))
                .starts_with("Actif sur « Microphone (TONOR")
        );
        assert!(filter_message(Some(&on), FilterLive::Idle).contains("Aucune appli"));
        assert!(filter_message(Some(&on), FilterLive::NoMap).contains("dès qu’une appli"));
        assert!(filter_error("not-built").contains("build.cmd"));
        assert_eq!(filter_error("weird"), "weird");
    }

    #[test]
    fn the_fades_of_a_sound_are_read_bounded_and_written_only_when_there_are_any() {
        let lib = normalize_library(&json!({ "sounds": [
            { "id": "a", "path": "C:\\a.mp3", "fadeIn": 99, "fadeOut": -3 },
            { "id": "b", "path": "C:\\b.mp3", "fadeIn": 0.5, "fadeOut": "x" },
            { "id": "c", "path": "C:\\c.mp3" },
        ] }));
        let fades: Vec<(f64, f64)> = lib.sounds.iter().map(|s| (s.fade_in, s.fade_out)).collect();
        assert_eq!(fades, [(MAX_FADE, 0.0), (0.5, 0.0), (0.0, 0.0)]);
        let written = serde_json::to_value(&lib).unwrap();
        let sounds = written["sounds"].as_array().unwrap();
        assert_eq!(sounds[1]["fadeIn"], 0.5);
        assert!(sounds[1].get("fadeOut").is_none() && sounds[2].get("fadeIn").is_none());
        // What is read back is what was written.
        assert_eq!(normalize_library(&written).sounds, lib.sounds);
        assert!(lib.sounds[0].altered() && !lib.sounds[2].altered());
    }

    #[test]
    fn normalize_library_keeps_valid_data_and_repairs_the_rest() {
        let empty = normalize_library(&Value::Null);
        assert!(empty.sounds.is_empty());
        assert_eq!(empty.settings.cable_device, Cable::Unset);
        assert_eq!(empty.settings.default_mode, Mode::Overlap);

        let lib = normalize_library(&json!({
            "sounds": [
                { "id": "a", "path": "C:\\a.mp3", "volume": 9, "rate": 0.1, "mode": "weird", "plays": -3, "title": "" },
                { "id": "b" },
                "junk",
            ],
            "categories": [{ "id": "c", "name": "Mes sons", "soundIds": ["a", "ghost"] }, { "name": "no id" }],
            "settings": { "cableDevice": null, "maxVoices": 500, "hotkeys": { "stopAll": "Pause", "bogus": "F1" } },
        }));
        assert_eq!(lib.sounds.len(), 1);
        let a = &lib.sounds[0];
        assert_eq!(
            (a.volume, a.rate, a.mode, a.plays, a.title.as_str()),
            (2.0, 0.5, Mode::Default, 0, "a")
        );
        assert_eq!(
            lib.categories,
            vec![Category {
                id: "c".into(),
                name: "Mes sons".into(),
                sound_ids: vec!["a".into()],
                hotkey: None,
            }]
        );
        assert_eq!(lib.settings.cable_device, Cable::Off);
        assert_eq!(lib.settings.max_voices, 64);
        assert_eq!(
            lib.settings.hotkeys,
            GlobalHotkeys {
                stop_all: Some("Pause".into()),
                ..Default::default()
            }
        );
    }

    #[test]
    fn the_library_round_trips_through_json() {
        let mut lib = Library::default();
        lib.sounds.push(Sound::new("C:\\x\\ba dum tss.mp3"));
        lib.settings.cable_device = Cable::Filter;
        lib.settings.hotkeys.vol_up = Some("Ctrl+Up".into());
        lib.settings.close_to_tray = false;
        lib.categories.push(Category {
            id: "c".into(),
            name: "Memes".into(),
            sound_ids: vec![lib.sounds[0].id.clone()],
            hotkey: Some("F13".into()),
        });
        let text = serde_json::to_string(&lib).unwrap();
        assert_eq!(
            normalize_library(&serde_json::from_str(&text).unwrap()),
            lib
        );
        // Unset is written as an absent key, Off as null: the two must not merge.
        let unset = serde_json::to_value(Library::default()).unwrap();
        assert!(unset["settings"].get("cableDevice").is_none());
        lib.settings.cable_device = Cable::Off;
        assert!(serde_json::to_value(&lib).unwrap()["settings"]["cableDevice"].is_null());
    }

    #[test]
    fn the_extra_microphones_are_cleaned_when_read() {
        let read = |mics: Value| normalize_library(&json!({ "settings": { "extraMics": mics } }));
        assert!(read(json!("junk")).settings.extra_mics.is_empty());
        let mic = |id: &str, volume: f64, muted: bool| json!({ "device": { "id": id, "label": id }, "volume": volume, "muted": muted });
        let lib = read(json!([
            mic("Casque", 9.0, true),
            mic("", 1.0, false),             // the default is the main microphone
            mic("Casque", 0.5, false),       // each device once
            { "device": "junk" },
            mic("Scène", 0.5, false),
            mic("C", 1.0, false),
            mic("D", 1.0, false),
            mic("E", 1.0, false),            // one too many
        ]));
        let names: Vec<_> = lib
            .settings
            .extra_mics
            .iter()
            .map(|m| &m.device.id[..])
            .collect();
        assert_eq!(names, ["Casque", "Scène", "C", "D"]);
        assert_eq!(lib.settings.extra_mics[0].volume, 2.0);
        assert!(lib.settings.extra_mics[0].muted);
        assert_eq!(lib.settings.extra_mics[1].volume, 0.5);
        // The noise reduction is per microphone, off unless asked; the main voice's mute is saved.
        assert!(lib.settings.extra_mics.iter().all(|m| !m.noise));
        let with_noise = normalize_library(&json!({ "settings": {
            "micMuted": true,
            "extraMics": [{ "device": { "id": "Scène", "label": "Scène" }, "noise": true }],
        } }));
        assert!(with_noise.settings.extra_mics[0].noise && with_noise.settings.mic_muted);
        assert!(!normalize_library(&json!({})).settings.mic_muted);
        // Written only when there is one, and read back as it was.
        assert!(
            serde_json::to_value(Library::default()).unwrap()["settings"]
                .get("extraMics")
                .is_none()
        );
        let text = serde_json::to_string(&lib).unwrap();
        assert_eq!(
            normalize_library(&serde_json::from_str(&text).unwrap()),
            lib
        );
    }

    #[test]
    fn one_key_cuts_every_microphone_and_brings_them_back() {
        let mut s = Settings {
            cable_device: Cable::Device(Device::named("CABLE Input")),
            extra_mics: vec![ExtraMic::new("Scène"), ExtraMic::new("Invité")],
            ..Settings::default()
        };
        assert_eq!(s.toggle_mics(), Ok((true, true)));
        assert!(s.mic_muted && s.extra_mics.iter().all(|m| m.muted));
        assert_eq!(s.toggle_mics(), Ok((false, true)));
        assert!(!s.mic_muted && s.extra_mics.iter().all(|m| !m.muted));
        // One still live: the key cuts it, rather than bringing back the others.
        s.extra_mics[0].muted = true;
        assert_eq!(s.toggle_mics(), Ok((true, true)));
        assert!(s.mic_muted && s.extra_mics.iter().all(|m| m.muted));
        // Your voice is not mixed in (a cable, voice off): only the added ones, and it is told.
        s.mic_enabled = false;
        s.mic_muted = false;
        assert_eq!(s.toggle_mics(), Ok((false, false)));
        assert!(!s.mic_muted, "your voice is not Bruitage's to cut");
        s.extra_mics.clear();
        assert!(s.toggle_mics().unwrap_err().contains("n’est pas mélangée"));
        // With the filter: the added ones only, and it is told, since your voice goes on.
        s.cable_device = Cable::Filter;
        s.extra_mics.push(ExtraMic::new("Scène"));
        assert_eq!(s.toggle_mics(), Ok((true, false)));
        s.extra_mics.clear();
        assert!(s.toggle_mics().unwrap_err().contains("filtre"));
        s.cable_device = Cable::Off;
        assert!(s.toggle_mics().unwrap_err().contains("envoi"));
    }

    /// A library with sounds a, b, c, d and categories one (a, b) and two (b, c); d is in none.
    fn library_with_categories() -> Library {
        normalize_library(&json!({
            "sounds": [
                { "id": "a", "path": "C:\\a.mp3", "hotkey": "F13" },
                { "id": "b", "path": "C:\\b.mp3", "hotkey": "F14" },
                { "id": "c", "path": "C:\\c.mp3", "hotkey": "F15" },
                { "id": "d", "path": "C:\\d.mp3", "hotkey": "F16" },
            ],
            "categories": [
                { "id": "one", "name": "Un", "soundIds": ["a", "b"], "hotkey": "F17" },
                { "id": "two", "name": "Deux", "soundIds": ["b", "c"], "hotkey": "F18" },
            ],
        }))
    }

    #[test]
    fn an_old_file_keeps_the_routing_it_always_had() {
        let lib = normalize_library(&json!({ "settings": {
            "cableDevice": { "id": "CABLE Input", "label": "CABLE Input" },
            "extraMics": [{ "device": { "id": "Scène", "label": "Scène" } }],
        } }));
        let s = &lib.settings;
        // The sounds to both, all the rest to the others only, and nothing added.
        assert_eq!(s.sounds_sends, Sends::BOTH);
        assert_eq!((s.mic_sends, s.app_sends), (Sends::OTHERS, Sends::OTHERS));
        assert_eq!(s.extra_mics[0].sends, Sends::OTHERS);
        assert_eq!(s.routes().voice, Sends::OTHERS);
        assert_eq!(s.bus_volume, [1.0; OUTPUTS]);
        assert_eq!(s.out_volume, [1.0; MAX_OUTPUTS]);
        assert!(s.extra_outputs.iter().all(Option::is_none) && !s.app_muted);
        // Written back, a file without added outputs stays free of them.
        let text = serde_json::to_value(&lib).unwrap();
        assert!(text["settings"].get("extraOutputs").is_none());
    }

    #[test]
    fn routes_and_added_outputs_are_cleaned_when_read_and_read_back_as_they_were() {
        let read = |settings: Value| normalize_library(&json!({ "settings": settings })).settings;
        let s = read(json!({
            "soundsSends": "junk",             // not a number: what it always was
            "micSends": 300,                   // not a set of outputs
            "appSends": 255,                   // bits that name no output are dropped
            "busVolume": [9, "x", 0.5],        // clamped, junk, kept; the missing one is 1
            "outVolume": "junk",
            "appMuted": true,
            "extraOutputs": [
                { "id": "Enceintes", "label": "Enceintes" },
                { "id": "Enceintes", "label": "Enceintes" }, // each device once
            ],
        }));
        assert_eq!(s.sounds_sends, Sends::BOTH);
        assert_eq!(s.mic_sends, Sends::OTHERS);
        assert_eq!(s.app_sends, Sends::from_bits(0b1111));
        assert_eq!(s.bus_volume, [2.0, 1.0, 0.5, 1.0]);
        assert_eq!(s.out_volume, [1.0; MAX_OUTPUTS]);
        assert!(s.app_muted);
        assert_eq!(s.extra_outputs[0], Some(Device::named("Enceintes")));
        assert_eq!(s.extra_outputs[1], None);
        // A slot keeps its place: the first empty, the second a device.
        let s = read(
            json!({ "extraOutputs": [null, { "id": "Stream", "label": "Stream" }, { "id": "x" }] }),
        );
        assert_eq!(s.extra_outputs, [None, Some(Device::named("Stream"))]);
        // Written and read again, it is the same library.
        let mut lib = normalize_library(&json!({}));
        lib.settings.sounds_sends = Sends::from_bits(0b0101);
        lib.settings.mic_sends = Sends::from_bits(0b0011);
        lib.settings.app_muted = true;
        lib.settings.bus_volume = [1.0, 0.5, 1.5, 0.0];
        lib.settings.out_volume = [0.25, 2.0];
        lib.settings.extra_outputs = [None, Some(Device::named("Stream"))];
        lib.settings.extra_mics = vec![ExtraMic {
            sends: Sends::from_bits(0b1010),
            ..ExtraMic::new("Scène")
        }];
        let text = serde_json::to_string(&lib).unwrap();
        assert_eq!(
            normalize_library(&serde_json::from_str(&text).unwrap()),
            lib
        );
    }

    #[test]
    fn a_profile_keeps_where_things_go_but_not_the_devices() {
        let mut lib = library_with_categories();
        lib.settings.cable_device = Cable::Device(Device::named("CABLE Input"));
        lib.settings.extra_outputs[0] = Some(Device::named("Stream"));
        let game = lib.add_profile("Jeu", vec![]).unwrap();
        // In the game: the sounds and your voice to the stream too, the application nowhere.
        lib.settings.sounds_sends = Sends::from_bits(0b0111);
        lib.settings.mic_sends = Sends::from_bits(0b0110);
        lib.settings.app_sends = Sends::NONE;
        lib.settings.bus_volume[OTHERS] = 0.6;
        lib.switch_profile(DEFAULT_PROFILE);
        assert_eq!(lib.settings.sounds_sends, Sends::BOTH);
        assert_eq!(lib.settings.mic_sends, Sends::OTHERS);
        assert_eq!(lib.settings.app_sends, Sends::OTHERS);
        assert_eq!(lib.settings.bus_volume[OTHERS], 1.0);
        lib.switch_profile(&game);
        assert_eq!(lib.settings.sounds_sends, Sends::from_bits(0b0111));
        assert_eq!(lib.settings.app_sends, Sends::NONE);
        assert_eq!(lib.settings.bus_volume[OTHERS], 0.6);
        // The machine's own: the outputs' devices, and a muted application.
        assert_eq!(lib.settings.extra_outputs[0], Some(Device::named("Stream")));
    }

    #[test]
    fn an_emptied_output_is_forgotten_by_everything_sent_to_it() {
        let mut s = Settings {
            extra_mics: vec![ExtraMic::new("Scène")],
            ..Settings::default()
        };
        s.set_output(1, Some(Device::named("Stream")));
        let everywhere = Sends::from_bits(0b1111);
        (s.sounds_sends, s.mic_sends, s.app_sends) = (everywhere, everywhere, everywhere);
        s.extra_mics[0].sends = everywhere;
        s.set_output(1, None);
        let without = Sends::from_bits(0b0111);
        assert_eq!(
            (
                s.sounds_sends,
                s.mic_sends,
                s.app_sends,
                s.extra_mics[0].sends
            ),
            (without, without, without, without)
        );
        assert_eq!(s.extra_outputs, [None, None]);
        s.set_output(9, Some(Device::named("x"))); // no such slot: nothing happens
        assert_eq!(s.extra_outputs, [None, None]);
    }

    #[test]
    fn a_removed_output_is_forgotten_by_the_profiles_too() {
        let mut lib = library_with_categories();
        lib.settings.cable_device = Cable::Device(Device::named("CABLE Input"));
        lib.set_output(0, Some(Device::named("Stream")));
        let game = lib.add_profile("Jeu", vec![]).unwrap();
        // In the game, the sounds and the voice go to the stream.
        lib.settings.sounds_sends = Sends::from_bits(0b0111);
        lib.settings.mic_sends = Sends::from_bits(0b0110);
        lib.switch_profile(DEFAULT_PROFILE);
        // The stream is removed while another profile is in use, then another device takes its slot.
        lib.set_output(0, None);
        lib.set_output(0, Some(Device::named("Enceintes")));
        lib.switch_profile(&game);
        assert_eq!(lib.settings.sounds_sends, Sends::BOTH);
        assert_eq!(lib.settings.mic_sends, Sends::OTHERS);
        assert_eq!(
            lib.settings.extra_outputs[0],
            Some(Device::named("Enceintes"))
        );
    }

    #[test]
    fn your_voice_goes_only_where_bruitage_mixes_it() {
        let mut s = Settings {
            mic_sends: Sends::from_bits(0b0111),
            ..Settings::default()
        };
        // No cable, no added output: only your headphones exist.
        assert_eq!(s.voice_sends(), Sends::from_bits(0b0001));
        s.cable_device = Cable::Device(Device::named("CABLE Input"));
        assert_eq!(s.voice_sends(), Sends::from_bits(0b0011));
        s.extra_outputs[0] = Some(Device::named("Stream"));
        assert_eq!(s.voice_sends(), Sends::from_bits(0b0111));
        // With the filter it is Windows' own microphone: never captured, so never routed.
        s.cable_device = Cable::Filter;
        assert!(s.voice_sends().is_empty());
        s.cable_device = Cable::Device(Device::named("CABLE Input"));
        s.mic_enabled = false;
        assert!(s.voice_sends().is_empty());
        // Added microphones that go nowhere that exists are not mixed in, so not cut either.
        let mut s = Settings {
            extra_mics: vec![ExtraMic::new("Scène")],
            ..Settings::default()
        };
        assert!(!s.mics_cut());
        assert!(s.toggle_mics().is_err(), "no cable: nothing to cut");
        s.cable_device = Cable::Device(Device::named("CABLE Input"));
        s.mic_enabled = false;
        assert_eq!(s.toggle_mics(), Ok((true, false)));
    }

    #[test]
    fn no_profile_can_take_the_name_of_the_default_one() {
        let mut lib = library_with_categories();
        // The first profile brings "Par défaut" with it: the same name twice would be read back
        // as one, and the profile made by the user would be lost at the next start.
        assert!(lib.add_profile("par défaut", vec![]).is_err());
        assert!(lib.profiles.is_empty() && lib.settings.profile.is_none());
        lib.add_profile("Jeu", vec![]).unwrap();
        assert!(lib.add_profile("PAR DÉFAUT", vec![]).is_err());
        let json = serde_json::to_value(&lib).unwrap();
        let back = normalize_library(&json);
        assert_eq!(back.profiles.len(), 2);
    }

    #[test]
    fn each_profile_keeps_the_mix_it_was_left_with() {
        let mut lib = library_with_categories();
        lib.settings.monitor_volume = 0.5;
        lib.settings.extra_mics = vec![ExtraMic::new("Micro invité")];
        assert!(lib.profiles.is_empty() && lib.active_profile().is_none());
        let game = lib.add_profile("  Jeu  ", vec![]).unwrap();
        // The first profile keeps what there was, as "Par défaut", and the new one starts from it.
        assert_eq!(
            lib.profiles
                .iter()
                .map(|p| p.name.as_str())
                .collect::<Vec<_>>(),
            ["Par défaut", "Jeu"]
        );
        assert_eq!(lib.active_profile().unwrap().id, game);
        assert_eq!(lib.profiles[1].mix, Mix::of(&lib.settings));
        // The mix is changed in the game, then the default is picked: its own mix is back.
        lib.settings.monitor_volume = 0.2;
        lib.settings.extra_mics.clear();
        lib.settings.ducking = true;
        assert_eq!(
            lib.switch_profile(DEFAULT_PROFILE).as_deref(),
            Some("Par défaut")
        );
        assert_eq!(lib.settings.monitor_volume, 0.5);
        assert_eq!(lib.settings.extra_mics.len(), 1);
        assert!(!lib.settings.ducking);
        // And the game's, left as it was.
        assert_eq!(lib.switch_profile(&game).as_deref(), Some("Jeu"));
        assert_eq!(lib.settings.monitor_volume, 0.2);
        assert!(lib.settings.extra_mics.is_empty() && lib.settings.ducking);
        assert_eq!(lib.switch_profile("ghost"), None);
        assert_eq!(lib.settings.profile.as_deref(), Some(game.as_str()));
        // Devices and the muting of your voice are the machine's, not a profile's.
        let before = (lib.settings.monitor_device.clone(), lib.settings.mic_muted);
        lib.switch_profile(DEFAULT_PROFILE);
        assert_eq!(
            (lib.settings.monitor_device.clone(), lib.settings.mic_muted),
            before
        );
    }

    #[test]
    fn profiles_have_names_and_the_default_stays() {
        let mut lib = library_with_categories();
        assert!(lib.add_profile("   ", vec![]).is_err());
        let id = lib.add_profile("Soirée", vec![]).unwrap();
        assert!(lib.add_profile("soirée", vec![]).is_err(), "no two alike");
        assert!(lib.add_profile("par défaut", vec![]).is_err());
        assert!(lib.edit_profile(&id, "Jeu", vec!["one".into()]).is_ok());
        assert!(lib.edit_profile(&id, "", vec![]).is_err());
        assert!(lib.edit_profile(DEFAULT_PROFILE, "x", vec![]).is_err());
        assert!(lib.edit_profile("ghost", "x", vec![]).is_err());
        assert!(!lib.remove_profile(DEFAULT_PROFILE) && !lib.remove_profile("ghost"));
        let long: String = "é".repeat(80);
        let second = lib.add_profile(&long, vec![]).unwrap();
        assert_eq!(
            lib.profiles
                .iter()
                .find(|p| p.id == second)
                .unwrap()
                .name
                .chars()
                .count(),
            40
        );
        for n in 0..MAX_PROFILES {
            let _ = lib.add_profile(&format!("p{n}"), vec![]);
        }
        assert_eq!(lib.profiles.len(), MAX_PROFILES);
        assert!(lib.add_profile("one too many", vec![]).is_err());
    }

    #[test]
    fn removing_the_profile_in_use_brings_the_default_back_and_the_last_one_ends_profiles() {
        let mut lib = library_with_categories();
        lib.settings.cable_volume = 0.7;
        let game = lib.add_profile("Jeu", vec![]).unwrap();
        lib.settings.cable_volume = 0.3;
        assert!(lib.remove_profile(&game));
        // Only "Par défaut" was left: no profiles at all, and the mix is its mix.
        assert!(lib.profiles.is_empty() && lib.settings.profile.is_none());
        assert_eq!(lib.settings.cable_volume, 0.7);
        // With three, removing the one in use leaves two, the default in use.
        let (a, b) = (
            lib.add_profile("A", vec![]).unwrap(),
            lib.add_profile("B", vec![]).unwrap(),
        );
        assert!(lib.remove_profile(&b));
        assert_eq!(lib.profiles.len(), 2);
        assert_eq!(lib.settings.profile.as_deref(), Some(DEFAULT_PROFILE));
        // Removing another one than the one in use leaves the one in use.
        lib.switch_profile(&a);
        let c = lib.add_profile("C", vec![]).unwrap();
        lib.switch_profile(&a);
        assert!(lib.remove_profile(&c));
        assert_eq!(lib.settings.profile.as_deref(), Some(a.as_str()));
    }

    #[test]
    fn a_profile_puts_categories_aside_with_their_sounds_and_their_keys() {
        let mut lib = library_with_categories();
        let keys = |lib: &Library| -> Vec<String> {
            let mut k: Vec<String> = lib.hotkeys().into_iter().map(|h| h.accel).collect();
            k.sort();
            k
        };
        assert_eq!(keys(&lib).len(), 6, "no profile: every key");
        lib.add_profile("Jeu", vec!["one".into()]).unwrap();
        // "a" is only in "one"; "b" is also in "two", which is shown; "d" is in none.
        assert_eq!(lib.hidden_sounds().into_iter().collect::<Vec<_>>(), ["a"]);
        assert!(!lib.category_shown("one") && lib.category_shown("two"));
        assert_eq!(keys(&lib), ["F14", "F15", "F16", "F18"]);
        // Back to "Par défaut": everything again.
        lib.switch_profile(DEFAULT_PROFILE);
        assert!(lib.hidden_sounds().is_empty() && lib.category_shown("one"));
        assert_eq!(keys(&lib).len(), 6);
        // A category made afterwards is shown by every profile.
        let game = lib.profiles[1].id.clone();
        lib.switch_profile(&game);
        lib.categories.push(Category {
            id: "three".into(),
            name: "Trois".into(),
            sound_ids: vec!["a".into()],
            hotkey: None,
        });
        assert!(lib.category_shown("three"));
        assert!(
            lib.hidden_sounds().is_empty(),
            "a is now in a shown category"
        );
    }

    #[test]
    fn the_next_profile_goes_round() {
        let mut lib = library_with_categories();
        assert!(lib.next_profile().is_none());
        let a = lib.add_profile("A", vec![]).unwrap();
        let b = lib.add_profile("B", vec![]).unwrap();
        let order = |lib: &mut Library| {
            let mut seen = Vec::new();
            for _ in 0..4 {
                let id = lib.next_profile().unwrap().id.clone();
                lib.switch_profile(&id);
                seen.push(id);
            }
            seen
        };
        assert_eq!(order(&mut lib), [DEFAULT_PROFILE, &a, &b, DEFAULT_PROFILE]);
    }

    #[test]
    fn profiles_are_read_back_and_a_damaged_file_is_repaired() {
        let mut lib = library_with_categories();
        lib.settings.monitor_volume = 0.6;
        lib.add_profile("Jeu", vec!["two".into()]).unwrap();
        let written = serde_json::to_value(&lib).unwrap();
        assert_eq!(
            normalize_library(&written),
            lib,
            "what is written is what is read"
        );

        let lib = normalize_library(&json!({
            "sounds": [], "categories": [{ "id": "k", "name": "K", "soundIds": [] }],
            "settings": { "monitorVolume": 0.4, "profile": "ghost" },
            "profiles": [
                { "id": "x", "name": " Jeu ", "mix": { "monitorVolume": 3, "extraMics": "junk" },
                  "hiddenCategories": ["k", "gone"] },
                { "id": "x", "name": "Same id" },
                { "id": "y", "name": "JEU" },
                { "id": "z", "name": "" },
                { "name": "no id" },
                "junk",
            ],
        }));
        // One profile survives, "Par défaut" was made first, and the one in use is a real one.
        let names: Vec<&str> = lib.profiles.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Par défaut", "Jeu"]);
        assert_eq!(lib.settings.profile.as_deref(), Some(DEFAULT_PROFILE));
        let game = &lib.profiles[1];
        assert_eq!(game.hidden_categories, ["k"]);
        assert_eq!(game.mix.monitor_volume, 2.0, "bounded");
        assert!(game.mix.extra_mics.is_empty());
        assert_eq!(
            lib.profiles[0].mix.monitor_volume, 0.4,
            "the default is what was there"
        );
        // A profile named in the settings without any profile: none in use.
        let lib = normalize_library(&json!({ "settings": { "profile": "default" } }));
        assert!(lib.profiles.is_empty() && lib.settings.profile.is_none());
        // The default never puts anything aside, whatever the file says.
        let lib = normalize_library(&json!({
            "categories": [{ "id": "k", "name": "K", "soundIds": [] }],
            "profiles": [{ "id": "default", "name": "Défaut", "hiddenCategories": ["k"] }],
        }));
        assert!(lib.profiles[0].hidden_categories.is_empty());
    }

    #[test]
    fn cutting_the_microphones_holds_across_a_change_of_profile() {
        let mut lib = library_with_categories();
        lib.settings.cable_device = Cable::Filter;
        lib.settings.extra_mics = vec![ExtraMic::new("Micro A")];
        let game = lib.add_profile("Jeu", vec![]).unwrap();
        // The game has another guest, live.
        lib.settings.extra_mics = vec![ExtraMic::new("Micro B")];
        lib.switch_profile(DEFAULT_PROFILE);
        assert!(!lib.settings.mics_cut());
        // Not cut: a switch brings the other profile's microphones as they were left.
        lib.switch_profile(&game);
        assert!(!lib.settings.extra_mics[0].muted);
        lib.switch_profile(DEFAULT_PROFILE);
        // Cut with the key, then on to the game: its guest does not come back on its own.
        assert_eq!(lib.settings.toggle_mics(), Ok((true, false)));
        assert!(lib.settings.mics_cut());
        lib.switch_profile(&game);
        assert_eq!(lib.settings.extra_mics[0].device.id, "Micro B");
        assert!(lib.settings.extra_mics[0].muted && lib.settings.mics_cut());
        // The key brings them back, in this profile as in the other.
        assert_eq!(lib.settings.toggle_mics(), Ok((false, false)));
        assert!(!lib.settings.extra_mics[0].muted);
        // A voice cut with a virtual cable, and no added microphone, is cut too.
        lib.settings.cable_device = Cable::Device(Device::named("CABLE Input"));
        lib.settings.extra_mics.clear();
        lib.settings.mic_muted = true;
        assert!(lib.settings.mics_cut());
        lib.settings.mic_muted = false;
        assert!(!lib.settings.mics_cut());
        // Nothing to cut is not "cut".
        lib.settings.mic_enabled = false;
        assert!(!lib.settings.mics_cut());
    }
}
