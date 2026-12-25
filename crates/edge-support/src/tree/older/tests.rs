use std::collections::VecDeque;

use edge_geom::{ExPolygon, Point2, Polygon, unscaled};

use super::contacts::{corners, evenly, turned_grid};
use super::draw::{Body, Drawn, hold_holes};
use super::nodes::{Node, Nodes, Rules, crosses, middle_of, smooth, spanning_tree};
use super::space::{along, move_out, onto};
use crate::tree::overhangs::detect_typed;
use crate::{Annotations, Job, SupportSettings};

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
    assert!(crosses(&part, at(-5.0, 0.0), at(5.0, 0.0)));
    assert!(crosses(&part, at(0.0, 0.0), at(5.0, 0.0)));
    assert!(!crosses(&part, at(-5.0, 3.0), at(5.0, 3.0)));
    assert!(!crosses(&part, at(-1.0, 0.0), at(1.0, 0.0)));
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
    let found = evenly(&side, edge_geom::scaled(3.0));
    let wanted = [
        at(-2.0, -2.0),
        at(1.0, -2.0),
        at(2.0, 0.0),
        at(1.0, 2.0),
        at(-2.0, 2.0),
        at(-2.0, -1.0),
    ];
    assert_eq!(found, wanted);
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
    hold_holes(&mut layers, 0.4).unwrap();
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
