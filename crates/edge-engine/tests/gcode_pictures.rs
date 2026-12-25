//! The preview pictures every shipped machine asks for, and a file's
//! moves and time with them in it.

use std::{collections::BTreeMap, path::Path};

use edge_config::{Kind, Vendor};
use edge_engine::{
    Chosen, Drawing, Overrides, PictureFormat, PictureWanted, Unwatched, pictures_wanted,
    with_pictures,
};

#[test]
fn every_shipped_machine_asks_for_pictures_that_can_be_written() {
    let dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/EdgeSlicer/resources/profiles");
    let mut asked: BTreeMap<String, usize> = BTreeMap::new();
    let mut of = BTreeMap::new();
    for name in Vendor::list(&dir).unwrap() {
        let vendor = Vendor::open(&dir, &name).unwrap();
        for machine in vendor.names(Kind::Machine) {
            let settings = vendor.resolve(Kind::Machine, machine).unwrap();
            let wanted =
                pictures_wanted(&settings).unwrap_or_else(|error| panic!("{machine}: {error}"));
            for picture in &wanted {
                *asked.entry(format!("{:?}", picture.format)).or_default() += 1;
            }
            of.insert(machine.to_owned(), wanted);
        }
    }
    let formats: Vec<&str> = asked.keys().map(String::as_str).collect();
    assert_eq!(formats, ["ColPic", "Jpg", "Png", "Qoi"], "{asked:?}");
    let sizes = |machine: &str| -> Vec<_> {
        of[machine]
            .iter()
            .map(|one| (one.format, one.width, one.height))
            .collect()
    };
    let png = PictureFormat::Png;
    for nozzle in ["0.2", "0.4", "0.6", "0.8"] {
        assert_eq!(
            sizes(&format!("Snapmaker U1 ({nozzle} nozzle)")),
            [(png, 48, 48), (png, 300, 300)]
        );
        assert_eq!(
            sizes(&format!("Elegoo Centauri Carbon {nozzle} nozzle")),
            [(png, 144, 144)]
        );
    }
}

#[test]
fn pictures_change_no_move_and_no_time() {
    let block = edge_mesh::primitives::cuboid([0.0; 3], [15.0, 12.0, 2.0]);
    let mesh = edge_mesh::Mesh::from_triangle_soup(block);
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("block.stl");
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let loaded = edge_engine::open(&path, None).unwrap().place().unwrap();
    let job = edge_engine::prepare(loaded, &Chosen::default(), &Overrides::default()).unwrap();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    let text = sliced.gcode("").unwrap().text;

    let wanted: Vec<PictureWanted> = ["PNG", "JPG", "QOI", "COLPIC", "BTT_TFT"]
        .iter()
        .flat_map(|format| {
            let mut settings = edge_config::Settings::default();
            settings.insert(
                "thumbnails",
                edge_config::Value::One(format!("60x50/{format}")),
            );
            pictures_wanted(&settings).unwrap()
        })
        .collect();
    let rgba: Vec<u8> = (0..60 * 50u32)
        .flat_map(|at| [(at * 7) as u8, (at / 9) as u8, at as u8, 255])
        .collect();
    let limits = edge_time::Limits::from_settings(&sliced.settings).unwrap();
    let time = |text: &[u8]| {
        let text = std::str::from_utf8(text).unwrap();
        edge_time::estimate(text, &limits, edge_time::Model::Reference).seconds
    };
    assert!(time(&text) > 10.0);
    let before = edge_engine::read_toolpath(&text);
    for wanted in wanted {
        let (with, notes) = with_pictures(&text, &[wanted], |one| {
            Some(Drawing {
                width: one.width,
                height: one.height,
                rgba: &rgba,
            })
        });
        assert!(notes.is_empty() && with.len() > text.len() + 1000);
        let after = edge_engine::read_toolpath(&with);
        // They stand before the print, whose layers begin that much further
        // down the file; the first is counted from the top, there being no
        // start G-code to leave out.
        let lines = |text: &[u8]| text.iter().filter(|byte| **byte == b'\n').count() as u32;
        let further = lines(&with) - lines(&text);
        let layers: Vec<_> = (before.layers.iter())
            .map(|layer| edge_engine::ToolpathLayer {
                line: match layer.line {
                    1 => 1,
                    line => line + further,
                },
                ..*layer
            })
            .collect();
        assert!(after.moves == before.moves && after.layers == layers);
        assert_eq!(time(&with), time(&text), "{wanted:?}");
    }
}
