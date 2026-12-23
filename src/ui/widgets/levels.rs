// What shows or sets a level: the sliders and faders, the bar you drag, the meters, the mute
// button, and the way a value is written.

use super::*;

pub fn pct(v: f32) -> String {
    format!("{} %", (v * 100.0).round())
}

/// A fade length: "Aucun", or "0,4 s".
pub fn fade_label(seconds: f32) -> String {
    if seconds <= 0.0 {
        "Aucun".into()
    } else {
        format!("{seconds:.1} s").replace('.', ",")
    }
}

pub fn rate_label(r: f32) -> String {
    format!("{r:.2}×").replace('.', ",")
}

/// A thin slider: dark rail, accent fill, small light knob. Drag or click to set; arrow keys
/// step by a hundredth of the range. `label` is its accessible name.
pub fn slider(
    ui: &mut Ui,
    value: &mut f32,
    range: RangeInclusive<f32>,
    width: f32,
    label: &str,
) -> Response {
    const KNOB: f32 = 6.0;
    let (lo, hi) = (*range.start(), *range.end());
    let enabled = ui.is_enabled();
    let (rect, mut resp) = ui.allocate_exact_size(
        vec2(width.max(2.0 * KNOB + 10.0), 20.0),
        Sense::click_and_drag(),
    );
    let track = rect.x_range().shrink(KNOB);
    let mut v = value.clamp(lo, hi);
    if let Some(p) = resp.interact_pointer_pos()
        && (resp.dragged() || resp.clicked() || resp.is_pointer_button_down_on())
    {
        v = lo + ((p.x - track.min) / track.span()).clamp(0.0, 1.0) * (hi - lo);
    }
    if resp.has_focus() {
        v = (v + arrows(ui, resp.id, true) * (hi - lo) / 100.0).clamp(lo, hi);
    }
    settle(&mut resp, value, v, enabled, label);

    let t = if hi > lo { (v - lo) / (hi - lo) } else { 0.0 };
    let x = track.min + t * track.span();
    let y = rect.center().y;
    let fade = |c: Color32| if enabled { c } else { c.gamma_multiply(0.4) };
    let p = ui.painter();
    p.rect_filled(
        Rect::from_x_y_ranges(rect.x_range(), (y - 2.0)..=(y + 2.0)),
        2,
        SURFACE_3,
    );
    p.rect_filled(
        Rect::from_x_y_ranges(rect.left()..=x, (y - 2.0)..=(y + 2.0)),
        2,
        fade(ACCENT),
    );
    let active = resp.hovered() || resp.dragged();
    p.circle_filled(
        pos2(x, y),
        if active { KNOB + 1.0 } else { KNOB },
        fade(TEXT),
    );
    if resp.has_focus() {
        p.circle_stroke(pos2(x, y), KNOB + 3.0, Stroke::new(1.5, ACCENT));
    }
    resp
}

/// A vertical fader, as on a mixing console: dark rail, `tint` fill from the bottom, a light
/// cap with a stripe of `tint`, a tick at each quarter of the range and a longer one at 100 %.
/// Drag or click to set, double-click to come back to 100 %; the arrows step by a hundredth of
/// the range. `label` is its accessible name.
pub fn vfader(
    ui: &mut Ui,
    value: &mut f32,
    range: RangeInclusive<f32>,
    height: f32,
    label: &str,
    tint: Color32,
) -> Response {
    const CAP: Vec2 = vec2(34.0, 20.0);
    let (lo, hi) = (*range.start(), *range.end());
    let enabled = ui.is_enabled();
    let (rect, mut resp) = ui.allocate_exact_size(
        vec2(CAP.x + 8.0, height.max(2.0 * CAP.y)),
        Sense::click_and_drag(),
    );
    let track = rect.y_range().shrink(CAP.y / 2.0);
    let mut v = value.clamp(lo, hi);
    if let Some(p) = resp.interact_pointer_pos()
        && (resp.dragged() || resp.clicked() || resp.is_pointer_button_down_on())
    {
        v = lo + ((track.max - p.y) / track.span()).clamp(0.0, 1.0) * (hi - lo);
    }
    if resp.double_clicked() {
        v = 1.0f32.clamp(lo, hi);
    }
    if resp.has_focus() {
        v = (v + arrows(ui, resp.id, true) * (hi - lo) / 100.0).clamp(lo, hi);
    }
    settle(&mut resp, value, v, enabled, label);

    let at = |v: f32| {
        let t = if hi > lo { (v - lo) / (hi - lo) } else { 0.0 };
        track.max - t * track.span()
    };
    let (x, y) = (rect.center().x, at(v));
    let fade = |c: Color32| if enabled { c } else { c.gamma_multiply(0.4) };
    let p = ui.painter();
    for i in 0..=4 {
        let tick = at(lo + (hi - lo) * i as f32 / 4.0);
        let unity = i == 2;
        let reach = if unity { 10.0 } else { 6.0 };
        let tone = if unity { LINE_STRONG } else { SURFACE_3 };
        p.line_segment(
            [
                pos2(rect.left(), tick),
                pos2(rect.left() + reach - 4.0, tick),
            ],
            Stroke::new(1.0, tone),
        );
        p.line_segment(
            [
                pos2(rect.right() - reach + 4.0, tick),
                pos2(rect.right(), tick),
            ],
            Stroke::new(1.0, tone),
        );
    }
    p.rect_filled(
        Rect::from_x_y_ranges((x - 4.0)..=(x + 4.0), track.min..=track.max),
        4,
        WELL,
    );
    p.rect_filled(
        Rect::from_x_y_ranges((x - 4.0)..=(x + 4.0), y..=track.max),
        4,
        fade(tint),
    );
    let cap = Rect::from_center_size(pos2(x, y), CAP);
    let active = resp.hovered() || resp.dragged();
    let (light, dark) = if active {
        (TEXT, TEXT_2)
    } else {
        (hex(0xd9d9d9), hex(0xb0b0b0))
    };
    p.rect_filled(cap, 5, fade(dark));
    p.rect_filled(
        Rect::from_min_max(cap.min, pos2(cap.right(), cap.top() + CAP.y * 0.42)),
        CornerRadius {
            nw: 5,
            ne: 5,
            sw: 0,
            se: 0,
        },
        fade(light),
    );
    p.rect_filled(
        Rect::from_min_max(
            pos2(cap.left(), cap.top() + CAP.y * 0.42),
            pos2(cap.right(), cap.top() + CAP.y * 0.58),
        ),
        0,
        fade(tint),
    );
    if resp.has_focus() {
        p.rect_stroke(
            cap.expand(3.0),
            7,
            Stroke::new(1.5, ACCENT),
            egui::StrokeKind::Outside,
        );
    }
    resp
}

/// The arrows pressed while a control has the focus, as a direction: 1 for right (and for up when
/// `vertical`), -1 for left (and for down), 0 for none, or both. They are the control's: without
/// this, egui also moves the focus with them.
pub(super) fn arrows(ui: &Ui, id: Id, vertical: bool) -> f32 {
    let filter = egui::EventFilter {
        horizontal_arrows: true,
        vertical_arrows: vertical,
        ..Default::default()
    };
    ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
    ui.input_mut(|i| {
        let key = |i: &mut egui::InputState, k| i.consume_key(egui::Modifiers::NONE, k);
        let mut direction = 0.0;
        if key(i, egui::Key::ArrowRight) || (vertical && key(i, egui::Key::ArrowUp)) {
            direction += 1.0;
        }
        if key(i, egui::Key::ArrowLeft) || (vertical && key(i, egui::Key::ArrowDown)) {
            direction -= 1.0;
        }
        direction
    })
}

/// The end of a drag control, `v` being its value now: told to the caller if it moved, and to
/// screen readers.
fn settle(resp: &mut Response, value: &mut f32, v: f32, enabled: bool, label: &str) {
    if v != *value {
        *value = v;
        resp.mark_changed();
    }
    resp.widget_info(|| WidgetInfo::slider(enabled, f64::from(v), label));
}
/// The colour of a lit dot of a meter at `at` (0 at the floor, 1 at full scale): green, then
/// yellow, red near the top.
pub(super) fn led(at: f32) -> Color32 {
    if at > 0.93 {
        DANGER
    } else if at > 0.78 {
        HEADPHONES
    } else {
        LED
    }
}

/// How much of a meter is lit for a peak `level` (0..1 of full scale): -60..0 dBFS.
pub(super) fn lit(level: f32) -> f32 {
    let db = 20.0 * level.max(1e-6).log10();
    ((db + 60.0) / 60.0).clamp(0.0, 1.0)
}

/// Peak meter, -60..0 dBFS, a row of dots; red near full scale.
pub fn meter(ui: &mut Ui, level: f32, label: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 12.0), Sense::hover());
    let fill = lit(level);
    resp.widget_info(|| WidgetInfo::slider(false, f64::from(fill * 100.0), label));
    let p = ui.painter();
    let count = ((rect.width() / 9.0) as usize).clamp(8, 60);
    let step = rect.width() / count as f32;
    for i in 0..count {
        let at = i as f32 / count as f32;
        let color = if at >= fill { LED_OFF } else { led(at) };
        p.circle_filled(
            pos2(rect.left() + (i as f32 + 0.5) * step, rect.center().y),
            2.4,
            color,
        );
    }
    resp
}

/// The same meter, standing: it fills from the bottom, -60..0 dBFS.
pub fn vmeter(ui: &mut Ui, level: f32, height: f32, label: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(8.0, height), Sense::hover());
    let fill = lit(level);
    resp.widget_info(|| WidgetInfo::slider(false, f64::from(fill * 100.0), label));
    let p = ui.painter();
    let count = ((rect.height() / 10.0) as usize).clamp(8, 60);
    let step = rect.height() / count as f32;
    for i in 0..count {
        let at = i as f32 / count as f32;
        let color = if at >= fill { LED_OFF } else { led(at) };
        let y = rect.bottom() - (i as f32 + 0.5) * step;
        p.circle_filled(pos2(rect.center().x, y), 2.4, color);
    }
    resp
}
/// A bar you drag, with its name on it: the part of it up to the value is lit. Drag or click to
/// set, double-click to come back to 100 %; the arrows step by a hundredth of the range.
/// `label` is its name on the bar and its accessible name.
pub fn bar_slider(
    ui: &mut Ui,
    value: &mut f32,
    range: RangeInclusive<f32>,
    size: Vec2,
    icon: &str,
    label: &str,
) -> Response {
    let (lo, hi) = (*range.start(), *range.end());
    let enabled = ui.is_enabled();
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let mut v = value.clamp(lo, hi);
    if let Some(p) = resp.interact_pointer_pos()
        && (resp.dragged() || resp.clicked() || resp.is_pointer_button_down_on())
    {
        v = lo + ((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0) * (hi - lo);
    }
    if resp.double_clicked() {
        v = 1.0f32.clamp(lo, hi);
    }
    if resp.has_focus() {
        v = (v + arrows(ui, resp.id, false) * (hi - lo) / 100.0).clamp(lo, hi);
    }
    settle(&mut resp, value, v, enabled, label);
    let t = if hi > lo { (v - lo) / (hi - lo) } else { 0.0 };
    let p = ui.painter();
    let hot = resp.hovered() || resp.dragged();
    p.rect_filled(rect, RADIUS, SURFACE_3);
    let lit = Rect::from_min_max(
        rect.min,
        pos2(rect.left() + t * rect.width(), rect.bottom()),
    );
    p.rect_filled(lit, RADIUS, if hot { HOVER } else { hex(0x333333) });
    p.text(
        pos2(rect.left() + 14.0, rect.center().y),
        Align2::LEFT_CENTER,
        icon,
        icon_font(16.0),
        TEXT_2,
    );
    p.text(
        pos2(rect.left() + 38.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::new(14.0, strong()),
        TEXT,
    );
    if resp.has_focus() {
        p.rect_stroke(rect, RADIUS, Stroke::new(1.5, ACCENT), StrokeKind::Outside);
    }
    resp
}

/// The mute button of a strip: a speaker, crossed out and red while it is muted.
pub fn mute_button(ui: &mut Ui, muted: bool, tip: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, muted, tip));
    let (fill, ink) = match (muted, resp.hovered()) {
        (true, _) => (hex(0x4a1f1b), DANGER),
        (false, true) => (HOVER, TEXT),
        (false, false) => (SURFACE_3, TEXT_2),
    };
    let p = ui.painter();
    p.rect_filled(rect, 7, fill);
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        if muted { I_MUTE } else { I_VOLUME },
        icon_font(14.0),
        ink,
    );
    if resp.has_focus() {
        p.rect_stroke(
            rect.expand(2.0),
            8,
            Stroke::new(1.5, ACCENT),
            StrokeKind::Outside,
        );
    }
    resp.on_hover_text(tip)
}

/// What a fader is set to, in a box of its own: "100" for 100 %.
pub fn value_box(ui: &mut Ui, v: f32, label: &str) {
    let (rect, resp) = ui.allocate_exact_size(vec2(52.0, 28.0), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{label} : {}", pct(v))));
    let p = ui.painter();
    p.rect_filled(rect, 7, SURFACE_3);
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        format!("{}", (v * 100.0).round()),
        FontId::new(13.0, strong()),
        TEXT,
    );
}
