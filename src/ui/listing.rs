//! What the grid shows and what a click selects: the library in, positions and ids out, nothing
//! of egui. `App` (mod.rs, grid.rs) keeps the cache and the side effects around it.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::model::{Library, Sort, Sound, search_key};

#[derive(Clone, PartialEq)]
pub enum View {
    All,
    Favorites,
    Category(String),
    Online,
    /// The mixing console: not sounds either, see panel.rs and mixer.rs.
    Mixer,
    Voice,
}

/// The sounds a view shows, as positions in `lib.sounds`: those the profile in use does not put
/// aside, whose title holds `query` (accents and case ignored), in the order asked for.
pub fn visible(lib: &Library, view: &View, query: &str, sort: Sort) -> Vec<usize> {
    let sounds = &lib.sounds;
    let mut list: Vec<usize> = match view {
        View::All => (0..sounds.len()).collect(),
        View::Favorites => (0..sounds.len()).filter(|&i| sounds[i].favorite).collect(),
        View::Online | View::Mixer | View::Voice => Vec::new(), // not these sounds: see online.rs, mixer.rs
        View::Category(id) => {
            let index: HashMap<&str, usize> = sounds
                .iter()
                .enumerate()
                .map(|(i, s)| (s.id.as_str(), i))
                .collect();
            let ids = lib
                .categories
                .iter()
                .find(|c| c.id == *id)
                .map(|c| c.sound_ids.as_slice())
                .unwrap_or_default();
            ids.iter()
                .filter_map(|id| index.get(id.as_str()).copied())
                .collect()
        }
    };
    let hidden = lib.hidden_sounds();
    if !hidden.is_empty() {
        list.retain(|&i| !hidden.contains(sounds[i].id.as_str()));
    }
    let q = search_key(query.trim());
    if !q.is_empty() {
        list.retain(|&i| search_key(&sounds[i].title).contains(&q));
    }
    match sort {
        Sort::Manual => {}
        Sort::Title => {
            list.sort_by_cached_key(|&i| (search_key(&sounds[i].title), sounds[i].title.clone()))
        }
        Sort::Plays => list.sort_by_key(|&i| std::cmp::Reverse(sounds[i].plays)),
    }
    list
}

/// Whether `visible` gives the same list for both, one a changed copy of the other: a volume, a
/// mix, a hotkey do not move the sounds. What a copy still shares with the other is told apart by
/// its address alone.
pub fn same_list(a: &Library, b: &Library, sort: Sort) -> bool {
    let hidden = |l: &Library| -> Vec<String> {
        l.active_profile()
            .map(|p| p.hidden_categories.clone())
            .unwrap_or_default()
    };
    a.sounds.len() == b.sounds.len()
        && a.categories.len() == b.categories.len()
        && a.sounds.iter().zip(&b.sounds).all(|(x, y)| {
            Arc::ptr_eq(x, y)
                || (x.id == y.id
                    && x.title == y.title
                    && x.favorite == y.favorite
                    && (sort != Sort::Plays || x.plays == y.plays))
        })
        && a.categories
            .iter()
            .zip(&b.categories)
            .all(|(x, y)| Arc::ptr_eq(x, y) || (x.id == y.id && x.sound_ids == y.sound_ids))
        && hidden(a) == hidden(b)
}

/// The view to show once a clip has just been kept. The mixing page, where it was kept, has no
/// right column, the only place a sound's volume, speed and mode are set: the library takes its
/// place. Any other view stays, since the person has moved on in the meantime.
pub fn after_keeping(view: View) -> View {
    match view {
        View::Mixer | View::Voice => View::All,
        other => other,
    }
}

pub fn keep_shown(selected: &mut HashSet<String>, lib: &Library, visible: &[usize]) {
    if selected.is_empty() {
        return;
    }
    let shown: HashSet<&str> = visible.iter().map(|&i| lib.sounds[i].id.as_str()).collect();
    selected.retain(|id| shown.contains(id.as_str()));
}

/// Ctrl-click: the sound goes into the selection or out of it, and starts the next range.
pub fn toggle(selected: &mut HashSet<String>, anchor: &mut Option<String>, id: &str) {
    if !selected.remove(id) {
        selected.insert(id.to_string());
    }
    *anchor = Some(id.to_string());
}

/// Shift-click: every sound of `list` from the anchor to this one is selected. An anchor that
/// is not in the list any more (another view, a search) leaves just this sound; with no anchor
/// yet, this sound becomes it.
pub fn select_range(
    selected: &mut HashSet<String>,
    anchor: &mut Option<String>,
    list: &[&Sound],
    id: &str,
) {
    let at = |x: &str| list.iter().position(|s| s.id == x);
    let end = at(id);
    let start = anchor.as_deref().and_then(at).or(end);
    if let (Some(a), Some(b)) = (start, end) {
        for s in &list[a.min(b)..=a.max(b)] {
            selected.insert(s.id.clone());
        }
    }
    if anchor.is_none() {
        *anchor = Some(id.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Category;

    fn sound(id: &str, title: &str) -> Arc<Sound> {
        let mut s = Sound::new(&format!("C:/sons/{id}.mp3"));
        s.id = id.into();
        s.title = title.into();
        s.into()
    }

    fn category(id: &str, sound_ids: &[&str]) -> Arc<Category> {
        Arc::new(Category {
            id: id.into(),
            name: id.into(),
            sound_ids: sound_ids.iter().map(|s| s.to_string()).collect(),
            hotkey: None,
        })
    }

    /// Four sounds, in this order of the library: Éclat, bravo, Alpha, Zèbre.
    fn library() -> Library {
        Library {
            sounds: vec![
                sound("a", "Éclat"),
                sound("b", "bravo"),
                sound("c", "Alpha"),
                sound("d", "Zèbre"),
            ],
            ..Library::default()
        }
    }

    fn ids<'a>(lib: &'a Library, list: &[usize]) -> Vec<&'a str> {
        list.iter().map(|&i| lib.sounds[i].id.as_str()).collect()
    }

    fn show(lib: &Library, view: &View, query: &str, sort: Sort) -> Vec<String> {
        ids(lib, &visible(lib, view, query, sort))
            .into_iter()
            .map(String::from)
            .collect()
    }

    #[test]
    fn a_clip_kept_on_the_mixing_page_goes_to_the_library_and_nowhere_else() {
        assert!(after_keeping(View::Mixer) == View::All);
        assert!(after_keeping(View::Voice) == View::All);
        for stays in [
            View::All,
            View::Favorites,
            View::Category("c".into()),
            View::Online,
        ] {
            assert!(after_keeping(stays.clone()) == stays);
        }
    }

    #[test]
    fn a_search_leaves_no_hidden_sound_selected() {
        let lib = library();
        let mut selected: HashSet<String> = ["a", "c"].map(String::from).into();
        let shown = visible(&lib, &View::All, "alpha", Sort::Manual);
        keep_shown(&mut selected, &lib, &shown);
        assert_eq!(selected, HashSet::from(["c".to_string()]));
    }

    #[test]
    fn the_views_show_their_own_sounds() {
        let mut lib = library();
        lib.sound_mut("b").unwrap().favorite = true;
        lib.sound_mut("d").unwrap().favorite = true;
        assert_eq!(
            show(&lib, &View::All, "", Sort::Manual),
            ["a", "b", "c", "d"]
        );
        assert_eq!(show(&lib, &View::Favorites, "", Sort::Manual), ["b", "d"]);
        // The online catalogue and the mixing console are not these sounds.
        assert!(show(&lib, &View::Online, "", Sort::Manual).is_empty());
        assert!(show(&lib, &View::Mixer, "", Sort::Manual).is_empty());
    }

    #[test]
    fn a_category_keeps_its_own_order_and_skips_ids_that_are_gone() {
        let mut lib = library();
        lib.categories = vec![category("c1", &["d", "gone", "a"])];
        assert_eq!(
            show(&lib, &View::Category("c1".into()), "", Sort::Manual),
            ["d", "a"]
        );
        assert!(show(&lib, &View::Category("nobody".into()), "", Sort::Manual).is_empty());
    }

    #[test]
    fn a_profile_puts_aside_the_sounds_that_are_only_in_hidden_categories() {
        let mut lib = library();
        lib.categories = vec![
            category("shown", &["b", "c"]),
            category("put_aside", &["c", "d"]),
        ];
        lib.add_profile("Jeu", vec!["put_aside".into()]).unwrap();
        // d is only in the hidden category; c is in a shown one too; a is in none.
        assert_eq!(show(&lib, &View::All, "", Sort::Manual), ["a", "b", "c"]);
        assert!(
            show(&lib, &View::Category("put_aside".into()), "", Sort::Manual)
                .contains(&"c".to_string())
        );
        assert!(
            !show(&lib, &View::Category("put_aside".into()), "", Sort::Manual)
                .contains(&"d".to_string())
        );
    }

    #[test]
    fn a_search_ignores_accents_case_and_the_spaces_around() {
        let lib = library();
        assert_eq!(show(&lib, &View::All, "eclat", Sort::Manual), ["a"]);
        assert_eq!(show(&lib, &View::All, "  BRAV ", Sort::Manual), ["b"]);
        assert_eq!(
            show(&lib, &View::All, "   ", Sort::Manual).len(),
            4,
            "nothing to look for"
        );
        assert!(show(&lib, &View::All, "zzz", Sort::Manual).is_empty());
    }

    #[test]
    fn titles_sort_without_regard_to_accents_or_case() {
        let lib = library();
        // Alpha, bravo, Éclat, Zèbre. Compared as they are written, Zèbre (a capital) would come
        // before bravo and Éclat (an accent) after everything.
        assert_eq!(
            show(&lib, &View::All, "", Sort::Title),
            ["c", "b", "a", "d"]
        );
    }

    #[test]
    fn the_most_played_come_first_and_ties_keep_the_order_of_the_library() {
        let mut lib = library();
        lib.sound_mut("a").unwrap().plays = 1;
        lib.sound_mut("b").unwrap().plays = 5;
        lib.sound_mut("c").unwrap().plays = 1;
        assert_eq!(
            show(&lib, &View::All, "", Sort::Plays),
            ["b", "a", "c", "d"]
        );
    }

    #[test]
    fn the_list_is_made_again_only_when_something_it_depends_on_changed() {
        let mut before = library();
        before.categories = vec![category("c1", &["a", "b"])];
        before.add_profile("Jeu", vec!["c1".into()]).unwrap();
        let same = |sort: Sort, change: &dyn Fn(&mut Library)| {
            let mut after = before.clone();
            change(&mut after);
            same_list(&before, &after, sort)
        };
        let manual = |change: &dyn Fn(&mut Library)| same(Sort::Manual, change);
        assert!(manual(&|_| {}));
        assert!(manual(&|l| l.sound_mut("a").unwrap().volume = 0.5));
        assert!(manual(&|l| l.settings.mix.app_volume = 0.5));
        assert!(manual(&|l| l.sound_mut("a").unwrap().plays += 1));
        assert!(!same(Sort::Plays, &|l| l.sound_mut("a").unwrap().plays += 1));
        assert!(!manual(&|l| l.sound_mut("a").unwrap().title = "Z".into()));
        assert!(!manual(&|l| l.sound_mut("a").unwrap().favorite = true));
        assert!(!manual(&|l| l.sounds.swap(0, 1)));
        assert!(!manual(&|l| drop(l.sounds.pop())));
        assert!(!manual(&|l| l
            .category_mut("c1")
            .unwrap()
            .sound_ids
            .swap(0, 1)));
        assert!(!manual(&|l| l.categories.clear()));
        assert!(!manual(&|l| drop(
            l.switch_profile(crate::model::DEFAULT_PROFILE)
        )));
    }

    fn selection(selected: &HashSet<String>) -> Vec<&str> {
        let mut ids: Vec<&str> = selected.iter().map(String::as_str).collect();
        ids.sort_unstable();
        ids
    }

    #[test]
    fn ctrl_click_toggles_a_sound_and_starts_the_next_range_there() {
        let (mut selected, mut anchor) = (HashSet::new(), None);
        toggle(&mut selected, &mut anchor, "b");
        toggle(&mut selected, &mut anchor, "d");
        assert_eq!(selection(&selected), ["b", "d"]);
        assert_eq!(anchor.as_deref(), Some("d"));
        toggle(&mut selected, &mut anchor, "b");
        assert_eq!(selection(&selected), ["d"], "a second click takes it out");
        assert_eq!(
            anchor.as_deref(),
            Some("b"),
            "and it is still where the next range starts"
        );
    }

    #[test]
    fn shift_click_selects_from_the_anchor_to_the_sound_in_either_direction() {
        let lib = library();
        let list: Vec<&Sound> = lib.sounds.iter().map(Arc::as_ref).collect();
        let (mut selected, mut anchor) = (HashSet::new(), Some("b".to_string()));
        select_range(&mut selected, &mut anchor, &list, "d");
        assert_eq!(selection(&selected), ["b", "c", "d"]);
        assert_eq!(anchor.as_deref(), Some("b"), "the anchor stays");
        selected.clear();
        select_range(&mut selected, &mut anchor, &list, "a");
        assert_eq!(selection(&selected), ["a", "b"]);
    }

    #[test]
    fn shift_click_with_an_anchor_that_is_not_shown_selects_only_that_sound() {
        let lib = library();
        let list: Vec<&Sound> = lib.sounds.iter().map(Arc::as_ref).collect();
        let (mut selected, mut anchor) = (HashSet::new(), Some("filtered out".to_string()));
        select_range(&mut selected, &mut anchor, &list, "c");
        assert_eq!(selection(&selected), ["c"]);
    }

    #[test]
    fn the_first_shift_click_selects_the_sound_and_makes_it_the_anchor() {
        let lib = library();
        let list: Vec<&Sound> = lib.sounds.iter().map(Arc::as_ref).collect();
        let (mut selected, mut anchor) = (HashSet::new(), None);
        select_range(&mut selected, &mut anchor, &list, "c");
        assert_eq!(selection(&selected), ["c"]);
        assert_eq!(anchor.as_deref(), Some("c"));
        select_range(&mut selected, &mut anchor, &list, "a");
        assert_eq!(selection(&selected), ["a", "b", "c"]);
    }
}
