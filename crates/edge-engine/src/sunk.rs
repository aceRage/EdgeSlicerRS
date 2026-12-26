//! Objects sunk into the bed: moved down until a part of them is under it,
//! which is then not printed (Selection.cpp `translate`,
//! `ensure_not_below_bed`, `drop`; GLCanvas3D.cpp `do_move`; AutoDrop.cpp
//! `auto_drop_shift`).

use edge_mesh::Transform;

use super::{Bed, Model, Reach, SINKING, Shape, refused};
use crate::Failure;
use crate::load::LEAST_OVER;

/// Whether a transform only moves what another one places: what they do
/// besides moving is the same.
pub(super) fn only_moves(was: &Transform, to: &Transform) -> bool {
    (0..3).all(|r| (0..3).all(|c| (was.rows[r][c] - to.rows[r][c]).abs() < 1e-9))
}

impl Shape {
    /// The corners of its printed material over the bed where `transform`
    /// puts it, each triangle cut off at the bed (TriangleMesh.cpp
    /// `transformed_bounding_box` over a height); none if all of it is
    /// under the bed.
    pub(super) fn reach_over_bed(&self, transform: &Transform) -> Option<Reach> {
        let mut reach: Option<Reach> = None;
        self.over_bed(transform, |point| {
            let [low, high] = reach.get_or_insert([point, point]);
            for axis in 0..3 {
                low[axis] = low[axis].min(point[axis]);
                high[axis] = high[axis].max(point[axis]);
            }
        });
        reach
    }

    /// The corners of its printed material over the bed where `transform`
    /// puts it, and where its edges go through the bed.
    pub(super) fn over_bed(&self, transform: &Transform, mut add: impl FnMut([f64; 3])) {
        for part in self.printed() {
            let placed = part.transform.then(transform);
            let points: Vec<[f64; 3]> = (part.mesh.vertices.iter())
                .map(|vertex| placed.apply(vertex.map(f64::from)))
                .collect();
            for triangle in &part.mesh.triangles {
                let corners = triangle.map(|at| points[at as usize]);
                for (from, to) in [(0, 1), (1, 2), (2, 0)] {
                    let (a, b) = (corners[from], corners[to]);
                    if a[2] >= 0.0 {
                        add(a);
                    }
                    if (a[2] < 0.0) != (b[2] < 0.0) {
                        let t = a[2] / (a[2] - b[2]);
                        add([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, 0.0]);
                    }
                }
            }
        }
    }
}

impl Model {
    /// Stands a copy where a transform puts it in the scene. One that is
    /// only moved may be sunk into the bed so (`do_move`): what floats is
    /// brought down, what reaches under the bed stays there. One that is
    /// turned or sized too stands on the bed again if it did
    /// ([`Model::stand_in_scene`]).
    pub(super) fn stand_moved(&mut self, bed: Option<&Bed>, copy: u64, scene: Transform) {
        match self.in_scene(bed, copy) {
            Some((was, _)) if only_moves(&was, &scene) => self.stand_sunk(bed, copy, scene),
            _ => self.stand_in_scene(bed, copy, scene),
        }
    }

    /// What a move leaves of a copy: down on the bed if it floats and its
    /// object has "Auto-Drop" on, else as deep as it was put, but that a
    /// little of it stays over the bed (`ensure_not_below_bed`).
    pub(super) fn stand_sunk(&mut self, bed: Option<&Bed>, copy: u64, scene: Transform) {
        let Some((object, _)) = self.find(copy) else {
            return;
        };
        let object = &self.objects[object];
        let up = match object.shape.reach(&scene) {
            Some([low, _]) if object.auto_drop() && low[2] > SINKING => -low[2],
            Some([_, high]) if high[2] < LEAST_OVER => LEAST_OVER - high[2],
            _ => 0.0,
        };
        let scene = match up == 0.0 {
            true => scene,
            false => scene.then(&Transform::translation([0.0, 0.0, up])),
        };
        self.stand_just_there(bed, copy, scene);
    }

    /// How deep a copy reaches under the bed, in mm: 0 for one that stands
    /// on it or over it (GLCanvas3D.cpp `is_object_sinking`).
    pub fn sunk(&self, copy: u64) -> f64 {
        (self.find(copy))
            .and_then(|(object, at)| self.objects[object].copies[at].reach)
            .filter(|[low, high]| low[2] < SINKING && high[2] >= SINKING)
            .map_or(0.0, |[low, _]| -low[2])
    }

    /// "Drop": moves copies along Z together so that the lowest point of
    /// them touches the bed, also those whose object has "Auto-Drop" off
    /// (Selection.cpp `drop`); then what a move brings down comes down.
    pub fn drop_to_bed(&mut self, bed: Option<&Bed>, copies: &[u64]) -> Result<(), Failure> {
        for copy in copies {
            self.copy_at(*copy)?;
        }
        if copies.is_empty() {
            return Err(refused("nothing to put on the bed"));
        }
        self.settle(bed);
        let placed: Vec<_> = (copies.iter())
            .filter_map(|copy| Some((*copy, self.in_scene(bed, *copy)?)))
            .collect();
        let lowest = (placed.iter())
            .filter_map(|(_, (_, reach))| reach.map(|[low, _]| low[2]))
            .fold(f64::INFINITY, f64::min);
        if !lowest.is_finite() {
            return Err(refused("the object has nothing printed in it"));
        }
        let up = Transform::translation([0.0, 0.0, -lowest]);
        for (copy, (scene, _)) in placed {
            self.stand_sunk(bed, copy, scene.then(&up));
        }
        Ok(())
    }

    /// Moves what stands on each plate, together, to the middle of its bed
    /// where any of it reaches over the edge, and says how many plates that
    /// was: what a smaller bed than the project was made for leaves off it
    /// (PartPlate.cpp `center_layout_of_overflowing_plates`). What has its
    /// middle beside the bed stays there.
    pub fn centre_overflowing(&mut self, bed: &Bed) -> usize {
        self.settle(Some(bed));
        let (min, max) = (bed.min, bed.max);
        let mut moved = 0;
        for plate in 0..self.plates.len() {
            let on: Vec<(u64, Reach)> = (self.plates[plate].order.iter())
                .filter_map(|copy| {
                    let (object, at) = self.find(*copy)?;
                    Some((*copy, self.objects[object].copies[at].reach?))
                })
                .filter(|(_, [low, high])| {
                    (0..2).all(|axis| {
                        let middle = (low[axis] + high[axis]) / 2.0;
                        middle >= min[axis] && middle <= max[axis]
                    })
                })
                .collect();
            let all = |axis: usize| {
                (on.iter()).fold(
                    (f64::INFINITY, f64::NEG_INFINITY),
                    |(from, to), (_, own)| (from.min(own[0][axis]), to.max(own[1][axis])),
                )
            };
            let reach = [all(0), all(1)];
            if on.is_empty() || (0..2).all(|at| reach[at].0 >= min[at] && reach[at].1 <= max[at]) {
                continue;
            }
            let by = [0, 1].map(|at| (min[at] + max[at] - reach[at].0 - reach[at].1) / 2.0);
            let across = Transform::translation([by[0], by[1], 0.0]);
            for (copy, _) in on {
                if let Some((scene, _)) = self.in_scene(Some(bed), copy) {
                    self.stand_sunk(Some(bed), copy, scene.then(&across));
                }
            }
            moved += 1;
        }
        moved
    }

    /// "Drop" for parts of an object, as they stand in one copy of it: they
    /// move along the scene's Z within their object until the lowest point
    /// of them touches the bed.
    pub fn drop_parts(
        &mut self,
        bed: Option<&Bed>,
        copy: u64,
        parts: &[u64],
    ) -> Result<(), Failure> {
        let (at, _) = self.copy_at(copy)?;
        let found = self.parts_at(at, parts)?;
        self.settle(bed);
        let (scene, _) = self
            .in_scene(bed, copy)
            .ok_or_else(|| refused(format!("there is no copy {copy}")))?;
        let back = scene
            .inverse()
            .ok_or_else(|| refused("the object is squashed flat"))?;
        let object = &self.objects[at];
        let lowest = (found.iter())
            .map(|index| &object.shape.parts[*index])
            .flat_map(|part| {
                let placed = part.transform.then(&scene);
                (part.mesh.vertices.iter()).map(move |p| placed.apply(p.map(f64::from))[2])
            })
            .fold(f64::INFINITY, f64::min);
        if !lowest.is_finite() {
            return Err(refused("the part has no mesh"));
        }
        let up = Transform::translation([0.0, 0.0, -lowest]);
        let to: Vec<(u64, Transform)> = (found.iter())
            .map(|index| {
                let stands = object.shape.parts[*index].transform.then(&scene);
                (object.shape.ids[*index], stands.then(&up).then(&back))
            })
            .collect();
        let object = object.id;
        self.set_part_transforms(bed, object, &to)
    }
}
