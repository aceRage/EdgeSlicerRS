//! AMF files (ISO/ASTM 52915), plain or packed in a ZIP: the objects to be
//! printed, as the reference reads them (Format/AMF.cpp).
//!
//! Read besides, where the reference does not: units other than inches, the
//! rotations of files that keep to the standard (in degrees; those of the
//! Slic3r family are in radians), and what such a file says a volume is for
//! (`slic3r.volume_type`, `slic3r.modifier`), which the reference prints as
//! if it were a part.

use std::collections::{BTreeMap, HashMap};
use std::io::Read as _;
use std::path::Path;
use std::sync::Arc;

use edge_mesh::{Mesh, Transform};
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use crate::{Instance, Object, Part, PartKind};

/// Largest document read out of a ZIP.
const MOST_BYTES: u64 = 1 << 30;

#[derive(Debug, thiserror::Error)]
pub enum AmfError {
    #[error("cannot read AMF: {0}")]
    Io(#[from] std::io::Error),
    #[error("not an AMF file: {0}")]
    Not(String),
    #[error("the AMF file is malformed: {0}")]
    Malformed(String),
}

fn malformed(reason: impl ToString) -> AmfError {
    AmfError::Malformed(reason.to_string())
}

/// What an AMF file holds to be printed.
#[derive(Debug)]
pub struct Amf {
    /// An object for each place the file puts one at, and one where it was
    /// drawn for each that is put nowhere.
    pub objects: Vec<Object>,
    /// What was left out of it, in words for a person.
    pub notes: Vec<String>,
}

/// Reads an AMF file, or the first one in a ZIP.
pub fn load(path: &Path) -> Result<Amf, AmfError> {
    let bytes = std::fs::read(path)?;
    if !bytes.starts_with(b"PK") {
        return parse(&bytes);
    }
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&bytes))
        .map_err(|error| AmfError::Not(error.to_string()))?;
    let index = (0..archive.len())
        .find(|&index| {
            (archive.name_for_index(index).and_then(Result::ok))
                .is_some_and(|name| name.to_ascii_lowercase().ends_with(".amf"))
        })
        .ok_or_else(|| AmfError::Not("the ZIP holds no .amf".into()))?;
    let file = archive.by_index(index).map_err(malformed)?;
    let mut text = Vec::new();
    file.take(MOST_BYTES + 1).read_to_end(&mut text)?;
    if text.len() as u64 > MOST_BYTES {
        return Err(malformed(format!(
            "larger than {} MiB once decompressed",
            MOST_BYTES >> 20
        )));
    }
    parse(&text)
}

/// The elements that are read, each where it belongs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tag {
    Amf,
    Metadata,
    Object,
    Mesh,
    Vertices,
    Vertex,
    Coordinates,
    Axis(usize),
    Volume,
    Triangle,
    Corner(usize),
    Constellation,
    Instance,
    Placing(Placing),
    Other,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Placing {
    Offset(usize),
    Turn(usize),
    Scale(usize),
    Sized,
    Mirror(usize),
    Printable,
}

fn tag(within: Tag, name: &str) -> Tag {
    // The last letter of `deltax`, `ry`, `scalez`, `v2`: which it is.
    let which = |stem: &str| match name.strip_prefix(stem)? {
        "x" | "1" => Some(0),
        "y" | "2" => Some(1),
        "z" | "3" => Some(2),
        _ => None,
    };
    match (within, name) {
        (Tag::Amf | Tag::Object | Tag::Volume, "metadata") => Tag::Metadata,
        (Tag::Amf, "object") => Tag::Object,
        (Tag::Amf, "constellation") => Tag::Constellation,
        (Tag::Object, "mesh") => Tag::Mesh,
        (Tag::Mesh, "vertices") => Tag::Vertices,
        (Tag::Mesh, "volume") => Tag::Volume,
        (Tag::Vertices, "vertex") => Tag::Vertex,
        (Tag::Vertex, "coordinates") => Tag::Coordinates,
        (Tag::Coordinates, "x" | "y" | "z") => which("").map_or(Tag::Other, Tag::Axis),
        (Tag::Volume, "triangle") => Tag::Triangle,
        (Tag::Triangle, "v1" | "v2" | "v3") => which("v").map_or(Tag::Other, Tag::Corner),
        (Tag::Constellation, "instance") => Tag::Instance,
        (Tag::Instance, "scale") => Tag::Placing(Placing::Sized),
        (Tag::Instance, "printable") => Tag::Placing(Placing::Printable),
        (Tag::Instance, _) => (which("delta").map(Placing::Offset))
            .or_else(|| which("r").map(Placing::Turn))
            .or_else(|| which("scale").map(Placing::Scale))
            .or_else(|| which("mirror").map(Placing::Mirror))
            .map_or(Tag::Other, Tag::Placing),
        _ => Tag::Other,
    }
}

fn attribute(element: &BytesStart<'_>, wanted: &str) -> Result<Option<String>, AmfError> {
    for attribute in element.attributes().with_checks(false) {
        let attribute = attribute.map_err(malformed)?;
        if attribute.key.local_name().as_ref() == wanted {
            let value = quick_xml::escape::unescape(&attribute.value).map_err(malformed)?;
            return Ok(Some(value.into_owned()));
        }
    }
    Ok(None)
}

fn number(text: &str) -> Result<f64, AmfError> {
    (text.trim().parse().ok())
        .filter(|value: &f64| value.is_finite())
        .ok_or_else(|| malformed(format!("\"{}\" is not a number", text.trim())))
}

/// A volume as it is read, its triangles by the object's vertices.
#[derive(Default)]
struct Volume {
    name: Option<String>,
    kind: PartKind,
    filament: Option<usize>,
    triangles: Vec<[usize; 3]>,
}

#[derive(Default)]
struct Drawn {
    id: String,
    name: Option<String>,
    filament: Option<usize>,
    vertices: Vec<[f32; 3]>,
    volumes: Vec<Volume>,
}

/// Where a constellation puts an object.
struct Place {
    object: String,
    offset: [f64; 3],
    turn: [f64; 3],
    scale: [f64; 3],
    mirror: [f64; 3],
    printable: bool,
}

impl Place {
    /// Mirrored, sized, turned about x, y and z, then moved
    /// (`Geometry::Transformation`).
    fn transform(&self, unit: f64, radians: bool) -> Transform {
        let mut size = Transform::IDENTITY;
        for axis in 0..3 {
            size.rows[axis][axis] = self.scale[axis] * self.mirror[axis];
        }
        let [x, y, z] = self.turn.map(|turn| {
            let turn = if radians { turn } else { turn.to_radians() };
            turn.sin_cos()
        });
        let still = [0.0; 3];
        let about = |rows: [[f64; 3]; 3]| Transform {
            rows: [rows[0], rows[1], rows[2], still],
        };
        let ((sx, cx), (sy, cy), (sz, cz)) = (x, y, z);
        size.then(&about([[1.0, 0.0, 0.0], [0.0, cx, sx], [0.0, -sx, cx]]))
            .then(&about([[cy, 0.0, -sy], [0.0, 1.0, 0.0], [sy, 0.0, cy]]))
            .then(&about([[cz, sz, 0.0], [-sz, cz, 0.0], [0.0, 0.0, 1.0]]))
            .then(&Transform::translation(self.offset.map(|by| by * unit)))
    }
}

/// The document as it is read.
#[derive(Default)]
struct Document {
    unit: f64,
    /// Written by Slic3r or one of its offspring: rotations in radians.
    of_slic3r: bool,
    drawn: Vec<Drawn>,
    places: Vec<Place>,
    /// Where the vertices of the mesh being read begin.
    base: usize,
    at: [f64; 3],
    corners: [usize; 3],
    /// The `type` of the metadata being read.
    about: String,
    settings: bool,
    notes: Vec<String>,
}

/// Reads the text of an AMF file.
pub fn parse(bytes: &[u8]) -> Result<Amf, AmfError> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let text = String::from_utf8_lossy(bytes);
    let mut reader = Reader::from_str(&text);
    let mut document = Document::default();
    let mut path: Vec<Tag> = Vec::new();
    let mut said = String::new();
    loop {
        match reader.read_event().map_err(malformed)? {
            Event::Start(element) => {
                path.push(document.begin(path.last().copied(), &element)?);
                said.clear();
            }
            Event::Empty(element) => {
                let tag = document.begin(path.last().copied(), &element)?;
                document.end(tag, path.last().copied(), "")?;
            }
            Event::End(_) => {
                if let Some(tag) = path.pop() {
                    document.end(tag, path.last().copied(), &said)?;
                }
                said.clear();
            }
            Event::Text(text) => said.push_str(&text),
            Event::CData(text) => said.push_str(&text),
            Event::GeneralRef(name) => match name.resolve_char_ref().map_err(malformed)? {
                Some(character) => said.push(character),
                None => said.push_str(
                    quick_xml::escape::resolve_predefined_entity(&name).unwrap_or_default(),
                ),
            },
            Event::Eof if !path.is_empty() => return Err(malformed("it ends in the middle")),
            Event::Eof => break,
            _ => {}
        }
    }
    document.finished()
}

impl Document {
    fn begin(&mut self, within: Option<Tag>, element: &BytesStart<'_>) -> Result<Tag, AmfError> {
        let name = element.local_name();
        let Some(within) = within else {
            if name.as_ref() != "amf" {
                return Err(AmfError::Not("it does not start with <amf>".into()));
            }
            let unit = attribute(element, "unit")?.unwrap_or_default();
            self.unit = match unit.trim().to_ascii_lowercase().as_str() {
                "" | "millimeter" | "millimetre" | "mm" => 1.0,
                "inch" | "in" => 25.4,
                "feet" | "foot" | "ft" => 304.8,
                "meter" | "metre" | "m" => 1000.0,
                "micron" | "micrometer" | "micrometre" => 0.001,
                _ => {
                    self.notes.push(format!(
                        "Its unit \"{unit}\" is not known, so its numbers are taken as millimetres."
                    ));
                    1.0
                }
            };
            return Ok(Tag::Amf);
        };
        let tag = tag(within, name.as_ref());
        match tag {
            Tag::Metadata => self.about = attribute(element, "type")?.unwrap_or_default(),
            Tag::Object => self.drawn.push(Drawn {
                id: attribute(element, "id")?.ok_or_else(|| malformed("an object has no id"))?,
                ..Drawn::default()
            }),
            Tag::Mesh => self.base = self.object().vertices.len(),
            Tag::Vertex => self.at = [0.0; 3],
            Tag::Volume => self.object().volumes.push(Volume::default()),
            Tag::Triangle => self.corners = [usize::MAX; 3],
            Tag::Instance => self.places.push(Place {
                object: attribute(element, "objectid")?
                    .ok_or_else(|| malformed("an instance names no object"))?,
                offset: [0.0; 3],
                turn: [0.0; 3],
                scale: [1.0; 3],
                mirror: [1.0; 3],
                printable: true,
            }),
            _ => {}
        }
        Ok(tag)
    }

    /// The object being read; elements of one are only read inside one.
    fn object(&mut self) -> &mut Drawn {
        self.drawn.last_mut().expect("an object is being read")
    }

    fn volume(&mut self) -> &mut Volume {
        (self.object().volumes.last_mut()).expect("a volume is being read")
    }

    fn end(&mut self, tag: Tag, within: Option<Tag>, said: &str) -> Result<(), AmfError> {
        match tag {
            Tag::Axis(axis) => self.at[axis] = number(said)?,
            Tag::Vertex => {
                let at = self.at.map(|value| (value * self.unit) as f32);
                self.object().vertices.push(at);
            }
            Tag::Corner(which) => {
                self.corners[which] = (said.trim().parse::<usize>().ok())
                    .and_then(|corner| corner.checked_add(self.base))
                    .ok_or_else(|| malformed(format!("there is no vertex \"{}\"", said.trim())))?;
            }
            Tag::Triangle => {
                let corners = self.corners;
                self.volume().triangles.push(corners);
            }
            Tag::Metadata => self.told(within, said.trim()),
            Tag::Placing(what) => {
                let value = number(said)?;
                let Some(place) = self.places.last_mut() else {
                    return Ok(());
                };
                match what {
                    Placing::Offset(axis) => place.offset[axis] = value,
                    Placing::Turn(axis) => place.turn[axis] = value,
                    Placing::Scale(axis) => place.scale[axis] = value,
                    Placing::Sized => place.scale = [value; 3],
                    Placing::Mirror(axis) => place.mirror[axis] = value,
                    Placing::Printable => place.printable = value != 0.0,
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn told(&mut self, within: Option<Tag>, said: &str) {
        let about = std::mem::take(&mut self.about);
        if within == Some(Tag::Amf) {
            self.of_slic3r |= about.starts_with("slic3r")
                || (about == "cad" && (said.contains("lic3r") || said.contains("Slicer")));
            return;
        }
        let of_volume = within == Some(Tag::Volume);
        let own = about.strip_prefix("slic3r.");
        match own.unwrap_or(&about) {
            "name" if own.is_none() => {
                let name = Some(said.to_owned()).filter(|name| !name.is_empty());
                if of_volume {
                    self.volume().name = name;
                } else {
                    self.object().name = name;
                }
            }
            "extruder" if own.is_some() => {
                let filament = said.parse().ok().filter(|filament| *filament > 0);
                if of_volume {
                    self.volume().filament = filament;
                } else {
                    self.object().filament = filament;
                }
            }
            "modifier" if own.is_some() && of_volume => {
                if said == "1" {
                    self.volume().kind = PartKind::Modifier;
                }
            }
            "volume_type" if own.is_some() && of_volume => {
                self.volume().kind = match said {
                    "NegativeVolume" => PartKind::Negative,
                    "ParameterModifier" => PartKind::Modifier,
                    "SupportEnforcer" => PartKind::SupportEnforcer,
                    "SupportBlocker" => PartKind::SupportBlocker,
                    _ => PartKind::Normal,
                };
            }
            // Where it came from and how it lay there: nothing to print by.
            key if own.is_some() && !key.starts_with("source_") && key != "matrix" => {
                self.settings = true;
            }
            _ => {}
        }
    }

    fn finished(mut self) -> Result<Amf, AmfError> {
        let mut placed: HashMap<&str, Vec<&Place>> = HashMap::new();
        for place in &self.places {
            placed.entry(&place.object).or_default().push(place);
        }
        let mut objects = Vec::new();
        for drawn in &self.drawn {
            let name = drawn.name.clone();
            let called = name.as_deref().unwrap_or("An object");
            let mut parts = Vec::new();
            for volume in &drawn.volumes {
                if let Some(mesh) = mesh(&drawn.vertices, &volume.triangles)? {
                    parts.push(Part {
                        name: volume.name.clone(),
                        kind: volume.kind,
                        filament: volume.filament.or(drawn.filament).unwrap_or(1),
                        own_filament: volume.filament,
                        mesh: Arc::new(mesh),
                        paint: None,
                        seam: None,
                        transform: Transform::IDENTITY,
                        decoration: false,
                        text: None,
                        svg: None,
                        kept: None,
                    });
                } else if drawn.volumes.len() > 1 {
                    self.notes.push(format!(
                        "{called}: a part of it has no triangles, so it is left out."
                    ));
                }
            }
            if parts.is_empty() {
                self.notes.push(format!(
                    "{called}: it has no triangles, so nothing is printed of it."
                ));
                placed.remove(drawn.id.as_str());
                continue;
            }
            let places = match placed.remove(drawn.id.as_str()) {
                None => vec![(Transform::IDENTITY, true)],
                Some(places) => (places.into_iter())
                    .map(|place| (place.transform(self.unit, self.of_slic3r), place.printable))
                    .collect(),
            };
            for (transform, printable) in places {
                objects.push(Object {
                    id: objects.len() as u32 + 1,
                    name: name.clone(),
                    filament: drawn.filament,
                    parts: parts.clone(),
                    instances: vec![Instance {
                        transform,
                        printable,
                    }],
                    kept: None,
                });
            }
        }
        let missing: BTreeMap<&str, ()> = placed.keys().map(|id| (*id, ())).collect();
        for id in missing.keys() {
            self.notes.push(format!(
                "It places an object \"{id}\" that is not in it, which is left out."
            ));
        }
        if objects.is_empty() {
            return Err(AmfError::Not("there is no object in it".into()));
        }
        if self.settings {
            self.notes.push(
                "The print settings kept with its objects are not taken over, only the filaments."
                    .into(),
            );
        }
        Ok(Amf {
            objects,
            notes: self.notes,
        })
    }
}

/// A volume's own mesh: the vertices it uses, in the object's order, its
/// triangles turned to face outwards when all of them face inwards.
fn mesh(vertices: &[[f32; 3]], triangles: &[[usize; 3]]) -> Result<Option<Mesh>, AmfError> {
    if triangles.is_empty() {
        return Ok(None);
    }
    if triangles
        .as_flattened()
        .iter()
        .any(|&at| at >= vertices.len())
    {
        return Err(malformed("a triangle has a corner that is not in its mesh"));
    }
    if u32::try_from(vertices.len()).is_err() {
        return Err(malformed("it has too many vertices"));
    }
    let mut mesh = Mesh {
        vertices: vertices.to_vec(),
        triangles: (triangles.iter())
            .map(|corners| corners.map(|corner| corner as u32))
            .collect(),
    };
    mesh.drop_unused_vertices();
    if mesh.signed_volume() < 0.0 {
        for corners in &mut mesh.triangles {
            corners.swap(1, 2);
        }
    }
    Ok(Some(mesh))
}

#[cfg(test)]
mod tests;
