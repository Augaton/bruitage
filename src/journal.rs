use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::mpsc::{self, Sender};
use std::thread;

const MAX_BYTES: u64 = 256 * 1024;
const SHOWN_LINES: usize = 200;

enum Entry {
    Line(String),
    Read(Sender<String>),
}

struct Journal {
    file: PathBuf,
    entries: Sender<Entry>,
}

static JOURNAL: OnceLock<Journal> = OnceLock::new();

pub fn start(file: PathBuf) {
    let (entries, rx) = mpsc::channel();
    let path = file.clone();
    let thread = thread::Builder::new()
        .name("journal".into())
        .spawn(move || {
            for entry in rx {
                match entry {
                    Entry::Line(line) => {
                        let _ = append(&path, &line, MAX_BYTES);
                    }
                    Entry::Read(reply) => {
                        let _ = reply.send(tail(&path));
                    }
                }
            }
        });
    if thread.is_ok() && JOURNAL.set(Journal { file, entries }).is_ok() {
        note_panics();
    }
}

/// Never the title or the path of a sound, nor the invitation code: a journal is made to be sent.
pub fn note(text: impl AsRef<str>) {
    if let Some(journal) = JOURNAL.get() {
        let line = line(&now(), text.as_ref());
        let _ = journal.entries.send(Entry::Line(line));
    }
}

pub fn recent() -> String {
    let Some(journal) = JOURNAL.get() else {
        return String::new();
    };
    let (reply, answer) = mpsc::channel();
    let _ = journal.entries.send(Entry::Read(reply));
    answer
        .recv_timeout(std::time::Duration::from_secs(1))
        .unwrap_or_default()
}

fn note_panics() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(journal) = JOURNAL.get() {
            let place = info.location().map_or_else(String::new, |l| {
                format!("{}:{}", l.file().replace('\\', "/"), l.line())
            });
            let thread = thread::current();
            let name = thread.name().unwrap_or("sans nom");
            let text = format!("plantage du fil « {name} » à {place}");
            let _ = append(&journal.file, &line(&now(), &text), MAX_BYTES);
        }
        before(info);
    }));
}

fn line(time: &str, text: &str) -> String {
    let text: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    format!("{time} {text}\n")
}

fn append(file: &Path, line: &str, max: u64) -> io::Result<()> {
    if fs::metadata(file).is_ok_and(|m| m.len() + line.len() as u64 > max) {
        let text = fs::read(file)?;
        let half = &text[text.len().saturating_sub(max as usize / 2)..];
        let whole = half.iter().position(|&b| b == b'\n').map_or(0, |i| i + 1);
        fs::write(file, &half[whole..])?;
    }
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)?
        .write_all(line.as_bytes())
}

fn tail(file: &Path) -> String {
    let text = fs::read(file).unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(SHOWN_LINES)..].join("\n")
}

#[cfg(windows)]
fn now() -> String {
    crate::winutil::now()
}

#[cfg(not(windows))]
fn now() -> String {
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_journal_keeps_its_last_lines_and_stays_small() {
        let name = format!("bruitage-journal-{}.txt", std::process::id());
        let file = std::env::temp_dir().join(name);
        let _ = fs::remove_file(&file);
        for i in 0..1000 {
            append(&file, &line("12:00", &format!("ligne é {i}")), 2000).unwrap();
            assert!(fs::metadata(&file).unwrap().len() <= 2000);
        }
        let text = fs::read_to_string(&file).unwrap();
        fs::remove_file(&file).unwrap();
        assert!(text.ends_with("ligne é 999\n"));
        assert!(text.lines().all(|l| l.starts_with("12:00 ligne é ")));
    }

    #[test]
    fn a_note_is_one_line() {
        assert_eq!(line("12:00", "a\r\nb"), "12:00 a  b\n");
    }

    #[test]
    fn only_the_last_lines_are_shown() {
        let name = format!("bruitage-tail-{}.txt", std::process::id());
        let file = std::env::temp_dir().join(name);
        let lines: Vec<String> = (0..500).map(|i| i.to_string()).collect();
        fs::write(&file, lines.join("\n")).unwrap();
        let shown = tail(&file);
        fs::remove_file(&file).unwrap();
        assert_eq!(shown.lines().count(), SHOWN_LINES);
        assert!(shown.starts_with("300\n") && shown.ends_with("499"));
        assert_eq!(tail(Path::new("absent")), "");
    }
}
