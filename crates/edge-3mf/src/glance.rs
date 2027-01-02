//! What a list of projects shows of a file, read without its models: its
//! printer, its plates, its filaments, and the pictures its plates are
//! shown by. A few small entries of the package are unpacked, so a project
//! of any size is read in a few milliseconds.

use std::{
    io::{BufReader, Read, Seek},
    path::Path,
};

use edge_config::Settings;
use quick_xml::{Reader, events::Event};

use crate::{Error, kept::Picture, package::Package, xml::attributes};

/// The longest entries looked into, and the largest picture shown: what is
/// longer is no project's, and a list is no place to unpack it.
const MOST_SETTINGS: u64 = 64 << 20;
const MOST_PICTURE: u64 = 16 << 20;

/// What a project file says of itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Glance {
    /// The printer's model, else its preset's name.
    pub printer: Option<String>,
    /// Its nozzles' diameters as the settings write them, each once.
    pub nozzles: Vec<String>,
    /// Its process preset's name.
    pub process: Option<String>,
    /// How many objects there are, where the file lists them.
    pub objects: usize,
    /// Each plate's number and name.
    pub plates: Vec<(u32, String)>,
    /// Each filament's colour and type, as the settings write them.
    pub filaments: Vec<(String, String)>,
    /// The plates that have a picture, in order.
    pub pictures: Vec<u32>,
    /// The picture the file is shown by: an entry's name.
    pub cover: Option<String>,
}

/// Looks at the project at `path`.
pub fn glance(path: &Path) -> Result<Glance, Error> {
    glance_of(BufReader::new(std::fs::File::open(path)?))
}

/// Looks at the project `reader` reads.
pub fn glance_of<R: Read + Seek>(reader: R) -> Result<Glance, Error> {
    let mut package = Package::open(reader)?;
    let mut out = Glance::default();
    let names = package.names();
    if let Some(text) = text(&mut package, "Metadata/project_settings.config")
        && let Ok(settings) = Settings::from_json(&text)
    {
        say_settings(&settings, &mut out);
    }
    if let Some(text) = text(&mut package, "Metadata/model_settings.config") {
        // What was read before a fault in it still holds.
        let _ = say_plates(&text, &mut out);
    }
    out.pictures = (names.iter())
        .filter_map(|name| Picture::of(name))
        .filter_map(|(picture, plate)| (picture == Picture::Plate).then_some(plate))
        .collect();
    out.pictures.sort_unstable();
    out.cover = cover(&mut package, &names, &out.pictures);
    Ok(out)
}

/// The picture of plate `plate` of the project at `path`, else the one it
/// is shown by: a PNG or a JPEG, none when it has none.
pub fn cover_of(path: &Path, plate: Option<u32>) -> Result<Option<Vec<u8>>, Error> {
    let mut package = Package::open(BufReader::new(std::fs::File::open(path)?))?;
    let names = package.names();
    let name = match plate {
        Some(plate) => Some(Picture::Plate.file(plate)),
        None => {
            let mut plates: Vec<u32> = (names.iter())
                .filter_map(|name| Picture::of(name))
                .filter_map(|(picture, plate)| (picture == Picture::Plate).then_some(plate))
                .collect();
            plates.sort_unstable();
            cover(&mut package, &names, &plates)
        }
    };
    let Some(name) = name else { return Ok(None) };
    let picture = bounded(&mut package, &name, MOST_PICTURE);
    Ok(picture.filter(|bytes| bytes.starts_with(b"\x89PNG") || bytes.starts_with(&[0xff, 0xd8])))
}

/// An entry of at most `most` bytes.
fn bounded<R: Read + Seek>(package: &mut Package<R>, name: &str, most: u64) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    package
        .stream(name, |from| from.take(most + 1).read_to_end(&mut bytes))
        .ok()?;
    (bytes.len() as u64 <= most).then_some(bytes)
}

fn text<R: Read + Seek>(package: &mut Package<R>, name: &str) -> Option<String> {
    String::from_utf8(bounded(package, name, MOST_SETTINGS)?).ok()
}

/// The picture the package names as its own (`_rels/.rels`, as the system's
/// file manager reads it), else the first plate's that has one.
fn cover<R: Read + Seek>(
    package: &mut Package<R>,
    names: &[String],
    plates: &[u32],
) -> Option<String> {
    let mut named = None;
    if let Some(rels) = text(package, "_rels/.rels") {
        let mut reader = Reader::from_str(&rels);
        while let Ok(event) = reader.read_event() {
            let element = match event {
                Event::Eof => break,
                Event::Start(element) | Event::Empty(element) => element,
                _ => continue,
            };
            let (mut target, mut kind) = (String::new(), String::new());
            let read = attributes(&element, "_rels/.rels", |key, value| {
                match key {
                    "Target" => target = value.trim_start_matches('/').to_owned(),
                    "Type" => kind = value.to_owned(),
                    _ => {}
                }
                Ok(())
            });
            if read.is_ok() && kind.ends_with("/metadata/thumbnail") && names.contains(&target) {
                named = Some(target);
                break;
            }
        }
    }
    named.or_else(|| plates.first().map(|plate| Picture::Plate.file(*plate)))
}

fn say_settings(settings: &Settings, out: &mut Glance) {
    let filled = |key: &str| {
        (settings.text(key))
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    };
    out.printer = filled("printer_model").or_else(|| filled("printer_settings_id"));
    out.process = filled("print_settings_id");
    for nozzle in settings.texts("nozzle_diameter").unwrap_or_default() {
        if !out.nozzles.contains(nozzle) {
            out.nozzles.push(nozzle.clone());
        }
    }
    let types = settings.texts("filament_type").unwrap_or_default();
    out.filaments = (settings.texts("filament_colour").unwrap_or_default().iter())
        .enumerate()
        .map(|(at, colour)| (colour.clone(), types.get(at).cloned().unwrap_or_default()))
        .collect();
}

/// The plates and the number of objects (`model_settings.config`).
fn say_plates(text: &str, out: &mut Glance) -> Result<(), Error> {
    const PART: &str = "Metadata/model_settings.config";
    let mut reader = Reader::from_str(text);
    let mut plate: Option<(u32, String)> = None;
    let mut depth = 0;
    loop {
        let event =
            (reader.read_event()).map_err(|e| crate::xml::malformed(PART, e.to_string()))?;
        let (element, opens) = match event {
            Event::Eof => return Ok(()),
            Event::End(element) => {
                depth -= 1;
                if element.local_name().as_ref() == "plate"
                    && let Some(done) = plate.take()
                {
                    out.plates.push(done);
                }
                continue;
            }
            Event::Start(element) => (element, true),
            Event::Empty(element) => (element, false),
            _ => continue,
        };
        // Under the file's one root; a plate's own facts one further down.
        match (depth, element.local_name().as_ref()) {
            (1, "object") => out.objects += 1,
            (1, "plate") => plate = Some((out.plates.len() as u32 + 1, String::new())),
            (2, "metadata") => {
                let (mut key, mut value) = (String::new(), String::new());
                attributes(&element, PART, |name, text| {
                    match name {
                        "key" => key = text.to_owned(),
                        "value" => value = text.to_owned(),
                        _ => {}
                    }
                    Ok(())
                })?;
                if let Some((number, name)) = &mut plate {
                    match key.as_str() {
                        "plater_id" => *number = value.parse().unwrap_or(*number),
                        "plater_name" => *name = value,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        depth += i32::from(opens);
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};

    use super::*;

    fn package(entries: &[(&str, &[u8])]) -> Cursor<Vec<u8>> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in entries {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap()
    }

    const SETTINGS: &[u8] =
        br##"{ "printer_model": "Snapmaker U1", "print_settings_id": "0.20 Standard",
        "nozzle_diameter": ["0.4", "0.4", "0.6"],
        "filament_colour": ["#FF0000", "#00FF00"], "filament_type": ["PLA"] }"##;
    const PLATES: &[u8] = br#"<?xml version="1.0"?><config>
        <object id="2"><metadata key="name" value="a"/><part id="1"/></object>
        <object id="4"/>
        <plate><metadata key="plater_id" value="1"/><metadata key="plater_name" value="A &amp; B"/>
          <model_instance><metadata key="object_id" value="2"/></model_instance></plate>
        <plate><metadata key="plater_id" value="2"/></plate></config>"#;

    #[test]
    fn a_projects_facts_are_read_without_its_models() {
        let file = package(&[
            ("Metadata/project_settings.config", SETTINGS),
            ("Metadata/model_settings.config", PLATES),
            ("Metadata/plate_2.png", b"\x89PNG2"),
            ("Metadata/plate_2_small.png", b"\x89PNGs"),
        ]);
        let glance = glance_of(file).unwrap();
        assert_eq!(glance.printer.as_deref(), Some("Snapmaker U1"));
        assert_eq!(glance.process.as_deref(), Some("0.20 Standard"));
        assert_eq!(glance.nozzles, ["0.4", "0.6"]);
        assert_eq!(glance.objects, 2);
        assert_eq!(glance.plates, [(1, "A & B".into()), (2, String::new())]);
        assert_eq!(
            glance.filaments,
            [
                ("#FF0000".into(), "PLA".into()),
                ("#00FF00".into(), String::new())
            ]
        );
        assert_eq!(glance.pictures, [2]);
        // With none named, the first plate's that has one.
        assert_eq!(glance.cover.as_deref(), Some("Metadata/plate_2.png"));
    }

    #[test]
    fn the_picture_a_package_names_is_its_cover_while_it_is_there() {
        let rels = br#"<Relationships><Relationship Target="/Auxiliaries/cover.png" Id="rel-2"
            Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/thumbnail"/></Relationships>"#;
        let all: &[(&str, &[u8])] = &[
            ("_rels/.rels", rels),
            ("Metadata/plate_1.png", b"\x89PNG1"),
            ("Auxiliaries/cover.png", b"\x89PNGc"),
        ];
        let cover = |file| glance_of(file).unwrap().cover.unwrap();
        assert_eq!(cover(package(all)), "Auxiliaries/cover.png");
        assert_eq!(cover(package(&all[..2])), "Metadata/plate_1.png");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.3mf");
        std::fs::write(&path, package(all).into_inner()).unwrap();
        assert_eq!(cover_of(&path, None).unwrap().unwrap(), b"\x89PNGc");
        assert_eq!(cover_of(&path, Some(1)).unwrap().unwrap(), b"\x89PNG1");
        assert_eq!(cover_of(&path, Some(7)).unwrap(), None);
    }

    #[test]
    fn a_file_that_is_no_project_says_nothing_or_fails() {
        assert!(glance_of(Cursor::new(b"not a package".to_vec())).is_err());
        assert_eq!(glance_of(package(&[])).unwrap(), Glance::default());
        // Settings that can't be read take nothing else with them, and a
        // picture that is none is not shown.
        let broken: &[(&str, &[u8])] = &[
            ("Metadata/project_settings.config", b"{ broken"),
            ("Metadata/model_settings.config", PLATES),
            ("Metadata/plate_1.png", b"<html>"),
        ];
        let glance = glance_of(package(broken)).unwrap();
        assert_eq!((glance.printer, glance.plates.len()), (None, 2));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.3mf");
        std::fs::write(&path, package(broken).into_inner()).unwrap();
        assert_eq!(cover_of(&path, None).unwrap(), None);
    }
}
