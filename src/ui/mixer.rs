// The mixing console, a page of its own (panel.rs draws it): where each source goes, how loud it is, and the
// outputs it goes to. One strip per source, one row per output, as on a hardware mixer. The
// strips of your voice, the added microphones and the application are in panel.rs; what they
// share is here.
use eframe::egui::{
    self, Align, Frame, Label, Layout, Margin, Response, RichText, Stroke, Ui, vec2,
};

use super::App;
use super::theme::*;
use super::widgets::*;
use crate::audio::engine::Status;
use crate::audio::mixer::{
    BUSES, CABLE, FIRST_ADDED, MONITOR, STRIP_APP, STRIP_EXTRA, STRIP_SOUNDS, STRIP_VOICE, STRIPS,
};
use crate::model::{Cable, Device, Library, MAX_OUTPUTS, Sends, resolve_device};

/// What the buttons that send a source to an output say.
const SHORT: [&str; BUSES] = ["Moi", "Autres", "S3", "S4"];
/// What the outputs are called.
const LONG: [&str; BUSES] = ["Mon casque", "Les autres", "Sortie 3", "Sortie 4"];

pub(super) const SOLO_TIP: &str =
    "Écouter seule au casque. Ce que les autres entendent ne change pas.";

/// A level, kept a moment so that a meter falls slowly.
fn smooth(meter: &mut f32, level: f32) {
    *meter = level.max(*meter * 0.82);
    if *meter < 1e-3 {
        // -60 dBFS, the meter's floor: below, nothing to draw again.
        *meter = 0.0;
    }
}

/// A small square button with a letter on it ("S" for solo, "M" for mute).
pub(super) fn letter_button(ui: &mut Ui, text: &str, on: bool, tip: &str) -> Response {
    ui.add(
        egui::Button::new(RichText::new(text).family(strong()))
            .selected(on)
            .min_size(vec2(28.0, 28.0)),
    )
    .on_hover_text(tip)
}

/// The width of a strip, inside its margins, and its height: all the strips are as tall as
/// each other, so that their faders line up.
pub(super) const STRIP_INNER: f32 = 108.0;
const STRIP_H: f32 = 372.0;
pub(super) const FADER_H: f32 = 170.0;
/// A send button, and the room kept for the buttons of a strip: two rows of two.
const SEND_W: f32 = 52.0;
const SENDS_H: f32 = 52.0;

/// One strip of the console: a column with a fixed width and height. `live` outlines it.
pub(super) fn strip_frame(ui: &mut Ui, inner: f32, live: bool, content: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(SURFACE_2)
        .stroke(Stroke::new(1.0, if live { ACCENT } else { LINE }))
        .corner_radius(RADIUS)
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            ui.set_width(inner);
            ui.set_min_height(STRIP_H);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                content(ui);
            });
        });
}

/// The card that ends a row of strips: what adds one.
pub(super) fn add_card(ui: &mut Ui, title: &str, content: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0, LINE))
        .corner_radius(RADIUS)
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            ui.set_width(STRIP_INNER);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.label(RichText::new(title).family(strong()).color(TEXT_2));
                content(ui);
            });
        });
}

/// The name of a strip, with what goes at its right (a button) in a line of one height.
pub(super) fn strip_header(
    ui: &mut Ui,
    name: &str,
    tip: &str,
    dim: bool,
    trailing: impl FnOnce(&mut Ui),
) {
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 28.0),
        Layout::right_to_left(Align::Center),
        |ui| {
            trailing(ui);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let color = if dim { TEXT_3 } else { TEXT };
                ui.add(Label::new(RichText::new(name).family(strong()).color(color)).truncate())
                    .on_hover_text(tip);
            });
        },
    );
}

/// A button that sends a source to one output, or stops sending it.
fn send_button(ui: &mut Ui, bus: usize, on: bool, source: &str) -> Response {
    let state = if on { "envoyé à" } else { "pas envoyé à" };
    ui.add_sized(
        vec2(SEND_W, 24.0),
        egui::Button::new(RichText::new(SHORT[bus]).size(12.0)).selected(on),
    )
    .on_hover_text(format!("{source} : {state} {}", LONG[bus].to_lowercase()))
}

/// One button per output that exists, two to a row, in the room kept for them: each sends the
/// source there, or stops. True if one was clicked. An output that does not exist keeps what was
/// asked of it, for when it does.
pub(super) fn send_buttons(ui: &mut Ui, sends: &mut Sends, exist: Sends, source: &str) -> bool {
    let mut clicked = false;
    let buses: Vec<usize> = (0..BUSES).filter(|&b| exist.has(b)).collect();
    ui.allocate_ui(vec2(ui.available_width(), SENDS_H), |ui| {
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        for pair in buses.chunks(2) {
            ui.horizontal(|ui| {
                for &bus in pair {
                    let on = sends.has(bus);
                    if send_button(ui, bus, on, source).clicked() {
                        sends.set(bus, !on);
                        clicked = true;
                    }
                }
            });
        }
    });
    clicked
}

/// The fader of a strip, its meter beside it, and what it is set to under it. True when the
/// fader moved.
pub(super) fn fader_block(ui: &mut Ui, volume: &mut f32, level: f32, name: &str) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        ui.add_space(((ui.available_width() - 36.0 - 10.0 - 12.0) / 2.0 - 10.0).max(0.0));
        changed = vfader(ui, volume, 0.0..=2.0, FADER_H, &format!("Volume : {name}")).changed();
        vmeter(ui, level, FADER_H, &format!("Niveau : {name}"));
    });
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(pct(*volume)).color(TEXT_3).size(12.0));
    });
    changed
}

/// The mute and the solo buttons of a strip, centered; each is there or not. Gives which was
/// clicked: (mute, solo).
pub(super) fn ms_row(ui: &mut Ui, mute: Option<(bool, &str)>, solo: Option<bool>) -> (bool, bool) {
    let (mut m, mut s) = (false, false);
    let n = f32::from(mute.is_some()) + f32::from(solo.is_some());
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let room = ui.available_width() - n * 28.0 - (n - 1.0).max(0.0) * 6.0;
        ui.add_space((room / 2.0 - 6.0).max(0.0));
        if let Some((on, tip)) = mute {
            m = letter_button(ui, "M", on, tip).clicked();
        }
        if let Some(on) = solo {
            s = letter_button(ui, "S", on, SOLO_TIP).clicked();
        }
    });
    (m, s)
}

impl App {
    /// Reads every level once per frame, so that all the meters show the same moment.
    pub(super) fn read_meters(&mut self) {
        let engine = self.core.engine.clone();
        smooth(&mut self.mic_meter, engine.take_mic_level());
        for (meter, level) in self.extra_meters.iter_mut().zip(engine.take_extra_levels()) {
            smooth(meter, level);
        }
        smooth(&mut self.sounds_meter, engine.take_sounds_level());
        smooth(&mut self.app_meter, engine.take_app_level());
        for (bus, meter) in self.out_meters.iter_mut().enumerate() {
            smooth(meter, engine.take_level(bus));
        }
        // The card at the top of the column shows what the others hear.
        self.meter = self.out_meters[CABLE];
    }

    /// A solo on a strip that is not drawn (a microphone removed, the application cut) would keep
    /// your headphones silent with nothing on screen to undo it: it ends with the strip.
    pub(super) fn release_hidden_solos(&self, lib: &Library) {
        let s = &lib.settings;
        let exist = s.outputs();
        let somewhere = (0..BUSES).any(|b| b != MONITOR && exist.has(b));
        let mut visible = [false; STRIPS];
        visible[STRIP_SOUNDS] = true;
        visible[STRIP_VOICE] = somewhere && s.mic_enabled && s.cable_device != Cable::Filter;
        for i in 0..s.extra_mics.len() {
            visible[STRIP_EXTRA + i] = somewhere;
        }
        visible[STRIP_APP] = self.core.app_source().is_some();
        let solo = self.core.engine.solo();
        for (strip, (&on, &seen)) in solo.iter().zip(&visible).enumerate() {
            if on && !seen {
                self.core.engine.set_solo(strip, false);
            }
        }
    }

    /// While a solo is on, your headphones play only what is soloed: said, with the way out.
    pub(super) fn solo_notice(&mut self, ui: &mut Ui) {
        if !self.core.engine.solo().iter().any(|&on| on) {
            return;
        }
        ui.horizontal(|ui| {
            hint(ui, "Solo : au casque, tu n’entends que ce qui est en solo.");
            if ui.button("Tout écouter").clicked() {
                for strip in 0..STRIPS {
                    self.core.engine.set_solo(strip, false);
                }
            }
        });
    }

    /// The sounds Bruitage plays: a fader in each output, each with its button, and which outputs
    /// they reach.
    pub(super) fn sounds_strip(&mut self, ui: &mut Ui, lib: &Library) {
        let s = &lib.settings;
        let exist = s.outputs();
        let buses: Vec<usize> = (0..BUSES).filter(|&b| exist.has(b)).collect();
        let solo = self.core.engine.solo()[STRIP_SOUNDS];
        let mut sends = s.sounds_sends;
        let mut levels: [f32; BUSES] = std::array::from_fn(|bus| {
            (match bus {
                MONITOR => s.monitor_volume,
                CABLE => s.cable_volume,
                _ => s.out_volume[bus - FIRST_ADDED],
            }) as f32
        });
        let (mut clicked, mut dragged, mut soloed) = (false, false, false);
        let meter_level = self.sounds_meter;
        let n = buses.len() as f32;
        let inner = n * SEND_W + (n - 1.0).max(0.0) * 4.0 + 8.0 + 12.0;
        strip_frame(ui, inner, false, |ui| {
            strip_header(ui, "Sons", "Les sons que Bruitage joue", false, |ui| {
                soloed = letter_button(ui, "S", solo, SOLO_TIP).clicked();
            });
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for &bus in &buses {
                    ui.vertical(|ui| {
                        ui.set_width(SEND_W);
                        ui.spacing_mut().item_spacing.y = 6.0;
                        let on = sends.has(bus);
                        if send_button(ui, bus, on, "Les sons").clicked() {
                            sends.set(bus, !on);
                            clicked = true;
                        }
                        // The room of the second row of buttons that the other strips have.
                        ui.add_space(SENDS_H - 24.0 - 6.0);
                        ui.vertical_centered(|ui| {
                            let name = format!("Volume des sons : {}", LONG[bus].to_lowercase());
                            dragged |=
                                vfader(ui, &mut levels[bus], 0.0..=2.0, FADER_H, &name).changed();
                            let text = RichText::new(pct(levels[bus])).color(TEXT_3).size(12.0);
                            ui.label(text);
                        });
                    });
                }
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.add_space(SENDS_H + 6.0);
                    vmeter(ui, meter_level, FADER_H, "Niveau des sons");
                });
            });
        });
        if soloed {
            self.core.engine.set_solo(STRIP_SOUNDS, !solo);
        }
        if !clicked && !dragged {
            return;
        }
        let round = |v: f32| f64::from((v * 100.0).round() / 100.0);
        self.core.edit(|lib| {
            let s = &mut lib.settings;
            s.sounds_sends = sends;
            s.monitor_volume = round(levels[MONITOR]);
            s.cable_volume = round(levels[CABLE]);
            for (i, v) in s.out_volume.iter_mut().enumerate() {
                *v = round(levels[FIRST_ADDED + i]);
            }
        });
        self.core.save();
        self.core.refresh_levels();
    }

    /// The outputs: a strip each, with its fader, its mute, its level, and the device it plays
    /// on. The headphones and the others are always there (the others once a filter or a cable
    /// is set); more can be added, for a stream or for speakers.
    pub(super) fn outputs_section(&mut self, ui: &mut Ui, lib: &Library, status: &Status) {
        let s = &lib.settings;
        let exist = s.outputs();
        let muted = self.core.engine.output_muted();
        let mut volumes: [f32; BUSES] = s.bus_volume.map(|v| v as f32);
        let (mut dragged, mut toggled, mut removed) = (false, None, None);
        for bus in (0..BUSES).filter(|&b| exist.has(b)) {
            let device = output_device(s, status, bus);
            let level = self.out_meters[bus];
            strip_frame(ui, STRIP_INNER, false, |ui| {
                strip_header(ui, LONG[bus], LONG[bus], false, |ui| {
                    if bus >= FIRST_ADDED
                        && icon_button(ui, I_CLOSE, "Retirer cette sortie", false).clicked()
                    {
                        removed = Some(bus - FIRST_ADDED);
                    }
                });
                ui.allocate_ui(vec2(ui.available_width(), SENDS_H), |ui| match &device {
                    Ok(name) => {
                        let line = Label::new(RichText::new(name).color(TEXT_3).size(11.5));
                        ui.add(line.wrap());
                    }
                    Err(reason) => {
                        ui.add(Label::new(RichText::new(reason).color(DANGER).size(11.5)).wrap());
                    }
                });
                let name = LONG[bus].to_lowercase();
                dragged |= fader_block(ui, &mut volumes[bus], level, &name);
                let tip = if muted[bus] {
                    "Remettre cette sortie"
                } else {
                    "Couper cette sortie"
                };
                if ms_row(ui, Some((muted[bus], tip)), None).0 {
                    toggled = Some(bus);
                }
            });
        }
        self.add_output(ui, lib, status);
        if let Some(bus) = toggled {
            self.core.engine.set_output_muted(bus, !muted[bus]);
        }
        if let Some(slot) = removed {
            self.core.set_output(slot, None);
        }
        if dragged {
            self.core.edit(|lib| {
                for (v, new) in lib.settings.bus_volume.iter_mut().zip(volumes) {
                    *v = f64::from((new * 100.0).round() / 100.0);
                }
            });
            self.core.save();
            self.core.refresh_levels();
        }
    }

    /// The menu that adds an output: any device that is not already one.
    fn add_output(&mut self, ui: &mut Ui, lib: &Library, status: &Status) {
        let s = &lib.settings;
        let Some(slot) = s.extra_outputs.iter().position(Option::is_none) else {
            add_card(ui, "Sortie en plus", |ui| {
                hint(ui, &format!("{MAX_OUTPUTS} au maximum."));
            });
            return;
        };
        let used = devices_in_use(s, status);
        let free: Vec<&String> = status
            .outputs
            .iter()
            .filter(|n| !used.contains(n))
            .collect();
        let mut added = None;
        add_card(ui, "Sortie en plus", |ui| {
            if free.is_empty() {
                hint(ui, "Aucune autre sortie audio n’est branchée.");
                return;
            }
            combo("add_output")
                .selected_text("Ajouter…")
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    for name in free {
                        if ui.selectable_label(false, name).clicked() {
                            added = Some(Device::named(name));
                        }
                    }
                });
        });
        if let Some(device) = added {
            self.core.set_output(slot, Some(device));
        }
    }
}

/// The devices the outputs play on now, by name.
fn devices_in_use(s: &crate::model::Settings, status: &Status) -> Vec<String> {
    let mut used = vec![];
    // The headphones: the device chosen, else the one Windows uses.
    used.push(
        resolve_device(&status.outputs, &s.monitor_device)
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| status.default_output.clone()),
    );
    if let Cable::Device(d) = &s.cable_device {
        used.extend(resolve_device(&status.outputs, d));
    }
    used.extend(
        s.extra_outputs
            .iter()
            .flatten()
            .filter_map(|d| resolve_device(&status.outputs, d)),
    );
    used
}

/// What to say under an output's name: the device it plays on, or what is wrong with it.
fn output_device(
    s: &crate::model::Settings,
    status: &Status,
    bus: usize,
) -> Result<String, String> {
    let gone = || Err("Débranchée".to_string());
    let name = |d: &Device| {
        if d.label.is_empty() {
            d.id.clone()
        } else {
            d.label.clone()
        }
    };
    match bus {
        MONITOR => Ok(match resolve_device(&status.outputs, &s.monitor_device) {
            Some(n) if !n.is_empty() => n,
            _ if status.default_output.is_empty() => "Sortie par défaut de Windows".to_string(),
            _ => format!("{} (par défaut)", status.default_output),
        }),
        CABLE => match &s.cable_device {
            Cable::Filter => Ok("Ton micro, avec le filtre".to_string()),
            Cable::Device(d) if resolve_device(&status.outputs, d).is_some() => Ok(name(d)),
            Cable::Device(_) => gone(),
            Cable::Off | Cable::Unset => Ok(String::new()),
        },
        _ => match &s.extra_outputs[bus - FIRST_ADDED] {
            Some(d) if resolve_device(&status.outputs, d).is_none() => gone(),
            Some(d) if !status.running[bus] => Err(format!(
                "{} : déjà prise par une autre sortie, ou inaccessible",
                name(d)
            )),
            Some(d) => Ok(name(d)),
            None => Ok(String::new()),
        },
    }
}
