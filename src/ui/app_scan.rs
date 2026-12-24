// The open applications and their icons, read on a thread of their own while the picker is open:
// asking every audio output for its sessions, and every program for its icon, takes long enough
// to be seen if the window waits for it.
use std::collections::HashSet;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;

use crate::appicon;
use crate::audio::loopback::{self, AppSource};

/// Width, height and RGBA pixels; None for a program whose icon cannot be read.
type Icon = Option<([usize; 2], Vec<u8>)>;

pub struct Found {
    pub apps: Vec<AppSource>,
    pub icons: Vec<(String, Icon)>, // those not known yet, by `key`
}

/// What an application's icon is kept under.
pub fn key(exe: &str) -> String {
    exe.to_ascii_lowercase()
}

struct Worker {
    ask: Sender<HashSet<String>>,
    found: Receiver<Found>,
}

/// One thread, started at the first question and kept: it sleeps between two.
#[derive(Default)]
pub struct AppScan {
    worker: Option<Worker>,
    pending: bool,
}

impl AppScan {
    /// Asks for the list, and for the icons of the applications that are not in `known`. Nothing
    /// while an answer is awaited. `ready`, kept from the question that starts the thread, is
    /// called on it at each answer.
    pub fn ask(&mut self, known: HashSet<String>, ready: impl Fn() + Send + 'static) {
        if self.pending {
            return;
        }
        let worker = self.worker.get_or_insert_with(|| start(ready));
        self.pending = worker.ask.send(known).is_ok();
        if !self.pending {
            self.worker = None; // it died: another is started at the next question
        }
    }

    /// An answer is awaited.
    pub fn pending(&self) -> bool {
        self.pending
    }

    /// The answer, once.
    pub fn take(&mut self) -> Option<Found> {
        match self.worker.as_ref()?.found.try_recv() {
            Ok(found) => {
                self.pending = false;
                Some(found)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                *self = AppScan::default();
                None
            }
        }
    }
}

fn start(ready: impl Fn() + Send + 'static) -> Worker {
    let (ask, asked) = mpsc::channel::<HashSet<String>>();
    let (answer, found) = mpsc::channel();
    // Without a thread, `asked` goes and the next `send` says so.
    let _ = thread::Builder::new()
        .name("liste des applis".into())
        .spawn(move || {
            for mut known in asked {
                let apps = loopback::list();
                let icons = apps
                    .iter()
                    .filter(|a| known.insert(key(&a.exe)))
                    .map(|a| (key(&a.exe), appicon::of_process(a.pid)))
                    .collect();
                if answer.send(Found { apps, icons }).is_err() {
                    return;
                }
                ready();
            }
        });
    Worker { ask, found }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    fn wait(scan: &mut AppScan) -> Found {
        let end = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(found) = scan.take() {
                return found;
            }
            assert!(Instant::now() < end, "no answer");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn each_question_has_one_answer_and_a_known_icon_is_not_read_again() {
        let mut scan = AppScan::default();
        assert!(scan.take().is_none());
        scan.ask(HashSet::new(), || {});
        scan.ask(HashSet::new(), || {}); // one is awaited already: not asked twice
        let first = wait(&mut scan);
        assert!(!scan.pending && scan.take().is_none());
        let mut known: HashSet<String> = first.icons.into_iter().map(|(k, _)| k).collect();
        assert!(first.apps.iter().all(|a| known.contains(&key(&a.exe))));
        scan.ask(known.clone(), || {});
        let second = wait(&mut scan);
        assert!(second.icons.into_iter().all(|(k, _)| known.insert(k)));
    }

    #[test]
    fn a_thread_that_died_is_replaced() {
        let mut scan = AppScan::default();
        scan.ask(HashSet::new(), || panic!("expected by this test"));
        wait(&mut scan);
        let end = Instant::now() + Duration::from_secs(30);
        // Either the question is refused, or its answer never comes: then it starts over.
        while scan.worker.is_some() {
            assert!(Instant::now() < end);
            scan.ask(HashSet::new(), || {});
            scan.take();
            thread::sleep(Duration::from_millis(10));
        }
        scan.ask(HashSet::new(), || {});
        wait(&mut scan);
    }
}
