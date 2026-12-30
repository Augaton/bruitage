// The window: the search and the button that adds sounds on top, the categories on the left (with
// the mixing and the friends' library), the sounds in the middle (or the mixing page, or the
// friends' shared library), the sound clicked last and what plays on the right (sound_panel.rs),
// and at the bottom the command bar (bar.rs).
mod app_scan;
mod bar;
mod capture;
mod dialogs;
mod inspector;
mod mixer;
mod online;
mod panel;
mod sound_panel;
mod strips;
mod theme;
mod tray;
mod updater;
mod voice;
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
    TextureHandle, Ui, ViewportCommand, vec2,
};

use crate::audio::engine::Status;
use crate::audio::loopback::AppSource;
use crate::audio::mixer::{BUSES, VoiceInfo};
use crate::filter::FilterAction;
use crate::images;
use crate::keys;
use crate::model::{
    Cable, Category, DEFAULT_PROFILE, Library, MAX_EXTRA_MICS, Sort, Sound, WindowSize, reorder,
};
use crate::state::{Core, Snapshot, Toast, lock};
use crate::store;
use capture::Capture;
use dialogs::{CategoryHotkey, Confirm, Editor, LinkDialog, ProfileDialog};
use listing::View;
use theme::*;
pub use tray::wake_running;
use widgets::*;

mod grid;
mod listing;
mod overlays;
mod sidebar;
mod top_bar;
mod welcome;

pub fn window_icon() -> egui::IconData {
    egui::IconData {
        rgba: app_icon(64),
        width: 64,
        height: 64,
    }
}

fn size(window: WindowSize) -> egui::Vec2 {
    vec2(window.width as f32, window.height as f32)
}

fn min_size() -> egui::Vec2 {
    vec2(WindowSize::MIN.0 as f32, WindowSize::MIN.1 as f32)
}

/// A sound being dragged to a new place in the grid.
struct Drag {
    id: String,
    title: String,
    target: Option<(String, bool)>, // the sound it goes next to, after it (true) or before
    category: Option<Arc<Category>>, // the one it is held over, in the rail: it goes in it
}

pub struct App {
    core: Arc<Core>,
    view: View,
    query: String,
    window_seen: Option<(WindowSize, f64)>, // not kept yet, and since when (egui time)
    new_category: String,
    adding_category: bool, // the field to name a new category is open
    renaming: Option<(String, String)>, // the category being renamed, and the name typed
    category_drag: Option<String>, // the category being dragged to a new place in the rail
    open_voices: HashSet<u64>, // voices whose volume, speed and loop are shown
    editor: Option<Editor>,
    settings: bool,
    update_open: bool,                                 // the update's window
    update_seen: Option<String>, // the version the user was told about, in the window or by the tray
    settings_opened: u32,        // times opened: a new page of settings starts at its top
    settings_other: bool, // choosing the output of a cable Bruitage does not know: nothing saved yet
    settings_error: Option<(capture::Target, String)>, // about the key being set
    voice_icons: Option<TextureHandle>,
    autostart: bool, // read from the registry when the settings open
    confirm: Option<Confirm>,
    link: Option<LinkDialog>,
    category_hotkey: Option<CategoryHotkey>,
    profile: Option<ProfileDialog>,
    capture: Option<Capture>,
    toasts: Vec<Toast>,
    mic_meter: f32,                      // your voice, with a virtual cable
    extra_meters: [f32; MAX_EXTRA_MICS], // the added microphones
    sounds_meter: f32,
    app_meter: f32,
    out_meters: [f32; BUSES], // what leaves each output
    apps: Vec<AppSource>,     // the open applications, read while the picker is open
    apps_read: Option<f64>,   // when they were last asked for (egui time)
    app_scan: app_scan::AppScan,
    app_picker: bool,
    app_icons: HashMap<String, Option<TextureHandle>>, // by exe, lower case: None if unreadable
    app_choice: Option<String>,
    covers: HashMap<PathBuf, (Option<TextureHandle>, u64)>, // pictures loaded, and the frame that last drew them
    cover_loads: (u64, usize),                              // how many were read in that frame
    invitation: String,                                     // to the shared library, being typed
    downloaded: (u64, HashSet<String>), // titles already fetched, as of that library revision
    seeking: HashMap<u64, f32>,         // voice id -> position (0..1) while its bar is dragged
    warm: Option<String>,               // the sound under the pointer, once decoded ahead
    hover: Option<(String, f64)>,       // the sound under the pointer, since when (egui time)
    selected: HashSet<String>,          // sound ids, picked with Ctrl or Shift + click
    focus: Option<String>, // the sound played last by a click, or edited: the right column shows it
    anchor: Option<String>, // where a Shift + click range starts
    drag: Option<Drag>,
    focus_search: bool,
    snap: Arc<Snapshot>, // the library as drawn, taken again only when it changed
    rev: u64,
    visible: Vec<usize>, // indices of the sounds shown, for that library, view, query and sort
    visible_for: Option<(Arc<Snapshot>, (View, String, Sort))>,
    tray: Option<tray::Tray>,
    quitting: Arc<AtomicBool>, // "Quitter" in the icon's menu: the window closes for real
    hide_at_start: bool,       // launched with Windows: straight to the notification area
    wizard: Option<wizard::Wizard>, // the first time, the installation, in place of the window
    // In the notification area. eframe still runs the window's frames then (winit reports no
    // occlusion on Windows): nothing is built or drawn.
    hidden: Arc<AtomicBool>,
}

impl App {
    /// The window's size at start: the installation wizard's, or the one the app was left with.
    pub fn window(wizard: bool, kept: WindowSize) -> egui::ViewportBuilder {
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
                .with_inner_size(size(kept))
                .with_min_inner_size(min_size())
                .with_maximized(kept.maximized)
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
            core.change(|l| l.settings.install_offered = true);
        }
        let quitting = Arc::new(AtomicBool::new(false));
        let hidden = Arc::new(AtomicBool::new(false));
        let tray = {
            let (ctx, core) = (cc.egui_ctx.clone(), core.clone());
            let (quitting, hidden) = (quitting.clone(), hidden.clone());
            let keys = core.clone();
            let on_command = move |command| match command {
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
                tray::Command::ToggleHotkeys => {
                    core.toggle_hotkeys();
                }
                tray::Command::Quit => {
                    quitting.store(true, Ordering::Relaxed);
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                    ctx.request_repaint();
                }
            };
            tray::start(on_command, move || keys.hotkeys_off())
        };
        App {
            core,
            view: View::All,
            query: String::new(),
            window_seen: None,
            new_category: String::new(),
            adding_category: false,
            renaming: None,
            category_drag: None,
            open_voices: HashSet::new(),
            editor: None,
            settings: false,
            update_open: false,
            update_seen: None,
            settings_opened: 0,
            settings_other: false,
            settings_error: None,
            voice_icons: None,
            autostart: false,
            confirm: None,
            link: None,
            category_hotkey: None,
            profile: None,
            capture: None,
            toasts: Vec::new(),
            mic_meter: 0.0,
            extra_meters: [0.0; MAX_EXTRA_MICS],
            sounds_meter: 0.0,
            app_meter: 0.0,
            out_meters: [0.0; BUSES],
            apps: Vec::new(),
            apps_read: None,
            app_scan: Default::default(),
            app_picker: false,
            app_icons: HashMap::new(),
            app_choice: None,
            covers: HashMap::new(),
            cover_loads: (0, 0),
            invitation: String::new(),
            downloaded: (u64::MAX, HashSet::new()),
            seeking: HashMap::new(),
            warm: None,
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

    /// Keeps the window's size for the next start, once it has stayed the same for a moment: on
    /// its way to another one (dragged, maximized), it goes through sizes nobody chose.
    fn remember_window(&mut self, ctx: &Context) {
        const SETTLED: f64 = 0.5; // seconds
        let kept = self.snap.lib.settings.window;
        let (now, window) = ctx.input(|i| (i.time, i.viewport().clone()));
        let Some(inner) = window.inner_rect.filter(|_| window.minimized != Some(true)) else {
            return;
        };
        // In points of the screen, whatever the zoom of the window (Ctrl and +).
        let inner = inner.size() * ctx.zoom_factor();
        let maximized = window.maximized == Some(true);
        let seen = kept.seen(f64::from(inner.x), f64::from(inner.y), maximized);
        if seen == kept {
            self.window_seen = None;
            return;
        }
        match self.window_seen {
            Some((size, since)) if size == seen => {
                if now - since >= SETTLED {
                    self.window_seen = None;
                    self.core.change(|lib| lib.settings.window = seen);
                    return;
                }
            }
            _ => self.window_seen = Some((seen, now)),
        }
        ctx.request_repaint_after(Duration::from_secs_f64(SETTLED));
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
        !self.dialog_open() && ctx.memory(|m| m.focused().is_none())
    }

    /// The sounds shown, filtered and sorted again only when the library or the view changed.
    fn refresh_visible(&mut self, snap: &Arc<Snapshot>) {
        let lib = &snap.lib;
        // The profile in use may put the category being looked at aside.
        if let View::Category(id) = &self.view
            && !lib.category_shown(id)
        {
            self.set_view(View::All);
        }
        let sort = lib.settings.sort;
        let key = (self.view.clone(), self.query.clone(), sort);
        if let Some((shown, known)) = &mut self.visible_for
            && *known == key
            && (Arc::ptr_eq(shown, snap) || listing::same_list(&shown.lib, lib, sort))
        {
            *shown = snap.clone(); // the next comparison is with this one, which shares the most
            return;
        }
        self.visible = listing::visible(lib, &self.view, &self.query, sort);
        listing::keep_shown(&mut self.selected, lib, &self.visible);
        self.visible_for = Some((snap.clone(), key));
    }

    fn full_width(&self) -> bool {
        matches!(self.view, View::Mixer | View::Voice)
    }

    fn view_category(&self) -> Option<String> {
        match &self.view {
            View::Category(id) => Some(id.clone()),
            _ => None,
        }
    }

    /// The picture of a file, loaded once; None while there is none to read.
    fn picture(&mut self, ctx: &Context, file: PathBuf) -> Option<TextureHandle> {
        const PER_FRAME: usize = 8; // read here, on the window's thread: a screenful would freeze it
        const KEPT: usize = 600; // 100 KB each; more than the largest window shows
        let frame = ctx.cumulative_frame_nr();
        if let Some((known, drawn)) = self.covers.get_mut(&file) {
            *drawn = frame;
            return known.clone();
        }
        if !file.exists() {
            return None; // not fetched yet: looked for again
        }
        if self.cover_loads.0 != frame {
            self.cover_loads = (frame, 0);
        }
        if self.cover_loads.1 == PER_FRAME {
            ctx.request_repaint(); // the others in the next frames
            return None;
        }
        self.cover_loads.1 += 1;
        if self.covers.len() >= KEPT {
            self.covers.retain(|_, (_, drawn)| *drawn + 1 >= frame);
        }
        let texture = images::load(&file).map(|(size, rgba)| {
            ctx.load_texture(
                "cover",
                egui::ColorImage::from_rgba_unmultiplied(size, &rgba),
                egui::TextureOptions::LINEAR,
            )
        });
        self.covers.insert(file, (texture.clone(), frame));
        texture
    }

    /// The icon of an application, None while it has not been read (app_scan.rs).
    fn app_icon(&self, exe: &str) -> Option<TextureHandle> {
        self.app_icons.get(&app_scan::key(exe)).cloned().flatten()
    }

    /// The picture of one of your sounds.
    fn sound_picture(&mut self, ctx: &Context, sound: &Sound) -> Option<TextureHandle> {
        let file = images::path(&sound.id).filter(|_| sound.image)?;
        self.picture(ctx, file)
    }
}

fn next_frame(active: bool, waiting: bool, focused: bool, minimized: bool) -> Option<Duration> {
    match (minimized, active, focused) {
        (true, ..) => None,
        (false, true, true) => Some(Duration::from_millis(33)),
        (false, true, false) => Some(Duration::from_millis(200)),
        (false, false, _) => waiting.then_some(Duration::from_millis(200)),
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
                self.core.change(|l| l.settings.tray_tip_shown = true);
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
                    let kept = self.snap.lib.settings.window;
                    ctx.send_viewport_cmd(ViewportCommand::Decorations(true));
                    ctx.send_viewport_cmd(ViewportCommand::Resizable(true));
                    ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(min_size()));
                    ctx.send_viewport_cmd(ViewportCommand::InnerSize(size(kept)));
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
        // Only where the search is drawn and nothing covers it: the mixing page has no top bar,
        // and under a dialog the key would move the focus out of it. `focus_search` stays set
        // until the search shows, so a Ctrl+F that nothing could take would jump to it later.
        if !self.dialog_open()
            && !self.full_width()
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
            if !self.selected.is_empty() && ctx.input(|i| i.key_pressed(Key::Delete)) {
                self.confirm_removal();
            }
        }
        self.handle_drop(&ctx);
        self.handle_paste(&ctx);

        let rev = self.core.revision();
        if rev != self.rev {
            self.rev = rev;
            self.snap = Arc::new(self.core.snapshot());
            if !self.selected.is_empty() {
                let ids: HashSet<&String> = self.snap.lib.sounds.iter().map(|s| &s.id).collect();
                self.selected.retain(|id| ids.contains(id));
            }
        }
        self.remember_window(&ctx);
        let snap = self.snap.clone();
        let lib = &snap.lib;
        // A clip just kept opens to be cut, once this snapshot holds it.
        if self.editor.is_none() {
            let kept = lock(&self.core.to_edit).take_if(|id| lib.sound(id).is_some());
            if let Some(sound) = kept.as_deref().and_then(|id| lib.sound(id)) {
                self.editor = Some(Editor::open(sound, lib));
                self.set_view(listing::after_keeping(self.view.clone()));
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
            .exact_size(RAIL_WIDTH)
            .frame(Frame::new().fill(theme::SURFACE).inner_margin(Margin {
                left: 0,
                right: 0,
                top: 0,
                bottom: 8,
            }))
            .show(ui, |ui| self.sidebar(ui, &snap));
        // The mixing has the whole width: the sound shown at the right is not its business.
        if !self.full_width() {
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
        // A captured application or an added microphone may make sound at any time: look
        // now and then.
        let waiting = status.app || status.mic || !snap.lib.settings.mix.extra_mics.is_empty();
        let (focused, minimized) = ctx.input(|i| (i.focused, i.viewport().minimized));
        let next = next_frame(
            moving || speaking || self.capture.is_some(),
            waiting,
            focused,
            minimized == Some(true),
        );
        if let Some(delay) = next {
            ctx.request_repaint_after(delay);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(tray) = &self.tray {
            tray.remove();
        }
        self.core.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_draws_less_behind_another_one() {
        let ms = |active, waiting, focused, minimized| {
            next_frame(active, waiting, focused, minimized).map(|d| d.as_millis())
        };
        assert_eq!(ms(true, true, true, false), Some(33));
        assert_eq!(ms(true, true, false, false), Some(200));
        assert_eq!(ms(false, true, true, false), Some(200));
        assert_eq!(ms(false, false, true, false), None);
        assert_eq!(ms(true, true, false, true), None);
    }
}
