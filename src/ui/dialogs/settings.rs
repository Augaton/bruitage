// The settings window: the outputs, the microphones, the hotkeys, the updates.

use super::*;

impl App {
    pub(super) fn settings_ui(&mut self, ctx: &Context, snap: &Snapshot, status: &Status) {
        let before = snap.lib.settings.clone();
        let mut s = before.clone();
        let capturing = self.capture.as_ref().map(|c| c.target);
        let error = |target: fn(Target) -> bool| {
            let found = self.settings_error.as_ref().filter(|(t, _)| target(*t));
            found.map(|(_, e)| RichText::new(e).color(DANGER))
        };
        let global = |t| matches!(t, Target::Global(_));
        let (key_error, talk_error) = (error(global), error(|t| t == Target::Talk));
        let mut autostart = self.autostart;
        let mut hotkeys_off = self.core.hotkeys_off();
        let mut flip_hotkeys = false;
        let (mut find, mut install) = (false, false);
        let (mut check, mut diagnostic) = (false, false);
        let (mut export, mut import) = (false, false);
        let (filter_status, busy) = {
            let f = lock(&self.core.filter);
            (f.status.clone(), f.busy)
        };
        let live = self.core.engine.filter_live();
        let (mut close, mut capture, mut filter_action) = (false, None, None);
        // One page: as wide and as tall as the window allows, with its scroll bar.
        let width = (ctx.content_rect().width() - 120.0).clamp(420.0, 620.0);
        let height = (ctx.content_rect().height() - 190.0).clamp(240.0, 680.0);
        let cable_name = status.outputs.iter().find(|n| is_virtual_cable(n)).cloned();
        let opened = self.settings_opened;
        let mut other = self.settings_other;
        let mut pending = Device::default(); // the output picked for such a cable, when picked
        modal("settings").show(ctx, |ui| {
            ui.set_width(width);
            ui.label(RichText::new("Réglages").heading());
            hint(ui, "Les changements sont enregistrés tout de suite.");
            // The warnings send you here: each opening starts at the top, at the sending.
            ScrollArea::vertical().id_salt(opened).min_scrolled_height(height).max_height(height).auto_shrink(false).show(ui, |ui| {
                ui.set_width(width - 14.0);

                group(ui, "Ce que les autres entendent", "Comment tes sons arrivent dans Discord, les jeux et OBS.");
                let filter = s.cable_device == Cable::Filter;
                let device = matches!(s.cable_device, Cable::Device(_));
                if choice_card(
                    ui,
                    filter && !other,
                    "Mon micro, avec le filtre (comme Soundpad)",
                    "Windows ajoute les sons à ton vrai micro. Dans Discord, garde ton micro habituel.",
                    |ui| {
                        let text = if busy { "Windows demande l’autorisation dans sa fenêtre de contrôle de compte…".to_string() } else { filter_message(filter_status.as_ref(), live) };
                        ui.add(egui::Label::new(RichText::new(text).size(13.0).color(TEXT_2)).wrap());
                        if let Some(st) = filter_status.as_ref().filter(|st| st.ok) {
                            let can_install = st.eligible.iter().any(|n| !st.installed.contains(n));
                            let can_remove = !st.installed.is_empty() || st.dll;
                            ui.add_enabled_ui(!busy, |ui| {
                                ui.horizontal(|ui| {
                                    if (st.outdated || can_install) && primary(ui, if st.outdated { "Mettre à jour le filtre" } else { "Installer le filtre" }).clicked() {
                                        filter_action = Some(FilterAction::Install);
                                    }
                                    if can_remove && ui.button("Retirer le filtre").clicked() {
                                        filter_action = Some(FilterAction::Uninstall);
                                    }
                                });
                            });
                        }
                    },
                ) {
                    s.cable_device = Cable::Filter;
                    other = false;
                }
                ui.add_space(8.0);
                // A cable of another make is chosen from the list of outputs. Nothing is saved
                // until one is picked: a pick is the only thing that sends sounds somewhere.
                let known = matches!(&s.cable_device, Cable::Device(d) if is_virtual_cable(&d.id));
                let exotic = (device && !known) || other;
                let cable_text = if exotic {
                    "Dans Discord, choisis comme entrée le côté « sortie » de ton câble."
                } else if cable_name.is_some() || device {
                    "Gratuit. Dans Discord, Périphérique d’entrée : « CABLE Output (VB-Audio Virtual Cable) »."
                } else {
                    "Aucun câble reconnu. VB-Cable est gratuit (vb-audio.com) : installe-le puis redémarre le PC. Tu en as déjà un autre ? Choisis-le ici."
                };
                let picked = ui
                    .add_enabled_ui(!status.outputs.is_empty() || device, |ui| {
                        choice_card(ui, device || other, "Un câble virtuel (VB-Cable)", cable_text, |ui| {
                            let target = match &mut s.cable_device {
                                Cable::Device(d) => d,
                                _ => &mut pending,
                            };
                            cable_device_combo(ui, target, &status.outputs);
                            if !is_virtual_cable(&target.id) {
                                hint(ui, "Choisis la sortie de ton câble : tout ce qu’elle reçoit part vers les autres, pas vers tes enceintes.");
                            }
                        })
                    })
                    .inner;
                if picked {
                    match &cable_name {
                        Some(n) => s.cable_device = Cable::Device(Device::named(n)),
                        None => other = true,
                    }
                }
                if pending != Device::default() {
                    s.cable_device = Cable::Device(std::mem::take(&mut pending));
                    other = false;
                }
                ui.add_space(8.0);
                if choice_card(
                    ui,
                    s.cable_device == Cable::Off && !other,
                    "Seulement dans mon casque",
                    "Rien n’est envoyé aux autres : tu es le seul à entendre les sons.",
                    |_| {},
                ) {
                    s.cable_device = Cable::Off;
                    other = false;
                }
                if filter || device {
                    ui.add_space(8.0);
                    hint(ui, "Dans Discord, coupe la suppression de bruit (Krisp) : elle prend la musique pour du bruit et l’efface. Celle de Bruitage, plus bas, ne touche qu’à ta voix.");
                    ui.add_space(8.0);
                    card(ui, |ui| {
                        ui.label(RichText::new("Appuyer pour parler").color(TEXT));
                        hint(ui, "Si ton jeu ou Discord n’ouvre ton micro que sur une touche, donne-la ici : Bruitage la tient pendant qu’un son part vers les autres. Une touche du clavier, seule. Certains jeux ignorent une touche simulée, ou l’interdisent : vérifie leurs règles.");
                        ui.horizontal(|ui| {
                            if hotkey_button(ui, s.talk_key.as_ref(), capturing == Some(Target::Talk), "Appuyer pour parler") {
                                capture = Some(Target::Talk);
                            }
                            if s.talk_key.is_some() && ui.button("Effacer").clicked() {
                                s.talk_key = None;
                            }
                        });
                        if let Some(e) = talk_error {
                            ui.label(e);
                        }
                    });
                }

                group(ui, "Ma voix", "Ce qui touche ta voix, pas les sons.");
                card(ui, |ui| {
                    if device {
                        toggle_row(ui, &mut s.mic_enabled, "Mélanger ma voix dans le micro virtuel", "");
                        field_label(ui, "Micro");
                        device_combo(ui, "mic", &mut s.mic_device, &status.inputs, "Micro par défaut de Windows");
                        rule(ui);
                    }
                    toggle_row(ui, &mut s.mix.mic_noise_suppression, "Réduire le bruit de ma voix", "Ventilateur, clavier, souffle.");
                    if s.mix.mic_noise_suppression {
                        let effect = match s.mix.noise_strength {
                            0 => "Le bruit est atténué, le micro reste toujours ouvert. 20 ms de retard.",
                            1 => "Le micro se ferme quand tu ne parles pas. 60 ms de retard.",
                            _ => "Se ferme aussi sur le clavier et le souffle. Baisse d’un cran si ta voix est coupée. 60 ms de retard.",
                        };
                        field_label(ui, "Force");
                        segmented(ui, &mut s.mix.noise_strength, &["Douce", "Moyenne", "Forte"], "Force de la réduction de bruit");
                        hint(ui, effect);
                        if filter {
                            if filter_status.as_ref().is_some_and(|st| st.outdated) {
                                hint(ui, "Mets d’abord le filtre à jour, plus haut.");
                            } else {
                                hint(ui, "Active tant que Bruitage est ouvert.");
                            }
                        }
                    }
                    rule(ui);
                    if filter {
                        toggle_row(ui, &mut s.mix.voice_changer, "Modifier ma voix", "Les autres entendent ta voix transformée. Tes sons ne changent pas.");
                        if s.mix.voice_changer {
                            field_label(ui, "Style");
                            combo("voice-effect").selected_text(s.mix.voice_effect.label()).width(ui.available_width()).show_ui(ui, |ui| {
                                for group in VoiceGroup::ALL {
                                    hint(ui, group.label());
                                    for e in VoiceEffect::all().filter(|e| e.group() == group) {
                                        ui.selectable_value(&mut s.mix.voice_effect, e, e.label());
                                    }
                                }
                            });
                            field_label(ui, "Intensité");
                            let mut amount = f32::from(s.mix.voice_amount) / 100.0;
                            let width = ui.available_width();
                            if slider(ui, &mut amount, 0.0..=1.0, width, "Intensité de l’effet").changed() {
                                s.mix.voice_amount = (amount * 100.0).round() as u8;
                            }
                            if filter_status.as_ref().is_some_and(|st| st.outdated) {
                                hint(ui, "Mets d’abord le filtre à jour, plus haut.");
                            } else if s.mix.voice_effect.delays_voice() {
                                hint(ui, "Actif tant que Bruitage est ouvert. Jusqu’à 16 ms de retard en plus.");
                            } else {
                                hint(ui, "Actif tant que Bruitage est ouvert, sans retard en plus.");
                            }
                        }
                        rule(ui);
                    }
                    toggle_row(ui, &mut s.mix.ducking, "Baisser les sons et l’appli rejouée quand je parle", "");
                });

                group(ui, "Lecture des sons", "Ce que tu entends, et ce qui se passe quand tu lances un son.");
                card(ui, |ui| {
                    field_label(ui, "Ce que tu entends, dans");
                    device_combo(ui, "monitor", &mut s.monitor_device, &status.outputs, "Sortie par défaut de Windows");
                    rule(ui);
                    field_label(ui, "Quand on relance un son qui joue déjà");
                    combo("default-mode").selected_text(s.default_mode.label()).width(ui.available_width()).show_ui(ui, |ui| {
                        for m in MODES {
                            ui.selectable_value(&mut s.default_mode, m, m.label());
                        }
                    });
                    rule(ui);
                    toggle_row(ui, &mut s.exclusive, "Un seul son à la fois", "Un nouveau son coupe les autres, comme dans Soundpad.");
                    rule(ui);
                    toggle_row(ui, &mut s.normalize, "Égaliser le volume des sons", "Les sons trop forts sont baissés, les faibles remontés.");
                    rule(ui);
                    egui::CollapsingHeader::new("Options avancées").show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Sons simultanés au maximum").color(TEXT_2));
                            ui.add(egui::DragValue::new(&mut s.max_voices).range(1..=64));
                        });
                    });
                });

                group(ui, "Raccourcis clavier globaux", "Ils marchent partout, même en jeu. Ceux de chaque son se règlent sur le son.");
                card(ui, |ui| {
                    Grid::new("global-hotkeys").num_columns(3).spacing(vec2(12.0, 8.0)).show(ui, |ui| {
                        for a in GlobalAction::ALL {
                            ui.label(RichText::new(a.label()).color(TEXT));
                            if hotkey_button(ui, s.hotkeys.get(a).as_ref(), capturing == Some(Target::Global(a)), a.label()) {
                                capture = Some(Target::Global(a));
                            }
                            if s.hotkeys.get(a).is_some() && ui.button("Effacer").clicked() {
                                *s.hotkeys.get_mut(a) = None;
                            }
                            ui.end_row();
                        }
                    });
                    if let Some(e) = key_error {
                        ui.label(e);
                    }
                    if capturing.is_some_and(global) {
                        hint(ui, "Échap pour annuler.");
                    }
                    rule(ui);
                    flip_hotkeys = toggle_row(ui, &mut hotkeys_off, "Suspendre les raccourcis", "Les touches reviennent aux autres applis, sauf celle de « Suspendre / reprendre ». Aussi par un clic droit sur l’icône près de l’horloge. Au prochain lancement, ils marchent de nouveau.");
                });
                ui.add_space(8.0);
                hint(ui, "La touche choisie n’arrive plus aux autres applis tant que Bruitage est ouvert. Préfère le pavé numérique, Pause, F13 à F24 ou une combinaison avec Ctrl ou Alt.");

                group(ui, "Général", "");
                card(ui, |ui| {
                    toggle_row(ui, &mut s.close_to_tray, "Fermer la fenêtre la range dans la zone de notification", "Les raccourcis restent actifs. Clic droit sur l’icône pour quitter pour de bon.");
                    rule(ui);
                    toggle_row(ui, &mut autostart, "Lancer avec Windows", "Rangé dans la zone de notification.");
                    rule(ui);
                    if crate::installer::offered() {
                        ui.label(RichText::new("Installer Bruitage").family(strong()).color(TEXT));
                        hint(ui, "Sur cet ordinateur, pour ton compte : menu Démarrer, liste des applications, mises à jour depuis l’appli.");
                        install = ui.button("Installer…").clicked();
                        rule(ui);
                    } else if crate::installer::installed() {
                        hint(ui, "Bruitage est installé. Pour le désinstaller : Paramètres de Windows, Applications installées.");
                        rule(ui);
                    } else if crate::installer::installed_elsewhere() {
                        hint(ui, "Bruitage est déjà installé : ouvre-le depuis le menu Démarrer. Cet exe-ci peut être supprimé.");
                        rule(ui);
                    }
                    ui.label(RichText::new("Bibliothèque").family(strong()).color(TEXT));
                    let missing = snap.missing.len();
                    if missing > 0 {
                        ui.label(format!("{missing} son{} introuvable{0} : fichier déplacé, renommé ou supprimé.", if missing > 1 { "s" } else { "" }));
                        find = ui.button("Chercher dans un dossier…").on_hover_text("Retrouve les fichiers déplacés, d’après leur nom").clicked();
                        rule(ui);
                    }
                    hint(ui, &format!("Ta bibliothèque : {}. Celle d’avant le dernier lancement est gardée dans library.json.bak, et une par jour, les 7 derniers jours d’utilisation, dans le dossier sauvegardes.", crate::store::data_dir().join("library.json").display()));
                    rule(ui);
                    ui.label(RichText::new("Changer de PC").family(strong()).color(TEXT));
                    hint(ui, "Exporter copie ta bibliothèque, ses fichiers audio et ses images dans un dossier. Sur l’autre PC, importe ce dossier : ses sons s’ajoutent à ceux qui y sont. Les périphériques et l’invitation « En ligne » ne suivent pas.");
                    ui.add_enabled_ui(!self.core.transferring(), |ui| {
                        ui.horizontal(|ui| {
                            export = ui.add_enabled(!snap.lib.sounds.is_empty(), Button::new("Exporter…")).clicked();
                            import = ui.button("Importer…").clicked();
                        });
                    });
                    rule(ui);
                    ui.label(RichText::new("Mises à jour").family(strong()).color(TEXT));
                    let found = lock(&self.core.update).as_ref().map(|r| r.version.clone());
                    match (crate::state::VERSION, found) {
                        (None, _) => hint(ui, "Cette version est compilée depuis les sources : elle ne se met pas à jour toute seule."),
                        (Some(now), Some(version)) => {
                            hint(ui, &format!("Bruitage {version} est disponible. Tu as la version {now}. L'icône à point turquoise en bas du rail de gauche, au-dessus de « Réglages », la met en place."));
                        }
                        (Some(now), None) => {
                            hint(ui, &format!("Bruitage {now}. Il cherche une nouvelle version au lancement, puis toutes les six heures."));
                            let checking = self.core.checking_update();
                            let text = if checking { "Vérification…" } else { "Vérifier maintenant" };
                            check = ui.add_enabled(!checking, Button::new(text)).clicked();
                        }
                    }
                    rule(ui);
                    ui.label(RichText::new("Un problème ?").family(strong()).color(TEXT));
                    hint(ui, "Copie l’état de l’audio et les dernières erreurs, à coller dans ton message. Il contient le nom de tes appareils audio, mais ni tes sons, ni ton invitation.");
                    diagnostic = ui.button("Copier le diagnostic").clicked();
                });
                ui.add_space(4.0);
            });
            ui.add_space(14.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                close = primary(ui, "Fermer").clicked();
            });
        });

        self.settings_other = other;
        if s != before {
            let audio = s.monitor_device != before.monitor_device
                || s.cable_device != before.cable_device
                || s.mic_device != before.mic_device
                || s.mic_enabled != before.mic_enabled
                || s.mix.mic_noise_suppression != before.mix.mic_noise_suppression
                || s.mix.noise_strength != before.mix.noise_strength
                || s.mix.ducking != before.mix.ducking;
            let hotkeys = s.hotkeys != before.hotkeys;
            let to_filter = s.cable_device == Cable::Filter && before.cable_device != Cable::Filter;
            self.core.engine.set_normalize(s.normalize);
            self.core.engine.set_max_voices(s.max_voices as usize);
            self.core.change(|lib| lib.settings = s);
            if audio {
                self.core.configure_audio();
            } else {
                self.core.refresh_voice_effect();
            }
            if hotkeys {
                self.core.apply_hotkeys();
            }
            if to_filter {
                let core = self.core.clone();
                std::thread::spawn(move || core.refresh_filter());
            }
        }
        if diagnostic {
            ctx.copy_text(self.core.diagnostic());
            self.core.toast("Diagnostic copié", false);
        }
        if let Some(target) = capture {
            self.settings_error = None;
            self.start_capture(target);
        }
        if flip_hotkeys {
            self.core.toggle_hotkeys();
        }
        if autostart != self.autostart {
            match crate::autostart::set(autostart) {
                Ok(()) => self.autostart = autostart,
                Err(e) => self
                    .core
                    .toast(format!("Lancement avec Windows : {e}"), true),
            }
        }
        if let Some(action) = filter_action {
            self.core.run_filter(action);
        }
        if install {
            self.confirm = Some(Confirm::Install);
        }
        if check {
            self.core.check_update_now();
        }
        if find {
            self.find_missing();
        }
        if export
            && let Some(parent) = rfd::FileDialog::new()
                .set_title("Où créer le dossier exporté")
                .pick_folder()
        {
            self.core.export_library(parent);
        }
        if import
            && let Some(dir) = rfd::FileDialog::new()
                .set_title("Dossier exporté par Bruitage (« Bruitage » et une date)")
                .pick_folder()
        {
            self.core.import_library(dir);
        }
        if close || self.escape(ctx) {
            if capturing.is_some() {
                self.finish_capture(None);
            }
            self.settings = false;
        }
    }
}
