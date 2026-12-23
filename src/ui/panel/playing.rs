// The voices playing now, as the right column shows them: one card each, with the settings to keep.

use super::*;

impl App {
    /// What plays, newest first, and the button that stops it all. Only while something plays,
    /// or while an application is sent (stopping all cuts it too).
    pub(in crate::ui) fn now_playing(&mut self, ui: &mut Ui, voices: &[VoiceInfo]) {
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
}
