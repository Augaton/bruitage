// The column on the right: the sound you clicked last, as Voicemod shows the one you picked: its
// picture, its name and hotkey, its volume, how it starts again, and a few options. Under it,
// what plays now. Nothing here is shown that does not apply: no list of what plays while nothing
// does.
use eframe::egui::{
    self, Align, CornerRadius, Frame, Label, Layout, Margin, Rect, RichText, ScrollArea, Sense, Ui,
    UiBuilder, pos2, vec2,
};

use super::App;
use super::dialogs::Editor;
use super::theme::*;
use super::widgets::*;
use crate::audio::mixer::VoiceInfo;
use crate::keys;
use crate::model::{Library, Mode, format_time};

const BANNER_H: f32 = 128.0;
const THUMB: f32 = 76.0;
/// The ways a sound starts again, with their icon.
const MODES: [(Mode, &str); 4] = [
    (Mode::Default, I_SETTINGS),
    (Mode::Overlap, I_LAYERS),
    (Mode::Restart, I_RESTART),
    (Mode::Toggle, I_PLAY),
];
const MODE_BUTTON: f32 = 46.0;

/// A title with its icon, and a line over it.
fn section_title(ui: &mut Ui, icon: &str, title: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        ui.label(RichText::new(icon).font(icon_font(16.0)).color(TEXT_2));
        ui.label(RichText::new(title).family(strong()).color(TEXT));
    });
}

/// The padding of a section of the column, and the line that ends the one before.
fn section(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    ui.add_space(2.0);
    ui.separator();
    Frame::new()
        .inner_margin(Margin::symmetric(16, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 10.0;
            content(ui);
        });
}

impl App {
    pub(super) fn micro_panel(&mut self, ui: &mut Ui, lib: &Library, voices: &[VoiceInfo]) {
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            self.sound_panel(ui, lib);
            let playing = !voices.is_empty() || self.core.app_source().is_some();
            if playing || self.core.engine.solo().iter().any(|&on| on) {
                section(ui, |ui| {
                    self.solo_notice(ui);
                    self.now_playing(ui, voices);
                });
            }
        });
    }

    /// The sound clicked last: its picture over the full width, then its settings. Each change is
    /// kept at once, as in the mixing.
    fn sound_panel(&mut self, ui: &mut Ui, lib: &Library) {
        let Some(sound) = self.focus.as_deref().and_then(|id| lib.sound(id)) else {
            Frame::new().inner_margin(Margin::same(16)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                hint(
                    ui,
                    "Clique sur un son pour le jouer : ses réglages s’affichent ici.",
                );
            });
            return;
        };
        let picture = self.sound_picture(ui.ctx(), sound);
        let (banner, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), BANNER_H), Sense::hover());
        cover_in(
            ui,
            banner,
            CornerRadius::ZERO,
            &sound.title,
            picture.as_ref(),
        );
        let star = Rect::from_min_size(
            pos2(banner.right() - 12.0 - 36.0, banner.top() + 12.0),
            vec2(36.0, 36.0),
        );
        let (icon, tip) = if sound.favorite {
            (I_STAR, "Retirer des favoris")
        } else {
            (I_STAR_OUTLINE, "Ajouter aux favoris")
        };
        let favorite = ui
            .scope_builder(UiBuilder::new().max_rect(star), |ui| {
                round_button(ui, icon, tip, sound.favorite, 36.0).clicked()
            })
            .inner;
        // The picture again, small, across the edge of the banner.
        let thumb = Rect::from_min_size(
            pos2(banner.left() + 16.0, banner.bottom() - THUMB / 2.0),
            vec2(THUMB, THUMB),
        );
        ui.painter().rect_filled(thumb.expand(3.0), 17, SURFACE);
        cover_in(
            ui,
            thumb,
            CornerRadius::same(14),
            &sound.title,
            picture.as_ref(),
        );
        ui.add_space(THUMB / 2.0 + 10.0);

        let (id, mode, mut volume, mut rate) = (
            sound.id.clone(),
            sound.mode,
            sound.volume as f32,
            sound.rate as f32,
        );
        let mut edit = false;
        Frame::new()
            .inner_margin(Margin::symmetric(16, 0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.add(
                    Label::new(RichText::new(&sound.title).family(strong()).size(15.0)).truncate(),
                );
                let meta = match sound.duration {
                    Some(d) => format!("{} · joué {} fois", format_time(d), sound.plays),
                    None => format!("Joué {} fois", sound.plays),
                };
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let key = match &sound.hotkey {
                            Some(k) => keys::format_accelerator(k),
                            None => "Ajouter raccourci".to_string(),
                        };
                        edit |= icon_text(ui, I_KEYBOARD, &key)
                            .on_hover_text("Choisir le raccourci global de ce son")
                            .clicked();
                        edit |= icon_button(ui, I_EDIT, "Modifier le son", false).clicked();
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.add(
                                Label::new(RichText::new(meta).color(TEXT_3).size(12.0)).truncate(),
                            );
                        });
                    });
                });
            });

        // The volume the sound starts at: the bar, and what it is set to.
        section(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let width = ui.available_width() - 52.0 - 8.0;
                let bar = bar_slider(
                    ui,
                    &mut volume,
                    0.0..=2.0,
                    vec2(width, 40.0),
                    I_VOLUME,
                    "Volume",
                );
                value_box(ui, volume, "Volume du son");
                if bar.changed() {
                    let v = f64::from((volume * 100.0).round() / 100.0);
                    self.core
                        .edit(|lib| lib.sound_mut(&id).map(|s| s.volume = v));
                    self.core.save();
                }
            });
        });

        section(ui, |ui| {
            section_title(ui, I_LOOP, "Mode de lecture");
            let mut chosen = None;
            ui.horizontal(|ui| {
                let gap = (ui.available_width() - MODE_BUTTON * 4.0) / 3.0;
                ui.spacing_mut().item_spacing.x = gap.max(4.0);
                for (m, icon) in MODES {
                    if round_button(ui, icon, m.label(), mode == m, MODE_BUTTON).clicked() {
                        chosen = Some(m);
                    }
                }
            });
            ui.vertical_centered(|ui| {
                ui.add(Label::new(RichText::new(mode.label()).size(12.0).color(TEXT_3)).wrap());
            });
            if let Some(m) = chosen {
                self.core.edit(|lib| lib.sound_mut(&id).map(|s| s.mode = m));
                self.core.save();
            }
        });

        section(ui, |ui| {
            section_title(ui, I_EQUALIZER, "Options de lecture");
            ui.label(RichText::new(format!("Vitesse   {}", rate_label(rate))).color(TEXT_2));
            let width = ui.available_width() - 8.0;
            if slider(ui, &mut rate, 0.5..=2.0, width, "Vitesse du son").changed() {
                let r = f64::from((rate * 20.0).round() / 20.0);
                self.core.edit(|lib| lib.sound_mut(&id).map(|s| s.rate = r));
                self.core.save();
            }
            let cut = ui.add_sized(
                vec2(ui.available_width(), 34.0),
                egui::Button::new(format!("{I_CUT}  Découper et régler…")),
            );
            edit |= cut
                .on_hover_text("Début, fin, fondus, image, raccourci")
                .clicked();
        });

        if favorite {
            self.core
                .edit(|lib| lib.sound_mut(&id).map(|s| s.favorite = !s.favorite));
            self.core.save();
        }
        if edit && let Some(sound) = lib.sound(&id) {
            self.editor = Some(Editor::open(sound, lib));
        }
    }
}
