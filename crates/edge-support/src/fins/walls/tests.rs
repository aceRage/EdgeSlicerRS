//! The planner's and the slicer's tests of the reference
//! (tests/fff_print/test_fin_walls.cpp), on outlines worked out by hand.

use super::*;

fn ring(points: impl IntoIterator<Item = Vec2>) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: (points.into_iter())
                .map(|at| Point2::from_mm(at[0], at[1]))
                .collect(),
        },
        holes: Vec::new(),
    }
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> ExPolygon {
    ring([[x0, y0], [x1, y0], [x1, y1], [x0, y1]])
}

/// A part by its layers' tops, heights and outlines, each of those cut in
/// the middle of its layer.
struct Synth(Vec<(f64, f64, Vec<ExPolygon>)>);

impl Synth {
    fn new(heights: &[f64], section: impl Fn(f64) -> Vec<ExPolygon>) -> Self {
        let mut z = 0.0;
        let layers = heights.iter().map(|height| {
            let islands = section(z + 0.5 * height);
            z += height;
            (z, *height, islands)
        });
        Self(layers.collect())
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

    /// The first layer that reaches past `x`.
    fn ceiling(&self, x: f64) -> usize {
        let past = |at: &Point2| in_mm(*at)[0] > x;
        (self.0.iter())
            .position(|(_, _, islands)| {
                (islands.iter()).any(|island| island.contour.points.iter().any(past))
            })
            .unwrap()
    }
}

fn even(top: f64, height: f64) -> Vec<f64> {
    vec![height; (top / height + EPSILON) as usize]
}

/// 0.1 mm layers up to 8 mm and 0.3 mm ones from there.
fn uneven(top: f64) -> Vec<f64> {
    [
        vec![0.1; 80],
        vec![0.3; ((top - 8.0) / 0.3 + 0.99) as usize],
    ]
    .concat()
}

/// A post of 10 x 30 mm, `under` mm tall, with a slab of 30 x 30 x 2 mm on
/// it: 20 x 30 mm of it hang over, level.
fn ledge(under: f64) -> impl Fn(f64) -> Vec<ExPolygon> {
    move |z| match z {
        z if z < under => vec![rect(0.0, 0.0, 10.0, 30.0)],
        z if z < under + 2.0 => vec![rect(0.0, 0.0, 30.0, 30.0)],
        _ => Vec::new(),
    }
}

/// A post of 10 x 20 mm and `top` mm with a slope of 45 degrees on one side,
/// from `from` mm on 10 mm up.
fn chamfer(from: f64, top: f64) -> impl Fn(f64) -> Vec<ExPolygon> {
    move |z| match z {
        z if z >= top => Vec::new(),
        z => vec![rect(0.0, 0.0, 10.0 + (z - from).clamp(0.0, 10.0), 20.0)],
    }
}

/// A block with a bore through it along y, 8 mm up.
fn bored(radius: f64) -> impl Fn(f64) -> Vec<ExPolygon> {
    move |z| {
        let off: f64 = z - 8.0;
        if off.abs() >= radius {
            return vec![rect(0.0, 0.0, 20.0, 30.0)];
        }
        let half = (radius * radius - off * off).sqrt();
        vec![
            rect(0.0, 0.0, 10.0 - half, 30.0),
            rect(10.0 + half, 0.0, 20.0, 30.0),
        ]
    }
}

fn arc(radius: f64, from: f64, to: f64, steps: usize) -> impl Iterator<Item = Vec2> {
    (0..steps).map(move |step| {
        let turn = from + (to - from) * step as f64 / steps as f64;
        [radius * turn.cos(), radius * turn.sin()]
    })
}

/// A cone that stands on its point, 2 mm thick there, 45 degrees steep.
fn cone(z: f64) -> Vec<ExPolygon> {
    vec![ring(arc(2.0 + z, 0.0, std::f64::consts::TAU, 64))]
}

fn asked(walls: &str) -> WallSettings {
    let config = Settings::from_json(walls).unwrap();
    (WallSettings::from_settings(&config).unwrap().unwrap()).laid_with(0.42)
}

fn auto() -> WallSettings {
    asked(r#"{"support_fin_walls": "auto"}"#)
}

fn full() -> WallSettings {
    asked(r#"{"support_fin_walls": "full"}"#)
}

fn diamond() -> WallSettings {
    asked(r#"{"support_fin_walls": "auto", "support_fin_wall_cutouts": "diamond"}"#)
}

/// How far a layer may reach past the one under it, by an angle.
fn by_angle(layers: &[Layer<'_>], angle: f64) -> Vec<f64> {
    let reach = |under: &Layer<'_>| under.height / angle.to_radians().tan();
    (std::iter::once(0.0))
        .chain(layers.iter().map(reach))
        .take(layers.len())
        .collect()
}

/// The walls, looked over: each keeps the gap off the part on its layer and
/// the next, stands on what is under it but where it may begin on the part,
/// and has its tines where they are planned, from the wall into the part.
fn planned(part: &Synth, settings: &WallSettings, angle: f64, spots: &[Spot]) -> Plan {
    let layers = part.layers();
    let plan = plan(
        &layers,
        settings,
        &by_angle(&layers, angle),
        &[],
        &[],
        spots,
        &[],
    )
    .unwrap();
    let gap = distance(settings.fin.gap - 0.02);
    let mut under: Vec<ExPolygon> = Vec::new();
    for (index, slice) in plan.slices.iter().enumerate() {
        let here = whole([slice.body.as_slice(), &slice.tip_areas, &slice.cuts].concat()).unwrap();
        let near: Vec<ExPolygon> = (layers.iter().skip(index).take(2))
            .flat_map(|layer| layer.islands.iter().cloned())
            .collect();
        let near = edge_clip::offset_by(&whole(near).unwrap(), gap, Join::MITER).unwrap();
        assert!(both(&here, &near) < 1e-3, "layer {index}");
        if index > 0 && !settings.full {
            let wide = edge_clip::offset_by(&under, distance(0.001), Join::MITER).unwrap();
            let past = edge_clip::difference(&here, &wide).unwrap();
            // A corner cut short comes back pointed when slivers are dropped.
            assert!(area(&past) < 0.02, "layer {index}");
        }
        for ([from, to], _) in slice.tines.iter().zip(&slice.tine_areas) {
            assert!(plan.tines.contains(&index));
            let holds = |of: &[ExPolygon], at| crate::tree::geometry::contains(of, at);
            assert!(holds(&here, *from) && holds(layers[index].islands, *to));
            let fin = &settings.fin;
            let most = fin.gap + super::super::TINE_MAX_EXTRA_SPAN + fin.tine_depth;
            assert!(long(&[*from, *to]) < most + fin.line_width + 0.01);
        }
        under = here;
    }
    plan
}

/// How much two sets of regions have in common.
fn both(a: &[ExPolygon], b: &[ExPolygon]) -> f64 {
    area(&edge_clip::intersection(a, b).unwrap())
}

fn all(areas: &[Vec<ExPolygon>]) -> f64 {
    areas.iter().map(|areas| area(areas)).sum()
}

fn ends(wall: &Wall) -> [Vec2; 2] {
    [
        in_mm(*wall.centre.first().unwrap()),
        in_mm(*wall.centre.last().unwrap()),
    ]
}

#[test]
fn a_level_ledge_has_walls_along_its_edge_and_rows() {
    let part = Synth::new(&even(12.0, 0.2), ledge(10.0));
    let plan = planned(&part, &auto(), 30.0, &[]);
    assert_eq!(plan.regions.len(), 1);
    assert!(plan.regions[0].level && !plan.regions[0].curved);
    // Straight rows, and pieces along the edge that go round a corner.
    assert!(plan.walls.iter().any(|wall| wall.centre.len() > 2));
    assert!(plan.walls.iter().any(|wall| wall.centre.len() == 2));
    for wall in &plan.walls {
        assert_ne!(wall.centre.first(), wall.centre.last());
        assert!((SHORTEST - 0.01..RIM_LONGEST + 0.01).contains(&long(&wall.centre)));
        assert!(wall.tined.is_none());
    }
    assert!(plan.slices.iter().all(|slice| slice.tines.is_empty()));
    assert_eq!(plan.report.standing, plan.walls.len());
    let ceiling = part.ceiling(10.5);
    let over = area(&plan.overhangs[ceiling]);
    assert!(area(&plan.held[ceiling]) > 0.95 * over);
    assert!(plan.report.bare < 0.05 * over);
    // One line thick just under what they hold.
    assert!(!plan.slices[ceiling - 2].tips.is_empty());
}

#[test]
fn the_gap_over_a_wall_is_whole_layers() {
    let gap = |heights: Vec<f64>, asked: f64| {
        let part = Synth::new(&heights, ledge(10.0));
        let mut settings = auto();
        settings.fin.gap = asked;
        let plan = planned(&part, &settings, 30.0, &[]);
        let ceiling = part.ceiling(10.5);
        let last = (plan.foot[..ceiling].iter()).rposition(|foot| !foot.is_empty());
        let (top, height, _) = part.0[ceiling];
        let gap = top - height - part.0[last.unwrap()].0;
        (gap * 1e4).round() / 1e4
    };
    assert_eq!(gap(even(12.0, 0.2), 0.2), 0.2);
    assert_eq!(gap(even(12.0, 0.28), 0.2), 0.28);
    assert_eq!(gap(even(12.0, 0.2), 0.5), 0.6);
    assert_eq!(gap(uneven(12.0), 0.2), 0.3);
}

#[test]
fn a_slope_has_rows_down_it_with_tines_at_its_foot() {
    let part = Synth::new(&even(20.0, 0.2), chamfer(5.0, 20.0));
    let plan = planned(&part, &auto(), 50.0, &[]);
    assert_eq!(plan.regions.len(), 1);
    let region = &plan.regions[0];
    assert!(!region.level && !region.curved && region.uphill[0] > 0.95);
    // 20 mm wide, 10 mm apart, each from the part on.
    assert_eq!(plan.walls.len(), 2);
    for wall in &plan.walls {
        assert!(wall.tined.is_some());
        let [low, high] = ends(wall);
        assert!(unit(less(high, low))[0] > 0.99);
    }
    let mut tines = 0;
    for (slice, (top, _, _)) in plan.slices.iter().zip(&part.0) {
        for [_, to] in &slice.tines {
            tines += 1;
            assert!(*top > 4.8);
            let edge = 10.0 + (top - 0.1 - 5.0).max(0.0);
            assert!(edge - in_mm(*to)[0] > 0.28);
        }
    }
    assert!(tines >= 4);
    assert_eq!(tines, plan.report.tines);
}

#[test]
fn a_slope_has_the_same_rows_however_it_is_turned() {
    // Two on 20 mm. The reference has none here off the axes.
    for degrees in [0.0_f64, 7.0, 30.0, 45.0, 77.0, 90.0] {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let turned = |z| {
            let mut islands = chamfer(5.0, 20.0)(z);
            for at in islands.iter_mut().flat_map(|own| &mut own.contour.points) {
                let [x, y] = in_mm(*at);
                *at = Point2::from_mm(x * cos - y * sin, x * sin + y * cos);
            }
            islands
        };
        let plan = planned(&Synth::new(&even(20.0, 0.2), turned), &auto(), 50.0, &[]);
        let rows: Vec<f64> = (plan.walls.iter()).map(|wall| long(&wall.centre)).collect();
        assert_eq!(rows.len(), 2, "{degrees}");
        assert!(
            rows.iter().all(|row| (row - 8.6).abs() < 0.11),
            "{degrees} {rows:?}"
        );
    }
}

#[test]
fn a_spot_painted_under_a_ledge_has_a_wall() {
    let down = |x: f64, y: f64, z: f64| Spot {
        at: [x, y, z],
        normal: [0.0, 0.0, -1.0],
    };
    // Too narrow for a wall by itself.
    let part = Synth::new(&even(12.0, 0.2), |z| match z {
        z if z < 10.0 => vec![rect(0.0, 0.0, 10.0, 30.0)],
        _ => vec![rect(0.0, 0.0, 15.0, 30.0)],
    });
    // At one degree nothing here hangs over.
    assert!(planned(&part, &auto(), 1.0, &[]).walls.is_empty());
    let plan = planned(&part, &auto(), 1.0, &[down(12.5, 15.0, 10.0)]);
    assert!(plan.report.unreachable.is_empty());
    assert_eq!((plan.walls.len(), plan.report.standing), (1, 1));
    let ceiling = part.ceiling(10.5);
    let spot = [rect(12.4, 14.9, 12.6, 15.1)];
    assert!(both(&plan.held[ceiling], &spot) > 0.03);

    // Where one stands already there is no other.
    let wide = Synth::new(&even(12.0, 0.2), ledge(10.0));
    let without = planned(&wide, &auto(), 30.0, &[]).walls.len();
    let with = planned(&wide, &auto(), 30.0, &[down(20.0, 15.0, 10.0)]);
    assert_eq!(with.walls.len(), without);

    // Over another ledge none stands on the bed.
    let two = Synth::new(&even(20.0, 0.2), |z| match z {
        z if (8.0..10.0).contains(&z) => vec![rect(0.0, 0.0, 20.0, 30.0)],
        z if z > 18.0 => vec![rect(0.0, 0.0, 30.0, 30.0)],
        _ => vec![rect(0.0, 0.0, 10.0, 30.0)],
    });
    let plan = planned(&two, &auto(), 1.0, &[down(15.0, 15.0, 18.0)]);
    assert_eq!(plan.report.unreachable.len(), 1);
}

#[test]
fn what_fins_take_of_the_walls_is_counted() {
    let part = Synth::new(&even(12.0, 0.2), ledge(10.0));
    let layers = part.layers();
    let reaches = by_angle(&layers, 30.0);
    let with = |fins: ExPolygon| {
        let fins = vec![vec![fins]; layers.len()];
        plan(&layers, &auto(), &reaches, &[], &[], &[], &fins).unwrap()
    };
    let free = plan(&layers, &auto(), &reaches, &[], &[], &[], &[]).unwrap();
    let under = with(rect(10.3, -1.0, 31.0, 31.0));
    assert_eq!(under.report.standing, 0);
    assert_eq!(under.report.walls_lost, free.report.standing);
    assert!(under.held.iter().all(Vec::is_empty));
    let far = with(rect(-20.0, -20.0, -10.0, -10.0));
    assert_eq!(far.report, free.report);
    // One painted against supports is left out whole.
    let blocked = vec![vec![rect(29.0, 14.0, 31.0, 16.0)]; 5];
    let less = plan(&layers, &auto(), &reaches, &[], &blocked, &[], &[]).unwrap();
    assert!(less.report.standing < free.report.standing && less.report.standing > 0);
}

#[test]
fn walls_in_full_stand_on_the_part() {
    // Over a step that reaches further than what hangs over it.
    let part = Synth::new(&even(12.0, 0.2), |z| match z {
        z if z < 4.0 => vec![rect(0.0, 0.0, 32.0, 30.0)],
        z if z < 10.0 => vec![rect(0.0, 0.0, 10.0, 30.0)],
        _ => vec![rect(0.0, 0.0, 30.0, 30.0)],
    });
    let on_bed = planned(&part, &auto(), 30.0, &[]);
    let on_part = planned(&part, &full(), 30.0, &[]);
    assert_eq!(on_bed.report.on_part, 0);
    assert!(on_part.report.on_part > 0);
    let step = [rect(10.5, 0.5, 29.5, 29.5)];
    assert!(on_bed.foot.iter().all(|foot| both(foot, &step) < 1e-3));
    let first = (on_part.foot.iter()).position(|foot| both(foot, &step) > 0.1);
    let (top, height, _) = part.0[first.unwrap()];
    assert!((top - height - 4.2).abs() < 1e-6);
    assert!(on_part.report.bare < on_bed.report.bare - 50.0);
    let ceiling = (part.0.iter()).position(|(top, _, _)| *top > 10.1).unwrap();
    let over = both(&on_part.overhangs[ceiling], &step);
    assert!(both(&on_part.held[ceiling], &step) > 0.9 * over);
}

#[test]
fn walls_in_full_keep_out_of_small_holes() {
    let zone = [rect(6.5, -1.0, 13.5, 31.0)];
    let inside = |plan: &Plan| -> f64 { plan.foot.iter().map(|foot| both(foot, &zone)).sum() };
    let small = Synth::new(&even(16.0, 0.2), bored(2.5));
    let plan = planned(&small, &full(), 30.0, &[]);
    assert!(plan.regions.iter().any(|region| region.small_hole));
    assert!(inside(&plan) < 1e-3);
    assert_eq!(planned(&small, &auto(), 30.0, &[]).report.standing, 0);

    let large = Synth::new(&even(16.0, 0.2), bored(5.0));
    let plan = planned(&large, &full(), 30.0, &[]);
    assert!(!plan.regions.iter().any(|region| region.small_hole));
    // Its two sides close in on a ridge: that is not curved.
    assert!(!plan.regions.iter().any(|region| region.curved));
    assert!(plan.report.on_part > 0 && inside(&plan) > 1.0);
}

/// Neither do two of its walls come nearer than they are thick.
fn rows_apart(plan: &Plan, settings: &WallSettings) {
    for (index, wall) in plan.walls.iter().enumerate() {
        for other in &plan.walls[index + 1..] {
            let grown =
                edge_clip::thicken_by([other.centre.as_slice()], distance(settings.fin.thickness));
            let met = edge_clip::clip_lines(std::slice::from_ref(&wall.centre), &grown.unwrap());
            assert!(met.unwrap().is_empty(), "{wall:?} {other:?}");
        }
    }
}

#[test]
fn a_cone_has_rows_round_it() {
    let part = Synth::new(&even(18.0, 0.2), cone);
    for settings in [auto(), full()] {
        let plan = planned(&part, &settings, 50.0, &[]);
        assert_eq!(plan.regions.len(), 1);
        assert!(plan.regions[0].curved);
        rows_apart(&plan, &settings);
        let rows: Vec<[Vec2; 2]> = (plan.walls.iter())
            .filter(|wall| wall.tined.is_some())
            .map(ends)
            .collect();
        assert!(rows.len() >= 8);
        let mut turns = Vec::new();
        for [low, rim] in &rows {
            assert!(dot(unit(less(*rim, *low)), unit(*rim)) > 15.0_f64.to_radians().cos());
            assert!((length(*rim) - 19.3).abs() < 0.5);
            turns.push(rim[1].atan2(rim[0]));
        }
        if settings.full {
            continue;
        }
        assert_eq!(rows.len(), plan.walls.len());
        // As far apart as they may be, and some reach in to the point.
        turns.sort_by(f64::total_cmp);
        turns.push(turns[0] + std::f64::consts::TAU);
        for two in turns.windows(2) {
            assert!((5.0..10.5).contains(&((two[1] - two[0]) * 19.3)));
        }
        let long = rows.iter().filter(|[low, _]| length(*low) < 4.0).count();
        assert!(long >= 2 && long < rows.len());
        assert_eq!(plan.report.standing, plan.walls.len());
        assert!(plan.report.tines >= rows.len());
        assert!(all(&plan.held) > 0.8 * all(&plan.overhangs));
    }
}

#[test]
fn a_half_cone_has_rows_that_fan_out() {
    use std::f64::consts::FRAC_PI_2;
    let post = || rect(-10.0, -16.0, 0.0, 16.0);
    let part = Synth::new(&even(20.0, 0.2), |z| match z {
        z if z >= 14.0 => vec![post()],
        z => {
            let half = ring(arc(1.0 + z, -FRAC_PI_2, FRAC_PI_2 + 0.1, 33));
            whole(vec![post(), half]).unwrap()
        }
    });
    let plan = planned(&part, &auto(), 50.0, &[]);
    assert!(plan.regions.len() == 1 && plan.regions[0].curved);
    rows_apart(&plan, &auto());
    assert!(plan.walls.len() >= 4);
    for wall in &plan.walls {
        let [low, rim] = ends(wall);
        assert!(rim[0] > 0.0 && length(low) < length(rim));
        assert!(dot(unit(less(rim, low)), unit(rim)) > 20.0_f64.to_radians().cos());
    }
}

#[test]
fn a_cube_on_its_edge_has_rows_down_both_faces() {
    let half = 10.0 * std::f64::consts::SQRT_2;
    let part = Synth::new(&even(28.0, 0.2), |z| {
        let wide = z.min(2.0 * half - z);
        vec![rect(0.0, -wide, 20.0, wide)]
    });
    let plan = planned(&part, &auto(), 50.0, &[]);
    // Taken as one the two faces rise no way at all.
    assert!(plan.regions.len() == 1 && plan.regions[0].curved && plan.regions[0].level);
    rows_apart(&plan, &auto());
    let sides: Vec<bool> = (plan.walls.iter())
        .map(|wall| {
            let [low, rim] = ends(wall);
            assert!(unit(less(rim, low))[1].abs() > 0.99);
            rim[1] > 0.0
        })
        .collect();
    assert!(sides.iter().filter(|up| **up).count() >= 2);
    assert!(sides.iter().filter(|up| !**up).count() >= 2);
}

/// Windows take nothing but wall, and no layer reaches further over the one
/// under it than a roof of 55 degrees does.
fn windowed(part: &Synth, angle: f64, least: usize) -> Plan {
    let solid = planned(part, &auto(), angle, &[]);
    let cut = planned(part, &diamond(), angle, &[]);
    assert_eq!(solid.report.windows, 0);
    assert!(cut.report.windows >= least, "{}", cut.report.windows);
    assert_eq!(solid.report.standing, cut.report.standing);
    let mut under: Vec<ExPolygon> = Vec::new();
    for (index, (own, whole_one)) in cut.slices.iter().zip(&solid.slices).enumerate() {
        assert_eq!(own.tines, whole_one.tines);
        assert_eq!(own.tips.len(), whole_one.tips.len());
        let taken = area(&own.cuts);
        assert!((area(&own.body) + taken - area(&whole_one.body)).abs() < 2e-3);
        assert!((both(&own.cuts, &whole_one.body) - taken).abs() < 1e-3);
        assert!((area(&cut.foot[index]) - area(&solid.foot[index])).abs() < 2e-3);
        assert!((area(&cut.held[index]) - area(&solid.held[index])).abs() < 0.05);
        let here = [own.body.as_slice(), &own.tip_areas].concat();
        if index > 0 {
            let roof = part.0[index].1 / 55.0_f64.to_radians().tan() + 0.005;
            let wide = edge_clip::offset_by(&under, distance(roof), Join::MITER).unwrap();
            let past = area(&edge_clip::difference(&here, &wide).unwrap());
            assert!(past < 1e-3, "layer {index}: {past}");
        }
        under = here;
    }
    let bodies = |plan: &Plan| -> f64 { plan.slices.iter().map(|slice| area(&slice.body)).sum() };
    if least > 0 {
        assert!(bodies(&cut) < 0.95 * bodies(&solid));
    }
    cut
}

#[test]
fn no_layer_bridges_over_a_window() {
    windowed(&Synth::new(&even(22.0, 0.2), ledge(20.0)), 30.0, 3);
    windowed(&Synth::new(&even(22.0, 0.28), ledge(20.0)), 30.0, 3);
    windowed(&Synth::new(&even(12.0, 0.2), ledge(10.0)), 30.0, 1);
    windowed(&Synth::new(&uneven(22.0), ledge(20.0)), 30.0, 3);
    windowed(&Synth::new(&even(25.0, 0.2), cone), 50.0, 1);
    // Under 7 mm there is no room for one between the rails.
    let low = windowed(&Synth::new(&even(9.0, 0.2), ledge(7.0)), 30.0, 0);
    assert!(low.report.windows == 0 && low.report.standing > 0);
}

#[test]
fn no_window_is_where_a_tine_holds_on() {
    let part = Synth::new(&even(25.0, 0.2), chamfer(10.0, 25.0));
    let plan = windowed(&part, 50.0, 1);
    assert!(plan.report.tines >= 4);
    for (slice, (top, _, _)) in plan.slices.iter().zip(&part.0) {
        let near = edge_clip::offset_by(&slice.tine_areas, distance(1.95), Join::MITER).unwrap();
        for (other, (height, _, _)) in plan.slices.iter().zip(&part.0) {
            if (top - height).abs() < 1.19 {
                assert!(both(&other.cuts, &near) < 1e-4);
            }
        }
    }
}

#[test]
fn rails_posts_and_webs_are_whole() {
    let part = Synth::new(&even(22.0, 0.2), ledge(20.0));
    let layers = part.layers();
    let row = |from: f64, to: f64| {
        let plan = Plan {
            walls: vec![Wall {
                centre: vec![Point2::from_mm(20.0, from), Point2::from_mm(20.0, to)],
                top: 22.0,
                ..Wall::default()
            }],
            clear: super::super::clearance(&layers, 0.2, true).unwrap(),
            ..Plan::default()
        };
        let mut report = WallReport::default();
        let slices = slice(&layers, &diamond(), &plan, &[], &[], &mut report).unwrap();
        assert_eq!(report.standing, 1);
        let reach = |area: &ExPolygon| {
            let (low, high) = area.extents().unwrap();
            (in_mm(low)[1], in_mm(high)[1])
        };
        let mut cuts: Vec<(f64, Vec<(f64, f64)>)> = Vec::new();
        for (layer, slice) in layers.iter().zip(&slices) {
            let mut own: Vec<(f64, f64)> = slice.cuts.iter().map(reach).collect();
            own.sort_by(|a, b| a.0.total_cmp(&b.0));
            cuts.push((layer.top - layer.height, own));
        }
        cuts.retain(|(_, own)| !own.is_empty());
        (report.windows, cuts)
    };
    // 20 mm between the posts: three of 5.6 mm, 1.6 mm apart.
    let (windows, cuts) = row(3.0, 27.0);
    assert_eq!(windows, 3);
    for (bottom, own) in &cuts {
        assert!(*bottom >= windows::FOOT_RAIL - 1e-6);
        assert!(own[0].0 >= 4.99 && own[own.len() - 1].1 <= 25.01);
        assert!(own.windows(2).all(|two| two[1].0 - two[0].1 >= 1.59));
    }
    let widest = (cuts.iter().flat_map(|(_, own)| own)).fold(0.0_f64, |w, c| w.max(c.1 - c.0));
    assert!((windows::NARROWEST - 0.25..windows::WIDEST + 0.01).contains(&widest));
    // Too short for any, and just long enough for one side by side.
    assert_eq!(row(10.0, 16.5).0, 0);
    let (windows, cuts) = row(10.0, 17.5);
    assert!(windows >= 1);
    for (from, to) in cuts.iter().flat_map(|(_, own)| own) {
        assert!((0.5 * (from + to) - 13.75).abs() < 0.01 && to - from < 3.51);
    }
}
