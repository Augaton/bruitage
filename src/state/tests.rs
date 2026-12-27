use super::*;

#[test]
fn only_unused_clips_are_deleted() {
    let dir = Path::new("data").join("clips");
    let sound = |path: &Path| Arc::new(Sound::new(&path.to_string_lossy()));
    let clip = sound(&dir.join("a.wav"));
    let shared = sound(&dir.join("b.wav"));
    let elsewhere = sound(&Path::new("musique").join("c.wav"));
    let sneaky = sound(&dir.join("..").join("d.wav"));
    let kept = [shared.clone()];
    let removed = [clip.clone(), shared, elsewhere, sneaky].map(|s| (0, s));
    assert_eq!(
        orphan_clips(&removed, &kept, &dir),
        std::slice::from_ref(&clip.path)
    );
}

#[test]
fn a_play_waits_to_be_saved_but_never_delays_a_change() {
    let now = Instant::now();
    let play = save_due(None, Save::Later, now);
    assert_eq!(play, now + PLAYS_DELAY);
    let later = now + Duration::from_secs(10);
    assert_eq!(save_due(Some(play), Save::Later, later), play);
    let change = save_due(Some(play), Save::Soon, later);
    assert_eq!(change, later + SAVE_DELAY);
    assert_eq!(save_due(Some(change), Save::Later, later), change);
}

#[test]
fn only_the_pictures_of_sounds_gone_from_the_server_are_forgotten() {
    let dir = std::env::temp_dir().join(format!("bruitage-pictures-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("ecoute")).unwrap();
    for name in ["a1.png", "b2.png", "c3.png", "notes.txt"] {
        std::fs::write(dir.join(name), "x").unwrap();
    }
    let item = |id: &str, image| Remote {
        id: id.into(),
        title: String::new(),
        author: String::new(),
        image,
        mine: false,
    };
    online::forget_pictures(&dir, &[item("a1", true), item("b2", false)]);
    let left = |name: &str| dir.join(name).exists();
    assert!(left("a1.png") && left("notes.txt") && left("ecoute"));
    assert!(!left("b2.png") && !left("c3.png"));
    std::fs::remove_dir_all(&dir).unwrap();
}
