//! Those of the reference's tests/fff_print/test_support_anchors.cpp that
//! need no whole print, and its plans on parts given by their layers.

use super::*;
use crate::fins::paint;
use crate::fins::synth::{Synth, even, rect, ring};

fn settings() -> AnchorSettings {
    AnchorSettings {
        auto: true,
        dots: true,
        beads: false,
        tip: 0.8,
        gap: 0.0,
        count: 6,
        spacing: 5.0,
    }
}

fn flow() -> Flow {
    Flow::new(0.42, 0.2, 0.4).unwrap()
}

fn circle(radius: f64) -> ExPolygon {
    ring((0..64).map(|index| {
        let (sin, cos) = (std::f64::consts::TAU / 64.0 * f64::from(index)).sin_cos();
        [radius * cos, radius * sin]
    }))
}

/// Ground 18 mm round with a hole in it.
fn ground_with_hole(radius: f64, hole: f64) -> ExPolygon {
    let mut ground = circle(radius);
    ground.holes = vec![Polygon {
        points: circle(hole).contour.points.into_iter().rev().collect(),
    }];
    ground
}

/// A part and what is laid as support by it.
struct Case {
    part: Synth,
    covered: Vec<Vec<ExPolygon>>,
    under: f64,
    lifted: bool,
    painted: Vec<[[f64; 3]; 3]>,
}

impl Case {
    /// With `support` on the layer that ends at a height.
    fn new(part: Synth, support: impl Fn(f64) -> Vec<ExPolygon>) -> Self {
        let covered = part.0.iter().map(|(top, _, _)| support(*top)).collect();
        Self {
            part,
            covered,
            under: 0.2,
            lifted: true,
            painted: Vec::new(),
        }
    }

    /// A box this wide, its bottom at 5 mm, on supports as wide that end
    /// `under` below it.
    fn hanging(wide: f64, under: f64) -> Self {
        let half = 0.5 * wide;
        let square = move |there: bool| match there {
            true => vec![rect(-half, -half, half, half)],
            false => Vec::new(),
        };
        let part = Synth::new(&even(10.0, 0.2), move |z| square(z > 5.0));
        Self {
            under,
            ..Self::new(part, move |top| square(top < 5.0 - under + EPSILON))
        }
    }

    fn plan(&self, settings: &AnchorSettings) -> Vec<Tine> {
        let layers = self.part.layers();
        let lines = vec![flow(); layers.len()];
        let part = Part {
            layers: &layers,
            covered: &self.covered,
            lines: &lines,
            beside: 0.35,
            under: self.under,
            lifted: self.lifted,
            painted: &paint::patches(&self.painted),
        };
        plan(&part, settings).unwrap()
    }

    /// The tops of the layers there is something of a dot on.
    fn tops(&self, tines: &[Tine]) -> Vec<f64> {
        let mut found: Vec<usize> = (tines.iter())
            .flat_map(|tine| tine.slabs.iter().map(|(layer, _)| *layer))
            .collect();
        found.sort_unstable();
        found.dedup();
        (found.into_iter())
            .map(|layer| self.part.0[layer].0)
            .collect()
    }
}

/// The two triangles of a square.
fn square(corners: [[f64; 3]; 4]) -> Vec<[[f64; 3]; 3]> {
    let [a, b, c, d] = corners;
    vec![[a, b, c], [a, c, d]]
}

/// `half` to each side of (`x`, `y`) at `z`, looking down.
fn below(x: f64, y: f64, z: f64, half: f64) -> Vec<[[f64; 3]; 3]> {
    square([
        [x - half, y - half, z],
        [x - half, y + half, z],
        [x + half, y + half, z],
        [x + half, y - half, z],
    ])
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn points_are_spread_as_far_as_they_go() {
    let mut points = vec![(Point2::from_mm(15.0, 15.0), 0)];
    for y in 0..=30 {
        for x in 0..=30 {
            points.push((Point2::from_mm(f64::from(x), f64::from(y)), 0));
        }
    }
    let all = |count, spacing| spread(&points, count, spacing, |_| Ok(true)).unwrap();
    let six = all(6, 5.0);
    assert_eq!((six.len(), six[0]), (6, 0));
    for (at, a) in six.iter().enumerate() {
        for b in &six[at + 1..] {
            assert!(apart(points[*a].0, points[*b].0) >= 5.0);
        }
    }
    // Further apart than there is room for: fewer.
    assert!(all(50, 15.0).len() < 10);
    assert_eq!(all(1, 5.0), [0]);
    // One turned down is left out and does not count.
    let mut asked = 0;
    let some = spread(&points, 3, 5.0, |_| {
        asked += 1;
        Ok(asked > 2)
    });
    assert_eq!((some.unwrap().len(), asked), (3, 4));
}

#[test]
fn places_run_along_a_thin_outline_and_not_round_one_point() {
    // What a cube on its edge has on the bed.
    let strip = rect(-10.0, -0.3, 10.0, 0.3).contour;
    let turned = Polygon {
        points: strip.points.iter().rev().copied().collect(),
    };
    for strip in [strip, turned] {
        let long = strip.perimeter_mm();
        let (spots, ways) = places(&strip, 0.25);
        assert!(spots.len() > 100);
        let own = ExPolygon {
            contour: strip.clone(),
            holes: Vec::new(),
        };
        let own = std::slice::from_ref(&own);
        for (spot, way) in spots.iter().zip(&ways) {
            assert!(close(length(*way), 1.0));
            let out = |by: f64| placed(plus(in_mm(spot.at), times(*way, by)));
            assert!(!contains(own, out(0.1)) && contains(own, out(-0.1)));
        }
        let round = |a: usize, b: usize| {
            let off = (spots[a].along - spots[b].along).abs();
            off.min(long - off)
        };
        let well_spread = |picked: &[usize]| {
            assert_eq!(picked.len(), 6);
            assert!(in_mm(spots[picked[0]].at)[0].abs() < 0.5);
            for (at, a) in picked.iter().enumerate() {
                for b in &picked[at + 1..] {
                    assert!(round(*a, *b) >= 5.0);
                }
            }
            let x = || picked.iter().map(|at| in_mm(spots[*at].at)[0]);
            assert!(x().fold(f64::MIN, f64::max) - x().fold(f64::MAX, f64::min) >= 12.0);
            // On both of its sides.
            for side in [-1.0, 1.0] {
                assert!(picked.iter().any(|at| ways[*at][1] * side > 0.9));
            }
        };
        let pick = |count, accept: &dyn Fn(usize) -> bool| {
            along::pick(&spots, long, [0.0; 2], count, 5.0, accept)
        };
        well_spread(&pick(6, &|_| true));
        // With none at its ends the long sides have them all.
        let sides = pick(6, &|at| ways[at][0].abs() < 0.5);
        well_spread(&sides);
        assert!(sides.iter().all(|at| ways[*at][0].abs() < 0.5));
        assert_eq!(pick(1, &|_| true).len(), 1);
        assert!(pick(6, &|_| false).is_empty());
    }
    // A short round one has as many as go round it.
    let ring = circle(2.43).contour;
    let (spots, _) = places(&ring, 0.25);
    let round = along::pick(&spots, ring.perimeter_mm(), [0.0; 2], 6, 5.0, |_| true);
    assert_eq!(round.len(), 3);
}

#[test]
fn a_dot_is_filled_as_large_as_it_is() {
    let mut last = 0.0;
    for across in [0.4, 0.6, 0.8, 1.0, 1.2, 1.6, 2.0] {
        let lines = dots(&[disc(Point2::from_mm(0.0, 0.0), across)], &flow()).unwrap();
        let laid: f64 = (lines.iter())
            .map(|line| long(&line.points) * line.flow.mm3_per_mm())
            .sum();
        let full = std::f64::consts::PI * 0.25 * across * across * 0.2;
        assert!(laid > last, "{across}: {laid}");
        assert!(laid >= 0.6 * full && laid <= 1.6 * full + 0.03);
        if across == 0.8 {
            // Of the size there is by default: one ring.
            assert!(matches!(&lines[..], [line] if line.round));
        }
        last = laid;
    }
}

#[test]
fn a_box_in_the_air_is_held_by_six_dots() {
    let case = Case::hanging(30.0, 0.2);
    let tines = case.plan(&settings());
    assert_eq!(tines.len(), 6);
    assert_eq!(case.tops(&tines), [case.part.0[24].0]);
    let in_the_middle = |tine: &&Tine| length(in_mm(tine.at)) < 0.4;
    assert_eq!(tines.iter().filter(in_the_middle).count(), 1);
    for (at, a) in tines.iter().enumerate() {
        assert!(in_mm(a.at).iter().all(|at| at.abs() <= 14.6 + 1e-6));
        for b in &tines[at + 1..] {
            assert!(apart(a.at, b.at) >= 5.0 - 1e-6);
        }
    }
    let one = AnchorSettings {
        count: 1,
        ..settings()
    };
    assert_eq!(case.plan(&one).len(), 1);
    // By hand alone, with nothing painted.
    let by_hand = AnchorSettings {
        auto: false,
        ..settings()
    };
    assert!(case.plan(&by_hand).is_empty());
    // On the bed there is nothing to hold.
    let part = Synth::new(&even(10.0, 0.2), |_| vec![rect(-15.0, -15.0, 15.0, 15.0)]);
    let case = Case {
        lifted: false,
        ..Case::new(part, |_| Vec::new())
    };
    assert_eq!(unheld(&case.part.layers(), false), None);
    assert!(case.plan(&settings()).is_empty());
}

#[test]
fn a_dots_gap_is_in_whole_layers() {
    let found = |under: f64, gap: f64, wanted: &[f64]| {
        let case = Case::hanging(20.0, under);
        let tops = case.tops(&case.plan(&AnchorSettings { gap, ..settings() }));
        assert_eq!(tops.len(), wanted.len(), "{under} {gap}: {tops:?}");
        assert!(tops.iter().zip(wanted).all(|(a, b)| close(*a, *b)));
    };
    found(0.4, 0.0, &[4.8, 5.0]);
    found(0.4, 0.2, &[4.8]);
    found(0.4, 0.4, &[]);
    // Rounded up.
    found(0.2, 0.1, &[]);
    found(0.6, 0.3, &[4.6]);
    found(0.0, 0.0, &[]);
}

#[test]
fn a_dot_widens_on_its_way_down() {
    let case = Case::hanging(20.0, 0.6);
    let tines = case.plan(&settings());
    assert_eq!(tines.len(), 6);
    for tine in &tines {
        let across: Vec<f64> = (tine.slabs.iter())
            .map(|(_, slab)| 2.0 * (slab[0].area_mm2() / std::f64::consts::PI).sqrt())
            .collect();
        // A little less than round, as a disc has 32 sides.
        assert_eq!(across.len(), 3);
        for (found, wanted) in across.iter().zip([0.8, 1.2, 1.6]) {
            assert!((found / wanted - 0.997).abs() < 2e-3, "{across:?}");
        }
    }
}

#[test]
fn a_part_on_its_point_is_held_beside_it() {
    // A flat cone, a hair of it on the bed.
    let part = Synth::new(&even(3.0, 0.2), |z| vec![circle(0.3 + 6.0 * z)]);
    let case = Case {
        lifted: false,
        ..Case::new(part, |top| {
            // Under all of it, a layer below.
            let inner = 0.3 + 6.0 * (top + 0.1) + 0.35;
            match inner < 18.0 {
                true => vec![ground_with_hole(18.3, inner)],
                false => Vec::new(),
            }
        })
    };
    let layers = case.part.layers();
    assert_eq!(unheld(&layers, false), Some(Unheld::Contact));
    let tines = case.plan(&settings());
    assert!(!tines.is_empty() && tines.len() <= 6);
    for tine in &tines {
        assert!(tine.layer > 0 && layers[tine.layer].top <= FIELD + 0.4 + 1e-6);
        for (layer, slab) in &tine.slabs {
            let part = edge_clip::offset(layers[*layer].islands, scaled(0.34), Join::MITER);
            let met = edge_clip::intersection(slab, &part.unwrap()).unwrap();
            assert!(met.is_empty());
        }
    }
}

#[test]
fn a_point_in_the_air_has_one_dot_under_it() {
    let part = Synth::new(&even(15.0, 0.2), |z| match z > 5.0 {
        true => vec![circle(0.5 * (z - 5.0) + 0.05)],
        false => Vec::new(),
    });
    let case = Case::new(part, |top| match top < 4.9 {
        true => vec![circle(4.0)],
        false => Vec::new(),
    });
    let tines = case.plan(&settings());
    assert_eq!(tines.len(), 1);
    assert!(length(in_mm(tines[0].at)) < 0.5);
}

/// A ball of 10 mm on the bed with support all round it, a gap off.
fn ball() -> Case {
    let radius = |z: f64| (100.0 - (z - 10.0) * (z - 10.0)).max(0.0).sqrt();
    let part = Synth::new(&even(20.0, 0.2), move |z| vec![circle(radius(z))]);
    Case {
        lifted: false,
        ..Case::new(part, move |top| match (0.3..4.0).contains(&top) {
            true => vec![ground_with_hole(10.0, radius(top - 0.1) + 0.35)],
            false => Vec::new(),
        })
    }
}

#[test]
fn a_ball_is_held_beside_it_and_not_under_it() {
    let case = ball();
    assert!(case.plan(&settings()).is_empty());
    let own = AnchorSettings {
        beads: true,
        ..settings()
    };
    let tines = case.plan(&own);
    let mut layers: Vec<usize> = tines.iter().map(|tine| tine.layer).collect();
    layers.dedup();
    assert_eq!(layers, [1, 2, 3]);
    let parts = case.part.layers();
    for tine in &tines {
        assert!(tine.slabs.is_empty());
        let [bead] = &tine.beads[..] else {
            panic!("{tine:?}");
        };
        // From half a line off the wall straight out into the support.
        let island = bounds(&parts[tine.layer].islands[0]);
        let radius = 0.5 * unscaled(island[2] - island[0]);
        let [from, to] = bead.map(|at| length(in_mm(at)));
        assert!((from - radius - 0.21).abs() < 0.02, "{from} {radius}");
        assert!(to > from && long(bead) >= 0.3 - 1e-4);
        assert!(contains(&case.covered[tine.layer], bead[1]));
    }
    // Two lines side by side make a wide one, and a gap moves them off.
    let wide = AnchorSettings {
        tip: 1.0,
        gap: 0.1,
        ..own
    };
    let tines = case.plan(&wide);
    assert!(!tines.is_empty() && tines.iter().all(|tine| tine.beads.len() == 2));
}

#[test]
fn a_flat_bottom_has_no_beads() {
    let case = Case::hanging(15.0, 0.2);
    let beads = AnchorSettings {
        dots: false,
        beads: true,
        ..settings()
    };
    assert!(case.plan(&beads).is_empty());
    let both = AnchorSettings {
        dots: true,
        ..beads
    };
    assert_eq!(case.plan(&both).len(), 6);
}

#[test]
fn each_painted_patch_has_its_own() {
    let mut case = Case::hanging(30.0, 0.2);
    let by_hand = AnchorSettings {
        auto: false,
        ..settings()
    };
    // Smaller than a tip, and so at its middle.
    case.painted = below(8.0, -3.0, 5.0, 0.3);
    let near = |tine: &Tine, at: Vec2| length(less(in_mm(tine.at), at)) < 0.1;
    let tines = case.plan(&by_hand);
    assert!(matches!(&tines[..], [tine] if near(tine, [8.0, -3.0])));
    case.painted.extend(below(-9.0, 4.0, 5.0, 0.3));
    let tines = case.plan(&by_hand);
    assert_eq!(tines.len(), 2);
    assert!(near(&tines[1], [-9.0, 4.0]));
    // A large one is spread over.
    case.painted = below(5.0, 0.0, 5.0, 8.0);
    let tines = case.plan(&by_hand);
    assert_eq!(tines.len(), 6);
    assert!(tines.iter().all(|tine| {
        let at = in_mm(tine.at);
        (-3.1..=13.1).contains(&at[0]) && at[1].abs() <= 8.1
    }));
    // With no support in reach under it there is none.
    case.covered.iter_mut().for_each(Vec::clear);
    assert!(case.plan(&by_hand).is_empty());
}

#[test]
fn a_patch_painted_over_a_dot_does_not_double_it() {
    let mut case = Case::hanging(30.0, 0.2);
    let six = case.plan(&settings());
    case.painted = below(0.0, 0.0, 5.0, 0.5);
    assert_eq!(case.plan(&settings()).len(), 6);
    // As far as can be from those there are.
    let free = |at: Vec2| {
        (six.iter())
            .map(|tine| length(less(in_mm(tine.at), at)))
            .fold(f64::MAX, f64::min)
    };
    let mut best = ([0.0; 2], 0.0);
    for x in -14..=14 {
        for y in -14..=14 {
            let at = [f64::from(x), f64::from(y)];
            if free(at) > best.1 {
                best = (at, free(at));
            }
        }
    }
    assert!(best.1 > 6.0);
    case.painted = below(best.0[0], best.0[1], 5.0, 0.5);
    assert_eq!(case.plan(&settings()).len(), 7);
}

#[test]
fn a_painted_steep_side_asks_for_beads() {
    let mut case = ball();
    let by_hand = AnchorSettings {
        auto: false,
        ..settings()
    };
    // Upright, by the ball's wall 2 mm up, 6 mm out.
    case.painted = square([
        [6.0, -0.5, 1.5],
        [6.0, 0.5, 1.5],
        [6.0, 0.5, 2.5],
        [6.0, -0.5, 2.5],
    ]);
    let tines = case.plan(&by_hand);
    assert_eq!(tines.len(), BEAD_LAYERS);
    for tine in &tines {
        let [from, to] = tine.beads[0].map(in_mm);
        assert!(to[0] > from[0] && (to[1] - from[1]).abs() < 1e-3);
        assert!(from[1].abs() < 0.2);
    }
}
