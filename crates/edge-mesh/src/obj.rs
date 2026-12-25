//! Wavefront OBJ reading: the geometry and its colours, as the reference
//! reads them for "Import" (libslic3r/Format/OBJ.cpp `load_obj`,
//! objparser.cpp `obj_parseline`, `mtl_parseline`).
//!
//! `v x y z` makes a vertex, and three numbers more its colour; `f` makes a
//! face of the vertices it names, by number from 1 or, below 0, counted
//! back from the last vertex read so far, and, after a stroke, the places
//! (`vt`) its corners have on its material's picture. `mtllib` names files
//! of materials, which are looked for in the OBJ's own folder alone, with
//! their pictures, and `usemtl` the material of the faces after it. Every
//! other statement (`vn`, `o`, `g`, `s`, comments) is ignored.
//! A line may end with a carriage return, a line feed or both, and one that
//! ends with a backslash goes on in the next.
//!
//! A triangle is taken as it is and a quad is cut into two along its
//! first corner, as the reference cuts it. The reference refuses a face of
//! five corners or more ("The file contains polygons with more than 4
//! vertices."); here a convex one is cut into a fan from its first corner,
//! which is the same cut the quad gets, and only a face that is not
//! convex is refused. A mesh that encloses a negative volume (wound
//! inside out) is turned the right way out, as the reference turns it.
//! Vertices that no face names are left out: the reference counts them in
//! the object's size, so a stray one stands the part off the bed.
//!
//! Where this reader differs from the reference on purpose: a face that
//! names vertex 0 is refused as naming no vertex. The reference makes it
//! index -1, which is its own mark for the end of a face, so the face is
//! silently cut in two and the faces after it are read from the wrong
//! corners.

use std::{
    borrow::Cow,
    collections::HashMap,
    fs, io,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

use crate::Mesh;
use crate::covering::{Covering, LARGEST_FILE, Laid};

#[derive(Debug, thiserror::Error)]
pub enum ObjError {
    #[error("cannot read OBJ: {0}")]
    Io(#[from] io::Error),
    /// The reference's own sentence where it has one.
    #[error("{0}")]
    Malformed(String),
}

fn malformed(line: usize, what: &str) -> ObjError {
    ObjError::Malformed(format!("line {line}: {what}"))
}

/// What colour a file gives its surface; none where it gives none.
#[derive(Clone, Debug, PartialEq)]
pub enum Colours {
    /// For each vertex of the mesh.
    Vertices(Vec<Option<[u8; 3]>>),
    /// For each triangle of the mesh, by its material.
    Triangles(Vec<Option<[u8; 3]>>),
    /// For each of the [`PIECES`](crate::covering::PIECES) of each triangle
    /// of the mesh, by the picture on it.
    Pieces(Vec<Option<[u8; 3]>>),
}

impl Colours {
    pub fn each(&self) -> &[Option<[u8; 3]>] {
        match self {
            Colours::Vertices(each) | Colours::Triangles(each) | Colours::Pieces(each) => each,
        }
    }
}

/// What a file says its surface looks like.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub colours: Colours,
    /// The pictures it is covered with, whose colours are not among those
    /// ([`Look::seen`]).
    pub pictures: Vec<Covering>,
    /// Where each triangle lies on one of them, or nothing at all.
    pub laid: Vec<Option<Laid>>,
}

/// A mesh and what it looks like, where the file says so.
#[derive(Clone, Debug)]
pub struct Coloured {
    pub mesh: Mesh,
    pub look: Option<Look>,
}

/// What a file of materials says of one.
#[derive(Clone, Debug, Default, PartialEq)]
struct Material {
    ambient: Option<[f32; 3]>,
    diffuse: Option<[f32; 3]>,
    /// What `map_Kd` says: options and the name of a picture.
    picture: Option<String>,
}

impl Material {
    /// The colour it is shown in: what it scatters, with what it gives off
    /// of the light around where both together are no more than white.
    /// A picture alone is on white.
    fn colour(&self) -> Option<[u8; 3]> {
        let white = self.picture.as_ref().map(|_| [1.0; 3]);
        let diffuse = self.diffuse.or(white)?;
        let both = self.ambient.map(|ambient| {
            let mut sum = diffuse;
            sum.iter_mut().zip(ambient).for_each(|(c, a)| *c += a);
            sum
        });
        Some(rgb(both
            .filter(|sum| sum.iter().all(|c| *c <= 1.0))
            .unwrap_or(diffuse)))
    }
}

/// The name of a `map_Kd`, after its options, and how often the picture goes
/// on the span of one (`-s`) and how far it is moved (`-o`).
fn picture_of(said: &str) -> (&str, [[f32; 2]; 2]) {
    if !said.starts_with('-') {
        return (said, [[1.0; 2], [0.0; 2]]);
    }
    let words: Vec<&str> = said.split_ascii_whitespace().collect();
    let two = |option: &str, plain: f32| {
        let at = words.iter().position(|word| *word == option);
        let after = at.map_or(&[][..], |at| &words[at + 1..words.len() - 1]);
        let mut numbers = (after.iter())
            .map_while(|word| word.parse::<f32>().ok())
            .filter(|number| number.is_finite());
        [0, 1].map(|_| numbers.next().unwrap_or(plain))
    };
    (words[words.len() - 1], [two("-s", 1.0), two("-o", 0.0)])
}

fn rgb(colour: [f32; 3]) -> [u8; 3] {
    colour.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// A colour's three numbers, or one that stands for all three.
fn three<'a>(mut words: impl Iterator<Item = &'a str>) -> Option<[f32; 3]> {
    let mut next = || words.next()?.parse::<f32>().ok().filter(|c| c.is_finite());
    let first = next()?;
    Some(match (next(), next()) {
        (Some(second), Some(third)) => [first, second, third],
        _ => [first; 3],
    })
}

/// Reads a file of materials into `known` (objparser.cpp `mtl_parseline`).
fn materials(bytes: &[u8], known: &mut HashMap<String, Material>) {
    let text = String::from_utf8_lossy(bytes);
    let mut now: Option<String> = None;
    for (_, line) in lines(&text) {
        let line = line.trim();
        let (word, rest) = line.split_once([' ', '\t']).unwrap_or((line, ""));
        let rest = rest.trim();
        if word == "newmtl" {
            known.insert(rest.to_owned(), Material::default());
            now = Some(rest.to_owned());
            continue;
        }
        let Some(material) = now.as_ref().and_then(|name| known.get_mut(name)) else {
            continue;
        };
        match word {
            "Ka" => material.ambient = three(rest.split_ascii_whitespace()),
            "Kd" => material.diffuse = three(rest.split_ascii_whitespace()),
            "map_Kd" if !rest.is_empty() => material.picture = Some(rest.to_owned()),
            _ => {}
        }
    }
}

/// Where a file named in an OBJ is: in the OBJ's own folder or under it,
/// and nowhere else, whatever the name says; one named with another folder
/// is looked for by its name beside the OBJ (`resolve_external_resource_path`).
fn beside(dir: &Path, name: &str) -> Option<PathBuf> {
    let name = name.trim().trim_matches('"').replace('\\', "/");
    let inside = Path::new(&name);
    let within = (inside.components())
        .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
        && !name.contains(':');
    (within.then(|| dir.join(inside)).into_iter())
        .chain(name.rsplit(['/', ':']).next().map(|last| dir.join(last)))
        .find(|path| path.is_file())
}

pub fn load(path: impl AsRef<Path>) -> Result<Mesh, ObjError> {
    parse(&fs::read(path)?)
}

/// Reads a file with its colours, the materials it names and their pictures
/// with it. One whose materials are not there is read without them.
pub fn load_coloured(path: impl AsRef<Path>) -> Result<Coloured, ObjError> {
    let path = path.as_ref();
    let dir = path.parent().unwrap_or(Path::new(""));
    read(&fs::read(path)?, &|name| {
        let path = beside(dir, name)?;
        let small = fs::metadata(&path).ok()?.len() <= LARGEST_FILE as u64;
        small.then(|| fs::read(path).ok())?
    })
}

pub fn parse(bytes: &[u8]) -> Result<Mesh, ObjError> {
    Ok(read(bytes, &|_| None)?.mesh)
}

/// Reads an OBJ; `file` answers what is in a file of materials or in a
/// picture that it names.
fn read(bytes: &[u8], file: &dyn Fn(&str) -> Option<Vec<u8>>) -> Result<Coloured, ObjError> {
    let text = String::from_utf8_lossy(bytes);
    let mut vertices: Vec<[f32; 3]> = Vec::new();
    let mut triangles: Vec<[u32; 3]> = Vec::new();
    // The colours of the vertices that have one, and the materials: all
    // named, the one the faces are of now, and each triangle's.
    let mut colours: Vec<(usize, [u8; 3])> = Vec::new();
    let mut known: HashMap<String, Material> = HashMap::new();
    let mut names: Vec<String> = Vec::new();
    let mut now: Option<usize> = None;
    let mut of: Vec<Option<usize>> = Vec::new();
    // The places on pictures, and which of them each triangle's corners
    // have: one past all where they have none.
    let mut places: Vec<[f32; 2]> = Vec::new();
    let mut lying: Vec<[u32; 3]> = Vec::new();
    for (number, line) in lines(&text) {
        let mut words = (line.split('#').next().unwrap_or_default()).split_ascii_whitespace();
        match words.next() {
            Some("v") => {
                let mut corner = [0.0f32; 3];
                for value in &mut corner {
                    *value = words
                        .next()
                        .and_then(|word| word.parse::<f64>().ok())
                        .filter(|value| value.is_finite())
                        .ok_or_else(|| malformed(number, "a vertex without three numbers"))?
                        as f32;
                }
                // One number more is a weight; three are a colour.
                let more: Vec<&str> = words.collect();
                if more.len() >= 3
                    && let Some(colour) = three(more.into_iter())
                {
                    colours.push((vertices.len(), rgb(colour)));
                }
                vertices.push(corner);
            }
            Some("vt") => {
                let mut next = || words.next().and_then(|word| word.parse::<f32>().ok());
                // One number alone goes along the bottom.
                places.push([next().unwrap_or(f32::NAN), next().unwrap_or(0.0)]);
            }
            Some("mtllib") => {
                if let Some(bytes) = file(rest_of(&line, "mtllib")) {
                    materials(&bytes, &mut known);
                }
            }
            Some("usemtl") => {
                let name = rest_of(&line, "usemtl");
                let at = names.iter().position(|known| known == name);
                now = Some(at.unwrap_or_else(|| {
                    names.push(name.to_owned());
                    names.len() - 1
                }));
            }
            Some("f") => {
                let mut corners: Vec<u32> = Vec::new();
                let mut on: Vec<u32> = Vec::new();
                for word in words {
                    let mut numbers = word.split('/');
                    let index = numbers.next().unwrap_or_default();
                    let index: i64 = index
                        .parse()
                        .map_err(|_| malformed(number, "a face corner that is not a number"))?;
                    let count = vertices.len() as i64;
                    let at = match index {
                        0 => return Err(malformed(number, "a face names vertex 0")),
                        positive if positive > 0 => positive - 1,
                        negative => count + negative,
                    };
                    if at < 0 || at >= count {
                        return Err(ObjError::Malformed(
                            "The file contains invalid vertex index.".into(),
                        ));
                    }
                    corners.push(at as u32);
                    let place = numbers.next().and_then(|word| word.parse::<i64>().ok());
                    let place = match place.unwrap_or(0) {
                        back if back < 0 => places.len() as i64 + back,
                        number => number - 1,
                    };
                    on.push(u32::try_from(place).unwrap_or(u32::MAX));
                }
                if corners.len() < 3 {
                    return Err(ObjError::Malformed(
                        "The file contains polygons with less than 2 vertices.".into(),
                    ));
                }
                if corners.len() > 4 && !convex(&vertices, &corners) {
                    return Err(ObjError::Malformed(
                        "The file contains polygons with more than 4 vertices.".into(),
                    ));
                }
                // A fan from the first corner: a quad is cut as the
                // reference cuts it, (0, 1, 2) and (0, 2, 3).
                for at in 1..corners.len() - 1 {
                    let triangle = [corners[0], corners[at], corners[at + 1]];
                    if triangle[0] != triangle[1]
                        && triangle[1] != triangle[2]
                        && triangle[2] != triangle[0]
                    {
                        triangles.push(triangle);
                        of.push(now);
                        lying.push([on[0], on[at], on[at + 1]]);
                    }
                }
            }
            _ => {}
        }
    }
    if triangles.is_empty() {
        return Err(ObjError::Malformed(
            "This OBJ file couldn't be read because it's empty.".into(),
        ));
    }
    // A file with colours on its vertices goes by them alone.
    let used: Vec<Option<&Material>> = (names.iter()).map(|name| known.get(name)).collect();
    let mut pictures: Vec<Covering> = Vec::new();
    let mut laid: Vec<Option<Laid>> = Vec::new();
    let colours = if colours.is_empty() {
        // The picture of each material, which several may have.
        let covered: Vec<Option<(usize, [[f32; 2]; 2])>> = (used.iter())
            .map(|material| {
                let (name, set) = picture_of(material.as_ref()?.picture.as_ref()?);
                let known = pictures.iter().position(|picture| picture.name == name);
                let on = known.unwrap_or_else(|| {
                    pictures.push(Covering {
                        name: name.to_owned(),
                        file: file(name).map(Arc::new),
                    });
                    pictures.len() - 1
                });
                Some((on, set))
            })
            .collect();
        if !pictures.is_empty() {
            laid = (of.iter().zip(&lying))
                .map(|(material, lying)| {
                    let (on, [times, moved]) = covered[(*material)?]?;
                    let [a, b, c] = lying.map(|at| places.get(at as usize));
                    // From the bottom up here, from the top down there.
                    let corners = [*a?, *b?, *c?]
                        .map(|[u, v]| [u * times[0] + moved[0], 1.0 - (v * times[1] + moved[1])]);
                    let times = [1.0; 3];
                    Some(Laid { on, corners, times })
                })
                .collect();
        }
        let each: Vec<Option<[u8; 3]>> = (of.iter())
            .map(|material| used[(*material)?]?.colour())
            .collect();
        (each.iter().any(Option::is_some)).then_some(Colours::Triangles(each))
    } else {
        let mut each = vec![None; vertices.len()];
        for (at, colour) in colours {
            each[at] = Some(colour);
        }
        // Those of the vertices that stay.
        let mut stays = vec![false; vertices.len()];
        for corner in triangles.as_flattened() {
            stays[*corner as usize] = true;
        }
        let mut stays = stays.into_iter();
        each.retain(|_| stays.next() == Some(true));
        (each.iter().any(Option::is_some)).then_some(Colours::Vertices(each))
    };
    let mut mesh = Mesh {
        vertices,
        triangles,
    };
    mesh.drop_unused_vertices();
    if mesh.signed_volume() < 0.0 {
        for triangle in &mut mesh.triangles {
            triangle.swap(1, 2);
        }
        for laid in laid.iter_mut().flatten() {
            laid.corners.swap(1, 2);
        }
    }
    Ok(Coloured {
        mesh,
        look: colours.map(|colours| Look {
            colours,
            pictures,
            laid,
        }),
    })
}

/// What a line says after its first word.
fn rest_of<'a>(line: &'a str, word: &str) -> &'a str {
    (line.trim_start().strip_prefix(word).unwrap_or_default()).trim()
}

/// The file's lines with their numbers from 1, those joined by a backslash
/// as one.
fn lines(text: &str) -> impl Iterator<Item = (usize, Cow<'_, str>)> {
    let mut rest = text;
    let mut number = 0;
    let mut next = move || {
        if rest.is_empty() {
            return None;
        }
        let end = rest.find(['\n', '\r']).unwrap_or(rest.len());
        let line = &rest[..end];
        rest = &rest[end..];
        rest = (rest.strip_prefix("\r\n")).unwrap_or(rest.get(1..).unwrap_or_default());
        number += 1;
        Some((number, line))
    };
    std::iter::from_fn(move || {
        let (number, line) = next()?;
        let Some(start) = line.strip_suffix('\\') else {
            return Some((number, Cow::Borrowed(line)));
        };
        let mut whole = format!("{start} ");
        while let Some((_, line)) = next() {
            let Some(part) = line.strip_suffix('\\') else {
                whole.push_str(line);
                break;
            };
            whole.push_str(part);
            whole.push(' ');
        }
        Some((number, Cow::Owned(whole)))
    })
}

/// Whether the face through `corners` is flat enough and convex: every
/// turn along its edges goes the same way about its normal (Newell's).
fn convex(vertices: &[[f32; 3]], corners: &[u32]) -> bool {
    let point = |at: usize| vertices[corners[at % corners.len()] as usize].map(f64::from);
    let count = corners.len();
    let mut normal = [0.0f64; 3];
    for at in 0..count {
        let (a, b) = (point(at), point(at + 1));
        normal[0] += (a[1] - b[1]) * (a[2] + b[2]);
        normal[1] += (a[2] - b[2]) * (a[0] + b[0]);
        normal[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    if normal.iter().all(|c| *c == 0.0) {
        return false;
    }
    (0..count).all(|at| {
        let (a, b, c) = (point(at), point(at + 1), point(at + 2));
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - b[0], c[1] - b[1], c[2] - b[2]];
        let turn = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        turn[0] * normal[0] + turn[1] * normal[1] + turn[2] * normal[2] >= 0.0
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CUBE: &str = "# a cube of quads\no cube\nv 0 0 0\nv 10 0 0\nv 10 10 0\nv 0 10 0\nv 0 0 10\nv 10 0 10\nv 10 10 10\nv 0 10 10\nvn 0 0 1\nf 1 4 3 2\nf 5 6 7 8\nf 1 2 6 5\nf 2 3 7 6\nf 3 4 8 7\nf 4 1 5 8\n";

    #[test]
    fn quads_are_cut_in_two_and_the_solid_is_closed() {
        let mesh = parse(CUBE.as_bytes()).unwrap();
        assert_eq!(mesh.vertices.len(), 8);
        assert_eq!(mesh.triangles.len(), 12);
        assert!((mesh.signed_volume() - 1000.0).abs() < 1e-6);
        // As the reference cuts a quad: (0, 1, 2) and (0, 2, 3).
        assert_eq!(mesh.triangles[0], [0, 3, 2]);
        assert_eq!(mesh.triangles[1], [0, 2, 1]);
        assert_eq!(mesh.bounds(), Some(([0.0; 3], [10.0; 3])));
    }

    #[test]
    fn a_colour_on_each_vertex_is_read_and_stays_with_its_vertex() {
        // The first vertex is of no face, and the fourth has no colour.
        let text = "v 9 9 9 1 1 1\nv 0 0 0 1 0 0\nv 1 0 0 0 0.5 0 1\nv 0 1 0\nv 0 0 1 0 0 2\n\
                    f 2 3 4\nf 2 3 5\n";
        let read = read(text.as_bytes(), &|_| None).unwrap();
        assert_eq!(read.mesh.vertices.len(), 4);
        assert_eq!(
            read.look.unwrap().colours,
            Colours::Vertices(vec![
                Some([255, 0, 0]),
                Some([0, 128, 0]),
                None,
                Some([0, 0, 255]),
            ])
        );
        // A fourth number alone is no colour.
        let plain = text.replace(" 1 1 1", " 1").replace(" 1 0 0\n", " 1\n");
        let plain = plain
            .replace(" 0 0.5 0 1\n", " 1\n")
            .replace(" 0 0 2\n", "\n");
        assert_eq!(super::read(plain.as_bytes(), &|_| None).unwrap().look, None);
    }

    #[test]
    fn faces_are_of_the_material_named_before_them() {
        let dir = tempfile::tempdir().unwrap();
        let text = "mtllib of cube.mtl\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nv 0 0 1\n\
                    f 1 2 5\nusemtl Red #1\nf 1 2 3 4\nusemtl Gone\nf 2 3 5\nusemtl Wood\nf 3 4 5\n";
        let path = dir.path().join("cube.obj");
        fs::write(&path, text).unwrap();
        // Without the file of materials there are no colours.
        assert_eq!(load_coloured(&path).unwrap().look, None);
        fs::write(
            dir.path().join("of cube.mtl"),
            "newmtl Red #1\n\tKa 0.2 0 0\n\tKd 0.8 0 0\nnewmtl Wood\nKa 1 1 1\nKd 0.4 0.2 0\nmap_Kd wood.png\n",
        )
        .unwrap();
        let read = load_coloured(&path).unwrap();
        let (red, wood) = (Some([255, 0, 0]), Some([102, 51, 0]));
        let look = read.look.unwrap();
        assert_eq!(
            look.colours,
            Colours::Triangles(vec![None, red, red, None, wood])
        );
        // Its picture is not there, and no face has a place on it.
        assert_eq!(look.pictures[0].name, "wood.png");
        assert_eq!(look.pictures[0].file, None);
        assert_eq!(look.laid, vec![None; 5]);
        let plain = load(&path).unwrap();
        assert_eq!(read.mesh.vertices, plain.vertices);
        assert_eq!(read.mesh.triangles, plain.triangles);
    }

    #[test]
    fn faces_lie_on_the_pictures_of_their_materials() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sheet.obj");
        // Wound inside out: the last face is turned back.
        let text = "mtllib a.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\nvt 0 0\nvt 1 0\nvt 0 0.25\n\
                    usemtl a\nf 1/1 2/2 3/3\nf 1 3 4\nusemtl b\nf 1/-3/9 4/-2/9 2/-1/9\n\
                    usemtl c\nf 2/1 4/2 3/7\n";
        fs::write(&path, text).unwrap();
        let of = "newmtl a\nmap_Kd in/of a.png\nnewmtl b\nKd 0 0 1\nmap_Kd -s 2 4 1 -o 0.5 b.png\n\
                  newmtl c\nmap_Kd in/of a.png\n";
        fs::write(dir.path().join("a.mtl"), of).unwrap();
        fs::create_dir(dir.path().join("in")).unwrap();
        fs::write(dir.path().join("in/of a.png"), "its bytes").unwrap();
        let look = load_coloured(&path).unwrap().look.unwrap();
        let files: Vec<_> = (look.pictures.iter())
            .map(|picture| (&*picture.name, picture.file.as_ref().map(|file| file.len())))
            .collect();
        assert_eq!(files, [("in/of a.png", Some(9)), ("b.png", None)]);
        let (white, blue) = (Some([255; 3]), Some([0, 0, 255]));
        assert_eq!(
            look.colours,
            Colours::Triangles(vec![white, white, blue, white])
        );
        let laid = |on: usize, corners: [[f32; 2]; 3]| {
            let times = [1.0; 3];
            Some(Laid { on, corners, times })
        };
        assert_eq!(
            look.laid,
            [
                laid(0, [[0.0, 1.0], [0.0, 0.75], [1.0, 1.0]]),
                None,
                laid(1, [[0.5, 1.0], [0.5, 0.0], [2.5, 1.0]]),
                None,
            ]
        );
    }

    #[test]
    fn materials_are_looked_for_beside_the_file_alone() {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("own");
        fs::create_dir_all(own.join("in")).unwrap();
        for place in [
            dir.path().join("a.mtl"),
            own.join("b.mtl"),
            own.join("in/c.mtl"),
        ] {
            fs::write(place, "").unwrap();
        }
        assert_eq!(beside(&own, "../a.mtl"), None);
        assert_eq!(
            beside(&own, &dir.path().join("a.mtl").to_string_lossy()),
            None
        );
        assert_eq!(beside(&own, "in\\c.mtl"), Some(own.join("in/c.mtl")));
        for name in [
            "b.mtl",
            "./b.mtl",
            "/else/where/b.mtl",
            "C:\\else\\b.mtl",
            "\\\\host\\share\\b.mtl",
        ] {
            assert_eq!(beside(&own, name), Some(own.join("b.mtl")), "{name}");
        }
    }

    #[test]
    fn a_solid_wound_inside_out_is_turned_round() {
        let inside_out = CUBE.replace("f 1 4 3 2", "f 2 3 4 1").replace(
            "f 5 6 7 8\nf 1 2 6 5\nf 2 3 7 6\nf 3 4 8 7\nf 4 1 5 8",
            "f 8 7 6 5\nf 5 6 2 1\nf 6 7 3 2\nf 7 8 4 3\nf 8 5 1 4",
        );
        let mesh = parse(inside_out.as_bytes()).unwrap();
        assert!(mesh.signed_volume() > 0.0);
    }

    #[test]
    fn texture_and_normal_numbers_and_negative_indices_are_read() {
        let text = "v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvn 0 0 1\nf -3/1/1 -2/1/1 -1/1/1\nv 0 0 1\nf 1//1 2//1 4//1\n";
        let mesh = parse(text.as_bytes()).unwrap();
        assert_eq!(mesh.triangles.len(), 2);
        assert_eq!(mesh.triangles[1], [0, 1, 3]);
    }

    #[test]
    fn lines_end_and_go_on_as_other_programs_write_them() {
        let whole = parse(CUBE.as_bytes()).unwrap();
        for text in [
            CUBE.replace('\n', "\r"),
            CUBE.replace('\n', "\r\n"),
            CUBE.replace("f 1 4 3 2", "f 1 4 \\\n3 \\\n2"),
            CUBE.replace('\n', " # said\n"),
            CUBE.trim_end().to_string(),
        ] {
            assert_eq!(parse(text.as_bytes()).unwrap().triangles, whole.triangles);
        }
        let error = parse(CUBE.replace("f 5 6 7 8", "f 5 \\\n6 x 8").as_bytes()).unwrap_err();
        assert_eq!(
            error.to_string(),
            "line 13: a face corner that is not a number"
        );
    }

    #[test]
    fn a_vertex_no_face_names_does_not_count() {
        let stray = CUBE.replacen("v 0 0 0", "v 900 0 -50\nv 0 0 0", 1);
        let stray: String = (stray.lines())
            .map(|line| match line.strip_prefix("f ") {
                Some(face) => {
                    let corners = face.split(' ').map(|at| at.parse::<u32>().unwrap() + 1);
                    let corners: Vec<String> = corners.map(|at| at.to_string()).collect();
                    format!("f {}\n", corners.join(" "))
                }
                None => format!("{line}\n"),
            })
            .collect();
        let mesh = parse(stray.as_bytes()).unwrap();
        assert_eq!(mesh.bounds(), Some(([0.0; 3], [10.0; 3])));
        assert_eq!(mesh.vertices.len(), 8);
        assert_eq!(mesh.triangles, parse(CUBE.as_bytes()).unwrap().triangles);
    }

    #[test]
    fn a_convex_polygon_is_a_fan_and_a_concave_one_is_refused() {
        let hexagon =
            "v 2 0 0\nv 1 1.7 0\nv -1 1.7 0\nv -2 0 0\nv -1 -1.7 0\nv 1 -1.7 0\nf 1 2 3 4 5 6\n";
        assert_eq!(parse(hexagon.as_bytes()).unwrap().triangles.len(), 4);
        let dart = "v 0 0 0\nv 4 0 0\nv 4 4 0\nv 2 1 0\nv 0 4 0\nf 1 2 3 4 5\n";
        let error = parse(dart.as_bytes()).unwrap_err().to_string();
        assert_eq!(
            error,
            "The file contains polygons with more than 4 vertices."
        );
    }

    #[test]
    fn what_cannot_be_read_says_why() {
        let said = |text: &str| parse(text.as_bytes()).unwrap_err().to_string();
        assert_eq!(
            said("v 0 0 0\n"),
            "This OBJ file couldn't be read because it's empty."
        );
        assert_eq!(
            said("v 0 0 0\nv 1 0 0\nf 1 2\n"),
            "The file contains polygons with less than 2 vertices."
        );
        assert_eq!(
            said("v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 9\n"),
            "The file contains invalid vertex index."
        );
        assert_eq!(
            said("v 0 0 0\nv 1 0 0\nv 0 1 0\nf 0 1 2\n"),
            "line 4: a face names vertex 0"
        );
        assert_eq!(said("v 0 0\n"), "line 1: a vertex without three numbers");
    }
}
