// The windows over the sounds. This file keeps what they share: the state of each dialog, the
// buttons and lists they draw the same way, the choice of which one is open, and the typing of a
// hotkey. `editor.rs` is the window of a sound, `settings.rs` the settings, and `prompts.rs` the
// small windows that ask for one thing: a profile, an application, a link, a hotkey, a
// confirmation.
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, TryRecvError};

use eframe::egui::{
    self, Button, Context, Grid, Key, RichText, ScrollArea, Stroke, TextEdit, Ui, vec2,
};

use crate::audio::engine::Status;
use crate::audio::loopback;
use crate::audio::mixer::VoiceInfo;
use crate::filter::FilterAction;
use crate::images;
use crate::keys::format_accelerator;
use crate::model::{
    Action, Cable, Device, GlobalAction, Library, MAX_FADE, Mode, Profile, Sound, filter_message,
    is_virtual_cable, resolve_device,
};
use crate::state::{Snapshot, lock};

use super::capture::{Capture, Target};
use super::theme::*;
use super::widgets::*;
use super::{App, View};

mod editor;
mod prompts;
mod settings;
#[cfg(test)]
mod tests;

pub struct Editor {
    pub id: String,
    title: String,
    volume: f32,
    rate: f32,
    start: f32,
    end: f32, // the whole length: not cut
    fade_in: f32,
    fade_out: f32,
    mode: Mode,
    favorite: bool,
    hotkey: Option<String>,
    error: Option<String>,
    categories: Vec<(String, String, bool)>, // id, name, member
    loading: Option<Receiver<Result<Wave, String>>>,
    wave: Option<Result<Wave, String>>,
}

type Wave = (Vec<f32>, f64); // the shape, the length in seconds

impl Editor {
    /// What to keep of a sound `total` seconds long, as the library stores it.
    fn cut(&self, total: Option<f64>) -> (f64, Option<f64>) {
        let end = f64::from(self.end);
        // An end at 0 is a length not known yet when the editor opened: nothing was cut.
        let cut = end > 0.0 && total.is_none_or(|t| end < t - 0.05);
        (f64::from(self.start), cut.then_some(end))
    }

    /// The fades as the library stores them, in seconds.
    fn fades(&self) -> (f64, f64) {
        (f64::from(self.fade_in), f64::from(self.fade_out))
    }

    /// The decoded length, once known.
    fn total(&self) -> Option<f64> {
        match &self.wave {
            Some(Ok((_, total))) => Some(*total),
            _ => None,
        }
    }

    pub fn open(sound: &Sound, lib: &Library) -> Editor {
        Editor {
            id: sound.id.clone(),
            title: sound.title.clone(),
            volume: sound.volume as f32,
            rate: sound.rate as f32,
            start: sound.start as f32,
            // 0: the whole sound, set from the decoded length. `duration` may be rounded.
            end: sound.end.unwrap_or(0.0) as f32,
            fade_in: sound.fade_in as f32,
            fade_out: sound.fade_out as f32,
            mode: sound.mode,
            favorite: sound.favorite,
            hotkey: sound.hotkey.clone(),
            error: None,
            loading: None,
            wave: None,
            categories: lib
                .categories
                .iter()
                .map(|c| {
                    (
                        c.id.clone(),
                        c.name.clone(),
                        c.sound_ids.contains(&sound.id),
                    )
                })
                .collect(),
        }
    }
}

/// The hotkey of a category, which plays one of its sounds at random.
pub struct CategoryHotkey {
    id: String,
    error: Option<String>,
}

impl CategoryHotkey {
    pub fn new(id: &str) -> CategoryHotkey {
        CategoryHotkey {
            id: id.to_string(),
            error: None,
        }
    }
}

/// "Nouveau profil" or "Modifier le profil": its name, and the categories it shows.
pub struct ProfileDialog {
    id: Option<String>, // None: a new one, made from the mix on the board
    name: String,
    categories: Vec<(String, String, bool)>, // id, name, shown
    error: Option<String>,
    focus: bool,
}

impl ProfileDialog {
    fn shown(lib: &Library, hidden: &[String]) -> Vec<(String, String, bool)> {
        lib.categories
            .iter()
            .map(|c| (c.id.clone(), c.name.clone(), !hidden.contains(&c.id)))
            .collect()
    }

    pub fn new(lib: &Library) -> ProfileDialog {
        ProfileDialog {
            id: None,
            name: String::new(),
            categories: Self::shown(lib, &[]),
            error: None,
            focus: true,
        }
    }

    pub fn edit(profile: &Profile, lib: &Library) -> ProfileDialog {
        ProfileDialog {
            id: Some(profile.id.clone()),
            name: profile.name.clone(),
            categories: Self::shown(lib, &profile.hidden_categories),
            error: None,
            focus: true,
        }
    }

    fn hidden(&self) -> Vec<String> {
        self.categories
            .iter()
            .filter(|(_, _, shown)| !shown)
            .map(|(id, _, _)| id.clone())
            .collect()
    }
}

/// "Ajouter depuis un lien": the link typed or pasted, and the download under way.
pub struct LinkDialog {
    url: String,
    error: Option<String>,
    pending: Option<Receiver<Result<String, String>>>,
    focus: bool,
}

impl LinkDialog {
    pub fn new(url: &str) -> LinkDialog {
        LinkDialog {
            url: url.to_string(),
            error: None,
            pending: None,
            focus: true,
        }
    }
}

pub enum Confirm {
    RemoveCategory { id: String, name: String },
    RemoveProfile { id: String, name: String },
    RemoveSounds { ids: Vec<String>, label: String }, // label: "« title »", or "12 sons"
    ShareSounds { ids: Vec<String> },
    Install,
}

const MODES: [Mode; 3] = [Mode::Overlap, Mode::Restart, Mode::Toggle];

fn hotkey_button(ui: &mut Ui, hotkey: Option<&String>, capturing: bool, label: &str) -> bool {
    let text = if capturing {
        RichText::new("Appuie sur une touche…").color(ACCENT)
    } else if let Some(h) = hotkey {
        RichText::new(format_accelerator(h)).family(strong())
    } else {
        RichText::new("Définir un raccourci").color(TEXT_3)
    };
    let stroke = Stroke::new(1.0, if capturing { ACCENT } else { LINE });
    ui.add(Button::new(text).min_size(vec2(180.0, 30.0)).stroke(stroke))
        .on_hover_text(label)
        .clicked()
}

/// Saved device -> choice in a list of names; "" is the Windows default.
fn device_combo(ui: &mut Ui, id: &str, saved: &mut Device, names: &[String], default_label: &str) {
    let current = resolve_device(names, saved).unwrap_or_default();
    let text = if current.is_empty() {
        default_label.to_string()
    } else {
        current.clone()
    };
    combo(id)
        .selected_text(text)
        .width(ui.available_width())
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(current.is_empty(), default_label)
                .clicked()
            {
                *saved = Device::default();
            }
            for n in names {
                if ui.selectable_label(current == *n, n).clicked() {
                    *saved = Device::named(n);
                }
            }
        });
}

/// The output a virtual cable is on, among all of them.
fn cable_device_combo(ui: &mut Ui, saved: &mut Device, names: &[String]) {
    let current = resolve_device(names, saved).filter(|n| !n.is_empty());
    let text = current
        .clone()
        .unwrap_or_else(|| "Choisir un périphérique".to_string());
    combo("cable")
        .selected_text(text)
        .width(ui.available_width())
        .show_ui(ui, |ui| {
            for n in names {
                if ui
                    .selectable_label(current.as_ref() == Some(n), n)
                    .clicked()
                {
                    *saved = Device::named(n);
                }
            }
        });
}

impl App {
    pub(super) fn dialogs(
        &mut self,
        ctx: &Context,
        snap: &Snapshot,
        status: &Status,
        voices: &[VoiceInfo],
    ) {
        if self.editor.is_some() {
            self.editor_ui(ctx, snap, voices);
        }
        if self.settings {
            self.settings_ui(ctx, snap, status);
        }
        if self.link.is_some() {
            self.link_ui(ctx);
        }
        if self.category_hotkey.is_some() {
            self.category_hotkey_ui(ctx, &snap.lib);
        }
        if self.profile.is_some() {
            self.profile_ui(ctx);
        }
        if self.confirm.is_some() {
            self.confirm_ui(ctx);
        }
        self.update_dialog(ctx);
        if self.app_picker {
            self.app_picker_ui(ctx);
        }
    }

    /// A dialog is open, or a hotkey is being typed: it covers the middle of the window, the
    /// window's own shortcuts stay out of it and the toasts step aside. Every window `dialogs`
    /// draws is in this list.
    pub(super) fn dialog_open(&self) -> bool {
        self.editor.is_some()
            || self.settings
            || self.update_open
            || self.confirm.is_some()
            || self.link.is_some()
            || self.category_hotkey.is_some()
            || self.profile.is_some()
            || self.app_picker
            || self.capture.is_some()
    }

    fn escape(&self, ctx: &Context) -> bool {
        self.capture.is_none() && ctx.input(|i| i.key_pressed(Key::Escape))
    }

    /// Asks for a folder, then looks there for the files of the sounds that are missing.
    fn find_missing(&mut self) {
        let Some(folder) = rfd::FileDialog::new()
            .set_title("Dossier où chercher les sons introuvables")
            .pick_folder()
        else {
            return;
        };
        let core = self.core.clone();
        std::thread::spawn(move || core.relink(&folder));
    }

    pub(super) fn start_capture(&mut self, target: Target) {
        self.core.suspend_hotkeys();
        self.capture = Some(Capture::start(target));
    }

    /// `result`: the hotkey typed, or None when cancelled. Then every hotkey is registered again.
    pub(super) fn finish_capture(&mut self, result: Option<String>) {
        let Some(capture) = self.capture.take() else {
            return;
        };
        if let Some(accel) = result {
            match capture.target {
                Target::Sound => {
                    if let Some(ed) = &mut self.editor {
                        let id = ed.id.clone();
                        match self
                            .core
                            .read(|l| l.hotkey_owner(&accel, &Action::Play(id)))
                        {
                            Some(owner) => {
                                ed.error = Some(format!(
                                    "{} est déjà utilisé par {owner}.",
                                    format_accelerator(&accel)
                                ))
                            }
                            None => {
                                ed.hotkey = Some(accel);
                                ed.error = None;
                            }
                        }
                    }
                }
                Target::Category => {
                    if let Some(d) = &mut self.category_hotkey {
                        let id = d.id.clone();
                        let owner = self.core.edit(|lib| {
                            let owner = lib.hotkey_owner(&accel, &Action::Random(id.clone()));
                            if owner.is_none()
                                && let Some(c) = lib.category_mut(&id)
                            {
                                c.hotkey = Some(accel.clone());
                            }
                            owner
                        });
                        d.error = owner.map(|owner| {
                            format!(
                                "{} est déjà utilisé par {owner}.",
                                format_accelerator(&accel)
                            )
                        });
                        if d.error.is_none() {
                            self.core.save();
                            self.core.preload_hotkey_sounds();
                        }
                    }
                }
                Target::Global(a) => {
                    let owner = self.core.edit(|lib| {
                        let owner = lib.hotkey_owner(&accel, &Action::Global(a));
                        if owner.is_none() {
                            *lib.settings.hotkeys.get_mut(a) = Some(accel.clone());
                        }
                        owner
                    });
                    match owner {
                        Some(owner) => {
                            self.settings_error = Some(format!(
                                "{} est déjà utilisé par {owner}.",
                                format_accelerator(&accel)
                            ))
                        }
                        None => {
                            self.settings_error = None;
                            self.core.save();
                        }
                    }
                }
            }
        }
        self.core.apply_hotkeys();
    }
}
