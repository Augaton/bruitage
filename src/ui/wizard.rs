// The installation wizard: what a downloaded exe shows the first time, in place of the window,
// when it is not installed. A window without a frame of its own, drawn like the rest of the app.
// It only gathers the choices and shows the progress: the installation is `installer::install_with`.
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use eframe::egui::{
    self, Align, Button, CentralPanel, Color32, Context, Frame, Id, Key, Layout, Margin, Order,
    Panel, Response, RichText, Sense, Spinner, Stroke, StrokeKind, Ui, ViewportCommand, vec2,
};

use super::theme::*;
use super::widgets::{hint, pct, rule, toggle_row};
use crate::installer::{self, Options};
use crate::relaunch;
use crate::state::{VERSION, lock};

/// The size of the window, in points.
pub const SIZE: [f32; 2] = [760.0, 500.0];

/// What the app must do after a frame of the wizard.
pub enum Outcome {
    Stay,
    /// Run as it is, without installing: the exe works from where it is.
    WithoutInstalling,
    /// Close the window, and the app.
    Quit,
}

/// How far the installation is: written by its thread, read by the frames.
struct Progress {
    steps: AtomicUsize,
    result: Mutex<Option<Result<PathBuf, String>>>,
}

enum Step {
    Welcome,
    Options,
    Working(Arc<Progress>),
    Done(PathBuf),
    Failed(String),
}

pub struct Wizard {
    step: Step,
    options: Options,
    launch: bool, // at the end: start the installed app
}

const STEP_NAMES: [&str; 4] = ["Bienvenue", "Options", "Installation", "Terminé"];

impl Wizard {
    pub fn new() -> Wizard {
        Wizard {
            step: Step::Welcome,
            options: Options::default(),
            launch: true,
        }
    }

    fn position(&self) -> usize {
        match self.step {
            Step::Welcome => 0,
            Step::Options => 1,
            Step::Working(_) | Step::Failed(_) => 2,
            Step::Done(_) => 3,
        }
    }

    fn start(&mut self, ctx: &Context) {
        let progress = Arc::new(Progress {
            steps: AtomicUsize::new(0),
            result: Mutex::new(None),
        });
        let (shared, ctx, options) = (progress.clone(), ctx.clone(), self.options);
        thread::spawn(move || {
            let result = installer::install_with(options, &|n| {
                shared.steps.store(n, Ordering::Relaxed);
                ctx.request_repaint();
            });
            *lock(&shared.result) = Some(result);
            ctx.request_repaint();
        });
        self.step = Step::Working(progress);
    }

    pub fn show(&mut self, ui: &mut Ui) -> Outcome {
        let ctx = ui.ctx().clone();
        let finished = match &self.step {
            Step::Working(p) => lock(&p.result).take(),
            _ => None,
        };
        if let Some(result) = finished {
            self.step = match result {
                Ok(exe) => Step::Done(exe),
                Err(e) => Step::Failed(e),
            };
        }
        let mut outcome = Outcome::Stay;
        let working = matches!(self.step, Step::Working(_));

        Panel::top("wizard-title")
            .exact_size(36.0)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(WELL)
                    .inner_margin(Margin::symmetric(14, 0)),
            )
            .show(ui, |ui| {
                // Without a frame of its own, the window is moved by its title bar.
                let drag = ui.interact(ui.max_rect(), ui.scope_id().with("drag"), Sense::drag());
                if drag.drag_started() {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }
                ui.horizontal_centered(|ui| {
                    ui.label(
                        RichText::new("Installation de Bruitage")
                            .size(12.0)
                            .color(TEXT_2),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_enabled_ui(!working, |ui| {
                            let close = ui.add(
                                Button::new(
                                    RichText::new(I_CLOSE).font(icon_font(11.0)).color(TEXT_2),
                                )
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::NONE),
                            );
                            if close.on_hover_text("Fermer").clicked() {
                                outcome = Outcome::Quit;
                            }
                        });
                    });
                });
            });

        Panel::bottom("wizard-footer")
            .exact_size(64.0)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(SURFACE)
                    .stroke(Stroke::new(1.0, LINE))
                    .inner_margin(Margin::symmetric(24, 0)),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    hint(ui, "Pour ton compte seulement, sans droits administrateur.");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        // Enter goes on, unless a button or a switch has the focus: it has its own.
                        let enter = ctx.input(|i| i.key_pressed(Key::Enter))
                            && ctx.memory(|m| m.focused().is_none());
                        if let Some(next) = self.footer(ui, &ctx, enter) {
                            outcome = next;
                        }
                    });
                });
            });

        Panel::left("wizard-steps")
            .resizable(false)
            .exact_size(SIDEBAR_WIDTH)
            .frame(
                Frame::new()
                    .fill(SURFACE)
                    .inner_margin(Margin::symmetric(20, 28)),
            )
            .show(ui, |ui| self.sidebar(ui));

        CentralPanel::default()
            .frame(Frame::new().fill(BG).inner_margin(Margin {
                left: 36,
                right: 36,
                top: 22,
                bottom: 16,
            }))
            .show(ui, |ui| self.page(ui, &ctx));

        // The window has no frame of its own to tell it from the desktop.
        ctx.layer_painter(egui::LayerId::new(
            Order::Foreground,
            Id::unique("wizard-border"),
        ))
        .rect_stroke(
            ctx.content_rect(),
            0,
            Stroke::new(1.0, LINE_STRONG),
            StrokeKind::Inside,
        );
        outcome
    }

    /// The buttons, from the right: the one that goes on first.
    fn footer(&mut self, ui: &mut Ui, ctx: &Context, enter: bool) -> Option<Outcome> {
        let mut outcome = None;
        match &self.step {
            Step::Welcome => {
                if button(ui, "Suivant", true).clicked() || enter {
                    self.step = Step::Options;
                }
                if button(ui, "Pas maintenant", false)
                    .on_hover_text("Utiliser Bruitage sans l'installer")
                    .clicked()
                {
                    outcome = Some(Outcome::WithoutInstalling);
                }
            }
            Step::Options => {
                if button(ui, "Installer", true).clicked() || enter {
                    self.start(ctx);
                }
                if button(ui, "Retour", false).clicked() {
                    self.step = Step::Welcome;
                }
            }
            Step::Working(_) => {
                ui.add_enabled(
                    false,
                    Button::new("Installation…").min_size(vec2(120.0, 40.0)),
                );
            }
            Step::Done(exe) => {
                if button(ui, "Terminer", true).clicked() || enter {
                    // The installed app starts once this one has closed. If it cannot, it is in
                    // the Start menu.
                    if self.launch {
                        let _ = relaunch::into(exe);
                    }
                    outcome = Some(Outcome::Quit);
                }
            }
            Step::Failed(_) => {
                if button(ui, "Réessayer", true).clicked() || enter {
                    self.step = Step::Options;
                }
                if button(ui, "Continuer sans installer", false).clicked() {
                    outcome = Some(Outcome::WithoutInstalling);
                }
            }
        }
        outcome
    }

    fn sidebar(&self, ui: &mut Ui) {
        ui.label(
            RichText::new("Bruitage")
                .size(22.0)
                .family(strong())
                .color(TEXT),
        );
        if let Some(v) = VERSION {
            hint(ui, &format!("Version {v}"));
        }
        ui.add_space(28.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        let now = self.position();
        for (i, name) in STEP_NAMES.iter().enumerate() {
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
            let dot = egui::Rect::from_center_size(
                egui::pos2(rect.left() + 11.0, rect.center().y),
                vec2(22.0, 22.0),
            );
            let painter = ui.painter();
            let (glyph, ink) = if i < now {
                painter.circle_filled(dot.center(), 11.0, ACCENT_SOFT);
                (I_CHECK, ACCENT)
            } else if i == now {
                painter.circle_filled(dot.center(), 11.0, ACCENT);
                ("", ACCENT_TEXT)
            } else {
                painter.circle_stroke(dot.center(), 10.5, Stroke::new(1.0, LINE_STRONG));
                ("", TEXT_2)
            };
            if glyph.is_empty() {
                painter.text(
                    dot.center(),
                    egui::Align2::CENTER_CENTER,
                    (i + 1).to_string(),
                    egui::FontId::new(11.0, strong()),
                    ink,
                );
            } else {
                painter.text(
                    dot.center(),
                    egui::Align2::CENTER_CENTER,
                    glyph,
                    icon_font(10.0),
                    ink,
                );
            }
            let (family, colour) = match i.cmp(&now) {
                std::cmp::Ordering::Equal => (strong(), TEXT),
                std::cmp::Ordering::Less => (egui::FontFamily::Proportional, TEXT_2),
                std::cmp::Ordering::Greater => (egui::FontFamily::Proportional, TEXT_3),
            };
            painter.text(
                egui::pos2(dot.right() + 10.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                *name,
                egui::FontId::new(13.0, family),
                colour,
            );
            if i + 1 < STEP_NAMES.len() {
                // The line to the next step: lit once this one is over.
                let (gap, _) = ui.allocate_exact_size(vec2(22.0, 14.0), Sense::hover());
                let ink = if i < now { ACCENT } else { LINE_STRONG };
                ui.painter().line_segment(
                    [
                        egui::pos2(gap.left() + 11.0, gap.top() + 1.0),
                        egui::pos2(gap.left() + 11.0, gap.bottom() - 1.0),
                    ],
                    Stroke::new(1.5, ink),
                );
            }
        }
    }

    fn page(&mut self, ui: &mut Ui, ctx: &Context) {
        match &self.step {
            Step::Welcome => {
                title(ui, "Installer Bruitage", 26.0);
                ui.add_space(8.0);
                ui.label(
                    RichText::new("L'assistant copie l'appli dans ton profil Windows et prépare ses raccourcis.")
                        .color(TEXT_2),
                );
                ui.add_space(18.0);
                note(
                    ui,
                    I_CHECK,
                    OK,
                    "Aucun droit administrateur",
                    "Tout reste dans ton profil. Ta bibliothèque et tes réglages ne bougent pas.",
                );
                ui.add_space(10.0);
                note(
                    ui,
                    I_UPDATE,
                    ACCENT,
                    "Les mises à jour se font dans l'appli",
                    "Le fichier téléchargé reste où il est : tu pourras le supprimer ensuite.",
                );
            }
            Step::Options => {
                title(ui, "Où et comment ?", 22.0);
                ui.add_space(12.0);
                hint(ui, "Dossier d'installation");
                ui.add_space(4.0);
                let dir = installer::exe()
                    .and_then(|e| e.parent().map(|d| d.display().to_string()))
                    .unwrap_or_default();
                Frame::new()
                    .fill(WELL)
                    .stroke(Stroke::new(1.0, LINE))
                    .corner_radius(RADIUS)
                    .inner_margin(Margin::symmetric(12, 9))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(dir).size(13.0).color(TEXT_2));
                    });
                ui.add_space(14.0);
                ui.label(RichText::new("Raccourci du menu Démarrer").color(TEXT));
                hint(ui, "Toujours ajouté.");
                ui.add_space(6.0);
                rule(ui);
                ui.add_space(8.0);
                toggle_row(ui, &mut self.options.desktop, "Raccourci sur le Bureau", "");
                ui.add_space(8.0);
                rule(ui);
                ui.add_space(8.0);
                toggle_row(
                    ui,
                    &mut self.options.boot,
                    "Lancer Bruitage avec Windows",
                    "Rangé dans la zone de notification.",
                );
            }
            Step::Working(progress) => {
                let steps = progress.steps.load(Ordering::Relaxed);
                ui.horizontal(|ui| {
                    title(ui, "Installation en cours", 22.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        hint(ui, &pct(steps as f32 / installer::STEPS as f32));
                    });
                });
                ui.add_space(16.0);
                let shown = ctx.animate_value_with_time(
                    ui.scope_id().with("bar"),
                    steps as f32 / installer::STEPS as f32,
                    0.25,
                );
                let (rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 8.0), Sense::hover());
                ui.painter().rect_filled(rect, 4, WELL);
                let mut filled = rect;
                filled.set_width(rect.width() * shown);
                ui.painter().rect_filled(filled, 4, ACCENT);
                ui.add_space(18.0);
                let tasks = [
                    "Copie de Bruitage.exe",
                    "Raccourci du menu Démarrer",
                    "Entrée dans Applications installées",
                    options_task(self.options),
                ];
                for (i, task) in tasks.iter().enumerate() {
                    let mark = vec2(18.0, 18.0);
                    ui.horizontal(|ui| match i.cmp(&steps) {
                        std::cmp::Ordering::Less => {
                            let check = RichText::new(I_CHECK).font(icon_font(12.0)).color(OK);
                            ui.add_sized(mark, egui::Label::new(check));
                            ui.label(RichText::new(*task).color(TEXT));
                        }
                        std::cmp::Ordering::Equal => {
                            ui.add_sized(mark, Spinner::new().size(13.0).color(ACCENT));
                            ui.label(RichText::new(*task).color(TEXT));
                        }
                        std::cmp::Ordering::Greater => {
                            ui.add_sized(mark, egui::Label::new(RichText::new("·").color(TEXT_3)));
                            ui.label(RichText::new(*task).color(TEXT_3));
                        }
                    });
                    ui.add_space(4.0);
                }
            }
            Step::Done(_) => {
                let (badge, _) = ui.allocate_exact_size(vec2(48.0, 48.0), Sense::hover());
                ui.painter()
                    .circle_filled(badge.center(), 24.0, ACCENT_SOFT);
                ui.painter().text(
                    badge.center(),
                    egui::Align2::CENTER_CENTER,
                    I_CHECK,
                    icon_font(22.0),
                    OK,
                );
                ui.add_space(10.0);
                title(ui, "Bruitage est installé", 26.0);
                ui.add_space(8.0);
                ui.label(
                    RichText::new("Tu le trouveras dans le menu Démarrer. Pour le retirer : Paramètres de Windows, Applications installées, Bruitage.")
                        .color(TEXT_2),
                );
                ui.add_space(18.0);
                rule(ui);
                ui.add_space(8.0);
                toggle_row(ui, &mut self.launch, "Lancer Bruitage maintenant", "");
            }
            Step::Failed(error) => {
                title(ui, "L'installation a échoué", 22.0);
                ui.add_space(8.0);
                hint(
                    ui,
                    "Rien n'est perdu : tu peux réessayer, ou utiliser Bruitage sans l'installer.",
                );
                ui.add_space(14.0);
                Frame::new()
                    .fill(WELL)
                    .stroke(Stroke::new(1.0, DANGER))
                    .corner_radius(RADIUS)
                    .inner_margin(Margin::symmetric(14, 12))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(error.as_str()).color(TEXT));
                    });
                ui.add_space(10.0);
                if ui
                    .button("Copier le détail")
                    .on_hover_text("Copie le message, pour le coller dans un signalement")
                    .clicked()
                {
                    ctx.copy_text(error.clone());
                }
            }
        }
    }
}

/// What the last step of the installation does, said from the options chosen.
fn options_task(options: Options) -> &'static str {
    match (options.desktop, options.boot) {
        (true, true) => "Raccourci du Bureau et lancement avec Windows",
        (true, false) => "Raccourci du Bureau",
        (false, true) => "Lancement avec Windows",
        (false, false) => "Options : aucune choisie",
    }
}

fn title(ui: &mut Ui, text: &str, size: f32) {
    ui.label(RichText::new(text).size(size).family(strong()).color(TEXT));
}

/// A button of the footer: 40 points high, the accent for the one that goes on.
fn button(ui: &mut Ui, text: &str, accent: bool) -> Response {
    let button = if accent {
        Button::new(RichText::new(text).color(ACCENT_TEXT).family(strong()))
            .fill(ACCENT)
            .stroke(Stroke::NONE)
    } else {
        Button::new(text)
    };
    ui.add(button.min_size(vec2(96.0, 40.0)))
}

/// A box with an icon, what it says and, under it, why.
fn note(ui: &mut Ui, icon: &str, ink: Color32, head: &str, text: &str) {
    Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0, LINE))
        .corner_radius(RADIUS)
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.label(RichText::new(icon).font(icon_font(16.0)).color(ink));
                ui.vertical(|ui| {
                    ui.label(RichText::new(head).family(strong()).color(TEXT));
                    hint(ui, text);
                });
            });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_task_names_the_options_chosen() {
        let with = |desktop, boot| options_task(Options { desktop, boot });
        assert_eq!(with(false, false), "Options : aucune choisie");
        assert_eq!(with(true, false), "Raccourci du Bureau");
        assert_eq!(with(false, true), "Lancement avec Windows");
        assert_eq!(
            with(true, true),
            "Raccourci du Bureau et lancement avec Windows"
        );
    }
}
