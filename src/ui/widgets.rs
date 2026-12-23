// Small building blocks: buttons, sliders, the sound pad, the level meter, the frame of a dialog,
// and what the installation and the update windows share (the bar, the steps).
use std::ops::RangeInclusive;

use eframe::egui::{
    self, Align2, Button, Color32, ComboBox, CornerRadius, FontId, Frame, Id, Margin, Modal, Rect,
    Response, RichText, Role, Sense, Stroke, StrokeKind, TextureHandle, Ui, Vec2, WidgetInfo, pos2,
    text::{LayoutJob, TextFormat, TextWrapping},
    vec2,
};

use super::theme::*;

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
fn arrows(ui: &Ui, id: Id, vertical: bool) -> f32 {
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

pub const MIN_CUT: f32 = 0.1; // seconds

/// Moves one end of the part kept to `t`, never closer than MIN_CUT to the other.
fn move_end(start: &mut f32, end: &mut f32, total: f32, is_end: bool, t: f32) {
    if is_end {
        *end = t.max(*start + MIN_CUT).min(total);
    } else {
        *start = t.min(*end - MIN_CUT).max(0.0);
    }
}

/// The shape of a sound with a handle at each end of the part kept. Drag a handle, or click to
/// bring the nearest one; with the keyboard, Tab to a handle then the arrows. True when a handle
/// was just let go: time to hear the result.
pub fn waveform(
    ui: &mut Ui,
    peaks: &[f32],
    total: f32,
    start: &mut f32,
    end: &mut f32,
    playhead: Option<f32>,
) -> bool {
    const GRIP: f32 = 12.0;
    let (rect, area) =
        ui.allocate_exact_size(vec2(ui.available_width(), 88.0), Sense::click_and_drag());
    let track = rect.x_range().shrink(GRIP / 2.0);
    let x = |t: f32| track.min + (t / total).clamp(0.0, 1.0) * track.span();
    let held_id = area.id.with("held");
    let mut held: Option<bool> = ui.data(|d| d.get_temp(held_id));
    let mut released = false;
    if let Some(p) = area.interact_pointer_pos()
        && area.is_pointer_button_down_on()
    {
        let is_end = *held.get_or_insert_with(|| (p.x - x(*end)).abs() < (p.x - x(*start)).abs());
        let t = (p.x - track.min) / track.span() * total;
        move_end(start, end, total, is_end, t);
        ui.data_mut(|d| d.insert_temp(held_id, is_end));
    } else if held.is_some() || area.clicked() {
        // A click shorter than a frame never shows as held.
        if held.is_none()
            && let Some(p) = area.interact_pointer_pos()
        {
            let is_end = (p.x - x(*end)).abs() < (p.x - x(*start)).abs();
            move_end(
                start,
                end,
                total,
                is_end,
                (p.x - track.min) / track.span() * total,
            );
        }
        ui.data_mut(|d| d.remove::<bool>(held_id));
        released = true;
    }

    let painter = ui.painter();
    painter.rect_filled(rect, RADIUS, BG);
    let step = track.span() / peaks.len().max(1) as f32;
    let (a, b) = (x(*start), x(*end));
    for (i, peak) in peaks.iter().enumerate() {
        let center = track.min + (i as f32 + 0.5) * step;
        let h = (peak * (rect.height() - 12.0)).max(2.0);
        let color = if center >= a && center <= b {
            ACCENT
        } else {
            LINE_STRONG
        };
        painter.rect_filled(
            Rect::from_center_size(
                pos2(center, rect.center().y),
                vec2((step - 1.0).max(1.0), h),
            ),
            0,
            color,
        );
    }
    if let Some(t) = playhead {
        painter.vline(x(t), rect.y_range().shrink(4.0), Stroke::new(1.0, TEXT));
    }

    for (is_end, label) in [(false, "Début"), (true, "Fin")] {
        let at = x(if is_end { *end } else { *start });
        let grip = Rect::from_center_size(pos2(at, rect.center().y), vec2(GRIP, rect.height()));
        let resp = ui.interact(grip, area.id.with(label), Sense::focusable_noninteractive());
        if resp.has_focus() {
            let step = arrows(ui, resp.id, false) * MIN_CUT;
            if step != 0.0 {
                let from = if is_end { *end } else { *start };
                move_end(start, end, total, is_end, from + step);
                released = true;
            }
        }
        let value = if is_end { *end } else { *start };
        resp.widget_info(|| WidgetInfo::slider(true, f64::from(value), label));
        let p = ui.painter();
        p.vline(at, rect.y_range(), Stroke::new(2.0, TEXT));
        p.rect_filled(
            Rect::from_center_size(pos2(at, rect.center().y), vec2(GRIP, 26.0)),
            4,
            TEXT,
        );
        if resp.has_focus() {
            p.rect_stroke(grip, 4, Stroke::new(1.5, ACCENT), StrokeKind::Outside);
        }
    }
    if area.hovered() || area.dragged() {
        ui.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
    released
}

/// A drop-down list with the thin Windows chevron, in place of egui's filled triangle.
pub fn combo<'a>(id_salt: &str) -> ComboBox<'a> {
    ComboBox::from_id_salt(id_salt).icon(|ui, rect, _, _| {
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            I_CHEVRON,
            icon_font(10.0),
            TEXT_2,
        );
    })
}

/// A dialog: a raised dark card over the window, dimmed. `name` tells it from the others.
pub fn modal(name: &str) -> Modal {
    Modal::new(Id::unique(name))
        .frame(dialog_frame())
        .backdrop_color(Color32::from_black_alpha(150))
}

fn dialog_frame() -> Frame {
    Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0, LINE_STRONG))
        .corner_radius(10)
        .inner_margin(Margin::same(22))
        .shadow(egui::Shadow {
            offset: [0, 10],
            blur: 32,
            spread: 0,
            color: Color32::from_black_alpha(150),
        })
}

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

/// The title of a group of controls in the right column.
pub fn heading(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .family(strong())
            .size(13.0)
            .color(TEXT_2),
    );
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

/// A key name in a small outlined box ("Num 1").
pub fn key_chip(ui: &Ui, right: f32, center_y: f32, text: &str, failed: bool) -> Rect {
    let font = FontId::proportional(11.5);
    let color = if failed { DANGER } else { TEXT_2 };
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, color);
    let size = galley.size() + vec2(10.0, 4.0);
    let rect = Rect::from_min_size(pos2(right - size.x, center_y - size.y / 2.0), size);
    let p = ui.painter();
    p.rect_stroke(
        rect,
        4,
        Stroke::new(1.0, if failed { DANGER } else { LINE_STRONG }),
        StrokeKind::Inside,
    );
    p.galley(rect.min + vec2(5.0, 2.0), galley, color);
    if failed {
        p.hline(
            rect.x_range().shrink(3.0),
            rect.center().y,
            Stroke::new(1.0, DANGER),
        );
    }
    rect
}

/// A sound's picture, or its initial on a colour of its own, so it is still told apart.
pub fn cover(ui: &Ui, rect: Rect, title: &str, picture: Option<&TextureHandle>) {
    cover_in(ui, rect, CornerRadius::same(RADIUS), title, picture);
}

/// The part of a picture that fills `target` without stretching it: the middle, the rest cut.
/// In texture coordinates.
fn crop_uv(picture: Vec2, target: Vec2) -> Rect {
    let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    // A picture or a room with no height has no shape to keep.
    if picture.x <= 0.0 || picture.y <= 0.0 || target.x <= 0.0 || target.y <= 0.0 {
        return whole;
    }
    let (wide, aim) = (picture.x / picture.y, target.x / target.y);
    let (w, h) = if wide > aim {
        (aim / wide, 1.0)
    } else {
        (1.0, wide / aim)
    };
    Rect::from_center_size(pos2(0.5, 0.5), vec2(w, h))
}

/// `cover` with the corners given: on a pad only the top two are round.
pub fn cover_in(
    ui: &Ui,
    rect: Rect,
    radius: CornerRadius,
    title: &str,
    picture: Option<&TextureHandle>,
) {
    if let Some(texture) = picture {
        egui::Image::new(texture)
            .uv(crop_uv(texture.size_vec2(), rect.size()))
            .corner_radius(radius)
            .paint_at(ui, rect);
        return;
    }
    let hash = title
        .bytes()
        .fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)));
    let (fill, ink) = COVERS[hash as usize % COVERS.len()];
    ui.painter().rect_filled(rect, radius, fill);
    let initial: String = title
        .chars()
        .find(|c| c.is_alphanumeric())
        .map_or_else(|| "♪".into(), |c| c.to_uppercase().collect());
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        initial,
        FontId::new(rect.height() * 0.42, strong()),
        ink,
    );
}

pub const TILE: Vec2 = vec2(152.0, 104.0);
const TILE_ICON: f32 = 40.0;

/// One application of the picker: its icon, its name, the title of one of its windows. The
/// `selected` one is the one sent now. In a disabled `ui` it is dimmed and does not answer.
pub fn app_tile(
    ui: &mut Ui,
    name: &str,
    title: &str,
    icon: Option<&TextureHandle>,
    selected: bool,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(TILE, Sense::click());
    resp.widget_info(|| {
        let label = if title.is_empty() {
            name.to_string()
        } else {
            format!("{name}, {title}")
        };
        let mut info = WidgetInfo::labeled(Role::Button, resp.enabled(), label);
        info.selected = selected.then_some(true);
        info
    });
    let fill = match (selected, resp.hovered()) {
        (true, _) => ACCENT_SOFT,
        (false, true) => SURFACE_3,
        (false, false) => SURFACE_2,
    };
    let p = ui.painter();
    p.rect_filled(rect, RADIUS, fill);
    if selected || resp.has_focus() {
        p.rect_stroke(rect, RADIUS, Stroke::new(2.0, ACCENT), StrokeKind::Inside);
    }
    let picture = Rect::from_center_size(
        pos2(rect.center().x, rect.top() + 14.0 + TILE_ICON / 2.0),
        Vec2::splat(TILE_ICON),
    );
    cover(ui, picture, name, icon);

    let width = rect.width() - 16.0;
    let mut y = picture.bottom() + 8.0;
    for (text, font, color) in [
        (name, FontId::new(13.0, strong()), TEXT),
        (title, FontId::proportional(11.5), TEXT_3),
    ] {
        let mut job = LayoutJob::single_section(
            text.to_string(),
            TextFormat {
                font_id: font,
                color,
                ..Default::default()
            },
        );
        job.wrap = TextWrapping {
            max_width: width,
            max_rows: 1,
            break_anywhere: true,
            overflow_character: Some('…'),
        };
        let galley = ui.painter().layout_job(job);
        let (w, h) = (galley.size().x, galley.size().y);
        ui.painter()
            .galley(pos2(rect.center().x - w / 2.0, y), galley, color);
        y += h + 3.0;
    }
    if selected {
        let at = pos2(rect.right() - 14.0, rect.top() + 14.0);
        let p = ui.painter();
        p.circle_filled(at, 9.0, ACCENT);
        p.text(
            at,
            Align2::CENTER_CENTER,
            I_CHECK,
            icon_font(11.0),
            ACCENT_TEXT,
        );
    }
    resp.on_hover_text(if title.is_empty() {
        name.to_string()
    } else {
        format!("{name}\n{title}")
    })
}

pub struct Pad<'a> {
    pub title: &'a str,
    pub picture: Option<&'a TextureHandle>,
    pub hotkey: Option<String>, // display form
    pub hotkey_failed: bool,
    pub favorite: bool,
    pub missing: bool,
    pub selected: bool,
    pub playing: usize,
    pub progress: Option<f32>,
}

pub enum PadAction {
    None,
    Play,
    Edit,
}

pub const PAD_HEIGHT: f32 = 132.0;
pub const PAD_MIN_WIDTH: f32 = 132.0;
const COVER: f32 = 82.0;

/// A small label on a ground of its own, set against a corner of `anchor`'s side: over a picture
/// it stays readable whatever the picture is. `strike` crosses it out (a hotkey that failed).
fn badge(
    ui: &Ui,
    anchor: egui::Pos2,
    align: Align2,
    text: &str,
    ink: Color32,
    font: FontId,
    strike: bool,
) -> Rect {
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, ink);
    let rect = align.anchor_size(anchor, galley.size() + vec2(12.0, 4.0));
    let p = ui.painter();
    p.rect_filled(rect, 4, BG.gamma_multiply(0.85));
    p.galley(rect.min + vec2(6.0, 2.0), galley, ink);
    if strike {
        p.hline(
            rect.x_range().shrink(4.0),
            rect.center().y,
            Stroke::new(1.0, ink),
        );
    }
    rect
}

/// One sound of the grid: click plays, right click or ••• edits. A `draggable` one can also be
/// dragged (the grid moves it). The picture on top carries the hotkey, the favorite star and the
/// number of times it plays; the title is under it.
pub fn pad(ui: &mut Ui, rect: Rect, id: Id, p: &Pad, draggable: bool) -> (PadAction, Response) {
    let sense = if draggable {
        Sense::click_and_drag()
    } else {
        Sense::click()
    };
    let resp = ui.interact(rect, id, sense);
    resp.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::Button, true, p.title);
        info.selected = p.selected.then_some(true);
        info
    });
    let edit_rect = Rect::from_min_size(
        pos2(rect.right() - 32.0, rect.top() + 6.0),
        vec2(26.0, 24.0),
    );
    let edit = ui
        .interact(edit_rect, id.with("edit"), Sense::click())
        .on_hover_text("Modifier");
    edit.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Modifier {}", p.title)));

    let hovered = resp.hovered() || edit.hovered();
    let body = if resp.is_pointer_button_down_on() {
        rect.shrink(1.0)
    } else {
        rect
    };
    ui.painter()
        .rect_filled(body, RADIUS, if hovered { SURFACE_3 } else { SURFACE_2 });
    let top = Rect::from_min_size(body.min, vec2(body.width(), COVER));
    let round = CornerRadius {
        nw: RADIUS,
        ne: RADIUS,
        sw: 0,
        se: 0,
    };
    cover_in(ui, top, round, p.title, p.picture);

    let painter = ui.painter();
    let stroke = if resp.has_focus() || edit.has_focus() || p.selected {
        Stroke::new(2.0, ACCENT)
    } else if p.playing > 0 {
        Stroke::new(1.5, ACCENT)
    } else if p.missing {
        Stroke::new(1.0, DANGER)
    } else {
        Stroke::new(1.0, if hovered { LINE_STRONG } else { LINE })
    };
    painter.rect_stroke(body, RADIUS, stroke, StrokeKind::Inside);

    // The title: two lines at most.
    let mut job = LayoutJob::single_section(
        p.title.to_string(),
        TextFormat {
            font_id: FontId::new(13.0, strong()),
            color: if p.missing { TEXT_3 } else { TEXT },
            ..Default::default()
        },
    );
    job.wrap = TextWrapping {
        max_width: body.width() - 20.0,
        max_rows: 2,
        break_anywhere: false,
        overflow_character: Some('…'),
    };
    let title = painter.layout_job(job);
    painter.galley(pos2(body.left() + 10.0, top.bottom() + 8.0), title, TEXT);

    // On the picture: the favorite star, the number of sounds playing, the hotkey.
    if p.favorite {
        let star = Rect::from_min_size(top.min + vec2(6.0, 6.0), Vec2::splat(20.0));
        painter.rect_filled(star, 4, BG.gamma_multiply(0.85));
        painter.text(
            star.center(),
            Align2::CENTER_CENTER,
            I_STAR,
            icon_font(11.0),
            ACCENT,
        );
    }
    if p.playing > 1 {
        let at = pos2(top.left() + 6.0, top.bottom() - 6.0);
        let text = format!("×{}", p.playing);
        let font = FontId::new(12.0, strong());
        badge(ui, at, Align2::LEFT_BOTTOM, &text, ACCENT, font, false);
    }
    let at = pos2(top.right() - 6.0, top.bottom() - 6.0);
    if p.missing {
        let font = FontId::proportional(12.0);
        badge(
            ui,
            at,
            Align2::RIGHT_BOTTOM,
            "Introuvable",
            DANGER,
            font,
            false,
        );
    } else if let Some(key) = &p.hotkey {
        let (ink, font) = (
            if p.hotkey_failed { DANGER } else { TEXT },
            FontId::proportional(12.0),
        );
        let chip = badge(
            ui,
            at,
            Align2::RIGHT_BOTTOM,
            key,
            ink,
            font,
            p.hotkey_failed,
        );
        if p.hotkey_failed {
            ui.interact(chip, id.with("key"), Sense::hover())
                .on_hover_text("Raccourci indisponible : une autre application l’utilise déjà");
        }
    }

    if let Some(progress) = p.progress {
        let track = body.shrink2(vec2(RADIUS as f32, 0.0));
        let width = track.width() * progress.clamp(0.0, 1.0);
        let bar = Rect::from_min_size(pos2(track.left(), body.bottom() - 3.0), vec2(width, 2.0));
        ui.painter().rect_filled(bar, 1, ACCENT);
    }

    // Over the picture: on a ground of their own, to stay readable.
    if p.selected || hovered || edit.has_focus() {
        ui.painter().rect_filled(edit_rect, RADIUS, BG);
    }
    if p.selected && !hovered && !edit.has_focus() {
        ui.painter().text(
            edit_rect.center(),
            Align2::CENTER_CENTER,
            I_CHECK,
            icon_font(13.0),
            ACCENT,
        );
    }
    if hovered || edit.has_focus() {
        let p = ui.painter();
        if edit.hovered() {
            p.rect_filled(edit_rect, RADIUS, HOVER);
        }
        p.text(
            edit_rect.center(),
            Align2::CENTER_CENTER,
            I_MORE,
            icon_font(14.0),
            if edit.hovered() { TEXT } else { TEXT_2 },
        );
    }

    let action = if edit.clicked() || resp.secondary_clicked() {
        PadAction::Edit
    } else if resp.clicked() {
        PadAction::Play
    } else {
        PadAction::None
    };
    (action, resp)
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

const SWITCH: Vec2 = vec2(40.0, 22.0);

/// The drawing of a switch: its rail, its knob, and a ring when it has the focus.
fn paint_switch(ui: &Ui, rect: Rect, on: bool, focused: bool) {
    let enabled = ui.is_enabled();
    let (rail, knob) = if on {
        (ACCENT, ACCENT_TEXT)
    } else {
        (LINE_STRONG, TEXT)
    };
    let fade = |c: Color32| if enabled { c } else { c.gamma_multiply(0.4) };
    let x = if on {
        rect.right() - 11.0
    } else {
        rect.left() + 11.0
    };
    let p = ui.painter();
    p.rect_filled(rect, 11, fade(rail));
    p.circle_filled(pos2(x, rect.center().y), 9.0, fade(knob));
    if focused {
        p.rect_stroke(
            rect.expand(2.0),
            13,
            Stroke::new(1.5, ACCENT),
            StrokeKind::Outside,
        );
    }
}

/// An on/off switch. `label` is its accessible name.
pub fn switch(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let enabled = ui.is_enabled();
    let (rect, mut resp) = ui.allocate_exact_size(SWITCH, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let value = *on;
    resp.widget_info(|| WidgetInfo::selected(Role::Switch, enabled, value, label));
    paint_switch(ui, rect, value, resp.has_focus());
    resp
}

/// A few choices side by side, one picked. True when the pick changed.
pub fn segmented(ui: &mut Ui, current: &mut u8, options: &[&str], label: &str) -> bool {
    const GAP_INSIDE: f32 = 4.0;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
    ui.painter().rect_filled(rect, RADIUS, WELL);
    let inner = rect.shrink(3.0);
    let n = options.len().max(1) as f32;
    let width = (inner.width() - GAP_INSIDE * (n - 1.0)) / n;
    let mut changed = false;
    for (i, name) in options.iter().enumerate() {
        let cell = Rect::from_min_size(
            pos2(inner.left() + i as f32 * (width + GAP_INSIDE), inner.top()),
            vec2(width, inner.height()),
        );
        let resp = ui.interact(cell, ui.scope_id().with((label, i)), Sense::click());
        let on = usize::from(*current) == i;
        resp.widget_info(|| {
            WidgetInfo::selected(Role::RadioButton, true, on, format!("{label} : {name}"))
        });
        let p = ui.painter();
        if on {
            p.rect_filled(cell, 6, ACCENT_SOFT);
        } else if resp.hovered() {
            p.rect_filled(cell, 6, SURFACE_3);
        }
        if resp.has_focus() {
            p.rect_stroke(cell, 6, Stroke::new(1.5, ACCENT), StrokeKind::Inside);
        }
        p.text(
            cell.center(),
            Align2::CENTER_CENTER,
            *name,
            if on {
                FontId::new(14.0, strong())
            } else {
                FontId::proportional(14.0)
            },
            if on { ACCENT } else { TEXT_2 },
        );
        if resp.clicked() && !on {
            *current = i as u8;
            changed = true;
        }
    }
    changed
}

/// The title of a group of settings and, under it, what they are for.
pub fn group(ui: &mut Ui, title: &str, sub: &str) {
    ui.add_space(22.0);
    ui.label(RichText::new(title).family(strong()).size(16.0).color(TEXT));
    if !sub.is_empty() {
        ui.add(egui::Label::new(RichText::new(sub).size(13.0).color(TEXT_2)).wrap());
    }
    ui.add_space(8.0);
}

/// The box that holds the rows of a group of settings.
pub fn card(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(SURFACE_2)
        .stroke(Stroke::new(1.0, LINE))
        .corner_radius(RADIUS)
        .inner_margin(Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 10.0;
            content(ui);
        });
}

/// A thin line between two rows of a card.
pub fn rule(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0, LINE);
}

/// A row with its switch on the right: what it does and, under it, in smaller type, why. The
/// whole row answers a click, not only the switch. True when it was flipped.
pub fn toggle_row(ui: &mut Ui, on: &mut bool, title: &str, sub: &str) -> bool {
    const GAP: f32 = 16.0;
    let enabled = ui.is_enabled();
    let row = ui.available_rect_before_wrap();
    let text = ui
        .allocate_ui(vec2((row.width() - SWITCH.x - GAP).max(1.0), 0.0), |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.add(egui::Label::new(RichText::new(title).color(TEXT)).wrap());
            if !sub.is_empty() {
                ui.add(egui::Label::new(RichText::new(sub).size(12.5).color(TEXT_3)).wrap());
            }
        })
        .response
        .rect;
    let at = Rect::from_center_size(pos2(row.right() - SWITCH.x / 2.0, text.center().y), SWITCH);
    // Painted, not a widget: the row is the widget, so the room of the switch is the text's.
    let hit = Rect::from_min_max(
        pos2(row.left(), text.top().min(at.top())),
        pos2(row.right(), text.bottom().max(at.bottom())),
    )
    .expand2(vec2(0.0, 4.0));
    let mut resp = ui.interact(
        hit,
        ui.make_persistent_id(("toggle", title)),
        Sense::click(),
    );
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let value = *on;
    resp.widget_info(|| WidgetInfo::selected(Role::Switch, enabled, value, title));
    if enabled && resp.hovered() {
        ui.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    paint_switch(ui, at, value, resp.has_focus());
    resp.changed()
}

/// One choice among several, as a box with a title and a line to explain it. `chosen` fills the
/// one that is picked. True when it is clicked without being the picked one.
pub fn choice_card(
    ui: &mut Ui,
    on: bool,
    title: &str,
    text: &str,
    chosen: impl FnOnce(&mut Ui),
) -> bool {
    let enabled = ui.is_enabled();
    let shown = Frame::new()
        .fill(if on { SURFACE_2 } else { Color32::TRANSPARENT })
        .stroke(Stroke::new(1.0, if on { ACCENT } else { LINE }))
        .corner_radius(RADIUS)
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                let (dot, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                let p = ui.painter();
                let ring = if on { ACCENT } else { LINE_STRONG };
                p.circle_stroke(dot.center(), 8.0, Stroke::new(1.5, ring));
                if on {
                    p.circle_filled(dot.center(), 4.0, ACCENT);
                }
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    let color = if enabled { TEXT } else { TEXT_3 };
                    ui.add(
                        egui::Label::new(RichText::new(title).family(strong()).color(color)).wrap(),
                    );
                    ui.add(egui::Label::new(RichText::new(text).size(13.0).color(TEXT_2)).wrap());
                    if on {
                        ui.add_space(6.0);
                        chosen(ui);
                    }
                });
            });
        });
    let rect = shown.response.rect;
    if on {
        // The inside holds its own buttons: nothing laid over them.
        shown
            .response
            .widget_info(|| WidgetInfo::selected(Role::RadioButton, enabled, true, title));
        return false;
    }
    let resp = ui.interact(rect, shown.response.id.with("pick"), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, enabled, false, title));
    if resp.hovered() {
        ui.painter().rect_stroke(
            rect,
            RADIUS,
            Stroke::new(1.0, LINE_STRONG),
            StrokeKind::Inside,
        );
        ui.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.has_focus() {
        ui.painter()
            .rect_stroke(rect, RADIUS, Stroke::new(1.5, ACCENT), StrokeKind::Inside);
    }
    resp.clicked()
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

/// The colour of a lit dot of a meter at `at` (0 at the floor, 1 at full scale): green, then
/// yellow, red near the top.
fn led(at: f32) -> Color32 {
    if at > 0.93 {
        DANGER
    } else if at > 0.78 {
        HEADPHONES
    } else {
        LED
    }
}

/// How much of a meter is lit for a peak `level` (0..1 of full scale): -60..0 dBFS.
fn lit(level: f32) -> f32 {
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

/// `text` without the characters no font here has: they would show as empty boxes.
pub fn drawable(ui: &Ui, text: &str) -> String {
    let font = FontId::proportional(12.0);
    ui.ctx().fonts_mut(|fonts| {
        text.chars()
            .filter(|&c| fonts.has_glyph(&font, c))
            .collect()
    })
}

/// A field label, above its control.
pub fn field_label(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).color(TEXT_2).size(13.0));
}

pub fn hint(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).color(TEXT_3).size(12.5));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_meter_lights_from_minus_60_db_to_full_scale() {
        assert_eq!(lit(0.0), 0.0); // silence: nothing lit, and no log of zero
        assert_eq!(lit(1e-3), 0.0); // -60 dBFS, the floor
        assert!((lit(0.1) - 40.0 / 60.0).abs() < 1e-4); // -20 dBFS
        assert_eq!(lit(1.0), 1.0);
        assert_eq!(lit(4.0), 1.0); // over full scale stays on the last dot
    }

    #[test]
    fn the_top_of_a_meter_warns() {
        assert_eq!(led(0.2), LED);
        assert_eq!(led(0.85), HEADPHONES);
        assert_eq!(led(0.99), DANGER);
    }

    #[test]
    fn arrows_move_the_focused_handle_only() {
        let ctx = egui::Context::default();
        let (mut start, mut end) = (1.0f32, 4.0f32);
        let mut press = |key: Option<egui::Key>| {
            let events = key
                .map(|key| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                })
                .into_iter()
                .collect();
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut frame = ctx.run_ui(input, |ui| {
                waveform(ui, &[0.5; 10], 10.0, &mut start, &mut end, None);
            });
            frame.textures_delta.clear(); // nothing draws them here
            (start, end)
        };
        press(None);
        press(Some(egui::Key::Tab)); // the wave itself
        press(Some(egui::Key::Tab)); // its start
        press(None);
        press(Some(egui::Key::ArrowRight));
        let (a, b) = press(Some(egui::Key::ArrowRight));
        assert!((a - 1.2).abs() < 1e-4 && b == 4.0, "{a} {b}");
    }

    type Control = fn(&mut Ui, &mut f32) -> Response;

    /// The three drag controls, over 0..=2, and whether the up and down arrows move them.
    const CONTROLS: [(&str, Control, bool); 3] = [
        ("slider", |ui, v| slider(ui, v, 0.0..=2.0, 200.0, "s"), true),
        (
            "fader",
            |ui, v| vfader(ui, v, 0.0..=2.0, 150.0, "f", ACCENT),
            true,
        ),
        (
            "bar",
            |ui, v| bar_slider(ui, v, 0.0..=2.0, vec2(240.0, 40.0), "", "b"),
            false,
        ),
    ];

    fn key(key: egui::Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn button(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    /// A control in a window of its own, one frame at a time: `frame(events)` gives where it is
    /// drawn and its value.
    fn drive(control: Control, start: f32) -> impl FnMut(Vec<egui::Event>) -> (Rect, f32) {
        let ctx = egui::Context::default();
        let (mut value, mut time) = (start, 0.0);
        move |events| {
            time += 0.016;
            let input = egui::RawInput {
                events,
                time: Some(time),
                ..Default::default()
            };
            let mut rect = Rect::NOTHING;
            let mut frame = ctx.run_ui(input, |ui| rect = control(ui, &mut value).rect);
            frame.textures_delta.clear(); // nothing draws them here
            (rect, value)
        }
    }

    #[test]
    fn the_arrows_step_a_drag_control_by_a_hundredth_of_its_range() {
        use egui::Key::*;
        for (name, control, vertical) in CONTROLS {
            let mut frame = drive(control, 1.0);
            frame(vec![]);
            frame(vec![key(Tab)]); // the control
            frame(vec![]);
            let mut after = |keys: &[egui::Key]| frame(keys.iter().map(|k| key(*k)).collect()).1;
            let near = |got: f32, want: f32| (got - want).abs() < 1e-4;
            assert!(near(after(&[ArrowRight]), 1.02), "{name}");
            assert!(near(after(&[ArrowLeft]), 1.0), "{name}");
            // Up and down: the same for those that are vertical, nothing for the bar.
            assert!(
                near(after(&[ArrowUp]), if vertical { 1.02 } else { 1.0 }),
                "{name}"
            );
            assert!(near(after(&[ArrowDown]), 1.0), "{name}");
            // Both ways at once cancel out.
            assert!(near(after(&[ArrowRight, ArrowLeft]), 1.0), "{name}");
            // And the ends hold.
            for _ in 0..150 {
                after(&[ArrowRight]);
            }
            assert_eq!(after(&[ArrowRight]), 2.0, "{name}");
            for _ in 0..300 {
                after(&[ArrowLeft]);
            }
            assert_eq!(after(&[ArrowLeft]), 0.0, "{name}");
        }
    }

    #[test]
    fn a_click_sets_the_value_where_it_lands() {
        for (name, control, _) in CONTROLS {
            let at = |fraction: f32| {
                let mut frame = drive(control, 1.0);
                let rect = frame(vec![]).0;
                let pos = rect.lerp_inside(vec2(fraction, fraction));
                frame(vec![egui::Event::PointerMoved(pos)]);
                frame(vec![button(pos, true)]).1
            };
            let (early, late) = (at(0.1), at(0.9));
            // The fader is vertical: its top is the high end.
            if name == "fader" {
                assert!(early > 1.5 && late < 0.5, "{name}: {early} {late}");
            } else {
                assert!(early < 0.5 && late > 1.5, "{name}: {early} {late}");
            }
        }
    }

    #[test]
    fn a_double_click_brings_a_fader_and_a_bar_back_to_100_percent_not_a_slider() {
        for (name, control, _) in CONTROLS {
            let resets = name != "slider";
            let mut frame = drive(control, 0.3);
            let rect = frame(vec![]).0;
            let pos = rect.lerp_inside(vec2(0.25, 0.25));
            frame(vec![egui::Event::PointerMoved(pos)]);
            frame(vec![button(pos, true)]);
            frame(vec![button(pos, false)]);
            frame(vec![button(pos, true)]);
            let value = frame(vec![button(pos, false)]).1;
            if resets {
                assert_eq!(value, 1.0, "{name}");
            } else {
                assert!((value - 1.0).abs() > 0.1, "{name}: {value}");
            }
        }
    }

    #[test]
    fn a_tile_is_chosen_with_the_keyboard_and_a_dimmed_one_is_skipped() {
        let ctx = egui::Context::default();
        let mut chosen = Vec::new();
        let mut frame = |key: Option<egui::Key>| {
            let events = key
                .map(|key| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                })
                .into_iter()
                .collect();
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                // A title, none, and the one already chosen: each must lay out and answer alike.
                // The first one, dimmed, is skipped by the keyboard and never chosen.
                for (name, title, on, enabled) in [
                    ("Waterfox", "Release", false, false),
                    ("Spotify", "Premium", false, true),
                    ("Steam", "", true, true),
                ] {
                    let clicked = ui
                        .add_enabled_ui(enabled, |ui| app_tile(ui, name, title, None, on).clicked())
                        .inner;
                    if clicked {
                        chosen.push(name);
                    }
                }
            });
            out.textures_delta.clear();
        };
        frame(None);
        frame(Some(egui::Key::Tab)); // the first tile
        frame(None);
        frame(Some(egui::Key::Enter));
        assert_eq!(chosen, ["Spotify"]);
    }

    #[test]
    fn a_picture_is_cropped_to_the_shape_it_fills_never_stretched() {
        // A square picture on a wide pad: the middle band, full width.
        let uv = crop_uv(vec2(100.0, 100.0), vec2(150.0, 75.0));
        assert!((uv.width() - 1.0).abs() < 1e-5 && (uv.height() - 0.5).abs() < 1e-5);
        assert_eq!(uv.center(), pos2(0.5, 0.5));
        // A picture wider than its place: the sides are cut.
        let uv = crop_uv(vec2(200.0, 100.0), vec2(100.0, 100.0));
        assert!((uv.width() - 0.5).abs() < 1e-5 && (uv.height() - 1.0).abs() < 1e-5);
        // The same shape: all of it.
        let uv = crop_uv(vec2(30.0, 20.0), vec2(300.0, 200.0));
        assert_eq!(uv.size(), vec2(1.0, 1.0));
        // No height on either side: the whole picture, not NaN.
        for (picture, target) in [
            (vec2(10.0, 0.0), vec2(5.0, 5.0)),
            (vec2(10.0, 10.0), vec2(0.0, 0.0)),
        ] {
            let uv = crop_uv(picture, target);
            assert_eq!((uv.min, uv.max), (pos2(0.0, 0.0), pos2(1.0, 1.0)));
        }
    }

    #[test]
    fn a_switch_and_a_segment_answer_the_keyboard() {
        let ctx = egui::Context::default();
        let (mut on, mut strength) = (false, 0u8);
        let mut frame = |key: Option<egui::Key>| {
            let events = key
                .map(|key| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                })
                .into_iter()
                .collect();
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                switch(ui, &mut on, "Réduire le bruit");
                segmented(ui, &mut strength, &["Douce", "Moyenne", "Forte"], "Force");
            });
            out.textures_delta.clear();
        };
        frame(None);
        frame(Some(egui::Key::Tab)); // the switch
        frame(None);
        frame(Some(egui::Key::Enter));
        frame(None);
        frame(Some(egui::Key::Tab)); // the first segment: already the chosen one
        frame(Some(egui::Key::Tab)); // the second
        frame(None);
        frame(Some(egui::Key::Enter));
        assert!(on);
        assert_eq!(strength, 1);
    }

    #[test]
    fn a_choice_card_answers_only_when_it_is_not_the_picked_one() {
        let ctx = egui::Context::default();
        let mut flipped = false;
        // The cards that answered in this frame, the picked one being `picked`.
        let mut frame = |key: Option<egui::Key>, picked: usize| {
            let events = key
                .map(|key| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                })
                .into_iter()
                .collect();
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut answers = Vec::new();
            let mut out = ctx.run_ui(input, |ui| {
                for i in 0..2 {
                    if choice_card(ui, picked == i, "Choix", "Pourquoi", |_| {}) {
                        answers.push(i);
                    }
                }
                toggle_row(ui, &mut flipped, "Interrupteur", "Sa raison");
            });
            out.textures_delta.clear();
            answers
        };
        frame(None, 0);
        frame(Some(egui::Key::Tab), 0); // the picked card is not a stop: the other one
        frame(None, 0);
        assert_eq!(frame(Some(egui::Key::Enter), 0), vec![1]);
        frame(None, 1);
        frame(Some(egui::Key::Tab), 1);
        frame(None, 1);
        assert_eq!(frame(Some(egui::Key::Enter), 1), vec![0]);
        assert!(!flipped, "the switch was not reached");
    }

    #[test]
    fn a_toggle_row_flips_on_a_click_anywhere_in_the_row_and_nowhere_else() {
        let ctx = egui::Context::default();
        let (mut on, row) = (false, std::cell::Cell::new(Rect::NOTHING));
        let frame = |events: Vec<egui::Event>, on: &mut bool| {
            let input = egui::RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 400.0))),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                row.set(ui.available_rect_before_wrap());
                toggle_row(ui, on, "Un titre", "Sa raison, sur une seconde ligne");
            });
            out.textures_delta.clear();
        };
        frame(Vec::new(), &mut on);
        let row = row.get();
        let click = |at: egui::Pos2, on: &mut bool| {
            let button = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            frame(vec![egui::Event::PointerMoved(at)], on);
            frame(vec![button(true)], on);
            frame(vec![button(false)], on);
        };
        // On the switch, at the right end of the row, level with the middle of the two lines.
        click(pos2(row.right() - 20.0, row.top() + 16.0), &mut on);
        assert!(on, "the switch");
        // On the text.
        click(pos2(row.left() + 20.0, row.top() + 8.0), &mut on);
        assert!(!on, "the text");
        // Well under the row: another row's place.
        click(pos2(row.left() + 20.0, row.top() + 120.0), &mut on);
        assert!(!on, "outside the row");
    }

    #[test]
    fn the_two_ends_of_a_cut_never_cross() {
        let (mut start, mut end) = (1.0, 4.0);
        move_end(&mut start, &mut end, 10.0, false, 9.0);
        assert_eq!((start, end), (4.0 - MIN_CUT, 4.0));
        move_end(&mut start, &mut end, 10.0, true, -1.0);
        assert_eq!(end, start + MIN_CUT);
        move_end(&mut start, &mut end, 10.0, true, 99.0);
        move_end(&mut start, &mut end, 10.0, false, -3.0);
        assert_eq!((start, end), (0.0, 10.0));
    }
}
