//! Opening a model to slice it as the reference's command line does: a
//! model without plates of the reference's kind is arranged on the bed
//! first, a project of its kind is left where it stands.

use std::path::{Path, PathBuf};

use edge_config::Settings;
use edge_engine::{Arrange, Bed, Chosen, Model, Overrides, Saving, open_to_slice};
use edge_mesh::{Mesh, primitives::cuboid};

fn reference(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(path)
}

/// A box of `size` mm with a corner at `at`, as an STL file in `dir`.
fn block(dir: &Path, name: &str, at: [f32; 3], size: [f32; 3]) -> PathBuf {
    let high = [at[0] + size[0], at[1] + size[1], at[2] + size[2]];
    let mesh = Mesh::from_triangle_soup(cuboid(at, high));
    let path = dir.join(name);
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    path
}

/// A printer of a 200 by 200 mm bed, `structure` its frame ("i3" turns
/// what is arranged to run along Y).
fn printer(structure: &str) -> Chosen {
    printer_at(structure, "0.5x0.5")
}

/// [`printer`], with `best` its preferred spot for objects
/// (`best_object_pos`).
fn printer_at(structure: &str, best: &str) -> Chosen {
    let settings = Settings::from_json(&format!(
        r#"{{"machine_start_gcode": "G28", "printable_area": ["0x0", "200x0", "200x200", "0x200"],
            "nozzle_diameter": ["0.4"], "printable_height": "200", "printer_structure": "{structure}",
            "skirt_loops": "0", "brim_type": "no_brim", "best_object_pos": "{best}"}}"#
    ))
    .unwrap();
    Chosen {
        machine: Some(("printer".into(), settings)),
        ..Chosen::default()
    }
}

fn extent(bounds: ([f32; 3], [f32; 3])) -> [f64; 4] {
    let (low, high) = bounds;
    [low[0], low[1], high[0], high[1]].map(f64::from)
}

fn near(a: [f64; 4], b: [f64; 4]) -> bool {
    a.iter().zip(&b).all(|(a, b)| (a - b).abs() < 1e-3)
}

#[test]
fn a_bare_model_is_arranged_in_the_middle_of_the_bed() {
    let dir = tempfile::tempdir().unwrap();
    let stl = block(dir.path(), "box.stl", [10.0, 20.0, 0.0], [25.0, 20.0, 15.0]);
    let chosen = printer("corexy");
    let opened = open_to_slice(&stl, None, Arrange::Auto, &chosen, &Overrides::default()).unwrap();
    assert!(opened.arranged.is_some());
    assert_eq!(opened.plate, Some((1, 1)));
    assert!(opened.loaded.placed);
    let at = extent(opened.loaded.bounds);
    assert!(near(at, [87.5, 90.0, 112.5, 110.0]), "{at:?}");

    // An i3 has it turned to run along Y, as the reference's command
    // line turns it (`align_to_y_axis` from `printer_structure`).
    let chosen = printer("i3");
    let opened = open_to_slice(&stl, None, Arrange::Auto, &chosen, &Overrides::default()).unwrap();
    let at = extent(opened.loaded.bounds);
    assert!(near(at, [90.0, 87.5, 110.0, 112.5]), "{at:?}");

    // Arranged, it has plates, and only those.
    let refused = open_to_slice(&stl, Some(2), Arrange::Auto, &chosen, &Overrides::default())
        .err()
        .unwrap()
        .to_string();
    assert!(refused.contains("no plate 2"), "{refused}");
}

#[test]
fn a_model_goes_where_the_printer_would_rather_have_it() {
    // The A1 mini's 0.7x0.5: the reference's application puts the pile
    // there (ArrangeJob.cpp `init_arrange_params`); its command line
    // never sets `align_center` and centres it, which is not followed.
    let dir = tempfile::tempdir().unwrap();
    let stl = block(dir.path(), "box.stl", [10.0, 20.0, 0.0], [20.0, 20.0, 15.0]);
    for best in ["0.7x0.5", "0.7,0.5"] {
        let chosen = printer_at("corexy", best);
        let opened =
            open_to_slice(&stl, None, Arrange::Auto, &chosen, &Overrides::default()).unwrap();
        // Its middle at 0.7 of the bed shrunk by 1 mm each side: 1 + 0.7 × 198.
        let at = extent(opened.loaded.bounds);
        assert!(near(at, [129.6, 90.0, 149.6, 110.0]), "{best}: {at:?}");
    }
}

#[test]
fn arranging_off_leaves_a_model_as_the_file_has_it() {
    let dir = tempfile::tempdir().unwrap();
    let stl = block(dir.path(), "box.stl", [10.0, 20.0, 0.0], [25.0, 20.0, 15.0]);
    let chosen = printer("corexy");
    let opened = open_to_slice(&stl, None, Arrange::Off, &chosen, &Overrides::default()).unwrap();
    assert!(opened.arranged.is_none());
    assert!(!opened.loaded.placed);
    assert!(near(extent(opened.loaded.bounds), [10.0, 20.0, 35.0, 40.0]));
    // With no printer there is no bed to arrange on.
    let opened = open_to_slice(
        &stl,
        None,
        Arrange::Auto,
        &Chosen::default(),
        &Overrides::default(),
    )
    .unwrap();
    assert!(opened.arranged.is_none());
}

#[test]
fn a_plain_project_is_arranged_and_its_objects_numbered_in_the_order_placed() {
    let dir = tempfile::tempdir().unwrap();
    let bed = Bed {
        min: [0.0, 0.0],
        max: [200.0, 200.0],
    };
    let small = Model::open(&block(dir.path(), "a.stl", [0.0; 3], [20.0, 20.0, 20.0])).unwrap();
    let large = Model::open(&block(dir.path(), "b.stl", [0.0; 3], [40.0, 30.0, 10.0])).unwrap();
    let mut model = Model::new();
    model.import(Some(&bed), &small, None).unwrap();
    model.import(Some(&bed), &large, None).unwrap();
    // Written without printer settings: not a project of the
    // reference's kind, whoever wrote it.
    let file = dir.path().join("two.3mf");
    model.save(&file, &Saving::None, Some(&bed)).unwrap();

    let chosen = printer("corexy");
    let opened = open_to_slice(&file, None, Arrange::Auto, &chosen, &Overrides::default()).unwrap();
    assert!(opened.arranged.is_some());
    let labels: Vec<(usize, &str)> = (opened.loaded.labels.iter())
        .map(|label| (label.object, label.name.as_str()))
        .collect();
    // The larger is placed first, and so numbered first.
    assert_eq!(labels, [(0, "b.stl"), (1, "a.stl")]);
    let objects = &opened.loaded.objects;
    let boxes: Vec<[f64; 4]> = objects
        .iter()
        .map(|mesh| extent(mesh.bounds().unwrap()))
        .collect();
    let [a, b] = [boxes[0], boxes[1]];
    let apart = a[2] <= b[0] || b[2] <= a[0] || a[3] <= b[1] || b[3] <= a[1];
    assert!(apart, "{boxes:?}");
    // The pile is in the middle of the bed.
    let pile = [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ];
    assert!(((pile[0] + pile[2]) / 2.0 - 100.0).abs() < 1e-3, "{pile:?}");
    assert!(((pile[1] + pile[3]) / 2.0 - 100.0).abs() < 1e-3, "{pile:?}");

    // The same every time.
    let again = open_to_slice(&file, None, Arrange::Auto, &chosen, &Overrides::default()).unwrap();
    assert_eq!(again.loaded.bounds, opened.loaded.bounds);
}

#[test]
fn a_project_of_the_references_kind_stands_where_it_is() {
    let file = reference("tests/data/support_corpus/onepart_group.3mf");
    let as_read = edge_engine::open(&file, None).unwrap().place().unwrap();
    let opened = open_to_slice(
        &file,
        None,
        Arrange::Auto,
        &Chosen::default(),
        &Overrides::default(),
    )
    .unwrap();
    assert!(opened.arranged.is_none());
    assert_eq!(opened.loaded.bounds, as_read.bounds);
}

/// A project of the reference's kind in `dir`: a printer of a 200 by 200 mm
/// bed and `more` settings, with boxes of the sizes given at the places
/// given, each on the plate and in the filament given.
fn project(dir: &Path, more: &str, boxes: &[([f64; 2], [f32; 3], usize, usize)]) -> PathBuf {
    let bed = Bed {
        min: [0.0, 0.0],
        max: [200.0, 200.0],
    };
    let settings = Settings::from_json(&format!(
        r##"{{"machine_start_gcode": "G28", "printable_area": ["0x0", "200x0", "200x200", "0x200"],
            "printer_settings_id": "printer", "nozzle_diameter": ["0.4", "0.4"],
            "single_extruder_multi_material": "0", "printable_height": "200",
            "filament_type": ["PLA", "PLA"], "filament_colour": ["#FF0000", "#00FF00"],
            "filament_settings_id": ["a", "b"],
            "extruder_clearance_radius": "30", "extruder_clearance_height_to_rod": "25",
            "extruder_clearance_height_to_lid": "120", "layer_height": "0.2",
            "initial_layer_print_height": "0.2", "prime_tower_width": "30",
            "prime_volume": "45", "prime_tower_brim_width": "3",
            "skirt_loops": "0", "brim_type": "no_brim"{more}}}"##
    ))
    .unwrap();
    let mut model = Model::new();
    for (k, (at, size, plate, filament)) in boxes.iter().enumerate() {
        let half = [size[0] / 2.0, size[1] / 2.0];
        let file = block(dir, &format!("b{k}.stl"), [-half[0], -half[1], 0.0], *size);
        let one = Model::open(&file).unwrap();
        let copy = model.import(Some(&bed), &one, None).unwrap()[0];
        while model.plates().len() <= *plate {
            model.add_plate(Some(&bed)).unwrap();
        }
        // Plates stand two to a row, a fifth of the bed apart.
        let place = [at[0] + 240.0 * *plate as f64, at[1], 0.0];
        model
            .set_transforms(
                Some(&bed),
                &[(copy, edge_mesh::Transform::translation(place))],
            )
            .unwrap();
        let object = model.objects().last().unwrap().id();
        model.set_filament(Some(&bed), object, *filament).unwrap();
    }
    let file = dir.join("project.3mf");
    let saving = Saving::Settings {
        settings,
        presets: false,
    };
    model.save(&file, &saving, Some(&bed)).unwrap();
    file
}

/// The box round each object on the plate as it is sliced.
fn places(opened: &edge_engine::ToSlice) -> Vec<[f64; 4]> {
    (opened.loaded.objects.iter())
        .map(|mesh| extent(mesh.bounds().unwrap()))
        .collect()
}

fn slice_of(file: &Path, plate: u32, arrange: Arrange, chosen: &Chosen) -> edge_engine::ToSlice {
    open_to_slice(file, Some(plate), arrange, chosen, &Overrides::default()).unwrap()
}

#[test]
fn told_to_a_projects_plate_is_arranged_alone() {
    let dir = tempfile::tempdir().unwrap();
    let boxes = [
        ([20.0, 20.0], [20.0, 20.0, 10.0], 0, 1),
        ([30.0, 30.0], [20.0, 20.0, 10.0], 1, 1),
        ([170.0, 160.0], [30.0, 20.0, 10.0], 1, 1),
    ];
    let file = project(dir.path(), "", &boxes);
    let chosen = Chosen::default();
    let opened = slice_of(&file, 2, Arrange::On, &chosen);
    assert!(opened.arranged.as_ref().unwrap().plate_alone);
    assert_eq!(opened.plate, Some((2, 2)));
    let at = places(&opened);
    assert_eq!(at.len(), 2);
    // Side by side round the middle of the bed.
    let all = extent(opened.loaded.bounds);
    assert!((all[0] + all[2] - 200.0).abs() < 0.01, "{all:?}");
    assert!((all[1] + all[3] - 200.0).abs() < 0.01, "{all:?}");
    assert!(all[2] - all[0] < 55.0 && all[3] - all[1] < 45.0, "{all:?}");
    // The other plate is left as it was.
    let model = opened.model.unwrap();
    let first = model.place(Some(1)).unwrap();
    assert!(near(extent(first.bounds), [10.0, 10.0, 30.0, 30.0]));
}

#[test]
fn the_tower_of_a_plate_arranged_stays_and_is_kept_clear() {
    let dir = tempfile::tempdir().unwrap();
    let tower = r#", "enable_prime_tower": "1", "wipe_tower_x": ["85"], "wipe_tower_y": ["190"]"#;
    let boxes = [
        ([30.0, 30.0], [60.0, 60.0, 10.0], 0, 1),
        ([170.0, 60.0], [60.0, 60.0, 10.0], 0, 2),
        ([60.0, 170.0], [60.0, 60.0, 10.0], 0, 1),
    ];
    let file = project(dir.path(), tower, &boxes);
    let opened = slice_of(&file, 1, Arrange::On, &Chosen::default());
    let settings = opened.loaded.settings.clone().unwrap();
    let stands = |key: &str| settings.floats(key).unwrap().unwrap()[0].unwrap();
    let (x, y) = (stands("wipe_tower_x"), stands("wipe_tower_y"));
    // In from the back edge by its 20 mm, its brim and 15 mm more.
    assert_eq!(x, 85.0);
    assert!((161.0..163.0).contains(&y), "{y}");
    for [left, front, right, back] in places(&opened) {
        assert!(left >= 1.0 && front >= 1.0 && right <= 199.0 && back <= 199.0);
        let clear = right < x - 3.0 || left > x + 33.0 || back < y - 3.0 || front > y + 23.0;
        assert!(clear, "{left} {front} {right} {back}");
    }
    // With the tower off its ground is not kept.
    let off = tower.replace(
        r#""enable_prime_tower": "1""#,
        r#""enable_prime_tower": "0""#,
    );
    let file = project(dir.path(), &off, &boxes);
    let opened = slice_of(&file, 1, Arrange::On, &Chosen::default());
    let settings = opened.loaded.settings.unwrap();
    assert_eq!(
        settings.floats("wipe_tower_y").unwrap().unwrap()[0],
        Some(190.0)
    );
}

#[test]
fn a_plate_with_more_than_it_holds_is_not_arranged() {
    let dir = tempfile::tempdir().unwrap();
    let boxes = [([60.0, 60.0], [110.0, 110.0, 10.0], 0, 1); 2];
    let file = project(dir.path(), "", &boxes);
    let refused = open_to_slice(
        &file,
        None,
        Arrange::On,
        &Chosen::default(),
        &Overrides::default(),
    )
    .err()
    .unwrap()
    .to_string();
    assert!(
        refused.starts_with("An error occurred when auto-arranging object(s)."),
        "{refused}"
    );
}

#[test]
fn a_plate_by_object_is_arranged_again_for_a_wider_head() {
    let dir = tempfile::tempdir().unwrap();
    let boxes = [
        ([70.0, 100.0], [20.0, 20.0, 10.0], 0, 1),
        ([125.0, 100.0], [20.0, 20.0, 10.0], 0, 1),
    ];
    let head = |radius: &str| {
        let settings = Settings::from_json(&format!(
            r#"{{"machine_start_gcode": "G28",
                "printable_area": ["0x0", "200x0", "200x200", "0x200"],
                "nozzle_diameter": ["0.4", "0.4"], "printable_height": "200",
                "extruder_clearance_radius": "{radius}",
                "extruder_clearance_height_to_rod": "25",
                "extruder_clearance_height_to_lid": "120"}}"#
        ))
        .unwrap();
        Chosen {
            machine: Some(("printer".into(), settings)),
            ..Chosen::default()
        }
    };
    let by_object = r#", "print_sequence": "by object""#;
    let gap = |opened: &edge_engine::ToSlice| {
        let at = places(opened);
        let (a, b) = (at[0], at[1]);
        (b[0] - a[2])
            .max(a[0] - b[2])
            .max(b[1] - a[3])
            .max(a[1] - b[3])
    };
    let file = project(dir.path(), by_object, &boxes);
    let same = slice_of(&file, 1, Arrange::Auto, &head("30"));
    assert!(same.arranged.is_none());
    assert!((gap(&same) - 35.0).abs() < 1e-3);
    let wider = slice_of(&file, 1, Arrange::Auto, &head("60"));
    assert!(wider.arranged.is_some());
    assert!(gap(&wider) >= 60.0, "{}", gap(&wider));
    assert!(
        slice_of(&file, 1, Arrange::Off, &head("60"))
            .arranged
            .is_none()
    );
    // By layer the head needs no room.
    let file = project(dir.path(), "", &boxes);
    assert!(
        slice_of(&file, 1, Arrange::Auto, &head("60"))
            .arranged
            .is_none()
    );
}

#[test]
fn the_option_reads_as_the_references_does() {
    assert_eq!(Arrange::from_option(0), Arrange::Off);
    assert_eq!(Arrange::from_option(1), Arrange::On);
    assert_eq!(Arrange::from_option(2), Arrange::Auto);
    assert_eq!(Arrange::from_option(-1), Arrange::Auto);
}
