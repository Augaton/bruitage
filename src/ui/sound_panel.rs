// The column on the right: the sound clicked last, drawn by inspector.rs, and under it what plays
// now. Nothing here is shown that does not apply: no list of what plays while nothing does.
use eframe::egui::{Frame, Margin, ScrollArea, Ui};

use super::App;
use super::dialogs::Editor;
use super::inspector;
use super::widgets::*;
use crate::audio::mixer::VoiceInfo;
use crate::model::Library;

/// The padding of a section of the column, and the line that ends the one before.
fn section(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    ui.add_space(2.0);
    ui.separator();
    Frame::new()
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 10.0;
            content(ui);
        });
}

impl App {
    pub(super) fn micro_panel(&mut self, ui: &mut Ui, lib: &Library, voices: &[VoiceInfo]) {
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            self.sound_panel(ui, lib);
            let playing = !voices.is_empty() || self.core.app_source().is_some();
            if playing || self.core.engine.solo().iter().any(|&on| on) {
                section(ui, |ui| {
                    self.solo_notice(ui);
                    self.now_playing(ui, voices);
                });
            }
        });
    }

    /// The sound clicked last, as `inspector` draws it. Each change is kept at once, as in the
    /// mixing.
    fn sound_panel(&mut self, ui: &mut Ui, lib: &Library) {
        let Some(sound) = self.focus.as_deref().and_then(|id| lib.sound(id)) else {
            Frame::new().inner_margin(Margin::same(12)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                hint(
                    ui,
                    "Clique sur un son pour le jouer : ses réglages s’affichent ici.",
                );
            });
            return;
        };
        let picture = self.sound_picture(ui.ctx(), sound);
        let changes = inspector::sound_column(ui, sound, picture.as_ref());
        let id = sound.id.clone();
        if let Some(volume) = changes.volume {
            self.core
                .set_sound_volume(&id, f64::from((volume * 100.0).round() / 100.0));
        }
        if let Some(rate) = changes.rate {
            self.core
                .set_sound_rate(&id, f64::from((rate * 20.0).round() / 20.0));
        }
        if let Some(mode) = changes.mode {
            self.core
                .change(|lib| lib.sound_mut(&id).map(|s| s.mode = mode));
        }
        if changes.favorite {
            self.core
                .change(|lib| lib.sound_mut(&id).map(|s| s.favorite = !s.favorite));
        }
        if changes.edit {
            self.editor = Some(Editor::open(sound, lib));
        }
    }
}
