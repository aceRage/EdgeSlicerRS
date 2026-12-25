use serde_json::json;

use super::*;

/// The corners of a box of 1 by 2 by 3 as a file has them, its faces'
/// corners apart as exporters write them, and its triangles.
fn block() -> (Vec<[f32; 3]>, Vec<u16>) {
    let corner = |at: usize| {
        [
            (at & 1) as f32,
            (at >> 1 & 1) as f32 * 2.0,
            (at >> 2) as f32 * 3.0,
        ]
    };
    let sides = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ];
    let places = sides.iter().flat_map(|side| side.map(corner)).collect();
    let order = (0..6)
        .flat_map(|side| [0, 1, 2, 0, 2, 3].map(|at| side * 4 + at))
        .collect();
    (places, order)
}

fn volume(mesh: &Mesh) -> f64 {
    (mesh.triangles.iter())
        .map(|face| {
            let [a, b, c] = face.map(|at| mesh.vertices[at as usize].map(f64::from));
            (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
                + a[2] * (b[0] * c[1] - b[1] * c[0]))
                / 6.0
        })
        .sum()
}

/// A file with the box in it, and more of what `with` says.
fn file(with: Value) -> (Value, Vec<u8>) {
    let (places, order) = block();
    let mut packed: Vec<u8> = places
        .iter()
        .flatten()
        .flat_map(|part| part.to_le_bytes())
        .collect();
    let from = packed.len();
    packed.extend(order.iter().flat_map(|at| at.to_le_bytes()));
    let mut doc = json!({
        "asset": { "version": "2.0" },
        "buffers": [{ "byteLength": packed.len() }],
        "bufferViews": [
            { "buffer": 0, "byteLength": from },
            { "buffer": 0, "byteOffset": from, "byteLength": packed.len() - from },
        ],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": places.len(), "type": "VEC3" },
            { "bufferView": 1, "componentType": 5123, "count": order.len(), "type": "SCALAR" },
        ],
        "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 }, "indices": 1 }] }],
        "nodes": [{ "mesh": 0 }],
        "scenes": [{ "nodes": [0] }],
        "scene": 0,
    });
    for (key, value) in with.as_object().unwrap() {
        doc[key] = value.clone();
    }
    (doc, packed)
}

fn glb(doc: &Value, packed: &[u8]) -> Vec<u8> {
    let mut text = doc.to_string().into_bytes();
    text.resize(text.len().next_multiple_of(4), b' ');
    let mut packed = packed.to_vec();
    packed.resize(packed.len().next_multiple_of(4), 0);
    let mut out = b"glTF".to_vec();
    out.extend(2_u32.to_le_bytes());
    out.extend((28 + text.len() as u32 + packed.len() as u32).to_le_bytes());
    for (kind, chunk) in [(b"JSON", &text), (b"BIN\0", &packed)] {
        out.extend((chunk.len() as u32).to_le_bytes());
        out.extend(kind);
        out.extend(chunk);
    }
    out
}

fn read(with: Value) -> Result<Scene> {
    let (doc, packed) = file(with);
    parse(&glb(&doc, &packed), Path::new(""))
}

fn refused(with: Value) -> String {
    read(with).unwrap_err().to_string()
}

#[test]
fn a_box_is_one_closed_mesh_with_z_up() {
    let scene = read(json!({})).unwrap();
    let [piece] = &scene.pieces[..] else {
        panic!("{scene:?}");
    };
    assert_eq!((piece.name.as_str(), &piece.look), ("part", &None));
    assert_eq!(
        (piece.mesh.vertices.len(), piece.mesh.triangles.len()),
        (8, 12)
    );
    // 1 wide, 3 deep and 2 high, and not inside out.
    assert_eq!(
        piece.mesh.bounds(),
        Some(([0.0, -3.0, 0.0], [1.0, 0.0, 2.0]))
    );
    assert!((volume(&piece.mesh) - 6.0).abs() < 1e-6);
}

#[test]
fn nodes_put_each_primitive_in_its_place() {
    let two = json!([{ "name": "box", "primitives": [
        { "attributes": { "POSITION": 0 }, "indices": 1, "material": 0 },
        { "attributes": { "POSITION": 0 }, "indices": 1, "material": 1 },
        { "attributes": { "POSITION": 0 }, "mode": 1 },
    ] }]);
    let scene = read(json!({
        "meshes": two,
        "materials": [
            { "pbrMetallicRoughness": { "baseColorFactor": [1.0, 0.215_860_5, 0.0, 1.0] } },
            {},
        ],
        "scenes": [{ "name": "all", "nodes": [0, 2] }],
        "nodes": [
            { "translation": [10.0, 0.0, 0.0], "children": [1] },
            // Mirrored, and turned a quarter about Y.
            { "name": "one", "mesh": 0, "scale": [-2.0, 1.0, 1.0], "rotation": [0.0, 0.5_f64.sqrt(), 0.0, 0.5_f64.sqrt()] },
            { "mesh": 0, "matrix": [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 5, 0, 1] },
        ],
    }))
    .unwrap();
    assert_eq!(scene.name.as_deref(), Some("all"));
    let names: Vec<&str> = scene
        .pieces
        .iter()
        .map(|piece| piece.name.as_str())
        .collect();
    assert_eq!(names, ["one_1", "one_2", "box_1", "box_2"]);
    let bounds = |at: usize| {
        let (low, high) = scene.pieces[at].mesh.bounds().unwrap();
        [low, high].map(|corner| corner.map(|part| (f64::from(part) * 1e4).round() / 1e4 + 0.0))
    };
    // x, mirrored to -2 to 0, goes to -z, so to y here, and z to x.
    assert_eq!(bounds(0), [[10.0, -2.0, 0.0], [13.0, 0.0, 2.0]]);
    assert_eq!(bounds(2), [[0.0, -3.0, 5.0], [1.0, 0.0, 7.0]]);
    assert!((volume(&scene.pieces[0].mesh) - 12.0).abs() < 1e-4);
    let look = scene.pieces[0].look.as_ref().unwrap();
    assert_eq!(
        look.colours,
        Colours::Triangles(vec![Some([255, 128, 0]); 12])
    );
    let look = scene.pieces[1].look.as_ref().unwrap();
    assert_eq!(look.colours, Colours::Triangles(vec![Some([255; 3]); 12]));
}

#[test]
fn corners_colours_go_with_the_material_and_its_picture() {
    let (mut doc, mut packed) = file(json!({
        "materials": [{ "pbrMetallicRoughness": {
            "baseColorFactor": [0.5, 1.0, 1.0, 1.0], "baseColorTexture": { "index": 0 },
        } }],
        "textures": [{ "source": 0 }],
        "images": [{ "uri": "wood%20grain.png" }],
    }));
    // One colour to each side, three bytes and one over.
    let from = packed.len();
    for side in 0..6_u8 {
        packed.extend([255, side * 51, 0, 0].repeat(4));
    }
    doc["buffers"][0]["byteLength"] = packed.len().into();
    let view = json!({ "buffer": 0, "byteOffset": from, "byteLength": 96, "byteStride": 4 });
    doc["bufferViews"].as_array_mut().unwrap().push(view);
    doc["accessors"].as_array_mut().unwrap().push(json!({
        "bufferView": 2, "componentType": 5121, "normalized": true, "count": 24, "type": "VEC3",
    }));
    let primitive = &mut doc["meshes"][0]["primitives"][0];
    primitive["material"] = 0.into();
    primitive["attributes"]["COLOR_0"] = 2.into();
    let scene = parse(&glb(&doc, &packed), Path::new("")).unwrap();
    let look = scene.pieces[0].look.as_ref().unwrap();
    // Its picture is not there, nor do its corners have a place on it.
    assert_eq!(look.pictures[0].name, "wood grain.png");
    assert_eq!((&look.pictures[0].file, &look.laid[..]), (&None, &[][..]));
    let Colours::Vertices(each) = &look.colours else {
        panic!("{look:?}");
    };
    // The vertices at one place take the first one's colour there: the
    // lower side's, then the upper one's.
    assert_eq!(each.len(), 8);
    assert_eq!(each[..4], [Some([188, 0, 0]); 4]);
    assert_eq!(each[4..], [Some([188, 124, 0]); 4]);
}

#[test]
fn triangles_lie_on_the_picture_of_their_material() {
    let (mut doc, mut packed) = file(json!({
        "materials": [{ "pbrMetallicRoughness": {
            "baseColorFactor": [0.5, 1.0, 1.0, 1.0],
            "baseColorTexture": { "index": 0, "texCoord": 1, "extensions": {
                "KHR_texture_transform": { "offset": [0.25, 0.0], "scale": [2.0, 1.0] },
            } },
        } }],
        "textures": [{ "source": 0 }],
        "images": [{ "bufferView": 2, "mimeType": "image/png" }],
        // Mirrored: its triangles are wound the other way.
        "nodes": [{ "mesh": 0, "scale": [-1.0, 1.0, 1.0] }],
    }));
    let picture = packed.len();
    packed.extend(b"picture.");
    let from = packed.len();
    // Each side is the whole picture; its corners are bright in green.
    for part in [[0.0_f32, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]
        .repeat(6)
        .as_flattened()
    {
        packed.extend(part.to_le_bytes());
    }
    let bright = packed.len();
    packed.extend([255_u8, 0, 255, 0].repeat(12));
    packed.extend([255_u8, 255, 255, 0].repeat(12));
    doc["buffers"][0]["byteLength"] = packed.len().into();
    let views = doc["bufferViews"].as_array_mut().unwrap();
    views.push(json!({ "buffer": 0, "byteOffset": picture, "byteLength": 7 }));
    views.push(json!({ "buffer": 0, "byteOffset": from, "byteLength": bright - from }));
    views.push(json!({
        "buffer": 0, "byteOffset": bright, "byteLength": 96, "byteStride": 4,
    }));
    let accessors = doc["accessors"].as_array_mut().unwrap();
    accessors.push(json!({
        "bufferView": 3, "componentType": 5126, "count": 24, "type": "VEC2",
    }));
    accessors.push(json!({
        "bufferView": 4, "componentType": 5121, "normalized": true, "count": 24, "type": "VEC3",
    }));
    let primitive = &mut doc["meshes"][0]["primitives"][0];
    primitive["material"] = 0.into();
    primitive["attributes"]["TEXCOORD_1"] = 2.into();
    let look = |doc: &Value| {
        let scene = parse(&glb(doc, &packed), Path::new("")).unwrap();
        scene.pieces[0].look.clone().unwrap()
    };
    let told = look(&doc);
    assert_eq!(told.pictures[0].name, "1");
    let held = told.pictures[0].file.as_ref().unwrap();
    assert_eq!(held.as_slice(), b"picture");
    assert_eq!(told.laid.len(), 12);
    let laid = |times: [f32; 3]| {
        // (0, 1, 2) of a side, turned back.
        let corners = [[0.25, 0.0], [2.25, 1.0], [2.25, 0.0]];
        Some(Laid {
            on: 0,
            corners,
            times,
        })
    };
    assert_eq!(told.laid[0], laid([0.5, 1.0, 1.0]));
    // With colours on the corners too, both are on the picture.
    let mut both = doc.clone();
    both["meshes"][0]["primitives"][0]["attributes"]["COLOR_0"] = 3.into();
    let told = look(&both);
    assert!(matches!(told.colours, Colours::Vertices(_)));
    assert_eq!(told.laid[0], laid([0.5, 0.0, 1.0]));
    assert_eq!(told.laid[11].unwrap().times, [0.5, 1.0, 1.0]);
    // A picture that is turned is named and not laid.
    let transform = "/materials/0/pbrMetallicRoughness/baseColorTexture/extensions";
    doc.pointer_mut(transform).unwrap()["KHR_texture_transform"]["rotation"] = 0.5.into();
    let told = look(&doc);
    assert_eq!((told.pictures.len(), told.laid.len()), (1, 0));
}

#[test]
fn one_material_all_over_is_no_choice_of_colours() {
    let mesh = json!([{ "primitives": [
        { "attributes": { "POSITION": 0 }, "indices": 1, "material": 0 },
    ] }]);
    let scene = read(json!({ "meshes": mesh, "materials": [{}] })).unwrap();
    assert_eq!(scene.pieces[0].look, None);
}

#[test]
fn a_strip_and_a_fan_are_wound_one_way() {
    let mesh =
        |mode: u32| json!([{ "primitives": [{ "attributes": { "POSITION": 0 }, "mode": mode }] }]);
    // The corners of the box's sides in turn; only how many come of them.
    let strip = read(json!({ "meshes": mesh(5) })).unwrap();
    assert_eq!(strip.pieces[0].mesh.triangles[..2], [[0, 1, 2], [2, 1, 3]]);
    let fan = read(json!({ "meshes": mesh(6) })).unwrap();
    assert_eq!(fan.pieces[0].mesh.triangles[..2], [[0, 1, 2], [0, 2, 3]]);
}

#[test]
fn a_file_of_text_brings_its_data_from_its_own_folder_or_in_itself() {
    let dir = tempfile::tempdir().unwrap();
    let (mut doc, packed) = file(json!({}));
    fs::write(dir.path().join("a box.bin"), &packed).unwrap();
    let mut with = |uri: &str| {
        doc["buffers"][0]["uri"] = uri.into();
        parse(doc.to_string().as_bytes(), dir.path())
    };
    let scene = with("a%20box.bin").unwrap();
    assert_eq!(scene.pieces[0].mesh.triangles.len(), 12);
    let told = |read: Result<Scene>| read.unwrap_err().to_string();
    assert!(told(with("../a%20box.bin")).contains("outside its own folder"));
    assert!(told(with("/etc/hosts")).contains("outside its own folder"));
    assert!(told(with("https://there/box.bin")).contains("on the network"));
    assert!(told(with("other.bin")).contains("is missing from its folder"));
    let letters = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let text: String = (packed.chunks(3))
        .flat_map(|three| {
            let held = (0..3).fold(0_u32, |held, at| {
                held << 8 | u32::from(*three.get(at).unwrap_or(&0))
            });
            let count = three.len() + 1;
            (0..4).map(move |at| {
                if at < count {
                    letters[(held >> (18 - 6 * at)) as usize & 63] as char
                } else {
                    '='
                }
            })
        })
        .collect();
    let scene = with(&format!("data:application/octet-stream;base64,{text}")).unwrap();
    assert_eq!(scene.pieces[0].mesh.triangles.len(), 12);
}

#[test]
fn what_cannot_be_read_says_so() {
    assert!(
        refused(json!({ "extensionsRequired": ["KHR_draco_mesh_compression"] })).contains("Draco")
    );
    assert!(refused(json!({ "extensionsRequired": ["EXT_other"] })).contains("\"EXT_other\""));
    let points = json!([{ "primitives": [{ "attributes": { "POSITION": 0 }, "mode": 0 }] }]);
    assert!(refused(json!({ "meshes": points })).contains("only points or lines"));
    assert!(refused(json!({ "nodes": [{}] })).contains("no printable geometry"));
    // A list that goes on past its bytes.
    let long = json!([
        { "bufferView": 0, "componentType": 5126, "count": 25, "type": "VEC3" },
        { "bufferView": 1, "componentType": 5123, "count": 36, "type": "SCALAR" },
    ]);
    assert!(refused(json!({ "accessors": long })).contains("damaged or incomplete"));
    let told = |bytes: &[u8]| parse(bytes, Path::new("")).unwrap_err().to_string();
    assert!(told(b"solid block").contains("not a glTF or GLB file"));
    assert!(told(br#"{ "asset": { "version": "1.0" } }"#).contains("glTF 1.0"));
    let (doc, packed) = file(json!({}));
    let whole = glb(&doc, &packed);
    assert!(told(&whole[..whole.len() - 8]).contains("damaged or incomplete"));
}
