//! The pictures the files are shown by: a 3MF's own, and one drawn for a
//! mesh (Utils/MeshThumbnail.cpp). Drawn by a small renderer of its own, on
//! whatever thread asks: neither the window nor its picture code is in it,
//! so nothing waits for it.
//!
//! They are made when they are first looked at, not by the scan as in the
//! reference, and kept in the data folder up to a limit.

use std::{
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    time::{Duration, SystemTime},
};

use edge_mesh::Mesh;
use edge_outline::picture::Picture;

use crate::index::{Entry, Index};

/// The covers' place under the data folder.
const COVERS: &str = "library/covers";
/// How long a side of a drawn cover is.
const SIDE: usize = 320;
/// The largest files drawn: a picture on a card is not worth reading more
/// (`MeshLimits`, `step_limits`; a STEP file is cut into triangles first).
const MOST_MESH: u64 = 256 << 20;
const MOST_STEP: u64 = 64 << 20;
/// The colour of a drawn model: a cool grey that stands on dark and light.
const GREY: [f64; 3] = [150.0, 172.0, 184.0];

/// Draws `mesh` from the front right and a little above, on nothing, `side`
/// by `side` (`render_rgba`). None for a mesh without a size.
pub fn draw(mesh: &Mesh, side: usize) -> Option<Picture> {
    const OVER: usize = 2; // drawn larger and averaged, for smooth edges
    let (turn, tilt) = ((-35_f64).to_radians(), 30_f64.to_radians());
    let ((st, ct), (sp, cp)) = (turn.sin_cos(), tilt.sin_cos());
    // To the right, up, and away from the eye.
    let view = [
        [ct, -st, 0.0],
        [st * sp, ct * sp, cp],
        [st * cp, ct * cp, -sp],
    ];
    let seen: Vec<[f64; 3]> = (mesh.vertices.iter())
        .map(|at| view.map(|row| (0..3).map(|axis| row[axis] * f64::from(at[axis])).sum()))
        .collect();
    let (mut low, mut high) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for corner in mesh.triangles.iter().flatten() {
        let at = seen.get(*corner as usize)?;
        for axis in 0..2 {
            low[axis] = low[axis].min(at[axis]);
            high[axis] = high[axis].max(at[axis]);
        }
    }
    let span = (high[0] - low[0]).max(high[1] - low[1]);
    if !(span > 0.0 && span.is_finite()) {
        return None;
    }
    let wide = side * OVER;
    let scale = wide as f64 * 0.96 / span;
    let middle = [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0];
    let half = wide as f64 / 2.0;
    let light = {
        let to: [f64; 3] = [-0.45, 0.65, -0.62];
        let long = to.iter().map(|one| one * one).sum::<f64>().sqrt();
        to.map(|one| one / long)
    };
    let mut depth = vec![f32::INFINITY; wide * wide];
    // How light each point is; 0 where nothing is.
    let mut lit = vec![0_u8; wide * wide];
    for triangle in &mesh.triangles {
        let [a, b, c] = triangle.map(|corner| {
            let at = seen[corner as usize];
            [
                (at[0] - middle[0]) * scale + half,
                half - (at[1] - middle[1]) * scale,
                at[2] * scale,
            ]
        });
        let (u, v) = (
            [b[0] - a[0], a[1] - b[1], b[2] - a[2]],
            [c[0] - a[0], a[1] - c[1], c[2] - a[2]],
        );
        let normal = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let long = normal.iter().map(|one| one * one).sum::<f64>().sqrt();
        let area = -normal[2];
        if !(long > 0.0 && area.abs() > 1e-12) {
            continue;
        }
        // Toward the eye, whichever way round the file has it.
        let to = if normal[2] > 0.0 {
            -1.0 / long
        } else {
            1.0 / long
        };
        let shine: f64 = (0..3).map(|axis| normal[axis] * to * light[axis]).sum();
        let level = 0.18 + 0.72 * shine.max(0.0) - 0.14 * normal[2] * to;
        let level = (1.0 + level.min(1.0) * 254.0).round() as u8;

        let edge = |axis: usize| {
            let low = a[axis].min(b[axis]).min(c[axis]).floor().max(0.0);
            let high = a[axis]
                .max(b[axis])
                .max(c[axis])
                .ceil()
                .min((wide - 1) as f64);
            low as usize..=high.max(0.0) as usize
        };
        for y in edge(1) {
            let down = y as f64 + 0.5;
            for x in edge(0) {
                let right = x as f64 + 0.5;
                let part = |p: [f64; 3], q: [f64; 3]| {
                    ((p[0] - right) * (q[1] - down) - (q[0] - right) * (p[1] - down)) / area
                };
                let (of_a, of_b) = (part(b, c), part(c, a));
                let of_c = 1.0 - of_a - of_b;
                if of_a < 0.0 || of_b < 0.0 || of_c < 0.0 {
                    continue;
                }
                let away = (of_a * a[2] + of_b * b[2] + of_c * c[2]) as f32;
                let at = y * wide + x;
                if away < depth[at] {
                    (depth[at], lit[at]) = (away, level);
                }
            }
        }
    }
    let mut rgba = Vec::with_capacity(side * side * 4);
    for y in 0..side {
        for x in 0..side {
            let (mut sum, mut seen) = ([0.0; 3], 0);
            for at in 0..OVER * OVER {
                let level = lit[(y * OVER + at / OVER) * wide + x * OVER + at % OVER];
                if level > 0 {
                    seen += 1;
                    for (sum, grey) in sum.iter_mut().zip(GREY) {
                        *sum += (grey * (0.35 + 0.9 * f64::from(level) / 255.0)).min(255.0);
                    }
                }
            }
            rgba.extend(sum.map(|sum| (sum / f64::from(seen.max(1))).round() as u8));
            rgba.push((255 * seen / (OVER * OVER) as i32) as u8);
        }
    }
    Picture::new(side, side, rgba)
}

/// Makes the cover of the file at `path`, of the type `kind`: a PNG or a
/// JPEG; none for one that has none and cannot be drawn. `stop` ends the
/// work on a STEP file.
pub fn cover(path: &Path, kind: &str, stop: &AtomicBool) -> Option<Vec<u8>> {
    if kind == "3mf" {
        return edge_3mf::cover_of(path, None).ok()?;
    }
    let most = if kind == "step" { MOST_STEP } else { MOST_MESH };
    if std::fs::metadata(path).ok()?.len() > most {
        return None;
    }
    let mesh = match kind {
        "stl" => edge_mesh::stl::load(path).ok()?,
        "obj" => edge_mesh::obj::load(path).ok()?,
        "amf" => {
            let objects = edge_3mf::load_amf(path).ok()?.objects;
            together((objects.iter()).flat_map(|object| {
                // Where the file puts it, or where it was drawn.
                let place = object.instances.first().map(|instance| instance.transform);
                object.parts.iter().map(move |part| {
                    let to = place.map_or(part.transform, |place| part.transform.then(&place));
                    let mut mesh = Mesh::clone(&part.mesh);
                    for vertex in &mut mesh.vertices {
                        *vertex = to.apply(vertex.map(f64::from)).map(|at| at as f32);
                    }
                    mesh
                })
            }))
        }
        "step" => {
            // As fine as a card shows: a hundredth of what is cut for
            // printing takes as little time.
            let fine = edge_step::Fineness {
                linear: 0.1,
                angular: 0.5,
            };
            let parts = (edge_step::StepFile::open(path).ok()?)
                .parts_until(fine, false, stop)
                .ok()?;
            together(parts.into_iter().map(|part| part.mesh))
        }
        _ => return None,
    };
    draw(&mesh, SIDE)?.png()
}

fn together(meshes: impl Iterator<Item = Mesh>) -> Mesh {
    let mut out = Mesh {
        vertices: Vec::new(),
        triangles: Vec::new(),
    };
    for mesh in meshes {
        let from = out.vertices.len() as u32;
        out.vertices.extend(mesh.vertices);
        out.triangles
            .extend((mesh.triangles.iter()).map(|corners| corners.map(|corner| corner + from)));
    }
    out
}

/// The covers kept in the data folder.
#[derive(Clone, Debug)]
pub struct Covers {
    dir: PathBuf,
    /// The most bytes of them all.
    most: u64,
}

impl Covers {
    pub fn new(data: &Path, most: u64) -> Self {
        Self {
            dir: data.join(COVERS),
            most,
        }
    }

    /// By the file's path, length and date: a changed file has another.
    fn name(entry: &Entry) -> String {
        format!("{}-{:x}-{:x}", entry.id(), entry.bytes, entry.changed)
    }

    /// The cover kept of a file, empty for one known to have none; none when
    /// it was not made yet.
    pub fn kept(&self, entry: &Entry) -> Option<Vec<u8>> {
        /// How exactly is known when a cover was last looked at.
        const DAY: Duration = Duration::from_secs(86_400);
        let path = self.dir.join(Self::name(entry));
        let picture = std::fs::read(&path).ok()?;
        let old = (std::fs::metadata(&path)
            .and_then(|facts| facts.modified())
            .ok())
        .and_then(|at| at.elapsed().ok())
        .is_some_and(|age| age > DAY);
        if old && let Ok(file) = std::fs::File::options().append(true).open(&path) {
            let _ = file.set_modified(SystemTime::now());
        }
        Some(picture)
    }

    /// Keeps the cover of a file; an empty one says it has none.
    pub fn keep(&self, entry: &Entry, picture: &[u8]) -> Result<(), String> {
        edge_config::user::write_whole(&self.dir.join(Self::name(entry)), picture)
            .map_err(|error| error.to_string())
    }

    /// Takes away the covers of files no longer in `index`, and those not
    /// looked at for longest while all together are over the limit.
    pub fn tidy(&self, index: &Index) {
        let names: std::collections::HashSet<String> =
            index.entries.iter().map(Self::name).collect();
        let mut kept = Vec::new();
        for found in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let Ok(facts) = found.metadata() else {
                continue;
            };
            if (found.file_name().to_str()).is_some_and(|name| names.contains(name)) {
                let at = facts.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                kept.push((at, facts.len(), found.path()));
            } else if facts.is_file() {
                let _ = std::fs::remove_file(found.path());
            }
        }
        kept.sort();
        let mut all: u64 = kept.iter().map(|(_, bytes, _)| bytes).sum();
        for (_, bytes, path) in kept {
            if all <= self.most {
                break;
            }
            if std::fs::remove_file(path).is_ok() {
                all -= bytes;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box from 0 to the size given.
    fn block(size: [f32; 3]) -> Mesh {
        let corner = |at: usize| [(at & 1) as f32, (at >> 1 & 1) as f32, (at >> 2) as f32];
        let sides = [
            [0, 2, 1],
            [1, 2, 3],
            [4, 5, 6],
            [5, 7, 6],
            [0, 1, 4],
            [1, 5, 4],
            [2, 6, 3],
            [3, 6, 7],
            [0, 4, 2],
            [2, 4, 6],
            [1, 3, 5],
            [3, 7, 5],
        ];
        Mesh {
            vertices: (0..8)
                .map(|at| {
                    let at = corner(at);
                    [at[0] * size[0], at[1] * size[1], at[2] * size[2]]
                })
                .collect(),
            triangles: sides.to_vec(),
        }
    }

    fn points(picture: &Picture) -> Vec<[u8; 4]> {
        picture.rgba().as_chunks::<4>().0.to_vec()
    }

    #[test]
    fn a_box_is_drawn_from_the_front_right_and_above() {
        let picture = draw(&block([10.0; 3]), 64).unwrap();
        let at = |x: usize, y: usize| points(&picture)[y * 64 + x];
        // Nothing round it, and its three sides each in a light of its own:
        // the top the lightest, and the right side the darkest.
        assert_eq!((at(0, 0)[3], at(63, 63)[3]), (0, 0));
        let (top, left, right) = (at(32, 12), at(20, 42), at(46, 42));
        assert!([top, left, right].iter().all(|point| point[3] == 255));
        assert!(
            top[1] > left[1] && left[1] > right[1],
            "{top:?} {left:?} {right:?}"
        );
        // The same whichever way round its triangles are.
        let mut turned = block([10.0; 3]);
        for triangle in &mut turned.triangles {
            triangle.swap(0, 1);
        }
        assert!(draw(&turned, 64).unwrap() == picture);
        // A long one fills the picture from side to side.
        let long = draw(&block([100.0, 1.0, 1.0]), 64).unwrap();
        let columns: Vec<usize> = (points(&long).into_iter().enumerate())
            .filter(|(_, point)| point[3] > 0)
            .map(|(at, _)| at % 64)
            .collect();
        assert!(*columns.iter().min().unwrap() <= 3 && *columns.iter().max().unwrap() >= 60);
    }

    #[test]
    fn what_has_no_size_is_not_drawn() {
        assert!(draw(&block([0.0; 3]), 8).is_none());
        assert!(draw(&together(std::iter::empty()), 8).is_none());
        let mut odd = block([1.0; 3]);
        odd.vertices[0][0] = f32::NAN;
        let _ = draw(&odd, 8);
        odd.vertices[0][0] = f32::INFINITY;
        assert!(draw(&odd, 8).is_none());
        odd.triangles[0][0] = 99;
        assert!(draw(&odd, 8).is_none());
    }

    #[test]
    fn covers_are_kept_up_to_a_limit() {
        let data = tempfile::tempdir().unwrap();
        let covers = Covers::new(data.path(), 25);
        let entry = |name: &str| Entry {
            path: format!("/m/{name}.stl"),
            ..Entry::default()
        };
        let index = Index {
            entries: ["a", "b", "c", "d"].map(entry).into(),
            ..Index::default()
        };
        assert_eq!(covers.kept(&index.entries[0]), None);
        for (at, entry) in index.entries.iter().enumerate() {
            covers.keep(entry, &[7; 10]).unwrap();
            let path = covers.dir.join(Covers::name(entry));
            let file = std::fs::File::options().append(true).open(path).unwrap();
            file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(at as u64))
                .unwrap();
        }
        // Looked at, the oldest is the newest; the next two have to go.
        assert_eq!(covers.kept(&index.entries[0]).unwrap(), [7; 10]);
        covers.tidy(&index);
        let left: Vec<bool> = index
            .entries
            .iter()
            .map(|entry| covers.kept(entry).is_some())
            .collect();
        assert_eq!(left, [true, false, false, true]);
        // A changed file, or one that is gone, has none.
        let changed = Entry {
            bytes: 1,
            ..entry("a")
        };
        assert_eq!(covers.kept(&changed), None);
        covers.tidy(&Index {
            entries: vec![changed],
            ..Index::default()
        });
        assert_eq!(std::fs::read_dir(&covers.dir).unwrap().count(), 0);
    }
}
