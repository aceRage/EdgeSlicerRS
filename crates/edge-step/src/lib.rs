//! Reads STEP files (ISO 10303-21 with the exact shapes of AP203, AP214 and
//! AP242, and AP242's ready triangles) and makes meshes of their solids, and
//! writes meshes as the solids of flat faces they are, or as those of the
//! file they came from ([`write`], [`Source`]).
//!
//! The C++ slicer has Open CASCADE do this (`src/libslic3r/Format/STEP.cpp`);
//! nothing of that library is here. What is the same is what comes out: one
//! body for each product with a shape, named and split as `load_step` does,
//! cut by the same two deflections. How it is cut is this crate's own, so the
//! triangles are others, and as many or fewer.
//!
//! An edge is cut into points once and both of its faces use them, so a
//! solid that is closed in the file is closed as a mesh. A face that cannot
//! be read is an error with its number: a part with a hole where a face was
//! would be printed wrong without a word.

mod clip;
mod curve;
mod exact;
mod face;
mod math;
mod outline;
mod part21;
mod shape;
mod solid;
mod spline;
mod surface;
mod tree;
mod write;

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use edge_mesh::Mesh;
use rayon::prelude::*;
use rustc_hash::FxHashMap;

use crate::math::Placement;
use crate::shape::{Kind, Reader, Units};
use crate::solid::Solid;
use crate::tree::Body;

pub use crate::exact::{Exact, Found, Source};
pub use crate::write::{Object, Shape, WriteError, Written, write};

#[derive(Debug, thiserror::Error)]
pub enum StepError {
    #[error("cannot read the file: {0}")]
    Io(#[from] std::io::Error),
    #[error("this is not a STEP file (it does not start with ISO-10303-21)")]
    NotStep,
    #[error("the STEP file is broken: {0}")]
    Text(String),
    #[error("#{id} {name}: {what}")]
    Entity { id: u64, name: String, what: String },
    #[error("the STEP file has no solid and no surface to print")]
    Empty,
    #[error("the shape would take too many triangles; use larger deflections")]
    TooFine,
    #[error("the assemblies of the file come to more parts than can be opened")]
    TooMuch,
    #[error("stopped")]
    Stopped,
}

/// How close the triangles come to the shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fineness {
    /// How far a straight piece may be from the curve or surface it stands
    /// for, in millimetres.
    pub linear: f64,
    /// By how much the curve may turn along it, in radians.
    pub angular: f64,
}

impl Default for Fineness {
    /// What the command line of the C++ slicer takes, and its application
    /// starts with (AppConfig.cpp l.724).
    fn default() -> Self {
        Self {
            linear: 0.003,
            angular: 0.5,
        }
    }
}

impl Fineness {
    /// The angle one piece of an arc spans.
    pub(crate) fn turn(self, radius: f64) -> f64 {
        let part = 1.0 - self.linear / radius;
        if part > 0.0 {
            (2.0 * part.acos()).min(self.angular)
        } else {
            self.angular
        }
    }

    /// Pieces shorter than this are not divided for the angle alone.
    pub(crate) fn least(self) -> f64 {
        0.1 * self.linear
    }

    /// For edges, which Open CASCADE cuts twice as fine as the faces between
    /// them (`BRepMesh_CurveTessellator::init`); `steps` finer than that.
    pub(crate) fn of_edges(self, steps: u32) -> Self {
        let by = 0.25f64.powi(steps as i32);
        Self {
            linear: 0.5 * self.linear * by,
            angular: 0.5 * self.angular * by.sqrt(),
        }
    }

    fn sound(self) -> bool {
        self.linear > 0.0
            && self.linear.is_finite()
            && self.angular > 0.0
            && self.angular.is_finite()
    }
}

/// The most triangles of all bodies together; one shape placed very often
/// comes to more than it was cut to.
const MOST_TRIANGLES: usize = 50_000_000;

/// One body of a file as a mesh, where the file has it.
#[derive(Clone, Debug)]
pub struct Part {
    pub name: String,
    pub mesh: Mesh,
    /// What does not fit together, in words for a person; empty as a rule.
    pub notes: Vec<String>,
}

/// A STEP file that has been read; its shapes are not cut yet.
pub struct StepFile {
    /// Every shape once, however often it is placed.
    solids: Vec<Solid>,
    bodies: Vec<Named>,
    not_utf8: bool,
}

struct Named {
    name: String,
    /// Which of the solids, and where each goes.
    solids: Vec<(usize, Placement)>,
}

impl StepFile {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StepError> {
        Self::parse(&std::fs::read(path)?)
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, StepError> {
        Self::of(&part21::read(bytes)?)
    }

    fn of(data: &part21::Data) -> Result<Self, StepError> {
        let reader = Reader { data };
        let bodies = tree::bodies(reader)?;
        // The same shape is read and cut once.
        let mut numbers: FxHashMap<(u64, [u64; 2]), usize> = FxHashMap::default();
        let mut wanted: Vec<(u64, Units)> = Vec::new();
        let mut named = Vec::with_capacity(bodies.len());
        let mut unnamed = 0;
        for Body { name, shapes } in bodies {
            let solids = shapes
                .into_iter()
                .map(|(id, units, place)| {
                    let key = (id, [units.length.to_bits(), units.angle.to_bits()]);
                    let number = *numbers.entry(key).or_insert_with(|| {
                        wanted.push((id, units));
                        wanted.len() - 1
                    });
                    (number, place)
                })
                .collect();
            // One without a name gets a number (`getNamedSolids`).
            let name = if name.is_empty() {
                unnamed += 1;
                unnamed.to_string()
            } else {
                name
            };
            named.push(Named { name, solids });
        }
        let solids = wanted
            .par_iter()
            .map(|&(id, units)| {
                reader
                    .shape(id, units)?
                    .map(Solid::new)
                    .ok_or(StepError::Empty)
            })
            .collect::<Result<Vec<_>, _>>()?;
        if named.is_empty() {
            return Err(StepError::Empty);
        }
        Ok(Self {
            solids,
            bodies: named,
            not_utf8: data.not_utf8,
        })
    }

    /// Whether a name in the file is not UTF-8, which the C++ slicer warns
    /// of. Such a name is read as Latin-1 here.
    pub fn names_not_utf8(&self) -> bool {
        self.not_utf8
    }

    /// The bodies as meshes. With `split`, one of several solids becomes as
    /// many bodies (`isSplitCompound`).
    pub fn parts(&self, fine: Fineness, split: bool) -> Result<Vec<Part>, StepError> {
        self.parts_until(fine, split, &AtomicBool::new(false))
    }

    /// The same, given up with [`StepError::Stopped`] when `stop` is set.
    pub fn parts_until(
        &self,
        fine: Fineness,
        split: bool,
        stop: &AtomicBool,
    ) -> Result<Vec<Part>, StepError> {
        let cut = self.cut(fine, stop)?;
        if self.triangles(&cut) > MOST_TRIANGLES {
            return Err(StepError::TooFine);
        }
        let mut parts = Vec::new();
        for body in &self.bodies {
            let solid = |&&(at, _): &&(usize, Placement)| self.solids[at].kind() == Kind::Solid;
            // Several shapes are a compound. Split, the C++ keeps its solids
            // and loses its surfaces; here those stay together as one more.
            if split && body.solids.len() > 1 && body.solids.iter().any(|item| solid(&item)) {
                for (k, item) in body.solids.iter().filter(solid).enumerate() {
                    let name = format!("{}-SOLID-{}", body.name, k + 1);
                    parts.extend(part(&cut, name, std::slice::from_ref(item)));
                }
                let rest: Vec<_> = (body.solids.iter())
                    .filter(|item| !solid(item))
                    .copied()
                    .collect();
                parts.extend(part(&cut, body.name.clone(), &rest));
            } else {
                parts.extend(part(&cut, body.name.clone(), &body.solids));
            }
        }
        if parts.is_empty() {
            return Err(StepError::Empty);
        }
        Ok(parts)
    }

    /// How many triangles the bodies come to, for the import dialog.
    pub fn count(&self, fine: Fineness, stop: &AtomicBool) -> Result<usize, StepError> {
        Ok(self.triangles(&self.cut(fine, stop)?))
    }

    fn triangles(&self, cut: &[solid::Cut]) -> usize {
        (self.bodies.iter())
            .flat_map(|body| &body.solids)
            .map(|&(at, _)| cut[at].triangles.len())
            .sum()
    }

    fn cut(&self, fine: Fineness, stop: &AtomicBool) -> Result<Vec<solid::Cut>, StepError> {
        if !fine.sound() {
            return Err(StepError::TooFine);
        }
        self.solids
            .par_iter()
            .map(|solid| {
                if stop.load(Ordering::Relaxed) {
                    return Err(StepError::Stopped);
                }
                solid.cut(fine, stop)
            })
            .collect()
    }
}

/// Puts solids where they belong and together; nothing when they have no
/// triangle.
fn part(cut: &[solid::Cut], name: String, solids: &[(usize, Placement)]) -> Option<Part> {
    let mut notes = Vec::new();
    let soup = solids.iter().flat_map(|&(at, place)| {
        let solid = &cut[at];
        let mirrored = place.determinant() < 0.0;
        let points: Vec<[f32; 3]> = (solid.points.iter())
            .map(|&point| place.apply(point).map(|c| c as f32))
            .collect();
        (solid.triangles.iter())
            .map(move |&[a, b, c]| {
                let [a, b, c] = [a, b, c].map(|k| points[k as usize]);
                if mirrored { [a, c, b] } else { [a, b, c] }
            })
            .collect::<Vec<_>>()
    });
    let mesh = Mesh::from_triangle_soup(soup);
    for &(at, _) in solids {
        for note in &cut[at].notes {
            if !notes.contains(note) {
                notes.push(note.clone());
            }
        }
    }
    (!mesh.triangles.is_empty()).then_some(Part { name, mesh, notes })
}
