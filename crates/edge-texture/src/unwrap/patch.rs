use std::collections::{HashMap, HashSet};

use edge_mesh::{Mesh, Transform};

use crate::vec3::Vec3;

type Bits = [u32; 3];

/// A place to the last bit; zero is one, whatever its sign.
fn bits(at: [f32; 3]) -> Bits {
    at.map(|c| (c + 0.0).to_bits())
}

fn between(a: Bits, b: Bits) -> Bits {
    let (a, b) = (a.map(f32::from_bits), b.map(f32::from_bits));
    bits(std::array::from_fn(|k| 0.5 * (a[k] + b[k])))
}

/// What is painted of a mesh, as triangles that share their corners
/// (TriangleSelector.cpp `get_facets_strict`): in the order the reference
/// has them, so that what a project says of its pieces and corners, by
/// their numbers, is of the same ones.
#[derive(Clone, Debug, Default)]
pub struct Patch {
    /// In mm, as the part is turned and scaled.
    pub at: Vec<Vec3>,
    /// The mesh's own corner each is; none for one that paint made.
    pub of: Vec<Option<u32>>,
    pub triangles: Vec<[u32; 3]>,
    /// The edges to cut at, as marked, each by its lesser corner first.
    pub(super) seams: HashSet<(u32, u32)>,
    /// The mesh's edge each part of one that paint has cut is on.
    parts: HashMap<(u32, u32), [u32; 2]>,
}

struct Maker<'a> {
    cuts: &'a HashSet<Bits>,
    number: HashMap<Bits, u32>,
    order: Vec<Bits>,
    triangles: Vec<[u32; 3]>,
}

impl Maker<'_> {
    fn cut(&self, a: Bits, b: Bits) -> Option<Bits> {
        let at = between(a, b);
        (at != a && at != b && self.cuts.contains(&at)).then_some(at)
    }

    fn add(&mut self, triangle: [Bits; 3]) {
        let ids = triangle.map(|at| {
            *self.number.entry(at).or_insert_with(|| {
                self.order.push(at);
                self.order.len() as u32 - 1
            })
        });
        self.triangles.push(ids);
    }

    /// Cuts a triangle at the corners others have on its sides
    /// (`get_facets_split_by_tjoints`).
    fn split(&mut self, own: [Bits; 3]) {
        let on: [Option<Bits>; 3] = std::array::from_fn(|k| self.cut(own[k], own[(k + 1) % 3]));
        match on {
            [None, None, None] => self.add(own),
            [Some(a), Some(b), Some(c)] => {
                self.split([own[0], a, c]);
                self.split([a, own[1], b]);
                self.split([b, own[2], c]);
                self.add([a, b, c]);
            }
            _ => {
                let many = on.iter().flatten().count();
                let first = |of: bool| on.iter().position(|cut| cut.is_some() == of).unwrap_or(0);
                // The side before the one that is cut, or is not.
                let i = (first(many == 1) + 2) % 3;
                let (j, k) = ((i + 1) % 3, (i + 2) % 3);
                match (on[i], on[j], on[k]) {
                    (_, Some(cut), None) => {
                        self.split([own[i], own[j], cut]);
                        self.split([cut, own[k], own[i]]);
                    }
                    (Some(a), _, Some(c)) => {
                        self.split([own[i], a, c]);
                        self.split([a, own[j], c]);
                        self.split([own[j], own[k], c]);
                    }
                    _ => self.add(own),
                }
            }
        }
    }
}

impl Patch {
    /// `painted` are the pieces that are painted, `corners` those of all
    /// pieces, painted or not, of the triangles that are cut; `seams` are
    /// edges of the mesh by its corners. `turned` is how the part stands,
    /// without where.
    pub fn new(
        mesh: &Mesh,
        painted: impl IntoIterator<Item = [[f32; 3]; 3]>,
        corners: impl IntoIterator<Item = [f32; 3]>,
        seams: &[[u32; 2]],
        turned: &Transform,
    ) -> Self {
        let cuts: HashSet<Bits> = corners.into_iter().map(bits).collect();
        let mut maker = Maker {
            cuts: &cuts,
            number: HashMap::new(),
            order: Vec::new(),
            triangles: Vec::new(),
        };
        for piece in painted {
            maker.split(piece.map(bits));
        }
        let mut of = vec![None; maker.order.len()];
        for (v, at) in mesh.vertices.iter().enumerate() {
            if let Some(number) = maker.number.get(&bits(*at)) {
                of[*number as usize].get_or_insert(v as u32);
            }
        }
        // An edge of the mesh in the parts paint has cut it in, those that
        // are painted.
        let parted = |ends: [u32; 2]| -> Vec<(u32, u32)> {
            let ends = ends.map(|v| mesh.vertices.get(v as usize).map(|at| bits(*at)));
            let [Some(a), Some(b)] = ends else {
                return Vec::new();
            };
            let (mut parts, mut out) = (vec![(a, b)], Vec::new());
            while let Some((a, b)) = parts.pop() {
                if let Some(middle) = maker.cut(a, b) {
                    parts.extend([(a, middle), (middle, b)]);
                } else if let (Some(a), Some(b)) = (maker.number.get(&a), maker.number.get(&b)) {
                    out.push((*a.min(b), *a.max(b)));
                }
            }
            out
        };
        // A seam on an edge that paint has cut is one in all its parts; in
        // the reference it is a seam no more.
        let cut_at = seams.iter().flat_map(|seam| parted(*seam)).collect();
        let mut parts = HashMap::new();
        if !cuts.is_empty() {
            for t in &mesh.triangles {
                for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                    let on = parted([a.min(b), a.max(b)]);
                    if on.len() > 1 {
                        parts.extend(on.into_iter().map(|part| (part, [a.min(b), a.max(b)])));
                    }
                }
            }
        }
        let world = |at: &Bits| turned.apply(at.map(|c| f64::from(f32::from_bits(c))));
        let mirrored = turned.is_mirrored();
        Self {
            at: maker.order.iter().map(world).collect(),
            of,
            triangles: (maker.triangles.into_iter())
                .map(|[a, b, c]| if mirrored { [a, c, b] } else { [a, b, c] })
                .collect(),
            seams: cut_at,
            parts,
        }
    }

    /// The mesh's edge one of the patch is on; none for one that paint made
    /// within a triangle.
    pub(super) fn edge(&self, a: u32, b: u32) -> Option<[u32; 2]> {
        if let Some(on) = self.parts.get(&(a.min(b), a.max(b))) {
            return Some(*on);
        }
        let (a, b) = (self.of[a as usize]?, self.of[b as usize]?);
        Some([a.min(b), a.max(b)])
    }
}
