//! Text bent along an arc ("Curve", EmbossBend.cpp), by values worked out
//! by hand: where points go, how close bent edges keep to the arc, what a
//! rigid letter keeps, and what holds the radius back.

use std::f64::consts::PI;

use edge_geom::{ExPolygon, Point2, Polygon};
use edge_text::bend::{Bend, By, Laid, MIN_RADIUS_RATIO, TOLERANCE_MM, measure};

const MM: f64 = 0.001;

/// `count` boxes 6 mm wide and 8 mm high, 7 mm apart, a unit being a
/// micron, their row's middle at the origin and 2 mm of them under the
/// line.
fn boxes(count: i64) -> Vec<Laid> {
    (0..count)
        .map(|i| {
            let from = i * 7000 - count * 3500;
            let (l, r, b, t) = (from + 500, from + 6500, -2000, 6000);
            let points = [(l, b), (r, b), (r, t), (l, t)];
            Laid {
                shape: vec![ExPolygon {
                    contour: Polygon {
                        points: points.map(|(x, y)| Point2 { x, y }).to_vec(),
                    },
                    holes: Vec::new(),
                }],
                advance: Some([from as f64, (from + 7000) as f64]),
                ends_line: false,
            }
        })
        .collect()
}

fn bend(by: By, inside: bool, rigid: bool) -> Bend {
    Bend { by, inside, rigid }
}

fn area(shape: &[ExPolygon]) -> f64 {
    let ring = |ring: &Polygon| -> f64 {
        let p = &ring.points;
        (0..p.len())
            .map(|i| {
                let (a, b) = (p[i], p[(i + 1) % p.len()]);
                a.x as f64 * b.y as f64 - b.x as f64 * a.y as f64
            })
            .sum::<f64>()
            / 2.0
    };
    shape
        .iter()
        .map(|region| ring(&region.contour) + region.holes.iter().map(ring).sum::<f64>())
        .sum()
}

#[test]
fn the_line_lies_on_the_circle_at_its_own_length() {
    let text = measure(&boxes(8)).unwrap();
    assert_eq!(
        (text.width, text.low, text.high),
        (56000.0, -2000.0, 6000.0)
    );
    for inside in [false, true] {
        let arc = bend(By::Angle(180.0), inside, false)
            .resolve(&text, MM, TOLERANCE_MM)
            .unwrap();
        // 56 mm over half a turn.
        assert!((arc.radius_mm - 56.0 / PI).abs() < 1e-9);
        assert!((arc.angle_deg - 180.0).abs() < 1e-9);
        assert!(!arc.limited_by_height && !arc.limited_by_length);
        let s = if inside { -1.0 } else { 1.0 };
        let r = arc.radius;
        assert_eq!(arc.point([0.0, 0.0]), [0.0, 0.0]);
        // The end of the line is a quarter round.
        let end = arc.point([28000.0, 0.0]);
        assert!((end[0] - r).abs() < 1e-6 && (end[1] + s * r).abs() < 1e-6);
        // A point over the line is further out of an arch, further into a
        // smile.
        let over = arc.point([28000.0, 1000.0]);
        assert!((over[0] - (r + s * 1000.0)).abs() < 1e-6);
        for x in [-28000.0, -9000.0, 3000.0, 20000.0] {
            let p = arc.point([x, 0.0]);
            assert!((p[0].hypot(p[1] + s * r) - r).abs() < 1e-6);
        }
    }
}

#[test]
fn bent_letters_follow_the_arc_closely_and_keep_their_winding() {
    let flat = boxes(8);
    let text = measure(&flat).unwrap();
    for inside in [false, true] {
        let bend = bend(By::Angle(200.0), inside, false);
        let arc = bend.resolve(&text, MM, TOLERANCE_MM).unwrap();
        let mut bent = flat.clone();
        bend.apply(&mut bent, &arc);
        let s = if inside { -1.0 } else { 1.0 };
        let center = [0.0, -s * arc.radius];
        for letter in &bent {
            // A wedge between two circles: its height by its width at the
            // middle of its height, 2 mm over the line.
            let expected = 8000.0 * 6000.0 / arc.radius * (arc.radius + s * 2000.0);
            assert!((area(&letter.shape) / expected - 1.0).abs() < 2e-3);
            let ring = &letter.shape[0].contour.points;
            let far = |p: Point2| (p.x as f64 - center[0]).hypot(p.y as f64 - center[1]);
            for i in 0..ring.len() {
                let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
                if (far(a) - far(b)).abs() > 3.0 {
                    continue;
                }
                let middle = Point2 {
                    x: (a.x + b.x) / 2,
                    y: (a.y + b.y) / 2,
                };
                // Within the 0.01 mm, and a unit or so of rounding.
                assert!((far(a) - far(middle)).abs() < 13.0);
            }
        }
    }
}

#[test]
fn rigid_letters_are_only_moved_and_turned() {
    let flat = boxes(5);
    let bend = bend(By::Radius(20.0), false, true);
    let arc = bend
        .resolve(&measure(&flat).unwrap(), MM, TOLERANCE_MM)
        .unwrap();
    assert!((arc.radius_mm - 20.0).abs() < 1e-9);
    assert!((arc.angle_deg - (35.0f64 / 20.0).to_degrees()).abs() < 1e-9);
    let mut set = flat.clone();
    bend.apply(&mut set, &arc);
    for (i, (was, now)) in flat.iter().zip(&set).enumerate() {
        let (a, b) = (&was.shape[0].contour.points, &now.shape[0].contour.points);
        assert_eq!(a.len(), b.len());
        let side = |p: &[Point2], i: usize, k: usize| {
            ((p[i].x - p[k].x) as f64).hypot((p[i].y - p[k].y) as f64)
        };
        for (i, k) in [(0, 1), (1, 2), (0, 2)] {
            assert!((side(a, i, k) - side(b, i, k)).abs() < 2.0);
        }
        // Its foot is square to the radius through its middle.
        let turn = ((b[1].y - b[0].y) as f64).atan2((b[1].x - b[0].x) as f64);
        let expected = -(i as f64 - 2.0) * 7.0 / 20.0;
        assert!((turn - expected).abs() < 1e-3, "{turn} {expected}");
    }
}

#[test]
fn the_radius_is_held_by_the_letters_and_by_the_length() {
    let text = measure(&boxes(8)).unwrap();
    // An arch: 2 mm of the letters reach towards the middle.
    let tight = bend(By::Radius(1.0), false, false)
        .resolve(&text, MM, TOLERANCE_MM)
        .unwrap();
    let round = 56.0 / 359f64.to_radians();
    assert!((tight.radius_mm - round).abs() < 1e-9);
    assert!(tight.limited_by_length && !tight.limited_by_height);
    assert!((tight.angle_deg - 359.0).abs() < 1e-9);
    // One letter, a smile: 6 mm of it do.
    let one = measure(&boxes(1)).unwrap();
    let held = bend(By::Radius(3.0), true, false)
        .resolve(&one, MM, TOLERANCE_MM)
        .unwrap();
    assert!((held.radius_mm - 6.0 * MIN_RADIUS_RATIO).abs() < 1e-9);
    assert!(held.limited_by_height && !held.limited_by_length);
    // Nothing asked for.
    for by in [By::Angle(0.0), By::Radius(0.0), By::Angle(-5.0)] {
        assert_eq!(bend(by, false, false).resolve(&one, MM, 0.01), None);
    }
}

#[test]
fn the_widest_line_is_measured() {
    let mut text = boxes(3);
    text.push(Laid {
        ends_line: true,
        ..Laid::default()
    });
    text.extend(boxes(5));
    assert_eq!(measure(&text).unwrap().width, 35000.0);
    assert_eq!(measure(&[Laid::default()]), None);
}
