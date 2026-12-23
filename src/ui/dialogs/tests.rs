use super::*;

#[test]
fn a_cut_is_kept_only_when_there_is_one() {
    let library = crate::model::normalize_library(&serde_json::Value::Null);
    let mut ed = Editor::open(&Sound::new("a.wav"), &library);
    assert_eq!(ed.cut(None), (0.0, None));
    assert_eq!(ed.cut(Some(3.0)), (0.0, None), "listened to after opening");
    ed.end = 3.0;
    assert_eq!(ed.cut(Some(3.0)), (0.0, None));
    (ed.start, ed.end) = (0.5, 2.0);
    assert_eq!(ed.cut(Some(3.0)), (0.5, Some(2.0)));
}
