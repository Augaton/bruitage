// The audio thread: it keeps the outputs and the microphones open as the configuration asks, and
// reopens them when a device comes or goes. What it needs of Windows is behind `System`.

use std::any::Any;

use super::*;

#[derive(Clone, Default, PartialEq)]
pub(super) struct Lists {
    pub(super) outputs: Vec<String>,
    pub(super) inputs: Vec<String>,
    pub(super) default_out: String,
    pub(super) default_in: String,
    pub(super) cables_in: Vec<String>, // the capture sides of virtual cables, kept out of `inputs`
}

#[derive(Clone, PartialEq, Debug)]
pub(super) enum CableTarget {
    Filter,
    Device(String),
}

/// An open stream, held for as long as it runs: dropping it stops it.
pub(super) type Held = Box<dyn Any>;
/// A microphone to open, and its noise reduction.
pub(super) type Input = (String, Option<u8>);

pub(super) trait System {
    fn lists(&mut self) -> Lists;
    /// Raises `moved` when a device comes or goes. False when Windows will not tell.
    fn watch(&mut self, moved: &Arc<AtomicBool>) -> bool;
    fn output(&mut self, name: &str, bus: usize, sh: &Shared) -> Result<Held, String>;
    fn filter(&mut self, sh: &Shared) -> Held;
    fn input(&mut self, input: &Input, at: usize, sh: &Shared) -> Result<Held, String>;
    /// The process to capture for this application, 0 if there is none.
    fn process(&mut self, exe: &str, held: u32) -> u32;
    fn capture(&mut self, pid: u32, sh: &Shared) -> Result<Held, String>;
}

/// How often the audio thread looks at what may have changed.
#[derive(Clone, Copy)]
pub(super) struct Pace {
    pub(super) tick: Duration, // the streams that failed, the retries that are due
    pub(super) look: Duration, // the application captured, the devices if Windows says nothing
    pub(super) watched: Duration, // the devices when Windows tells: only in case it did not
    pub(super) retry: Duration, // before a first new try, then twice as long each time
}

pub(super) const PACE: Pace = Pace {
    tick: Duration::from_millis(500),
    look: Duration::from_secs(2),
    watched: Duration::from_secs(30),
    retry: Duration::from_secs(2),
};
const RETRIES_LONGER: u32 = 5;
const STEADY: u32 = 5;

pub(super) struct Slot<K> {
    wanted: Option<K>,
    held: Option<Held>,
    opened: Option<Instant>,
    pub(super) again: Option<Instant>,
    tries: u32,
}

impl<K> Default for Slot<K> {
    fn default() -> Slot<K> {
        Slot {
            wanted: None,
            held: None,
            opened: None,
            again: None,
            tries: 0,
        }
    }
}

impl<K: PartialEq> Slot<K> {
    pub(super) fn due(&self, now: Instant) -> bool {
        self.again.is_some_and(|at| at <= now)
    }

    fn try_later(&mut self, now: Instant, pace: Pace) {
        self.again = Some(now + pace.retry * (1 << self.tries.min(RETRIES_LONGER)));
        self.tries += 1;
    }

    fn close(&mut self, running: impl Fn(bool)) {
        *self = Slot::default();
        running(false);
    }

    pub(super) fn failed(&mut self, now: Instant, pace: Pace, running: impl Fn(bool)) {
        if self.wanted.is_none() {
            return;
        }
        self.held = None;
        running(false);
        let steady = |at: Instant| now.duration_since(at) >= pace.retry * STEADY;
        if self.opened.take().is_some_and(steady) {
            self.tries = 0;
            self.again = Some(now);
        } else {
            self.try_later(now, pace);
        }
    }

    /// Opens what is wanted, unless it is open already or waits for its next try. The error is
    /// given once, not at every try.
    pub(super) fn bring(
        &mut self,
        wanted: Option<K>,
        now: Instant,
        pace: Pace,
        running: impl Fn(bool),
        open: impl FnOnce(&K) -> Result<Held, String>,
    ) -> Result<(), String> {
        let same = self.wanted == wanted;
        if same && !self.due(now) {
            return Ok(());
        }
        if !same {
            self.tries = 0;
        }
        (self.held, self.opened, self.again) = (None, None, None);
        running(false);
        self.wanted = wanted;
        let Some(key) = &self.wanted else {
            return Ok(());
        };
        match open(key) {
            Ok(held) => {
                self.held = Some(held);
                self.opened = Some(now);
                running(true);
                Ok(())
            }
            Err(e) => {
                let first = self.tries == 0;
                self.try_later(now, pace);
                if first { Err(e) } else { Ok(()) }
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Outputs {
    monitor: Slot<String>,
    cable: Slot<CableTarget>,
    added: [Slot<String>; MAX_OUTPUTS],
    mic: Slot<Input>,
    listen: Slot<String>, // the device recorded back
    extras: [Slot<Input>; MAX_EXTRA_MICS],
    app: Slot<(String, u32)>, // exe, process id
}

impl Outputs {
    /// When each stream that did not open is tried again.
    fn retries(&mut self) -> impl Iterator<Item = &mut Instant> {
        [
            &mut self.monitor.again,
            &mut self.cable.again,
            &mut self.mic.again,
            &mut self.listen.again,
            &mut self.app.again,
        ]
        .into_iter()
        .chain(self.added.iter_mut().map(|s| &mut s.again))
        .chain(self.extras.iter_mut().map(|s| &mut s.again))
        .flatten()
    }

    fn due(&mut self, now: Instant) -> bool {
        self.retries().any(|at| *at <= now)
    }

    fn failed(&mut self, at: usize, now: Instant, pace: Pace, sh: &Shared) {
        match at {
            MONITOR => self.monitor.failed(now, pace, sh.bus(at)),
            CABLE => self.cable.failed(now, pace, sh.bus(at)),
            FIRST_ADDED..BUSES => self.added[at - FIRST_ADDED].failed(now, pace, sh.bus(at)),
            MIC => self.mic.failed(now, pace, sh.source(at)),
            LISTEN => self.listen.failed(now, pace, sh.source(at)),
            APP => self.app.failed(now, pace, sh.source(at)),
            _ => self.extras[at - FIRST_EXTRA].failed(now, pace, sh.source(at)),
        }
    }

    fn filter_mode(&self) -> bool {
        self.cable.wanted == Some(CableTarget::Filter)
    }

    /// The main microphone, when this app captures it (a virtual cable, voice mixed in).
    fn main_mic(&self) -> Option<&str> {
        self.mic.wanted.as_ref().map(|(name, _)| name.as_str())
    }
}

impl Shared {
    fn bus(&self, bus: usize) -> impl Fn(bool) {
        move |on| self.set_running(bus, on)
    }

    fn source(&self, at: usize) -> impl Fn(bool) {
        move |on| {
            self.fan(at).reset(on);
            // Never two applications in the same clip, and nothing held once it stops.
            if at == APP && !on {
                *lock(&self.history) = VecDeque::new();
            }
        }
    }

    pub(super) fn fan(&self, at: usize) -> &Arc<Fan> {
        match at {
            MIC => &self.mic,
            LISTEN => &self.listen,
            APP => &self.app,
            _ => &self.extras[at - FIRST_EXTRA],
        }
    }
}

/// The application asked for and its process, None while it does not run.
fn app_process(
    system: &mut impl System,
    config: &AudioConfig,
    held: Option<&(String, u32)>,
) -> Option<(String, u32)> {
    let exe = config.app.as_ref()?;
    let held = held.filter(|(e, _)| e == exe).map_or(0, |(_, pid)| *pid);
    let pid = system.process(exe, held);
    (pid != 0).then(|| (exe.clone(), pid))
}

/// What the audio thread does until it is told to quit: wait for a command, or a tick, and bring
/// the open streams to what the configuration asks.
///
/// A panic in a driver would end the thread, close every stream and say nothing. It closes the
/// streams instead, says so once, and waits: nothing is tried again, neither by a tick nor by
/// a device that comes or goes, until the next configuration.
pub(super) fn control(rx: &Receiver<Command>, sh: &Shared, system: &mut impl System, pace: Pace) {
    let mut out = Outputs::default();
    let mut config: Option<AudioConfig> = None;
    let mut known = Lists::default();
    let moved = Arc::new(AtomicBool::new(false));
    let mut watched = false;
    let (mut listed, mut app_seen) = (None::<Instant>, Instant::now());
    let mut broken = false;
    loop {
        let command = rx.recv_timeout(pace.tick);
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
            let mut asked = true;
            match command {
                Ok(Command::Configure(c)) => config = Some(*c),
                Ok(Command::Reset) => {
                    out = Outputs::default();
                    for bus in 0..BUSES {
                        sh.set_running(bus, false);
                    }
                    listed = None;
                }
                Ok(Command::Quit) | Err(RecvTimeoutError::Disconnected) => return true,
                Err(RecvTimeoutError::Timeout) => asked = false,
            }
            let now = Instant::now();
            let mut failed = false;
            for (at, flag) in sh.failed.iter().enumerate() {
                if flag.swap(false, Ordering::Relaxed) {
                    crate::journal::note(format!("flux {at} perdu"));
                    out.failed(at, now, pace, sh);
                    failed = true;
                }
            }
            if listed.is_none() {
                watched = system.watch(&moved);
            }
            let every = if watched { pace.watched } else { pace.look };
            let old = listed.is_none_or(|at| now.duration_since(at) >= every);
            let mut changed = false;
            if moved.swap(false, Ordering::Relaxed) || asked || failed || old {
                let lists = system.lists();
                listed = Some(now);
                changed = lists != known;
                if changed {
                    crate::journal::note(format!(
                        "appareils : {} sorties, {} micros",
                        lists.outputs.len(),
                        lists.inputs.len()
                    ));
                }
                known = lists;
            }
            // The application closed, or was started again.
            let mut app_moved = false;
            if let Some(c) = config.as_ref().filter(|c| c.app.is_some())
                && now.duration_since(app_seen) >= pace.look
                && sends_to_a_running_output(sh, c.routes.app)
            {
                app_seen = now;
                app_moved = app_process(system, c, out.app.wanted.as_ref()) != out.app.wanted;
            }
            if asked || changed {
                out.retries().for_each(|at| *at = now);
            }
            if !(asked || failed || changed || app_moved || out.due(now)) {
                return false;
            }
            if let Some(c) = &config {
                apply(system, c, &known, &mut out, sh, now, pace);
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
        mic: out.mic.held.is_some(),
        app: out.app.held.is_some(),
        extra_choices: config.map_or_else(Vec::new, |c| {
            extra_candidates(c, known, out.filter_mode(), out.main_mic())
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
    cable: Option<&CableTarget>,
) -> [Option<String>; MAX_OUTPUTS] {
    let mut used = vec![monitor.to_string()];
    if let Some(CableTarget::Device(name)) = cable {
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

fn apply(
    system: &mut impl System,
    c: &AudioConfig,
    l: &Lists,
    out: &mut Outputs,
    sh: &Shared,
    now: Instant,
    pace: Pace,
) {
    let tell = |result: Result<(), String>, what: &str| {
        if let Err(e) = result {
            sh.error(format!("{what} : {e}"));
        }
    };
    // Monitor: the saved device, else the Windows default.
    let monitor = resolve_device(&l.outputs, &c.monitor)
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| l.default_out.clone());
    let opened = out
        .monitor
        .bring(Some(monitor.clone()), now, pace, sh.bus(MONITOR), |n| {
            system.output(n, MONITOR, sh)
        });
    tell(opened, "Sortie casque inaccessible");

    let cable = match &c.cable {
        Cable::Filter => Some(CableTarget::Filter),
        Cable::Device(d) => resolve_device(&l.outputs, d)
            .filter(|n| !n.is_empty())
            .map(CableTarget::Device),
        Cable::Off | Cable::Unset => None,
    };
    if out.cable.wanted != cable {
        out.mic.close(sh.source(MIC));
    }
    let opened = out.cable.bring(
        cable.clone(),
        now,
        pace,
        sh.bus(CABLE),
        |target| match target {
            CableTarget::Filter => Ok(system.filter(sh)),
            CableTarget::Device(name) => system.output(name, CABLE, sh),
        },
    );
    tell(opened, "Envoi aux autres impossible");

    // The outputs added beside them: a stream, speakers.
    let added = added_outputs(c, l, &monitor, cable.as_ref());
    for (i, (slot, name)) in out.added.iter_mut().zip(added).enumerate() {
        let bus = FIRST_ADDED + i;
        let opened = slot.bring(name, now, pace, sh.bus(bus), |n| system.output(n, bus, sh));
        tell(opened, &format!("Sortie {} inaccessible", i + 3));
    }

    // What is captured is opened only while it goes to an output that runs, so that Windows does
    // not show the microphone in use for nothing.
    let goes = |sends: Sends| sends_to_a_running_output(sh, sends);

    // Your voice joins the sounds. With the filter it already is the real microphone: capturing
    // it would loop the sounds.
    let mic = (c.mic_enabled && !out.filter_mode() && goes(c.routes.voice)).then(|| {
        let name = resolve_device(&l.inputs, &c.mic)
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| l.default_in.clone());
        (name, c.noise_suppression)
    });
    let opened = out
        .mic
        .bring(mic, now, pace, sh.source(MIC), |i| system.input(i, MIC, sh));
    tell(opened, "Micro inaccessible");

    // Other microphones, mixed in beside it, as long as there is somewhere to send them.
    let wanted = extra_inputs(c, l, out.filter_mode(), out.main_mic());
    for (i, (slot, input)) in out.extras.iter_mut().zip(wanted).enumerate() {
        let input = input.filter(|_| goes(c.routes.extras[i]));
        let what = input
            .as_ref()
            .map_or_else(String::new, |(n, _)| format!("Micro « {n} » inaccessible"));
        let at = FIRST_EXTRA + i;
        let opened = slot.bring(input, now, pace, sh.source(at), |i| system.input(i, at, sh));
        tell(opened, &what);
    }

    // What the others receive is what an application recording the microphone gets: with the
    // filter that microphone, with a virtual cable its other end.
    let listen = out
        .cable
        .wanted
        .as_ref()
        .filter(|_| c.listen && out.cable.held.is_some())
        .map(|target| match target {
            CableTarget::Filter => filtered_mic(&c.filtered, l),
            CableTarget::Device(name) => other_end(name, &l.cables_in),
        })
        .filter(|name| !name.is_empty());
    let opened = out
        .listen
        .bring(listen, now, pace, sh.source(LISTEN), |name| {
            system.input(&(name.clone(), None), LISTEN, sh)
        });
    tell(opened, "Impossible de t’écouter");

    // Only while it has somewhere to go.
    let app = goes(c.routes.app)
        .then(|| app_process(system, c, out.app.wanted.as_ref()))
        .flatten();
    let what = app.as_ref().map_or_else(String::new, |(exe, _)| {
        format!("Impossible de capter le son de {}", app_label(exe))
    });
    let opened = out.app.bring(app, now, pace, sh.source(APP), |(_, pid)| {
        system.capture(*pid, sh)
    });
    tell(opened, &what);
}

/// What the capture of an application hands its sound to, 48 kHz stereo.
pub(super) fn app_input(sh: &Shared) -> impl FnMut(&[f32]) + Send + 'static {
    let fan = sh.app.clone();
    let history = sh.history.clone();
    let mut last = Instant::now();
    move |data: &[f32]| {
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
        fan.push_stereo(data);
    }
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
