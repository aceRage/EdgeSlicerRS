//! Triangles turned round, turned back.
//!
//! The reference does this to every STL file it reads (admesh's
//! `stl_fix_normal_directions` and `stl_calculate_volume`, by
//! TriangleMesh.cpp `trianglemesh_repair_on_import`), and to no other kind
//! of file; slicing does it to its own copy of any mesh whose outlines do
//! not close, whatever file it came from. Without it a cut through the mesh falls into pieces that run
//! both ways, and one put together from such pieces is taken for an outer
//! outline: a hole with some of its triangles turned would be filled.
//!
//! Three things are done otherwise. The reference starts at the first
//! triangle of a shell and turns the others to match, however many they
//! are, unless the file's own normal says that one is wrong; here the
//! fewest are turned, so one bad triangle at the start does not turn a
//! cavity into a solid. Where more than two triangles share an edge it
//! pairs them as they come; here such an edge says nothing, since two
//! sound shells may touch there. And a shell that cannot be put right (a
//! band with a twist) is left as it was by itself, where the reference
//! gives up on every shell.
//!
//! The rest of what it does on reading is left out on purpose. It moves
//! corners up to the mesh's shortest edge apart onto one another, which
//! closes seams that are a little off, and slicing closes those by itself;
//! on a coarse mesh with one edge that does not match, that is millimetres,
//! and takes a corner off the part.

use rustc_hash::FxHashMap;

use crate::Mesh;

/// Turns triangles so that neighbours face the same way, and the whole
/// mesh if it is inside out. Returns how many were turned. A closed mesh
/// whose triangles agree and face out is only looked at.
pub fn orient(mesh: &mut Mesh) -> usize {
    let mut turned = agree(mesh);
    if inside_out(mesh) {
        for triangle in &mut mesh.triangles {
            triangle.swap(1, 2);
        }
        turned = mesh.triangles.len() - turned;
    }
    turned
}

/// Turns triangles so that neighbours face the same way, the fewer of each
/// shell. Returns how many were turned.
pub fn agree(mesh: &mut Mesh) -> usize {
    match agrees(mesh) {
        true => 0,
        false => turn_to_agree(mesh),
    }
}

/// Whether every edge is run along as often one way as the other: what
/// each adds, a number made from its two corners and negated for the way
/// back, then comes to nothing. That nothing comes of edges that do not
/// match is as good as impossible, and would leave the mesh as it is.
fn agrees(mesh: &Mesh) -> bool {
    let along = |a: u32, b: u32| {
        let (low, high) = (a.min(b), a.max(b));
        // splitmix64's last steps.
        let mut mixed = u64::from(low) << 32 | u64::from(high);
        mixed = (mixed ^ mixed >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ mixed >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^= mixed >> 31;
        if a < b { mixed } else { mixed.wrapping_neg() }
    };
    (mesh.triangles.iter()).fold(0u64, |sum, &[a, b, c]| {
        sum.wrapping_add(along(a, b))
            .wrapping_add(along(b, c))
            .wrapping_add(along(c, a))
    }) == 0
}

/// Whether the mesh holds less than nothing, measured from one of its own
/// corners as the reference does: from far away, a missing side would
/// count for more than all the rest.
fn inside_out(mesh: &Mesh) -> bool {
    let Some(&origin) = mesh.vertices.first() else {
        return false;
    };
    let from = |v: u32| {
        let at = mesh.vertices[v as usize];
        [0, 1, 2].map(|i| f64::from(at[i]) - f64::from(origin[i]))
    };
    let volume: f64 = (mesh.triangles.iter())
        .map(|triangle| {
            let [a, b, c] = triangle.map(from);
            a[0] * (b[1] * c[2] - b[2] * c[1])
                + a[1] * (b[2] * c[0] - b[0] * c[2])
                + a[2] * (b[0] * c[1] - b[1] * c[0])
        })
        .sum();
    volume < 0.0
}

/// The triangles on one edge: the first two, each with whether it runs
/// along it from the lower corner, and how many there are.
type Along = ([(u32, bool); 2], u32);

fn turn_to_agree(mesh: &mut Mesh) -> usize {
    let mut edges: FxHashMap<(u32, u32), Along> = FxHashMap::default();
    let key = |a: u32, b: u32| ((a.min(b), a.max(b)), a < b);
    for (at, ids) in mesh.triangles.iter().enumerate() {
        for side in 0..3 {
            let (edge, up) = key(ids[side], ids[(side + 1) % 3]);
            let (on, count) = edges.entry(edge).or_insert(([(0, false); 2], 0));
            if let Some(place) = on.get_mut(*count as usize) {
                *place = (at as u32, up);
            }
            *count += 1;
        }
    }
    // Whether each triangle is turned to agree with its shell's first.
    let mut turn: Vec<Option<bool>> = vec![None; mesh.triangles.len()];
    let mut turned = 0;
    let mut shell = Vec::new();
    for first in 0..mesh.triangles.len() {
        if turn[first].is_some() {
            continue;
        }
        shell.clear();
        shell.push(first as u32);
        turn[first] = Some(false);
        let mut sound = true;
        let mut next = 0;
        while let Some(&at) = shell.get(next) {
            next += 1;
            let ids = mesh.triangles[at as usize];
            for side in 0..3 {
                let (edge, up) = key(ids[side], ids[(side + 1) % 3]);
                let (on, 2) = edges[&edge] else {
                    continue;
                };
                let (other, other_up) = if on[0].0 == at { on[1] } else { on[0] };
                // Two that agree run along their edge opposite ways.
                let wanted = turn[at as usize].map(|own| own != (up == other_up));
                match turn[other as usize] {
                    None => {
                        turn[other as usize] = wanted;
                        shell.push(other);
                    }
                    already => sound &= already == wanted,
                }
            }
        }
        if !sound {
            continue;
        }
        let against = (shell.iter())
            .filter(|&&at| turn[at as usize] == Some(true))
            .count();
        // The way most of them face.
        let most = 2 * against > shell.len();
        for &at in &shell {
            if turn[at as usize] == Some(!most) {
                mesh.triangles[at as usize].swap(1, 2);
                turned += 1;
            }
        }
    }
    turned
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::{cuboid, inverted};

    fn turned(soup: &[crate::Triangle], which: &[usize]) -> Mesh {
        let mut soup = soup.to_vec();
        for &at in which {
            soup[at].swap(1, 2);
        }
        Mesh::from_triangle_soup(soup)
    }

    #[test]
    fn a_sound_mesh_is_left_alone() {
        let soup = cuboid([0.0; 3], [1.0, 2.0, 3.0]);
        let mut mesh = turned(&soup, &[]);
        let before = mesh.clone();
        assert!(agrees(&mesh));
        assert_eq!(orient(&mut mesh), 0);
        assert_eq!(mesh.triangles, before.triangles);
        // Open at one side, 100 mm out: nothing to turn either.
        let soup = cuboid([100.0; 3], [101.0, 102.0, 103.0]);
        for gone in 0..12 {
            let mut open = soup.to_vec();
            open.remove(gone);
            let mut mesh = Mesh::from_triangle_soup(open);
            assert!(!agrees(&mesh));
            assert_eq!(orient(&mut mesh), 0, "{gone}");
        }
    }

    #[test]
    fn turned_triangles_are_turned_back() {
        let soup = cuboid([0.0; 3], [1.0, 2.0, 3.0]);
        let sound = turned(&soup, &[]).signed_volume();
        for which in [&[0][..], &[3], &[0, 1, 2], &[0, 4, 7, 11]] {
            let mut mesh = turned(&soup, which);
            assert_eq!(orient(&mut mesh), which.len(), "{which:?}");
            assert!((mesh.signed_volume() - sound).abs() < 1e-9, "{which:?}");
        }
        // Inside out, some of it not.
        let mut mesh = turned(&inverted(cuboid([0.0; 3], [1.0, 2.0, 3.0])), &[2, 5]);
        assert_eq!(orient(&mut mesh), 10);
        assert!((mesh.signed_volume() - sound).abs() < 1e-9);
    }

    #[test]
    fn a_cavity_stays_one_whichever_of_its_triangles_is_turned() {
        let mut soup = cuboid([0.0; 3], [10.0; 3]).to_vec();
        soup.extend(inverted(cuboid([2.0; 3], [4.0; 3])));
        for which in 12..24 {
            let mut mesh = turned(&soup, &[which]);
            assert_eq!(orient(&mut mesh), 1, "{which}");
            assert!((mesh.signed_volume() - 992.0).abs() < 1e-6, "{which}");
        }
    }

    #[test]
    fn a_shell_with_a_twist_is_left_and_the_others_are_put_right() {
        // A band of an odd number of quads closed with a half turn.
        let count = 5;
        let rail = |i: usize, top: bool| {
            let turn = std::f32::consts::TAU * i as f32 / count as f32;
            [20.0 + turn.cos(), turn.sin(), f32::from(u8::from(top))]
        };
        let mut soup = Vec::new();
        for i in 0..count {
            let last = i + 1 == count;
            let next = |top: bool| {
                if last {
                    rail(0, !top)
                } else {
                    rail(i + 1, top)
                }
            };
            soup.push([rail(i, false), next(false), next(true)]);
            soup.push([rail(i, false), next(true), rail(i, true)]);
        }
        let band = soup.len();
        soup.extend(cuboid([0.0; 3], [1.0; 3]));
        let mut mesh = turned(&soup, &[band + 3]);
        let before = mesh.triangles[..band].to_vec();
        assert_eq!(orient(&mut mesh), 1);
        assert_eq!(mesh.triangles[..band], before);
    }
}
