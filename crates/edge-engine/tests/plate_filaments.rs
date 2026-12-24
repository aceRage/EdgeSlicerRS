//! The filaments a plate prints in, told before it is sliced
//! (`Model::filaments_printed`).

use std::path::Path;

use edge_config::Settings;
use edge_engine::{Bed, LayerRange, Model};

const U1: Bed = Bed {
    min: [0.5, 1.0],
    max: [270.5, 271.0],
};

/// Four filaments, with `more` set.
fn settings(more: &str) -> Settings {
    let more = if more.is_empty() {
        String::new()
    } else {
        format!(", {more}")
    };
    Settings::from_json(&format!(
        r##"{{"filament_colour": ["#111111", "#222222", "#333333", "#444444"],
            "filament_diameter": ["1.75", "1.75", "1.75", "1.75"]{more}}}"##
    ))
    .unwrap()
}

fn block() -> Model {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join("tests/data/support_corpus/twopart_groups.3mf");
    Model::open(&path).unwrap()
}

fn set(model: &mut Model, more: &[(&str, &str)]) {
    let object = model.objects()[0].id();
    let more: Vec<_> = more
        .iter()
        .map(|(key, value)| ((*key).to_owned(), Some((*value).to_owned())))
        .collect();
    model.set_object_settings(Some(&U1), object, &more).unwrap();
}

#[test]
fn supports_the_tower_and_the_brim_print_in_theirs_where_there_are_any() {
    let model = block();
    let plain = model.filaments_printed(Some(1), &settings(""));
    let with = |more: &str| {
        let mut all = model.filaments_printed(Some(1), &settings(more));
        all.retain(|filament| !plain.contains(filament));
        all
    };
    let last = 4;
    assert!(!plain.contains(&last) && !plain.is_empty(), "{plain:?}");
    // Named, but there are none.
    assert!(with(r#""enable_support": "0", "support_filament": "4""#).is_empty());
    assert_eq!(
        with(r#""enable_support": "1", "support_filament": "4""#),
        [4]
    );
    assert_eq!(
        with(r#""raft_layers": "2", "support_interface_filament": "4""#),
        [4]
    );
    // Fins print in the supports' own, not in the interface's.
    let fins = r#""support_fins": "auto", "support_interface_filament": "4""#;
    assert!(with(fins).is_empty());
    assert!(with(r#""enable_prime_tower": "0", "wipe_tower_filament": "4""#).is_empty());
    assert_eq!(
        with(r#""enable_prime_tower": "1", "wipe_tower_filament": "4""#),
        [4]
    );
    assert!(with(r#""brim_type": "no_brim", "brim_filament_id": "4""#).is_empty());
    assert_eq!(
        with(r#""brim_type": "outer_only", "brim_filament_id": "4""#),
        [4]
    );
}

#[test]
fn an_objects_and_a_ranges_own_settings_count() {
    let mut model = block();
    set(&mut model, &[("support_filament", "4")]);
    let printed = |model: &Model, more: &str| model.filaments_printed(Some(1), &settings(more));
    assert!(!printed(&model, "").contains(&4));
    assert!(printed(&model, r#""enable_support": "1""#).contains(&4));
    // A range that turns supports on prints them in the object's.
    let object = model.objects()[0].id();
    let range = LayerRange {
        min_z: 0.0,
        max_z: 2.0,
        settings: vec![("enable_support".into(), "1".into())],
    };
    model
        .set_height_ranges(Some(&U1), object, vec![range])
        .unwrap();
    assert!(printed(&model, "").contains(&4));
    set(
        &mut model,
        &[("support_filament", "0"), ("sparse_infill_filament", "3")],
    );
    let used = printed(&model, "");
    assert!(used.contains(&3) && !used.contains(&4), "{used:?}");
}
