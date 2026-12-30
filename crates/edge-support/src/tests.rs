use edge_config::Settings;
use edge_geom::{Point2, Polygon};

use super::*;
use crate::grid::Grid;

mod hanging;
mod normal;

fn shape(corners: &[(f64, f64)]) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: corners
                .iter()
                .map(|&(x, y)| Point2::from_mm(x, y))
                .collect(),
        },
        holes: Vec::new(),
    }
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> ExPolygon {
    shape(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
}

fn on() -> SupportSettings {
    SupportSettings {
        enabled: true,
        ..SupportSettings::default()
    }
}

fn supports(layers: &[Vec<ExPolygon>], settings: &SupportSettings) -> Vec<Vec<ExtrusionPath>> {
    let slices: Vec<&[ExPolygon]> = layers.iter().map(Vec::as_slice).collect();
    generate(&slices, Point2::from_mm(0.0, 0.0), 0.2, 0.2, settings).unwrap()
}

fn points(layer: &[ExtrusionPath]) -> impl Iterator<Item = (f64, f64)> + '_ {
    layer
        .iter()
        .flat_map(|path| &path.points)
        .map(|p| (unscaled(p.x), unscaled(p.y)))
}

/// A 10 mm stem ten layers tall under a 30 mm cap of five layers.
fn mushroom() -> Vec<Vec<ExPolygon>> {
    let mut layers = vec![vec![rect(0.0, 0.0, 10.0, 10.0)]; 10];
    layers.extend(vec![vec![rect(-10.0, -10.0, 20.0, 20.0)]; 5]);
    layers
}

/// A stem 10 mm wide under a cap 0.8 mm over the bed and a wider one 0.8 mm
/// over that.
fn two_caps() -> Vec<Vec<ExPolygon>> {
    let mut layers = vec![vec![rect(0.0, 0.0, 10.0, 10.0)]; 4];
    layers.extend(vec![vec![rect(-6.0, -6.0, 16.0, 16.0)]; 4]);
    layers.extend(vec![vec![rect(-16.0, -16.0, 26.0, 26.0)]; 4]);
    layers
}

/// A plate on a foot one layer high: with a gap of a layer asked for there is
/// no room for a support under it, so there is none. The reference, with
/// `independent_support_layer_height` off, lays one on the bed that touches
/// the plate (SupportMaterial.cpp `sync_gap_with_object_layer` stops at the
/// lowest layer, whatever the gap). A layer higher it fits.
#[test]
fn no_support_goes_where_its_gap_leaves_no_room_over_the_bed() {
    let plate = |feet: usize| -> Vec<usize> {
        let mut layers = vec![vec![rect(8.0, 8.0, 16.0, 16.0)]; feet];
        layers.extend(vec![vec![rect(0.0, 0.0, 24.0, 24.0)]; 5]);
        let found = supports(&layers, &on());
        (0..found.len())
            .filter(|&at| !found[at].is_empty())
            .collect()
    };
    assert_eq!(plate(1), [0usize; 0]);
    assert_eq!(plate(2), [0]);
}

/// A distance of less than half a layer rounds to no layers at all, and the
/// support would be welded to what it holds up: a layer is left out.
#[test]
fn a_gap_less_than_half_a_layer_is_a_layer() {
    let mut layers = vec![vec![rect(8.0, 8.0, 16.0, 16.0)]; 6];
    layers.extend(vec![vec![rect(0.0, 0.0, 24.0, 24.0)]; 3]);
    let top = |distance: f64| {
        let settings = SupportSettings {
            top_z_distance: distance,
            ..on()
        };
        let found = supports(&layers, &settings);
        found.iter().rposition(|lines| !lines.is_empty())
    };
    assert_eq!(top(0.2), Some(4));
    assert_eq!(top(0.08), Some(4));
    assert_eq!(top(0.4), Some(3));
    assert_eq!(top(0.0), Some(5));
}

/// The dense layers under a cap near the bed go down to the bed itself, as
/// far apart and as wide there as above it, and only the body beside them
/// spreads out, not over them.
#[test]
fn dense_layers_go_down_to_the_bed() {
    let found = supports(&two_caps(), &on());
    let lengths = |layer: usize, role: Role| -> f64 {
        (found[layer].iter().filter(|path| path.role == role))
            .flat_map(|path| path.points.windows(2))
            .map(|pair| {
                let (dx, dy) = (pair[1].x - pair[0].x, pair[1].y - pair[0].y);
                unscaled(dx).hypot(unscaled(dy))
            })
            .sum()
    };
    let (bed, over) = (
        lengths(0, Role::SupportInterface),
        lengths(1, Role::SupportInterface),
    );
    assert!(over > 100.0, "{over}");
    assert!((bed - over).abs() < 1e-3, "{bed} mm of it, {over} above");
    let widths = |layer: usize, role: Role| -> Vec<f64> {
        let mut widths: Vec<f64> = (found[layer].iter())
            .filter(|path| path.role == role)
            .map(|path| path.flow.width)
            .collect();
        widths.dedup();
        widths
    };
    let dense = widths(1, Role::SupportInterface);
    assert_eq!(widths(0, Role::SupportInterface), dense);
    // The body keeps off the ground of the dense lines, which it would
    // spread 2 mm over, and spreads outward.
    let edge = |layer: usize, role: Role| {
        let of = found[layer].iter().filter(|path| path.role == role);
        of.flat_map(|path| &path.points)
            .map(|at| unscaled(at.x))
            .fold(f64::MIN, f64::max)
    };
    let dense_to = edge(0, Role::SupportInterface);
    for path in found[0].iter().filter(|path| path.role == Role::Support) {
        for at in &path.points {
            let from_middle = [at.x, at.y].map(|at| (unscaled(at) - 5.0).abs());
            assert!(from_middle[0].max(from_middle[1]) > dense_to - 5.0);
        }
    }
    let spread = edge(0, Role::Support) - edge(1, Role::Support);
    assert!(spread > 1.7 && spread < 2.1, "{spread}");
}

/// A contact's loop goes round what of it is dense. Where nothing is, as
/// on a slope that is only just held up, it has none.
#[test]
fn a_contact_with_nothing_dense_has_no_loop() {
    // Out by 0.22 mm a layer, over the 0.2 mm that need no support and under
    // the 0.6 of a wall past which tops are dense. Round, as at a corner it
    // is further out.
    let round = |radius: f64| {
        let corners: Vec<(f64, f64)> = (0..180)
            .map(|at| (f64::from(at) * 2.0).to_radians())
            .map(|angle| (radius * angle.cos(), radius * angle.sin()))
            .collect();
        vec![shape(&corners)]
    };
    let mut slope = vec![round(5.0); 6];
    slope.extend((1..5).map(|step| round(5.0 + 0.22 * f64::from(step))));
    let settings = SupportSettings {
        interface_loops: true,
        threshold_angle: 44.0,
        ..on()
    };
    let found = supports(&slope, &settings);
    let roles: Vec<Role> = found.iter().flatten().map(|path| path.role).collect();
    assert!(roles.contains(&Role::Support));
    assert!(!roles.contains(&Role::SupportInterface));
}

#[test]
fn a_cap_is_held_up_with_a_gap_and_a_dense_top() {
    let found = supports(&mushroom(), &on());
    assert_eq!(found.len(), 15);
    // The cap starts on layer 10. One layer of air under it, then the
    // contact on layer 8; nothing in the cap itself.
    assert!(found[9..].iter().all(Vec::is_empty));
    // The contact and the two layers under it are dense; below is sparse.
    for (layer, role) in [
        (8, Role::SupportInterface),
        (7, Role::SupportInterface),
        (6, Role::SupportInterface),
        (5, Role::Support),
        (1, Role::Support),
        (0, Role::Support),
    ] {
        assert!(!found[layer].is_empty(), "layer {layer} has no support");
        assert!(
            found[layer].iter().all(|path| path.role == role),
            "layer {layer} is not all {role:?}"
        );
    }

    // Sparse lines run along X, 2.5 mm and a line apart; dense ones across them.
    let flow = on().flow(0.2, false).unwrap();
    let rows = |layer: usize, along_x: bool| -> Vec<f64> {
        let mut rows: Vec<f64> = found[layer]
            .iter()
            .flat_map(|path| path.points.windows(2))
            // Lines are turned to their angle in single precision, which
            // leaves a long one a unit or two off straight.
            .filter(|pair| {
                let (dx, dy) = ((pair[0].x - pair[1].x).abs(), (pair[0].y - pair[1].y).abs());
                let (along, across) = if along_x { (dx, dy) } else { (dy, dx) };
                along > 100 && across < 10
            })
            .map(|pair| unscaled(if along_x { pair[0].y } else { pair[0].x }))
            .collect();
        rows.sort_by(f64::total_cmp);
        rows.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
        rows
    };
    // Besides the rows there are stretches of the outline, which lie on it.
    let pitch = |rows: &[f64], gap: f64| {
        rows.windows(2)
            .filter(|pair| ((pair[1] - pair[0]) - (flow.spacing + gap)).abs() < 1e-3)
            .count()
    };
    let sparse = rows(3, true);
    assert!(pitch(&sparse, 2.5) > 5, "{sparse:?}");
    let dense = rows(7, false);
    assert!(pitch(&dense, 0.5) > 25, "{dense:?}");

    // Nothing comes nearer the stem than the distance set. The support is
    // squared off to its grid, so it stands a little proud of the cap's
    // footprint, by less than one square of 2.5 mm and a line.
    let square = flow.spacing + 2.5;
    for layer in &found[1..9] {
        for (x, y) in points(layer) {
            let clear = !(-0.34..10.34).contains(&x) || !(-0.34..10.34).contains(&y);
            assert!(clear, "support at {x} x {y} is against the stem");
            let within = -10.0 - square..20.0 + square;
            assert!(within.contains(&x) && within.contains(&y), "{x} x {y}");
        }
    }
    let reach = |layer: usize| {
        points(&found[layer])
            .map(|(x, _)| x)
            .fold(f64::MIN, f64::max)
    };
    assert!(
        reach(3) >= 19.5,
        "support stops at {}, short of the cap's edge",
        reach(3)
    );
    // On the bed the support spreads 2 mm more for a footing, and keeps
    // 0.2 mm from the part.
    let spread = reach(0) - reach(3);
    assert!(spread > 1.5 && spread < 2.3, "first layer spreads {spread}");
    for (x, y) in points(&found[0]) {
        assert!(!(-0.19..10.19).contains(&x) || !(-0.19..10.19).contains(&y));
    }

    assert!(
        supports(&mushroom(), &SupportSettings::default())
            .iter()
            .all(Vec::is_empty)
    );
}

#[test]
fn the_gap_and_the_dense_layers_follow_the_settings() {
    // Twice the air: two empty layers under the cap.
    let roomy = SupportSettings {
        top_z_distance: 0.4,
        ..on()
    };
    let found = supports(&mushroom(), &roomy);
    assert!(found[8].is_empty() && found[9].is_empty() && !found[7].is_empty());
    // No gap: the support comes right up under the cap.
    let tight = SupportSettings {
        top_z_distance: 0.0,
        ..on()
    };
    assert!(!supports(&mushroom(), &tight)[9].is_empty());
    // Less than half a layer of air is still a layer, not none: a support
    // that touches the part is asked for with 0 alone
    // (SupportMaterial.cpp `sync_gap_with_object_layer`).
    let little = SupportSettings {
        top_z_distance: 0.08,
        ..on()
    };
    let found = supports(&mushroom(), &little);
    assert!(found[9].is_empty() && !found[8].is_empty());
    // No dense layers: sparse all the way up.
    let plain = SupportSettings {
        interface_top_layers: 0,
        ..on()
    };
    let found = supports(&mushroom(), &plain);
    assert!(found[8].iter().all(|path| path.role == Role::Support));
    // One dense layer: only the contact.
    let one = SupportSettings {
        interface_top_layers: 1,
        ..on()
    };
    let found = supports(&mushroom(), &one);
    assert!(
        found[8]
            .iter()
            .all(|path| path.role == Role::SupportInterface)
    );
    assert!(found[7].iter().all(|path| path.role == Role::Support));
}

/// A 10 mm square that moves `step` mm along X on every one of 20 layers.
fn slope(step: f64) -> Vec<Vec<ExPolygon>> {
    (0..20)
        .map(|layer| {
            let x = f64::from(layer) * step;
            vec![rect(x, 0.0, x + 10.0, 10.0)]
        })
        .collect()
}

#[test]
fn only_what_leans_past_the_threshold_is_supported() {
    // 0.1 mm a layer rises at 63 degrees from level; 0.5 mm at 22.
    assert!(supports(&slope(0.1), &on()).iter().all(Vec::is_empty));
    let leaning = supports(&slope(0.5), &on());
    assert!(leaning.iter().filter(|layer| !layer.is_empty()).count() > 10);
    // The support stays under the lean, on the side it leans to.
    for (x, _) in points(&leaning[2]) {
        assert!(x > 10.0, "support at x {x} is under the part itself");
    }
    // A lower threshold lets it go.
    let lenient = SupportSettings {
        threshold_angle: 10.0,
        ..on()
    };
    assert!(supports(&slope(0.5), &lenient).iter().all(Vec::is_empty));
    // With no angle, half a wall resting on the layer below is enough.
    let by_overlap = SupportSettings {
        threshold_angle: 0.0,
        ..on()
    };
    assert!(supports(&slope(0.1), &by_overlap).iter().all(Vec::is_empty));
    assert!(!supports(&slope(0.5), &by_overlap).iter().all(Vec::is_empty));
}

/// The first layers are held up in any case, as many as asked for, and with
/// "(manual)" supports those alone.
#[test]
fn the_first_layers_are_held_up_as_asked() {
    // A shelf to the right on layer 40 and one to the left on layer 60.
    let mut layers = vec![vec![rect(0.0, 0.0, 10.0, 10.0)]; 40];
    layers.extend(vec![vec![rect(0.0, 0.0, 25.0, 10.0)]; 20]);
    layers.extend(vec![vec![rect(-15.0, 0.0, 25.0, 10.0)]; 5]);
    for plain in [on(), tree()] {
        let sides = |enforced_layers, auto| {
            let settings = SupportSettings {
                enforced_layers,
                auto,
                ..plain.clone()
            };
            let made = supports(&layers, &settings);
            let near = |side: fn(f64) -> bool| {
                (made.iter().flat_map(|layer| points(layer))).any(|(x, _)| side(x))
            };
            (near(|x| x < -8.0), near(|x| x > 18.0))
        };
        assert_eq!(sides(0, false), (false, false));
        // Layer 40 of 41 is the one that hangs over.
        assert_eq!(sides(40, false), (false, false));
        assert_eq!(sides(41, false), (false, true));
        assert_eq!(sides(61, false), (true, true));
        assert_eq!(sides(41, true), (true, true));
        // Nothing is set against walls that stand upright.
        let post = supports(
            &vec![vec![rect(0.0, 0.0, 10.0, 10.0)]; 20],
            &SupportSettings {
                enforced_layers: 15,
                ..plain.clone()
            },
        );
        assert!(
            post.iter().all(|layer| layer.is_empty()),
            "{:?}",
            plain.style
        );
        // Whatever the angle: 0.3 mm a layer at 34 degrees from level,
        // where nothing past 10 is held up.
        let lean = |enforced_layers| {
            let settings = SupportSettings {
                threshold_angle: 10.0,
                enforced_layers,
                ..plain.clone()
            };
            let made = supports(&slope(0.3), &settings);
            made.iter().rposition(|layer| !layer.is_empty())
        };
        assert_eq!(lean(0), None);
        if plain.style != Style::Tree {
            let top = lean(8).expect("the first layers are held up");
            assert!(top < 8, "{top}");
        }
    }
}

/// A plate five layers thick, a post on it to layer 14, and a shelf from
/// the post out over the plate. The plate is wide enough that the squares
/// the support is rounded out to all stand on it.
fn shelf() -> Vec<Vec<ExPolygon>> {
    let mut layers = vec![vec![rect(-5.0, -5.0, 35.0, 15.0)]; 5];
    layers.extend(vec![vec![rect(0.0, 0.0, 10.0, 10.0)]; 10]);
    layers.extend(vec![vec![rect(0.0, 0.0, 30.0, 10.0)]; 5]);
    layers
}

#[test]
fn a_support_standing_on_the_part_stops_short_of_it() {
    let found = supports(&shelf(), &on());
    // The shelf starts on layer 15: contact on 13, air on 14.
    assert!(found[14].is_empty() && !found[13].is_empty());
    // The plate's top is layer 4. One layer of air above it, and nothing
    // inside it.
    assert!(!found[6].is_empty(), "no support above the plate");
    let low: Vec<(usize, usize)> = (0..6)
        .map(|l| (l, found[l].len()))
        .filter(|(_, n)| *n > 0)
        .collect();
    assert!(low.is_empty(), "support in or on the plate: {low:?}");

    // Asked for, the foot of the support is dense for its first layers.
    assert!(found[6].iter().all(|path| path.role == Role::Support));
    let footed = SupportSettings {
        interface_bottom_layers: 2,
        ..on()
    };
    let found = supports(&shelf(), &footed);
    for layer in [6, 7] {
        assert!(
            found[layer]
                .iter()
                .any(|path| path.role == Role::SupportInterface),
            "layer {layer} has no dense foot"
        );
    }
    assert!(found[8].iter().all(|path| path.role == Role::Support));

    // Held to the build plate, there is nowhere for this support to stand.
    let plate_only = SupportSettings {
        on_build_plate_only: true,
        ..on()
    };
    assert!(supports(&shelf(), &plate_only).iter().all(Vec::is_empty));
    // The mushroom's cap is over the bed and is still held up.
    assert!(!supports(&mushroom(), &plate_only)[5].is_empty());
}

#[test]
fn a_nub_is_too_small_to_support_unless_asked() {
    // A stem with a nub 2 mm long and 0.6 mm wide on one side, from layer 10.
    let nub = shape(&[
        (0.0, 0.0),
        (10.0, 0.0),
        (10.0, 4.7),
        (12.0, 4.7),
        (12.0, 5.3),
        (10.0, 5.3),
        (10.0, 10.0),
        (0.0, 10.0),
    ]);
    let mut layers = vec![vec![rect(0.0, 0.0, 10.0, 10.0)]; 10];
    layers.extend(vec![vec![nub]; 3]);
    assert!(supports(&layers, &on()).iter().all(Vec::is_empty));
    let every = SupportSettings {
        remove_small_overhang: false,
        ..on()
    };
    assert!(!supports(&layers, &every).iter().all(Vec::is_empty));

    // A thin arm 8 mm long is a cantilever and is held up whatever its width.
    let arm = shape(&[
        (0.0, 0.0),
        (10.0, 0.0),
        (10.0, 4.7),
        (18.0, 4.7),
        (18.0, 5.3),
        (10.0, 5.3),
        (10.0, 10.0),
        (0.0, 10.0),
    ]);
    let mut layers = vec![vec![rect(0.0, 0.0, 10.0, 10.0)]; 10];
    layers.extend(vec![vec![arm]; 3]);
    assert!(!supports(&layers, &on()).iter().all(Vec::is_empty));
}

#[test]
fn supports_move_with_the_part() {
    let moved: Vec<Vec<ExPolygon>> = mushroom()
        .iter()
        .map(|layer| {
            layer
                .iter()
                .map(|region| ExPolygon {
                    contour: Polygon {
                        points: region
                            .contour
                            .points
                            .iter()
                            .map(|p| Point2 {
                                x: p.x + scaled(101.3),
                                y: p.y + scaled(57.7),
                            })
                            .collect(),
                    },
                    holes: Vec::new(),
                })
                .collect()
        })
        .collect();
    let here = supports(&mushroom(), &on());
    let slices: Vec<&[ExPolygon]> = moved.iter().map(Vec::as_slice).collect();
    let there = generate(&slices, Point2::from_mm(101.3, 57.7), 0.2, 0.2, &on()).unwrap();
    // The same lines, 101.3 x 57.7 mm away.
    for (a, b) in here.iter().zip(&there) {
        assert_eq!(a.len(), b.len());
        for (a, b) in a.iter().zip(b) {
            let shifted: Vec<Point2> = a
                .points
                .iter()
                .map(|p| Point2 {
                    x: p.x + scaled(101.3),
                    y: p.y + scaled(57.7),
                })
                .collect();
            assert_eq!(shifted, b.points);
        }
    }
}

#[test]
fn the_same_part_gives_the_same_supports() {
    let once = supports(&shelf(), &on());
    let again = supports(&shelf(), &on());
    assert_eq!(once.len(), again.len());
    for (a, b) in once.iter().zip(&again) {
        assert_eq!(a.len(), b.len());
        assert!(a.iter().zip(b).all(|(a, b)| a.points == b.points));
    }
}

#[test]
fn settings_are_read_and_what_is_not_done_is_said() {
    let read =
        |json: &str| SupportSettings::from_settings(&Settings::from_json(json).unwrap()).unwrap();
    assert_eq!(read("{}"), SupportSettings::default());
    let normal = read(
        r#"{"enable_support": "1", "support_type": "normal(auto)", "support_threshold_angle": "45",
            "support_on_build_plate_only": "1", "support_object_xy_distance": "0.45",
            "support_top_z_distance": "0.3", "support_base_pattern_spacing": "5",
            "support_interface_top_layers": "2", "support_interface_spacing": "0",
            "support_line_width": "0.42", "raft_first_layer_density": "80%",
            "nozzle_diameter": ["0.4", "0.4"], "support_interface_bottom_layers": "2",
            "support_bottom_interface_spacing": "0.3"}"#,
    );
    assert!(normal.enabled && normal.on_build_plate_only);
    assert_eq!((normal.threshold_angle, normal.xy_distance), (45.0, 0.45));
    assert_eq!((normal.top_z_distance, normal.base_spacing), (0.3, 5.0));
    assert_eq!(
        (normal.interface_top_layers, normal.interface_spacing),
        (2, 0.0)
    );
    assert_eq!(normal.first_layer_density, 0.8);
    assert_eq!(
        (
            normal.interface_bottom_layers,
            normal.bottom_interface_spacing
        ),
        (2, 0.3)
    );
    let same =
        read(r#"{"support_interface_bottom_layers": "-1", "support_interface_top_layers": "4"}"#);
    assert_eq!(same.interface_bottom_layers, 4);
    assert_eq!(normal.flow(0.2, false).unwrap().width, 0.42);
    assert!(normal.unsupported.is_empty(), "{:?}", normal.unsupported);
    // With no width set a support line is as wide as the nozzle, where the
    // part's are an eighth wider (Flow.cpp `auto_extrusion_width`).
    let auto = read(
        r#"{"enable_support": "1", "nozzle_diameter": ["0.4"], "line_width": "0",
            "support_line_width": "0", "initial_layer_line_width": "0"}"#,
    );
    assert_eq!(auto.flow(0.2, false).unwrap().width, 0.4);
    assert_eq!(auto.flow(0.2, true).unwrap().width, 0.4);

    assert_eq!(normal.style, Style::Normal);
    // Layers held up with supports off, and those alone.
    let enforced = read(r#"{"enable_support": "0", "enforce_support_layers": "5"}"#);
    assert!(
        enforced.unsupported.is_empty(),
        "{:?}",
        enforced.unsupported
    );
    assert!(enforced.enabled && !enforced.auto);
    assert_eq!(enforced.enforced_layers, 5);
    let off = read(r#"{"enable_support": "0", "enforce_support_layers": "0"}"#);
    assert!(!off.enabled);
    let tree = read(r#"{"enable_support": "1", "support_type": "tree(auto)", "raft_layers": "2"}"#);
    assert!(tree.enabled);
    assert_eq!((tree.style, tree.raft_layers), (Style::Tree, 2));
    assert!(tree.unsupported.is_empty(), "{:?}", tree.unsupported);
    // Bridges are left without support as asked.
    let bridging = read(
        r#"{"enable_support": "1", "support_type": "normal(auto)", "bridge_no_support": "1"}"#,
    );
    assert!(
        bridging.unsupported.is_empty(),
        "{:?}",
        bridging.unsupported
    );
    // Organic trees stand on the part's layers in the reference as well,
    // so independent support layers are not noted for them.
    let tree = read(
        r#"{"enable_support": "1", "support_type": "tree(auto)", "max_bridge_length": "0",
            "independent_support_layer_height": "1", "support_style": "tree_slim"}"#,
    );
    assert_eq!(tree.unsupported.len(), 1, "{:?}", tree.unsupported);
    assert!(tree.unsupported[0].starts_with("independent_support_layer_height"));
    assert_eq!(tree.style, Style::OlderTree(OlderTree::Slim));
    // Supports only where enforcers and paint ask are followed.
    let manual = read(r#"{"enable_support": "1", "support_type": "normal(manual)"}"#);
    assert!(manual.enabled && !manual.auto && manual.unsupported.is_empty());
    let manual = read(r#"{"enable_support": "1", "support_type": "tree(manual)"}"#);
    assert!(manual.enabled && !manual.auto && manual.style == Style::Tree);
    // A type there is no answer for is said louder.
    let odd = read(r#"{"enable_support": "1", "support_type": "lattice(auto)"}"#);
    assert!(!odd.enabled && odd.unsupported[0].contains("NO supports"));
    // Bambu Studio's old name for a tree of the hybrid style.
    let hybrid = read(r#"{"enable_support": "1", "support_type": "hybrid(auto)"}"#);
    assert_eq!(hybrid.style, Style::OlderTree(OlderTree::Hybrid));
    // With supports off nothing is noted of them.
    let off = read(r#"{"enable_support": "0", "support_type": "tree(auto)", "raft_layers": "0"}"#);
    assert!(!off.enabled && off.unsupported.is_empty());
    // A raft is laid without supports too.
    let off = read(
        r#"{"enable_support": "0", "raft_layers": "2", "raft_contact_distance": "0.15",
            "raft_expansion": "3", "independent_support_layer_height": "0"}"#,
    );
    assert!(!off.enabled && off.unsupported.is_empty());
    assert_eq!((off.raft_layers, off.raft_contact_distance), (2, 0.15));
    assert_eq!(
        (off.raft_expansion, off.independent_layer_height),
        (3.0, false)
    );
}

/// A grid of squares `cell` mm wide, lying level, and how wide its lines
/// are.
fn grid(cell: f64) -> (Grid, f64) {
    let flow = on().flow(0.2, false).unwrap();
    let settings = SupportSettings {
        base_spacing: cell - flow.spacing,
        angle: 0.0,
        ..on()
    };
    (Grid::new(&settings, &flow), flow.spacing)
}

fn area_of(found: &[ExPolygon]) -> f64 {
    found.iter().map(ExPolygon::area_mm2).sum()
}

#[test]
fn areas_are_squared_off_to_a_grid_once_and_for_all() {
    let (grid, spacing) = grid(2.0);
    let snap = |area: &[ExPolygon]| grid.square(area, &[], true).unwrap();
    // A blob from 0.5 to 3.5 reaches into two squares each way.
    let Squared { laid, kept } = snap(&[rect(0.5, 0.5, 3.5, 3.5)]);
    assert_eq!((laid.len(), kept.len()), (1, 1));
    // What goes on down lies a hair within the squares, what is filled with
    // lines half a line past them.
    let four = scaled(4.0);
    assert_eq!(bounds(&kept[0]), [3, 3, four - 3, four - 3], "{kept:?}");
    let past = -unscaled(bounds(&laid[0])[0]);
    assert!((past - spacing / 2.0).abs() < 1e-4, "{past}");
    // Squaring off what is already square changes nothing.
    assert_eq!(snap(&kept).kept, kept);
    // Blobs in separate squares stay separate; an L keeps its shape.
    let two = snap(&[rect(0.5, 0.5, 1.5, 1.5), rect(6.5, 0.5, 7.5, 1.5)]);
    assert_eq!(two.kept.len(), 2);
    let ell = shape(&[
        (0.5, 0.5),
        (5.5, 0.5),
        (5.5, 1.5),
        (1.5, 1.5),
        (1.5, 5.5),
        (0.5, 5.5),
    ]);
    let area = area_of(&snap(&[ell]).kept);
    assert!((area - 20.0).abs() < 1e-3, "{area}");
    // A square a corner only just reaches into is taken too, one it comes
    // within a hair of is not.
    let peak = |high: f64| shape(&[(0.5, 0.5), (1.5, 0.5), (1.0, high)]);
    for (high, squares) in [(1.95, 1.0), (1.9995, 1.0), (2.003, 2.0), (2.03, 2.0)] {
        let area = area_of(&snap(&[peak(high)]).kept);
        assert!((area - 4.0 * squares).abs() < 1e-3, "{high}: {area}");
    }
}

#[test]
fn a_square_is_filled_as_far_as_the_part_lets_it() {
    let (grid, _) = grid(2.0);
    // A wall two pixels thick and more through the middle of a square: what
    // is held up on one side of it does not come out on the other.
    let wall = rect(0.0, -5.0, 10.0, 5.0);
    let blob = [rect(-1.5, 0.5, -0.5, 1.5)];
    let beside = grid.square(&blob, &[rect(-0.4, -9.0, 1.4, 9.0)], true);
    let beside = beside.unwrap();
    assert!(bounds(&beside.laid[0])[2] <= scaled(-0.4), "{beside:?}");
    // Up to its edge it is, whatever pixel that falls in.
    let up_to = grid.square(&blob, &[wall], true).unwrap();
    let area = area_of(&up_to.kept);
    assert!((area - 4.0).abs() < 1e-3, "{area}");
    // A piece the part cuts off a square that nothing reaches into is none.
    let strip = rect(-1.3, -9.0, -1.1, 9.0);
    let cut = grid.square(&[rect(-0.9, 0.5, -0.5, 1.5)], &[strip], true);
    let area = area_of(&cut.unwrap().kept);
    assert!((area - 2.2).abs() < 1e-3, "{area}");
}

#[test]
fn a_gap_a_pixel_wide_is_closed() {
    // Squares no wider than about a line are pixels themselves.
    let line = on().flow(0.2, false).unwrap().spacing;
    let cell = 1.5 * line;
    let (grid, _) = grid(cell);
    let blob = |from: f64| rect((from + 0.2) * cell, 0.1, (from + 0.8) * cell, 0.2);
    let area = |blobs: &[ExPolygon], closed: bool| {
        (area_of(&grid.square(blobs, &[], closed).unwrap().kept) / (cell * cell)).round()
    };
    assert_eq!(area(&[blob(0.0), blob(2.0)], true), 3.0);
    assert_eq!(area(&[blob(0.0), blob(2.0)], false), 2.0);
    assert_eq!(area(&[blob(0.0), blob(3.0)], true), 2.0);
}

fn tree() -> SupportSettings {
    SupportSettings {
        style: Style::Tree,
        ..on()
    }
}

/// A 10 mm stem sixty layers tall under a 30 mm cap.
fn tall_mushroom() -> Vec<Vec<ExPolygon>> {
    let mut layers = vec![vec![rect(0.0, 0.0, 10.0, 10.0)]; 60];
    layers.extend(vec![vec![rect(-10.0, -10.0, 20.0, 20.0)]; 5]);
    layers
}

fn is_loop(path: &ExtrusionPath) -> bool {
    // A branch's wall: closed on the bed, and above it a loop that
    // starts from a hook inside itself, so that its two ends are no
    // further apart than the hook is long.
    let (first, last) = (path.points[0], path.points[path.points.len() - 1]);
    let apart = ((first.x - last.x) as f64).hypot((first.y - last.y) as f64) / 1e6;
    path.points.len() > 4 && apart <= 6.5 * path.flow.spacing
}

#[test]
fn a_tree_holds_up_a_cap_on_branches_that_join_into_trunks() {
    let found = supports(&tall_mushroom(), &tree());
    // The cap starts on layer 60: air on 59, then three layers of roof.
    assert!(found[59..].iter().all(Vec::is_empty));
    for layer in [58, 57, 56] {
        assert!(!found[layer].is_empty(), "no roof on layer {layer}");
        assert!(
            found[layer]
                .iter()
                .all(|path| path.role == Role::SupportInterface && !is_loop(path)),
            "layer {layer} is not all roof"
        );
    }
    // Under the roof, hollow branches all the way to the bed; a sliver of
    // one, where the stem cuts it, is too small for a hook.
    for (layer, paths) in found.iter().enumerate().take(56).skip(1) {
        assert!(!paths.is_empty(), "nothing on layer {layer}");
        assert!(
            paths
                .iter()
                .all(|path| path.role == Role::Support && (is_loop(path) || path.length_mm() < 1.0)),
            "layer {layer} is not all branches"
        );
    }
    // Many tips under the roof; fewer, thicker trunks further down.
    let (tips, middle, low) = (found[55].len(), found[30].len(), found[5].len());
    assert!(tips > 40, "{tips} tips");
    assert!(
        middle < tips && low <= middle,
        "{tips} tips, {middle}, then {low}"
    );
    let girth = |layer: usize| {
        found[layer]
            .iter()
            .map(ExtrusionPath::length_mm)
            .fold(0.0, f64::max)
    };
    assert!(
        girth(5) > 2.0 * girth(55),
        "{} then {}",
        girth(55),
        girth(5)
    );

    // Nothing comes nearer the stem than the gap beside an overhang (the
    // reference cuts branches by that, half the outer wall's width, where
    // it is less than the distance set), half a line's width out.
    for layer in &found[..56] {
        for (x, y) in points(layer) {
            let (dx, dy) = ((-x).max(x - 10.0).max(0.0), (-y).max(y - 10.0).max(0.0));
            let gap = dx.hypot(dy);
            assert!(gap > 0.39, "support at {x} x {y} is {gap} mm from the stem");
        }
    }
    // On the bed the trunks are outlined and filled in.
    assert!(found[0].iter().any(is_loop) && found[0].iter().any(|path| !is_loop(path)));
    assert!(found[0].iter().all(|path| path.role == Role::Support));
}

/// `settings` with a body filled with `pattern`.
fn filled(pattern: Pattern, settings: SupportSettings) -> SupportSettings {
    SupportSettings {
        base_pattern: pattern,
        ..settings
    }
}

/// SupportCommon.cpp `generate_support_toolpaths`: only "default" and
/// "hollow" leave an organic tree hollow; any other pattern is laid within
/// one outline.
#[test]
fn an_organic_tree_is_filled_when_a_pattern_is_named() {
    let body = |pattern| {
        let found = supports(&tall_mushroom(), &filled(pattern, tree()));
        found[1..56]
            .iter()
            .map(|layer| laid(layer, Role::Support))
            .sum::<f64>()
    };
    let hollow = body(Pattern::Default);
    assert_eq!(body(Pattern::Hollow), hollow);
    for pattern in [Pattern::Lines, Pattern::Grid, Pattern::Honeycomb] {
        let more = body(pattern) / hollow;
        assert!((1.1..2.0).contains(&more), "{pattern:?}: {more} times");
    }
    // The dense layers over it are what they were, and so is the foot.
    let (plain, lines) = (
        supports(&tall_mushroom(), &tree()),
        supports(&tall_mushroom(), &filled(Pattern::Lines, tree())),
    );
    assert_eq!(plain[0], lines[0]);
    assert_eq!(plain[56..], lines[56..]);
}

/// `angles[support_layer_id % angles.size()]`: a grid's lines turn a
/// quarter from layer to layer, plain ones never.
#[test]
fn a_grid_is_lines_that_turn_from_layer_to_layer() {
    let along = |pattern, layer: usize| {
        let found = supports(&tall_mushroom(), &filled(pattern, on()));
        let (mut x, mut y) = (0, 0);
        for pair in found[layer].iter().flat_map(|path| path.points.windows(2)) {
            x += (pair[1].x - pair[0].x).abs();
            y += (pair[1].y - pair[0].y).abs();
        }
        x > y
    };
    assert_eq!(along(Pattern::Lines, 20), along(Pattern::Lines, 21));
    assert_ne!(along(Pattern::Grid, 20), along(Pattern::Grid, 21));
    assert_eq!(along(Pattern::Grid, 20), along(Pattern::Grid, 22));
}

/// SupportCommon.cpp `generate_support_toolpaths`, `support_layer_id`: the
/// layers a grid turns by are all that a support has, the one on the bed and
/// dense ones too.
#[test]
fn a_grid_begins_to_turn_on_the_bed() {
    let along = |pattern, settings, layer: usize| {
        let found = supports(&tall_mushroom(), &filled(pattern, settings));
        let (mut x, mut y) = (0, 0);
        for pair in found[layer].iter().flat_map(|path| path.points.windows(2)) {
            x += (pair[1].x - pair[0].x).abs();
            y += (pair[1].y - pair[0].y).abs();
        }
        x > y
    };
    for settings in [on(), tree()] {
        let lines = along(Pattern::Lines, settings.clone(), 20);
        assert_eq!(along(Pattern::Grid, settings.clone(), 20), lines);
        assert_ne!(along(Pattern::Grid, settings, 21), lines);
    }
}

/// SupportCommon.cpp `can_merge_support_regions`: a foot that is not dense
/// is part of the body it is under, but laid by itself where the body and
/// what is dense have a filament each.
#[test]
fn a_foot_in_the_bodys_filament_is_laid_by_itself_beside_another() {
    let (layers, _) = cap_over_a_slope();
    let lines = |interface_filament, printed_in: &[usize]| {
        let settings = SupportSettings {
            interface_filament,
            ..on()
        };
        let annotations = Annotations {
            printed_in: printed_in.to_vec(),
            ..Annotations::default()
        };
        (annotated(&layers, &settings, &annotations).iter())
            .map(|layer| laid(layer, Role::Support))
            .sum::<f64>()
    };
    let one = lines(0, &[1]);
    assert_eq!(lines(1, &[1]), one);
    assert_eq!(lines(2, &[2]), one);
    // Lines that end at the seam between the two turn there on both sides.
    assert!(lines(2, &[1]) > one + 1.0);
    // A part in two filaments has its supports in neither for sure.
    assert!(lines(2, &[1, 2]) > one + 1.0);
}

/// Slicing.cpp `gap_object_support`: the gap over what a support stands on
/// is as many whole layers as come nearest, for every kind of support.
#[test]
fn the_gap_under_a_support_is_the_nearest_number_of_layers() {
    for style in [Style::Normal, Style::OlderTree(OlderTree::Hybrid)] {
        for (bottom_z_distance, lowest) in [(0.09, 5), (0.2, 6), (0.25, 6), (0.32, 7)] {
            let settings = SupportSettings {
                style,
                bottom_z_distance,
                ..on()
            };
            // The plate's top is layer 4.
            let found = supports(&shelf(), &settings);
            let first = found.iter().position(|layer| !layer.is_empty());
            assert_eq!(first, Some(lowest), "{style:?} {bottom_z_distance}");
        }
    }
}

/// SupportParameters.hpp `gap_xy`: the gap beside a support is no more than
/// the one above it, and never under 0.2 mm, where that one goes first.
#[test]
fn the_gap_over_a_support_can_bound_the_one_beside_it() {
    let gap = |top_z_overrides_xy, top_z_distance, xy_distance| {
        SupportSettings {
            top_z_overrides_xy,
            top_z_distance,
            xy_distance,
            ..on()
        }
        .gap_beside()
    };
    assert_eq!(gap(false, 0.25, 0.35), 0.35);
    assert_eq!(gap(true, 0.25, 0.35), 0.25);
    assert_eq!(gap(true, 0.1, 0.35), 0.2);
    assert_eq!(gap(true, 0.25, 0.15), 0.15);
    let held = |top_z_overrides_xy| {
        let own = SupportSettings {
            top_z_overrides_xy,
            top_z_distance: 0.2,
            xy_distance: 1.0,
            ..on()
        };
        laid(&supports(&tall_mushroom(), &own)[20], Role::Support)
    };
    assert!(held(true) > held(false), "{} {}", held(true), held(false));
}

/// TreeSupport.cpp `draw_circles` and `generate_toolpaths`: lightning adds
/// branches under the dense layers to a hollow body, fewer the further down.
#[test]
fn lightning_grows_in_the_older_trees_towards_what_they_hold_up() {
    let hybrid = |pattern| {
        let older = SupportSettings {
            style: Style::OlderTree(OlderTree::Hybrid),
            ..on()
        };
        let found = supports(&tall_mushroom(), &filled(pattern, older));
        (found.iter())
            .map(|layer| laid(layer, Role::Support))
            .collect::<Vec<f64>>()
    };
    let (hollow, lightning) = (hybrid(Pattern::Hollow), hybrid(Pattern::Lightning));
    let more = |layer: usize| lightning[layer] - hollow[layer];
    let top = (0..hollow.len()).rfind(|&at| hollow[at] > 0.0).unwrap();
    assert!(more(top - 1) > 50.0, "{}", more(top - 1));
    assert!(more(top - 1) > 2.0 * more(5), "{}", more(5));
}

/// What is laid as straight lines whatever is asked for is said.
#[test]
fn a_pattern_a_kind_of_support_does_not_have_is_noted() {
    let kinds = [
        ("normal(auto)", "default"),
        ("tree(auto)", "organic"),
        ("tree(auto)", "tree_slim"),
        ("tree(auto)", "tree_hybrid"),
    ];
    use Pattern::{Default, Grid, Hollow, Honeycomb, Lightning, Lines};
    // The pattern of each kind, and whether it is what was asked for.
    for (name, wanted) in [
        ("default", [(Default, true); 4]),
        ("rectilinear", [(Lines, true); 4]),
        ("honeycomb", [(Honeycomb, true); 4]),
        (
            "rectilinear-grid",
            [(Grid, true), (Grid, true), (Lines, false), (Lines, false)],
        ),
        (
            "lightning",
            [
                (Lines, false),
                (Lines, false),
                (Lightning, true),
                (Lightning, true),
            ],
        ),
        (
            "hollow",
            [
                (Lines, false),
                (Hollow, true),
                (Hollow, true),
                (Hollow, true),
            ],
        ),
    ] {
        for ((kind, style), wanted) in kinds.into_iter().zip(wanted) {
            let mut settings = edge_config::Settings::default();
            for (key, value) in [
                ("enable_support", "1"),
                ("support_type", kind),
                ("support_style", style),
                ("support_base_pattern", name),
            ] {
                settings.insert(key, edge_config::Value::One(value.to_owned()));
            }
            let read = SupportSettings::from_settings(&settings).unwrap();
            let done =
                !(read.unsupported.iter()).any(|note| note.starts_with("support_base_pattern"));
            assert_eq!((read.base_pattern, done), wanted, "{name}, {kind} {style}");
        }
    }
}

#[test]
fn a_tree_spreads_out_on_the_bed() {
    let extent = |layer: &[ExtrusionPath]| {
        points(layer).fold(
            [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
            |[a, b, c, d], (x, y)| [a.min(x), b.min(y), c.max(x), d.max(y)],
        )
    };
    let found = supports(&tall_mushroom(), &tree());
    let (bed, above) = (extent(&found[0]), extent(&found[1]));
    // The first layer reaches about the 2 mm of `raft_first_layer_expansion`
    // further out all round than the one above it.
    for (on_bed, over, outward) in [
        (bed[0], above[0], -1.0),
        (bed[1], above[1], -1.0),
        (bed[2], above[2], 1.0),
        (bed[3], above[3], 1.0),
    ] {
        let further = (on_bed - over) * outward;
        assert!((1.7..2.4).contains(&further), "{further}");
    }
    // With none asked for it reaches no further than the flare of the feet.
    let plain = SupportSettings {
        first_layer_expansion: 0.0,
        ..tree()
    };
    let found = supports(&tall_mushroom(), &plain);
    let (bed, above) = (extent(&found[0]), extent(&found[1]));
    assert!((above[0] - bed[0]).abs() < 0.5);
}

#[test]
fn a_tree_stands_on_the_part_where_it_cannot_reach_the_bed() {
    // A wide plate, a post on it and a shelf from the post, far from the
    // plate's edge.
    let mut layers = vec![vec![rect(-30.0, -30.0, 60.0, 40.0)]; 5];
    layers.extend(vec![vec![rect(0.0, 0.0, 10.0, 10.0)]; 40]);
    layers.extend(vec![vec![rect(0.0, 0.0, 30.0, 10.0)]; 5]);
    let found = supports(&layers, &tree());
    // Roof on 43 to 41 under the shelf, branches below it.
    assert!(found[44].is_empty() && !found[43].is_empty());
    assert!(found[30].iter().all(is_loop) && !found[30].is_empty());
    // The plate's top is layer 4: a layer of air, then the branches' feet.
    assert!(!found[6].is_empty(), "no branch stands on the plate");
    let low: Vec<(usize, usize)> = (0..6)
        .map(|l| (l, found[l].len()))
        .filter(|(_, n)| *n > 0)
        .collect();
    assert!(low.is_empty(), "support in or on the plate: {low:?}");
    // The branches stay under the shelf instead of making for the bed.
    for (x, y) in points(&found[10]) {
        assert!(
            (5.0..35.0).contains(&x) && (-5.0..15.0).contains(&y),
            "{x} x {y}"
        );
    }

    // Asked for, a branch's foot on the part is dense for its first
    // layers, the foot (layer 6) and the one over it.
    let footed = SupportSettings {
        interface_bottom_layers: 2,
        ..tree()
    };
    let found = supports(&layers, &footed);
    let low: Vec<usize> = (0..6).filter(|l| !found[*l].is_empty()).collect();
    assert!(low.is_empty(), "support below the foot: {low:?}");
    for layer in [6, 7] {
        assert!(!found[layer].is_empty());
        assert!(
            found[layer]
                .iter()
                .all(|path| path.role == Role::SupportInterface),
            "layer {layer} is not a dense foot"
        );
    }
    assert!(found[8].iter().any(|path| path.role == Role::Support));

    // Held to the build plate, a tree has nowhere to stand here.
    let plate_only = SupportSettings {
        on_build_plate_only: true,
        ..tree()
    };
    assert!(supports(&layers, &plate_only).iter().all(Vec::is_empty));
    // The mushroom's cap is over the bed and still gets its tree.
    assert!(!supports(&tall_mushroom(), &plate_only)[20].is_empty());
}

/// A ramp whose top climbs 15 degrees towards -x, a layer every 0.75 mm,
/// from the bed at x = 40 to 25 layers at x = 21.25, and over it a cap
/// from layer 60 held by a post at the ramp's high end.
fn cap_over_a_slope() -> (Vec<Vec<ExPolygon>>, impl Fn(usize, f64, f64) -> bool) {
    let ramp = |layer: usize| 40.0 - 0.75 * layer as f64;
    let post = (0.0, 0.0, 4.0, 4.0);
    let layers = (0..65)
        .map(|layer| {
            let mut regions = Vec::new();
            if layer < 25 {
                regions.push(rect(-10.0, -10.0, ramp(layer), 20.0));
            } else if layer < 60 {
                regions.push(rect(post.0, post.1, post.2, post.3));
            } else {
                regions.push(rect(-10.0, -10.0, 40.0, 20.0));
            }
            regions
        })
        .collect();
    let part = move |layer: usize, x: f64, y: f64| {
        (-10.0..20.0).contains(&y)
            && match layer {
                0..25 => (-10.0..ramp(layer)).contains(&x),
                25..60 => (post.0..post.2).contains(&x) && (post.1..post.3).contains(&y),
                _ => x < 40.0,
            }
    };
    (layers, part)
}

#[test]
fn a_foot_on_a_slope_keeps_the_gap_under_it_with_a_dense_foot_and_without() {
    // Every support layer is cut by its own layer's collision, which takes
    // in the part on the layers within the bottom gap under it, and the
    // foot is printed: so no foot comes nearer the part than the gap, and
    // each has some of its line at just the gap over it. The reference
    // (TreeSupport3D.cpp `organic_draw_branches`) cuts a branch carried
    // down onto a slope by the collision of the layer above, and leaves
    // its foot unprinted (SupportCommon.cpp: organic bottom contacts are
    // projection seeds), which comes to the same gap with a dense foot and
    // to none (the foot fused to the part) without one.
    let (layers, part) = cap_over_a_slope();
    for (bottom_layers, gap) in [(0, 0.2), (2, 0.2), (0, 0.4), (2, 0.4)] {
        let settings = SupportSettings {
            interface_bottom_layers: bottom_layers,
            bottom_z_distance: gap,
            ..tree()
        };
        let gap_layers = (gap / 0.2_f64).round() as usize;
        let found = supports(&layers, &settings);
        // Along every line, every 0.1 mm.
        let samples = |paths: &[ExtrusionPath]| -> Vec<(f64, f64)> {
            let mut out = Vec::new();
            for path in paths {
                for pair in path.points.windows(2) {
                    let (a, b) = (
                        (unscaled(pair[0].x), unscaled(pair[0].y)),
                        (unscaled(pair[1].x), unscaled(pair[1].y)),
                    );
                    let steps = ((b.0 - a.0).hypot(b.1 - a.1) / 0.1).ceil().max(1.0) as usize;
                    for i in 0..=steps {
                        let t = i as f64 / steps as f64;
                        out.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
                    }
                }
            }
            out
        };
        // Points binned by the millimetre, to find those near one quickly.
        let cell = |(x, y): (f64, f64)| (x.floor() as i64, y.floor() as i64);
        let near = |grid: &std::collections::HashMap<(i64, i64), Vec<(f64, f64)>>,
                    p: (f64, f64),
                    reach: f64| {
            let (cx, cy) = cell(p);
            (cx - 2..=cx + 2)
                .flat_map(|i| (cy - 2..=cy + 2).map(move |j| (i, j)))
                .any(|key| {
                    grid.get(&key).is_some_and(|points| {
                        points.iter().any(|q| (q.0 - p.0).hypot(q.1 - p.1) < reach)
                    })
                })
        };
        let mut feet = 0;
        for layer in 1..60 {
            let here = samples(&found[layer]);
            let mut below: std::collections::HashMap<(i64, i64), Vec<(f64, f64)>> =
                Default::default();
            for p in samples(&found[layer - 1]) {
                below.entry(cell(p)).or_default().push(p);
            }
            // Inside a wall on the layer below: the floor of a notch between
            // two branches that have joined lies over their body, further
            // from its wall than a millimetre, and is no foot.
            let in_body = |(x, y): (f64, f64)| {
                found[layer - 1]
                    .iter()
                    .filter(|path| is_loop(path))
                    .any(|path| {
                        let ends = path.points.iter().zip(path.points.iter().cycle().skip(1));
                        ends.filter(|&(a, b)| {
                            let (a, b) = (
                                (unscaled(a.x), unscaled(a.y)),
                                (unscaled(b.x), unscaled(b.y)),
                            );
                            (a.1 > y) != (b.1 > y)
                                && x < a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0)
                        })
                        .count()
                            % 2
                            == 1
                    })
            };
            // Lines with no support within a millimetre under them, at
            // most twice the gap and a layer over the ramp, by the layers
            // of air between them and its top (higher up, a leaning
            // branch's side is not a foot).
            let mut over: Vec<((f64, f64), usize)> = Vec::new();
            for &(x, y) in &here {
                if near(&below, (x, y), 1.0) || in_body((x, y)) {
                    continue;
                }
                if let Some(top) = (0..layer).rev().find(|&k| part(k, x, y))
                    && layer - 1 - top <= 2 * gap_layers + 1
                {
                    over.push(((x, y), layer - 1 - top));
                }
            }
            // Feet: the points over the ramp, gathered where they are
            // within 2 mm of one another.
            let mut foot = vec![usize::MAX; over.len()];
            for start in 0..over.len() {
                if foot[start] != usize::MAX {
                    continue;
                }
                foot[start] = start;
                let mut stack = vec![start];
                while let Some(i) = stack.pop() {
                    for j in 0..over.len() {
                        if foot[j] == usize::MAX
                            && (over[i].0.0 - over[j].0.0).hypot(over[i].0.1 - over[j].0.1) < 2.0
                        {
                            foot[j] = start;
                            stack.push(j);
                        }
                    }
                }
            }
            for start in 0..over.len() {
                if foot[start] != start {
                    continue;
                }
                let least = (0..over.len())
                    .filter(|&i| foot[i] == start)
                    .map(|i| over[i].1)
                    .min()
                    .unwrap();
                assert_eq!(
                    least, gap_layers,
                    "{bottom_layers} dense layers, a {gap} mm gap: a foot on layer {layer} at {:?} is {least} layers over the ramp",
                    over[start].0
                );
                feet += 1;
            }
        }
        assert!(
            feet > 0,
            "{bottom_layers} dense layers, a {gap} mm gap: no foot on the ramp"
        );
    }
}

#[test]
fn trees_are_the_same_every_time_and_move_with_the_part() {
    let once = supports(&tall_mushroom(), &tree());
    let again = supports(&tall_mushroom(), &tree());
    for (a, b) in once.iter().zip(&again) {
        assert_eq!(a.len(), b.len());
        assert!(a.iter().zip(b).all(|(a, b)| a.points == b.points));
    }
}

/// Under a step 1.5 mm wide round a post, wide tips make a ring of dense
/// lines on each of the three layers asked for. The ring's corners stay
/// square: cut off, as they were, the ring passes for an area wide enough
/// to weave, and one of its layers turns into open lines.
#[test]
fn wide_tips_beside_a_wall_make_three_dense_layers() {
    let mut layers = vec![vec![rect(0.0, 0.0, 20.0, 20.0)]; 60];
    layers.extend(vec![vec![rect(-1.5, -1.5, 21.5, 21.5)]; 5]);
    let settings = SupportSettings {
        tree_tip_diameter: 2.0,
        ..tree()
    };
    let found = supports(&layers, &settings);
    let dense: Vec<f64> = (0..60)
        .map(|layer| laid(&found[layer], Role::SupportInterface))
        .collect();
    for (layer, length) in dense.iter().enumerate() {
        let wanted = (56..59).contains(&layer);
        assert_eq!(*length > 100.0, wanted, "{layer}: {length}");
    }
}

/// A wide plate, a post on it `post` layers tall and a shelf from the post.
fn low_shelf(post: usize) -> Vec<Vec<ExPolygon>> {
    let mut layers = vec![vec![rect(-30.0, -30.0, 60.0, 40.0)]; 5];
    layers.extend(vec![vec![rect(0.0, 0.0, 10.0, 10.0)]; post]);
    layers.extend(vec![vec![rect(0.0, 0.0, 30.0, 10.0)]; 5]);
    layers
}

#[test]
fn a_roof_is_never_left_on_nothing() {
    let roofed = |layer: &[ExtrusionPath]| layer.iter().any(|path| !is_loop(path));
    // Seven layers of post: roof on 10 to 8 under the shelf on 12, and room
    // for two layers of branch between it and the air over the plate.
    // Short as they are, the branches stay, because the roof stands on them.
    let found = supports(&low_shelf(7), &tree());
    assert!(roofed(&found[10]) && roofed(&found[8]));
    for layer in [7, 6] {
        assert!(
            found[layer].iter().any(is_loop),
            "no branch on layer {layer}"
        );
    }
    assert!(found[..6].iter().all(Vec::is_empty));

    // Four layers of post: the shelf's contact on layer 7 is a roof, and
    // the layer under it is not, as the reference has it: a roof goes a
    // layer further down only where branches could go on down from under
    // it, and here layer 5 is the plate's layer of air. Tips set under the
    // roof on layer 6 find no way down, and nothing reaches the plate.
    let found = supports(&low_shelf(4), &tree());
    assert!(roofed(&found[7]));
    assert!(found[..6].iter().all(Vec::is_empty));

    // Whatever the height, every roof and branch has a roof, a branch or
    // the part's surface beneath it, at most the gap under a roof (as
    // above) away.
    for post in 2..12 {
        let layers = low_shelf(post);
        let found = supports(&layers, &tree());
        for layer in 7..found.len() {
            if found[layer].is_empty() {
                continue;
            }
            assert!(
                !found[layer - 1].is_empty() || !found[layer - 2].is_empty() || layer == 7,
                "with a post of {post} layers, layer {layer} stands on nothing"
            );
        }
    }
}

#[test]
fn how_a_supports_top_is_ironed_is_read() {
    let read = |more: &str| {
        let json = format!(r#"{{"enable_support": "1", "support_type": "normal(auto)"{more}}}"#);
        SupportSettings::from_settings(&Settings::from_json(&json).unwrap()).unwrap()
    };
    let plain = read(r#", "support_ironing": "0", "support_ironing_flow": "20%""#);
    assert_eq!(plain.ironing, None);
    // What the reference has where nothing is said (PrintConfig.cpp).
    let ironed = read(r#", "support_ironing": "1""#);
    assert!(ironed.unsupported.is_empty(), "{:?}", ironed.unsupported);
    assert_eq!(
        ironed.ironing,
        Some(SupportIroning {
            loops: false,
            flow: 0.1,
            spacing: 0.1,
            inset: 0.0,
            direction: 0.0,
        })
    );
    // The lines under the ironing leave no gap.
    assert_eq!((plain.top_gap(), ironed.top_gap()), (0.5, 0.0));
    assert_eq!(
        ironed.bottom_interface_spacing,
        plain.bottom_interface_spacing
    );
    let own = read(
        r#", "support_ironing": "1", "support_ironing_pattern": "concentric",
            "support_ironing_flow": "15%", "support_ironing_spacing": "0.01",
            "support_ironing_inset": "0.2", "support_ironing_direction": "30""#,
    );
    let own = own.ironing.unwrap();
    assert!(own.loops);
    assert_eq!((own.flow, own.spacing), (0.15, 0.05));
    assert_eq!((own.inset, own.direction), (0.2, 30.0));
    // With no plastic there is no ironing, which is said.
    let dry = read(r#", "support_ironing": "1", "support_ironing_flow": "0%""#);
    assert_eq!(dry.ironing, None);
    assert!(dry.unsupported[0].starts_with("support_ironing_flow"));
}

#[test]
fn no_gap_over_a_support_leaves_none_under_its_dense_foot() {
    let gaps = |top: &str, bottom_layers: &str| {
        let json = format!(
            r#"{{"enable_support": "1", "support_type": "normal(auto)",
                "support_top_z_distance": "{top}", "support_bottom_z_distance": "0.3",
                "support_interface_top_layers": "2",
                "support_interface_bottom_layers": "{bottom_layers}"}}"#
        );
        let read = SupportSettings::from_settings(&Settings::from_json(&json).unwrap()).unwrap();
        (read.top_z_distance, read.bottom_z_distance)
    };
    assert_eq!(gaps("0.2", "2"), (0.2, 0.3));
    assert_eq!(gaps("0", "2"), (0.0, 0.0));
    assert_eq!(gaps("0", "-1"), (0.0, 0.0));
    // A foot that is not dense keeps its gap.
    assert_eq!(gaps("0", "0"), (0.0, 0.3));
}

/// The settings with the tops of supports ironed at a tenth of a layer.
fn ironed(settings: SupportSettings) -> SupportSettings {
    SupportSettings {
        ironing: Some(SupportIroning {
            loops: false,
            flow: 0.1,
            spacing: 0.1,
            inset: 0.0,
            direction: 0.0,
        }),
        ..settings
    }
}

#[test]
fn only_the_top_of_a_support_is_ironed_and_all_of_it() {
    // A post through the middle of a cap of 60 mm square.
    let layers = post_and_cap();
    for settings in [on(), snug(), tree(), older("tree_hybrid")] {
        for loops in [false, true] {
            let mut settings = ironed(settings.clone());
            if let Some(ironing) = &mut settings.ironing {
                ironing.loops = loops;
            }
            let found = supports(&layers, &settings);
            let laid_in = |role: Role| -> Vec<f64> {
                (found.iter())
                    .map(|layer| {
                        (layer.iter().filter(|line| line.role == role))
                            .map(length)
                            .sum()
                    })
                    .collect()
            };
            let (dense, ironing) = (
                laid_in(Role::SupportInterface),
                laid_in(Role::SupportIroning),
            );
            let top = dense.iter().rposition(|laid| *laid > 1.0).unwrap();
            let name = format!("{:?} {loops}", settings.style);
            for (layer, laid) in ironing.iter().enumerate() {
                assert_eq!(*laid > 0.0, layer == top, "{name} {layer} {ironing:?}");
            }
            // Lines a tenth of a millimetre apart over what lines of a
            // line's own spacing fill below them.
            let flow = settings.flow(0.2, false).unwrap();
            let (under, over) = (dense[top] * flow.spacing, ironing[top] * 0.1);
            assert!((over / under - 1.0).abs() < 0.1, "{name} {over} {under}");
            // Last of its layer, as wide as the lines and a tenth as high.
            let first = (found[top].iter())
                .position(|line| line.role == Role::SupportIroning)
                .unwrap();
            for line in &found[top][first..] {
                assert_eq!(line.role, Role::SupportIroning);
                assert!((line.flow.height - 0.02).abs() < 1e-9);
                assert!((line.flow.width - flow.width).abs() < 1e-9);
            }
        }
    }
}

#[test]
fn what_lies_under_more_support_is_not_ironed() {
    // Two shelves off one post, the lower on the left, the higher going
    // out over it: the support of the higher stands beside the lower's.
    let post = rect(0.0, -10.0, 10.0, 10.0);
    let layers: Vec<Vec<ExPolygon>> = (0..45)
        .map(|layer| {
            vec![match layer {
                20..25 => rect(-20.0, -10.0, 10.0, 10.0),
                40..45 => rect(0.0, -10.0, 30.0, 10.0),
                _ => post.clone(),
            }]
        })
        .collect();
    for settings in [on(), tree()] {
        let found = supports(&layers, &ironed(settings.clone()));
        let on_side = |low: f64, high: f64| -> Vec<usize> {
            (found.iter().enumerate())
                .filter(|(_, layer)| {
                    (layer
                        .iter()
                        .filter(|line| line.role == Role::SupportIroning))
                    .any(|line| {
                        let x = unscaled(line.points[0].x);
                        x > low && x < high
                    })
                })
                .map(|(layer, _)| layer)
                .collect()
        };
        assert_eq!(on_side(-30.0, 5.0), [18], "{:?}", settings.style);
        assert_eq!(on_side(5.0, 40.0), [38], "{:?}", settings.style);
    }
}

#[test]
fn a_part_has_a_pattern_and_ironing_of_its_own() {
    let bends = |found: &[Vec<ExtrusionPath>], low: f64, high: f64| -> bool {
        // Loops come back to where they began.
        (found.iter().flatten())
            .filter(|line| line.role == Role::SupportInterface)
            .filter(|line| {
                line.points.iter().all(|point| {
                    let x = unscaled(point.x);
                    x >= low && x <= high
                })
            })
            .any(is_loop)
    };
    let irons = |found: &[Vec<ExtrusionPath>]| -> [f64; 2] {
        let mut sides = [0.0, 0.0];
        for line in found.iter().flatten() {
            if line.role == Role::SupportIroning {
                sides[usize::from(unscaled(line.points[0].x) > 0.0)] += length(line);
            }
        }
        sides
    };
    for object in [on(), tree(), older("tree_hybrid")] {
        let object = SupportSettings {
            interface_loops: false,
            interface_filament: 3,
            ..object
        };
        let own = ironed(SupportSettings {
            interface_pattern: InterfacePattern::Concentric,
            interface_filament: 2,
            ..object.clone()
        });
        let name = format!("{:?}", object.style);
        let found = halved(&object, own.clone());
        assert!(bends(&found, 0.5, 40.0), "{name}");
        assert!(!bends(&found, -40.0, -0.5), "{name}");
        let [left, right] = irons(&found);
        assert!(
            left < 0.02 * right && right > 100.0,
            "{name} {left} {right}"
        );
        // In the filament of the part's dense layers.
        assert!(
            (found.iter().flatten())
                .all(|line| line.role != Role::SupportIroning || line.part == 2)
        );
        // The other way round, the object's but for the part's.
        let found = halved(
            &SupportSettings {
                interface_filament: 3,
                ..own
            },
            object.clone(),
        );
        assert!(!bends(&found, 0.5, 40.0), "{name}");
        assert!(bends(&found, -40.0, -0.5), "{name}");
        let [left, right] = irons(&found);
        assert!(right < 0.02 * left && left > 100.0, "{name} {left} {right}");
    }
}

#[test]
fn interlaced_dense_lines_cross_on_each_layer() {
    let layers = post_and_cap();
    for settings in [on(), tree(), older("tree_hybrid")] {
        let settings = SupportSettings {
            interface_pattern: InterfacePattern::Interlaced,
            interface_top_layers: 3,
            interface_bottom_layers: 0,
            ..settings
        };
        let found = supports(&layers, &settings);
        // The way most of a layer's dense lines run, in degrees.
        let ways: Vec<i64> = (found.iter())
            .filter_map(|layer| {
                let mut by = std::collections::BTreeMap::new();
                for line in layer
                    .iter()
                    .filter(|line| line.role == Role::SupportInterface)
                {
                    for ends in line.points.windows(2) {
                        let (x, y) = (ends[1].x - ends[0].x, ends[1].y - ends[0].y);
                        let way = (y as f64).atan2(x as f64).to_degrees().rem_euclid(180.0);
                        *by.entry(way.round() as i64 % 180).or_insert(0.0) +=
                            (x as f64).hypot(y as f64);
                    }
                }
                let most = by.into_iter().max_by(|a, b| f64::total_cmp(&a.1, &b.1))?;
                Some(most.0)
            })
            .collect();
        assert_eq!(ways.len(), 3, "{:?} {ways:?}", settings.style);
        assert!(ways.iter().all(|way| [45, 135].contains(way)), "{ways:?}");
        assert!(ways[0] != ways[1] && ways[0] == ways[2], "{ways:?}");
    }
}

/// What `generate_with` lays with blockers and enforcers on some layers.
fn annotated(
    layers: &[Vec<ExPolygon>],
    settings: &SupportSettings,
    annotations: &Annotations,
) -> Vec<Vec<ExtrusionPath>> {
    let slices: Vec<&[ExPolygon]> = layers.iter().map(Vec::as_slice).collect();
    generate_with(
        &slices,
        Point2::from_mm(0.0, 0.0),
        0.2,
        0.2,
        settings,
        annotations,
        None,
        None,
    )
    .unwrap()
    .lines
}

#[test]
fn a_blocker_keeps_supports_off_what_it_covers() {
    for settings in [on(), tree()] {
        let free = annotated(&mushroom(), &settings, &Annotations::default());
        let left_of = |found: &[Vec<ExtrusionPath>]| {
            found
                .iter()
                .flat_map(|layer| points(layer))
                .filter(|(x, _)| *x < -6.0)
                .count()
        };
        assert!(left_of(&free) > 0);
        // A blocker over the cap's left part, on the cap's first layer
        // and the stem's beneath: x below -1 mm.
        let blocker = vec![rect(-12.0, -12.0, -1.0, 22.0)];
        let mut blockers = vec![Vec::new(); 15];
        for layer in &mut blockers[8..=10] {
            layer.clone_from(&blocker);
        }
        let blocked = annotated(
            &mushroom(),
            &settings,
            &Annotations {
                blocking_volumes: blockers.clone(),
                blockers,
                ..Annotations::default()
            },
        );
        // Squared off to the grid, a support may reach a cell past the
        // blocker's edge, but no further.
        assert_eq!(left_of(&blocked), 0, "{:?}", settings.style);
        // The right of the cap is still held up.
        assert!(
            blocked
                .iter()
                .any(|layer| points(layer).any(|(x, _)| x > 12.0))
        );
    }
}

#[test]
fn an_enforcer_holds_up_what_needs_no_support() {
    // A block whose right side leans out a little on every layer, too
    // little to need support.
    let layers: Vec<Vec<ExPolygon>> = (0..20)
        .map(|layer| vec![rect(0.0, 0.0, 10.0 + 0.05 * f64::from(layer), 10.0)])
        .collect();
    for settings in [on(), tree()] {
        assert!(
            annotated(&layers, &settings, &Annotations::default())
                .iter()
                .all(Vec::is_empty)
        );
        let enforcers = vec![vec![rect(8.0, -1.0, 20.0, 11.0)]; 20];
        let enforced = Annotations {
            enforcers,
            ..Annotations::default()
        };
        let found = annotated(&layers, &settings, &enforced);
        assert!(
            found.iter().any(|layer| !layer.is_empty()),
            "{:?}",
            settings.style
        );
        // And with supports only where asked, only there.
        let manual = SupportSettings {
            auto: false,
            ..settings.clone()
        };
        assert!(
            annotated(&mushroom(), &manual, &Annotations::default())
                .iter()
                .all(Vec::is_empty)
        );
        assert!(
            annotated(&layers, &manual, &enforced)
                .iter()
                .any(|layer| !layer.is_empty())
        );
    }
}

/// With `support_interface_loop_pattern` the mushroom's contact gets its
/// loop (round the stem and under the cap's edge) and less fill; without
/// it, none.
#[test]
fn the_contact_loop_is_laid_only_when_asked() {
    let plain = supports(&mushroom(), &on());
    let looped = supports(
        &mushroom(),
        &SupportSettings {
            interface_loops: true,
            ..on()
        },
    );
    let length = |layer: &[ExtrusionPath]| -> f64 {
        layer
            .iter()
            .filter(|path| path.role == Role::SupportInterface)
            .flat_map(|path| path.points.windows(2))
            .map(|pair| unscaled(pair[1].x - pair[0].x).hypot(unscaled(pair[1].y - pair[0].y)))
            .sum()
    };
    assert_ne!(plain[8], looped[8]);
    assert!(length(&looped[8]) > 0.0 && length(&plain[8]) > 0.0);
    // Only the contact layer changes.
    for layer in (0..15).filter(|layer| *layer != 8) {
        assert_eq!(plain[layer], looped[layer], "layer {layer}");
    }
}

#[test]
fn a_support_grown_sideways_stays_on_its_side_of_a_thin_wall() {
    // A shelf on the left of a 0.4 mm wall: 3 mm of expansion would reach
    // 2.6 mm past the wall, where nothing hangs.
    let lower = [rect(0.0, 0.0, 0.4, 20.0)];
    let grown = expand_inside_walls(vec![rect(-5.0, 5.0, 0.0, 15.0)], scaled(3.0), &lower).unwrap();
    let across = grown
        .iter()
        .flat_map(|region| &region.contour.points)
        .map(|p| unscaled(p.x))
        .fold(f64::MIN, f64::max);
    assert!(across <= 1e-6, "{across}");
    let back = grown
        .iter()
        .flat_map(|region| &region.contour.points)
        .map(|p| unscaled(p.x))
        .fold(f64::MAX, f64::min);
    assert!((back + 8.0).abs() < 1e-3, "{back}");
}

#[test]
fn an_enforcer_over_the_part_is_left_out_on_the_build_plate_only() {
    // A cap over a foot of the same width: everything under it is over
    // the part.
    let mut layers = vec![vec![rect(-10.0, -10.0, 20.0, 20.0)]; 3];
    layers.extend(vec![vec![rect(0.0, 0.0, 10.0, 10.0)]; 10]);
    layers.extend(vec![vec![rect(-10.0, -10.0, 20.0, 20.0)]; 3]);
    let slices: Vec<&[ExPolygon]> = layers.iter().map(Vec::as_slice).collect();
    let mut enforcers = vec![Vec::new(); layers.len()];
    enforcers[13] = vec![rect(-10.0, -10.0, 20.0, 20.0)];
    let annotations = Annotations {
        enforcers,
        ..Annotations::default()
    };
    let laid = |on_build_plate_only: bool| {
        let settings = SupportSettings {
            auto: false,
            on_build_plate_only,
            ..on()
        };
        generate_with(
            &slices,
            Point2::from_mm(5.0, 5.0),
            0.2,
            0.2,
            &settings,
            &annotations,
            None,
            None,
        )
        .unwrap()
        .lines
        .iter()
        .map(Vec::len)
        .sum::<usize>()
    };
    assert!(laid(false) > 0);
    assert_eq!(laid(true), 0);
}

/// Settings with a raft of `layers` layers.
fn rafted(layers: usize) -> SupportSettings {
    SupportSettings {
        raft_layers: layers,
        independent_layer_height: false,
        ..SupportSettings::default()
    }
}

fn plan(settings: &SupportSettings) -> Raft {
    Raft::plan(settings, 0.2, 0.25, 0.32, f64::INFINITY).unwrap()
}

fn on_raft(layers: &[Vec<ExPolygon>], settings: &SupportSettings) -> Vec<Vec<ExtrusionPath>> {
    let slices: Vec<&[ExPolygon]> = layers.iter().map(Vec::as_slice).collect();
    generate_with(
        &slices,
        Point2::from_mm(0.0, 0.0),
        0.25,
        0.2,
        settings,
        &Annotations::default(),
        Some(&plan(settings)),
        None,
    )
    .unwrap()
    .lines
}

/// How much line of a role a layer has, in mm.
fn laid(layer: &[ExtrusionPath], role: Role) -> f64 {
    (layer.iter().filter(|path| path.role == role))
        .flat_map(|path| path.points.windows(2))
        .map(|pair| unscaled(pair[1].x - pair[0].x).hypot(unscaled(pair[1].y - pair[0].y)))
        .sum()
}

/// The heights the reference's G-code has for the same settings: a first
/// layer of 0.25 mm, layers of 0.3 (three quarters of the nozzle), and the
/// part's first layer ending at 1.25 on three layers of raft.
#[test]
fn a_raft_is_as_high_as_the_reference_makes_it() {
    let close = |found: &[f64], wanted: &[f64]| {
        assert_eq!(found.len(), wanted.len(), "{found:?}");
        for (a, b) in found.iter().zip(wanted) {
            assert!((a - b).abs() < 1e-9, "{found:?}, not {wanted:?}");
        }
    };
    assert!(Raft::plan(&rafted(0), 0.2, 0.25, 0.32, f64::INFINITY).is_none());
    let three = plan(&rafted(3));
    // A gap of 0.1 mm is half a layer, which makes one whole layer.
    close(&three.tops(), &[0.25, 0.55, 0.85, 1.05]);
    assert_eq!((three.layers.len(), three.count()), (3, 4));
    close(&plan(&rafted(1)).tops(), &[0.25, 0.45]);
    // Kept as it is where support layers may have heights of their own.
    let mut own = rafted(2);
    own.independent_layer_height = true;
    close(&plan(&own).tops(), &[0.25, 0.55, 0.65]);
    // None over a support that touches what it holds up.
    own.top_z_distance = 0.0;
    close(&plan(&own).tops(), &[0.25, 0.55]);
    // One too thick for a layer is split evenly.
    own.top_z_distance = 0.2;
    own.raft_contact_distance = 0.5;
    close(&plan(&own).tops(), &[0.25, 0.55, 0.8, 1.05]);
    // Thick layers stay thick in the raft.
    let thick = Raft::plan(&rafted(2), 0.32, 0.25, 0.32, f64::INFINITY).unwrap();
    close(&thick.layers, &[0.25, 0.32]);
}

/// Each dense layer crosses the one under it, and the first of the part
/// crosses the contact layer (SupportParameters.hpp `raft_angle_*`).
#[test]
fn dense_layers_of_a_raft_cross_each_other() {
    let of = |layers: usize| {
        let raft = plan(&rafted(layers));
        let first = layers - layers.div_ceil(2);
        (raft.turns(&[])[first..].iter())
            .map(|&turn| raft.dense_angle(turn, 0.0).rem_euclid(180.0))
            .collect::<Vec<f64>>()
    };
    assert_eq!(of(1), [135.0]);
    assert_eq!(of(2), [135.0]);
    assert_eq!(of(3), [45.0, 135.0]);
    // Two dense layers of four, three of five.
    assert_eq!(of(4), [45.0, 135.0]);
    assert_eq!(of(5), [135.0, 45.0, 135.0]);
}

#[test]
fn a_raft_is_wide_and_solid_at_the_bed_and_dense_at_the_top() {
    let cube = vec![vec![rect(-10.0, -10.0, 10.0, 10.0)]; 10];
    let rafted = |layers| SupportSettings {
        style: Style::Tree,
        ..rafted(layers)
    };
    let found = on_raft(&cube, &rafted(3));
    // Three layers of raft, the gap, and the part's ten, bare.
    assert_eq!(found.len(), 14);
    assert!(found[3..].iter().all(Vec::is_empty));
    let reach = |layer: usize| {
        points(&found[layer])
            .map(|(x, y)| x.abs().max(y.abs()))
            .fold(0.0, f64::max)
    };
    // The part and 1.5 mm; half a millimetre more under it; and 2 mm in
    // all beyond the contact layer on the bed. Lines end half a width in.
    for (layer, edge) in [(0, 13.5), (1, 12.0), (2, 11.5)] {
        assert!(
            reach(layer) < edge && reach(layer) > edge - 0.35,
            "layer {layer} reaches {}",
            reach(layer)
        );
    }
    let all = |layer: usize, role| (found[layer].iter()).all(|path| path.role == role);
    assert!(all(0, Role::Support) && all(1, Role::SupportInterface));
    assert!(all(2, Role::SupportInterface));
    // Lines at the densities set: 90% on the bed, and 0.5 mm apart.
    let line = |area: f64, spacing: f64| area / spacing;
    let first = rafted(3).flow(0.25, true).unwrap().spacing / 0.9;
    let dense = rafted(3).flow(0.3, false).unwrap().spacing + 0.5;
    for (layer, role, wanted) in [
        (0, Role::Support, line(27.0 * 27.0, first)),
        (1, Role::SupportInterface, line(24.0 * 24.0, dense)),
        (2, Role::SupportInterface, line(23.0 * 23.0, dense)),
    ] {
        let found = laid(&found[layer], role);
        assert!(
            (found / wanted - 1.0).abs() < 0.1,
            "layer {layer}: {found} mm, about {wanted} wanted"
        );
    }
    // One layer of raft is the contact layer alone.
    let one = on_raft(&cube, &rafted(1));
    assert_eq!(one.len(), 12);
    assert!((one[0].iter()).all(|path| path.role == Role::SupportInterface));
    assert!(one[1..].iter().all(Vec::is_empty));
    // Four have a base layer over the first, as open as a support's body.
    let four = on_raft(&cube, &rafted(4));
    assert!((four[1].iter()).all(|path| path.role == Role::Support));
    assert!(laid(&four[1], Role::Support) < 0.5 * laid(&four[2], Role::SupportInterface));
    // With normal supports it is squared off to their grid: five squares
    // each way hold the part and its 1.5 mm.
    let normal = SupportSettings {
        style: Style::Normal,
        ..rafted(3)
    };
    let cell = normal.flow(0.2, false).unwrap().spacing + normal.base_spacing;
    let edge = (11.5 / cell).ceil() * cell;
    assert!(edge > 11.9, "{edge}");
    let widest = points(&on_raft(&cube, &normal)[2])
        .map(|(x, y)| x.abs().max(y.abs()))
        .fold(0.0, f64::max);
    assert!((widest - edge).abs() < 0.1, "{widest}, not {edge}");
}

#[test]
fn supports_stand_on_a_raft_and_trees_go_through_it() {
    // The mushroom about the origin: a stem 10 mm wide under a cap of 30.
    let mut layers = vec![vec![rect(-5.0, -5.0, 5.0, 5.0)]; 30];
    layers.extend(vec![vec![rect(-15.0, -15.0, 15.0, 15.0)]; 5]);
    for style in [Style::Normal, Style::Tree] {
        let settings = SupportSettings {
            enabled: true,
            style,
            ..rafted(3)
        };
        let found = on_raft(&layers, &settings);
        assert_eq!(found.len(), 39);
        // From the bed to the contact under the cap, one layer of air
        // below it, nothing is missing, the gap over the raft included.
        for (layer, paths) in found.iter().enumerate() {
            let under = layer < 4 + 30 - 1;
            assert_eq!(!paths.is_empty(), under, "{style:?}, layer {layer}");
        }
        // The first layer reaches out under the supports; the contact
        // layer is dense under the stem and open beside it.
        assert!(points(&found[0]).any(|(x, _)| x.abs() > 12.0));
        assert!(laid(&found[2], Role::SupportInterface) > 0.0);
        assert!(laid(&found[2], Role::Support) > 0.0);
        let own = |(x, y): (f64, f64)| x.abs() < 6.0 && y.abs() < 6.0;
        let body = found[2].iter().filter(|path| path.role == Role::Support);
        for path in body {
            assert!(!points(std::slice::from_ref(path)).any(own), "{style:?}");
        }
        // Supports beside the part keep off it on its own first layer.
        assert!(!points(&found[4]).any(|(x, y)| x.abs() < 5.3 && y.abs() < 5.3));
        // The same supports as without the raft, but for where it is.
        let bare = SupportSettings {
            raft_layers: 0,
            ..settings.clone()
        };
        let without = supports(&layers, &bare);
        if style == Style::Normal {
            assert_eq!(found[14..], without[10..]);
        }
    }
}

/// The reference reads `support_type` for a raft whether supports are on
/// or not: the same cube's contact layer is squared off to the grid with
/// "normal(auto)" and not with "tree(auto)".
#[test]
fn a_raft_alone_is_laid_as_its_kind_of_supports_would_lay_it() {
    let read =
        |json: &str| SupportSettings::from_settings(&Settings::from_json(json).unwrap()).unwrap();
    let tree = read(r#"{"enable_support": "0", "raft_layers": "2", "support_type": "tree(auto)"}"#);
    assert!(!tree.enabled);
    assert_eq!(tree.style, Style::Tree);
    let normal =
        read(r#"{"enable_support": "0", "raft_layers": "2", "support_type": "normal(auto)"}"#);
    assert_eq!(normal.style, Style::Normal);
}

/// Whether a line goes round and stops a little short of its start, as a
/// body's outline does.
fn all_round(path: &ExtrusionPath) -> bool {
    let (first, last) = (path.points[0], path.points[path.points.len() - 1]);
    let gap = unscaled(first.x - last.x).hypot(unscaled(first.y - last.y));
    path.points.len() > 3 && (gap / path.flow.spacing - 0.15).abs() < 1e-3
}

/// On the bed an island's outline goes down before its fill, which holds on
/// to it, and all of it before another's, whatever kind of support it is
/// (SupportCommon.cpp `fill_expolygons_with_sheath_generate_paths`,
/// `no_sort`); the older trees' bodies are laid so on every layer.
#[test]
fn an_outline_on_the_bed_goes_down_before_what_is_in_it() {
    let layers = post_and_cap();
    let solid = |own: SupportSettings| SupportSettings {
        first_layer_density: 1.0,
        ..own
    };
    for (own, higher) in [
        (solid(on()), false),
        // A branch's two walls are laid from the inside out.
        (solid(older("tree_organic")), true),
        (solid(filled(Pattern::Lines, older("tree_hybrid"))), true),
    ] {
        let found = supports(&layers, &own);
        let runs = |layer: usize| -> Vec<Vec<&ExtrusionPath>> {
            let mut runs: Vec<Vec<&ExtrusionPath>> = Vec::new();
            for line in (found[layer].iter()).filter(|line| line.role == Role::Support) {
                match runs.last_mut().filter(|_| line.in_turn) {
                    Some(run) => run.push(line),
                    None => runs.push(vec![line]),
                }
            }
            runs
        };
        let bed = runs(0);
        assert!(!bed.is_empty() && bed.len() < found[0].len(), "{bed:?}");
        for run in &bed {
            assert!(run.len() > 1 && all_round(run[0]) && !all_round(run[run.len() - 1]));
        }
        assert_eq!(runs(10).iter().any(|run| run.len() > 1), higher);
    }
}

/// The open layers of a raft are outlined under organic trees, which the
/// kind of supports is where nothing else is said, and only lines under
/// normal ones: `with_sheath`, set in TreeSupport3D.cpp whatever
/// `tree_support_wall_count` says.
#[test]
fn a_trees_raft_has_its_open_layers_outlined() {
    let cube = vec![vec![rect(-10.0, -10.0, 10.0, 10.0)]; 10];
    let outlines = |style: Style| {
        let raft = on_raft(&cube, &SupportSettings { style, ..rafted(4) });
        assert!(raft[1].iter().all(|path| path.role == Role::Support));
        // One round the part and its 1.5 mm is 92 mm long, and a line's
        // width less.
        (raft[1].iter())
            .filter(|path| {
                let (first, last) = (path.points[0], path.points[path.points.len() - 1]);
                let gap = unscaled(first.x - last.x).hypot(unscaled(first.y - last.y));
                gap < 0.2 && laid(std::slice::from_ref(path), Role::Support) > 85.0
            })
            .count()
    };
    assert_eq!(outlines(Style::Tree), 1);
    assert_eq!(outlines(Style::Normal), 0);
}

/// `tree_support_wall_count` edges normal supports' bodies too, with one
/// wall whatever it says (SupportParameters.hpp `with_sheath`), and
/// nothing changes at 0.
#[test]
fn walls_go_round_normal_supports_when_asked_for() {
    let walled = |count: usize| {
        supports(
            &mushroom(),
            &SupportSettings {
                style: Style::Normal,
                tree_wall_count: count,
                ..on()
            },
        )
    };
    // The lines that end just short of their start, over the first layer
    // and under the dense ones.
    let closed =
        |layers: &[Vec<ExtrusionPath>]| (layers[4].iter()).filter(|path| all_round(path)).count();
    let (none, one, two) = (walled(0), walled(1), walled(2));
    assert_eq!(closed(&none), 0);
    assert!(closed(&one) > 0);
    let body = |layers: &[Vec<ExtrusionPath>]| laid(&layers[4], Role::Support);
    assert!(
        body(&one) > body(&none) * 1.05,
        "{} {}",
        body(&one),
        body(&none)
    );
    assert_eq!(body(&one), body(&two));
    // The first layer has its edge either way.
    assert_eq!(laid(&none[0], Role::Support), laid(&one[0], Role::Support));
}

/// A wall leaning out under enforcers (or paint) all along it, 20 mm long:
/// past 0.6 of a line a layer (0.25 mm) its supports are dense at the top
/// from end to end; just short of that only at the two ends, where the
/// reference's squared-off corners leave a little past the line (its
/// G-code of `painted`, 50 degrees from upright, has two squares of it on
/// every layer); well short of it nowhere.
#[test]
fn enforced_slopes_are_dense_where_the_reference_makes_them_so() {
    let dense_along = |step: f64| -> Vec<(f64, f64)> {
        let layers: Vec<Vec<ExPolygon>> = (0..30)
            .map(|at| vec![rect(-5.0, -10.0, 5.0 + step * f64::from(at), 10.0)])
            .collect();
        let annotations = Annotations {
            enforcers: vec![vec![rect(-30.0, -30.0, 30.0, 30.0)]; 30],
            ..Annotations::default()
        };
        let settings = SupportSettings {
            style: Style::Normal,
            auto: false,
            ..on()
        };
        let found = annotated(&layers, &settings, &annotations);
        assert!(laid(&found[12], Role::Support) > 0.0, "{step}");
        (found[12].iter())
            .filter(|path| path.role == Role::SupportInterface)
            .flat_map(|path| path.points.windows(2))
            .map(|pair| (unscaled(pair[0].y), unscaled(pair[1].y)))
            .collect()
    };
    // Lines that reach the middle 6 mm of the wall.
    let middle =
        |lines: &[(f64, f64)]| (lines.iter()).any(|(a, b)| a.min(*b) < 3.0 && a.max(*b) > -3.0);
    let steep = dense_along(0.1);
    assert!(steep.is_empty(), "{steep:?}");
    let near = dense_along(0.2384);
    assert!(near.iter().any(|(y, _)| *y > 7.0) && near.iter().any(|(y, _)| *y < -7.0));
    assert!(!middle(&near), "{near:?}");
    assert!(middle(&dense_along(0.35)));
}

/// Where branches pass right by the part's footing on a raft they are
/// dense as well, a line's spacing out from it (0.877 mm), as under any
/// roof (SupportCommon.cpp `generate_interface_layers`).
#[test]
fn branches_right_by_a_rafts_contact_are_dense_too() {
    let mut layers = vec![vec![rect(-5.0, -5.0, 5.0, 5.0)]; 50];
    layers.extend(vec![vec![rect(-15.0, -15.0, 15.0, 15.0)]; 5]);
    let settings = SupportSettings {
        enabled: true,
        style: Style::Tree,
        ..rafted(3)
    };
    let reach = |layers: &[Vec<ExPolygon>]| {
        (on_raft(layers, &settings)[2].iter())
            .filter(|path| path.role == Role::SupportInterface)
            .flat_map(|path| &path.points)
            .map(|p| unscaled(p.x).abs().max(unscaled(p.y).abs()))
            .fold(0.0, f64::max)
    };
    let alone = reach(&vec![vec![rect(-5.0, -5.0, 5.0, 5.0)]; 55]);
    let beside = reach(&layers);
    assert!(
        beside > alone + 0.6 && beside < alone + 0.9,
        "{beside} beside branches, {alone} without"
    );
}

/// They are laid by themselves in the direction of the supports' dense
/// layers, not along with the contact's own lines, which run aslant
/// (SupportCommon.cpp `generate_support_toolpaths`).
#[test]
fn what_is_dense_beside_a_rafts_contact_runs_its_own_way() {
    let mut layers = vec![vec![rect(-5.0, -5.0, 5.0, 5.0)]; 50];
    layers.extend(vec![vec![rect(-15.0, -15.0, 15.0, 15.0)]; 5]);
    for count in [1, 3] {
        let settings = SupportSettings {
            enabled: true,
            style: Style::Tree,
            ..rafted(count)
        };
        let upright = |layers: &[Vec<ExPolygon>]| {
            (on_raft(layers, &settings)[count - 1].iter())
                .filter(|path| path.role == Role::SupportInterface)
                .flat_map(|path| path.points.windows(2))
                .filter(|ends| {
                    (ends[1].x - ends[0].x).abs() < 1_000
                        && (ends[1].y - ends[0].y).abs() > 2_000_000
                })
                .count()
        };
        assert_eq!(upright(&vec![vec![rect(-5.0, -5.0, 5.0, 5.0)]; 55]), 0);
        assert!(
            upright(&layers) >= 2,
            "{count} layers: {}",
            upright(&layers)
        );
    }
}

/// A tree's dense layers in a raft count among the raft's own, those in its
/// base too, though nothing is laid of them there.
#[test]
fn a_trees_dense_layers_in_a_raft_turn_the_ones_over_them() {
    let of = |layers: usize, also: &[bool]| plan(&rafted(layers)).turns(also);
    assert_eq!(of(2, &[]), [0, 1]);
    assert_eq!(of(2, &[false, true]), [0, 0]);
    assert_eq!(of(2, &[true, true]), [0, 1]);
    assert_eq!(of(4, &[]), [0, 0, 0, 1]);
    assert_eq!(of(4, &[false, true, true, false]), [0, 0, 1, 2]);
}

/// The first layer of an organic tree is filled with plain straight lines
/// joined end to end, whatever the pattern of the body over it
/// (SupportCommon.cpp `tree_supports_generate_paths`, `ipRectilinear`).
#[test]
fn an_organic_trees_first_layer_is_a_few_long_runs_of_straight_lines() {
    let found = supports(&tall_mushroom(), &tree());
    let fill: Vec<f64> = (found[0].iter())
        .filter(|path| !is_loop(path))
        .map(length)
        .collect();
    // The outline breaks it into a few, in the reference too (under a cone
    // into eight, of 1354, 766, 87 mm and less).
    let mut runs = fill.clone();
    runs.sort_by(|a, b| b.total_cmp(a));
    let whole: f64 = runs.iter().sum();
    let three: f64 = runs.iter().take(3).sum();
    assert!(runs.len() < 10 && three > 0.8 * whole, "{runs:?}");
}

/// How much dense line each layer has of filament `part`, in x from `low`
/// to `high`, in mm.
fn dense_in(found: &[Vec<ExtrusionPath>], part: u32, low: f64, high: f64) -> Vec<f64> {
    (found.iter())
        .map(|layer| {
            (layer.iter())
                .filter(|line| line.role == Role::SupportInterface && line.part == part)
                .filter(|line| {
                    let x = unscaled(line.points[0].x);
                    x >= low && x <= high
                })
                .map(length)
                .sum()
        })
        .collect()
}

fn length(line: &ExtrusionPath) -> f64 {
    (line.points.windows(2))
        .map(|ends| {
            let (x, y) = (ends[1].x - ends[0].x, ends[1].y - ends[0].y);
            (unscaled(x).powi(2) + unscaled(y).powi(2)).sqrt()
        })
        .sum()
}

#[test]
fn parts_have_dense_layers_of_their_own() {
    // Two caps on stems of their own, each a part; the right one asks for
    // four dense layers where the object has two, in filament 2.
    let cap = |x: f64| rect(x - 10.0, -10.0, x + 20.0, 20.0);
    let stem = |x: f64| rect(x, 0.0, x + 10.0, 10.0);
    let of = |x: f64| -> Vec<Vec<ExPolygon>> {
        let mut layers = vec![vec![stem(x)]; 40];
        layers.extend(vec![vec![cap(x)]; 5]);
        layers
    };
    let (left, right) = (of(0.0), of(40.0));
    let both: Vec<Vec<ExPolygon>> = (left.iter().zip(&right))
        .map(|(left, right)| [left.as_slice(), right.as_slice()].concat())
        .collect();
    for object in [on(), tree()] {
        let object = SupportSettings {
            interface_top_layers: 2,
            interface_filament: 3,
            ..object
        };
        let own = SupportSettings {
            interface_top_layers: 4,
            interface_filament: 2,
            ..object.clone()
        };
        let grouped = |own: &SupportSettings| {
            let groups = [(&object, &left), (own, &right)]
                .map(|(settings, mask)| PartGroup {
                    settings: settings.clone(),
                    mask: mask.clone(),
                })
                .to_vec();
            let annotations = Annotations {
                groups,
                ..Annotations::default()
            };
            annotated(&both, &object, &annotations)
        };
        let style = object.style;
        let layers_of = |laid: &[f64]| -> Vec<usize> {
            (laid.iter().enumerate())
                .filter(|(_, laid)| **laid > 1.0)
                .map(|(layer, _)| layer)
                .collect()
        };
        let found = grouped(&own);
        assert_eq!(
            layers_of(&dense_in(&found, 3, -15.0, 25.0)),
            [37, 38],
            "{style:?}"
        );
        assert_eq!(
            layers_of(&dense_in(&found, 2, 25.0, 65.0)),
            [35, 36, 37, 38],
            "{style:?}"
        );
        // Neither in the other's filament or place.
        for (filament, low, high) in [(2, -15.0, 25.0), (3, 25.0, 65.0), (0, -15.0, 65.0)] {
            assert_eq!(
                layers_of(&dense_in(&found, filament, low, high)),
                [0usize; 0],
                "{style:?}"
            );
        }
        // A part that any filament will do for does not take the object's,
        // and one with lines twice as far apart has half as many.
        let sparse = grouped(&SupportSettings {
            interface_filament: 0,
            interface_spacing: object.interface_spacing + 1.0,
            ..own.clone()
        });
        let (close, wide) = (
            dense_in(&found, 2, 25.0, 65.0)[38],
            dense_in(&sparse, 0, 25.0, 65.0)[38],
        );
        assert!(wide > 1.0 && wide < 0.8 * close, "{style:?} {wide} {close}");
        // Groups that say what the object does change nothing.
        let same = grouped(&object);
        let plain = annotated(&both, &object, &Annotations::default());
        let total =
            |found: &[Vec<ExtrusionPath>]| -> f64 { found.iter().flatten().map(length).sum() };
        assert!(
            (total(&same) - total(&plain)).abs() < 0.01 * total(&plain),
            "{style:?}"
        );
    }
}

#[test]
fn a_foot_goes_by_the_part_it_stands_on() {
    // A shelf on a post over a wide plate: the shelf's support stands on
    // the plate, a part of its own.
    let count = 40;
    let plate: Vec<Vec<ExPolygon>> = (0..count)
        .map(|layer| match layer {
            0..10 => vec![rect(0.0, 0.0, 40.0, 30.0)],
            _ => Vec::new(),
        })
        .collect();
    let shelf: Vec<Vec<ExPolygon>> = (0..count)
        .map(|layer| match layer {
            0..10 => Vec::new(),
            10..35 => vec![rect(5.0, 5.0, 10.0, 25.0)],
            _ => vec![rect(5.0, 5.0, 32.0, 25.0)],
        })
        .collect();
    let whole: Vec<Vec<ExPolygon>> = (plate.iter().zip(&shelf))
        .map(|(plate, shelf)| [plate.as_slice(), shelf.as_slice()].concat())
        .collect();
    for object in [on(), tree()] {
        let object = SupportSettings {
            interface_top_layers: 2,
            interface_bottom_layers: 2,
            ..object
        };
        let own = SupportSettings {
            interface_filament: 2,
            ..object.clone()
        };
        let annotations = Annotations {
            groups: vec![
                PartGroup {
                    settings: object.clone(),
                    mask: shelf.clone(),
                },
                PartGroup {
                    settings: own,
                    mask: plate.clone(),
                },
            ],
            ..Annotations::default()
        };
        let found = annotated(&whole, &object, &annotations);
        let (feet, tops) = (
            dense_in(&found, 2, -5.0, 45.0),
            dense_in(&found, 0, -5.0, 45.0),
        );
        let style = object.style;
        assert!(feet[..15].iter().sum::<f64>() > 1.0, "{style:?}");
        assert!(feet[15..].iter().all(|laid| *laid == 0.0), "{style:?}");
        assert!(tops[..15].iter().all(|laid| *laid == 0.0), "{style:?}");
        assert!(tops[30..].iter().sum::<f64>() > 1.0, "{style:?}");
    }
}

#[test]
fn a_bottom_lies_on_supports_that_touch_it() {
    let held = |extra: &str| {
        let settings = Settings::from_json(&format!(
            r#"{{"enable_support": "1", "support_top_z_distance": "0", {extra}}}"#
        ))
        .unwrap();
        SupportSettings::from_settings(&settings)
            .unwrap()
            .holds_bottoms_up(&settings)
            .unwrap()
    };
    assert!(held(r#""support_type": "normal(auto)""#));
    assert!(!held(r#""support_type": "normal(manual)""#));
    assert!(!held(
        r#""support_type": "normal(auto)", "bridge_no_support": "1""#
    ));
    // Trees leave out what is under bridges shorter than this.
    assert!(held(
        r#""support_type": "tree(auto)", "max_bridge_length": "0""#
    ));
    assert!(!held(
        r#""support_type": "tree(auto)", "max_bridge_length": "10""#
    ));
    assert!(!held(
        r#""support_type": "tree(auto)", "max_bridge_length": "0", "support_interface_top_layers": "0""#
    ));
}

/// A move from line to line of a support needs no retraction within what
/// the support covers (SupportCommon.cpp `support_islands`): every line is
/// in it, the part and its gap are not, and only the contact layer of a
/// raft has any.
#[test]
fn a_supports_islands_are_what_its_lines_cover() {
    let area = |regions: &[ExPolygon]| -> f64 { regions.iter().map(ExPolygon::area_mm2).sum() };
    let layers = tall_mushroom();
    let slices: Vec<&[ExPolygon]> = layers.iter().map(Vec::as_slice).collect();
    let centre = Point2::from_mm(5.0, 5.0);
    let made = |settings: &SupportSettings, raft: Option<&Raft>| {
        let none = Annotations::default();
        generate_with(&slices, centre, 0.2, 0.2, settings, &none, raft, None).unwrap()
    };
    for settings in [on(), tree()] {
        let supports = made(&settings, None);
        assert_eq!(supports.islands.len(), layers.len());
        for (index, (lines, islands)) in supports.lines.iter().zip(&supports.islands).enumerate() {
            assert_eq!(lines.is_empty(), islands.is_empty(), "layer {index}");
            let near = edge_clip::offset(islands, scaled(0.01), Join::MITER).unwrap();
            for point in lines.iter().flat_map(|line| &line.points) {
                assert!(
                    tree::geometry::contains(&near, *point),
                    "{point:?} on layer {index} of {:?}",
                    settings.style
                );
            }
            let on_part = edge_clip::intersection(islands, slices[index]).unwrap();
            assert!(area(&on_part) < 1e-3, "layer {index}");
        }
    }
    let raft = plan(&rafted(3));
    let supports = made(&rafted(3), Some(&raft));
    assert!(supports.islands[..2].iter().all(Vec::is_empty));
    assert!(area(&supports.islands[2]) > 100.0);
}

/// The contact layer of a raft shelters moves for normal supports and
/// organic trees; under the older tree styles no layer of it does
/// (GCode.cpp `needs_retraction` asks a tree's `base_areas`).
#[test]
fn an_older_trees_raft_shelters_no_move() {
    let layers = tall_mushroom();
    let slices: Vec<&[ExPolygon]> = layers.iter().map(Vec::as_slice).collect();
    let centre = Point2::from_mm(5.0, 5.0);
    let none = Annotations::default();
    for style in ["tree_slim", "tree_strong", "tree_hybrid"] {
        let settings = SupportSettings {
            raft_layers: 3,
            ..older(style)
        };
        let raft = plan(&settings);
        let made = generate_with(
            &slices,
            centre,
            0.2,
            0.2,
            &settings,
            &none,
            Some(&raft),
            None,
        )
        .unwrap();
        assert_eq!(made.islands.len(), raft.count() + layers.len());
        assert!(made.lines[..3].iter().all(|layer| !layer.is_empty()));
        assert!(made.islands[..raft.count()].iter().all(Vec::is_empty));
        assert!(made.islands.iter().any(|layer| !layer.is_empty()));
    }
}

/// The gap over an older tree's supports takes as many whole layers as
/// `support_top_z_distance` asks, not one of any height (TreeSupport.cpp
/// `plan_layer_heights`). In the reference a 30 mm cap at 10 mm has its
/// supports end 0.2, 0.32, 0.24, 0.24 and 0.28 mm under it at these heights.
#[test]
fn the_gap_over_an_older_tree_is_as_high_as_asked() {
    let square = |size: f64| {
        let points = [(-size, -size), (size, -size), (size, size), (-size, size)]
            .map(|(x, y)| Point2::from_mm(x, y))
            .to_vec();
        ExPolygon {
            contour: Polygon { points },
            holes: Vec::new(),
        }
    };
    let (post, cap) = (vec![square(5.0)], vec![square(15.0)]);
    let none = Annotations::default();
    let centre = Point2 { x: 0, y: 0 };
    for (height, gap) in [(0.2, 1), (0.16, 2), (0.12, 2), (0.08, 3), (0.28, 1)] {
        let under = (10.0 / height) as usize;
        let slices: Vec<&[ExPolygon]> = std::iter::repeat_n(&post[..], under)
            .chain(std::iter::repeat_n(&cap[..], 5))
            .collect();
        for style in ["tree_slim", "tree_strong", "tree_hybrid"] {
            let made = generate_with(
                &slices,
                centre,
                height,
                height,
                &older(style),
                &none,
                None,
                None,
            )
            .unwrap();
            let top = made.lines.iter().rposition(|lines| !lines.is_empty());
            assert_eq!(top, Some(under - 1 - gap), "{style} at {height}");
        }
    }
}

/// The project the reference's lengths below were measured on: a 10 mm post
/// 10 mm high under a 30 mm cap, all in the middle of the bed.
fn older(style: &str) -> SupportSettings {
    let json = r#"{"enable_support": "1", "support_type": "tree(auto)", "line_width": "0.42",
        "support_style": "STYLE",
        "support_line_width": "0.42", "initial_layer_line_width": "0.5",
        "max_bridge_length": "0", "independent_support_layer_height": "0",
        "support_top_z_distance": "0.2", "support_bottom_z_distance": "0.2",
        "support_interface_top_layers": "2", "support_interface_bottom_layers": "2",
        "support_interface_spacing": "0.5", "support_base_pattern_spacing": "2.5",
        "support_object_xy_distance": "0.35", "support_threshold_angle": "30",
        "tree_support_branch_diameter": "2", "tree_support_branch_angle": "45",
        "tree_support_branch_distance": "5", "tree_support_wall_count": "0",
        "raft_first_layer_density": "90%", "raft_first_layer_expansion": "2",
        "raft_contact_distance": "0.1", "nozzle_diameter": ["0.4"]}"#;
    let settings = Settings::from_json(&json.replace("STYLE", style)).unwrap();
    let read = SupportSettings::from_settings(&settings).unwrap();
    assert!(read.unsupported.is_empty(), "{:?}", read.unsupported);
    read
}

fn post_and_cap() -> Vec<Vec<ExPolygon>> {
    let mut layers = vec![vec![rect(-5.0, -5.0, 5.0, 5.0)]; 50];
    layers.extend(vec![vec![rect(-15.0, -15.0, 15.0, 15.0)]; 20]);
    layers
}

fn laid_by(layers: &[Vec<ExPolygon>], settings: &SupportSettings) -> Vec<Vec<ExtrusionPath>> {
    let slices: Vec<&[ExPolygon]> = layers.iter().map(Vec::as_slice).collect();
    generate(&slices, Point2::from_mm(0.0, 0.0), 0.25, 0.2, settings).unwrap()
}

/// Millimetres of line on some layers, by the reference's own G-code for the
/// same project. Where branches run together differs a little in the two
/// that lean, so their bodies are held to a tenth; what is dense, and the
/// whole of `tree_hybrid`, to a two-hundredth.
#[test]
fn the_older_tree_styles_lay_what_the_reference_lays() {
    let body = |layers: [f64; 6]| [0, 1, 20, 30, 40, 46].into_iter().zip(layers);
    for (style, lines, dense, within) in [
        (
            "tree_slim",
            [1138.0, 112.0, 186.0, 234.0, 349.0, 386.0],
            [1117.0, 1003.0],
            0.12,
        ),
        (
            "tree_strong",
            [1712.0, 399.0, 381.0, 440.0, 434.0, 397.0],
            [1117.0, 1000.0],
            0.08,
        ),
        (
            "tree_hybrid",
            [2204.0, 403.0, 403.0, 403.0, 403.0, 403.0],
            [1038.0, 982.0],
            0.005,
        ),
    ] {
        let found = laid_by(&post_and_cap(), &older(style));
        for (layer, wanted) in body(lines) {
            let has = laid(&found[layer], Role::Support);
            assert!(
                (has / wanted - 1.0).abs() < within,
                "{style}, layer {layer}: {has} mm, not {wanted}"
            );
            assert_eq!(laid(&found[layer], Role::SupportInterface), 0.0);
        }
        for (layer, wanted) in [47, 48].into_iter().zip(dense) {
            let has = laid(&found[layer], Role::SupportInterface);
            assert!(
                (has / wanted - 1.0).abs() < 0.005,
                "{style}, layer {layer}: {has} mm, not {wanted}"
            );
            assert_eq!(laid(&found[layer], Role::Support), 0.0);
        }
        // One layer of air under the cap, and none of it in the post.
        assert!(found[49..].iter().all(Vec::is_empty), "{style}");
        for (layer, paths) in found[..49].iter().enumerate() {
            let apart = (points(paths))
                .map(|(x, y)| (x.abs() - 5.0).max(y.abs() - 5.0))
                .fold(f64::MAX, f64::min);
            assert!(apart > 0.35, "{style}, layer {layer}: {apart} mm away");
        }
    }
}

#[test]
fn the_older_tree_styles_are_the_same_every_time_and_move_with_the_part() {
    let moved = |by: (f64, f64)| -> Vec<Vec<ExPolygon>> {
        let there = |x: f64, y: f64| (x + by.0, y + by.1);
        let square = |half: f64| {
            let ((x0, y0), (x1, y1)) = (there(-half, -half), there(half, half));
            vec![rect(x0, y0, x1, y1)]
        };
        let mut layers = vec![square(5.0); 50];
        layers.extend(vec![square(15.0); 20]);
        layers
    };
    for style in ["tree_slim", "tree_strong", "tree_hybrid"] {
        let settings = older(style);
        let once = laid_by(&moved((0.0, 0.0)), &settings);
        assert_eq!(once, laid_by(&moved((0.0, 0.0)), &settings));
        let layers = moved((100.0, 50.0));
        let slices: Vec<&[ExPolygon]> = layers.iter().map(Vec::as_slice).collect();
        let middle = Point2::from_mm(100.0, 50.0);
        let there = generate(&slices, middle, 0.25, 0.2, &settings).unwrap();
        for (here, there) in once.iter().zip(&there) {
            for (a, b) in points(here).zip(points(there)) {
                assert!((a.0 + 100.0 - b.0).abs() < 1e-6 && (a.1 + 50.0 - b.1).abs() < 1e-6);
            }
        }
    }
}

/// The foot of a branch is as wide as its height asks for, unless a width
/// is given.
#[test]
fn an_older_trees_brim_follows_its_settings() {
    let foot = |auto: bool, width: f64| {
        let settings = SupportSettings {
            tree_auto_brim: auto,
            tree_brim_width: width,
            ..older("tree_slim")
        };
        laid(&laid_by(&post_and_cap(), &settings)[0], Role::Support)
    };
    let (own, narrow, wide) = (foot(true, 3.0), foot(false, 1.0), foot(false, 3.0));
    assert!(narrow < wide, "{narrow} mm, then {wide}");
    assert_eq!(own, foot(true, 8.0));
    assert!(own != wide);
}

/// The reference's raft for `tree_hybrid`, three layers of it: 2992 mm on
/// the bed, two dense layers of 2593 mm in all, more of it under the
/// supports' body than beside it, then the bodies again in the part's gap.
#[test]
fn a_raft_under_an_older_tree_is_as_good_as_solid_under_its_body() {
    let settings = SupportSettings {
        raft_layers: 3,
        ..older("tree_hybrid")
    };
    let found = on_raft(&post_and_cap(), &settings);
    let of = |layer: usize| {
        (
            laid(&found[layer], Role::Support),
            laid(&found[layer], Role::SupportInterface),
        )
    };
    let near = |found: f64, wanted: f64, within: f64| {
        assert!(
            (found / wanted - 1.0).abs() < within,
            "{found} mm, not {wanted}"
        );
    };
    near(of(0).0, 2992.0, 0.005);
    for layer in [1, 2] {
        let (under, beside) = of(layer);
        near(under + beside, 2593.0, 0.05);
        assert!(under > 3.0 * beside);
    }
    near(of(3).0, 982.0, 0.06);
    assert_eq!(of(3).1, 0.0);
}

/// The post and cap, the part's right half with settings of its own.
fn halved(object: &SupportSettings, own: SupportSettings) -> Vec<Vec<ExtrusionPath>> {
    let half = |x0: f64, x1: f64| vec![rect(x0, -30.0, x1, 30.0)];
    let layers = post_and_cap();
    let groups = [(object.clone(), half(-30.0, 0.0)), (own, half(0.0, 30.0))]
        .map(|(settings, mask)| PartGroup {
            settings,
            mask: vec![mask; layers.len()],
        })
        .to_vec();
    let annotations = Annotations {
        groups,
        ..Annotations::default()
    };
    annotated(&layers, object, &annotations)
}

/// The older styles go by the object's number of dense layers, above and
/// below, whatever a part asks for (TreeSupport.cpp
/// `generate_contact_points`, `support_roof_layers`).
#[test]
fn older_trees_go_by_the_objects_dense_layers() {
    for style in ["tree_slim", "tree_hybrid"] {
        let object = older(style);
        let own = SupportSettings {
            interface_top_layers: 4,
            interface_bottom_layers: 5,
            ..object.clone()
        };
        let found = halved(&object, own);
        assert_eq!(found, halved(&object, object.clone()), "{style}");
        let dense = |layer: usize| laid(&found[layer], Role::SupportInterface);
        assert!(dense(48) > 0.0 && dense(47) > 0.0, "{style}");
        assert_eq!(dense(46), 0.0, "{style}");
    }
}

/// Their woven stripes are in the object's own filament, the rest of a
/// part's dense layers in the part's (TreeSupport.cpp
/// `generate_toolpaths`, `interlock_roof`).
#[test]
fn an_older_trees_woven_stripes_are_in_the_objects_filament() {
    let object = SupportSettings {
        interface_top_layers: 4,
        interface_filament: 2,
        interlock: Some(crate::Interlock {
            layers: 2,
            lines: 2,
        }),
        ..older("tree_hybrid")
    };
    let own = SupportSettings {
        interface_filament: 3,
        ..object.clone()
    };
    let found = halved(&object, own);
    // Clear of where the two meet by a millimetre.
    let filaments = |layer: usize, right: bool| {
        let mut found: Vec<u32> = (found[layer].iter())
            .filter(|path| path.role == Role::SupportInterface)
            .filter(|path| {
                let away = |point: &Point2| if right { point.x } else { -point.x };
                path.points.iter().any(|point| away(point) > scaled(1.0))
            })
            .map(|path| path.part & !ExtrusionPath::ROUND)
            .collect();
        found.sort_unstable();
        found.dedup();
        found
    };
    for whole in [45, 48] {
        assert_eq!(filaments(whole, false), [2], "layer {whole}");
        assert_eq!(filaments(whole, true), [3], "layer {whole}");
    }
    for woven in [46, 47] {
        assert_eq!(filaments(woven, false), [2], "layer {woven}");
        assert!(filaments(woven, true).contains(&2), "layer {woven}");
    }
}

/// The bodies of the older trees shelter the moves between their lines,
/// each its own; the dense layers and a raft's layers shelter none.
#[test]
fn an_older_trees_islands_are_its_bodies() {
    let layers = post_and_cap();
    for style in [OlderTree::Slim, OlderTree::Strong, OlderTree::Hybrid] {
        let name = format!("tree_{}", format!("{style:?}").to_lowercase());
        for raft_layers in [0, 3] {
            let settings = SupportSettings {
                raft_layers,
                ..older(&name)
            };
            let raft = (raft_layers > 0).then(|| plan(&settings));
            let ground = raft.as_ref().map_or(0, Raft::count);
            let mut slices: Vec<&[ExPolygon]> = vec![&[]; ground];
            slices.extend(layers.iter().map(Vec::as_slice));
            let job = Job {
                slices: &slices,
                first_layer_height: 0.25,
                layer_height: 0.2,
                settings: &settings,
                gap_above: 1,
                gap_below: 1,
                air: crate::air::Air::default(),
                bed: None,
                annotations: &Annotations::default(),
                raft: raft.as_ref(),
                nozzles: None,
            };
            let claims = Claims::whole(&settings);
            let (lines, reaching) = tree::older::build(&job, &claims, style).unwrap();
            assert_eq!(reaching.islands.len(), slices.len());
            for (layer, (lines, islands)) in lines.iter().zip(&reaching.islands).enumerate() {
                let body = lines.iter().filter(|line| line.role == Role::Support);
                assert_eq!(
                    body.clone().count() == 0,
                    islands.is_empty(),
                    "layer {layer}"
                );
                assert!(layer >= ground || islands.is_empty());
                let near = edge_clip::offset(islands, scaled(0.01), Join::MITER).unwrap();
                for point in body.flat_map(|line| &line.points) {
                    assert!(
                        tree::geometry::contains(&near, *point),
                        "{point:?} on layer {layer} of {name}"
                    );
                }
            }
        }
    }
}

/// The walls of the older trees' bodies are loops that may begin anywhere,
/// the lines within them and everything of the organic ones are not
/// (`_make_loops` against `extrusion_entities_append_paths`).
#[test]
fn an_older_trees_walls_begin_anywhere() {
    let layers = post_and_cap();
    let round = |own: SupportSettings| -> Vec<bool> {
        (laid_by(&layers, &own).iter().skip(1).flatten())
            .filter(|line| line.role == Role::Support)
            .inspect(|line| {
                let closed = line.points.first() == line.points.last();
                assert!(closed || !line.goes_round());
            })
            .map(ExtrusionPath::goes_round)
            .collect()
    };
    let filled = round(filled(Pattern::Lines, older("tree_slim")));
    assert!(filled.contains(&true) && filled.contains(&false));
    assert!(!round(older("tree_organic")).contains(&true));
}

/// Two layers under the topmost dense one are stripes of the body's
/// filament and of the dense layers' own by turns, solid, whatever kind of
/// support it is; the topmost and what is under them stay as they are.
#[test]
fn dense_layers_are_woven_in_supports_of_every_kind() {
    let layers = post_and_cap();
    for (kind, style) in [
        ("normal(auto)", "grid"),
        ("tree(auto)", "tree_organic"),
        ("tree(auto)", "tree_slim"),
        ("tree(auto)", "tree_hybrid"),
    ] {
        let with = |interlock: &str| {
            let json = r#"{"enable_support": "1", "support_type": "KIND",
                "support_style": "STYLE", "line_width": "0.42", "support_line_width": "0.42",
                "support_top_z_distance": "0.2", "support_interface_top_layers": "4",
                "support_interface_spacing": "0.5", "support_interface_bottom_layers": "0",
                "support_interface_filament": "2", "support_interface_interlock": "ON"}"#
                .replace("KIND", kind)
                .replace("STYLE", style)
                .replace("ON", interlock);
            let settings = Settings::from_json(&json).unwrap();
            laid_by(&layers, &SupportSettings::from_settings(&settings).unwrap())
        };
        let (plain, woven) = (with("0"), with("1"));
        for same in [45, 48] {
            assert_eq!(plain[same], woven[same], "{style}, layer {same}");
        }
        for layer in [46, 47] {
            let body = laid(&woven[layer], Role::Support) - laid(&plain[layer], Role::Support);
            let dense = laid(&woven[layer], Role::SupportInterface);
            assert!(
                body > 300.0 && (body / dense - 1.0).abs() < 0.2,
                "{style}, layer {layer}: {body} mm of the body's, {dense} of the dense"
            );
            for path in &woven[layer] {
                match path.role {
                    Role::SupportInterface => assert_eq!(path.part, 2),
                    _ => assert!(path.part == WOVEN || path.part == 0),
                }
            }
            assert!(woven[layer].iter().any(|path| path.part == WOVEN));
        }
    }
}

fn snug() -> SupportSettings {
    SupportSettings { snug: true, ..on() }
}

#[test]
fn a_turned_grid_is_squared_off_once_and_for_all_too() {
    let settings = SupportSettings {
        angle: 54.0,
        base_spacing: 1.6,
        ..on()
    };
    let flow = settings.flow(0.2, false).unwrap();
    let outline = Outline::new(&settings, &flow);
    let cell = flow.spacing + 1.6;
    let even = |area: &[ExPolygon]| outline.even(area, &[], true).unwrap().kept;
    let once = even(&[rect(0.5, 0.5, 9.0, 7.0)]);
    // Whole squares, lying as the lines do.
    let squares = area_of(&once) / (cell * cell);
    assert!((squares - squares.round()).abs() < 1e-4, "{squares}");
    let (sin, cos) = 54.0f64.to_radians().sin_cos();
    for p in &once[0].contour.points {
        let (x, y) = (unscaled(p.x), unscaled(p.y));
        for along in [x * cos + y * sin, y * cos - x * sin] {
            let lines = along / cell;
            assert!((lines - lines.round()).abs() < 1e-4, "{lines}");
        }
    }
    // It is done again on every layer of a column, which stays as wide.
    let mut again = once.clone();
    for _ in 0..200 {
        again = even(&again);
    }
    assert!((area_of(&again) - area_of(&once)).abs() < 1e-3);
}

#[test]
fn a_snug_support_keeps_to_what_it_holds_up() {
    // The cap reaches from -10 to 20; the grid's squares reach past it.
    let beyond = |found: &[Vec<ExtrusionPath>]| {
        points(&found[5])
            .map(|(x, y)| (-10.0 - x).max(x - 20.0).max(-10.0 - y).max(y - 20.0))
            .fold(f64::MIN, f64::max)
    };
    let (wide, close) = (supports(&mushroom(), &on()), supports(&mushroom(), &snug()));
    assert!(beyond(&wide) > 0.1, "{}", beyond(&wide));
    assert!(beyond(&close) <= 0.0, "{}", beyond(&close));
    // With the same gap over it, and the same dense layers.
    assert!(close[9..].iter().all(Vec::is_empty));
    for layer in [6, 7, 8] {
        assert!(laid(&close[layer], Role::SupportInterface) > 100.0);
    }
    assert!(close[5].iter().all(|path| path.role == Role::Support));
    // And clear of the stem.
    for layer in &close[..9] {
        assert!(
            points(layer).all(|(x, y)| !(-0.1..10.1).contains(&x) || !(-0.1..10.1).contains(&y))
        );
    }
}

#[test]
fn a_snug_support_holds_up_a_slope() {
    // Every layer hangs out by little more than a line.
    let found = supports(&slope(0.5), &snug());
    assert!(found.iter().filter(|layer| !layer.is_empty()).count() > 10);
    let total: f64 = found[2].iter().map(length).sum();
    assert!(total > 20.0, "{total}");
}

#[test]
fn a_snug_support_leaves_the_bore_of_a_tube_empty() {
    // A tube with a 3 mm bore up to a wide cap that has the bore as well.
    let ring = |outer: ExPolygon| {
        let mut bore = rect(3.0, 3.0, 6.0, 6.0).contour;
        bore.points.reverse();
        vec![ExPolygon {
            holes: vec![bore],
            ..outer
        }]
    };
    let mut layers = vec![ring(rect(2.0, 2.0, 7.0, 7.0)); 10];
    layers.extend(vec![ring(rect(-10.0, -10.0, 20.0, 20.0)); 5]);
    let found = supports(&layers, &snug());
    assert!(!found[5].is_empty());
    for layer in &found {
        assert!(!points(layer).any(|(x, y)| (3.0..6.0).contains(&x) && (3.0..6.0).contains(&y)));
    }
}

#[test]
fn plain_dense_lines_lie_askew_over_a_snug_support() {
    let read = |style: &str, pattern: &str| {
        SupportSettings::from_settings(
            &Settings::from_json(&format!(
                r#"{{"enable_support": "1", "support_type": "normal(auto)", "support_angle": "10",
                    "support_style": "{style}", "support_interface_pattern": "{pattern}"}}"#
            ))
            .unwrap(),
        )
        .unwrap()
    };
    for (style, pattern, angle) in [
        ("snug", "rectilinear", 55.0),
        ("snug", "auto", 100.0),
        ("grid", "rectilinear", 100.0),
    ] {
        let settings = read(style, pattern);
        assert_eq!(settings.snug, style == "snug");
        assert_eq!(settings.dense_angle(0), angle, "{style} {pattern}");
        assert!(
            settings.unsupported.is_empty(),
            "{:?}",
            settings.unsupported
        );
    }
}

#[test]
fn a_step_too_narrow_for_a_top_surface_gives_no_dense_foot() {
    // A block that draws in by `step` on each layer, under a shelf.
    let foot = |step: f64| {
        let mut layers: Vec<Vec<ExPolygon>> = (0..15)
            .map(|layer| vec![rect(0.0, 0.0, 14.0 - f64::from(layer) * step, 10.0)])
            .collect();
        layers.extend(vec![vec![rect(0.0, 0.0, 30.0, 10.0)]; 5]);
        let settings = SupportSettings {
            interface_bottom_layers: 2,
            snug: true,
            ..on()
        };
        laid(&supports(&layers, &settings)[7], Role::SupportInterface)
    };
    assert_eq!(foot(0.05), 0.0);
    assert!(foot(0.4) > 5.0, "{}", foot(0.4));
}

/// A 0.8 mm nozzle in filament 1 that takes layers together two by two
/// from the second on, and a 0.4 mm one in filament 2, over `count` layers
/// of 0.2 mm of a part printed in `own` of them.
fn two_nozzles(own: usize, count: usize) -> Nozzles {
    let nozzle = |filament: usize, diameter: f64, heights: (f64, f64)| {
        let width = edge_config::FloatOrPercent::Value(diameter + 0.02);
        Nozzle {
            filament,
            diameter,
            line_width: width,
            support_line_width: width,
            initial_layer_line_width: width,
            heights,
            bands: None,
            soluble: false,
        }
    };
    let mut large = nozzle(1, 0.8, (0.16, 0.56));
    large.bands = Some(
        std::iter::once((0, 0))
            .chain((1..count - 1).step_by(2).map(|low| (low, low + 1)))
            .collect(),
    );
    Nozzles {
        all: vec![large, nozzle(2, 0.4, (0.08, 0.3))],
        own: vec![vec![own]; count],
        body: None,
        dense: None,
        heights: vec![0.2; count],
        slabs: vec![Vec::new(); count],
        beside: vec![Some(1); count],
        planned_only: false,
    }
}

fn by_nozzles(
    layers: &[Vec<ExPolygon>],
    settings: &SupportSettings,
    nozzles: &Nozzles,
) -> Vec<Vec<ExtrusionPath>> {
    let slices: Vec<&[ExPolygon]> = layers.iter().map(Vec::as_slice).collect();
    generate_with(
        &slices,
        Point2::from_mm(0.0, 0.0),
        0.2,
        0.2,
        settings,
        &Annotations::default(),
        None,
        Some(nozzles),
    )
    .unwrap()
    .lines
}

/// With no width set each nozzle lays supports as wide as itself.
#[test]
fn support_lines_of_no_set_width_are_as_wide_as_their_nozzle() {
    let mut nozzles = two_nozzles(0, 15);
    for nozzle in &mut nozzles.all {
        let unset = edge_config::FloatOrPercent::Value(0.0);
        nozzle.line_width = unset;
        nozzle.support_line_width = unset;
        nozzle.initial_layer_line_width = unset;
    }
    for (body, dense) in [(0, 1), (1, 0)] {
        (nozzles.body, nozzles.dense) = (Some(body), Some(dense));
        let made = by_nozzles(&mushroom(), &on(), &nozzles);
        for (role, by) in [(Role::Support, body), (Role::SupportInterface, dense)] {
            let own = &nozzles.all[by];
            let widths: Vec<f64> = (made.iter().flatten())
                .filter(|line| line.role == role && filament(line) == own.filament as u32)
                .map(|line| line.flow.width)
                .collect();
            assert!(!widths.is_empty(), "{role:?} {body}");
            assert!(
                widths.iter().all(|width| *width == own.diameter),
                "{widths:?}"
            );
        }
    }
}

/// The filament a line is made for or asked to be laid in.
fn filament(line: &ExtrusionPath) -> u32 {
    made_for(line.part).map_or(line.part, |(own, _)| own)
}

/// What lines take, in mm³.
fn plastic(lines: &[Vec<ExtrusionPath>]) -> f64 {
    let lines = lines.iter().flatten();
    lines
        .map(|path| path.length_mm() * path.flow.mm3_per_mm())
        .sum()
}

#[test]
fn a_larger_nozzles_supports_are_laid_several_layers_at_a_time() {
    for settings in [on(), tree()] {
        // The gap leaves the contact on layer 8, the end of a slab.
        let plain = supports(&mushroom(), &settings);
        let folded = by_nozzles(&mushroom(), &settings, &two_nozzles(0, 15));
        for (layer, lines) in folded.iter().enumerate() {
            let slab = layer > 0 && layer % 2 == 0;
            assert_eq!(
                !lines.is_empty(),
                layer == 0 || (slab && layer <= 8),
                "{layer}"
            );
            for line in lines {
                // A slab is planned for its nozzle, the bed's layer is not.
                assert_eq!(made_for(line.part), Some((1, slab)));
                let height = if slab { 0.4 } else { 0.2 };
                assert!(
                    (line.flow.height - height).abs() < 1e-6,
                    "{layer}: {}",
                    line.flow.height
                );
                assert!(
                    (line.flow.width - 0.82).abs() < 1e-6,
                    "{layer}: {}",
                    line.flow.width
                );
            }
        }
        // The finer nozzle's part keeps its supports as they were.
        let fine = by_nozzles(&mushroom(), &settings, &two_nozzles(1, 15));
        assert_eq!(fine.len(), plain.len());
        for (own, plain) in fine.iter().zip(&plain) {
            assert_eq!(own.is_empty(), plain.is_empty());
            assert!(
                own.iter()
                    .all(|line| filament(line) == 2 && line.flow.height < 0.31)
            );
        }
        // Dense layers are as solid whoever lays them.
        let dense = |lines: &[Vec<ExtrusionPath>]| {
            let own = |line: &&ExtrusionPath| line.role == Role::SupportInterface;
            plastic(&[lines.iter().flatten().filter(own).cloned().collect()])
        };
        let (coarse, fine) = (dense(&folded), dense(&fine));
        assert!(coarse > 0.0 && fine > 0.0, "{coarse} {fine}");
    }
}

/// Where the first layer is too thin for the nozzle, its slab on the bed is
/// the support's first layer: spread out, off the part, and as wide and dense
/// as a first layer.
#[test]
fn a_support_begins_with_a_slab_on_the_bed() {
    let mut nozzles = two_nozzles(0, 15);
    nozzles.all[0].bands = Some((0..14).step_by(2).map(|low| (low, low + 1)).collect());
    let mut widths = Vec::new();
    for (base, spread) in [(on(), 0.0), (on(), 2.0), (tree(), 0.0), (tree(), 2.0)] {
        let settings = SupportSettings {
            first_layer_expansion: spread,
            ..base
        };
        let plain = supports(&mushroom(), &settings);
        let folded = by_nozzles(&mushroom(), &settings, &nozzles);
        assert!(folded[0].is_empty(), "{:?}", folded[0].len());
        assert!(!folded[1].is_empty());
        for line in &folded[1] {
            assert_eq!(made_for(line.part), Some((1, true)));
            assert_eq!(line.role, Role::Support);
            assert!((line.flow.height - 0.4).abs() < 1e-6);
            assert!((line.flow.width - 0.82).abs() < 1e-6);
        }
        let reach = |lines: &[ExtrusionPath]| {
            let ends = lines.iter().flat_map(|line| &line.points);
            edge_geom::unscaled(ends.map(|point| point.x).max().unwrap())
        };
        // As far out as the thin first layer, but for half of what the lines
        // are wider and what a branch leans from there to the slab's top.
        let (own, thin) = (reach(&folded[1]), reach(&plain[0]));
        assert!((own - thin).abs() < 0.4, "{spread}: {own} for {thin}");
        widths.push(own);
        // Denser than the layers over it (a bare trunk is walls alone).
        let more = if spread > 0.0 { 1.5 } else { 1.0 };
        assert!(plastic(&folded[1..2]) > more * plastic(&folded[3..4]));
        // The part's own ground stays free over the slab's whole height.
        for part in &mushroom()[..2] {
            for line in &folded[1] {
                let inside =
                    edge_clip::lines_outside(std::slice::from_ref(&line.points), part).unwrap();
                let length = |points: &[Point2]| -> f64 {
                    (points.windows(2))
                        .map(|two| {
                            ((two[1].x - two[0].x) as f64).hypot((two[1].y - two[0].y) as f64)
                        })
                        .sum()
                };
                let outside: f64 = inside.iter().map(|own| length(own)).sum();
                assert!((outside - length(&line.points)).abs() < 1000.0);
            }
        }
    }
    for own in widths.chunks(2) {
        assert!((own[1] - own[0] - 2.0).abs() < 0.2, "{widths:?}");
    }
}

#[test]
fn what_no_slab_takes_is_laid_by_the_nozzle_beside() {
    // One layer less under the cap: the contact is on layer 7, inside one.
    let mut layers = mushroom();
    layers.remove(0);
    let folded = by_nozzles(&layers, &on(), &two_nozzles(0, 14));
    let contact = &folded[7];
    assert!(!contact.is_empty());
    assert!(
        contact
            .iter()
            .all(|line| filament(line) == 2 && line.flow.height < 0.31)
    );
    assert!(folded[8..].iter().all(Vec::is_empty));
    // No slab reaches into the gap, and none is laid into the contact.
    for (layer, lines) in folded.iter().enumerate().take(7).skip(1) {
        assert_eq!(lines.is_empty(), layer % 2 == 1, "{layer}");
    }
}

#[test]
fn a_filament_chosen_for_supports_lays_them_as_wide_as_its_nozzle() {
    let mut nozzles = two_nozzles(1, 15);
    nozzles.dense = Some(0);
    let made = by_nozzles(&mushroom(), &on(), &nozzles);
    for (layer, line) in made
        .iter()
        .enumerate()
        .flat_map(|(layer, all)| all.iter().map(move |line| (layer, line)))
    {
        let dense = line.role == Role::SupportInterface;
        // Any other may lay the body, but none the layers a filament is
        // chosen for.
        let asked = (made_for(line.part), line.part);
        match dense {
            true => assert_eq!(asked, (None, 1), "{layer}"),
            false => assert_eq!(asked.0, Some((2, false)), "{layer}"),
        }
        let width = if dense { 0.82 } else { 0.42 };
        assert!(
            (line.flow.width - width).abs() < 1e-6,
            "{layer}: {}",
            line.flow.width
        );
    }
    assert!(
        made[8]
            .iter()
            .all(|line| (line.flow.height - 0.4).abs() < 1e-6)
    );
    assert!(made[7].iter().all(|line| line.role == Role::Support));
}

/// Woven layers are laid by themselves, neither taken into the topmost nor
/// into each other, each kind of stripe as wide as its nozzle has it and as
/// full as the other.
#[test]
fn woven_layers_are_kept_out_of_slabs() {
    let layers = post_and_cap();
    let is_body = |line: &ExtrusionPath| line.role == Role::Support;
    for (kind, style) in [
        ("normal(auto)", "grid"),
        ("tree(auto)", "tree_organic"),
        ("tree(auto)", "tree_slim"),
    ] {
        // The dense layers in the large nozzle, then in the fine one.
        for dense in [0, 1] {
            let with = |interlock: &str| {
                let json = r#"{"enable_support": "1", "support_type": "KIND",
                    "support_style": "STYLE", "line_width": "0.42", "support_line_width": "0.42",
                    "support_top_z_distance": "0.2", "support_interface_top_layers": "4",
                    "support_interface_spacing": "0.5", "support_interface_bottom_layers": "0",
                    "support_interface_filament": "OWN", "support_interface_interlock": "ON"}"#
                    .replace("KIND", kind)
                    .replace("STYLE", style)
                    .replace("OWN", &(dense + 1).to_string())
                    .replace("ON", interlock);
                let settings = Settings::from_json(&json).unwrap();
                let mut nozzles = two_nozzles(1 - dense, layers.len());
                nozzles.dense = Some(dense);
                let settings = SupportSettings::from_settings(&settings).unwrap();
                by_nozzles(&layers, &settings, &nozzles)
            };
            let what = format!("{style}, dense in {dense}");
            let (plain, woven) = (with("0"), with("1"));
            // A tree of the older styles has its dense layers in no slab.
            if dense == 0 && style != "tree_slim" {
                assert!(plain[47].iter().all(|line| line.role == Role::Support));
                assert!(plain[48].iter().all(|line| line.flow.height > 0.39));
            }
            assert!(!woven[48].is_empty(), "{what}");
            for layer in [46, 47] {
                let of = |kind: Role| -> Vec<ExtrusionPath> {
                    let own = woven[layer].iter().filter(|line| line.role == kind);
                    own.cloned().collect()
                };
                let (body, own) = (of(Role::Support), of(Role::SupportInterface));
                for (lines, nozzle) in [(&body, 1 - dense), (&own, dense)] {
                    let width = [0.82, 0.42][nozzle];
                    assert!(!lines.is_empty(), "{what}, layer {layer}");
                    for line in lines {
                        // The body's by no choice of a filament, but asked
                        // for in this one all the same, and so by a mark.
                        let by = nozzle as u32 + 1;
                        let asked = match is_body(line) {
                            true => crate::made_for(line.part) == Some((by, true)),
                            false => line.part == by,
                        };
                        assert!(asked, "{what}, layer {layer}: {}", line.part);
                        assert_eq!(crate::is_stripe(line.part), is_body(line), "{what}");
                        assert!((line.flow.width - width).abs() < 1e-6, "{what}");
                        assert!((line.flow.height - 0.2).abs() < 1e-6, "{what}");
                    }
                }
                let share = plastic(&[body]) / plastic(&[own]);
                assert!((share - 1.0).abs() < 0.25, "{what}, layer {layer}: {share}");
            }
        }
    }
}

/// The loop round a contact is laid with the slab the contact is laid in.
#[test]
fn a_contacts_loop_is_as_high_as_its_slab() {
    let settings = SupportSettings {
        interface_loops: true,
        ..on()
    };
    let nozzles = two_nozzles(0, 15);
    let plain = by_nozzles(&mushroom(), &on(), &nozzles);
    let looped = by_nozzles(&mushroom(), &settings, &nozzles);
    assert_ne!(plain[8], looped[8]);
    for line in &looped[8] {
        assert_eq!(crate::made_for(line.part), Some((1, true)));
        assert!(
            (line.flow.height - 0.4).abs() < 1e-6,
            "{}",
            line.flow.height
        );
        assert!((line.flow.width - 0.82).abs() < 1e-6, "{}", line.flow.width);
    }
    for layer in (0..15).filter(|layer| *layer != 8) {
        assert_eq!(plain[layer], looped[layer], "layer {layer}");
    }
}

/// A top is ironed with as much plastic whichever nozzle lays it, and
/// however many layers in one are under it.
#[test]
fn ironing_a_slab_takes_no_more_than_ironing_a_layer() {
    let ironed = |settings: SupportSettings| SupportSettings {
        ironing: Some(SupportIroning {
            loops: false,
            flow: 0.1,
            spacing: 0.1,
            inset: 0.0,
            direction: 0.0,
        }),
        ..settings
    };
    let older = SupportSettings {
        style: Style::OlderTree(crate::OlderTree::Hybrid),
        ..tree()
    };
    for settings in [on(), tree(), older].map(ironed) {
        let taken = |by: usize| {
            let mut lines = by_nozzles(&mushroom(), &settings, &two_nozzles(by, 15));
            for layer in &mut lines {
                layer.retain(|line| line.role == Role::SupportIroning);
            }
            plastic(&lines)
        };
        let (large, fine) = (taken(0), taken(1));
        assert!(fine > 0.0, "{:?}", settings.style);
        assert!(
            (large / fine - 1.0).abs() < 0.1,
            "{:?}: {large} {fine}",
            settings.style
        );
    }
}

#[test]
fn a_rafts_lines_are_the_parts_own_nozzles() {
    let settings = SupportSettings {
        style: Style::Tree,
        ..rafted(3)
    };
    let raft = plan(&settings);
    let ground = raft.count();
    let layers = vec![vec![rect(0.0, 0.0, 10.0, 10.0)]; 6];
    let slices: Vec<&[ExPolygon]> = layers.iter().map(Vec::as_slice).collect();
    let none = Annotations::default();
    let middle = Point2::from_mm(0.0, 0.0);
    for (own, filament, width) in [(0, 1, 0.82), (1, 2, 0.42)] {
        let nozzles = two_nozzles(own, 6);
        let made = generate_with(
            &slices,
            middle,
            0.2,
            0.2,
            &settings,
            &none,
            Some(&raft),
            Some(&nozzles),
        )
        .unwrap();
        let lines = made.lines[..ground].iter().flatten();
        assert!(lines.clone().count() > 0);
        for line in lines {
            assert_eq!(made_for(line.part), Some((filament, true)));
            assert!(
                (line.flow.width - width).abs() < 1e-6,
                "{}",
                line.flow.width
            );
        }
    }
}

/// The length of a layer's lines of `role` with their middle at an x in
/// `within`.
fn laid_within(layer: &[ExtrusionPath], role: Role, within: std::ops::Range<f64>) -> f64 {
    (layer.iter().filter(|path| path.role == role))
        .flat_map(|path| path.points.windows(2))
        .filter(|pair| within.contains(&(unscaled(pair[0].x + pair[1].x) / 2.0)))
        .map(|pair| unscaled(pair[0].x - pair[1].x).hypot(unscaled(pair[0].y - pair[1].y)))
        .sum()
}

#[test]
fn supports_on_the_plate_alone_never_come_down_on_a_slope() {
    // A cap reaching from over a slope to past its foot. What the slope's
    // lower layers take from a column stays taken: it does not go on
    // beside the slope's edge, and has no dense foot there.
    let mut layers: Vec<Vec<ExPolygon>> = (0..25)
        .map(|layer| vec![rect(-10.0, 0.0, 20.0 - 0.75 * f64::from(layer), 20.0)])
        .collect();
    layers.extend(vec![vec![rect(-10.0, 0.0, -5.0, 20.0)]; 25]);
    layers.extend(vec![vec![rect(-10.0, 0.0, 40.0, 20.0)]; 4]);
    let plate = SupportSettings {
        interface_bottom_layers: 2,
        on_build_plate_only: true,
        ..on()
    };
    let found = supports(&layers, &plate);
    for (index, layer) in found.iter().enumerate().skip(1) {
        // Over the slope nothing, on any layer.
        let over = points(layer).filter(|(x, _)| *x < 19.0).count();
        assert_eq!(over, 0, "layer {index}");
        assert!(
            index > 47 || points(layer).any(|(x, _)| x > 30.0),
            "{index}"
        );
    }
    let dense = |layer: &Vec<ExtrusionPath>| layer.iter().any(|p| p.role == Role::SupportInterface);
    assert!(!found[1..40].iter().any(dense));
}

#[test]
fn a_long_step_beside_a_wall_is_too_small_to_support_and_a_fin_in_mid_air_is_not() {
    // A step 0.6 mm out along a 30 mm wall reaches nowhere, however long.
    let mut layers = vec![vec![rect(0.0, 0.0, 30.0, 10.0)]; 10];
    layers.extend(vec![vec![rect(0.0, 0.0, 30.0, 10.6)]; 3]);
    assert!(supports(&layers, &on()).iter().all(Vec::is_empty));
    // As thin a fin that starts with nothing under it is held up.
    let mut layers = vec![vec![rect(0.0, 0.0, 30.0, 10.0)]; 10];
    layers.extend(vec![
        vec![
            rect(0.0, 0.0, 30.0, 10.0),
            rect(0.0, 14.0, 8.0, 14.6)
        ];
        3
    ]);
    let found = supports(&layers, &on());
    assert!(laid_within(&found[8], Role::SupportInterface, -3.0..11.0) > 5.0);
}

/// What standing on its tip is held up of a ball 6 mm across, on the bed or
/// on a raft of `raft` layers.
fn ball_held(raft: Option<&Raft>) -> f64 {
    let ground = raft.map_or(0, Raft::count);
    let mut layers = vec![Vec::new(); ground];
    for step in 0..14 {
        let up = 0.2 + 0.2 * f64::from(step);
        let half = (3.0 * 3.0 - (3.0 - up) * (3.0 - up)).sqrt();
        layers.push(vec![rect(-half, -half, half, half)]);
    }
    let slices: Vec<&[ExPolygon]> = layers.iter().map(Vec::as_slice).collect();
    let annotations = Annotations::default();
    let settings = on();
    let job = Job {
        slices: &slices,
        first_layer_height: 0.2,
        layer_height: 0.2,
        settings: &settings,
        gap_above: 1,
        gap_below: 1,
        air: crate::air::Air::default(),
        bed: None,
        annotations: &annotations,
        raft,
        nozzles: None,
    };
    let (held, _) = overhangs(&job).unwrap();
    // Above where it hangs over by more than its angle allows.
    (held[ground + 5..].iter().flatten())
        .map(ExPolygon::area_mm2)
        .sum()
}

#[test]
fn what_stands_on_the_bed_is_no_tail() {
    // The bed holds it, however narrow its foot is; a raft's contact layer
    // does not (SupportMaterial.cpp `layer_id_start`).
    assert_eq!(ball_held(None), 0.0);
    let settings = SupportSettings {
        raft_layers: 3,
        ..on()
    };
    assert!(ball_held(Some(&plan(&settings))) > 5.0);
}

#[test]
fn a_tail_hanging_in_mid_air_is_held_at_every_step() {
    // A post, and beside it a spike that widens from its tip by 0.1 mm a
    // layer all round, too little to need support by its angle.
    let post = rect(0.0, 0.0, 10.0, 10.0);
    let mut layers = vec![vec![post.clone()]; 20];
    for step in 0..12 {
        let half = 1.0 + 0.1 * f64::from(step);
        let spike = rect(20.0 - half, 5.0 - half, 20.0 + half, 5.0 + half);
        layers.push(vec![post.clone(), spike]);
    }
    let slices: Vec<&[ExPolygon]> = layers.iter().map(Vec::as_slice).collect();
    let annotations = Annotations::default();
    let settings = on();
    let job = Job {
        slices: &slices,
        first_layer_height: 0.2,
        layer_height: 0.2,
        settings: &settings,
        gap_above: 1,
        gap_below: 1,
        air: crate::air::Air::default(),
        bed: None,
        annotations: &annotations,
        raft: None,
        nozzles: None,
    };
    let found = tails::find(&job, 0.42, &vec![Vec::new(); 32], |_| true).unwrap();
    // The post is no tail, being wider than 6 mm where it stands.
    assert!(found.slices[..20].iter().all(Vec::is_empty));
    assert!(found.slices[20..].iter().all(|tails| tails.len() == 1));
    let (held, _) = overhangs(&job).unwrap();
    // Its tip, a hair wider.
    assert!((held[20][0].area_mm2() - 2.04 * 2.04).abs() < 1e-3);
    // Every step, a ring 0.1 mm wide.
    for (layer, held) in held.iter().enumerate().take(32).skip(21) {
        let area: f64 = held.iter().map(ExPolygon::area_mm2).sum();
        assert!((0.8..2.0).contains(&area), "layer {layer}: {area}");
    }
}

#[test]
fn a_spread_support_is_dense_only_under_the_part() {
    // The cap's edge is at 20. Spread by 3 mm the body goes past it, but
    // the dense top does not, but for what is left of its last square.
    let spread = SupportSettings {
        expansion: 3.0,
        ..on()
    };
    let (plain, wide) = (supports(&mushroom(), &on()), supports(&mushroom(), &spread));
    for layer in [6, 7, 8] {
        let [a, b] = [&plain, &wide]
            .map(|found| laid_within(&found[layer], Role::SupportInterface, -40.0..40.0));
        assert!((a - b).abs() < 0.01 * a, "layer {layer}: {a} and {b}");
    }
    let reach = |found: &[Vec<ExtrusionPath>], layer: usize| {
        points(&found[layer])
            .map(|(x, _)| x)
            .fold(f64::MIN, f64::max)
    };
    assert!(reach(&wide, 7) > reach(&plain, 7) + 2.0);
    assert!((reach(&wide, 8) - reach(&plain, 8)).abs() < 1e-6);
}

#[test]
fn a_dense_foot_keeps_its_distance_from_what_stands_in_its_gap() {
    // A step, and on it a block whose lowest layer is wider than the rest:
    // that layer lies in the gap under the foot, which keeps off it by the
    // distance set, not only by the little of a layer it does not share.
    let mut layers = vec![vec![rect(-5.0, 0.0, 35.0, 20.0)]; 5];
    layers.push(vec![rect(0.0, 0.0, 12.0, 20.0)]);
    layers.extend(vec![vec![rect(0.0, 0.0, 10.0, 20.0)]; 15]);
    layers.extend(vec![vec![rect(0.0, 0.0, 30.0, 20.0)]; 4]);
    let settings = SupportSettings {
        interface_bottom_layers: 1,
        ..on()
    };
    let found = supports(&layers, &settings);
    let half = 0.5 * on().flow(0.2, false).unwrap().spacing;
    let nearest = (found[6].iter())
        .filter(|path| path.role == Role::SupportInterface)
        .flat_map(|path| &path.points)
        .map(|p| unscaled(p.x))
        .filter(|x| *x > 5.0)
        .fold(f64::MAX, f64::min);
    let kept = nearest - half - 12.0;
    assert!((settings.xy_distance - 0.02..1.0).contains(&kept), "{kept}");
}

#[test]
fn a_column_does_not_creep_over_its_grid_through_a_gap() {
    // A cap whose edge is on a line of the grid, over two blocks that come
    // together towards that line and leave 0.1 mm between them just past
    // it. The column's corner there must not come out longer than it was
    // and take in the squares behind the blocks.
    let settings = on();
    let flow = settings.flow(0.2, false).unwrap();
    let edge = 3.0 * (flow.spacing + settings.base_spacing);
    let beyond = edge + 0.02;
    let blocks = vec![
        shape(&[(-5.05, beyond - 5.0), (-0.05, beyond), (-5.05, beyond)]),
        shape(&[(5.05, beyond - 5.0), (5.05, beyond), (0.05, beyond)]),
    ];
    let mut layers = vec![blocks; 10];
    layers.extend(vec![Vec::new(); 10]);
    layers.extend(vec![vec![rect(-4.0, edge - 6.0, 4.0, edge - 0.05)]; 3]);
    let found = supports(&layers, &settings);
    for (index, layer) in found.iter().enumerate().take(18).skip(1) {
        let furthest = points(layer).map(|(_, y)| y).fold(f64::MIN, f64::max);
        // The foot on the blocks alone reaches a line past what it carries.
        let reach = if index == 11 { flow.width } else { 0.01 };
        assert!(
            furthest < edge + reach,
            "layer {index}: {furthest} and {edge}"
        );
        assert!(!layer.is_empty(), "layer {index}");
    }
}

#[test]
fn a_snug_supports_top_is_widened_where_its_column_goes_on_beside_it() {
    // Two caps side by side, one five layers over the other.
    let mut layers = vec![Vec::new(); 20];
    layers.extend(vec![vec![rect(0.0, 0.0, 10.0, 10.0)]; 5]);
    layers.extend(vec![vec![rect(0.0, 0.0, 20.0, 10.0)]; 3]);
    let found = supports(&layers, &snug());
    let reach = |layer: usize| {
        (found[layer].iter())
            .filter(|path| path.role == Role::SupportInterface)
            .flat_map(|path| path.points.iter())
            .map(|p| unscaled(p.x))
            .fold(f64::MIN, f64::max)
    };
    // The low cap's own top is as wide as the dense layer under it.
    assert!(reach(18) > 10.2, "{} and {}", reach(18), reach(17));
    assert!(
        (reach(18) - reach(17)).abs() < 0.05,
        "{} {}",
        reach(18),
        reach(17)
    );
}

#[test]
fn what_bridges_is_left_without_support_unless_it_is_asked_for() {
    // A deck between two posts, 12 mm apart, and a shelf past the second.
    let posts = vec![rect(0.0, 0.0, 5.0, 10.0), rect(17.0, 0.0, 22.0, 10.0)];
    let mut layers = vec![posts; 20];
    layers.extend(vec![vec![rect(0.0, 0.0, 32.0, 10.0)]; 4]);
    let mut bridges = vec![Vec::new(); 24];
    bridges[20] = vec![rect(5.0, 0.0, 17.0, 10.0)];
    let mut enforcers = vec![Vec::new(); 24];
    enforcers[20] = vec![rect(8.0, 2.0, 14.0, 8.0)];
    for settings in [on(), snug(), tree(), older("tree_slim")] {
        let under = |found: &Annotations, x0: f64, x1: f64| {
            let lines = annotated(&layers, &settings, found);
            (lines[10..19].iter().flatten())
                .flat_map(|line| &line.points)
                .filter(|p| (x0..x1).contains(&unscaled(p.x)))
                .count()
        };
        let bridged = Annotations {
            bridges: bridges.clone(),
            ..Annotations::default()
        };
        assert!(under(&Annotations::default(), 6.0, 16.0) > 0);
        assert_eq!(under(&bridged, 6.0, 16.0), 0, "{:?}", settings.style);
        assert!(under(&bridged, 23.0, 33.0) > 0);
        let asked = Annotations {
            enforcers: enforcers.clone(),
            ..bridged
        };
        assert!(under(&asked, 6.0, 16.0) > 0, "{:?}", settings.style);
    }
}

/// The walls that bridge are taken off as wide as they are laid, which
/// leaves some hundredths of a mm along the edge of a deck.
#[test]
fn nothing_goes_under_the_hair_bridges_leave_of_an_edge() {
    let (sin, cos) = 30.0_f64.to_radians().sin_cos();
    let turned = |x0: f64, y0: f64, x1: f64, y1: f64| {
        let mut area = rect(x0, y0, x1, y1);
        for p in &mut area.contour.points {
            let (x, y) = (unscaled(p.x), unscaled(p.y));
            *p = Point2::from_mm(cos * x - sin * y, sin * x + cos * y);
        }
        area
    };
    let posts = vec![
        turned(-12.0, -12.0, -5.0, 12.0),
        turned(5.0, -12.0, 12.0, 12.0),
    ];
    let mut layers = vec![posts; 20];
    layers.extend(vec![vec![turned(-12.0, -12.0, 12.0, 12.0)]; 4]);
    let mut most = vec![Vec::new(); 24];
    most[20] = vec![turned(-5.0, -11.975, 5.0, 11.975)];
    assert!(!supports(&layers, &on()).iter().all(Vec::is_empty));
    let left = Annotations {
        bridges: most,
        ..Annotations::default()
    };
    let laid = annotated(&layers, &on(), &left);
    assert!(laid.iter().all(Vec::is_empty));
}

#[test]
fn a_thin_strip_held_at_both_ends_is_no_cantilever() {
    // Half a millimetre wide and 14 mm long: from one post to another, and
    // from one post out into the air.
    let strip = |second: bool| {
        let mut posts = vec![rect(0.0, 0.0, 5.0, 10.0)];
        if second {
            posts.push(rect(19.0, 0.0, 24.0, 10.0));
        }
        let mut layers = vec![posts.clone(); 10];
        posts.push(rect(5.0, 4.0, 19.0, 4.5));
        layers.extend(vec![edge_clip::union_ex(&posts).unwrap(); 3]);
        supports(&layers, &on())
    };
    assert!(strip(true).iter().all(Vec::is_empty));
    assert!(!strip(false).iter().all(Vec::is_empty));
}
