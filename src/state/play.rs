// What Core does to play sounds: a hotkey or a click, a random one in a category, an audition.

use std::collections::HashSet;
use std::hash::{BuildHasher, RandomState};
use std::time::Instant;

use crate::audio::engine::PlayRequest;
use crate::model::{Action, GlobalAction, Mode, Sound, effective_mode, pick_random, plan_play};

use super::*;

impl Core {
    pub fn on_action(&self, action: &Action) {
        match action {
            Action::Play(id) => self.trigger(id),
            Action::Random(category) => self.play_random(category),
            Action::Global(GlobalAction::StopAll) => self.stop_all(),
            Action::Global(GlobalAction::PauseAll) => self.engine.toggle_pause_all(),
            Action::Global(GlobalAction::VolUp) => self.engine.nudge_volumes(VOLUME_STEP),
            Action::Global(GlobalAction::VolDown) => self.engine.nudge_volumes(-VOLUME_STEP),
            Action::Global(GlobalAction::ToggleMic) => self.toggle_mics(),
            Action::Global(GlobalAction::ToggleVoice) => self.toggle_voice(),
            Action::Global(GlobalAction::NextProfile) => self.next_profile(),
            Action::Global(GlobalAction::ToggleHotkeys) => {
                let off = self.toggle_hotkeys();
                self.engine.chime(!off);
            }
            Action::Global(GlobalAction::ToggleApp) => {
                self.toggle_app();
                // In game the window is out of sight: say by ear which way it went.
                self.engine.chime(self.app_source().is_some());
            }
        }
        self.repaint();
    }

    /// Silences everything sent to the others: the sounds, and the captured application.
    pub fn stop_all(&self) {
        self.engine.stop_all();
        if self.app_source().is_some() {
            self.set_app_source(None);
        }
    }

    pub fn app_source(&self) -> Option<String> {
        lock(&self.app_source).clone()
    }

    /// Cuts the captured application, or captures the last one again.
    pub fn toggle_app(&self) {
        if self.app_source().is_some() {
            return self.set_app_source(None);
        }
        let last = lock(&self.last_app).clone();
        match last {
            Some(exe) => self.set_app_source(Some(exe)),
            None => self.toast("Choisis d’abord une appli à rejouer", false),
        }
    }

    pub fn set_app_source(&self, exe: Option<String>) {
        if exe.is_some() {
            *lock(&self.last_app) = exe.clone();
        }
        *lock(&self.app_source) = exe;
        self.configure_audio();
        self.repaint();
    }

    pub fn trigger(&self, sound_id: &str) {
        let Some((sound, mode, exclusive)) = self.read(|lib| {
            lib.sound(sound_id).map(|s| {
                (
                    s.clone(),
                    effective_mode(s, &lib.settings),
                    lib.settings.exclusive,
                )
            })
        }) else {
            return;
        };
        self.play(&sound, mode, exclusive, false);
    }

    /// The sounds a category's hotkey may play, as (id, path): those whose file is there.
    pub(super) fn random_candidates(&self, category: &str) -> Vec<(String, String)> {
        let missing = lock(&self.missing).clone();
        self.read(|l| {
            let Some(c) = l.category(category) else {
                return Vec::new();
            };
            let members: HashSet<&String> = c.sound_ids.iter().collect();
            l.sounds
                .iter()
                .filter(|s| members.contains(&s.id) && !missing.contains(&s.id))
                .map(|s| (s.id.clone(), s.path.clone()))
                .collect()
        })
    }

    /// Picks the category's next sound now, and decodes it: the hotkey plays at once without
    /// decoding the whole category ahead.
    pub(super) fn plan_random(
        &self,
        category: &str,
        candidates: &[(String, String)],
        last: Option<&str>,
    ) {
        let ids: Vec<&str> = candidates.iter().map(|(id, _)| id.as_str()).collect();
        let seed = RandomState::new().hash_one(Instant::now());
        let Some(i) =
            pick_random(&ids, last, seed).and_then(|id| ids.iter().position(|x| *x == id))
        else {
            return;
        };
        self.engine.preload(&candidates[i].1);
        lock(&self.next_random).insert(category.to_string(), candidates[i].0.clone());
    }

    /// A category's hotkey: the sound picked in advance, then the next one is picked, never the
    /// same twice in a row.
    fn play_random(&self, category: &str) {
        let candidates = self.random_candidates(category);
        let planned = lock(&self.next_random)
            .remove(category)
            .filter(|id| candidates.iter().any(|(x, _)| x == id));
        let id = match planned {
            Some(id) => id,
            None => {
                let ids: Vec<&str> = candidates.iter().map(|(id, _)| id.as_str()).collect();
                let seed = RandomState::new().hash_one(Instant::now());
                let Some(id) = pick_random(&ids, None, seed) else {
                    return;
                };
                id.to_string()
            }
        };
        self.trigger(&id);
        self.plan_random(category, &candidates, Some(&id));
    }

    /// The editor's "Listen": the settings being edited, from the start.
    pub fn preview(&self, sound: &Sound) {
        self.play(sound, Mode::Restart, false, true);
    }

    /// Alt + click on a sound: in your headphones only. Again while it plays, it stops.
    pub fn listen(&self, sound: &Sound) {
        let active = self.engine.active();
        if active.iter().any(|v| v.local && v.sound_id == sound.id) {
            self.engine.stop_local(&sound.id);
        } else {
            self.preview(sound);
        }
    }

    fn play(&self, sound: &Sound, mode: Mode, exclusive: bool, local: bool) {
        if lock(&self.missing).contains(&sound.id) {
            self.toast(format!("Fichier introuvable : {}", sound.path), true);
            return;
        }
        let active = self.engine.active();
        let same: Vec<u64> = active
            .iter()
            .filter(|v| v.sound_id == sound.id && v.local == local)
            .map(|v| v.id)
            .collect();
        let all: Vec<u64> = active.iter().map(|v| v.id).collect();
        let (stop, play) = plan_play(mode, &same, &all, exclusive);
        for id in stop {
            self.engine.stop(id);
        }
        if play {
            self.engine.play(PlayRequest {
                sound_id: sound.id.clone(),
                path: sound.path.clone(),
                title: sound.title.clone(),
                volume: sound.volume as f32,
                rate: sound.rate as f32,
                local,
                start: sound.start,
                end: sound.end,
                fade_in: sound.fade_in,
                fade_out: sound.fade_out,
            });
        }
    }
}
