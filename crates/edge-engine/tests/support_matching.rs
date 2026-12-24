//! `support_filament_matching`: supports are laid in the filament of what
//! they touch (Print.cpp `chameleon_assign_support_interfaces`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Chosen, Model, Overrides, Unwatched};
use edge_mesh::{Mesh, primitives::cuboid};

fn profiles() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/EdgeSlicer/resources/profiles")
}

/// One object of these boxes, a part each, in these filaments.
fn parts(boxes: &[([f32; 3], [f32; 3], usize)]) -> Model {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("parts.stl");
    let mesh = Mesh::from_triangle_soup(boxes.iter().flat_map(|(from, to, _)| cuboid(*from, *to)));
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    if boxes.len() > 1 {
        model.split_to_parts(None, object).unwrap();
    }
    let ids = model.objects()[0].shape().part_ids().to_vec();
    assert_eq!(ids.len(), boxes.len());
    for (part, (_, _, filament)) in ids.into_iter().zip(boxes) {
        model
            .set_part_filament(None, object, &[part], Some(*filament))
            .unwrap();
    }
    model
}

/// A post in filament 1 under a cap whose left half is in filament 2 and
/// its right in 3. A hair lies between them all, so that they are parts.
fn cap() -> Model {
    parts(&[
        ([145.0, 145.0, 0.0], [155.0, 155.0, 5.0], 1),
        ([135.0, 135.0, 5.001], [149.99, 165.0, 8.0], 2),
        ([150.01, 135.0, 5.001], [165.0, 165.0, 8.0], 3),
    ])
}

/// How much each tool lays of dense layers and of bodies, in mm, by layer
/// height; and the notes.
struct Laid {
    dense: BTreeMap<(i64, usize), f64>,
    body: BTreeMap<(i64, usize), f64>,
    notes: Vec<String>,
}

impl Laid {
    fn of(from: &BTreeMap<(i64, usize), f64>, tool: usize) -> f64 {
        (from.iter().filter(|((_, by), _)| *by == tool))
            .map(|(_, length)| length)
            .sum()
    }

    fn matching_notes(&self) -> Vec<&String> {
        (self.notes.iter())
            .filter(|note| note.contains("support_filament_matching"))
            .collect()
    }
}

fn laid(model: &Model, more: &str) -> Laid {
    let vendor = Vendor::open(&profiles(), "BBL").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let filament = preset(Kind::Filament, "Bambu PLA Basic @BBL X1C");
    let chosen = Chosen {
        machine: Some(preset(Kind::Machine, "Bambu Lab X1 Carbon 0.4 nozzle")),
        process: Some(preset(Kind::Process, "0.20mm Standard @BBL X1C")),
        filaments: vec![filament; 4],
    };
    let settings = Settings::from_json(&format!(
        r##"{{"enable_support": "1", "support_type": "normal(auto)", "enable_prime_tower": "0",
            "support_filament_matching": "1", "enable_arc_fitting": "0",
            "filament_colour": ["#FFFFFF", "#000000", "#FF0000", "#00FF00"]{more}}}"##
    ))
    .unwrap();
    let overrides = Overrides {
        settings,
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).unwrap(), &chosen, &overrides).unwrap();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    let mut laid = Laid {
        dense: BTreeMap::new(),
        body: BTreeMap::new(),
        notes: sliced.notes().cloned().collect(),
    };
    let text = String::from_utf8(sliced.gcode("2001-01-01 at 00:00:00").unwrap().text).unwrap();
    let (mut tool, mut feature, mut z, mut at) = (0, "", 0, [0.0_f64; 2]);
    let mut changing = false;
    for line in text.lines() {
        if let Some(height) = line.strip_prefix("; Z_HEIGHT: ") {
            z = (height.trim().parse::<f64>().unwrap() * 100.0).round() as i64;
        } else if let Some(name) = line.strip_prefix("; FEATURE: ") {
            feature = name.trim();
        } else if line.starts_with("M620 S") || line.starts_with("M621 S") {
            // What a filament change purges is no support.
            changing = line.starts_with("M620");
        } else if let Some(to) = line.strip_prefix('T').and_then(|to| to.parse().ok())
            && to < 4
        {
            tool = to;
        } else if line.starts_with("G1 ") {
            let word = |letter: char| -> Option<f64> {
                (line.split_whitespace().skip(1))
                    .find_map(|word| word.strip_prefix(letter))
                    .and_then(|word| word.parse().ok())
            };
            let to = [word('X').unwrap_or(at[0]), word('Y').unwrap_or(at[1])];
            let length = (to[0] - at[0]).hypot(to[1] - at[1]);
            at = to;
            let lines = match feature {
                _ if changing => continue,
                "Support" => &mut laid.body,
                "Support interface" => &mut laid.dense,
                _ => continue,
            };
            if length > 0.0 && word('E').is_some_and(|fed| fed > 0.0) {
                *lines.entry((z, tool)).or_insert(0.0) += length;
            }
        }
    }
    laid
}

#[test]
fn dense_layers_go_with_the_surface_over_them_and_bodies_with_the_wall_beside_them() {
    let laid = laid(&cap(), "");
    // Half the cap each, and none in the post's filament.
    let (left, right) = (Laid::of(&laid.dense, 1), Laid::of(&laid.dense, 2));
    assert!(
        left > 100.0 && (left / right - 1.0).abs() < 0.1,
        "{left} {right}"
    );
    assert_eq!(Laid::of(&laid.dense, 0), 0.0);
    // Far below the cap the body goes with the post.
    let low: Vec<usize> = (laid.body.keys().filter(|(z, _)| *z < 300))
        .map(|(_, tool)| *tool)
        .collect();
    assert!(
        low.len() > 5 && low.iter().all(|tool| *tool == 0),
        "{low:?}"
    );
    assert!(
        laid.notes
            .iter()
            .all(|note| !note.contains("support_filament_matching"))
    );
}

/// A line cut in two for two filaments is two lines to what flushes a
/// change into supports, too.
#[test]
fn lines_cut_for_two_filaments_can_be_flushed_into() {
    let laid = laid(&cap(), r#", "enable_prime_tower": "1""#);
    let (left, right) = (Laid::of(&laid.dense, 1), Laid::of(&laid.dense, 2));
    assert!(left > 100.0 && right > 100.0, "{left} {right}");
}

/// What is chosen for the supports counts only where nothing is matched;
/// on the bed they go with what stands on them.
#[test]
fn a_chosen_filament_gives_way() {
    let chosen = r#", "support_filament": "4", "support_interface_filament": "4""#;
    let (with, without) = (laid(&cap(), chosen), laid(&cap(), ""));
    assert_eq!(with.dense, without.dense);
    assert_eq!(with.body, without.body);
    let off = r#", "support_filament_matching": "0""#;
    let off = laid(&cap(), &format!("{chosen}{off}"));
    assert!(
        off.dense
            .keys()
            .chain(off.body.keys())
            .all(|(_, tool)| *tool == 3)
    );
}

/// A part in too small a piece to be worth a change is held up in the
/// filament next to it; and of three filaments two are laid for supports
/// alone, those with the most.
#[test]
fn a_layer_is_not_changed_to_more_filaments_than_it_is_worth() {
    let strips = |wide: [f32; 3]| {
        let mut boxes = vec![([145.0, 140.0, 0.0], [155.0, 160.0, 5.0], 1)];
        let mut y = 135.0;
        for (at, wide) in wide.into_iter().enumerate() {
            boxes.push(([125.0, y, 5.001], [175.0, y + wide - 0.02, 8.0], at + 2));
            y += wide;
        }
        parts(&boxes)
    };
    let laid = laid(&strips([14.0, 10.0, 6.0]), "");
    let by_layer = |z: i64| -> Vec<usize> {
        (laid.dense.keys().filter(|(at, _)| *at == z))
            .map(|(_, tool)| *tool)
            .collect()
    };
    let heights: Vec<i64> = laid.dense.keys().map(|(z, _)| *z).collect();
    assert!(!heights.is_empty());
    for z in heights {
        assert_eq!(by_layer(z), [1, 2], "{z}");
        // The third strip's goes to the one next to it.
        let (first, second) = (laid.dense[&(z, 1)], laid.dense[&(z, 2)]);
        assert!((0.9..1.4).contains(&(second / first)), "{first} {second}");
    }
}

/// Where a part names a filament for its own dense layers, that counts.
#[test]
fn it_stands_down_for_an_object_with_a_support_group_of_its_own() {
    let mut model = cap();
    let object = model.objects()[0].id();
    let part = model.objects()[0].shape().part_ids()[1];
    let own = [(
        "support_interface_filament".to_owned(),
        Some("4".to_owned()),
    )];
    model.set_part_settings(None, object, part, &own).unwrap();
    let with = laid(&model, "");
    assert_eq!(with.matching_notes().len(), 1, "{:?}", with.notes);
    let off = laid(&model, r#", "support_filament_matching": "0""#);
    assert_eq!(with.dense, off.dense);
    assert_eq!(with.body, off.body);
}

/// A print in one filament is what it is without it.
#[test]
fn one_filament_leaves_it_nothing_to_do() {
    let model = parts(&[
        ([145.0, 145.0, 0.0], [155.0, 155.0, 5.0], 1),
        ([135.0, 135.0, 5.001], [165.0, 165.0, 8.0], 1),
    ]);
    let (on, off) = (
        laid(&model, ""),
        laid(&model, r#", "support_filament_matching": "0""#),
    );
    assert_eq!((on.dense, on.body), (off.dense, off.body));
}

/// An object may ask for it for itself.
#[test]
fn an_object_may_have_it_alone() {
    let mut model = cap();
    let object = model.objects()[0].id();
    let own = [("support_filament_matching".to_owned(), Some("1".to_owned()))];
    model.set_object_settings(None, object, &own).unwrap();
    let alone = laid(&model, r#", "support_filament_matching": "0""#);
    let all = laid(&cap(), "");
    assert_eq!((alone.dense, alone.body), (all.dense, all.body));
}

/// What an object is given is its own: the filament its undersides take is
/// not the core of a painted part because another object prints in it.
#[test]
fn another_objects_filament_leaves_an_objects_supports_alone() {
    const BED: edge_engine::Bed = edge_engine::Bed {
        min: [0.0, 0.0],
        max: [256.0, 256.0],
    };
    let mut model = parts(&[
        ([145.0, 145.0, 0.0], [155.0, 155.0, 5.0], 1),
        ([135.0, 135.0, 5.001], [165.0, 165.0, 8.0], 1),
    ]);
    let object = model.objects()[0].id();
    let own = [("bottom_surface_filament".to_owned(), Some("2".to_owned()))];
    model.set_object_settings(None, object, &own).unwrap();
    let alone = laid(&model, "");
    let (post, under) = (Laid::of(&alone.dense, 0), Laid::of(&alone.dense, 1));
    assert!(under > 5.0 * post, "{post} {under}");
    // One that needs no supports, with nothing of its own but a filament.
    let block = parts(&[([0.0, 0.0, 0.0], [10.0, 10.0, 8.0], 2)]);
    model.import(Some(&BED), &block, None).unwrap();
    let id = model.objects()[1].id();
    model.set_filament(None, id, 2).unwrap();
    let both = laid(&model, "");
    for tool in 0..2 {
        let (alone, both) = (Laid::of(&alone.dense, tool), Laid::of(&both.dense, tool));
        assert!((alone - both).abs() < 1.0, "{tool}: {alone} {both}");
    }
}
