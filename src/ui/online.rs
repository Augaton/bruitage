// The friends' shared library: the invitation to it, then its sounds.
use eframe::egui::{
    self, Align, FontId, Layout, Rect, RichText, ScrollArea, Sense, TextEdit, Ui, pos2, vec2,
};

use super::App;
use super::dialogs::Confirm;
use super::theme::*;
use super::widgets::*;
use crate::model::search_key;
use crate::online::{Remote, Server};
use crate::state::{lock, remote_image};

const ROW: f32 = 76.0;

impl App {
    pub(super) fn online(&mut self, ui: &mut Ui) {
        if self.core.server().is_err() {
            self.online_login(ui);
            return;
        }
        let (loading, error, busy) = {
            let o = lock(&self.core.online);
            (o.loading, o.error.clone(), o.busy.clone())
        };
        let q = search_key(self.query.trim());
        // Positions only: at each frame, just the rows on screen are copied.
        let shown: Vec<usize> = lock(&self.core.online)
            .items
            .iter()
            .enumerate()
            .filter(|(_, x)| q.is_empty() || search_key(&x.title).contains(&q))
            .map(|(i, _)| i)
            .collect();
        // What "Tout ajouter" would fetch, among the sounds shown.
        let revision = self.core.revision();
        if self.downloaded.0 != revision {
            self.downloaded = (revision, self.core.downloaded_titles());
        }
        let have = &self.downloaded.1;
        let missing: Vec<usize> = {
            let o = lock(&self.core.online);
            shown
                .iter()
                .copied()
                .filter(|&i| {
                    o.items.get(i).is_some_and(|x| {
                        !x.mine && !busy.contains(&x.id) && !have.contains(&x.title.to_lowercase())
                    })
                })
                .collect()
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new("Bibliothèque en ligne").heading().color(TEXT));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(14.0);
                if ui.button("Changer de serveur").clicked() {
                    self.confirm = Some(Confirm::LeaveServer);
                }
                if ui
                    .add_enabled(!loading, egui::Button::new("Actualiser"))
                    .clicked()
                {
                    self.core.online_refresh();
                }
                let label = format!("Tout ajouter ({})", missing.len());
                if !missing.is_empty() && ui.button(label).clicked() {
                    let items = {
                        let o = lock(&self.core.online);
                        missing
                            .iter()
                            .filter_map(|&i| o.items.get(i).cloned())
                            .collect()
                    };
                    self.core.online_add_all(items);
                }
            });
        });
        ui.add_space(GAP);
        if let Some(e) = error {
            ui.label(RichText::new(e).color(DANGER));
            return;
        }
        if shown.is_empty() {
            let text = if loading {
                "Chargement…"
            } else if q.is_empty() {
                "Rien pour l’instant. Ouvre un de tes sons (bouton •••) puis « Partager »."
            } else {
                "Aucun son ne correspond à la recherche."
            };
            ui.label(RichText::new(text).color(TEXT_2));
            return;
        }
        ui.spacing_mut().item_spacing.y = GAP;
        ScrollArea::vertical()
            .auto_shrink(false)
            .show_rows(ui, ROW, shown.len(), |ui, range| {
                let rows: Vec<Remote> = {
                    let o = lock(&self.core.online);
                    shown[range]
                        .iter()
                        .filter_map(|&i| o.items.get(i).cloned())
                        .collect()
                };
                for item in &rows {
                    let added = self.downloaded.1.contains(&item.title.to_lowercase());
                    self.online_row(ui, item, busy.contains(&item.id), added);
                }
            });
    }

    fn online_row(&mut self, ui: &mut Ui, item: &Remote, busy: bool, added: bool) {
        let width = ui.available_width() - 14.0; // room for the floating scroll bar
        let (rect, _) = ui.allocate_exact_size(vec2(width, ROW), Sense::hover());
        ui.painter().rect_filled(rect, RADIUS, SURFACE_2);
        let square = Rect::from_min_size(rect.min + vec2(10.0, 10.0), vec2(56.0, 56.0));
        let picture = item
            .image
            .then(|| self.picture(ui.ctx(), remote_image(&item.id)))
            .flatten();
        cover(ui, square, &item.title, picture.as_ref());
        let text = Rect::from_min_max(
            pos2(square.right() + 12.0, rect.top() + 16.0),
            pos2(rect.right() - 10.0, rect.bottom() - 10.0),
        );
        // A child that takes no room of its own: the row is already allocated.
        let mut buttons = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(text)
                .layout(Layout::right_to_left(Align::Min)),
        );
        buttons.add_enabled_ui(!busy, |ui| {
            if added {
                ui.add_enabled(false, egui::Button::new("Déjà ajouté"));
            } else if primary(ui, "Ajouter").clicked() {
                self.core.online_add(item.clone());
            }
            if ui
                .button("Écouter")
                .on_hover_text("Dans ton casque seulement")
                .clicked()
            {
                self.core.online_listen(item.clone());
            }
            if item.mine && danger(ui, "Retirer").clicked() {
                self.confirm = Some(Confirm::RemoveOnline {
                    id: item.id.clone(),
                    title: item.title.clone(),
                });
            }
        });
        let buttons_left = buttons.min_rect().left();
        let painter = ui.painter().with_clip_rect(Rect::from_min_max(
            text.min,
            pos2(buttons_left - GAP, rect.bottom()),
        ));
        painter.text(
            text.min,
            egui::Align2::LEFT_TOP,
            &item.title,
            FontId::new(14.0, strong()),
            TEXT,
        );
        let author = if item.mine {
            "Partagé par toi".to_string()
        } else {
            format!("Partagé par {}", item.author)
        };
        painter.text(
            text.min + vec2(0.0, 24.0),
            egui::Align2::LEFT_TOP,
            author,
            FontId::proportional(12.0),
            TEXT_3,
        );
    }

    fn online_login(&mut self, ui: &mut Ui) {
        ui.add_space((ui.available_height() * 0.2).max(16.0));
        ui.vertical_centered(|ui| {
            ui.set_max_width(380.0);
            ui.label(RichText::new("Les sons de tes amis").heading().color(TEXT));
            ui.add_space(4.0);
            ui.label(
                RichText::new("Colle l’invitation que t’a donnée la personne qui héberge.")
                    .color(TEXT_2),
            );
            ui.add_space(14.0);
            field_label(ui, "Invitation");
            // Hidden: it holds your code, and the window may be on a stream.
            let field = ui.add(
                TextEdit::singleline(&mut self.invitation)
                    .password(true)
                    .hint_text("https://adresse#code")
                    .char_limit(300)
                    .desired_width(380.0),
            );
            ui.add_space(14.0);
            let check = Server::invited(&self.invitation);
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let clicked = ui
                .add_enabled_ui(check.is_ok(), |ui| primary(ui, "Se connecter").clicked())
                .inner;
            match check {
                Ok(server) if clicked || enter => {
                    let (url, code) = server.parts();
                    self.invitation.clear();
                    self.core.change(|l| {
                        l.settings.library_url = url;
                        l.settings.library_code = code;
                    });
                    self.core.online_refresh();
                }
                Err(e) if !self.invitation.is_empty() => {
                    ui.label(RichText::new(e).color(DANGER));
                }
                _ => {}
            }
        });
    }
}
