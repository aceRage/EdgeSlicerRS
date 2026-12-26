//! The planner's and the slicer's tests of the reference
//! (tests/fff_print/test_support_fins.cpp), on outlines worked out by hand.

use super::paint::{Spot, patches, spots_along};
use super::*;

fn rect(low: Vec2, high: Vec2) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(low[0], low[1]),
                Point2::from_mm(high[0], low[1]),
                Point2::from_mm(high[0], high[1]),
                Point2::from_mm(low[0], high[1]),
            ],
        },
        holes: Vec::new(),
    }
}

/// A part `2 * half` wide in x whose reach in y is `section`'s at a height,
/// by its layers' tops, heights and outlines.
struct Synth(Vec<(f64, f64, Vec<ExPolygon>)>);

impl Synth {
    fn new(
        half: f64,
        top: f64,
        [first, rest]: [f64; 2],
        section: impl Fn(f64) -> (f64, f64),
    ) -> Self {
        let (mut layers, mut z, mut height) = (Vec::new(), 0.0, first);
        while z + height <= top + EPSILON {
            let (low, high) = section(z + 0.5 * height);
            z += height;
            let there = high - low > 0.01;
            let outline = there.then(|| rect([-half, low], [half, high]));
            layers.push((z, height, outline.into_iter().collect()));
            height = rest;
        }
        Self(layers)
    }

    /// A 20 mm cube balanced on an edge along x, 28.3 mm tall.
    fn on_edge(heights: [f64; 2]) -> Self {
        let top = 20.0 * std::f64::consts::SQRT_2;
        Self::new(10.0, top, heights, |z| {
            let half = z.min(top - z);
            (-half, half)
        })
    }

    /// A plate 4 mm thick and 30 wide that leans 25 degrees toward +y.
    fn leaning() -> Self {
        let turn = 25.0_f64.to_radians();
        let half = 2.0 / turn.cos();
        Self::new(15.0, 22.0, [0.2; 2], |z| {
            (z * turn.tan() - half, z * turn.tan() + half)
        })
    }

    fn layers(&self) -> Vec<Layer<'_>> {
        (self.0.iter())
            .map(|(top, height, islands)| Layer {
                top: *top,
                height: *height,
                islands,
            })
            .collect()
    }
}

fn asked(json: &str) -> FinSettings {
    let config = Settings::from_json(json).unwrap();
    FinSettings::from_settings(&config).unwrap().laid_with(0.42)
}

fn auto() -> FinSettings {
    asked(r#"{"support_fins": "auto"}"#)
}

fn planned(layers: &[Layer<'_>], settings: &FinSettings, spots: &[Spot]) -> (Plan, FinReport) {
    let mut report = FinReport::default();
    let plan = plan(layers, settings, spots, false, &mut report).unwrap();
    (plan, report)
}

/// The fins of `plan`, looked over: each layer stands on the one under it,
/// keeps the gap off the part, and has its tines on the layers planned,
/// from in the wall to so far in the part.
fn sliced(
    layers: &[Layer<'_>],
    settings: &FinSettings,
    plan: &Plan,
    obstacles: &[Vec<ExPolygon>],
    blocked: &[Vec<ExPolygon>],
) -> (Vec<Slice>, FinReport) {
    let clear = clearance(layers, settings.gap, false).unwrap();
    let mut report = FinReport::default();
    let slices = slice(
        layers,
        settings,
        plan,
        obstacles,
        blocked,
        &clear,
        &mut report,
    )
    .unwrap();
    let mut under: Option<&[ExPolygon]> = None;
    for (index, slice) in slices.iter().enumerate() {
        let near = edge_clip::offset_by(
            layers[index].islands,
            distance(settings.gap - 0.01),
            Join::MITER,
        )
        .unwrap();
        assert!(area(&edge_clip::intersection(&slice.body, &near).unwrap()) < 1e-3);
        if let Some(under) = under {
            assert!(area(&edge_clip::difference(&slice.body, under).unwrap()) < 0.05);
        }
        under = Some(&slice.body);
        if !slice.tines.is_empty() {
            assert!(plan.tines.contains(&index));
        }
        for [from, to] in &slice.tines {
            let long = length(less(in_mm(*from), in_mm(*to)));
            let most = settings.gap + TINE_MAX_EXTRA_SPAN + settings.tine_depth + 0.21;
            assert!(long > settings.tine_depth && long < most, "{long}");
            let holds = |regions: &[ExPolygon], at: Point2| {
                let at = in_mm(at);
                let speck = [rect(less(at, [0.001; 2]), plus(at, [0.001; 2]))];
                area(&edge_clip::intersection(regions, &speck).unwrap()) > 1e-6
            };
            assert!(holds(&slice.body, *from) && holds(layers[index].islands, *to));
        }
    }
    (slices, report)
}

fn area(regions: &[ExPolygon]) -> f64 {
    regions.iter().map(ExPolygon::area_mm2).sum()
}

#[test]
fn a_cube_on_its_edge_has_fins_on_both_sides() {
    let part = Synth::on_edge([0.2; 2]);
    let (layers, settings) = (part.layers(), auto());
    let (plan, _) = planned(&layers, &settings, &[]);
    // 20 mm along the edge: one near each end, on each side.
    assert_eq!(plan.fins.len(), 4);
    assert_eq!(plan.fins.iter().filter(|fin| fin.way[1] > 0.99).count(), 2);
    assert_eq!(plan.fins.iter().filter(|fin| fin.way[1] < -0.99).count(), 2);
    for fin in &plan.fins {
        // 2 + 1.2 / 2 mm in from the end.
        assert!((fin.origin[0].abs() - 7.4).abs() < 1e-6);
        assert!((fin.reach - fin.edge - 8.2).abs() < 1e-9);
    }
    let (slices, report) = sliced(&layers, &settings, &plan, &[], &[]);
    assert_eq!(report.standing, 4);
    assert!(report.tines > 0 && report.unreachable.is_empty());
    // None over the widest of the cube.
    let over = layers
        .iter()
        .zip(&slices)
        .filter(|(layer, _)| layer.top > 14.143);
    assert!(over.into_iter().all(|(_, slice)| slice.body.is_empty()));
}

#[test]
fn a_leaning_plate_has_fins_where_it_leans_to() {
    let part = Synth::leaning();
    let layers = part.layers();
    let (plan, _) = planned(&layers, &auto(), &[]);
    // 30 mm at 15 mm apart.
    assert_eq!(plan.fins.len(), 3);
    assert!(plan.fins.iter().all(|fin| fin.way[1] > 0.99));
    sliced(&layers, &auto(), &plan, &[], &[]);

    let both = asked(r#"{"support_fins": "auto", "support_fin_lean_side_only": "0"}"#);
    let (plan, _) = planned(&layers, &both, &[]);
    assert!(plan.fins.iter().any(|fin| fin.way[1] < -0.99));
    assert!(plan.fins.iter().any(|fin| fin.way[1] > 0.99));

    let low = asked(r#"{"support_fins": "auto", "support_fin_height": "3"}"#);
    let (plan, _) = planned(&layers, &low, &[]);
    let (slices, _) = sliced(&layers, &low, &plan, &[], &[]);
    let highest = slices.iter().rposition(|slice| !slice.body.is_empty());
    assert!(highest.is_some_and(|index| (5..15).contains(&index)));
}

#[test]
fn a_fin_keeps_out_of_what_is_in_its_way() {
    let part = Synth::on_edge([0.2; 2]);
    let (layers, settings) = (part.layers(), auto());
    let (plan, _) = planned(&layers, &settings, &[]);
    let (_, free) = sliced(&layers, &settings, &plan, &[], &[]);
    // Something in the gap on one side, on every layer.
    let obstacles: Vec<Vec<ExPolygon>> = (layers.iter())
        .map(|layer| {
            let side = layer.top - 0.5 * layer.height;
            vec![rect([-12.0, side + 0.03], [12.0, side + 0.08])]
        })
        .collect();
    let (slices, report) = sliced(&layers, &settings, &plan, &obstacles, &[]);
    for (slice, obstacles) in slices.iter().zip(&obstacles) {
        for laid in [&slice.body, &slice.tine_areas] {
            assert!(area(&edge_clip::intersection(laid, obstacles).unwrap()) < 1e-3);
        }
    }
    // The tines there are left out, not moved.
    assert!(report.tines > 0 && report.tines < free.tines);
    // Painted against supports in the way of the two on +y, they are gone.
    let mut blocked = vec![Vec::new(); layers.len()];
    blocked[10] = vec![rect([-12.0, 0.5], [12.0, 2.5])];
    let (_, report) = sliced(&layers, &settings, &plan, &[], &blocked);
    assert_eq!(report.standing, 2);
}

#[test]
fn tines_are_never_on_two_layers_in_a_row() {
    let part = Synth::on_edge([0.2; 2]);
    let layers = part.layers();
    let tops = |settings: &FinSettings| -> Vec<f64> {
        (tine_layers(&layers, settings, 10.0).into_iter())
            .map(|index| (layers[index].top * 1000.0).round() / 1000.0)
            .collect()
    };
    // Every other layer up to 2 mm, then one every 3 mm.
    assert_eq!(tops(&auto()), [0.4, 0.8, 1.2, 1.6, 2.0, 5.0, 8.0]);
    let bare = asked(r#"{"support_fins": "auto", "support_fin_tine_base_rows": "0"}"#);
    assert_eq!(tops(&bare), [3.0, 6.0, 9.0]);
    // Fine layers on a thick first.
    let part = Synth::on_edge([0.3, 0.12]);
    let layers = part.layers();
    let found = tine_layers(&layers, &auto(), 12.0);
    assert_eq!(found[0], 1);
    for pair in found.windows(2) {
        assert!(pair[1] >= pair[0] + 2);
        let apart = layers[pair[1]].top - layers[pair[0]].top;
        assert!(layers[pair[1]].top <= 2.0 + EPSILON || apart > 3.0 - 1e-6);
    }
    let (plan, _) = planned(&layers, &auto(), &[]);
    sliced(&layers, &auto(), &plan, &[], &[]);
}

#[test]
fn a_painted_spot_has_a_fin_where_one_can_stand() {
    let part = Synth::on_edge([0.2; 2]);
    let layers = part.layers();
    let painted = asked(r#"{"support_fins": "painted"}"#);
    let slope = 0.5_f64.sqrt();
    let spot = |at: [f64; 3], normal: [f64; 3]| Spot { at, normal };
    let on_side = spot([4.0, 6.0, 6.0], [0.0, slope, -slope]);
    let (plan, report) = planned(&layers, &painted, &[on_side]);
    assert!(report.unreachable.is_empty());
    let [fin] = &plan.fins[..] else {
        panic!("one fin, not {}", plan.fins.len());
    };
    assert_eq!(fin.painted, Some(6.0));
    assert!((fin.origin[0] - 4.0).abs() < 1e-9 && (fin.origin[1] - 4.0).abs() < 1e-9);
    // A top, and a place over the part, have no side to stand a fin at.
    let top = spot([0.0, 0.0, 20.0], [0.0, 0.0, 1.0]);
    let over = spot([0.0, 0.0, 40.0], [0.0, 1.0, 0.0]);
    let (plan, report) = planned(&layers, &painted, &[top, over]);
    assert!(plan.fins.is_empty());
    assert_eq!(report.unreachable, [top.at, over.at]);
    // Beside one that stands there by itself, none.
    let (plan, _) = planned(&layers, &auto(), &[spot([7.0, 6.0, 6.0], on_side.normal)]);
    assert_eq!(plan.fins.len(), 4);
}

#[test]
fn a_far_piece_before_the_painted_face_is_not_what_a_fin_stands_at() {
    // A post, painted on its +y side, and a block further out: across the
    // fin it leaves none; past its end the fin stands at the post.
    let at = |from: f64| {
        let mut layers = Vec::new();
        for index in 0..60 {
            let mut islands = vec![rect([-3.0, -3.0], [3.0, 3.0])];
            if index < 10 {
                islands.push(rect([-10.0, from], [10.0, from + 5.0]));
            }
            layers.push((0.2 * f64::from(index + 1), 0.2, islands));
        }
        Synth(layers)
    };
    let painted = asked(r#"{"support_fins": "painted"}"#);
    let spot = Spot {
        at: [0.0, 3.0, 8.0],
        normal: [0.0, 1.0, 0.0],
    };
    let part = at(25.0);
    let (plan, report) = planned(&part.layers(), &painted, &[spot]);
    assert_eq!((plan.fins.len(), report.unreachable.len()), (1, 0));
    // From 2 mm behind the face: its edge there is at 2.
    assert!((plan.fins[0].edge - 2.0).abs() < 1e-6);
    let part = at(8.0);
    let (plan, report) = planned(&part.layers(), &painted, &[spot]);
    assert_eq!((plan.fins.len(), report.unreachable.len()), (0, 1));
}

/// A strip of a wall at y = 0 that looks to -y, in squares of 1 mm.
fn strip(from: Vec2, count: usize, way: Vec2) -> Vec<[[f64; 3]; 3]> {
    (0..count)
        .flat_map(|step| {
            let [x, z] = plus(from, times(way, step as f64));
            let corner = |dx: f64, dz: f64| [x + dx, 0.0, z + dz];
            [
                [corner(0.0, 0.0), corner(1.0, 0.0), corner(1.0, 1.0)],
                [corner(0.0, 0.0), corner(1.0, 1.0), corner(0.0, 1.0)],
            ]
        })
        .collect()
}

#[test]
fn a_long_stroke_asks_for_fins_along_it() {
    // 40 mm up a side at 15 mm apart: three stretches of it.
    let up = patches(&strip([0.0, 2.0], 40, [0.0, 1.0]));
    assert_eq!(up.len(), 1);
    let spots = spots_along(&up, 15.0);
    assert_eq!(spots.len(), 3);
    for (spot, height) in spots.iter().zip([8.5, 22.0, 35.5]) {
        assert!((spot.at[2] - height).abs() < 1.0, "{spot:?}");
        assert!((spot.normal[1] + 1.0).abs() < 1e-9);
    }
    // Level, along x.
    let level = patches(&strip([0.0, 5.0], 40, [1.0, 0.0]));
    let mut across: Vec<f64> = (spots_along(&level, 15.0).iter())
        .map(|spot| spot.at[0])
        .collect();
    across.sort_by(f64::total_cmp);
    assert_eq!(across.len(), 3);
    assert!(across[0] < 9.0 && (across[1] - 20.0).abs() < 1.0 && across[2] > 31.0);
    // One face of two triangles as the same face in many, which the
    // reference has two spots of at most.
    let face = |long: f64, high: f64| {
        let corner = |x: f64, z: f64| [x, 0.0, z];
        [
            [corner(0.0, 0.0), corner(long, 0.0), corner(long, high)],
            [corner(0.0, 0.0), corner(long, high), corner(0.0, high)],
        ]
    };
    let spots = spots_along(&patches(&face(70.0, 4.0)), 15.0);
    let across: Vec<f64> = spots.iter().map(|spot| spot.at[0]).collect();
    assert_eq!(across.len(), 5);
    for (found, asked) in across.iter().zip([7.0, 21.0, 35.0, 49.0, 63.0]) {
        assert!((found - asked).abs() < 0.2, "{across:?}");
    }
    // As high as it is wide: side by side, not one over the other.
    let spots = spots_along(&patches(&face(20.0, 20.0)), 15.0);
    assert_eq!(spots.len(), 2);
    assert!((spots[0].at[2] - spots[1].at[2]).abs() < 1e-6);
    // A dab: one, at its middle. Two dabs apart are two patches.
    let mut dabs = strip([0.0, 5.0], 3, [1.0, 0.0]);
    let spots = spots_along(&patches(&dabs), 15.0);
    assert_eq!(spots.len(), 1);
    assert!((spots[0].at[0] - 1.5).abs() < 1e-9 && (spots[0].at[2] - 5.5).abs() < 1e-9);
    dabs.extend(strip([20.0, 5.0], 3, [1.0, 0.0]));
    assert_eq!(patches(&dabs).len(), 2);
}
