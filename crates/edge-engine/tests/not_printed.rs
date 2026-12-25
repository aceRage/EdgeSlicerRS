//! What a project holds and nothing is printed of is said, by name: the
//! beams of a lattice, an extension the file requires and this engine does
//! not know, objects without triangles or without a thickness.

use std::io::Write as _;

/// A pyramid 10 mm across and high, its corner at the origin.
const PYRAMID: &str = r#"<vertices><vertex x="0" y="0" z="0"/><vertex x="10" y="0" z="0"/><vertex x="0" y="10" z="0"/><vertex x="0" y="0" z="10"/></vertices><triangles><triangle v1="0" v2="2" v3="1"/><triangle v1="0" v2="1" v3="3"/><triangle v1="1" v2="2" v3="3"/><triangle v1="2" v2="0" v3="3"/></triangles>"#;

/// The notes on opening a file with a pyramid beside one more object, of
/// `mesh`, put down with `transform`; `more` is said of the model.
fn notes(more: &str, mesh: &str, transform: &str) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    let model = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02"{more}><resources><object id="1" name="pyramid" type="model"><mesh>{PYRAMID}</mesh></object><object id="2" name="other" type="model"><mesh>{mesh}</mesh></object></resources><build><item objectid="1"/><item objectid="2" transform="{transform}"/></build></model>"#
    );
    let path = dir.path().join("file.3mf");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    zip.start_file("3D/3dmodel.model", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(model.as_bytes()).unwrap();
    zip.finish().unwrap();
    edge_engine::open(&path, None).unwrap().notes().to_vec()
}

const BESIDE: &str = "1 0 0 0 1 0 0 0 1 30 0 0";

#[test]
fn what_prints_has_nothing_said_of_it() {
    assert_eq!(notes("", PYRAMID, BESIDE), Vec::<String>::new());
    // Nor have the extensions that are read or change no shape.
    let known = r#" xmlns:p="http://schemas.microsoft.com/3dmanufacturing/production/2015/06" xmlns:m="http://schemas.microsoft.com/3dmanufacturing/material/2015/02" requiredextensions="p m""#;
    assert_eq!(notes(known, PYRAMID, BESIDE), Vec::<String>::new());
}

#[test]
fn a_flat_or_empty_object_is_named() {
    let flat = "other: it is flat, without any thickness, so nothing is printed of it.";
    assert_eq!(notes("", PYRAMID, "1 0 0 0 1 0 0 0 0 30 0 0"), [flat]);
    let sheet = r#"<vertices><vertex x="0" y="0" z="0"/><vertex x="10" y="0" z="0"/><vertex x="0" y="10" z="0"/></vertices><triangles><triangle v1="0" v2="1" v3="2"/></triangles>"#;
    assert_eq!(notes("", sheet, BESIDE), [flat]);
    assert_eq!(
        notes("", "<vertices/><triangles/>", BESIDE),
        ["other: it has no triangles, so nothing is printed of it."]
    );
}

#[test]
fn beams_and_unknown_extensions_are_named() {
    let beams = r#" xmlns:b="http://schemas.microsoft.com/3dmanufacturing/beamlattice/2017/02" requiredextensions="b""#;
    let lattice = format!(
        r#"{PYRAMID}<b:beamlattice minlength="0.1" radius="1"><b:beams><b:beam v1="0" v2="1"/><b:beam v1="1" v2="2"/></b:beams></b:beamlattice>"#
    );
    assert_eq!(
        notes(beams, &lattice, BESIDE),
        [
            "other: the beams of its lattice (2) are not read and not printed. Have the \
          program that wrote the file save them as triangles."
        ]
    );
    let slices = r#" xmlns:s="http://schemas.microsoft.com/3dmanufacturing/slice/2015/07" requiredextensions="s""#;
    assert_eq!(
        notes(slices, PYRAMID, BESIDE),
        [
            "The file asks for an extension of 3MF that is not read here \
          (http://schemas.microsoft.com/3dmanufacturing/slice/2015/07). What it describes with it \
          may be missing."
        ]
    );
}
