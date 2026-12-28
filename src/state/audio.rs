// What Core does for the audio side: the settings sent to the engine, the volumes, the cable and
// the microphone filter.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};

use crate::audio::engine::{AudioConfig, ExtraInput};
use crate::audio::mixer::Levels;
use crate::filter::{self, FilterAction};
use crate::model::{Cable, Device, FIRST_ADDED, Settings, is_virtual_cable};

use super::*;

impl Core {
    pub fn configure_audio(&self) {
        let s = self.read(|l| l.settings.clone());
        self.apply_levels(&s);
        let noise = s.mix.mic_noise_suppression.then_some(s.mix.noise_strength);
        self.engine.set_voice_options(noise, s.mix.ducking);
        self.engine.set_voice_effect(s.voice_effect());
        let (known, filtered) = {
            let filter = lock(&self.filter);
            let status = filter.status.as_ref();
            (
                status.is_some(),
                status.map_or_else(Vec::new, |st| st.installed.clone()),
            )
        };
        // With the filter, a microphone that has it must not be mixed in: it would loop the
        // sounds. Until the filter says which have it (a moment after start-up), none is.
        let extra_mics = if s.cable_device == Cable::Filter && !known {
            Vec::new()
        } else {
            let strength = s.mix.noise_strength;
            s.mix
                .extra_mics
                .iter()
                .map(|m| ExtraInput {
                    device: m.device.clone(),
                    noise: m.noise.then_some(strength),
                })
                .collect()
        };
        let (outputs, routes) = (s.extra_outputs.clone(), s.routes());
        self.engine.configure(AudioConfig {
            monitor: s.monitor_device,
            cable: s.cable_device,
            mic: s.mic_device,
            mic_enabled: s.mic_enabled,
            noise_suppression: noise,
            app: self.app_source(),
            listen: self.listening(),
            filtered,
            extra_mics,
            outputs,
            routes,
        });
    }

    /// Every volume, mute and route the mixer reads: nothing to rebuild, a change is heard at
    /// once. A muted source has the volume 0.
    fn apply_levels(&self, s: &Settings) {
        let live = |muted: bool, volume: f64| if muted { 0.0 } else { volume as f32 };
        self.engine.set_levels(Levels {
            sounds: std::array::from_fn(|bus| s.mix.sound_volume(bus) as f32),
            outputs: s.mix.bus_volume.map(|v| v as f32),
            mic: live(s.mic_muted, s.mix.mic_volume),
            extra_mics: s
                .mix
                .extra_mics
                .iter()
                .map(|m| live(m.muted, m.volume))
                .collect(),
            app: live(s.app_muted, s.mix.app_volume),
            routes: s.routes(),
        });
    }

    /// Puts a device in an added output's slot, or empties it.
    pub fn set_output(&self, slot: usize, device: Option<Device>) {
        self.edit(|lib| lib.set_output(slot, device));
        // A new output starts audible, whatever the last one in its slot was left as.
        self.engine.set_output_muted(FIRST_ADDED + slot, false);
        self.save();
        self.configure_audio();
    }

    pub fn refresh_levels(&self) {
        self.apply_levels(&self.read(|l| l.settings.clone()));
    }

    /// The key that cuts every microphone, or brings them back: told by a short sound, since in
    /// game the window is out of sight.
    pub(super) fn toggle_mics(&self) {
        match self.edit(|lib| lib.settings.toggle_mics()) {
            Ok((cut, voice)) => {
                self.save();
                self.refresh_levels();
                if voice {
                    self.engine.chime(!cut);
                } else {
                    // Your voice goes on: a sound that says "cut" would be a lie.
                    self.toast(
                        if cut {
                            "Micros ajoutés coupés. Ta voix passe toujours : avec le filtre, coupe-la dans Windows ou dans ton appli."
                        } else {
                            "Micros ajoutés remis."
                        },
                        false,
                    );
                }
            }
            Err(reason) => self.toast(reason, false),
        }
    }

    pub fn refresh_voice_effect(&self) {
        self.engine
            .set_voice_effect(self.read(|l| l.settings.voice_effect()));
    }

    pub(super) fn toggle_voice(&self) {
        match self.edit(|lib| lib.settings.toggle_voice()) {
            Ok(on) => {
                self.save();
                self.refresh_voice_effect();
                self.engine.chime(on);
            }
            Err(reason) => self.toast(reason, false),
        }
    }

    pub fn listening(&self) -> bool {
        self.listening.load(Ordering::Relaxed)
    }

    pub fn set_listening(&self, on: bool) {
        self.listening.store(on, Ordering::Relaxed);
        self.configure_audio();
        self.repaint();
    }

    /// First start: the filter if it is installed, else a virtual cable if there is one.
    pub(super) fn detect_cable(&self) {
        match self.read(|l| l.settings.cable_device.clone()) {
            Cable::Unset => {}
            Cable::Filter => return self.refresh_filter(),
            _ => return,
        }
        self.refresh_filter();
        let installed = lock(&self.filter)
            .status
            .as_ref()
            .is_some_and(|s| s.ok && !s.installed.is_empty());
        let cable = if installed {
            None
        } else {
            // The device list comes from the audio thread, a moment after start-up.
            let deadline = Instant::now() + Duration::from_secs(4);
            loop {
                let outputs = self.engine.status().outputs;
                if !outputs.is_empty() || Instant::now() > deadline {
                    break outputs.into_iter().find(|n| is_virtual_cable(n));
                }
                thread::sleep(Duration::from_millis(100));
            }
        };
        let chosen = self.edit(|lib| {
            if lib.settings.cable_device != Cable::Unset {
                return false; // chosen meanwhile
            }
            lib.settings.cable_device = match (&cable, installed) {
                (_, true) => Cable::Filter,
                (Some(name), false) => Cable::Device(Device::named(name)),
                (None, false) => return false,
            };
            true
        });
        if !chosen {
            return;
        }
        if let Some(name) = cable {
            self.toast(format!("Micro virtuel détecté : {name}"), false);
        }
        self.save();
        self.configure_audio();
    }

    /// Asks mic-filter.ps1 which microphones have the filter (about a second).
    pub fn refresh_filter(&self) {
        let status = filter::status();
        if status.outdated && self.read(|l| l.settings.cable_device == Cable::Filter) {
            self.toast(
                "Nouvelle version du filtre micro : Réglages, « Mettre à jour le filtre »",
                false,
            );
        }
        let before = lock(&self.filter)
            .status
            .replace(status.clone())
            .map(|s| s.installed);
        // The engine keeps the filter's microphones out of the ones it mixes in: it must know.
        if before.as_ref() != Some(&status.installed) {
            self.configure_audio();
        }
        self.repaint();
    }

    pub fn run_filter(self: &Arc<Core>, action: FilterAction) {
        lock(&self.filter).busy = true;
        let core = self.clone();
        thread::spawn(move || {
            let result = filter::run(action);
            lock(&core.filter).busy = false;
            journal::note(format!(
                "filtre micro, {action:?} : {}",
                if result.ok { "fait" } else { &result.error }
            ));
            if result.ok {
                lock(&core.filter).status = Some(result);
                core.toast(
                    if action == FilterAction::Install {
                        "Filtre installé sur ton micro."
                    } else {
                        "Filtre retiré : le micro est revenu à son état d’avant."
                    },
                    false,
                );
                // The script restarted the Windows audio service: every stream is reopened.
                core.engine.reset();
                core.configure_audio();
            } else {
                core.toast(
                    format!(
                        "Filtre micro : {}",
                        crate::model::filter_error(&result.error)
                    ),
                    true,
                );
            }
            core.repaint();
        });
    }
}
