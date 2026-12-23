// The wave of a sound, with the two handles that cut it.

use super::*;

pub const MIN_CUT: f32 = 0.1; // seconds

/// Moves one end of the part kept to `t`, never closer than MIN_CUT to the other.
pub(super) fn move_end(start: &mut f32, end: &mut f32, total: f32, is_end: bool, t: f32) {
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
