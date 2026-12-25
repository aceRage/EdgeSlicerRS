//! Where every wall's seam goes, worked out for the whole print before
//! any of it is written: every point of every outermost wall as a place
//! its seam might go, with what the reference measures there, the best
//! of them for each wall, and where the walls behind start beside it.
//!
//! This is the reference's SeamPlacer.cpp. Its `init` does the same
//! before it exports: `gather_seam_candidates` (a `SeamCandidate` for
//! each point of each outer wall, with the angle the wall turns through
//! there), `calculate_overhangs_and_layer_embedding` (how far each hangs
//! out over the layer beneath, and how deep it lies inside the layer's
//! own outline where two materials meet), with `gather_part_joints` and
//! `mark_part_joint_centers` (where the parts of an object meet) and
//! `gather_enforcers_blockers` (seams painted on or off), `pick_seam_point` and
//! `pick_random_seam_point` by its `SeamComparator`; and as each loop is
//! laid, `place_seam`.
//!
//! Not as the reference:
//! - It works object by object, in each object's own coordinates (from
//!   the middle of its bounds), and so does this, in single precision as
//!   it does; but a wall is measured against everything printed on the
//!   layer beneath and against the whole layer's outline, where the
//!   reference takes the object's own. The two differ only where objects
//!   overlap or one overhangs another.
//! - An extrusion loop of the reference's repeats its first point at its
//!   end, and a loop cut into stretches over air and stretches that rest
//!   repeats each point it is cut at, so its candidates do; a wall here
//!   is one polygon and each of its points is one candidate. (The
//!   reference counts the closing edge of such a loop, which has no
//!   length, as 0.1 mm long when it measures angles, so that a loop of
//!   no length at all cannot hang it; here a loop of no length has no
//!   angles.)
//! - A layer of an object with no walls at all is given one candidate
//!   at the object's middle there, which a line of seams may then be
//!   drawn to; here it has none.
//! - A loop opened at a seam that is not one of its points is opened at
//!   the nearest point of its stretches that rest, where it has any
//!   (`ExtrusionLoop::split_at`, `prefer_non_overhang`); here at the
//!   nearest point of the loop.
//! - With nothing known of an object's surface (no mesh given), nothing
//!   is known of how visible any place on it is, and every place counts
//!   as hidden as every other; the positions that lean to one side of
//!   the bed, which the reference leans by adding to that measure, are
//!   then leant by the way the wall itself faces.
//!
//! - Of the places where the parts of an object meet
//!   (`seam_prefer_part_joints`, see [`SeamObject::parts`]), an object
//!   is measured against another object stood against it where it is the
//!   only copy of its object on the plate and no other object is the same
//!   as it, as the reference measures it; but the reference also leaves
//!   other objects out when it prints object by object, which this
//!   engine does not do, and it asks of two objects that are the same
//!   that their settings be the same too, which is not read here.
//!
//! Seams are lined up from layer to layer in `seam_align.rs`.

use std::{
    collections::HashMap,
    ops::{Not, Range},
    time::{Duration, Instant},
};

use edge_extrusion::ExtrusionLoop;
use edge_geom::{ExPolygon, Point2};
use edge_visibility::{JointBody, Joints, Painted, Triangles, Visibility, part_joints};
use rayon::prelude::*;

use crate::precise_seam::{Cuts, PreciseSeam, SeamHelper, Settled, Troubles, settle, within};
use crate::{GcodeError, Layer, PrintSettings, Seam, address, overhang::Below, seam, seam_align};

/// What seams are placed by that the layers' own walls do not say.
#[derive(Clone, Copy, Debug, Default)]
pub struct SeamScene<'a> {
    /// Each physical layer's outline, every filament's share together
    /// (the reference's `lslices`): one for each height, or none at all,
    /// and then no point is taken to be hidden inside the print.
    pub outlines: &'a [&'a [ExPolygon]],
    /// The objects on the plate; with none, everything is one object
    /// measured from the bed's corner.
    pub objects: &'a [SeamObject<'a>],
    /// The height of the bed in the meshes' coordinates, in mm, but for
    /// what an object is lifted by ([`SeamObject::lift`]).
    pub floor: f64,
    /// Whether seams are moved to where the parts of an object meet, for
    /// the positions that line seams up by their score
    /// (`seam_prefer_part_joints`).
    pub part_joints: bool,
    /// The objects measured ahead ([`measure_seams`]), with the setup
    /// and the parts' joints as here; measured as the seams are planned
    /// where there is none, or where it was for another setup.
    pub measured: Option<&'a SeamMeasures>,
}

/// One object on the plate.
#[derive(Clone, Copy, Debug)]
pub struct SeamObject<'a> {
    /// The least and greatest corners of its bounds across the bed.
    pub min: Point2,
    pub max: Point2,
    /// Where its seams are reckoned from: the middle of its bounds (the
    /// reference's `PrintObject::center_offset` and instance shift).
    pub centre: Point2,
    /// How far the raft it stands on lifts it from where its mesh has it,
    /// in mm.
    pub lift: f64,
    /// Its surface, for how visible each place on it is; without one,
    /// nothing is known of that.
    pub mesh: Option<SeamMesh<'a>>,
    /// Its printed parts each by itself, but for embossed text and
    /// pictures, for where they meet; empty where that is not known.
    pub parts: &'a [SeamPart<'a>],
    /// Whether where other objects stand against it counts as where its
    /// parts meet: it is the only copy of its object on the plate and no
    /// other object is the same as it.
    pub alone: bool,
    /// What of its surface is painted to have seams, and to keep them
    /// off, by the corners of each triangle, where it stands on the bed
    /// (seam enforcers and blockers).
    pub enforcers: &'a [[[f32; 3]; 3]],
    pub blockers: &'a [[[f32; 3]; 3]],
    /// Its parts that say where seams near them go, in its own order.
    pub helpers: &'a [SeamHelper<'a>],
    /// Where its seams go and whether they are moved to where its parts
    /// meet, where it sets that for itself (the reference reads
    /// `seam_position` and `seam_prefer_part_joints` from each object's
    /// config: SeamPlacer.cpp `init`, `init_object`); none for the plate's.
    pub seam: Option<Seam>,
    pub part_joints: Option<bool>,
}

/// One part of an object, where it stands on the bed.
#[derive(Clone, Copy, Debug)]
pub struct SeamPart<'a> {
    /// In mm.
    pub vertices: &'a [[f32; 3]],
    pub triangles: &'a [[u32; 3]],
}

/// An object's surface: its parts' triangles, where it stands on the bed.
#[derive(Clone, Copy, Debug)]
pub struct SeamMesh<'a> {
    /// In mm.
    pub vertices: &'a [[f32; 3]],
    pub triangles: &'a [[u32; 3]],
    /// The triangles from here on are of volumes cut out of the object
    /// (negative parts); the number of triangles where there are none.
    pub negative_from: usize,
}

/// An object's bounds and middle.
#[derive(Clone, Copy, Debug)]
struct Frame {
    min: Point2,
    max: Point2,
    centre: Point2,
    /// Where its seams go, and whether to where its parts meet.
    seam: Seam,
    part_joints: bool,
}

/// One place an outer wall's seam might go (SeamPlacer.hpp
/// `SeamCandidate`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Candidate {
    /// Where it is from its object's middle, in mm, and the height its
    /// layer was sliced at.
    pub(crate) position: [f32; 3],
    /// Which of its layer's perimeters it is on.
    pub(crate) perimeter: u32,
    /// How far the wall turns here, in radians: negative where it folds
    /// into the part (`local_ccw_angle`).
    pub(crate) angle: f32,
    /// How much of the part's outside can be seen from here; less is
    /// better hidden.
    pub(crate) visibility: f32,
    /// How far the wall's line hangs out over the layer beneath here, in
    /// mm, beyond what a 45 degree slope would; 0 where it rests.
    pub(crate) overhang: f32,
    /// How far the middle of the line is from the outline beneath, with
    /// two fifths of the line's width: what a conditional scarf seam goes
    /// by (`seam_overhang` in GCode.cpp `extrude_loop`).
    pub(crate) unsupported: f32,
    /// How far the point is from the layer's own outline, with 0.65 of
    /// the line's width, where the layer is printed in more than one
    /// material; negative inside (`embedded_distance`).
    pub(crate) embedded: f32,
    /// Whether it lies where two parts of the object meet, or where it
    /// meets another object stood against it (`part_joint`).
    pub(crate) part_joint: bool,
    /// Whether it is the middle of a run of such points along its wall,
    /// which beats any point but a painted one (`central_part_joint`).
    pub(crate) central_part_joint: bool,
    /// Whether the surface near it is painted to have the seam or to keep
    /// it off (`EnforcedBlockedSeamPoint`).
    pub(crate) paint: Paint,
    /// Whether it is the chosen point of the longest painted stretch of
    /// its wall, which the aligned positions take before anything
    /// (`central_enforcer`).
    pub(crate) central_enforcer: bool,
}

/// Whether a place is painted for a seam, in the order of how much it is
/// wanted (SeamPlacer.hpp `EnforcedBlockedSeamPoint`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Paint {
    Blocked,
    #[default]
    Neutral,
    Enforced,
}

/// One outer wall's candidates (SeamPlacer.hpp `Perimeter`): they are
/// `points[start..end]` of its layer, in the order the wall runs
/// counter-clockwise, from the wall's first point.
#[derive(Clone, Debug)]
pub(crate) struct Perimeter {
    pub(crate) start: usize,
    pub(crate) end: usize,
    /// The candidate chosen.
    pub(crate) seam: usize,
    /// Width of the wall's line, in mm.
    pub(crate) flow_width: f32,
    /// Where the seam was settled once seams were lined up, which need
    /// not be a point of the wall.
    pub(crate) finalized: Option<[f32; 3]>,
    /// The candidate a part pins the seam to, whatever the setup
    /// (`precise_seam_index`).
    pub(crate) pinned: Option<usize>,
}

/// Where an outer wall has its seam (SeamPlacer.hpp `PlannedSeam`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlannedSeam {
    /// On the middle of the wall's line: across the bed from its object's
    /// middle ([`SeamObject::centre`]), in mm, and the height its layer was
    /// sliced at, from the bed.
    pub position: [f32; 3],
    /// Width of the wall's line, in mm.
    pub flow_width: f32,
    /// Whether the wall runs round a hole.
    pub is_hole: bool,
}

/// The candidates of one object on one layer.
#[derive(Clone, Debug, Default)]
pub(crate) struct LayerSeams {
    pub(crate) perimeters: Vec<Perimeter>,
    pub(crate) points: Vec<Candidate>,
    /// Where the object's walls on the layer stand and how high they
    /// reach, in mm.
    pub(crate) bottom: f64,
    pub(crate) top: f64,
    grid: Grid,
    /// What stood in the way of the object's parts that place seams.
    troubles: Troubles,
}

impl LayerSeams {
    fn planned(&self) -> Vec<PlannedSeam> {
        let rings: Vec<Vec<Point2>> = (self.perimeters.iter())
            .map(|perimeter| {
                (self.points[perimeter.start..perimeter.end].iter())
                    .map(|point| {
                        let [x, y, _] = point.position;
                        Point2::from_mm(x.into(), y.into())
                    })
                    .collect()
            })
            .collect();
        (self.perimeters.iter().enumerate())
            .map(|(at, perimeter)| {
                let mut position = self.points[perimeter.seam].position;
                if let Some(smoothed) = perimeter.finalized {
                    // A seam lined up is off the wall: the wall is opened
                    // at the point of it nearest that.
                    let target = Point2::from_mm(smoothed[0].into(), smoothed[1].into());
                    let (_, on) = seam::project(&rings[at], target);
                    position = [
                        (on.x as f64 * 1e-6) as f32,
                        (on.y as f64 * 1e-6) as f32,
                        smoothed[2],
                    ];
                }
                // Inside an odd number of the layer's other walls it runs
                // round a hole, whichever way it is laid.
                let inside = (rings.iter().enumerate())
                    .filter(|(other, ring)| *other != at && holds(ring, rings[at][0]))
                    .count();
                PlannedSeam {
                    position,
                    flow_width: perimeter.flow_width,
                    is_hole: inside % 2 == 1,
                }
            })
            .collect()
    }
}

/// Whether a point is inside a ring.
fn holds(ring: &[Point2], at: Point2) -> bool {
    let mut inside = false;
    for (index, a) in ring.iter().enumerate() {
        let b = ring[(index + 1) % ring.len()];
        if (a.y > at.y) != (b.y > at.y) {
            let along = (at.y - a.y) as f64 / (b.y - a.y) as f64;
            inside ^= (at.x as f64) < a.x as f64 + along * (b.x - a.x) as f64;
        }
    }
    inside
}

/// One object's candidates.
struct ObjectSeams {
    centre: Point2,
    /// By physical layer of the plate: every filament's walls at one
    /// height together. Nothing where the object has no walls, as at the
    /// heights only an object of other layer heights is printed at.
    layers: Vec<LayerSeams>,
}

/// Every wall's seam.
pub(crate) struct Plan {
    frames: Vec<Frame>,
    objects: Vec<ObjectSeams>,
    /// Which object each outer wall is of and which of its layer's
    /// perimeters it is, by the layer and the wall's address.
    walls: HashMap<(usize, usize), (u32, u32)>,
    /// What stood in the way of the parts that place seams.
    pub(crate) troubles: Troubles,
}

/// Where a wall starts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Placed {
    /// The corner the edge it starts on leaves from, and the place.
    pub(crate) edge: usize,
    pub(crate) start: Point2,
    /// How far the outer wall's line is unsupported at the seam the wall
    /// starts at or beside (see [`Candidate::unsupported`]); without
    /// end where nothing is known of the layer beneath.
    pub(crate) unsupported: f32,
    /// Whether it goes by where the nozzle was.
    pub(crate) by_nozzle: bool,
}

/// The slope a wall may hang out by and still be a good place for a
/// seam, from the vertical (SeamPlacer.hpp `overhang_angle_threshold`).
const OVERHANG_ANGLE: f32 = 45.0 * std::f32::consts::PI / 180.0;
/// The root of two as the reference writes it where it reckons how deep
/// a wall lies behind a seam (`place_seam`).
#[allow(clippy::approx_constant)]
const ROOT_TWO: f64 = 1.4142;
/// How much worse a point may score and still be taken to keep seams in
/// line (`seam_align_score_tolerance`).
const ALIGN_TOLERANCE: f32 = 0.3;

/// The reference's bell curve (SeamPlacer.cpp `gauss`): `peak` at `mean`,
/// falling off faster the larger `falloff` is.
fn gauss(value: f32, mean: f32, peak: f32, falloff: f32) -> f32 {
    let shifted = value - mean;
    let exponent = 1.0 / (falloff * shifted * shifted + 1.0);
    peak * (exponent.exp() - 1.0) / (1.0f32.exp() - 1.0)
}

/// How bad a corner is as a seam, by the angle the wall turns through
/// there: least for a corner that folds inward, where a seam hides best,
/// most on a straight run, where it shows most (`compute_angle_penalty`).
pub(crate) fn angle_penalty(angle: f32) -> f32 {
    gauss(angle, 0.0, 1.0, 3.0) + 1.0 / (2.0 + (-angle).exp())
}

/// How two candidates are told apart (SeamPlacer.cpp `SeamComparator`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Comparator {
    setup: Seam,
    /// How much the angle counts beside visibility: all of it for the
    /// nearest corner, 0.6 otherwise (SeamPlacer.hpp
    /// `angle_importance_nearest`, `angle_importance_aligned`).
    angle_importance: f32,
}

impl Comparator {
    pub(crate) fn new(setup: Seam) -> Self {
        Self {
            setup,
            angle_importance: if setup == Seam::Nearest { 1.0 } else { 0.6 },
        }
    }

    /// Whether the setup is one of those that go by a score and line
    /// their seams up (`is_aligned_setup`).
    fn aligned(&self) -> bool {
        aligned(self.setup)
    }

    /// Whether the seam is pulled one way by a rule and not by a score:
    /// to the back (`directional_seam_axis`).
    pub(crate) fn directional(&self) -> bool {
        self.setup == Seam::Back
    }

    fn penalty(&self, point: &Candidate) -> f32 {
        point.overhang + point.visibility + self.angle_importance * angle_penalty(point.angle)
    }

    /// Whether `a` is the better place (`is_first_better`). `preferred`
    /// is where the nozzle is, for the nearest corner.
    pub(crate) fn is_first_better(
        &self,
        a: &Candidate,
        b: &Candidate,
        preferred: [f32; 2],
    ) -> bool {
        // The middle of the stretch painted to have the seam first, at the
        // aligned positions; then painted over not painted over blocked.
        if self.aligned() && a.central_enforcer != b.central_enforcer {
            return a.central_enforcer;
        }
        if a.paint != b.paint {
            return a.paint > b.paint;
        }
        // The middle of a joint beats any other point; it is never one
        // that hangs out.
        if a.central_part_joint != b.central_part_joint {
            return a.central_part_joint;
        }
        // Avoid overhangs.
        if a.overhang > 0.0 || b.overhang > 0.0 {
            return a.overhang < b.overhang;
        }
        // Prefer hidden points (more than 0.5 mm inside).
        if a.embedded < -0.5 && b.embedded > -0.5 {
            return true;
        }
        if b.embedded < -0.5 && a.embedded > -0.5 {
            return false;
        }
        if self.directional() && a.position[1] != b.position[1] {
            return a.position[1] > b.position[1];
        }
        let (mut near_a, mut near_b) = (0.0, 0.0);
        if self.setup == Seam::Nearest {
            let away = |point: &Candidate| {
                let (dx, dy) = (
                    point.position[0] - preferred[0],
                    point.position[1] - preferred[1],
                );
                (dx * dx + dy * dy).sqrt()
            };
            near_a = 1.0 - gauss(away(a), 0.0, 1.0, 0.005);
            near_b = 1.0 - gauss(away(b), 0.0, 1.0, 0.005);
        }
        self.penalty(a) + near_a < self.penalty(b) + near_b
    }

    /// Whether `a` is no worse than `b` by much: what a seam may be
    /// moved to to keep seams in line, and what a seam put anywhere is
    /// picked among (`is_first_not_much_worse`). `flow_width` is the
    /// width of the line `a` is on.
    pub(crate) fn is_first_not_much_worse(
        &self,
        a: &Candidate,
        b: &Candidate,
        flow_width: f32,
    ) -> bool {
        // Paint first: a painted point is never much worse, a blocked one
        // always is.
        if self.aligned() && a.central_enforcer != b.central_enforcer {
            return a.central_enforcer;
        }
        match a.paint {
            Paint::Enforced => return true,
            Paint::Blocked => return false,
            Paint::Neutral => {}
        }
        if a.paint != b.paint {
            return a.paint > b.paint;
        }
        // Lining seams up must not trade the middle of a joint for an
        // ordinary point.
        if a.central_part_joint != b.central_part_joint {
            return a.central_part_joint;
        }
        if (a.overhang > 0.0 || b.overhang > 0.0)
            && (a.overhang - b.overhang).abs() > 0.1 * flow_width
        {
            return a.overhang < b.overhang;
        }
        if a.embedded < -0.5 && b.embedded > -0.5 {
            return true;
        }
        if b.embedded < -0.5 && a.embedded > -0.5 {
            return false;
        }
        if self.setup == Seam::Random {
            return true;
        }
        if self.directional() {
            return a.position[1] + ALIGN_TOLERANCE * 5.0 > b.position[1];
        }
        let (penalty_a, penalty_b) = (self.penalty(a), self.penalty(b));
        penalty_a <= penalty_b || penalty_a - penalty_b < ALIGN_TOLERANCE
    }
}

/// The setups that go by a score and line their seams up: the aligned
/// ones, with those leant to one side of the bed, not the back
/// (`is_aligned_setup`). Only these move seams to where parts meet.
fn aligned(setup: Seam) -> bool {
    matches!(
        setup,
        Seam::Aligned | Seam::AlignedBack | Seam::AlignedFront | Seam::Left | Seam::Right
    )
}

/// The setups whose seams the reference lines up from layer to layer:
/// the aligned ones, with those leant to one side of the bed, and the
/// back (`is_aligned_setup` and `spRear`, in `init_object`).
fn lined_up(setup: Seam) -> bool {
    !matches!(setup, Seam::Nearest | Seam::Random)
}

/// The way a setup leans its seams: toward this side of the bed
/// (`aligned_penalty_direction`).
fn lean(setup: Seam) -> Option<[f32; 2]> {
    match setup {
        Seam::AlignedBack => Some([0.0, 1.0]),
        Seam::AlignedFront => Some([0.0, -1.0]),
        Seam::Left => Some([-1.0, 0.0]),
        Seam::Right => Some([1.0, 0.0]),
        Seam::Nearest | Seam::Aligned | Seam::Back | Seam::Random => None,
    }
}

/// The candidates of a layer by where they are, for finding those near a
/// place (the reference keeps a k-d tree of each layer's).
#[derive(Clone, Debug, Default)]
struct Grid {
    min: [f32; 2],
    columns: usize,
    rows: usize,
    /// Where each cell's candidates start in `items`; one more than
    /// there are cells.
    starts: Vec<u32>,
    items: Vec<u32>,
}

/// The size of a grid cell, in mm.
const CELL: f32 = 2.0;

impl Grid {
    fn new(points: &[Candidate]) -> Self {
        if points.is_empty() {
            return Self::default();
        }
        let (mut min, mut max) = ([f32::MAX; 2], [f32::MIN; 2]);
        for point in points {
            for axis in 0..2 {
                min[axis] = min[axis].min(point.position[axis]);
                max[axis] = max[axis].max(point.position[axis]);
            }
        }
        let columns = ((max[0] - min[0]) / CELL) as usize + 1;
        let rows = ((max[1] - min[1]) / CELL) as usize + 1;
        let mut grid = Self {
            min,
            columns,
            rows,
            starts: vec![0; columns * rows + 1],
            items: vec![0; points.len()],
        };
        for point in points {
            let cell = grid.cell(point.position);
            grid.starts[cell + 1] += 1;
        }
        for cell in 0..columns * rows {
            grid.starts[cell + 1] += grid.starts[cell];
        }
        let mut next = grid.starts.clone();
        for (index, point) in points.iter().enumerate() {
            let cell = grid.cell(point.position);
            grid.items[next[cell] as usize] = index as u32;
            next[cell] += 1;
        }
        grid
    }

    fn column(&self, x: f32) -> i64 {
        ((x - self.min[0]) / CELL).floor() as i64
    }

    fn row(&self, y: f32) -> i64 {
        ((y - self.min[1]) / CELL).floor() as i64
    }

    fn cell(&self, position: [f32; 3]) -> usize {
        let column = (self.column(position[0]).max(0) as usize).min(self.columns - 1);
        let row = (self.row(position[1]).max(0) as usize).min(self.rows - 1);
        row * self.columns + column
    }

    fn in_cell(&self, column: i64, row: i64) -> &[u32] {
        if column < 0 || row < 0 || column >= self.columns as i64 || row >= self.rows as i64 {
            return &[];
        }
        let cell = row as usize * self.columns + column as usize;
        &self.items[self.starts[cell] as usize..self.starts[cell + 1] as usize]
    }

    /// The candidates nearer `centre` than `reach`, in their own order
    /// (KDTreeIndirect.hpp `find_nearby_points`).
    fn nearby(&self, points: &[Candidate], centre: [f32; 3], reach: f32) -> Vec<usize> {
        let mut found = Vec::new();
        if points.is_empty() {
            return found;
        }
        let (left, right) = (
            self.column(centre[0] - reach),
            self.column(centre[0] + reach),
        );
        let (low, high) = (self.row(centre[1] - reach), self.row(centre[1] + reach));
        for row in low.max(0)..=high.min(self.rows as i64 - 1) {
            for column in left.max(0)..=right.min(self.columns as i64 - 1) {
                for &index in self.in_cell(column, row) {
                    if squared_distance(points[index as usize].position, centre) < reach * reach {
                        found.push(index as usize);
                    }
                }
            }
        }
        found.sort_unstable();
        found
    }

    /// The candidate nearest `at`, the first of those as near
    /// (`find_closest_point`).
    fn closest(&self, points: &[Candidate], at: [f32; 3]) -> Option<usize> {
        if points.is_empty() {
            return None;
        }
        let (column, row) = (self.column(at[0]), self.row(at[1]));
        let furthest = (column.abs().max((column - self.columns as i64).abs()))
            .max(row.abs().max((row - self.rows as i64).abs()))
            + 1;
        let mut best: Option<(f32, usize)> = None;
        for ring in 0..=furthest {
            if let Some((nearest, _)) = best {
                let clear = (ring - 1) as f32 * CELL;
                if clear > 0.0 && clear * clear > nearest {
                    break;
                }
            }
            for at_row in row - ring..=row + ring {
                let edge_row = (at_row - row).abs() == ring;
                let step = if edge_row { 1 } else { (2 * ring).max(1) };
                let mut at_column = column - ring;
                while at_column <= column + ring {
                    for &index in self.in_cell(at_column, at_row) {
                        let away = squared_distance(points[index as usize].position, at);
                        if best.is_none_or(|(nearest, first)| {
                            away < nearest || (away == nearest && (index as usize) < first)
                        }) {
                            best = Some((away, index as usize));
                        }
                    }
                    at_column += step;
                }
            }
        }
        best.map(|(_, index)| index)
    }
}

fn squared_distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    let (dx, dy, dz) = (a[0] - b[0], a[1] - b[1], a[2] - b[2]);
    dx * dx + dy * dy + dz * dz
}

/// The angle a closed counter-clockwise polygon turns through at each of
/// its points, between the points at least `arm` mm either side along
/// it, so that a curve cut into many short edges still reads as a curve.
/// `lengths` holds the length in mm of the edge on from each point. A
/// port of SeamPlacer.cpp `calculate_polygon_angles_at_vertices`.
fn polygon_angles(points: &[(i64, i64)], lengths: &[f32], arm: f32) -> Vec<f32> {
    let count = points.len();
    let mut result = vec![0.0; count];
    // A loop of no length has no angles.
    if count < 2 || lengths.iter().sum::<f32>() <= 0.0 {
        return result;
    }
    let next = |index: usize| (index + 1) % count;
    let previous = |index: usize| (index + count - 1) % count;
    let (mut before, mut after) = (0, 0);
    let (mut to_before, mut to_after) = (0.0f32, 0.0f32);
    // Push `before` far enough back to start with.
    while to_before < arm {
        before = previous(before);
        to_before += lengths[before];
    }
    for here in 0..count {
        // Pull `before` in as far as the arm allows.
        while to_before - lengths[before] > arm {
            to_before -= lengths[before];
            before = next(before);
        }
        // Push `after` on as far as the arm needs.
        while to_after < arm {
            to_after += lengths[after];
            after = next(after);
        }
        let (p0, p1, p2) = (points[before], points[here], points[after]);
        let (ax, ay) = ((p1.0 - p0.0) as f64, (p1.1 - p0.1) as f64);
        let (bx, by) = ((p2.0 - p1.0) as f64, (p2.1 - p1.1) as f64);
        result[here] = (ax * by - ay * bx).atan2(ax * bx + ay * by) as f32;
        to_before += lengths[here];
        to_after -= lengths[here];
    }
    result
}

impl Plan {
    /// Settles the seams of `layers`, of which `groups` says which are
    /// at one height. `settings` has an entry for each filament.
    #[cfg(test)]
    pub(crate) fn new(
        layers: &[Layer<'_>],
        groups: &[Range<usize>],
        settings: &[PrintSettings],
        scene: &SeamScene<'_>,
    ) -> Self {
        Self::timed(layers, groups, settings, scene).unwrap().0
    }

    /// [`Plan::new`], with how long measuring how visible the objects
    /// are and finding where their parts meet took.
    pub(crate) fn timed(
        layers: &[Layer<'_>],
        groups: &[Range<usize>],
        settings: &[PrintSettings],
        scene: &SeamScene<'_>,
    ) -> Result<(Self, (Duration, Duration)), GcodeError> {
        let setup = layers
            .first()
            .and_then(|layer| settings.get(layer.filament))
            .map_or(Seam::Aligned, |settings| settings.seam);
        let frames = frames_of(scene, setup);
        let outlines = if scene.outlines.len() == groups.len() {
            scene.outlines
        } else {
            &[]
        };
        // What of each object is painted to have seams or to keep them
        // off, at every position (`gather_enforcers_blockers`).
        let painted: Vec<[Option<Painted>; 2]> = (0..frames.len())
            .map(|object| {
                let Some(own) = scene.objects.get(object) else {
                    return [None, None];
                };
                let middle = [
                    frames[object].centre.x as f64 * 1e-6,
                    frames[object].centre.y as f64 * 1e-6,
                    scene.floor - own.lift,
                ];
                [own.enforcers, own.blockers].map(|triangles| {
                    Painted::new(triangles.iter().map(|corners| {
                        corners.map(|corner| {
                            std::array::from_fn(|axis| {
                                (f64::from(corner[axis]) - middle[axis]) as f32
                            })
                        })
                    }))
                })
            })
            .collect();
        // How visible each object's surface is and where its parts meet,
        // as measured ahead where it was (`measure_seams`).
        let fresh;
        let measured = match scene.measured {
            Some(measured) if measured.fits(scene, setup) => measured,
            _ => {
                fresh = measure_seams(scene, setup);
                &fresh
            }
        };
        let (seen, joints) = (&measured.seen, &measured.joints);
        let (seen_time, joints_time) = (measured.visibility_time, measured.joints_time);
        let objects = &frames;
        // By layer, then by object.
        let gathered: Vec<Vec<(LayerSeams, Vec<usize>)>> = groups
            .par_iter()
            .enumerate()
            .map(|(index, group)| {
                // What the objects' parts that place seams are where each
                // object's layer was sliced.
                let cuts = cuts_of(&layers[group.clone()], objects, scene)?;
                gather(
                    &layers[group.clone()],
                    index == 0,
                    settings,
                    objects,
                    outlines.get(index).copied(),
                    &Known {
                        seen,
                        joints,
                        painted: &painted,
                        cuts: &cuts,
                    },
                )
            })
            .collect::<Result<_, _>>()?;
        let mut plan = Self {
            frames: frames.clone(),
            objects: objects
                .iter()
                .map(|object| ObjectSeams {
                    centre: object.centre,
                    layers: Vec::with_capacity(groups.len()),
                })
                .collect(),
            walls: HashMap::new(),
            troubles: Troubles::default(),
        };
        for (index, layer) in gathered.into_iter().enumerate() {
            for (object, (seams, addresses)) in layer.into_iter().enumerate() {
                for (perimeter, address) in addresses.into_iter().enumerate() {
                    plan.walls
                        .insert((index, address), (object as u32, perimeter as u32));
                }
                plan.troubles = plan.troubles.or(seams.troubles);
                plan.objects[object].layers.push(seams);
            }
        }
        // For the nearest corner the seam is picked as the wall is
        // laid, by where the nozzle then is.
        for (object, frame) in plan.objects.iter_mut().zip(&frames) {
            let setup = frame.seam;
            if setup == Seam::Nearest {
                continue;
            }
            let comparator = Comparator::new(setup);
            object.layers.par_iter_mut().for_each(|layer| {
                for at in 0..layer.perimeters.len() {
                    let (start, end) = (layer.perimeters[at].start, layer.perimeters[at].end);
                    if setup == Seam::Random {
                        let width = layer.perimeters[at].flow_width;
                        let (seam, position) =
                            pick_random(&layer.points[start..end], width, &comparator);
                        layer.perimeters[at].seam = start + seam;
                        layer.perimeters[at].finalized = Some(position);
                    } else {
                        layer.perimeters[at].seam =
                            start + pick(&layer.points[start..end], &comparator, [0.0; 2]);
                    }
                }
            });
            if lined_up(setup) {
                seam_align::align(&mut object.layers, &comparator);
            }
        }
        // A seam a part pins stays where it is, whatever the setup and
        // wherever lining up would have it (`restore_precise_seam_positions`).
        for layer in plan.objects.iter_mut().flat_map(|own| &mut own.layers) {
            for perimeter in &mut layer.perimeters {
                if let Some(pinned) = perimeter.pinned {
                    perimeter.seam = pinned;
                    perimeter.finalized = Some(layer.points[pinned].position);
                }
            }
        }
        Ok((plan, (seen_time, joints_time)))
    }

    /// Where the outer walls of an object have their seams, a layer at a
    /// time from the bottom, but for the layers it has no wall on
    /// (SeamPlacer.cpp `plan_object_seams`).
    pub(crate) fn outer_seams(&self, object: usize) -> Vec<Vec<PlannedSeam>> {
        let Some(seams) = self.objects.get(object) else {
            return Vec::new();
        };
        (seams.layers.par_iter())
            .filter(|layer| !layer.perimeters.is_empty())
            .map(|layer| layer.planned())
            .collect()
    }

    /// Where a wall of physical layer `layer` starts: an outermost wall
    /// at its seam, a wall behind one beside the seam of the outer wall
    /// nearest it (SeamPlacer.cpp `place_seam`). `turned` says the wall
    /// is laid the other way round from its points, `nozzle` where the
    /// nozzle is, and `staggered` that a wall behind another starts on
    /// round from it (`staggered_inner_seams`). None where the layer has
    /// no outer wall to go by.
    pub(crate) fn place(
        &self,
        layer: usize,
        wall: &ExtrusionLoop,
        turned: bool,
        nozzle: Option<Point2>,
        staggered: bool,
    ) -> Option<Placed> {
        let points = &wall.polygon.points;
        let count = points.len();
        if let Some(settled) = wall.starts.filter(|start| !start.by_nozzle) {
            let (edge, start) = seam::project(points, settled.at);
            return Some(Placed {
                edge,
                start: opened_at(points, edge, start),
                unsupported: settled.unsupported,
                by_nozzle: false,
            });
        }
        let (object, perimeter) = match self.walls.get(&(layer, address(wall))) {
            Some(&(object, perimeter)) => (object as usize, perimeter as usize),
            None => {
                // Every outermost wall was planned, on the loops the
                // writer is given (thinned ahead of the plan).
                debug_assert!(
                    wall.depth > 0 || count < 3,
                    "an outermost wall the seams were not planned on",
                );
                // The perimeter nearest the loop: the search is repeated
                // until two points of the loop running find the same one,
                // "because with arachne, T-Junctions may exist and
                // sometimes the wrong perimeter was chosen".
                let object = object_of(&self.frames, *points.first()?);
                let seams = self.objects[object].layers.get(layer)?;
                let centre = self.objects[object].centre;
                let z = seams.points.first()?.position[2];
                let mut found: Option<usize> = None;
                for step in 0..count {
                    let corner = if turned { (count - step) % count } else { step };
                    let [x, y] = centred(points[corner], centre);
                    let nearest = seams.grid.closest(&seams.points, [x, y, z])?;
                    let perimeter = seams.points[nearest].perimeter as usize;
                    if found == Some(perimeter) {
                        break;
                    }
                    found = Some(perimeter);
                }
                (object, found?)
            }
        };
        let centre = self.objects[object].centre;
        let seams = &self.objects[object].layers[layer];
        let perimeter = &seams.perimeters[perimeter];
        let (seam_index, position) = match perimeter.finalized {
            Some(position) => (perimeter.seam, position),
            None => {
                let index = if self.frames[object].seam == Seam::Nearest {
                    // Before anything is laid the nozzle is taken to be
                    // at the bed's corner, as the reference takes it
                    // (GCode.cpp `set_origin` moves a last position of
                    // nought with the object's place).
                    let at = centred(nozzle.unwrap_or(Point2 { x: 0, y: 0 }), centre);
                    let candidates = &seams.points[perimeter.start..perimeter.end];
                    perimeter.start + pick(candidates, &Comparator::new(Seam::Nearest), at)
                } else {
                    perimeter.seam
                };
                (index, seams.points[index].position)
            }
        };
        let by_nozzle = perimeter.finalized.is_none() && self.frames[object].seam == Seam::Nearest;
        let candidate = &seams.points[seam_index];
        let unsupported = candidate.unsupported;
        let on_bed = |x: f32, y: f32| Point2 {
            x: (f64::from(x) / 1e-6) as i64 + centre.x,
            y: (f64::from(y) / 1e-6) as i64 + centre.y,
        };
        let seam_point = on_bed(position[0], position[1]);
        let placed = |(edge, start): (usize, Point2)| {
            Some(Placed {
                edge,
                start: opened_at(points, edge, start),
                unsupported,
                by_nozzle,
            })
        };
        if wall.depth == 0 {
            return placed(seam::project(points, seam_point));
        }

        // A wall behind another: beside the seam, at the point nearest
        // it, unless the outer wall folds inward there.
        let (mut edge, mut start) = seam::project(points, seam_point);
        let mm = |a: Point2, b: Point2| {
            (((a.x - b.x) as f64 * 1e-6).hypot((a.y - b.y) as f64 * 1e-6)) as f32
        };
        let mut depth = mm(seam_point, start);
        let beta = (candidate.angle / 2.0).cos();
        // "seam is on perimeter point": the reference sets a distance
        // squared against the depth, mm² against mm, and so does this.
        let on_point = squared_distance(position, candidate.position) < depth;
        // At a hairpin the corner is as good as straight back, and the
        // overshoot below would throw the place far off: a corner sharper
        // than about 174 degrees is taken as an outward one.
        if on_point && candidate.angle < -1e-4 && beta > 0.05 {
            // The outer wall's seam is in an inward corner: the wall
            // behind starts in its own corner, not at the foot of a
            // perpendicular on the nearer edge. The depth is overshot;
            // in an inward corner the place then snaps to the corner.
            let size = perimeter.end - perimeter.start;
            let at = seam_index - perimeter.start;
            let before = seams.points[perimeter.start + (at + size - 1) % size].position;
            let after = seams.points[perimeter.start + (at + 1) % size].position;
            let unit = |from: [f32; 3]| {
                let (dx, dy) = (
                    candidate.position[0] - from[0],
                    candidate.position[1] - from[1],
                );
                let length = (dx * dx + dy * dy).sqrt();
                if length > 0.0 {
                    [dx / length, dy / length]
                } else {
                    [dx, dy]
                }
            };
            let (from_before, from_after) = (unit(before), unit(after));
            let middle = [
                (from_before[0] + from_after[0]) * 0.5,
                (from_before[1] + from_after[1]) * 0.5,
            ];
            depth = (ROOT_TWO * f64::from(depth) / f64::from(beta)) as f32;
            let target = on_bed(
                candidate.position[0] + depth * middle[0],
                candidate.position[1] + depth * middle[1],
            );
            (edge, start) = seam::project(points, target);
        } else {
            // Elsewhere the nearest point is the place; but for the
            // walls to start on round from each other the depth wanted
            // is the one square to the wall, which at an outward corner
            // is less than the distance to the nearest point.
            depth = (f64::from(depth * beta) / ROOT_TWO) as f32;
        }
        if staggered && wall.length_mm() > 0.0 {
            // "fix depth, it is sometimes strongly underestimated"
            let depth = (wall.flow.width as f32).max(depth);
            // Whole times round end where they started.
            let depth = depth % (wall.length_mm() as f32);
            (edge, start) = seam::advance(points, edge, start, f64::from(depth) / 1e-6, turned);
        }
        placed((edge, start))
    }
}

/// Where a loop is opened for a start on one of its edges: at one of its own
/// points where that is within 1.5 microns of it
/// (`ExtrusionLoop::split_at_vertex`: "Because the G-code export has 1um
/// resolution, don't generate segments shorter than 1.5 microns").
fn opened_at(points: &[Point2], edge: usize, start: Point2) -> Point2 {
    let apart = |corner: Point2| ((corner.x - start.x) as f64).hypot((corner.y - start.y) as f64);
    let ends = [points[edge], points[(edge + 1) % points.len()]];
    let nearer = if apart(ends[0]) <= apart(ends[1]) {
        ends[0]
    } else {
        ends[1]
    };
    if apart(nearer) < 1500.0 {
        nearer
    } else {
        start
    }
}

/// A point of the bed from an object's middle, in mm, as the reference
/// holds a candidate's place.
fn centred(point: Point2, centre: Point2) -> [f32; 2] {
    [
        ((point.x - centre.x) as f64 * 1e-6) as f32,
        ((point.y - centre.y) as f64 * 1e-6) as f32,
    ]
}

/// The object a point is of: of those whose bounds hold it the one with
/// the smallest bounds, so an object stood inside another's outline is
/// told from it; else the one whose bounds are nearest.
fn object_of(objects: &[Frame], point: Point2) -> usize {
    let off = |object: &Frame| {
        let dx = (object.min.x - point.x).max(point.x - object.max.x).max(0);
        let dy = (object.min.y - point.y).max(point.y - object.max.y).max(0);
        (dx as f64).hypot(dy as f64)
    };
    let area = |object: &Frame| {
        (object.max.x - object.min.x) as f64 * (object.max.y - object.min.y) as f64
    };
    (0..objects.len())
        .min_by(|&a, &b| {
            (off(&objects[a]), area(&objects[a]))
                .partial_cmp(&(off(&objects[b]), area(&objects[b])))
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.cmp(&b))
        })
        .unwrap_or(0)
}

/// Which of a wall's points the reference's loop starts at: the one
/// after its lowest point, going round the way the wall is held (of
/// several as low in a row, after the last). Its walls come out of its
/// clipping library (Clipper, `Clipper::BuildResult`), which sweeps a
/// polygon from the top down and lists it from the right-hand side of
/// where it closes at the bottom, so that the lowest point comes last;
/// the library this engine clips with starts a polygon elsewhere. The
/// first point matters wherever points are as good as each other, of
/// which the first is taken: on a box every corner is.
fn first_point(points: &[Point2]) -> usize {
    let count = points.len();
    let lowest = points.iter().map(|point| point.y).min().unwrap_or(0);
    let last_of_run = (0..count)
        .filter(|&at| points[at].y == lowest && points[(at + 1) % count].y != lowest)
        // Of several such runs, the one furthest right.
        .max_by_key(|&at| (points[at].x, std::cmp::Reverse(at)));
    last_of_run.map_or(0, |at| (at + 1) % count)
}

/// The best of a wall's candidates, the first of those as good
/// (`pick_seam_point`, `pick_nearest_seam_point_index`).
fn pick(candidates: &[Candidate], comparator: &Comparator, preferred: [f32; 2]) -> usize {
    let mut seam = 0;
    for index in 0..candidates.len() {
        if comparator.is_first_better(&candidates[index], &candidates[seam], preferred) {
            seam = index;
        }
    }
    seam
}

/// A point somewhere along an outer wall, by a figure made from the
/// wall's first point: the same for the same wall, and scattered from
/// layer to layer. Only the stretches that set off from points about as
/// good as the best are picked among, which leaves out those over a
/// steep overhang. Gives the candidate the stretch sets off from and the
/// place. A port of `pick_random_seam_point`, in single precision as it
/// is there.
fn pick_random(
    candidates: &[Candidate],
    flow_width: f32,
    comparator: &Comparator,
) -> (usize, [f32; 3]) {
    let [x, y, z] = candidates[0].position;
    // The three products are summed as the reference's vector library
    // sums them (Eigen's `dot`: the first to the sum of the other two).
    let mut rand = ((x * 12.9898 + (y * 78.233 + z * 133.3333)).sin() * 43_758.547).abs();
    rand -= rand.trunc();
    let count = candidates.len();
    // The points as good as the best met so far, each with the stretch
    // on to the next point: its length and which way it goes.
    let mut example = 0;
    let mut viable: Vec<(usize, f32, [f32; 2])> = Vec::new();
    for index in 0..count {
        let (here, best) = (&candidates[index], &candidates[example]);
        let worse = comparator.is_first_not_much_worse(best, here, flow_width);
        let similar = worse && comparator.is_first_not_much_worse(here, best, flow_width);
        if !similar && worse {
            continue;
        }
        if !similar {
            example = index;
            viable.clear();
        }
        let next = candidates[(index + 1) % count].position;
        let (dx, dy) = (next[0] - here.position[0], next[1] - here.position[1]);
        viable.push((index, (dx * dx + dy * dy).sqrt(), [dx, dy]));
    }
    let mut picked = viable.iter().map(|edge| edge.1).sum::<f32>() * rand;
    let mut at = 0;
    while at + 1 < viable.len() && picked - viable[at].1 > 0.0 {
        picked -= viable[at].1;
        at += 1;
    }
    let (index, length, [dx, dy]) = viable[at];
    let from = candidates[index].position;
    if length <= 0.0 {
        return (index, from);
    }
    (
        index,
        [
            from[0] + dx / length * picked,
            from[1] + dy / length * picked,
            from[2],
        ],
    )
}

/// Whether there is a good seam on a layer near `projected`, the place
/// of a seam on the layer next to it: the candidate nearest it, or the
/// best of those within `reach`, if that is no worse by much than the
/// seam of the wall it is on. Gives the candidate. A port of
/// `SeamPlacer::find_next_seam_in_layer`.
pub(crate) fn find_next_seam_in_layer(
    layer: &LayerSeams,
    projected: [f32; 3],
    reach: f32,
    comparator: &Comparator,
) -> Option<usize> {
    let nearby = layer.grid.nearby(&layer.points, projected, reach);
    let (mut best, mut nearest) = (*nearby.first()?, *nearby.first()?);
    let settled = |index: usize| {
        layer.perimeters[layer.points[index].perimeter as usize]
            .finalized
            .is_some()
    };
    let preferred = [projected[0], projected[1]];
    for &index in &nearby {
        let point = &layer.points[index];
        // Skip the walls whose seams are settled; try to find one that
        // is not.
        if settled(index) {
            continue;
        }
        if comparator.is_first_better(point, &layer.points[best], preferred) || settled(best) {
            best = index;
        }
        if squared_distance(point.position, projected)
            < squared_distance(layer.points[nearest].position, projected)
            || settled(nearest)
        {
            nearest = index;
        }
    }
    if settled(nearest) {
        return None;
    }
    let perimeter = &layer.perimeters[layer.points[nearest].perimeter as usize];
    let own = &layer.points[perimeter.seam];
    // Painted seams, then joints, are followed from layer to layer: the
    // seam of the wall, where it is the middle of a painted stretch or of
    // a joint near enough.
    if (own.central_enforcer || own.central_part_joint)
        && squared_distance(own.position, projected) < (3.0 * reach) * (3.0 * reach)
    {
        return Some(perimeter.seam);
    }
    // First the nearest, then the best nearby.
    if comparator.is_first_not_much_worse(&layer.points[nearest], own, perimeter.flow_width) {
        return Some(nearest);
    }
    let width = layer.perimeters[layer.points[best].perimeter as usize].flow_width;
    comparator
        .is_first_not_much_worse(&layer.points[best], own, width)
        .then_some(best)
}

/// The objects as seams are reckoned by: each one's bounds and middle;
/// with none, everything is one object measured from the bed's corner.
/// `setup` is where seams go on an object that does not say.
fn frames_of(scene: &SeamScene<'_>, setup: Seam) -> Vec<Frame> {
    let mut frames: Vec<Frame> = (scene.objects.iter())
        .map(|object| Frame {
            min: object.min,
            max: object.max,
            centre: object.centre,
            seam: object.seam.unwrap_or(setup),
            part_joints: object.part_joints.unwrap_or(scene.part_joints),
        })
        .collect();
    if frames.is_empty() {
        let corner = Point2 { x: 0, y: 0 };
        frames.push(Frame {
            min: corner,
            max: corner,
            centre: corner,
            seam: setup,
            part_joints: scene.part_joints,
        });
    }
    frames
}

/// How visible each object's surface is and where its parts meet, which
/// the seams of a setup go by: worked out from the meshes alone, so that
/// it can be done before the layers are, beside slicing them.
#[derive(Clone, Debug)]
pub struct SeamMeasures {
    /// What each object was measured for: where its seams go, and
    /// whether they are moved to where its parts meet.
    setups: Vec<(Seam, bool)>,
    seen: Vec<Option<Visibility>>,
    joints: Vec<Option<Joints>>,
    visibility_time: Duration,
    joints_time: Duration,
}

impl SeamMeasures {
    /// Whether these were measured for `scene` (as far as can be told:
    /// its objects are taken to be those measured) with `setup`.
    fn fits(&self, scene: &SeamScene<'_>, setup: Seam) -> bool {
        self.setups == setups_of(&frames_of(scene, setup))
    }
}

/// Where each object's seams go, and whether to where its parts meet.
fn setups_of(frames: &[Frame]) -> Vec<(Seam, bool)> {
    (frames.iter())
        .map(|frame| (frame.seam, frame.part_joints))
        .collect()
}

/// Measures the objects of `scene` for their seams, which go by `setup`
/// where an object does not say: how visible
/// each one's surface is, for the setups that go by it (the reference
/// measures it for the aligned ones and for the nearest corner,
/// `init_object`); and where each object's parts meet, only with
/// `seam_prefer_part_joints` and an aligned setup. The two are worked
/// out side by side, and each object beside the others.
pub fn measure_seams(scene: &SeamScene<'_>, setup: Seam) -> SeamMeasures {
    let frames = frames_of(scene, setup);
    let ((seen, visibility_time), (joints, joints_time)) = rayon::join(
        || {
            let started = Instant::now();
            let seen: Vec<Option<Visibility>> = (0..frames.len())
                .into_par_iter()
                .map(|object| {
                    let own = scene.objects.get(object)?;
                    let (mesh, lift) = (own.mesh?, own.lift);
                    let setup = frames[object].seam;
                    matches!(setup, Seam::Back | Seam::Random).not().then(|| {
                        visibility(&mesh, frames[object].centre, scene.floor - lift, setup)
                    })
                })
                .collect();
            (seen, started.elapsed())
        },
        || {
            let started = Instant::now();
            let joints: Vec<Option<Joints>> = (0..frames.len())
                .into_par_iter()
                .map(|object| {
                    let frame = &frames[object];
                    (frame.part_joints && aligned(frame.seam))
                        .then(|| part_joints_of(scene, object, frame.centre))
                        .flatten()
                })
                .collect();
            (joints, started.elapsed())
        },
    );
    SeamMeasures {
        setups: setups_of(&frames),
        seen,
        joints,
        visibility_time,
        joints_time,
    }
}

/// Where the parts of object `object` meet each other, or meet another
/// object stood against it, in the object's own coordinates (from
/// `centre`, and the bed): `gather_part_joints`. None where nothing meets.
fn part_joints_of(scene: &SeamScene<'_>, object: usize, centre: Point2) -> Option<Joints> {
    let own = scene.objects.get(object)?;
    if own.parts.is_empty() {
        return None;
    }
    // An object beside it stands on the same floor, lifted by its own raft.
    let middle = |lift: f64| {
        [
            centre.x as f64 * 1e-6,
            centre.y as f64 * 1e-6,
            scene.floor - lift,
        ]
    };
    let body = |part: &SeamPart<'_>, own: bool, middle: [f64; 3]| JointBody {
        mesh: Triangles {
            vertices: (part.vertices.iter())
                .map(|vertex| {
                    std::array::from_fn(|axis| (f64::from(vertex[axis]) - middle[axis]) as f32)
                })
                .collect(),
            indices: part.triangles.to_vec(),
        },
        own,
    };
    let mut parts: Vec<(&SeamPart<'_>, bool, f64)> =
        (own.parts.iter().map(|part| (part, true, own.lift))).collect();
    if own.alone {
        // Other objects whose bounds come near this one's; the finder
        // looks closer.
        let near = |other: &SeamObject<'_>| {
            let margin = 1_000_000;
            other.min.x <= own.max.x + margin
                && own.min.x <= other.max.x + margin
                && other.min.y <= own.max.y + margin
                && own.min.y <= other.max.y + margin
        };
        for (_, other) in
            (scene.objects.iter().enumerate()).filter(|(at, other)| *at != object && near(other))
        {
            parts.extend((other.parts.iter()).map(|part| (part, false, other.lift)));
        }
    }
    // A part alone meets nothing.
    if parts.len() < 2 {
        return None;
    }
    let bodies: Vec<JointBody> = (parts.par_iter())
        .map(|&(part, own, lift)| body(part, own, middle(lift)))
        .collect();
    part_joints(&bodies)
}

/// How visible an object's surface is: its mesh brought to the object's
/// own coordinates, as the reference holds it, and measured
/// (`compute_global_occlusion`).
fn visibility(mesh: &SeamMesh<'_>, centre: Point2, floor: f64, setup: Seam) -> Visibility {
    let middle = [centre.x as f64 * 1e-6, centre.y as f64 * 1e-6, floor];
    let triangles = Triangles {
        vertices: (mesh.vertices.iter())
            .map(|vertex| {
                std::array::from_fn(|axis| (f64::from(vertex[axis]) - middle[axis]) as f32)
            })
            .collect(),
        indices: mesh.triangles.to_vec(),
    };
    let negative_from = mesh.negative_from.min(triangles.indices.len());
    let toward = lean(setup).map(|[x, y]| [x, y, 0.0]);
    Visibility::new(&triangles, negative_from, toward)
}

/// How far apart the places put along an edge near a joint are, in mm
/// (`enforcer_oversampling_distance`).
const OVERSAMPLING: f32 = 0.2;
/// A corner this sharp is a corner a seam keeps to, in radians
/// (`sharp_angle_snapping_threshold`).
const SHARP: f32 = 55.0 * std::f32::consts::PI / 180.0;

fn add3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale3(a: [f32; 3], by: f32) -> [f32; 3] {
    [a[0] * by, a[1] * by, a[2] * by]
}

fn length3(a: [f32; 3]) -> f32 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

/// Marks the point of a wall's longest stretch painted to have its seam
/// that the seam is to go to: of its sharp corners the middle one, else
/// its middle point; nothing where the whole wall is painted or none of
/// it is. A port of the end of `process_perimeter_polygon`.
fn mark_central_enforcer(points: &mut [Candidate]) {
    let count = points.len();
    let enforced = |at: usize| points[at].paint == Paint::Enforced;
    if count == 0 || !(0..count).any(enforced) {
        return;
    }
    let next = |at: usize| (at + 1) % count;
    // Where each stretch starts and where it ends (the point after it).
    let mut bounds = Vec::new();
    for at in 0..count {
        if enforced(at) != enforced(next(at)) {
            bounds.push(next(at));
        }
    }
    if bounds.is_empty() {
        return;
    }
    // The first bound an end: it is put last, and the pairs taken from
    // the second.
    let from = if enforced(bounds[0]) {
        0
    } else {
        bounds.push(bounds[0]);
        1
    };
    let length = |(first, second): (usize, usize)| {
        if second < first {
            count - (first - second)
        } else {
            second - first
        }
    };
    let mut longest = (0, 0);
    for &[first, second] in bounds[from..].as_chunks::<2>().0 {
        if length(longest) < length((first, second)) {
            longest = (first, second);
        }
    }
    let (mut viable, mut sharp) = (Vec::new(), Vec::new());
    let mut at = longest.0;
    while at != longest.1 {
        viable.push(at);
        if points[at].angle.abs() > SHARP {
            sharp.push(at);
        }
        at = next(at);
    }
    let centre = if sharp.is_empty() {
        viable[viable.len() / 2]
    } else {
        sharp[sharp.len() / 2]
    };
    points[centre].central_enforcer = true;
}

/// Marks the middle of every run of joint points round one wall: a point
/// hidden inside the print if the run has any (a joint between two
/// materials), else a sharp corner that folds inward (where parts that
/// pass into each other meet), else the middle by length. A point that
/// hangs out is not on a run, and splits one. A wall on a joint all the
/// way round (a part standing on another, cut through by the layer) has
/// no run and gets nothing. A port of `mark_part_joint_centers`.
fn mark_part_joint_centres(points: &mut [Candidate]) {
    let count = points.len();
    if count < 3 {
        return;
    }
    let eligible = |point: &Candidate| {
        point.part_joint && point.paint != Paint::Blocked && point.overhang <= 0.0
    };
    // Set out where a run starts, so that no run wraps round the end.
    let Some(first) = (0..count)
        .find(|&at| eligible(&points[at]) && !eligible(&points[(at + count - 1) % count]))
    else {
        return;
    };
    let centre = |run: &[usize]| {
        let mut preferred: Vec<usize> = (run.iter().copied())
            .filter(|&at| points[at].embedded < -0.5)
            .collect();
        if preferred.is_empty() {
            preferred = (run.iter().copied())
                .filter(|&at| points[at].angle < -SHARP)
                .collect();
        }
        if !preferred.is_empty() {
            return preferred[preferred.len() / 2];
        }
        let step =
            |pair: &[usize]| length3(sub3(points[pair[1]].position, points[pair[0]].position));
        let total: f32 = run.windows(2).map(step).sum();
        let mut walked = 0.0;
        for pair in run.windows(2) {
            walked += step(pair);
            if walked >= 0.5 * total {
                return pair[1];
            }
        }
        run[0]
    };
    let mut run: Vec<usize> = Vec::new();
    let mut middles = Vec::new();
    for step in 0..=count {
        let at = (first + step) % count;
        if step < count && eligible(&points[at]) {
            run.push(at);
        } else if !run.is_empty() {
            middles.push(centre(&run));
            run.clear();
        }
    }
    for middle in middles {
        points[middle].central_part_joint = true;
    }
}

/// What is known of each object's surface: how visible each place on it
/// is, and where its parts meet.
#[derive(Clone, Copy)]
struct Known<'a> {
    seen: &'a [Option<Visibility>],
    joints: &'a [Option<Joints>],
    /// The triangles painted to have seams, then those painted to keep
    /// them off.
    painted: &'a [[Option<Painted>; 2]],
    /// What of each object's parts that place seams is at this layer's
    /// height; none for an object without any.
    cuts: &'a [Option<Cuts>],
}

/// [`Known::cuts`] of one physical layer.
fn cuts_of(
    parts: &[Layer<'_>],
    objects: &[Frame],
    scene: &SeamScene<'_>,
) -> Result<Vec<Option<Cuts>>, GcodeError> {
    let mut cuts: Vec<Option<Cuts>> = objects.iter().map(|_| None).collect();
    if scene.objects.iter().all(|object| object.helpers.is_empty()) {
        return Ok(cuts);
    }
    for part in parts {
        for wall in part.loops.iter().filter(|wall| wall.depth == 0) {
            let Some(first) = wall.polygon.points.first() else {
                continue;
            };
            let at = object_of(objects, *first);
            let Some(own) = scene.objects.get(at) else {
                continue;
            };
            if cuts[at].is_none() && !own.helpers.is_empty() {
                let z = part.z - wall.flow.height / 2.0;
                let floor = scene.floor - own.lift;
                cuts[at] = Some(Cuts::at(own.helpers, objects[at].centre, floor, z)?);
            }
        }
    }
    Ok(cuts)
}

/// The candidates of one physical layer, object by object, each with
/// the addresses of the walls its perimeters are.
fn gather(
    parts: &[Layer<'_>],
    first: bool,
    settings: &[PrintSettings],
    objects: &[Frame],
    outline: Option<&[ExPolygon]>,
    known: &Known<'_>,
) -> Result<Vec<(LayerSeams, Vec<usize>)>, GcodeError> {
    let Known {
        seen,
        joints,
        painted,
        cuts,
    } = *known;
    let mut found: Vec<(LayerSeams, Vec<usize>)> = objects
        .iter()
        .map(|_| (LayerSeams::default(), Vec::new()))
        .collect();
    let Some(layer) = parts.first() else {
        return Ok(found);
    };
    let outer = |wall: &&ExtrusionLoop| wall.depth == 0 && wall.polygon.points.len() >= 3;
    // Which object each outer wall is of, and in how many materials
    // each object is walled on this layer.
    let owners: Vec<Vec<usize>> = parts
        .iter()
        .map(|part| {
            (part.loops.iter().filter(outer))
                .map(|wall| object_of(objects, wall.polygon.points[0]))
                .collect()
        })
        .collect();
    let mut materials = vec![0; objects.len()];
    for owned in &owners {
        for (object, count) in materials.iter_mut().enumerate() {
            *count += usize::from(owned.contains(&object));
        }
    }
    // Any distance will do for the grids: the distance asked for is exact.
    let below = (!first).then(|| Below::new(layer.below, 1.0)).flatten();
    let own = (materials.iter().any(|count| *count > 1))
        .then(|| outline.and_then(|outline| Below::new(outline, 1.0)))
        .flatten();
    for (part, owned) in parts.iter().zip(&owners) {
        // The reference takes a loop for an outer wall by its kind or
        // by its being the outermost (`extract_perimeter_polygons`).
        for (wall, &object) in part.loops.iter().filter(outer).zip(owned) {
            let points = &wall.polygon.points;
            let centre = objects[object].centre;
            let (seams, addresses) = &mut found[object];
            // The wall's own height is its object's layer's; the plate's
            // may be a part of it, where objects differ in layer height.
            let height = wall.flow.height;
            let bottom = part.z - height;
            // The height the object's layer was sliced at.
            let z = (part.z - height / 2.0) as f32;
            if seams.perimeters.is_empty() {
                (seams.bottom, seams.top) = (bottom, part.z);
            } else {
                (seams.bottom, seams.top) = (seams.bottom.min(bottom), seams.top.max(part.z));
            }
            let flow_width = wall.flow.width as f32;
            let start = seams.points.len();
            let count = points.len();
            // Counter-clockwise from the loop's first point
            // (`process_perimeter_polygon`: `make_counter_clockwise`,
            // which turns a hole's points about).
            let first = first_point(points);
            let order: Vec<usize> = (0..count)
                .map(|step| {
                    if wall.is_hole {
                        (first + count - step) % count
                    } else {
                        (first + step) % count
                    }
                })
                .collect();
            let mut ring: Vec<(i64, i64)> = (order.iter())
                .map(|&corner| (points[corner].x - centre.x, points[corner].y - centre.y))
                .collect();
            // Parts that place seams give the wall points of its own.
            let mut settled = Settled::default();
            if let Some(cuts) = &cuts[object] {
                let mut wall = ring.iter().map(|&(x, y)| Point2 { x, y }).collect();
                settled = settle(&mut wall, cuts)?;
                seams.troubles = seams.troubles.or(cuts.troubles()).or(settled.troubles);
                ring = wall.iter().map(|at| (at.x, at.y)).collect();
            }
            let count = ring.len();
            let lengths: Vec<f32> = (0..count)
                .map(|at| {
                    let (a, b) = (ring[at], ring[(at + 1) % count]);
                    (((a.0 - b.0) as f64 * 1e-6).hypot((a.1 - b.1) as f64 * 1e-6)) as f32
                })
                .collect();
            let arm = settings
                .get(part.filament)
                .map_or(0.5, |settings| settings.nozzle_diameter as f32);
            let angles = polygon_angles(&ring, &lengths, arm);
            // Where the object's parts meet, a point is on the joint
            // within a line's width and half the joints' spacing of it
            // (`part_joint_radius`).
            let joints = joints[object].as_ref();
            let [enforcers, blockers] = &painted[object];
            let joint_radius =
                joints.map_or(0.0, |joints| flow_width.max(0.4) + 0.5 * joints.spacing());
            // The places, each with the point of the wall it is on or
            // after, and the angle there: every point of the wall, and
            // along an edge near a joint, which usually crosses a long
            // edge far from its ends, a place every fifth of a mm
            // (`process_perimeter_polygon`, which oversamples such an
            // edge as it does one near painted seams).
            let place = |(x, y): (i64, i64)| {
                let [x, y] = [x, y].map(|at| (at as f64 * 1e-6) as f32);
                [x, y, z]
            };
            let corners: Vec<[f32; 3]> = ring.iter().map(|&at| place(at)).collect();
            let mut places: Vec<([f32; 3], usize, f32)> = Vec::with_capacity(count);
            for (at, &position) in corners.iter().enumerate() {
                // A hole was turned about to be measured.
                let angle = if wall.is_hole {
                    -angles[at]
                } else {
                    angles[at]
                };
                places.push((position, at, angle));
                if joints.is_some() || enforcers.is_some() {
                    let next = corners[(at + 1) % count];
                    let to_next = sub3(next, position);
                    let distance = length3(to_next);
                    let middle = scale3(add3(position, next), 0.5);
                    // Near paint that wants the seam, or a joint.
                    let near_paint = enforcers
                        .as_ref()
                        .is_some_and(|paint| paint.within(position, distance));
                    let near_joint = joints
                        .is_some_and(|joints| joints.near(middle, 0.5 * distance + joint_radius));
                    if near_paint || near_joint {
                        let unit = to_next.map(|c| c / distance);
                        let mut step = OVERSAMPLING;
                        while step < distance {
                            places.push((add3(position, scale3(unit, step)), at, 0.0));
                            step += OVERSAMPLING;
                        }
                    }
                }
            }
            for &(position, at, angle) in &places {
                let [x, y, _] = position;
                let on_bed = (
                    f64::from(x) + centre.x as f64 * 1e-6,
                    f64::from(y) + centre.y as f64 * 1e-6,
                );
                // With nothing known of the layer beneath (the first
                // layer, or a layer given no outline to measure by)
                // nothing hangs out, and nothing is known to rest.
                let (mut overhang, mut unsupported, mut embedded) = (0.0, f32::INFINITY, 0.0);
                if let Some(below) = &below {
                    // `calculate_overhangs_and_layer_embedding`, in the
                    // precision it is worked out in there.
                    let distance = below.distance(on_bed.0, on_bed.1);
                    overhang = ((distance + f64::from(0.65 * flow_width)
                        - f64::from(OVERHANG_ANGLE.tan()) * height)
                        as f32)
                        .max(0.0);
                    unsupported = (distance + f64::from(0.4 * flow_width)) as f32;
                }
                if let Some(own) = own.as_ref().filter(|_| materials[object] > 1) {
                    embedded =
                        (own.distance(on_bed.0, on_bed.1) + f64::from(0.65 * flow_width)) as f32;
                }
                // How visible the part's surface is here. With nothing
                // known of the part's surface, a setup that leans to one
                // side of the bed is leant by which way the wall faces:
                // the reference adds as much to the visibility of each
                // sample of the surface, by the way the surface faces
                // (`raycast_visibility`).
                let visibility = match &seen[object] {
                    Some(seen) => seen.at([x, y, z]),
                    None => lean(objects[object].seam).map_or(0.0, |toward| {
                        let (before, after) =
                            (ring[(at + count - 1) % count], ring[(at + 1) % count]);
                        let (dx, dy) = ((after.0 - before.0) as f32, (after.1 - before.1) as f32);
                        let length = (dx * dx + dy * dy).sqrt();
                        // To the right of the way round is out of the
                        // material, round a hole to the left.
                        let side = if wall.is_hole { -1.0 } else { 1.0 };
                        let normal = if length > 0.0 {
                            [side * dy / length, -side * dx / length]
                        } else {
                            [0.0, 0.0]
                        };
                        let facing = -(normal[0] * toward[0] + normal[1] * toward[1]);
                        ((facing + 1.2) * 0.5).clamp(0.0, 1.0)
                    }),
                };
                // Painted for the seam within a line's width; a blocker
                // there outweighs an enforcer.
                let near = |paint: &Option<Painted>| {
                    paint
                        .as_ref()
                        .is_some_and(|paint| paint.within(position, flow_width))
                };
                let paint = if near(blockers) {
                    Paint::Blocked
                } else if near(enforcers) {
                    Paint::Enforced
                } else {
                    Paint::Neutral
                };
                seams.points.push(Candidate {
                    position,
                    perimeter: seams.perimeters.len() as u32,
                    angle,
                    visibility,
                    overhang,
                    unsupported,
                    embedded,
                    part_joint: joints.is_some_and(|joints| joints.near(position, joint_radius)),
                    central_part_joint: false,
                    paint,
                    central_enforcer: false,
                });
            }
            // What the parts say of a stretch goes over what is painted, and
            // a place pinned over everything
            // (`apply_weak_modifiers_to_perimeter`).
            let laid = &mut seams.points[start..];
            for hint in &settled.hints {
                let said = match hint.kind {
                    PreciseSeam::Enforced => Paint::Enforced,
                    PreciseSeam::Blocked => Paint::Blocked,
                    _ => Paint::Neutral,
                };
                let is = |at: usize, end: Point2| laid[at].position == place((end.x, end.y));
                for at in within(laid.len(), hint, is) {
                    laid[at].paint = said;
                }
            }
            mark_central_enforcer(laid);
            let pinned = settled.pinned.and_then(|pinned| {
                let pinned = place((pinned.x, pinned.y));
                let at = laid.iter().position(|point| point.position == pinned)?;
                for (index, point) in laid.iter_mut().enumerate() {
                    point.paint = if index == at {
                        Paint::Enforced
                    } else {
                        Paint::Blocked
                    };
                    point.central_enforcer = index == at;
                }
                Some(start + at)
            });
            if joints.is_some() {
                mark_part_joint_centres(&mut seams.points[start..]);
            }
            seams.perimeters.push(Perimeter {
                start,
                end: seams.points.len(),
                seam: start,
                flow_width,
                finalized: None,
                pinned,
            });
            addresses.push(address(wall));
        }
    }
    for (seams, _) in &mut found {
        seams.grid = Grid::new(&seams.points);
    }
    Ok(found)
}

#[cfg(test)]
#[path = "seam_plan_tests.rs"]
pub(crate) mod tests;
