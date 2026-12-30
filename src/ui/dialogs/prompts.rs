// The small windows that ask for one thing: the name of a profile, the application to send, the
// link of a sound, the hotkey of a category, a confirmation.

use std::collections::HashSet;

use super::*;

impl App {
    pub(super) fn profile_ui(&mut self, ctx: &Context) {
        let escape = self.escape(ctx);
        let Some(d) = self.profile.as_mut() else {
            return;
        };
        let (mut save, mut cancel, mut remove) = (false, escape, false);
        modal("profile")
            .show(ctx, |ui| {
                ui.set_width(400.0);
                let editing = d.id.is_some();
                ui.label(
                    RichText::new(if editing {
                        "Modifier le profil"
                    } else {
                        "Nouveau profil"
                    })
                    .heading(),
                );
                ui.add_space(4.0);
                hint(
                    ui,
                    if editing {
                        "Le mixage de ce profil se règle dans la page Mixage, quand il est choisi."
                    } else {
                        "Il part du mixage actuel (volumes, micros ajoutés, réduction de bruit). Le profil que tu quittes garde le sien."
                    },
                );
                ui.add_space(12.0);
                field_label(ui, "Nom");
                let name = ui.add(
                    TextEdit::singleline(&mut d.name)
                        .hint_text("Un jeu, une soirée…")
                        .char_limit(40)
                        .desired_width(f32::INFINITY),
                );
                if d.focus {
                    name.request_focus();
                    d.focus = false;
                }
                if name.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    save = true;
                }
                ui.add_space(10.0);
                field_label(ui, "Catégories affichées");
                if d.categories.is_empty() {
                    hint(
                        ui,
                        "Aucune catégorie pour l’instant : ce profil ne retient que le mixage.",
                    );
                } else {
                    ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
                        for (_, name, shown) in &mut d.categories {
                            ui.checkbox(shown, name.as_str());
                        }
                    });
                    hint(
                        ui,
                        "Une catégorie décochée disparaît de la liste, avec ses sons (sauf ceux d’une catégorie cochée) et ses raccourcis. Les sons sans catégorie restent affichés.",
                    );
                }
                if let Some(e) = &d.error {
                    ui.add_space(6.0);
                    ui.label(RichText::new(e).color(DANGER));
                }
                ui.add_space(16.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    save |= primary(ui, "Enregistrer").clicked();
                    cancel |= ui.button("Annuler").clicked();
                    if editing {
                        remove = ui
                            .add(Button::new(RichText::new("Supprimer").color(DANGER)))
                            .clicked();
                    }
                });
            });
        if cancel {
            self.profile = None;
        } else if remove {
            if let Some(ProfileDialog {
                id: Some(id), name, ..
            }) = self.profile.take()
            {
                self.confirm = Some(Confirm::RemoveProfile { id, name });
            }
        } else if save {
            let result = match &d.id {
                None => self.core.add_profile(&d.name, d.hidden()),
                Some(id) => self.core.edit_profile(id, &d.name, d.hidden()),
            };
            match result {
                Ok(()) => self.profile = None,
                Err(e) => d.error = Some(e.to_string()),
            }
        }
    }
    /// The open applications as tiles, each with its icon and the title of its window: a bare
    /// list of names does not say which one is which, nor which one was chosen.
    pub(super) fn app_picker_ui(&mut self, ctx: &Context) {
        const REFRESH: f64 = 2.0; // seconds
        let escape = self.escape(ctx);
        // One that starts to play moves up: the list is read again while it is open.
        let now = ctx.input(|i| i.time);
        if let Some(found) = self.app_scan.take() {
            self.apps = found.apps;
            for (key, icon) in found.icons {
                let texture = icon.map(|(size, rgba)| {
                    let image = egui::ColorImage::from_rgba_unmultiplied(size, &rgba);
                    ctx.load_texture("app-icon", image, egui::TextureOptions::LINEAR)
                });
                self.app_icons.insert(key, texture);
            }
        }
        if self.apps_read.is_none_or(|t| now - t >= REFRESH) {
            let (known, ctx) = (self.app_icons.keys().cloned().collect(), ctx.clone());
            self.app_scan.ask(known, move || ctx.request_repaint());
            self.apps_read = Some(now);
        }
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(REFRESH));
        let searching = self.app_scan.pending();
        let icons: Vec<_> = self.apps.iter().map(|a| self.app_icon(&a.exe)).collect();
        let chosen = self.core.app_source().or_else(|| self.app_choice.clone());
        let apps = &self.apps;
        let (mut picked, mut close, mut relaunch) = (None, false, false);
        modal("app-picker").show(ctx, |ui| {
            ui.set_width(496.0);
            ui.label(RichText::new("Quelle appli diffuser ?").heading());
            ui.add_space(4.0);
            hint(
                ui,
                "Bruitage rejoue aussitôt tout le son de l’appli choisie, pas celui d’une seule fenêtre. Évite ton logiciel d’appel : les autres s’entendraient eux-mêmes.",
            );
            ui.add_space(12.0);
            // What started Bruitage holds it in its tree: it cannot be replayed without its own
            // sound. Said once, with the way out, rather than a tile that silently does nothing.
            let launchers: Vec<_> = apps
                .iter()
                .filter(|a| a.launcher)
                .map(|a| a.label())
                .collect();
            if !launchers.is_empty() {
                let names = launchers.join(" et ");
                let (verb, text) = if launchers.len() > 1 {
                    ("ont lancé", "Les rejouer reprendrait aussi le son de Bruitage : leurs tuiles sont grisées. Relancé depuis l’Explorateur, Bruitage ne dépend plus d’eux.")
                } else {
                    ("a lancé", "Le rejouer reprendrait aussi le son de Bruitage : sa tuile est grisée. Relancé depuis l’Explorateur, Bruitage ne dépend plus de lui.")
                };
                card(ui, |ui| {
                    ui.label(RichText::new(format!("{names} {verb} Bruitage")).family(strong()));
                    hint(ui, text);
                    relaunch = ui.button("Relancer Bruitage à part").clicked();
                });
                ui.add_space(12.0);
            }
            if apps.is_empty() {
                hint(
                    ui,
                    if searching {
                        "Recherche des applis ouvertes…"
                    } else {
                        "Aucune appli ouverte."
                    },
                );
            }
            // As tall as the window allows, with its bar always there: the applications that
            // have not played come last, and must not look like they are missing.
            let height = (ctx.content_rect().height() - 300.0).clamp(200.0, 520.0);
            // Both bounds: left to itself, the modal only offers the room under its own top.
            ScrollArea::vertical().min_scrolled_height(height).max_height(height).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible).show(ui, |ui| {
                for (heading, heard) in [("Elles jouent du son", true), ("Sans son pour l’instant", false)] {
                    if !apps.iter().any(|a| a.heard == heard) {
                        continue;
                    }
                    field_label(ui, heading);
                    ui.add_space(2.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                        for (a, icon) in apps.iter().zip(&icons).filter(|(a, _)| a.heard == heard) {
                            let on = chosen.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(&a.exe));
                            let clicked = ui
                                .add_enabled_ui(!a.launcher, |ui| {
                                    let title = drawable(ui, &a.title);
                                    app_tile(ui, &a.label(), &title, icon.as_ref(), on).clicked()
                                })
                                .inner;
                            if clicked {
                                picked = Some(a.exe.clone());
                            }
                        }
                    });
                    ui.add_space(10.0);
                }
            });
            ui.add_space(4.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                close = ui.button("Fermer").clicked();
            });
        });
        if relaunch {
            match crate::relaunch::apart() {
                Ok(()) => self.quitting.store(true, Ordering::Relaxed),
                Err(e) => self.core.toast(format!("Relance impossible : {e}"), true),
            }
        } else if let Some(exe) = picked {
            // Choosing is sending: the picker only opens when the others can hear you.
            self.core.set_app_source(Some(exe.clone()));
            self.app_choice = Some(exe);
            self.app_picker = false;
        } else if close || escape {
            self.app_picker = false;
        }
    }
    pub(super) fn link_ui(&mut self, ctx: &Context) {
        let escape = self.escape(ctx);
        let category = self.view_category();
        let Some(d) = self.link.as_mut() else { return };
        if let Some(rx) = &d.pending {
            match rx.try_recv() {
                Ok(Ok(title)) => {
                    self.core.toast(format!("« {title} » ajouté"), false);
                    self.link = None;
                    return;
                }
                Ok(Err(e)) => {
                    d.error = Some(e);
                    d.pending = None;
                }
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(100))
                }
                Err(TryRecvError::Disconnected) => {
                    d.error = Some("téléchargement interrompu".into());
                    d.pending = None;
                }
            }
        }
        let busy = d.pending.is_some();
        let (mut add, mut cancel) = (false, false);
        let dir = crate::store::sounds_dir();
        modal("link").show(ctx, |ui| {
            ui.set_width(480.0);
            ui.label(RichText::new("Ajouter depuis un lien").heading());
            ui.add_space(12.0);
            field_label(ui, "Lien du son");
            let edit = ui.add_enabled(
                !busy,
                TextEdit::singleline(&mut d.url).hint_text("https://tuna.voicemod.net/sound/…").desired_width(f32::INFINITY),
            );
            if std::mem::take(&mut d.focus) {
                edit.request_focus();
            }
            add = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            ui.add_space(2.0);
            hint(
                ui,
                &format!(
                    "Une page de son Voicemod Tuna ou MyInstants, ou un lien direct vers un fichier audio. Le son est enregistré dans {}.",
                    dir.display()
                ),
            );
            ui.horizontal(|ui| {
                if ui.link("Parcourir Voicemod Tuna").clicked() {
                    crate::open_url("https://tuna.voicemod.net/sounds/");
                }
                if ui.link("Parcourir MyInstants").clicked() {
                    crate::open_url("https://www.myinstants.com/");
                }
            });
            if let Some(e) = &d.error {
                ui.add(egui::Label::new(RichText::new(e).color(DANGER)).wrap());
            }
            ui.add_space(14.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if busy {
                    ui.label(RichText::new("Téléchargement…").color(TEXT_2));
                    ui.spinner();
                } else {
                    add |= ui.add_enabled_ui(!d.url.trim().is_empty(), |ui| primary(ui, "Ajouter")).inner.clicked();
                    cancel = ui.button("Annuler").clicked();
                }
            });
        });
        if cancel || escape {
            self.link = None; // a download under way still ends with a toast
            return;
        }
        if add && !busy && !d.url.trim().is_empty() {
            d.error = None;
            d.pending = Some(self.core.add_link(d.url.trim().to_string(), category));
        }
    }
    pub(super) fn category_hotkey_ui(&mut self, ctx: &Context, lib: &Library) {
        let capturing = self
            .capture
            .as_ref()
            .is_some_and(|c| c.target == Target::Category);
        let escape = self.escape(ctx);
        let Some(d) = &self.category_hotkey else {
            return;
        };
        let Some(category) = lib.category(&d.id) else {
            self.category_hotkey = None; // removed meanwhile
            return;
        };
        let (mut capture, mut clear, mut close) = (false, false, false);
        modal("category-hotkey").show(ctx, |ui| {
            ui.set_width(420.0);
            ui.add(
                egui::Label::new(
                    RichText::new(format!("Raccourci de « {} »", category.name)).heading(),
                )
                .wrap(),
            );
            ui.add_space(4.0);
            hint(
                ui,
                "Il joue un des sons de la catégorie au hasard, jamais deux fois le même de suite.",
            );
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                capture = hotkey_button(
                    ui,
                    category.hotkey.as_ref(),
                    capturing,
                    "Raccourci : un son au hasard",
                );
                clear = category.hotkey.is_some() && ui.button("Effacer").clicked();
            });
            if let Some(e) = &d.error {
                ui.label(RichText::new(e).color(DANGER));
            }
            ui.add_space(16.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                close = primary(ui, "Fermer").clicked();
            });
        });
        if capture {
            if let Some(d) = &mut self.category_hotkey {
                d.error = None;
            }
            self.start_capture(Target::Category);
        }
        if clear {
            let id = category.id.clone();
            self.core.change(|lib| {
                if let Some(c) = lib.category_mut(&id) {
                    c.hotkey = None;
                }
            });
            self.core.apply_hotkeys();
        }
        if close || escape {
            if capturing {
                self.finish_capture(None);
            }
            self.category_hotkey = None;
        }
    }
    pub(super) fn confirm_ui(&mut self, ctx: &Context) {
        let Some(c) = &self.confirm else { return };
        // How many of the sounds to remove are clips, whose files go with them.
        let clips = match c {
            Confirm::RemoveSounds { ids, .. } => {
                let dir = crate::store::clips_dir();
                // One pass over the library: this runs at each frame, maybe for all of it.
                let ids: HashSet<&String> = ids.iter().collect();
                self.core.read(|l| {
                    l.sounds
                        .iter()
                        .filter(|s| ids.contains(&s.id) && crate::store::is_in(&s.path, &dir))
                        .count()
                })
            }
            _ => 0,
        };
        let (title, text, verb) = match c {
            Confirm::RemoveCategory { name, .. } => (
                format!("Supprimer la catégorie « {name} » ?"),
                "Ses sons restent dans la bibliothèque.",
                "Supprimer",
            ),
            Confirm::RemoveProfile { name, .. } => (
                format!("Supprimer le profil « {name} » ?"),
                "Ses sons restent dans la bibliothèque. Le mixage en cours ne change pas, sauf si c’est le profil en cours : « Par défaut » reprend alors le sien.",
                "Supprimer",
            ),
            Confirm::RemoveSounds { ids, label } => (
                format!("Retirer {label} de la bibliothèque ?"),
                match (clips, ids.len()) {
                    (0, 1) => "Le fichier audio reste sur le disque.",
                    (0, _) => "Les fichiers audio restent sur le disque.",
                    (1, 1) => {
                        "Ce clip sera aussi effacé du disque, sauf si tu annules dans les 10 secondes."
                    }
                    (n, all) if n == all => {
                        "Ces clips seront aussi effacés du disque, sauf si tu annules dans les 10 secondes."
                    }
                    _ => {
                        "Les clips de « Garder 15 s » seront effacés du disque, sauf si tu annules dans les 10 secondes. Les autres fichiers restent."
                    }
                },
                "Retirer",
            ),
            Confirm::ShareSounds { ids } => (
                format!("Partager {} sons avec tes amis ?", ids.len()),
                "Ils seront ajoutés à la bibliothèque en ligne.",
                "Partager",
            ),
            Confirm::RemoveOnline { title, .. } => (
                format!("Retirer « {title} » de la bibliothèque en ligne ?"),
                "Il est effacé du serveur : tes amis ne pourront plus l’ajouter. Ta copie reste chez toi.",
                "Retirer",
            ),
            Confirm::LeaveServer => (
                "Changer de serveur ?".to_string(),
                "Bruitage oublie l’invitation actuelle : garde-la quelque part si tu veux revenir.",
                "Changer",
            ),
            Confirm::Install => (
                "Installer Bruitage ?".to_string(),
                "Bruitage se copie dans ton profil (sans droits administrateur), s’ajoute au menu Démarrer et à la liste des applications installées, puis se relance. Les mises à jour se font alors depuis l’appli. Ta bibliothèque et tes réglages ne bougent pas ; le fichier téléchargé reste où il est, tu pourras le supprimer.",
                "Installer",
            ),
        };
        let fill = match c {
            Confirm::ShareSounds { .. } | Confirm::Install => ACCENT,
            _ => DANGER,
        };
        let (mut yes, mut no) = (false, false);
        modal("confirm").show(ctx, |ui| {
            ui.set_width(380.0);
            ui.add(egui::Label::new(RichText::new(title).heading()).wrap());
            ui.add_space(4.0);
            ui.label(RichText::new(text).color(TEXT_2));
            ui.add_space(16.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                yes = ui
                    .add(
                        Button::new(RichText::new(verb).color(ACCENT_TEXT).family(strong()))
                            .fill(fill)
                            .stroke(Stroke::NONE),
                    )
                    .clicked();
                no = ui.button("Annuler").clicked();
            });
        });
        if no || ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.confirm = None;
            return;
        }
        if !yes {
            return;
        }
        match self.confirm.take() {
            Some(Confirm::RemoveCategory { id, .. }) => {
                let had_hotkey = self.core.edit(|lib| {
                    let had = lib
                        .categories
                        .iter()
                        .any(|c| c.id == id && c.hotkey.is_some());
                    lib.categories.retain(|c| c.id != id);
                    had
                });
                if self.view == View::Category(id) {
                    self.set_view(View::All);
                }
                self.core.save_now();
                if had_hotkey {
                    self.core.apply_hotkeys();
                }
            }
            Some(Confirm::RemoveProfile { id, .. }) => self.core.remove_profile(&id),
            Some(Confirm::RemoveSounds { ids, .. }) => {
                self.editor = None;
                self.core.remove_sounds(&ids);
            }
            Some(Confirm::ShareSounds { ids }) => {
                let sounds = self
                    .core
                    .read(|l| ids.iter().filter_map(|id| l.sound(id)).cloned().collect());
                self.core.share_all(sounds);
                self.selected.clear();
            }
            Some(Confirm::RemoveOnline { id, .. }) => self.core.online_delete(id),
            Some(Confirm::LeaveServer) => {
                self.core.change(|l| l.settings.library_code.clear());
                lock(&self.core.online).items.clear();
            }
            Some(Confirm::Install) => self.core.install_app(),
            None => {}
        }
    }
}
