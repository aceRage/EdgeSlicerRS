//! What a list of projects shows of a file, read without its models: its
//! printer, its plates, its filaments, and the pictures its plates are
//! shown by. A few small entries of the package are unpacked, so a project
//! of any size is read in a few milliseconds.

use std::{
    cell::Cell,
    io::{BufReader, ErrorKind, Read, Seek, SeekFrom},
    path::Path,
    rc::Rc,
};

use edge_config::Settings;
use quick_xml::{Reader, events::Event};

use crate::{
    Error,
    kept::{Picture, header_into},
    package::Package,
    xml::attributes,
};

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

/// What a library says of a file: whose it is and what it is called, read
/// without its settings or its models (Utils/LibraryIndex.cpp `read_3mf`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Label {
    pub title: String,
    pub designer: String,
    pub license: String,
    /// Each plate's name, empty where it has none.
    pub plates: Vec<String>,
    /// Whether it holds G-code.
    pub sliced: bool,
    /// Whether it has a picture to be shown by (`cover_of`).
    pub cover: bool,
}

/// A file whose own faults are told from those of what it holds: a disk
/// that stops answering is no broken project.
struct Watched<R> {
    file: R,
    fault: Rc<Cell<Option<ErrorKind>>>,
}

impl<R> Watched<R> {
    fn note<T>(&self, result: std::io::Result<T>) -> std::io::Result<T> {
        if let Err(error) = &result
            // Asked for a place before the file's beginning: what it says
            // of itself is wrong.
            && !matches!(error.kind(), ErrorKind::InvalidInput | ErrorKind::Interrupted)
        {
            self.fault.set(Some(error.kind()));
        }
        result
    }
}

impl<R: Read> Read for Watched<R> {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        let read = self.file.read(into);
        self.note(read)
    }
}

impl<R: Seek> Seek for Watched<R> {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let at = self.file.seek(to);
        self.note(at)
    }
}

/// Reads the label of the 3MF at `path`. `Error::Io` only where the disk
/// failed: then it is worth asking again.
pub fn label(path: &Path) -> Result<Label, Error> {
    let mut label = label_of(std::fs::File::open(path)?)?;
    label.sliced |= (path.file_name())
        .is_some_and(|name| (name.to_string_lossy().to_ascii_lowercase()).ends_with(".gcode.3mf"));
    Ok(label)
}

/// Reads the label of the 3MF `reader` reads.
pub fn label_of<R: Read + Seek>(reader: R) -> Result<Label, Error> {
    let fault = Rc::new(Cell::new(None));
    let watched = Watched {
        file: reader,
        fault: fault.clone(),
    };
    let label = Package::open(BufReader::new(watched)).map(|mut package| read_label(&mut package));
    match fault.get() {
        Some(kind) => Err(Error::Io(kind.into())),
        None => label,
    }
}

fn read_label<R: Read + Seek>(package: &mut Package<R>) -> Label {
    const MOST_PLATES: u32 = 1000;
    let names = package.names();
    let mut out = Label::default();
    let mut pictures: Vec<u32> = (names.iter())
        .filter_map(|name| Picture::of(name))
        .filter_map(|(picture, plate)| (picture == Picture::Plate).then_some(plate))
        .collect();
    pictures.sort_unstable();
    out.sliced = names.iter().any(|name| {
        (name.strip_prefix("Metadata/plate_"))
            .and_then(|rest| rest.strip_suffix(".gcode"))
            .is_some_and(|number| {
                !number.is_empty() && number.bytes().all(|digit| digit.is_ascii_digit())
            })
    });
    out.cover = cover(package, &names, &pictures).is_some();

    let mut said = Glance::default();
    if let Some(text) = text(package, "Metadata/model_settings.config") {
        let _ = say_plates(&text, &mut said);
    }
    let numbers = pictures
        .iter()
        .chain(said.plates.iter().map(|(plate, _)| plate));
    let plates = numbers.filter(|plate| **plate <= MOST_PLATES).max();
    out.plates = vec![String::new(); plates.map_or(0, |plates| *plates as usize)];
    for (plate, name) in said.plates {
        let at = (plate as usize).checked_sub(1);
        if let Some(kept) = at.and_then(|at| out.plates.get_mut(at)) {
            name.trim().clone_into(kept);
        }
    }

    let mut header = Vec::new();
    let _ = header_into(&head(package), "3D/3dmodel.model", &mut header);
    let first = |wanted: &str| {
        (header.iter().find(|(name, _)| name == wanted)).map_or("", |(_, value)| value.as_str())
    };
    let single = one_level(
        first("Application"),
        header
            .iter()
            .any(|(name, _)| name == "edgeslicer_metadata_escape"),
    );
    let value = |wanted: &str| {
        let text = first(wanted);
        let text = if single { text.to_owned() } else { inner(text) };
        text.trim().to_owned()
    };
    out.title = value("Title");
    out.designer = value("Designer");
    out.license = value("License");
    out
}

/// The model's text up to its resources. The whole can be hundreds of
/// megabytes, so it is unpacked only so far.
fn head<R: Read + Seek>(package: &mut Package<R>) -> String {
    const MOST_HEAD: usize = 256 << 10;
    const STEP: u64 = 8 << 10;
    const END: &[u8] = b"<resources";
    let mut bytes = Vec::new();
    let _ = package.stream("3D/3dmodel.model", |from| {
        loop {
            let old = bytes.len();
            from.take(STEP).read_to_end(&mut bytes)?;
            let seen = &bytes[old.saturating_sub(END.len())..];
            if bytes.len() == old
                || bytes.len() >= MOST_HEAD
                || seen.windows(END.len()).any(|at| at == END)
            {
                return Ok(());
            }
        }
    });
    let whole = match std::str::from_utf8(&bytes) {
        Ok(_) => bytes.len(),
        Err(fault) => fault.valid_up_to(),
    };
    bytes.truncate(whole);
    let text = String::from_utf8(bytes).unwrap_or_default();
    text.trim_start_matches('\u{feff}').to_owned()
}

/// Whether the header's texts carry one level of entities, as EdgeSlicer
/// 2.4.0.0 to 2.4.9.8 wrote them, not two as Bambu Studio, MakerWorld and
/// every other version do (bbs_3mf.cpp `bbs_3mf_metadata_single_level`).
fn one_level(application: &str, marked: bool) -> bool {
    let version = application.strip_prefix("EdgeSlicer-");
    let Some(version) = version.filter(|_| !marked) else {
        return false;
    };
    let mut parts = version.split('.').map(|part| {
        let digits = part.len() - part.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        part[..digits].parse::<u32>().ok()
    });
    match (parts.next().flatten(), parts.next().flatten()) {
        (Some(major), Some(minor)) => (major, minor) >= (2, 4),
        _ => false,
    }
}

/// Takes the second level of entities off (`bbs_3mf_metadata_inner_unescape`).
fn inner(text: &str) -> String {
    const ENTITIES: [(&str, char); 6] = [
        ("&lt;", '<'),
        ("&gt;", '>'),
        ("&amp;", '&'),
        ("&quot;", '"'),
        ("&apos;", '\''),
        ("&#39;", '\''),
    ];
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let known = ENTITIES.iter().find(|(entity, _)| rest.starts_with(entity));
        let (length, letter) = known.map_or((1, '&'), |(entity, letter)| (entity.len(), *letter));
        out.push(letter);
        rest = &rest[length..];
    }
    out.push_str(rest);
    out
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

/// Where other programs keep a file's picture (LibraryIndex.cpp `read_3mf`).
const USUAL: [&str; 3] = [
    "Metadata/thumbnail.png",
    "Auxiliaries/.thumbnails/thumbnail_3mf.png",
    "Auxiliaries/.thumbnails/thumbnail_middle.png",
];

/// The picture the package names as its own (`_rels/.rels`, as the system's
/// file manager reads it), else the first plate's that has one, else one of
/// the usual places.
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
            let picture = [".png", ".jpg", ".jpeg"]
                .iter()
                .any(|end| target.to_ascii_lowercase().ends_with(end));
            if read.is_ok()
                && picture
                && kind.ends_with("/metadata/thumbnail")
                && names.contains(&target)
            {
                named = Some(target);
                break;
            }
        }
    }
    named
        .or_else(|| plates.first().map(|plate| Picture::Plate.file(*plate)))
        .or_else(|| {
            USUAL
                .iter()
                .find(|usual| names.iter().any(|name| name == *usual))
                .map(|usual| (*usual).to_owned())
        })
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
    const MODEL: &str = r#"<?xml version="1.0"?><model unit="millimeter">
        <metadata name="Application">APP</metadata>
        <metadata name="Title"> Cog &amp;amp; Co &amp;lt;3 </metadata>
        <metadata name="Designer">Ada</metadata><metadata name="License">BY-NC</metadata>
        <resources><object id="1"/></resources>"#;

    #[test]
    fn a_label_says_whose_a_file_is_and_what_it_holds() {
        let model = MODEL.replace("APP", "BambuStudio-02.00.00.00");
        let mut label = label_of(package(&[
            ("3D/3dmodel.model", model.as_bytes()),
            ("Metadata/model_settings.config", PLATES),
            ("Metadata/plate_3.png", b"\x89PNG3"),
            ("Metadata/plate_1.gcode", b"G28"),
        ]))
        .unwrap();
        assert_eq!(label.title, "Cog & Co <3");
        assert_eq!((&*label.designer, &*label.license), ("Ada", "BY-NC"));
        // A plate that only its picture tells of counts.
        assert_eq!(label.plates, ["A & B", "", ""]);
        assert!(label.sliced && label.cover);

        // One level of entities, where EdgeSlicer wrote one.
        let model = MODEL.replace("APP", "EdgeSlicer-2.4.9.3");
        label = label_of(package(&[("3D/3dmodel.model", model.as_bytes())])).unwrap();
        assert_eq!(label.title, "Cog &amp; Co &lt;3");
        assert!(!label.sliced && !label.cover && label.plates.is_empty());
        assert!(one_level("EdgeSlicer-2.4", false) && one_level("EdgeSlicer-3.0.1", false));
        for application in ["EdgeSlicer-2.3.9", "EdgeSlicer-x", "OrcaSlicer-2.4.0", ""] {
            assert!(!one_level(application, false), "{application}");
        }
        assert!(!one_level("EdgeSlicer-2.5.0", true));
    }

    #[test]
    fn a_label_is_read_from_the_models_beginning_alone() {
        // What comes after the resources begin is never looked at, and a
        // header that is cut short or broken still says what came before.
        let mut model = MODEL.replace("APP", "x").into_bytes();
        model.extend(vec![0xff; 4 << 20]);
        let label = label_of(package(&[("3D/3dmodel.model", &model)])).unwrap();
        assert_eq!(label.designer, "Ada");
        let cut = "<model><metadata name=\"Title\">T</metadata><metadata name=\"Des";
        let label = label_of(package(&[("3D/3dmodel.model", cut.as_bytes())])).unwrap();
        assert_eq!(label.title, "T");
    }

    /// A file whose disk stops answering after `left` bytes.
    struct Dying {
        file: Cursor<Vec<u8>>,
        left: usize,
    }

    impl Read for Dying {
        fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
            let read = self.file.read(into)?;
            self.left = (self.left.checked_sub(read)).ok_or(ErrorKind::TimedOut)?;
            Ok(read)
        }
    }

    impl Seek for Dying {
        fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
            self.file.seek(to)
        }
    }

    #[test]
    fn a_disk_that_fails_is_told_from_a_broken_file() {
        let model = MODEL.as_bytes();
        let file = package(&[
            ("3D/3dmodel.model", model),
            ("Metadata/model_settings.config", PLATES),
        ]);
        let length = file.get_ref().len();
        for left in [0, length / 2, length] {
            let dying = Dying {
                file: file.clone(),
                left,
            };
            assert!(matches!(label_of(dying), Err(Error::Io(_))), "{left}");
        }
        let broken = label_of(Cursor::new(b"PK\x05\x06 no package".to_vec()));
        assert!(matches!(broken, Err(Error::Archive(_))));
    }

    #[test]
    fn a_picture_in_one_of_the_usual_places_is_a_cover() {
        let file = package(&[("Metadata/thumbnail.png", b"\x89PNG")]);
        let cover = glance_of(file).unwrap().cover;
        assert_eq!(cover.as_deref(), Some("Metadata/thumbnail.png"));
    }
}
