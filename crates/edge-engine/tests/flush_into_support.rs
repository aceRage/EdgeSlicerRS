//! What a filament change flushes goes into the supports of its layer,
//! laid first in the new filament (`flush_into_support`, ToolOrdering.cpp
//! `mark_wiping_extrusions`), and only the rest is flushed by the printer.

use std::path::{Path, PathBuf};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Bed, Chosen, Model, Overrides, Unwatched};
use edge_mesh::{Mesh, primitives::cuboid};

const BED: Bed = Bed {
    min: [0.0, 0.0],
    max: [256.0, 256.0],
};

fn x1c(filaments: usize) -> Chosen {
    let profiles: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join("resources/profiles");
    let vendor = Vendor::open(&profiles, "BBL").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let filament = preset(Kind::Filament, "Bambu PLA Basic @BBL X1C");
    Chosen {
        machine: Some(preset(Kind::Machine, "Bambu Lab X1 Carbon 0.4 nozzle")),
        process: Some(preset(Kind::Process, "0.20mm Standard @BBL X1C")),
        filaments: vec![filament; filaments],
    }
}

/// A block in filament 1 and, in filament 2, a post with an arm out over
/// the bed at 2 mm and further out at 3 mm, with `own` settings.
fn plate(own: &[(&str, &str)]) -> Model {
    plate_beside(own, &[])
}

/// The same with blocks 12 by 15 mm and 4 mm high in filament 2, each with
/// its corner there.
fn plate_beside(own: &[(&str, &str)], blocks: &[[f32; 2]]) -> Model {
    let mut soup = cuboid([100.0, 120.0, 0.0], [112.0, 135.0, 4.0]).to_vec();
    // The post and its arm in x and z, 15 mm deep.
    let outline = [
        [0.0, 0.0],
        [6.0, 0.0],
        [6.0, 2.0],
        [15.0, 2.0],
        [15.0, 3.0],
        [24.0, 3.0],
        [24.0, 4.0],
        [0.0, 4.0],
    ];
    let at = |[x, z]: [f32; 2], y: f32| [150.0 + x, y, z];
    for [a, b, c] in [
        [0, 1, 2],
        [0, 2, 7],
        [2, 3, 4],
        [4, 5, 6],
        [2, 4, 7],
        [4, 6, 7],
    ] {
        let corner = |of: usize, y| at(outline[of], y);
        soup.push([a, b, c].map(|of| corner(of, 120.0)));
        soup.push([a, c, b].map(|of| corner(of, 135.0)));
    }
    for (at_a, a) in outline.iter().enumerate() {
        let b = outline[(at_a + 1) % outline.len()];
        soup.push([at(*a, 120.0), at(*a, 135.0), at(b, 135.0)]);
        soup.push([at(*a, 120.0), at(b, 135.0), at(b, 120.0)]);
    }
    for [x, y] in blocks {
        soup.extend(cuboid([*x, *y, 0.0], [x + 12.0, y + 15.0, 4.0]));
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("arm.stl");
    let mesh = Mesh::from_triangle_soup(soup);
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.split_to_objects(Some(&BED), object).unwrap();
    let second = model.objects()[1].id();
    model.set_filament(Some(&BED), second, 2).unwrap();
    let others: Vec<_> = model.objects()[2..].iter().map(|own| own.id()).collect();
    for other in others {
        model.set_filament(Some(&BED), other, 2).unwrap();
    }
    let own: Vec<(String, Option<String>)> = (own.iter())
        .map(|(key, value)| ((*key).to_owned(), Some((*value).to_owned())))
        .collect();
    if !own.is_empty() {
        model.set_object_settings(Some(&BED), second, &own).unwrap();
    }
    model
}

/// What a plate's file lays, layer by layer.
struct Laid {
    /// The tools that lay supports, and whether each does once it has laid
    /// something of the objects there.
    supports: Vec<Vec<(usize, bool)>>,
    /// The tools of the layer in the order they print.
    tools: Vec<Vec<usize>>,
    /// The filament the changes flush, in mm, and that by layer.
    flushed: f64,
    flushed_on: Vec<f64>,
    notes: Vec<String>,
}

fn laid(own: &[(&str, &str)], more: &str) -> Laid {
    laid_in(2, own, more)
}

/// The same with that many filaments chosen.
fn laid_in(filaments: usize, own: &[(&str, &str)], more: &str) -> Laid {
    laid_on(plate(own), filaments, more)
}

/// What the file of a plate lays with that many filaments chosen.
fn laid_on(plate: Model, filaments: usize, more: &str) -> Laid {
    let colours = vec!["\"#FFFFFF\"", "\"#000000\"", "\"#FF0000\""][..filaments].join(", ");
    let settings = Settings::from_json(&format!(
        r##"{{"enable_support": "1", "support_type": "normal(auto)", "enable_prime_tower": "1",
            "filament_colour": [{colours}]{more}}}"##
    ))
    .unwrap();
    let overrides = Overrides {
        settings,
        ..Overrides::default()
    };
    let job =
        edge_engine::prepare(plate.place(None).unwrap(), &x1c(filaments), &overrides).unwrap();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    let notes = sliced.notes().cloned().collect();
    let gcode = sliced.gcode("2001-01-01 at 00:00:00").unwrap();
    let text = String::from_utf8(gcode.text).unwrap();
    let mut laid = Laid {
        supports: Vec::new(),
        tools: Vec::new(),
        flushed: 0.0,
        flushed_on: Vec::new(),
        notes,
    };
    let (mut tool, mut feature, mut started) = (0, "", false);
    let mut flushing = false;
    for line in text.lines() {
        if line.starts_with("; CHANGE_LAYER") {
            laid.supports.push(Vec::new());
            laid.flushed_on.push(0.0);
            laid.tools.push(vec![tool]);
            started = false;
        } else if let Some(name) = line.strip_prefix("; FEATURE: ") {
            feature = name;
        } else if line.starts_with("; FLUSH_START") || line.starts_with("; FLUSH_END") {
            flushing = line.starts_with("; FLUSH_START");
        } else if let Some(to) = line.strip_prefix('T').and_then(|to| to.parse().ok())
            && to < filaments
        {
            (tool, started) = (to, false);
            if let Some(tools) = laid.tools.last_mut() {
                tools.push(tool);
            }
        } else if line.starts_with("G1 ") {
            let pushed = (line.split_whitespace())
                .find_map(|word| word.strip_prefix('E'))
                .and_then(|word| word.parse::<f64>().ok())
                .unwrap_or(0.0);
            if flushing && !laid.tools.is_empty() {
                laid.flushed += pushed;
                *laid.flushed_on.last_mut().unwrap() += pushed;
            } else if pushed > 0.0 && line.contains('X') && feature.starts_with("Support") {
                if let Some(supports) = laid.supports.last_mut()
                    && supports.last().is_none_or(|last| last.0 != tool)
                {
                    supports.push((tool, started));
                }
            } else if pushed > 0.0 && line.contains('X') && feature != "Prime tower" {
                started = true;
            }
        }
    }
    laid
}

#[test]
fn a_change_is_flushed_into_the_supports_first() {
    let on = laid(&[], "");
    let off = laid(&[], r#", "flush_into_support": "0""#);
    assert_eq!(on.tools, off.tools);
    let mut changed = 0;
    for ((on, off), tools) in on.supports.iter().zip(&off.supports).zip(&on.tools) {
        let [first, second] = tools[..] else {
            continue;
        };
        if on.is_empty() {
            continue;
        }
        changed += 1;
        // With the filament the change brought, before anything else in it;
        // left alone, with the one the layer starts with.
        assert_eq!(on, &[(second, false)]);
        assert!(off.iter().all(|(tool, _)| *tool == first), "{off:?}");
    }
    assert!(changed > 5, "{changed}");
    // What the supports took is not flushed.
    assert!(
        on.flushed < off.flushed - 10.0,
        "{} against {}",
        on.flushed,
        off.flushed
    );
    assert!(
        on.notes
            .iter()
            .all(|note| !note.contains("flush_into_support"))
    );
}

/// The supports of one object take the flush before anything of any other is
/// laid in the new filament (GCode.cpp `process_layer`,
/// `print_wipe_extrusions`): what is left of the old one goes into them and
/// into no wall.
#[test]
fn a_change_is_flushed_into_supports_before_another_objects_walls() {
    // On either side of it, so that one of the two comes before it.
    let plate = plate_beside(&[], &[[130.0, 60.0], [150.0, 190.0]]);
    let on = laid_on(plate, 2, "");
    let mut changed = 0;
    for (supports, tools) in on.supports.iter().zip(&on.tools) {
        let [_, second] = tools[..] else {
            continue;
        };
        if supports.is_empty() {
            continue;
        }
        changed += 1;
        assert_eq!(supports, &[(second, false)]);
    }
    assert!(changed > 5, "{changed}");
}

#[test]
fn an_object_may_be_left_out_and_a_named_filament_stays() {
    // The object's own setting goes over the plate's.
    let off = laid(&[], r#", "flush_into_support": "0""#);
    let own = laid(&[("flush_into_support", "0")], "");
    assert_eq!(own.supports, off.supports);
    assert!((own.flushed - off.flushed).abs() < 1e-6);
    assert!((own.notes.iter()).all(|note| !note.contains("flush_into_support")));
    // Supports in filament 2, body and dense layers, stay in it.
    let named = [
        ("support_filament", "2"),
        ("support_interface_filament", "2"),
    ];
    let named = laid(&named, "");
    let tools: Vec<usize> = named
        .supports
        .iter()
        .flatten()
        .map(|(tool, _)| *tool)
        .collect();
    assert!(
        tools.len() > 5 && tools.iter().all(|tool| *tool == 1),
        "{tools:?}"
    );
    assert!((named.flushed - off.flushed).abs() < 1e-6);
}

/// On a layer the body is woven into the dense layers nothing is flushed
/// into it (ToolOrdering.cpp `mark_wiping_extrusions`, `interlock_woven`),
/// and it is on those below.
#[test]
fn nothing_is_flushed_into_a_woven_layer() {
    let woven = |more: &str| {
        let own = [
            ("support_interface_filament", "3"),
            ("support_interface_top_layers", "3"),
            ("support_interface_not_for_body", "0"),
            ("support_interface_interlock", "1"),
            ("support_interface_interlock_layers", "2"),
        ];
        laid_in(3, &own, more)
    };
    let (on, off) = (woven(""), woven(r#", "flush_into_support": "0""#));
    assert!((on.notes.iter()).all(|note| !note.contains("support_interface_")));
    let taken: Vec<bool> = (on.flushed_on.iter().zip(&off.flushed_on))
        .map(|(on, off)| on + 1.0 < *off)
        .collect();
    // Under the arm's first step: plain layers, two woven ones with the body
    // of the second step's supports beside them, and the contact layer.
    let first = (on.supports.iter())
        .position(|supports| supports.iter().any(|(tool, _)| *tool == 2))
        .unwrap();
    assert!(taken[..first].iter().all(|taken| *taken), "{taken:?}");
    assert_eq!(taken[first..first + 3], [false, false, true]);
}

/// Supports whose dense layers are matched to the walls over them take no
/// flush (ToolOrdering.cpp `is_support_overriddable`).
#[test]
fn matched_supports_take_no_flush() {
    let matched = r#", "support_filament_matching": "1""#;
    let on = laid(&[], matched);
    let off = laid(&[], &format!(r#"{matched}, "flush_into_support": "0""#));
    assert!((on.flushed - off.flushed).abs() < 1e-6);
}
