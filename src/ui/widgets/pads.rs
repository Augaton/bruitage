// The sound pad and what it draws: the hotkey chip, the picture of a sound, the tile of an
// application of the picker.

use super::*;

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
pub(super) fn crop_uv(picture: Vec2, target: Vec2) -> Rect {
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

/// A pad is its picture with the name under it, and the hotkey under the name: no card around.
pub const PAD_HEIGHT: f32 = 120.0;
pub const PAD_MIN_WIDTH: f32 = 96.0;
pub(super) const PICTURE: f32 = 80.0;

/// A small label on a ground of its own, set against a corner of `anchor`'s side: over a picture
/// it stays readable whatever the picture is. `strike` crosses it out (a hotkey that failed).
pub(super) fn badge(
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
/// dragged (the grid moves it). The picture carries the favorite star, the number of times it
/// plays and, while it plays, how far it is; the name is under it, and the hotkey under the name.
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
    let place = Rect::from_min_size(
        pos2(rect.center().x - PICTURE / 2.0, rect.top() + 4.0),
        Vec2::splat(PICTURE),
    );
    let edit_rect = Rect::from_min_size(
        pos2(place.right() - 28.0, place.top() + 4.0),
        vec2(24.0, 24.0),
    );
    let edit = ui
        .interact(edit_rect, id.with("edit"), Sense::click())
        .on_hover_text("Modifier");
    edit.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Modifier {}", p.title)));

    let hovered = resp.hovered() || edit.hovered();
    let focused = resp.has_focus() || edit.has_focus();
    if hovered || focused {
        ui.painter().rect_filled(rect, RADIUS, SURFACE_2);
    }
    // Pressed, the picture gives way a little.
    let art = if resp.is_pointer_button_down_on() {
        place.shrink(2.0)
    } else {
        place
    };
    let round = CornerRadius::same(12);
    cover_in(ui, art, round, p.title, p.picture);

    let painter = ui.painter();
    let stroke = if focused || p.selected {
        Some(Stroke::new(2.0, ACCENT))
    } else if p.playing > 0 {
        Some(Stroke::new(1.5, ACCENT))
    } else if p.missing {
        Some(Stroke::new(1.0, DANGER))
    } else if hovered {
        Some(Stroke::new(1.0, LINE_STRONG))
    } else {
        None
    };
    if let Some(stroke) = stroke {
        painter.rect_stroke(art, round, stroke, StrokeKind::Inside);
    }

    // The name, on one line (the grid shows it whole when the pointer rests on the pad).
    let mut job = LayoutJob::single_section(
        p.title.to_string(),
        TextFormat {
            font_id: FontId::new(12.5, strong()),
            color: match (p.missing, p.playing > 0) {
                (true, _) => TEXT_3,
                (false, true) => ACCENT,
                (false, false) => TEXT,
            },
            ..Default::default()
        },
    );
    job.wrap = TextWrapping {
        max_width: rect.width() - 8.0,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let name = painter.layout_job(job);
    let name_at = pos2(rect.center().x - name.size().x / 2.0, place.bottom() + 6.0);
    let line_y = name_at.y + name.size().y + 3.0;
    painter.galley(name_at, name, TEXT);

    // Under the name: what is wrong with the sound, or its hotkey.
    if p.missing {
        painter.text(
            pos2(rect.center().x, line_y),
            Align2::CENTER_TOP,
            "Introuvable",
            FontId::proportional(11.5),
            DANGER,
        );
    } else if let Some(key) = &p.hotkey {
        let ink = if p.hotkey_failed { DANGER } else { TEXT_3 };
        let galley = painter.layout_no_wrap(key.clone(), FontId::proportional(11.5), ink);
        let at = pos2(rect.center().x - galley.size().x / 2.0, line_y);
        let text = Rect::from_min_size(at, galley.size());
        painter.galley(at, galley, ink);
        if p.hotkey_failed {
            painter.hline(text.x_range(), text.center().y, Stroke::new(1.0, DANGER));
            ui.interact(text, id.with("key"), Sense::hover())
                .on_hover_text("Raccourci indisponible : une autre application l’utilise déjà");
        }
    }

    // On the picture: the favorite star, the number of sounds playing, how far the sound is.
    let painter = ui.painter();
    if p.favorite {
        let star = Rect::from_min_size(art.min + vec2(5.0, 5.0), Vec2::splat(20.0));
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
        let at = pos2(art.left() + 5.0, art.bottom() - 8.0);
        let text = format!("×{}", p.playing);
        let font = FontId::new(12.0, strong());
        badge(ui, at, Align2::LEFT_BOTTOM, &text, ACCENT, font, false);
    }
    if let Some(progress) = p.progress {
        let track = art.shrink2(vec2(8.0, 0.0));
        let width = track.width() * progress.clamp(0.0, 1.0);
        let bar = Rect::from_min_size(pos2(track.left(), art.bottom() - 5.0), vec2(width, 3.0));
        ui.painter().rect_filled(bar, 1, ACCENT);
    }

    // Over the picture: on a ground of their own, to stay readable.
    let painter = ui.painter();
    if p.selected || hovered || edit.has_focus() {
        painter.rect_filled(edit_rect, RADIUS, BG);
    }
    if p.selected && !hovered && !edit.has_focus() {
        painter.text(
            edit_rect.center(),
            Align2::CENTER_CENTER,
            I_CHECK,
            icon_font(13.0),
            ACCENT,
        );
    }
    if hovered || edit.has_focus() {
        if edit.hovered() {
            painter.rect_filled(edit_rect, RADIUS, HOVER);
        }
        painter.text(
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
