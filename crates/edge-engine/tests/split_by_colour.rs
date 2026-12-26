//! "Split" "By painted colour": a part's painted colours become parts of
//! the object, in place and in their filaments.

use edge_config::Settings;
use edge_engine::Model;
use edge_mesh::Mesh;
use edge_mesh::primitives::cuboid;
use edge_mesh::selector::code::evenly;

/// A block of 20 mm brought in from a file, painted: `sides` are each an
/// axis, a height on it and a filament.
fn painted(dir: &std::path::Path, sides: &[(usize, f32, u8)]) -> Model {
    let mesh = Mesh::from_triangle_soup(cuboid([0.0; 3], [20.0; 3]));
    let mut file = b"solid block\n".to_vec();
    for at in 0..mesh.triangles.len() {
        let corners: String = (mesh.triangle(at).iter())
            .map(|[x, y, z]| format!("vertex {x} {y} {z}\n"))
            .collect();
        file.extend(
            format!("facet normal 0 0 0\nouter loop\n{corners}endloop\nendfacet\n").bytes(),
        );
    }
    file.extend(b"endsolid block\n");
    let path = dir.join("block.stl");
    std::fs::write(&path, file).unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    let shape = model.objects()[0].shape().clone();
    let codes: Vec<(u32, String)> = {
        let mesh = &shape.parts()[0].mesh;
        (0..mesh.triangles.len())
            .filter_map(|at| {
                let corners = mesh.triangle(at);
                let low = |axis: usize| mesh.bounds().unwrap().0[axis];
                let (.., state) = sides.iter().find(|(axis, height, _)| {
                    (corners.iter()).all(|p| (p[*axis] - low(*axis) - height).abs() < 1e-3)
                })?;
                Some((at as u32, evenly(&[*state]).unwrap()))
            })
            .collect()
    };
    let part = shape.part_ids()[0];
    model
        .set_paint(
            None,
            object,
            edge_engine::PaintKind::Color,
            &[(part, codes)],
        )
        .unwrap();
    model
}

fn settings(mode: &str) -> Settings {
    let mut settings = edge_config::reference_defaults().clone();
    let own = format!(
        r##"{{"paint_depth_mode": "{mode}", "paint_depth_mm": "2",
            "filament_colour": ["#111111", "#222222", "#333333"],
            "filament_diameter": ["1.75", "1.75", "1.75"]}}"##
    );
    settings.overlay(&Settings::from_json(&own).unwrap());
    settings
}

fn volume(model: &Model) -> f64 {
    (model.objects()[0].shape().parts().iter())
        .map(|part| part.mesh.signed_volume())
        .sum()
}

#[test]
fn each_colour_becomes_a_part_in_its_filament() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = painted(dir.path(), &[(0, 20.0, 2), (0, 0.0, 3)]);
    let object = model.objects()[0].id();
    let shape = model.objects()[0].shape().clone();
    assert!(shape.part_is_painted(0));
    let notes = model
        .split_by_colour(
            None,
            object,
            shape.part_ids()[0],
            None,
            &settings("millimeters"),
        )
        .unwrap();
    assert!(notes.is_empty(), "{notes:?}");
    let shape = model.objects()[0].shape().clone();
    let parts: Vec<(Option<&str>, Option<usize>)> = (shape.parts().iter())
        .map(|part| (part.name.as_deref(), part.own_filament))
        .collect();
    let name = parts[0].0.unwrap().to_owned();
    assert_eq!(
        parts,
        [
            (Some(name.as_str()), None),
            (Some(format!("{name} F2").as_str()), Some(2)),
            (Some(format!("{name} F3").as_str()), Some(3)),
        ]
    );
    assert!(!(0..3).any(|at| shape.part_is_painted(at)));
    assert!((volume(&model) - 8000.0).abs() < 0.1);
    // Bounded colours get shells of their own, as painted ones do.
    let own = model.objects()[0].settings();
    assert!(
        own.contains(&("interface_shells".into(), "1".into())),
        "{own:?}"
    );
    // There is nothing more to split.
    let again = model.split_by_colour(
        None,
        object,
        shape.part_ids()[0],
        None,
        &settings("millimeters"),
    );
    assert!(
        again
            .unwrap_err()
            .to_string()
            .contains("no painted colours")
    );
}

#[test]
fn a_depth_asked_for_comes_before_the_process() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = painted(dir.path(), &[(0, 20.0, 2)]);
    let object = model.objects()[0].id();
    let part = model.objects()[0].shape().part_ids()[0];
    model
        .split_by_colour(None, object, part, Some(3.0), &settings("unlimited"))
        .unwrap();
    let shape = model.objects()[0].shape().clone();
    let (low, high) = shape.parts()[1].mesh.bounds().unwrap();
    assert!((high[0] - low[0] - 3.0).abs() < 1e-2, "{low:?} {high:?}");
}
