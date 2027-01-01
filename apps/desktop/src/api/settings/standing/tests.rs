use std::collections::BTreeSet;

use super::*;
use crate::api::settings::{Book, address, pages};

/// The settings of the three kinds of pages, each once.
fn on_the_pages() -> BTreeSet<&'static str> {
    [Book::Process, Book::Filament, Book::Printer]
        .into_iter()
        .flat_map(|book| pages(book).options.keys())
        .map(|key| address(key).0)
        .collect()
}

/// A new setting on a page is looked at: is it followed?
#[test]
fn every_setting_on_a_page_stands_in_one_list() {
    let on = on_the_pages();
    let lists = (NOT.iter().map(|(key, _)| *key))
        .chain(INFORMATION.split(' '))
        .chain(WHEN.iter().flat_map(|(_, keys)| keys.split(' ')))
        .chain(FOLLOWED.split(' '));
    let mut once = BTreeSet::new();
    for key in lists {
        assert!(once.insert(key), "{key} is listed twice");
    }
    let missing: Vec<_> = on.difference(&once).collect();
    assert!(
        missing.is_empty(),
        "on a page and in no list of standing.rs: see what the engine does with them: {missing:?}"
    );
    let gone: Vec<_> = once.difference(&on).collect();
    assert!(gone.is_empty(), "on no page any more: {gone:?}");
}

/// The engine's own list of what it does not follow and this one agree.
#[test]
fn what_the_engine_says_it_does_not_follow_is_marked() {
    for key in on_the_pages() {
        let marked = matches!(standing(key), Standing::Not(_));
        assert_eq!(edge_engine::is_not_followed(key), marked, "{key}");
    }
}

#[test]
fn a_setting_in_no_list_is_marked() {
    assert_eq!(standing("a_new_setting"), Standing::Not(UNKNOWN));
    assert_eq!(
        standing("eng_plate_temp"),
        Standing::Followed(Some("Used when this plate is the bed type chosen."))
    );
    assert_eq!(standing("filament_notes"), Standing::Information);
    assert_eq!(standing("layer_height"), Standing::Followed(None));
}
