//! "Subdivide": every triangle cut into four.

use std::collections::HashMap;

use edge_mesh::Mesh;

/// More triangles than this are not made
/// (`GLGizmoSculpt::MaxTrianglesAfterSubdivision`).
pub const MOST_TRIANGLES: usize = 2_000_000;

/// The mesh with every triangle cut into four at the middles of its edges
/// (`its_subdivide_midpoint`): those of triangle `t` are `4 t` to
/// `4 t + 3`, the middle one last, as a painted triangle is cut in four
/// (`edge_mesh::selector::code::split_corners`). None if that makes too
/// many.
pub fn subdivided(mesh: &Mesh) -> Option<Mesh> {
    if mesh.triangles.len() * 4 > MOST_TRIANGLES {
        return None;
    }
    let mut vertices = mesh.vertices.clone();
    let mut middles: HashMap<(u32, u32), u32> = HashMap::with_capacity(mesh.triangles.len() * 2);
    let mut triangles = Vec::with_capacity(mesh.triangles.len() * 4);
    for &[a, b, c] in &mesh.triangles {
        let [ab, bc, ca] = [(a, b), (b, c), (c, a)].map(|(from, to)| {
            *middles
                .entry((from.min(to), from.max(to)))
                .or_insert_with(|| {
                    let (from, to) = (mesh.vertices[from as usize], mesh.vertices[to as usize]);
                    // Level edges stay level: half of twice a number is itself.
                    vertices.push(std::array::from_fn(|k| 0.5 * (from[k] + to[k])));
                    vertices.len() as u32 - 1
                })
        });
        triangles.extend([[a, ab, ca], [ab, b, bc], [bc, c, ca], [ab, bc, ca]]);
    }
    Some(Mesh {
        vertices,
        triangles,
    })
}
