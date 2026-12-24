// The buttons: the main one, the dangerous one, those with an icon, the round ones and the row of
// the left column.

use super::*;

pub fn primary(ui: &mut Ui, text: &str) -> Response {
    ui.add(
        Button::new(RichText::new(text).color(ACCENT_TEXT).family(strong()))
            .fill(ACCENT)
            .stroke(Stroke::NONE),
    )
}

pub fn danger(ui: &mut Ui, text: &str) -> Response {
    ui.add(
        Button::new(RichText::new(text).color(DANGER))
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::new(1.0, LINE_STRONG)),
    )
}

/// A button with an icon and a text.
pub fn icon_text(ui: &mut Ui, icon: &str, text: &str) -> Response {
    icon_toggle(ui, icon, text, false)
}

/// The same, shown pressed while `on`.
pub fn icon_toggle(ui: &mut Ui, icon: &str, text: &str, on: bool) -> Response {
    let mut job = LayoutJob::default();
    let format = |font_id| TextFormat {
        font_id,
        color: if on { ACCENT } else { TEXT },
        valign: egui::Align::Center,
        ..Default::default()
    };
    job.append(icon, 0.0, format(icon_font(14.0)));
    job.append(text, 8.0, format(FontId::proportional(14.0)));
    ui.add(Button::new(job).selected(on))
}

/// The main button of the window: in the accent, with a "+" and a chevron since it opens a menu.
pub fn add_button(ui: &mut Ui, text: &str) -> Response {
    let mut job = LayoutJob::default();
    let format = |font_id| TextFormat {
        font_id,
        color: ACCENT_TEXT,
        valign: egui::Align::Center,
        ..Default::default()
    };
    job.append(I_ADD, 0.0, format(icon_font(14.0)));
    job.append(text, 8.0, format(FontId::new(14.0, strong())));
    job.append(I_CHEVRON, 8.0, format(icon_font(10.0)));
    ui.add(
        Button::new(job)
            .fill(ACCENT)
            .stroke(Stroke::NONE)
            .min_size(vec2(0.0, 36.0)),
    )
}
/// A square icon-only button; `label` is its tooltip and its accessible name.
pub fn icon_button(ui: &mut Ui, icon: &str, label: &str, active: bool) -> Response {
    let enabled = ui.is_enabled();
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::Button, enabled, active, label));
    let fill = if resp.is_pointer_button_down_on() {
        HOVER
    } else if resp.hovered() {
        SURFACE_3
    } else if active {
        ACCENT_SOFT
    } else {
        Color32::TRANSPARENT
    };
    let p = ui.painter();
    p.rect_filled(rect, RADIUS, fill);
    if resp.has_focus() {
        p.rect_stroke(rect, RADIUS, Stroke::new(1.5, ACCENT), StrokeKind::Inside);
    }
    let color = if !enabled {
        TEXT_3.gamma_multiply(0.5)
    } else if active {
        ACCENT
    } else if resp.hovered() {
        TEXT
    } else {
        TEXT_2
    };
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        icon,
        icon_font(14.0),
        color,
    );
    resp.on_hover_text(label)
}
pub const SIDE_ROW: f32 = 34.0;

/// A row of the left column that is not a place in the library: settings.
pub fn side_button(ui: &mut Ui, icon: &str, text: &str, active: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), SIDE_ROW), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, active, text));
    let p = ui.painter();
    if active {
        p.rect_filled(rect, RADIUS, ACCENT_SOFT);
    } else if resp.hovered() {
        p.rect_filled(rect, RADIUS, SURFACE_2);
    }
    if resp.has_focus() {
        p.rect_stroke(rect, RADIUS, Stroke::new(1.5, ACCENT), StrokeKind::Inside);
    }
    let color = if active { ACCENT } else { TEXT_2 };
    let y = rect.center().y;
    p.text(
        pos2(rect.left() + 12.0, y),
        Align2::LEFT_CENTER,
        icon,
        icon_font(14.0),
        color,
    );
    p.text(
        pos2(rect.left() + 38.0, y),
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(14.0),
        color,
    );
    resp
}
/// A round button with an icon: the accent when it is on. `diameter` is its size.
pub fn round_button(ui: &mut Ui, icon: &str, tip: &str, on: bool, diameter: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(diameter, diameter), Sense::click());
    let enabled = ui.is_enabled();
    resp.widget_info(|| WidgetInfo::selected(Role::Button, enabled, on, tip));
    let (fill, ink) = match (on, resp.hovered() && enabled) {
        (true, _) => (ACCENT, ACCENT_TEXT),
        (false, true) => (HOVER, TEXT),
        (false, false) => (SURFACE_3, if enabled { TEXT_2 } else { TEXT_3 }),
    };
    let p = ui.painter();
    if on {
        p.circle_stroke(
            rect.center(),
            diameter / 2.0 + 2.0,
            Stroke::new(1.0, ACCENT),
        );
    }
    p.circle_filled(rect.center(), diameter / 2.0, fill);
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        icon,
        icon_font(diameter * 0.4),
        ink,
    );
    if resp.has_focus() {
        p.circle_stroke(
            rect.center(),
            diameter / 2.0 + 4.0,
            Stroke::new(1.5, ACCENT),
        );
    }
    resp.on_hover_text(tip)
}

/// The big button of the pill: a microphone on a disc of `diameter`, in a glow while it is on.
/// `tip` is its tooltip and its accessible name.
pub fn mic_button(ui: &mut Ui, tip: &str, on: bool, diameter: f32, room: f32) -> Response {
    let enabled = ui.is_enabled();
    // It takes `room` in height, from the pill; the disc is taller and stands out of it.
    let (slot, _) = ui.allocate_exact_size(vec2(diameter, room), Sense::hover());
    let disc = Rect::from_center_size(slot.center(), Vec2::splat(diameter));
    let resp = ui.interact(disc, ui.make_persistent_id("mic_button"), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::Button, enabled, on, tip));
    let hot = resp.hovered() && enabled;
    let (c, r) = (disc.center(), diameter / 2.0);
    let p = ui.painter();
    if on && enabled {
        // Two soft rings round the disc: brighter when the pointer is on it.
        for (grow, alpha) in [(7.0, 0.10), (3.5, 0.25)] {
            let alpha = if hot { alpha + 0.10 } else { alpha };
            p.circle_stroke(c, r + grow, Stroke::new(2.5, ACCENT.gamma_multiply(alpha)));
        }
    }
    let (fill, ink) = match (on && enabled, hot) {
        (true, _) => (ACCENT, ACCENT_TEXT),
        (false, true) => (HOVER, TEXT),
        (false, false) => (SURFACE_3, if enabled { TEXT_2 } else { TEXT_3 }),
    };
    p.circle_filled(c, r, fill);
    microphone(p, c, diameter, ink, fill);
    if resp.has_focus() {
        // Just outside the glow, and within the 92 pixels of the bar (36 + 9 + 0.75 = 45.75 of 46).
        p.circle_stroke(c, r + 9.0, Stroke::new(1.5, TEXT));
    }
    resp.on_hover_text(tip)
}

/// A microphone on a stand, drawn: a capsule with its grille, the holder round it, the stem and
/// the foot. `size` is that of the disc it sits on; `ground` is the disc's colour, the grille
/// being drawn in it.
fn microphone(p: &egui::Painter, c: egui::Pos2, size: f32, ink: Color32, ground: Color32) {
    let u = size / 72.0; // a unit: one pixel on a 72-pixel disc
    let stroke = Stroke::new(3.0 * u, ink);
    let body = Rect::from_center_size(c + vec2(0.0, -8.0 * u), vec2(20.0 * u, 29.0 * u));
    p.rect_filled(body, CornerRadius::same((10.0 * u) as u8), ink);
    for k in 0..3 {
        let y = body.top() + (11.0 + 5.0 * k as f32) * u;
        let half = if k == 0 { 5.0 } else { 7.0 } * u;
        p.hline((c.x - half)..=(c.x + half), y, Stroke::new(1.6 * u, ground));
    }
    // The holder: a half circle under the capsule, then the stem and the foot.
    let (hc, hr) = (c + vec2(0.0, -6.0 * u), 15.0 * u);
    let arc: Vec<egui::Pos2> = (0..=16)
        .map(|i| {
            let a = std::f32::consts::PI * i as f32 / 16.0;
            hc + vec2(a.cos() * hr, a.sin() * hr)
        })
        .collect();
    p.add(egui::Shape::line(arc, stroke));
    p.line_segment([hc + vec2(0.0, hr), hc + vec2(0.0, hr + 7.0 * u)], stroke);
    p.line_segment(
        [
            hc + vec2(-8.0 * u, hr + 7.0 * u),
            hc + vec2(8.0 * u, hr + 7.0 * u),
        ],
        stroke,
    );
}

/// A round button outlined in the accent while it is on, with its icon: the ear of the pill, which
/// is a switch, not an action. `diameter` is its size. `tip` is its tooltip and its accessible name.
pub fn ring_button(ui: &mut Ui, icon: &str, tip: &str, on: bool, diameter: f32) -> Response {
    let enabled = ui.is_enabled();
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(diameter), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::Button, enabled, on, tip));
    let hot = resp.hovered() && enabled;
    let (fill, ink) = match (on, hot) {
        (true, _) => (ACCENT_SOFT, ACCENT),
        (false, true) => (HOVER, TEXT),
        (false, false) => (SURFACE_3, if enabled { TEXT_2 } else { TEXT_3 }),
    };
    let (c, r) = (rect.center(), diameter / 2.0);
    let p = ui.painter();
    p.circle_filled(c, r, fill);
    if on {
        p.circle_stroke(c, r - 1.0, Stroke::new(2.0, ACCENT));
    }
    p.text(
        c,
        Align2::CENTER_CENTER,
        icon,
        icon_font(diameter * 0.4),
        ink,
    );
    if resp.has_focus() {
        p.circle_stroke(c, r + 3.0, Stroke::new(1.5, TEXT));
    }
    resp.on_hover_text(tip)
}
