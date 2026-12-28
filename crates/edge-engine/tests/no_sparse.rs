//! A prime tower that leaves out the layers with no tool change
//! (`wipe_tower_no_sparse_layers`): it stands only as tall as the layers
//! it is laid on, the nozzle goes down to it there and nothing it does down
//! there crosses the print, and a plate where the toolhead would meet the
//! print is refused with the reference's words.

use std::path::{Path, PathBuf};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Chosen, Model, Overrides, Unwatched};
use edge_mesh::{Mesh, primitives::cuboid};

fn reference(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(path)
}

/// A post 20 mm square and 14 mm tall in filament 1 with two bands of
/// filament 2 round it, 3 to 4 mm and 9 to 10 mm up (tools/make_fixture.py
/// `bands`): tool changes on the bands' layers only. Each piece is its own
/// part, a hair apart from the next where no layer is cut, in the middle
/// of the bed.
fn bands(dir: &Path) -> Model {
    let pieces = [
        (0.0, 3.0),
        (3.0, 4.0),
        (4.0, 9.0),
        (9.0, 10.0),
        (10.0, 14.0),
    ];
    let soup = pieces.iter().enumerate().flat_map(|(index, (low, high))| {
        let low = if index == 0 { *low } else { low + 0.02 };
        cuboid([125.5, 126.0, low], [145.5, 146.0, *high])
    });
    let mesh = Mesh::from_triangle_soup(soup);
    let path = dir.join("bands.stl");
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.split_to_parts(None, object).unwrap();
    let parts = model.objects()[0].shape().part_ids().to_vec();
    assert_eq!(parts.len(), 5);
    // The parts in the order they stand, from the bottom.
    let mut by_height: Vec<(f32, u64)> = (model.objects()[0].shape().parts().iter())
        .zip(&parts)
        .map(|(part, id)| (part.mesh.bounds().unwrap().0[2], *id))
        .collect();
    by_height.sort_by(|a, b| a.0.total_cmp(&b.0));
    let banded = [by_height[1].1, by_height[3].1];
    model
        .set_part_filament(None, object, &banded, Some(2))
        .unwrap();
    model
}

/// The same post with its two bands in filament 2 on one half only, the
/// half at the larger x: on the bands' layers the filament changes in the
/// middle of the layer, with the nozzle over the post (the reference's
/// test of aceRage/EdgeSlicer#1020, `halves.stl`).
fn halves(dir: &Path) -> Model {
    let mut soup = Vec::new();
    for (index, (low, high, split)) in [
        (0.0, 3.0, false),
        (3.0, 4.0, true),
        (4.0, 9.0, false),
        (9.0, 10.0, true),
        (10.0, 14.0, false),
    ]
    .into_iter()
    .enumerate()
    {
        let low = if index == 0 { low } else { low + 0.02 };
        if split {
            soup.extend(cuboid([125.5, 126.0, low], [135.49, 146.0, high]));
            soup.extend(cuboid([135.51, 126.0, low], [145.5, 146.0, high]));
        } else {
            soup.extend(cuboid([125.5, 126.0, low], [145.5, 146.0, high]));
        }
    }
    let mesh = Mesh::from_triangle_soup(soup);
    let path = dir.join("halves.stl");
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.split_to_parts(None, object).unwrap();
    let parts = model.objects()[0].shape().part_ids().to_vec();
    assert_eq!(parts.len(), 7);
    // The halves at the larger x of the bands, by where they start.
    let banded: Vec<u64> = (model.objects()[0].shape().parts().iter())
        .zip(&parts)
        .filter(|(part, _)| part.mesh.bounds().unwrap().0[0] > 135.0)
        .map(|(_, id)| *id)
        .collect();
    assert_eq!(banded.len(), 2);
    model
        .set_part_filament(None, object, &banded, Some(2))
        .unwrap();
    model
}

/// Two filaments' presets on one printer, as shipped.
fn printer(vendor: &str, machine: &str, process: &str, filament: &str) -> Chosen {
    let vendor = Vendor::open(&reference("resources/profiles"), vendor).unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let filament = preset(Kind::Filament, filament);
    Chosen {
        machine: Some(preset(Kind::Machine, machine)),
        process: Some(preset(Kind::Process, process)),
        filaments: vec![filament.clone(), filament],
    }
}

/// A Snapmaker U1 with two filaments of PLA, its presets as shipped.
fn u1() -> Chosen {
    printer(
        "Snapmaker",
        "Snapmaker U1 (0.4 nozzle)",
        "0.20mm Standard @Snapmaker U1 (0.4 nozzle)",
        "Generic PLA @U1 0.4 nozzle",
    )
}

fn slice(model: &Model, set: &str) -> Result<String, String> {
    slice_on(model, &u1(), set)
}

fn slice_on(model: &Model, chosen: &Chosen, set: &str) -> Result<String, String> {
    let overrides = Overrides {
        settings: Settings::from_json(set).unwrap(),
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).unwrap(), chosen, &overrides).unwrap();
    let sliced = edge_engine::slice(job, &Unwatched).map_err(|error| error.to_string())?;
    let gcode = sliced
        .gcode("2001-01-01 at 00:00:00")
        .map_err(|error| error.to_string())?;
    Ok(String::from_utf8(gcode.text).unwrap())
}

/// One move as the file has it: where from and to, the nozzle's height,
/// the top of the layer being printed, and whether it laid the tower.
struct Move {
    from: [f64; 2],
    to: [f64; 2],
    z: f64,
    layer_top: f64,
    tower: bool,
    /// Whether it is a wall or fill of the part.
    part: bool,
    extruding: bool,
}

fn moves(gcode: &str) -> Vec<Move> {
    let (mut at, mut z, mut top, mut relative) = ([0.0f64; 2], 0.0f64, 0.0f64, false);
    let mut feature = String::new();
    let mut out = Vec::new();
    for line in gcode.lines() {
        let line = line.trim();
        if let Some(value) = line.strip_prefix(";Z:") {
            top = value.parse().unwrap();
            continue;
        }
        if let Some(name) = line.strip_prefix(";TYPE:") {
            feature = name.to_owned();
            continue;
        }
        let code = line.split(';').next().unwrap_or("");
        let mut words = code.split_whitespace();
        match words.next() {
            Some("G90") => relative = false,
            Some("G91") => relative = true,
            Some("G0" | "G1") => {
                let word = |letter: char| {
                    code.split_whitespace()
                        .skip(1)
                        .find_map(|word| word.strip_prefix(letter)?.parse::<f64>().ok())
                };
                if let Some(to) = word('Z') {
                    z = if relative { z + to } else { to };
                }
                if relative {
                    continue;
                }
                let to = [word('X').unwrap_or(at[0]), word('Y').unwrap_or(at[1])];
                out.push(Move {
                    from: at,
                    to,
                    z,
                    layer_top: top,
                    tower: feature == "Prime tower",
                    part: feature.contains("wall") || feature.contains("infill"),
                    // Pushing filament back without moving lays nothing.
                    extruding: word('E').is_some_and(|e| e > 0.0) && to != at,
                });
                at = to;
            }
            _ => {}
        }
    }
    out
}

/// Whether a straight move from `a` to `b` crosses the box `low`..`high`.
fn crosses(a: [f64; 2], b: [f64; 2], low: [f64; 2], high: [f64; 2]) -> bool {
    // Liang-Barsky clipping of the segment against the box.
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    let d = [b[0] - a[0], b[1] - a[1]];
    for axis in 0..2 {
        for (p, q) in [
            (-d[axis], a[axis] - low[axis]),
            (d[axis], high[axis] - a[axis]),
        ] {
            if p == 0.0 {
                if q < 0.0 {
                    return false;
                }
            } else {
                let r = q / p;
                if p < 0.0 {
                    t0 = t0.max(r);
                } else {
                    t1 = t1.min(r);
                }
            }
        }
    }
    t0 <= t1
}

const ON: &str = r#"{"wipe_tower_no_sparse_layers": "1"}"#;

#[test]
fn the_tower_stands_as_tall_as_the_layers_it_is_laid_on() {
    let dir = tempfile::tempdir().unwrap();
    let model = bands(dir.path());
    let gcode = slice(&model, ON).unwrap();
    let moves = moves(&gcode);
    // The tower's lines, by the layer they are laid on and their height.
    let mut laid: Vec<(f64, f64)> = Vec::new();
    for laying in moves
        .iter()
        .filter(|laying| laying.tower && laying.extruding)
    {
        if laid.last().is_none_or(|(top, _)| *top != laying.layer_top) {
            laid.push((laying.layer_top, laying.z));
        }
        // All of a layer's tower at the one height.
        assert_eq!(laid.last().unwrap().1, laying.z);
    }
    // On the four layers the bands start and end on, one 0.2 mm tower
    // layer on another, as the reference lays them.
    assert_eq!(
        laid,
        vec![(3.25, 0.2), (4.25, 0.4), (9.25, 0.6), (10.25, 0.8)]
    );
}

/// Bambu's tower is planned on every layer, and those with no change are
/// not written: laid at their own heights they would stand where the next
/// change goes down to.
#[test]
fn bambus_tower_stands_as_tall_as_the_layers_it_is_laid_on() {
    let dir = tempfile::tempdir().unwrap();
    let x1c = printer(
        "BBL",
        "Bambu Lab X1 Carbon 0.4 nozzle",
        "0.20mm Standard @BBL X1C",
        "Bambu PLA Basic @BBL X1C",
    );
    let gcode = slice_on(&bands(dir.path()), &x1c, ON).unwrap();
    // The heights the tower's lines are laid at, in the order they are.
    let (mut z, mut relative, mut tower, mut laid) = (0.0, false, false, Vec::new());
    for line in gcode.lines() {
        if let Some(feature) = line.strip_prefix("; FEATURE: ") {
            tower = feature == "Prime tower";
        }
        let code = line.split(';').next().unwrap_or("");
        let word = |letter: char| {
            code.split_whitespace()
                .skip(1)
                .find_map(|word| word.strip_prefix(letter)?.parse::<f64>().ok())
        };
        match code.split_whitespace().next() {
            Some("G90") => relative = false,
            Some("G91") => relative = true,
            Some("G0" | "G1" | "G2" | "G3") => {
                z = word('Z').filter(|_| !relative).unwrap_or(z);
                if tower
                    && word('X').is_some()
                    && word('E').is_some_and(|e| e > 0.0)
                    && laid.last() != Some(&z)
                {
                    laid.push(z);
                }
            }
            _ => {}
        }
    }
    assert_eq!(laid, [0.2, 0.4, 0.6, 0.8]);
}

#[test]
fn down_on_the_tower_the_nozzle_keeps_out_of_the_print() {
    let dir = tempfile::tempdir().unwrap();
    let model = bands(dir.path());
    let gcode = slice(&model, ON).unwrap();
    let moves = moves(&gcode);
    // The post, from its walls and fill, and half a line round.
    let (mut low, mut high) = ([f64::MAX; 2], [f64::MIN; 2]);
    for laying in moves
        .iter()
        .filter(|laying| laying.extruding && laying.part)
    {
        if laying.layer_top > 0.0 && laying.layer_top < 14.1 {
            for point in [laying.from, laying.to] {
                low = [low[0].min(point[0]), low[1].min(point[1])];
                high = [high[0].max(point[0]), high[1].max(point[1])];
            }
        }
    }
    let (low, high) = (
        [low[0] - 0.25, low[1] - 0.25],
        [high[0] + 0.25, high[1] + 0.25],
    );
    // Every move made lower than the layer being printed, travel and
    // extrusion alike, keeps clear of the post: the post stands to the
    // layer below already.
    let below: Vec<&Move> = moves
        .iter()
        .filter(|laying| laying.layer_top > 0.0 && laying.z < laying.layer_top - 0.21)
        .collect();
    assert!(below.len() > 100, "the tower is laid below the layers");
    for laying in &below {
        assert!(
            !crosses(laying.from, laying.to, low, high),
            "a move at {} mm on the layer up to {} mm crosses the post: {:?} to {:?}",
            laying.z,
            laying.layer_top,
            laying.from,
            laying.to
        );
    }
    // And the nozzle goes down to the tower and up off it straight, not
    // on a slope that would cross the post on its way.
    for pair in moves.windows(2) {
        let (before, after) = (&pair[0], &pair[1]);
        if (after.z - before.z).abs() > 1.0 {
            assert_eq!(
                after.from, after.to,
                "from {} to {} mm in place",
                before.z, after.z
            );
        }
    }
}

#[test]
fn a_tower_beside_the_print_is_refused_and_one_clear_of_it_is_not() {
    let dir = tempfile::tempdir().unwrap();
    let model = bands(dir.path());
    // Where the U1 puts it, far from the post in the middle of the bed.
    assert!(slice(&model, ON).is_ok());
    // Beside the post, within the head's radius of it: the head would
    // come down on it.
    let beside = r#"{"wipe_tower_no_sparse_layers": "1", "wipe_tower_x": ["160"],
        "wipe_tower_y": ["126"]}"#;
    let refused = slice(&model, beside).unwrap_err();
    assert_eq!(refused, edge_tower::CLEARANCE_ERROR);
    // The same with the tower laid on every layer is no matter.
    assert!(
        slice(
            &model,
            r#"{"wipe_tower_x": ["160"], "wipe_tower_y": ["126"]}"#
        )
        .is_ok()
    );
}

/// Prepare shows the same before the plate is sliced: rings round the tower,
/// and which objects are in the head's way beside it.
#[test]
fn a_tower_beside_the_print_is_told_of_before_slicing() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = bands(dir.path());
    let bed = edge_engine::Bed {
        min: [0.0, 0.0],
        max: [270.0, 270.0],
    };
    // A plate to stand on.
    let copy = model.objects()[0].copies()[0].id();
    let (at, _) = model.in_scene(Some(&bed), copy).unwrap();
    model.set_transforms(Some(&bed), &[(copy, at)]).unwrap();
    let plate = model.plates()[0].id();
    let (mut clear, mut close) = (0, 0);
    for x in ["15", "60", "85", "160", "200", "235"] {
        let set = format!(
            r#"{{"wipe_tower_no_sparse_layers": "1", "wipe_tower_x": ["{x}"], "wipe_tower_y": ["126"]}}"#
        );
        let overrides = Overrides {
            settings: Settings::from_json(&set).unwrap(),
            ..Overrides::default()
        };
        let settings = edge_engine::settled(&u1(), &overrides, None).unwrap();
        assert!(model.needs_room(plate, &settings));
        let room = model.room(plate, &settings).unwrap();
        let found = model.clearances(&bed, 0, &room, &[]).unwrap();
        assert!(found.back_down && !found.rings.is_empty() && found.copies.len() == 1);
        let refused = slice(&model, &set).is_err_and(|said| said == edge_tower::CLEARANCE_ERROR);
        assert_eq!(found.tower_in_the_way(), refused, "{x}");
        *(if refused { &mut close } else { &mut clear }) += 1;
    }
    assert!(clear > 0 && close > 0, "{clear} {close}");
    let all = edge_engine::settled(&u1(), &Overrides::default(), None).unwrap();
    assert!(!model.needs_room(plate, &all));
}

#[test]
fn layers_without_a_change_are_laid_as_one_at_the_print_s_height() {
    let dir = tempfile::tempdir().unwrap();
    let model = bands(dir.path());
    let set = r#""layer_height": "0.1", "initial_layer_print_height": "0.25""#;
    let on = format!(r#"{{"wipe_tower_sparse_layers_combination": "1", {set}}}"#);
    let gcode = slice(&model, &on).unwrap();
    let laid: Vec<(f64, f64)> = {
        let mut laid: Vec<(f64, f64)> = Vec::new();
        for laying in moves(&gcode).iter().filter(|at| at.tower && at.extruding) {
            if laid.last().is_none_or(|(top, _)| *top != laying.layer_top) {
                laid.push((laying.layer_top, laying.z));
            }
        }
        laid
    };
    assert!(laid.iter().all(|(top, z)| (top - z).abs() < 1e-6));
    // Up to the U1's 0.32 mm a layer: three of 0.1 mm at a time below the
    // first band, which starts at 3.05 mm, the last of them shorter.
    let tops: Vec<f64> = laid.iter().map(|(top, _)| *top).collect();
    assert_eq!(tops[..4], [0.25, 0.55, 0.85, 1.15], "{tops:?}");
    assert!(tops.contains(&2.95) && tops.contains(&3.05), "{tops:?}");
    // Each says how high it is, and the print's own lines theirs.
    let second = gcode.split(";LAYER_CHANGE\n").nth(4).unwrap();
    let said: Vec<&str> = (second.lines())
        .filter(|line| line.starts_with(";HEIGHT:") || line.starts_with(";TYPE:Prime"))
        .collect();
    assert_eq!(
        said[..3],
        [";HEIGHT:0.100", ";TYPE:Prime tower", ";HEIGHT:0.3"]
    );
    assert!(said[3..].contains(&";HEIGHT:0.1"), "{said:?}");
}

#[test]
fn with_the_setting_off_nothing_changes() {
    let dir = tempfile::tempdir().unwrap();
    let model = bands(dir.path());
    let off = slice(&model, r#"{"wipe_tower_no_sparse_layers": "0"}"#).unwrap();
    let plain = slice(&model, "{}").unwrap();
    assert_eq!(off, plain);
    // The tower stands on every layer up to the last change, at the layer.
    let moves = moves(&off);
    assert!(
        moves
            .iter()
            .filter(|laying| laying.tower && laying.extruding)
            .all(|laying| (laying.z - laying.layer_top).abs() < 1e-6)
    );
}

/// What [`low_off_the_tower`] finds in a file.
#[derive(Debug, Default)]
struct Lows {
    /// Lines that had the nozzle below the layer, on the tower.
    on_tower: usize,
    /// Lines that had it below the layer anywhere else, as written.
    off_tower: Vec<String>,
}

/// Every line that moves the nozzle, travel, extrusion, or the filament
/// alone (a retraction, a push back), with the nozzle lower than the top
/// of the layer printed last, sorted by whether it is over the prime tower:
/// the footprint of everything laid as tower, grown by `margin`, which a
/// move must start and end in. A new layer's top counts from the first
/// move that reaches it, so the old tool finishing at the last layer's
/// height is not taken for a fall. Reads this engine's files and the
/// reference's alike: arcs end where they say, a relative move
/// (`G91`) moves by what it says.
fn low_off_the_tower(gcode: &str, margin: f64) -> Lows {
    // One pass for the tower's footprint, one for the moves.
    let mut tower = ([f64::MAX; 2], [f64::MIN; 2]);
    let mut lows = Lows::default();
    for pass in 0..2 {
        let (mut at, mut z, mut relative) = ([0.0f64; 2], 0.0f64, false);
        let (mut top, mut coming): (Option<f64>, Option<f64>) = (None, None);
        let mut on_tower = false;
        for line in gcode.lines() {
            let line = line.trim();
            let tag = line
                .strip_prefix(";Z:")
                .or_else(|| line.strip_prefix("; Z_HEIGHT:"));
            if let Some(value) = tag {
                coming = value.trim().parse().ok();
                continue;
            }
            if let Some(name) = line.strip_prefix(";TYPE:") {
                on_tower = name == "Prime tower";
                continue;
            }
            if let Some(name) = line.strip_prefix("; FEATURE:") {
                on_tower = name.trim() == "Prime tower";
                continue;
            }
            let code = line.split(';').next().unwrap_or("");
            let mut words = code.split_whitespace();
            match words.next() {
                Some("G90") => relative = false,
                Some("G91") => relative = true,
                Some("G0" | "G1" | "G2" | "G3") => {
                    let word = |letter: char| {
                        code.split_whitespace()
                            .skip(1)
                            .find_map(|word| word.strip_prefix(letter)?.parse::<f64>().ok())
                    };
                    let axis = |letter: char, now: f64| match word(letter) {
                        Some(v) if relative => now + v,
                        Some(v) => v,
                        None => now,
                    };
                    let (from, was) = (at, z);
                    at = [axis('X', at[0]), axis('Y', at[1])];
                    z = axis('Z', z);
                    if pass == 0 {
                        if on_tower && word('E').is_some_and(|e| e > 0.0) && at != from {
                            for point in [from, at] {
                                tower.0 = [tower.0[0].min(point[0]), tower.0[1].min(point[1])];
                                tower.1 = [tower.1[0].max(point[0]), tower.1[1].max(point[1])];
                            }
                        }
                        continue;
                    }
                    // The start against the layer it was on, the end
                    // against the one it reached.
                    let before = top;
                    if let Some(new) = coming.filter(|new| z >= new - 1e-3) {
                        top = Some(new);
                        coming = None;
                    }
                    let Some(top) = top else { continue };
                    if before.is_none_or(|before| was >= before - 1e-3) && z >= top - 1e-3 {
                        continue;
                    }
                    let inside = |point: [f64; 2]| {
                        (0..2).all(|axis| {
                            point[axis] >= tower.0[axis] - margin
                                && point[axis] <= tower.1[axis] + margin
                        })
                    };
                    if inside(from) && inside(at) {
                        lows.on_tower += 1;
                    } else {
                        lows.off_tower.push(format!(
                            "{line} (from {from:?} to {at:?} at {z} on the layer up to {top})"
                        ));
                    }
                }
                _ => {}
            }
        }
    }
    lows
}

/// The reference's own file before aceRage/EdgeSlicer#1020, at the first
/// of its tool changes in the middle of a layer (`halves.stl`, 0.3 mm
/// layers, a multi-tool Klipper printer, no ramming, "Tool change on wipe
/// tower" off, no sparse layers; work/cpp/dump_main/in_place_5.gcode, the
/// lines from the layer at 3.3 mm to the end of its tower block, with the
/// progress, width and speed limit lines and most of the tower's brim
/// left out). `append_tcr2` took the nozzle down to the tower's 0.3 mm
/// at the end of the post's wall, X49.775 Y49.985, pushed the filament
/// back there, and went up again for the change.
const REFERENCE_DESCENT_OVER_THE_PART: &str = r#";Z:3.3
G92 E0
;_SET_FAN_SPEED_CHANGING_LAYER
; printing object halves.stl id:0 copy 0
G1 E-.8 F1800 ; retract
G1 X49.827 Y52.145 Z3.7 F7200 ; move to first perimeter point
G1 X49.775 Y50.025 Z3.7 ; move to first perimeter point
G1 Z3.3 F720 ; restore layer Z
G1 E.8 F1800 ;  ; unretract
;TYPE:Outer wall
G1 F1037.293
G1 X49.775 Y59.775 E.46894 ; perimeter
G1 X40.225 Y59.775 E.45932 ; perimeter
G1 X40.225 Y40.225 E.94029 ; perimeter
G1 X49.775 Y40.225 E.45932 ; perimeter
G1 X49.775 Y49.985 E.46942 ; perimeter
; stop printing object halves.stl id:0 copy 0
G1 E-.8 F1800 ; retract
G1 Z.3 F720 ; Travel down to the last wipe tower layer.
G1 E.8 F1800 ;  ; unretract
;TYPE:Prime tower
;--------------------
; CP TOOLCHANGE START
; toolchange #1
; material : PLA -> PLA
;--------------------
M220 S100
; WIPE_TOWER_START
; CP TOOLCHANGE UNLOAD
M400
G1 E-.8 ; retract
G1 Z3.3 F720 ; Restore layer Z before toolchange to avoid collision with printed parts
G1 E.8 F1800 ;  ; unretract
G1 E-10 ; retract for toolchange
T1 ; change extruder
G1 E-.8 ; retract
G1 Z3.7 F720 ; normal lift Z
G1 X159.774 Y134.951 Z3.7 F7200 ; Travel to a Wipe Tower
G1 X175.049 Y134.951
G1 X175.049 Y146.75
G1 X169.75 Y146.75
G1  X169.750 Y146.750
G1  X169.250 Y146.250
G1 Z.3 F720 ; Force restore layer Z
G1 F7200
G1 E.8 F1800 ;  ; unretract
G1  Y146.750
; CP TOOLCHANGE WIPE
G1  X166.250  E0.1630 F594
G1 E-0.8000 F1800
G1  X170.750  F600
G1  X169.250  F240
G1  X168.750  F600
G1  Y146.250
G1  X169.750
G1  Y147.250
G1  X168.250
G1  Y145.750
G1  X170.250
G1  Y147.750
G1  X166.250 Y146.750   F594
G1 E0.8000 F1800
G1  X173.049 Y136.951
G1  Y150.049  E0.7117
G1  X136.951  E1.9613
G1  Y136.951  E0.7117
G1  X173.049  E1.9613
; WIPE_TOWER_END
G1 E-.8 ; retract
G1 Z3.3 F720 ; Travel back up to the topmost object layer.
G1 E.8 F1800 ;  ; unretract
"#;

#[test]
fn the_check_finds_the_reference_going_down_over_the_part() {
    let lows = low_off_the_tower(REFERENCE_DESCENT_OVER_THE_PART, 1.0);
    // Down at the post, the filament pushed back and pulled again there,
    // and up from it for the change.
    assert_eq!(lows.off_tower.len(), 4, "{:#?}", lows.off_tower);
    assert!(
        lows.off_tower[0].starts_with("G1 Z.3 F720 ; Travel down to the last wipe tower layer.")
    );
    assert!(lows.off_tower[1].starts_with("G1 E.8 F1800"));
    assert!(lows.off_tower[3].contains("Restore layer Z before toolchange"));
    // What it then does on the tower is not taken for a fault.
    assert!(lows.on_tower > 10);
}

/// Every printer and tower this engine lays a tower for without sparse
/// layers, with the filament changing first thing on a layer (`bands`)
/// and in the middle of one, the nozzle over the post (`halves`): the
/// nozzle is never lower than the layer anywhere but over the tower, not
/// to travel, lay a line or move the filament alone. On the reference
/// before aceRage/EdgeSlicer#1020 the in-place change (a multi-tool
/// printer, no ramming, "Tool change on wipe tower" off) failed this.
#[test]
fn the_nozzle_is_below_the_layer_only_over_the_tower() {
    let dir = tempfile::tempdir().unwrap();
    let u1 = u1();
    let x1c = printer(
        "BBL",
        "Bambu Lab X1 Carbon 0.4 nozzle",
        "0.20mm Standard @BBL X1C",
        "Bambu PLA Basic @BBL X1C",
    );
    let mk4 = printer(
        "Prusa",
        "Prusa MK4 MMU3 0.4 nozzle",
        "0.20mm SPEED @MK4 MMU3 0.4",
        "Generic PLA @Prusa MK4 MMU3",
    );
    let cases: [(&str, &Chosen, &str); 7] = [
        // A multi-tool printer that rams the filament put away on the
        // tower, as the U1 is shipped.
        ("rammed", &u1, r#""tool_change_on_wipe_tower": "0""#),
        (
            "rammed, change on the tower",
            &u1,
            r#""tool_change_on_wipe_tower": "1""#,
        ),
        // No ramming: the reference changed tool where the nozzle was.
        (
            "in place",
            &u1,
            r#""filament_multitool_ramming": ["0", "0"], "tool_change_on_wipe_tower": "0""#,
        ),
        (
            "not rammed, change on the tower",
            &u1,
            r#""filament_multitool_ramming": ["0", "0"], "tool_change_on_wipe_tower": "1""#,
        ),
        // One nozzle, the reference's WipeTower2.
        (
            "one nozzle",
            &u1,
            r#""single_extruder_multi_material": "1", "enable_filament_ramming": "0", "ooze_prevention": "0""#,
        ),
        // A printer of one nozzle as shipped, the reference's WipeTower2.
        // Its tower, as shipped, stands too near the post to go down to;
        // its start G-codes, the printer's and the filament's, match text
        // against patterns (`=~`), and its layer change G-codes ask for
        // `extruded_weight_total`, neither of which the templates here
        // have yet, so plain ones stand in for those four.
        (
            "Prusa MK4 MMU3",
            &mk4,
            r#""wipe_tower_x": ["20"], "wipe_tower_y": ["20"],
                "machine_start_gcode": "G28\nG1 Z5 F720",
                "filament_start_gcode": ["; filament start", "; filament start"],
                "before_layer_change_gcode": "; before the layer change",
                "layer_change_gcode": "; layer change\nG92 E0""#,
        ),
        // Bambu's tower on a Bambu Lab printer (on a multi-tool one it is
        // refused until nozzle grouping is planned).
        ("Bambu Lab X1 Carbon", &x1c, ""),
    ];
    let models = [("bands", bands(dir.path())), ("halves", halves(dir.path()))];
    for (name, chosen, set) in cases {
        let set = if set.is_empty() {
            ON.to_owned()
        } else {
            format!(r#"{{"wipe_tower_no_sparse_layers": "1", {set}}}"#)
        };
        for (shape, model) in &models {
            let gcode = slice_on(model, chosen, &set).unwrap();
            let lows = low_off_the_tower(&gcode, 1.0);
            assert!(
                lows.on_tower > 100,
                "{name}, {shape}: the tower is laid low"
            );
            assert!(
                lows.off_tower.is_empty(),
                "{name}, {shape}: {} lines below the layer off the tower: {:#?}",
                lows.off_tower.len(),
                &lows.off_tower[..lows.off_tower.len().min(10)]
            );
        }
    }
}

/// Each tool change in a file: whether anything was laid on its layer
/// before it, whether the nozzle was then over `post` (a box, grown by
/// half a line), and whether it was lower than the layer.
fn changes(gcode: &str, post: ([f64; 2], [f64; 2])) -> Vec<(bool, bool, bool)> {
    let (mut at, mut z, mut top, mut relative, mut laid) =
        ([0.0f64; 2], 0.0f64, None::<f64>, false, false);
    let mut out = Vec::new();
    for line in gcode.lines() {
        let line = line.trim();
        if let Some(value) = line.strip_prefix(";Z:") {
            top = value.parse().ok();
            laid = false;
            continue;
        }
        let code = line.split(';').next().unwrap_or("");
        let mut words = code.split_whitespace();
        match words.next() {
            Some("G90") => relative = false,
            Some("G91") => relative = true,
            Some(tool)
                if tool.len() > 1 && tool.starts_with('T') && tool[1..].parse::<u32>().is_ok() =>
            {
                let Some(top) = top else { continue };
                let over = (0..2)
                    .all(|axis| at[axis] > post.0[axis] - 0.25 && at[axis] < post.1[axis] + 0.25);
                out.push((laid, over, z < top - 1e-3));
            }
            Some("G0" | "G1" | "G2" | "G3") => {
                let word = |letter: char| {
                    code.split_whitespace()
                        .skip(1)
                        .find_map(|word| word.strip_prefix(letter)?.parse::<f64>().ok())
                };
                let axis = |letter: char, now: f64| match word(letter) {
                    Some(v) if relative => now + v,
                    Some(v) => v,
                    None => now,
                };
                let to = [axis('X', at[0]), axis('Y', at[1])];
                z = axis('Z', z);
                laid |= word('E').is_some_and(|e| e > 0.0) && to != at;
                at = to;
            }
            _ => {}
        }
    }
    out
}

/// "Tool change on wipe tower" (`tool_change_on_wipe_tower`), as the
/// reference has it after aceRage/EdgeSlicer#1020: off, a multi-tool
/// printer's tool that is not rammed is changed where the nozzle is, over
/// the post in the middle of a layer, at the layer's height or above,
/// and only first thing on a layer over the tower; on, always over the
/// tower. A rammed tool, one nozzle and Bambu's tower are not touched by
/// it.
#[test]
fn tool_change_on_wipe_tower_says_where_an_unrammed_tool_is_changed() {
    let dir = tempfile::tempdir().unwrap();
    let model = halves(dir.path());
    let post = ([125.5, 126.0], [145.5, 146.0]);
    let set = |extra: &str, on: bool| {
        format!(
            r#"{{"wipe_tower_no_sparse_layers": "1", "tool_change_on_wipe_tower": "{}"{extra}}}"#,
            u8::from(on)
        )
    };
    let unrammed = r#", "filament_multitool_ramming": ["0", "0"]"#;
    let off = slice(&model, &set(unrammed, false)).unwrap();
    let on = slice(&model, &set(unrammed, true)).unwrap();
    assert_ne!(off, on);
    let (in_place, at_tower) = (changes(&off, post), changes(&on, post));
    assert_eq!(in_place.len(), at_tower.len());
    // Ten in the middle of a layer, two first thing on one.
    assert_eq!(in_place.iter().filter(|change| change.0).count(), 10);
    assert_eq!(in_place.iter().filter(|change| !change.0).count(), 2);
    for (laid, over, low) in in_place {
        assert_eq!(
            over, laid,
            "changed over the post where, and only where, the layer was begun"
        );
        assert!(!low, "changed at the layer's height or above");
    }
    for (_, over, low) in at_tower {
        assert!(!over && !low, "changed over the tower");
    }
    // Where the tool is rammed, on one nozzle, and with Bambu's tower, the
    // setting changes nothing but its own line in the file.
    let without = |gcode: &str| {
        gcode
            .lines()
            .filter(|line| !line.starts_with("; tool_change_on_wipe_tower"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    for extra in [
        "",
        r#", "single_extruder_multi_material": "1", "enable_filament_ramming": "0", "ooze_prevention": "0""#,
        r#", "wipe_tower_type": "type1""#,
    ] {
        let off = slice(&model, &set(extra, false)).unwrap();
        let on = slice(&model, &set(extra, true)).unwrap();
        assert_eq!(without(&off), without(&on), "{extra}");
    }
}

/// `enable_pre_heating` with `ooze_prevention` on a tool changer: the tool
/// put away is told to cool once it stands over the tower and goes to and
/// fro there, down on the tower where its layers are left out, whether it
/// is rammed or not (WipeTower2.cpp `toolchange_Unload`); the plastic is
/// the same.
#[test]
fn a_tool_cools_over_the_tower_before_it_is_put_away() {
    let dir = tempfile::tempdir().unwrap();
    let model = halves(dir.path());
    let set = |on: bool, extra: &str| {
        format!(
            r#"{{"wipe_tower_no_sparse_layers": "1", "enable_pre_heating": "{}",
                "filament_pre_cooling_temperature": ["200", "190"]{extra}}}"#,
            u8::from(on)
        )
    };
    let fed = |gcode: &str| -> f64 {
        (moves(gcode).iter())
            .filter(|step| step.extruding)
            .map(|step| (step.to[0] - step.from[0]).hypot(step.to[1] - step.from[1]))
            .sum()
    };
    for (extra, rammed) in [
        ("", true),
        (r#", "filament_multitool_ramming": ["0", "0"]"#, false),
    ] {
        let off = slice(&model, &set(false, extra)).unwrap();
        let on = slice(&model, &set(true, extra)).unwrap();
        assert!(!off.contains("tower pre-cool"), "rammed: {rammed}");
        assert!((fed(&off) - fed(&on)).abs() < 1e-3, "rammed: {rammed}");
        let lines: Vec<&str> = on.lines().collect();
        let told: Vec<usize> = (0..lines.len())
            .filter(|at| lines[*at].ends_with(";cooldown tower pre-cool"))
            .collect();
        assert!(told.len() >= 8, "rammed: {rammed}, {}", told.len());
        let mut in_hand = 0;
        let mut next = told.iter().peekable();
        for (at, line) in lines.iter().enumerate() {
            if let Some(tool) = line.strip_prefix('T')
                && let Ok(tool) = tool.parse::<usize>()
            {
                in_hand = tool;
            }
            if next.next_if(|told| **told == at).is_none() {
                continue;
            }
            // The tool in hand, to its own temperature, and then to its
            // standby one once it is done there, unless it is wanted again
            // so soon that it is warmed instead.
            let own = [200, 190][in_hand];
            let start = format!("M104 S{own} T{in_hand} ;");
            assert!(line.starts_with(&start), "{line}, not {start}");
            let after = &lines[at..(at + 60).min(lines.len())];
            assert!(
                after.iter().any(|line| *line == "; removed M104"
                    || line.starts_with("M104")
                        && line.contains(&format!(" T{in_hand} "))
                        && line.ends_with(";cooldown")),
                "{after:#?}"
            );
        }
        // To and fro on the tower, off the part.
        let stays = lines
            .iter()
            .filter(|line| **line == "; tower pre-cool travel")
            .count();
        assert!(stays > 0 && stays <= told.len(), "{stays} of {told:?}");
    }
    // A time cut short is said, of the filament it is.
    let overrides = Overrides {
        settings: Settings::from_json(
            r#"{"enable_pre_heating": "1", "tower_precool_max_time": "12",
                "filament_pre_cooling_temperature": ["190", "200"]}"#,
        )
        .unwrap(),
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).unwrap(), &u1(), &overrides).unwrap();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    let said: Vec<&String> = (sliced.notes())
        .filter(|note| note.starts_with("tower_precool_max_time") || note.contains("pre_heating"))
        .collect();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].contains(": filament 1 needs about 15 s"),
        "{said:?}"
    );
}
