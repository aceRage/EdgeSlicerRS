//! A prime tower to each copy that changes filament, printed object by
//! object (`prime_tower_per_object`): where each stands, how large it comes
//! out and what is said where one has no room are held to what the reference
//! makes of the same plates (EdgeSlicer at cff428bd5b and 6ebfe26d14, and for
//! the Snapmaker U1 at 4609f57f92, whose figures are given here).

use std::io::Write;
use std::path::{Path, PathBuf};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{
    Arrange, ArrangeOptions, ArrangeScope, Bed, Chosen, Model, Overrides, Unwatched,
};

fn reference(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(path)
}

/// A printer's presets, and how its files name the lines of the tower.
struct Printer {
    vendor: &'static str,
    machine: &'static str,
    process: &'static str,
    filament: &'static str,
    tower: &'static str,
    /// Tops that both of its first layer heights cut whole.
    tall: f64,
}

const U1: Printer = Printer {
    vendor: "Snapmaker",
    machine: "Snapmaker U1 (0.4 nozzle)",
    process: "0.20mm Standard @Snapmaker U1 (0.4 nozzle)",
    filament: "Generic PLA @U1 0.4 nozzle",
    tower: ";TYPE:Prime tower",
    tall: 3.25,
};

const X1C: Printer = Printer {
    vendor: "BBL",
    machine: "Bambu Lab X1 Carbon 0.4 nozzle",
    process: "0.20mm Standard @BBL X1C",
    filament: "Bambu PLA Basic @BBL X1C",
    tower: "; FEATURE: Prime tower",
    tall: 3.2,
};

/// A box and the filament it is laid in: its least corner and its greatest,
/// from the least corner of its object.
type Part = ([f64; 3], [f64; 3], usize);

/// An object: its parts, where the least corner of each copy stands, and
/// what is set on it.
struct Object {
    parts: Vec<Part>,
    copies: Vec<[f64; 2]>,
    own: &'static [(&'static str, &'static str)],
}

/// A 20 mm square block, half of it in filament 1 and half in filament 2.
fn halves(tall: f64, at: [f64; 2]) -> Object {
    Object {
        parts: vec![
            ([0.0; 3], [10.0, 20.0, tall], 1),
            ([10.0, 0.0, 0.0], [20.0, 20.0, tall], 2),
        ],
        copies: vec![at],
        own: &[],
    }
}

fn project(path: &Path, objects: &[Object]) {
    let (mut shapes, mut items, mut named, mut on_plate) = Default::default();
    fn write(to: &mut String, text: &str) {
        to.push_str(text);
    }
    let mut id = 0;
    for (nth, object) in objects.iter().enumerate() {
        let mut parts = String::new();
        let mut within = String::new();
        for (low, high, filament) in &object.parts {
            id += 1;
            let mut mesh = String::new();
            for corner in 0..8 {
                let [x, y, z] =
                    [0, 1, 2].map(|axis| if corner >> axis & 1 == 0 { low } else { high }[axis]);
                write(&mut mesh, &format!(r#"<vertex x="{x}" y="{y}" z="{z}"/>"#));
            }
            write(&mut mesh, "</vertices><triangles>");
            for [a, b, c, d] in [
                [0, 2, 3, 1],
                [4, 5, 7, 6],
                [0, 1, 5, 4],
                [2, 6, 7, 3],
                [0, 4, 6, 2],
                [1, 3, 7, 5],
            ] {
                for [v1, v2, v3] in [[a, b, c], [a, c, d]] {
                    let line = format!(r#"<triangle v1="{v1}" v2="{v2}" v3="{v3}"/>"#);
                    write(&mut mesh, &line);
                }
            }
            write(
                &mut shapes,
                &format!(
                    r#"<object id="{id}" type="model"><mesh><vertices>{mesh}</triangles></mesh></object>"#
                ),
            );
            write(&mut within, &format!(r#"<component objectid="{id}"/>"#));
            write(
                &mut parts,
                &format!(
                    r#"<part id="{id}" subtype="normal_part"><metadata key="extruder" value="{filament}"/></part>"#
                ),
            );
        }
        id += 1;
        write(
            &mut shapes,
            &format!(
                r#"<object id="{id}" type="model"><components>{within}</components></object>"#
            ),
        );
        let own: String = (object.own.iter())
            .map(|(key, value)| format!(r#"<metadata key="{key}" value="{value}"/>"#))
            .collect();
        write(
            &mut named,
            &format!(
                r#"<object id="{id}"><metadata key="name" value="block {}"/>{own}{parts}</object>"#,
                nth + 1
            ),
        );
        for (copy, [x, y]) in object.copies.iter().enumerate() {
            write(
                &mut items,
                &format!(r#"<item objectid="{id}" transform="1 0 0 0 1 0 0 0 1 {x} {y} 0"/>"#),
            );
            write(
                &mut on_plate,
                &format!(
                    r#"<model_instance><metadata key="object_id" value="{id}"/><metadata key="instance_id" value="{copy}"/></model_instance>"#
                ),
            );
        }
    }
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let mut add = |name: &str, text: &str| {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    };
    add(
        "3D/3dmodel.model",
        &format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02"><resources>{shapes}</resources><build>{items}</build></model>"#
        ),
    );
    add(
        "Metadata/model_settings.config",
        &format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><config>{named}<plate><metadata key="plater_id" value="1"/>{on_plate}</plate></config>"#
        ),
    );
    // A project of the slicer's own kind, which stays where it stands.
    add(
        "Metadata/project_settings.config",
        r#"{ "print_sequence": "by object" }"#,
    );
    zip.finish().unwrap();
}

/// A plate sliced: its G-code and what was said of it.
struct Done {
    text: String,
    notes: Vec<String>,
    warnings: Vec<String>,
}

fn slice(printer: &Printer, objects: &[Object], set: &str) -> Result<Done, String> {
    sliced(printer, objects, set, Arrange::Off)
}

/// The same, arranged first where it is told to (`--arrange 1`).
fn sliced(
    printer: &Printer,
    objects: &[Object],
    set: &str,
    arrange: Arrange,
) -> Result<Done, String> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("blocks.3mf");
    project(&path, objects);
    let (chosen, overrides) = told(printer, set);
    let opened = edge_engine::open_to_slice(&path, None, arrange, &chosen, &overrides)
        .map_err(|error| error.to_string())?;
    printed(opened.loaded, &chosen, &overrides)
}

/// The printer's presets with what these plates share and `set`.
fn told(printer: &Printer, set: &str) -> (Chosen, Overrides) {
    let vendor = Vendor::open(&reference("resources/profiles"), printer.vendor).unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let chosen = Chosen {
        machine: Some(preset(Kind::Machine, printer.machine)),
        process: Some(preset(Kind::Process, printer.process)),
        filaments: vec![preset(Kind::Filament, printer.filament); 3],
    };
    let mut settings = Settings::from_json(
        r##"{ "filament_colour": ["#FFFFFF", "#202020", "#FF0000"], "enable_prime_tower": "1",
              "print_sequence": "by object", "prime_tower_per_object": "1", "brim_type": "no_brim",
              "prime_tower_width": "30", "prime_tower_brim_width": "5", "prime_volume": "45",
              "curr_bed_type": "Textured PEI Plate" }"##,
    )
    .unwrap();
    settings.overlay(&Settings::from_json(&format!("{{{set}}}")).unwrap());
    let overrides = Overrides {
        settings,
        profiles: Some(reference("resources/profiles")),
        ..Overrides::default()
    };
    (chosen, overrides)
}

fn printed(
    loaded: edge_engine::Loaded,
    chosen: &Chosen,
    overrides: &Overrides,
) -> Result<Done, String> {
    let job = edge_engine::prepare(loaded, chosen, overrides).map_err(|error| error.to_string())?;
    let sliced = edge_engine::slice(job, &Unwatched).map_err(|error| error.to_string())?;
    Ok(Done {
        notes: sliced.gaps(),
        warnings: (sliced.warnings.iter())
            .map(|warning| warning.said_in(&str::to_owned))
            .collect(),
        text: String::from_utf8(sliced.gcode("2001-01-01 at 00:00:00").unwrap().text).unwrap(),
    })
}

/// One object's turn: the box round what is laid on its prime tower and the
/// plastic in it, in mm of filament, and the box round all else it prints
/// but a skirt.
#[derive(Debug)]
struct Turn {
    tower: Option<([f64; 4], f64)>,
    print: [f64; 4],
}

const NOTHING: [f64; 4] = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];

/// The objects' turns: a new one is begun where the head goes down again.
fn turns(printer: &Printer, text: &str) -> Vec<Turn> {
    let mut found: Vec<Turn> = Vec::new();
    let (mut at, mut kind, mut top) = ([0.0; 2], "", f64::MAX);
    for line in text.lines() {
        if let Some(z) = (line.strip_prefix(";Z:")).or(line.strip_prefix("; Z_HEIGHT: ")) {
            let z: f64 = z.trim().parse().unwrap();
            if z < top {
                found.push(Turn {
                    tower: None,
                    print: NOTHING,
                });
            }
            top = z;
        }
        if line.starts_with(";TYPE:") || line.starts_with("; FEATURE: ") {
            kind = line;
        }
        let code = line.split(';').next().unwrap();
        if !["G1 ", "G2 ", "G3 "]
            .iter()
            .any(|word| code.starts_with(word))
        {
            continue;
        }
        let word = |letter: char| -> Option<f64> {
            (code.split_whitespace())
                .find_map(|word| word.strip_prefix(letter))
                .and_then(|value| value.parse().ok())
        };
        let to = [word('X').unwrap_or(at[0]), word('Y').unwrap_or(at[1])];
        let laid = word('E').filter(|pushed| *pushed > 0.0 && to != at);
        if let (Some(pushed), Some(turn)) = (laid, found.last_mut()) {
            let reach = if kind == printer.tower {
                let (reach, plastic) = turn.tower.get_or_insert((NOTHING, 0.0));
                *plastic += pushed;
                Some(reach)
            } else if kind.ends_with("Skirt") || kind.ends_with("Custom") {
                None
            } else {
                Some(&mut turn.print)
            };
            if let Some(reach) = reach {
                for [x, y] in [at, to] {
                    *reach = [
                        reach[0].min(x),
                        reach[1].min(y),
                        reach[2].max(x),
                        reach[3].max(y),
                    ];
                }
            }
        }
        at = to;
    }
    found
}

/// Holds the towers of `done` to the reference's boxes and plastic, one or
/// none for each object in turn, and each clear of its own object.
fn held(what: &str, printer: &Printer, done: &Done, reference: &[Option<([f64; 4], f64)>]) {
    let turns = turns(printer, &done.text);
    assert_eq!(turns.len(), reference.len(), "{what}: {turns:?}");
    for (turn, reference) in turns.iter().zip(reference) {
        let Some((place, plastic)) = reference else {
            assert!(turn.tower.is_none(), "{what}: {turn:?}");
            continue;
        };
        let (tower, laid) = turn.tower.unwrap();
        // The reference's outline begins a hair lower on the X1C.
        assert!(
            (tower.iter().zip(place)).all(|(own, there)| (own - there).abs() < 0.03),
            "{what}: {tower:?}, {place:?} in the reference"
        );
        assert!(
            (laid - plastic).abs() < plastic * 2e-4,
            "{what}: {laid} mm of filament, {plastic} in the reference"
        );
        clear(what, turn);
    }
}

/// That a turn's tower stands clear of all else printed in it.
fn clear(what: &str, turn: &Turn) {
    let (Some((tower, _)), print) = (turn.tower, turn.print) else {
        panic!("{what}: no tower");
    };
    assert!(
        (0..2).any(|axis| tower[axis] > print[axis + 2] || print[axis] > tower[axis + 2]),
        "{what}: {turn:?}"
    );
}

/// Two objects of two filaments, one of them dragged with `own`.
fn dragged(tall: f64, own: &'static [(&'static str, &'static str)]) -> [Object; 2] {
    let first = halves(tall, [60.0, 60.0]);
    [Object { own, ..first }, halves(tall, [160.0, 160.0])]
}

/// A 20 mm square block in three filaments, twice as tall as `tall`.
fn thirds(tall: f64, at: [f64; 2]) -> Object {
    Object {
        parts: vec![
            ([0.0; 3], [7.0, 20.0, tall], 1),
            ([7.0, 0.0, 0.0], [14.0, 20.0, tall], 2),
            ([14.0, 0.0, 0.0], [20.0, 20.0, tall], 3),
        ],
        copies: vec![at],
        own: &[],
    }
}

fn whole(tall: f64, at: [f64; 2], filament: usize) -> Object {
    Object {
        parts: vec![([0.0; 3], [20.0, 20.0, tall], filament)],
        copies: vec![at],
        own: &[],
    }
}

const LEFT: [f64; 4] = [17.57, 30.23, 56.50, 69.26];
const RIGHT: [f64; 4] = [183.0, 170.23, 221.92, 209.26];

/// Beside the object, away from the others, as large as its own changes
/// need.
#[test]
fn each_object_that_changes_filament_has_a_tower_beside_it() {
    let u1 = |place| Some((place, 597.82));
    let x1c = |place| Some((place, 475.02));
    let two = |printer: &Printer| slice(printer, &dragged(printer.tall, &[]), "").unwrap();
    held("U1", &U1, &two(&U1), &[u1(LEFT), u1(RIGHT)]);
    let places = [
        x1c([22.38, 30.14, 53.87, 62.96]),
        x1c([184.55, 170.14, 216.04, 202.96]),
    ];
    held("X1C", &X1C, &two(&X1C), &places);

    // Three filaments and twice as tall beside two, and an object of one
    // filament, which needs none.
    for (printer, tall, places) in [
        (
            &U1,
            6.45,
            [
                u1([7.57, 40.23, 46.50, 79.26]),
                Some(([173.0, 36.81, 218.76, 82.97], 1747.16)),
                None,
            ],
        ),
        (
            &X1C,
            6.4,
            [
                x1c([12.38, 40.14, 43.87, 72.96]),
                Some(([174.32, 35.65, 214.31, 77.5], 1578.31)),
                None,
            ],
        ),
    ] {
        let objects = [
            halves(printer.tall, [50.0, 50.0]),
            thirds(tall, [150.0, 50.0]),
            whole(printer.tall, [100.0, 180.0], 3),
        ];
        let done = slice(printer, &objects, "").unwrap();
        held("three and one", printer, &done, &places);
        assert!(!done.warnings.iter().any(|said| said.contains("tower")));
    }
}

#[test]
fn a_tower_stands_where_it_was_dragged_and_beside_its_object_where_it_cannot() {
    let elsewhere = "The prime tower of block 1 is not clear where it was moved to (off the bed, \
                     too close to an object, or outside what every nozzle reaches), so it is \
                     placed automatically.";
    let second = Some(([184.55, 170.14, 216.04, 202.96], 475.02));
    for (offset, place, moved) in [
        (
            &[
                ("prime_tower_offset_x", "-10"),
                ("prime_tower_offset_y", "25"),
            ],
            [56.29, 87.97, 87.79, 120.79],
            true,
        ),
        // Onto the object itself.
        (
            &[("prime_tower_offset_x", "5"), ("prime_tower_offset_y", "5")],
            [22.38, 30.14, 53.87, 62.96],
            false,
        ),
    ] {
        let done = slice(&X1C, &dragged(3.2, offset), "").unwrap();
        held("dragged", &X1C, &done, &[Some((place, 475.02)), second]);
        let said = done.warnings.iter().any(|said| said == elsewhere);
        assert_eq!(said, !moved, "{:?}", done.warnings);
    }
}

#[test]
fn an_object_goes_without_where_it_is_told_to() {
    let opted_out = dragged(3.25, &[("object_prime_tower", "0")]);
    let done = slice(&U1, &opted_out, "").unwrap();
    held("one out", &U1, &done, &[None, Some((RIGHT, 597.82))]);
}

/// Four towers to a plate, the first four objects', and the reference's
/// words for the rest.
#[test]
fn a_plate_has_at_most_four() {
    let six: Vec<Object> = (0..6)
        .map(|at| {
            let (x, y) = ([40.0, 120.0, 200.0][at % 3], [40.0, 180.0][at / 3]);
            halves(3.2, [x, y])
        })
        .collect();
    let done = slice(&X1C, &six, "").unwrap();
    let at = |place| Some((place, 475.02));
    let places = [
        at([2.38, 30.14, 33.87, 62.96]),
        at([113.47, 61.22, 144.96, 94.04]),
        at([213.47, 61.22, 244.96, 94.04]),
        at([2.38, 170.14, 33.87, 202.96]),
        None,
        None,
    ];
    held("six", &X1C, &done, &places);
    let said: Vec<&String> = (done.warnings.iter())
        .filter(|said| said.contains("tower"))
        .collect();
    assert_eq!(
        said,
        [5, 6].map(|block| format!(
            "block {block} prints without a prime tower: at most 4 prime towers are made per plate."
        ))
        .iter()
        .collect::<Vec<_>>()
    );
}

/// The towers count for the clearance between objects: 60 mm is enough for
/// the X1C's small head and not for the U1's.
#[test]
fn objects_too_close_for_the_head_are_refused() {
    let near = |tall| [halves(tall, [90.0, 90.0]), halves(tall, [150.0, 90.0])];
    let done = slice(&X1C, &near(3.2), "").unwrap();
    let at = |place| Some((place, 475.02));
    let places = [
        at([52.38, 80.14, 83.87, 112.96]),
        at([174.55, 80.14, 206.04, 112.96]),
    ];
    held("near", &X1C, &done, &places);
    let refused = slice(&U1, &near(3.25), "").err().unwrap();
    assert_eq!(
        refused.trim(),
        "block 2 is too close to others, and collisions may be caused."
    );
}

/// Room is left for brims and for a skirt round object and tower.
#[test]
fn brims_and_skirts_have_room_between_an_object_and_its_tower() {
    let brims = r#""brim_type": "outer_only", "brim_width": "5""#;
    let skirts = r#""skirt_loops": "2", "skirt_distance": "3", "skirt_type": "perobject""#;
    for (set, places) in [
        (
            brims,
            [
                [17.38, 30.14, 48.87, 62.96],
                [189.55, 170.14, 221.04, 202.96],
            ],
        ),
        (
            skirts,
            [
                [18.42, 30.14, 49.92, 62.96],
                [188.51, 170.14, 220.0, 202.96],
            ],
        ),
    ] {
        let done = slice(&X1C, &dragged(3.2, &[]), set).unwrap();
        held(set, &X1C, &done, &places.map(|place| Some((place, 475.02))));
    }
}

/// A tower keeps off what the settings let supports and raft reach, and is
/// placed again where they reach farther; the reference then prints without
/// one.
#[test]
fn a_tower_stands_clear_of_its_objects_raft_and_supports() {
    let overhung = |at: [f64; 2]| {
        let mut object = halves(3.25, at);
        (object.parts).push(([-10.0, 0.0, 2.4], [0.0, 20.0, 3.25], 1));
        object
    };
    for set in [
        r#""raft_layers": "2""#,
        r#""enable_support": "1", "support_type": "normal(auto)", "support_filament": "3""#,
    ] {
        let objects = [overhung([70.0, 60.0]), halves(3.25, [170.0, 160.0])];
        let done = slice(&U1, &objects, set).unwrap();
        let turns = turns(&U1, &done.text);
        assert_eq!(turns.len(), 2);
        turns.iter().for_each(|turn| clear(set, turn));
    }
}

/// Two copies of one object have a tower each, and each is printed whole
/// before the next is begun. The reference prints both in each turn.
#[test]
fn copies_of_one_object_have_a_tower_each() {
    let mut twice = halves(3.25, [60.0, 60.0]);
    twice.copies.push([160.0, 160.0]);
    let done = slice(&U1, &[twice], "").unwrap();
    let places = [LEFT, RIGHT].map(|place| Some((place, 597.82)));
    held("copies", &U1, &done, &places);
    let turns = turns(&U1, &done.text);
    assert!(turns[0].print[2] < 81.0 && turns[1].print[0] > 159.0);
}

/// The filaments of each layer in the order they print it, the tower's
/// turns among them, and the changes of the file.
fn changes(text: &str) -> Vec<&str> {
    let start = text.find(";Z:").unwrap();
    (text[start..].lines())
        .filter(|line| (line.strip_prefix('T')).is_some_and(|tool| tool.parse::<u32>().is_ok()))
        .collect()
}

/// On its tower's first layer a filament that washes out goes first, so
/// that it is not wiped on the bed.
#[test]
fn a_filament_that_washes_out_is_laid_first() {
    let plain = slice(&U1, &dragged(3.25, &[]), "").unwrap();
    let washes = r#""filament_soluble": ["0", "1", "0"]"#;
    let soluble = slice(&U1, &dragged(3.25, &[]), washes).unwrap();
    assert_eq!(changes(&plain.text)[0], "T1");
    assert_eq!(changes(&soluble.text)[0], "T0");
}

/// The object printed first says by its own pieces which filament goes first
/// on the bed, and not by those of the objects after it: the smaller piece of
/// the first is in filament 1, the smallest of all, of the second, in 2.
#[test]
fn the_first_object_starts_with_the_filament_of_its_own_larger_piece() {
    let first = Object {
        parts: vec![
            ([0.0; 3], [8.0, 20.0, 2.0], 1),
            ([8.0, 0.0, 0.0], [20.0, 20.0, 2.0], 2),
        ],
        copies: vec![[60.0, 60.0]],
        own: &[],
    };
    let small = Object {
        parts: vec![([0.0; 3], [6.0, 6.0, 2.0], 2)],
        copies: vec![[160.0, 160.0]],
        own: &[],
    };
    let printed = slice(&U1, &[first, small], r#""prime_tower_per_object": "0""#).unwrap();
    // Filament 2 is in the nozzle that begins, so that the first change is
    // to 1.
    assert_eq!(changes(&printed.text)[0], "T0");
}

/// A setting that has nothing to do changes nothing: by layer, for one
/// object, and where the plate asks for no tower at all.
#[test]
fn elsewhere_the_setting_does_nothing() {
    let two = dragged(3.25, &[]);
    let without_block = |text: String| -> Vec<String> {
        (text.lines())
            .filter(|line| !line.contains("prime_tower_per_object"))
            .map(str::to_owned)
            .collect()
    };
    for (objects, set) in [
        (&two[..], r#""print_sequence": "by layer""#),
        (&two[..1], r#""print_sequence": "by object""#),
        (&two[..], r#""enable_prime_tower": "0""#),
    ] {
        let [on, off] = ["1", "0"].map(|own| {
            let set = format!(r#"{set}, "prime_tower_per_object": "{own}""#);
            without_block(slice(&U1, objects, &set).unwrap().text)
        });
        assert!(on == off, "{set}");
    }
}

/// What the plate is set to that the towers do not go with is said, in the
/// reference's words where it says so too.
#[test]
fn what_does_not_go_with_the_towers_is_said() {
    let two = dragged(3.25, &[]);
    let done = slice(&U1, &two, r#""dithering_local_z_mode": "1""#).unwrap();
    assert!(
        turns(&U1, &done.text)
            .iter()
            .all(|turn| turn.tower.is_none())
    );
    let words = "Prime tower per object does not work with Local-Z dithering. The objects print \
                 without prime towers.";
    assert!(done.warnings.iter().any(|said| said == words));
    let done = slice(&U1, &two, r#""wipe_tower_no_sparse_layers": "1""#).unwrap();
    let noted = |note: &String| note.starts_with("wipe_tower_no_sparse_layers: not done");
    assert!(done.notes.iter().any(noted));
}

#[test]
fn the_file_is_the_same_at_any_number_of_threads() {
    let objects = [
        halves(3.2, [50.0, 50.0]),
        thirds(6.4, [150.0, 50.0]),
        halves(3.2, [100.0, 180.0]),
    ];
    for printer in [&U1, &X1C] {
        let [one, four] = [1, 4].map(|threads| {
            (rayon::ThreadPoolBuilder::new().num_threads(threads))
                .build()
                .unwrap()
                .install(|| slice(printer, &objects, "").unwrap().text)
        });
        assert!(one == four);
    }
}

/// Arranged, a block and its tower are one piece (ModelArrange.cpp
/// `reserve_object_prime_tower`): the blocks, 5 mm apart in the file, and the
/// towers stand where the reference's `--arrange 1` puts them.
#[test]
fn arranging_leaves_room_for_the_towers() {
    type Told = &'static [(&'static str, &'static str)];
    // A block, and the tower beside it.
    type Stands = ([f64; 4], Option<[f64; 4]>);
    let plain: Told = &[];
    let out: Told = &[("object_prime_tower", "0")];
    let moved: Told = &[
        ("prime_tower_offset_x", "-10"),
        ("prime_tower_offset_y", "25"),
    ];
    let places: [(&Printer, Told, [Stands; 2]); 6] = [
        (
            &U1,
            plain,
            [
                (
                    [69.748, 104.446, 89.328, 124.026],
                    Some([27.109, 94.467, 66.034, 133.494]),
                ),
                (
                    [181.672, 104.446, 201.252, 124.026],
                    Some([204.458, 94.467, 243.383, 133.494]),
                ),
            ],
        ),
        (
            &U1,
            out,
            [
                (
                    [79.459, 104.446, 99.040, 124.026],
                    Some([36.821, 94.467, 75.746, 133.494]),
                ),
                ([181.672, 104.446, 201.252, 124.026], None),
            ],
        ),
        (
            &U1,
            moved,
            [
                (
                    [64.945, 101.400, 84.525, 120.980],
                    Some([59.821, 131.276, 98.746, 170.303]),
                ),
                (
                    [181.672, 101.400, 201.252, 120.980],
                    Some([204.458, 91.422, 243.383, 130.449]),
                ),
            ],
        ),
        (
            &X1C,
            plain,
            [
                (
                    [98.125, 64.125, 117.705, 83.705],
                    Some([91.380, 24.969, 122.873, 57.787]),
                ),
                (
                    [98.125, 168.295, 117.705, 187.875],
                    Some([91.380, 191.310, 122.873, 224.128]),
                ),
            ],
        ),
        (
            &X1C,
            out,
            [
                (
                    [98.125, 72.209, 117.705, 91.790],
                    Some([91.380, 33.054, 122.873, 65.872]),
                ),
                ([98.125, 168.295, 117.705, 187.875], None),
            ],
        ),
        (
            &X1C,
            moved,
            [
                (
                    [51.296, 93.253, 70.876, 112.833],
                    Some([47.379, 123.011, 78.872, 155.829]),
                ),
                (
                    [150.210, 101.338, 169.791, 120.918],
                    Some([174.550, 93.268, 206.043, 126.086]),
                ),
            ],
        ),
    ];
    let near = |a: [f64; 4], b: [f64; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.03);
    for (printer, own, places) in places {
        let blocks = [
            Object {
                own,
                ..halves(printer.tall, [90.0, 90.0])
            },
            halves(printer.tall, [115.0, 90.0]),
        ];
        let done = sliced(printer, &blocks, "", Arrange::On).unwrap();
        let turns = turns(printer, &done.text);
        assert_eq!(turns.len(), 2, "{}: {own:?}", printer.machine);
        for (block, tower) in places {
            let same = |turn: &Turn| {
                near(turn.print, block)
                    && match (turn.tower, tower) {
                        (Some((stands, _)), Some(tower)) => near(stands, tower),
                        (stands, tower) => stands.is_none() && tower.is_none(),
                    }
            };
            assert!(
                turns.iter().any(same),
                "{}: {own:?} {turns:?}",
                printer.machine
            );
        }
        assert!(!done.warnings.iter().any(|said| said.contains("tower")));
    }
}

/// The Arrange button's way (ArrangeJob.cpp `prepare_arrange_polygon`) keeps
/// the same room: a tower dragged well to the right of its block, where the
/// next would stand, stays there.
#[test]
fn the_arrange_button_leaves_room_for_the_towers() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("blocks.3mf");
    let blocks = [90.0, 115.0].map(|x| Object {
        own: &[("prime_tower_offset_x", "40")],
        ..halves(U1.tall, [x, 90.0])
    });
    project(&path, &blocks);
    let (chosen, overrides) = told(&U1, "");
    let settings = edge_engine::settled(&chosen, &overrides, None).unwrap();
    let bed = Bed::of([0.5, 1.0, 270.5, 271.0]);
    let mut model = Model::open(&path).unwrap();
    let options = ArrangeOptions::default();
    let all = ArrangeScope::All { leave: &[] };
    (model.arrange_with(Some(&bed), Some(&settings), &options, all)).unwrap();
    assert_eq!(model.plates().len(), 1);
    let done = printed(model.place(None).unwrap(), &chosen, &overrides).unwrap();
    let turns = turns(&U1, &done.text);
    assert_eq!(turns.len(), 2);
    for turn in &turns {
        let ([left, ..], _) = turn.tower.unwrap();
        let middle = (turn.print[0] + turn.print[2]) / 2.0;
        // Its corner, less its brim.
        assert!((left - middle - 40.0 + 4.914).abs() < 0.03, "{turns:?}");
    }
    assert!(!done.warnings.iter().any(|said| said.contains("tower")));
}

/// What is drawn on the plate before anything is sliced: the towers where
/// the slice then lays them, and where one was dragged to and can't stand.
#[test]
fn the_towers_planned_are_those_laid() {
    type Told = &'static [(&'static str, &'static str)];
    let moved: Told = &[
        ("prime_tower_offset_x", "-10"),
        ("prime_tower_offset_y", "25"),
    ];
    let onto: Told = &[("prime_tower_offset_x", "1")];
    // The U1's head needs more room than there is where it is dragged to.
    for (printer, own, rejected) in [
        (&U1, &[][..], false),
        (&U1, moved, true),
        (&X1C, &[], false),
        (&X1C, moved, false),
        (&X1C, onto, true),
    ] {
        let objects = dragged(printer.tall, own);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("blocks.3mf");
        project(&path, &objects);
        let (chosen, overrides) = told(printer, "");
        let job = || {
            let loaded = Model::open(&path).unwrap().place(None).unwrap();
            edge_engine::prepare(loaded, &chosen, &overrides).unwrap()
        };
        let planned = edge_engine::planned_towers(job()).unwrap();
        let laid = edge_engine::slice(job(), &Unwatched).unwrap().own_towers();
        assert_eq!(planned.len(), 2);
        assert_eq!(laid.len(), 2);
        assert_eq!([planned[0].object, planned[1].object], [0, 1]);
        assert!((planned[0].middle[0] - 70.0).abs() < 1e-6, "{planned:?}");
        assert_eq!(planned[0].rejected, rejected);
        assert!(!planned[1].rejected);
        if own == onto {
            assert_eq!(planned[0].corner, [71.0, 70.0]);
        }
        for (planned, laid) in planned.iter().zip(&laid).filter(|(one, _)| !one.rejected) {
            for axis in [0, 1] {
                let ground = planned.ground.iter().map(|p| p[axis]);
                // The plan goes by a size worked out beforehand, a little
                // larger; the slice's reaches to the outside of its lines.
                let least = ground.clone().fold(f64::MAX, f64::min);
                let most = ground.fold(f64::MIN, f64::max);
                let off = [laid.ground[axis] - least, laid.ground[axis + 2] - most];
                assert!((-0.3..1.5).contains(&off[0]), "{off:?}");
                assert!((-3.0..0.3).contains(&off[1]), "{off:?}");
            }
        }
    }
    // By layer, or without the setting, there are none.
    for set in [
        r#""print_sequence": "by layer""#,
        r#""prime_tower_per_object": "0""#,
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("blocks.3mf");
        project(&path, &dragged(U1.tall, &[]));
        let (chosen, overrides) = told(&U1, set);
        let loaded = Model::open(&path).unwrap().place(None).unwrap();
        let job = edge_engine::prepare(loaded, &chosen, &overrides).unwrap();
        assert_eq!(edge_engine::planned_towers(job).unwrap(), []);
    }
}

/// What Prepare says of a plate before it is sliced
/// ([`edge_engine::Model::clearances`]) is what the slice then says of it:
/// copies nearer and farther apart, on a raft that takes them above the
/// rods, with a prime tower each, and on a part of the bed kept clear.
#[test]
fn what_is_shown_before_slicing_is_what_the_slice_refuses() {
    // Rods low enough for small blocks to reach.
    const LOW: &str =
        r#""extruder_clearance_height_to_rod": "6", "extruder_clearance_height_to_lid": "12""#;
    const RAFT: &str = r#""raft_layers": "12""#;
    const NO_TOWERS: &str = r#""prime_tower_per_object": "0""#;
    const KEPT: &str = r#""bed_exclude_area": ["0x0", "60x0", "60x60", "0x60"]"#;
    let bed = Bed {
        min: [0.0, 0.0],
        max: [270.0, 270.0],
    };
    let mut refused = 0;
    let mut told_apart = Vec::new();
    let mut ground = std::collections::BTreeMap::new();
    for (what, tall, set) in [
        ("plain", 3.25, format!("{LOW}, {NO_TOWERS}")),
        ("as high as the rods", 5.25, format!("{LOW}, {NO_TOWERS}")),
        ("on a raft", 5.25, format!("{LOW}, {NO_TOWERS}, {RAFT}")),
        ("over the lid", 13.25, format!("{LOW}, {NO_TOWERS}")),
        ("with towers", 5.25, LOW.to_owned()),
        ("with towers on a raft", 5.25, format!("{LOW}, {RAFT}")),
        ("kept clear", 3.25, format!("{LOW}, {NO_TOWERS}, {KEPT}")),
    ] {
        for apart in [70.0, 95.0, 100.0, 120.0, 150.0] {
            // Side by side, and one behind the other.
            for by in [[apart, 0.0], [0.0, apart]] {
                let at = [50.0, 50.0];
                let objects = [
                    halves(tall, at),
                    halves(tall, [at[0] + by[0], at[1] + by[1]]),
                ];
                let dir = tempfile::tempdir().unwrap();
                let path = dir.path().join("blocks.3mf");
                project(&path, &objects);
                let model = Model::open(&path).unwrap();
                let (chosen, overrides) = told(&U1, &set);
                let settings = edge_engine::settled(&chosen, &overrides, None).unwrap();
                let plate = model.plates()[0].id();
                assert!(model.needs_room(plate, &settings));
                let room = model.room(plate, &settings).unwrap();
                let found = model.clearances(&bed, 0, &room, &[]).unwrap();
                let shown: Vec<String> = found.refused.iter().map(|why| why.to_string()).collect();
                let sliced = slice(&U1, &objects, &set).map(|_| String::new());
                let sliced = sliced.unwrap_or_else(|error| error);
                assert_eq!(shown.join("\n"), sliced, "{what}, {by:?}");
                refused += usize::from(!sliced.is_empty());
                told_apart.push((what, sliced.is_empty()));
                // The box round the first one's outline.
                let across = |axis: usize| {
                    let of = || found.copies[0].outline.iter().map(|at| at[axis]);
                    of().fold(f64::MIN, f64::max) - of().fold(f64::MAX, f64::min)
                };
                ground.insert(what, across(0) * across(1));
            }
        }
    }
    // The raft decides some of them, and the towers take ground of their own.
    let ok = |what: &str| -> Vec<bool> {
        (told_apart.iter().filter(|one| one.0 == what))
            .map(|one| one.1)
            .collect()
    };
    assert!(refused > 10 && refused < 60, "{refused}");
    assert_ne!(ok("as high as the rods"), ok("on a raft"));
    assert!(ground["with towers"] > 1.2 * ground["as high as the rods"]);
}
