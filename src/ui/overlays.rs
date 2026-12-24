// What comes over the window or into it: the toasts, the drop zone, a paste, a drop.

use super::*;

/// How long a toast stays.
fn shown_for(t: &Toast) -> Duration {
    if t.undo {
        crate::state::UNDO_FOR
    } else {
        Duration::from_millis(if t.error { 8000 } else { 3500 })
    }
}

impl App {
    pub(super) fn drop_overlay(&self, ctx: &Context) {
        if ctx.input(|i| i.raw.hovered_files.is_empty()) {
            return;
        }
        let screen = ctx.content_rect();
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            Id::unique("drop"),
        ));
        painter.rect_filled(screen, 0, BG.gamma_multiply(0.85));
        painter.rect_stroke(
            screen.shrink(16.0),
            10,
            Stroke::new(2.0, ACCENT),
            StrokeKind::Inside,
        );
        painter.text(
            screen.center(),
            Align2::CENTER_CENTER,
            "Dépose tes fichiers audio ou dossiers pour les ajouter",
            egui::FontId::new(17.0, strong()),
            TEXT,
        );
    }

    pub(super) fn toasts_ui(&mut self, ctx: &Context) {
        let now = std::time::Instant::now();
        let core = &self.core;
        self.toasts.retain(|t| {
            now.duration_since(t.at) < shown_for(t) && (!t.undo || core.undoable(t.at))
        });
        while self.toasts.len() > 3 {
            // The one that can undo is the last to go: it is the only way back.
            let oldest = self.toasts.iter().position(|t| !t.undo).unwrap_or(0);
            self.toasts.remove(oldest);
        }
        if self.toasts.is_empty() {
            return;
        }
        let next = self
            .toasts
            .iter()
            .map(|t| shown_for(t).saturating_sub(now.duration_since(t.at)))
            .min();
        if let Some(d) = next {
            ctx.request_repaint_after(d);
        }
        let (mut dismiss, mut undo) = (None, None);
        // At the bottom of the sounds, left of the right column; at the bottom left while a
        // dialog is open, where its buttons are not.
        let anchor = if self.dialog_open() {
            (Align2::LEFT_BOTTOM, vec2(16.0, -16.0))
        } else {
            (Align2::RIGHT_BOTTOM, vec2(-(MICRO_WIDTH + 16.0), -16.0))
        };
        egui::Area::new(Id::unique("toasts"))
            .anchor(anchor.0, anchor.1)
            .order(egui::Order::Tooltip)
            .show(ctx, |ui| {
                ui.set_max_width(380.0);
                for (i, t) in self.toasts.iter().enumerate() {
                    let mut clicked = false;
                    let r = Frame::new()
                        .fill(SURFACE_3)
                        .stroke(Stroke::new(1.0, if t.error { DANGER } else { LINE_STRONG }))
                        .corner_radius(RADIUS)
                        .inner_margin(Margin::symmetric(12, 9))
                        .shadow(egui::Shadow {
                            offset: [0, 4],
                            blur: 14,
                            spread: 0,
                            color: egui::Color32::from_black_alpha(110),
                        })
                        .show(ui, |ui| {
                            ui.set_max_width(356.0);
                            ui.add(
                                Label::new(RichText::new(&t.text).color(if t.error {
                                    DANGER
                                } else {
                                    TEXT
                                }))
                                .wrap(),
                            );
                            if t.undo {
                                ui.add_space(4.0);
                                clicked = ui.button("Annuler").clicked();
                            }
                        })
                        .response;
                    if clicked {
                        undo = Some(t.at);
                    }
                    // Over its button, a toast that takes clicks would take them all.
                    if !t.undo && r.interact(Sense::click()).clicked() {
                        dismiss = Some(i);
                    }
                }
            });
        if let Some(i) = dismiss {
            self.toasts.remove(i);
        }
        if let Some(at) = undo {
            self.core.undo_removal(at);
        }
    }

    /// Ctrl+V on the window (no text field focused) with a link: the link dialog, filled in.
    pub(super) fn handle_paste(&mut self, ctx: &Context) {
        if !self.idle(ctx) {
            return;
        }
        let pasted = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Paste(t) => Some(t.trim().to_string()),
                _ => None,
            })
        });
        if let Some(url) = pasted.filter(|t| t.len() > 8 && t[..8].eq_ignore_ascii_case("https://"))
        {
            self.link = Some(LinkDialog::new(&url));
        }
    }

    pub(super) fn handle_drop(&mut self, ctx: &Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        if dropped.is_empty() {
            return;
        }
        let core = self.core.clone();
        let category = self.view_category();
        std::thread::spawn(move || {
            let paths = store::expand_paths(&dropped);
            core.add_paths(&paths, category.as_deref());
        });
    }
}
