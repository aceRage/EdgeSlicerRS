//! Where the reference has each part of a copy when it cuts it: each
//! part's mesh about the middle of its own box, in single precision; the
//! part's map to the frame of its object, about the middle of the
//! object's box; and where that middle stands on the bed, in whole
//! coordinate units ([`edge_mesh::slicing`]).

use std::collections::HashMap;

use edge_mesh::slicing::{about, centred};
use edge_mesh::{Mesh, SlicingMesh, Transform};

use crate::paint::{Facet, split_at_neighbours};
use crate::{Instance, Object, PartKind, SeamPaint, new_scale};

/// One copy of an object as the reference places it for cutting.
pub struct Placement {
    /// Where the middle of the object's box stands for this copy, in
    /// coordinate units from the project's origin (`PrintInstance::shift`).
    pub shift: [i64; 2],
    /// How far that box reaches across the bed, in coordinate units
    /// (`PrintObject::size`).
    pub size: [i64; 2],
    /// For each of the object's parts, in its order: the part's mesh
    /// about the middle of its own box, and its map from there to the
    /// object's frame of cutting (`trafo_centered() * volume matrix`).
    pub parts: Vec<(Mesh, Transform)>,
    /// Each part's map from there to the object's own frame
    /// (`ModelVolume::get_matrix`), and the object's from its own frame to
    /// that of cutting (`trafo_centered()`): the reference takes the one
    /// step after the other, in single precision between, where it asks
    /// how visible the object's surface is.
    pub volumes: Vec<Transform>,
    pub to_cutting: Transform,
}

impl Placement {
    /// Part `at` moved for cutting, by itself.
    pub fn cut(&self, at: usize) -> SlicingMesh {
        let mut cut = SlicingMesh::at(self.shift);
        let (local, to_object) = &self.parts[at];
        cut.append(local, to_object);
        cut
    }

    /// Every part of `kind` moved for cutting, together; none when the
    /// object has no part of that kind.
    pub fn cut_all(&self, object: &Object, kind: PartKind) -> Option<SlicingMesh> {
        let mut cut = SlicingMesh::at(self.shift);
        for (part, (local, to_object)) in object.parts.iter().zip(&self.parts) {
            if part.kind == kind {
                cut.append(local, to_object);
            }
        }
        (!cut.mesh.triangles.is_empty()).then_some(cut)
    }

    /// What `object`'s printed parts have painted as `kind` for supports,
    /// moved for cutting with them; none where nothing is. Its corners are
    /// numbered as the reference numbers them, the part's own first and as
    /// they are in the part (TriangleSelector.cpp `get_facets_strict`): an
    /// edge is cut from the end with the higher number.
    pub fn cut_support_paint(&self, object: &Object, kind: SeamPaint) -> Option<SlicingMesh> {
        let mut cut = SlicingMesh::at(self.shift);
        for (part, (local, to_object)) in object.parts.iter().zip(&self.parts) {
            if part.kind != PartKind::Normal {
                continue;
            }
            let painted: Vec<Facet> = (part.support_paint().into_iter())
                .filter(|facet| facet.kind == kind)
                .map(|facet| Facet {
                    corners: facet.corners,
                    filament: 0,
                })
                .collect();
            if painted.is_empty() {
                continue;
            }
            let (_, middle) = centred(&part.mesh);
            let bits = |corner: [f32; 3]| corner.map(|c| (c + 0.0).to_bits());
            let mut numbers: HashMap<[u32; 3], usize> = HashMap::new();
            for (at, corner) in local.vertices.iter().enumerate() {
                numbers.entry(bits(*corner)).or_insert(at);
            }
            let mut mesh = Mesh {
                vertices: local.vertices.clone(),
                triangles: Vec::new(),
            };
            for facet in split_at_neighbours(painted) {
                mesh.triangles.push(facet.corners.map(|corner| {
                    let corner = about(corner, middle);
                    let at = *numbers.entry(bits(corner)).or_insert_with(|| {
                        mesh.vertices.push(corner);
                        mesh.vertices.len() - 1
                    });
                    u32::try_from(at).expect("mesh exceeds u32 vertex indices")
                }));
            }
            cut.append(&mesh, to_object);
        }
        (!cut.mesh.triangles.is_empty()).then_some(cut)
    }
}

/// A model of one part, `mesh` as its file has it, standing `offset` from
/// where the file has it, cut as the reference cuts an object of one part
/// ([`placement`]): an STL or OBJ, or a project's object of one part,
/// moved there.
pub fn lone_cut(mesh: &Mesh, offset: [f64; 3]) -> SlicingMesh {
    let object = lone(mesh, offset);
    placement(&object, &object.instances[0]).cut(0)
}

/// An object of one part, `mesh`, whose one copy stands at `offset`.
fn lone(mesh: &Mesh, offset: [f64; 3]) -> Object {
    Object {
        id: 0,
        name: None,
        filament: None,
        parts: vec![crate::Part {
            name: None,
            kind: PartKind::Normal,
            filament: 1,
            own_filament: None,
            mesh: std::sync::Arc::new(mesh.clone()),
            paint: None,
            seam: None,
            transform: Transform::IDENTITY,
            decoration: false,
            text: None,
            svg: None,
            kept: None,
        }],
        instances: vec![Instance {
            transform: Transform::translation(offset),
            printable: true,
        }],
        kept: None,
    }
}

/// The surface of a copy as the reference holds it when it asks how visible
/// each place on it is (SeamPlacer.cpp `compute_global_occlusion`).
#[derive(Clone, Debug, Default)]
pub struct Surface {
    /// The triangles of its printed parts, and those of the volumes cut out
    /// of it, in the object's own frame: each part's corners about the
    /// middle of its box, moved by its own map and rounded. So two parts
    /// that meet in the file may lie the last bit of a number apart.
    pub parts: Mesh,
    pub cut: Mesh,
    /// What takes them to the frame the object is cut in, about its middle
    /// across the bed.
    pub to_cutting: Transform,
}

impl Surface {
    /// That of `instance` of `object`.
    pub fn of(object: &Object, instance: &Instance) -> Self {
        let placement = placement(object, instance);
        let mut surface = Self {
            to_cutting: placement.to_cutting,
            ..Self::default()
        };
        for ((part, (local, _)), volume) in
            (object.parts.iter().zip(&placement.parts)).zip(&placement.volumes)
        {
            let to = match part.kind {
                PartKind::Normal => &mut surface.parts,
                PartKind::Negative => &mut surface.cut,
                _ => continue,
            };
            let first = to.vertices.len() as u32;
            (to.vertices).extend(
                (local.vertices.iter())
                    .map(|vertex| volume.apply(vertex.map(f64::from)).map(|c| c as f32)),
            );
            // One turned inside out has its first two corners swapped
            // (`its_transform`): which comes first matters to where the
            // samples fall.
            let mirrored = volume.is_mirrored();
            to.triangles.extend(local.triangles.iter().map(|triangle| {
                let [a, b, c] = triangle.map(|corner| corner + first);
                if mirrored { [b, a, c] } else { [a, b, c] }
            }));
        }
        surface
    }

    /// That of a model of one part, standing `offset` from where its file
    /// has it ([`lone_cut`]).
    pub fn lone(mesh: &Mesh, offset: [f64; 3]) -> Self {
        let object = lone(mesh, offset);
        Self::of(&object, &object.instances[0])
    }

    /// Makes the copy larger, across the bed about its object's middle and
    /// upwards about the bed.
    pub fn stretch(&mut self, across: f64, up: f64) {
        for row in &mut self.to_cutting.rows {
            for (c, by) in row.iter_mut().zip([across, across, up]) {
                *c *= by;
            }
        }
    }
}

/// `instance` of `object` placed as the reference places it.
///
/// - Each part is made as `ModelObject::add_volume` makes it: its mesh
///   moved to the middle of its box ([`centred`]), its map the file's
///   (the component's) after that middle (bbs_3mf.cpp
///   `_generate_volumes_new`: `comp_transformation *
///   volume->get_transformation()`).
/// - An object of one part has the part's offset moved into each copy's
///   (bbs_3mf.cpp, "If instances contain a single volume, the volume
///   offset should be 0,0,0"), when the part does not already stand where
///   its first copy does (Eigen `isApprox`).
/// - A copy is cut without its offset across the bed
///   (PrintApply.cpp `print_objects_from_model_object`, the offset cut off
///   toward zero into the copy's shift), about the middle of the box of
///   the object's printed parts under its first copy without the offset
///   (`ModelObject::raw_bounding_box`, in double precision), turned about
///   Z by how far this copy is turned from the first; that middle, cut
///   off toward zero, is added to the shift (PrintObject.cpp
///   `PrintObject::PrintObject`, `set_instances`, `trafo_centered`).
pub fn placement(object: &Object, instance: &Instance) -> Placement {
    let mut parts: Vec<(Mesh, Transform)> = (object.parts.iter())
        .map(|part| {
            let (local, middle) = centred(&part.mesh);
            (local, Transform::translation(middle).then(&part.transform))
        })
        .collect();
    let mut first = object
        .instances
        .first()
        .map_or(instance.transform, |first| first.transform);
    let mut this = instance.transform;
    if let [(_, volume)] = parts.as_mut_slice() {
        let world_volume = volume.then(&first).rows[3];
        let world_instance = first.rows[3];
        let norm = |v: [f64; 3]| v.iter().map(|c| c * c).sum::<f64>().sqrt();
        let apart = norm(std::array::from_fn(|c| world_volume[c] - world_instance[c]));
        if apart > 1e-12 * norm(world_volume).min(norm(world_instance)) {
            first.rows[3] = world_volume;
            this.rows[3] = volume.then(&this).rows[3];
            volume.rows[3] = [0.0; 3];
        }
    }
    let offset = this.rows[3];
    let mut first_linear = first;
    first_linear.rows[3] = [0.0; 3];
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for (part, (local, volume)) in object.parts.iter().zip(&parts) {
        if part.kind != PartKind::Normal {
            continue;
        }
        let placed = volume.then(&first_linear);
        for vertex in &local.vertices {
            let p = placed.apply(vertex.map(f64::from));
            for c in 0..2 {
                lo[c] = lo[c].min(p[c]);
                hi[c] = hi[c].max(p[c]);
            }
        }
    }
    let mut size = [0, 0];
    let middle = if lo[0] > hi[0] {
        [0, 0]
    } else {
        let (mut wide, mut deep) = (hi[0] - lo[0], hi[1] - lo[1]);
        let (mut x, mut y) = ((lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5);
        // How far this copy is turned about Z from the first: the turn
        // that takes the first's linear map to this one's. Copies that
        // differ in anything else are cut apart by the reference too, and
        // it reads the turn about Z alone off them as well.
        let mut linear = this;
        linear.rows[3] = [0.0; 3];
        if let Some(back) = first_linear.inverse() {
            let turn = back.then(&linear).rows;
            let angle = turn[0][1].atan2(turn[0][0]);
            // libslic3r.h `EPSILON`.
            if angle.abs() > 1e-4 {
                let (sin, cos) = angle.sin_cos();
                (x, y) = (cos * x - sin * y, sin * x + cos * y);
                // The box round the turned box (`BoundingBoxf3::transformed`).
                let (cos, sin) = (cos.abs(), sin.abs());
                (wide, deep) = (cos * wide + sin * deep, sin * wide + cos * deep);
            }
        }
        size = [new_scale(wide), new_scale(deep)];
        [new_scale(x), new_scale(y)]
    };
    // The copy's map without its offset across the bed, then the middle
    // taken off (`trafo_centered`: `unscale` multiplies by the scaling
    // factor).
    let mut centring = this;
    centring.rows[3] = [
        -(middle[0] as f64 * 0.000_001),
        -(middle[1] as f64 * 0.000_001),
        offset[2],
    ];
    let volumes = (parts.iter()).map(|(_, volume)| *volume).collect();
    for (_, volume) in &mut parts {
        *volume = volume.then(&centring);
    }
    Placement {
        volumes,
        to_cutting: centring,
        shift: [
            new_scale(offset[0]) + middle[0],
            new_scale(offset[1]) + middle[1],
        ],
        size,
        parts,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use edge_mesh::primitives::cuboid;

    use super::*;
    use crate::Part;

    fn part(low: [f32; 3], high: [f32; 3], filament: usize) -> Part {
        Part {
            name: None,
            kind: PartKind::Normal,
            filament,
            own_filament: Some(filament),
            mesh: Arc::new(Mesh::from_triangle_soup(cuboid(low, high))),
            paint: None,
            seam: None,
            transform: Transform::IDENTITY,
            decoration: false,
            text: None,
            svg: None,
            kept: None,
        }
    }

    fn object(parts: Vec<Part>, at: [f64; 3]) -> Object {
        Object {
            id: 1,
            name: None,
            filament: None,
            parts,
            instances: vec![Instance {
                transform: Transform::translation(at),
                printable: true,
            }],
            kept: None,
        }
    }

    /// The extent across the bed of part `at` as cut, in coordinate units
    /// from the object's middle.
    fn across(placement: &Placement, at: usize) -> (f32, f32) {
        let cut = placement.cut(at);
        let xs = cut.mesh.vertices.iter().map(|v| v[0]);
        (
            xs.clone().fold(f32::INFINITY, f32::min),
            xs.fold(f32::NEG_INFINITY, f32::max),
        )
    }

    /// m2b_three: three blocks side by side in the file's own coordinates,
    /// 155 to 168.3, 168.3 to 181.7 and 181.7 to 195 mm (single
    /// precision). The pinned build, under lldb, measures its first
    /// layer's pieces (after 0.15 mm of elephant foot compensation on the
    /// outside) from -19849992 to -6699997, from -6699997 to 6699989 and
    /// from 6699989 to 19849992 units about the object's middle, 175 mm
    /// across: the end blocks 8 units apart in width, as each part is
    /// centred in single precision about its own middle first.
    #[test]
    fn parts_are_cut_where_the_reference_cuts_them() {
        let threetone = object(
            vec![
                part([155.0, 150.0, 0.0], [168.3, 170.0, 6.0], 1),
                part([168.3, 150.0, 0.0], [181.7, 170.0, 4.0], 2),
                part([181.7, 150.0, 0.0], [195.0, 170.0, 2.0], 3),
            ],
            [0.0; 3],
        );
        let placement = placement(&threetone, &threetone.instances[0]);
        assert_eq!(placement.shift, [175_000_000, 160_000_000]);
        assert_eq!(across(&placement, 0), (-19_999_992.0, -6_699_989.0));
        assert_eq!(across(&placement, 1), (-6_699_997.0, 6_699_997.0));
        assert_eq!(across(&placement, 2), (6_699_989.0, 19_999_992.0));
    }

    /// An object of one part has the part's place moved into the copy's
    /// offset: it is cut about its own middle, and the copy's shift is
    /// where that middle stands, the offset cut off toward zero.
    #[test]
    fn a_lone_part_moves_its_place_into_its_copy() {
        let block = object(
            vec![part([0.0, 0.0, 0.0], [10.3, 10.0, 2.0], 1)],
            [100.0, 50.0, 0.0],
        );
        let placement = placement(&block, &block.instances[0]);
        assert_eq!(placement.parts[0].1.rows[3], [0.0, 0.0, 1.0]);
        let middle = 100.0 + (0.0 + f64::from(10.3f32)) / 2.0;
        assert_eq!(placement.shift, [new_scale(middle), 55_000_000]);
        let (low, high) = across(&placement, 0);
        assert_eq!(low, -high);
    }

    /// What is painted for supports is cut as the part is: its corners are
    /// the part's own, to the last bit and by the same numbers, and those of
    /// a triangle painted in pieces come after them.
    #[test]
    fn paint_for_supports_is_cut_with_the_parts_own_corners() {
        // A triangle painted whole, and one split in four with one painted.
        let codes = [(1, "4".to_owned()), (3, "40003".to_owned())];
        let block = part([0.1, 0.0, 0.0], [10.3, 7.7, 2.0], 1);
        let mut block = object(
            vec![block.with_paint(crate::PaintKind::Supports, &codes)],
            [100.0, 50.0, 0.0],
        );
        block
            .parts
            .push(part([20.0, 0.0, 0.0], [30.0, 7.7, 2.0], 1));
        let placement = placement(&block, &block.instances[0]);
        let own = placement.cut(0).mesh;
        let painted = placement
            .cut_support_paint(&block, SeamPaint::Enforcer)
            .unwrap()
            .mesh;
        assert_eq!(painted.vertices[..own.vertices.len()], own.vertices[..]);
        assert_eq!(painted.triangles[0], own.triangles[1]);
        assert_eq!(painted.triangles.len(), 2);
        let new = (painted.triangles[1].iter())
            .filter(|at| **at as usize >= own.vertices.len())
            .count();
        assert_eq!(new, 2);
        assert!(
            (placement.cut_support_paint(&block, SeamPaint::Blocker)).is_none(),
            "nothing keeps supports off"
        );
    }
}
