//! The Bambu form of a project file: what changes and what does not.

use std::{io::Read, path::PathBuf};

use super::*;
use crate::{Project, Save};

fn reference() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../reference/EdgeSlicer")
}

fn entries(path: &Path) -> Vec<(String, Vec<u8>)> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    (0..archive.len())
        .map(|at| {
            let mut entry = archive.by_index(at).unwrap();
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).unwrap();
            (entry.name().unwrap().into_owned(), bytes)
        })
        .collect()
}

fn text<'a>(all: &'a [(String, Vec<u8>)], name: &str) -> &'a str {
    let (_, bytes) = all
        .iter()
        .find(|(entry, _)| entry == name)
        .unwrap_or_else(|| panic!("no {name}"));
    std::str::from_utf8(bytes).unwrap()
}

fn own_save(project: &Project) -> Save<'_> {
    let settings = project
        .kept
        .as_ref()
        .and_then(|kept| kept.settings_text())
        .map(|text| crate::own_settings_text(text).unwrap());
    let filaments = project
        .settings
        .as_ref()
        .and_then(|settings| settings.texts("filament_colour").map(<[String]>::len))
        .unwrap_or(1);
    Save {
        project,
        settings,
        presets: true,
        inside: None,
        filaments,
        pricing: None,
    }
}

#[test]
fn the_bambu_form_carries_the_converted_settings_under_bambus_tag() {
    let project = Project::open(reference().join("tests/mcbrim_test.3mf")).unwrap();
    // Something of each kind to convert: a renamed key, an enum, one of
    // ours alone, an object's and a part's own, a height range's, a
    // plate's bed type, this app's own metadata.
    let mut project = project.clone();
    {
        let object = &mut project.objects[0];
        let mut own = object.kept.as_deref().cloned().unwrap();
        own.entries.push(Entry::Meta {
            key: "sparse_infill_pattern".into(),
            value: "rectilinear".into(),
        });
        own.entries.push(Entry::Meta {
            key: "layerling_design".into(),
            value: "abc".into(),
        });
        own.entries.push(Entry::Meta {
            key: "make_overhang_printable".into(),
            value: "1".into(),
        });
        own = own.with_height_ranges(&[kept::LayerRange {
            min_z: 1.0,
            max_z: 2.0,
            settings: vec![
                ("only_one_wall_top".into(), "1".into()),
                ("wall_loops".into(), "4".into()),
            ],
        }]);
        object.kept = Some(Arc::new(own));
        let part = &mut object.parts[0];
        let mut own = part.kept.as_deref().cloned().unwrap();
        own.entries.insert(
            0,
            Entry::Meta {
                key: "infill_anchor".into(),
                value: "2".into(),
            },
        );
        own.entries.push(Entry::Meta {
            key: "cad_body_file".into(),
            value: "Metadata/cad_bodies/body_1.bin".into(),
        });
        part.kept = Some(Arc::new(own));
        let plate = &mut project.plates[0];
        let mut own = plate
            .kept
            .as_deref()
            .cloned()
            .unwrap_or_else(|| kept::PlateKept {
                id: plate.id,
                entries: Vec::new(),
                pictures: Default::default(),
            });
        own.entries.retain(|entry| entry.key() != Some("bed_type"));
        own.entries.push(Entry::Meta {
            key: "bed_type".into(),
            value: "Textured Cool Plate".into(),
        });
        own.entries.push(Entry::Meta {
            key: "edgeslicer_print_history".into(),
            value: "x".into(),
        });
        plate.kept = Some(Arc::new(own));
    }
    let save = own_save(&project);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bambu.3mf");
    let (written, report) = write_bambu(&save, &path, Layout::Project).unwrap();
    let all = entries(&path);
    assert_eq!(
        written.entries,
        all.iter().map(|(name, _)| name.clone()).collect::<Vec<_>>()
    );
    // Bambu's tag, and its line in the settings and the slice information.
    let model = text(&all, "3D/3dmodel.model");
    assert!(
        model.contains(r#"<metadata name="Application">BambuStudio-02.09.00.00</metadata>"#),
        "{model}"
    );
    assert!(
        text(&all, "Metadata/slice_info.config")
            .contains(r#"key="X-BBL-Client-Version" value="02.09.00.00""#)
    );
    let settings: serde_json::Value =
        serde_json::from_str(text(&all, "Metadata/project_settings.config")).unwrap();
    assert_eq!(settings["version"], "02.09.00.00");
    assert_eq!(settings["name"], "project_settings");
    assert_eq!(settings["from"], "project");
    assert!(settings.get("print_compatible_printers").is_some());
    assert_eq!(settings["filament_self_index"].as_array().unwrap().len(), 7);
    // The object's, the part's and the range's own, converted.
    let model_settings = text(&all, "Metadata/model_settings.config");
    assert!(
        model_settings.contains(r#"<metadata key="sparse_infill_pattern" value="zig-zag"/>"#),
        "{model_settings}"
    );
    assert!(model_settings.contains(r#"<metadata key="sparse_infill_anchor" value="2"/>"#));
    assert!(!model_settings.contains("make_overhang_printable"));
    assert!(!model_settings.contains("layerling_design"));
    assert!(!model_settings.contains("cad_body_file"));
    assert!(!model_settings.contains("edgeslicer_print_history"));
    // A plate type Bambu has not: left out.
    assert!(!model_settings.contains("Textured Cool Plate"));
    let ranges = text(&all, "Metadata/layer_config_ranges.xml");
    assert!(
        ranges.contains(r#"<option opt_key="top_one_wall_type">all top</option>"#),
        "{ranges}"
    );
    assert!(ranges.contains(r#"<option opt_key="wall_loops">4</option>"#));
    assert!(report.dropped.contains("make_overhang_printable"));
    assert_eq!(report.renamed["infill_anchor"], "sparse_infill_anchor");
    assert_eq!(report.renamed["only_one_wall_top"], "top_one_wall_type");

    // The project's own form is what it always was.
    let own = dir.path().join("own.3mf");
    crate::write(&save, &own).unwrap();
    let all = entries(&own);
    assert!(
        text(&all, "3D/3dmodel.model")
            .contains(r#"<metadata name="Application">EdgeSlicer-2.4.9.15</metadata>"#)
    );
    let model_settings = text(&all, "Metadata/model_settings.config");
    assert!(
        model_settings.contains("layerling_design")
            && model_settings.contains("make_overhang_printable")
    );
    assert!(text(&all, "Metadata/slice_info.config").contains(r#"value="02.04.09.15""#));
}

#[test]
fn presets_inside_are_converted_and_named_for_bambu() {
    let project =
        Project::open(reference().join("tests/data/support_corpus/twopart_groups.3mf")).unwrap();
    let presets = vec![
        InsidePreset {
            kind: edge_config::Kind::Process,
            name: "Project process".into(),
            inherits: Some("0.20mm Standard @BBL A1M".into()),
            version: Some("2.4.9.0".into()),
            own: Settings::from_json(r#"{"wall_loops": "5", "sparse_infill_pattern": "rectilinear", "make_overhang_printable": "1"}"#).unwrap(),
        },
        InsidePreset {
            kind: edge_config::Kind::Filament,
            name: "Project PLA".into(),
            inherits: None,
            version: None,
            own: Settings::from_json(r#"{"nozzle_temperature": ["231"]}"#).unwrap(),
        },
    ];
    let mut save = own_save(&project);
    save.inside = Some(&presets);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bambu.3mf");
    let (_, report) = write_bambu(&save, &path, Layout::Project).unwrap();
    let all = entries(&path);
    let process: serde_json::Value =
        serde_json::from_str(text(&all, "Metadata/process_settings_1.config")).unwrap();
    assert_eq!(process["name"], "Project process");
    assert_eq!(process["from"], "project");
    assert_eq!(process["version"], "02.09.00.00");
    assert_eq!(process["inherits"], "0.20mm Standard @BBL A1M");
    assert_eq!(process["print_settings_id"], "Project process");
    assert_eq!(process["sparse_infill_pattern"], "zig-zag");
    assert!(process.get("make_overhang_printable").is_none());
    let filament: serde_json::Value =
        serde_json::from_str(text(&all, "Metadata/filament_settings_1.config")).unwrap();
    assert_eq!(
        filament["filament_settings_id"],
        serde_json::json!(["Project PLA"])
    );
    assert_eq!(filament["nozzle_temperature"], serde_json::json!(["231"]));
    assert_eq!(filament["filament_self_index"], serde_json::json!(["1"]));
    assert!(
        report
            .notes
            .iter()
            .any(|note| note.starts_with("preset Project process: "))
    );
}

#[test]
fn this_apps_own_entries_are_left_out() {
    assert!(left_out("Metadata/cad_bodies/body_1.bin"));
    assert!(left_out("Metadata/edgeslicer_height_patterns.json"));
    assert!(left_out("Metadata/edgeslicer_image_objects.json"));
    assert!(left_out("Metadata/showcase/scenes.json"));
    assert!(!left_out("Metadata/cut_information.xml"));
}

/// A small project as Bambu Studio writes one: a box with settings in its
/// own names on the project, the object, the part and a height range.
fn bambu_project(path: &Path) {
    use std::io::Write;
    let corners = |z: u32| {
        format!(
            r#"<vertex x="0" y="0" z="{z}"/><vertex x="10" y="0" z="{z}"/><vertex x="10" y="10" z="{z}"/><vertex x="0" y="10" z="{z}"/>"#
        )
    };
    let triangles: String = [
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [1, 2, 6],
        [1, 6, 5],
        [2, 3, 7],
        [2, 7, 6],
        [3, 0, 4],
        [3, 4, 7],
    ]
    .map(|[a, b, c]| format!(r#"<triangle v1="{a}" v2="{b}" v3="{c}"/>"#))
    .concat();
    let model = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">
<metadata name="Application">BambuStudio-02.09.00.00</metadata>
<resources><object id="1" type="model"><mesh><vertices>{}{}</vertices><triangles>{triangles}</triangles></mesh></object>
<object id="2" type="model"><components><component objectid="1"/></components></object></resources>
<build><item objectid="2" transform="1 0 0 0 1 0 0 0 1 100 100 0"/></build></model>"#,
        corners(0),
        corners(8)
    );
    let own = r##"<?xml version="1.0" encoding="UTF-8"?>
<config><object id="2"><metadata key="name" value="box"/><metadata key="extruder" value="1"/>
<metadata key="sparse_infill_pattern" value="2dlattice"/>
<metadata key="top_one_wall_type" value="not apply"/>
<metadata key="ironing_pattern" value="ironingarchimedeanspiral"/>
<metadata key="outer_wall_speed" value="60,nil"/>
<part id="1" subtype="normal_part"><metadata key="name" value="box"/>
<metadata key="sparse_infill_anchor" value="3"/><metadata key="outer_wall_speed" value="nil,30"/></part></object>
<plate><metadata key="plater_id" value="1"/><model_instance><metadata key="object_id" value="2"/><metadata key="instance_id" value="0"/></model_instance></plate></config>"##;
    let ranges = r#"<?xml version="1.0" encoding="utf-8"?>
<objects><object id="1"><range min_z="2" max_z="5"><option opt_key="sparse_infill_anchor">0</option><option opt_key="ironing_pattern">ironingarchimedeanspiral</option><option opt_key="outer_wall_speed">nil,40</option></range></object></objects>"#;
    let settings = r##"{"name": "project_settings", "from": "project", "version": "02.09.00.00",
"nozzle_diameter": ["0.4", "0.4"], "filament_colour": ["#FF0000"], "outer_wall_speed": ["100", "nil"],
"sparse_infill_anchor": "300%", "ironing_pattern": "ironingarchimedeanspiral", "infill_rotate_step": "30"}"##;
    let relations = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Target="/3D/3dmodel.model" Id="rel-1" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/></Relationships>"#;
    let mut file = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, text) in [
        ("_rels/.rels", relations),
        ("3D/3dmodel.model", &model),
        ("Metadata/model_settings.config", own),
        ("Metadata/layer_config_ranges.xml", ranges),
        ("Metadata/project_settings.config", settings),
    ] {
        file.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        file.write_all(text.as_bytes()).unwrap();
    }
    file.finish().unwrap();
}

fn set<'a>(pairs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    (pairs.iter())
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.as_str())
}

#[test]
fn a_project_of_bambu_studios_is_read_as_ours_and_goes_out_as_it_came() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("theirs.3mf");
    bambu_project(&path);
    let project = Project::open(&path).unwrap();
    let object = project.objects[0].kept.as_deref().unwrap();
    let own = object.settings();
    assert_eq!(set(&own, "sparse_infill_pattern"), Some("lateral-lattice"));
    assert_eq!(set(&own, "only_one_wall_top"), Some("0"));
    assert_eq!(set(&own, "ironing_pattern"), None, "it has no counterpart");
    assert_eq!(set(&own, "outer_wall_speed"), Some("60,100"));
    let unread = object.unread();
    assert_eq!(unread.len(), 1);
    assert_eq!(edge_config::unread(&unread[0].0), Some("ironing_pattern"));
    let part = project.objects[0].parts[0].kept.as_deref().unwrap();
    assert_eq!(set(&part.settings(), "infill_anchor"), Some("3"));
    // Where it does not say, the object's, and after it the project's.
    assert_eq!(set(&part.settings(), "outer_wall_speed"), Some("60,30"));
    let ranges = object.layer_ranges();
    assert_eq!(
        ranges[0].settings,
        [
            ("infill_anchor".to_owned(), "0".to_owned()),
            ("outer_wall_speed".to_owned(), "60,40".to_owned())
        ]
    );
    assert_eq!(object.ranges_with_unread()[0].settings.len(), 3);

    // Out again, and in: the same, whichever form it goes out in.
    let save = own_save(&project);
    let bambu = dir.path().join("again.3mf");
    write_bambu(&save, &bambu, Layout::Project).unwrap();
    let ours = dir.path().join("ours.3mf");
    crate::write(&own_save(&project), &ours).unwrap();
    for path in [&bambu, &ours] {
        let again = Project::open(path).unwrap();
        let kept = again.objects[0].kept.as_deref().unwrap();
        let sorted = |mut pairs: Vec<(String, String)>| {
            pairs.sort();
            pairs
        };
        assert_eq!(sorted(kept.settings()), sorted(own.clone()));
        assert_eq!(kept.unread(), unread);
        let sorted_ranges =
            |kept: &kept::ObjectKept| sorted(kept.ranges_with_unread().remove(0).settings);
        assert_eq!(sorted_ranges(kept), sorted_ranges(object));
        assert_eq!(
            sorted(
                again.objects[0].parts[0]
                    .kept
                    .as_deref()
                    .unwrap()
                    .settings()
            ),
            sorted(part.settings())
        );
        for key in ["infill_anchor", "infill_rotate_step", "outer_wall_speed"] {
            assert_eq!(
                again.settings.as_ref().unwrap().get(key),
                project.settings.as_ref().unwrap().get(key),
                "{key}"
            );
        }
    }
    let all = entries(&bambu);
    let model = text(&all, "Metadata/model_settings.config");
    for theirs in [
        r#"key="sparse_infill_pattern" value="2dlattice""#,
        r#"key="top_one_wall_type" value="not apply""#,
        r#"key="ironing_pattern" value="ironingarchimedeanspiral""#,
        r#"key="sparse_infill_anchor" value="3""#,
    ] {
        assert!(model.contains(theirs), "{theirs} in {model}");
    }
    let settings: serde_json::Value =
        serde_json::from_str(text(&all, "Metadata/project_settings.config")).unwrap();
    assert_eq!(settings["sparse_infill_anchor"], "300%");
    assert_eq!(settings["ironing_pattern"], "ironingarchimedeanspiral");
    assert_eq!(settings["infill_rotate_step"], "30");
    // Set here, what was not read of it is gone.
    let set_here = object.with_own_setting("ironing_pattern", Some("concentric"));
    assert!(set_here.unread().is_empty());
}

/// Every setting of the reference's own Bambu Studio project comes out of
/// "Export Bambu 3MF" as it went in.
#[test]
fn bambu_studios_own_project_goes_out_as_it_came() {
    let file = reference().join("tests/data/bambu_import_renames/auto_pa_line_single.3mf");
    let project = Project::open(&file).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("again.3mf");
    write_bambu(&own_save(&project), &out, Layout::Project).unwrap();
    let read = |path: &Path| -> serde_json::Map<String, serde_json::Value> {
        serde_json::from_str(text(&entries(path), "Metadata/project_settings.config")).unwrap()
    };
    let (came, went) = (read(&file), read(&out));
    let texts = |value: Option<&serde_json::Value>| -> Vec<String> {
        match value {
            Some(serde_json::Value::Array(items)) => items
                .iter()
                .map(|item| item.as_str().unwrap().to_owned())
                .collect(),
            Some(one) => vec![one.as_str().unwrap().to_owned()],
            None => vec!["(left out)".to_owned()],
        }
    };
    let changed: Vec<String> = (came.iter())
        .filter(|(key, _)| !matches!(key.as_str(), "version" | "from" | "name"))
        .map(|(key, value)| (key, texts(Some(value)), texts(went.get(key))))
        .filter(|(_, came, went)| came != went)
        .map(|(key, _, _)| key.clone())
        .collect();
    // Of an older version: Bambu Studio 2.9 has the last under another name,
    // which it goes out as, and the rest no more.
    assert_eq!(
        changed,
        [
            "deretract_speed_extruder_change",
            "layer_time_smoothing",
            "layer_time_smoothing_threshold",
            "nozzle_type",
            "reduce_infill_retraction",
        ]
    );
    assert_eq!(went["reduce_infill_retraction_mode"], "Enabled");
}
