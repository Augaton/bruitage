// Profiles: the mix of one is put on the board, and the keys of the sounds it shows are the ones
// registered.

use super::*;

impl Core {
    /// What follows a change of profile: the mix of the new one reaches the audio, and the keys of
    /// the sounds it shows are the ones registered.
    fn profile_changed(&self) {
        self.save();
        self.configure_audio();
        self.apply_hotkeys();
    }

    pub fn switch_profile(&self, id: &str) -> bool {
        let switched = self.edit(|lib| lib.switch_profile(id)).is_some();
        if switched {
            self.profile_changed();
        }
        switched
    }

    /// The key that goes to the next profile: told by a short sound, since in game the window is
    /// out of sight.
    pub(super) fn next_profile(&self) {
        let next = self.read(|l| l.next_profile().map(|p| (p.id.clone(), p.name.clone())));
        match next {
            Some((id, name)) => {
                if self.switch_profile(&id) {
                    self.engine.chime(true);
                    self.toast(format!("Profil : {name}"), false);
                }
            }
            None => self.toast(
                "Aucun autre profil : crée-en un avec la pastille en haut du rail de gauche",
                false,
            ),
        }
    }

    pub fn add_profile(&self, name: &str, hidden: Vec<String>) -> Result<(), &'static str> {
        self.edit(|lib| lib.add_profile(name, hidden))?;
        self.profile_changed();
        Ok(())
    }

    pub fn edit_profile(
        &self,
        id: &str,
        name: &str,
        hidden: Vec<String>,
    ) -> Result<(), &'static str> {
        self.edit(|lib| lib.edit_profile(id, name, hidden))?;
        self.profile_changed();
        Ok(())
    }

    pub fn remove_profile(&self, id: &str) {
        if self.edit(|lib| lib.remove_profile(id)) {
            self.profile_changed();
        }
    }
}
