// What the middle shows when there is nothing to show yet: the empty library and its first steps.

use super::*;

impl App {
    pub(super) fn empty_state(&mut self, ui: &mut Ui, lib: &Library, status: &Status) {
        if lib.sounds.is_empty() {
            return self.welcome(ui, lib, status);
        }
        let query = self.query.trim().to_string();
        let (title, text) = if !query.is_empty() {
            (
                "Aucun résultat".to_string(),
                format!("Aucun son ne correspond à « {query} »."),
            )
        } else if self.view == View::Favorites {
            (
                "Aucun favori".to_string(),
                "Clique sur un son, puis sur l’étoile de la colonne de droite.".to_string(),
            )
        } else {
            ("Catégorie vide".to_string(), "Glisse des fichiers sur cette vue, ou coche cette catégorie dans la fenêtre d’un son.".to_string())
        };
        ui.add_space((ui.available_height() * 0.28).max(24.0));
        ui.vertical_centered(|ui| {
            ui.set_max_width(440.0);
            ui.label(RichText::new(title).heading().color(TEXT));
            ui.add_space(4.0);
            ui.label(RichText::new(text).color(TEXT_2));
        });
    }

    /// The empty library: what to do first, in two steps. The second (how the others hear you)
    /// only while that is not settled.
    fn welcome(&mut self, ui: &mut Ui, lib: &Library, status: &Status) {
        let soundpad = *lock(&self.core.soundpad_count);
        let problem = matches!(
            self.sending_state(lib, status),
            panel::Sending::Problem { .. }
        );
        let width = (ui.available_width() - 14.0).min(680.0);
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::Min), |ui| {
                    ui.add_space(24.0);
                    ui.label(
                        RichText::new("Bienvenue dans Bruitage")
                            .family(strong())
                            .size(24.0)
                            .color(TEXT),
                    );
                    let next = if problem {
                        "Ajoute des sons, puis choisis comment les autres t’entendent."
                    } else {
                        "Ajoute tes premiers sons."
                    };
                    ui.label(RichText::new(next).color(TEXT_2));
                    ui.add_space(12.0);
                    step_card(ui, problem.then_some(1), "Ajoute tes premiers sons", |ui| {
                        self.first_sounds(ui, soundpad)
                    });
                    if problem {
                        ui.add_space(12.0);
                        step_card(
                            ui,
                            Some(2),
                            "Choisis comment les autres t’entendent",
                            |ui| self.first_sending(ui),
                        );
                    }
                    ui.add_space(16.0);
                });
            });
        });
    }

    fn first_sounds(&mut self, ui: &mut Ui, soundpad: usize) {
        let zone = Frame::new().inner_margin(Margin::same(20)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new("Glisse ici des fichiers audio, ou des dossiers entiers.")
                        .color(TEXT_2),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let w = if soundpad > 0 { 520.0 } else { 270.0 };
                    ui.add_space(((ui.available_width() - w) / 2.0).max(0.0));
                    if soundpad > 0
                        && primary(ui, &format!("Importer depuis Soundpad ({soundpad} sons)"))
                            .clicked()
                    {
                        self.import_soundpad();
                    }
                    if ui.button("Choisir des fichiers").clicked() {
                        self.pick_and_add();
                    }
                    if ui.button("Coller un lien").clicked() {
                        self.link = Some(LinkDialog::new(""));
                    }
                });
                if soundpad > 0 {
                    ui.add_space(4.0);
                    hint(
                        ui,
                        "L’import de Soundpad reprend aussi tes catégories et tes raccourcis.",
                    );
                }
            });
        });
        dashed_rect(ui, zone.response.rect, Stroke::new(1.0, LINE_STRONG));
    }

    fn first_sending(&mut self, ui: &mut Ui) {
        let busy = lock(&self.core.filter).busy;
        Frame::new()
            .fill(SURFACE_2)
            .stroke(Stroke::new(1.0, ACCENT))
            .corner_radius(RADIUS)
            .inner_margin(Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Mon micro, avec le filtre")
                            .family(strong())
                            .size(15.0)
                            .color(TEXT),
                    );
                    Frame::new()
                        .stroke(Stroke::new(1.0, ACCENT))
                        .corner_radius(4)
                        .inner_margin(Margin::symmetric(6, 0))
                        .show(ui, |ui| {
                            ui.label(RichText::new("Recommandé").color(ACCENT).size(12.0));
                        });
                });
                ui.add(
                    Label::new(
                        RichText::new("Comme Soundpad : Windows ajoute les sons à ton vrai micro. Discord, les jeux et OBS les entendent sans réglage : garde ton micro habituel.")
                            .size(13.0)
                            .color(TEXT_2),
                    )
                    .wrap(),
                );
                ui.add_space(4.0);
                ui.add_enabled_ui(!busy, |ui| {
                    if primary(ui, "Installer le filtre").clicked() {
                        self.core
                            .edit(|lib| lib.settings.cable_device = Cable::Filter);
                        self.core.save();
                        self.core.configure_audio();
                        self.core.run_filter(FilterAction::Install);
                    }
                });
                hint(
                    ui,
                    if busy {
                        "Windows demande l’autorisation dans sa fenêtre de contrôle de compte…"
                    } else {
                        "Windows demande l’autorisation administrateur, et le son du PC se coupe une seconde."
                    },
                );
            });
        ui.add_space(4.0);
        let link = |text: &str| {
            egui::Button::new(RichText::new(text).color(TEXT_2).underline()).frame(false)
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 20.0;
            if ui
                .add(link("Utiliser plutôt le câble virtuel VB-Cable"))
                .clicked()
            {
                self.open_settings();
            }
            if ui
                .add(link("Seulement dans mon casque, pour l’instant"))
                .clicked()
            {
                self.core
                    .change(|lib| lib.settings.cable_device = Cable::Off);
                self.core.configure_audio();
            }
        });
        ui.add_space(4.0);
        hint(
            ui,
            "Dans Discord, coupe la suppression de bruit (Krisp) : elle prend la musique pour du bruit et l’efface.",
        );
    }
}
