// The column on the right: whether the others hear you, what plays now, the volumes, and what
// goes into your microphone. Nothing here is shown that does not apply: no list of what plays
// while nothing does, no settings of an application that is not sent.
use std::borrow::Cow;

use eframe::egui::{
    self, Align, Frame, Label, Layout, Margin, RichText, ScrollArea, Stroke, Ui, vec2,
};

use super::App;
use super::mixer::{SOLO_TIP, letter_button, send_buttons};
use super::theme::*;
use super::widgets::*;
use crate::audio::engine::Status;
use crate::audio::loopback;
use crate::audio::mixer::{BUSES, CABLE, STRIP_APP, STRIP_EXTRA, STRIP_VOICE, VoiceInfo};
use crate::model::{
    Cable, ExtraMic, FilterStatus, GlobalAction, Library, MAX_EXTRA_MICS, Sends, format_time,
    is_virtual_cable, resolve_device,
};
use crate::state::lock;

/// Who hears the sounds, as the window tells it.
#[derive(Debug, PartialEq)]
pub(super) enum Sending {
    /// The others hear them.
    Live,
    /// Chosen so: only you do. Not a fault.
    Local,
    /// Chosen in the mixing: the sounds are not sent to the others, whatever else is.
    SoundsOff,
    /// Chosen in the mixing: the output to the others is muted, and with it everything.
    Muted,
    /// Not set up, or broken: what to tell, and whether a virtual cable is worth offering.
    Problem {
        reason: Cow<'static, str>,
        download: bool,
    },
}

/// `filter`: what the filter reports, once known. `running`: the bus to the others is open.
pub(super) fn sending(
    cable: &Cable,
    filter: Option<&FilterStatus>,
    running: bool,
    outputs: &[String],
) -> Sending {
    if *cable == Cable::Filter {
        return match filter {
            Some(s) if s.ok && s.installed.is_empty() => Sending::Problem {
                reason: "Le filtre micro n’est pas installé.".into(),
                download: false,
            },
            _ => Sending::Live,
        };
    }
    // No audio device yet (or at all): nothing to say.
    if running || outputs.is_empty() {
        return Sending::Live;
    }
    if *cable == Cable::Off {
        return Sending::Local;
    }
    let cable_around = outputs.iter().any(|n| is_virtual_cable(n));
    // Chosen, and gone: unplugged, or uninstalled. Not the same as never having chosen.
    if let Cable::Device(d) = cable
        && resolve_device(outputs, d).is_none()
    {
        // Saved ids can be opaque (the Electron version kept hashes): the label is the name then.
        let name = if d.label.is_empty() { &d.id } else { &d.label };
        return Sending::Problem {
            reason: format!("Le câble « {name} » est introuvable : est-il branché, ou installé ?")
                .into(),
            download: (is_virtual_cable(&d.id) || is_virtual_cable(&d.label)) && !cable_around,
        };
    }
    if cable_around {
        Sending::Problem {
            reason: "L’envoi aux autres est désactivé.".into(),
            download: false,
        }
    } else {
        Sending::Problem {
            reason: "Aucun envoi n’est réglé : le filtre micro, ou un câble virtuel.".into(),
            download: true,
        }
    }
}

/// What the mixing adds to a link that works: the others may still hear nothing of the sounds,
/// or nothing at all. The card must not say they hear you.
pub(super) fn refined(state: Sending, sounds_sent: bool, muted: bool) -> Sending {
    match state {
        Sending::Live if muted => Sending::Muted,
        Sending::Live if !sounds_sent => Sending::SoundsOff,
        other => other,
    }
}

impl App {
    pub(super) fn sending_state(&self, lib: &Library, status: &Status) -> Sending {
        let filter = lock(&self.core.filter);
        let state = sending(
            &lib.settings.cable_device,
            filter.status.as_ref(),
            status.running[CABLE],
            &status.outputs,
        );
        let muted = self.core.engine.output_muted()[CABLE];
        refined(state, lib.settings.sounds_sends.has(CABLE), muted)
    }

    pub(super) fn micro_panel(
        &mut self,
        ui: &mut Ui,
        lib: &Library,
        status: &Status,
        voices: &[VoiceInfo],
        state: &Sending,
    ) {
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            self.read_meters();
            self.status_card(ui, lib, state);
            self.now_playing(ui, voices);
            self.mixing(ui, lib, status);
            self.outputs_section(ui, lib, status);
        });
    }

    /// The one thing to know first: do the others hear your sounds?
    fn status_card(&mut self, ui: &mut Ui, lib: &Library, state: &Sending) {
        let (fill, line) = match state {
            Sending::Problem { .. } | Sending::Muted => (ACCENT_SOFT, ACCENT),
            _ => (SURFACE_2, LINE),
        };
        Frame::new()
            .fill(fill)
            .stroke(Stroke::new(1.0, line))
            .corner_radius(RADIUS)
            .inner_margin(Margin::same(14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 10.0;
                let (icon, tint, title, text): (_, _, _, &str) = match state {
                    Sending::Live => (
                        I_CHECK,
                        OK,
                        "Les autres t’entendent",
                        "Tes sons passent dans ton micro.",
                    ),
                    Sending::Local => (
                        I_HEADPHONES,
                        TEXT_2,
                        "Seulement dans ton casque",
                        "Rien n’est envoyé aux autres.",
                    ),
                    Sending::SoundsOff => (
                        I_HEADPHONES,
                        TEXT_2,
                        "Tes sons restent chez toi",
                        "Ils ne vont pas aux autres : « Autres » est éteint dans la bande Sons.",
                    ),
                    Sending::Muted => (
                        I_WARNING,
                        ACCENT,
                        "Les autres ne t’entendent pas",
                        "La sortie « Les autres » est coupée.",
                    ),
                    Sending::Problem { reason, .. } => {
                        (I_WARNING, ACCENT, "Toi seul entends les sons", reason)
                    }
                };
                ui.horizontal_top(|ui| {
                    ui.add_sized(
                        vec2(22.0, 22.0),
                        Label::new(RichText::new(icon).font(icon_font(18.0)).color(tint)),
                    );
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(RichText::new(title).family(strong()).size(15.0).color(TEXT));
                        ui.add(Label::new(RichText::new(text).size(13.0).color(TEXT_2)).wrap());
                    });
                });
                match state {
                    Sending::Live => self.listen_row(ui, lib),
                    Sending::Local => {
                        if ui.button("Changer").clicked() {
                            self.open_settings();
                        }
                    }
                    Sending::SoundsOff => {
                        if primary(ui, "Les envoyer aux autres").clicked() {
                            self.core
                                .edit(|lib| lib.settings.sounds_sends.set(CABLE, true));
                            self.core.save();
                            self.core.configure_audio();
                        }
                    }
                    Sending::Muted => {
                        if primary(ui, "Remettre la sortie").clicked() {
                            self.core.engine.set_output_muted(CABLE, false);
                        }
                    }
                    Sending::Problem { download, .. } => {
                        ui.horizontal_wrapped(|ui| {
                            if primary(ui, "Régler").clicked() {
                                self.open_settings();
                            }
                            if *download && ui.button("Obtenir VB-Cable").clicked() {
                                crate::open_url("https://vb-audio.com/Cable/");
                            }
                        });
                    }
                }
            });
    }

    /// The level sent to the others, and the switch to hear it yourself.
    fn listen_row(&mut self, ui: &mut Ui, lib: &Library) {
        let listening = self.core.listening();
        let sending = !matches!(lib.settings.cable_device, Cable::Off | Cable::Unset);
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 32.0),
            Layout::right_to_left(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let listen = ui
                    .add_enabled(
                        sending,
                        egui::Button::new("M’écouter")
                            .selected(listening)
                            .min_size(vec2(0.0, 32.0)),
                    )
                    .on_hover_text(
                        "Entends au casque ce que les autres reçoivent, ta voix comprise",
                    );
                if listen.clicked() {
                    self.core.set_listening(!listening);
                }
                meter(ui, self.meter, "Niveau envoyé aux autres");
            },
        );
    }

    /// What plays, newest first, and the button that stops it all. Only while something plays,
    /// or while an application is sent (stopping all cuts it too).
    fn now_playing(&mut self, ui: &mut Ui, voices: &[VoiceInfo]) {
        if voices.is_empty() && self.core.app_source().is_none() {
            return;
        }
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            heading(ui, "En cours");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let stop = ui.add(
                    egui::Button::new(
                        RichText::new("Tout arrêter")
                            .family(strong())
                            .color(ACCENT_TEXT),
                    )
                    .fill(DANGER)
                    .stroke(Stroke::new(1.0, DANGER))
                    .min_size(vec2(0.0, 28.0)),
                );
                if stop
                    .on_hover_text(self.global_hint(GlobalAction::StopAll))
                    .clicked()
                {
                    self.core.stop_all();
                }
            });
        });
        for v in voices.iter().rev() {
            self.voice_card(ui, v);
        }
    }

    /// A sound that plays: its title, how far it is, pause and stop. The "…" opens the rest:
    /// position, volume, speed, loop.
    fn voice_card(&mut self, ui: &mut Ui, v: &VoiceInfo) {
        let engine = self.core.engine.clone();
        let open = self.open_voices.contains(&v.id);
        Frame::new()
            .fill(SURFACE_2)
            .corner_radius(RADIUS)
            .inner_margin(Margin {
                left: 12,
                right: 6,
                top: 6,
                bottom: 10,
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(ui, I_MORE, "Volume, vitesse, boucle", open).clicked()
                            && !self.open_voices.remove(&v.id)
                        {
                            self.open_voices.insert(v.id);
                        }
                        if icon_button(ui, I_STOP, "Arrêter", false).clicked() {
                            engine.stop(v.id);
                        }
                        let (icon, label) = if v.paused {
                            (I_PLAY, "Reprendre")
                        } else {
                            (I_PAUSE, "Pause")
                        };
                        if icon_button(ui, icon, label, false).clicked() {
                            engine.set_paused(v.id, !v.paused);
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            let color = if v.paused { TEXT_3 } else { TEXT };
                            ui.add(
                                Label::new(
                                    RichText::new(&v.title)
                                        .family(strong())
                                        .size(13.0)
                                        .color(color),
                                )
                                .truncate(),
                            );
                        });
                    });
                });
                // Position: dragged locally, sent on release.
                let mut at = self
                    .seeking
                    .get(&v.id)
                    .copied()
                    .unwrap_or(if v.duration > 0.0 {
                        (v.position / v.duration) as f32
                    } else {
                        0.0
                    });
                let name = format!("Position dans {}", v.title);
                ui.horizontal(|ui| {
                    let width = ui.available_width() - 84.0;
                    if open {
                        let r = slider(ui, &mut at, 0.0..=1.0, width, &name);
                        if r.dragged() {
                            self.seeking.insert(v.id, at);
                        } else if r.changed() || r.drag_stopped() {
                            self.seeking.remove(&v.id);
                            engine.seek(v.id, f64::from(at) * v.duration);
                        }
                    } else {
                        progress(ui, at, width, &name);
                    }
                    let time = format!("{} / {}", format_time(v.position), format_time(v.duration));
                    ui.label(RichText::new(time).color(TEXT_3).size(12.0));
                });
                if open {
                    let width = (ui.available_width() - 14.0) / 2.0;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 14.0;
                        ui.vertical(|ui| {
                            let label = format!("Volume : {}", pct(v.volume));
                            ui.label(RichText::new(label).color(TEXT_3).size(12.0));
                            let mut vol = v.volume;
                            if slider(ui, &mut vol, 0.0..=2.0, width, "Volume").changed() {
                                engine.set_volume(v.id, vol);
                            }
                        });
                        ui.vertical(|ui| {
                            let label = format!("Vitesse : {}", rate_label(v.rate));
                            ui.label(RichText::new(label).color(TEXT_3).size(12.0));
                            let mut rate = v.rate;
                            if slider(ui, &mut rate, 0.5..=2.0, width, "Vitesse").changed() {
                                engine.set_rate(v.id, (rate * 20.0).round() / 20.0);
                            }
                        });
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if icon_toggle(ui, I_LOOP, "Boucle", v.looping).clicked() {
                            engine.set_loop(v.id, !v.looping);
                        }
                        let keep = ui.button("Garder ces réglages").on_hover_text(
                            "Garder ce volume et cette vitesse comme réglages du son",
                        );
                        if keep.clicked() {
                            self.keep_voice_settings(v);
                        }
                    });
                }
            });
    }

    fn keep_voice_settings(&mut self, v: &VoiceInfo) {
        let Some(title) = self.core.edit(|lib| {
            let s = lib.sound_mut(&v.sound_id)?;
            s.volume = f64::from((v.volume * 100.0).round() / 100.0);
            s.rate = f64::from((v.rate * 100.0).round() / 100.0);
            Some(s.title.clone())
        }) else {
            return;
        };
        self.core.save();
        self.core.toast(
            format!(
                "Réglages gardés pour « {title} » : {}, {}",
                pct(v.volume),
                rate_label(v.rate)
            ),
            false,
        );
    }

    /// The mixing: one strip per source, each with its volume and its level, and the outputs it
    /// goes to. The sounds, your voice, the added microphones, another application.
    fn mixing(&mut self, ui: &mut Ui, lib: &Library, status: &Status) {
        ui.add_space(12.0);
        heading(ui, "Mixage");
        self.release_hidden_solos(lib);
        self.solo_notice(ui);
        self.sounds_strip(ui, lib);
        ui.add_space(12.0);
        heading(ui, "Mon micro");
        self.noise_row(ui, lib);
        ui.add_space(4.0);
        self.mics(ui, lib, status);
        self.replay_card(ui, lib, status);
    }

    /// The microphones Bruitage mixes in: your voice (unless the filter has it: it is Windows'
    /// own then) and the added ones, a guest or an instrument. One strip each, with its mute, its
    /// volume, its level and the outputs it goes to; a menu adds the next. Only where there is
    /// somewhere to send them besides your headphones.
    fn mics(&mut self, ui: &mut Ui, lib: &Library, status: &Status) {
        let s = &lib.settings;
        let exist = s.outputs();
        if !(0..BUSES).any(|b| b != 0 && exist.has(b)) {
            return;
        }
        let solos = self.core.engine.solo();
        let mut solo_asked: Option<(usize, bool)> = None;

        // Your voice, as Bruitage mixes it in.
        let (mut muted, mut volume, mut voice_sends) = (s.mic_muted, s.mic_volume, s.mic_sends);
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

        let mut mics = s.extra_mics.clone();
        let (mut remove, mut added) = (None, false);
        if mics.is_empty() {
            hint(
                ui,
                "Mélange d’autres micros à ta voix : un invité, un instrument.",
            );
        }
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
        if mics.len() >= MAX_EXTRA_MICS {
            hint(ui, &format!("{MAX_EXTRA_MICS} micros ajoutés au maximum."));
        } else {
            let used: Vec<String> = mics
                .iter()
                .filter_map(|m| resolve_device(&status.inputs, &m.device))
                .collect();
            let free: Vec<&String> = status
                .extra_choices
                .iter()
                .filter(|n| !used.contains(n))
                .collect();
            if free.is_empty() {
                hint(ui, "Aucun autre micro n’est branché.");
            } else {
                combo("add_extra_mic")
                    .selected_text("Ajouter un micro…")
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
        }
        ui.add_space(4.0);
        if let Some((strip, on)) = solo_asked {
            self.core.engine.set_solo(strip, on);
        }
        // A microphone to open or to close, a noise reduction to start, or a change of where it
        // goes (it is only opened while it reaches an output that runs): the streams are
        // rebuilt. A volume or a mute rebuilds nothing.
        let rebuild = added
            || remove.is_some()
            || voice_sends != s.mic_sends
            || mics
                .iter()
                .zip(&s.extra_mics)
                .any(|(now, before)| now.noise != before.noise || now.sends != before.sends);
        if let Some(i) = remove {
            mics.remove(i);
            // The strips after it move up: none keeps a solo that was not its own.
            for k in i..MAX_EXTRA_MICS {
                self.core.engine.set_solo(STRIP_EXTRA + k, false);
            }
        }
        if mics == s.extra_mics
            && (muted, volume, voice_sends) == (s.mic_muted, s.mic_volume, s.mic_sends)
        {
            return;
        }
        let volume = (volume * 100.0).round() / 100.0;
        self.core.edit(|lib| {
            lib.settings.mic_muted = muted;
            lib.settings.mic_volume = volume;
            lib.settings.mic_sends = voice_sends;
            lib.settings.extra_mics = mics;
        });
        self.core.save();
        if rebuild {
            self.core.configure_audio();
        } else {
            self.core.refresh_levels();
        }
    }

    /// Whether your voice is cleaned of the noise around you: one click to change.
    fn noise_row(&mut self, ui: &mut Ui, lib: &Library) {
        let s = &lib.settings;
        let mut on = s.mic_noise_suppression;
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
                .edit(|lib| lib.settings.mic_noise_suppression = on);
            self.core.save();
            self.core.configure_audio();
        }
    }

    /// Another application's sound, sent into the microphone. While one is, its volume, "Garder
    /// 15 s" and the button that cuts it; before, only the choice of one.
    fn replay_card(&mut self, ui: &mut Ui, lib: &Library, status: &Status) {
        let shared = self.core.app_source();
        let s = &lib.settings;
        // Captured only while it goes to an output that runs.
        let can_send = (0..BUSES).any(|b| s.app_sends.has(b) && status.running[b]);
        let (exist, mut sends) = (s.outputs(), s.app_sends);
        Frame::new()
            .fill(SURFACE_2)
            .stroke(Stroke::new(
                1.0,
                if shared.is_some() { ACCENT } else { LINE },
            ))
            .corner_radius(RADIUS)
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 8.0;
                match shared {
                    Some(exe) => self.replay_live(ui, lib, status, &exe),
                    None => self.replay_choice(ui, can_send),
                }
                send_buttons(ui, &mut sends, exist, "L’appli");
            });
        if sends != s.app_sends {
            self.core.edit(|lib| lib.settings.app_sends = sends);
            self.core.save();
            // Captured only while it goes somewhere that runs: the capture may start or stop.
            self.core.configure_audio();
        }
    }

    fn replay_choice(&mut self, ui: &mut Ui, can_send: bool) {
        ui.label(
            RichText::new("Rejouer une appli")
                .family(strong())
                .color(TEXT),
        );
        ui.add(
            Label::new(
                RichText::new("Le son d’une autre appli (musique, jeu) part dans ton micro.")
                    .size(12.0)
                    .color(TEXT_3),
            )
            .wrap(),
        );
        let width = ui.available_width();
        // Cut, and the application still known: one click brings it back.
        if let Some(exe) = self.app_choice.clone().filter(|_| can_send)
            && ui
                .add_sized(
                    vec2(width, 32.0),
                    egui::Button::new(format!("Reprendre {}", loopback::label(&exe))).truncate(),
                )
                .clicked()
        {
            self.core.set_app_source(Some(exe));
        }
        let choose = ui
            .add_enabled(
                can_send,
                egui::Button::new("Choisir une appli…").min_size(vec2(width, 32.0)),
            )
            .on_disabled_hover_text(
                "Aucune sortie prête à la recevoir : règle l’envoi aux autres, en haut de cette colonne, ou choisis où l’envoyer ci-dessous",
            );
        if choose.clicked() {
            self.open_app_picker(ui.ctx());
        }
    }

    fn replay_live(&mut self, ui: &mut Ui, lib: &Library, status: &Status, exe: &str) {
        // The one sent shows with its icon, so it is known at a glance; a click changes it.
        let pid = self.apps.iter().find(|a| a.exe.eq_ignore_ascii_case(exe));
        let icon = self.app_icon(ui.ctx(), exe, pid.map(|a| a.pid));
        let name = loopback::label(exe);
        let (state, color) = if status.app {
            ("En direct", ACCENT)
        } else {
            ("En attente d’un son", TEXT_3)
        };
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(state).size(12.0).color(color));
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let button = match &icon {
                        Some(texture) => egui::Button::image_and_text(
                            egui::Image::new(texture).fit_to_exact_size(vec2(18.0, 18.0)),
                            RichText::new(name).family(strong()),
                        ),
                        None => egui::Button::new(RichText::new(name).family(strong())),
                    }
                    .frame(false);
                    let size = vec2(ui.available_width(), ui.spacing().interact_size.y);
                    if ui
                        .add_sized(size, button.truncate())
                        .on_hover_text("Changer d’appli")
                        .clicked()
                    {
                        self.open_app_picker(ui.ctx());
                    }
                });
            });
        });
        let mut v = lib.settings.app_volume as f32;
        ui.horizontal(|ui| {
            fixed_label(ui, 104.0, RichText::new("Volume").color(TEXT).size(13.0));
            let width = ui.available_width() - 46.0;
            let r = slider(ui, &mut v, 0.0..=2.0, width, "Volume de l’appli");
            if r.changed() {
                let v = (v * 100.0).round() / 100.0;
                self.core.edit(|lib| lib.settings.app_volume = f64::from(v));
                self.core.save();
                self.core.refresh_levels();
            }
            fixed_label(ui, 38.0, RichText::new(pct(v)).color(TEXT_3).size(12.0));
        });
        meter(ui, self.app_meter, "Niveau de l’appli");
        let (muted, solo) = (lib.settings.app_muted, self.core.engine.solo()[STRIP_APP]);
        ui.horizontal(|ui| {
            // Only what is being captured can be kept.
            let keep = ui
                .add_enabled(status.app, egui::Button::new("Garder 15 s"))
                .on_hover_text("Garde les 15 dernières secondes comme un nouveau son")
                .on_disabled_hover_text("Bruitage n’écoute l’appli que pendant qu’elle joue");
            if keep.clicked() {
                self.core.keep_app();
            }
            let cut = ui
                .button("Couper")
                .on_hover_text(self.global_hint(GlobalAction::ToggleApp));
            if cut.clicked() {
                self.core.set_app_source(None);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if letter_button(ui, "S", solo, SOLO_TIP).clicked() {
                    self.core.engine.set_solo(STRIP_APP, !solo);
                }
                let tip = if muted {
                    "Remettre l’appli"
                } else {
                    "Couper l’appli sans la quitter"
                };
                if letter_button(ui, "M", muted, tip).clicked() {
                    self.core.edit(|lib| lib.settings.app_muted = !muted);
                    self.core.save();
                    self.core.refresh_levels();
                }
            });
        });
    }

    pub(super) fn open_app_picker(&mut self, ctx: &egui::Context) {
        self.app_picker = true;
        self.apps = loopback::list();
        self.apps_read = ctx.input(|i| i.time);
    }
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
    Frame::new()
        .fill(SURFACE_2)
        .stroke(Stroke::new(1.0, LINE))
        .corner_radius(RADIUS)
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal(|ui| {
                let label = if *muted {
                    "Remettre ce micro"
                } else {
                    "Couper ce micro"
                };
                if icon_button(ui, if *muted { I_MIC_OFF } else { I_MIC }, label, *muted).clicked()
                {
                    *muted = !*muted;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if removable && icon_button(ui, I_CLOSE, "Retirer ce micro", false).clicked() {
                        removed = true;
                    }
                    if letter_button(ui, "S", *solo, SOLO_TIP).clicked() {
                        *solo = !*solo;
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let color = if problem.is_some() { TEXT_3 } else { TEXT };
                        ui.add(Label::new(RichText::new(name).color(color)).truncate())
                            .on_hover_text(hover);
                    });
                });
            });
            ui.horizontal(|ui| {
                let mut v = *volume as f32;
                let width = ui.available_width() - 46.0;
                if slider(ui, &mut v, 0.0..=2.0, width, "Volume de ce micro").changed() {
                    *volume = f64::from(v);
                }
                fixed_label(
                    ui,
                    38.0,
                    RichText::new(pct(*volume as f32)).color(TEXT_3).size(12.0),
                );
            });
            match problem {
                Some(reason) => hint(ui, reason),
                None => {
                    meter(ui, level, "Niveau de ce micro");
                }
            }
            send_buttons(ui, sends, exist, name);
            if let Some(noise) = noise {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Réduire le bruit").color(TEXT_2).size(12.5));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        switch(ui, noise, "Réduire le bruit de ce micro").on_hover_text(
                            "Pour une voix : le micro se ferme quand personne ne parle. Sur un instrument, il couperait le son.",
                        );
                    });
                });
            }
        });
    removed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Device;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_filter_is_a_problem_only_when_known_to_be_missing() {
        let missing = FilterStatus {
            ok: true,
            ..Default::default()
        };
        let installed = FilterStatus {
            ok: true,
            installed: names(&["Micro"]),
            ..Default::default()
        };
        let unknown = FilterStatus::default(); // the check itself failed
        let out = names(&["Casque"]);
        assert!(matches!(
            sending(&Cable::Filter, Some(&missing), false, &out),
            Sending::Problem {
                download: false,
                ..
            }
        ));
        assert_eq!(
            sending(&Cable::Filter, Some(&installed), false, &out),
            Sending::Live
        );
        assert_eq!(
            sending(&Cable::Filter, Some(&unknown), false, &out),
            Sending::Live
        );
        assert_eq!(sending(&Cable::Filter, None, false, &out), Sending::Live);
    }

    #[test]
    fn the_card_never_says_the_others_hear_you_when_the_mixing_says_otherwise() {
        // A link that works, and a mixing that keeps the others from the sounds, or from all.
        assert_eq!(refined(Sending::Live, true, false), Sending::Live);
        assert_eq!(refined(Sending::Live, false, false), Sending::SoundsOff);
        assert_eq!(refined(Sending::Live, true, true), Sending::Muted);
        assert_eq!(refined(Sending::Live, false, true), Sending::Muted);
        // What is already a problem, or a choice, says what it said.
        assert_eq!(refined(Sending::Local, false, true), Sending::Local);
        let problem = Sending::Problem {
            reason: "x".into(),
            download: false,
        };
        assert_eq!(
            refined(problem, false, true),
            Sending::Problem {
                reason: "x".into(),
                download: false,
            }
        );
    }

    #[test]
    fn a_cable_is_a_problem_unless_it_runs_or_it_was_turned_off_on_purpose() {
        let plain = names(&["Haut-parleurs"]);
        let with_cable = names(&["Haut-parleurs", "CABLE Input (VB-Audio Virtual Cable)"]);
        // Running: all well.
        assert_eq!(sending(&Cable::Unset, None, true, &plain), Sending::Live);
        // No device list yet: nothing to say.
        assert_eq!(sending(&Cable::Unset, None, false, &[]), Sending::Live);
        // Never chosen, no cable around: say what to do, offer the cable.
        assert!(matches!(
            sending(&Cable::Unset, None, false, &plain),
            Sending::Problem { download: true, .. }
        ));
        // A cable is there but not used: no download to offer.
        assert!(matches!(
            sending(&Cable::Unset, None, false, &with_cable),
            Sending::Problem {
                download: false,
                ..
            }
        ));
        // Chosen but gone (unplugged, uninstalled): it says which one, and offers the download
        // only for a VB-Cable that is not around.
        let gone = Cable::Device(Device::named("CABLE Input (VB-Audio Virtual Cable)"));
        match sending(&gone, None, false, &plain) {
            Sending::Problem { reason, download } => {
                assert!(reason.contains("CABLE Input") && reason.contains("introuvable"));
                assert!(download);
            }
            other => panic!("{other:?}"),
        }
        let other_gone = Cable::Device(Device::named("Line 1 (Virtual Audio Cable)"));
        assert!(matches!(
            sending(&other_gone, None, false, &plain),
            Sending::Problem {
                download: false,
                ..
            }
        ));
        // Chosen and there, yet not running: the generic line, not the one for a cable that is gone.
        match sending(&gone, None, false, &with_cable) {
            Sending::Problem { reason, .. } => assert!(!reason.contains("introuvable")),
            other => panic!("{other:?}"),
        }
        // Turned off by choice: a state, not a fault, with or without a cable.
        assert_eq!(sending(&Cable::Off, None, false, &plain), Sending::Local);
        assert_eq!(
            sending(&Cable::Off, None, false, &with_cable),
            Sending::Local
        );
    }
}
