// Small building blocks, in `widgets/`: `buttons.rs`, `levels.rs` (sliders, faders, meters),
// `waveform.rs` (the cut of a sound), `pads.rs` (the sound pad and the pictures), `rail.rs` (the tiles of the left rail), `forms.rs` (the
// frame of a dialog, the switch, the settings cards) and `steps.rs` (what the installation and
// the update windows share: the bar, the steps). What is left here is drawn and belongs to none.

use std::ops::RangeInclusive;

use eframe::egui::{
    self, Align2, Button, Color32, ComboBox, CornerRadius, FontId, Frame, Id, Margin, Modal, Rect,
    Response, RichText, Role, Sense, Stroke, StrokeKind, TextureHandle, Ui, Vec2, WidgetInfo, pos2,
    text::{LayoutJob, TextFormat, TextWrapping},
    vec2,
};

use super::theme::*;

mod buttons;
mod forms;
mod levels;
mod pads;
mod rail;
mod steps;
mod waveform;
pub use buttons::*;
pub use forms::*;
pub use levels::*;
pub use pads::*;
pub use rail::*;
pub use steps::*;
pub use waveform::*;

#[cfg(test)]
pub(in crate::ui) mod tests;

/// The app's icon, drawn: three dark sound bars on an amber rounded square.
pub fn logo(ui: &Ui, rect: Rect) {
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same((rect.width() * 0.22) as u8), BRAND);
    for (x, height) in [(0.29, 0.40), (0.50, 0.64), (0.71, 0.40)] {
        let bar = Rect::from_center_size(
            rect.min + vec2(x * rect.width(), 0.5 * rect.height()),
            vec2(0.13 * rect.width(), height * rect.height()),
        );
        p.rect_filled(bar, 1, BRAND_TEXT);
    }
}

/// The outline of a drop zone.
pub fn dashed_rect(ui: &Ui, rect: Rect, stroke: Stroke) {
    let corners = [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
        rect.left_top(),
    ];
    ui.painter()
        .extend(egui::Shape::dashed_line(&corners, stroke, 6.0, 4.0));
}
