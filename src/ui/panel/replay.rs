// The application sent into the microphone: its strip, its fader, "Garder 15 s", and the list it is
// chosen from.

use super::*;

impl App {
    /// Another application's sound, sent into the microphone: a strip. While one is, its fader,
    /// "Garder 15 s" and the button that cuts it; before, only the choice of one.
    pub(super) fn replay_card(&mut self, ui: &mut Ui, lib: &Library, status: &Status) {
        let shared = self.core.app_source();
        let s = &lib.settings;
        // Captured only while it goes to an output that runs.
        let can_send = (0..BUSES).any(|b| s.mix.app_sends.has(b) && status.running[b]);
        let (exist, mut sends) = (s.outputs(), s.mix.app_sends);
        strip_frame(ui, STRIP_INNER, |ui| match &shared {
            Some(exe) => self.replay_live(ui, lib, status, exe, exist, &mut sends),
            None => self.replay_choice(ui, can_send, exist, &mut sends),
        });
        if sends != s.mix.app_sends {
            self.core.change(|lib| lib.settings.mix.app_sends = sends);
            // Captured only while it goes somewhere that runs: the capture may start or stop.
            self.core.configure_audio();
        }
    }

    fn replay_choice(&mut self, ui: &mut Ui, can_send: bool, exist: Sends, sends: &mut Sends) {
        strip_header(
            ui,
            I_GRID,
            TEXT_2,
            "Appli",
            "Rejouer une appli",
            false,
            |_| {},
        );
        send_buttons(ui, sends, exist, "L’appli");
        ui.add(
            Label::new(
                RichText::new("Le son d’une autre appli (musique, jeu) part dans ton micro.")
                    .size(11.5)
                    .color(TEXT_3),
            )
            .wrap(),
        );
        let width = ui.available_width();
        // Cut, and the application still known: one click brings it back.
        if let Some(exe) = self.app_choice.clone().filter(|_| can_send)
            && ui
                .add_sized(
                    vec2(width, 32.0),
                    egui::Button::new(format!("Reprendre {}", loopback::label(&exe))).truncate(),
                )
                .clicked()
        {
            self.core.set_app_source(Some(exe));
        }
        let choose = ui
            .add_enabled(
                can_send,
                egui::Button::new("Choisir…").min_size(vec2(width, 32.0)),
            )
            .on_disabled_hover_text(
                "Aucune sortie prête à la recevoir : choisis où l’envoyer juste au-dessus, ou règle les sorties dans les Réglages",
            );
        if choose.clicked() {
            self.open_app_picker(ui.ctx());
        }
    }

    fn replay_live(
        &mut self,
        ui: &mut Ui,
        lib: &Library,
        status: &Status,
        exe: &str,
        exist: Sends,
        sends: &mut Sends,
    ) {
        // The one sent shows with its icon, so it is known at a glance; a click changes it.
        let pid = self.apps.iter().find(|a| a.exe.eq_ignore_ascii_case(exe));
        let icon = self.app_icon(ui.ctx(), exe, pid.map(|a| a.pid));
        let name = loopback::label(exe);
        let cut_tip = self.global_hint(GlobalAction::ToggleApp);
        let solo = self.core.engine.solo()[STRIP_APP];
        let mut soloed = false;
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 28.0),
            Layout::right_to_left(Align::Center),
            |ui| {
                soloed = letter_button(ui, "S", solo, SOLO_TIP).clicked();
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let button = match &icon {
                        Some(texture) => egui::Button::image_and_text(
                            egui::Image::new(texture).fit_to_exact_size(vec2(16.0, 16.0)),
                            RichText::new(name).family(strong()),
                        ),
                        None => egui::Button::new(RichText::new(name).family(strong())),
                    }
                    .frame(false);
                    let size = vec2(ui.available_width(), ui.spacing().interact_size.y);
                    if ui
                        .add_sized(size, button.truncate())
                        .on_hover_text("Changer d’appli")
                        .clicked()
                    {
                        self.open_app_picker(ui.ctx());
                    }
                });
            },
        );
        let (state, color) = if status.app {
            ("En direct", ACCENT)
        } else {
            ("En attente d’un son", TEXT_3)
        };
        strip_note_with(ui, state, color, NOTE_H, |ui| {
            if icon_button(ui, I_CLOSE, &cut_tip, false).clicked() {
                self.core.set_app_source(None);
            }
        });
        send_buttons(ui, sends, exist, "L’appli");
        let mut v = lib.settings.mix.app_volume as f32;
        let muted = lib.settings.app_muted;
        let tip = if muted {
            "Remettre l’appli"
        } else {
            "Couper l’appli sans la quitter"
        };
        let (moved, mute) = fader_block(
            ui,
            &mut v,
            self.app_meter,
            "l’appli",
            TEXT_2,
            Some((muted, tip)),
        );
        if moved {
            let v = (v * 100.0).round() / 100.0;
            self.core
                .change(|lib| lib.settings.mix.app_volume = f64::from(v));
            self.core.refresh_levels();
        }
        if mute {
            self.core.change(|lib| lib.settings.app_muted = !muted);
            self.core.refresh_levels();
        }
        if soloed {
            self.core.engine.set_solo(STRIP_APP, !solo);
        }
        // Only what is being captured can be kept.
        let width = ui.available_width();
        let keep = ui
            .add_enabled(
                status.app,
                egui::Button::new("Garder 15 s").min_size(vec2(width, 24.0)),
            )
            .on_hover_text("Garde les 15 dernières secondes comme un nouveau son")
            .on_disabled_hover_text("Bruitage n’écoute l’appli que pendant qu’elle joue");
        if keep.clicked() {
            self.core.keep_app();
        }
    }
    pub(super) fn open_app_picker(&mut self, ctx: &egui::Context) {
        self.app_picker = true;
        self.apps = loopback::list();
        self.apps_read = ctx.input(|i| i.time);
    }
}
