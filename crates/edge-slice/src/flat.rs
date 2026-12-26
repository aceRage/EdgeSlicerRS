//! Which edges of a mesh lie inside a flat face.
//!
//! A flat face is usually several triangles, and a cutting plane that
//! crosses an edge between two of them puts a point on the outline that
//! is no corner of the model. The reference leaves those points out
//! (TriangleMeshSlicer.cpp `coplanar_edges` and
//! `chain_lines_by_triangle_connectivity`: "Skip only junctions
//! introduced by triangulating one planar face"), and so does every
//! cut made here; [`flat_edges`] is its test of an edge.

use edge_mesh::Mesh;
use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::hash_map::Entry;

/// How far, in mm, a triangle's far corner may be from its neighbour's
/// plane for the two to count as one face: one coordinate unit
/// (`plane_distance_tolerance = SCALING_FACTOR`).
const PLANE_DISTANCE_TOLERANCE: f64 = 0.000_001;

/// An edge's key, as the slicer keys the points it cuts on it.
pub(crate) fn edge_key(a: u32, b: u32) -> u64 {
    let (low, high) = if a < b { (a, b) } else { (b, a) };
    u64::from(low) << 32 | u64::from(high)
}

/// Whether two triangles that share an edge are one flat face: they lie in
/// one plane and face the same way. Each is given by its corners, in mm, and
/// the one of them that is off the shared edge.
pub fn one_face(
    (first, off_1): ([[f64; 3]; 3], [f64; 3]),
    (second, off_2): ([[f64; 3]; 3], [f64; 3]),
) -> bool {
    let minus = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    // A triangle's unit normal; none for a triangle of no area.
    let normal = |[a, b, c]: [[f64; 3]; 3]| -> Option<[f64; 3]> {
        let (u, v) = (minus(b, a), minus(c, a));
        let normal = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let length = dot(normal, normal).sqrt();
        (length > 0.0).then(|| normal.map(|part| part / length))
    };
    let (Some(normal_1), Some(normal_2)) = (normal(first), normal(second)) else {
        return false;
    };
    dot(normal_1, normal_2) > 0.0
        && dot(normal_1, minus(off_2, first[0])).abs() <= PLANE_DISTANCE_TOLERANCE
        && dot(normal_2, minus(off_1, second[0])).abs() <= PLANE_DISTANCE_TOLERANCE
}

/// Marks the name of a pair of triangles ([`Edges::name`]) apart from an
/// edge's key, whose lesser corner stands here; no mesh has that many.
const PAIR: u64 = 1 << 63;

/// What the slicer has to know of a mesh's edges.
#[derive(Default)]
pub(crate) struct Edges {
    /// The edges inside a flat face, by name.
    flat: FxHashSet<u64>,
    /// The name of an edge of more than two triangles, for each of them:
    /// by the edge's key and the triangle.
    paired: FxHashMap<(u64, u32), u64>,
    /// The key of the edge each pair of `paired` is of, by its number.
    pairs: Vec<u64>,
}

impl Edges {
    /// What the edge `key` is called where `triangle` meets it: its key,
    /// or where shells touch and more than two triangles share it, a name
    /// it has for this triangle and one other alone, the one an outline
    /// goes on in. Every pair is asked by itself whether it is flat, so a
    /// point is left out only where the outline does go straight on.
    #[inline]
    pub(crate) fn name(&self, key: u64, triangle: u32) -> u64 {
        if self.paired.is_empty() {
            return key;
        }
        (self.paired.get(&(key, triangle)).copied()).unwrap_or(key)
    }

    /// The key of the edge of that name.
    pub(crate) fn key(&self, name: u64) -> u64 {
        match name & PAIR {
            0 => name,
            _ => self.pairs[(name & !PAIR) as usize],
        }
    }

    /// The edges inside a flat face, by name.
    pub(crate) fn flat(&self) -> &FxHashSet<u64> {
        &self.flat
    }

    /// Whether the edge of that name lies inside a flat face.
    #[inline]
    pub(crate) fn is_flat(&self, name: u64) -> bool {
        self.flat.contains(&name)
    }
}

/// The edges whose two triangles lie in one plane, facing the same way.
pub(crate) fn flat_edges(mesh: &Mesh) -> Edges {
    flat_edges_by(mesh, |vertex| mesh.vertices[vertex as usize].map(f64::from))
}

/// [`flat_edges`], with each corner where `corner` puts it, in mm.
pub(crate) fn flat_edges_by(mesh: &Mesh, corner: impl Fn(u32) -> [f64; 3]) -> Edges {
    let corner = &corner;
    // Two triangles that share an edge, each with its corner off it.
    let same = |one: (u32, u32), other: (u32, u32)| {
        let [one, other] = [one, other].map(|(face, off)| {
            let corners = mesh.triangles[face as usize].map(corner);
            (corners, corner(off))
        });
        one_face(one, other)
    };
    // The first triangle met on each edge, with its corner off the edge,
    // and whether a second has been met.
    let mut first: FxHashMap<u64, ((u32, u32), bool)> = FxHashMap::default();
    let mut edges = Edges::default();
    let mut crowded: FxHashSet<u64> = FxHashSet::default();
    for (face, ids) in (0u32..).zip(&mesh.triangles) {
        for side in 0..3 {
            let key = edge_key(ids[side], ids[(side + 1) % 3]);
            let this = (face, ids[(side + 2) % 3]);
            match first.entry(key) {
                Entry::Vacant(free) => {
                    free.insert((this, false));
                }
                Entry::Occupied(mut met) => match met.get_mut() {
                    (_, true) => {
                        crowded.insert(key);
                    }
                    (other, second) => {
                        *second = true;
                        if same(*other, this) {
                            edges.flat.insert(key);
                        }
                    }
                },
            }
        }
    }
    if !crowded.is_empty() {
        pair(mesh, &crowded, same, &mut edges);
    }
    edges
}

/// Shares out the triangles of each edge of `crowded`, which has more than
/// two, in pairs that run along it opposite ways, as the reference does
/// when it numbers the edges (TriangleMesh.cpp `its_face_edge_ids_impl`,
/// whose number "is a unique common edge id" of two triangles and no
/// more): the first triangle left with the first after it that runs the
/// other way. An outline that comes in through one of them goes on in the
/// other, and whichever they are, what the outlines enclose together is
/// the same.
///
/// The reference sorts the triangles of an edge in an order of its
/// library's own making; here they stand in the mesh's. Where as many do
/// not run one way as the other, it pairs what is left whichever way it
/// runs, or gives it a number to itself, and has open outlines there.
/// Here such an edge keeps its own name for all its triangles, so any of
/// them goes on in any other, and it is never taken for flat.
fn pair(
    mesh: &Mesh,
    crowded: &FxHashSet<u64>,
    same: impl Fn((u32, u32), (u32, u32)) -> bool,
    edges: &mut Edges,
) {
    /// A triangle on an edge, with its corner off it, and which way it
    /// runs along it.
    type Side = ((u32, u32), bool);
    // The edges as they are met, so that the names are the same each time.
    let mut order: Vec<u64> = Vec::new();
    let mut sides: FxHashMap<u64, Vec<Side>> = FxHashMap::default();
    for (face, ids) in (0u32..).zip(&mesh.triangles) {
        for side in 0..3 {
            let (from, to) = (ids[side], ids[(side + 1) % 3]);
            let key = edge_key(from, to);
            if crowded.contains(&key) {
                let of = sides.entry(key).or_default();
                if of.is_empty() {
                    order.push(key);
                }
                of.push(((face, ids[(side + 2) % 3]), from < to));
            }
        }
    }
    for key in order {
        edges.flat.remove(&key);
        let mut left = std::mem::take(sides.get_mut(&key).expect("met above"));
        let up = left.iter().filter(|(_, up)| *up).count();
        // A triangle of no area may run along an edge and back.
        let twice = left.windows(2).any(|two| two[0].0.0 == two[1].0.0);
        if twice || 2 * up != left.len() {
            continue;
        }
        while !left.is_empty() {
            let (one, up) = left.remove(0);
            let at = (left.iter().position(|&(_, other)| other != up))
                .expect("as many run one way as the other");
            let (other, _) = left.remove(at);
            let name = PAIR | edges.pairs.len() as u64;
            edges.pairs.push(key);
            edges.paired.insert((key, one.0), name);
            edges.paired.insert((key, other.0), name);
            if same(one, other) {
                edges.flat.insert(name);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use edge_geom::{Point2, scaled};
    use edge_mesh::Triangle;
    use edge_mesh::primitives::cuboid;

    use super::*;

    /// A round post of so many sides standing on the bed, as a modeller
    /// writes one: each side two triangles, each end a fan about its
    /// middle. With it, its corners as the mesh has them.
    fn post(sides: usize, radius: f64, height: f32) -> (Vec<Triangle>, Vec<[f32; 2]>) {
        let (cx, cy) = (135.5, 136.0);
        let corners: Vec<[f32; 2]> = (0..sides)
            .map(|i| {
                let turn = std::f64::consts::TAU * i as f64 / sides as f64;
                [
                    (cx + radius * turn.cos()) as f32,
                    (cy + radius * turn.sin()) as f32,
                ]
            })
            .collect();
        let (middle, at) = ([cx as f32, cy as f32], |p: [f32; 2], z: f32| {
            [p[0], p[1], z]
        });
        let mut soup = Vec::new();
        for i in 0..sides {
            let (a, b) = (corners[i], corners[(i + 1) % sides]);
            soup.push([at(a, 0.0), at(b, 0.0), at(b, height)]);
            soup.push([at(a, 0.0), at(b, height), at(a, height)]);
            soup.push([at(middle, 0.0), at(b, 0.0), at(a, 0.0)]);
            soup.push([at(middle, height), at(a, height), at(b, height)]);
        }
        (soup, corners)
    }

    /// The contour's points, turned to start at the one nearest `first`.
    fn from_nearest(points: &[Point2], first: Point2) -> Vec<Point2> {
        let far = |p: &Point2| (p.x - first.x).abs() + (p.y - first.y).abs();
        let start = (0..points.len()).min_by_key(|&i| far(&points[i])).unwrap();
        let mut turned = points.to_vec();
        turned.rotate_left(start);
        turned
    }

    #[test]
    fn the_diagonals_of_a_boxes_faces_are_flat_and_its_edges_are_not() {
        let mesh = Mesh::from_triangle_soup(cuboid([0.0; 3], [10.0, 20.0, 30.0]));
        let flat = flat_edges(&mesh);
        // Six faces, a diagonal each.
        assert_eq!(flat.flat.len(), 6);
        // Each joins two corners that differ along two axes.
        for key in &flat.flat {
            let (a, b) = ((key >> 32) as usize, (key & 0xffff_ffff) as usize);
            let differing = (0..3)
                .filter(|&axis| mesh.vertices[a][axis] != mesh.vertices[b][axis])
                .count();
            assert_eq!(differing, 2);
        }
    }

    #[test]
    fn a_box_is_cut_into_its_four_corners_without_the_crossings() {
        let mesh = Mesh::from_triangle_soup(cuboid([0.0; 3], [10.0, 20.0, 30.0]));
        let planes = [0.1, 7.3, 15.0, 29.9];
        // Each plane crosses the diagonal of all four upright faces,
        // and none of those crossings is a point of the outline.
        for layer in crate::slice(&mesh, &planes) {
            assert_eq!(layer.polygons.len(), 1);
            assert_eq!(layer.polygons[0].points.len(), 4);
            assert!((layer.polygons[0].signed_area_mm2() - 200.0).abs() < 1e-9);
            assert_eq!(layer.open_chains, 0);
        }
    }

    #[test]
    fn a_round_post_is_cut_into_its_own_corners() {
        let (soup, corners) = post(64, 10.0, 10.0);
        let mesh = Mesh::from_triangle_soup(soup);
        let expected: Vec<Point2> = corners
            .iter()
            .map(|c| Point2::from_mm(c[0].into(), c[1].into()))
            .collect();
        // The last plane passes through the corners at the top.
        for layer in crate::slice(&mesh, &[0.1, 3.7, 9.9, 10.0]) {
            assert_eq!(layer.open_chains, 0, "z = {}", layer.z);
            assert_eq!(layer.polygons.len(), 1, "z = {}", layer.z);
            let points = from_nearest(&layer.polygons[0].points, expected[0]);
            assert_eq!(points, expected, "z = {}", layer.z);
        }
    }

    #[test]
    fn a_corner_the_plane_passes_through_is_kept_wherever_the_contour_starts() {
        // A contour starts at the first triangle the plane crosses, so
        // each triangle is put first in turn: among them the ones whose
        // first crossing is on a face's diagonal, at the corner itself
        // when the plane is level with the top.
        let soup = cuboid([0.0; 3], [10.0, 20.0, 30.0]);
        for first in 0..soup.len() {
            let mut turned = soup.clone();
            turned.rotate_left(first);
            let mesh = Mesh::from_triangle_soup(turned);
            for layer in crate::slice(&mesh, &[15.0, 30.0]) {
                assert_eq!(layer.open_chains, 0);
                assert_eq!(layer.polygons.len(), 1, "from triangle {first}");
                let ring = &layer.polygons[0];
                assert_eq!(ring.points.len(), 4, "from triangle {first}");
                assert!((ring.signed_area_mm2() - 200.0).abs() < 1e-9);
            }
        }
    }

    #[test]
    fn closing_a_round_outline_gives_its_corners_back() {
        // Closed by the reference's default `slice_closing_radius`, the
        // post's outline is still its 64 corners. With the crossings on
        // the sides' diagonals left in, each a unit or two off its side,
        // closing left kinks hundredths of a millimetre from them.
        let (soup, corners) = post(64, 10.0, 10.0);
        let mesh = Mesh::from_triangle_soup(soup);
        let body = crate::Body {
            solid: &mesh,
            negative: None,
            filament: 1,
            cut: None,
        };
        let layers = crate::slice_regions(&[body], &[0.1, 3.7, 9.9], scaled(0.049)).unwrap();
        for layer in layers {
            assert_eq!(layer.regions.len(), 1, "z = {}", layer.z);
            let points = &layer.regions[0].contour.points;
            assert_eq!(points.len(), corners.len(), "z = {}", layer.z);
            let furthest = corners
                .iter()
                .map(|corner| {
                    let corner = Point2::from_mm(corner[0].into(), corner[1].into());
                    points
                        .iter()
                        .map(|p| (p.x - corner.x).abs().max((p.y - corner.y).abs()))
                        .min()
                        .unwrap()
                })
                .max()
                .unwrap();
            // Within what growing and shrinking rounds a point by:
            // a hundred-thousandth of a millimetre.
            assert!(furthest <= 10, "z = {}: {furthest} units off", layer.z);
        }
    }

    #[test]
    fn a_fold_between_two_triangles_is_no_flat_edge() {
        // Two triangles on an edge, the second's far corner a
        // hundredth of a millimetre out of the first's plane.
        let fold = |lift: f32| {
            Mesh::from_triangle_soup([
                [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]],
                [[10.0, 0.0, 0.0], [10.0, 10.0, lift], [0.0, 10.0, 0.0]],
            ])
        };
        assert_eq!(flat_edges(&fold(0.0)).flat.len(), 1);
        assert!(flat_edges(&fold(0.01)).flat.is_empty());
        // Nor two triangles in one plane that face opposite ways.
        let folded_back = Mesh::from_triangle_soup([
            [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]],
            [[0.0, 10.0, 0.0], [10.0, 10.0, 0.0], [10.0, 0.0, 0.0]],
        ]);
        assert!(flat_edges(&folded_back).flat.is_empty());
    }

    /// Two blocks side by side in one mesh, that touch along a whole face:
    /// `a` from x 0 to 10, `b` from 10 to 20.
    fn side_by_side() -> Mesh {
        let mut soup = cuboid([0.0; 3], [10.0, 10.0, 5.0]);
        soup.extend(cuboid([10.0, 0.0, 0.0], [20.0, 10.0, 5.0]));
        Mesh::from_triangle_soup(soup)
    }

    #[test]
    fn an_edge_of_four_triangles_has_a_name_for_each_two() {
        let mesh = side_by_side();
        let edges = flat_edges(&mesh);
        let at = |v: u32| mesh.vertices[v as usize];
        let mut upright = 0;
        let mut of: FxHashMap<u64, Vec<u32>> = FxHashMap::default();
        for (face, ids) in (0u32..).zip(&mesh.triangles) {
            for side in 0..3 {
                let key = edge_key(ids[side], ids[(side + 1) % 3]);
                let name = edges.name(key, face);
                assert_eq!(edges.key(name), key);
                of.entry(name).or_default().push(face);
                let [low, high] = [at((key >> 32) as u32), at(key as u32)];
                let shared = low[0] == 10.0 && high[0] == 10.0;
                assert_eq!(name != key, shared, "{low:?} {high:?}");
                upright += usize::from(shared && low[2] != high[2] && low[1] == high[1]);
            }
        }
        // Two upright edges of the face they share, four triangles each.
        assert_eq!(upright, 8);
        // Every name is of two triangles, that run along it opposite ways,
        // and is flat if those two are one face.
        for (name, faces) in of {
            let [one, other] = faces[..] else {
                panic!("{} triangles by one name", faces.len());
            };
            let key = edges.key(name);
            let runs_up = |face: u32| {
                let ids = mesh.triangles[face as usize];
                (0..3).any(|side| {
                    let (from, to) = (ids[side], ids[(side + 1) % 3]);
                    from < to && edge_key(from, to) == key
                })
            };
            assert_ne!(runs_up(one), runs_up(other));
            let normal = |face: u32| {
                let [a, b, c] = mesh.triangle(face as usize);
                let (u, v) = (
                    [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
                    [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
                );
                [
                    u[1] * v[2] - u[2] * v[1],
                    u[2] * v[0] - u[0] * v[2],
                    u[0] * v[1] - u[1] * v[0],
                ]
                .map(|n| n.partial_cmp(&0.0))
            };
            assert_eq!(edges.is_flat(name), normal(one) == normal(other));
        }
    }

    #[test]
    fn an_edge_that_cannot_be_paired_keeps_its_points() {
        // A wall of no thickness stands on the edge between the two halves
        // of a face: three triangles, that do not run as many each way.
        let mut soup = cuboid([0.0; 3], [10.0, 10.0, 5.0]);
        soup.push([[0.0, 0.0, 0.0], [10.0, 0.0, 5.0], [5.0, -5.0, 2.0]]);
        let mesh = Mesh::from_triangle_soup(soup);
        let whole = flat_edges(&Mesh::from_triangle_soup(cuboid(
            [0.0; 3],
            [10.0, 10.0, 5.0],
        )));
        let edges = flat_edges(&mesh);
        assert!(edges.paired.is_empty());
        // One diagonal fewer is flat: the one the wall stands on.
        assert_eq!(edges.flat.len(), whole.flat.len() - 1);
        let layer = &crate::slice(&mesh, &[1.0])[0];
        let area: f64 = layer.polygons.iter().map(|p| p.signed_area_mm2()).sum();
        assert!((area - 100.0).abs() < 1e-9, "{area}");
    }
}
