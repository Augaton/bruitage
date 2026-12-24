// The bar at the bottom, as Voicemod's: a pill of round buttons in the middle (stop everything, the
// big microphone that cuts or brings back what the others hear, "listen to me", the sound clicked
// last), at its left the one thing to know first: do the others hear your sounds? At its right,
// that the hotkeys are suspended, while they are.
use eframe::egui::{
    self, Align, CornerRadius, Label, Layout, Rect, RichText, Sense, Stroke, StrokeKind, Ui,
    UiBuilder, Vec2, pos2, vec2,
};

use super::App;
use super::panel::Sending;
use super::theme::*;
use super::widgets::*;
use crate::audio::mixer::CABLE;
use crate::model::{Cable, GlobalAction, Library};

// 14 pixels of margin each side of the four buttons (44 + 72 + 44 + 44) and their three gaps.
const PILL: Vec2 = vec2(274.0, 60.0);
const SMALL: f32 = 44.0;
/// The microphone is taller than the pill: it stands out of it, with its glow.
const BIG: f32 = 72.0;
/// Under this width the status is only its icon: the words are in its tooltip.
const ROOM_FOR_WORDS: f32 = 190.0;

impl App {
    pub(super) fn command_bar(&mut self, ui: &mut Ui, lib: &Library, state: &Sending) {
        let full = ui.max_rect();
        let pill = Rect::from_center_size(full.center(), PILL);
        let left = Rect::from_min_max(
            pos2(full.left() + 24.0, full.top()),
            pos2(pill.left() - 16.0, full.bottom()),
        );
        if left.width() > 36.0 {
            let layout = Layout::left_to_right(Align::Center);
            ui.scope_builder(UiBuilder::new().max_rect(left).layout(layout), |ui| {
                self.status(ui, state, left.width());
            });
        }
        if self.core.hotkeys_off() {
            let right = Rect::from_min_max(
                pos2(pill.right() + 16.0, full.top()),
                pos2(full.right() - 24.0, full.bottom()),
            );
            let layout = Layout::right_to_left(Align::Center);
            ui.scope_builder(UiBuilder::new().max_rect(right).layout(layout), |ui| {
                self.hotkeys_off(ui);
            });
        }
        let p = ui.painter();
        let round = CornerRadius::same((PILL.y / 2.0) as u8);
        p.rect_filled(pill, round, WELL);
        p.rect_stroke(
            pill,
            round,
            Stroke::new(1.0, LINE_STRONG),
            StrokeKind::Inside,
        );
        let inside = pill.shrink2(vec2(14.0, 0.0));
        let layout = Layout::left_to_right(Align::Center);
        ui.scope_builder(UiBuilder::new().max_rect(inside).layout(layout), |ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            self.pill(ui, lib, state);
        });
    }

    /// Said for as long as it lasts: a key that does nothing would look like a fault.
    fn hotkeys_off(&mut self, ui: &mut Ui) {
        let text = RichText::new("Raccourcis suspendus").color(BRAND);
        let button = egui::Button::new(text)
            .stroke(Stroke::new(1.0, BRAND))
            .truncate();
        let tip = format!(
            "Les touches vont aux autres applis. Clic : reprendre les raccourcis. {}",
            self.global_hint(GlobalAction::ToggleHotkeys)
        );
        if ui.add(button).on_hover_text(tip).clicked() {
            self.core.toggle_hotkeys();
        }
    }

    fn pill(&mut self, ui: &mut Ui, lib: &Library, state: &Sending) {
        let tip = format!("Tout arrêter. {}", self.global_hint(GlobalAction::StopAll));
        if round_button(ui, I_STOP, &tip, false, SMALL).clicked() {
            self.core.stop_all();
        }

        // What the others hear: on while it goes out, a click cuts it, another brings it back.
        let can = matches!(state, Sending::Live | Sending::SoundsOff | Sending::Muted);
        let on = matches!(state, Sending::Live | Sending::SoundsOff);
        // With the filter your voice is Windows' own microphone: this bus carries the sounds, the
        // application and the added microphones, not your voice.
        let voice = if lib.settings.cable_device == Cable::Filter {
            " Ta voix, avec le filtre, reste celle de Windows."
        } else {
            ""
        };
        let tip = match state {
            Sending::Muted => "Remettre ce que Bruitage envoie aux autres".to_string(),
            Sending::Live | Sending::SoundsOff => {
                format!("Couper ce que Bruitage envoie aux autres.{voice}")
            }
            _ => "Aucun envoi aux autres n’est réglé".to_string(),
        };
        let mic = ui
            .add_enabled_ui(can, |ui| mic_button(ui, &tip, on, BIG, PILL.y))
            .inner;
        if mic.clicked() {
            let muted = self.core.engine.output_muted()[CABLE];
            self.core.engine.set_output_muted(CABLE, !muted);
        }

        let listening = self.core.listening();
        let sending = !matches!(lib.settings.cable_device, Cable::Off | Cable::Unset);
        let ear = ui
            .add_enabled_ui(sending, |ui| {
                ring_button(
                    ui,
                    I_HEADPHONES,
                    "M’écouter : entends au casque ce que les autres reçoivent, ta voix comprise",
                    listening,
                    SMALL,
                )
            })
            .inner;
        if ear.clicked() {
            self.core.set_listening(!listening);
        }

        self.last_played(ui, lib);
    }

    /// The sound clicked last, small: a click plays it again.
    fn last_played(&mut self, ui: &mut Ui, lib: &Library) {
        let (rect, resp) = ui.allocate_exact_size(vec2(SMALL, SMALL), Sense::click());
        let radius = CornerRadius::same(10);
        let Some(sound) = self.focus.as_deref().and_then(|id| lib.sound(id)) else {
            ui.painter().rect_filled(rect, radius, SURFACE_3);
            return;
        };
        let picture = self.sound_picture(ui.ctx(), sound);
        cover_in(ui, rect, radius, &sound.title, picture.as_ref());
        ui.painter().rect_stroke(
            rect,
            radius,
            Stroke::new(
                2.0,
                if resp.has_focus() {
                    ACCENT
                } else {
                    LINE_STRONG
                },
            ),
            StrokeKind::Inside,
        );
        let label = format!("Rejouer « {} »", sound.title);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
        if resp.on_hover_text(&label).clicked() {
            self.core.trigger(&sound.id);
        }
    }

    /// Do the others hear you? Its icon and its title, then what to do about it, or the level
    /// that goes out while all is well. `width` is the room there is.
    fn status(&mut self, ui: &mut Ui, state: &Sending, width: f32) {
        let (icon, tint, title, text): (_, _, _, &str) = match state {
            Sending::Live => (
                I_CHECK,
                OK,
                "Les autres t’entendent",
                "Tes sons passent dans ton micro.",
            ),
            Sending::Local => (
                I_HEADPHONES,
                TEXT_2,
                "Seulement dans ton casque",
                "Rien n’est envoyé aux autres.",
            ),
            Sending::SoundsOff => (
                I_HEADPHONES,
                TEXT_2,
                "Tes sons restent chez toi",
                "Ils ne vont pas aux autres : « Autres » est éteint dans la bande Sons.",
            ),
            Sending::Muted => (
                I_WARNING,
                BRAND,
                "Les autres ne t’entendent pas",
                "La sortie « Les autres » est coupée.",
            ),
            Sending::Problem { reason, .. } => {
                (I_WARNING, BRAND, "Toi seul entends les sons", reason)
            }
        };
        let icon = RichText::new(icon).font(icon_font(18.0)).color(tint);
        if width < ROOM_FOR_WORDS {
            let said = format!("{title}. {text}");
            if ui
                .add(Label::new(icon).sense(Sense::click()))
                .on_hover_text(said)
                .clicked()
                && !matches!(state, Sending::Live | Sending::Muted)
            {
                self.open_settings();
            }
            return;
        }
        ui.add_sized(vec2(24.0, 24.0), Label::new(icon));
        // The words are centered in the bar by the room they took the frame before: the height
        // of a block is known only once it is laid out, and changes with the state.
        let id = egui::Id::unique("bar_status_height");
        let known: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(36.0);
        let block = ui.allocate_ui_with_layout(
            vec2(ui.available_width(), known),
            Layout::top_down(Align::Min),
            |ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.add(Label::new(RichText::new(title).family(strong()).size(13.0)).truncate());
                match state {
                    Sending::Live => {
                        ui.allocate_ui(vec2(150.0, 12.0), |ui| {
                            meter(ui, self.out_meters[CABLE], "Niveau envoyé aux autres");
                        });
                    }
                    _ => {
                        let line =
                            Label::new(RichText::new(text).size(12.0).color(TEXT_3)).truncate();
                        ui.add(line).on_hover_text(text);
                    }
                }
                self.status_action(ui, state);
            },
        );
        let height = block.response.rect.height();
        if (height - known).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(id, height));
            ui.request_repaint();
        }
    }

    /// The button that settles what the status says is wrong.
    fn status_action(&mut self, ui: &mut Ui, state: &Sending) {
        match state {
            Sending::Live | Sending::Muted => {}
            Sending::Local => {
                if ui.button("Changer").clicked() {
                    self.open_settings();
                }
            }
            Sending::SoundsOff => {
                if primary(ui, "Les envoyer aux autres").clicked() {
                    self.core
                        .edit(|lib| lib.settings.mix.sounds_sends.set(CABLE, true));
                    self.core.save();
                    self.core.configure_audio();
                }
            }
            Sending::Problem { download, .. } => {
                ui.horizontal(|ui| {
                    if primary(ui, "Régler").clicked() {
                        self.open_settings();
                    }
                    if *download && ui.button("Obtenir VB-Cable").clicked() {
                        crate::open_url("https://vb-audio.com/Cable/");
                    }
                });
            }
        }
    }
}
