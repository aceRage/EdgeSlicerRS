//! Objects with layers nothing is laid on (GCode.cpp
//! `collect_layers_to_print`). Each case was sliced by the reference as
//! well, which finds the same but for the distance over a raft.

use std::path::{Path, PathBuf};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Bed, Chosen, Model, Overrides, Sliced, Unwatched};
use edge_mesh::{Mesh, primitives::cuboid};

const BED: Bed = Bed {
    min: [0.5, 1.0],
    max: [256.0, 256.0],
};

const REFUSED: &str = "One object has empty initial layer and can't be printed. Please Cut the \
                       bottom or enable supports.";

type Soup = Vec<[[f32; 3]; 3]>;

/// An outline cut into `triangles`, drawn out from `from` to `to`; `turn`
/// puts a point of it in space.
fn prism(
    outline: &[[f32; 2]],
    triangles: &[[usize; 3]],
    [from, to]: [f32; 2],
    turn: impl Fn([f32; 2], f32) -> [f32; 3],
) -> Soup {
    let mut soup = Soup::new();
    for [a, b, c] in triangles {
        let [a, b, c] = [outline[*a], outline[*b], outline[*c]];
        soup.push([turn(a, from), turn(c, from), turn(b, from)]);
        soup.push([turn(a, to), turn(b, to), turn(c, to)]);
    }
    for at in 0..outline.len() {
        let (a, b) = (outline[at], outline[(at + 1) % outline.len()]);
        soup.push([turn(a, from), turn(b, from), turn(b, to)]);
        soup.push([turn(a, from), turn(b, to), turn(a, to)]);
    }
    soup
}

/// A block 12 mm across and 2 high about `x`, 1 mm over the bed on a foot
/// `wide` across. All of one piece.
fn footed([x, y]: [f32; 2], wide: f32) -> Soup {
    let foot = wide / 2.0;
    let outline = [
        [-foot, 0.0],
        [foot, 0.0],
        [foot, 1.0],
        [6.0, 1.0],
        [6.0, 3.0],
        [-6.0, 3.0],
        [-6.0, 1.0],
        [-foot, 1.0],
    ];
    let triangles = [
        [0, 1, 2],
        [0, 2, 7],
        [7, 2, 4],
        [2, 3, 4],
        [7, 4, 5],
        [7, 5, 6],
    ];
    // Seen from the front, so drawn out towards it.
    prism(
        &outline,
        &triangles,
        [-y - 12.0, -y],
        |[across, up], out| [x + across, -out, up],
    )
}

/// A corner of two arms, 40 mm long and 5 wide, from 100, 100.
fn corner() -> Soup {
    let outline = [
        [100.0, 100.0],
        [140.0, 100.0],
        [140.0, 105.0],
        [105.0, 105.0],
        [105.0, 140.0],
        [100.0, 140.0],
    ];
    let triangles = [[0, 1, 2], [0, 2, 3], [0, 3, 4], [0, 4, 5]];
    prism(&outline, &triangles, [0.0, 2.0], |[x, y], z| [x, y, z])
}

fn block(low: [f32; 3], high: [f32; 3]) -> Soup {
    cuboid(low, high).into_iter().collect()
}

/// One object of all `soups`, or one of each.
fn sliced(soups: &[Soup], apart: bool, more: &str) -> Result<Sliced, String> {
    let profiles: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join("resources/profiles");
    let vendor = Vendor::open(&profiles, "Snapmaker").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let chosen = Chosen {
        machine: Some(preset(Kind::Machine, "Snapmaker U1 (0.4 nozzle)")),
        process: Some(preset(
            Kind::Process,
            "0.20mm Standard @Snapmaker U1 (0.4 nozzle)",
        )),
        filaments: vec![preset(Kind::Filament, "Generic PLA @U1 0.4 nozzle")],
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("thing.stl");
    let mesh = Mesh::from_triangle_soup(soups.concat());
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    if apart {
        let object = model.objects()[0].id();
        model.split_to_objects(Some(&BED), object).unwrap();
        assert_eq!(model.objects().len(), soups.len());
    }
    let mut settings = Settings::from_json(
        r#"{"wall_generator": "classic", "detect_thin_wall": "0", "layer_height": "0.2",
            "initial_layer_print_height": "0.2", "enable_prime_tower": "0"}"#,
    )
    .unwrap();
    settings.overlay(&Settings::from_json(more).unwrap());
    let overrides = Overrides {
        settings,
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).unwrap(), &chosen, &overrides).unwrap();
    edge_engine::slice(job, &Unwatched).map_err(|failure| failure.to_string())
}

fn gaps(sliced: Result<Sliced, String>) -> Vec<(f64, f64)> {
    let round = |height: f64| (height * 100.0).round() / 100.0;
    (sliced.unwrap().empty_layers.iter())
        .flat_map(|own| &own.gaps)
        .map(|(from, to)| (round(*from), round(*to)))
        .collect()
}

#[test]
fn an_object_with_nothing_on_its_first_layer_is_refused() {
    let thin = [footed([120.0, 100.0], 0.2)];
    for more in [
        "{}",
        r#"{"brim_type": "outer_only", "brim_width": "4"}"#,
        r#"{"spiral_mode": "1"}"#,
        r#"{"enable_support": "1", "support_type": "normal(manual)"}"#,
    ] {
        let said = sliced(&thin, false, more).err().expect(more);
        assert!(said.starts_with(REFUSED), "{more}: {said}");
        assert!(said.contains("thing"), "{more}: {said}");
        assert!(said.contains("bed contact (about 0.20 mm wide)"), "{said}");
    }
    // Whatever puts something there helps.
    for more in [
        r#"{"wall_generator": "arachne"}"#,
        r#"{"detect_thin_wall": "1"}"#,
        r#"{"enable_support": "1", "support_type": "normal(auto)"}"#,
    ] {
        assert_eq!(gaps(sliced(&thin, false, more)), [], "{more}");
    }
    // A foot wide enough, until it is compensated away.
    let wide = [footed([120.0, 100.0], 1.0)];
    assert_eq!(gaps(sliced(&wide, false, "{}")), []);
    let less = r#"{"xy_contour_compensation": "-0.5"}"#;
    let said = sliced(&wide, false, less).err().unwrap();
    assert!(said.starts_with(REFUSED), "{said}");
}

#[test]
fn every_object_is_looked_at_by_itself() {
    let good = block([100.0, 100.0, 0.0], [112.0, 112.0, 2.0]);
    for order in ["by layer", "by object"] {
        let more = format!(r#"{{"print_sequence": "{order}"}}"#);
        let beside = [good.clone(), footed([200.0, 100.0], 0.2)];
        let said = sliced(&beside, true, &more).err().expect(order);
        assert_eq!(said.matches("prints nothing").count(), 1, "{said}");
        // Of one object the other part stands on the bed.
        assert_eq!(gaps(sliced(&beside, false, &more)), []);
    }
    // In the corner of another, whose bounds hold it.
    let said = sliced(&[corner(), footed([125.0, 115.0], 0.2)], true, "{}");
    assert!(said.err().unwrap().starts_with(REFUSED));
    let stands = block([112.0, 112.0, 0.0], [130.0, 130.0, 2.0]);
    assert_eq!(gaps(sliced(&[corner(), stands], true, "{}")), []);
}

#[test]
fn a_part_over_the_bed_is_none_of_it_and_a_gap_is_said() {
    let low = block([100.0, 100.0, 0.0], [112.0, 112.0, 2.0]);
    let over = |by: f32| block([100.0, 100.0, 2.0 + by], [112.0, 112.0, 4.0 + by]);
    let beside = block([120.0, 100.0, 1.0], [132.0, 112.0, 2.0]);
    assert_eq!(gaps(sliced(&[low.clone(), beside], false, "{}")), []);
    // As much as supports keep open, in whole layers, passes.
    let keeps = |distance: &str| format!(r#"{{"support_top_z_distance": "{distance}"}}"#);
    let two = [low.clone(), over(0.4)];
    assert_eq!(gaps(sliced(&two, false, &keeps("0.2"))), [(2.0, 2.6)]);
    assert_eq!(gaps(sliced(&two, false, &keeps("0.3"))), []);
    let one = [low.clone(), over(0.2)];
    assert_eq!(gaps(sliced(&one, false, &keeps("0.2"))), []);
    assert_eq!(gaps(sliced(&one, false, &keeps("0"))), [(2.0, 2.4)]);
    let held = r#"{"enable_support": "1", "support_type": "normal(auto)"}"#;
    assert_eq!(gaps(sliced(&[low.clone(), over(2.0)], false, held)), []);
    // Nor is it a gap where another part of the object prints beside it.
    let tall = block([130.0, 100.0, 0.0], [142.0, 112.0, 6.0]);
    let said = sliced(&[low, over(2.0), tall], false, "{}").unwrap();
    assert_eq!(said.empty_layers, []);
    let gone = sliced(
        &[footed([120.0, 100.0], 0.2)],
        false,
        r#"{"raft_layers": "2"}"#,
    )
    .unwrap();
    assert_eq!(gone.empty_layers.len(), 1);
    let said = gone.empty_layers[0].to_string();
    assert!(
        said.contains("\nObject: thing.stl\nMaybe parts of"),
        "{said}"
    );
}

/// The reference refuses the second and third.
#[test]
fn a_raft_may_leave_whole_layers_open() {
    let low = [block([100.0, 100.0, 0.0], [112.0, 112.0, 2.0])];
    for distance in ["0.1", "0.3", "0.5"] {
        let more = format!(r#"{{"raft_layers": "2", "raft_contact_distance": "{distance}"}}"#);
        assert_eq!(gaps(sliced(&low, false, &more)), [], "{distance}");
    }
    // One higher up is a gap all the same.
    let two = [
        low[0].clone(),
        block([100.0, 100.0, 2.2], [112.0, 112.0, 4.0]),
    ];
    let more = r#"{"raft_layers": "2", "support_top_z_distance": "0", "support_bottom_z_distance": "0.2"}"#;
    assert_eq!(gaps(sliced(&two, false, more)).len(), 1);
}

/// The features named on each layer from `from` up to the next two.
fn features(sliced: &Sliced, from: f64) -> Vec<Vec<String>> {
    let file = sliced.gcode("1970-01-01 at 00:00:01 UTC").unwrap();
    let text = String::from_utf8(file.text).unwrap();
    let mut layers: Vec<(f64, Vec<String>)> = Vec::new();
    for line in text.lines() {
        if let Some(z) = line.strip_prefix(";Z:") {
            layers.push((z.parse().unwrap(), Vec::new()));
        } else if let Some(name) = line.strip_prefix(";TYPE:")
            && let Some((_, named)) = layers.last_mut()
        {
            named.push(name.to_owned());
        }
    }
    (layers.into_iter())
        .filter(|(z, _)| *z > from)
        .map(|(_, named)| named)
        .take(2)
        .collect()
}

#[test]
fn a_layer_with_nothing_under_it_but_supports_hangs_all_round() {
    let low = block([100.0, 100.0, 0.0], [112.0, 112.0, 2.0]);
    let over = block([100.0, 100.0, 4.0], [112.0, 112.0, 6.0]);
    let held = r#"{"enable_support": "1", "support_type": "normal(auto)"}"#;
    let made = sliced(&[low.clone(), over.clone()], false, held).unwrap();
    let [first, second] = &features(&made, 4.1)[..] else {
        panic!("two layers")
    };
    let has = |named: &[String], what: &str| named.iter().any(|name| name == what);
    assert!(has(first, "Overhang wall"), "{first:?}");
    assert!(!has(first, "Outer wall"), "{first:?}");
    assert!(!has(first, "Inner wall"), "{first:?}");
    assert!(!has(second, "Overhang wall"), "{second:?}");
    // As over a layer that has something elsewhere.
    let tall = block([130.0, 100.0, 0.0], [142.0, 112.0, 6.0]);
    let beside = sliced(&[low.clone(), over, tall], false, held).unwrap();
    assert!(has(&features(&beside, 4.1)[0], "Overhang wall"));
    // Not on the bed, nor on a raft.
    for more in ["{}", r#"{"raft_layers": "2"}"#] {
        let made = sliced(std::slice::from_ref(&low), false, more).unwrap();
        for named in features(&made, 0.0) {
            assert!(!has(&named, "Overhang wall"), "{more}: {named:?}");
        }
    }
}
