// The inputs of the mixing page: your voice and the microphones added, one strip each, and the
// noise reduction.

use super::*;

impl App {
    /// The microphones Bruitage mixes in: your voice (unless the filter has it: it is Windows'
    /// own then) and the added ones, a guest or an instrument. One strip each, with its mute, its
    /// volume, its level and the outputs it goes to; a menu adds the next. Only where there is
    /// somewhere to send them besides your headphones.
    pub(super) fn mics(&mut self, ui: &mut Ui, lib: &Library, status: &Status) {
        let s = &lib.settings;
        let exist = s.outputs();
        if !inputs_shown(lib) {
            return;
        }
        let solos = self.core.engine.solo();
        let mut solo_asked: Option<(usize, bool)> = None;

        // Your voice, as Bruitage mixes it in.
        let (mut muted, mut volume, mut voice_sends) =
            (s.mic_muted, s.mix.mic_volume, s.mix.mic_sends);
        if s.cable_device != Cable::Filter && s.mic_enabled {
            let device = if s.mic_device.label.is_empty() {
                "Micro par défaut de Windows"
            } else {
                &s.mic_device.label
            };
            let mut solo = solos[STRIP_VOICE];
            mic_strip(
                ui,
                Strip {
                    name: "Ma voix",
                    hover: device,
                    muted: &mut muted,
                    volume: &mut volume,
                    noise: None,
                    level: self.mic_meter,
                    problem: None,
                    removable: false,
                    sends: &mut voice_sends,
                    exist,
                    solo: &mut solo,
                },
            );
            if solo != solos[STRIP_VOICE] {
                solo_asked = Some((STRIP_VOICE, solo));
            }
        }

        let mut mics = s.mix.extra_mics.clone();
        let (mut remove, mut added) = (None, false);
        for (i, m) in mics.iter_mut().enumerate() {
            let name = if m.device.label.is_empty() {
                &m.device.id
            } else {
                &m.device.label
            };
            // Gone, or one that cannot be used here: the main one, or one with the filter.
            let problem = if resolve_device(&status.inputs, &m.device).is_none() {
                Some("Débranché")
            } else if resolve_device(&status.extra_choices, &m.device).is_none() {
                Some(if s.cable_device == Cable::Filter {
                    "Ce micro a le filtre : le mélanger ici ferait une boucle."
                } else {
                    "C’est déjà ton micro principal."
                })
            } else {
                None
            };
            let mut solo = solos[STRIP_EXTRA + i];
            let removed = mic_strip(
                ui,
                Strip {
                    name,
                    hover: name,
                    muted: &mut m.muted,
                    volume: &mut m.volume,
                    noise: Some(&mut m.noise),
                    level: self.extra_meters[i],
                    problem,
                    removable: true,
                    sends: &mut m.sends,
                    exist,
                    solo: &mut solo,
                },
            );
            if solo != solos[STRIP_EXTRA + i] {
                solo_asked = Some((STRIP_EXTRA + i, solo));
            }
            if removed {
                remove = Some(i);
            }
        }
        let used: Vec<String> = mics
            .iter()
            .filter_map(|m| resolve_device(&status.inputs, &m.device))
            .collect();
        let free: Vec<&String> = status
            .extra_choices
            .iter()
            .filter(|n| !used.contains(n))
            .collect();
        let full = mics.len() >= MAX_EXTRA_MICS;
        let first = mics.is_empty();
        add_card(ui, "Micro en plus", |ui| {
            if full {
                hint(ui, &format!("{MAX_EXTRA_MICS} au maximum."));
            } else if free.is_empty() {
                hint(ui, "Aucun autre micro n’est branché.");
            } else {
                if first {
                    hint(ui, "Un invité, un instrument : mélangé à ta voix.");
                }
                combo("add_extra_mic")
                    .selected_text("Ajouter…")
                    .width(ui.available_width())
                    .show_ui(ui, |ui| {
                        for name in free {
                            if ui.selectable_label(false, name).clicked() {
                                mics.push(ExtraMic::new(name));
                                added = true;
                            }
                        }
                    });
            }
        });
        if let Some((strip, on)) = solo_asked {
            self.core.engine.set_solo(strip, on);
        }
        // A microphone to open or to close, a noise reduction to start, or a change of where it
        // goes (it is only opened while it reaches an output that runs): the streams are
        // rebuilt. A volume or a mute rebuilds nothing.
        let rebuild = added
            || remove.is_some()
            || voice_sends != s.mix.mic_sends
            || mics
                .iter()
                .zip(&s.mix.extra_mics)
                .any(|(now, before)| now.noise != before.noise || now.sends != before.sends);
        if let Some(i) = remove {
            mics.remove(i);
            // The strips after it move up: none keeps a solo that was not its own.
            for k in i..MAX_EXTRA_MICS {
                self.core.engine.set_solo(STRIP_EXTRA + k, false);
            }
        }
        if mics == s.mix.extra_mics
            && (muted, volume, voice_sends) == (s.mic_muted, s.mix.mic_volume, s.mix.mic_sends)
        {
            return;
        }
        let volume = (volume * 100.0).round() / 100.0;
        self.core.change(|lib| {
            lib.settings.mic_muted = muted;
            lib.settings.mix.mic_volume = volume;
            lib.settings.mix.mic_sends = voice_sends;
            lib.settings.mix.extra_mics = mics;
        });
        if rebuild {
            self.core.configure_audio();
        } else {
            self.core.refresh_levels();
        }
    }
    /// Whether your voice is cleaned of the noise around you: one click to change.
    pub(super) fn noise_row(&mut self, ui: &mut Ui, lib: &Library) {
        let s = &lib.settings;
        let mut on = s.mix.mic_noise_suppression;
        // With a virtual cable, nothing to clean if your voice is not mixed in.
        let applies = match &s.cable_device {
            Cable::Filter => true,
            Cable::Device(_) => s.mic_enabled,
            Cable::Off | Cable::Unset => false,
        };
        let name = "Réduire le bruit de ma voix";
        let changed = ui
            .horizontal(|ui| {
                ui.label(RichText::new(name).color(if applies { TEXT } else { TEXT_3 }));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_enabled(applies, |ui: &mut Ui| switch(ui, &mut on, name))
                        .on_hover_text(
                            "Ventilateur, clavier, souffle : le micro se ferme quand tu ne parles pas. Sa force se règle dans les réglages.",
                        )
                        .on_disabled_hover_text(
                            "Ta voix ne passe pas par Bruitage : voir les réglages",
                        )
                        .changed()
                })
                .inner
            })
            .inner;
        if changed {
            self.core
                .edit(|lib| lib.settings.mix.mic_noise_suppression = on);
            self.core.save();
            self.core.configure_audio();
        }
    }
}

/// Whether the inputs are mixed at all: only where there is somewhere to send them besides your
/// headphones.
pub(super) fn inputs_shown(lib: &Library) -> bool {
    let exist = lib.settings.outputs();
    (0..BUSES).any(|b| b != MONITOR && exist.has(b))
}
/// One microphone, as a strip: its mute, its name, its volume, and its level, or what is wrong
/// with it.
struct Strip<'a> {
    name: &'a str,
    hover: &'a str,
    muted: &'a mut bool,
    volume: &'a mut f64,
    /// The noise reduction of an added microphone; yours has its own switch, above.
    noise: Option<&'a mut bool>,
    level: f32,
    problem: Option<&'a str>,
    removable: bool,
    sends: &'a mut Sends,
    exist: Sends,
    solo: &'a mut bool,
}

/// Draws the strip; true when its remove button was clicked.
fn mic_strip(ui: &mut Ui, strip: Strip) -> bool {
    let Strip {
        name,
        hover,
        muted,
        volume,
        noise,
        level,
        problem,
        removable,
        sends,
        exist,
        solo,
    } = strip;
    let mut removed = false;
    strip_frame(ui, STRIP_INNER, |ui| {
        strip_header(ui, I_MIC, ACCENT, name, hover, problem.is_some(), |ui| {
            if letter_button(ui, "S", *solo, SOLO_TIP).clicked() {
                *solo = !*solo;
            }
        });
        strip_note_with(ui, hover, TEXT_3, NOTE_H, |ui| {
            if removable && icon_button(ui, I_CLOSE, "Retirer ce micro", false).clicked() {
                removed = true;
            }
        });
        send_buttons(ui, sends, exist, name);
        let mut v = *volume as f32;
        let shown = if problem.is_some() { 0.0 } else { level };
        let tip = if *muted {
            "Remettre ce micro"
        } else {
            "Couper ce micro"
        };
        let (moved, mute) = fader_block(ui, &mut v, shown, name, TEXT_2, Some((*muted, tip)));
        if moved {
            *volume = f64::from(v);
        }
        if mute {
            *muted = !*muted;
        }
        match (problem, noise) {
            (Some(reason), _) => {
                ui.add(Label::new(RichText::new(reason).size(11.5).color(DANGER)).wrap());
            }
            (None, Some(noise)) => {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Bruit").color(TEXT_2).size(12.0));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        switch(ui, noise, "Réduire le bruit de ce micro").on_hover_text(
                            "Réduire le bruit. Pour une voix : le micro se ferme quand personne ne parle. Sur un instrument, il couperait le son.",
                        );
                    });
                });
            }
            (None, None) => {}
        }
    });
    removed
}
