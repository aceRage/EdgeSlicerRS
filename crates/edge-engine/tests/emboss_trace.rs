//! A traced picture in an object: its levels stand together, are changed
//! together, and come back from a project.

use std::path::Path;

use edge_engine::{
    Bed, Model, PartKind, Saving,
    emboss::{EmbossPart, trace::level_part},
};
use edge_mesh::{Mesh, primitives::cuboid};
use edge_outline::levels::{self, Kept, Settings};
use edge_outline::picture::Picture;
use edge_outline::trace::{Params, trace};

const BED: Bed = Bed {
    min: [0.0, 0.0],
    max: [200.0, 200.0],
};
const GROUP: &str = "00112233445566aa";

/// A red square at the top left and a blue one at the bottom right.
fn picture() -> Picture {
    let rgba = (0..100 * 100).flat_map(|i| {
        let (x, y) = (i % 100, i / 100);
        if (10..40).contains(&x) && (10..40).contains(&y) {
            [220, 20, 20, 255]
        } else if (50..90).contains(&x) && (50..90).contains(&y) {
            [20, 40, 220, 255]
        } else {
            [255u8; 4]
        }
    });
    Picture::new(100, 100, rgba.collect()).unwrap()
}

fn settings(colours: usize, width: f64) -> Settings {
    Settings {
        trace: Params {
            colours,
            width,
            ..Params::default()
        },
        ..Settings::default()
    }
}

fn made(settings: &Settings, kinds: &[PartKind], filaments: &[usize]) -> Vec<EmbossPart> {
    let picture = picture();
    let traced = trace(&picture, &settings.trace).unwrap();
    let png = picture.small_png(1024, 1 << 20).unwrap();
    let parts = levels::parts(&traced, settings, GROUP, &png);
    (parts.iter().enumerate())
        .map(|(at, level)| {
            let name = levels::part_name("logo", at, parts.len());
            let kind = kinds.get(at).copied().unwrap_or(PartKind::Normal);
            let filament = filaments.get(at).copied();
            level_part(level, (GROUP, at), name, kind, None, filament).unwrap()
        })
        .collect()
}

/// A 40 mm cube with the trace on its top: the object and the levels.
fn on_a_cube(dir: &Path) -> (Model, u64, Vec<u64>) {
    let path = dir.join("cube.stl");
    let cube = Mesh::from_triangle_soup(cuboid([0.0; 3], [40.0; 3]));
    std::fs::write(&path, edge_mesh::stl::to_binary(&cube)).unwrap();
    let mut model = Model::open(&path).unwrap();
    model.add_plate(Some(&BED)).unwrap();
    let object = model.objects()[0].id();
    let copy = model.objects()[0].copies()[0].id();
    let [low, high] = model.in_scene(Some(&BED), copy).unwrap().1.unwrap();
    let top = [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0, high[2]];
    let hit = Some((top, [0.0, 0.0, 1.0]));
    let parts = made(&settings(3, 20.0), &[], &[1, 2]);
    let ids = model
        .add_emboss_parts(
            Some(&BED),
            object,
            copy,
            hit,
            None,
            None,
            PartKind::Normal,
            parts,
        )
        .unwrap();
    (model, object, ids)
}

/// The box round a part in its object, across.
fn across(model: &Model, part: u64) -> [[f64; 2]; 2] {
    let shape = model.objects()[0].shape();
    let index = shape.part_ids().iter().position(|id| *id == part).unwrap();
    let held = &shape.parts()[index];
    let mut placed = Mesh::default();
    placed.append(&held.mesh, &held.transform);
    let (low, high) = placed.bounds().unwrap();
    [low, high].map(|at| [f64::from(at[0]), f64::from(at[1])])
}

/// How far the middle of one is from the middle of another.
fn apart(model: &Model, a: u64, b: u64) -> [f64; 2] {
    let [a, b] = [a, b].map(|part| {
        let [low, high] = across(model, part);
        [0, 1].map(|k| (low[k] + high[k]) / 2.0)
    });
    [b[0] - a[0], b[1] - a[1]]
}

fn near(found: [f64; 2], wanted: [f64; 2]) {
    assert!(
        (0..2).all(|k| (found[k] - wanted[k]).abs() < 0.1),
        "{found:?} for {wanted:?}"
    );
}

#[test]
fn levels_are_changed_together() {
    let dir = tempfile::tempdir().unwrap();
    let (mut model, object, ids) = on_a_cube(dir.path());
    let levels = model.trace_of(object, ids[1]).unwrap();
    let told: Vec<_> = levels.iter().map(|l| (l.id, l.kept.level)).collect();
    assert_eq!(told, [(ids[0], 0), (ids[1], 1)]);
    // The blue one's middle is 45 of 100 points further right and down.
    let first_is_red = levels[0].kept.colour[0] > 128;
    let sign = if first_is_red { 1.0 } else { -1.0 };
    near(apart(&model, ids[0], ids[1]), [9.0 * sign, -9.0 * sign]);
    let cube = model.objects()[0].shape().part_ids()[0];
    assert!(model.trace_of(object, cube).unwrap().is_empty());
    assert!(model.trace_picture(object, ids[1]).unwrap().is_some());

    // Twice as large, one colour more: the white ground.
    let mut more = settings(3, 40.0);
    more.trace.remove_background = false;
    let seats = model.trace_seats(object, ids[0], 3).unwrap();
    let kinds: Vec<_> = seats.iter().map(|(_, kind)| *kind).collect();
    assert_eq!(seats[2].0, None);
    let now = model
        .set_trace(Some(&BED), object, ids[0], made(&more, &kinds, &[2, 1, 3]))
        .unwrap();
    assert_eq!(now[..2], ids[..]);
    assert_eq!(model.objects()[0].shape().parts().len(), 4);
    near(apart(&model, now[0], now[1]), [18.0 * sign, -18.0 * sign]);
    // Still in the middle of the cube, all of the picture now.
    near(apart(&model, cube, now[2]), [0.0, 0.0]);
    let of: Vec<_> = (model.trace_of(object, now[0]).unwrap().iter())
        .map(|level| level.filament)
        .collect();
    assert_eq!(of, [2, 1, 3]);

    // Fewer: those left over go.
    let one = settings(1, 40.0);
    let now = model
        .set_trace(Some(&BED), object, now[2], made(&one, &kinds, &[]))
        .unwrap();
    assert_eq!((now[0], now.len()), (ids[0], 1));
    assert_eq!(model.objects()[0].shape().parts().len(), 2);
    assert!(model.trace_seats(object, cube, 1).is_err());
}

#[test]
fn a_trace_comes_back_from_a_project() {
    let dir = tempfile::tempdir().unwrap();
    let (model, _, _) = on_a_cube(dir.path());
    let path = dir.path().join("traced.3mf");
    model.save(&path, &Saving::None, Some(&BED)).unwrap();
    let model = Model::open(&path).unwrap();
    let object = &model.objects()[0];
    let levels = model
        .trace_of(object.id(), object.shape().part_ids()[2])
        .unwrap();
    assert_eq!(levels.len(), 2);
    assert_eq!(levels[0].kept.settings, settings(3, 20.0));
    assert_eq!(levels[0].kept.group, GROUP);
    let svg = model.svg_of(object.id(), levels[0].id).unwrap().unwrap();
    let entry = svg.shape.svg_path_in_3mf.clone().unwrap();
    assert!(
        entry.starts_with(&format!("3D/imagetrace_{GROUP}_1_")),
        "{entry}"
    );
    let png = model.trace_picture(object.id(), levels[1].id).unwrap();
    assert_eq!(Picture::read(&png.unwrap()).unwrap(), picture());
    assert!(Kept::read(&svg.data).unwrap().picture.is_empty());
}

#[test]
fn a_level_does_not_follow_the_ones_beside_it() {
    let dir = tempfile::tempdir().unwrap();
    let (model, object, ids) = on_a_cube(dir.path());
    let frame = model.emboss_frame(object, ids[0]).unwrap();
    // The cube alone, whatever level asks.
    let key = |part| model.emboss_surface_key(object, part, &frame).unwrap();
    assert_eq!(key(Some(ids[0])), key(Some(ids[1])));
    assert_ne!(key(Some(ids[0])), key(None));
}
