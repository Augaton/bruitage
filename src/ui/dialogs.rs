// The sound editor, the settings, and confirmations.
use std::sync::mpsc::{Receiver, TryRecvError};

use eframe::egui::{
    self, Button, Context, Frame, Grid, Id, Key, Margin, Modal, RichText, ScrollArea, Stroke,
    TextEdit, Ui, vec2,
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
    Action, Cable, Device, GlobalAction, Library, Mode, Sound, filter_message, is_virtual_cable,
    resolve_device,
};
use crate::state::{Snapshot, lock};

pub struct Editor {
    pub id: String,
    title: String,
    volume: f32,
    rate: f32,
    start: f32,
    end: f32, // the whole length: not cut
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
    RemoveSounds { ids: Vec<String>, label: String }, // label: "« title »", or "12 sons"
    ShareSounds { ids: Vec<String> },
}

fn dialog_frame() -> Frame {
    Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0, LINE_STRONG))
        .corner_radius(10)
        .inner_margin(Margin::same(22))
        .shadow(egui::Shadow {
            offset: [0, 10],
            blur: 32,
            spread: 0,
            color: egui::Color32::from_black_alpha(150),
        })
}

#[derive(Clone, Copy, PartialEq)]
pub enum SettingsTab {
    Audio,
    Voice,
    Playback,
    Hotkeys,
    General,
}

const TABS: [(SettingsTab, &str); 5] = [
    (SettingsTab::Audio, "Audio"),
    (SettingsTab::Voice, "Ma voix"),
    (SettingsTab::Playback, "Lecture"),
    (SettingsTab::Hotkeys, "Raccourcis"),
    (SettingsTab::General, "Général"),
];

fn section(ui: &mut Ui, title: &str) {
    ui.add_space(18.0);
    ui.label(RichText::new(title).family(strong()).size(15.0).color(TEXT));
    ui.add_space(2.0);
}

const MODES: [Mode; 3] = [Mode::Overlap, Mode::Restart, Mode::Toggle];

fn hotkey_button(ui: &mut Ui, hotkey: Option<&String>, capturing: bool, label: &str) -> bool {
    let text = if capturing {
        RichText::new("Appuie sur une touche (Échap : annuler)").color(ACCENT)
    } else if let Some(h) = hotkey {
        RichText::new(format_accelerator(h)).family(strong())
    } else {
        RichText::new("Définir un raccourci").color(TEXT_3)
    };
    let stroke = Stroke::new(1.0, if capturing { ACCENT } else { LINE });
    ui.add(Button::new(text).min_size(vec2(250.0, 30.0)).stroke(stroke))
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

fn cable_combo(ui: &mut Ui, cable: &mut Cable, names: &[String]) {
    const FILTER: &str = "Mon micro, avec le filtre (comme Soundpad)";
    let current = match cable {
        Cable::Device(d) => resolve_device(names, d).filter(|n| !n.is_empty()),
        _ => None,
    };
    let text = match (&cable, &current) {
        (Cable::Filter, _) => FILTER.to_string(),
        (_, Some(n)) => n.clone(),
        _ => "Désactivé".to_string(),
    };
    combo("cable")
        .selected_text(text)
        .width(ui.available_width())
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(*cable != Cable::Filter && current.is_none(), "Désactivé")
                .clicked()
            {
                *cable = Cable::Off;
            }
            if ui
                .selectable_label(*cable == Cable::Filter, FILTER)
                .clicked()
            {
                *cable = Cable::Filter;
            }
            for n in names {
                if ui
                    .selectable_label(current.as_ref() == Some(n), n)
                    .clicked()
                {
                    *cable = Cable::Device(Device::named(n));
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
        if self.confirm.is_some() {
            self.confirm_ui(ctx);
        }
        if self.app_picker {
            self.app_picker_ui(ctx);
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
        let (mut picked, mut close) = (None, false);
        Modal::new(Id::unique("app-picker")).frame(dialog_frame()).backdrop_color(egui::Color32::from_black_alpha(150)).show(ctx, |ui| {
            ui.set_width(496.0);
            ui.label(RichText::new("Quelle appli diffuser ?").heading());
            ui.add_space(4.0);
            hint(
                ui,
                "Bruitage rejoue tout le son de l’appli choisie, pas celui d’une seule fenêtre. Évite ton logiciel d’appel : les autres s’entendraient eux-mêmes.",
            );
            ui.add_space(12.0);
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
                            if app_tile(ui, &a.label(), &a.title, icon.as_ref(), on).clicked() {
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
        if let Some(exe) = picked {
            // Sending already: what the others hear changes at once.
            if self.core.app_source().is_some() {
                self.core.set_app_source(Some(exe.clone()));
            }
            self.app_choice = Some(exe);
            self.app_picker = false;
        } else if close || escape {
            self.app_picker = false;
        }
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
        let mut find = false;
        let (filter_status, busy) = {
            let f = lock(&self.core.filter);
            (f.status.clone(), f.busy)
        };
        let live = self.core.engine.filter_live();
        let (mut close, mut import, mut capture, mut filter_action) = (false, false, None, None);
        // The same height on every tab, so the dialog does not jump; less in a small window.
        let height = (ctx.content_rect().height() - 200.0).clamp(200.0, 420.0);
        let mut tab = self.settings_tab;
        Modal::new(Id::unique("settings")).frame(dialog_frame()).backdrop_color(egui::Color32::from_black_alpha(150)).show(ctx, |ui| {
            ui.set_width(560.0);
            ui.label(RichText::new("Réglages").heading());
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                for (t, name) in TABS {
                    ui.selectable_value(&mut tab, t, name);
                }
            });
            ui.separator();
            ScrollArea::vertical().id_salt(tab as u8).min_scrolled_height(height).max_height(height).auto_shrink(false).show(ui, |ui| {
                ui.set_width(548.0);
                ui.add_space(6.0);
                let filter = s.cable_device == Cable::Filter;

                if tab == SettingsTab::Audio {
                    field_label(ui, "Casque : ce que tu entends");
                    device_combo(ui, "monitor", &mut s.monitor_device, &status.outputs, "Sortie par défaut de Windows");
                    ui.add_space(8.0);
                    field_label(ui, "Envoi aux autres : ce que Discord et les jeux entendent");
                    cable_combo(ui, &mut s.cable_device, &status.outputs);
                    let cable_found = status.outputs.iter().any(|n| is_virtual_cable(n));
                    hint(
                        ui,
                        if filter {
                            "Windows ajoute les sons à ton vrai micro : dans Discord, garde ton micro habituel. Coupe la suppression de bruit de Discord (Krisp), sinon elle efface la musique : celle de Bruitage, dans l’onglet Ma voix, ne touche qu’à ta voix."
                        } else if cable_found {
                            "Dans Discord : Paramètres, Voix et vidéo, Périphérique d’entrée : « CABLE Output (VB-Audio Virtual Cable) ». Coupe aussi la suppression de bruit de Discord, sinon elle efface la musique."
                        } else {
                            "Aucun câble virtuel trouvé. Choisis plutôt « Mon micro, avec le filtre », ou installe VB-Cable (gratuit, vb-audio.com), redémarre le PC, puis choisis ici « CABLE Input »."
                        },
                    );
                    if filter {
                        ui.add_space(6.0);
                        Frame::new().fill(SURFACE_2).corner_radius(RADIUS).inner_margin(Margin::same(12)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let text = if busy { "Windows demande l’autorisation dans sa fenêtre de contrôle de compte…".to_string() } else { filter_message(filter_status.as_ref(), live) };
                            ui.add(egui::Label::new(RichText::new(text).color(TEXT_2)).wrap());
                            if let Some(st) = filter_status.as_ref().filter(|st| st.ok) {
                                let can_install = st.eligible.iter().any(|n| !st.installed.contains(n));
                                let can_remove = !st.installed.is_empty() || st.dll;
                                ui.add_space(4.0);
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
                        });
                    }

                }
                if tab == SettingsTab::Voice {
                    if !filter {
                        ui.checkbox(&mut s.mic_enabled, "Mélanger ma voix dans le micro virtuel");
                        field_label(ui, "Micro");
                        device_combo(ui, "mic", &mut s.mic_device, &status.inputs, "Micro par défaut de Windows");
                    }
                    ui.checkbox(&mut s.mic_noise_suppression, "Réduction de bruit sur ma voix");
                    if s.mic_noise_suppression {
                        let (name, effect) = match s.noise_strength {
                            0 => ("douce", "Le bruit est atténué, le micro reste toujours ouvert. 20 ms de retard."),
                            1 => ("moyenne", "Le micro se ferme quand tu ne parles pas. 60 ms de retard."),
                            _ => ("forte", "Se ferme aussi sur le clavier et le souffle. Baisse d’un cran si ta voix est coupée. 60 ms de retard."),
                        };
                        field_label(ui, &format!("Force   {name}"));
                        let mut strength = f32::from(s.noise_strength);
                        if slider(ui, &mut strength, 0.0..=2.0, 220.0, "Force de la réduction de bruit").changed() {
                            s.noise_strength = strength.round() as u8;
                        }
                        hint(ui, effect);
                    }
                    if filter && s.mic_noise_suppression {
                        if filter_status.as_ref().is_some_and(|st| st.outdated) {
                            hint(ui, "Mets d’abord le filtre à jour, dans l’onglet Audio.");
                        } else {
                            hint(ui, "Active tant que Bruitage est ouvert.");
                        }
                    }
                    ui.checkbox(&mut s.ducking, "Baisser les sons et l’appli rejouée quand je parle");
                }
                if tab == SettingsTab::Playback {
                    field_label(ui, "Quand on relance un son qui joue déjà");
                    combo("default-mode").selected_text(s.default_mode.label()).width(ui.available_width()).show_ui(ui, |ui| {
                        for m in MODES {
                            ui.selectable_value(&mut s.default_mode, m, m.label());
                        }
                    });
                    ui.checkbox(&mut s.exclusive, "Un seul son à la fois : un nouveau son coupe les autres (comme Soundpad)");
                    ui.checkbox(&mut s.normalize, "Égaliser le volume des sons (les sons trop forts sont baissés, les faibles remontés)");
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Sons simultanés au maximum").color(TEXT_2));
                        ui.add(egui::DragValue::new(&mut s.max_voices).range(1..=64));
                    });
                }
                if tab == SettingsTab::Hotkeys {
                    Grid::new("global-hotkeys").num_columns(3).spacing(vec2(12.0, 6.0)).show(ui, |ui| {
                        for a in GlobalAction::ALL {
                            ui.label(RichText::new(a.label()).color(TEXT_2));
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
                    hint(
                        ui,
                        "Un raccourci global marche partout, même en jeu, mais sa touche n’arrive plus aux autres applis. Préfère le pavé numérique, Pause, F13 à F24 ou une combinaison avec Ctrl ou Alt.",
                    );
                }
                if tab == SettingsTab::General {
                    ui.checkbox(&mut s.close_to_tray, "Fermer la fenêtre la range dans la zone de notification : les raccourcis restent actifs");
                    ui.checkbox(&mut autostart, "Lancer avec Windows, rangé dans la zone de notification");
                    hint(ui, "Clic droit sur l’icône de la zone de notification pour quitter pour de bon.");

                    section(ui, "Bibliothèque");
                    hint(ui, "Les sons, catégories et raccourcis de Soundpad. Son fichier est seulement lu, jamais modifié.");
                    import = ui.button("Importer depuis Soundpad").clicked();
                    let missing = snap.missing.len();
                    if missing > 0 {
                        ui.add_space(6.0);
                        hint(ui, &format!("{missing} son{} introuvable{0} : fichier déplacé, renommé ou supprimé.", if missing > 1 { "s" } else { "" }));
                        find = ui.button("Chercher dans un dossier…").on_hover_text("Retrouve les fichiers déplacés, d’après leur nom").clicked();
                    }
                    ui.add_space(6.0);
                    hint(ui, &format!("Ta bibliothèque : {}. Celle d’avant le dernier lancement est gardée dans library.json.bak.", crate::store::data_dir().join("library.json").display()));
                    if let Some(v) = crate::state::VERSION {
                        hint(ui, &format!("Bruitage {v}"));
                    }
                }
                ui.add_space(4.0);
            });
            ui.add_space(14.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                close = primary(ui, "Fermer").clicked();
            });
        });

        self.settings_tab = tab;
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
        };
        let fill = match c {
            Confirm::ShareSounds { .. } => ACCENT,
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
