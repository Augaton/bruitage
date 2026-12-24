// The column on the right for the sound clicked last, drawn from a sound and nothing else: the window
// applies what it reports (sound_panel.rs). Small on purpose: its picture, name and hotkey, its
// volume, how it starts again, its speed. What an icon does is said when the pointer rests on it;
// what is chosen is always shown, never only said.
use eframe::egui::{
    Align, Button, CornerRadius, FontId, Frame, Label, Layout, Margin, RichText, Sense,
    TextureHandle, Ui, Vec2,
    text::{LayoutJob, TextFormat, TextWrapping},
    vec2,
};

use super::theme::*;
use super::widgets::*;
use crate::keys;
use crate::model::{Mode, Sound, format_time};

const THUMB: f32 = 56.0;
const MODE_BUTTON: f32 = 34.0;
/// The ways a sound starts again: their icon, and what the pointer resting on one says.
const MODES: [(Mode, &str, &str); 4] = [
    (Mode::Default, I_SETTINGS, "Comme dans les réglages"),
    (Mode::Overlap, I_LAYERS, "Se superpose à lui-même"),
    (Mode::Restart, I_RESTART, "Repart du début"),
    (Mode::Toggle, I_PLAY, "Un clic le joue, un autre l’arrête"),
];

/// What the person did in the column during this frame.
#[derive(Default)]
pub struct Changes {
    pub favorite: bool,
    /// The hotkey or the pencil: both open "Modifier le son".
    pub edit: bool,
    pub volume: Option<f32>,
    pub rate: Option<f32>,
    pub mode: Option<Mode>,
}

pub fn sound_column(ui: &mut Ui, sound: &Sound, picture: Option<&TextureHandle>) -> Changes {
    let mut out = Changes::default();
    Frame::new().inner_margin(Margin::same(12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = vec2(8.0, 10.0);
        header(ui, sound, picture, &mut out);
        shortcut(ui, sound, &mut out);
        ui.separator();
        volume(ui, sound, &mut out);
        modes(ui, sound, &mut out);
        ui.separator();
        speed(ui, sound, &mut out);
    });
    out
}

/// The picture, then the name and what is known of the sound, and the favorite star.
fn header(ui: &mut Ui, sound: &Sound, picture: Option<&TextureHandle>, out: &mut Changes) {
    let width = ui.available_width();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let (thumb, _) = ui.allocate_exact_size(Vec2::splat(THUMB), Sense::hover());
        cover_in(ui, thumb, CornerRadius::same(10), &sound.title, picture);
        let words = width - THUMB - 28.0 - 2.0 * 10.0;
        let layout = Layout::top_down(Align::Min).with_main_align(Align::Center);
        ui.allocate_ui_with_layout(vec2(words, THUMB), layout, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            // Two lines at most: a long name is not cut at once in a column this narrow.
            let mut title = LayoutJob::single_section(
                sound.title.clone(),
                TextFormat {
                    font_id: FontId::new(15.0, strong()),
                    color: TEXT,
                    ..Default::default()
                },
            );
            title.wrap = TextWrapping {
                max_width: words,
                max_rows: 2,
                break_anywhere: false,
                overflow_character: Some('…'),
            };
            ui.add(Label::new(title).wrap()).on_hover_text(&sound.title);
            let meta = match sound.duration {
                Some(d) => format!("{} · joué {} fois", format_time(d), sound.plays),
                None => format!("Joué {} fois", sound.plays),
            };
            ui.add(Label::new(RichText::new(meta).color(TEXT_3).size(12.0)).truncate());
        });
        let (icon, tip) = if sound.favorite {
            (I_STAR, "Retirer des favoris")
        } else {
            (I_STAR_OUTLINE, "Ajouter aux favoris")
        };
        out.favorite = icon_button(ui, icon, tip, sound.favorite).clicked();
    });
}

/// The hotkey, which is also the way to change it, and the pencil.
fn shortcut(ui: &mut Ui, sound: &Sound, out: &mut Changes) {
    ui.horizontal(|ui| {
        let key = match &sound.hotkey {
            Some(k) => keys::format_accelerator(k),
            None => "Ajouter raccourci".to_string(),
        };
        let mut job = LayoutJob::default();
        let format = |font_id| TextFormat {
            font_id,
            color: TEXT,
            valign: Align::Center,
            ..Default::default()
        };
        job.append(I_KEYBOARD, 0.0, format(icon_font(14.0)));
        job.append(&key, 8.0, format(FontId::proportional(14.0)));
        let width = ui.available_width() - 28.0 - ui.spacing().item_spacing.x;
        let button = ui
            .add(Button::new(job).min_size(vec2(width, 30.0)))
            .on_hover_text("Choisir le raccourci global de ce son");
        out.edit |= button.clicked();
        out.edit |= icon_button(ui, I_EDIT, "Modifier le son", false).clicked();
    });
}

fn volume(ui: &mut Ui, sound: &Sound, out: &mut Changes) {
    ui.horizontal(|ui| {
        let width = ui.available_width() - 52.0 - ui.spacing().item_spacing.x;
        let mut volume = sound.volume as f32;
        let bar = bar_slider(
            ui,
            &mut volume,
            0.0..=2.0,
            vec2(width, 34.0),
            I_VOLUME,
            "Volume",
        );
        value_box(ui, volume, "Volume du son");
        if bar.changed() {
            out.volume = Some(volume);
        }
    });
}

fn modes(ui: &mut Ui, sound: &Sound, out: &mut Changes) {
    ui.horizontal(|ui| {
        let gap =
            (ui.available_width() - MODE_BUTTON * MODES.len() as f32) / (MODES.len() - 1) as f32;
        ui.spacing_mut().item_spacing.x = gap.max(4.0);
        for (mode, icon, tip) in MODES {
            if round_button(ui, icon, tip, sound.mode == mode, MODE_BUTTON).clicked() {
                out.mode = Some(mode);
            }
        }
    });
}

fn speed(ui: &mut Ui, sound: &Sound, out: &mut Changes) {
    let mut rate = sound.rate as f32;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Vitesse").color(TEXT_2));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(rate_label(rate)).family(strong()));
        });
    });
    let width = ui.available_width() - 8.0;
    if slider(ui, &mut rate, 0.5..=2.0, width, "Vitesse du son").changed() {
        out.rate = Some(rate);
    }
    let cut = ui.add_sized(
        vec2(ui.available_width(), 30.0),
        Button::new(format!("{I_CUT}  Découper et régler…")),
    );
    out.edit |= cut
        .on_hover_text("Début, fin, fondus, image, raccourci")
        .clicked();
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Context, RawInput, Rect, Shape, epaint::ClippedShape, pos2};

    fn texts(shapes: &[ClippedShape]) -> Vec<(String, Rect)> {
        fn walk(shape: &Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
                Shape::Vec(inner) => inner.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let mut out = Vec::new();
        shapes.iter().for_each(|c| walk(&c.shape, &mut out));
        out
    }

    fn sound(title: &str, hotkey: Option<&str>, favorite: bool) -> Sound {
        let mut s = Sound::new("C:/sons/x.mp3");
        s.title = title.into();
        s.hotkey = hotkey.map(String::from);
        s.favorite = favorite;
        s.duration = Some(153.0);
        s
    }

    /// The first version laid the star out over the picture, and the name came out on top of it:
    /// whatever the sound, no text of the column may cross another.
    #[test]
    fn no_text_of_the_column_is_drawn_over_another() {
        let sounds = [
            sound("Honk", None, false),
            sound(
                "Unraveled - Feldup, a name much too long for a column",
                None,
                false,
            ),
            sound("Sad Trombone", Some("Ctrl+Shift+num1"), true),
        ];
        let ctx = Context::default();
        for sound in &sounds {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(
                    pos2(0.0, 0.0),
                    vec2(MICRO_WIDTH, 700.0),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                sound_column(ui, sound, None);
            });
            out.textures_delta.clear(); // nothing draws them here
            let all = texts(&out.shapes);
            assert!(all.len() >= 6, "{} texts: {all:?}", all.len());
            for (i, (a, ra)) in all.iter().enumerate() {
                assert!(
                    ra.right() <= MICRO_WIDTH + 0.5,
                    "{a:?} overflows the column"
                );
                for (b, rb) in &all[i + 1..] {
                    assert!(!ra.intersects(*rb), "{a:?} {ra:?} over {b:?} {rb:?}");
                }
            }
        }
    }
}
