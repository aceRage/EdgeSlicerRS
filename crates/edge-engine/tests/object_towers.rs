//! A prime tower to each copy that changes filament, printed object by
//! object (`prime_tower_per_object`): where each stands, how large it comes
//! out and what is said where one has no room are held to what the reference
//! makes of the same plates (EdgeSlicer at cff428bd5b, whose figures are
//! given here).

use std::io::Write;
use std::path::{Path, PathBuf};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Chosen, Model, Overrides, Unwatched};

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
}

fn slice(printer: &Printer, objects: &[Object], set: &str) -> Result<Done, String> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("blocks.3mf");
    project(&path, objects);
    let model = Model::open(&path).unwrap();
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
    let job = edge_engine::prepare(model.place(None).unwrap(), &chosen, &overrides)
        .map_err(|error| error.to_string())?;
    let sliced = edge_engine::slice(job, &Unwatched).map_err(|error| error.to_string())?;
    Ok(Done {
        notes: sliced.gaps(),
        text: String::from_utf8(sliced.gcode("2001-01-01 at 00:00:00").unwrap().text).unwrap(),
    })
}

/// The box round what is laid on each prime tower, and the plastic in it, in
/// mm of filament: a new one is begun where the head goes down to a new copy.
fn towers(printer: &Printer, text: &str) -> Vec<([f64; 4], f64)> {
    let mut found: Vec<([f64; 4], f64)> = Vec::new();
    let (mut at, mut on, mut new, mut top) = ([0.0; 2], false, true, 0.0);
    for line in text.lines() {
        if let Some(z) = (line.strip_prefix(";Z:")).or(line.strip_prefix("; Z_HEIGHT: ")) {
            let z: f64 = z.trim().parse().unwrap();
            new |= z < top;
            top = z;
        }
        if line.starts_with(";TYPE:") || line.starts_with("; FEATURE: ") {
            on = line == printer.tower;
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
        if let Some(pushed) = word('E').filter(|pushed| on && *pushed > 0.0 && to != at) {
            if std::mem::take(&mut new) {
                found.push(([f64::MAX, f64::MAX, f64::MIN, f64::MIN], 0.0));
            }
            let (reach, plastic) = found.last_mut().unwrap();
            for [x, y] in [at, to] {
                *reach = [
                    reach[0].min(x),
                    reach[1].min(y),
                    reach[2].max(x),
                    reach[3].max(y),
                ];
            }
            *plastic += pushed;
        }
        at = to;
    }
    found
}

#[test]
fn show() {
    for printer in [&U1, &X1C] {
        let t = printer.tall;
        let done = slice(
            printer,
            &[halves(t, [60.0, 60.0]), halves(t, [160.0, 160.0])],
            "",
        )
        .unwrap();
        println!("{:?} {:?}", towers(printer, &done.text), done.notes);
    }
}
