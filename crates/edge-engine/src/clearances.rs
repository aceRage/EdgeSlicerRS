//! What the head clears while a plate is printed object by object, for
//! showing it before the plate is sliced: round which outline each copy
//! needs room, and how high it may stand (GLCanvas3D.cpp
//! `update_sequential_clearance`, SequentialPrintClearance.hpp, and
//! PartPlate.cpp `render_height_limit`).
//!
//! The reference holds the copies to the order of the object list there,
//! though it prints them in the one the head allows, and so calls a copy
//! too tall whose plate it then slices. Here the slice's own rule says it
//! ([`crate::sequential`]). As there, neither a copy's raft nor a prime
//! tower of its own is counted before slicing.

use edge_3mf::PartKind;
use edge_config::Settings;
use edge_geom::{scaled, unscaled};
use edge_mesh::Transform;

use crate::sequential::{self, Heights, Info};
use crate::{Bed, Failure, Model, Shape};

/// One copy's room, in mm in the scene.
#[derive(Clone, Debug, PartialEq)]
pub struct Clearance {
    pub copy: u64,
    /// The outline no other copy's may cross.
    pub outline: Vec<[f64; 2]>,
    /// How far over the bed it ends.
    pub top: f64,
    /// How high it may stand in the order it is printed in.
    pub allowed: f64,
}

/// The room the head needs on a plate.
#[derive(Clone, Debug, PartialEq)]
pub struct Clearances {
    /// The height of the rods over the bed, in mm.
    pub rod: f64,
    /// The height of the lid.
    pub lid: f64,
    /// Whether it is printed object by object.
    pub by_object: bool,
    /// The copies on the plate; none where it is printed layer by layer
    /// round a prime tower the head goes back down to.
    pub copies: Vec<Clearance>,
}

/// The points of a copy over the bed, as far as they shape its outline.
fn corners(shape: &Shape, placed: &Transform) -> Vec<[f64; 3]> {
    let Some(hull) = shape.hull() else {
        return printed(shape, placed)
            .flat_map(|(points, _)| points)
            .collect();
    };
    let points: Vec<[f64; 3]> = hull.points.iter().map(|at| placed.apply(*at)).collect();
    let mut over: Vec<[f64; 3]> = points.iter().copied().filter(|at| at[2] >= 0.0).collect();
    if over.len() == points.len() {
        return over;
    }
    for triangle in &hull.triangles {
        for (from, to) in [(0, 1), (1, 2), (2, 0)] {
            let (a, b) = (
                points[triangle[from] as usize],
                points[triangle[to] as usize],
            );
            if (a[2] < 0.0) != (b[2] < 0.0) {
                let t = a[2] / (a[2] - b[2]);
                over.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, 0.0]);
            }
        }
    }
    over
}

/// Each printed part's points where it is placed, and its triangles.
fn printed<'a>(
    shape: &'a Shape,
    placed: &'a Transform,
) -> impl Iterator<Item = (Vec<[f64; 3]>, &'a [[u32; 3]])> {
    (shape.parts().iter())
        .filter(|part| part.kind == PartKind::Normal)
        .map(|part| {
            let placed = part.transform.then(placed);
            let points = (part.mesh.vertices.iter())
                .map(|at| placed.apply(at.map(f64::from)))
                .collect();
            (points, &part.mesh.triangles[..])
        })
}

/// From the front to the back of what stands higher than `rod`: a triangle
/// with a corner above it counts whole, as when slicing.
fn above(shape: &Shape, placed: &Transform, rod: f64) -> Option<(i64, i64)> {
    let mut span: Option<(f64, f64)> = None;
    for (points, triangles) in printed(shape, placed) {
        for triangle in triangles {
            let corners = triangle.map(|at| points[at as usize]);
            if corners.iter().any(|at| at[2] > rod) {
                for [_, y, _] in corners {
                    span = Some(span.map_or((y, y), |(lo, hi)| (lo.min(y), hi.max(y))));
                }
            }
        }
    }
    span.map(|(lo, hi)| (scaled(lo), scaled(hi)))
}

impl Model {
    /// The room the head needs on plate `plate` (its place among the
    /// plates) with the project's `settings`; none on one printed layer by
    /// layer, unless the head goes back down to its prime tower at every
    /// change of filament ("No sparse layers"). `moved` are copies that
    /// stand elsewhere in the scene while they are dragged.
    pub fn clearances(
        &self,
        bed: &Bed,
        plate: usize,
        settings: &Settings,
        moved: &[(u64, Transform)],
    ) -> Result<Option<Clearances>, Failure> {
        let Some(own) = self.plates().get(plate) else {
            return Ok(None);
        };
        let limits = Heights::of(settings)?;
        let mut found = Clearances {
            rod: limits.rod,
            lid: limits.lid,
            by_object: true,
            copies: Vec::new(),
        };
        let sequence = own.settings().print_sequence;
        if sequence.as_deref().or(settings.text("print_sequence")) != Some("by object") {
            let on = |key: &str| settings.flag(key).ok().flatten() == Some(true);
            let back_down = on("enable_prime_tower")
                && on("wipe_tower_no_sparse_layers")
                && self.filaments_printed(Some(own.id()), settings).len() > 1;
            found.by_object = false;
            return Ok(back_down.then_some(found));
        }
        let origin = bed.origin(plate, self.plates().len());
        let mut standing = Vec::new();
        for object in self.objects() {
            for copy in object.copies().iter().filter(|copy| copy.printable()) {
                let to = (moved.iter())
                    .find(|(id, _)| *id == copy.id())
                    .map(|(_, to)| *to)
                    .or_else(|| self.in_scene(Some(bed), copy.id()).map(|(to, _)| to));
                let Some(to) = to else { continue };
                let points = corners(object.shape(), &to);
                let spans = |axis: usize| {
                    (points.iter()).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), at| {
                        (lo.min(at[axis]), hi.max(at[axis]))
                    })
                };
                let on = |axis: usize, from: f64| {
                    let (lo, hi) = spans(axis);
                    lo < bed.max[axis] + from && hi > bed.min[axis] + from
                };
                if on(0, origin.0) && on(1, origin.1) {
                    let top = spans(2).1;
                    standing.push((copy.id(), object.shape(), to, points, top));
                }
            }
        }
        let tops = standing.iter().map(|(.., top)| *top);
        let (distance, _) = sequential::distance_of(tops, settings)?;
        let mut infos = Vec::with_capacity(standing.len());
        for (_, shape, to, points, top) in &standing {
            let outline = sequential::hull_of(points.iter().map(|at| (at[0], at[1])));
            let grown = sequential::grown(outline, distance)?;
            let (min_y, max_y) = sequential::deep(&grown);
            let above_rod = (*top > limits.rod)
                .then(|| above(shape, to, limits.rod))
                .flatten();
            infos.push(Info {
                grown,
                min_y,
                max_y,
                height: *top,
                above_rod,
            });
        }
        let (_, allowed) = sequential::settle(&infos, &limits);
        for (at, (copy, .., top)) in standing.iter().enumerate() {
            let outline = (infos[at].grown.first())
                .map(|region| &region.contour.points[..])
                .unwrap_or_default();
            found.copies.push(Clearance {
                copy: *copy,
                outline: (outline.iter())
                    .map(|p| [unscaled(p.x), unscaled(p.y)])
                    .collect(),
                top: *top,
                allowed: allowed[at],
            });
        }
        Ok(Some(found))
    }
}

#[cfg(test)]
mod tests {
    use edge_mesh::{Mesh, primitives};

    use super::*;

    const BED: Bed = Bed {
        min: [0.0, 0.0],
        max: [270.0, 270.0],
    };

    /// Copies of a 15 mm block, `height` mm high, about where they stand.
    fn blocks(height: f32, at: &[[f64; 2]]) -> (Model, Vec<(u64, Transform)>) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("block.stl");
        let mesh =
            Mesh::from_triangle_soup(primitives::cuboid([-7.5, -7.5, 0.0], [7.5, 7.5, height]));
        std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
        let mut model = Model::open(&path).unwrap();
        model.settle(Some(&BED));
        let first = model.objects()[0].copies()[0].id();
        for _ in 1..at.len() {
            model.clone_copies(Some(&BED), &[first], None).unwrap();
        }
        // The object's own middle may not be its mesh's.
        let copies: Vec<u64> = (model.objects().iter())
            .flat_map(|object| object.copies())
            .map(|copy| copy.id())
            .collect();
        let moved = (copies.iter().zip(at))
            .map(|(id, [x, y])| {
                let (to, reach) = model.in_scene(Some(&BED), *id).unwrap();
                let [low, high] = reach.unwrap();
                let by = [
                    x - (low[0] + high[0]) / 2.0,
                    y - (low[1] + high[1]) / 2.0,
                    0.0,
                ];
                (*id, to.then(&Transform::translation(by)))
            })
            .collect();
        (model, moved)
    }

    /// A U1's head: 72.5 mm across, rods 27.5 mm up, lid 140 mm.
    fn u1(extra: &str) -> Settings {
        Settings::from_json(&format!(
            r#"{{"extruder_clearance_radius": "72.5", "extruder_clearance_height_to_rod": "27.5",
                "extruder_clearance_height_to_lid": "140", "printable_height": "270",
                "nozzle_height": "2.5", {extra}}}"#
        ))
        .unwrap()
    }

    fn room(height: f32, at: &[[f64; 2]]) -> Vec<Clearance> {
        let (model, moved) = blocks(height, at);
        let settings = u1(r#""print_sequence": "by object""#);
        let found = model.clearances(&BED, 0, &settings, &moved).unwrap();
        found.unwrap().copies
    }

    #[test]
    fn a_dragged_copy_shows_the_room_it_needs_and_how_high_it_may_stand() {
        // Level across the bed, both above the rods: one is too tall.
        let level = room(40.0, &[[50.0, 130.0], [200.0, 130.0]]);
        let highest: Vec<f64> = level.iter().map(|one| one.allowed).collect();
        assert_eq!(highest, [27.5, 270.0]);
        assert!((level[0].top - 40.0).abs() < 1e-6);
        // Half the head round the block, a hair less.
        let least = (level[0].outline.iter()).fold(f64::INFINITY, |least, at| least.min(at[0]));
        assert!((least - (50.0 - 7.5 - 36.15)).abs() < 0.01, "{least}");
        // One at the front and one at the back may both be so high.
        let apart = room(40.0, &[[50.0, 40.0], [200.0, 220.0]]);
        assert!(apart.iter().all(|one| one.top <= one.allowed));
        // A copy beside the plate is not in the way.
        assert_eq!(room(40.0, &[[50.0, 130.0], [500.0, 130.0]]).len(), 1);
    }

    #[test]
    fn a_plate_printed_layer_by_layer_has_no_room_to_show() {
        let (model, moved) = blocks(40.0, &[[50.0, 130.0]]);
        let settings = u1(r#""print_sequence": "by layer""#);
        let found = model.clearances(&BED, 0, &settings, &moved).unwrap();
        assert_eq!(found, None);
    }

    #[test]
    fn of_a_sunk_copy_only_what_is_over_the_bed_counts() {
        let (model, moved) = blocks(40.0, &[[50.0, 130.0]]);
        let sunk = [(
            moved[0].0,
            moved[0].1.then(&Transform::translation([0.0, 0.0, -15.0])),
        )];
        let settings = u1(r#""print_sequence": "by object""#);
        let found = model.clearances(&BED, 0, &settings, &sunk).unwrap();
        assert!((found.unwrap().copies[0].top - 25.0).abs() < 1e-6);
    }

    #[test]
    fn a_dragged_copy_is_told_to_stand_over_the_edge_before_it_is_let_go() {
        use crate::{BedEdge, Standing, Stands};
        let (model, moved) = blocks(40.0, &[[130.0, 130.0]]);
        let (copy, start) = moved[0];
        let plate = model.plates()[0].id();
        let at = |x: f64, z: f64, edge: Option<&BedEdge>, height: f64| {
            let to = start.then(&Transform::translation([x, 0.0, z]));
            let stands = model.stands_at(&BED, edge, Some(height), copy, &to);
            stands.unwrap()
        };
        let on = |how: Standing| Stands {
            plate: Some(plate),
            how,
        };
        assert_eq!(at(0.0, 0.0, None, 270.0), on(Standing::On));
        assert_eq!(at(127.0, 0.0, None, 270.0), on(Standing::On));
        assert_eq!(at(140.0, 0.0, None, 270.0), on(Standing::OverTheEdge));
        // Lifted, or on a printer that is not so high.
        assert_eq!(at(0.0, 240.0, None, 270.0), on(Standing::TooHigh));
        assert_eq!(at(0.0, 0.0, None, 39.0), on(Standing::TooHigh));
        assert_eq!(at(0.0, 0.0, None, 40.0), on(Standing::On));
        // Sunk so far that what is over the bed is not so high.
        assert_eq!(at(0.0, -5.0, None, 36.0), on(Standing::On));
        // Beside the bed it is on no plate, and nothing is wrong with it.
        let off = Stands {
            plate: None,
            how: Standing::Off,
        };
        assert_eq!(at(400.0, 0.0, None, 270.0), off);
        // A round bed ends before the corners of the box round it.
        let round = BedEdge::Round {
            middle: [135.0, 135.0],
            radius: 135.0,
        };
        assert_eq!(at(120.0, 0.0, Some(&round), 270.0), on(Standing::On));
        let corner = start.then(&Transform::translation([110.0, 110.0, 0.0]));
        let stands = |edge| model.stands_at(&BED, edge, None, copy, &corner).unwrap();
        assert_eq!(stands(Some(&round)), on(Standing::OverTheEdge));
        assert_eq!(stands(None), on(Standing::On));
    }
}
