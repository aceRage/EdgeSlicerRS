//! Objects of different layer heights over one prime tower: its layers
//! follow the finest object, and a layer that comes too soon above the
//! tower's last is purged down there (MixedLayeringTower.cpp
//! `mixed_layering_tower_ladder`).

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{
    Bed, Chosen, CustomGcode, CustomItem, CustomKind, CustomMode, Model, Overrides, Unwatched,
};
use edge_mesh::{Mesh, primitives::cuboid};

const U1: Bed = Bed {
    min: [0.5, 1.0],
    max: [270.5, 271.0],
};

fn reference(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(path)
}

fn chosen(vendor: &str, machine: &str, process: &str, filament: &str) -> Chosen {
    let vendor = Vendor::open(&reference("resources/profiles"), vendor).unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let filament = preset(Kind::Filament, filament);
    Chosen {
        machine: Some(preset(Kind::Machine, machine)),
        process: Some(preset(Kind::Process, process)),
        filaments: vec![filament.clone(), filament],
    }
}

fn u1() -> Chosen {
    chosen(
        "Snapmaker",
        "Snapmaker U1 (0.4 nozzle)",
        "0.20mm Standard @Snapmaker U1 (0.4 nozzle)",
        "Generic PLA @U1 0.4 nozzle",
    )
}

/// The Bambu Lab printers of one nozzle and of two.
fn bambus() -> [Chosen; 2] {
    [
        chosen(
            "BBL",
            "Bambu Lab X1 Carbon 0.4 nozzle",
            "0.20mm Standard @BBL X1C",
            "Bambu PLA Basic @BBL X1C",
        ),
        chosen(
            "BBL",
            "Bambu Lab H2D 0.4 nozzle",
            "0.20mm Standard @BBL H2D",
            "Bambu PLA Basic @BBL H2D",
        ),
    ]
}

/// Two blocks 20 mm apart, the second in filament 2 and in layers of
/// `height`.
fn blocks(height: &str) -> Model {
    two(height, 152.0, 2)
}

/// The same with the second from `x` on, in `filament`.
fn two(height: &str, x: f32, filament: usize) -> Model {
    let mut soup = cuboid([120.0, 120.0, 0.0], [132.0, 135.0, 1.4]).to_vec();
    soup.extend(cuboid([x, 120.0, 0.0], [x + 12.0, 135.0, 1.4]));
    two_of(soup, height, filament)
}

/// Two objects of `soup`, the second in `filament` and in layers of
/// `height`.
fn two_of(soup: Vec<[[f32; 3]; 3]>, height: &str, filament: usize) -> Model {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("blocks.stl");
    std::fs::write(
        &path,
        edge_mesh::stl::to_binary(&Mesh::from_triangle_soup(soup)),
    )
    .unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.split_to_objects(Some(&U1), object).unwrap();
    let second = model.objects()[1].id();
    model.set_filament(Some(&U1), second, filament).unwrap();
    model
        .set_object_settings(
            Some(&U1),
            second,
            &[("layer_height".into(), Some(height.into()))],
        )
        .unwrap();
    model
}

/// The plate sliced with `more` settings: its file, and what is said of it.
fn sliced(model: &Model, more: &str) -> (String, Vec<String>) {
    sliced_on(&u1(), model, more)
}

fn sliced_on(on: &Chosen, model: &Model, more: &str) -> (String, Vec<String>) {
    let height = more.replacen('{', r#"{"initial_layer_print_height": "0.2", "#, 1);
    let settings = Settings::from_json(&height.replace(", }", "}")).unwrap();
    let overrides = Overrides {
        settings,
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).unwrap(), on, &overrides).unwrap();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    let notes = sliced.notes().cloned().collect();
    let gcode = sliced.gcode("2001-01-01 at 00:00:00").unwrap();
    (String::from_utf8(gcode.text).unwrap(), notes)
}

/// The heights the file lays the tower at, and all its layers' tops, in
/// µm; and what is said of the plate.
fn heights(model: &Model) -> (BTreeSet<i64>, BTreeSet<i64>, Vec<String>) {
    let (text, notes) = sliced(model, "{}");
    let (tower, layers) = heights_in(&text);
    (tower, layers, notes)
}

fn heights_in(text: &str) -> (BTreeSet<i64>, BTreeSet<i64>) {
    let um = |text: &str| (text.trim().parse::<f64>().unwrap() * 1000.0).round() as i64;
    let (mut tower, mut layers) = (BTreeSet::new(), BTreeSet::new());
    let (mut on_tower, mut z, mut relative) = (false, 0, false);
    for line in text.lines() {
        if let Some(top) = layer_top(line) {
            layers.insert(um(top));
        } else if let Some(name) =
            (line.strip_prefix(";TYPE:")).or(line.strip_prefix("; FEATURE: "))
        {
            on_tower = name == "Prime tower";
        } else if line.starts_with("G91") {
            relative = true;
        } else if line.starts_with("G90") {
            relative = false;
        } else if line.starts_with("G1 ") && !relative {
            let word = |letter: char| {
                (line.split(';').next().unwrap().split_whitespace())
                    .find_map(|word| word.strip_prefix(letter))
            };
            if let Some(to) = word('Z') {
                z = um(to);
            }
            if on_tower && word('X').is_some() && word('E').is_some_and(|e| !e.starts_with('-')) {
                tower.insert(z);
            }
        }
    }
    (tower, layers)
}

/// A layer's top as its line states it, in either of the two styles.
fn layer_top(line: &str) -> Option<&str> {
    (line.strip_prefix(";Z:")).or(line.strip_prefix("; Z_HEIGHT: "))
}

#[test]
fn the_tower_follows_the_finest_object_and_takes_in_what_comes_between() {
    let (tower, layers, notes) = heights(&blocks("0.12"));
    let of = |tops: &[i64]| tops.iter().copied().collect::<BTreeSet<i64>>();
    // 0.2 and every 0.2, with 0.2 and every 0.12.
    assert_eq!(
        layers,
        of(&[
            200, 320, 400, 440, 560, 600, 680, 800, 920, 1000, 1040, 1160, 1200, 1280, 1400
        ])
    );
    // The reference's test of its ladder has the first seven; from 0.80 it
    // repeats: 1.00 is 0.08 above 0.92, 1.20 0.04 above 1.16.
    assert_eq!(
        tower,
        of(&[200, 320, 440, 560, 680, 800, 920, 1040, 1160, 1280, 1400])
    );
    // One change each at 0.40, 0.60, 1.00 and 1.20.
    assert!(
        (notes.iter()).any(|note| note.contains("needs 4 extra tool changes")),
        "{notes:#?}"
    );
}

#[test]
fn objects_of_one_height_have_a_tower_layer_each() {
    let (tower, layers, notes) = heights(&blocks("0.2"));
    assert!(!(notes.iter()).any(|note| note.contains("extra tool changes")));
    assert_eq!(layers.len(), 7);
    assert_eq!(tower, layers);
}

/// Both blocks walled in one filament and filled in the other.
const FILLED: &str = r#"{"sparse_infill_filament": "2", "solid_infill_filament": "2"}"#;

/// The tops the file reports, in µm, and how many tools it takes up.
fn tops_and_changes(text: &str) -> (Vec<i64>, usize) {
    let tops = (text.lines())
        .filter_map(layer_top)
        .map(|top| (top.parse::<f64>().unwrap() * 1000.0).round() as i64)
        .collect();
    let tools =
        (text.lines()).filter(|line| matches!(line.split_whitespace().next(), Some("T0" | "T1")));
    (tops, tools.count())
}

/// Every way across the bed while a block is under the nozzle or on the
/// way, against what was printed by then: the nozzle must not go lower.
fn assert_goes_over(text: &str) {
    let blocks = [(120.0, 132.0), (152.0, 164.0)];
    let mut printed = [0.0_f64; 2];
    let (mut x, mut y, mut z, mut relative) = (0.0_f64, 0.0_f64, 0.0_f64, false);
    let mut crossings = 0;
    for line in text.lines() {
        match line {
            "G91" => relative = true,
            "G90" => relative = false,
            _ => {}
        }
        if relative || !(line.starts_with("G1 ") || line.starts_with("G0 ")) {
            continue;
        }
        let word = |letter: char| {
            (line.split(';').next().unwrap().split_whitespace())
                .find_map(|word| word.strip_prefix(letter)?.parse::<f64>().ok())
        };
        let to = (word('X').unwrap_or(x), word('Y').unwrap_or(y));
        z = word('Z').unwrap_or(z);
        let laid = word('E').is_some_and(|e| e > 0.0) && to != (x, y);
        for ((left, right), top) in blocks.iter().zip(&mut printed) {
            let (low, high) = (x.min(to.0), x.max(to.0));
            let inside = high > left - 0.1
                && low < right + 0.1
                && y.max(to.1) > 119.9
                && y.min(to.1) < 135.1;
            if inside && laid {
                *top = top.max(z);
            } else if inside && to != (x, y) {
                assert!(z > *top - 0.0011, "{line}: at {z}, over {top}");
                crossings += 1;
            }
        }
        (x, y) = to;
    }
    assert!(crossings > 50, "{crossings}");
}

/// 0.2 and every 0.2, with 0.2 and every 0.12, less than 0.12 apart: 0.32
/// with 0.40, 0.56 with 0.60, 0.92 with 1.00 and 1.16 with 1.20. The file
/// reports a pass by its top.
#[test]
fn layers_of_two_objects_print_in_one_pass_of_each_filament() {
    let plate = two("0.12", 152.0, 1);
    let off = FILLED.replace('{', r#"{"mixed_layering_shared_pass": "0", "#);
    let (apart, notes) = sliced(&plate, &off);
    let (tops, changes) = tops_and_changes(&apart);
    assert_eq!(
        tops,
        [
            200, 320, 400, 440, 560, 600, 680, 800, 920, 1000, 1040, 1160, 1200, 1280, 1400
        ]
    );
    assert!(notes.iter().any(|note| note.contains("cannot share")));

    let (together, notes) = sliced(&plate, FILLED);
    let (shared, fewer) = tops_and_changes(&together);
    assert_eq!(
        shared,
        [200, 400, 440, 600, 680, 800, 1000, 1040, 1200, 1280, 1400]
    );
    assert!(fewer < changes, "{fewer} of {changes}");
    assert!(
        (notes.iter()).any(|note| note.contains("8 of 15 layers share")),
        "{notes:#?}"
    );
    assert_goes_over(&together);

    // The same without a tower, where the change itself is over the pass.
    let bare = FILLED.replace('{', r#"{"enable_prime_tower": "0", "#);
    let (text, _) = sliced(&plate, &bare);
    assert_eq!(tops_and_changes(&text).0, shared);
    assert_goes_over(&text);
}

/// On Bambu Lab's tower as on the other, for one nozzle and for two: the
/// tower's layers are the finest object's up to the last change, or with a
/// pass shared the pass's lowest.
#[test]
fn bambus_tower_takes_objects_of_different_heights() {
    let plate = two("0.12", 152.0, 1);
    let more = r##"{"sparse_infill_filament": "2", "solid_infill_filament": "2",
        "filament_colour": ["#FF0000", "#00FF00"], "filament_map_mode": "Manual",
        "filament_map": ["1", "2"], "flush_multiplier": ["1"],
        "flush_volumes_matrix": ["0", "500", "300", "0"]}"##;
    let off = more.replacen('{', r#"{"mixed_layering_shared_pass": "0", "#, 1);
    let of = |tops: &[i64]| tops.iter().copied().collect::<BTreeSet<i64>>();
    for on in bambus() {
        let (apart, notes) = sliced_on(&on, &plate, &off);
        let (tower, layers) = heights_in(&apart);
        assert_eq!(layers.len(), 15);
        assert_eq!(
            tower,
            of(&[200, 320, 440, 560, 680, 800, 920, 1040, 1160, 1280])
        );
        assert!(
            (notes.iter()).any(|note| note.contains("cannot share their tool")),
            "{notes:#?}"
        );
        let (_, changes) = tops_and_changes(&apart);

        let (together, notes) = sliced_on(&on, &plate, more);
        let (tower, layers) = heights_in(&together);
        assert_eq!(
            layers,
            of(&[200, 400, 440, 600, 680, 800, 1000, 1040, 1200, 1280, 1400])
        );
        // The passes of 0.32 and 0.40, 0.56 and 0.60, 0.92 and 1.00, 1.16
        // and 1.20 at their lowest.
        assert_eq!(
            tower,
            of(&[200, 320, 440, 560, 680, 800, 920, 1040, 1160, 1280])
        );
        assert!(
            (notes.iter()).any(|note| note.contains("8 of 15 layers share")),
            "{notes:#?}"
        );
        let (_, fewer) = tops_and_changes(&together);
        assert!(fewer < changes, "{fewer} of {changes}");
        assert_goes_over(&together);
    }
}

/// How much plastic goes into each feature with each tool, in mm.
fn laid_with(text: &str) -> std::collections::BTreeMap<(String, String), f64> {
    let mut laid = std::collections::BTreeMap::new();
    let (mut tool, mut feature) = ("T0", "");
    for line in text.lines() {
        if matches!(line, "T0" | "T1") {
            tool = line;
        } else if let Some(name) = line.strip_prefix(";TYPE:") {
            feature = name;
        } else if line.starts_with("G1 ") && line.contains(" X") {
            let e = (line.split_whitespace())
                .find_map(|word| word.strip_prefix('E')?.parse::<f64>().ok());
            *laid
                .entry((feature.to_owned(), tool.to_owned()))
                .or_default() += e.unwrap_or(0.0).max(0.0);
        }
    }
    laid.retain(|_, length| *length > 0.0);
    laid
}

/// Two objects whose supports have their dense layers in a filament nothing
/// else on the plate is in. In a pass as out of one those are laid in it,
/// every line once.
#[test]
fn supports_in_a_filament_of_their_own_keep_it_in_a_shared_pass() {
    // Narrow at the foot, so that its sides lean out far enough.
    let table = |x: f32| {
        let mut soup = cuboid([x, 120.0, 0.0], [x + 16.0, 135.0, 3.0]).to_vec();
        for point in soup.iter_mut().flatten() {
            if point[2] == 0.0 {
                point[0] = x + 8.0 + (point[0] - x - 8.0) / 4.0;
            }
        }
        soup
    };
    let plate = two_of([table(120.0), table(152.0)].concat(), "0.12", 1);
    let held = r#"{"enable_support": "1", "support_type": "normal(auto)",
        "support_interface_filament": "2", "support_interface_top_layers": "3""#;
    let (together, notes) = sliced(&plate, &format!("{held}}}"));
    let (apart, _) = sliced(
        &plate,
        &format!(r#"{held}, "mixed_layering_shared_pass": "0"}}"#),
    );
    assert!(
        notes.iter().any(|note| note.contains("layers share")),
        "{notes:#?}"
    );
    let (together, apart) = (laid_with(&together), laid_with(&apart));
    let supports = |laid: &std::collections::BTreeMap<(String, String), f64>| -> Vec<_> {
        (laid.iter())
            .filter(|((feature, _), _)| feature.starts_with("Support"))
            .map(|((feature, tool), length)| (format!("{feature} {tool}"), *length))
            .collect()
    };
    let (together, apart) = (supports(&together), supports(&apart));
    assert_eq!(together.len(), 2, "{together:?}, apart {apart:?}");
    for ((what, laid), (same, alone)) in together.iter().zip(&apart) {
        assert_eq!(what, same);
        assert!(
            (laid / alone - 1.0).abs() < 0.01,
            "{together:?}, apart {apart:?}"
        );
    }
}

/// 1.5 mm apart the nozzle at one would touch the other: 2 mm is asked for.
#[test]
fn objects_too_close_to_each_other_share_no_pass() {
    for (x, share) in [(133.5, false), (134.5, true)] {
        let (text, notes) = sliced(&two("0.12", x, 1), FILLED);
        assert_eq!(tops_and_changes(&text).0.len() < 15, share, "{x}");
        assert_eq!(
            (notes.iter()).any(|note| note.contains("Objects at least 2 mm apart")),
            !share,
            "{notes:#?}"
        );
    }
}

/// The settings the file lists say where the tower is, not where the
/// project had it.
#[test]
fn a_moved_tower_is_listed_where_it_stands() {
    let (text, notes) = sliced(
        &blocks("0.12"),
        r#"{"wipe_tower_x": "15", "wipe_tower_y": "250"}"#,
    );
    let moved = (notes.iter())
        .find(|note| note.contains("is moved to"))
        .unwrap_or_else(|| panic!("{notes:#?}"));
    let to = moved.split("moved to 15.000 x ").nth(1).unwrap();
    let y: f64 = to.split(',').next().unwrap().parse().unwrap();
    assert!(y < 250.0);
    assert!(text.contains(&format!("\n; wipe_tower_y = {y}\n")), "{y}");
}

/// What stands in the way of a tower counts only where the plate has one: a
/// plate in one filament has none, though its project holds two (Print.cpp
/// `wipe_tower_certain_before_slicing`), and one whose supports are in
/// another has one as soon as there are supports.
#[test]
fn a_plate_in_one_filament_is_not_refused_for_a_tower_it_has_not() {
    let sparse = r#"{"wipe_tower_no_sparse_layers": "1"}"#;
    let one = two("0.1", 152.0, 1);
    let (text, _) = sliced(&one, sparse);
    let (tower, layers) = heights_in(&text);
    assert!(tower.is_empty(), "{tower:?}");
    assert!(layers.contains(&300) && layers.contains(&1400));
    // The second on a raft of its own.
    let mut raised = two("0.2", 152.0, 1);
    let second = raised.objects()[1].id();
    raised
        .set_object_settings(
            Some(&U1),
            second,
            &[("raft_layers".into(), Some("2".into()))],
        )
        .unwrap();
    assert!(heights_in(&sliced(&raised, "{}").0).0.is_empty());

    let refused = |model: &Model, more: &str| {
        let settings = Settings::from_json(more).unwrap();
        let overrides = Overrides {
            settings,
            ..Overrides::default()
        };
        edge_engine::prepare(model.place(None).unwrap(), &u1(), &overrides)
            .and_then(|job| edge_engine::slice(job, &Unwatched))
            .err()
            .map_or_else(String::new, |error| error.to_string())
    };
    let words = "\"No sparse layers\" on";
    // Two filaments, and photos of the tower in one.
    assert!(refused(&blocks("0.1"), sparse).contains(words));
    let photos = r#"{"timelapse_type": "1"}"#;
    assert!(refused(&one, photos).contains("a smooth timelapse"));
    // Supports in filament 2: none are needed, then some are.
    let supports = r#"{"wipe_tower_no_sparse_layers": "1", "enable_support": "1",
        "support_type": "normal(auto)", "support_filament": "2",
        "support_interface_filament": "2"}"#;
    assert_eq!(refused(&one, supports), "");
    // The first leans out by 12 mm in its 3 mm of height.
    let mut soup = cuboid([120.0, 120.0, 0.0], [132.0, 135.0, 3.0]).to_vec();
    for corner in soup.iter_mut().flatten() {
        corner[0] -= 4.0 * corner[2];
    }
    soup.extend(cuboid([160.0, 120.0, 0.0], [172.0, 135.0, 3.0]));
    let ledge = two_of(soup, "0.1", 1);
    assert!(refused(&ledge, supports).contains(words));
}

/// The layers the "Variable layer height" tool shows are the ones that are
/// sliced. A part from 1.6 to 7 mm up ends a hair under 7 mm as it is cut,
/// about its own middle in single precision, so the layer of 0.3 mm whose
/// middle is at 7 mm is not made; the tool showed it.
#[test]
fn the_layers_shown_are_the_layers_sliced() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tower.stl");
    let mut soup = cuboid([120.0, 120.0, 0.0], [140.0, 140.0, 1.6]).to_vec();
    soup.extend(cuboid([121.0, 121.0, 1.6], [139.0, 139.0, 7.0]));
    std::fs::write(
        &path,
        edge_mesh::stl::to_binary(&Mesh::from_triangle_soup(soup)),
    )
    .unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.split_to_parts(Some(&U1), object).unwrap();
    for (height, count) in [("0.3", 23), ("0.2", 35)] {
        let set = [
            ("layer_height", height),
            ("initial_layer_print_height", "0.25"),
        ];
        let mut settings = Settings::default();
        for (key, value) in set {
            settings.insert(key, edge_config::Value::One(value.into()));
        }
        let shown = model.object_layers(&settings, object).unwrap();
        let overrides = Overrides {
            settings,
            ..Overrides::default()
        };
        let job = edge_engine::prepare(model.place(None).unwrap(), &u1(), &overrides).unwrap();
        let sliced = edge_engine::slice(job, &Unwatched).unwrap();
        assert_eq!(sliced.layers.len(), count, "{height}");
        assert_eq!(shown.layers.len(), count, "{height}");
    }
}

/// A layer whose middle is an object's top is not made
/// (`generate_object_layers`), and is not laid on it either where a taller
/// object beside it has that layer; nor is the prime tower for it.
#[test]
fn an_object_has_no_layer_more_beside_a_taller_one() {
    let mut soup = cuboid([120.0, 120.0, 0.0], [132.0, 135.0, 1.5]).to_vec();
    soup.extend(cuboid([152.0, 120.0, 0.0], [164.0, 135.0, 3.0]));
    // Where the first block ends: its last layer, and what kind of fill the
    // one under the last lines of it is.
    let ends_at = |text: &str| {
        let (mut top, mut x, mut kind, mut last) = ("", 0.0, "", ("", BTreeSet::new()));
        for line in text.lines() {
            if let Some(at) = layer_top(line) {
                top = at;
            } else if let Some(name) = line.strip_prefix(";TYPE:") {
                kind = name;
            } else if let Some(words) = line.strip_prefix("G1 ") {
                let word = |letter: char| {
                    (words.split_whitespace()).find_map(|word| word.strip_prefix(letter))
                };
                if let Some(to) = word('X') {
                    x = to.parse().unwrap();
                    let laid = word('E').is_some_and(|e| !e.starts_with('-'));
                    if laid && (119.0..133.0).contains(&x) && kind != "Prime tower" {
                        if last.0 != top {
                            last = (top, BTreeSet::new());
                        }
                        last.1.insert(kind);
                    }
                }
            }
        }
        assert!(x > 0.0);
        (
            last.0.to_owned(),
            last.1.into_iter().map(str::to_owned).collect::<Vec<_>>(),
        )
    };
    // In layers of the plate's, and both in ones of their own.
    for (plate, own) in [("0.2", "0.2"), ("0.16", "0.2")] {
        let mut model = two_of(soup.clone(), own, 2);
        let first = model.objects()[0].id();
        let height = [("layer_height".to_owned(), Some(own.to_owned()))];
        (model.set_object_settings(Some(&U1), first, &height)).unwrap();
        let (text, _) = sliced(&model, &format!(r#"{{"layer_height": "{plate}"}}"#));
        let (top, kinds) = ends_at(&text);
        assert_eq!(top, "1.400", "{plate}");
        assert!(
            kinds.iter().any(|kind| kind == "Top surface"),
            "{plate}: {kinds:?}"
        );
        // One filament has nothing more to print from there.
        let (tower, layers) = heights_in(&text);
        assert_eq!(tower.last(), Some(&1400), "{plate}");
        assert_eq!(layers.last(), Some(&3000), "{plate}");
    }
}

/// An object's last layers may be too fine for a line. Nothing is printed
/// there, and the prime tower has no layer for it (ToolOrdering.cpp
/// `has_object`): it would leave the next one a thin rest, which takes as
/// much of the tower's floor as a purge needs at that height, from the bed up.
#[test]
fn a_tip_too_fine_to_print_has_no_layer_of_the_tower() {
    // A ridge 2 mm wide at the bed and 0.25 mm at its top, half way between
    // two of the block's layers.
    let side = [[121.0, 0.0], [123.0, 0.0], [122.125, 2.1], [121.875, 2.1]];
    let at = |corner: usize, y: f32| [side[corner][0], y, side[corner][1]];
    // The block is walled in one filament and filled in the other, so that
    // it has changes above the ridge.
    let mut soup = cuboid([152.0, 120.0, 0.0], [164.0, 135.0, 4.0]).to_vec();
    for (a, b) in [(1, 2), (2, 3)] {
        soup.push([at(0, 120.0), at(a, 120.0), at(b, 120.0)]);
        soup.push([at(0, 135.0), at(b, 135.0), at(a, 135.0)]);
    }
    for (a, b) in [(0, 1), (1, 2), (2, 3), (3, 0)] {
        soup.push([at(a, 120.0), at(b, 135.0), at(b, 120.0)]);
        soup.push([at(a, 120.0), at(a, 135.0), at(b, 135.0)]);
    }
    let model = two_of(soup, "0.2", 1);
    let more = FILLED.replacen('{', r#"{"precise_z_height": "1", "#, 1);
    for on in std::iter::once(u1()).chain(bambus()) {
        let (text, _) = sliced_on(&on, &model, &more);
        // What each layer has, by its top.
        let mut kinds: Vec<(&str, BTreeSet<&str>)> = Vec::new();
        for line in text.lines() {
            if let Some(top) = layer_top(line) {
                kinds.push((top, BTreeSet::new()));
            } else if let Some(name) =
                (line.strip_prefix(";TYPE:")).or(line.strip_prefix("; FEATURE: "))
                && let Some((_, on_layer)) = kinds.last_mut()
            {
                on_layer.insert(name);
            }
        }
        // The ridge's last printed layer has one, being 0.08 mm above the
        // block's; its tip at 2.10 has none.
        let (tower, _) = heights_in(&text);
        let there = tower.range(1800..=2200).copied().collect::<Vec<_>>();
        assert_eq!(there, [1800, 1880, 2000, 2200]);
        let bare = (kinds.iter()).find(|(_, kinds)| kinds.iter().eq(["Prime tower"].iter()));
        assert_eq!(bare, None);
    }
}

/// Print.cpp `object_extruders` asks the whole plate, not the objects of one
/// layer height: with two filaments on it, a filament change set at a layer
/// is left out for each.
#[test]
fn a_filament_change_at_a_layer_is_for_a_plate_in_one_filament() {
    let changes = |second: usize, sequence: &str, said: &str| {
        let mut model = two("0.12", 152.0, second);
        let info = CustomGcode {
            mode: Some(CustomMode::MultiAsSingle),
            items: vec![CustomItem {
                print_z: 1.0,
                kind: CustomKind::ToolChange,
                extruder: 3,
                color: String::new(),
                extra: String::new(),
                gcode: String::new(),
            }],
        };
        model.set_custom_gcode(None, info).unwrap();
        let mut on = u1();
        on.filaments.push(on.filaments[0].clone());
        let more = format!(r#"{{"enable_prime_tower": "0", "print_sequence": "{sequence}"}}"#);
        let (text, notes) = sliced_on(&on, &model, &more);
        let changed = text.lines().any(|line| line == "T2");
        (changed, notes.iter().any(|note| note.contains(said)))
    };
    let layers = "by layer";
    let several = "the plate prints in more than one filament";
    assert_eq!(changes(2, layers, several), (false, true));
    assert_eq!(changes(1, layers, "is not done"), (true, false));
    // Nor printing object by object, where none of what is set at layers is
    // written.
    let in_turn = "the plate prints object by object";
    assert_eq!(changes(1, "by object", in_turn), (false, true));
}
