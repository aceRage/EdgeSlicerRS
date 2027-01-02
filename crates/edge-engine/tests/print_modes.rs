//! The print modes of the Sovol M1D, whose right head, with six filament
//! slots, copies or mirrors what the left one lays. Read back from the
//! finished G-code; the lines asked for are the reference's
//! (test_print_modes.cpp).

use std::path::{Path, PathBuf};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Chosen, Model, Overrides, Unwatched};
use edge_mesh::{Mesh, primitives::cuboid};

fn profiles() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/EdgeSlicer/resources/profiles")
}

/// Two blocks, the one from `ends[0]` mm across the bed on and the other up
/// to `ends[1]`, in the filaments given (from 1), sliced with `set` over the
/// M1D's presets and `filaments` filaments.
fn sliced(ends: [f32; 2], own: [usize; 2], filaments: usize, set: &str) -> Result<String, String> {
    let dir = tempfile::tempdir().unwrap();
    let [from, to] = ends;
    let blocks = [
        ([from, 100.0, 0.0], [from + 10.0, 110.0, 1.2]),
        ([to - 14.0, 100.0, 0.0], [to, 110.0, 1.2]),
    ];
    let soup = (blocks.into_iter()).flat_map(|(low, high)| cuboid(low, high));
    let path = dir.path().join("blocks.stl");
    std::fs::write(
        &path,
        edge_mesh::stl::to_binary(&Mesh::from_triangle_soup(soup)),
    )
    .unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.split_to_parts(None, object).unwrap();
    let shape = model.objects()[0].shape().clone();
    let wide = |part: &edge_3mf::Part| {
        let across = |pick: fn(f32, f32) -> f32, from| {
            (part.mesh.vertices.iter())
                .map(|vertex| vertex[0])
                .fold(from, pick)
        };
        across(f32::max, f32::MIN) - across(f32::min, f32::MAX)
    };
    for (id, part) in shape.part_ids().iter().zip(shape.parts()) {
        // The right one is the wider.
        let filament = own[usize::from(wide(part) > 12.0)];
        (model.set_part_filament(None, object, &[*id], Some(filament))).unwrap();
    }
    let vendor = Vendor::open(&profiles(), "Sovol").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let chosen = Chosen {
        machine: Some(preset(Kind::Machine, "Sovol M1D 0.4 nozzle")),
        process: Some(preset(
            Kind::Process,
            "0.20mm Standard @Sovol M1D 0.4 nozzle",
        )),
        filaments: vec![preset(Kind::Filament, "M1D PLA"); filaments],
    };
    let overrides = Overrides {
        settings: Settings::from_json(set).unwrap(),
        profiles: Some(profiles()),
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).unwrap(), &chosen, &overrides)
        .map_err(|error| error.to_string())?;
    let sliced = edge_engine::slice(job, &Unwatched).map_err(|error| error.to_string())?;
    let written = sliced
        .gcode("2001-01-01 at 00:00:00")
        .map_err(|error| error.to_string())?;
    Ok(String::from_utf8(written.text).unwrap())
}

/// The lines that take up a tool, heat a nozzle or set a part fan, without
/// their comments.
fn told(text: &str) -> Vec<&str> {
    let print = text.split("; EXECUTABLE_BLOCK_START").nth(1).unwrap();
    (print.lines())
        .filter(|line| {
            ["M104", "M109", "M106 S", "M107", "SET_FAN", ";T"]
                .iter()
                .any(|own| line.starts_with(own) && !line.starts_with(";TY"))
                || (line.starts_with('T') && line[1..].starts_with(|c: char| c.is_ascii_digit()))
        })
        .map(|line| match line.starts_with(';') {
            true => line,
            false => line.split(" ;").next().unwrap(),
        })
        .collect()
}

/// How far across the bed the print's moves go.
fn across(text: &str) -> [f64; 2] {
    let print =
        &text[text.find(";LAYER_CHANGE").unwrap()..text.find("; EXECUTABLE_BLOCK_END").unwrap()];
    let print = &print[..print.find("; filament end gcode").unwrap_or(print.len())];
    (print.lines())
        .filter(|line| {
            ["G0 ", "G1 ", "G2 ", "G3 "]
                .iter()
                .any(|own| line.starts_with(own))
        })
        .flat_map(|line| line.split(' ').filter_map(|word| word.strip_prefix('X')))
        .filter_map(|value| value.parse().ok())
        .fold([f64::MAX, f64::MIN], |[a, b], x: f64| [a.min(x), b.max(x)])
}

fn setting<'a>(text: &'a str, key: &str) -> &'a str {
    (text.lines())
        .find_map(|line| line.strip_prefix(&format!("; {key} = ")))
        .unwrap()
}

const WARM: &str = r#""nozzle_temperature": ["205", "230", "210"],
    "nozzle_temperature_initial_layer": ["215", "225", "220"]"#;

#[test]
fn a_copy_is_laid_by_both_heads_in_one_filament() {
    let set = format!(r#"{{"print_mode": "copy", "wall_filament": "2", {WARM}}}"#);
    let text = sliced([60.0, 100.0], [1, 3], 3, &set).unwrap();
    let told = told(&text);
    // Each head at its own slot's temperature, no tool taken up after the
    // start G-code, and the second's fan as the first's.
    let start = [
        "T0",
        "M104 T0 S215",
        "M104 T1 S225",
        "M109 T1 S225",
        "M109 T0 S215",
        "T1",
        ";T0",
    ];
    assert_eq!(told[..start.len()], start, "{told:?}");
    let rest = &told[start.len()..];
    assert!(
        rest.contains(&"M104 S205 T0") && rest.contains(&"M104 S230 T1"),
        "{rest:?}"
    );
    assert!(
        !rest
            .iter()
            .any(|line| line.starts_with('T') || line.starts_with(";T"))
    );
    let mut fans = 0;
    for (at, line) in rest.iter().enumerate() {
        let Some(speed) = line.strip_prefix("M106 S") else {
            continue;
        };
        let share = (speed.parse::<f64>().unwrap() / 2.55).round() / 100.0;
        assert_eq!(
            rest[at + 1],
            format!("SET_FAN_SPEED FAN=fan1 SPEED={share}")
        );
        fans += 1;
    }
    assert!(fans > 1, "{rest:?}");
    // On the left part of the bed, one filament, no tower;
    // the project's own filaments stay in the settings.
    let [left, right] = across(&text);
    assert!(left > 50.0 && right < 110.0, "{left} {right}");
    assert!(setting(&text, "filament used [mm]").ends_with(", 0.00, 0.00"));
    assert_eq!(setting(&text, "enable_prime_tower"), "0");
    assert_eq!(setting(&text, "wall_filament"), "2");
    assert!(!text.contains(";TYPE:Prime tower"));
}

#[test]
fn a_mirrored_copy_heats_the_slot_it_is_laid_with() {
    let set = format!(r#"{{"print_mode": "mirror", "print_mode_tool": "2", {WARM}}}"#);
    let text = sliced([60.0, 100.0], [1, 1], 3, &set).unwrap();
    let told = told(&text);
    for line in ["M104 T2 S220", "M109 T2 S220", "M104 S210 T2"] {
        assert!(told.contains(&line), "{line}: {told:?}");
    }
    assert!(!told.iter().any(|line| line.contains("T1")), "{told:?}");
    let [left, right] = across(&text);
    assert!(left > 50.0 && right < 110.0, "{left} {right}");
}

#[test]
fn one_tool_prints_everything() {
    let set = format!(r#"{{"print_mode": "single", "print_mode_tool": "2", {WARM}}}"#);
    let text = sliced([70.0, 110.0], [1, 2], 3, &set).unwrap();
    let told = told(&text);
    let at = told.iter().position(|line| *line == ";T2").unwrap();
    assert_eq!(told[at + 1], "M109 S220 T2", "{told:?}");
    assert!(told.contains(&"M104 S210 T2"), "{told:?}");
    assert!(!text.contains("SET_FAN_SPEED"));
    assert!(setting(&text, "filament used [mm]").starts_with("0.00, 0.00, "));
}

/// How far to the right the skirt and the walls go.
fn right_ends(text: &str) -> [f64; 2] {
    let (mut skirt, mut walls) = (f64::MIN, f64::MIN);
    let mut role = "";
    for line in text.lines() {
        if let Some(own) = line.strip_prefix(";TYPE:") {
            role = own;
        } else if line.starts_with("G1 ") && line.contains(" E") && !line.contains(" E-") {
            let x = (line.split(' ')).find_map(|word| word.strip_prefix('X')?.parse().ok());
            let end = match role {
                "Skirt" => &mut skirt,
                "Outer wall" => &mut walls,
                _ => continue,
            };
            *end = x.map_or(*end, |x: f64| end.max(x));
        }
    }
    [skirt, walls]
}

/// A skirt that runs into the part of the bed kept free for the copy, or
/// past what its head reaches, ends there (BrimSkirtReach.cpp,
/// `Print::fixed_tool_areas`): the reference lays it to X 177.8 in Copy mode,
/// 137.8 in Mirror and 299.8 with the left head in Multi.
#[test]
fn a_skirt_ends_where_its_head_may_go() {
    let skirt = r#""skirt_loops": "2", "skirt_height": "1", "skirt_distance": "4""#;
    for (mode, limit) in [("copy", 178.0), ("mirror", 138.0), ("multi", 300.0)] {
        let set = format!(r#"{{"print_mode": "{mode}", "enable_prime_tower": "0", {skirt}}}"#);
        let ends = |to: f32| {
            let text = sliced([to - 60.0, to], [1, 1], 2, &set).unwrap();
            right_ends(&text)
        };
        let [cut, wall] = ends(limit as f32 - 2.0);
        assert!((limit - 2.3..limit - 2.0).contains(&wall), "{mode}: {wall}");
        assert!((limit - 0.3..limit - 0.15).contains(&cut), "{mode}: {cut}");
        // One with room goes round whole.
        let [whole, wall] = ends(limit as f32 - 8.0);
        assert!((4.0..6.0).contains(&(whole - wall)), "{mode}: {whole}");
    }
}

#[test]
fn what_a_mode_cannot_print_is_refused() {
    let refused = |ends, own, filaments, set| sliced(ends, own, filaments, set).unwrap_err();
    let error = refused(
        [60.0, 100.0],
        [1, 1],
        2,
        r#"{"print_mode": "single", "print_mode_tool": "4"}"#,
    );
    assert!(
        error.starts_with("Single mode prints with tool 4, but the project has no filament"),
        "{error}"
    );
    // Farther than what the copy leaves.
    let error = refused([20.0, 190.0], [1, 1], 2, r#"{"print_mode": "copy"}"#);
    assert!(
        error.contains("178") || error.contains("exclusion area"),
        "{error}"
    );
    // The right head does not reach the bed's left 60 mm, in any mode.
    let error = refused([20.0, 100.0], [2, 1], 2, r#"{"enable_prime_tower": "0"}"#);
    assert!(
        error.contains("outside what that nozzle can reach"),
        "{error}"
    );
}
