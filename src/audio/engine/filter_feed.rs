// The feed of the microphone filter: the cable bus rendered on its own clock into the filter's ring.

use super::*;
use crate::audio::ring::{self, Ring};

/// Renders the cable bus at 48 kHz on its own clock and writes it into the filter's ring.
pub(super) struct FilterFeed {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl FilterFeed {
    pub(super) fn start(sh: &Shared) -> FilterFeed {
        let stop = Arc::new(AtomicBool::new(false));
        let mut dsp = BusDsp::new(CABLE, RATE, sh, false);
        let (live, events, quit) = (sh.filter_live.clone(), sh.events.clone(), stop.clone());
        let mixer = sh.mixer.clone();
        let thread = thread::Builder::new()
            .name("filtre micro".into())
            .spawn(move || {
                crate::winutil::audio_priority();
                let name = ring::ring_name();
                let mut ring: Option<Ring> = None;
                let mut last_open: Option<Instant> = None;
                let mut state = FilterLive::NoMap;
                let start = Instant::now();
                let mut done: u64 = 0; // frames rendered
                let mut block = vec![0f32; FILTER_BLOCK * 2];
                while !quit.load(Ordering::Relaxed) {
                    if ring.is_none()
                        && last_open.is_none_or(|t| t.elapsed() >= Duration::from_millis(500))
                    {
                        last_open = Some(Instant::now());
                        ring = Ring::open(&name);
                    }
                    let due = (start.elapsed().as_secs_f64() * f64::from(RATE)) as u64;
                    if due > done + u64::from(RATE) {
                        done = due; // the PC slept: skip rather than catch up
                    }
                    if let Some(r) = ring.as_ref().filter(|r| r.ready()) {
                        let mut m = lock(&mixer);
                        r.set_voice(m.denoise, m.strength, m.effect);
                        m.voice = r.voice();
                    }
                    while done + FILTER_BLOCK as u64 <= due {
                        // As in the output callback: a panic would end this thread, and the
                        // microphone would be left without its filter. Silence instead.
                        if catch_unwind(AssertUnwindSafe(|| dsp.render(&mut block, 2))).is_err() {
                            block.fill(0.0);
                        }
                        if let Some(r) = ring.as_mut().filter(|r| r.ready()) {
                            r.write(&block);
                        }
                        done += FILTER_BLOCK as u64;
                    }
                    let next = ring.as_ref().map_or(FilterLive::NoMap, Ring::state);
                    if next != state {
                        state = next;
                        live.store(encode_live(state), Ordering::Relaxed);
                        events(Event::Changed);
                    }
                    thread::sleep(Duration::from_millis(10)); // the filter buffers far more than that
                }
                live.store(encode_live(FilterLive::NoMap), Ordering::Relaxed);
            })
            .expect("thread filtre micro");
        FilterFeed {
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for FilterFeed {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn encode_live(state: FilterLive) -> u32 {
    match state {
        FilterLive::NoMap => 0,
        FilterLive::Idle => 1,
        FilterLive::Live(rate) => rate.max(2),
    }
}
