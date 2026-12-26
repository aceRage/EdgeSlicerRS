//! An object's own change of its filament's nozzle temperature
//! (`obj_nozzle_temperature_delta`; Print.cpp
//! `resolve_object_temperature_deltas`).

use std::path::{Path, PathBuf};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Chosen, Model, Overrides, Unwatched};
use edge_mesh::{Mesh, primitives::cuboid};

fn reference(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(path)
}

/// What two blocks an object each are printed at, on an X1 Carbon in a
/// filament of 220 °C (190 to 240): the left with `left` of its own, the
/// right with `right`, and `set` for the plate. The nozzle's temperature
/// along the lines of each, one layer after another, and the notes.
fn heats(
    left: &[(&str, &str)],
    right: &[(&str, &str)],
    set: &str,
) -> ([Vec<i64>; 2], Vec<String>, String) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("blocks.stl");
    let soup = [30.0, 190.0]
        .into_iter()
        .flat_map(|x: f32| cuboid([x, 100.0, 0.0], [x + 20.0, 120.0, 1.0]));
    let mesh = Mesh::from_triangle_soup(soup);
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.split_to_objects(None, object).unwrap();
    let ids: Vec<u64> = model.objects().iter().map(|object| object.id()).collect();
    for (id, own) in ids.into_iter().zip([left, right]) {
        let own: Vec<(String, Option<String>)> = (own.iter())
            .map(|(key, value)| ((*key).to_owned(), Some((*value).to_owned())))
            .collect();
        if !own.is_empty() {
            model.set_object_settings(None, id, &own).unwrap();
        }
    }
    let vendor = Vendor::open(&reference("resources/profiles"), "BBL").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let chosen = Chosen {
        machine: Some(preset(Kind::Machine, "Bambu Lab X1 Carbon 0.4 nozzle")),
        process: Some(preset(Kind::Process, "0.20mm Standard @BBL X1C")),
        filaments: vec![preset(Kind::Filament, "Bambu PLA Basic @BBL X1C")],
    };
    let mut settings = Settings::from_json(
        r#"{"nozzle_temperature": ["220"], "nozzle_temperature_initial_layer": ["225"],
            "nozzle_temperature_range_low": ["190"], "nozzle_temperature_range_high": ["240"],
            "skirt_loops": "0", "brim_type": "no_brim", "enable_arc_fitting": "0"}"#,
    )
    .unwrap();
    settings.overlay(&Settings::from_json(set).unwrap());
    let overrides = Overrides {
        settings,
        profiles: Some(reference("resources/profiles")),
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).unwrap(), &chosen, &overrides).unwrap();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    let notes = (sliced.notes().filter(|note| note.contains("temperature")))
        .cloned()
        .collect();
    let text = String::from_utf8(sliced.gcode("2001-01-01 at 00:00:00").unwrap().text).unwrap();
    let mut all: [Vec<i64>; 2] = Default::default();
    let (mut heat, mut started) = (0, false);
    for line in text.lines() {
        started |= line.starts_with("; CHANGE_LAYER");
        if line.starts_with("M104 S") || line.starts_with("M109 S") {
            let to = line[6..].split([' ', ';']).next().unwrap();
            heat = to.parse().unwrap();
        }
        let word = |letter: char| {
            (line.split(' ').skip(1))
                .find_map(|word| word.strip_prefix(letter)?.parse::<f64>().ok())
        };
        if started && line.starts_with("G1 ") && word('E').is_some_and(|fed| fed > 0.0) {
            let Some(x) = word('X') else { continue };
            let own = &mut all[usize::from(x > 128.0)];
            if own.last() != Some(&heat) {
                own.push(heat);
            }
        }
    }
    (all, notes, text)
}

const HOTTER: &[(&str, &str)] = &[("obj_nozzle_temperature_delta", "8")];
const INSIDE: &[(&str, &str)] = &[
    ("obj_nozzle_temperature_delta", "8"),
    ("obj_temperature_change_in_layers", "1"),
];
const BY_OBJECT: &str = r#"{"print_sequence": "by object"}"#;

#[test]
fn a_change_all_objects_share_is_the_filaments_for_the_plate() {
    let (heats, notes, text) = heats(HOTTER, HOTTER, "{}");
    assert_eq!(heats, [[233, 228], [233, 228]].map(Vec::from));
    assert!(notes.is_empty(), "{notes:?}");
    // The file's settings still name the filament's own.
    assert!(text.contains("\n; nozzle_temperature = 220\n"));
}

#[test]
fn object_by_object_each_copy_has_its_own() {
    let (heats, notes, text) = heats(&[], HOTTER, BY_OBJECT);
    assert_eq!(heats, [[225, 220], [233, 228]].map(Vec::from));
    assert!(notes.is_empty(), "{notes:?}");
    // The printer waits for it, once.
    assert_eq!(text.matches("\n; OBJ_TEMPERATURE_WAIT ").count(), 1);
    assert_eq!(text.matches("\nM109 S233").count(), 1);
    // The other way round it waits before the first copy too.
    let (heats, _, text) = self::heats(HOTTER, &[], BY_OBJECT);
    assert_eq!(heats, [[233, 228], [225, 220]].map(Vec::from));
    assert_eq!(text.matches("\n; OBJ_TEMPERATURE_WAIT ").count(), 2);
}

#[test]
fn in_shared_layers_only_where_asked() {
    let (heats, notes, _) = heats(&[], HOTTER, "{}");
    assert_eq!(heats, [[225, 220], [225, 220]].map(Vec::from));
    assert!(
        matches!(&notes[..], [note] if note.contains("+8 °C on filament 1 is not used")),
        "{notes:?}"
    );
    let (heats, notes, text) = self::heats(&[], INSIDE, "{}");
    assert_eq!(heats, [[225, 220], [233, 228]].map(Vec::from));
    assert!(notes.is_empty(), "{notes:?}");
    // Without waiting.
    assert!(!text.contains("\nM109 S233") && !text.contains("\nM109 S228"));
    // Nor with every layer brought to one time.
    let (heats, notes, _) = self::heats(&[], INSIDE, r#"{"consistent_layer_time": "1"}"#);
    assert_eq!(heats, [[225, 220], [225, 220]].map(Vec::from));
    assert!(notes[0].contains("consistent_layer_time"), "{notes:?}");
}

#[test]
fn a_change_ends_at_the_filaments_range() {
    let (heats, notes, _) = heats(&[], &[("obj_nozzle_temperature_delta", "-50")], BY_OBJECT);
    assert_eq!(heats, [vec![225, 220], vec![190]]);
    assert!(
        matches!(&notes[..], [note] if note.contains("-50 °C on filament 1 is limited to -30 °C")),
        "{notes:?}"
    );
}
