use edge_clip::Join;
use edge_config::{Settings, Value};
use edge_mesh::Mesh;

use super::super::limits::Accepted;
use super::super::surface::tests::{dome, turned};
use super::*;

const HEIGHT: f64 = 0.2;

/// Plans a model on the X1 Carbon with these settings, with walls laid
/// along its outlines and these supports.
fn planned(
    mesh: &Mesh,
    of: &[(&str, &str)],
    supports: &[(f64, Vec<ExPolygon>)],
) -> Result<Plan, String> {
    let mut settings = Settings::default();
    for (key, value) in [("printer_model", "Bambu Lab X1 Carbon")].iter().chain(of) {
        settings.insert(*key, Value::One((*value).to_owned()));
    }
    let number = |key: &str, or: f64| settings.float(key).unwrap().unwrap_or(or);
    let accepted = Accepted {
        developer: true,
        ..Accepted::default()
    };
    let dev = Dev::read(&settings, true).unwrap();
    let head = HeadLimits::read(&settings, &dev, &accepted).unwrap();
    assert_eq!(head.refusal, None);
    let nozzle = NozzleTolerance::read(&settings, &head, &dev).unwrap();
    let model = Model::new(mesh);
    let high = mesh
        .vertices
        .iter()
        .map(|v| f64::from(v[2]))
        .fold(0.0, f64::max);
    let count = ((high / HEIGHT).round()).max(1.0) as usize;
    let tops: Vec<f64> = (1..=count).map(|n| n as f64 * HEIGHT).collect();
    let middles: Vec<f64> = tops.iter().map(|top| top - HEIGHT / 2.0).collect();
    let outlines = sections(&model, &middles).unwrap();
    let lines = |layer: usize| -> Vec<Vec<Point2>> {
        let walls = edge_clip::offset(&outlines[layer], scaled(-0.21), Join::MITER).unwrap();
        (walls.iter().flat_map(ExPolygon::rings))
            .map(|ring| {
                ring.points
                    .iter()
                    .chain(ring.points.first())
                    .copied()
                    .collect()
            })
            .collect()
    };
    let flat = Flat {
        tops: &tops,
        outlines: outlines.iter().map(Vec::as_slice).collect(),
        lines: &lines,
        supports: supports.to_vec(),
    };
    let asked = Asked {
        layers: number("curved_tops_layers", 3.0) as usize,
        height: HEIGHT,
        max_angle: number("curved_tops_max_angle", 15.0),
        printable_height: number("printable_height", 250.0),
        head: &head,
        dev: &dev,
        nozzle: &nozzle,
    };
    match plan(&model, &flat, &asked) {
        Ok(plan) => Ok(plan),
        Err(Stop::Refused(why)) => Err(why),
        Err(Stop::Failed(error)) => panic!("{error:?}"),
    }
}

/// The two put together, as they stand.
fn both(mut one: Mesh, other: &Mesh) -> Mesh {
    let from = one.vertices.len() as u32;
    one.vertices.extend(&other.vertices);
    (one.triangles).extend(other.triangles.iter().map(|t| t.map(|v| v + from)));
    one
}

/// What the C++ slicer says of the same part on the same printer: "1
/// surface(s), 3 curved layers; rise 1.80 mm of 2.00 mm allowed, steepest
/// slope 10.1 of 15.0 degrees allowed".
#[test]
fn a_gentle_cap_is_curved_whole() {
    let plan = planned(&dome(5.0, 20.0, 1.8), &[], &[]).unwrap();
    assert_eq!((plan.surfaces, plan.cut, plan.areas.len()), (1, None, 3));
    assert_eq!(
        (mm(plan.rise), deg(plan.slope)),
        ("1.80".to_owned(), "10.1".to_owned())
    );
    assert!((plan.bottom - 4.4).abs() < 1e-5 && (plan.safe - 7.8).abs() < 1e-5);
    assert_eq!(plan.notes, Vec::<String>::new());
}

#[test]
fn one_that_rises_more_than_the_head_allows_is_curved_over_a_cut() {
    // 3.4 mm at 13 degrees; the head allows 2 mm.
    let plan = planned(&dome(5.0, 30.0, 3.4), &[], &[]).unwrap();
    let cut = plan.cut.unwrap();
    // The first layer at most 2 mm under the top.
    assert!((cut - 6.4).abs() < 1e-5, "{cut}");
    assert!(plan.rise <= 2.0 + 1e-4 && plan.bottom == cut);
    // The highest layer reaches farthest, and none where the surface is
    // less than a layer over the cut.
    let areas: Vec<f64> = plan.areas.iter().map(|of| area(of)).collect();
    assert!(areas[0] < areas[1] && areas[1] < areas[2], "{areas:?}");
    assert!(areas[2] < area(&plan.footprint));
    assert!(plan.notes[0].starts_with("Partly curved: 1 surface(s) rise up to 3.40 mm"));
    assert!(plan.notes[0].contains("prints as flat layers"));
}

#[test]
fn what_stands_beside_raises_the_cut_or_ends_it() {
    let cap = dome(5.0, 20.0, 1.8);
    let beside = |high: f64| {
        both(
            cap.clone(),
            &turned([85.0, 50.0], &[(0.0, 5.0), (high, 5.0)]),
        )
    };
    // No higher than the lowest curved line: in nothing's way.
    let strict = [("curved_tops_nozzle_tolerance", "0")];
    assert_eq!(planned(&beside(4.4), &strict, &[]).unwrap().cut, None);
    // Higher: the block starts over it.
    let plan = planned(&beside(5.4), &strict, &[]).unwrap();
    assert!((plan.cut.unwrap() - 5.4).abs() < 1e-5);
    assert!(plan.notes[0].contains("parts of the object next to the curved surface stand"));
    // The nozzle's tolerance lets it stand that much and a layer higher.
    let plan = planned(
        &beside(5.0),
        &[("curved_tops_nozzle_tolerance", "0.4")],
        &[],
    )
    .unwrap();
    assert_eq!(plan.cut, None);
    // As high as the cap: nothing is left to curve.
    let why = planned(&beside(6.8), &strict, &[]).unwrap_err();
    assert!(
        why.contains("no layer leaves a curved part above it"),
        "{why}"
    );
    // Which only a developer may pass.
    let dev = [strict[0], ("curved_tops_dev_allow_material_beside", "1")];
    let plan = planned(&beside(6.8), &dev, &[]).unwrap();
    assert_eq!(plan.cut, None);
    assert!(plan.notes[0].starts_with("Developer override: curved although part of it"));
}

#[test]
fn supports_are_in_the_way_only_within_the_heads_reach_and_the_blocks_height() {
    let cap = dome(5.0, 20.0, 1.8);
    let pillar = |x: f64, top: f64| {
        let at = |dx: f64, dy: f64| Point2::from_mm(x + dx, 50.0 + dy);
        let contour = edge_geom::Polygon {
            points: vec![at(-1.0, -1.0), at(1.0, -1.0), at(1.0, 1.0), at(-1.0, 1.0)],
        };
        vec![(
            top,
            vec![ExPolygon {
                contour,
                holes: Vec::new(),
            }],
        )]
    };
    // Below the block; and in it, by the rim: 1 mm over the bottom the
    // nozzle reaches 1.18 mm and half a mm more.
    assert!(planned(&cap, &[], &pillar(72.0, 4.4)).is_ok());
    let why = planned(&cap, &[], &pillar(72.0, 5.4)).unwrap_err();
    assert!(
        why.contains("within 1.68 mm of the curved surface"),
        "{why}"
    );
    assert!(planned(&cap, &[], &pillar(73.0, 5.4)).is_ok());
    // 3 mm over it the sock is that low, and it is wide.
    assert!(planned(&cap, &[], &pillar(80.0, 7.4)).is_err());
    assert!(planned(&cap, &[], &pillar(95.0, 7.4)).is_ok());
    let dev = [("curved_tops_dev_allow_supports_in_reach", "1")];
    let plan = planned(&cap, &dev, &pillar(72.0, 5.4)).unwrap();
    assert!(plan.notes[0].contains("reach Z 5.40 mm, into the curved layers (from Z 4.40 mm)"));
}

#[test]
fn a_top_that_is_flat_steep_or_too_high_is_refused() {
    let why = |mesh: &Mesh, of: &[(&str, &str)]| planned(mesh, of, &[]).unwrap_err();
    let flat = turned([50.0, 50.0], &[(0.0, 10.0), (5.0, 10.0)]);
    assert!(why(&flat, &[]).contains("no top surface that is curved"));
    let steep = turned([50.0, 50.0], &[(0.0, 10.0), (8.0, 0.02)]);
    assert!(why(&steep, &[]).contains("no top surface"));
    let cap = dome(5.0, 20.0, 1.8);
    let low = why(&cap, &[("printable_height", "7.5")]);
    assert!(low.contains("would need Z 7.80 mm"), "{low}");
}

#[test]
fn a_steeper_angle_than_is_allowed_is_not_used_and_said() {
    let plan = planned(
        &dome(5.0, 20.0, 1.8),
        &[("curved_tops_max_angle", "35")],
        &[],
    )
    .unwrap();
    assert!(plan.notes[0].contains("is set to 35.0 degrees; 20.0 degrees is used"));
    // More than has been printed on the X1 Carbon.
    let plan = planned(&dome(5.0, 20.0, 1.96), &[], &[]).unwrap();
    assert!(
        plan.notes[0].contains("goes beyond what has been printed"),
        "{:?}",
        plan.notes
    );
}
