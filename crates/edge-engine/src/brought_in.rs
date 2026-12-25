//! What a file's model is made before it is put on a plate, on a person's
//! word (Plater.cpp `load_files`, what `run_model_load_prompts` asks, and
//! `load_model_objects`): taken for inches or metres, its objects made one
//! object of several parts, several files' made one, and one far too large
//! for the bed made to fit it. The same units for what is in the project
//! already ("Convert from inches", Model.cpp `convert_units`).

use std::path::Path;
use std::sync::Arc;

use edge_3mf::{PartKind, SourceUnit};
use edge_mesh::{Mesh, Transform};

use super::{Bed, Model, ModelCopy, ModelObject, Part, Shape, fresh, refused};
use crate::Failure;
use crate::load::{Held, Opened, raise};

/// Under what volume, in mm³, an object may have been written in this unit
/// (Model.cpp `volume_threshold_meters`, `volume_threshold_inches`).
fn small(unit: SourceUnit) -> f64 {
    match unit {
        SourceUnit::Metres => 0.008,
        SourceUnit::Inches => 8.0,
    }
}

/// Under what volume there is nothing of an object (Model.cpp
/// `zero_volume`).
const NOTHING: f64 = 1e-10;

/// How many times larger than the bed an object is asked about.
const FAR_TOO_LARGE: f64 = 10.0;
/// And how many times larger it is made to fit without a choice.
const NOT_TO_BE_KEPT: f64 = 10_000.0;

/// A mesh's volume, whichever way round its triangles are; reckoned from
/// one of its own corners, so that where an open one lies does not count
/// (TriangleMesh.cpp `its_volume`).
fn volume(mesh: &Mesh) -> f64 {
    let Some(from) = mesh.vertices.first().map(|at| at.map(f64::from)) else {
        return 0.0;
    };
    (0..mesh.triangles.len())
        .map(|index| {
            let [a, b, c] = mesh
                .triangle(index)
                .map(|at| [0, 1, 2].map(|k| f64::from(at[k]) - from[k]));
            a[0] * (b[1] * c[2] - b[2] * c[1])
                + a[1] * (b[2] * c[0] - b[0] * c[2])
                + a[2] * (b[0] * c[1] - b[1] * c[0])
        })
        .sum::<f64>()
        .abs()
        / 6.0
}

impl ModelObject {
    /// The volume of its printed parts as its first copy has them (Model.cpp
    /// `get_object_stl_stats`).
    fn volume(&self) -> f64 {
        let copy = (self.copies.first()).map_or(1.0, |copy| copy.local.determinant().abs());
        (self.shape.printed())
            .map(|part| volume(&part.mesh) * part.transform.determinant().abs())
            .sum::<f64>()
            * copy
    }

    /// The cut it is of, when it is a half of one.
    fn cut(&self) -> Option<u64> {
        Some(self.kept.as_deref()?.cut_id()?.id)
    }

    /// Its lowest point as its first copy stands (Model.cpp `min_z`).
    fn low(&self) -> Option<f64> {
        let copy = self.copies.first()?;
        Some(self.shape.reach(&copy.local)?[0][2])
    }

    /// Its parts where a copy of it stands, named after it when they have no
    /// name, each printing in what it printed in: to be another object's.
    pub(super) fn parts_standing(&self, stands: &Transform) -> Vec<Part> {
        (self.shape.parts.iter().enumerate())
            .map(|(nr, part)| {
                let mut part = part.clone();
                // One without a name is its object's, as the reference
                // names it when it is read.
                part.name = part.name.or_else(|| {
                    Some(match nr {
                        0 => self.name.clone(),
                        _ => format!("{}_{}", self.name, nr + 1),
                    })
                });
                part.transform = part.transform.then(stands);
                // What it prints in without a filament of its own is its
                // object's, and the new one has none.
                part.own_filament = part.own_filament.or(self.filament);
                part
            })
            .collect()
    }
}

/// A part `times` as large about its object's origin, and what it says it
/// was written in. The mesh itself while nothing goes by its corners, so
/// that a plain file's stays a mesh where it lies; else its place.
fn sized(part: &mut Part, times: f64, written: Option<SourceUnit>) {
    let plain = part.paint.is_none()
        && part.seam.is_none()
        && part.text.is_none()
        && part.svg.is_none()
        && part.kept.is_none();
    if plain {
        let mut mesh = (*part.mesh).clone();
        for corner in &mut mesh.vertices {
            *corner = corner.map(|at| (f64::from(at) * times) as f32);
        }
        part.mesh = Arc::new(mesh);
        part.transform.rows[3] = part.transform.rows[3].map(|at| at * times);
    } else {
        part.transform = part.transform.then(&Transform::scaling(times));
    }
    let kept = part.kept.as_deref().cloned().unwrap_or_default();
    part.kept = Some(Arc::new(kept.written_in(written)));
}

impl Model {
    /// A file's model as the file has it, before anything is stood on the
    /// bed: for asking what it may have been meant to be
    /// ([`Model::at_several_heights`]).
    pub fn as_read(mut opened: Opened) -> Self {
        if let Held::Project { project, .. } = &mut opened.held {
            for (object, up) in project.objects.iter_mut().zip(&opened.raised) {
                if *up != 0.0 {
                    raise(object, -up);
                }
            }
        }
        Self::from(opened)
    }

    /// Takes out the objects there is nothing of (Model.cpp
    /// `removed_objects_with_zero_volume`) and answers how many.
    pub fn drop_empty(&mut self) -> usize {
        let before = self.objects.len();
        let mut gone = Vec::new();
        self.objects.retain(|object| {
            let stays = object.volume() >= NOTHING;
            if !stays {
                gone.extend(object.copies.iter().map(|copy| copy.id));
            }
            stays
        });
        for plate in &mut self.plates {
            plate.order.retain(|copy| !gone.contains(copy));
        }
        self.bare &= !self.objects.is_empty();
        before - self.objects.len()
    }

    /// The unit the file may have been written in, when an object of it is
    /// too small for one in millimetres (Model.cpp
    /// `looks_like_saved_in_meters`, `looks_like_imperial_units`).
    pub fn small_unit(&self) -> Option<SourceUnit> {
        [SourceUnit::Metres, SourceUnit::Inches]
            .into_iter()
            .find(|unit| {
                (self.objects.iter()).any(|object| {
                    object.volume() < small(*unit)
                        // The halves of a cut go by all of them.
                        && (self.objects.iter())
                            .filter(|other| object.is_cut() && other.cut() == object.cut())
                            .all(|other| other.volume() < small(*unit))
                })
            })
    }

    /// Takes the objects too small for millimetres for written in `unit`
    /// (Model.cpp `convert_from_meters`, `convert_from_imperial_units`,
    /// `only_small_volumes`): as many times larger about the origin.
    pub fn take_in(&mut self, unit: SourceUnit) {
        for object in &mut self.objects {
            if object.volume() >= small(unit) {
                continue;
            }
            let mut parts = object.shape.parts.clone();
            for part in &mut parts {
                sized(part, unit.mm(), Some(unit));
            }
            object.shape = Shape::keeping(parts, object.shape.ids.clone());
            for copy in &mut object.copies {
                copy.reach = object.shape.reach(&copy.local);
            }
        }
    }

    /// Turns what is in it as one piece by so many degrees about the
    /// upright (Model.cpp `rotate_and_center_objects`, for a printer's
    /// `preferred_orientation`).
    pub fn turn_all(&mut self, degrees: f64) {
        if degrees == 0.0 || !degrees.is_finite() {
            return;
        }
        self.bare = false;
        let (sin, cos) = degrees.to_radians().sin_cos();
        let turn = Transform {
            rows: [[cos, sin, 0.0], [-sin, cos, 0.0], [0.0, 0.0, 1.0], [0.0; 3]],
        };
        for object in &mut self.objects {
            for copy in &mut object.copies {
                copy.local = copy.local.then(&turn);
                copy.world = copy.world.then(&turn);
                copy.reach = object.shape.reach(&copy.local);
            }
        }
    }

    /// Whether its objects look like the parts of one: several, each a
    /// single part without settings of its own, which do not all start at
    /// the same height (Model.cpp `looks_like_multipart_object`).
    pub fn at_several_heights(&self) -> bool {
        if self.objects.len() < 2 {
            return false;
        }
        let plain = |object: &ModelObject| {
            let settings = (object.kept.as_deref()).map_or(0, |kept| kept.settings().len());
            object.shape.parts.len() <= 1 && settings + usize::from(object.filament.is_some()) <= 1
        };
        let first = self.objects[0].low();
        // The first with settings or parts of its own ends the search, as
        // one at another height does.
        (self.objects.iter())
            .find_map(|object| {
                if !plain(object) {
                    return Some(false);
                }
                let apart = first
                    .zip(object.low())
                    .is_some_and(|(first, low)| (first - low).abs() > 1e-4);
                apart.then_some(true)
            })
            .unwrap_or(false)
    }

    /// Makes one object of all that is in it, or in several files read
    /// alike, every part where its file has it and printing in what it
    /// printed in (Model.cpp `convert_multipart_object`), named after the
    /// first file. The settings of the objects are not kept, as nothing
    /// with settings is asked about. None when there is nothing in them.
    pub fn as_one(files: &[Self]) -> Option<Self> {
        let objects = || files.iter().flat_map(|file| &file.objects);
        objects().next()?;
        let mut parts: Vec<Part> = objects()
            .flat_map(|object| {
                (object.copies.iter()).flat_map(|copy| object.parts_standing(&copy.world))
            })
            .collect();
        // Printed parts first, as `sort_volumes` has them; each kind keeps
        // its order.
        parts.sort_by_key(|part| part.kind != PartKind::Normal);
        let path = files[0].path.clone();
        let name = (path.as_deref())
            .and_then(Path::file_stem)
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let shape = Shape::new(parts);
        let reach = shape.reach(&Transform::IDENTITY);
        let mut one = Self::new();
        one.path = path;
        one.placed = false;
        one.objects.push(ModelObject {
            id: fresh(),
            name,
            filament: None,
            shape,
            copies: vec![ModelCopy {
                id: fresh(),
                world: Transform::IDENTITY,
                local: Transform::IDENTITY,
                reach,
                printable: true,
            }],
            kept: None,
        });
        // Off only where it is off for all of them (`merged_auto_drop`).
        one.objects[0].keep_height(objects().all(|object| !object.auto_drop()));
        Some(one)
    }

    /// How many times larger than the bed, a millimetre off each side, the
    /// object at `at` is: only from ten times on, which is asked about
    /// (Plater.cpp `load_model_objects`, "Object too large"). With it,
    /// whether it cannot be kept as it is.
    pub fn too_large(&self, bed: &Bed, at: usize) -> Option<(f64, bool)> {
        let room = [0, 1].map(|k| (bed.max[k] - bed.min[k] - 2.0).max(1.0));
        let object = self.objects.get(at)?;
        let times = (object.copies.iter())
            .filter_map(|copy| object.shape.reach(&copy.local))
            .map(|[low, high]| ((high[0] - low[0]) / room[0]).max((high[1] - low[1]) / room[1]))
            .fold(0.0, f64::max);
        (times > FAR_TOO_LARGE).then_some((times, times > NOT_TO_BE_KEPT))
    }

    /// Makes the object at `at` so many times smaller, each copy as a whole
    /// (`set_scaling_factor`).
    pub fn shrink(&mut self, at: usize, times: f64) {
        self.bare = false;
        let by = Transform::scaling(1.0 / times);
        let Some(object) = self.objects.get_mut(at) else {
            return;
        };
        for copy in &mut object.copies {
            copy.local = copy.local.then(&by);
            copy.world = copy.world.then(&by);
            copy.reach = object.shape.reach(&copy.local);
        }
    }

    /// Turns "Auto-Drop" off for all that is in it, so that it keeps the
    /// height its file gives it ("Auto-Drop imported models" off).
    pub fn keep_heights(&mut self) {
        self.bare = false;
        for object in &mut self.objects {
            object.keep_height(true);
        }
    }

    /// "Convert from inches", "Convert from meters" and, with `back`,
    /// "Restore to inches" and "Restore to meters" for objects, or for
    /// `parts` of the one named (Model.cpp `convert_units`): so many times
    /// larger or smaller, each copy staying where its middle is. Brim ears
    /// go, as they were of the old size.
    pub fn convert_units(
        &mut self,
        bed: Option<&Bed>,
        objects: &[u64],
        parts: Option<&[u64]>,
        unit: SourceUnit,
        back: bool,
    ) -> Result<(), Failure> {
        let mut found = Vec::new();
        for object in objects {
            let at = self.object_at(*object)?;
            let which = match parts {
                Some(parts) => self.parts_at(at, parts)?,
                None => (0..self.objects[at].shape.parts.len()).collect(),
            };
            found.push((at, which));
        }
        if found.is_empty() || (parts.is_some() && found.len() > 1) {
            return Err(refused("nothing is selected"));
        }
        self.settle(bed);
        let (times, written) = match back {
            true => (1.0 / unit.mm(), None),
            false => (unit.mm(), Some(unit)),
        };
        for (at, which) in found {
            let was = self.objects[at].shape.clone();
            let mut list = was.parts.clone();
            for index in which {
                sized(&mut list[index], times, written);
            }
            let ids = was.ids.clone();
            let middles: Vec<_> = (self.objects[at].copies.iter())
                .map(|copy| (copy.id, copy.reach.map(middle)))
                .collect();
            self.reshape(bed, at, list, ids);
            for (copy, was) in middles {
                let Some((scene, reach)) = self.in_scene(bed, copy) else {
                    continue;
                };
                let (Some(was), Some(now)) = (was, self.own_reach(copy).map(middle)) else {
                    continue;
                };
                // The middle is where it was on its plate.
                if parts.is_none() && reach.is_some() {
                    let back = [was[0] - now[0], was[1] - now[1], 0.0];
                    self.stand_in_scene(bed, copy, scene.then(&Transform::translation(back)));
                }
            }
            if let Some(kept) = &mut self.objects[at].kept
                && !kept.brim_ears().is_empty()
            {
                *kept = Arc::new(kept.with_brim_ears(&[]));
            }
        }
        Ok(())
    }

    /// What a copy reaches on its own plate.
    fn own_reach(&self, copy: u64) -> Option<super::Reach> {
        let (object, at) = self.find(copy)?;
        self.objects[object].copies[at].reach
    }
}

fn middle([low, high]: super::Reach) -> [f64; 2] {
    [0, 1].map(|k| (low[k] + high[k]) / 2.0)
}
