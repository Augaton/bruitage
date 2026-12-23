use crate::model::Device;

use super::*;

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn the_filter_is_a_problem_only_when_known_to_be_missing() {
    let missing = FilterStatus {
        ok: true,
        ..Default::default()
    };
    let installed = FilterStatus {
        ok: true,
        installed: names(&["Micro"]),
        ..Default::default()
    };
    let unknown = FilterStatus::default(); // the check itself failed
    let out = names(&["Casque"]);
    assert!(matches!(
        sending(&Cable::Filter, Some(&missing), false, &out),
        Sending::Problem {
            download: false,
            ..
        }
    ));
    assert_eq!(
        sending(&Cable::Filter, Some(&installed), false, &out),
        Sending::Live
    );
    assert_eq!(
        sending(&Cable::Filter, Some(&unknown), false, &out),
        Sending::Live
    );
    assert_eq!(sending(&Cable::Filter, None, false, &out), Sending::Live);
}

#[test]
fn the_card_never_says_the_others_hear_you_when_the_mixing_says_otherwise() {
    // A link that works, and a mixing that keeps the others from the sounds, or from all.
    assert_eq!(refined(Sending::Live, true, false), Sending::Live);
    assert_eq!(refined(Sending::Live, false, false), Sending::SoundsOff);
    assert_eq!(refined(Sending::Live, true, true), Sending::Muted);
    assert_eq!(refined(Sending::Live, false, true), Sending::Muted);
    // What is already a problem, or a choice, says what it said.
    assert_eq!(refined(Sending::Local, false, true), Sending::Local);
    let problem = Sending::Problem {
        reason: "x".into(),
        download: false,
    };
    assert_eq!(
        refined(problem, false, true),
        Sending::Problem {
            reason: "x".into(),
            download: false,
        }
    );
}

#[test]
fn a_cable_is_a_problem_unless_it_runs_or_it_was_turned_off_on_purpose() {
    let plain = names(&["Haut-parleurs"]);
    let with_cable = names(&["Haut-parleurs", "CABLE Input (VB-Audio Virtual Cable)"]);
    // Running: all well.
    assert_eq!(sending(&Cable::Unset, None, true, &plain), Sending::Live);
    // No device list yet: nothing to say.
    assert_eq!(sending(&Cable::Unset, None, false, &[]), Sending::Live);
    // Never chosen, no cable around: say what to do, offer the cable.
    assert!(matches!(
        sending(&Cable::Unset, None, false, &plain),
        Sending::Problem { download: true, .. }
    ));
    // A cable is there but not used: no download to offer.
    assert!(matches!(
        sending(&Cable::Unset, None, false, &with_cable),
        Sending::Problem {
            download: false,
            ..
        }
    ));
    // Chosen but gone (unplugged, uninstalled): it says which one, and offers the download
    // only for a VB-Cable that is not around.
    let gone = Cable::Device(Device::named("CABLE Input (VB-Audio Virtual Cable)"));
    match sending(&gone, None, false, &plain) {
        Sending::Problem { reason, download } => {
            assert!(reason.contains("CABLE Input") && reason.contains("introuvable"));
            assert!(download);
        }
        other => panic!("{other:?}"),
    }
    let other_gone = Cable::Device(Device::named("Line 1 (Virtual Audio Cable)"));
    assert!(matches!(
        sending(&other_gone, None, false, &plain),
        Sending::Problem {
            download: false,
            ..
        }
    ));
    // Chosen and there, yet not running: the generic line, not the one for a cable that is gone.
    match sending(&gone, None, false, &with_cable) {
        Sending::Problem { reason, .. } => assert!(!reason.contains("introuvable")),
        other => panic!("{other:?}"),
    }
    // Turned off by choice: a state, not a fault, with or without a cable.
    assert_eq!(sending(&Cable::Off, None, false, &plain), Sending::Local);
    assert_eq!(
        sending(&Cable::Off, None, false, &with_cable),
        Sending::Local
    );
}
