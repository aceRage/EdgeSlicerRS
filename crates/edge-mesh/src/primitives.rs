//! Procedural solids: the generic shapes a person adds, and those of tests
//! and synthetic benchmarks.

use std::f64::consts::PI;

use crate::{Mesh, Triangle};

/// An axis-aligned box as twelve outward-facing triangles.
pub fn cuboid(min: [f32; 3], max: [f32; 3]) -> Vec<Triangle> {
    // Corner `i` takes max on axis `a` when bit `a` of `i` is set.
    let corner = |i: usize| -> [f32; 3] {
        std::array::from_fn(|axis| {
            if i >> axis & 1 == 1 {
                max[axis]
            } else {
                min[axis]
            }
        })
    };
    const FACES: [[usize; 3]; 12] = [
        [0, 2, 3],
        [0, 3, 1], // -z
        [4, 5, 7],
        [4, 7, 6], // +z
        [0, 1, 5],
        [0, 5, 4], // -y
        [2, 6, 7],
        [2, 7, 3], // +y
        [0, 4, 6],
        [0, 6, 2], // -x
        [1, 3, 7],
        [1, 7, 5], // +x
    ];
    FACES.iter().map(|face| face.map(corner)).collect()
}

/// How many sides a circle of this radius gets in a generic shape: enough
/// to keep within 0.002 mm of it, from 16 to 720 (GUI_ObjectList.cpp
/// `primitive_angle_step`).
fn sides(radius: f64) -> u32 {
    let step = 2.0 * (1.0 - (0.002 / radius).min(1.0)).acos();
    let step = step.clamp(PI / 360.0, PI / 8.0);
    // The whole steps of a clamped one are not lost to rounding.
    (2.0 * PI / step - 1e-9).ceil() as u32
}

/// The points of a circle of so many sides, anticlockwise from +x.
fn circle(radius: f64, sides: u32) -> impl Iterator<Item = [f64; 2]> {
    (0..sides).map(move |side| {
        let (sin, cos) = (2.0 * PI * f64::from(side) / f64::from(sides)).sin_cos();
        [radius * cos, radius * sin]
    })
}

fn corner(x: f64, y: f64, z: f64) -> [f32; 3] {
    [x as f32, y as f32, z as f32]
}

/// An upright cylinder about the origin (TriangleMesh.cpp
/// `its_make_cylinder`); the reference's "Disc" is a low one.
pub fn cylinder(radius: f64, height: f64) -> Mesh {
    let n = sides(radius);
    let half = height / 2.0;
    let mut vertices = vec![corner(0.0, 0.0, -half), corner(0.0, 0.0, half)];
    let mut triangles = Vec::with_capacity(4 * n as usize);
    for (side, [x, y]) in circle(radius, n).enumerate() {
        vertices.extend([corner(x, y, -half), corner(x, y, half)]);
        let low = 2 + 2 * side as u32;
        let next = 2 + 2 * ((side as u32 + 1) % n);
        triangles.extend([
            [0, next, low],
            [1, low + 1, next + 1],
            [low, next, next + 1],
            [low, next + 1, low + 1],
        ]);
    }
    Mesh {
        vertices,
        triangles,
    }
}

/// An upright cone, the middle of its height at the origin
/// (`its_make_cone`, whose last side can be a sliver, its angle being
/// added up).
pub fn cone(radius: f64, height: f64) -> Mesh {
    let n = sides(radius);
    let half = height / 2.0;
    let mut vertices = vec![corner(0.0, 0.0, -half), corner(0.0, 0.0, half)];
    let mut triangles = Vec::with_capacity(2 * n as usize);
    for (side, [x, y]) in circle(radius, n).enumerate() {
        vertices.push(corner(x, y, -half));
        let (this, next) = (2 + side as u32, 2 + (side as u32 + 1) % n);
        triangles.extend([[0, next, this], [1, this, next]]);
    }
    Mesh {
        vertices,
        triangles,
    }
}

/// A ball about the origin, in stacks and sectors (`its_make_sphere`).
pub fn sphere(radius: f64) -> Mesh {
    let sectors = sides(radius);
    let stacks = sectors.div_ceil(2);
    let mut vertices = vec![corner(0.0, 0.0, radius)];
    for stack in 1..stacks {
        let (sin, cos) = (PI * f64::from(stack) / f64::from(stacks)).sin_cos();
        vertices.extend(circle(radius * sin, sectors).map(|[x, y]| corner(x, y, radius * cos)));
    }
    vertices.push(corner(0.0, 0.0, -radius));
    let bottom = vertices.len() as u32 - 1;
    // The corner of ring `stack`, from 1, at `sector`.
    let at = |stack: u32, sector: u32| 1 + (stack - 1) * sectors + sector % sectors;
    let mut triangles = Vec::with_capacity((2 * (stacks - 1) * sectors) as usize);
    for sector in 0..sectors {
        triangles.push([0, at(1, sector), at(1, sector + 1)]);
        for stack in 1..stacks - 1 {
            let [a, b] = [at(stack, sector), at(stack, sector + 1)];
            let [c, d] = [at(stack + 1, sector), at(stack + 1, sector + 1)];
            triangles.extend([[a, c, b], [b, c, d]]);
        }
        triangles.push([at(stacks - 1, sector), bottom, at(stacks - 1, sector + 1)]);
    }
    Mesh {
        vertices,
        triangles,
    }
}

/// A ring lying flat about the origin: a tube of `tube` radius round a
/// circle of `ring` radius (`its_make_torus`).
pub fn torus(ring: f64, tube: f64) -> Mesh {
    let (around, across) = (sides(ring + tube), sides(tube));
    let mut vertices = Vec::with_capacity((around * across) as usize);
    for [cos, sin] in circle(1.0, around) {
        vertices.extend(
            circle(tube, across)
                .map(|[out, up]| corner((ring + out) * cos, (ring + out) * sin, up)),
        );
    }
    let at = |i: u32, j: u32| (i % around) * across + j % across;
    let mut triangles = Vec::with_capacity((2 * around * across) as usize);
    for i in 0..around {
        for j in 0..across {
            let [a, b, c, d] = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
            triangles.extend([[a, b, c], [a, c, d]]);
        }
    }
    Mesh {
        vertices,
        triangles,
    }
}

/// A flat region: its outline (anticlockwise) and holes (clockwise), in mm.
pub type FlatRegion = (Vec<[f32; 2]>, Vec<Vec<[f32; 2]>>);

/// A flat region raised into a solid from `z0` to `z1` (Emboss.cpp
/// `polygons2model` with a `ProjectZ`): each region an outline
/// (anticlockwise) and its holes (clockwise), corners in mm. The caps are
/// cut into triangles by ear cutting, every corner kept, and each edge of
/// a ring is a side of two triangles; the corners are shared, so the solid
/// is closed. The reference cuts its caps with a constrained Delaunay
/// triangulation instead: the same solid, other triangles. `None` when a
/// cap cannot be cut whole.
pub fn prism(regions: &[FlatRegion], z0: f32, z1: f32) -> Option<Mesh> {
    let mut corners: Vec<[f32; 2]> = Vec::new();
    let mut rings: Vec<(Vec<u32>, Vec<Vec<u32>>)> = Vec::new();
    let mut add = |ring: &[[f32; 2]]| -> Vec<u32> {
        ring.iter()
            .map(|p| {
                corners.push(*p);
                u32::try_from(corners.len() - 1).expect("prism exceeds u32 vertex indices")
            })
            .collect()
    };
    for (outline, holes) in regions {
        let outline = add(outline);
        let holes = holes.iter().map(|hole| add(hole)).collect();
        rings.push((outline, holes));
    }
    let xy = |v: u32| corners[v as usize].map(f64::from);
    let mut caps = Vec::new();
    for (outline, holes) in &rings {
        if !crate::earcut::triangulate(outline, holes, &xy, &mut caps) {
            return None;
        }
    }
    let count = u32::try_from(corners.len()).expect("prism exceeds u32 vertex indices");
    let mut mesh = Mesh {
        vertices: corners.iter().map(|[x, y]| [*x, *y, z0]).collect(),
        triangles: Vec::with_capacity(2 * caps.len() + 2 * corners.len()),
    };
    mesh.vertices
        .extend(corners.iter().map(|[x, y]| [*x, *y, z1]));
    // The top faces up as cut, the bottom down.
    for &[a, b, c] in &caps {
        mesh.triangles.push([a + count, b + count, c + count]);
        mesh.triangles.push([a, c, b]);
    }
    // The sides, the region always to the left of each edge.
    for (outline, holes) in &rings {
        for ring in std::iter::once(outline).chain(holes) {
            for (k, &cur) in ring.iter().enumerate() {
                let prev = ring[(k + ring.len() - 1) % ring.len()];
                mesh.triangles.push([prev, cur, cur + count]);
                mesh.triangles.push([prev, cur + count, prev + count]);
            }
        }
    }
    Some(mesh)
}

/// Reverses the winding so a solid reads as a cavity inside another solid.
pub fn inverted(mut triangles: Vec<Triangle>) -> Vec<Triangle> {
    for triangle in &mut triangles {
        triangle.swap(1, 2);
    }
    triangles
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuboid_faces_point_outward() {
        let centre = [0.5f32; 3];
        for [a, b, c] in cuboid([0.0; 3], [1.0; 3]) {
            let (u, v) = (sub(b, a), sub(c, a));
            let normal = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            let outward = sub(a, centre);
            let dot: f32 = (0..3).map(|i| normal[i] * outward[i]).sum();
            assert!(dot > 0.0, "triangle {a:?} {b:?} {c:?} faces inward");
        }
    }

    #[test]
    fn a_prism_with_a_hole_is_closed_and_faces_out() {
        let outline = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        let hole = vec![[2.0, 2.0], [2.0, 4.0], [4.0, 4.0], [4.0, 2.0]];
        let mesh = prism(&[(outline, vec![hole])], 1.0, 3.0).unwrap();
        assert!((mesh.signed_volume() - 96.0 * 2.0).abs() < 1e-4);
        // Every edge is met by exactly two triangles, once each way.
        let mut edges = std::collections::BTreeMap::new();
        for t in &mesh.triangles {
            for k in 0..3 {
                *edges.entry((t[k], t[(k + 1) % 3])).or_insert(0) += 1;
            }
        }
        for (&(a, b), &n) in &edges {
            assert_eq!(n, 1);
            assert_eq!(edges.get(&(b, a)), Some(&1));
        }
    }

    /// Every edge met by exactly two triangles, once each way.
    fn closed(mesh: &Mesh) {
        let mut edges = std::collections::BTreeMap::new();
        for t in &mesh.triangles {
            for k in 0..3 {
                *edges.entry((t[k], t[(k + 1) % 3])).or_insert(0) += 1;
            }
        }
        for (&(a, b), &n) in &edges {
            assert_eq!((n, edges.get(&(b, a))), (1, Some(&1)));
        }
    }

    #[test]
    fn round_shapes_are_closed_and_hold_what_they_should() {
        let (r, h) = (13.5, 27.0);
        let shapes = [
            (cylinder(r, h), PI * r * r * h),
            (cylinder(r, 0.2), PI * r * r * 0.2),
            (cone(r, h), PI * r * r * h / 3.0),
            (sphere(r), 4.0 / 3.0 * PI * r * r * r),
            (torus(r, 3.0), 2.0 * PI * PI * r * 9.0),
            // As coarse, and as fine, as a circle gets.
            (sphere(0.05), 4.0 / 3.0 * PI * 0.05f64.powi(3)),
            (cylinder(500.0, 1.0), PI * 250_000.0),
        ];
        for (mesh, volume) in shapes {
            closed(&mesh);
            let found = mesh.signed_volume();
            // Inside the round one, and no further from it than its sides
            // are: a ball of sixteen loses 6.3 %.
            assert!(found < volume, "{found} {volume}");
            let sides = if volume < 1.0 { 0.07 } else { 0.004 };
            assert!(found > volume * (1.0 - sides), "{found} {volume}");
        }
        assert_eq!([sides(0.05), sides(13.5), sides(500.0)], [16, 183, 720]);
    }

    fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|i| a[i] - b[i])
    }
}
