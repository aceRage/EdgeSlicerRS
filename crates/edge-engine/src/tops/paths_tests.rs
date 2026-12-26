use edge_geom::Polygon;

use super::*;

fn with(pattern: Pattern) -> With {
    With {
        pattern,
        wall: Flow::new(0.42, 0.2, 0.4).unwrap(),
        fill: Flow::new(0.42, 0.2, 0.4).unwrap(),
        tolerance: 0.4,
        nozzle: 0.4,
        middle: Point2::from_mm(50.0, 50.0),
    }
}

fn ring(r: f64, ccw: bool) -> Polygon {
    let mut points: Vec<Point2> = (0..120)
        .map(|step| {
            let (sin, cos) = (f64::from(step) * std::f64::consts::TAU / 120.0).sin_cos();
            Point2::from_mm(50.0 + r * cos, 50.0 + r * sin)
        })
        .collect();
    if !ccw {
        points.reverse();
    }
    Polygon { points }
}

fn disc(r: f64, hole: Option<f64>) -> ExPolygon {
    ExPolygon {
        contour: ring(r, true),
        holes: hole.map(|r| ring(r, false)).into_iter().collect(),
    }
}

/// A narrowing limb: 20 mm long, 6 mm wide at one end and a point at the
/// other.
fn wedge() -> ExPolygon {
    let points = [(50.0, 47.0), (70.0, 50.0), (50.0, 53.0)];
    ExPolygon {
        contour: Polygon {
            points: points.map(|(x, y)| Point2::from_mm(x, y)).to_vec(),
        },
        holes: Vec::new(),
    }
}

const ALL: [Pattern; 3] = [Pattern::Concentric, Pattern::Monotonic, Pattern::Spiral];

/// Every pattern lays as much as the area holds, and leaves next to nothing
/// open.
/// Whether a line lies in what the fill left open: only those are not as
/// wide as the fill is, or the wall.
fn gap(line: &Line) -> bool {
    !line.wall && (line.flow.width - with(Pattern::Spiral).fill.width).abs() > 1e-9
}

#[test]
fn a_layer_is_filled_whole_whatever_the_pattern() {
    for area in [disc(12.0, None), disc(12.0, Some(4.0)), wedge()] {
        for pattern in ALL {
            let with = with(pattern);
            let lines = lines(&area, 0, &with).unwrap();
            let holds = area.area_mm2() * 0.2;
            let laid = volume(&lines) / holds;
            assert!((0.94..1.04).contains(&laid), "{pattern:?}: {laid}");
            let open: f64 = open(&area, &lines, &with)
                .unwrap()
                .iter()
                .map(ExPolygon::area_mm2)
                .sum();
            assert!(
                open < 0.02 * area.area_mm2(),
                "{pattern:?}: {open} of {}",
                area.area_mm2()
            );
        }
    }
}

#[test]
fn a_spiral_is_one_line_from_the_wall_in() {
    let starts = |lines: &[Line]| {
        1 + (lines.windows(2))
            .filter(|two| two[0].points.last() != two[1].points.first())
            .count()
    };
    let whole = lines(&disc(12.0, None), 0, &with(Pattern::Spiral)).unwrap();
    assert!(whole[0].wall && whole.iter().skip(1).all(|line| !line.wall));
    assert_eq!(starts(&whole), 1);
    // One from the edge in and one from the hole out; where they meet
    // there are beads besides.
    let holed = lines(&disc(12.0, Some(4.0)), 0, &with(Pattern::Spiral)).unwrap();
    let walls: Vec<usize> = (0..holed.len()).filter(|at| holed[*at].wall).collect();
    assert_eq!(walls.len(), 2);
    for wall in walls {
        let (wall, next) = (&holed[wall], &holed[wall + 1]);
        assert_eq!(wall.points.last(), next.points.first());
        assert!(!next.wall && length(&next.points) > 1.0);
    }
    let loops = lines(&disc(12.0, None), 0, &with(Pattern::Concentric)).unwrap();
    assert!(starts(&loops) > 20);
    // No two of its turns lie on each other: the spacing is a turn's.
    let turns: Vec<f64> = (whole.iter().flat_map(|line| &line.points))
        .filter(|p| (edge_geom::unscaled(p.y) - 50.0).abs() < 0.13)
        .map(|p| edge_geom::unscaled(p.x) - 50.0)
        .filter(|x| *x > 1.0)
        .collect();
    let spacing = with(Pattern::Spiral).fill.spacing;
    let mut at = turns.clone();
    at.sort_by(f64::total_cmp);
    at.dedup_by(|a, b| (*a - *b).abs() < 0.3 * spacing);
    for two in at.windows(2) {
        assert!((two[1] - two[0]) < 1.4 * spacing, "{two:?}");
    }
}

#[test]
fn seams_do_not_stand_over_each_other() {
    let ring = ring(10.0, true);
    let mut at: Vec<usize> = (0..4).map(|layer| seam(&ring.points, layer, -1)).collect();
    // The same whichever point the ring begins with.
    let mut turned = ring.points.clone();
    turned.rotate_left(37);
    assert_eq!(ring.points[at[1]], turned[seam(&turned, 1, -1)]);
    at.sort_unstable();
    assert!(at.windows(2).all(|two| two[1] - two[0] > 5), "{at:?}");
}

#[test]
fn swept_lines_turn_from_layer_to_layer_and_leave_wedges_to_a_strict_head() {
    let mut strict = with(Pattern::Monotonic);
    strict.tolerance = 0.0;
    let area = disc(12.0, None);
    let way = |layer: usize| {
        let lines = lines(&area, layer, &strict).unwrap();
        assert!(lines.iter().all(|line| !gap(line)));
        let longest = (lines[1].points.windows(2)).max_by(|a, b| length(a).total_cmp(&length(b)));
        let two = longest.unwrap();
        ((two[1].y - two[0].y) as f64 / (two[1].x - two[0].x) as f64).signum()
    };
    assert_eq!((way(0), way(1), way(2)), (1.0, -1.0, 1.0));
    let soft = lines(&area, 0, &with(Pattern::Monotonic)).unwrap();
    assert!(soft.iter().any(gap));
}

/// A bead beside a line's end goes on from it by a thread; a dab by itself
/// is left out, a longer one laid.
#[test]
fn gap_beads_are_joined_where_they_can_be_and_dabs_are_left_out() {
    let fill = with(Pattern::Concentric).fill;
    let line = |x0: f64, x1: f64, y: f64| Line {
        points: vec![Point2::from_mm(x0, y), Point2::from_mm(x1, y)],
        flow: fill,
        wall: false,
    };
    let beads = vec![
        vec![line(10.5, 10.8, 0.0)],
        vec![line(20.0, 20.4, 5.0)],
        vec![line(30.0, 32.0, 5.0)],
        vec![line(-3.0, -0.4, 0.0)],
    ];
    let out = joined(vec![line(0.0, 10.0, 0.0)], beads, &fill);
    let run: Vec<(f64, f64)> = (out.iter())
        .map(|line| (line.points[0], line.points[1]))
        .map(|(a, b)| (edge_geom::unscaled(a.x), edge_geom::unscaled(b.x)))
        .collect();
    let meant = [
        (-3.0, -0.4),
        (-0.4, 0.0),
        (0.0, 10.0),
        (10.0, 10.5),
        (10.5, 10.8),
        (30.0, 32.0),
    ];
    assert_eq!(run, meant);
    assert!((out[1].flow.mm3_per_mm() - 0.15 * fill.mm3_per_mm()).abs() < 1e-9);
}
