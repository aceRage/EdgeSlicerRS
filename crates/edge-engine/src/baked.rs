//! What stands beside an object made geometry of the model, so that any
//! slicer prints it and it can be edited: "Bake fins..." and "Bake
//! stabilizers..." of the object menu (Support/FinBake.cpp
//! `apply_fin_bake`, Support/StabilizerBake.cpp `apply_stabilizer_bake`,
//! GUI_ObjectList.cpp `bake_fins`, `bake_stabilizers`).
//!
//! The reference takes them from the plate's last slice. Here the object is
//! sliced by itself, as far as its supports, so that nothing has to be sliced
//! first and nothing can be out of date.

use std::fmt;
use std::sync::Arc;

use edge_3mf::PartKind;
use edge_mesh::{Mesh, Transform};
use edge_support::{Bake, Baked, Baking, Beside, Filled, Unbaked};

use super::{Model, ModelCopy, ModelObject, NewPart, Part, SettingChange, Shape, fresh, refused};
use crate::shrinkage::Stretch;
use crate::{Chosen, Failure, Job, Overrides, Watcher};

/// What a slice made for [`Model::bake`] ends with, in place of going on
/// where its supports would be made ([`Job::bake`]).
#[derive(Debug)]
pub(crate) struct ForBake {
    pub made: Result<Baked, Unbaked>,
    pub beside: Beside,
    /// The object's middle on its plate, in mm, and how thick its layers are.
    pub middle: [f64; 2],
    pub heights: Vec<f64>,
    /// What everything was made larger by, and about where.
    pub stretch: Option<Stretch>,
    pub bare: [f64; 2],
}

impl fmt::Display for ForBake {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the slice was made for its supports alone")
    }
}

impl std::error::Error for ForBake {}

/// What [`Model::bake`] made.
#[derive(Clone, Debug)]
pub struct BakedInto {
    /// The new part of the object; none where it is an object of its own.
    pub part: Option<u64>,
    /// The copies of the new objects then: one object for the object's copies
    /// that are turned and sized alike.
    pub copies: Vec<u64>,
    /// What it is called.
    pub name: String,
    pub triangles: usize,
    /// What it is made of, counted as the live ones are; of the first of them
    /// where there are several new objects.
    pub beside: Beside,
}

/// How the settings that place these things by themselves are called.
const LIVE: [&str; 4] = [
    "support_fins",
    "support_fin_walls",
    "brim_fins",
    "stabilizer_supports",
];

fn set(key: &str, value: impl Into<String>) -> SettingChange {
    (key.to_owned(), Some(value.into()))
}

/// How the inside is printed (`set_body_infill`).
fn filled(how: &Filled) -> Vec<SettingChange> {
    let mut all = vec![
        set("wall_loops", how.walls.to_string()),
        set("sparse_infill_density", format!("{}%", how.density)),
    ];
    all.extend(how.pattern.map(|name| set("sparse_infill_pattern", name)));
    all
}

/// Whether two copies are turned and sized alike and stand as high: one mesh
/// then does for what stands beside both.
fn alike(a: &ModelCopy, b: &ModelCopy) -> bool {
    let (a, b) = (a.local.rows, b.local.rows);
    let same = |x: f64, y: f64| (x - y).abs() < 1e-6;
    (0..3).all(|row| (0..3).all(|c| same(a[row][c], b[row][c]))) && same(a[3][2], b[3][2])
}

/// The filament supports are asked to be laid in, by the project's own
/// numbers, where one is.
fn support_filament(object: &ModelObject, job: &Job) -> Option<usize> {
    let key = "support_filament";
    let own = object.settings().into_iter().find(|(own, _)| own == key);
    if let Some(own) = own.and_then(|(_, value)| value.trim().parse::<usize>().ok()) {
        return (own > 0).then_some(own);
    }
    let set = job.settings.integer(key).ok().flatten()?;
    let set = usize::try_from(set).ok().filter(|set| *set > 0)?;
    match &job.tools {
        Some(tools) => (tools.iter().position(|tool| tool + 1 == set)).map(|at| at + 1),
        None => Some(set),
    }
}

/// The heights and thicknesses of layers this thick, up to `top`, where they
/// are not all of `layer_height` (`bake_layer_height_profile`): what is one
/// layer thick has to be cut at the very layers it was made for.
fn profile(heights: &[f64], layer_height: f64, top: f64) -> Option<Vec<f64>> {
    let even = |height: &f64| (height - layer_height).abs() < 1e-4;
    if heights.iter().skip(1).all(even) {
        return None;
    }
    let mut all = Vec::new();
    let mut at = 0.0;
    for height in heights {
        if at >= top - 1e-4 {
            break;
        }
        all.extend([at, *height, (at + height).min(top), *height]);
        at += height;
    }
    (!all.is_empty()).then_some(all)
}

impl Model {
    /// Whether what stands beside an object can be a part of it: one part is
    /// every copy's, so they all have to be turned and sized alike.
    pub fn bakes_into(&self, object: u64) -> bool {
        self.object_at(object).is_ok_and(|at| {
            let copies = &self.objects[at].copies;
            copies.iter().all(|copy| alike(copy, &copies[0]))
        })
    }

    /// The object's copy by itself, sliced as far as its supports.
    fn sliced_for_bake(
        &self,
        copy: u64,
        how: Bake,
        chosen: &Chosen,
        overrides: &Overrides,
        watch: &dyn Watcher,
    ) -> Result<(ForBake, Job), Failure> {
        let bed = chosen.bed(overrides, self.underlying().map(|settings| &**settings));
        let bed = bed.as_ref();
        let mut alone = self.clone();
        alone.set_printable(bed, &[copy], true)?;
        let others: Vec<u64> = (alone.objects.iter())
            .flat_map(|object| &object.copies)
            .map(|held| held.id)
            .filter(|id| *id != copy)
            .collect();
        if !others.is_empty() {
            alone.remove(bed, &others)?;
        }
        let plate = (alone.plate_of(copy)).map(|at| alone.plates[at].id);
        if plate.is_none() {
            return Err(refused("the object is on no plate"));
        }
        let job = || {
            crate::prepare(
                alone.place_for(plate, chosen, overrides)?,
                chosen,
                overrides,
            )
        };
        let asked = job()?;
        let mut job = job()?;
        job.bake = Some(how);
        match crate::slice(job, watch) {
            Err(ended) => ended.downcast::<ForBake>().map(|made| (*made, asked)),
            // It has no layer that supports could stand beside.
            Ok(_) => Err(refused("the object is not sliced")),
        }
    }

    /// Makes what `how` asks for of `object` geometry: a part of the object,
    /// or an object of its own beside it, printed in the support filament. The
    /// settings that made it are switched off for the object, which would have
    /// it twice; with `ears_off` so are its brim ears where brim fins are
    /// among it, as ears would go round their corners too. The model is
    /// sliced with `chosen` and `overrides` for it. An error says, in the
    /// reference's words, why there is nothing to make, and leaves the model
    /// as it was.
    ///
    /// Where this differs, on purpose:
    /// - where copies are turned or sized otherwise than others, each kind gets
    ///   an object of its own, where the reference makes one for the first and
    ///   leaves the others without any;
    /// - the object is made smaller again by what everything is printed larger
    ///   for its plastic's shrinking, which the reference leaves out of an
    ///   object of its own, so that it is made larger twice;
    /// - an object of its own made of stabilizers has fins switched off as one
    ///   made of fins has: they would else be set for the whole project and
    ///   be laid for it too.
    pub fn bake(
        &mut self,
        object: u64,
        how: Bake,
        ears_off: bool,
        with: (&Chosen, &Overrides),
        watch: &dyn Watcher,
    ) -> Result<BakedInto, Failure> {
        let mut next = self.clone();
        let into = next.bake_into(object, how, ears_off, with, watch)?;
        *self = next;
        Ok(into)
    }

    fn bake_into(
        &mut self,
        object: u64,
        how: Bake,
        ears_off: bool,
        (chosen, overrides): (&Chosen, &Overrides),
        watch: &dyn Watcher,
    ) -> Result<BakedInto, Failure> {
        let at = self.object_at(object)?;
        let bed = chosen.bed(overrides, self.underlying().map(|settings| &**settings));
        let bed = bed.as_ref();
        if !how.apart && !self.bakes_into(object) {
            return Err(refused(
                "the object's copies are rotated or scaled differently",
            ));
        }
        self.settle(bed);
        let source = self.objects[at].clone();
        let named = |what: &str| {
            let name = self.name_of(at);
            let name = if name.is_empty() {
                "object".into()
            } else {
                name
            };
            format!("{name} {what}")
        };
        let own_name = match how.what {
            Baking::Fins => named("fins"),
            Baking::Stabilizers => named("stabilizers"),
        };
        let mut kinds: Vec<Vec<&ModelCopy>> = Vec::new();
        for copy in &source.copies {
            match kinds.iter_mut().find(|kind| alike(kind[0], copy)) {
                Some(kind) => kind.push(copy),
                None => kinds.push(vec![copy]),
            }
        }
        let mut into = BakedInto {
            part: None,
            copies: Vec::new(),
            name: own_name,
            triangles: 0,
            beside: Beside::default(),
        };
        // None of it twice: what was live goes off, once every kind is made.
        let mut off: Vec<SettingChange> = Vec::new();
        // Why a kind has nothing to make. The others have theirs all the same.
        let mut without = None;
        let mut any = false;
        for kind in kinds {
            let first = kind[0];
            let (made, job) = self.sliced_for_bake(first.id, how, chosen, overrides, watch)?;
            let baked = match made.made {
                Ok(baked) => baked,
                Err(why) => {
                    without.get_or_insert(why);
                    continue;
                }
            };
            let Stretch { across, up } = made.stretch.unwrap_or(Stretch {
                across: 1.0,
                up: 1.0,
            });
            let mut mesh = baked.mesh;
            for [x, y, z] in &mut mesh.vertices {
                *x = (f64::from(*x) / across) as f32;
                *y = (f64::from(*y) / across) as f32;
                *z = (f64::from(*z) / up) as f32;
            }
            let [x, y] = [0, 1].map(|c| made.bare[c] + (made.middle[c] - made.bare[c]) / across);
            let on_plate = Transform::translation([x, y, 0.0]);
            into.triangles += mesh.triangles.len();
            let filament = support_filament(&source, &job);
            let own_setting = |key: &str| {
                let own = source.settings().into_iter().find(|(own, _)| own == key);
                own.map(|(_, value)| value)
                    .or_else(|| job.settings.text(key).map(str::to_owned))
            };
            let beside = made.beside;
            if how.apart {
                let top = (mesh.vertices.iter()).fold(0.0, |top: f32, at| top.max(at[2]));
                let (new, copies) =
                    self.stand_beside(mesh, &into.name, &source, &kind, &on_plate, filament);
                into.copies.extend(copies);
                let layer_height = (own_setting("layer_height"))
                    .and_then(|own| own.trim().parse().ok())
                    .unwrap_or(job.layer_height.0);
                let mut changes = vec![
                    set("enable_support", "0"),
                    set("brim_type", "no_brim"),
                    set("layer_height", layer_height.to_string()),
                ];
                changes.extend(LIVE.map(|key| set(key, "off")));
                changes.extend(baked.filled.iter().flat_map(filled));
                self.set_object_settings(bed, new, &changes)?;
                let heights: Vec<f64> = made.heights.iter().map(|height| height / up).collect();
                if let Some(profile) = profile(&heights, layer_height, f64::from(top)) {
                    self.set_layer_height_profile(bed, new, Some(profile))?;
                }
            } else {
                let back = (first.local.inverse())
                    .ok_or_else(|| refused("the object has no thickness"))?;
                let (mesh, transform) = about_its_middle(&mesh, &on_plate.then(&back));
                into.name = match (how.what, baked.brim_alone) {
                    (Baking::Stabilizers, _) => "Stabilizers",
                    (Baking::Fins, true) => "Brim fins",
                    (Baking::Fins, false) => "Fins",
                }
                .to_owned();
                let part = NewPart {
                    name: into.name.clone(),
                    kind: PartKind::Normal,
                    mesh,
                    transform,
                };
                let part = self.add_part(bed, object, part)?;
                into.part = Some(part);
                // Fins print as the object does, or their tines would not be
                // one with it.
                if let Some(how) = &baked.filled {
                    if filament.is_some() {
                        self.set_part_filament(bed, object, &[part], filament)?;
                    }
                    self.set_part_settings(bed, object, part, &filled(how))?;
                }
            }
            let on = [
                beside.fins.is_some(),
                beside.walls.is_some(),
                beside.brim_fins.is_some(),
                beside.stabilizers.is_some(),
            ];
            let mut go = |change: SettingChange| {
                if !off.contains(&change) {
                    off.push(change);
                }
            };
            for (key, _) in LIVE.into_iter().zip(on).filter(|(_, on)| *on) {
                go(set(key, "off"));
            }
            let ears = own_setting("brim_type");
            let ears = matches!(ears.as_deref(), Some("brim_ears" | "painted"));
            if ears_off && ears && beside.brim_fins.is_some() {
                go(set("brim_type", "no_brim"));
            }
            if !any {
                into.beside = beside;
            }
            any = true;
        }
        if let Some(why) = without.filter(|_| !any) {
            return Err(refused(why));
        }
        self.set_object_settings(bed, object, &off)?;
        Ok(into)
    }

    /// A new object of `mesh`, which stands on the bed about a middle that
    /// `on_plate` takes to where it is for the first copy of `kind`: a copy of
    /// it beside each of those.
    fn stand_beside(
        &mut self,
        mesh: Mesh,
        name: &str,
        source: &ModelObject,
        kind: &[&ModelCopy],
        on_plate: &Transform,
        filament: Option<usize>,
    ) -> (u64, Vec<u64>) {
        let filament = filament.or(source.filament);
        let shape = Shape::new(vec![Part {
            kept: None,
            name: Some(name.to_owned()),
            kind: PartKind::Normal,
            filament: filament.unwrap_or(1),
            own_filament: None,
            mesh: Arc::new(mesh),
            paint: None,
            seam: None,
            transform: Transform::IDENTITY,
            decoration: false,
            text: None,
            svg: None,
        }]);
        let (object, at) = (fresh(), self.objects.len());
        self.objects.push(ModelObject {
            id: object,
            name: name.to_owned(),
            filament,
            shape,
            copies: (kind.iter())
                .map(|copy| ModelCopy {
                    id: fresh(),
                    ..(*copy).clone()
                })
                .collect(),
            kept: None,
        });
        let copies: Vec<u64> = (self.objects[at].copies.iter())
            .map(|copy| copy.id)
            .collect();
        for (index, (copy, beside)) in copies.iter().zip(kind).enumerate() {
            let from = kind[0].local.rows[3];
            let to = beside.local.rows[3];
            let local = on_plate.then(&Transform::translation([
                to[0] - from[0],
                to[1] - from[1],
                0.0,
            ]));
            let plate = self.plate_of(beside.id);
            self.assign(*copy, plate);
            self.stand((at, index), plate, local);
        }
        (object, copies)
    }
}

/// `mesh` where `to_object` puts it, about its own middle, and what takes it
/// back there.
fn about_its_middle(mesh: &Mesh, to_object: &Transform) -> (Mesh, Transform) {
    let mut placed = Mesh::default();
    placed.append(mesh, to_object);
    let (low, high) = placed.bounds().unwrap_or_default();
    let middle: [f64; 3] =
        std::array::from_fn(|axis| (f64::from(low[axis]) + f64::from(high[axis])) / 2.0);
    for vertex in &mut placed.vertices {
        for (own, middle) in vertex.iter_mut().zip(middle) {
            *own = (f64::from(*own) - middle) as f32;
        }
    }
    (placed, Transform::translation(middle))
}

#[cfg(test)]
#[path = "baked_tests.rs"]
mod tests;
