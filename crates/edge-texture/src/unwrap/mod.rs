//! A painted surface laid flat: "Unwrap (LSCM)" (TextureDisplacement.cpp
//! `compute_patch_unwrap`). It is cut into pieces along its sharp edges
//! and the seams marked, each piece is flattened with as little stretching
//! as there can be, at its true size, and they are laid beside each other
//! or as a net.

mod lscm;
mod net;
mod patch;
mod pieces;

use edge_mesh::{Mesh, Transform, raycast::Tree};

use crate::vec3::{Vec3, across, cross, dot, length, sub};

pub use net::Island;
pub use patch::Patch;

pub type Place = [f64; 2];

/// Edges sharper than this are cut when nothing else is said
/// (`LSCM_DEFAULT_SEAM_ANGLE_DEG`).
pub const SEAM_ANGLE: f64 = 30.0;

/// A patch laid flat. A corner on a cut is there once for each piece it is
/// on.
#[derive(Clone, Debug, Default)]
pub struct Unwrap {
    /// Where each corner lies, in mm.
    pub places: Vec<Place>,
    /// The patch's own corner each is.
    pub of: Vec<u32>,
    /// The piece each is on.
    pub piece: Vec<u32>,
    pub triangles: Vec<[u32; 3]>,
    /// The patch's own triangle each is.
    pub faces: Vec<u32>,
    /// The middle of each piece's corners, about which it is turned.
    pub centres: Vec<Place>,
    /// Which pieces are flat to begin with: they lie as the reference lays
    /// them, others may lie otherwise.
    pub flat: Vec<bool>,
}

/// A normal's box plane as two ways along it, to the right and down as
/// seen from outside (`box_projection_axes`), squared up to the normal
/// itself.
fn ways(normal: Vec3) -> (Vec3, Vec3) {
    let sign = |c: f64| if c >= 0.0 { 1.0 } else { -1.0 };
    let [x, y, z] = normal.map(f64::abs);
    let right = if x >= y && x >= z {
        [0.0, sign(normal[0]), 0.0]
    } else if y >= z {
        [-sign(normal[1]), 0.0, 0.0]
    } else {
        [sign(normal[2]), 0.0, 0.0]
    };
    let right = crate::vec3::along(right, normal, -dot(right, normal));
    let right = crate::vec3::unit(right).unwrap_or([1.0, 0.0, 0.0]);
    (right, cross(right, normal))
}

/// Puts boxes beside each other on shelves, the highest first, `margin` of
/// the shelf between them; how far each moves (`compute_patch_unwrap`,
/// `compute_connected_net`).
fn shelve(boxes: &[[Place; 2]], margin: f64) -> Vec<Place> {
    let size = |k: usize| -> Place { std::array::from_fn(|i| boxes[k][1][i] - boxes[k][0][i]) };
    let all = 0..boxes.len();
    let area: f64 = all.clone().map(|k| size(k)[0] * size(k)[1]).sum();
    let widest = all.clone().map(|k| size(k)[0]).fold(0.0, f64::max);
    let shelf = widest.max(area.max(0.0).sqrt() * 1.4);
    let margin = margin * shelf;
    let mut order: Vec<usize> = all.collect();
    order.sort_by(|a, b| size(*b)[1].total_cmp(&size(*a)[1]));
    let mut shift = vec![[0.0; 2]; boxes.len()];
    let (mut x, mut y, mut high) = (0.0, 0.0, 0.0_f64);
    for k in order {
        let [wide, tall] = size(k);
        if x > 0.0 && x + wide > shelf {
            (x, y, high) = (0.0, y + high + margin, 0.0);
        }
        shift[k] = [x - boxes[k][0][0], y - boxes[k][0][1]];
        x += wide + margin;
        high = high.max(tall);
    }
    shift
}

fn box_of(places: impl Iterator<Item = Place>) -> [Place; 2] {
    let none = [[f64::INFINITY; 2], [f64::NEG_INFINITY; 2]];
    places.fold(none, |[low, high], at| {
        [
            std::array::from_fn(|k| low[k].min(at[k])),
            std::array::from_fn(|k| high[k].max(at[k])),
        ]
    })
}

impl Unwrap {
    /// None when it was called off. `angle` in degrees; where seams are
    /// marked they alone cut.
    pub fn of(patch: &Patch, angle: f64, stop: &(dyn Fn() -> bool + Sync)) -> Option<Self> {
        let angle = if patch.seams.is_empty() { angle } else { 180.0 };
        let pieces = pieces::pieces(patch, angle);
        let mut out = Self::default();
        let mut boxes = Vec::new();
        let mut local = vec![u32::MAX; patch.at.len()];
        for (piece, faces) in pieces.iter().enumerate() {
            let first = out.places.len();
            let (mut at, mut triangles) = (Vec::new(), Vec::new());
            for face in faces {
                let ids = patch.triangles[*face as usize].map(|v| {
                    if local[v as usize] == u32::MAX {
                        local[v as usize] = at.len() as u32;
                        at.push(patch.at[v as usize]);
                        out.of.push(v);
                    }
                    local[v as usize]
                });
                triangles.push(ids);
            }
            for v in &out.of[first..] {
                local[*v as usize] = u32::MAX;
            }
            let (places, flat) = flatten(&at, &triangles, stop)?;
            boxes.push(box_of(places.iter().copied()));
            out.piece.extend(places.iter().map(|_| piece as u32));
            out.places.extend(places);
            out.triangles
                .extend((triangles.iter()).map(|t| t.map(|v| v + first as u32)));
            out.faces.extend(faces);
            out.flat.push(flat);
        }
        let shift = shelve(&boxes, 0.0);
        out.centres = vec![[0.0; 2]; pieces.len()];
        let mut many = vec![0.0; pieces.len()];
        for (at, piece) in out.places.iter_mut().zip(&out.piece) {
            let piece = *piece as usize;
            for k in 0..2 {
                at[k] += shift[piece][k];
                out.centres[piece][k] += at[k];
            }
            many[piece] += 1.0;
        }
        for (centre, many) in out.centres.iter_mut().zip(many) {
            *centre = centre.map(|c| c / many);
        }
        Some(out)
    }

    pub fn pieces(&self) -> usize {
        self.centres.len()
    }

    /// How much larger the triangles of each piece are than on the surface,
    /// as a power of two, against the one in the middle of all
    /// (`compute_uv_editor_distortion_colors`).
    pub fn stretch(&self, patch: &Patch) -> Vec<f64> {
        let mut each: Vec<f64> = Vec::with_capacity(self.triangles.len());
        for (t, face) in self.triangles.iter().zip(&self.faces) {
            let own = patch.triangles[*face as usize].map(|v| patch.at[v as usize]);
            let [a, b, c] = t.map(|v| self.places[v as usize]);
            let is = ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs();
            let was = length(across(own));
            each.push(match is > 2e-12 && was > 2e-12 {
                true => (is / was).log2(),
                false => 0.0,
            });
        }
        let mut sorted = each.clone();
        sorted.sort_unstable_by(f64::total_cmp);
        let middle = sorted.get(sorted.len() / 2).copied().unwrap_or(0.0);
        let mut sum = vec![(0.0, 0.0); self.pieces()];
        for (t, own) in self.triangles.iter().zip(each) {
            let (sum, many) = &mut sum[self.piece[t[0] as usize] as usize];
            *sum += own - middle;
            *many += 1.0;
        }
        (sum.into_iter())
            .map(|(sum, many)| if many > 0.0 { sum / many } else { 0.0 })
            .collect()
    }

    /// The corner's place, on the piece as `islands` lay it.
    fn laid(&self, corner: u32, islands: &[Island]) -> Place {
        let piece = self.piece[corner as usize] as usize;
        let place = self.places[corner as usize];
        match islands.get(piece) {
            Some(island) => island.lay(place, self.centres[piece]),
            None => place,
        }
    }

    /// Moves done by hand to single corners (`apply_lscm_uv_overrides`):
    /// a number below zero is one corner of this unwrap, others a corner of
    /// the mesh, wherever it is.
    pub fn moved(&mut self, patch: &Patch, moves: &[(i64, Place)]) {
        for (of, at) in moves.iter().filter(|(of, _)| *of >= 0) {
            for (place, own) in self.places.iter_mut().zip(&self.of) {
                if patch.of[*own as usize].is_some_and(|v| i64::from(v) == *of) {
                    *place = *at;
                }
            }
        }
        for (of, at) in moves.iter().filter(|(of, _)| *of < 0) {
            if let Some(place) = usize::try_from(-of - 1)
                .ok()
                .and_then(|k| self.places.get_mut(k))
            {
                *place = *at;
            }
        }
    }
}

/// A piece's corners laid flat, and whether it was flat to begin with. To
/// the right and down as it is seen from outside, as an image is; the
/// reference has those of a curved piece mirrored, and turned as it comes.
fn flatten(
    at: &[Vec3],
    triangles: &[[u32; 3]],
    stop: &(dyn Fn() -> bool + Sync),
) -> Option<(Vec<Place>, bool)> {
    let corners = |t: &[u32; 3]| t.map(|v| at[v as usize]);
    let sum = (triangles.iter()).fold([0.0; 3], |sum, t| crate::vec3::add(sum, across(corners(t))));
    let normal = crate::vec3::unit(sum).unwrap_or([0.0, 0.0, 1.0]);
    let (right, down) = ways(normal);
    let onto = |p: &Vec3| [dot(*p, right), dot(*p, down)];
    let seen: Vec<Place> = at.iter().map(onto).collect();
    // About a degree.
    let flat = triangles.iter().all(|t| {
        crate::vec3::unit(across(corners(t))).is_none_or(|own| dot(own, normal) >= 0.9998)
    });
    if flat {
        return Some((seen, true));
    }
    let mut places = match pieces::is_disk(at.len(), triangles) {
        true => lscm::flatten(at, triangles, &seen, stop)?.unwrap_or(seen),
        false => seen,
    };
    // To the size it has: a tile is as large on each piece.
    let true_area: f64 = triangles.iter().map(|t| length(across(corners(t)))).sum();
    let area: f64 = (triangles.iter())
        .map(|t| {
            let [a, b, c] = t.map(|v| places[v as usize]);
            ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs()
        })
        .sum();
    if area > 0.0 && true_area > 0.0 {
        let scale = (true_area / area).sqrt();
        places.iter_mut().for_each(|p| *p = p.map(|c| c * scale));
    }
    Some((places, false))
}

/// An unwrap to be asked where a place on the surface lies
/// (`compute_lscm_corner_uvs`).
#[derive(Debug)]
pub struct Sheet {
    tree: Tree,
    corners: Vec<[Vec3; 3]>,
    places: Vec<[Place; 3]>,
    piece: Vec<u32>,
    /// From the scene, about the part, to how the part was unwrapped.
    from: Transform,
}

/// Itself and no other.
impl PartialEq for Sheet {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl Sheet {
    pub fn new(patch: &Patch, unwrap: &Unwrap, islands: &[Island], from: Transform) -> Self {
        let mut soup = Mesh::default();
        let mut corners = Vec::with_capacity(unwrap.triangles.len());
        for face in &unwrap.faces {
            let own = patch.triangles[*face as usize].map(|v| patch.at[v as usize]);
            let first = soup.vertices.len() as u32;
            soup.vertices
                .extend(own.map(|corner| corner.map(|c| c as f32)));
            soup.triangles.push([first, first + 1, first + 2]);
            corners.push(own);
        }
        Self {
            tree: Tree::new(&soup),
            corners,
            places: (unwrap.triangles.iter())
                .map(|t| t.map(|v| unwrap.laid(v, islands)))
                .collect(),
            piece: (unwrap.triangles.iter())
                .map(|t| unwrap.piece[t[0] as usize])
                .collect(),
            from,
        }
    }

    /// Where a place of the scene lies. One on a cut is taken for the
    /// first of its pieces, so that the whole cut is.
    pub(crate) fn place(&self, at: Vec3) -> Option<Place> {
        /// What is as near as the nearest.
        const SAME: f64 = 1e-3;
        let at = self.from.apply(at);
        let (nearest, one, _) = self.tree.closest_point(at)?;
        let reach = length(sub(nearest, at)) + SAME;
        let found = (self.tree.within(at, reach).into_iter())
            .min_by_key(|t| (self.piece[*t], *t))
            .filter(|t| self.piece[*t] < self.piece[one])
            .unwrap_or(one);
        let ([a, b, c], places) = (self.corners[found], self.places[found]);
        let (along, up, to) = (sub(b, a), sub(c, a), sub(at, a));
        let (d00, d01, d11) = (dot(along, along), dot(along, up), dot(up, up));
        let (d20, d21) = (dot(to, along), dot(to, up));
        let whole = d00 * d11 - d01 * d01;
        let (v, w) = match whole.abs() > 1e-20 {
            true => (
                (d11 * d20 - d01 * d21) / whole,
                (d00 * d21 - d01 * d20) / whole,
            ),
            false => (1.0 / 3.0, 1.0 / 3.0),
        };
        Some(std::array::from_fn(|k| {
            places[0][k] * (1.0 - v - w) + places[1][k] * v + places[2][k] * w
        }))
    }
}

#[cfg(test)]
mod tests;
