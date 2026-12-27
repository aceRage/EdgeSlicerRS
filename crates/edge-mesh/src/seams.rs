//! What an STL file loses by writing every triangle on its own, put back as
//! it is read: corners that were one and came out a hair apart are made one
//! again, a triangle written twice is kept once, and a triangle that touches
//! nothing is left out.
//!
//! The reference does this by admesh (TriangleMesh.cpp
//! `trianglemesh_repair_on_import`, connect.cpp `stl_check_facets_nearby`
//! and `stl_remove_unconnected_facets`). Slicing closes a crack by itself;
//! what needs the corners joined is what goes by a mesh's shells and edges:
//! splitting, cutting, booleans, simplifying, the warning about open edges.
//!
//! Done otherwise here:
//! - The reference takes the mesh's shortest edge for "a hair", then that
//!   and a ten thousandth of the mesh's size: 20 mm on a cube, where one
//!   edge that does not match takes a corner off the part. Here it is a
//!   2000th of the size, never over 0.05, and never over a quarter of the
//!   edges it joins.
//! - The reference joins what falls into one cell of a grid, so that two
//!   corners a nanometre apart stay apart when a cell ends between them.
//!   Here they go by their distance, the nearest first.
//! - A triangle that shares a corner with the rest but no edge is part of a
//!   surface with holes round it, and stays; the reference takes it out.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::Mesh;

/// The furthest two corners of one seam may be apart, as a share of the
/// mesh's diagonal, and at most.
const REACH: f32 = 1.0 / 2000.0;
const MOST: f32 = 0.05;

/// What was put right.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mended {
    /// Corners made one with another.
    pub joined: usize,
    /// Triangles written more than once, and those left without an area
    /// once their corners were joined.
    pub dropped: usize,
    /// Triangles that touched nothing.
    pub lone: usize,
}

/// Puts a mesh read from separate triangles right. One whose edges all meet
/// is left as it is.
pub fn mend(mesh: &mut Mesh) -> Mended {
    let mut done = Mended::default();
    if crate::orient::agrees(mesh) {
        return done;
    }
    done.dropped = drop_repeats(mesh);
    let before = open_edges(mesh);
    if !before.is_empty()
        && let Some((joined, count)) = join(mesh, &before)
        && open_edges(&joined).len() < before.len()
    {
        done.joined = count;
        done.dropped += mesh.triangles.len() - joined.triangles.len();
        *mesh = joined;
        done.dropped += drop_repeats(mesh);
    }
    done.lone = drop_lone(mesh);
    mesh.drop_unused_vertices();
    done
}

fn key(a: u32, b: u32) -> (u32, u32) {
    (a.min(b), a.max(b))
}

fn uses(mesh: &Mesh) -> FxHashMap<(u32, u32), u32> {
    let mut uses = FxHashMap::default();
    for &[a, b, c] in &mesh.triangles {
        for edge in [key(a, b), key(b, c), key(c, a)] {
            *uses.entry(edge).or_default() += 1;
        }
    }
    uses
}

/// The edges only one triangle has, in the triangles' order.
fn open_edges(mesh: &Mesh) -> Vec<(u32, u32)> {
    let uses = uses(mesh);
    (mesh.triangles.iter())
        .flat_map(|&[a, b, c]| [(a, b), (b, c), (c, a)])
        .filter(|&(a, b)| uses[&key(a, b)] == 1)
        .collect()
}

/// A triangle over the corners of an earlier one is taken out: always when
/// it runs the same way round, and one that runs the other way when all its
/// edges have two others without it (two back to back by themselves are a
/// sheet, and stay).
fn drop_repeats(mesh: &mut Mesh) -> usize {
    let turned = |t: &[u32; 3]| {
        let k = (0..3).min_by_key(|&k| t[k]).unwrap_or(0);
        [t[k], t[(k + 1) % 3], t[(k + 2) % 3]]
    };
    let before = mesh.triangles.len();
    let mut uses = uses(mesh);
    let mut seen: FxHashSet<[u32; 3]> = FxHashSet::default();
    mesh.triangles.retain(|t| {
        let [a, b, c] = turned(t);
        let edges = [key(a, b), key(b, c), key(c, a)];
        let same = seen.contains(&[a, b, c]);
        let back = seen.contains(&[a, c, b]) && edges.iter().all(|edge| uses[edge] > 2);
        if same || back {
            for edge in edges {
                *uses.get_mut(&edge).expect("counted") -= 1;
            }
            return false;
        }
        seen.insert([a, b, c])
    });
    before - mesh.triangles.len()
}

/// The mesh with the ends of open edges that lie along one another made
/// one, and how many corners that did away with.
fn join(mesh: &Mesh, open: &[(u32, u32)]) -> Option<(Mesh, usize)> {
    let (low, high) = mesh.bounds()?;
    let apart =
        |a: [f32; 3], b: [f32; 3]| ((0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>()).sqrt();
    let reach = (apart(low, high) * REACH).min(MOST);
    if reach <= 0.0 {
        return None;
    }
    let at = |v: u32| mesh.vertices[v as usize];
    let cell = |v: u32| at(v).map(|c| (c / reach).floor() as i64);
    // The open edges by the cells their ends are in; which end it is.
    let mut grid: FxHashMap<[i64; 3], Vec<(u32, bool)>> = FxHashMap::default();
    for (index, &(a, b)) in open.iter().enumerate() {
        grid.entry(cell(a)).or_default().push((index as u32, false));
        grid.entry(cell(b)).or_default().push((index as u32, true));
    }
    // Pairs of edges, each found from the first end of the earlier one.
    let mut pairs: Vec<(f32, u32, u32, bool)> = Vec::new();
    for (index, &(a, b)) in open.iter().enumerate() {
        let near = reach.min(apart(at(a), at(b)) / 4.0);
        let [x, y, z] = cell(a);
        for place in (0..27).map(|k| [x + k % 3 - 1, y + k / 3 % 3 - 1, z + k / 9 - 1]) {
            for &(other, end) in grid.get(&place).into_iter().flatten() {
                if other as usize <= index {
                    continue;
                }
                let (c, d) = open[other as usize];
                let (to_a, to_b) = if end { (d, c) } else { (c, d) };
                let far = apart(at(a), at(to_a)).max(apart(at(b), at(to_b)));
                if far <= near && far <= apart(at(c), at(d)) / 4.0 {
                    pairs.push((far, index as u32, other, end));
                }
            }
        }
    }
    pairs.sort_by(|x, y| {
        x.0.total_cmp(&y.0)
            .then((x.1, x.2, x.3).cmp(&(y.1, y.2, y.3)))
    });

    let mut parent: Vec<u32> = (0..mesh.vertices.len() as u32).collect();
    fn root(parent: &mut [u32], mut at: u32) -> u32 {
        while parent[at as usize] != at {
            parent[at as usize] = parent[parent[at as usize] as usize];
            at = parent[at as usize];
        }
        at
    }
    let mut taken = vec![false; open.len()];
    let mut joined = 0;
    for (_, one, other, end) in pairs {
        if taken[one as usize] || taken[other as usize] {
            continue;
        }
        (taken[one as usize], taken[other as usize]) = (true, true);
        let ((a, b), (c, d)) = (open[one as usize], open[other as usize]);
        for (p, q) in if end {
            [(a, d), (b, c)]
        } else {
            [(a, c), (b, d)]
        } {
            let (p, q) = (root(&mut parent, p), root(&mut parent, q));
            if p != q {
                // To the first of them, whichever way they were found.
                parent[p.max(q) as usize] = p.min(q);
                joined += 1;
            }
        }
    }
    if joined == 0 {
        return None;
    }
    let mut out = Mesh {
        vertices: mesh.vertices.clone(),
        triangles: Vec::with_capacity(mesh.triangles.len()),
    };
    for t in &mesh.triangles {
        let [a, b, c] = t.map(|v| root(&mut parent, v));
        if a != b && b != c && c != a {
            out.triangles.push([a, b, c]);
        }
    }
    Some((out, joined))
}

/// Takes out the triangles that share no corner with another, while they
/// are fewer than the rest: a file of nothing else is not emptied.
fn drop_lone(mesh: &mut Mesh) -> usize {
    let mut round = vec![0u32; mesh.vertices.len()];
    for &corner in mesh.triangles.as_flattened() {
        round[corner as usize] += 1;
    }
    let lone = |t: &[u32; 3]| t.iter().all(|&v| round[v as usize] == 1);
    let count = mesh.triangles.iter().filter(|t| lone(t)).count();
    if count == 0 || count * 2 >= mesh.triangles.len() {
        return 0;
    }
    mesh.triangles.retain(|t| !lone(t));
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Triangle, primitives::cuboid};

    fn cube() -> Vec<Triangle> {
        cuboid([0.0; 3], [20.0; 3]).into_iter().collect()
    }

    fn read(soup: Vec<Triangle>) -> (Mesh, Mended) {
        let mut mesh = Mesh::from_triangle_soup(soup);
        let done = mend(&mut mesh);
        (mesh, done)
    }

    /// Every triangle's corners moved by themselves, by up to `by` each way.
    fn shaken(mut soup: Vec<Triangle>, by: f32) -> Vec<Triangle> {
        let mut state = 7u32;
        for c in soup.as_flattened_mut().as_flattened_mut() {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *c += ((state >> 16) as f32 / 65_536.0 - 0.5) * 2.0 * by;
        }
        soup
    }

    #[test]
    fn corners_a_hair_apart_are_made_one() {
        // The diagonal is 34.6 mm: corners up to 0.017 mm apart are joined.
        for by in [0.0001, 0.001, 0.004] {
            let (mesh, done) = read(shaken(cube(), by));
            assert_eq!((mesh.vertices.len(), mesh.triangles.len()), (8, 12), "{by}");
            assert_eq!(done.joined, 36 - 8, "{by}");
            assert!(crate::cut::is_closed(&mesh), "{by}");
            assert!((mesh.signed_volume() - 8000.0).abs() < 1200.0 * f64::from(by) * 2.0);
        }
    }

    #[test]
    fn corners_further_apart_stay_where_they_are() {
        // The reference takes the cube's shortest edge, 20 mm, for near.
        let mut soup = cube();
        soup[0][0][0] += 0.5;
        let (mesh, done) = read(soup.clone());
        assert_eq!(done, Mended::default());
        assert_eq!(mesh.triangles.len(), 12);
        assert_eq!(mesh.vertices, Mesh::from_triangle_soup(soup).vertices);
    }

    #[test]
    fn a_repeated_triangle_is_kept_once() {
        for back in [false, true] {
            let mut soup = cube();
            let mut again = soup[3];
            if back {
                again.swap(1, 2);
            }
            soup.push(again);
            let (mesh, done) = read(soup);
            assert_eq!((mesh.triangles.len(), done.dropped), (12, 1));
            assert!(crate::cut::is_closed(&mesh));
        }
        // Two back to back by themselves are a sheet.
        let one = [[0.0; 3], [5.0, 0.0, 0.0], [0.0, 5.0, 0.0]];
        let (sheet, _) = read(vec![one, [one[0], one[2], one[1]]]);
        assert_eq!(sheet.triangles.len(), 2);
    }

    #[test]
    fn a_triangle_by_itself_goes_and_one_on_a_corner_stays() {
        let far = [[90.0; 3], [95.0, 90.0, 90.0], [90.0, 95.0, 90.0]];
        let mut soup = cube();
        soup.push(far);
        let (mesh, done) = read(soup);
        assert_eq!((mesh.triangles.len(), done.lone), (12, 1));
        assert_eq!(mesh.bounds(), Some(([0.0; 3], [20.0; 3])));

        let on_corner = [[20.0; 3], [95.0, 90.0, 90.0], [90.0, 95.0, 90.0]];
        let mut soup = cube();
        soup.push(on_corner);
        assert_eq!(read(soup).0.triangles.len(), 13);
        // A file of nothing else keeps them.
        assert_eq!(read(vec![far]).0.triangles.len(), 1);
    }

    #[test]
    fn a_hole_stays_a_hole() {
        let mut soup = cube();
        soup.remove(5);
        let (mesh, done) = read(soup);
        assert_eq!((mesh.triangles.len(), done), (11, Mended::default()));
    }
}
