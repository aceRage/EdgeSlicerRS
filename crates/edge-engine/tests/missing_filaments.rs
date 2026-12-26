//! What is given a filament the project does not have prints as the
//! reference prints it (PrintObject.cpp `region_config_from_model_volume`,
//! `object_config_from_model_object`; PrintApply.cpp, painted states) and
//! is listed: the same file as with the filament it goes to.

use std::path::Path;

use edge_3mf::{CustomGcode, CustomItem, CustomKind, CustomMode, LayerRange};
use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Bed, Chosen, FlushBasis, Model, Overrides, PaintKind, Unwatched};
use edge_mesh::{Mesh, primitives::cuboid};

const BED: Bed = Bed {
    min: [0.0, 0.0],
    max: [270.0, 270.0],
};

/// Two blocks, "left" of two parts one on the other and "right" of one, in
/// a project of two filaments.
fn blocks(dir: &Path) -> (Model, [u64; 2], [u64; 2]) {
    let open = |name: &str, boxes: &[([f32; 3], [f32; 3])]| {
        let path = dir.join(name);
        let soup = boxes.iter().flat_map(|(low, high)| cuboid(*low, *high));
        let mesh = Mesh::from_triangle_soup(soup);
        std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
        Model::open(&path).unwrap()
    };
    let mut model = open(
        "left.stl",
        &[
            ([100.0, 100.0, 0.0], [112.0, 112.0, 1.0]),
            ([100.0, 100.0, 1.0], [112.0, 112.0, 2.0]),
        ],
    );
    let whole = model.objects()[0].id();
    model.split_to_parts(None, whole).unwrap();
    let right = open("right.stl", &[([140.0, 100.0, 0.0], [152.0, 112.0, 2.0])]);
    model.import(Some(&BED), &right, None).unwrap();
    let ids: Vec<u64> = model.objects().iter().map(|object| object.id()).collect();
    model.rename(None, ids[0], "left").unwrap();
    model.rename(None, ids[1], "right").unwrap();
    model
        .add_filament(None, "#1943E0", &FlushBasis::default())
        .unwrap();
    assert_eq!(model.filament_count(), 2);
    let parts = model.objects()[0].shape().part_ids().to_vec();
    (model, [ids[0], ids[1]], [parts[0], parts[1]])
}

/// The file, and what was said of settling it.
fn sliced(model: &Model, set: &str) -> (String, Vec<String>) {
    let profiles =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/EdgeSlicer/resources/profiles");
    let vendor = Vendor::open(&profiles, "Snapmaker").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let filament = preset(Kind::Filament, "Snapmaker PLA SnapSpeed @U1");
    let chosen = Chosen {
        machine: Some(preset(Kind::Machine, "Snapmaker U1 (0.4 nozzle)")),
        process: Some(preset(
            Kind::Process,
            "0.20 Standard @Snapmaker U1 (0.4 nozzle)",
        )),
        filaments: vec![filament.clone(), filament],
    };
    let overrides = Overrides {
        settings: Settings::from_json(set).unwrap(),
        profiles: Some(profiles),
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).unwrap(), &chosen, &overrides).unwrap();
    let said = (job.remarks.iter())
        .filter(|remark| remark.contains("does not have"))
        .cloned()
        .collect();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    let text = sliced.gcode("2001-01-01 at 00:00:00").unwrap().text;
    (String::from_utf8(text).unwrap(), said)
}

/// The two are one file, and only the first has something said.
fn same(missing: &Model, had: &Model, notes: &[&str]) {
    let (text, said) = sliced(missing, "{}");
    let (plain, nothing) = sliced(had, "{}");
    assert_eq!(said, notes);
    assert_eq!(nothing, Vec::<String>::new());
    assert!(text == plain, "the files differ");
}

#[test]
fn an_object_goes_to_the_first_and_a_part_to_its_objects() {
    let dir = tempfile::tempdir().unwrap();
    let (model, [left, right], [_, top]) = blocks(dir.path());
    let with = |object: usize, part: Option<usize>| {
        let mut model = model.clone();
        model.set_filament(None, left, 2).unwrap();
        (model.set_part_filament(None, left, &[top], part)).unwrap();
        model.set_filament(None, right, object).unwrap();
        model
    };
    let missing = with(14, Some(3));
    same(
        &missing,
        &with(1, None),
        &[
            "a part of \"left\" is set to filament 3, which the project does not have (it has 2 filaments): it prints in its object's filament",
            "\"right\" is set to filament 14, which the project does not have (it has 2 filaments): it prints in filament 1",
        ],
    );
    // The list has two filaments and not 14, and what is listed as
    // printing is what prints.
    assert_eq!(missing.filament_count(), 2);
    assert_eq!(missing.filaments(), [1, 2]);
    assert_eq!(missing.filament_it_has(Some(14)), None);
    assert_eq!(missing.filament_it_has(Some(2)), Some(2));

    // An object given none prints in what the process names for a feature,
    // and one given filament 1 does not.
    let fill = r#"{"sparse_infill_filament": "2", "solid_infill_filament": "2"}"#;
    let alone = |filament: Option<usize>| {
        let mut model = model.clone();
        if let Some(filament) = filament {
            model.set_filament(None, right, filament).unwrap();
        }
        sliced(&model, fill).0
    };
    assert!(alone(Some(14)) == alone(None), "the files differ");
    assert!(alone(Some(14)) != alone(Some(1)));

    // Of an object that sets something for itself: by its name.
    let with = |part: Option<usize>| {
        let mut model = with(2, part);
        let own = [("wall_loops".to_owned(), Some("3".to_owned()))];
        model.set_object_settings(None, left, &own).unwrap();
        model
    };
    same(
        &with(Some(3)),
        &with(None),
        &[
            "the part \"left.stl_2\" of \"left\" is set to filament 3, which the project does not have (it has 2 filaments): it prints in its object's filament",
        ],
    );
}

#[test]
fn features_go_to_the_first_or_to_what_they_follow() {
    let dir = tempfile::tempdir().unwrap();
    let (model, [left, right], _) = blocks(dir.path());
    let with = |own: &[(&str, &str)], range: &str| {
        let mut model = model.clone();
        model.set_filament(None, left, 2).unwrap();
        let own: Vec<(String, Option<String>)> = (own.iter())
            .map(|(key, value)| ((*key).to_owned(), Some((*value).to_owned())))
            .collect();
        model.set_object_settings(None, left, &own).unwrap();
        let ranges = vec![LayerRange {
            min_z: 1.0,
            max_z: 2.0,
            settings: vec![
                ("layer_height".to_owned(), "0.2".to_owned()),
                ("extruder".to_owned(), range.to_owned()),
            ],
        }];
        model.set_height_ranges(None, right, ranges).unwrap();
        model
    };
    let missing = with(
        &[
            ("sparse_infill_filament", "5"),
            ("top_surface_filament", "9"),
        ],
        "7",
    );
    let had = with(
        &[
            ("sparse_infill_filament", "1"),
            ("top_surface_filament", "0"),
        ],
        "1",
    );
    same(
        &missing,
        &had,
        &[
            "sparse_infill_filament of \"left\" is filament 5, which the project does not have (it has 2 filaments): filament 1 is used",
            "top_surface_filament of \"left\" is filament 9, which the project does not have (it has 2 filaments): the surface prints in the outer wall's filament",
            "the height range 1 to 2 mm of \"right\" is set to filament 7, which the project does not have (it has 2 filaments): it prints in filament 1",
        ],
    );
    // The plate's own.
    let lines = |text: &str| -> Vec<String> {
        (text.lines().filter(|line| !line.starts_with("; ")))
            .map(str::to_owned)
            .collect()
    };
    let (missing, said) = sliced(
        &model,
        r#"{"wall_filament": "6", "outer_wall_filament": "8", "support_filament": "4", "ironing_filament": "4"}"#,
    );
    let (had, nothing) = sliced(
        &model,
        r#"{"wall_filament": "1", "outer_wall_filament": "0"}"#,
    );
    assert_eq!(
        said,
        [
            "wall_filament is filament 6, which the project does not have (it has 2 filaments): filament 1 is used",
            "outer_wall_filament is filament 8, which the project does not have (it has 2 filaments): the outer wall prints in the walls' filament",
        ]
    );
    assert_eq!(nothing, Vec::<String>::new());
    assert!(lines(&missing) == lines(&had), "the files differ");
    // What stands beside a part prints in its supports' without any.
    let fins = r#"{"support_filament": "4", "support_fins": "painted"}"#;
    assert_eq!(
        sliced(&model, fins).1,
        [
            "support_filament is filament 4, which the project does not have (it has 2 filaments): filament 1 is used"
        ]
    );
}

#[test]
fn what_is_painted_prints_as_if_it_were_not_and_a_change_is_to_the_first() {
    let dir = tempfile::tempdir().unwrap();
    let (model, [left, right], [bottom, _]) = blocks(dir.path());
    // Painted in filament 14 ("BC") and in 2 ("8").
    let painted = |codes: &[(u32, &str)]| {
        let mut model = model.clone();
        model.set_filament(None, left, 2).unwrap();
        let codes: Vec<(u32, String)> = codes
            .iter()
            .map(|(at, code)| (*at, (*code).to_owned()))
            .collect();
        model
            .set_paint(None, left, PaintKind::Color, &[(bottom, codes)])
            .unwrap();
        model
    };
    let note = "\"left\" is painted in filament 14, which the project does not have (it has 2 filaments): what is painted in it prints as if it were not painted";
    let missing = painted(&[(4, "BC"), (5, "BC")]);
    assert_eq!(missing.filaments(), [1, 2]);
    same(&missing, &painted(&[]), &[note]);
    same(
        &painted(&[(4, "BC"), (6, "4")]),
        &painted(&[(6, "4")]),
        &[note],
    );

    let changed = |extruder: i32| {
        let mut model = model.clone();
        for object in [left, right] {
            model.set_filament(None, object, 2).unwrap();
        }
        let info = CustomGcode {
            mode: Some(CustomMode::MultiAsSingle),
            items: vec![CustomItem {
                print_z: 1.0,
                kind: CustomKind::ToolChange,
                extruder,
                color: String::new(),
                extra: String::new(),
                gcode: String::new(),
            }],
        };
        model.set_custom_gcode(None, info).unwrap();
        model
    };
    same(
        &changed(5),
        &changed(1),
        &[
            "the filament change at 1 mm is to filament 5, which the project does not have (it has 2 filaments): filament 1 is taken for it",
        ],
    );
}

/// As the reference's list does when it changes (GUI_ObjectList.cpp
/// `update_filament_values_for_items`): what was set to a filament that is
/// not there does not take one that is added or moves up later.
#[test]
fn a_changed_list_forgets_what_named_a_filament_it_does_not_have() {
    let dir = tempfile::tempdir().unwrap();
    let (mut model, [left, right], [_, top]) = blocks(dir.path());
    model.set_filament(None, left, 2).unwrap();
    model
        .set_part_filament(None, left, &[top], Some(3))
        .unwrap();
    model.set_filament(None, right, 4).unwrap();
    model
        .add_filament(None, "#00FF00", &FlushBasis::default())
        .unwrap();
    let objects = model.objects();
    let parts: Vec<usize> = (objects[0].shape().parts().iter())
        .map(|part| part.filament)
        .collect();
    assert_eq!(parts, [2, 2]);
    assert_eq!(objects[1].filament(), None);
    assert_eq!(model.filaments(), [1, 2]);
}
