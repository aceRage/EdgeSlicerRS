//! What a change flushes laid on Bambu Lab's prime tower
//! (`flush_into_prime_tower`), its layers with no change laid as one
//! (`wipe_tower_sparse_layers_combination`), and every filament loaded on
//! the first layer (`preload_all_filaments`), and the box the bed is levelled
//! in round it (`G29`), in the G-code of the shipped presets.

use std::path::Path;

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Chosen, Model, Overrides, Unwatched};
use edge_mesh::{Mesh, primitives::cuboid};

/// Three blocks one on the other: 2.4 mm in filament 1, 0.4 mm in filament
/// 2 and 1.2 mm in filament 3.
fn stack(dir: &Path) -> Model {
    let soup = cuboid([110.0, 120.0, 0.0], [125.0, 135.0, 2.4])
        .into_iter()
        .chain(cuboid([110.0, 120.0, 2.4], [125.0, 135.0, 2.8]))
        .chain(cuboid([110.0, 120.0, 2.8], [125.0, 135.0, 4.0]));
    let mesh = Mesh::from_triangle_soup(soup);
    let path = dir.join("stack.stl");
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.split_to_parts(None, object).unwrap();
    let parts = model.objects()[0].shape().part_ids().to_vec();
    for (part, filament) in parts.into_iter().zip(1..).skip(1) {
        model
            .set_part_filament(None, object, &[part], Some(filament))
            .unwrap();
    }
    model
}

fn chosen(machine: &str, process: &str, filament: &str) -> Chosen {
    let profiles = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join("resources/profiles");
    let vendor = Vendor::open(&profiles, "BBL").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    Chosen {
        machine: Some(preset(Kind::Machine, machine)),
        process: Some(preset(Kind::Process, process)),
        filaments: vec![preset(Kind::Filament, filament); 3],
    }
}

fn x1c() -> Chosen {
    chosen(
        "Bambu Lab X1 Carbon 0.4 nozzle",
        "0.20mm Standard @BBL X1C",
        "Bambu PLA Basic @BBL X1C",
    )
}

fn h2s() -> Chosen {
    chosen(
        "Bambu Lab H2S 0.4 nozzle",
        "0.20mm Standard @BBL H2S",
        "Bambu PLA Basic @BBL H2S",
    )
}

/// The G-code, and the notes.
fn slice(chosen: &Chosen, set: &str) -> (String, Vec<String>) {
    let dir = tempfile::tempdir().unwrap();
    let model = stack(dir.path());
    let set = format!(
        r#"{{"enable_prime_tower": "1", "flush_multiplier": "1",
            "flush_volumes_matrix": ["0","280","280","280","0","280","280","280","0"]{set}}}"#
    );
    let overrides = Overrides {
        settings: Settings::from_json(&set).unwrap(),
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).unwrap(), chosen, &overrides).unwrap();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    let gcode = sliced.gcode("2001-01-01 at 00:00:00").unwrap();
    let notes = sliced.notes().cloned().collect();
    (String::from_utf8(gcode.text).unwrap(), notes)
}

/// The filament laid by the tower's own moves, in mm.
fn on_the_tower(text: &str) -> f64 {
    let mut tower = false;
    let mut laid = 0.0;
    for line in text.lines() {
        if let Some(kind) = line.strip_prefix("; FEATURE: ") {
            tower = kind == "Prime tower";
        } else if tower && line.starts_with("G1 X") {
            let e = line.split(" E").nth(1).and_then(|e| e.split(' ').next());
            laid += e
                .and_then(|e| e.parse::<f64>().ok())
                .unwrap_or(0.0)
                .max(0.0);
        }
    }
    laid
}

/// The filament the change G-code flushes on its own, in mm.
fn flushed(text: &str) -> f64 {
    let mut on = false;
    let mut fed = 0.0;
    for line in text.lines() {
        match line.trim() {
            "; FLUSH_START" => on = true,
            "; FLUSH_END" => on = false,
            line if on && line.starts_with("G1 E") => {
                let e = line[4..].split(' ').next();
                fed += e.and_then(|e| e.parse::<f64>().ok()).unwrap_or(0.0);
            }
            _ => {}
        }
    }
    fed
}

/// The value a setting has in the G-code's own list of them.
fn stated<'a>(text: &'a str, key: &str) -> &'a str {
    let head = format!("; {key} = ");
    (text.lines())
        .find_map(|line| line.strip_prefix(&head))
        .unwrap()
}

#[test]
fn the_tower_takes_the_flush_and_the_change_flushes_nothing() {
    const ON: &str = r#", "flush_into_prime_tower": "1""#;
    let (off, _) = slice(&x1c(), "");
    let (on, notes) = slice(&x1c(), ON);
    // Two changes, 280 mm³ each: 116.4 mm of filament, all but what the
    // change G-code pushes with nothing to flush.
    let less = flushed(&off) - flushed(&on);
    assert!(less > 2.0 * 116.4 * 0.95, "{less}");
    let more = on_the_tower(&on) - on_the_tower(&off);
    assert!(more > 2.0 * 116.4 * 0.95, "{more}");
    assert!(!notes.iter().any(|note| note.contains("flush_into_prime")));
    // The X1's firmware flushes nothing of its own: the volumes stand.
    assert!(stated(&on, "flush_volumes_matrix").starts_with("0,280,280"));

    // The H2S's does, by the volumes it reads.
    let (off, _) = slice(&h2s(), "");
    let (on, _) = slice(&h2s(), ON);
    assert!(stated(&off, "flush_volumes_matrix").contains("280"));
    assert_eq!(stated(&on, "flush_volumes_matrix"), "0,0,0,0,0,0,0,0,0");
    assert!(on_the_tower(&on) > on_the_tower(&off) + 2.0 * 116.4 * 0.95);
}

#[test]
fn the_tower_s_layers_with_no_change_are_laid_as_one() {
    let visits = |text: &str| text.matches("; FEATURE: Prime tower").count();
    let (off, _) = slice(&x1c(), r#", "layer_height": "0.1""#);
    let (on, notes) = slice(
        &x1c(),
        r#", "layer_height": "0.1", "wipe_tower_sparse_layers_combination": "1""#,
    );
    assert!(
        visits(&on) + 8 < visits(&off),
        "{} {}",
        visits(&on),
        visits(&off)
    );
    // Two layers of 0.1 mm go into the 0.28 mm the nozzle lays at most.
    assert!(on.contains("; LAYER_HEIGHT: 0.2\n"));
    assert!(!notes.iter().any(|note| note.contains("sparse_layers")));
}

#[test]
fn every_filament_is_loaded_on_the_first_layer() {
    // The tools taken up before the second layer.
    let first = |text: &str| -> Vec<String> {
        let start = text.find("; CHANGE_LAYER").unwrap();
        let end = start + 1 + text[start + 1..].find("; CHANGE_LAYER").unwrap();
        (text[start..end].lines())
            .filter(|line| ["T0", "T1", "T2"].contains(line))
            .map(str::to_owned)
            .collect()
    };
    let (off, _) = slice(&h2s(), "");
    let (on, notes) = slice(&h2s(), r#", "preload_all_filaments": "1""#);
    assert!(first(&off).is_empty(), "{:?}", first(&off));
    // Filaments 2 and 3 first, and the layer's own last.
    assert_eq!(first(&on).last().map(String::as_str), Some("T0"));
    assert_eq!(first(&on).len(), 2, "{:?}", first(&on));
    assert!(!notes.iter().any(|note| note.contains("preload")));
}

#[test]
fn the_bed_is_levelled_as_far_out_as_the_tower_s_brim_goes() {
    // The X1 Carbon's start G-code levels the first layer's box. The tower
    // stands at X 15; its brim is seven loops 0.4571 mm apart and half as
    // much again (3.428 mm), not half a line's 0.25, and the skirt's 2 mm
    // lie round that, with no loops too: the reference's file has X9.572
    // with a plain wall, and X9.570 with ribs.
    for (wall, wanted) in [("rectangle", 9.572), ("rib", 9.570)] {
        let set = format!(
            r#", "wipe_tower_wall_type": "{wall}", "prime_tower_brim_width": "3",
                "wipe_tower_x": "15", "wipe_tower_y": "200", "brim_type": "no_brim",
                "skirt_loops": "0", "skirt_distance": "2""#
        );
        let (text, _) = slice(&x1c(), &set);
        let levels = (text.lines().map(str::trim))
            .find_map(|line| line.strip_prefix("G29 A X"))
            .expect("the bed is levelled");
        let left: f64 = levels.split(' ').next().unwrap().parse().unwrap();
        assert!((left - wanted).abs() < 0.002, "{wall}: {left}");
    }
}

/// Edge's own tower interface options act on this tower where Bambu Studio's
/// are off, and give way to them where they are on, as on an H2D.
#[test]
fn the_tower_interface_options_act_on_bambus_tower() {
    let on = r#", "wipe_tower_interface_temp": "1", "wipe_tower_interface_run_in": "1",
        "wipe_tower_interface_extra_prime": "1", "wipe_tower_interface_trigger": "every_toolchange",
        "filament_tower_interface_print_temp": ["240", "240", "240"]"#;
    let off = on.replace(r#""1""#, r#""0""#);
    let count = |text: &str, what: &str| text.lines().filter(|line| line.contains(what)).count();
    let what = ["tower interface temperature", "tower interface run-in"];

    let (text, notes) = slice(&x1c(), on);
    assert!(
        !notes
            .iter()
            .any(|note| note.contains("wipe_tower_interface"))
    );
    // Two changes, and what the first filament begins on is none.
    assert_eq!(what.map(|what| count(&text, what)), [2, 2]);
    let (without, _) = slice(&x1c(), &off);
    assert_eq!(what.map(|what| count(&without, what)), [0, 0]);
    // 2 mm more for each.
    assert!(on_the_tower(&text) > on_the_tower(&without));

    let after = r#", "wipe_tower_interface_run_in": "1",
        "wipe_tower_run_in_trigger": "nozzle_change""#;
    let (text, notes) = slice(&x1c(), after);
    assert!(!notes.iter().any(|note| note.contains("run_in")));
    // One nozzle: it is never changed.
    assert_eq!(count(&text, "run-in"), 0);
}

/// What Edge's extra prime pushes out standing still is in the filament the
/// file says it takes.
#[test]
fn the_extra_prime_counts_as_used() {
    // What the header says, less what the moves lay; and the pushes of 2 mm
    // at the primes' own speed.
    let apart = |more: &str| {
        let (text, _) = slice(&x1c(), more);
        let used: f64 = text
            .lines()
            .find_map(|line| line.strip_prefix("; filament used [mm] = "))
            .unwrap()
            .split(", ")
            .map(|used| used.parse::<f64>().unwrap())
            .sum();
        let laid: f64 = text
            .lines()
            .filter(|line| line.starts_with("G1 X") || line.starts_with("G1 Y"))
            .filter_map(|line| line.split(" E").nth(1)?.split(' ').next()?.parse().ok())
            .filter(|e: &f64| *e > 0.0)
            .sum();
        (used - laid, text.matches("\nG1 E2.0000 F100\n").count())
    };
    let off = r#", "wipe_tower_interface_extra_prime": "0",
        "wipe_tower_interface_trigger": "every_toolchange""#;
    let (plain, pushes) = apart(off);
    assert_eq!(pushes, 0);
    let (edges, pushes) = apart(&off.replace(r#"extra_prime": "0""#, r#"extra_prime": "1""#));
    assert_eq!(pushes, 2);
    assert!((edges - plain - 4.0).abs() < 0.1, "{edges} {plain}");
}

/// What the start G-code asks of the printer's cooling filter is what the
/// printer is set to (an H2D's asks it, to set the filter's flap).
#[test]
fn the_start_g_code_knows_whether_the_cooling_filter_is_on() {
    let asks = r#", "machine_start_gcode":
        ";filter {if(cooling_filter_enabled)}on{else}off{endif}\nG28""#;
    let said = |set: &str| {
        let (text, notes) = slice(&x1c(), &format!("{asks}{set}"));
        assert!(!notes.iter().any(|note| note.contains("cooling_filter")));
        (text.lines())
            .find_map(|line| Some(line.strip_prefix(";filter ")?.to_owned()))
            .unwrap()
    };
    assert_eq!(said(""), "off");
    assert_eq!(said(r#", "cooling_filter_enabled": "0""#), "off");
    assert_eq!(said(r#", "cooling_filter_enabled": "1""#), "on");
}
