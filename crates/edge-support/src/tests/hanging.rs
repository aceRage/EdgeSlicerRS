//! What hangs over, held up or not, after the reference's
//! `test_support_overhang_highlight.cpp`.

use super::*;

/// What hangs over on each layer.
fn hanging(layers: &[Vec<ExPolygon>], settings: &SupportSettings) -> Vec<Hanging> {
    let slices: Vec<&[ExPolygon]> = layers.iter().map(Vec::as_slice).collect();
    let made = generate_with(
        &slices,
        Point2::from_mm(5.0, 5.0),
        0.2,
        0.2,
        settings,
        &Annotations::default(),
        None,
        None,
    );
    made.unwrap().hanging
}

/// In mm², held up and not.
fn areas(of: &Hanging) -> (f64, f64) {
    (area_of(&of.held), area_of(&of.loose))
}

fn near((held, loose): (f64, f64), (own_held, own_loose): (f64, f64)) -> bool {
    (held - own_held).abs() < 0.5 && (loose - own_loose).abs() < 0.5
}

#[test]
fn without_supports_all_that_hangs_over_is_loose() {
    // A 30 mm cap over a 10 mm stem, on its first layer alone.
    let layers = hanging(&mushroom(), &SupportSettings::default());
    assert_eq!(layers.len(), 15);
    for (index, layer) in layers.iter().enumerate() {
        let own = if index == 10 {
            (0.0, 800.0)
        } else {
            (0.0, 0.0)
        };
        assert!(near(areas(layer), own), "{index}: {:?}", areas(layer));
    }
    // It lies where the part does, not about its middle.
    let left = (layers[10].loose.iter().flat_map(|own| &own.contour.points))
        .map(|at| unscaled(at.x))
        .fold(f64::INFINITY, f64::min);
    assert!((left + 10.0).abs() < 0.01, "{left}");
}

#[test]
fn normal_supports_hold_up_what_they_are_made_for() {
    let layers = hanging(&mushroom(), &on());
    assert!(near(areas(&layers[10]), (800.0, 0.0)), "{layers:?}");
    // Only on the bed: a cap over the part's own foot hangs loose, 16 mm across
    // round a 4 mm column.
    let mut part = vec![vec![rect(-10.0, -10.0, 10.0, 10.0)]; 20];
    part.extend(vec![vec![rect(-2.0, -2.0, 2.0, 2.0)]; 30]);
    part.extend(vec![vec![rect(-8.0, -8.0, 8.0, 8.0)]; 10]);
    assert!(near(areas(&hanging(&part, &on())[50]), (240.0, 0.0)));
    let on_the_bed = SupportSettings {
        on_build_plate_only: true,
        ..on()
    };
    let own = areas(&hanging(&part, &on_the_bed)[50]);
    assert!(near(own, (0.0, 240.0)), "{own:?}");
}

/// Of a tree only what lies on it counts as held up, on whichever layer under
/// the gap it ends, also where another one beside it goes on higher.
#[test]
fn a_tree_holds_up_what_lies_on_it() {
    let mut layers = vec![vec![rect(0.0, 0.0, 10.0, 10.0), rect(60.0, 0.0, 70.0, 10.0)]; 60];
    layers.extend(vec![
        vec![
            rect(-10.0, -10.0, 20.0, 20.0),
            rect(60.0, 0.0, 70.0, 10.0)
        ];
        30
    ]);
    layers.extend(vec![
        vec![
            rect(-10.0, -10.0, 20.0, 20.0),
            rect(50.0, -10.0, 80.0, 20.0)
        ];
        5
    ]);
    for style in [
        Style::Tree,
        Style::OlderTree(OlderTree::Slim),
        Style::OlderTree(OlderTree::Hybrid),
    ] {
        let settings = SupportSettings { style, ..on() };
        let layers = hanging(&layers, &settings);
        for index in [60, 90] {
            let (held, loose) = areas(&layers[index]);
            // Of 800, up to the edge and not past it.
            assert!((400.0..800.5).contains(&held), "{style:?} {index}: {held}");
            assert!(held + loose > 700.0, "{style:?} {index}: {held} {loose}");
            assert!(loose < 400.0, "{style:?} {index}: {held} {loose}");
        }
        let elsewhere = (layers.iter().enumerate())
            .filter(|(index, _)| ![60, 90].contains(index))
            .map(|(_, layer)| areas(layer));
        assert!(elsewhere.into_iter().all(|own| near(own, (0.0, 0.0))));
    }
}
