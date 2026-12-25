//! A Bambu Lab printer skips a copy by dropping its blocks (`M624` to
//! `M625`) whole. Whichever copy is skipped, and from whichever of its
//! blocks on, every line laid of the others has to be the one of the whole
//! print: the same tool, place and height, the filament pushed on as far
//! as it was pulled back, the same fans, and on two nozzles the same
//! temperature. As the reference tests it since 827e151b7e
//! (tests/fff_print/test_tool_change_skip_block.cpp): the finished file is
//! run as the printer would run it, once whole and once for each skip.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Chosen, Model, Overrides, Unwatched};
use edge_mesh::{Mesh, primitives::cuboid};

fn reference(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(path)
}

/// A block: the filament of its walls, that of all else, and its height.
type Block = (usize, usize, f32);

/// A printer's presets: its machine, process and filaments.
struct Printer {
    machine: &'static str,
    process: &'static str,
    filaments: &'static [&'static str],
    /// Where the first block stands, and how far the next is from it.
    first: f32,
    step: f32,
}

const X1C: Printer = Printer {
    machine: "Bambu Lab X1 Carbon 0.4 nozzle",
    process: "0.20mm Standard @BBL X1C",
    filaments: &["Bambu PLA Basic @BBL X1C", "Bambu ABS @BBL X1C"],
    first: 30.0,
    step: 85.0,
};

const H2D: Printer = Printer {
    machine: "Bambu Lab H2D 0.4 nozzle",
    process: "0.20mm Standard @BBL H2D",
    filaments: &["Bambu PLA Basic @BBL H2D", "Bambu PLA Basic @BBL H2D"],
    first: 60.0,
    step: 105.0,
};

/// The file for `blocks`, `size` mm square, objects of their own in a row.
fn gcode(printer: &Printer, blocks: &[Block], size: f32, set: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let soup = blocks.iter().enumerate().flat_map(|(at, (_, _, tall))| {
        let x = printer.first + printer.step * at as f32;
        cuboid([x, 100.0, 0.0], [x + size, 100.0 + size, *tall])
    });
    let path = dir.path().join("blocks.stl");
    let mesh = Mesh::from_triangle_soup(soup);
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let whole = model.objects()[0].id();
    model.split_to_objects(None, whole).unwrap();
    let ids: Vec<u64> = (model.objects().iter()).map(|object| object.id()).collect();
    assert_eq!(ids.len(), blocks.len());
    for (id, (walls, rest, _)) in ids.into_iter().zip(blocks) {
        model.set_filament(None, id, *walls).unwrap();
        if rest != walls {
            let own: Vec<(String, Option<String>)> = [
                "sparse_infill_filament",
                "solid_infill_filament",
                "top_surface_filament",
                "bottom_surface_filament",
            ]
            .map(|key| (key.to_owned(), Some(rest.to_string())))
            .into();
            model.set_object_settings(None, id, &own).unwrap();
        }
    }
    let vendor = Vendor::open(&reference("resources/profiles"), "BBL").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let chosen = Chosen {
        machine: Some(preset(Kind::Machine, printer.machine)),
        process: Some(preset(Kind::Process, printer.process)),
        filaments: (printer.filaments.iter())
            .map(|name| preset(Kind::Filament, name))
            .collect(),
    };
    let mut settings = Settings::from_json(
        r##"{ "filament_colour": ["#E01919", "#1943E0"], "enable_prime_tower": "0",
              "curr_bed_type": "Textured PEI Plate" }"##,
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
    String::from_utf8(sliced.gcode("2001-01-01 at 00:00:00").unwrap().text).unwrap()
}

/// A change G-code that ends as Bambu's do, the head left 3 mm over the
/// print somewhere else and the tool command inside `M620` and `M621`, but
/// that flushes nothing: what is pulled back can be followed through it.
const PLAIN_CHANGE: &str = r#""change_filament_gcode": "M620 S[next_extruder]A\nG1 Z{max_layer_z + 3.0} F1200\nG1 X150 Y190 F12000\nT[next_extruder]\nM621 S[next_extruder]A""#;

/// A line of the file without its comment, the copy whose block it is in
/// and which of its blocks (from 1), and the copy being printed.
struct Line<'a> {
    code: &'a str,
    block: Option<(&'a str, usize)>,
    copy: &'a str,
}

fn lines(text: &str) -> Vec<Line<'_>> {
    let mut out = Vec::new();
    let (mut copy, mut last, mut block) = ("", "", None);
    let mut blocks: BTreeMap<&str, usize> = BTreeMap::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("; printing object ") {
            copy = rest.split(" copy").next().unwrap();
            last = copy;
        } else if line.starts_with("; stop printing object ") {
            copy = "";
        }
        let code = line.split(';').next().unwrap().trim();
        if code.is_empty() {
            continue;
        }
        if code.starts_with("M624") {
            let number = blocks.entry(last).or_default();
            *number += 1;
            block = Some((last, *number));
        }
        out.push(Line { code, block, copy });
        if code.starts_with("M625") {
            block = None;
        }
    }
    out
}

/// A line laid, and the printer as it is laid.
#[derive(Clone, Debug)]
struct Laid {
    copy: String,
    tool: usize,
    /// From, to, and the height.
    at: [f64; 5],
    /// How much of what was pulled back is not pushed on again.
    pulled: f64,
    fans: BTreeMap<String, String>,
    /// What the nozzle in use is told to be at, and the other one.
    heat: [f64; 2],
}

/// How the file is run.
struct Printing<'a> {
    /// The copy skipped, from which of its blocks.
    skip: Option<(&'a str, usize)>,
    /// `M620 S<n>` to `M621` passed over where filament n is loaded.
    ignores_loaded: bool,
    /// One nozzle for both filaments.
    one_nozzle: bool,
}

fn run(lines: &[Line<'_>], how: &Printing<'_>) -> Vec<Laid> {
    let mut out = Vec::new();
    let mut place = [0.0_f64; 3];
    let mut pulled = [0.0_f64; 2];
    let mut fans: BTreeMap<String, String> = BTreeMap::new();
    let mut heat = [0.0_f64; 2];
    let (mut tool, mut conditional, mut passing_over) = (0, 0, false);
    for line in lines {
        if let (Some((copy, from)), Some((block, number))) = (how.skip, line.block)
            && copy == block
            && number >= from
        {
            continue;
        }
        let mut words = line.code.split_whitespace();
        let command = words.next().unwrap();
        let words: Vec<&str> = words.collect();
        let value = |letter: char| -> Option<f64> {
            words
                .iter()
                .find_map(|word| word.strip_prefix(letter)?.parse().ok())
        };
        if how.ignores_loaded
            && command == "M620"
            && let Some(filament) = words.first().and_then(|word| word.strip_prefix('S'))
        {
            passing_over = filament.trim_end_matches('A') == tool.to_string();
        }
        if passing_over {
            passing_over = command != "M621";
            continue;
        }
        match command {
            "M622" => conditional += 1,
            "M623" => conditional -= 1,
            "T0" => tool = 0,
            "T1" => tool = 1,
            "M106" | "M107" if conditional == 0 => {
                let fan = words.iter().find_map(|word| word.strip_prefix('P'));
                let speed = match command {
                    "M107" => 0.0,
                    _ => value('S').unwrap_or(255.0),
                };
                fans.insert(fan.unwrap_or("1").to_owned(), speed.to_string());
            }
            // Filament 1 is on the left nozzle, which the printer calls 1.
            "M104" | "M109" => {
                let nozzle = value('T').map_or(1 - tool, |t| t as usize);
                if let (Some(degrees), Some(target)) = (value('S'), heat.get_mut(nozzle)) {
                    *target = degrees;
                }
            }
            // The firmware's own retraction, 1 for its length.
            "G10" => pulled[if how.one_nozzle { 0 } else { tool }] -= 1.0,
            "G11" => pulled[if how.one_nozzle { 0 } else { tool }] += 1.0,
            "G0" | "G1" | "G2" | "G3" => {
                let from = place;
                for (axis, letter) in place.iter_mut().zip(['X', 'Y', 'Z']) {
                    *axis = value(letter).unwrap_or(*axis);
                }
                let fed = value('E').unwrap_or(0.0);
                let nozzle = if how.one_nozzle { 0 } else { tool };
                if fed <= 0.0 || from[..2] == place[..2] {
                    pulled[nozzle] -= fed;
                } else if !line.copy.is_empty() {
                    out.push(Laid {
                        copy: line.copy.to_owned(),
                        tool,
                        at: [from[0], from[1], place[0], place[1], place[2]],
                        pulled: pulled[nozzle],
                        fans: fans.clone(),
                        heat: [heat[1 - tool], heat[tool]],
                    });
                }
            }
            _ => {}
        }
    }
    out
}

/// Every skip of every copy, from its first block, its second, one half way
/// and its last two, against the whole print, by a printer that runs a
/// change to the filament it has loaded and by one that does not.
fn skipped(text: &str, one_nozzle: bool, mut check: impl FnMut(&str, &Laid, &Laid)) {
    let lines = lines(text);
    let whole = Printing {
        skip: None,
        ignores_loaded: false,
        one_nozzle,
    };
    let whole = run(&lines, &whole);
    let blocks: BTreeMap<&str, usize> = lines.iter().filter_map(|line| line.block).collect();
    assert_eq!(blocks.len(), 3, "three copies");
    for (&copy, &last) in &blocks {
        let kept: Vec<&Laid> = whole.iter().filter(|laid| laid.copy != copy).collect();
        assert!(!kept.is_empty());
        for from in BTreeSet::from([1, 2.min(last), last.div_ceil(2), last - 1, last]) {
            for ignores_loaded in [false, true] {
                let how = Printing {
                    skip: Some((copy, from.max(1))),
                    ignores_loaded,
                    one_nozzle,
                };
                let mut left = run(&lines, &how);
                left.retain(|laid| laid.copy != copy);
                let what = format!("{copy} skipped from block {from} of {last}, {ignores_loaded}");
                assert_eq!(left.len(), kept.len(), "{what}");
                for (left, kept) in left.iter().zip(&kept) {
                    check(&what, left, kept);
                }
            }
        }
    }
}

/// The filament, the place, the height and what is pulled back.
fn same_print(what: &str, left: &Laid, whole: &Laid) {
    assert_eq!(left.tool, whole.tool, "{what}: {left:?}");
    for (a, b) in left.at.iter().zip(&whole.at) {
        assert!((a - b).abs() < 1e-3, "{what}: {left:?} {whole:?}");
    }
    // Rounding alone: the lengths have five decimals.
    assert!(
        (left.pulled - whole.pulled).abs() < 0.01,
        "{what}: {left:?} {whole:?}"
    );
}

const BY_LAYER: [&str; 5] = [
    "",
    // The travel, not the change of layer, pulls the filament back.
    r#", "retract_when_changing_layer": ["0"], "filament_retract_when_changing_layer": ["0", "0"]"#,
    // No lift names the height again.
    r#", "z_hop": ["0"], "filament_z_hop": ["0", "0"], "wipe": ["0"], "filament_wipe": ["0", "0"]"#,
    r#", "single_extruder_multi_material": "0""#,
    FIRMWARE,
];

/// Where the firmware pulls the filament back, it is never pulled by a
/// length of ours as well: the firmware would push on its own.
fn by_firmware(text: &str, asked: bool) {
    let first = text.find("\n; printing object").unwrap();
    let laid = &text[first..text.rfind("\nM625").unwrap()];
    assert_eq!(laid.contains("\nG10"), asked);
    assert_eq!(laid.contains("\nG1 E"), !asked);
}

const FIRMWARE: &str =
    r#", "use_firmware_retraction": "1", "wipe": ["0"], "filament_wipe": ["0", "0"]"#;

#[test]
fn by_layer_no_skipped_copy_takes_a_change_of_filament_with_it() {
    for filaments in [[1, 2, 1], [1, 2, 2], [1, 1, 2]] {
        let blocks = filaments.map(|filament| (filament, filament, 1.0));
        for (at, set) in BY_LAYER.into_iter().enumerate() {
            let text = gcode(&X1C, &blocks, 10.0, &format!("{{{PLAIN_CHANGE}{set}}}"));
            let inside = (lines(&text).iter())
                .filter(|line| line.block.is_some() && line.code.starts_with("M620"))
                .count();
            assert_eq!(inside, 0);
            by_firmware(&text, set == FIRMWARE);
            skipped(&text, at != 3, same_print);
        }
    }
}

#[test]
fn by_object_the_next_copy_finds_the_filament_it_is_written_for() {
    // At 0.2 mm a block of two filaments ends in the one it starts with
    // after an even number of layers, in the other after an odd one.
    let plates: [([Block; 3], usize); 4] = [
        ([(1, 2, 1.0), (2, 2, 1.0), (1, 1, 1.0)], 4),
        ([(1, 2, 0.8), (1, 2, 0.8), (1, 2, 1.0)], 10),
        ([(1, 1, 1.0), (1, 2, 1.0), (2, 2, 1.0)], 4),
        ([(1, 1, 1.0), (2, 2, 1.0), (2, 2, 1.0)], 0),
    ];
    for (blocks, inside) in plates {
        for other in [
            "",
            // Filaments that are not pulled back alike.
            r#", "filament_retraction_length": ["0.8", "0.5"]"#,
            r#", "z_hop": ["0"], "filament_z_hop": ["0", "0"], "wipe": ["0"], "filament_wipe": ["0", "0"]"#,
            FIRMWARE,
        ] {
            let set = format!(r#"{{{PLAIN_CHANGE}, "print_sequence": "by object"{other}}}"#);
            let text = gcode(&X1C, &blocks, 10.0, &set);
            by_firmware(&text, other == FIRMWARE);
            skipped(&text, true, same_print);
            // A copy's own changes are skipped with it, but for those of
            // the last layer with one: as many in the blocks as the
            // reference has there.
            let found = (lines(&text).iter())
                .filter(|line| line.block.is_some() && line.code.starts_with("M620"))
                .count();
            assert_eq!(found, inside, "{blocks:?}");
        }
    }
}

/// On two nozzles each keeps its own filament pulled back: a copy that is
/// the first to use one, skipped, would leave it 2 mm further on than the
/// next copy is written for.
#[test]
fn by_object_on_two_nozzles_each_finds_its_filament_as_it_is_written_for() {
    let plates: [([Block; 3], usize); 4] = [
        // The first change of all and those of each copy's last layer with
        // one are outside; the reference leaves the first inside as well.
        ([(1, 2, 0.8), (1, 2, 0.8), (1, 2, 1.0)], 9),
        ([(1, 1, 1.0), (1, 2, 1.0), (2, 2, 1.0)], 3),
        ([(1, 2, 1.0), (2, 2, 1.0), (1, 1, 1.0)], 3),
        ([(1, 1, 1.0), (2, 2, 1.0), (2, 2, 1.0)], 0),
    ];
    // Without the photo, which leaves the block before a change.
    let map = r#""filament_map": ["1", "2"], "filament_map_mode": "Manual",
        "time_lapse_gcode": """#;
    for (blocks, inside) in plates {
        for (other, inside) in [
            ("", inside),
            (FIRMWARE, inside),
            // Where they are not pulled back alike for a change, a copy
            // skipped from the middle on has the other one in hand.
            (r#", "filament_retract_length_toolchange": ["2", "3"]"#, 0),
        ] {
            let set = format!(r#"{{{PLAIN_CHANGE}, {map}, "print_sequence": "by object"{other}}}"#);
            let text = gcode(&H2D, &blocks, 10.0, &set);
            skipped(&text, false, same_print);
            let found = (lines(&text).iter())
                .filter(|line| line.block.is_some() && line.code.starts_with("M620"))
                .count();
            assert_eq!(found, inside, "{blocks:?} {other}");
        }
    }
    for other in BY_LAYER {
        let blocks = [(1, 1, 1.0), (1, 2, 1.0), (2, 2, 1.0)];
        let text = gcode(
            &H2D,
            &blocks,
            10.0,
            &format!("{{{PLAIN_CHANGE}, {map}{other}}}"),
        );
        skipped(&text, false, same_print);
    }
}

/// Where the change G-code tells the printer how far the filament it goes to
/// is pulled back, two filaments on one extruder share that, on two each has
/// its own; and a block that starts after a change ends pulled back by the
/// change's extra too, which is pushed on inside it.
#[test]
fn what_a_change_pulls_back_and_more_is_found_by_the_next_copy() {
    let change = PLAIN_CHANGE.replace(r"\nG1 Z", r"\n;R[new_extruder_retracted_length]\nG1 Z");
    assert_ne!(change, PLAIN_CHANGE);
    let lengths = r#""filament_retract_length_toolchange": ["2", "3"],
        "filament_retract_restart_extra_toolchange": ["0.2", "0.3"]"#;
    for blocks in [
        [(1, 2, 0.8), (1, 2, 0.8), (1, 2, 1.0)],
        [(1, 2, 1.0), (2, 2, 1.0), (1, 1, 1.0)],
        [(1, 1, 1.0), (1, 2, 1.0), (2, 2, 1.0)],
    ] {
        for (map, shared) in [(["1", "2"], false), (["2", "2"], true)] {
            for sequence in ["by layer", "by object"] {
                let set = format!(
                    r#"{{{change}, {lengths}, "filament_map": ["{}", "{}"],
                        "filament_map_mode": "Manual", "time_lapse_gcode": "",
                        "print_sequence": "{sequence}"}}"#,
                    map[0], map[1],
                );
                let text = gcode(&H2D, &blocks, 10.0, &set);
                skipped(&text, shared, same_print);
            }
        }
    }
}

/// The order set for a range of layers is each copy's own, and holds from
/// its own second layer on whatever filament the last one ended in.
#[test]
fn by_object_each_copy_keeps_the_order_set_for_its_layers() {
    let changes = |set: &str| {
        let set = format!(r#"{{{PLAIN_CHANGE}, "print_sequence": "by object"{set}}}"#);
        let text = gcode(&X1C, &[(1, 2, 1.0), (1, 2, 1.0), (1, 2, 1.0)], 10.0, &set);
        (lines(&text).iter())
            .filter(|line| line.code.starts_with("M620 S"))
            .count()
    };
    // Five layers a copy: each begins with the filament in hand, one change
    // a layer. In 2, 1 from the second on, the third to the fifth take up
    // both.
    let set = r#", "other_layers_print_sequence": ["2", "100", "2", "1"],
        "other_layers_print_sequence_nums": "1""#;
    assert_eq!(changes(set), changes("") + 3 * 3);
}

#[test]
fn a_skipped_copy_leaves_the_others_their_fans() {
    // Tall enough for sparse fill with a bridge over it, which raises the
    // part's fan inside a block.
    for (filaments, sequence) in [
        ([1, 1, 1], "by layer"),
        ([1, 2, 2], "by layer"),
        ([1, 2, 1], "by object"),
        ([1, 1, 1], "by object"),
    ] {
        let mut tall = [2.4, 3.0, 2.0].into_iter();
        let blocks = filaments.map(|filament| (filament, filament, tall.next().unwrap()));
        let set = format!(r#"{{"print_sequence": "{sequence}"}}"#);
        let text = gcode(&X1C, &blocks, 12.0, &set);
        let mut speeds = BTreeSet::new();
        skipped(&text, true, |what, left, whole| {
            assert_eq!(left.fans, whole.fans, "{what}: {left:?}");
            speeds.extend(whole.fans.get("1").cloned());
        });
        assert!(speeds.len() > 1, "{speeds:?}");
    }
}

#[test]
fn a_skipped_copy_leaves_both_nozzles_their_temperatures() {
    let blocks = [(1, 1, 1.6), (2, 2, 1.6), (1, 1, 1.6)];
    let set = r#"{"filament_map": ["1", "2"], "filament_map_mode": "Manual"}"#;
    let text = gcode(&H2D, &blocks, 20.0, set);
    // Something is heated inside a block at all.
    let heated = (lines(&text).iter())
        .filter(|line| line.block.is_some() && line.code.starts_with("M104"))
        .count();
    assert!(heated > 0);
    skipped(&text, false, |what, left, whole| {
        assert_eq!(left.heat, whole.heat, "{what}: {left:?}");
    });
}

#[test]
fn beside_a_prime_tower_every_block_leaves_the_filament_as_it_found_it() {
    for (printer, one_nozzle) in [(&X1C, true), (&H2D, false)] {
        for blocks in [
            [(1, 1, 1.0), (2, 2, 1.0), (1, 1, 1.0)],
            // The tower goes on over layers with no change.
            [(1, 1, 1.4), (1, 1, 1.0), (2, 2, 1.4)],
            [(1, 2, 0.8), (1, 2, 0.8), (1, 2, 1.0)],
        ] {
            for set in (BY_LAYER.into_iter()).chain([
                // Filaments that are not pulled back alike.
                r#", "filament_retraction_length": ["0.8", "0.5"]"#,
                r#", "timelapse_type": "1", "time_lapse_gcode": "M971 S11 C10 O0""#,
                r#", "enable_support": "1", "raft_layers": "2""#,
            ]) {
                let text = gcode(
                    printer,
                    &blocks,
                    10.0,
                    &format!(r#"{{{PLAIN_CHANGE}, "enable_prime_tower": "1"{set}}}"#),
                );
                assert!(text.contains("; FEATURE: Prime tower"));
                skipped(&text, one_nozzle, same_print);
            }
        }
    }
}

/// Printed object by object with a prime tower each: a copy's changes are
/// made on its own tower, outside its blocks.
#[test]
fn beside_its_own_prime_tower_every_block_leaves_the_filament_as_it_found_it() {
    for (printer, one_nozzle) in [(&X1C, true), (&H2D, false)] {
        for blocks in [
            [(1, 2, 0.8), (1, 2, 0.8), (1, 2, 1.0)],
            // One that needs no tower first, between and last.
            [(1, 1, 1.0), (1, 2, 1.0), (1, 2, 1.0)],
            [(1, 2, 1.0), (2, 2, 1.0), (1, 2, 1.0)],
            [(1, 2, 1.0), (1, 2, 1.0), (1, 1, 1.0)],
        ] {
            let text = gcode(
                printer,
                &blocks,
                10.0,
                &format!(
                    r#"{{{PLAIN_CHANGE}, "enable_prime_tower": "1", "print_sequence": "by object",
                        "prime_tower_per_object": "1"}}"#
                ),
            );
            assert!(text.contains("; FEATURE: Prime tower"));
            skipped(&text, one_nozzle, same_print);
        }
    }
}

/// A plate in one filament has a prime tower for the photos of a smooth
/// timelapse and for the time a layer lacks, which the head leaves the last
/// copy's block for.
#[test]
fn beside_the_tower_of_one_filament_every_block_leaves_the_filament_as_it_found_it() {
    const TIMED: &str = r#", "consistent_layer_time": "1", "consistent_layer_time_tower": "1",
        "consistent_layer_time_target": "14""#;
    let blocks = [(1, 1, 1.4), (1, 1, 1.0), (1, 1, 1.4)];
    for (printer, one_nozzle) in [(&X1C, true), (&H2D, false)] {
        for (timed, more) in [
            (
                "",
                r#", "timelapse_type": "1", "time_lapse_gcode": "M971 S11 C10 O0""#,
            ),
            // The head waits over the tower, elsewhere, and not at all.
            (TIMED, r#", "consistent_layer_time_wait": "prime_tower""#),
            (
                TIMED,
                r#", "consistent_layer_time_wait": "away", "consistent_layer_time_wait_retract": "2""#,
            ),
            (
                TIMED,
                r#", "consistent_layer_time_wait": "off", "z_hop": ["0"], "filament_z_hop": ["0", "0"],
                    "wipe": ["0"], "filament_wipe": ["0", "0"]"#,
            ),
            // The photo before the tower.
            (
                TIMED,
                r#", "timelapse_type": "0", "time_lapse_gcode": "M971 S11 C10 O0""#,
            ),
        ] {
            let text = gcode(
                printer,
                &blocks,
                10.0,
                &format!(r#"{{{PLAIN_CHANGE}, "enable_prime_tower": "1"{timed}{more}}}"#),
            );
            assert!(text.contains("; FEATURE: Prime tower"), "{more}");
            skipped(&text, one_nozzle, same_print);
        }
    }
}
