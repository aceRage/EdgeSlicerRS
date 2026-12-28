//! What a plate sliced for a Bambu Lab printer whose filaments are grouped
//! onto nozzles (the H2C, with two extruders and a nozzle rack; the H3C and
//! P3C with a rack; the H2D and X2D with two extruders; the P2S and H2S with
//! one nozzle of several kinds) says of the nozzle each filament prints from:
//! asked of the slice, and in the sliced file (test_h2c_rack_group_id.cpp).

use std::path::{Path, PathBuf};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{
    Chosen, Model, Overrides, Unwatched, Warning,
    sliced_file::{PlateSlice, PrintedNozzle, filament_order, sliced_plate},
};
use edge_mesh::{Mesh, primitives::cuboid};

fn profiles() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/EdgeSlicer/resources/profiles")
}

/// Two blocks side by side in filaments 1 and 2, or both in 2, on `printer`.
fn sliced(printer: &str, first: usize, settings: &str) -> (edge_engine::Sliced, Vec<u8>) {
    sliced_to(1.0, printer, [Some(first), Some(2)], settings)
}

/// The same of blocks `top` mm high in `filaments`, none for the plate's.
fn sliced_to(
    top: f64,
    printer: &str,
    filaments: [Option<usize>; 2],
    settings: &str,
) -> (edge_engine::Sliced, Vec<u8>) {
    let sliced = edge_engine::slice(ready(top, printer, filaments, settings), &Unwatched).unwrap();
    let gcode = sliced.gcode("2001-01-01 at 00:00:00").unwrap().text;
    (sliced, gcode)
}

/// The blocks of [`sliced_to`] made ready to slice.
fn ready(
    top: f64,
    printer: &str,
    filaments: [Option<usize>; 2],
    settings: &str,
) -> edge_engine::Job {
    let toolheads = printer == "U1";
    let vendor = match toolheads {
        true => "Snapmaker",
        false => "BBL",
    };
    let vendor = Vendor::open(&profiles(), vendor).unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let model = printer.replace("X1C", "X1 Carbon");
    let names = match toolheads {
        true => [
            "Snapmaker U1 (0.4 nozzle)".to_owned(),
            "0.20mm Standard @Snapmaker U1 (0.4 nozzle)".to_owned(),
            "Generic PLA @U1 0.4 nozzle".to_owned(),
        ],
        false => [
            format!("Bambu Lab {model} 0.4 nozzle"),
            format!("0.20mm Standard @BBL {printer}"),
            format!("Bambu PLA Basic @BBL {printer}"),
        ],
    };
    let filament = preset(Kind::Filament, &names[2]);
    let chosen = Chosen {
        machine: Some(preset(Kind::Machine, &names[0])),
        process: Some(preset(Kind::Process, &names[1])),
        filaments: vec![filament.clone(), filament],
    };
    let dir = tempfile::tempdir().unwrap();
    let soup = [140.0, 170.0]
        .into_iter()
        .flat_map(|left| cuboid([left, 140.0, 0.0], [left + 12.0, 152.0, top as f32]));
    let path = dir.path().join("blocks.stl");
    std::fs::write(
        &path,
        edge_mesh::stl::to_binary(&Mesh::from_triangle_soup(soup)),
    )
    .unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.split_to_parts(None, object).unwrap();
    let parts = model.objects()[0].shape().part_ids().to_vec();
    for (part, filament) in parts.iter().zip(filaments) {
        model
            .set_part_filament(None, object, &[*part], filament)
            .unwrap();
    }
    let overrides = Overrides {
        settings: Settings::from_json(settings).unwrap(),
        // Nozzles of two sizes each print with a process of their own.
        profiles: Some(profiles()),
        ..Overrides::default()
    };
    edge_engine::prepare(model.place(None).unwrap(), &chosen, &overrides).unwrap()
}

/// On an H2C a filament pinned to a rack nozzle belongs off the left
/// extruder, and with a pin of another size the other filament off the rack
/// (`pin_bars`): what "Filament arrangement..." proposes is what the
/// automatic map does.
#[test]
fn filaments_are_kept_off_what_the_rack_is_pinned_to() {
    let off = |pins: &str| {
        let settings = format!(
            r#"{{ "extruder_rack_nozzle_override": ["", "0.4,0.4,0.4,0.4,0.8,0.6"]{pins} }}"#
        );
        let job = || ready(1.0, "H2C", [Some(1), Some(2)], &settings);
        let kept = edge_engine::kept_off(job()).unwrap();
        assert_eq!(kept.filaments, [1, 2]);
        let sliced = edge_engine::slice(job(), &Unwatched).unwrap();
        for nozzle in sliced.printed_nozzles() {
            assert!(!kept.off[nozzle.extruder].contains(&(nozzle.filament + 1)));
        }
        [0, 1].map(|side| kept.off[side].iter().copied().collect::<Vec<_>>())
    };
    assert!(off("").iter().all(Vec::is_empty));
    assert_eq!(
        off(r#", "filament_rack_nozzle_slot": ["0", "1"]"#),
        [vec![2], vec![]]
    );
    let six = r#", "filament_rack_nozzle_slot": ["0", "6"]"#;
    assert_eq!(off(six), [vec![2], vec![1]]);
    // Put there by hand it is refused, in the slice's words.
    let settings = r#"{ "extruder_rack_nozzle_override": ["", "0.4,0.4,0.4,0.4,0.8,0.6"],
        "filament_map_mode": "Manual", "filament_map": ["1", "1"],
        "filament_rack_nozzle_slot": ["0", "6"] }"#;
    let job = || ready(1.0, "H2C", [Some(1), Some(2)], settings);
    let kept = edge_engine::kept_off(job()).unwrap();
    let said = match edge_engine::slice(job(), &Unwatched) {
        Ok(_) => panic!("filament 2 has no slot 6 on the left"),
        Err(refused) => refused.to_string(),
    };
    assert_eq!(
        said,
        format!("{}; no G-code was written", kept.refused[0][&2])
    );
    assert!(kept.refused[0].len() == 1 && kept.refused[1].is_empty());
}

fn nozzle(filament: usize, extruder: usize, group: u32, place: usize, size: f64) -> PrintedNozzle {
    PrintedNozzle {
        filament,
        extruder,
        group,
        place,
        diameter: size,
        kind: "Standard",
    }
}

/// Filament 1 on the left and filament 2 set to the rack's sixth slot, a 0.6
/// mm nozzle.
#[test]
fn an_h2c_names_the_racks_own_nozzle() {
    let (sliced, gcode) = sliced(
        "H2C",
        1,
        r#"{ "filament_map_mode": "Manual", "filament_map": ["1", "2"],
             "extruder_rack_nozzle_override": ["", "0.4,0.4,0.4,0.4,0.8,0.6"],
             "filament_rack_nozzle_slot": ["0", "6"] }"#,
    );
    assert_eq!(
        sliced.printed_nozzles(),
        [nozzle(0, 0, 0, 1, 0.4), nozzle(1, 1, 6, 6, 0.6)]
    );
    let order = filament_order(&gcode);
    assert!(order.contains(&1) && order.contains(&2), "{order:?}");
    let plate = sliced_plate(
        &PlateSlice {
            plate: 1,
            sliced: &sliced,
            gcode: &gcode,
            seconds: 1.0,
            first_layer_seconds: 1.0,
            printer_model_id: None,
        },
        &[],
    );
    let info = &plate.info;
    let groups: Vec<(u32, f64)> = (info.filaments.iter())
        .map(|f| (f.group_id, f.nozzle_diameter))
        .collect();
    assert_eq!(groups, [(0, 0.4), (6, 0.6)]);
    let nozzles: Vec<(u32, u32, f64)> = (info.nozzles.iter())
        .map(|n| (n.id, n.extruder_id, n.diameter))
        .collect();
    assert_eq!(nozzles, [(0, 1, 0.4), (6, 2, 0.6)]);
    assert_eq!(info.nozzle_diameters, "0.4,0.6");
    assert_eq!(info.sequence, order);
    let on: Vec<u32> = (order.iter())
        .map(|f| if *f == 2 { 6 } else { 0 })
        .collect();
    assert_eq!(info.nozzle_sequence, on);
}

/// What the sliced file has of the nozzles: each filament's number, nozzle,
/// size and kind; the `<nozzle>` lines; the filaments' extruders.
type Named = (
    Vec<(u32, u32, f64, String)>,
    Vec<(u32, u32, f64, String)>,
    Vec<u32>,
);

fn file(sliced: &edge_engine::Sliced, gcode: &[u8]) -> (Named, Vec<u32>, Vec<u32>) {
    let plate = sliced_plate(
        &PlateSlice {
            plate: 1,
            sliced,
            gcode,
            seconds: 1.0,
            first_layer_seconds: 1.0,
            printer_model_id: None,
        },
        &[],
    );
    let info = plate.info;
    let filaments = (info.filaments.into_iter())
        .map(|f| (f.id, f.group_id, f.nozzle_diameter, f.volume_type))
        .collect();
    let nozzles = (info.nozzles.into_iter())
        .map(|n| (n.id, n.extruder_id, n.diameter, n.volume_type))
        .collect();
    (
        (filaments, nozzles, info.filament_maps),
        info.sequence,
        info.nozzle_sequence,
    )
}

fn four(number: u32, at: u32, kind: &str) -> (u32, u32, f64, String) {
    (number, at, 0.4, kind.to_owned())
}

/// One filament on the right: the file names it and its nozzle, with a rack
/// or without; on an X1C, which has one nozzle of one kind, no nozzle, and
/// the filament alone, for not being the project's first.
#[test]
fn one_filament_has_an_order_where_nozzles_are_grouped() {
    let manual = r#"{ "filament_map_mode": "Manual", "filament_map": ["2", "2"] }"#;
    for printer in ["H2C", "H2D"] {
        let (sliced, gcode) = sliced(printer, 2, manual);
        assert_eq!(filament_order(&gcode), [2], "{printer}");
        assert_eq!(sliced.printed_nozzles(), [nozzle(1, 1, 1, 1, 0.4)]);
        let named = (
            vec![four(2, 1, "Standard")],
            vec![four(1, 2, "Standard")],
            vec![2, 2],
        );
        assert_eq!(file(&sliced, &gcode), (named, vec![2], vec![1]));
    }
}

/// A nozzle of each kind on an H2D and an X2D, as the reference's file has
/// them.
#[test]
fn two_extruders_name_their_nozzles_and_kinds() {
    for printer in ["H2D", "X2D"] {
        let (sliced, gcode) = sliced(
            printer,
            1,
            r#"{ "filament_map_mode": "Manual", "filament_map": ["1", "2"],
                 "nozzle_volume_type": ["High Flow", "Standard"] }"#,
        );
        let ((filaments, nozzles, maps), order, on) = file(&sliced, &gcode);
        assert_eq!(filaments, [four(1, 0, "High Flow"), four(2, 1, "Standard")]);
        assert_eq!(nozzles, [four(0, 1, "High Flow"), four(1, 2, "Standard")]);
        assert_eq!(maps, [1, 2]);
        assert!(order.contains(&2), "{order:?}");
        let expected: Vec<u32> = order.iter().map(|filament| filament - 1).collect();
        assert_eq!(on, expected, "{printer}");
    }
}

/// On an automatic map the file has the extruders the slice settled on, as
/// its G-code has, and not the project's.
#[test]
fn an_automatic_map_is_the_slices_own() {
    let (sliced, gcode) = sliced("H2D", 1, "{}");
    let ((filaments, _, maps), ..) = file(&sliced, &gcode);
    let text = String::from_utf8(gcode).unwrap();
    let told = (text.lines())
        .find_map(|line| line.strip_prefix("; filament_map = "))
        .unwrap();
    let maps: Vec<String> = maps.iter().map(u32::to_string).collect();
    assert_eq!(maps.join(","), told);
    assert_ne!(told, "1,1");
    for (id, group, ..) in filaments {
        assert_eq!(maps[id as usize - 1], (group + 1).to_string());
    }
}

/// The places of an H3C's and a P3C's rack, on their one extruder: the
/// fifth, a High Flow nozzle, and the second.
#[test]
fn a_rack_on_one_extruder_names_its_places() {
    for printer in ["H3C", "P3C"] {
        let (sliced, gcode) = sliced(
            printer,
            1,
            r#"{ "filament_map_mode": "Manual", "filament_map": ["1", "1"],
                 "extruder_rack_nozzle_override": ["0.4,0.4,0.4,0.4,0.4:high_flow,0.4:high_flow"],
                 "filament_rack_nozzle_slot": ["5", "2"] }"#,
        );
        let ((filaments, nozzles, maps), order, on) = file(&sliced, &gcode);
        assert_eq!(filaments, [four(1, 4, "High Flow"), four(2, 1, "Standard")]);
        assert_eq!(nozzles, [four(1, 1, "Standard"), four(4, 1, "High Flow")]);
        assert_eq!(maps, [1, 1]);
        let expected: Vec<u32> = (order.iter())
            .map(|filament| if *filament == 1 { 4 } else { 1 })
            .collect();
        assert_eq!(on, expected, "{printer}");
        assert!(order.windows(2).all(|two| two[0] != two[1]), "{order:?}");
    }
}

/// A P2S has one nozzle, which its file names by its kind; an X1C's file
/// lists none, but its filaments have the kind set.
#[test]
fn one_nozzle_is_named_by_its_kind() {
    let high = r#"{ "nozzle_volume_type": ["High Flow"] }"#;
    let (p2s, gcode) = sliced("P2S", 2, high);
    let filaments = vec![four(2, 0, "High Flow")];
    let named = (filaments.clone(), vec![four(0, 1, "High Flow")], vec![1, 1]);
    assert_eq!(file(&p2s, &gcode), (named, vec![2], vec![0]));
    let (x1c, gcode) = sliced("X1C", 2, high);
    assert_eq!(x1c.printed_nozzles(), []);
    let named = (filaments, Vec::new(), vec![1, 1]);
    assert_eq!(file(&x1c, &gcode), (named, vec![2], Vec::new()));
}

/// On toolheads alike each filament has the kind of its own toolhead, as the
/// `<nozzle>` lines have it (the reference gives them all the first's).
#[test]
fn toolheads_alike_have_kinds_of_their_own() {
    let (sliced, gcode) = sliced(
        "U1",
        1,
        r#"{ "nozzle_volume_type": ["Standard", "High Flow", "Standard", "Standard"] }"#,
    );
    assert_eq!(sliced.printed_nozzles(), []);
    let ((filaments, nozzles, _), ..) = file(&sliced, &gcode);
    assert_eq!(filaments, [four(1, 0, "Standard"), four(2, 1, "High Flow")]);
    assert_eq!(nozzles, [four(0, 1, "Standard"), four(1, 2, "High Flow")]);
}

/// How wide the lines of each kind are laid, by the tool in hand: the widths
/// said after `; FEATURE: <kind>`.
fn widths(gcode: &[u8], kind: &str) -> std::collections::BTreeSet<(usize, String)> {
    let (mut tool, mut on, mut found) = (0, false, std::collections::BTreeSet::new());
    for line in String::from_utf8_lossy(gcode).lines() {
        if let Some(number) = (line.strip_prefix('T')).and_then(|n| n.parse::<usize>().ok()) {
            tool = if number < 1000 { number } else { tool };
        } else if let Some(feature) = line.strip_prefix("; FEATURE: ") {
            on = feature == kind;
        } else if let Some(width) = line.strip_prefix("; LINE_WIDTH: ").filter(|_| on) {
            found.insert((tool, width.to_owned()));
        }
    }
    found
}

/// Two sizes from one rack, on an H3C and a P3C: each block is laid as wide
/// as the process of its nozzle says, the prime tower in lines of 0.8 mm
/// whichever nozzle lays them, with the reference's word that nobody knows
/// what the printer makes of it (Print.cpp `validate`).
#[test]
fn a_rack_on_one_extruder_prints_from_two_sizes() {
    for (printer, tpu) in [("H3C", ",0.4:tpu285"), ("P3C", "")] {
        let rack = format!(
            r#"{{ "filament_map_mode": "Manual", "filament_map": ["1", "1"],
                 "extruder_rack_nozzle_override": ["0.4,0.4,0.6,0.6{tpu}"],
                 "filament_rack_nozzle_diameter": ["0", "0.6"] }}"#
        );
        let (sliced, gcode) = sliced(printer, 1, &rack);
        assert_eq!(sliced.warnings, [Warning::MixedRack], "{printer}");
        let sizes: Vec<f64> = (sliced.printed_nozzles().iter())
            .map(|nozzle| nozzle.diameter)
            .collect();
        assert_eq!(sizes, [0.4, 0.6]);
        let walls = widths(&gcode, "Outer wall");
        let of = |tool: usize| -> Vec<&str> {
            (walls.iter().filter(|(own, _)| *own == tool))
                .map(|(_, width)| width.as_str())
                .collect()
        };
        assert!(
            of(0).contains(&"0.42") && !of(0).contains(&"0.62"),
            "{walls:?}"
        );
        assert!(
            of(1).contains(&"0.62") && !of(1).contains(&"0.42"),
            "{walls:?}"
        );
        let tower = widths(&gcode, "Prime tower");
        for tool in [0, 1] {
            assert!(tower.contains(&(tool, "0.800000".to_owned())), "{tower:?}");
        }
    }
}

/// The prime tower's slabs of a 0.8 mm nozzle say their height, and what the
/// nozzle prints after one says its own again (GCode.cpp `_extrude`,
/// `last_was_wipe_tower`): each line's plastic is that of the width and
/// height last said.
#[test]
fn lines_after_a_slab_of_the_tower_say_their_height() {
    let (_, gcode) = sliced_to(
        4.0,
        "H3C",
        [None, None],
        r#"{ "filament_map_mode": "Manual", "filament_map": ["1", "1"],
             "extruder_rack_nozzle_override": ["0.4,0.4,0.8,0.8"],
             "filament_rack_nozzle_diameter": ["0", "0.8"],
             "sparse_infill_filament": "2", "top_shell_layers": "1",
             "bottom_shell_layers": "1", "top_shell_thickness": "0",
             "bottom_shell_thickness": "0" }"#,
    );
    let word = |line: &str, letter: char| {
        (line.split_whitespace()).find_map(|word| word.strip_prefix(letter)?.parse::<f64>().ok())
    };
    let (mut feature, mut width, mut height) = (String::new(), 0.0, 0.0);
    let (mut at, mut slabs, mut lines) = ([0.0, 0.0], 0, 0);
    for line in String::from_utf8_lossy(&gcode).lines() {
        if let Some(own) = line.strip_prefix("; FEATURE: ") {
            feature = own.to_owned();
        } else if let Some(own) = line.strip_prefix("; LINE_WIDTH: ") {
            width = own.parse::<f64>().unwrap();
        } else if let Some(own) = line.strip_prefix("; LAYER_HEIGHT: ") {
            height = own.parse::<f64>().unwrap();
            slabs += usize::from(feature == "Prime tower" && height > 0.3);
        } else if line.starts_with("G1 ") {
            let to = [
                word(line, 'X').unwrap_or(at[0]),
                word(line, 'Y').unwrap_or(at[1]),
            ];
            let long = (to[0] - at[0]).hypot(to[1] - at[1]);
            at = to;
            let e = word(line, 'E').unwrap_or(0.0);
            if e > 0.0 && long > 3.0 && matches!(feature.as_str(), "Inner wall" | "Sparse infill") {
                let laid = e * 1.75_f64.powi(2) * std::f64::consts::FRAC_PI_4 / long;
                let said = height * (width - height * (1.0 - std::f64::consts::FRAC_PI_4));
                assert!(
                    (laid / said - 1.0).abs() < 0.1,
                    "{feature} {width} x {height}: {line}"
                );
                lines += 1;
            }
        }
    }
    assert!(slabs > 0 && lines > 0, "{slabs} {lines}");
}

/// On an H2C two sizes of the rack come with the word that its firmware does
/// not change between them, one size and another on the left with the word
/// for left and right (GCode.cpp, Print.cpp `validate`).
#[test]
fn an_h2c_is_warned_of_two_sizes_on_its_rack() {
    let on = |map: &str| {
        let set = format!(
            r#"{{ "filament_map_mode": "Manual", "filament_map": [{map}, "2"],
                 "extruder_rack_nozzle_override": ["", "0.4,0.4,0.4,0.6,0.6,0.6"],
                 "filament_rack_nozzle_diameter": ["0", "0.6"] }}"#
        );
        sliced("H2C", 1, &set).0.warnings
    };
    let two = on(r#""2""#);
    assert!(two.contains(&Warning::TwoSizesOnOneRack) && two.contains(&Warning::MixedRack));
    assert!(!two.contains(&Warning::LeftAndRight), "{two:?}");
    let sides = on(r#""1""#);
    assert!(sides.contains(&Warning::LeftAndRight) && sides.contains(&Warning::MixedRack));
    assert!(!sides.contains(&Warning::TwoSizesOnOneRack), "{sides:?}");
}

/// Nozzles of two sizes on the two sides of an H2C, the filaments shared out
/// by the slice (FilamentMapDecision.cpp): each prints with the process of
/// the side it landed on, a pin to the rack's size puts its filament there,
/// and one to a size the rack holds beside its own does not leave two sizes
/// on it.
#[test]
fn an_automatic_map_is_shared_out_over_a_rack_of_another_size() {
    let on = |rack: &str, pins: &str| {
        let set = format!(
            r#"{{ "filament_map_mode": "Auto For Flush", "nozzle_diameter": ["0.4", "0.6"],
                 "extruder_rack_nozzle_override": ["", "{rack}"],
                 "filament_rack_nozzle_diameter": [{pins}] }}"#
        );
        let (sliced, gcode) = sliced("H2C", 1, &set);
        let warnings = &sliced.warnings;
        assert!(!warnings.contains(&Warning::TwoSizesOnOneRack), "{pins}");
        let ((.., maps), ..) = file(&sliced, &gcode);
        let (mut tool, mut wide) = (0, [false; 2]);
        for line in String::from_utf8_lossy(&gcode).lines() {
            if let Some(number) = (line.strip_prefix('T')).and_then(|n| n[..1].parse().ok()) {
                tool = if line.contains(" H") { number } else { tool };
            } else if line == "; LINE_WIDTH: 0.62" {
                wide[tool] = true;
            }
        }
        assert_eq!(wide, [maps[0] == 2, maps[1] == 2], "{pins}: {maps:?}");
        maps
    };
    let six = "0.6,0.6,0.6,0.6";
    let mut free = on(six, r#""0", "0""#);
    free.sort_unstable();
    assert_eq!(free, [1, 2]);
    assert_eq!(on(six, r#""0.6", "0""#), [2, 1]);
    assert_eq!(on(six, r#""0", "0.6""#), [1, 2]);
    assert_eq!(on("0.6,0.6,0.4,0.4", r#""0", "0.4""#), [2, 1]);
}
