// What Core does about updates and the installation of this exe: the check, the install, and where
// they are.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread;

use crate::model::is_newer;
use crate::update::{self, Stage};

use super::*;

impl Core {
    /// Asks GitHub for the latest release; a newer one is offered in the window. A build from
    /// the sources has no version and does not ask. `say`: the check was asked for, so its
    /// answer is told, whatever it is; otherwise only a newer version shows.
    pub(super) fn check_update(&self, say: bool) {
        let Some(current) = VERSION else { return };
        match update::latest() {
            Ok(release) if is_newer(&release.version, current) => {
                if say {
                    self.toast(
                        format!("Bruitage {} est disponible", release.version),
                        false,
                    );
                }
                *lock(&self.update) = Some(release);
            }
            Ok(_) if say => self.toast(format!("Bruitage {current} est à jour"), false),
            Err(e) if say => self.toast(format!("Vérification impossible : {e}"), true),
            _ => {}
        }
        self.repaint();
    }

    /// The same, on a click: in the background, once at a time.
    pub fn check_update_now(self: &Arc<Core>) {
        if self.checking.swap(true, Ordering::SeqCst) {
            return;
        }
        let core = self.clone();
        thread::spawn(move || {
            let _ = unwinding(|| core.check_update(true));
            core.checking.store(false, Ordering::SeqCst);
            core.repaint();
        });
    }

    pub fn checking_update(&self) -> bool {
        self.checking.load(Ordering::SeqCst)
    }

    /// Where the update being installed is, while there is one.
    pub fn update_stage(&self) -> Option<Stage> {
        *lock(&self.stage)
    }

    /// Why the last update failed, for the window that offers it again.
    pub fn update_error(&self) -> Option<String> {
        lock(&self.update_error).clone()
    }

    /// The window offers it, and a click installs it: downloaded and checked in the background,
    /// then the window closes and the new exe starts.
    pub fn install_update(self: &Arc<Core>) {
        let Some(release) = lock(&self.update).clone() else {
            return;
        };
        if self.installing.swap(true, Ordering::SeqCst) {
            return;
        }
        *lock(&self.update_error) = None;
        let core = self.clone();
        thread::spawn(move || {
            let told = core.clone();
            let result = unwinding(|| {
                update::install(&release, &move |stage| {
                    *lock(&told.stage) = Some(stage);
                    told.repaint();
                })
            })
            .unwrap_or_else(|| Err("Mise à jour impossible : erreur inattendue".into()));
            match result {
                Ok(()) => core.restart.store(true, Ordering::SeqCst), // stays busy until it closes
                Err(e) => {
                    *lock(&core.stage) = None;
                    *lock(&core.update_error) = Some(e.clone());
                    core.installing.store(false, Ordering::SeqCst);
                    core.toast(e, true);
                }
            }
            core.repaint();
        });
    }

    /// Installs this exe for the current user, then starts the installed one: like an update,
    /// the window closes once it is done.
    pub fn install_app(self: &Arc<Core>) {
        if self.installing.swap(true, Ordering::SeqCst) {
            return;
        }
        let core = self.clone();
        thread::spawn(move || {
            let done = unwinding(|| {
                crate::installer::install()
                    .map_err(|e| format!("Installation impossible : {e}"))
                    .and_then(|exe| {
                        crate::relaunch::into(&exe).map_err(|e| {
                            format!("Bruitage est installé, mais la relance a échoué ({e}) : ouvre-le depuis le menu Démarrer.")
                        })
                    })
            })
            .unwrap_or_else(|| Err("Installation impossible : erreur inattendue".into()));
            match done {
                Ok(()) => core.restart.store(true, Ordering::SeqCst),
                Err(e) => {
                    core.installing.store(false, Ordering::SeqCst);
                    core.toast(e, true);
                }
            }
            core.repaint();
        });
    }

    pub fn installing_update(&self) -> bool {
        self.installing.load(Ordering::SeqCst)
    }

    /// The new exe is in place: the window must close now.
    pub fn restart_wanted(&self) -> bool {
        self.restart.load(Ordering::SeqCst)
    }
}
