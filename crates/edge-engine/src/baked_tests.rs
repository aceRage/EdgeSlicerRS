//! test_fin_bake.cpp, test_fin_walls_bake.cpp, test_brim_fin_bake.cpp and
//! test_stabilizer_bake.cpp: the model afterwards, and what it is sliced into.

use std::collections::BTreeMap;
use std::path::Path;

use edge_config::{Kind, Settings, Vendor};
use edge_mesh::primitives::cuboid;

use super::*;
use crate::Unwatched;
use crate::model::Bed;

const BED: Bed = Bed {
    min: [0.0, 0.0],
    max: [256.0, 256.0],
};
const PART: Bake = Bake {
    what: Baking::Fins,
    apart: false,
    wide: true,
};
const APART: Bake = Bake {
    apart: true,
    ..PART
};
const PILLARS: Bake = Bake {
    what: Baking::Stabilizers,
    ..APART
};

fn x1c(filaments: usize) -> Chosen {
    let profiles = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join("resources/profiles");
    let vendor = Vendor::open(&profiles, "BBL").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let filament = preset(Kind::Filament, "Bambu PLA Basic @BBL X1C");
    Chosen {
        machine: Some(preset(Kind::Machine, "Bambu Lab X1 Carbon 0.4 nozzle")),
        process: Some(preset(Kind::Process, "0.20mm Standard @BBL X1C")),
        filaments: vec![filament; filaments],
    }
}

/// A box about the middle of the bed.
fn block(size: [f32; 3]) -> Model {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("block.stl");
    let mesh = Mesh::from_triangle_soup(cuboid([0.0; 3], size));
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    model.settle(Some(&BED));
    model
}

fn with(more: &str) -> Overrides {
    let brim = r#""brim_type": "no_brim""#;
    Overrides {
        settings: Settings::from_json(&format!("{{{brim}, {more}}}")).unwrap(),
        ..Overrides::default()
    }
}

/// Another copy of the only object, turned by so many degrees about its own
/// middle and as much larger, `over` further along x.
fn copied(model: &mut Model, turn: f64, size: f64, over: f64) {
    let first = model.objects[0].copies[0].clone();
    let copy = ModelCopy {
        id: fresh(),
        ..first.clone()
    };
    let id = copy.id;
    model.objects[0].copies.push(copy);
    let plate = model.plate_of(first.id);
    model.assign(id, plate);
    turned(model, model.objects[0].copies.len() - 1, turn, size, over);
}

/// Turns and sizes a copy so, about its middle on the bed.
fn turned(model: &mut Model, at: usize, turn: f64, size: f64, over: f64) {
    let copy = &model.objects[0].copies[at];
    let [low, high] = copy.reach.unwrap();
    let [x, y] = [0, 1].map(|axis| (low[axis] + high[axis]) / 2.0);
    let (sin, cos) = turn.to_radians().sin_cos();
    let about = Transform {
        rows: [
            [size * cos, size * sin, 0.0],
            [-size * sin, size * cos, 0.0],
            [0.0, 0.0, size],
            [0.0; 3],
        ],
    };
    let local = (copy.local)
        .then(&Transform::translation([-x, -y, -low[2]]))
        .then(&about)
        .then(&Transform::translation([x + over, y, 0.0]));
    let plate = model.plate_of(copy.id);
    model.stand((0, at), plate, local);
}

fn bake(model: &mut Model, how: Bake, overrides: &Overrides) -> Result<BakedInto, String> {
    let object = model.objects[0].id;
    let chosen = x1c(2);
    (model.bake(object, how, true, (&chosen, overrides), &Unwatched)).map_err(|why| why.to_string())
}

/// How much filament the plate's kinds of line take, in mm.
fn laid(model: &Model, overrides: &Overrides) -> BTreeMap<String, f64> {
    let (chosen, plate) = (x1c(2), Some(model.plates[0].id));
    let loaded = model.place_for(plate, &chosen, overrides).unwrap();
    let job = crate::prepare(loaded, &chosen, overrides).unwrap();
    let sliced = crate::slice(job, &Unwatched).unwrap();
    assert!(sliced.conflict.is_none(), "{:?}", sliced.conflict);
    let text = sliced.gcode("2001-01-01 at 00:00:00").unwrap().text;
    let (mut kinds, mut kind) = (BTreeMap::new(), String::new());
    for line in String::from_utf8(text).unwrap().lines() {
        if let Some(name) = line.strip_prefix("; FEATURE: ") {
            name.clone_into(&mut kind);
        } else if ["G1 ", "G2 ", "G3 "].contains(&line.get(..3).unwrap_or(""))
            && (line.contains(" X") || line.contains(" Y"))
        {
            let pushed = (line.split_whitespace()).find_map(|word| word.strip_prefix('E'));
            let pushed: f64 = pushed.and_then(|mm| mm.parse().ok()).unwrap_or(0.0);
            *kinds.entry(kind.clone()).or_default() += pushed.max(0.0);
        }
    }
    kinds
}

fn sum(laid: &BTreeMap<String, f64>, support: bool) -> f64 {
    let of = |(kind, _): &(&String, &f64)| kind.starts_with("Support") == support;
    (laid.iter().filter(of)).map(|(_, pushed)| pushed).sum()
}

/// How much filament a solid of plastic is, in mm.
fn filament(mesh: &Mesh) -> f64 {
    mesh.signed_volume() / (std::f64::consts::PI * 0.875 * 0.875)
}

fn setting(object: &ModelObject, key: &str) -> Option<String> {
    let own = object.settings().into_iter().find(|(own, _)| own == key);
    own.map(|(_, value)| value)
}

/// The box round a part of a copy, on its plate.
fn reach(model: &Model, object: usize, copy: usize, part: usize) -> [[f64; 3]; 2] {
    let object = &model.objects[object];
    let part = &object.shape.parts[part];
    let mut mesh = Mesh::default();
    mesh.append(&part.mesh, &part.transform.then(&object.copies[copy].local));
    let (low, high) = mesh.bounds().unwrap();
    [low.map(f64::from), high.map(f64::from)]
}

const FINS: &str = r#""support_fins": "auto""#;

#[test]
fn fins_become_a_part_that_prints_in_their_place() {
    let fins = with(FINS);
    let mut model = block([6.0, 6.0, 50.0]);
    let live = laid(&model, &fins);
    let made = bake(&mut model, PART, &fins).unwrap();
    let object = &model.objects[0];
    assert_eq!((model.objects.len(), object.shape.parts.len()), (1, 2));
    let part = &object.shape.parts[1];
    assert_eq!(part.name.as_deref(), Some("Fins"));
    assert_eq!((part.kind, part.own_filament), (PartKind::Normal, None));
    assert_eq!(made.part, Some(object.shape.ids[1]));
    assert_eq!((&made.name[..], made.copies.len()), ("Fins", 0));
    let found = made.beside.fins.as_ref().unwrap();
    assert!(found.standing > 0 && found.tines > 0);
    assert_eq!(crate::open_edges(&part.mesh), 0);
    // They stand on the bed on both sides of the post.
    let [low, high] = reach(&model, 0, 0, 1);
    assert!(low[2].abs() < 1e-4 && high[2] < 50.0);
    let [post_low, post_high] = reach(&model, 0, 0, 0);
    assert!(low[0].min(low[1]) < post_low[0].min(post_low[1]) - 2.0);
    assert!(high[0].max(high[1]) > post_high[0].max(post_high[1]) + 2.0);
    // Those that were laid live are off for it, and there is no second set.
    assert_eq!(setting(object, "support_fins").as_deref(), Some("off"));
    assert_eq!(setting(object, "support_fin_walls"), None);
    let baked = laid(&model, &fins);
    assert!(sum(&live, true) > 50.0);
    assert_eq!(sum(&baked, true), 0.0);
    let more = sum(&baked, false) - sum(&live, false);
    let share = more / filament(&model.objects[0].shape.parts[1].mesh);
    assert!((0.85..1.1).contains(&share), "{share}");
    // Nothing is left to bake.
    let off = "support fins, fin walls and brim fins are off for this object";
    assert_eq!(bake(&mut model, PART, &fins).unwrap_err(), off);
}

#[test]
fn an_object_of_its_own_prints_in_the_support_filament() {
    let fins = with(&format!(
        r#"{FINS}, "support_filament": "2", "enable_prime_tower": "0""#
    ));
    let mut model = block([6.0, 6.0, 50.0]);
    let made = bake(&mut model, APART, &fins).unwrap();
    assert_eq!((model.objects.len(), made.part), (2, None));
    let [source, own] = &model.objects[..] else {
        unreachable!()
    };
    assert_eq!((&own.name[..], own.filament), ("block.stl fins", Some(2)));
    assert_eq!(made.copies, [own.copies[0].id]);
    for (key, value) in [
        ("support_fins", "off"),
        ("support_fin_walls", "off"),
        ("brim_fins", "off"),
        ("stabilizer_supports", "off"),
        ("enable_support", "0"),
        ("brim_type", "no_brim"),
        ("layer_height", "0.2"),
    ] {
        assert_eq!(setting(own, key).as_deref(), Some(value), "{key}");
    }
    assert_eq!(setting(source, "support_fins").as_deref(), Some("off"));
    assert_eq!(setting(source, "brim_type"), None);
    assert_eq!(own.layer_height_profile(), None);
    assert_eq!(sum(&laid(&model, &fins), true), 0.0);
}

#[test]
fn layers_of_other_heights_are_kept_for_an_object_of_its_own() {
    let fins = with(FINS);
    let mut model = block([6.0, 6.0, 50.0]);
    let object = model.objects[0].id;
    let profile = vec![0.0, 0.2, 10.0, 0.2, 10.0, 0.1, 50.0, 0.1];
    (model.set_layer_height_profile(Some(&BED), object, Some(profile))).unwrap();
    bake(&mut model, APART, &fins).unwrap();
    let own = model.objects[1].layer_height_profile().unwrap();
    let thin = own.chunks(2).any(|pair| (pair[1] - 0.1).abs() < 1e-6);
    let high = own[own.len() - 2];
    assert!(thin == (high > 10.0) && own.len() >= 4);
}

#[test]
fn what_is_baked_goes_with_an_object_turned_and_made_larger() {
    let fins = with(FINS);
    for how in [PART, APART] {
        let mut model = block([6.0, 6.0, 30.0]);
        turned(&mut model, 0, 30.0, 1.5, 0.0);
        let live = laid(&model, &fins);
        bake(&mut model, how, &fins).unwrap();
        let (object, part) = if how.apart { (1, 0) } else { (0, 1) };
        let [low, high] = reach(&model, object, 0, part);
        // About the middle of the bed still, as the post is.
        let middle = [0, 1].map(|axis| (low[axis] + high[axis]) / 2.0);
        assert!(middle.iter().all(|at| (at - 128.0).abs() < 1.0));
        assert!(low[2].abs() < 1e-4 && high[2] > 5.0);
        let more = sum(&laid(&model, &fins), false) - sum(&live, false);
        let mesh = &model.objects[object].shape.parts[part].mesh;
        // The post is half as large again each way.
        let grown = if how.apart { 1.0 } else { 1.5_f64.powi(3) };
        let share = more / filament(mesh) / grown;
        assert!((0.85..1.1).contains(&share), "{share}");
    }
}

#[test]
fn copies_that_stand_alike_share_what_is_baked_and_others_get_their_own() {
    let fins = with(FINS);
    let mut model = block([6.0, 6.0, 50.0]);
    copied(&mut model, 0.0, 1.0, 60.0);
    assert!(model.bakes_into(model.objects[0].id));
    let mut alike = model.clone();
    bake(&mut alike, APART, &fins).unwrap();
    assert_eq!(alike.objects.len(), 2);
    let [one, other] = [0, 1].map(|copy| reach(&alike, 1, copy, 0));
    assert!((other[0][0] - one[0][0] - 60.0).abs() < 1e-3);
    // Another one lies the other way.
    copied(&mut model, 45.0, 1.0, -60.0);
    assert!(!model.bakes_into(model.objects[0].id));
    assert_eq!(
        bake(&mut model, PART, &fins).unwrap_err(),
        "the object's copies are rotated or scaled differently"
    );
    let made = bake(&mut model, APART, &fins).unwrap();
    let copies: Vec<usize> = (model.objects.iter())
        .map(|object| object.copies.len())
        .collect();
    assert_eq!((copies, made.copies.len()), (vec![3, 2, 1], 3));
    let turned = reach(&model, 2, 0, 0);
    assert!((turned[0][0] + turned[1][0] - 2.0 * 68.0).abs() < 1.0);
    assert_eq!(sum(&laid(&model, &fins), true), 0.0);
}

#[test]
fn a_copy_that_gets_none_does_not_keep_the_others_from_theirs() {
    let pillars = with(r#""stabilizer_supports": "auto""#);
    let mut model = block([6.0, 6.0, 50.0]);
    copied(&mut model, 0.0, 1.0, 60.0);
    // The other one lies on its side.
    let lying = model.objects[0].copies[1].id;
    let [low, high] = model.objects[0].copies[1].reach.unwrap();
    let middle = |axis: usize| (low[axis] + high[axis]) / 2.0;
    let over = Transform {
        rows: [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0], [0.0; 3]],
    };
    let local = (model.objects[0].copies[1].local)
        .then(&Transform::translation([
            -middle(0),
            -middle(1),
            -middle(2),
        ]))
        .then(&over)
        .then(&Transform::translation([middle(0), middle(1), 3.0]));
    let plate = model.plate_of(lying);
    model.stand((0, 1), plate, local);
    let mut flat = model.clone();
    let made = bake(&mut model, PILLARS, &pillars).unwrap();
    assert_eq!((model.objects.len(), made.copies.len()), (2, 1));
    // That one by itself has nothing to be made of.
    let large = flat.objects[0].copies[0].id;
    flat.remove(Some(&BED), &[large]).unwrap();
    assert!(bake(&mut flat, PILLARS, &pillars).is_err());
    assert_eq!(setting(&flat.objects[0], "stabilizer_supports"), None);
}

#[test]
fn what_is_printed_larger_for_its_shrinking_is_not_baked_larger() {
    let slab = || block([40.0, 40.0, 4.0]);
    let brim = r#""brim_fins": "auto""#;
    let large = with(&format!(r#"{brim}, "filament_shrink": ["98%", "98%"]"#));
    for how in [PART, APART] {
        let (mut one, mut other) = (slab(), slab());
        bake(&mut one, how, &with(brim)).unwrap();
        bake(&mut other, how, &large).unwrap();
        let (object, part) = if how.apart { (1, 0) } else { (0, 1) };
        let [one, other] = [one, other].map(|model| reach(&model, object, 0, part));
        // Its feet are of one size, whichever part they stand at.
        for axis in 0..2 {
            assert!((one[0][axis] - other[0][axis]).abs() < 0.2);
            assert!((one[1][axis] - other[1][axis]).abs() < 0.2);
        }
    }
}

#[test]
fn brim_ears_go_with_the_brim_fins_where_that_is_asked_for() {
    let ears = r#""brim_fins": "auto", "brim_type": "brim_ears""#;
    let settings = Settings::from_json(&format!("{{{ears}}}")).unwrap();
    let overrides = Overrides {
        settings,
        ..Overrides::default()
    };
    for off in [true, false] {
        let mut model = block([40.0, 40.0, 4.0]);
        let object = model.objects[0].id;
        let made = model
            .bake(object, PART, off, (&x1c(2), &overrides), &Unwatched)
            .unwrap();
        assert_eq!(made.name, "Brim fins");
        let object = &model.objects[0];
        assert_eq!(setting(object, "brim_fins").as_deref(), Some("off"));
        let brim = setting(object, "brim_type");
        assert_eq!(brim.as_deref(), off.then_some("no_brim"));
    }
}

#[test]
fn stabilizers_are_solid_and_print_beside_the_part() {
    let pillars = with(r#""stabilizer_supports": "auto""#);
    let mut model = block([6.0, 6.0, 60.0]);
    let live = laid(&model, &pillars);
    bake(&mut model, PILLARS, &pillars).unwrap();
    let own = &model.objects[1];
    assert_eq!(own.name, "block.stl stabilizers");
    assert_eq!(setting(own, "wall_loops").as_deref(), Some("3"));
    let density = setting(own, "sparse_infill_density");
    assert_eq!(density.as_deref(), Some("100%"));
    let source = setting(&model.objects[0], "stabilizer_supports");
    assert_eq!(source.as_deref(), Some("off"));
    let baked = laid(&model, &pillars);
    let more = sum(&baked, false) - sum(&live, false);
    assert_eq!(sum(&baked, true), 0.0);
    let share = more / sum(&live, true);
    assert!((0.8..1.2).contains(&share), "{share}");
    // As a part it has them of its own.
    let mut model = block([6.0, 6.0, 60.0]);
    let how = Bake {
        apart: false,
        ..PILLARS
    };
    let made = bake(&mut model, how, &pillars).unwrap();
    let object = &model.objects[0];
    assert_eq!(made.part, Some(object.shape.ids[1]));
    let own = object.shape.parts[1].kept.as_ref().unwrap().settings();
    assert!(own.contains(&("wall_loops".into(), "3".into())));
    assert_eq!(object.shape.parts[1].name.as_deref(), Some("Stabilizers"));
}

#[test]
fn it_is_refused_where_there_is_nothing_to_bake() {
    let raft = with(&format!(r#"{FINS}, "raft_layers": "2""#));
    let mut model = block([6.0, 6.0, 50.0]);
    let before = model.clone();
    let why = bake(&mut model, PART, &raft).unwrap_err();
    assert_eq!(why, "objects printed on a raft are not supported");
    assert_eq!(model.objects[0].settings(), before.objects[0].settings());
    assert_eq!(model.objects[0].shape.parts.len(), 1);
    let off = "side stabilizers are off for this object";
    assert_eq!(bake(&mut model, PILLARS, &with(FINS)).unwrap_err(), off);
    // One that is not on the plate is no reason to bake nothing.
    let copy = model.objects[0].copies[0].id;
    model.set_printable(Some(&BED), &[copy], false).unwrap();
    assert!(bake(&mut model, PART, &with(FINS)).is_ok());
}
