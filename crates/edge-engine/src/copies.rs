//! Copies of an object, sliced once.
//!
//! The reference slices an object once for all its copies, and once with
//! any other that is the same in every respect, and prints the layers where
//! each stands (Print.cpp `process`, `is_print_object_the_same`, PrintObject
//! `set_shared_object`). So does this: one of them goes through the stages,
//! and what comes of it is laid down for the others, moved by how far their
//! middles are apart, a whole number of units.

use std::collections::BTreeMap;
use std::sync::Arc;

use edge_3mf::Body;
use edge_adhesion::Ear;
use edge_extrusion::{ExtrusionPath, Landing};
use edge_geom::{ExPolygon, Point2, Polygon};
use edge_perimeter::Perimeters;

use crate::OwnObject;
use crate::beside::BrimFeet;
use crate::pipeline::{FirstLayerMade, ObjectStage, OverRaft};

/// Objects that go through the stages together, by their place on the plate,
/// and the copies of them that are laid down after: only a single object has
/// any.
#[derive(Debug, PartialEq)]
pub(crate) struct Set {
    pub(crate) places: Vec<usize>,
    pub(crate) copies: Vec<Copy>,
}

/// One more of an object that was sliced: where it is on the plate, and how
/// far from the sliced one it stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Copy {
    pub(crate) place: usize,
    pub(crate) by: Point2,
}

/// The objects of a plate, shared out: first all that stand for themselves,
/// then each that has copies. `first` says of each which one before it is the
/// same ([`edge_3mf::InstanceParts::first`]), `middles` where its middle is,
/// and `own` and `bodies` are looked at once more, for what was changed since
/// they were read. Two whose brim `ears` are not the same are not either, as
/// brim fins stand at those; the reference does not ask.
pub(crate) fn sets(
    first: &[usize],
    middles: &[Point2],
    ears: &[Vec<Ear>],
    own: &[OwnObject],
    bodies: &[Body],
) -> Vec<Set> {
    let set_by = |place: usize| own.iter().find(|own| own.object == place);
    let bodies_at = |place: usize| -> Vec<&Body> {
        (bodies.iter())
            .filter(|body| body.object == Some(place))
            .collect()
    };
    let far = |one: usize, other: usize| Point2 {
        x: middles[other].x - middles[one].x,
        y: middles[other].y - middles[one].y,
    };
    let copy_of = |one: usize, other: usize| -> bool {
        let settings = match (set_by(one), set_by(other)) {
            (None, None) => true,
            (Some(a), Some(b)) => {
                a.filament == b.filament && a.settings == b.settings && a.ranges == b.ranges
            }
            _ => false,
        };
        let by = far(one, other);
        let ears_at = |place: usize| ears.get(place).map_or(&[][..], Vec::as_slice);
        // To some nm: each is placed by itself.
        let same_ear = |(a, b): (&Ear, &Ear)| {
            let (x, y) = (b.at.x - a.at.x - by.x, b.at.y - a.at.y - by.y);
            x.abs() <= 20 && y.abs() <= 20 && a.radius == b.radius
        };
        let (own_ears, other_ears) = (ears_at(one), ears_at(other));
        let (a, b) = (bodies_at(one), bodies_at(other));
        settings
            && own_ears.len() == other_ears.len()
            && own_ears.iter().zip(other_ears).all(same_ear)
            && a.len() == b.len()
            && a.iter().zip(&b).all(|(a, b)| {
                a.filament == b.filament
                    && a.given == b.given
                    && a.of_object == b.of_object
                    && match (a.cuts(), b.cuts()) {
                        (Some((a, _)), Some((b, _))) => {
                            b.shift == [a.shift[0] + by.x, a.shift[1] + by.y]
                                && a.mesh.triangles == b.mesh.triangles
                                && a.mesh.vertices == b.mesh.vertices
                        }
                        _ => false,
                    }
            })
    };
    let mut alone: Vec<usize> = Vec::new();
    let mut with_copies: BTreeMap<usize, Vec<Copy>> = BTreeMap::new();
    for place in 0..middles.len() {
        let one = first.get(place).copied().unwrap_or(place);
        if one < place && copy_of(one, place) {
            with_copies.entry(one).or_default().push(Copy {
                place,
                by: far(one, place),
            });
        } else {
            alone.push(place);
        }
    }
    alone.retain(|place| !with_copies.contains_key(place));
    let alone = (!alone.is_empty()).then_some(Set {
        places: alone,
        copies: Vec::new(),
    });
    (alone.into_iter())
        .chain(with_copies.into_iter().map(|(place, copies)| Set {
            places: vec![place],
            copies,
        }))
        .collect()
}

fn point(at: Point2, by: Point2) -> Point2 {
    Point2 {
        x: at.x + by.x,
        y: at.y + by.y,
    }
}

fn ring(ring: &Polygon, by: Point2) -> Polygon {
    Polygon {
        points: ring.points.iter().map(|at| point(*at, by)).collect(),
    }
}

fn area(area: &ExPolygon, by: Point2) -> ExPolygon {
    ExPolygon {
        contour: ring(&area.contour, by),
        holes: area.holes.iter().map(|hole| ring(hole, by)).collect(),
    }
}

/// More of `all`, one after the other, made of what was there by `moved`.
fn again<T>(all: &mut Vec<T>, copies: &[Copy], mut moved: impl FnMut(&T, usize, Copy) -> T) {
    let count = all.len();
    all.reserve(count * copies.len());
    for (nth, copy) in copies.iter().enumerate() {
        for at in 0..count {
            let one = moved(&all[at], nth + 1, *copy);
            all.push(one);
        }
    }
}

fn areas(all: &mut Vec<ExPolygon>, copies: &[Copy]) {
    again(all, copies, |one, _, copy| area(one, copy.by));
}

/// Lines, whose areas are numbered on from the `parts` of the layer.
fn paths(all: &mut Vec<ExtrusionPath>, copies: &[Copy], parts: u32) {
    again(all, copies, |one, nth, copy| ExtrusionPath {
        points: one.points.iter().map(|at| point(*at, copy.by)).collect(),
        part: match one.part & !ExtrusionPath::PART_FLAGS {
            0 => one.part,
            _ => one.part + nth as u32 * parts,
        },
        ..one.clone()
    });
}

fn walls(all: &mut Perimeters, copies: &[Copy], parts: u32) {
    let loops = all.loops.len();
    again(&mut all.loops, copies, |one, _, copy| {
        let mut wall = one.clone();
        wall.polygon = ring(&one.polygon, copy.by);
        if let Some(start) = &mut wall.starts {
            start.at = point(start.at, copy.by);
        }
        wall
    });
    again(&mut all.islands, copies, |one, nth, _| {
        one.start + nth * loops..one.end + nth * loops
    });
    areas(&mut all.infill, copies);
    areas(&mut all.infill_no_overlap, copies);
    paths(&mut all.gap_fill, copies, parts);
    paths(&mut all.over_air, copies, parts);
    all.gaps_skipped *= copies.len() + 1;
}

impl ObjectStage {
    /// The stage of a single object with its `copies` laid down too. `label`
    /// is the object of the project and the name of each on the plate, and
    /// `bodies` are all of the plate's.
    pub(crate) fn with_copies(
        mut self,
        copies: &[Copy],
        bodies: &[Body],
        label: &dyn Fn(usize) -> (usize, String),
    ) -> Self {
        let Some(&sliced) = self.cutting.places.first().filter(|_| !copies.is_empty()) else {
            return self;
        };
        again(&mut self.found, copies, |one, _, copy| {
            let mut found = one.clone();
            found.place = copy.place;
            found
        });
        again(&mut self.open, copies, |one, _, copy| {
            let mut found = one.clone();
            found.place = copy.place;
            found
        });
        again(&mut self.warnings, copies, |(_, warning), _, copy| {
            let (object, name) = label(copy.place);
            (object, warning.clone().of(name))
        });
        again(&mut self.brim_feet, copies, |one, _, copy| BrimFeet {
            object: label(copy.place),
            foot: one.foot.iter().map(|foot| area(foot, copy.by)).collect(),
            own: one.own.iter().map(|own| area(own, copy.by)).collect(),
        });
        for made in &mut self.first_layers {
            if made.as_cut.contains(&sliced) {
                made.as_cut.extend(copies.iter().map(|copy| copy.place));
            }
        }
        for layer in &mut self.layers {
            areas(&mut layer.regions, copies);
            for (_, regions) in &mut layer.by_filament {
                areas(regions, copies);
            }
            for (_, regions) in &mut layer.cut_by_filament {
                areas(regions, copies);
            }
            layer.open_chains *= copies.len() + 1;
        }
        // The areas of a layer are numbered through all its regions.
        let count = self.layers.len();
        let mut parts = vec![0u32; count];
        for by_layer in &self.fills_by {
            for (most, paths) in parts.iter_mut().zip(by_layer) {
                let numbers = paths
                    .iter()
                    .map(|path| path.part & !ExtrusionPath::PART_FLAGS);
                *most = numbers.fold(*most, u32::max);
            }
        }
        for by_layer in &self.walls_by {
            for (most, walls) in parts.iter_mut().zip(by_layer) {
                let paths = walls.gap_fill.iter().chain(&walls.over_air);
                let numbers = paths.map(|path| path.part & !ExtrusionPath::PART_FLAGS);
                *most = numbers.fold(*most, u32::max);
            }
        }
        for by_layer in &mut self.contours {
            for profiles in by_layer {
                for lines in [&mut profiles.loops, &mut profiles.paths] {
                    again(lines, copies, |one, _, copy| {
                        (one.as_ref()).map(|own| Arc::new(own.moved(copy.by)))
                    });
                }
            }
        }
        for layers in (self.shares.iter_mut()).chain([
            &mut self.modelled,
            &mut self.shelter,
            &mut self.support_islands,
        ]) {
            for layer in layers {
                areas(layer, copies);
            }
        }
        for by_layer in &mut self.walls_by {
            for (own, parts) in by_layer.iter_mut().zip(&parts) {
                walls(own, copies, *parts);
            }
        }
        for by_layer in &mut self.surfaces_by {
            for surfaces in by_layer {
                again(surfaces, copies, |one, _, copy| {
                    let mut surface = one.clone();
                    surface.area = area(&one.area, copy.by);
                    surface
                });
            }
        }
        for by_layer in &mut self.fills_by {
            for (own, parts) in by_layer.iter_mut().zip(&parts) {
                paths(own, copies, *parts);
            }
        }
        for lines in &mut self.supports {
            paths(lines, copies, 0);
        }
        for owners in &mut self.support_owner {
            again(owners, copies, |_, _, copy| copy.place);
        }
        for filaments in &mut self.support_filament {
            again(filaments, copies, |one, _, _| *one);
        }
        for leans in &mut self.support_leans {
            again(leans, copies, |one, _, _| one.clone());
        }
        for woven in &mut self.support_woven {
            again(woven, copies, |one, _, _| *one);
        }
        for landing in &mut self.landings {
            match landing {
                Landing::Nowhere | Landing::Everywhere => {}
                Landing::On(own) | Landing::Off(own) => areas(own, copies),
            }
        }
        for under in self.ground.iter_mut().flatten().flatten() {
            areas(under, copies);
        }
        // How they were cut, body by body in the plate's order.
        let (keys, largest) = (
            std::mem::take(&mut self.body_keys),
            std::mem::take(&mut self.cutting.largest_from),
        );
        self.cutting
            .places
            .extend(copies.iter().map(|copy| copy.place));
        if self.cutting.as_cut.contains(&sliced) {
            (self.cutting.as_cut).extend(copies.iter().map(|copy| copy.place));
        }
        let mut seen: BTreeMap<usize, usize> = BTreeMap::new();
        for body in bodies {
            let Some(place) = (body.object).filter(|at| self.cutting.places.contains(at)) else {
                continue;
            };
            let nth = seen.entry(place).or_default();
            self.body_keys.extend(keys.get(*nth));
            self.cutting.largest_from.extend(largest.get(*nth));
            *nth += 1;
        }
        self
    }
}

/// What [`crate::layering::lay_together`] made of the sets of one plate, all
/// cut at the same heights by the same settings, as if they had gone through
/// the stages together.
pub(crate) fn as_one(mut stage: ObjectStage) -> ObjectStage {
    stage.support_group.clear();
    let as_cut: Vec<usize> = (stage.first_layers.iter())
        .flat_map(|made| made.as_cut.iter().copied())
        .collect();
    let tallest = (stage.first_layers.drain(..)).reduce(|one, other| {
        match other.planes.len() > one.planes.len() {
            true => other,
            false => one,
        }
    });
    stage.first_layers = (tallest.into_iter())
        .map(|made| FirstLayerMade {
            as_cut: as_cut.clone(),
            ..made
        })
        .collect();
    let mut keys: Vec<usize> = (stage.rafts.iter())
        .flat_map(|raft| raft.keys.iter().copied())
        .collect();
    keys.sort_unstable();
    keys.dedup();
    let raft = (stage.rafts.drain(..)).max_by_key(|raft| raft.tops.len());
    stage.rafts = (raft.into_iter())
        .map(|raft| OverRaft {
            keys: keys.clone(),
            ..raft
        })
        .collect();
    let layers = (stage.own_layers.drain(..)).max_by_key(|own| own.tops.len());
    stage.own_layers.extend(layers);
    stage
}
