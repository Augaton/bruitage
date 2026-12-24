// The blocks of the settings and of the dialogs: their frame, the drop-down list, the switch and
// the segments, the groups and the cards, and the small texts over and under a control.

use super::*;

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
/// The title of a group of controls in the right column.
pub fn heading(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .family(strong())
            .size(13.0)
            .color(TEXT_2),
    );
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

/// The field of the search. `focus` puts the keyboard in it. What it holds is selected then, and
/// after Enter, so that the next word typed takes its place. Escape empties it. True on Enter.
pub fn search_field(ui: &mut Ui, query: &mut String, focus: bool, width: f32) -> bool {
    let edit = ui.add(
        egui::TextEdit::singleline(query)
            .hint_text("Rechercher un son")
            .frame(Frame::NONE)
            .align(Align2::LEFT_CENTER)
            .desired_width(width),
    );
    // egui takes the focus away on both keys.
    let pressed = |key| edit.lost_focus() && ui.input(|i| i.key_pressed(key));
    let enter = pressed(egui::Key::Enter);
    if pressed(egui::Key::Escape) {
        query.clear();
    }
    if focus || enter {
        edit.request_focus();
        let mut state = egui::text_edit::TextEditState::load(ui.ctx(), edit.id).unwrap_or_default();
        let all = egui::text::CCursorRange::select_all_str(query);
        state.cursor.set_char_range(Some(all));
        state.store(ui.ctx(), edit.id);
    }
    enter
}
