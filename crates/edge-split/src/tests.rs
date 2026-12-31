//! The reference's own cases (tests/libslic3r/test_split_to_volume.cpp),
//! and the port's own.

use std::collections::BTreeSet;

use edge_geom::{ExPolygon, Point2, Polygon};
use edge_mesh::{Mesh, Transform, boolean::check, primitives, split::neighbours};

use super::*;

fn square(side: f64, height: f64) -> PrinterVolume {
    PrinterVolume {
        bed: vec![[0.0, 0.0], [side, 0.0], [side, side], [0.0, side]],
        height,
        ..PrinterVolume::default()
    }
}

/// A box of exactly this size, no margins.
fn room(x: f64, y: f64, z: f64) -> Usable {
    Usable {
        valid: true,
        rect: [[0.0; 2], [x, y]],
        size: [x, y, z],
        printer: [x, y, z],
        ..Usable::default()
    }
}

fn on_256() -> Usable {
    usable(&square(256.0, 256.0), 5.0, 5.0, false)
}

fn boxes(all: &[([f32; 3], [f32; 3])]) -> Mesh {
    let mut out = Mesh::default();
    for (size, at) in all {
        let max = std::array::from_fn(|a| at[a] + size[a]);
        let one = Mesh::from_triangle_soup(primitives::cuboid(*at, max));
        out.append(&one, &Transform::IDENTITY);
    }
    out
}

fn block(x: f32, y: f32, z: f32) -> Mesh {
    boxes(&[([x, y, z], [0.0; 3])])
}

/// Two pillars 50 mm square and 300 mm tall, 200 mm apart, on a base of
/// 300 by 50 mm, 50 mm tall.
fn u_shape() -> Mesh {
    let outline = vec![
        [0.0, 0.0],
        [300.0, 0.0],
        [300.0, 300.0],
        [250.0, 300.0],
        [250.0, 50.0],
        [50.0, 50.0],
        [50.0, 300.0],
        [0.0, 300.0],
    ];
    let mut mesh = primitives::prism(&[(outline, Vec::new())], 0.0, 50.0).unwrap();
    for v in &mut mesh.vertices {
        *v = [v[0], 50.0 - v[2], v[1]];
    }
    assert!(mesh.signed_volume() > 0.0);
    mesh
}

/// A bar 60 mm square with a neck 10 mm square.
fn necked(length: f32, from: f32, to: f32) -> Mesh {
    boxes(&[
        ([from, 60.0, 60.0], [0.0; 3]),
        ([to - from, 10.0, 10.0], [from, 25.0, 25.0]),
        ([length - to, 60.0, 60.0], [to, 0.0, 0.0]),
    ])
}

/// What a dowel's hole takes: its radius and the tolerance.
fn planned(mesh: &Mesh, room: &Usable, options: &Options) -> Plan {
    let footprint = |diameter: f64, _: f64| 0.5 * diameter + options.dowels.tolerance;
    let fit = Fit {
        footprint: &footprint,
        extra_depth: 0.5 * options.dowels.depth_tolerance,
    };
    plan(mesh, room, options, &fit, &|| false).unwrap()
}

fn plain(mesh: &Mesh, room: &Usable) -> Plan {
    planned(mesh, room, &Options::default())
}

fn with_dowels() -> Options {
    let mut out = Options::default();
    out.dowels.enabled = true;
    out
}

fn adjusting() -> Options {
    Options {
        adjust: true,
        ..Options::default()
    }
}

fn pin(axis: usize, index: usize, at: f64) -> PinnedPlane {
    PinnedPlane { axis, index, at }
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> ExPolygon {
    outline::rectangle([[x0, y0], [x1, y1]])
}

#[track_caller]
fn near(a: f64, b: f64, by: f64) {
    assert!((a - b).abs() <= by, "{a} is not {b}");
}

macro_rules! said {
    ($plan:expr, $like:pat) => {
        $plan.warnings.iter().any(|w| matches!(w, $like))
    };
}

fn spans(plan: &Plan, axis: usize) -> Vec<f64> {
    let ends: Vec<f64> = std::iter::once(plan.bounds.min[axis])
        .chain(plan.positions(axis))
        .chain([plan.bounds.max[axis]])
        .collect();
    ends.windows(2).map(|pair| pair[1] - pair[0]).collect()
}

#[test]
fn the_box_a_part_may_take() {
    let out = on_256();
    assert!(out.valid && !out.not_rectangular && !out.has_reach);
    assert_eq!(out.size, [246.0, 246.0, 251.0]);
    let tight = usable(&square(256.0, 256.0), 10.0, 20.0, false);
    assert_eq!(tight.size, [236.0, 236.0, 236.0]);
    assert!(!usable(&square(256.0, 256.0), 200.0, 5.0, false).valid);

    // Losing 18 mm of x keeps more than losing 28 mm of y.
    let mut cornered = square(256.0, 256.0);
    cornered.excluded.push([[0.0, 0.0], [18.0, 28.0]]);
    let out = usable(&cornered, 5.0, 5.0, false);
    assert!(out.less_excluded);
    near(out.rect[0][0], 18.0, 1e-9);
    near(out.size[0], 228.0, 1e-9);
    near(out.size[1], 246.0, 1e-9);
    cornered.excluded.push([[-1.0, -1.0], [300.0, 300.0]]);
    assert!(!usable(&cornered, 5.0, 5.0, false).valid);

    // A round bed's inscribed square.
    let turn = std::f64::consts::TAU / 360.0;
    let round = PrinterVolume {
        bed: (0..360)
            .map(|k| {
                [
                    100.0 * (f64::from(k) * turn).cos(),
                    100.0 * (f64::from(k) * turn).sin(),
                ]
            })
            .collect(),
        height: 200.0,
        ..PrinterVolume::default()
    };
    let out = usable(&round, 0.0, 0.0, false);
    assert!(out.not_rectangular && out.round);
    near(out.size[0], 200.0 / 2f64.sqrt(), 0.02);

    // What every nozzle reaches, and how high the lower of them prints.
    let two = PrinterVolume {
        every_nozzle: Some([[25.0, 0.0], [325.0, 320.0]]),
        nozzle_heights: vec![320.0, 325.0],
        ..square(350.0, 325.0)
    };
    let all = usable(&two, 5.0, 5.0, false);
    assert!(all.has_reach && !all.less_reach);
    assert_eq!(all.size, [340.0, 340.0, 315.0]);
    let shared = usable(&two, 5.0, 5.0, true);
    assert!(shared.less_reach);
    assert_eq!(shared.size, [290.0, 310.0, 315.0]);
}

#[test]
fn even_parts() {
    let plan = plain(&block(600.0, 200.0, 300.0), &on_256());
    assert!(plan.valid);
    assert_eq!(plan.counts, [3, 1, 2]);
    near(plan.positions(0)[0], 200.0, 1e-4);
    near(plan.positions(0)[1], 400.0, 1e-4);
    near(plan.positions(2)[0], 150.0, 1e-4);
    assert_eq!(plan.parts.len(), 6);
    for part in &plan.parts {
        assert!(!part.empty && part.fits);
        for (side, asked) in part.bounds.size().into_iter().zip([200.0, 200.0, 150.0]) {
            near(side, asked, 1e-3);
        }
    }
    assert_eq!(plan.parts[plan.cell_index([1, 0, 1])].name, "X2-Z2");
    assert_eq!(plan.planes[0].name(), "X1");
    assert_eq!(plan.planes[2].name(), "Z1");
    // Two planes across x with two layers each, one across z with three.
    assert_eq!(plan.faces.len(), 7);
    assert_eq!(plan.warnings, []);
}

#[test]
fn the_longest_first() {
    let options = Options {
        layout: Layout::FullSizeFirst,
        ..Options::default()
    };
    let out = planned(&block(600.0, 200.0, 300.0), &on_256(), &options);
    near(out.positions(0)[0], 246.0, 1e-4);
    near(out.positions(0)[1], 492.0, 1e-4);
    near(out.positions(2)[0], 251.0, 1e-4);
    // Planes at 246 and 492 would leave a last part of 8 mm.
    let out = planned(&block(500.0, 100.0, 100.0), &on_256(), &options);
    near(out.positions(0)[1], 490.0, 1e-4);
    assert!(out.kept().all(|piece| piece.fits));
}

#[test]
fn what_does_not_fit_is_said() {
    let tall = block(100.0, 100.0, 400.0);
    let plan = plain(&tall, &on_256());
    assert_eq!(plan.too_long, [false, false, true]);
    let names: Vec<&str> = plan.pieces.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Z1", "Z2"]);
    let kept_whole = Options {
        axes: [true, true, false],
        ..Options::default()
    };
    let plan = planned(&tall, &on_256(), &kept_whole);
    assert!(plan.valid && plan.planes.is_empty());
    assert!(said!(plan, Warning::PartDoesNotFit { piece: 0 }));
    // A plane put too far off.
    let moved = Options {
        pinned: vec![pin(2, 0, 50.0)],
        ..Options::default()
    };
    let plan = planned(&tall, &on_256(), &moved);
    assert!(plan.planes[0].pinned);
    near(plan.planes[0].at, 50.0, 1e-9);
    near(plan.planes[0].nominal, 200.0, 1e-4);
    assert!(said!(plan, Warning::PartDoesNotFit { piece: 1 }));

    let plan = plain(&block(600.0, 600.0, 600.0), &room(1.0, 1.0, 1.0));
    assert!(!plan.valid);
    assert_eq!(
        plan.warnings,
        [Warning::TooManyParts { cells: 216_000_000 }]
    );
    let plan = plain(&tall, &Usable::default());
    assert_eq!(plan.warnings, [Warning::NoUsableVolume]);
}

#[test]
fn a_cell_deep_inside_is_a_whole_part() {
    let plan = plain(&block(300.0, 300.0, 300.0), &room(110.0, 110.0, 110.0));
    assert_eq!(plan.pieces.len(), 27);
    assert_eq!(plan.mates.len(), 54);
    assert_eq!(plan.faces.len(), 54);
    for piece in &plan.pieces {
        near(piece.volume, 1e6, 1.0);
        near(piece.contact, 1e4, 0.01);
    }
    let middle = &plan.parts[plan.cell_index([1, 1, 1])];
    middle
        .bounds
        .size()
        .iter()
        .for_each(|s| near(*s, 100.0, 1e-3));
}

#[test]
fn empty_cells_make_no_parts() {
    let plan = plain(&u_shape(), &room(100.0, 100.0, 205.0));
    assert_eq!(plan.counts, [3, 1, 2]);
    assert!(plan.parts[plan.cell_index([1, 0, 1])].empty);
    assert_eq!(plan.pieces.len(), 5);
    let codes: Vec<&str> = plan.faces.iter().map(|f| f.code.as_str()).collect();
    assert_eq!(codes, ["X1.1", "X2.1", "Z1.1", "Z1.2"]);
    let sum: f64 = plan.pieces.iter().map(|piece| piece.volume).sum();
    near(sum, u_shape().signed_volume(), 200.0);
    assert_eq!(plan.warnings, []);
    assert_eq!(plan, plain(&u_shape(), &room(100.0, 100.0, 205.0)));
}

#[test]
fn thin_walls_look_hollow() {
    let mut shell = block(200.0, 200.0, 200.0);
    let mut inner = boxes(&[([196.0; 3], [2.0; 3])]);
    inner.triangles.iter_mut().for_each(|t| t.swap(1, 2));
    shell.append(&inner, &Transform::IDENTITY);
    let plan = plain(&shell, &room(150.0, 150.0, 250.0));
    let wall = plan.warnings.iter().find_map(|w| match w {
        Warning::Hollow { wall, .. } => Some(*wall),
        _ => None,
    });
    assert!((0.5..5.0).contains(&wall.unwrap()));
    // The hollow is of the pieces round it.
    assert_eq!(plan.pieces.len(), 4);
    let sum: f64 = plan.pieces.iter().map(|piece| piece.volume).sum();
    near(sum, 200f64.powi(3) - 196f64.powi(3), 10.0);
    let solid = plain(&block(200.0, 200.0, 200.0), &room(150.0, 150.0, 250.0));
    assert!(!said!(solid, Warning::Hollow { .. }));
}

/// A model too large for the grid's part of it falls apart: the pillars of
/// the U above the plane are two pieces.
#[test]
fn loose_pieces_are_parts_of_their_own() {
    let plan = planned(&u_shape(), &room(400.0, 400.0, 205.0), &with_dowels());
    let names: Vec<&str> = plan.pieces.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Z1", "Z2_a", "Z2_b"]);
    let codes: Vec<&str> = plan.mates.iter().map(|m| m.code.as_str()).collect();
    assert_eq!(codes, ["Z1.1A", "Z1.1B"]);
    for (index, mate) in plan.mates.iter().enumerate() {
        assert_eq!(mate.below, 0);
        assert!(!mate.sites.is_empty());
        for &site in &mate.sites {
            let site = &plan.sites[site];
            assert_eq!(site.mate, index);
            assert!(site.name.starts_with(&format!("{}-", mate.code)));
            let at = Point2::from_mm(site.at[0], site.at[1]);
            assert!(outline::holds(&mate.patches[0], at));
        }
    }
    // Every corner is of the piece it stands in.
    for (v, piece) in u_shape().vertices.iter().zip(&plan.vertex_piece) {
        let piece = &plan.pieces[piece.unwrap()];
        assert!(piece.bounds.holds(v.map(f64::from), 1e-3));
    }
}

#[test]
fn small_pieces_are_said_and_left_out_when_asked() {
    let room = room(400.0, 400.0, 299.9);
    // 0.2 mm off the top: two tips of 500 mm³.
    let mut options = Options {
        pinned: vec![pin(2, 0, 299.8)],
        ..Options::default()
    };
    let plan = planned(&u_shape(), &room, &options);
    let names: Vec<&str> = plan.pieces.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Z1", "Z2_a_tiny", "Z2_b_tiny"]);
    let small: Vec<f64> = plan
        .warnings
        .iter()
        .filter_map(|w| match w {
            Warning::SmallPart { volume, .. } => Some(*volume),
            _ => None,
        })
        .collect();
    assert_eq!(small.len(), 2);
    small.iter().for_each(|volume| near(*volume, 500.0, 0.5));

    options.discard_small = true;
    let plan = planned(&u_shape(), &room, &options);
    assert_eq!(plan.kept().count(), 1);
    assert!(plan.mates.is_empty());
    let Some(Warning::DiscardedPieces { count: 2, volume }) = plan.warnings.last() else {
        panic!("{:?}", plan.warnings);
    };
    near(*volume, 1000.0, 1.0);

    options.small_volume = 400.0;
    let plan = planned(&u_shape(), &room, &options);
    assert_eq!(plan.kept().count(), 3);
    assert!(!said!(plan, Warning::SmallPart { .. }));
}

#[test]
fn bodies_through_one_another_stay_together() {
    let two = boxes(&[
        ([100.0, 40.0, 40.0], [0.0; 3]),
        ([100.0, 40.0, 40.0], [50.0, 0.0, 0.0]),
    ]);
    assert_eq!(plain(&two, &room(100.0, 100.0, 100.0)).pieces.len(), 2);
    let apart = boxes(&[
        ([150.0, 40.0, 40.0], [0.0; 3]),
        ([150.0, 40.0, 40.0], [0.0, 60.0, 0.0]),
    ]);
    assert_eq!(plain(&apart, &room(100.0, 120.0, 100.0)).pieces.len(), 4);
}

#[test]
fn places_for_dowels_on_a_face() {
    let face = rect(0.0, 0.0, 60.0, 40.0);
    let all = [[-1.0, -1.0], [61.0, 41.0]];
    let inset = 6.1;
    let pick = |allowed, most, spacing| {
        pick_sites(&face, allowed, inset, most, spacing, &mut |_| true).unwrap()
    };
    let three = pick(all, 3, 20.0);
    assert_eq!(three.len(), 3);
    near(three[0][0], 30.0, 1.0);
    near(three[0][1], 20.0, 1.0);
    for (i, p) in pick(all, 10, 20.0).iter().enumerate() {
        assert!((inset - 1e-6..=60.0 - inset + 1e-6).contains(&p[0]));
        assert!((inset - 1e-6..=40.0 - inset + 1e-6).contains(&p[1]));
        for q in &pick(all, 10, 20.0)[..i] {
            assert!((p[0] - q[0]).hypot(p[1] - q[1]) >= 20.0 - 1e-6);
        }
    }
    let left = pick([[-1.0, -1.0], [25.0, 41.0]], 3, 10.0);
    assert!(!left.is_empty() && left.iter().all(|p| p[0] <= 25.0 + 1e-6));
    // One turned down gives way to the next best.
    let mut asked = 0;
    let after = pick_sites(&face, all, inset, 1, 20.0, &mut |_| {
        asked += 1;
        asked > 1
    });
    assert_eq!((after.unwrap().len(), asked), (1, 2));
    let small = rect(0.0, 0.0, 10.0, 10.0);
    let none = pick_sites(&small, all, inset, 3, 20.0, &mut |_| true).unwrap();
    assert!(none.is_empty());
}

#[test]
fn a_small_face_takes_a_smaller_dowel() {
    let bar = block(300.0, 10.0, 10.0);
    let room = room(200.0, 200.0, 200.0);
    let mut options = with_dowels();
    let plan = planned(&bar, &room, &options);
    assert_eq!(plan.sites.len(), 1);
    let site = &plan.sites[0];
    assert!(site.scaled_down);
    near(site.diameter, 3.0, 1e-9);
    near(site.at[1], 5.0, 0.6);
    near(site.at[2], 5.0, 0.6);
    assert!(said!(plan, Warning::DowelScaledDown { mate: 0, .. }));
    assert!(said!(plan, Warning::DowelCanTurn { mate: 0 }));
    // A square one is a key.
    options.dowels.shape = DowelShape::Square;
    let plan = planned(&bar, &room, &options);
    assert_eq!(plan.sites.len(), 1);
    assert!(!said!(plan, Warning::DowelCanTurn { .. }));
    options.dowels.shape = DowelShape::Round;
    options.dowels.scale_down = false;
    let plan = planned(&bar, &room, &options);
    assert!(plan.sites.is_empty());
    let too_small = Warning::NoDowel {
        mate: 0,
        too_thin: false,
    };
    assert!(plan.warnings.contains(&too_small));
}

#[test]
fn a_dowel_is_no_longer_than_the_material() {
    let slab = block(300.0, 60.0, 60.0);
    let room = room(200.0, 200.0, 200.0);
    let mut options = with_dowels();
    options.pinned = vec![pin(0, 0, 288.5)];
    let plan = planned(&slab, &room, &options);
    assert!(!plan.sites.is_empty());
    // 11.5 mm of material less 1.5 mm behind the hole and 0.05 mm of it.
    for site in &plan.sites {
        assert!(site.shortened);
        near(site.half_length, 9.95, 1e-3);
    }
    let long = plan.warnings.iter().find_map(|w| match w {
        Warning::DowelShortened { length, .. } => Some(*length),
        _ => None,
    });
    near(long.unwrap(), 19.9, 2e-3);
    options.pinned = vec![pin(0, 0, 297.0)];
    let plan = planned(&slab, &room, &options);
    assert!(plan.sites.is_empty());
    let too_thin = Warning::NoDowel {
        mate: 0,
        too_thin: true,
    };
    assert!(plan.warnings.contains(&too_thin));
}

#[test]
fn dowels_keep_out_of_the_other_planes() {
    let options = with_dowels();
    let plan = planned(
        &block(100.0, 100.0, 100.0),
        &room(60.0, 60.0, 60.0),
        &options,
    );
    assert_eq!(plan.faces.len(), 12);
    assert!(!plan.sites.is_empty());
    let names: BTreeSet<&str> = plan.sites.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names.len(), plan.sites.len());
    for site in &plan.sites {
        let own = &plan.planes[site.plane];
        near(site.at[own.axis], own.at, 1e-9);
        near(site.half_length, 10.0, 1e-9);
        for other in plan.planes.iter().filter(|p| p.axis != own.axis) {
            let x = site.at[other.axis];
            assert!((x - other.at).abs() >= site.footprint + 2.0 - 1e-6);
            let edge = 3.0 + site.footprint - 1e-6;
            assert!((edge..=100.0 - edge).contains(&x));
        }
    }
}

#[test]
fn what_a_section_costs() {
    use std::f64::consts::PI;
    let mut options = with_dowels();
    let cost = |section: &[ExPolygon], before, after, shift, options: &Options| {
        let fit = Fit {
            footprint: &|d, _| 0.5 * d + 0.1,
            extra_depth: 0.05,
        };
        section_cost(section, before, after, shift, options, &fit).unwrap()
    };
    let face = rect(0.0, 0.0, 60.0, 40.0);
    let ragged = 200.0 / (2.0 * (PI * 2400.0).sqrt()) - 1.0;
    let one = std::slice::from_ref(&face);
    let out = cost(one, 2400.0, 2400.0, 0.0, &options);
    near(out.area, 2400.0, 1e-6);
    near(out.ragged, ragged, 1e-6);
    near(out.total, 0.5 * ragged, 1e-6);
    near(cost(one, 2000.0, 2600.0, 0.0, &options).busy, 0.25, 1e-9);
    let away = cost(one, 2400.0, 2400.0, -5.0, &options).total;
    near(away, 0.5 * ragged + 0.1, 1e-6);

    let two = [face, rect(100.0, 0.0, 105.0, 5.0)];
    let out = cost(&two, 2425.0, 2425.0, 0.0, &options);
    assert_eq!(out.small_islands, 1);
    near(out.no_dowel, 25.0 / 2425.0, 1e-6);

    // A ring with walls of 2 mm.
    let mut ring = rect(0.0, 0.0, 40.0, 40.0);
    let mut hole = rect(2.0, 2.0, 38.0, 38.0).contour;
    hole.points.reverse();
    ring.holes.push(hole);
    near(
        cost(std::slice::from_ref(&ring), 304.0, 304.0, 0.0, &options).total,
        2.5,
        1e-9,
    );
    options.dowels.enabled = false;
    near(cost(&[ring], 304.0, 304.0, 0.0, &options).total, 0.5, 1e-9);
}

#[test]
fn a_plane_moves_off_a_thin_neck() {
    let bar = necked(300.0, 145.5, 152.5);
    let room = room(200.0, 200.0, 200.0);
    assert!(!plain(&bar, &room).planes[0].adjusted);
    let plan = planned(&bar, &room, &adjusting());
    let plane = &plan.planes[0];
    assert!(plane.adjusted);
    near(plane.nominal, 150.0, 1e-9);
    near(plane.at, 154.0, 1e-6);
    near(plane.area, 3600.0, 1e-3);
    let Some(Warning::PlaneMoved { plane: 0, by, why }) = plan.warnings.first() else {
        panic!("{:?}", plan.warnings);
    };
    near(*by, 4.0, 1e-6);
    assert_eq!(*why, Adjusted::ThinPieces);
    // One put there by hand stays.
    let options = Options {
        pinned: vec![pin(0, 0, 150.0)],
        ..adjusting()
    };
    let plan = planned(&bar, &room, &options);
    near(plan.planes[0].at, 150.0, 1e-9);
    assert_eq!(plan.warnings, []);
}

#[test]
fn a_move_that_makes_a_part_too_long_is_refused() {
    let options = Options {
        layout: Layout::FullSizeFirst,
        ..adjusting()
    };
    let bar = necked(500.0, 240.5, 248.5);
    let plan = planned(&bar, &room(246.0, 200.0, 200.0), &options);
    assert!((236.0 - 1e-9..=239.5 + 1e-6).contains(&plan.planes[0].at));
    assert!(plan.warnings.iter().any(|w| matches!(
        w,
        Warning::AdjustRefused { plane: 0, by } if *by > 0.0
    )));
    let followed = |w: &Warning| matches!(w, Warning::PlaneMoved { plane: 1, why, .. } if *why == Adjusted::KeepFit);
    assert!(plan.warnings.iter().any(followed));
    for span in spans(&plan, 0) {
        assert!((10.0 - 1e-6..=246.0 + 1e-6).contains(&span));
    }
    // The last part no thinner than asked.
    let bar = necked(500.0, 487.5, 492.5);
    for least in [10.0, 20.0] {
        let options = Options {
            least_thickness: least,
            ..options.clone()
        };
        let plan = planned(&bar, &room(246.0, 200.0, 200.0), &options);
        for span in spans(&plan, 0) {
            assert!((least - 1e-6..=246.0 + 1e-6).contains(&span));
        }
        assert!(plan.planes[1].at <= 486.5 + 1e-6);
    }
}

#[test]
fn a_plane_keeps_off_a_flat_face() {
    let stepped = boxes(&[
        ([200.3, 100.0, 100.0], [0.0; 3]),
        ([199.7, 50.0, 50.0], [200.3, 25.0, 25.0]),
    ]);
    let plan = planned(&stepped, &room(300.0, 300.0, 300.0), &adjusting());
    near(plan.planes[0].at, 199.0, 1e-4);
    assert!(said!(
        plan,
        Warning::PlaneMoved {
            why: Adjusted::FlatFace,
            ..
        }
    ));
    // Nothing to gain moves nothing.
    let block = block(600.0, 200.0, 300.0);
    let moved = planned(&block, &on_256(), &adjusting());
    assert_eq!(moved, plain(&block, &on_256()));
}

#[test]
fn a_part_with_nothing_flat_to_stand_on() {
    // A bar standing on an edge: 0.3 mm up it is 0.6 mm wide.
    let mut diamond = boxes(&[([300.0, 40.0, 40.0], [0.0, -20.0, -20.0])]);
    let half = 0.5f32.sqrt();
    for v in &mut diamond.vertices {
        *v = [
            v[0],
            half * (v[1] - v[2]),
            half * (v[1] + v[2]) + 20.0 * 2f32.sqrt(),
        ];
    }
    let plan = plain(&diamond, &room(200.0, 200.0, 60.0));
    let areas: Vec<f64> = plan
        .warnings
        .iter()
        .filter_map(|w| match w {
            Warning::NoFlatFace { area, .. } => Some(*area),
            _ => None,
        })
        .collect();
    assert_eq!(areas.len(), 2);
    areas.iter().for_each(|area| near(*area, 90.0, 2.0));
    // With room to lie on the cut face, none.
    let plan = plain(&diamond, &room(200.0, 200.0, 200.0));
    assert_eq!(plan.warnings, []);
    plan.pieces
        .iter()
        .for_each(|p| near(p.best_contact, 1600.0, 1.6));
}

#[test]
fn an_open_model_is_said() {
    let mut open = block(300.0, 60.0, 60.0);
    open.triangles.pop();
    let plan = plain(&open, &room(200.0, 200.0, 200.0));
    assert!(plan.valid);
    assert_eq!(
        plan.warnings.last(),
        Some(&Warning::NotWatertight { edges: 3 })
    );
}

#[test]
fn shapes_of_labels() {
    let (shapes, wide) = label_text_shapes("X1.2", 6.0, 0.84).unwrap();
    assert_eq!(shapes.len(), 4);
    let [lo, hi] = outline::extents(&shapes).unwrap();
    near(hi[1] - lo[1], 6.0, 0.02);
    near(hi[0] - lo[0], wide, 0.02);
    near(hi[0] + lo[0], 0.0, 0.02);
    for c in ('0'..='9').chain('A'..='Z').chain(['-']) {
        let drawn = label_text_shapes(&c.to_string(), 4.0, 0.8).unwrap();
        assert!(!drawn.0.is_empty(), "{c}");
    }
    assert!(label_text_shapes("?", 4.0, 0.8).unwrap().0.is_empty());
    let (five, wide) = label_pattern_shapes(5, 0.8).unwrap();
    near(wide, 4.0, 1e-9);
    assert_eq!(five.len(), 3);
    near(outline::area(&five), 3.0 * 0.64, 1e-6);
    assert_eq!(label_pattern_shapes(255, 0.8).unwrap().0.len(), 9);
}

#[test]
fn both_faces_of_a_pair_say_the_same() {
    let mut options = with_dowels();
    options.labels.enabled = true;
    let plan = planned(
        &block(100.0, 100.0, 100.0),
        &room(60.0, 60.0, 200.0),
        &options,
    );
    assert_eq!(plan.pieces.len(), 4);
    assert_eq!(plan.labels.len(), 2 * plan.mates.len());
    assert!(!said!(plan, Warning::NoLabel { .. }));
    for mate in &plan.mates {
        let [below, above] = [0, 1].map(|k| &plan.labels[mate.labels[k]]);
        assert_eq!((&below.text, &above.text), (&mate.code, &mate.code));
        assert_eq!((below.piece, above.piece), (mate.below, mate.above));
        assert_eq!(below.centre, above.centre);
        assert_eq!(below.normal, above.normal.map(|x| -x + 0.0));
        assert_eq!(below.right, above.right.map(|x| -x + 0.0));
        let plane = &plan.planes[plan.faces[mate.face].plane];
        let (u, v) = ((plane.axis + 1) % 3, (plane.axis + 2) % 3);
        let mut lo = [f64::INFINITY; 2];
        let mut hi = [f64::NEG_INFINITY; 2];
        for (sx, sy) in [(-0.5, -0.5), (0.5, 0.5)] {
            let p: [f64; 3] = std::array::from_fn(|a| {
                below.centre[a]
                    + sx * below.width * below.right[a]
                    + sy * below.height * below.up[a]
            });
            for (k, a) in [u, v].into_iter().enumerate() {
                lo[k] = lo[k].min(p[a]);
                hi[k] = hi[k].max(p[a]);
            }
        }
        let [least, most] = outline::extents(&mate.patches).unwrap();
        assert!((0..2).all(|k| lo[k] >= least[k] + 1.49 && hi[k] <= most[k] - 1.49));
        for &site in &mate.sites {
            let site = &plan.sites[site];
            let off = [u, v].into_iter().enumerate().map(|(k, a)| {
                (lo[k] - site.at[a])
                    .max(site.at[a] - hi[k])
                    .max(0.0)
                    .powi(2)
            });
            assert!(off.sum::<f64>().sqrt() >= site.footprint + 2.0 - 1e-3);
        }
        for (label, out) in [(below, 1.0), (above, -1.0)] {
            let mesh = label_mesh(label).unwrap().unwrap();
            assert!(check::is_closed(&mesh));
            let (shapes, _) = label_text_shapes(&label.text, label.height, label.stroke).unwrap();
            let volume = outline::area(&shapes) * 0.8;
            near(mesh.signed_volume(), volume, 1e-3 * volume);
            let (lo, hi) = mesh.bounds().unwrap();
            let ends = [lo[plane.axis], hi[plane.axis]].map(|x| (f64::from(x) - plane.at) * out);
            near(ends[0].min(ends[1]), -0.6, 1e-4);
            near(ends[0].max(ends[1]), 0.2, 1e-4);
        }
    }
}

#[test]
fn a_small_face_takes_dots_or_no_label() {
    let mut options = Options::default();
    options.labels.enabled = true;
    let room = room(200.0, 200.0, 200.0);
    let plan = planned(&block(300.0, 8.0, 8.0), &room, &options);
    assert_eq!(plan.labels.len(), 2);
    assert_eq!(plan.labels[0].pattern, Some(1));
    assert!(said!(plan, Warning::LabelPattern { mate: 0 }));
    assert!(check::is_closed(
        &label_mesh(&plan.labels[0]).unwrap().unwrap()
    ));
    let plan = planned(&block(300.0, 4.0, 4.0), &room, &options);
    assert!(plan.labels.is_empty());
    assert!(said!(plan, Warning::NoLabel { mate: 0 }));
}

fn pyramid(height: f32) -> Mesh {
    // On its point, its base of 40 mm up.
    Mesh {
        vertices: vec![
            [0.0, 0.0, 0.0],
            [-20.0, -20.0, height],
            [20.0, -20.0, height],
            [20.0, 20.0, height],
            [-20.0, 20.0, height],
        ],
        triangles: vec![
            [0, 2, 1],
            [0, 3, 2],
            [0, 4, 3],
            [0, 1, 4],
            [1, 2, 3],
            [1, 3, 4],
        ],
    }
}

#[test]
fn how_a_part_is_laid() {
    let still = Transform::IDENTITY;
    let cube = block(20.0, 20.0, 20.0);
    assert_eq!(overhang_area(&cube, &still, 45.0), [0.0, 400.0]);
    assert_eq!(overhang_area(&pyramid(40.0), &still, 45.0), [0.0, 0.0]);
    let sides = 4.0 * 0.5 * 40.0 * 500f64.sqrt();
    let [hanging, lying] = overhang_area(&pyramid(10.0), &still, 45.0);
    near(hanging, sides, 1e-3);
    near(lying, 0.0, 1e-9);
    near(overhang_area(&pyramid(10.0), &still, 70.0)[0], 0.0, 1e-9);

    let up = [0.0, 0.0, 1.0];
    let laid = lay_flat(&pyramid(10.0), &[up], None);
    let turned = laid.turn.unwrap();
    near(turned.apply(up)[2], -1.0, 1e-9);
    near(turned.determinant(), 1.0, 1e-9);
    near(laid.contact, 1600.0, 1e-3);
    // A tie everywhere: as it is.
    let faces = [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0]];
    assert_eq!(lay_flat(&cube, &faces, None).turn, None);
    // The larger face of a block.
    let slab = block(10.0, 20.0, 30.0);
    let laid = lay_flat(&slab, &faces[..1], None);
    near(laid.contact, 600.0, 1e-3);
    // Too wide on +x; on +y it fits, turned a quarter.
    let usable = [32.0, 15.0, 40.0];
    let laid = lay_flat(&slab, &[[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]], Some(usable));
    assert_eq!(laid.normal, Some([0.0, 1.0, 0.0]));
    near(laid.contact, 300.0, 1e-3);
    let mut bounds = Box3::default();
    for v in &slab.vertices {
        bounds.add(laid.turn.unwrap().apply(v.map(f64::from)));
    }
    assert!((0..3).all(|a| bounds.size()[a] <= usable[a] + 1e-6));
    let none = lay_flat(&slab, &faces[..1], Some([5.0; 3]));
    assert!(none.turn.is_none() && !none.fits);
}

#[test]
fn dowels_added_and_taken_off_by_hand() {
    let mut options = with_dowels();
    options.dowels.most = 1;
    let bar = block(100.0, 40.0, 40.0);
    let vol = room(60.0, 60.0, 60.0);
    let plan = planned(&bar, &vol, &options);
    let plane_at = plan.planes[0].at;
    let middle = plan.sites[0].at;
    let edit = |at: [f64; 3], add: bool, plane_at: f64| ManualSite {
        axis: 0,
        index: 0,
        plane_at,
        at,
        add,
    };
    let with = |manual: Vec<ManualSite>| Options {
        manual,
        ..options.clone()
    };
    let refused = |mesh: &Mesh, options: &Options| {
        let plan = planned(mesh, &vol, options);
        plan.warnings.iter().find_map(|w| match w {
            Warning::ManualRefused { site: 0, why } => Some(*why),
            _ => None,
        })
    };
    let off = planned(&bar, &vol, &with(vec![edit(middle, false, plane_at)]));
    assert!(off.sites.is_empty());
    assert!(!said!(off, Warning::NoDowel { .. }));

    let moved = with(vec![
        edit(middle, false, plane_at),
        edit([plane_at, 12.0, 12.0], true, plane_at),
    ]);
    let moved = planned(&bar, &vol, &moved);
    assert_eq!(moved.sites.len(), 1);
    assert!(moved.sites[0].manual);
    near(moved.sites[0].at[1], 12.0, 1e-9);

    let add = |y: f64, z: f64| with(vec![edit([plane_at, y, z], true, plane_at)]);
    let mut closer = add(32.0, 32.0);
    closer.dowels.spacing = 10.0;
    assert_eq!(planned(&bar, &vol, &closer).sites.len(), 2);
    let near_one = add(middle[1], middle[2] - 8.0);
    assert_eq!(refused(&bar, &near_one), Some(ManualRefusal::NearDowel));
    assert_eq!(
        refused(&bar, &add(3.0, 20.0)),
        Some(ManualRefusal::NearEdge)
    );
    assert_eq!(
        refused(&bar, &add(60.0, 20.0)),
        Some(ManualRefusal::NotOnFace)
    );
    let grid = block(100.0, 100.0, 40.0);
    assert_eq!(
        refused(&grid, &add(48.0, 20.0)),
        Some(ManualRefusal::NearOtherPlane)
    );
    // For a plane that has gone elsewhere since: no longer.
    let stale = with(vec![
        edit(middle, false, plane_at + 1.0),
        edit([plane_at + 1.0, 12.0, 12.0], true, plane_at + 1.0),
    ]);
    assert_eq!(planned(&bar, &vol, &stale), plan);

    // A click.
    let along = [1.0, 0.0, 0.0];
    let from = [-100.0, middle[1], middle[2]];
    assert!(matches!(
        pick(&plan, from, along),
        Some(PickTarget::Site { site: 0, .. })
    ));
    let Some(PickTarget::Face {
        plane: 0,
        mate: 0,
        at,
    }) = pick(&plan, [-100.0, 5.0, 5.0], along)
    else {
        panic!("the face");
    };
    assert_eq!(at[0], plane_at);
    assert_eq!(pick(&plan, [-100.0, 60.0, 20.0], along), None);
    assert_eq!(pick(&plan, [-100.0, 5.0, 5.0], [-1.0, 0.0, 0.0]), None);
}

/// Asked to stop, a plan is no plan.
#[test]
fn a_plan_can_be_stopped() {
    let fit = Fit {
        footprint: &|d, _| 0.5 * d,
        extra_depth: 0.0,
    };
    let bar = block(300.0, 40.0, 40.0);
    let out = plan(&bar, &on_256(), &Options::default(), &fit, &|| true);
    assert!(matches!(out, Err(Error::Stopped)));
}

/// The nearest side of an outline by its tree is the nearest of them all.
#[test]
fn the_nearest_side() {
    let ring = Polygon {
        points: (0..500)
            .map(|k| {
                let turn = f64::from(k) * std::f64::consts::TAU / 500.0;
                let r = 20.0 + 5.0 * (7.0 * turn).sin();
                Point2::from_mm(r * turn.cos(), r * turn.sin())
            })
            .collect(),
    };
    let sides = outline::Sides::of(&[ExPolygon {
        contour: ring.clone(),
        holes: Vec::new(),
    }]);
    for k in 0..200 {
        let p = [
            f64::from(k % 20) * 3.0 - 30.0,
            f64::from(k / 20) * 6.0 - 30.0,
        ];
        let least = outline::sides(&ring)
            .map(|side| side.map(outline::mm))
            .map(|[a, b]| usable::from_segment(p, a, b))
            .fold(f64::INFINITY, f64::min);
        near(sides.distance(p), least, 1e-12);
    }
}

/// A plan of a large mesh takes no longer than a look at it.
#[test]
#[ignore = "timing"]
fn a_large_mesh() {
    let mut ball = primitives::sphere(200.0);
    while ball.triangles.len() < 1_000_000 {
        ball = subdivided(&ball);
    }
    let mut options = with_dowels();
    options.labels.enabled = true;
    options.adjust = true;
    let start = std::time::Instant::now();
    let plan = planned(&ball, &room(150.0, 150.0, 150.0), &options);
    println!(
        "{} triangles, {} pieces, {:?}",
        ball.triangles.len(),
        plan.pieces.len(),
        start.elapsed()
    );
}

fn subdivided(mesh: &Mesh) -> Mesh {
    Mesh::from_triangle_soup((0..mesh.triangles.len()).flat_map(|at| {
        let [a, b, c] = mesh.triangle(at);
        let half = |p: [f32; 3], q: [f32; 3]| std::array::from_fn(|k| 0.5 * (p[k] + q[k]));
        let (ab, bc, ca) = (half(a, b), half(b, c), half(c, a));
        [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]
    }))
}

#[test]
fn a_test_solid_is_closed() {
    assert!(check::is_closed(&u_shape()));
    assert!(neighbours(&u_shape()).iter().flatten().all(Option::is_some));
}
