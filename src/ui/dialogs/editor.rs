// The window of a sound: its title, its volume, its cut and its fades, with the wave to hear them
// on.

use super::*;

impl App {
    pub(super) fn editor_ui(&mut self, ctx: &Context, snap: &Snapshot, voices: &[VoiceInfo]) {
        let lib = &snap.lib;
        let capturing = self
            .capture
            .as_ref()
            .is_some_and(|c| c.target == Target::Sound);
        let (mut save, mut cancel, mut preview, mut remove, mut capture, mut find) =
            (false, false, false, false, false, false);
        let Some(id) = self.editor.as_ref().map(|ed| ed.id.clone()) else {
            return;
        };
        let Some(sound) = lib.sound(&id) else {
            self.editor = None; // removed meanwhile
            return;
        };
        let missing = snap.missing.contains(&id);
        let picture = self.sound_picture(ctx, sound);
        let shareable = !missing && self.core.server().is_ok();
        let (mut choose, mut forget, mut share) = (false, false, false);
        let listening = self.core.listening();
        // The newest voice of this sound: where the audition is.
        let heard = voices
            .iter()
            .rfind(|v| v.sound_id == id)
            .map(|v| v.position as f32);
        let Some(ed) = self.editor.as_mut() else {
            return;
        };
        // The shape and the length come from the decoded file, which is what is played.
        if ed.wave.is_none() && !missing {
            match &ed.loading {
                None => {
                    let repaint = ctx.clone();
                    ed.loading = Some(self.core.engine.waveform(&sound.path, move || {
                        repaint.request_repaint();
                    }));
                }
                Some(rx) => match rx.try_recv() {
                    Ok(wave) => ed.wave = Some(wave),
                    Err(TryRecvError::Disconnected) => {
                        ed.wave = Some(Err("fichier illisible".into()));
                    }
                    Err(TryRecvError::Empty) => {}
                },
            }
            if let Some(Ok((_, total))) = &ed.wave {
                let total = *total as f32;
                if ed.end <= 0.0 || ed.end > total {
                    ed.end = total;
                }
                ed.start = ed.start.min(ed.end - MIN_CUT).max(0.0);
            }
        }
        modal("editor").show(ctx, |ui| {
            ui.set_width(460.0);
            ui.label(RichText::new("Modifier le son").heading());
            // The fields scroll in a small window; the buttons stay in sight.
            let max_height = ui.ctx().content_rect().height() - 150.0;
            ScrollArea::vertical()
                .max_height(max_height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.set_width(448.0); // room for the scroll bar
                    ui.add_space(12.0);
                    field_label(ui, "Titre");
                    ui.add(
                        TextEdit::singleline(&mut ed.title)
                            .char_limit(200)
                            .desired_width(f32::INFINITY),
                    );
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(vec2(56.0, 56.0), egui::Sense::hover());
                        cover(ui, rect, &ed.title, picture.as_ref());
                        choose = ui.button("Choisir une image…").clicked();
                        forget = sound.image && ui.button("Retirer l’image").clicked();
                        share = shareable
                            && ui
                                .button("Partager")
                                .on_hover_text(
                                    "Envoie la partie jouée dans la bibliothèque de tes amis",
                                )
                                .clicked();
                    });
                    ui.add_space(10.0);
                    ui.columns(2, |cols| {
                        field_label(
                            &mut cols[0],
                            &format!("Volume par défaut   {}", pct(ed.volume)),
                        );
                        let w = cols[0].available_width() - 8.0;
                        if slider(
                            &mut cols[0],
                            &mut ed.volume,
                            0.0..=2.0,
                            w,
                            "Volume par défaut",
                        )
                        .changed()
                        {
                            ed.volume = (ed.volume * 100.0).round() / 100.0;
                        }
                        field_label(
                            &mut cols[1],
                            &format!("Vitesse par défaut   {}", rate_label(ed.rate)),
                        );
                        let w = cols[1].available_width();
                        if slider(
                            &mut cols[1],
                            &mut ed.rate,
                            0.5..=2.0,
                            w,
                            "Vitesse par défaut",
                        )
                        .changed()
                        {
                            ed.rate = (ed.rate * 20.0).round() / 20.0;
                        }
                    });
                    ui.add_space(10.0);
                    field_label(ui, "Partie jouée");
                    match &ed.wave {
                        Some(Ok((peaks, total))) => {
                            let playhead = heard.map(|t| ed.start + t);
                            preview |= waveform(
                                ui,
                                peaks,
                                *total as f32,
                                &mut ed.start,
                                &mut ed.end,
                                playhead,
                            );
                            hint(
                                ui,
                                &format!(
                                    "Début {:.1} s, fin {:.1} s : {:.1} s gardées.",
                                    ed.start,
                                    ed.end,
                                    ed.end - ed.start
                                ),
                            );
                            ui.add_space(6.0);
                            ui.columns(2, |cols| {
                                for (col, label, value) in [
                                    (0, "Fondu d’entrée", &mut ed.fade_in),
                                    (1, "Fondu de sortie", &mut ed.fade_out),
                                ] {
                                    let ui = &mut cols[col];
                                    field_label(ui, &format!("{label}   {}", fade_label(*value)));
                                    let w = ui.available_width() - if col == 0 { 8.0 } else { 0.0 };
                                    let r = slider(ui, value, 0.0..=MAX_FADE as f32, w, label);
                                    if r.changed() {
                                        *value = (*value * 10.0).round() / 10.0;
                                    }
                                    // Heard again once let go, like the cut.
                                    preview |= r.drag_stopped() || (r.changed() && !r.dragged());
                                }
                            });
                            if listening {
                                hint(
                                    ui,
                                    "« M’écouter » est actif : coupe-le pour entendre cet aperçu.",
                                );
                            }
                        }
                        Some(Err(e)) => hint(ui, &format!("Son illisible : {e}")),
                        None if missing => hint(ui, "Fichier introuvable."),
                        None => hint(ui, "Lecture du son…"),
                    }
                    ui.add_space(10.0);
                    field_label(ui, "Si on le relance pendant qu’il joue");
                    combo("mode")
                        .selected_text(ed.mode.label())
                        .width(ui.available_width())
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut ed.mode, Mode::Default, Mode::Default.label());
                            for m in MODES {
                                ui.selectable_value(&mut ed.mode, m, m.label());
                            }
                        });
                    ui.add_space(10.0);
                    field_label(ui, "Raccourci clavier global");
                    ui.horizontal(|ui| {
                        capture = hotkey_button(
                            ui,
                            ed.hotkey.as_ref(),
                            capturing,
                            "Raccourci clavier global",
                        );
                        if ed.hotkey.is_some() && ui.button("Effacer").clicked() {
                            ed.hotkey = None;
                            ed.error = None;
                        }
                    });
                    if let Some(e) = &ed.error {
                        ui.label(RichText::new(e).color(DANGER));
                    }
                    ui.add_space(10.0);
                    field_label(ui, "Catégories");
                    if ed.categories.is_empty() {
                        hint(
                            ui,
                            "Aucune catégorie : crée-en une dans la colonne de gauche.",
                        );
                    } else {
                        ui.horizontal_wrapped(|ui| {
                            for (_, name, member) in &mut ed.categories {
                                ui.checkbox(member, name.as_str());
                            }
                        });
                    }
                    ui.add_space(6.0);
                    ui.checkbox(&mut ed.favorite, "Favori");
                    ui.add_space(6.0);
                    let path = if missing {
                        format!("{} (introuvable)", sound.path)
                    } else {
                        sound.path.clone()
                    };
                    ui.add(
                        egui::Label::new(
                            RichText::new(path)
                                .color(if missing { DANGER } else { TEXT_3 })
                                .size(12.0),
                        )
                        .wrap(),
                    );
                    if missing {
                        find = ui
                            .button("Chercher dans un dossier…")
                            .on_hover_text("Retrouve les fichiers déplacés, d’après leur nom")
                            .clicked();
                    }
                });
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                remove = danger(ui, "Retirer de la bibliothèque").clicked();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    save = primary(ui, "Enregistrer").clicked();
                    cancel = ui.button("Annuler").clicked();
                    preview |= icon_text(ui, I_PLAY, "Écouter")
                        .on_hover_text("Dans ton casque seulement")
                        .clicked();
                });
            });
        });
        if choose
            && let Some(file) = rfd::FileDialog::new()
                .set_title("Image du son")
                .add_filter("Image", &images::EXTENSIONS)
                .pick_file()
        {
            self.core.set_image_file(id.clone(), file);
        }
        if forget {
            self.core.remove_image(&id);
        }
        if share && let Some(ed) = &self.editor {
            let mut s = sound.clone();
            let title = ed.title.trim();
            if !title.is_empty() {
                s.title = title.to_string();
            }
            (s.start, s.end) = ed.cut(ed.total().or(sound.duration));
            (s.fade_in, s.fade_out) = ed.fades();
            self.core.share(s);
        }
        if capture {
            self.start_capture(Target::Sound);
        }
        if find {
            self.find_missing();
        }
        if remove {
            let ed = self.editor.as_ref().unwrap();
            self.confirm = Some(Confirm::RemoveSounds {
                ids: vec![ed.id.clone()],
                label: format!("« {} »", ed.title),
            });
        }
        if preview && let Some(ed) = &self.editor {
            let mut s = sound.clone();
            s.volume = f64::from(ed.volume);
            s.rate = f64::from(ed.rate);
            (s.start, s.end) = ed.cut(ed.total().or(sound.duration));
            (s.fade_in, s.fade_out) = ed.fades();
            self.core.preview(&s);
        }
        if save {
            self.apply_editor();
        }
        if cancel || (self.confirm.is_none() && self.escape(ctx)) {
            if capturing {
                self.finish_capture(None);
            }
            self.core.engine.stop_local(&id);
            self.editor = None;
        }
    }

    fn apply_editor(&mut self) {
        if self.capture.is_some() {
            self.finish_capture(None);
        }
        let Some(ed) = self.editor.take() else { return };
        self.core.engine.stop_local(&ed.id);
        let Some(hotkey_changed) = self.core.edit(|lib| {
            let s = lib.sound_mut(&ed.id)?;
            let title = ed.title.trim();
            if !title.is_empty() {
                s.title = title.to_string();
            }
            s.volume = f64::from(ed.volume);
            s.rate = f64::from(ed.rate);
            s.duration = ed.total().or(s.duration);
            (s.start, s.end) = ed.cut(s.duration);
            (s.fade_in, s.fade_out) = ed.fades();
            s.mode = ed.mode;
            s.favorite = ed.favorite;
            let changed = s.hotkey != ed.hotkey;
            s.hotkey = ed.hotkey.clone();
            for (id, _, member) in &ed.categories {
                if let Some(c) = lib.category_mut(id) {
                    let has = c.sound_ids.contains(&ed.id);
                    if *member && !has {
                        c.sound_ids.push(ed.id.clone());
                    } else if !*member && has {
                        c.sound_ids.retain(|x| *x != ed.id);
                    }
                }
            }
            Some(changed)
        }) else {
            return;
        };
        self.core.save_now();
        if hotkey_changed {
            self.core.apply_hotkeys();
        }
    }
}
