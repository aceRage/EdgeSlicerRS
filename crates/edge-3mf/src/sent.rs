//! The objects of a sliced file (`.gcode.3mf`), read back from the file as
//! it goes to a printer: each plate's by the number the printer skips it by
//! (`identify_id`), its name, and the outline it leaves on the bed
//! (GUI/SkipObjects.cpp `load_job`). The file has no meshes, so the outline
//! is the hull of what the G-code extrudes between an object's labels.

use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Read, Seek},
    path::Path,
};

use edge_geom::{Point2, convex_hull, unscaled};
use quick_xml::{Reader, events::Event};

use crate::{
    Error,
    kept::SLICE_INFO,
    package::Package,
    xml::{attributes, malformed},
};

/// A plate of a sliced file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SentPlate {
    /// From 1.
    pub plate: u32,
    /// Its G-code says where each object starts and stops.
    pub labelled: bool,
    /// How many layers its G-code says it has, as the printer will.
    pub layers: Option<u32>,
    pub objects: Vec<SentObject>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SentObject {
    pub number: u32,
    pub name: String,
    /// In millimetres on the bed; empty when nothing of it was found.
    pub outline: Vec<[f64; 2]>,
}

/// What a sliced file says of its objects.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SentFile {
    /// The bed's lowest and highest corner.
    pub bed: Option<[[f64; 2]; 2]>,
    pub plates: Vec<SentPlate>,
}

/// Reads the sliced file at `path`.
pub fn sent_file(path: &Path) -> Result<SentFile, Error> {
    let mut package = Package::open(BufReader::new(std::fs::File::open(path)?))?;
    let info = (package.read(SLICE_INFO)?).ok_or_else(|| Error::Missing(SLICE_INFO.into()))?;
    let mut plates = plates(&info)?;
    for plate in plates.iter_mut().filter(|plate| plate.labelled) {
        let part = format!("Metadata/plate_{}.gcode", plate.plate);
        let mut outlines = outlines(&mut package, &part, &mut plate.layers)?;
        for object in &mut plate.objects {
            object.outline = outlines.remove(&object.number).unwrap_or_default();
        }
    }
    let settings = package.read("Metadata/project_settings.config")?;
    Ok(SentFile {
        bed: settings.as_deref().and_then(bed),
        plates,
    })
}

/// `parse_slice_info`.
fn plates(text: &str) -> Result<Vec<SentPlate>, Error> {
    let mut reader = Reader::from_str(text);
    let mut out: Vec<SentPlate> = Vec::new();
    loop {
        let event = (reader.read_event()).map_err(|e| malformed(SLICE_INFO, e.to_string()))?;
        let element = match &event {
            Event::Eof => return Ok(out),
            Event::Start(element) | Event::Empty(element) => element,
            _ => continue,
        };
        let name = element.local_name();
        if name.as_ref() == "plate" {
            out.push(SentPlate::default());
            continue;
        }
        let Some(plate) = out.last_mut() else {
            continue;
        };
        let (mut key, mut value) = (String::new(), String::new());
        let mut object = SentObject::default();
        attributes(element, SLICE_INFO, |attribute, text| {
            match attribute {
                "key" => text.clone_into(&mut key),
                "value" => text.clone_into(&mut value),
                "name" => text.clone_into(&mut object.name),
                "identify_id" => object.number = text.trim().parse().unwrap_or(0),
                _ => {}
            }
            Ok(())
        })?;
        match (name.as_ref(), key.as_str()) {
            ("metadata", "index") => plate.plate = value.trim().parse().unwrap_or(0),
            ("metadata", "label_object_enabled") => plate.labelled = value == "true",
            ("object", _) if object.number > 0 => plate.objects.push(object),
            _ => {}
        }
    }
}

/// `bed_from_project_settings`.
fn bed(settings: &str) -> Option<[[f64; 2]; 2]> {
    let settings: serde_json::Value = serde_json::from_str(settings).ok()?;
    let corners: Vec<[f64; 2]> = (settings["printable_area"].as_array()?.iter())
        .filter_map(|corner| {
            let (x, y) = corner.as_str()?.split_once('x')?;
            Some([x.trim().parse().ok()?, y.trim().parse().ok()?])
        })
        .collect();
    let first = *corners.first()?;
    let (low, high) = corners.iter().fold((first, first), |(low, high), c| {
        (
            [low[0].min(c[0]), low[1].min(c[1])],
            [high[0].max(c[0]), high[1].max(c[1])],
        )
    });
    (high[0] > low[0] && high[1] > low[1]).then_some([low, high])
}

fn outlines<R: Read + Seek>(
    package: &mut Package<R>,
    part: &str,
    layers: &mut Option<u32>,
) -> Result<BTreeMap<u32, Vec<[f64; 2]>>, Error> {
    let mut reading = Outlines::default();
    let mut line = Vec::new();
    package.stream(part, |entry| {
        let mut entry = BufReader::with_capacity(64 * 1024, entry);
        loop {
            line.clear();
            if entry.read_until(b'\n', &mut line)? == 0 {
                return Ok(());
            }
            reading.line(&String::from_utf8_lossy(&line));
        }
    })?;
    *layers = reading.layers;
    Ok(reading.done())
}

/// Points of one object kept before they are made a hull of.
const KEPT: usize = 4096;
/// Corners an outline is told with: it is looked at, on a phone.
const CORNERS: usize = 48;

/// What each object leaves on the bed, from the G-code line by line
/// (`Footprints`).
struct Outlines {
    is_xy_relative: bool,
    is_e_absolute: bool,
    at: [f64; 2],
    e: f64,
    object: Option<u32>,
    layers: Option<u32>,
    points: BTreeMap<u32, Vec<Point2>>,
}

impl Default for Outlines {
    fn default() -> Self {
        Self {
            is_xy_relative: false,
            is_e_absolute: true,
            at: [0.0; 2],
            e: 0.0,
            object: None,
            layers: None,
            points: BTreeMap::new(),
        }
    }
}

/// The number after a letter at the start of a word.
fn words(line: &str) -> impl Iterator<Item = (u8, f64)> + '_ {
    line.split_ascii_whitespace().skip(1).filter_map(|word| {
        let letter = word.bytes().next().filter(u8::is_ascii_alphabetic)?;
        let number: f64 = word[1..].parse().ok()?;
        (number.is_finite()).then_some((letter.to_ascii_uppercase(), number))
    })
}

impl Outlines {
    fn line(&mut self, line: &str) {
        let line = line.trim();
        if let Some(comment) = line.strip_prefix("; ") {
            if let Some(number) = comment.strip_prefix("start printing object, unique label id:") {
                self.object = number.trim().parse().ok();
            } else if comment.starts_with("stop printing object, unique label id:") {
                self.object = None;
            } else if let Some(count) = comment.strip_prefix("total layer number:") {
                self.layers = self.layers.or_else(|| count.trim().parse().ok());
            }
            return;
        }
        let line = line.split(';').next().unwrap_or_default();
        match line.split_ascii_whitespace().next().unwrap_or_default() {
            "G0" | "G1" => self.travel(line, None),
            "G2" => self.travel(line, Some(true)),
            "G3" => self.travel(line, Some(false)),
            "G90" => self.is_xy_relative = false,
            "G91" => self.is_xy_relative = true,
            "M82" => self.is_e_absolute = true,
            "M83" => self.is_e_absolute = false,
            "G92" => {
                for (letter, value) in words(line) {
                    match letter {
                        b'X' => self.at[0] = value,
                        b'Y' => self.at[1] = value,
                        b'E' => self.e = value,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    fn put(&mut self, object: u32, [x, y]: [f64; 2]) {
        let points = self.points.entry(object).or_default();
        points.push(Point2::from_mm(x, y));
        if points.len() >= KEPT {
            *points = convex_hull(points.drain(..)).points;
        }
    }

    /// A move; `arc`: clockwise or not.
    fn travel(&mut self, line: &str, arc: Option<bool>) {
        let from = self.at;
        let (mut to, mut extruded, mut centre) = (from, 0.0, from);
        for (letter, value) in words(line) {
            let along = |from: f64| {
                if self.is_xy_relative {
                    from + value
                } else {
                    value
                }
            };
            match letter {
                b'X' => to[0] = along(from[0]),
                b'Y' => to[1] = along(from[1]),
                b'I' => centre[0] = from[0] + value,
                b'J' => centre[1] = from[1] + value,
                b'E' if self.is_e_absolute => {
                    extruded = value - self.e;
                    self.e = value;
                }
                b'E' => extruded = value,
                _ => {}
            }
        }
        self.at = to;
        let round = arc.filter(|_| centre != from);
        let Some(object) = (self.object).filter(|_| extruded > 0.0) else {
            return;
        };
        if to == from && round.is_none() {
            return;
        }
        self.put(object, from);
        if let Some(is_clockwise) = round {
            let radius = (from[0] - centre[0]).hypot(from[1] - centre[1]);
            let angle = |point: [f64; 2]| (point[1] - centre[1]).atan2(point[0] - centre[0]);
            let turn = std::f64::consts::TAU;
            let way = if is_clockwise { -1.0 } else { 1.0 };
            let mut sweep = (way * (angle(to) - angle(from))).rem_euclid(turn);
            if sweep < 1e-9 {
                sweep = turn;
            }
            for step in 1..32 {
                let a = angle(from) + way * sweep * f64::from(step) / 32.0;
                self.put(
                    object,
                    [centre[0] + radius * a.cos(), centre[1] + radius * a.sin()],
                );
            }
        }
        self.put(object, to);
    }

    fn done(self) -> BTreeMap<u32, Vec<[f64; 2]>> {
        let round = |units| (unscaled(units) * 100.0).round() / 100.0;
        (self.points.into_iter())
            .map(|(object, points)| {
                let hull = convex_hull(points).points;
                let every = hull.len().div_ceil(CORNERS).max(1);
                let corners = hull.iter().step_by(every);
                (object, corners.map(|p| [round(p.x), round(p.y)]).collect())
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    const INFO: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<config>
  <header><header_item key="X" value="1"/></header>
  <plate>
    <metadata key="index" value="2"/>
    <metadata key="label_object_enabled" value="true"/>
    <object identify_id="41" name="Cube &amp; co.stl" skipped="false" />
    <object identify_id="57" name="Ring" skipped="false" />
    <filament id="1" type="PLA"/>
  </plate>
</config>"#;

    const GCODE: &str = "; total layer number: 12\nM83\nG1 X500 Y500 E5\n\
        ; start printing object, unique label id: 41\nM624 AQ==\n\
        G1 X10 Y10 F6000\nG1 X30 Y10 E1 ; wall\nG1 X30 Y25 E1\nG1 X10 Y25 E.5\nG1 X200 Y200\nG1 E-1\n\
        ; stop printing object, unique label id: 41\nM625\nG1 X90 Y90 E1\n\
        ; start printing object, unique label id: 57\nG1 X110 Y100\nG3 X110 Y100 I-10 J0 E3\n\
        ; stop printing object, unique label id: 57\nG1 X0 Y0 E1\n";

    fn file(entries: &[(&str, &str)]) -> tempfile::NamedTempFile {
        let file = tempfile::NamedTempFile::new().unwrap();
        let mut zip = zip::ZipWriter::new(file.reopen().unwrap());
        for (name, text) in entries {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        file
    }

    #[test]
    fn the_objects_of_a_sliced_file_are_read_with_what_they_leave_on_the_bed() {
        let settings = r#"{ "printable_area": ["0x0", "256x0", "256x250", "0x250"] }"#;
        let file = file(&[
            (SLICE_INFO, INFO),
            ("Metadata/plate_2.gcode", GCODE),
            ("Metadata/project_settings.config", settings),
        ]);
        let sent = sent_file(file.path()).unwrap();
        assert_eq!(sent.bed, Some([[0.0, 0.0], [256.0, 250.0]]));
        let [plate] = &sent.plates[..] else {
            panic!("{sent:?}")
        };
        assert_eq!(
            (plate.plate, plate.labelled, plate.layers),
            (2, true, Some(12))
        );
        let [cube, ring] = &plate.objects[..] else {
            panic!("{plate:?}")
        };
        assert_eq!((cube.number, cube.name.as_str()), (41, "Cube & co.stl"));
        let mut corners = cube.outline.clone();
        corners.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert_eq!(
            corners,
            [[10.0, 10.0], [10.0, 25.0], [30.0, 10.0], [30.0, 25.0]]
        );
        // A whole circle about (100, 100).
        assert!(ring.outline.len() > 20 && ring.outline.len() <= CORNERS);
        for [x, y] in &ring.outline {
            assert!(((x - 100.0).hypot(y - 100.0) - 10.0).abs() < 0.02);
        }
    }

    #[test]
    fn a_file_that_is_none_is_an_error() {
        let none = file(&[("a.txt", "")]);
        assert!(matches!(sent_file(none.path()), Err(Error::Missing(_))));
        let half = file(&[(SLICE_INFO, INFO)]);
        assert!(sent_file(half.path()).is_err());
    }
}
