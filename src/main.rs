// Bruitage: a polyphonic soundboard for Windows, formerly Soundpad Improved.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![cfg_attr(not(windows), allow(dead_code, unused_imports))]

mod audio;
mod journal;
mod keys;
mod model;

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod appicon;
#[cfg(windows)]
mod autostart;
#[cfg(windows)]
mod filter;
#[cfg(windows)]
mod hotkeys;
#[cfg(windows)]
mod images;
#[cfg(windows)]
mod installer;
#[cfg(windows)]
mod link;
#[cfg(windows)]
mod online;
#[cfg(windows)]
mod reg;
#[cfg(windows)]
mod relaunch;
#[cfg(windows)]
mod soundpad;
#[cfg(windows)]
mod state;
#[cfg(windows)]
mod store;
#[cfg(windows)]
mod talk;
#[cfg(windows)]
mod transfer;
#[cfg(windows)]
mod ui;
#[cfg(windows)]
mod update;
#[cfg(windows)]
mod winutil;

#[cfg(windows)]
pub use app::{INSTANCE, TITLE, open_url};

#[cfg(windows)]
fn main() -> eframe::Result {
    app::run()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Bruitage ne tourne que sous Windows : ici, seuls les tests du noyau servent.");
}
