//! A model held in memory so that what stands on its plates can be
//! changed before it is sliced: its plates, its objects, each object's
//! copies and where they stand. The reference's `Model`, `ModelObject` and
//! `ModelInstance` with its `PartPlateList` are the same thing.
//!
//! [`Model::open`] reads a file, the edits below change it and
//! [`Model::place`] gives what [`crate::prepare`] takes. A model that has
//! not been changed gives exactly what [`crate::open`] and
//! [`crate::Opened::place`] give for its file, so it slices to the same
//! bytes.
//!
//! A copy belongs to a plate, or to none, and is kept in that plate's own
//! coordinates, so it goes with its plate when the plates are laid out
//! anew: for another bed, or for a plate more or fewer. What is on no
//! plate is not sliced. The edits take where things are to stand in the
//! scene's coordinates, in which the first plate's origin is (0, 0) and
//! the others stand in the reference's grid for a [`Bed`].
//!
//! Nothing here knows of a window; a `Model` is cheap to copy (the meshes
//! are shared), which is what makes undoing an edit cheap for whoever
//! keeps the copies.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

use edge_3mf::{
    CustomGcode, Instance, InstanceRef, Kept, Object, ObjectKept, PaintKind, Part, PartKept,
    PartKind, Plate, PlateKept, PreciseSeam, Project,
};
use edge_config::Settings;
use edge_mesh::{Transform, airbrush::Field, hull::Hull};

#[path = "save.rs"]
mod save;
pub use reloaded::Reloaded;
pub use save::{Changed, Saved, Saving, own_settings, project_settings};

#[path = "plates.rs"]
mod plates;

#[path = "filaments.rs"]
pub(crate) mod filaments;

#[path = "arrangement.rs"]
pub(crate) mod arrangement;
#[path = "filament_nozzles.rs"]
pub(crate) mod filament_nozzles;

#[path = "height_pattern.rs"]
mod height_pattern;
#[path = "image_fill.rs"]
pub mod image_fill;
#[path = "image_objects.rs"]
mod image_objects;
pub use image_objects::{ImageObject, ImageObjectPart};
#[path = "item_settings.rs"]
mod item_settings;

#[path = "arrange.rs"]
pub(crate) mod arrange;
#[path = "baked.rs"]
pub(crate) mod baked;
pub use baked::BakedInto;
#[path = "brim_ears.rs"]
mod brim_ears;
#[path = "plate_filaments.rs"]
mod plate_filaments;
#[path = "primitives.rs"]
mod primitives;

#[path = "clipboard.rs"]
pub mod clipboard;
#[path = "cut.rs"]
mod cut;

#[path = "mesh_boolean.rs"]
mod mesh_boolean;
#[path = "split_by_colour.rs"]
mod split_by_colour;
#[path = "split_to_fit.rs"]
mod split_to_fit;

#[path = "assembled.rs"]
mod assembled;
#[path = "brought_in.rs"]
mod brought_in;
#[path = "emboss.rs"]
pub mod emboss;
#[path = "file_colours.rs"]
pub mod file_colours;
#[path = "import_mode.rs"]
pub mod import_mode;
#[path = "measure.rs"]
pub mod measure;
#[path = "other_bed.rs"]
mod other_bed;
#[path = "printed.rs"]
pub mod printed;
#[path = "reloaded.rs"]
mod reloaded;
#[path = "repainted.rs"]
mod repainted;
pub use repainted::mix_step;
use repainted::{EXACT, MadeOf, repainted};
#[path = "align.rs"]
mod align;
#[path = "face_under.rs"]
mod face_under;
#[path = "fit_volume.rs"]
mod fit_volume;
#[path = "sunk.rs"]
mod sunk;
#[path = "surface_under.rs"]
mod surface_under;
pub use align::{AlignTo, Aligned, Side};
pub use face_under::{FaceUnder, Neighbours};
pub use fit_volume::{BuildVolume, FitVolume, GAP_MOST};
pub use surface_under::{SnapHeld, SurfaceUnder};

#[path = "edited.rs"]
pub mod edited;

#[path = "sculpted.rs"]
pub mod sculpted;

#[path = "orient_job.rs"]
mod orient_job;

#[path = "mesh_ops.rs"]
mod mesh_ops;

#[path = "merged.rs"]
mod merged;

#[path = "auto_fitted.rs"]
mod auto_fitted;
pub use auto_fitted::AutoFitted;

#[path = "applied.rs"]
mod applied;
pub use applied::Applied;

#[path = "textured.rs"]
pub mod textured;
pub use arrange::{ArrangeOptions, ArrangeScope, Arranged, FillLayout, FillOptions, FillPlan};
pub use brim_ears::{BrimEar, BrimEars, EAR_RADIUS};
pub use cut::{
    CONNECTOR_HOLE_OVERLAP, CUT_THICKNESS_MAX, Connector, ConnectorKind, ConnectorShape,
    ConnectorStyle, CutDone, CutEdit, CutOptions, CutPieces, CutSection, CutStanding, CutThickness,
    DrawnCut, FaceHit, Groove, Prepared, connector_mesh,
};
pub use edge_arrange::FILL_CAP;
pub use filaments::{FlushBasis, MAX_FILAMENTS, NEXT_COLOURS};
pub use height_pattern::{
    Expansion, HandEdit, PatternGrid, PatternHealth, PatternProblem, expand_pattern,
    pattern_changes, pattern_clashes, pattern_edits, pattern_owns, pattern_problem,
};
pub use item_settings::SettingChange;
pub use mesh_boolean::{BooleanFailure, ObjectBoolean};
pub use mesh_ops::{MeshErrors, Remade, open_edges};
pub use orient_job::{OrientScope, Oriented};
pub use plates::{FIRST_LATER_LAYER, LAST_LAYER, LONGEST_PLATE_NAME, LayerSequence, PlateSettings};
pub use primitives::{PRIMITIVES, primitive_size};
pub use split_to_fit::{
    SplitArranged, SplitDone, SplitPart, SplitWatch, printer_volume, split_plan,
};

use crate::bed_edge::Edge as BedEdge;
use crate::{
    Chosen, Failure, Loaded, Overrides, PlateInfo,
    lay_on_face::{self, Face, Filter},
    load::{self, Held, Opened, plate_origin},
    scene::{SceneObject, object_of},
};

/// The most plates a model may have (PartPlate.hpp `MAX_PLATES_COUNT`).
pub const MAX_PLATES: usize = 36;

/// How far under the bed a copy's lowest point may be and still count as
/// standing on it.
const SINKING: f64 = load::SINKING;

/// The room left between objects that are put somewhere for the person:
/// what is added, cloned or arranged.
const APART: f64 = 6.0;

/// Numbers that tell objects, copies and shapes apart for whoever holds a
/// model. They are never part of what is sliced.
static NEXT: AtomicU64 = AtomicU64::new(1);

fn fresh() -> u64 {
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// The least and greatest corners of something, in mm.
pub type Reach = [[f64; 3]; 2];

/// The bed the plates are laid out for: the box round the printer's
/// printable area, in mm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bed {
    pub min: [f64; 2],
    pub max: [f64; 2],
}

impl Bed {
    /// From the least and greatest x and y: `[min_x, min_y, max_x, max_y]`.
    pub fn of(extent: [f64; 4]) -> Self {
        Self {
            min: [extent[0], extent[1]],
            max: [extent[2], extent[3]],
        }
    }

    /// The box round the corners of `printable_area`, each "XxY"; none
    /// where the settings do not say how large the bed is.
    pub fn in_settings(settings: &Settings) -> Option<Self> {
        let mut extent: Option<[f64; 4]> = None;
        for corner in settings.texts("printable_area")? {
            let (x, y) = corner.split_once('x')?;
            let (x, y): (f64, f64) = (x.trim().parse().ok()?, y.trim().parse().ok()?);
            let [min_x, min_y, max_x, max_y] = extent.unwrap_or([x, y, x, y]);
            extent = Some([min_x.min(x), min_y.min(y), max_x.max(x), max_y.max(y)]);
        }
        extent.map(Self::of)
    }

    /// Whether what reaches this far, in the coordinates of its plate,
    /// stands wholly beside the bed: a hair (`BuildVolume::SceneEpsilon`)
    /// is let pass, and what touches the bed is not off it.
    pub(crate) fn clear_of(&self, reach: &Reach) -> bool {
        const NEAR: f64 = 1e-4;
        !overlaps(
            reach,
            [
                self.min[0] - NEAR,
                self.min[1] - NEAR,
                self.max[0] + NEAR,
                self.max[1] + NEAR,
            ],
        )
    }

    /// Whole millimetres, as the reference takes a bed's size.
    fn size(&self) -> (f64, f64) {
        (
            (self.max[0] - self.min[0]).trunc(),
            (self.max[1] - self.min[1]).trunc(),
        )
    }

    /// Where plate `index` of `count` stands in the scene.
    pub fn origin(&self, index: usize, count: usize) -> (f64, f64) {
        let (width, depth) = self.size();
        crate::plate_position(index, count.max(1), width, depth)
    }

    /// Where what stood on a plate that is taken away is put: beside the
    /// plates that are left (PartPlate.cpp `compute_origin_for_unprintable`).
    fn aside(&self, count: usize) -> (f64, f64) {
        let columns = ((count as f64).sqrt().ceil() as usize).max(1);
        let (index, columns) = if count == columns * columns {
            (count + columns - 1, columns + 1)
        } else {
            (count, columns)
        };
        let (width, depth) = self.size();
        let (row, column) = (index / columns, index % columns);
        (column as f64 * width * 1.2, -(row as f64) * depth * 1.2)
    }

    /// The bed of the plate that stands at `origin`, as a box on the ground.
    fn at(&self, origin: (f64, f64)) -> [f64; 4] {
        [
            self.min[0] + origin.0,
            self.min[1] + origin.1,
            self.max[0] + origin.0,
            self.max[1] + origin.1,
        ]
    }
}

/// Whether a box and a bed's box share any ground.
fn overlaps(reach: &Reach, bed: [f64; 4]) -> bool {
    reach[0][0] <= bed[2] && reach[1][0] >= bed[0] && reach[0][1] <= bed[3] && reach[1][1] >= bed[1]
}

/// Whether a box lies within a bed's box.
fn within(reach: &Reach, bed: [f64; 4]) -> bool {
    reach[0][0] >= bed[0] && reach[1][0] <= bed[2] && reach[0][1] >= bed[1] && reach[1][1] <= bed[3]
}

/// How a copy stands to a plate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    /// Wholly on it and no higher than the printer prints.
    On,
    /// Partly over its edge.
    OverTheEdge,
    /// Higher than the printer prints.
    TooHigh,
    /// Wholly beside every plate: not printed.
    Off,
}

/// Where a copy that is dragged stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stands {
    /// The number of the plate; none beside all of them, and for a bare
    /// model, which has none.
    pub plate: Option<u32>,
    pub how: Standing,
}

/// Whether `shape`, at `local` on a plate, reaches over the sides of its
/// bed's box. Of a sunk one only what is over the bed counts (PartPlate.cpp
/// `check_outside`).
fn over_the_side(shape: &Shape, local: &Transform, reach: &Reach, bed: &Bed) -> bool {
    let reach = match reach[0][2] < SINKING {
        true => shape.reach_over_bed(local),
        false => Some(*reach),
    };
    reach.is_some_and(|reach| !within(&reach, bed.at((0.0, 0.0))))
}

/// The same for the edge of a bed that is no box.
fn over_the_round(shape: &Shape, local: &Transform, reach: &Reach, edge: &BedEdge) -> bool {
    let [low, high] = reach;
    // Its box wholly on the bed, it is too: neither kind of bed has a dent.
    let corners = [low[0], high[0]].map(|x| [low[1], high[1]].map(|y| edge.off([x, y])));
    if corners == [[false; 2]; 2] {
        return false;
    }
    match shape.hull() {
        Some(hull) if low[2] >= SINKING => (hull.points.iter())
            .map(|point| local.apply(*point))
            .any(|[x, y, _]| edge.off([x, y])),
        _ => {
            let mut off = false;
            shape.over_bed(local, |[x, y, _]| off = off || edge.off([x, y]));
            off
        }
    }
}

/// Whether what reaches so far rises over `height`, how high the printer
/// prints in mm; not where it does not say.
fn too_high(reach: &Reach, height: Option<f64>) -> bool {
    height.is_some_and(|height| height > 0.0 && reach[1][2] >= height + 1e-4)
}

/// An object's geometry: its parts, each with what it is and the filament
/// it prints in. Shared by every copy of the model that has not changed it.
#[derive(Debug)]
pub struct Shape {
    stamp: u64,
    /// What it looks like: shared with the shape it was made from when
    /// only what is painted on it for the slice changed (supports, seams,
    /// fuzzy skin), which is not drawn with it, so that its mesh to look
    /// at need not be made and sent again.
    look: Arc<Look>,
    parts: Vec<Part>,
    /// A number for each part that stays the part's through every edit
    /// that leaves it there, in the order of `parts`.
    ids: Vec<u64>,
    /// The convex hull of its printed parts, worked out when first asked.
    hull: OnceLock<Option<Hull>>,
    /// Whether each part's mesh is of several pieces, worked out when
    /// first asked.
    pieces: OnceLock<Vec<bool>>,
    /// A tree of boxes round each printed part's triangles, for what a
    /// line of sight meets ("Cut"'s "Pick face"), made when first asked.
    trees: OnceLock<Vec<Option<edge_mesh::raycast::Tree>>>,
    /// What each part's mesh statistics say (mesh_ops.rs), worked out
    /// when first asked.
    errors: OnceLock<Vec<MeshErrors>>,
}

impl Shape {
    fn new(parts: Vec<Part>) -> Arc<Self> {
        let ids = parts.iter().map(|_| fresh()).collect();
        Self::keeping(parts, ids)
    }

    /// A tree of boxes round each printed part's triangles, for what a
    /// line of sight meets; none for the parts that are not printed.
    fn trees(&self) -> &[Option<edge_mesh::raycast::Tree>] {
        self.trees.get_or_init(|| {
            (self.parts.iter())
                .map(|part| {
                    (part.kind == PartKind::Normal)
                        .then(|| edge_mesh::raycast::Tree::new(&part.mesh))
                })
                .collect()
        })
    }

    /// A shape of these parts, each keeping the number it had.
    fn keeping(parts: Vec<Part>, ids: Vec<u64>) -> Arc<Self> {
        debug_assert_eq!(parts.len(), ids.len());
        Arc::new(Self {
            stamp: fresh(),
            look: Arc::new(Look { stamp: fresh() }),
            parts,
            ids,
            hull: OnceLock::new(),
            pieces: OnceLock::new(),
            trees: OnceLock::new(),
            errors: OnceLock::new(),
        })
    }

    /// Whether "Split to objects" can be done to it (GUI_ObjectList.cpp
    /// `is_splittable(true)`): it has several parts, of whatever kind, or
    /// its one part is of several pieces.
    pub fn splits_to_objects(&self) -> bool {
        self.parts.len() > 1 || self.splits_to_parts()
    }

    /// Whether "Split to parts" can be done to it (`is_splittable(false)`
    /// with the object selected): it has one part, of several pieces.
    pub fn splits_to_parts(&self) -> bool {
        self.parts.len() == 1 && self.part_splits(0)
    }

    /// Whether part `at` can be split ("Split" of a part:
    /// `ModelVolume::is_splittable`): its mesh is of several pieces.
    pub fn part_splits(&self, at: usize) -> bool {
        self.pieces
            .get_or_init(|| {
                self.parts
                    .iter()
                    .map(|part| edge_mesh::split::is_splittable(&part.mesh))
                    .collect()
            })
            .get(at)
            .copied()
            .unwrap_or(false)
    }

    /// The number of each part, in order: see [`Shape::parts`].
    pub fn part_ids(&self) -> &[u64] {
        &self.ids
    }

    /// Its parts, in order.
    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    /// The convex hull of its printed parts in the object's own
    /// coordinates: what it can rest on. None when they do not enclose
    /// anything (flat, or nothing at all). The reference merges the hulls
    /// of the parts and takes the hull of that (LayOnFace.cpp
    /// `lay_on_face_planes`), which is the same solid.
    pub fn hull(&self) -> Option<&Hull> {
        self.hull
            .get_or_init(|| {
                let points: Vec<[f64; 3]> = self
                    .printed()
                    .flat_map(|part| {
                        part.mesh
                            .vertices
                            .iter()
                            .map(|vertex| part.transform.apply(vertex.map(f64::from)))
                    })
                    .collect();
                edge_mesh::hull::convex_hull(&points)
            })
            .as_ref()
    }

    /// A number that is this shape's alone: another shape, or this one
    /// with another filament, has another.
    pub fn stamp(&self) -> u64 {
        self.stamp
    }

    /// What it looks like ([`Look`]): two shapes with the same look have
    /// the same mesh to look at ([`Shape::mesh`]).
    pub fn look(&self) -> &Arc<Look> {
        &self.look
    }

    /// The shape as one mesh to look at, in the object's own coordinates,
    /// with what each triangle is. This is the costly part of showing a
    /// model; it is the same for as long as [`Shape::stamp`] is.
    pub fn mesh(&self, name: &str) -> SceneObject {
        object_of(&Object {
            id: 0,
            name: Some(name.to_owned()),
            filament: None,
            parts: self.parts.clone(),
            instances: Vec::new(),
            kept: None,
        })
    }

    /// The filaments its printed parts are set to, in ascending order.
    /// Colours painted onto it are not counted.
    pub fn filaments(&self) -> Vec<usize> {
        let mut used: Vec<usize> = self.printed().map(|part| part.filament).collect();
        used.sort_unstable();
        used.dedup();
        used
    }

    /// Its printed parts as one mesh, where `transform` puts it.
    pub(crate) fn printed_mesh(&self, transform: &Transform) -> edge_mesh::Mesh {
        let mut mesh = edge_mesh::Mesh::default();
        for part in self.printed() {
            mesh.append(&part.mesh, &part.transform.then(transform));
        }
        mesh
    }

    fn printed(&self) -> impl Iterator<Item = &Part> {
        self.parts
            .iter()
            .filter(|part| part.kind == PartKind::Normal)
    }

    /// The corners of its printed material where `transform` puts it.
    fn reach(&self, transform: &Transform) -> Option<Reach> {
        let mut reach: Option<Reach> = None;
        for part in self.printed() {
            let placed = part.transform.then(transform);
            for vertex in &part.mesh.vertices {
                let point = placed.apply(vertex.map(f64::from));
                let [low, high] = reach.get_or_insert([point, point]);
                for axis in 0..3 {
                    low[axis] = low[axis].min(point[axis]);
                    high[axis] = high[axis].max(point[axis]);
                }
            }
        }
        reach
    }
}

/// What a shape looks like, shared by the shapes that look alike: see
/// [`Shape::look`].
#[derive(Debug)]
pub struct Look {
    stamp: u64,
}

impl Look {
    /// A number that is this look's alone.
    pub fn stamp(&self) -> u64 {
        self.stamp
    }
}

impl ModelCopy {
    fn raise(&mut self, up: f64) {
        self.world.rows[3][2] += up;
        self.local.rows[3][2] += up;
        for end in self.reach.iter_mut().flatten() {
            end[2] += up;
        }
    }
}

/// One object of a model.
#[derive(Clone, Debug)]
pub struct ModelObject {
    id: u64,
    name: String,
    /// The filament the object itself is set to, counting from 1, when it
    /// is: its parts without one of their own print in it, else in the
    /// first (the reference's object `extruder`, 0 for none).
    filament: Option<usize>,
    shape: Arc<Shape>,
    copies: Vec<ModelCopy>,
    /// What its file held of it beyond this, to be saved with it.
    kept: Option<Arc<ObjectKept>>,
}

impl ModelObject {
    /// Whether a cut made it (`ModelObject::is_cut`).
    pub fn is_cut(&self) -> bool {
        self.cut().is_some()
    }

    /// The object as a project's file has it, the one at `at`.
    fn in_project(&self, at: usize) -> Object {
        Object {
            id: at as u32 + 1,
            name: Some(self.name.clone()).filter(|name| !name.is_empty()),
            filament: self.filament,
            parts: self.shape.parts.clone(),
            instances: (self.copies.iter())
                .map(|copy| Instance {
                    transform: copy.world,
                    printable: copy.printable,
                })
                .collect(),
            kept: self.kept.clone(),
        }
    }

    /// How high its printed parts reach as its first copy stands, as the
    /// slice reckons it ([`edge_mesh::SlicingMesh::top`]): a hair off what
    /// its mesh in single precision has, which decides whether a layer
    /// whose middle falls on the top is made.
    pub(crate) fn cut_top(&self) -> Option<f64> {
        let object = self.in_project(0);
        let first = object.instances.first()?;
        edge_3mf::placement(&object, first)
            .cut_all(&object, PartKind::Normal)?
            .top()
    }

    /// A number that stays this object's through every edit.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// The name it goes by; empty when it has none.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The cut that made it, when it was kept editable ("Edit cut...").
    pub fn cut_recipe(&self) -> Option<&Arc<edge_3mf::CutRecipe>> {
        self.kept.as_deref()?.recipe()
    }

    pub fn shape(&self) -> &Arc<Shape> {
        &self.shape
    }

    pub fn copies(&self) -> &[ModelCopy] {
        &self.copies
    }

    /// How many parts it is made of.
    pub fn parts(&self) -> usize {
        self.shape.parts.len()
    }

    /// The filament the object itself is set to, when it is: what a part
    /// without one of its own prints in ("default"), else filament 1.
    pub fn filament(&self) -> Option<usize> {
        self.filament
    }

    /// What a part without a filament of its own prints in.
    fn default_filament(&self) -> usize {
        self.filament.unwrap_or(1)
    }

    /// The filament a part of it prints in, in a project that has `count`
    /// of them (`crate::missing_filaments`).
    pub(crate) fn prints(&self, part: &Part, count: Option<usize>) -> usize {
        crate::missing_filaments::given(part.own_filament, self.filament, count).unwrap_or(1)
    }
}

/// One copy of an object (the reference's instance): where it stands.
#[derive(Clone, Debug)]
pub struct ModelCopy {
    id: u64,
    /// Takes the object's coordinates to the project's, in which its
    /// plate's origin is [`ModelPlate::origin`]. This is what is sliced.
    world: Transform,
    /// The same measured from its plate's origin; for a copy on no plate,
    /// from the first plate's.
    local: Transform,
    /// The corners of its printed material under `local`.
    reach: Option<Reach>,
    printable: bool,
}

impl ModelCopy {
    /// A number that stays this copy's through every edit.
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn printable(&self) -> bool {
        self.printable
    }

    /// Takes the object's coordinates to those of the copy's plate, whose
    /// origin is the bed's (0, 0); for a copy on no plate, to the scene's.
    pub fn transform(&self) -> Transform {
        self.local
    }

    /// Takes the object's coordinates to the project's, in which each
    /// plate stands where the reference's grid of plates puts it: what an
    /// export of the model's objects places them by.
    pub fn world(&self) -> Transform {
        self.world
    }

    /// The corners of its printed material in the coordinates of
    /// [`ModelCopy::transform`]; none when it has no printed material.
    pub fn reach(&self) -> Option<Reach> {
        self.reach
    }
}

/// One plate of a model.
#[derive(Clone, Debug)]
pub struct ModelPlate {
    /// What the plate goes by whatever its number and through undo: new
    /// for a plate that is added or duplicated.
    key: u64,
    id: u32,
    name: String,
    first_layer_sequence: Vec<u32>,
    /// Where the plate's origin is in the coordinates its copies are kept
    /// in: where the file has it for a plate that was read, which is what
    /// lets an untouched plate slice to the bytes its file does. None when
    /// the file does not say how large its bed is.
    origin: Option<(f64, f64)>,
    /// The copies on it, in the order the plate lists them.
    order: Vec<u64>,
    /// What its file held of it beyond this, to be saved with it.
    pub(crate) kept: Option<Arc<PlateKept>>,
    /// What its slice depended on when it was read: while that is so, its
    /// pictures in the file still show it.
    pub(crate) read: Option<PlateStamp>,
    /// The G-code set at its layers (pauses, custom G-code, filament
    /// changes), when it has an entry: one emptied stays, as the
    /// reference keeps it. It goes with the plate, whatever its number.
    custom_gcode: Option<CustomGcode>,
}

impl ModelPlate {
    /// What tells the plate apart while it is open, wherever it is moved:
    /// the same again when undo brings it back.
    pub fn key(&self) -> u64 {
        self.key
    }

    /// The plate's number, from 1.
    pub fn id(&self) -> u32 {
        self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// The copies on it, by [`ModelCopy::id`], in the plate's own order.
    pub fn copies(&self) -> &[u64] {
        &self.order
    }

    /// The order it sets for filaments on the first layer.
    pub(crate) fn first_layer_sequence(&self) -> &[u32] {
        &self.first_layer_sequence
    }

    /// The G-code set at its layers, when it has an entry.
    pub fn custom_gcode(&self) -> Option<&CustomGcode> {
        self.custom_gcode.as_ref()
    }
}

/// The settings that say where each plate's prime tower is put.
pub const TOWER_PLACE: [&str; 2] = ["wipe_tower_x", "wipe_tower_y"];

/// Where a new plate's prime tower goes, and on a printer whose bed moves
/// (PartPlate.cpp `WIPE_TOWER_DEFAULT_X_POS`, `I3_WIPE_TOWER_DEFAULT_X_POS`).
const NEW_TOWER: [f64; 2] = [13.0, 214.5];
const I3_TOWER: [f64; 2] = [0.0, 250.0];

/// What a plate's slice depends on: equal for two models exactly when the
/// plate would slice alike in both.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct PlateStamp {
    /// Where the plate is among the others, and its first layer's order.
    index: usize,
    first_layer_sequence: Vec<u32>,
    /// What else it sets for itself (its bed type, print sequence, vase
    /// mode, later layers' order), as a slice reads it.
    own: Vec<(&'static str, String)>,
    origin: Option<[u64; 2]>,
    /// Each printable copy on it: its shape and where it stands.
    copies: Vec<(u64, [u64; 12])>,
    /// A bare model, which slicing puts in the middle of the bed.
    lone: bool,
    /// Where its prime tower was put.
    tower: [u64; 2],
}

impl PlateStamp {
    /// Whether nothing on the plate is printed.
    pub(crate) fn is_empty(&self) -> bool {
        self.copies.is_empty()
    }
}

/// A part's paint, and with [`Model::set_airbrush`] the field it is of.
type PaintedPart<'a> = (u64, &'a [(u32, String)], Option<Option<Arc<Field>>>);

/// What the Airbrush leaves on a part ([`Model::set_airbrush`]).
#[derive(Clone, Debug)]
pub struct Sprayed {
    pub part: u64,
    /// The part's whole paint, the field's specks in it.
    pub codes: Vec<(u32, String)>,
    pub field: Option<Arc<Field>>,
}

/// A part to add to an object: see [`Model::add_part`].
#[derive(Clone, Debug)]
pub struct NewPart {
    pub name: String,
    pub kind: PartKind,
    /// In its own coordinates.
    pub mesh: edge_mesh::Mesh,
    /// Takes the mesh to the object's coordinates.
    pub transform: Transform,
}

/// Why an edit was not made.
fn refused(reason: impl Into<String>) -> Failure {
    reason.into().into()
}

/// A model in memory: see the module's own words.
#[derive(Clone, Debug)]
pub struct Model {
    /// What it was read from; none for one that was put together here.
    path: Option<PathBuf>,
    objects: Vec<ModelObject>,
    plates: Vec<ModelPlate>,
    settings: Option<Arc<Settings>>,
    /// A bare model as it was read: one mesh with no place on a bed.
    /// Slicing puts it in the middle, standing on the bed.
    bare: bool,
    /// Whether anything in it was put where it stands by hand.
    placed: bool,
    /// What its file held beyond this, to be saved with it.
    kept: Option<Arc<Kept>>,
    /// The G-code set at layers of a model without plates, which is
    /// plate 1's as the reference reads it; it goes to plate 1 when that
    /// is made.
    loose_custom_gcode: Option<CustomGcode>,
    /// Whether its filaments were changed here ([`Model::add_filament`]
    /// and the rest) or a prime tower was moved, so that its settings are no
    /// longer its file's.
    filaments_edited: bool,
    /// For a model without settings of its own, what says what its
    /// filaments are once they were changed: their colours and what is
    /// flushed between them. A slice lays the presets over it.
    filament_lists: Option<Arc<Settings>>,
    /// The presets kept inside the project, to be written in place of
    /// those its file carried; none to leave the file's as they were
    /// ([`Model::set_inside`]).
    pub(crate) inside: Option<Arc<Vec<edge_3mf::InsidePreset>>>,
    /// The key ([`ModelPlate::key`]) of the plate a model without plates
    /// is given.
    loose_key: u64,
    /// What each plate has been through, by its key, to be written in
    /// place of what its file said; none to leave that as it was
    /// ([`Model::set_print_histories`]).
    histories: Option<Arc<BTreeMap<u64, edge_3mf::PrintHistory>>>,
    /// Its own fees and markup, to be written in place of those its file
    /// has; none to leave them ([`Model::set_pricing`]).
    pub(crate) pricing: Option<String>,
    /// The pictures drawn of its plates here and what its file's show
    /// (`covers.rs`).
    pub(crate) covers: crate::covers::Covers,
}

impl Default for Model {
    fn default() -> Self {
        Self::new()
    }
}

impl Model {
    /// A model with nothing in it, to add to.
    pub fn new() -> Self {
        Self {
            path: None,
            objects: Vec::new(),
            plates: Vec::new(),
            settings: None,
            bare: false,
            placed: true,
            kept: None,
            loose_custom_gcode: None,
            filaments_edited: false,
            filament_lists: None,
            inside: None,
            loose_key: fresh(),
            histories: None,
            pricing: None,
            covers: Default::default(),
        }
    }

    /// Reads an STL (binary or ASCII) or a 3MF project.
    pub fn open(path: &Path) -> Result<Self, Failure> {
        Ok(Self::from(crate::open(path, None)?))
    }

    /// [`Model::open`], as the reference's window opens a project
    /// ([`Model::in_window`]).
    pub fn open_in_window(path: &Path) -> Result<Self, Failure> {
        Ok(Self::in_window(crate::open(path, None)?))
    }

    /// A file that was read, as the reference's window opens it: its objects
    /// as high as [`Opened::as_window_opens_it`] has them, each on the plate
    /// it stands on.
    pub fn in_window(opened: Opened) -> Self {
        let mut model = Self::from(opened.as_window_opens_it());
        let bed = (model.settings.as_deref()).and_then(Bed::in_settings);
        model.join_plates(bed.as_ref());
        model
    }

    /// [`Model::open`], for objects to add to a plate
    /// ([`Opened::as_added`]).
    pub fn open_to_add(path: &Path) -> Result<Self, Failure> {
        Ok(Self::from(crate::open(path, None)?.as_added()))
    }

    fn named(&self) -> PathBuf {
        self.path.clone().unwrap_or_else(|| "the project".into())
    }

    // ---- what is in it ----

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn objects(&self) -> &[ModelObject] {
        &self.objects
    }

    pub fn plates(&self) -> &[ModelPlate] {
        &self.plates
    }

    /// The settings a project was saved with.
    pub fn settings(&self) -> Option<&Arc<Settings>> {
        self.settings.as_ref()
    }

    /// What a slice lays the presets over: its own settings, else what
    /// says what its filaments are once they were changed here.
    pub fn underlying(&self) -> Option<&Arc<Settings>> {
        self.settings.as_ref().or(self.filament_lists.as_ref())
    }

    /// Puts other settings in their place.
    pub(crate) fn set_underlying(&mut self, settings: Settings) {
        if self.settings.is_some() {
            self.settings = Some(Arc::new(settings));
        } else {
            self.filament_lists = Some(Arc::new(settings));
        }
    }

    /// Where the prime towers of the plates are put (`wipe_tower_x`, `_y`),
    /// at least `count` of them: a plate without a place of its own has the
    /// first one's, as in the reference.
    pub(crate) fn tower_places(&self, count: usize) -> [Vec<f64>; 2] {
        TOWER_PLACE.map(|key| {
            let read = |settings: &Settings| -> Option<Vec<f64>> {
                (settings.texts(key)?.iter())
                    .map(|text| text.trim().parse().ok())
                    .collect()
            };
            let mut places = (self.underlying().and_then(|own| read(own)))
                .or_else(|| read(edge_config::reference_defaults()))
                .filter(|places| !places.is_empty())
                .unwrap_or_else(|| vec![0.0]);
            let first = places[0];
            places.resize(places.len().max(count), first);
            places
        })
    }

    /// Whether the project says where its prime towers stand.
    pub fn has_tower_places(&self) -> bool {
        (self.underlying()).is_some_and(|own| own.texts(TOWER_PLACE[0]).is_some())
    }

    /// Changes where the towers of the plates are put, one for each plate and
    /// axis, where the project says it; one that does not has them all at the
    /// default.
    pub(crate) fn change_tower_places(&mut self, change: impl Fn(&mut Vec<f64>, usize)) {
        if !self.has_tower_places() {
            return;
        }
        let mut places = self.tower_places(self.plates.len());
        for (axis, places) in places.iter_mut().enumerate() {
            places.truncate(self.plates.len().max(1));
            change(places, axis);
        }
        self.put_towers(places);
    }

    /// Where the tower of a new plate goes (`WIPE_TOWER_DEFAULT_X_POS`, and
    /// `I3_WIPE_TOWER_DEFAULT_X_POS` for a bed that moves); a slice holds it
    /// to the bed.
    fn new_tower_place(&self) -> [f64; 2] {
        let i3 = (self.underlying()).is_some_and(|own| own.text("printer_structure") == Some("i3"));
        if i3 { I3_TOWER } else { NEW_TOWER }
    }

    /// Writes where the prime towers of the plates are put.
    pub(crate) fn put_towers(&mut self, places: [Vec<f64>; 2]) {
        let mut own = self
            .underlying()
            .map(|own| (**own).clone())
            .unwrap_or_default();
        for (key, places) in TOWER_PLACE.into_iter().zip(places) {
            let places = places.iter().map(|at| format!("{at}")).collect();
            own.insert(key, edge_config::Value::Many(places));
        }
        self.set_underlying(own);
        // Saved as they are now, not as the file has them.
        self.filaments_edited = true;
    }

    /// Puts the corner of a plate's prime tower at `at` on the plate; the
    /// other plates' stay where they are.
    pub fn place_tower(&mut self, plate: u32, at: [f64; 2]) -> Result<(), Failure> {
        let index = (self.plate_index(plate))
            .ok_or_else(|| refused(format!("there is no plate {plate}")))?;
        let mut places = self.tower_places(self.plates.len());
        for (places, at) in places.iter_mut().zip(at) {
            places[index] = at;
        }
        self.put_towers(places);
        Ok(())
    }

    /// A bare model that nothing has been done to: it has no place on a
    /// bed of its own, and slicing puts it in the middle.
    pub fn bare(&self) -> bool {
        self.bare
    }

    /// Whether anything in it stands where it was put by hand, so that
    /// slicing leaves all of it where it is.
    pub fn placed(&self) -> bool {
        self.placed
    }

    /// Where a copy is: its object's and its own position in the lists.
    fn find(&self, copy: u64) -> Option<(usize, usize)> {
        self.objects.iter().enumerate().find_map(|(at, object)| {
            let copy = object.copies.iter().position(|held| held.id == copy)?;
            Some((at, copy))
        })
    }

    pub(crate) fn object_at(&self, id: u64) -> Result<usize, Failure> {
        self.objects
            .iter()
            .position(|object| object.id == id)
            .ok_or_else(|| refused(format!("there is no object {id}")))
    }

    fn copy_at(&self, id: u64) -> Result<(usize, usize), Failure> {
        self.find(id)
            .ok_or_else(|| refused(format!("there is no copy {id}")))
    }

    /// The plate a copy is on, as a position in [`Model::plates`].
    pub fn plate_of(&self, copy: u64) -> Option<usize> {
        self.plates
            .iter()
            .position(|plate| plate.order.contains(&copy))
    }

    fn plate_index(&self, id: u32) -> Option<usize> {
        self.plates.iter().position(|plate| plate.id == id)
    }

    /// Every plate in order with what is on it, as [`Opened::plate_list`]
    /// lists a file's.
    pub fn plate_list(&self) -> Vec<PlateInfo> {
        self.plates
            .iter()
            .map(|plate| {
                let on: Vec<(&ModelObject, &ModelCopy)> = plate
                    .order
                    .iter()
                    .filter_map(|copy| self.find(*copy))
                    .map(|(object, copy)| {
                        (&self.objects[object], &self.objects[object].copies[copy])
                    })
                    .filter(|(_, copy)| copy.printable)
                    .collect();
                PlateInfo {
                    id: plate.id,
                    name: plate.name.clone(),
                    filaments: self.loaded_of(filaments_of(
                        on.iter().map(|(object, _)| *object),
                        self.own_count(),
                    )),
                    objects: on.iter().map(|(object, _)| object.name.clone()).collect(),
                }
            })
            .collect()
    }

    /// The filaments everything printable in it prints in, by number from
    /// 1, in order: on its plates when it has plates, else all of it.
    pub fn filaments(&self) -> Vec<usize> {
        if self.bare {
            return vec![1];
        }
        let on_a_plate = |copy: &ModelCopy| {
            self.plates.is_empty()
                || self
                    .plates
                    .iter()
                    .any(|plate| plate.order.contains(&copy.id))
        };
        self.loaded_of(filaments_of(
            self.objects.iter().filter(|object| {
                object
                    .copies
                    .iter()
                    .any(|copy| copy.printable && on_a_plate(copy))
            }),
            self.own_count(),
        ))
    }

    /// The loaded filaments that `filaments` are laid in: a mixed one is laid
    /// in those it is made of.
    pub(crate) fn loaded_of(&self, filaments: Vec<usize>) -> Vec<usize> {
        match self.underlying() {
            Some(own) => crate::mixed::loaded_of(own, filaments),
            None => filaments,
        }
    }

    /// How many filaments its settings give it, the mixed ones with them; none where they say
    /// nothing of any.
    pub(crate) fn own_count(&self) -> Option<usize> {
        self.underlying()
            .and_then(|own| crate::missing_filaments::project_has(own))
    }

    /// What the slice of a plate depends on; of the whole model for one
    /// without plates.
    pub fn stamp(&self, plate: Option<u32>) -> PlateStamp {
        let bits = |transform: &Transform| -> [u64; 12] {
            std::array::from_fn(|at| transform.rows[at / 3][at % 3].to_bits())
        };
        let entry = |(object, copy): (usize, usize)| {
            let (object, copy) = (&self.objects[object], &self.objects[object].copies[copy]);
            copy.printable
                .then(|| (object.shape.stamp, bits(&copy.world)))
        };
        let tower = |index: usize| {
            let places = self.tower_places(index + 1);
            [places[0][index].to_bits(), places[1][index].to_bits()]
        };
        match plate.and_then(|id| self.plate_index(id)) {
            Some(index) => {
                let plate = &self.plates[index];
                PlateStamp {
                    tower: tower(index),
                    index,
                    first_layer_sequence: plate.first_layer_sequence.clone(),
                    own: load::plate_config(plate.kept.as_deref()),
                    origin: plate.origin.map(|(x, y)| [x.to_bits(), y.to_bits()]),
                    copies: plate
                        .order
                        .iter()
                        .filter_map(|copy| self.find(*copy))
                        .filter_map(entry)
                        .collect(),
                    lone: false,
                }
            }
            None => PlateStamp {
                copies: self
                    .objects
                    .iter()
                    .enumerate()
                    .flat_map(|(at, object)| (0..object.copies.len()).map(move |copy| (at, copy)))
                    .filter_map(entry)
                    .collect(),
                lone: self.bare,
                tower: tower(0),
                ..PlateStamp::default()
            },
        }
    }

    // ---- slicing ----

    /// The model as a project of the file's kind, each copy where it is
    /// kept, for the code that gathers what a plate prints.
    fn project(&self) -> Project {
        Project {
            objects: self
                .objects
                .iter()
                .enumerate()
                .map(|(at, object)| object.in_project(at))
                .collect(),
            plates: self
                .plates
                .iter()
                .map(|plate| Plate {
                    id: plate.id,
                    name: plate.name.clone(),
                    first_layer_sequence: plate.first_layer_sequence.clone(),
                    instances: plate
                        .order
                        .iter()
                        .filter_map(|copy| self.find(*copy))
                        .map(|(object, instance)| InstanceRef { object, instance })
                        .collect(),
                    kept: plate.kept.clone(),
                })
                .collect(),
            settings: None,
            custom_gcode: self.custom_gcode_by_plate(),
            kept: self.kept.clone(),
        }
    }

    /// Everything on a plate, where it sits on the bed: what
    /// [`crate::prepare`] takes. `plate` is the plate's number; left out,
    /// it is plate 1 when the model has plates, as [`crate::open`] has it.
    ///
    /// What stands wholly off the bed the model's own settings have is left
    /// out; for another printer's, see [`Model::place_for`].
    pub fn place(&self, plate: Option<u32>) -> Result<Loaded, Failure> {
        self.place_for(plate, &Chosen::default(), &Overrides::default())
    }

    /// [`Model::place`] on the bed of the printer it is sliced for.
    pub fn place_for(
        &self,
        plate: Option<u32>,
        chosen: &Chosen,
        overrides: &Overrides,
    ) -> Result<Loaded, Failure> {
        let path = self.named();
        if self.bare {
            let mesh = self.objects[0].shape.parts[0].mesh.as_ref().clone();
            let mut loaded = load::lone(&path, mesh)?;
            // The name it has where that is no longer its file's: saved as a
            // project, it is still what it was.
            loaded.labels[0].name = self.name_of(0);
            // Its filaments' colours and flushing volumes, which a printer
            // brings without anything being done to it.
            loaded.settings = self.underlying().map(|settings| (**settings).clone());
            return Ok(loaded);
        }
        let index = match plate {
            Some(id) => Some(self.plate_index(id).ok_or_else(|| {
                let ids: Vec<String> = self
                    .plates
                    .iter()
                    .map(|plate| plate.id.to_string())
                    .collect();
                match ids.as_slice() {
                    [] => format!("{}: no plate {id}; it has no plates", path.display()),
                    _ => format!(
                        "{}: no plate {id}; it has plates {}",
                        path.display(),
                        ids.join(", ")
                    ),
                }
            })?),
            None => self.plate_index(1),
        };
        let origin = index
            .map(|index| {
                let plate = &self.plates[index];
                plate.origin.ok_or_else(|| load::unplaced(&path, plate.id))
            })
            .transpose()?;
        let settings = self.underlying().map(|settings| (**settings).clone());
        let bed = chosen.bed(overrides, settings.as_ref());
        let mut loaded = load::placed(&path, &self.project(), index, origin, settings, bed)?;
        loaded.placed = self.placed;
        Ok(loaded)
    }

    // ---- edits ----

    /// Sets where a copy stands, in its plate's own coordinates.
    fn stand(&mut self, at: (usize, usize), plate: Option<usize>, local: Transform) {
        let origin = plate
            .and_then(|plate| self.plates[plate].origin)
            .unwrap_or((0.0, 0.0));
        let object = &mut self.objects[at.0];
        let reach = object.shape.reach(&local);
        let copy = &mut object.copies[at.1];
        copy.local = local;
        copy.world = local.then(&Transform::translation([origin.0, origin.1, 0.0]));
        copy.reach = reach;
        if at.1 == 0 {
            self.bake_for_size(at.0);
        }
    }

    /// Puts a copy on a plate, or on none, leaving it where it stands in
    /// its coordinates.
    fn assign(&mut self, copy: u64, plate: Option<usize>) {
        for held in &mut self.plates {
            held.order.retain(|id| *id != copy);
        }
        if let Some(plate) = plate {
            self.plates[plate].order.push(copy);
        }
    }

    /// Where a plate stands in the scene; (0, 0) with no bed to lay the
    /// plates out for.
    fn standing(&self, bed: Option<&Bed>, plate: Option<usize>) -> (f64, f64) {
        match (bed, plate) {
            (Some(bed), Some(plate)) => bed.origin(plate, self.plates.len()),
            _ => (0.0, 0.0),
        }
    }

    /// Where a copy stands in the scene: its transform there and the
    /// corners of its printed material.
    pub fn in_scene(&self, bed: Option<&Bed>, copy: u64) -> Option<(Transform, Option<Reach>)> {
        let (object, at) = self.find(copy)?;
        let held = &self.objects[object].copies[at];
        let (x, y) = self.standing(bed, self.plate_of(copy));
        let moved = held.reach.map(|[low, high]| {
            [
                [low[0] + x, low[1] + y, low[2]],
                [high[0] + x, high[1] + y, high[2]],
            ]
        });
        Some((held.local.then(&Transform::translation([x, y, 0.0])), moved))
    }

    /// Whether a copy its file has on a plate stands wholly beside that
    /// plate's bed: it is left out of the plate's print, as the reference
    /// does (BuildVolume.cpp `object_state`, `Outside`).
    pub fn stands_off(&self, bed: Option<&Bed>, copy: u64) -> bool {
        let (Some(bed), Some(_), Some((object, at))) = (bed, self.plate_of(copy), self.find(copy))
        else {
            return false;
        };
        (self.objects[object].copies[at].reach).is_some_and(|reach| bed.clear_of(&reach))
    }

    /// The objects with a copy to be printed on plate `plate`, by its
    /// number, that stands wholly off it ([`Model::stands_off`]), each
    /// named once.
    pub fn strays(&self, bed: Option<&Bed>, plate: u32) -> Vec<&str> {
        let on = (self.plates.iter())
            .find(|held| held.id == plate)
            .map_or(&[][..], |held| &held.order);
        (self.objects.iter())
            .filter(|object| {
                (object.copies.iter()).any(|copy| {
                    copy.printable && on.contains(&copy.id) && self.stands_off(bed, copy.id)
                })
            })
            .map(|object| object.name.as_str())
            .collect()
    }

    /// Whether a copy reaches over the edge of the plate it is on: such a
    /// plate cannot be printed until the copy is moved wholly on or off it.
    pub fn overhangs(&self, bed: Option<&Bed>, copy: u64) -> bool {
        let (Some(bed), Some(_), Some((object, at))) = (bed, self.plate_of(copy), self.find(copy))
        else {
            return false;
        };
        let object = &self.objects[object];
        let held = &object.copies[at];
        (held.reach).is_some_and(|reach| {
            !bed.clear_of(&reach) && over_the_side(&object.shape, &held.local, &reach, bed)
        })
    }

    /// Whether a copy on a plate reaches over the edge of a bed that is no
    /// box, inside the box round that bed: a corner beside a round one,
    /// where the nozzle does not get to (BuildVolume.cpp `object_state`).
    /// The reference leaves out of the print what stands wholly in such a
    /// corner; here the plate is not sliced until it is moved.
    pub fn over_the_curve(&self, bed: Option<&Bed>, edge: &BedEdge, copy: u64) -> bool {
        let (Some(_), Some((object, at))) = (self.plate_of(copy), self.find(copy)) else {
            return false;
        };
        let object = &self.objects[object];
        let held = &object.copies[at];
        (held.reach).is_some_and(|reach| {
            !self.stands_off(bed, copy) && over_the_round(&object.shape, &held.local, &reach, edge)
        })
    }

    /// Whether a copy that stands on a plate rises over what the printer
    /// prints to, in mm; not where the printer does not say.
    pub fn rises_over(&self, height: Option<f64>, copy: u64) -> bool {
        let (Some(_), Some((object, at))) = (self.plate_of(copy), self.find(copy)) else {
            return false;
        };
        (self.objects[object].copies[at].reach).is_some_and(|reach| too_high(&reach, height))
    }

    /// How a copy would stand were it at `to` in the scene, where it is
    /// dragged to: by the rules it is held to once it is let go
    /// ([`Model::overhangs`], [`Model::over_the_curve`],
    /// [`Model::rises_over`]). None for one there is not, or without
    /// anything printed.
    pub fn stands_at(
        &self,
        bed: &Bed,
        edge: Option<&BedEdge>,
        height: Option<f64>,
        copy: u64,
        to: &Transform,
    ) -> Option<Stands> {
        let (object, _) = self.find(copy)?;
        let shape = &self.objects[object].shape;
        let count = self.plates.len();
        let scene = shape.reach(to)?;
        // The plate it is on while it still touches that one, then the
        // first one it does touch, as when it is let go.
        let own = self.plate_of(copy).map(Some);
        let plates = own.into_iter().chain((0..count).map(Some));
        // A bare model has no plates and stands on the one bed there is.
        for plate in plates.chain((count == 0).then_some(None)) {
            let (x, y) = self.standing(Some(bed), plate);
            let back = |[a, b, c]: [f64; 3]| [a - x, b - y, c];
            let reach = scene.map(back);
            if bed.clear_of(&reach) {
                continue;
            }
            let local = to.then(&Transform::translation([-x, -y, 0.0]));
            let how = if over_the_side(shape, &local, &reach, bed)
                || edge.is_some_and(|edge| over_the_round(shape, &local, &reach, edge))
            {
                Standing::OverTheEdge
            } else if too_high(&reach, height) {
                Standing::TooHigh
            } else {
                Standing::On
            };
            return Some(Stands {
                plate: plate.map(|plate| self.plates[plate].id),
                how,
            });
        }
        Some(Stands {
            plate: None,
            how: Standing::Off,
        })
    }

    /// Puts what the file has on no plate, or on one it stands wholly
    /// beside, on the plate it does stand on, as the reference's window
    /// does with a project it opens (PartPlate.cpp `reload_all_objects`).
    /// What stands on none is left as the file has it.
    fn join_plates(&mut self, bed: Option<&Bed>) {
        let Some(bed) = bed else { return };
        let count = self.plates.len();
        for (copy, scene, reach) in self.strays_in_scene(bed, true) {
            if (0..count).any(|plate| overlaps(&reach, bed.at(bed.origin(plate, count)))) {
                self.stand_just_there(Some(bed), copy, scene);
            }
        }
    }

    /// Takes the copies that stand wholly beside the bed of the plate they
    /// are on off that plate, each left where it stands: on another plate
    /// it reaches, or on none (PartPlate.cpp `notify_instance_update`).
    pub fn take_off_strays(&mut self, bed: Option<&Bed>) {
        let Some(bed) = bed else { return };
        for (copy, scene, _) in self.strays_in_scene(bed, false) {
            self.stand_just_there(Some(bed), copy, scene);
        }
    }

    /// The copies that stand wholly beside the bed of the plate they are
    /// on, and those on no plate where `loose`: where each stands in the
    /// scene and how far it reaches there.
    fn strays_in_scene(&self, bed: &Bed, loose: bool) -> Vec<(u64, Transform, Reach)> {
        (self.objects.iter())
            .flat_map(|object| &object.copies)
            .map(ModelCopy::id)
            .filter(|copy| match self.plate_of(*copy) {
                Some(_) => self.stands_off(Some(bed), *copy),
                None => loose,
            })
            .filter_map(|copy| {
                let (scene, reach) = self.in_scene(Some(bed), copy)?;
                Some((copy, scene, reach?))
            })
            .collect()
    }

    /// Makes of a model as it was read one that can be edited: a bare
    /// model is put where slicing would put it, in the middle of the bed
    /// and standing on it, and a model without plates is given one that
    /// holds all of it. Every edit starts with this.
    pub(crate) fn settle(&mut self, bed: Option<&Bed>) {
        if self.bare {
            self.bare = false;
            let at = (0, 0);
            let reach = self.objects[0].shape.reach(&Transform::IDENTITY);
            let offset = match (reach, bed) {
                (Some([low, high]), Some(bed)) => [
                    (bed.min[0] + bed.max[0]) / 2.0 - (low[0] + high[0]) / 2.0,
                    (bed.min[1] + bed.max[1]) / 2.0 - (low[1] + high[1]) / 2.0,
                    -low[2],
                ],
                (Some([low, _]), None) => [0.0, 0.0, -low[2]],
                _ => [0.0; 3],
            };
            self.stand(at, None, Transform::translation(offset));
        }
        self.placed = true;
        if self.plates.is_empty() {
            self.plates.push(ModelPlate {
                key: self.loose_key,
                id: 1,
                name: String::new(),
                first_layer_sequence: Vec::new(),
                origin: Some((0.0, 0.0)),
                kept: None,
                read: None,
                custom_gcode: self.loose_custom_gcode.take(),
                order: self
                    .objects
                    .iter()
                    .flat_map(|object| object.copies.iter().map(|copy| copy.id))
                    .collect(),
            });
        }
    }

    /// Stands a copy at `scene`, which takes its object's coordinates to
    /// the scene's, and settles which plate it is then on, as the
    /// reference does when an instance has moved (PartPlate.cpp
    /// `notify_instance_update`): it stays on its plate while it reaches
    /// over any of it, else it goes to the first plate it reaches over,
    /// else to none.
    ///
    /// It is then stood on the bed, as the reference stands what was
    /// turned or sized (GLCanvas3D.cpp `do_rotate`, `do_scale`): a copy
    /// that stood on the bed before stands on it after, and one left in
    /// the air is brought down. Only a copy that reached under the bed
    /// before and still does is left sunk, as it was read, and one whose
    /// object has "Auto-Drop" off stays at the height it is given.
    fn stand_in_scene(&mut self, bed: Option<&Bed>, copy: u64, scene: Transform) {
        let Some(at) = self.find(copy) else { return };
        let stood = self.objects[at.0].copies[at.1]
            .reach
            .is_none_or(|[low, _]| low[2] >= SINKING);
        let mut scene = scene;
        if let Some([low, _]) = self.objects[at.0].shape.reach(&scene)
            && self.objects[at.0].auto_drop()
            && (stood || low[2] > SINKING)
            && low[2] != 0.0
        {
            scene = scene.then(&Transform::translation([0.0, 0.0, -low[2]]));
        }
        self.stand_just_there(bed, copy, scene);
    }

    /// Stands a copy where a transform puts it in the scene, over the bed
    /// or into it too, on the plate it reaches.
    fn stand_just_there(&mut self, bed: Option<&Bed>, copy: u64, scene: Transform) {
        let Some(at) = self.find(copy) else { return };
        let reach = self.objects[at.0].shape.reach(&scene);
        let was = self.plate_of(copy);
        let count = self.plates.len();
        let on = |plate: usize| match (bed, &reach) {
            (Some(bed), Some(reach)) => overlaps(reach, bed.at(bed.origin(plate, count))),
            // With no bed to measure by, or nothing to measure, a copy
            // stays where it is.
            _ => Some(plate) == was,
        };
        let plate = was
            .filter(|plate| on(*plate))
            .or_else(|| (0..count).find(|plate| on(*plate)));
        let (x, y) = self.standing(bed, plate);
        if plate != was {
            self.assign(copy, plate);
        }
        self.stand(
            at,
            plate,
            scene.then(&Transform::translation([-x, -y, 0.0])),
        );
    }

    /// Stands each copy named where its transform puts it in the scene. One
    /// that is only moved can be sunk into the bed ([`Model::sunk`]).
    pub fn set_transforms(
        &mut self,
        bed: Option<&Bed>,
        to: &[(u64, Transform)],
    ) -> Result<(), Failure> {
        for (copy, transform) in to {
            self.copy_at(*copy)?;
            let sound = transform
                .rows
                .iter()
                .flatten()
                .all(|value| value.is_finite())
                && transform.determinant().abs() > 1e-12;
            if !sound {
                return Err(refused("that would squash the object to nothing"));
            }
        }
        self.settle(bed);
        for (copy, transform) in to {
            self.stand_moved(bed, *copy, *transform);
        }
        Ok(())
    }

    /// Takes copies away. An object whose last copy goes, goes with it.
    pub fn remove(&mut self, bed: Option<&Bed>, copies: &[u64]) -> Result<(), Failure> {
        for copy in copies {
            self.copy_at(*copy)?;
        }
        self.settle(bed);
        for plate in &mut self.plates {
            plate.order.retain(|copy| !copies.contains(copy));
        }
        for object in &mut self.objects {
            object.copies.retain(|copy| !copies.contains(&copy.id));
        }
        let gone = self
            .objects
            .iter()
            .filter(|object| object.copies.is_empty());
        let cuts: Vec<u64> = gone.filter_map(ModelObject::cut).collect();
        self.objects.retain(|object| !object.copies.is_empty());
        self.forget_cuts(&cuts);
        Ok(())
    }

    /// What is left of these cuts is no longer a cut's result, as a piece
    /// of it is gone or changed (GUI_ObjectList.cpp
    /// `invalidate_cut_info_for_object`).
    fn forget_cuts(&mut self, cuts: &[u64]) {
        for object in &mut self.objects {
            if object.cut().is_some_and(|cut| cuts.contains(&cut))
                && let Some(kept) = &object.kept
            {
                object.kept = Some(Arc::new(kept.with_cut_id(None)));
            }
        }
    }

    /// Gives an object another name.
    pub fn rename(&mut self, bed: Option<&Bed>, object: u64, name: &str) -> Result<(), Failure> {
        let at = self.object_at(object)?;
        let name = name.trim();
        if name.is_empty() {
            return Err(refused("The name cannot be empty."));
        }
        self.settle(bed);
        self.objects[at].name = name.to_owned();
        Ok(())
    }

    /// Says whether copies are to be printed.
    pub fn set_printable(
        &mut self,
        bed: Option<&Bed>,
        copies: &[u64],
        printable: bool,
    ) -> Result<(), Failure> {
        let found = copies
            .iter()
            .map(|copy| self.copy_at(*copy))
            .collect::<Result<Vec<_>, _>>()?;
        self.settle(bed);
        for (object, copy) in found {
            self.objects[object].copies[copy].printable = printable;
        }
        Ok(())
    }

    /// Sets the filament an object prints in, counting from 1: every
    /// part of it takes it, as the reference clears the parts' own choice
    /// when the object's is set (GUI_ObjectList.cpp, `set_extruder` on an
    /// object). What is painted on it stays.
    pub fn set_filament(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
        filament: usize,
    ) -> Result<(), Failure> {
        let at = self.object_at(object)?;
        if filament == 0 {
            return Err(refused("filaments are counted from 1"));
        }
        self.settle(bed);
        let shape = self.objects[at].shape.clone();
        let mut parts = shape.parts.clone();
        for part in &mut parts {
            part.own_filament = None;
            part.filament = filament;
        }
        self.objects[at].filament = Some(filament);
        self.objects[at].shape = Shape::keeping(parts, shape.ids.clone());
        Ok(())
    }

    /// Sets the filament several objects print in, counting from 1, or with
    /// none leaves them the first ("keyboard 1-9: set filament for
    /// object/part", GUI_ObjectList.cpp `set_extruder_for_selected_items`):
    /// their printed parts take it, and a modifier keeps its own.
    pub fn set_filaments(
        &mut self,
        bed: Option<&Bed>,
        objects: &[u64],
        filament: Option<usize>,
    ) -> Result<(), Failure> {
        let found = (objects.iter())
            .map(|object| self.object_at(*object))
            .collect::<Result<Vec<_>, _>>()?;
        if filament == Some(0) {
            return Err(refused("filaments are counted from 1"));
        }
        self.settle(bed);
        for at in found {
            self.objects[at].filament = filament;
            let default = self.objects[at].default_filament();
            let shape = self.objects[at].shape.clone();
            let mut parts = shape.parts.clone();
            for part in &mut parts {
                if part.kind == PartKind::Normal {
                    part.own_filament = None;
                }
                part.filament = part.own_filament.unwrap_or(default);
            }
            self.objects[at].shape = Shape::keeping(parts, shape.ids.clone());
        }
        Ok(())
    }

    /// The faces a copy can be laid on, largest first, as the reference's
    /// "Lay on face" offers them for its turn and size (LayOnFace.cpp
    /// `lay_on_face_planes` with the gizmo's filter).
    pub fn faces(&self, copy: u64) -> Result<Vec<Face>, Failure> {
        let (object, at) = self.copy_at(copy)?;
        let shape = &self.objects[object].shape;
        let mut linear = self.objects[object].copies[at].local;
        linear.rows[3] = [0.0; 3];
        let size = shape.reach(&linear).map_or(0.0, |[low, high]| {
            (0..3)
                .map(|axis| (high[axis] - low[axis]).powi(2))
                .sum::<f64>()
                .sqrt()
        });
        let Some(hull) = shape.hull() else {
            return Ok(Vec::new());
        };
        Ok(lay_on_face::faces(
            hull,
            &lay_on_face::linear_of(&linear),
            &Filter::for_gizmo(size),
            size,
        ))
    }

    /// Lays a copy on the face whose outward `normal` (in the object's own
    /// coordinates) is given: turned so that face points straight down
    /// (Selection.cpp `flattening_rotate`), then stood on the bed, whether
    /// it was sunk into it or its object has "Auto-Drop" off (GLCanvas3D.cpp
    /// `do_rotate`, for "Gizmo-Place on Face").
    ///
    /// The turn is about the middle of the box round the copy. The
    /// reference turns an instance about its own origin, which it keeps in
    /// the middle of the object's geometry; a model read here is not moved
    /// to stand about its origin, so its origin may be anywhere.
    pub fn lay_on_face(
        &mut self,
        bed: Option<&Bed>,
        copy: u64,
        normal: [f64; 3],
    ) -> Result<(), Failure> {
        self.copy_at(copy)?;
        if !normal.iter().all(|value| value.is_finite()) || normal == [0.0; 3] {
            return Err(refused("that is no direction to lay the object on"));
        }
        self.settle(bed);
        let (scene, reach) = self
            .in_scene(bed, copy)
            .ok_or_else(|| refused(format!("there is no copy {copy}")))?;
        let turn = lay_on_face::turn_down(&lay_on_face::linear_of(&scene), normal)
            .ok_or_else(|| refused("that would squash the object to nothing"))?;
        let middle = reach.map_or([0.0; 3], |[low, high]| {
            std::array::from_fn(|axis| (low[axis] + high[axis]) / 2.0)
        });
        let turned = scene
            .then(&Transform::translation(middle.map(|value| -value)))
            .then(&lay_on_face::transform_of(&turn))
            .then(&Transform::translation(middle));
        let up = (self.find(copy))
            .and_then(|(object, _)| self.objects[object].shape.reach(&turned))
            .map_or(0.0, |[low, _]| -low[2]);
        let turned = turned.then(&Transform::translation([0.0, 0.0, up]));
        self.stand_just_there(bed, copy, turned);
        Ok(())
    }

    /// Mirrors copies along an axis of the scene (0 for X, 1 for Y, 2 for
    /// Z), about the middle of the box round them all, and stands them on
    /// the bed again (Selection.cpp `mirror`, GLCanvas3D.cpp `do_mirror`).
    ///
    /// The mirror is kept as the reference keeps it: in the copy's
    /// transform, which then turns the object's coordinates inside out.
    /// The mesh is left as it is; whatever places it by such a transform
    /// winds its triangles the other way round so that it stays a solid
    /// (`Mesh::append`), which is how a mirrored copy is sliced.
    pub fn mirror(
        &mut self,
        bed: Option<&Bed>,
        copies: &[u64],
        axis: usize,
    ) -> Result<(), Failure> {
        if axis > 2 {
            return Err(refused("an axis is X, Y or Z"));
        }
        for copy in copies {
            self.copy_at(*copy)?;
        }
        if copies.is_empty() {
            return Err(refused("nothing to mirror"));
        }
        self.settle(bed);
        let placed: Vec<(u64, Transform, Option<Reach>)> = copies
            .iter()
            .filter_map(|copy| {
                let (transform, reach) = self.in_scene(bed, *copy)?;
                Some((*copy, transform, reach))
            })
            .collect();
        let mut low = [f64::INFINITY; 3];
        let mut high = [f64::NEG_INFINITY; 3];
        for [from, to] in placed.iter().filter_map(|(_, _, reach)| *reach) {
            for at in 0..3 {
                low[at] = low[at].min(from[at]);
                high[at] = high[at].max(to[at]);
            }
        }
        let middle: [f64; 3] = if low[0].is_finite() {
            std::array::from_fn(|at| (low[at] + high[at]) / 2.0)
        } else {
            [0.0; 3]
        };
        let mut flip = Transform::IDENTITY;
        flip.rows[axis][axis] = -1.0;
        let about = Transform::translation(middle.map(|value| -value))
            .then(&flip)
            .then(&Transform::translation(middle));
        for (copy, scene, _) in placed {
            self.stand_in_scene(bed, copy, scene.then(&about));
        }
        Ok(())
    }

    /// The name an object goes by: its own, else its file's (an STL's
    /// object has none of its own, and the reference names it after the
    /// file).
    pub fn name_of(&self, at: usize) -> String {
        let own = &self.objects[at].name;
        if !own.is_empty() {
            return own.clone();
        }
        self.path
            .as_deref()
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Object".into())
    }

    /// Splits an object into objects (the reference's "Split to objects":
    /// Plater.cpp `split_object`, Model.cpp `ModelObject::split`). An
    /// object of one part becomes an object for each piece of its mesh
    /// (each a shell sharing no edge with the others, with at least three
    /// triangles), named after the object with `_1`, `_2`, …; an object of
    /// several parts becomes an object for each printed part, named after
    /// the part, its other parts (modifiers, negative parts) being left
    /// out as the reference leaves them out. Each new object has a copy
    /// wherever the object had one, on the same plates, and stands where
    /// its piece stood, brought down onto the bed when it was left in the
    /// air (the reference's `ensure_on_bed` as it loads them). Answers the
    /// new copies and whether parts were left out.
    pub fn split_to_objects(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
    ) -> Result<(Vec<u64>, bool), Failure> {
        let at = self.object_at(object)?;
        let held = self.objects[at].clone();
        let parts = &held.shape.parts;
        let base = self.name_of(at);
        let own_name = |part: &Part| {
            part.name
                .clone()
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| base.clone())
        };
        let mixed = self.mixed();
        let mut made: Vec<(String, Part)> = Vec::new();
        if parts.len() == 1 {
            let part = &parts[0];
            if part.kind == PartKind::Normal {
                let pieces: Vec<edge_mesh::Mesh> = edge_mesh::split::split(&part.mesh)
                    .into_iter()
                    .filter(|piece| piece.triangles.len() >= 3)
                    .collect();
                let count = pieces.len();
                for (number, piece) in pieces.into_iter().enumerate() {
                    let name = if count == 1 {
                        own_name(part)
                    } else {
                        format!("{base}_{}", number + 1)
                    };
                    // A piece is not what the file has, to be read again
                    // from it. What is painted on it goes with it.
                    let kept = part.kept.clone().map(|kept| match count {
                        1 => kept,
                        _ => Arc::new((*kept).clone().with_source(None)),
                    });
                    let piece = Part {
                        mesh: Arc::new(piece),
                        paint: None,
                        seam: None,
                        kept: kept.map(|kept| Arc::new(kept.with_new_mesh(kept.mesh_stat()))),
                        ..part.clone()
                    };
                    let whole = MadeOf::whole(part, Transform::IDENTITY);
                    made.push((name, repainted(&[whole], piece, EXACT, &mixed)));
                }
            }
        } else {
            for part in parts.iter().filter(|part| part.kind == PartKind::Normal) {
                if part.mesh.triangles.len() >= 3 {
                    made.push((own_name(part), part.clone()));
                }
            }
        }
        if made.len() < 2 {
            return Err(refused("The selected object couldn't be split."));
        }
        let dropped = parts.iter().any(|part| part.kind != PartKind::Normal);
        self.settle(bed);
        let held = self.objects.remove(at);
        let mut objects: Vec<ModelObject> = Vec::new();
        // For each copy of the old object, the copies made in its place.
        let mut instead: Vec<(u64, Vec<u64>)> = held
            .copies
            .iter()
            .map(|copy| (copy.id, Vec::new()))
            .collect();
        for (name, part) in made {
            let shape = Shape::new(vec![part]);
            let copies = held
                .copies
                .iter()
                .zip(&mut instead)
                .map(|(copy, (_, made))| {
                    let id = fresh();
                    made.push(id);
                    ModelCopy {
                        id,
                        reach: shape.reach(&copy.local),
                        ..copy.clone()
                    }
                })
                .collect();
            objects.push(ModelObject {
                id: fresh(),
                name,
                filament: held.filament,
                shape,
                copies,
                // What the file held of the object goes with each piece,
                // as it goes with a clone: the reference gives each new
                // object the old one's settings (`ModelObject::split`), and
                // not the picture it was made from.
                kept: (held.kept.as_ref()).map(|kept| match kept.image_recipe() {
                    Some(_) => Arc::new(kept.with_image_recipe(None)),
                    None => kept.clone(),
                }),
            });
        }
        let count = objects.len();
        self.objects.splice(at..at, objects);
        for plate in &mut self.plates {
            plate.order = plate
                .order
                .iter()
                .flat_map(|copy| match instead.iter().find(|(was, _)| was == copy) {
                    Some((_, made)) => made.clone(),
                    None => vec![*copy],
                })
                .collect();
        }
        // Each piece on the bed: stood again where it is.
        let new: Vec<u64> = self.objects[at..at + count]
            .iter()
            .flat_map(|object| object.copies.iter().map(|copy| copy.id))
            .collect();
        for copy in &new {
            if let Some((scene, _)) = self.in_scene(bed, *copy) {
                self.stand_in_scene(bed, *copy, scene);
            }
        }
        Ok((new, dropped))
    }

    /// Splits an object of one part into parts, one for each piece of its
    /// mesh (the reference's "Split to parts" on an object:
    /// GUI_ObjectList.cpp `ObjectList::split`): [`Model::split_part`] on
    /// its one part. The object stays where it stands.
    pub fn split_to_parts(&mut self, bed: Option<&Bed>, object: u64) -> Result<(), Failure> {
        let at = self.object_at(object)?;
        let shape = self.objects[at].shape.clone();
        if !shape.splits_to_parts() {
            return Err(refused(
                "The target object contains only one part and can not be split.",
            ));
        }
        self.split_part(bed, object, shape.ids[0])
    }

    // ---- paint ----

    /// Paints an object's parts (the painting gizmos: GLGizmoPainterBase.cpp
    /// `update_model_object`, `ModelVolume` `supported_facets`,
    /// `seam_facets`, `mmu_segmentation_facets`, `fuzzy_skin_facets`):
    /// each part named takes `kind` as its codes say, by the triangle's
    /// place in its mesh (`edge_mesh::selector::Selector::serialize`). Its
    /// slices go, its copies stay where they stand. False when nothing
    /// changed.
    pub fn set_paint(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
        kind: PaintKind,
        parts: &[(u64, Vec<(u32, String)>)],
    ) -> Result<bool, Failure> {
        let parts: Vec<_> = (parts.iter())
            .map(|(id, codes)| (*id, codes.as_slice(), None))
            .collect();
        self.paint_parts(bed, object, kind, &parts)
    }

    /// Paints an object's parts with what the Airbrush made of a field, and
    /// keeps that field with each (none takes it away)
    /// (GLGizmoMmuSegmentationAirbrush.cpp `airbrush_commit_bake`,
    /// `airbrush_clear_fields`). False when nothing changed.
    pub fn set_airbrush(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
        parts: &[Sprayed],
    ) -> Result<bool, Failure> {
        let parts: Vec<_> = (parts.iter())
            .map(|part| (part.part, part.codes.as_slice(), Some(part.field.clone())))
            .collect();
        self.paint_parts(bed, object, PaintKind::Color, &parts)
    }

    fn paint_parts(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
        kind: PaintKind,
        parts: &[PaintedPart<'_>],
    ) -> Result<bool, Failure> {
        let at = self.object_at(object)?;
        let shape = self.objects[at].shape.clone();
        let mut list = shape.parts.clone();
        let mut changed = false;
        for (id, codes, field) in parts {
            let index = self.part_at(at, *id)?;
            if list[index].kind != PartKind::Normal {
                return Err(refused("only a part that is printed is painted"));
            }
            if list[index].paint_codes(kind) != *codes {
                list[index] = list[index].with_paint(kind, codes);
                changed = true;
            }
            if let Some(field) = field
                && list[index].airbrush() != field.as_ref()
            {
                list[index] = list[index].with_airbrush(field.clone());
                changed = true;
            }
        }
        if !changed {
            return Ok(false);
        }
        // A bare model painted has its place on the bed from now on, as it
        // has after any other edit.
        self.settle(bed);
        let mut next = Shape::keeping(list, shape.ids.clone());
        if kind != PaintKind::Color {
            // Only colours are drawn with the object.
            Arc::get_mut(&mut next).expect("just made").look = shape.look.clone();
        }
        self.objects[at].shape = next;
        Ok(true)
    }

    // ---- parts ----

    fn part_at(&self, at: usize, part: u64) -> Result<usize, Failure> {
        self.objects[at]
            .shape
            .ids
            .iter()
            .position(|id| *id == part)
            .ok_or_else(|| refused(format!("there is no part {part}")))
    }

    fn parts_at(&self, at: usize, parts: &[u64]) -> Result<Vec<usize>, Failure> {
        if parts.is_empty() {
            return Err(refused("no part was named"));
        }
        let mut found = parts
            .iter()
            .map(|part| self.part_at(at, *part))
            .collect::<Result<Vec<_>, _>>()?;
        found.sort_unstable();
        found.dedup();
        Ok(found)
    }

    /// Gives an object other parts, each with its number, then stands
    /// every copy of it on the bed again and settles which plate it is
    /// on: what the reference does after a part has changed
    /// (Plater.cpp `changed_object`, `ModelObject::ensure_on_bed`;
    /// GLCanvas3D.cpp `do_move`, which brings a flying instance down and
    /// notifies the plates of every instance of an object whose part
    /// moved). A copy that was sunk stays sunk; one that stood stands.
    fn reshape(&mut self, bed: Option<&Bed>, at: usize, parts: Vec<Part>, ids: Vec<u64>) {
        self.reshape_as(bed, at, parts, ids, false);
    }

    /// [`Model::reshape`]; with `moved` the parts were only moved, and what
    /// reaches under the bed then is left there.
    fn reshape_as(
        &mut self,
        bed: Option<&Bed>,
        at: usize,
        parts: Vec<Part>,
        ids: Vec<u64>,
        moved: bool,
    ) {
        self.objects[at].shape = Shape::keeping(parts, ids);
        let copies: Vec<u64> = self.objects[at].copies.iter().map(|copy| copy.id).collect();
        for copy in copies {
            match self.in_scene(bed, copy) {
                Some((scene, _)) if moved => self.stand_sunk(bed, copy, scene),
                Some((scene, _)) => self.stand_in_scene(bed, copy, scene),
                None => {}
            }
        }
    }

    /// Sets the filament parts print in (GUI_ObjectList.cpp `set_extruder`
    /// on a part): a filament of their own, counting from 1, or none, to
    /// follow their object ("default"). For a part or a modifier, the
    /// kinds the reference gives a filament to ("Change Filament",
    /// GUI_Factories.cpp `append_menu_item_change_filament`). The only part
    /// of an object gives it to the object, which stands for it in the
    /// object list (`crate::sole_part`).
    pub fn set_part_filament(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
        parts: &[u64],
        filament: Option<usize>,
    ) -> Result<(), Failure> {
        let at = self.object_at(object)?;
        let found = self.parts_at(at, parts)?;
        if filament == Some(0) {
            return Err(refused("filaments are counted from 1"));
        }
        let shape = self.objects[at].shape.clone();
        if found.iter().any(|index| {
            !matches!(
                shape.parts[*index].kind,
                PartKind::Normal | PartKind::Modifier
            )
        }) {
            return Err(refused(
                "only a part or a modifier has a filament of its own",
            ));
        }
        self.settle(bed);
        let mut list = shape.parts.clone();
        if let [part] = list.as_mut_slice()
            && part.kind == PartKind::Normal
        {
            self.objects[at].filament = filament.or(self.objects[at].filament);
            part.own_filament = None;
            part.filament = self.objects[at].default_filament();
        } else {
            let default = self.objects[at].default_filament();
            for index in found {
                list[index].own_filament = filament;
                list[index].filament = filament.unwrap_or(default);
            }
        }
        self.objects[at].shape = Shape::keeping(list, shape.ids.clone());
        Ok(())
    }

    /// Gives a part another name (GUI_ObjectList.cpp `update_name_in_model`).
    pub fn rename_part(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
        part: u64,
        name: &str,
    ) -> Result<(), Failure> {
        let at = self.object_at(object)?;
        let index = self.part_at(at, part)?;
        let name = name.trim();
        if name.is_empty() {
            return Err(refused("The name cannot be empty."));
        }
        self.settle(bed);
        let shape = self.objects[at].shape.clone();
        let mut list = shape.parts.clone();
        list[index].name = Some(name.to_owned());
        self.objects[at].shape = Shape::keeping(list, shape.ids.clone());
        Ok(())
    }

    /// Takes parts out of an object (GUI_ObjectList.cpp
    /// `del_subobject_from_object`). The last of its printed parts cannot
    /// go: "Deleting the last solid part is not allowed." When one part
    /// is left, its own filament becomes the object's, as the reference
    /// gives the last part's settings to the object.
    pub fn remove_parts(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
        parts: &[u64],
    ) -> Result<(), Failure> {
        let at = self.object_at(object)?;
        let found = self.parts_at(at, parts)?;
        let shape = self.objects[at].shape.clone();
        let solid_left = shape
            .parts
            .iter()
            .enumerate()
            .any(|(index, part)| part.kind == PartKind::Normal && !found.contains(&index));
        if !solid_left {
            return Err(refused("Deleting the last solid part is not allowed."));
        }
        self.settle(bed);
        let (mut list, ids): (Vec<Part>, Vec<u64>) = shape
            .parts
            .iter()
            .cloned()
            .zip(shape.ids.iter().copied())
            .enumerate()
            .filter(|(index, _)| !found.contains(index))
            .map(|(_, held)| held)
            .unzip();
        self.last_part_to_object(at, &mut list);
        self.reshape(bed, at, list, ids);
        // The other pieces of its cut no longer fit it.
        let cut: Vec<u64> = self.objects[at].cut().into_iter().collect();
        self.forget_cuts(&cut);
        Ok(())
    }

    /// When one part is all an object is left with, its own filament and
    /// settings become the object's.
    fn last_part_to_object(&mut self, at: usize, list: &mut [Part]) {
        if let [last] = list {
            if let Some(own) = last.own_filament.take() {
                self.objects[at].filament = Some(own);
            }
            // The rest of its own settings go to the object as well, as
            // the reference applies the last part's config to its object
            // and clears the part's.
            if let (Some(part), Some(object)) = (&last.kept, &self.objects[at].kept)
                && !part.settings().is_empty()
            {
                self.objects[at].kept = Some(Arc::new(object.with_settings_of(part)));
                last.kept = Some(Arc::new(part.without_settings()));
            }
        }
    }

    /// Sets where parts stand within their object: each part's transform,
    /// which takes its mesh to the object's coordinates. Every copy of the
    /// object has its parts alike, as the reference's instances share
    /// their volumes; each is then stood on the bed again, but that parts
    /// only moved may sink the object into the bed, as a move of all of it
    /// may.
    pub fn set_part_transforms(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
        to: &[(u64, Transform)],
    ) -> Result<(), Failure> {
        let at = self.object_at(object)?;
        if to.is_empty() {
            return Err(refused("no part was named"));
        }
        let mut places = Vec::new();
        for (part, transform) in to {
            places.push((self.part_at(at, *part)?, *transform));
            let sound = transform
                .rows
                .iter()
                .flatten()
                .all(|value| value.is_finite())
                && transform.determinant().abs() > 1e-12;
            if !sound {
                return Err(refused("that would squash the part to nothing"));
            }
        }
        self.settle(bed);
        let shape = self.objects[at].shape.clone();
        let mut list = shape.parts.clone();
        let moved = (places.iter())
            .all(|(index, transform)| sunk::only_moves(&list[*index].transform, transform));
        for (index, transform) in places {
            list[index].transform = transform;
        }
        self.reshape_as(bed, at, list, shape.ids.clone(), moved);
        Ok(())
    }

    /// Mirrors parts of an object along an axis of the scene (0 for X, 1
    /// for Y, 2 for Z), as they stand in one copy of it, about the middle
    /// of the box round them there (Selection.cpp `mirror` in its volume
    /// mode). The mirror is kept in each part's transform, so every copy's
    /// parts are mirrored alike.
    pub fn mirror_parts(
        &mut self,
        bed: Option<&Bed>,
        copy: u64,
        parts: &[u64],
        axis: usize,
    ) -> Result<(), Failure> {
        if axis > 2 {
            return Err(refused("an axis is X, Y or Z"));
        }
        let (at, _) = self.copy_at(copy)?;
        let found = self.parts_at(at, parts)?;
        self.settle(bed);
        let (scene, _) = self
            .in_scene(bed, copy)
            .ok_or_else(|| refused(format!("there is no copy {copy}")))?;
        let back = scene
            .inverse()
            .ok_or_else(|| refused("the object is squashed flat"))?;
        let shape = self.objects[at].shape.clone();
        let mut low = [f64::INFINITY; 3];
        let mut high = [f64::NEG_INFINITY; 3];
        for index in &found {
            let part = &shape.parts[*index];
            let placed = part.transform.then(&scene);
            for vertex in &part.mesh.vertices {
                let point = placed.apply(vertex.map(f64::from));
                for axis in 0..3 {
                    low[axis] = low[axis].min(point[axis]);
                    high[axis] = high[axis].max(point[axis]);
                }
            }
        }
        let middle: [f64; 3] = if low[0].is_finite() {
            std::array::from_fn(|at| (low[at] + high[at]) / 2.0)
        } else {
            [0.0; 3]
        };
        let mut flip = Transform::IDENTITY;
        flip.rows[axis][axis] = -1.0;
        let about = Transform::translation(middle.map(|value| -value))
            .then(&flip)
            .then(&Transform::translation(middle));
        let to: Vec<(u64, Transform)> = found
            .iter()
            .map(|index| {
                let part = &shape.parts[*index];
                (
                    shape.ids[*index],
                    part.transform.then(&scene).then(&about).then(&back),
                )
            })
            .collect();
        let object = self.objects[at].id;
        self.set_part_transforms(bed, object, &to)
    }

    /// Splits a part into parts, one for each piece of its mesh, in its
    /// place among the object's parts (the reference's "Split" of a part:
    /// GUI_ObjectList.cpp `ObjectList::split`, Model.cpp
    /// `ModelVolume::split`): each of its kind, named after it with `_1`,
    /// `_2`, …, given the filament it printed in as its own (Model.cpp,
    /// "always set the extruder id the same as original"), painted and
    /// sprayed as it was there; a piece that encloses nothing (whose convex hull is
    /// flat) is dropped. Its pieces keep its transform, so they stay
    /// where they were.
    pub fn split_part(&mut self, bed: Option<&Bed>, object: u64, part: u64) -> Result<(), Failure> {
        let at = self.object_at(object)?;
        let index = self.part_at(at, part)?;
        let shape = self.objects[at].shape.clone();
        if !shape.part_splits(index) {
            return Err(refused(
                "The target object contains only one part and can not be split.",
            ));
        }
        let held = &shape.parts[index];
        let name = held
            .name
            .clone()
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| self.name_of(at));
        let mixed = self.mixed();
        let pieces: Vec<Part> = edge_mesh::split::split(&held.mesh)
            .into_iter()
            .filter(|piece| !piece.triangles.is_empty())
            .enumerate()
            .filter(|(_, piece)| {
                let points: Vec<[f64; 3]> =
                    piece.vertices.iter().map(|v| v.map(f64::from)).collect();
                edge_mesh::hull::convex_hull(&points).is_some()
            })
            .map(|(number, piece)| Part {
                name: Some(format!("{name}_{}", number + 1)),
                mesh: Arc::new(piece),
                paint: None,
                seam: None,
                own_filament: Some(held.filament),
                // Its kind and settings go with each piece, not what the
                // part's triangles carried or where it came from.
                kept: held.kept.as_deref().map(|kept| Arc::new(kept.piece())),
                // A piece of a text is no text (`text_configuration` reset).
                text: None,
                svg: None,
                decoration: false,
                ..held.clone()
            })
            .map(|piece| {
                let whole = MadeOf::whole(held, Transform::IDENTITY);
                repainted(&[whole], piece, EXACT, &mixed)
            })
            .collect();
        if pieces.is_empty() {
            return Err(refused(
                "The target object contains only one part and can not be split.",
            ));
        }
        self.settle(bed);
        let mut list = shape.parts.clone();
        let mut ids = shape.ids.clone();
        let count = pieces.len();
        list.splice(index..=index, pieces);
        ids.splice(index..=index, (0..count).map(|_| fresh()));
        self.reshape(bed, at, list, ids);
        Ok(())
    }

    /// Makes parts another kind (GUI_ObjectList.cpp `change_part_type`,
    /// `set_volume_type`). The last printed part of an object stays one:
    /// "The type of the last solid object part is not to be changed."
    /// Each part keeps its place in the list, its name, filament and
    /// paint.
    pub fn set_part_kind(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
        parts: &[u64],
        kind: PartKind,
    ) -> Result<(), Failure> {
        let at = self.object_at(object)?;
        let found = self.parts_at(at, parts)?;
        let shape = self.objects[at].shape.clone();
        if kind != PartKind::Normal {
            let solid_left = shape
                .parts
                .iter()
                .enumerate()
                .any(|(index, part)| part.kind == PartKind::Normal && !found.contains(&index));
            if !solid_left {
                return Err(refused(
                    "The type of the last solid object part is not to be changed.",
                ));
            }
        }
        if found.iter().all(|index| shape.parts[*index].kind == kind) {
            return Err(refused("the parts are of that type already"));
        }
        self.settle(bed);
        let mut list = shape.parts.clone();
        for index in found {
            list[index].kind = kind;
        }
        self.reshape(bed, at, list, shape.ids.clone());
        Ok(())
    }

    /// Puts an object at another's place in the list, those between moving
    /// up or down by one (GUI_ObjectList.cpp `OnDrop`). Both have a copy
    /// on one plate, or neither has one on any. Printed one after another,
    /// objects go by this order, and each plate's list then does.
    pub fn move_object(&mut self, object: u64, to: u64) -> Result<(), Failure> {
        let (from, to) = (self.object_at(object)?, self.object_at(to)?);
        if from == to {
            return Err(refused("an object cannot take its own place"));
        }
        let on = |at: usize| -> Vec<Option<usize>> {
            (self.objects[at].copies.iter())
                .map(|copy| self.plate_of(copy.id))
                .collect()
        };
        let there = on(to);
        if !on(from).iter().any(|plate| there.contains(plate)) {
            return Err(refused("the objects are not on the same plate"));
        }
        let held = self.objects.remove(from);
        self.objects.insert(to, held);
        let place: std::collections::BTreeMap<u64, usize> = (self.objects.iter())
            .flat_map(|object| object.copies.iter().map(|copy| copy.id))
            .enumerate()
            .map(|(at, copy)| (copy, at))
            .collect();
        for plate in &mut self.plates {
            plate.order.sort_by_key(|copy| place.get(copy).copied());
        }
        Ok(())
    }

    /// Makes some of an object's copies an object of their own; with all of
    /// them named, each after the first its own (GUI_ObjectList.cpp
    /// `split_instances`). They stand where they stood, and come last in
    /// the list and on their plates, as new objects do.
    pub fn set_apart(&mut self, copies: &[u64]) -> Result<(), Failure> {
        let mut at = (copies.iter())
            .map(|copy| self.copy_at(*copy))
            .collect::<Result<Vec<_>, _>>()?;
        at.sort_unstable();
        at.dedup();
        let Some(&(object, _)) = at.first() else {
            return Err(refused("nothing was named to set apart"));
        };
        if at.iter().any(|(other, _)| *other != object) {
            return Err(refused("the copies are of several objects"));
        }
        let held = &mut self.objects[object];
        if held.copies.len() < 2 {
            return Err(refused("the object has one copy"));
        }
        let all = at.len() == held.copies.len();
        let (mut stay, mut leave) = (Vec::new(), Vec::new());
        for (place, copy) in std::mem::take(&mut held.copies).into_iter().enumerate() {
            let named = at.iter().any(|(_, named)| *named == place);
            if named && !(all && place == 0) {
                leave.push(copy);
            } else {
                stay.push(copy);
            }
        }
        held.copies = stay;
        let held = held.clone();
        let ids: Vec<u64> = leave.iter().map(|copy| copy.id).collect();
        let own = if all {
            leave.into_iter().map(|copy| vec![copy]).collect()
        } else {
            vec![leave]
        };
        self.objects
            .extend(own.into_iter().map(|copies| ModelObject {
                id: fresh(),
                copies,
                ..held.clone()
            }));
        for plate in &mut self.plates {
            // The others first, each lot as it was.
            plate.order.sort_by_key(|copy| ids.contains(copy));
        }
        Ok(())
    }

    /// Puts a part at another's place among its object's parts
    /// (GUI_ObjectList.cpp `OnDrop`): both of one kind, since the kinds
    /// keep their places (`can_drop`). Where parts of one kind overlap the
    /// later one counts, so this changes what is printed there.
    pub fn move_part(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
        part: u64,
        to: u64,
    ) -> Result<(), Failure> {
        let at = self.object_at(object)?;
        let (from, to) = (self.parts_at(at, &[part])?[0], self.parts_at(at, &[to])?[0]);
        if from == to {
            return Err(refused("a part cannot take its own place"));
        }
        let shape = self.objects[at].shape.clone();
        if shape.parts[from].kind != shape.parts[to].kind {
            return Err(refused("parts of different types keep their places"));
        }
        self.settle(bed);
        let now = self.objects[at].shape.clone();
        let mut list: Vec<(u64, Part)> = (now.ids.iter().copied())
            .zip(now.parts.iter().cloned())
            .collect();
        let held = list.remove(from);
        list.insert(to, held);
        let (ids, parts) = list.into_iter().unzip();
        self.reshape(bed, at, parts, ids);
        Ok(())
    }

    /// Makes parts Precise Seam parts that ask for `seam`, or those that
    /// are such parts ask for it (GUI_ObjectList.cpp `set_volume_type`). A
    /// part that was none, or that pinned the seam and does not now, or the
    /// other way round, comes after all others, as there
    /// (`precise_seam_group_changed`).
    pub fn set_seam_type(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
        parts: &[u64],
        seam: PreciseSeam,
    ) -> Result<(), Failure> {
        let at = self.object_at(object)?;
        let found = self.parts_at(at, parts)?;
        let shape = self.objects[at].shape.clone();
        let was = |index: usize| shape.parts[index].precise_seam();
        if found.iter().all(|index| was(*index) == Some(seam)) {
            return Err(refused("the parts are of that type already"));
        }
        let new: Vec<u64> = (found.iter())
            .filter(|index| was(**index).is_none())
            .map(|index| shape.ids[*index])
            .collect();
        if !new.is_empty() {
            self.set_part_kind(bed, object, &new, PartKind::PreciseSeam)?;
        }
        self.settle(bed);
        let now = self.objects[at].shape.clone();
        let mut list: Vec<(bool, u64, Part)> = (now.parts.iter().zip(&now.ids).enumerate())
            .map(|(index, (part, id))| {
                if !found.contains(&index) {
                    return (false, *id, part.clone());
                }
                let last = was(index).is_none_or(|was| was.is_strong() != seam.is_strong());
                (last, *id, part.clone().with_precise_seam(seam))
            })
            .collect();
        list.sort_by_key(|(last, ..)| *last);
        let (ids, parts) = list.into_iter().map(|(_, id, part)| (id, part)).unzip();
        self.reshape(bed, at, parts, ids);
        Ok(())
    }

    /// Adds a part to an object and answers its number: a mesh of the
    /// kind given, named, placed in the object's coordinates by
    /// `transform` (GUI_ObjectList.cpp `load_modifier` for a file,
    /// `load_generic_subobject` for a shape). A printed part takes the
    /// object's own filament as its own, if the object has one; any other
    /// none, as the reference sets the new volume's `extruder`.
    pub fn add_part(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
        part: NewPart,
    ) -> Result<u64, Failure> {
        let at = self.object_at(object)?;
        if part.mesh.triangles.is_empty() {
            return Err(refused("there is nothing in that part"));
        }
        self.settle(bed);
        let own = (part.kind == PartKind::Normal)
            .then_some(self.objects[at].filament)
            .flatten();
        let made = Part {
            kept: None,
            name: Some(part.name),
            kind: part.kind,
            filament: own.unwrap_or(self.objects[at].default_filament()),
            own_filament: own,
            mesh: Arc::new(part.mesh),
            paint: None,
            seam: None,
            transform: part.transform,
            decoration: false,
            text: None,
            svg: None,
        };
        let shape = self.objects[at].shape.clone();
        let mut list = shape.parts.clone();
        let mut ids = shape.ids.clone();
        let id = fresh();
        list.push(made);
        ids.push(id);
        self.reshape(bed, at, list, ids);
        Ok(id)
    }

    /// Adds what another model prints to an object as one part of the
    /// kind given, named after its file (GUI_ObjectList.cpp
    /// `load_modifier`, from "Load..."): every printed part of it where
    /// its copies stand on their plates, in one mesh, taken in the
    /// object's own coordinates. Answers the new part's number.
    pub fn add_from(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
        other: &Model,
        kind: PartKind,
    ) -> Result<u64, Failure> {
        let name = other
            .path
            .as_deref()
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let id = self.add_part(
            bed,
            object,
            NewPart {
                name,
                kind,
                mesh: other.whole(),
                transform: Transform::IDENTITY,
            },
        )?;
        // Where it is to be read from again (`source.input_file`).
        if let Some(path) = &other.path {
            let at = self.object_at(object)?;
            let index = self.part_at(at, id)?;
            let shape = &self.objects[at].shape;
            let mut list = shape.parts.clone();
            let kept = list[index].kept.as_deref().cloned().unwrap_or_default();
            list[index].kept = Some(Arc::new(kept.with_source(Some(&edge_3mf::Source {
                file: path.clone(),
                of: None,
                offset: [0.0; 3],
            }))));
            self.objects[at].shape = Shape::keeping(list, shape.ids.clone());
        }
        Ok(id)
    }

    /// Where a generic shape added to an object goes, in the object's
    /// coordinates (GUI_ObjectList.cpp `load_generic_subobject`): square
    /// to the bed whatever the copy's turn, its middle half its size
    /// beyond the right front corner of the box round the copy, at the
    /// height of its foot. `size` is the shape's own box.
    pub fn beside(
        &self,
        bed: Option<&Bed>,
        copy: u64,
        size: [f64; 3],
    ) -> Result<Transform, Failure> {
        let (scene, reach) = self
            .in_scene(bed, copy)
            .ok_or_else(|| refused(format!("there is no copy {copy}")))?;
        let back = scene
            .inverse()
            .ok_or_else(|| refused("the object is squashed flat"))?;
        let [low, high] = reach.ok_or_else(|| refused("the object has nothing printed in it"))?;
        let middle = [
            high[0] + size[0] / 2.0,
            low[1] + size[1] / 2.0,
            low[2] + size[2] / 2.0,
        ];
        Ok(Transform::translation(middle).then(&back))
    }

    // ---- plates ----

    /// Puts each copy that is on no plate onto the first plate it reaches
    /// over, as the reference gathers what a new plate comes to stand
    /// under (PartPlate.cpp `construct_objects_list_for_new_plate`).
    fn gather(&mut self, bed: Option<&Bed>) {
        let Some(bed) = bed else { return };
        let count = self.plates.len();
        let loose: Vec<(u64, (usize, usize))> = self
            .objects
            .iter()
            .enumerate()
            .flat_map(|(at, object)| {
                object
                    .copies
                    .iter()
                    .enumerate()
                    .map(move |(copy, held)| (held.id, (at, copy)))
            })
            .filter(|(id, _)| self.plate_of(*id).is_none())
            .collect();
        for (id, at) in loose {
            let held = &self.objects[at.0].copies[at.1];
            let Some(reach) = held.reach else { continue };
            let Some(plate) =
                (0..count).find(|plate| overlaps(&reach, bed.at(bed.origin(*plate, count))))
            else {
                continue;
            };
            let (x, y) = bed.origin(plate, count);
            let local = held.local.then(&Transform::translation([-x, -y, 0.0]));
            self.assign(id, Some(plate));
            self.stand(at, Some(plate), local);
        }
    }

    /// Adds an empty plate after the last and answers its number.
    pub fn add_plate(&mut self, bed: Option<&Bed>) -> Result<u32, Failure> {
        if self.plates.len().max(1) >= MAX_PLATES {
            return Err(refused(format!(
                "a project has at most {MAX_PLATES} plates"
            )));
        }
        self.settle(bed);
        let id = self.plates.iter().map(|plate| plate.id).max().unwrap_or(0) + 1;
        self.plates.push(ModelPlate {
            key: fresh(),
            id,
            name: String::new(),
            first_layer_sequence: Vec::new(),
            origin: Some((0.0, 0.0)),
            order: Vec::new(),
            kept: None,
            read: None,
            custom_gcode: None,
        });
        // Its tower goes where a new project's does, not where the first
        // plate's was put (`set_default_wipe_tower_pos_for_plate`).
        let default = self.new_tower_place();
        self.change_tower_places(|places, axis| {
            if let Some(last) = places.last_mut() {
                *last = default[axis];
            }
        });
        self.gather(bed);
        Ok(id)
    }

    /// Takes a plate away, unless it is the only one. What stood on it is
    /// not deleted: it is put beside the plates that are left, on no
    /// plate, and the plates after it are numbered anew (PartPlate.cpp
    /// `PartPlateList::delete_plate`).
    pub fn remove_plate(&mut self, bed: Option<&Bed>, plate: u32) -> Result<(), Failure> {
        self.settle(bed);
        let index = self
            .plate_index(plate)
            .ok_or_else(|| refused(format!("there is no plate {plate}")))?;
        if self.plates.len() <= 1 {
            return Err(refused("the last plate cannot be removed"));
        }
        self.change_tower_places(|places, _| {
            places.remove(index);
        });
        let gone = self.plates.remove(index);
        let (x, y) = bed.map_or((0.0, 0.0), |bed| bed.aside(self.plates.len()));
        for copy in gone.order {
            if let Some(at) = self.find(copy) {
                let local = self.objects[at.0].copies[at.1].local;
                self.stand(at, None, local.then(&Transform::translation([x, y, 0.0])));
            }
        }
        for (at, plate) in self.plates.iter_mut().enumerate() {
            plate.id = at as u32 + 1;
        }
        self.gather(bed);
        Ok(())
    }

    // ---- G-code at layers ----

    /// The G-code set at the layers of a plate (by number; none for a
    /// model without plates, whose plate 1 it then is), when it has an
    /// entry.
    pub fn custom_gcode(&self, plate: Option<u32>) -> Option<&CustomGcode> {
        match plate.or((!self.plates.is_empty()).then_some(1)) {
            Some(id) => self
                .plate_index(id)
                .and_then(|index| self.plates[index].custom_gcode.as_ref()),
            None => self.loose_custom_gcode.as_ref(),
        }
    }

    /// Sets what is done at a plate's layers, as the reference sets it
    /// when a tick of the layers slider is added, edited or deleted
    /// (Plater.cpp, `EVT_CUSTOMEVT_TICKSCHANGED`): the plate's entry as a
    /// whole, an emptied one staying. Nothing on the plate moves.
    pub fn set_custom_gcode(
        &mut self,
        plate: Option<u32>,
        info: CustomGcode,
    ) -> Result<(), Failure> {
        match plate.or((!self.plates.is_empty()).then_some(1)) {
            Some(id) => {
                let index = self
                    .plate_index(id)
                    .ok_or_else(|| refused(format!("there is no plate {id}")))?;
                self.plates[index].custom_gcode = Some(info);
            }
            None => self.loose_custom_gcode = Some(info),
        }
        Ok(())
    }

    /// Each plate's G-code at layers by its number as it stands, as a
    /// project file holds them.
    pub(crate) fn custom_gcode_by_plate(&self) -> std::collections::BTreeMap<u32, CustomGcode> {
        let mut out: std::collections::BTreeMap<u32, CustomGcode> = self
            .plates
            .iter()
            .filter_map(|plate| Some((plate.id, plate.custom_gcode.clone()?)))
            .collect();
        if self.plates.is_empty()
            && let Some(loose) = &self.loose_custom_gcode
        {
            out.insert(1, loose.clone());
        }
        out
    }

    // ---- putting things somewhere ----

    /// The ground each copy on a plate takes, in the plate's coordinates.
    fn taken(&self, plate: usize) -> Vec<[f64; 4]> {
        self.plates[plate]
            .order
            .iter()
            .filter_map(|copy| self.find(*copy))
            .filter_map(|(object, copy)| self.objects[object].copies[copy].reach)
            .map(|[low, high]| [low[0], low[1], high[0], high[1]])
            .collect()
    }

    /// Stands a new copy of a shape on a plate, turned and sized by the
    /// rows of `turned`, at the free place nearest `near`; beside the
    /// plates when the plate has no room for it. `seated` is the ground
    /// taken by copies that are not in the model yet, to which this one's
    /// is added. Answers the copy, for its object to hold.
    fn seat(
        &mut self,
        (bed, plate): (Option<&Bed>, usize),
        shape: &Arc<Shape>,
        turned: Transform,
        near: Option<(f64, f64)>,
        printable: bool,
        seated: &mut Vec<[f64; 4]>,
    ) -> ModelCopy {
        let mut turned = turned;
        turned.rows[3] = [0.0; 3];
        let reach = shape.reach(&turned);
        let [low, high] = reach.unwrap_or([[0.0; 3]; 2]);
        let size = (high[0] - low[0], high[1] - low[1]);
        let middle = bed.map_or((0.0, 0.0), |bed| {
            (
                (bed.min[0] + bed.max[0]) / 2.0,
                (bed.min[1] + bed.max[1]) / 2.0,
            )
        });
        let mut taken = self.taken(plate);
        taken.extend(seated.iter().copied());
        let spot = bed.and_then(|bed| free_place(bed, &taken, size, near.unwrap_or(middle)));
        let (on, centre) = match (spot, bed) {
            (Some(spot), _) => (Some(plate), spot),
            // No room: beside the plates, on none of them.
            (None, Some(bed)) => {
                let (x, y) = bed.aside(self.plates.len());
                (None, (x + middle.0, y + middle.1))
            }
            (None, None) => (Some(plate), middle),
        };
        let offset = [
            centre.0 - (low[0] + high[0]) / 2.0,
            centre.1 - (low[1] + high[1]) / 2.0,
            -low[2],
        ];
        let local = turned.then(&Transform::translation(offset));
        let origin = on
            .and_then(|plate| self.plates[plate].origin)
            .unwrap_or((0.0, 0.0));
        let copy = ModelCopy {
            id: fresh(),
            world: local.then(&Transform::translation([origin.0, origin.1, 0.0])),
            local,
            reach: shape.reach(&local),
            printable,
        };
        if let Some(plate) = on {
            self.plates[plate].order.push(copy.id);
            if let Some([low, high]) = copy.reach {
                seated.push([low[0], low[1], high[0], high[1]]);
            }
        }
        copy
    }

    /// Adds everything in `other` to a plate (the first when none is
    /// named): its objects with their copies, each turned and sized as it
    /// was, standing on the bed at the free place nearest the middle. This
    /// is the reference's "Import geometry only": the other model's plates
    /// and settings are left behind. Answers the copies added.
    ///
    /// The reference runs its arranger over what it adds; this takes the
    /// nearest free place, by the boxes round the copies.
    pub fn import(
        &mut self,
        bed: Option<&Bed>,
        other: &Model,
        plate: Option<u32>,
    ) -> Result<Vec<u64>, Failure> {
        let plate = match plate {
            Some(id) => Some(
                self.plate_index(id)
                    .ok_or_else(|| refused(format!("there is no plate {id}")))?,
            ),
            None => None,
        };
        if other.objects.is_empty() {
            return Err(refused("there is nothing in that file to add"));
        }
        self.settle(bed);
        let plate = plate.unwrap_or(0);
        let file = other
            .path
            .as_deref()
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut added = Vec::new();
        // The ground the copies added so far take, for the next to keep off.
        let mut seated = Vec::new();
        for object in &other.objects {
            let copies: Vec<ModelCopy> = object
                .copies
                .iter()
                .map(|copy| {
                    let mut held = self.seat(
                        (bed, plate),
                        &object.shape,
                        copy.local,
                        None,
                        copy.printable,
                        &mut seated,
                    );
                    // With "Auto-Drop" off it keeps the height it has, but
                    // starts no lower than the bed (Plater.cpp
                    // `load_model_objects`).
                    if !object.auto_drop()
                        && let Some([low, _]) = object.shape.reach(&copy.local)
                    {
                        held.raise(low[2].max(0.0));
                    }
                    held
                })
                .collect();
            added.extend(copies.iter().map(|copy| copy.id));
            self.objects.push(ModelObject {
                id: fresh(),
                name: if object.name.is_empty() {
                    file.clone()
                } else {
                    object.name.clone()
                },
                filament: object.filament,
                shape: object.shape.clone(),
                copies,
                kept: object.kept.clone(),
            });
        }
        self.bring_pictures(other);
        Ok(added)
    }

    /// Makes a new object of each copy named, alike in shape, name, turn
    /// and size, standing at the free place nearest the copy it was made
    /// of, on `plate` or else on that copy's own plate (the reference's
    /// "Clone", and its copy and paste, which paste objects). Answers the
    /// new copies.
    pub fn clone_copies(
        &mut self,
        bed: Option<&Bed>,
        copies: &[u64],
        plate: Option<u32>,
    ) -> Result<Vec<u64>, Failure> {
        for copy in copies {
            self.copy_at(*copy)?;
        }
        let onto = match plate {
            Some(id) => Some(
                self.plate_index(id)
                    .ok_or_else(|| refused(format!("there is no plate {id}")))?,
            ),
            None => None,
        };
        self.settle(bed);
        let mut added = Vec::new();
        for copy in copies {
            let (object, at) = self.copy_at(*copy)?;
            let mut one = self.objects[object].clone();
            let held = one.copies.swap_remove(at);
            one.copies = vec![held.clone()];
            let own = self.plate_of(*copy);
            let plate = onto.or(own).unwrap_or(0);
            // Beside the copy it is made of, when it goes on that copy's plate.
            let near = held
                .reach
                .filter(|_| own == Some(plate))
                .map(|[low, high]| ((low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0));
            added.push(self.stand_new(bed, one, plate, near));
        }
        Ok(added)
    }

    /// Makes a new object of each copy named, `count` times over, each
    /// where that copy stands but on `plate`: for a plate that is arranged
    /// next. Answers the new copies.
    pub fn clone_in_place(
        &mut self,
        bed: Option<&Bed>,
        copies: &[u64],
        count: usize,
        plate: u32,
    ) -> Result<Vec<u64>, Failure> {
        let onto = self
            .plate_index(plate)
            .ok_or_else(|| refused(format!("there is no plate {plate}")))?;
        self.settle(bed);
        let of: Vec<(usize, usize)> = copies
            .iter()
            .map(|copy| self.copy_at(*copy))
            .collect::<Result<_, _>>()?;
        let mut added = Vec::new();
        for _ in 0..count {
            for at in &of {
                let held = &self.objects[at.0];
                let copy = ModelCopy {
                    id: fresh(),
                    ..held.copies[at.1].clone()
                };
                let (id, local) = (copy.id, copy.local);
                self.objects.push(ModelObject {
                    id: fresh(),
                    copies: vec![copy],
                    ..held.clone()
                });
                self.assign(id, Some(onto));
                self.stand((self.objects.len() - 1, 0), Some(onto), local);
                added.push(id);
            }
        }
        Ok(added)
    }

    /// Arranges what stands on a plate (on every plate for none named)
    /// with the reference's arranger and the default options, by the
    /// model's own settings: see [`Model::arrange_with`]. Answers how many
    /// copies no plate could hold, which are put beside the plates.
    ///
    /// A locked plate is left as it is, as the reference leaves it
    /// (ArrangeJob.cpp: `preprocess_arrange_polygon` keeps what stands on
    /// it out of the arrangement); arranging it alone is refused in the
    /// reference's words (`prepare_partplate`). So are the plates in
    /// `leave`.
    pub fn arrange(&mut self, bed: Option<&Bed>, plate: Option<u32>) -> Result<usize, Failure> {
        self.arrange_leaving(bed, plate, &[])
    }

    /// [`Model::arrange`], leaving the plates in `leave` as they are too:
    /// the reference leaves a plate whose own print sequence is not the
    /// project's alone while it arranges every plate (ArrangeJob.cpp
    /// `prepare_all`, `m_uncompatible_plates`).
    pub fn arrange_leaving(
        &mut self,
        bed: Option<&Bed>,
        plate: Option<u32>,
        leave: &[u32],
    ) -> Result<usize, Failure> {
        let scope = match plate {
            Some(id) => ArrangeScope::Plate(id),
            None => ArrangeScope::All { leave },
        };
        let arranged = self.arrange_with(bed, None, &ArrangeOptions::default(), scope)?;
        Ok(arranged.unplaced.len())
    }
}

/// The middle of the free place on a bed nearest `near` for something
/// `size` mm wide and deep, [`APART`] mm from everything in `taken` (each
/// `[min_x, min_y, max_x, max_y]`); none when the bed has no such place.
/// Places are tried on a grid of 2 mm from the bed's corner, the nearest
/// first, so the answer is the same every time.
fn free_place(
    bed: &Bed,
    taken: &[[f64; 4]],
    size: (f64, f64),
    near: (f64, f64),
) -> Option<(f64, f64)> {
    const STEP: f64 = 2.0;
    let (half_x, half_y) = (size.0 / 2.0, size.1 / 2.0);
    let free = |x: f64, y: f64| {
        x - half_x >= bed.min[0]
            && x + half_x <= bed.max[0]
            && y - half_y >= bed.min[1]
            && y + half_y <= bed.max[1]
            && taken.iter().all(|held| {
                x + half_x + APART <= held[0]
                    || x - half_x - APART >= held[2]
                    || y + half_y + APART <= held[1]
                    || y - half_y - APART >= held[3]
            })
    };
    // Where it was asked for, if that is free.
    if free(near.0, near.1) {
        return Some(near);
    }
    let across = |low: f64, high: f64, half: f64| -> Vec<f64> {
        let mut places = Vec::new();
        let mut at = low + half;
        while at + half <= high {
            places.push(at);
            at += STEP;
        }
        places
    };
    let mut best: Option<(f64, f64, f64)> = None;
    for y in across(bed.min[1], bed.max[1], half_y) {
        for x in across(bed.min[0], bed.max[0], half_x) {
            let far = (x - near.0).powi(2) + (y - near.1).powi(2);
            if best.is_none_or(|(least, ..)| far < least) && free(x, y) {
                best = Some((far, x, y));
            }
        }
    }
    best.map(|(_, x, y)| (x, y))
}

/// The filaments some shapes print in, counting the colours painted on
/// them, by number from 1, in order. What is set to or painted in one past
/// the `count` the project has prints otherwise
/// (`crate::missing_filaments`).
fn filaments_of<'a>(
    objects: impl Iterator<Item = &'a ModelObject>,
    count: Option<usize>,
) -> Vec<usize> {
    let has = 1..=count.unwrap_or(usize::MAX);
    let mut used: Vec<usize> = Vec::new();
    for object in objects {
        for part in object.shape.printed() {
            let paint = (part.paint.iter())
                .flat_map(|paint| paint.iter())
                .map(|facet| usize::from(facet.filament));
            used.extend(paint.filter(|filament| has.contains(filament)));
            used.push(object.prints(part, count));
        }
    }
    used.sort_unstable();
    used.dedup();
    used
}

impl From<Opened> for Model {
    /// A file that was read, as a model to change. Which plate the file
    /// was opened for does not count: a model holds all of them.
    fn from(opened: Opened) -> Self {
        let path = Some(opened.path().to_owned());
        match opened.held {
            Held::Model(mesh) => {
                let look = opened.look.map(Arc::new);
                let shape = Shape::new(vec![Part {
                    name: None,
                    kind: PartKind::Normal,
                    filament: 1,
                    own_filament: None,
                    mesh: Arc::new(mesh),
                    paint: None,
                    seam: None,
                    transform: Transform::IDENTITY,
                    decoration: false,
                    text: None,
                    svg: None,
                    kept: look.map(|look| Arc::new(PartKept::default().with_look(Some(look)))),
                }]);
                let reach = shape.reach(&Transform::IDENTITY);
                // Named after its file, as the reference names what it
                // loads (STL.cpp `load_stl`, the file's name) and as reading the
                // file to slice it does ([`crate::open`]): a project saved
                // from here keeps the name, which `; printing object`
                // writes either way.
                let name = (path.as_deref())
                    .and_then(Path::file_name)
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                Self {
                    path,
                    objects: vec![ModelObject {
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
                    }],
                    plates: Vec::new(),
                    settings: None,
                    bare: true,
                    placed: false,
                    kept: None,
                    loose_custom_gcode: None,
                    filaments_edited: false,
                    filament_lists: None,
                    inside: None,
                    loose_key: fresh(),
                    histories: None,
                    pricing: None,
                    covers: Default::default(),
                }
            }
            Held::Project { project, .. } => {
                let project = *project;
                let count = project.plates.len();
                let origins: Vec<Option<(f64, f64)>> = (0..count)
                    .map(|index| plate_origin(index, count, project.settings.as_ref()))
                    .collect();
                let on = |object: usize, instance: usize| {
                    project.plates.iter().position(|plate| {
                        plate
                            .instances
                            .iter()
                            .any(|at| at.object == object && at.instance == instance)
                    })
                };
                let objects: Vec<ModelObject> = project
                    .objects
                    .iter()
                    .enumerate()
                    .map(|(at, object)| {
                        let shape = Shape::new(object.parts.clone());
                        let copies = object
                            .instances
                            .iter()
                            .enumerate()
                            .map(|(instance, held)| {
                                // Measured from its plate's origin, as
                                // slicing measures it. A plate that cannot
                                // be placed leaves the copy where the file
                                // has it.
                                let (x, y) = on(at, instance)
                                    .and_then(|plate| origins[plate])
                                    .unwrap_or((0.0, 0.0));
                                let local =
                                    held.transform.then(&Transform::translation([-x, -y, 0.0]));
                                ModelCopy {
                                    id: fresh(),
                                    world: held.transform,
                                    local,
                                    reach: shape.reach(&local),
                                    printable: held.printable,
                                }
                            })
                            .collect();
                        ModelObject {
                            id: fresh(),
                            name: object.name.clone().unwrap_or_default(),
                            filament: object.filament,
                            shape,
                            copies,
                            kept: object.kept.clone(),
                        }
                    })
                    .collect();
                let plates = project
                    .plates
                    .iter()
                    .zip(origins)
                    .map(|(plate, origin)| ModelPlate {
                        key: fresh(),
                        id: plate.id,
                        name: plate.name.clone(),
                        first_layer_sequence: plate.first_layer_sequence.clone(),
                        origin,
                        order: plate
                            .instances
                            .iter()
                            .map(|at| objects[at.object].copies[at.instance].id)
                            .collect(),
                        kept: plate.kept.clone(),
                        read: None,
                        custom_gcode: project.custom_gcode.get(&plate.id).cloned(),
                    })
                    .collect();
                let mut model = Self {
                    path,
                    objects,
                    plates,
                    settings: project.settings.map(Arc::new),
                    bare: false,
                    placed: false,
                    kept: project.kept,
                    // A project without plates has its items under plate 1.
                    filaments_edited: false,
                    filament_lists: None,
                    inside: None,
                    loose_key: fresh(),
                    histories: None,
                    pricing: None,
                    covers: Default::default(),
                    loose_custom_gcode: if project.plates.is_empty() {
                        project.custom_gcode.get(&1).cloned()
                    } else {
                        None
                    },
                };
                // What each plate's slice depends on as read, for its
                // pictures.
                for at in 0..model.plates.len() {
                    let id = model.plates[at].id;
                    model.plates[at].read = Some(model.stamp(Some(id)));
                }
                model.covers = crate::covers::Covers::read(model.settings.as_deref());
                model
            }
        }
    }
}
