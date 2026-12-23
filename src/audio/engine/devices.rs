// The audio thread: it keeps the outputs and the microphones open as the configuration asks, and
// reopens them when a device comes or goes.

use super::*;

#[derive(Clone, Default, PartialEq)]
pub(super) struct Lists {
    pub(super) outputs: Vec<String>,
    pub(super) inputs: Vec<String>,
    pub(super) default_out: String,
    pub(super) default_in: String,
    pub(super) cables_in: Vec<String>, // the capture sides of virtual cables, kept out of `inputs`
}

fn device_name(d: &cpal::Device) -> Option<String> {
    d.description().ok().map(|x| x.name().to_string())
}

fn device_lists(host: &cpal::Host) -> Lists {
    let names = |devices: Option<Vec<cpal::Device>>| {
        devices
            .unwrap_or_default()
            .iter()
            .filter_map(device_name)
            .collect::<Vec<_>>()
    };
    let (cables_in, inputs) = names(host.input_devices().ok().map(Iterator::collect))
        .into_iter()
        .partition(|n| is_cable_capture(n));
    Lists {
        outputs: names(host.output_devices().ok().map(Iterator::collect)),
        inputs,
        cables_in,
        default_out: host
            .default_output_device()
            .as_ref()
            .and_then(device_name)
            .unwrap_or_default(),
        default_in: host
            .default_input_device()
            .as_ref()
            .and_then(device_name)
            .unwrap_or_default(),
    }
}

#[derive(Clone, PartialEq, Debug)]
pub(super) enum CableTarget {
    Off,
    Filter,
    Device(String),
}

// Held for as long as the cable output runs: dropping it stops it.
#[allow(dead_code)]
enum CableOut {
    Stream(cpal::Stream),
    Filter(FilterFeed),
}

#[derive(Default)]
pub(super) struct Outputs {
    monitor: Option<String>, // device asked for, open or not
    monitor_stream: Option<cpal::Stream>,
    cable: Option<CableTarget>,
    cable_out: Option<CableOut>,
    added: [Option<String>; MAX_OUTPUTS], // the outputs added beside them: device asked for
    added_streams: [Option<cpal::Stream>; MAX_OUTPUTS],
    mic: Option<(String, Option<u8>)>, // device, noise suppression
    listen: Option<String>,            // the device recorded back
    listen_stream: Option<cpal::Stream>,
    mic_stream: Option<cpal::Stream>,
    extras: [Option<(String, Option<u8>)>; MAX_EXTRA_MICS], // opened beside it, and their noise reduction
    extra_streams: [Option<cpal::Stream>; MAX_EXTRA_MICS],
    app: Option<(String, u32)>, // exe, process id (0: not running), captured or not
    app_capture: Option<loopback::Capture>,
}

/// The running process of the application asked for, 0 if there is none. The one already held
/// is kept as long as it runs.
fn app_process(
    config: Option<&AudioConfig>,
    held: Option<&(String, u32)>,
) -> Option<(String, u32)> {
    let exe = config?.app.as_ref()?;
    if let Some((e, pid)) = held
        && e == exe
        && *pid != 0
        && loopback::is_running(exe, *pid)
    {
        return Some((exe.clone(), *pid));
    }
    // Not before it plays: of two copies of a program, the silent one would be kept. Never the
    // one that started this app: its tree holds this app's own sound.
    let pid = loopback::playing(&loopback::list(), exe).unwrap_or(0);
    Some((exe.clone(), pid))
}

pub(super) fn run(rx: Receiver<Command>, sh: Shared) {
    let host = cpal::default_host();
    control(
        &rx,
        &sh,
        POLL,
        || device_lists(&host),
        |c, lists, out| apply(&host, c, lists, out, &sh),
    );
}

/// What the audio thread does until it is told to quit: wait for a command, or `poll` long, and
/// bring the open streams to what the configuration asks. `lists_now` reads the devices and
/// `open` opens the streams: the two things that reach into the drivers.
///
/// A panic in either would end the thread, close every stream and say nothing. It closes the
/// streams instead, says so once, and waits: nothing is tried again, neither by the poll nor by
/// a device that comes or goes, until the next configuration.
pub(super) fn control(
    rx: &Receiver<Command>,
    sh: &Shared,
    poll: Duration,
    mut lists_now: impl FnMut() -> Lists,
    mut open: impl FnMut(&AudioConfig, &Lists, &mut Outputs),
) {
    let mut out = Outputs::default();
    let mut config: Option<AudioConfig> = None;
    let mut known = Lists::default();
    let mut broken = false;
    loop {
        let command = rx.recv_timeout(poll);
        if broken && !matches!(command, Ok(Command::Configure(_))) {
            if matches!(
                command,
                Ok(Command::Quit) | Err(RecvTimeoutError::Disconnected)
            ) {
                break;
            }
            continue;
        }
        broken = false;
        let quit = catch_unwind(AssertUnwindSafe(|| {
            let lists = lists_now();
            match command {
                Ok(Command::Configure(c)) => config = Some(*c),
                Ok(Command::Reset) => {
                    out = Outputs::default();
                    for bus in 0..BUSES {
                        sh.set_running(bus, false);
                    }
                }
                Ok(Command::Quit) | Err(RecvTimeoutError::Disconnected) => return true,
                Err(RecvTimeoutError::Timeout) => {
                    // A stream that failed (device unplugged...) is rebuilt; so is anything whose
                    // device came, went, or became the Windows default.
                    let failed: Vec<bool> = sh
                        .failed
                        .iter()
                        .map(|f| f.swap(false, Ordering::Relaxed))
                        .collect();
                    if failed[MONITOR] {
                        out.monitor = None;
                    }
                    if failed[CABLE] {
                        out.cable = None;
                    }
                    for (i, added) in out.added.iter_mut().enumerate() {
                        if failed[FIRST_ADDED + i] {
                            *added = None;
                        }
                    }
                    if failed[MIC_FAILED] {
                        out.listen = None;
                        out.mic = None;
                        out.extras = Default::default();
                        out.extra_streams = Default::default();
                        sh.extras.iter().for_each(|p| p.reset(false));
                    }
                    if failed[APP_FAILED] {
                        out.app = None;
                    }
                    // The application closed, or was started again.
                    let app_moved = config.as_ref().is_some_and(|c| {
                        c.app.is_some() && sends_to_a_running_output(sh, c.routes.app)
                    }) && app_process(config.as_ref(), out.app.as_ref()) != out.app;
                    if lists == known && !failed.contains(&true) && !app_moved {
                        return false;
                    }
                }
            }
            known = lists;
            if let Some(c) = &config {
                open(c, &known, &mut out);
            }
            publish_status(sh, &known, &out, config.as_ref());
            false
        }));
        match quit {
            Ok(true) => break,
            Ok(false) => {}
            Err(_) => {
                out = Outputs::default();
                for bus in 0..BUSES {
                    sh.set_running(bus, false);
                }
                broken = true;
                publish_status(sh, &known, &out, None);
                sh.error(
                    "Le moteur audio a rencontré une erreur : les sorties et les micros sont fermés. Change un réglage audio pour les rouvrir, ou relance Bruitage."
                        .into(),
                );
            }
        }
    }
    drop(out);
    for bus in 0..BUSES {
        sh.set_running(bus, false);
    }
}

/// What the window reads about the devices and the streams, and the news that it changed.
/// Without a configuration, there is no microphone to offer.
fn publish_status(sh: &Shared, known: &Lists, out: &Outputs, config: Option<&AudioConfig>) {
    let status = Status {
        outputs: known.outputs.clone(),
        default_output: known.default_out.clone(),
        inputs: known.inputs.clone(),
        running: [false; BUSES],
        mic: out.mic_stream.is_some(),
        app: out.app_capture.is_some(),
        extra_choices: config.map_or_else(Vec::new, |c| {
            extra_candidates(c, known, filter_mode(out), main_mic(out))
        }),
    };
    *lock(&sh.status) = status;
    (sh.events)(Event::Changed);
}

/// Whether a source sent to `sends` reaches an output that is open now.
pub(super) fn sends_to_a_running_output(sh: &Shared, sends: Sends) -> bool {
    let running = lock(&sh.mixer).running;
    (0..BUSES).any(|bus| sends.has(bus) && running[bus])
}

/// The outputs to add beside the headphones and the others: those chosen and available, each
/// once and never one already used (the same device twice would play everything twice).
pub(super) fn added_outputs(
    c: &AudioConfig,
    l: &Lists,
    monitor: &str,
    cable: &CableTarget,
) -> [Option<String>; MAX_OUTPUTS] {
    let mut used = vec![monitor.to_string()];
    if let CableTarget::Device(name) = cable {
        used.push(name.clone());
    }
    let mut outputs: [Option<String>; MAX_OUTPUTS] = Default::default();
    for (slot, device) in outputs.iter_mut().zip(&c.outputs) {
        let Some(name) = device
            .as_ref()
            .and_then(|d| resolve_device(&l.outputs, d))
            .filter(|n| !n.is_empty() && !used.contains(n))
        else {
            continue;
        };
        used.push(name.clone());
        *slot = Some(name);
    }
    outputs
}

fn apply(host: &cpal::Host, c: &AudioConfig, l: &Lists, out: &mut Outputs, sh: &Shared) {
    // Monitor: the saved device, else the Windows default.
    let monitor = resolve_device(&l.outputs, &c.monitor)
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| l.default_out.clone());
    if out.monitor.as_ref() != Some(&monitor) {
        out.monitor_stream = None;
        sh.set_running(MONITOR, false);
        match open_output(host, &monitor, MONITOR, sh) {
            Ok(s) => {
                out.monitor_stream = Some(s);
                sh.set_running(MONITOR, true);
            }
            Err(e) => sh.error(format!("Sortie casque inaccessible : {e}")),
        }
        out.monitor = Some(monitor.clone());
    }

    let cable = match &c.cable {
        Cable::Filter => CableTarget::Filter,
        Cable::Device(d) => resolve_device(&l.outputs, d)
            .filter(|n| !n.is_empty())
            .map_or(CableTarget::Off, CableTarget::Device),
        Cable::Off | Cable::Unset => CableTarget::Off,
    };
    if out.cable.as_ref() != Some(&cable) {
        out.mic_stream = None;
        out.mic = None;
        out.cable_out = None;
        sh.set_running(CABLE, false);
        match &cable {
            CableTarget::Off => {}
            CableTarget::Filter => {
                out.cable_out = Some(CableOut::Filter(FilterFeed::start(sh)));
                sh.set_running(CABLE, true);
            }
            CableTarget::Device(name) => match open_output(host, name, CABLE, sh) {
                Ok(s) => {
                    out.cable_out = Some(CableOut::Stream(s));
                    sh.set_running(CABLE, true);
                }
                Err(e) => sh.error(format!("Envoi aux autres impossible : {e}")),
            },
        }
        out.cable = Some(cable.clone());
    }

    // The outputs added beside them: a stream, speakers.
    let added = added_outputs(c, l, &monitor, &cable);
    for (i, name) in added.into_iter().enumerate() {
        if out.added[i] == name {
            continue;
        }
        let bus = FIRST_ADDED + i;
        out.added_streams[i] = None;
        sh.set_running(bus, false);
        if let Some(n) = &name {
            match open_output(host, n, bus, sh) {
                Ok(s) => {
                    out.added_streams[i] = Some(s);
                    sh.set_running(bus, true);
                }
                Err(e) => sh.error(format!("Sortie {} inaccessible : {e}", i + 3)),
            }
        }
        out.added[i] = name;
    }

    // What is captured is opened only while it goes to an output that runs, so that Windows does
    // not show the microphone in use for nothing.
    let goes = |sends: Sends| sends_to_a_running_output(sh, sends);

    // Your voice joins the sounds. With the filter it already is the real microphone: capturing
    // it would loop the sounds.
    let mic = (c.mic_enabled && !filter_mode(out) && goes(c.routes.voice)).then(|| {
        let name = resolve_device(&l.inputs, &c.mic)
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| l.default_in.clone());
        (name, c.noise_suppression)
    });
    if out.mic != mic {
        out.mic_stream = None;
        sh.mic.reset(false);
        if let Some((name, ns)) = &mic {
            match open_mic(host, name, *ns, &sh.mic, sh) {
                Ok(s) => {
                    out.mic_stream = Some(s);
                    sh.mic.reset(true);
                }
                Err(e) => sh.error(format!("Micro inaccessible : {e}")),
            }
        }
        out.mic = mic;
    }

    // Other microphones, mixed in beside it, as long as there is somewhere to send them.
    let mut wanted = extra_inputs(c, l, filter_mode(out), main_mic(out));
    for (input, sends) in wanted.iter_mut().zip(c.routes.extras) {
        if !goes(sends) {
            *input = None;
        }
    }
    for (i, input) in wanted.into_iter().enumerate() {
        if out.extras[i] == input {
            continue;
        }
        out.extra_streams[i] = None;
        sh.extras[i].reset(false);
        if let Some((n, noise)) = &input {
            match open_mic(host, n, *noise, &sh.extras[i], sh) {
                Ok(s) => {
                    out.extra_streams[i] = Some(s);
                    sh.extras[i].reset(true);
                }
                Err(e) => sh.error(format!("Micro « {n} » inaccessible : {e}")),
            }
        }
        out.extras[i] = input;
    }

    // What the others receive is what an application recording the microphone gets: with the
    // filter that microphone, with a virtual cable its other end.
    let listen = c
        .listen
        .then(|| match (&out.cable_out, &out.cable) {
            (Some(CableOut::Filter(_)), _) => Some(filtered_mic(&c.filtered, l)),
            (Some(CableOut::Stream(_)), Some(CableTarget::Device(name))) => {
                Some(other_end(name, &l.cables_in))
            }
            _ => None,
        })
        .flatten()
        .filter(|name| !name.is_empty());
    if out.listen != listen {
        out.listen_stream = None;
        sh.listen.reset(false);
        if let Some(name) = &listen {
            match open_mic(host, name, None, &sh.listen, sh) {
                Ok(s) => {
                    out.listen_stream = Some(s);
                    sh.listen.reset(true);
                }
                Err(e) => sh.error(format!("Impossible de t’écouter : {e}")),
            }
        }
        out.listen = listen;
    }

    // Only while it has somewhere to go.
    let app = app_process(Some(c), out.app.as_ref()).filter(|_| goes(c.routes.app));
    if out.app != app {
        out.app_capture = None;
        sh.app.reset(false);
        // Never two applications in the same clip, and nothing held once it stops.
        *lock(&sh.history) = VecDeque::new();
        if let Some((exe, pid)) = app.as_ref().filter(|(_, pid)| *pid != 0) {
            // Already 48 kHz stereo: only the mixing down of MicInput is used.
            let mut input = MicInput::new(RATE, 2, None, sh.app.clone());
            let history = sh.history.clone();
            let mut last = Instant::now();
            let push = move |data: &[f32]| {
                let now = Instant::now();
                {
                    let mut h = lock(&history);
                    let silence = silence_in(now - last, data.len());
                    if silence > 0 && !h.is_empty() {
                        remember(&mut h, &vec![0.0; silence], HISTORY);
                    }
                    remember(&mut h, data, HISTORY);
                }
                last = now;
                input.push(data);
            };
            match loopback::start(*pid, push, sh.failed[APP_FAILED].clone()) {
                Ok(capture) => {
                    out.app_capture = Some(capture);
                    sh.app.reset(true);
                }
                Err(e) => sh.error(format!(
                    "Impossible de capter le son de {} : {e}",
                    loopback::label(exe)
                )),
            }
        }
        out.app = app;
    }
}

fn filter_mode(out: &Outputs) -> bool {
    out.cable == Some(CableTarget::Filter)
}

/// The main microphone, when this app captures it (a virtual cable, voice mixed in).
fn main_mic(out: &Outputs) -> Option<&str> {
    out.mic.as_ref().map(|(name, _)| name.as_str())
}

/// The microphones that can be added: not the main one (captured already), and, with the
/// filter, not one that has it: its sound goes through the cable, capturing it would loop.
pub(super) fn extra_candidates(
    c: &AudioConfig,
    l: &Lists,
    filter_mode: bool,
    main: Option<&str>,
) -> Vec<String> {
    l.inputs
        .iter()
        .filter(|n| Some(n.as_str()) != main && !(filter_mode && c.filtered.contains(n)))
        .cloned()
        .collect()
}

/// The added microphones to open, slot by slot, with their noise reduction: those chosen and
/// available, each once.
pub(super) fn extra_inputs(
    c: &AudioConfig,
    l: &Lists,
    filter_mode: bool,
    main: Option<&str>,
) -> [Option<(String, Option<u8>)>; MAX_EXTRA_MICS] {
    let candidates = extra_candidates(c, l, filter_mode, main);
    let mut inputs: [Option<(String, Option<u8>)>; MAX_EXTRA_MICS] = Default::default();
    for (i, extra) in c.extra_mics.iter().take(MAX_EXTRA_MICS).enumerate() {
        let Some(name) = resolve_device(&candidates, &extra.device).filter(|n| !n.is_empty())
        else {
            continue;
        };
        if !inputs.iter().flatten().any(|(n, _)| *n == name) {
            inputs[i] = Some((name, extra.noise));
        }
    }
    inputs
}

/// The microphone to listen back with the filter: Windows' default one if it has the filter,
/// else the first that has it.
fn filtered_mic(filtered: &[String], l: &Lists) -> String {
    if filtered.contains(&l.default_in) {
        return l.default_in.clone();
    }
    filtered
        .iter()
        .find(|n| l.inputs.contains(n))
        .unwrap_or(&l.default_in)
        .clone()
}

/// The capture side of the virtual cable `output`: the one of the same driver, named in the
/// last parentheses ("CABLE Input (VB-Audio Virtual Cable)"), else any.
pub(super) fn other_end(output: &str, captures: &[String]) -> String {
    let driver = output.rfind('(').map_or(output, |i| &output[i..]);
    captures
        .iter()
        .find(|n| n.ends_with(driver))
        .or_else(|| captures.first())
        .cloned()
        .unwrap_or_default()
}

fn find_device(
    devices: Result<impl Iterator<Item = cpal::Device>, cpal::Error>,
    name: &str,
) -> Result<cpal::Device, String> {
    if name.is_empty() {
        return Err("aucun périphérique".into());
    }
    devices
        .map_err(|e| e.to_string())?
        .find(|d| device_name(d).as_deref() == Some(name))
        .ok_or_else(|| format!("« {name} » introuvable"))
}

fn open_output(
    host: &cpal::Host,
    name: &str,
    bus: usize,
    sh: &Shared,
) -> Result<cpal::Stream, String> {
    let device = find_device(host.output_devices(), name)?;
    let make = |config: StreamConfig| {
        let mut dsp = BusDsp::new(bus, config.sample_rate, sh, true);
        let channels = usize::from(config.channels);
        let failed = sh.failed[bus].clone();
        device.build_output_stream::<f32, _, _>(
            config,
            {
                let failed = failed.clone();
                // A panic would silently kill the output: silence instead, and the stream is rebuilt.
                move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                    if catch_unwind(AssertUnwindSafe(|| dsp.render(data, channels))).is_err() {
                        data.fill(0.0);
                        failed.store(true, Ordering::Relaxed);
                    }
                }
            },
            move |err| {
                eprintln!("[audio] sortie {bus} : {err}");
                failed.store(true, Ordering::Relaxed);
            },
            None,
        )
    };
    // Windows converts 48 kHz stereo to whatever the device runs at; the device's own format
    // is the fallback.
    let stream = make(StreamConfig {
        channels: 2,
        sample_rate: RATE,
        buffer_size: BufferSize::Default,
    })
    .or_else(|_| {
        let d = device.default_output_config()?;
        make(StreamConfig {
            channels: d.channels(),
            sample_rate: d.sample_rate(),
            buffer_size: BufferSize::Default,
        })
    })
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}

fn open_mic(
    host: &cpal::Host,
    name: &str,
    noise_suppression: Option<u8>,
    fan: &Arc<Fan>,
    sh: &Shared,
) -> Result<cpal::Stream, String> {
    let device = find_device(host.input_devices(), name)?;
    let config = device.default_input_config().map_err(|e| e.to_string())?;
    let channels = usize::from(config.channels());
    let mut mic = MicInput::new(
        config.sample_rate(),
        channels,
        noise_suppression,
        fan.clone(),
    );
    let failed = sh.failed[MIC_FAILED].clone();
    let on_error = move |err| {
        eprintln!("[audio] micro : {err}");
        failed.store(true, Ordering::Relaxed);
    };
    let stream = match config.sample_format() {
        SampleFormat::F32 => device.build_input_stream::<f32, _, _>(
            config.config(),
            move |data: &[f32], _: &cpal::InputCallbackInfo| {
                let _ = catch_unwind(AssertUnwindSafe(|| mic.push(data)));
            },
            on_error,
            None,
        ),
        SampleFormat::I16 => {
            let mut buf = Vec::new();
            device.build_input_stream::<i16, _, _>(
                config.config(),
                move |data: &[i16], _: &cpal::InputCallbackInfo| {
                    buf.clear();
                    buf.extend(data.iter().map(|&s| f32::from(s) / 32768.0));
                    let _ = catch_unwind(AssertUnwindSafe(|| mic.push(&buf)));
                },
                on_error,
                None,
            )
        }
        other => return Err(format!("format {other:?} non pris en charge")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}
