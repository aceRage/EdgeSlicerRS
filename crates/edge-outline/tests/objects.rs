//! The cases of the reference's tests/libslic3r/test_outline_objects.cpp.

use edge_geom::{ExPolygon, Point2, Polygon};
use edge_mesh::Mesh;
use edge_mesh::boolean::check;
use edge_outline::bands::{self, Band};
use edge_outline::cutter::Braces;
use edge_outline::silhouette::{self, Silhouette};
use edge_outline::{Made, Object, OutlineError, boxes, clicker, cutter, picture, trace};
use std::f64::consts::PI;

fn polygon(points: impl IntoIterator<Item = [f64; 2]>) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: points
                .into_iter()
                .map(|[x, y]| Point2::from_mm(x, y))
                .collect(),
        },
        holes: Vec::new(),
    }
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> ExPolygon {
    polygon([[x0, y0], [x1, y0], [x1, y1], [x0, y1]])
}

fn circle(x: f64, y: f64, r: f64, corners: usize) -> ExPolygon {
    polygon((0..corners).map(|i| {
        let a = 2.0 * PI * i as f64 / corners as f64;
        [x + r * a.cos(), y + r * a.sin()]
    }))
}

fn star() -> ExPolygon {
    polygon((0..10).map(|i| {
        let a = PI * f64::from(i) / 5.0;
        let r = if i % 2 == 0 { 30.0 } else { 12.0 };
        [r * a.cos(), r * a.sin()]
    }))
}

fn with_hole(mut outside: ExPolygon, inside: ExPolygon) -> ExPolygon {
    let mut hole = inside.contour;
    hole.points.reverse();
    outside.holes.push(hole);
    outside
}

fn united(shapes: &[ExPolygon]) -> Vec<ExPolygon> {
    edge_clip::union_ex(shapes).unwrap()
}

fn area(shape: &[ExPolygon]) -> f64 {
    shape.iter().map(ExPolygon::area_mm2).sum()
}

fn common(a: &[ExPolygon], b: &[ExPolygon]) -> f64 {
    area(&edge_clip::intersection(a, b).unwrap())
}

/// The box of a shape: low and high corner in mm.
fn extents(shape: &[ExPolygon]) -> [[f64; 2]; 2] {
    let points = || shape.iter().flat_map(|e| &e.contour.points);
    let of = |v: i64| v as f64 / 1e6;
    [
        [
            of(points().map(|p| p.x).min().unwrap()),
            of(points().map(|p| p.y).min().unwrap()),
        ],
        [
            of(points().map(|p| p.x).max().unwrap()),
            of(points().map(|p| p.y).max().unwrap()),
        ],
    ]
}

fn covers(shape: &[ExPolygon], x: f64, y: f64) -> bool {
    common(shape, &[rect(x - 0.01, y - 0.01, x + 0.01, y + 0.01)]) > 2e-4
}

fn plain(side: f64) -> silhouette::Params {
    silhouette::Params {
        longest_side: side,
        close_gaps: 0.0,
        min_feature: 0.0,
        ..Default::default()
    }
}

fn silhouette(levels: &[Vec<ExPolygon>], params: &silhouette::Params) -> Silhouette {
    Silhouette::of(levels, params).unwrap()
}

#[track_caller]
fn near(value: f64, wanted: f64, part: f64) {
    assert!(
        (value - wanted).abs() <= part * wanted.abs(),
        "{value} is not {wanted}"
    );
}

#[track_caller]
fn within(value: f64, wanted: f64, by: f64) {
    assert!((value - wanted).abs() <= by, "{value} is not {wanted}");
}

/// Closed, wound outward and standing on the bed.
#[track_caller]
fn sound(mesh: &Mesh) {
    assert!(!mesh.triangles.is_empty());
    assert!(check::is_closed(mesh), "{:?}", check::defects(mesh));
    assert!(mesh.signed_volume() > 0.0);
    within(f64::from(mesh.bounds().unwrap().0[2]), 0.0, 1e-6);
}

fn high(mesh: &Mesh) -> [f64; 3] {
    mesh.bounds().unwrap().1.map(f64::from)
}

fn wide(mesh: &Mesh) -> f64 {
    let (low, high) = mesh.bounds().unwrap();
    f64::from(high[0]) - f64::from(low[0])
}

fn body(object: &Object) -> &Mesh {
    &object.parts[0].mesh
}

#[track_caller]
fn all_sound(made: &Made) {
    assert!(made.joined);
    for part in made.objects.iter().flat_map(|object| &object.parts) {
        sound(&part.mesh);
    }
}

#[test]
fn a_prism_is_a_closed_solid_of_the_right_volume() {
    let shape = [with_hole(
        rect(0.0, 0.0, 20.0, 10.0),
        rect(5.0, 2.0, 10.0, 8.0),
    )];
    let mesh = bands::prism(&shape, 1.0, 4.0).unwrap();
    assert!(check::is_closed(&mesh));
    near(mesh.signed_volume(), (200.0 - 30.0) * 3.0, 1e-4);
    let (low, up) = mesh.bounds().unwrap();
    assert_eq!((low[2], up[2]), (1.0, 4.0));
    within(wide(&mesh), 20.0, 1e-4);
    assert!(bands::prism(&[], 0.0, 1.0).unwrap().triangles.is_empty());
    assert!(bands::prism(&shape, 2.0, 2.0).unwrap().triangles.is_empty());
}

#[test]
fn bands_on_each_other_become_one_closed_mesh() {
    let band = |shape, from, to| Band {
        shape: vec![shape],
        from,
        to,
    };
    let (mesh, joined) = bands::join(&[
        band(rect(0.0, 0.0, 20.0, 20.0), 0.0, 2.0),
        band(rect(5.0, 5.0, 15.0, 15.0), 2.0, 5.0),
    ])
    .unwrap();
    assert!(joined);
    sound(&mesh);
    near(mesh.signed_volume(), 400.0 * 2.0 + 100.0 * 3.0, 1e-4);
    // One solid, not two that touch.
    assert_eq!(edge_mesh::split::split(&mesh).len(), 1);
}

#[test]
fn a_silhouette_is_sized_centred_and_y_up() {
    // An L whose foot points right at the bottom of the picture.
    let level = united(&[rect(0.0, 0.0, 10.0, 40.0), rect(0.0, 30.0, 20.0, 40.0)]);
    let levels = [level];
    let s = silhouette(&levels, &plain(80.0));
    assert_eq!(s.shape.len(), 1);
    assert!(s.warnings.is_empty());
    within(s.height, 80.0, 0.05);
    within(s.width, 40.0, 0.05);
    let [low, up] = extents(&s.shape);
    within(low[0] + up[0], 0.0, 0.02);
    within(low[1] + up[1], 0.0, 0.02);
    near(area(&s.shape), 500.0 * 4.0, 1e-3);

    assert!(covers(&s.shape, 15.0, -35.0));
    assert!(!covers(&s.shape, 15.0, 35.0));
    let m = silhouette(
        &levels,
        &silhouette::Params {
            mirror: true,
            ..plain(80.0)
        },
    );
    assert!(covers(&m.shape, 15.0, 35.0));
    assert!(!covers(&m.shape, -15.0, 35.0));
    assert!(covers(&s.shape, -15.0, 35.0));
    assert!(m.shape[0].contour.is_ccw());
    near(area(&m.shape), area(&s.shape), 1e-6);
}

#[test]
fn a_silhouette_is_cleaned_up() {
    let ring = with_hole(circle(0.0, 0.0, 20.0, 180), circle(0.0, 0.0, 10.0, 180));
    let levels = [vec![ring]];
    let filled = silhouette(&levels, &plain(40.0));
    assert_eq!((filled.shape.len(), filled.shape[0].holes.len()), (1, 0));
    let kept = silhouette(
        &levels,
        &silhouette::Params {
            fill_holes: false,
            ..plain(40.0)
        },
    );
    assert_eq!((kept.shape.len(), kept.shape[0].holes.len()), (1, 1));

    // A square with an arm 0.6 mm wide and 20 mm long.
    let level = united(&[rect(0.0, 0.0, 30.0, 30.0), rect(30.0, 14.7, 50.0, 15.3)]);
    let s = silhouette(
        &[level],
        &silhouette::Params {
            min_feature: 1.2,
            ..plain(30.0)
        },
    );
    assert_eq!(s.shape.len(), 1);
    within(s.width, 30.0, 0.05);
    within(s.height, 30.0, 0.05);
    assert!(area(&s.removed) > 5.0);
    assert!(!s.warnings.is_empty());
    near(area(&s.shape), 900.0, 2e-3);

    let two = vec![rect(0.0, 0.0, 10.0, 10.0), rect(10.2, 0.0, 20.0, 10.0)];
    let joined = silhouette(
        &[two],
        &silhouette::Params {
            close_gaps: 0.5,
            ..plain(20.0)
        },
    );
    assert_eq!(joined.islands, 1);

    let far = [vec![rect(0.0, 0.0, 10.0, 10.0), rect(15.0, 0.0, 20.0, 5.0)]];
    let largest = silhouette(&far, &plain(40.0));
    assert_eq!((largest.islands, largest.shape.len()), (2, 1));
    assert!(
        largest.warnings[0]
            .to_string()
            .starts_with("The image has 2 separate parts")
    );
    within(largest.width, 40.0, 0.1);
    within(largest.height, 40.0, 0.1);
    let both = silhouette(
        &far,
        &silhouette::Params {
            largest_only: false,
            ..plain(40.0)
        },
    );
    assert_eq!(both.shape.len(), 2);
    within(both.width, 40.0, 0.1);

    let none = silhouette(&[], &silhouette::Params::default());
    assert!(none.is_empty() && !none.warnings.is_empty());
    let thin = silhouette(
        &[vec![rect(0.0, 0.0, 50.0, 0.5)]],
        &silhouette::Params {
            min_feature: 5.0,
            ..plain(50.0)
        },
    );
    assert!(thin.is_empty() && !thin.warnings.is_empty());
}

#[test]
fn a_cutters_settings_are_kept_printable() {
    let p = cutter::Params {
        blade_thickness: 0.05,
        handle_width: 0.0,
        handle_height: 30.0,
        blade_height: 2.0,
        tip_width: 9.0,
        tip_height: 50.0,
        ..Default::default()
    }
    .printable();
    assert!(p.blade_thickness >= 0.3);
    assert!(p.handle_width >= p.blade_thickness);
    assert!(p.blade_height >= p.handle_height + 1.0);
    assert!(p.tip_width <= p.blade_thickness);
    assert!(p.tip_height <= p.blade_height - p.handle_height);
}

#[test]
fn a_cutter_of_a_circle() {
    let r = 30.0;
    let s = silhouette(&[vec![circle(0.0, 0.0, 10.0, 360)]], &plain(2.0 * r));
    let mut p = cutter::Params {
        braces: Braces::Never,
        ..Default::default()
    };
    let ring = |t: f64| PI * ((r + t).powi(2) - r * r);

    let sections = cutter::sections(&s.shape, &p).unwrap();
    assert!(!sections.braces);
    near(area(&sections.blade), ring(0.8), 1e-2);
    near(area(&sections.handle), ring(4.0), 1e-2);
    near(area(&sections.tip), ring(0.4), 1e-2);
    // The opening is the silhouette itself.
    assert!(common(&sections.blade, &s.shape) < 0.01);
    assert!(common(&sections.handle, &s.shape) < 0.01);
    let [low, up] = extents(&sections.handle);
    within(up[0] - low[0], 2.0 * (r + 4.0), 0.05);

    let sharp = cutter::make(&s.shape, &p).unwrap();
    all_sound(&sharp);
    // The slope is ten steps, on average (0.8 + 0.4) / 2 thick.
    let expected = ring(4.0) * 3.5 + ring(0.8) * 7.0 + ring(0.6) * 2.0;
    near(body(&sharp.objects[0]).signed_volume(), expected, 0.01);
    within(high(body(&sharp.objects[0]))[2], 12.5, 1e-4);

    p.sharp_edge = false;
    let straight = cutter::make(&s.shape, &p).unwrap();
    all_sound(&straight);
    assert!(straight.warnings.is_empty());
    let mesh = body(&straight.objects[0]);
    near(
        mesh.signed_volume(),
        ring(4.0) * 3.5 + ring(0.8) * 9.0,
        0.01,
    );
    within(high(mesh)[2], 12.5, 1e-4);
    within(wide(mesh), 2.0 * (r + 4.0), 0.05);
}

#[test]
fn a_large_cutter_has_braces() {
    let square = [vec![rect(0.0, 0.0, 10.0, 10.0)]];
    let small = silhouette(&square, &plain(60.0));
    let large = silhouette(&square, &plain(120.0));
    let sections = |s: &Silhouette, braces| {
        let p = cutter::Params {
            braces,
            ..Default::default()
        };
        cutter::sections(&s.shape, &p).unwrap()
    };
    assert!(!sections(&small, Braces::Auto).braces);
    let with = sections(&large, Braces::Auto);
    assert!(with.braces);
    assert!(common(&with.handle, &large.shape) > 100.0);
    // The bars are one with the flange.
    assert_eq!(with.handle.len(), 1);
    assert!(!sections(&large, Braces::Never).braces);
    assert!(sections(&small, Braces::Always).braces);
    all_sound(&cutter::make(&large.shape, &cutter::Params::default()).unwrap());
}

#[test]
fn cutters_of_difficult_shapes() {
    let none = cutter::make(&[], &cutter::Params::default());
    assert!(matches!(none, Err(OutlineError::Said(_))));

    let ring = with_hole(circle(0.0, 0.0, 20.0, 180), circle(0.0, 0.0, 10.0, 180));
    let s = silhouette(
        &[vec![ring, rect(30.0, -10.0, 50.0, 10.0)]],
        &silhouette::Params {
            fill_holes: false,
            largest_only: false,
            ..plain(70.0)
        },
    );
    assert_eq!(s.shape.len(), 2);
    all_sound(&cutter::make(&s.shape, &cutter::Params::default()).unwrap());

    let s = silhouette(&[vec![star()]], &silhouette::Params::default());
    all_sound(&cutter::make(&s.shape, &cutter::Params::default()).unwrap());
}

#[test]
fn traced_levels_lie_on_the_silhouette() {
    let left = vec![rect(0.0, 0.0, 10.0, 10.0)];
    let right = vec![rect(10.0, 0.0, 20.0, 10.0)];
    let s = silhouette(&[left.clone(), right.clone()], &plain(80.0));
    assert_eq!(s.shape.len(), 1);
    near(s.factor(), 4.0, 1e-3);
    let (l, r) = (s.place(&left).unwrap(), s.place(&right).unwrap());
    near(area(&l), 1600.0, 1e-3);
    let both: Vec<ExPolygon> = l.iter().chain(&r).cloned().collect();
    near(area(&united(&both)), area(&s.shape), 1e-3);
    assert!(extents(&l)[1][0] < 0.01);
    assert!(extents(&r)[0][0] > -0.01);
}

#[test]
fn a_boxs_settings_are_kept_printable() {
    let p = boxes::Params {
        height: 0.5,
        wall: 0.0,
        chamfer: 5.0,
        lip_height: 100.0,
        lid_thickness: 0.1,
        decoration_depth: 1.0,
        ..Default::default()
    }
    .printable();
    assert!(p.wall >= 0.4);
    assert!(p.height >= p.floor + 2.0);
    assert!(p.chamfer <= p.floor);
    assert!(p.lip_height <= p.height - p.floor);
    assert!(p.lid_thickness >= p.decoration_depth + 0.4);
}

const LID: f64 = 1600.0 + 4.0 * 40.0 * 1.5 + PI * 1.5 * 1.5;

#[test]
fn a_box_of_a_square() {
    let s = silhouette(&[vec![rect(0.0, 0.0, 10.0, 10.0)]], &plain(40.0));
    let mut p = boxes::Params {
        chamfer: 0.0,
        ..Default::default()
    };
    let sections = boxes::sections(&s.shape, &[], &p).unwrap();
    let cavity = 36.8 * 36.8;
    let lip = 36.4 * 36.4 - 33.2 * 33.2;
    near(area(&sections.cavity), cavity, 1e-3);
    near(area(&sections.wall), 1600.0 - cavity, 1e-3);
    near(area(&sections.lid), LID, 2e-3);
    near(area(&sections.lip), lip, 1e-3);
    // The lip goes into the cavity, clear of the wall on every side.
    assert!(common(&sections.lip, &sections.wall) < 1e-6);
    near(common(&sections.lip, &sections.cavity), lip, 1e-3);
    let inner = edge_clip::offset(&sections.cavity, -190_000, edge_clip::Join::MITER).unwrap();
    near(common(&sections.lip, &inner), lip, 1e-3);
    assert!(sections.decoration.is_empty());
    let flush = boxes::Params {
        lid_overhang: 0.0,
        ..p.clone()
    };
    near(
        area(&boxes::sections(&s.shape, &[], &flush).unwrap().lid),
        1600.0,
        1e-6,
    );

    let plain_base = 1600.0 * 1.2 + (1600.0 - cavity) * (25.0 - 1.2);
    let made = boxes::make(&s.shape, &[], &p).unwrap();
    all_sound(&made);
    assert!(made.warnings.is_empty());
    let [base, lid] = [0, 1].map(|i| body(&made.objects[i]));
    near(base.signed_volume(), plain_base, 1e-3);
    within(high(base)[2], 25.0, 1e-4);
    near(lid.signed_volume(), LID * 2.0 + lip * 4.0, 2e-3);
    within(high(lid)[2], 6.0, 1e-4);
    within(wide(lid), 43.0, 0.01);

    p.chamfer = 0.6;
    let made = boxes::make(&s.shape, &[], &p).unwrap();
    all_sound(&made);
    let base = body(&made.objects[0]);
    assert!(base.signed_volume() < plain_base);
    assert!(base.signed_volume() > plain_base - 4.0 * 40.0 * 0.6 * 0.6);
    assert!(wide(base) < 40.01);
}

#[test]
fn a_lid_with_a_picture() {
    let s = silhouette(&[vec![rect(0.0, 0.0, 20.0, 20.0)]], &plain(40.0));
    let detail = [
        s.place(&[rect(10.0, 0.0, 20.0, 20.0)]).unwrap(),
        s.place(&[rect(2.0, 2.0, 6.0, 6.0)]).unwrap(),
    ];
    let p = boxes::Params::default();
    let sections = boxes::sections(&s.shape, &detail, &p).unwrap();
    assert_eq!(sections.decoration.len(), 2);
    near(
        area(&sections.decoration[0]),
        (20.0 - 0.8) * (40.0 - 1.6),
        1e-3,
    );
    near(area(&sections.decoration[1]), 64.0, 1e-3);
    assert!(common(&sections.decoration[0], &sections.decoration[1]) < 1e-6);

    let made = boxes::make(&s.shape, &detail, &p).unwrap();
    all_sound(&made);
    let lid = &made.objects[1];
    let levels: Vec<_> = lid.parts.iter().map(|part| part.level).collect();
    assert_eq!(levels, [None, Some(0), Some(1)]);
    // Inlaid: body and colours together are the lid without them.
    let plain_lid = boxes::Params {
        decoration: false,
        ..p.clone()
    };
    let plain_lid = boxes::make(&s.shape, &detail, &plain_lid).unwrap();
    assert_eq!(plain_lid.objects[1].parts.len(), 1);
    let volume: f64 = lid.parts.iter().map(|p| p.mesh.signed_volume()).sum();
    near(volume, body(&plain_lid.objects[1]).signed_volume(), 1e-3);
    within(high(&lid.parts[1].mesh)[2], 0.6, 1e-5);
    // Printed on its top face: the picture's right half is on the left.
    assert!(high(&lid.parts[1].mesh)[0] < 0.01);
    assert!(lid.parts[2].mesh.bounds().unwrap().0[0] > -0.01);

    let both = [detail[0].clone(), detail[0].clone()];
    let sections = boxes::sections(&s.shape, &both, &p).unwrap();
    assert_eq!(sections.decoration.len(), 2);
    assert!(sections.decoration[1].is_empty());
    let made = boxes::make(&s.shape, &both, &p).unwrap();
    assert_eq!(made.objects[1].parts.len(), 2);
}

#[test]
fn boxes_of_difficult_shapes() {
    assert!(boxes::make(&[], &[], &boxes::Params::default()).is_err());

    let thin = silhouette(&[vec![rect(0.0, 0.0, 40.0, 3.0)]], &plain(40.0));
    let made = boxes::make(&thin.shape, &[], &boxes::Params::default()).unwrap();
    // A solid base, no lip.
    assert_eq!(made.warnings.len(), 2);
    all_sound(&made);

    let s = silhouette(&[vec![star()]], &silhouette::Params::default());
    all_sound(&boxes::make(&s.shape, &[], &boxes::Params::default()).unwrap());
}

#[test]
fn the_largest_circle_in_a_shape() {
    let (at, radius) = clicker::largest_circle(&[circle(5.0, -3.0, 20.0, 180)]);
    within(at[0], 5.0, 0.3);
    within(at[1], -3.0, 0.3);
    within(radius, 20.0, 0.2);
    let l = united(&[rect(0.0, 0.0, 40.0, 40.0), rect(40.0, 0.0, 90.0, 10.0)]);
    let (at, radius) = clicker::largest_circle(&l);
    within(radius, 20.0, 0.5);
    within(at[0], 20.0, 1.5);
    within(at[1], 20.0, 1.5);
    assert_eq!(clicker::largest_circle(&[]), ([0.0; 2], 0.0));
}

#[test]
fn a_clicker_of_a_square() {
    let s = silhouette(&[vec![rect(0.0, 0.0, 10.0, 10.0)]], &plain(40.0));
    let p = clicker::Params {
        chamfer: 0.0,
        ..Default::default()
    };
    let cross = 2.0 * 4.2 * 1.4 - 1.4 * 1.4;
    let post = PI * 2.8 * 2.8 - cross;
    let sections = clicker::sections(&s.shape, &[], &p).unwrap();
    assert!(sections.fits);
    within(sections.switch_position[0], 0.0, 0.5);
    within(sections.switch_position[1], 0.0, 0.5);
    within(sections.inscribed_radius, 20.0, 0.3);
    near(area(&sections.pocket), 256.0, 1e-6);
    near(area(&sections.opening), 14.2 * 14.2, 1e-6);
    near(area(&sections.cap), LID, 2e-3);
    near(area(&sections.post), post, 0.01);

    let moved = |x: f64| clicker::Params {
        switch_offset: [x, 0.0],
        ..p.clone()
    };
    let aside = clicker::sections(&s.shape, &[], &moved(5.0)).unwrap();
    assert!(aside.fits);
    within(
        aside.switch_position[0] - sections.switch_position[0],
        5.0,
        1e-6,
    );
    assert!(!clicker::sections(&s.shape, &[], &moved(12.0)).unwrap().fits);
    assert!(clicker::make(&s.shape, &[], &moved(12.0)).is_err());

    let made = clicker::make(&s.shape, &[], &p).unwrap();
    all_sound(&made);
    assert!(made.warnings.is_empty());
    let [bottom, cap] = [0, 1].map(|i| body(&made.objects[i]));
    let expected = 1600.0 * 11.0 - 256.0 * (11.0 - 1.2 - 1.5) - 14.2 * 14.2 * 1.5;
    near(bottom.signed_volume(), expected, 1e-3);
    within(high(bottom)[2], 11.0, 1e-4);
    near(cap.signed_volume(), LID * 2.0 + post * 4.0, 3e-3);
    within(high(cap)[2], 6.0, 1e-4);

    let small = silhouette(&[vec![rect(0.0, 0.0, 10.0, 10.0)]], &plain(16.0));
    assert!(clicker::make(&small.shape, &[], &p).is_err());
    let sections = clicker::sections(&small.shape, &[], &p).unwrap();
    assert!(sections.needed_radius > sections.inscribed_radius);

    let ringed = clicker::Params {
        chamfer: 0.6,
        keyring: true,
        keyring_angle: 0.0,
        ..p.clone()
    };
    let sections = clicker::sections(&s.shape, &[], &ringed).unwrap();
    let [low, up] = extents(&sections.body);
    assert!(up[0] > 24.0);
    within(low[0], -20.0, 0.01);
    assert_eq!(
        sections.body.iter().map(|e| e.holes.len()).sum::<usize>(),
        1
    );
    let made = clicker::make(&s.shape, &[], &ringed).unwrap();
    all_sound(&made);
    assert!(high(body(&made.objects[0]))[0] > 24.0);
    within(high(body(&made.objects[0]))[2], 11.0, 1e-4);

    let tight = clicker::Params {
        body_height: 2.0,
        chamfer: 9.0,
        cap_thickness: 0.1,
        ..Default::default()
    }
    .printable();
    assert!(tight.body_height >= tight.floor + clicker::DEPTH + clicker::PLATE);
    assert!(tight.chamfer <= tight.floor);
    assert!(tight.cap_thickness >= tight.decoration_depth + 0.4);
}

/// Not in the reference's tests, where the tab then stands on its own in
/// the opening of the shape.
#[test]
fn a_key_rings_tab_is_on_the_shape_where_the_way_out_misses_it() {
    // A U open to the right, its middle in the opening.
    let u = united(&[
        rect(0.0, 0.0, 30.0, 60.0),
        rect(0.0, 0.0, 80.0, 12.0),
        rect(0.0, 48.0, 80.0, 60.0),
    ]);
    let s = silhouette(&[u], &plain(80.0));
    let p = clicker::Params {
        keyring: true,
        keyring_angle: 0.0,
        ..Default::default()
    };
    let sections = clicker::sections(&s.shape, &[], &p).unwrap();
    assert_eq!(sections.body.len(), 1);
    assert_eq!(sections.body[0].holes.len(), 1);
}

#[test]
fn a_cap_with_a_picture() {
    let s = silhouette(&[vec![rect(0.0, 0.0, 20.0, 20.0)]], &plain(40.0));
    let detail = [s.place(&[rect(10.0, 0.0, 20.0, 20.0)]).unwrap()];
    let made = clicker::make(&s.shape, &detail, &clicker::Params::default()).unwrap();
    all_sound(&made);
    let [body, cap] = &made.objects[..] else {
        panic!("two objects");
    };
    assert_eq!((body.parts.len(), cap.parts.len()), (1, 2));
    assert_eq!(cap.parts[1].level, Some(0));
    assert!(high(&cap.parts[1].mesh)[0] < 0.01);
    within(high(&cap.parts[1].mesh)[2], 0.6, 1e-5);
}

#[test]
fn the_fit_test_print() {
    let objects = clicker::fit_test(&clicker::Params::default()).unwrap();
    assert_eq!(objects.len(), 2);
    for object in &objects {
        assert_eq!(object.parts.len(), 1);
        sound(body(object));
    }
    within(wide(body(&objects[0])), 66.0, 0.01);
    assert_eq!(edge_mesh::split::split(body(&objects[1])).len(), 3);
}

/// The whole way the dialog goes: picture, trace, silhouette, object.
#[test]
fn objects_from_a_picture() {
    let (w, h) = (700, 560);
    let mut rgba = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let (x, y) = (x as f64, y as f64);
            let (dx, dy) = ((x - 350.0) / 300.0, (y - 280.0) / 240.0);
            let eye = (x - 250.0).hypot(y - 220.0) < 45.0 || (x - 450.0).hypot(y - 220.0) < 45.0;
            let mouth = (y - 380.0).abs() < 22.0 && (x - 350.0).abs() < 130.0;
            rgba.extend(if dx.hypot(dy) > 0.9 + 0.08 * (7.0 * dy.atan2(dx)).sin() {
                [0, 0, 0, 0]
            } else if eye {
                [20, 40, 160, 255]
            } else if mouth {
                [250, 240, 60, 255]
            } else {
                [200, 30, 40, 255]
            });
        }
    }
    let picture = picture::Picture::new(w, h, rgba).unwrap();
    for colours in [1, 3] {
        for side in [40.0, 80.0] {
            let traced = trace::trace(
                &picture,
                &trace::Params {
                    colours,
                    max_side: 1536,
                    width: side,
                    ..Default::default()
                },
            )
            .unwrap();
            assert_eq!(traced.levels.len(), colours);
            let levels: Vec<_> = traced.levels.into_iter().map(|l| l.shape).collect();
            let s = silhouette(
                &levels,
                &silhouette::Params {
                    longest_side: side,
                    ..Default::default()
                },
            );
            assert_eq!(s.shape.len(), 1);
            let detail: Vec<_> = (levels.iter())
                .filter(|_| colours > 1)
                .map(|level| s.place(level).unwrap())
                .collect();
            all_sound(&cutter::make(&s.shape, &cutter::Params::default()).unwrap());
            let made = boxes::make(&s.shape, &detail, &boxes::Params::default()).unwrap();
            all_sound(&made);
            assert_eq!(made.objects[1].parts.len() > 1, colours > 1);
            let p = clicker::Params {
                keyring: true,
                ..Default::default()
            };
            let made = clicker::make(&s.shape, &detail, &p).unwrap();
            all_sound(&made);
            assert_eq!(made.objects[1].parts.len() > 1, colours > 1);
        }
    }
}

#[test]
fn slivers_that_run_back_along_themselves() {
    // Left over between two colours of a trace, in nanometres.
    let slivers: [&[[i64; 2]]; 3] = [
        &[
            [-17510658, -24845776],
            [-17512657, -24268097],
            [-17392724, -23688425],
            [-17392725, -23688427],
            [-17512657, -24268095],
            [-17510658, -24845778],
            [-17438700, -25204573],
            [-17438698, -25204573],
        ],
        &[
            [-139428, -19941538],
            [131421, -18905113],
            [131421, -18905111],
            [-139430, -19941543],
            [-228766, -20161445],
            [-228765, -20161445],
        ],
        &[
            [-3995258, 130177],
            [-3630467, 913727],
            [-3265666, 1905188],
            [-3194842, 2176032],
            [-3265667, 1905185],
            [-3630466, 913731],
            [-3995257, 130180],
            [-4621900, -861254],
        ],
    ];
    let mut all = Vec::new();
    for points in slivers {
        let sliver = ExPolygon {
            contour: Polygon {
                points: points
                    .iter()
                    .map(|[x, y]| Point2 { x: *x, y: *y })
                    .collect(),
            },
            holes: Vec::new(),
        };
        let mesh = bands::prism(std::slice::from_ref(&sliver), 0.0, 0.6).unwrap();
        assert_eq!(check::defects(&mesh).malformed, 0);
        all.push(sliver);
    }
    // The good shape beside them is kept.
    all.push(rect(0.0, 0.0, 10.0, 10.0));
    let mesh = bands::prism(&all, 0.0, 0.6).unwrap();
    assert_eq!(check::defects(&mesh).malformed, 0);
    assert!(mesh.signed_volume() > 59.0);
}

#[test]
fn a_lid_with_colours_that_do_not_quite_meet() {
    let s = silhouette(&[vec![rect(0.0, 0.0, 40.0, 40.0)]], &plain(40.0));
    // Two with 0.02 mm between them and a third that touches at a point.
    let levels = [
        vec![rect(-10.0, -10.0, 0.0, 10.0)],
        vec![rect(0.02, -10.0, 10.0, 10.0)],
        vec![rect(-14.0, -14.0, -10.0, -10.0)],
    ];
    let made = boxes::make(&s.shape, &levels, &boxes::Params::default()).unwrap();
    all_sound(&made);
    assert_eq!(made.objects[1].parts.len(), 4);
}
