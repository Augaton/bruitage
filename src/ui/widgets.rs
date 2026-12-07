// Small building blocks: buttons, sliders, the sound pad, the level meter.
use std::ops::RangeInclusive;

use eframe::egui::{
    self, Align2, Button, Color32, ComboBox, CornerRadius, FontId, Id, Rect, Response, RichText,
    Role, Sense, Stroke, StrokeKind, TextureHandle, Ui, Vec2, WidgetInfo, pos2,
    text::{LayoutJob, TextFormat, TextWrapping},
    vec2,
};

use super::theme::*;

pub fn pct(v: f32) -> String {
    format!("{} %", (v * 100.0).round())
}

pub fn rate_label(r: f32) -> String {
    format!("{r:.2}×").replace('.', ",")
}

/// A thin slider: dark rail, amber fill, small light knob. Drag or click to set; arrow keys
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
        keep_arrows(ui, resp.id, true);
        let step = (hi - lo) / 100.0;
        ui.input_mut(|i| {
            if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight)
                || i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp)
            {
                v = (v + step).min(hi);
            }
            if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft)
                || i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown)
            {
                v = (v - step).max(lo);
            }
        });
    }
    if v != *value {
        *value = v;
        resp.mark_changed();
    }
    resp.widget_info(|| WidgetInfo::slider(enabled, f64::from(v), label));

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

/// The arrows change the focused control: without this, egui also moves the focus with them.
fn keep_arrows(ui: &Ui, id: Id, vertical: bool) {
    let filter = egui::EventFilter {
        horizontal_arrows: true,
        vertical_arrows: vertical,
        ..Default::default()
    };
    ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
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
            keep_arrows(ui, resp.id, false);
            let step = ui.input_mut(|i| {
                let mut step = 0.0;
                if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight) {
                    step += MIN_CUT;
                }
                if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft) {
                    step -= MIN_CUT;
                }
                step
            });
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
    let mut job = LayoutJob::default();
    job.append(
        icon,
        0.0,
        TextFormat {
            font_id: icon_font(14.0),
            color: TEXT,
            ..Default::default()
        },
    );
    job.append(
        text,
        8.0,
        TextFormat {
            font_id: FontId::proportional(14.0),
            color: TEXT,
            ..Default::default()
        },
    );
    ui.add(Button::new(job))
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
    if let Some(texture) = picture {
        egui::Image::new(texture)
            .corner_radius(RADIUS)
            .paint_at(ui, rect);
        return;
    }
    let hash = title
        .bytes()
        .fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)));
    let (fill, ink) = COVERS[hash as usize % COVERS.len()];
    ui.painter().rect_filled(rect, RADIUS, fill);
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
/// `selected` one is the one sent now.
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
        let mut info = WidgetInfo::labeled(Role::Button, true, label);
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
    pub duration: Option<f64>,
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

pub const PAD_HEIGHT: f32 = 148.0;
pub const PAD_MIN_WIDTH: f32 = 118.0;
const COVER: f32 = 72.0;

/// One sound of the grid: click plays, right click or ••• edits. A `draggable` one can also be
/// dragged (the grid moves it).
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
        pos2(rect.right() - 30.0, rect.top() + 4.0),
        vec2(26.0, 24.0),
    );
    let edit = ui
        .interact(edit_rect, id.with("edit"), Sense::click())
        .on_hover_text("Modifier");
    edit.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Modifier {}", p.title)));

    let hovered = resp.hovered() || edit.hovered();
    let painter = ui.painter();
    let body = if resp.is_pointer_button_down_on() {
        rect.shrink(1.0)
    } else {
        rect
    };
    let fill = match (p.playing > 0, hovered) {
        (true, _) => ACCENT_SOFT,
        (false, true) => SURFACE_3,
        (false, false) => SURFACE_2,
    };
    painter.rect_filled(body, RADIUS, fill);
    if resp.has_focus() || edit.has_focus() || p.selected {
        painter.rect_stroke(body, RADIUS, Stroke::new(2.0, ACCENT), StrokeKind::Inside);
    } else if p.playing > 0 {
        painter.rect_stroke(body, RADIUS, Stroke::new(1.0, ACCENT), StrokeKind::Inside);
    } else if p.missing {
        painter.rect_stroke(
            body,
            RADIUS,
            Stroke::new(1.0, LINE_STRONG),
            StrokeKind::Inside,
        );
    }

    // The picture on top, the title under it: two lines at most.
    let picture_rect = Rect::from_min_size(
        pos2(body.center().x - COVER / 2.0, body.top() + 8.0),
        Vec2::splat(COVER),
    );
    cover(ui, picture_rect, p.title, p.picture);
    let painter = ui.painter();

    let inner = body.shrink2(vec2(8.0, 8.0));
    let mut job = LayoutJob::single_section(
        p.title.to_string(),
        TextFormat {
            font_id: FontId::proportional(13.0),
            color: if p.missing { TEXT_3 } else { TEXT },
            ..Default::default()
        },
    );
    job.wrap = TextWrapping {
        max_width: inner.width(),
        max_rows: 2,
        break_anywhere: false,
        overflow_character: Some('…'),
    };
    let title = painter.layout_job(job);
    painter.galley(pos2(inner.left(), picture_rect.bottom() + 6.0), title, TEXT);

    // Bottom line: favorite, duration or "missing", instance count; the hotkey on the right.
    let y = inner.bottom() - 7.0;
    let mut x = inner.left();
    if p.favorite {
        let r = painter.text(
            pos2(x, y),
            Align2::LEFT_CENTER,
            I_STAR,
            icon_font(11.0),
            ACCENT,
        );
        x = r.right() + 6.0;
    }
    let (meta, color) = if p.missing {
        ("Introuvable".to_string(), DANGER)
    } else {
        (
            p.duration
                .map(crate::model::format_time)
                .unwrap_or_default(),
            TEXT_3,
        )
    };
    let r = painter.text(
        pos2(x, y),
        Align2::LEFT_CENTER,
        meta,
        FontId::proportional(12.0),
        color,
    );
    x = r.right() + 8.0;
    if p.playing > 1 {
        painter.text(
            pos2(x, y),
            Align2::LEFT_CENTER,
            format!("×{}", p.playing),
            FontId::new(12.0, strong()),
            ACCENT,
        );
    }
    if let Some(key) = &p.hotkey {
        let chip = key_chip(ui, inner.right(), y, key, p.hotkey_failed);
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

/// Peak meter, -60..0 dBFS, in segments; red near full scale.
pub fn meter(ui: &mut Ui, level: f32, label: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 12.0), Sense::hover());
    let db = 20.0 * level.max(1e-6).log10();
    let fill = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
    resp.widget_info(|| WidgetInfo::slider(false, f64::from(fill * 100.0), label));
    let p = ui.painter();
    let count = ((rect.width() / 9.0) as usize).clamp(8, 60);
    let step = rect.width() / count as f32;
    for i in 0..count {
        let at = i as f32 / count as f32;
        let color = if at >= fill {
            SURFACE_3
        } else if at > 0.95 {
            DANGER
        } else {
            ACCENT
        };
        let segment = Rect::from_min_size(
            pos2(rect.left() + i as f32 * step, rect.top()),
            vec2(step - 3.0, rect.height()),
        );
        p.rect_filled(segment, CornerRadius::same(2), color);
    }
    resp
}

/// A label in a fixed width, left-aligned, so the controls after it line up.
pub fn fixed_label(ui: &mut Ui, width: f32, text: RichText) -> Response {
    ui.allocate_ui_with_layout(
        vec2(width, 20.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_width(width);
            ui.add(egui::Label::new(text).truncate())
        },
    )
    .inner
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

    #[test]
    fn a_tile_is_chosen_with_the_keyboard_and_only_the_focused_one() {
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
                for (name, title, on) in [("Spotify", "Premium", false), ("Steam", "", true)] {
                    if app_tile(ui, name, title, None, on).clicked() {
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
