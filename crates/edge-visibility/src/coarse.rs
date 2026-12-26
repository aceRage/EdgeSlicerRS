//! A mesh of many triangles made coarser: a port of the reference's
//! ShortEdgeCollapse.cpp (`its_short_edge_collpase`), with the numbers
//! drawn as its standard library draws them (libc++'s `std::shuffle`), so
//! that the same mesh is thinned to the same triangles in the same order.
//! The order matters as much as the shape: the samples are dealt out over
//! the triangles one after another.

use crate::{
    Triangles,
    random::Mt64,
    sample::{cross, dot, face_normal, norm, normalized, sub},
};

/// The seed the reference shuffles the triangles with.
const SEED: u64 = 27_644_437;
/// No triangle beside an edge.
const NONE: i32 = -1;

/// Collapses short edges of `mesh` until no more than `wanted` triangles
/// are left, the shortest first by and by, and each time the corner that
/// says less of the shape into the one that says more. A mesh of no more
/// than that keeps its triangles, but for those with the same corner twice.
pub fn collapse_short_edges(mesh: &Triangles, wanted: usize) -> Triangles {
    let (vertices, indices) = (&mesh.vertices, &mesh.indices);
    let mut faces: Vec<u32> = (0..indices.len() as u32).collect();
    // Which vertex each was merged into, itself where it was not.
    let mut merged: Vec<u32> = (0..vertices.len() as u32).collect();
    if faces.len() > wanted {
        let mut removed = vec![false; indices.len()];
        let mut beside = neighbours(vertices.len(), indices);
        let flatness = flatness(mesh);
        let mut engine = Mt64::new(SEED);
        // The share of triangles the last round took away, and the
        // longest edge a round takes: longer the less the last one did.
        let mut taken = 1.0f32;
        let mut longest = 0.2f32;
        while faces.len() > wanted {
            longest = (f64::from(longest) * (2.0 - f64::from(taken))) as f32;
            let squared = longest * longest;
            engine.shuffle(&mut faces);
            let mut left_to_take = faces.len() as i64 - wanted as i64;
            for &face in &faces {
                let face = face as usize;
                if removed[face] {
                    continue;
                }
                for edge in 0..3 {
                    let mut keep = merged_into(&mut merged, indices[face][edge]);
                    let mut drop = merged_into(&mut merged, indices[face][(edge + 1) % 3]);
                    let along = sub(vertices[keep as usize], vertices[drop as usize]);
                    if dot(along, along) > squared {
                        continue;
                    }
                    if flatness[drop as usize] < flatness[keep as usize] {
                        std::mem::swap(&mut keep, &mut drop);
                    }
                    merged[drop as usize] = merged[keep as usize];
                    let other = beside[face][edge];
                    remove(&mut beside, &mut removed, face as i32, other);
                    remove(&mut beside, &mut removed, other, face as i32);
                    left_to_take -= 2;
                    break;
                }
                if left_to_take <= 0 {
                    break;
                }
            }
            let before = faces.len();
            faces.retain(|&face| !removed[face as usize]);
            taken = (before - faces.len()) as f32 / before as f32;
        }
    }
    let mut coarse = Triangles {
        vertices: Vec::with_capacity(vertices.len().min(3 * faces.len())),
        indices: Vec::with_capacity(faces.len()),
    };
    let mut numbers = vec![u32::MAX; vertices.len()];
    for face in faces {
        let corners = indices[face as usize].map(|vertex| merged_into(&mut merged, vertex));
        if corners[0] == corners[1] || corners[1] == corners[2] || corners[2] == corners[0] {
            continue;
        }
        coarse.indices.push(corners.map(|corner| {
            let number = &mut numbers[corner as usize];
            if *number == u32::MAX {
                *number = coarse.vertices.len() as u32;
                coarse.vertices.push(vertices[corner as usize]);
            }
            *number
        }));
    }
    coarse
}

/// The vertex `vertex` was merged into in the end, and every one on the
/// way there told so.
fn merged_into(merged: &mut [u32], vertex: u32) -> u32 {
    let mut last = vertex;
    while merged[last as usize] != last {
        last = merged[last as usize];
    }
    let mut at = vertex;
    while at != last {
        at = std::mem::replace(&mut merged[at as usize], last);
    }
    last
}

/// Takes a triangle out: the two beside it but `other` are then beside
/// each other.
fn remove(beside: &mut [[i32; 3]], removed: &mut [bool], face: i32, other: i32) {
    if face < 0 {
        return;
    }
    removed[face as usize] = true;
    let around = beside[face as usize];
    let first = if around[0] == other {
        around[1]
    } else {
        around[0]
    };
    let second = if around[2] == other {
        around[1]
    } else {
        around[2]
    };
    for (of, now) in [(first, second), (second, first)] {
        if of >= 0
            && let Some(edge) = beside[of as usize]
                .iter_mut()
                .find(|beside| **beside == face)
        {
            *edge = now;
        }
    }
}

/// The triangle beside each edge of each triangle, the first edge being
/// that from its first corner to its second: the one other triangle with
/// both corners, held the other way round. Where more meet at an edge they
/// are paired in their order (MeshSplitImpl.hpp
/// `create_face_neighbors_index`).
fn neighbours(count: usize, indices: &[[u32; 3]]) -> Vec<[i32; 3]> {
    let mut starts = vec![0u32; count + 1];
    for corner in indices.iter().flatten() {
        starts[*corner as usize + 1] += 1;
    }
    for at in 0..count {
        starts[at + 1] += starts[at];
    }
    let mut next = starts.clone();
    let mut around = vec![0u32; 3 * indices.len()];
    for (face, corners) in indices.iter().enumerate() {
        for corner in corners {
            around[next[*corner as usize] as usize] = face as u32;
            next[*corner as usize] += 1;
        }
    }
    let round = |vertex: u32| {
        &around[starts[vertex as usize] as usize..starts[vertex as usize + 1] as usize]
    };
    let corner_of = |face: u32, vertex: u32| {
        (indices[face as usize].iter()).position(|corner| *corner == vertex)
    };
    let mut beside = vec![[NONE; 3]; indices.len()];
    let mut left_over: Vec<(u32, usize)> = Vec::new();
    for (face, corners) in indices.iter().enumerate() {
        for edge in 0..3 {
            let ends = [corners[edge], corners[(edge + 1) % 3]];
            let (mut sharing, mut other, mut opposite) = (0, NONE, false);
            for &with in round(ends[0]) {
                if with as usize == face {
                    continue;
                }
                let Some(at) = corner_of(with, ends[1]) else {
                    continue;
                };
                sharing += 1;
                other = with as i32;
                opposite = ends[0] == indices[with as usize][(at + 1) % 3];
            }
            if sharing == 1 && opposite {
                beside[face][edge] = other;
            } else if sharing > 0 {
                left_over.push((face as u32, edge));
            }
        }
    }
    for (face, edge) in left_over {
        let corners = indices[face as usize];
        if beside[face as usize][edge] != NONE {
            continue;
        }
        let ends = [corners[edge], corners[(edge + 1) % 3]];
        for &with in round(ends[0]) {
            if with <= face {
                continue;
            }
            let Some(at) = corner_of(with, ends[1]) else {
                continue;
            };
            let theirs = indices[with as usize];
            if ends[0] != theirs[(at + 1) % 3] || beside[with as usize][at] != NONE {
                continue;
            }
            beside[face as usize][edge] = with as i32;
            beside[with as usize][at] = face as i32;
            break;
        }
    }
    beside
}

/// How flat the surface is about each vertex: the least any triangle's way
/// of facing there goes along with the vertex's own, 1 on a plane.
fn flatness(mesh: &Triangles) -> Vec<f32> {
    // Each vertex's own: its triangles' ways, each weighed by its two
    // sides there (NormalUtils.cpp `create_normals_nelson_weighted`).
    let mut ways = vec![[0.0f32; 3]; mesh.vertices.len()];
    let mut weights = vec![0.0f32; mesh.vertices.len()];
    for triangle in &mesh.indices {
        let [a, b, c] = triangle.map(|vertex| mesh.vertices[vertex as usize]);
        let way = normalized(cross(sub(b, a), sub(c, a)));
        let sides = [norm(sub(a, b)), norm(sub(b, c)), norm(sub(c, a))];
        let by = [
            sides[0] * sides[2],
            sides[0] * sides[1],
            sides[1] * sides[2],
        ];
        for (corner, by) in triangle.iter().zip(by) {
            let sum = &mut ways[*corner as usize];
            for axis in 0..3 {
                sum[axis] += way[axis] * by;
            }
            weights[*corner as usize] += by;
        }
    }
    for (way, weight) in ways.iter_mut().zip(weights) {
        *way = way.map(|c| c / weight);
    }
    let mut least = vec![1.0f32; mesh.vertices.len()];
    for triangle in &mesh.indices {
        let facing = face_normal(triangle.map(|vertex| mesh.vertices[vertex as usize]));
        for corner in triangle.map(|corner| corner as usize) {
            // `std::min(least, along)`: what is no number is let be.
            let along = dot(facing, ways[corner]);
            if along < least[corner] {
                least[corner] = along;
            }
        }
    }
    least
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sheet of 98 triangles, up and down by quarters.
    fn sheet() -> Triangles {
        let mut sheet = Triangles {
            vertices: Vec::new(),
            indices: Vec::new(),
        };
        for j in 0..8u32 {
            for i in 0..8u32 {
                let up = (i * i * 3 + j * j * 5 + i * j) % 7;
                sheet.vertices.push([i as f32, j as f32, up as f32 * 0.25]);
            }
        }
        for a in (0..7).flat_map(|j| (0..7).map(move |i| j * 8 + i)) {
            sheet.indices.push([a, a + 1, a + 9]);
            sheet.indices.push([a, a + 9, a + 8]);
        }
        sheet
    }

    #[test]
    fn a_mesh_is_thinned_to_the_references_own_triangles() {
        // What its_short_edge_collpase makes of it at 6ebfe26d14: the
        // triangles in their order, and the corners in the order they come up.
        let thin = collapse_short_edges(&sheet(), 30);
        let expected = [
            [0, 1, 2],
            [3, 4, 5],
            [6, 3, 7],
            [8, 2, 9],
            [3, 8, 10],
            [3, 0, 8],
            [7, 10, 11],
            [6, 12, 3],
            [7, 3, 10],
            [13, 6, 14],
            [15, 12, 6],
            [16, 17, 15],
            [14, 6, 7],
            [16, 18, 17],
            [3, 5, 0],
            [10, 8, 19],
            [20, 17, 3],
            [21, 11, 22],
            [11, 19, 22],
            [7, 11, 21],
            [20, 3, 12],
            [17, 4, 3],
            [11, 10, 19],
            [17, 20, 12],
            [8, 0, 2],
            [17, 23, 24],
            [15, 17, 12],
            [13, 15, 6],
            [18, 23, 17],
            [17, 24, 4],
        ];
        assert_eq!(thin.indices, expected);
        assert_eq!(thin.vertices.len(), 25);
        assert_eq!(thin.vertices[0], [7.0, 5.0, 1.5]);
        assert_eq!(thin.vertices[13], [0.0, 1.0, 1.25]);
        assert_eq!(thin.vertices[24], [7.0, 2.0, 1.5]);
    }

    #[test]
    fn a_mesh_of_few_triangles_keeps_them_all() {
        let whole = collapse_short_edges(&sheet(), 98);
        assert_eq!(whole.indices.len(), 98);
        assert_eq!(whole.vertices.len(), 64);
    }
}
