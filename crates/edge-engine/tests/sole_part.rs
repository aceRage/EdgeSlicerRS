//! An object of one part prints in the object's filament, whatever its file
//! has on the part (bbs_3mf.cpp `_load_model_from_file`, l.2938 to 2965;
//! Model.cpp `hoist_sole_part_feature_filaments`), and a lone part's
//! filament set here is the object's.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use edge_engine::{Bed, Model, Saving};

const BED: Bed = Bed {
    min: [0.0, 0.0],
    max: [270.0, 270.0],
};

type Set<'a> = &'a [(&'a str, &'a str)];

fn metadata(set: Set) -> String {
    set.iter().fold(String::new(), |mut text, (key, value)| {
        write!(text, r#"<metadata key="{key}" value="{value}"/>"#).unwrap();
        text
    })
}

/// A project of three filaments with one object, which sets `object`, of a
/// block for each entry of `parts`, which sets that.
fn project(dir: &Path, object: Set, parts: &[Set]) -> PathBuf {
    let block = |id: usize| {
        let (low, high) = (20 * id, 20 * id + 10);
        let mut vertices = String::new();
        for z in [0, 10] {
            for (x, y) in [(low, 0), (high, 0), (high, 10), (low, 10)] {
                write!(vertices, r#"<vertex x="{x}" y="{y}" z="{z}"/>"#).unwrap();
            }
        }
        let mut triangles = String::new();
        for [a, b, c] in [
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
        ] {
            write!(triangles, r#"<triangle v1="{a}" v2="{b}" v3="{c}"/>"#).unwrap();
        }
        format!(
            r#"<object id="{id}" type="model"><mesh><vertices>{vertices}</vertices><triangles>{triangles}</triangles></mesh></object>"#
        )
    };
    let whole = parts.len() + 1;
    let (mut objects, mut components, mut of_parts) = (String::new(), String::new(), String::new());
    for (at, set) in parts.iter().enumerate() {
        let id = at + 1;
        objects += &block(id);
        write!(components, r#"<component objectid="{id}"/>"#).unwrap();
        write!(
            of_parts,
            r#"<part id="{id}" subtype="normal_part"><metadata key="name" value="block {id}"/>{}</part>"#,
            metadata(set)
        )
        .unwrap();
    }
    let model = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02"><metadata name="Application">BambuStudio-02.03.00.70</metadata><resources>{objects}<object id="{whole}" type="model"><components>{components}</components></object></resources><build><item objectid="{whole}" transform="1 0 0 0 1 0 0 0 1 100 100 0"/></build></model>"#
    );
    let config = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><config><object id="{whole}"><metadata key="name" value="blocks"/>{}{of_parts}</object></config>"#,
        metadata(object)
    );
    let settings = r##"{"printer_settings_id": "Snapmaker U1 (0.4 nozzle)", "printable_area": ["0.5x1", "270.5x1", "270.5x271", "0.5x271"], "filament_colour": ["#FFFFFF", "#000000", "#FF0000"]}"##;
    let path = dir.join("blocks.3mf");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    for (name, text) in [
        ("3D/3dmodel.model", model.as_str()),
        ("Metadata/project_settings.config", settings),
        ("Metadata/model_settings.config", &config),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    path
}

/// The object's filament, what it sets besides, and each part's filament
/// as its own, as printed, and what it sets: as the app shows them and as
/// the slice takes them, which have to be the same.
type Held = (
    Option<usize>,
    Vec<(String, String)>,
    Vec<(Option<usize>, usize, Vec<(String, String)>)>,
);

fn held(model: &Model) -> Held {
    let object = &model.objects()[0];
    let parts = object.shape().parts();
    let loaded = model.place(None).unwrap();
    let printed: Vec<usize> = loaded.bodies.iter().map(|body| body.filament).collect();
    let shown: Vec<usize> = parts.iter().map(|part| part.filament).collect();
    assert_eq!(printed, shown);
    (
        object.filament(),
        (loaded.own.first()).map_or(Vec::new(), |own| own.settings.clone()),
        (parts.iter())
            .map(|part| (part.own_filament, part.filament, part.settings()))
            .collect(),
    )
}

fn opened(object: Set, parts: &[Set]) -> Held {
    let dir = tempfile::tempdir().unwrap();
    held(&Model::open(&project(dir.path(), object, parts)).unwrap())
}

fn set(entries: Set) -> Vec<(String, String)> {
    let mut entries: Vec<_> = (entries.iter())
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    entries.sort();
    entries
}

#[test]
fn a_lone_part_prints_in_its_objects_filament() {
    for part in ["2", "0", "9", "1"] {
        assert_eq!(
            opened(&[("extruder", "1")], &[&[("extruder", part)]]),
            (Some(1), vec![], vec![(None, 1, vec![])]),
            "part in {part}"
        );
    }
    assert_eq!(
        opened(&[("extruder", "3")], &[&[("extruder", "2")]]),
        (Some(3), vec![], vec![(None, 3, vec![])])
    );
    // An object with none prints in the first, not in its part's.
    assert_eq!(
        opened(&[], &[&[("extruder", "2")]]),
        (None, vec![], vec![(None, 1, vec![])])
    );
}

#[test]
fn a_lone_parts_feature_filaments_are_its_objects() {
    let (filament, mut own, parts) = opened(
        &[
            ("extruder", "1"),
            ("wall_filament", "3"),
            ("sparse_infill_filament", "3"),
            ("outer_wall_filament", "3"),
        ],
        &[&[
            ("extruder", "2"),
            // Set to one: the part's goes over the object's.
            ("wall_filament", "2"),
            // "Default": nothing for a wall, a fill or a solid fill, and
            // "as the walls" for the outer one.
            ("sparse_infill_filament", "0"),
            ("outer_wall_filament", "0"),
            ("ironing_filament", "2"),
            // Past the loaded ones, a mixed filament: stays on the part.
            ("top_surface_filament", "4"),
            ("wall_loops", "4"),
        ]],
    );
    own.sort();
    assert_eq!(filament, Some(1));
    assert_eq!(
        own,
        set(&[
            ("wall_filament", "2"),
            ("sparse_infill_filament", "3"),
            ("outer_wall_filament", "0"),
            ("ironing_filament", "2"),
        ])
    );
    let [(None, 1, on_part)] = parts.as_slice() else {
        panic!("{parts:?}")
    };
    assert_eq!(
        *on_part,
        [("top_surface_filament", "4"), ("wall_loops", "4")].map(|(k, v)| (k.into(), v.into()))
    );
}

#[test]
fn parts_of_several_keep_theirs() {
    assert_eq!(
        opened(
            &[("extruder", "1")],
            &[
                &[("extruder", "2"), ("wall_filament", "3")],
                &[("extruder", "0")]
            ]
        ),
        (
            Some(1),
            vec![],
            vec![
                (Some(2), 2, set(&[("wall_filament", "3")])),
                (None, 1, vec![])
            ]
        )
    );
}

/// A filament given to a lone part here is the object's, prints, and still
/// does after saving and opening again; so does one a part brings along
/// when it is all that is left of its object, or an object of its own.
#[test]
fn a_filament_given_to_a_lone_part_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let again = |model: &Model| {
        let path = dir.path().join("saved.3mf");
        model.save(&path, &Saving::None, Some(&BED)).unwrap();
        Model::open(&path).unwrap()
    };
    let lone = project(dir.path(), &[("extruder", "1")], &[&[("extruder", "2")]]);
    let mut model = Model::open(&lone).unwrap();
    let (object, part) = {
        let object = &model.objects()[0];
        (object.id(), object.shape().part_ids()[0])
    };
    model
        .set_part_filament(Some(&BED), object, &[part], Some(3))
        .unwrap();
    let three = (Some(3), vec![], vec![(None, 3, vec![])]);
    assert_eq!(held(&model), three);
    assert_eq!(held(&again(&model)), three);
    // "Default" leaves the object's.
    model
        .set_part_filament(Some(&BED), object, &[part], None)
        .unwrap();
    assert_eq!(held(&model), three);

    let two = project(
        dir.path(),
        &[("extruder", "1")],
        &[&[("extruder", "2")], &[("extruder", "3")]],
    );
    let mut model = Model::open(&two).unwrap();
    let object = model.objects()[0].id();
    model.split_to_objects(Some(&BED), object).unwrap();
    let printed = |model: &Model| -> Vec<usize> {
        let loaded = model.place(None).unwrap();
        loaded.bodies.iter().map(|body| body.filament).collect()
    };
    assert_eq!(printed(&model), [2, 3]);
    assert_eq!(printed(&again(&model)), [2, 3]);
}
