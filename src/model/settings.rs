// The settings, the mix that a profile keeps, and the hotkeys that act on the whole app.

use serde::Serialize;
use serde_json::Value;

use super::*;
use crate::keys;

#[derive(Clone, Debug, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GlobalHotkeys {
    pub stop_all: Option<String>,
    pub pause_all: Option<String>,
    pub vol_up: Option<String>,
    pub vol_down: Option<String>,
    pub toggle_app: Option<String>,
    pub toggle_mic: Option<String>,
    pub toggle_voice: Option<String>,
    pub next_profile: Option<String>,
    pub toggle_hotkeys: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum GlobalAction {
    StopAll,
    PauseAll,
    VolUp,
    VolDown,
    ToggleApp,
    ToggleMic,
    ToggleVoice,
    NextProfile,
    ToggleHotkeys,
}

impl GlobalAction {
    pub const ALL: [GlobalAction; 9] = [
        GlobalAction::StopAll,
        GlobalAction::PauseAll,
        GlobalAction::VolUp,
        GlobalAction::VolDown,
        GlobalAction::ToggleApp,
        GlobalAction::ToggleMic,
        GlobalAction::ToggleVoice,
        GlobalAction::NextProfile,
        GlobalAction::ToggleHotkeys,
    ];

    pub fn label(self) -> &'static str {
        match self {
            GlobalAction::StopAll => "Tout arrêter",
            GlobalAction::PauseAll => "Pause / reprise de tout",
            GlobalAction::VolUp => "Monter le volume des sons en cours",
            GlobalAction::VolDown => "Baisser le volume des sons en cours",
            GlobalAction::ToggleApp => "Couper / reprendre l’appli rejouée",
            GlobalAction::ToggleMic => "Couper / reprendre mes micros",
            GlobalAction::ToggleVoice => "Activer / couper le modificateur de voix",
            GlobalAction::NextProfile => "Passer au profil suivant",
            GlobalAction::ToggleHotkeys => "Suspendre / reprendre les raccourcis",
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
            GlobalAction::ToggleVoice => &self.toggle_voice,
            GlobalAction::NextProfile => &self.next_profile,
            GlobalAction::ToggleHotkeys => &self.toggle_hotkeys,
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
            GlobalAction::ToggleVoice => &mut self.toggle_voice,
            GlobalAction::NextProfile => &mut self.next_profile,
            GlobalAction::ToggleHotkeys => &mut self.toggle_hotkeys,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum VoiceEffect {
    Deep,
    High,
    Robot,
    Radio,
    Echo,
    Monster,
}

impl VoiceEffect {
    pub const ALL: [VoiceEffect; 6] = [
        VoiceEffect::Deep,
        VoiceEffect::High,
        VoiceEffect::Robot,
        VoiceEffect::Radio,
        VoiceEffect::Echo,
        VoiceEffect::Monster,
    ];

    pub(super) fn parse(v: &Value) -> Option<VoiceEffect> {
        Some(match v.as_str()? {
            "deep" => VoiceEffect::Deep,
            "high" => VoiceEffect::High,
            "robot" => VoiceEffect::Robot,
            "radio" => VoiceEffect::Radio,
            "echo" => VoiceEffect::Echo,
            "monster" => VoiceEffect::Monster,
            _ => return None,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            VoiceEffect::Deep => "Grave",
            VoiceEffect::High => "Aiguë",
            VoiceEffect::Robot => "Robot",
            VoiceEffect::Radio => "Radio",
            VoiceEffect::Echo => "Écho",
            VoiceEffect::Monster => "Monstre",
        }
    }

    pub fn code(self) -> u32 {
        self as u32 + 1
    }

    pub fn shifts_pitch(self) -> bool {
        matches!(
            self,
            VoiceEffect::Deep | VoiceEffect::High | VoiceEffect::Monster
        )
    }
}

/// How the grid sorts the sounds.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Sort {
    Manual, // the order of the library, or of the category; sounds are dragged to change it
    Title,
    Plays,
}

impl Sort {
    pub const ALL: [Sort; 3] = [Sort::Manual, Sort::Title, Sort::Plays];

    pub(super) fn parse(v: &Value) -> Option<Sort> {
        Some(match v.as_str()? {
            "manual" => Sort::Manual,
            "title" => Sort::Title,
            "plays" => Sort::Plays,
            _ => return None,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Sort::Manual => "Mon ordre",
            Sort::Title => "Titre",
            Sort::Plays => "Les plus joués",
        }
    }
}

/// The window as it was left, in points: the size it has when it does not fill the screen, and
/// whether it does.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct WindowSize {
    pub width: f64,
    pub height: f64,
    pub maximized: bool,
}

impl WindowSize {
    pub const MIN: (f64, f64) = (960.0, 600.0);
    pub const MAX: f64 = 16384.0;

    /// What to keep of a window seen with this inner size, `self` being what was kept: one that
    /// fills the screen keeps the size it goes back to.
    pub fn seen(self, width: f64, height: f64, maximized: bool) -> WindowSize {
        if maximized {
            return WindowSize { maximized, ..self };
        }
        WindowSize {
            width: width.round().clamp(Self::MIN.0, Self::MAX),
            height: height.round().clamp(Self::MIN.1, Self::MAX),
            maximized,
        }
    }
}

impl Default for WindowSize {
    fn default() -> WindowSize {
        WindowSize {
            width: 1320.0,
            height: 840.0,
            maximized: false,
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
    /// The mix: written among the settings, not under a key of its own.
    #[serde(flatten)]
    pub mix: Mix,
    /// The outputs added beside the headphones and the others, as devices: a slot stays where it
    /// is when the other one is removed, so what is sent to it keeps its meaning.
    #[serde(skip_serializing_if = "no_outputs")]
    pub extra_outputs: [Option<Device>; MAX_OUTPUTS],
    pub app_muted: bool,
    pub normalize: bool,
    pub default_mode: Mode,
    pub exclusive: bool,
    pub max_voices: u32,
    pub hotkeys: GlobalHotkeys,
    /// The "push to talk" key of the other applications, held while they are sent a sound: one
    /// key, without modifiers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub talk_key: Option<String>,
    pub close_to_tray: bool,
    pub sort: Sort,
    pub window: WindowSize,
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
            self.mix.forget_output(FIRST_ADDED + slot);
        }
        self.extra_outputs[slot] = device;
    }

    /// Where your voice goes, when Bruitage mixes it in. Never with the filter: it is Windows' own
    /// microphone then, and capturing it would loop the sounds.
    pub fn voice_sends(&self) -> Sends {
        if !self.mic_enabled || self.cable_device == Cable::Filter {
            return Sends::NONE;
        }
        self.mix.mic_sends.and(self.outputs())
    }

    /// The key to hold while a sound plays, by its virtual-key code: None when there is none, or
    /// when the sounds do not go to the others.
    pub fn key_to_hold(&self) -> Option<u32> {
        let sent = self.mix.sounds_sends.and(self.outputs()).has(OTHERS);
        let key = self.talk_key.as_deref().filter(|_| sent)?;
        keys::parse_accelerator(key).map(|(vk, _)| vk)
    }

    /// Where each source goes, for the audio side.
    pub fn routes(&self) -> Routes {
        let mut extras = [Sends::NONE; MAX_EXTRA_MICS];
        for (slot, m) in extras.iter_mut().zip(&self.mix.extra_mics) {
            *slot = m.sends;
        }
        Routes {
            sounds: self.mix.sounds_sends,
            voice: self.voice_sends(),
            extras,
            app: self.mix.app_sends,
        }
    }

    /// The added microphones that go somewhere: the others are not even opened.
    fn mixed_mics(&self) -> impl Iterator<Item = &ExtraMic> {
        let outputs = self.outputs();
        self.mix
            .extra_mics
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
        for m in &mut self.mix.extra_mics {
            m.muted = live;
        }
        Ok((live, voice))
    }

    pub fn voice_effect(&self) -> Option<(VoiceEffect, u8)> {
        (self.cable_device == Cable::Filter && self.mix.voice_changer)
            .then_some((self.mix.voice_effect, self.mix.voice_amount))
    }

    pub fn toggle_voice(&mut self) -> Result<bool, &'static str> {
        if self.cable_device != Cable::Filter {
            return Err("Le modificateur de voix ne marche qu’avec le filtre micro");
        }
        self.mix.voice_changer = !self.mix.voice_changer;
        Ok(self.mix.voice_changer)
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
            mix: Mix::default(),
            extra_outputs: Default::default(),
            app_muted: false,
            normalize: true,
            default_mode: Mode::Overlap,
            exclusive: false,
            max_voices: 16,
            hotkeys: GlobalHotkeys::default(),
            talk_key: None,
            close_to_tray: true,
            sort: Sort::Manual,
            window: WindowSize::default(),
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
    pub monitor_volume: f64, // the sounds, in your headphones
    pub cable_volume: f64,   // the sounds, in what the others hear
    /// The sounds, in each added output.
    pub out_volume: [f64; MAX_OUTPUTS],
    /// Each output as a whole, whatever goes to it. 1 is untouched.
    pub bus_volume: [f64; OUTPUTS],
    pub sounds_sends: Sends,
    pub mic_sends: Sends,
    pub app_sends: Sends,
    pub mic_volume: f64,
    pub app_volume: f64, // the captured application, for the others
    pub mic_noise_suppression: bool,
    pub noise_strength: u8, // of that reduction: 0 soft, 1 medium, 2 strong
    pub voice_changer: bool,
    pub voice_effect: VoiceEffect,
    pub voice_amount: u8,
    pub ducking: bool, // lower what the others hear while you speak
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub extra_mics: Vec<ExtraMic>, // at most MAX_EXTRA_MICS, each device once
}

impl Default for Mix {
    fn default() -> Mix {
        Mix {
            monitor_volume: 0.8,
            cable_volume: 1.0,
            out_volume: [1.0; MAX_OUTPUTS],
            bus_volume: [1.0; OUTPUTS],
            sounds_sends: Sends::BOTH,
            mic_sends: Sends::OTHERS,
            app_sends: Sends::OTHERS,
            mic_volume: 1.0,
            app_volume: 1.0,
            mic_noise_suppression: false,
            noise_strength: 2,
            voice_changer: false,
            voice_effect: VoiceEffect::Deep,
            voice_amount: 50,
            ducking: false,
            extra_mics: Vec::new(),
        }
    }
}

impl Mix {
    /// How loud the sounds are in output `bus`: the headphones, the others, then each added one.
    pub fn sound_volume(&self, bus: usize) -> f64 {
        match bus {
            HEADPHONES => self.monitor_volume,
            OTHERS => self.cable_volume,
            _ => self.out_volume[bus - FIRST_ADDED],
        }
    }

    pub fn sound_volume_mut(&mut self, bus: usize) -> &mut f64 {
        match bus {
            HEADPHONES => &mut self.monitor_volume,
            OTHERS => &mut self.cable_volume,
            _ => &mut self.out_volume[bus - FIRST_ADDED],
        }
    }

    /// Stops sending anything to output `bus`.
    pub(super) fn forget_output(&mut self, bus: usize) {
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
}
