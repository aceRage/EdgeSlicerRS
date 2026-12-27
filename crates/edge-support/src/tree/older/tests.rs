use std::collections::VecDeque;

use edge_extrusion::Flow;
use edge_geom::{ExPolygon, Point2, Polygon, unscaled};

use super::contacts::{Layout, corners, evenly, grid, turned_grid};
use super::draw::{Body, Drawn, draw, hold_holes, largest, meets};
use super::nodes::{
    Node, Nodes, Rules, a_step_off, crosses, drop, middle_of, smooth, spanning_tree,
};
use super::space::{Space, along, apart2, move_out, onto, within};
use super::thicknesses;
use crate::tree::overhangs::{Overhangs, detect_typed};
use crate::{Annotations, Interlock, Job, SupportSettings};

fn at(x: f64, y: f64) -> Point2 {
    Point2::from_mm(x, y)
}

fn ring(corners: &[(f64, f64)]) -> Polygon {
    Polygon {
        points: corners.iter().map(|&(x, y)| at(x, y)).collect(),
    }
}

fn square(side: f64) -> ExPolygon {
    let half = side / 2.0;
    ExPolygon {
        contour: ring(&[(-half, -half), (half, -half), (half, half), (-half, half)]),
        holes: Vec::new(),
    }
}

fn rules(has_roofs: bool) -> Rules {
    Rules {
        slim: true,
        strong: false,
        on_bed_only: false,
        base_radius: 1.0,
        growth: 0.1,
        lean: 1.0,
        walls: 0,
        line_width: 0.4,
        layer_height: 0.2,
        has_roofs,
        heights: vec![0.2; 8],
        tops: (1..9).map(|layer| f64::from(layer) * 0.2).collect(),
    }
}

/// `calc_radius`: 45 degrees to the branch's own radius, then by its angle,
/// from 0.4 to 10 mm; under a dense layer never less than its own.
#[test]
fn a_branch_widens_from_its_tip() {
    let close = |found: f64, wanted: f64| assert!((found - wanted).abs() < 1e-9, "{found}");
    let bare = rules(false);
    close(bare.radius(0.2), 0.4);
    close(bare.radius(0.7), 0.7);
    close(bare.radius(11.0), 2.0);
    close(bare.radius(500.0), 10.0);
    close(rules(true).radius(0.2), 1.0);
}

/// Of the two ends as near to the middle one the tree takes both, and of
/// two ways of the same length the one from the point further left.
#[test]
fn neighbours_are_joined_by_the_shortest_tree() {
    let row = [at(0.0, 0.0), at(1.0, 0.0), at(2.0, 0.0), at(2.0, 5.0)];
    assert_eq!(
        spanning_tree(&row),
        vec![vec![1], vec![0, 2], vec![1, 3], vec![2]]
    );
    let corners = [at(0.0, 0.0), at(0.0, 1.0), at(1.0, 0.0), at(1.0, 1.0)];
    assert_eq!(
        spanning_tree(&corners),
        vec![vec![1, 2], vec![0, 3], vec![0], vec![1]]
    );
    assert_eq!(spanning_tree(&row[..1]), vec![Vec::<usize>::new()]);
}

#[test]
fn a_line_through_the_part_is_seen() {
    let part = [square(4.0)];
    let crosses = |a, b| crosses(&part, a, b).unwrap();
    assert!(crosses(at(-5.0, 0.0), at(5.0, 0.0)));
    assert!(crosses(at(0.0, 0.0), at(5.0, 0.0)));
    assert!(!crosses(at(-5.0, 3.0), at(5.0, 3.0)));
    // One wholly within is cut by it as much.
    assert!(crosses(at(-1.0, 0.0), at(1.0, 0.0)));
}

/// As the reference's slicer answers for the same square (its
/// `intersection_ln`, Clipper2 3.0.0, the line asked for from its second end).
#[test]
fn a_line_along_an_edge_is_in_the_part_by_its_side_and_its_ends() {
    let part = [square(4.0)];
    let crosses = |a, b| crosses(&part, a, b).unwrap();
    // Below, never; on the left between two corners.
    assert!(!crosses(at(-1.0, -2.0), at(1.0, -2.0)));
    assert!(crosses(at(-2.0, -1.0), at(-2.0, 1.0)));
    // On the right only up to the corner.
    assert!(!crosses(at(2.0, -1.0), at(2.0, 1.0)));
    assert!(crosses(at(2.0, 2.0), at(2.0, -1.0)));
    // Above, by which end it is asked from.
    assert!(!crosses(at(-2.0, 2.0), at(1.0, 2.0)));
    assert!(crosses(at(1.0, 2.0), at(-2.0, 2.0)));
}

/// A tip on a slanting edge, as whole units allow, 0.6 of one within: the
/// way out of the part is cut where it ends on another unit than it begins.
#[test]
fn a_tip_less_than_a_unit_within_the_part_is_in_it() {
    let unit = |x: i64, y: i64| Point2 { x, y };
    let part = [ExPolygon {
        contour: Polygon {
            points: vec![
                unit(10_483_229, 2_569_038),
                unit(9_767_780, 2_865_384),
                unit(9_000_000, 0),
            ],
        },
        holes: Vec::new(),
    }];
    let tip = unit(10_421_119, 2_594_764);
    assert!(crosses(&part, tip, unit(10_586_966, 3_854_519)).unwrap());
    assert!(
        !crosses(
            &part,
            unit(10_421_119, 2_594_765),
            unit(10_586_966, 3_854_519)
        )
        .unwrap()
    );
}

/// Tips 0.2 mm apart on layers of 0.2 mm, which branches at 45 degrees move
/// by in one: less than a step where the layer comes out a hair thicker.
#[test]
fn a_layer_is_as_thick_as_what_lies_between_its_ends() {
    let (thick, tops) = thicknesses([0.2; 40].into_iter(), 0.5);
    assert_eq!(thick[0], 0.2);
    assert_eq!(thick[2], (0.2 + 0.2 + 0.2) - (0.2 + 0.2));
    assert!((tops[39] - 8.5).abs() < 1e-9);
    assert!(thick.iter().any(|thick| *thick > 0.2) && thick.iter().any(|thick| *thick < 0.2));
    let (a, b) = (at(0.0, 0.0), at(0.0, 0.2));
    let lean = 45.0f64.to_radians().tan();
    for thick in thick {
        assert_eq!(
            apart2(a, b) < (lean * thick).powi(2),
            thick > 0.2,
            "{thick}"
        );
        // A float falls short of it all the same.
        assert!(!a_step_off(a, b, lean * thick));
    }
}

#[test]
fn points_lie_along_an_outline_and_at_its_corners() {
    let side = square(4.0).contour;
    assert_eq!(corners(&side).count(), 4);
    // Eight sides turn by 45 degrees each, which is no corner.
    let round: Vec<(f64, f64)> = (0..12)
        .map(|step| (f64::from(step) * std::f64::consts::TAU / 12.0).sin_cos())
        .collect();
    assert_eq!(corners(&ring(&round)).count(), 0);
    let found = evenly(&side, 3e6);
    let wanted = [
        at(-2.0, -2.0),
        at(1.0, -2.0),
        at(2.0, 0.0),
        at(1.0, 2.0),
        at(-2.0, 2.0),
        at(-2.0, -1.0),
    ];
    assert_eq!(found, wanted);
    // The step is no whole number of units.
    assert_eq!(evenly(&side, 1e6 + 0.6)[3], at(1.000_002, -2.0));
}

#[test]
fn a_branch_is_moved_out_of_the_part_as_far_as_it_may_go() {
    let part = [square(4.0)];
    let mut near = at(1.8, 0.0);
    assert!(move_out(&part, &mut near, 0.1, 1.0).unwrap());
    assert!(unscaled(near.x) > 2.0 && near.y == 0, "{near:?}");
    let mut deep = at(0.5, 0.0);
    assert!(!move_out(&part, &mut deep, 0.1, 1.0).unwrap());
    let mut clear = at(3.0, 0.0);
    assert!(move_out(&part, &mut clear, 0.1, 1.0).unwrap());
    assert_eq!(clear, at(3.0, 0.0));
    assert_eq!(onto(&part, at(5.0, 1.0)), at(2.0, 1.0));
    // With no part there is nothing to go to, not the bed's origin.
    assert_eq!(onto(&[], at(5.0, 1.0)), at(5.0, 1.0));
    assert_eq!(along(at(3.0, 4.0), 10.0), at(6.0, 8.0));
}

#[test]
fn an_areas_middle_goes_by_its_weight() {
    // A point more on one side does not move it.
    let area = ExPolygon {
        contour: ring(&[(0.0, 0.0), (1.0, 0.0), (4.0, 0.0), (4.0, 2.0), (0.0, 2.0)]),
        holes: Vec::new(),
    };
    assert_eq!(middle_of(&area), at(2.0, 1.0));
}

fn node(position: Point2, parent: Option<usize>, child: Option<usize>) -> Node {
    Node {
        position,
        over: 0,
        drop: 0.0,
        roofs: 0,
        to_bed: true,
        parent,
        parents: Vec::new(),
        child,
        merged: VecDeque::new(),
        movement: at(0.0, 0.0),
        height: 0.2,
        radius: 1.0,
        reach: 0.0,
        area: false,
        overhang: square(1.0),
        sharp_tail: false,
        valid: true,
        done: false,
    }
}

/// A branch with a step in it comes out all but straight, its ends where
/// they were.
#[test]
fn a_branch_is_straightened_between_its_ends() {
    let steps = [0.0, 0.0, 0.0, 4.0, 4.0];
    let count = steps.len();
    let mut nodes = Nodes {
        all: (steps.iter().enumerate())
            .map(|(layer, x)| {
                let over = (layer + 1 < count).then_some(layer + 1);
                node(at(*x, 0.0), over, layer.checked_sub(1))
            })
            .collect(),
        by_layer: (0..count).map(|layer| vec![layer]).collect(),
    };
    smooth(&mut nodes);
    for (layer, node) in nodes.all.iter().enumerate() {
        let x = unscaled(node.position.x);
        assert!((x - layer as f64).abs() < 0.001, "layer {layer} at {x}");
    }
    let leans = unscaled(nodes.all[2].movement.x);
    assert!((leans - 1.0).abs() < 0.001, "{leans}");
}

/// A hole in a hollow body goes on in the one under it, a quarter of a line
/// wider all round, and on down from there.
#[test]
fn a_hole_goes_on_down_in_the_body_under_it() {
    let body = |area: ExPolygon| Drawn {
        base: vec![Body {
            area,
            wide: false,
            leans: false,
        }],
        ..Drawn::default()
    };
    let mut hollow = square(10.0);
    let mut hole = square(2.0).contour;
    hole.points.reverse();
    hollow.holes.push(hole);
    let mut layers = vec![body(square(10.0)), body(square(10.0)), body(hollow)];
    let space = Space::new(&[&[], &[], &[]], vec![0.2; 3], 0.3).unwrap();
    hold_holes(&mut layers, &space, 0.4).unwrap();
    let area = |layer: usize| -> f64 {
        layers[layer]
            .base
            .iter()
            .map(|body| body.area.area_mm2())
            .sum()
    };
    for (layer, side) in [(2, 2.0), (1, 2.2), (0, 2.4)] {
        let wanted = 100.0 - side * side;
        // The corners are cut a hair.
        assert!((area(layer) - wanted).abs() < 0.05, "{}", area(layer));
    }
}

fn moved(area: &ExPolygon, x: f64, y: f64) -> ExPolygon {
    let mut area = area.clone();
    let by = at(x, y);
    for ring in std::iter::once(&mut area.contour).chain(&mut area.holes) {
        for point in &mut ring.points {
            (point.x, point.y) = (point.x + by.x, point.y + by.y);
        }
    }
    area
}

/// `draw_circles`, "if roof1 interface is inside a hole, need to expand the
/// interface": a dense area in a hole is made as large as it, up to the
/// others in it, and stays where it is.
#[test]
fn a_dense_area_in_a_hole_fills_it() {
    let mut hollow = square(20.0);
    let mut hole = square(6.0).contour;
    hole.points.reverse();
    hollow.holes.push(hole);
    // What parts the hole in two, and an area in each half, the one up
    // against the hole's outline.
    let bar = ExPolygon {
        contour: ring(&[(-0.5, -3.0), (0.5, -3.0), (0.5, 3.0), (-0.5, 3.0)]),
        holes: Vec::new(),
    };
    let (left, right) = (
        moved(&square(1.0), -1.5, 0.0),
        moved(&square(1.0), 2.5, 0.0),
    );
    let space = Space::new(&[&[], &[]], vec![0.2; 2], 0.3).unwrap();
    for (lowest, far) in [
        ([left.clone(), right.clone()], -1.0),
        ([right.clone(), left.clone()], 1.0),
    ] {
        let body = |area: ExPolygon| Body {
            area,
            ..Body::default()
        };
        let mut layers = vec![
            Drawn {
                base: vec![body(square(20.0))],
                ..Drawn::default()
            },
            Drawn {
                base: vec![body(hollow.clone())],
                roofs: vec![bar.clone()],
                lowest_roofs: lowest.to_vec(),
                ..Drawn::default()
            },
        ];
        hold_holes(&mut layers, &space, 0.4).unwrap();
        let found = &layers[1].lowest_roofs;
        assert_eq!(found.len(), 2);
        assert!((found[0].area_mm2() - 15.0).abs() < 1e-3);
        assert!(within(&found[..1], at(2.9 * far, 2.9)));
        assert_eq!(found[1], lowest[1]);
    }
}

/// What else stands in the hole keeps its place: the dense area grows up to
/// it, not over it.
#[test]
fn a_dense_area_grows_round_a_body_in_its_hole() {
    let mut hollow = square(20.0);
    let mut hole = square(6.0).contour;
    hole.points.reverse();
    hollow.holes.push(hole);
    let post = moved(&square(2.0), 1.0, 0.0);
    let space = Space::new(&[&[], &[]], vec![0.2; 2], 0.3).unwrap();
    let body = |area: ExPolygon| Body {
        area,
        ..Body::default()
    };
    let mut layers = vec![
        Drawn {
            base: vec![body(square(20.0))],
            ..Drawn::default()
        },
        Drawn {
            base: vec![body(hollow), body(post.clone())],
            lowest_roofs: vec![moved(&square(1.0), -1.5, 0.0)],
            ..Drawn::default()
        },
    ];
    hold_holes(&mut layers, &space, 0.4).unwrap();
    let found = &layers[1].lowest_roofs;
    let area: f64 = found.iter().map(ExPolygon::area_mm2).sum();
    assert!((area - 32.0).abs() < 1e-3, "{area}");
    assert!(!within(found, at(1.0, 0.0)));
}

/// `make_perimeter_and_infill` with no walls: what lies beyond the first or
/// the last of an area's lines has a wall round it, where it is wide enough
/// for one.
#[test]
fn what_the_lines_do_not_reach_has_a_wall_round_it() {
    let settings = SupportSettings {
        angle: 0.0,
        ..SupportSettings::default()
    };
    let flow = Flow::new(0.42, 0.2, 0.4).unwrap();
    // The lines are 5 mm apart with one through the middle.
    let walls = |radius: f64, up: f64| {
        let corners: Vec<(f64, f64)> = (0..60)
            .map(|at| {
                let angle = std::f64::consts::TAU * (f64::from(at) + 0.5) / 60.0;
                (radius * angle.cos(), radius * angle.sin() + up)
            })
            .collect();
        let area = [ExPolygon {
            contour: ring(&corners),
            holes: Vec::new(),
        }];
        let mut out = Vec::new();
        super::infilled(&area, &settings, 5.0, &flow, &mut out).unwrap();
        let (walls, lines): (Vec<_>, Vec<_>) = out.into_iter().partition(|p| p.goes_round());
        assert!(!lines.is_empty());
        walls
    };
    assert!(walls(13.0, 0.0).is_empty());
    let walls = walls(13.0, 1.3);
    assert_eq!(walls.len(), 1);
    // The lowest line is at -10 mm and the disc ends at -11.7 mm.
    let ys = || walls[0].points.iter().map(|p| unscaled(p.y));
    let (low, high) = (ys().fold(0.0, f64::min), ys().fold(-20.0, f64::max));
    assert!((-11.5..-11.4).contains(&low), "{low}");
    assert!((-10.5..-10.4).contains(&high), "{high}");
}

/// `draw_circles` puts a hole on its way down into the first body that takes
/// it, which may not be the one it is over. It is laid all the same.
#[test]
fn a_hole_beside_its_body_is_laid_by_itself() {
    let mut body = square(4.0);
    let mut far = moved(&square(2.0), 10.0, 0.0).contour;
    far.points.reverse();
    let mut near = square(1.0).contour;
    near.points.reverse();
    body.holes = vec![near.clone(), far];
    let found = super::with_strays(&body).unwrap();
    assert_eq!(found.len(), 2);
    assert!((found[0].area_mm2() - 15.0).abs() < 1e-6 && found[0].holes.len() == 1);
    assert!((found[1].area_mm2() - 4.0).abs() < 1e-6 && found[1].holes.is_empty());
    body.holes = vec![near];
    assert_eq!(super::with_strays(&body).unwrap(), [body]);
}

/// Where every hole reaches into the body, what of one lies in a notch of the
/// body's outline is left empty as well; where one does not, that is laid,
/// and so is what two holes have in common (`c2_offset_as_group`).
#[test]
fn what_of_a_hole_is_beside_the_body_is_laid_with_a_hole_that_is_all_beside_it() {
    let backwards = |mut ring: Polygon| {
        ring.points.reverse();
        ring
    };
    // A notch 2 mm wide and 5 mm deep from above, in 10 mm by 10 mm.
    let corners = [(-5.0, -5.0), (5.0, -5.0), (5.0, 5.0), (1.0, 5.0)];
    let notch = [(1.0, 0.0), (-1.0, 0.0), (-1.0, 5.0), (-5.0, 5.0)];
    let mut body = ExPolygon {
        contour: ring(&[corners, notch].concat()),
        holes: Vec::new(),
    };
    // Across the notch, and one that shares 1 mm by 1 mm with it.
    let across = backwards(ring(&[(-3.0, 2.0), (3.0, 2.0), (3.0, 4.0), (-3.0, 4.0)]));
    let shares = backwards(ring(&[(2.0, 1.0), (4.0, 1.0), (4.0, 3.0), (2.0, 3.0)]));
    body.holes = vec![across, shares];
    assert_eq!(super::with_strays(&body).unwrap(), [body.clone()]);
    let far = backwards(moved(&square(2.0), 10.0, 0.0).contour);
    body.holes.push(far);
    let found = super::with_strays(&body).unwrap();
    let laid: f64 = found.iter().map(ExPolygon::area_mm2).sum();
    // 90 of the body less 8 and 4 of the holes in it, of which 1 is in both
    // and laid with the body; 4 in the notch; and 4 far off.
    assert!(
        (laid - (90.0 - 8.0 - 4.0 + 2.0 + 4.0 + 4.0)).abs() < 1e-6,
        "{laid}"
    );
}

/// Draws one area of support on the topmost of some layers.
fn drawn(slices: &[&[ExPolygon]], settings: &SupportSettings, node: Node) -> Drawn {
    drawn_beside(slices, settings, node, &[])
}

/// The same with slices of the part that are sharp tails on that layer.
fn drawn_beside(
    slices: &[&[ExPolygon]],
    settings: &SupportSettings,
    node: Node,
    tails: &[ExPolygon],
) -> Drawn {
    let rules = rules(false);
    let job = Job {
        slices,
        first_layer_height: 0.2,
        layer_height: 0.2,
        settings,
        gap_above: 1,
        gap_below: 1,
        air: crate::air::Air::even(slices.len(), 1, 1),
        bed: None,
        annotations: &Annotations::default(),
        raft: None,
        nozzles: None,
    };
    let space = Space::new(slices, vec![0.2; slices.len()], settings.xy_distance).unwrap();
    let mut nodes = Nodes {
        all: vec![node],
        by_layer: vec![Vec::new(); slices.len()],
    };
    nodes.by_layer[slices.len() - 1].push(0);
    let mut held = vec![Overhangs::default(); slices.len()];
    held[slices.len() - 1].narrow = tails.to_vec();
    let mut layers = draw(&job, slices, &rules, &space, &nodes, &nodes, &held).unwrap();
    layers.pop().unwrap()
}

fn wide_node(overhang: ExPolygon) -> Node {
    Node {
        area: true,
        overhang,
        ..node(at(0.0, 0.0), None, None)
    }
}

/// `draw_circles`: beside the layer under it a body keeps 0.2 mm, cut off
/// square at the corners (`SUPPORT_SURFACES_OFFSET_PARAMETERS`); and what
/// of a layer sticks out by next to nothing is no top to stand on.
#[test]
fn a_body_keeps_clear_of_the_layer_under_it() {
    let settings = SupportSettings {
        xy_distance: 0.0,
        interface_bottom_layers: 1,
        ..SupportSettings::default()
    };
    let (post, slimmer) = (vec![square(10.0)], vec![square(9.9)]);
    let slices: Vec<&[ExPolygon]> = vec![&post, &post, &slimmer, &slimmer];
    let found = drawn(&slices, &settings, wide_node(square(30.0)));
    assert!(found.floors.is_empty());
    let hole = 900.0 - found.base[0].area.area_mm2();
    // 10.3 mm across, less 3 - 2 * sqrt(2) times 0.2 * 0.2 at each corner.
    assert!((hole - (106.09 - 0.027452)).abs() < 1e-3, "{hole}");
    let slices: Vec<&[ExPolygon]> = vec![&post, &post, &[], &[]];
    let found = drawn(&slices, &settings, wide_node(square(30.0)));
    assert!((found.floors[0].area_mm2() - 100.0).abs() < 0.01);
}

/// `get_trim_support_regions`: beside a slice that is a sharp tail a body
/// keeps 0.2 mm too, whatever it is asked to keep from the part.
#[test]
fn a_body_keeps_clear_of_a_sharp_tail_beside_it() {
    let settings = SupportSettings {
        xy_distance: 0.0,
        ..SupportSettings::default()
    };
    let (tail, wall) = (square(2.0), moved(&square(2.0), 8.0, 0.0));
    let layer = vec![tail.clone(), wall];
    let slices: Vec<&[ExPolygon]> = vec![&[], &[], &layer];
    let left = |tails: &[ExPolygon]| {
        let found = drawn_beside(&slices, &settings, wide_node(square(30.0)), tails);
        900.0 - found.base[0].area.area_mm2()
    };
    let near = left(&[]);
    // Four sides of 2 mm by 0.2 and the corners between them, cut off square.
    let kept = left(&[tail]) - near;
    assert!(
        (kept - (4.0 * 2.0 * 0.2 + 0.16 - 0.027452)).abs() < 1e-3,
        "{near} {kept}"
    );
}

/// `Generator::Generator`: what the tips of lightning's branches hold up is
/// worked out in floats. In doubles it is a unit less.
#[test]
fn how_far_a_tip_holds_up_is_worked_out_in_floats() {
    let line = Flow::new(0.42, 0.2, 0.4).unwrap();
    assert_eq!(
        super::held_by_a_tip(0.45, line.float_spacing(), 2.0),
        1_418_382
    );
    // Never sparser than 15 %.
    assert_eq!(
        super::held_by_a_tip(0.45, line.float_spacing(), 50.0),
        3_000_000
    );
}

/// An area that took in branches is woven by how deep its dense layers are,
/// not by how far down the branches were.
#[test]
fn an_area_is_woven_by_the_dense_layers_over_it() {
    let settings = SupportSettings {
        interface_top_layers: 4,
        interlock: Some(Interlock {
            layers: 3,
            lines: 4,
        }),
        ..SupportSettings::default()
    };
    let slices: Vec<&[ExPolygon]> = vec![&[]; 3];
    let own = Node {
        over: 7,
        roofs: 2,
        ..wide_node(square(8.0))
    };
    let found = drawn(&slices, &settings, own);
    let sizes: Vec<bool> = found.under.iter().map(|area| !area.is_empty()).collect();
    assert_eq!(sizes, [false, true, false]);
}

/// The grid of tips lies over what the model takes up, not over what its
/// layers do (`PrintObject::bounding_box`).
#[test]
fn the_grid_of_tips_goes_by_the_models_size() {
    let layer = [square(10.0)];
    let space = Space::new(&[&layer], vec![0.2], 0.3).unwrap();
    let layout = Layout {
        apart: 5.0,
        bridge: 0.0,
        hybrid: false,
        roofs: 0,
        gap: 0.2,
    };
    let half = 5_000_000;
    let by_layers = turned_grid([-half, -half, half, half], half);
    assert_eq!(grid(&space, &layout, None), by_layers);
    let wide = turned_grid([-half - 1000, -half, half + 1000, half], half);
    let size = Point2 {
        x: 2 * half + 2001,
        y: 2 * half,
    };
    assert_eq!(grid(&space, &layout, Some(size)), wide);
    assert_ne!(wide, by_layers);
}

/// `generate_contact_points`: the grid's steps are in whole units, so that
/// neighbours are as far apart to the last one as they are there.
#[test]
fn the_grid_of_tips_is_in_whole_units() {
    let half = 15_000_000;
    let grid = turned_grid([-half, -half, half, half], 5_000_000);
    // Half the turned box is 19 526 856.7 units, which are cut to whole ones.
    assert_eq!((grid[0].x, grid[0].y), (-9_900_243, -14_275_003));
    assert_eq!((grid[1].x, grid[1].y), (-11_773_276, -9_639_084));
}

/// `detect_overhangs`: the overhangs are clipped once more where bridges may
/// be of some length, and a hole's outline then begins a corner further on.
#[test]
fn tips_round_a_post_begin_where_the_last_clipping_leaves_off() {
    let (post, cap) = (vec![square(10.0)], vec![square(30.0)]);
    let slices: Vec<&[ExPolygon]> = vec![&post, &post, &post, &cap];
    let start = |max_bridge_length: f64| {
        let settings = SupportSettings {
            enabled: true,
            max_bridge_length,
            ..SupportSettings::default()
        };
        let job = Job {
            slices: &slices,
            first_layer_height: 0.2,
            layer_height: 0.2,
            settings: &settings,
            gap_above: 1,
            gap_below: 1,
            air: crate::air::Air::default(),
            bed: None,
            annotations: &Annotations::default(),
            raft: None,
            nozzles: None,
        };
        let held = detect_typed(&job).unwrap();
        held[3].areas[0].holes[0].points[0]
    };
    let (clipped, plain) = (start(10.0), start(0.0));
    assert_eq!((clipped.x, clipped.y), (-5_332_856, -5_137_873));
    assert_eq!((plain.x, plain.y), (-5_137_873, -5_332_856));
}

/// `drop_nodes`: a branch under the start of something thin goes straight
/// down for its first 3 mm, whatever others are near it.
#[test]
fn a_branch_under_a_sharp_tail_goes_straight_down_at_first() {
    let layers = 60;
    let rules = Rules {
        heights: vec![0.2; layers],
        tops: (1..=layers).map(|layer| layer as f64 * 0.2).collect(),
        ..rules(false)
    };
    let slices: Vec<&[ExPolygon]> = vec![&[]; layers];
    let space = Space::new(&slices, vec![0.2; layers], 0.3).unwrap();
    let fallen = |sharp_tail: bool| {
        let pair = [-3.0, 3.0].map(|x| Node {
            sharp_tail,
            ..node(at(x, 0.0), None, None)
        });
        let mut nodes = Nodes {
            all: pair.to_vec(),
            by_layer: vec![Vec::new(); layers],
        };
        nodes.by_layer[layers - 1] = vec![0, 1];
        drop(&mut nodes, &space, &rules).unwrap();
        // How far from the middle on each layer, from the top.
        (nodes.by_layer.iter().rev())
            .map(|own| {
                (own.iter()
                    .map(|at| unscaled(nodes.all[*at].position.x).abs()))
                .sum()
            })
            .collect::<Vec<f64>>()
    };
    let (tail, other) = (fallen(true), fallen(false));
    assert!(other[1] < 5.9, "{other:?}");
    assert!(tail[..15].iter().all(|both| *both == 6.0), "{tail:?}");
    assert!(tail[17] < 5.9, "{tail:?}");
}

/// The gap over a support is a float there, and so is how far a branch
/// moves from its first layer on.
#[test]
fn a_branch_moves_at_first_by_the_gap_as_a_float() {
    let rules = rules(true);
    assert_eq!(rules.gap(4, 0.2), (1, f64::from(0.2f32)));
    assert_eq!(rules.gap(4, 0.4), (2, 0.2));
    assert_eq!(rules.gap(4, 0.0), (0, 0.0));
}

/// Steps are rounded to whole units, not cut: neighbours are all as near to
/// each other, and the last unit says which of them join.
#[test]
fn a_step_is_rounded_to_whole_units() {
    let aside = Point2 {
        x: 200_000,
        y: -100_000,
    };
    // 89 442.7 by 44 721.4.
    let step = along(aside, 0.1);
    assert_eq!((step.x, step.y), (89_443, -44_721));
}

/// A point on an outline is within it (`is_inside_ex`).
#[test]
fn an_outline_is_within_what_it_goes_round() {
    let mut area = square(4.0);
    area.holes.push(square(1.0).contour);
    let area = [area];
    assert!(within(&area, at(2.0, 1.0)) && within(&area, at(0.5, 0.0)));
    assert!(!within(&area, at(2.1, 1.0)) && !within(&area, at(0.4, 0.0)));
}

/// `ExPolygon::overlaps`: a body beside a leaning branch that went into the
/// dense layers is as much a part of it as one under it.
#[test]
fn a_body_meets_what_it_shares_an_edge_with() {
    let beside = |x: f64| {
        let mut area = square(4.0);
        for point in &mut area.contour.points {
            point.x += edge_geom::scaled(x);
        }
        [area]
    };
    let body = square(4.0);
    assert!(meets(&body, &beside(0.0)).unwrap());
    assert!(meets(&body, &beside(3.0)).unwrap());
    assert!(meets(&body, &beside(4.0)).unwrap());
    assert!(!meets(&body, &beside(4.001)).unwrap());
    assert!(!meets(&body, &[]).unwrap());
    // One wholly round the other, either way.
    assert!(meets(&body, &[square(1.0)]).unwrap());
    assert!(meets(&body, &[square(9.0)]).unwrap());
}

/// `avoid_object_remove_extra_small_parts` goes by a float: of two as large
/// the first is kept if a float holds their size, or else, where it is
/// rounded down, the last.
#[test]
fn a_branch_cut_in_two_goes_on_in_one_of_the_largest() {
    let kept = |side: f64| {
        let [small, one, other] = [(-9.0, 1.0), (0.0, side), (9.0, side)].map(|(x, side)| {
            let mut area = square(side);
            for point in &mut area.contour.points {
                point.x += edge_geom::scaled(x);
            }
            area
        });
        let found = largest(vec![small, one.clone(), other.clone()]);
        (found == [one], found == [other])
    };
    // 2^42 and 4e12 square units.
    assert_eq!(kept(2.097152), (true, false));
    assert_eq!(kept(2.0), (false, true));
    assert!(largest(Vec::new()).is_empty());
}
