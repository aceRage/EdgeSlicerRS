//! Precise Seam parts, from the project to the G-code.

use edge_config::Settings;
use edge_engine::{Chosen, Model, Overrides, PartKind, PreciseSeam, Unwatched, Warning};
use edge_mesh::{Mesh, primitives::cuboid};

/// A block 20 x 20 x 4 mm and a box over its front from 12 to 15 mm of its
/// left side as deep as `depth`, a part of it that is made a Precise Seam
/// part asking for `seam`, or a modifier: where each layer's outer wall
/// starts, and what there is to say of the file.
fn starts(seam: Option<PreciseSeam>, depth: f32) -> (Vec<[f64; 2]>, Vec<Warning>) {
    let soup = cuboid([100.0, 100.0, 0.0], [120.0, 120.0, 4.0])
        .into_iter()
        .chain(cuboid([112.0, 95.0, 0.0], [115.0, 95.0 + depth, 4.0]));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("block.stl");
    let mesh = Mesh::from_triangle_soup(soup);
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.split_to_parts(None, object).unwrap();
    let parts = model.objects()[0].shape().part_ids().to_vec();
    let small = (0..parts.len())
        .find(|at| {
            let mesh = &model.objects()[0].shape().parts()[*at].mesh;
            let (least, most) = mesh.bounds().unwrap();
            most[0] - least[0] < 10.0
        })
        .unwrap();
    let kind = match seam {
        Some(_) => PartKind::PreciseSeam,
        None => PartKind::Modifier,
    };
    model
        .set_part_kind(None, object, &[parts[small]], kind)
        .unwrap();
    if let Some(seam) = seam.filter(|seam| *seam != PreciseSeam::Center) {
        (model.set_seam_type(None, object, &[parts[small]], seam)).unwrap();
    }
    let overrides = Overrides {
        settings: Settings::from_json(r#"{"skirt_loops": "0", "seam_position": "back"}"#).unwrap(),
        ..Overrides::default()
    };
    let job =
        edge_engine::prepare(model.place(None).unwrap(), &Chosen::default(), &overrides).unwrap();
    assert!(!job.remarks.iter().any(|said| said.contains("Precise Seam")));
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    let gcode = sliced.gcode("2001-01-01 at 00:00:00").unwrap();
    let text = String::from_utf8(gcode.text).unwrap();
    let (mut found, mut at, mut wall) = (Vec::new(), [0.0; 2], false);
    for line in text.lines() {
        if let Some(kind) = line.strip_prefix(";TYPE:") {
            wall = kind == "Outer wall";
        } else if line.starts_with("G1 ") || line.starts_with("G0 ") {
            let word = |axis: char| {
                line.split_whitespace()
                    .find_map(|word| word.strip_prefix(axis)?.parse::<f64>().ok())
            };
            if wall && word('X').is_some() && word('E').is_some_and(|e| e > 0.0) {
                found.push(at);
                wall = false;
            }
            at = [word('X').unwrap_or(at[0]), word('Y').unwrap_or(at[1])];
        }
    }
    (found, gcode.warnings)
}

#[test]
fn a_precise_seam_part_places_the_seam_and_tells_when_it_goes_right_through() {
    // At the back without one.
    let (plain, warnings) = starts(None, 10.0);
    assert_eq!(warnings, []);
    let (front, warnings) = starts(Some(PreciseSeam::Center), 10.0);
    assert_eq!(warnings, []);
    assert!(front.len() >= 18 && front.len() == plain.len());
    for (front, back) in front.iter().zip(&plain) {
        assert!(back[1] - front[1] > 18.0, "{front:?} {back:?}");
        assert!((front[0] - 113.5).abs() < 2e-3, "{front:?}");
    }
    // Where the stretch of wall in it begins, and where it ends.
    for (seam, x) in [(PreciseSeam::Left, 112.0), (PreciseSeam::Right, 115.0)] {
        let (found, _) = starts(Some(seam), 10.0);
        assert_eq!(found.len(), plain.len());
        for start in found {
            assert!(
                (start[0] - x).abs() < 0.1 && start[1] < 101.0,
                "{seam:?} {start:?}"
            );
        }
    }
    // Kept out of it, the seam stays where it was.
    let (blocked, _) = starts(Some(PreciseSeam::Blocked), 10.0);
    assert_eq!(blocked, plain);
    let (_, warnings) = starts(Some(PreciseSeam::Center), 30.0);
    let said: Vec<String> = warnings.iter().map(ToString::to_string).collect();
    assert_eq!(
        said,
        [
            "Precise Seam: modifier fully crosses the printable perimeter. Seam placement may differ from expected."
        ]
    );
}
