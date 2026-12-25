//! Texture on a part: its layers and their paint are saved and read back,
//! a bake makes relief of them, and what else is painted stays where it
//! was (TextureDisplacementBakeJob.cpp).

use std::{path::Path, sync::Arc};

use edge_3mf::{TextureLayer, Textures};
use edge_engine::{
    Bed, Model, PaintKind, Saving,
    textured::{
        Image, layer_of,
        unwrapped::{self, How, Island},
    },
};
use edge_mesh::{Mesh, Transform, primitives::cuboid};
use serde_json::{Map, Value, json};

const BED: Bed = Bed {
    min: [0.0, 0.0],
    max: [200.0, 200.0],
};

fn block(dir: &Path) -> (Model, u64, u64) {
    let path = dir.join("block.stl");
    let mesh = Mesh::from_triangle_soup(cuboid([0.0; 3], [20.0, 20.0, 10.0]));
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let read = Model::open(&path).unwrap();
    let mut model = Model::new();
    model.add_plate(Some(&BED)).unwrap();
    model.import(Some(&BED), &read, None).unwrap();
    let object = &model.objects()[0];
    let (object, part) = (object.id(), object.shape().part_ids()[0]);
    (model, object, part)
}

fn says(more: Value) -> Map<String, Value> {
    let mut says = json!({ "slot": 0, "depth_mm": 1.0, "tiling_scale": 8.0 });
    for (key, value) in more.as_object().unwrap() {
        says[key] = value.clone();
    }
    says.as_object().unwrap().clone()
}

fn layers(more: &[Value]) -> Textures {
    let white = Image::new(4, 4, vec![255; 16]).unwrap().to_png();
    let layer = |more: &Value| TextureLayer {
        says: says(more.clone()),
        image: Some(Arc::new(white.clone())),
    };
    Textures {
        options: says(json!({ "v2_refine_mm": 1.0 })),
        layers: more.iter().map(layer).collect(),
    }
}

/// Its triangles that face up, each painted whole.
fn top(model: &Model, state: &str) -> Vec<(u32, String)> {
    let mesh = &model.objects()[0].shape().parts()[0].mesh;
    let high = |t: &usize| mesh.triangle(*t).iter().all(|corner| corner[2] > 9.0);
    ((0..mesh.triangles.len()).filter(high))
        .map(|t| (t as u32, state.to_owned()))
        .collect()
}

fn paint(model: &mut Model, object: u64, part: u64, kind: PaintKind, codes: Vec<(u32, String)>) {
    model
        .set_paint(Some(&BED), object, kind, &[(part, codes)])
        .unwrap();
}

#[test]
fn layers_and_their_paint_are_saved_and_a_bake_makes_relief_of_them() {
    let dir = tempfile::tempdir().unwrap();
    let (mut model, object, part) = block(dir.path());
    let own = layers(&[json!({}), json!({ "slot": 3, "projection_method": 5 })]);
    model
        .set_textures(Some(&BED), object, part, own.clone())
        .unwrap();
    // Without paint there is nothing to bake.
    let work = model.texturing(object, part).unwrap();
    assert!(work.bake(&|_| {}, &|| false).unwrap().is_none());
    let up = top(&model, "4");
    paint(&mut model, object, part, PaintKind::Texture(0), up.clone());
    paint(&mut model, object, part, PaintKind::Texture(3), up.clone());
    // Colour on one half of the top, supports on a side.
    paint(
        &mut model,
        object,
        part,
        PaintKind::Color,
        vec![(up[0].0, "8".into())],
    );
    let side = (0..12).find(|t| up.iter().all(|(on, _)| on != t)).unwrap();
    paint(
        &mut model,
        object,
        part,
        PaintKind::Supports,
        vec![(side, "4".into())],
    );
    assert_eq!(model.textured(object, part).unwrap(), [0, 3]);

    let path = dir.path().join("textured.3mf");
    model.save(&path, &Saving::None, Some(&BED)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    let part = model.objects()[0].shape().part_ids()[0];
    let read = model.textures(object, part).unwrap().unwrap();
    assert_eq!(read.options, own.options);
    for (read, own) in read.layers.iter().zip(&own.layers) {
        assert_eq!(read.image, own.image);
        assert_eq!(layer_of(&read.says), layer_of(&own.says));
    }
    // One is laid on in a way there is not here, and is left alone.
    assert_eq!(layer_of(&read.layers[1].says), None);
    assert_eq!(model.textured(object, part).unwrap(), [0, 3]);

    let work = model.texturing(object, part).unwrap();
    let made = work.bake(&|_| {}, &|| false).unwrap().unwrap();
    assert_eq!((made.baked.as_slice(), made.limited), (&[0][..], None));
    model.set_textured(Some(&BED), object, part, made).unwrap();
    let now = model.objects()[0].shape().parts()[0].clone();
    let volume = now.mesh.signed_volume();
    assert!(volume > 4000.0 + 324.0 && volume < 4400.0, "{volume}");
    // The layer that was baked is there to be painted with again.
    assert_eq!(model.textured(object, part).unwrap(), [3]);
    assert_eq!(
        model.textures(object, part).unwrap().unwrap().layers.len(),
        2
    );
    let area = |kind| -> [f64; 2] {
        let mut out = [0.0; 2];
        for (triangle, _) in now.paint_codes(kind) {
            let [a, b, c] = now.mesh.triangle(triangle as usize);
            let cross = |i: usize, j: usize| {
                f64::from((b[i] - a[i]) * (c[j] - a[j]) - (b[j] - a[j]) * (c[i] - a[i])) / 2.0
            };
            out[0] += cross(0, 1);
            out[1] += cross(1, 2).hypot(cross(2, 0)).hypot(cross(0, 1));
        }
        out
    };
    // Half of the top seen from above; the side's triangle as it was.
    let half = area(PaintKind::Color)[0];
    assert!((half - 200.0).abs() < 4.0, "{half}");
    let side = area(PaintKind::Supports)[1];
    assert!(
        (side - 100.0).abs() < 2.0 || (side - 200.0).abs() < 2.0,
        "{side}"
    );
    // It stands on the bed, and all copies are of the same mesh.
    assert!(
        now.mesh
            .vertices
            .iter()
            .all(|v| v[2] >= 0.0 && v[2] <= 11.0001)
    );
}

/// Bambu Studio knows no texture: neither the layers nor their paint go
/// into its file, what else is painted does (bbs_3mf.cpp l.9326).
#[test]
fn the_file_for_bambu_studio_has_none_of_it() {
    let dir = tempfile::tempdir().unwrap();
    let (mut model, object, part) = block(dir.path());
    let own = layers(&[json!({}), json!({ "slot": 5 })]);
    model.set_textures(Some(&BED), object, part, own).unwrap();
    let up = top(&model, "4");
    for kind in [
        PaintKind::Texture(0),
        PaintKind::Texture(5),
        PaintKind::Supports,
    ] {
        paint(&mut model, object, part, kind, up.clone());
    }
    let path = dir.path().join("bambu.3mf");
    model.save_bambu(&path, &Saving::None, Some(&BED)).unwrap();
    let read = Model::open(&path).unwrap();
    let (object, held) = (read.objects()[0].id(), read.objects()[0].shape());
    let part = held.part_ids()[0];
    assert!(read.textures(object, part).unwrap().is_none());
    assert_eq!(read.textured(object, part).unwrap(), [0u8; 0]);
    let held = &held.parts()[0];
    assert_eq!(held.paint_codes(PaintKind::Supports).len(), up.len());
    // Nor is any of it left in the file under a name not read.
    let file = std::fs::File::open(&path).unwrap();
    let mut file = zip::ZipArchive::new(file).unwrap();
    for at in 0..file.len() {
        let mut entry = file.by_index(at).unwrap();
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut bytes).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        let name = entry.name().unwrap().into_owned();
        assert!(!text.contains("paint_texture"), "{name}");
        assert!(!text.contains("texture_disp"), "{name}");
        assert!(!name.contains("texture_disp"), "{name}");
    }
}

#[test]
fn a_layer_taken_away_takes_its_paint() {
    let dir = tempfile::tempdir().unwrap();
    let (mut model, object, part) = block(dir.path());
    let two = layers(&[json!({}), json!({ "slot": 1 })]);
    model.set_textures(Some(&BED), object, part, two).unwrap();
    let up = top(&model, "4");
    for slot in [0, 1] {
        paint(
            &mut model,
            object,
            part,
            PaintKind::Texture(slot),
            up.clone(),
        );
    }
    let one = layers(&[json!({ "slot": 1 })]);
    model.set_textures(Some(&BED), object, part, one).unwrap();
    assert_eq!(model.textured(object, part).unwrap(), [1]);
    model
        .set_textures(Some(&BED), object, part, Textures::default())
        .unwrap();
    assert_eq!(model.textured(object, part).unwrap(), [0u8; 0]);
    assert!(model.textures(object, part).unwrap().is_none());
}

#[test]
fn what_a_layer_says_is_read_whatever_it_says() {
    let plain = layer_of(&Map::new()).unwrap();
    assert_eq!((plain.depth_mm, plain.tile_mm), (0.4, 12.5));
    let odd = says(json!({
        "depth_mm": 1e300, "tiling_scale": "wide", "offset": [1.0], "tile_method": -3,
        "blend_mode": 77, "midlevel": null, "projection_method": 2,
    }));
    let odd = layer_of(&odd).unwrap();
    assert_eq!(
        (odd.depth_mm, odd.tile_mm, odd.offset),
        (100.0, 12.5, [1.0, 0.0])
    );
    assert!(layer_of(&says(json!({ "projection_method": 5 }))).is_none());
}

#[test]
fn a_part_renamed_or_moved_is_the_one_a_bake_was_begun_on_but_not_one_painted_on() {
    let dir = tempfile::tempdir().unwrap();
    let (mut model, object, part) = block(dir.path());
    model
        .set_textures(Some(&BED), object, part, layers(&[json!({})]))
        .unwrap();
    let codes = top(&model, "4");
    paint(&mut model, object, part, PaintKind::Texture(0), codes);
    let work = model.texturing(object, part).unwrap();
    let still = |model: &Model| model.still_textured_as(object, part, &work).unwrap();
    assert!(still(&model));

    let mut renamed = model.clone();
    renamed.rename(Some(&BED), object, "other").unwrap();
    assert!(still(&renamed));

    let mut painted = model.clone();
    let codes = top(&model, "8");
    paint(&mut painted, object, part, PaintKind::Color, codes);
    assert!(!still(&painted));

    let mut deeper = model.clone();
    let deep = layers(&[json!({ "depth_mm": 2.0 })]);
    deeper.set_textures(Some(&BED), object, part, deep).unwrap();
    assert!(!still(&deeper));
}

/// A part's volume above its own top, left and right of its middle, and in
/// front of it and behind.
fn raised(made: &edge_engine::textured::Textured) -> [f64; 4] {
    let mesh = made.mesh();
    let mut out = [0.0; 4];
    for t in 0..mesh.triangles.len() {
        let [a, b, c] = mesh.triangle(t).map(|v| v.map(f64::from));
        let across = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        if across <= 0.0 {
            continue;
        }
        let high = (a[2] + b[2] + c[2]) / 3.0 - 10.0;
        let middle = [0, 1].map(|k| (a[k] + b[k] + c[k]) / 3.0 - 10.0);
        let volume = high * across / 2.0;
        out[usize::from(middle[0] > 0.0)] += volume;
        out[2 + usize::from(middle[1] > 0.0)] += volume;
    }
    out
}

#[test]
fn an_unwrapped_layer_lies_as_its_pieces_were_laid() {
    let dir = tempfile::tempdir().unwrap();
    let (mut model, object, part) = block(dir.path());
    // The left half of the image is white, and it is as large as the top.
    let half = (0..32 * 32).map(|k| if k % 32 < 16 { 255 } else { 0 });
    let mut own = layers(&[json!({ "projection_method": 3, "tiling_scale": 20.0 })]);
    own.layers[0].image = Some(Arc::new(
        Image::new(32, 32, half.collect()).unwrap().to_png(),
    ));
    model
        .set_textures(Some(&BED), object, part, own.clone())
        .unwrap();
    let codes = top(&model, "4");
    paint(&mut model, object, part, PaintKind::Texture(0), codes);
    let bake = |model: &Model| {
        let work = model.texturing(object, part).unwrap();
        let made = work.bake(&|_| {}, &|| false).unwrap().unwrap();
        (raised(&made), made.relaid)
    };
    let ([left, right, ..], relaid) = bake(&model);
    assert!(!relaid && left > 170.0 && right < 20.0, "{left} {right}");

    // Moved by half its size, a quarter turn on, and both.
    let says = own.layers[0].says.clone();
    let flat = |model: &Model| {
        let work = model.texturing(object, part).unwrap();
        let flat = work.flat(0, &|| false).unwrap().unwrap();
        (flat, work.flat_word(0).unwrap())
    };
    let lay = |model: &mut Model, island: Island| {
        let mut own = own.clone();
        flat(model).0.keep(&mut own.layers[0].says, &[island]);
        model.set_textures(Some(&BED), object, part, own).unwrap();
    };
    let (_, word) = flat(&model);
    let moved = Island {
        shift: [10.0, 0.0],
        ..Island::default()
    };
    lay(&mut model, moved);
    let ([left, right, ..], relaid) = bake(&model);
    assert!(!relaid && left < 20.0 && right > 170.0, "{left} {right}");
    assert_eq!(flat(&model).1, word);
    // Down is to the front of the top, so white is there now, or behind.
    lay(
        &mut model,
        Island {
            turn_deg: 90.0,
            ..Island::default()
        },
    );
    let ([.., front, back], _) = bake(&model);
    assert!(front.min(back) < 20.0 && front.max(back) > 170.0);
    lay(&mut model, moved);

    // Turned on the plate and twice as large it lies as it did: the image
    // goes on for two tiles then, and starts where it did.
    let path = dir.path().join("laid.3mf");
    let copy = model.objects()[0].copies()[0].clone();
    let sized = Transform::scaling(1.5);
    let turned = Transform {
        rows: [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0; 3]],
    };
    let mut other = model.clone();
    other
        .set_transforms(Some(&BED), &[(copy.id(), turned.then(&copy.transform()))])
        .unwrap();
    let ([left, right, ..], relaid) = bake(&other);
    assert!(!relaid && left < 20.0 && right > 170.0, "{left} {right}");
    let mut other = model.clone();
    other
        .set_transforms(Some(&BED), &[(copy.id(), sized.then(&copy.transform()))])
        .unwrap();
    let (larger, _) = flat(&other);
    let mut now = other.textures(object, part).unwrap().unwrap().layers[0]
        .says
        .clone();
    let (islands, how) = larger.settle(&now);
    assert_eq!(how, How::Kept);
    assert!((islands[0].shift[0] - 15.0).abs() < 1e-6, "{islands:?}");
    larger.keep(&mut now, &islands);
    assert!((unwrapped::islands(&now)[0].shift[0] - 15.0).abs() < 1e-6);

    // Corners moved by hand: the white left half is drawn over all.
    let mut hand = own.clone();
    let (now, _) = flat(&model);
    let corners: Vec<(u32, [f64; 2])> = (now.places().iter().enumerate())
        .map(|(k, at)| (k as u32, at.map(|c| c * 0.4 + 1.0)))
        .collect();
    now.move_corners(&mut hand.layers[0].says, &corners);
    now.keep(&mut hand.layers[0].says, &[Island::default()]);
    let mut drawn = model.clone();
    drawn.set_textures(Some(&BED), object, part, hand).unwrap();
    let ([left, right, ..], relaid) = bake(&drawn);
    assert!(!relaid && left > 170.0 && right > 170.0, "{left} {right}");
    let kept = drawn.textures(object, part).unwrap().unwrap();
    assert!(unwrapped::moved(&kept.layers[0].says));
    assert_eq!(flat(&drawn).0.settle(&kept.layers[0].says).1, How::Kept);

    // It is saved with the project.
    model.save(&path, &Saving::None, Some(&BED)).unwrap();
    let read = Model::open(&path).unwrap();
    let (object, part) = {
        let own = &read.objects()[0];
        (own.id(), own.shape().part_ids()[0])
    };
    let work = read.texturing(object, part).unwrap();
    assert_eq!(work.flat_word(0).unwrap(), word);
    let made = work.bake(&|_| {}, &|| false).unwrap().unwrap();
    let [left, right, ..] = raised(&made);
    assert!(!made.relaid && left < 20.0 && right > 170.0);

    // One half of the top painted is another piece: that is laid out by
    // itself, and said. A layout without the word on what it was made for
    // is the reference's, and is taken when it fits.
    let one = top(&read, "4")[..1].to_vec();
    let mut less = read.clone();
    paint(&mut less, object, part, PaintKind::Texture(0), one);
    let work = less.texturing(object, part).unwrap();
    assert_ne!(work.flat_word(0).unwrap(), word);
    let made = work.bake(&|_| {}, &|| false).unwrap().unwrap();
    assert!(made.relaid);
    let mut theirs = says;
    theirs.insert("islands".into(), json!([[10.0, 0.0, 0.0, 1.0]]));
    let flat = read
        .texturing(object, part)
        .unwrap()
        .flat(0, &|| false)
        .unwrap()
        .unwrap();
    assert_eq!(flat.settle(&theirs), (vec![moved], How::Kept));
    theirs.insert(
        "islands".into(),
        json!([[10.0, 0.0, 0.0, 1.0], [0, 0, 0, 1]]),
    );
    assert_eq!(flat.settle(&theirs).1, How::Changed);
}
