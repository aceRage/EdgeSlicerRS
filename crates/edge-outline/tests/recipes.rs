//! The cases of the reference's
//! tests/libslic3r/test_image_object_recipe.cpp that are about the text of
//! the project's file.

use std::sync::Arc;

use edge_outline::cutter::Braces;
use edge_outline::recipe::{self, Kind, Recipe, Settings};
use edge_outline::trace::ShapeFrom;
use serde_json::{Value, json};

fn changed() -> Settings {
    let mut s = Settings {
        kind: Kind::Clicker,
        shape_from: ShapeFrom::Brightness,
        threshold: 77,
        auto_threshold: false,
        invert: true,
        blur: 2.25,
        cutter_mirror: false,
        picture_colours: 5,
        body_filament: 2,
        level_filaments: [1, 2, 3, 4, 1, 0, 0, 0],
        ..Default::default()
    };
    s.silhouette.longest_side = 64.5;
    s.silhouette.fill_holes = false;
    s.cutter.braces = Braces::Never;
    s.box_.clearance = 0.35;
    s.clicker.switch_offset = [3.0, -2.0];
    s.clicker.keyring = true;
    s.clicker.keyring_angle = 135.0;
    s.within_limits()
}

#[test]
fn settings_come_back_as_they_were() {
    let s = changed();
    let json = s.json();
    assert_eq!(Settings::from_json(&json).unwrap(), s);
    assert!(s.box_.decoration && s.clicker.decoration && !s.silhouette.mirror);
    assert_eq!(
        Settings::from_json(&json!({})).unwrap(),
        Settings::default()
    );
}

/// Key for key what the reference writes of its defaults
/// (`settings_json`).
#[test]
fn the_text_is_the_references() {
    let text = Settings::default().json();
    let expected: Value = serde_json::from_str(
        r#"{"version":1,"type":0,"shape_from":0,"threshold":128,"auto_threshold":true,
        "invert":false,"blur":1.0,"size":80.0,"close_gaps":0.3,"min_feature":1.2,
        "fill_holes":true,"largest_only":true,"mirror":true,
        "cutter":{"blade_height":12.5,"blade_thickness":0.8,"handle_width":4.0,
        "handle_height":3.5,"sharp_edge":true,"tip_width":0.4,"tip_height":2.0,
        "taper_step":0.2,"braces":0,"brace_width":3.0,"brace_spacing":60.0},
        "box":{"height":25.0,"wall":1.6,"floor":1.2,"chamfer":0.6,"lid_thickness":2.0,
        "lid_overhang":1.5,"lip_height":4.0,"lip_thickness":1.6,"clearance":0.2,
        "decoration_depth":0.6,"decoration_margin":0.8},
        "clicker":{"body_height":11.0,"floor":1.2,"chamfer":0.6,"socket_fit":0.1,
        "stem_fit":0.05,"switch_x":0.0,"switch_y":0.0,"cap_thickness":2.0,
        "cap_overhang":1.5,"decoration_depth":0.6,"decoration_margin":0.8,
        "keyring":false,"keyring_angle":90.0},
        "picture_colors":3,"body_filament":0,"level_filaments":[0,0,0,0,0,0,0,0]}"#,
    )
    .unwrap();
    assert_eq!(text, expected);
}

#[test]
fn bad_settings_are_brought_within_limits() {
    for no_object in [json!([1, 2, 3]), json!(42), json!("text"), Value::Null] {
        assert_eq!(Settings::from_json(&no_object), None);
    }
    let defaults = Settings::default();
    let s = Settings::from_json(&json!({
        "type": 99, "size": 1e9, "blur": -4, "threshold": "dark", "invert": 1,
        "box": {"height": 0, "wall": "thick"}, "clicker": [1, 2],
        "picture_colors": 1, "body_filament": -7, "level_filaments": [300, "x", 2],
    }))
    .unwrap();
    assert_eq!(s.kind, Kind::Clicker);
    assert_eq!(s.silhouette.longest_side, 1000.0);
    assert_eq!(s.blur, 0.0);
    assert_eq!((s.threshold, s.invert), (defaults.threshold, false));
    assert_eq!(s.box_.height, 3.0);
    assert_eq!(s.box_.wall, defaults.box_.wall);
    assert_eq!(s.clicker.body_height, defaults.clicker.body_height);
    // One colour is no picture.
    assert_eq!(s.picture_colours, 0);
    assert!(!s.box_.decoration);
    assert_eq!(s.body_filament, 0);
    assert_eq!(s.level_filaments[..3], [255, 0, 2]);
}

#[test]
fn a_colour_the_fine_trace_lacks_moves_no_other() {
    let shown = [
        [2, 1, 3],
        [137, 81, 47],
        [110, 132, 169],
        [231, 88, 62],
        [240, 206, 80],
        [234, 240, 180],
    ];
    let fine = [shown[0], shown[2], shown[3], shown[4], shown[5]];
    assert_eq!(recipe::match_colours(&fine, &shown), [0, 2, 3, 4, 5]);
    assert_eq!(recipe::match_colours(&shown, &shown), [0, 1, 2, 3, 4, 5]);
    assert_eq!(
        recipe::match_colours(&[[236, 236, 176], [5, 5, 5]], &shown),
        [5, 0]
    );
    assert_eq!(recipe::match_colours(&fine, &[]), [0, 1, 2, 3, 4]);
    assert!(recipe::match_colours(&[], &shown).is_empty());
}

fn recipe_of(group: &str, index: u32, picture: Vec<u8>) -> Recipe {
    Recipe {
        group: group.to_owned(),
        index,
        name: "duck".to_owned(),
        settings: changed(),
        picture: Arc::new(picture),
    }
}

#[test]
fn the_projects_file_comes_back_as_it_was() {
    assert!(recipe::is_group(&recipe::new_group()));
    assert_ne!(recipe::new_group(), recipe::new_group());
    for bad in ["", "abc", "../../etc/passwd", "ABCDEF0123"] {
        assert!(!recipe::is_group(bad));
    }
    assert_eq!(recipe::write([]), None);
    assert_eq!(recipe::write([None, None]), None);

    // Every length the encoding pads another way.
    for long in [1, 2, 3, 1000, 1001, 1002] {
        let png: Vec<u8> = (0..long).map(|i: u32| (i * 37 + 11) as u8).collect();
        let base = recipe_of("0123456789abcdef", 0, png.clone());
        let lid = recipe_of("0123456789abcdef", 1, png);
        let other = recipe_of("fedcba9876543210", 0, Vec::new());
        let text = recipe::write([None, Some(&base), None, Some(&lid), Some(&other)]).unwrap();
        // The picture of a group once.
        assert_eq!(text.matches("\"0123456789abcdef\":").count(), 1);
        let back: Vec<_> = recipe::read(text.as_bytes()).into_iter().collect();
        assert_eq!(back, [(2, base), (4, lid), (5, other)]);
    }
}

#[test]
fn a_bad_file_is_dropped_piece_by_piece() {
    for bad in ["", "garbage", "[]", r#"{"objects": 3}"#] {
        assert!(recipe::read(bad.as_bytes()).is_empty());
    }
    let text = r#"{"version": 1,
        "images": {"0123456789abcdef": "not base64!", "aaaaaaaaaaaaaaaa": "QUJD",
                   "../evil": "QUJD", "bbbbbbbbbbbbbbbb": "QUI=QUJD"},
        "objects": [
            {"object": 1, "group": "0123456789abcdef", "index": 0, "name": "a", "settings": {"type": 1}},
            {"object": 2, "group": "aaaaaaaaaaaaaaaa", "index": 99, "name": "b", "settings": {}},
            {"object": 2, "group": "aaaaaaaaaaaaaaaa", "index": 1, "name": "twice", "settings": {}},
            {"object": 0, "group": "aaaaaaaaaaaaaaaa", "settings": {}},
            {"object": 3, "group": "../evil", "settings": {}},
            {"object": 4, "group": "aaaaaaaaaaaaaaaa", "settings": "none"},
            {"object": 5, "group": "bbbbbbbbbbbbbbbb", "name": 7, "settings": {}},
            {"object": 6, "settings": {}},
            "text", 12
        ]}"#;
    let back = recipe::read(text.as_bytes());
    assert_eq!(back.keys().copied().collect::<Vec<_>>(), [1, 2, 5]);
    // The recipe stays without its picture.
    assert!(back[&1].picture.is_empty());
    assert_eq!(back[&1].settings.kind, Kind::Box);
    assert_eq!((back[&2].index, back[&2].name.as_str()), (15, "b"));
    assert_eq!(*back[&2].picture, b"ABC");
    // Padding in the middle is no picture.
    assert!(back[&5].name.is_empty() && back[&5].picture.is_empty());
}
