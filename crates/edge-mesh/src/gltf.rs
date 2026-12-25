//! glTF 2.0 reading, `.glb` and `.gltf`, as the reference reads it for
//! "Import" (libslic3r/Format/GLTF.cpp `load_gltf`): every triangle the
//! file's scene draws, where its nodes put it, turned from Y up to Z up;
//! each primitive a part of its own with the colour of its material or of
//! its corners, and the picture its material is covered with.
//!
//! Corners at one place are one vertex, since the format splits them at
//! every seam of its pictures and normals. Points and lines are left out.
//! Nothing outside the file's own folder is read, and nothing off the
//! network. Lengths are the file's own: the format's are metres, and what
//! brings the file in asks about one that is far too small.
//!
//! Not read: Draco and meshopt compression (the file is refused and the
//! extension named), and a picture that is turned on its surface
//! (`KHR_texture_transform`; it is named as one that could not be read).
//! Where that extension only moves or sizes a picture it is followed; the
//! reference passes over it.

use std::{
    cell::RefCell,
    collections::HashSet,
    fs, io,
    path::{Component, Path},
    sync::Arc,
};

use rustc_hash::FxHashMap;
use serde_json::Value;

use crate::{
    Mesh, Transform,
    covering::{Covering, LARGEST_FILE, Laid, shown_as},
    obj::{Colours, Look},
};

#[derive(Debug, thiserror::Error)]
pub enum GltfError {
    #[error("cannot read glTF: {0}")]
    Io(#[from] io::Error),
    /// The reference's own sentence.
    #[error("{0}")]
    Told(String),
}

type Result<T> = std::result::Result<T, GltfError>;

/// The most a file and what it names may have in it (`MAX_GLTF_FILE`).
const MOST_BYTES: u64 = 512 * 1024 * 1024;
const MOST_TRIANGLES: usize = 20_000_000;
const MOST_PARTS: usize = 2000;
/// How deep nodes may be in one another.
const DEEPEST: usize = 256;

fn told<T>(text: impl Into<String>) -> Result<T> {
    Err(GltfError::Told(text.into()))
}

fn damaged() -> GltfError {
    GltfError::Told("This glTF file is damaged or incomplete.".into())
}

fn needs<T>(extension: &str) -> Result<T> {
    if extension == "KHR_draco_mesh_compression" {
        return told(
            "This file uses Draco mesh compression, which EdgeSlicer cannot read yet. Re-export it without Draco compression.",
        );
    }
    told(format!(
        "This file needs the glTF extension \"{extension}\", which EdgeSlicer does not support."
    ))
}

/// One primitive of the file, where its node has it.
#[derive(Clone, Debug)]
pub struct Piece {
    pub name: String,
    pub mesh: Mesh,
    pub look: Option<Look>,
}

/// What a file draws.
#[derive(Clone, Debug)]
pub struct Scene {
    /// The name of the scene, when it has one.
    pub name: Option<String>,
    pub pieces: Vec<Piece>,
}

pub fn load(path: impl AsRef<Path>) -> Result<Scene> {
    let path = path.as_ref();
    let length = fs::metadata(path)?.len();
    if length > MOST_BYTES {
        return told(format!(
            "This file is {} MB. EdgeSlicer imports glTF files up to {} MB.",
            length >> 20,
            MOST_BYTES >> 20
        ));
    }
    let dir = path.parent().unwrap_or(Path::new(""));
    parse(&fs::read(path)?, dir)
}

/// Reads a file's bytes; `dir` is where the files it names are.
pub fn parse(bytes: &[u8], dir: &Path) -> Result<Scene> {
    let (text, packed) = chunks(bytes)?;
    let doc: Value = serde_json::from_slice(text).map_err(|_| damaged())?;
    let version = doc["asset"]["version"].as_str().unwrap_or_default();
    if version.starts_with("1.") {
        return told("This is a glTF 1.0 file; only glTF 2.0 is supported.");
    }
    // What a file merely uses it can do without.
    let required = doc["extensionsRequired"].as_array();
    for name in required.into_iter().flatten().filter_map(Value::as_str) {
        if name != "KHR_mesh_quantization" {
            return needs(name);
        }
    }
    let file = File {
        buffers: buffers(&doc, packed, dir)?,
        doc: &doc,
        dir,
        pictures: RefCell::default(),
    };
    file.scene()
}

/// The JSON of a file and the bytes packed with it.
fn chunks(bytes: &[u8]) -> Result<(&[u8], Option<&[u8]>)> {
    let word = |at: usize| -> Option<u32> {
        Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
    };
    if !bytes.starts_with(b"glTF") {
        let text = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
        if text.trim_ascii_start().first() != Some(&b'{') {
            return told("This is not a glTF or GLB file.");
        }
        return Ok((text, None));
    }
    match word(4) {
        Some(2) => {}
        Some(1) => return told("This is a glTF 1.0 file; only glTF 2.0 is supported."),
        _ => return Err(damaged()),
    }
    let (mut json, mut packed) = (None, None);
    let mut at = 12;
    while let (Some(length), Some(kind)) = (word(at), word(at + 4)) {
        let end = (at + 8).checked_add(length as usize).ok_or_else(damaged)?;
        let chunk = bytes.get(at + 8..end).ok_or_else(damaged)?;
        match &kind.to_le_bytes() {
            b"JSON" if json.is_none() => json = Some(chunk),
            b"BIN\0" if packed.is_none() => packed = Some(chunk),
            _ => {}
        }
        at = end;
    }
    Ok((json.ok_or_else(damaged)?, packed))
}

/// Every buffer's bytes: packed with the file, written in it or in a file
/// beside it.
fn buffers(doc: &Value, packed: Option<&[u8]>, dir: &Path) -> Result<Vec<Vec<u8>>> {
    let list = doc["buffers"].as_array().map_or(&[][..], Vec::as_slice);
    let mut all = 0_u64;
    let mut read = Vec::with_capacity(list.len());
    for (at, buffer) in list.iter().enumerate() {
        let length = buffer["byteLength"].as_u64().ok_or_else(damaged)?;
        all = all.saturating_add(length);
        if all > MOST_BYTES {
            return told(format!(
                "This glTF file declares more than {} MB of mesh data, which EdgeSlicer will not load.",
                MOST_BYTES >> 20
            ));
        }
        let bytes = match buffer["uri"].as_str() {
            None if at == 0 => packed.ok_or_else(damaged)?.to_vec(),
            None => return Err(damaged()),
            Some(uri) if uri.starts_with("data:") => {
                let (_, text) = uri.split_once(";base64,").ok_or_else(damaged)?;
                base64(text).ok_or_else(damaged)?
            }
            Some(uri) => beside(dir, uri)?,
        };
        if (bytes.len() as u64) < length {
            return Err(damaged());
        }
        read.push(bytes);
    }
    Ok(read)
}

fn beside(dir: &Path, uri: &str) -> Result<Vec<u8>> {
    if uri.contains("://") {
        return told(
            "This glTF file refers to mesh data on the network, which EdgeSlicer will not fetch.",
        );
    }
    let name = percent(uri);
    let inside = Path::new(&name);
    let within = (inside.components())
        .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
        && !name.contains([':', '\\']);
    if !within {
        return told(format!(
            "This glTF file refers to a data file outside its own folder ({uri})."
        ));
    }
    let path = dir.join(inside);
    if !path.is_file() {
        return told("A data file this glTF refers to is missing from its folder.");
    }
    if fs::metadata(&path)?.len() > MOST_BYTES {
        return told(format!(
            "This glTF file refers to more than {} MB of mesh data, which EdgeSlicer will not load.",
            MOST_BYTES >> 20
        ));
    }
    Ok(fs::read(path)?)
}

/// A name with its `%20` and the like written out.
fn percent(name: &str) -> String {
    let bytes = name.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let two = (bytes.get(at + 1..at + 3))
            .filter(|_| bytes[at] == b'%')
            .and_then(|two| u8::from_str_radix(std::str::from_utf8(two).ok()?, 16).ok());
        out.push(two.unwrap_or(bytes[at]));
        at += if two.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut held, mut bits) = (0_u32, 0);
    for byte in text.bytes() {
        let six = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            _ if byte.is_ascii_whitespace() => continue,
            _ => return None,
        };
        held = held << 6 | u32::from(six);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
        }
    }
    Some(out)
}

/// What a number is written as, and how many bytes it takes.
#[derive(Clone, Copy)]
enum Kind {
    I8,
    U8,
    I16,
    U16,
    U32,
    F32,
}

impl Kind {
    fn of(value: &Value) -> Result<Self> {
        Ok(match value.as_u64() {
            Some(5120) => Self::I8,
            Some(5121) => Self::U8,
            Some(5122) => Self::I16,
            Some(5123) => Self::U16,
            Some(5125) => Self::U32,
            Some(5126) => Self::F32,
            _ => return Err(damaged()),
        })
    }

    fn bytes(self) -> usize {
        match self {
            Self::I8 | Self::U8 => 1,
            Self::I16 | Self::U16 => 2,
            Self::U32 | Self::F32 => 4,
        }
    }

    /// The number at the start of `bytes`; a whole one from 0 (or -1) to 1
    /// when it is `normal`.
    fn read(self, bytes: &[u8], normal: bool) -> f64 {
        let part = |value: f64, most: f64| {
            if normal {
                (value / most).max(-1.0)
            } else {
                value
            }
        };
        match self {
            Self::I8 => part(f64::from(bytes[0] as i8), 127.0),
            Self::U8 => part(f64::from(bytes[0]), 255.0),
            Self::I16 => part(f64::from(i16::from_le_bytes([bytes[0], bytes[1]])), 32767.0),
            Self::U16 => part(f64::from(u16::from_le_bytes([bytes[0], bytes[1]])), 65535.0),
            Self::U32 => f64::from(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])),
            Self::F32 => f64::from(f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])),
        }
    }
}

/// A list of numbers, `width` of them to each entry.
struct Numbers {
    width: usize,
    each: Vec<f64>,
}

impl Numbers {
    fn count(&self) -> usize {
        self.each.len() / self.width
    }
}

/// A place in the file's tree: a node's number and what puts it in the
/// scene.
struct Draw {
    node: usize,
    to_scene: Transform,
}

struct File<'a> {
    doc: &'a Value,
    buffers: Vec<Vec<u8>>,
    dir: &'a Path,
    /// The pictures read so far, by their numbers.
    pictures: RefCell<FxHashMap<usize, Covering>>,
}

fn index(value: &Value) -> Option<usize> {
    usize::try_from(value.as_u64()?).ok()
}

/// A number of bytes or of entries, 0 when it is not written.
fn size(value: &Value) -> Result<usize> {
    match value {
        Value::Null => Ok(0),
        value => index(value).ok_or_else(damaged),
    }
}

impl File<'_> {
    /// Entries of `width` numbers from a view of a buffer.
    fn entries(
        &self,
        view: usize,
        from: usize,
        (count, width): (usize, usize),
        (kind, normal): (Kind, bool),
    ) -> Result<Vec<f64>> {
        let view = &self.doc["bufferViews"][view];
        if view["extensions"].get("EXT_meshopt_compression").is_some() {
            return needs("EXT_meshopt_compression");
        }
        let buffer = index(&view["buffer"])
            .and_then(|buffer| self.buffers.get(buffer))
            .ok_or_else(damaged)?;
        let start = size(&view["byteOffset"])?;
        let length = index(&view["byteLength"]).ok_or_else(damaged)?;
        let bytes = (start.checked_add(length))
            .and_then(|end| buffer.get(start..end))
            .ok_or_else(damaged)?;
        let own = kind.bytes() * width;
        let step = match size(&view["byteStride"])? {
            0 => own,
            step => step,
        };
        let end = (count.saturating_sub(1).checked_mul(step))
            .and_then(|last| last.checked_add(from)?.checked_add(own));
        if count > 0 && end.is_none_or(|end| end > bytes.len()) {
            return Err(damaged());
        }
        Ok((0..count)
            .flat_map(|entry| (0..width).map(move |at| from + entry * step + at * kind.bytes()))
            .map(|at| kind.read(&bytes[at..], normal))
            .collect())
    }

    /// The numbers of an accessor.
    fn numbers(&self, accessor: usize) -> Result<Numbers> {
        let accessor = &self.doc["accessors"][accessor];
        let count = index(&accessor["count"]).ok_or_else(damaged)?;
        if count > 3 * MOST_TRIANGLES {
            return Err(damaged());
        }
        let width = match accessor["type"].as_str() {
            Some("SCALAR") => 1,
            Some("VEC2") => 2,
            Some("VEC3") => 3,
            Some("VEC4") => 4,
            _ => return Err(damaged()),
        };
        let kind = Kind::of(&accessor["componentType"])?;
        let normal = accessor["normalized"].as_bool() == Some(true);
        let mut each = match &accessor["bufferView"] {
            Value::Null => vec![0.0; count * width],
            view => {
                let view = index(view).ok_or_else(damaged)?;
                let from = size(&accessor["byteOffset"])?;
                self.entries(view, from, (count, width), (kind, normal))?
            }
        };
        // Some of the entries written apart, in place of those.
        let sparse = &accessor["sparse"];
        if !sparse.is_null() {
            let some = index(&sparse["count"]).ok_or_else(damaged)?;
            if some > count {
                return Err(damaged());
            }
            let read = |part: &Value, width: usize, kind: (Kind, bool)| {
                let view = index(&part["bufferView"]).ok_or_else(damaged)?;
                self.entries(view, size(&part["byteOffset"])?, (some, width), kind)
            };
            let at = &sparse["indices"];
            let places = read(at, 1, (Kind::of(&at["componentType"])?, false))?;
            let values = read(&sparse["values"], width, (kind, normal))?;
            for (place, value) in places.iter().zip(values.chunks_exact(width)) {
                let place = *place as usize;
                each.get_mut(place * width..(place + 1) * width)
                    .ok_or_else(damaged)?
                    .copy_from_slice(value);
            }
        }
        Ok(Numbers { width, each })
    }

    /// Where a node is in the one it is in.
    fn placed(node: &Value) -> Transform {
        let list = |key: &str, plain: &[f64]| -> Vec<f64> {
            let given: Option<Vec<f64>> =
                (node[key].as_array()).map(|list| list.iter().filter_map(Value::as_f64).collect());
            given
                .filter(|list| list.len() == plain.len())
                .unwrap_or_else(|| plain.to_vec())
        };
        if node["matrix"].is_array() {
            let m = list(
                "matrix",
                &[
                    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
                ],
            );
            return Transform {
                rows: [0, 4, 8, 12].map(|at| [m[at], m[at + 1], m[at + 2]]),
            };
        }
        let moved = list("translation", &[0.0; 3]);
        let sized = list("scale", &[1.0; 3]);
        let turned = list("rotation", &[0.0, 0.0, 0.0, 1.0]);
        let (x, y, z, w) = (turned[0], turned[1], turned[2], turned[3]);
        let axes = [
            [
                1.0 - 2.0 * (y * y + z * z),
                2.0 * (x * y + z * w),
                2.0 * (x * z - y * w),
            ],
            [
                2.0 * (x * y - z * w),
                1.0 - 2.0 * (x * x + z * z),
                2.0 * (y * z + x * w),
            ],
            [
                2.0 * (x * z + y * w),
                2.0 * (y * z - x * w),
                1.0 - 2.0 * (x * x + y * y),
            ],
        ];
        let [a, b, c] = [0, 1, 2].map(|axis| axes[axis].map(|part| part * sized[axis]));
        Transform {
            rows: [a, b, c, [moved[0], moved[1], moved[2]]],
        }
    }

    /// The nodes with something to draw, in the order the scene has them.
    fn draws(&self, roots: Vec<usize>) -> Vec<Draw> {
        // The format has Y up, a slicer Z: (x, y, z) goes to (x, -z, y).
        let up = Transform {
            rows: [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0], [0.0; 3]],
        };
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        let mut open: Vec<(usize, usize, Transform)> =
            roots.into_iter().rev().map(|node| (node, 0, up)).collect();
        while let Some((at, depth, parent)) = open.pop() {
            let Some(node) = self.doc["nodes"].get(at) else {
                continue;
            };
            if depth > DEEPEST || !seen.insert(at) {
                continue;
            }
            let to_scene = Self::placed(node).then(&parent);
            if node["mesh"].is_u64() {
                out.push(Draw { node: at, to_scene });
            }
            let children = node["children"].as_array();
            open.extend(
                (children.into_iter().flatten().rev())
                    .filter_map(index)
                    .map(|child| (child, depth + 1, to_scene)),
            );
        }
        out
    }

    fn scene(&self) -> Result<Scene> {
        let nodes = self.doc["nodes"].as_array().map_or(0, Vec::len);
        let scene = match index(&self.doc["scene"]) {
            Some(at) => &self.doc["scenes"][at],
            None => &self.doc["scenes"][0],
        };
        let roots: Vec<usize> = match scene["nodes"].as_array() {
            Some(list) => list.iter().filter_map(index).collect(),
            None if scene.is_null() => {
                let all = self.doc["nodes"].as_array();
                let inner: HashSet<usize> = (all.into_iter().flatten())
                    .filter_map(|node| node["children"].as_array())
                    .flatten()
                    .filter_map(index)
                    .collect();
                (0..nodes).filter(|node| !inner.contains(node)).collect()
            }
            None => Vec::new(),
        };
        let (mut pieces, mut names) = (Vec::new(), HashSet::new());
        let (mut triangles, mut surfaces, mut others) = (0, 0, 0);
        for draw in self.draws(roots) {
            let node = &self.doc["nodes"][draw.node];
            let mesh = index(&node["mesh"]).map_or(&Value::Null, |at| &self.doc["meshes"][at]);
            let primitives = mesh["primitives"].as_array().map_or(&[][..], Vec::as_slice);
            for (at, primitive) in primitives.iter().enumerate() {
                if !matches!(primitive["mode"].as_u64(), None | Some(4..=6)) {
                    others += 1;
                    continue;
                }
                surfaces += 1;
                let Some((mesh_of, look)) = self.surface(primitive, &draw.to_scene)? else {
                    continue;
                };
                triangles += mesh_of.triangles.len();
                if triangles > MOST_TRIANGLES {
                    return told(format!(
                        "This glTF file has more than {} million triangles, which EdgeSlicer will not load.",
                        MOST_TRIANGLES / 1_000_000
                    ));
                }
                if pieces.len() == MOST_PARTS {
                    return told(format!(
                        "This glTF file has more than {MOST_PARTS} parts, which EdgeSlicer will not load."
                    ));
                }
                let named = |value: &Value| {
                    (value["name"].as_str().filter(|name| !name.is_empty())).map(str::to_owned)
                };
                let mut name = named(node).or_else(|| named(mesh)).unwrap_or("part".into());
                if primitives.len() > 1 {
                    name = format!("{name}_{}", at + 1);
                }
                let mut own = name.clone();
                let mut next = 2;
                while !names.insert(own.clone()) {
                    own = format!("{name}_{next}");
                    next += 1;
                }
                pieces.push(Piece {
                    name: own,
                    mesh: mesh_of,
                    look,
                });
            }
        }
        if pieces.is_empty() {
            return told(if surfaces == 0 && others > 0 {
                "This file contains no printable surfaces (only points or lines)."
            } else {
                "This glTF file contains no printable geometry."
            });
        }
        // Of one colour all over there is nothing to choose
        // (Model.cpp `read_from_file`).
        let looks = || {
            pieces
                .iter()
                .filter_map(|piece: &Piece| piece.look.as_ref())
        };
        let mut each = looks().flat_map(|look| look.colours.each());
        let first = each.next();
        let one = each.all(|colour| Some(colour) == first);
        if one && looks().all(|look| look.pictures.is_empty()) {
            pieces.iter_mut().for_each(|piece| piece.look = None);
        }
        let name = scene["name"].as_str().filter(|name| !name.is_empty());
        Ok(Scene {
            name: name.map(str::to_owned),
            pieces,
        })
    }

    /// The triangles of a primitive in the scene and what they look like;
    /// none when it has none with a surface.
    fn surface(&self, primitive: &Value, to: &Transform) -> Result<Option<(Mesh, Option<Look>)>> {
        if primitive["extensions"]
            .get("KHR_draco_mesh_compression")
            .is_some()
        {
            return needs("KHR_draco_mesh_compression");
        }
        let given = |key: &str| index(&primitive["attributes"][key]);
        let places = self.numbers(given("POSITION").ok_or_else(damaged)?)?;
        if places.width != 3 {
            return Err(damaged());
        }
        let mut corners: Vec<[f32; 3]> = Vec::with_capacity(places.count());
        for place in places.each.as_chunks::<3>().0 {
            // One place has one zero.
            let at = to
                .apply([place[0], place[1], place[2]])
                .map(|c| c as f32 + 0.0);
            if !at.iter().all(|c| c.is_finite()) {
                return Err(damaged());
            }
            corners.push(at);
        }
        let colours = match given("COLOR_0") {
            Some(at) => Some(self.numbers(at)?)
                .filter(|read| read.count() == corners.len() && read.width >= 3),
            None => None,
        };
        let order: Vec<u32> = match index(&primitive["indices"]) {
            Some(at) => {
                let read = self.numbers(at)?;
                if read.width != 1 {
                    return Err(damaged());
                }
                read.each.iter().map(|at| *at as u32).collect()
            }
            None => (0..corners.len() as u32).collect(),
        };
        let three = |a: usize, b: usize, c: usize| [order[a], order[b], order[c]];
        let count = order.len();
        let mut faces: Vec<[u32; 3]> = match primitive["mode"].as_u64() {
            // Every other one of a strip is wound the other way.
            Some(5) => (0..count.saturating_sub(2))
                .map(|at| {
                    if at % 2 == 0 {
                        three(at, at + 1, at + 2)
                    } else {
                        three(at + 1, at, at + 2)
                    }
                })
                .collect(),
            Some(6) => (1..count.saturating_sub(1))
                .map(|at| three(0, at, at + 1))
                .collect(),
            _ => (0..count / 3)
                .map(|at| three(3 * at, 3 * at + 1, 3 * at + 2))
                .collect(),
        };
        // One that names no vertex is left out.
        faces.retain(|face| face.iter().all(|at| (*at as usize) < corners.len()));
        if mirrored(to) {
            faces.iter_mut().for_each(|face| face.swap(1, 2));
        }
        // The first vertex at each place stands for all of them there.
        let mut first: FxHashMap<[u32; 3], u32> = FxHashMap::default();
        let stands: Vec<u32> = (corners.iter().enumerate())
            .map(|(at, corner)| *first.entry(corner.map(f32::to_bits)).or_insert(at as u32))
            .collect();
        let mut mesh = Mesh::default();
        let (mut numbers, mut from) = (FxHashMap::<u32, u32>::default(), Vec::new());
        // The corners as they were: at one place they may lie on others of
        // a picture.
        let mut split = Vec::new();
        for own in faces {
            let face = own.map(|at| stands[at as usize]);
            if face[0] == face[1] || face[1] == face[2] || face[2] == face[0] {
                continue;
            }
            split.push(own);
            mesh.triangles.push(face.map(|at| {
                *numbers.entry(at).or_insert_with(|| {
                    mesh.vertices.push(corners[at as usize]);
                    from.push(at as usize);
                    mesh.vertices.len() as u32 - 1
                })
            }));
        }
        if mesh.triangles.is_empty() {
            return Ok(None);
        }
        let look = self.look(primitive, &mesh, colours.as_ref(), &from);
        let look = look.map(|look| self.covered(primitive, look, colours.as_ref(), &split));
        Ok(Some((mesh, look.transpose()?)))
    }

    /// The colours of a primitive: its corners' or its material's.
    fn look(
        &self,
        primitive: &Value,
        mesh: &Mesh,
        colours: Option<&Numbers>,
        from: &[usize],
    ) -> Option<Look> {
        let material = index(&primitive["material"]).and_then(|at| self.doc["materials"].get(at));
        let shown = material.map(|material| &material["pbrMetallicRoughness"]);
        let base = |at: usize| {
            (shown.and_then(|shown| shown["baseColorFactor"][at].as_f64())).unwrap_or(1.0)
        };
        let base = [base(0), base(1), base(2)];
        let colours = match colours {
            Some(read) => Colours::Vertices(
                (from.iter())
                    .map(|at| {
                        let own = &read.each[at * read.width..];
                        Some([0, 1, 2].map(|k| shown_as(own[k] * base[k])))
                    })
                    .collect(),
            ),
            None => {
                material?;
                Colours::Triangles(vec![Some(base.map(shown_as)); mesh.triangles.len()])
            }
        };
        Some(Look {
            colours,
            pictures: Vec::new(),
            laid: Vec::new(),
        })
    }

    /// The look with the picture of the primitive's material on it, and
    /// where each of its triangles, `split` having their corners, lies on
    /// it (`base_color_texture`). A triangle's own colour, its corners'
    /// together, is on the picture, as the format has it; the reference
    /// takes the corners' alone where all parts have some, so that a scan
    /// with white ones is white.
    fn covered(
        &self,
        primitive: &Value,
        mut look: Look,
        colours: Option<&Numbers>,
        split: &[[u32; 3]],
    ) -> Result<Look> {
        let material = index(&primitive["material"]).map(|at| &self.doc["materials"][at]);
        let shown = material.map_or(&Value::Null, |material| &material["pbrMetallicRoughness"]);
        let covering = &shown["baseColorTexture"];
        let Some(texture) = index(&covering["index"]) else {
            return Ok(look);
        };
        let texture_of = &self.doc["textures"][texture];
        let image = index(&texture_of["source"])
            .or_else(|| index(&texture_of["extensions"]["EXT_texture_webp"]["source"]));
        look.pictures = vec![match image {
            Some(image) => self.picture(image),
            None => Covering {
                name: format!("{}", texture + 1),
                file: None,
            },
        }];
        // A picture's place may be moved and sized once more.
        let more = &covering["extensions"]["KHR_texture_transform"];
        let set = index(&more["texCoord"]).or(index(&covering["texCoord"]));
        let set = format!("TEXCOORD_{}", set.unwrap_or(0));
        let Some(places) = index(&primitive["attributes"][set.as_str()]) else {
            return Ok(look);
        };
        if more["rotation"].as_f64().is_some_and(|by| by != 0.0) {
            return Ok(look);
        }
        let places = self.numbers(places)?;
        if places.width != 2 {
            return Err(damaged());
        }
        let two = |value: &Value, plain: f64| [0, 1].map(|at| value[at].as_f64().unwrap_or(plain));
        let (moved, sized) = (two(&more["offset"], 0.0), two(&more["scale"], 1.0));
        let factor = [0, 1, 2].map(|at| shown["baseColorFactor"][at].as_f64().unwrap_or(1.0));
        look.laid = (split.iter())
            .map(|face| {
                let [a, b, c] = face.map(|at| {
                    let place = places.each.get(at as usize * 2..)?.first_chunk::<2>()?;
                    Some([0, 1].map(|k| (place[k] * sized[k] + moved[k]) as f32))
                });
                let times = [0, 1, 2].map(|k| {
                    let own = colours.map(|read| {
                        let of = |at: u32| read.each[at as usize * read.width + k];
                        face.iter().map(|at| of(*at)).sum::<f64>() / 3.0
                    });
                    (factor[k] * own.unwrap_or(1.0)) as f32
                });
                Some(Laid {
                    on: 0,
                    corners: [a?, b?, c?],
                    times,
                })
            })
            .collect();
        Ok(look)
    }

    /// A picture of the file: packed in it, within its text or beside it;
    /// without a file when it is nowhere, too large or not to be fetched
    /// (`image_bytes`).
    fn picture(&self, at: usize) -> Covering {
        if let Some(known) = self.pictures.borrow().get(&at) {
            return known.clone();
        }
        let image = &self.doc["images"][at];
        let uri = image["uri"].as_str();
        let within = uri.and_then(|uri| uri.strip_prefix("data:"));
        let file = match (index(&image["bufferView"]), within, uri) {
            (Some(view), ..) => self.view(view).map(<[u8]>::to_vec),
            (_, Some(data), _) => data
                .split_once(";base64,")
                .filter(|(_, text)| text.len() / 4 * 3 <= LARGEST_FILE)
                .and_then(|(_, text)| base64(text)),
            (.., Some(uri)) => beside(self.dir, uri).ok(),
            _ => None,
        };
        // What all of them may be together.
        let held: usize = (self.pictures.borrow().values())
            .filter_map(|picture| Some(picture.file.as_ref()?.len()))
            .sum();
        let fits =
            |file: &Vec<u8>| file.len() <= LARGEST_FILE && (held + file.len()) as u64 <= MOST_BYTES;
        let name = uri.filter(|_| within.is_none()).or(image["name"].as_str());
        let picture = Covering {
            name: name.map_or_else(|| format!("{}", at + 1), percent),
            file: file.filter(fits).map(Arc::new),
        };
        self.pictures.borrow_mut().insert(at, picture.clone());
        picture
    }

    /// The bytes of a view of a buffer.
    fn view(&self, at: usize) -> Option<&[u8]> {
        let view = &self.doc["bufferViews"][at];
        let from = size(&view["byteOffset"]).ok()?;
        let length = index(&view["byteLength"])?;
        let buffer = self.buffers.get(index(&view["buffer"])?)?;
        buffer.get(from..from.checked_add(length)?)
    }
}

/// Whether a placing turns the inside out.
fn mirrored(to: &Transform) -> bool {
    let [a, b, c, _] = to.rows;
    a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
        + a[2] * (b[0] * c[1] - b[1] * c[0])
        < 0.0
}

#[cfg(test)]
mod tests;
