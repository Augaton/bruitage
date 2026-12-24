// The sounds of the middle: the pads, the selection, and how they are sorted and dragged.

use super::*;

impl App {
    pub(super) fn grid(
        &mut self,
        ui: &mut Ui,
        snap: &Arc<Snapshot>,
        voices: &[VoiceInfo],
        status: &Status,
    ) {
        let lib = &snap.lib;
        self.refresh_visible(snap);
        if self.view == View::Online {
            self.online(ui);
            return;
        }
        if self.view == View::Mixer {
            self.mixer_page(ui, lib, status);
            return;
        }
        if !lib.sounds.is_empty() {
            self.view_title(ui, lib);
        }
        if !self.selected.is_empty() {
            self.selection_bar(ui, lib);
        }
        if self.visible.is_empty() {
            self.empty_state(ui, lib, status);
            return;
        }
        let list: Vec<&Sound> = self.visible.iter().map(|&i| &*lib.sounds[i]).collect();
        let (missing, failed) = (&snap.missing, &snap.failed_hotkeys);
        let mut counts: HashMap<&str, usize> = HashMap::new();
        let mut progress: HashMap<&str, f32> = HashMap::new(); // newest voice of each sound
        for v in voices {
            *counts.entry(&v.sound_id).or_default() += 1;
            let p = self
                .seeking
                .get(&v.id)
                .copied()
                .unwrap_or(if v.duration > 0.0 {
                    (v.position / v.duration) as f32
                } else {
                    0.0
                });
            progress.insert(&v.sound_id, p);
        }

        let width = ui.available_width() - 14.0; // room for the floating scroll bar
        let cols = (((width + GAP) / (PAD_MIN_WIDTH + GAP)).floor() as usize).max(1);
        let pad_w = (width - GAP * (cols - 1) as f32) / cols as f32;
        let rows = list.len().div_ceil(cols);
        // Sounds move by dragging only where the grid shows their own order, all of them.
        let draggable = lib.settings.sort == Sort::Manual && self.query.trim().is_empty();
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let mut target = None;
        let mut hovered = false;
        ui.spacing_mut().item_spacing.y = GAP;
        ScrollArea::vertical()
            .auto_shrink(false)
            .show_rows(ui, PAD_HEIGHT, rows, |ui, range| {
                // Held near the top or bottom edge, a dragged sound scrolls the grid.
                if self.drag.is_some()
                    && let Some(p) = pointer
                {
                    let clip = ui.clip_rect();
                    if p.y < clip.top() + 40.0 {
                        ui.scroll_with_delta(vec2(0.0, 12.0));
                    } else if p.y > clip.bottom() - 40.0 {
                        ui.scroll_with_delta(vec2(0.0, -12.0));
                    }
                }
                for row in range {
                    let (row_rect, _) =
                        ui.allocate_exact_size(vec2(width, PAD_HEIGHT), Sense::hover());
                    for (col, sound) in list.iter().skip(row * cols).take(cols).enumerate() {
                        let rect = Rect::from_min_size(
                            row_rect.min + vec2(col as f32 * (pad_w + GAP), 0.0),
                            vec2(pad_w, PAD_HEIGHT),
                        );
                        let playing = counts.get(sound.id.as_str()).copied().unwrap_or(0);
                        let picture = self.sound_picture(ui.ctx(), sound);
                        let view = Pad {
                            title: &sound.title,
                            picture: picture.as_ref(),
                            hotkey: sound.hotkey.as_deref().map(keys::format_accelerator),
                            hotkey_failed: sound
                                .hotkey
                                .as_ref()
                                .is_some_and(|h| failed.contains(h)),
                            favorite: sound.favorite,
                            missing: missing.contains(&sound.id),
                            selected: self.selected.contains(&sound.id),
                            playing,
                            progress: (playing > 0)
                                .then(|| progress.get(sound.id.as_str()).copied().unwrap_or(0.0)),
                        };
                        let (action, resp) =
                            pad(ui, rect, Id::unique(("pad", &sound.id)), &view, draggable);
                        let resp = resp.on_hover_ui(|ui| {
                            ui.label(&sound.title); // cut off in a small tile
                            hint(ui, "Alt + clic : l’écouter au casque seulement");
                        });
                        if resp.hovered() && !view.missing {
                            hovered = true;
                            self.warm_up(ui.ctx(), sound);
                        }
                        if draggable && resp.drag_started() {
                            self.drag = Some(Drag {
                                id: sound.id.clone(),
                                title: sound.title.clone(),
                                target: None,
                            });
                        }
                        if let Some(drag) = &self.drag {
                            if drag.id == sound.id {
                                ui.painter()
                                    .rect_filled(rect, RADIUS, BG.gamma_multiply(0.6));
                            } else if let Some(p) = pointer
                                && rect.expand(GAP / 2.0).contains(p)
                            {
                                let after = p.x > rect.center().x;
                                let x = if after {
                                    rect.right() + GAP / 2.0
                                } else {
                                    rect.left() - GAP / 2.0
                                };
                                ui.painter()
                                    .vline(x, rect.y_range(), Stroke::new(3.0, ACCENT));
                                target = Some((sound.id.clone(), after));
                            }
                        }
                        match action {
                            PadAction::Play => {
                                let modifiers = ui.input(|i| i.modifiers);
                                self.click_pad(modifiers, &sound.id, &list);
                            }
                            PadAction::Edit => self.editor = Some(Editor::open(sound, lib)),
                            PadAction::None => {}
                        }
                    }
                }
            });
        if !hovered {
            self.hover = None;
        }
        if let Some(drag) = &mut self.drag {
            drag.target = target;
        }
        self.end_drag(ui.ctx());
    }

    /// A sound the pointer rests on is decoded ahead, so the click plays at once. Not one it
    /// only passes over: scrolling the grid would decode the whole library.
    fn warm_up(&mut self, ctx: &Context, sound: &Sound) {
        const REST: f64 = 0.15; // seconds
        let now = ctx.input(|i| i.time);
        match &self.hover {
            Some((id, since)) if *id == sound.id => {
                if now - since >= REST && self.warm.insert(sound.id.clone()) {
                    self.core.engine.preload(&sound.path);
                }
            }
            _ => {
                self.hover = Some((sound.id.clone(), now));
                ctx.request_repaint_after(Duration::from_secs_f64(REST));
            }
        }
    }

    /// A click on a sound plays it; with Alt, for your ears only. With Ctrl, it goes into the
    /// selection or out of it; with Shift, every sound from the last one clicked to this one is
    /// selected.
    fn click_pad(&mut self, modifiers: Modifiers, id: &str, list: &[&Sound]) {
        if modifiers.command {
            listing::toggle(&mut self.selected, &mut self.anchor, id);
        } else if modifiers.shift {
            listing::select_range(&mut self.selected, &mut self.anchor, list, id);
        } else {
            self.focus = Some(id.to_string());
            match list.iter().find(|s| s.id == id) {
                Some(sound) if modifiers.alt => self.core.listen(sound),
                _ => self.core.trigger(id),
            }
        }
    }

    /// The dragged sound follows the pointer; released, it takes its new place.
    fn end_drag(&mut self, ctx: &Context) {
        let Some(drag) = &self.drag else { return };
        if ctx.input(|i| i.pointer.any_down()) {
            ctx.set_cursor_icon(CursorIcon::Grabbing);
            if let Some(p) = ctx.input(|i| i.pointer.interact_pos()) {
                egui::Area::new(Id::unique("drag"))
                    .fixed_pos(p + vec2(14.0, 10.0))
                    .order(egui::Order::Tooltip)
                    .interactable(false)
                    .show(ctx, |ui| {
                        Frame::new()
                            .fill(SURFACE_3)
                            .stroke(Stroke::new(1.0, ACCENT))
                            .corner_radius(RADIUS)
                            .inner_margin(Margin::symmetric(10, 6))
                            .show(ui, |ui| ui.label(RichText::new(&drag.title).color(TEXT)));
                    });
            }
            ctx.request_repaint(); // the edge scrolling goes on while the pointer stays still
            return;
        }
        let Some(Drag {
            id,
            target: Some((target, after)),
            ..
        }) = self.drag.take()
        else {
            return;
        };
        let view = self.view.clone();
        self.core.change(|lib| match &view {
            View::Category(c) => {
                if let Some(c) = lib.category_mut(c) {
                    let at = |x: &str| c.sound_ids.iter().position(|s| s == x);
                    if let (Some(from), Some(to)) = (at(&id), at(&target)) {
                        reorder(&mut c.sound_ids, from, to, after);
                    }
                }
            }
            View::All | View::Favorites | View::Online | View::Mixer => {
                let at = |x: &str| lib.sounds.iter().position(|s| s.id == x);
                if let (Some(from), Some(to)) = (at(&id), at(&target)) {
                    reorder(&mut lib.sounds, from, to, after);
                }
            }
        });
    }

    /// What can be done to the selected sounds at once.
    /// Drawn at every frame: one pass over the library, the selection looked up in its set.
    fn selection_bar(&mut self, ui: &mut Ui, lib: &Library) {
        let (mut n, mut all_favorite) = (0, true);
        for s in lib.sounds.iter().filter(|s| self.selected.contains(&s.id)) {
            n += 1;
            all_favorite &= s.favorite;
        }
        let plural = if n > 1 { "s" } else { "" };
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(format!("{n} son{plural} sélectionné{plural}"))
                    .family(strong())
                    .color(TEXT),
            );
            ui.add_space(8.0);
            ui.menu_button("Ajouter à une catégorie", |ui| {
                if lib.categories.is_empty() {
                    hint(
                        ui,
                        "Aucune catégorie : crée-en une avec le « + » du rail de gauche.",
                    );
                }
                for c in &lib.categories {
                    if ui.button(&c.name).clicked() {
                        let category = c.id.clone();
                        let selected = &self.selected;
                        self.core.change(|lib| {
                            let ids: Vec<String> = lib
                                .sounds
                                .iter()
                                .filter(|s| selected.contains(&s.id))
                                .map(|s| s.id.clone())
                                .collect();
                            if let Some(c) = lib.category_mut(&category) {
                                let present: HashSet<String> =
                                    c.sound_ids.iter().cloned().collect();
                                c.sound_ids
                                    .extend(ids.into_iter().filter(|id| !present.contains(id)));
                            }
                        });
                        self.core
                            .toast(format!("Ajouté{plural} à « {} »", c.name), false);
                        ui.close();
                    }
                }
            });
            if let View::Category(category) = self.view.clone()
                && ui.button("Retirer de la catégorie").clicked()
            {
                let selected = &self.selected;
                self.core.change(|lib| {
                    if let Some(c) = lib.category_mut(&category) {
                        c.sound_ids.retain(|id| !selected.contains(id));
                    }
                });
                self.selected.clear();
            }
            let label = if all_favorite {
                "Retirer des favoris"
            } else {
                "Mettre en favori"
            };
            if ui.button(label).clicked() {
                let selected = &self.selected;
                self.core.change(|lib| {
                    for s in lib.sounds.iter_mut().filter(|s| selected.contains(&s.id)) {
                        Arc::make_mut(s).favorite = !all_favorite;
                    }
                });
            }
            let share = ui
                .add_enabled(
                    self.core.server().is_ok(),
                    egui::Button::new(format!("Partager ({n})")),
                )
                .on_hover_text("Envoie la partie jouée de chacun dans la bibliothèque de tes amis")
                .on_disabled_hover_text("Connecte-toi d’abord à la bibliothèque : « En ligne »");
            if share.clicked() {
                // In the order of the library, and asked first when it is more than one.
                let chosen = lib.sounds.iter().filter(|s| self.selected.contains(&s.id));
                if n > 1 {
                    let ids = chosen.map(|s| s.id.clone()).collect();
                    self.confirm = Some(Confirm::ShareSounds { ids });
                } else {
                    self.core
                        .share_all(chosen.map(|s| Sound::clone(s)).collect());
                    self.selected.clear();
                }
            }
            if danger(ui, "Retirer de la bibliothèque").clicked() {
                self.confirm = Some(Confirm::RemoveSounds {
                    label: format!("{n} son{plural}"),
                    ids: self.selected.iter().cloned().collect(),
                });
            }
            if ui.button("Désélectionner").on_hover_text("Échap").clicked() {
                self.selected.clear();
            }
        });
        ui.add_space(GAP);
    }

    /// The name of what is shown, how many sounds it holds, and how they are sorted.
    fn view_title(&mut self, ui: &mut Ui, lib: &Library) {
        let title = match &self.view {
            View::All => "Tous les sons".to_string(),
            View::Favorites => "Favoris".to_string(),
            View::Category(id) => lib
                .categories
                .iter()
                .find(|c| c.id == *id)
                .map_or_else(String::new, |c| c.name.clone()),
            View::Online | View::Mixer => String::new(),
        };
        // Not under the scroll bar's room, which the grid below leaves free.
        ui.allocate_ui_with_layout(
            vec2(ui.available_width() - 14.0, 48.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.label(RichText::new(title).family(strong()).size(20.0).color(TEXT));
                ui.label(RichText::new(self.visible.len().to_string()).color(TEXT_3));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let mut sort = lib.settings.sort;
                    combo("sort")
                        .selected_text(sort.label())
                        .width(150.0)
                        .show_ui(ui, |ui| {
                            for s in Sort::ALL {
                                ui.selectable_value(&mut sort, s, s.label());
                            }
                        })
                        .response
                        .on_hover_text("« Mon ordre » : glisse un son pour le déplacer");
                    if sort != lib.settings.sort {
                        self.core.change(|lib| lib.settings.sort = sort);
                    }
                    ui.label(RichText::new("Trier :").color(TEXT_3).size(13.0));
                });
            },
        );
    }
}
