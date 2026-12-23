// The update, as a window of its own: what a click on "Mettre à jour" says it will do, and once
// it is going, how far it is (the download, the check, the replacing, the restart). It only draws:
// the update itself is `update::install`, which `Core::install_update` runs in the background.
use eframe::egui::{
    self, Align, Button, Color32, Context, Id, Label, Layout, Margin, Modal, RichText, Sense,
    Spinner, Stroke, Ui, vec2,
};

use super::App;
use super::theme::*;
use super::widgets::{dialog_frame, hint, primary};
use crate::state::{VERSION, lock};
use crate::update::Stage;

/// The page of a version on GitHub, where its news are.
const NEWS: &str = "https://github.com/Augaton/bruitage/releases/tag/v";

/// The steps of an update, in the order they happen.
const STEPS: [&str; 4] = [
    "Téléchargement",
    "Vérification du fichier",
    "Installation",
    "Redémarrage",
];

/// What the window shows.
pub(super) struct View<'a> {
    pub version: &'a str,
    /// The version running, unless it is a build from the sources.
    pub current: Option<&'a str>,
    /// Where the update is; None before it started.
    pub stage: Option<Stage>,
    /// The release has no file Bruitage can check: it is downloaded by hand, from its page.
    pub manual: bool,
    /// Why the last attempt failed, when it did.
    pub error: Option<&'a str>,
}

/// What was clicked.
#[derive(Debug, PartialEq)]
pub(super) enum Ask {
    Nothing,
    Start,
    Later,
    News,
}

/// Which of `STEPS` the stage is.
fn step_of(stage: Stage) -> usize {
    match stage {
        Stage::Downloading { .. } => 0,
        Stage::Checking => 1,
        Stage::Installing => 2,
        Stage::Restarting => 3,
    }
}

/// How much of the download is in, 0 to 1; 1 for every step after it.
fn fraction(stage: Stage) -> f32 {
    match stage {
        Stage::Downloading { got, total } if total > 0 => (got as f32 / total as f32).min(1.0),
        Stage::Downloading { .. } => 0.0,
        _ => 1.0,
    }
}

/// "12,3 / 15,2 Mo".
fn megabytes(got: usize, total: usize) -> String {
    let mo = |n: usize| format!("{:.1}", n as f64 / (1024.0 * 1024.0)).replace('.', ",");
    format!("{} / {} Mo", mo(got), mo(total))
}

fn tick(ui: &mut Ui, ink: Color32, icon: &str) {
    ui.add_sized(
        vec2(20.0, 20.0),
        Label::new(RichText::new(icon).font(icon_font(12.0)).color(ink)),
    );
}

/// The window. While the update runs it cannot be closed: the app closes by itself at the end.
pub(super) fn dialog(ctx: &Context, view: &View) -> Ask {
    let mut ask = Ask::Nothing;
    let modal = Modal::new(Id::unique("update"))
        .backdrop_color(Color32::from_black_alpha(150))
        .frame(dialog_frame())
        .show(ctx, |ui| {
            ui.set_width(420.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                let (badge, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
                ui.painter()
                    .circle_filled(badge.center(), 22.0, ACCENT_SOFT);
                ui.painter().text(
                    badge.center(),
                    egui::Align2::CENTER_CENTER,
                    I_UPDATE,
                    icon_font(20.0),
                    ACCENT,
                );
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let title = if view.stage.is_some() {
                        format!("Mise à jour vers la version {}", view.version)
                    } else {
                        format!("Bruitage {} est disponible", view.version)
                    };
                    ui.label(RichText::new(title).family(strong()).size(17.0).color(TEXT));
                    if let Some(now) = view.current {
                        hint(ui, &format!("Tu as la version {now}."));
                    }
                });
            });
            ui.add_space(8.0);
            match view.stage {
                None => ask_page(ui, view, &mut ask),
                Some(stage) => progress_page(ui, stage),
            }
        });
    if view.stage.is_none() && modal.should_close() {
        ask = Ask::Later;
    }
    ask
}

fn ask_page(ui: &mut Ui, view: &View, ask: &mut Ask) {
    if view.manual {
        ui.add(
            Label::new(
                RichText::new(
                    "Cette version n’a pas de fichier que Bruitage peut vérifier : elle se télécharge à la main, depuis sa page.",
                )
                .color(TEXT_2),
            )
            .wrap(),
        );
    } else {
        for line in [
            "Bruitage se ferme, puis se relance tout seul.",
            "Les sons en cours s’arrêtent.",
            "Ta bibliothèque et tes réglages ne bougent pas.",
            "Le fichier est vérifié avant d’être installé : sa somme de contrôle doit être celle que GitHub publie.",
        ] {
            ui.horizontal_top(|ui| {
                tick(ui, OK, I_CHECK);
                ui.add(Label::new(RichText::new(line).color(TEXT_2)).wrap());
            });
        }
    }
    if let Some(error) = view.error {
        ui.add_space(6.0);
        egui::Frame::new()
            .fill(WELL)
            .stroke(Stroke::new(1.0, DANGER))
            .corner_radius(RADIUS)
            .inner_margin(Margin::symmetric(12, 9))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(Label::new(RichText::new(error).color(TEXT)).wrap());
            });
    }
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        if !view.manual
            && ui
                .add(Button::new(RichText::new("Voir les nouveautés").color(ACCENT)).frame(false))
                .on_hover_text("Ouvre la page de cette version sur GitHub")
                .clicked()
        {
            *ask = Ask::News;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let (verb, then) = if view.manual {
                ("Ouvrir la page", Ask::News)
            } else if view.error.is_some() {
                ("Réessayer", Ask::Start)
            } else {
                ("Mettre à jour", Ask::Start)
            };
            if primary(ui, verb).clicked() {
                *ask = then;
            }
            if ui.button("Plus tard").clicked() {
                *ask = Ask::Later;
            }
        });
    });
}

fn progress_page(ui: &mut Ui, stage: Stage) {
    let now = step_of(stage);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 8.0), Sense::hover());
    ui.painter().rect_filled(rect, 4, WELL);
    let mut filled = rect;
    filled.set_width(rect.width() * fraction(stage));
    ui.painter().rect_filled(filled, 4, ACCENT);
    ui.add_space(6.0);
    for (i, name) in STEPS.iter().enumerate() {
        ui.horizontal(|ui| {
            match i.cmp(&now) {
                std::cmp::Ordering::Less => tick(ui, OK, I_CHECK),
                std::cmp::Ordering::Equal => {
                    ui.add_sized(vec2(20.0, 20.0), Spinner::new().size(14.0).color(ACCENT));
                }
                std::cmp::Ordering::Greater => tick(ui, TEXT_3, "·"),
            }
            let ink = if i <= now { TEXT } else { TEXT_3 };
            ui.label(RichText::new(*name).color(ink));
            if let (0, Stage::Downloading { got, total }) = (i, stage)
                && total > 0
            {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    hint(ui, &megabytes(got, total));
                });
            }
        });
    }
    ui.add_space(6.0);
    hint(ui, "Ne ferme pas Bruitage : il se relance tout seul.");
}

impl App {
    /// The update window, while it is open; the sidebar's button opens it.
    pub(super) fn update_dialog(&mut self, ctx: &Context) {
        if !self.update_open {
            return;
        }
        let Some(release) = lock(&self.core.update).clone() else {
            self.update_open = false;
            return;
        };
        // Clicked, and the first word of the download not in yet: it has started all the same.
        let stage = self.core.update_stage().or_else(|| {
            self.core
                .installing_update()
                .then_some(Stage::Downloading { got: 0, total: 0 })
        });
        let error = self.core.update_error();
        let view = View {
            version: &release.version,
            current: VERSION,
            stage,
            manual: release.asset.is_none(),
            error: error.as_deref(),
        };
        match dialog(ctx, &view) {
            Ask::Nothing => {}
            Ask::Start => self.core.install_update(),
            Ask::Later => self.update_open = false,
            Ask::News => crate::open_url(&format!("{NEWS}{}", release.version)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_steps_follow_the_stages() {
        let stages = [
            Stage::Downloading { got: 1, total: 2 },
            Stage::Checking,
            Stage::Installing,
            Stage::Restarting,
        ];
        let at: Vec<usize> = stages.into_iter().map(step_of).collect();
        assert_eq!(at, [0, 1, 2, 3]);
        assert_eq!(STEPS.len(), stages.len());
    }

    #[test]
    fn the_bar_follows_the_download_and_stays_full_after() {
        assert_eq!(fraction(Stage::Downloading { got: 0, total: 0 }), 0.0); // size not known yet
        assert_eq!(fraction(Stage::Downloading { got: 5, total: 20 }), 0.25);
        assert_eq!(fraction(Stage::Downloading { got: 30, total: 20 }), 1.0); // never past the end
        assert_eq!(fraction(Stage::Checking), 1.0);
        assert_eq!(fraction(Stage::Restarting), 1.0);
    }

    #[test]
    fn sizes_are_told_in_megabytes_with_a_comma() {
        assert_eq!(megabytes(0, 15_938_560), "0,0 / 15,2 Mo");
        assert_eq!(
            megabytes(5 * 1024 * 1024 / 2, 5 * 1024 * 1024),
            "2,5 / 5,0 Mo"
        );
    }
}
