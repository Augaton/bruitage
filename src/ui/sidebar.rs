// The left rail, 64 pixels: the places (all the sounds, favorites, the friends' library, the
// mixing), the categories, the profile in use, and the settings. One tile each, its name and what
// it holds in a tooltip: see `widgets/rail.rs`.

use eframe::egui::{Popup, RectAlign, ScrollArea, style::ScrollStyle};

use super::*;

/// "1 son", "14 sons".
fn sounds(n: usize) -> String {
    format!("{n} {}", if n > 1 { "sons" } else { "son" })
}

impl App {
    /// The left rail: the logo, the profile, where the sounds are (all, favorites, the friends'
    /// library, the mixing), one tile a category, and at the bottom the settings and the update,
    /// when there is one.
    pub(super) fn sidebar(&mut self, ui: &mut Ui, snap: &Snapshot) {
        let lib = &snap.lib;
        ui.spacing_mut().item_spacing.y = 0.0;
        // Level with the top bar.
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 60.0), Sense::hover());
        logo(
            ui,
            Rect::from_center_size(row.center(), egui::Vec2::splat(32.0)),
        );
        self.profile_tile(ui, lib);
        rail_rule(ui);
        let hidden = lib.hidden_sounds();
        let shown = |s: &&Arc<Sound>| !hidden.contains(s.id.as_str());
        let all = lib.sounds.iter().filter(shown).count();
        let favorites = lib
            .sounds
            .iter()
            .filter(shown)
            .filter(|s| s.favorite)
            .count();
        // No number for the mixing, nor for the friends' library before it is read.
        let online = lock(&self.core.online).items.len();
        let places = [
            (View::All, I_GRID, "Tous les sons", Some(all)),
            (View::Favorites, I_STAR_OUTLINE, "Favoris", Some(favorites)),
            (
                View::Online,
                I_GLOBE,
                "En ligne",
                Some(online).filter(|&n| n > 0),
            ),
            (View::Mixer, I_EQUALIZER, "Mixage", None),
            (View::Voice, I_MIC, "Voix", None),
        ];
        for (view, icon, name, count) in places {
            let effect = lib.settings.voice_effect().filter(|_| view == View::Voice);
            let detail = match effect {
                Some((effect, _)) => format!("{} : les autres l’entendent", effect.label()),
                None => count.map(sounds).unwrap_or_default(),
            };
            let selected = self.view == view;
            let badge = effect.map(|_| ACCENT);
            if rail_tile(ui, Face::Icon(icon), name, &detail, selected, badge).clicked() {
                if view == View::Online {
                    self.core.online_refresh();
                }
                self.set_view(view);
            }
        }
        rail_rule(ui);
        let update = lock(&self.core.update).clone();
        // What the bottom of the rail keeps for itself: the settings, the update, and the tile
        // that makes a category, which stays in view when the categories scroll.
        let tiles = if update.is_some() { 3.0 } else { 2.0 };
        let footer = tiles * RAIL_ROW + 16.0;
        // A thin bar over the right edge of the tiles, there while there is more to see: a rail
        // this narrow has no room for a bar of its own, and no label to say that some are hidden.
        let mut bar = ScrollStyle::floating();
        bar.dormant_handle_opacity = 0.6;
        ui.style_mut().spacing.scroll = bar;
        // Its category went (another profile puts it aside): the field must not come back with it.
        let gone = |id: &str| lib.category(id).is_none() || !lib.category_shown(id);
        if self.renaming.as_ref().is_some_and(|(id, _)| gone(id)) {
            self.renaming = None;
        }
        ScrollArea::vertical()
            .auto_shrink([false, true])
            .max_height((ui.available_height() - footer).max(0.0))
            .show(ui, |ui| {
                let mut target = None;
                // Let go while the grid was not drawn (another page, no sound left): forgotten.
                if !ui.input(|i| i.pointer.any_down() || i.pointer.any_released()) {
                    self.drag = None;
                }
                if let Some(drag) = &mut self.drag {
                    drag.category = None;
                }
                for c in lib.categories.iter().filter(|c| lib.category_shown(&c.id)) {
                    // By its id: the keyboard focus follows a category that moves.
                    let tile = ui
                        .push_id(&c.id, |ui| self.category_tile(ui, snap, c))
                        .inner;
                    target = target.or_else(|| self.category_target(ui, &tile, c));
                    self.sound_over(ui, &tile, c);
                }
                self.scroll_rail(ui);
                self.end_category_drag(ui, target);
            });
        self.new_category_tile(ui);
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.add_space(8.0);
            if rail_tile(
                ui,
                Face::Icon(I_SETTINGS),
                "Réglages",
                "",
                self.settings,
                None,
            )
            .clicked()
            {
                self.open_settings();
            }
            if let Some(release) = update {
                let busy = self.core.installing_update();
                // A click opens the window that says what the update does, and only then does
                // it start: closing Bruitage must not be a surprise in the middle of a call.
                let (text, detail) = match (busy, release.asset.is_some()) {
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
                if rail_tile(ui, Face::Icon(I_UPDATE), &text, detail, false, Some(ACCENT)).clicked()
                {
                    self.update_open = true;
                }
            }
        });
    }

    /// The profile in use, and the way to change it, make one or edit the one in use.
    fn profile_tile(&mut self, ui: &mut Ui, lib: &Library) {
        let active = lib.active_profile();
        let name = active.map_or("Aucun profil", |p| p.name.as_str());
        let letter = active.map_or_else(|| "?".to_string(), |p| initial(&p.name));
        let title = format!("Profil : {name}");
        let tile = rail_tile(
            ui,
            Face::Initial(&letter),
            &title,
            "Changer, créer ou modifier",
            false,
            None,
        );
        let (mut switch, mut new, mut edit) = (None, false, None);
        Popup::menu(&tile).align(RectAlign::RIGHT_START).show(|ui| {
            ui.set_max_width(260.0);
            // What a profile is, here and not in a tooltip: the way to a profile is a tile.
            hint(
                ui,
                "Un profil retient le mixage (volumes, micros ajoutés, réduction de bruit) et les catégories affichées, pour un jeu ou une soirée.",
            );
            ui.separator();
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
        });
        if let Some(id) = switch {
            self.core.switch_profile(&id);
        }
        if new {
            self.profile = Some(ProfileDialog::new(lib));
        } else if let Some(p) = edit {
            self.profile = Some(ProfileDialog::edit(p, lib));
        }
    }

    /// A category: a click shows its sounds; a right click renames it, gives it a shortcut, or
    /// deletes it; dragged, it takes another place.
    fn category_tile(&mut self, ui: &mut Ui, snap: &Snapshot, c: &Category) -> egui::Response {
        let failed = c
            .hotkey
            .as_ref()
            .is_some_and(|h| snap.failed_hotkeys.contains(h));
        let mut detail = sounds(c.sound_ids.len());
        if let Some(key) = &c.hotkey {
            let key = keys::format_accelerator(key);
            detail += &if failed {
                format!("\nRaccourci {key} indisponible : une autre application l’utilise déjà")
            } else {
                format!("\nRaccourci : {key}")
            };
        }
        detail += "\nClic droit : renommer (F2), raccourci, supprimer (Suppr)\nGlisser : déplacer (Alt + Haut ou Bas)";
        let view = View::Category(c.id.clone());
        let selected = self.view == view;
        let tile = rail_tile(
            ui,
            Face::Cover(&c.name),
            &c.name,
            &detail,
            selected,
            failed.then_some(DANGER),
        )
        .interact(Sense::drag());
        if tile.drag_started() {
            self.category_drag = Some(c.id.clone());
        }
        if self.category_drag.as_ref() == Some(&c.id) {
            ui.painter()
                .rect_filled(tile.rect, 0, theme::SURFACE.gamma_multiply(0.6));
        }
        // Before the menu that opens it: the click on « Renommer… » is a click outside the field.
        self.rename_field(&tile, c);
        let delete = Confirm::RemoveCategory {
            id: c.id.clone(),
            name: c.name.clone(),
        };
        // The keys for whoever has no right click; the window asks before it deletes.
        if tile.has_focus() {
            let alt = |key| ui.input_mut(|i| i.consume_key(Modifiers::ALT, key));
            let (up, down) = (alt(Key::ArrowUp), alt(Key::ArrowDown));
            if up || down {
                self.core.change(|lib| lib.shift_category(&c.id, down));
            }
            if ui.input(|i| i.key_pressed(Key::F2)) {
                self.renaming = Some((c.id.clone(), c.name.clone()));
            }
            if ui.input(|i| i.key_pressed(Key::Delete)) {
                self.confirm = Some(delete);
                return tile;
            }
        }
        tile.context_menu(|ui| {
            if ui.button("Renommer…").clicked() {
                self.renaming = Some((c.id.clone(), c.name.clone()));
                ui.close();
            }
            if ui.button("Raccourci : un son au hasard…").clicked() {
                self.category_hotkey = Some(CategoryHotkey::new(&c.id));
                ui.close();
            }
            if ui.button("Supprimer la catégorie…").clicked() {
                self.confirm = Some(delete);
                ui.close();
            }
        });
        if tile.clicked() {
            self.set_view(view);
        }
        tile
    }

    /// The field to rename `c`, next to its tile. A name that is refused stays in it.
    fn rename_field(&mut self, tile: &egui::Response, c: &Category) {
        let Some((_, name)) = self.renaming.as_mut().filter(|(id, _)| *id == c.id) else {
            return;
        };
        let mut open = true;
        let renamed = category_field(tile, &mut open, name).then(|| {
            let name = name.clone();
            self.core.change(|lib| lib.rename_category(&c.id, &name))
        });
        match renamed {
            Some(Err(e)) => {
                self.core.toast(e, true);
                keep_category_field(&tile.ctx);
            }
            _ if open => {}
            _ => self.renaming = None,
        }
    }

    /// Where the dragged category would go, if the pointer is over the tile of `c`: next to it,
    /// after it (true) or before. A line shows it.
    fn category_target(
        &self,
        ui: &Ui,
        tile: &egui::Response,
        c: &Category,
    ) -> Option<(String, bool)> {
        let dragged = self.category_drag.as_ref()?;
        let p = ui.input(|i| i.pointer.interact_pos())?;
        // Only what shows of the list: a tile scrolled out of it is under something else.
        if *dragged == c.id || !tile.rect.intersect(ui.clip_rect()).contains(p) {
            return None;
        }
        let after = p.y > tile.rect.center().y;
        let y = if after {
            tile.rect.bottom() - 1.0
        } else {
            tile.rect.top() + 1.0
        };
        let x = tile.rect.shrink2(vec2(10.0, 0.0)).x_range();
        ui.painter().hline(x, y, Stroke::new(3.0, ACCENT));
        Some((c.id.clone(), after))
    }

    /// A sound dragged from the grid, over the tile of `c`: let go there, it goes in it.
    fn sound_over(&mut self, ui: &Ui, tile: &egui::Response, c: &Arc<Category>) {
        let Some(drag) = &mut self.drag else { return };
        let row = tile.rect.intersect(ui.clip_rect());
        if ui.input(|i| i.pointer.interact_pos().is_some_and(|p| row.contains(p))) {
            let edge = Stroke::new(2.0, ACCENT);
            ui.painter()
                .rect_stroke(tile.rect.shrink(1.0), RADIUS, edge, StrokeKind::Inside);
            drag.category = Some(c.clone());
        }
    }

    /// Something dragged and held near an end of the list scrolls it.
    fn scroll_rail(&self, ui: &mut Ui) {
        let Some(p) = ui.input(|i| i.pointer.interact_pos()) else {
            return;
        };
        let clip = ui.clip_rect();
        let sound = self.drag.is_some() && clip.x_range().contains(p.x);
        if !sound && self.category_drag.is_none() {
            return;
        }
        if p.y < clip.top() + 20.0 {
            ui.scroll_with_delta(vec2(0.0, 8.0));
        } else if p.y > clip.bottom() - 20.0 {
            ui.scroll_with_delta(vec2(0.0, -8.0));
        }
    }

    /// Released, the dragged category takes its new place.
    fn end_category_drag(&mut self, ui: &mut Ui, target: Option<(String, bool)>) {
        if self.category_drag.is_none() {
            return;
        }
        if ui.input(|i| i.pointer.any_down()) {
            ui.set_cursor_icon(CursorIcon::Grabbing);
            ui.request_repaint(); // the scrolling goes on while the pointer stays still
            return;
        }
        if let (Some(id), Some((target, after))) = (self.category_drag.take(), target) {
            self.core
                .change(|lib| lib.move_category(&id, &target, after));
        }
    }

    /// The tile that makes a category: it opens a small field to type the name in.
    fn new_category_tile(&mut self, ui: &mut Ui) {
        let adding = self.adding_category;
        let add = rail_tile(ui, Face::Add(I_ADD), "Nouvelle catégorie", "", adding, None);
        if add.clicked() {
            self.adding_category = !adding;
            self.new_category.clear();
        }
        if category_field(&add, &mut self.adding_category, &mut self.new_category) {
            self.create_category();
        }
        if !self.adding_category {
            self.new_category.clear();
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
                lib.categories.push(c.into());
                id
            }
        });
        self.core.save_now();
        self.set_view(View::Category(id));
        self.new_category.clear();
    }
}
