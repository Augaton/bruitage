// The mixing page: its frame, and who hears the sounds (`Sending`). `panel/inputs.rs` is its
// inputs (your voice, the microphones added), `panel/replay.rs` its sources (the application
// sent) and `panel/playing.rs` the voices playing now, which sound_panel.rs shows in the right
// column. Nothing here is shown that does not apply: no list of what plays while nothing does, no
// settings of an application that is not sent.

use std::borrow::Cow;

use eframe::egui::{
    self, Align, Frame, Label, Layout, Margin, RichText, ScrollArea, Stroke, Ui, vec2,
};

use crate::audio::engine::Status;
use crate::audio::loopback;
use crate::audio::mixer::{BUSES, CABLE, MONITOR, STRIP_APP, STRIP_EXTRA, STRIP_VOICE, VoiceInfo};
use crate::model::{
    Cable, ExtraMic, FilterStatus, GlobalAction, Library, MAX_EXTRA_MICS, Sends, format_time,
    is_virtual_cable, resolve_device,
};
use crate::state::lock;

use super::App;
use super::strips::*;
use super::theme::*;
use super::widgets::*;

mod inputs;
mod playing;
mod replay;
#[cfg(test)]
mod tests;

use inputs::inputs_shown;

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
        refined(state, lib.settings.mix.sounds_sends.has(CABLE), muted)
    }

    /// The mixing console, a page of its own, as Voicemod lays it out: three cards, the inputs,
    /// the sources and the outputs, a vertical strip each.
    pub(super) fn mixer_page(&mut self, ui: &mut Ui, lib: &Library, status: &Status) {
        ScrollArea::both().auto_shrink(false).show(ui, |ui| {
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.label(RichText::new("Mixage").family(strong()).size(17.0));
                ui.add_space(12.0);
                legend(ui, HEADPHONES, "Ce que tu entends");
                ui.add_space(8.0);
                legend(ui, ACCENT, "Ce que les autres entendent");
                ui.add_space(24.0);
                ui.allocate_ui(vec2(300.0, 28.0), |ui| self.noise_row(ui, lib));
            });
            ui.add_space(4.0);
            self.solo_notice(ui);
            ui.add_space(6.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing = vec2(14.0, 14.0);
                if inputs_shown(lib) {
                    group_card(ui, "Entrées", |ui| self.mics(ui, lib, status));
                }
                group_card(ui, "Sources", |ui| {
                    self.sounds_strip(ui, lib);
                    self.replay_card(ui, lib, status);
                });
                group_card(ui, "Sorties", |ui| self.outputs_section(ui, lib, status));
            });
            ui.add_space(12.0);
        });
    }
}

/// A dot of the colour of what it says, and its name.
fn legend(ui: &mut Ui, color: egui::Color32, text: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(10.0, 10.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 5.0, color);
    ui.label(RichText::new(text).size(12.5).color(TEXT_2));
}
