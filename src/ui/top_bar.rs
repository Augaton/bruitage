// The bar above the sounds: the search, and the button that adds some.

use super::*;

impl App {
    /// Above the sounds: the search, and the button that adds some.
    pub(super) fn top_bar(&mut self, ui: &mut Ui) {
        enum AddFrom {
            Files,
            Link,
            Soundpad,
        }
        let mut add_from = None;
        let mut enter = false;
        Panel::top("top")
            .exact_size(60.0)
            .show_separator_line(false)
            .frame(Frame::new().fill(BG).inner_margin(Margin::symmetric(20, 0)))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    // The button keeps its room on the right; the search takes the rest.
                    let width = (ui.available_width() - 190.0).clamp(140.0, 480.0);
                    Frame::new()
                        .fill(theme::SURFACE)
                        .stroke(Stroke::new(1.0, LINE))
                        .corner_radius(RADIUS)
                        .inner_margin(Margin::symmetric(10, 0))
                        .show(ui, |ui| {
                            ui.set_height(34.0);
                            ui.horizontal_centered(|ui| {
                                ui.label(
                                    RichText::new(I_SEARCH).font(icon_font(13.0)).color(TEXT_3),
                                );
                                let focus = std::mem::take(&mut self.focus_search);
                                enter = search_field(ui, &mut self.query, focus, width - 76.0);
                                let clear = ui.add_visible(
                                    !self.query.is_empty(),
                                    egui::Button::new(
                                        RichText::new(I_CLOSE).font(icon_font(10.0)).color(TEXT_3),
                                    )
                                    .frame(false),
                                );
                                if clear.on_hover_text("Effacer la recherche").clicked() {
                                    self.query.clear();
                                }
                            });
                        })
                        .response
                        .on_hover_text("Ctrl+F. Entrée joue le premier résultat");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let add = add_button(ui, "Ajouter des sons");
                        let soundpad = *lock(&self.core.soundpad_count);
                        egui::Popup::menu(&add)
                            .align(egui::RectAlign::BOTTOM_END)
                            .show(|ui| {
                                ui.set_min_width(250.0);
                                if ui.button("Choisir des fichiers…").clicked() {
                                    add_from = Some(AddFrom::Files);
                                    ui.close();
                                }
                                let link =
                                    egui::Button::new("Coller un lien…").shortcut_text("Ctrl V");
                                if ui
                                    .add(link)
                                    .on_hover_text("Voicemod Tuna, MyInstants, ou un fichier audio")
                                    .clicked()
                                {
                                    add_from = Some(AddFrom::Link);
                                    ui.close();
                                }
                                ui.separator();
                                let text = if soundpad > 0 {
                                    format!("Importer depuis Soundpad ({soundpad} sons)")
                                } else {
                                    "Importer depuis Soundpad".to_string()
                                };
                                if ui.button(text).clicked() {
                                    add_from = Some(AddFrom::Soundpad);
                                    ui.close();
                                }
                            });
                    });
                });
            });
        if enter {
            self.play_first_found();
        }
        match add_from {
            Some(AddFrom::Files) => self.pick_and_add(),
            Some(AddFrom::Link) => self.link = Some(LinkDialog::new("")),
            Some(AddFrom::Soundpad) => self.import_soundpad(),
            None => {}
        }
    }

    /// Enter in the search: the first sound it finds plays, one whose file is there.
    fn play_first_found(&mut self) {
        if self.query.trim().is_empty() {
            return;
        }
        let snap = self.snap.clone();
        self.refresh_visible(&snap); // the last letters may have come with Enter
        let found = self.visible.iter().map(|&i| &snap.lib.sounds[i]);
        if let Some(sound) = found.into_iter().find(|s| !snap.missing.contains(&s.id)) {
            self.focus = Some(sound.id.clone());
            self.core.trigger(&sound.id);
        }
    }

    pub(super) fn global_hint(&self, a: crate::model::GlobalAction) -> String {
        match self.core.read(|l| l.settings.hotkeys.get(a).clone()) {
            Some(k) => format!("Raccourci global : {}", keys::format_accelerator(&k)),
            None => "Un raccourci global se règle dans les réglages".into(),
        }
    }

    pub(super) fn pick_and_add(&mut self) {
        let files = rfd::FileDialog::new()
            .set_title("Ajouter des sons")
            .add_filter("Audio", &store::AUDIO_EXT)
            .pick_files()
            .unwrap_or_default();
        let paths: Vec<String> = files
            .iter()
            .filter(|p| store::is_audio_path(p))
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        self.core.add_paths(&paths, self.view_category().as_deref());
    }

    pub fn import_soundpad(&mut self) {
        let mut file = store::soundpad_file();
        if !file.exists() {
            let picked = rfd::FileDialog::new()
                .set_title("Liste de sons Soundpad")
                .add_filter("Liste Soundpad", &["spl"])
                .pick_file();
            match picked {
                Some(p) => file = p,
                None => return,
            }
        }
        self.core.import_soundpad(&file);
    }

    pub(super) fn open_settings(&mut self) {
        self.settings = true;
        self.settings_opened = self.settings_opened.wrapping_add(1);
        self.settings_other = false;
        self.settings_error = None;
        self.autostart = crate::autostart::enabled();
        if self.core.read(|l| l.settings.cable_device == Cable::Filter) {
            let core = self.core.clone();
            std::thread::spawn(move || core.refresh_filter());
        }
    }
}
