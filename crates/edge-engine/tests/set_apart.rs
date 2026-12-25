//! "Set as an individual object": copies of an object that become objects
//! of their own, where they stand.

use std::io::Write as _;

use edge_engine::Model;

/// A project of one block with a copy at each place, all on one plate.
fn project(dir: &std::path::Path, places: &[[i32; 2]]) -> Model {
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
    .map(|[a, b, c]| format!(r#"<triangle v1="{a}" v2="{b}" v3="{c}"/>"#))
    .collect();
    let items: String = (places.iter())
        .map(|[x, y]| format!(r#"<item objectid="1" transform="1 0 0 0 1 0 0 0 1 {x} {y} 0"/>"#))
        .collect();
    let on: String = (0..places.len())
        .map(|copy| format!(r#"<model_instance><metadata key="object_id" value="1"/><metadata key="instance_id" value="{copy}"/></model_instance>"#))
        .collect();
    let model = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02"><metadata name="Application">EdgeSlicer-2.4.9</metadata><resources><object id="1" type="model"><mesh><vertices>{corners}</vertices><triangles>{faces}</triangles></mesh></object></resources><build>{items}</build></model>"#
    );
    let named = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><config><object id="1"><metadata key="name" value="block"/><metadata key="extruder" value="2"/></object><plate><metadata key="plater_id" value="1"/>{on}</plate></config>"#
    );
    let path = dir.join("blocks.3mf");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    for (name, text) in [
        ("3D/3dmodel.model", model.as_str()),
        ("Metadata/model_settings.config", &named),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    Model::open(&path).unwrap()
}

fn copies(model: &Model) -> Vec<Vec<u64>> {
    (model.objects().iter())
        .map(|object| object.copies().iter().map(|copy| copy.id()).collect())
        .collect()
}

/// Where each thing to be sliced stands.
fn stands(model: &Model) -> Vec<[i64; 2]> {
    let mut out: Vec<[i64; 2]> = (model.place(Some(1)).unwrap().bodies.iter())
        .map(|body| {
            [0, 1].map(|axis| {
                let least = (body.solid.vertices.iter()).map(|vertex| vertex[axis]);
                least.fold(f32::MAX, f32::min).round() as i64
            })
        })
        .collect();
    out.sort_unstable();
    out
}

#[test]
fn a_copy_becomes_an_object_where_it_stands() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = project(dir.path(), &[[10, 10], [40, 10], [70, 10]]);
    let was = stands(&model);
    let [a, b, c] = copies(&model)[0][..] else {
        panic!("three copies");
    };
    model.set_apart(&[a]).unwrap();
    assert_eq!(copies(&model), [vec![b, c], vec![a]]);
    let own = &model.objects()[1];
    assert_eq!((own.name(), own.filament()), ("block", Some(2)));
    assert_ne!(own.id(), model.objects()[0].id());
    // New objects come last on their plate too, and nothing has moved.
    assert_eq!(model.plates()[0].copies(), [b, c, a]);
    assert_eq!(stands(&model), was);
    // It is an object as any: named and coloured alone.
    let id = own.id();
    model.set_filament(None, id, 3).unwrap();
    assert_eq!(model.filaments(), [2, 3]);
    assert!(model.set_apart(&[a]).is_err(), "it has one copy");
    assert!(model.set_apart(&[a, b]).is_err(), "two objects");
    assert!(model.set_apart(&[]).is_err());
}

#[test]
fn all_copies_become_an_object_each() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = project(dir.path(), &[[10, 10], [40, 10], [70, 10]]);
    let was = stands(&model);
    let all = copies(&model).remove(0);
    model.set_apart(&all).unwrap();
    assert_eq!(copies(&model), [vec![all[0]], vec![all[1]], vec![all[2]]]);
    assert_eq!(model.plates()[0].copies(), all);
    assert_eq!(stands(&model), was);
}
