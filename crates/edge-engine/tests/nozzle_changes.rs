//! Single settings of one nozzle's process changed in the project
//! (`nozzle_process_edits`), sliced whole on a Snapmaker U1 whose nozzles
//! are all of one size.

use std::path::{Path, PathBuf};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Chosen, Model, NozzleEdits, Overrides, Unwatched};
use edge_mesh::{Mesh, primitives::cuboid};

fn reference(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(path)
}

/// Two blocks side by side in filaments 1 and 2, which are on tools 1 and
/// 2: parts of one object.
fn two_blocks(dir: &Path) -> Model {
    let soup = (0..2).flat_map(|at| {
        let x = 120.0 + 20.0 * at as f32;
        cuboid([x, 120.0, 0.0], [x + 12.0, 132.0, 2.0])
    });
    let path = dir.join("blocks.stl");
    let mesh = Mesh::from_triangle_soup(soup);
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.split_to_parts(None, object).unwrap();
    let parts = model.objects()[0].shape().part_ids().to_vec();
    for (filament, part) in parts.iter().enumerate() {
        model
            .set_part_filament(None, object, &[*part], Some(filament + 1))
            .unwrap();
    }
    model
}

fn u1() -> Chosen {
    let vendor = Vendor::open(&reference("resources/profiles"), "Snapmaker").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let filament = preset(Kind::Filament, "Generic PLA @U1 0.4 nozzle");
    Chosen {
        machine: Some(preset(Kind::Machine, "Snapmaker U1 (0.4 nozzle)")),
        process: Some(preset(
            Kind::Process,
            "0.20mm Standard @Snapmaker U1 (0.4 nozzle)",
        )),
        filaments: vec![filament.clone(), filament],
    }
}

/// The G-code with `plate` set for the plate and `entries` for single
/// nozzles, and what is said of them.
fn slice(model: &Model, plate: &str, entries: &[&str]) -> (String, Vec<String>) {
    let entries: Vec<String> = entries.iter().map(|entry| (*entry).to_owned()).collect();
    let overrides = Overrides {
        settings: Settings::from_json(plate).unwrap(),
        nozzle_edits: NozzleEdits::read(&entries),
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).unwrap(), &u1(), &overrides).unwrap();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    let notes = (sliced.remarks.iter().chain(sliced.notes()))
        .filter(|note| note.contains("nozzle_process"))
        .cloned()
        .collect();
    let gcode = sliced.gcode("2001-01-01 at 00:00:00").unwrap();
    (String::from_utf8(gcode.text).unwrap(), notes)
}

/// What the printer does: everything but the comments.
fn moves(gcode: &str) -> Vec<&str> {
    gcode
        .lines()
        .filter(|line| !line.starts_with(';'))
        .collect()
}

const WALLS: &str = "wall_loops = 4\nouter_wall_speed = 60,60\nouter_wall_line_width = 0.5";

/// Tool 2's own walls on a plate as it is, and tool 1 kept as it was on a
/// plate with those walls, are one print.
#[test]
fn one_nozzles_own_settings_are_printed_from_it_alone() {
    let dir = tempfile::tempdir().unwrap();
    let model = two_blocks(dir.path());
    // The brim, skirt and tower would go by the plate's own.
    let plain = r#""brim_type": "no_brim", "skirt_loops": "0", "enable_prime_tower": "0""#;
    let process = u1().process.unwrap().1;
    let text = |key: &str| process.texts(key).unwrap().join(",");
    let back = format!(
        "T1\nwall_loops = {}\nouter_wall_speed = {}\nouter_wall_line_width = {}",
        text("wall_loops"),
        text("outer_wall_speed"),
        text("outer_wall_line_width")
    );
    let (second, notes) = slice(&model, &format!("{{{plain}}}"), &[&format!("T2\n{WALLS}")]);
    assert_eq!(notes, Vec::<String>::new());
    let (first, _) = slice(
        &model,
        &format!(
            r#"{{{plain}, "wall_loops": "4", "outer_wall_speed": ["60", "60"],
                "outer_wall_line_width": "0.5"}}"#
        ),
        &[&back],
    );
    let (none, _) = slice(&model, &format!("{{{plain}}}"), &[]);
    assert_eq!(moves(&second), moves(&first));
    assert_ne!(moves(&second), moves(&none));
    // The file says them, as the reference's does, and only where there are
    // any.
    let said = r#"; nozzle_process_edits = "T2\nouter_wall_line_width = 0.5\nouter_wall_speed = 60,60\nwall_loops = 4""#;
    assert!(second.lines().any(|line| line == said));
    assert!(!none.contains("nozzle_process_edits"));

    let same = rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .unwrap()
        .install(|| slice(&model, &format!("{{{plain}}}"), &[&format!("T2\n{WALLS}")]).0);
    assert_eq!(second, same);
}

/// Changes that say what the plate says already change nothing.
#[test]
fn changes_to_what_the_plate_has_change_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let model = two_blocks(dir.path());
    let process = u1().process.unwrap().1;
    let walls = process.texts("wall_loops").unwrap().join(",");
    let (same, _) = slice(&model, "{}", &[&format!("T2\nwall_loops = {walls}")]);
    let (none, _) = slice(&model, "{}", &[]);
    assert_eq!(moves(&same), moves(&none));
}
