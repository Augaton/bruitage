// The building blocks of the mixing page: a group of strips in a card, one strip, its header, its
// fader with the level beside it and the mute and the value under it, and the buttons that say
// where a source goes. Nothing here knows the audio: mixer.rs and panel.rs fill them.
use eframe::egui::{
    self, Align, Color32, Frame, Label, Layout, Margin, Response, RichText, Stroke, Ui, UiBuilder,
    vec2,
};

use super::theme::*;
use super::widgets::*;
use crate::audio::mixer::{BUSES, CABLE, MONITOR};
use crate::model::Sends;

/// What the buttons that send a source to an output say.
pub(super) const SHORT: [&str; BUSES] = ["Moi", "Autres", "S3", "S4"];
/// What the outputs are called.
pub(super) const LONG: [&str; BUSES] = ["Mon casque", "Les autres", "Sortie 3", "Sortie 4"];

pub(super) const SOLO_TIP: &str =
    "Écouter seule au casque. Ce que les autres entendent ne change pas.";

/// The width of a strip with one fader, inside its margins; all the strips are as tall as each
/// other, so that their faders line up.
pub(super) const STRIP_INNER: f32 = 112.0;
const STRIP_H: f32 = 408.0;
pub(super) const FADER_H: f32 = 230.0;
/// A column of a strip with several faders: a send button over a fader over its value.
pub(super) const COL_W: f32 = 60.0;
/// A send button, and the room kept for the buttons of a strip: two rows of two.
pub(super) const SEND_W: f32 = 52.0;
pub(super) const SENDS_H: f32 = 52.0;
/// The room of the note under a strip's name, and of that note and the send buttons together:
/// an output has no buttons, its note takes both.
pub(super) const NOTE_H: f32 = 32.0;
pub(super) const OUT_NOTE_H: f32 = NOTE_H + 6.0 + SENDS_H;
/// What a fader and its meter take: the meter, the room between, the fader.
const FADER_W: f32 = 8.0 + 10.0 + 42.0;

/// The colour of what goes to an output: yellow for your headphones, the accent for the others.
pub(super) fn bus_tint(bus: usize) -> Color32 {
    match bus {
        MONITOR => HEADPHONES,
        CABLE => ACCENT,
        _ => TEXT_2,
    }
}

fn bus_soft(bus: usize) -> Color32 {
    match bus {
        MONITOR => HEADPHONES_SOFT,
        CABLE => ACCENT_SOFT,
        _ => HOVER,
    }
}

/// A small square button with a letter on it ("S" for solo).
pub(super) fn letter_button(ui: &mut Ui, text: &str, on: bool, tip: &str) -> Response {
    ui.add(
        egui::Button::new(RichText::new(text).family(strong()))
            .selected(on)
            .min_size(vec2(28.0, 28.0)),
    )
    .on_hover_text(tip)
}

/// A group of strips in a card, its name centered above: "ENTRÉES", "SOURCES", "SORTIES".
pub(super) fn group_card(ui: &mut Ui, title: &str, content: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0, LINE))
        .corner_radius(12)
        .inner_margin(Margin::symmetric(8, 12))
        .show(ui, |ui| {
            // A frame takes the layout of where it is: the card's own is a column.
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                // The title is centered over what is under it, which is known only once it is
                // laid out: its room is kept, and it is put there after.
                let top = ui.cursor().top();
                ui.add_space(30.0);
                let row = ui.horizontal_top(content).response.rect;
                let room = egui::Rect::from_min_size(
                    egui::pos2(row.left(), top),
                    vec2(row.width().max(60.0), 20.0),
                );
                ui.scope_builder(
                    UiBuilder::new()
                        .max_rect(room)
                        .layout(Layout::top_down(Align::Center)),
                    |ui| {
                        let text = RichText::new(title.to_uppercase())
                            .family(strong())
                            .size(12.0)
                            .color(TEXT_3);
                        ui.add(Label::new(text).selectable(false));
                    },
                );
            });
        });
}

/// One strip of a group: a column of a fixed width, a line on its left if another comes before.
pub(super) fn strip_frame(ui: &mut Ui, inner: f32, content: impl FnOnce(&mut Ui)) {
    // Nothing laid out yet in this row: it is the first.
    let first = ui.min_rect().width() < 1.0;
    let frame = Frame::new()
        .inner_margin(Margin::symmetric(8, 0))
        .show(ui, |ui| {
            ui.set_width(inner);
            ui.set_min_height(STRIP_H);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                content(ui);
            });
        });
    if !first {
        let rect = frame.response.rect;
        ui.painter()
            .vline(rect.left(), rect.y_range(), Stroke::new(1.0, LINE));
    }
}

/// The strip that ends a row of strips: what adds one.
pub(super) fn add_card(ui: &mut Ui, title: &str, content: impl FnOnce(&mut Ui)) {
    strip_frame(ui, STRIP_INNER, |ui| {
        ui.add_space(5.0);
        ui.label(RichText::new(title).family(strong()).color(TEXT_2));
        content(ui);
    });
}

/// The name of a strip with its icon, and what goes at its right (a button) in a line of one
/// height.
pub(super) fn strip_header(
    ui: &mut Ui,
    icon: &str,
    tint: Color32,
    name: &str,
    tip: &str,
    dim: bool,
    trailing: impl FnOnce(&mut Ui),
) {
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 28.0),
        Layout::right_to_left(Align::Center),
        |ui| {
            trailing(ui);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if !icon.is_empty() {
                    ui.label(RichText::new(icon).font(icon_font(15.0)).color(tint));
                }
                let color = if dim { TEXT_3 } else { TEXT };
                ui.add(Label::new(RichText::new(name).family(strong()).color(color)).truncate())
                    .on_hover_text(tip);
            });
        },
    );
}

/// A button that sends a source to one output, or stops sending it: in the colour of that
/// output while it does.
pub(super) fn send_button(ui: &mut Ui, bus: usize, on: bool, source: &str) -> Response {
    let state = if on { "envoyé à" } else { "pas envoyé à" };
    let (tint, soft) = (bus_tint(bus), bus_soft(bus));
    ui.scope(|ui| {
        ui.spacing_mut().button_padding = vec2(4.0, 2.0);
        let selection = &mut ui.visuals_mut().selection;
        selection.bg_fill = soft;
        selection.stroke = Stroke::new(1.0, tint);
        let text = RichText::new(SHORT[bus])
            .size(12.0)
            .color(if on { tint } else { TEXT_3 });
        ui.add_sized(
            vec2(SEND_W, 24.0),
            egui::Button::new(text)
                .selected(on)
                .corner_radius(12)
                .wrap_mode(egui::TextWrapMode::Extend),
        )
    })
    .inner
    .on_hover_text(format!("{source} : {state} {}", LONG[bus].to_lowercase()))
}

/// One button per output that exists, two to a row, in the room kept for them: each sends the
/// source there, or stops. True if one was clicked. An output that does not exist keeps what was
/// asked of it, for when it does.
pub(super) fn send_buttons(ui: &mut Ui, sends: &mut Sends, exist: Sends, source: &str) -> bool {
    let mut clicked = false;
    let buses: Vec<usize> = (0..BUSES).filter(|&b| exist.has(b)).collect();
    ui.allocate_ui(vec2(ui.available_width(), SENDS_H), |ui| {
        ui.set_min_height(SENDS_H);
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        for pair in buses.chunks(2) {
            ui.horizontal(|ui| {
                for &bus in pair {
                    let on = sends.has(bus);
                    if send_button(ui, bus, on, source).clicked() {
                        sends.set(bus, !on);
                        clicked = true;
                    }
                }
            });
        }
    });
    clicked
}

/// The fader of a strip, its meter beside it, and under it what it is set to, with its mute
/// button where there is one (`mute`: whether it is on, and what the button says). Gives
/// (the fader moved, the mute was clicked).
pub(super) fn fader_block(
    ui: &mut Ui,
    volume: &mut f32,
    level: f32,
    name: &str,
    tint: Color32,
    mute: Option<(bool, &str)>,
) -> (bool, bool) {
    let (mut changed, mut muted) = (false, false);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        ui.add_space(((ui.available_width() - FADER_W) / 2.0).max(0.0));
        vmeter(ui, level, FADER_H, &format!("Niveau : {name}"));
        let label = format!("Volume : {name}");
        changed = vfader(ui, volume, 0.0..=2.0, FADER_H, &label, tint).changed();
    });
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let foot = 52.0 + if mute.is_some() { 28.0 + 6.0 } else { 0.0 };
        ui.add_space(((ui.available_width() - foot) / 2.0).max(0.0));
        if let Some((on, tip)) = mute {
            muted = mute_button(ui, on, tip).clicked();
        }
        value_box(ui, *volume, name);
    });
    (changed, muted)
}

/// Small text under a strip's name: the device it plays on, what it is for. `height` is kept
/// whether there is text or not, so that the faders line up.
pub(super) fn strip_note(ui: &mut Ui, text: &str, color: Color32, height: f32) {
    strip_note_with(ui, text, color, height, |_| {});
}

/// `strip_note` with what goes at its right (the button that removes the strip): not in the
/// header, where the name needs the room.
pub(super) fn strip_note_with(
    ui: &mut Ui,
    text: &str,
    color: Color32,
    height: f32,
    trailing: impl FnOnce(&mut Ui),
) {
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), height),
        Layout::right_to_left(Align::Min),
        |ui| {
            ui.set_min_height(height);
            trailing(ui);
            ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                ui.add(Label::new(RichText::new(text).color(color).size(11.5)).wrap());
            });
        },
    );
}
