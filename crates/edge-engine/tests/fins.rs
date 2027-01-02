//! Support fins beside a part, fin walls under one, brim fins at its corners,
//! anchors from its supports to it and stabilizers round it, sliced whole
//! (test_support_fins.cpp, test_fin_walls.cpp, test_brim_fins.cpp,
//! test_support_anchors.cpp, test_stabilizers_v2.cpp,
//! test_stabilizer_ribs.cpp, test_stabilizers_without_supports.cpp), with
//! figures from the reference where one is named.

use std::path::Path;

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{
    Bed, BesideNotice, BrimEar, Chosen, Model, Overrides, PaintKind, Reached, Unwatched, Warning,
};
use edge_mesh::{Mesh, primitives::cuboid};

const BED: Bed = Bed {
    min: [0.0, 0.0],
    max: [256.0, 256.0],
};

fn x1c(filaments: usize) -> Chosen {
    let profiles =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/EdgeSlicer/resources/profiles");
    let vendor = Vendor::open(&profiles, "BBL").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let filament = preset(Kind::Filament, "Bambu PLA Basic @BBL X1C");
    Chosen {
        machine: Some(preset(Kind::Machine, "Bambu Lab X1 Carbon 0.4 nozzle")),
        process: Some(preset(Kind::Process, "0.20mm Standard @BBL X1C")),
        filaments: vec![filament; filaments],
    }
}

/// A model of cuboids, each by two of its corners.
fn made_of(cuboids: &[[[f32; 3]; 2]]) -> Model {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("part.stl");
    let soup = cuboids.iter().flat_map(|[low, high]| cuboid(*low, *high));
    let mesh = Mesh::from_triangle_soup(soup.collect::<Vec<_>>());
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    Model::open(&path).unwrap()
}

/// A post of 10 x 30 x 12 mm with a slab of 30 x 30 x 2 mm on it, from
/// x = 100 on.
fn ledge() -> Model {
    made_of(&[
        [[100.0, 100.0, 0.0], [110.0, 130.0, 12.05]],
        [[100.0, 100.0, 12.0], [130.0, 130.0, 14.0]],
    ])
}

/// `count` posts of 6 x 6 mm and that tall, from x = 60 on, 90 mm apart.
fn posts(count: usize, tall: f32) -> Model {
    let post = |at: usize| {
        let x = 60.0 + 90.0 * at as f32;
        [[x, 120.0, 0.0], [x + 6.0, 126.0, tall]]
    };
    let mut model = made_of(&(0..count).map(post).collect::<Vec<_>>());
    if count > 1 {
        let object = model.objects()[0].id();
        model.split_to_objects(Some(&BED), object).unwrap();
    }
    model
}

/// Paints the side of the only object furthest along x with the mark of
/// fins.
fn painted_far_side(model: &mut Model) {
    let shape = model.objects()[0].shape().clone();
    let far = shape.parts()[0].mesh.bounds().unwrap().1[0];
    painted_face(model, "1C", |at| at[0] >= far);
}

/// Paints the one face of the only object whose corners all are where
/// `within` says with the mark `code`.
fn painted_face(model: &mut Model, code: &str, within: impl Fn([f32; 3]) -> bool) {
    let object = model.objects()[0].id();
    let shape = model.objects()[0].shape().clone();
    let mesh = &shape.parts()[0].mesh;
    let side: Vec<(u32, String)> = (mesh.triangles.iter().enumerate())
        .filter(|(_, corners)| (corners.iter()).all(|at| within(mesh.vertices[*at as usize])))
        .map(|(at, _)| (at as u32, code.to_owned()))
        .collect();
    assert_eq!(side.len(), 2);
    let part = shape.part_ids()[0];
    model
        .set_paint(None, object, PaintKind::Supports, &[(part, side)])
        .unwrap();
}

/// What a plate's file lays as support.
#[derive(Default)]
struct Laid {
    /// By layer: how much filament, in mm, and from where to where in x.
    layers: Vec<(f64, [f64; 2])>,
    /// The tools that lay it, and the kinds of line it is.
    tools: std::collections::BTreeSet<usize>,
    kinds: std::collections::BTreeSet<String>,
    /// Everything else in the file but what lists the settings.
    rest: Vec<String>,
    said: Vec<BesideNotice>,
    notes: Vec<String>,
}

impl Laid {
    fn filament(&self) -> f64 {
        self.layers.iter().map(|(pushed, _)| pushed).sum()
    }

    fn reach(&self) -> [f64; 2] {
        let reaches = self.layers.iter().map(|(_, reach)| *reach);
        reaches.fold([f64::MAX, f64::MIN], |a, b| {
            [a[0].min(b[0]), a[1].max(b[1])]
        })
    }
}

fn laid(model: &Model, filaments: usize, more: &str) -> Laid {
    let settings = Settings::from_json(&format!("{{{more}}}")).unwrap();
    let overrides = Overrides {
        settings,
        ..Overrides::default()
    };
    let job =
        edge_engine::prepare(model.place(None).unwrap(), &x1c(filaments), &overrides).unwrap();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    let mut laid = Laid {
        notes: sliced.notes().cloned().collect(),
        said: (sliced.warnings.iter())
            .filter_map(|warning| match warning {
                Warning::Beside { what, .. } => Some(what.clone()),
                _ => None,
            })
            .collect(),
        ..Laid::default()
    };
    let gcode = sliced.gcode("2001-01-01 at 00:00:00").unwrap();
    let text = String::from_utf8(gcode.text).unwrap();
    let (mut tool, mut feature, mut x) = (0, "", 0.0);
    for line in text.lines() {
        if line.starts_with("; CHANGE_LAYER") {
            laid.layers.push((0.0, [f64::MAX, f64::MIN]));
        } else if let Some(name) = line.strip_prefix("; FEATURE: ") {
            feature = name;
        } else if let Some(to) = line.strip_prefix('T').and_then(|to| to.parse().ok())
            && to < filaments
        {
            tool = to;
        }
        if ["G1 ", "G2 ", "G3 "]
            .iter()
            .any(|word| line.starts_with(word))
        {
            let word = |axis: char| {
                (line.split_whitespace())
                    .find_map(|word| word.strip_prefix(axis))
                    .and_then(|word| word.parse::<f64>().ok())
            };
            let from = x;
            x = word('X').unwrap_or(x);
            let pushed = word('E').unwrap_or(0.0);
            if feature.starts_with("Support") && pushed > 0.0 && word('X').or(word('Y')).is_some() {
                let layer = laid.layers.last_mut().unwrap();
                layer.0 += pushed;
                layer.1 = [layer.1[0].min(from.min(x)), layer.1[1].max(from.max(x))];
                laid.tools.insert(tool);
                laid.kinds.insert(feature.to_owned());
            }
        }
        if !line.starts_with("; ") {
            laid.rest.push(line.to_owned());
        }
    }
    laid
}

#[test]
fn fins_stand_at_a_post_as_the_references_do() {
    let model = posts(1, 50.0);
    let off = laid(&model, 1, "");
    assert_eq!(off.filament(), 0.0);
    // Asked for where they are painted, and nothing is: the same file.
    let none = laid(&model, 1, r#""support_fins": "painted""#);
    assert_eq!(off.rest, none.rest);
    let on = laid(&model, 1, r#""support_fins": "auto""#);
    // The reference's file of the same post lays 195.2 mm.
    assert!((on.filament() - 195.2).abs() < 1.0, "{}", on.filament());
    // As support, never as its interface, on the layers there are: as high
    // as the post.
    assert_eq!(Vec::from_iter(&on.kinds), ["Support"]);
    assert_eq!(on.layers.len(), off.layers.len());
    let highest = on.layers.iter().rposition(|(pushed, _)| *pushed > 0.0);
    assert_eq!(highest, Some(120));
    assert!(on.said.is_empty() && on.notes == off.notes);
}

#[test]
fn a_painted_side_alone_has_its_fin() {
    let mut model = posts(1, 50.0);
    painted_far_side(&mut model);
    let off = laid(&model, 1, "");
    assert_eq!(off.filament(), 0.0);
    let on = laid(&model, 1, r#""support_fins": "painted""#);
    // The post ends at 66: its tines go 0.3 mm in, the fin out to 0.2 + 8.
    let [low, high] = on.reach();
    assert!((low - 65.7).abs() < 0.05, "{low}");
    assert!((high - 74.2).abs() < 0.3, "{high}");
    assert!(on.said.is_empty());
}

#[test]
fn none_stand_on_a_raft_and_that_is_said() {
    let model = posts(1, 50.0);
    let off = laid(&model, 1, r#""raft_layers": "2""#);
    let on = laid(&model, 1, r#""raft_layers": "2", "support_fins": "auto""#);
    assert_eq!(off.rest, on.rest);
    assert_eq!(on.said, [BesideNotice::FinsOnRaft]);
}

#[test]
fn each_object_has_its_own() {
    let mut model = posts(2, 20.0);
    let second = model.objects()[1].id();
    let own = |key: &str, value: &str| (key.to_owned(), Some(value.to_owned()));
    model
        .set_object_settings(Some(&BED), second, &[own("support_fins", "off")])
        .unwrap();
    let one = laid(&model, 1, r#""support_fins": "auto""#);
    let [low, high] = one.reach();
    assert!(one.filament() > 0.0 && high - low < 30.0);
    model
        .set_object_settings(
            Some(&BED),
            second,
            &[own("support_fins", "auto"), own("support_fin_depth", "12")],
        )
        .unwrap();
    let both = laid(&model, 1, r#""support_fins": "auto""#);
    assert!(both.filament() > 2.02 * one.filament());
    assert!(both.notes.iter().all(|note| !note.contains("support_fin")));
    // Printed one after the other they are in the way of what goes round
    // each, and how far is said of each: 0.2 and 8 mm out, and further.
    let apart = laid(
        &model,
        1,
        r#""support_fins": "auto", "print_sequence": "by object""#,
    );
    let by: Vec<f64> = (apart.said.iter())
        .map(|what| match what {
            BesideNotice::FinsBeyond { by } => *by,
            _ => panic!("{what:?}"),
        })
        .collect();
    assert_eq!(by.len(), 2);
    assert!((by[0] - 8.2).abs() < 0.05 && by[1] > 9.0, "{by:?}");
}

#[test]
fn fins_alone_are_laid_in_the_supports_filament() {
    let model = posts(1, 50.0);
    let named = r#""support_filament": "2", "support_interface_filament": "2", "filament_colour": ["\#FFFFFF", "\#000000"]"#
        .replace("\\#", "#");
    let off = laid(&model, 2, &named);
    assert!(off.tools.is_empty());
    let on = laid(&model, 2, &format!(r#"{named}, "support_fins": "auto""#));
    assert_eq!(Vec::from_iter(&on.tools), [&1]);
}

#[test]
fn walls_stand_under_a_ledge_as_the_references_do() {
    let model = ledge();
    let off = laid(&model, 1, "");
    assert_eq!(off.filament(), 0.0);
    let on = laid(&model, 1, r#""support_fin_walls": "auto""#);
    // The reference's file of the same part lays 585.4 mm.
    assert!((on.filament() - 585.4).abs() < 1.0, "{}", on.filament());
    assert_eq!(Vec::from_iter(&on.kinds), ["Support"]);
    assert_eq!(on.layers.len(), off.layers.len());
    // The ledge's underside is at 12 mm, and one layer below it is the gap.
    let highest = on.layers.iter().rposition(|(pushed, _)| *pushed > 0.0);
    assert_eq!(highest, Some(58));
    assert!(on.said.is_empty() && on.notes == off.notes);
    let windows = laid(
        &model,
        1,
        r#""support_fin_walls": "auto", "support_fin_wall_cutouts": "diamond""#,
    );
    assert!(windows.filament() < 0.9 * on.filament());
}

#[test]
fn what_walls_hold_has_no_other_support() {
    let model = ledge();
    let alone = laid(&model, 1, r#""support_fin_walls": "auto""#);
    for kind in ["normal(auto)", "tree(auto)"] {
        let supported = format!(r#""enable_support": "1", "support_type": "{kind}""#);
        let without = laid(&model, 1, &supported);
        assert!(without.kinds.contains("Support interface"), "{kind}");
        let with = laid(
            &model,
            1,
            &format!(r#"{supported}, "support_fin_walls": "auto""#),
        );
        assert_eq!(with.kinds, alone.kinds);
        assert!((with.filament() - alone.filament()).abs() < 0.1, "{kind}");
    }
}

#[test]
fn what_no_wall_gets_to_is_said_without_supports() {
    // It hangs over the bed on one side, and over a step of the part, 15 x
    // 30 mm, on the other.
    let model = made_of(&[
        [[100.0, 100.0, 0.0], [125.0, 130.0, 4.05]],
        [[100.0, 100.0, 4.0], [110.0, 130.0, 12.05]],
        [[80.0, 100.0, 12.0], [125.0, 130.0, 14.0]],
    ]);
    let walls = r#""support_fin_walls": "auto""#;
    let said = laid(&model, 1, walls).said;
    let [BesideNotice::WallsLeave { area, from, full }] = said[..] else {
        panic!("{said:?}");
    };
    assert!((440.0..460.0).contains(&area) && !full, "{area}");
    // The top of the layer that hangs over.
    assert!((from - 12.2).abs() < 0.01, "{from}");
    // On the part they get there, and supports do too.
    let on_part = laid(&model, 1, r#""support_fin_walls": "full""#);
    assert!(on_part.said.is_empty(), "{:?}", on_part.said);
    let supported = laid(&model, 1, &format!(r#"{walls}, "enable_support": "1""#));
    assert!(supported.said.is_empty(), "{:?}", supported.said);
    // And on a raft there are none.
    let raft = laid(&model, 1, &format!(r#"{walls}, "raft_layers": "2""#));
    assert_eq!(raft.said, [BesideNotice::WallsOnRaft]);
}

/// Slabs of 40 x 40 x 5 mm, each an object, by their corners nearest to
/// the bed's.
fn slabs(at: &[[f32; 2]]) -> Model {
    let slab = |[x, y]: &[f32; 2]| [[*x, *y, 0.0], [x + 40.0, y + 40.0, 5.0]];
    let mut model = made_of(&at.iter().map(slab).collect::<Vec<_>>());
    if at.len() > 1 {
        let object = model.objects()[0].id();
        model.split_to_objects(Some(&BED), object).unwrap();
    }
    model
}

const BRIM_FINS: &str = r#""brim_fins": "auto""#;

#[test]
fn brim_fins_stand_at_the_corners_as_the_references_do() {
    let model = slabs(&[[100.0, 100.0]]);
    let off = laid(&model, 1, "");
    // Only at ears put by hand, and there are none: the same file.
    let none = laid(&model, 1, r#""brim_fins": "painted""#);
    assert_eq!((off.filament(), &off.rest), (0.0, &none.rest));
    let on = laid(&model, 1, BRIM_FINS);
    // The reference's file of the same slab lays 116.8 mm.
    assert!((on.filament() - 116.8).abs() < 0.6, "{}", on.filament());
    assert_eq!(Vec::from_iter(&on.kinds), ["Support"]);
    assert_eq!(on.layers.len(), off.layers.len());
    let highest = on.layers.iter().rposition(|(pushed, _)| *pushed > 0.0);
    assert_eq!(highest, Some(9));
    assert!(on.said.is_empty() && on.notes == off.notes);
    // A brim stops at their feet, and with one they are the same.
    let brim = r#""brim_type": "outer_only", "brim_width": "5""#;
    let brimmed = laid(&model, 1, &format!("{BRIM_FINS}, {brim}"));
    assert!((brimmed.filament() - on.filament()).abs() < 0.1);
}

#[test]
fn a_brim_ear_makes_a_fin_of_its_size() {
    let mut model = slabs(&[[100.0, 100.0]]);
    let copy = model.objects()[0].copies()[0].id();
    model.set_brim_ears(Some(&BED), copy, &[]).unwrap();
    let [low, high] = model.in_scene(Some(&BED), copy).unwrap().1.unwrap();
    let ear = |x: f64, y: f64, radius: f64| BrimEar { at: [x, y], radius };
    let ears = [ear(low[0] + 20.0, low[1], 5.0), ear(high[0], high[1], 7.0)];
    model.set_brim_ears(Some(&BED), copy, &ears).unwrap();
    let sides =
        r#""brim_fins": "painted", "brim_fin_web_layout": "side", "enable_arc_fitting": "0""#;
    let on = laid(&model, 1, sides);
    // The reference's file of them lays 55.8 mm.
    assert!((on.filament() - 55.8).abs() < 0.3, "{}", on.filament());
    let [from, to] = on.reach();
    // 5 mm and 7 mm out, less half a line.
    let reach = [from - low[0], to - high[0]];
    assert!(
        (15.0..16.0).contains(&reach[0]) && (6.0..7.0).contains(&reach[1]),
        "{reach:?}"
    );
}

#[test]
fn what_is_in_the_way_of_brim_fins_is_said() {
    let one = slabs(&[[100.0, 100.0]]);
    let raft = laid(&one, 1, &format!(r#"{BRIM_FINS}, "raft_layers": "2""#));
    assert_eq!(raft.said, [BesideNotice::BrimFinsOnRaft]);
    // In a filament of another type than the part's.
    let named = r##""support_filament": "2", "filament_colour": ["#FFFFFF", "#000000"]"##;
    let more = format!(r#"{BRIM_FINS}, {named}, "filament_type": ["PLA", "PETG"]"#);
    let said = laid(&one, 2, &more).said;
    let [BesideNotice::BrimFinsOfAnother { theirs, part }] = &said[..] else {
        panic!("{said:?}");
    };
    assert_eq!((theirs.as_str(), part.as_str()), ("PETG", "PLA"));
    // Into the corner of the bed the printer keeps clear, and onto the next
    // object: said once, of the first.
    let reaches = |at: &[[f32; 2]], more: &str| laid(&slabs(at), 1, more).said;
    let what = |reached| [BesideNotice::BrimFinsReach(reached)];
    let far = [[0.0, 0.0], [180.0, 180.0]];
    assert_eq!(reaches(&far, BRIM_FINS), what(Reached::BedEdge));
    let beside = [[80.0, 100.0], [123.0, 100.0]];
    assert_eq!(reaches(&beside, BRIM_FINS), what(Reached::Object));
    assert!(reaches(&[[80.0, 100.0], [135.0, 100.0]], BRIM_FINS).is_empty());
    let apart = [[0.0, 100.0], [180.0, 100.0]];
    let said = reaches(
        &apart,
        &format!(r#"{BRIM_FINS}, "print_sequence": "by object""#),
    );
    let beyond = |what: &BesideNotice| match what {
        BesideNotice::BrimFinsBeyond { by } => (by - 6.0).abs() < 0.05,
        _ => false,
    };
    assert!(said.len() == 2 && said.iter().all(beyond), "{said:?}");
}

/// A slab of 30 x 30 x 3 mm on a foot of 4 x 4 x 1 mm.
fn stool() -> Model {
    made_of(&[
        [[113.0, 113.0, 0.0], [117.0, 117.0, 1.05]],
        [[100.0, 100.0, 1.0], [130.0, 130.0, 4.0]],
    ])
}

#[test]
fn anchors_tie_a_part_that_hardly_stands_to_its_supports() {
    let model = stool();
    let supports = r#""enable_support": "1", "support_type": "normal(auto)""#;
    let bare = laid(&model, 1, supports);
    // Where they are painted, and nothing is: the same file.
    let none = laid(
        &model,
        1,
        &format!(r#"{supports}, "support_anchors": "painted""#),
    );
    assert_eq!(bare.rest, none.rest);
    let with = format!(r#"{supports}, "support_anchors": "auto""#);
    let on = laid(&model, 1, &with);
    // The reference's file has 211.0 mm of them, and 0.22 mm more with anchors.
    assert!((bare.filament() - 211.0).abs() < 0.5, "{}", bare.filament());
    let more = on.filament() - bare.filament();
    assert!((more - 0.22).abs() < 0.02, "{more}");
    assert!(on.notes.is_empty() && on.said.is_empty(), "{:?}", on.notes);
    // Their own is the dense layers' filament.
    let named = format!(r#"{with}, "support_interface_filament": "2", "support_filament": "1""#);
    assert_eq!(laid(&model, 2, &named).tools, [0, 1].into());
    // With nothing to stand on there are none.
    assert_eq!(
        laid(&model, 1, r#""support_anchors": "auto""#).filament(),
        0.0
    );
}

#[test]
fn what_is_painted_for_anchors_has_a_support_under_it() {
    let mut model = ledge();
    let manual = r#""enable_support": "1", "support_type": "normal(manual)""#;
    let plain = laid(&model, 1, manual);
    let under = |at: [f32; 3]| at[2] == 12.0;
    painted_face(&mut model, "2C", under);
    // The paint is for nothing with anchors off.
    let off = laid(&model, 1, manual);
    assert_eq!((off.filament(), plain.filament()), (0.0, 0.0));
    let on = laid(
        &model,
        1,
        &format!(r#"{manual}, "support_anchors": "painted""#),
    );
    // As much as where a support is painted, and the anchors.
    painted_face(&mut model, "4", under);
    let enforced = laid(&model, 1, manual).filament();
    let more = on.filament() - enforced;
    assert!(enforced > 100.0 && (0.05..5.0).contains(&more), "{more}");
}

#[test]
fn stabilizers_stand_round_a_thin_post_without_supports() {
    let model = posts(1, 50.0);
    let off = laid(&model, 1, "");
    assert_eq!(off.filament(), 0.0);
    // Nothing is painted, so by hand there are none: the same file.
    let manual = laid(&model, 1, r#""stabilizer_supports": "manual""#);
    assert_eq!(manual.rest, off.rest);
    let struts = laid(&model, 1, r#""stabilizer_supports": "auto""#);
    assert!(struts.notes.is_empty() && struts.said.is_empty());
    let ribs = r#""stabilizer_supports": "auto", "stabilizer_column_shape": "rib""#;
    let ribs = laid(&model, 1, ribs);
    // A fill that is not one of theirs is said, set for the plate alone.
    let cubic = r#""stabilizer_supports": "auto", "stabilizer_wall_loops": "1",
        "stabilizer_infill_pattern": "cubic""#;
    let cubic = laid(&model, 1, cubic).notes;
    assert!(
        cubic.len() == 1 && cubic[0].starts_with("stabilizer_infill_pattern \"cubic\""),
        "{cubic:?}"
    );
    // As much as in the reference's files.
    assert!(
        (struts.filament() - 163.2).abs() < 1.0,
        "{}",
        struts.filament()
    );
    assert!((ribs.filament() - 447.8).abs() < 2.0, "{}", ribs.filament());
    // Three pillars round the post, from the bed up: those behind it reach
    // little past it, the foot of the one before it 4 mm.
    let across = struts.reach()[1] - struts.reach()[0];
    assert!((9.0..12.0).contains(&across), "{across}");
    assert!(struts.layers[0].0 > 0.0);
}

#[test]
fn a_side_painted_for_stabilizers_has_a_strut_for_every_ring_of_its_height() {
    let mut model = posts(1, 50.0);
    let far = model.objects()[0].shape().parts()[0]
        .mesh
        .bounds()
        .unwrap()
        .1[0];
    painted_face(&mut model, "0C", |at| at[0] >= far);
    let painted = laid(&model, 1, r#""stabilizer_supports": "manual""#);
    // One pillar on the painted side, up to near the top; the reference has
    // two, one for each triangle, that end at two thirds of the height.
    let laid_on = painted.layers.iter().filter(|(pushed, _)| *pushed > 0.0);
    assert!(laid_on.count() > 200);
    assert!(painted.reach()[0] > painted.reach()[1] - 10.0);
    // And none of it without the setting.
    assert_eq!(laid(&model, 1, "").filament(), 0.0);
}

#[test]
fn struts_stand_on_a_raft_and_ribs_are_refused_there_and_that_is_said() {
    let model = posts(1, 30.0);
    for style in [
        "",
        r#", "support_type": "tree(auto)", "support_style": "tree_slim""#,
    ] {
        let raft = format!(r#""enable_support": "1", "raft_layers": "2"{style}"#);
        let bare = laid(&model, 1, &raft);
        let with = |shape: &str| {
            let more = format!(
                r#"{raft}, "stabilizer_supports": "auto", "stabilizer_column_shape": "{shape}""#
            );
            laid(&model, 1, &more)
        };
        let ribs = with("rib");
        assert_eq!(ribs.said, [BesideNotice::RibsOnRaft]);
        assert_eq!(ribs.filament(), bare.filament());
        // The raft is laid under the pillars too.
        let struts = with("round");
        assert_eq!(struts.said, []);
        let layers = |own: &Laid| {
            own.layers
                .iter()
                .map(|(pushed, _)| *pushed)
                .collect::<Vec<_>>()
        };
        let (on, off) = (layers(&struts), layers(&bare));
        assert!(
            on[0] > off[0] * 1.05 && on[1] > off[1] * 1.05,
            "{style} {:?} {:?}",
            &on[..4],
            &off[..4]
        );
        assert!(on.iter().filter(|pushed| **pushed > 0.0).count() > 50);
    }
}
