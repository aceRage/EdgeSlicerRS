//! Those of the reference's tests/fff_print/test_stabilizers_v2.cpp and
//! test_stabilizer_ribs.cpp that need no whole print, on parts given by their
//! layers.

use super::*;
use crate::fins::synth::{Synth, both, even, rect, ring};

fn settings() -> StabilizerSettings {
    let settings = Settings::from_json(r#"{"stabilizer_supports": "auto"}"#).unwrap();
    StabilizerSettings {
        radius: 1.5,
        clearance: 1.0,
        ..StabilizerSettings::from_settings(&settings)
            .unwrap()
            .unwrap()
    }
}

fn disc(x: f64, radius: f64) -> ExPolygon {
    ring((0..72).map(|index| {
        let (sin, cos) = (std::f64::consts::TAU / 72.0 * f64::from(index)).sin_cos();
        [x + radius * cos, radius * sin]
    }))
}

/// A pin 6 mm across and 60 mm tall.
fn pin() -> Synth {
    Synth::new(&even(60.0, 0.2), |_| vec![disc(0.0, 3.0)])
}

fn planned(
    part: &Synth,
    settings: &StabilizerSettings,
    painted: &[Spot],
) -> (Plan, StabilizerReport) {
    let mut report = StabilizerReport::default();
    let plan = plan(&part.layers(), settings, painted, &mut report);
    (plan, report)
}

fn area(regions: &[ExPolygon]) -> f64 {
    regions.iter().map(ExPolygon::area_mm2).sum()
}

/// Every layer lies on the one under it, but for half a line, and none of it
/// is in the part.
fn is_printable(part: &Synth, slices: &[Vec<ExPolygon>]) {
    assert!(area(&slices[0]) > 1.0);
    for (index, pair) in slices.windows(2).enumerate() {
        let below = edge_clip::offset_by(&pair[0], distance(0.21), Join::MITER).unwrap();
        for island in pair[1].iter().filter(|island| island.area_mm2() > 0.04) {
            let own = std::slice::from_ref(island);
            assert!(both(own, &pair[0]) > 0.0, "layer {} in the air", index + 1);
            let past = edge_clip::difference(own, &below).unwrap();
            assert!(area(&past) < 0.02, "layer {}: {}", index + 1, area(&past));
        }
    }
    for (slice, (_, _, islands)) in slices.iter().zip(&part.0) {
        assert!(both(slice, islands) < 0.01);
    }
}

#[test]
fn there_are_none_unless_they_are_asked_for() {
    let of = |json: &str| {
        StabilizerSettings::from_settings(&Settings::from_json(json).unwrap()).unwrap()
    };
    assert_eq!(of("{}"), None);
    assert_eq!(of(r#"{"stabilizer_supports": "off"}"#), None);
    let manual = of(r#"{"stabilizer_supports": "manual"}"#).unwrap();
    assert!(!manual.auto && !manual.braced && manual.shape == Shape::Round);
    let filled = |json| of(json).unwrap().density;
    assert_eq!(filled(r#"{"stabilizer_supports": "auto"}"#), 0.15);
    let quarter = r#"{"stabilizer_supports": "auto", "stabilizer_infill_density": "25%"}"#;
    assert_eq!(filled(quarter), 0.25);
    // Two lines on each side at least.
    assert!((manual.laid_with(0.6).radius - 1.2).abs() < 1e-9);
    assert!((manual.laid_with(0.42).radius - 1.0).abs() < 1e-9);
}

#[test]
fn a_pin_has_a_pillar_in_each_direction_with_a_strut_to_each_ring() {
    let (plan, report) = planned(&pin(), &settings(), &[]);
    // Rings at 15, 30 and 45 mm, three points in each.
    assert_eq!((plan.struts.len(), plan.pillars.len()), (9, 3));
    assert_eq!((report.struts, report.pillars, report.braces), (9, 3, 0));
    for (index, pillar) in plan.pillars.iter().enumerate() {
        // As near as it may be, and up to the highest ring's strut.
        assert!((length(pillar.at) - (3.0 + 1.5 + 1.0)).abs() < 0.02);
        assert!((pillar.top - (45.0 - 2.5)).abs() < 0.11);
        assert_eq!(plan.ties(index).len(), 4);
        assert!((plan.longest_free(index) - 15.0).abs() < 0.11);
    }
    is_printable(&pin(), &slice(&pin().layers(), &settings(), &plan).unwrap());
}

/// No ring in the last millimetre of a part, also where something taller
/// beside it has the layers go on over it.
#[test]
fn a_taller_neighbour_puts_no_ring_at_a_parts_top() {
    let pin = |upto: f64| {
        Synth::new(&even(upto, 0.2), |z| match z < 15.8 {
            true => vec![disc(0.0, 3.0)],
            false => Vec::new(),
        })
    };
    for upto in [15.8, 60.0] {
        let (plan, _) = planned(&pin(upto), &settings(), &[]);
        assert_eq!(plan.struts.len(), 0, "{upto} mm");
    }
}

#[test]
fn a_tip_touches_the_part_or_keeps_the_gap_to_it() {
    let part = pin();
    for gap in [0.0, 0.3, 2.0] {
        let own = StabilizerSettings { gap, ..settings() };
        let (plan, _) = planned(&part, &own, &[]);
        let slices = slice(&part.layers(), &own, &plan).unwrap();
        is_printable(&part, &slices);
        // How near any of it is to the part, over the feet: those keep what
        // pillars keep to it.
        let near = |by: f64| {
            let grown = [disc(0.0, 3.0 + by)];
            slices[8..]
                .iter()
                .map(|slice| both(slice, &grown))
                .fold(0.0, f64::max)
        };
        assert!(near(gap - 0.01) < 0.01, "gap {gap}");
        assert!(near(gap + 0.1) > 0.01, "gap {gap}");
    }
}

#[test]
fn a_wide_or_tiny_piece_has_none() {
    let of = |radius: f64| {
        let part = Synth::new(&even(60.0, 0.2), |_| vec![disc(0.0, radius)]);
        planned(&part, &settings(), &[]).0.struts.len()
    };
    assert_eq!(of(3.0), 9);
    assert_eq!(of(10.5), 0);
    assert_eq!(of(0.7), 0);
}

#[test]
fn a_box_has_all_its_pillars_whichever_way_it_lies() {
    // Struts at 120 and 240 degrees leave its long walls at just the 30
    // degrees that are far enough; the reference has one pillar of the three
    // where those lie along y.
    for (wide, deep) in [(5.0, 15.0), (15.0, 5.0)] {
        let part = Synth::new(&even(60.0, 0.2), |_| vec![rect(-wide, -deep, wide, deep)]);
        let (plan, _) = planned(&part, &settings(), &[]);
        assert_eq!((plan.struts.len(), plan.pillars.len()), (9, 3));
        is_printable(&part, &slice(&part.layers(), &settings(), &plan).unwrap());
    }
}

#[test]
fn a_pillar_with_a_wide_foot_keeps_off_the_part() {
    let own = StabilizerSettings {
        foot_radius: 4.0,
        ..settings()
    }
    .laid_with(0.42);
    let part = pin();
    let (plan, _) = planned(&part, &own, &[]);
    assert_eq!(plan.pillars.len(), 3);
    let slices = slice(&part.layers(), &own, &plan).unwrap();
    is_printable(&part, &slices);
    let first = &plan.pillars[0];
    // Wide on the bed, with its foot, and as wide as any at its top.
    let across = |index: usize| {
        let own = [ellipse(first.at, [1.0, 0.0], 5.6, 5.6)];
        both(&slices[index], &own)
    };
    assert!((across(0) - PI * 4.9 * 4.9).abs() < 2.0, "{}", across(0));
    assert!(
        (across(200) - PI * 1.64 * 1.64).abs() < 0.8,
        "{}",
        across(200)
    );
    let clear = |off: f64| [disc(0.0, 3.0 + off)];
    assert!((slices[8..40].iter()).all(|slice| both(slice, &clear(0.85)) < 0.01));
}

#[test]
fn braces_tie_pillars_at_45_degrees_and_keep_off_the_part() {
    // Six around a pin, with feet so wide that they stand 7 mm apart: the
    // straight way from one to the next keeps off the part.
    let own = StabilizerSettings {
        points: 6,
        foot_radius: 3.0,
        braced: true,
        ..settings()
    };
    let part = pin();
    let (plan, _) = planned(&part, &own, &[]);
    assert!(plan.braces.len() >= 6, "{}", plan.braces.len());
    for pillar in 0..plan.pillars.len() {
        assert!(plan.longest_free(pillar) <= own.free + 0.01);
    }
    for brace in &plan.braces {
        assert!(brace.span() <= own.span && brace.from_z > SQRT_2 * own.radius);
        assert!((brace.top() - brace.from_z - brace.span()).abs() < 1e-9);
        assert!(brace.top() <= plan.pillars[brace.upper].top + 1e-3);
    }
    is_printable(&part, &slice(&part.layers(), &own, &plan).unwrap());
}

#[test]
fn a_brace_through_the_part_or_too_long_is_none() {
    let braced = StabilizerSettings {
        braced: true,
        ..settings()
    };
    // Three around a pin: the part is between any two.
    let (plan, _) = planned(&pin(), &braced, &[]);
    assert!(plan.braces.is_empty());
    let short = StabilizerSettings {
        points: 6,
        foot_radius: 3.0,
        span: 5.0,
        ..braced
    };
    let (plan, _) = planned(&pin(), &short, &[]);
    assert!(plan.braces.is_empty());
}

#[test]
fn columns_are_made_of_all_pillars_or_of_tall_ones_alone() {
    let part = pin();
    let all = StabilizerSettings {
        shape: Shape::Column,
        ..settings()
    };
    let (plan, report) = planned(&part, &all, &[]);
    assert_eq!((report.pillars, report.columns), (3, 3));
    let slices = slice(&part.layers(), &all, &plan).unwrap();
    is_printable(&part, &slices);
    // 6 by 10 mm with round corners, at mid height, three of them.
    let round = (4.0 - PI) * 1.0;
    let ground = area(&slices[60]);
    assert!((ground - 3.0 * (60.0 - round)).abs() < 1.0, "{ground}");

    let tall = StabilizerSettings {
        shape: Shape::Auto,
        ..settings()
    };
    assert_eq!(planned(&part, &tall, &[]).1.columns, 3);
    let taller = StabilizerSettings {
        column_from: 50.0,
        ..tall.clone()
    };
    assert_eq!(planned(&part, &taller, &[]).1.columns, 0);
    // One that is held often enough stays round.
    let braced = StabilizerSettings {
        points: 6,
        foot_radius: 3.0,
        braced: true,
        ..tall
    };
    assert_eq!(planned(&part, &braced, &[]).1.columns, 0);
}

fn spot(at: [f64; 3], normal: [f64; 3]) -> Spot {
    Spot { at, normal }
}

#[test]
fn a_painted_spot_has_a_strut_unless_one_is_there() {
    let part = pin();
    let manual = StabilizerSettings {
        auto: false,
        ..settings()
    };
    let (none, report) = planned(&part, &manual, &[]);
    assert!(none.struts.is_empty() && report.unreachable.is_empty());
    let side = spot([0.0, 3.0, 22.0], [0.0, 1.0, 0.0]);
    let (plan, _) = planned(&part, &manual, &[side]);
    assert_eq!(plan.struts.len(), 1);
    assert!(plan.struts[0].way[1] > 0.999 && (plan.struts[0].tip_z - 22.0).abs() < 0.11);
    // Where a ring's is already, and far off the part.
    let known = spot([3.0, 0.0, 15.0], [1.0, 0.0, 0.0]);
    let (plan, report) = planned(&part, &settings(), &[known]);
    assert_eq!((plan.struts.len(), report.unreachable.len()), (9, 0));
    let (plan, report) = planned(&part, &manual, &[spot([20.0, 0.0, 15.0], [1.0, 0.0, 0.0])]);
    assert_eq!((plan.struts.len(), report.unreachable.len()), (0, 1));
    // Too low for a strut that comes down at 45 degrees.
    let (plan, report) = planned(&part, &manual, &[spot([3.0, 0.0, 1.0], [1.0, 0.0, 0.0])]);
    assert_eq!((plan.struts.len(), report.unreachable.len()), (0, 1));
}

#[test]
fn a_strut_turns_aside_from_what_is_in_its_way() {
    // A second pin 6 mm from the first, straight before the painted spot.
    let part = Synth::new(&even(60.0, 0.2), |_| vec![disc(0.0, 3.0), disc(9.0, 2.0)]);
    let manual = StabilizerSettings {
        auto: false,
        ..settings()
    };
    let (plan, report) = planned(&part, &manual, &[spot([3.0, 0.0, 30.0], [1.0, 0.0, 0.0])]);
    assert_eq!((plan.struts.len(), report.unreachable.len()), (1, 0));
    assert!(plan.struts[0].way[0] < 0.9);
    is_printable(&part, &slice(&part.layers(), &manual, &plan).unwrap());
}

#[test]
fn a_face_painted_whole_has_a_spot_for_every_ring() {
    // Two triangles, 60 mm tall: the reference has two spots of them.
    let corner = |x: f64, z: f64| [x, -3.0, z];
    let face = [
        [corner(-3.0, 0.0), corner(3.0, 0.0), corner(3.0, 60.0)],
        [corner(-3.0, 0.0), corner(3.0, 60.0), corner(-3.0, 60.0)],
    ];
    let spots = crate::fins::paint::spots_up(&crate::fins::paint::patches(&face), 15.0);
    let heights: Vec<f64> = spots.iter().map(|spot| spot.at[2]).collect();
    assert_eq!(heights.len(), 4);
    for (at, height) in heights.iter().enumerate() {
        assert!((height - (7.5 + 15.0 * at as f64)).abs() < 1e-6);
    }
}

#[test]
fn infill_is_laid_where_a_body_is_wide_and_never_in_its_first_and_last_layers() {
    let own = StabilizerSettings {
        walls: 2,
        density: 0.2,
        ..settings()
    };
    let wide = vec![vec![rect(0.0, 0.0, 6.0, 10.0)]; 20];
    let found = sparse(&wide, &own, 0.42, 0.42).unwrap();
    assert!(found[..2].iter().chain(&found[17..]).all(Vec::is_empty));
    assert!(
        found[2..17]
            .iter()
            .all(|layer| (area(layer) - 4.32 * 8.32).abs() < 0.01)
    );
    let thin = vec![vec![rect(0.0, 0.0, 2.9, 10.0)]; 20];
    assert!(
        sparse(&thin, &own, 0.42, 0.42)
            .unwrap()
            .iter()
            .all(Vec::is_empty)
    );
    let solid = StabilizerSettings { walls: 0, ..own };
    assert!(
        sparse(&wide, &solid, 0.42, 0.42)
            .unwrap()
            .iter()
            .all(Vec::is_empty)
    );
}

mod ribs {
    use super::*;
    use crate::fins::Slice;
    use crate::stabilizers::ribs;

    fn settings() -> StabilizerSettings {
        StabilizerSettings {
            shape: Shape::Rib,
            ..super::settings()
        }
        .laid_with(0.42)
    }

    fn laid(
        part: &Synth,
        settings: &StabilizerSettings,
        painted: &[Spot],
        obstacles: &[Vec<ExPolygon>],
    ) -> (Vec<ribs::Rib>, Vec<Slice>, StabilizerReport) {
        let mut report = StabilizerReport::default();
        let layers = part.layers();
        let ribs = ribs::plan(&layers, settings, painted, &mut report).unwrap();
        let slices = ribs::slice(&layers, settings, &ribs, obstacles, &mut report).unwrap();
        (ribs, slices, report)
    }

    #[test]
    fn a_tine_is_laid_every_so_often_from_the_grip_up() {
        let part = Synth::new(&even(60.0, 0.2), |_| Vec::new());
        let heights = |spacing: f64, from: f64, top: f64| -> Vec<usize> {
            let own = StabilizerSettings {
                tine_spacing: spacing,
                grip_from: from,
                ..settings()
            };
            ribs::tine_layers(&part.layers(), &own, top)
        };
        let at = |index: usize| 0.1 + 0.2 * index as f64;
        let every: Vec<usize> = heights(6.0, 0.0, 45.0);
        assert_eq!(every.len(), 7);
        assert!(
            (every.iter().enumerate())
                .all(|(k, index)| (at(*index) - 6.0 * (k + 1) as f64).abs() < 0.11)
        );
        let from: Vec<usize> = heights(8.0, 10.0, 45.0);
        assert_eq!(from.len(), 5);
        assert!(
            (from.iter().enumerate())
                .all(|(k, index)| (at(*index) - (10.0 + 8.0 * k as f64)).abs() < 0.11)
        );
        assert_eq!(heights(8.0, 10.0, 20.0).len(), 2);
        assert!(heights(0.0, 0.0, 45.0).is_empty());
        let fine = heights(0.1, 1.0, 10.0);
        assert!(fine.len() > 10 && fine.windows(2).all(|pair| pair[1] - pair[0] >= 2));
    }

    #[test]
    fn a_pin_has_one_in_each_direction_with_tines_to_it() {
        let part = pin();
        let (ribs, slices, report) = laid(&part, &settings(), &[], &[]);
        assert_eq!((report.ribs_planned, report.ribs_standing), (3, 3));
        assert_eq!((report.ribs_lost, report.tines_skipped), (0, 0));
        assert_eq!(report.tines, 21);
        for rib in &ribs {
            assert!((rib.top - 45.0).abs() < 0.11 && (rib.edge - 3.0).abs() < 0.01);
            assert!((rib.thickness - 1.38).abs() < 1e-3);
            assert!((rib.depth_at(0.0) - 6.75).abs() < 0.02);
            assert!((rib.depth_at(rib.top) - 4.0).abs() < 1e-9);
        }
        let near = [disc(0.0, 3.19)];
        assert!(slices.iter().all(|slice| both(&slice.body, &near) < 1e-3));
        let into = [disc(0.0, 2.95)];
        for slice in slices.iter().filter(|slice| !slice.tines.is_empty()) {
            assert_eq!(slice.tines.len(), 3);
            assert!(both(&slice.tine_areas, &into) > 0.05);
        }
        let bodies: Vec<_> = slices.iter().map(|slice| slice.body.clone()).collect();
        is_printable(&part, &bodies);
    }

    #[test]
    fn a_rib_follows_a_part_that_draws_back() {
        // A cone: a rib closes in as fast as that does, with all its tines.
        let cone = Synth::new(&even(58.0, 0.2), |z| {
            vec![disc(0.0, 8.0 * (1.0 - z / 60.0))]
        });
        let (_, slices, report) = laid(&cone, &settings(), &[], &[]);
        assert_eq!((report.ribs_standing, report.tines_skipped), (3, 0));
        let gap = [disc(0.0, 8.0 * (1.0 - 30.1 / 60.0) + 0.6)];
        assert!(both(&slices[150].body, &gap) > 0.1);
        // A step of 3 mm at 20 mm: it takes 3 mm to close in, and what of the
        // comb is over it before that has nothing to hold on to.
        let step = Synth::new(&even(60.0, 0.2), |z| {
            vec![disc(0.0, if z < 20.0 { 5.0 } else { 2.0 })]
        });
        let own = StabilizerSettings {
            tine_spacing: 1.0,
            grip_from: 20.4,
            ..settings()
        };
        let (_, slices, report) = laid(&step, &own, &[], &[]);
        assert!(report.tines_skipped >= 3);
        let bodies: Vec<_> = slices.iter().map(|slice| slice.body.clone()).collect();
        is_printable(&step, &bodies);
    }

    #[test]
    fn two_pieces_in_a_line_have_one_each() {
        let part = Synth::new(&even(60.0, 0.2), |_| vec![disc(0.0, 3.0), disc(30.0, 3.0)]);
        let (ribs, slices, report) = laid(&part, &settings(), &[], &[]);
        assert_eq!((ribs.len(), report.ribs_standing), (6, 6));
        assert!(
            slices
                .iter()
                .zip(&part.0)
                .all(|(slice, (_, _, part))| { both(&slice.body, part) < 1e-3 })
        );
    }

    #[test]
    fn a_spot_over_where_a_rib_ends_is_not_reached() {
        let part = pin();
        let manual = StabilizerSettings {
            auto: false,
            ..settings()
        };
        let at = |z: f64| spot([3.0, 0.0, z], [1.0, 0.0, 0.0]);
        let (mut ribs, _, report) = laid(&part, &manual, &[at(20.0), at(40.0)], &[]);
        assert_eq!((ribs.len(), report.unreachable.len()), (1, 0));
        assert!((ribs[0].top - 40.0).abs() < 0.11);
        // As if something had ended it 10 mm lower.
        ribs[0].top -= 10.0;
        let mut report = StabilizerReport::default();
        ribs::slice(&part.layers(), &manual, &ribs, &[], &mut report).unwrap();
        assert_eq!(report.unreachable.len(), 1);
        assert_eq!(report.unreachable[0][2], 40.0);
        let (none, _, report) = laid(&part, &manual, &[], &[]);
        assert!(none.is_empty() && report.unreachable.is_empty());
    }

    #[test]
    fn what_is_laid_already_takes_a_ribs_place() {
        let part = pin();
        let beside = vec![vec![rect(2.0, -4.0, 20.0, 4.0)]; 300];
        let (_, slices, report) = laid(&part, &settings(), &[], &beside);
        assert_eq!((report.ribs_standing, report.ribs_lost), (3, 1));
        assert_eq!((report.tines, report.tines_skipped), (14, 7));
        for slice in &slices {
            assert!(both(&slice.body, &beside[0]) < 1e-3);
        }
    }
}
