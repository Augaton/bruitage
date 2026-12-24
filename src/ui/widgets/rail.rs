// The left rail: one tile for each place, and its name in a tooltip, as Voicemod does.

use eframe::egui::{Key, Popup, PopupCloseBehavior, RectAlign, TextEdit, Tooltip};

use super::*;

/// The side of a tile, and the height of its row.
const TILE: f32 = 44.0;
const ROW: f32 = 48.0;
/// What a cover or a round badge measures inside its tile.
const FACE: f32 = 38.0;

/// How a tile looks.
pub enum Face<'a> {
    /// A glyph of the icon font: a place of the library, the settings.
    Icon(&'a str),
    /// The initial of a title on a colour of its own, as a sound without a picture: a category.
    Cover(&'a str),
    /// A round badge with an initial: the profile in use.
    Initial(&'a str),
    /// The empty slot that makes something new: dashed, with its icon.
    Add(&'a str),
}

/// The height of a tile's row, for whoever has to leave room for some.
pub const RAIL_ROW: f32 = ROW;

/// A tile of the rail. `name` is what it is called, for the tooltip and for a screen reader;
/// `detail` is what the tooltip says under it (counts, shortcut), one line to a `\n`. `selected`
/// is the place being shown; `badge` is a dot in the corner of the tile: an update is waiting, a
/// shortcut failed.
pub fn rail_tile(
    ui: &mut Ui,
    face: Face,
    name: &str,
    detail: &str,
    selected: bool,
    badge: Option<Color32>,
) -> Response {
    let enabled = ui.is_enabled();
    let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    let said = if detail.is_empty() {
        name.to_string()
    } else {
        format!("{name}, {}", detail.replace('\n', ", "))
    };
    resp.widget_info(|| WidgetInfo::selected(Role::Button, enabled, selected, &said));
    let hot = resp.hovered() && enabled;
    let tile = Rect::from_center_size(row.center(), Vec2::splat(TILE));
    let face_rect = Rect::from_center_size(row.center(), Vec2::splat(FACE));
    let p = ui.painter();
    if selected {
        // The bar of the place being shown, on the edge of the window.
        let bar = Rect::from_min_size(pos2(row.left(), row.center().y - 10.0), vec2(3.0, 20.0));
        let round = CornerRadius {
            ne: 2,
            se: 2,
            ..CornerRadius::ZERO
        };
        p.rect_filled(bar, round, ACCENT);
    }
    match face {
        Face::Icon(glyph) => {
            let (fill, ink) = match (selected, hot) {
                (true, _) => (ACCENT_SOFT, ACCENT),
                (false, true) => (SURFACE_2, TEXT),
                (false, false) => (Color32::TRANSPARENT, TEXT_2),
            };
            p.rect_filled(tile, 12, fill);
            p.text(
                tile.center(),
                Align2::CENTER_CENTER,
                glyph,
                icon_font(18.0),
                ink,
            );
        }
        Face::Cover(title) => {
            cover_in(ui, face_rect, CornerRadius::same(10), title, None);
            let ring = match (selected, hot) {
                (true, _) => Some(Stroke::new(2.0, ACCENT)),
                (false, true) => Some(Stroke::new(1.5, LINE_STRONG)),
                (false, false) => None,
            };
            if let Some(ring) = ring {
                ui.painter()
                    .rect_stroke(face_rect, 10, ring, StrokeKind::Outside);
            }
        }
        Face::Initial(letter) => {
            let (center, r) = (tile.center(), FACE / 2.0);
            p.circle_filled(center, r, if hot { HOVER } else { SURFACE_3 });
            p.circle_stroke(center, r, Stroke::new(1.0, LINE_STRONG));
            p.text(
                center,
                Align2::CENTER_CENTER,
                letter,
                FontId::new(15.0, strong()),
                TEXT,
            );
        }
        Face::Add(glyph) => {
            let ink = if hot || selected { TEXT } else { TEXT_3 };
            let stroke = Stroke::new(1.0, if hot || selected { TEXT_3 } else { LINE_STRONG });
            dashed_rect(ui, face_rect, stroke);
            ui.painter().text(
                face_rect.center(),
                Align2::CENTER_CENTER,
                glyph,
                icon_font(16.0),
                ink,
            );
        }
    }
    let p = ui.painter();
    if let Some(color) = badge {
        let at = tile.right_top() + vec2(-7.0, 7.0);
        p.circle_filled(at, 6.0, SURFACE);
        p.circle_filled(at, 4.0, color);
    }
    if resp.has_focus() {
        p.rect_stroke(tile, 12, Stroke::new(2.0, ACCENT), StrokeKind::Inside);
    }
    if resp.gained_focus() {
        // In the list of categories, which scrolls: egui does not follow the keyboard by itself.
        resp.scroll_to_me(None);
    }
    side_tooltip(&resp, name, detail);
    resp
}

/// A short line between two groups of tiles.
pub fn rail_rule(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 17.0), Sense::hover());
    let x = rect.center().x;
    let stroke = Stroke::new(1.0, LINE_STRONG);
    ui.painter()
        .hline((x - 12.0)..=(x + 12.0), rect.center().y, stroke);
}

/// The tooltip of a tile, to its right: while the pointer rests on it, and while it has the
/// keyboard focus, so that the name of a place is not for the mouse alone. Not over a menu: a
/// tile that opens one keeps the focus, and egui's own rule for the pointer is to hide it then.
fn side_tooltip(resp: &Response, name: &str, detail: &str) {
    let focused = resp.has_focus() && !Popup::is_any_open(&resp.ctx);
    let open = resp.enabled() && (focused || Tooltip::should_show_tooltip(resp, true));
    let mut tip = Tooltip::for_widget(resp);
    tip.popup = tip.popup.align(RectAlign::RIGHT).open(open);
    tip.show(|ui| {
        ui.label(name);
        if !detail.is_empty() {
            ui.label(RichText::new(detail).color(TEXT_3));
        }
    });
}

const CATEGORY_NAME: &str = "category-name";

/// Keeps the field open after an Enter whose name was refused: egui says that it lost the keyboard
/// for one frame more, which would close it.
pub fn keep_category_field(ctx: &egui::Context) {
    ctx.memory_mut(|m| m.request_focus(Id::unique(CATEGORY_NAME)));
}

/// The small field that a tile opens, for the name of a category, new or not. `open` is whether it
/// is shown (the caller sets it); it closes itself on Escape, on a click elsewhere and on Enter.
/// True when Enter has just validated what is in `name`.
pub fn category_field(tile: &Response, open: &mut bool, name: &mut String) -> bool {
    let id = Id::unique(CATEGORY_NAME);
    let mut done = false;
    Popup::from_response(tile)
        .id(id.with("popup")) // not the tile's own, which its context menu has
        .open_bool(open)
        .align(RectAlign::RIGHT_START)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            let edit = ui.add(
                TextEdit::singleline(name)
                    .id(id)
                    .hint_text("Nom de la catégorie")
                    .char_limit(60)
                    .desired_width(200.0),
            );
            if edit.lost_focus() {
                done = ui.input(|i| i.key_pressed(Key::Enter));
                ui.close();
            } else if !edit.has_focus() {
                // The first frames of a popup do not take the focus (it is measured before it
                // is shown): ask again until the field has it. It cannot lose it otherwise
                // without closing.
                edit.request_focus();
            }
        });
    done
}
