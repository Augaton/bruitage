// The library file, read back: untrusted JSON, of which only what is well formed is kept.

use std::collections::HashSet;
use std::sync::Arc;

use serde::Serialize;
use serde_json::Value;

use super::*;
use crate::keys;

/// A library file as it is written: the library, and the version of Bruitage that wrote it
/// (`savedBy`; none from a build made from the sources).
#[derive(Serialize)]
pub struct Saved<'a> {
    #[serde(flatten)]
    pub library: &'a Library,
    #[serde(rename = "savedBy", skip_serializing_if = "Option::is_none")]
    pub saved_by: Option<&'a str>,
}

/// The version that wrote the library file `src`, when it is a later feature release than
/// `current`: this one does not know all that the file holds, and saving would erase it. The
/// patch number is left out, being a build number: going back by a build loses nothing. None for
/// a file with no stamp (written before this check existed) and for a build made from the
/// sources (`current` is None).
pub fn newer_writer(src: &Value, current: Option<&str>) -> Option<String> {
    let saved = src.get("savedBy")?.as_str()?;
    is_newer_minor(saved, current?).then(|| saved.to_string())
}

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

/// The window's size, within what a window can be: what is missing or wrong is `d`'s.
fn window(v: Option<&Value>, d: WindowSize) -> WindowSize {
    let get = |key: &str| v.and_then(|w| w.get(key));
    WindowSize {
        width: num(get("width"), WindowSize::MIN.0, WindowSize::MAX).unwrap_or(d.width),
        height: num(get("height"), WindowSize::MIN.1, WindowSize::MAX).unwrap_or(d.height),
        maximized: boolean(get("maximized")) == Some(true),
    }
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
        voice_changer: boolean(m.get("voiceChanger")) == Some(true),
        voice_effect: m
            .get("voiceEffect")
            .and_then(VoiceEffect::parse)
            .unwrap_or(d.voice_effect),
        voice_amount: num(m.get("voiceAmount"), 0.0, 100.0)
            .map_or(d.voice_amount, |n| n.round() as u8),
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
    let known: HashSet<&str> = sounds.iter().map(|s| s.id.as_str()).collect();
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
                .filter(|id| known.contains(id))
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
    let mut settings = Settings {
        monitor_device: device(s.get("monitorDevice")).unwrap_or(d.monitor_device),
        cable_device,
        mic_device: device(s.get("micDevice")).unwrap_or(d.mic_device),
        mic_enabled: boolean(s.get("micEnabled")).unwrap_or(d.mic_enabled),
        mic_muted: boolean(s.get("micMuted")) == Some(true),
        mix: mix(s, &d.mix),
        extra_outputs: extra_outputs(s.get("extraOutputs")),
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
            toggle_voice: string(hk.get("toggleVoice")),
            next_profile: string(hk.get("nextProfile")),
            toggle_hotkeys: string(hk.get("toggleHotkeys")),
        },
        talk_key: string(s.get("talkKey"))
            .filter(|k| keys::parse_accelerator(k).is_some_and(|(_, mods)| mods == 0)),
        close_to_tray: boolean(s.get("closeToTray")).unwrap_or(d.close_to_tray),
        sort: s.get("sort").and_then(Sort::parse).unwrap_or(d.sort),
        window: window(s.get("window"), d.window),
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
        sounds: sounds.into_iter().map(Arc::new).collect(),
        categories: categories.into_iter().map(Arc::new).collect(),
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
                &settings.mix,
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
                mix: settings.mix.clone(),
                hidden_categories: Vec::new(),
            },
        ),
    }
    list
}
