//! What the head clears on a plate, for showing it before the plate is
//! sliced: round which outline each copy printed object by object needs
//! room, and how high it may stand (GLCanvas3D.cpp
//! `update_sequential_clearance`, SequentialPrintClearance.hpp, and
//! PartPlate.cpp `render_height_limit`); the same beside a prime tower that
//! leaves out layers ("No sparse layers", GLCanvas3D.cpp
//! `update_compacted_wipe_tower_clearance`); and why the plate would be
//! refused as it stands (Print.cpp `Print::validate`).
//!
//! The reference holds the copies to the order of the object list there,
//! though it prints them in the one the head allows, and so calls a copy
//! too tall whose plate it then slices; and while a copy is dragged it
//! counts neither its raft nor a prime tower of its own, which its check
//! before slicing does. Here the slice's own rule says it, with both
//! ([`crate::sequential`], `edge_tower::around`).

use std::collections::BTreeMap;

use edge_3mf::PartKind;
use edge_config::Settings;
use edge_geom::{Polygon, unscaled};
use edge_mesh::{Mesh, Transform};
use edge_tower::TowerSettings;

use crate::object_towers::{Plan, Wish};
use crate::pipeline::{printing, tower_wish, wall_filaments};
use crate::sequential::{self, Copy, Heights, InTheWay, Unit};
use crate::{Bed, Chosen, Failure, Model, Overrides, Shape};

/// One copy's room, in mm in the scene.
#[derive(Clone, Debug, PartialEq)]
pub struct Clearance {
    pub copy: u64,
    /// The outline no other copy's may cross, its own prime tower's ground
    /// included; beside a lower prime tower no ring round that.
    pub outline: Vec<[f64; 2]>,
    /// How far over the bed it ends, raft and all.
    pub top: f64,
    /// How high it may stand in the order it is printed in.
    pub allowed: f64,
    /// Whether it is too close to another.
    pub meets: bool,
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
    /// Whether the head goes back down to a prime tower lower than the
    /// print, so that rods and lid matter layer by layer too.
    pub back_down: bool,
    /// The copies on the plate; none where nothing asks for room.
    pub copies: Vec<Clearance>,
    /// Round such a prime tower, where the nozzle and the head's body go.
    pub rings: Vec<Vec<[f64; 2]>>,
    /// Why the plate would not be sliced.
    pub refused: Vec<InTheWay>,
}

impl Clearances {
    /// Whether an object is in the head's way beside a lower prime tower.
    pub fn tower_in_the_way(&self) -> bool {
        self.back_down
            && self
                .copies
                .iter()
                .any(|copy| copy.top > copy.allowed + 1e-4)
    }
}

/// What of a plate's settings and objects the room goes by, whichever way
/// its copies are dragged: made once ([`Model::room`]).
#[derive(Debug)]
pub struct Room {
    /// The settings the plate is sliced with.
    settings: Settings,
    first_layer_height: f64,
    /// How far each object's raft lifts it, by its place in the project, and
    /// the plate's own raft for one from another plate.
    lifts: BTreeMap<usize, f64>,
    raft: f64,
    /// What each object's own prime tower depends on, and what they are all
    /// laid by; none where the copies get none.
    wishes: BTreeMap<usize, Wish>,
    towers: Option<TowerSettings>,
    /// The filaments printed in, from 1.
    used: Vec<usize>,
    /// How much larger the copies are printed for their plastic to shrink.
    across: f64,
}

impl Room {
    /// Has the plate's prime tower, the plate at `index`, stand with its
    /// corner at `at`: where it is drawn, which is not where the project says
    /// when it no longer fits there.
    pub fn stand_tower(&mut self, index: usize, at: [f64; 2]) {
        for (key, at) in crate::TOWER_PLACE.into_iter().zip(at) {
            let mut places: Vec<String> =
                (self.settings.texts(key)).map_or_else(Vec::new, <[String]>::to_vec);
            let first = places.first().cloned().unwrap_or_default();
            places.resize(places.len().max(index + 1), first);
            places[index] = format!("{at}");
            self.settings.insert(key, edge_config::Value::Many(places));
        }
    }
}

/// A copy as it would be printed where it stands now.
struct Standing<'a> {
    copy: u64,
    object: usize,
    name: &'a str,
    /// The corners of its hull over the bed, on the plate.
    mesh: Mesh,
    middle: [f64; 2],
    shape: &'a Shape,
    placed: Transform,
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
fn above(shape: &Shape, placed: &Transform, rod: f64) -> Option<(f64, f64)> {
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
    span
}

/// Whether `key` is on.
fn on(settings: &Settings, key: &str) -> bool {
    settings.flag(key).ok().flatten() == Some(true)
}

/// Whether the head goes back down to a prime tower that is lower than what
/// is printed in `filaments` filaments (Print.cpp
/// `wipe_tower_sparse_layers_skipped`).
fn goes_back_down(settings: &Settings, filaments: usize) -> bool {
    on(settings, "enable_prime_tower")
        && on(settings, "wipe_tower_no_sparse_layers")
        && filaments > 1
}

impl Model {
    /// Whether anything about plate `plate` (its number) with the project's
    /// `settings` asks for a look at where its copies stand: most plates are
    /// printed layer by layer on a bed without areas to keep clear.
    pub fn needs_room(&self, plate: u32, settings: &Settings) -> bool {
        let Some(own) = self.plates().iter().find(|own| own.id() == plate) else {
            return false;
        };
        let sequence = own.settings().print_sequence;
        sequence.as_deref().or(settings.text("print_sequence")) == Some("by object")
            || crate::bed_marks(settings).is_ok_and(|marks| !marks.excluded.is_empty())
            || goes_back_down(settings, 2)
                && self.filaments_printed(Some(plate), settings).len() > 1
    }

    /// The objects on plate `plate` (its number) that stand in another's
    /// outline, each named once, for a plate printed layer by layer
    /// (Print.cpp `layered_print_cleareance_valid`): their paths may cross.
    /// It is only a warning, as one may well stand in the hollow of another;
    /// the finished paths are looked through for it.
    pub fn crowded(&self, bed: &Bed, plate: u32) -> Result<Vec<&str>, Failure> {
        let Some(at) = self.plates().iter().position(|own| own.id() == plate) else {
            return Ok(Vec::new());
        };
        let origin = bed.origin(at, self.plates().len());
        let mut before: Vec<(Polygon, [i64; 4])> = Vec::new();
        let mut names = Vec::new();
        for one in self.standing_on(bed, origin, &[]) {
            let hull = sequential::hull_of(
                (one.mesh.vertices.iter()).map(|v| (f64::from(v[0]), f64::from(v[1]))),
            );
            let (low_y, high_y) = (hull.points.iter()).fold((i64::MAX, i64::MIN), |(lo, hi), p| {
                (lo.min(p.y), hi.max(p.y))
            });
            let (low_x, high_x) = (hull.points.iter()).fold((i64::MAX, i64::MIN), |(lo, hi), p| {
                (lo.min(p.x), hi.max(p.x))
            });
            let reach = [low_x, low_y, high_x, high_y];
            let region = |contour: &Polygon| edge_geom::ExPolygon {
                contour: contour.clone(),
                holes: Vec::new(),
            };
            for (other, b) in &before {
                let apart =
                    reach[0] >= b[2] || b[0] >= reach[2] || reach[1] >= b[3] || b[1] >= reach[3];
                if !apart
                    && !edge_clip::intersection(&[region(other)], &[region(&hull)])?.is_empty()
                {
                    if !names.contains(&one.name) {
                        names.push(one.name);
                    }
                    break;
                }
            }
            before.push((hull, reach));
        }
        Ok(names)
    }

    /// What the room on plate `plate` (its number) goes by, with the
    /// project's `settings`. An error for a plate that holds nothing, or
    /// that cannot be sliced for another reason.
    pub fn room(&self, plate: u32, settings: &Settings) -> Result<Room, Failure> {
        let on_bed = Overrides {
            settings: settings.clone(),
            ..Overrides::default()
        };
        let mut loaded = self.place_for(Some(plate), &Chosen::default(), &on_bed)?;
        loaded.settings = Some(settings.clone());
        let as_set = Overrides {
            as_set: true,
            ..Overrides::default()
        };
        let job = crate::prepare(loaded, &Chosen::default(), &as_set)?;
        let (loaded, settings) = (&job.loaded, &job.settings);
        let (layer_height, first_layer_height) = (job.layer_height.0, job.first_layer_height.0);
        let on_plate = || {
            let mut used: Vec<usize> =
                (printing(settings, &loaded.own, &loaded.bodies, &loaded.painted).iter())
                    .flat_map(|one| one.filaments.iter().copied())
                    .collect();
            used.sort_unstable();
            used.dedup();
            crate::nozzle_process::OnPlate {
                used,
                walls: wall_filaments(settings, &loaded.own, &loaded.bodies, &loaded.painted),
            }
        };
        let used = on_plate().used;
        let count = loaded.labels.len();
        let mut beside = settings.clone();
        crate::layering::settle_support_heights(&mut beside, used.len(), count)?;
        let lift = |own: Option<&crate::OwnObject>| {
            crate::layering::lift_of(&beside, &on_plate, own, layer_height, first_layer_height)
        };
        let mut room = Room {
            settings: settings.clone(),
            first_layer_height,
            lifts: BTreeMap::new(),
            raft: lift(None)?,
            wishes: BTreeMap::new(),
            towers: None,
            across: (crate::shrinkage::stretch(settings, || used.clone())?.0)
                .map_or(1.0, |stretch| stretch.across),
            used,
        };
        let towers = crate::object_towers::requested(settings, room.used.len())?
            && crate::object_towers::hindered(settings)?.is_none();
        if towers {
            room.towers = Some(crate::object_towers::settings_for(
                settings,
                loaded.plate,
                &room.used,
            )?);
        }
        for (at, label) in loaded.labels.iter().enumerate() {
            if room.lifts.contains_key(&label.object) {
                continue;
            }
            let own = loaded.own.iter().find(|own| own.object == at);
            room.lifts.insert(label.object, lift(own)?);
            if towers {
                let wish = tower_wish(
                    settings,
                    &loaded.own,
                    &loaded.bodies,
                    &loaded.painted,
                    at,
                    layer_height,
                );
                room.wishes.insert(label.object, wish);
            }
        }
        Ok(room)
    }

    /// The room the head needs on plate `plate` (its place among the
    /// plates), and why it would be refused. `moved` are copies that stand
    /// elsewhere in the scene while they are dragged.
    pub fn clearances(
        &self,
        bed: &Bed,
        plate: usize,
        room: &Room,
        moved: &[(u64, Transform)],
    ) -> Result<Clearances, Failure> {
        let settings = &room.settings;
        let limits = Heights::of(settings)?;
        let by_object = sequential::by_object(settings);
        let mut found = Clearances {
            rod: limits.rod,
            lid: limits.lid,
            by_object,
            back_down: !by_object && goes_back_down(settings, room.used.len()),
            copies: Vec::new(),
            rings: Vec::new(),
            refused: Vec::new(),
        };
        let origin = bed.origin(plate, self.plates().len());
        let standing = self.standing_on(bed, origin, moved);
        let copies: Vec<Copy<'_>> = (standing.iter())
            .map(|one| Copy {
                name: one.name,
                mesh: &one.mesh,
                lift: room.lifts.get(&one.object).copied().unwrap_or(room.raft),
                grown: (1.0, one.middle),
            })
            .collect();
        // Larger about its middle where its plastic shrinks.
        let printed = |copy: &Copy<'_>| -> Polygon {
            let at = |v: &[f32; 3], c: usize| {
                copy.grown.1[c] + (f64::from(v[c]) - copy.grown.1[c]) * room.across
            };
            sequential::hull_of((copy.mesh.vertices.iter()).map(|v| (at(v, 0), at(v, 1))))
        };
        let on_scene = |outline: &Polygon| -> Vec<[f64; 2]> {
            (outline.points.iter())
                .map(|p| [unscaled(p.x) + origin.0, unscaled(p.y) + origin.1])
                .collect()
        };
        if !by_object {
            // The first one alone, as when sliced.
            for copy in &copies {
                if crate::excluded::meets(settings, printed(copy))? {
                    found.refused = vec![InTheWay::Excluded(copy.name.to_owned())];
                    break;
                }
            }
            if found.back_down {
                self.beside_the_tower(bed, plate, room, &copies, &mut found, &on_scene)?;
                for (kept, one) in found.copies.iter_mut().zip(&standing) {
                    kept.copy = one.copy;
                }
            }
            return Ok(found);
        }
        let towers = match &room.towers {
            Some(tower) if copies.len() > 1 => {
                let wishes: Vec<Wish> = (standing.iter())
                    .map(|one| room.wishes.get(&one.object).cloned().unwrap_or_default())
                    .collect();
                crate::object_towers::plan(
                    settings,
                    tower,
                    &copies,
                    &wishes,
                    room.first_layer_height,
                )?
            }
            _ => Plan::default(),
        }
        .outlines(copies.len());
        let units: Vec<Unit> = (copies.iter().zip(&standing).zip(&towers))
            .map(|((copy, one), tower)| {
                let tower = tower.as_ref();
                // The whole shape is only looked through where it is so high.
                let above = (copy.top() > limits.rod || copy.lift > 0.0)
                    .then(|| above(one.shape, &one.placed, limits.rod - copy.lift))
                    .flatten();
                Unit {
                    name: copy.name.to_owned(),
                    outline: sequential::unit(printed(copy), tower),
                    placed: sequential::unit(copy.placed(), tower),
                    top: copy.top(),
                    above: sequential::beside(above, tower),
                }
            })
            .collect();
        let judged = sequential::judge(units, settings)?;
        found.refused = judged.refused;
        if let Some(why) = sequential::smooth_timelapse(settings) {
            found.refused = vec![InTheWay::Setting(why)];
        } else if found.refused.is_empty()
            && let Some(why) = sequential::skirt_in_the_way(
                settings,
                &(judged.order.iter())
                    .map(|&at| judged.infos[at].height)
                    .collect::<Vec<_>>(),
            )?
        {
            found.refused.push(why);
        }
        for (at, one) in standing.iter().enumerate() {
            let info = &judged.infos[at];
            found.copies.push(Clearance {
                copy: one.copy,
                outline: (info.grown.first())
                    .map(|region| on_scene(&region.contour))
                    .unwrap_or_default(),
                top: info.height,
                allowed: judged.allowed[at],
                meets: judged.meets[at],
            });
        }
        Ok(found)
    }

    /// The copies to be printed that touch the bed of the plate at `origin`,
    /// in the project's order.
    fn standing_on(
        &self,
        bed: &Bed,
        origin: (f64, f64),
        moved: &[(u64, Transform)],
    ) -> Vec<Standing<'_>> {
        let back = Transform::translation([-origin.0, -origin.1, 0.0]);
        let mut standing = Vec::new();
        for (index, object) in self.objects().iter().enumerate() {
            for copy in object.copies().iter().filter(|copy| copy.printable()) {
                let to = (moved.iter())
                    .find(|(id, _)| *id == copy.id())
                    .map(|(_, to)| *to)
                    .or_else(|| self.in_scene(Some(bed), copy.id()).map(|(to, _)| to));
                let Some(to) = to else { continue };
                let placed = to.then(&back);
                let points = corners(object.shape(), &placed);
                let span = |axis: usize| {
                    (points.iter()).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), at| {
                        (lo.min(at[axis]), hi.max(at[axis]))
                    })
                };
                let (x, y) = (span(0), span(1));
                let on =
                    |(lo, hi): (f64, f64), axis: usize| lo < bed.max[axis] && hi > bed.min[axis];
                if on(x, 0) && on(y, 1) {
                    standing.push(Standing {
                        copy: copy.id(),
                        object: index,
                        name: object.name(),
                        mesh: Mesh {
                            vertices: (points.iter()).map(|at| at.map(|v| v as f32)).collect(),
                            triangles: Vec::new(),
                        },
                        middle: [(x.0 + x.1) / 2.0, (y.0 + y.1) / 2.0],
                        shape: object.shape(),
                        placed,
                    });
                }
            }
        }
        standing
    }

    /// The room beside the plate's prime tower that leaves out layers: the
    /// tower at the size it is planned at.
    fn beside_the_tower(
        &self,
        bed: &Bed,
        plate: usize,
        room: &Room,
        copies: &[Copy<'_>],
        found: &mut Clearances,
        on_scene: &dyn Fn(&Polygon) -> Vec<[f64; 2]>,
    ) -> Result<(), Failure> {
        let settings = &room.settings;
        let height = copies.iter().map(Copy::tall).fold(0.0, f64::max);
        let ground =
            crate::model::arrange::tower_ground_of(settings, bed, plate, &room.used, height)?;
        let Some(ground) = ground else { return Ok(()) };
        let objects: Vec<edge_tower::Object> = (copies.iter())
            .map(|copy| edge_tower::Object {
                hull: copy.placed(),
                top: copy.top(),
            })
            .collect();
        let clearance = edge_tower::Clearance::from_settings(settings)?;
        let Some(around) = edge_tower::around(&clearance, &ground, &objects)? else {
            return Ok(());
        };
        found.rings = around.rings.iter().map(on_scene).collect();
        found.copies = (around.objects.iter().zip(&objects))
            .map(|(beside, object)| Clearance {
                copy: 0,
                outline: on_scene(&beside.outline),
                top: object.top,
                allowed: beside.allowed,
                meets: false,
            })
            .collect();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use edge_mesh::primitives;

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

    fn looked(model: &Model, settings: &Settings, moved: &[(u64, Transform)]) -> Clearances {
        let room = model.room(model.plates()[0].id(), settings).unwrap();
        model.clearances(&BED, 0, &room, moved).unwrap()
    }

    fn room(height: f32, at: &[[f64; 2]]) -> Vec<Clearance> {
        let (model, moved) = blocks(height, at);
        looked(&model, &u1(r#""print_sequence": "by object""#), &moved).copies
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
        assert!(!model.needs_room(model.plates()[0].id(), &settings));
        let found = looked(&model, &settings, &moved);
        assert_eq!((found.copies, found.refused), (Vec::new(), Vec::new()));
    }

    #[test]
    fn objects_in_one_another_are_named_once() {
        let names = |at: &[[f64; 2]]| {
            let (mut model, moved) = blocks(10.0, at);
            model.set_transforms(Some(&BED), &moved).unwrap();
            let plate = model.plates()[0].id();
            model.crowded(&BED, plate).unwrap().len()
        };
        assert_eq!(names(&[[50.0, 50.0], [80.0, 50.0]]), 0);
        // Side by side they only touch.
        assert_eq!(names(&[[50.0, 50.0], [65.0, 50.0]]), 0);
        assert_eq!(names(&[[50.0, 50.0], [60.0, 50.0]]), 1);
        assert_eq!(names(&[[50.0, 50.0], [60.0, 50.0], [70.0, 50.0]]), 1);
    }

    #[test]
    fn of_a_sunk_copy_only_what_is_over_the_bed_counts() {
        let (model, moved) = blocks(40.0, &[[50.0, 130.0]]);
        let sunk = [(
            moved[0].0,
            moved[0].1.then(&Transform::translation([0.0, 0.0, -15.0])),
        )];
        let settings = u1(r#""print_sequence": "by object""#);
        let found = looked(&model, &settings, &sunk);
        assert!((found.copies[0].top - 25.0).abs() < 1e-6);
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
