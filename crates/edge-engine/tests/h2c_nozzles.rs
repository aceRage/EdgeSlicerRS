//! What a plate sliced for the Bambu Lab H2C (two extruders, the right one
//! with a nozzle rack) says of the nozzle each filament prints from: asked
//! of the slice, and in the sliced file (test_h2c_rack_group_id.cpp).

use std::path::{Path, PathBuf};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{
    Chosen, Model, Overrides, Unwatched,
    sliced_file::{PlateSlice, PrintedNozzle, filament_order, sliced_plate},
};
use edge_mesh::{Mesh, primitives::cuboid};

fn profiles() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/EdgeSlicer/resources/profiles")
}

/// Two blocks side by side in filaments 1 and 2, or both in 2, on `printer`.
fn sliced(printer: &str, first: usize, settings: &str) -> (edge_engine::Sliced, Vec<u8>) {
    let vendor = Vendor::open(&profiles(), "BBL").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let filament = preset(Kind::Filament, &format!("Bambu PLA Basic @BBL {printer}"));
    let chosen = Chosen {
        machine: Some(preset(
            Kind::Machine,
            &format!("Bambu Lab {printer} 0.4 nozzle"),
        )),
        process: Some(preset(
            Kind::Process,
            &format!("0.20mm Standard @BBL {printer}"),
        )),
        filaments: vec![filament.clone(), filament],
    };
    let dir = tempfile::tempdir().unwrap();
    let soup = [140.0, 170.0]
        .into_iter()
        .flat_map(|left| cuboid([left, 140.0, 0.0], [left + 12.0, 152.0, 1.0]));
    let path = dir.path().join("blocks.stl");
    std::fs::write(
        &path,
        edge_mesh::stl::to_binary(&Mesh::from_triangle_soup(soup)),
    )
    .unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.split_to_parts(None, object).unwrap();
    let parts = model.objects()[0].shape().part_ids().to_vec();
    for (part, filament) in parts.iter().zip([first, 2]) {
        model
            .set_part_filament(None, object, &[*part], Some(filament))
            .unwrap();
    }
    let overrides = Overrides {
        settings: Settings::from_json(settings).unwrap(),
        // Nozzles of two sizes each print with a process of their own.
        profiles: Some(profiles()),
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).unwrap(), &chosen, &overrides).unwrap();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    let gcode = sliced.gcode("2001-01-01 at 00:00:00").unwrap().text;
    (sliced, gcode)
}

fn nozzle(filament: usize, extruder: usize, group: u32, place: usize, size: f64) -> PrintedNozzle {
    PrintedNozzle {
        filament,
        extruder,
        group,
        place,
        diameter: size,
        kind: "Standard",
    }
}

/// Filament 1 on the left and filament 2 set to the rack's sixth slot, a 0.6
/// mm nozzle.
#[test]
fn an_h2c_names_the_racks_own_nozzle() {
    let (sliced, gcode) = sliced(
        "H2C",
        1,
        r#"{ "filament_map_mode": "Manual", "filament_map": ["1", "2"],
             "extruder_rack_nozzle_override": ["", "0.4,0.4,0.4,0.4,0.8,0.6"],
             "filament_rack_nozzle_slot": ["0", "6"] }"#,
    );
    assert_eq!(
        sliced.printed_nozzles(),
        [nozzle(0, 0, 0, 1, 0.4), nozzle(1, 1, 6, 6, 0.6)]
    );
    let order = filament_order(&gcode);
    assert!(order.contains(&1) && order.contains(&2), "{order:?}");
    let plate = sliced_plate(
        &PlateSlice {
            plate: 1,
            sliced: &sliced,
            gcode: &gcode,
            seconds: 1.0,
            first_layer_seconds: 1.0,
            printer_model_id: None,
        },
        &[],
    );
    let info = &plate.info;
    let groups: Vec<(u32, f64)> = (info.filaments.iter())
        .map(|f| (f.group_id, f.nozzle_diameter))
        .collect();
    assert_eq!(groups, [(0, 0.4), (6, 0.6)]);
    let nozzles: Vec<(u32, u32, f64)> = (info.nozzles.iter())
        .map(|n| (n.id, n.extruder_id, n.diameter))
        .collect();
    assert_eq!(nozzles, [(0, 1, 0.4), (6, 2, 0.6)]);
    assert_eq!(info.nozzle_diameters, "0.4,0.6");
    assert_eq!(info.sequence, order);
    let on: Vec<u32> = (order.iter())
        .map(|f| if *f == 2 { 6 } else { 0 })
        .collect();
    assert_eq!(info.nozzle_sequence, on);
}

/// One filament on the right: the file names it and its nozzle; a printer
/// without a rack answers nothing here and its file is as it was.
#[test]
fn one_filament_has_an_order_on_a_rack_only() {
    let manual = r#"{ "filament_map_mode": "Manual", "filament_map": ["2", "2"] }"#;
    for (printer, racked) in [("H2C", true), ("H2D", false)] {
        let (sliced, gcode) = sliced(printer, 2, manual);
        let plate = sliced_plate(
            &PlateSlice {
                plate: 1,
                sliced: &sliced,
                gcode: &gcode,
                seconds: 1.0,
                first_layer_seconds: 1.0,
                printer_model_id: None,
            },
            &[],
        );
        assert_eq!(filament_order(&gcode), [2], "{printer}");
        let printed = sliced.printed_nozzles();
        if racked {
            assert_eq!(printed, [nozzle(1, 1, 1, 1, 0.4)]);
            assert_eq!(plate.info.sequence, [2]);
            assert_eq!(plate.info.nozzle_sequence, [1]);
            assert_eq!(plate.info.nozzles.len(), 1);
        } else {
            assert_eq!(printed, []);
            assert!(plate.info.sequence.is_empty() && plate.info.nozzle_sequence.is_empty());
        }
        assert_eq!(plate.info.filaments[0].group_id, 1);
    }
}
