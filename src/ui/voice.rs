use eframe::egui::{
    self, Align2, Color32, FontId, Frame, Margin, Rect, Response, RichText, Role, ScrollArea,
    Sense, Stroke, StrokeKind, TextureHandle, Ui, Vec2, WidgetInfo, pos2, vec2,
};

use super::App;
use super::capture::Target;
use super::dialogs::hotkey_button;
use super::theme::*;
use super::widgets::*;
use crate::model::{Cable, FilterStatus, GlobalAction, Library, VoiceEffect, VoiceGroup};
use crate::state::lock;

const SHEET: &[u8] = include_bytes!("../../res/voix.png");
const COLUMNS: usize = 8;
const ROWS: usize = 4;
const TILE: Vec2 = vec2(108.0, 102.0);
const FACE: f32 = 58.0;

struct Page<'a> {
    on: bool,
    effect: VoiceEffect,
    amount: u8,
    hotkey: Option<&'a String>,
    capturing: bool,
    error: Option<&'a str>,
    notice: Option<&'a str>,
    usable: bool,
}

const WAITING: &str = "En attente du filtre micro";

fn state_text(on: bool, waiting: bool) -> &'static str {
    match (on, waiting) {
        (true, true) => WAITING,
        (true, false) => "Les autres entendent cette voix",
        (false, _) => "Coupé : ta voix est normale",
    }
}

fn filter_notice(cable: &Cable, filter: Option<&FilterStatus>) -> Option<&'static str> {
    if *cable != Cable::Filter {
        return Some("Le modificateur de voix ne marche qu’avec le filtre micro.");
    }
    match filter.filter(|s| s.ok) {
        Some(s) if s.installed.is_empty() => Some("Le filtre micro n’est pas installé."),
        Some(s) if s.outdated => Some("Mets d’abord le filtre micro à jour."),
        _ => None,
    }
}

#[derive(Debug, Default, PartialEq)]
struct Changes {
    on: Option<bool>,
    effect: Option<VoiceEffect>,
    amount: Option<u8>,
    capture: bool,
    settings: bool,
}

fn colors(group: VoiceGroup) -> (Color32, Color32) {
    match group {
        VoiceGroup::Characters => COVERS[2],
        VoiceGroup::Devices => COVERS[0],
        VoiceGroup::Places => COVERS[1],
    }
}

fn icon_uv(effect: VoiceEffect) -> Rect {
    let at = effect.code() as usize - 1;
    let cell = vec2(1.0 / COLUMNS as f32, 1.0 / ROWS as f32);
    let corner = pos2(
        (at % COLUMNS) as f32 * cell.x,
        (at / COLUMNS) as f32 * cell.y,
    );
    Rect::from_min_size(corner, cell)
}

fn load_icons(ctx: &egui::Context) -> TextureHandle {
    let sheet = image::load_from_memory(SHEET).map(image::DynamicImage::into_rgba8);
    let picture = sheet.map_or_else(
        |_| egui::ColorImage::filled([1, 1], Color32::TRANSPARENT),
        |s| {
            let size = [s.width() as usize, s.height() as usize];
            egui::ColorImage::from_rgba_unmultiplied(size, s.as_raw())
        },
    );
    let options = egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear));
    ctx.load_texture("voix", picture, options)
}

fn face(ui: &Ui, rect: Rect, effect: VoiceEffect, icons: &TextureHandle) {
    let (fill, ink) = colors(effect.group());
    ui.painter().rect_filled(rect, 12, fill);
    let icon = Rect::from_center_size(rect.center(), rect.size() * 0.78);
    ui.painter().image(icons.id(), icon, icon_uv(effect), ink);
}

fn voice_tile(ui: &mut Ui, effect: VoiceEffect, selected: bool, icons: &TextureHandle) -> Response {
    let enabled = ui.is_enabled();
    let (rect, resp) = ui.allocate_exact_size(TILE, Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::Button, enabled, selected, effect.label()));
    let (fill, line) = match (selected, resp.hovered() && enabled) {
        (true, _) => (ACCENT_SOFT, Stroke::new(2.0, ACCENT)),
        (false, true) => (SURFACE_3, Stroke::new(1.0, LINE_STRONG)),
        (false, false) => (SURFACE, Stroke::new(1.0, LINE)),
    };
    let p = ui.painter();
    p.rect(rect, RADIUS, fill, line, StrokeKind::Inside);
    if resp.has_focus() {
        p.rect_stroke(
            rect.expand(2.0),
            RADIUS + 2,
            Stroke::new(1.5, ACCENT),
            StrokeKind::Outside,
        );
    }
    let at = pos2(rect.center().x, rect.top() + 11.0 + FACE / 2.0);
    face(
        ui,
        Rect::from_center_size(at, Vec2::splat(FACE)),
        effect,
        icons,
    );
    let (font, ink) = match (selected, enabled) {
        (true, _) => (FontId::new(13.0, strong()), ACCENT),
        (false, true) => (FontId::proportional(13.0), TEXT),
        (false, false) => (FontId::proportional(13.0), TEXT_3),
    };
    ui.painter().text(
        pos2(rect.center().x, rect.bottom() - 16.0),
        Align2::CENTER_CENTER,
        effect.label(),
        font,
        ink,
    );
    if resp.gained_focus() {
        resp.scroll_to_me(None);
    }
    resp
}

fn header(ui: &mut Ui, page: &Page, icons: &TextureHandle, changes: &mut Changes) {
    Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0, LINE))
        .corner_radius(RADIUS)
        .inner_margin(Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(FACE), Sense::hover());
                face(ui, rect, page.effect, icons);
                ui.allocate_ui(vec2(200.0, FACE), |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(200.0);
                        ui.add_space(8.0);
                        ui.spacing_mut().item_spacing.y = 3.0;
                        ui.label(
                            RichText::new(page.effect.label())
                                .family(strong())
                                .size(18.0)
                                .color(TEXT),
                        );
                        let state = state_text(page.on, page.notice.is_some());
                        ui.label(RichText::new(state).size(12.5).color(TEXT_2));
                    });
                });
                let width = (ui.available_width() - 180.0 - 40.0 - 3.0 * 16.0).max(80.0);
                ui.allocate_ui(vec2(width, FACE), |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(width);
                        ui.add_space(8.0);
                        let text = format!("Intensité : {} %", page.amount);
                        ui.label(RichText::new(text).size(12.5).color(TEXT_2));
                        let mut amount = f32::from(page.amount) / 100.0;
                        if slider(ui, &mut amount, 0.0..=1.0, width, "Intensité de la voix")
                            .changed()
                        {
                            changes.amount = Some((amount * 100.0).round() as u8);
                        }
                    });
                });
                changes.capture = hotkey_button(
                    ui,
                    page.hotkey,
                    page.capturing,
                    GlobalAction::ToggleVoice.label(),
                );
                let mut on = page.on;
                if switch(ui, &mut on, "Modifier ma voix").changed() {
                    changes.on = Some(on);
                }
            });
            if let Some(error) = page.error {
                ui.label(RichText::new(error).color(DANGER));
            }
        });
}

fn show(ui: &mut Ui, page: &Page, icons: &TextureHandle) -> Changes {
    let mut changes = Changes::default();
    ui.add_space(14.0);
    ui.label(RichText::new("Voix").family(strong()).size(17.0));
    ui.add_space(8.0);
    if let Some(notice) = page.notice {
        ui.horizontal(|ui| {
            ui.label(RichText::new(notice).color(BRAND));
            changes.settings = ui.button("Ouvrir les réglages").clicked();
        });
        ui.add_space(8.0);
    }
    ui.add_enabled_ui(page.usable, |ui| {
        header(ui, page, icons, &mut changes);
        for group in VoiceGroup::ALL {
            ui.add_space(14.0);
            heading(ui, group.label());
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(GAP);
                for effect in VoiceEffect::all().filter(|e| e.group() == group) {
                    let selected = page.on && effect == page.effect;
                    if voice_tile(ui, effect, selected, icons).clicked() {
                        changes.effect = Some(effect);
                        changes.on = Some(!selected);
                    }
                }
            });
        }
        ui.add_space(10.0);
        let text = if page.effect.delays_voice() {
            "Reclique sur la voix choisie pour la couper. Celle-ci ajoute jusqu’à 16 ms de retard."
        } else {
            "Reclique sur la voix choisie pour la couper. Celle-ci n’ajoute pas de retard."
        };
        hint(ui, text);
    });
    ui.add_space(12.0);
    changes
}

impl App {
    fn voice_notice(&self, lib: &Library) -> Option<&'static str> {
        let filter = lock(&self.core.filter);
        filter_notice(&lib.settings.cable_device, filter.status.as_ref())
    }

    pub(super) fn voice_badge(&self, lib: &Library) -> Option<(String, Color32)> {
        let (effect, _) = lib.settings.voice_effect()?;
        let (state, color) = match self.voice_notice(lib) {
            Some(_) => ("en attente du filtre micro", BRAND),
            None => ("les autres l’entendent", ACCENT),
        };
        Some((format!("{} : {state}", effect.label()), color))
    }

    pub(super) fn voice_page(&mut self, ui: &mut Ui, lib: &Library) {
        let icons = self
            .voice_icons
            .get_or_insert_with(|| load_icons(ui.ctx()))
            .clone();
        let target = Target::Global(GlobalAction::ToggleVoice);
        let usable = lib.settings.cable_device == Cable::Filter;
        let notice = self.voice_notice(lib);
        let mix = &lib.settings.mix;
        let error = self.settings_error.as_ref().filter(|(t, _)| *t == target);
        let page = Page {
            on: usable && mix.voice_changer,
            effect: mix.voice_effect,
            amount: mix.voice_amount,
            hotkey: lib.settings.hotkeys.toggle_voice.as_ref(),
            capturing: self.capture.as_ref().is_some_and(|c| c.target == target),
            error: error.map(|(_, e)| e.as_str()),
            notice,
            usable,
        };
        let changes = ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.set_width(ui.available_width() - 14.0);
                show(ui, &page, &icons)
            })
            .inner;
        if changes.on.is_some() || changes.effect.is_some() || changes.amount.is_some() {
            self.core.change(|lib| {
                let mix = &mut lib.settings.mix;
                mix.voice_changer = changes.on.unwrap_or(mix.voice_changer);
                mix.voice_effect = changes.effect.unwrap_or(mix.voice_effect);
                mix.voice_amount = changes.amount.unwrap_or(mix.voice_amount);
            });
            self.core.refresh_voice_effect();
        }
        if changes.capture {
            self.settings_error = None;
            self.start_capture(target);
        }
        if changes.settings {
            self.open_settings();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_voice_has_its_icon() {
        let sheet = image::load_from_memory(SHEET).unwrap().into_rgba8();
        assert_eq!(VoiceEffect::all().count(), COLUMNS * ROWS);
        let (w, h) = (sheet.width() as f32, sheet.height() as f32);
        for effect in VoiceEffect::all() {
            let uv = icon_uv(effect);
            let (x0, x1) = ((uv.left() * w) as u32, (uv.right() * w) as u32);
            let (y0, y1) = ((uv.top() * h) as u32, (uv.bottom() * h) as u32);
            let inked = (y0..y1)
                .flat_map(|y| (x0..x1).map(move |x| (x, y)))
                .filter(|&(x, y)| sheet.get_pixel(x, y)[3] > 128)
                .count();
            assert!(inked > 200, "{}", effect.label());
        }
    }

    #[test]
    fn a_voice_the_filter_cannot_play_is_not_said_to_be_heard() {
        let mut filter = FilterStatus {
            ok: true,
            ..Default::default()
        };
        let waits = |f: Option<&FilterStatus>| filter_notice(&Cable::Filter, f).is_some();
        assert!(waits(Some(&filter)));
        filter.installed.push("Micro".into());
        assert!(!waits(Some(&filter)));
        filter.outdated = true;
        assert!(waits(Some(&filter)));
        assert!(!waits(None));
        assert!(filter_notice(&Cable::Off, None).is_some());
        assert_eq!(state_text(true, true), WAITING);
        assert_ne!(state_text(true, false), WAITING);
    }

    #[test]
    fn a_tile_picks_its_voice_and_the_picked_one_cuts_it() {
        let ctx = egui::Context::default();
        crate::ui::theme::install(&ctx);
        let icons = load_icons(&ctx);
        let deep = VoiceEffect::default();
        let press = |on: bool, usable: bool| {
            let page = Page {
                on,
                effect: deep,
                amount: 50,
                hotkey: None,
                capturing: false,
                error: None,
                notice: None,
                usable,
            };
            let mut found = Changes::default();
            let mut at = pos2(0.0, 0.0);
            for step in 0..4 {
                let mut input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 900.0))),
                    ..Default::default()
                };
                input.events.push(egui::Event::PointerMoved(at));
                if step >= 2 {
                    input.events.push(egui::Event::PointerButton {
                        pos: at,
                        button: egui::PointerButton::Primary,
                        pressed: step == 2,
                        modifiers: egui::Modifiers::NONE,
                    });
                }
                let mut out = ctx.run_ui(input, |ui| {
                    let changes = show(ui, &page, &icons);
                    if changes != Changes::default() {
                        found = changes;
                    }
                });
                out.textures_delta.clear();
                at = out
                    .shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        egui::Shape::Text(t) if t.galley.text() == deep.label() => {
                            Some(t.pos + t.galley.size() / 2.0)
                        }
                        _ => None,
                    })
                    .next_back()
                    .unwrap();
            }
            found
        };
        let picked = press(false, true);
        assert_eq!((picked.effect, picked.on), (Some(deep), Some(true)));
        assert_eq!(press(true, true).on, Some(false));
        assert_eq!(press(false, false), Changes::default());
    }
}
