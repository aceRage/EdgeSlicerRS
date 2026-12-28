//! Plates with something only one nozzle of a Bambu Lab H2D reaches: the
//! left one prints 0 to 325 mm across the bed and 320 mm high, the right
//! one 25 to 350 mm and 325 mm high. Read back from the finished G-code:
//! whatever the plate, no move is given to a nozzle outside its reach.

use std::path::{Path, PathBuf};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Chosen, Model, Overrides, Unwatched};
use edge_mesh::{Mesh, primitives::cuboid};

type Block = ([f32; 3], [f32; 3], usize);

fn reference(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(path)
}

/// The blocks (one corner, the other, the filament from 1) as parts of one
/// object, where they are.
fn blocks(dir: &Path, blocks: &[Block]) -> Model {
    let soup = (blocks.iter()).flat_map(|(low, high, _)| cuboid(*low, *high));
    let path = dir.join("blocks.stl");
    let mesh = Mesh::from_triangle_soup(soup);
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    if blocks.len() > 1 {
        model.split_to_parts(None, object).unwrap();
    }
    let shape = model.objects()[0].shape().clone();
    assert_eq!(shape.parts().len(), blocks.len());
    for (at, part) in shape.parts().iter().enumerate() {
        let low = (part.mesh.vertices.iter())
            .map(|vertex| part.transform.apply(vertex.map(f64::from)))
            .fold([f64::INFINITY; 3], |a, b| {
                [a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])]
            });
        // Told apart by where they stand among each other.
        let first = (shape.parts().iter())
            .flat_map(|part| {
                (part.mesh.vertices.iter())
                    .map(|vertex| part.transform.apply(vertex.map(f64::from))[0])
                    .collect::<Vec<_>>()
            })
            .fold(f64::INFINITY, f64::min);
        let start = blocks.iter().map(|b| b.0[0]).fold(f32::INFINITY, f32::min);
        let own = (blocks.iter())
            .find(|(own, ..)| {
                (f64::from(own[0] - start) - (low[0] - first)).abs() < 0.01
                    && (f64::from(own[2]) - low[2]).abs() < 0.01
            })
            .unwrap();
        model
            .set_part_filament(None, object, &[shape.part_ids()[at]], Some(own.2))
            .unwrap();
    }
    model
}

fn sliced(model: &Model, filaments: usize, set: &str) -> Result<String, String> {
    said(model, filaments, set).map(|(text, _)| text)
}

/// The plate made ready to slice.
fn ready(model: &Model, filaments: usize, set: &str) -> Result<edge_engine::Job, String> {
    let vendor = Vendor::open(&reference("resources/profiles"), "BBL").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let chosen = Chosen {
        machine: Some(preset(Kind::Machine, "Bambu Lab H2D 0.4 nozzle")),
        process: Some(preset(Kind::Process, "0.20mm Standard @BBL H2D")),
        filaments: vec![preset(Kind::Filament, "Bambu PLA Basic @BBL H2D"); filaments],
    };
    let mut settings = Settings::from_json(
        r##"{"filament_colour": ["#FF0000", "#00FF00"], "flush_multiplier": ["1"],
            "flush_volumes_matrix": ["0", "200", "200", "0"],
            "wipe_tower_x": ["150"], "wipe_tower_y": ["250"]}"##,
    )
    .unwrap();
    settings.overlay(&Settings::from_json(set).unwrap());
    let overrides = Overrides {
        settings,
        profiles: Some(reference("resources/profiles")),
        ..Overrides::default()
    };
    edge_engine::prepare(model.place(None).unwrap(), &chosen, &overrides)
        .map_err(|error| error.to_string())
}

/// The file, and what is said of the plate.
fn said(model: &Model, filaments: usize, set: &str) -> Result<(String, Vec<String>), String> {
    let job = ready(model, filaments, set)?;
    let sliced = edge_engine::slice(job, &Unwatched).map_err(|error| error.to_string())?;
    let written = sliced
        .gcode("2001-01-01 at 00:00:00")
        .map_err(|error| error.to_string())?;
    let told = (sliced.warnings.iter())
        .map(|warning| warning.said_in(&str::to_owned))
        .collect();
    Ok((String::from_utf8(written.text).unwrap(), told))
}

/// Each filament's nozzle by the file, and how far across the bed it
/// prints the part.
struct Read {
    map: Vec<usize>,
    across: Vec<Option<[f64; 2]>>,
}

/// Reads a file back, and checks every move of the print but those of the
/// printer's own change G-code against the reach of the nozzle that makes
/// it.
fn read(text: &str) -> Read {
    let map: Vec<usize> = (text.lines())
        .find_map(|line| line.strip_prefix("; filament_map = "))
        .unwrap()
        .split([',', ';'])
        .map(|own| own.trim().parse().unwrap())
        .collect();
    let mut read = Read {
        across: vec![None; map.len()],
        map,
    };
    let (mut tool, mut at, mut changing, mut printing) = (0, [0.0_f64; 3], false, false);
    let (mut tower, mut moves, mut changed) = (false, 0, false);
    for line in text.lines() {
        printing |= line.starts_with("; CHANGE_LAYER");
        if line.starts_with("; MACHINE_END_GCODE_START") {
            break;
        }
        if let Some(feature) = line.strip_prefix("; FEATURE: ") {
            tower = feature.contains("ower");
        }
        // The change's own code ends with the first move across the bed.
        changing |= line.starts_with("M620 S");
        changed |= line.starts_with("M621 S");
        let mut words = line.split(';').next().unwrap().split_whitespace();
        let Some(command) = words.next() else {
            continue;
        };
        if let Some(own) = command.strip_prefix('T').and_then(|own| own.parse().ok())
            && own < read.map.len()
        {
            tool = own;
        }
        if !["G0", "G1", "G2", "G3"].contains(&command) {
            continue;
        }
        if changed && line.contains(" X") {
            (changing, changed) = (false, false);
        }
        let (mut goes, mut lays) = (false, false);
        for word in words {
            let Ok(value) = word[1..].parse::<f64>() else {
                continue;
            };
            match &word[..1] {
                "X" => (at[0], goes) = (value, true),
                "Y" => (at[1], goes) = (value, true),
                "Z" => at[2] = value,
                "E" => lays = value > 0.0,
                _ => {}
            }
        }
        if !printing || changing || !goes {
            continue;
        }
        moves += 1;
        let (low, high, tall) = match read.map[tool] {
            1 => (0.0, 325.0, 320.0),
            _ => (25.0, 350.0, 325.0),
        };
        assert!(
            (low..=high).contains(&at[0]) && (!lays || at[2] <= tall + 0.01),
            "filament {} on nozzle {} at {at:?}: {line}",
            tool + 1,
            read.map[tool]
        );
        if lays && !tower {
            let [a, b] = read.across[tool].unwrap_or([at[0]; 2]);
            read.across[tool] = Some([a.min(at[0]), b.max(at[0])]);
        }
    }
    assert!(moves > 100);
    read
}

const LEFT: Block = ([4.0, 150.0, 0.0], [20.0, 166.0, 1.0], 1);
const MIDDLE: Block = ([100.0, 150.0, 0.0], [116.0, 166.0, 1.0], 2);
const RIGHT: Block = ([330.0, 150.0, 0.0], [346.0, 166.0, 1.0], 1);

fn of(block: Block, filament: usize) -> Block {
    (block.0, block.1, filament)
}

#[test]
fn a_part_at_an_edge_goes_to_the_nozzle_that_reaches_it() {
    let dir = tempfile::tempdir().unwrap();
    let map = |parts: &[Block]| {
        let text = sliced(&blocks(dir.path(), parts), 2, "{}").unwrap();
        let read = read(&text);
        for (block, across) in parts
            .iter()
            .map(|own| (own, read.across[own.2 - 1].unwrap()))
        {
            assert!(across[0] < f64::from(block.0[0]) + 0.3, "{across:?}");
        }
        read.map
    };
    // Whichever filament it is, and with a part at either edge both.
    assert_eq!(map(&[LEFT, MIDDLE]), [1, 2]);
    assert_eq!(map(&[of(LEFT, 2), of(MIDDLE, 1)]), [2, 1]);
    assert_eq!(map(&[RIGHT, MIDDLE]), [2, 1]);
    assert_eq!(map(&[of(RIGHT, 2), of(MIDDLE, 1)]), [1, 2]);
    assert_eq!(map(&[of(LEFT, 2), RIGHT]), [2, 1]);
    // One filament alone goes to the main nozzle, the right one, but where
    // that does not reach.
    assert_eq!(map(&[of(MIDDLE, 1)])[0], 2);
    assert_eq!(map(&[LEFT])[0], 1);
}

#[test]
fn a_filament_at_both_edges_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let said = sliced(&blocks(dir.path(), &[LEFT, RIGHT, MIDDLE]), 2, "{}").unwrap_err();
    assert!(
        said.starts_with("No nozzle can print everything filament 1 is used for"),
        "{said}"
    );
}

#[test]
fn a_map_set_by_hand_is_held_to_the_reach_too() {
    let dir = tempfile::tempdir().unwrap();
    let model = blocks(dir.path(), &[LEFT, MIDDLE]);
    let by_hand = |map: &str| {
        let set = format!(r#"{{"filament_map_mode": "Manual", "filament_map": [{map}]}}"#);
        sliced(&model, 2, &set)
    };
    assert_eq!(read(&by_hand(r#""1", "2""#).unwrap()).map, [1, 2]);
    let said = by_hand(r#""2", "1""#).unwrap_err();
    assert!(
        said.starts_with("Filament 1 is assigned to the right nozzle, but object 1 is outside"),
        "{said}"
    );
}

/// What a plate's filaments are kept off by before it is sliced is what its
/// slice refuses, in the same words, whichever way they are arranged.
#[test]
fn an_arrangement_is_kept_off_what_its_slice_refuses() {
    let dir = tempfile::tempdir().unwrap();
    let sets = |found: &edge_engine::KeptOff| {
        [0, 1].map(|side| found.off[side].iter().copied().collect::<Vec<_>>())
    };
    type Plate<'a> = (&'a [Block], [&'a [usize]; 2]);
    let plates: [Plate; 5] = [
        (&[LEFT, MIDDLE], [&[], &[1]]),
        (&[of(RIGHT, 2), of(MIDDLE, 1)], [&[2], &[]]),
        (&[LEFT, of(RIGHT, 2)], [&[2], &[1]]),
        // Out of reach of both: neither is better.
        (&[LEFT, RIGHT, MIDDLE], [&[], &[]]),
        (&[of(MIDDLE, 1), MIDDLE], [&[], &[]]),
    ];
    for (parts, off) in plates {
        let model = blocks(dir.path(), parts);
        let found = edge_engine::kept_off(ready(&model, 2, "{}").unwrap()).unwrap();
        assert_eq!(sets(&found), off.map(<[usize]>::to_vec), "{parts:?}");
        for map in [[1, 1], [1, 2], [2, 1], [2, 2]] {
            let set = format!(
                r#"{{"filament_map_mode": "Manual", "filament_map": ["{}", "{}"]}}"#,
                map[0], map[1]
            );
            let refused =
                (found.filaments.iter()).find_map(|own| found.refused[map[own - 1] - 1].get(own));
            match (sliced(&model, 2, &set), refused) {
                (Ok(text), None) => {
                    let laid = read(&text).map;
                    for own in &found.filaments {
                        assert_eq!(laid[own - 1], map[own - 1], "{parts:?} {map:?}");
                    }
                }
                (Err(said), Some(_)) => {
                    let any = (found.filaments.iter())
                        .filter_map(|own| found.refused[map[own - 1] - 1].get(own))
                        .any(|refused| said == format!("{refused}; no G-code was written"));
                    assert!(any, "{parts:?} {map:?}: {said}");
                }
                (sliced, refused) => {
                    panic!("{parts:?} {map:?}: {refused:?}, but {:?}", sliced.err())
                }
            }
        }
    }
}

/// A roof on a post just inside of what the right (`left`) or the left
/// nozzle reaches, whose supports stick out of it, in filament 1.
fn roof(left: bool) -> [Block; 2] {
    match left {
        true => [
            ([44.0, 150.0, 0.0], [50.0, 166.0, 5.0], 1),
            ([25.3, 150.5, 4.0], [49.0, 165.5, 5.2], 1),
        ],
        false => [
            ([300.0, 150.0, 0.0], [306.0, 166.0, 5.0], 1),
            ([301.0, 150.5, 4.0], [324.7, 165.5, 5.2], 1),
        ],
    }
}

/// Supports that name no filament are refused where everything is on the
/// nozzle that does not reach them, and there alone: known beforehand, in
/// the words of the slice.
#[test]
fn an_arrangement_counts_supports_without_a_filament() {
    let dir = tempfile::tempdir().unwrap();
    let normal = r#""enable_support": "1", "support_type": "normal(auto)""#;
    let tree = r#""enable_support": "1", "support_type": "tree(auto)", "support_style": "organic""#;
    let brim = r#""brim_type": "outer_only", "brim_width": "5""#;
    let ([a, b], [c, d]) = (roof(true), roof(false));
    // What stands on the bed there, for a brim.
    let edge = ([25.3, 150.0, 0.0], [40.0, 166.0, 3.0], 1);
    let plates: [(&[Block], &str, Option<usize>); 6] = [
        (&[a, b], normal, Some(1)),
        (&[c, d], normal, Some(0)),
        (&[a, b, MIDDLE], normal, Some(1)),
        (&[a, b], tree, Some(1)),
        (&[a, b], "", None),
        // A brim is cut there.
        (&[edge, MIDDLE], brim, None),
    ];
    for (parts, set, bad) in plates {
        let model = blocks(dir.path(), parts);
        let on = |map: [usize; 2]| {
            format!(
                r#"{{"filament_map_mode": "Manual", "filament_map": ["{}", "{}"]{}{set}}}"#,
                map[0],
                map[1],
                if set.is_empty() { "" } else { ", " }
            )
        };
        let found = edge_engine::kept_off_with_supports(
            ready(&model, 2, &format!("{{{set}}}")).unwrap(),
            |side| Ok(ready(&model, 2, &on([side + 1; 2])).unwrap()),
        )
        .unwrap();
        for side in 0..2 {
            assert_eq!(found.support[side].is_some(), bad == Some(side), "{set}");
            assert_eq!(found.off[side].contains(&1), bad == Some(side), "{set}");
            assert!(!found.off[side].contains(&2) && found.refused[side].is_empty());
        }
        for map in [[1, 1], [1, 2], [2, 1], [2, 2]] {
            let all = (found.filaments.iter()).all(|own| map[own - 1] == map[0]);
            let refused = (found.support[map[0] - 1].as_ref())
                .filter(|_| all)
                .map(|refused| format!("{refused}; no G-code was written"));
            let ends = sliced(&model, 2, &on(map));
            assert_eq!(
                ends.as_ref().err(),
                refused.as_ref(),
                "{parts:?} {set} {map:?}"
            );
        }
    }
}

/// A plate whose supports cannot come out of either reach is not sliced to
/// know its arrangement.
#[test]
fn supports_in_the_middle_need_no_slice_to_arrange() {
    let dir = tempfile::tempdir().unwrap();
    let model = blocks(dir.path(), &[MIDDLE]);
    for kind in ["normal(auto)", "tree(auto)"] {
        let set = format!(r#"{{"enable_support": "1", "support_type": "{kind}"}}"#);
        let job = ready(&model, 2, &set).unwrap();
        let found = edge_engine::kept_off_with_supports(job, |_| panic!("sliced")).unwrap();
        assert_eq!(found.support, [None, None]);
    }
}

#[test]
fn a_tower_only_one_nozzle_reaches_is_moved_to_both() {
    let dir = tempfile::tempdir().unwrap();
    // Every filament prints on it, so it goes where both nozzles do.
    let model = blocks(dir.path(), &[MIDDLE, RIGHT]);
    let text = sliced(&model, 2, r#"{"wipe_tower_x": ["3"]}"#).unwrap();
    assert_eq!(read(&text).map, [2, 1]);
}

#[test]
fn a_brim_keeps_its_filament_off_the_nozzle_it_would_lead_out_of_reach() {
    let dir = tempfile::tempdir().unwrap();
    // The part is within both nozzles' reach, its brim 8 mm wide is not.
    let near: Block = ([28.0, 150.0, 0.0], [44.0, 166.0, 1.0], 1);
    let model = blocks(dir.path(), &[near]);
    let map = |set: &str| read(&sliced(&model, 1, set).unwrap()).map;
    assert_eq!(map(r#"{"brim_type": "no_brim"}"#)[0], 2);
    let brim = r#"{"brim_type": "outer_only", "brim_width": "8"}"#;
    assert_eq!(map(brim)[0], 1);
    // On a map set by hand it ends where the right nozzle does.
    let by_hand = r#"{"brim_type": "outer_only", "brim_width": "8",
        "filament_map_mode": "Manual", "filament_map": ["2"]}"#;
    let (text, told) = said(&model, 1, by_hand).unwrap();
    let across = lines_of(&text, "Brim")[&1];
    assert!((25.2..25.3).contains(&across[0]), "{across:?}");
    assert!(across[1] > 51.0, "{across:?}");
    let cut = "Brim of blocks.stl shortened at the edge of the right nozzle's reach.";
    assert!(told.iter().any(|own| own == cut), "{told:?}");
}

/// A brim shared out by the nearest wall has the map made for its own
/// object's filament.
#[test]
fn a_brim_by_the_nearest_wall_has_its_filament_moved() {
    let dir = tempfile::tempdir().unwrap();
    let left = ([28.0, 150.0, 0.0], [44.0, 166.0, 1.0], 1);
    let right = ([306.0, 150.0, 0.0], [322.0, 166.0, 1.0], 2);
    let mut model = blocks(dir.path(), &[left, right]);
    let object = model.objects()[0].id();
    model.split_to_objects(None, object).unwrap();
    let set = r#"{"brim_type": "outer_only", "brim_width": "8",
        "brim_filament_source": "nearest_wall"}"#;
    let (text, told) = said(&model, 2, set).unwrap();
    let across = lines_of(&text, "Brim");
    assert!(across[&1][0] < 24.0 && across[&2][1] > 326.0, "{across:?}");
    assert!(!told.iter().any(|own| own.starts_with("Brim")), "{told:?}");
}

/// How far across the bed each filament (from 1) lays the lines of a
/// `feature`. Moves are checked against the nozzles' reach.
fn lines_of(text: &str, feature: &str) -> std::collections::BTreeMap<usize, [f64; 2]> {
    read(text);
    let mut across = std::collections::BTreeMap::new();
    let (mut tool, mut x, mut on) = (0, 0.0, false);
    for line in text.lines() {
        if let Some(own) = line.strip_prefix('T')
            && let Some(own) = own.split(' ').next().and_then(|own| own.parse().ok())
            && own < 16
        {
            tool = own;
        } else if let Some(own) = line.strip_prefix("; FEATURE: ") {
            on = own == feature;
        } else if ["G1 ", "G2 ", "G3 "].iter().any(|g| line.starts_with(g)) {
            let word = |name: char| -> Option<f64> {
                let mut words = line.split(';').next()?.split(' ');
                words.find_map(|word| word.strip_prefix(name)?.parse().ok())
            };
            let from = x;
            x = word('X').unwrap_or(x);
            if on && word('E').is_some_and(|e| e > 0.0) && word('X').is_some() {
                let own: &mut [f64; 2] = across.entry(tool + 1).or_insert([x; 2]);
                *own = [own[0].min(from).min(x), own[1].max(from).max(x)];
            }
        }
    }
    across
}

/// Of one object with a filament at each edge, one skirt no nozzle reaches
/// round: it is cut where the nozzle that lays it stops, all the way up.
#[test]
fn a_skirt_no_nozzle_can_lay_is_cut() {
    let dir = tempfile::tempdir().unwrap();
    let model = blocks(dir.path(), &[LEFT, of(RIGHT, 2)]);
    let set = r#"{"skirt_loops": "2", "skirt_height": "3", "brim_type": "no_brim",
        "enable_prime_tower": "0"}"#;
    let (text, told) = said(&model, 2, set).unwrap();
    let across = lines_of(&text, "Skirt");
    // The first layer in filament 1, the next in the one it begins with, on
    // nothing but what is below it.
    assert!(across[&1][0] < 4.0, "{across:?}");
    assert!((324.7..324.8).contains(&across[&1][1]), "{across:?}");
    assert!((25.2..25.3).contains(&across[&2][0]), "{across:?}");
    assert!((324.7..324.8).contains(&across[&2][1]), "{across:?}");
    let cut = "Skirt shortened at the edge of each nozzle's reach.";
    assert!(told.iter().any(|own| own == cut), "{told:?}");
}

/// An object's own skirt has the object's own values where it is cut as it
/// has where it is whole (GCode.cpp `generate_object_skirt_group`, under
/// `ObjectOverrideVisit`).
#[test]
fn a_cut_skirt_of_an_object_is_laid_with_its_values() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = blocks(dir.path(), &[LEFT, of(RIGHT, 2)]);
    let object = model.objects()[0].id();
    let key = "obj_filament_max_volumetric_speed".to_owned();
    model
        .set_object_settings(None, object, &[(key, Some("2".to_owned()))])
        .unwrap();
    let set = r#"{"skirt_loops": "2", "skirt_height": "3", "brim_type": "no_brim",
        "skirt_type": "perobject", "enable_prime_tower": "0"}"#;
    let (text, told) = said(&model, 2, set).unwrap();
    assert!(
        told.iter().any(|own| own.starts_with("Skirt shortened")),
        "{told:?}"
    );
    let speeds: std::collections::BTreeSet<i64> = (text.split("; FEATURE: Skirt").skip(1))
        .flat_map(|skirt| skirt.split("; FEATURE: ").next().unwrap().lines())
        .filter_map(|line| line.strip_prefix("G1 F")?.parse::<f64>().ok())
        .map(|speed| speed.round() as i64)
        .collect();
    // 2 mm3 a second in lines of some 0.09 mm2.
    assert!(speeds.iter().all(|speed| *speed < 1500), "{speeds:?}");
}

/// Of two objects, one at each edge, each has a skirt of its own instead,
/// laid by its own filament and nozzle.
#[test]
fn a_skirt_out_of_reach_goes_round_each_object() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = blocks(dir.path(), &[LEFT, of(RIGHT, 2)]);
    let object = model.objects()[0].id();
    model.split_to_objects(None, object).unwrap();
    let set = r#"{"skirt_loops": "2", "skirt_height": "3", "brim_type": "no_brim",
        "enable_prime_tower": "0"}"#;
    let (text, told) = said(&model, 2, set).unwrap();
    let across = lines_of(&text, "Skirt");
    assert!(across[&1][0] < 4.0 && across[&1][1] < 30.0, "{across:?}");
    assert!(across[&2][0] > 320.0 && across[&2][1] > 346.0, "{across:?}");
    let split = "Skirt laid per object: no nozzle reaches around the whole plate.";
    assert!(told.iter().any(|own| own == split), "{told:?}");
    // With one object after another the clearance was checked without them.
    let by_object = r#"{"skirt_loops": "2", "skirt_height": "1", "brim_type": "no_brim",
        "enable_prime_tower": "0", "print_sequence": "by object"}"#;
    let (text, told) = said(&model, 2, by_object).unwrap();
    assert_eq!(lines_of(&text, "Skirt").len(), 1);
    assert!(
        told.iter().any(|own| own.starts_with("Skirt shortened")),
        "{told:?}"
    );
}

/// A skirt round everything is laid by the filament whose nozzle reaches
/// it, though the other one starts the layer.
#[test]
fn a_skirt_is_laid_by_the_nozzle_that_reaches_it() {
    let dir = tempfile::tempdir().unwrap();
    // Filament 1 at the left, 2 in the middle: only the left nozzle.
    for (left, middle) in [(1, 2), (2, 1)] {
        let model = blocks(dir.path(), &[of(LEFT, left), of(MIDDLE, middle)]);
        let set = r#"{"skirt_loops": "2", "skirt_height": "3", "brim_type": "no_brim",
            "enable_prime_tower": "0"}"#;
        let (text, told) = said(&model, 2, set).unwrap();
        let across = lines_of(&text, "Skirt");
        assert_eq!(across.keys().copied().collect::<Vec<_>>(), [left]);
        assert!(across[&left][0] < 4.0 && across[&left][1] > 116.0);
        assert!(!told.iter().any(|own| own.starts_with("Skirt")), "{told:?}");
    }
}

#[test]
fn supports_and_flushes_stay_within_reach() {
    let dir = tempfile::tempdir().unwrap();
    // A roof at the left edge on a post, filament 1's; filament 2 beside.
    let parts = [
        ([4.0, 150.0, 0.0], [10.0, 166.0, 5.0], 1),
        ([9.0, 150.5, 4.0], [24.0, 165.5, 5.2], 1),
        ([100.0, 150.0, 0.0], [116.0, 166.0, 5.0], 2),
    ];
    let model = blocks(dir.path(), &parts);
    for set in [
        r#"{"enable_support": "1", "support_type": "normal(auto)"}"#,
        r#"{"enable_support": "1", "support_type": "normal(auto)", "flush_into_support": "1",
            "flush_into_infill": "1"}"#,
        r#"{"flush_into_infill": "1", "flush_into_objects": "1"}"#,
    ] {
        let read = read(&sliced(&model, 2, set).expect(set));
        assert_eq!(read.map[0], 1, "{set}");
        // Nothing of filament 2 where its nozzle, the right one, ends. All
        // of it may have gone where flushes go.
        if let Some(across) = read.across[1] {
            assert_eq!(read.map[1], 2, "{set}");
            assert!(across[0] >= 25.0, "{set}: {across:?}");
        }
    }
}

/// How wide the outer walls of each tool are.
fn outer_walls(text: &str) -> Vec<(usize, String)> {
    let (mut tool, mut outer, mut width) = (0, false, "");
    let mut widths = std::collections::BTreeSet::new();
    for line in text.lines() {
        if let Some(own) = line.strip_prefix('T')
            && let Some(own) = own.split(' ').next().and_then(|own| own.parse().ok())
            && own < 2
        {
            tool = own;
        } else if let Some(feature) = line.strip_prefix("; FEATURE: ") {
            outer = feature == "Outer wall";
        } else if let Some(own) = line.strip_prefix("; LINE_WIDTH: ") {
            width = own;
        } else if outer && line.starts_with("G1 X") && line.contains(" E") {
            widths.insert((tool, width.to_owned()));
        }
    }
    widths.into_iter().collect()
}

/// Filament 1 on the right and filament 2 on the left of the bed: the
/// automatic map is 2,1, and each prints with its nozzle's process, as if it
/// were put there by hand.
#[test]
fn a_nozzles_own_process_goes_with_the_automatic_map() {
    let dir = tempfile::tempdir().unwrap();
    let plate = blocks(
        dir.path(),
        &[
            ([4.0, 150.0, 0.0], [20.0, 166.0, 1.0], 2),
            ([330.0, 150.0, 0.0], [346.0, 166.0, 1.0], 1),
        ],
    );
    for own in [
        r#""nozzle_diameter": ["0.4", "0.6"]"#,
        r#""nozzle_process_edits": ["T2\nouter_wall_line_width = 0.55"]"#,
        r#""process_nozzle_line_widths": "T2: outer_wall_line_width=0.55""#,
    ] {
        let shared = sliced(&plate, 2, &format!("{{{own}}}")).unwrap();
        assert_eq!(read(&shared).map, [2, 1]);
        let by_hand =
            format!(r#"{{{own}, "filament_map_mode": "Manual", "filament_map": ["2", "1"]}}"#);
        let by_hand = sliced(&plate, 2, &by_hand).unwrap();
        let widths = outer_walls(&shared);
        let wide = if own.contains("0.6") { "0.62" } else { "0.55" };
        let lays = |tool, width: &str| {
            (widths.iter()).any(|(own, laid)| *own == tool && laid.starts_with(width))
        };
        // Filament 1 is on the right nozzle, whose process has the wide one.
        assert!(lays(0, wide) && !lays(0, "0.42"), "{widths:?}");
        assert!(lays(1, "0.42") && !lays(1, wide), "{widths:?}");
        // The file says how the filaments were to be shared out.
        let mode = |text: &str| -> String {
            (text.lines())
                .find(|line| line.starts_with("; filament_map_mode = "))
                .unwrap()
                .to_owned()
        };
        assert_eq!(mode(&shared), "; filament_map_mode = Auto For Flush");
        assert!(
            shared.replace(&mode(&shared), &mode(&by_hand)) == by_hand,
            "{own}"
        );
    }
}

/// Objects one after another are shared out over nozzles of two sizes too,
/// whatever map the last slice left; nozzles that lay a part alike keep it.
#[test]
fn objects_in_turn_are_shared_out_before_their_walls_are_laid() {
    let dir = tempfile::tempdir().unwrap();
    let mut plate = blocks(
        dir.path(),
        &[
            ([4.0, 150.0, 0.0], [20.0, 166.0, 1.0], 2),
            ([330.0, 150.0, 0.0], [346.0, 166.0, 1.0], 1),
        ],
    );
    let whole = plate.objects()[0].id();
    plate.split_to_objects(None, whole).unwrap();
    assert_eq!(plate.objects().len(), 2);
    let set = |own: &str| {
        format!(
            r#"{{"print_sequence": "by object", "enable_prime_tower": "0",
                "filament_map": ["1", "2"]{own}}}"#
        )
    };
    let shared = sliced(&plate, 2, &set(r#", "nozzle_diameter": ["0.4", "0.6"]"#)).unwrap();
    assert_eq!(read(&shared).map, [2, 1]);
    let widths = outer_walls(&shared);
    let lays = |tool| (widths.iter()).find(|(own, _)| *own == tool).unwrap();
    assert!(lays(0).1.starts_with("0.62") && lays(1).1.starts_with("0.42"));
    let refused = sliced(&plate, 2, &set("")).unwrap_err();
    assert!(refused.contains("reach"), "{refused}");
}

/// So do a filament's values for the nozzle it is put on, and a process
/// read by tool.
#[test]
fn values_for_a_nozzle_go_with_the_automatic_map() {
    let dir = tempfile::tempdir().unwrap();
    let plate = blocks(
        dir.path(),
        &[
            ([4.0, 150.0, 0.0], [20.0, 166.0, 1.0], 2),
            ([330.0, 150.0, 0.0], [346.0, 166.0, 1.0], 1),
        ],
    );
    let plain = sliced(&plate, 2, "{}").unwrap();
    // The right nozzle is the G-code's T0, the left T1.
    for (own, here, there) in [
        (
            r#""filament_nozzle_variants": ["T2: nozzle_temperature=233 | T1: nozzle_temperature=199",
                "T2: nozzle_temperature=199 | T1: nozzle_temperature=231"]"#,
            &[" S233", " S231"][..],
            " S199",
        ),
        (
            r#""tool_slot_model": "1", "slow_down_for_layer_cooling": ["0", "0"], "outer_wall_speed":
                ["61", "62", "62", "67", "62", "62", "62"]"#,
            &[" F3660", " F4020"][..],
            " F3720",
        ),
    ] {
        let shared = sliced(&plate, 2, &format!("{{{own}}}")).unwrap();
        assert_eq!(read(&shared).map, [2, 1]);
        let by_hand =
            format!(r#"{{{own}, "filament_map_mode": "Manual", "filament_map": ["2", "1"]}}"#);
        let by_hand = sliced(&plate, 2, &by_hand).unwrap();
        let printed = |text: &str| -> Vec<String> {
            let printed = text.lines().filter(|line| !line.starts_with(';'));
            printed.map(str::to_owned).collect()
        };
        let (shared, by_hand) = (printed(&shared), printed(&by_hand));
        let has = |own: &str| shared.iter().any(|line| line.contains(own));
        for value in here {
            assert!(has(value), "{value}");
            assert!(!printed(&plain).iter().any(|line| line.contains(value)));
        }
        assert!(!has(there), "{there}");
        assert!(shared == by_hand, "{own}");
    }
}

/// The heights of the lines of each tool but the tower's.
fn heights(text: &str) -> std::collections::BTreeSet<(usize, String)> {
    let (mut tool, mut tower, mut height) = (0, false, "");
    let mut found = std::collections::BTreeSet::new();
    for line in text.lines() {
        if let Some(own) = line.strip_prefix('T')
            && let Some(own) = own.split(' ').next().and_then(|own| own.parse().ok())
            && own < 2
        {
            tool = own;
        } else if let Some(feature) = line.strip_prefix("; FEATURE: ") {
            tower = feature.contains("ower");
        } else if let Some(own) = line.strip_prefix("; LAYER_HEIGHT: ") {
            height = own;
        } else if !tower && line.starts_with("G1 X") && line.contains(" E") {
            found.insert((tool, height.to_owned()));
        }
    }
    found
}

/// On layers of 0.1 mm a 0.8 mm nozzle beside a 0.4 lays two at a time; with
/// a process of 0.4 mm chosen for it, four, as in the reference.
#[test]
fn a_chosen_process_lays_its_own_layer_height() {
    let dir = tempfile::tempdir().unwrap();
    let plate = blocks(
        dir.path(),
        &[
            ([4.0, 150.0, 0.0], [20.0, 166.0, 4.0], 2),
            ([330.0, 150.0, 0.0], [346.0, 166.0, 4.0], 1),
        ],
    );
    let of = |chosen: &str| {
        let set = format!(
            r#"{{"nozzle_diameter": ["0.4", "0.8"], "layer_height": "0.1",
                "nozzle_process_presets": ["", "{chosen}"]}}"#
        );
        heights(&sliced(&plate, 2, &set).unwrap())
    };
    let lays = |found: &std::collections::BTreeSet<(usize, String)>, height: &str| {
        found.contains(&(0, height.to_owned()))
    };
    let picked = of("");
    assert!(lays(&picked, "0.2") && !lays(&picked, "0.4"), "{picked:?}");
    let chosen = of("0.40mm Standard @BBL H2D 0.8 nozzle");
    assert!(lays(&chosen, "0.4"), "{chosen:?}");
}
