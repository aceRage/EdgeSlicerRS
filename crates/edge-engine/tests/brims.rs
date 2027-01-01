//! What holds a part down and keeps draughts off it, sliced from a model:
//! brim ears a project has put by hand, a brim beside another object's
//! raft, and a skirt that goes on to the top as a shield.

use std::{
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Bed, Chosen, Model, Overrides, Saving, Sliced, Unwatched};
use edge_extrusion::{ExtrusionLoop, Role};
use edge_geom::unscaled;
use edge_mesh::{Mesh, primitives::cuboid};

const U1: Bed = Bed {
    min: [0.5, 1.0],
    max: [270.5, 271.0],
};

/// Blocks 12 mm wide and 4 mm tall at these x, each an object of its own.
fn blocks(dir: &Path, at: &[f32]) -> Model {
    let soup = (at.iter()).flat_map(|x| cuboid([*x, 130.0, 0.0], [x + 12.0, 142.0, 4.0]));
    let path = dir.join("blocks.stl");
    let mesh = Mesh::from_triangle_soup(soup);
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    if at.len() > 1 {
        let object = model.objects()[0].id();
        model.split_to_objects(Some(&U1), object).unwrap();
    }
    assert_eq!(model.objects().len(), at.len());
    model
}

/// Sliced for a Snapmaker U1 with PLA, its presets as shipped but for
/// `set`; or why it was refused.
fn slice(model: &Model, set: &str) -> Result<Sliced, String> {
    slice_placed(model.place(None).unwrap(), set)
}

/// As [`slice`], of what a model puts on the bed.
fn slice_placed(placed: edge_engine::Loaded, set: &str) -> Result<Sliced, String> {
    slice_in(1, placed, set)
}

/// As [`slice_placed`], with so many filaments loaded, all alike.
fn slice_in(filaments: usize, placed: edge_engine::Loaded, set: &str) -> Result<Sliced, String> {
    let profiles: PathBuf =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/EdgeSlicer/resources/profiles");
    let vendor = Vendor::open(&profiles, "Snapmaker").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let chosen = Chosen {
        machine: Some(preset(Kind::Machine, "Snapmaker U1 (0.4 nozzle)")),
        process: Some(preset(
            Kind::Process,
            "0.20mm Standard @Snapmaker U1 (0.4 nozzle)",
        )),
        filaments: vec![preset(Kind::Filament, "Generic PLA @U1 0.4 nozzle"); filaments],
    };
    let overrides = Overrides {
        settings: Settings::from_json(set).unwrap(),
        ..Overrides::default()
    };
    edge_engine::prepare(placed, &chosen, &overrides)
        .and_then(|job| edge_engine::slice(job, &Unwatched))
        .map_err(|error| error.to_string())
}

/// The model's file with brim ears put on its first object: x, y, z in the
/// object and a radius, each.
fn with_ears(dir: &Path, model: &Model, ears: &str) -> Model {
    let plain = dir.join("plain.3mf");
    model.save(&plain, &Saving::None, Some(&U1)).unwrap();
    let mut from = zip::ZipArchive::new(Cursor::new(std::fs::read(&plain).unwrap())).unwrap();
    let mut to = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for index in 0..from.len() {
        let mut entry = from.by_index(index).unwrap();
        let mut held = Vec::new();
        entry.read_to_end(&mut held).unwrap();
        let name = entry.name().unwrap().into_owned();
        to.start_file(name, options).unwrap();
        to.write_all(&held).unwrap();
    }
    to.start_file("Metadata/brim_ear_points.txt", options)
        .unwrap();
    write!(to, "brim_points_format_version=0\nobject_id=1|{ears}\n").unwrap();
    let path = dir.join("ears.3mf");
    std::fs::write(&path, to.finish().unwrap().into_inner()).unwrap();
    Model::open(&path).unwrap()
}

fn of(sliced: &Sliced, layer: usize, role: Role) -> Vec<&ExtrusionLoop> {
    (sliced.around[layer].iter())
        .filter(|line| line.role == role)
        .collect()
}

/// The points of some loops, in mm.
fn points(loops: &[&ExtrusionLoop]) -> Vec<(f64, f64)> {
    (loops.iter())
        .flat_map(|line| &line.polygon.points)
        .map(|point| (unscaled(point.x), unscaled(point.y)))
        .collect()
}

#[test]
fn ears_put_by_hand_are_laid_at_their_places_on_the_bed() {
    let dir = tempfile::tempdir().unwrap();
    let block = blocks(dir.path(), &[100.0]);
    // An object's own places are the model's: one ear at its left front
    // corner, one at the middle of its top, which is not on the bed.
    let model = with_ears(dir.path(), &block, "100 130 0 5 106 136 4 5");
    let set = r#"{"brim_type": "painted", "brim_width": "0"}"#;
    let sliced = slice(&model, set).unwrap();
    let low = (sliced.layers[0].regions.iter())
        .flat_map(|island| &island.contour.points)
        .fold((f64::MAX, f64::MAX), |(x, y), point| {
            (x.min(unscaled(point.x)), y.min(unscaled(point.y)))
        });
    let brim = points(&of(&sliced, 0, Role::Brim));
    assert!(!brim.is_empty());
    for (x, y) in brim {
        let far = (x - low.0).hypot(y - low.1);
        assert!(far < 5.2, "{far} mm from the corner");
        assert!(x < low.0 || y < low.1, "in the part at {x} {y}");
    }
    // They are only laid where they are asked for.
    let none = slice(&model, r#"{"brim_type": "no_brim"}"#).unwrap();
    assert!(of(&none, 0, Role::Brim).is_empty());
}

#[test]
fn a_brim_stops_at_the_raft_beside_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = blocks(dir.path(), &[100.0, 120.0]);
    let right = (model.objects().iter())
        .find(|object| {
            let copy = object.copies()[0].id();
            model.in_scene(Some(&U1), copy).unwrap().1.unwrap()[0][0] > 110.0
        })
        .unwrap()
        .id();
    let raft = [("raft_layers".to_owned(), Some("2".to_owned()))];
    model.set_object_settings(Some(&U1), right, &raft).unwrap();
    let set =
        r#"{"brim_type": "outer_only", "brim_width": "8", "raft_first_layer_expansion": "3"}"#;
    let sliced = slice(&model, set).unwrap();
    let raft: Vec<_> = (sliced.supports[0].iter())
        .map(|line| line.points.clone())
        .collect();
    assert!(!raft.is_empty());
    let ground = edge_clip::thicken(raft.iter().map(Vec::as_slice), edge_geom::scaled(0.2));
    let ground = ground.unwrap();
    let brim: Vec<_> = (of(&sliced, 0, Role::Brim).into_iter())
        .map(|line| {
            let mut closed = line.polygon.points.clone();
            closed.extend(line.polygon.points.first().copied());
            closed
        })
        .collect();
    assert!(!brim.is_empty());
    let over = edge_clip::clip_lines(&brim, &ground).unwrap();
    assert!(over.is_empty(), "{over:?}");
}

#[test]
fn a_shield_goes_up_to_the_top_round_everything() {
    let dir = tempfile::tempdir().unwrap();
    let model = blocks(dir.path(), &[40.0, 200.0]);
    let set = |more: &str| {
        format!(
            r#"{{"skirt_loops": "2", "skirt_height": "1", "draft_shield": "enabled",
                "brim_type": "no_brim"{more}}}"#
        )
    };
    let sliced = slice(&model, &set("")).unwrap();
    assert!(sliced.layers.len() > 15);
    for layer in 0..sliced.layers.len() {
        let skirt = of(&sliced, layer, Role::Skirt);
        assert_eq!(skirt.len(), 2, "layer {layer}");
        assert_eq!(skirt[0].polygon, sliced.around[0][0].polygon);
        assert_eq!(skirt[0].flow.height, sliced.height_of(layer));
    }
    assert!(!sliced.gaps().iter().any(|gap| gap.contains("draft_shield")));
    let single = slice(&model, &set(r#", "single_loop_draft_shield": "1""#)).unwrap();
    assert_eq!(of(&single, 0, Role::Skirt).len(), 2);
    assert_eq!(of(&single, 5, Role::Skirt).len(), 1);
    // Object by object the head would come down inside it.
    let refused = slice(&model, &set(r#", "print_sequence": "by object""#));
    let refused = refused.err().unwrap();
    assert!(
        refused.contains("the head would hit the skirt or draft shield"),
        "{refused}"
    );
}

/// The least and greatest x of each skirt loop of a layer, in order.
fn skirts(sliced: &Sliced, layer: usize) -> Vec<(f64, f64)> {
    let mut found: Vec<(f64, f64)> = (of(sliced, layer, Role::Skirt).iter())
        .map(|line| {
            (points(&[*line]).iter()).fold((f64::MAX, f64::MIN), |(lo, hi), (x, _)| {
                (lo.min(*x), hi.max(*x))
            })
        })
        .collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found
}

#[test]
fn each_object_has_a_skirt_of_its_own_unless_two_would_meet() {
    let dir = tempfile::tempdir().unwrap();
    // The first two are 6 mm apart, the third 80 mm further on.
    let model = blocks(dir.path(), &[60.0, 78.0, 170.0]);
    let set = |more: &str| {
        format!(
            r#"{{"brim_type": "no_brim", "skirt_loops": "2", "skirt_distance": "3",
                "skirt_height": "2", "draft_shield": "disabled", "min_skirt_length": "0"{more}}}"#
        )
    };
    let whole = slice(&model, &set(r#", "skirt_type": "combined""#)).unwrap();
    assert_eq!(skirts(&whole, 0).len(), 2);
    assert_eq!(skirts(&whole, 1).len(), 2);
    let each = slice(&model, &set(r#", "skirt_type": "perobject""#)).unwrap();
    let first = skirts(&each, 0);
    assert_eq!(first.len(), 4, "{first:?}");
    // Two loops round the first two together, 30 mm across, and two round
    // the third, 12 mm; 3 mm off, and a line more for the outer.
    for ((lo, hi), wide) in first.iter().zip([30.0, 30.0, 12.0, 12.0]) {
        let off = (hi - lo - wide) / 2.0;
        assert!((3.0..4.0).contains(&off), "{first:?}");
    }
    assert!(first[1].1 < first[2].0, "{first:?}");
    // The same above, on as many layers as the skirt is high.
    assert_eq!(skirts(&each, 1).len(), 4);
    assert_eq!(skirts(&each, 2).len(), 0);
    // More loops where a length is asked for: a skirt of 20 mm of filament
    // round the small one takes more of them than round the two.
    let long = slice(
        &model,
        &set(r#", "skirt_type": "perobject", "min_skirt_length": "20""#),
    );
    let long = long.unwrap();
    let on_bed = skirts(&long, 0);
    let near = on_bed.iter().filter(|(lo, _)| *lo < 100.0).count();
    let far = on_bed.len() - near;
    assert!(near > 2 && far > near, "{on_bed:?}");
    // Written once a layer, one skirt after the other.
    let text = String::from_utf8(long.gcode("2001-01-01 at 00:00:00").unwrap().text).unwrap();
    assert_eq!(text.matches(";TYPE:Skirt").count(), 2);
}

#[test]
fn printed_object_by_object_each_skirt_goes_with_its_object() {
    let dir = tempfile::tempdir().unwrap();
    let set = r#"{"brim_type": "no_brim", "skirt_loops": "1", "skirt_distance": "3",
        "skirt_height": "1", "skirt_type": "perobject", "print_sequence": "by object"}"#;
    let apart = blocks(dir.path(), &[40.0, 200.0]);
    let sliced = slice(&apart, set).unwrap();
    let text = String::from_utf8(sliced.gcode("2001-01-01 at 00:00:00").unwrap().text).unwrap();
    let places: Vec<usize> = (text.match_indices(";TYPE:Skirt"))
        .map(|(at, _)| at)
        .collect();
    assert_eq!(places.len(), 2);
    // Each with its object: the first is done before the second's skirt.
    let between = &text[places[0]..places[1]];
    assert!(between.contains(";TYPE:Outer wall") && between.contains(";TYPE:Top surface"));
    // Too near for a skirt between them: refused, in the reference's words.
    let near = blocks(dir.path(), &[60.0, 78.0]);
    assert!(slice(&near, set).is_err());
}

/// The object whose copy is nearest this x, given settings of its own.
fn own(model: &mut Model, x: f64, key: &str, value: &str) {
    let object = (model.objects().iter())
        .find(|object| {
            let copy = object.copies()[0].id();
            let low = model.in_scene(Some(&U1), copy).unwrap().1.unwrap()[0][0];
            (low - x).abs() < 1.0
        })
        .unwrap_or_else(|| panic!("nothing at {x}"))
        .id();
    let set = [(key.to_owned(), Some(value.to_owned()))];
    model.set_object_settings(Some(&U1), object, &set).unwrap();
}

/// Where the first loop of each skirt on the first layer starts, in the
/// G-code: the end of the way there.
fn skirt_starts(sliced: &Sliced) -> Vec<(f64, f64)> {
    let text = String::from_utf8(sliced.gcode("2001-01-01 at 00:00:00").unwrap().text).unwrap();
    let word = |line: &str, letter: char| {
        (line.split_whitespace())
            .find_map(|word| word.strip_prefix(letter))
            .and_then(|number| number.parse::<f64>().ok())
    };
    let (mut at, mut found) = ((0.0, 0.0), Vec::new());
    let (mut skirt, mut begun) = (false, false);
    for line in text.lines() {
        if let Some(kind) = line.strip_prefix(";TYPE:") {
            (skirt, begun) = (kind == "Skirt", false);
        } else if line.starts_with("G1 ") {
            let to = (
                word(line, 'X').unwrap_or(at.0),
                word(line, 'Y').unwrap_or(at.1),
            );
            let lays = to != at && word(line, 'E').is_some_and(|feed| feed > 0.0);
            if lays && skirt && !begun {
                found.push(at);
                begun = true;
            }
            at = to;
        }
    }
    found
}

#[test]
fn printed_object_by_object_a_brim_goes_in_the_filament_chosen_for_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = blocks(dir.path(), &[40.0, 180.0]);
    // Split, they stand in the middle of the bed: 59.5 and 199.5 mm.
    own(&mut model, 199.5, "brim_filament_id", "2");
    let set = r#"{"brim_type": "outer_only", "brim_width": "3", "skirt_loops": "0",
        "print_sequence": "by object"}"#;
    let sliced = slice_in(2, model.place(None).unwrap(), set).unwrap();
    assert!(
        !sliced
            .gaps()
            .iter()
            .any(|gap| gap.contains("brim_filament"))
    );
    let text = String::from_utf8(sliced.gcode("").unwrap().text).unwrap();
    // The turns that lay a brim: the tool, where in x, and the kinds of
    // line laid in the same turn.
    let (mut tool, mut kind, mut turns) = (0, "", Vec::new());
    for line in text.lines() {
        if let Some(to) = line
            .strip_prefix('T')
            .and_then(|to| to.parse::<usize>().ok())
        {
            tool = to;
        } else if let Some(name) = line.strip_prefix(";TYPE:") {
            kind = name;
        } else if kind == "Brim"
            && let Some(x) = line.strip_prefix("G1 X")
            && line.contains(" E")
        {
            let x: f64 = x.split(' ').next().unwrap().parse().unwrap();
            let turn = (tool, x > 110.0);
            if turns.last() != Some(&turn) {
                turns.push(turn);
            }
        }
    }
    assert_eq!(turns, [(0, false), (1, true)]);
    // Nothing else is laid in it.
    assert!(sliced.fills_by[1].iter().all(Vec::is_empty));
}

#[test]
fn each_object_says_where_its_skirt_starts_and_how_much_its_brim_lays() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = blocks(dir.path(), &[60.0, 170.0]);
    let set = r#"{"brim_type": "no_brim", "skirt_loops": "1", "skirt_distance": "3",
        "skirt_height": "1", "draft_shield": "disabled", "min_skirt_length": "0",
        "skirt_type": "perobject", "skirt_start_angle": "0", "print_sequence": "by object"}"#;
    // Straight out in x from the middle of each, between two corners. The
    // blocks stand in the middle of the bed, at 74.5 and 184.5 mm.
    let plate = skirt_starts(&slice(&model, set).unwrap());
    assert_eq!(plate.len(), 2, "{plate:?}");
    let off = plate[0].0 - 86.5;
    assert!((3.0..4.0).contains(&off), "{plate:?}");
    for ((x, y), right) in plate.iter().zip([86.5, 196.5]) {
        assert!((x - right - off).abs() < 0.01, "{plate:?}");
        assert!((y - 136.0).abs() < 0.01, "{plate:?}");
    }
    // The second one's own is up in y; the first keeps the plate's.
    own(&mut model, 184.5, "skirt_start_angle", "90");
    let sliced = slice(&model, set).unwrap();
    let each = skirt_starts(&sliced);
    assert_eq!(each[0], plate[0]);
    let (x, y) = each[1];
    assert!((x - 190.5).abs() < 0.01, "{each:?}");
    assert!((y - 142.0 - off).abs() < 0.01, "{each:?}");
    assert!(!(sliced.notes()).any(|note| note.starts_with("skirt_start_angle")));

    // A plate's own takes the place of the process's, and an object's own
    // counts before both (Plater.cpp lays the plate's config over the
    // process's, PrintApply.cpp the object's over the outcome).
    let mut placed = model.place(None).unwrap();
    placed
        .plate_settings
        .insert("skirt_start_angle", edge_config::Value::One("180".into()));
    let of_plate = skirt_starts(&slice_placed(placed, set).unwrap());
    assert!((of_plate[0].0 - (74.5 - off)).abs() < 0.01, "{of_plate:?}");
    assert!((of_plate[0].1 - 136.0).abs() < 0.01, "{of_plate:?}");
    assert_eq!(of_plate[1], each[1]);

    // Half the brim on the second: a quarter less in all.
    let set = r#"{"brim_type": "outer_only", "brim_width": "4", "skirt_loops": "0"}"#;
    let brim = |model: &Model| -> f64 {
        let sliced = slice(model, set).unwrap();
        assert!(
            !sliced
                .notes()
                .any(|note| note.starts_with("brim_flow_ratio"))
        );
        let text = String::from_utf8(sliced.gcode("2001-01-01 at 00:00:00").unwrap().text);
        let text = text.unwrap();
        let mut laid = 0.0;
        for part in text.split(";TYPE:Brim\n").skip(1) {
            let part = part.split(";TYPE:").next().unwrap();
            laid += (part.lines().filter(|line| line.starts_with("G1 X")))
                .filter_map(|line| {
                    line.split(" E")
                        .nth(1)?
                        .split(' ')
                        .next()?
                        .parse::<f64>()
                        .ok()
                })
                .filter(|feed| *feed > 0.0)
                .sum::<f64>();
        }
        laid
    };
    let whole = brim(&model);
    own(&mut model, 184.5, "brim_flow_ratio", "0.5");
    let less = brim(&model);
    assert!(
        whole > 1.0 && (less / whole - 0.75).abs() < 0.01,
        "{less} of {whole}"
    );
}

/// The kinds of wall the file lays on a layer, each time it goes over to
/// the other, left of `middle` in x and right of it.
fn wall_turns(sliced: &Sliced, layer: usize, middle: f64) -> [Vec<&'static str>; 2] {
    let text = String::from_utf8(sliced.gcode("2001-01-01 at 00:00:00").unwrap().text).unwrap();
    let laid = text.split(";LAYER_CHANGE\n").nth(layer + 1).unwrap();
    let mut turns = [Vec::new(), Vec::new()];
    let mut kind = "";
    for line in laid.lines() {
        if let Some(name) = line.strip_prefix(";TYPE:") {
            kind = match name {
                "Outer wall" => "outer",
                "Inner wall" => "inner",
                _ => "",
            };
        } else if !kind.is_empty()
            && let Some(x) = line.strip_prefix("G1 X")
            && line.contains(" E")
        {
            let x: f64 = x.split(' ').next().unwrap().parse().unwrap();
            let side = &mut turns[usize::from(x > middle)];
            if side.last() != Some(&kind) {
                side.push(kind);
            }
        }
    }
    turns
}

#[test]
fn from_a_brim_outside_alone_the_first_walls_go_inward() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = blocks(dir.path(), &[60.0, 170.0]);
    let (inward, outward) = (vec!["outer", "inner"], vec!["inner", "outer"]);
    let turns = |model: &Model, brim: &str, layer: usize| {
        let set = format!(
            r#"{{"skirt_loops": "0", "wall_loops": "3", "wall_sequence": "inner wall/outer wall", {brim}}}"#
        );
        wall_turns(&slice(model, &set).unwrap(), layer, 130.0)
    };
    // On the bed alone, and with a brim that is there and only outside.
    let outer = r#""brim_type": "outer_only", "brim_width": "4""#;
    assert_eq!(turns(&model, outer, 0), [inward.clone(), inward.clone()]);
    assert_eq!(turns(&model, outer, 1), [outward.clone(), outward.clone()]);
    for other in [
        r#""brim_type": "outer_only", "brim_width": "0""#,
        r#""brim_type": "outer_and_inner", "brim_width": "4""#,
    ] {
        assert_eq!(turns(&model, other, 0), [outward.clone(), outward.clone()]);
    }
    // An object's own brim says it for the object.
    own(&mut model, 184.5, "brim_type", "no_brim");
    assert_eq!(turns(&model, outer, 0), [inward, outward]);
}

/// Whether copies printed one after another clear the head goes by how
/// they were placed: a plate arranged with just the room it needs is not
/// refused for a filament that shrinks, for which each is made larger.
#[test]
fn copies_that_clear_one_another_do_so_made_larger_for_shrinkage() {
    let dir = tempfile::tempdir().unwrap();
    let shrinks = r#"{"print_sequence": "by object", "brim_type": "no_brim",
        "filament_shrink": ["98%", "98%", "98%", "98%"]}"#;
    // A U1's head is 72.5 mm across.
    let clear = slice(&blocks(dir.path(), &[60.0, 144.4]), shrinks).unwrap();
    let walls = clear.layers[2].regions.iter();
    let reach = walls
        .flat_map(|region| &region.contour.points)
        .fold((i64::MAX, i64::MIN), |(lo, hi), at| {
            (lo.min(at.x), hi.max(at.x))
        });
    let wide = unscaled(reach.1 - reach.0);
    assert!(
        (wide - 96.4 - 12.0 * (1.0 / 0.98 - 1.0)).abs() < 0.01,
        "{wide}"
    );
    let near = slice(&blocks(dir.path(), &[60.0, 142.0]), shrinks);
    assert!(near.is_err_and(|error| error.contains("too close to others")));
}

/// A support reaches past its object, up to where another one is nearer.
/// It is still its own object's: labelled so, for whoever skips one of the
/// two at the printer, and nothing of the other's for its brim to go with.
#[test]
fn a_support_near_another_object_stays_its_own_objects() {
    let dir = tempfile::tempdir().unwrap();
    let ball = edge_mesh::primitives::sphere(13.5);
    let ball = (ball.triangles.iter()).map(|corners| {
        corners.map(|at| {
            let [x, y, z] = ball.vertices[at as usize];
            [x + 110.0, y + 154.5, z]
        })
    });
    let low = (ball.clone().flatten()).fold(f32::MAX, |low, at| low.min(at[2]));
    let ball = ball.map(|corners| corners.map(|[x, y, z]| [x, y, z - low]));
    let soup = cuboid([100.0, 120.0, 0.0], [124.0, 135.0, 4.0]);
    let path = dir.path().join("both.stl");
    // A slab as wide as this one is begun with.
    let slab = cuboid([30.0, 20.0, 0.0], [110.0, 100.0, 1.0]);
    let mesh = Mesh::from_triangle_soup(soup.into_iter().chain(ball).chain(slab));
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let whole = model.objects()[0].id();
    model.split_to_objects(Some(&U1), whole).unwrap();
    // The ball in the first filament, held up; the block in the second,
    // with a brim; the slab in the third.
    let ids: Vec<(u64, u64)> = (model.objects().iter())
        .map(|object| (object.id(), object.copies()[0].id()))
        .collect();
    assert_eq!(ids.len(), 3);
    for (id, copy) in ids {
        let bounds = model.in_scene(Some(&U1), copy).unwrap().1.unwrap();
        let (set, filament) = match bounds[1][2] - bounds[0][2] {
            tall if tall > 10.0 => (Some(("enable_support", "1")), 1),
            low if low < 2.0 => (None, 3),
            _ => (Some(("brim_type", "outer_only")), 2),
        };
        if let Some((key, value)) = set {
            let set = [(key.to_owned(), Some(value.to_owned()))];
            model.set_object_settings(Some(&U1), id, &set).unwrap();
        }
        model.set_filament(Some(&U1), id, filament).unwrap();
    }
    let set = r#"{"brim_width": "3", "skirt_loops": "0", "brim_type": "no_brim",
        "support_type": "normal(auto)", "support_threshold_angle": "44",
        "enable_prime_tower": "0", "exclude_object": "1", "gcode_label_objects": "1"}"#;
    let sliced = slice_in(3, model.place(None).unwrap(), set).unwrap();
    let text = String::from_utf8(sliced.gcode("").unwrap().text).unwrap();
    // What is laid under each label on the first layer, and by which tool.
    let (mut tool, mut kind, mut label, mut layer) = (0, "", None, 0);
    let mut found = std::collections::BTreeSet::new();
    let mut blocks = Vec::new();
    for line in text.lines() {
        if let Some(to) = line.strip_prefix('T').and_then(|to| to.parse().ok()) {
            tool = to;
        } else if let Some(name) = line.strip_prefix(";TYPE:") {
            kind = name;
        } else if line.starts_with(";LAYER_CHANGE") {
            layer += 1;
        } else if let Some(name) = line.strip_prefix("EXCLUDE_OBJECT_START NAME=") {
            label = Some(name);
        } else if line.starts_with("EXCLUDE_OBJECT_END") {
            label = None;
        } else if let Some(defined) = line.strip_prefix("EXCLUDE_OBJECT_DEFINE NAME=") {
            let (name, rest) = defined.split_once(" CENTER=").unwrap();
            let y: f64 = (rest.split([',', ' ']).nth(1).unwrap()).parse().unwrap();
            blocks.push((name, y));
        } else if line.starts_with("G1 X")
            && line.contains(" E")
            && !line.contains(" E-")
            && layer == 1
        {
            found.insert((kind.starts_with("Support"), kind == "Brim", label, tool));
        }
    }
    blocks.sort_by(|a, b| a.1.total_cmp(&b.1));
    let [_, (block, _), (ball, _)] = blocks[..] else {
        panic!("{blocks:?}")
    };
    let of = |support: bool, brim: bool| -> Vec<(Option<&str>, i32)> {
        (found.iter())
            .filter(|own| (own.0, own.1) == (support, brim))
            .map(|own| (own.2, own.3))
            .collect()
    };
    // The slab's filament comes first and lays the support, which may be in
    // any; it has nothing to lay of the block.
    assert_eq!(of(true, false), [(Some(ball), 2)]);
    assert_eq!(of(false, true), [(Some(block), 1)]);
}

/// Between the foot of a ball and the support that closes round it there
/// is room for a line or two of brim, but none is laid there.
#[test]
fn a_foot_in_a_ring_of_support_has_no_brim() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ball.stl");
    let ball = edge_mesh::primitives::sphere(13.5);
    std::fs::write(&path, edge_mesh::stl::to_binary(&ball)).unwrap();
    let model = Model::open(&path).unwrap();
    let brims = |supported: &str| {
        let set = format!(
            r#"{{"brim_type": "outer_only", "brim_width": "5", "skirt_loops": "0",
                "support_type": "normal(auto)", "support_threshold_angle": "44",
                "enable_support": "{supported}"}}"#
        );
        of(&slice(&model, &set).unwrap(), 0, Role::Brim).len()
    };
    assert!(brims("0") >= 5, "{}", brims("0"));
    assert_eq!(brims("1"), 0);
}

/// How far to the right an automatic brim goes round a bar 1 mm across and 20 mm tall that
/// stands `gap` mm from a broad low block, as one part or as two.
fn reach_round_a_bar(gap: f32, two: bool) -> f64 {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bar.stl");
    let left = 140.0 + gap;
    let soup = [
        cuboid([100.0, 110.0, 0.0], [140.0, 150.0, 3.0]),
        cuboid([left, 120.0, 0.0], [left + 1.0, 140.0, 20.0]),
    ];
    let mesh = Mesh::from_triangle_soup(soup.into_iter().flatten());
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    if two {
        let object = model.objects()[0].id();
        model.split_to_parts(Some(&U1), object).unwrap();
        assert_eq!(model.objects()[0].parts(), 2);
    }
    let sliced = slice(&model, r#"{"brim_type": "auto_brim"}"#).unwrap();
    let brim = points(&of(&sliced, 0, Role::Brim));
    brim.iter().map(|(x, _)| *x).fold(f64::MIN, f64::max)
}

/// How wide an automatic brim is goes by the parts that touch, not by the
/// whole object (PrintObjectSlice.cpp `groupingVolumesForBrim`): the bar has
/// next to none while the block's size counts as its own.
#[test]
fn a_thin_part_by_itself_has_the_brim_it_needs() {
    let wider = reach_round_a_bar(20.0, true) - reach_round_a_bar(20.0, false);
    assert!((12.0..15.0).contains(&wider), "{wider}");
    // Against the block it is held by that.
    let held = [false, true].map(|two| reach_round_a_bar(0.0, two));
    assert_eq!(held[0], held[1]);
}
