use edge_geom::scaled;

use super::*;

fn block(x: [f64; 2], y: [f64; 2]) -> Vec<ExPolygon> {
    let corners = [(x[0], y[0]), (x[1], y[0]), (x[1], y[1]), (x[0], y[1])];
    vec![ExPolygon {
        contour: Polygon {
            points: corners.map(|(x, y)| Point2::from_mm(x, y)).to_vec(),
        },
        holes: Vec::new(),
    }]
}

fn area(regions: &[ExPolygon]) -> f64 {
    regions.iter().map(ExPolygon::area_mm2).sum()
}

fn beams() -> Beams {
    Beams {
        width: scaled(0.8),
        layers: 2,
        depth: 2,
        avoidance: 2,
        angle: 0.0,
    }
}

/// The two keyed, and which layers were changed.
type Keyed = (Vec<Vec<ExPolygon>>, Vec<Vec<ExPolygon>>, Vec<bool>);

fn keyed(a: &[ExPolygon], b: &[ExPolygon], count: usize, beams: &Beams) -> Keyed {
    let (mut a, mut b) = (vec![a.to_vec(); count], vec![b.to_vec(); count]);
    let wall = scaled(0.42);
    let changed = interlock(
        Side {
            layers: &mut a,
            wall,
        },
        Side {
            layers: &mut b,
            wall,
        },
        beams,
    )
    .unwrap();
    (a, b, changed)
}

/// How far `regions` reach along x.
fn reach(regions: &[ExPolygon]) -> [f64; 2] {
    let xs = (regions.iter())
        .flat_map(|region| &region.contour.points)
        .map(|point| edge_geom::unscaled(point.x));
    xs.fold([f64::MAX, f64::MIN], |[low, high], x| {
        [low.min(x), high.max(x)]
    })
}

#[test]
fn what_is_near_a_cell_is_a_diamond() {
    assert_eq!(Kernel::prism(1).across, [(0, 0)]);
    assert_eq!(Kernel::prism(2).across, [(-1, 0), (0, -1), (0, 0)]);
    assert_eq!(
        Kernel::prism(3).across,
        [(-1, 0), (0, -1), (0, 0), (0, 1), (1, 0)]
    );
    assert_eq!(Kernel::prism(3).up(), -1..2);
    assert_eq!(Kernel::prism(2).up(), -1..1);
}

#[test]
fn a_line_marks_every_cell_it_runs_through() {
    let grid = Grid {
        width: 10,
        height: 4,
    };
    let mut cells = Cells::new();
    grid.along([5, 5], [35, 15], &mut cells);
    let through = [(0, 0), (1, 0), (2, 0), (2, 1), (3, 1)];
    // The line leaves the first row at x = 20, the corner of two cells.
    assert!(through.iter().filter(|cell| !cells.contains(cell)).count() <= 1);
    assert!(cells.contains(&(0, 0)) && cells.contains(&(3, 1)));
    let mut inside = Cells::new();
    let square = ExPolygon {
        contour: Polygon {
            points: [(0, 0), (26, 0), (26, 14), (0, 14)]
                .map(|(x, y)| Point2 { x, y })
                .to_vec(),
        },
        holes: Vec::new(),
    };
    grid.inside(&[square], 0, &mut inside);
    assert_eq!(Vec::from_iter(inside), [(0, 0), (1, 0), (2, 0)]);
}

#[test]
fn two_blocks_side_by_side_are_keyed_away_from_the_outside() {
    let (a, b) = (
        block([-10.0, 0.0], [-10.0, 10.0]),
        block([0.0, 10.0], [-10.0, 10.0]),
    );
    let (of_a, of_b, changed) = keyed(&a, &b, 12, &beams());
    // Two cells of four layers from the bed and from the top there is none.
    let some: Vec<usize> = (0..12).filter(|layer| changed[*layer]).collect();
    assert_eq!(some, [4, 5, 6, 7]);
    for layer in 0..12 {
        // What one gives the other takes.
        assert!((area(&of_a[layer]) + area(&of_b[layer]) - 400.0).abs() < 1e-3);
        assert!(
            edge_clip::intersection(&of_a[layer], &of_b[layer])
                .unwrap()
                .iter()
                .all(|both| both.area_mm2() < 1e-6)
        );
    }
    // On two layers the beams run along the face and on the next two
    // across it, a cell of 1.6 mm to either side.
    assert_eq!(of_a[4], of_a[5]);
    assert_eq!(of_a[6], of_a[7]);
    let along = reach(&of_b[4]);
    let across = reach(&of_b[6]);
    assert!((along[0] + 0.8).abs() < 1e-6, "{along:?}");
    assert!((across[0] + 1.6).abs() < 1e-6, "{across:?}");
    // Across, half of the band is the other's: 8 beams of 0.8 mm by 1.6
    // would be all of 20 mm; the cells beside the outside have none.
    let given = area(&b) - area(&edge_clip::intersection(&of_b[6], &b).unwrap());
    assert!(
        given > 0.8 * 1.6 * 6.0 && given < 0.8 * 1.6 * 12.0,
        "{given}"
    );
}

#[test]
fn beams_come_out_to_the_outside_where_that_is_not_avoided() {
    let (a, b) = (
        block([-10.0, 0.0], [-10.0, 10.0]),
        block([0.0, 10.0], [-10.0, 10.0]),
    );
    let all = Beams {
        avoidance: 0,
        ..beams()
    };
    assert_eq!(keyed(&a, &b, 12, &all).2, [true; 12]);
    let none = Beams { depth: 0, ..all };
    assert_eq!(keyed(&a, &b, 12, &none).2, [false; 12]);
}

#[test]
fn parts_a_hair_apart_are_keyed_and_parts_that_stand_apart_are_not() {
    let a = block([-10.0, 0.0], [-10.0, 10.0]);
    let near = keyed(&a, &block([0.08, 10.0], [-10.0, 10.0]), 12, &beams());
    assert!(near.2[5]);
    let apart = keyed(&a, &block([0.3, 10.0], [-10.0, 10.0]), 12, &beams());
    assert_eq!(apart.2, [false; 12]);
    assert_eq!(apart.0[5], a);
}

/// A strip narrower than the beams beside a block is grown into it, near
/// beams alone, whichever way the beams run.
#[test]
fn a_thin_strip_is_made_wider_beside_beams() {
    let turned = Beams {
        angle: 90.0,
        ..beams()
    };
    let far = |x: f64| {
        // Away from the middle, so that a turn the wrong way about would
        // look elsewhere.
        let strip = block([x, x + 2.5], [15.0, 45.0]);
        let large = block([x + 2.5, x + 22.5], [15.0, 45.0]);
        let mut cells = vec![Cells::new(); 3];
        let grid = Grid {
            width: scaled(1.6),
            height: 4,
        };
        let turn = Turn::by(90.0);
        let spot = block([x + 1.5, x + 3.5], [25.0, 35.0]);
        grid.inside(&turn.all(&spot), 0, &mut cells[1]);
        let (mut a, mut b) = (vec![strip.clone(); 12], vec![large; 12]);
        let widened =
            widen_strips(&mut a, &mut b, scaled(0.42), &cells, grid, &turned, &turn).unwrap();
        (widened, area(&a[5]) - area(&strip))
    };
    let (widened, gained) = far(10.0);
    let expected: Vec<bool> = (0..12).map(|layer| (4..8).contains(&layer)).collect();
    assert_eq!(widened, expected);
    assert!(gained > 0.0, "{gained}");
}
