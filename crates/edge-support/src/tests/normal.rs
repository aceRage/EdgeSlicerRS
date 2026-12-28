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
        air: crate::air::Air::default(),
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

/// Lines of a role on a layer that cross `x`.
fn crossing(layer: &[ExtrusionPath], role: Role, x: f64) -> usize {
    (layer.iter().filter(|path| path.role == role))
        .flat_map(|path| path.points.windows(2))
        .filter(|ends| {
            let [a, b] = [unscaled(ends[0].x) - x, unscaled(ends[1].x) - x];
            a.min(b) < 0.0 && a.max(b) > 0.0
        })
        .count()
}

/// What lies dense at one height, the top of one column and the foot of
/// another, is one to the reference (`generate_support_toolpaths`,
/// `could_merge`): lines go through from one into the other.
#[test]
fn a_foot_beside_a_top_is_laid_in_one_with_it() {
    // Beside a wall a step to the left of x = 10 with a shelf far over it,
    // and to the right of it a shelf just over the step's top: at one height
    // lie the foot of what holds up the first and the top of what holds up
    // the second.
    let wall = rect(-20.0, 0.0, 30.0, 5.0);
    let left = rect(-20.0, 5.0, 10.0, 25.0);
    let right = rect(10.0, 5.0, 30.0, 25.0);
    let layers: Vec<Vec<ExPolygon>> = (0..30)
        .map(|layer| {
            let mut parts = vec![wall.clone()];
            if !(10..22).contains(&layer) {
                parts.push(left.clone());
            }
            if (13..16).contains(&layer) {
                parts.push(right.clone());
            }
            edge_clip::union_ex(&parts).unwrap()
        })
        .collect();
    let settings = SupportSettings {
        interface_bottom_layers: 2,
        // So that the dense lines run along x.
        angle: 90.0,
        ..on()
    };
    let found = supports(&layers, &settings);
    let dense = &found[11];
    let ends: Vec<f64> = (dense.iter())
        .filter(|path| path.role == Role::SupportInterface)
        .flat_map(|path| &path.points)
        .map(|p| unscaled(p.x))
        .collect();
    assert!(ends.iter().any(|x| *x < 0.0) && ends.iter().any(|x| *x > 20.0));
    let fewest = (100..400)
        .map(|x| crossing(dense, Role::SupportInterface, f64::from(x) * 0.05))
        .min();
    assert!(fewest > Some(5), "{fewest:?}");
}

/// The reference counts what of a layer is both top and bottom as bottom
/// (`detect_surfaces_type`), but for cracks: no foot stands on the lowest
/// layer of a wide flange where the next one is a little smaller, nor on
/// the part's first layer.
#[test]
fn a_foot_stands_on_no_bottom() {
    let block = |half: f64| vec![rect(-half, -half, half, half)];
    let of = |under: f64, slice: f64, over: f64| {
        area_of(&top_of(&block(slice), &block(under), &block(over), 0.42).unwrap())
    };
    // A ledge 0.2 mm wide over a wide overhang; over nothing; over an
    // overhang no wider than itself; and one too wide for a crack.
    assert_eq!(of(3.0, 10.0, 9.8), 0.0);
    let ledge = 4.0 * (10.0 * 10.0 - 9.8 * 9.8);
    assert!((of(10.0, 10.0, 9.8) - ledge).abs() < 1e-3);
    assert!((of(9.8, 10.0, 9.8) - ledge).abs() < 1e-3);
    assert_eq!(of(3.0, 10.0, 3.0), 0.0);

    // A flange on a stem under a cap, widest at its bottom: dense lines over
    // each of its layers' ledges but for the first one's.
    let mut layers = vec![block(3.0); 8];
    layers.extend([10.0, 9.6, 9.2, 8.8, 8.4].map(block));
    layers.extend(vec![block(3.0); 12]);
    layers.extend(vec![block(16.0); 3]);
    let settings = SupportSettings {
        interface_bottom_layers: 1,
        ..on()
    };
    let found = supports(&layers, &settings);
    let dense = |layer: usize| {
        let lines = &found[layer];
        lines.iter().any(|path| path.role == Role::SupportInterface)
    };
    assert!(!dense(10), "a foot on the flange's bottom");
    assert!(dense(11), "none on the ledge over it");
    // And a plate one layer high.
    let mut layers = vec![block(20.0)];
    layers.extend(vec![block(3.0); 12]);
    layers.extend(vec![block(16.0); 3]);
    let found = supports(&layers, &settings);
    assert!((0..6).all(|layer| {
        let lines = &found[layer];
        lines.iter().all(|path| path.role == Role::Support)
    }));
}

/// A small overhang counts with all that its group has gathered on any
/// layer, not with what is just under it alone, and so do the tails its
/// group goes past (`OverhangCluster`).
#[test]
fn a_group_of_overhangs_holds_together_over_its_layers() {
    let bit = |x: f64| rect(x, 0.0, x + 0.3, 0.5);
    let dropped = |layers: &[Vec<ExPolygon>], tails: &[Vec<ExPolygon>]| {
        let mut left = layers.to_vec();
        let none: Vec<&[ExPolygon]> = vec![&[]; layers.len()];
        drop_small(&mut left, &none, tails, 0.4, |_| 0).unwrap();
        left.iter().map(Vec::len).collect::<Vec<_>>()
    };
    let none = vec![Vec::new(); 4];
    // Two bits side by side, the right one going off to the right: small
    // each, and so the whole, which is never two lines deep.
    let row = [
        vec![bit(0.0), bit(1.0)],
        vec![bit(1.8)],
        vec![bit(2.6)],
        vec![bit(0.0)],
    ];
    assert_eq!(dropped(&row, &none), [0, 0, 0, 0]);
    // Beside a tail on its third layer, over the place of its first, all of
    // it stays, what comes back there on the fourth too.
    let mut tails = none.clone();
    tails[2] = vec![rect(-0.5, 0.0, 0.0, 0.5)];
    assert_eq!(dropped(&row, &tails), [2, 1, 1, 1]);
}

/// With no dense layers over the part, a foot is body, and a line's width
/// wider than what stands on it all the same.
#[test]
fn a_foot_without_dense_layers_is_body_and_as_wide() {
    let mut layers = vec![vec![rect(-25.0, -15.0, 25.0, 15.0)]; 5];
    layers.extend(vec![vec![rect(-15.0, -5.0, -5.0, 5.0)]; 25]);
    layers.extend(vec![vec![rect(-15.0, -5.0, 15.0, 5.0)]; 5]);
    let settings = SupportSettings {
        interface_bottom_layers: 0,
        snug: true,
        ..on()
    };
    let found = supports(&layers, &settings);
    let [low, high] = [6, 7].map(|layer| right(&found[layer], Role::Support));
    let line = settings.flow(0.2, false).unwrap().width;
    assert!(low > high + 0.5 * line, "{low} over {high}");
    assert!(found[6].iter().all(|path| path.role == Role::Support));
}

/// A snug support goes on down under what of the part it is closed up
/// over (`extract_support`), and its corners are smoothed.
#[test]
fn a_snug_column_is_closed_up_over_the_part_too() {
    let outline = Outline::new(&snug(), &snug().flow(0.2, false).unwrap());
    let part = vec![rect(0.0, 0.0, 1.0, 20.0)];
    let beside = [rect(-0.04, 0.0, 0.0, 20.0), rect(1.0, 0.0, 1.04, 20.0)];
    let Squared { laid, kept } = outline.even(&beside, &part, true).unwrap();
    assert!((area_of(&laid) - 1.6).abs() < 0.05, "{laid:?}");
    assert!((area_of(&kept) - 21.6).abs() < 0.05, "{kept:?}");
    // The corner between two arms is cut.
    let arms = [rect(0.0, 0.0, 10.0, 5.0), rect(0.0, 5.0, 5.0, 10.0)];
    let arms = edge_clip::union_ex(&arms).unwrap();
    let Squared { laid, .. } = outline.even(&arms, &[], true).unwrap();
    assert!(area_of(&laid) > 75.5, "{}", area_of(&laid));
}

/// A snug support's only dense layer is its contact, as it is.
#[test]
fn a_snug_supports_only_dense_layer_is_not_widened() {
    let mut layers = vec![Vec::new(); 20];
    layers.extend(vec![vec![rect(0.0, 0.0, 10.0, 10.0)]; 5]);
    layers.extend(vec![vec![rect(0.0, 0.0, 20.0, 10.0)]; 3]);
    let reach = |interface_top_layers: usize| {
        let settings = SupportSettings {
            interface_top_layers,
            ..snug()
        };
        right(&supports(&layers, &settings)[18], Role::SupportInterface)
    };
    assert!(reach(2) > 10.2, "{}", reach(2));
    assert!(reach(1) < 10.0, "{}", reach(1));
}

/// Dense layers turn by how many are under them, and what only touches the
/// contact on its layer is none of them (`generate_base_layers`).
#[test]
fn what_only_touches_a_contact_is_no_dense_layer() {
    // A leaning column whose contact covers the same squares of the grid on
    // some layers as on the next: such a layer has a contact alone, which
    // does not count, and the next one runs the same way as it. Were a
    // sliver beside every contact a dense layer, each would run across the
    // one before.
    let settings = SupportSettings {
        interface_pattern: InterfacePattern::Interlaced,
        interface_top_layers: 2,
        angle: 0.0,
        ..on()
    };
    let rises: Vec<bool> = (supports(&slope(1.0), &settings).iter())
        .filter_map(|layer| {
            let [dx, dy] = (layer.iter())
                .filter(|path| path.role == Role::SupportInterface)
                .flat_map(|path| path.points.windows(2))
                .map(|ends| [ends[1].x - ends[0].x, ends[1].y - ends[0].y])
                .max_by_key(|[dx, dy]| dx.abs().min(dy.abs()))?;
            Some((dx > 0) == (dy > 0))
        })
        .collect();
    assert!(rises.len() > 15);
    assert!(rises.windows(2).any(|pair| pair[0] == pair[1]));
    assert!(rises.windows(2).filter(|pair| pair[0] != pair[1]).count() > 12);
}

/// On the bed no body is laid in the hair between a contact and the dense
/// layer it was cut out of.
#[test]
fn nothing_is_laid_between_two_dense_areas_on_the_bed() {
    let block = |half: f64| vec![rect(-half, -half, half, half)];
    let mut layers = vec![block(4.0); 2];
    layers.push(block(8.0));
    layers.extend(vec![block(9.0); 5]);
    let settings = SupportSettings {
        interface_top_layers: 3,
        first_layer_expansion: 3.0,
        ..snug()
    };
    let bed = &supports(&layers, &settings)[0];
    assert!(right(bed, Role::SupportInterface) > 8.5);
    assert!(bed.iter().all(|path| path.role == Role::SupportInterface));
}

/// The layers with supports of a post with a wide cap on layers 10 and 11
/// and one from layer 20 on, its layers `heights` thick.
fn laid_under_caps(settings: &SupportSettings, heights: Vec<f64>) -> Vec<usize> {
    let layers: Vec<Vec<ExPolygon>> = (0..24)
        .map(|index| match index {
            10 | 11 => vec![rect(-20.0, -20.0, 20.0, 20.0)],
            20.. => vec![rect(-10.0, -10.0, 10.0, 10.0)],
            _ => vec![rect(-3.0, -3.0, 3.0, 3.0)],
        })
        .collect();
    let slices: Vec<&[ExPolygon]> = layers.iter().map(Vec::as_slice).collect();
    let annotations = Annotations {
        heights,
        ..Annotations::default()
    };
    let middle = Point2 { x: 0, y: 0 };
    let made = generate_with(
        &slices,
        middle,
        0.2,
        0.2,
        settings,
        &annotations,
        None,
        None,
    )
    .unwrap();
    (0..24)
        .filter(|layer| !made.lines[*layer].is_empty())
        .collect()
}

/// Where a part's layers vary, the gaps go by how thick the layers there are
/// (`sync_gap_with_object_layer`): 0.2 mm of air is two layers of 0.1 mm
/// under one cap and one of 0.28 mm under the other, and over the wider cap
/// that the second's support stands on.
#[test]
fn gaps_go_by_height_where_layers_vary() {
    let settings = SupportSettings {
        top_z_distance: 0.2,
        bottom_z_distance: 0.2,
        interface_bottom_layers: 2,
        ..on()
    };
    let laid = |heights| laid_under_caps(&settings, heights);
    let even: Vec<usize> = (0..9).chain(13..19).collect();
    assert_eq!(laid(vec![0.2; 24]), even);
    let mut heights = vec![0.1; 12];
    heights[0] = 0.2;
    heights.extend([0.28; 12]);
    let varied: Vec<usize> = (0..8).chain(13..19).collect();
    assert_eq!(laid(heights), varied);
    let thin = [vec![0.2], vec![0.1; 23]].concat();
    let thin_all: Vec<usize> = (0..8).chain(14..18).collect();
    assert_eq!(laid(thin), thin_all);
}

/// The distance is fitted as it is asked for, not in whole layers of
/// `layer_height` first (0.4 and 0.2 mm here, as in the reference): between
/// layers of 0.08 mm, 0.3 mm of air are four of them and 0.1 mm one.
#[test]
fn gaps_come_nearest_to_the_distance_asked_for() {
    let settings = SupportSettings {
        top_z_distance: 0.3,
        bottom_z_distance: 0.1,
        interface_bottom_layers: 2,
        ..on()
    };
    let thin = [vec![0.2], vec![0.08; 23]].concat();
    let nearest: Vec<usize> = (0..6).chain(13..16).collect();
    assert_eq!(laid_under_caps(&settings, thin), nearest);
}

/// How far apart most of a role's lines next to each other are, on each
/// layer from the first under a wide cap down: on layers of `height`, where
/// the object's `layer_height` is 0.2 mm.
fn between_lines(style: Style, role: Role, gap: f64, height: f64) -> Vec<f64> {
    let mut layers = vec![vec![rect(-3.0, -3.0, 3.0, 3.0)]; 20];
    layers.extend(vec![vec![rect(-15.0, -15.0, 15.0, 15.0)]; 3]);
    let slices: Vec<&[ExPolygon]> = layers.iter().map(Vec::as_slice).collect();
    let settings = SupportSettings {
        style,
        interface_spacing: gap,
        base_spacing: gap,
        interface_top_layers: 3,
        ..on()
    };
    let mut heights = vec![0.2];
    heights.resize(layers.len(), height);
    let annotations = Annotations {
        heights,
        ..Annotations::default()
    };
    let middle = Point2 { x: 0, y: 0 };
    let made = generate_with(
        &slices,
        middle,
        0.2,
        0.2,
        &settings,
        &annotations,
        None,
        None,
    )
    .unwrap();
    (made.lines.iter().rev())
        .filter_map(|lines| {
            // Dense lines run along y and are at one x from end to end, but
            // for a few units; those of a body the other way round.
            let turned = |at: Point2| match role {
                Role::SupportInterface => (at.x, at.y),
                _ => (at.y, at.x),
            };
            let mut across: Vec<i64> = (lines.iter())
                .filter(|line| line.role == role)
                .flat_map(|line| line.points.windows(2))
                .map(|ends| (turned(ends[0]), turned(ends[1])))
                .filter(|(a, b)| (a.0 - b.0).abs() < 100 && (a.1 - b.1).abs() > 5_000_000)
                .map(|(a, _)| a.0)
                .collect();
            across.sort_unstable();
            across.dedup_by_key(|at| *at / 1_000);
            let mut steps: Vec<i64> = across.windows(2).map(|two| two[1] - two[0]).collect();
            steps.sort_unstable();
            (steps.len() > 5).then(|| unscaled(steps[steps.len() / 2]))
        })
        .collect()
}

/// Slim, strong and hybrid trees lay their dense lines by the layer they are
/// in (TreeSupport.cpp `generate_toolpaths`, `ts_layer->height`): what is
/// asked for lies between them in a thin and in a thick layer, and nothing
/// where they are to be solid. So do normal and organic supports where they
/// are solid, on purpose unlike SupportCommon.cpp; with a gap between them
/// their lines go by `layer_height` in all, each over the one below it.
#[test]
fn dense_lines_are_spaced_by_the_layer_they_are_in() {
    let styles = [OlderTree::Slim, OlderTree::Strong, OlderTree::Hybrid].map(Style::OlderTree);
    for gap in [0.0, 0.5] {
        for height in [0.08, 0.2, 0.28] {
            let by = |height: f64| on().flow(height, false).unwrap().spacing + gap;
            let others = if gap == 0.0 { by(height) } else { by(0.2) };
            for (style, apart) in (styles.iter().map(|style| (*style, by(height))))
                .chain([(Style::Normal, others), (Style::Tree, others)])
            {
                let found = between_lines(style, Role::SupportInterface, gap, height);
                assert!(!found.is_empty(), "{style:?} {gap} {height}");
                for step in &found {
                    let off = (step - apart).abs();
                    assert!(
                        off < 0.004,
                        "{style:?} {gap} {height}: {found:?} for {apart}"
                    );
                }
            }
        }
    }
}

/// The same for the lines in a hybrid support's body, `support_spacing` apart.
#[test]
fn a_hybrid_body_is_filled_by_the_layer_it_is_in() {
    let hybrid = Style::OlderTree(OlderTree::Hybrid);
    for height in [0.08, 0.2, 0.28] {
        let apart = on().flow(height, false).unwrap().spacing + 2.5;
        let found = between_lines(hybrid, Role::Support, 2.5, height);
        assert!(found.len() > 5, "{height}: {found:?}");
        // Not the layer on the bed.
        for step in &found[..found.len() - 1] {
            assert!(
                (step - apart).abs() < 0.004,
                "{height}: {found:?} for {apart}"
            );
        }
    }
}
