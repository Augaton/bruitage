// The library: sounds, categories and profiles, what can be done to them, and the hotkeys they
// give.

use std::collections::HashSet;
use std::sync::Arc;

use serde::Serialize;

use super::*;
use crate::keys;

/// The profile that always exists once there are any: the library as it was before the first.
pub const DEFAULT_PROFILE: &str = "default";
/// What the profile of that id is called.
pub(super) const DEFAULT_PROFILE_NAME: &str = "Par défaut";
pub const MAX_PROFILES: usize = 20;

/// A setup for a game or a scene: its own mix, and the categories it puts aside. Switching to
/// one loads its mix and shows its sounds; the profile left keeps the mix it was left with.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub mix: Mix,
    /// Categories this profile does not show, and whose hotkeys it does not register. A category
    /// made later is shown: nothing disappears without being asked.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hidden_categories: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Library {
    pub version: u32,
    /// Shared with the copies the window draws: copying a library copies no sound, and changing
    /// one sound copies that one only.
    pub sounds: Vec<Arc<Sound>>,
    pub categories: Vec<Arc<Category>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub profiles: Vec<Profile>,
    pub settings: Settings,
}

impl Default for Library {
    fn default() -> Library {
        Library {
            version: 1,
            sounds: Vec::new(),
            categories: Vec::new(),
            profiles: Vec::new(),
            settings: Settings::default(),
        }
    }
}

impl Library {
    pub fn sound(&self, id: &str) -> Option<&Sound> {
        self.sounds.iter().find(|s| s.id == id).map(Arc::as_ref)
    }

    pub fn sound_mut(&mut self, id: &str) -> Option<&mut Sound> {
        let found = self.sounds.iter_mut().find(|s| s.id == id);
        found.map(Arc::make_mut)
    }

    pub fn category(&self, id: &str) -> Option<&Category> {
        let found = self.categories.iter().find(|c| c.id == id);
        found.map(Arc::as_ref)
    }

    pub fn category_mut(&mut self, id: &str) -> Option<&mut Category> {
        let found = self.categories.iter_mut().find(|c| c.id == id);
        found.map(Arc::make_mut)
    }

    /// Puts a device in an added output's slot, or empties it. An emptied slot is forgotten by
    /// every profile too: switching to one later must not send anything to a device chosen for
    /// that slot since.
    pub fn set_output(&mut self, slot: usize, device: Option<Device>) {
        let removed = device.is_none();
        self.settings.set_output(slot, device);
        if removed {
            for p in &mut self.profiles {
                p.mix.forget_output(FIRST_ADDED + slot);
            }
        }
    }

    // ---------- Removing sounds ----------

    /// Takes these sounds out, of the categories too, and gives what `put_back` needs.
    pub fn take_sounds(&mut self, ids: &HashSet<&String>) -> Taken {
        let mut taken = Taken::default();
        let sounds = std::mem::take(&mut self.sounds);
        for (at, s) in sounds.into_iter().enumerate() {
            if ids.contains(&s.id) {
                taken.sounds.push((at, s));
            } else {
                self.sounds.push(s);
            }
        }
        for c in &mut self.categories {
            if !c.sound_ids.iter().any(|id| ids.contains(id)) {
                continue;
            }
            let c = Arc::make_mut(c);
            let inside = std::mem::take(&mut c.sound_ids);
            for (at, id) in inside.into_iter().enumerate() {
                if ids.contains(&id) {
                    taken.places.push((c.id.clone(), at, id));
                } else {
                    c.sound_ids.push(id);
                }
            }
        }
        taken
    }

    /// Puts sounds back where they were. The library may have changed since: a sound that is
    /// there again is left alone, a category that is gone is skipped, and a hotkey given to
    /// something else stays with it.
    pub fn put_back(&mut self, taken: Taken) {
        let present: HashSet<String> = self.sounds.iter().map(|s| s.id.clone()).collect();
        // In the order they were in: each one finds those before it already back.
        for (at, mut s) in taken.sounds {
            if present.contains(&s.id) {
                continue;
            }
            if let Some(h) = &s.hotkey
                && self.hotkey_owner(h, &Action::Play(s.id.clone())).is_some()
            {
                Arc::make_mut(&mut s).hotkey = None;
            }
            self.sounds.insert(at.min(self.sounds.len()), s);
        }
        for (category, at, id) in taken.places {
            if let Some(c) = self.category_mut(&category)
                && !c.sound_ids.contains(&id)
            {
                c.sound_ids.insert(at.min(c.sound_ids.len()), id);
            }
        }
    }

    // ---------- Categories ----------

    /// Files these sounds in a category, in the order of the library and after those it has.
    /// Returns how many were not in it yet.
    pub fn add_to_category(&mut self, category: &str, ids: &HashSet<String>) -> usize {
        let Some(c) = self.category(category) else {
            return 0;
        };
        let inside: HashSet<&String> = c.sound_ids.iter().collect();
        let fresh: Vec<String> = self
            .sounds
            .iter()
            .map(|s| &s.id)
            .filter(|id| ids.contains(*id) && !inside.contains(id))
            .cloned()
            .collect();
        let added = fresh.len();
        if let Some(c) = self.category_mut(category).filter(|_| added > 0) {
            c.sound_ids.extend(fresh);
        }
        added
    }

    /// Adds files to the library, those it does not have, and all of them to `category` when
    /// given. Returns how many sounds are new, and how many others were filed in the category.
    pub fn add_files(&mut self, paths: &[String], category: Option<&str>) -> (usize, usize) {
        let mut known: HashSet<String> =
            self.sounds.iter().map(|s| s.path.to_lowercase()).collect();
        let before = self.sounds.len();
        for p in paths {
            if known.insert(p.to_lowercase()) {
                self.sounds.push(Arc::new(Sound::new(p)));
            }
        }
        let added = self.sounds.len() - before;
        let Some(category) = category else {
            return (added, 0);
        };
        let paths: HashSet<String> = paths.iter().map(|p| p.to_lowercase()).collect();
        let ids = self
            .sounds
            .iter()
            .filter(|s| paths.contains(&s.path.to_lowercase()))
            .map(|s| s.id.clone())
            .collect();
        let filed = self.add_to_category(category, &ids);
        (added, filed.saturating_sub(added))
    }

    /// Gives a category another name: not an empty one, nor another category's.
    pub fn rename_category(&mut self, id: &str, name: &str) -> Result<(), &'static str> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Donne un nom à la catégorie");
        }
        let same = |c: &Arc<Category>| c.name.to_lowercase() == name.to_lowercase();
        if self.categories.iter().any(|c| c.id != id && same(c)) {
            return Err("Une autre catégorie porte déjà ce nom");
        }
        if let Some(c) = self.category_mut(id) {
            c.name = name.to_string();
        }
        Ok(())
    }

    /// Moves a category next to `target`: just before it, or just after it.
    pub fn move_category(&mut self, id: &str, target: &str, after: bool) {
        let at = |x: &str| self.categories.iter().position(|c| c.id == x);
        if let (Some(from), Some(to)) = (at(id), at(target)) {
            reorder(&mut self.categories, from, to, after);
        }
    }

    /// Moves a category one place up or down, among those the profile in use shows.
    pub fn shift_category(&mut self, id: &str, down: bool) {
        let shown: Vec<&str> = self
            .categories
            .iter()
            .map(|c| c.id.as_str())
            .filter(|c| self.category_shown(c))
            .collect();
        let next = shown.iter().position(|c| *c == id).and_then(|at| {
            let next = if down { at + 1 } else { at.checked_sub(1)? };
            shown.get(next).map(|c| c.to_string())
        });
        if let Some(next) = next {
            self.move_category(id, &next, down);
        }
    }

    // ---------- Another library ----------

    /// Adds what `other`, exported from another computer, holds. Nothing here is changed but the
    /// categories of the same name, which get its sounds: a sound already here (same id) is left
    /// as it is, and a hotkey already used stays where it is. An empty library also takes the
    /// profiles and the settings. Returns (added, already here).
    pub fn merge(&mut self, other: Library) -> (usize, usize) {
        if self.sounds.is_empty() && self.categories.is_empty() && self.profiles.is_empty() {
            self.adopt(other.settings, other.profiles);
        }
        let mut present: HashSet<String> = self.sounds.iter().map(|s| s.id.clone()).collect();
        let (total, before) = (other.sounds.len(), self.sounds.len());
        for mut s in other.sounds {
            if !present.insert(s.id.clone()) {
                continue;
            }
            if let Some(h) = &s.hotkey
                && self.hotkey_owner(h, &Action::Play(s.id.clone())).is_some()
            {
                Arc::make_mut(&mut s).hotkey = None;
            }
            self.sounds.push(s);
        }
        for mut c in other.categories {
            let same = |x: &Arc<Category>| x.id == c.id || x.name == c.name;
            let Some(at) = self.categories.iter().position(same) else {
                if let Some(h) = &c.hotkey
                    && self
                        .hotkey_owner(h, &Action::Random(c.id.clone()))
                        .is_some()
                {
                    Arc::make_mut(&mut c).hotkey = None;
                }
                self.categories.push(c);
                continue;
            };
            let here = Arc::make_mut(&mut self.categories[at]);
            let mut inside: HashSet<String> = here.sound_ids.iter().cloned().collect();
            let fresh = c.sound_ids.iter().filter(|id| inside.insert((*id).clone()));
            here.sound_ids.extend(fresh.cloned());
        }
        let added = self.sounds.len() - before;
        (added, total - added)
    }

    /// Takes the settings and the profiles of another computer, but not what belongs to it: its
    /// devices and what was sent to them, its mutes, its window, its invitation.
    fn adopt(&mut self, settings: Settings, profiles: Vec<Profile>) {
        let here = std::mem::take(&mut self.settings);
        self.settings = Settings {
            monitor_device: here.monitor_device,
            cable_device: here.cable_device,
            mic_device: here.mic_device,
            mic_enabled: here.mic_enabled,
            mic_muted: here.mic_muted,
            extra_outputs: here.extra_outputs,
            app_muted: here.app_muted,
            window: here.window,
            tray_tip_shown: here.tray_tip_shown,
            install_offered: here.install_offered,
            library_url: here.library_url,
            library_code: here.library_code,
            ..settings
        };
        self.profiles = profiles;
        let mixes = self.profiles.iter_mut().map(|p| &mut p.mix);
        for mix in mixes.chain([&mut self.settings.mix]) {
            mix.extra_mics.clear();
            for slot in 0..MAX_OUTPUTS {
                mix.forget_output(FIRST_ADDED + slot);
            }
        }
        self.settings.mix.extra_mics = here.mix.extra_mics;
    }

    // ---------- Profiles ----------

    pub fn active_profile(&self) -> Option<&Profile> {
        let id = self.settings.profile.as_deref()?;
        self.profiles.iter().find(|p| p.id == id)
    }

    /// Whether the profile in use shows this category (always, with none in use).
    pub fn category_shown(&self, id: &str) -> bool {
        self.active_profile()
            .is_none_or(|p| !p.hidden_categories.iter().any(|h| h == id))
    }

    /// The sounds the profile in use puts aside: those in some category, all of them hidden. A
    /// sound in no category is shown by every profile.
    pub fn hidden_sounds(&self) -> HashSet<&str> {
        let Some(profile) = self
            .active_profile()
            .filter(|p| !p.hidden_categories.is_empty())
        else {
            return HashSet::new();
        };
        let (mut kept, mut put_aside) = (HashSet::new(), HashSet::new());
        for c in &self.categories {
            let set = if profile.hidden_categories.contains(&c.id) {
                &mut put_aside
            } else {
                &mut kept
            };
            set.extend(c.sound_ids.iter().map(String::as_str));
        }
        put_aside.retain(|id| !kept.contains(id));
        put_aside
    }

    /// Puts what is on the mix back into the profile in use, which keeps it for its next turn.
    fn save_mix(&mut self) {
        if let Some(id) = self.settings.profile.clone()
            && let Some(p) = self.profiles.iter_mut().find(|p| p.id == id)
        {
            p.mix = self.settings.mix.clone();
        }
    }

    /// Makes the profile `id` the one in use: the mix on the board goes back to the profile that
    /// was in use, and the mix of `id` is loaded. Its name, or None for no such profile.
    pub fn switch_profile(&mut self, id: &str) -> Option<String> {
        let target = self.profiles.iter().find(|p| p.id == id)?.clone();
        // "Cut my microphones" holds across a change of profile: the added microphones of the one
        // that comes in are not heard on the strength of their own flags.
        let cut = self.settings.mics_cut();
        self.save_mix();
        self.settings.mix = target.mix;
        if cut {
            for m in &mut self.settings.mix.extra_mics {
                m.muted = true;
            }
        }
        self.settings.profile = Some(target.id);
        Some(target.name)
    }

    /// The name, trimmed, if it can be one: not empty, and not another profile's.
    fn profile_name(&self, name: &str, except: Option<&str>) -> Result<String, &'static str> {
        let name: String = name.trim().chars().take(40).collect();
        if name.is_empty() {
            return Err("Donne un nom au profil");
        }
        let same = |p: &&Profile| p.name.to_lowercase() == name.to_lowercase();
        // The first profile brings "Par défaut" with it (see `add_profile`): the name is taken
        // before that profile is there.
        let default_to_come =
            self.profiles.is_empty() && name.to_lowercase() == DEFAULT_PROFILE_NAME.to_lowercase();
        if default_to_come
            || self
                .profiles
                .iter()
                .filter(same)
                .any(|p| Some(p.id.as_str()) != except)
        {
            return Err("Un autre profil porte déjà ce nom");
        }
        Ok(name)
    }

    /// A new profile, which starts as the mix now on the board, and becomes the one in use. The
    /// first one also keeps what there was before as the profile "Par défaut". Its id.
    pub fn add_profile(&mut self, name: &str, hidden: Vec<String>) -> Result<String, &'static str> {
        let name = self.profile_name(name, None)?;
        if self.profiles.len() >= MAX_PROFILES {
            return Err("Trop de profils : supprime-en un");
        }
        if self.profiles.is_empty() {
            self.profiles.push(Profile {
                id: DEFAULT_PROFILE.into(),
                name: DEFAULT_PROFILE_NAME.into(),
                mix: self.settings.mix.clone(),
                hidden_categories: Vec::new(),
            });
            self.settings.profile = Some(DEFAULT_PROFILE.into());
        }
        self.save_mix();
        let id = new_id();
        self.profiles.push(Profile {
            id: id.clone(),
            name,
            mix: self.settings.mix.clone(),
            hidden_categories: hidden,
        });
        self.settings.profile = Some(id.clone());
        Ok(id)
    }

    /// Renames a profile and changes the categories it puts aside. "Par défaut" shows everything.
    pub fn edit_profile(
        &mut self,
        id: &str,
        name: &str,
        hidden: Vec<String>,
    ) -> Result<(), &'static str> {
        if id == DEFAULT_PROFILE {
            return Err("Le profil « Par défaut » ne se modifie pas");
        }
        let name = self.profile_name(name, Some(id))?;
        let p = self
            .profiles
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or("Ce profil n’existe plus")?;
        p.name = name;
        p.hidden_categories = hidden;
        Ok(())
    }

    /// Removes a profile. If it was in use, "Par défaut" takes over, with its own mix; when no
    /// other profile is left, there are no profiles at all, and the mix stays as it is.
    pub fn remove_profile(&mut self, id: &str) -> bool {
        if id == DEFAULT_PROFILE || !self.profiles.iter().any(|p| p.id == id) {
            return false;
        }
        if self.settings.profile.as_deref() == Some(id) {
            self.switch_profile(DEFAULT_PROFILE);
        }
        self.profiles.retain(|p| p.id != id);
        if self.profiles.len() <= 1 {
            self.profiles.clear();
            self.settings.profile = None;
        }
        true
    }

    /// The profile after the one in use, round the list; None when there is no other.
    pub fn next_profile(&self) -> Option<&Profile> {
        if self.profiles.len() < 2 {
            return None;
        }
        let at = self
            .profiles
            .iter()
            .position(|p| Some(p.id.as_str()) == self.settings.profile.as_deref())
            .unwrap_or(0);
        self.profiles.get((at + 1) % self.profiles.len())
    }

    /// Every global hotkey the app needs, as (accelerator, vk, mods, action).
    /// Unparseable strings are skipped.
    pub fn hotkeys(&self) -> Vec<Hotkey> {
        let mut list = Vec::new();
        let mut add = |accel: &Option<String>, action: Action| {
            if let Some(accel) = accel
                && let Some((vk, mods)) = keys::parse_accelerator(accel)
            {
                list.push(Hotkey {
                    accel: accel.clone(),
                    vk,
                    mods,
                    action,
                });
            }
        };
        // What the profile in use puts aside gets no key: it is another game's.
        let hidden = self.hidden_sounds();
        for s in self
            .sounds
            .iter()
            .filter(|s| !hidden.contains(s.id.as_str()))
        {
            add(&s.hotkey, Action::Play(s.id.clone()));
        }
        for c in self
            .categories
            .iter()
            .filter(|c| self.category_shown(&c.id))
        {
            add(&c.hotkey, Action::Random(c.id.clone()));
        }
        for a in GlobalAction::ALL {
            add(self.settings.hotkeys.get(a), Action::Global(a));
        }
        list
    }

    /// Who already uses this hotkey, as a label, or None. `except` is the owner being edited.
    pub fn hotkey_owner(&self, accel: &str, except: &Action) -> Option<String> {
        let vk = |h: &str| keys::parse_accelerator(h).map(|(vk, _)| vk);
        // Bruitage presses that key itself: with a finger on Ctrl, it would play « Ctrl + V ».
        let talk = self.settings.talk_key.as_deref();
        if talk.is_some_and(|t| vk(t).is_some() && vk(t) == vk(accel)) {
            return Some("« Appuyer pour parler »".into());
        }
        self.key_owner(Some(except), |h| keys::same_hotkey(h, accel))
    }

    /// The first thing whose hotkey answers `taken`, as a label. `except` is left out.
    fn key_owner(&self, except: Option<&Action>, taken: impl Fn(&str) -> bool) -> Option<String> {
        let taken = |h: &Option<String>| h.as_deref().is_some_and(&taken);
        if let Some(s) = self
            .sounds
            .iter()
            .find(|s| !matches!(except, Some(Action::Play(id)) if *id == s.id) && taken(&s.hotkey))
        {
            return Some(format!("« {} »", s.title));
        }
        if let Some(c) = self.categories.iter().find(|c| {
            !matches!(except, Some(Action::Random(id)) if *id == c.id) && taken(&c.hotkey)
        }) {
            return Some(format!("la catégorie « {} »", c.name));
        }
        GlobalAction::ALL
            .into_iter()
            .find(|&a| except != Some(&Action::Global(a)) && taken(self.settings.hotkeys.get(a)))
            .map(|a| format!("« {} »", a.label()))
    }

    /// Chooses the key to hold while a sound plays, or says why not: one key alone, that no
    /// hotkey uses, with modifiers or without.
    pub fn set_talk_key(&mut self, accel: &str) -> Result<(), String> {
        let Some((vk, 0)) = keys::parse_accelerator(accel) else {
            return Err("Choisis une touche seule, sans Ctrl, Alt, Maj ni Win.".into());
        };
        let taken = |h: &str| keys::parse_accelerator(h).is_some_and(|(k, _)| k == vk);
        if let Some(owner) = self.key_owner(None, taken) {
            let key = keys::format_accelerator(accel);
            return Err(format!(
                "{key} est déjà dans un raccourci : {owner}. Bruitage le déclencherait en la tenant."
            ));
        }
        self.settings.talk_key = Some(accel.to_string());
        Ok(())
    }

    /// What to tell someone who typed a hotkey that something else already has: None when it is
    /// free for `except`.
    pub fn hotkey_conflict(&self, accel: &str, except: &Action) -> Option<String> {
        self.hotkey_owner(accel, except).map(|owner| {
            format!(
                "{} est déjà utilisé par {owner}.",
                keys::format_accelerator(accel)
            )
        })
    }
}

/// Sounds taken out of the library, and where they were.
#[derive(Default)]
pub struct Taken {
    pub sounds: Vec<(usize, Arc<Sound>)>,
    places: Vec<(String, usize, String)>, // category id, position in it, sound id
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    Play(String),   // sound id
    Random(String), // category id: one of its sounds
    Global(GlobalAction),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hotkey {
    pub accel: String,
    pub vk: u32,
    pub mods: u32,
    pub action: Action,
}

// ---------- Library edits ----------

/// Moves the item at `from` next to the one at `target`: just before it, or just after it.
pub fn reorder<T>(list: &mut Vec<T>, from: usize, target: usize, after: bool) {
    if from == target || from >= list.len() || target >= list.len() {
        return;
    }
    let item = list.remove(from);
    let target = if from < target { target - 1 } else { target };
    list.insert(if after { target + 1 } else { target }, item);
}

fn path_parts(p: &str) -> Vec<String> {
    p.split(['\\', '/'])
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Missing sounds found again among `files`, as (sound id, new path). A file is recognized by
/// its name; between files of the same name, the one whose folders end like the old path's
/// wins. A file is given to one sound only.
pub fn relink(missing: &[(String, String)], files: &[String]) -> Vec<(String, String)> {
    let parts: Vec<Vec<String>> = files.iter().map(|f| path_parts(f)).collect();
    let mut taken = vec![false; files.len()];
    let mut found = Vec::new();
    for (id, old) in missing {
        let old = path_parts(old);
        let Some(name) = old.last() else { continue };
        let mut best: Option<(usize, usize)> = None; // (file, path parts in common)
        for (i, f) in parts.iter().enumerate() {
            if taken[i] || f.last() != Some(name) {
                continue;
            }
            let common = f
                .iter()
                .rev()
                .zip(old.iter().rev())
                .take_while(|(a, b)| a == b)
                .count();
            if best.is_none_or(|(_, c)| common > c) {
                best = Some((i, common));
            }
        }
        if let Some((i, _)) = best {
            taken[i] = true;
            found.push((id.clone(), files[i].clone()));
        }
    }
    found
}
