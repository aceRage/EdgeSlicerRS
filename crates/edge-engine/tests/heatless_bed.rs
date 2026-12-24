//! A filament with no temperature on the plate in use (Print.cpp
//! `validate`): refused on a Bambu Lab printer, said on another.

use std::path::{Path, PathBuf};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Chosen, Model, Overrides, Sliced, Unwatched};
use edge_mesh::{Mesh, primitives::cuboid};

/// A small block sliced with these presets and settings over them.
fn sliced(presets: [&str; 4], more: &str) -> Result<Sliced, String> {
    let profiles: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join("resources/profiles");
    let [vendor, machine, process, filament] = presets;
    let vendor = Vendor::open(&profiles, vendor).unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let chosen = Chosen {
        machine: Some(preset(Kind::Machine, machine)),
        process: Some(preset(Kind::Process, process)),
        filaments: vec![preset(Kind::Filament, filament)],
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("block.stl");
    let mesh = Mesh::from_triangle_soup(cuboid([100.0, 100.0, 0.0], [110.0, 110.0, 1.0]));
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let model = Model::open(&path).unwrap();
    let overrides = Overrides {
        settings: Settings::from_json(more).unwrap(),
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).unwrap(), &chosen, &overrides).unwrap();
    edge_engine::slice(job, &Unwatched).map_err(|failure| failure.to_string())
}

/// What is said of the plate, `filament` being the preset's name.
fn said(filament: &str) -> String {
    format!(
        "Plate 1: Textured PEI Plate does not support filament 1 ({filament}): its textured_plate_temp is 0."
    )
}

#[test]
fn a_bambu_printer_refuses_a_filament_its_plate_has_no_heat_for() {
    let x1c = [
        "BBL",
        "Bambu Lab X1 Carbon 0.4 nozzle",
        "0.20mm Standard @BBL X1C",
        "Bambu PLA Basic @BBL X1C",
    ];
    let none = r#"{"curr_bed_type": "Textured PEI Plate", "textured_plate_temp": ["0"]}"#;
    assert_eq!(
        sliced(x1c, none).err().unwrap(),
        format!(
            "{}\nChoose another bed type, or another filament.",
            said("Bambu PLA Basic @BBL X1C")
        )
    );
    // The plate in use alone counts.
    let other = r#"{"curr_bed_type": "Textured PEI Plate", "cool_plate_temp": ["0"]}"#;
    assert!(sliced(x1c, other).is_ok());
}

#[test]
fn another_printer_slices_it_and_says_so() {
    let u1 = [
        "Snapmaker",
        "Snapmaker U1 (0.4 nozzle)",
        "0.20mm Standard @Snapmaker U1 (0.4 nozzle)",
        "Generic PLA @U1 0.4 nozzle",
    ];
    let remark = said("Generic PLA @U1 0.4 nozzle");
    for (several, said) in [("1", true), ("0", false)] {
        let more = format!(
            r#"{{"curr_bed_type": "Textured PEI Plate", "textured_plate_temp": ["0"],
                "support_multi_bed_types": "{several}"}}"#
        );
        let sliced = sliced(u1, &more).unwrap();
        assert_eq!(sliced.remarks.contains(&remark), said);
    }
}
