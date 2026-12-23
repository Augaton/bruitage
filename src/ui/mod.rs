// The window: search and actions on top, categories on the left, the sounds (or the friends'
// shared library) in the middle. At the bottom, what is playing (only while something is), then
// everything that goes into your microphone and the volumes.
mod bar;
mod capture;
mod dialogs;
mod mixer;
mod online;
mod panel;
mod sound_panel;
mod strips;
mod theme;
mod tray;
mod updater;
mod widgets;
mod wizard;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use eframe::egui::{
    self, Align, Align2, CentralPanel, Context, CursorIcon, Frame, Id, Key, KeyboardShortcut,
    Label, Layout, Margin, Modifiers, Panel, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind,
    TextEdit, TextureHandle, Ui, ViewportCommand, pos2, vec2,
};

use crate::appicon;
use crate::audio::engine::Status;
use crate::audio::loopback::AppSource;
use crate::audio::mixer::{BUSES, VoiceInfo};
use crate::filter::FilterAction;
use crate::images;
use crate::keys;
use crate::model::{
    Cable, Category, DEFAULT_PROFILE, Library, MAX_EXTRA_MICS, Sound, reorder, search_key,
};
use crate::state::{Core, Snapshot, Toast, lock};
use crate::store;
use capture::Capture;
use dialogs::{CategoryHotkey, Confirm, Editor, LinkDialog, ProfileDialog};
use theme::*;
pub use tray::wake_running;
use widgets::*;

pub fn window_icon() -> egui::IconData {
    egui::IconData {
        rgba: app_icon(64),
        width: 64,
        height: 64,
    }
}

#[derive(Clone, PartialEq)]
enum View {
    All,
    Favorites,
    Category(String),
    Online,
    /// The mixing console: not sounds either, see panel.rs and mixer.rs.
    Mixer,
}

#[derive(Clone, Copy, PartialEq)]
enum Sort {
    Manual, // the order of the library, or of the category; sounds are dragged to change it
    Title,
    Plays,
}

impl Sort {
    fn label(self) -> &'static str {
        match self {
            Sort::Manual => "Mon ordre",
            Sort::Title => "Titre",
            Sort::Plays => "Les plus joués",
        }
    }
}

/// A sound being dragged to a new place in the grid.
struct Drag {
    id: String,
    title: String,
    target: Option<(String, bool)>, // the sound it goes next to, after it (true) or before
}

pub struct App {
    core: Arc<Core>,
    view: View,
    query: String,
    sort: Sort,
    new_category: String,
    adding_category: bool,     // the field to name a new category is open
    open_voices: HashSet<u64>, // voices whose volume, speed and loop are shown
    editor: Option<Editor>,
    settings: bool,
    update_open: bool,           // the update's window
    update_seen: Option<String>, // the version the user was told about, in the window or by the tray
    settings_opened: u32,        // times opened: a new page of settings starts at its top
    settings_other: bool, // choosing the output of a cable Bruitage does not know: nothing saved yet
    settings_error: Option<String>,
    autostart: bool, // read from the registry when the settings open
    confirm: Option<Confirm>,
    link: Option<LinkDialog>,
    category_hotkey: Option<CategoryHotkey>,
    profile: Option<ProfileDialog>,
    capture: Option<Capture>,
    toasts: Vec<Toast>,
    meter: f32,
    mic_meter: f32,                      // your voice, with a virtual cable
    extra_meters: [f32; MAX_EXTRA_MICS], // the added microphones
    sounds_meter: f32,
    app_meter: f32,
    out_meters: [f32; BUSES], // what leaves each output
    apps: Vec<AppSource>,     // the open applications, read while the picker is open
    apps_read: f64,           // when (egui time)
    app_picker: bool,
    app_icons: HashMap<String, Option<TextureHandle>>, // by exe, lower case: None if unreadable
    app_choice: Option<String>,
    covers: HashMap<PathBuf, Option<TextureHandle>>, // pictures loaded for drawing
    invitation: String,                              // to the shared library, being typed
    downloaded: (u64, HashSet<String>), // titles already fetched, as of that library revision
    seeking: HashMap<u64, f32>,         // voice id -> position (0..1) while its bar is dragged
    warm: HashSet<String>,              // sounds already decoded ahead on hover
    hover: Option<(String, f64)>,       // the sound under the pointer, since when (egui time)
    selected: HashSet<String>,          // sound ids, picked with Ctrl or Shift + click
    focus: Option<String>, // the sound played last by a click: the right column shows it
    anchor: Option<String>, // where a Shift + click range starts
    drag: Option<Drag>,
    focus_search: bool,
    snap: Arc<Snapshot>, // the library as drawn, taken again only when it changed
    rev: u64,
    visible: Vec<usize>, // indices of the sounds shown, for (revision, view, query, sort)
    visible_for: Option<(u64, View, String, Sort)>,
    tray: Option<tray::Tray>,
    quitting: Arc<AtomicBool>, // "Quitter" in the icon's menu: the window closes for real
    hide_at_start: bool,       // launched with Windows: straight to the notification area
    wizard: Option<wizard::Wizard>, // the first time, the installation, in place of the window
    // In the notification area. eframe still runs the window's frames then (winit reports no
    // occlusion on Windows): nothing is built or drawn.
    hidden: Arc<AtomicBool>,
}

impl App {
    /// The window's size at start: the installation wizard's, or the app's.
    pub fn window(wizard: bool) -> egui::ViewportBuilder {
        let window = egui::ViewportBuilder::default()
            .with_title(crate::TITLE)
            .with_icon(window_icon())
            .with_drag_and_drop(true);
        if wizard {
            window
                .with_inner_size(wizard::SIZE)
                .with_resizable(false)
                .with_decorations(false)
        } else {
            window
                .with_inner_size([1320.0, 840.0])
                .with_min_inner_size([960.0, 600.0])
        }
    }

    /// The first time, an exe that is not installed starts with the wizard, once: whatever the
    /// answer, it is not offered again. The settings keep the way.
    pub fn wants_wizard(core: &Core, start_hidden: bool) -> bool {
        !start_hidden && crate::installer::offered() && !core.read(|l| l.settings.install_offered)
    }

    pub fn new(
        cc: &eframe::CreationContext<'_>,
        core: Arc<Core>,
        start_hidden: bool,
        wizard: bool,
    ) -> App {
        theme::install(&cc.egui_ctx);
        theme::dark_title_bar(cc);
        core.start(cc.egui_ctx.clone());
        let snap = Arc::new(core.snapshot());
        if wizard {
            core.edit(|l| l.settings.install_offered = true);
            core.save();
        }
        let quitting = Arc::new(AtomicBool::new(false));
        let hidden = Arc::new(AtomicBool::new(false));
        let tray = {
            let (ctx, core) = (cc.egui_ctx.clone(), core.clone());
            let (quitting, hidden) = (quitting.clone(), hidden.clone());
            tray::start(move |command| match command {
                tray::Command::Show => {
                    hidden.store(false, Ordering::Relaxed);
                    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                    ctx.request_repaint();
                }
                tray::Command::StopAll => {
                    core.stop_all();
                    ctx.request_repaint(); // paused voices keep no repaint loop going
                }
                tray::Command::Quit => {
                    quitting.store(true, Ordering::Relaxed);
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                    ctx.request_repaint();
                }
            })
        };
        App {
            core,
            view: View::All,
            query: String::new(),
            sort: Sort::Manual,
            new_category: String::new(),
            adding_category: false,
            open_voices: HashSet::new(),
            editor: None,
            settings: false,
            update_open: false,
            update_seen: None,
            settings_opened: 0,
            settings_other: false,
            settings_error: None,
            autostart: false,
            confirm: None,
            link: None,
            category_hotkey: None,
            profile: None,
            capture: None,
            toasts: Vec::new(),
            meter: 0.0,
            mic_meter: 0.0,
            extra_meters: [0.0; MAX_EXTRA_MICS],
            sounds_meter: 0.0,
            app_meter: 0.0,
            out_meters: [0.0; BUSES],
            apps: Vec::new(),
            apps_read: 0.0,
            app_picker: false,
            app_icons: HashMap::new(),
            app_choice: None,
            covers: HashMap::new(),
            invitation: String::new(),
            downloaded: (u64::MAX, HashSet::new()),
            seeking: HashMap::new(),
            warm: HashSet::new(),
            hover: None,
            selected: HashSet::new(),
            focus: None,
            anchor: None,
            drag: None,
            focus_search: false,
            snap,
            rev: u64::MAX,
            visible: Vec::new(),
            visible_for: None,
            hide_at_start: start_hidden && tray.is_some(),
            wizard: wizard.then(wizard::Wizard::new),
            tray,
            quitting,
            hidden,
        }
    }

    fn hide(&self, ctx: &Context) {
        self.hidden.store(true, Ordering::Relaxed);
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
    }

    fn set_view(&mut self, view: View) {
        if self.view != view {
            self.selected.clear();
            self.anchor = None;
        }
        self.view = view;
    }

    /// No dialog open, no text being typed: the window's own shortcuts may act.
    fn idle(&self, ctx: &Context) -> bool {
        self.editor.is_none()
            && !self.settings
            && !self.update_open
            && self.confirm.is_none()
            && self.link.is_none()
            && self.category_hotkey.is_none()
            && self.profile.is_none()
            && self.capture.is_none()
            && ctx.memory(|m| m.focused().is_none())
    }

    /// The sounds shown, filtered and sorted again only when the library or the view changed.
    fn refresh_visible(&mut self, lib: &Library) {
        // The profile in use may put the category being looked at aside.
        if let View::Category(id) = &self.view
            && !lib.category_shown(id)
        {
            self.set_view(View::All);
        }
        let key = (self.rev, self.view.clone(), self.query.clone(), self.sort);
        if self.visible_for.as_ref() == Some(&key) {
            return;
        }
        let sounds = &lib.sounds;
        let mut list: Vec<usize> = match &self.view {
            View::All => (0..sounds.len()).collect(),
            View::Favorites => (0..sounds.len()).filter(|&i| sounds[i].favorite).collect(),
            View::Online | View::Mixer => Vec::new(), // not these sounds: see online.rs, mixer.rs
            View::Category(id) => {
                let index: HashMap<&str, usize> = sounds
                    .iter()
                    .enumerate()
                    .map(|(i, s)| (s.id.as_str(), i))
                    .collect();
                let ids = lib
                    .categories
                    .iter()
                    .find(|c| c.id == *id)
                    .map(|c| c.sound_ids.as_slice())
                    .unwrap_or_default();
                ids.iter()
                    .filter_map(|id| index.get(id.as_str()).copied())
                    .collect()
            }
        };
        let hidden = lib.hidden_sounds();
        if !hidden.is_empty() {
            list.retain(|&i| !hidden.contains(sounds[i].id.as_str()));
        }
        let q = search_key(self.query.trim());
        if !q.is_empty() {
            list.retain(|&i| search_key(&sounds[i].title).contains(&q));
        }
        match self.sort {
            Sort::Manual => {}
            Sort::Title => list
                .sort_by_cached_key(|&i| (search_key(&sounds[i].title), sounds[i].title.clone())),
            Sort::Plays => list.sort_by_key(|&i| std::cmp::Reverse(sounds[i].plays)),
        }
        self.visible = list;
        self.visible_for = Some(key);
    }

    fn view_category(&self) -> Option<String> {
        match &self.view {
            View::Category(id) => Some(id.clone()),
            _ => None,
        }
    }

    /// The picture of a file, loaded once; None while there is none to read.
    fn picture(&mut self, ctx: &Context, file: PathBuf) -> Option<TextureHandle> {
        if let Some(known) = self.covers.get(&file) {
            return known.clone();
        }
        if !file.exists() {
            return None; // not fetched yet: looked for again
        }
        let texture = images::load(&file).map(|(size, rgba)| {
            ctx.load_texture(
                "cover",
                egui::ColorImage::from_rgba_unmultiplied(size, &rgba),
                egui::TextureOptions::LINEAR,
            )
        });
        self.covers.insert(file, texture.clone());
        texture
    }

    /// The icon of an application, read from its program once. `pid` is None when it is not
    /// known to run: nothing is kept then, it is looked for again.
    fn app_icon(&mut self, ctx: &Context, exe: &str, pid: Option<u32>) -> Option<TextureHandle> {
        let key = exe.to_ascii_lowercase();
        if let Some(known) = self.app_icons.get(&key) {
            return known.clone();
        }
        let texture = appicon::of_process(pid?).map(|(size, rgba)| {
            ctx.load_texture(
                "app-icon",
                egui::ColorImage::from_rgba_unmultiplied(size, &rgba),
                egui::TextureOptions::LINEAR,
            )
        });
        self.app_icons.insert(key, texture.clone());
        texture
    }

    /// The picture of one of your sounds.
    fn sound_picture(&mut self, ctx: &Context, sound: &Sound) -> Option<TextureHandle> {
        let file = images::path(&sound.id).filter(|_| sound.image)?;
        self.picture(ctx, file)
    }

    // ---------- Top bar ----------

    /// Above the sounds: the search, and the button that adds some.
    fn top_bar(&mut self, ui: &mut Ui) {
        enum AddFrom {
            Files,
            Link,
            Soundpad,
        }
        let mut add_from = None;
        Panel::top("top")
            .exact_size(60.0)
            .show_separator_line(false)
            .frame(Frame::new().fill(BG).inner_margin(Margin::symmetric(20, 0)))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    // The button keeps its room on the right; the search takes the rest.
                    let width = (ui.available_width() - 190.0).clamp(140.0, 480.0);
                    Frame::new()
                        .fill(theme::SURFACE)
                        .stroke(Stroke::new(1.0, LINE))
                        .corner_radius(RADIUS)
                        .inner_margin(Margin::symmetric(10, 0))
                        .show(ui, |ui| {
                            ui.set_height(34.0);
                            ui.horizontal_centered(|ui| {
                                ui.label(
                                    RichText::new(I_SEARCH).font(icon_font(13.0)).color(TEXT_3),
                                );
                                let edit = ui.add(
                                    TextEdit::singleline(&mut self.query)
                                        .hint_text("Rechercher un son")
                                        .frame(Frame::NONE)
                                        .align(Align2::LEFT_CENTER)
                                        .desired_width(width - 76.0),
                                );
                                if std::mem::take(&mut self.focus_search) {
                                    edit.request_focus();
                                }
                                if edit.has_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
                                    self.query.clear();
                                }
                                let clear = ui.add_visible(
                                    !self.query.is_empty(),
                                    egui::Button::new(
                                        RichText::new(I_CLOSE).font(icon_font(10.0)).color(TEXT_3),
                                    )
                                    .frame(false),
                                );
                                if clear.on_hover_text("Effacer la recherche").clicked() {
                                    self.query.clear();
                                }
                            });
                        })
                        .response
                        .on_hover_text("Ctrl+F");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let add = add_button(ui, "Ajouter des sons");
                        let soundpad = *lock(&self.core.soundpad_count);
                        egui::Popup::menu(&add)
                            .align(egui::RectAlign::BOTTOM_END)
                            .show(|ui| {
                                ui.set_min_width(250.0);
                                if ui.button("Choisir des fichiers…").clicked() {
                                    add_from = Some(AddFrom::Files);
                                    ui.close();
                                }
                                let link =
                                    egui::Button::new("Coller un lien…").shortcut_text("Ctrl V");
                                if ui
                                    .add(link)
                                    .on_hover_text("Voicemod Tuna, MyInstants, ou un fichier audio")
                                    .clicked()
                                {
                                    add_from = Some(AddFrom::Link);
                                    ui.close();
                                }
                                ui.separator();
                                let text = if soundpad > 0 {
                                    format!("Importer depuis Soundpad ({soundpad} sons)")
                                } else {
                                    "Importer depuis Soundpad".to_string()
                                };
                                if ui.button(text).clicked() {
                                    add_from = Some(AddFrom::Soundpad);
                                    ui.close();
                                }
                            });
                    });
                });
            });
        match add_from {
            Some(AddFrom::Files) => self.pick_and_add(),
            Some(AddFrom::Link) => self.link = Some(LinkDialog::new("")),
            Some(AddFrom::Soundpad) => self.import_soundpad(),
            None => {}
        }
    }

    fn global_hint(&self, a: crate::model::GlobalAction) -> String {
        match self.core.read(|l| l.settings.hotkeys.get(a).clone()) {
            Some(k) => format!("Raccourci global : {}", keys::format_accelerator(&k)),
            None => "Un raccourci global se règle dans les réglages".into(),
        }
    }

    fn pick_and_add(&mut self) {
        let files = rfd::FileDialog::new()
            .set_title("Ajouter des sons")
            .add_filter("Audio", &store::AUDIO_EXT)
            .pick_files()
            .unwrap_or_default();
        let paths: Vec<String> = files
            .iter()
            .filter(|p| store::is_audio_path(p))
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        self.core.add_paths(&paths, self.view_category().as_deref());
    }

    pub fn import_soundpad(&mut self) {
        let mut file = store::soundpad_file();
        if !file.exists() {
            let picked = rfd::FileDialog::new()
                .set_title("Liste de sons Soundpad")
                .add_filter("Liste Soundpad", &["spl"])
                .pick_file();
            match picked {
                Some(p) => file = p,
                None => return,
            }
        }
        self.core.import_soundpad(&file);
    }

    fn open_settings(&mut self) {
        self.settings = true;
        self.settings_opened = self.settings_opened.wrapping_add(1);
        self.settings_other = false;
        self.settings_error = None;
        self.autostart = crate::autostart::enabled();
        if self.core.read(|l| l.settings.cable_device == Cable::Filter) {
            let core = self.core.clone();
            std::thread::spawn(move || core.refresh_filter());
        }
    }

    // ---------- Categories ----------

    /// The left column: where the sounds are (all, favorites, the friends' library, one
    /// category), and at the bottom the settings and the update, when there is one.
    fn sidebar(&mut self, ui: &mut Ui, snap: &Snapshot) {
        let lib = &snap.lib;
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 60.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.add_space(8.0);
                let (rect, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
                logo(ui, rect);
                ui.add_space(2.0);
                ui.label(
                    RichText::new("Bruitage")
                        .family(strong())
                        .size(16.0)
                        .color(TEXT),
                );
            },
        );
        self.profile_picker(ui, lib);
        let hidden = lib.hidden_sounds();
        let shown = |s: &&Sound| !hidden.contains(s.id.as_str());
        let favorites = lib
            .sounds
            .iter()
            .filter(shown)
            .filter(|s| s.favorite)
            .count();
        let all = (
            View::All,
            I_GRID,
            "Tous les sons",
            lib.sounds.iter().filter(shown).count(),
        );
        let fav = (View::Favorites, I_STAR_OUTLINE, "Favoris", favorites);
        let online = lock(&self.core.online).items.len();
        let shared = (View::Online, I_GLOBE, "En ligne", online);
        let mixer = (View::Mixer, I_EQUALIZER, "Mixage", 0);
        for (view, icon, name, count) in [all, fav, shared, mixer] {
            self.category_row(ui, view, Some(icon), name, count, None, false);
        }
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            ui.label(RichText::new("Catégories").color(TEXT_3).size(12.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let adding = self.adding_category;
                if icon_button(ui, I_ADD, "Nouvelle catégorie", adding).clicked() {
                    self.adding_category = !adding;
                    self.new_category.clear();
                    if !adding {
                        ui.memory_mut(|m| m.request_focus(Id::unique("new-category")));
                    }
                }
            });
        });
        if self.adding_category {
            let edit = ui.add(
                TextEdit::singleline(&mut self.new_category)
                    .id(Id::unique("new-category"))
                    .hint_text("Nom de la catégorie")
                    .char_limit(60)
                    .desired_width(f32::INFINITY),
            );
            if edit.lost_focus() {
                // Enter creates it; Escape, or a click elsewhere, drops it.
                if ui.input(|i| i.key_pressed(Key::Enter)) {
                    self.create_category();
                }
                self.adding_category = false;
                self.new_category.clear();
            }
        }
        let update = lock(&self.core.update).clone();
        // What the bottom of the column keeps for itself: the settings, and the update.
        let footer = if update.is_some() {
            34.0 + 34.0 + 6.0 + 16.0
        } else {
            34.0 + 16.0
        };
        ScrollArea::vertical()
            .auto_shrink([false, true])
            .max_height((ui.available_height() - footer).max(0.0))
            .show(ui, |ui| {
                for c in lib.categories.iter().filter(|c| lib.category_shown(&c.id)) {
                    let failed = c
                        .hotkey
                        .as_ref()
                        .is_some_and(|h| snap.failed_hotkeys.contains(h));
                    self.category_row(
                        ui,
                        View::Category(c.id.clone()),
                        None,
                        &c.name,
                        c.sound_ids.len(),
                        Some(c),
                        failed,
                    );
                }
            });
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.add_space(8.0);
            if side_button(ui, I_SETTINGS, "Réglages", self.settings).clicked() {
                self.open_settings();
            }
            if let Some(release) = update {
                ui.add_space(6.0);
                let busy = self.core.installing_update();
                // A click opens the window that says what the update does, and only then does
                // it start: closing Bruitage must not be a surprise in the middle of a call.
                let (text, hover) = match (busy, release.asset.is_some()) {
                    (true, _) => ("Mise à jour…".to_string(), "Voir où en est la mise à jour"),
                    (false, true) => (
                        format!("Mettre à jour vers {}", release.version),
                        "Voir ce que fait la mise à jour, puis la lancer",
                    ),
                    (false, false) => (
                        format!("Version {} disponible", release.version),
                        "Voir cette version sur GitHub",
                    ),
                };
                if icon_toggle(ui, I_UPDATE, &text, true)
                    .on_hover_text(hover)
                    .clicked()
                {
                    self.update_open = true;
                }
            }
        });
    }

    /// The profile in use, and the way to change it, make one or edit the one in use.
    fn profile_picker(&mut self, ui: &mut Ui, lib: &Library) {
        let active = lib.active_profile();
        let text = active.map_or("Aucun profil", |p| p.name.as_str());
        let (mut switch, mut new, mut edit) = (None, false, None);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            combo("profil")
                .selected_text(text)
                .width(ui.available_width() - 8.0)
                .show_ui(ui, |ui| {
                    for p in &lib.profiles {
                        let current = active.is_some_and(|a| a.id == p.id);
                        if ui.selectable_label(current, &p.name).clicked() && !current {
                            switch = Some(p.id.clone());
                        }
                    }
                    if !lib.profiles.is_empty() {
                        ui.separator();
                    }
                    if ui.selectable_label(false, "Nouveau profil…").clicked() {
                        new = true;
                    }
                    if let Some(p) = active.filter(|p| p.id != DEFAULT_PROFILE)
                        && ui
                            .selectable_label(false, format!("Modifier « {} »…", p.name))
                            .clicked()
                    {
                        edit = Some(p);
                    }
                })
                .response
                .on_hover_text(
                    "Un profil retient le mixage (volumes, micros ajoutés, réduction de bruit) et les catégories affichées, pour un jeu ou une soirée",
                );
        });
        ui.add_space(6.0);
        if let Some(id) = switch {
            self.core.switch_profile(&id);
        }
        if new {
            self.profile = Some(ProfileDialog::new(lib));
        } else if let Some(p) = edit {
            self.profile = Some(ProfileDialog::edit(p, lib));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn category_row(
        &mut self,
        ui: &mut Ui,
        view: View,
        icon: Option<&str>,
        name: &str,
        count: usize,
        category: Option<&Category>,
        hotkey_failed: bool,
    ) {
        let selected = self.view == view;
        let (rect, mut resp) =
            ui.allocate_exact_size(vec2(ui.available_width(), SIDE_ROW), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, name));
        if let Some(c) = category {
            resp = resp.on_hover_text("Clic droit : raccourci qui joue un de ses sons au hasard");
            resp.context_menu(|ui| {
                if ui.button("Raccourci : un son au hasard…").clicked() {
                    self.category_hotkey = Some(CategoryHotkey::new(&c.id));
                    ui.close();
                }
            });
        }
        let remove_rect =
            Rect::from_center_size(pos2(rect.right() - 16.0, rect.center().y), vec2(24.0, 24.0));
        let remove = category.map(|c| {
            ui.interact(
                remove_rect,
                Id::unique(("remove-cat", &c.id)),
                Sense::click(),
            )
            .on_hover_text("Supprimer la catégorie")
        });
        let hovered = resp.hovered() || remove.as_ref().is_some_and(|r| r.hovered());
        let p = ui.painter();
        if selected {
            p.rect_filled(rect, RADIUS, ACCENT_SOFT);
        } else if hovered {
            p.rect_filled(rect, RADIUS, SURFACE_2);
        }
        if resp.has_focus() {
            p.rect_stroke(rect, RADIUS, Stroke::new(1.5, ACCENT), StrokeKind::Inside);
        }
        let (text_color, count_color) = if selected {
            (ACCENT, ACCENT)
        } else {
            (TEXT_2, TEXT_3)
        };
        // From the right: the count (or the remove button), the hotkey, the name.
        let show_remove = hovered && remove.is_some();
        // No number for the console, nor for the friends' library before it is read.
        let no_count = view == View::Mixer || view == View::Online && count == 0;
        let mut right = if !show_remove && no_count {
            rect.right()
        } else if !show_remove {
            p.text(
                pos2(rect.right() - 10.0, rect.center().y),
                Align2::RIGHT_CENTER,
                count.to_string(),
                egui::FontId::proportional(12.0),
                count_color,
            )
            .left()
        } else {
            let r = remove.as_ref().unwrap();
            if r.hovered() {
                p.rect_filled(remove_rect, RADIUS, HOVER);
            }
            p.text(
                remove_rect.center(),
                Align2::CENTER_CENTER,
                I_CLOSE,
                icon_font(10.0),
                if r.hovered() { DANGER } else { TEXT_2 },
            );
            remove_rect.left()
        };
        if let Some(key) = category.and_then(|c| c.hotkey.as_deref()) {
            let chip = key_chip(
                ui,
                right - 6.0,
                rect.center().y,
                &keys::format_accelerator(key),
                hotkey_failed,
            );
            right = chip.left();
        }
        let mut left = rect.left() + 12.0;
        if let Some(icon) = icon {
            ui.painter().text(
                pos2(left, rect.center().y),
                Align2::LEFT_CENTER,
                icon,
                icon_font(14.0),
                text_color,
            );
            left += 26.0;
        }
        let galley = ui.painter().layout(
            name.to_string(),
            egui::FontId::proportional(14.0),
            text_color,
            right - left - 6.0,
        );
        ui.painter().galley(
            pos2(left, rect.center().y - galley.size().y / 2.0),
            galley,
            text_color,
        );
        if let (Some(r), Some(c)) = (&remove, category)
            && r.clicked()
        {
            self.confirm = Some(Confirm::RemoveCategory {
                id: c.id.clone(),
                name: c.name.clone(),
            });
        } else if resp.clicked() {
            if view == View::Online {
                self.core.online_refresh();
            }
            self.set_view(view);
        }
    }

    fn create_category(&mut self) {
        let name = self.new_category.trim().to_string();
        if name.is_empty() {
            return;
        }
        let id = self.core.edit(|lib| {
            if let Some(c) = lib
                .categories
                .iter()
                .find(|c| c.name.to_lowercase() == name.to_lowercase())
            {
                c.id.clone()
            } else {
                let c = Category {
                    id: crate::model::new_id(),
                    name,
                    sound_ids: Vec::new(),
                    hotkey: None,
                };
                let id = c.id.clone();
                lib.categories.push(c);
                id
            }
        });
        self.core.save_now();
        self.set_view(View::Category(id));
        self.new_category.clear();
    }

    // ---------- Sounds ----------

    fn grid(&mut self, ui: &mut Ui, snap: &Snapshot, voices: &[VoiceInfo], status: &Status) {
        let lib = &snap.lib;
        self.refresh_visible(lib);
        if self.view == View::Online {
            self.online(ui);
            return;
        }
        if self.view == View::Mixer {
            self.mixer_page(ui, lib, status);
            return;
        }
        if !lib.sounds.is_empty() {
            self.view_title(ui, lib);
        }
        if !self.selected.is_empty() {
            self.selection_bar(ui, lib);
        }
        if self.visible.is_empty() {
            self.empty_state(ui, lib, status);
            return;
        }
        let list: Vec<&Sound> = self.visible.iter().map(|&i| &lib.sounds[i]).collect();
        let (missing, failed) = (&snap.missing, &snap.failed_hotkeys);
        let mut counts: HashMap<&str, usize> = HashMap::new();
        let mut progress: HashMap<&str, f32> = HashMap::new(); // newest voice of each sound
        for v in voices {
            *counts.entry(&v.sound_id).or_default() += 1;
            let p = self
                .seeking
                .get(&v.id)
                .copied()
                .unwrap_or(if v.duration > 0.0 {
                    (v.position / v.duration) as f32
                } else {
                    0.0
                });
            progress.insert(&v.sound_id, p);
        }

        let width = ui.available_width() - 14.0; // room for the floating scroll bar
        let cols = (((width + GAP) / (PAD_MIN_WIDTH + GAP)).floor() as usize).max(1);
        let pad_w = (width - GAP * (cols - 1) as f32) / cols as f32;
        let rows = list.len().div_ceil(cols);
        // Sounds move by dragging only where the grid shows their own order, all of them.
        let draggable = self.sort == Sort::Manual && self.query.trim().is_empty();
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let mut target = None;
        let mut hovered = false;
        ui.spacing_mut().item_spacing.y = GAP;
        ScrollArea::vertical()
            .auto_shrink(false)
            .show_rows(ui, PAD_HEIGHT, rows, |ui, range| {
                // Held near the top or bottom edge, a dragged sound scrolls the grid.
                if self.drag.is_some()
                    && let Some(p) = pointer
                {
                    let clip = ui.clip_rect();
                    if p.y < clip.top() + 40.0 {
                        ui.scroll_with_delta(vec2(0.0, 12.0));
                    } else if p.y > clip.bottom() - 40.0 {
                        ui.scroll_with_delta(vec2(0.0, -12.0));
                    }
                }
                for row in range {
                    let (row_rect, _) =
                        ui.allocate_exact_size(vec2(width, PAD_HEIGHT), Sense::hover());
                    for (col, sound) in list.iter().skip(row * cols).take(cols).enumerate() {
                        let rect = Rect::from_min_size(
                            row_rect.min + vec2(col as f32 * (pad_w + GAP), 0.0),
                            vec2(pad_w, PAD_HEIGHT),
                        );
                        let playing = counts.get(sound.id.as_str()).copied().unwrap_or(0);
                        let picture = self.sound_picture(ui.ctx(), sound);
                        let view = Pad {
                            title: &sound.title,
                            picture: picture.as_ref(),
                            hotkey: sound.hotkey.as_deref().map(keys::format_accelerator),
                            hotkey_failed: sound
                                .hotkey
                                .as_ref()
                                .is_some_and(|h| failed.contains(h)),
                            favorite: sound.favorite,
                            missing: missing.contains(&sound.id),
                            selected: self.selected.contains(&sound.id),
                            playing,
                            progress: (playing > 0)
                                .then(|| progress.get(sound.id.as_str()).copied().unwrap_or(0.0)),
                        };
                        let (action, resp) =
                            pad(ui, rect, Id::unique(("pad", &sound.id)), &view, draggable);
                        let resp = resp.on_hover_text(&sound.title); // cut off in a small tile
                        if resp.hovered() && !view.missing {
                            hovered = true;
                            self.warm_up(ui.ctx(), sound);
                        }
                        if draggable && resp.drag_started() {
                            self.drag = Some(Drag {
                                id: sound.id.clone(),
                                title: sound.title.clone(),
                                target: None,
                            });
                        }
                        if let Some(drag) = &self.drag {
                            if drag.id == sound.id {
                                ui.painter()
                                    .rect_filled(rect, RADIUS, BG.gamma_multiply(0.6));
                            } else if let Some(p) = pointer
                                && rect.expand(GAP / 2.0).contains(p)
                            {
                                let after = p.x > rect.center().x;
                                let x = if after {
                                    rect.right() + GAP / 2.0
                                } else {
                                    rect.left() - GAP / 2.0
                                };
                                ui.painter()
                                    .vline(x, rect.y_range(), Stroke::new(3.0, ACCENT));
                                target = Some((sound.id.clone(), after));
                            }
                        }
                        match action {
                            PadAction::Play => {
                                let modifiers = ui.input(|i| i.modifiers);
                                self.click_pad(modifiers, &sound.id, &list);
                            }
                            PadAction::Edit => self.editor = Some(Editor::open(sound, lib)),
                            PadAction::None => {}
                        }
                    }
                }
            });
        if !hovered {
            self.hover = None;
        }
        if let Some(drag) = &mut self.drag {
            drag.target = target;
        }
        self.end_drag(ui.ctx());
    }

    /// A sound the pointer rests on is decoded ahead, so the click plays at once. Not one it
    /// only passes over: scrolling the grid would decode the whole library.
    fn warm_up(&mut self, ctx: &Context, sound: &Sound) {
        const REST: f64 = 0.15; // seconds
        let now = ctx.input(|i| i.time);
        match &self.hover {
            Some((id, since)) if *id == sound.id => {
                if now - since >= REST && self.warm.insert(sound.id.clone()) {
                    self.core.engine.preload(&sound.path);
                }
            }
            _ => {
                self.hover = Some((sound.id.clone(), now));
                ctx.request_repaint_after(Duration::from_secs_f64(REST));
            }
        }
    }

    /// A click on a sound plays it. With Ctrl, it goes into the selection or out of it; with
    /// Shift, every sound from the last one clicked to this one is selected.
    fn click_pad(&mut self, modifiers: Modifiers, id: &str, list: &[&Sound]) {
        if modifiers.command {
            if !self.selected.remove(id) {
                self.selected.insert(id.to_string());
            }
            self.anchor = Some(id.to_string());
        } else if modifiers.shift {
            let at = |x: &str| list.iter().position(|s| s.id == x);
            let end = at(id);
            let start = self.anchor.as_deref().and_then(at).or(end);
            if let (Some(a), Some(b)) = (start, end) {
                for s in &list[a.min(b)..=a.max(b)] {
                    self.selected.insert(s.id.clone());
                }
            }
            if self.anchor.is_none() {
                self.anchor = Some(id.to_string());
            }
        } else {
            self.focus = Some(id.to_string());
            self.core.trigger(id);
        }
    }

    /// The dragged sound follows the pointer; released, it takes its new place.
    fn end_drag(&mut self, ctx: &Context) {
        let Some(drag) = &self.drag else { return };
        if ctx.input(|i| i.pointer.any_down()) {
            ctx.set_cursor_icon(CursorIcon::Grabbing);
            if let Some(p) = ctx.input(|i| i.pointer.interact_pos()) {
                egui::Area::new(Id::unique("drag"))
                    .fixed_pos(p + vec2(14.0, 10.0))
                    .order(egui::Order::Tooltip)
                    .interactable(false)
                    .show(ctx, |ui| {
                        Frame::new()
                            .fill(SURFACE_3)
                            .stroke(Stroke::new(1.0, ACCENT))
                            .corner_radius(RADIUS)
                            .inner_margin(Margin::symmetric(10, 6))
                            .show(ui, |ui| ui.label(RichText::new(&drag.title).color(TEXT)));
                    });
            }
            ctx.request_repaint(); // the edge scrolling goes on while the pointer stays still
            return;
        }
        let Some(Drag {
            id,
            target: Some((target, after)),
            ..
        }) = self.drag.take()
        else {
            return;
        };
        let view = self.view.clone();
        self.core.edit(|lib| match &view {
            View::Category(c) => {
                if let Some(c) = lib.categories.iter_mut().find(|x| x.id == *c) {
                    let at = |x: &str| c.sound_ids.iter().position(|s| s == x);
                    if let (Some(from), Some(to)) = (at(&id), at(&target)) {
                        reorder(&mut c.sound_ids, from, to, after);
                    }
                }
            }
            View::All | View::Favorites | View::Online | View::Mixer => {
                let at = |x: &str| lib.sounds.iter().position(|s| s.id == x);
                if let (Some(from), Some(to)) = (at(&id), at(&target)) {
                    reorder(&mut lib.sounds, from, to, after);
                }
            }
        });
        self.core.save();
    }

    /// What can be done to the selected sounds at once.
    /// Drawn at every frame: one pass over the library, the selection looked up in its set.
    fn selection_bar(&mut self, ui: &mut Ui, lib: &Library) {
        let (mut n, mut all_favorite) = (0, true);
        for s in lib.sounds.iter().filter(|s| self.selected.contains(&s.id)) {
            n += 1;
            all_favorite &= s.favorite;
        }
        let plural = if n > 1 { "s" } else { "" };
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(format!("{n} son{plural} sélectionné{plural}"))
                    .family(strong())
                    .color(TEXT),
            );
            ui.add_space(8.0);
            ui.menu_button("Ajouter à une catégorie", |ui| {
                if lib.categories.is_empty() {
                    hint(
                        ui,
                        "Aucune catégorie : crée-en une dans la colonne de gauche.",
                    );
                }
                for c in &lib.categories {
                    if ui.button(&c.name).clicked() {
                        let category = c.id.clone();
                        let selected = &self.selected;
                        self.core.edit(|lib| {
                            let ids: Vec<String> = lib
                                .sounds
                                .iter()
                                .filter(|s| selected.contains(&s.id))
                                .map(|s| s.id.clone())
                                .collect();
                            if let Some(c) = lib.categories.iter_mut().find(|c| c.id == category) {
                                let present: HashSet<String> =
                                    c.sound_ids.iter().cloned().collect();
                                c.sound_ids
                                    .extend(ids.into_iter().filter(|id| !present.contains(id)));
                            }
                        });
                        self.core.save();
                        self.core
                            .toast(format!("Ajouté{plural} à « {} »", c.name), false);
                        ui.close();
                    }
                }
            });
            if let View::Category(category) = self.view.clone()
                && ui.button("Retirer de la catégorie").clicked()
            {
                let selected = &self.selected;
                self.core.edit(|lib| {
                    if let Some(c) = lib.categories.iter_mut().find(|c| c.id == category) {
                        c.sound_ids.retain(|id| !selected.contains(id));
                    }
                });
                self.core.save();
                self.selected.clear();
            }
            let label = if all_favorite {
                "Retirer des favoris"
            } else {
                "Mettre en favori"
            };
            if ui.button(label).clicked() {
                let selected = &self.selected;
                self.core.edit(|lib| {
                    for s in lib.sounds.iter_mut().filter(|s| selected.contains(&s.id)) {
                        s.favorite = !all_favorite;
                    }
                });
                self.core.save();
            }
            let share = ui
                .add_enabled(
                    self.core.server().is_ok(),
                    egui::Button::new(format!("Partager ({n})")),
                )
                .on_hover_text("Envoie la partie jouée de chacun dans la bibliothèque de tes amis")
                .on_disabled_hover_text("Connecte-toi d’abord à la bibliothèque : « En ligne »");
            if share.clicked() {
                // In the order of the library, and asked first when it is more than one.
                let chosen = lib.sounds.iter().filter(|s| self.selected.contains(&s.id));
                if n > 1 {
                    let ids = chosen.map(|s| s.id.clone()).collect();
                    self.confirm = Some(Confirm::ShareSounds { ids });
                } else {
                    self.core.share_all(chosen.cloned().collect());
                    self.selected.clear();
                }
            }
            if danger(ui, "Retirer de la bibliothèque").clicked() {
                self.confirm = Some(Confirm::RemoveSounds {
                    label: format!("{n} son{plural}"),
                    ids: self.selected.iter().cloned().collect(),
                });
            }
            if ui.button("Désélectionner").on_hover_text("Échap").clicked() {
                self.selected.clear();
            }
        });
        ui.add_space(GAP);
    }

    /// The name of what is shown, how many sounds it holds, and how they are sorted.
    fn view_title(&mut self, ui: &mut Ui, lib: &Library) {
        let title = match &self.view {
            View::All => "Tous les sons".to_string(),
            View::Favorites => "Favoris".to_string(),
            View::Category(id) => lib
                .categories
                .iter()
                .find(|c| c.id == *id)
                .map_or_else(String::new, |c| c.name.clone()),
            View::Online | View::Mixer => String::new(),
        };
        // Not under the scroll bar's room, which the grid below leaves free.
        ui.allocate_ui_with_layout(
            vec2(ui.available_width() - 14.0, 48.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.label(RichText::new(title).family(strong()).size(20.0).color(TEXT));
                ui.label(RichText::new(self.visible.len().to_string()).color(TEXT_3));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    combo("sort")
                        .selected_text(self.sort.label())
                        .width(150.0)
                        .show_ui(ui, |ui| {
                            for s in [Sort::Manual, Sort::Title, Sort::Plays] {
                                ui.selectable_value(&mut self.sort, s, s.label());
                            }
                        })
                        .response
                        .on_hover_text("« Mon ordre » : glisse un son pour le déplacer");
                    ui.label(RichText::new("Trier :").color(TEXT_3).size(13.0));
                });
            },
        );
    }

    fn empty_state(&mut self, ui: &mut Ui, lib: &Library, status: &Status) {
        if lib.sounds.is_empty() {
            return self.welcome(ui, lib, status);
        }
        let query = self.query.trim().to_string();
        let (title, text) = if !query.is_empty() {
            (
                "Aucun résultat".to_string(),
                format!("Aucun son ne correspond à « {query} »."),
            )
        } else if self.view == View::Favorites {
            (
                "Aucun favori".to_string(),
                "Coche « Favori » dans la fenêtre d’un son (bouton ••• ou clic droit sur le son)."
                    .to_string(),
            )
        } else {
            ("Catégorie vide".to_string(), "Glisse des fichiers sur cette vue, ou coche cette catégorie dans la fenêtre d’un son.".to_string())
        };
        ui.add_space((ui.available_height() * 0.28).max(24.0));
        ui.vertical_centered(|ui| {
            ui.set_max_width(440.0);
            ui.label(RichText::new(title).heading().color(TEXT));
            ui.add_space(4.0);
            ui.label(RichText::new(text).color(TEXT_2));
        });
    }

    /// The empty library: what to do first, in two steps. The second (how the others hear you)
    /// only while that is not settled.
    fn welcome(&mut self, ui: &mut Ui, lib: &Library, status: &Status) {
        let soundpad = *lock(&self.core.soundpad_count);
        let problem = matches!(
            self.sending_state(lib, status),
            panel::Sending::Problem { .. }
        );
        let width = (ui.available_width() - 14.0).min(680.0);
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::Min), |ui| {
                    ui.add_space(24.0);
                    ui.label(
                        RichText::new("Bienvenue dans Bruitage")
                            .family(strong())
                            .size(24.0)
                            .color(TEXT),
                    );
                    let next = if problem {
                        "Ajoute des sons, puis choisis comment les autres t’entendent."
                    } else {
                        "Ajoute tes premiers sons."
                    };
                    ui.label(RichText::new(next).color(TEXT_2));
                    ui.add_space(12.0);
                    step_card(ui, problem.then_some(1), "Ajoute tes premiers sons", |ui| {
                        self.first_sounds(ui, soundpad)
                    });
                    if problem {
                        ui.add_space(12.0);
                        step_card(
                            ui,
                            Some(2),
                            "Choisis comment les autres t’entendent",
                            |ui| self.first_sending(ui),
                        );
                    }
                    ui.add_space(16.0);
                });
            });
        });
    }

    fn first_sounds(&mut self, ui: &mut Ui, soundpad: usize) {
        let zone = Frame::new().inner_margin(Margin::same(20)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new("Glisse ici des fichiers audio, ou des dossiers entiers.")
                        .color(TEXT_2),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let w = if soundpad > 0 { 520.0 } else { 270.0 };
                    ui.add_space(((ui.available_width() - w) / 2.0).max(0.0));
                    if soundpad > 0
                        && primary(ui, &format!("Importer depuis Soundpad ({soundpad} sons)"))
                            .clicked()
                    {
                        self.import_soundpad();
                    }
                    if ui.button("Choisir des fichiers").clicked() {
                        self.pick_and_add();
                    }
                    if ui.button("Coller un lien").clicked() {
                        self.link = Some(LinkDialog::new(""));
                    }
                });
                if soundpad > 0 {
                    ui.add_space(4.0);
                    hint(
                        ui,
                        "L’import de Soundpad reprend aussi tes catégories et tes raccourcis.",
                    );
                }
            });
        });
        dashed_rect(ui, zone.response.rect, Stroke::new(1.0, LINE_STRONG));
    }

    fn first_sending(&mut self, ui: &mut Ui) {
        let busy = lock(&self.core.filter).busy;
        Frame::new()
            .fill(SURFACE_2)
            .stroke(Stroke::new(1.0, ACCENT))
            .corner_radius(RADIUS)
            .inner_margin(Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Mon micro, avec le filtre")
                            .family(strong())
                            .size(15.0)
                            .color(TEXT),
                    );
                    Frame::new()
                        .stroke(Stroke::new(1.0, ACCENT))
                        .corner_radius(4)
                        .inner_margin(Margin::symmetric(6, 0))
                        .show(ui, |ui| {
                            ui.label(RichText::new("Recommandé").color(ACCENT).size(12.0));
                        });
                });
                ui.add(
                    Label::new(
                        RichText::new("Comme Soundpad : Windows ajoute les sons à ton vrai micro. Discord, les jeux et OBS les entendent sans réglage : garde ton micro habituel.")
                            .size(13.0)
                            .color(TEXT_2),
                    )
                    .wrap(),
                );
                ui.add_space(4.0);
                ui.add_enabled_ui(!busy, |ui| {
                    if primary(ui, "Installer le filtre").clicked() {
                        self.core
                            .edit(|lib| lib.settings.cable_device = Cable::Filter);
                        self.core.save();
                        self.core.configure_audio();
                        self.core.run_filter(FilterAction::Install);
                    }
                });
                hint(
                    ui,
                    if busy {
                        "Windows demande l’autorisation dans sa fenêtre de contrôle de compte…"
                    } else {
                        "Windows demande l’autorisation administrateur, et le son du PC se coupe une seconde."
                    },
                );
            });
        ui.add_space(4.0);
        let link = |text: &str| {
            egui::Button::new(RichText::new(text).color(TEXT_2).underline()).frame(false)
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 20.0;
            if ui
                .add(link("Utiliser plutôt le câble virtuel VB-Cable"))
                .clicked()
            {
                self.open_settings();
            }
            if ui
                .add(link("Seulement dans mon casque, pour l’instant"))
                .clicked()
            {
                self.core.edit(|lib| lib.settings.cable_device = Cable::Off);
                self.core.save();
                self.core.configure_audio();
            }
        });
        ui.add_space(4.0);
        hint(
            ui,
            "Dans Discord, coupe la suppression de bruit (Krisp) : elle prend la musique pour du bruit et l’efface.",
        );
    }

    // ---------- Overlays ----------

    fn drop_overlay(&self, ctx: &Context) {
        if ctx.input(|i| i.raw.hovered_files.is_empty()) {
            return;
        }
        let screen = ctx.content_rect();
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            Id::unique("drop"),
        ));
        painter.rect_filled(screen, 0, BG.gamma_multiply(0.85));
        painter.rect_stroke(
            screen.shrink(16.0),
            10,
            Stroke::new(2.0, ACCENT),
            StrokeKind::Inside,
        );
        painter.text(
            screen.center(),
            Align2::CENTER_CENTER,
            "Dépose tes fichiers audio ou dossiers pour les ajouter",
            egui::FontId::new(17.0, strong()),
            TEXT,
        );
    }

    fn toasts_ui(&mut self, ctx: &Context) {
        let now = std::time::Instant::now();
        self.toasts.retain(|t| {
            now.duration_since(t.at) < Duration::from_millis(if t.error { 8000 } else { 3500 })
        });
        while self.toasts.len() > 3 {
            self.toasts.remove(0);
        }
        if self.toasts.is_empty() {
            return;
        }
        let next = self
            .toasts
            .iter()
            .map(|t| {
                Duration::from_millis(if t.error { 8000 } else { 3500 })
                    .saturating_sub(now.duration_since(t.at))
            })
            .min();
        if let Some(d) = next {
            ctx.request_repaint_after(d);
        }
        let mut dismiss = None;
        // At the bottom of the sounds, left of the right column; at the bottom left while a
        // dialog is open, where its buttons are not.
        let anchor = if self.dialog_open() {
            (Align2::LEFT_BOTTOM, vec2(16.0, -16.0))
        } else {
            (Align2::RIGHT_BOTTOM, vec2(-(MICRO_WIDTH + 16.0), -16.0))
        };
        egui::Area::new(Id::unique("toasts"))
            .anchor(anchor.0, anchor.1)
            .order(egui::Order::Tooltip)
            .show(ctx, |ui| {
                ui.set_max_width(380.0);
                for (i, t) in self.toasts.iter().enumerate() {
                    let r = Frame::new()
                        .fill(SURFACE_3)
                        .stroke(Stroke::new(1.0, if t.error { DANGER } else { LINE_STRONG }))
                        .corner_radius(RADIUS)
                        .inner_margin(Margin::symmetric(12, 9))
                        .shadow(egui::Shadow {
                            offset: [0, 4],
                            blur: 14,
                            spread: 0,
                            color: egui::Color32::from_black_alpha(110),
                        })
                        .show(ui, |ui| {
                            ui.set_max_width(356.0);
                            ui.add(
                                Label::new(RichText::new(&t.text).color(if t.error {
                                    DANGER
                                } else {
                                    TEXT
                                }))
                                .wrap(),
                            );
                        })
                        .response
                        .interact(Sense::click());
                    if r.clicked() {
                        dismiss = Some(i);
                    }
                }
            });
        if let Some(i) = dismiss {
            self.toasts.remove(i);
        }
    }

    /// Ctrl+V on the window (no text field focused) with a link: the link dialog, filled in.
    fn handle_paste(&mut self, ctx: &Context) {
        if !self.idle(ctx) {
            return;
        }
        let pasted = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Paste(t) => Some(t.trim().to_string()),
                _ => None,
            })
        });
        if let Some(url) = pasted.filter(|t| t.len() > 8 && t[..8].eq_ignore_ascii_case("https://"))
        {
            self.link = Some(LinkDialog::new(&url));
        }
    }

    fn handle_drop(&mut self, ctx: &Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        if dropped.is_empty() {
            return;
        }
        let core = self.core.clone();
        let category = self.view_category();
        std::thread::spawn(move || {
            let paths = store::expand_paths(&dropped);
            core.add_paths(&paths, category.as_deref());
        });
    }
}

impl eframe::App for App {
    /// Runs even while the window is hidden in the notification area.
    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        if std::mem::take(&mut self.hide_at_start) {
            self.hide(ctx);
        }
        if self.core.restart_wanted() {
            self.quitting.store(true, Ordering::Relaxed);
        }
        if self.quitting.load(Ordering::Relaxed) {
            // Sent again at each frame (each one asks for the next) until the window closes.
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        if self.wizard.is_some() {
            return; // closing the wizard's window ends the app, it does not hide it
        }
        let Some(tray) = &self.tray else { return };
        // A new version found while the window is in the notification area: said once, there.
        let found = lock(&self.core.update).as_ref().map(|r| r.version.clone());
        if found.is_some() && found != self.update_seen {
            if self.hidden.load(Ordering::Relaxed)
                && let Some(version) = &found
            {
                tray.notify(
                    &format!("Bruitage {version} est disponible"),
                    "Ouvre la fenêtre et clique sur « Mettre à jour ».",
                );
            }
            self.update_seen = found;
        }
        if ctx.input(|i| i.viewport().close_requested())
            && self.core.read(|l| l.settings.close_to_tray)
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.hide(ctx);
            if !self.core.read(|l| l.settings.tray_tip_shown) {
                self.core.edit(|l| l.settings.tray_tip_shown = true);
                self.core.save();
                tray.notify(
                    "Bruitage reste ouvert",
                    "Tes raccourcis marchent toujours. Clic sur l’icône pour rouvrir la fenêtre, clic droit pour quitter.",
                );
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        if self.hidden.load(Ordering::Relaxed) {
            return; // shown again, the next frame builds everything
        }
        let ctx = ui.ctx().clone();
        if let Some(wizard) = &mut self.wizard {
            match wizard.show(ui) {
                wizard::Outcome::Stay => {}
                wizard::Outcome::Quit => self.quitting.store(true, Ordering::Relaxed),
                wizard::Outcome::WithoutInstalling => {
                    // The window becomes the app's.
                    self.wizard = None;
                    ctx.send_viewport_cmd(ViewportCommand::Decorations(true));
                    ctx.send_viewport_cmd(ViewportCommand::Resizable(true));
                    ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(vec2(960.0, 600.0)));
                    ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(1320.0, 840.0)));
                    if let Some(center) = ViewportCommand::center_on_screen(&ctx) {
                        ctx.send_viewport_cmd(center);
                    }
                }
            }
            return;
        }
        if let Some(result) = self.capture.as_mut().and_then(|c| c.poll(&ctx)) {
            self.finish_capture(result);
        }
        self.toasts.extend(self.core.take_toasts());
        for id in self.core.take_new_pictures() {
            images::path(&id).map(|p| self.covers.remove(&p));
        }
        if self.capture.is_none()
            && ctx
                .input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(Modifiers::CTRL, Key::F)))
        {
            self.focus_search = true;
        }
        if self.idle(&ctx) {
            if !self.selected.is_empty() && ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.selected.clear();
            }
            if ctx
                .input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(Modifiers::CTRL, Key::A)))
            {
                let sounds = &self.snap.lib.sounds;
                self.selected = self.visible.iter().map(|&i| sounds[i].id.clone()).collect();
            }
        }
        self.handle_drop(&ctx);
        self.handle_paste(&ctx);

        let rev = self.core.revision();
        if rev != self.rev {
            self.rev = rev;
            self.snap = Arc::new(self.core.snapshot());
            let ids: HashSet<&String> = self.snap.lib.sounds.iter().map(|s| &s.id).collect();
            self.selected.retain(|id| ids.contains(id));
        }
        let snap = self.snap.clone();
        let lib = &snap.lib;
        // A clip just kept opens to be cut, once this snapshot holds it.
        if self.editor.is_none() {
            let mut waiting = lock(&self.core.to_edit);
            if let Some(sound) = waiting.as_deref().and_then(|id| lib.sound(id)) {
                self.editor = Some(Editor::open(sound, lib));
                *waiting = None;
            }
        }
        let status = self.core.engine.status();
        let voices = self.core.engine.voices();
        self.seeking
            .retain(|id, _| voices.iter().any(|v| v.id == *id));
        self.open_voices
            .retain(|id| voices.iter().any(|v| v.id == *id));

        let state = self.sending_state(lib, &status);
        // Each frame, whatever page is shown: the levels all read the same moment, and a solo on
        // a strip that is not drawn ends.
        self.read_meters();
        self.release_hidden_solos(lib);
        // The two columns first, so they run the whole height of the window.
        Panel::left("sidebar")
            .resizable(false)
            .exact_size(SIDEBAR_WIDTH)
            .frame(Frame::new().fill(theme::SURFACE).inner_margin(Margin {
                left: 8,
                right: 8,
                top: 0,
                bottom: 8,
            }))
            .show(ui, |ui| self.sidebar(ui, &snap));
        // The mixing has the whole width: the sound shown at the right is not its business.
        let mixing = self.view == View::Mixer;
        if !mixing {
            Panel::right("micro")
                .resizable(false)
                .exact_size(MICRO_WIDTH)
                .frame(Frame::new().fill(theme::SURFACE))
                .show(ui, |ui| self.micro_panel(ui, lib, &voices));
            self.top_bar(ui);
        }
        Panel::bottom("bar")
            .resizable(false)
            .exact_size(BAR_HEIGHT)
            .show_separator_line(false)
            .frame(Frame::new().fill(BG))
            .show(ui, |ui| self.command_bar(ui, lib, &state));
        CentralPanel::default()
            // 6 + the 14 kept for the scroll bar: as far from the right edge as from the left.
            .frame(Frame::new().fill(BG).inner_margin(Margin {
                left: 20,
                right: 6,
                top: 0,
                bottom: 0,
            }))
            .show(ui, |ui| self.grid(ui, &snap, &voices, &status));

        self.dialogs(&ctx, &snap, &status, &voices);
        self.drop_overlay(&ctx);
        self.toasts_ui(&ctx);
        // Paused voices do not move: a pause or a stop from elsewhere asks for a repaint itself.
        let moving = voices.iter().any(|v| !v.paused);
        let speaking = self.mic_meter > 0.0
            || self.sounds_meter > 0.0
            || self.app_meter > 0.0
            || self.extra_meters.iter().any(|&m| m > 0.0)
            || self.out_meters.iter().any(|&m| m > 0.0);
        if moving || self.meter > 0.0 || speaking || self.capture.is_some() {
            ctx.request_repaint_after(Duration::from_millis(33));
        } else if status.app || status.mic || !snap.lib.settings.extra_mics.is_empty() {
            // A captured application or an added microphone may make sound at any time: look
            // now and then.
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(tray) = &self.tray {
            tray.remove();
        }
        self.core.shutdown();
    }
}
