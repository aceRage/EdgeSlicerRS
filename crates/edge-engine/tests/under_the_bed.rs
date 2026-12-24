//! Where a project's objects stand over and under the bed: what lies under
//! it is cut away, what hangs over it is refused without supports, and a
//! file that is no project of the reference's has every object stood on it.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Chosen, Failure, Model, Overrides, Saving, Unwatched};

/// A 20 mm cube in two rings of faces, 0 to 10 and 10 to 20 mm up, the
/// lower one's front painted in filament 2 where `paint`.
fn cube(id: u32, x: f64, paint: bool) -> String {
    let mut out = format!(r#"<object id="{id}" type="model"><mesh><vertices>"#);
    for z in [0, 10, 20] {
        for (dx, dy) in [(0.0, 0.0), (20.0, 0.0), (20.0, 20.0), (0.0, 20.0)] {
            let _ = write!(
                out,
                r#"<vertex x="{}" y="{}" z="{z}"/>"#,
                x + dx,
                120.0 + dy
            );
        }
    }
    out.push_str("</vertices><triangles>");
    let mut face = |a: u32, b: u32, c: u32, painted: bool| {
        let paint = if painted { r#" paint_color="8""# } else { "" };
        let _ = write!(out, r#"<triangle v1="{a}" v2="{b}" v3="{c}"{paint}/>"#);
    };
    face(0, 2, 1, false);
    face(0, 3, 2, false);
    for ring in [0, 4] {
        for side in 0..4 {
            let (a, b) = (ring + side, ring + (side + 1) % 4);
            let front = paint && ring == 0 && side == 0;
            face(a, b, b + 4, front);
            face(a, b + 4, a + 4, front);
        }
    }
    face(8, 9, 10, false);
    face(8, 10, 11, false);
    out.push_str("</triangles></mesh></object>");
    out
}

/// A project of cubes side by side, each lifted by its entry of `lifts`,
/// written by `application`; `flag` goes on each object's settings.
fn project(dir: &Path, application: &str, lifts: &[f64], paint: bool, flag: &str) -> PathBuf {
    let (mut objects, mut items) = (String::new(), String::new());
    let (mut of_objects, mut on_plate) = (String::new(), String::new());
    for (at, lift) in lifts.iter().enumerate() {
        let id = at + 1;
        objects += &cube(id as u32, 60.0 + 60.0 * at as f64, paint);
        let _ = write!(
            items,
            r#"<item objectid="{id}" transform="1 0 0 0 1 0 0 0 1 0 0 {lift}"/>"#
        );
        let _ = write!(
            of_objects,
            r#"<object id="{id}"{flag}><metadata key="name" value="cube {id}"/><metadata key="extruder" value="1"/></object>"#
        );
        let _ = write!(
            on_plate,
            r#"<model_instance><metadata key="object_id" value="{id}"/><metadata key="instance_id" value="0"/></model_instance>"#
        );
    }
    let model = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02"><metadata name="Application">{application}</metadata><resources>{objects}</resources><build>{items}</build></model>"#
    );
    let config = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><config>{of_objects}<plate><metadata key="plater_id" value="1"/>{on_plate}</plate></config>"#
    );
    let settings = r##"{"printer_settings_id": "Snapmaker U1 (0.4 nozzle)", "printable_area": ["0.5x1", "270.5x1", "270.5x271", "0.5x271"], "filament_colour": ["#FFFFFF", "#000000"]}"##;
    let path = dir.join("cubes.3mf");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    for (name, text) in [
        ("3D/3dmodel.model", model.as_str()),
        ("Metadata/project_settings.config", settings),
        ("Metadata/model_settings.config", &config),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    path
}

/// The G-code of a model on the U1 with `set`.
fn sliced(model: &Model, set: &str) -> Result<String, Failure> {
    let profiles =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/EdgeSlicer/resources/profiles");
    let vendor = Vendor::open(&profiles, "Snapmaker").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let chosen = Chosen {
        machine: Some(preset(Kind::Machine, "Snapmaker U1 (0.4 nozzle)")),
        process: Some(preset(
            Kind::Process,
            "0.20mm Standard @Snapmaker U1 (0.4 nozzle)",
        )),
        filaments: vec![preset(Kind::Filament, "Generic PLA @U1 0.4 nozzle"); 2],
    };
    let overrides = Overrides {
        settings: Settings::from_json(set).unwrap(),
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None)?, &chosen, &overrides)?;
    let gcode = edge_engine::slice(job, &Unwatched)?.gcode("2001-01-01 at 00:00:00")?;
    Ok(String::from_utf8(gcode.text)?)
}

/// Each layer's height and the filament laid for `kind` on it, in mm.
fn layers(gcode: &str, kind: &str) -> Vec<(f64, f64)> {
    let mut found: Vec<(f64, f64)> = Vec::new();
    let mut on = false;
    for line in gcode.lines() {
        if let Some(z) = line.strip_prefix(";Z:") {
            found.push((z.trim().parse().unwrap(), 0.0));
        } else if let Some(of) = line.strip_prefix(";TYPE:") {
            on = of.trim() == kind;
        } else if on
            && line.starts_with("G1 ")
            && (line.contains(" X") || line.contains(" Y"))
            && let Some(e) = line.split(' ').find_map(|word| word.strip_prefix('E'))
            && let Some(last) = found.last_mut()
        {
            last.1 += e.parse::<f64>().unwrap_or(0.0).max(0.0);
        }
    }
    found
}

const OURS: &str = "EdgeSlicer-2.4.9";

#[test]
fn a_part_partly_under_the_bed_is_cut_at_the_bed() {
    let dir = tempfile::tempdir().unwrap();
    let open = |lifts: &[f64], application: &str| {
        Model::open(&project(dir.path(), application, lifts, false, "")).unwrap()
    };
    let sunk = sliced(&open(&[-5.0], OURS), "{}").unwrap();
    let laid = layers(&sunk, "Outer wall");
    // 0.25 mm, then 0.2 mm each up to the 15 mm that are left.
    assert_eq!(laid.len(), 75);
    assert!((laid.last().unwrap().0 - 15.05).abs() < 1e-6);
    // It stands on what the bed cuts.
    assert!(layers(&sunk, "Bottom surface")[0].1 > 10.0);
    // Beside another, by its own height.
    let two = sliced(&open(&[0.0, -5.0], OURS), "{}").unwrap();
    let walls = layers(&two, "Outer wall");
    assert_eq!(walls.len(), 100);
    assert!((walls[50].1 / walls[90].1 - 2.0).abs() < 0.05);
    // One wholly under the bed is left out, and nothing else is there.
    let one = sliced(&open(&[0.0, -25.0], OURS), "{}").unwrap();
    let walls = layers(&one, "Outer wall");
    assert!((walls[50].1 / walls[90].1 - 1.0).abs() < 0.05);
    assert!(sliced(&open(&[-25.0], OURS), "{}").is_err());
}

#[test]
fn a_part_over_the_bed_is_refused_without_supports() {
    let dir = tempfile::tempdir().unwrap();
    for lifts in [&[5.0][..], &[0.0, 5.0], &[0.3]] {
        let model = Model::open(&project(dir.path(), OURS, lifts, false, "")).unwrap();
        let said = sliced(&model, "{}").unwrap_err().to_string();
        assert!(said.contains("has empty initial layer"), "{said}");
    }
    let model = Model::open(&project(dir.path(), OURS, &[5.0], false, "")).unwrap();
    let held = sliced(&model, r#"{"enable_support": "1"}"#).unwrap();
    let top = layers(&held, "Outer wall").last().unwrap().0;
    assert!((25.0..25.2).contains(&top), "{top}");
}

#[test]
fn a_file_of_another_kind_has_every_object_stood_on_the_bed() {
    let dir = tempfile::tempdir().unwrap();
    let file = |lifts: &[f64]| project(dir.path(), "Another-1.0", lifts, false, "");
    let level = sliced(&Model::open(&file(&[0.0, 0.0])).unwrap(), "{}").unwrap();
    let uneven = sliced(&Model::open(&file(&[-5.0, 5.0])).unwrap(), "{}").unwrap();
    assert!(layers(&level, "Outer wall") == layers(&uneven, "Outer wall"));
}

#[test]
fn a_height_range_is_measured_from_the_bed() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = Model::open(&project(dir.path(), OURS, &[-5.0], false, "")).unwrap();
    let object = model.objects()[0].id();
    let range = edge_3mf::LayerRange {
        min_z: 5.0,
        max_z: 10.0,
        settings: vec![("wall_loops".into(), "5".into())],
    };
    model.set_height_ranges(None, object, vec![range]).unwrap();
    let inner = layers(&sliced(&model, "{}").unwrap(), "Inner wall");
    let at = |z: f64| inner.iter().find(|(top, _)| *top > z).unwrap().1;
    assert!(at(7.0) > 2.0 * at(3.0), "{} {}", at(7.0), at(3.0));
    assert!(at(7.0) > 2.0 * at(12.0));
}

/// The unpainted underside lies under the bed, so it takes nothing from
/// the paint on the first layers' side.
#[test]
fn paint_reaches_down_to_the_bed_on_a_sunk_part() {
    let dir = tempfile::tempdir().unwrap();
    let model = Model::open(&project(dir.path(), OURS, &[-5.0], true, "")).unwrap();
    let gcode = sliced(&model, r#"{"enable_prime_tower": "0"}"#).unwrap();
    // What filament 2 lays on each layer.
    let (mut tool, mut z, mut second) = (0, 0.0, std::collections::BTreeSet::new());
    for line in gcode.lines() {
        if let Some(at) = line.strip_prefix(";Z:") {
            z = at.trim().parse::<f64>().unwrap();
        } else if let Some(Ok(to)) = line.strip_prefix('T').map(str::parse::<usize>) {
            tool = to;
        } else if tool == 1 && line.starts_with(";TYPE:Outer wall") {
            second.insert((z * 100.0).round() as i64);
        }
    }
    for layer in [25, 45, 65, 85, 105] {
        assert!(second.contains(&layer), "{layer}: {second:?}");
    }
    assert!(!second.contains(&905));
}

#[test]
fn a_project_is_opened_as_the_references_window_opens_it() {
    let dir = tempfile::tempdir().unwrap();
    let lows = |lifts: &[f64], flag: &str| -> Vec<f64> {
        let path = project(dir.path(), OURS, lifts, false, flag);
        let model = Model::open_in_window(&path).unwrap();
        (model.objects().iter())
            .map(|object| object.copies()[0].reach().unwrap()[0][2])
            .collect()
    };
    // Hanging and buried objects are stood on the bed, sunk ones stay.
    assert_eq!(lows(&[5.0, -5.0, -25.0], ""), [0.0, -5.0, 0.0]);
    // One that keeps its height stays, and says so when it is saved.
    let keeps = r#" auto_drop="0""#;
    assert_eq!(lows(&[5.0, -5.0], keeps), [5.0, -5.0]);
    let path = project(dir.path(), OURS, &[5.0], false, keeps);
    let saved = dir.path().join("saved.3mf");
    Model::open_in_window(&path)
        .unwrap()
        .save(&saved, &Saving::None, None)
        .unwrap();
    let again = Model::open_in_window(&saved).unwrap();
    assert_eq!(again.objects()[0].copies()[0].reach().unwrap()[0][2], 5.0);
    // Added to a plate, a sunk one is stood on the bed too.
    let path = project(dir.path(), OURS, &[-5.0], false, "");
    let added = Model::open_to_add(&path).unwrap();
    assert_eq!(added.objects()[0].copies()[0].reach().unwrap()[0][2], 0.0);
}
