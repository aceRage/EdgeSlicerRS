//! A file's own colours, printed with the filaments at hand
//! (`model/file_colours.rs`).

use std::path::{Path, PathBuf};

use edge_engine::{
    ColourGroups, Decoded, Model, PaintKind, SourceUnit, colours_of, covered, coverings_of,
};

/// A square of two triangles 10 mm wide, `last` its material lines and
/// faces, `more` after each vertex; closed by a point below its middle.
fn obj(dir: &Path, more: [&str; 5], faces: &str) -> PathBuf {
    let corners = ["0 0 5", "10 0 5", "10 10 5", "0 10 5", "5 5 0"];
    let mut text = String::from("mtllib of it.mtl\n");
    for (corner, more) in corners.iter().zip(more) {
        text += &format!("v {corner} {more}\n");
    }
    let path = dir.join("it.obj");
    std::fs::write(&path, text + faces).unwrap();
    path
}

const FACES: &str =
    "usemtl top\nf 1 2 3 4\nusemtl side\nf 2 1 5\nf 3 2 5\nusemtl other\nf 4 3 5\nf 1 4 5\n";

/// A PNG of two pixels: red, and blue on its right.
const HALVES: &[u8] = b"\x89\x50\x4e\x47\x0d\x0a\x1a\x0a\x00\x00\x00\x0d\x49\x48\x44\x52\
    \x00\x00\x00\x02\x00\x00\x00\x01\x08\x02\x00\x00\x00\x7b\x40\xe8\
    \xdd\x00\x00\x00\x0d\x49\x44\x41\x54\x78\xda\x63\xf8\xcf\x00\x04\
    \xff\x01\x07\x00\x01\xff\x3d\x7d\x8c\x49\x00\x00\x00\x00\x49\x45\
    \x4e\x44\xae\x42\x60\x82";

fn open(path: &Path) -> (Model, u64) {
    let model = Model::as_read(edge_engine::open(path, None).unwrap());
    let object = model.objects()[0].id();
    (model, object)
}

fn codes(model: &Model) -> Vec<(u32, String)> {
    model.objects()[0].shape().parts()[0].paint_codes(PaintKind::Color)
}

#[test]
fn faces_print_in_the_filaments_of_their_materials() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("of it.mtl"),
        "newmtl top\nKd 1 0 0\nnewmtl side\nKd 0 0 1\nnewmtl other\nKd 0 0 0.99\n",
    )
    .unwrap();
    let path = obj(dir.path(), [""; 5], FACES);
    let (mut model, object) = open(&path);
    let looks = model.objects()[0].file_looks();
    let each = colours_of(&looks);
    let all = ColourGroups::new(&each, None);
    assert_eq!(all.colours, [[255, 0, 0], [0, 0, 255], [0, 0, 252]]);
    let two = ColourGroups::new(&each, Some(2));
    assert_eq!(two.colours, [[255, 0, 0], [0, 0, 254]]);
    assert_eq!(
        two.nearest(&[[250, 250, 250], [10, 10, 200], [180, 0, 0]]),
        [3, 2]
    );
    // A filament for each group, no more and no fewer.
    assert!(
        model
            .print_in_colours(None, object, &looks, Some(2), &[3])
            .is_err()
    );
    (model.print_in_colours(None, object, &looks, Some(2), &[3, 2])).unwrap();
    // The most of it is blue; the red is painted on.
    assert_eq!(model.objects()[0].filament(), Some(2));
    assert_eq!(codes(&model), [0, 1].map(|at| (at, "0C".to_owned())));
    assert_eq!(model.filaments(), [2, 3]);
    // Asked about once.
    assert_eq!(model.objects()[0].file_looks(), []);
}

#[test]
fn a_file_in_inches_keeps_its_colours() {
    let dir = tempfile::tempdir().unwrap();
    let [red, blue] = ["1 0 0", "0 0 1"];
    let (mut model, object) = open(&obj(dir.path(), [red, blue, blue, red, red], FACES));
    let looks = model.objects()[0].file_looks();
    (model.convert_units(None, &[object], None, SourceUnit::Inches, false)).unwrap();
    let shape = model.objects()[0].shape();
    let (low, high) = shape.parts()[0].mesh.bounds().unwrap();
    assert!((high[0] - low[0] - 254.0).abs() < 1e-3);
    assert_eq!(model.objects()[0].file_looks(), looks);
}

#[test]
fn a_triangle_between_vertices_of_other_colours_is_split() {
    let dir = tempfile::tempdir().unwrap();
    let [red, green, blue] = ["1 0 0", "0 1 0", "0 0 1"];
    let path = obj(dir.path(), [red, green, blue, red, red], FACES);
    let (mut model, object) = open(&path);
    let looks = model.objects()[0].file_looks();
    (model.print_in_colours(None, object, &looks, None, &[1, 2, 3])).unwrap();
    // As the reference's own codes: where all three differ the bluntest
    // corner's piece is the least, where one does it is cut off.
    let wanted = [
        (0, "080C00C93"),
        (1, "0C006"),
        (2, "8002"),
        (3, "0C8080C13"),
        (4, "0C006"),
    ];
    assert_eq!(
        codes(&model),
        wanted.map(|(at, code)| (at, code.to_owned()))
    );
    assert_eq!(model.filaments(), [1, 2, 3]);
}

#[test]
fn a_covered_face_prints_in_the_colours_of_its_picture() {
    let dir = tempfile::tempdir().unwrap();
    let mtl = "newmtl top\nKd 0 1 0\nmap_Kd -o 0.25 0 halves.png\nnewmtl side\nKd 1 0 0\n\
               newmtl other\nKd 1 0 0\nmap_Kd gone.png\n";
    std::fs::write(dir.path().join("of it.mtl"), mtl).unwrap();
    std::fs::write(dir.path().join("halves.png"), HALVES).unwrap();
    // The whole picture on the top, a quarter further on: its right half,
    // the blue one, is in the middle.
    let faces = FACES.replace(
        "f 1 2 3 4",
        "vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3 4/4",
    );
    let (mut model, object) = open(&obj(dir.path(), [""; 5], &faces));
    let looks = model.objects()[0].file_looks();
    let pictures = coverings_of(&looks);
    let names: Vec<&str> = pictures.iter().map(|picture| &*picture.name).collect();
    assert_eq!(names, ["halves.png", "gone.png"]);
    // Until it was read the top is in its material's green.
    let plain = ColourGroups::new(&colours_of(&looks), None);
    assert_eq!(plain.colours, [[0, 255, 0], [255, 0, 0]]);
    let read = Decoded::read(pictures[0].file.as_ref().unwrap()).unwrap();
    let looks = covered(&looks, &[Some(read), None]);
    assert_eq!(coverings_of(&looks), pictures[1..]);
    let groups = ColourGroups::new(&colours_of(&looks), None);
    assert_eq!(groups.colours, [[255, 0, 0], [0, 0, 255]]);
    // Half of two triangles of six.
    assert!((groups.shares[1] - 1.0 / 6.0).abs() < 0.03, "{groups:?}");
    (model.print_in_colours(None, object, &looks, None, &[1, 2])).unwrap();
    assert_eq!(model.objects()[0].filament(), Some(1));
    let painted = codes(&model);
    assert_eq!(
        painted.iter().map(|(at, _)| *at).collect::<Vec<_>>(),
        [0, 1]
    );
    // Every piece that is painted is in the middle.
    let part = &model.objects()[0].shape().parts()[0];
    for (at, code) in &painted {
        let corners = part.mesh.triangle(*at as usize);
        let pieces = edge_engine::selector::code::pieces(code, corners).unwrap();
        assert!(pieces.len() > 4);
        for (piece, state) in pieces {
            let middle = piece.iter().map(|corner| corner[0]).sum::<f32>() / 3.0;
            let blue = (2.5..7.5).contains(&middle);
            assert_eq!(state, if blue { 2 } else { 0 }, "{middle}");
        }
    }
}

#[test]
fn many_colours_are_put_together_the_same_way_each_time() {
    // Three clouds of colours, the second of twice as many.
    let mut each = Vec::new();
    for at in 0..400u32 {
        let off = |by: u32| (at * by % 23) as u8;
        each.push(Some(match at % 4 {
            0 => [220 + off(3), 20 + off(5), 20 + off(7)],
            1 | 2 => [20 + off(3), 200 + off(5), 30 + off(7)],
            _ => [20 + off(3), 30 + off(5), 210 + off(7)],
        }));
        each.push(None);
    }
    let groups = ColourGroups::new(&each, Some(3));
    assert_eq!(groups, ColourGroups::new(&each, Some(3)));
    assert_eq!(groups.shares, [0.25, 0.5, 0.25]);
    let near = |colour: [u8; 3], to: [u8; 3]| colour.iter().zip(to).all(|(a, b)| a.abs_diff(b) < 8);
    for (colour, middle) in groups
        .colours
        .iter()
        .zip([[231, 31, 31], [31, 211, 41], [31, 41, 221]])
    {
        assert!(near(*colour, middle), "{colour:?} {middle:?}");
    }
    // More than are told apart one by one: every green and blue once.
    let photo: Vec<_> = (0..=u16::MAX)
        .map(|at| Some([128, (at >> 8) as u8, at as u8]))
        .collect();
    let four = ColourGroups::new(&photo, Some(4));
    assert_eq!(four, ColourGroups::new(&photo, Some(4)));
    assert!(
        four.shares.iter().all(|share| (0.15..0.4).contains(share)),
        "{four:?}"
    );
    // Without a number as many as may be, and one group is one.
    assert_eq!(ColourGroups::new(&each, None).colours.len(), 15);
    assert_eq!(ColourGroups::new(&each, Some(1)).shares, [1.0]);
}
