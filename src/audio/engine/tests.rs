use super::*;

#[test]
fn a_peak_keeps_the_highest_level_until_it_is_read() {
    let peak = Peak::default();
    assert_eq!(peak.take(), 0.0);
    for level in [0.2, 0.7, 0.1] {
        peak.raise(level);
    }
    assert_eq!(peak.peek(), 0.7);
    assert_eq!(peak.take(), 0.7);
    assert_eq!(peak.take(), 0.0, "read once, then it starts again");
}

#[test]
fn a_level_that_is_not_above_zero_never_sticks_on_top() {
    let peak = Peak::default();
    peak.raise(0.3);
    for odd in [f32::NAN, -0.0, -0.5, 0.0, f32::NEG_INFINITY] {
        peak.raise(odd);
    }
    assert_eq!(peak.take(), 0.3);
    // On its own, a NaN is silence, not a level to show.
    peak.raise(f32::NAN);
    assert_eq!(peak.take(), 0.0);
}

#[test]
fn a_silent_application_leaves_silence_in_the_history() {
    assert_eq!(silence_in(Duration::from_millis(10), 960), 0);
    assert_eq!(silence_in(Duration::from_secs(1), 960), 96000 - 960);
    assert_eq!(silence_in(Duration::from_secs(3600), 960), HISTORY);
}

#[test]
fn the_history_keeps_only_the_latest() {
    let mut h = VecDeque::new();
    remember(&mut h, &[1.0, 2.0, 3.0], 4);
    remember(&mut h, &[4.0, 5.0], 4);
    assert_eq!(h, [2.0, 3.0, 4.0, 5.0]);
    remember(&mut h, &[6.0, 7.0, 8.0, 9.0, 10.0], 4);
    assert_eq!(h, [7.0, 8.0, 9.0, 10.0]);
}

#[test]
fn the_gate_opens_for_a_voice_only() {
    let mut g = VoiceGate::default();
    let mut frame = |probability: f32, value: f32| {
        let mut f = [value; 480];
        g.run(&mut f, probability, true);
        f[479]
    };
    for _ in 0..10 {
        assert_eq!(frame(0.2, 0.5), 0.0, "noise");
        assert_eq!(frame(0.95, 0.5), 0.0, "one frame is a click");
    }
    for _ in 0..4 {
        frame(0.2, 0.1);
    }
    frame(0.95, 0.7); // the word starts
    frame(0.95, 0.5);
    frame(0.95, 0.5); // sure of it: the gate opens
    frame(0.7, 0.5);
    assert!(
        (frame(0.7, 0.5) - 0.7).abs() < 0.01,
        "its start comes out whole"
    );
    for _ in 0..28 {
        frame(0.0, 0.5);
    }
    assert!(frame(0.0, 0.5) > 0.4, "held 300 ms");
    for _ in 0..100 {
        frame(0.0, 0.5);
    }
    assert_eq!(frame(0.0, 0.5), 0.0, "then closed");
    let mut medium = VoiceGate::default();
    let mut last = 0.0;
    for _ in 0..6 {
        let mut f = [0.5; 480];
        medium.run(&mut f, 0.7, false);
        last = f[479];
    }
    assert!(last > 0.4, "medium opens on a lesser doubt");
}

#[test]
fn a_cable_is_listened_to_at_its_other_end() {
    let captures = [
        "CABLE-A Output (VB-Audio Cable A)".to_string(),
        "CABLE Output (VB-Audio Virtual Cable)".to_string(),
    ];
    assert_eq!(
        other_end("CABLE Input (VB-Audio Virtual Cable)", &captures),
        captures[1]
    );
    assert_eq!(other_end("Autre chose", &captures), captures[0]);
    assert_eq!(other_end("CABLE Input", &[]), "");
}

#[test]
fn the_sounds_are_lowered_while_you_speak() {
    let mut d = Ducker::default();
    let mut block = |voice: f32, enabled: bool, blocks: usize| {
        let mut last = 0.0;
        for _ in 0..blocks {
            let mut mix = [1.0f32; 960];
            d.run(&mut mix, voice, enabled, RATE);
            last = mix[958];
        }
        last
    };
    assert_eq!(block(0.001, true, 10), 1.0, "breathing is not speaking");
    assert!((block(0.2, true, 30) - DUCK_GAIN).abs() < 0.01);
    assert!(block(0.0, true, 20) < 0.3, "held between two words");
    assert!(block(0.0, true, 300) > 0.98, "then back up");
    assert!(block(0.2, false, 30) > 0.98, "off: untouched");
}

#[test]
fn the_mic_pipe_primes_then_follows_the_writer() {
    let pipe = MicPipe::new(MIC_TARGET);
    let mut out = vec![[1f32; 2]; 480];
    pipe.push([[0.5; 2]; 480].into_iter());
    pipe.pull(&mut out, RATE);
    assert!(
        out.iter().all(|&s| s == [0.0; 2]),
        "not enough buffered yet"
    );
    pipe.push([[0.5; 2]; 1440].into_iter());
    pipe.pull(&mut out, RATE);
    assert!(out.iter().all(|&s| s == [0.5; 2]));
    // A writer far ahead is cut back to the target latency.
    pipe.push([[0.25; 2]; 20000].into_iter());
    assert!(lock(&pipe.buf).data.len() <= MIC_TARGET as usize + 1);
}

#[test]
fn mic_input_resamples_to_48k() {
    let fan = Arc::new(Fan::new(MIC_TARGET));
    fan.reset(true);
    let mut mic = MicInput::new(44100, 2, None, fan.clone());
    for _ in 0..10 {
        mic.push(&[0.3; 441 * 2]); // 10 ms of stereo at 44.1 kHz
    }
    let pipe = &fan.pipes[MONITOR];
    let n = lock(&pipe.buf).data.len();
    assert!((n as i64 - 4800).abs() <= 2, "{n} samples for 100 ms");
    assert!(
        lock(&pipe.buf)
            .data
            .iter()
            .skip(1)
            .all(|s| s.iter().all(|s| (s - 0.3).abs() < 1e-6))
    );
}

#[test]
fn a_captured_application_is_added_at_its_own_volume() {
    let pipe = Arc::new(MicPipe::new(MIC_TARGET));
    let mut feed = Feed::new(pipe.clone());
    let mut mix = vec![0.1f32; 960];
    feed.pull(480, RATE);
    feed.add(&mut mix, 1.0, RATE);
    assert!(mix.iter().all(|&s| s == 0.1), "nothing captured: untouched");
    pipe.reset(true);
    pipe.push([[0.5; 2]; 9600].into_iter());
    for _ in 0..8 {
        mix.fill(0.1);
        feed.pull(480, RATE);
        feed.add(&mut mix, 0.5, RATE);
        pipe.push([[0.5; 2]; 480].into_iter());
    }
    assert!((mix[959] - 0.35).abs() < 1e-2, "{}", mix[959]);
}

#[test]
fn the_limiter_keeps_stacked_sounds_below_full_scale() {
    let sh = Shared::new(Arc::new(|_| {}));
    {
        let mut m = lock(&sh.mixer);
        m.running = [true, false, false, false];
        m.normalize = false;
        m.master = [1.0; BUSES];
        for _ in 0..4 {
            m.start(
                "s",
                "t",
                Arc::new(Pcm::new(&[0.9; 9600], 1.0)),
                1.0,
                1.0,
                None,
            )
            .unwrap();
        }
    }
    let mut dsp = BusDsp::new(MONITOR, RATE, &sh, false);
    let mut out = vec![0f32; 4800 * 2];
    dsp.render(&mut out, 2);
    assert!(out.iter().all(|s| s.abs() <= LIMIT + 1e-6));
    assert!((out[100] - LIMIT).abs() < 1e-3);
    let level = sh.levels[MONITOR].peek();
    assert!((level - LIMIT).abs() < 1e-3);
}

fn config(extra: &[&str], filtered: &[&str]) -> AudioConfig {
    AudioConfig {
        monitor: Device::default(),
        cable: Cable::Off,
        mic: Device::default(),
        mic_enabled: true,
        noise_suppression: None,
        app: None,
        listen: false,
        filtered: filtered.iter().map(|n| n.to_string()).collect(),
        extra_mics: extra
            .iter()
            .map(|n| ExtraInput {
                device: Device::named(n),
                noise: None,
            })
            .collect(),
        outputs: Default::default(),
        routes: Routes::default(),
    }
}

fn inputs(names: &[&str]) -> Lists {
    Lists {
        inputs: names.iter().map(|n| n.to_string()).collect(),
        ..Lists::default()
    }
}

#[test]
fn the_added_microphones_are_those_chosen_and_usable() {
    let l = inputs(&["Principal", "Scène", "Invité", "Filtré"]);
    let slots = |c: &AudioConfig, filter: bool, main: Option<&str>| {
        extra_inputs(c, &l, filter, main).map(|n| n.map(|(name, _)| name).unwrap_or_default())
    };
    // Chosen and plugged in, in their slots; one unplugged leaves its slot empty.
    let c = config(&["Scène", "Absent", "Invité"], &[]);
    assert_eq!(slots(&c, false, None), ["Scène", "", "Invité", ""]);
    // The main microphone is captured already: never twice.
    assert_eq!(slots(&c, false, Some("Scène")), ["", "", "Invité", ""]);
    // Each device once, even if saved twice.
    let twice = config(&["Scène", "Scène"], &[]);
    assert_eq!(slots(&twice, false, None), ["Scène", "", "", ""]);
    // With the filter, one that has it would loop the sounds back: not in a cable's case.
    let looped = config(&["Filtré", "Scène"], &["Filtré"]);
    assert_eq!(slots(&looped, true, None), ["", "Scène", "", ""]);
    assert_eq!(slots(&looped, false, None), ["Filtré", "Scène", "", ""]);
    // The Windows default is the main microphone, not an added one.
    let mut default = config(&[], &[]);
    default.extra_mics.push(ExtraInput {
        device: Device::default(),
        noise: None,
    });
    assert_eq!(slots(&default, false, None), ["", "", "", ""]);
    // Each keeps its own noise reduction, so one voice can be cleaned and an instrument not.
    let mut mixed = config(&["Scène", "Invité"], &[]);
    mixed.extra_mics[1].noise = Some(1);
    assert_eq!(
        extra_inputs(&mixed, &l, false, None),
        [
            Some(("Scène".to_string(), None)),
            Some(("Invité".to_string(), Some(1))),
            None,
            None
        ]
    );
    // What the menu offers: all but the main one (and, with the filter, those that have it).
    assert_eq!(
        extra_candidates(&looped, &l, true, Some("Principal")),
        ["Scène", "Invité"]
    );
}

/// Writes 10 ms of each source, then renders the output: `blocks` times. The last block.
fn feed_blocks(fans: &[(&Arc<Fan>, f32)], dsp: &mut BusDsp, blocks: usize) -> Vec<f32> {
    let mut out = vec![0f32; 480 * 2];
    for _ in 0..blocks {
        for (fan, value) in fans {
            fan.push(&[*value; 480]);
        }
        dsp.render(&mut out, 2);
    }
    out
}

fn primed(fan: &Arc<Fan>, value: f32) {
    fan.reset(true);
    fan.push(&[value; 9600]);
}

#[test]
fn your_voice_the_replayed_application_and_the_added_microphones_are_all_heard() {
    let sh = Shared::new(Arc::new(|_| {}));
    {
        let mut m = lock(&sh.mixer);
        m.master = [1.0; BUSES];
        m.extra_volume = [0.5, 1.0, 0.0, 1.0];
    }
    for (pipe, value) in [
        (&sh.mic, 0.1),
        (&sh.app, 0.05),
        (&sh.extras[0], 0.2), // at half volume: 0.1
        (&sh.extras[1], 0.1),
        (&sh.extras[2], 0.3), // muted
    ] {
        primed(pipe, value);
    }
    let mut dsp = BusDsp::new(CABLE, RATE, &sh, true);
    let pipes = [
        (&sh.mic, 0.1),
        (&sh.app, 0.05),
        (&sh.extras[0], 0.2),
        (&sh.extras[1], 0.1),
        (&sh.extras[2], 0.3),
    ];
    let out = feed_blocks(&pipes, &mut dsp, 12);
    // 0.1 voice + 0.05 application + 0.1 + 0.1 added, the muted one nowhere.
    assert!((out[958] - 0.35).abs() < 1e-3, "{}", out[958]);
    assert!((out[959] - 0.35).abs() < 1e-3);
    // Every added microphone's level is measured before its volume, the muted one's too.
    let levels: Vec<f32> = sh.extra_levels.iter().map(Peak::peek).collect();
    assert!((levels[0] - 0.2).abs() < 1e-3 && (levels[1] - 0.1).abs() < 1e-3);
    assert!((levels[2] - 0.3).abs() < 1e-3 && levels[3] == 0.0);
}

#[test]
fn an_added_microphone_lowers_the_sounds_unless_it_is_muted() {
    let sh = Shared::new(Arc::new(|_| {}));
    {
        let mut m = lock(&sh.mixer);
        m.running = [false, true, false, false];
        m.master = [1.0; BUSES];
        m.normalize = false;
        m.ducking = true;
        m.extra_volume = [1.0, 0.0, 1.0, 1.0];
        m.start(
            "s",
            "t",
            Arc::new(Pcm::new(&[0.4; 480_000], 1.0)), // 5 s
            1.0,
            1.0,
            None,
        )
        .unwrap();
    }
    // Slot 0 speaks, slot 1 speaks muted: only the first lowers the sounds.
    primed(&sh.extras[0], 0.2);
    primed(&sh.extras[1], 0.0);
    let mut dsp = BusDsp::new(CABLE, RATE, &sh, false);
    let speaking = feed_blocks(&[(&sh.extras[0], 0.2)], &mut dsp, 30);
    assert!(
        (speaking[958] - (0.4 * DUCK_GAIN + 0.2)).abs() < 1e-2,
        "{}",
        speaking[958]
    );
    // The same microphone muted: the sounds stay whole.
    lock(&sh.mixer).extra_volume = [0.0, 0.0, 1.0, 1.0];
    let silent = feed_blocks(&[(&sh.extras[0], 0.2)], &mut dsp, 300); // the hold, then the release
    assert!((silent[958] - 0.4).abs() < 1e-2, "{}", silent[958]);
}

#[test]
fn a_muted_voice_does_not_lower_the_sounds_and_is_still_measured() {
    let sh = Shared::new(Arc::new(|_| {}));
    {
        let mut m = lock(&sh.mixer);
        m.running = [false, true, false, false];
        m.master = [1.0; BUSES];
        m.normalize = false;
        m.ducking = true;
        m.mic_volume = 0.0; // muted
        m.start(
            "s",
            "t",
            Arc::new(Pcm::new(&[0.4; 480_000], 1.0)),
            1.0,
            1.0,
            None,
        )
        .unwrap();
    }
    primed(&sh.mic, 0.2);
    let mut dsp = BusDsp::new(CABLE, RATE, &sh, true);
    let out = feed_blocks(&[(&sh.mic, 0.2)], &mut dsp, 40);
    assert!((out[958] - 0.4).abs() < 1e-2, "sounds whole: {}", out[958]);
    let level = sh.mic_level.peek();
    assert!((level - 0.2).abs() < 1e-3, "the meter still moves: {level}");
    // Back on, it speaks over them again.
    lock(&sh.mixer).mic_volume = 1.0;
    let out = feed_blocks(&[(&sh.mic, 0.2)], &mut dsp, 40);
    assert!(
        (out[958] - (0.4 * DUCK_GAIN + 0.2)).abs() < 1e-2,
        "{}",
        out[958]
    );
}
// ---------- Routing ----------

/// Writes 10 ms of each source, then renders every output: `blocks` times. The last block of
/// each.
fn feed_each(fans: &[(&Arc<Fan>, f32)], dsps: &mut [&mut BusDsp], blocks: usize) -> Vec<Vec<f32>> {
    let mut outs = vec![vec![0f32; 480 * 2]; dsps.len()];
    for _ in 0..blocks {
        for (fan, value) in fans {
            fan.push(&[*value; 480]);
        }
        for (dsp, out) in dsps.iter_mut().zip(&mut outs) {
            dsp.render(out, 2);
        }
    }
    outs
}

fn quiet_mixer(sh: &Shared, running: [bool; BUSES]) {
    let mut m = lock(&sh.mixer);
    m.running = running;
    m.master = [1.0; BUSES];
    m.normalize = false;
}

fn five_seconds(sh: &Shared, value: f32) {
    lock(&sh.mixer)
        .start(
            "s",
            "t",
            Arc::new(Pcm::new(&vec![value; 480_000 * 2], 1.0)),
            1.0,
            1.0,
            None,
        )
        .unwrap();
}

#[test]
fn an_audition_is_still_heard_while_you_listen_to_yourself() {
    // Listening back replaces the headphones' mix by what the others receive. An audition
    // (the preview of a sound) is not part of it: it must come on top, not be wiped out.
    let heard = |listening: bool| {
        let sh = Shared::new(Arc::new(|_| {}));
        quiet_mixer(&sh, [true; BUSES]);
        let id = lock(&sh.mixer)
            .start(
                "s",
                "t",
                Arc::new(Pcm::new(&vec![0.3; 480_000 * 2], 1.0)),
                1.0,
                1.0,
                None,
            )
            .unwrap()
            .unwrap();
        lock(&sh.mixer).make_local(id);
        let mut mine = BusDsp::new(MONITOR, RATE, &sh, true);
        let mut fans = Vec::new();
        if listening {
            sh.listen.reset(true);
            fans.push((&sh.listen, 0.1));
        }
        feed_each(&fans, &mut [&mut mine], 20)[0][958]
    };
    let alone = heard(false);
    assert!((alone - 0.3).abs() < 1e-2, "{alone}");
    let listening = heard(true);
    assert!((listening - (alone + 0.1)).abs() < 1e-2, "{listening}");
}

#[test]
fn a_source_sent_to_two_outputs_is_heard_whole_on_both() {
    let sh = Shared::new(Arc::new(|_| {}));
    quiet_mixer(&sh, [true; BUSES]);
    lock(&sh.mixer).routes.voice = Sends::BOTH;
    let mut mine = BusDsp::new(MONITOR, RATE, &sh, true);
    let mut theirs = BusDsp::new(CABLE, RATE, &sh, true);
    sh.mic.reset(true);
    let out = feed_each(&[(&sh.mic, 0.1)], &mut [&mut mine, &mut theirs], 20);
    // Each output reads its own copy: neither takes the other's samples.
    assert!((out[0][958] - 0.1).abs() < 1e-3, "{}", out[0][958]);
    assert!((out[1][958] - 0.1).abs() < 1e-3, "{}", out[1][958]);
    assert!((out[0][100] - out[1][100]).abs() < 1e-3);
}

#[test]
fn a_source_is_silent_where_it_is_not_sent_but_still_measured() {
    let sh = Shared::new(Arc::new(|_| {}));
    quiet_mixer(&sh, [true; BUSES]);
    // The default: your voice to the others only.
    let mut mine = BusDsp::new(MONITOR, RATE, &sh, true);
    let mut theirs = BusDsp::new(CABLE, RATE, &sh, true);
    sh.mic.reset(true);
    let out = feed_each(&[(&sh.mic, 0.1)], &mut [&mut mine, &mut theirs], 20);
    assert_eq!(out[0][958], 0.0);
    assert!((out[1][958] - 0.1).abs() < 1e-3);
    // Sent back to nobody, the level still shows: its meter does not lie about the micro.
    lock(&sh.mixer).routes.voice = Sends::NONE;
    sh.mic_level.take();
    let out = feed_each(&[(&sh.mic, 0.1)], &mut [&mut mine, &mut theirs], 30);
    assert!(out[1][958].abs() < 1e-3, "{}", out[1][958]);
    assert!((sh.mic_level.peek() - 0.1).abs() < 1e-3);
}

#[test]
fn a_solo_leaves_the_others_mix_alone() {
    use super::super::mixer::STRIP_VOICE;
    let sh = Shared::new(Arc::new(|_| {}));
    quiet_mixer(&sh, [true; BUSES]);
    // The default routes: your voice goes to the others only.
    lock(&sh.mixer).solo[STRIP_VOICE] = true;
    lock(&sh.mixer).routes.sounds = Sends::BOTH;
    five_seconds(&sh, 0.4);
    let mut mine = BusDsp::new(MONITOR, RATE, &sh, true);
    let mut theirs = BusDsp::new(CABLE, RATE, &sh, true);
    sh.mic.reset(true);
    let out = feed_each(&[(&sh.mic, 0.1)], &mut [&mut mine, &mut theirs], 30);
    // Your headphones: the voice alone. The others: the sounds and the voice, as ever.
    assert!((out[0][958] - 0.1).abs() < 1e-3, "{}", out[0][958]);
    assert!((out[1][958] - 0.5).abs() < 1e-3, "{}", out[1][958]);
}

#[test]
fn an_audition_is_heard_whatever_is_sent_where() {
    use super::super::mixer::STRIP_VOICE;
    let sh = Shared::new(Arc::new(|_| {}));
    quiet_mixer(&sh, [true, true, false, false]);
    {
        let mut m = lock(&sh.mixer);
        m.routes.sounds = Sends::OTHERS; // « Moi » is off on the sounds' strip
        m.solo[STRIP_VOICE] = true; // and another source is soloed
    }
    five_seconds(&sh, 0.4); // a sound for the others
    let pcm = Arc::new(Pcm::new(&vec![0.2; 480_000 * 2], 1.0));
    let id = lock(&sh.mixer)
        .start("a", "audition", pcm, 1.0, 1.0, None)
        .unwrap()
        .unwrap();
    lock(&sh.mixer).make_local(id);
    let mut mine = BusDsp::new(MONITOR, RATE, &sh, true);
    let mut theirs = BusDsp::new(CABLE, RATE, &sh, true);
    let out = feed_each(&[], &mut [&mut mine, &mut theirs], 30);
    // Your headphones: the audition, though the sounds are not sent there and a solo is on.
    assert!((out[0][958] - 0.2).abs() < 1e-3, "{}", out[0][958]);
    // The others: the sound, never the audition.
    assert!((out[1][958] - 0.4).abs() < 1e-3, "{}", out[1][958]);
}

#[test]
fn an_output_has_its_own_volume_and_mute() {
    let sh = Shared::new(Arc::new(|_| {}));
    quiet_mixer(&sh, [false, true, false, false]);
    five_seconds(&sh, 0.4);
    let mut theirs = BusDsp::new(CABLE, RATE, &sh, false);
    let at = |dsp: &mut BusDsp| feed_each(&[], &mut [dsp], 30)[0][958];
    assert!((at(&mut theirs) - 0.4).abs() < 1e-3);
    lock(&sh.mixer).bus_volume[CABLE] = 0.5;
    assert!((at(&mut theirs) - 0.2).abs() < 1e-3);
    // Muted, it is silent and its meter says so; the volume it had is kept.
    lock(&sh.mixer).bus_muted[CABLE] = true;
    at(&mut theirs);
    sh.levels[CABLE].take();
    assert!(at(&mut theirs).abs() < 1e-4);
    assert!(sh.levels[CABLE].peek() < 1e-4);
    lock(&sh.mixer).bus_muted[CABLE] = false;
    assert!((at(&mut theirs) - 0.2).abs() < 1e-3);
}

#[test]
fn an_added_output_takes_only_what_is_sent_to_it() {
    let sh = Shared::new(Arc::new(|_| {}));
    quiet_mixer(&sh, [true, true, true, false]);
    let mut stream = Sends::OTHERS;
    stream.set(FIRST_ADDED, true);
    {
        let mut m = lock(&sh.mixer);
        m.routes.app = stream;
        // Your voice to the others only, the sounds to your headphones and them only.
        m.routes.voice = Sends::OTHERS;
        m.routes.sounds = Sends::BOTH;
    }
    five_seconds(&sh, 0.3);
    let mut added = BusDsp::new(FIRST_ADDED, RATE, &sh, true);
    let mut theirs = BusDsp::new(CABLE, RATE, &sh, true);
    sh.mic.reset(true);
    sh.app.reset(true);
    let out = feed_each(
        &[(&sh.mic, 0.1), (&sh.app, 0.05)],
        &mut [&mut added, &mut theirs],
        30,
    );
    // The stream hears the application, and neither your voice nor the sounds.
    assert!((out[0][958] - 0.05).abs() < 1e-3, "{}", out[0][958]);
    // The others hear all three.
    assert!((out[1][958] - 0.45).abs() < 1e-3, "{}", out[1][958]);
    assert!(sh.app_level.peek() > 0.04);
}

#[test]
fn the_sounds_are_ducked_only_where_the_voice_goes() {
    let sh = Shared::new(Arc::new(|_| {}));
    quiet_mixer(&sh, [false, true, true, false]);
    {
        let mut m = lock(&sh.mixer);
        m.ducking = true;
        m.routes.sounds = Sends::from_bits(0b1110); // the others, and the first added one
        m.routes.voice = Sends::OTHERS;
    }
    five_seconds(&sh, 0.4);
    let mut theirs = BusDsp::new(CABLE, RATE, &sh, true);
    let mut added = BusDsp::new(FIRST_ADDED, RATE, &sh, true);
    sh.mic.reset(true);
    let out = feed_each(&[(&sh.mic, 0.2)], &mut [&mut theirs, &mut added], 40);
    assert!(
        (out[0][958] - (0.4 * DUCK_GAIN + 0.2)).abs() < 1e-2,
        "{}",
        out[0][958]
    );
    assert!(
        (out[1][958] - 0.4).abs() < 1e-2,
        "no voice here: {}",
        out[1][958]
    );
}

#[test]
fn the_added_outputs_are_chosen_once_and_never_one_in_use() {
    let l = Lists {
        outputs: ["Casque", "Câble", "Enceintes", "Stream"]
            .map(String::from)
            .into(),
        ..Lists::default()
    };
    let cable = CableTarget::Device("Câble".into());
    let with = |slots: [Option<&str>; MAX_OUTPUTS]| {
        let mut c = config(&[], &[]);
        c.outputs = slots.map(|n| n.map(Device::named));
        added_outputs(&c, &l, "Casque", Some(&cable))
    };
    let named = |a: Option<&str>, b: Option<&str>| [a.map(String::from), b.map(String::from)];
    assert_eq!(
        with([Some("Enceintes"), Some("Stream")]),
        named(Some("Enceintes"), Some("Stream"))
    );
    // The headphones' device or the cable's would play everything twice; one unplugged is gone.
    assert_eq!(with([Some("Casque"), Some("Câble")]), named(None, None));
    assert_eq!(
        with([Some("Absent"), Some("Stream")]),
        named(None, Some("Stream"))
    );
    // Each once: a slot keeps its place when the one before it is empty.
    assert_eq!(
        with([Some("Stream"), Some("Stream")]),
        named(Some("Stream"), None)
    );
    assert_eq!(
        with([None, Some("Enceintes")]),
        named(None, Some("Enceintes"))
    );
}

#[test]
fn a_source_is_captured_only_when_it_reaches_an_output_that_runs() {
    let sh = Shared::new(Arc::new(|_| {}));
    lock(&sh.mixer).running = [true, false, true, false];
    let mut stream = Sends::NONE;
    stream.set(FIRST_ADDED, true);
    assert!(!sends_to_a_running_output(&sh, Sends::NONE));
    // The cable is not open: a microphone meant for it stays closed.
    assert!(!sends_to_a_running_output(&sh, Sends::OTHERS));
    assert!(sends_to_a_running_output(&sh, Sends::BOTH));
    assert!(sends_to_a_running_output(&sh, stream));
}

/// Windows' part, played by the test: the devices there are, and those that refuse to open.
#[derive(Default)]
struct Stage {
    lists: Lists,
    refused: Vec<String>,
    opened: Vec<String>,
    looks: usize,
    restless: bool, // the devices change at every look
    panics: bool,
    watched: bool,
}

#[derive(Clone, Default)]
struct Fake(Arc<Mutex<Stage>>);

impl Fake {
    fn open(&self, name: &str) -> Result<Held, String> {
        let mut stage = lock(&self.0);
        stage.opened.push(name.to_string());
        let (panics, refused) = (stage.panics, stage.refused.iter().any(|n| n == name));
        drop(stage);
        assert!(!panics, "a driver gone wrong");
        if refused {
            return Err("occupé".into());
        }
        Ok(Box::new(()))
    }

    fn opened(&self, name: &str) -> usize {
        lock(&self.0).opened.iter().filter(|n| *n == name).count()
    }
}

impl System for Fake {
    fn lists(&mut self) -> Lists {
        let mut stage = lock(&self.0);
        stage.looks += 1;
        let mut lists = stage.lists.clone();
        if stage.restless {
            lists.outputs.push(stage.looks.to_string());
        }
        lists
    }

    fn watch(&mut self, _: &Arc<AtomicBool>) -> bool {
        lock(&self.0).watched
    }

    fn output(&mut self, name: &str, _: usize, _: &Shared) -> Result<Held, String> {
        self.open(name)
    }

    fn filter(&mut self, _: &Shared) -> Held {
        Box::new(())
    }

    fn input(&mut self, input: &Input, _: usize, _: &Shared) -> Result<Held, String> {
        self.open(&input.0)
    }

    fn process(&mut self, _: &str, _: u32) -> u32 {
        0
    }

    fn capture(&mut self, _: u32, _: &Shared) -> Result<Held, String> {
        Ok(Box::new(()))
    }
}

struct Running {
    fake: Fake,
    sh: Shared,
    errors: Arc<Mutex<Vec<String>>>,
    commands: Sender<Command>,
    thread: Option<JoinHandle<()>>,
}

impl Running {
    fn start(stage: Stage) -> Running {
        const QUICK: Pace = Pace {
            tick: Duration::from_millis(5),
            look: Duration::from_millis(10),
            watched: Duration::from_secs(60),
            retry: Duration::from_millis(20),
        };
        let errors = Arc::new(Mutex::new(Vec::new()));
        let told = errors.clone();
        let sh = Shared::new(Arc::new(move |e| {
            if let Event::Error(text) = e {
                lock(&told).push(text);
            }
        }));
        let fake = Fake(Arc::new(Mutex::new(stage)));
        let (commands, rx) = mpsc::channel();
        let (mut system, shared) = (fake.clone(), sh.clone());
        let thread = thread::spawn(move || control(&rx, &shared, &mut system, QUICK));
        Running {
            fake,
            sh,
            errors,
            commands,
            thread: Some(thread),
        }
    }

    fn configure(&self, config: AudioConfig) {
        let command = Command::Configure(Box::new(config));
        self.commands.send(command).unwrap();
    }

    fn wait(&self, what: &str, until: impl Fn(&Running) -> bool) {
        let done = (0..600).any(|_| {
            thread::sleep(Duration::from_millis(5));
            until(self)
        });
        assert!(done, "{what}");
    }

    fn errors(&self) -> usize {
        lock(&self.errors).len()
    }

    fn running(&self) -> [bool; BUSES] {
        lock(&self.sh.mixer).running
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Quit);
        let ended = self.thread.take().map(JoinHandle::join);
        if !thread::panicking() {
            assert!(matches!(ended, Some(Ok(()))), "the thread outlives it all");
        }
    }
}

fn named(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| n.to_string()).collect()
}

fn with_a_cable() -> (Stage, AudioConfig) {
    let stage = Stage {
        lists: Lists {
            outputs: named(&["Casque", "Câble"]),
            inputs: named(&["Principal", "Scène", "Invité"]),
            default_out: "Casque".into(),
            default_in: "Principal".into(),
            ..Lists::default()
        },
        watched: true,
        ..Stage::default()
    };
    let config = AudioConfig {
        cable: Cable::Device(Device::named("Câble")),
        ..config(&["Scène", "Invité"], &[])
    };
    (stage, config)
}

#[test]
fn a_panic_closes_the_streams_says_so_once_and_waits_for_the_next_configuration() {
    let (stage, config) = with_a_cable();
    let run = Running::start(Stage {
        restless: true,
        watched: false,
        ..stage
    });
    run.configure(config.clone());
    run.wait("open", |r| r.running()[MONITOR]);
    lock(&run.fake.0).panics = true;
    run.sh.failed[MONITOR].store(true, Ordering::Relaxed);
    run.wait("said", |r| r.errors() == 1);
    assert_eq!(run.running(), [false; BUSES], "closed");
    // Many ticks go by, and the devices change at each one: nothing is opened again. Nor after
    // a reset, which is not a configuration.
    let opened = run.fake.opened("Casque");
    thread::sleep(Duration::from_millis(80));
    run.commands.send(Command::Reset).unwrap();
    thread::sleep(Duration::from_millis(40));
    assert_eq!(run.fake.opened("Casque"), opened);
    assert_eq!(run.errors(), 1, "once");
    lock(&run.fake.0).panics = false;
    run.configure(config);
    run.wait("open again", |r| r.running()[MONITOR]);
    assert_eq!(run.errors(), 1);
}

#[test]
fn an_output_that_refuses_to_open_is_tried_again_until_it_does() {
    let (stage, config) = with_a_cable();
    let run = Running::start(Stage {
        refused: named(&["Casque"]),
        ..stage
    });
    run.configure(config);
    run.wait("three tries", |r| r.fake.opened("Casque") >= 3);
    assert_eq!(run.errors(), 1, "said once, not at every try");
    assert!(!run.running()[MONITOR]);
    assert_eq!(run.fake.opened("Câble"), 1, "the others are left alone");
    lock(&run.fake.0).refused.clear();
    run.wait("open at last", |r| r.running()[MONITOR]);
    let opened = run.fake.opened("Casque");
    thread::sleep(Duration::from_millis(60));
    assert_eq!(run.fake.opened("Casque"), opened, "and left open");
}

#[test]
fn an_added_microphone_that_fails_leaves_the_others_open() {
    let (stage, config) = with_a_cable();
    let run = Running::start(stage);
    run.configure(config);
    run.wait("open", |r| r.fake.opened("Invité") == 1);
    run.sh.failed[FIRST_EXTRA].store(true, Ordering::Relaxed);
    run.wait("open again", |r| r.fake.opened("Scène") == 2);
    assert_eq!(run.fake.opened("Principal"), 1, "your voice is not cut");
    assert_eq!(run.fake.opened("Invité"), 1);
    assert_eq!(run.errors(), 0);
}

#[test]
fn the_devices_are_not_listed_at_every_tick_when_windows_tells() {
    let (stage, config) = with_a_cable();
    let run = Running::start(stage);
    run.configure(config);
    run.wait("listed", |r| lock(&r.fake.0).looks > 0);
    thread::sleep(Duration::from_millis(80));
    assert_eq!(lock(&run.fake.0).looks, 1);
}

#[test]
fn a_stream_that_keeps_failing_is_tried_less_and_less_often() {
    let mut slot = Slot::<u8>::default();
    let mut now = Instant::now();
    let mut waits = Vec::new();
    for _ in 0..8 {
        slot.bring(Some(1), now, PACE, |_| {}, |_| Ok(Box::new(())))
            .unwrap();
        slot.failed(now, PACE, |_| {});
        waits.push(slot.again.unwrap().duration_since(now).as_secs());
        now = slot.again.unwrap();
    }
    assert_eq!(waits, [2, 4, 8, 16, 32, 64, 64, 64]);
    // One that ran for a while is opened again at once.
    slot.bring(Some(1), now, PACE, |_| {}, |_| Ok(Box::new(())))
        .unwrap();
    now += Duration::from_secs(60);
    slot.failed(now, PACE, |_| {});
    assert!(slot.due(now));
}

// ---------- Decoding cache ----------

/// A cache entry whose decoding is over: `bytes` of PCM, or a failure.
fn finish(cache: &mut Cache, path: &str, result: Result<usize, &str>) {
    let load = cache.get(path);
    let result = result
        .map(|bytes| Arc::new(Pcm::new(&vec![0.1; bytes / 2], 1.0)))
        .map_err(String::from);
    load.tell(Progress::Over(result));
}

fn kept(cache: &Cache) -> Vec<&str> {
    let mut paths: Vec<&str> = cache.entries.keys().map(String::as_str).collect();
    paths.sort_unstable();
    paths
}

#[test]
fn a_failed_decode_leaves_the_cache_so_that_the_next_try_decodes_again() {
    let mut cache = Cache::default();
    finish(&mut cache, "broken.mp3", Err("damaged"));
    finish(&mut cache, "fine.mp3", Ok(2000));
    cache.settle(usize::MAX);
    assert_eq!(kept(&cache), ["fine.mp3"]);
    assert!(
        cache.get("broken.mp3").idle(),
        "a fresh cell to decode into"
    );
}

#[test]
fn a_sound_still_being_decoded_is_never_evicted() {
    let mut cache = Cache::default();
    let pending = cache.get("pending.mp3"); // the decoder holds this cell, nothing in it yet
    finish(&mut cache, "done.mp3", Ok(2000));
    cache.settle(0);
    assert_eq!(
        kept(&cache),
        ["pending.mp3"],
        "only the finished sound goes"
    );
    assert!(pending.idle());
}

#[test]
fn the_least_recently_used_sound_goes_first_whatever_the_order_of_arrival() {
    let mut cache = Cache::default();
    for path in ["a.mp3", "b.mp3", "c.mp3"] {
        finish(&mut cache, path, Ok(2000));
    }
    cache.get("a.mp3"); // played again: now the newest, b is the oldest
    cache.settle(4000);
    assert_eq!(kept(&cache), ["a.mp3", "c.mp3"]);
    // One more is too many: c is the next oldest, then the total fits.
    cache.settle(3000);
    assert_eq!(kept(&cache), ["a.mp3"]);
}

#[test]
fn a_cache_at_its_limit_keeps_everything() {
    let mut cache = Cache::default();
    for path in ["a.mp3", "b.mp3"] {
        finish(&mut cache, path, Ok(2000));
    }
    cache.settle(4000);
    assert_eq!(kept(&cache), ["a.mp3", "b.mp3"]);
    cache.settle(3999);
    assert_eq!(kept(&cache), ["b.mp3"], "a is older");
}

// ---------- Starting a sound ----------

struct Player {
    engine: Arc<Engine>,
    events: Receiver<Event>,
    file: std::path::PathBuf,
}

impl Player {
    fn new(name: &str, seconds: usize) -> Player {
        let (stage, config) = with_a_cable();
        let (tx, events) = mpsc::channel();
        let tx = Mutex::new(tx);
        let fake = Fake(Arc::new(Mutex::new(stage)));
        let engine = Engine::with(
            Arc::new(move |e| {
                let _ = lock(&tx).send(e);
            }),
            move || fake,
        );
        engine.configure(config);
        while !engine.sends(MONITOR) {
            thread::sleep(Duration::from_millis(5));
        }
        let name = format!("bruitage-play-{name}-{}.wav", std::process::id());
        let file = std::env::temp_dir().join(name);
        let player = Player {
            engine,
            events,
            file,
        };
        player.write(seconds, 0.3);
        player
    }

    fn write(&self, seconds: usize, value: f32) {
        let sound = vec![value; seconds * 2 * RATE as usize];
        std::fs::write(&self.file, decode::wav(&sound)).unwrap();
    }

    fn path(&self) -> String {
        self.file.to_string_lossy().into_owned()
    }

    fn play(&self) {
        self.engine.play(PlayRequest {
            sound_id: "s".into(),
            path: self.path(),
            title: "t".into(),
            volume: 1.0,
            rate: 1.0,
            local: false,
            start: 0.0,
            end: None,
            fade_in: 0.0,
            fade_out: 0.0,
        });
    }

    fn next(&self) -> Event {
        loop {
            match self.events.recv_timeout(Duration::from_secs(20)) {
                Ok(Event::Changed) => {}
                Ok(event) => return event,
                Err(e) => panic!("no event: {e}"),
            }
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.engine.shutdown();
        let _ = std::fs::remove_file(&self.file);
    }
}

#[test]
fn a_second_press_while_the_sound_is_read_sees_the_first() {
    use crate::model::{Mode, plan_play};
    let press = |player: &Player, mode| {
        let ids: Vec<u64> = player.engine.active().iter().map(|a| a.id).collect();
        let (stop, play) = plan_play(mode, &ids, &ids, false);
        stop.into_iter().for_each(|id| player.engine.stop(id));
        if play {
            player.play();
        }
    };
    let player = Player::new("twice", 60);
    press(&player, Mode::Restart);
    press(&player, Mode::Restart);
    assert_eq!(player.engine.active().len(), 1);
    assert!(matches!(player.next(), Event::Started { .. }));
    thread::sleep(Duration::from_millis(100));
    assert_eq!(player.engine.voices().len(), 1);
    player.engine.stop_all();
    player.engine.forget(&player.path());
    press(&player, Mode::Toggle);
    press(&player, Mode::Toggle);
    assert!(player.engine.active().is_empty(), "started, then stopped");
}

#[test]
fn a_long_sound_starts_first_and_gives_its_length_after() {
    let player = Player::new("long", 120);
    player.play();
    let Event::Started { duration, .. } = player.next() else {
        panic!("it starts first");
    };
    if duration.is_none() {
        let Event::Length { duration, .. } = player.next() else {
            panic!("then its length");
        };
        assert_eq!(duration, 120.0);
    }
    assert_eq!(player.engine.voices()[0].duration, 120.0);
}

#[test]
fn a_file_that_changed_is_read_again() {
    let player = Player::new("changed", 1);
    let path = player.path();
    let length = |p: &Player| {
        let load = lock(&p.engine.cache).get(&path);
        load.run(&path).unwrap().duration()
    };
    player.engine.refresh(&path);
    assert_eq!(length(&player), 1.0);
    player.write(2, 0.3);
    player.engine.refresh(&path);
    assert_eq!(length(&player), 2.0);
    std::fs::remove_file(&player.file).unwrap();
    player.engine.refresh(&path);
    assert_eq!(length(&player), 2.0, "gone for now: what was read stays");
}

#[test]
fn the_sound_about_to_be_played_goes_before_the_others() {
    let queue = Queue::default();
    for path in ["a", "b", "c", "b"] {
        queue.push(path, false);
    }
    queue.push("c", true);
    let order: Vec<String> = (0..3).filter_map(|_| queue.next()).collect();
    assert_eq!(order, ["c", "a", "b"]);
    queue.close();
    assert_eq!(queue.next(), None);
}

#[test]
fn a_sound_that_cannot_start_says_why() {
    let player = Player::new("mute", 1);
    lock(&player.engine.shared.mixer).running = [false; BUSES];
    player.play();
    assert!(matches!(player.next(), Event::Error(e) if e.contains("aucune sortie")));
    std::fs::write(&player.file, b"not a sound").unwrap();
    player.engine.forget(&player.path());
    player.play();
    assert!(matches!(player.next(), Event::Error(_)));
    assert!(player.engine.active().is_empty());
}

#[test]
fn a_captured_application_keeps_its_two_sides() {
    let sh = Shared::new(Arc::new(|_| {}));
    quiet_mixer(&sh, [true; BUSES]);
    sh.app.reset(true);
    let mut capture = app_input(&sh);
    let mut theirs = BusDsp::new(CABLE, RATE, &sh, false);
    let mut out = vec![0f32; 960];
    for _ in 0..30 {
        capture(&[0.3, 0.1].repeat(480));
        theirs.render(&mut out, 2);
    }
    assert!((out[958] - 0.3).abs() < 1e-3, "left: {}", out[958]);
    assert!((out[959] - 0.1).abs() < 1e-3, "right: {}", out[959]);
    let level = (0.05f32).sqrt();
    assert!((sh.app_level.peek() - level).abs() < 1e-3);
}
