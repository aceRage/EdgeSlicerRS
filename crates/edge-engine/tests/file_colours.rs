//! A file's own colours, printed with the filaments at hand
//! (`model/file_colours.rs`).

use std::path::{Path, PathBuf};

use edge_engine::{ColourGroups, Model, PaintKind, SourceUnit, colours_of};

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
    let each = colours_of(&model.objects()[0].file_looks());
    let all = ColourGroups::new(&each, None);
    assert_eq!(all.colours, [[255, 0, 0], [0, 0, 255], [0, 0, 252]]);
    let two = ColourGroups::new(&each, Some(2));
    assert_eq!(two.colours, [[255, 0, 0], [0, 0, 254]]);
    assert_eq!(
        two.nearest(&[[250, 250, 250], [10, 10, 200], [180, 0, 0]]),
        [3, 2]
    );
    // A filament for each group, no more and no fewer.
    assert!(model.print_in_colours(None, object, Some(2), &[3]).is_err());
    (model.print_in_colours(None, object, Some(2), &[3, 2])).unwrap();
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
    (model.print_in_colours(None, object, None, &[1, 2, 3])).unwrap();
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
    // Without a number as many as may be, and one group is one.
    assert_eq!(ColourGroups::new(&each, None).colours.len(), 15);
    assert_eq!(ColourGroups::new(&each, Some(1)).shares, [1.0]);
}
