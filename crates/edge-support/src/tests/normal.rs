//! Normal supports held against SupportMaterial.cpp: where each piece of
//! one ends, and in what order it is cut.

use edge_config::FloatOrPercent;

use super::*;

/// What `see` finds in a part of `layers` 0.2 mm thick, one of them the
/// gap over a support and one that under it.
fn within<T>(
    layers: &[Vec<ExPolygon>],
    settings: &SupportSettings,
    annotations: &Annotations,
    see: impl Fn(&Job<'_>) -> T,
) -> T {
    let slices: Vec<&[ExPolygon]> = layers.iter().map(Vec::as_slice).collect();
    see(&Job {
        slices: &slices,
        first_layer_height: 0.2,
        layer_height: 0.2,
        settings,
        gap_above: 1,
        gap_below: 1,
        bed: None,
        annotations,
        raft: None,
        nozzles: None,
    })
}

/// How far to the right lines of a role go.
fn right(layer: &[ExtrusionPath], role: Role) -> f64 {
    (layer.iter().filter(|path| path.role == role))
        .flat_map(|path| &path.points)
        .map(|p| unscaled(p.x))
        .fold(f64::MIN, f64::max)
}

/// The foot is a line's width wider all round than what it carries, off the
/// grid as it may be (`detect_bottom_contacts`): only the part cuts it, not
/// the column on it.
#[test]
fn a_foot_reaches_past_its_column() {
    // A shelf with a post under its left end, over a plate.
    let mut layers = vec![vec![rect(-25.0, -15.0, 25.0, 15.0)]; 5];
    layers.extend(vec![vec![rect(-15.0, -5.0, -5.0, 5.0)]; 25]);
    layers.extend(vec![vec![rect(-15.0, -5.0, 15.0, 5.0)]; 5]);
    let footed = SupportSettings {
        interface_bottom_layers: 2,
        ..on()
    };
    let found = supports(&layers, &footed);
    let [low, high] = [6, 7].map(|layer| right(&found[layer], Role::SupportInterface));
    let line = footed.flow(0.2, false).unwrap().width;
    assert!(low > high + 0.5 * line, "{low} over {high}");
}

/// What a dense layer is made from is the contact as the part cut it, so
/// that beside a wall that leans out it stays as far off all the way down
/// as at its top (`trim_support_layers_by_object`, `generate_interface_layers`).
#[test]
fn dense_layers_go_no_nearer_the_part_than_their_contact() {
    // A stem that widens by 0.25 mm a layer, too little to be held up.
    let mut layers: Vec<Vec<ExPolygon>> = (0..20)
        .map(|layer| vec![rect(-20.0, -20.0, -5.0 + 0.25 * f64::from(layer), 20.0)])
        .collect();
    layers.extend(vec![vec![rect(-20.0, -20.0, 20.0, 20.0)]; 5]);
    let found = supports(&layers, &on());
    let left = |layer: usize| {
        (found[layer]
            .iter()
            .filter(|path| path.role == Role::SupportInterface))
        .flat_map(|path| &path.points)
        .map(|p| unscaled(p.x))
        .fold(f64::MAX, f64::min)
    };
    // The contact is on layer 18, where the stem ends at -0.5 mm.
    let top = left(18);
    assert!(top > -0.5 + on().gap_beside(), "{top}");
    for layer in [16, 17] {
        assert!(left(layer) > top - 0.05, "layer {layer}: {}", left(layer));
    }
}

/// The gap beside the part is cut square at its corners, and beside a sharp
/// tail it is 0.2 mm however wide it is asked for.
#[test]
fn the_gap_is_cut_square_and_narrow_beside_a_tail() {
    let wide = SupportSettings {
        xy_distance: 0.8,
        ..on()
    };
    let layers = vec![vec![rect(-5.0, -5.0, 0.0, 0.0), rect(5.0, 5.0, 6.0, 6.0)]; 3];
    let (off, narrow) = within(&layers, &wide, &Annotations::default(), |job| {
        let tail = vec![layers[0][1].clone()];
        let tails = vec![Vec::new(), Vec::new(), tail];
        let trimming = Trimming::new(job, &tails, 3).unwrap();
        (trimming.keep_off(1).unwrap(), trimming.keep_off(2).unwrap())
    });
    // The one round the block on the left, or on the right.
    let round = |of: &[ExPolygon], right: bool| {
        let mut regions = of.iter().filter(|region| (bounds(region)[0] > 0) == right);
        regions.next().unwrap().clone()
    };
    let edge = |region: &ExPolygon| unscaled(bounds(region)[2]);
    assert_eq!(edge(&round(&off, false)), 0.8);
    assert_eq!(edge(&round(&off, true)), 6.8);
    // Square to the corner at (0, 0), not out to (0.8, 0.8).
    let corner = (round(&off, false).contour.points.iter())
        .map(|p| unscaled(p.x + p.y))
        .fold(f64::MIN, f64::max);
    assert!(corner < 1.4, "{corner}");
    assert_eq!(edge(&round(&narrow, false)), 0.8);
    assert_eq!(edge(&round(&narrow, true)), 6.2);
}

/// A post, and beside it from layer 20 a spike 2 mm wide that widens by
/// 0.1 mm a layer all round.
fn spike() -> Vec<Vec<ExPolygon>> {
    let post = rect(0.0, 0.0, 10.0, 10.0);
    let mut layers = vec![vec![post.clone()]; 20];
    for step in 0..12 {
        let half = 1.0 + 0.1 * f64::from(step);
        let spike = rect(20.0 - half, 5.0 - half, 20.0 + half, 5.0 + half);
        layers.push(vec![post.clone(), spike]);
    }
    layers
}

/// Supports made narrower are so at the start of a sharp tail too, not on
/// its way up; a blocker over the start leaves all of it.
#[test]
fn a_tails_start_is_an_overhang_like_any_other() {
    let held = |settings: &SupportSettings, blockers: Vec<Vec<ExPolygon>>| {
        let annotations = Annotations {
            blockers,
            ..Annotations::default()
        };
        within(&spike(), settings, &annotations, |job| {
            let (held, _) = overhangs(job).unwrap();
            held.iter().map(|held| area_of(held)).collect::<Vec<f64>>()
        })
    };
    let narrow = SupportSettings {
        expansion: -0.5,
        ..on()
    };
    let (plain, narrower) = (held(&on(), Vec::new()), held(&narrow, Vec::new()));
    // A hair wider than the tip all round.
    assert!((plain[20] - 2.04 * 2.04).abs() < 1e-3, "{}", plain[20]);
    assert!(
        (narrower[20] - 1.04 * 1.04).abs() < 1e-3,
        "{}",
        narrower[20]
    );
    assert_eq!(plain[21..], narrower[21..]);
    let mut blockers = vec![Vec::new(); 32];
    blockers[20] = vec![rect(15.0, 0.0, 25.0, 10.0)];
    let blocked = held(&on(), blockers);
    assert!(blocked.iter().all(|area| *area == 0.0), "{blocked:?}");
}

/// What is too small to hold up is measured by the plate's line width, not
/// by the outer wall's.
#[test]
fn a_nub_is_measured_by_the_plates_lines() {
    let mut layers = vec![vec![rect(0.0, 0.0, 10.0, 10.0)]; 10];
    layers.extend(vec![
        vec![
            rect(0.0, 0.0, 10.0, 10.0),
            rect(10.0, 4.0, 12.0, 5.0)
        ];
        3
    ]);
    let layers: Vec<Vec<ExPolygon>> = (layers.iter())
        .map(|layer| edge_clip::union_ex(layer).unwrap())
        .collect();
    let walls = |width: f64| SupportSettings {
        line_width: FloatOrPercent::Value(0.4),
        outer_wall_line_width: FloatOrPercent::Value(width),
        ..on()
    };
    for width in [0.4, 0.6] {
        let found = supports(&layers, &walls(width));
        assert!(!found.iter().all(Vec::is_empty), "{width}");
    }
}

/// On a raft of one layer a body is none within the contact layer's own
/// outline, and so does not spread out from under it.
#[test]
fn a_body_within_a_rafts_only_layer_is_none() {
    // The cap reaches 1 mm past its stem all round, the raft's contact 1.5.
    let mut layers = vec![vec![rect(-10.0, -10.0, 10.0, 10.0)]; 10];
    layers.extend(vec![vec![rect(-11.0, -11.0, 11.0, 11.0)]; 5]);
    let one = SupportSettings {
        raft_expansion: 3.0,
        first_layer_expansion: 4.0,
        remove_small_overhang: false,
        enabled: true,
        ..rafted(1)
    };
    let found = on_raft(&layers, &one);
    assert!(
        found[3..]
            .iter()
            .any(|layer| laid(layer, Role::Support) > 0.0)
    );
    assert_eq!(laid(&found[0], Role::Support), 0.0);
}

/// The loop under an overhang keeps the fill of its own contact off, and
/// not that of the dense layers beside it, which go under the next one.
#[test]
fn a_contacts_loop_leaves_the_dense_layers_beside_it() {
    // Steps 3 mm out on every layer.
    let mut layers = vec![vec![rect(-20.0, -20.0, 0.0, 20.0)]; 10];
    for step in 1..6 {
        layers.push(vec![rect(-20.0, -20.0, 3.0 * f64::from(step), 20.0)]);
    }
    // On squares small enough that the loop runs along the contact's edge.
    let solid = SupportSettings {
        interface_spacing: 0.0,
        base_spacing: 1.0,
        ..on()
    };
    let looped = SupportSettings {
        interface_loops: true,
        ..solid.clone()
    };
    let contact = SupportSettings {
        interface_top_layers: 1,
        ..solid.clone()
    };
    // Where the contact under the first step ends on layer 8.
    let ends = right(&supports(&layers, &contact)[8], Role::SupportInterface);
    let beside = |own: &SupportSettings| {
        let found = supports(&layers, own);
        laid_within(&found[8], Role::SupportInterface, ends + 0.6..ends + 0.9)
    };
    let (plain, looped) = (beside(&solid), beside(&looped));
    assert!(plain > 30.0, "{plain}");
    assert!(
        (plain - looped).abs() < 0.05 * plain,
        "{plain} and {looped}"
    );
}
