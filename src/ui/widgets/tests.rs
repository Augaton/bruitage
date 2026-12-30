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

/// Every text drawn in `shapes`, with the room it takes.
pub(in crate::ui) fn texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, Rect)> {
    fn walk(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Text(t) => {
                out.push((t.galley.text().to_string(), t.visual_bounding_rect()));
            }
            egui::Shape::Vec(inner) => inner.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    shapes.iter().for_each(|c| walk(&c.shape, &mut out));
    out
}

fn a_pad<'a>(title: &'a str, state: impl FnOnce(&mut Pad<'a>)) -> Pad<'a> {
    let mut pad = Pad {
        title,
        picture: None,
        hotkey: None,
        hotkey_failed: false,
        favorite: false,
        missing: false,
        selected: false,
        playing: 0,
        progress: None,
    };
    state(&mut pad);
    pad
}

fn secondary(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

#[test]
fn a_pad_plays_on_a_click_and_is_edited_by_its_dots_or_a_right_click() {
    let rect = Rect::from_min_size(egui::pos2(10.0, 10.0), vec2(PAD_MIN_WIDTH, PAD_HEIGHT));
    let view = a_pad("Honk", |_| {});
    let ctx = egui::Context::default();
    let mut time = 0.0;
    let mut frame = |events: Vec<egui::Event>| {
        time += 0.016;
        let input = egui::RawInput {
            events,
            time: Some(time),
            ..Default::default()
        };
        let mut action = PadAction::None;
        let mut out = ctx.run_ui(input, |ui| {
            action = pad(ui, rect, Id::unique("pad"), &view, false).0;
        });
        out.textures_delta.clear(); // nothing draws them here
        action
    };
    let click = |frame: &mut dyn FnMut(Vec<egui::Event>) -> PadAction,
                 pos,
                 down: fn(egui::Pos2, bool) -> egui::Event| {
        // Nothing happens before the button is let go.
        assert!(matches!(
            frame(vec![egui::Event::PointerMoved(pos)]),
            PadAction::None
        ));
        assert!(matches!(frame(vec![down(pos, true)]), PadAction::None));
        frame(vec![down(pos, false)])
    };
    frame(vec![]);
    // On the picture, away from the dots at its top right corner.
    let picture = rect.center() - vec2(20.0, 20.0);
    assert!(matches!(
        click(&mut frame, picture, button),
        PadAction::Play
    ));
    assert!(matches!(
        click(&mut frame, picture, secondary),
        PadAction::Edit
    ));
    let dots = egui::pos2(
        rect.center().x + PICTURE / 2.0 - 16.0,
        rect.top() + 4.0 + 16.0,
    );
    assert!(matches!(click(&mut frame, dots, button), PadAction::Edit));
    // Under the name there is nothing to click on but the pad: it plays too.
    let under = egui::pos2(rect.center().x, rect.bottom() - 4.0);
    assert!(matches!(click(&mut frame, under, button), PadAction::Play));
}

#[test]
fn no_text_of_a_pad_crosses_another_or_leaves_its_room() {
    let rect = Rect::from_min_size(egui::pos2(10.0, 10.0), vec2(PAD_MIN_WIDTH, PAD_HEIGHT));
    let long = "A title far too long for a small pad, ×3";
    let views = [
        a_pad("Honk", |_| {}),
        a_pad(long, |p| p.hotkey = Some("Ctrl + Maj + Num 1".into())),
        a_pad(long, |p| {
            p.hotkey = Some("F13".into());
            p.hotkey_failed = true;
            p.favorite = true;
            p.playing = 3;
            p.progress = Some(0.5);
        }),
        a_pad(long, |p| p.missing = true),
    ];
    let ctx = egui::Context::default();
    for view in &views {
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            pad(ui, rect, Id::unique("pad"), view, false);
        });
        out.textures_delta.clear(); // nothing draws them here
        let all = texts(&out.shapes);
        assert!(all.len() >= 2, "{all:?}");
        for (i, (a, ra)) in all.iter().enumerate() {
            assert!(
                ra.left() >= rect.left() - 0.5 && ra.right() <= rect.right() + 0.5,
                "{a:?} {ra:?} leaves {rect:?}"
            );
            assert!(ra.bottom() <= rect.bottom() + 0.5, "{a:?} {ra:?}");
            for (b, rb) in &all[i + 1..] {
                assert!(!ra.intersects(*rb), "{a:?} {ra:?} over {b:?} {rb:?}");
            }
        }
    }
}

/// The big microphone of the bar, alone in a window: `frame(events)` says where its disc is and
/// whether it was clicked, `room` being the height it takes in the layout.
fn drive_mic(enabled: bool, room: f32) -> impl FnMut(Vec<egui::Event>) -> (Rect, bool) {
    let ctx = egui::Context::default();
    move |events| {
        let input = egui::RawInput {
            events,
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, 200.0))),
            ..Default::default()
        };
        let (mut slot, mut clicked) = (Rect::NOTHING, false);
        let mut out = ctx.run_ui(input, |ui| {
            ui.add_space(40.0); // the disc stands out of its room: keep it inside the window
            ui.add_enabled_ui(enabled, |ui| {
                let r = mic_button(ui, "Micro", true, 72.0, room);
                slot = Rect::from_center_size(r.rect.center(), vec2(72.0, room));
                clicked = r.clicked();
            });
        });
        out.textures_delta.clear();
        (slot, clicked)
    }
}

#[test]
fn the_microphone_stands_out_of_the_room_it_takes_and_is_clicked_there_too() {
    let mut frame = drive_mic(true, 40.0);
    let (slot, _) = frame(Vec::new());
    let click = |frame: &mut dyn FnMut(Vec<egui::Event>) -> (Rect, bool), at: egui::Pos2| {
        frame(vec![egui::Event::PointerMoved(at)]);
        frame(vec![button(at, true)]);
        frame(vec![button(at, false)]).1
    };
    assert!(click(&mut frame, slot.center()), "its middle");
    // 33 px above the middle: out of the 40 px it takes (beyond egui's 5 px of reach), still on
    // the disc.
    assert!(
        click(&mut frame, slot.center() - vec2(0.0, 33.0)),
        "the part out of the pill"
    );
    // Level with the disc but beside it: the room of the next button.
    assert!(
        !click(&mut frame, slot.center() + vec2(60.0, 0.0)),
        "beside it"
    );
}

#[test]
fn a_disabled_microphone_is_not_clicked() {
    let mut frame = drive_mic(false, 60.0);
    let (slot, _) = frame(Vec::new());
    let at = slot.center();
    frame(vec![egui::Event::PointerMoved(at)]);
    frame(vec![button(at, true)]);
    assert!(!frame(vec![button(at, false)]).1);
}

/// One rail tile in a rail of 64 pixels, a frame at a time at the time `t` (seconds): what it
/// answers, where it is, and every text drawn, tooltip included.
struct RailBench {
    ctx: egui::Context,
    selected: bool,
}

impl RailBench {
    fn new() -> Self {
        Self {
            ctx: egui::Context::default(),
            selected: false,
        }
    }

    fn frame(&self, t: f64, events: Vec<egui::Event>) -> (Rect, bool, Vec<String>) {
        let input = egui::RawInput {
            events,
            time: Some(t),
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0))),
            ..Default::default()
        };
        let (mut row, mut clicked) = (Rect::NOTHING, false);
        let mut out = self.ctx.run_ui(input, |ui| {
            let room = Rect::from_min_size(pos2(10.0, 10.0), vec2(64.0, 200.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(room), |ui| {
                let r = rail_tile(
                    ui,
                    Face::Icon("x"),
                    "Favoris",
                    "12 sons",
                    self.selected,
                    None,
                );
                row = r.rect;
                clicked = r.clicked();
            });
        });
        out.textures_delta.clear();
        let said = texts(&out.shapes).into_iter().map(|(t, _)| t).collect();
        (row, clicked, said)
    }

    /// The pointer goes to `at`, presses and lets go.
    fn click(&self, t: &mut f64, at: egui::Pos2) -> bool {
        let mut clicked = false;
        for events in [
            vec![egui::Event::PointerMoved(at)],
            vec![button(at, true)],
            vec![button(at, false)],
        ] {
            *t += 0.05;
            clicked |= self.frame(*t, events).1;
        }
        clicked
    }
}

#[test]
fn a_rail_tile_is_clicked_on_its_row_and_not_beside_the_rail() {
    let bench = RailBench::new();
    let mut t = 0.0;
    let (row, _, _) = bench.frame(t, Vec::new());
    assert_eq!(row.width(), 64.0, "a row is the width of the rail");
    assert!(bench.click(&mut t, row.center()), "its middle");
    // The square is 44 pixels in a rail of 64, and the row answers all along it.
    assert!(
        bench.click(&mut t, row.center() + vec2(20.0, 0.0)),
        "its edge"
    );
    assert!(
        !bench.click(&mut t, pos2(row.right() + 40.0, row.center().y)),
        "beside the rail"
    );
}

#[test]
fn the_name_of_a_tile_is_shown_to_the_pointer_and_to_the_keyboard_and_only_then() {
    let bench = RailBench::new();
    let mut t = 0.0;
    let (row, _, said) = bench.frame(t, Vec::new());
    assert!(
        !said.iter().any(|s| s == "Favoris"),
        "nobody is on it: {said:?}"
    );
    // The pointer rests on it.
    let at = row.center();
    let mut said = Vec::new();
    for step in 0..30 {
        t += 0.1;
        let events = if step == 0 {
            vec![egui::Event::PointerMoved(at)]
        } else {
            Vec::new()
        };
        said = bench.frame(t, events).2;
    }
    assert!(
        said.iter().any(|s| s == "Favoris"),
        "the pointer rests on it: {said:?}"
    );
    assert!(
        said.iter().any(|s| s == "12 sons"),
        "what it holds: {said:?}"
    );
    // The pointer goes away: the name goes with it.
    t += 0.1;
    bench.frame(t, vec![egui::Event::PointerGone]);
    for _ in 0..5 {
        t += 0.1;
        said = bench.frame(t, Vec::new()).2;
    }
    assert!(
        !said.iter().any(|s| s == "Favoris"),
        "the pointer left: {said:?}"
    );
    // Tab brings the focus to it: the name shows without the pointer.
    t += 0.1;
    bench.frame(t, vec![key(egui::Key::Tab)]);
    t += 0.1;
    let said = bench.frame(t, Vec::new()).2;
    assert!(
        said.iter().any(|s| s == "Favoris"),
        "the keyboard is on it: {said:?}"
    );
}

#[test]
fn a_click_does_not_leave_the_name_of_the_tile_on_screen() {
    let bench = RailBench::new();
    let mut t = 0.0;
    let (row, _, _) = bench.frame(t, Vec::new());
    assert!(bench.click(&mut t, row.center()));
    // The pointer leaves, and some time goes by.
    t += 0.1;
    bench.frame(t, vec![egui::Event::PointerGone]);
    let mut said = Vec::new();
    for _ in 0..10 {
        t += 0.1;
        said = bench.frame(t, Vec::new()).2;
    }
    assert!(
        !said.iter().any(|s| s == "Favoris"),
        "still there after a click: {said:?}"
    );
}

/// The "+" tile and the field it opens, a frame at a time: `frame` says whether Enter has just
/// validated a name.
struct FieldBench {
    ctx: egui::Context,
    open: std::cell::Cell<bool>,
    name: std::cell::RefCell<String>,
}

impl FieldBench {
    fn new() -> Self {
        Self {
            ctx: egui::Context::default(),
            open: std::cell::Cell::new(false),
            name: std::cell::RefCell::new(String::new()),
        }
    }

    fn frame(&self, events: Vec<egui::Event>) -> (Rect, bool) {
        let input = egui::RawInput {
            events,
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0))),
            ..Default::default()
        };
        let (mut row, mut create) = (Rect::NOTHING, false);
        let mut out = self.ctx.run_ui(input, |ui| {
            let room = Rect::from_min_size(pos2(10.0, 10.0), vec2(64.0, 200.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(room), |ui| {
                let add = rail_tile(ui, Face::Add("+"), "Nouvelle catégorie", "", false, None);
                row = add.rect;
                if add.clicked() {
                    self.open.set(!self.open.get());
                }
                let mut open = self.open.get();
                create = category_field(&add, &mut open, &mut self.name.borrow_mut());
                self.open.set(open);
            });
        });
        out.textures_delta.clear();
        (row, create)
    }

    /// Frames with nothing happening: the time it takes to type after a click.
    fn wait(&self) {
        for _ in 0..5 {
            self.frame(Vec::new());
        }
    }

    fn open_it(&self) {
        let (row, _) = self.frame(Vec::new());
        let at = row.center();
        self.frame(vec![egui::Event::PointerMoved(at)]);
        self.frame(vec![button(at, true)]);
        self.frame(vec![button(at, false)]);
        self.wait();
        assert!(self.open.get(), "the click opens the field");
    }
}

#[test]
fn the_field_of_a_new_category_takes_what_is_typed_at_once_and_enter_validates_it() {
    let bench = FieldBench::new();
    bench.open_it();
    // No click in the field: the keyboard is already in it.
    bench.frame(vec![egui::Event::Text("Jeux".into())]);
    assert_eq!(*bench.name.borrow(), "Jeux");
    let (_, create) = bench.frame(vec![key(egui::Key::Enter)]);
    assert!(create, "Enter validates the name");
    assert!(!bench.open.get(), "and the field goes");
}

#[test]
fn a_name_that_is_refused_stays_in_the_field_with_the_keyboard() {
    let bench = FieldBench::new();
    bench.open_it();
    bench.frame(vec![egui::Event::Text("Films".into())]);
    assert!(bench.frame(vec![key(egui::Key::Enter)]).1);
    // The caller does not want that name.
    bench.open.set(true);
    keep_category_field(&bench.ctx);
    bench.wait();
    assert!(bench.open.get(), "the field stays");
    bench.frame(vec![egui::Event::Text(" 2".into())]);
    assert_eq!(*bench.name.borrow(), "Films 2");
    assert!(bench.frame(vec![key(egui::Key::Enter)]).1);
}

#[test]
fn escape_drops_the_field_of_a_new_category_without_creating_it() {
    let bench = FieldBench::new();
    bench.open_it();
    bench.frame(vec![egui::Event::Text("Jeux".into())]);
    let (_, create) = bench.frame(vec![key(egui::Key::Escape)]);
    assert!(!create, "Escape does not create");
    bench.wait();
    assert!(!bench.open.get(), "the field goes");
}

#[test]
fn a_click_elsewhere_drops_the_field_of_a_new_category() {
    let bench = FieldBench::new();
    bench.open_it();
    let far = pos2(350.0, 280.0);
    bench.frame(vec![egui::Event::PointerMoved(far)]);
    bench.frame(vec![button(far, true)]);
    let (_, create) = bench.frame(vec![button(far, false)]);
    assert!(!create);
    bench.wait();
    assert!(!bench.open.get(), "the field goes");
}

/// A category's tile, as the rail makes it: clicked, dragged, and renamed from its menu.
#[test]
fn a_tile_with_a_menu_is_renamed_from_it_and_still_answers_a_click_and_a_drag() {
    let ctx = egui::Context::default();
    let (mut renaming, mut name) = (false, "Jeux".to_string());
    // The row, clicked, dragged, the name validated, and where « Renommer… » is.
    let mut frame = |events: Vec<egui::Event>| {
        let input = egui::RawInput {
            events,
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0))),
            ..Default::default()
        };
        let mut seen = (Rect::NOTHING, false, false, false, None);
        let mut out = ctx.run_ui(input, |ui| {
            let room = Rect::from_min_size(pos2(10.0, 10.0), vec2(64.0, 200.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(room), |ui| {
                let tile = rail_tile(ui, Face::Cover("Jeux"), "Jeux", "", false, None)
                    .interact(Sense::drag());
                (seen.0, seen.1, seen.2) = (tile.rect, tile.clicked(), tile.drag_started());
                if renaming {
                    seen.3 = category_field(&tile, &mut renaming, &mut name);
                }
                tile.context_menu(|ui| {
                    let rename = ui.button("Renommer…");
                    seen.4 = Some(rename.rect.center());
                    if rename.clicked() {
                        renaming = true;
                        ui.close();
                    }
                });
            });
        });
        out.textures_delta.clear();
        (seen, renaming, name.clone())
    };
    let at = frame(Vec::new()).0.0.center();
    frame(vec![egui::Event::PointerMoved(at)]);
    frame(vec![button(at, true)]);
    assert!(frame(vec![button(at, false)]).0.1, "a click is a click");

    frame(vec![button(at, true)]);
    let far = at + vec2(0.0, 40.0);
    let moved = frame(vec![egui::Event::PointerMoved(far)]);
    assert!(moved.0.2, "held and moved, it is dragged");
    assert!(!frame(vec![button(far, false)]).0.1, "which is no click");

    frame(vec![egui::Event::PointerMoved(at)]);
    frame(vec![secondary(at, true)]);
    frame(vec![secondary(at, false)]);
    let item = (0..3).filter_map(|_| frame(Vec::new()).0.4).last();
    let item = item.expect("a right click opens the menu");
    frame(vec![egui::Event::PointerMoved(item)]);
    frame(vec![button(item, true)]);
    frame(vec![button(item, false)]);
    for _ in 0..5 {
        assert!(frame(Vec::new()).1, "the field stays after the menu goes");
    }
    // The keyboard is already in it, after the name it has.
    assert_eq!(
        frame(vec![egui::Event::Text(" vidéo".into())]).2,
        "Jeux vidéo"
    );
    let (seen, open, _) = frame(vec![key(egui::Key::Enter)]);
    assert!(
        seen.3 && !open,
        "Enter validates the name, and the field goes"
    );
}

#[test]
fn a_tile_that_opens_a_menu_does_not_show_its_name_over_it() {
    let ctx = egui::Context::default();
    let frame = |t: f64, events: Vec<egui::Event>| -> Vec<String> {
        let input = egui::RawInput {
            events,
            time: Some(t),
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let room = Rect::from_min_size(pos2(10.0, 10.0), vec2(64.0, 200.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(room), |ui| {
                let tile = rail_tile(
                    ui,
                    Face::Initial("J"),
                    "Profil : Jeu",
                    "Changer",
                    false,
                    None,
                );
                egui::Popup::menu(&tile).show(|ui| {
                    ui.label("Nouveau profil…");
                });
            });
        });
        out.textures_delta.clear();
        texts(&out.shapes).into_iter().map(|(t, _)| t).collect()
    };
    let mut t = 0.0;
    let mut step = |events: Vec<egui::Event>| {
        t += 0.1;
        frame(t, events)
    };
    step(Vec::new());
    step(vec![key(egui::Key::Tab)]);
    let said = step(Vec::new());
    assert!(
        said.iter().any(|s| s == "Profil : Jeu"),
        "the keyboard is on it: {said:?}"
    );
    // Enter opens the menu.
    step(vec![key(egui::Key::Enter)]);
    let mut said = Vec::new();
    for _ in 0..3 {
        said = step(Vec::new());
    }
    assert!(
        said.iter().any(|s| s == "Nouveau profil…"),
        "the menu is open: {said:?}"
    );
    assert!(
        !said.iter().any(|s| s == "Profil : Jeu"),
        "the name is over the menu: {said:?}"
    );
}

#[test]
fn tab_brings_a_hidden_tile_of_the_scrolling_list_into_view() {
    let ctx = egui::Context::default();
    let mut t = 0.0;
    let mut frame = |events: Vec<egui::Event>| -> (Vec<(Rect, bool)>, Rect) {
        t += 0.1;
        let input = egui::RawInput {
            events,
            time: Some(t),
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0))),
            ..Default::default()
        };
        let (mut tiles, mut inner) = (Vec::new(), Rect::NOTHING);
        let mut out = ctx.run_ui(input, |ui| {
            let room = Rect::from_min_size(pos2(10.0, 10.0), vec2(64.0, 250.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(room), |ui| {
                let shown = egui::ScrollArea::vertical()
                    .max_height(96.0)
                    .show(ui, |ui| {
                        for name in ["A", "B", "C", "D", "E", "F", "G", "H"] {
                            let r = rail_tile(ui, Face::Cover(name), name, "", false, None);
                            tiles.push((r.rect, r.has_focus()));
                        }
                    });
                inner = shown.inner_rect;
            });
        });
        out.textures_delta.clear();
        (tiles, inner)
    };
    frame(Vec::new());
    for _ in 0..8 {
        frame(vec![key(egui::Key::Tab)]);
        for _ in 0..10 {
            frame(Vec::new());
        }
    }
    let (tiles, inner) = frame(Vec::new());
    let (focused, _) = tiles
        .iter()
        .find(|(_, f)| *f)
        .expect("a tile has the focus");
    assert_eq!(*focused, tiles[7].0, "the last tile is the one focused");
    assert!(
        inner.expand(1.0).contains_rect(*focused),
        "the focused tile {focused:?} is outside the list {inner:?}"
    );
}

#[test]
fn the_search_validates_on_enter_and_the_next_word_takes_the_place_of_the_last() {
    let ctx = egui::Context::default();
    let mut query = String::new();
    let mut frame = |focus: bool, events: Vec<egui::Event>| {
        let input = egui::RawInput {
            events,
            ..Default::default()
        };
        let mut enter = false;
        let mut out = ctx.run_ui(input, |ui| {
            enter = search_field(ui, &mut query, focus, 200.0);
        });
        out.textures_delta.clear();
        (enter, query.clone())
    };
    let text = |t: &str| vec![egui::Event::Text(t.into())];
    frame(true, Vec::new());
    assert_eq!(frame(false, text("tambour")), (false, "tambour".into()));
    let enter = frame(false, vec![key(egui::Key::Enter)]);
    assert_eq!(enter, (true, "tambour".into()), "the word stays");
    frame(false, Vec::new());
    let again = frame(false, vec![key(egui::Key::Enter)]).0;
    assert!(again, "Enter again plays it again");
    frame(false, Vec::new());
    assert_eq!(frame(false, text("rire")).1, "rire");
    // Ctrl+F, with a word already there.
    frame(true, Vec::new());
    assert_eq!(frame(false, text("cri")).1, "cri");
    let escape = frame(false, vec![key(egui::Key::Escape)]);
    assert_eq!(escape, (false, String::new()), "Escape empties it");
    frame(false, Vec::new());
    assert_eq!(frame(false, text("x")).1, "", "and leaves the field");
}
