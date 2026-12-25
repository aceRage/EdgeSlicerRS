//! glTF files opened as models: one object of several parts, with colours.

use std::path::{Path, PathBuf};

use edge_engine::{ColourGroups, Model, PaintKind, SourceUnit, colours_of, open};
use serde_json::json;

/// Two pyramids beside each other, `size` wide, one to each material.
fn two(dir: &Path, size: f32) -> PathBuf {
    let places = [
        [0.0, 0.0, 0.0],
        [size, 0.0, 0.0],
        [0.0, 0.0, size],
        [0.0, size, 0.0],
    ];
    let order = [0_u8, 1, 2, 0, 3, 1, 1, 3, 2, 2, 3, 0];
    let mut bytes: Vec<u8> = places
        .iter()
        .flatten()
        .flat_map(|c: &f32| c.to_le_bytes())
        .collect();
    bytes.extend(order);
    std::fs::write(dir.join("two.bin"), &bytes).unwrap();
    let doc = json!({
        "asset": { "version": "2.0" },
        "buffers": [{ "uri": "two.bin", "byteLength": 60 }],
        "bufferViews": [
            { "buffer": 0, "byteLength": 48 },
            { "buffer": 0, "byteOffset": 48, "byteLength": 12 },
        ],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3" },
            { "bufferView": 1, "componentType": 5121, "count": 12, "type": "SCALAR" },
        ],
        "materials": [
            { "pbrMetallicRoughness": { "baseColorFactor": [1.0, 0.0, 0.0, 1.0] } },
            { "pbrMetallicRoughness": { "baseColorFactor": [0.0, 0.0, 1.0, 1.0] } },
        ],
        "meshes": [
            { "primitives": [{ "attributes": { "POSITION": 0 }, "indices": 1, "material": 0 }] },
            { "primitives": [{ "attributes": { "POSITION": 0 }, "indices": 1, "material": 1 }] },
        ],
        "nodes": [
            { "name": "left", "mesh": 0 },
            { "name": "right", "mesh": 1, "translation": [2.0 * size, 0.0, 0.0] },
        ],
        "scenes": [{ "nodes": [0, 1] }],
    });
    let path = dir.join("two.gltf");
    std::fs::write(&path, doc.to_string()).unwrap();
    path
}

#[test]
fn a_file_is_one_object_whose_parts_print_in_their_materials_colours() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = Model::as_read(open(&two(dir.path(), 20.0), None).unwrap());
    let object = &model.objects()[0];
    assert_eq!((model.objects().len(), object.name()), (1, "two"));
    let names: Vec<_> = object
        .shape()
        .parts()
        .iter()
        .map(|part| part.name.as_deref())
        .collect();
    assert_eq!(names, [Some("left"), Some("right")]);
    let looks = object.file_looks();
    let groups = ColourGroups::new(&colours_of(&looks), None);
    assert_eq!(groups.colours, [[255, 0, 0], [0, 0, 255]]);
    let object = object.id();
    (model.print_in_colours(None, object, &looks, None, &[2, 1])).unwrap();
    let parts = model.objects()[0].shape().parts();
    assert_eq!(
        parts.iter().map(|part| part.filament).collect::<Vec<_>>(),
        [2, 1]
    );
    // Each is of one colour, so nothing is painted.
    assert!(
        parts
            .iter()
            .all(|part| part.paint_codes(PaintKind::Color).is_empty())
    );
}

#[test]
fn a_file_in_metres_is_known_by_its_size() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = Model::as_read(open(&two(dir.path(), 0.02), None).unwrap());
    let unit = model.small_unit();
    assert_eq!(unit, Some(SourceUnit::Metres));
    model.take_in(SourceUnit::Metres);
    let (low, high) = model.objects()[0].shape().parts()[0].mesh.bounds().unwrap();
    assert!((high[0] - low[0] - 20.0).abs() < 1e-3, "{low:?} {high:?}");
    // The colours are still its triangles'.
    assert_eq!(model.objects()[0].file_looks().len(), 2);
}
