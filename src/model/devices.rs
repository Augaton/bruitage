// The devices as the library saves them, and what the microphone filter says of itself.

use super::*;

/// Saved device -> current device name. "" is the Windows default. Names are compared to
/// the id first, then the label (ids saved by the Electron version were Chromium hashes).
pub fn resolve_device(names: &[String], saved: &Device) -> Option<String> {
    if saved.id.is_empty() {
        return Some(String::new());
    }
    names
        .iter()
        .find(|n| **n == saved.id)
        .or_else(|| names.iter().find(|n| **n == saved.label))
        .cloned()
}

pub fn is_virtual_cable(name: &str) -> bool {
    let n = name.to_lowercase();
    ["cable input", "vb-audio", "voicemeeter input"]
        .iter()
        .any(|k| n.contains(k))
}

/// The capture side of a virtual cable: mixing it back in would loop the sounds.
pub fn is_cable_capture(name: &str) -> bool {
    let n = name.to_lowercase();
    n.contains("cable output") || n.contains("vb-audio")
}

// ---------- Microphone filter (native/) ----------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FilterStatus {
    pub ok: bool,
    pub error: String,
    pub dll: bool,
    pub installed: Vec<String>,
    pub soundpad: Vec<String>,
    pub eligible: Vec<String>,
    pub outdated: bool, // the installed filter is older than this app's
}

/// What the app sees of the filter's ring (native/shared.h).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterLive {
    NoMap,     // not loaded: not installed, or no app records the microphone
    Idle,      // loaded, but no microphone processed for a second
    Live(u32), // a microphone at this rate receives the sounds
}

pub fn filter_error(code: &str) -> String {
    match code {
        "not-admin" => "Windows n’a pas donné les droits administrateur.".into(),
        "not-built" => "Filtre absent de cette version : compile native\\build.cmd (g++ de MSYS2), puis l’appli.".into(),
        "no-mic" => "Aucun micro compatible.".into(),
        "cancelled" => "Autorisation refusée.".into(),
        "tampered" => "Le script du filtre a été modifié sur le disque avant de s’exécuter : rien n’a été fait.".into(),
        "bad-dll" => "Le filtre a été modifié avant d’être installé : installation annulée.".into(),
        other => other.into(),
    }
}

fn quoted_list(names: &[String]) -> String {
    names
        .iter()
        .map(|n| format!("« {n} »"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Settings text about the filter. status: None while unknown.
pub fn filter_message(status: Option<&FilterStatus>, live: FilterLive) -> String {
    let Some(status) = status else {
        return "Vérification du filtre…".into();
    };
    if !status.ok {
        return format!("État du filtre inconnu : {}", filter_error(&status.error));
    }
    if status.installed.is_empty() {
        if status.eligible.is_empty() {
            return "Aucun micro compatible : le filtre se pose sur un micro branché qui n’a pas déjà un effet du fabricant.".into();
        }
        let soundpad = if status.soundpad.is_empty() {
            ""
        } else {
            " Il remplace celui de Soundpad : Soundpad n’enverra plus de son tant que ce filtre est là, et le retirer remet celui de Soundpad."
        };
        return format!(
            "Filtre non installé. Il se posera sur {}. Windows demandera l’autorisation, et le son du PC se coupera une seconde.{soundpad}",
            quoted_list(&status.eligible)
        );
    }
    let at = quoted_list(&status.installed);
    match live {
        FilterLive::Live(_) => {
            format!("Actif sur {at} : toutes les applis qui écoutent ce micro entendent les sons.")
        }
        FilterLive::Idle => {
            format!("Installé sur {at}. Aucune appli n’écoute ce micro en ce moment.")
        }
        FilterLive::NoMap => format!(
            "Installé sur {at}. Il se met en marche dès qu’une appli (Discord, un jeu…) écoute ce micro."
        ),
    }
}
