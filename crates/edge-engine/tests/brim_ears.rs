//! Brim ears put on by hand: found at the corners, told apart from those
//! that touch nothing, kept with the object, and printed.

use edge_config::Settings;
use edge_engine::{Bed, BrimEar, Chosen, Model, Overrides, Unwatched};

const U1: Bed = Bed {
    min: [0.5, 1.0],
    max: [270.5, 271.0],
};

/// A 20 mm square block, its copy and the corners it stands on.
fn block() -> (Model, u64, [[f64; 2]; 4]) {
    let mut model = Model::new();
    let copy = model
        .add_primitive(Some(&U1), None, "Cube", Some(&[20.0, 20.0, 1.0]))
        .unwrap()[0];
    let (_, reach) = model.in_scene(Some(&U1), copy).unwrap();
    let [low, high] = reach.unwrap();
    let corners = [
        [low[0], low[1]],
        [high[0], low[1]],
        [high[0], high[1]],
        [low[0], high[1]],
    ];
    (model, copy, corners)
}

fn ear(at: [f64; 2], radius: f64) -> BrimEar {
    BrimEar { at, radius }
}

/// How far an ear is from a place.
fn off(ear: &BrimEar, at: [f64; 2]) -> f64 {
    (ear.at[0] - at[0]).hypot(ear.at[1] - at[1])
}

#[test]
fn ears_are_found_at_the_corners_once() {
    let (mut model, copy, corners) = block();
    let empty = model.brim_ears(Some(&U1), copy).unwrap();
    assert!(empty.ears.is_empty() && empty.apart.is_empty());
    assert!(empty.longest > 0.0 && empty.longest <= 100.0);
    // A square's corners are sharper than 125 degrees, not than 60.
    let mut auto = |angle: f64| model.auto_brim_ears(Some(&U1), copy, [angle, 1.0], 4.0);
    assert_eq!(auto(60.0).unwrap(), 0);
    assert_eq!(auto(125.0).unwrap(), 4);
    // Found again where they are already: they count once.
    assert_eq!(auto(125.0).unwrap(), 4);
    let found = model.brim_ears(Some(&U1), copy).unwrap();
    assert_eq!((found.ears.len(), found.apart.len()), (4, 0));
    for corner in corners {
        let near = found.ears.iter().filter(|ear| off(ear, corner) < 0.05);
        assert_eq!(near.count(), 1, "{corner:?} {:?}", found.ears);
    }
}

#[test]
fn an_ear_that_touches_nothing_is_told() {
    let (mut model, copy, [corner, ..]) = block();
    let left = |by: f64| [corner[0] - by, corner[1]];
    // The second hangs on the first; the third and the fourth, which touch
    // each other, on nothing.
    let ears = [
        ear(left(3.0), 4.0),
        ear(left(9.0), 3.0),
        ear(left(20.0), 3.0),
        ear(left(24.0), 3.0),
    ];
    model.set_brim_ears(Some(&U1), copy, &ears).unwrap();
    let kept = model.brim_ears(Some(&U1), copy).unwrap();
    assert_eq!(kept.apart, [2, 3]);
    for (kept, put) in kept.ears.iter().zip(&ears) {
        assert!(off(kept, put.at) < 1e-4 && kept.radius == put.radius);
    }
    let refused = |model: &mut Model, radius: f64| {
        let ears = [ear(corner, radius)];
        model.set_brim_ears(Some(&U1), copy, &ears).is_err()
    };
    assert!(refused(&mut model, 0.0) && refused(&mut model, 101.0));
    assert!(refused(&mut model, f64::NAN));
}

#[test]
fn ears_print_where_the_brim_is_painted() {
    let (mut model, copy, [corner, ..]) = block();
    let ears = [ear(corner, 5.0)];
    let printed = |model: &Model, brim: &str| {
        let over = Overrides {
            settings: Settings::from_json(&format!(r#"{{"brim_type": "{brim}"}}"#)).unwrap(),
            ..Overrides::default()
        };
        let job =
            edge_engine::prepare(model.place(None).unwrap(), &Chosen::default(), &over).unwrap();
        let sliced = edge_engine::slice(job, &Unwatched).unwrap();
        let text = sliced.gcode("2001-01-01 at 00:00:00").unwrap().text;
        String::from_utf8(text).unwrap()
    };
    assert!(!printed(&model, "painted").contains(";TYPE:Brim"));
    model.set_brim_ears(Some(&U1), copy, &ears).unwrap();
    assert!(printed(&model, "painted").contains(";TYPE:Brim"));
    assert!(!printed(&model, "no_brim").contains(";TYPE:Brim"));
}
