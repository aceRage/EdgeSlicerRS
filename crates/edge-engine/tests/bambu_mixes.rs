//! Projects of Bambu Studio with mixed filaments, which it has among the loaded
//! ones (`edge_engine`'s `bambu_mixes`). What each becomes is what the
//! reference makes of it (MixedSublayer.cpp `convert_bambu_mixed_slots`).

use std::io::Write;
use std::path::PathBuf;

use edge_engine::{Model, Saving};

const MODEL: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02"><resources>
<object id="1" type="model"><mesh><vertices><vertex x="0" y="0" z="0"/><vertex x="9" y="0" z="0"/><vertex x="0" y="9" z="0"/><vertex x="0" y="0" z="9"/></vertices>
<triangles><triangle v1="0" v2="2" v3="1" paint_color="1C"/><triangle v1="0" v2="1" v3="3" paint_color="0C"/><triangle v1="1" v2="2" v3="3"/><triangle v1="2" v2="0" v3="3"/></triangles></mesh></object>
<object id="2" type="model"><components><component objectid="1"/><component objectid="1" transform="1 0 0 0 1 0 0 0 1 20 0 0"/></components></object>
</resources><build><item objectid="2"/></build></model>"#;

/// A project of four filaments, the second and the third mixed ones, with one
/// object in the fourth, of two parts painted in the fourth and the third,
/// the first of them in the third (a lone part would go by its object).
fn project(dir: &tempfile::TempDir, mixes: &str) -> PathBuf {
    with_slots(dir, &["0", "1", "1", "0"], mixes)
}

/// The same with these slots, the fifth like the fourth.
fn with_slots(dir: &tempfile::TempDir, slots: &[&str], mixes: &str) -> PathBuf {
    let fifth = |entry: &str| {
        if slots.len() > 4 {
            entry.to_owned()
        } else {
            String::new()
        }
    };
    let (colour, kind) = (fifth(r##", "#555555""##), fifth(r#", "PETG""#));
    let slots = slots.join(r#"", ""#);
    let path = dir.path().join("mixes.3mf");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let settings = format!(
        r##"{{ "filament_colour": ["#111111", "#000000", "#000000", "#444444"{colour}],
        "filament_type": ["PLA", "PLA", "PLA", "PETG"{kind}], "wall_filament": "4", "support_filament": "2",
        "flush_volumes_matrix": ["0","2","3","4", "5","0","7","8", "9","10","0","12", "13","14","15","0"],
        "flush_volumes_vector": ["1","2","3","4","5","6","7","8"],
        "filament_is_mixed": ["{slots}"], {mixes} }}"##
    );
    let config = r#"<?xml version="1.0" encoding="UTF-8"?><config><object id="2"><metadata key="name" value="it"/>
        <metadata key="extruder" value="4"/><metadata key="sparse_infill_filament" value="4"/>
        <part id="1" subtype="normal_part"><metadata key="extruder" value="3"/></part></object>
        <plate><metadata key="plater_id" value="1"/><metadata key="filament_maps" value="1 1 2 2"/>
        <metadata key="first_layer_print_sequence" value="4 3 2 1"/>
        <model_instance><metadata key="object_id" value="2"/><metadata key="instance_id" value="0"/></model_instance></plate></config>"#;
    for (name, text) in [
        ("3D/3dmodel.model", MODEL),
        ("Metadata/project_settings.config", &settings),
        ("Metadata/model_settings.config", config),
    ] {
        let how = zip::write::SimpleFileOptions::default();
        zip.start_file(name, how).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    path
}

#[test]
fn mixed_slots_become_mixed_filaments() {
    let dir = tempfile::tempdir().unwrap();
    let mixes = r#""filament_mixed_components": ["", "1,4", "4,1", ""],
        "filament_mixed_sublayer_ratios": ["", "0.7,0.3", "0.5,0.5", ""],
        "filament_mixed_gradient": ["0", "0", "1", "0"],
        "filament_mixed_gradient_range": ["", "", "0.9,0.1", ""],
        "filament_mixed_gradient_curve": ["", "", "", ""],
        "filament_mixed_gradient_per_part": ["0", "0", "1", "0"]"#;
    let model = Model::open(&project(&dir, mixes)).unwrap();
    // Filaments 1 and 4 are loaded, as 1 and 2; the slots 2 and 3 are the
    // mixed filaments 3 and 4.
    assert_eq!(model.filament_colours(), ["#111111", "#444444"]);
    let mixed = model.mixed();
    let rows: Vec<_> = (mixed.numbered())
        .map(|(number, row)| (number, row.a, row.b, row.mix_b, row.gradient, row.each_part))
        .collect();
    assert_eq!(
        rows,
        [(3, 1, 2, 30, false, false), (4, 2, 1, 50, true, true)]
    );
    let fading = mixed.row(4).unwrap();
    assert_eq!((fading.start, fading.end), (0.9, 0.1));

    let own = model.settings().unwrap();
    let list = |key: &str| own.texts(key).unwrap().join(" ");
    assert_eq!(list("filament_type"), "PLA PETG");
    assert_eq!(list("flush_volumes_matrix"), "0 4 13 0");
    assert_eq!(list("flush_volumes_vector"), "1 2 7 8");
    assert_eq!(
        (list("wall_filament"), list("support_filament")),
        ("2".into(), "3".into())
    );
    assert!(own.texts("filament_is_mixed").is_none());

    let object = &model.objects()[0];
    assert_eq!(object.filament(), Some(2));
    let part = &object.shape().parts()[0];
    assert_eq!((part.own_filament, part.filament), (Some(4), 4));
    let painted: Vec<u8> = (part.paint.iter().flat_map(|paint| paint.iter()))
        .map(|facet| facet.filament)
        .collect();
    assert_eq!(painted, [2, 4, 0, 0]);
    let settings = object.settings();
    assert!(
        settings.contains(&("sparse_infill_filament".into(), "2".into())),
        "{settings:?}"
    );
    assert_eq!(model.plates()[0].settings().first_layer_sequence, [2, 1]);
    // Saved, it is a project of two filaments as any other.
    let path = dir.path().join("saved.3mf");
    model.save(&path, &Saving::Own, None).unwrap();
    let saved = edge_3mf::Project::open(&path).unwrap();
    let kept = saved.plates[0].kept.as_ref().unwrap();
    assert_eq!(kept.value("filament_maps"), Some("1 2"));
    assert_eq!(kept.value("first_layer_print_sequence"), Some("2 1"));
    let again = Model::open(&path).unwrap();
    assert_eq!(again.mixed().rows(), model.mixed().rows());
}

#[test]
fn a_curve_and_several_filaments_are_taken_in() {
    let dir = tempfile::tempdir().unwrap();
    let curved = |curve: &str| {
        let mixes = format!(
            r#""filament_mixed_components": ["", "1,4", "1,4", ""], "filament_mixed_gradient": ["0", "1", "0", "0"],
            "filament_mixed_gradient_curve": ["", "{curve}", "", ""]"#
        );
        Model::open(&project(&dir, &mixes)).map(|model| model.mixed().row(3).unwrap().text())
    };
    let row = curved("0,0.9|0.5,0.2|1,0.6").unwrap();
    assert!(
        row.contains("r1/0.9000/0.6000,rc0:0.9_0.5:0.2_1:0.6"),
        "{row}"
    );
    // A straight one is only its ends, and one nearly level is no gradient.
    let row = curved("0,0.9|0.5,0.5|1,0.1").unwrap();
    assert!(
        row.contains("r1/0.9000/0.1000") && !row.contains("rc"),
        "{row}"
    );
    assert!(!curved("0,0.5|1,0.52").unwrap().contains("r1"));
    let error = curved("0,0.9|x").unwrap_err().to_string();
    assert!(
        error.contains("filament 2 is one that Bambu Studio mixes"),
        "{error}"
    );
}

#[test]
fn a_mix_of_three_has_all_three() {
    let dir = tempfile::tempdir().unwrap();
    let mixes = r#""filament_mixed_components": ["", "1,4", "1,4,5", "", ""],
        "filament_mixed_sublayer_ratios": ["", "", "0.5,0.3,0.2", "", ""]"#;
    let path = with_slots(&dir, &["0", "1", "1", "0", "0"], mixes);
    let mixed = Model::open(&path).unwrap().mixed();
    // Slots 1, 4 and 5 are loaded.
    let row = mixed.row(5).unwrap();
    assert_eq!(
        (row.ids.clone(), row.weights.clone()),
        (vec![1, 2, 3], vec![50, 30, 20])
    );
    assert_eq!(mixed.made_of(5), [1, 2, 3]);
    assert_eq!(mixed.made_of(4), [1, 2]);
}

#[test]
fn a_mix_that_cannot_be_read_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    // Of a slot that is a mix itself, of one filament, of one not there.
    for made in ["1,3", "1,1", "1", "", "1,9"] {
        let mixes = format!(r#""filament_mixed_components": ["", "{made}", "1,4", ""]"#);
        let error = Model::open(&project(&dir, &mixes)).unwrap_err().to_string();
        assert!(error.contains("what it is made of"), "{made}: {error}");
    }
}
