//! What stands wholly off the bed is left out of the print and said, as the
//! reference leaves it out; what is partly on it is refused.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Bed, Chosen, Failure, Model, Overrides, Unwatched};

/// A project of 10 mm cubes, one object each with its copies' lower left
/// corners, over plates that list their `(object, copy)`.
fn project(dir: &Path, cubes: &[&[[f64; 3]]], plates: &[&[(usize, usize)]]) -> PathBuf {
    let (mut objects, mut items, mut named) = (String::new(), String::new(), String::new());
    for (at, copies) in cubes.iter().enumerate() {
        let id = at + 1;
        let _ = write!(
            objects,
            r#"<object id="{id}" type="model"><mesh><vertices>"#
        );
        for corner in 0..8 {
            let [x, y, z] = [0, 1, 2].map(|axis| (corner >> axis & 1) * 10);
            let _ = write!(objects, r#"<vertex x="{x}" y="{y}" z="{z}"/>"#);
        }
        objects.push_str("</vertices><triangles>");
        for [a, b, c, d] in [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ] {
            for [a, b, c] in [[a, b, c], [a, c, d]] {
                let _ = write!(objects, r#"<triangle v1="{a}" v2="{b}" v3="{c}"/>"#);
            }
        }
        objects.push_str("</triangles></mesh></object>");
        for [x, y, z] in *copies {
            let _ = write!(
                items,
                r#"<item objectid="{id}" transform="1 0 0 0 1 0 0 0 1 {x} {y} {z}"/>"#
            );
        }
        let _ = write!(
            named,
            r#"<object id="{id}"><metadata key="name" value="cube {id}"/><metadata key="extruder" value="1"/></object>"#
        );
    }
    for (at, on) in plates.iter().enumerate() {
        let _ = write!(
            named,
            r#"<plate><metadata key="plater_id" value="{}"/>"#,
            at + 1
        );
        for (object, copy) in *on {
            let _ = write!(
                named,
                r#"<model_instance><metadata key="object_id" value="{}"/><metadata key="instance_id" value="{copy}"/></model_instance>"#,
                object + 1
            );
        }
        named.push_str("</plate>");
    }
    let model = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02"><metadata name="Application">EdgeSlicer-2.4.9</metadata><resources>{objects}</resources><build>{items}</build></model>"#
    );
    let named = format!(r#"<?xml version="1.0" encoding="UTF-8"?><config>{named}</config>"#);
    let settings = r##"{"printer_settings_id": "Snapmaker U1 (0.4 nozzle)", "printable_area": ["0.5x1", "270.5x1", "270.5x271", "0.5x271"], "filament_colour": ["#FFFFFF"]}"##;
    let path = dir.join("cubes.3mf");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    for (name, text) in [
        ("3D/3dmodel.model", model.as_str()),
        ("Metadata/project_settings.config", settings),
        ("Metadata/model_settings.config", &named),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    path
}

/// The presets of a printer with 0.2 mm layers and PLA.
fn chosen(vendor: &str, machine: &str, process: &str, filament: &str) -> Chosen {
    let profiles =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/EdgeSlicer/resources/profiles");
    let vendor = Vendor::open(&profiles, vendor).unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    Chosen {
        machine: Some(preset(Kind::Machine, machine)),
        process: Some(preset(Kind::Process, process)),
        filaments: vec![preset(Kind::Filament, filament)],
    }
}

fn u1() -> Chosen {
    chosen(
        "Snapmaker",
        "Snapmaker U1 (0.4 nozzle)",
        "0.20mm Standard @Snapmaker U1 (0.4 nozzle)",
        "Generic PLA @U1 0.4 nozzle",
    )
}

/// The box round what a plate's walls are laid at, and what is said.
fn walls(
    model: &Model,
    plate: u32,
    chosen: &Chosen,
    set: &str,
) -> Result<([f64; 4], Vec<String>), Failure> {
    let overrides = Overrides {
        settings: Settings::from_json(set).unwrap(),
        ..Overrides::default()
    };
    let loaded = model.place_for(Some(plate), chosen, &overrides)?;
    let job = edge_engine::prepare(loaded, chosen, &overrides)?;
    let said = job.remarks.clone();
    let gcode = edge_engine::slice(job, &Unwatched)?.gcode("2001-01-01 at 00:00:00")?;
    let mut reach = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    let mut on = false;
    for line in String::from_utf8(gcode.text)?.lines() {
        let kind = (line.strip_prefix(";TYPE:")).or(line.strip_prefix("; FEATURE: "));
        if let Some(kind) = kind {
            on = kind == "Outer wall";
        }
        let word = |axis| {
            (line.split(' ').find_map(|word| word.strip_prefix(axis)))
                .and_then(|value| value.parse::<f64>().ok())
        };
        if on
            && line.starts_with("G1 ")
            && let (Some(x), Some(y)) = (word('X'), word('Y'))
        {
            reach = [
                reach[0].min(x),
                reach[1].min(y),
                reach[2].max(x),
                reach[3].max(y),
            ];
        }
    }
    let said = (said.into_iter())
        .filter(|note| note.contains("wholly"))
        .collect();
    Ok((reach, said))
}

/// Whether walls laid at `found` are those of cubes from `low` to `high`.
fn close(found: [f64; 4], [x0, y0, x1, y1]: [f64; 4]) -> bool {
    (found.iter().zip([x0, y0, x1, y1])).all(|(at, edge)| (at - edge).abs() < 0.5)
}

#[test]
fn what_stands_wholly_off_the_bed_is_left_out_and_named() {
    let dir = tempfile::tempdir().unwrap();
    for away in [
        [300.0, 100.0, 0.0],
        [-9.6, 100.0, 0.0],
        [100.0, -5000.0, 0.0],
    ] {
        let cubes: [&[[f64; 3]]; 2] = [&[[100.0, 100.0, 0.0]], &[away]];
        let path = project(dir.path(), &cubes, &[&[(0, 0), (1, 0)]]);
        let (found, said) = walls(&Model::open(&path).unwrap(), 1, &u1(), "{}").unwrap();
        assert!(close(found, [100.0, 100.0, 110.0, 110.0]), "{found:?}");
        assert_eq!(
            said,
            [r#"object "cube 2" stands wholly off the bed, so it is left out of the print"#]
        );
    }
}

#[test]
fn what_is_partly_off_the_bed_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    // The bed runs from 0.5 to 270.5 mm.
    for x in [265.0, 270.0, -5.0, -9.0] {
        let cubes: [&[[f64; 3]]; 2] = [&[[100.0, 100.0, 0.0]], &[[x, 100.0, 0.0]]];
        let path = project(dir.path(), &cubes, &[&[(0, 0), (1, 0)]]);
        let said = walls(&Model::open(&path).unwrap(), 1, &u1(), "{}")
            .unwrap_err()
            .to_string();
        assert!(said.contains("no G-code was written"), "{x}: {said}");
    }
}

#[test]
fn a_plate_with_everything_off_the_bed_is_refused_with_the_reason() {
    let dir = tempfile::tempdir().unwrap();
    let path = project(dir.path(), &[&[[300.0, 100.0, 0.0]]], &[&[(0, 0)]]);
    let said = walls(&Model::open(&path).unwrap(), 1, &u1(), "{}")
        .unwrap_err()
        .to_string();
    assert!(
        said.ends_with(r#": nothing printable to slice: object "cube 1" stands wholly off the bed, so it is left out of the print"#),
        "{said}"
    );
}

#[test]
fn of_several_copies_those_off_or_under_the_bed_are_counted() {
    let dir = tempfile::tempdir().unwrap();
    let copies: &[[f64; 3]] = &[
        [100.0, 100.0, 0.0],
        [300.0, 100.0, 0.0],
        [130.0, 100.0, -20.0],
        [160.0, 100.0, 0.0],
        [300.0, 150.0, 0.0],
    ];
    let path = project(
        dir.path(),
        &[copies],
        &[&[(0, 0), (0, 1), (0, 2), (0, 3), (0, 4)]],
    );
    let (found, said) = walls(&Model::open(&path).unwrap(), 1, &u1(), "{}").unwrap();
    assert!(close(found, [100.0, 100.0, 170.0, 110.0]), "{found:?}");
    assert_eq!(
        said,
        [
            r#"object "cube 1": 2 of its 5 copies stand wholly off the bed, so nothing is printed there"#,
            r#"object "cube 1": 1 of its 5 copies stands wholly under the bed, so nothing is printed there"#,
        ]
    );
}

/// The bed is that of the printer sliced for, not of the one in the file.
#[test]
fn the_bed_is_the_chosen_printers() {
    let dir = tempfile::tempdir().unwrap();
    let cubes: [&[[f64; 3]]; 2] = [&[[100.0, 100.0, 0.0]], &[[258.0, 100.0, 0.0]]];
    let path = project(dir.path(), &cubes, &[&[(0, 0), (1, 0)]]);
    let model = Model::open(&path).unwrap();
    let (found, said) = walls(&model, 1, &u1(), "{}").unwrap();
    assert!(close(found, [100.0, 100.0, 268.0, 110.0]), "{found:?}");
    assert!(said.is_empty(), "{said:?}");
    // 256 mm wide.
    let smaller = chosen(
        "BBL",
        "Bambu Lab X1 Carbon 0.4 nozzle",
        "0.20mm Standard @BBL X1C",
        "Generic PLA",
    );
    let (found, said) = walls(&model, 1, &smaller, "{}").unwrap();
    // Its nozzle stands 2 mm further back (`extruder_offset`).
    assert!(close(found, [100.0, 98.0, 110.0, 108.0]), "{found:?}");
    assert_eq!(said.len(), 1, "{said:?}");
    // One set by hand comes before the printer's.
    let set = r#"{"printable_area": ["0x0", "200x0", "200x200", "0x200"]}"#;
    let (_, said) = walls(&model, 1, &u1(), set).unwrap();
    assert_eq!(said.len(), 1, "{said:?}");
}

/// The window puts what a file lists wrongly on the plate it stands on, and
/// leaves what stands on none to be told of; an edit then takes that off.
#[test]
fn the_window_has_objects_on_the_plates_they_stand_on() {
    let dir = tempfile::tempdir().unwrap();
    // Plate 2 is a fifth of a bed beyond plate 1.
    let cubes: [&[[f64; 3]]; 4] = [
        &[[100.0, 100.0, 0.0]],
        &[[424.0, 100.0, 0.0]],
        &[[50.0, 50.0, 0.0]],
        &[[300.0, 100.0, 0.0]],
    ];
    let path = project(dir.path(), &cubes, &[&[(0, 0), (1, 0), (3, 0)], &[]]);
    let bed = Bed::of([0.5, 1.0, 270.5, 271.0]);
    let plates = |model: &Model| -> Vec<Option<usize>> {
        (model.objects().iter())
            .map(|object| model.plate_of(object.copies()[0].id()))
            .collect()
    };
    let mut model = Model::open_in_window(&path).unwrap();
    assert_eq!(plates(&model), [Some(0), Some(1), Some(0), Some(0)]);
    assert_eq!(model.strays(Some(&bed), 1), ["cube 4"]);
    assert_eq!(model.strays(Some(&bed), 2), [""; 0]);
    let stray = model.objects()[3].copies()[0].id();
    assert!(model.stands_off(Some(&bed), stray) && !model.overhangs(Some(&bed), stray));
    let (found, said) = walls(&model, 1, &u1(), "{}").unwrap();
    assert!(close(found, [50.0, 50.0, 110.0, 110.0]), "{found:?}");
    assert_eq!(said.len(), 1, "{said:?}");
    let (found, _) = walls(&model, 2, &u1(), "{}").unwrap();
    assert!(close(found, [100.0, 100.0, 110.0, 110.0]), "{found:?}");
    // Standing where it stood, on no plate.
    let stood = model.in_scene(Some(&bed), stray).unwrap().1;
    model.take_off_strays(Some(&bed));
    assert_eq!(plates(&model), [Some(0), Some(1), Some(0), None]);
    assert_eq!(model.in_scene(Some(&bed), stray).unwrap().1, stood);
    // The command line goes by the file's lists.
    let model = Model::open(&path).unwrap();
    assert_eq!(plates(&model), [Some(0), Some(0), None, Some(0)]);
}
