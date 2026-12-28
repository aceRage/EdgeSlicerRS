//! What a plate sliced for a Bambu Lab printer whose filaments are grouped
//! onto nozzles (the H2C, with two extruders and a nozzle rack; the H3C and
//! P3C with a rack; the H2D and X2D with two extruders; the P2S and H2S with
//! one nozzle of several kinds) says of the nozzle each filament prints from:
//! asked of the slice, and in the sliced file (test_h2c_rack_group_id.cpp).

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
    let toolheads = printer == "U1";
    let vendor = match toolheads {
        true => "Snapmaker",
        false => "BBL",
    };
    let vendor = Vendor::open(&profiles(), vendor).unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let model = printer.replace("X1C", "X1 Carbon");
    let names = match toolheads {
        true => [
            "Snapmaker U1 (0.4 nozzle)".to_owned(),
            "0.20mm Standard @Snapmaker U1 (0.4 nozzle)".to_owned(),
            "Generic PLA @U1 0.4 nozzle".to_owned(),
        ],
        false => [
            format!("Bambu Lab {model} 0.4 nozzle"),
            format!("0.20mm Standard @BBL {printer}"),
            format!("Bambu PLA Basic @BBL {printer}"),
        ],
    };
    let filament = preset(Kind::Filament, &names[2]);
    let chosen = Chosen {
        machine: Some(preset(Kind::Machine, &names[0])),
        process: Some(preset(Kind::Process, &names[1])),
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

/// What the sliced file has of the nozzles: each filament's number, nozzle,
/// size and kind; the `<nozzle>` lines; the filaments' extruders.
type Named = (
    Vec<(u32, u32, f64, String)>,
    Vec<(u32, u32, f64, String)>,
    Vec<u32>,
);

fn file(sliced: &edge_engine::Sliced, gcode: &[u8]) -> (Named, Vec<u32>, Vec<u32>) {
    let plate = sliced_plate(
        &PlateSlice {
            plate: 1,
            sliced,
            gcode,
            seconds: 1.0,
            first_layer_seconds: 1.0,
            printer_model_id: None,
        },
        &[],
    );
    let info = plate.info;
    let filaments = (info.filaments.into_iter())
        .map(|f| (f.id, f.group_id, f.nozzle_diameter, f.volume_type))
        .collect();
    let nozzles = (info.nozzles.into_iter())
        .map(|n| (n.id, n.extruder_id, n.diameter, n.volume_type))
        .collect();
    (
        (filaments, nozzles, info.filament_maps),
        info.sequence,
        info.nozzle_sequence,
    )
}

fn four(number: u32, at: u32, kind: &str) -> (u32, u32, f64, String) {
    (number, at, 0.4, kind.to_owned())
}

/// One filament on the right: the file names it and its nozzle, with a rack
/// or without; on an X1C, which has one nozzle of one kind, no nozzle, and
/// the filament alone, for not being the project's first.
#[test]
fn one_filament_has_an_order_where_nozzles_are_grouped() {
    let manual = r#"{ "filament_map_mode": "Manual", "filament_map": ["2", "2"] }"#;
    for printer in ["H2C", "H2D"] {
        let (sliced, gcode) = sliced(printer, 2, manual);
        assert_eq!(filament_order(&gcode), [2], "{printer}");
        assert_eq!(sliced.printed_nozzles(), [nozzle(1, 1, 1, 1, 0.4)]);
        let named = (
            vec![four(2, 1, "Standard")],
            vec![four(1, 2, "Standard")],
            vec![2, 2],
        );
        assert_eq!(file(&sliced, &gcode), (named, vec![2], vec![1]));
    }
}

/// A nozzle of each kind on an H2D and an X2D, as the reference's file has
/// them.
#[test]
fn two_extruders_name_their_nozzles_and_kinds() {
    for printer in ["H2D", "X2D"] {
        let (sliced, gcode) = sliced(
            printer,
            1,
            r#"{ "filament_map_mode": "Manual", "filament_map": ["1", "2"],
                 "nozzle_volume_type": ["High Flow", "Standard"] }"#,
        );
        let ((filaments, nozzles, maps), order, on) = file(&sliced, &gcode);
        assert_eq!(filaments, [four(1, 0, "High Flow"), four(2, 1, "Standard")]);
        assert_eq!(nozzles, [four(0, 1, "High Flow"), four(1, 2, "Standard")]);
        assert_eq!(maps, [1, 2]);
        assert!(order.contains(&2), "{order:?}");
        let expected: Vec<u32> = order.iter().map(|filament| filament - 1).collect();
        assert_eq!(on, expected, "{printer}");
    }
}

/// On an automatic map the file has the extruders the slice settled on, as
/// its G-code has, and not the project's.
#[test]
fn an_automatic_map_is_the_slices_own() {
    let (sliced, gcode) = sliced("H2D", 1, "{}");
    let ((filaments, _, maps), ..) = file(&sliced, &gcode);
    let text = String::from_utf8(gcode).unwrap();
    let told = (text.lines())
        .find_map(|line| line.strip_prefix("; filament_map = "))
        .unwrap();
    let maps: Vec<String> = maps.iter().map(u32::to_string).collect();
    assert_eq!(maps.join(","), told);
    assert_ne!(told, "1,1");
    for (id, group, ..) in filaments {
        assert_eq!(maps[id as usize - 1], (group + 1).to_string());
    }
}

/// The places of an H3C's and a P3C's rack, on their one extruder: the
/// fifth, a High Flow nozzle, and the second.
#[test]
fn a_rack_on_one_extruder_names_its_places() {
    for printer in ["H3C", "P3C"] {
        let (sliced, gcode) = sliced(
            printer,
            1,
            r#"{ "filament_map_mode": "Manual", "filament_map": ["1", "1"],
                 "extruder_rack_nozzle_override": ["0.4,0.4,0.4,0.4,0.4:high_flow,0.4:high_flow"],
                 "filament_rack_nozzle_slot": ["5", "2"] }"#,
        );
        let ((filaments, nozzles, maps), order, on) = file(&sliced, &gcode);
        assert_eq!(filaments, [four(1, 4, "High Flow"), four(2, 1, "Standard")]);
        assert_eq!(nozzles, [four(1, 1, "Standard"), four(4, 1, "High Flow")]);
        assert_eq!(maps, [1, 1]);
        let expected: Vec<u32> = (order.iter())
            .map(|filament| if *filament == 1 { 4 } else { 1 })
            .collect();
        assert_eq!(on, expected, "{printer}");
        assert!(order.windows(2).all(|two| two[0] != two[1]), "{order:?}");
    }
}

/// A P2S has one nozzle, which its file names by its kind; an X1C's file
/// lists none, but its filaments have the kind set.
#[test]
fn one_nozzle_is_named_by_its_kind() {
    let high = r#"{ "nozzle_volume_type": ["High Flow"] }"#;
    let (p2s, gcode) = sliced("P2S", 2, high);
    let filaments = vec![four(2, 0, "High Flow")];
    let named = (filaments.clone(), vec![four(0, 1, "High Flow")], vec![1, 1]);
    assert_eq!(file(&p2s, &gcode), (named, vec![2], vec![0]));
    let (x1c, gcode) = sliced("X1C", 2, high);
    assert_eq!(x1c.printed_nozzles(), []);
    let named = (filaments, Vec::new(), vec![1, 1]);
    assert_eq!(file(&x1c, &gcode), (named, vec![2], Vec::new()));
}

/// On toolheads alike each filament has the kind of its own toolhead, as the
/// `<nozzle>` lines have it (the reference gives them all the first's).
#[test]
fn toolheads_alike_have_kinds_of_their_own() {
    let (sliced, gcode) = sliced(
        "U1",
        1,
        r#"{ "nozzle_volume_type": ["Standard", "High Flow", "Standard", "Standard"] }"#,
    );
    assert_eq!(sliced.printed_nozzles(), []);
    let ((filaments, nozzles, _), ..) = file(&sliced, &gcode);
    assert_eq!(filaments, [four(1, 0, "Standard"), four(2, 1, "High Flow")]);
    assert_eq!(nozzles, [four(0, 1, "Standard"), four(1, 2, "High Flow")]);
}
