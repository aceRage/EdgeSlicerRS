//! What a project's objects keep when they are imported into another:
//! their geometry only, or their settings too, made fit for it.

use std::path::Path;

use edge_engine::{LayerRange, MadeFit, Model, PaintKind, Saving, open};
use edge_mesh::{Mesh, primitives::cuboid, stl::to_binary};

/// A block with settings of its own, on its part and in a height range,
/// painted with the second filament and given the third, read from a file.
fn set(dir: &Path) -> Model {
    let path = dir.join("block.stl");
    let mesh = Mesh::from_triangle_soup(cuboid([0.0; 3], [10.0, 10.0, 8.0]));
    std::fs::write(&path, to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    let part = model.objects()[0].shape().part_ids()[0];
    let own = |key: &str, value: &str| (key.to_owned(), Some(value.to_owned()));
    model
        .set_object_settings(
            None,
            object,
            &[own("wall_loops", "5"), own("post_process", "/usr/bin/tidy")],
        )
        .unwrap();
    model
        .set_part_settings(None, object, part, &[own("sparse_infill_density", "40%")])
        .unwrap();
    let range = LayerRange {
        min_z: 2.0,
        max_z: 4.0,
        settings: [
            ("layer_height", "0.1"),
            ("extruder", "3"),
            ("print_host", "there"),
        ]
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .to_vec(),
    };
    model.set_height_ranges(None, object, vec![range]).unwrap();
    model.set_filament(None, object, 3).unwrap();
    model
        .set_paint(
            None,
            object,
            PaintKind::Color,
            &[(part, vec![(0, "8".into())])],
        )
        .unwrap();
    let project = dir.join("project.3mf");
    model.save(&project, &Saving::None, None).unwrap();
    Model::as_read(open(&project, None).unwrap())
}

/// The object's settings, its part's and its height ranges'.
fn settings(model: &Model) -> [Vec<(String, String)>; 3] {
    let object = &model.objects()[0];
    [
        object.settings(),
        object.shape().parts()[0]
            .kept
            .as_deref()
            .unwrap()
            .settings(),
        object
            .layer_ranges()
            .into_iter()
            .flat_map(|range| range.settings)
            .collect(),
    ]
}

#[test]
fn with_its_geometry_only_an_object_keeps_its_filaments_and_no_settings() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = set(dir.path());
    assert!(model.has_object_settings());
    model.leave_settings();
    assert!(!model.has_object_settings());
    assert_eq!(settings(&model), [vec![], vec![], vec![]]);
    let object = &model.objects()[0];
    assert_eq!(object.filament(), Some(3));
    assert!(object.shape().parts()[0].paint.is_some());
}

#[test]
fn with_its_settings_an_object_is_made_fit_for_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = set(dir.path());
    // There are filaments enough: only what may not come along goes.
    let mut enough = model.clone();
    let fit = MadeFit {
        removed: 2,
        missing: None,
    };
    assert_eq!(enough.fit_settings(3), fit);
    assert_eq!(enough.objects()[0].filament(), Some(3));
    assert_eq!(enough.fit_settings(3), MadeFit::default());
    // There is one: all of it prints in that.
    let fit = MadeFit {
        removed: 2,
        missing: Some(3),
    };
    assert_eq!(model.fit_settings(1), fit);
    let pair = |key: &str, value: &str| (key.to_owned(), value.to_owned());
    assert_eq!(
        settings(&model),
        [
            vec![pair("wall_loops", "5")],
            vec![pair("sparse_infill_density", "40%")],
            vec![pair("layer_height", "0.1"), pair("extruder", "1")],
        ]
    );
    let object = &model.objects()[0];
    assert_eq!(object.filament(), Some(1));
    let paint = object.shape().parts()[0].paint.as_ref().unwrap();
    assert!(paint.iter().all(|facet| facet.filament <= 1));
}
