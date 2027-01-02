//! Turns each layer's walls and fill into G-code: the order things are
//! printed in, where each wall starts, the travel between them, retraction,
//! wipe and lift, fan and acceleration, how much filament every move
//! pushes, and how much a short layer is slowed so it can cool.
//!
//! With a printer profile, the machine's own start, end and layer-change
//! G-code is expanded from its templates and the output is meant to print.
//! It has not been run on a printer. Without a profile a generic preamble
//! stands in and the output is only good for viewing.
//!
//! Not done: progress (`M73`) as the reference places it.

/// Arc fitting, which Bambu's prime tower (edge-tower `type1`) fits its
/// walls with as well.
mod absolute;
mod ace_purge;
mod adaptive;
pub mod arc;
mod avoid;
mod bambu_tower;
mod bambu_vars;
mod block_fans;
pub mod calib;
mod calib_draw;
mod changes_left;
mod circle;
mod clock;
mod contour;
mod cooling;
mod curled;
mod decimals;
mod even;
mod fan_mover;
mod fans;
mod file_vars;
mod flow_table;
mod flush;
pub mod hanging;
mod height;
mod inside;
mod labels;
mod layer_spread;
mod layer_time;
mod overhang;
mod overhang_ramp;
mod pause;
mod pre_heating;
mod precise_seam;
mod priming;
mod print_mode;
mod scarf;
mod seam;
mod seam_align;
mod seam_pieces;
mod seam_plan;
mod seam_tree;
mod settings;
mod shared_pass;
mod simplify;
mod small_area;
mod smoothing;
mod spiral_vase;
mod swap;
mod timelapse;
mod timing;
mod together;
pub mod tower_cool;
mod tower_interface;
mod tower_wait;
mod two_nozzles;
mod unsupported;
mod vibration;
mod wipe;

use file_vars::Keep;
use std::{
    collections::HashMap,
    f64::consts::{PI, TAU},
    io::{self, Write},
    ops::Range,
    time::{Duration, Instant},
};

use cooling::{Cooled, Slowdown};
use edge_avoid::Kind;
use edge_config::FloatOrPercent;
use edge_extrusion::tower_marks::{LAST_LOOP, PACE_END, PACE_START};
use edge_extrusion::{
    Brick, ExtrusionLoop, ExtrusionPath, Flow, Landing, Role, SwapMove, TowerStroke, WallStart,
};
use edge_geom::{ExPolygon, Point2, scaled, unscaled};
use edge_template::{TemplateError, Value, Variables, stream_double};
use rayon::prelude::*;
use timing::{Timed, Timing};

pub use adaptive::{AdaptiveAdvance, AdvanceModel};
pub use bambu_tower::{Cools, TowerRamming, TowerRunIn, TowerVisit};
pub use calib::{
    AdvanceFirmware, Calibration, CalibrationKind, Corner, JerkForm, ShaperFirmware, StringingGrid,
};
pub use calib_draw::{HANDLE_SIZE as PA_HANDLE_SIZE, PaLine, PaPattern, Pen, pa_pattern};
pub use contour::Contours;
pub use edge_avoid::{Detour, Slices};
pub use even::{ConsistentLayerTime, Evened, Wait};
pub use fan_mover::FanTiming;
pub use flow_table::FlowTable;
pub use labels::label_outline;
pub use layer_time::{LayerTimeMode, LayerTimes};
pub use overhang::Beneath;
pub use overhang_ramp::Asked as OverhangRamp;
pub use pre_heating::PreHeating;
pub use precise_seam::{PreciseSeam, SeamHelper, Troubles as SeamTroubles};
pub use priming::{PrimedFilament, PrimedRam, Priming};
pub use scarf::{Scarf, ScarfSeam};
pub use seam::Seam;
pub use seam_plan::{
    PlannedSeam, SeamMeasures, SeamMesh, SeamObject, SeamPart, SeamScene, measure_seams,
};
pub use settings::{
    AccelerationForm, FinalPurge, Labelling, Lift, LiftOver, NozzleMap, ObjectCooling, ObjectLabel,
    ObjectRound, ObjectRun, OverAirWidth, OverhangFan, OwnLayers, OwnTower, Plate, PrintSettings,
    PurgeDrop, PutAway, Timelapse, TowerInterface, WallDirection, WallOrder, gcode_template,
    own_speed_limit,
};
pub use shared_pass::Pass;
pub use small_area::ShareCurve;
pub use smoothing::RateSmoothing;
pub use spiral_vase::Spiral;

#[derive(Debug, thiserror::Error)]
pub enum GcodeError {
    #[error(transparent)]
    Io(io::Error),
    /// The printer asks for something this engine does not do yet.
    #[error("{0}; no G-code was written")]
    Unsupported(String),
    /// The print uses a filament no settings were given for.
    #[error("filament {filament} is used but settings were given for {given}")]
    NoSettings { filament: usize, given: usize },
    /// A G-code template from the profile could not be filled in.
    #[error("{name}, {source}")]
    Template {
        /// The setting holding the template.
        name: &'static str,
        #[source]
        source: TemplateError,
    },
    /// An arc fitted to a path bulges past the edge of the bed, though
    /// the path's own points are on it.
    #[error(
        "an arc reaches from {:.3} x {:.3} to {:.3} x {:.3} mm, off the bed, which runs from \
         {} x {} to {} x {} mm; no G-code was written",
        reach[0], reach[1], reach[2], reach[3], bed[0], bed[1], bed[2], bed[3]
    )]
    OffBed {
        /// The box round the arc in mm: min x, min y, max x, max y.
        reach: [f64; 4],
        bed: [f64; 4],
    },
}

/// An error of the writer's own handed on as one of writing (a template
/// run in the middle of a line) comes out as what it is.
impl From<io::Error> for GcodeError {
    fn from(error: io::Error) -> Self {
        error.downcast::<Self>().unwrap_or_else(Self::Io)
    }
}

/// What the parts that place seams could not be worked out for.
fn helper_error(error: edge_clip::ClipError) -> GcodeError {
    GcodeError::Unsupported(format!(
        "a Precise Seam part could not be followed ({error})"
    ))
}

/// What the timelapse photo's spot picker could not work out.
fn spot_error(error: edge_clip::ClipError) -> GcodeError {
    GcodeError::Unsupported(format!(
        "time_lapse_gcode: the safe spot for the timelapse photo could not be worked out ({error})"
    ))
}

/// A filament rammed on the prime tower before its tool is put away
/// (WipeTower2.cpp `toolchange_Unload`).
#[derive(Clone, Copy, Debug)]
pub struct Ram<'a> {
    pub lines: &'a [ExtrusionPath],
    /// How fast they are laid, in mm a second.
    pub speed: f64,
    /// On a printer of one nozzle, the filament rammed and put away move by
    /// move in place of the lines.
    pub moves: &'a [SwapMove],
    /// Where the tool is taken once it has laid them.
    pub park: Point2,
}

/// What the tool in use lays on the prime tower before it is put away,
/// ahead of the change's own block.
#[derive(Clone, Copy, Debug)]
pub struct TowerBefore<'a> {
    pub lines: &'a [ExtrusionPath],
    /// Whether they are laid at the first layer's speed
    /// ([`Layer::tower_first`]).
    pub first_speed: bool,
    /// Whether the way on to the change's block is the tower's own, which
    /// pulls the filament back for it wherever there is a wall among the
    /// lines, and does not lift: a banded tower's wall laid first
    /// (WipeTower2.cpp `merge_in_front`, `shell_in_front`).
    pub own_way: bool,
}

/// A new nozzle's block on the prime tower, as the tower lays it out:
/// every move with its own speed (WipeTower2.cpp `toolchange_Wipe`).
#[derive(Clone, Copy, Debug)]
pub struct TowerWipe<'a> {
    /// Where the nozzle is taken first.
    pub start: Point2,
    /// How the new filament is pushed down there first, on a printer of one
    /// nozzle that rams.
    pub load: &'a [SwapMove],
    pub strokes: &'a [TowerStroke],
    /// What each line lays.
    pub flow: Flow,
    /// Where the nozzle wipes on its way back to the part, from where the
    /// strokes leave it; empty for back along the row laid last.
    pub wipe_path: &'a [Point2],
    /// The left and the right of the tower on the layer, its wall and brim
    /// included, in mm: a new tool waits beside it
    /// ([`PrintSettings::wait_at_tower`]).
    pub sides: Option<[f64; 2]>,
    /// The row of the tower the tool in use before may go to and fro over
    /// while it cools, from where its ram ends or would start
    /// ([`tower_cool`]).
    pub cool: Option<[Point2; 2]>,
}

/// What a change made on Bambu's tower leaves its G-code to flush.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Flushing {
    /// The flushing volume between the two, or as much of it as is left
    /// ([`TowerVisit::flush`]).
    All(Option<f64>),
    /// This much of it, in mm³, the tower having taken the rest
    /// ([`TowerVisit::chute`]).
    Chute(f64),
}

/// One layer's toolpaths.
#[derive(Clone, Copy, Debug)]
pub struct Layer<'a> {
    /// Height of the top of the layer above the bed, in mm.
    pub z: f64,
    /// Thickness of the layer in mm.
    pub height: f64,
    /// Which filament prints this, counting from 0. A layer printed in
    /// several is given once for each, one after another at the same
    /// height, in the order they are to be printed.
    pub filament: usize,
    /// What the tool in use before this one lays on the prime tower
    /// before it is put away, when this part starts with a tool change
    /// and that tool's filament is rammed.
    pub ram: Option<Ram<'a>>,
    /// Where the nozzle goes on its way to the prime tower's lines: in
    /// through the gap left in the tower's wall.
    pub enter: &'a [Point2],
    /// What the tool in use before this one lays on the prime tower
    /// first of all, when this part starts with a tool change: its fill of
    /// its own material's part of the tower, or the tower's wall
    /// (WipeTower2.cpp `generate`, `merge_in_front`). `enter` is then its
    /// way in.
    pub before: Option<TowerBefore<'a>>,
    /// How a nozzle just brought into use lays its block on the prime
    /// tower, move by move, before the tower's other lines.
    pub wipe: Option<TowerWipe<'a>>,
    /// Prime tower lines, printed before anything else.
    pub tower: &'a [ExtrusionPath],
    /// Where the prime tower stands lower than the layer, its layers with
    /// no tool change left out (`wipe_tower_no_sparse_layers`): the top of
    /// the tower's own layer, which `ram`, `wipe` and `tower` are laid at.
    /// The nozzle is taken over the tower at the layer's height, goes
    /// straight down to it, back up before the change G-code and down
    /// again after, and straight up before it leaves, so that nothing it
    /// does down there crosses the print (GCode.cpp `append_tcr`,
    /// `append_tcr2`). None, or the layer's own top, for a tower laid at
    /// the layer.
    pub tower_z: Option<f64>,
    /// Whether `tower` is laid at the first layer's speed above the first
    /// layer: the tower's first layer, with the layers below it left out
    /// (WipeTower2.cpp `finish_layer`).
    pub tower_first: bool,
    /// Where the tower's part is there for the time it takes
    /// (`consistent_layer_time_tower`): how much plastic a second the
    /// slowest of the layer's outer walls takes, in mm³/s, which the last of
    /// its loops is laid at so that the nozzle comes to the next layer's as
    /// it left this one's (Print.cpp `consistent_layer_time_conditioning`);
    /// 0 where no wall says.
    pub time_tower: Option<f64>,
    /// What more sparse fill the layer was given for its time.
    pub given: Option<GivenFill>,
    /// On Bambu's tower (edge-tower `type1`): the tower's visits this part
    /// starts with, as its writer wrote them, in place of `ram`, `wipe` and
    /// `tower` (GCode.cpp `append_tcr`, once for each).
    pub visits: &'a [TowerVisit],
    /// Loops laid before the part on this layer, in order: skirt and brim.
    pub around: &'a [ExtrusionLoop],
    /// Whether it is walls and infill a change is flushed into, which every
    /// copy has laid before the rest of what the filament prints there
    /// (GCode.cpp `process_layer`, `print_wipe_extrusions`).
    pub ahead: bool,
    /// Support lines, printed before the part so it has them to rest on.
    pub support: &'a [ExtrusionPath],
    /// The settings each of `support`'s lines is laid with, where an
    /// object sets speeds of its own for its supports: an index into the
    /// regions' settings, as `region` is one, or none for the filament's
    /// own. Empty for the filament's own throughout.
    pub support_own: &'a [Option<usize>],
    /// The copy each of `support`'s lines holds up, by its place among the
    /// plate's labels. Supports reach past their copy's outline and into
    /// others', so where they lie does not tell; a line without one (a
    /// stretch of brim) goes by that all the same.
    pub support_of: &'a [Option<usize>],
    /// What the layer's supports cover, in every filament: a move to a
    /// line of a support's body that stays within one piece of it skips
    /// retraction (GCode.cpp `needs_retraction`, `support_islands`). One to
    /// a line of a dense layer retracts, as there.
    pub support_islands: &'a [ExPolygon],
    pub loops: &'a [ExtrusionLoop],
    /// Which of `loops` make up each island.
    pub islands: &'a [Range<usize>],
    /// Fill, each line laid with the island it lies in. A line in the
    /// overhang wall's role is a wall over fill that hangs over air, and
    /// is laid ahead of its island's loops; one in a wall's role goes
    /// with the walls, after the loops.
    pub paths: &'a [ExtrusionPath],
    /// Where a move to a fill line may skip retraction if it stays
    /// within one piece: the part of the layer that is neither a top
    /// face nor a bottom one, walls and all, since ooze there is covered
    /// over (RetractWhenCrossingPerimeters.cpp). Pieces of different
    /// filaments are given apart, and a move from one to another retracts.
    pub shelter: &'a [ExPolygon],
    /// The outline of everything printed on the layer beneath, which
    /// walls are measured against to find where they overhang. Empty on
    /// the first layer, or to leave overhangs alone. For slabs of several
    /// layers, what is under the lowest of them.
    pub below: &'a [ExPolygon],
    /// What of `below` its walls rest on, where that is not all of it: less
    /// the parts too thin for a line to have been laid in them
    /// (PerimeterGenerator.cpp `printable_slices`). How far a wall hangs
    /// over, which its speed goes by, is still measured against the whole
    /// (GCode.cpp, `lslices`). An empty one with an empty `below` says that
    /// there is a layer beneath and nothing printed on it, so that all of
    /// this one hangs; on the bed and on a raft it is none.
    pub held_by: Option<&'a [ExPolygon]>,
    /// Whether walls of it are slabs of several layers, laid as one. A wall
    /// higher than `height` says nothing by itself: where objects are of
    /// different layer heights, that is only how far the layer is above the
    /// plate's one before.
    pub slabs: bool,
    /// What of the layer hangs so far over the edge of the one beneath that
    /// a travel left to the slicer (`z_hop_types` at `Auto Lift`) goes
    /// round and up on the spot before it crosses it, and not up on its
    /// way (`hanging.rs`). The same for every part of a layer.
    pub hanging: &'a [ExPolygon],
    /// The whole layer's outlines, each of them an island (the reference's
    /// `lslices`). Regions one tool prints in a row are laid island by
    /// island with it (`together.rs`), and one after the other without.
    pub outline: &'a [ExPolygon],
    /// Which of what hangs over air on the layer comes to lie on support
    /// material: walls there are laid as walls and not as bridges, where
    /// `over_support_surfaces` is on. None for none of it.
    pub landing: Option<&'a Landing>,
    /// The settings this part's walls and fill are laid with, where they
    /// are not the filament's own: an index into the regions' settings
    /// handed to [`write_timed`] (a region with settings of its own,
    /// such as an object's or a modifier's speeds). Everything else the
    /// layer does (its tool change, fan, temperatures, travel between
    /// parts) goes by the filament's.
    pub region: Option<usize>,
    /// The pass it shares with layers of other objects at nearly its
    /// height (`shared_pass.rs`): their entries, a filament's together and
    /// the lowest layer's first, make one layer of the file.
    pub pass: Option<Pass>,
}

/// What the sparse fill of a layer that is brought to one time with the
/// others was laid with in place of its own, and how long the layer was
/// guessed to take with it (`Layer::clt_infill_pred`), in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GivenFill {
    /// How many lines lie side by side, where more than by the settings.
    pub lines: Option<usize>,
    /// The share of the area covered, where more than by the settings.
    pub density: Option<f64>,
    pub time: f64,
}

impl Layer<'static> {
    /// A layer with nothing on it, its top `z` mm up and `height` mm thick.
    pub fn empty(z: f64, height: f64) -> Self {
        Self {
            z,
            height,
            filament: 0,
            ahead: false,
            ram: None,
            enter: &[],
            before: None,
            wipe: None,
            tower: &[],
            tower_z: None,
            tower_first: false,
            time_tower: None,
            given: None,
            visits: &[],
            around: &[],
            support: &[],
            support_own: &[],
            support_of: &[],
            support_islands: &[],
            loops: &[],
            islands: &[],
            paths: &[],
            shelter: &[],
            below: &[],
            held_by: None,
            slabs: false,
            hanging: &[],
            outline: &[],
            landing: None,
            region: None,
            pass: None,
        }
    }
}

impl Layer<'_> {
    /// Whether any of an object's walls, fill or surfaces are on it.
    fn has_object(&self) -> bool {
        !self.loops.is_empty() || !self.paths.is_empty()
    }

    /// Whether the entry lays nothing at all: no prime tower, skirt,
    /// brim, support, wall or fill.
    fn lays_nothing(&self) -> bool {
        self.ram.is_none()
            && self.wipe.is_none()
            && self.tower.is_empty()
            && self.visits.is_empty()
            && self.around.is_empty()
            && self.support.is_empty()
            && self.loops.is_empty()
            && self.paths.is_empty()
    }
}

/// G-code set at a layer by the person (a pause, a custom line, the
/// printer's template), written at the start of the layer after its layer
/// change, as the reference writes it (GCode.cpp
/// `ProcessLayer::emit_custom_gcode_per_print_z`).
#[derive(Clone, Debug, PartialEq)]
pub enum LayerCode {
    /// A pause: the printer's `machine_pause_gcode`, as a template.
    Pause(String),
    /// The printer's `template_custom_gcode`, as a template.
    Template(String),
    /// G-code written as it is, placeholders and all.
    Custom(String),
}

/// A [`LayerCode`] and the layer it is written at, by the layer's top.
#[derive(Clone, Debug, PartialEq)]
pub struct AtLayer {
    /// The top of the layer, as [`Layer::z`] has it.
    pub z: f64,
    pub code: LayerCode,
}

/// What a print uses of one filament and for what, in mm³ (GCodeProcessor.cpp
/// `UsedFilaments`). What is left of `total` is the model's: the walls and
/// the fill, the skirt and brim, and the lines the printer's own G-code
/// draws.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FilamentUse {
    /// Everything fed, as the file's `; filament used` lines have it.
    pub total: f64,
    /// Laid as supports.
    pub support: f64,
    /// Laid on the prime tower.
    pub tower: f64,
    /// Pushed out by the printer's own change G-code.
    pub flushed: f64,
}

/// What a print comes to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    /// Filament fed by the layers, in mm, not counting retraction or
    /// whatever the machine's start G-code purges.
    pub filament_mm: f64,
    /// The same as a volume, in mm³.
    pub filament_mm3: f64,
    /// What the printer's own G-code (the profile's templates) flushes and
    /// draws beside it, in mm³: with it, what the file says it uses.
    pub templates_mm3: f64,
    /// What is used of each filament, by its slot.
    pub filaments: Vec<FilamentUse>,
    /// Distance moved without extruding, in mm.
    pub travel_mm: f64,
    pub retractions: usize,
    /// How long the print takes, in seconds. With a printer profile this
    /// is every move planned as the printer's firmware plans it
    /// (`edge-time`), and `timed` says which way; without one it is
    /// `seconds_at_speeds`. Heating and whatever the printer's own
    /// macros do are not counted, but for what the printer is set to take
    /// to get ready (`machine_prepare_time`), which the file's own figures
    /// leave out.
    pub seconds: f64,
    /// How long the first layer takes, in seconds, without what comes
    /// before it: what a sliced file lists as `first_layer_time`
    /// (GCodeProcessor.cpp `initial_layer_time`). The G-code's own note
    /// counts from the start of the file.
    pub first_layer_seconds: f64,
    /// Time for every move at its commanded speed, with no acceleration.
    pub seconds_at_speeds: f64,
    /// The planner `seconds` comes from, when there is a printer profile.
    pub timed: Option<TimeModel>,
    /// Layers slowed down to give them time to cool.
    pub slowed_layers: usize,
    /// Layers that end with a wait for the time they lack (`pause.rs`).
    pub paused_layers: usize,
    /// How the layers brought to one time came out
    /// (`consistent_layer_time`).
    pub evened: Option<Evened>,
    pub tool_changes: usize,
    /// Sparse infill laid so fast that the printer may vibrate.
    pub vibrates: Vibrates,
    /// Of the objects with auxiliary fan speeds of their own.
    pub fan_visits: FanVisits,
    /// What stood in the way of the parts that place seams
    /// (`precise_seam.rs`).
    pub seam_troubles: SeamTroubles,
}

pub use cooling::AuxiliaryFan;
pub use edge_time::Model as TimeModel;
pub use fans::FanVisits;
pub use height::HeightSlowdown;
pub use vibration::{ShortTurns, VIBRATES_FROM, Vibrates};

/// Starts a line the writer leaves for itself where a tool is changed:
/// the tool taken up and the temperature it prints at.
const CHANGE_MARK: &[u8] = b";_TOOL_CHANGE ";
/// Between these the filament changes are counted for the printer's screen
/// (`changes_left`); left out of the file.
const COUNT_FROM: &[u8] = b";_COUNT_CHANGES_FROM\n";
const COUNT_TO: &[u8] = b";_COUNT_CHANGES_TO\n";
/// Where the note on how long the layers take goes (`layer_spread`), once
/// the file has been timed; left out of the file.
const SPREAD_MARK: &[u8] = b";_LAYER_TIME_SPREAD\n";
/// Starts the line where the fans are set back to the layer's speeds after
/// a tool change, replaced once the layer's speeds are known.
const RESUME_FAN_MARK: &[u8] = b";_RESUME_FAN_SPEED";
/// What a tool is taken up with when the filament is changed by hand
/// (`manual_filament_change`; GCodeWriter.cpp `toolchange_prefix`, the
/// processor's `Manual_Tool_Change` tag): a comment, the number after it.
const MANUAL_TOOL_CHANGE: &str = "; MANUAL_TOOL_CHANGE T";

/// What [`Writer::swap`] did: whether the printer's change G-code ran, and
/// the command that takes the tool up where it did not, to be written
/// after the fans are set back (GCode.cpp `set_extruder`: the change
/// G-code, `;_FORCE_RESUME_FAN_SPEED`, then the tool's command).
struct Swapped {
    templated: bool,
    command: Option<String>,
    /// What multiACE is told once the tool is taken up ([`ace_purge`]).
    after: Option<&'static str>,
}

/// A support wall's hook is six line spacings long, so its two ends are
/// never further apart than a little more than that.
const HOOK_REACH: f64 = 6.5;

/// How fast a tool that has rammed its filament is taken clear of it, in
/// mm a second (WipeTower2.cpp `toolchange_Unload`).
const RAM_PARK_SPEED: f64 = 40.0;
/// How fast the nozzle goes from a change's block on the prime tower to the
/// tower's own lines, in mm/s (WipeTower2.cpp `merge_tcr`, `F7200`).
const TOWER_MERGE_SPEED: f64 = 120.0;
/// How fast it crosses a gap in the tower's wall, in mm/s (WipeTower2.cpp
/// `generate_path`, `travel(..., 600.)`).
const TOWER_GAP_SPEED: f64 = 10.0;

/// What a line of the prime tower is to a layer whose time is evened out on
/// the tower (`consistent_layer_time_tower`).
#[derive(Clone, Copy, PartialEq)]
enum LoopKind {
    /// None of the loops that are there for their time.
    Plain,
    /// Slowed for the layer's time.
    Paced,
    /// The last, at this many mm³/s.
    Last(f64),
}

/// How the nozzle comes to the start of one of the prime tower's own lines.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TowerWay {
    /// From the part: a travel of the print's.
    Onto,
    /// From the end of a change's block on the tower.
    Merge,
    /// From the line before, at the speed in force.
    Glide,
    /// Across a gap in the tower's wall.
    Gap,
}

/// How many layers have their arcs fitted at once: enough to keep every
/// thread busy, few enough that what is fitted is not held for the whole
/// print.
const FITTED_AHEAD: usize = 64;

/// How many layers have what is beneath them made ready at once: a large
/// plate's takes a few megabytes a layer.
const LAID_OUT_AHEAD: usize = 16;

/// Writes the whole print in one filament and reports what it used.
pub fn write(
    out: &mut impl Write,
    layers: &[Layer<'_>],
    settings: &PrintSettings,
) -> Result<Summary, GcodeError> {
    write_tools(out, layers, std::slice::from_ref(settings))
}

/// Writes the whole print and reports what it used. `settings` has an
/// entry for each filament, which [`Layer::filament`] indexes.
pub fn write_tools(
    out: &mut impl Write,
    layers: &[Layer<'_>],
    settings: &[PrintSettings],
) -> Result<Summary, GcodeError> {
    write_routed(out, layers, &[], settings)
}

/// [`write_tools`], with what travel is routed by where the settings
/// ask for it to go round the inside of the walls
/// (`reduce_crossing_wall`): `slices` has an entry for each of `layers`,
/// or none at all, and travel then goes straight whatever the settings
/// say. They are given beside the layers and not in them so that
/// whatever makes layers without them still does.
pub fn write_routed(
    out: &mut impl Write,
    layers: &[Layer<'_>],
    slices: &[Slices<'_>],
    settings: &[PrintSettings],
) -> Result<Summary, GcodeError> {
    write_placed(out, layers, slices, &SeamScene::default(), settings)
}

/// [`write_routed`], with what seams are placed by beside the walls
/// themselves: the objects on the plate and each layer's outline. They
/// too are given beside the layers, and without them the plate is taken
/// for one object and no point for hidden inside the print.
pub fn write_placed(
    out: &mut impl Write,
    layers: &[Layer<'_>],
    slices: &[Slices<'_>],
    scene: &SeamScene<'_>,
    settings: &[PrintSettings],
) -> Result<Summary, GcodeError> {
    write_contoured(out, layers, slices, scene, &Contours::default(), settings)
}

/// [`write_placed`], with the lines contoured in height laid by their
/// contours (`zaa_enabled`, `contour.rs`). They too are given beside the
/// layers: `contours.layers` has an entry for each of `layers`, or none.
pub fn write_contoured(
    out: &mut impl Write,
    layers: &[Layer<'_>],
    slices: &[Slices<'_>],
    scene: &SeamScene<'_>,
    contours: &Contours<'_>,
    settings: &[PrintSettings],
) -> Result<Summary, GcodeError> {
    write_coded(out, layers, slices, scene, contours, &[], settings)
}

/// [`write_contoured`], with G-code set at layers (`codes`): each written
/// at the start of the layer whose top it names. One that names no layer
/// is not written; what is given is matched to the layers beforehand.
pub fn write_coded(
    out: &mut impl Write,
    layers: &[Layer<'_>],
    slices: &[Slices<'_>],
    scene: &SeamScene<'_>,
    contours: &Contours<'_>,
    codes: &[AtLayer],
    settings: &[PrintSettings],
) -> Result<Summary, GcodeError> {
    write_timed(
        out,
        layers,
        slices,
        scene,
        contours,
        codes,
        settings,
        &[],
        &[],
    )
    .map(|(summary, _)| summary)
}

/// How long each part of writing a file took.
#[derive(Clone, Copy, Debug, Default)]
pub struct WriteTimings {
    /// Thinning the walls of the whole print.
    pub thin: Duration,
    /// Planning the seams, all told; and measuring how visible each
    /// object's surface is and finding where its parts meet, which are
    /// done side by side, and before the rest where they were measured
    /// ahead (`SeamScene::measured`).
    pub seams: Duration,
    pub visibility: Duration,
    pub joints: Duration,
    /// Laying the layers: arcs or thinning, travel routes and the text.
    pub layers: Duration,
    /// Timing the finished file and slipping in what goes by its time.
    pub estimate: Duration,
}

/// Whether the filament is made for support (`filament_is_support`; the
/// list's first entry for one it has none for).
fn for_support(variables: &Variables, filament: usize) -> bool {
    variables
        .list("filament_is_support")
        .and_then(|list| list.get(filament).or(list.first()))
        .is_some_and(|value| matches!(value.to_string().trim(), "1" | "true"))
}

/// The filament the start G-code loads, purges and calibrates with
/// (`initial_no_support_extruder`): the one the print starts with, or where
/// that is made for support the first that is not (GCode.cpp `_do_export`,
/// `initial_non_support_extruder_id`), of the first copy where they are
/// printed one after another. Not as the reference in one thing: its search
/// leaves the inner of two loops only, so it ends with the last layer's
/// filament, which may not be needed for hours.
fn first_for_the_model(
    variables: &Variables,
    layers: &[Layer<'_>],
    runs: &[ObjectRun],
    first: usize,
) -> usize {
    if !for_support(variables, first) {
        return first;
    }
    let layers = match runs.first() {
        Some(run) => &layers[run.entries.clone()],
        None => layers,
    };
    (layers.iter())
        .map(|layer| layer.filament)
        .find(|filament| !for_support(variables, *filament))
        .unwrap_or(first)
}

/// What start G-code is told of the printer's tools besides the first that
/// prints (GCode.cpp `_do_export`): the one that probes the bed, with its
/// filament's temperature, and the print mode with the tool it is about: the
/// one "Single" prints with, the right head's slot for a copy, and 0 where
/// every tool prints in its turn ("Multi").
fn start_names(
    variables: &mut Variables,
    leveling: Option<usize>,
    first: usize,
    own: Option<&print_mode::ModePrint>,
) {
    let entry = |variables: &Variables, name: &str, place: usize, or: usize| {
        let values = variables.list(name).unwrap_or(&[]);
        (values
            .get(place)
            .or(values.get(or))
            .or(values.first())
            .cloned())
        .unwrap_or(Value::Int(0))
    };
    let leveling = leveling.unwrap_or(first);
    let heat = entry(variables, "nozzle_temperature", leveling, first);
    variables.set("bed_leveling_extruder", Value::Int(leveling as i64));
    variables.set("bed_leveling_nozzle_temperature", heat);
    let word = own.map_or("MULTI", |own| own.mode.word());
    let tool = own.map_or(0, |own| own.mode.tool);
    let or = own.map_or(0, |own| own.mode.filament);
    variables.set("print_mode_name", Value::Text(word.into()));
    variables.set("print_mode_extruder", Value::Int(tool as i64));
    for (name, of) in [
        ("print_mode_temperature", "nozzle_temperature"),
        (
            "print_mode_temperature_initial_layer",
            "nozzle_temperature_initial_layer",
        ),
    ] {
        let heat = entry(variables, of, tool, or);
        variables.set(name, heat);
    }
}

/// [`write_coded`], also saying how long each part of it took.
#[allow(clippy::too_many_arguments)]
pub fn write_timed(
    out: &mut impl Write,
    layers: &[Layer<'_>],
    slices: &[Slices<'_>],
    scene: &SeamScene<'_>,
    contours: &Contours<'_>,
    codes: &[AtLayer],
    settings: &[PrintSettings],
    regions: &[PrintSettings],
    spiral: &[bool],
) -> Result<(Summary, WriteTimings), GcodeError> {
    let layout = (
        layers, slices, scene, contours, codes, settings, regions, spiral,
    );
    let mut even = even::Run::of(layers, settings);
    if let Some(run) = even.as_mut().filter(|run| run.asked.target.is_none()) {
        // The target all the layers are brought to goes by what they can
        // reach: they are laid once to see.
        run.probes = Some(Vec::with_capacity(layers.len()));
        let probed = pass(out, layout, even.take())?.2;
        even = probed.map(even::Run::planned);
    }
    let (summary, timings, _) = pass(out, layout, even)?;
    Ok((summary, timings))
}

/// What [`write_timed`] is given.
type Layout<'a, 'b> = (
    &'a [Layer<'b>],
    &'a [Slices<'b>],
    &'a SeamScene<'b>,
    &'a Contours<'b>,
    &'a [AtLayer],
    &'a [PrintSettings],
    &'a [PrintSettings],
    &'a [bool],
);

/// The entries of each physical layer, and for each the run it is of and
/// its number among that copy's layers.
fn physical(layers: &[Layer<'_>], runs: &[ObjectRun]) -> (Vec<Range<usize>>, Vec<(usize, usize)>) {
    // One physical layer is every entry at the same height; printing
    // object by object, one copy's (`own`: for each layer, the run it is
    // of and its number among that copy's layers).
    let mut groups: Vec<Range<usize>> = Vec::new();
    let mut own: Vec<(usize, usize)> = Vec::new();
    let run_of = |index: usize| runs.iter().position(|run| run.entries.contains(&index));
    for (index, layer) in layers.iter().enumerate() {
        let run = run_of(index).unwrap_or(0);
        match groups.last_mut() {
            Some(group)
                if layers[group.start].level() == layer.level()
                    && own.last().map(|(r, _)| *r) == Some(run) =>
            {
                group.end = index + 1
            }
            _ => {
                let number = match own.last() {
                    Some((r, n)) if *r == run => n + 1,
                    _ => 0,
                };
                groups.push(index..index + 1);
                own.push((run, number));
            }
        }
    }
    // A layer with nothing to lay is not written, as the reference
    // writes nothing for a layer with no extruders (GCode.cpp
    // `process_layer`, "Nothing to extrude"; ToolOrdering.cpp gives a
    // layer extruders only for walls or fill it has): a pointed top can
    // leave a layer whose slice is too small for any line. It does not
    // count among the print's layers either (`count_printed_layers`), so
    // that the last layer's number is their count.
    // Printing object by object, every layer is written.
    if runs.is_empty() {
        let kept: Vec<bool> = (groups.iter())
            .map(|group| {
                layers[group.clone()]
                    .iter()
                    .any(|layer| !layer.lays_nothing())
            })
            .collect();
        let mut at = 0..;
        groups.retain(|_| kept[at.next().unwrap_or(0)]);
        let mut at = 0..;
        own.retain(|_| kept[at.next().unwrap_or(0)]);
    }
    (groups, own)
}

/// Where the outer walls of one of the scene's objects have their seams, a
/// layer at a time from the bottom: what the file written of the same would
/// open them at, but nothing is written. The nearest corner goes by the
/// nozzle's way there, which is not known here, so for that setup it is the
/// corner nearest the bed's.
pub fn planned_seams(
    layers: &[Layer<'_>],
    scene: &SeamScene<'_>,
    contours: &Contours<'_>,
    settings: &[PrintSettings],
    object: usize,
) -> Result<Vec<Vec<PlannedSeam>>, GcodeError> {
    let Some(first) = layers
        .first()
        .and_then(|layer| settings.get(layer.filament))
    else {
        return Ok(Vec::new());
    };
    let profiles = if contours.layers.len() == layers.len() {
        contours.layers
    } else {
        &[]
    };
    let walls = simplify::Thinned::walls(layers, settings, profiles);
    let layers = &walls.layers(layers, 0)[..];
    let (groups, _) = physical(layers, &first.plate.by_object);
    let (plan, _) = seam_plan::Plan::timed(layers, &groups, settings, scene)?;
    Ok(plan.outer_seams(object))
}

/// A wall as it is laid from where it is opened round to that place again: in
/// one piece, or in pieces end to end, each of one width, where its width
/// changes along it. It goes the way its points do.
pub fn opened(wall: &ExtrusionLoop, start: Point2) -> Vec<ExtrusionPath> {
    let points = &wall.polygon.points;
    if points.len() < 3 {
        return Vec::new();
    }
    let (edge, start) = seam::project(points, start);
    let path = seam::open_at(points, edge, start);
    if wall.widths.is_empty() {
        return vec![ExtrusionPath {
            points: path,
            role: wall.role,
            flow: wall.flow,
            in_turn: false,
            part: 0,
        }];
    }
    let widths: Vec<f64> = wall.widths.iter().map(|&width| width as f64).collect();
    let widths = seam::open_widths_at(points, &widths, edge, start);
    let line = edge_medial::ThickPolyline {
        points: path,
        widths: widths
            .windows(2)
            .flat_map(|pair| [pair[0], pair[1]])
            .collect(),
        open_ends: (true, true),
    };
    edge_medial::varying_width(&line, wall.role, &wall.flow)
}

/// Where each loop of `layers` is opened, layer by layer: what the file
/// written of the same would do. The corner nearest the nozzle is the one
/// nearest the bed's, as in [`planned_seams`]. None for a loop too short to
/// have a seam, and in spiral vase mode, whose loops start where the last
/// ended.
pub fn wall_starts(
    layers: &[Layer<'_>],
    scene: &SeamScene<'_>,
    settings: &[PrintSettings],
) -> Result<Vec<Vec<Option<WallStart>>>, GcodeError> {
    let Some(first) = layers
        .first()
        .and_then(|layer| settings.get(layer.filament))
    else {
        return Ok(Vec::new());
    };
    let mut starts: Vec<Vec<Option<WallStart>>> = (layers.iter())
        .map(|layer| vec![None; layer.loops.len()])
        .collect();
    if first.spiral.is_some() {
        return Ok(starts);
    }
    let walls = simplify::Thinned::walls(layers, settings, &[]);
    let layers = &walls.layers(layers, 0)[..];
    let (groups, _) = physical(layers, &first.plate.by_object);
    let (plan, _) = seam_plan::Plan::timed(layers, &groups, settings, scene)?;
    for (at, group) in groups.into_iter().enumerate() {
        for entry in group {
            let s = &settings[layers[entry].filament];
            for (wall, start) in layers[entry].loops.iter().zip(&mut starts[entry]) {
                if wall.polygon.points.len() < 3 {
                    continue;
                }
                let turned = wall_turned(s, wall);
                *start =
                    (plan.place(at, wall, turned, None, s.staggered_inner_seams)).map(|placed| {
                        WallStart {
                            at: placed.start,
                            unsupported: placed.unsupported,
                            by_nozzle: placed.by_nozzle,
                        }
                    });
            }
        }
    }
    Ok(starts)
}

/// [`write_timed`] once over; nothing is written where the layers are only
/// looked into for the time they can be brought to (`even.rs`).
fn pass(
    out: &mut impl Write,
    (layers, slices, scene, contours, codes, settings, regions, spiral): Layout<'_, '_>,
    even: Option<even::Run>,
) -> Result<(Summary, WriteTimings, Option<even::Run>), GcodeError> {
    let mut timings = WriteTimings::default();
    let started = Instant::now();
    let profiles = if contours.layers.len() == layers.len() {
        contours.layers
    } else {
        &[]
    };
    let slices = if slices.len() == layers.len() {
        slices
    } else {
        &[]
    };
    // The tool the printer starts with: the first primed, where they all
    // are before the first layer.
    let first = layers.first().map_or(0, |layer| layer.filament);
    let first = (settings.get(first))
        .and_then(|own| own.priming.as_ref()?.lines.first())
        .map_or(first, |line| line.filament);
    // A Bambu Lab printer of two nozzles is told by the file which nozzle
    // each filament goes to, and its templates are written for that
    // (GCode.cpp: `filament_map`, the nozzle grouping).
    if let Some(s) = settings.get(first)
        && s.bambu
        && s.tools >= 2
    {
        two_nozzles::check(s)?;
    }
    if let Some(layer) = layers.iter().find(|layer| layer.filament >= settings.len()) {
        return Err(GcodeError::NoSettings {
            filament: layer.filament + 1,
            given: settings.len(),
        });
    }
    // Without arcs the walls are thinned to `resolution` before anything
    // else, for the whole print at once: the seams are planned on the
    // loops as they will be written, the points they are chosen among
    // being those left (`simplify.rs`), and the writer goes by the same
    // loops, which the plan knows by where they are kept.
    let walls = simplify::Thinned::walls(layers, settings, profiles);
    let layers = &walls.layers(layers, 0)[..];
    timings.thin = started.elapsed();
    // Printing object by object, each copy's layers in turn
    // (`Plate::by_object`); checked to cover the layers, one after another.
    let runs = &settings[first].plate.by_object;
    if !runs.is_empty() {
        let copies = settings[first].plate.labels.len();
        let mut next = 0;
        for run in runs {
            if run.entries.start != next
                || run.entries.end < run.entries.start
                || run.copy >= copies
            {
                return Err(GcodeError::Unsupported(
                    "printing object by object: the copies' layers do not follow one another"
                        .into(),
                ));
            }
            next = run.entries.end;
        }
        if next != layers.len() {
            return Err(GcodeError::Unsupported(
                "printing object by object: the copies' layers do not cover the print".into(),
            ));
        }
    }
    let (groups, own) = physical(layers, runs);
    let total_layers = groups.len();
    // Where each filament is used for the last time, after which its tool
    // can be switched off. Object by object, never: another copy may need
    // it again, and the reference keeps every tool at its standby
    // temperature there (GCode.cpp `is_last_use`, `PrintSequence::ByLayer`).
    let mut last_use = vec![0; settings.len()];
    for group in &groups {
        for index in group.clone() {
            last_use[layers[index].filament] = if runs.is_empty() { index } else { usize::MAX };
        }
    }
    // Filaments of one heater (`physical_extruder_map`) are done with it
    // together: the last of them keeps it on (GCode.cpp
    // `physical_heater_for`).
    let heaters = settings[first].variables.list("physical_extruder_map");
    let heater = |filament: usize| -> usize {
        heaters
            .and_then(|list| list.get(filament)?.to_string().trim().parse().ok())
            .unwrap_or(filament)
    };
    let last_use: Vec<usize> = (0..last_use.len())
        .map(|filament| {
            (last_use.iter().enumerate())
                .filter(|(other, _)| heater(*other) == heater(filament))
                .map(|(_, last)| *last)
                .max()
                .unwrap_or(0)
        })
        .collect();
    // The tools only the later objects print with (GCode.cpp
    // `switch_off_later_objects_tools`); not one on a heater the first
    // object uses too.
    let mut later_tools = Vec::new();
    if let Some(run) = runs.first() {
        let used = |entries: std::ops::Range<usize>, filament: usize| {
            (layers[entries].iter()).any(|layer| heater(layer.filament) == heater(filament))
        };
        later_tools = (0..settings.len())
            .filter(|&filament| {
                layers[run.entries.end..]
                    .iter()
                    .any(|layer| layer.filament == filament)
                    && !used(run.entries.clone(), filament)
            })
            .collect();
    }
    // The top of the print: printing object by object the last layer is
    // the last copy's, not the highest.
    let top = layers.iter().map(|layer| layer.z).fold(0.0, f64::max);

    let mut variables = settings[first].variables.clone();
    variables.set("total_layer_count", Value::Int(total_layers as i64));
    variables.set("max_layer_z", Value::Float(top));
    variables.set("layer_num", Value::Int(0));
    variables.set("layer_z", Value::Float(0.0));
    // With the first printing filament's offset in it (GCode.cpp
    // `_do_export`, the `z_offset` placeholder set after it is folded in).
    variables.set("z_offset", Value::Float(settings[first].z_offset));
    for name in ["initial_extruder", "initial_tool", "current_extruder"] {
        variables.set(name, Value::Int(first as i64));
    }
    let model = first_for_the_model(&variables, layers, runs, first);
    for name in ["initial_no_support_extruder", "initial_no_support_tool"] {
        variables.set(name, Value::Int(model as i64));
    }
    start_names(
        &mut variables,
        settings[first].bed_leveling_tool,
        first,
        settings[first].print_mode.as_ref(),
    );
    // The filaments printed on the first layer, every copy's own where they
    // are printed one after another (Print.cpp `process`,
    // `first_layer_used_filaments`), and what they ask of the bed: the
    // hottest of them (GCode.cpp `get_bed_temperature_max`), which the start
    // G-code heats it to (`bed_temperature_initial_layer_single`), not the
    // first one's.
    let mut on_bed: Vec<usize> = (groups.iter().enumerate())
        .filter(|(index, _)| match runs.is_empty() {
            true => *index == 0,
            false => own[*index].1 == 0,
        })
        .flat_map(|(_, group)| layers[group.clone()].iter().map(|layer| layer.filament))
        .collect();
    on_bed.sort_unstable();
    on_bed.dedup();
    let hottest_bed = |own: fn(&PrintSettings) -> Option<f64>| {
        (on_bed.iter())
            .filter_map(|filament| own(&settings[*filament]))
            .reduce(f64::max)
    };
    let first_layer_bed = hottest_bed(|filament| filament.bed_temperature_initial_layer);
    let other_layers_bed = hottest_bed(|filament| filament.bed_temperature);
    if let Some(bed) = first_layer_bed {
        variables.set(
            "bed_temperature_initial_layer_single",
            Value::Int(bed.round() as i64),
        );
    }
    // Where the first layer is, for start G-code that probes or purges near
    // it: the plate's first-layer hull as the reference has it, or else
    // the box round the first layer with anything on it.
    let plate = &settings[first].plate;
    let pair = |x: f64, y: f64| vec![Value::Float(x), Value::Float(y)];
    if let Some([min_x, min_y, max_x, max_y]) = plate
        .first_layer_box
        .or_else(|| layers.iter().find_map(extent))
    {
        variables.set_list("first_layer_print_min", pair(min_x, min_y));
        variables.set_list("first_layer_print_max", pair(max_x, max_y));
        variables.set_list("first_layer_print_size", pair(max_x - min_x, max_y - min_y));
        file_vars::bed_mesh(&mut variables, [min_x, min_y, max_x, max_y]);
    }
    if let Some([x, y]) = plate.first_layer_centre {
        variables.set_list("first_layer_center_no_wipe_tower", pair(x, y));
    }
    file_vars::copies(&mut variables, &plate.labels);
    // (Print.cpp `get_plate_number_formatted`.)
    if let Some((number, name)) = &plate.named {
        variables.set("plate_number", Value::text(format!("{number:02}")));
        variables.set("plate_name", Value::text(name));
    }
    if let Some(made) = &settings[first].produced_at {
        file_vars::time(&mut variables, made);
    }
    variables.set(
        "in_head_wrap_detect_zone",
        Value::Bool(plate.in_head_wrap_detect_zone),
    );
    // The filaments in use, as the reference's templates are told of them
    // (GCode.cpp `_do_export`).
    let mut used: Vec<usize> = layers.iter().map(|layer| layer.filament).collect();
    used.sort_unstable();
    used.dedup();
    let mut in_use = vec![Value::Bool(false); settings.len().max(64)];
    for filament in &used {
        in_use[*filament] = Value::Bool(true);
    }
    variables.set_list("is_extruder_used", in_use);
    // Whether there is a prime tower and how often the filament changes
    // (GCode.cpp `_do_export`, `resolve_total_toolchanges`): the Guider 3
    // Ultra's start G-code heats and primes both nozzles by it.
    let changes = (layers.windows(2))
        .filter(|pair| pair[0].filament != pair[1].filament)
        .count();
    variables.set("total_toolchanges", Value::Int(changes as i64));
    // A copy's own is the G-code's between copies and at a change to know of
    // ([`Writer::beside_tower`]), not the start's.
    let tower = !plate.own_towers
        && (layers.iter()).any(|layer| !layer.tower.is_empty() || !layer.visits.is_empty());
    variables.set("has_wipe_tower", Value::Bool(tower));
    variables.set(
        "has_single_extruder_multi_material_priming",
        Value::Bool(settings[first].priming.is_some()),
    );
    // The lowest glass transition among them, 0 with none.
    let softens = variables.list("temperature_vitrification").unwrap_or(&[]);
    let softening = used
        .iter()
        .filter_map(|filament| softens.get(*filament).or(softens.first()))
        .filter_map(|value| value.to_string().trim().parse::<f64>().ok())
        .map(|temperature| temperature as i64)
        .min()
        .unwrap_or(0);
    variables.set("min_vitrification_temperature", Value::Int(softening));
    settings::chamber(&mut variables, &used);
    // A filament without a flow limit: the machine's G-code divides the limit
    // into a feed rate and would write F0.
    let walls: Vec<f64> = (settings.iter())
        .map(|own| {
            (own.variables.value("outer_wall_volumetric_speed"))
                .and_then(|flow| flow.to_string().trim().parse().ok())
                .unwrap_or(0.0)
        })
        .collect();
    bambu_vars::without_limit(&mut variables, &walls, first);
    // Bambu Studio 2.x's worked-out names: flushing, and one nozzle's.
    bambu_vars::flush(&mut variables, settings.len());
    let by_layer = variables
        .value("print_sequence")
        .is_none_or(|sequence| sequence.to_string() != "by object");
    bambu_vars::single_nozzle(&mut variables, settings.len(), first, &used, by_layer);
    bambu_vars::of_the_print(&mut variables, top, &on_bed);
    // The point the nozzle heats at, beside the tower (GCode.cpp, print
    // start): the H2C's start and change G-code; without a tower they
    // fall back to their own fixed point.
    if let Some(boxes) =
        bambu_vars::HeatingBoxes::new(&variables, settings[first].tower_mesh_bottom)
    {
        let [x, y] = boxes.at_start();
        variables.set("wipe_tower_center_pos_valid", Value::Bool(true));
        variables.set("wipe_tower_center_pos_x", Value::Float(x));
        variables.set("wipe_tower_center_pos_y", Value::Float(y));
    }
    // What is only known once the print is written: a mark in its place
    // until then.
    for name in LATE {
        variables.set(*name, Value::Text(late_mark(name)));
    }
    // The H3C's and P3C's templates ask whether there is a prime tower: not
    // on a plate that needs none, whatever is set (PrintConfig.cpp
    // `normalize_fdm_2`).
    if settings[first].tower_footprint.is_none() {
        variables.set("enable_prime_tower", Value::Bool(false));
    }
    // Which way the file counts the filament, for the change G-code.
    variables.set("relative_e_axis", Value::Bool(!settings[first].absolute_e));
    // Two nozzles: which each filament prints from (GCode.cpp `_do_export`).
    if let Some(map) = &plate.nozzles {
        two_nozzles::start(&mut variables, map, layers, first);
    }
    // The first filament's extruder-change retraction (GCode.cpp
    // `_do_export`, `set_ec_retraction_placeholders`).
    two_nozzles::set_ec_retraction(&mut variables, first);
    two_nozzles::set_cut_retraction(&mut variables, first);
    for (index, [x, y]) in change_path(&settings[first]).into_iter().enumerate() {
        variables.set(format!("travel_point_{}_x", index + 1), Value::Float(x));
        variables.set(format!("travel_point_{}_y", index + 1), Value::Float(y));
    }

    // The photos on two nozzles: the photo extruder and the safe spot's
    // picker; the picker alone for another printer whose template asks.
    let picked = timelapse::photos(&variables, &settings[first], layers, &groups, &own)
        .map_err(spot_error)?;
    let (photos, spots) = match &settings[first].time_lapse {
        Some((_, Timelapse::TwoNozzles)) => (picked, None),
        _ => (None, picked),
    };
    // Where each layer's edges are expected to curl up, which the walls and
    // bridges of the next go slower over (PrintObject.cpp
    // `estimate_curled_extrusions`: with the overhang speeds on anywhere).
    let curled = if (settings.iter().chain(regions)).any(PrintSettings::slows_over_curls) {
        curled::estimate(
            layers,
            &groups,
            settings[first].own_heights,
            |index| match own.get(index) {
                Some((_, number)) => *number == 0,
                None => index == 0,
            },
        )
    } else {
        Vec::new()
    };
    let paths =
        (plate.nozzles.as_ref()).and_then(|map| two_nozzles::Paths::new(settings, map, &used));
    let shelves = (paths.as_ref()).map_or(settings.len(), two_nozzles::Paths::count);
    // What a copy that is printed at temperatures of its own is written by,
    // and one with a prime tower of its own.
    let heated: Vec<Option<Vec<PrintSettings>>> = (plate.by_object.iter())
        .map(|run| run.heated(settings))
        .collect();
    let beside: Vec<Option<Vec<PrintSettings>>> = (plate.by_object.iter().zip(&heated))
        .map(|(run, heated)| {
            let all = heated.as_deref().unwrap_or(settings);
            run.tower.as_ref().map(|tower| tower.settings(all))
        })
        .collect();
    let mut writer = Writer {
        out: Vec::new(),
        all: settings,
        regions,
        settings: &settings[first],
        variables,
        filament_area: PI * (settings[first].filament_diameter / 2.0).powi(2),
        z_offset: settings[first].z_offset,
        state: State {
            // GCode.cpp `preamble`: the writer starts at the offset, so a
            // lift before the first layer rises from there.
            z: settings[first].z_offset,
            tool: first,
            parked: vec![Pulled::default(); shelves],
            paths,
            held: two_nozzles::Held::new(),
            ace: ace_purge::Held::default(),
            used: vec![(0.0, 0.0); settings.len()],
            apart: vec![(0.0, 0.0); settings.len()],
            beside: vec![(0.0, 0.0); settings.len()],
            flushed: flush::Flushed::new(settings, first),
            ..State::default()
        },
        clock: clock::Clock::new(settings[first].limits),
        free: Vec::new(),
        scaled: Vec::new(),
        timed_from: 0,
        limit: None,
        smoother: settings[first].rate_smoothing.map(|asked| {
            let area = |own: &PrintSettings| PI * (own.filament_diameter / 2.0).powi(2);
            let whose = |own: &PrintSettings| (area(own), own.fastest);
            smoothing::Smoother::new(asked, settings.iter().map(whose).collect())
        }),
        extruding: false,
        tool_changes_before: 0,
        slowdowns: Vec::new(),
        held_walls: Vec::new(),
        even,
        factor: None,
        reaches: Vec::new(),
        evens_out: false,
        paused: false,
        tower_last: false,
        loop_rate: None,
        wall_speeds: Vec::new(),
        last_use,
        later_tools,
        file: FileInfo {
            layers: total_layers,
            top,
            first_layer_height: layers.first().map_or(0.0, |layer| layer.height),
            filaments: {
                let mut used: Vec<usize> = layers.iter().map(|layer| layer.filament + 1).collect();
                used.sort_unstable();
                used.dedup();
                used
            },
            starts_with: first,
            first_layer_seconds: 0.0,
            estimate_at: None,
            defines: 0,
            fed: 0.0,
            weight: None,
            first_layer_bed,
            other_layers_bed,
            widths: {
                // Above the first layer, the first line of each kind;
                // and whatever the first layer starts with.
                let above = layers.iter().filter(|layer| layer.z > layers[0].z);
                let wall = |role: Role| {
                    above
                        .clone()
                        .flat_map(|layer| layer.loops)
                        .find(|wall| wall.role == role)
                        .map(|wall| wall.flow.width)
                };
                let fill = |role: Role| {
                    above
                        .clone()
                        .flat_map(|layer| layer.paths)
                        .find(|path| path.role == role)
                        .map(|path| path.flow.width)
                };
                let first = layers.first().and_then(|layer| {
                    (layer.loops.first().map(|wall| wall.flow.width))
                        .or(layer.paths.first().map(|path| path.flow.width))
                });
                [
                    ("external perimeters", wall(Role::ExternalPerimeter)),
                    ("perimeters", wall(Role::Perimeter)),
                    ("infill", fill(Role::SparseInfill)),
                    ("solid infill", fill(Role::SolidInfill)),
                    ("top infill", fill(Role::TopSolidInfill)),
                    ("first layer", first),
                ]
                .into_iter()
                .filter_map(|(name, width)| Some((name, width?)))
                .collect()
            },
        },
        below: None,
        held_by: None,
        lain_on: ((0, 0), None),
        laid_out: HashMap::new(),
        part_height: None,
        ground: None,
        curled,
        seams: {
            let started = Instant::now();
            let (plan, measured) = seam_plan::Plan::timed(layers, &groups, settings, scene)?;
            (timings.visibility, timings.joints) = measured;
            timings.seams = started.elapsed();
            plan
        },
        inner_walls: Vec::new(),
        measured: Vec::new(),
        ramp: None,
        measured_used: 0,
        fits: HashMap::new(),
        off_bed: None,
        slices,
        hanging: Vec::new(),
        routes: Vec::new(),
        routes_from: 0,
        ways: HashMap::new(),
        shelters: HashMap::new(),
        contoured: HashMap::new(),
        codes,
        layer_count: total_layers,
        spiral_layer: false,
        object_layer: None,
        current_run: None,
        wait_target: 0.0,
        waits: even::Waits::of(layers, settings),
        photos,
        spots,
    };
    let several = layers.iter().any(|layer| layer.filament > 0);
    writer.state.summary.seam_troubles = writer.seams.troubles;
    writer.preamble(several)?;
    // "PA Line" draws its lines in place of the objects' layers (GCode.cpp
    // `_do_export`, `Calib_PA_Line`): the spaghetti detector is not opened
    // for it either.
    let pa_line = match writer.settings.calibration.as_ref().map(|c| (&c.kind, c)) {
        Some((CalibrationKind::PressureAdvanceLine(test), calibration)) => {
            Some((test.clone(), calibration.clone()))
        }
        _ => None,
    };
    if let Some((test, calibration)) = &pa_line {
        writer.draw_pa_line(test, calibration)?;
    } else if writer.settings.bambu {
        // GCode.cpp `_do_export`, after the first tool is taken up.
        writeln!(writer.out, "M981 S1 P20000 ;open spaghetti detector")?;
    }
    if let Some(layer) = layers.first() {
        writer.prime_filaments(layer)?;
    }
    // The whole file is put together before any of it is handed on, so
    // that progress can be written into it once the time is known. Each
    // entry is a place in the file and the seconds printed by then.
    // In absolute extrusion it is counted up as it is put together.
    let mut output = Output {
        count: writer.settings.absolute_e.then(absolute::Absolute::new),
        whole: Vec::new(),
        changes: Vec::new(),
        starts: Vec::with_capacity(groups.len()),
        fan_mover: writer.settings.fan_timing.map(fan_mover::FanMover::new),
        advancer: adaptive::Advancer::new(
            (settings.iter())
                .map(|own| adaptive::Tool {
                    asked: own.adaptive_advance.clone(),
                    own: own.pressure_advance.unwrap_or(0.0),
                    firmware: own.advance_firmware(),
                })
                .collect(),
        ),
        // Not over layers brought to one time already (GCode.cpp
        // `_do_export`).
        timer: (writer
            .settings
            .layer_times
            .filter(|_| writer.even.is_none()))
        .map(|asked| {
            layer_time::LayerTimer::new(
                asked,
                (settings.iter())
                    .map(|own| layer_time::Limits {
                        area: PI * (own.filament_diameter / 2.0).powi(2),
                        volumetric: own.filament_max_volumetric_speed,
                        table: own.flow_table.clone(),
                        fastest: own.fastest,
                        slowest: own.slow_down_min_speed,
                    })
                    .collect(),
                (settings.iter())
                    .filter(|own| own.slow_down_for_layer_cooling)
                    .map(|own| own.slow_down_layer_time)
                    .fold(0.0, f64::max),
                writer.settings.slow_down_layers,
                writer.settings.travel_speed,
            )
        }),
        longer: vec![0.0; groups.len()],
        counted: 0..0,
        spread_at: None,
        timing: (settings[first].limits)
            .filter(|_| (writer.even.as_ref()).is_none_or(|even| even.probes.is_none()))
            .map(Timing::new),
        block_fans: (writer.labelling() == Some(Labelling::Bambu) && writer.copies().len() > 1)
            .then(block_fans::BlockFans::default),
        copy_fan: (settings[first].print_mode.as_ref()).and_then(|own| own.fan.clone()),
    };
    writer.clock.remember(&writer.out);
    output.outside(&std::mem::take(&mut writer.out), writer.state.tool);
    let mut reached: Vec<(usize, f64)> = Vec::with_capacity(groups.len() + 1);
    if let Some(start) = find(&output.whole, EXECUTABLE_START) {
        reached.push((start + EXECUTABLE_START.len() + writer.file.defines, 0.0));
    }
    // Which of them are the layers'.
    let before_layers = reached.len();
    // The layer the smoothing of the extrusion rate holds back.
    let mut waiting = None;
    // The stretch of layers in hand with their paths thinned, and the
    // entry it starts at.
    let mut thinned = simplify::Thinned::default();
    let mut thinned_from = 0;
    let started = Instant::now();
    let laid = if pa_line.is_some() {
        &groups[..0]
    } else {
        &groups[..]
    };
    // Spiral vase mode: every layer's text goes through the reference's
    // post-processor, which turns the layers given as spirals into ramps
    // (`spiral_vase.rs`).
    let mut vase = writer
        .settings
        .spiral
        .map(|spiral| spiral_vase::SpiralVase::new(spiral, writer.settings.resolution));
    // How many layers each copy has, printing object by object.
    let mut run_layers = vec![0; runs.len()];
    for (run, _) in &own {
        if let Some(count) = run_layers.get_mut(*run) {
            *count += 1;
        }
    }
    // Whether the copies' blocks are kept neutral: where a printer that
    // drops them may skip one of several copies, and changes filament
    // between them or goes to a prime tower (GCode.cpp `_do_export`). Not
    // as the reference, which leaves plates with a tower out: a block
    // before a change ends there up to 0.8 mm short of where it began, and
    // the next copy is laid as much too thin when it is skipped.
    let towered = !layers
        .iter()
        .all(|layer| layer.visits.is_empty() && layer.tower.is_empty() && layer.wipe.is_none());
    // Or where the way to an object may pull the filament back by a length of
    // the object's own.
    let both_ways = writer.regions.iter().any(|own| own.object_travels);
    let neutral = writer.labelling() == Some(Labelling::Bambu)
        && writer.copies().len() > 1
        && (writer.file.filaments.len() > 1 || towered || both_ways);
    writer.state.blocks.on = neutral;
    writer.state.blocks.both_ways = neutral && both_ways;
    for (index, group) in laid.iter().enumerate() {
        writer.out.clear();
        if !runs.is_empty() {
            let (run, number) = own[index];
            // Between two copies: up and over to the next, its first
            // layer's temperatures and the printer's own G-code for it
            // (GCode.cpp `_do_export`, `finished_objects > 0`).
            if number == 0 && index > 0 {
                if let (Some(smoother), Some(layer)) = (&mut writer.smoother, waiting.take()) {
                    output.layer(layer, smoother.rest());
                }
                output.flush();
                writer.beside_tower(plate.own_towers, runs[run].tower.as_ref());
                writer.of_plate(settings);
                writer.tell_nozzles(&runs[run].nozzles);
                writer.of_plate(heated[run].as_deref().unwrap_or(settings));
                writer.next_object(run, &layers[group.start])?;
                writer.wait_for_copy(&runs[run], Some(&runs[run - 1]), settings)?;
                if let Some(smoother) = &mut writer.smoother {
                    smoother.pass(&writer.out);
                }
                writer.clock.remember(&writer.out);
                output.outside(&writer.out, writer.state.tool);
                writer.out.clear();
            }
            if number == 0 {
                if index == 0 {
                    writer.beside_tower(plate.own_towers, runs[run].tower.as_ref());
                    writer.tell_nozzles(&runs[run].nozzles);
                    writer.wait_for_copy(&runs[run], None, settings)?;
                }
                if let Some(own) = beside[run].as_ref().or(heated[run].as_ref()) {
                    writer.of_plate(own);
                }
            }
            writer.object_layer = Some((number, run_layers[run]));
            writer.current_run = Some(run);
            if number == 0 && neutral {
                let filaments: Vec<Vec<usize>> = (laid.iter().zip(&own).skip(index))
                    .take_while(|(_, (of, _))| *of == run)
                    .map(|(group, _)| layers[group.clone()].iter().map(|l| l.filament).collect())
                    .collect();
                let apart = !writer.settings.single_nozzle;
                let mut unused = std::mem::take(&mut writer.state.blocks.unused);
                if apart && unused.is_empty() {
                    unused = vec![true; settings.len()];
                    unused[writer.state.tool] = false;
                }
                writer.state.blocks = labels::Neutral::for_copy(
                    writer.state.tool,
                    filaments.iter().map(Vec::as_slice),
                    // The firmware's own counts as 1 (`retraction_length`).
                    |filament| match settings[filament].firmware_retraction {
                        Some(_) => 1.0,
                        None => settings[filament].retraction_length,
                    },
                    apart.then_some(
                        &|filament: usize| match settings[filament].firmware_retraction {
                            Some(_) => 1.0,
                            None => settings[filament].retract_length_toolchange,
                        },
                    ),
                );
                writer.state.blocks.unused = unused;
                writer.state.blocks.both_ways = both_ways;
                if both_ways {
                    // The longest of the copy's own with them.
                    let own = (laid.iter().zip(&own).skip(index))
                        .take_while(|(_, (of, _))| *of == run)
                        .flat_map(|(group, _)| &layers[group.clone()])
                        .filter_map(|layer| writer.regions.get(layer.region?))
                        .filter(|own| own.object_travels && own.firmware_retraction.is_none())
                        .fold(0.0, |most: f64, own| most.max(own.retraction_length));
                    writer.state.blocks.ends = writer.state.blocks.ends.max(own);
                }
                // A change on the tower is outside every block, on a copy's
                // own as on the plate's.
                if towered && (!plate.own_towers || runs[run].tower.is_some()) {
                    writer.state.blocks.outside_from = 0;
                }
            }
        }
        // Where in the file is known once it is let out.
        reached.push((0, writer.state.summary.seconds));
        // Arcs are fitted a stretch of layers at a time, ahead of
        // laying them; without arcs the paths are thinned to
        // `resolution` instead, as the reference does one or the other
        // before it writes anything (PrintObject.cpp
        // `simplify_extrusion_path`). The walls were thinned already.
        if index % FITTED_AHEAD == 0 {
            let ahead = &groups[index..(index + FITTED_AHEAD).min(groups.len())];
            let until = groups[(index + FITTED_AHEAD).min(groups.len()) - 1].end;
            writer.prefit(&layers[group.start..until]);
            thinned = simplify::Thinned::lines(
                &layers[group.start..until],
                settings,
                profiles.get(group.start..until).unwrap_or(&[]),
            );
            thinned_from = group.start;
            // And so are the layers made ready to route travel on.
            writer.preroute(layers, ahead, index)?;
        }
        if index % LAID_OUT_AHEAD == 0 {
            let until = groups[(index + LAID_OUT_AHEAD).min(groups.len()) - 1].end;
            writer.lay_out_beneath(&layers[group.start..until]);
        }
        let parts = thinned.layers(&layers[group.clone()], group.start - thinned_from);
        // Which of the lines about to be laid are contoured, by where
        // they are kept now.
        writer.contoured = contour::kept(&parts, profiles.get(group.clone()).unwrap_or(&[]));
        // A spiral layer is one object's in one filament (GCode.cpp
        // `process_layer`: a layer with a tool change is not one).
        writer.spiral_layer =
            vase.is_some() && group.len() == 1 && spiral.get(group.start) == Some(&true);
        writer.hanging = hanging::about(layers, &groups[..=index]);
        writer.layer(index, &parts, group.start)?;
        if let Some(vase) = &mut vase {
            vase.enable(writer.spiral_layer);
            let text = String::from_utf8_lossy(&writer.out).into_owned();
            // The last layer of the print, or of its copy object by object.
            let last = match writer.object_layer {
                Some((number, count)) => number + 1 == count,
                None => index + 1 == laid.len(),
            };
            let (text, more) = vase.process_layer(&text, last);
            writer.out = text.into_bytes();
            writer.fed(more);
        }
        // Whole or not at all, and never off the bed: an arc counts by
        // its bulge, which the points it was fitted to do not show.
        if let (Some(reach), Some(bed)) = (writer.off_bed, writer.settings.bed) {
            return Err(GcodeError::OffBed { reach, bed });
        }
        if index == 0 {
            writer.file.first_layer_seconds = writer.state.summary.seconds;
        }
        let mut text = std::mem::take(&mut writer.out);
        let mut layer = Some(LaidLayer {
            index,
            own: writer.number(writer.object_layer.map_or(index, |(number, _)| number)),
            // One that waited is as long as it should be too.
            slowed: !writer.slowdowns.is_empty()
                || !writer.held_walls.is_empty()
                || (writer.waits.is_some() && writer.paused),
            joins: !parts.iter().any(|part| part.has_object()) && !writer.of_a_raft(&parts),
        });
        // Extrusion rate smoothing holds each layer until it has seen the
        // next (GCode.cpp `process_layers`, the `pressure_equalizer`
        // filter): what is let out now is the layer before.
        if let Some(smoother) = &mut writer.smoother {
            text = smoother.layer(&text);
            layer = std::mem::replace(&mut waiting, layer);
        }
        if let Some(layer) = layer {
            output.layer(layer, text);
        }
    }
    if let (Some(smoother), Some(layer)) = (&mut writer.smoother, waiting.take()) {
        writer.state.summary.seconds += smoother.longer;
        output.layer(layer, smoother.rest());
    }
    // The end G-code sees the plate as the start G-code did.
    writer.of_plate(settings);
    if let Some(run) = runs.first() {
        let plate: Vec<(usize, [f64; 2])> = (run.nozzles.iter())
            .map(|(filament, _)| {
                let own = &settings[*filament];
                let first = own.nozzle_temperature_initial_layer;
                (*filament, [first, own.nozzle_temperature])
            })
            .collect();
        writer.tell_nozzles(&plate);
    }
    writer.beside_tower(plate.own_towers, None);
    if writer
        .even
        .as_ref()
        .is_some_and(|even| even.probes.is_some())
    {
        return Ok((Summary::default(), timings, writer.even.take()));
    }
    output.flush();
    // The head that lays a copy, or the copy, is where the printing one may
    // not go: a move there is no print.
    if let (Some(own), Some(bed)) = (&settings[first].print_mode, settings[first].bed)
        && own.mode.copies()
        && let Some([x, y]) = print_mode::leaves(
            &output.whole[output.starts.first().copied().unwrap_or(0)..],
            bed,
        )
    {
        return Err(GcodeError::Unsupported(format!(
            "print_mode: a move goes to {x:.3} x {y:.3} mm, off the part of the bed {} mode \
             leaves to the printing head ({} x {} to {} x {} mm)",
            own.mode.name(),
            bed[0],
            bed[1],
            bed[2],
            bed[3]
        )));
    }
    // Where each layer starts, and how much later for the layers retimed.
    let mut later = 0.0;
    for (index, reached) in reached[before_layers..].iter_mut().enumerate() {
        *reached = (output.starts[index], reached.1 + later);
        later += output.longer[index];
        if index == 0 {
            writer.file.first_layer_seconds += later;
        }
    }
    writer.state.summary.seconds += later;
    let second_layer = output.starts.get(1).copied();
    timings.layers = started.elapsed();
    let started = Instant::now();
    let printed = output.whole.len();
    writer.out.clear();
    let evened = writer.even.as_ref().map(even::Run::evened);
    if let Some(even) = &writer.even {
        writer.out.extend_from_slice(even.summary().as_bytes());
    }
    let mut summary = writer.finish()?;
    summary.evened = evened;
    output.between(&writer.out);
    let Output {
        whole,
        changes,
        counted,
        spread_at,
        timing,
        ..
    } = output;
    summary.seconds_at_speeds = summary.seconds;
    summary.first_layer_seconds = writer.file.first_layer_seconds;

    // With a printer profile the file is timed as its firmware will run it.
    let text = std::str::from_utf8(&whole).ok();
    let timed = timing.zip(text).map(|(timing, text)| timing.done(text));
    // Seconds gone when the file has been run up to `at`.
    let gone = |at: usize| timed.as_ref().map(|timed| timed.gone(at));
    if let Some(timed) = &timed {
        summary.seconds = timed.elapsed.last().copied().unwrap_or(0.0);
        summary.timed = Some(timed.model);
        // The first layer, to the start of the next. The file's note has
        // everything up to there, the start G-code too (GCodeProcessor.cpp
        // `get_first_layer_time`; Orca #17328).
        if let Some(end) = gone(second_layer.unwrap_or(printed)) {
            let start = reached.get(1).and_then(|(at, _)| gone(*at));
            writer.file.first_layer_seconds = end;
            summary.first_layer_seconds = end - start.unwrap_or(0.0);
        }
    }

    // What is slipped into the file now that its time is known: (where, text).
    let mut slipped: Vec<(usize, String)> = Vec::new();
    // How long the layers take, the shortest to the longest.
    if let Some(at) = spread_at {
        let starts: Vec<f64> = (reached[before_layers..].iter())
            .map(|(at, at_speeds)| gone(*at).unwrap_or(*at_speeds))
            .collect();
        let spread = layer_spread::said(&layer_spread::times(&starts, summary.seconds));
        slipped.push((at, spread));
    }
    // And what is put in place of a mark: (from, to, text).
    let mut filled: Vec<(usize, usize, String)> = Vec::new();
    // Progress for the printer's screen: how far through, in percent,
    // and the minutes left, said at the start and at each layer where
    // either has changed (the reference's `M73`). Printers given no
    // profile are not assumed to know the command.
    if settings[first].machine_start_gcode.is_some()
        && settings[first].progress
        && summary.seconds > 0.0
    {
        let mut said = None;
        for (at, at_speeds) in &reached {
            let seconds = gone(*at).unwrap_or(*at_speeds);
            let progress = (
                (100.0 * seconds / summary.seconds).floor() as u32,
                ((summary.seconds - seconds) / 60.0).floor() as u32,
            );
            if said != Some(progress) {
                said = Some(progress);
                slipped.push((*at, format!("M73 P{} R{}\n", progress.0, progress.1)));
            }
        }
    }
    // A tool waiting its turn is kept cooler; it is told to warm up
    // `preheat_time` before it is wanted, as the reference's
    // post-processor tells it (GCodeProcessor.cpp `process_line_T`,
    // `ExportLines::insert_lines`): looking back from the change no
    // further than the last time the tool was taken up (its own `T`
    // line) or the start of the print (`G28`, `G29`, `PRINT_START`,
    // `START_PRINT`); a cooldown of the tool between there and the change is
    // taken out (`; removed M104`), so a tool wanted again within
    // `preheat_time` is not cooled at all. A tool wanted sooner than that
    // after the start is told as soon as the start G-code no longer waits
    // for a heater. The reference says there that it tells such a tool
    // nothing, but takes the change's own seconds for time before it, by
    // which it does tell it on a U1.
    let mut cut: Vec<(usize, usize)> = Vec::new();
    if let (Some(Timed { elapsed, ends, .. }), Some(text)) = (&timed, text) {
        let line_at = |index: usize| {
            let from = if index == 0 { 0 } else { ends[index - 1] };
            &text[from..ends[index]]
        };
        let command = |line: &str| -> String {
            let code = line.split(';').next().unwrap_or_default();
            code.split_whitespace()
                .next()
                .unwrap_or_default()
                .to_owned()
        };
        for (index, (change, tool, temperature)) in changes.iter().enumerate() {
            let wanted = &settings[*tool];
            // Nor where the printer picks the head: the tool to come may
            // get the one that prints (`backtrace_enabled`).
            if (wanted.standby_temperature_delta.is_none() && wanted.idle_temperature.is_none())
                || wanted.preheat_time <= 0.0
                || wanted.any_head
            {
                continue;
            }
            let last = ends.partition_point(|end| *end <= *change);
            // Up to the change, without what it takes itself. The reference
            // means the same (GCodeProcessor.cpp `process_T`), but counts
            // those seconds in where a bare speed stands right before the
            // `T`, as on the U1, and heats that much later than asked.
            let at_change = if last == 0 { 0.0 } else { elapsed[last - 1] };
            let own = format!("T{tool}");
            // RepRapFirmware's words for it (GCodeWriter.cpp
            // `set_temperature`).
            let (word, named) = match wanted.reprap {
                true => ("G10", format!("P{tool}")),
                false => ("M104", own.clone()),
            };
            let stops = |line: &str| {
                let command = command(line);
                command == own
                    || ["G28", "G29", "PRINT_START", "START_PRINT"]
                        .iter()
                        .any(|start| command.eq_ignore_ascii_case(start))
            };
            // Where it was put away before that: at the change after the
            // one that took it up, or the first where the print starts
            // with it. Until then it is printing, and a preheat to another
            // temperature than it prints at (`delta_temperature`) would
            // have it print at that one, as it does in the reference; so
            // that is told no sooner than there.
            let taken = changes[..index].iter().rposition(|(_, to, _)| to == tool);
            let put_away = match taken {
                Some(taken) => changes[taken + 1].0,
                None if *tool == first => changes[0].0,
                None => 0,
            };
            let in_hand = |at: usize| !wanted.xl && wanted.preheat_delta != 0.0 && at < put_away;
            // Back over every line that ends after the moment wanted, for
            // each of the steps it is told in, one after another
            // (`Backtrace`, `preheat_steps`).
            let mut line = last;
            let mut cooled = Vec::new();
            let mut told_at = None;
            for step in 1..=wanted.preheat_steps {
                let ahead = wanted.preheat_time * step as f64 / wanted.preheat_steps as f64;
                let target = at_change - ahead;
                let from = line;
                while line > 0 && elapsed[line - 1] > target && !stops(line_at(line - 1)) {
                    let text = line_at(line - 1);
                    let code = text.split(';').next().unwrap_or_default();
                    let mut words = code.split_whitespace();
                    if words.next() == Some(word)
                        && words.any(|word| word == named)
                        && text.contains("cooldown")
                    {
                        cooled.push(line - 1);
                    }
                    line -= 1;
                }
                // Back as far as the tool was last taken up: not told.
                let start = line == 0 || stops(line_at(line - 1));
                if start && (line == 0 || command(line_at(line - 1)) == own || told_at.is_some()) {
                    break;
                }
                // Back as far as the start: once, after the last wait there,
                // whose length no estimate knows (probing the bed comes
                // before it).
                if start {
                    let waits = |index: &usize| {
                        ["M109", "M190", "M116"].contains(&command(line_at(*index)).as_str())
                    };
                    line = (line..last).rev().find(waits).map_or(line, |wait| wait + 1);
                }
                // Never twice at one time.
                if line == from || told_at == Some(elapsed[line - 1]) {
                    continue;
                }
                told_at = Some(elapsed[line - 1]);
                let early = in_hand(ends[line - 1]);
                let at = if early { put_away } else { ends[line - 1] };
                let lead = at_change - gone(at).unwrap_or(at_change);
                let told = if wanted.xl {
                    // The time until the tool is wanted, by which the
                    // printer decides when to heat; the temperature is the
                    // one it prints at.
                    format!("M104.1 T{tool} P{lead:.0} S{temperature:.0}\n")
                } else {
                    // The change itself waits for the temperature it
                    // prints at.
                    let temperature = (temperature + wanted.preheat_delta).max(0.0);
                    format!("{word} S{temperature:.0} {named} ; preheat T{tool} time: {lead:.0}s\n")
                };
                slipped.push((at, told));
                if early || start {
                    break;
                }
            }
            cut.extend(cooled.iter().map(|index| {
                let from = if *index == 0 { 0 } else { ends[index - 1] };
                (from, ends[*index])
            }));
        }
    }
    // A Bambu Lab printer's header: the time of the print less what comes
    // before its first layer, the whole time, and the time until the first
    // layer is down (GCodeProcessor.cpp,
    // `Estimated_Printing_Time_Placeholder` with `s_IsBBLPrinter`:
    // `machine.time - machine.prepare_time`).
    if let Some(at) = writer.file.estimate_at {
        let before = reached
            .get(1)
            .map_or(0.0, |(start, at_speeds)| gone(*start).unwrap_or(*at_speeds));
        slipped.push((
            at,
            format!(
                "; model printing time: {}; total estimated time: {}\n\
                 ; estimated first layer printing time (normal mode) = {}\n",
                days_hours_minutes_seconds(summary.seconds - before),
                days_hours_minutes_seconds(summary.seconds),
                days_hours_minutes_seconds(writer.file.first_layer_seconds)
            ),
        ));
    }
    // The filament changes left, for a Bambu Lab printer's screen; ahead of
    // the idle nozzle's temperatures where both follow one line.
    if let Some(text) = text {
        let left = changes_left::lines(&text[counted.clone()]);
        slipped.extend((left.into_iter()).map(|(at, line)| (counted.start + at, line)));
    }
    // The idle nozzle of a Bambu Lab printer of two nozzles cooled while
    // the other prints and heated back in time for its turn
    // (`enable_pre_heating`; GCodeProcessor.cpp `plan_pre_cooling`), by
    // the file's time.
    if let (Some(timed), Some(text), Some(params), Some(map)) = (
        &timed,
        text,
        settings[first].pre_heating.as_ref(),
        settings[first].plate.nozzles.as_ref(),
    ) && settings[first].pre_heats()
    {
        for (line, lines) in pre_heating::plan(text, &timed.by_line, params, map) {
            if let Some(end) = timed.ends.get(line) {
                slipped.push((*end, lines.concat()));
            }
        }
    }
    // The figures the templates asked for before they were known.
    let figures = late(&summary, writer.file.fed, writer.file.weight);
    filled.extend(late_marks(&whole, &figures));
    // Each cooldown taken out leaves the reference's note in its place.
    cut.sort_unstable();
    cut.dedup();
    let mut slipped: Vec<(usize, usize, String)> = slipped
        .into_iter()
        .map(|(at, line)| (at, at, line))
        .chain(
            cut.into_iter()
                .map(|(from, to)| (from, to, "; removed M104\n".to_owned())),
        )
        .chain(filled)
        .collect();
    slipped.sort_by_key(|(at, end, _)| (*at, *end));
    let mut from = 0;
    for (at, end, line) in slipped {
        out.write_all(&whole[from..at])?;
        out.write_all(line.as_bytes())?;
        from = end;
    }
    out.write_all(&whole[from..])?;
    if writer.file.estimate_at.is_none() {
        writeln!(
            out,
            "; estimated printing time (normal mode) = {}",
            days_hours_minutes_seconds(summary.seconds)
        )?;
        writeln!(
            out,
            "; estimated first layer printing time (normal mode) = {}",
            days_hours_minutes_seconds(writer.file.first_layer_seconds)
        )?;
    }
    // How the time above was come by, and the plain figure beside it.
    match summary.timed {
        Some(TimeModel::Klipper) => writeln!(
            out,
            "; time planned as Klipper plans, with its minimum cruise ratio; heating is not counted"
        )?,
        Some(TimeModel::Reference) => writeln!(
            out,
            "; time planned with acceleration, as the reference slicer estimates; heating is not counted"
        )?,
        None => {}
    }
    writeln!(
        out,
        "; time at commanded speeds, without acceleration [s] = {:.0}",
        summary.seconds_at_speeds
    )?;
    // Getting ready counts in the time the print is said to take, not in
    // what the file says (GCodeProcessor.cpp `get_time`).
    summary.seconds += (settings[first].limits).map_or(0.0, |limits| limits.prepare_time);
    timings.estimate = started.elapsed();
    Ok((summary, timings, writer.even.take()))
}

/// A layer laid and written: its place in the print, and in its copy where
/// the print goes object by object, and whether it was slowed to cool.
#[derive(Clone, Copy, Debug)]
struct LaidLayer {
    index: usize,
    own: usize,
    slowed: bool,
    /// Whether nothing of an object is on it, nor a raft: supports alone, or
    /// the prime tower over a raft's gap. An object cools through it, and
    /// its time is counted with the next layer's (GCode.cpp
    /// `cooling_buffer_flush`).
    joins: bool,
}

/// The file as it is put together, and what the text of the layers goes
/// through on its way in (GCode.cpp `process_layers`, the filters after the
/// cooling).
struct Output {
    /// Counts the filament up, in absolute extrusion.
    count: Option<absolute::Absolute>,
    whole: Vec<u8>,
    /// Tool changes: where in the file, the tool taken up, its temperature.
    changes: Vec<(usize, usize, f64)>,
    /// The part of the file whose filament changes the printer's screen
    /// counts.
    counted: std::ops::Range<usize>,
    /// Where the note on the layers' times goes.
    spread_at: Option<usize>,
    /// Where each layer starts in the file.
    starts: Vec<usize>,
    /// The part fan told early and kick-started: each layer's finished text
    /// is read again, after the cooling and the spiral (`fan_mover.rs`).
    fan_mover: Option<fan_mover::FanMover>,
    /// Writes the pressure advance that goes by the speed, which is known
    /// by now (`adaptive.rs`).
    advancer: Option<adaptive::Advancer>,
    /// Layer times evened out, which holds back every layer (`layer_time.rs`).
    timer: Option<layer_time::LayerTimer>,
    /// By how much that made each layer longer, in seconds.
    longer: Vec<f64>,
    /// With a printer profile, the file being timed as its firmware will run
    /// it.
    timing: Option<Timing>,
    /// The fans set again after a copy the printer may skip.
    block_fans: Option<block_fans::BlockFans>,
    /// The part fan of a second head that lays a copy, set as the first's
    /// is (`print_mode.rs`).
    copy_fan: Option<String>,
}

impl Output {
    /// Adds a layer's text.
    fn layer(&mut self, layer: LaidLayer, text: Vec<u8>) {
        match &mut self.timer {
            Some(timer) => timer.hold(layer, text),
            None => self.let_out(layer.index, text),
        }
    }

    /// Lets out the layers held back, at the end of the print or of a copy.
    fn flush(&mut self) {
        let Some(timer) = &mut self.timer else {
            return;
        };
        for layer in timer.rest() {
            self.longer[layer.index] = layer.longer;
            self.let_out(layer.index, layer.text);
        }
    }

    fn let_out(&mut self, index: usize, mut text: Vec<u8>) {
        debug_assert_eq!(index, self.starts.len());
        self.starts.push(self.whole.len());
        if let Some(mover) = &mut self.fan_mover {
            text = mover
                .process_layer(&String::from_utf8_lossy(&text))
                .into_bytes();
        }
        if let Some(advancer) = &mut self.advancer {
            text = advancer.layer(&String::from_utf8_lossy(&text)).into_bytes();
        }
        self.between(&text);
        if let Some(timing) = &mut self.timing {
            timing.more(&self.whole);
        }
    }

    /// Adds text from before the layers, or from between two copies, which
    /// leaves `tool` in use. What works on the layers goes by it.
    fn outside(&mut self, text: &[u8], tool: usize) {
        if let Some(timer) = &mut self.timer {
            timer.starts_with(tool, text);
        }
        if let Some(advancer) = &mut self.advancer {
            advancer.pass(text);
        }
        self.between(text);
    }

    /// Adds text to the file, less the notes of where a tool was changed,
    /// which go to `changes`, and the marks round the printer's own G-code;
    /// in absolute extrusion, counted up. The fans are done with by now.
    fn between(&mut self, out: &[u8]) {
        let counted = self.count.as_mut().map(|count| count.convert(out));
        let out = counted.as_deref().unwrap_or(out);
        for line in out.split_inclusive(|byte| *byte == b'\n') {
            if line == absolute::TEMPLATE_START || line == absolute::TEMPLATE_END {
                continue;
            }
            if line.starts_with(layer_time::OBJECT_FLOW.as_bytes()) {
                continue;
            }
            if line == SPREAD_MARK {
                self.spread_at = Some(self.whole.len());
                continue;
            }
            if line == COUNT_FROM || line == COUNT_TO {
                self.counted.end = self.whole.len();
                if line == COUNT_FROM {
                    self.counted.start = self.whole.len();
                }
                continue;
            }
            match line.strip_prefix(CHANGE_MARK) {
                Some(noted) => {
                    let noted = String::from_utf8_lossy(noted);
                    let mut words = noted.split_whitespace();
                    let number = |word: Option<&str>| word.and_then(|word| word[1..].parse().ok());
                    let tool: Option<f64> = number(words.next());
                    let temperature: Option<f64> = number(words.next());
                    if let (Some(tool), Some(temperature)) = (tool, temperature) {
                        (self.changes).push((self.whole.len(), tool as usize, temperature));
                    }
                }
                None => {
                    if let Some(fans) = &mut self.block_fans {
                        self.whole.extend_from_slice(fans.before(line).as_bytes());
                    }
                    self.whole.extend_from_slice(line);
                    if let Some(repeated) =
                        (self.copy_fan.as_ref()).and_then(|fan| print_mode::fan_repeated(line, fan))
                    {
                        self.whole.extend_from_slice(repeated.as_bytes());
                    }
                }
            }
        }
    }
}

/// What a template's moves come to as the reference's cooling reckons a
/// layer (CoolingBuffer.cpp `parse`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct TemplateMoves {
    /// Each move's length across x, y and z, or else the filament's, at
    /// its feed rate, the length of an arc round its centre, and the
    /// waits of `G4`.
    seconds: f64,
    /// Where the moves leave the nozzle across the bed, and at what feed
    /// rate in mm/min.
    end: [f64; 2],
    feedrate: f64,
    /// The height they leave it at, a move after `G91` counted from where
    /// it was (GCodeProcessor.cpp `get_last_z_from_gcode`).
    height: f64,
}

/// [`TemplateMoves`] of a template. `from` is where the nozzle starts, at
/// `height`, with `feedrate` (mm/min) in force.
fn template_seconds(text: &str, from: [f64; 2], height: f64, feedrate: f64) -> TemplateMoves {
    let mut at = [from[0], from[1], height];
    let mut feed = feedrate / 60.0;
    let mut last_feedrate = feedrate;
    let mut absolute = true;
    let mut seconds = 0.0;
    for line in text.lines() {
        let code = line.split(';').next().unwrap_or_default();
        let mut words = code.split_whitespace();
        let Some(command) = words.next() else {
            continue;
        };
        let words: Vec<&str> = words.collect();
        let value = |letter: char| {
            words
                .iter()
                .find_map(|word| word.strip_prefix(letter)?.parse::<f64>().ok())
        };
        match command {
            "G90" => absolute = true,
            "G91" => absolute = false,
            "G4" => {
                seconds += value('S')
                    .or_else(|| value('P').map(|ms| ms / 1000.0))
                    .unwrap_or(0.0);
            }
            "G0" | "G1" | "G2" | "G3" => {
                if let Some(f) = value('F') {
                    feed = f / 60.0;
                    last_feedrate = f;
                }
                let mut to = at;
                for (axis, letter) in ['X', 'Y', 'Z'].into_iter().enumerate() {
                    if let Some(v) = value(letter) {
                        to[axis] = if absolute { v } else { at[axis] + v };
                    }
                }
                let across = match (command, value('I'), value('J')) {
                    ("G2" | "G3", Some(i), Some(j)) => {
                        let centre = [at[0] + i, at[1] + j];
                        let radius = i.hypot(j);
                        let start = (at[1] - centre[1]).atan2(at[0] - centre[0]);
                        let end = (to[1] - centre[1]).atan2(to[0] - centre[0]);
                        // One that ends where it starts goes all the way
                        // round (Circle.cpp `calc_arc_radian`): a Bambu Lab
                        // template's "spiral lift a little" is one.
                        let closed = (to[0] - at[0]).hypot(to[1] - at[1]) < 1e-6;
                        let mut sweep = if closed {
                            std::f64::consts::TAU
                        } else if command == "G3" {
                            end - start
                        } else {
                            start - end
                        };
                        if sweep < 0.0 {
                            sweep += std::f64::consts::TAU;
                        }
                        radius * sweep
                    }
                    _ => (to[0] - at[0]).hypot(to[1] - at[1]),
                };
                let length = across.hypot(to[2] - at[2]);
                let length = if length > 0.0 {
                    length
                } else {
                    value('E').map_or(0.0, f64::abs)
                };
                if length > 0.0 && feed > 0.0 {
                    seconds += length / feed;
                }
                at = to;
            }
            _ => {}
        }
    }
    TemplateMoves {
        seconds,
        end: [at[0], at[1]],
        feedrate: last_feedrate,
        height: at[2],
    }
}

/// The height a template's moves leave the head at that starts at `from`:
/// None where neither says.
fn height_after(text: &str, from: Option<f64>) -> Option<f64> {
    // Not a number stays so until a move names a height.
    let start = from.unwrap_or(f64::NAN);
    let height = template_seconds(text, [0.0, 0.0], start, 0.0).height;
    (!height.is_nan()).then_some(height)
}

/// The way a Bambu Lab printer's head goes to its filament cutter and back
/// past the objects (GCode.cpp `get_path_of_change_filament`), for the
/// change G-code's `travel_point_1_x` to `_3_y`: a gap between the
/// objects' spans across the bed nearest the end of `start_end_points`.
fn change_path(s: &PrintSettings) -> [[f64; 2]; 3] {
    let safe = [[54.0, 0.0], [54.0, 0.0], [54.0, 245.0]];
    let pairs = |key: &str| -> Vec<[f64; 2]> {
        s.variables
            .list(key)
            .unwrap_or(&[])
            .iter()
            .filter_map(|point| {
                let text = point.to_string();
                let (x, y) = text.trim().split_once('x')?;
                Some([x.trim().parse().ok()?, y.trim().parse().ok()?])
            })
            .collect()
    };
    let (ends, cutter) = (pairs("start_end_points"), pairs("bed_exclude_area"));
    if ends.len() != 2 || cutter.len() != 4 {
        return safe;
    }
    let (start_x, end_x, end_y) = (ends[0][0], ends[1][0], ends[1][1]);
    let cutter_y = cutter[2][1] + 2.0;
    let mut from_left = true;
    let mut spans: Vec<(f64, f64)> = Vec::new();
    // And past each copy's own prime tower, no taller than the copy.
    let towers: Vec<[f64; 4]> = (s.plate.by_object.iter())
        .filter_map(|run| run.tower.as_ref()?.ground())
        .collect();
    for [min_x, min_y, max_x, _] in s.plate.objects.iter().chain(&towers) {
        if *min_x < start_x && *min_y < cutter_y {
            from_left = false;
        }
        let mut span = (min_x - 2.0, max_x + 2.0);
        let mut kept = Vec::new();
        for other in spans {
            if other.1 >= span.0 && other.0 <= span.1 {
                span = (other.0.min(span.0), other.1.max(span.1));
            } else {
                kept.push(other);
            }
        }
        kept.push(span);
        spans = kept;
    }
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut open = Vec::new();
    let mut at = 0.0;
    for (low, high) in &spans {
        if *low > at {
            open.push((at, *low));
        }
        at = *high;
    }
    open.push((at, 255.0));
    let mut path = 255.0_f64;
    for (low, high) in open {
        if low > end_x {
            let gap = low - end_x;
            path = if (end_x - path).abs() < gap {
                path
            } else {
                low
            };
            break;
        } else if high >= end_x {
            path = end_x;
            break;
        } else if !from_left && high < start_x {
            continue;
        } else {
            path = high;
        }
    }
    if path < start_x {
        [[start_x, cutter_y], [path, cutter_y], [path, end_y]]
    } else {
        [[path, 0.0], [path, 0.0], [path, end_y]]
    }
}

/// The comments that mark the parts of a file.
struct Tags {
    feature: &'static str,
    wipe_start: &'static str,
    wipe_end: &'static str,
    pause: &'static str,
    custom: &'static str,
}

const TAGS: Tags = Tags {
    feature: ";TYPE:",
    wipe_start: ";WIPE_START",
    wipe_end: ";WIPE_END",
    pause: ";PAUSE_PRINT",
    custom: ";CUSTOM_GCODE",
};

const BAMBU_TAGS: Tags = Tags {
    feature: "; FEATURE: ",
    wipe_start: "; WIPE_START",
    wipe_end: "; WIPE_END",
    pause: "; PAUSE_PRINTING",
    custom: "; CUSTOM_GCODE",
};

/// The box around everything a layer extrudes, in mm: min x, min y, max x, max y.
fn extent(layer: &Layer<'_>) -> Option<[f64; 4]> {
    let walls = layer
        .around
        .iter()
        .chain(layer.loops)
        .flat_map(|wall| &wall.polygon.points);
    let fills = layer
        .tower
        .iter()
        .chain(layer.support)
        .chain(layer.paths)
        .flat_map(|path| &path.points);
    walls
        .chain(fills)
        .map(|p| (unscaled(p.x), unscaled(p.y)))
        .fold(None, |extent, (x, y)| {
            let [min_x, min_y, max_x, max_y] = extent.unwrap_or([x, y, x, y]);
            Some([min_x.min(x), min_y.min(y), max_x.max(x), max_y.max(y)])
        })
}

/// Whether a piece of G-code sets pressure advance itself, in any of the
/// ways the firmwares take it.
/// Whether G-code sets the chamber's temperature itself: a line that is
/// `M141` or `M191` (GCode.cpp `custom_gcode_sets_temperature`).
fn sets_chamber(text: &str) -> bool {
    text.lines().any(|line| {
        let Some(rest) = line.trim_start_matches([' ', '\t']).strip_prefix('M') else {
            return false;
        };
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        matches!(rest[..digits].parse::<u32>(), Ok(141 | 191))
    })
}

/// Whether a line of G-code starts with one of these commands.
fn sets_command(text: &str, commands: &[&str]) -> bool {
    text.lines().any(|line| {
        let code = line.split(';').next().unwrap_or_default();
        (code.split_whitespace().next())
            .is_some_and(|word| (commands.iter()).any(|command| word.eq_ignore_ascii_case(command)))
    })
}

/// Whether a start G-code that sets no temperature may still heat the
/// nozzle, or wait for it, unseen: by another firmware's word for it, by
/// what is stored on the printer, or by a line that is no G, M or T command,
/// such as `START_PRINT` (GCode.cpp `start_gcode_may_wait_for_nozzle`).
fn may_wait_for_nozzle(text: &str) -> bool {
    text.lines().any(|line| {
        let line = line.trim_start_matches([' ', '\t', '\r']);
        // Comments, and what is for a host program (OctoPrint's `@pause`).
        if line.is_empty() || line.starts_with([';', '(', '%', '@']) {
            return false;
        }
        let digits = line.get(1..).map_or("", |rest| {
            &rest[..rest.bytes().take_while(u8::is_ascii_digit).count()]
        });
        let code: Option<u32> = digits.parse().ok();
        match (line.as_bytes()[0].to_ascii_uppercase(), code) {
            // Calls a macro.
            (b'G', Some(code)) => code == 65,
            // Waits (M6, M116, M133), runs a macro (M98, M810 to M819) or a
            // file on the card (M32).
            (b'M', Some(code)) => {
                matches!(code, 6 | 32 | 98 | 116 | 133 | 810..=819)
            }
            (b'T', Some(_)) => false,
            _ => true,
        }
    })
}

/// Whether G-code sets the jerk itself, which the writer then forgets
/// (GCode.cpp `custom_gcode_motion_state_changes`): `M205`, `M207` or
/// `M566` with an X or a Y, or `SET_VELOCITY_LIMIT` with a corner velocity.
fn sets_jerk(text: &str) -> bool {
    text.lines().any(|line| {
        let code = line.split(';').next().unwrap_or("");
        let Some(command) = code.split_whitespace().next() else {
            return false;
        };
        if ["M205", "M207", "M566"]
            .iter()
            .any(|jerk| command.eq_ignore_ascii_case(jerk))
        {
            code.contains(['X', 'x', 'Y', 'y'])
        } else {
            command.eq_ignore_ascii_case("SET_VELOCITY_LIMIT")
                && code
                    .to_ascii_uppercase()
                    .contains("SQUARE_CORNER_VELOCITY=")
        }
    })
}

/// Whether G-code moves at a speed of its own, which is then the one in
/// force: the writer's next move is to say its own.
fn sets_speed(text: &str) -> bool {
    text.lines().any(|line| {
        let mut words = line.split(';').next().unwrap_or("").split_whitespace();
        words.next().is_some_and(|command| {
            ["G0", "G1", "G2", "G3"]
                .iter()
                .any(|own| command.eq_ignore_ascii_case(own))
        }) && words.any(|word| word.starts_with(['F', 'f']))
    })
}

/// Whether G-code sets an acceleration itself, which the writer then
/// forgets (GCode.cpp `custom_gcode_motion_state_changes`): `M201`,
/// `M202` or `M204`, or `SET_VELOCITY_LIMIT` with an acceleration.
fn sets_acceleration(text: &str) -> bool {
    text.lines().any(|line| {
        let code = line.split(';').next().unwrap_or("");
        let command = code.split_whitespace().next().unwrap_or_default();
        ["M201", "M202", "M204"]
            .iter()
            .any(|set| command.eq_ignore_ascii_case(set))
            || command.eq_ignore_ascii_case("SET_VELOCITY_LIMIT")
                && code.to_ascii_uppercase().contains("ACCEL=")
    })
}

fn sets_pressure_advance(text: &str) -> bool {
    ["SET_PRESSURE_ADVANCE", "M900", "M572", "M233"]
        .iter()
        .any(|command| text.contains(command))
}

/// Where the writer is with the marks that ask for the pressure advance to be
/// looked at again (GCode.cpp `m_multi_flow_segment_path_pa_set` and the
/// average beside it).
#[derive(Clone, Copy, Debug, Default)]
struct AdvanceState {
    /// At the next line, whatever it is: a wall or line begins.
    due: bool,
    /// The wall being laid is more than one path, and only its start counts.
    held: bool,
    /// Its flow is to be averaged over the stretches it is measured into.
    whole: bool,
    /// Its flow in mm³/mm all round.
    average: Option<f64>,
    /// The last line's kind, speed and flow.
    role: Option<Role>,
    line: (f64, f64),
    /// The acceleration near an overhang begins or ends with the next move.
    ramped: bool,
}

/// How fast a line is laid and how hard the printer may accelerate into it.
#[derive(Clone, Copy)]
struct Motion {
    /// In mm/s.
    speed: f64,
    /// In mm/s²; zero leaves the printer's setting alone.
    acceleration: f64,
    /// Whether it is slower than its path for what lies under it, and kept
    /// so where layers are brought to one time (`even.rs`).
    slowed: bool,
}

struct Writer<'a> {
    /// The text of the part being written; handed on a layer at a time.
    out: Vec<u8>,
    /// G-code set at layers, by the layer's top.
    codes: &'a [AtLayer],
    /// The settings for each filament, and those of the one in use.
    all: &'a [PrintSettings],
    /// The settings of the regions that have their own
    /// ([`Layer::region`]).
    regions: &'a [PrintSettings],
    settings: &'a PrintSettings,
    /// What templates can refer to; the layer's number and height change as it goes.
    variables: Variables,
    /// Cross-section of the filament in mm².
    filament_area: f64,
    /// Added to every height the nozzle is sent to: the printer's and the
    /// first printing filament's Z offset ([`PrintSettings::z_offset`]).
    /// The layers' own heights, their tags and what templates are told
    /// (`layer_z`, `max_layer_z`) are without it, as the reference's.
    z_offset: f64,
    state: State,
    /// How the layer being written spends its time.
    /// Times each layer for its cooling (`clock.rs`).
    clock: clock::Clock,
    /// Where in `out` each of the layer's lines starts that the cooling
    /// may slow.
    free: Vec<usize>,
    /// Which of them are contoured lines whose speed says how tall they
    /// are, which are slowed in proportion ([`cooling::Line::scaled`]).
    scaled: Vec<usize>,
    /// Where in `out` the layer's timing starts.
    timed_from: usize,
    /// What holds the travel in hand back for its height (`height.rs`).
    limit: Option<height::Limit>,
    /// Extrusion rate smoothing, where asked (`smoothing.rs`).
    smoother: Option<smoothing::Smoother>,
    /// Whether the layer has started extruding; time before that is not the layer's.
    extruding: bool,
    /// How many tool changes there had been when the layer started.
    tool_changes_before: usize,
    /// What the layer's extrusion speeds are held to, for each filament;
    /// empty if the layer is not slowed.
    slowdowns: Vec<Slowdown>,
    /// The filaments whose outer walls are held out of the speeds the
    /// printer rings at while the rest of the layer is slowed: those laid
    /// at the first speed or faster go at the second. Empty if none are.
    held_walls: Vec<Option<(f64, f64)>>,
    /// Every layer brought to one time, where asked (`even.rs`); the factor
    /// for the inner lines of the layer being laid, if it is one of those;
    /// and how far the speed of each line of `free` may then be moved.
    even: Option<even::Run>,
    factor: Option<f64>,
    reaches: Vec<Option<even::Reach>>,
    /// Whether the layer may end with a wait for that.
    evens_out: bool,
    /// Whether the layer just written ends with a wait.
    paused: bool,
    /// Whether the layer ends with the tower that is there for the time its
    /// loops take.
    tower_last: bool,
    /// While such a tower's visit is laid, above its first layer: how much
    /// plastic a second its last loop is to take, in mm³/s, 0 where nothing
    /// says ([`Layer::time_tower`]).
    loop_rate: Option<f64>,
    /// With `resonance_avoidance`, the speeds of the layer's outer walls
    /// that may be slowed, each with its filament.
    wall_speeds: Vec<(usize, f64)>,
    /// For each filament, the last entry of the print that uses it.
    last_use: Vec<usize>,
    /// Printing object by object, the filaments whose heaters only the later
    /// objects use, in order.
    later_tools: Vec<usize>,
    /// What the file's first and last lines say about the print.
    file: FileInfo,
    /// The outline of the layer beneath the one being written.
    below: Option<overhang::Below>,
    /// What of it holds walls up, where that is not all of it
    /// ([`Layer::held_by`]).
    held_by: Option<overhang::Below>,
    /// Where the outlines `below` and `held_by` were made of are kept, and
    /// their lengths.
    lain_on: ((usize, usize), Option<(usize, usize)>),
    /// The outlines the layers about to be written lie on, made ready to be
    /// measured against, by where they are kept (`shared_pass.rs`).
    laid_out: HashMap<(usize, usize), overhang::Below>,
    /// Where the part being written has slabs of several layers laid as one,
    /// how high its layer is: higher walls are slabs.
    part_height: Option<f64>,
    /// Where there is support material under the layer being written.
    ground: Option<overhang::Ground>,
    /// Where each layer's edges are expected to curl up; empty where no
    /// line is slowed over them.
    curled: Vec<curled::Pieces>,
    /// What each outer wall's seam is chosen by (`seam_plan.rs`).
    seams: seam_plan::Plan,
    /// The lines the layer's inner walls are printed with, when it has any:
    /// one of each height, the first of it.
    inner_walls: Vec<Flow>,
    /// Walls measured against it so far this layer, each with what tells
    /// it apart, and how many of them the pass being written has used: a
    /// layer laid out a second time, slower, measures nothing again.
    measured: Vec<(Measured, Vec<Run>)>,
    /// The outer wall being laid where it has an acceleration of its own
    /// near its overhangs.
    ramp: Option<overhang_ramp::Ramp>,
    measured_used: usize,
    /// The arcs of the layers being written, fitted ahead of laying
    /// them: for each wall loop and line, by where it is kept and, for a
    /// loop, whether it is laid the other way round from how its points
    /// run. A layer laid out a second time, slower, fits nothing again.
    fits: HashMap<(usize, bool), arc::Fitted>,
    /// The box round an arc that was found to leave the bed, in mm; the
    /// file is then not written.
    off_bed: Option<[f64; 4]>,
    /// What each entry's travel is routed by, where travel is to go
    /// round the inside of the walls; none where it goes straight.
    slices: &'a [Slices<'a>],
    /// What hangs over the edge of the layer beneath on the layer being
    /// written and those just under it (`hanging.rs`).
    hanging: Vec<&'a [ExPolygon]>,
    /// The layers being written made ready to route on, the first of
    /// them layer `routes_from` of the print (`avoid.rs`).
    routes: Vec<edge_avoid::Layer>,
    routes_from: usize,
    /// The ways found so far on the layer being written, by where a
    /// move starts and ends and what kind it is.
    ways: HashMap<(Point2, Point2, Kind), Vec<Point2>>,
    /// The areas a way round is asked to stay within on the layers made
    /// ready to route on, by where they are kept.
    shelters: HashMap<(usize, usize), edge_avoid::Shelter>,
    /// The lines of the layer being written that are contoured in
    /// height, by where they are kept (`contour.rs`).
    contoured: HashMap<usize, std::sync::Arc<edge_contour::Profile>>,
    /// How many layers the print has, all filaments' together, which a
    /// calibration's per-layer values are spread over (GCode.cpp
    /// `m_layer_count`).
    layer_count: usize,
    /// Whether the layer being laid is turned into a spiral
    /// (`spiral_mode`, GCode.cpp `spiral_vase_enable`): its loop is then
    /// not clipped short of its seam (`m_enable_loop_clipping`).
    spiral_layer: bool,
    /// Printing object by object: the layer being written's number among
    /// its copy's layers, and how many that copy has. What goes by the
    /// first layers (speeds, fans, temperatures) goes by it; the layer's
    /// number in the file goes on counting (GCode.cpp `m_layer_index`,
    /// `layer.id()`). None for a print laid layer by layer.
    object_layer: Option<(usize, usize)>,
    /// Printing object by object: the run of [`Plate::by_object`] being
    /// written.
    current_run: Option<usize>,
    /// The timelapse photos of a Bambu Lab printer of two nozzles
    /// (`timelapse`); none elsewhere.
    photos: Option<timelapse::Photos>,
    /// What finds the safe spot for any other printer's timelapse G-code
    /// that names it ([`timelapse::asks_for_a_spot`]).
    spots: Option<timelapse::Photos>,
    /// The time the layer being laid may wait up to at its end, in seconds
    /// (`pause.rs`); 0 where it does not wait.
    wait_target: f64,
    /// What short layers wait for where the layers are not brought to one
    /// time.
    waits: Option<even::Waits>,
}

/// What the file says about the print outside its G-code.
#[derive(Clone, Debug, Default)]
struct FileInfo {
    layers: usize,
    /// Height of the top of the print, and of its first layer, in mm.
    top: f64,
    first_layer_height: f64,
    /// The filaments used, counting from 1.
    filaments: Vec<usize>,
    /// The filament the print starts with, counting from 0.
    starts_with: usize,
    /// How long it takes until the first layer is down, in seconds.
    first_layer_seconds: f64,
    /// Line widths in mm as the file's opening lines give them, each
    /// with the name the reference gives it; only those the print has.
    widths: Vec<(&'static str, f64)>,
    /// Where in the file a Bambu Lab printer's header says how long the
    /// print takes, once that is known.
    estimate_at: Option<usize>,
    /// The hottest bed any filament of the first layer asks for.
    first_layer_bed: Option<f64>,
    /// The hottest bed the same filaments ask for above the first layer.
    other_layers_bed: Option<f64>,
    /// What the whole print feeds, in mm of filament, and weighs in
    /// grams where every filament's density is known, both with what the
    /// printer's G-code flushes.
    fed: f64,
    weight: Option<f64>,
    /// How long the copies' definitions are that follow the start of
    /// the executable block, which the first progress line comes after.
    defines: usize,
}

/// What tells one measured wall from another: where it starts and ends,
/// how many points it has, its kind and its width.
type Measured = (Point2, Point2, usize, Role, u64);

/// A stretch of a wall measured against the layer beneath, as it is to
/// be laid.
#[derive(Clone, Debug)]
struct Run {
    points: Vec<Point2>,
    /// Whether it hangs clear of the layer beneath, and so is laid as an
    /// overhang wall.
    clear: bool,
    /// Whether it hangs clear but lies on support material, and is laid as
    /// the wall it is (`clear` is then not set).
    landed: bool,
    /// Whether nothing at all holds it up, over air and not along a
    /// straight line, and it goes at a speed of its own
    /// (`overhang_totally_speed`).
    curve: bool,
    /// The points it is written by, with their speeds and cover, where
    /// its speed or its fan changes on the way; empty where it is laid
    /// at one speed along its own points (GCode.cpp `_extrude`,
    /// `variable_speed`).
    readings: Vec<overhang::Reading>,
    /// For a stretch laid at one speed, whether so little of it is
    /// supported that it gets the overhang fan
    /// (`path_overhang_fan_active`).
    cooled: bool,
}

/// A wall loop as a path once round from its seam, and the stretches of it
/// that hang over air, found out when one is asked about.
#[derive(Debug)]
struct Round {
    points: Vec<Point2>,
    role: Role,
    width: f64,
    marks: std::sync::OnceLock<Vec<overhang::Hanging>>,
}

/// How a wall measured against the layer beneath is laid: as itself
/// where it is supported, and as a bridge where it hangs clear.
#[derive(Clone, Copy)]
struct Laid<'a> {
    role: Role,
    flow: &'a Flow,
    motion: Motion,
    /// The line and motion of a stretch that hangs clear.
    bridge: &'a Flow,
    over_air: Motion,
    /// The motion of a stretch over air that is no straight line, where
    /// those have one of their own.
    over_curve: Option<Motion>,
    /// The motion of a stretch that lies on support material.
    on_support: Motion,
    /// Whether the wall gets the overhang fan wherever it goes, and
    /// whether there is an overhang fan at all.
    cooled: bool,
    fan: bool,
    /// The fan comes on where no more than this share of the wall's
    /// width is supported; none when it does not go by that.
    fan_at: Option<f32>,
}

impl<'a> Laid<'a> {
    /// What a stretch is laid as, with what line and how fast.
    fn of(&self, run: &Run) -> (Role, &'a Flow, Motion) {
        if run.landed {
            (Role::OverSupportPerimeter, self.flow, self.on_support)
        } else {
            let (role, flow, motion) = if run.clear {
                (Role::OverhangPerimeter, self.bridge, self.over_air)
            } else {
                (self.role, self.flow, self.motion)
            };
            let own = self.over_curve.filter(|_| run.curve);
            (role, flow, own.unwrap_or(motion))
        }
    }

    /// Whether the overhang fan is on at a point of a stretch with this
    /// much of its width supported (GCode.cpp `overhang_fan_on_at`).
    fn fan_on(&self, clear: bool, cover: f32) -> bool {
        if clear {
            self.fan
        } else {
            self.cooled || self.fan_at.is_some_and(|at| cover <= at)
        }
    }
}

/// How far a filament put away is pulled back (Extruder.hpp `Retraction`).
#[derive(Clone, Copy, Debug, Default)]
struct Pulled {
    back: bool,
    length: f64,
    /// How much more than that is pushed on with it, and whether that is a
    /// change's.
    extra: f64,
    of_change: bool,
}

impl Pulled {
    fn in_all(self) -> f64 {
        if self.back { self.length } else { 0.0 }
    }
}

/// Where the machine stands as the text is written. Kept apart so a layer
/// can be laid out once to see how long it takes and then again, slower.
#[derive(Clone, Debug, Default)]
struct State {
    /// How much of the brim being laid is laid, where its object says so
    /// itself (`Plate::brim_flow`).
    brim_flow: Option<f64>,
    /// How the wall being laid stands among bricks (`offset_layers`).
    brick: Brick,
    /// The copy last printed of, by its label, on this layer or one before.
    last_copy: Option<usize>,
    /// Where the nozzle is, once it has been anywhere.
    position: Option<Point2>,
    /// Where the writer last had it, in the file's coordinates, for the
    /// templates written while `position` is unknown
    /// ([`Writer::place`]).
    last_place: [f64; 3],
    /// Where a template that moved the head across left it, in the
    /// file's own coordinates, while `position` is unknown for it: what
    /// the next travel's time is reckoned from, as the reference's
    /// cooling follows the template's moves (CoolingBuffer.cpp `parse`).
    left_at: Option<[f64; 2]>,
    /// The height the last tool change left the head at, as far as its
    /// template's moves say: where it is while `height` is unknown
    /// ([`Writer::head_height`]). None where nothing has said yet.
    changed_at: Option<f64>,
    /// The lift the retraction before that change asked for, which no
    /// travel had made by then: 0 with none.
    lift_due: f64,
    /// Where a change on Bambu's tower leaves the head for its template:
    /// where the purge starts (`tool_change_start_pos`).
    after_change: Option<Point2>,
    /// Whether the layer being written has had its timelapse picture.
    pictured: bool,
    /// With a farthest-point timelapse, where the layer reaches farthest
    /// from the camera, while its picture is still to be taken there
    /// ([`Writer::farthest_timelapse`]).
    farthest: Option<Point2>,
    /// How many times a tool has been taken up, the first included.
    swaps: usize,
    /// The temperature the last change's own G-code left the tool at and
    /// waited for ([`waited_for`]).
    change_waited: Option<i32>,
    /// Which layer of the print is being written, and how its next
    /// travel is routed.
    layer: usize,
    routing: avoid::Routing,
    /// The current layer's height above the bed.
    z: f64,
    /// How high the nozzle actually is, once a move has said.
    height: Option<f64>,
    /// The stretch of a scarf seam being laid, and how far along it the
    /// nozzle is (`scarf.rs`).
    slope: Option<scarf::Slope>,
    /// The line contoured in height being laid (`contour.rs`), and the
    /// heights of the one `wipe_path` is the end of, where it was.
    contour: Option<contour::Laying>,
    wipe_heights: Option<std::sync::Arc<edge_contour::Profile>>,
    first_layer: bool,
    /// The speed of the wall loop being laid, where it is small enough
    /// to have one of its own (`small_perimeter_speed`).
    small_wall: Option<f64>,
    /// Whether the wall at hand starts back from the one it lies behind
    /// where seams are staggered ([`Writer::staggered_back`]).
    stagger_back: bool,
    /// The wall loop being laid, whole, where its stretches over air may
    /// have a speed of their own.
    round: Option<std::sync::Arc<Round>>,
    /// That speed, while the motion it makes is worked out.
    over_curve: Option<f64>,
    /// What the pressure advance is next looked at for (`adaptive.rs`).
    advance: AdvanceState,
    /// The speed of the support line being laid, where it is short
    /// enough to have one of its own (`small_support_perimeter_speed`).
    small_support: Option<f64>,
    /// The speed of the wall loop being laid, where it goes round a
    /// circle the auto circle compensation resized (`circle.rs`).
    circle_wall: Option<f64>,
    /// Whether the fill line being laid has its short moves thinned
    /// (`small_area.rs`).
    short_lines: bool,
    /// Whether the line being laid is of a bridge's waves.
    waves: bool,
    /// The tool in use.
    tool: usize,
    /// How far the filament of each tool put away was left pulled back, or
    /// that of each path where there are `paths`.
    parked: Vec<Pulled>,
    paths: Option<two_nozzles::Paths>,
    /// On a printer of two nozzles, what each nozzle holds
    /// (`two_nozzles`).
    held: two_nozzles::Held,
    /// On a printer whose tools share its heads, the tool each head
    /// printed with last (`ace_purge`).
    ace: ace_purge::Held,
    tool_changes: usize,
    /// The top of the highest layer begun so far, which a printer's
    /// change G-code is given as `max_layer_z` (GCode.cpp
    /// `m_max_layer_z`).
    max_z: f64,
    /// The top of the layer being laid (`Layer::z`).
    top: f64,
    /// The support interfaces' own fan speed, while it is on.
    interface_fan: Option<u8>,
    /// The temperature a one-nozzle printer's tower last set, which it
    /// does not set again above the first layer (WipeTower2.cpp
    /// `m_old_temperature`).
    tower_temperature: Option<f64>,
    /// What each filament has had extruded so far, in mm and in mm³.
    used: Vec<(f64, f64)>,
    /// What of that the prime tower and a calibration's own drawing took,
    /// which templates are not told of (`file_vars`).
    apart: Vec<(f64, f64)>,
    /// What of `used` went into the supports and the prime tower, in mm³.
    beside: Vec<(f64, f64)>,
    /// What the printer's own G-code has flushed of each filament, as
    /// the reference's G-code processor counts it.
    flushed: flush::Flushed,
    retracted: bool,
    /// How far the filament is pulled back while `retracted`.
    retracted_length: f64,
    /// How much more than that is pushed back (`retract_restart_extra`,
    /// after a change of filament `retract_restart_extra_toolchange`),
    /// less where it is below zero.
    restart_extra: f64,
    /// `restart_extra` is a change's, not yet pushed on.
    extra_of_change: bool,
    /// The retraction is one a template says it left (`e_retracted`) or
    /// a change of filament made, which may be less than the next travel
    /// wants.
    retraction_set: bool,
    /// The change being made leaves the wait for its tool to the prime
    /// tower (`tower_wait.rs`).
    waits_at_tower: bool,
    /// The retraction length a calibration sets from a layer on, in place
    /// of the filament's (GCode.cpp `process_layer`,
    /// `Calib_Retraction_tower`: `writer().config.apply`).
    calibration_retraction: Option<f64>,
    /// The outer wall's speed a calibration sets from a layer on, in place
    /// of the process's (GCode.cpp `process_layer`, `Calib_VFA_Tower` and
    /// `Calib_Vol_speed_Tower`: `m_calib_config`).
    calibration_outer_wall_speed: Option<f64>,
    /// The jerk last set (GCodeWriter.cpp `m_last_jerk`): by the process's
    /// jerks ([`PrintSettings::jerks`]) or the cornering calibration; 0
    /// once a template has set one of its own.
    jerk: f64,
    /// The stringing grid's band last set (GCode.cpp
    /// `m_temp_retract_last_band`).
    stringing_band: Option<usize>,
    /// Whether a column of the stringing grid has set its retraction
    /// (`m_temp_retract_saved_retract`): the filament's is given back
    /// after it, for anything else and at the end.
    stringing_set: bool,
    /// Whether the nozzle holds molten plastic that would ooze on a travel:
    /// true once anything is extruded, or once the machine's start G-code
    /// has run, since that purges.
    primed: bool,
    /// A lift decided on at retraction, to be made by the travel that follows.
    pending_lift: Option<Lift>,
    /// How far up that lift goes: by the settings in force where it was
    /// asked for (GCodeWriter.cpp `lazy_lift`, `m_to_lift`).
    pending_hop: f64,
    /// The pressure advance in force where it is an object's own, and the
    /// tool it was set for.
    object_advance: Option<(usize, f64)>,
    /// The nozzle temperature an object has set of its own inside a layer,
    /// with the tool it is for.
    object_heat: Option<(usize, f64)>,
    /// The object's own volumetric limit, where the layers are to be
    /// retimed.
    object_flow: Option<f64>,
    /// Whether the layer being written is its object's first.
    on_bed: bool,
    /// Whose cooling is in force where it is an object's own.
    object_cooling: Option<fans::Cooling>,
    /// The pass being printed, where the layer is one (`shared_pass.rs`).
    pass: Option<shared_pass::Visiting>,
    /// Down on a prime tower that stands lower than the layer
    /// ([`Layer::tower_z`]): the layer's height, to go back up to.
    lowered: Option<f64>,
    /// Whether the tower's lines go at the first layer's speed
    /// ([`Layer::tower_first`]).
    tower_first: bool,
    /// Whether what is laid on the tower is its wall, or a loop round or
    /// inside it.
    tower_wall: bool,
    /// Whether the nozzle is at the corner of the block a tool is rammed in,
    /// brought there by the tower's own moves with its filament pushed on
    /// ([`Writer::tower_before`]).
    at_ram: bool,
    /// The speed of the loop the tower's visit ends with, in mm/s, while that
    /// is laid ([`Layer::time_tower`]).
    last_loop: Option<f64>,
    /// What was just printed, in the order the wipe retraces it.
    wipe_path: Vec<Point2>,
    /// Speed of the line just printed, before any slowdown, in mm/s.
    line_speed: f64,
    /// The speed the region that line was laid for has its nozzle wiped
    /// at, where it sets one ([`PrintSettings::wipe_speed`]): the wipe
    /// comes once the region is done with.
    wipe_speed: Option<f64>,
    /// The last feedrate written, in mm/min.
    feedrate: f64,
    /// The last acceleration written, in mm/s²: the printing one, and
    /// travel's too where the firmware has no travel acceleration apart.
    acceleration: f64,
    /// The last travel acceleration written where the firmware has one
    /// apart from the printing one (`AccelerationForm::separate_travel`).
    travel_acceleration: f64,
    /// The last layer speeds written for the fans.
    fans: fans::Running,
    /// Whether the fan has been asked to run for an overhang or a bridge,
    /// and whether that is one over sparse fill.
    over_air: Option<bool>,
    /// Whether the path in hand is a bridge over sparse fill.
    inside: bool,
    role: Option<Role>,
    /// The kind of the last line that was not the prime tower's, which
    /// the G-code for a change of kind goes by (GCode.cpp
    /// `m_last_extrusion_role`).
    line_role: Option<Role>,
    /// The same but for gap fill, which does not count for where the
    /// nozzle lifts (GCode.cpp `m_last_notgapfill_extrusion_role`).
    surface: Option<Role>,
    /// Whether that G-code has set an acceleration, or a jerk, which the
    /// writer goes on from only up to the next path.
    forgotten: (bool, bool),
    width: f64,
    /// The height last said in the file (`Settings::own_heights`).
    height_tag: f64,
    /// Whether the prime tower said one since the layer began: from there
    /// on each line whose own is another says it, a bridge's first and
    /// what follows that (GCode.cpp `_extrude`, `m_last_height`).
    height_of_tower: bool,
    /// The top last said at a layer change (GCode.cpp `m_last_layer_z`).
    layer_top: f64,
    summary: Summary,
    /// What is still to be written of the labels of the copies (see
    /// `labels.rs`): the start of the copy begun, with its first travel
    /// or line, and the stop of the one finished, with the next travel.
    label_start: Option<String>,
    label_end: Option<String>,
    /// What those blocks leave behind, on a printer that drops them.
    blocks: labels::Neutral,
    /// Printing object by object: whether the copy being printed has had
    /// its second layer's things (power-loss recovery opened; GCode.cpp
    /// `m_second_layer_things_done`).
    second_layer_done: bool,
    /// The bed temperature this print last set, once it has set one
    /// (GCodeWriter.cpp `m_last_bed_temperature`); see `bed_on_record`.
    bed_set: Option<f64>,
}

impl<'a> Writer<'a> {
    /// What follows is written by `all`, the settings of each filament: the
    /// plate's, or those of a copy with a prime tower of its own.
    fn of_plate(&mut self, all: &'a [PrintSettings]) {
        self.all = all;
        self.settings = &all[self.state.tool];
    }
}

impl<'a> Writer<'a> {
    /// How the copies are labelled for cancelling, where they are and
    /// there are copies to label.
    fn labelling(&self) -> Option<Labelling> {
        self.all
            .first()
            .and_then(|first| first.labels.filter(|_| !first.plate.labels.is_empty()))
    }

    /// The commands that set a nozzle's temperature.
    fn nozzle_commands(&self) -> &'static [&'static str] {
        if self.settings.reprap {
            &["M104", "M109", "G10"]
        } else {
            &["M104", "M109"]
        }
    }

    /// The `T` of a temperature for `filament`: its own number where each
    /// has a tool, and on a Bambu Lab printer of two nozzles that of the
    /// nozzle it prints from, as the printer numbers them: `T2` is no nozzle
    /// there, and `T1` may be the other one (GCode.cpp
    /// `temperature_tool_for_filament`).
    fn heater(&self, filament: usize) -> usize {
        let Some(map) = &self.all[0].plate.nozzles else {
            return filament;
        };
        let extruder = map.extruder(filament);
        (self.variables.list("physical_extruder_map"))
            .and_then(|list| list.get(extruder)?.to_string().trim().parse().ok())
            .unwrap_or(extruder)
    }

    /// Which nozzle a temperature is for, where it is said.
    fn nozzle_word(&self, tool: usize) -> String {
        let tool = self.heater(tool);
        match (
            self.all.len() > 1 && !self.settings.single_nozzle,
            self.settings.reprap,
        ) {
            (false, _) => String::new(),
            (true, true) => format!(" P{tool}"),
            (true, false) => format!(" T{tool}"),
        }
    }

    /// Sets a filament's nozzle, and has the printer wait for it, in the
    /// firmware's words (GCodeWriter.cpp `set_temperature`): RepRapFirmware
    /// has `G10 S P` for `M104 S T`, and waits with `M116`. `after` ends
    /// the line.
    fn heat(&self, temperature: f64, filament: usize, wait: bool, after: &str) -> String {
        // One tool for everything: named, whatever else there is.
        match &self.settings.print_mode {
            Some(own) => self.heat_tool(temperature, own.mode.head(), wait, after),
            None => self.heat_named(temperature, &self.nozzle_word(filament), wait, after),
        }
    }

    /// The same of a tool by its number.
    fn heat_tool(&self, temperature: f64, tool: usize, wait: bool, after: &str) -> String {
        let letter = if self.settings.reprap { 'P' } else { 'T' };
        self.heat_named(temperature, &format!(" {letter}{tool}"), wait, after)
    }

    fn heat_named(&self, temperature: f64, named: &str, wait: bool, after: &str) -> String {
        let word = match (self.settings.reprap, wait) {
            (true, _) => "G10",
            (false, true) => "M109",
            (false, false) => "M104",
        };
        let mut line = format!("{word} S{temperature:.0}{named}{after}\n");
        if self.settings.reprap && wait {
            line.push_str("M116 ; wait for temperature to be reached\n");
        }
        line
    }

    /// Sets the nozzle of every filament the print uses for the first
    /// layer, without waiting, the one about to print last; a waiting one
    /// at its standby temperature where idle nozzles are kept cooler; with
    /// one nozzle, only the one about to print (GCode.cpp
    /// `_print_first_layer_extruder_temperatures`).
    fn first_layer_nozzles(&self) -> String {
        let active = self.state.tool;
        let mut heat = String::new();
        let waiting = (self.file.filaments.iter())
            .map(|filament| filament - 1)
            .filter(|tool| *tool < self.all.len() && !self.settings.single_nozzle)
            // The other of two nozzles is heated at its own change.
            .filter(|_| self.settings.plate.nozzles.is_none())
            // Several tools share a head: each is heated at its change.
            .filter(|_| !self.settings.any_head)
            .filter(|tool| *tool != active)
            .map(|tool| {
                let own = &self.all[tool];
                let temperature = own.nozzle_temperature_initial_layer;
                let kept = own
                    .idle_temperature
                    .or((own.standby_temperature_delta).map(|delta| temperature + delta));
                (tool, kept.unwrap_or(temperature))
            });
        let first = (active, self.all[active].nozzle_temperature_initial_layer);
        for (tool, temperature) in waiting.chain([first]) {
            if temperature > 0.0 {
                heat.push_str(&self.heat(temperature, tool, false, " ; set nozzle temperature"));
            }
        }
        for copying in self.copying() {
            let line = self.heat_tool(
                copying.first_layer,
                copying.tool,
                false,
                " ; set nozzle temperature",
            );
            heat.push_str(&line);
        }
        heat
    }

    /// Waits for a filament's nozzle to reach the first layer's temperature
    /// (GCodeWriter.cpp `set_temperature`).
    fn nozzle_waited_for(&self, tool: usize) -> String {
        let temperature = self.all[tool].nozzle_temperature_initial_layer;
        if temperature <= 0.0 {
            return String::new();
        }
        let after = match self.settings.reprap {
            true => " ; set nozzle temperature",
            false => " ; set nozzle temperature and wait for it to be reached",
        };
        let mut wait = self.heat(temperature, tool, true, after);
        for copying in self.copying() {
            wait.push_str(&self.heat_tool(copying.first_layer, copying.tool, true, after));
        }
        wait
    }

    /// The head that lays a copy, where one does.
    fn copying(&self) -> impl Iterator<Item = &print_mode::ModeHeat> {
        (self.settings.print_mode.iter())
            .flat_map(|own| own.heats.iter().skip(1))
            .filter(|heat| heat.first_layer > 0.0)
    }

    /// What each filament the print uses asks of the exhaust fan
    /// (GCode.cpp `_do_export`, over `m_writer.extruders()`, the
    /// filaments used).
    /// The chamber temperature the print heats to, where any of its
    /// filaments asks for the chamber to be heated: the hottest any of
    /// them gives (GCode.cpp `_do_export`, over the writer's extruders).
    /// None on a printer that cannot control it: `M191` there would wait
    /// for a heat that need not come.
    fn chamber(&self) -> Option<i64> {
        if !self.settings.chamber_controlled {
            return None;
        }
        let used = || {
            (self.file.filaments.iter()).filter_map(|number| self.all.get(number.checked_sub(1)?))
        };
        let hottest = used()
            .map(|s| s.chamber_temperature.round() as i64)
            .max()
            .unwrap_or(0);
        (used().any(|s| s.activate_chamber_temp_control) && hottest > 0).then_some(hottest)
    }

    fn exhaust_fans(&self) -> Vec<[Option<i64>; 2]> {
        (self.file.filaments.iter())
            .filter_map(|filament| self.all.get(filament - 1))
            .map(|settings| settings.exhaust_fan)
            .collect()
    }

    /// The copies, as labelled.
    fn copies(&self) -> &[ObjectLabel] {
        self.all.first().map_or(&[], |first| &first.plate.labels)
    }

    /// Writes what is waiting of the labels: the stop of the copy just
    /// finished, then the start of the next (GCodeWriter.cpp
    /// `add_object_change_labels`). Extrusion is relative, so nothing is
    /// reset after a stop.
    fn flush_labels(&mut self) -> io::Result<()> {
        if let Some(stop) = self.state.label_end.take() {
            // The copy goes on in the block its filament was changed in.
            if std::mem::take(&mut self.state.blocks.joined) && self.state.label_start.is_some() {
                self.state.label_start = None;
                return Ok(());
            }
            let again = self.end_neutral_block()?;
            self.out.extend_from_slice(stop.as_bytes());
            if self.labelling() == Some(Labelling::Bambu) {
                // The feed rate may be lost with the block: said again.
                self.state.feedrate = -self.state.feedrate.abs();
                // Known outside the blocks, whichever of them are dropped
                // (GCode.cpp `object_override_label_hook`).
                self.filament_state()?;
            }
            if let Some(depth) = again {
                self.pull_back(depth - self.pulled())?;
                self.state.retracted = true;
                self.state.retracted_length = depth;
            }
        }
        if let Some(start) = self.state.label_start.take() {
            if self.labelling() == Some(Labelling::Bambu)
                && ((self.state.object_advance.is_some()
                    && self.state.object_advance != self.wanted_advance())
                    || (self.state.object_heat.is_some()
                        && self.state.object_heat != self.wanted_heat())
                    || (self.state.object_cooling.is_some()
                        && self.state.object_cooling != self.wanted_cooling()))
            {
                self.filament_state()?;
            }
            self.start_neutral_block()?;
            self.out.extend_from_slice(start.as_bytes());
        }
        Ok(())
    }

    /// Tells the G-code to come of a copy's own nozzle temperatures, and the
    /// pre-heating of nozzles that wait (GCode.cpp
    /// `publish_nozzle_temperatures`, `object_temperature_tags`).
    fn tell_nozzles(&mut self, nozzles: &[(usize, [f64; 2])]) {
        for (at, names) in [
            [
                "nozzle_temperature_initial_layer",
                "first_layer_temperature",
            ],
            ["nozzle_temperature", "temperature"],
        ]
        .into_iter()
        .enumerate()
        {
            for name in names {
                let Some(mut list) = self.variables.list(name).map(<[Value]>::to_vec) else {
                    continue;
                };
                for (filament, own) in nozzles {
                    if let Some(slot) = list.get_mut(*filament) {
                        *slot = Value::Int(own[at].round() as i64);
                    }
                }
                self.variables.set_list(name, list);
            }
        }
        if self.all[0].pre_heating.is_some() {
            for (filament, [_, other]) in nozzles {
                let mark = pre_heating::temperature_mark(*filament, *other);
                self.out.extend_from_slice(mark.as_bytes());
            }
        }
    }

    /// Has the printer wait for the nozzle where a copy prints at another
    /// temperature than the one before it, `last`, or the first copy at
    /// another than the print started with (GCode.cpp
    /// `begin_object_temperature_block`).
    fn wait_for_copy(
        &mut self,
        run: &ObjectRun,
        last: Option<&ObjectRun>,
        plate: &[PrintSettings],
    ) -> Result<(), GcodeError> {
        let tool = self.state.tool;
        let of = |run: &ObjectRun| (run.nozzles.iter()).find(|(own, _)| *own == tool).copied();
        let started = plate[tool].nozzle_temperature_initial_layer;
        let Some((_, [first, _])) = of(run) else {
            return Ok(());
        };
        let (was, left) = match last.and_then(of) {
            Some((_, [first, other])) => (first, if other > 0.0 { other } else { first }),
            None => (started, started),
        };
        if first == was || first <= 0.0 {
            return Ok(());
        }
        let own = &plate[tool];
        let extruder = match &own.plate.nozzles {
            Some(map) => map.extruder(tool),
            None if own.single_nozzle => 0,
            None => tool,
        };
        let rates = &own.nozzle_rates[usize::from(first >= left)];
        let rate = (rates.get(extruder).or(rates.last()).copied())
            .filter(|rate| *rate > 0.0)
            .unwrap_or(2.0);
        let seconds = match left > 0.0 {
            true => ((first - left).abs() / rate).round(),
            false => 0.0,
        };
        writeln!(self.out, "{}{seconds:.0}", edge_time::OBJECT_WAIT)?;
        let line = self.heat(first, tool, true, "");
        self.out.extend_from_slice(line.as_bytes());
        self.spend(seconds);
        Ok(())
    }

    /// Tells the G-code to come of `tower`, the prime tower of the copy it is
    /// for, on a plate that asks for one to each copy (GCode.cpp
    /// `set_object_tower_placeholders`).
    fn beside_tower(&mut self, asked: bool, tower: Option<&OwnTower>) {
        if !asked {
            return;
        }
        (self.variables).set("has_wipe_tower", Value::Bool(tower.is_some()));
        (self.variables).set("enable_prime_tower", Value::Bool(tower.is_some()));
        let stop = tower
            .and_then(|own| bambu_vars::HeatingBoxes::new(&self.variables, own.mesh_bottom))
            .map(|boxes| boxes.at_start());
        let [x, y] = stop.unwrap_or([0.0; 2]);
        (self.variables).set("wipe_tower_center_pos_valid", Value::Bool(stop.is_some()));
        (self.variables).set("wipe_tower_center_pos_x", Value::Float(x));
        (self.variables).set("wipe_tower_center_pos_y", Value::Float(y));
    }

    /// How far the filament is pulled back.
    fn pulled(&self) -> f64 {
        match self.state.retracted {
            true => self.state.retracted_length,
            false => 0.0,
        }
    }

    /// How far back the filament is at least at both ends of a neutral
    /// block: a copy's own length printing object by object, else the
    /// filament's retraction, which the travel to a copy leaves as a rule.
    /// (The reference trusts to that travel; one too short to retract, or
    /// the print's first, would leave the next copy pushed on too far.)
    fn block_ends(&self) -> f64 {
        match self.current_run {
            Some(_) => self.state.blocks.ends,
            // Each ends as it began, however far that is.
            None if self.state.blocks.both_ways => 0.0,
            None => self.retraction_length(),
        }
    }

    /// Before a neutral block's start (GCodeWriter.cpp
    /// `add_object_start_labels`): what the last block pulled back for its
    /// own end's sake is pushed on again, as far as the ends of a block go.
    fn start_neutral_block(&mut self) -> io::Result<()> {
        if !self.state.blocks.on {
            return Ok(());
        }
        let least = self.block_ends();
        let (pulled, over) = (self.pulled(), self.state.blocks.give_back);
        self.state.blocks.give_back = 0.0;
        let back = over.min(pulled - least);
        if back > 1e-4 {
            self.push_back_on(back)?;
        }
        self.pull_to(least)?;
        // After a change of filament, with the extra it asks for: that is
        // how far back the block has to end (`toolchange_restart_extra`).
        self.state.blocks.start_extra = match self.state.extra_of_change {
            true => self.state.restart_extra,
            false => 0.0,
        };
        self.state.blocks.start_retracted = self.pulled() + self.state.blocks.start_extra;
        self.state.blocks.start_height = self.head_height();
        Ok(())
    }

    /// Before a neutral block's stop (GCodeWriter.cpp
    /// `add_object_end_labels`): the filament pulled back as far as it was
    /// at the block's start. Where objects have retractions of their own it
    /// may be further back, which is pushed on; how far it was then is
    /// given, to be pulled back again after the stop.
    fn end_neutral_block(&mut self) -> io::Result<Option<f64>> {
        if !self.state.blocks.on {
            return Ok(None);
        }
        self.pull_to(self.block_ends())?;
        let own = self.pulled();
        let mut again = None;
        let over = own - self.state.blocks.start_retracted;
        if self.state.blocks.both_ways && over > 1e-4 && self.settings.firmware_retraction.is_none()
        {
            self.push_back_on(over)?;
            again = Some(own);
        }
        self.pull_to(self.state.blocks.start_retracted)?;
        self.state.blocks.give_back = (self.pulled() - own).max(0.0);
        self.state.blocks.height_left = self.state.pending_lift.is_none()
            && match (self.state.blocks.start_height, self.head_height()) {
                (Some(before), Some(after)) => (before - after).abs() > 1e-4,
                _ => true,
            };
        Ok(again)
    }

    /// Pushes `back` mm of what is pulled back on again, on the spot.
    fn push_back_on(&mut self, back: f64) -> io::Result<()> {
        let s = self.settings;
        let speed = if s.deretraction_speed > 0.0 {
            s.deretraction_speed
        } else {
            s.retraction_speed
        };
        self.feed(speed);
        let feed_word = self.feed_word();
        writeln!(self.out, "G1 E{back:.5}{feed_word}")?;
        self.state.retracted_length = self.pulled() - back;
        self.state.retracted = self.state.retracted_length > 1e-4;
        self.spend(back / speed);
        Ok(())
    }

    /// Pushes on what an object's longer retraction holds back beyond the
    /// filament's own, before a change of filament or the prime tower, which
    /// count on that (GCodeWriter.cpp `end_object_retraction`).
    fn end_object_retraction(&mut self) -> io::Result<()> {
        let s = self.settings;
        if !self.state.blocks.both_ways || s.firmware_retraction.is_some() {
            return Ok(());
        }
        let over = self.pulled() - s.retraction_length.max(s.retract_length_toolchange);
        if over > 1e-4 {
            self.push_back_on(over)?;
            self.state.blocks.give_back = 0.0;
        }
        Ok(())
    }

    /// Pulls the filament back to `depth` mm in all where it is less far
    /// back, on the spot: no wipe and no lift.
    fn pull_to(&mut self, depth: f64) -> io::Result<()> {
        let s = self.settings;
        let more = depth - self.pulled();
        if more <= 1e-4 {
            return Ok(());
        }
        self.pull_back(more)?;
        if !self.state.retracted {
            self.state.retracted = true;
            self.state.restart_extra = s.retract_restart_extra;
            self.state.summary.retractions += 1;
        }
        self.state.retracted_length = depth;
        Ok(())
    }

    /// Leaves the copy in hand for a change of filament with no prime
    /// tower (GCode.cpp `set_extruder`): the block ends before the change,
    /// or skipping the copy would drop the change too. Of the change's
    /// retraction the block makes what a travel would, wipe and all, and
    /// the rest follows the stop. With `inside` the change stays in the
    /// block, and the copy's next one is joined to it.
    fn leave_block(&mut self, inside: bool) -> io::Result<()> {
        if !self.state.blocks.on || self.state.label_end.is_none() {
            return self.flush_labels();
        }
        if inside {
            self.state.blocks.joined = true;
            return Ok(());
        }
        let change = self.change_retraction();
        let before = self.state.blocks.start_retracted - self.state.blocks.start_extra;
        let back = |writer: &mut Self| match before + 1e-4 < change {
            true => writer.retract(false),
            false => writer.retract_for_change(change),
        };
        self.back_to_tower(back)?;
        self.flush_labels()?;
        self.end_object_retraction()?;
        self.filament_state()
    }

    /// The stringing grid being printed, if it is.
    fn stringing_grid(&self) -> Option<&StringingGrid> {
        match self.all.first()?.calibration.as_ref().map(|c| &c.kind) {
            Some(CalibrationKind::StringingGrid(grid)) => Some(grid),
            _ => None,
        }
    }

    /// The stringing grid at the change to layer `index`, whose middle is
    /// `middle` mm above the first layer's bottom (GCode.cpp
    /// `process_layer`, `Calib_Temp_Retract_Grid`): the first layer keeps
    /// the first layer's temperature (given back if a band was set before
    /// it), each later one sets its band's when the band changes.
    fn stringing_layer(
        &mut self,
        grid: &StringingGrid,
        index: usize,
        middle: f64,
        tool: Option<usize>,
    ) -> io::Result<()> {
        if index == 0 {
            // `reset_temp_retract_grid_first_layer`.
            if self.state.stringing_band.take().is_some() {
                let temperature = self.settings.nozzle_temperature_initial_layer;
                if temperature > 0.0 {
                    let temperature = temperature.round() as u32;
                    writeln!(
                        self.out,
                        "; Calib_TempRetract: first layer temp={temperature}"
                    )?;
                    let line =
                        calib::temperature_command(temperature, grid.wait, tool, &grid.flavor);
                    self.out.extend_from_slice(line.as_bytes());
                }
            }
            return Ok(());
        }
        // `apply_temp_retract_grid_layer`.
        let band = grid.band(middle);
        if self.state.stringing_band == Some(band) {
            return Ok(());
        }
        self.state.stringing_band = Some(band);
        // `std::lround`: halves away from zero, as Rust's `round`.
        let temperature = grid.temperature(band).round().max(0.0) as u32;
        writeln!(
            self.out,
            "; Calib_TempRetract: band={band} temp={temperature}"
        )?;
        let line = calib::temperature_command(temperature, grid.wait, tool, &grid.flavor);
        self.out.extend_from_slice(line.as_bytes());
        Ok(())
    }

    /// The stringing grid as a copy starts (GCode.cpp
    /// `apply_temp_retract_grid_object`): a column's retraction, by the
    /// number in its name, from here on; for anything else the
    /// filament's own again, once a column has set its own. The
    /// retraction the nozzle may still hold from the column before is
    /// kept for the travel and given back as the column starts.
    fn stringing_copy(&mut self, copy: usize) -> io::Result<()> {
        let Some(grid) = self.stringing_grid() else {
            return Ok(());
        };
        let column = calib::stringing_column(&self.copies()[copy].name);
        let line = match column {
            Some(column) => {
                let length = grid.retraction(column);
                self.state.stringing_set = true;
                self.state.calibration_retraction = Some(length);
                format!(
                    "; Calib_TempRetract: col={column} retract={}\n",
                    calib::general(length, 6)
                )
            }
            None if self.state.stringing_set => {
                self.state.calibration_retraction = None;
                format!(
                    "; Calib_TempRetract: col=none retract={}\n",
                    calib::general(self.all[0].retraction_length, 6)
                )
            }
            None => return Ok(()),
        };
        self.out.extend_from_slice(line.as_bytes());
        Ok(())
    }

    /// A copy begins: its comment, and its start to be written with its
    /// first travel or line.
    fn begin_copy(&mut self, copy: usize) -> io::Result<()> {
        // The comments go with `gcode_label_objects` alone, labelled for
        // cancelling or not (GCode.cpp `process_layer`).
        if self.all[0].label_comments {
            let (named, _) = labels::comments(&self.copies()[copy]);
            self.out.extend_from_slice(named.as_bytes());
        }
        let Some(how) = self.labelling() else {
            return Ok(());
        };
        let (start, _) = labels::start_and_stop(how, self.copies(), copy);
        self.state.label_start = Some(start);
        Ok(())
    }

    /// A copy is done: its comment, and its stop to be written with the
    /// next travel; none where its start never was, nothing having been
    /// printed of it.
    fn end_copy(&mut self, copy: usize) -> io::Result<()> {
        if self.all[0].label_comments {
            let (_, stopped) = labels::comments(&self.copies()[copy]);
            self.out.extend_from_slice(stopped.as_bytes());
        }
        let Some(how) = self.labelling() else {
            return Ok(());
        };
        if self.state.label_start.take().is_none() {
            let (_, stop) = labels::start_and_stop(how, self.copies(), copy);
            self.state.label_end = Some(stop);
        }
        Ok(())
    }

    fn preamble(&mut self, several: bool) -> Result<(), GcodeError> {
        let s = self.settings;
        let mut started = String::new();
        // The printer's own lines ahead of the header (GCode.cpp
        // `_do_export`, `file_start_gcode`).
        if let Some(template) = &s.file_start_gcode {
            self.custom("file_start_gcode", template)?;
        }
        // The file is laid out as the reference lays its own out
        // (GCode.cpp `_do_export`), since printers and their hosts read
        // it by that layout. The first line names OrcaSlicer because the
        // U1's host accepts files only from a fixed list of slicers, and
        // the reference names itself the same way for the same reason
        // (utils.cpp `header_gcode_producer`). The version is that of
        // the reference whose settings and file layout these are.
        writeln!(self.out, "; HEADER_BLOCK_START")?;
        write!(
            self.out,
            "; generated by {} (EdgeSlicerRS {})",
            edge_config::reference_producer(),
            env!("CARGO_PKG_VERSION")
        )?;
        match &s.produced_at {
            Some(when) => writeln!(self.out, " on {when}")?,
            None => writeln!(self.out)?,
        }
        // A Bambu Lab printer's header says how long the print takes,
        // which is put in once known (GCode.cpp `_do_export`,
        // `Estimated_Printing_Time_Placeholder`).
        if s.bambu {
            self.file.estimate_at = Some(self.out.len());
        }
        // The layers written, as the reference's processor counts them
        // in the file (GCodeProcessor.cpp, `m_layer_id`): a layer with
        // nothing to lay is not.
        writeln!(self.out, "; total layer number: {}", self.layer_count)?;
        // A Bambu Lab printer's list of the copies it may skip, by number
        // (GCode.cpp `_do_export`, "; model label id: ").
        if self.labelling() == Some(Labelling::Bambu) {
            let numbers: Vec<String> = labels::sorted_numbers(self.copies())
                .iter()
                .map(u32::to_string)
                .collect();
            writeln!(self.out, "; model label id: {}", numbers.join(","))?;
        }
        for key in ["filament_density", "filament_diameter"] {
            if let Some((_, value)) = s.config.iter().find(|(name, _)| name == key) {
                writeln!(self.out, "; {key}: {value}")?;
            }
        }
        writeln!(self.out, "; max_z_height: {:.2}", self.file.top)?;
        let filaments: Vec<String> = self.file.filaments.iter().map(usize::to_string).collect();
        writeln!(self.out, "; filament: {}", filaments.join(","))?;
        writeln!(self.out, "; support_material_on_wipe_tower: 0")?;
        writeln!(self.out, "; HEADER_BLOCK_END\n")?;
        // Bambu Lab's printers read the settings from the top of the file
        // (GCode.cpp `_do_export`, "BBS: write global config at the
        // beginning of gcode file because printer need these config
        // information"); everyone else's come at the end.
        if s.bambu && s.config_block && !s.config.is_empty() {
            writeln!(self.out, "; CONFIG_BLOCK_START")?;
            for (key, value) in &s.config {
                // Two nozzles: the grouping's maps, not the project's.
                let grouped = two_nozzles::listed(&s.plate, key);
                let value = grouped.as_deref().unwrap_or(value);
                writeln!(self.out, "; {key} = {value}")?;
            }
            if let Some(nozzles) = &s.physical_nozzles {
                writeln!(self.out, "; physical_nozzle_properties = {nozzles}")?;
            }
            if let Some(bed) = self.file.first_layer_bed {
                writeln!(self.out, "; first_layer_bed_temperature = {bed:.0}")?;
            }
            writeln!(
                self.out,
                "; first_layer_temperature = {:.0}",
                s.nozzle_temperature_initial_layer
            )?;
            writeln!(self.out, "; CONFIG_BLOCK_END\n")?;
        }
        for (name, width) in &self.file.widths {
            writeln!(self.out, "; {name} extrusion width = {width:.2}mm")?;
        }
        if !self.file.widths.is_empty() {
            writeln!(self.out)?;
        }
        self.out.extend_from_slice(EXECUTABLE_START);
        // Every copy as the firmware is told of it, ahead of the rest
        // (GCode.cpp `set_object_info`).
        if let Some(how) = self.labelling() {
            let defines = labels::definitions(how, self.copies());
            self.file.defines = defines.len();
            self.out.extend_from_slice(defines.as_bytes());
        }
        if let Some(envelope) = &s.machine_envelope {
            self.out.extend_from_slice(envelope.as_bytes());
        }
        // Both fans off before anything heats, as the reference does when
        // the printer has an auxiliary fan.
        if !s.auxiliary_fans.is_empty() && s.close_fan_the_first_x_layers > 0 {
            writeln!(self.out, "M106 S0")?;
            for fan in &s.auxiliary_fans {
                writeln!(self.out, "M106 P{} S0", fan.index)?;
            }
        }
        match &s.machine_start_gcode {
            Some(template) => {
                let before = self.out.len();
                writeln!(self.out, "{}Custom", self.tags().feature)?;
                let at = self.out.len();
                started = self.custom("machine_start_gcode", template)?;
                // The chamber heated and waited for ahead of the start
                // G-code, unless that sets it itself (GCode.cpp
                // `_do_export`, `custom_gcode_sets_temperature`). Bambu
                // Lab's start G-code heats and waits for it itself.
                if let Some(chamber) = self.chamber().filter(|_| !s.bambu)
                    && !sets_chamber(&started)
                {
                    let mut heat = String::new();
                    if !s.auxiliary_fans.is_empty() {
                        heat.push_str("M106 P2 S255 \n");
                    }
                    heat.push_str(&format!(
                        "M191 S{chamber} ;set chamber_temperature and wait for it to be reached\n"
                    ));
                    if !s.auxiliary_fans.is_empty() {
                        heat.push_str("M106 P2 S0 \n");
                    }
                    self.out.splice(at..at, heat.into_bytes());
                }
                // The bed's and the nozzles' temperatures where the start
                // G-code sets none (GCode.cpp
                // `_print_first_layer_bed_temperature`,
                // `_print_first_layer_extruder_temperatures`); Klipper's
                // start macro heats by itself. The first nozzle is waited
                // for ahead of the start G-code, which may lay a prime
                // line, but not where that may heat it unseen; on a Bambu
                // Lab printer it is waited for after it.
                if !s.klipper {
                    let bed = (self.file.first_layer_bed)
                        .filter(|_| !sets_command(&started, &["M140", "M190"]));
                    let mut heat = String::new();
                    if let Some(bed) = bed {
                        heat = format!(
                            "M190 S{bed:.0} ; set bed temperature and wait for it to be reached\n"
                        );
                    }
                    let nozzles = !sets_command(&started, self.nozzle_commands());
                    let mut after = String::new();
                    if nozzles {
                        heat.push_str(&self.first_layer_nozzles());
                        let wait = self.nozzle_waited_for(self.state.tool);
                        if s.bambu {
                            after = wait;
                        } else if !may_wait_for_nozzle(&started) {
                            heat.push_str(&wait);
                        }
                    }
                    self.out.splice(before..before, heat.into_bytes());
                    self.out.extend_from_slice(after.as_bytes());
                }
                // Where the idle nozzle's pre-cooling starts from
                // (GCode.cpp `_do_export`: only where it is done).
                if s.pre_heats() {
                    writeln!(self.out, "{}", pre_heating::START_END)?;
                }
                if s.counts_changes() {
                    self.out.extend_from_slice(COUNT_FROM);
                }
                self.state.primed = true;
            }
            None => {
                writeln!(
                    self.out,
                    "; NOT PRINTER-READY: no printer profile, so a generic preamble follows"
                )?;
                if let Some(bed) = s.bed_temperature_initial_layer.or(s.bed_temperature) {
                    writeln!(self.out, "M140 S{bed:.0}")?;
                }
                writeln!(self.out, "M104 S{:.0}", s.nozzle_temperature_initial_layer)?;
                writeln!(self.out, "G28")?;
                if let Some(bed) = s.bed_temperature_initial_layer.or(s.bed_temperature) {
                    writeln!(self.out, "M190 S{bed:.0}")?;
                }
                writeln!(self.out, "M109 S{:.0}", s.nozzle_temperature_initial_layer)?;
            }
        }
        // The first filament, where the reference groups filaments by
        // nozzle (GCode.cpp `_do_export`).
        // Rack hotends that count as extruders are grouped object by object
        // too, and the first of them cools from here on.
        let in_turn = match s.plate.nozzles.as_ref().is_some_and(|map| map.hotends) {
            true => 1,
            false => s.plate.by_object.len(),
        };
        if s.machine_start_gcode.is_some() && bambu_vars::nozzle_grouping(&self.variables, in_turn)
        {
            writeln!(self.out, ";VT{} H-1", self.state.tool)?;
        }
        // The exhaust fan as the print's filaments ask, after the start
        // G-code (GCode.cpp `_do_export`).
        if let Some(line) = settings::exhaust_fan_command(self.exhaust_fans(), 0) {
            self.out.extend_from_slice(line.as_bytes());
        }
        // Absolute positions, millimetres, relative extrusion (or absolute,
        // which the finished text is turned into): what every move below
        // assumes, whatever the start G-code left set. Written as the
        // reference writes it, so the two files can be compared.
        writeln!(
            self.out,
            "G90\nG21\n{}",
            if s.absolute_e {
                "M82 ; use absolute distances for extrusion"
            } else {
                "M83 ; use relative distances for extrusion"
            }
        )?;
        if s.machine_start_gcode.is_none() || s.absolute_e {
            writeln!(self.out, "G92 E0")?;
        }
        self.later_tools_off();
        if let Some(own) = s
            .print_mode
            .as_ref()
            .filter(|_| s.machine_start_gcode.is_some())
        {
            return self.start_in_mode(own);
        }
        if several && s.machine_start_gcode.is_some() {
            // A print in more than one filament starts by going through
            // the printer's tool-change G-code for its first tool, from
            // whichever tool the start G-code selected last.
            // Only a filament counts: Bambu Lab's own tool commands
            // (`T1000`, `T255`) do not (GCodeProcessor.cpp
            // `get_gcode_last_filament`, from 0 to 254).
            let two = s.bambu && s.plate.nozzles.is_some();
            let from = started.lines().rev().find_map(|line| {
                let rest = line.trim().strip_prefix('T')?;
                // On a Bambu Lab printer of two nozzles the start G-code
                // loads the first filament with `T<n> H<hotend>`, which is
                // read too (GCode.cpp `_do_export`).
                let number = if two {
                    let end = rest
                        .find(|c: char| !c.is_ascii_digit())
                        .unwrap_or(rest.len());
                    let after = rest[end..].chars().next();
                    if after.is_some_and(|c| !c.is_whitespace() && c != ';') {
                        return None;
                    }
                    &rest[..end]
                } else {
                    rest
                };
                let tool = number.parse::<i64>().ok()?;
                (0..255).contains(&tool).then_some(tool)
            });
            // There, the filament the start G-code loaded is taken up as
            // it is, without the change G-code (GCode.cpp `set_extruder`,
            // Bambu Studio's `init_extruder`). The reference does so on two
            // extruders only: on the H3C it changes to the hotend in use
            // once more after the prime line, by the oversight its own
            // comment there describes for the others.
            if two && from == Some(self.state.tool as i64) {
                let tool = self.state.tool;
                if let Some(map) = &s.plate.nozzles {
                    self.state.held.loaded(map, tool);
                }
                if let Some(template) = &s.filament_start_gcode {
                    self.variables
                        .set("filament_extruder_id", Value::Int(tool as i64));
                    self.custom("filament_start_gcode", template)?;
                }
                self.advance()?;
                return Ok(());
            }
            let swapped = self.swap(from, self.state.tool, None, 0.0, 0.0, None)?;
            // The reference leaves this marker of its own here, where the
            // change G-code ran.
            if swapped.templated {
                writeln!(self.out, ";_FORCE_RESUME_FAN_SPEED")?;
            }
            for line in [swapped.command.as_deref(), swapped.after]
                .into_iter()
                .flatten()
            {
                self.out.extend_from_slice(line.as_bytes());
            }
            self.announce(self.state.tool, true)?;
            return Ok(());
        }
        // Select the tool the print starts with, as the reference does
        // when the project has more than one filament to choose from
        // (GCodeWriter.cpp `toolchange`; never on a Bambu Lab printer), and
        // before the filament's start G-code, as any other change of tool
        // is made, so that a temperature the firmware sets on the command
        // does not come after the profile's own (GCode.cpp `set_extruder`,
        // aceRage/EdgeSlicer#1226). On one nozzle with no tower the
        // temperature is set again after it, for the same reason.
        if s.machine_start_gcode.is_some() && s.filaments > 1 && !s.bambu {
            let prefix = if s.manual_filament_change {
                MANUAL_TOOL_CHANGE
            } else {
                "T"
            };
            writeln!(self.out, "{prefix}0")?;
            if s.single_nozzle {
                let temperature = self.temperature(self.state.tool, true);
                let line = self.heat(temperature, 0, false, " ; set nozzle temperature");
                self.out.extend_from_slice(line.as_bytes());
            }
        }
        if let Some(template) = &s.filament_start_gcode {
            self.variables
                .set("filament_extruder_id", Value::Int(self.state.tool as i64));
            self.custom("filament_start_gcode", template)?;
        }
        self.advance()?;
        Ok(())
    }

    /// Switches off the tools that only later objects print with, which a
    /// start G-code that heats and primes every tool in use has left hot:
    /// they may wait for hours, and the change to them heats them and waits
    /// (GCode.cpp `switch_off_later_objects_tools`, aceRage/EdgeSlicer#1784).
    fn later_tools_off(&mut self) {
        let s = self.settings;
        let heated = (s.machine_start_gcode.as_ref())
            .is_some_and(|start| start.contains("is_extruder_used"));
        // Only where the change to the tool waits for its temperature.
        let waits = s
            .standby_temperature_delta
            .is_some_and(|delta| delta != 0.0)
            && s.tool_change_temperature_wait
            || (s.change_filament_gcode.as_ref()).is_some_and(|change| change.contains("M109"));
        if s.single_nozzle || s.any_head || s.bambu || s.print_mode.is_some() || !heated || !waits {
            return;
        }
        for tool in self.later_tools.clone() {
            let line = self.heat(0.0, tool, false, " ; set nozzle temperature");
            self.out.extend_from_slice(line.as_bytes());
        }
    }

    /// Sets the filament's pressure advance, when the profile gives one.
    fn advance(&mut self) -> io::Result<()> {
        let s = self.settings;
        if let Some(advance) = s.pressure_advance {
            let line = calib::pressure_advance_line(advance, s.advance_firmware());
            self.out.extend_from_slice(line.as_bytes());
        }
        Ok(())
    }

    /// The pressure advance the object being laid has in place of its
    /// filament's, with the tool it is for.
    fn wanted_advance(&self) -> Option<(usize, f64)> {
        (self.settings.object_advance).map(|advance| (self.state.tool, advance))
    }

    /// The nozzle temperature the object being laid has inside the layer
    /// where it is not the filament's, with the tool it is for (GCode.cpp
    /// `object_override_wanted_temperature`).
    fn wanted_heat(&self) -> Option<(usize, f64)> {
        let [first, other] = self.settings.object_nozzle?;
        let tool = self.state.tool;
        let own = match self.state.on_bed || other <= 0.0 || self.in_first_phase(tool) {
            true => first,
            false => other,
        };
        (own > 0.0 && own != self.temperature(tool, self.state.on_bed)).then_some((tool, own))
    }

    /// Sets the nozzle back to the filament's temperature after an object's.
    fn filament_heat(&mut self) {
        if let Some((tool, _)) = self.state.object_heat.take() {
            let own = self.temperature(tool, self.state.on_bed);
            if own > 0.0 {
                let line = self.heat(own, tool, false, "");
                self.out.extend_from_slice(line.as_bytes());
            }
        }
    }

    /// Sets the pressure advance to the object's own for its next line, or
    /// back to the filament's after it (GCode.cpp
    /// `object_override_visit_state`).
    fn object_state(&mut self) -> io::Result<()> {
        self.object_cooling();
        let retimed = self.settings.layer_times.is_some() && self.even.is_none();
        self.object_flow(self.settings.object_flow.filter(|_| retimed));
        let wanted = self.wanted_advance();
        if wanted != self.state.object_advance {
            match wanted {
                Some((_, advance)) => {
                    let firmware = self.settings.advance_firmware();
                    let line = calib::pressure_advance_line(advance, firmware);
                    self.out.extend_from_slice(line.as_bytes());
                    self.state.object_advance = wanted;
                }
                None => self.filament_advance()?,
            }
        }
        let wanted = self.wanted_heat();
        if wanted != self.state.object_heat {
            match wanted {
                Some((tool, heat)) => {
                    let line = self.heat(heat, tool, false, "");
                    self.out.extend_from_slice(line.as_bytes());
                    self.state.object_heat = wanted;
                }
                None => self.filament_heat(),
            }
        }
        Ok(())
    }

    /// Sets what an object has set of its own back to the filament's: before
    /// the prime tower, a change of filament and the printer's end G-code
    /// (GCode.cpp `object_override_pa_baseline`).
    fn filament_state(&mut self) -> io::Result<()> {
        if self.state.object_cooling.take().is_some() {
            let mark = fans::Cooling::of(self.state.tool).mark();
            self.out.extend_from_slice(mark.as_bytes());
        }
        self.object_flow(None);
        self.filament_heat();
        self.filament_advance()
    }

    /// Whose cooling the lines to come go by, where it is not the
    /// filament's: the first with the same of the regions, listed after the
    /// filaments.
    fn wanted_cooling(&self) -> Option<fans::Cooling> {
        let own = self.settings.object_cooling.as_ref()?;
        let place = |alike: &dyn Fn(&ObjectCooling) -> bool| {
            let at = (self.regions.iter())
                .position(|other| other.object_cooling.as_ref().is_some_and(alike));
            at.map_or(self.state.tool, |at| self.all.len() + at)
        };
        let slows = own.slows.is_empty() || self.even.is_some();
        Some(fans::Cooling {
            fans: place(&|other| other == own),
            slows: match slows {
                true => self.state.tool,
                false => place(&|other| other.filament == own.filament && other.slows == own.slows),
            },
        })
    }

    /// Notes a change of whose cooling goes on from here.
    fn object_cooling(&mut self) {
        let wanted = self.wanted_cooling();
        if wanted != self.state.object_cooling {
            let mark = wanted.unwrap_or(fans::Cooling::of(self.state.tool)).mark();
            self.out.extend_from_slice(mark.as_bytes());
            self.state.object_cooling = wanted;
        }
    }

    /// Notes a change of the volumetric limit the retimed lines keep.
    fn object_flow(&mut self, wanted: Option<f64>) {
        if wanted != self.state.object_flow {
            self.out
                .extend_from_slice(layer_time::flow_mark(wanted).as_bytes());
            self.state.object_flow = wanted;
        }
    }

    /// Sets the pressure advance back to the filament's after an object's.
    fn filament_advance(&mut self) -> io::Result<()> {
        if let Some((tool, _)) = self.state.object_advance.take() {
            let own = &self.all[tool];
            if let Some(advance) = own.pressure_advance {
                let line = calib::pressure_advance_line(advance, own.advance_firmware());
                self.out.extend_from_slice(line.as_bytes());
            }
        }
        Ok(())
    }

    /// Writes a profile's template, filled in, ending on a line break, and
    /// gives back what was written.
    fn custom(&mut self, name: &'static str, template: &str) -> Result<String, GcodeError> {
        let text = self.filled(name, template, Keep::Outputs)?;
        self.state.flushed.read(&text, self.all);
        if sets_acceleration(&text) {
            self.state.acceleration = 0.0;
            self.state.travel_acceleration = 0.0;
        }
        if sets_jerk(&text) {
            self.state.jerk = 0.0;
        }
        if sets_speed(&text) {
            self.state.feedrate = 0.0;
        }
        self.template_text(&text)?;
        Ok(text)
    }

    /// A template's text as it goes into the file, ending on a line break;
    /// marked in absolute extrusion, where it is not to be counted up with
    /// the writer's own lines (`absolute.rs`), and where layer times are
    /// evened out, which leaves it alone (`layer_time.rs`).
    fn template_text(&mut self, text: &str) -> io::Result<()> {
        let marked = self.settings.absolute_e || self.settings.layer_times.is_some();
        if marked {
            self.out.write_all(absolute::TEMPLATE_START)?;
        }
        self.out.write_all(text.as_bytes())?;
        if !text.ends_with('\n') {
            writeln!(self.out)?;
        }
        if marked {
            self.out.write_all(absolute::TEMPLATE_END)?;
        }
        Ok(())
    }

    /// At the start of a path or a travel: what the G-code for a change
    /// of kind set is no longer what the writer last did.
    fn forget_motion(&mut self) {
        let (acceleration, jerk) = std::mem::take(&mut self.state.forgotten);
        if acceleration {
            self.state.acceleration = 0.0;
            self.state.travel_acceleration = 0.0;
        }
        if jerk {
            self.state.jerk = 0.0;
        }
    }

    /// The G-code a profile has run where one kind of line follows
    /// another: the printer's, the filament's, then the process's (GCode.cpp
    /// `_extrude`, "custom gcode for extrusion role change"), each told the
    /// kinds it is between. The prime tower's lines are none of them, as
    /// there.
    fn change_role(&mut self, role: Role) -> Result<(), GcodeError> {
        if !matches!(role, Role::PrimeTower | Role::PrimeLine | Role::GapFill) {
            self.state.surface = Some(role);
        }
        if matches!(role, Role::PrimeTower | Role::PrimeLine) || self.state.line_role == Some(role)
        {
            return Ok(());
        }
        let s = self.settings;
        let last = self.state.line_role.replace(role);
        if s.role_gcode.iter().all(Option::is_none) {
            return Ok(());
        }
        let was = self.variables.value("layer_num");
        for (name, value) in [
            ("extrusion_role", template_role(Some(role))),
            ("last_extrusion_role", template_role(last)),
        ] {
            self.variables.set(name, Value::Text(value.to_owned()));
        }
        // Counted from 1 here (`m_layer_index + 1`).
        self.variables
            .set("layer_num", Value::Int(self.state.layer as i64 + 1));
        for (name, template) in [
            "change_extrusion_role_gcode",
            "filament_change_extrusion_role_gcode",
            "process_change_extrusion_role_gcode",
        ]
        .into_iter()
        .zip(&s.role_gcode)
        {
            if let Some(template) = template {
                let jerk = self.state.jerk;
                let text = self.custom(name, template)?;
                // What it set holds for the line it was run for, and is
                // set again by the next (`custom_gcode_motion_state_changes`;
                // the reference sets them once a path).
                self.state.jerk = jerk;
                self.state.forgotten.0 |= sets_acceleration(&text);
                self.state.forgotten.1 |= sets_jerk(&text);
                // Whatever speed it left set, the line says its own.
                self.state.feedrate = 0.0;
            }
        }
        for name in ["extrusion_role", "last_extrusion_role"] {
            self.variables.remove(name);
        }
        if let Some(was) = was {
            self.variables.set("layer_num", was);
        }
        Ok(())
    }

    /// G-code set at a layer, with the tag the reference's G-code viewer
    /// and time estimator know it by (GCode.cpp
    /// `emit_custom_gcode_per_print_z`): a pause's G-code and a template
    /// are filled in like any of the printer's; custom G-code is written
    /// as it is. Each ends with a new line, as there.
    ///
    /// The two templates are given what the reference gives them: not the
    /// layer's own number and height, which it sets for the layer-change
    /// G-code alone, so a template that names them is refused here as it
    /// is there.
    fn layer_code(&mut self, code: &LayerCode) -> Result<(), GcodeError> {
        let mut expand = |name: &'static str, template: &str| {
            let hidden = ["layer_num", "layer_z", "max_layer_z"].map(|name| {
                let value = self.variables.value(name);
                self.variables.remove(name);
                (name, value)
            });
            let text = self.filled(name, template, Keep::Outputs);
            for (name, value) in hidden {
                if let Some(value) = value {
                    self.variables.set(name, value);
                }
            }
            text
        };
        match code {
            LayerCode::Pause(template) => {
                let text = expand("machine_pause_gcode", template)?;
                writeln!(self.out, "{}", self.tags().pause)?;
                self.state.flushed.read(&text, self.all);
                self.template_text(&format!("{text}\n\n"))?;
            }
            LayerCode::Template(template) => {
                let text = expand("template_custom_gcode", template)?;
                self.state.flushed.read(&text, self.all);
                writeln!(self.out, "{}", self.tags().custom)?;
                self.template_text(&format!("{text}\n"))?;
            }
            LayerCode::Custom(text) => {
                self.state.flushed.read(text, self.all);
                writeln!(self.out, "{}", self.tags().custom)?;
                self.template_text(&format!("{text}\n"))?;
            }
        }
        Ok(())
    }

    /// Whether a filament's slab on the bed is still to be laid or laid on
    /// the layer being written (GCode.cpp `filament_in_first_layer_phase`).
    fn in_first_phase(&self, filament: usize) -> bool {
        self.state.layer_top <= self.all[filament].first_phase + 1e-4
    }

    /// The temperature a tool prints at on the layer being written.
    fn temperature(&self, tool: usize, first_layer: bool) -> f64 {
        let s = &self.all[tool];
        if first_layer || s.nozzle_temperature <= 0.0 || self.in_first_phase(tool) {
            s.nozzle_temperature_initial_layer
        } else {
            s.nozzle_temperature
        }
    }

    /// Runs the printer's tool-change G-code from one tool to another.
    /// `layer` is the layer being printed, or none before the first;
    /// `on_tower` is given for a change made inside a visit to Bambu's
    /// tower, with what it has left to flush ([`TowerVisit::flush`]).
    /// Afterwards nothing is known of where the nozzle is.
    fn swap(
        &mut self,
        from: Option<i64>,
        to: usize,
        layer: Option<usize>,
        z: f64,
        toolchange_z: f64,
        on_tower: Option<Flushing>,
    ) -> Result<Swapped, GcodeError> {
        let first_layer = layer.is_none_or(|layer| layer == 0);
        let old = from.and_then(|tool| usize::try_from(tool).ok());
        let settings_of = |tool: Option<usize>| tool.and_then(|tool| self.all.get(tool));
        let (old_settings, new_settings) = (settings_of(old), &self.all[to]);
        // On a printer of two nozzles, which each filament prints from.
        let nozzles = new_settings.plate.nozzles.as_ref();
        let area = |s: &PrintSettings| PI * (s.filament_diameter / 2.0).powi(2);
        // How fast a filament can be fed, in mm/min, as the reference
        // offers it to templates.
        // Both through the new filament's cross-section, the old one's
        // too, as there (and in Bambu Studio's own `append_tcr` and
        // `set_extruder`): the same where the filaments are alike.
        let feedrate = |s: Option<&PrintSettings>, missing: i64| match s {
            Some(s) if s.filament_max_volumetric_speed > 0.0 => {
                (60.0 * s.filament_max_volumetric_speed / area(new_settings)) as i64
            }
            Some(_) => 100,
            None => missing,
        };
        let whole = |value: f64| Value::Int(value.round() as i64);
        // Where a timelapse's template took it from, where that is not
        // known: the reference's writer does not follow the template.
        let [left_x, left_y, _] = self.state.last_place;
        let position = self
            .state
            .after_change
            .or(self.state.position)
            .map_or((left_x, left_y), |at| (self.gcode_x(at), self.gcode_y(at)));
        let height = self.head_height().unwrap_or(z + self.z_offset);
        // Every change so far and this one, the print's first taking up
        // of a tool included (GCode.cpp `m_toolchange_count`).
        self.state.swaps += 1;
        let count = self.state.swaps as i64;
        let top = (self.variables.value("max_layer_z")).unwrap_or(Value::Float(0.0));
        // Object by object, the layer's number in the print, not in its
        // copy (GCode.cpp `m_layer_index`); between copies, the last
        // layer's.
        let number = match (self.object_layer, layer) {
            (Some(_), Some(_)) => self.state.layer as i64,
            (_, layer) => layer.map_or(-1, |layer| layer as i64),
        };
        // How far the incoming filament is pulled back, as the change G-code
        // tells the printer (`M620.10 R`, `M983.3 R`): what is pushed on
        // after the change (GCode.cpp `incoming_extruder_retracted_length`).
        let incoming = match (&self.state.paths, old) {
            (Some(paths), Some(from)) if paths.of(from) == paths.of(to) => self.pulled(),
            (Some(paths), _) => self.state.parked[paths.of(to)].in_all(),
            (None, _) => 0.0,
        };
        let v = &mut self.variables;
        v.set("new_extruder_retracted_length", Value::Float(incoming));
        // The nozzle each filament prints from (Bambu Studio's
        // `set_extruder`: the grouping's `get_nozzle_id`). The reference
        // leaves both at 0, the first nozzle, on the H2D (GCode.cpp
        // `_do_export`, its "single-mapped shim"), which reads the first
        // nozzle's diameter for a filament on the second; not followed.
        // The two agree where both nozzles are alike.
        if let Some(map) = nozzles {
            let nozzle = |filament: usize| {
                Value::Int(i64::from(
                    map.nozzles.get(filament).copied().unwrap_or(0).max(0),
                ))
            };
            v.set("current_nozzle_id", nozzle(old.unwrap_or(0)));
            v.set("next_nozzle_id", nozzle(to));
        }
        // The outgoing filament's extruder-change retraction, on the
        // template's `M620.11 K.. I[current_filament_id]` line (GCode.cpp
        // `set_extruder`, `set_ec_retraction_placeholders`).
        if let Some(old) = old {
            two_nozzles::set_ec_retraction(v, old);
        }
        v.set("previous_extruder", Value::Int(from.unwrap_or(-1)));
        v.set("next_extruder", Value::Int(to as i64));
        v.set("current_filament_id", Value::Int(from.unwrap_or(-1)));
        v.set("next_filament_id", Value::Int(to as i64));
        v.set("current_hotend", Value::Int(-1));
        v.set("next_hotend", Value::Int(-1));
        v.set("layer_num", Value::Int(number));
        v.set("layer_z", Value::Float(z));
        v.set("toolchange_z", Value::Float(toolchange_z));
        v.set("relative_e_axis", Value::Bool(true));
        v.set("toolchange_count", Value::Int(count));
        v.set("fan_speed", Value::Int(0));
        v.set(
            "old_retract_length",
            Value::Float(old_settings.map_or(0.0, |s| s.retraction_length)),
        );
        v.set(
            "new_retract_length",
            Value::Float(new_settings.retraction_length),
        );
        v.set(
            "old_retract_length_toolchange",
            Value::Float(old_settings.map_or(0.0, |s| s.retract_length_toolchange)),
        );
        v.set(
            "new_retract_length_toolchange",
            Value::Float(new_settings.retract_length_toolchange),
        );
        let temperature = |s: &PrintSettings| {
            if first_layer {
                s.nozzle_temperature_initial_layer
            } else {
                s.nozzle_temperature
            }
        };
        v.set(
            "old_filament_temp",
            whole(old_settings.map_or(0.0, temperature)),
        );
        v.set("new_filament_temp", whole(temperature(new_settings)));
        // The highest layer printed so far, not the print's top, which
        // the end G-code is given (GCode.cpp `append_tcr`, `set_extruder`).
        v.set("max_layer_z", Value::Float(self.state.max_z));
        v.set("x_after_toolchange", Value::Float(position.0));
        v.set("y_after_toolchange", Value::Float(position.1));
        v.set("z_after_toolchange", Value::Float(height));
        // What is flushed: on a printer of one nozzle, the project's
        // flushing volume from the filament put away to the new one, as a
        // length of filament, which the printer's own G-code may purge
        // (GCode.cpp `set_extruder`: `flush_length`, half of it each as
        // `first_flush_volume` and `second_flush_volume`, and in chunks of
        // at most 135 mm³, at most four, as `flush_length_1` to `_4`).
        // Nothing is flushed between tools that each have a nozzle of
        // their own; the reference gives their templates the volume all
        // the same, which none of theirs reads.
        // One nozzle may be given a diameter for each filament
        // (`single_extruder_multi_material`).
        let one_nozzle = new_settings.tools == 1 || new_settings.single_nozzle;
        let flushed = match old.filter(|_| one_nozzle) {
            Some(old) => {
                let count = (new_settings.flush_volumes.len() as f64).sqrt().round() as usize;
                new_settings
                    .flush_volumes
                    .get(old * count + to)
                    .copied()
                    .filter(|_| old < count && to < count)
                    .unwrap_or(0.0)
            }
            _ => 0.0,
        };
        // Two nozzles (the H2D): a change within one nozzle flushes as on
        // a printer of one; onto the other, what that nozzle still holds
        // is flushed into it (GCode.cpp `set_extruder`,
        // `cross_extruder_flush_volume`), on Bambu's tower too.
        let flushed = match (nozzles, old) {
            (Some(map), Some(old)) => self
                .state
                .held
                .cross_flush(map, old, to, new_settings)
                .unwrap_or_else(|| two_nozzles::flush_volume(new_settings, map, old, to)),
            _ => flushed,
        };
        // On Bambu's tower a Bambu Lab printer's change counts the
        // filament it pushes out to detect the new one, `grab_length` mm
        // (Print.cpp `_make_wipe_tower`, at 2.4 mm³ a mm), and flushes at
        // least 100 mm³, or nothing where nothing is left to flush
        // (GCode.cpp `append_tcr`, `g_min_purge_volume`). Only there: a
        // change with no tower, or on the other tower, gives the volume as
        // it is (`set_extruder`, `append_tcr2`).
        let flushed = if let Some(on_tower) = on_tower {
            let flushed = match on_tower {
                Flushing::All(left) => left.map_or(flushed, |left| flushed.min(left)),
                Flushing::Chute(left) => left,
            };
            let grabs = new_settings.bambu && matches!(on_tower, Flushing::All(_));
            let flushed = if grabs {
                // The new filament's extruder's (its `filament_map`).
                let grab = match nozzles {
                    Some(map) => {
                        (new_settings.grab_lengths.get(map.extruder(to)).copied()).unwrap_or(0.0)
                    }
                    None => new_settings.grab_length,
                };
                f64::from((flushed as f32 - grab as f32 * 2.4).max(0.0))
            } else {
                flushed
            };
            if flushed as f32 >= f32::EPSILON {
                flushed.max(100.0)
            } else {
                flushed
            }
        } else {
            flushed
        };
        let length = (flushed as f32 / area(new_settings) as f32) as f64;
        v.set("flush_length", Value::Float(length));
        v.set("first_flush_volume", Value::Float(length / 2.0));
        v.set("second_flush_volume", Value::Float(length / 2.0));
        let chunks = ((flushed as f32 / 135.0).round() as usize).clamp(1, 4);
        for chunk in 1..=4 {
            let each = if chunk <= chunks {
                length / chunks as f64
            } else {
                0.0
            };
            v.set(format!("flush_length_{chunk}"), Value::Float(each));
        }
        for name in ["next_wipe_x", "next_wipe_y"] {
            v.set(name, Value::Float(0.0));
        }
        v.set(
            "old_filament_e_feedrate",
            Value::Int(feedrate(old_settings, 200)),
        );
        v.set(
            "new_filament_e_feedrate",
            Value::Int(feedrate(Some(new_settings), 100)),
        );
        v.set_list(
            "position",
            vec![
                Value::Float(position.0),
                Value::Float(position.1),
                Value::Float(height),
            ],
        );
        // With the filament changed by hand, the print's first taking up of
        // a tool goes without the change G-code (GCode.cpp `set_extruder`),
        // and every change is a comment for the person to make it by
        // (GCodeWriter.cpp `toolchange_prefix`).
        let manual = new_settings.manual_filament_change;
        let prefix = if manual { MANUAL_TOOL_CHANGE } else { "T" };
        let template =
            (new_settings.change_filament_gcode.as_ref()).filter(|_| !(manual && count == 1));
        // multiACE swaps the filament on the tool's command, in the change
        // G-code or after it.
        let flush = self.state.ace.change(to, new_settings);
        if let Some(line) = &flush {
            self.out.extend_from_slice(line.as_bytes());
        }
        let after = flush.map(|_| ace_purge::RESET);
        let swapped = match template {
            Some(template) => {
                // A list named without an index is the new filament's
                // entry, as the reference fills the change G-code in for
                // it (GCode.cpp `append_tcr`, `set_extruder`:
                // `placeholder_parser_process(..., new_extruder_id)`).
                self.variables.set_extruder(Some(to as i64));
                // No cooling before the tower on a change that does not go
                // through Bambu's tower (GCode.cpp `set_extruder`: its
                // `filament_cooling_before_tower` all 0); the tower's own
                // visit sets it for its changes (`bambu_visit`).
                let cooling = (on_tower.is_none())
                    .then(|| self.variables.list("filament_cooling_before_tower"))
                    .flatten()
                    .map(<[Value]>::to_vec);
                if let Some(list) = &cooling {
                    self.variables.set_list(
                        "filament_cooling_before_tower",
                        vec![Value::Float(0.0); list.len()],
                    );
                }
                // Nor a tower to keep clear of: the wipe-avoid spot the
                // reference gives such a change (`set_extruder`, 110), read
                // only with `wipe_avoid_perimeter`, which is off there.
                let avoid = (on_tower.is_none())
                    .then(|| self.variables.value("wipe_avoid_pos_x"))
                    .flatten();
                if avoid.is_some() {
                    self.variables.set("wipe_avoid_pos_x", Value::Float(110.0));
                }
                // The outgoing filament's hotend-change retraction, which
                // the H2C's change G-code tells the printer on its
                // `M620.11 O1 T[filament_retract_length_nc]` line (GCode.cpp
                // `append_tcr`, `outgoing_filament_retract_length_nc`): one
                // number, for this change only.
                let retract_nc = match old {
                    Some(old) => (self.variables.list("filament_retract_length_nc"))
                        .map(|list| (list.to_vec(), list.get(old).cloned())),
                    None => None,
                };
                if let Some((_, Some(value))) = &retract_nc
                    && value.to_string().trim() != "nil"
                {
                    self.variables
                        .set("filament_retract_length_nc", value.clone());
                }
                let expanded = self.filled("change_filament_gcode", template, Keep::All);
                if let Some((list, _)) = retract_nc {
                    self.variables.set_list("filament_retract_length_nc", list);
                }
                if let Some(value) = avoid {
                    self.variables.set("wipe_avoid_pos_x", value);
                }
                if let Some(list) = cooling {
                    self.variables
                        .set_list("filament_cooling_before_tower", list);
                }
                self.variables.set_extruder(None);
                let text = expanded?;
                self.state.change_waited = waited_for(&text, to);
                self.state.changed_at = height_after(&text, self.head_height());
                writeln!(self.out, "; custom gcode start")?;
                self.state.flushed.read(&text, self.all);
                // Where rack hotends count as extruders the pre-heating of
                // the file keeps its lines out of it (GCode.cpp
                // `FilamentChangeGCodeStartMarker`).
                let marked = nozzles.is_some_and(|map| map.hotends) && !text.is_empty();
                if marked {
                    writeln!(self.out, "; FilamentChangeGCodeStart")?;
                }
                self.template_text(&text)?;
                if marked {
                    writeln!(self.out, "; FilamentChangeGCodeEnd")?;
                }
                writeln!(self.out, "; custom gcode end")?;
                // The tool is selected by the template, or else after it
                // (GCode.cpp `custom_gcode_changes_tool`). Not as the
                // reference for a prefix of more than one letter (the hand
                // change's comment), which it reads the number after the
                // prefix's first letter for, and so never finds: here the
                // template naming the change in it is taken as it is meant.
                let named = text.lines().any(|line| {
                    line.trim()
                        .strip_prefix(prefix)
                        .and_then(|rest| rest.split([' ', ';']).next())
                        .is_some_and(|number| number.parse() == Ok(to))
                });
                Swapped {
                    templated: true,
                    command: (!named).then(|| format!("{prefix}{to}\n")),
                    after,
                }
            }
            None => {
                // A plain tool command leaves the head where it was.
                self.state.change_waited = None;
                self.state.changed_at = self.head_height();
                Swapped {
                    templated: false,
                    command: Some(format!("{prefix}{to}\n")),
                    after,
                }
            }
        };
        self.variables.set("max_layer_z", top);
        self.variables
            .set("current_extruder", Value::Int(to as i64));
        // The incoming filament's from here on, and its nozzle holds it.
        two_nozzles::set_ec_retraction(&mut self.variables, to);
        two_nozzles::set_cut_retraction(&mut self.variables, to);
        if let Some(map) = nozzles {
            self.state.held.loaded(map, to);
        }
        // The template moves the head as it likes: nothing is assumed
        // about where it left it but the height its moves say
        // (`changed_at`), and every setting is sent again.
        let at = self.place();
        self.state.last_place = [at[0], at[1], self.state.changed_at.unwrap_or(at[2])];
        self.state.position = None;
        self.state.height = None;
        // A change lifts whether its filament was pulled back for it or
        // had been already, as at a layer's start (GCode.cpp `retract`,
        // `needs_lift`).
        self.state.pending_lift = None;
        self.state.lift_due = if self.state.primed && self.lifts(false) {
            self.settings.z_hop
        } else {
            0.0
        };
        self.state.wipe_path.clear();
        self.state.feedrate = 0.0;
        self.state.acceleration = 0.0;
        self.state.travel_acceleration = 0.0;
        // A Bambu Lab printer of two nozzles is told a copy's own
        // temperature once more (GCode.cpp `object_temperature_after_change`).
        let runs = &self.settings.plate.by_object;
        if self.settings.bambu
            && self.settings.plate.nozzles.is_some()
            && self
                .current_run
                .is_some_and(|run| !runs[run].nozzles.is_empty())
        {
            let line = self.heat(self.temperature(to, self.state.on_bed), to, false, "");
            self.out.extend_from_slice(line.as_bytes());
        }
        Ok(swapped)
    }

    /// Makes a tool the one whose settings are used, and tells the printer
    /// what it needs to know about its filament.
    fn announce(&mut self, tool: usize, first_layer: bool) -> Result<(), GcodeError> {
        self.settings = &self.all[tool];
        self.filament_area = PI * (self.settings.filament_diameter / 2.0).powi(2);
        let s = self.settings;
        if let Some(template) = &s.filament_start_gcode {
            // Told which filament it starts (GCode.cpp `set_extruder`).
            self.variables
                .set("filament_extruder_id", Value::Int(tool as i64));
            self.custom("filament_start_gcode", template)?;
        }
        let temperature = self.temperature(tool, first_layer);
        if s.single_nozzle {
            // One nozzle: the tower set the temperature before the change,
            // without waiting; with no tower it is set here, again without
            // waiting and naming no tool (GCode.cpp `set_extruder`).
            if !s.prime_tower {
                let line = self.heat(temperature, tool, false, " ; set nozzle temperature");
                self.out.extend_from_slice(line.as_bytes());
            }
        } else if self.state.waits_at_tower {
            // Set ahead of the change, and waited for at the tower.
        } else if s.standby_temperature_delta.is_none() {
            // A nozzle to each filament, with idle nozzles not kept
            // cooler (`ooze_prevention` off): its temperature is not set
            // after the change (GCode.cpp `set_extruder`, which sets it in
            // `OozePrevention::post_toolchange` alone). The H2D's own
            // change G-code heats it.
        } else if s.standby_temperature_delta == Some(0.0)
            && self.state.change_waited == Some(temperature as i32)
        {
            // Kept cooler by 0, and the printer's change G-code has waited
            // for it. Where it has not, the tool may be cold, from its
            // idle temperature or a start G-code that left it off, and is
            // heated here (aceRage/EdgeSlicer#1759).
        } else {
            let wait = s.tool_change_temperature_wait;
            let after = match wait && !s.reprap {
                true => " ; set nozzle temperature and wait for it to be reached",
                false => " ; set nozzle temperature",
            };
            let line = self.heat(temperature, tool, wait, after);
            self.out.extend_from_slice(line.as_bytes());
        }
        self.advance()?;
        Ok(())
    }

    /// Puts the tool in use away and takes up another, mid-print. `over`
    /// is where on the prime tower the new tool starts: where the change
    /// is made on the tower, the old one goes there first, so that it
    /// waits over the tower, not over the part, while the new one comes
    /// up to temperature (WipeTower2.cpp `tool_change`, which unloads on
    /// the tower). `first` says nothing of the layer is laid yet.
    #[allow(clippy::too_many_arguments)]
    fn change_tool(
        &mut self,
        to: usize,
        layer: usize,
        z: f64,
        cursor: usize,
        over: Option<Point2>,
        enter: &[Point2],
        ram: Option<Ram<'_>>,
        low: Option<f64>,
        cool: Option<[Point2; 2]>,
        first: bool,
    ) -> Result<bool, GcodeError> {
        let from = self.state.tool;
        let s = self.settings;
        let ram = ram.filter(|_| self.state.primed);
        let rammed = ram.is_some();
        let there = std::mem::take(&mut self.state.at_ram);
        // Told to cool over the tower before it is put away. A tool that is
        // not rammed goes there for it only where it stays a while
        // (WipeTower2.cpp `m_precool_visit`).
        let print = self.temperature(from, layer == 0);
        let done = self.last_use[from] < cursor;
        let cool = cool
            .filter(|_| self.state.primed)
            .and_then(|row| Some((row, self.tower_cooling(print, done)?)))
            .filter(|(row, cooling)| {
                rammed || (cooling.stays() && distance(row[0], row[1]) >= 1.0)
            });
        // The reference's own tower (WipeTower2.cpp) unloads the old tool
        // on it for every change it has a block for, and that unload ends
        // by letting the planner's queue run empty, on Klipper too since
        // aceRage/EdgeSlicer#875, so that the change G-code does not run
        // while the unload is still queued (`toolchange_Unload`).
        let unloads = over.is_some() && s.prime_tower;
        // A tool of the reference's other tower changed where it is
        // (described below).
        let in_place =
            !rammed && cool.is_none() && !(s.single_nozzle || s.change_on_tower || first);
        match ram {
            // A rammed filament is pushed out fast on the tower, and its
            // tool then waits just clear of what it laid.
            Some(ram) => {
                // The ram's pressure advance is sent only where something
                // will set the filament's own again: the profile's value
                // (set back below, once the ram is done), or the
                // filament's start or the printer's change G-code. Where
                // nothing in the file sets it, the printer keeps its own:
                // a Snapmaker U1 finds each tool's value by its dynamic
                // flow calibration and no profile carries it, so a value
                // sent for the ram would stand for the rest of the print.
                // The reference does the same since
                // aceRage/EdgeSlicer#1002 (WipeTower2.cpp
                // `toolchange_Unload`, `pressure_advance_reset`); before
                // it the value was sent regardless and never set back.
                let ram_advance = self.ram_advance();
                let swapped = !ram.moves.is_empty();
                for (index, line) in (ram.lines.iter())
                    .filter(|line| line.points.len() >= 2)
                    .enumerate()
                {
                    // As fast as the filament is to be pushed out, with
                    // the acceleration any line of the tower has here.
                    let motion = Motion {
                        speed: ram.speed,
                        ..self.motion(line.role, &line.flow, self.state.first_layer)
                    };
                    // In through the gap in the wall and to the block's
                    // corner, then to where the ram starts (GCode.cpp
                    // `append_tcr2`, `travel_to_tower_gap`;
                    // WipeTower2.cpp `toolchange_Unload`).
                    if index == 0 && !there {
                        let first = enter.first().copied().unwrap_or(line.points[0]);
                        self.leave_for_tower(first, s.hop_to_tower)?;
                        self.tower_route(first, self.state.position)?;
                        for point in enter {
                            self.travel(*point, false, None)?;
                        }
                        if cool.is_some() && enter.is_empty() {
                            self.travel(line.points[0], false, None)?;
                        }
                    }
                    if index == 0
                        && let Some((_, cooling)) = &cool
                    {
                        self.cool_at_tower(from, cooling)?;
                    }
                    // From one row to the next is the tower's own move, as
                    // it is between its strokes: however far apart the rows
                    // are, the filament is not pulled back in the middle of
                    // being pushed out (`toolchange_Unload`,
                    // `writer.travel(..., 7200)`). So is the way there from
                    // the block's corner, as fast as the nozzle goes
                    // (`set_initial_position`, then a travel without a
                    // speed).
                    if index == 0 && !there {
                        self.travel(line.points[0], false, None)?;
                    } else {
                        let next = line.points[0];
                        let length = self.state.position.map_or(0.0, |at| distance(at, next));
                        let speed = match self.state.feedrate.abs() / 60.0 {
                            feedrate if there && feedrate > 0.0 => feedrate,
                            _ => TOWER_MERGE_SPEED,
                        };
                        self.go(next, None, speed, length)?;
                    }
                    if index == 0
                        && let Some(tower) = low
                    {
                        self.lower_to_tower(tower)?;
                    }
                    // Pressure advance is set for the ram once the nozzle
                    // is at its start (WipeTower2.cpp `toolchange_Unload`,
                    // `disable_linear_advance_value`).
                    if swapped {
                        // One nozzle: rammed in pieces, and put away.
                        self.prime()?;
                        self.swap_current(true)?;
                        self.swap_moves(ram.moves, Some(to), layer)?;
                        break;
                    }
                    if index == 0
                        && let Some(advance) = ram_advance
                    {
                        self.pressure_advance(from, advance)?;
                    }
                    for point in &line.points[1..] {
                        self.extrude(*point, line.role, &line.flow, motion)?;
                    }
                }
                if let Some((row, cooling)) = &cool {
                    self.stay_over_tower(*row, cooling)?;
                }
                if !swapped {
                    self.tower_temperature(to, layer)?;
                }
                // The filament's own value back, where the profile has
                // one and the ram changed it.
                if let (Some(_), Some(own), false) = (ram_advance, s.pressure_advance, swapped) {
                    self.pressure_advance(from, own)?;
                }
                let length = self.state.position.map_or(0.0, |at| distance(at, ram.park));
                self.go(ram.park, None, RAM_PARK_SPEED, length)?;
                if unloads {
                    self.sync_planner()?;
                }
                // Back up to the layer before the change G-code, which
                // may take the head anywhere (GCode.cpp `append_tcr2`,
                // "Restore layer Z before toolchange").
                self.leave_tower()?;
            }
            // (Bambu's tower is written by `bambu_visit`.) On a printer of
            // a nozzle for each filament, a tool that is not rammed is
            // changed where the nozzle is, and goes to the tower after, unless
            // the change is set to be made on the tower
            // (`tool_change_on_wipe_tower`) or is the first thing on the
            // layer (GCode.cpp `append_tcr2`: `should_travel_to_tower`,
            // `m_need_change_layer_lift_z`); one nozzle always goes over
            // the tower first (`is_ramming` there). The change is made at
            // the layer's height (or above it): the nozzle goes down to a
            // tower lower than the layer only once it is over it, in
            // `tower_wipe` and `tower_lines`. The reference before
            // aceRage/EdgeSlicer#1020 went down to the tower's height
            // over the part first.
            //
            // Where the change is made over the tower, the nozzle goes
            // round the tower to the gap in its wall, in through it to
            // where the change's block starts, and down to the layer with
            // the filament pushed back there (`append_tcr2`,
            // `travel_to_tower_gap`, `unretract`), before the change pulls
            // it back by the whole of the change's length.
            //
            // Where the tower stands lower than the layer, the nozzle stays
            // at the layer's height until after the change and goes down
            // once, to lay the block (the reference since
            // aceRage/EdgeSlicer#1117).
            None => {
                // Come there from the lines the tool laid on the tower
                // first ([`Self::tower_before`]) it is there already, the
                // filament pulled back.
                let there = enter.is_empty() && cool.is_none() && self.state.position == over;
                if let Some(over) = over.filter(|_| self.state.primed && !in_place && !there) {
                    let first = enter.first().copied().unwrap_or(over);
                    self.leave_for_tower(first, s.hop_to_tower)?;
                    self.tower_route(first, self.state.position)?;
                    for point in enter {
                        self.travel(*point, false, None)?;
                    }
                    match &cool {
                        // To the row it cools over, down to the tower.
                        Some((row, cooling)) => {
                            if enter.is_empty() {
                                self.travel(row[0], false, None)?;
                            }
                            self.cool_at_tower(from, cooling)?;
                            self.travel(row[0], false, None)?;
                            if let Some(tower) = low {
                                self.lower_to_tower(tower)?;
                            }
                            self.prime()?;
                            self.stay_over_tower(*row, cooling)?;
                        }
                        None => {
                            self.travel(over, false, None)?;
                            self.prime()?;
                        }
                    }
                }
                if unloads && self.state.primed {
                    self.swap_current(true)?;
                }
                self.tower_temperature(to, layer)?;
                if unloads {
                    self.sync_planner()?;
                }
                // Up to the layer again, where the tower was laid on
                // before the change.
                self.leave_tower()?;
            }
        }
        // Pull the filament well back, wiping first as for any retraction.
        let length = self.change_retraction();
        if self.state.primed && length > 0.0 {
            if !rammed {
                // The whole of it is the change's retraction, the wipe
                // included (GCode.cpp `set_extruder`, `retract(true)`,
                // `retract_for_toolchange`), not the usual one with more
                // after; on Bambu's tower too (`append_tcr`).
                self.retract_for_change(length)?;
            } else {
                // The change's alone after a ram, over what the ram laid
                // (WipeTower2.cpp: "We don't want wiping on the ramming
                // lines"): a filament put away already is not pulled out
                // of its park by a whole retraction.
                self.state.wipe_path.clear();
                self.retract_for_change(length)?;
            }
            let more = length - self.state.retracted_length;
            if more > 0.0 {
                self.pull_back(more)?;
                self.state.retracted = true;
                self.state.retracted_length = length;
            }
            self.owe_change_extra();
            // It may be less than the filament's own, which the travel off
            // to the part still asks for (Extruder.cpp `retract`); not of a
            // tool that is yet to get hot.
            self.state.retraction_set = !self.state.waits_at_tower;
        }
        if let Some(template) = &s.filament_end_gcode {
            // Told which filament it ends (GCode.cpp `set_extruder`).
            self.variables
                .set("filament_extruder_id", Value::Int(from as i64));
            self.custom("filament_end_gcode", template)?;
        }
        // A tool waiting its turn is kept cooler so it does not ooze, at
        // its filament's own idle temperature where it has one, else by
        // the delta; one that is not needed again is switched off
        // (GCode.cpp `OozePrevention::pre_toolchange`).
        if let Some(standby) = s.standby(print, done) {
            let line = self.heat(standby, from, false, " ; set nozzle temperature ;cooldown");
            self.out.extend_from_slice(line.as_bytes());
        }
        if self.state.waits_at_tower {
            self.heat_on_the_way(to, layer);
        }
        // A note of the change, taken out again once the file is whole
        // and timed, when the tool is told to warm up ahead of it.
        self.out.extend_from_slice(CHANGE_MARK);
        writeln!(self.out, "T{to} S{:.0}", self.temperature(to, layer == 0))?;
        let swapped = self.swap(Some(from as i64), to, Some(layer), z, z, None)?;
        self.state.flushed.select(to, self.all);
        // Each nozzle keeps its own filament's retraction; with one nozzle
        // for all the filaments it is the one retraction, carried on to
        // the filament taken up (Extruder.cpp `m_share_retracted`, with
        // `single_extruder_multi_material`), so the new filament is
        // pushed on by as much as the change pulled back.
        if self.state.paths.is_some() || !s.single_nozzle {
            self.park(from, to);
        }
        self.state.blocks.give_back = 0.0;
        self.state.tool = to;
        self.state.tool_changes += 1;
        self.state.summary.tool_changes += 1;
        // The template may have touched the fans: they are set back to
        // the layer's speeds, which are known once the layer is laid out,
        // as the reference's cooling sets them at `;_FORCE_RESUME_FAN_SPEED`
        // (CoolingBuffer.cpp); not to the speeds in force, which before
        // the layer's own are set are the layer below's.
        self.resume_fans();
        for line in [swapped.command.as_deref(), swapped.after]
            .into_iter()
            .flatten()
        {
            self.out.extend_from_slice(line.as_bytes());
        }
        self.announce(to, layer == 0)?;
        self.hold_filament();
        Ok(in_place)
    }

    /// The last filament unloaded over the prime tower once the print is
    /// done ([`FinalPurge`]; GCode.cpp `WipeTowerIntegration::finalize`,
    /// `append_tcr2` with no new tool; WipeTower2.cpp `toolchange_Unload`).
    /// Dropped onto the tower, the nozzle goes over it at the height it is
    /// at, down to the purge's layer, rams the filament and waits clear of
    /// the ram; otherwise it comes round the tower to its corner and
    /// unloads there at the height it is at, a printer of one nozzle that
    /// rams with all but the ram ([`PutAway`]). Either way the unload ends
    /// with the planner's queue run empty, and the nozzle goes back up.
    fn final_purge(&mut self) -> Result<(), GcodeError> {
        let s = self.settings;
        let Some(purge) = s.final_purge.as_ref() else {
            return Ok(());
        };
        if !self.state.primed {
            return Ok(());
        }
        self.flush_labels()?;
        self.state.routing.kind = Kind::Outside;
        match &purge.drop {
            Some(drop) => {
                self.travel(purge.start, false, None)?;
                self.lower_to_tower(drop.z)?;
                for line in drop.lines.iter().filter(|line| line.points.len() >= 2) {
                    let motion = Motion {
                        speed: drop.speed,
                        ..self.motion(line.role, &line.flow, false)
                    };
                    self.travel(line.points[0], false, None)?;
                    if !drop.moves.is_empty() {
                        self.prime()?;
                        self.swap_current(true)?;
                        self.swap_moves(&drop.moves, None, 1)?;
                        self.swap_current(false)?;
                        break;
                    }
                    for point in &line.points[1..] {
                        self.extrude(*point, line.role, &line.flow, motion)?;
                    }
                }
                let length = self
                    .state
                    .position
                    .map_or(0.0, |at| distance(at, drop.park));
                self.go(drop.park, None, RAM_PARK_SPEED, length)?;
            }
            None => {
                self.pass_unloads();
                // Lifted whatever `z_hop_when_prime` says (GCode.cpp
                // `append_tcr2`, `is_final_purge`).
                self.leave_for_tower(purge.start, true)?;
                self.tower_route(purge.start, self.state.position)?;
                self.travel(purge.start, false, None)?;
                self.prime()?;
                if let Some(away) = &purge.still {
                    // Nothing is laid that would say what this is.
                    let named = self.state.role.map(role_name);
                    if named != Some(role_name(Role::PrimeTower)) {
                        let feature = self.tags().feature;
                        writeln!(self.out, "{feature}{}", role_name(Role::PrimeTower))?;
                    }
                    self.state.role = Some(Role::PrimeTower);
                    self.travel(away.from, false, None)?;
                    self.swap_current(true)?;
                    self.swap_moves(&away.moves, None, 1)?;
                    self.swap_current(false)?;
                    let length = self
                        .state
                        .position
                        .map_or(0.0, |at| distance(at, away.park));
                    self.go(away.park, None, RAM_PARK_SPEED, length)?;
                }
            }
        }
        self.sync_planner()?;
        self.leave_tower()?;
        Ok(())
    }

    /// On one nozzle the reference's own tower sets the new filament's
    /// temperature without waiting, on the first layer and wherever it
    /// differs from what it last set, the planner's queue let run empty
    /// first so the change comes with the moves (WipeTower2.cpp
    /// `toolchange_Unload`, `set_extruder_temp`).
    fn tower_temperature(&mut self, to: usize, layer: usize) -> io::Result<()> {
        let s = self.settings;
        if s.single_nozzle && s.prime_tower {
            let wanted = self.temperature(to, layer == 0);
            if wanted > 0.0 && (layer == 0 || self.state.tower_temperature != Some(wanted)) {
                self.sync_planner()?;
                writeln!(self.out, "M104 S{wanted:.0}")?;
                self.state.tower_temperature = Some(wanted);
            }
        }
        Ok(())
    }

    /// Lets the printer's planner queue run empty: `M400` on Klipper,
    /// `G4 S0` elsewhere (WipeTower.cpp `flush_planner_queue_command`).
    fn sync_planner(&mut self) -> io::Result<()> {
        let command = if self.settings.klipper {
            "M400"
        } else {
            "G4 S0"
        };
        writeln!(self.out, "{command}")
    }

    /// Sets the pressure advance of `tool`'s filament, as the reference's
    /// own tower does around a ram, to four places
    /// (WipeTower2.cpp `disable_linear_advance_value`).
    fn pressure_advance(&mut self, tool: usize, value: f64) -> io::Result<()> {
        let s = self.settings;
        if s.klipper {
            writeln!(self.out, "SET_PRESSURE_ADVANCE ADVANCE={value:.4}")
        } else if s.reprap {
            writeln!(self.out, "M572 D{tool} S{value:.4}")
        } else {
            writeln!(self.out, "M900 K{value:.4}")
        }
    }

    /// From one copy, finished, to the next, printing object by object
    /// (GCode.cpp `_do_export`, `finished_objects > 0`): `run` is the next
    /// copy's run and `first` its first layer's first entry. The filament
    /// is pulled back, and the tool changed here, over the copy just
    /// finished, when the next starts with another; the nozzle goes up to
    /// the highest layer printed so far, and across to the middle of the
    /// next copy's box at that height; then the printer's
    /// `printing_by_object_gcode`, and the first layer's temperatures,
    /// without waiting, where that G-code does not set them.
    ///
    /// Not as the reference in two places, on purpose. Where the tool is
    /// changed here, the height is written again after the change G-code,
    /// which may leave the nozzle anywhere: the reference sends its
    /// `travel_to_z` to the height it last knew, which writes nothing when
    /// that is already the highest layer's. And the stop of the copy just
    /// finished comes before the change's retraction, as it does before a
    /// change within a layer here (`body`).
    fn next_object(&mut self, run: usize, first: &Layer<'_>) -> Result<(), GcodeError> {
        // Power-loss recovery opened on the copy's second layer is closed
        // as the copy ends (Orca #11582 / #11616).
        if std::mem::take(&mut self.state.second_layer_done)
            && let Some((_, off)) = self.settings.power_loss_recovery
        {
            self.out.extend_from_slice(off.as_bytes());
        }
        let copy = self.all[0].plate.by_object[run].copy;
        let centre = {
            let [x, y] = self.copies()[copy].centre;
            Point2::from_mm(x, y)
        };
        let s = self.settings;
        if s.default_acceleration > 0.0 {
            self.accelerate_travel(s.travel_acceleration)?;
        }
        if first.filament != self.state.tool {
            self.leave_block(false)?;
            self.change_tool(
                first.filament,
                0,
                first.z,
                0,
                None,
                &[],
                None,
                None,
                None,
                true,
            )?;
            // The fans the change G-code may have touched are not known:
            // the next copy's first layer sets them, whatever they were
            // (the reference leaves its mark for them unread here, its
            // cooling being off between copies).
            self.out = fans::unmarked(&self.out);
            self.state.fans = fans::Running::default();
        } else {
            self.retract(false)?;
            self.flush_labels()?;
            self.filament_state()?;
            self.out = fans::unmarked(&self.out);
        }
        let s = self.settings;
        // Up: the lift the retraction asked for, and never below the
        // highest layer printed so far.
        let lifted = match (self.state.pending_lift.take(), self.state.height) {
            (Some(_), _) => self.state.z + self.state.pending_hop,
            (None, Some(height)) => height,
            // After a change, not below where its template left the head.
            (None, None) => (self.state.changed_at.unwrap_or(0.0)).max(self.state.z + s.z_hop),
        };
        // The reference goes to the highest layer without the Z offset
        // (GCode.cpp `_do_export`, `travel_to_z(m_max_layer_z)`), into the
        // copy just printed when the offset is above 0; not copied.
        let up = lifted.max(self.state.max_z + self.z_offset);
        // Also where the block just ended may be dropped, which took the
        // head up.
        let left = std::mem::take(&mut self.state.blocks.height_left);
        if left || self.state.height.is_none_or(|height| height < up - 1e-9) {
            self.feed(self.climb_speed());
            let feed_word = self.feed_word();
            writeln!(self.out, "G1 Z{up:.3}{feed_word}")?;
            if let Some(height) = self.state.height {
                self.spend((up - height) / self.climb_speed());
            }
            self.state.height = Some(up);
        }
        let length = self
            .state
            .position
            .map_or(f64::INFINITY, |from| distance(from, centre));
        self.go(centre, None, self.travel_speed(), length)?;
        self.state.wipe_path.clear();
        self.state.z = up;
        // The next layer's travel goes straight from here.
        self.state.routing.kind = Kind::Outside;
        self.state.routing.outside_once = true;
        // The printer's G-code between objects, told how many are done;
        // the first layer's temperatures where it does not set them
        // (GCode.cpp `_print_first_layer_bed_temperature`,
        // `_print_first_layer_extruder_temperatures`, not waiting).
        self.variables
            .set("current_object_idx", Value::Int(run as i64));
        let between = match &s.printing_by_object_gcode {
            Some(template) => self.filled("printing_by_object_gcode", template, Keep::Outputs)?,
            None => String::new(),
        };
        // The reference puts the temperature on the writer's record
        // whether or not the line is written (`set_bed_temperature` is
        // always called, "as if the custom start G-code emited these").
        let bed = self.file.first_layer_bed.unwrap_or(0.0);
        if bed != self.bed_on_record() {
            self.state.bed_set = Some(bed);
            if !sets_command(&between, &["M140", "M190"]) {
                writeln!(self.out, "M140 S{bed:.0} ; set bed temperature")?;
            }
        }
        if !sets_command(&between, self.nozzle_commands()) {
            let heat = self.first_layer_nozzles();
            self.out.extend_from_slice(heat.as_bytes());
        }
        if !between.is_empty() {
            self.state.flushed.read(&between, self.all);
            self.template_text(&between)?;
        }
        Ok(())
    }

    /// One physical layer: `parts` is what each filament prints on it, in
    /// order, and `cursor` where the first of them comes in the whole print.
    fn layer(
        &mut self,
        index: usize,
        parts: &[Layer<'_>],
        cursor: usize,
    ) -> Result<(), GcodeError> {
        let s = self.settings;
        let layer = &parts[0];
        let (top, mut height) = layer.reported();
        // Where the nozzle is before anything of the layer: its text is
        // timed from there, the way to a photo taken ahead of its lines too
        // (CoolingBuffer.cpp `m_current_pos`).
        let start = clock::Start {
            tool: self.state.tool,
            at: self.starts_at(&self.state),
            feedrate: self.state.feedrate.abs(),
        };
        self.begin_pass(parts)?;
        // What lies between it and the layer before: more than its own
        // height over layers that were laid with it as a slab.
        let before = self.state.layer_top;
        if self.object_layer.is_none() && s.own_heights {
            height = top - before;
        }
        self.state.layer_top = top;
        // The layer's number among its object's, printing object by
        // object, for everything that goes by the first layers; the
        // print's own count otherwise.
        let own = self.object_layer.map_or(index, |(number, _)| number);
        self.state.on_bed = own == 0;
        if s.bambu {
            // GCode.cpp `process_layer`: "; Z_HEIGHT: %g" and the height
            // as `%g`, in Bambu Studio's tags.
            writeln!(
                self.out,
                "; CHANGE_LAYER\n; Z_HEIGHT: {}\n; LAYER_HEIGHT: {}",
                stream_double(top),
                stream_double(height)
            )?;
        } else {
            writeln!(
                self.out,
                ";LAYER_CHANGE\n;Z:{:.3}\n;HEIGHT:{:.3}",
                top, height
            )?;
        }
        self.state.height_tag = height;
        self.state.height_of_tower = false;
        // Counted from 0, before the change as after it (GCode.cpp
        // `change_layer`: `m_layer_index + 1` before that goes up from -1).
        self.variables.set("layer_num", Value::Int(index as i64));
        // The highest layer begun, this one included (GCode.cpp
        // `process_layer`, `m_max_layer_z`), which the layer's templates
        // and the timelapse are given; by the end it is the print's top.
        self.variables
            .set("max_layer_z", Value::Float(self.state.max_z.max(top)));
        self.variables.set("layer_z", Value::Float(top));
        if let Some(template) = &s.before_layer_change_gcode {
            self.custom("before_layer_change_gcode", template)?;
        }
        // Stop oozing onto the finished layer while the nozzle moves on.
        if s.retract_when_changing_layer {
            self.retract(true)?;
        }
        // The last copy's stop, before the nozzle leaves the layer
        // (GCode.cpp `change_layer`).
        self.flush_labels()?;
        // In spiral vase mode the nozzle goes up to the layer at once, a
        // move of its own, which the spiral starts its ramp from
        // (GCode.cpp `change_layer`: "force to normal lift immediately in
        // spiral vase mode").
        let z = layer.level() + self.z_offset;
        if s.spiral.is_some() {
            self.feed(self.climb_speed());
            let feed_word = self.feed_word();
            writeln!(self.out, "G1 Z{z:.3}{feed_word}")?;
            if let Some(height) = self.state.height {
                self.spend((z - height).abs() / self.climb_speed());
            }
            self.state.height = Some(z);
            self.state.pending_lift = None;
        }
        self.variables.set("layer_num", Value::Int(index as i64));
        self.state.pictured = false;
        // Two nozzles, a smooth timelapse with its tower: the photo as the
        // layer starts, at the one spot for the whole print (GCode.cpp
        // `process_layer`, `!need_insert_timelapse_gcode_for_traditional`).
        if self.photos.as_ref().is_some_and(|photos| !photos.placed) {
            if s.retract_when_changing_layer {
                self.retract(false)?;
            }
            self.nozzle_photo(top, None, false)?;
        }
        // A bed-slinger with a smooth timelapse's tower takes its picture
        // as the layer starts, with no pull back (GCode.cpp
        // `process_layer`: `need_insert_timelapse_gcode_for_traditional`
        // is off once the tower takes the timelapse, and the i3 branch
        // after `change_layer`).
        if self.smooth_on_tower() {
            self.timelapse(top)?;
        }
        if let Some((_, Timelapse::LayerStart { .. })) = &s.time_lapse {
            // A farthest-point picture waits until the layer's farthest
            // point is known ([`Self::body`]).
            if !self.farthest_timelapse() {
                self.timelapse(top)?;
            }
        }
        if let Some(template) = &s.layer_change_gcode {
            self.mass_so_far();
            self.custom("layer_change_gcode", template)?;
        }
        // A calibration print's change at this layer, before the second
        // layer's things (GCode.cpp `process_layer`).
        if let Some(calibration) = &s.calibration {
            // The tool is named as the second layer's temperature names
            // it (GCodeWriter.cpp `set_temperature`).
            let tool =
                (self.all.len() > 1 && !s.single_nozzle).then(|| self.heater(self.state.tool));
            let text = calib::at_layer(calibration, index, self.layer_count, layer.z, tool);
            self.out.extend_from_slice(text.as_bytes());
            let corner =
                calib::corner_at(calibration, index, self.layer_count, &mut self.state.jerk);
            self.out.extend_from_slice(corner.as_bytes());
            if let Some(length) = calib::retraction_at(calibration, layer.z) {
                self.state.calibration_retraction = Some(length);
            }
            if let Some(speed) =
                calib::outer_wall_speed_at(calibration, index, self.layer_count, layer.z)
            {
                self.state.calibration_outer_wall_speed = Some(speed);
            }
            if let CalibrationKind::StringingGrid(grid) = &calibration.kind {
                self.stringing_layer(grid, index, layer.z - layer.height / 2.0, tool)?;
            }
        }
        // The first layer's printing acceleration, set as the layer
        // starts, before the first copy's label and the travel to it
        // (GCode.cpp `process_layer`, "BBS", `first_layer`); each line
        // still sets its own as it is laid.
        let first_layer_acceleration =
            s.default_acceleration > 0.0 && s.initial_layer_acceleration > 0.0;
        if own == 0 && first_layer_acceleration {
            self.accelerate(s.initial_layer_acceleration)?;
        }
        // And its jerk, and the junction deviation, set once there.
        let first_layer_jerk = s.jerks.filter(|jerks| jerks.initial_layer > 0.0);
        if own == 0 {
            if let Some(jerks) = first_layer_jerk {
                self.set_jerk(jerks.initial_layer);
            }
            if let Some((deviation, max)) = s.junction_deviation {
                let line = calib::junction_deviation_line(deviation, max, false);
                self.out.extend_from_slice(line.as_bytes());
            }
        }
        if own == 1 {
            self.state.second_layer_done = true;
            // GCode.cpp `process_layer`, the second layer's things: power
            // loss recovery as the printer asks, and a Bambu Lab printer's
            // scan of the first layer, the filament pulled back for it.
            if let Some((on, _)) = s.power_loss_recovery {
                self.out.extend_from_slice(on.as_bytes());
            }
            if s.bambu && s.scan_first_layer {
                self.retract(false)?;
                writeln!(
                    self.out,
                    "M976 S1 P1 ; scan model before printing 2nd layer\nM400 P100"
                )?;
                self.spend(0.1);
                self.unretract()?;
            }
            // Then the accelerations back from the first layer's: the
            // printing one, and the travel one where the first layer's
            // travel had one of its own ("Reset acceleration at second
            // layer"; Snapmaker #937 / #980).
            if first_layer_acceleration {
                self.accelerate(s.default_acceleration)?;
            }
            if let Some(jerks) = first_layer_jerk {
                self.set_jerk(jerks.default);
            }
            if s.default_acceleration > 0.0
                && s.travel_acceleration > 0.0
                && s.first_layer_travel_acceleration > 0.0
            {
                self.accelerate_travel(s.travel_acceleration)?;
            }
            if let Some(jerks) = s
                .jerks
                .filter(|jerks| jerks.travel > 0.0 && jerks.first_layer_travel > 0.0)
            {
                self.set_jerk(jerks.travel);
            }
        }
        // The stringing grid sets the nozzle's temperature itself from the
        // second layer on (GCode.cpp `process_layer`, "Review B1").
        let grid = matches!(
            s.calibration.as_ref().map(|calibration| &calibration.kind),
            Some(CalibrationKind::StringingGrid(_))
        );
        // Where every tool stays hot (no ooze prevention, nor one nozzle
        // for them all), those not in use change with it (GCode.cpp
        // `process_layer`, "Transition from 1st to 2nd layer").
        let kept_hot = s.standby_temperature_delta.is_none()
            && s.idle_temperature.is_none()
            && !s.single_nozzle
            && !s.any_head
            && !s.bambu
            && !grid;
        if own == 1 {
            self.filament_heat();
            for (tool, filament) in self.all.iter().enumerate().filter(|_| kept_hot) {
                let used = (self.variables.list("is_extruder_used"))
                    .is_some_and(|used| used.get(tool) == Some(&Value::Bool(true)));
                let to = filament.nozzle_temperature;
                if tool != self.state.tool
                    && used
                    && !self.in_first_phase(tool)
                    && to > 0.0
                    && to != filament.nozzle_temperature_initial_layer
                {
                    let line = self.heat(to, tool, false, "");
                    self.out.extend_from_slice(line.as_bytes());
                }
            }
            // One of 0 says nothing: the first layer's stays.
            if let Some(own) = &s.print_mode {
                self.mode_temperatures(own);
            } else if s.nozzle_temperature > 0.0
                && s.nozzle_temperature != s.nozzle_temperature_initial_layer
                && !self.in_first_phase(self.state.tool)
                && !grid
            {
                // With several tools the one in use is named; the others
                // get their temperature when their turn comes. One nozzle
                // is never named (GCodeWriter.cpp `set_temperature`).
                let line = self.heat(s.nozzle_temperature, self.state.tool, false, "");
                self.out.extend_from_slice(line.as_bytes());
            }
            // The bed for the rest of the print: the hottest any filament
            // of the first layer asks for on this plate, written unless it
            // is what the bed was last set to (GCode.cpp `process_layer`,
            // `get_bed_temperature_max`; GCodeWriter.cpp
            // `set_bed_temperature`). For Klipper the reference sets no
            // bed before the start G-code and so has none on record: the
            // line is always written there, the printer's own start macro
            // having heated the bed (`_do_export` skips
            // `_print_first_layer_bed_temperature` for Klipper); printing
            // object by object, a later copy's second layer finds on
            // record what the print has set since. A plate
            // type the filament has no temperature for counts as 0, as
            // there.
            if !self.any_first_phase() {
                self.other_layers_bed()?;
            }
        } else if own > 1 {
            self.end_first_phases(before, kept_hot)?;
        }
        // What the person set at this layer, after the layer change and
        // whatever the second layer resets, before anything is printed.
        // "PA Pattern" puts its own in their place (Plater.cpp
        // `_calib_pa_pattern_gen_gcode` replaces the plate's).
        if let Some(CalibrationKind::PressureAdvancePattern(layers)) =
            s.calibration.as_ref().map(|calibration| &calibration.kind)
        {
            if let Some((text, fed)) = layers.get(index) {
                write!(self.out, "{}\n{text}\n", self.tags().custom)?;
                let volume = fed * PI * (s.filament_diameter / 2.0).powi(2);
                self.state.summary.filament_mm += fed;
                self.state.summary.filament_mm3 += volume;
                if let Some(used) = self.state.used.get_mut(self.state.tool) {
                    used.0 += fed;
                    used.1 += volume;
                }
                if let Some(apart) = self.state.apart.get_mut(self.state.tool) {
                    apart.0 += fed;
                    apart.1 += volume;
                }
            }
        } else if let Some(code) = self.codes.iter().find(|code| code.z == top) {
            self.layer_code(&code.code)?;
        }
        self.state.first_layer = own == 0;
        self.state.layer = index;
        self.state.top = layer.z;
        self.ways.clear();
        // The nozzle itself moves up with the layer's first travel.
        self.state.z = z;
        self.state.max_z = self.state.max_z.max(top);
        if own == 0 {
            (self.below, self.held_by, self.ground) = (None, None, None);
        } else {
            self.lies_on(layer);
        }

        let last = match self.object_layer {
            Some((number, count)) => number + 1 == count,
            None => index + 1 == self.layer_count,
        };
        // A layer brought to the time all the layers are to take waits for
        // what it still lacks at its end, where it may (`even.rs`): the
        // wait is laid out with the layer, kept or dropped once its time is
        // known. Not on the first layer or the last.
        let controlled = self.even.as_ref().filter(|even| even.controls(own));
        let target = controlled.map(|even| even.target(index));
        // The tower that is there for the time its loops take comes last
        // then, after the wait, so that the nozzle does not go from the wait
        // straight back to the part; not with a smooth timelapse, whose
        // photo it follows (GCode.cpp `process_layer`, `deferred_time_tower`).
        self.tower_last = own > 0
            && !last
            && controlled.is_some()
            && !self.on_smooth()
            && parts.iter().any(|part| part.time_tower.is_some())
            && (parts.iter()).all(|part| part.filament == self.state.tool);
        self.evens_out =
            own > 0 && !last && controlled.is_some_and(|even| even.asked.wait != even::Wait::Off);
        // Where the layers are not brought to one time a short one of an
        // object only waits.
        let short = (self.waits)
            .filter(|waits| own > 0 && !last && waits.holds(own))
            .filter(|_| parts.iter().any(|part| part.has_object()));
        self.wait_target = match short {
            Some(waits) => waits.target,
            None if self.evens_out => target.unwrap_or(0.0).max(1.0),
            None => 0.0,
        };

        // What fill it was given for its time, to set beside what it takes.
        if let Some(given) = (parts.iter())
            .find_map(|part| part.given)
            .filter(|_| self.even.is_some())
        {
            writeln!(
                self.out,
                "; CLT_INFILL lines={} density={:.0} pred={:.2}",
                given.lines.unwrap_or(0),
                given.density.unwrap_or(0.0) * 100.0,
                given.time,
            )?;
        }

        // Lay the layer out to see how long it takes; if that is too short
        // for it to cool, lay it out again, slower.
        let head = self.out.len();
        let changes_before = self.state.tool_changes;
        // With what the G-codes are given to read, where one may change it:
        // the layer laid out again tells them the same as the first time.
        let told = parts.iter().any(|part| part.filament != self.state.tool)
            || !s.role_gcode.iter().all(Option::is_none);
        let before = (self.state.clone(), told.then(|| self.variables.clone()));
        self.slowdowns.clear();
        self.held_walls.clear();
        self.measured.clear();
        self.measured_used = 0;
        self.factor = target.map(|_| 1.0);
        self.body(own, parts, cursor)?;
        // The last spiral layer is laid again after itself, flat, and
        // the reference's cooling sees it twice (`spiral_vase.rs`).
        let doubled = self.spiral_layer
            && match self.object_layer {
                Some((number, count)) => number + 1 == count,
                None => index + 1 == self.layer_count,
            };
        let all = self.all;
        let tools = fans::Tools {
            first: start.tool,
            count: all.len(),
            prefix: if s.manual_filament_change {
                MANUAL_TOOL_CHANGE
            } else {
                "T"
            },
            cooling: before.0.object_cooling,
        };
        // Each filament's lines are slowed by its own settings, and its fan
        // goes by the layer's time.
        // So are those of an object with values of its own, listed after
        // the filaments (CoolingBuffer.cpp `obj_slowdown_groups`); not where
        // every layer takes one time.
        let own_slows = |s: &&PrintSettings| {
            self.even.is_none() && (s.object_cooling.as_ref()).is_some_and(|o| !o.slows.is_empty())
        };
        let filaments: Vec<Option<Cooled>> = (all.iter().chain(self.regions))
            .map(|s| {
                s.slow_down_for_layer_cooling.then_some(Cooled {
                    layer_time: s.slow_down_layer_time,
                    min_speed: s.slow_down_min_speed,
                })
            })
            .collect();
        let changed = self.state.tool_changes != changes_before;
        let longest = (all.iter().zip(&filaments).enumerate())
            .filter(|(tool, _)| changed || *tool == start.tool)
            .map(|(_, (s, cooled))| {
                let layer_time = cooled.map_or(0.0, |cooled| cooled.layer_time);
                s.fan_cooling_layer_time.max(layer_time)
            })
            .chain(
                (self.regions.iter())
                    .filter(|s| s.object_cooling.is_some())
                    .map(|s| s.fan_cooling_layer_time),
            )
            .chain((self.regions.iter().filter(own_slows)).map(|s| s.slow_down_layer_time))
            .fold(self.wait_target, f64::max);
        let longest = match self.even {
            // How long every layer takes is told in the end.
            Some(_) => f64::INFINITY,
            None => longest,
        };
        let asked = clock::Asked { filaments, longest };
        let (mut slowdowns, mut seconds) = self.time_layer(start, tools, doubled, &asked);
        // The same without the tower that is there for the time it takes.
        let without = self.time_without(start, tools, doubled, &asked);
        // What the fans go by, and the wait the layer ends with.
        let mut fanned = None;
        let mut waits = None;
        let mut shuttles = None;
        let mut pace = None;
        let mut said = None;
        let controlled = target.is_some() && self.extruding;
        if let (true, Some(target)) = (controlled, target) {
            let wanted = self.wanted(target, &asked);
            let off = without.unwrap_or(seconds);
            let mut probe = None;
            if let Some(even) = &self.even
                && even.probes.is_some()
            {
                probe = Some(self.probe(start, tools, &wanted, off));
            } else {
                let (raw, settled) = self.even_out(start, tools, &wanted);
                seconds = settled.time;
                fanned = Some(target);
                waits = settled.parks.then_some(settled.wait).flatten();
                shuttles = settled.shuttles;
                pace = settled.pace;
                said = Some(even::comment(raw, target, &settled));
                if settled.factor != 1.0 {
                    self.out.truncate(head);
                    self.take_back(before.clone());
                    self.factor = Some(settled.factor);
                    self.body(own, parts, cursor)?;
                }
                if settled.factor < 1.0 {
                    self.state.summary.slowed_layers += 1;
                }
                if let Some(even) = &mut self.even {
                    even.added.count(&settled, off);
                }
            }
            if let Some(probes) = self.even.as_mut().and_then(|even| even.probes.as_mut()) {
                probes.extend(probe);
            }
            slowdowns.clear();
        }
        // Slowed, an outer wall may come into the speeds the printer rings
        // at, which it was kept out of when laid: it is then held at the
        // top of them and the rest of the layer slowed more, or, where that
        // falls short, at the bottom (CoolingBuffer.cpp
        // `slow_down_layer_as_off`, Orca #17534).
        if let Some(band) = s.resonance_avoidance.filter(|_| !controlled) {
            let ringing = self.ringing(&slowdowns, band);
            if ringing.iter().any(|rings| *rings) {
                let wanted = 0.998 * seconds.min(asked.longest_layer_time());
                for speed in [band.1, band.0] {
                    self.out.truncate(head);
                    self.take_back(before.clone());
                    self.held_walls = (ringing.iter())
                        .map(|rings| rings.then_some((band.1, speed)))
                        .collect();
                    self.body(own, parts, cursor)?;
                    (slowdowns, seconds) = self.time_layer(start, tools, doubled, &asked);
                    if seconds >= wanted {
                        break;
                    }
                }
            }
        }
        if let Some(even) = self.even.as_mut().filter(|_| !controlled) {
            let off = without.unwrap_or(seconds);
            even.added.longer += seconds - off;
            even.added.off += off;
            if let Some(probes) = &mut even.probes {
                probes.push(even::Probe {
                    on: seconds,
                    off,
                    ..even::Probe::default()
                });
            }
        }
        let slowed = slowdowns.iter().any(|slowdown| *slowdown != Slowdown::NONE);
        if slowed {
            self.out.truncate(head);
            self.take_back(before);
            self.slowdowns = slowdowns;
            self.body(own, parts, cursor)?;
        }
        if slowed || !self.held_walls.is_empty() {
            self.state.summary.slowed_layers += 1;
        }
        if let Some(pace) = pace {
            clock::pace_loops(&mut self.out, head, pace);
        }
        self.clock.remember(&self.out);
        let paused = if self.evens_out {
            let text = &self.out[head..];
            let waited = match (shuttles, waits) {
                (Some(seconds), _) => Some(pause::waited(text, true, seconds)),
                (None, Some(seconds)) => Some(pause::waited(text, false, seconds)),
                (None, None) => None,
            };
            pause::settle(&mut self.out, head, waited.as_deref())
        } else if let Some(waits) = short {
            let target = pause::target_as_read(waits.target);
            let waited = waits.missing(target, asked.longest_layer_time(), seconds);
            pause::settle(&mut self.out, head, waited.map(pause::wait).as_deref())
        } else {
            false
        };
        self.paused = paused;
        if paused {
            self.state.summary.paused_layers += 1;
        }
        clock::take_out_marks(&mut self.out, head);
        self.factor = None;

        // The fans, now that the layer's time is known: its first
        // filament's ahead of the layer, where the reference sets them.
        let early = (all.iter()).any(|s| s.pre_start_fan_time > 0.0 && s.overhang_fan.is_some());
        let times = if early && find(&self.out, FAN_OVER_AIR).is_some() {
            self.clock.lines(start, &self.out)
        } else {
            Vec::new()
        };
        let number = self.number(own);
        let fanned = fanned.unwrap_or(seconds);
        // A slab on the bed is its filament's first layer (GCode.cpp
        // `set_first_layer_phase_layer_ids`).
        let top = self.state.layer_top;
        let (regions, even) = (self.regions, self.even.is_some());
        let speeds = |tool: usize| {
            let own = tool.checked_sub(all.len()).and_then(|at| regions.get(at));
            let s = own.unwrap_or_else(|| &all[tool]);
            let number = match top <= s.first_phase + 1e-4 {
                true => 0,
                false => number,
            };
            match own.and_then(|own| own.object_cooling.as_ref()) {
                // The time to slow down to is the filament's where the
                // object's is not gone by.
                Some(cooling) if even && !cooling.slows.is_empty() => {
                    let s = PrintSettings {
                        slow_down_layer_time: all[cooling.filament].slow_down_layer_time,
                        ..s.clone()
                    };
                    fans::Speeds::of(&s, number, fanned)
                }
                _ => fans::Speeds::of(s, number, fanned),
            }
        };
        // How long the auxiliary fans have to follow an object's own speeds.
        let own_fans = |tool: usize| {
            let own = regions.get(tool.checked_sub(all.len())?)?;
            let set = own.object_cooling.as_ref()?.auxiliary();
            (!own.auxiliary_fans.is_empty() && !set.is_empty()).then_some(set)
        };
        if (all.len()..all.len() + regions.len()).any(|at| own_fans(at).is_some()) {
            let times = match times.is_empty() {
                true => self.clock.lines(start, &self.out),
                false => times.clone(),
            };
            (self.state.summary.fan_visits).count(&self.out, &times, tools, &own_fans);
        }
        let mut text = std::mem::take(&mut self.out);
        if let Some(said) = said {
            text.splice(0..0, said.into_bytes());
        }
        self.out = fans::settle(&text, &times, tools, &mut self.state.fans, &speeds);
        Ok(())
    }

    /// Back to where the layer started, to lay it out once more.
    fn take_back(&mut self, (state, variables): (State, Option<Variables>)) {
        self.state = state;
        if let Some(variables) = variables {
            self.variables = variables;
        }
        self.settings = &self.all[self.state.tool];
        self.filament_area = PI * (self.settings.filament_diameter / 2.0).powi(2);
        self.measured_used = 0;
    }

    /// How much each filament of the layer just laid is to be slowed, and
    /// how long the layer then takes.
    fn time_layer(
        &self,
        start: clock::Start,
        tools: fans::Tools<'_>,
        twice: bool,
        asked: &clock::Asked,
    ) -> (Vec<Slowdown>, f64) {
        // What the smoothing does to the layer counts before it is slowed,
        // as in the reference.
        let smoothed =
            (self.smoother.as_ref()).map(|smoother| smoother.ahead(&self.out, self.timed_from));
        let (text, free, from) = match &smoothed {
            Some(ahead) => (ahead.text.as_slice(), ahead.free.as_slice(), ahead.from),
            None => (self.out.as_slice(), self.free.as_slice(), self.timed_from),
        };
        let scaled = self.scaled_of(smoothed.as_ref());
        let laid = clock::Laid {
            text,
            free,
            scaled: &scaled,
            from,
            twice,
            tools,
        };
        self.clock.cool(start, &laid, asked)
    }

    /// Which of the lines that may be slowed are slowed in proportion, as
    /// the smoothing leaves them where it has gone `ahead`.
    fn scaled_of(&self, ahead: Option<&smoothing::Ahead>) -> Vec<usize> {
        let Some(ahead) = ahead.filter(|_| !self.scaled.is_empty()) else {
            return self.scaled.clone();
        };
        (ahead.whose.iter().enumerate())
            .filter(|(_, whose)| self.scaled.binary_search(whose).is_ok())
            .map(|(own, _)| own)
            .collect()
    }

    /// How long the layer just laid takes with nothing in it that is there
    /// for its time alone; none where there is no such thing.
    fn time_without(
        &self,
        start: clock::Start,
        tools: fans::Tools<'_>,
        twice: bool,
        asked: &clock::Asked,
    ) -> Option<f64> {
        find(&self.out, clock::ONLY_START)?;
        let ahead =
            (self.smoother.as_ref()).map(|smoother| smoother.ahead(&self.out, self.timed_from));
        let scaled = self.scaled_of(ahead.as_ref());
        let laid = clock::Laid {
            text: ahead.as_ref().map_or(&self.out, |ahead| &ahead.text),
            free: ahead.as_ref().map_or(&self.free, |ahead| &ahead.free),
            scaled: &scaled,
            from: ahead.as_ref().map_or(self.timed_from, |ahead| ahead.from),
            twice,
            tools,
        };
        Some(self.clock.cooled_without(start, &laid, asked))
    }

    /// What a layer is to be brought to.
    fn wanted(&self, target: f64, asked: &clock::Asked) -> even::Wanted {
        let own = self.even.as_ref().map(|even| even.asked);
        even::Wanted {
            target,
            tolerance: own.map_or(0.0, |own| own.tolerance),
            speedup: own.map_or(0.0, |own| own.speedup),
            slowdown: own.map_or(0.0, |own| own.slowdown),
            floor: asked.longest_layer_time(),
            least: 1.0,
            loops: own.map_or(1.0, |own| own.tower_min_speed),
        }
    }

    /// Hands `with` the clock, the layer just laid and how far each of its
    /// lines may be retimed, all of it as the smoothing will leave it.
    fn retimed<T>(
        &self,
        tools: fans::Tools<'_>,
        with: impl FnOnce(&clock::Laid<'_>, &[Option<even::Reach>]) -> T,
    ) -> T {
        let smoothed =
            (self.smoother.as_ref()).map(|smoother| smoother.ahead(&self.out, self.timed_from));
        match &smoothed {
            Some(ahead) => {
                let reaches: Vec<_> = (ahead.whose.iter())
                    .map(|whose| self.reaches.get(*whose).copied().flatten())
                    .collect();
                let laid = clock::Laid {
                    text: &ahead.text,
                    free: &ahead.free,
                    scaled: &self.scaled_of(Some(ahead)),
                    from: ahead.from,
                    twice: false,
                    tools,
                };
                with(&laid, &reaches)
            }
            None => {
                let laid = clock::Laid {
                    text: &self.out,
                    free: &self.free,
                    scaled: &self.scaled,
                    from: self.timed_from,
                    twice: false,
                    tools,
                };
                with(&laid, &self.reaches)
            }
        }
    }

    /// The layer just laid brought to one time: how long it takes as laid,
    /// and what it is brought to.
    fn even_out(
        &self,
        start: clock::Start,
        tools: fans::Tools<'_>,
        wanted: &even::Wanted,
    ) -> (f64, even::Settled) {
        let waits = (self.even.as_ref()).is_some_and(|even| even.asked.wait != even::Wait::Off);
        self.retimed(tools, |laid, reaches| {
            self.clock.even(start, laid, reaches, wanted, waits)
        })
    }

    /// What the layer just laid could be brought to; `off` is how long it
    /// takes with none of that.
    fn probe(
        &self,
        start: clock::Start,
        tools: fans::Tools<'_>,
        wanted: &even::Wanted,
        off: f64,
    ) -> even::Probe {
        self.retimed(tools, |laid, reaches| {
            self.clock.probe(start, laid, reaches, wanted, off)
        })
    }

    /// For each filament, whether being slowed brings one of its outer
    /// walls into `band`, the speeds the printer rings at.
    fn ringing(&self, slowdowns: &[Slowdown], band: (f64, f64)) -> Vec<bool> {
        let mut ringing = vec![false; slowdowns.len()];
        for &(tool, speed) in &self.wall_speeds {
            let slowed = slowdowns[tool].apply(speed);
            ringing[tool] |= slowed < speed && slowed > band.0 + 1e-4 && slowed < band.1 - 1e-4;
        }
        ringing
    }

    /// Everything the layer prints, each filament's part in turn.
    fn body(&mut self, index: usize, parts: &[Layer<'_>], cursor: usize) -> Result<(), GcodeError> {
        self.free.clear();
        self.scaled.clear();
        self.reaches.clear();
        self.wall_speeds.clear();
        self.timed_from = 0;
        self.tool_changes_before = self.state.tool_changes;
        self.extruding = false;
        // GCode.cpp `process_layer`: a layer with work on the prime tower
        // has its timelapse picture before the first tool's.
        let towered_layer = parts
            .iter()
            .any(|part| !part.tower.is_empty() || part.wipe.is_some() || !part.visits.is_empty());
        // The tower that is there for its time comes last ([`Self::tower_last`]).
        let last_visit = (parts.iter())
            .find(|part| self.tower_last && part.time_tower.is_some())
            .copied();
        let bare: Vec<Layer<'_>>;
        let parts = if last_visit.is_some() {
            bare = (parts.iter())
                .map(|part| Layer {
                    tower: &[],
                    visits: &[],
                    time_tower: None,
                    ..*part
                })
                .collect();
            &bare
        } else {
            parts
        };
        let traditional = matches!(&self.settings.time_lapse, Some((_, Timelapse::Traditional)))
            && !self.smooth_on_tower();
        // A farthest-point picture is taken the moment the nozzle gets
        // there ([`Self::lay`]); on a layer with nothing to measure from,
        // before anything is laid (GCode.cpp `process_layer`).
        if self.farthest_timelapse() && !self.state.pictured && !parts.is_empty() {
            self.variables
                .set("farthest_point_timelapse_enabled", Value::Bool(true));
            self.state.farthest = bambu_vars::farthest_point(parts);
            if self.state.farthest.is_none() {
                self.timelapse(parts[0].reported().0)?;
            }
        }
        // Two nozzles: the layer's farthest point and the nozzle printing
        // it (GCode.cpp `compute_farthest_point`); the photo nozzle takes
        // it there in passing ([`Self::lay`]), else the photo is placed
        // with the other nozzle active.
        if let Some(photos) = self.photos.as_mut() {
            photos.far = None;
            photos.far_on_photo_head = false;
            photos.inserted = false;
            if photos.farthest {
                let found = bambu_vars::farthest_point_of(parts);
                let photo = photos.photo_extruder(self.current_run);
                photos.far = found.map(|(point, _)| point);
                photos.far_on_photo_head =
                    found.is_some_and(|(_, filament)| photos.map.extruder(filament) == photo);
                self.state.farthest = photos.far.filter(|_| photos.far_on_photo_head);
            }
        }
        let on_first = self.state.first_layer;
        let mut laid_to = 0;
        for (offset, layer) in parts.iter().enumerate() {
            // Laid with the one before it.
            if offset < laid_to {
                continue;
            }
            let regions = (parts[offset + 1..].iter())
                .take_while(|next| together::goes_on(layer, next))
                .count();
            laid_to = offset + 1 + regions;
            let regions = &parts[offset..laid_to];
            self.state.first_layer = on_first || self.in_first_phase(layer.filament);
            self.pass_beneath(layer);
            self.part_beneath(layer);
            // To the tower, a tool change and a picture from over a pass.
            if layer.filament != self.state.tool
                || !layer.tower.is_empty()
                || layer.wipe.is_some()
                || !layer.visits.is_empty()
            {
                self.pass_lift()?;
            }
            // Two nozzles: before a change away from a nozzle that may take
            // the photo (`timelapse_head_ok`), on the tower before its
            // visit, without one before the change (GCode.cpp
            // `process_layer`).
            if let Some(photos) = &self.photos
                && photos.placed
                && !photos.inline()
                && !self.state.pictured
                && photos.head_ok(self.state.tool, self.current_run)
                && (!layer.visits.is_empty()
                    || !layer.tower.is_empty()
                    || layer.wipe.is_some()
                    || layer.filament != self.state.tool)
            {
                self.placed_photo(layer.reported().0, false)?;
            }
            if traditional
                && !self.state.pictured
                && (!layer.tower.is_empty() || layer.wipe.is_some() || !layer.visits.is_empty())
            {
                self.timelapse(layer.reported().0)?;
            }
            // The stop of the copy the last tool printed, before the tool
            // change and the tower, which belong to no copy (GCode.cpp
            // `append_tcr`), and before the change's retraction, which a
            // printer skipping the copy must still make. Not as the
            // reference where the tool is changed in place
            // (`append_tcr2`): it leaves the stop to the first travel
            // after the change G-code, so the retraction, wipe and lift
            // before the change are part of that copy and are skipped
            // with it. With no tower on the plate the change itself may be
            // part of the copy, printing object by object (`leave_block`).
            // Off to the tower before the change, to finish what the old
            // filament lays there (`is_finish_first`), it is pulled back,
            // wiped and lifted as before any travel: what the change pulls
            // back, which may be nothing, comes after.
            let finishes = layer.visits.first().is_some_and(|visit| visit.finish_first);
            if layer.filament != self.state.tool && !finishes {
                let blocks = &mut self.state.blocks;
                let first = (blocks.unused.get_mut(layer.filament)).is_some_and(std::mem::take);
                let inside = !first
                    && (self.object_layer).is_some_and(|(number, _)| number < blocks.outside_from);
                self.leave_block(inside)?;
            } else {
                // Off to the tower with no change yet: pulled back within
                // the block, as before any travel (GCode.cpp `append_tcr`).
                // On to the next copy with the same filament it is the
                // travel there that pulls back, wipes and lifts, and writes
                // the stop between the two (GCode.cpp `travel_to`).
                let to_tower = !layer.tower.is_empty() || !layer.visits.is_empty();
                if to_tower {
                    if self.state.label_end.is_some() {
                        self.back_to_tower(|writer| writer.retract(false))?;
                    }
                    self.flush_labels()?;
                    self.end_object_retraction()?;
                    self.filament_state()?;
                }
            }
            // To a prime tower, on it and away from it are moves outside
            // the part (GCode.cpp `append_tcr`: `use_external_mp_once`
            // before the move to the tower and after the tower). The
            // first move with a tool just taken up starts from nowhere
            // known and goes straight, here as there.
            let towered = layer.filament != self.state.tool
                || !layer.tower.is_empty()
                || !layer.visits.is_empty();
            // What the part's last line was laid at, for the way back from
            // the reference's own tower.
            let part_acceleration = self.state.acceleration;
            let own_only = layer.time_tower.is_some() && !self.on_smooth();
            if own_only {
                self.out.extend_from_slice(clock::ONLY_START);
            }
            self.loop_rate = layer.time_tower.filter(|_| index > 0);
            if towered {
                self.state.routing.kind = Kind::Outside;
            }
            // Where the tower stands lower than the layer, what is laid
            // on it is laid down there.
            let low = match layer.pass {
                Some(pass) => Some(layer.tower_z.unwrap_or(pass.anchor)),
                None => layer.tower_z.filter(|tower| *tower < layer.z - 1e-6),
            };
            let aside = layer.visits.is_empty()
                && layer.filament != self.state.tool
                && layer.wipe.is_some();
            if !layer.visits.is_empty() {
                // Changed away from the tower, for a thinner layer, before a
                // visit that changes nothing.
                if layer.filament != self.state.tool
                    && !layer.visits.iter().any(|visit| visit.tool_change)
                {
                    self.interface_fan(None)?;
                    self.state.waits_at_tower = false;
                    self.change_tool(
                        layer.filament,
                        index,
                        layer.level(),
                        cursor + offset,
                        None,
                        &[],
                        None,
                        low,
                        None,
                        offset == 0,
                    )?;
                }
                for visit in layer.visits {
                    if visit.tool_change && layer.filament != self.state.tool {
                        self.interface_fan(None)?;
                    }
                    self.bambu_visit(layer, visit, index, low)?;
                }
            } else if layer.filament != self.state.tool {
                let over = (layer.wipe.map(|wipe| wipe.start)).or_else(|| {
                    layer
                        .tower
                        .first()
                        .and_then(|line| line.points.first().copied())
                });
                let before = self.state.position;
                // The new filament starts at the layer's fan (CoolingBuffer.cpp
                // closes the role fans at a tool change).
                self.interface_fan(None)?;
                let laid_before = layer.before.is_some_and(|before| !before.lines.is_empty());
                let enter = match layer.before.filter(|_| laid_before) {
                    Some(before) => {
                        self.tower_before(before, layer.enter, layer.ram.is_some(), over, low)?;
                        &[]
                    }
                    None => layer.enter,
                };
                if aside {
                    self.speed_override(true);
                }
                self.state.waits_at_tower =
                    self.waits_at_tower(layer.filament, layer.wipe.is_some());
                let in_place = self.change_tool(
                    layer.filament,
                    index,
                    layer.level(),
                    cursor + offset,
                    over,
                    enter,
                    layer.ram,
                    low,
                    layer.wipe.and_then(|wipe| wipe.cool),
                    // On the tower already, the change is made there
                    // (`force_travel`).
                    offset == 0 || laid_before,
                )?;
                if over.is_none() {
                    self.pass_changed();
                }
                // A tool changed where it was comes round the tower and in
                // through the gap in its wall (GCode.cpp `append_tcr2`, in
                // place: `travel_to_tower_gap` after the change G-code).
                // It goes in through the gap, as that code is plainly for
                // and as the reference does since aceRage/EdgeSlicer#1034
                // (`travel_to_tower_gap` given `gap_entry_pos`); before it
                // the reference went round to where the block starts and
                // in level with the block's first row, across the wall
                // beside the gap.
                if in_place {
                    // At the height the change left it at, where that is
                    // over the layer, until it is over the block
                    // (aceRage/EdgeSlicer#1109). Not as the reference where
                    // the template also puts `position[2]` up for its lift,
                    // as the U1's does: that is the same lift told twice,
                    // and the reference goes up by it once more.
                    if let Some(height) = self.state.changed_at
                        && height > self.state.z + self.settings.z_hop
                    {
                        self.state.height = Some(height);
                    }
                    let first =
                        (layer.enter.first().copied()).or(layer.wipe.map(|wipe| wipe.start));
                    // From where the change was made, where the change
                    // G-code is not known to have moved the nozzle
                    // (`pos_before_toolchange`).
                    if let Some(first) = first {
                        self.tower_route(first, self.state.position.or(before))?;
                    }
                    for point in layer.enter {
                        self.travel(*point, false, None)?;
                    }
                    if let Some(wipe) = layer.wipe.filter(|_| self.state.waits_at_tower) {
                        self.travel(wipe.start, false, None)?;
                        self.wait_at_tower(wipe.start, wipe.sides, index, wipe.interface())?;
                    }
                } else if let Some(wipe) = layer.wipe {
                    // Changed over the tower: on to where the block starts
                    // and down to the layer, as the tower's own moves
                    // (WipeTower2.cpp, the block's first move; GCode.cpp
                    // `append_tcr2`, "Force restore layer Z"), with the
                    // filament as the change left it.
                    if self.state.waits_at_tower {
                        self.wait_at_tower(wipe.start, wipe.sides, index, wipe.interface())?;
                    }
                    let length = self
                        .state
                        .position
                        .map_or(0.0, |at| distance(at, wipe.start));
                    let s = self.settings;
                    self.go(wipe.start, None, s.travel_speed, length)?;
                    let z = self.state.z;
                    if self.state.height != Some(z) {
                        self.feed(self.climb_speed());
                        let feed_word = self.feed_word();
                        writeln!(self.out, "G1 Z{z:.3}{feed_word}")?;
                        if let Some(height) = self.state.height {
                            self.spend((height - z).abs() / self.climb_speed());
                        }
                        self.state.height = Some(z);
                    }
                    self.state.pending_lift = None;
                }
            }
            let waited = std::mem::take(&mut self.state.waits_at_tower);
            if let Some(wipe) = layer.wipe {
                self.tower_wipe(wipe, low, layer.ram.is_some(), waited)?;
                if aside {
                    self.speed_override(false);
                }
            }
            self.part_height = layer.slabs.then_some(layer.height);
            self.region_walls(layer);
            self.state.tower_first = layer.tower_first;
            self.tower_lines(layer.tower, low, layer.wipe.is_some())?;
            self.state.tower_first = false;
            // With no acceleration of its own a travel goes at what is set:
            // off the tower at the part's again, not at the tower's (GCode.cpp
            // `append_tcr2`, `prev_print_accel`).
            if towered && !self.settings.bambu_tower && self.settings.travel_acceleration <= 0.0 {
                self.accelerate(part_acceleration)?;
            }
            // Straight up off the tower before going anywhere.
            if !self.pass_leaves_tower() {
                self.leave_tower()?;
            }
            self.loop_rate = None;
            if own_only {
                self.out.extend_from_slice(clock::ONLY_END);
            }
            self.pass_visit(layer.z);
            self.state.routing.outside_once |= towered;
            // Ironing has a fan speed of its own once the fan is on at
            // all (CoolingBuffer.cpp: not on the first layers it is
            // kept off for).
            let ironing_fan = self
                .settings
                .ironing_fan_speed
                .filter(|_| self.fan_by_role(self.settings, index))
                .map(cooling::pwm);
            let picture = traditional && !towered_layer;
            let homes = homes(layer);
            // The stringing grid sets each column's retraction as its copy
            // starts, and `gcode_label_objects` names each copy where it
            // starts and stops, labelled for cancelling or not (GCode.cpp
            // `process_layer`, l.9779 and 9911 at the pin), so either
            // prints copy by copy, as the reference prints every plate (the
            // loop over `instances_to_print`).
            // So does a pass: the nozzle goes from one copy to the next over
            // all of them. And so does travel that goes round the walls,
            // which is routed otherwise from copy to copy than inside one.
            let by_copy = (self.stringing_grid().is_some()
                || self.all[0].label_comments
                || self.all[0].listed_order
                || (self.settings.reduce_crossing_wall && self.copies().len() > 1)
                || self.in_pass())
                && !self.copies().is_empty();
            if self.labelling().is_none() && !by_copy {
                let around: Vec<&ExtrusionLoop> = layer.around.iter().collect();
                self.around(&around)?;
                self.cut_skirt(layer)?;
                self.support(layer, ironing_fan, |_| true)?;
                let islands: Vec<usize> = (0..layer.islands.len()).collect();
                if regions.len() > 1
                    || together::walls_are_loose(layer, &homes)
                    || together::in_pieces(layer, &islands)
                {
                    let homes: Vec<Vec<usize>> = regions.iter().map(self::homes).collect();
                    let entries: Vec<together::Entry<'_>> = (regions.iter().zip(&homes))
                        .map(|(layer, homes)| together::Entry {
                            layer,
                            homes,
                            islands: (0..layer.islands.len()).collect(),
                            loose: None,
                        })
                        .collect();
                    self.regions_together(&entries, ironing_fan, picture)?;
                    continue;
                }
                self.part_islands(layer, &homes, &islands, None, ironing_fan, picture)?;
                continue;
            }
            // Copies labelled for cancelling are printed one after
            // another, each one's brim, support, walls and fill between
            // its start and its stop (GCode.cpp `process_layer`, the
            // loop over `instances_to_print`). The skirt, and a brim
            // several copies share, come first, belonging to none.
            let copies = self.copies().to_vec();
            let CopyShares {
                around: brims,
                support: support_of,
                islands: island_of,
                paths: loose_of,
            } = CopyShares::with_homes(layer, &homes, &copies);
            let shared: Vec<&ExtrusionLoop> = (layer.around.iter().zip(&brims))
                .filter(|(_, owner)| owner.is_none())
                .map(|(around, _)| around)
                .collect();
            self.around(&shared)?;
            self.cut_skirt(layer)?;
            let mut present = vec![false; copies.len()];
            let held = (support_of.iter().zip(layer.support))
                .filter(|(_, line)| line.role != Role::Skirt)
                .map(|(owner, _)| owner);
            for owner in brims.iter().flatten().chain(held) {
                present[*owner] = true;
            }
            // The regions laid with this one, and what of each is whose.
            let others: Vec<(Vec<usize>, CopyShares)> = (regions[1..].iter())
                .map(|region| {
                    let homes = self::homes(region);
                    let shares = CopyShares::with_homes(region, &homes, &copies);
                    (homes, shares)
                })
                .collect();
            let shares = (others.iter()).map(|(homes, own)| (homes, &own.islands, &own.paths));
            let shares: Vec<(&Vec<usize>, &Vec<usize>, &Vec<usize>)> =
                std::iter::once((&homes, &island_of, &loose_of))
                    .chain(shares)
                    .collect();
            for (homes, island_of, loose_of) in &shares {
                for owner in *island_of {
                    present[*owner] = true;
                }
                for (owner, home) in loose_of.iter().zip(*homes) {
                    if *home == island_of.len() {
                        present[*owner] = true;
                    }
                }
            }
            let tower = (self.settings.prime_tower && self.file.filaments.len() > 1)
                .then(|| self.settings.plate.tower_at.or(self.all[0].plate.tower_at))
                .flatten();
            for copy in labels::order(&copies, &present, tower, self.all[0].listed_order) {
                self.pass_visit(layer.z);
                self.stringing_copy(copy)?;
                self.begin_copy(copy)?;
                // The way to another copy goes round holes only, not along
                // the inside of the walls of both (GCode.cpp
                // `process_layer`, `m_last_obj_copy`).
                self.state.routing.outside_once |= self.state.last_copy != Some(copy);
                self.state.last_copy = Some(copy);
                let own: Vec<&ExtrusionLoop> = (layer.around.iter().zip(&brims))
                    .filter(|(_, owner)| **owner == Some(copy))
                    .map(|(around, _)| around)
                    .collect();
                self.around(&own)?;
                self.support(layer, ironing_fan, |line| support_of[line] == copy)?;
                let entries: Vec<together::Entry<'_>> = (regions.iter().zip(&shares))
                    .map(|(layer, (homes, island_of, loose_of))| together::Entry {
                        layer,
                        homes,
                        islands: (0..island_of.len())
                            .filter(|island| island_of[*island] == copy)
                            .collect(),
                        loose: Some(loose_of.iter().map(|owner| *owner == copy).collect()),
                    })
                    .collect();
                if let [alone] = &entries[..]
                    && !together::walls_are_loose(layer, &homes)
                    && !together::in_pieces(layer, &alone.islands)
                {
                    let loose = alone.loose.as_deref();
                    self.part_islands(layer, &homes, &alone.islands, loose, ironing_fan, picture)?;
                } else {
                    self.regions_together(&entries, ironing_fan, picture)?;
                }
                self.end_copy(copy)?;
            }
        }
        self.pass_lift()?;
        // Over the tower for the wait where the tower comes next.
        let over = (last_visit.filter(|_| self.evens_out))
            .and_then(|_| self.sites().over_tower())
            .map(|at| Point2::from_mm(at[0], at[1]));
        if let Some(over) = over {
            self.out.extend_from_slice(clock::ONLY_START);
            self.flush_labels()?;
            self.travel(over, false, None)?;
        }
        if self.wait_target > 0.0 {
            self.wait_block()?;
        }
        if over.is_some() {
            self.out.extend_from_slice(clock::ONLY_END);
        }
        // Two nozzles: the photo missed at the farthest point, and any
        // photo not yet taken, at the layer's end (GCode.cpp `process_layer`).
        if let Some(photos) = &self.photos
            && !parts.is_empty()
        {
            let (inline, placed) = (photos.inline(), photos.placed);
            if inline && !self.state.pictured {
                self.placed_photo(parts[0].reported().0, true)?;
            }
            if placed && !self.state.pictured {
                self.placed_photo(parts[0].reported().0, false)?;
            }
            self.state.farthest = None;
        }
        if traditional && (!towered_layer || last_visit.is_some()) && !self.state.pictured {
            self.timelapse(parts[0].reported().0)?;
        }
        // The farthest point missed (nothing laid ended within 0.5 mm of
        // it): the picture at the layer's end, as there.
        if self.state.farthest.take().is_some() && !self.state.pictured {
            self.timelapse(parts[0].reported().0)?;
        }
        if let Some(layer) = &last_visit {
            self.last_visit(layer, index)?;
        }
        self.interface_fan(None)?;
        self.fan_over_air(false)?;
        Ok(())
    }

    /// The visit of the tower that is there for the time its loops take,
    /// where it ends the layer: the next one starts from it.
    fn last_visit(&mut self, layer: &Layer<'_>, index: usize) -> Result<(), GcodeError> {
        self.out.extend_from_slice(clock::ONLY_START);
        self.flush_labels()?;
        self.interface_fan(None)?;
        self.fan_over_air(false)?;
        self.state.routing.kind = Kind::Outside;
        self.loop_rate = layer.time_tower;
        let low = layer.tower_z.filter(|tower| *tower < layer.z - 1e-6);
        for visit in layer.visits {
            self.bambu_visit(layer, visit, index, low)?;
        }
        self.state.tower_first = layer.tower_first;
        self.tower_lines(layer.tower, low, false)?;
        self.state.tower_first = false;
        self.loop_rate = None;
        self.leave_tower()?;
        self.out.extend_from_slice(clock::ONLY_END);
        self.state.routing.outside_once = true;
        Ok(())
    }

    /// What the head parks clear of.
    fn sites(&self) -> pause::Sites {
        let s = self.settings;
        pause::Sites {
            bed: s.bed,
            bed_outline: s.bed_outline.clone(),
            objects: s.plate.objects.clone(),
            // A copy's own is no taller than the copy is by then.
            tower: s.tower_footprint.filter(|_| !s.plate.own_towers),
            exclusions: s.bed_exclusions.clone(),
        }
    }

    /// The wait laid out at the layer's end, after its
    /// last line and before any picture taken there, between the markers
    /// [`pause::settle`] keeps or drops it by (GCode.cpp
    /// `min_layer_time_pause_block`, GCodeWriter.cpp `park_and_return`):
    /// the filament pulled back, the head lifted clear of the layer and
    /// taken to where it parks, the wait, and all of it undone in turn.
    /// Nothing of it counts in the layer's time, and it leaves the writer
    /// as it found it. Not laid where the head is not known to be
    /// anywhere, or no free spot is found to park at.
    fn wait_block(&mut self) -> io::Result<()> {
        let s = self.settings;
        let (Some(at), Some(head_z)) = (self.state.position, self.state.height) else {
            return Ok(());
        };
        let sites = self.sites();
        let from = [unscaled(at.x), unscaled(at.y)];
        // Over the prime tower where it may, else away from the print.
        let even = self.even.as_ref().filter(|_| self.evens_out);
        let asked = even.map(|even| even.asked);
        let asked = asked.or(self.waits.map(|waits| waits.asked));
        let cools = even.is_some() && self.tower_last;
        let over_tower = asked
            .filter(|asked| asked.wait == even::Wait::PrimeTower && !asked.by_object)
            .and_then(|_| sites.over_tower());
        // Over the tower that is there for its loops the wait may be a slow
        // way to and fro, 1 mm inside the tower's body at most, whichever
        // way it is turned: what oozes is then spread.
        let shuttle = (over_tower.zip(s.tower_body))
            .filter(|_| self.tower_last)
            .zip(even)
            .map(|((from, body), even)| pause::Shuttle {
                from,
                reach: 0.5 * body - 1.0,
                fastest: even.asked.tower_min_speed,
            })
            .filter(|way| way.reach >= 1.0)
            .filter(|way| sites.on_bed([way.from[0] + way.reach, way.from[1]]))
            .map(|way| pause::Shuttle {
                from: [
                    way.from[0] - s.extruder_offset[0],
                    way.from[1] - s.extruder_offset[1],
                ],
                ..way
            });
        // Object by object beside the copy being printed, clear of those that
        // stand there already.
        let park = match (asked.filter(|asked| asked.by_object)).and(self.current_run) {
            Some(run) => {
                let runs = &s.plate.by_object;
                let towers = (runs.iter().enumerate())
                    .filter(|(at, _)| *at != run)
                    .filter_map(|(_, run)| run.tower.as_ref()?.ground())
                    .collect::<Vec<_>>();
                sites.beside(runs[run].copy, &towers, s.head_clearance, from)
            }
            None if asked.is_some_and(|asked| asked.by_object) => {
                sites.beside(0, &[], s.head_clearance, from)
            }
            None => over_tower.or_else(|| sites.park_point(from)),
        };
        let Some(park) = park else {
            return Ok(());
        };
        // Pulled back further there, and given back there before the way
        // back (GCodeWriter.cpp `park_and_return`, `extra_retract`).
        let further = (asked.map(|asked| asked.wait_retract))
            .filter(|length| *length > 1e-4 && s.firmware_retraction.is_none());
        let nominal = self.state.z;
        let clearance = s.z_hop.max(1.0);
        let mut park_z = head_z.max(nominal + clearance);
        if s.printable_height > 0.0 {
            park_z = park_z.min(head_z.max(s.printable_height));
        }
        // The copy's stop goes before the pause, so a printer skipping
        // the copy still makes it; it stays whether the pause is kept or
        // not.
        self.flush_labels()?;
        let [x, y] = [
            park[0] - s.extruder_offset[0],
            park[1] - s.extruder_offset[1],
        ];
        let feed = |speed: f64| (speed * 60.0).round();
        let mut there = String::new();
        let mut unretract = String::new();
        let length = self.retraction_length();
        if !self.state.retracted && length > 1e-4 {
            let back_speed = if s.deretraction_speed > 0.0 {
                s.deretraction_speed
            } else {
                s.retraction_speed
            };
            (there, unretract) = match s.firmware_retraction {
                Some([retract, unretract]) => (format!("{retract}\n"), format!("{unretract}\n")),
                None => (
                    format!("G1 E-{length:.5} F{:.0}\n", feed(s.retraction_speed)),
                    format!("G1 E{length:.5} F{:.0}\n", feed(back_speed)),
                ),
            };
        }
        let lift = park_z > head_z + 1e-4;
        if lift {
            there.push_str(&format!(
                "G1 Z{park_z:.3} F{:.0}\n",
                feed(self.climb_speed())
            ));
        }
        there.push_str(&format!(
            "G1 X{x:.3} Y{y:.3} F{:.0}\n",
            feed(self.travel_speed())
        ));
        let mut back = String::new();
        if let Some(length) = further {
            let back_speed = if s.deretraction_speed > 0.0 {
                s.deretraction_speed
            } else {
                s.retraction_speed
            };
            there.push_str(&format!(
                "G1 E-{length:.5} F{:.0}\n",
                feed(s.retraction_speed)
            ));
            back.push_str(&format!("G1 E{length:.5} F{:.0}\n", feed(back_speed)));
        }
        back.push_str(&format!(
            "G1 X{:.3} Y{:.3} F{:.0}\n",
            self.gcode_x(at),
            self.gcode_y(at),
            feed(self.travel_speed())
        ));
        if lift {
            back.push_str(&format!(
                "G1 Z{head_z:.3} F{:.0}\n",
                feed(self.climb_speed())
            ));
        }
        back.push_str(&unretract);
        self.out.extend_from_slice(pause::START);
        writeln!(
            self.out,
            "{:.3} {:.0}",
            pause::target_as_read(self.wait_target),
            self.state.feedrate.abs()
        )?;
        self.out.extend_from_slice(there.as_bytes());
        self.out.extend_from_slice(pause::DWELL);
        if let Some(shuttle) = shuttle {
            self.out.extend_from_slice(shuttle.said().as_bytes());
        }
        // The nozzle cools in the wait only where the tower's loops come
        // between it and the part (GCode.cpp `consistent_layer_time_dip`).
        if let Some(dip) = s.wait_dip.filter(|_| cools) {
            let tool = self.state.tool;
            let heat = |to, why: &str| {
                self.heat(to, tool, false, &format!(" ; consistent layer time {why}"))
            };
            let dip = pause::Dip {
                lead: dip.lead as f32,
                least: dip.least as f32,
                down: heat(dip.low, "dip"),
                up: heat(dip.print, "reheat"),
            };
            self.out.extend_from_slice(dip.said().as_bytes());
        }
        self.out.push(b'\n');
        self.out.extend_from_slice(back.as_bytes());
        self.out.extend_from_slice(pause::END);
        Ok(())
    }

    /// What a bed-slinger's layer change G-code is told of the mass on
    /// its bed (GCode.cpp `process_layer`, Bambu Studio's; the A2L's sets
    /// `M201 N1 Y[curr_y_acceleration_limit]`): the grams extruded so far
    /// (`curr_accumulated_mass`), what the last layer added
    /// (`curr_layer_mass`) and the Y acceleration that mass allows
    /// ([`bambu_vars::y_acceleration_limit`]). The reference counts the
    /// whole print's prime tower filament in from the first layer on
    /// (`update_print_stats_and_format_filament_stats` with the finished
    /// tower's figures); not copied: here what is extruded so far counts,
    /// tower included as it is printed.
    fn mass_so_far(&mut self) {
        let printed: f64 = (self.state.used.iter().zip(self.all))
            .map(|((_, mm3), filament)| mm3 * filament.filament_density.unwrap_or(0.0) * 0.001)
            .filter(|grams| *grams > 0.0)
            .fold(0.0, |sum, grams| sum + grams);
        let number = |name: &str| {
            self.variables
                .value(name)
                .and_then(|value| value.to_string().trim().parse::<f64>().ok())
                .unwrap_or(0.0)
        };
        let before = number("curr_accumulated_mass");
        let limit_y = (self
            .variables
            .list("machine_max_acceleration_y")
            .unwrap_or(&[]))
        .iter()
        .filter_map(|value| value.to_string().trim().parse::<f64>().ok())
        .fold(1e10, f64::min);
        let limit = bambu_vars::y_acceleration_limit(
            number("machine_max_force_Y"),
            number("machine_bed_mass_Y"),
            printed,
            limit_y,
        );
        let layer = printed - before;
        let v = &mut self.variables;
        v.set("curr_y_acceleration_limit", Value::Float(limit));
        v.set("curr_accumulated_mass", Value::Float(printed));
        v.set(
            "curr_layer_mass",
            Value::Float(if layer <= 1e-4 { 0.0 } else { layer }),
        );
    }

    /// The printer's timelapse G-code (GCode.cpp `process_layer`,
    /// `generate_timelapse_gcode`): the filament pulled back first where
    /// the reference does, and the nozzle put back to the height it had
    /// when the template leaves it elsewhere. The template moves the head,
    /// so where it is after is not known.
    fn timelapse(&mut self, z: f64) -> Result<(), GcodeError> {
        let s = self.settings;
        let Some((template, place)) = &s.time_lapse else {
            return Ok(());
        };
        self.state.pictured = true;
        let bambu = match place {
            Timelapse::TwoNozzles => return Ok(()),
            Timelapse::LayerStart { bambu } => *bambu,
            Timelapse::Traditional => true,
        };
        let at_layer_start = *place == Timelapse::Traditional && self.smooth_on_tower();
        if bambu
            && !at_layer_start
            && (*place == Timelapse::Traditional || s.retract_when_changing_layer)
        {
            self.retract(false)?;
        }
        // The copy just done is not part of the picture's moves.
        self.flush_labels()?;
        self.variables.set("layer_z", Value::Float(z));
        let text = self.plain_photo(template, z, false)?;
        self.after_timelapse(&text, z + self.z_offset, bambu)?;
        // Where the head is after a template that moves it is not known.
        if bambu && timelapse::moves_the_head(&text) {
            self.state.last_place = self.place();
            self.state.position = None;
        }
        Ok(())
    }

    /// A bed-slinger's timelapse taken by a smooth timelapse's tower
    /// (`timelapse_type` smooth, a prime tower on the plate): the picture
    /// goes at the layer's start instead of in the middle of the layer
    /// (GCode.cpp `process_layer`, `WipeTowerIntegration::
    /// enable_timelapse_print`).
    fn smooth_on_tower(&self) -> bool {
        matches!(&self.settings.time_lapse, Some((_, Timelapse::Traditional)))
            && self.settings.tower_footprint.is_some()
            && self.on_smooth()
    }

    /// Whether the profile asks for a smooth timelapse.
    fn on_smooth(&self) -> bool {
        self.variables
            .value("timelapse_type")
            .is_some_and(|kind| matches!(kind.to_string().trim(), "1" | "smooth"))
    }

    /// Whether the printer takes its timelapse picture where each layer
    /// reaches farthest from the camera (`farthest_point_timelapse`,
    /// Bambu Studio 2.8; GCode.cpp `process_layer`): a Bambu Lab printer
    /// that is not a bed-slinger, in the traditional timelapse
    /// (`timelapse_type` 0).
    fn farthest_timelapse(&self) -> bool {
        let on = |name: &str| {
            self.variables
                .value(name)
                .is_some_and(|value| matches!(value.to_string().trim(), "1" | "true"))
        };
        let traditional = self
            .variables
            .value("timelapse_type")
            .is_none_or(|kind| matches!(kind.to_string().trim(), "0" | "traditional"));
        matches!(
            &self.settings.time_lapse,
            Some((_, Timelapse::LayerStart { bambu: true }))
        ) && on("farthest_point_timelapse")
            && traditional
    }

    /// The timelapse picture taken in passing, where the nozzle has just
    /// reached the layer's farthest point (GCode.cpp
    /// `check_and_insert_inline_timelapse`, `generate_timelapse_gcode`
    /// with the spot not picked): nothing pulled back, the template told
    /// `timelapse_inline_photo`, the head left where it is.
    fn inline_timelapse(&mut self) -> Result<(), GcodeError> {
        let s = self.settings;
        let Some((template, _)) = &s.time_lapse else {
            return Ok(());
        };
        self.state.farthest = None;
        self.state.pictured = true;
        let z = self.state.z;
        self.variables
            .set("layer_z", Value::Float(z - self.z_offset));
        self.variables
            .set("timelapse_inline_photo", Value::Bool(true));
        let text = self.plain_photo(template, z - self.z_offset, true);
        self.variables
            .set("timelapse_inline_photo", Value::Bool(false));
        self.after_timelapse(&text?, z, true)
    }

    /// A timelapse photo on two nozzles (GCode.cpp
    /// `generate_timelapse_gcode`, Bambu Studio's): the template told
    /// which nozzle takes the photo, which is active (`filament`'s, else
    /// the one in use) and, unless the photo is taken in passing
    /// (`inline`), the safe spot the picker finds for it; the nozzle put
    /// back to its height where the template leaves it elsewhere. A
    /// parked photo moves the head (the firmware does, `M9711`), so where
    /// it is after is not known.
    fn nozzle_photo(
        &mut self,
        z: f64,
        filament: Option<usize>,
        inline: bool,
    ) -> Result<(), GcodeError> {
        let s = self.settings;
        let (Some((template, _)), Some(mut photos)) = (&s.time_lapse, self.photos.take()) else {
            return Ok(());
        };
        self.state.pictured = true;
        self.state.farthest = None;
        let filament = filament.unwrap_or(self.state.tool);
        let values = self.photo_values(&mut photos, z, filament, inline);
        self.photos = Some(photos);
        let text = self.photo_template(template, filament, values?)?;
        // Reckoned from where the head is, before that is forgotten.
        self.after_timelapse(&text, z + self.z_offset, true)?;
        if !inline && timelapse::moves_the_head(&text) {
            self.state.last_place = self.place();
            self.state.position = None;
        }
        Ok(())
    }

    /// What the timelapse's template alone is told of a photo (GCode.cpp
    /// `timelapse_gcode_config`): which nozzle takes it and which is
    /// active, the safe spot unless it is taken in passing, and whether the
    /// way to X 0 is clear.
    fn photo_values(
        &self,
        photos: &mut timelapse::Photos,
        z: f64,
        filament: usize,
        inline: bool,
    ) -> Result<Vec<(&'static str, Value)>, GcodeError> {
        let run = self.current_run;
        let photo = photos.photo_extruder(run);
        let active = photos.map.extruder(filament);
        let at = (self.state.position)
            .or_else(|| self.state.left_at.map(|[x, y]| Point2::from_mm(x, y)))
            .unwrap_or_default();
        let printed = run.filter(|_| photos.run_objects.len() > 1).map(|run| {
            let mut printed: Vec<usize> = Vec::new();
            for object in &photos.run_objects[..=run.min(photos.run_objects.len() - 1)] {
                if printed.last() != Some(object) {
                    printed.push(*object);
                }
            }
            printed
        });
        let ask = timelapse::Ask {
            at,
            z,
            photo,
            active,
            printed,
            // With a farthest-point timelapse, the layer's farthest
            // point, (0, 0) where it has none, as there.
            farthest: photos.farthest.then(|| photos.far.unwrap_or_default()),
        };
        let spot = if inline {
            [0, 0]
        } else {
            photos.picker.pick(&ask).map_err(spot_error)?
        };
        let clear = photos.picker.clear_to_x0(&ask).map_err(spot_error)?;
        Ok(vec![
            ("layer_z", Value::Float(z)),
            (
                "most_used_physical_extruder_id",
                Value::Int(photos.physical(photo) as i64),
            ),
            (
                "curr_physical_extruder_id",
                Value::Int(photos.physical(active) as i64),
            ),
            ("timelapse_pos_x", Value::Int(spot[0])),
            ("timelapse_pos_y", Value::Int(spot[1])),
            ("has_timelapse_safe_pos", Value::Bool(spot != [0, 0])),
            ("timelapse_inline_photo", Value::Bool(inline)),
            (
                "farthest_point_timelapse_enabled",
                Value::Bool(photos.farthest),
            ),
            ("clear_to_x0", Value::Bool(clear)),
        ])
    }

    /// The timelapse's template with `values`, which are given to it alone,
    /// as the reference hands it a config of its own, and the active
    /// filament's lists.
    fn photo_template(
        &mut self,
        template: &str,
        filament: usize,
        values: Vec<(&'static str, Value)>,
    ) -> Result<String, GcodeError> {
        let kept: Vec<(&str, Option<Value>)> = (values.iter())
            .map(|(name, _)| (*name, self.variables.value(name)))
            .collect();
        for (name, value) in values {
            self.variables.set(name, value);
        }
        self.variables.set_extruder(Some(filament as i64));
        let text = self.custom("time_lapse_gcode", template);
        self.variables.set_extruder(None);
        for (name, value) in kept {
            match value {
                Some(value) => self.variables.set(name, value),
                None => self.variables.remove(name),
            }
        }
        text
    }

    /// The timelapse's template on a printer without two nozzles of its
    /// own: with the picker's answers where it asks for them.
    fn plain_photo(&mut self, template: &str, z: f64, inline: bool) -> Result<String, GcodeError> {
        let Some(mut spots) = self.spots.take() else {
            return self.custom("time_lapse_gcode", template);
        };
        let filament = self.state.tool;
        let values = self.photo_values(&mut spots, z, filament, inline);
        self.spots = Some(spots);
        self.photo_template(template, filament, values?)
    }

    /// Marks the layer's photo on two nozzles as taken in passing or
    /// inside a change (`inserted_this_layer`).
    fn inserted_photo(&mut self) {
        if let Some(photos) = self.photos.as_mut() {
            photos.inserted = true;
        }
    }

    /// The photo on two nozzles placed before a change, or at the layer's
    /// end: the filament pulled back and the head lifted
    /// (`retract(..., NormalLift)`, always there, or as at a layer change
    /// with `layer_change`), the copy done left first.
    fn placed_photo(&mut self, z: f64, layer_change: bool) -> Result<(), GcodeError> {
        if !layer_change || self.settings.retract_when_changing_layer {
            self.retract(false)?;
        }
        self.flush_labels()?;
        self.nozzle_photo(z, None, false)
    }

    /// The height the head is at, as far as it is known: the writer's own,
    /// or after a change of tool the one that left it at. Never the
    /// layer's for want of one: a head taken to be down on the layer when it
    /// is not is brought down there and dragged across the plate.
    fn head_height(&self) -> Option<f64> {
        self.state.height.or(self.state.changed_at)
    }

    /// What follows the timelapse G-code: its time, and the nozzle put
    /// back at its height where the template leaves it elsewhere.
    fn after_timelapse(&mut self, text: &str, z: f64, bambu: bool) -> Result<(), GcodeError> {
        // Its moves count towards the layer's time for cooling, as the
        // reference's cooling counts every move of the layer after its
        // first line (CoolingBuffer.cpp `parse`).
        let [x, y, _] = self.starts_at(&self.state);
        let from = [x, y];
        // Inside a change the head is where the change's template left it,
        // over the layer, and it is put back there, not down on the layer
        // (GCode.cpp `append_tcr`, which reads that height into the writer
        // ahead of `case_b_timelapse`).
        let before = self.head_height().unwrap_or(z);
        let moves = template_seconds(text, from, before, self.state.feedrate);
        self.spend(moves.seconds);
        if !bambu {
            return Ok(());
        }
        // The head is wherever the template left it, which the next
        // travel's time is reckoned from.
        self.state.left_at = Some(moves.end);
        let last_z = text.lines().rev().find_map(|line| {
            let code = line.split(';').next()?.trim();
            let mut words = code.split_whitespace();
            matches!(words.next()?, "G0" | "G1" | "G2" | "G3")
                .then(|| words.find_map(|word| word.strip_prefix('Z')?.parse::<f64>().ok()))
                .flatten()
        });
        if let Some(last_z) = last_z {
            if (last_z - before).abs() > 1e-4 {
                writeln!(self.out, "G1 Z{before:.3}")?;
                // At the feed rate the template left in force.
                if moves.feedrate > 0.0 {
                    self.spend((last_z - before).abs() / (moves.feedrate / 60.0));
                }
                self.state.height = Some(before);
            } else {
                self.state.height = Some(last_z);
            }
        }
        Ok(())
    }

    /// Marks where a change of filament sets the fans back. Whatever had
    /// a fan speed of its own is over with the filament that asked for it:
    /// the new one asks again (CoolingBuffer.cpp, at the tool command).
    fn resume_fans(&mut self) {
        self.out.extend_from_slice(RESUME_FAN_MARK);
        self.out.push(b'\n');
        self.state.over_air = None;
        self.state.interface_fan = None;
    }

    /// Asks for the overhang fan, or for the layer's own again. What
    /// speeds those are is only known once the layer has been timed, so
    /// a marker is written for [`fans::settle`] to fill in.
    fn fan_over_air(&mut self, wanted: bool) -> io::Result<()> {
        let wanted = wanted.then_some(self.state.inside);
        if wanted != self.state.over_air {
            self.state.over_air = wanted;
            self.out.extend_from_slice(match wanted {
                Some(false) => FAN_OVER_AIR,
                Some(true) => FAN_OVER_FILL,
                None => FAN_AS_LAYER,
            });
        }
        Ok(())
    }

    /// Islands nearest first, each finished before the next is begun: its
    /// walls and the fill that lies in it, in the configured order, and
    /// last its ironing, over all of that (GCode.cpp `process_layer`).
    /// Fill in no island comes last. `ironing_fan` is the fan's speed
    /// while ironing, when ironing has one of its own on this layer.
    /// Skirt and brim loops, nearest first (`layer.around`).
    fn around(&mut self, loops: &[&ExtrusionLoop]) -> io::Result<()> {
        // So are the moves to and between skirt and brim (GCode.cpp
        // `use_external_mp` round each). From the first layer's
        // skirt, and from a brim, the move to whatever is printed
        // next goes straight (`disable_once`).
        let mut before = None;
        // How far out the skirt's loop before was.
        let mut skirt: Option<usize> = None;
        for around in loops {
            let points = &around.polygon.points;
            if points.len() < 3 {
                continue;
            }
            self.state.routing.kind = Kind::Outside;
            if before == Some(Role::Skirt) && around.role != Role::Skirt {
                self.state.routing.straight_once |= self.state.first_layer;
            }
            before = Some(around.role);
            // Skirt and brim start wherever is nearest, but for the first
            // loop of a skirt on the first layer, which has been turned to
            // start where `skirt_start_angle` says (GCode.cpp
            // `generate_skirt`).
            let begins = around.role == Role::Skirt
                && self.state.first_layer
                && skirt.is_none_or(|depth| around.depth >= depth);
            skirt = (around.role == Role::Skirt).then_some(around.depth);
            let (edge, start) = match self.state.position {
                Some(at) if !begins => seam::project(points, at),
                _ => (0, points[0]),
            };
            self.state.brim_flow = (self.all.first())
                .filter(|_| around.role == Role::Brim)
                .and_then(|first| first.plate.brim_flow_of(around));
            let mut path = seam::open_at(points, edge, start);
            seam::clip_end(&mut path, self.settings.seam_gap);
            let tool = self.settings;
            if let Some(own) = self.round(around) {
                self.settings = own;
            }
            let laid = self.path(&path, around.role, &around.flow, false, true);
            self.settings = tool;
            laid?;
        }
        self.state.brim_flow = None;
        self.state.routing.straight_once |= match before {
            Some(Role::Skirt) => self.state.first_layer,
            Some(_) => true,
            None => false,
        };
        Ok(())
    }

    /// What is left of a skirt cut to the reach of the nozzle that lays it:
    /// open lines among the layer's supports, laid as the skirt's loops are
    /// and in their order, those of an object with its own values
    /// (GCode.cpp `generate_skirt`, `skirt_cut`).
    fn cut_skirt(&mut self, layer: &Layer<'_>) -> io::Result<()> {
        let mut laid = false;
        for line in (layer.support.iter()).filter(|line| line.role == Role::Skirt) {
            self.state.routing.kind = Kind::Outside;
            let plate = self.all.first().map(|first| &first.plate);
            let own = self.round_of(|| Some((plate?.brim_at(line)?, true)));
            let tool = self.settings;
            self.settings = own.unwrap_or(tool);
            let done = self.path(&line.points, line.role, &line.flow, false, false);
            self.settings = tool;
            done?;
            laid = true;
        }
        self.state.routing.straight_once |= laid && self.state.first_layer;
        Ok(())
    }

    /// The settings the brim or the skirt of an object with values of its
    /// own is laid with.
    fn round(&self, around: &ExtrusionLoop) -> Option<&'a PrintSettings> {
        let plate = &self.all.first()?.plate;
        self.round_of(|| match around.role {
            Role::Skirt => labels::brim_owner(&plate.labels, around).map(|copy| (copy, true)),
            _ => plate.brim_of(around).map(|copy| (copy, false)),
        })
    }

    /// The same for the copy `whose` finds, and whether it is asked for a
    /// skirt.
    fn round_of(&self, whose: impl FnOnce() -> Option<(usize, bool)>) -> Option<&'a PrintSettings> {
        let ours = |own: &ObjectRound| own.filament == self.state.tool;
        let regions = self.regions;
        if !(regions.iter()).any(|own| own.object_round.as_ref().is_some_and(ours)) {
            return None;
        }
        let (copy, skirt) = whose()?;
        regions.iter().find(|own| {
            (own.object_round.as_ref()).is_some_and(|own| {
                ours(own) && own.copies.contains(&copy) && (own.skirts || !skirt)
            })
        })
    }

    /// The support lines of a layer that `chosen` picks. Supports stand outside the part, and their moves
    /// are routed by its outline wherever they go (the reference's
    /// `is_support_layer`). An object's own support speeds are its
    /// supports' (GCode.cpp `extrude_support` reads `support_speed` and
    /// the rest from the object's config).
    fn support(
        &mut self,
        layer: &Layer<'_>,
        ironing_fan: Option<u8>,
        chosen: impl Fn(usize) -> bool,
    ) -> io::Result<()> {
        // A stretch of brim, laid with them, is its object's own way too.
        type Way<'w> = (Option<&'w PrintSettings>, Option<f64>);
        let mut by: Vec<(Way<'_>, Vec<&ExtrusionPath>)> = Vec::new();
        for (at, line) in layer
            .support
            .iter()
            .enumerate()
            .filter(|(at, line)| line.role != Role::Skirt && chosen(*at))
        {
            let brim_flow = (self.all.first())
                .filter(|_| line.role == Role::Brim)
                .and_then(|first| first.plate.brim_flow_at(line));
            let own = match line.role {
                Role::Brim => {
                    let plate = self.all.first().map(|first| &first.plate);
                    self.round_of(|| Some((plate?.brim_at(line)?, false)))
                }
                _ => (layer.support_own.get(at).copied().flatten())
                    .and_then(|at| self.regions.get(at)),
            };
            let own = (own, brim_flow);
            let alike = |theirs: &Way<'_>| {
                theirs.1 == own.1
                    && match (theirs.0, own.0) {
                        (Some(a), Some(b)) => std::ptr::eq(a, b),
                        (a, b) => a.is_none() && b.is_none(),
                    }
            };
            match by.iter_mut().find(|(theirs, _)| alike(theirs)) {
                Some((_, lines)) => lines.push(line),
                None => by.push((own, vec![line])),
            }
        }
        self.state.routing.kind = Kind::Support;
        let tool = self.settings;
        for ((own, brim_flow), lines) in by {
            if let Some(own) = own {
                self.settings = own;
            }
            // Ironing comes last of all (GCode.cpp `process_layer`, the
            // second `extrude_support`).
            let (ironing, rest): (Vec<_>, Vec<_>) =
                (lines.into_iter()).partition(|line| line.role == Role::SupportIroning);
            self.state.brim_flow = brim_flow;
            let laid = self
                .lines(&rest, layer.support_islands)
                .and_then(|()| self.ironing(&ironing, layer.support_islands, ironing_fan));
            self.state.brim_flow = None;
            self.settings = tool;
            laid?;
        }
        self.state.routing.kind = Kind::Part;
        Ok(())
    }

    /// Support interfaces have a fan speed of their own once the fan is
    /// on at all, where the filament gives one (GCode.cpp
    /// `apply_role_based_fan_speed`, CoolingBuffer.cpp
    /// `supp_interface_fan_control`): turned on as a line of `role` is
    /// laid, and off again as anything else is, or with `None`, told by
    /// the markers ironing's is ([`fans::settle`]).
    fn interface_fan(&mut self, role: Option<Role>) -> io::Result<()> {
        let s = self.settings;
        let wanted = (s.support_interface_fan_speed)
            .filter(|_| {
                role == Some(Role::SupportInterface) && self.fan_by_role(s, self.state.layer)
            })
            .map(cooling::pwm);
        if wanted == self.state.interface_fan {
            return Ok(());
        }
        // What is laid over air is behind: its fan gives way first.
        self.fan_over_air(false)?;
        if let Some(speed) = self.state.interface_fan.take() {
            self.out.extend_from_slice(FAN_IRONING);
            writeln!(self.out, "OFF {speed}")?;
        }
        if let Some(speed) = wanted {
            self.out.extend_from_slice(FAN_IRONING);
            writeln!(self.out, "ON {speed}")?;
        }
        self.state.interface_fan = wanted;
        Ok(())
    }

    /// Takes in the inner walls of a part of a layer, which walls over air
    /// go by.
    fn region_walls(&mut self, layer: &Layer<'_>) {
        self.inner_walls.clear();
        for wall in layer.loops {
            if wall.role == Role::Perimeter
                && !(self.inner_walls.iter()).any(|had| had.height == wall.flow.height)
            {
                self.inner_walls.push(wall.flow);
            }
        }
    }

    /// The islands `chosen` of a part, and of the fill with no island
    /// of its own that `loose` picks (all of it for none), in the
    /// settings of the part's region where it has its own.
    fn part_islands(
        &mut self,
        layer: &Layer<'_>,
        homes: &[usize],
        chosen: &[usize],
        loose: Option<&[bool]>,
        ironing_fan: Option<u8>,
        picture: bool,
    ) -> Result<(), GcodeError> {
        // A region with settings of its own lays its walls and fill by
        // them: its speeds, accelerations and flow, as the reference
        // reads them from the region (GCode.cpp `extrude_entity`
        // takes the region's config for each extrusion). The tool's
        // own come back after.
        let own = self.settings;
        if let Some(region) = layer.region.and_then(|at| self.regions.get(at)) {
            self.settings = region;
        }
        let laid = self.islands(layer, homes, chosen, loose, ironing_fan, picture);
        self.settings = own;
        laid
    }

    /// The islands `chosen`, nearest first from the nozzle.
    /// Not as the reference, on purpose: it takes an object's islands in
    /// the order of the layer's `lslices` ("FIXME order islands?"), a
    /// chain of their outlines' first points that does not start from the
    /// nozzle (Layer.cpp `make_slices`), so on the U1's stringing grid it
    /// prints the back pillar of each column first wherever the nozzle
    /// is, 113.4 m of travel against 93.3 m here, retractions the same.
    fn islands(
        &mut self,
        layer: &Layer<'_>,
        homes: &[usize],
        chosen: &[usize],
        loose: Option<&[bool]>,
        ironing_fan: Option<u8>,
        picture: bool,
    ) -> Result<(), GcodeError> {
        let fill = |island: usize| -> Vec<&ExtrusionPath> {
            (layer.paths.iter().enumerate())
                .zip(homes)
                .filter(|((at, _), home)| {
                    **home == island
                        && (island < layer.islands.len() || loose.is_none_or(|loose| loose[*at]))
                })
                .map(|((_, path), _)| path)
                .collect()
        };
        let mut remaining: Vec<usize> = chosen.to_vec();
        while !remaining.is_empty() {
            let nearest = self.nearest(remaining.iter().map(|&island| {
                layer.loops[layer.islands[island].clone()]
                    .iter()
                    .flat_map(|wall| &wall.polygon.points)
                    .copied()
            }));
            let island = remaining.remove(nearest);
            // Walls laid over fill that hangs over air come ahead of the
            // island's loops (`PerimeterGenerator::apply_extra_perimeters`
            // puts them first among its walls).
            // The walls of thin parts that are not loops follow the
            // loops, but for those down the middle of a part, which go
            // among them where the inner walls go first. Gap fill stays with the fill, as in the reference
            // (Fill.cpp, where `thin_fills` join the fills).
            let (mut over_air, mut with_walls, mut rest) = (Vec::new(), Vec::new(), Vec::new());
            let mut ironing = Vec::new();
            for path in fill(island) {
                match path.role {
                    Role::OverhangPerimeter => over_air.push(path),
                    // The walls of a curved top's layers stay among their
                    // fill, each on the layer under it.
                    Role::ExternalPerimeter | Role::Perimeter if !self.is_curved(path) => {
                        with_walls.push(path);
                    }
                    Role::Ironing => ironing.push(path),
                    _ => rest.push(path),
                }
            }
            // Loops wholly over air, with `unsupported_wall_last`.
            let held = self.held(&layer.loops[layer.islands[island].clone()], &with_walls);
            // First the waves of a bridge, which the walls round them hold
            // on to.
            let (waves, rest): (Vec<_>, Vec<_>) = rest.into_iter().partition(|path| path.waves());
            self.lines(&waves, layer.shelter)?;
            // A bed-slinger's timelapse picture, once the first island
            // with fill has its walls (GCode.cpp `process_layer`).
            let pictured = picture && !self.state.pictured && !rest.is_empty();
            if self.fill_first() {
                if pictured {
                    self.pass_picture(layer)?;
                }
                self.lines(&rest, layer.shelter)?;
            }
            self.lines(&over_air, layer.shelter)?;
            self.walls(
                layer,
                &layer.islands[island],
                held.as_ref(),
                false,
                &mut with_walls,
            )?;
            self.lines(&with_walls, layer.shelter)?;
            if !self.fill_first() {
                if pictured {
                    self.pass_picture(layer)?;
                }
                self.lines(&rest, layer.shelter)?;
                // Then the loops left hanging in mid air, now that the
                // fill can anchor them (GCode.cpp `process_layer`, the
                // second `extrude_perimeters`). With the fill laid first
                // nothing is held back: the fill is down already.
                if let Some(held) = held.as_ref().filter(|held| held.any_after_fill()) {
                    self.walls(
                        layer,
                        &layer.islands[island],
                        Some(held),
                        true,
                        &mut Vec::new(),
                    )?;
                }
            }
            self.ironing(&ironing, layer.shelter, ironing_fan)?;
        }
        let (ironing, rest): (Vec<&ExtrusionPath>, Vec<&ExtrusionPath>) = fill(layer.islands.len())
            .into_iter()
            .partition(|path| path.role == Role::Ironing);
        self.lines(&rest, layer.shelter)?;
        Ok(self.ironing(&ironing, layer.shelter, ironing_fan)?)
    }

    /// An island's ironing, once its walls and fill are down (GCode.cpp
    /// `process_layer`, "ironing": `extrude_infill` again, for the
    /// ironing alone). The areas ironed are chained as fill is, and the
    /// lines of each keep the order they were made in. With a fan speed
    /// of its own (`ironing_fan_speed`) the fan is set to it for as long
    /// as the ironing lasts (GCode.cpp `apply_role_based_fan_speed`,
    /// CoolingBuffer.cpp). The reference changes the fan as the first
    /// ironing line begins and back as the next line of another kind
    /// does; here it is changed before the move to the ironing and back
    /// straight after it.
    fn ironing(
        &mut self,
        paths: &[&ExtrusionPath],
        shelter: &[ExPolygon],
        fan: Option<u8>,
    ) -> io::Result<()> {
        if paths.is_empty() {
            return Ok(());
        }
        let Some(fan) = fan else {
            return self.lines(paths, shelter);
        };
        // What is laid over air is behind: its fan gives way first.
        self.interface_fan(None)?;
        self.fan_over_air(false)?;
        self.out.extend_from_slice(FAN_IRONING);
        writeln!(self.out, "ON {fan}")?;
        self.lines(paths, shelter)?;
        self.out.extend_from_slice(FAN_IRONING);
        writeln!(self.out, "OFF {fan}")
    }

    /// Which of an island's loops are over air and which of those wait
    /// for its fill, where `unsupported_wall_last` asks and overhangs are
    /// told apart on this layer; none otherwise, or where no loop is over
    /// air. `thin` are the island's walls that are no loops.
    fn held(&self, own: &[ExtrusionLoop], thin: &[&ExtrusionPath]) -> Option<unsupported::Held> {
        if !self.settings.unsupported_wall_last {
            return None;
        }
        let (below, by) = self.clear_of()?;
        let over_air: Vec<bool> = (own.iter())
            .map(|wall| unsupported::over_air(below, by, wall))
            .collect();
        if !over_air.contains(&true) {
            return None;
        }
        Some(unsupported::held(
            own,
            over_air,
            thin,
            unsupported::reach(own),
        ))
    }

    /// Whether the fill of the part's islands goes before their walls: with
    /// `is_infill_first`, but on the bed only with `first_layer_infill_first`
    /// too, since walls laid first stick better (GCode.cpp
    /// `extrude_perimeters`).
    fn fill_first(&self) -> bool {
        let s = self.settings;
        s.infill_first && (!self.state.first_layer || s.first_layer_infill_first)
    }

    /// The order walls go down in that begin at `at`: from a brim outside alone
    /// they go on inward (PerimeterGenerator.cpp `outer_walls_first_for_brim`).
    fn wall_order_at(&self, at: Option<&Point2>) -> WallOrder {
        // The plate's, which a region's own settings do not hold.
        let plate = self.all.first().map(|print| &print.plate);
        let from_brim = self.state.first_layer
            && (at.zip(plate)).is_some_and(|(at, plate)| plate.outer_first_at(*at));
        match from_brim {
            true => WallOrder::OuterInner,
            false => self.settings.wall_order,
        }
    }

    /// The walls of an island that a picture has cut into `lines`, those that
    /// go before and those that go after the `loops` further in, in the order
    /// the walls are asked for. None where the outer wall is a loop. (GCode.cpp
    /// `process_layer`: "dispatched in the ORIGINAL order of the island's
    /// perimeters, so a layer printed inner-to-outer still is"; the reference
    /// then takes the nearest first after all, `extrude_perimeters`.)
    fn cut_walls<'l>(
        &self,
        loops: &[ExtrusionLoop],
        lines: &[&'l ExtrusionPath],
    ) -> Option<[Vec<&'l ExtrusionPath>; 2]> {
        let (outer, inner): (Vec<_>, Vec<_>) =
            (lines.iter().copied()).partition(|line| line.role == Role::ExternalPerimeter);
        if outer.is_empty() || loops.iter().any(|wall| wall.depth == 0) {
            return None;
        }
        let begins = outer.first().and_then(|line| line.points.first());
        let outward = [&inner[..], &outer[..]].concat();
        let inward = [&outer[..], &inner[..]].concat();
        Some(match self.wall_order_at(begins) {
            WallOrder::OuterInner => [inward, Vec::new()],
            WallOrder::InnerOuterInner if !self.state.first_layer => [Vec::new(), inward],
            WallOrder::InnerOuter | WallOrder::InnerOuterInner => [Vec::new(), outward],
        })
    }

    /// One island's walls in the configured order. With `held`, the loops
    /// over air go after the rest, innermost first, and those that wait
    /// for the fill are left out, or with `after_fill` are all that is laid.
    ///
    /// With the inner walls first, the inner ones of `lines` go before the
    /// loops they lie against, so that no line is pressed in between walls
    /// that are down (Arachne's `getRegionOrder`), and are taken out of
    /// `lines`. The reference goes on from there to whatever is nearest and
    /// may be laid; here the loops keep their order.
    fn walls(
        &mut self,
        layer: &Layer<'_>,
        island: &Range<usize>,
        held: Option<&unsupported::Held>,
        after_fill: bool,
        lines: &mut Vec<&ExtrusionPath>,
    ) -> io::Result<()> {
        let s = self.settings;
        let own = &layer.loops[island.clone()];
        // Where each loop is begun, for the order of those side by side.
        let first = |wall: &ExtrusionLoop| {
            (wall.polygon.points.first().copied()).unwrap_or(Point2 { x: 0, y: 0 })
        };
        let begun: Vec<Point2> = if own.len() > 2 {
            (own.iter())
                .map(|wall| {
                    let nozzle = self.state.position;
                    let staggered = s.staggered_inner_seams;
                    (self
                        .seams
                        .place(self.state.layer, wall, wall.is_hole, nozzle, staggered))
                    .map_or(first(wall), |placed| placed.start)
                })
                .collect()
        } else {
            own.iter().map(first).collect()
        };
        // Among raised walls there is no inner, outer, inner: the flat ones
        // go first (PerimeterGenerator.cpp, "keep the offset_layers sandwich
        // gate").
        let bricks = own.iter().any(|wall| wall.brick != Brick::FLAT);
        let begins = own.iter().find_map(|wall| wall.polygon.points.first());
        let wall_order = match self.wall_order_at(begins) {
            WallOrder::InnerOuterInner if bricks => WallOrder::InnerOuter,
            order => order,
        };
        let outward = match wall_order {
            WallOrder::InnerOuter => true,
            WallOrder::OuterInner => false,
            WallOrder::InnerOuterInner => self.state.first_layer,
        };
        let mut order = nested(own, &begun, self.state.position, outward, false);
        match wall_order {
            WallOrder::InnerOuter => {}
            WallOrder::OuterInner => order.reverse(),
            // "Sandwich mode. Apply after 1st layer."
            WallOrder::InnerOuterInner => {
                if !self.state.first_layer {
                    order.reverse();
                    let walls: Vec<&ExtrusionLoop> = order.iter().map(|&at| &own[at]).collect();
                    let sandwiched = sandwich(walls);
                    order = sandwiched
                        .into_iter()
                        .map(|wall| {
                            own.iter()
                                .position(|other| std::ptr::eq(other, wall))
                                .expect("a wall of the island")
                        })
                        .collect();
                }
            }
        }
        // The raised walls after the flat ones they lean on, each lot in the
        // order it had (PerimeterGenerator.cpp, "the raised (odd) walls have
        // to be laid down after the flat ones").
        if bricks {
            order.sort_by_key(|&at| own[at].brick != Brick::FLAT);
        }
        // Loops over air last (PerimeterGenerator.cpp
        // `defer_unsupported_loops`, after the wall order is settled).
        if let Some(held) = held {
            order = unsupported::reorder(own, order, held);
            let hold = !self.fill_first();
            order.retain(|&at| !hold || held.after_fill[at] == after_fill);
        }
        let walls: Vec<&ExtrusionLoop> = order.into_iter().map(|at| &own[at]).collect();
        // The walls laid so far, for a wipe over them (`wipe.rs`).
        let mut printed = match s.wipe_inward {
            Some(_) => wipe::Printed::of(s.wall_order, own),
            None => wipe::Printed::default(),
        };
        let nominal = self.state.z;
        let back = self.staggered_back(&walls);
        for (wall, back) in walls.into_iter().zip(back) {
            if outward && !lines.is_empty() {
                let (first, left): (Vec<_>, Vec<_>) = std::mem::take(lines)
                    .into_iter()
                    .partition(|line| line.role == Role::Perimeter && lies_against(line, wall));
                *lines = left;
                self.lines(&first, layer.shelter)?;
            }
            // A raised wall has its layer that much higher, and the way to
            // it and the lift after it with that (GCode.cpp `_extrude`,
            // `zaa_base_z`).
            self.state.z = nominal + wall.brick.raise * wall.flow.height;
            self.state.brick = wall.brick;
            self.state.stagger_back = back;
            let laid = self.wall(layer, own, wall, &mut printed);
            self.state.stagger_back = false;
            self.state.z = nominal;
            self.state.brick = Brick::FLAT;
            laid?;
        }
        self.state.small_wall = None;
        self.state.advance.held = false;
        self.state.circle_wall = None;
        self.contour(None);
        Ok(())
    }

    /// Which of `walls`, laid in that order, start back along their own way
    /// from the outer wall's seam where seams are staggered, and not on along
    /// it: "each wall starts ahead of the previous one, in the direction that
    /// one was printed. The exception is an outer wall printed the other way:
    /// the nozzle turns at the end of the inner wall, where a blob stays
    /// hidden" (SeamPlacer.cpp `wall_orders` and `place_seam`, OrcaSlicer
    /// #18593). So the walls inside an outer wall yet to come start behind
    /// its seam, and those after it ahead. One whose outer wall is not laid
    /// with it (cut by a picture, or another filament's) goes on along.
    fn staggered_back(&self, walls: &[&ExtrusionLoop]) -> Vec<bool> {
        let s = self.settings;
        let mut back = vec![false; walls.len()];
        if s.spiral.is_some() || !self.seams.staggers(s.staggered_inner_seams) {
            return back;
        }
        let outers: Vec<_> = (walls.iter())
            .map(|wall| (self.seams).outer_of(self.state.layer, wall, wall_turned(s, wall)))
            .collect();
        let whole: Vec<_> = (walls.iter().zip(&outers))
            .filter(|(wall, _)| wall.depth == 0)
            .filter_map(|(_, outer)| *outer)
            .collect();
        // Counter-clockwise as it is laid.
        let round = |wall: &ExtrusionLoop| wall.is_hole == wall_turned(s, wall);
        // The way the last wall of each outer wall went, once that is down.
        let mut down: HashMap<(usize, usize), bool> = HashMap::new();
        for (at, wall) in walls.iter().enumerate() {
            let Some(outer) = outers[at].filter(|outer| whole.contains(outer)) else {
                continue;
            };
            let way = round(wall);
            let before = down.get(&outer).copied();
            let turns = before.is_none()
                && (walls.get(at + 1)).is_some_and(|next| next.depth == 0 && round(next) != way);
            back[at] = before != Some(way) && !turns;
            if before.is_some() || wall.depth == 0 {
                down.insert(outer, way);
            }
        }
        back
    }

    /// One wall of the island `own` walls.
    fn wall(
        &mut self,
        layer: &Layer<'_>,
        own: &[ExtrusionLoop],
        wall: &ExtrusionLoop,
        printed: &mut wipe::Printed,
    ) -> io::Result<()> {
        let s = self.settings;
        let points = &wall.polygon.points;
        if points.len() < 3 {
            return Ok(());
        }
        // Contoured in height, where it is (`contour.rs`).
        self.contour(Some(address(wall)));
        // A loop is held counter-clockwise round material and
        // clockwise round a hole; every wall is laid the same way
        // round, which turns one or the other about.
        let clockwise = match s.wall_direction {
            WallDirection::Auto => wall.clockwise,
            WallDirection::CounterClockwise => false,
            WallDirection::Clockwise => true,
        };
        // In spiral vase mode every loop round material is laid
        // counter-clockwise (GCode.cpp `extrude_loop`: "all contour
        // are in the same orientation").
        let turned = if s.spiral.is_some() && !wall.is_hole {
            false
        } else {
            wall.is_hole != clockwise
        };
        // An outermost wall starts at its seam and a wall behind
        // one beside it (`seam_plan.rs`); in spiral vase mode every
        // loop starts nearest the nozzle (`split_at(last_pos)`).
        let placed = if s.spiral.is_some() {
            None
        } else {
            self.seams.place_going(
                self.state.layer,
                wall,
                turned,
                self.state.position,
                s.staggered_inner_seams,
                self.state.stagger_back,
            )
        };
        let (edge, start) = match placed {
            Some(placed) => (placed.edge, placed.start),
            // With no outer wall on the layer to go by, at the
            // point nearest the nozzle.
            None => seam::project(points, self.state.position.unwrap_or(points[0])),
        };
        let unsupported = placed.map(|placed| placed.unsupported);
        // A small loop goes at its own speed (GCode.cpp `extrude_loop`,
        // "check loop length for small perimeter").
        let small = wall.length_mm() <= s.small_perimeter_threshold * std::f64::consts::TAU;
        self.state.small_wall = small.then(|| {
            if s.small_perimeter_speed == FloatOrPercent::Value(0.0) {
                0.5 * self.outer_wall_speed()
            } else {
                s.small_perimeter_speed.resolve(self.outer_wall_speed())
            }
        });
        self.state.circle_wall = self.circle_wall_speed(wall);
        let mut path = seam::open_at(points, edge, start);
        if turned {
            path.reverse();
        }
        self.state.advance = AdvanceState {
            due: true,
            held: true,
            whole: false,
            average: Some(self.laid_per_mm(wall.role, &wall.flow)),
            ..self.state.advance
        };
        let at = (edge, start);
        self.state.round = (s.curve_speed.is_some() && !self.state.first_layer).then(|| {
            std::sync::Arc::new(Round {
                points: path.clone(),
                role: wall.role,
                width: wall.flow.width,
                marks: std::sync::OnceLock::new(),
            })
        });
        let round = |this: &mut Self| {
            this.wall_round(layer, own, wall, turned, path.clone(), at, unsupported)
        };
        let width = if wall.role == Role::ExternalPerimeter {
            self.ramped(true, round)?
        } else {
            round(self)?
        };
        self.state.round = None;
        if let Some(width) = width {
            self.wipe_after_wall(wall, turned, width, printed)?;
        }
        Ok(())
    }

    /// Lays a wall from its seam round to it, `path`, and says how wide it
    /// is where it ends; nothing where the seam gap leaves nothing.
    #[allow(clippy::too_many_arguments)]
    fn wall_round(
        &mut self,
        layer: &Layer<'_>,
        own: &[ExtrusionLoop],
        wall: &ExtrusionLoop,
        turned: bool,
        mut path: Vec<Point2>,
        (edge, start): (usize, Point2),
        unsupported: Option<f32>,
    ) -> io::Result<Option<f64>> {
        let s = self.settings;
        let points = &wall.polygon.points;
        // Joined with a scarf, the loop is laid whole and its start
        // on a slope (`scarf.rs`); otherwise it stops short of it.
        if self.scarf_wall(layer, own, wall, turned, &path, (edge, start), unsupported)? {
            return Ok(Some(wall.flow.width));
        }
        let whole = (!wall.widths.is_empty()).then(|| path.clone());
        if !self.spiral_layer {
            seam::clip_end(&mut path, gap_of(s, wall));
        }
        let Some(whole) = whole else {
            self.state.advance.whole = true;
            let fitted = self.fit_loop(wall, turned, path[0]);
            let laid = fitted.as_ref().map_or(&path, |fitted| &fitted.points);
            self.wipe_before_wall(own, wall, turned, laid, wall.flow.width)?;
            match fitted {
                Some(fitted) => self.path_parts(
                    &fitted.points,
                    Some(&fitted.parts),
                    wall.role,
                    &wall.flow,
                    false,
                    true,
                )?,
                None => self.path(&path, wall.role, &wall.flow, false, true)?,
            }
            return Ok(Some(wall.flow.width));
        };
        // A wall whose width changes is laid from its seam as pieces
        // end to end, each of one width (the reference's
        // `thick_polyline_to_multi_path`).
        let widths: Vec<f64> = wall.widths.iter().map(|&width| width as f64).collect();
        let mut widths = seam::open_widths_at(points, &widths, edge, start);
        if turned {
            widths.reverse();
        }
        let widths = seam::clip_widths(&whole, &widths, &path);
        if path.len() < 2 {
            return Ok(None);
        }
        let line = edge_medial::ThickPolyline {
            widths: widths
                .windows(2)
                .flat_map(|pair| [pair[0], pair[1]])
                .collect(),
            points: path,
            open_ends: (true, true),
        };
        let pieces = edge_medial::varying_width(&line, wall.role, &wall.flow);
        let width = pieces
            .first()
            .map_or(wall.flow.width, |piece| piece.flow.width);
        self.wipe_before_wall(own, wall, turned, &line.points, width)?;
        let (mut long, mut volume) = (0.0, 0.0);
        for piece in &pieces {
            let length: f64 = (piece.points.windows(2))
                .map(|pair| distance(pair[0], pair[1]))
                .sum();
            long += length;
            volume += length * self.laid_per_mm(wall.role, &piece.flow);
        }
        if long > 0.0 {
            self.state.advance.average = Some(volume / long);
        }
        for piece in pieces {
            self.curved(&piece.points, wall.role, &piece.flow, false, true)?;
        }
        // The nozzle is wiped along the whole wall, not its last piece.
        self.state.wipe_path = line.points;
        Ok(Some(width))
    }

    /// Open lines, ordered as the reference orders them: the lines of an
    /// island's fill are chained by their closest ends from where the
    /// nozzle is, whichever areas they fill (GCode.cpp `extrude_infill`,
    /// ShortestPath.cpp `chain_and_reorder_extrusion_entities`), and so are
    /// those of its supports. Other lines are chained kind by kind as they
    /// come. Lines laid in turn keep their order and direction, a grid's
    /// their direction, and a tree branch's wall is never begun at its far
    /// end. Moves that stay inside `shelter` may skip
    /// retraction.
    fn lines(&mut self, paths: &[&ExtrusionPath], shelter: &[ExPolygon]) -> io::Result<()> {
        // Fill of every kind is ordered together; other lines by kind.
        // A line of gap fill between walls is a filled area of its own
        // there, chained with the rest (Fill.cpp `make_fills` gives each
        // of a region's `thin_fills` a collection of its own among its
        // `fills`, which `extrude_infill` chains together).
        let fill = |path: &ExtrusionPath| path.of_an_area() || path.role == Role::GapFill;
        // Supports go down together, bodies and dense layers alike, where
        // they are of one filament (`extrude_support` with `erMixed`).
        let support =
            |path: &ExtrusionPath| matches!(path.role, Role::Support | Role::SupportInterface);
        for stage in paths.chunk_by(|a, b| {
            fill(a) && fill(b) || support(a) && support(b) || a.role == b.role && a.part == b.part
        }) {
            // Every line of every area is taken by itself, however many
            // areas there are: the nozzle goes on to another where that
            // is nearest (GCode.cpp `ObjectByExtruder::Island::Region::
            // append` hands the lines of a collection that `can_sort` on
            // one by one, and `extrude_infill` chains them all together).
            // Lines laid in turn stay together, gap lines among them
            // too (`insert_gap_fill`), and a support's walls with what is
            // in them, and so do a curved top's walls and fill, whose
            // layers lie on one another.
            let runs: Vec<Vec<&ExtrusionPath>> = stage
                .chunk_by(|a, b| {
                    b.in_turn
                        && a.area() == b.area()
                        && (a.role == b.role
                            || a.part != 0 && (a.role == Role::GapFill || b.role == Role::GapFill)
                            || self.is_curved(a) && self.is_curved(b))
                })
                .map(|run| {
                    (run.iter().copied())
                        .filter(|path| path.points.len() >= 2)
                        .collect::<Vec<_>>()
                })
                .filter(|run| !run.is_empty())
                .collect();
            let ends: Vec<[Point2; 2]> = runs.iter().map(|run| run_ends(run)).collect();
            let turnable: Vec<bool> = runs.iter().map(|run| run_reversible(run)).collect();
            let order = edge_extrusion::chain(&ends, &|run| turnable[run], self.state.position);
            for (run, reversed) in order {
                let mut members = runs[run].clone();
                if reversed {
                    members.reverse();
                }
                let outer = (members.iter())
                    .any(|path| path.role == Role::ExternalPerimeter && !self.is_curved(path));
                let lay = |this: &mut Self| this.open_run(&members, reversed, shelter);
                if outer {
                    self.ramped(false, lay)?;
                } else {
                    lay(self)?;
                }
            }
        }
        Ok(())
    }

    /// Lays open lines one after another, each the other way round where
    /// `reversed`.
    fn open_run(
        &mut self,
        members: &[&ExtrusionPath],
        reversed: bool,
        shelter: &[ExPolygon],
    ) -> io::Result<()> {
        for &path in members {
            let mut points: Vec<Point2> = path.points.clone();
            if reversed {
                points.reverse();
            }
            // One that goes round begins where the nozzle is nearest and
            // stops short of there (GCode.cpp `extrude_loop`).
            let round = begins_anywhere(path) && points.len() > 3;
            let mut begun = None;
            if round {
                points.pop();
                let from = self.state.position.unwrap_or(points[0]);
                let (edge, start) = seam::project(&points, from);
                points = seam::open_at(&points, edge, start);
                seam::clip_end(&mut points, self.settings.seam_gap);
                if points.len() < 2 {
                    continue;
                }
                begun = Some(start);
            }
            // By the way the move takes, where it is routed
            // (GCode.cpp `travel_to` asks `needs_retraction`
            // again of the travel it planned).
            let mut sheltered = false;
            // On the way to a wall the filament is always pulled
            // back ("need retract when long moving to print
            // perimeter to avoid dropping of material").
            let asked = if self.state.routing.kind == Kind::Support {
                path.role == Role::Support
            } else {
                self.settings.reduce_infill_retraction && !is_wall(path.role)
            };
            if asked && let Some(at) = self.state.position {
                // A straight move as a way round: the areas
                // sorted into cells answer as the plain test
                // does, without going over every edge of the
                // layer for each line.
                let way = self.way(points[0]);
                sheltered = self.way_sheltered(shelter, at, &way);
            }
            // A short move of solid fill gets less plastic
            // (`small_area_infill_flow_compensation`).
            let thinned = self.settings.small_area.as_ref();
            self.state.short_lines = thinned.is_some_and(|model| model.applies(path));
            self.state.waves = path.waves();
            self.contour(Some(address(path)));
            self.curve_comment();
            // Arcs are fitted to the line as it was made and turned
            // about with it, as in the reference, where fitting
            // comes before the order lines are laid in is chosen.
            match self.fit_line(path) {
                Some(mut fitted) => {
                    if reversed {
                        fitted.reverse();
                    }
                    if let Some(start) = begun {
                        fitted.start_at(start);
                        fitted.clip_end(arc::tolerance(self.settings.seam_gap));
                    }
                    if fitted.points.len() >= 2 {
                        self.path_parts(
                            &fitted.points,
                            Some(&fitted.parts),
                            path.role,
                            &path.flow,
                            sheltered,
                            round,
                        )?;
                    }
                }
                None => self.path(&points, path.role, &path.flow, sheltered, round)?,
            }
            self.state.short_lines = false;
            self.state.waves = false;
            self.leave_curve()?;
            self.contour(None);
            // A wipe would drag the nozzle back along a soft line
            // that hangs in the air, after a line of a bridge laid
            // in a set order (GCode.cpp `extrude_infill`).
            if path.role == Role::BridgeInfill && path.hangs() {
                self.state.wipe_path.clear();
            }
        }
        Ok(())
    }

    /// The prime tower's lines, nearest end first: they are given in the
    /// order they are meant to go down, and the next is always the nearest.
    /// The way round the prime tower to `to`, its gap, before the move
    /// there: a port of GCode.cpp `generate_path_to_wipe_tower`, as
    /// `travel_to_tower_gap` calls it for the reference's own tower
    /// (WipeTower2) with gaps in its wall. The box round the tower's
    /// first layer, grown by 2 mm, is gone round the shorter way to where
    /// a line out of the gap, straight across the tower's side the gap is
    /// on, meets it, so the nozzle comes in through the gap and not
    /// across the wall. Nothing where the tower has no such box, the
    /// nozzle is in it already or its place is not known, the grown box
    /// is not all on the bed, or nothing is in the way. The points along
    /// the way, `to` left out, are travels of the print's.
    ///
    /// Not as the reference, on purpose: it takes the shorter way round
    /// by the sum of the squares of the stretches' lengths
    /// (`calc_path_len`), which is not the length of the way; here it is
    /// by their lengths.
    fn tower_route(&mut self, to: Point2, from: Option<Point2>) -> io::Result<()> {
        let s = self.settings;
        let (Some([min_x, min_y, max_x, max_y]), Some(from)) = (s.tower_envelope, from) else {
            return Ok(());
        };
        let (fx, fy) = (unscaled(from.x), unscaled(from.y));
        if (min_x..=max_x).contains(&fx) && (min_y..=max_y).contains(&fy) {
            return Ok(());
        }
        let grown = 2.0;
        let corners = [
            (min_x - grown, min_y - grown),
            (max_x + grown, min_y - grown),
            (max_x + grown, max_y + grown),
            (min_x - grown, max_y + grown),
        ];
        // The grown box strictly inside the bed (ClipperLib `PointInPolygon`).
        let on_bed = s.bed.is_some_and(|[a, b, c, d]| {
            corners
                .iter()
                .all(|&(x, y)| x > a && x < c && y > b && y < d)
        });
        if !on_bed {
            return Ok(());
        }
        let end = (unscaled(to.x), unscaled(to.y));
        // Out of the gap across the side of the tower it is on, which on a
        // turned tower faces another way.
        let ray = match s.tower_turned {
            Some((angle, middle)) => {
                let (sin, cos) = angle.sin_cos();
                let left = end.0 * cos + end.1 * sin < middle;
                if left { (-cos, -sin) } else { (cos, sin) }
            }
            None if end.0 < 0.5 * (min_x + max_x) => (-1.0, 0.0),
            None => (1.0, 0.0),
        };
        let edge = |index: usize| (corners[index], corners[(index + 1) % 4]);
        let cross = |a: (f64, f64), b: (f64, f64)| a.0 * b.1 - a.1 * b.0;
        let minus = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0, a.1 - b.1);
        // Where the ray from the gap meets the box.
        let out = (0..4).find_map(|index| {
            let (b, c) = edge(index);
            let along = minus(c, b);
            let denominator = cross(ray, along);
            if denominator.abs() < 1e-5 {
                return None;
            }
            let start = minus(end, b);
            let t1 = cross(along, start) / denominator;
            let t2 = cross(ray, start) / denominator;
            (t1 >= 0.0 && (0.0..=1.0).contains(&t2))
                .then_some((index, (end.0 + t1 * ray.0, end.1 + t1 * ray.1)))
        });
        let Some((out_edge, out_point)) = out else {
            return Ok(());
        };
        // Where the way from here to there first meets another side of the box.
        let meets = (0..4).filter(|index| *index != out_edge).find_map(|index| {
            let (a, b) = edge(index);
            let (r, q) = (minus(out_point, (fx, fy)), minus(b, a));
            let denominator = cross(r, q);
            if denominator.abs() < 1e-12 {
                return None;
            }
            let start = minus(a, (fx, fy));
            let t = cross(start, q) / denominator;
            let u = cross(start, r) / denominator;
            ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u))
                .then_some((index, (fx + t * r.0, fy + t * r.1)))
        });
        let mut way = Vec::new();
        match meets {
            None => way.push(out_point),
            Some((in_edge, in_point)) => {
                // Round by the corners one way or the other.
                let round = |forward: bool| {
                    let mut points = vec![in_point];
                    let (mut at, last) = if forward {
                        ((in_edge + 1) % 4, out_edge)
                    } else {
                        (in_edge, (out_edge + 1) % 4)
                    };
                    while at != last {
                        points.push(corners[at]);
                        at = if forward { (at + 1) % 4 } else { (at + 3) % 4 };
                    }
                    points.push(corners[last]);
                    points.push(out_point);
                    let length: f64 = points
                        .windows(2)
                        .map(|pair| (pair[1].0 - pair[0].0).hypot(pair[1].1 - pair[0].1))
                        .sum();
                    (points, length)
                };
                let (one, one_length) = round(true);
                let (other, other_length) = round(false);
                way = if one_length < other_length {
                    one
                } else {
                    other
                };
            }
        }
        for (x, y) in way {
            self.travel(Point2::from_mm(x, y), false, None)?;
        }
        Ok(())
    }

    /// The tower's own lines (its frame, fill, wall and brim): nearest
    /// first, or for the reference's own tower (WipeTower2.cpp), whose
    /// lines carry the tower's part numbers ([`ExtrusionPath::TOWER_WALL`]),
    /// in the order given, each begun where given, as its `finish_layer`
    /// lays them. `after_block` is whether the nozzle is on the tower
    /// already, at the end of a change's block on it.
    ///
    /// Once on the tower the nozzle goes from line to line as the
    /// reference's tower writes its moves (WipeTower2.cpp `finish_layer`,
    /// `WipeTowerWriter2::travel`): straight, without pulling the filament
    /// back or lifting, at the speed in force; from a change's block to
    /// the first of them at 120 mm/s, the filament pulled back and the
    /// nozzle lifted for it ([`Self::tower_cross`]). A closed line
    /// starts at its corner nearest the nozzle and goes round the way it
    /// is drawn (`rectangle`, the brim's loops); the wall, whole or in
    /// pieces ([`ExtrusionPath::TOWER_WALL`]), and a loop of the brim in
    /// pieces ([`ExtrusionPath::TOWER_BRIM_ON`]) are laid as one from the
    /// corner nearest the nozzle, and across each gap left in them the
    /// filament is pulled back by its retraction length and the nozzle
    /// crosses at 10 mm/s (`generate_path`). Only the move onto the tower
    /// from the part is a travel of the print's, with its retraction.
    fn tower_lines(
        &mut self,
        paths: &[ExtrusionPath],
        low: Option<f64>,
        after_block: bool,
    ) -> io::Result<()> {
        // The wall's pieces, in the order they go round, as one item, and
        // those of each loop of the brim.
        let mut items: Vec<Vec<&ExtrusionPath>> = Vec::new();
        for path in paths.iter().filter(|path| path.points.len() >= 2) {
            match items.last_mut() {
                Some(item)
                    if (path.part == ExtrusionPath::TOWER_WALL
                        && item[0].part == ExtrusionPath::TOWER_WALL)
                        || (path.part == ExtrusionPath::TOWER_BRIM_ON
                            && item[0].part == ExtrusionPath::TOWER_BRIM) =>
                {
                    item.push(path);
                }
                _ => items.push(vec![path]),
            }
        }
        let closed = |path: &ExtrusionPath| {
            path.points.len() > 2 && path.points[0] == path.points[path.points.len() - 1]
        };
        let mut way = if after_block {
            TowerWay::Merge
        } else {
            TowerWay::Onto
        };
        // The reference's own tower (WipeTower2.cpp `finish_layer`) lays
        // them in a fixed order, which the tower gives them in, each begun
        // where given: the frame and fill (`TOWER_FILL`), the wall
        // (`TOWER_WALL`) and the brim's loops (`TOWER_BRIM`).
        let in_order = paths.iter().any(|path| {
            [
                ExtrusionPath::TOWER_FILL,
                ExtrusionPath::TOWER_WALL,
                ExtrusionPath::TOWER_BRIM,
                ExtrusionPath::TOWER_WAY,
                ExtrusionPath::TOWER_LOOP,
                ExtrusionPath::TOWER_LAST,
            ]
            .contains(&path.part)
        });
        // The loops inside the wall that are there for their time: the
        // wall is slowed with them, and what is left of the brim, and the
        // two are the last themselves without any.
        let looped = (paths.iter()).any(|path| {
            [ExtrusionPath::TOWER_LOOP, ExtrusionPath::TOWER_LAST].contains(&path.part)
        });
        let loops = self.loop_rate.map(|rate| {
            move |part: u32| match part {
                ExtrusionPath::TOWER_LOOP => LoopKind::Paced,
                ExtrusionPath::TOWER_LAST => LoopKind::Last(rate),
                ExtrusionPath::TOWER_WALL | ExtrusionPath::TOWER_BRIM if looped => LoopKind::Paced,
                ExtrusionPath::TOWER_WALL | ExtrusionPath::TOWER_BRIM => LoopKind::Last(rate),
                _ => LoopKind::Plain,
            }
        });
        let (mut paced, mut ended) = (false, false);
        while !items.is_empty() {
            // Where each item may be started: an open line at either end,
            // a closed one or the wall at any corner.
            let nearest = if in_order {
                0
            } else {
                self.nearest(items.iter().map(|item| {
                    item.iter().flat_map(move |path| {
                        let n = path.points.len();
                        let open = !(item.len() > 1
                            || path.part == ExtrusionPath::TOWER_WALL
                            || closed(path));
                        let corners: &[Point2] = if open { &[] } else { &path.points[..n - 1] };
                        let ends = if open {
                            vec![path.points[0], path.points[n - 1]]
                        } else {
                            Vec::new()
                        };
                        corners.iter().copied().chain(ends)
                    })
                }))
            };
            let item = items.remove(nearest);
            let role = item[0].role;
            let flow = item[0].flow;
            let kind = (loops.as_ref()).map_or(LoopKind::Plain, |loops| loops(item[0].part));
            // The writer's way between the lines: travelled through.
            if item[0].part == ExtrusionPath::TOWER_WAY {
                for point in &item[0].points {
                    self.tower_move(*point, way, low, role)?;
                    way = TowerWay::Glide;
                }
                continue;
            }
            // The runs to lay, each from where the last ended or across a gap.
            let mut runs: Vec<Vec<Point2>> = Vec::new();
            let at = self.state.position;
            let near = |point: Point2| at.map_or(0.0, |at| distance(at, point));
            if item[0].part == ExtrusionPath::TOWER_FILL {
                runs.push(item[0].points.clone());
            } else if item.len() == 1
                && ![ExtrusionPath::TOWER_WALL, ExtrusionPath::TOWER_BRIM].contains(&item[0].part)
                && !closed(item[0])
            {
                let mut points = item[0].points.clone();
                if near(points[points.len() - 1]) < near(points[0]) {
                    points.reverse();
                }
                runs.push(points);
            } else {
                // Every segment of it in turn, round from the nearest start.
                let segments: Vec<(Point2, Point2)> = item
                    .iter()
                    .flat_map(|path| path.points.windows(2).map(|pair| (pair[0], pair[1])))
                    .collect();
                // In the reference's order each is begun where given.
                let first = if in_order {
                    0
                } else {
                    (0..segments.len())
                        .min_by(|a, b| near(segments[*a].0).total_cmp(&near(segments[*b].0)))
                        .unwrap_or(0)
                };
                for step in 0..segments.len() {
                    let (from, to) = segments[(first + step) % segments.len()];
                    match runs.last_mut() {
                        Some(run) if run[run.len() - 1] == from => run.push(to),
                        _ => runs.push(vec![from, to]),
                    }
                }
            }
            for (index, run) in runs.iter().enumerate() {
                if index > 0 {
                    way = TowerWay::Gap;
                }
                self.tower_move(run[0], way, low, role)?;
                if index == 0 {
                    // Not the move to it, which may be from the part.
                    let slows = matches!(kind, LoopKind::Paced);
                    if slows != paced {
                        let mark = if slows { PACE_START } else { PACE_END };
                        self.out.extend_from_slice(mark.as_bytes());
                        // Said again, whatever the last was.
                        self.state.feedrate = -self.state.feedrate.abs();
                        paced = slows;
                    }
                    if let LoopKind::Last(rate) = kind {
                        if !std::mem::replace(&mut ended, true) {
                            self.out.extend_from_slice(LAST_LOOP.as_bytes());
                        }
                        self.state.last_loop =
                            self.loop_speed(rate, flow.mm3_per_mm(), flow.height);
                    }
                }
                self.state.tower_wall = ![0, ExtrusionPath::TOWER_FILL].contains(&item[0].part);
                let laid = self.lay_path(run, None, role, &flow, false);
                self.state.tower_wall = false;
                laid?;
                way = TowerWay::Glide;
            }
            self.state.last_loop = None;
        }
        if paced {
            self.out.extend_from_slice(PACE_END.as_bytes());
            self.state.feedrate = -self.state.feedrate.abs();
        }
        Ok(())
    }

    /// What the tool in use lays on the tower before it is put away: in
    /// through the gap in the wall (the first of `enter`, whose last is the
    /// block's corner for a tool that is `rammed`), its lines, and on to
    /// where the change starts (that corner, or `over`) at 120 mm/s, the
    /// filament pulled back and the nozzle lifted for it
    /// ([`Self::tower_cross`]; WipeTower2.cpp `merge_tcr`). Off the wall of
    /// a banded tower it is only pulled back, however short the way
    /// ([`TowerBefore::own_way`]).
    fn tower_before(
        &mut self,
        before: TowerBefore<'_>,
        enter: &[Point2],
        rammed: bool,
        over: Option<Point2>,
        low: Option<f64>,
    ) -> io::Result<()> {
        if let Some(gap) = enter.first().filter(|_| enter.len() > usize::from(rammed)) {
            self.leave_for_tower(*gap, self.settings.hop_to_tower)?;
            self.tower_route(*gap, self.state.position)?;
            self.travel(*gap, false, None)?;
        }
        self.state.tower_first = before.first_speed;
        self.tower_lines(before.lines, low, false)?;
        self.state.tower_first = false;
        let start = if rammed { enter.last().copied() } else { over };
        let (Some(start), Some(at)) = (start, self.state.position) else {
            return Ok(());
        };
        let length = distance(at, start);
        self.state.wipe_path.clear();
        if before.own_way && length > 0.0 && self.settings.retraction_length > 0.0 {
            self.tower_pull(true)?;
            self.go(start, None, TOWER_MERGE_SPEED, length)?;
            self.tower_pull(false)?;
        } else {
            // Without a ram the change comes next and pulls the filament
            // back further: it stays back until then.
            self.tower_cross(start, rammed)?;
        }
        self.state.at_ram = rammed && !self.state.retracted;
        Ok(())
    }

    /// Across the prime tower at 120 mm/s, from a change's block to the
    /// tower's own lines or from those to a block, over what was just laid:
    /// as before any travel the filament is pulled back and the nozzle goes
    /// up, straight and before it sets off, and comes down where it
    /// arrives, the filament pushed on again if it `lays` there. Without a
    /// wipe, and not for a way shorter than `retraction_minimum_travel`
    /// (WipeTower2.cpp `merge_tcr`; GCode.cpp `append_tcr2`,
    /// `retract_for_crossing`).
    fn tower_cross(&mut self, to: Point2, lays: bool) -> io::Result<()> {
        let length = (self.state.position).map_or(0.0, |at| distance(at, to));
        self.state.wipe_path.clear();
        if length <= 0.0 {
            return Ok(());
        }
        let over = self.retraction_length() > 0.0
            && length >= self.settings.retraction_minimum_travel
            && !self.state.retracted;
        if over {
            self.retract(false)?;
            if self.state.pending_lift.take().is_some()
                && let Some(height) = self.state.height
            {
                self.rise_or_sink(height + self.settings.z_hop)?;
            }
        }
        self.go(to, None, TOWER_MERGE_SPEED, length)?;
        if over {
            self.lower_to_lay()?;
            if lays {
                self.unretract()?;
            }
            // What moves on from there goes on as fast as it came.
            self.feed(TOWER_MERGE_SPEED);
        }
        Ok(())
    }

    /// Straight up or down to `z`, where the nozzle is not there yet.
    fn rise_or_sink(&mut self, z: f64) -> io::Result<()> {
        if self.state.height != Some(z) {
            self.feed(self.climb_speed());
            let feed_word = self.feed_word();
            writeln!(self.out, "G1 Z{z:.3}{feed_word}")?;
            if let Some(height) = self.state.height {
                self.spend((height - z).abs() / self.climb_speed());
            }
            self.state.height = Some(z);
        }
        Ok(())
    }

    /// What the printer's screen says of the speed put aside for a change
    /// of filament on the prime tower, or taken up again after it, where the
    /// printer can ([`PrintSettings::speed_backup`]): the ram, the change and
    /// the purge go as fast as they were worked out to (WipeTower2.cpp
    /// `tool_change`).
    fn speed_override(&mut self, aside: bool) {
        if self.settings.speed_backup {
            self.out.extend_from_slice(match aside {
                true => b"M220 B\nM220 S100\n".as_slice(),
                false => b"M220 R\n",
            });
        }
    }

    /// The move to the start of one of the tower's own lines, the way
    /// given (described at [`Self::tower_lines`]); onto the tower it goes
    /// down to it where it stands lower.
    fn tower_move(
        &mut self,
        to: Point2,
        way: TowerWay,
        low: Option<f64>,
        role: Role,
    ) -> io::Result<()> {
        let s = self.settings;
        let lowering = low.filter(|_| self.state.lowered.is_none());
        let at = (self.state.position).filter(|_| way != TowerWay::Onto && lowering.is_none());
        let Some(at) = at else {
            if way == TowerWay::Onto {
                self.leave_for_tower(to, s.hop_to_tower)?;
                self.tower_route(to, self.state.position)?;
            }
            self.travel(to, false, Some(role))?;
            if let Some(tower) = lowering {
                self.lower_to_tower(tower)?;
            }
            return Ok(());
        };
        let length = distance(at, to);
        self.state.wipe_path.clear();
        if length <= 0.0 {
            return Ok(());
        }
        match way {
            TowerWay::Gap if s.retraction_length > 0.0 => {
                self.tower_pull(true)?;
                self.go(to, None, TOWER_GAP_SPEED, length)?;
                self.tower_pull(false)?;
            }
            TowerWay::Gap => self.go(to, None, TOWER_GAP_SPEED, length)?,
            TowerWay::Merge => self.tower_cross(to, true)?,
            _ => {
                let speed = match self.state.feedrate.abs() {
                    0.0 => s.travel_speed,
                    feedrate => feedrate / 60.0,
                };
                self.go(to, None, speed, length)?;
            }
        }
        Ok(())
    }

    /// The filament pulled back (`back`) or pushed on again by its
    /// retraction length at its retraction speed, as the tower's writer
    /// does it, with nothing else (WipeTower2.cpp `retract`).
    fn tower_pull(&mut self, back: bool) -> io::Result<()> {
        let s = self.settings;
        let sign = if back { "-" } else { "" };
        self.feed(s.retraction_speed);
        let feed_word = self.feed_word();
        writeln!(self.out, "G1 E{sign}{:.5}{feed_word}", s.retraction_length)?;
        self.spend(s.retraction_length / s.retraction_speed);
        Ok(())
    }

    /// A new nozzle's block on the prime tower, move by move, each at its
    /// own speed, held only to what the hot end can melt, as the
    /// reference's tower writer holds it (WipeTower2.cpp
    /// `extrude_explicit`). The filament is pulled back and pushed on
    /// again where the tower says, by its retraction length at its
    /// retraction speed and with nothing else in between.
    ///
    /// On the reference's own tower (WipeTower2.cpp) the filament the
    /// change pulled back is pushed on again where the nozzle is when the
    /// change ends (`[deretraction_from_wipe_tower_generator]`): where the
    /// ram left it (`rammed`), else where the unload left it, the block's
    /// first move; the moves on to the first row are then made at the
    /// speed that leaves in force, as its writer's travels name none.
    fn tower_wipe(
        &mut self,
        wipe: TowerWipe<'_>,
        low: Option<f64>,
        rammed: bool,
        waited: bool,
    ) -> io::Result<()> {
        let s = self.settings;
        let mut reprime = !s.bambu_tower && self.state.retracted;
        let mut glide = false;
        // One nozzle pushes the new filament down where it put the old away.
        let loads = !wipe.load.is_empty();
        if loads {
            let watch = wipe.load.iter();
            let watch = watch.take_while(|step| matches!(step, SwapMove::Watch(_)));
            let (watch, load) = wipe.load.split_at(watch.count());
            self.swap_moves(watch, None, 0)?;
            let length = (self.state.position).map_or(0.0, |at| distance(at, wipe.start));
            self.go(wipe.start, None, s.travel_speed, length)?;
            if let Some(tower) = low {
                self.lower_to_tower(tower)?;
            }
            self.prime()?;
            if !s.klipper {
                self.sync_planner()?;
            }
            self.swap_moves(load, None, 0)?;
            (reprime, glide) = (false, true);
        } else if reprime && rammed {
            self.prime()?;
            (reprime, glide) = (false, true);
        }
        if loads {
        } else if glide {
            let length = self
                .state
                .position
                .map_or(0.0, |at| distance(at, wipe.start));
            let speed = match self.state.feedrate.abs() {
                0.0 => s.travel_speed,
                feedrate => feedrate / 60.0,
            };
            self.go(wipe.start, None, speed, length)?;
        } else {
            self.tower_route(wipe.start, self.state.position)?;
            self.travel(wipe.start, false, Some(Role::PrimeTower))?;
        }
        if let Some(tower) = low {
            self.lower_to_tower(tower)?;
        }
        self.swap_current(false)?;
        let usual = self.motion(Role::PrimeTower, &wipe.flow, self.state.first_layer);
        // Not to `filament_max_print_speed`: this is purged, not printed.
        let melts = s.melted_at(wipe.flow.height);
        let most = if melts > 0.0 {
            melts / wipe.flow.mm3_per_mm()
        } else {
            f64::INFINITY
        };
        let mut run: Vec<Point2> = Vec::new();
        let mut cooling = false;
        for stroke in wipe.strokes {
            match *stroke {
                TowerStroke::Lay(to, speed) => {
                    if run.is_empty()
                        && let Some(at) = self.state.position
                    {
                        run.push(at);
                    }
                    let motion = Motion {
                        speed: speed.min(most),
                        ..usual
                    };
                    self.extrude(to, Role::PrimeTower, &wipe.flow, motion)?;
                    run.push(to);
                }
                TowerStroke::Move(to, speed) => {
                    let length = self.state.position.map_or(0.0, |at| distance(at, to));
                    let in_force = match self.state.feedrate.abs() {
                        0.0 => s.travel_speed,
                        feedrate => feedrate / 60.0,
                    };
                    let speed = match speed {
                        Some(speed) => speed,
                        None if glide => in_force,
                        None => s.travel_speed,
                    };
                    self.go(to, None, speed, length)?;
                    run.clear();
                    if reprime {
                        self.prime()?;
                        (reprime, glide) = (false, true);
                    }
                }
                TowerStroke::Retract | TowerStroke::Unretract if s.retraction_length > 0.0 => {
                    let sign = if *stroke == TowerStroke::Retract {
                        "-"
                    } else {
                        ""
                    };
                    self.feed(s.retraction_speed);
                    let feed_word = self.feed_word();
                    writeln!(self.out, "G1 E{sign}{:.5}{feed_word}", s.retraction_length)?;
                    self.spend(s.retraction_length / s.retraction_speed);
                }
                TowerStroke::Retract | TowerStroke::Unretract => {}
                TowerStroke::Travel(to) => {
                    let length = self.state.position.map_or(0.0, |at| distance(at, to));
                    self.go(to, None, s.travel_speed, length)?;
                    run.clear();
                }
                TowerStroke::RunIn(to, flow, speed) => {
                    let most = match melts > 0.0 {
                        true => melts / flow.mm3_per_mm(),
                        false => f64::INFINITY,
                    };
                    let motion = Motion {
                        speed: speed.min(most),
                        ..self.motion(Role::PrimeTower, &flow, self.state.first_layer)
                    };
                    self.extrude(to, Role::PrimeTower, &flow, motion)?;
                }
                TowerStroke::Prime(length, speed) => self.tower_prime(length, speed)?,
                TowerStroke::Heat(to) => self.tower_interface(to, waited)?,
                TowerStroke::Usual(from, soon) => {
                    if !cooling || from < self.usual() {
                        self.after_tower_interface(from, soon)?;
                    }
                    cooling = soon;
                }
            }
        }
        // Going back to the part, the nozzle wipes where the tower says,
        // or back along the row it laid last.
        if wipe.wipe_path.is_empty() {
            run.reverse();
            self.state.wipe_path = run;
        } else {
            self.state.wipe_path = wipe.wipe_path.to_vec();
        }
        Ok(())
    }

    /// Takes the nozzle straight down from over the prime tower to the
    /// tower's own layer, which stands lower than the print's, and makes
    /// that the height lines are laid at until [`Self::leave_tower`]
    /// (GCode.cpp `append_tcr`, "Travel down to the last wipe tower
    /// layer", and `descend_to_tower`).
    fn lower_to_tower(&mut self, tower: f64) -> io::Result<()> {
        if self.state.lowered.is_some() {
            return Ok(());
        }
        let layer = self.state.z;
        let tower = tower + self.z_offset;
        self.plunge(tower)?;
        self.state.z = tower;
        self.state.lowered = Some(layer);
        Ok(())
    }

    /// Takes the nozzle straight up from the prime tower to the layer, if
    /// it is down on it: before it goes anywhere the print may be in the
    /// way (GCode.cpp `append_tcr`, "Travel back up to the topmost object
    /// layer"). Not as the reference's own travel off the tower, which
    /// climbs as it goes.
    fn leave_tower(&mut self) -> io::Result<()> {
        let Some(layer) = self.state.lowered.take() else {
            return Ok(());
        };
        // The reference does not wipe back over the tower on its way up.
        self.state.wipe_path.clear();
        self.plunge(layer)?;
        self.state.z = layer;
        Ok(())
    }

    /// A move straight up or down to `z`, the filament pulled back for it
    /// and pushed on again after, without a wipe; where it is pulled back
    /// already it stays so.
    fn plunge(&mut self, z: f64) -> io::Result<()> {
        let s = self.settings;
        let length = self.retraction_length();
        let pulled = !self.state.retracted && self.state.primed && length > 0.0;
        if pulled {
            self.pull_back(length)?;
            self.state.retracted = true;
            self.state.retracted_length = length;
            self.state.restart_extra = s.retract_restart_extra;
            self.state.summary.retractions += 1;
        }
        self.state.pending_lift = None;
        if self.state.height != Some(z) {
            self.feed(self.climb_speed());
            let feed_word = self.feed_word();
            writeln!(self.out, "G1 Z{z:.3}{feed_word}")?;
            if let Some(height) = self.state.height {
                self.spend((height - z).abs() / self.climb_speed());
            }
            self.state.height = Some(z);
        }
        if pulled {
            self.unretract()?;
        }
        Ok(())
    }

    /// Travels to the start of a path and extrudes along it. `closed` says
    /// it is a loop, which a wipe carries on around; an open line is wiped
    /// back the way it came.
    fn path(
        &mut self,
        points: &[Point2],
        role: Role,
        flow: &Flow,
        sheltered: bool,
        closed: bool,
    ) -> io::Result<()> {
        self.path_parts(points, None, role, flow, sheltered, closed)
    }

    /// Fits the arcs of some layers ahead of laying them, every loop and
    /// line at once on as many threads as there are: fitting is most of
    /// the work of writing a curved part, and what is fitted to a path
    /// does not depend on when its turn comes. Whatever is not found
    /// here when it is wanted is fitted then.
    fn prefit(&mut self, parts: &[Layer<'_>]) {
        self.fits.clear();
        let mut loops: Vec<(&PrintSettings, &ExtrusionLoop)> = Vec::new();
        let mut lines: Vec<(&PrintSettings, &ExtrusionPath)> = Vec::new();
        for part in parts {
            let s = &self.all[part.filament];
            if !s.arc_fitting {
                continue;
            }
            // A loop whose width changes is fitted piece by piece as it
            // is laid.
            loops.extend(
                (part.loops.iter())
                    .filter(|wall| wall.widths.is_empty() && wall.polygon.points.len() >= 3)
                    .map(|wall| (s, wall)),
            );
            lines.extend(
                (part.support.iter().chain(part.paths))
                    .filter(|path| path.points.len() >= 3)
                    .map(|path| (s, path)),
            );
        }
        let loops = loops.par_iter().filter_map(|(s, wall)| {
            let turned = wall_turned(s, wall);
            let fitted = fit_closed(s, &wall.polygon.points, turned, wall.role)?;
            Some(((address(*wall), turned), fitted))
        });
        let lines = lines.par_iter().filter_map(|(s, path)| {
            Some(((address(*path), false), fit(s, &path.points, path.role)?))
        });
        self.fits = loops.chain(lines).collect();
    }

    /// The arcs in a line as it was made: fitted ahead with its layer,
    /// or now. None when arcs are not asked for, or it is too short for
    /// one.
    fn fit_line(&self, path: &ExtrusionPath) -> Option<arc::Fitted> {
        // "ZAA: a contoured path carries per-point Z, which an arc move
        // cannot express."
        if self.contouring() {
            return None;
        }
        match self.fits.get(&(address(path), false)) {
            Some(fitted) => Some(fitted.clone()),
            None => fit(self.settings, &path.points, path.role),
        }
    }

    /// A wall loop with its arcs, once round from `seam` and stopped
    /// short of it by the seam gap; `turned` lays it the other way round
    /// from how its points run. As in the reference, the arcs are fitted
    /// to the whole loop from its own first point (PrintObject.cpp
    /// `simplify_extrusion_path`) before it is opened at the seam
    /// (GCode.cpp `extrude_loop`), which cuts the arc the seam is on in
    /// two. None when arcs are not asked for or the gap leaves nothing.
    fn fit_loop(&self, wall: &ExtrusionLoop, turned: bool, seam: Point2) -> Option<arc::Fitted> {
        if self.contouring() {
            return None;
        }
        let mut fitted = match self.fits.get(&(address(wall), turned)) {
            Some(fitted) => fitted.clone(),
            None => fit_closed(self.settings, &wall.polygon.points, turned, wall.role)?,
        };
        fitted.start_at(seam);
        fitted.clip_end(arc::tolerance(gap_of(self.settings, wall)));
        (fitted.points.len() >= 2).then_some(fitted)
    }

    /// [`Self::path`], with whatever arcs fit the points when arcs are
    /// asked for.
    fn curved(
        &mut self,
        points: &[Point2],
        role: Role,
        flow: &Flow,
        sheltered: bool,
        closed: bool,
    ) -> io::Result<()> {
        // A piece of a contoured wall is laid as it is, neither fitted
        // nor thinned.
        if self.contouring() {
            return self.path(points, role, flow, sheltered, closed);
        }
        match fit(self.settings, points, role) {
            Some(fitted) => self.path_parts(
                &fitted.points,
                Some(&fitted.parts),
                role,
                flow,
                sheltered,
                closed,
            ),
            // With no arcs a piece is thinned by itself, as the
            // reference thins each path of a loop (LayerRegion.cpp
            // `simplify_loop`).
            None => {
                let points = simplify::piece(self.settings, points);
                self.path(&points, role, flow, sheltered, closed)
            }
        }
    }

    /// [`Self::path`] for a path that may have arcs in it: `parts` says
    /// how each stretch of `points` is laid, or is none for a path that
    /// is straight from point to point and was never asked about.
    fn path_parts(
        &mut self,
        points: &[Point2],
        parts: Option<&[arc::Part]>,
        role: Role,
        flow: &Flow,
        sheltered: bool,
        closed: bool,
    ) -> io::Result<()> {
        self.travel(points[0], sheltered, Some(role))?;
        self.lay_path(points, parts, role, flow, closed)
    }

    /// Extrudes along a path the nozzle is at the start of; the rest is
    /// as [`Self::path_parts`].
    fn lay_path(
        &mut self,
        points: &[Point2],
        parts: Option<&[arc::Part]>,
        role: Role,
        flow: &Flow,
        closed: bool,
    ) -> io::Result<()> {
        let s = self.settings;
        self.forget_motion();
        if !self.state.advance.held {
            self.state.advance.due = true;
            self.state.advance.average = None;
        }
        self.state.small_support = self.small_support_speed(role, points);
        self.state.inside = role == Role::InternalBridge;
        let motion = self.motion(role, flow, self.state.first_layer);
        // Bridges always get the overhang fan, and with no threshold set
        // so does every outer wall (GCode.cpp `overhang_fan_on_for_role`).
        let fan = s.overhang_fan.filter(|_| !self.state.first_layer);
        let cooled = fan.is_some_and(|fan| {
            matches!(
                role,
                Role::BridgeInfill | Role::InternalBridge | Role::OverhangPerimeter
            ) || (fan.at.is_none() && role == Role::ExternalPerimeter)
        });
        let is_wall = matches!(role, Role::ExternalPerimeter | Role::Perimeter);
        let key: Measured = (
            points[0],
            points[points.len() - 1],
            points.len(),
            role,
            flow.width.to_bits(),
        );
        // The same wall, met in the same order, on the layer's second pass.
        let known = self
            .measured
            .get(self.measured_used)
            .filter(|(known, _)| *known == key)
            .map(|(_, runs)| runs.clone());
        // Not on an object's first layer over a raft (GCode.cpp `_extrude`,
        // at `need_overhang_detection`): all of it would count as hanging.
        let below = self.below.is_some() && !self.first_over_raft(role);
        let measure = is_wall
            && below
            && (s.enable_overhang_speed || s.detect_overhang_wall || fan.is_some())
            // A bridge is slowed beside its anchors and over curled edges.
            // Its fan is on all along whatever is under it. So it is with a
            // wall that is laid over air from the outset
            // (`extra_perimeters_on_overhangs`).
            || matches!(
                role,
                Role::BridgeInfill | Role::InternalBridge | Role::OverhangPerimeter
            ) && below
                && s.enable_overhang_speed;
        self.interface_fan(Some(role))?;
        if known.is_none() && !measure {
            self.fan_over_air(cooled)?;
            match parts {
                Some(parts) => self.lay_parts(points, parts, role, flow, motion)?,
                None => {
                    for &point in &points[1..] {
                        self.extrude(point, role, flow, motion)?;
                    }
                }
            }
        } else {
            // A wall over air is a bridge.
            let bridge = s
                .over_air_flow(
                    flow,
                    (self.inner_walls.iter().copied())
                        .find(|inner| (inner.height - flow.height).abs() < 1e-6),
                    self.spiral_layer,
                    (self.part_height).is_some_and(|height| flow.height > height + 1e-4),
                )
                .map_err(|e| io::Error::other(e.to_string()))?;
            let mut over_air = self.motion(Role::OverhangPerimeter, &bridge, false);
            if let Some(limit) = self.fine_line_speed(role, flow) {
                over_air.speed = over_air.speed.min(limit);
            }
            // Laid over air from the outset it is that line already.
            let hung = if role == Role::OverhangPerimeter {
                flow
            } else {
                &bridge
            };
            let over_curve = (is_wall || role == Role::OverhangPerimeter)
                .then(|| self.curve_speed(hung))
                .flatten()
                .map(|speed| {
                    self.state.over_curve = Some(speed);
                    let mut motion = self.motion(Role::OverhangPerimeter, hung, false);
                    self.state.over_curve = None;
                    if let Some(limit) = self.fine_line_speed(role, flow) {
                        motion.speed = motion.speed.min(limit);
                    }
                    motion
                });
            let laid = Laid {
                role,
                flow,
                motion,
                bridge: &bridge,
                over_air,
                over_curve,
                on_support: self.motion(Role::OverSupportPerimeter, flow, false),
                cooled,
                fan: fan.is_some(),
                fan_at: fan.and_then(|fan| fan.at).map(|at| at as f32),
            };
            let runs = match known {
                Some(runs) => runs,
                None => {
                    let runs = self.measure(points, &laid);
                    // Anything kept from a pass that went another way is dropped.
                    self.measured.truncate(self.measured_used);
                    self.measured.push((key, runs.clone()));
                    runs
                }
            };
            self.measured_used += 1;
            // A wall that is over air on its way goes by its flow all round
            // (GCode.cpp `extrude_loop`, "calculate average mm3_per_mm").
            if self.state.advance.held && self.state.advance.whole && runs.len() > 1 {
                let (mut long, mut volume) = (0.0, 0.0);
                for run in &runs {
                    let length: f64 = (run.points.windows(2))
                        .map(|pair| distance(pair[0], pair[1]))
                        .sum();
                    let (role, flow, _) = laid.of(run);
                    long += length;
                    volume += length * self.laid_per_mm(role, flow);
                }
                if long > 0.0 {
                    self.state.advance.average = Some(volume / long);
                }
            }
            self.lay_runs(points, parts, &runs, &laid)?;
        }
        self.state.wipe_path = points.to_vec();
        if !closed {
            self.state.wipe_path.reverse();
        }
        self.state.wipe_heights = self.contour_profile();
        Ok(())
    }

    /// What of the layer beneath holds walls up, and how far beyond it a
    /// line's middle has to be for the line to hang clear, half the nozzle's
    /// width, where such walls are told apart (`detect_overhang_wall`) and
    /// there is a layer beneath: what [`overhang::stretches`] and
    /// [`overhang::Below::clear`] go by.
    pub(crate) fn clear_of(&self) -> Option<(&overhang::Below, f64)> {
        let s = self.settings;
        let below = self.held_by.as_ref().or(self.below.as_ref())?;
        (s.detect_overhang_wall
            && !self.state.first_layer
            && !self.first_over_raft(Role::Perimeter))
        .then_some((below, 0.5 * s.nozzle_diameter))
    }

    /// A wall measured against the layer beneath: cut into the stretches
    /// that rest on it and those that hang clear, and each measured
    /// along its length as a path of its own, as the reference has them
    /// (GCode.cpp `_extrude`, from `need_overhang_detection` to
    /// `variable_speed`).
    fn measure(&self, points: &[Point2], laid: &Laid<'_>) -> Vec<Run> {
        let s = self.settings;
        let bridge = matches!(laid.role, Role::BridgeInfill | Role::InternalBridge);
        // One laid over air from the outset is a wall over air whole.
        let whole = laid.role == Role::OverhangPerimeter;
        // The edges the layer beneath is expected to have curled up.
        let curled = (self.state.layer.checked_sub(1))
            .and_then(|beneath| self.curled.get(beneath))
            .filter(|_| s.slows_over_curls());
        let stretches = self.stretches(points, laid.role, laid.flow.width);
        let curves = |stretch: &overhang::Stretch| {
            laid.over_curve.is_some()
                && (stretch.clear || whole)
                && self.curves_over_air(&stretch.points, whole)
        };
        let Some(below) = self
            .below
            .as_ref()
            .filter(|_| s.enable_overhang_speed || laid.fan)
        else {
            return (stretches.into_iter())
                .map(|(stretch, _, landed)| Run {
                    curve: curves(&stretch),
                    points: stretch.points,
                    clear: stretch.clear,
                    landed,
                    readings: Vec::new(),
                    cooled: false,
                })
                .collect();
        };
        (stretches.into_iter())
            .map(|(stretch, known, landed)| {
                let mut run = Run {
                    curve: curves(&stretch),
                    points: stretch.points,
                    clear: stretch.clear,
                    landed,
                    readings: Vec::new(),
                    cooled: false,
                };
                // "it must never reach the overhang degree classification".
                // And a wall over air with a speed of its own "keeps it
                // along its whole length"; its fan is on all along.
                if landed || run.curve {
                    return run;
                }
                let (role, flow, motion) = laid.of(&run);
                // Not the speed of a small loop or of anything else the
                // wall is slowed by: that is `motion.speed`, which no step
                // exceeds.
                let reference = self.overhang_reference(role, flow);
                // A step set to nothing leaves the wall at its own speed.
                let step = |speed: FloatOrPercent| {
                    let speed = speed.resolve(reference);
                    (speed >= 0.5).then_some(speed)
                };
                let speeds = overhang::Speeds::new(
                    flow.width as f32,
                    reference,
                    [
                        None,
                        step(s.overhang_speeds[0]),
                        step(s.overhang_speeds[1]),
                        step(s.overhang_speeds[2]),
                        step(s.overhang_speeds[3]),
                        // With nothing under it at all a wall goes at
                        // the bridge's speed, or with
                        // `slowdown_for_curled_perimeters` at the last
                        // of the overhang speeds. A bridge is meant to
                        // have nothing under it, and always goes at its
                        // own (`overhang_fully_unsupported_speed`).
                        // A filament's own speed for it goes before both.
                        if role == Role::BridgeInfill {
                            Some(s.bridge_speed)
                        } else if s.unsupported_speed.is_some() {
                            s.unsupported_speed
                        } else if s.slowdown_for_curled_perimeters {
                            step(s.overhang_speeds[3])
                        } else {
                            Some(s.bridge_speed)
                        },
                    ],
                    motion.speed,
                );
                // An overhang wall is cooled whatever is under it, so
                // nothing along it turns on how much is.
                let fan_at = laid.fan_at.filter(|_| !run.clear && !bridge && !whole);
                let mut readings = overhang::Gauge {
                    below,
                    width: flow.width as f32,
                    speeds: &speeds,
                    fan_at,
                    shadow: self.shadow(role, flow),
                    inside: !bridge,
                    curled,
                    height: flow.height,
                }
                .readings(&run.points, known.as_deref());
                // "with the slowdown off the points only carry the
                // overhang fan transitions"
                if !s.enable_overhang_speed {
                    for reading in &mut readings {
                        reading.speed = motion.speed as f32;
                    }
                }
                if let Some(limit) = self.height_limit(role) {
                    for reading in &mut readings {
                        reading.speed = reading.speed.min(limit.speed as f32);
                    }
                }
                // An overhang's or a bridge's own speed may be above it.
                for reading in &mut readings {
                    reading.speed = reading.speed.min(s.fastest as f32);
                }
                // "Ignore small speed variations (under 1mm/sec)"
                let mut varies = readings
                    .iter()
                    .any(|reading| (f64::from(reading.speed) - motion.speed).abs() > 1.0);
                let mut cooled = false;
                if let (Some(at), Some(first)) = (fan_at, readings.first()) {
                    cooled = first.cover <= at;
                    varies |= readings
                        .windows(2)
                        .any(|pair| (pair[0].cover <= at) != (pair[1].cover <= at));
                }
                if !varies {
                    readings.clear();
                }
                run.readings = readings;
                run.cooled = cooled;
                run
            })
            .collect()
    }

    /// A path cut into the stretches that rest on the layer beneath, those
    /// that hang clear of it and those that hang but lie on support
    /// material (the last).
    fn stretches(
        &self,
        points: &[Point2],
        role: Role,
        width: f64,
    ) -> Vec<(overhang::Stretch, Option<Vec<f64>>, bool)> {
        let s = self.settings;
        // Each stretch with how far its points are from the outline
        // beneath, where cutting it has found that out already.
        let bridge = matches!(role, Role::BridgeInfill | Role::InternalBridge);
        // One laid over air from the outset is a wall over air whole.
        let whole = role == Role::OverhangPerimeter;
        // Nor does a curved top's wall, which rests on the body lowered
        // for it, count as over air for the layer beneath being empty.
        let curved = self.on_curve().is_some();
        let clear_of = self.clear_of().filter(|_| !bridge && !whole && !curved);
        let mut stretches: Vec<(overhang::Stretch, Option<Vec<f64>>, bool)> = match clear_of {
            Some((below, by)) => {
                let mut cut = overhang::stretches_measured(below, by, points);
                overhang::unhook(&mut cut, s.resolution);
                // Measured against what the speeds do not go by.
                let whole = self.held_by.is_none();
                (cut.into_iter())
                    .map(|(stretch, known)| (stretch, whole.then_some(known), false))
                    .collect()
            }
            None => vec![(
                overhang::Stretch {
                    points: points.to_vec(),
                    clear: false,
                },
                None,
                false,
            )],
        };
        // What hangs clear but comes to lie on support material is laid as
        // the wall it is part of.
        if let (Some(ground), Some((below, _)), true) =
            (&self.ground, clear_of, s.over_support_surfaces)
        {
            stretches = (stretches.into_iter())
                .flat_map(|(stretch, known, landed)| {
                    if !stretch.clear {
                        return vec![(stretch, known, landed)];
                    }
                    let parts = ground.split(below, &stretch.points, width, s.bridges_left_out);
                    if let [(_, false)] = parts[..] {
                        return vec![(stretch, known, false)];
                    }
                    (parts.into_iter())
                        .map(|(points, landed)| {
                            let clear = !landed;
                            (overhang::Stretch { points, clear }, None, landed)
                        })
                        .collect()
                })
                .collect();
        }
        stretches
    }

    /// How fast a wall over air that is no straight line goes, where that
    /// is set (GCode.cpp `path_speed`, `overhang_totally_speed`): at most
    /// the speed the overhang speeds are shares of, and with
    /// `slowdown_for_curled_perimeters` at most the last of those. A
    /// filament's own speed for such walls goes before it (PrintConfig.cpp
    /// `overhang_curve_speed`).
    fn curve_speed(&self, flow: &Flow) -> Option<f64> {
        let s = self.settings;
        let asked = s.curve_speed.filter(|_| s.unsupported_speed.is_none())?;
        let reference = self.overhang_reference(Role::OverhangPerimeter, flow);
        let speed = asked.resolve(reference).min(reference);
        let last = s.overhang_speeds[3].resolve(reference);
        let speed = if s.slowdown_for_curled_perimeters && last >= 0.5 {
            speed.min(last)
        } else {
            speed
        };
        (speed > 0.0).then_some(speed)
    }

    /// The speed the overhang speeds are shares of: the wall's own
    /// setting, the inner walls' for a stretch over air, held to what the
    /// hot end can melt and on a scarf to the scarf's (GCode.cpp
    /// `overhang_ref_speed`).
    fn overhang_reference(&self, role: Role, flow: &Flow) -> f64 {
        let s = self.settings;
        let own = if role == Role::ExternalPerimeter {
            self.outer_wall_speed()
        } else {
            s.inner_wall_speed
        };
        let most = s.most_melted(flow);
        let melts = most / self.melted(role, flow);
        let reference = if most <= 0.0 {
            own
        } else if own == 0.0 {
            melts
        } else {
            own.min(melts)
        };
        let reference = reference.min(s.fastest);
        self.scarf_speed(reference, reference)
    }

    /// Whether a stretch of wall over air is part of one that is no
    /// straight line. A straight one is the edge of a bridge, held at both
    /// ends as the bridge is. Asked of the whole loop, before its seam, its
    /// scarf or a change of its width cuts an overhang in two
    /// (ExtrusionEntity.cpp `mark_fully_overhanging_curves`).
    ///
    /// Of an open line that is several lines of one width each, every one
    /// is asked by itself.
    fn curves_over_air(&self, points: &[Point2], whole: bool) -> bool {
        let Some(round) = &self.state.round else {
            return overhang::curves(points, false);
        };
        if whole {
            return true;
        }
        let marks = round.marks.get_or_init(|| {
            overhang::curved_stretches(
                (self
                    .stretches(&round.points, round.role, round.width)
                    .into_iter())
                .map(|(stretch, _, _)| stretch)
                .collect(),
            )
        });
        overhang::curved_at(marks, points)
    }

    /// How a line of `role` on this layer is held back for its height.
    fn height_limit(&self, role: Role) -> Option<height::Limit> {
        (self.settings.height_slowdown.as_ref())?.limit(role, self.state.z - self.z_offset)
    }

    /// How fast the travel in hand goes across, and up and down.
    fn travel_speed(&self) -> f64 {
        let own = match self.state.first_layer {
            true => self.settings.first_layer_travel_speed,
            false => self.settings.travel_speed,
        };
        self.limit.map_or(own, |limit| own.min(limit.speed))
    }

    fn climb_speed(&self) -> f64 {
        let own = match self.state.first_layer {
            true => self.settings.first_layer_z_speed,
            false => self.settings.z_speed,
        };
        self.limit.map_or(own, |limit| own.min(limit.speed))
    }

    /// How fast a spiral lift goes round, held to the travel in hand.
    fn spiral_speed(&self) -> f64 {
        let travel = self.travel_speed();
        (self.settings.spiral_speed).map_or(travel, |own| {
            self.limit.map_or(own, |limit| own.min(limit.speed))
        })
    }

    /// `speed`, or what a move `length` mm long that climbs or sinks by
    /// `rise` can be made at with the Z axis within its limit, in whole
    /// mm/min and never over it (GCodeWriter.cpp `cap_speed_for_z`).
    fn held_to_z(&self, speed: f64, length: f64, rise: f64) -> f64 {
        match self.settings.z_limit {
            Some(limit) if rise != 0.0 && length > 0.0 => {
                let most = limit * length / rise.abs() * 60.0;
                speed.min((most + 1e-6).floor() / 60.0)
            }
            _ => speed,
        }
    }

    /// [`Self::held_to_z`] of a straight move between two places of the
    /// file, as they are written: a step of 17.4 um is one of 18 um there
    /// now and again (`xyz_travel_speed`).
    fn climbing(&self, from: [f64; 3], to: [f64; 3], speed: f64) -> f64 {
        let [x, y, z] = std::array::from_fn(|axis| thousandths(to[axis]) - thousandths(from[axis]));
        self.held_to_z(speed, x.hypot(y).hypot(z), z)
    }

    /// The speed of what lies on support material: at 0 the outer wall's.
    fn over_support_speed(&self) -> f64 {
        if self.settings.over_support_speed > 0.0 {
            self.settings.over_support_speed
        } else {
            self.outer_wall_speed()
        }
    }

    /// How much further out over the layer beneath an inner wall is
    /// graded, in mm, to slow and cool it with the overhang laid against
    /// it (GCode.cpp `_extrude`, "Overhang Shadow",
    /// `overhang_shadow_shift`): with the overhang slowdown on, for inner
    /// walls alone, and not where the outer wall is laid first, as then
    /// the overhang does not lean on it. 0 for none.
    fn shadow(&self, role: Role, flow: &Flow) -> f32 {
        let s = self.settings;
        match s.overhang_shadow {
            Some((ratio, reach))
                if s.enable_overhang_speed
                    && role == Role::Perimeter
                    && s.wall_order != WallOrder::OuterInner =>
            {
                // In single precision, as the reference has them.
                let ratio = (ratio / 100.0) as f32;
                let reach = (f64::from(flow.width as f32) * reach / 100.0) as f32;
                ratio * reach
            }
            _ => 0.0,
        }
    }

    /// Lays a measured wall stretch by stretch. As in the reference
    /// (GCode.cpp `_extrude`), a stretch laid one way throughout, at one
    /// speed to within 1 mm/s of its own and with the overhang fan
    /// either on all along or off, is laid along its own points and
    /// keeps its arcs; one whose speed or fan changes on the way is laid
    /// as straight moves between the points it was measured at.
    fn lay_runs(
        &mut self,
        points: &[Point2],
        parts: Option<&[arc::Part]>,
        runs: &[Run],
        laid: &Laid<'_>,
    ) -> io::Result<()> {
        for run in runs {
            self.forget_motion();
            let (role, flow, motion) = laid.of(run);
            if !run.readings.is_empty() {
                self.lay_readings(run, laid)?;
                continue;
            }
            // A wall on support is no overhang, nor an outer wall, which is
            // what the fan goes by with no threshold set.
            self.fan_over_air(if run.landed {
                false
            } else if run.clear {
                laid.fan
            } else {
                laid.cooled || run.cooled
            })?;
            // Part of a wall keeps the arcs of that stretch by itself:
            // the reference makes separate paths of the stretches
            // before it fits arcs to any.
            let fitted = match parts {
                Some(_) if runs.len() > 1 => fit(self.settings, &run.points, laid.role),
                _ => None,
            };
            match (parts, fitted) {
                (Some(parts), _) if runs.len() == 1 => {
                    self.lay_parts(points, parts, role, flow, motion)?;
                }
                (_, Some(fitted)) => {
                    self.lay_parts(&fitted.points, &fitted.parts, role, flow, motion)?;
                }
                _ => {
                    for &point in &run.points[1..] {
                        self.extrude(point, role, flow, motion)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// A stretch of wall whose speed or fan changes on the way, one
    /// straight move to each point it was measured at (GCode.cpp
    /// `_extrude`, the branch taken with `variable_speed`).
    fn lay_readings(&mut self, run: &Run, laid: &Laid<'_>) -> io::Result<()> {
        let (role, flow, motion) = laid.of(run);
        let readings = &run.readings;
        // In mm/min, as the reference compares them.
        let own = motion.speed * 60.0;
        let mut set = f64::from(readings[0].speed) * 60.0;
        let mut fan_before = laid.fan_on(run.clear, readings[0].cover);
        for index in 1..readings.len() {
            // A point's cover is that of the line leaving it, so the fan
            // is on over a line that is itself short of support and
            // followed by another that is, or that ends the path so.
            let fan_now = laid.fan_on(run.clear, readings[index].cover);
            let fan = fan_before && fan_now;
            fan_before = fan_now;
            let to = readings[index].at;
            // "if (line_length < EPSILON) continue": a move that comes
            // to nothing as it is written goes with the next.
            let written = |point: Point2| {
                (
                    (unscaled(point.x) * 1000.0).round(),
                    (unscaled(point.y) * 1000.0).round(),
                )
            };
            if self.state.position.map(written) == Some(written(to)) {
                continue;
            }
            // "Ignore small speed variations - emit speed change if the
            // delta between current and new is greater than 60mm/min /
            // 1mm/sec. Reset speed to F if delta to F is less than
            // 1mm/sec". The line goes at the speed of the point it
            // leaves.
            //
            // A move within 1 mm/s of the wall's own speed goes at that
            // speed at once, F asked first, as in the reference since
            // aceRage/EdgeSlicer#964 (GCode.cpp `_extrude`). Before it the
            // reference asked the two the other way round, so the first
            // move back at full speed after an overhang was written at the
            // whole number of mm/s the measuring rounds to (F9720 for a
            // wall at 162.36 mm/s) and only the one after it at the wall's
            // own (F9741.893), or none if the path ended there.
            let wanted = f64::from(readings[index - 1].speed) * 60.0;
            if (own - wanted).abs() <= 60.0 {
                set = own;
            } else if (set - wanted).abs() > 60.0 {
                set = wanted;
            }
            // A wall's own speed as it is (GCode.cpp `_extrude`,
            // `F = speed * 60`).
            let speed = if set == own { motion.speed } else { set / 60.0 };
            self.fan_over_air(fan)?;
            let slowed = set < own - 60.0;
            self.extrude(
                to,
                role,
                flow,
                Motion {
                    speed,
                    slowed,
                    ..motion
                },
            )?;
        }
        Ok(())
    }

    /// Extrudes along a path stretch by stretch: straight from point to
    /// point, or round an arc (GCode.cpp `_extrude`, "generate gcode from
    /// arc fitting data").
    fn lay_parts(
        &mut self,
        points: &[Point2],
        parts: &[arc::Part],
        role: Role,
        flow: &Flow,
        motion: Motion,
    ) -> io::Result<()> {
        let pairs = || (points.windows(2)).filter(|pair| distance(pair[0], pair[1]) >= 1e-4);
        if self.ramp.is_some() {
            let long = pairs().map(|pair| distance(pair[0], pair[1])).sum();
            if self.ramp_cuts(long) {
                for pair in pairs() {
                    self.extrude(pair[1], role, flow, motion)?;
                }
                return Ok(());
            }
        }
        for part in parts {
            match &part.kind {
                arc::Kind::Line => {
                    for pair in points[part.start..=part.end].windows(2) {
                        // A move of next to no length is left out, as
                        // the reference leaves it out; cutting a loop at
                        // its seam can leave one.
                        if distance(pair[0], pair[1]) >= 1e-4 {
                            self.extrude(pair[1], role, flow, motion)?;
                        }
                    }
                }
                arc::Kind::Arc(arc) => {
                    // An arc past the layer's farthest point stops there
                    // for the photo. The reference counts an arc by its
                    // end only (`compute_farthest_point`), so the photo
                    // of a round part can fall on its near side.
                    let parted = self
                        .state
                        .farthest
                        .filter(|_| self.on_photo_nozzle())
                        .and_then(|far| arc.parted_by(far, arc::tolerance(PHOTO_REACH)));
                    if let Some((head, tail)) = parted {
                        self.lay(head.end, Some(&head), role, flow, motion)?;
                        self.lay(tail.end, Some(&tail), role, flow, motion)?;
                    } else {
                        self.lay(arc.end, Some(arc), role, flow, motion)?;
                    }
                }
            }
        }
        self.ramp_goes_on();
        Ok(())
    }

    /// Index of the candidate with a point closest to the nozzle; the first
    /// when the nozzle has not been anywhere yet.
    fn nearest<P: Iterator<Item = Point2>>(&self, candidates: impl Iterator<Item = P>) -> usize {
        let Some(at) = self.state.position else {
            return 0;
        };
        candidates
            .map(|points| {
                points
                    .map(|point| distance(at, point))
                    .fold(f64::INFINITY, f64::min)
            })
            .enumerate()
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map_or(0, |(index, _)| index)
    }

    /// Whether the layer is one of a raft's: supports below an object's
    /// first layer.
    fn of_a_raft(&self, parts: &[Layer<'_>]) -> bool {
        parts.iter().any(|part| !part.support.is_empty())
            && (self.settings.own_layers.iter()).any(|own| {
                own.raft > 0 && (own.tops.first()).is_some_and(|top| self.state.top < top - 1.5e-4)
            })
    }

    /// What number the layer has among its first object's own, from 0 and
    /// the raft's counted: the fans and layer times go by it (GCode.cpp
    /// `process_layer`, `layer.id()`). `index` is the one in the file, or
    /// of its copy, which has the prime tower's layer in the gap over a
    /// raft and those of the other objects besides.
    fn number(&self, index: usize) -> usize {
        let numbers = (self.settings.own_layers.iter()).filter_map(|own| {
            let at = own
                .tops
                .partition_point(|top| *top < self.state.top - 1.5e-4);
            let on = (own.tops.get(at)? - self.state.top).abs() <= 1.5e-4;
            // Below the first of its own the object has its raft's.
            Some((
                !on,
                if at == 0 {
                    index.min(own.raft)
                } else {
                    own.raft + at
                },
            ))
        });
        // An object that has the layer goes before one that has not.
        (numbers.min_by_key(|(off, _)| *off)).map_or(index, |(_, number)| number)
    }

    /// The number of the layer among its object's own, from 0, where the
    /// object stands on a raft; none on the raft's layers and without one.
    fn over_raft(&self) -> Option<usize> {
        // Layers of several objects are laid together where their tops
        // are within libslic3r's `EPSILON`.
        (self.settings.over_raft.iter())
            .filter_map(|tops| {
                let at = tops.partition_point(|top| *top < self.state.top - 1.5e-4);
                ((tops.get(at)? - self.state.top).abs() <= 1.5e-4).then_some(at)
            })
            .min()
    }

    /// Whether the line is of an object's first layer over its raft, which
    /// is laid with the care of a first layer (GCode.cpp
    /// `object_layer_over_raft`); supports beside it are not.
    fn first_over_raft(&self, role: Role) -> bool {
        !self.settings.over_raft.is_empty()
            && !matches!(
                role,
                Role::Support
                    | Role::SupportInterface
                    | Role::SupportIroning
                    | Role::Skirt
                    | Role::Brim
                    | Role::PrimeTower
                    | Role::PrimeLine
            )
            && self.over_raft() == Some(0)
    }

    /// Speed and acceleration for a line. The speed is held to what the hot
    /// end can melt.
    fn motion(&self, role: Role, flow: &Flow, first_layer: bool) -> Motion {
        let s = self.settings;
        // The reference keeps the acceleration over a raft the layer's
        // usual one: what read `first_layer_acceleration_over_raft` there
        // is switched off.
        let on_bed = first_layer;
        let first_layer = first_layer || self.first_over_raft(role);
        let is_wall = matches!(role, Role::ExternalPerimeter | Role::Perimeter);
        let wanted = match role {
            // As WipeTower2.cpp has it; a fresh nozzle's first line goes
            // down at a third of the speed.
            Role::PrimeTower | Role::PrimeLine => {
                let usual = if first_layer || (role == Role::PrimeTower && self.state.tower_first) {
                    s.initial_layer_speed
                } else {
                    // The wall and the loops along it go as walls do, what
                    // is purged and what fills the tower as fill does
                    // (WipeTower2.cpp `finish_layer`, `m_perimeter_speed`
                    // and `m_infill_speed`). Here it is the speed of the
                    // tool that lays them; the reference reads one tool's
                    // for the whole tower. Bambu's tower knows no wall's.
                    let like = if self.state.tower_wall && !s.bambu_tower {
                        s.inner_wall_speed
                    } else {
                        s.sparse_infill_speed
                    };
                    s.wipe_tower_max_purge_speed.min(like)
                };
                if let Some(speed) = self.state.last_loop {
                    speed
                } else if role == Role::PrimeLine {
                    0.33 * usual
                } else {
                    usual
                }
            }
            // As GCode.cpp `_extrude`: the skirt's own speed wins when set.
            Role::Skirt if s.skirt_speed > 0.0 => s.skirt_speed,
            // On the first layer supports go down as carefully as walls
            // (GCode.cpp `_extrude`, where EdgeSlicer departs from Orca).
            _ if first_layer
                && (is_wall
                    || matches!(role, Role::Brim | Role::Support | Role::SupportInterface)) =>
            {
                s.initial_layer_speed
            }
            // Ironing is slow because that is how it smooths, so it is
            // never laid faster than its own speed, and on the first
            // layer no faster than that layer's fill either, as the
            // reference does since aceRage/EdgeSlicer#948 (GCode.cpp
            // `_extrude`). Before it the reference ironed a first layer
            // at `initial_layer_infill_speed`, 105 mm/s with the U1's
            // presets where ironing is set to 30.
            Role::Ironing if first_layer && s.initial_layer_infill_speed > 0.0 => {
                s.ironing_speed.min(s.initial_layer_infill_speed)
            }
            Role::Ironing => s.ironing_speed,
            // The same for the tops of supports, whose own speed wins where
            // one is set (GCode.cpp `extrude_support`).
            Role::SupportIroning => {
                let own = match s.support_ironing_speed > 0.0 {
                    true => s.support_ironing_speed,
                    false => s.ironing_speed,
                };
                match first_layer && s.initial_layer_infill_speed > 0.0 {
                    true => own.min(s.initial_layer_infill_speed),
                    false => own,
                }
            }
            _ if first_layer => s.initial_layer_infill_speed,
            Role::ExternalPerimeter => self.wall_speed(self.outer_wall_speed()),
            Role::Perimeter => self.wall_speed(s.inner_wall_speed),
            Role::SparseInfill => s.sparse_infill_speed,
            // A bottom that lies on supports or on another part is laid as
            // the first layer's fill is (GCode.cpp `_extrude`).
            Role::BottomSurface if s.initial_layer_infill_speed > 0.0 => {
                s.initial_layer_infill_speed
            }
            Role::SolidInfill | Role::BottomSurface => s.internal_solid_infill_speed,
            // "0 means match the walls around this feature" (GCode.cpp
            // `_extrude`, `over_support_speed`). A small loop's wall keeps
            // the small loop's speed.
            Role::BottomOverSupport => self.over_support_speed(),
            Role::OverSupportPerimeter => self.scarf_speed(
                (self.state.small_wall).unwrap_or_else(|| self.over_support_speed()),
                self.over_support_speed(),
            ),
            Role::TopSolidInfill => s.top_surface_speed,
            Role::BridgeInfill if self.state.waves => s.wave_bridge_speed.resolve(s.bridge_speed),
            Role::BridgeInfill | Role::OverhangPerimeter => {
                self.state.over_curve.unwrap_or(s.bridge_speed)
            }
            Role::InternalBridge => s.internal_bridge_speed.resolve(s.bridge_speed),
            Role::GapFill => s.gap_infill_speed,
            // A shield's loops above the first layer, whose own speed is not
            // set: `support_speed` is what `extrude_skirt` is given.
            Role::Skirt | Role::Brim => s.support_speed,
            Role::Support | Role::SupportInterface if self.state.small_support.is_some() => {
                self.state.small_support.unwrap_or_default()
            }
            Role::Support => s.support_speed,
            Role::SupportInterface => s.support_interface_speed,
        };
        let wanted = match role {
            Role::PrimeTower | Role::PrimeLine => wanted,
            Role::Skirt if s.skirt_speed > 0.0 => wanted,
            _ if first_layer => wanted,
            _ => self.slowed_down(role, wanted),
        };
        let most = s.most_melted(flow);
        let melts = (most > 0.0).then(|| most / self.melted(role, flow));
        // The least of both limits is what may not be passed on the way out
        // of the resonance band either. The reference leaves the band
        // upward past `fine_detail_speed`.
        let melts = match (melts, self.fine_line_speed(role, flow)) {
            (Some(melts), Some(limit)) => Some(melts.min(limit)),
            (melts, limit) => melts.or(limit),
        };
        // Nor what the filament is printed at at all; what primes a fresh
        // nozzle is not printed.
        let fastest = (role != Role::PrimeLine && s.fastest.is_finite()).then_some(s.fastest);
        let melts = match (melts, fastest) {
            (Some(melts), Some(fastest)) => Some(melts.min(fastest)),
            (melts, fastest) => melts.or(fastest),
        };
        let speed = melts.map_or(wanted, |melts| wanted.min(melts));
        let speed = match s.resonance_avoidance {
            Some(band) if role == Role::ExternalPerimeter => out_of_resonance(speed, band, melts),
            _ => speed,
        };
        let own = match role {
            _ if on_bed && s.initial_layer_acceleration > 0.0 => s.initial_layer_acceleration,
            // Anything laid over air, before its kind is looked at.
            Role::BridgeInfill | Role::InternalBridge | Role::OverhangPerimeter
                if s.bridge_acceleration.resolve(s.outer_wall_acceleration) > 0.0 =>
            {
                s.bridge_acceleration.resolve(s.outer_wall_acceleration)
            }
            // Not the solid fill's: only what is laid as that has it. A
            // bottom surface above the bed lies on a raft or on supports.
            Role::OverhangPerimeter
            | Role::InternalBridge
            | Role::BridgeInfill
            | Role::BottomSurface => s.default_acceleration,
            Role::ExternalPerimeter => s.outer_wall_acceleration,
            Role::Perimeter => s.inner_wall_acceleration,
            Role::TopSolidInfill => s.top_surface_acceleration,
            Role::SparseInfill => s.sparse_infill_acceleration.resolve(s.default_acceleration),
            Role::SolidInfill => s
                .internal_solid_infill_acceleration
                .resolve(s.default_acceleration),
            // The tower's own where it is set, on this tower too, though its
            // name is Bambu Studio's (GCode.cpp `append_tcr2`,
            // `tower_acceleration`, aceRage/EdgeSlicer#1113); never where
            // the printer's accelerations are left alone.
            Role::PrimeTower | Role::PrimeLine if s.default_acceleration > 0.0 => {
                s.prime_tower_acceleration
            }
            Role::OverSupportPerimeter
            | Role::BottomOverSupport
            | Role::Skirt
            | Role::Brim
            | Role::GapFill
            | Role::Ironing
            | Role::Support
            | Role::SupportInterface
            | Role::SupportIroning
            | Role::PrimeTower
            | Role::PrimeLine => s.default_acceleration,
        };
        // With no acceleration for the whole print the printer keeps its own
        // throughout (GCode.cpp `_extrude`, the block under
        // `default_acceleration`).
        let own = if own > 0.0 && s.default_acceleration > 0.0 {
            own
        } else {
            s.default_acceleration
        };
        // The height slowdown last of all, over the first layer's speeds
        // and what the hot end melts.
        match self.height_limit(role) {
            Some(limit) => Motion {
                speed: speed.min(limit.speed),
                acceleration: own.min(limit.acceleration),
                slowed: false,
            },
            None => Motion {
                speed,
                acceleration: own,
                slowed: false,
            },
        }
    }

    /// How fast a wall that `fine_detail` made narrower than the narrowest
    /// line there is without it may go at most (GCode.cpp `_extrude`,
    /// `fine_detail_speed`); none for any other line.
    ///
    /// A wall over air goes by the line it is part of ([`Self::lay_path`]).
    /// The reference measures the thread itself, which comes out narrower
    /// than a wall's line however wide the wall is (0.40 mm for 0.43 with a
    /// 0.4 nozzle), so that there every wall over air is held to this speed.
    fn fine_line_speed(&self, role: Role, flow: &Flow) -> Option<f64> {
        let (spacing, speed) = self.settings.fine_detail?;
        let wall = matches!(
            role,
            Role::ExternalPerimeter | Role::Perimeter | Role::OverSupportPerimeter
        );
        let usual = spacing + flow.height * (1.0 - 0.25 * std::f64::consts::PI);
        (wall && flow.width < usual - 1e-4).then_some(speed)
    }

    /// The speed of a support line no longer than a circle of
    /// `small_support_perimeter_threshold` (GCode.cpp `extrude_support`,
    /// `speed_for_path`): `small_support_perimeter_speed`, a percentage of
    /// the support's or the interface's own, and at nothing half of it.
    fn small_support_speed(&self, role: Role, points: &[Point2]) -> Option<f64> {
        let s = self.settings;
        let own = match role {
            Role::Support => s.support_speed,
            Role::SupportInterface => s.support_interface_speed,
            _ => return None,
        };
        let threshold = s.small_support_perimeter_threshold;
        if threshold <= 0.0 {
            return None;
        }
        let length: f64 = points
            .windows(2)
            .map(|pair| distance(pair[0], pair[1]))
            .sum();
        if length > threshold * std::f64::consts::TAU {
            return None;
        }
        let speed = match s.small_support_perimeter_speed {
            FloatOrPercent::Value(0.0) | FloatOrPercent::Percent(0.0) => 0.5 * own,
            share => share.resolve(own),
        };
        (speed > 0.0).then_some(speed)
    }

    /// A speed on the layers `slow_down_layers` covers: no more than the
    /// first layer's speed (the walls', or the fill's for the rest) part
    /// of the way to its own, as far along as the layer is (GCode.cpp
    /// `_extrude`, l.13481; above a raft from the first layer on it).
    fn slowed_down(&self, role: Role, speed: f64) -> f64 {
        let s = self.settings;
        let above = if !s.over_raft.is_empty() {
            let Some(above) = self.over_raft() else {
                return speed;
            };
            above
        } else {
            self.object_layer
                .map_or(self.state.layer, |(number, _)| number)
        };
        if s.slow_down_layers <= 1 || above == 0 || above >= s.slow_down_layers {
            return speed;
        }
        let perimeter = matches!(
            role,
            Role::ExternalPerimeter
                | Role::Perimeter
                | Role::OverhangPerimeter
                | Role::OverSupportPerimeter
        );
        let first = if perimeter {
            s.initial_layer_speed
        } else {
            s.initial_layer_infill_speed
        };
        if first < speed {
            let share = above as f64 / s.slow_down_layers as f64;
            // `Slic3r::lerp`, in its order.
            speed.min((1.0 - share) * first + share * speed)
        } else {
            speed
        }
    }

    /// What a line lays per mm where the hot end's limit is worked out,
    /// in mm³: its own cross-section with the flow ratios it is laid
    /// with, the filament's, the print's and its kind's (GCode.cpp
    /// `_extrude`, `_mm3_per_mm`, which the speed is capped by), or on a
    /// scarf the scarf's. The prime tower's lines are not laid by
    /// `_extrude` in the reference, and keep their cross-section alone.
    fn melted(&self, role: Role, flow: &Flow) -> f64 {
        let share = match role {
            Role::TopSolidInfill
            | Role::BottomSurface
            | Role::BottomOverSupport
            | Role::InternalBridge
            | Role::Brim => 1.0,
            _ => self.scarf_flow(),
        };
        self.laid_per_mm(role, flow) * share
    }

    /// [`Self::melted`] off the slope of a scarf.
    fn laid_per_mm(&self, role: Role, flow: &Flow) -> f64 {
        let s = self.settings;
        let share = match role {
            Role::PrimeTower | Role::PrimeLine => return flow.mm3_per_mm(),
            Role::TopSolidInfill => s.top_solid_infill_flow_ratio,
            Role::BottomSurface => s.bottom_solid_infill_flow_ratio,
            Role::BottomOverSupport => s.over_support_flow,
            Role::OverSupportPerimeter => s.over_support_flow,
            Role::InternalBridge => s.internal_bridge_flow,
            Role::Brim => self.state.brim_flow.unwrap_or(s.brim_flow_ratio),
            _ => 1.0,
        };
        flow.mm3_per_mm()
            * s.filament_flow_ratio
            * s.print_flow_ratio
            * share
            * self.state.brick.flow
    }

    /// Leaves a mark before a line where the filament's pressure advance goes
    /// by speed and flow and one of them, or what is laid, is another from
    /// here on (GCode.cpp `_extrude`, "Dynamic PA"; read by `adaptive.rs`).
    /// The prime tower's lines are not `_extrude`'s and keep what is set.
    fn mark_advance(&mut self, role: Role, flow: &Flow, motion: Motion) {
        let Some(within) = (self.settings.adaptive_advance.as_ref()).map(|asked| asked.within)
        else {
            return;
        };
        let own = self.laid_per_mm(role, flow);
        if own <= 0.0 || matches!(role, Role::PrimeTower | Role::PrimeLine) {
            return;
        }
        let state = &mut self.state.advance;
        let ramped = std::mem::take(&mut state.ramped);
        let turned = state.role.replace(role) != Some(role);
        let due = std::mem::take(&mut state.due) || turned;
        let before = std::mem::replace(&mut state.line, (motion.speed, own));
        let over_air = role == Role::OverhangPerimeter;
        // The acceleration near an overhang begins or ends here, and the
        // wall goes on at the speed it has.
        if ramped && !due {
            let mark = adaptive::Mark {
                tool: self.state.tool,
                flow: state.average.filter(|_| !within).unwrap_or(own),
                acceleration: motion.acceleration.round(),
                bridge: over_air || role == Role::BridgeInfill,
                begins: false,
                slow: false,
            };
            self.out.extend_from_slice(mark.line().as_bytes());
        }
        if !due && (!within || before == state.line) {
            return;
        }
        let mark = adaptive::Mark {
            tool: self.state.tool,
            flow: state.average.filter(|_| due).unwrap_or(own),
            acceleration: motion.acceleration.round(),
            bridge: over_air || role == Role::BridgeInfill,
            begins: turned || !due,
            slow: if due {
                over_air
            } else {
                before.0 > motion.speed
            },
        };
        self.out.extend_from_slice(mark.line().as_bytes());
    }

    /// Tells the printer a new printing acceleration, if it is a change
    /// (GCodeWriter.cpp `set_print_acceleration`).
    fn accelerate(&mut self, acceleration: f64) -> io::Result<()> {
        self.set_acceleration(false, acceleration)
    }

    /// Tells the printer a new travel acceleration, if it is a change
    /// (GCodeWriter.cpp `set_travel_acceleration`): on Marlin 2,
    /// RepRapFirmware and Repetier one of its own, elsewhere the one
    /// acceleration there is.
    fn accelerate_travel(&mut self, acceleration: f64) -> io::Result<()> {
        self.set_acceleration(true, acceleration)
    }

    /// GCodeWriter.cpp `set_jerk_xy`, where the process sets jerks.
    fn set_jerk(&mut self, jerk: f64) {
        if let Some(jerks) = self.settings.jerks {
            let line = calib::jerk_line(
                jerk,
                &mut self.state.jerk,
                jerks.form,
                jerks.max,
                jerks.bambu,
                false,
            );
            self.out.extend_from_slice(line.as_bytes());
        }
    }

    /// The acceleration and the jerk a line or a travel goes with: on
    /// Klipper one `SET_VELOCITY_LIMIT` for both (GCodeWriter.cpp
    /// `set_accel_and_jerk`), elsewhere each as it is set alone (GCode.cpp
    /// `_extrude`, `travel_to`). Without jerks, the acceleration alone.
    fn accelerate_and_jerk(
        &mut self,
        travel: bool,
        acceleration: f64,
        jerk: f64,
    ) -> io::Result<()> {
        let s = self.settings;
        let Some(jerks) = s.jerks else {
            return self.set_acceleration(travel, acceleration);
        };
        if jerks.form != JerkForm::Klipper {
            self.set_acceleration(travel, acceleration)?;
            self.set_jerk(jerk);
            return Ok(());
        }
        let acceleration = if s.max_print_acceleration > 0.0 {
            acceleration.min(s.max_print_acceleration)
        } else {
            acceleration
        };
        let jerk = jerks.max.iter().fold(jerk, |jerk, limit| {
            if *limit > 0.0 && jerk > *limit {
                *limit
            } else {
                jerk
            }
        });
        let set_acceleration = acceleration > 0.0 && acceleration != self.state.acceleration;
        let set_jerk = jerk > 0.01 && (jerk - self.state.jerk).abs() >= 1e-4;
        if !set_acceleration && !set_jerk {
            return Ok(());
        }
        let mut line = String::from("SET_VELOCITY_LIMIT");
        if set_acceleration {
            let alone = s
                .acceleration_form
                .command(travel, acceleration, s.accel_to_decel_factor);
            line.push_str(
                alone
                    .trim_end()
                    .strip_prefix("SET_VELOCITY_LIMIT")
                    .unwrap_or_default(),
            );
            self.state.acceleration = acceleration;
        }
        if set_jerk {
            line.push_str(&format!(
                " SQUARE_CORNER_VELOCITY={}",
                calib::general(jerk, 6)
            ));
            self.state.jerk = jerk;
        }
        line.push('\n');
        self.out.extend_from_slice(line.as_bytes());
        Ok(())
    }

    /// GCodeWriter.cpp `set_acceleration_internal`: held to the machine's
    /// limit, then nothing for 0 or the value in force, which is kept
    /// apart for travel where the firmware has a travel acceleration.
    fn set_acceleration(&mut self, travel: bool, acceleration: f64) -> io::Result<()> {
        let s = self.settings;
        let limit = if travel {
            s.max_travel_acceleration
        } else {
            s.max_print_acceleration
        };
        let acceleration = if limit > 0.0 {
            acceleration.min(limit)
        } else {
            acceleration
        };
        let last = if travel && s.acceleration_form.separate_travel() {
            &mut self.state.travel_acceleration
        } else {
            &mut self.state.acceleration
        };
        if acceleration <= 0.0 || acceleration == *last {
            return Ok(());
        }
        *last = acceleration;
        let line = s
            .acceleration_form
            .command(travel, acceleration, s.accel_to_decel_factor);
        self.out.extend_from_slice(line.as_bytes());
        Ok(())
    }

    /// `sheltered` says the move may go unretracted however long it is,
    /// unless it leaves an outer wall, which always retracts. `role` is
    /// what the move is to, where it goes to a line.
    fn travel(&mut self, to: Point2, sheltered: bool, role: Option<Role>) -> io::Result<()> {
        // Towards a line slowed for its height the head is slowed too.
        self.limit = role.and_then(|role| self.height_limit(role));
        let gone = self.travel_there(to, sheltered, role);
        self.limit = None;
        gone
    }

    fn travel_there(&mut self, to: Point2, sheltered: bool, role: Option<Role>) -> io::Result<()> {
        if self.pass_travel(to)? || self.curved_travel(to)? {
            return Ok(());
        }
        let s = self.settings;
        self.forget_motion();
        let from = self.state.position;
        // Round the inside of the walls where the move would cross
        // them, and it is as long as the way round is.
        let mut way = self.way(to);
        let along = |from: Point2, way: &[Point2]| {
            let mut at = from;
            way.iter()
                .map(|&point| distance(std::mem::replace(&mut at, point), point))
                .sum::<f64>()
        };
        let length = from.map_or(f64::INFINITY, |from| along(from, &way));
        // The height the line it goes to is laid from: the layer's, or a
        // contoured line's own where it starts (`contour.rs`).
        let arrival = self.arrival_height(to);
        if length == 0.0 && self.state.height == Some(arrival) {
            self.state.routing.passed();
            return Ok(());
        }
        // Every travel goes at the travel acceleration, set before the
        // retraction and so the wipe too, but for a short one into an
        // outer wall or an overhang wall, which keeps that wall's, so
        // the nozzle does not slow down just before the wall it is about
        // to lay (GCode.cpp `travel_to`). On the first layer, the first
        // layer's. Short is shorter than `retraction_minimum_travel` in a
        // straight line.
        let straight = from.map_or(f64::INFINITY, |from| distance(from, to));
        let short = straight < s.retraction_minimum_travel;
        let to_wall = short
            && matches!(
                role,
                Some(Role::OverhangPerimeter | Role::ExternalPerimeter)
            );
        let acceleration = if s.default_acceleration <= 0.0 {
            0.0
        } else if self.state.first_layer {
            // Its travels' own, or else its lines'; with neither nothing
            // is set, and a travel keeps what the line before it had.
            if s.first_layer_travel_acceleration > 0.0 {
                s.first_layer_travel_acceleration.round()
            } else {
                s.initial_layer_acceleration
            }
        } else {
            let bridge = s.bridge_acceleration.resolve(s.outer_wall_acceleration);
            match role {
                Some(Role::OverhangPerimeter) if short => bridge,
                Some(Role::ExternalPerimeter) if short => s.outer_wall_acceleration,
                // To the nearest, as the line's own is: the reference cuts
                // it off, and a 4900 worked out a hair short is 4899 for
                // the travel and 4900 again for the line.
                _ => (self.limit).map_or(s.travel_acceleration, |limit| {
                    s.travel_acceleration.min(limit.acceleration.round())
                }),
            }
        };
        // The jerk alike: the first layer's travel jerk, or else its
        // own; the outer wall's into a wall, as its acceleration; else
        // the travel jerk (GCode.cpp `travel_to`).
        let jerk = match s.jerks {
            Some(jerks) if self.state.first_layer => {
                if jerks.first_layer_travel > 0.0 {
                    jerks.first_layer_travel
                } else {
                    jerks.initial_layer
                }
            }
            Some(jerks) if to_wall => jerks.outer_wall,
            // Bambu Lab's own printers are not told of the jerk.
            Some(jerks) => match self.limit.filter(|_| !s.bambu) {
                Some(limit) => jerks.travel.min(limit.speed),
                None => jerks.travel,
            },
            None => 0.0,
        };
        self.accelerate_and_jerk(true, acceleration, jerk)?;
        // Any wall but an inner one (GCode.cpp `needs_retraction`,
        // `leaving_external_perimeter`).
        let leaves_outer_wall = matches!(
            self.state.role,
            Some(Role::ExternalPerimeter | Role::OverhangPerimeter | Role::OverSupportPerimeter)
        );
        let exposed = !sheltered || leaves_outer_wall;
        // Off an outer wall any travel at all, where asked: a short one
        // drags its hot end inward (GCode.cpp `needs_retraction`,
        // `force_after_outer_wall`; Orca #16982).
        let off_wall = s.retract_after_outer_wall
            && !(s.calibration.as_ref()).is_some_and(|test| test.kind.bares_retraction())
            && length > 1e-4
            && leaves_outer_wall;
        let long = off_wall || length > s.retraction_minimum_travel && exposed;
        if long {
            let over = from.is_some_and(|from| self.over_hanging(from, way[0]));
            let waiting = self.state.pending_lift;
            self.retract(false)?;
            if over && waiting.is_none() && self.state.pending_lift == Some(Lift::Slope) {
                self.state.pending_lift = Some(self.lift_kind(true));
            }
            // A wipe moves the nozzle, and the way is found again from
            // where it ends (GCode.cpp `travel_to`), except for a move
            // that is to go straight, which stays so, as the reference
            // does since aceRage/EdgeSlicer#959 (`disabled_once`); before
            // it the reference had forgotten that by then and routed the
            // move after all.
            if self.state.position != from {
                way = self.way(to);
            }
        } else {
            // Nothing to wipe once the nozzle has moved off the line.
            self.state.wipe_path.clear();
        }
        // A copy's labels, after the retraction and before the move
        // (GCode.cpp `travel_to`).
        self.flush_labels()?;
        // A block that moved the head up or down may be dropped: the height
        // is named (GCodeWriter.hpp `take_object_block_z_left`).
        let height_left = std::mem::take(&mut self.state.blocks.height_left);
        self.state.routing.passed();
        // The lift is made over the first stretch of the way and the
        // rest is gone along at that height (GCode.cpp `travel_to`,
        // "lift the z to normal height at the beginning").
        let rest = way.split_off(1);
        let to = way[0];
        // A wipe moves the nozzle, so the travel is measured from where it ends.
        let from = self.state.position;
        let length = from.map_or(f64::INFINITY, |from| distance(from, to));
        let lift = self.state.pending_lift.take();
        let z = self.state.z;
        let top = match (lift, self.state.height) {
            // A tool change may have left it higher than a lift goes.
            (Some(_), height) => (z + self.state.pending_hop).max(height.unwrap_or(z)),
            // Already up from an earlier lift: stay there. Never down
            // on the way: a contoured line that ends lower than the next
            // starts goes up to it as it travels, and one that ends
            // higher comes down once there. Not as the reference, which
            // travels straight from the one height to the other
            // (GCode.cpp `travel_to` to `zaa_first_z`), and from a
            // contoured line to a flat one at the height it ended at,
            // down in the layer, before it puts it back ("reset Z after
            // contouring").
            (None, Some(height)) => height.max(arrival),
            (None, None) => z,
        };
        // From a place a template left the nozzle at, at a known height
        // (the timelapse): lifted before it goes anywhere, as the
        // reference's travel lifts first.
        if let (None, Some(height)) = (from, self.state.height)
            && top > height
        {
            self.feed(self.climb_speed());
            let feed_word = self.feed_word();
            writeln!(self.out, "G1 Z{top:.3}{feed_word}")?;
            self.spend((top - height) / self.climb_speed());
            // Timed from where the template left the head, where that is
            // known.
            let across = self.state.left_at.map_or(0.0, |[x, y]| {
                (self.gcode_x(to) - x).hypot(self.gcode_y(to) - y)
            });
            self.go(to, None, self.travel_speed(), across)?;
            self.state.height = Some(top);
            return Ok(());
        }
        // From where a change of tool left the head. One left as low as the
        // layer, by a plain tool command or a template that comes back down,
        // is lifted before it goes anywhere, as far as the retraction before
        // the change asked: the reference keeps that lift for this travel
        // (GCodeWriter.cpp `travel_to_xyz`, `m_to_lift`). One left higher
        // goes across as it is, where the reference lifts it once more; and
        // one left under the layer, with no lift asked for, comes up to it
        // first, where the reference goes across below.
        if let (None, None, Some(left)) = (from, self.state.height, self.state.changed_at) {
            let clear = top.max(z + self.state.lift_due);
            if left < clear - 1e-9 {
                self.feed(self.climb_speed());
                let feed_word = self.feed_word();
                writeln!(self.out, "G1 Z{clear:.3}{feed_word}")?;
                self.spend((clear - left) / self.climb_speed());
                self.go(to, None, self.travel_speed(), 0.0)?;
                self.state.height = Some(clear);
                return Ok(());
            }
        }
        let (Some(from), Some(height)) = (from, self.state.height) else {
            // The first move starts wherever the start G-code left the
            // nozzle, which is not known: across at that height, then to
            // this layer's, as the reference does.
            self.go(to, None, self.travel_speed(), 0.0)?;
            self.feed(self.climb_speed());
            let feed_word = self.feed_word();
            writeln!(self.out, "G1 Z{top:.3}{feed_word}")?;
            self.state.height = Some(top);
            return Ok(());
        };
        let rise = top - height;
        // A ramp climbs no faster than the Z axis can.
        let slanted = |to: Point2| {
            let from = [self.gcode_x(from), self.gcode_y(from), height];
            let to = [self.gcode_x(to), self.gcode_y(to), top];
            self.climbing(from, to, self.travel_speed())
        };
        if rise.abs() < 1e-9 {
            let named = height_left.then_some(top);
            self.go(to, named, self.travel_speed(), length)?;
        } else if rise < 0.0 {
            self.go(to, Some(top), slanted(to), length)?;
        } else {
            match lift {
                Some(Lift::Spiral) if self.spiral_fits(from, to, top - z) => {
                    self.spiral(from, to, top, height)?;
                    self.go(to, Some(top), self.travel_speed(), length)?;
                }
                Some(Lift::Normal | Lift::Spiral) => {
                    self.feed(self.climb_speed());
                    let feed_word = self.feed_word();
                    writeln!(self.out, "G1 Z{top:.3}{feed_word}")?;
                    self.spend(rise / self.climb_speed());
                    self.go(to, None, self.travel_speed(), length)?;
                }
                // A ramp along the start of the travel, as steep as
                // `travel_slope`; a travel too short for it climbs all the way.
                _ => {
                    let run = rise / s.travel_slope.to_radians().tan();
                    if run > 0.0 && run < length {
                        let share = run / length;
                        let ramp = Point2 {
                            x: from.x + ((to.x - from.x) as f64 * share).round() as i64,
                            y: from.y + ((to.y - from.y) as f64 * share).round() as i64,
                        };
                        self.go(ramp, Some(top), slanted(ramp), run)?;
                        self.go(to, Some(top), self.travel_speed(), length - run)?;
                    } else {
                        self.go(to, Some(top), slanted(to), length)?;
                    }
                }
            }
        }
        self.state.height = Some(top);
        let mut at = to;
        for point in rest {
            let length = distance(std::mem::replace(&mut at, point), point);
            self.go(point, None, self.travel_speed(), length)?;
        }
        Ok(())
    }

    /// The tags the file's readers know its parts by: Bambu Studio's on a
    /// Bambu Lab printer, which its firmware and Bambu Handy read, the
    /// others' anywhere else (GCodeProcessor.cpp `Reserved_Tags`,
    /// `Reserved_Tags_compatible`).
    fn tags(&self) -> &'static Tags {
        if self.settings.bambu {
            &BAMBU_TAGS
        } else {
            &TAGS
        }
    }

    /// A line's width, when it changes: `%g` on a Bambu Lab printer
    /// (GCode.cpp `_extrude`), to the thousandth elsewhere.
    fn width_tag(&mut self, width: f64) -> io::Result<()> {
        if self.settings.bambu {
            writeln!(self.out, "; LINE_WIDTH: {}", stream_double(width))
        } else {
            writeln!(self.out, ";WIDTH:{width:.3}")
        }
    }

    /// Where a point on the bed is written in the file: taken back by the
    /// tool's `extruder_offset` (GCode.cpp `point_to_gcode`).
    fn gcode_x(&self, point: Point2) -> f64 {
        unscaled(point.x) - self.settings.extruder_offset[0]
    }

    fn gcode_y(&self, point: Point2) -> f64 {
        unscaled(point.y) - self.settings.extruder_offset[1]
    }

    /// One move without extruding, to `to` and, if given, height `z`.
    /// `length` is how far that is across the bed, in mm.
    fn go(&mut self, to: Point2, z: Option<f64>, speed: f64, length: f64) -> io::Result<()> {
        self.feed(speed);
        let feed_word = self.feed_word();
        let [x, y] = [self.gcode_x(to), self.gcode_y(to)];
        decimals::word(&mut self.out, "G1 X", x, 3);
        decimals::word(&mut self.out, " Y", y, 3);
        if let Some(z) = z {
            decimals::word(&mut self.out, " Z", z, 3);
        }
        self.out.extend_from_slice(feed_word.as_bytes());
        self.out.push(b'\n');
        // The very first move has no known start, so it is not counted.
        if length.is_finite() {
            self.state.summary.travel_mm += length;
            self.spend(length / speed);
        }
        self.state.position = Some(to);
        self.state.left_at = None;
        Ok(())
    }

    /// Where the nozzle was in `state`, in the file's coordinates.
    fn starts_at(&self, state: &State) -> [f64; 3] {
        let [x, y] = match (state.left_at, state.position) {
            (Some(at), _) => at,
            (None, Some(at)) => [self.gcode_x(at), self.gcode_y(at)],
            (None, None) => [state.last_place[0], state.last_place[1]],
        };
        [x, y, state.height.unwrap_or(state.last_place[2])]
    }

    /// Notes where the layer's first line starts: one that begins with a
    /// change of filament is timed from there (`clock.rs`).
    fn starts_timing(&mut self) {
        if !self.extruding {
            self.extruding = true;
            if self.state.tool_changes != self.tool_changes_before {
                self.timed_from = self.out.len();
            }
        }
    }

    /// The speed an outer wall laid at `speed` is held at while the rest of
    /// the layer is slowed, if it is; one that is not is taken down as one
    /// that may be slowed.
    fn held_wall(&mut self, speed: f64) -> Option<f64> {
        self.settings.resonance_avoidance?;
        let tool = self.slowed_as();
        if let Some(Some((from, held))) = self.held_walls.get(tool)
            && speed > from - 1e-4
        {
            return Some(*held);
        }
        if !self.wall_speeds.contains(&(tool, speed)) {
            self.wall_speeds.push((tool, speed));
        }
        None
    }

    /// Whose lines the ones being laid are slowed with: the filament's in
    /// use, or their object's.
    fn slowed_as(&self) -> usize {
        (self.state.object_cooling).map_or(self.state.tool, |own| own.slows)
    }

    /// `speed` as far as the filament in use is slowed on this layer.
    fn slowed(&self, speed: f64) -> f64 {
        (self.slowdowns.get(self.slowed_as())).map_or(speed, |slowdown| slowdown.apply(speed))
    }

    /// Counts time that passes without extruding.
    fn spend(&mut self, seconds: f64) {
        self.state.summary.seconds += seconds;
    }

    /// Radius of a spiral lift of `hop` mm, as GCodeWriter::travel_to_xyz has it.
    fn spiral_radius(&self, hop: f64) -> f64 {
        hop / (TAU * self.settings.travel_slope.to_radians().atan())
    }

    /// Whether a spiral lift from `from` towards `to` stays over the bed.
    /// Without a known bed it is not risked.
    fn spiral_fits(&self, from: Point2, to: Point2, hop: f64) -> bool {
        let Some([min_x, min_y, max_x, max_y]) = self.settings.bed else {
            return false;
        };
        let length = distance(from, to);
        let radius = self.spiral_radius(hop);
        if length == 0.0 || !(radius.is_finite() && radius > 0.0) {
            return false;
        }
        // The circle's centre lies to the left of the way the travel heads.
        let x = unscaled(from.x) - unscaled(to.y - from.y) / length * radius;
        let y = unscaled(from.y) + unscaled(to.x - from.x) / length * radius;
        x - radius >= min_x && x + radius <= max_x && y - radius >= min_y && y + radius <= max_y
    }

    /// One turn of a rising circle, ending above where it started.
    fn spiral(&mut self, from: Point2, to: Point2, top: f64, height: f64) -> io::Result<()> {
        let s = self.settings;
        let base = self.state.z;
        let hop = top - base;
        let radius = self.spiral_radius(hop);
        let length = distance(from, to);
        let (dx, dy) = (
            unscaled(to.x - from.x) / length,
            unscaled(to.y - from.y) / length,
        );
        let (centre_x, centre_y) = (
            unscaled(from.x) - dy * radius,
            unscaled(from.y) + dx * radius,
        );
        // With arc fitting the turn is one counter-clockwise arc
        // (GCodeWriter.cpp `_spiral_travel_to_z`): it ends where it
        // starts, so it has no X or Y, and `P1` says it is a whole turn
        // to firmware that would otherwise take it for none. Its speed
        // is held to what the Z axis can climb at over the turn, the
        // radius being the one the three places of I and J give. A Bambu Lab
        // printer has it so without arc fitting too, as Bambu Studio does.
        if s.arc_fitting || s.bambu {
            let (i, j) = (thousandths(-dy * radius), thousandths(dx * radius));
            let around = TAU * i.hypot(j);
            let rise = thousandths(top) - thousandths(height);
            let speed = self.held_to_z(self.spiral_speed(), around.hypot(rise), rise);
            self.feed(speed);
            let feed_word = self.feed_word();
            writeln!(self.out, "G17\nG3 Z{top:.3} I{i:.3} J{j:.3} P1{feed_word}")?;
            self.state.summary.travel_mm += around;
            self.spend(around / speed);
            return Ok(());
        }
        // Enough segments to stay within `resolution` of the circle
        // (ArcWelder.hpp `arc_discretization_steps`), between 8 and 128.
        let steps = if s.resolution <= 0.0 {
            128
        } else if s.resolution >= radius {
            8
        } else {
            ((TAU / (2.0 * (1.0 - s.resolution / radius).acos())).ceil() as usize).clamp(8, 128)
        };
        let chord = 2.0 * radius * (PI / steps as f64).sin();
        let points: Vec<(Point2, f64)> = (1..=steps)
            .map(|step| {
                let turn = TAU * step as f64 / steps as f64;
                // Start from the centre towards the nozzle, turning to the left.
                let (arm_x, arm_y) = (dy * radius, -dx * radius);
                let point = if step == steps {
                    from
                } else {
                    Point2 {
                        x: scaled(centre_x + arm_x * turn.cos() - arm_y * turn.sin()),
                        y: scaled(centre_y + arm_x * turn.sin() + arm_y * turn.cos()),
                    }
                };
                (point, base + hop * step as f64 / steps as f64)
            })
            .collect();
        // All of it at what its steepest step can be climbed at, but for the
        // first after a layer change, which climbs the layer as well.
        let mut below = [self.gcode_x(from), self.gcode_y(from), height];
        let mut speeds = points.iter().map(|&(point, z)| {
            let at = [self.gcode_x(point), self.gcode_y(point), z];
            self.climbing(std::mem::replace(&mut below, at), at, self.spiral_speed())
        });
        let first = speeds.next().unwrap_or(f64::INFINITY);
        let rest = speeds.fold(f64::INFINITY, f64::min);
        let first_apart = height != base && first < rest;
        for (step, (point, z)) in points.into_iter().enumerate() {
            let speed = match step {
                0 if first_apart => first,
                _ if first_apart => rest,
                _ => first.min(rest),
            };
            self.go(point, Some(z), speed, chord)?;
        }
        Ok(())
    }

    fn extrude(&mut self, to: Point2, role: Role, flow: &Flow, motion: Motion) -> io::Result<()> {
        self.lay(to, None, role, flow, motion)
    }

    /// One extruding move to `to`: straight, or round `turn`, an arc
    /// that starts where the nozzle is and ends there.
    fn lay_move(
        &mut self,
        to: Point2,
        turn: Option<&arc::Arc>,
        role: Role,
        flow: &Flow,
        motion: Motion,
    ) -> io::Result<()> {
        let s = self.settings;
        let from = self
            .state
            .position
            .expect("a travel always comes before extruding");
        let length = match turn {
            Some(arc) => {
                // An arc of next to no length is left out, as in the
                // reference (GCode.cpp `_extrude`, `arc_length < EPSILON`).
                if arc.length_mm() < 1e-4 {
                    return Ok(());
                }
                // Its bulge has to be over the bed as well as its ends.
                if let Some([min_x, min_y, max_x, max_y]) = s.bed {
                    let [a, b, c, d] = arc.bounds().map(|units| units / edge_geom::UNITS_PER_MM);
                    if a < min_x || b < min_y || c > max_x || d > max_y {
                        self.off_bed.get_or_insert([a, b, c, d]);
                    }
                }
                arc.length_mm()
            }
            None => distance(from, to),
        };
        if length == 0.0 {
            return Ok(());
        }
        self.contour_role(role);
        self.prime()?;
        // The line's acceleration before its kind is said, once the
        // filament is forward (GCode.cpp `_extrude`: `unretract`, then
        // `set_accel_and_jerk` or `set_print_acceleration`, then the
        // role and width tags).
        let jerk = (s.jerks).map_or(0.0, |jerks| jerks.of_line(role, self.state.first_layer));
        let jerk = match self.height_limit(role).filter(|_| !s.bambu) {
            Some(limit) => jerk.min(limit.speed),
            None => jerk,
        };
        self.accelerate_and_jerk(false, motion.acceleration, jerk)?;
        // By what is in force now, the machine's limit applied; none is
        // known where the accelerations are the printer's own.
        if let (Role::SparseInfill, Some(pattern)) = (role, s.short_turns)
            && motion.acceleration > 0.0
        {
            let in_force = self.state.acceleration;
            self.state.summary.vibrates.note(pattern, in_force);
        }
        self.change_role(role).map_err(io::Error::other)?;
        if self.state.role != Some(role) {
            // Two roles may go by one name, which is then said once.
            if self.state.role.map(role_name) != Some(role_name(role)) {
                writeln!(self.out, "{}{}", self.tags().feature, role_name(role))?;
            }
            self.state.role = Some(role);
        }
        if self.state.width != flow.width {
            self.width_tag(flow.width)?;
            self.state.width = flow.width;
        }
        if (s.own_heights || s.line_heights || self.state.height_of_tower)
            && (self.state.height_tag - flow.height).abs() > 1e-4
        {
            let tag = if s.bambu {
                "; LAYER_HEIGHT: "
            } else {
                ";HEIGHT:"
            };
            writeln!(self.out, "{tag}{}", stream_double(flow.height))?;
            self.state.height_tag = flow.height;
        }
        // The reference does not mark the prime tower's lines as lines.
        if !matches!(role, Role::PrimeTower | Role::PrimeLine) {
            self.starts_timing();
        }
        // On a scarf seam the move climbs as it goes, and lays a share
        // of the line (`scarf.rs`).
        let sloping = self.slope_on(length);
        let share = match role {
            Role::TopSolidInfill => s.top_solid_infill_flow_ratio,
            Role::BottomSurface => s.bottom_solid_infill_flow_ratio,
            Role::BottomOverSupport => s.over_support_flow,
            Role::OverSupportPerimeter => {
                s.over_support_flow * sloping.as_ref().map_or(1.0, |sloping| sloping.flow)
            }
            Role::InternalBridge => s.internal_bridge_flow,
            Role::Brim => self.state.brim_flow.unwrap_or(s.brim_flow_ratio),
            _ => sloping.as_ref().map_or(1.0, |sloping| sloping.flow),
        };
        // On a line contoured in height the move climbs or falls as it
        // goes, lays as much as the line is tall, and may be slowed for
        // it (`contour.rs`).
        // The prime tower's lines are laid at their own cross-section:
        // the reference's tower writer works out their plastic itself
        // and no flow ratio comes into it (WipeTower2.cpp
        // `extrusion_flow`, WipeTower.cpp likewise).
        let ratios = if matches!(role, Role::PrimeTower | Role::PrimeLine) {
            1.0
        } else {
            s.filament_flow_ratio * s.print_flow_ratio
        };
        let share = share * self.state.brick.flow;
        let laid = flow.mm3_per_mm() * ratios * share;
        let contoured = self.contour_on((from, to), role, flow, motion.speed, length, laid);
        let moved = match (&sloping, &contoured) {
            (Some(sloping), _) => sloping.length,
            (None, Some(contoured)) => contoured.length,
            (None, None) => length,
        };
        let own = contoured
            .as_ref()
            .and_then(|contoured| contoured.speed)
            .unwrap_or(motion.speed);
        // Every move of a curved top's line moves the head up or down too,
        // which it does far slower than across (GCode.cpp `_extrude`,
        // `curved_tops_speed_cap`).
        let own = (contoured.as_ref())
            .and_then(|contoured| contoured.most)
            .map_or(own, |most| own.min(most));
        // What a layer slowed to cool leaves at its speed, its time
        // counted: the outer wall where asked, a compensated circle's
        // wall, and the prime tower, whose lines the reference writes
        // without the marks that make a line adjustable (WipeTower2.cpp
        // writes them itself, not GCode.cpp `_extrude`, and
        // CoolingBuffer.cpp slows only what is marked
        // `;_EXTRUDE_SET_SPEED`).
        let held = role == Role::ExternalPerimeter && s.dont_slow_down_outer_wall
            || matches!(role, Role::PrimeTower | Role::PrimeLine)
            || self.circle_wall_held(role);
        let (own, held) = if role == Role::ExternalPerimeter && !held && contoured.is_none() {
            self.held_wall(own)
                .map_or((own, false), |speed| (speed, true))
        } else {
            (own, held)
        };
        let short = s.small_area.as_ref().filter(|_| self.state.short_lines);
        let share = share
            * short.map_or(1.0, |model| model.share(length))
            * contoured.as_ref().map_or(1.0, |contoured| contoured.flow);
        let volume = length * flow.mm3_per_mm() * ratios * share;
        let feed = volume / self.filament_area;
        let scaled = contoured.as_ref().is_some_and(|c| c.speed.is_some());
        let speed = match self.factor {
            _ if held => own,
            // A layer brought to one time is retimed by its inner lines, and
            // slowed no other way.
            Some(factor) => {
                let reach = (even::inner(role) && !motion.slowed && !scaled)
                    .then(|| {
                        let melts = s.melted_at(flow.height);
                        let most = [melts, s.fastest];
                        // Whatever the object's own.
                        let least = self.all[self.state.tool].slow_down_min_speed;
                        even::Reach::of(own, volume / length, most, least)
                    })
                    .flatten();
                self.reaches.push(reach);
                reach.map_or(own, |reach| reach.at(own, factor))
            }
            None if scaled => (self.slowdowns.get(self.slowed_as()))
                .map_or(own, |slowdown| slowdown.apply_scaled(own)),
            None => self.slowed(own),
        };
        self.mark_advance(role, flow, motion);
        self.feed(speed);
        if !held {
            if scaled {
                self.scaled.push(self.free.len());
            }
            self.free.push(self.out.len());
        }
        let mut feed_word = self.feed_word();
        if self.smoother.is_some() && !matches!(role, Role::PrimeTower | Role::PrimeLine) {
            feed_word.push_str(&smoothing::mark(role, self.state.tool, held));
        }
        // GCodeWriter.cpp `extrude_arc_to_xy`: G3 goes round
        // counter-clockwise and G2 clockwise.
        self.out.extend_from_slice(match &turn {
            Some(arc) if arc.ccw => b"G3",
            Some(_) => b"G2",
            None => b"G1",
        });
        let [x, y] = [self.gcode_x(to), self.gcode_y(to)];
        decimals::word(&mut self.out, " X", x, 3);
        decimals::word(&mut self.out, " Y", y, 3);
        if let Some(arc) = &turn {
            // Where the centre is from where the move starts, to the same
            // three places as X and Y.
            let across = |centre, start| thousandths(unscaled(centre) - unscaled(start));
            let (i, j) = (
                across(arc.center.x, arc.start.x),
                across(arc.center.y, arc.start.y),
            );
            decimals::word(&mut self.out, " I", i, 3);
            decimals::word(&mut self.out, " J", j, 3);
        } else if let Some(z) = (contoured.as_ref().filter(|_| sloping.is_none()))
            .map(|contoured| contoured.z)
            .or(sloping.as_ref().map(|sloping| sloping.z))
        {
            // GCodeWriter.cpp `extrude_to_xyz`: every move of a scarf
            // says its height, the way down too, which stays level.
            // So does every move of a contoured line.
            decimals::word(&mut self.out, " Z", z, 3);
            self.state.height = Some(z);
        }
        // GCodeWriter.cpp `extrude_to_xy`: a move that feeds nothing (the
        // ironing flow calibration's 0 %) says no E.
        let level = turn.is_none() && sloping.is_none() && contoured.is_none();
        if !(level && feed.abs() <= f64::EPSILON) {
            decimals::word(&mut self.out, " E", feed, 5);
        }
        self.out.extend_from_slice(feed_word.as_bytes());
        self.out.push(b'\n');
        self.state.primed = true;
        self.state.line_speed = motion.speed;
        self.state.wipe_speed = self.settings.wipe_speed;
        self.state.summary.filament_mm += feed;
        self.state.summary.filament_mm3 += volume;
        if let Some(used) = self.state.used.get_mut(self.state.tool) {
            used.0 += feed;
            used.1 += volume;
        }
        if role == Role::PrimeTower
            && let Some(apart) = self.state.apart.get_mut(self.state.tool)
        {
            apart.0 += feed;
            apart.1 += volume;
        }
        if let Some((support, tower)) = self.state.beside.get_mut(self.state.tool) {
            match role {
                // The smoothing of a support's top with it, which the
                // reference has under "Ironing" and so in the model.
                Role::Support | Role::SupportInterface | Role::SupportIroning => *support += volume,
                Role::PrimeTower | Role::PrimeLine => *tower += volume,
                _ => {}
            }
        }
        self.state.summary.seconds += moved / speed;
        self.state.position = Some(to);
        if self
            .state
            .farthest
            .is_some_and(|farthest| distance(to, farthest) < PHOTO_REACH)
            && self.on_photo_nozzle()
        {
            let taken = if self.photos.is_some() {
                let taken = self.nozzle_photo(self.state.z - self.z_offset, None, true);
                self.inserted_photo();
                taken
            } else {
                self.inline_timelapse()
            };
            taken.map_err(|error| io::Error::other(error.to_string()))?;
        }
        Ok(())
    }

    /// Whether the nozzle printing takes the timelapse photos: on two
    /// nozzles one of them does, and the other is elsewhere meanwhile
    /// (`check_and_insert_inline_timelapse`).
    fn on_photo_nozzle(&self) -> bool {
        self.photos.as_ref().is_none_or(|photos| {
            photos.map.extruder(self.state.tool) == photos.photo_extruder(self.current_run)
        })
    }

    /// Whether some filament's slab on the bed is still to be laid or laid
    /// on the layer being written: the bed keeps the first layer's
    /// temperature until the last of them is down.
    fn any_first_phase(&self) -> bool {
        (0..self.all.len()).any(|filament| self.in_first_phase(filament))
    }

    /// The bed at what the layers after the first ask for.
    fn other_layers_bed(&mut self) -> io::Result<()> {
        let other = self.file.other_layers_bed.unwrap_or(0.0);
        if other != self.bed_on_record() {
            writeln!(self.out, "M140 S{other:.0} ; set bed temperature")?;
            self.state.bed_set = Some(other);
        }
        Ok(())
    }

    /// The filaments whose slab on the bed was laid on the layer before, up
    /// to `before` mm, leave their first layer: each nozzle that stays hot,
    /// else the one in use, and the bed after the last (GCode.cpp
    /// `process_layer`).
    fn end_first_phases(&mut self, before: f64, kept_hot: bool) -> io::Result<()> {
        let mut ended = false;
        for (filament, own) in self.all.iter().enumerate() {
            if before > own.first_phase + 1e-4 || self.in_first_phase(filament) {
                continue;
            }
            ended = true;
            if (self.state.object_heat).is_some_and(|(tool, _)| tool == filament) {
                self.filament_heat();
            }
            let to = own.nozzle_temperature;
            if (kept_hot || filament == self.state.tool)
                && to > 0.0
                && to != own.nozzle_temperature_initial_layer
            {
                let line = self.heat(to, filament, false, "");
                self.out.extend_from_slice(line.as_bytes());
            }
        }
        if ended && !self.any_first_phase() {
            self.other_layers_bed()?;
        }
        Ok(())
    }

    /// The bed temperature the reference's writer has on record
    /// (GCodeWriter.cpp `m_last_bed_temperature`): what this print last
    /// set, else the first layer's, which the reference sets before the
    /// start G-code; for Klipper it sets none there and has 0 on record
    /// (GCode.cpp `_do_export`).
    fn bed_on_record(&self) -> f64 {
        self.state.bed_set.unwrap_or(match self.settings.klipper {
            true => 0.0,
            false => self.file.first_layer_bed.unwrap_or(0.0),
        })
    }

    /// Pulls the filament back, wiping the nozzle over what it just printed
    /// if the profile asks, and decides whether the next travel lifts.
    /// `layer_change` says the retraction is the one between layers.
    fn retract(&mut self, layer_change: bool) -> io::Result<()> {
        self.retract_by(self.retraction_length(), layer_change)
    }

    /// The process's outer wall speed, or what a calibration has set in
    /// its place for the layer.
    fn outer_wall_speed(&self) -> f64 {
        self.state
            .calibration_outer_wall_speed
            .unwrap_or(self.settings.outer_wall_speed)
    }

    /// The filament's retraction length, or what a calibration has set in
    /// its place. A retraction the firmware makes is as long as it likes:
    /// 1 stands for it here, whatever the profile's length, which may be 0
    /// (GCodeWriter.cpp `_retract`).
    fn retraction_length(&self) -> f64 {
        if self.settings.firmware_retraction.is_some() {
            return 1.0;
        }
        self.state
            .calibration_retraction
            .unwrap_or(self.settings.retraction_length)
    }

    /// How far the filament is pulled back before a change of tool.
    fn change_retraction(&self) -> f64 {
        match (self.settings.firmware_retraction, self.change_in_path()) {
            (Some(_), _) => 1.0,
            (None, Some([length, _])) => length,
            (None, None) => self.settings.retract_length_toolchange,
        }
    }

    /// The length and the extra the filament in use is changed with in
    /// place of its own.
    fn change_in_path(&self) -> Option<[f64; 2]> {
        (self.state.paths.as_ref())?.change(self.state.tool)
    }

    /// What is pushed on more after the change of filament being made.
    fn owe_change_extra(&mut self) {
        let extra = match self.change_in_path() {
            Some([_, extra]) => extra,
            None => self.settings.retract_restart_extra_toolchange,
        };
        self.state.restart_extra = extra;
        self.state.extra_of_change = extra != 0.0;
    }

    /// Pulls the filament back by `length` mm where the head stands, or
    /// has the firmware do it, by its own length and in its own time.
    fn pull_back(&mut self, length: f64) -> io::Result<()> {
        let s = self.settings;
        if let Some([retract, _]) = s.firmware_retraction {
            return writeln!(self.out, "{retract}");
        }
        self.feed(s.retraction_speed);
        let feed_word = self.feed_word();
        writeln!(self.out, "G1 E-{length:.5}{feed_word}")?;
        self.spend(length / s.retraction_speed);
        Ok(())
    }

    /// Counts `length` mm more filament fed by the tool in use (or less,
    /// below nothing), as the spiral's flow ramps change it.
    fn fed(&mut self, length: f64) {
        let volume = length * self.filament_area;
        self.state.summary.filament_mm += length;
        self.state.summary.filament_mm3 += volume;
        if let Some(used) = self.state.used.get_mut(self.state.tool) {
            used.0 += length;
            used.1 += volume;
        }
    }

    /// [`Self::retract`] by `total` mm rather than the filament's
    /// retraction length.
    fn retract_by(&mut self, total: f64, layer_change: bool) -> io::Result<()> {
        self.retract_wiping(total, layer_change, false)
    }

    /// The retraction before a change of filament, `total` mm, whose wipe
    /// may have a speed and a length of its own
    /// ([`PrintSettings::change_wipe_speed`]).
    fn retract_for_change(&mut self, total: f64) -> io::Result<()> {
        self.retract_wiping(total, false, true)
    }

    fn retract_wiping(&mut self, total: f64, layer_change: bool, change: bool) -> io::Result<()> {
        let s = self.settings;
        // Of what the last block pulled back for its own end's sake, what
        // is asked for now is not pushed on again (GCodeWriter.cpp
        // `_retract`).
        let beyond = (self.pulled() - total).max(0.0);
        self.state.blocks.give_back = self.state.blocks.give_back.min(beyond);
        let path = std::mem::take(&mut self.state.wipe_path);
        // On the way to an object with values of its own, or from one, it may
        // be pulled back less than is asked for now.
        let differ = self.objects_differ();
        if self.state.retracted && (std::mem::take(&mut self.state.retraction_set) || differ) {
            // The rest of it (Extruder.cpp `retract`).
            let more = total - self.state.retracted_length;
            if more > 1e-4 {
                self.pull_back(more)?;
                self.state.retracted_length = total;
                // A change's own is kept until it is pushed on
                // (Extruder.cpp `store_restart_extra`).
                if !self.state.extra_of_change {
                    self.state.restart_extra = s.retract_restart_extra;
                }
            }
        }
        if self.state.retracted || !self.state.primed || total <= 0.0 {
            let up = (self.state.height).is_none_or(|height| height > self.state.z + 1e-4);
            if differ
                && self.state.retracted
                && !up
                && self.state.pending_lift.is_none()
                && self.lifts(layer_change)
            {
                self.ask_for_lift(layer_change);
            }
            return Ok(());
        }
        // The wipe sets off from where the nozzle is and follows the path
        // for `wipe_distance` (GCode.cpp `Wipe::wipe`), or before a change
        // for as far as that has of its own (`toolchange_wipe_distance`;
        // a filament with no wipe has none there either).
        let far = s.change_wipe_distance.filter(|_| change);
        let far = far.unwrap_or(s.wipe_distance);
        let wipe = match self.state.position {
            Some(at) if s.wipe && s.wipe_distance > 0.0 && path.len() >= 2 => {
                let mut path = path;
                path[0] = at;
                Some(seam::head(&path, far)).filter(|path| path.len() >= 2)
            }
            _ => None,
        };
        let wipe_speed = (s.change_wipe_speed.filter(|_| change))
            .or(self.state.wipe_speed)
            .unwrap_or(self.state.line_speed)
            .max(10.0);
        // Back along a curved top's line, which moves the head up and down.
        let wipe_speed = (self.state.wipe_heights.as_ref())
            .and_then(|heights| heights.as_curved())
            .map_or(wipe_speed, |curved| wipe_speed.min(curved.wipe_speed));
        let reach: f64 = wipe
            .iter()
            .flat_map(|path| path.windows(2))
            .map(|pair| distance(pair[0], pair[1]))
            .sum();
        // How much is pulled back before, during and after the wipe
        // (`calculateWipeRetractionLengths`).
        // The firmware's is all made before the wipe (GCode.cpp
        // `calculateWipeRetractionLengths`).
        let (before, during, after) = if reach > 0.0 && s.firmware_retraction.is_none() {
            let before = total * s.retract_before_wipe;
            let after = (total * s.retract_after_wipe).min(total - before);
            let rest = total - before - after;
            let most = s.retraction_speed * reach / wipe_speed;
            if rest <= 1e-9 {
                (before, 0.0, after)
            } else if most > rest {
                (before, rest, after)
            } else {
                (before + rest - most, most, after)
            }
        } else {
            (total, 0.0, 0.0)
        };
        if before > 0.0 {
            self.pull_back(before)?;
        }
        // Over a line contoured in height the wipe keeps to the line's
        // own height (`contour.rs`).
        let heights = self.state.wipe_heights.take();
        if let Some(path) = wipe.filter(|_| reach > 0.0) {
            self.state.feedrate = (wipe_speed * 60.0).round();
            writeln!(
                self.out,
                "{}\nG1 F{:.0}",
                self.tags().wipe_start,
                self.state.feedrate
            )?;
            for pair in path.windows(2) {
                let length = distance(pair[0], pair[1]);
                if length == 0.0 {
                    continue;
                }
                let height = self.wipe_height(heights.as_deref(), pair[1]);
                let [x, y] = [self.gcode_x(pair[1]), self.gcode_y(pair[1])];
                decimals::word(&mut self.out, "G1 X", x, 3);
                decimals::word(&mut self.out, " Y", y, 3);
                self.out.extend_from_slice(height.as_bytes());
                if during > 0.0 {
                    decimals::word(&mut self.out, " E-", during * length / reach, 5);
                }
                self.out.push(b'\n');
                self.state.summary.travel_mm += length;
                self.spend(length / wipe_speed);
                self.state.position = Some(pair[1]);
            }
            writeln!(self.out, "{}", self.tags().wipe_end)?;
        }
        if after > 0.0 {
            self.pull_back(after)?;
        }
        self.state.retracted = true;
        self.state.retracted_length = total;
        // Only with a retraction (Extruder.cpp `retract`).
        self.state.restart_extra = s.retract_restart_extra;
        self.state.summary.retractions += 1;

        if self.lifts(layer_change) {
            self.ask_for_lift(layer_change);
        }
        Ok(())
    }

    /// The next travel lifts, as the settings in force say.
    fn ask_for_lift(&mut self, turning: bool) {
        self.state.pending_lift = Some(self.lift_kind(turning));
        self.state.pending_hop = self.settings.z_hop;
    }

    /// Whether objects on the plate have values of their own in their
    /// filaments' place ([`PrintSettings::object_own`]).
    fn objects_differ(&self) -> bool {
        self.regions.iter().any(|own| own.object_own)
    }

    /// How the nozzle goes up before a travel; `turning` where one that is
    /// left to the slicer goes round and up on the spot.
    fn lift_kind(&self, turning: bool) -> Lift {
        let s = self.settings;
        match s.lift {
            // In spiral vase mode the nozzle goes straight up at once
            // (GCodeWriter.cpp `lift`, `spiral_vase`).
            // And in a pass, where a ramp or a spiral would swing out
            // below the copy beside.
            _ if s.spiral.is_some() || self.in_pass() => Lift::Normal,
            Lift::Auto if turning => Lift::Spiral,
            Lift::Auto => Lift::Slope,
            chosen => chosen,
        }
    }

    /// Before the nozzle leaves for the reference's own prime tower, to
    /// `to` (GCode.cpp `append_tcr2`, `travel_to_tower_now`). Where it
    /// `hops` (`z_hop_when_prime`) the filament is pulled back however short the way,
    /// and an "Auto" lift goes round and up on the spot. Without, it is a
    /// travel like any other: no lift for a short one, and a ramp for an
    /// "Auto" one, first thing on a layer too, where the lift the layer's
    /// change asked for is let go (`unlift`).
    fn leave_for_tower(&mut self, to: Point2, hops: bool) -> io::Result<()> {
        let s = self.settings;
        if s.bambu_tower || !self.state.primed {
            return Ok(());
        }
        if hops {
            self.retract(false)?;
        }
        let far = (self.state.position)
            .is_none_or(|from| distance(from, to) > s.retraction_minimum_travel);
        self.state.pending_lift = (self.state.retracted && (hops || far) && self.lifts(false))
            .then(|| self.lift_kind(hops));
        self.state.pending_hop = s.z_hop;
        Ok(())
    }

    /// Whether kinds of line may have fan speeds of their own on this
    /// layer: not while the filament keeps the fan off, nor on a first
    /// layer with a speed for all of it (`cooling::Fan::by_role`).
    fn fan_by_role(&self, s: &PrintSettings, layer: usize) -> bool {
        let layer = match self.state.layer_top <= s.first_phase + 1e-4 {
            true => 0,
            false => layer,
        };
        layer >= s.close_fan_the_first_x_layers
            && (layer > 0 || s.initial_layer_fan_speed.is_none())
    }

    /// Whether a retraction on this layer is followed by a lift. One made
    /// to leave the first layer is no longer on it (GCode.cpp
    /// `change_layer`, which counts the layer first).
    fn lifts(&self, layer_change: bool) -> bool {
        let (s, z) = (self.settings, self.state.z);
        let below = s.retract_lift_below <= 0.0 || z <= s.retract_lift_below;
        // GCode.cpp `retract`, `retract_lift_enforce`. Gap fill does not
        // count, nor what the prime tower lays.
        let over_top = matches!(
            self.state.surface,
            Some(Role::TopSolidInfill | Role::Ironing)
        );
        let on_first = self.state.first_layer && !layer_change;
        let over = match s.lift_over {
            LiftOver::All => true,
            LiftOver::Top => over_top,
            LiftOver::Bottom => on_first,
            LiftOver::TopAndBottom => over_top || on_first,
        };
        over && s.z_hop > 0.0 && z >= s.retract_lift_above && below
    }

    /// Brings the nozzle down to the layer and undoes a retraction, ready
    /// to extrude.
    fn prime(&mut self) -> io::Result<()> {
        // A copy's labels, before the line it starts with (GCode.cpp
        // `_extrude`), where no travel took them.
        self.flush_labels()?;
        self.lower_to_lay()?;
        self.state.pending_lift = None;
        self.object_state()?;
        self.unretract()
    }

    /// Straight up or down to the height the next line is laid at.
    fn lower_to_lay(&mut self) -> io::Result<()> {
        // The layer's height, or the foot of a scarf seam.
        let z = self.laying_height();
        self.rise_or_sink(z)
    }

    /// Pushes back what was retracted, at once.
    fn unretract(&mut self) -> io::Result<()> {
        let s = self.settings;
        if let (true, Some([_, unretract])) = (self.state.retracted, s.firmware_retraction) {
            // No more than the firmware pulled back: the extra is its own
            // setting too.
            writeln!(self.out, "{unretract}")?;
            self.state.retracted = false;
            self.state.retraction_set = false;
            self.state.retracted_length = 0.0;
            self.state.restart_extra = 0.0;
            self.state.extra_of_change = false;
        }
        if self.state.retracted {
            let speed = if s.deretraction_speed > 0.0 {
                s.deretraction_speed
            } else {
                s.retraction_speed
            };
            self.feed(speed);
            let feed_word = self.feed_word();
            // Whatever this tool's filament was last pulled back by, and
            // the extra asked for (Extruder.cpp `unretract`).
            let extra = std::mem::take(&mut self.state.restart_extra);
            self.state.extra_of_change = false;
            let length = self.state.retracted_length + extra;
            writeln!(self.out, "G1 E{length:.5}{feed_word}")?;
            self.state.retracted = false;
            self.state.blocks.give_back = 0.0;
            self.state.retraction_set = false;
            self.state.retracted_length = 0.0;
            self.state.summary.filament_mm += extra;
            self.state.summary.filament_mm3 += extra * self.filament_area;
            if let Some(used) = self.state.used.get_mut(self.state.tool) {
                used.0 += extra;
                used.1 += extra * self.filament_area;
            }
            self.spend(length.abs() / speed);
        }
        Ok(())
    }

    /// Leaves filament `from` pulled back as it is and takes up `to` as it
    /// was left, or as its path was.
    fn park(&mut self, from: usize, to: usize) {
        let state = &mut self.state;
        let (from, to) = match &state.paths {
            Some(paths) => (paths.of(from), paths.of(to)),
            None => (from, to),
        };
        state.parked[from] = Pulled {
            back: state.retracted,
            length: state.retracted_length,
            extra: state.restart_extra,
            of_change: state.extra_of_change,
        };
        let taken = state.parked[to];
        state.retracted = taken.back;
        state.retracted_length = taken.length;
        state.restart_extra = taken.extra;
        state.extra_of_change = taken.of_change;
    }

    /// Makes `speed` (mm/s) the feedrate of the move about to be written.
    /// `feed_word` then yields the `F` word once, the first time it changes.
    fn feed(&mut self, speed: f64) {
        let feedrate = (speed * 60.0).round();
        if feedrate != self.state.feedrate.abs() {
            // Negative marks a feedrate not yet written.
            self.state.feedrate = -feedrate;
        }
    }

    fn feed_word(&mut self) -> String {
        if self.state.feedrate < 0.0 {
            self.state.feedrate = -self.state.feedrate;
            format!(" F{:.0}", self.state.feedrate)
        } else {
            String::new()
        }
    }

    /// "PA Line" (`calib_draw.rs`), drawn with the reference's writer from
    /// where the start G-code left the nozzle; afterwards the writer goes
    /// on from where the drawing left it.
    fn draw_pa_line(
        &mut self,
        test: &calib_draw::PaLine,
        calibration: &Calibration,
    ) -> io::Result<()> {
        let s = self.settings;
        let pen = calib_draw::Pen::of(s, calibration);
        let known = (self.state.acceleration > 0.0).then_some(self.state.acceleration);
        let (text, fed, retracted, top) = calib_draw::pa_line(test, &pen, known);
        self.out.extend_from_slice(text.as_bytes());
        let volume = fed * PI * (s.filament_diameter / 2.0).powi(2);
        self.state.summary.filament_mm += fed;
        self.state.summary.filament_mm3 += volume;
        if let Some(used) = self.state.used.get_mut(self.state.tool) {
            used.0 += fed;
            used.1 += volume;
        }
        if let Some(apart) = self.state.apart.get_mut(self.state.tool) {
            apart.0 += fed;
            apart.1 += volume;
        }
        self.state.primed = true;
        self.state.retracted = retracted > 0.0;
        self.state.retracted_length = retracted;
        self.state.restart_extra = 0.0;
        // Where the nozzle is is not known to the writer; its next move
        // says it whole.
        self.state.last_place = self.place();
        self.state.position = None;
        self.state.feedrate = 0.0;
        self.state.z = top;
        self.state.height = Some(top);
        self.state.max_z = top - self.z_offset;
        Ok(())
    }

    /// Object by object, the last copy need not be the tallest, and an end
    /// G-code may move across the plate before it goes up: 3 mm (or the lift
    /// of a travel) above the tallest copy first, as far as the printer
    /// reaches (GCode.cpp `_do_export`, `BY_OBJECT_END_LIFT_MARGIN`).
    fn clear_the_copies(&mut self) -> io::Result<()> {
        let s = self.settings;
        let tallest = self.state.max_z + self.z_offset;
        if self.object_layer.is_none()
            || s.plate.by_object.len() < 2
            || self.state.z >= tallest - 1e-4
        {
            return Ok(());
        }
        let mut clear = tallest + s.z_hop.max(3.0);
        if s.printable_height > 0.0 {
            clear = clear.min(s.printable_height);
        }
        let height = self.head_height().unwrap_or(self.state.z);
        if clear > height + 1e-4 {
            self.feed(self.climb_speed());
            let feed_word = self.feed_word();
            writeln!(self.out, "G1 Z{clear:.3}{feed_word}")?;
            self.spend((clear - height) / self.climb_speed());
            self.state.height = Some(clear);
            self.state.pending_lift = None;
        }
        Ok(())
    }

    fn finish(&mut self) -> Result<Summary, GcodeError> {
        let s = self.settings;
        // Power-loss recovery closed where it was opened, on the second
        // layer (GCode.cpp `_do_export`).
        // Object by object, where the last copy opened it.
        let opened = match self.object_layer {
            Some(_) => self.state.second_layer_done,
            None => self.file.layers > 1,
        };
        if opened && let Some((_, off)) = s.power_loss_recovery {
            self.out.extend_from_slice(off.as_bytes());
        }
        // The last filament unloaded over the prime tower (GCode.cpp
        // `_do_export`: `m_wipe_tower->finalize`).
        self.final_purge()?;
        // The stringing grid gives back the filament's retraction for the
        // last one (GCode.cpp `restore_temp_retract_grid_retraction`).
        if self.state.stringing_set {
            self.state.stringing_set = false;
            self.state.calibration_retraction = None;
            let length = self.all[0].retraction_length;
            writeln!(
                self.out,
                "; Calib_TempRetract: restore retract={}",
                calib::general(length, 6)
            )?;
        }
        self.retract(false)?;
        self.flush_labels()?;
        self.clear_the_copies()?;
        writeln!(self.out, "M106 S0")?;
        for fan in &s.auxiliary_fans {
            writeln!(self.out, "M106 P{} S0", fan.index)?;
        }
        if s.bambu {
            // GCode.cpp `_do_export`: "M981 is also used to tell xcam the
            // last layer is finished".
            writeln!(self.out, "M981 S0 P20000 ; close spaghetti detector")?;
        }
        self.state.object_cooling = None;
        self.filament_state()?;
        if s.filament_end_gcode.is_some() || s.machine_end_gcode.is_some() {
            writeln!(self.out, "{}Custom", self.tags().feature)?;
        }
        // Where the idle nozzle's pre-cooling stops (GCode.cpp `_do_export`).
        if s.pre_heats() {
            writeln!(self.out, "{}", pre_heating::END_START)?;
        }
        if s.counts_changes() {
            self.out.extend_from_slice(COUNT_TO);
        }
        if !s.single_nozzle && s.filaments > 1 {
            // A nozzle to each filament: every filament's end G-code in
            // turn, each told which it is, the loaded one's for the end
            // G-code after (GCode.cpp `_do_export`, a printer that is not
            // `single_extruder_multi_material`).
            let active = self.state.tool;
            for filament in 0..s.filaments.max(1) {
                // One past the last that prints is known by the lists alone.
                let template = match self.all.get(filament) {
                    Some(own) => own.filament_end_gcode.clone(),
                    None => (s.variables.list("filament_end_gcode"))
                        .and_then(|all| all.get(filament).or(all.first()))
                        .map(ToString::to_string)
                        .filter(|template| !template.trim().is_empty()),
                };
                if let Some(template) = template {
                    for name in ["filament_extruder_id", "current_filament_id"] {
                        self.variables.set(name, Value::Int(filament as i64));
                    }
                    self.variables.set_extruder(Some(filament as i64));
                    let written = self.custom("filament_end_gcode", &template);
                    self.variables.set_extruder(None);
                    written?;
                }
            }
            self.variables
                .set("current_filament_id", Value::Int(active as i64));
        } else if let Some(template) = &s.filament_end_gcode {
            self.custom("filament_end_gcode", template)?;
        }
        match &s.machine_end_gcode {
            Some(template) => {
                self.custom("machine_end_gcode", template)?;
            }
            None => writeln!(self.out, "M104 S0\nM140 S0\nM84")?,
        }
        // The chamber's heater off (GCode.cpp `_do_export`).
        if self.chamber().is_some() {
            writeln!(self.out, "M141 S0;set chamber_temperature")?;
        }
        // The exhaust fan as the print's filaments ask once it is done,
        // after the end G-code (GCode.cpp `_do_export`).
        if let Some(line) = settings::exhaust_fan_command(self.exhaust_fans(), 1) {
            self.out.extend_from_slice(line.as_bytes());
        }
        self.state.summary.templates_mm3 = (0..self.all.len())
            .map(|filament| self.state.flushed.volume(filament))
            .sum();
        self.state.summary.filaments = (self.state.used.iter().zip(&self.state.beside))
            .enumerate()
            .map(|(filament, ((_, used), (support, tower)))| FilamentUse {
                total: used + self.state.flushed.volume(filament),
                support: *support,
                tower: *tower,
                flushed: self.state.flushed.pushed(filament),
            })
            .collect();
        let summary = self.state.summary.clone();
        if s.machine_start_gcode.is_some() && s.progress {
            writeln!(self.out, "M73 P100 R0")?;
        }
        writeln!(self.out, "; EXECUTABLE_BLOCK_END\n")?;
        self.out.extend_from_slice(SPREAD_MARK);
        // One figure for each filament the project has, 0.00 for one that
        // prints nothing, so that a figure's place says whose it is
        // (GCodeProcessor.cpp `run_post_process`, `process_used_filament`).
        let filaments = self.state.used.len().max(s.filaments);
        let listed = |figure: &dyn Fn(usize) -> f64| {
            (0..filaments)
                .map(|filament| match filament < self.state.used.len() {
                    true => format!("{:.2}", figure(filament)),
                    false => "0.00".to_owned(),
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        // With what the printer's own G-code flushed and drew of each
        // counted in, as the reference counts it (GCodeProcessor.cpp
        // `run_post_process`, its `total_volumes_per_extruder`).
        let area = |filament: usize| PI * (self.all[filament].filament_diameter / 2.0).powi(2);
        let used: Vec<(f64, f64)> = (self.state.used.iter().enumerate())
            .map(|(filament, (mm, mm3))| {
                let templates = self.state.flushed.volume(filament);
                (mm + templates / area(filament), mm3 + templates)
            })
            .collect();
        writeln!(
            self.out,
            "; filament used [mm] = {}",
            listed(&|filament| used[filament].0)
        )?;
        writeln!(
            self.out,
            "; filament used [cm3] = {}",
            listed(&|filament| used[filament].1 / 1000.0)
        )?;
        let grams = |filament: usize| {
            used[filament].1 / 1000.0 * self.all[filament].filament_density.unwrap_or(0.0)
        };
        let weighed = self
            .all
            .iter()
            .all(|filament| filament.filament_density.is_some());
        if weighed {
            writeln!(self.out, "; filament used [g] = {}", listed(&grams))?;
        }
        // What they cost, at each one's price a kilogram.
        let cost = |filament: usize| grams(filament) * self.all[filament].filament_cost / 1000.0;
        let costs: f64 = (0..used.len()).map(cost).sum();
        if weighed && s.prices && costs > 0.0 {
            writeln!(self.out, "; filament cost = {}", listed(&cost))?;
        }
        let total: f64 = used.iter().map(|(mm, _)| mm).sum();
        let weight = weighed.then(|| (0..used.len()).map(grams).sum());
        if s.config_block && !s.config.is_empty() && !s.bambu {
            writeln!(self.out, "; CONFIG_BLOCK_START")?;
            for (key, value) in &s.config {
                writeln!(self.out, "; {key} = {value}")?;
            }
            if let Some(nozzles) = &s.physical_nozzles {
                writeln!(self.out, "; physical_nozzle_properties = {nozzles}")?;
            }
            // Under the names older hosts look for (GCode.cpp `_do_export`,
            // `compat_first_layer_bed_temp`): the bed as the first layer has
            // it, and the nozzle of the filament the print starts with.
            if let Some(bed) = self.file.first_layer_bed {
                writeln!(self.out, "; first_layer_bed_temperature = {bed:.0}")?;
            }
            if let Some((_, area)) = s.config.iter().find(|(name, _)| name == "printable_area") {
                writeln!(self.out, "; bed_shape = {area}")?;
            }
            writeln!(
                self.out,
                "; first_layer_temperature = {:.0}",
                self.all[self.file.starts_with].nozzle_temperature_initial_layer
            )?;
            writeln!(
                self.out,
                "; first_layer_height = {:.3}",
                self.file.first_layer_height
            )?;
            writeln!(self.out, "; CONFIG_BLOCK_END\n")?;
        }
        (self.file.fed, self.file.weight) = (total, weight);
        // A Bambu Lab printer's file ends with what each filament used,
        // its time being at the top (GCode.cpp `_do_export`).
        if s.bambu {
            writeln!(self.out)?;
            return Ok(summary);
        }
        if weighed {
            writeln!(
                self.out,
                "; total filament used [g] = {:.2}",
                (0..used.len()).map(grams).sum::<f64>()
            )?;
            if s.prices {
                writeln!(self.out, "; total filament cost = {costs:.2}")?;
            }
        }
        if self.state.tool_changes > 0 {
            writeln!(
                self.out,
                "; total filament change = {}",
                self.state.tool_changes
            )?;
        }
        writeln!(self.out, "; total layers count = {}", self.file.layers)?;
        // The times follow, once the file has been timed.
        Ok(summary)
    }
}

/// Where a run begins and ends.
fn run_ends(run: &[&ExtrusionPath]) -> [Point2; 2] {
    let last = run[run.len() - 1];
    [run[0].points[0], last.points[last.points.len() - 1]]
}

/// Whether a run may be laid from its far end: a single line may, but
/// for a tree branch's wall, which is laid hook first (SupportCommon.cpp
/// `tree_supports_generate_paths`) and is known by its ends: an open
/// support line that comes back to within its hook's length of where it
/// began. Lines laid in turn may not, and nor may an ironing line, even
/// one that is the whole of its area's ironing: it is swept from the side
/// it was made to start from (the reference's collection of an area's
/// ironing is `no_sort`, Fill.cpp `make_ironing`).
fn run_reversible(run: &[&ExtrusionPath]) -> bool {
    let [path] = run else { return false };
    if matches!(path.role, Role::Ironing | Role::SupportIroning)
        || path.keeps_way()
        || begins_anywhere(path)
    {
        return false;
    }
    let [head, tail] = run_ends(run);
    let hooked = path.role == Role::Support
        && head != tail
        && distance(head, tail) <= HOOK_REACH * path.flow.spacing;
    !hooked
}

/// Whether a line is a loop, begun wherever the nozzle is nearest: a support
/// line that says so, or gap fill that comes back to where it began, as it
/// does all round between two walls (VariableWidth.cpp `variable_width`
/// makes an `ExtrusionLoop` of it).
fn begins_anywhere(path: &ExtrusionPath) -> bool {
    path.goes_round() || path.role == Role::GapFill && path.points.first() == path.points.last()
}

/// Whether a line is laid as a wall (ExtrusionEntity.hpp `is_perimeter`).
fn is_wall(role: Role) -> bool {
    matches!(
        role,
        Role::Perimeter
            | Role::ExternalPerimeter
            | Role::OverhangPerimeter
            | Role::OverSupportPerimeter
    )
}

/// Whether a line lies beside a wall with nothing between them.
fn lies_against(line: &ExtrusionPath, wall: &ExtrusionLoop) -> bool {
    let reach = 0.6 * (line.flow.width + wall.flow.width);
    (line.points.iter()).any(|&point| {
        let (_, near) = seam::project(&wall.polygon.points, point);
        unscaled(near.x - point.x).hypot(unscaled(near.y - point.y)) < reach
    })
}

/// An island's walls from the inside out, each wall next to the one it
/// lies against: every hole's walls from the one deepest in the part to
/// the one on the hole, then the outline's from the innermost out
/// (PerimeterGenerator.cpp `process_classic` and `traverse_loops`, which
/// nest a hole's wall in the next wall round the same hole, or failing
/// that in the innermost wall of the outline that holds it, and each of
/// the outline's walls in the one outside it). The nozzle then moves a
/// line's width from a wall to the next, where taking all the inner walls
/// before any outer one sends it across the island between them.
///
/// Walls side by side in the same wall, such as those of several holes,
/// are taken in the order that travels little between where they are
/// `begun`, from `nozzle`; or, when the order is to be turned about
/// afterwards (not `outward`), from the wall that then goes before them.
/// Not as the reference, on purpose: it chains them the same way from the
/// middle of the object, wherever the nozzle is, by the first point of
/// each loop, which is not where it is begun (`traverse_loops`,
/// `zero_point`). `anew` does as it does, and takes the walls in every wall
/// from `nozzle` again: the seams are planned in the reference's order.
fn nested(
    walls: &[ExtrusionLoop],
    begun: &[Point2],
    nozzle: Option<Point2>,
    outward: bool,
    anew: bool,
) -> Vec<usize> {
    let deepest = walls.iter().map(|wall| wall.depth).max().unwrap_or(0);
    let holds = |outer: usize, inner: usize| {
        walls[inner]
            .polygon
            .points
            .first()
            .is_some_and(|&point| inside::within(&walls[outer].polygon, point))
    };
    let around = |inner: usize, is_hole: bool, depth: usize| {
        (0..walls.len()).find(|&outer| {
            outer != inner
                && walls[outer].is_hole == is_hole
                && walls[outer].depth == depth
                && holds(outer, inner)
        })
    };
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); walls.len()];
    let mut roots = Vec::new();
    let mut place = |wall: usize, parent: Option<usize>| match parent {
        Some(parent) => children[parent].push(wall),
        None => roots.push(wall),
    };
    for depth in 0..=deepest {
        for (wall, _) in walls
            .iter()
            .enumerate()
            .filter(|(_, wall)| wall.is_hole && wall.depth == depth)
        {
            let parent = (depth + 1..=deepest)
                .find_map(|further| around(wall, true, further))
                .or_else(|| (0..=deepest).rev().find_map(|at| around(wall, false, at)));
            place(wall, parent);
        }
    }
    for depth in (0..=deepest).rev() {
        for (wall, _) in walls
            .iter()
            .enumerate()
            .filter(|(_, wall)| !wall.is_hole && wall.depth == depth)
        {
            let parent = (0..depth).rev().find_map(|at| around(wall, false, at));
            place(wall, parent);
        }
    }
    // An outline's walls come after what lies inside them; a hole's
    // before the walls nearer the hole.
    struct Visit<'a> {
        walls: &'a [ExtrusionLoop],
        begun: &'a [Point2],
        children: Vec<Vec<usize>>,
        outward: bool,
        at: Option<Point2>,
        /// Where every lot of walls side by side is gone to from, if not
        /// from the last wall laid.
        anew: Option<Point2>,
        out: Vec<usize>,
    }
    impl Visit<'_> {
        fn lay(&mut self, wall: usize) {
            self.at = Some(self.begun[wall]);
            self.out.push(wall);
        }
        fn all(&mut self, side_by_side: &[usize]) {
            let ends: Vec<[Point2; 2]> = (side_by_side.iter())
                .map(|&wall| [self.begun[wall]; 2])
                .collect();
            let from = self.anew.or(self.at);
            let mut order = edge_extrusion::chain(&ends, &|_| true, from);
            if !self.outward {
                order.reverse();
            }
            for (at, _) in order {
                self.one(side_by_side[at]);
            }
        }
        fn one(&mut self, wall: usize) {
            let children = std::mem::take(&mut self.children[wall]);
            if self.walls[wall].is_hole {
                self.lay(wall);
                self.all(&children);
            } else {
                if !self.outward {
                    self.at = Some(self.begun[wall]);
                }
                self.all(&children);
                self.lay(wall);
            }
        }
    }
    let mut visit = Visit {
        walls,
        begun,
        children,
        outward,
        at: nozzle,
        anew: nozzle.filter(|_| anew),
        out: Vec::with_capacity(walls.len()),
    };
    // Outlines last among those with nothing round them, so a hole's
    // wall that was matched to none still goes down before the outside.
    let (holes, outlines): (Vec<usize>, Vec<usize>) =
        roots.into_iter().partition(|&wall| walls[wall].is_hole);
    for mut roots in [holes, outlines] {
        roots.sort_by_key(|&wall| std::cmp::Reverse(walls[wall].depth));
        for level in roots.chunk_by(|&a, &b| walls[a].depth == walls[b].depth) {
            visit.all(level);
        }
    }
    visit.out
}

/// Which island each of the layer's fill lines lies in, as an index into
/// its islands, or their count for a line in none. An island is known by
/// its outermost walls around material; a line is in it when its first
/// point is, or the middle of its first segment, or the centre of its
/// bounds, and the smallest island that has it wins, so one standing in
/// another's hole is found before the one around it (GCode.cpp
/// `process_layer`).
/// What of a layer each copy on the plate owns, as the writer shares a
/// layer out among the copies it labels (GCode.cpp `process_layer`, the
/// loop over `instances_to_print`): each of the layer's skirt and brim
/// loops, support lines, islands and fill lines, by its place in the
/// layer, with the copy it belongs to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CopyShares {
    /// The copy each loop of [`Layer::around`] goes with: none for the
    /// skirt and for a brim several copies share.
    pub around: Vec<Option<usize>>,
    pub support: Vec<usize>,
    pub islands: Vec<usize>,
    /// Each fill line's copy: its island's, or the one it lies on for a
    /// line of no island.
    pub paths: Vec<usize>,
}

impl CopyShares {
    /// The layer's skirt and brim, support, islands and fill, each by
    /// the copy it belongs to among `copies` (`labels.rs`).
    pub fn of(layer: &Layer<'_>, copies: &[ObjectLabel]) -> Self {
        Self::with_homes(layer, &homes(layer), copies)
    }

    fn with_homes(layer: &Layer<'_>, homes: &[usize], copies: &[ObjectLabel]) -> Self {
        let around = (layer.around.iter())
            .map(|around| match around.role {
                Role::Skirt => None,
                _ => labels::brim_owner(copies, around),
            })
            .collect();
        let support = (layer.support.iter().enumerate())
            .map(|(line, path)| {
                let told = layer.support_of.get(line).copied().flatten();
                told.filter(|copy| *copy < copies.len()).unwrap_or_else(|| {
                    (path.points.first()).map_or(0, |at| labels::owner(copies, *at))
                })
            })
            .collect();
        let islands: Vec<usize> = (layer.islands.iter())
            .map(|range| {
                let first = (layer.loops[range.clone()].iter())
                    .find_map(|wall| wall.polygon.points.first().copied());
                first.map_or(0, |at| labels::owner(copies, at))
            })
            .collect();
        // Fill with no island of its own goes to the copy it lies on.
        let paths = (layer.paths.iter().zip(homes))
            .map(|(path, home)| match *home == layer.islands.len() {
                true => path
                    .points
                    .first()
                    .map_or(0, |at| labels::owner(copies, *at)),
                false => islands[*home],
            })
            .collect();
        Self {
            around,
            support,
            islands,
            paths,
        }
    }
}

fn homes(layer: &Layer<'_>) -> Vec<usize> {
    let outlines = |island: &Range<usize>| {
        layer.loops[island.clone()]
            .iter()
            .filter(|wall| wall.depth == 0 && !wall.is_hole)
            .map(|wall| &wall.polygon)
    };
    let bounds = |points: &mut dyn Iterator<Item = Point2>| {
        points.fold(None, |bounds: Option<(Point2, Point2)>, point| {
            Some(match bounds {
                None => (point, point),
                Some((low, high)) => (
                    Point2 {
                        x: low.x.min(point.x),
                        y: low.y.min(point.y),
                    },
                    Point2 {
                        x: high.x.max(point.x),
                        y: high.y.max(point.y),
                    },
                ),
            })
        })
    };
    let mut order: Vec<(i128, usize)> = layer
        .islands
        .iter()
        .enumerate()
        .map(|(index, island)| {
            let size =
                bounds(&mut outlines(island).flat_map(|outline| outline.points.iter().copied()))
                    .map_or(0, |(low, high)| {
                        i128::from(high.x - low.x) * i128::from(high.y - low.y)
                    });
            (size, index)
        })
        .collect();
    order.sort();
    let home = |path: &ExtrusionPath| {
        let Some(&first) = path.points.first() else {
            return layer.islands.len();
        };
        let mut probes = vec![first];
        if let Some(&second) = path.points.get(1) {
            probes.push(Point2 {
                x: (first.x + second.x) / 2,
                y: (first.y + second.y) / 2,
            });
        }
        if let Some((low, high)) = bounds(&mut path.points.iter().copied()) {
            probes.push(Point2 {
                x: (low.x + high.x) / 2,
                y: (low.y + high.y) / 2,
            });
        }
        probes
            .iter()
            .find_map(|&probe| {
                order.iter().map(|&(_, index)| index).find(|&index| {
                    outlines(&layer.islands[index]).any(|outline| inside::within(outline, probe))
                })
            })
            .unwrap_or(layer.islands.len())
    };
    // A path laid in turn goes wherever the one before it went.
    let mut last = layer.islands.len();
    layer
        .paths
        .iter()
        .map(|path| {
            if !path.in_turn {
                last = home(path);
            }
            last
        })
        .collect()
}

/// Walls given outermost first, put in the order that lays the outer
/// wall between the inner ones: for each outer wall with at least two
/// walls behind it, those from the innermost out to the second inner
/// wall, then the outer wall, then the first inner wall. Fewer walls
/// stay outermost first (PerimeterGenerator.cpp `process_classic`,
/// "sandwich mode", followed step by step).
fn sandwich(walls: Vec<&ExtrusionLoop>) -> Vec<&ExtrusionLoop> {
    if walls.len() <= 2 {
        return walls;
    }
    // First the walls two or more deep are held back until the outer
    // wall they are met after, so each first inner wall is ahead of them.
    let mut reordered: Vec<&ExtrusionLoop> = Vec::with_capacity(walls.len());
    let (mut skipped, mut found_second_internal) = (Vec::new(), false);
    for &wall in &walls {
        match wall.depth {
            0 => {
                if found_second_internal {
                    reordered.append(&mut skipped);
                }
                reordered.push(wall);
            }
            1 => reordered.push(wall),
            _ => {
                skipped.push(wall);
                found_second_internal = true;
            }
        }
    }
    reordered.append(&mut skipped);

    let mut ordered = walls;
    let mut position = 0;
    while position < reordered.len() {
        let (mut outer, mut first_internal, mut second_internal) = (None, None, None);
        let mut max_internal = reordered.len() - 1;
        let mut at = position;
        while at < reordered.len() {
            match reordered[at].depth {
                0 => outer = outer.or(Some(at)),
                1 if first_internal.is_none() && outer.is_some_and(|outer| at > outer) => {
                    first_internal = Some(at);
                }
                2 if second_internal.is_none()
                    && outer.is_some()
                    && first_internal.is_none_or(|first| at > first) =>
                {
                    second_internal = Some(at);
                }
                _ => {}
            }
            // Another outer wall with all three found is another island.
            if outer.is_some()
                && first_internal.is_some()
                && second_internal.is_some()
                && reordered[at].depth == 0
            {
                at -= 1;
                max_internal = at;
                break;
            }
            at += 1;
        }
        let (Some(_), Some(_), Some(second_internal)) = (outer, first_internal, second_internal)
        else {
            break;
        };
        let inside_out = (second_internal..=max_internal).rev();
        let outside_in = position..second_internal;
        for (slot, from) in inside_out.chain(outside_in).enumerate() {
            ordered[position + slot] = reordered[from];
        }
        position = at + 1;
    }
    ordered
}

/// The figures a template may ask for that are known only once the whole
/// print is written (GCode.cpp `_do_export`, `set_deferred`): a mark goes
/// in the file and is filled in at the end (GCodeProcessor.cpp
/// `process_inline_placeholders`). Not the costs, the prime tower's share
/// and the quiet mode's time, which are not worked out here: a template
/// that asks for one is refused, with its name.
const LATE: &[&str] = &[
    "print_time_total_sec",
    "print_time_day",
    "print_time_hour",
    "print_time_minute",
    "print_time_sec",
    "print_time",
    "normal_print_time",
    "used_filament_length",
    "used_filament",
    "total_weight",
];

/// A print's time as its name gives it, to the minute from an hour on
/// (Utils.hpp `short_time`).
fn short_time([days, hours, minutes, seconds]: [u64; 4]) -> String {
    let (mut days, mut hours, mut minutes) = (days, hours, minutes);
    if days + hours > 0 && seconds >= 30 {
        minutes += 1;
        hours += minutes / 60;
        minutes %= 60;
        days += hours / 24;
        hours %= 24;
    }
    if days > 0 {
        format!("{days}d{hours}h{minutes}m")
    } else if hours > 0 {
        format!("{hours}h{minutes}m")
    } else if minutes > 0 {
        format!("{minutes}m{seconds}s")
    } else {
        format!("{seconds}s")
    }
}

/// What every [`late_mark`] starts with.
const LATE_MARK: &str = "@_LATE_";

fn late_mark(name: &str) -> String {
    format!("{LATE_MARK}{name}@")
}

/// Where the marks of `figures` are in a file, from which byte to which,
/// and what goes in their place. The file is gone through once for them
/// all: few have any, and it may be a hundred megabytes.
fn late_marks(whole: &[u8], figures: &[(&str, String)]) -> Vec<(usize, usize, String)> {
    let mut marks = Vec::new();
    let mut from = 0;
    while let Some(at) = find(&whole[from..], LATE_MARK.as_bytes()) {
        let start = from + at;
        from = start + LATE_MARK.len();
        let figure = (figures.iter()).find(|(name, _)| {
            (whole[from..].strip_prefix(name.as_bytes()))
                .is_some_and(|rest| rest.first() == Some(&b'@'))
        });
        if let Some((name, value)) = figure {
            from += name.len() + 1;
            marks.push((start, from, value.clone()));
        }
    }
    marks
}

/// Each of [`LATE`] as the reference writes it: the length in metres, the
/// weight 0 where a filament's density is not known.
fn late(summary: &Summary, fed: f64, weight: Option<f64>) -> Vec<(&'static str, String)> {
    let seconds = summary.seconds.max(0.0);
    let whole = seconds as u64;
    let (days, hours) = (whole / 86400, whole % 86400 / 3600);
    let (minutes, rest) = (whole % 3600 / 60, whole % 60);
    LATE.iter()
        .map(|name| {
            let value = match *name {
                "print_time_total_sec" => format!("{seconds:.2}"),
                "print_time_day" => days.to_string(),
                "print_time_hour" => hours.to_string(),
                "print_time_minute" => minutes.to_string(),
                "print_time_sec" => rest.to_string(),
                "print_time" | "normal_print_time" => short_time([days, hours, minutes, rest]),
                "total_weight" => format!("{:.2}", weight.unwrap_or(0.0)),
                _ => format!("{:.2}", fed / 1000.0),
            };
            (*name, value)
        })
        .collect()
}

/// A length of time as the reference writes it: `1d 2h 3m 4s`, without
/// the parts that would lead with a zero (`get_time_dhms`).
fn days_hours_minutes_seconds(seconds: f64) -> String {
    let total = seconds.max(0.0).round() as u64;
    let (days, hours, minutes, seconds) = (
        total / 86_400,
        total / 3_600 % 24,
        total / 60 % 60,
        total % 60,
    );
    if days > 0 {
        format!("{days}d {hours}h {minutes}m {seconds}s")
    } else if hours > 0 {
        format!("{hours}h {minutes}m {seconds}s")
    } else if minutes > 0 {
        format!("{minutes}m {seconds}s")
    } else {
        format!("{seconds}s")
    }
}

/// The line everything the printer runs comes after.
const EXECUTABLE_START: &[u8] = b"; EXECUTABLE_BLOCK_START\n";

/// Where `needle` first is in `text`.
fn find(text: &[u8], needle: &[u8]) -> Option<usize> {
    let first = needle.first()?;
    let mut from = 0;
    loop {
        from += text[from..].iter().position(|byte| byte == first)?;
        if text[from..].starts_with(needle) {
            return Some(from);
        }
        from += 1;
    }
}

/// Markers a layer is written with where the fan is to change for an
/// overhang and back, until the layer's own fan speed is known.
const FAN_OVER_AIR: &[u8] = b";_FAN_OVER_AIR_ON\n";
const FAN_AS_LAYER: &[u8] = b";_FAN_OVER_AIR_OFF\n";
/// The first of them where it is a bridge over sparse fill, which the fan
/// is not raised ahead of (CoolingBuffer.cpp looks ahead for
/// `TYPE_OVERHANG_FAN_START` alone).
const FAN_OVER_FILL: &[u8] = b";_FAN_OVER_FILL_ON\n";
/// Starts the line a layer is written with where ironing or a support
/// interface begins and where it ends, when it has a fan speed of its
/// own: `ON` or `OFF`, and that speed.
const FAN_IRONING: &[u8] = b";_FAN_IRONING_";

/// How near the layer's farthest point a move ends for the photo to be
/// taken there, in mm (GCode.cpp `check_and_insert_inline_timelapse`).
const PHOTO_REACH: f64 = 0.5;

/// The arcs in a path, when arcs are asked for and it has the three
/// points one takes: the path within the tolerance of its kind, and how
/// each stretch of it is laid. Sparse infill and supports are held less
/// closely than the rest (LayerRegion.cpp `simplify_path`, Layer.cpp
/// `simplify_support_path`). Skirt, brim and prime tower are never asked
/// about: the reference fits nothing to the first two, and though it asks
/// for arcs in the tower's rounded ribs (WipeTower2.cpp `generate_path`) it
/// writes none there: with `enable_arc_fitting` on, a tower of the Centauri
/// Carbon has the same short lines round its ribs in both files.
fn fit(s: &PrintSettings, points: &[Point2], role: Role) -> Option<arc::Fitted> {
    if !s.arc_fitting || points.len() < 3 {
        return None;
    }
    let within = match role {
        Role::SparseInfill => arc::SPARSE_INFILL_RESOLUTION,
        Role::Support | Role::SupportInterface => arc::SUPPORT_RESOLUTION,
        _ => s.resolution,
    };
    Some(arc::Fitted::new(points, arc::tolerance(within)))
}

/// The arcs in a loop taken once round from its first point, the other
/// way round from how `points` run if `turned`.
fn fit_closed(
    s: &PrintSettings,
    points: &[Point2],
    turned: bool,
    role: Role,
) -> Option<arc::Fitted> {
    if !s.arc_fitting {
        return None;
    }
    let mut closed = Vec::with_capacity(points.len() + 1);
    closed.extend_from_slice(points);
    closed.push(points[0]);
    if turned {
        closed.reverse();
    }
    fit(s, &closed, role)
}

/// The temperature a change's own G-code leaves `tool` at, where it has
/// waited for it. `M104` and `M109` without a T are for the tool in use at
/// that line, the new one only after its T command; what a macro heats is not
/// known (GCode.cpp `change_gcode_waits_for`).
fn waited_for(text: &str, tool: usize) -> Option<i32> {
    let number = |digits: &str| -> Option<i32> {
        let end = (digits.find(|c: char| !c.is_ascii_digit())).unwrap_or(digits.len());
        digits[..end].parse().ok()
    };
    let (mut active, mut target, mut reached) = (false, None, None);
    for line in text.lines() {
        let mut words = line.split(';').next().unwrap_or("").split_whitespace();
        let Some(command) = words.next() else {
            continue;
        };
        if let Some(taken) = command.strip_prefix('T').and_then(number) {
            active = usize::try_from(taken) == Ok(tool);
            continue;
        }
        let waits = command == "M109";
        if !waits && command != "M104" {
            continue;
        }
        let (mut value, mut named) = (None, active);
        for word in words {
            if let Some(degrees) = word.strip_prefix(['S', 'R']).and_then(number) {
                value = Some(degrees);
            } else if let Some(other) = word.strip_prefix('T').and_then(number) {
                named = usize::try_from(other) == Ok(tool);
            }
        }
        if let (true, Some(value)) = (named, value) {
            target = Some(value);
            reached = match waits {
                true => Some(value),
                false => reached.map(|reached: i32| reached.min(value)),
            };
        }
    }
    target.filter(|_| reached >= target)
}

/// Whether a wall is laid the other way round from how its points run,
/// as [`Writer::walls`] has it. Only what is fitted ahead of a layer
/// goes by this: a wall laid another way after all is fitted when it is
/// laid.
fn wall_turned(s: &PrintSettings, wall: &ExtrusionLoop) -> bool {
    wall.is_hole != laid_clockwise(s, wall)
}

/// Whether a wall is laid clockwise, a hole's like any other
/// (PerimeterGenerator.cpp `reorient_perimeters`).
fn laid_clockwise(s: &PrintSettings, wall: &ExtrusionLoop) -> bool {
    match s.wall_direction {
        WallDirection::Auto => wall.clockwise,
        WallDirection::CounterClockwise => false,
        WallDirection::Clockwise => true,
    }
}

/// How far short of its start a wall stops: not at all along a resin well,
/// "so the seam is no leak", which also closes both ends of a scarf (GCode.cpp
/// `extrude_loop`, `well_wall`).
fn gap_of(s: &PrintSettings, wall: &ExtrusionLoop) -> f64 {
    match wall.no_seam_gap {
        true => 0.0,
        false => s.seam_gap,
    }
}

/// Where something is kept, to know it by while its layer is written.
fn address<T>(kept: &T) -> usize {
    std::ptr::from_ref(kept) as usize
}

/// A length in mm to the three places a coordinate is written with,
/// rounded as the reference rounds what it writes (GCodeWriter.cpp
/// `emit_axis`), and never a zero with a minus sign.
fn thousandths(mm: f64) -> f64 {
    let rounded = (mm * 1000.0).round() / 1000.0;
    if rounded == 0.0 { 0.0 } else { rounded }
}

/// An outer wall's speed moved out of the printer's resonance band
/// `(min, max)` (GCode.cpp `_extrude`, "resonance-avoidance", ported
/// from QIDI Studio through Orca): a speed at or above `max` is kept;
/// one below it goes down to `min` (if it is not lower already) from
/// the band's lower half, up to `max` from its upper half. `melts` is
/// what the hot end can melt at this line's section: EdgeSlicer sends
/// the speed down to `min` where `max` would be more than that.
pub(crate) fn out_of_resonance(speed: f64, (min, max): (f64, f64), melts: Option<f64>) -> f64 {
    if speed >= max {
        return speed;
    }
    let max_melts = melts.is_none_or(|melts| max <= melts);
    if speed < min + (max - min) / 2.0 || !max_melts {
        speed.min(min)
    } else {
        max
    }
}

fn distance(a: Point2, b: Point2) -> f64 {
    unscaled(b.x - a.x).hypot(unscaled(b.y - a.y))
}

/// The names a template knows the kinds of line by (GCode.cpp
/// `extrusion_role_to_string_for_parser`); none yet is "Mixed" there.
fn template_role(role: Option<Role>) -> &'static str {
    match role {
        Some(Role::Perimeter) => "Perimeter",
        Some(Role::ExternalPerimeter) => "ExternalPerimeter",
        Some(Role::OverhangPerimeter) => "OverhangPerimeter",
        Some(Role::OverSupportPerimeter) => "OverSupportPerimeter",
        Some(Role::SparseInfill) => "InternalInfill",
        Some(Role::SolidInfill) => "SolidInfill",
        Some(Role::TopSolidInfill) => "TopSolidInfill",
        Some(Role::BottomSurface) => "BottomSurface",
        Some(Role::BottomOverSupport) => "BottomSurfaceOverSupport",
        Some(Role::BridgeInfill | Role::InternalBridge) => "BridgeInfill",
        Some(Role::GapFill) => "GapFill",
        Some(Role::Ironing | Role::SupportIroning) => "Ironing",
        Some(Role::Skirt) => "Skirt",
        Some(Role::Brim) => "Brim",
        Some(Role::Support) => "SupportMaterial",
        Some(Role::SupportInterface) => "SupportMaterialInterface",
        Some(Role::PrimeTower | Role::PrimeLine) => "WipeTower",
        None => "Mixed",
    }
}

/// Feature names as the reference writes them (`ExtrusionEntity::role_to_string`),
/// which is what G-code viewers colour by.
pub fn role_name(role: Role) -> &'static str {
    match role {
        Role::ExternalPerimeter => "Outer wall",
        Role::Perimeter => "Inner wall",
        Role::OverhangPerimeter => "Overhang wall",
        Role::OverSupportPerimeter => "Wall over support",
        Role::SparseInfill => "Sparse infill",
        Role::SolidInfill => "Internal solid infill",
        Role::TopSolidInfill => "Top surface",
        Role::BottomSurface => "Bottom surface",
        Role::BottomOverSupport => "Bottom surface over support",
        Role::Ironing | Role::SupportIroning => "Ironing",
        Role::BridgeInfill => "Bridge",
        Role::InternalBridge => "Internal Bridge",
        Role::GapFill => "Gap infill",
        Role::Skirt => "Skirt",
        Role::Brim => "Brim",
        Role::Support => "Support",
        Role::SupportInterface => "Support interface",
        Role::PrimeTower | Role::PrimeLine => "Prime tower",
    }
}

#[cfg(test)]
mod arc_tests;
#[cfg(test)]
mod avoid_tests;
#[cfg(test)]
mod contour_tests;
#[cfg(test)]
mod ironing_tests;
#[cfg(test)]
mod scarf_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod told_tests;
