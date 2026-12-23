// The left column: the places (all the sounds, favorites, the friends' library, the categories),
// the profile in use, and the settings.

use super::*;

impl App {
    /// The left column: where the sounds are (all, favorites, the friends' library, one
    /// category), and at the bottom the settings and the update, when there is one.
    pub(super) fn sidebar(&mut self, ui: &mut Ui, snap: &Snapshot) {
        let lib = &snap.lib;
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 60.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.add_space(8.0);
                let (rect, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
                logo(ui, rect);
                ui.add_space(2.0);
                ui.label(
                    RichText::new("Bruitage")
                        .family(strong())
                        .size(16.0)
                        .color(TEXT),
                );
            },
        );
        self.profile_picker(ui, lib);
        let hidden = lib.hidden_sounds();
        let shown = |s: &&Sound| !hidden.contains(s.id.as_str());
        let favorites = lib
            .sounds
            .iter()
            .filter(shown)
            .filter(|s| s.favorite)
            .count();
        let all = (
            View::All,
            I_GRID,
            "Tous les sons",
            lib.sounds.iter().filter(shown).count(),
        );
        let fav = (View::Favorites, I_STAR_OUTLINE, "Favoris", favorites);
        let online = lock(&self.core.online).items.len();
        let shared = (View::Online, I_GLOBE, "En ligne", online);
        let mixer = (View::Mixer, I_EQUALIZER, "Mixage", 0);
        for (view, icon, name, count) in [all, fav, shared, mixer] {
            self.category_row(ui, view, Some(icon), name, count, None, false);
        }
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            ui.label(RichText::new("Catégories").color(TEXT_3).size(12.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let adding = self.adding_category;
                if icon_button(ui, I_ADD, "Nouvelle catégorie", adding).clicked() {
                    self.adding_category = !adding;
                    self.new_category.clear();
                    if !adding {
                        ui.memory_mut(|m| m.request_focus(Id::unique("new-category")));
                    }
                }
            });
        });
        if self.adding_category {
            let edit = ui.add(
                TextEdit::singleline(&mut self.new_category)
                    .id(Id::unique("new-category"))
                    .hint_text("Nom de la catégorie")
                    .char_limit(60)
                    .desired_width(f32::INFINITY),
            );
            if edit.lost_focus() {
                // Enter creates it; Escape, or a click elsewhere, drops it.
                if ui.input(|i| i.key_pressed(Key::Enter)) {
                    self.create_category();
                }
                self.adding_category = false;
                self.new_category.clear();
            }
        }
        let update = lock(&self.core.update).clone();
        // What the bottom of the column keeps for itself: the settings, and the update.
        let footer = if update.is_some() {
            34.0 + 34.0 + 6.0 + 16.0
        } else {
            34.0 + 16.0
        };
        ScrollArea::vertical()
            .auto_shrink([false, true])
            .max_height((ui.available_height() - footer).max(0.0))
            .show(ui, |ui| {
                for c in lib.categories.iter().filter(|c| lib.category_shown(&c.id)) {
                    let failed = c
                        .hotkey
                        .as_ref()
                        .is_some_and(|h| snap.failed_hotkeys.contains(h));
                    self.category_row(
                        ui,
                        View::Category(c.id.clone()),
                        None,
                        &c.name,
                        c.sound_ids.len(),
                        Some(c),
                        failed,
                    );
                }
            });
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.add_space(8.0);
            if side_button(ui, I_SETTINGS, "Réglages", self.settings).clicked() {
                self.open_settings();
            }
            if let Some(release) = update {
                ui.add_space(6.0);
                let busy = self.core.installing_update();
                // A click opens the window that says what the update does, and only then does
                // it start: closing Bruitage must not be a surprise in the middle of a call.
                let (text, hover) = match (busy, release.asset.is_some()) {
                    (true, _) => ("Mise à jour…".to_string(), "Voir où en est la mise à jour"),
                    (false, true) => (
                        format!("Mettre à jour vers {}", release.version),
                        "Voir ce que fait la mise à jour, puis la lancer",
                    ),
                    (false, false) => (
                        format!("Version {} disponible", release.version),
                        "Voir cette version sur GitHub",
                    ),
                };
                if icon_toggle(ui, I_UPDATE, &text, true)
                    .on_hover_text(hover)
                    .clicked()
                {
                    self.update_open = true;
                }
            }
        });
    }

    /// The profile in use, and the way to change it, make one or edit the one in use.
    fn profile_picker(&mut self, ui: &mut Ui, lib: &Library) {
        let active = lib.active_profile();
        let text = active.map_or("Aucun profil", |p| p.name.as_str());
        let (mut switch, mut new, mut edit) = (None, false, None);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            combo("profil")
                .selected_text(text)
                .width(ui.available_width() - 8.0)
                .show_ui(ui, |ui| {
                    for p in &lib.profiles {
                        let current = active.is_some_and(|a| a.id == p.id);
                        if ui.selectable_label(current, &p.name).clicked() && !current {
                            switch = Some(p.id.clone());
                        }
                    }
                    if !lib.profiles.is_empty() {
                        ui.separator();
                    }
                    if ui.selectable_label(false, "Nouveau profil…").clicked() {
                        new = true;
                    }
                    if let Some(p) = active.filter(|p| p.id != DEFAULT_PROFILE)
                        && ui
                            .selectable_label(false, format!("Modifier « {} »…", p.name))
                            .clicked()
                    {
                        edit = Some(p);
                    }
                })
                .response
                .on_hover_text(
                    "Un profil retient le mixage (volumes, micros ajoutés, réduction de bruit) et les catégories affichées, pour un jeu ou une soirée",
                );
        });
        ui.add_space(6.0);
        if let Some(id) = switch {
            self.core.switch_profile(&id);
        }
        if new {
            self.profile = Some(ProfileDialog::new(lib));
        } else if let Some(p) = edit {
            self.profile = Some(ProfileDialog::edit(p, lib));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn category_row(
        &mut self,
        ui: &mut Ui,
        view: View,
        icon: Option<&str>,
        name: &str,
        count: usize,
        category: Option<&Category>,
        hotkey_failed: bool,
    ) {
        let selected = self.view == view;
        let (rect, mut resp) =
            ui.allocate_exact_size(vec2(ui.available_width(), SIDE_ROW), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, name));
        if let Some(c) = category {
            resp = resp.on_hover_text("Clic droit : raccourci qui joue un de ses sons au hasard");
            resp.context_menu(|ui| {
                if ui.button("Raccourci : un son au hasard…").clicked() {
                    self.category_hotkey = Some(CategoryHotkey::new(&c.id));
                    ui.close();
                }
            });
        }
        let remove_rect =
            Rect::from_center_size(pos2(rect.right() - 16.0, rect.center().y), vec2(24.0, 24.0));
        let remove = category.map(|c| {
            ui.interact(
                remove_rect,
                Id::unique(("remove-cat", &c.id)),
                Sense::click(),
            )
            .on_hover_text("Supprimer la catégorie")
        });
        let hovered = resp.hovered() || remove.as_ref().is_some_and(|r| r.hovered());
        let p = ui.painter();
        if selected {
            p.rect_filled(rect, RADIUS, ACCENT_SOFT);
        } else if hovered {
            p.rect_filled(rect, RADIUS, SURFACE_2);
        }
        if resp.has_focus() {
            p.rect_stroke(rect, RADIUS, Stroke::new(1.5, ACCENT), StrokeKind::Inside);
        }
        let (text_color, count_color) = if selected {
            (ACCENT, ACCENT)
        } else {
            (TEXT_2, TEXT_3)
        };
        // From the right: the count (or the remove button), the hotkey, the name.
        let show_remove = hovered && remove.is_some();
        // No number for the console, nor for the friends' library before it is read.
        let no_count = view == View::Mixer || view == View::Online && count == 0;
        let mut right = if !show_remove && no_count {
            rect.right()
        } else if !show_remove {
            p.text(
                pos2(rect.right() - 10.0, rect.center().y),
                Align2::RIGHT_CENTER,
                count.to_string(),
                egui::FontId::proportional(12.0),
                count_color,
            )
            .left()
        } else {
            let r = remove.as_ref().unwrap();
            if r.hovered() {
                p.rect_filled(remove_rect, RADIUS, HOVER);
            }
            p.text(
                remove_rect.center(),
                Align2::CENTER_CENTER,
                I_CLOSE,
                icon_font(10.0),
                if r.hovered() { DANGER } else { TEXT_2 },
            );
            remove_rect.left()
        };
        if let Some(key) = category.and_then(|c| c.hotkey.as_deref()) {
            let chip = key_chip(
                ui,
                right - 6.0,
                rect.center().y,
                &keys::format_accelerator(key),
                hotkey_failed,
            );
            right = chip.left();
        }
        let mut left = rect.left() + 12.0;
        if let Some(icon) = icon {
            ui.painter().text(
                pos2(left, rect.center().y),
                Align2::LEFT_CENTER,
                icon,
                icon_font(14.0),
                text_color,
            );
            left += 26.0;
        }
        let galley = ui.painter().layout(
            name.to_string(),
            egui::FontId::proportional(14.0),
            text_color,
            right - left - 6.0,
        );
        ui.painter().galley(
            pos2(left, rect.center().y - galley.size().y / 2.0),
            galley,
            text_color,
        );
        if let (Some(r), Some(c)) = (&remove, category)
            && r.clicked()
        {
            self.confirm = Some(Confirm::RemoveCategory {
                id: c.id.clone(),
                name: c.name.clone(),
            });
        } else if resp.clicked() {
            if view == View::Online {
                self.core.online_refresh();
            }
            self.set_view(view);
        }
    }

    fn create_category(&mut self) {
        let name = self.new_category.trim().to_string();
        if name.is_empty() {
            return;
        }
        let id = self.core.edit(|lib| {
            if let Some(c) = lib
                .categories
                .iter()
                .find(|c| c.name.to_lowercase() == name.to_lowercase())
            {
                c.id.clone()
            } else {
                let c = Category {
                    id: crate::model::new_id(),
                    name,
                    sound_ids: Vec::new(),
                    hotkey: None,
                };
                let id = c.id.clone();
                lib.categories.push(c);
                id
            }
        });
        self.core.save_now();
        self.set_view(View::Category(id));
        self.new_category.clear();
    }
}
