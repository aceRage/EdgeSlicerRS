//! Connectors on a bent and on a drawn cut: where they stand, what each
//! half gets, that they go together, and that the cut is made again from
//! what is kept of it.

use std::path::Path;

use edge_engine::curved::Sheet;
use edge_engine::drawn::{DrawCutParams, DrawCutSample, RecipeStroke};
use edge_engine::{
    Bed, Connector, ConnectorKind, ConnectorShape, ConnectorStyle, CutOptions, DrawnCut, Model,
    ModelObject, PartKind, Saving, Transform,
};
use edge_mesh::Mesh;
use edge_mesh::boolean::{Op, Options, Solid};

const BED: Bed = Bed {
    min: [0.0, 0.0],
    max: [256.0, 256.0],
};

/// A cube of 30 mm, and the plane through its middle, looking up.
fn cube(dir: &Path) -> (Model, u64, Transform) {
    let path = dir.join("cube.stl");
    let mesh = Mesh::from_triangle_soup(edge_mesh::primitives::cuboid([0.0; 3], [30.0; 3]));
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    // Any edit settles a bare model on the bed.
    let id = model.objects()[0].id();
    model.rename(Some(&BED), id, "cube").unwrap();
    let copy = model.objects()[0].copies()[0].id();
    let (_, reach) = model.in_scene(Some(&BED), copy).unwrap();
    let [low, high] = reach.unwrap();
    let mid = [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0, 15.0];
    let plane = Transform {
        rows: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], mid],
    };
    (model, copy, plane)
}

/// A dome about 18 mm round at its top, 6 mm over the plane.
fn dome() -> Sheet {
    let mut sheet = Sheet::flat(5, 5, 40.0, 40.0);
    sheet.z[12] = 6.0;
    sheet
}

/// A line across the cube's top, an arc of 40 mm through its middle,
/// through all.
fn arc() -> DrawnCut {
    let half = (15.0_f64 / 40.0).asin();
    let samples: Vec<DrawCutSample> = (0..61)
        .map(|i| {
            let a = -half + 2.0 * half * f64::from(i) / 60.0;
            DrawCutSample {
                pos: [40.0 * a.sin(), 40.0 * (1.0 - a.cos()), 15.0],
                normal: [0.0, 0.0, 1.0],
                facet: 0,
            }
        })
        .collect();
    DrawnCut {
        stroke: RecipeStroke {
            samples,
            closed: false,
            smoothing: 0.0,
            stroke_bounds: Vec::new(),
            finished_open: true,
        },
        params: DrawCutParams {
            extension: 5.0,
            through_all: true,
            ..DrawCutParams::default()
        },
    }
}

/// A connector on the plane at `(x, y, z)` of it.
fn on(plane: &Transform, at: [f64; 3], kind: ConnectorKind) -> Connector {
    let pin = edge_engine::pushfit::Pin::default();
    let of_pin = kind == ConnectorKind::Pin;
    Connector {
        at: plane.apply(at),
        radius: if of_pin { pin.diameter / 2.0 } else { 2.5 },
        height: if of_pin {
            pin.length_upper + pin.length_lower
        } else {
            4.0
        },
        radius_tolerance: 0.05,
        height_tolerance: 0.1,
        z_angle: 0.0,
        kind,
        style: ConnectorStyle::Prism,
        shape: ConnectorShape::Circle,
        pin,
        flexi: edge_engine::flexi::FlexiParams::default(),
        tac: edge_engine::tac::TacParams::default(),
    }
}

/// The parts of an object of one kind, one mesh in the object's own
/// coordinates, `named` picking them.
fn parts(object: &ModelObject, kind: PartKind, named: impl Fn(&str) -> bool) -> Mesh {
    let mut mesh = Mesh::default();
    for part in object.shape().parts() {
        if part.kind == kind && named(part.name.as_deref().unwrap_or_default()) {
            mesh.append(&part.mesh, &part.transform);
        }
    }
    mesh
}

fn volume(a: &Mesh, b: &Mesh, op: Op) -> f64 {
    let (a, b) = (Solid::new(a).unwrap(), Solid::new(b).unwrap());
    a.boolean_with(&b, op, &Options::default())
        .unwrap()
        .mesh()
        .unwrap()
        .signed_volume()
}

fn holes(object: &ModelObject) -> Vec<String> {
    object
        .shape()
        .parts()
        .iter()
        .filter(|part| part.kind == PartKind::Negative)
        .map(|part| part.name.clone().unwrap_or_default())
        .collect()
}

#[test]
fn a_plug_on_a_dome_stands_on_its_half_and_goes_into_the_other() {
    let dir = tempfile::tempdir().unwrap();
    let (mut model, copy, plane) = cube(dir.path());
    let sheet = dome();
    let mut plug = on(&plane, [4.0, -3.0, 0.0], ConnectorKind::Plug);
    plug.radius = 3.0;
    let options = CutOptions {
        sheet: Some(sheet.clone()),
        connectors: vec![plug],
        ..CutOptions::default()
    };
    let standing = model
        .cut_standing(Some(&BED), copy, &plane, &options)
        .unwrap()
        .unwrap();
    let stand = standing.stand(plug.at, &plug);
    assert!(stand.fits() && stand.deviation > 0.15, "{stand:?}");
    model.cut(Some(&BED), copy, &plane, &options).unwrap();
    let [upper, lower] = model.objects() else {
        panic!("two halves");
    };
    let connector = |name: &str| name.starts_with("Connector");
    let half = |object: &ModelObject| parts(object, PartKind::Normal, |name| !connector(name));
    let foot = parts(lower, PartKind::Normal, connector);
    let hole = parts(upper, PartKind::Negative, connector);
    // The halves and the plug are in one frame. The plug: as deep as it was
    // set into the upper half, its foot as far down as the sheet strays.
    let height = 4.0 + stand.deviation;
    let sides = edge_mesh::connector::CIRCLE as f64;
    let circle = sides / 2.0 * 9.0 * (std::f64::consts::TAU / sides).sin();
    assert!(
        (foot.signed_volume() - circle * height).abs() < 0.05,
        "{} {}",
        foot.signed_volume(),
        circle * height
    );
    // It goes into the upper half: nothing of that half is in its way.
    let left = Solid::new(&half(upper))
        .unwrap()
        .boolean_with(
            &Solid::new(&hole).unwrap(),
            Op::Difference,
            &Options::default(),
        )
        .unwrap()
        .mesh()
        .unwrap();
    assert!(volume(&left, &foot, Op::Intersection) < 1e-3);
    // And it stands on the lower half all round: what is right under its
    // foot is that half's.
    let mut under = Mesh::default();
    under.append(
        &foot,
        &Transform::translation(stand.axes[2].map(|v| -v * (height - 0.02))),
    );
    let on_half = volume(&half(lower), &under, Op::Intersection);
    assert!(
        (on_half - under.signed_volume()).abs() < 0.02 * under.signed_volume(),
        "{on_half} of {}",
        under.signed_volume()
    );
}

#[test]
fn each_kind_on_a_dome_and_on_a_drawn_strip_is_cut_saved_and_made_again() {
    let dir = tempfile::tempdir().unwrap();
    for drawn in [false, true] {
        let (mut model, copy, plane) = cube(dir.path());
        // Beside each other along the surface: on the sheet, and down the
        // strip at the arc's middle, where it is at y = x² / 80.
        let at = |x: f64, down: f64| {
            if drawn {
                [x, 40.0 - (1600.0 - x * x).sqrt(), down]
            } else {
                [x, down, 0.0]
            }
        };
        let kinds = [
            (ConnectorKind::Plug, at(-8.0, 6.0)),
            (ConnectorKind::Snap, at(-8.0, -6.0)),
            (ConnectorKind::Dowel, at(0.0, 0.0)),
            (ConnectorKind::Pin, at(8.0, 7.0)),
            (ConnectorKind::Tac, at(8.0, -7.0)),
        ];
        let options = CutOptions {
            sheet: (!drawn).then(dome),
            drawn: drawn.then(arc),
            connectors: kinds
                .iter()
                .map(|(kind, at)| on(&plane, *at, *kind))
                .collect(),
            ..CutOptions::default()
        };
        let standing = model
            .cut_standing(Some(&BED), copy, &plane, &options)
            .unwrap()
            .unwrap();
        for c in &options.connectors {
            let stand = standing.stand(c.at, c);
            assert_eq!(stand.refusal(), None, "{drawn} {:?} {stand:?}", c.kind);
        }
        let done = model.cut(Some(&BED), copy, &plane, &options).unwrap();
        // Two halves, the dowel, the pin and the TAC Joint.
        assert_eq!(done.made.len(), 5, "{drawn}");
        assert_eq!(done.pins, 1);
        for object in model.objects() {
            for part in object.shape().parts() {
                assert!(!part.mesh.triangles.is_empty());
                Solid::new(&part.mesh).unwrap_or_else(|e| panic!("{drawn} {:?}: {e}", part.name));
            }
        }
        // The upper half: the plug's, the snap's and the dowel's hole, the
        // pin's with its mouth, the TAC Joint's; the lower the last four.
        assert_eq!(
            holes(&model.objects()[0]),
            [
                "Connector-1",
                "Connector-2",
                "Connector-3_A",
                "Connector-4_A",
                "Connector-4_A_mouth",
                "Connector-5_A"
            ]
        );
        assert_eq!(
            holes(&model.objects()[1]),
            [
                "Connector-3_B",
                "Connector-4_B",
                "Connector-4_B_mouth",
                "Connector-5_B"
            ]
        );
        let name = if drawn { "strip.3mf" } else { "dome.3mf" };
        let path = dir.path().join(name);
        model.save(&path, &Saving::None, Some(&BED)).unwrap();
        if let Ok(keep) = std::env::var("EDGE_CUT_KEEP") {
            std::fs::copy(&path, Path::new(&keep).join(name)).unwrap();
        }
        // Read back: the connectors stand where they stood.
        let mut back = Model::open(&path).unwrap();
        let half = back.objects()[0].copies()[0].id();
        let edit = back.cut_edit(Some(&BED), half).unwrap();
        assert_eq!(edit.recipe.connectors.len(), 5);
        let again = CutOptions {
            connectors: options
                .connectors
                .iter()
                .zip(&edit.recipe.connectors)
                .map(|(c, kept)| Connector {
                    at: std::array::from_fn(|axis| {
                        kept.pos[axis] + edit.plane.rows[3][axis] - edit.recipe.plane.rows[3][axis]
                    }),
                    ..*c
                })
                .collect(),
            ..options.clone()
        };
        let standing = back
            .cut_standing(Some(&BED), edit.copy, &edit.plane, &again)
            .unwrap()
            .unwrap();
        for ((c, kept), (_, at)) in again
            .connectors
            .iter()
            .zip(&edit.recipe.connectors)
            .zip(kinds)
        {
            let stand = standing.stand(c.at, c);
            assert_eq!(stand.refusal(), None);
            assert!(
                (stand.at[0] - at[0]).abs() < 0.01 && (stand.at[1] - at[1]).abs() < 0.01,
                "{:?} {at:?}",
                stand.at
            );
            // Its frame is kept as it was cut.
            for axis in 0..3 {
                assert!((kept.rotation.rows[2][axis] - stand.axes[2][axis]).abs() < 1e-3);
            }
        }
        back.cut(Some(&BED), edit.copy, &edit.plane, &again)
            .unwrap();
        assert_eq!(back.objects().len(), 5);
        for (one, other) in model.objects().iter().zip(back.objects()) {
            let (a, b) = (
                parts(one, PartKind::Normal, |_| true).signed_volume(),
                parts(other, PartKind::Normal, |_| true).signed_volume(),
            );
            assert!((a - b).abs() < 0.05, "{a} {b}");
        }
    }
}

#[test]
fn a_connector_that_cannot_stand_there_stops_the_cut_and_leaves_the_object() {
    let dir = tempfile::tempdir().unwrap();
    let (mut model, copy, plane) = cube(dir.path());
    let mut tight = Sheet::flat(5, 5, 20.0, 20.0);
    tight.z[12] = 10.0;
    let mut refused = |sheet: Sheet, connector: Connector| {
        let options = CutOptions {
            sheet: Some(sheet),
            connectors: vec![connector],
            ..CutOptions::default()
        };
        let why = model
            .cut(Some(&BED), copy, &plane, &options)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        assert_eq!(model.objects().len(), 1);
        why
    };
    let why = refused(tight, on(&plane, [0.0; 3], ConnectorKind::Tac));
    assert!(why.contains("curves too much"), "{why}");
    let why = refused(dome(), on(&plane, [18.0, 0.0, 0.0], ConnectorKind::Plug));
    assert!(why.contains("outside the part's cross-section"), "{why}");
    let why = refused(dome(), on(&plane, [0.0; 3], ConnectorKind::Flexi));
    assert!(why.contains("needs a flat cut"), "{why}");
}
