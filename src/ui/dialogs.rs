// The sound editor, the settings, and confirmations.
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, TryRecvError};

use eframe::egui::{
    self, Button, Context, Grid, Id, Key, Modal, RichText, ScrollArea, Stroke, TextEdit, Ui, vec2,
};

use super::capture::{Capture, Target};
use super::theme::*;
use super::widgets::*;
use super::{App, View};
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

    // ---------- Profiles ----------

    fn profile_ui(&mut self, ctx: &Context) {
        let escape = self.escape(ctx);
        let Some(d) = self.profile.as_mut() else {
            return;
        };
        let (mut save, mut cancel, mut remove) = (false, escape, false);
        Modal::new(Id::unique("profile"))
            .frame(dialog_frame())
            .backdrop_color(egui::Color32::from_black_alpha(150))
            .show(ctx, |ui| {
                ui.set_width(400.0);
                let editing = d.id.is_some();
                ui.label(
                    RichText::new(if editing {
                        "Modifier le profil"
                    } else {
                        "Nouveau profil"
                    })
                    .heading(),
                );
                ui.add_space(4.0);
                hint(
                    ui,
                    if editing {
                        "Le mixage de ce profil se règle dans la page Mixage, quand il est choisi."
                    } else {
                        "Il part du mixage actuel (volumes, micros ajoutés, réduction de bruit). Le profil que tu quittes garde le sien."
                    },
                );
                ui.add_space(12.0);
                field_label(ui, "Nom");
                let name = ui.add(
                    TextEdit::singleline(&mut d.name)
                        .hint_text("Un jeu, une soirée…")
                        .char_limit(40)
                        .desired_width(f32::INFINITY),
                );
                if d.focus {
                    name.request_focus();
                    d.focus = false;
                }
                if name.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    save = true;
                }
                ui.add_space(10.0);
                field_label(ui, "Catégories affichées");
                if d.categories.is_empty() {
                    hint(
                        ui,
                        "Aucune catégorie pour l’instant : ce profil ne retient que le mixage.",
                    );
                } else {
                    ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
                        for (_, name, shown) in &mut d.categories {
                            ui.checkbox(shown, name.as_str());
                        }
                    });
                    hint(
                        ui,
                        "Une catégorie décochée disparaît de la liste, avec ses sons (sauf ceux d’une catégorie cochée) et ses raccourcis. Les sons sans catégorie restent affichés.",
                    );
                }
                if let Some(e) = &d.error {
                    ui.add_space(6.0);
                    ui.label(RichText::new(e).color(DANGER));
                }
                ui.add_space(16.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    save |= primary(ui, "Enregistrer").clicked();
                    cancel |= ui.button("Annuler").clicked();
                    if editing {
                        remove = ui
                            .add(Button::new(RichText::new("Supprimer").color(DANGER)))
                            .clicked();
                    }
                });
            });
        if cancel {
            self.profile = None;
        } else if remove {
            if let Some(ProfileDialog {
                id: Some(id), name, ..
            }) = self.profile.take()
            {
                self.confirm = Some(Confirm::RemoveProfile { id, name });
            }
        } else if save {
            let result = match &d.id {
                None => self.core.add_profile(&d.name, d.hidden()),
                Some(id) => self.core.edit_profile(id, &d.name, d.hidden()),
            };
            match result {
                Ok(()) => self.profile = None,
                Err(e) => d.error = Some(e.to_string()),
            }
        }
    }

    // ---------- Application to send ----------

    /// The open applications as tiles, each with its icon and the title of its window: a bare
    /// list of names does not say which one is which, nor which one was chosen.
    fn app_picker_ui(&mut self, ctx: &Context) {
        const REFRESH: f64 = 2.0; // seconds
        let escape = self.escape(ctx);
        // One that starts to play moves up: the list is read again while it is open.
        let now = ctx.input(|i| i.time);
        if now - self.apps_read >= REFRESH {
            self.apps = loopback::list();
            self.apps_read = now;
        }
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(REFRESH));
        let mut icons = Vec::with_capacity(self.apps.len());
        for i in 0..self.apps.len() {
            let (exe, pid) = (self.apps[i].exe.clone(), self.apps[i].pid);
            icons.push(self.app_icon(ctx, &exe, Some(pid)));
        }
        let chosen = self.core.app_source().or_else(|| self.app_choice.clone());
        let apps = &self.apps;
        let (mut picked, mut close, mut relaunch) = (None, false, false);
        Modal::new(Id::unique("app-picker")).frame(dialog_frame()).backdrop_color(egui::Color32::from_black_alpha(150)).show(ctx, |ui| {
            ui.set_width(496.0);
            ui.label(RichText::new("Quelle appli diffuser ?").heading());
            ui.add_space(4.0);
            hint(
                ui,
                "Bruitage rejoue aussitôt tout le son de l’appli choisie, pas celui d’une seule fenêtre. Évite ton logiciel d’appel : les autres s’entendraient eux-mêmes.",
            );
            ui.add_space(12.0);
            // What started Bruitage holds it in its tree: it cannot be replayed without its own
            // sound. Said once, with the way out, rather than a tile that silently does nothing.
            let launchers: Vec<_> = apps
                .iter()
                .filter(|a| a.launcher)
                .map(|a| a.label())
                .collect();
            if !launchers.is_empty() {
                let names = launchers.join(" et ");
                let (verb, text) = if launchers.len() > 1 {
                    ("ont lancé", "Les rejouer reprendrait aussi le son de Bruitage : leurs tuiles sont grisées. Relancé depuis l’Explorateur, Bruitage ne dépend plus d’eux.")
                } else {
                    ("a lancé", "Le rejouer reprendrait aussi le son de Bruitage : sa tuile est grisée. Relancé depuis l’Explorateur, Bruitage ne dépend plus de lui.")
                };
                card(ui, |ui| {
                    ui.label(RichText::new(format!("{names} {verb} Bruitage")).family(strong()));
                    hint(ui, text);
                    relaunch = ui.button("Relancer Bruitage à part").clicked();
                });
                ui.add_space(12.0);
            }
            if apps.is_empty() {
                hint(ui, "Aucune appli ouverte.");
            }
            // As tall as the window allows, with its bar always there: the applications that
            // have not played come last, and must not look like they are missing.
            let height = (ctx.content_rect().height() - 300.0).clamp(200.0, 520.0);
            // Both bounds: left to itself, the modal only offers the room under its own top.
            ScrollArea::vertical().min_scrolled_height(height).max_height(height).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible).show(ui, |ui| {
                for (heading, heard) in [("Elles jouent du son", true), ("Sans son pour l’instant", false)] {
                    if !apps.iter().any(|a| a.heard == heard) {
                        continue;
                    }
                    field_label(ui, heading);
                    ui.add_space(2.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                        for (a, icon) in apps.iter().zip(&icons).filter(|(a, _)| a.heard == heard) {
                            let on = chosen.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(&a.exe));
                            let clicked = ui
                                .add_enabled_ui(!a.launcher, |ui| {
                                    let title = drawable(ui, &a.title);
                                    app_tile(ui, &a.label(), &title, icon.as_ref(), on).clicked()
                                })
                                .inner;
                            if clicked {
                                picked = Some(a.exe.clone());
                            }
                        }
                    });
                    ui.add_space(10.0);
                }
            });
            ui.add_space(4.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                close = ui.button("Fermer").clicked();
            });
        });
        if relaunch {
            match crate::relaunch::apart() {
                Ok(()) => self.quitting.store(true, Ordering::Relaxed),
                Err(e) => self.core.toast(format!("Relance impossible : {e}"), true),
            }
        } else if let Some(exe) = picked {
            // Choosing is sending: the picker only opens when the others can hear you.
            self.core.set_app_source(Some(exe.clone()));
            self.app_choice = Some(exe);
            self.app_picker = false;
        } else if close || escape {
            self.app_picker = false;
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
                                && let Some(c) = lib.categories.iter_mut().find(|c| c.id == id)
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

    // ---------- Sound editor ----------

    fn editor_ui(&mut self, ctx: &Context, snap: &Snapshot, voices: &[VoiceInfo]) {
        let lib = &snap.lib;
        let capturing = self
            .capture
            .as_ref()
            .is_some_and(|c| c.target == Target::Sound);
        let (mut save, mut cancel, mut preview, mut remove, mut capture, mut find) =
            (false, false, false, false, false, false);
        let Some(id) = self.editor.as_ref().map(|ed| ed.id.clone()) else {
            return;
        };
        let Some(sound) = lib.sound(&id) else {
            self.editor = None; // removed meanwhile
            return;
        };
        let missing = snap.missing.contains(&id);
        let picture = self.sound_picture(ctx, sound);
        let shareable = !missing && self.core.server().is_ok();
        let (mut choose, mut forget, mut share) = (false, false, false);
        let listening = self.core.listening();
        // The newest voice of this sound: where the audition is.
        let heard = voices
            .iter()
            .rfind(|v| v.sound_id == id)
            .map(|v| v.position as f32);
        let Some(ed) = self.editor.as_mut() else {
            return;
        };
        // The shape and the length come from the decoded file, which is what is played.
        if ed.wave.is_none() && !missing {
            match &ed.loading {
                None => {
                    let repaint = ctx.clone();
                    ed.loading = Some(self.core.engine.waveform(&sound.path, move || {
                        repaint.request_repaint();
                    }));
                }
                Some(rx) => match rx.try_recv() {
                    Ok(wave) => ed.wave = Some(wave),
                    Err(TryRecvError::Disconnected) => {
                        ed.wave = Some(Err("fichier illisible".into()));
                    }
                    Err(TryRecvError::Empty) => {}
                },
            }
            if let Some(Ok((_, total))) = &ed.wave {
                let total = *total as f32;
                if ed.end <= 0.0 || ed.end > total {
                    ed.end = total;
                }
                ed.start = ed.start.min(ed.end - MIN_CUT).max(0.0);
            }
        }
        Modal::new(Id::unique("editor"))
            .frame(dialog_frame())
            .backdrop_color(egui::Color32::from_black_alpha(150))
            .show(ctx, |ui| {
                ui.set_width(460.0);
                ui.label(RichText::new("Modifier le son").heading());
                // The fields scroll in a small window; the buttons stay in sight.
                let max_height = ui.ctx().content_rect().height() - 150.0;
                ScrollArea::vertical()
                    .max_height(max_height)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.set_width(448.0); // room for the scroll bar
                        ui.add_space(12.0);
                        field_label(ui, "Titre");
                        ui.add(
                            TextEdit::singleline(&mut ed.title)
                                .char_limit(200)
                                .desired_width(f32::INFINITY),
                        );
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            let (rect, _) =
                                ui.allocate_exact_size(vec2(56.0, 56.0), egui::Sense::hover());
                            cover(ui, rect, &ed.title, picture.as_ref());
                            choose = ui.button("Choisir une image…").clicked();
                            forget = sound.image && ui.button("Retirer l’image").clicked();
                            share = shareable
                                && ui
                                    .button("Partager")
                                    .on_hover_text(
                                        "Envoie la partie jouée dans la bibliothèque de tes amis",
                                    )
                                    .clicked();
                        });
                        ui.add_space(10.0);
                        ui.columns(2, |cols| {
                            field_label(
                                &mut cols[0],
                                &format!("Volume par défaut   {}", pct(ed.volume)),
                            );
                            let w = cols[0].available_width() - 8.0;
                            if slider(
                                &mut cols[0],
                                &mut ed.volume,
                                0.0..=2.0,
                                w,
                                "Volume par défaut",
                            )
                            .changed()
                            {
                                ed.volume = (ed.volume * 100.0).round() / 100.0;
                            }
                            field_label(
                                &mut cols[1],
                                &format!("Vitesse par défaut   {}", rate_label(ed.rate)),
                            );
                            let w = cols[1].available_width();
                            if slider(
                                &mut cols[1],
                                &mut ed.rate,
                                0.5..=2.0,
                                w,
                                "Vitesse par défaut",
                            )
                            .changed()
                            {
                                ed.rate = (ed.rate * 20.0).round() / 20.0;
                            }
                        });
                        ui.add_space(10.0);
                        field_label(ui, "Partie jouée");
                        match &ed.wave {
                            Some(Ok((peaks, total))) => {
                                let playhead = heard.map(|t| ed.start + t);
                                preview |= waveform(
                                    ui,
                                    peaks,
                                    *total as f32,
                                    &mut ed.start,
                                    &mut ed.end,
                                    playhead,
                                );
                                hint(
                                    ui,
                                    &format!(
                                        "Début {:.1} s, fin {:.1} s : {:.1} s gardées.",
                                        ed.start,
                                        ed.end,
                                        ed.end - ed.start
                                    ),
                                );
                                ui.add_space(6.0);
                                ui.columns(2, |cols| {
                                    for (col, label, value) in [
                                        (0, "Fondu d’entrée", &mut ed.fade_in),
                                        (1, "Fondu de sortie", &mut ed.fade_out),
                                    ] {
                                        let ui = &mut cols[col];
                                        field_label(ui, &format!("{label}   {}", fade_label(*value)));
                                        let w = ui.available_width() - if col == 0 { 8.0 } else { 0.0 };
                                        let r = slider(ui, value, 0.0..=MAX_FADE as f32, w, label);
                                        if r.changed() {
                                            *value = (*value * 10.0).round() / 10.0;
                                        }
                                        // Heard again once let go, like the cut.
                                        preview |= r.drag_stopped() || (r.changed() && !r.dragged());
                                    }
                                });
                                if listening {
                                    hint(ui, "« M’écouter » est actif : coupe-le pour entendre cet aperçu.");
                                }
                            }
                            Some(Err(e)) => hint(ui, &format!("Son illisible : {e}")),
                            None if missing => hint(ui, "Fichier introuvable."),
                            None => hint(ui, "Lecture du son…"),
                        }
                        ui.add_space(10.0);
                        field_label(ui, "Si on le relance pendant qu’il joue");
                        combo("mode")
                            .selected_text(ed.mode.label())
                            .width(ui.available_width())
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut ed.mode,
                                    Mode::Default,
                                    Mode::Default.label(),
                                );
                                for m in MODES {
                                    ui.selectable_value(&mut ed.mode, m, m.label());
                                }
                            });
                        ui.add_space(10.0);
                        field_label(ui, "Raccourci clavier global");
                        ui.horizontal(|ui| {
                            capture = hotkey_button(
                                ui,
                                ed.hotkey.as_ref(),
                                capturing,
                                "Raccourci clavier global",
                            );
                            if ed.hotkey.is_some() && ui.button("Effacer").clicked() {
                                ed.hotkey = None;
                                ed.error = None;
                            }
                        });
                        if let Some(e) = &ed.error {
                            ui.label(RichText::new(e).color(DANGER));
                        }
                        ui.add_space(10.0);
                        field_label(ui, "Catégories");
                        if ed.categories.is_empty() {
                            hint(
                                ui,
                                "Aucune catégorie : crée-en une dans la colonne de gauche.",
                            );
                        } else {
                            ui.horizontal_wrapped(|ui| {
                                for (_, name, member) in &mut ed.categories {
                                    ui.checkbox(member, name.as_str());
                                }
                            });
                        }
                        ui.add_space(6.0);
                        ui.checkbox(&mut ed.favorite, "Favori");
                        ui.add_space(6.0);
                        let path = if missing {
                            format!("{} (introuvable)", sound.path)
                        } else {
                            sound.path.clone()
                        };
                        ui.add(
                            egui::Label::new(
                                RichText::new(path)
                                    .color(if missing { DANGER } else { TEXT_3 })
                                    .size(12.0),
                            )
                            .wrap(),
                        );
                        if missing {
                            find = ui
                                .button("Chercher dans un dossier…")
                                .on_hover_text("Retrouve les fichiers déplacés, d’après leur nom")
                                .clicked();
                        }
                    });
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    remove = danger(ui, "Retirer de la bibliothèque").clicked();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        save = primary(ui, "Enregistrer").clicked();
                        cancel = ui.button("Annuler").clicked();
                        preview |= icon_text(ui, I_PLAY, "Écouter")
                            .on_hover_text("Dans ton casque seulement")
                            .clicked();
                    });
                });
            });
        if choose
            && let Some(file) = rfd::FileDialog::new()
                .set_title("Image du son")
                .add_filter("Image", &images::EXTENSIONS)
                .pick_file()
        {
            self.core.set_image_file(id.clone(), file);
        }
        if forget {
            self.core.remove_image(&id);
        }
        if share && let Some(ed) = &self.editor {
            let mut s = sound.clone();
            let title = ed.title.trim();
            if !title.is_empty() {
                s.title = title.to_string();
            }
            (s.start, s.end) = ed.cut(ed.total().or(sound.duration));
            (s.fade_in, s.fade_out) = ed.fades();
            self.core.share(s);
        }
        if capture {
            self.start_capture(Target::Sound);
        }
        if find {
            self.find_missing();
        }
        if remove {
            let ed = self.editor.as_ref().unwrap();
            self.confirm = Some(Confirm::RemoveSounds {
                ids: vec![ed.id.clone()],
                label: format!("« {} »", ed.title),
            });
        }
        if preview && let Some(ed) = &self.editor {
            let mut s = sound.clone();
            s.volume = f64::from(ed.volume);
            s.rate = f64::from(ed.rate);
            (s.start, s.end) = ed.cut(ed.total().or(sound.duration));
            (s.fade_in, s.fade_out) = ed.fades();
            self.core.preview(&s);
        }
        if save {
            self.apply_editor();
        }
        if cancel || (self.confirm.is_none() && self.escape(ctx)) {
            if capturing {
                self.finish_capture(None);
            }
            self.core.engine.stop_local(&id);
            self.editor = None;
        }
    }

    fn apply_editor(&mut self) {
        if self.capture.is_some() {
            self.finish_capture(None);
        }
        let Some(ed) = self.editor.take() else { return };
        self.core.engine.stop_local(&ed.id);
        let Some(hotkey_changed) = self.core.edit(|lib| {
            let s = lib.sound_mut(&ed.id)?;
            let title = ed.title.trim();
            if !title.is_empty() {
                s.title = title.to_string();
            }
            s.volume = f64::from(ed.volume);
            s.rate = f64::from(ed.rate);
            s.duration = ed.total().or(s.duration);
            (s.start, s.end) = ed.cut(s.duration);
            (s.fade_in, s.fade_out) = ed.fades();
            s.mode = ed.mode;
            s.favorite = ed.favorite;
            let changed = s.hotkey != ed.hotkey;
            s.hotkey = ed.hotkey.clone();
            for (id, _, member) in &ed.categories {
                if let Some(c) = lib.categories.iter_mut().find(|c| c.id == *id) {
                    let has = c.sound_ids.contains(&ed.id);
                    if *member && !has {
                        c.sound_ids.push(ed.id.clone());
                    } else if !*member && has {
                        c.sound_ids.retain(|x| *x != ed.id);
                    }
                }
            }
            Some(changed)
        }) else {
            return;
        };
        self.core.save_now();
        if hotkey_changed {
            self.core.apply_hotkeys();
        }
    }

    // ---------- Settings ----------

    fn settings_ui(&mut self, ctx: &Context, snap: &Snapshot, status: &Status) {
        let before = snap.lib.settings.clone();
        let mut s = before.clone();
        let capturing = self.capture.as_ref().and_then(|c| match c.target {
            Target::Global(a) => Some(a),
            Target::Sound | Target::Category => None,
        });
        let mut autostart = self.autostart;
        let (mut find, mut install) = (false, false);
        let (mut check, mut update) = (false, false);
        let (filter_status, busy) = {
            let f = lock(&self.core.filter);
            (f.status.clone(), f.busy)
        };
        let live = self.core.engine.filter_live();
        let (mut close, mut import, mut capture, mut filter_action) = (false, false, None, None);
        // One page: as wide and as tall as the window allows, with its scroll bar.
        let width = (ctx.content_rect().width() - 120.0).clamp(420.0, 620.0);
        let height = (ctx.content_rect().height() - 190.0).clamp(240.0, 680.0);
        let cable_name = status.outputs.iter().find(|n| is_virtual_cable(n)).cloned();
        let opened = self.settings_opened;
        let mut other = self.settings_other;
        let mut pending = Device::default(); // the output picked for such a cable, when picked
        Modal::new(Id::unique("settings")).frame(dialog_frame()).backdrop_color(egui::Color32::from_black_alpha(150)).show(ctx, |ui| {
            ui.set_width(width);
            ui.label(RichText::new("Réglages").heading());
            hint(ui, "Les changements sont enregistrés tout de suite.");
            // The warnings send you here: each opening starts at the top, at the sending.
            ScrollArea::vertical().id_salt(opened).min_scrolled_height(height).max_height(height).auto_shrink(false).show(ui, |ui| {
                ui.set_width(width - 14.0);

                group(ui, "Ce que les autres entendent", "Comment tes sons arrivent dans Discord, les jeux et OBS.");
                let filter = s.cable_device == Cable::Filter;
                let device = matches!(s.cable_device, Cable::Device(_));
                if choice_card(
                    ui,
                    filter && !other,
                    "Mon micro, avec le filtre (comme Soundpad)",
                    "Windows ajoute les sons à ton vrai micro. Dans Discord, garde ton micro habituel.",
                    |ui| {
                        let text = if busy { "Windows demande l’autorisation dans sa fenêtre de contrôle de compte…".to_string() } else { filter_message(filter_status.as_ref(), live) };
                        ui.add(egui::Label::new(RichText::new(text).size(13.0).color(TEXT_2)).wrap());
                        if let Some(st) = filter_status.as_ref().filter(|st| st.ok) {
                            let can_install = st.eligible.iter().any(|n| !st.installed.contains(n));
                            let can_remove = !st.installed.is_empty() || st.dll;
                            ui.add_enabled_ui(!busy, |ui| {
                                ui.horizontal(|ui| {
                                    if (st.outdated || can_install) && primary(ui, if st.outdated { "Mettre à jour le filtre" } else { "Installer le filtre" }).clicked() {
                                        filter_action = Some(FilterAction::Install);
                                    }
                                    if can_remove && ui.button("Retirer le filtre").clicked() {
                                        filter_action = Some(FilterAction::Uninstall);
                                    }
                                });
                            });
                        }
                    },
                ) {
                    s.cable_device = Cable::Filter;
                    other = false;
                }
                ui.add_space(8.0);
                // A cable of another make is chosen from the list of outputs. Nothing is saved
                // until one is picked: a pick is the only thing that sends sounds somewhere.
                let known = matches!(&s.cable_device, Cable::Device(d) if is_virtual_cable(&d.id));
                let exotic = (device && !known) || other;
                let cable_text = if exotic {
                    "Dans Discord, choisis comme entrée le côté « sortie » de ton câble."
                } else if cable_name.is_some() || device {
                    "Gratuit. Dans Discord, Périphérique d’entrée : « CABLE Output (VB-Audio Virtual Cable) »."
                } else {
                    "Aucun câble reconnu. VB-Cable est gratuit (vb-audio.com) : installe-le puis redémarre le PC. Tu en as déjà un autre ? Choisis-le ici."
                };
                let picked = ui
                    .add_enabled_ui(!status.outputs.is_empty() || device, |ui| {
                        choice_card(ui, device || other, "Un câble virtuel (VB-Cable)", cable_text, |ui| {
                            let target = match &mut s.cable_device {
                                Cable::Device(d) => d,
                                _ => &mut pending,
                            };
                            cable_device_combo(ui, target, &status.outputs);
                            if !is_virtual_cable(&target.id) {
                                hint(ui, "Choisis la sortie de ton câble : tout ce qu’elle reçoit part vers les autres, pas vers tes enceintes.");
                            }
                        })
                    })
                    .inner;
                if picked {
                    match &cable_name {
                        Some(n) => s.cable_device = Cable::Device(Device::named(n)),
                        None => other = true,
                    }
                }
                if pending != Device::default() {
                    s.cable_device = Cable::Device(std::mem::take(&mut pending));
                    other = false;
                }
                ui.add_space(8.0);
                if choice_card(
                    ui,
                    s.cable_device == Cable::Off && !other,
                    "Seulement dans mon casque",
                    "Rien n’est envoyé aux autres : tu es le seul à entendre les sons.",
                    |_| {},
                ) {
                    s.cable_device = Cable::Off;
                    other = false;
                }
                if filter || device {
                    ui.add_space(8.0);
                    hint(ui, "Dans Discord, coupe la suppression de bruit (Krisp) : elle prend la musique pour du bruit et l’efface. Celle de Bruitage, plus bas, ne touche qu’à ta voix.");
                }

                group(ui, "Ma voix", "Ce qui touche ta voix, pas les sons.");
                card(ui, |ui| {
                    if device {
                        toggle_row(ui, &mut s.mic_enabled, "Mélanger ma voix dans le micro virtuel", "");
                        field_label(ui, "Micro");
                        device_combo(ui, "mic", &mut s.mic_device, &status.inputs, "Micro par défaut de Windows");
                        rule(ui);
                    }
                    toggle_row(ui, &mut s.mic_noise_suppression, "Réduire le bruit de ma voix", "Ventilateur, clavier, souffle.");
                    if s.mic_noise_suppression {
                        let effect = match s.noise_strength {
                            0 => "Le bruit est atténué, le micro reste toujours ouvert. 20 ms de retard.",
                            1 => "Le micro se ferme quand tu ne parles pas. 60 ms de retard.",
                            _ => "Se ferme aussi sur le clavier et le souffle. Baisse d’un cran si ta voix est coupée. 60 ms de retard.",
                        };
                        field_label(ui, "Force");
                        segmented(ui, &mut s.noise_strength, &["Douce", "Moyenne", "Forte"], "Force de la réduction de bruit");
                        hint(ui, effect);
                        if filter {
                            if filter_status.as_ref().is_some_and(|st| st.outdated) {
                                hint(ui, "Mets d’abord le filtre à jour, plus haut.");
                            } else {
                                hint(ui, "Active tant que Bruitage est ouvert.");
                            }
                        }
                    }
                    rule(ui);
                    toggle_row(ui, &mut s.ducking, "Baisser les sons et l’appli rejouée quand je parle", "");
                });

                group(ui, "Lecture des sons", "Ce que tu entends, et ce qui se passe quand tu lances un son.");
                card(ui, |ui| {
                    field_label(ui, "Ce que tu entends, dans");
                    device_combo(ui, "monitor", &mut s.monitor_device, &status.outputs, "Sortie par défaut de Windows");
                    rule(ui);
                    field_label(ui, "Quand on relance un son qui joue déjà");
                    combo("default-mode").selected_text(s.default_mode.label()).width(ui.available_width()).show_ui(ui, |ui| {
                        for m in MODES {
                            ui.selectable_value(&mut s.default_mode, m, m.label());
                        }
                    });
                    rule(ui);
                    toggle_row(ui, &mut s.exclusive, "Un seul son à la fois", "Un nouveau son coupe les autres, comme dans Soundpad.");
                    rule(ui);
                    toggle_row(ui, &mut s.normalize, "Égaliser le volume des sons", "Les sons trop forts sont baissés, les faibles remontés.");
                    rule(ui);
                    egui::CollapsingHeader::new("Options avancées").show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Sons simultanés au maximum").color(TEXT_2));
                            ui.add(egui::DragValue::new(&mut s.max_voices).range(1..=64));
                        });
                    });
                });

                group(ui, "Raccourcis clavier globaux", "Ils marchent partout, même en jeu. Ceux de chaque son se règlent sur le son.");
                card(ui, |ui| {
                    Grid::new("global-hotkeys").num_columns(3).spacing(vec2(12.0, 8.0)).show(ui, |ui| {
                        for a in GlobalAction::ALL {
                            ui.label(RichText::new(a.label()).color(TEXT));
                            if hotkey_button(ui, s.hotkeys.get(a).as_ref(), capturing == Some(a), a.label()) {
                                capture = Some(a);
                            }
                            if s.hotkeys.get(a).is_some() && ui.button("Effacer").clicked() {
                                *s.hotkeys.get_mut(a) = None;
                            }
                            ui.end_row();
                        }
                    });
                    if let Some(e) = &self.settings_error {
                        ui.label(RichText::new(e).color(DANGER));
                    }
                    if capturing.is_some() {
                        hint(ui, "Échap pour annuler.");
                    }
                });
                ui.add_space(8.0);
                hint(ui, "La touche choisie n’arrive plus aux autres applis tant que Bruitage est ouvert. Préfère le pavé numérique, Pause, F13 à F24 ou une combinaison avec Ctrl ou Alt.");

                group(ui, "Général", "");
                card(ui, |ui| {
                    toggle_row(ui, &mut s.close_to_tray, "Fermer la fenêtre la range dans la zone de notification", "Les raccourcis restent actifs. Clic droit sur l’icône pour quitter pour de bon.");
                    rule(ui);
                    toggle_row(ui, &mut autostart, "Lancer avec Windows", "Rangé dans la zone de notification.");
                    rule(ui);
                    if crate::installer::offered() {
                        ui.label(RichText::new("Installer Bruitage").family(strong()).color(TEXT));
                        hint(ui, "Sur cet ordinateur, pour ton compte : menu Démarrer, liste des applications, mises à jour depuis l’appli.");
                        install = ui.button("Installer…").clicked();
                        rule(ui);
                    } else if crate::installer::installed() {
                        hint(ui, "Bruitage est installé. Pour le désinstaller : Paramètres de Windows, Applications installées.");
                        rule(ui);
                    } else if crate::installer::installed_elsewhere() {
                        hint(ui, "Bruitage est déjà installé : ouvre-le depuis le menu Démarrer. Cet exe-ci peut être supprimé.");
                        rule(ui);
                    }
                    ui.label(RichText::new("Bibliothèque").family(strong()).color(TEXT));
                    hint(ui, "Les sons, catégories et raccourcis de Soundpad. Son fichier est seulement lu, jamais modifié.");
                    import = ui.button("Importer depuis Soundpad").clicked();
                    let missing = snap.missing.len();
                    if missing > 0 {
                        rule(ui);
                        ui.label(format!("{missing} son{} introuvable{0} : fichier déplacé, renommé ou supprimé.", if missing > 1 { "s" } else { "" }));
                        find = ui.button("Chercher dans un dossier…").on_hover_text("Retrouve les fichiers déplacés, d’après leur nom").clicked();
                    }
                    rule(ui);
                    hint(ui, &format!("Ta bibliothèque : {}. Celle d’avant le dernier lancement est gardée dans library.json.bak.", crate::store::data_dir().join("library.json").display()));
                    rule(ui);
                    ui.label(RichText::new("Mises à jour").family(strong()).color(TEXT));
                    let found = lock(&self.core.update).as_ref().map(|r| r.version.clone());
                    match (crate::state::VERSION, found) {
                        (None, _) => hint(ui, "Cette version est compilée depuis les sources : elle ne se met pas à jour toute seule."),
                        (Some(now), Some(version)) => {
                            hint(ui, &format!("Bruitage {version} est disponible. Tu as la version {now}."));
                            update = ui.button("Mettre à jour…").clicked();
                        }
                        (Some(now), None) => {
                            hint(ui, &format!("Bruitage {now}. Il cherche une nouvelle version au lancement, puis toutes les six heures."));
                            let checking = self.core.checking_update();
                            let text = if checking { "Vérification…" } else { "Vérifier maintenant" };
                            check = ui.add_enabled(!checking, Button::new(text)).clicked();
                        }
                    }
                });
                ui.add_space(4.0);
            });
            ui.add_space(14.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                close = primary(ui, "Fermer").clicked();
            });
        });

        self.settings_other = other;
        if s != before {
            let audio = s.monitor_device != before.monitor_device
                || s.cable_device != before.cable_device
                || s.mic_device != before.mic_device
                || s.mic_enabled != before.mic_enabled
                || s.mic_noise_suppression != before.mic_noise_suppression
                || s.noise_strength != before.noise_strength
                || s.ducking != before.ducking;
            let hotkeys = s.hotkeys != before.hotkeys;
            let to_filter = s.cable_device == Cable::Filter && before.cable_device != Cable::Filter;
            self.core.engine.set_normalize(s.normalize);
            self.core.engine.set_max_voices(s.max_voices as usize);
            self.core.edit(|lib| lib.settings = s);
            self.core.save();
            if audio {
                self.core.configure_audio();
            }
            if hotkeys {
                self.core.apply_hotkeys();
            }
            if to_filter {
                let core = self.core.clone();
                std::thread::spawn(move || core.refresh_filter());
            }
        }
        if let Some(a) = capture {
            self.settings_error = None;
            self.start_capture(Target::Global(a));
        }
        if autostart != self.autostart {
            match crate::autostart::set(autostart) {
                Ok(()) => self.autostart = autostart,
                Err(e) => self
                    .core
                    .toast(format!("Lancement avec Windows : {e}"), true),
            }
        }
        if let Some(action) = filter_action {
            self.core.run_filter(action);
        }
        if install {
            self.confirm = Some(Confirm::Install);
        }
        if check {
            self.core.check_update_now();
        }
        if update {
            // One window at a time: the settings step aside for the update's.
            self.settings = false;
            self.update_open = true;
        }
        if import {
            self.import_soundpad();
        }
        if find {
            self.find_missing();
        }
        if close || self.escape(ctx) {
            if capturing.is_some() {
                self.finish_capture(None);
            }
            self.settings = false;
        }
    }

    // ---------- Adding from a link ----------

    fn link_ui(&mut self, ctx: &Context) {
        let escape = self.escape(ctx);
        let category = self.view_category();
        let Some(d) = self.link.as_mut() else { return };
        if let Some(rx) = &d.pending {
            match rx.try_recv() {
                Ok(Ok(title)) => {
                    self.core.toast(format!("« {title} » ajouté"), false);
                    self.link = None;
                    return;
                }
                Ok(Err(e)) => {
                    d.error = Some(e);
                    d.pending = None;
                }
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(100))
                }
                Err(TryRecvError::Disconnected) => {
                    d.error = Some("téléchargement interrompu".into());
                    d.pending = None;
                }
            }
        }
        let busy = d.pending.is_some();
        let (mut add, mut cancel) = (false, false);
        let dir = crate::store::sounds_dir();
        Modal::new(Id::unique("link")).frame(dialog_frame()).backdrop_color(egui::Color32::from_black_alpha(150)).show(ctx, |ui| {
            ui.set_width(480.0);
            ui.label(RichText::new("Ajouter depuis un lien").heading());
            ui.add_space(12.0);
            field_label(ui, "Lien du son");
            let edit = ui.add_enabled(
                !busy,
                TextEdit::singleline(&mut d.url).hint_text("https://tuna.voicemod.net/sound/…").desired_width(f32::INFINITY),
            );
            if std::mem::take(&mut d.focus) {
                edit.request_focus();
            }
            add = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            ui.add_space(2.0);
            hint(
                ui,
                &format!(
                    "Une page de son Voicemod Tuna ou MyInstants, ou un lien direct vers un fichier audio. Le son est enregistré dans {}.",
                    dir.display()
                ),
            );
            ui.horizontal(|ui| {
                if ui.link("Parcourir Voicemod Tuna").clicked() {
                    crate::open_url("https://tuna.voicemod.net/sounds/");
                }
                if ui.link("Parcourir MyInstants").clicked() {
                    crate::open_url("https://www.myinstants.com/");
                }
            });
            if let Some(e) = &d.error {
                ui.add(egui::Label::new(RichText::new(e).color(DANGER)).wrap());
            }
            ui.add_space(14.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if busy {
                    ui.label(RichText::new("Téléchargement…").color(TEXT_2));
                    ui.spinner();
                } else {
                    add |= ui.add_enabled_ui(!d.url.trim().is_empty(), |ui| primary(ui, "Ajouter")).inner.clicked();
                    cancel = ui.button("Annuler").clicked();
                }
            });
        });
        if cancel || escape {
            self.link = None; // a download under way still ends with a toast
            return;
        }
        if add && !busy && !d.url.trim().is_empty() {
            d.error = None;
            d.pending = Some(self.core.add_link(d.url.trim().to_string(), category));
        }
    }

    // ---------- Category hotkey ----------

    fn category_hotkey_ui(&mut self, ctx: &Context, lib: &Library) {
        let capturing = self
            .capture
            .as_ref()
            .is_some_and(|c| c.target == Target::Category);
        let escape = self.escape(ctx);
        let Some(d) = &self.category_hotkey else {
            return;
        };
        let Some(category) = lib.categories.iter().find(|c| c.id == d.id) else {
            self.category_hotkey = None; // removed meanwhile
            return;
        };
        let (mut capture, mut clear, mut close) = (false, false, false);
        Modal::new(Id::unique("category-hotkey"))
            .frame(dialog_frame())
            .backdrop_color(egui::Color32::from_black_alpha(150))
            .show(ctx, |ui| {
                ui.set_width(420.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("Raccourci de « {} »", category.name)).heading(),
                    )
                    .wrap(),
                );
                ui.add_space(4.0);
                hint(
                    ui,
                    "Il joue un des sons de la catégorie au hasard, jamais deux fois le même de suite.",
                );
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    capture = hotkey_button(
                        ui,
                        category.hotkey.as_ref(),
                        capturing,
                        "Raccourci : un son au hasard",
                    );
                    clear = category.hotkey.is_some() && ui.button("Effacer").clicked();
                });
                if let Some(e) = &d.error {
                    ui.label(RichText::new(e).color(DANGER));
                }
                ui.add_space(16.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    close = primary(ui, "Fermer").clicked();
                });
            });
        if capture {
            if let Some(d) = &mut self.category_hotkey {
                d.error = None;
            }
            self.start_capture(Target::Category);
        }
        if clear {
            let id = category.id.clone();
            self.core.edit(|lib| {
                if let Some(c) = lib.categories.iter_mut().find(|c| c.id == id) {
                    c.hotkey = None;
                }
            });
            self.core.save();
            self.core.apply_hotkeys();
        }
        if close || escape {
            if capturing {
                self.finish_capture(None);
            }
            self.category_hotkey = None;
        }
    }

    // ---------- Confirmation ----------

    fn confirm_ui(&mut self, ctx: &Context) {
        let Some(c) = &self.confirm else { return };
        // How many of the sounds to remove are clips, whose files go with them.
        let clips = match c {
            Confirm::RemoveSounds { ids, .. } => {
                let dir = crate::store::clips_dir();
                self.core.read(|l| {
                    ids.iter()
                        .filter_map(|id| l.sound(id))
                        .filter(|s| crate::store::is_in(&s.path, &dir))
                        .count()
                })
            }
            _ => 0,
        };
        let (title, text, verb) = match c {
            Confirm::RemoveCategory { name, .. } => (
                format!("Supprimer la catégorie « {name} » ?"),
                "Ses sons restent dans la bibliothèque.",
                "Supprimer",
            ),
            Confirm::RemoveProfile { name, .. } => (
                format!("Supprimer le profil « {name} » ?"),
                "Ses sons restent dans la bibliothèque. Le mixage en cours ne change pas, sauf si c’est le profil en cours : « Par défaut » reprend alors le sien.",
                "Supprimer",
            ),
            Confirm::RemoveSounds { ids, label } => (
                format!("Retirer {label} de la bibliothèque ?"),
                match (clips, ids.len()) {
                    (0, 1) => "Le fichier audio reste sur le disque.",
                    (0, _) => "Les fichiers audio restent sur le disque.",
                    (1, 1) => "Ce clip sera effacé du disque, c’est définitif.",
                    (n, all) if n == all => "Ces clips seront effacés du disque, c’est définitif.",
                    _ => {
                        "Les clips de « Garder 15 s » seront effacés du disque, c’est définitif. Les autres fichiers restent."
                    }
                },
                "Retirer",
            ),
            Confirm::ShareSounds { ids } => (
                format!("Partager {} sons avec tes amis ?", ids.len()),
                "Ils seront ajoutés à la bibliothèque en ligne.",
                "Partager",
            ),
            Confirm::Install => (
                "Installer Bruitage ?".to_string(),
                "Bruitage se copie dans ton profil (sans droits administrateur), s’ajoute au menu Démarrer et à la liste des applications installées, puis se relance. Les mises à jour se font alors depuis l’appli. Ta bibliothèque et tes réglages ne bougent pas ; le fichier téléchargé reste où il est, tu pourras le supprimer.",
                "Installer",
            ),
        };
        let fill = match c {
            Confirm::ShareSounds { .. } | Confirm::Install => ACCENT,
            _ => DANGER,
        };
        let (mut yes, mut no) = (false, false);
        Modal::new(Id::unique("confirm"))
            .frame(dialog_frame())
            .backdrop_color(egui::Color32::from_black_alpha(150))
            .show(ctx, |ui| {
                ui.set_width(380.0);
                ui.add(egui::Label::new(RichText::new(title).heading()).wrap());
                ui.add_space(4.0);
                ui.label(RichText::new(text).color(TEXT_2));
                ui.add_space(16.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    yes = ui
                        .add(
                            Button::new(RichText::new(verb).color(ACCENT_TEXT).family(strong()))
                                .fill(fill)
                                .stroke(Stroke::NONE),
                        )
                        .clicked();
                    no = ui.button("Annuler").clicked();
                });
            });
        if no || ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.confirm = None;
            return;
        }
        if !yes {
            return;
        }
        match self.confirm.take() {
            Some(Confirm::RemoveCategory { id, .. }) => {
                let had_hotkey = self.core.edit(|lib| {
                    let had = lib
                        .categories
                        .iter()
                        .any(|c| c.id == id && c.hotkey.is_some());
                    lib.categories.retain(|c| c.id != id);
                    had
                });
                if self.view == View::Category(id) {
                    self.set_view(View::All);
                }
                self.core.save_now();
                if had_hotkey {
                    self.core.apply_hotkeys();
                }
            }
            Some(Confirm::RemoveProfile { id, .. }) => self.core.remove_profile(&id),
            Some(Confirm::RemoveSounds { ids, .. }) => {
                self.editor = None;
                self.core.remove_sounds(&ids);
            }
            Some(Confirm::ShareSounds { ids }) => {
                let sounds = self
                    .core
                    .read(|l| ids.iter().filter_map(|id| l.sound(id)).cloned().collect());
                self.core.share_all(sounds);
                self.selected.clear();
            }
            Some(Confirm::Install) => self.core.install_app(),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cut_is_kept_only_when_there_is_one() {
        let library = crate::model::normalize_library(&serde_json::Value::Null);
        let mut ed = Editor::open(&Sound::new("a.wav"), &library);
        assert_eq!(ed.cut(None), (0.0, None));
        assert_eq!(ed.cut(Some(3.0)), (0.0, None), "listened to after opening");
        ed.end = 3.0;
        assert_eq!(ed.cut(Some(3.0)), (0.0, None));
        (ed.start, ed.end) = (0.5, 2.0);
        assert_eq!(ed.cut(Some(3.0)), (0.5, Some(2.0)));
    }
}
