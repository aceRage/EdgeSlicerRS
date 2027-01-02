//! Paint the reference has and nothing here prints by yet: it is said, and
//! written back as it was read.

use std::io::{Read as _, Write as _};

use edge_engine::{Model, Saving};

/// A project of a block whose top triangles carry `paint`.
fn project(path: &std::path::Path, paint: &str) {
    let corners: String = (0..8)
        .map(|corner| [0, 1, 2].map(|axis| (corner >> axis & 1) * 10))
        .map(|[x, y, z]| format!(r#"<vertex x="{x}" y="{y}" z="{z}"/>"#))
        .collect();
    let faces: String = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ]
    .iter()
    .flat_map(|&[a, b, c, d]| [[a, b, c], [a, c, d]])
    .map(|[a, b, c]| {
        let own = if a == 4 && b != 0 && c != 0 {
            paint
        } else {
            ""
        };
        format!(r#"<triangle v1="{a}" v2="{b}" v3="{c}"{own}/>"#)
    })
    .collect();
    let model = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02"><metadata name="Application">EdgeSlicer-2.4.9.15</metadata><resources><object id="1" type="model"><mesh><vertices>{corners}</vertices><triangles>{faces}</triangles></mesh></object></resources><build><item objectid="1" transform="1 0 0 0 1 0 0 0 1 50 50 0"/></build></model>"#
    );
    let named = r#"<?xml version="1.0" encoding="UTF-8"?><config><object id="1"><metadata key="name" value="block"/></object><plate><metadata key="plater_id" value="1"/><model_instance><metadata key="object_id" value="1"/><metadata key="instance_id" value="0"/></model_instance></plate></config>"#;
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, text) in [
        ("3D/3dmodel.model", model.as_str()),
        ("Metadata/model_settings.config", named),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

#[test]
fn paint_nothing_prints_by_is_said_and_kept() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("block.3mf");
    let said = |paint: &str| {
        project(&path, paint);
        Model::open(&path).unwrap().place(None).unwrap().unread
    };
    assert!(said("").is_empty());
    assert!(said(r#" paint_seam="4" paint_inset="""#).is_empty());
    assert_eq!(
        said(r#" paint_open_top="4" paint_inset="8""#),
        [
            "object \"block\" has painted insets: not followed; it is printed as if they were not painted",
            "object \"block\" has tops painted to have no top layers: not followed; it is printed as if they were not painted",
        ]
    );
    let saved = dir.path().join("saved.3mf");
    (Model::open(&path).unwrap())
        .save(&saved, &Saving::None, None)
        .unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(&saved).unwrap()).unwrap();
    let mut all = String::new();
    for at in 0..zip.len() {
        let mut entry = zip.by_index(at).unwrap();
        if entry.name().is_ok_and(|name| name.ends_with(".model")) {
            entry.read_to_string(&mut all).unwrap();
        }
    }
    assert!(all.contains(r#"paint_inset="8""#) && all.contains(r#"paint_open_top="4""#));
}
