// The window: search and actions on top, categories on the left, the sounds (or the friends'
// shared library) in the middle. At the bottom, what is playing (only while something is), then
// everything that goes into your microphone and the volumes.
mod capture;
mod dialogs;
mod online;
mod theme;
mod tray;
mod widgets;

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
use crate::audio::loopback::{self, AppSource};
use crate::audio::mixer::{CABLE, MONITOR, VoiceInfo};
use crate::images;
use crate::keys;
use crate::model::{Cable, Category, Library, Sound, reorder, search_key};
use crate::state::{Core, Snapshot, Toast, lock};
use crate::store;
use capture::Capture;
use dialogs::{CategoryHotkey, Confirm, Editor, LinkDialog, SettingsTab};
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
    editor: Option<Editor>,
    settings: bool,
    settings_error: Option<String>,
    settings_tab: SettingsTab,
    autostart: bool, // read from the registry when the settings open
    confirm: Option<Confirm>,
    link: Option<LinkDialog>,
    category_hotkey: Option<CategoryHotkey>,
    capture: Option<Capture>,
    toasts: Vec<Toast>,
    meter: f32,
    apps: Vec<AppSource>, // the open applications, read while the picker is open
    apps_read: f64,       // when (egui time)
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
    anchor: Option<String>,             // where a Shift + click range starts
    drag: Option<Drag>,
    focus_search: bool,
    snap: Arc<Snapshot>, // the library as drawn, taken again only when it changed
    rev: u64,
    visible: Vec<usize>, // indices of the sounds shown, for (revision, view, query, sort)
    visible_for: Option<(u64, View, String, Sort)>,
    tray: Option<tray::Tray>,
    quitting: Arc<AtomicBool>, // "Quitter" in the icon's menu: the window closes for real
    hide_at_start: bool,       // launched with Windows: straight to the notification area
    // In the notification area. eframe still runs the window's frames then (winit reports no
    // occlusion on Windows): nothing is built or drawn.
    hidden: Arc<AtomicBool>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, core: Arc<Core>, start_hidden: bool) -> App {
        theme::install(&cc.egui_ctx);
        theme::dark_title_bar(cc);
        core.start(cc.egui_ctx.clone());
        let snap = Arc::new(core.snapshot());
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
            editor: None,
            settings: false,
            settings_error: None,
            settings_tab: SettingsTab::Audio,
            autostart: false,
            confirm: None,
            link: None,
            category_hotkey: None,
            capture: None,
            toasts: Vec::new(),
            meter: 0.0,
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
            anchor: None,
            drag: None,
            focus_search: false,
            snap,
            rev: u64::MAX,
            visible: Vec::new(),
            visible_for: None,
            hide_at_start: start_hidden && tray.is_some(),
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
            && self.confirm.is_none()
            && self.link.is_none()
            && self.category_hotkey.is_none()
            && self.capture.is_none()
            && ctx.memory(|m| m.focused().is_none())
    }

    /// The sounds shown, filtered and sorted again only when the library or the view changed.
    fn refresh_visible(&mut self, lib: &Library) {
        let key = (self.rev, self.view.clone(), self.query.clone(), self.sort);
        if self.visible_for.as_ref() == Some(&key) {
            return;
        }
        let sounds = &lib.sounds;
        let mut list: Vec<usize> = match &self.view {
            View::All => (0..sounds.len()).collect(),
            View::Favorites => (0..sounds.len()).filter(|&i| sounds[i].favorite).collect(),
            View::Online => Vec::new(), // not these sounds: see online.rs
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

    fn top_bar(&mut self, ui: &mut Ui) {
        Panel::top("top")
            .exact_size(56.0)
            .show_separator_line(false)
            .frame(Frame::new().fill(BG).inner_margin(Margin::symmetric(16, 0)))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    Frame::new()
                        .fill(theme::SURFACE)
                        .stroke(Stroke::new(1.0, LINE))
                        .corner_radius(RADIUS)
                        .inner_margin(Margin::symmetric(10, 0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(I_SEARCH).font(icon_font(13.0)).color(TEXT_3),
                                );
                                let edit = ui.add(
                                    TextEdit::singleline(&mut self.query)
                                        .hint_text("Rechercher un son")
                                        .frame(Frame::NONE)
                                        .align(Align2::LEFT_CENTER)
                                        .desired_width(300.0),
                                );
                                if self.query.is_empty() && !edit.has_focus() {
                                    let y = edit.rect.center().y;
                                    key_chip(ui, edit.rect.right(), y, "Ctrl + F", false);
                                }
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
                        });
                    combo("sort")
                        .selected_text(format!("Tri : {}", self.sort.label()))
                        .width(170.0)
                        .show_ui(ui, |ui| {
                            for s in [Sort::Manual, Sort::Title, Sort::Plays] {
                                ui.selectable_value(&mut self.sort, s, s.label());
                            }
                        })
                        .response
                        .on_hover_text("« Mon ordre » : glisse un son pour le déplacer");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(ui, I_SETTINGS, "Réglages", self.settings).clicked() {
                            self.open_settings();
                        }
                        let link_hint =
                            "Ajouter depuis un lien (Voicemod Tuna, MyInstants…)   Ctrl+V";
                        if icon_button(ui, I_LINK, link_hint, self.link.is_some()).clicked() {
                            self.link = Some(LinkDialog::new(""));
                        }
                        if icon_text(ui, I_ADD, "Ajouter des sons").clicked() {
                            self.pick_and_add();
                        }
                        let update = lock(&self.core.update).clone();
                        if let Some(v) = update
                            && icon_text(ui, I_UPDATE, &format!("Version {v} disponible"))
                                .on_hover_text("Ouvre la page de téléchargement")
                                .clicked()
                        {
                            crate::open_url(crate::state::RELEASES);
                        }
                    });
                });
            });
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
        self.settings_tab = SettingsTab::Audio; // where the warnings send you
        self.settings_error = None;
        self.autostart = crate::autostart::enabled();
        if self.core.read(|l| l.settings.cable_device == Cable::Filter) {
            let core = self.core.clone();
            std::thread::spawn(move || core.refresh_filter());
        }
    }

    // ---------- Banner ----------

    fn banner(&mut self, ui: &mut Ui, lib: &Library, status: &Status) {
        let cable_found = status
            .outputs
            .iter()
            .any(|n| crate::model::is_virtual_cable(n));
        let filter = lib.settings.cable_device == Cable::Filter;
        let text = if filter {
            let f = lock(&self.core.filter);
            match &f.status {
                Some(s) if s.ok && s.installed.is_empty() => {
                    "Le filtre micro n’est pas installé : les sons ne sont entendus que par toi. Installe-le dans les réglages."
                }
                _ => "",
            }
        } else if !status.running[CABLE] && !status.outputs.is_empty() {
            if cable_found {
                "L’envoi aux autres est désactivé : les sons ne sont entendus que par toi."
            } else {
                "Les sons ne sont entendus que par toi. Dans les réglages, choisis « Mon micro, avec le filtre » (comme Soundpad), ou installe le câble virtuel VB-Cable."
            }
        } else {
            ""
        };
        if text.is_empty() {
            return;
        }
        Panel::top("banner")
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(theme::SURFACE)
                    .inner_margin(Margin::symmetric(16, 8))
                    .stroke(Stroke::new(1.0, LINE)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(I_WARNING).font(icon_font(14.0)).color(ACCENT));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Réglages").clicked() {
                            self.open_settings();
                        }
                        if !cable_found && !filter && ui.button("Télécharger VB-Cable").clicked()
                        {
                            crate::open_url("https://vb-audio.com/Cable/");
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.add(Label::new(RichText::new(text).color(TEXT_2)).wrap())
                        });
                    });
                });
            });
    }

    // ---------- Categories ----------

    fn sidebar(&mut self, ui: &mut Ui, snap: &Snapshot) {
        let lib = &snap.lib;
        let favorites = lib.sounds.iter().filter(|s| s.favorite).count();
        self.category_row(
            ui,
            View::All,
            "Tous les sons",
            lib.sounds.len(),
            None,
            false,
        );
        self.category_row(ui, View::Favorites, "Favoris", favorites, None, false);
        let shared = lock(&self.core.online).items.len();
        self.category_row(ui, View::Online, "En ligne", shared, None, false);
        ui.add_space(10.0);
        ui.label(RichText::new("Catégories").color(TEXT_3).size(12.0));
        ui.add_space(2.0);
        ScrollArea::vertical()
            .auto_shrink([false, true])
            .max_height(ui.available_height() - 48.0)
            .show(ui, |ui| {
                for c in &lib.categories {
                    let failed = c
                        .hotkey
                        .as_ref()
                        .is_some_and(|h| snap.failed_hotkeys.contains(h));
                    self.category_row(
                        ui,
                        View::Category(c.id.clone()),
                        &c.name,
                        c.sound_ids.len(),
                        Some(c),
                        failed,
                    );
                }
            });
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                let edit = ui.add(
                    TextEdit::singleline(&mut self.new_category)
                        .hint_text("Catégorie…")
                        .char_limit(60)
                        .desired_width(ui.available_width() - 36.0),
                );
                let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if icon_button(ui, I_ADD, "Créer la catégorie", false).clicked() || enter {
                    self.create_category();
                }
            });
        });
    }

    fn category_row(
        &mut self,
        ui: &mut Ui,
        view: View,
        name: &str,
        count: usize,
        category: Option<&Category>,
        hotkey_failed: bool,
    ) {
        let selected = self.view == view;
        let (rect, mut resp) =
            ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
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
        if selected || hovered {
            p.rect_filled(rect, RADIUS, if selected { SURFACE_3 } else { SURFACE_2 });
        }
        if selected {
            p.rect_filled(
                Rect::from_min_size(rect.min + vec2(0.0, 8.0), vec2(2.0, 16.0)),
                1,
                ACCENT,
            );
        }
        if resp.has_focus() {
            p.rect_stroke(rect, RADIUS, Stroke::new(1.5, ACCENT), StrokeKind::Inside);
        }
        // From the right: the count (or the remove button), the hotkey, the name.
        let show_remove = hovered && remove.is_some();
        let mut right = if !show_remove && view == View::Online && count == 0 {
            rect.right() // not read yet: no number rather than a wrong one
        } else if !show_remove {
            p.text(
                pos2(rect.right() - 10.0, rect.center().y),
                Align2::RIGHT_CENTER,
                count.to_string(),
                egui::FontId::proportional(12.0),
                TEXT_3,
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
        let text_color = if selected { TEXT } else { TEXT_2 };
        let galley = ui.painter().layout(
            name.to_string(),
            egui::FontId::proportional(14.0),
            text_color,
            right - rect.left() - 18.0,
        );
        ui.painter().galley(
            pos2(rect.left() + 12.0, rect.center().y - galley.size().y / 2.0),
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

    fn grid(&mut self, ui: &mut Ui, snap: &Snapshot, voices: &[VoiceInfo]) {
        let lib = &snap.lib;
        self.refresh_visible(lib);
        if self.view == View::Online {
            self.online(ui);
            return;
        }
        if !self.selected.is_empty() {
            self.selection_bar(ui, lib);
        }
        if self.visible.is_empty() {
            self.empty_state(ui, lib);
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
                            duration: sound
                                .duration
                                .map(|d| sound.end.map_or(d, |e| e.min(d)) - sound.start)
                                .filter(|d| *d > 0.0),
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
            View::All | View::Favorites | View::Online => {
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

    fn empty_state(&mut self, ui: &mut Ui, lib: &Library) {
        let soundpad = *lock(&self.core.soundpad_count);
        let query = self.query.trim().to_string();
        let (title, text) = if lib.sounds.is_empty() {
            (
                "Ta bibliothèque est vide".to_string(),
                if soundpad > 0 {
                    format!(
                        "Soundpad est installé avec {soundpad} son{} : importe-les en un clic (catégories et raccourcis compris), ou glisse ici des fichiers audio ou des dossiers.",
                        if soundpad > 1 { "s" } else { "" }
                    )
                } else {
                    "Ajoute des sons, glisse ici des fichiers audio ou des dossiers, ou colle (Ctrl+V) le lien d’un son Voicemod Tuna ou MyInstants.".to_string()
                },
            )
        } else if !query.is_empty() {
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
            if lib.sounds.is_empty() {
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    let w = if soundpad > 0 { 460.0 } else { 280.0 };
                    ui.add_space(((ui.available_width() - w) / 2.0).max(0.0));
                    if soundpad > 0 && primary(ui, "Importer depuis Soundpad").clicked() {
                        self.import_soundpad();
                    }
                    if ui.button("Ajouter des sons").clicked() {
                        self.pick_and_add();
                    }
                    if ui.button("Depuis un lien").clicked() {
                        self.link = Some(LinkDialog::new(""));
                    }
                });
            }
        });
    }

    // ---------- Now playing and volumes ----------

    /// What is playing, newest first, in a strip that only shows while something is.
    fn playing(&mut self, ui: &mut Ui, voices: &[VoiceInfo]) {
        if voices.is_empty() {
            return;
        }
        Panel::bottom("playing")
            .exact_size(74.0)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(BG)
                    .stroke(Stroke::new(1.0, LINE))
                    .inner_margin(Margin::symmetric(16, 6)),
            )
            .show(ui, |ui| {
                ScrollArea::horizontal().auto_shrink(false).show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        // Two short lines in a card, not two of the window's 30 px rows.
                        ui.spacing_mut().interact_size.y = 20.0;
                        ui.spacing_mut().item_spacing.y = 2.0;
                        for v in voices.iter().rev() {
                            self.voice_card(ui, v);
                        }
                    });
                });
            });
    }

    fn voice_card(&mut self, ui: &mut Ui, v: &VoiceInfo) {
        let engine = self.core.engine.clone();
        Frame::new()
            .fill(SURFACE_2)
            .corner_radius(RADIUS)
            .inner_margin(Margin::symmetric(10, 4))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(190.0);
                        let color = if v.paused { TEXT_3 } else { TEXT };
                        ui.add(
                            Label::new(RichText::new(&v.title).family(strong()).color(color))
                                .truncate(),
                        );
                        // Position: dragged locally, sent on release.
                        ui.horizontal(|ui| {
                            let mut at =
                                self.seeking
                                    .get(&v.id)
                                    .copied()
                                    .unwrap_or(if v.duration > 0.0 {
                                        (v.position / v.duration) as f32
                                    } else {
                                        0.0
                                    });
                            let name = format!("Position dans {}", v.title);
                            let r = slider(ui, &mut at, 0.0..=1.0, 148.0, &name);
                            if r.dragged() {
                                self.seeking.insert(v.id, at);
                            } else if r.changed() || r.drag_stopped() {
                                self.seeking.remove(&v.id);
                                engine.seek(v.id, f64::from(at) * v.duration);
                            }
                            ui.label(
                                RichText::new(crate::model::format_time(v.position))
                                    .color(TEXT_3)
                                    .size(12.0),
                            );
                        });
                    });
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            let label = RichText::new("Volume").color(TEXT_3).size(12.0);
                            fixed_label(ui, 46.0, label);
                            let mut vol = v.volume;
                            let r = slider(ui, &mut vol, 0.0..=2.0, 72.0, "Volume");
                            if r.changed() {
                                engine.set_volume(v.id, vol);
                            }
                            r.on_hover_text(pct(v.volume));
                        });
                        ui.horizontal(|ui| {
                            let label = RichText::new("Vitesse").color(TEXT_3).size(12.0);
                            fixed_label(ui, 46.0, label);
                            let mut rate = v.rate;
                            let r = slider(ui, &mut rate, 0.5..=2.0, 72.0, "Vitesse");
                            if r.changed() {
                                engine.set_rate(v.id, (rate * 20.0).round() / 20.0);
                            }
                            r.on_hover_text(rate_label(v.rate));
                        });
                    });
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let (icon, label) = if v.paused {
                        (I_PLAY, "Reprendre")
                    } else {
                        (I_PAUSE, "Pause")
                    };
                    if icon_button(ui, icon, label, false).clicked() {
                        engine.set_paused(v.id, !v.paused);
                    }
                    if icon_button(ui, I_LOOP, "Boucle", v.looping).clicked() {
                        engine.set_loop(v.id, !v.looping);
                    }
                    let keep = "Garder ce volume et cette vitesse comme réglages du son";
                    if icon_button(ui, I_SAVE, keep, false).clicked() {
                        self.keep_voice_settings(v);
                    }
                    if icon_button(ui, I_STOP, "Arrêter", false).clicked() {
                        engine.stop(v.id);
                    }
                });
            });
    }

    fn keep_voice_settings(&mut self, v: &VoiceInfo) {
        let Some(title) = self.core.edit(|lib| {
            let s = lib.sound_mut(&v.sound_id)?;
            s.volume = f64::from((v.volume * 100.0).round() / 100.0);
            s.rate = f64::from((v.rate * 100.0).round() / 100.0);
            Some(s.title.clone())
        }) else {
            return;
        };
        self.core.save();
        self.core.toast(
            format!(
                "Réglages gardés pour « {title} » : {}, {}",
                pct(v.volume),
                rate_label(v.rate)
            ),
            false,
        );
    }

    /// The bottom bar. First row: what goes into your microphone and what the others hear of
    /// it. Second row: the volumes, and the button that silences it all.
    fn deck(&mut self, ui: &mut Ui, lib: &Library, status: &Status, busy: bool) {
        Panel::bottom("deck")
            .exact_size(104.0)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(theme::SURFACE)
                    .stroke(Stroke::new(1.0, LINE))
                    .inner_margin(Margin::symmetric(16, 10)),
            )
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width(), 40.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        self.noise_switch(ui, lib);
                        self.app_share(ui, lib, status);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            self.others_hear(ui, lib);
                        });
                    },
                );
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width(), 32.0),
                    Layout::right_to_left(Align::Center),
                    |ui| {
                        // In red only when there is something to stop.
                        let (fill, text, line) = if busy {
                            (DANGER, ACCENT_TEXT, DANGER)
                        } else {
                            (theme::SURFACE, TEXT_2, LINE_STRONG)
                        };
                        let stop = ui.add(
                            egui::Button::new(
                                RichText::new("Tout arrêter").family(strong()).color(text),
                            )
                            .fill(fill)
                            .stroke(Stroke::new(1.0, line))
                            .min_size(vec2(130.0, 32.0)),
                        );
                        if stop
                            .on_hover_text(self.global_hint(crate::model::GlobalAction::StopAll))
                            .clicked()
                        {
                            self.core.stop_all();
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            self.volumes(ui, lib);
                        });
                    },
                );
            });
    }

    /// Whether your voice is cleaned of the noise around you: one click to change.
    fn noise_switch(&mut self, ui: &mut Ui, lib: &Library) {
        let s = &lib.settings;
        let on = s.mic_noise_suppression;
        // With a virtual cable, nothing to clean if your voice is not mixed in.
        let applies = match &s.cable_device {
            Cable::Filter => true,
            Cable::Device(_) => s.mic_enabled,
            Cable::Off | Cable::Unset => false,
        };
        let text = match (on, s.noise_strength) {
            (false, _) => "Réducteur coupé",
            (true, 0) => "Réducteur : douce",
            (true, 1) => "Réducteur : moyenne",
            (true, _) => "Réducteur : forte",
        };
        let button = egui::Button::new(RichText::new(text).color(if on { ACCENT } else { TEXT_2 }))
            .fill(if on { ACCENT_SOFT } else { SURFACE_3 })
            .min_size(vec2(148.0, 32.0));
        let r = ui
            .add_enabled(applies, button)
            .on_hover_text("Réduction de bruit sur ta voix. Sa force se règle dans les réglages.")
            .on_disabled_hover_text("Ta voix ne passe pas par Bruitage : voir les réglages");
        if r.clicked() {
            self.core
                .edit(|lib| lib.settings.mic_noise_suppression = !on);
            self.core.save();
            self.core.configure_audio();
        }
    }

    /// Another application's sound, sent into the microphone while the switch is on.
    fn app_share(&mut self, ui: &mut Ui, lib: &Library, status: &Status) {
        let shared = self.core.app_source();
        let chosen = shared.clone().or_else(|| self.app_choice.clone());
        let narrow = ui.ctx().content_rect().width() < 1100.0;
        Frame::new()
            .stroke(Stroke::new(
                1.0,
                if shared.is_some() { ACCENT } else { LINE },
            ))
            .corner_radius(RADIUS)
            .inner_margin(Margin::symmetric(4, 3))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    // The one chosen shows with its icon, so it is known at a glance.
                    let icon = chosen.as_deref().and_then(|exe| {
                        let pid = self.apps.iter().find(|a| a.exe.eq_ignore_ascii_case(exe));
                        self.app_icon(ui.ctx(), exe, pid.map(|a| a.pid))
                    });
                    let name = chosen
                        .as_deref()
                        .map_or_else(|| "Choisir une appli".into(), loopback::label);
                    let button = match &icon {
                        Some(texture) => egui::Button::image_and_text(
                            egui::Image::new(texture).fit_to_exact_size(vec2(18.0, 18.0)),
                            name,
                        ),
                        None => egui::Button::new(name),
                    };
                    let picker = ui
                        .add_sized(
                            vec2(
                                if narrow { 130.0 } else { 182.0 },
                                ui.spacing().interact_size.y,
                            ),
                            button.truncate(),
                        )
                        .on_hover_text("Choisir l’appli à rejouer dans ton micro");
                    if picker.clicked() {
                        self.app_picker = true;
                        self.apps = loopback::list();
                        self.apps_read = ui.input(|i| i.time);
                    }
                    let can_send = status.running[CABLE];
                    ui.add_enabled_ui(shared.is_some() || (chosen.is_some() && can_send), |ui| {
                        let toggle = self.global_hint(crate::model::GlobalAction::ToggleApp);
                        let r = match &shared {
                            Some(_) if status.app => primary(ui, "En direct")
                                .on_hover_text(format!("Cliquer pour couper. {toggle}")),
                            Some(exe) => ui.button("En attente").on_hover_text(format!(
                                "En attente de {}. Cliquer pour couper.",
                                loopback::label(exe)
                            )),
                            None => ui
                                .button("Diffuser")
                                .on_hover_text(format!("Diffuser dans mon micro. {toggle}"))
                                .on_disabled_hover_text(if can_send {
                                    "Choisis d’abord une appli"
                                } else {
                                    "L’envoi aux autres est désactivé : voir les réglages"
                                }),
                        };
                        if r.clicked() {
                            let next = if shared.is_some() {
                                None
                            } else {
                                chosen.clone()
                            };
                            self.core.set_app_source(next);
                        }
                    });
                    let mut v = lib.settings.app_volume as f32;
                    let width = if narrow { 60.0 } else { 100.0 };
                    let r = slider(ui, &mut v, 0.0..=2.0, width, "Volume de l’appli");
                    if r.changed() {
                        let v = (v * 100.0).round() / 100.0;
                        self.core.edit(|lib| lib.settings.app_volume = f64::from(v));
                        self.core.engine.set_app_volume(v);
                        self.core.save();
                    }
                    r.on_hover_text(format!("Volume de l’appli : {}", pct(v)));
                    // Only what is being captured can be kept.
                    let keep = ui
                        .add_enabled(status.app, egui::Button::new("Garder 15 s"))
                        .on_hover_text("Garde les 15 dernières secondes comme un nouveau son")
                        .on_disabled_hover_text(
                            "Diffuse d’abord l’appli : Bruitage ne l’écoute pas avant",
                        );
                    if keep.clicked() {
                        self.core.keep_app();
                    }
                });
            });
    }

    /// The level sent to the others, and the switch to hear it yourself. Laid right to left.
    fn others_hear(&mut self, ui: &mut Ui, lib: &Library) {
        let listening = self.core.listening();
        let sending = !matches!(lib.settings.cable_device, Cable::Off | Cable::Unset);
        let listen = ui
            .add_enabled(
                sending,
                egui::Button::new("M’écouter")
                    .selected(listening)
                    .min_size(vec2(0.0, 32.0)),
            )
            .on_hover_text("Entends au casque ce que les autres reçoivent, ta voix comprise");
        if listen.clicked() {
            self.core.set_listening(!listening);
        }
        let level = self.core.engine.take_level(CABLE);
        self.meter = level.max(self.meter * 0.82);
        if self.meter < 1e-3 {
            // -60 dBFS, the meter's floor: below, nothing to draw again.
            self.meter = 0.0;
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.add_space(4.0);
            ui.add(
                Label::new(
                    RichText::new("Ce que les autres entendent")
                        .color(TEXT_3)
                        .size(12.0),
                )
                .truncate(),
            );
            meter(ui, self.meter, "Niveau envoyé aux autres");
        });
    }

    fn volumes(&mut self, ui: &mut Ui, lib: &Library) {
        let s = &lib.settings;
        let filter = s.cable_device == Cable::Filter;
        ui.spacing_mut().item_spacing.x = 8.0;
        // Narrower sliders when the third one, for your voice, has to fit too.
        let narrow = !filter && ui.ctx().content_rect().width() < 1100.0;
        let width = if narrow { 80.0 } else { 130.0 };
        let column = |ui: &mut Ui, label: &str, value: f64, hint: &str| -> Option<f32> {
            let mut v = value as f32;
            ui.label(RichText::new(label).color(TEXT_2).size(13.0))
                .on_hover_text(hint);
            let changed = slider(ui, &mut v, 0.0..=2.0, width, label).changed();
            fixed_label(ui, 48.0, RichText::new(pct(v)).color(TEXT_3).size(12.0));
            changed.then(|| (v * 100.0).round() / 100.0)
        };
        let monitor = column(ui, "Casque", s.monitor_volume, "Ce que tu entends");
        let cable = column(
            ui,
            "Sons dans le micro",
            s.cable_volume,
            "Le volume des sons pour les autres",
        );
        // With the filter, the voice goes through the real microphone untouched: no slider.
        let voice = if filter {
            None
        } else {
            column(
                ui,
                "Ta voix",
                s.mic_volume,
                "Ta voix, mélangée dans le micro virtuel",
            )
        };
        if monitor.is_some() || cable.is_some() || voice.is_some() {
            self.core.edit(|lib| {
                let s = &mut lib.settings;
                s.monitor_volume = monitor.map_or(s.monitor_volume, f64::from);
                s.cable_volume = cable.map_or(s.cable_volume, f64::from);
                s.mic_volume = voice.map_or(s.mic_volume, f64::from);
            });
            if let Some(v) = monitor {
                self.core.engine.set_bus_volume(MONITOR, v);
            }
            if let Some(v) = cable {
                self.core.engine.set_bus_volume(CABLE, v);
            }
            if let Some(v) = voice {
                self.core.engine.set_mic_volume(v);
            }
            self.core.save();
        }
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

    fn toasts_ui(&mut self, ctx: &Context, playing: bool) {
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
        egui::Area::new(Id::unique("toasts"))
            // Above the bottom bar and the strip of what plays.
            .anchor(
                Align2::RIGHT_BOTTOM,
                vec2(-16.0, if playing { -190.0 } else { -116.0 }),
            )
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
        if self.quitting.load(Ordering::Relaxed) {
            // Sent again at each frame (each one asks for the next) until the window closes.
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        let Some(tray) = &self.tray else { return };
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

        let sharing = self.core.app_source().is_some();
        self.top_bar(ui);
        self.banner(ui, lib, &status);
        self.deck(ui, lib, &status, !voices.is_empty() || sharing);
        self.playing(ui, &voices); // above the deck, across the whole window
        Panel::left("categories")
            .resizable(false)
            .exact_size(176.0)
            .show_separator_line(false)
            .frame(Frame::new().fill(BG).inner_margin(Margin {
                left: 12,
                right: 8,
                top: 4,
                bottom: 0,
            }))
            .show(ui, |ui| self.sidebar(ui, &snap));
        CentralPanel::default()
            // 2 + the 14 kept for the scroll bar: as far from the right edge as from the left.
            .frame(Frame::new().fill(BG).inner_margin(Margin {
                left: 8,
                right: 2,
                top: 4,
                bottom: 0,
            }))
            .show(ui, |ui| self.grid(ui, &snap, &voices));

        self.dialogs(&ctx, &snap, &status, &voices);
        self.drop_overlay(&ctx);
        self.toasts_ui(&ctx, !voices.is_empty());
        // Paused voices do not move: a pause or a stop from elsewhere asks for a repaint itself.
        let moving = voices.iter().any(|v| !v.paused);
        if moving || self.meter > 0.0 || self.capture.is_some() {
            ctx.request_repaint_after(Duration::from_millis(33));
        } else if status.app {
            // A captured application may start making sound at any time: look now and then.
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
