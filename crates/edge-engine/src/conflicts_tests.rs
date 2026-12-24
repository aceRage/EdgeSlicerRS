use super::*;

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> ExPolygon {
    ExPolygon {
        contour: edge_geom::Polygon {
            points: [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
                .map(|(x, y)| Point2::from_mm(x, y))
                .to_vec(),
        },
        holes: Vec::new(),
    }
}

fn line(points: &[(f64, f64)]) -> Vec<Point2> {
    points.iter().map(|&(x, y)| Point2::from_mm(x, y)).collect()
}

/// `ConflictChecker::line_intersect`: 0.01 mm from the ends of both.
#[test]
fn lines_cross_away_from_their_ends() {
    let across = [line(&[(0.0, 0.0), (10.0, 0.0)])];
    let at = |x: f64, low: f64| crossing(&across, &[line(&[(x, low), (x, 5.0)])]);
    assert_eq!(at(4.0, -1.0), Some(Point2::from_mm(4.0, 0.0)));
    assert_eq!(at(4.0, -0.02), Some(Point2::from_mm(4.0, 0.0)));
    assert_eq!(at(4.0, -0.005), None);
    assert_eq!(at(9.995, -1.0), None);
    assert_eq!(at(4.0, 1.0), None);
    // One on the other.
    assert_eq!(crossing(&across, &[line(&[(2.0, 0.0), (8.0, 0.0)])]), None);
}

/// Two outlines 0.42 mm lines run in: they cross once the outlines overlap
/// by more than a line.
#[test]
fn outlines_meet_a_line_deep() {
    let width = scaled(0.42);
    let ground = |x: f64| Ground::of(&[rect(x, 5.0, x + 20.0, 25.0)], width, None).unwrap();
    let still = ground(0.0);
    let meets = |x: f64| still.meets(&ground(x)).unwrap();
    assert!(!meets(20.0));
    assert!(!meets(19.6));
    assert!(!meets(19.58));
    assert!(meets(19.55));
    assert!(meets(5.0));
}

/// A fin narrower than a line is one line along its middle, or none.
#[test]
fn a_thin_fin_has_a_line_of_its_own() {
    let width = scaled(0.42);
    let block = Ground::of(&[rect(0.0, 0.0, 20.0, 20.0)], width, None).unwrap();
    let fin = |x: f64, thinnest: Option<f64>| {
        let fin = Ground::of(&[rect(x, 10.0, x + 10.0, 10.3)], width, thinnest).unwrap();
        assert!(fin.core.is_empty());
        fin
    };
    let thinnest = Some(width as f64 / 4.0);
    assert!(block.meets(&fin(18.0, thinnest)).unwrap());
    assert!(fin(18.0, thinnest).meets(&block).unwrap());
    assert!(!block.meets(&fin(19.95, thinnest)).unwrap());
    assert!(!block.meets(&fin(18.0, None)).unwrap());
}

/// Two objects within one another's bounds: a piece is of the one whose
/// outline has it, wherever it starts.
#[test]
fn a_piece_is_of_the_object_whose_outline_has_it() {
    let (large, small) = (rect(0.0, 0.0, 20.0, 5.0), rect(12.0, 6.0, 18.0, 12.0));
    let bounds = |region: &ExPolygon| Bounds::of(region.contour.points.iter());
    let mut apart = Apart {
        own: BTreeMap::from([
            (0, vec![vec![large.clone()]]),
            (1, vec![vec![small.clone()]]),
        ]),
        bounds: vec![bounds(&rect(0.0, 0.0, 20.0, 12.0)), bounds(&small)],
    };
    // Starts in the small one's bounds, and is none of it.
    let post = rect(13.0, 4.0, 15.0, 5.0);
    assert_eq!(apart.owner(&post, 0).unwrap(), None);
    apart.bounds[1].low.y = scaled(3.0);
    assert_eq!(apart.owner(&post, 0).unwrap(), Some(0));
    assert_eq!(apart.owner(&small, 0).unwrap(), Some(1));
    // In neither, and on a layer neither has.
    assert_eq!(apart.owner(&rect(12.0, 5.2, 13.0, 5.8), 0).unwrap(), None);
    assert_eq!(apart.owner(&post, 1).unwrap(), None);
}

#[test]
fn the_message_is_the_references() {
    let conflict = Conflict {
        first: "WipeTower".into(),
        second: "50 %s cube".into(),
        layer: 3,
        height: 0.6,
    };
    assert_eq!(
        conflict.to_string(),
        "Conflicts of G-code paths have been found at layer 3, z = 0.60 mm. \
         Please separate the conflicted objects farther (WipeTower <-> 50 %s cube)."
    );
}
