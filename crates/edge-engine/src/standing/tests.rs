use super::*;
use crate::CutThickness;
use crate::drawn::{DrawCutDirection, DrawCutError};

/// A cube of 30 mm about the origin.
fn cube() -> Mesh {
    let mut mesh = Mesh::default();
    for corner in 0..8u32 {
        mesh.vertices.push(std::array::from_fn(|axis| {
            if corner >> axis & 1 == 1 { 15.0 } else { -15.0 }
        }));
    }
    mesh.triangles = vec![
        [0, 2, 1],
        [1, 2, 3],
        [4, 5, 6],
        [5, 7, 6],
        [0, 1, 4],
        [1, 5, 4],
        [2, 6, 3],
        [3, 6, 7],
        [0, 4, 2],
        [2, 4, 6],
        [1, 3, 5],
        [3, 7, 5],
    ];
    assert!((mesh.signed_volume() - 27_000.0).abs() < 1e-6);
    mesh
}

/// The reference's gentle and tight domes (test_cut_connector_surface.cpp):
/// about 18 mm and 4 mm round at the top.
fn dome(half: f64, high: f64) -> Sheet {
    let mut sheet = Sheet::flat(5, 5, half, half);
    sheet.z[12] = high;
    sheet
}

/// A line across the cube's top, an arc of `radius` through its middle.
fn arc(radius: f64, half_angle: f64) -> DrawCutStroke {
    let mut stroke = DrawCutStroke::new();
    for i in 0..61 {
        let a = -half_angle + 2.0 * half_angle * f64::from(i) / 60.0;
        stroke.append(
            [radius * a.sin(), radius * (1.0 - a.cos()), 15.0],
            [0.0, 0.0, 1.0],
            i as usize,
        );
    }
    assert_eq!(stroke.finish(1.0, 0.0, false), DrawCutError::None);
    stroke
}

fn through() -> DrawCutParams {
    DrawCutParams {
        direction: DrawCutDirection::SurfaceNormal,
        extension: 5.0,
        through_all: true,
        ..DrawCutParams::default()
    }
}

#[test]
fn on_a_dome_a_connector_stands_along_the_sheets_normal() {
    let sheet = dome(40.0, 6.0);
    let standing = Standing::bent(&sheet, [0.0, 0.0], &cube()).unwrap();
    // At the top: straight up, 6 mm over the plane, whatever height it was
    // given.
    let top = standing.stand([0.0, 0.0, -3.0], 2.5);
    assert!((top.at[2] - 6.0).abs() < 1e-9 && top.fits() && top.inside);
    assert!(top.axes[2][2] > 0.999_999 && top.tilt < 0.1);
    // Beside it: square to the sheet, its x the plane's own laid on it.
    let side = standing.stand([8.0, 0.0, 0.0], 2.5);
    let step = 1e-3;
    let slope = (sheet.height(8.0 + step, 0.0) - sheet.height(8.0 - step, 0.0)) / (2.0 * step);
    assert!((side.tilt - slope.atan().to_degrees().abs()).abs() < 1e-6);
    assert!(side.axes[2][0] > 0.0 && side.axes[0][1].abs() < 1e-9 && side.axes[0][0] > 0.0);
    assert!(dot(side.axes[0], side.axes[2]).abs() < 1e-12);
    // The strays: more under a wider foot.
    assert!(
        side.deviation > 0.0 && side.deviation < standing.stand([8.0, 0.0, 0.0], 5.0).deviation
    );
}

#[test]
fn where_the_surface_curves_too_much_or_the_part_ends_a_connector_is_refused() {
    let tight = Standing::bent(&dome(20.0, 10.0), [0.0, 0.0], &cube()).unwrap();
    let on_top = tight.stand([0.0; 3], 2.9);
    assert!(on_top.on && on_top.inside && on_top.deviation > MAX_DEVIATION);
    assert!(on_top.refusal().unwrap().contains("curves too much"));
    let gentle = Standing::bent(&dome(40.0, 6.0), [0.0, 0.0], &cube()).unwrap();
    let beside = gentle.stand([20.0, 0.0, 0.0], 1.0);
    assert!(!beside.inside);
    assert!(
        beside
            .refusal()
            .unwrap()
            .contains("outside the part's cross-section")
    );
}

#[test]
fn a_thick_bent_cuts_faces_are_along_the_connectors_own_axis() {
    let sheet = dome(40.0, 6.0);
    let standing = Standing::bent(&sheet, [-0.5, 0.5], &cube()).unwrap();
    let top = standing.stand([0.0; 3], 2.5);
    assert!((top.faces[0] + 0.5).abs() < 1e-3 && (top.faces[1] - 0.5).abs() < 1e-3);
    // Where it leans, the faces, half a millimetre off along the plane's
    // normal, are nearer along its own.
    let side = standing.stand([12.0, 0.0, 0.0], 1.0);
    let lean = side.tilt.to_radians().cos();
    assert!(
        (side.faces[1] - 0.5 * lean).abs() < 0.01,
        "{:?} {lean}",
        side.faces
    );
}

#[test]
fn on_a_drawn_strip_a_connector_stands_square_to_it_and_into_the_upper_half() {
    let stroke = arc(40.0, (15.0_f64 / 40.0).asin());
    let mut params = through();
    params.thickness = 1.0;
    params.thickness_offset = CutThickness::Centred;
    let standing = Standing::drawn(&stroke, &params, [-0.5, 0.5], &cube()).unwrap();
    let surface = DrawnSurface::new(&stroke, &params).unwrap();
    let at = surface.point(0.5 * surface.length(), 15.0);
    // Down the middle of the cube, the line's lowest point.
    assert!(norm(at) < 0.01, "{at:?}");
    let back = surface.project(at);
    assert!((back.w - 15.0).abs() < 1e-6 && back.off < 0.07, "{back:?}");
    let stand = standing.stand(at, 3.5);
    assert!(stand.fits() && stand.inside && stand.clear);
    // Square to the strip, which runs along x there and straight down.
    assert!(stand.axes[2][1].abs() > 0.999, "{:?}", stand.axes);
    assert!(standing.over(add(at, mul(stand.axes[2], 0.5))));
    assert!((stand.tilt - 90.0).abs() < 1.0);
    // An arc of 40 mm strays 3.5²/80 = 0.153 mm from its tangent over
    // 3.5 mm.
    assert!(
        (stand.deviation - 0.153).abs() < 0.02,
        "{}",
        stand.deviation
    );
    assert!((stand.faces[0] + 0.5).abs() < 0.1 && (stand.faces[1] - 0.5).abs() < 0.1);
    // Near the line's end, not clear of the strip's edge.
    let end = surface.point(1.0, 15.0);
    assert!(!standing.stand(end, 3.5).clear);
    // A line bent 5 mm round is too tight for it.
    let bent = arc(5.0, 0.6 * std::f64::consts::PI);
    let tight = Standing::drawn(&bent, &through(), [0.0, 0.0], &cube()).unwrap();
    let surface = DrawnSurface::new(&bent, &through()).unwrap();
    let at = surface.point(0.5 * surface.length(), 15.0);
    assert!(
        tight
            .stand(at, 3.5)
            .refusal()
            .unwrap()
            .contains("curves too much")
    );
}

#[test]
fn on_a_plugs_flat_foot_a_connector_stands_along_the_core() {
    // A ring of 8 mm on the cube's top, 6 mm deep, straight down.
    let mut ring = DrawCutStroke::new();
    for i in 0..60 {
        let a = std::f64::consts::TAU * f64::from(i) / 60.0;
        ring.append(
            [8.0 * a.cos(), 8.0 * a.sin(), 15.0],
            [0.0, 0.0, 1.0],
            i as usize,
        );
    }
    assert_eq!(ring.finish(1.0, 0.0, true), DrawCutError::None);
    let params = DrawCutParams {
        extension: 3.0,
        through_all: false,
        depth: 6.0,
        angle_deg: 80.0,
        ..DrawCutParams::default()
    };
    let standing = Standing::drawn(&ring, &params, [0.0, 0.0], &cube()).unwrap();
    // Looked at from above: the foot of the plug, in its middle.
    let foot = standing.pick([0.5, 0.25, 14.0], [0.0, 0.0, -1.0]).unwrap();
    assert!(foot[2] < 12.0 && foot[2] > 5.0, "{foot:?}");
    let stand = standing.stand(foot, 2.5);
    assert!(stand.fits() && stand.inside, "{stand:?}");
    // Up is into the plug, the upper half of a loop's cut.
    assert!(stand.axes[2][2] > 0.999, "{:?}", stand.axes);
    // Beside the part there is nothing to click.
    assert_eq!(standing.pick([30.0, 0.0, 40.0], [0.0, 0.0, -1.0]), None);
}

#[test]
fn a_click_lands_on_the_cut_face_through_the_part_alone() {
    let sheet = dome(40.0, 6.0);
    // A thick cut is clicked on the lower half's own face.
    let standing = Standing::bent(&sheet, [-1.0, 1.0], &cube()).unwrap();
    let hit = standing.pick([3.0, 2.0, 40.0], [0.0, 0.0, -1.0]).unwrap();
    assert!(
        (hit[2] - (sheet.height(3.0, 2.0) - 1.0)).abs() < 0.02,
        "{hit:?}"
    );
    assert_eq!(standing.pick([16.0, 0.0, 40.0], [0.0, 0.0, -1.0]), None);
}
