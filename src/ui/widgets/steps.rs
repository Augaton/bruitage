// What the installation and the update windows share: the bar, the steps of a list, the card of
// the first-start guide and the box that tells what went wrong.

use super::*;

/// A card of the first-start guide. `number` is None when it is the only one.
pub fn step_card(ui: &mut Ui, number: Option<u32>, title: &str, content: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0, LINE))
        .corner_radius(RADIUS)
        .inner_margin(Margin::symmetric(18, 16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 12.0;
            ui.horizontal(|ui| {
                if let Some(n) = number {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
                    ui.painter().circle_filled(rect.center(), 12.0, ACCENT_SOFT);
                    ui.painter().text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        n.to_string(),
                        FontId::new(13.0, strong()),
                        ACCENT,
                    );
                }
                ui.label(RichText::new(title).family(strong()).size(16.0).color(TEXT));
            });
            content(ui);
        });
}
/// A thin bar showing how far along something is, `fraction` of its `width`.
pub fn progress(ui: &mut Ui, fraction: f32, width: f32, label: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 20.0), Sense::hover());
    resp.widget_info(|| WidgetInfo::slider(false, f64::from(fraction * 100.0), label));
    let bar = Rect::from_center_size(rect.center(), vec2(rect.width(), 4.0));
    let p = ui.painter();
    p.rect_filled(bar, 2, WELL);
    let width = bar.width() * fraction.clamp(0.0, 1.0);
    p.rect_filled(
        Rect::from_min_size(bar.min, vec2(width, bar.height())),
        2,
        ACCENT,
    );
    resp
}

/// A thick bar across the width, `fraction` of it filled: how far an installation or an update is.
pub fn fill_bar(ui: &mut Ui, fraction: f32, label: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 8.0), Sense::hover());
    resp.widget_info(|| WidgetInfo::slider(false, f64::from(fraction * 100.0), label));
    let mut filled = rect;
    filled.set_width(rect.width() * fraction.clamp(0.0, 1.0));
    let p = ui.painter();
    p.rect_filled(rect, 4, WELL);
    p.rect_filled(filled, 4, ACCENT);
    resp
}

/// Where a step of a list is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StepState {
    Done,
    Under,
    Todo,
}

impl StepState {
    /// Of the `index`-th step of a list whose step under way is the `now`-th.
    pub fn of(index: usize, now: usize) -> StepState {
        match index.cmp(&now) {
            std::cmp::Ordering::Less => StepState::Done,
            std::cmp::Ordering::Equal => StepState::Under,
            std::cmp::Ordering::Greater => StepState::Todo,
        }
    }
}

/// An icon in the 20-point square that leads a line.
pub fn glyph(ui: &mut Ui, icon: &str, ink: Color32) {
    ui.add_sized(
        vec2(20.0, 20.0),
        egui::Label::new(RichText::new(icon).font(icon_font(12.0)).color(ink)),
    );
}

/// A line of a list of steps: a check once done, a spinner while under way, a dot to come.
/// `detail`, when there is one, is told at the right.
pub fn step_row(ui: &mut Ui, step: StepState, text: &str, detail: Option<&str>) {
    ui.horizontal(|ui| {
        match step {
            StepState::Done => glyph(ui, I_CHECK, OK),
            StepState::Under => {
                ui.add_sized(
                    vec2(20.0, 20.0),
                    egui::Spinner::new().size(14.0).color(ACCENT),
                );
            }
            StepState::Todo => glyph(ui, "·", TEXT_3),
        }
        ui.label(RichText::new(text).color(if step == StepState::Todo {
            TEXT_3
        } else {
            TEXT
        }));
        if let Some(detail) = detail {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                hint(ui, detail);
            });
        }
    });
}

/// A round badge with an icon in it: the head of a window, the end of a successful step.
pub fn round_icon(ui: &mut Ui, diameter: f32, icon: &str, icon_size: f32, ink: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(diameter, diameter), Sense::hover());
    ui.painter()
        .circle_filled(rect.center(), diameter / 2.0, ACCENT_SOFT);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        icon,
        icon_font(icon_size),
        ink,
    );
}

/// What went wrong, in a red-edged box across the width.
pub fn error_box(ui: &mut Ui, text: &str) {
    Frame::new()
        .fill(WELL)
        .stroke(Stroke::new(1.0, DANGER))
        .corner_radius(RADIUS)
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(RichText::new(text).color(TEXT)).wrap());
        });
}
