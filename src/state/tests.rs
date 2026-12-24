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
