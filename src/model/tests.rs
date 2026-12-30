use std::sync::Arc;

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
fn every_global_action_keeps_its_own_key_in_the_file() {
    let mut lib = Library::default();
    for (i, a) in GlobalAction::ALL.into_iter().enumerate() {
        *lib.settings.hotkeys.get_mut(a) = Some(format!("F{}", i + 1));
    }
    let read = normalize_library(&serde_json::to_value(&lib).unwrap());
    assert_eq!(read.settings.hotkeys, lib.settings.hotkeys);
    for (i, a) in GlobalAction::ALL.into_iter().enumerate() {
        let key = format!("F{}", i + 1);
        assert_eq!(read.settings.hotkeys.get(a).as_ref(), Some(&key), "{a:?}");
    }
}

#[test]
fn a_hotkey_taken_is_told_with_the_key_as_it_is_shown_and_its_owner() {
    let lib = normalize_library(&json!({
        "sounds": [{ "id": "a", "path": "C:\\a.mp3", "title": "a", "hotkey": "Ctrl+num1" }],
        "categories": [{ "id": "c", "name": "Memes", "soundIds": ["a"], "hotkey": "F13" }],
    }));
    assert_eq!(
        lib.hotkey_conflict("Ctrl+num1", &Action::Random("c".into()))
            .as_deref(),
        Some("Ctrl + Num 1 est déjà utilisé par « a ».")
    );
    assert_eq!(
        lib.hotkey_conflict("F13", &Action::Play("a".into()))
            .as_deref(),
        Some("F13 est déjà utilisé par la catégorie « Memes ».")
    );
    // Its own key is free to its owner, and so is one nobody has.
    assert_eq!(
        lib.hotkey_conflict("F13", &Action::Random("c".into())),
        None
    );
    assert_eq!(lib.hotkey_conflict("F14", &Action::Play("a".into())), None);
}

#[test]
fn the_push_to_talk_key_is_one_key_that_no_hotkey_uses() {
    let mut lib = normalize_library(&json!({
        "sounds": [{ "id": "a", "path": "C:\\a.mp3", "title": "A", "hotkey": "Ctrl+V" }],
        "categories": [{ "id": "c", "name": "Jeux" }],
        "settings": { "talkKey": "Ctrl+B" }, // not one key alone: not read
    }));
    assert_eq!(lib.settings.talk_key, None);
    assert!(lib.set_talk_key("Alt+B").is_err());
    // Held by Bruitage while a finger is on Ctrl, V would play the sound.
    let refused = lib.set_talk_key("V").unwrap_err();
    assert!(refused.contains("« A »"), "{refused}");
    assert_eq!(lib.settings.talk_key, None);
    lib.set_talk_key("B").unwrap();
    lib.set_talk_key("B").unwrap(); // the same again
    // The other way round: no hotkey takes it, with modifiers or without.
    let owner = |accel: &str| lib.hotkey_owner(accel, &Action::Random("c".into()));
    assert!(owner("B").is_some() && owner("Ctrl+Shift+B").is_some());
    assert_eq!(owner("Ctrl+N"), None);
    let read = normalize_library(&serde_json::to_value(&lib).unwrap());
    assert_eq!(read.settings.talk_key.as_deref(), Some("B"));
}

#[test]
fn the_push_to_talk_key_is_held_only_for_sounds_that_go_to_the_others() {
    let mut s = Settings {
        talk_key: Some("B".into()),
        cable_device: Cable::Filter,
        ..Settings::default()
    };
    assert_eq!(s.key_to_hold(), Some(66));
    s.mix.sounds_sends.set(OTHERS, false);
    assert_eq!(s.key_to_hold(), None, "the sounds stay in your headphones");
    s.mix.sounds_sends.set(OTHERS, true);
    s.cable_device = Cable::Off;
    assert_eq!(s.key_to_hold(), None, "nothing is sent");
    (s.cable_device, s.talk_key) = (Cable::Filter, None);
    assert_eq!(s.key_to_hold(), None);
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

#[test]
fn a_beta_is_followed_by_its_release_and_never_offered() {
    assert!(is_newer("0.15.0", "0.15.0-beta.1"));
    assert!(is_newer("0.15.1", "0.15.0-beta.2"));
    assert!(!is_newer("0.14.9", "0.15.0-beta.1"));
    assert!(!is_newer("0.15.0-beta.2", "0.15.0-beta.1"));
    assert!(!is_newer("0.15.0-beta.1", "0.14.0"));
    assert!(is_newer_minor("0.16.0", "0.15.0-beta.1"));
    assert!(!is_newer_minor("0.15.0", "0.15.0-beta.1"));
    assert!(!is_newer_minor("0.15.0-beta.1", "0.14.0"));
    for odd in ["0.15.0-beta.", "0.15.0-beta.x", "0.15.0-rc.1"] {
        assert_eq!(release_of(odd), odd);
    }
}

#[test]
fn a_later_feature_release_is_told_from_a_later_build() {
    assert!(is_newer_minor("0.12.0", "0.11.9"));
    assert!(is_newer_minor("1.0.0", "0.99.9"));
    assert!(
        !is_newer_minor("0.11.60", "0.11.57"),
        "a build number is not a release"
    );
    assert!(!is_newer_minor("0.12.0", "0.12.5"));
    assert!(!is_newer_minor("0.11.7", "0.12.0"));
    for odd in ["", "12", "0.x.1", "v0.12.0-beta"] {
        assert!(!is_newer_minor(odd, "0.11.0"), "{odd:?}");
    }
    assert!(!is_newer_minor("0.12.0", "0"));
}

#[test]
fn a_library_of_a_later_release_is_left_unwritten() {
    let file = |saved: serde_json::Value| json!({ "sounds": [], "savedBy": saved });
    let later = file(json!("0.12.0"));
    assert_eq!(
        newer_writer(&later, Some("0.11.3")),
        Some("0.12.0".to_string())
    );
    // Writable: the same release, an older one, a build from the sources, no stamp, or a stamp
    // that is not a text.
    assert_eq!(newer_writer(&later, Some("0.12.4")), None);
    assert_eq!(newer_writer(&later, Some("0.13.0")), None);
    assert_eq!(newer_writer(&later, None), None);
    assert_eq!(newer_writer(&json!({ "sounds": [] }), Some("0.11.3")), None);
    assert_eq!(newer_writer(&file(json!(12)), Some("0.11.3")), None);
    assert_eq!(newer_writer(&file(json!("beta")), Some("0.11.3")), None);
}

#[test]
fn the_stamp_is_the_only_thing_the_saved_file_adds() {
    let mut library = Library::default();
    library.sounds.push(Sound::new("C:\\sons\\a.wav").into());
    let text = |saved_by| {
        serde_json::to_string_pretty(&Saved {
            library: &library,
            saved_by,
        })
        .unwrap()
    };
    // A build from the sources writes the file as it always did.
    assert_eq!(text(None), serde_json::to_string_pretty(&library).unwrap());
    let mut stamped: serde_json::Value = serde_json::from_str(&text(Some("0.12.0"))).unwrap();
    assert_eq!(
        newer_writer(&stamped, Some("0.11.0")),
        Some("0.12.0".to_string())
    );
    stamped.as_object_mut().unwrap().remove("savedBy");
    assert_eq!(stamped, serde_json::to_value(&library).unwrap());
}

fn sine(amp: f32, seconds: usize) -> Vec<f32> {
    (0..seconds * 48000)
        .map(|i| amp * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 48000.0).sin())
        .collect()
}

fn analyse(samples: &[f32], channels: usize, rate: u32) -> (f32, f32) {
    let mut loudness = Loudness::new(channels, rate);
    samples.iter().for_each(|&v| loudness.push(v));
    loudness.finish()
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
        fresh.contains("non installé") && fresh.contains("TONOR") && !fresh.contains("Soundpad")
    );
    let sp = FilterStatus {
        soundpad: vec![mic.clone()],
        ..base.clone()
    };
    assert!(filter_message(Some(&sp), FilterLive::NoMap).contains("remplace celui de Soundpad"));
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
        [Arc::new(Category {
            id: "c".into(),
            name: "Mes sons".into(),
            sound_ids: vec!["a".into()],
            hotkey: None,
        })]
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
fn a_copy_shares_what_is_not_changed_and_keeps_what_was() {
    let mut lib = Library::default();
    lib.sounds.push(Sound::new("C:\\a.wav").into());
    lib.sounds.push(Sound::new("C:\\b.wav").into());
    let copy = lib.clone();
    let id = lib.sounds[0].id.clone();
    lib.sound_mut(&id).unwrap().volume = 0.5;
    assert_eq!((copy.sounds[0].volume, lib.sounds[0].volume), (1.0, 0.5));
    assert!(Arc::ptr_eq(&copy.sounds[1], &lib.sounds[1]));
}

#[test]
fn the_library_round_trips_through_json() {
    let mut lib = Library::default();
    lib.sounds.push(Sound::new("C:\\x\\ba dum tss.mp3").into());
    lib.settings.cable_device = Cable::Filter;
    lib.settings.hotkeys.vol_up = Some("Ctrl+Up".into());
    lib.settings.close_to_tray = false;
    lib.categories.push(Arc::new(Category {
        id: "c".into(),
        name: "Memes".into(),
        sound_ids: vec![lib.sounds[0].id.clone()],
        hotkey: Some("F13".into()),
    }));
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
    assert!(read(json!("junk")).settings.mix.extra_mics.is_empty());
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
        .mix
        .extra_mics
        .iter()
        .map(|m| &m.device.id[..])
        .collect();
    assert_eq!(names, ["Casque", "Scène", "C", "D"]);
    assert_eq!(lib.settings.mix.extra_mics[0].volume, 2.0);
    assert!(lib.settings.mix.extra_mics[0].muted);
    assert_eq!(lib.settings.mix.extra_mics[1].volume, 0.5);
    // The noise reduction is per microphone, off unless asked; the main voice's mute is saved.
    assert!(lib.settings.mix.extra_mics.iter().all(|m| !m.noise));
    let with_noise = normalize_library(&json!({ "settings": {
        "micMuted": true,
        "extraMics": [{ "device": { "id": "Scène", "label": "Scène" }, "noise": true }],
    } }));
    assert!(with_noise.settings.mix.extra_mics[0].noise && with_noise.settings.mic_muted);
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
fn the_sort_and_the_window_are_read_back_and_a_damaged_size_is_repaired() {
    let mut lib = Library::default();
    for sort in Sort::ALL {
        lib.settings.sort = sort;
        lib.settings.window = WindowSize::default().seen(1600.4, 900.0, false);
        let read = normalize_library(&serde_json::to_value(&lib).unwrap());
        assert_eq!(read.settings, lib.settings);
    }
    let read = |settings: Value| normalize_library(&json!({ "settings": settings })).settings;
    let s = read(json!({ "sort": "colour", "window": { "width": 3, "height": 1e9 } }));
    assert_eq!(s.sort, Sort::Manual);
    assert_eq!((s.window.width, s.window.height), (960.0, 16384.0));
    assert_eq!(
        read(json!({ "window": "big" })).window,
        WindowSize::default()
    );
}

#[test]
fn a_window_that_fills_the_screen_keeps_the_size_it_goes_back_to() {
    let kept = WindowSize::default().seen(1500.0, 800.0, false);
    let full = kept.seen(2560.0, 1400.0, true);
    assert!(full.maximized);
    assert_eq!((full.width, full.height), (1500.0, 800.0));
    assert_eq!(full.seen(1500.0, 800.0, false), kept);
}

#[test]
fn the_volume_of_the_sounds_is_found_by_output() {
    let mut mix = Mix::default();
    for (bus, volume) in [0.25, 0.5, 0.75, 1.5].into_iter().enumerate() {
        *mix.sound_volume_mut(bus) = volume;
        assert_eq!(mix.sound_volume(bus), volume);
    }
    assert_eq!((mix.monitor_volume, mix.cable_volume), (0.25, 0.5));
    assert_eq!(mix.out_volume, [0.75, 1.5]);
}

#[test]
fn one_key_cuts_every_microphone_and_brings_them_back() {
    let mut s = Settings {
        cable_device: Cable::Device(Device::named("CABLE Input")),
        mix: Mix {
            extra_mics: vec![ExtraMic::new("Scène"), ExtraMic::new("Invité")],
            ..Mix::default()
        },
        ..Settings::default()
    };
    assert_eq!(s.toggle_mics(), Ok((true, true)));
    assert!(s.mic_muted && s.mix.extra_mics.iter().all(|m| m.muted));
    assert_eq!(s.toggle_mics(), Ok((false, true)));
    assert!(!s.mic_muted && s.mix.extra_mics.iter().all(|m| !m.muted));
    // One still live: the key cuts it, rather than bringing back the others.
    s.mix.extra_mics[0].muted = true;
    assert_eq!(s.toggle_mics(), Ok((true, true)));
    assert!(s.mic_muted && s.mix.extra_mics.iter().all(|m| m.muted));
    // Your voice is not mixed in (a cable, voice off): only the added ones, and it is told.
    s.mic_enabled = false;
    s.mic_muted = false;
    assert_eq!(s.toggle_mics(), Ok((false, false)));
    assert!(!s.mic_muted, "your voice is not Bruitage's to cut");
    s.mix.extra_mics.clear();
    assert!(s.toggle_mics().unwrap_err().contains("n’est pas mélangée"));
    // With the filter: the added ones only, and it is told, since your voice goes on.
    s.cable_device = Cable::Filter;
    s.mix.extra_mics.push(ExtraMic::new("Scène"));
    assert_eq!(s.toggle_mics(), Ok((true, false)));
    s.mix.extra_mics.clear();
    assert!(s.toggle_mics().unwrap_err().contains("filtre"));
    s.cable_device = Cable::Off;
    assert!(s.toggle_mics().unwrap_err().contains("envoi"));
}

#[test]
fn the_voice_changer_needs_the_filter_and_keeps_its_effect() {
    let mut s = Settings::default();
    assert!(s.toggle_voice().is_err() && !s.mix.voice_changer);
    s.cable_device = Cable::Filter;
    assert_eq!(s.voice_effect(), None);
    let radio = VoiceEffect::from_key("radio").unwrap();
    s.mix.voice_effect = radio;
    s.mix.voice_amount = 80;
    assert_eq!(s.toggle_voice(), Ok(true));
    assert_eq!(s.voice_effect(), Some((radio, 80)));
    assert_eq!(s.toggle_voice(), Ok(false));
    assert_eq!(s.voice_effect(), None);
    s.mix.voice_changer = true;
    s.cable_device = Cable::Off;
    assert_eq!(s.voice_effect(), None);
}

#[test]
fn the_voice_effect_is_read_back_and_a_wrong_one_is_the_default() {
    for effect in VoiceEffect::all() {
        let mut lib = Library::default();
        lib.settings.mix.voice_changer = true;
        lib.settings.mix.voice_effect = effect;
        lib.settings.mix.voice_amount = 73;
        let read = normalize_library(&serde_json::to_value(&lib).unwrap());
        assert_eq!(read.settings.mix, lib.settings.mix);
    }
    let read = normalize_library(&json!({
        "settings": { "voiceChanger": 1, "voiceEffect": "inconnu", "voiceAmount": 900 }
    }));
    let mix = read.settings.mix;
    assert!(!mix.voice_changer && mix.voice_amount <= 100);
    assert_eq!(mix.voice_effect, VoiceEffect::default());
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
    assert_eq!(s.mix.sounds_sends, Sends::BOTH);
    assert_eq!(
        (s.mix.mic_sends, s.mix.app_sends),
        (Sends::OTHERS, Sends::OTHERS)
    );
    assert_eq!(s.mix.extra_mics[0].sends, Sends::OTHERS);
    assert_eq!(s.routes().voice, Sends::OTHERS);
    assert_eq!(s.mix.bus_volume, [1.0; OUTPUTS]);
    assert_eq!(s.mix.out_volume, [1.0; MAX_OUTPUTS]);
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
    assert_eq!(s.mix.sounds_sends, Sends::BOTH);
    assert_eq!(s.mix.mic_sends, Sends::OTHERS);
    assert_eq!(s.mix.app_sends, Sends::from_bits(0b1111));
    assert_eq!(s.mix.bus_volume, [2.0, 1.0, 0.5, 1.0]);
    assert_eq!(s.mix.out_volume, [1.0; MAX_OUTPUTS]);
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
    lib.settings.mix.sounds_sends = Sends::from_bits(0b0101);
    lib.settings.mix.mic_sends = Sends::from_bits(0b0011);
    lib.settings.app_muted = true;
    lib.settings.mix.bus_volume = [1.0, 0.5, 1.5, 0.0];
    lib.settings.mix.out_volume = [0.25, 2.0];
    lib.settings.extra_outputs = [None, Some(Device::named("Stream"))];
    lib.settings.mix.extra_mics = vec![ExtraMic {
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
    lib.settings.mix.sounds_sends = Sends::from_bits(0b0111);
    lib.settings.mix.mic_sends = Sends::from_bits(0b0110);
    lib.settings.mix.app_sends = Sends::NONE;
    lib.settings.mix.bus_volume[OTHERS] = 0.6;
    lib.switch_profile(DEFAULT_PROFILE);
    assert_eq!(lib.settings.mix.sounds_sends, Sends::BOTH);
    assert_eq!(lib.settings.mix.mic_sends, Sends::OTHERS);
    assert_eq!(lib.settings.mix.app_sends, Sends::OTHERS);
    assert_eq!(lib.settings.mix.bus_volume[OTHERS], 1.0);
    lib.switch_profile(&game);
    assert_eq!(lib.settings.mix.sounds_sends, Sends::from_bits(0b0111));
    assert_eq!(lib.settings.mix.app_sends, Sends::NONE);
    assert_eq!(lib.settings.mix.bus_volume[OTHERS], 0.6);
    // The machine's own: the outputs' devices, and a muted application.
    assert_eq!(lib.settings.extra_outputs[0], Some(Device::named("Stream")));
}

#[test]
fn an_emptied_output_is_forgotten_by_everything_sent_to_it() {
    let mut s = Settings {
        mix: Mix {
            extra_mics: vec![ExtraMic::new("Scène")],
            ..Mix::default()
        },
        ..Settings::default()
    };
    s.set_output(1, Some(Device::named("Stream")));
    let everywhere = Sends::from_bits(0b1111);
    (s.mix.sounds_sends, s.mix.mic_sends, s.mix.app_sends) = (everywhere, everywhere, everywhere);
    s.mix.extra_mics[0].sends = everywhere;
    s.set_output(1, None);
    let without = Sends::from_bits(0b0111);
    assert_eq!(
        (
            s.mix.sounds_sends,
            s.mix.mic_sends,
            s.mix.app_sends,
            s.mix.extra_mics[0].sends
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
    lib.settings.mix.sounds_sends = Sends::from_bits(0b0111);
    lib.settings.mix.mic_sends = Sends::from_bits(0b0110);
    lib.switch_profile(DEFAULT_PROFILE);
    // The stream is removed while another profile is in use, then another device takes its slot.
    lib.set_output(0, None);
    lib.set_output(0, Some(Device::named("Enceintes")));
    lib.switch_profile(&game);
    assert_eq!(lib.settings.mix.sounds_sends, Sends::BOTH);
    assert_eq!(lib.settings.mix.mic_sends, Sends::OTHERS);
    assert_eq!(
        lib.settings.extra_outputs[0],
        Some(Device::named("Enceintes"))
    );
}

#[test]
fn your_voice_goes_only_where_bruitage_mixes_it() {
    let mut s = Settings {
        mix: Mix {
            mic_sends: Sends::from_bits(0b0111),
            ..Mix::default()
        },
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
        mix: Mix {
            extra_mics: vec![ExtraMic::new("Scène")],
            ..Mix::default()
        },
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
    lib.settings.mix.monitor_volume = 0.5;
    lib.settings.mix.extra_mics = vec![ExtraMic::new("Micro invité")];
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
    assert_eq!(lib.profiles[1].mix, lib.settings.mix);
    // The mix is changed in the game, then the default is picked: its own mix is back.
    lib.settings.mix.monitor_volume = 0.2;
    lib.settings.mix.extra_mics.clear();
    lib.settings.mix.ducking = true;
    assert_eq!(
        lib.switch_profile(DEFAULT_PROFILE).as_deref(),
        Some("Par défaut")
    );
    assert_eq!(lib.settings.mix.monitor_volume, 0.5);
    assert_eq!(lib.settings.mix.extra_mics.len(), 1);
    assert!(!lib.settings.mix.ducking);
    // And the game's, left as it was.
    assert_eq!(lib.switch_profile(&game).as_deref(), Some("Jeu"));
    assert_eq!(lib.settings.mix.monitor_volume, 0.2);
    assert!(lib.settings.mix.extra_mics.is_empty() && lib.settings.mix.ducking);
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
    lib.settings.mix.cable_volume = 0.7;
    let game = lib.add_profile("Jeu", vec![]).unwrap();
    lib.settings.mix.cable_volume = 0.3;
    assert!(lib.remove_profile(&game));
    // Only "Par défaut" was left: no profiles at all, and the mix is its mix.
    assert!(lib.profiles.is_empty() && lib.settings.profile.is_none());
    assert_eq!(lib.settings.mix.cable_volume, 0.7);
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
    lib.categories.push(Arc::new(Category {
        id: "three".into(),
        name: "Trois".into(),
        sound_ids: vec!["a".into()],
        hotkey: None,
    }));
    assert!(lib.category_shown("three"));
    assert!(
        lib.hidden_sounds().is_empty(),
        "a is now in a shown category"
    );
}

/// The names of the categories, in their order.
fn names(lib: &Library) -> Vec<&str> {
    lib.categories.iter().map(|c| c.name.as_str()).collect()
}

#[test]
fn a_category_takes_a_name_that_no_other_has() {
    let mut lib = normalize_library(&json!({
        "categories": [{ "id": "j", "name": "Jeux" }, { "id": "f", "name": "Films" }],
    }));
    assert!(lib.rename_category("j", "  ").is_err());
    assert!(lib.rename_category("j", "FILMS").is_err());
    assert_eq!(names(&lib), ["Jeux", "Films"]);
    lib.rename_category("j", " JEUX vidéo ").unwrap();
    lib.rename_category("f", "films").unwrap(); // its own name, written another way
    lib.rename_category("gone", "Rien").unwrap();
    assert_eq!(names(&lib), ["JEUX vidéo", "films"]);
}

#[test]
fn sounds_are_filed_in_a_category_once_and_in_the_order_of_the_library() {
    let mut lib = normalize_library(&json!({
        "sounds": (["a", "b", "c", "d"].map(|id| json!({ "id": id, "path": format!("C:\\{id}.mp3") }))),
        "categories": [{ "id": "j", "name": "Jeux", "soundIds": ["c"] }],
    }));
    let ids = |list: &[&str]| -> HashSet<String> { list.iter().map(|s| s.to_string()).collect() };
    assert_eq!(lib.add_to_category("j", &ids(&["d", "c", "a", "gone"])), 2);
    assert_eq!(lib.category("j").unwrap().sound_ids, ["c", "a", "d"]);
    assert_eq!(lib.add_to_category("j", &ids(&["a"])), 0);
    assert_eq!(lib.add_to_category("nowhere", &ids(&["a"])), 0);
}

#[test]
fn files_dropped_in_a_category_go_in_it_even_when_the_library_has_them() {
    let mut lib = normalize_library(&json!({
        "sounds": [{ "id": "a", "path": "C:\\sons\\a.mp3" }, { "id": "b", "path": "C:\\sons\\b.mp3" }],
        "categories": [{ "id": "j", "name": "Jeux", "soundIds": ["b"] }],
    }));
    let files = [
        "C:\\SONS\\A.mp3",
        "C:\\sons\\b.mp3",
        "C:\\sons\\n.mp3",
        "C:\\sons\\N.mp3",
    ];
    let files = files.map(String::from);
    assert_eq!(lib.add_files(&files[..2], None), (0, 0), "nothing new");
    // One is new, given twice; a is filed; b was in it already.
    assert_eq!(lib.add_files(&files, Some("j")), (1, 1));
    assert_eq!(lib.sounds.len(), 3);
    let new = lib.sounds[2].id.clone();
    assert_eq!(lib.category("j").unwrap().sound_ids, ["b", "a", &new]);
    assert_eq!(lib.add_files(&files, Some("j")), (0, 0));
}

#[test]
fn a_category_moves_among_those_the_profile_shows() {
    let mut lib = normalize_library(&json!({
        "categories": (["A", "B", "C", "D"].map(|n| json!({ "id": n, "name": n }))),
    }));
    lib.move_category("A", "C", true);
    assert_eq!(names(&lib), ["B", "C", "A", "D"]);
    lib.move_category("D", "B", false);
    assert_eq!(names(&lib), ["D", "B", "C", "A"]);
    lib.move_category("D", "gone", false);
    lib.shift_category("D", false); // already first
    lib.shift_category("A", true); // already last
    assert_eq!(names(&lib), ["D", "B", "C", "A"]);
    lib.shift_category("B", false);
    assert_eq!(names(&lib), ["B", "D", "C", "A"]);

    // D is put aside: one step takes B past it, not to a place where nothing seems to move.
    lib.add_profile("Jeu", vec!["D".into()]).unwrap();
    lib.shift_category("B", true);
    assert_eq!(names(&lib), ["D", "C", "B", "A"]);
    lib.shift_category("B", false);
    assert_eq!(names(&lib), ["D", "B", "C", "A"]);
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
    lib.settings.mix.monitor_volume = 0.6;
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
    lib.settings.mix.extra_mics = vec![ExtraMic::new("Micro A")];
    let game = lib.add_profile("Jeu", vec![]).unwrap();
    // The game has another guest, live.
    lib.settings.mix.extra_mics = vec![ExtraMic::new("Micro B")];
    lib.switch_profile(DEFAULT_PROFILE);
    assert!(!lib.settings.mics_cut());
    // Not cut: a switch brings the other profile's microphones as they were left.
    lib.switch_profile(&game);
    assert!(!lib.settings.mix.extra_mics[0].muted);
    lib.switch_profile(DEFAULT_PROFILE);
    // Cut with the key, then on to the game: its guest does not come back on its own.
    assert_eq!(lib.settings.toggle_mics(), Ok((true, false)));
    assert!(lib.settings.mics_cut());
    lib.switch_profile(&game);
    assert_eq!(lib.settings.mix.extra_mics[0].device.id, "Micro B");
    assert!(lib.settings.mix.extra_mics[0].muted && lib.settings.mics_cut());
    // The key brings them back, in this profile as in the other.
    assert_eq!(lib.settings.toggle_mics(), Ok((false, false)));
    assert!(!lib.settings.mix.extra_mics[0].muted);
    // A voice cut with a virtual cable, and no added microphone, is cut too.
    lib.settings.cable_device = Cable::Device(Device::named("CABLE Input"));
    lib.settings.mix.extra_mics.clear();
    lib.settings.mic_muted = true;
    assert!(lib.settings.mics_cut());
    lib.settings.mic_muted = false;
    assert!(!lib.settings.mics_cut());
    // Nothing to cut is not "cut".
    lib.settings.mic_enabled = false;
    assert!(!lib.settings.mics_cut());
}

#[test]
fn removed_sounds_go_back_where_they_were() {
    let mut lib = Library::default();
    for name in ["a", "b", "c", "d"] {
        let mut s = Sound::new(name);
        (s.id, s.hotkey) = (name.into(), Some(format!("F{}", 1 + lib.sounds.len())));
        lib.sounds.push(s.into());
    }
    for (id, inside) in [
        ("x", vec!["d", "b", "a"]),
        ("y", vec!["c"]),
        ("z", vec!["b"]),
    ] {
        lib.categories.push(Arc::new(Category {
            id: id.into(),
            name: id.into(),
            sound_ids: inside.into_iter().map(str::to_string).collect(),
            hotkey: None,
        }));
    }
    let before = lib.clone();
    let ids = ["a", "b", "d"].map(str::to_string);
    let ids: std::collections::HashSet<&String> = ids.iter().collect();

    let taken = lib.take_sounds(&ids);
    assert_eq!((taken.sounds.len(), lib.sounds.len()), (3, 1));
    assert!(lib.categories[0].sound_ids.is_empty());
    assert!(Arc::ptr_eq(&lib.categories[1], &before.categories[1]));
    lib.put_back(taken);
    assert_eq!(lib, before);

    // Meanwhile: "a" came back by itself, a category went, and "c" took the key of "b".
    let taken = lib.take_sounds(&ids);
    lib.sounds.push(before.sounds[0].clone());
    lib.categories.retain(|c| c.id != "z");
    lib.sound_mut("c").unwrap().hotkey = Some("F2".into());
    lib.put_back(taken);
    let mut found: Vec<&str> = lib.sounds.iter().map(|s| s.id.as_str()).collect();
    found.sort_unstable();
    assert_eq!(found, ["a", "b", "c", "d"], "each one once");
    assert_eq!(lib.sound("b").unwrap().hotkey, None);
    assert_eq!(lib.sound("d").unwrap().hotkey.as_deref(), Some("F4"));
    assert_eq!(lib.categories[0].sound_ids, ["d", "b", "a"]);
}

#[test]
fn another_library_adds_its_sounds_and_changes_nothing_here() {
    let sound = |id: &str, title: &str, hotkey: &str| {
        let mut s = Sound::new("x.mp3");
        (s.id, s.title, s.hotkey) = (id.into(), title.into(), Some(hotkey.into()));
        Arc::new(s)
    };
    let category = |id: &str, name: &str, inside: &[&str], hotkey: &str| {
        Arc::new(Category {
            id: id.into(),
            name: name.into(),
            sound_ids: inside.iter().map(|s| s.to_string()).collect(),
            hotkey: Some(hotkey.into()),
        })
    };
    let mut other = Library {
        sounds: vec![sound("a", "A", "F1"), sound("b", "B", "F2")],
        categories: vec![
            category("c1", "Jeux", &["a", "b"], "F3"),
            category("c2", "Films", &["b"], "F4"),
        ],
        ..Library::default()
    };
    let s = &mut other.settings;
    s.max_voices = 7;
    s.library_code = "ab12".into();
    s.mic_device = Device::named("Leur micro");
    s.extra_outputs[0] = Some(Device::named("Leur sortie"));
    s.mix.extra_mics.push(ExtraMic::new("Leur autre micro"));
    s.mix.sounds_sends = Sends::from_bits(0b111);
    s.mix.monitor_volume = 0.5;
    (s.sort, s.window.maximized) = (Sort::Title, true);
    other.add_profile("Jeu", vec!["c2".into()]).unwrap();

    // An empty library becomes that one, but for its devices and its invitation.
    let mut empty = Library::default();
    empty.settings.mic_device = Device::named("Mon micro");
    assert_eq!(empty.merge(other.clone()), (2, 0));
    assert_eq!(
        (&empty.sounds, &empty.categories),
        (&other.sounds, &other.categories)
    );
    let s = &empty.settings;
    assert_eq!((s.max_voices, s.mix.monitor_volume), (7, 0.5));
    assert_eq!(
        (s.mic_device.id.as_str(), s.library_code.as_str()),
        ("Mon micro", "")
    );
    assert!(s.extra_outputs[0].is_none() && s.mix.extra_mics.is_empty());
    assert_eq!((s.sort, s.window), (Sort::Title, WindowSize::default()));
    assert_eq!(
        (empty.profiles.len(), &s.profile),
        (2, &other.settings.profile)
    );
    let mixes = empty.profiles.iter().map(|p| &p.mix).chain([&s.mix]);
    for mix in mixes {
        assert!(mix.extra_mics.is_empty() && !mix.sounds_sends.has(FIRST_ADDED));
    }
    // Twice the same: nothing more.
    let once = empty.clone();
    assert_eq!(empty.merge(other.clone()), (0, 2));
    assert_eq!(empty, once);

    // One that is in use keeps what it has.
    let mut mine = Library {
        sounds: vec![sound("a", "Mon A", "F2"), sound("m", "M", "F4")],
        categories: vec![category("mine", "Jeux", &["m"], "F5")],
        ..Library::default()
    };
    let settings = mine.settings.clone();
    assert_eq!(mine.merge(other), (1, 1));
    assert_eq!((&mine.settings, mine.profiles.len()), (&settings, 0));
    assert_eq!(mine.sound("a").unwrap().title, "Mon A");
    assert_eq!(mine.sound("b").unwrap().hotkey, None, "F2 is taken");
    assert_eq!(mine.categories[0].sound_ids, ["m", "a", "b"]);
    assert_eq!(mine.categories[1].hotkey, None, "F4 is taken");
}
