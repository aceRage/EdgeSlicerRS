//! The prime tower: a block beside the print where a nozzle just brought
//! into use lays down its first plastic, so that what oozed or dried while
//! it waited does not go into the part.
//!
//! A first working version after the reference's WipeTower2.cpp, for a
//! printer with a nozzle per filament, where nothing has to be flushed
//! between colours and every tool change primes the same `prime_volume`.
//! Kept from the reference: the line width, how deep a block a tool change
//! takes, that the tower stands on every layer up to the last tool change
//! and is never deeper above than below (a layer is as deep as it and
//! those above it need, and sits in the middle of the tower), a solid first layer, the lines
//! that carry the next layer over depth no tool change uses, the ribbed
//! wall (a tower with one is made as wide as it is deep, has a rib along
//! each diagonal that runs out past the corners, longest on the bed and
//! gone at the top, and stands where the ribs' ends put it), and the brim,
//! which follows the wall and steps in a loop a layer above the first.
//!
//! Lengths here are the reference's own: the wall's middle runs from the
//! tower's corner, so the tower's outside is half a line beyond it.
//!
//! A filament set to be rammed (`filament_multitool_ramming`) is, by the
//! nozzle being put away: a short wide line at the front of the block,
//! which the new nozzle's first line then runs on from. The wall is left
//! open where the new nozzle comes in (`wipe_tower_wall_gap`), and the
//! nozzle irons the tower flat round where it comes in before it lays its
//! first row. A block is laid move by move ([`Wipe`]), each row faster
//! than the one before up to the speed the tower is laid at, and with
//! `wipe_tower_stagger_toolchange_start` each change starts so many rows
//! further in, in turn (`toolchange_Wipe`).
//!
//! A printer of one nozzle (`single_extruder_multi_material`) is changed
//! as WipeTower2.cpp changes it there: where the project purges in the
//! tower (`purge_in_prime_tower`), each change lays down the flushing
//! volume from the filament put away to the new one
//! (`flush_volumes_matrix` times `flush_multiplier`), each block is
//! planned from its own volume, and the tools on a layer are taken in
//! the order that flushes least; otherwise the printer's own change
//! G-code flushes and the tower takes `prime_volume` (`Print.cpp`
//! `_make_wipe_tower`). A block's rows are planned by the ramming line
//! width of the filament put away (`filament_ramming_parameters`). Not
//! done there: ramming, cooling and loading the
//! filament on the tower (`enable_filament_ramming`), and flushing into
//! infill, objects or support; each is said in a note.
//!
//! A Bambu Lab printer, or one set to `wipe_tower_type` `type1`, gets the
//! reference's other tower, WipeTower.cpp ([`type1`]), which edge-engine
//! plans and lays through that module.
//!
//! A tower whose saved place no longer fits it is moved onto the bed
//! before it is planned (`place.rs`).
//!
//! With `wipe_tower_no_sparse_layers` the tower leaves out the layers that
//! have no tool change and stands only as tall as the layers it lays, each
//! one's top given with it ([`TowerLayer::z`]); the nozzle goes down to it
//! there. A plate where the toolhead would then meet what is printed is
//! refused, as the reference refuses it (`clearance.rs`).
//!
//! The tower is turned end for end about its middle on every other
//! layer, the first layer turned, as the reference turns it
//! (WipeTower2.cpp `generate`, `m_internal_rotation`), and its points are
//! written to the micrometre as the reference writes them ([`Frame`]).
//!
//! It may have a cone round it (`generate_support_cone_wall`) and stand
//! turned about its corner (`wipe_tower_rotation_angle`).

mod bands;
mod bed_edge;
mod blocks;
mod clearance;
mod interface;
mod ladder;
mod place;
mod priming;
mod shared;
pub mod type1;
mod unload;

use std::f64::consts::PI;

use edge_clip::{ClipError, Join};
use edge_config::{ConfigError, FloatOrPercent, Settings};
use edge_extrusion::{ExtrusionPath, Flow, FlowError, Role, SwapMove, TowerStroke};
use edge_geom::{ExPolygon, Point2, Polygon, scaled, unscaled};

#[cfg(test)]
use interface::EXTRA_PRIME;
use interface::{Contact, WayIn, way_in};

pub use bed_edge::BedEdge;
pub use blocks::Kind;
pub use clearance::{
    Around, Beside, CLEARANCE_ERROR, Clearance, Object, around, estimate_clears, purge_drop_clears,
    tower_clears,
};
pub use interface::{Interfaces, Material, Trigger};
pub use ladder::{Ladder, ObjectTops, PlateObject, Stand, members, plan_standing, purge_factor};
pub use place::{
    Ground, Moved, PlaceError, Room, Size, cone_reach, estimated_size, placement_box, relocate,
    relocate_laid, room,
};
pub use priming::{Primed, priming};
pub use shared::{SharedLayer, hulls_clear, shared_clearance, shared_groups, shared_tool_changes};
pub use unload::{Swapped, Swapping};

/// The tower's lines are this many nozzle diameters wide
/// (WipeTower2.hpp `Width_To_Nozzle_Ratio`).
const WIDTH_TO_NOZZLE: f64 = 1.25;
/// The wall is left open this many line widths either side of where a
/// nozzle comes in (WipeTower2.cpp `generate_support_rib_wall`).
const GAP_HALF: f64 = 2.5;

/// How near two figures of the tower's are taken to be the same
/// (WipeTower2.cpp `WT_EPSILON`).
const WT_EPSILON: f64 = 1e-3;
/// How many places in turn a tool change's rows may start at
/// (WipeTower2.cpp `wipe_tower_stagger_slots`).
const STAGGER_SLOTS: usize = 17;
/// How long a line a nozzle coming in lays before it irons the tower,
/// in mm, and the speeds it irons at, in mm/s: 600 mm/min back over that
/// line and round the spiral, 240 forward again (`toolchange_Wipe`,
/// `flat_iron_speed`).
const IRON_LENGTH: f64 = 3.0;
const IRON_BACK_SPEED: f64 = 10.0;
const IRON_SLOW_SPEED: f64 = 4.0;
const IRON_SPEED: f64 = 10.0;

/// A rib's corners, and where it leaves the tower's sides, are rounded to
/// arcs of this many mm (WipeTower2.cpp `rounding_polygon`), each drawn
/// in this many pieces (`arc_fit_size`).
const ROUNDING: f64 = 2.0;
const ARC_PIECES: usize = 20;

/// What stands round the tower.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wall {
    /// A plain box.
    Box,
    /// A box with a rib along each diagonal (`wipe_tower_wall_type` at
    /// `rib`).
    Ribs {
        /// How wide a rib is (`wipe_tower_rib_width`).
        width: f64,
        /// How much longer than the tower's diagonal a rib is on the bed,
        /// both ends together (`wipe_tower_extra_rib_length`).
        extra: f64,
        /// Whether its corners are rounded (`wipe_tower_fillet_wall`).
        rounded: bool,
    },
    /// A box with a cone round it that narrows to the tower's top
    /// (`cone`), its apex angle in degrees (`wipe_tower_cone_angle`).
    Cone { angle: f64 },
}

/// The radius of a tower's cone on the bed and how much narrower than round
/// it is from left to right (WipeTower2.cpp `get_wipe_tower_cone_base`).
pub(crate) fn cone_base(width: f64, height: f64, depth: f64, angle: f64) -> (f64, f64) {
    let radius = (angle / 2.0).to_radians().tan() * height;
    let half = 0.66 * width / 2.0;
    let diagonal = half.hypot(depth / 2.0);
    if radius <= diagonal {
        return (radius, 1.0);
    }
    let slope = depth / (2.0 * half);
    let past = (radius - diagonal) * 0.5 * depth / diagonal;
    (radius, (half + past / slope + past * slope) / half)
}

/// The box round points, as min x, min y, max x, max y.
pub(crate) fn bounds(points: impl IntoIterator<Item = (f64, f64)>) -> [f64; 4] {
    points.into_iter().fold(
        [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
        |[a, b, c, d], (x, y)| [a.min(x), b.min(y), c.max(x), d.max(y)],
    )
}

/// How a filament is rammed before its nozzle is put away: pushed out
/// fast, so that what is left in the nozzle comes away clean.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ramming {
    /// How much, in mm³ (`filament_multitool_ramming_volume`).
    pub volume: f64,
    /// How fast, in mm³ a second (`filament_multitool_ramming_flow`).
    pub flow: f64,
}

/// What can go wrong planning a tower.
#[derive(Debug, thiserror::Error)]
pub enum TowerError {
    #[error(transparent)]
    Flow(#[from] FlowError),
    #[error(transparent)]
    Clip(#[from] ClipError),
}

/// The settings the tower depends on. Defaults are the reference's
/// (PrintConfig.cpp). Lengths are in mm.
#[derive(Clone, Debug, PartialEq)]
pub struct TowerSettings {
    pub enabled: bool,
    /// The front left corner of the ground the wall takes on the bed,
    /// ribs included, measured to the middle of the wall's line.
    pub x: f64,
    pub y: f64,
    pub width: f64,
    /// How much plastic a nozzle lays down after a tool change, in mm³.
    pub prime_volume: f64,
    /// Below 0 it is by the tower's height, up to 8 mm at 100 mm, as Qidi's
    /// and Flashforge's processes have it.
    pub brim_width: f64,
    pub nozzle_diameter: f64,
    /// The nozzle each filament prints from, counting from 0, where they
    /// are of several sizes: its ram and its purge are laid at that one's
    /// width, and the rest of the tower at `nozzle_diameter`'s
    /// (WipeTower2.cpp `tool_line_width`). Empty where they are of one size.
    pub filament_nozzles: Vec<f64>,
    /// How far apart a block's rows are, in line widths, above the first layer.
    pub extra_spacing: f64,
    /// How much more plastic than usual a block's lines carry.
    pub extra_flow: f64,
    /// The furthest apart the lines across unused depth may be, since the
    /// layer above is laid over them.
    pub bridging: f64,
    pub wall: Wall,
    /// Whether the wall is left open where a nozzle comes into the tower
    /// (`wipe_tower_wall_gap`).
    pub wall_gap: bool,
    /// What is done where one material is purged onto another
    /// (`wipe_tower_interface_temp` and what goes with it); not for Bambu's
    /// tower.
    pub interfaces: Interfaces,
    /// A ramming line is this many tower lines wide, and a block is
    /// planned as if one ran down each of its sides
    /// (`ramming_line_width_ratio`).
    pub ram_width: f64,
    /// On a printer of one nozzle, each filament's own ramming line
    /// width in tower lines, in place of `ram_width`
    /// (`filament_ramming_parameters`); empty otherwise.
    pub ram_widths: Vec<f64>,
    /// How each filament is rammed, in the settings' order; none for one
    /// that is not.
    pub ramming: Vec<Option<Ramming>>,
    /// On a printer of one nozzle that rams, how it swaps filaments over
    /// the tower; `ramming` is then what it lays doing so.
    pub swapping: Option<Swapping>,
    /// Whether the brim goes on above the first layer, a loop narrower
    /// each layer (`prime_tower_brim_chamfer`), and from how wide at most.
    pub brim_chamfer: bool,
    pub brim_chamfer_max: f64,
    /// One nozzle takes every filament in turn
    /// (`single_extruder_multi_material`).
    pub single_nozzle: bool,
    /// The printer rams (`enable_filament_ramming`), which with a filament
    /// set to be rammed has the last one unloaded over the tower when the
    /// print is done ([`FinalPurge`]).
    pub printer_ramming: bool,
    /// The printer gets the reference's other tower, WipeTower.cpp's: a
    /// Bambu Lab printer, or one set to it (`wipe_tower_type` `type1`;
    /// Print.cpp `wipe_tower_type`).
    pub bambu_tower: bool,
    /// A change lays down the flushing volume from the filament put away
    /// to the new one, not `prime_volume`: one nozzle, purging in the
    /// tower (`purge_in_prime_tower`), and WipeTower2's tower
    /// (Print.cpp `_make_wipe_tower`).
    pub purge_in_tower: bool,
    /// The tools on a layer are taken in the order that flushes least,
    /// by `flush_volumes_matrix`, and not as if every change cost
    /// `prime_volume`: on one nozzle, whether the flush goes into the
    /// tower or is purged by the printer's own G-code (as the reference
    /// orders them since aceRage/EdgeSlicer#1477), and with Bambu's tower
    /// (ToolOrdering.cpp `reorder_extruders_for_minimum_flush_volume`).
    pub order_by_flush: bool,
    /// `flush_volumes_matrix` as given: mm³ from filament i to filament
    /// j at `i * n + j`; on a printer of two nozzles maybe a matrix to
    /// each nozzle, one after the other (`n × n` values each, as Bambu
    /// Studio writes an H2D project).
    pub flush_matrix: Vec<f64>,
    /// How many filaments the project has (`filament_colour`), which
    /// sizes the matrix; 0 where none is said, and the matrix is read as
    /// one square.
    pub filaments: usize,
    pub flush_multiplier: f64,
    /// Each nozzle's own multiplier where changes flush fast
    /// (`flush_multiplier_fast`); empty where [`Self::flush_multiplier`] is
    /// every nozzle's.
    pub nozzle_multipliers: Vec<f64>,
    /// The least each filament lays on the tower when it is flushed in
    /// it, in mm³ (`filament_minimal_purge_on_wipe_tower`).
    pub minimal_purge: Vec<f64>,
    /// Each tool change's rows start somewhere else in its block, in
    /// turn, above the tower's first layer
    /// (`wipe_tower_stagger_toolchange_start`).
    pub stagger: bool,
    /// How fast the tower is laid on its first layer, in mm/s
    /// (`initial_layer_speed`).
    pub first_layer_speed: f64,
    /// The fastest a nozzle purges on the tower, in mm/s
    /// (`wipe_tower_max_purge_speed`).
    pub max_purge_speed: f64,
    /// The print's sparse infill speed, which the purge is held to as well
    /// (`sparse_infill_speed`), in mm/s.
    pub infill_speed: f64,
    /// How much of the tower each filament irons flat as its nozzle comes
    /// in, in mm² (`filament_tower_ironing_area`).
    pub iron_areas: Vec<f64>,
    /// Each kind of material has a part of the tower's depth to itself,
    /// so that nothing is purged onto another kind
    /// (`wipe_tower_material_blocks`), where the filaments on the tower
    /// are of more than one.
    pub material_blocks: bool,
    /// What kind each filament is.
    pub kinds: Vec<Kind>,
    /// `wipe_tower_filament` says which filament lays the tower's wall
    /// and fill, where a layer changes to it.
    pub forced_filament: bool,
    /// The wall is set to be a cone (`wipe_tower_wall_type`), which is
    /// laid as a box here.
    pub cone_wall: bool,
    /// The tower leaves out the layers with no tool change, and stands
    /// only as tall as the layers it lays: `wipe_tower_no_sparse_layers`,
    /// unless a smooth timelapse wants a tower on every layer
    /// (WipeTower.cpp `wipe_tower_sparse_layers_skipped`).
    pub skip_sparse: bool,
    /// Whether a print in one filament has a tower too, one that nothing is
    /// purged into: for the photos of a smooth timelapse, taken before the
    /// head wipes on it, on every layer (Print.cpp `has_wipe_tower`). Not in
    /// vase mode, whose outline goes up without a stop.
    pub idle: bool,
    /// The loops laid inside the tower's wall on every layer for the time
    /// they take (`consistent_layer_time_tower`, `_tower_loops`), in a print
    /// in one filament with its layers brought to one time
    /// (ConsistentLayerTime.cpp `consistent_layer_time_tower_possible`):
    /// the tower is then [`Self::idle`] too, whichever it is. None where
    /// there is no such tower; for the pipeline to take out
    /// ([`Self::several`]) where several filaments print.
    pub time_loops: Option<usize>,
    /// Whether it stands for the photos of a smooth timelapse.
    pub smooth: bool,
    /// A run of the tower's layers with no tool change is laid as one
    /// thicker layer (`wipe_tower_sparse_layers_combination`), no thicker
    /// than this, by filament: the `max_layer_height` of its nozzle. Empty
    /// where they are laid one by one (WipeTower.cpp
    /// `wipe_tower_sparse_layers_combined`).
    pub combined_most: Vec<f64>,
    /// Bambu's tower takes what a change flushes too, over what it primes,
    /// instead of the printer's change G-code: `flush_into_prime_tower`,
    /// on the printers that can ([`flush_into_tower_supported`]).
    pub flush_into_tower: bool,
    /// How far the tower is turned about its corner, counter-clockwise, in
    /// degrees (`wipe_tower_rotation_angle`); Bambu's is not
    /// (WipeTowerEstimate.cpp `wipe_tower_rotation_deg`).
    pub turned: f64,
    /// Settings present in the input that are not honoured, each with what
    /// is done instead.
    pub unsupported: Vec<String>,
}

/// One tool change for the tower to plan.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Change {
    /// How the filament put away is rammed, when it is.
    pub ram: Option<Ramming>,
    /// What the new filament lays down, in mm³.
    pub volume: f64,
    /// The new filament, counting from 0.
    pub filament: usize,
    /// The filament put away, counting from 0; none for the first.
    pub old: Option<usize>,
}

impl Default for TowerSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            x: 15.0,
            y: 220.0,
            width: 60.0,
            prime_volume: 45.0,
            brim_width: 3.0,
            nozzle_diameter: 0.4,
            filament_nozzles: Vec::new(),
            extra_spacing: 1.0,
            extra_flow: 1.0,
            bridging: 10.0,
            wall: Wall::Box,
            wall_gap: true,
            interfaces: Interfaces::default(),
            ram_width: 2.0,
            ram_widths: Vec::new(),
            ramming: Vec::new(),
            swapping: None,
            brim_chamfer: true,
            brim_chamfer_max: 4.0,
            single_nozzle: true,
            printer_ramming: true,
            bambu_tower: false,
            purge_in_tower: true,
            order_by_flush: true,
            flush_matrix: Vec::new(),
            filaments: 0,
            flush_multiplier: 1.0,
            nozzle_multipliers: Vec::new(),
            minimal_purge: Vec::new(),
            stagger: false,
            first_layer_speed: 30.0,
            max_purge_speed: 90.0,
            infill_speed: 100.0,
            iron_areas: Vec::new(),
            material_blocks: false,
            kinds: Vec::new(),
            forced_filament: false,
            cone_wall: false,
            skip_sparse: false,
            idle: false,
            time_loops: None,
            smooth: false,
            combined_most: Vec::new(),
            flush_into_tower: false,
            turned: 0.0,
            unsupported: Vec::new(),
        }
    }
}

/// The lines a tool change is laid with, in mm.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Beads {
    /// The width of the ram's.
    ram: f64,
    /// How far apart the ram's rows are, in its line widths.
    step: f64,
    /// The width of the purge's, before `wipe_tower_extra_flow`.
    wipe: f64,
}

/// How many filaments the settings describe: presets named for a bare model
/// give each a diameter, but the printer's one colour may stand for all.
fn filament_count(settings: &Settings) -> usize {
    let long = |key: &str| settings.texts(key).map_or(0, <[String]>::len);
    long("filament_colour").max(long("filament_diameter"))
}

/// Print.cpp `is_BBL_printer`, as the command line sets it: the printer
/// model's name, or failing that the preset's.
fn is_bambu_printer(settings: &Settings) -> bool {
    settings
        .text("printer_model")
        .filter(|model| !model.is_empty())
        .or(settings.text("printer_settings_id"))
        .is_some_and(|name| name.starts_with("Bambu Lab"))
}

/// Whether the tower is Bambu's (`wipe_tower_type` Type 1, and always on
/// its printers).
pub fn is_bambu_tower(settings: &Settings) -> bool {
    is_bambu_printer(settings) || settings.text("wipe_tower_type") == Some("type1")
}

impl TowerSettings {
    /// Reads what is present; anything absent keeps its default. The
    /// tower's place is kept per plate, and `plate` picks which.
    pub fn from_settings(settings: &Settings, plate: usize) -> Result<Self, ConfigError> {
        let defaults = Self::default();
        let number = |key: &str, default: f64| -> Result<f64, ConfigError> {
            Ok(settings.float(key)?.unwrap_or(default))
        };
        let placed = |key: &str, default: f64| -> Result<f64, ConfigError> {
            Ok(settings
                .floats(key)?
                .and_then(|values| values.get(plate).or(values.first()).copied().flatten())
                .unwrap_or(default))
        };
        // A speed the process may give as a list, one for each extruder.
        let first_of = |key: &str, default: f64| -> Result<f64, ConfigError> {
            Ok(settings
                .floats(key)?
                .and_then(|values| values.first().copied().flatten())
                .unwrap_or(default))
        };
        let share = |key: &str, default: f64| -> Result<f64, ConfigError> {
            Ok(match settings.float_or_percent(key)? {
                Some(FloatOrPercent::Percent(percent) | FloatOrPercent::Value(percent)) => {
                    percent / 100.0
                }
                None => default,
            })
        };
        let enabled = settings
            .flag("enable_prime_tower")?
            .unwrap_or(defaults.enabled);
        // A smooth timelapse photographs the tower on every layer, so none
        // is left out then (WipeTower.cpp `wipe_tower_sparse_layers_skipped`).
        let skip_sparse = enabled
            && settings
                .flag("wipe_tower_no_sparse_layers")?
                .unwrap_or(false)
            && settings.text("timelapse_type") != Some("1");
        // Nor are layers laid as one then, or where they are left out.
        let combined = enabled
            && !skip_sparse
            && settings.flag("wipe_tower_sparse_layers_combination")? == Some(true)
            && settings.text("timelapse_type") != Some("1");
        let bambu = is_bambu_printer(settings);
        let bambu_tower = is_bambu_tower(settings);
        let mut unsupported = Vec::new();
        if enabled
            && bambu_tower
            && let Some(value) = settings.text("wipe_tower_rotation_angle")
            && settings.float("wipe_tower_rotation_angle")? != Some(0.0)
        {
            unsupported.push(format!(
                "wipe_tower_rotation_angle \"{value}\": the tower stands square to the bed"
            ));
        }
        // A filament is rammed when it is set to be and has something to
        // ram with (WipeTower2.cpp `set_extruder`).
        let list = |key: &str| -> Result<Vec<Option<f64>>, ConfigError> {
            Ok(settings.floats(key)?.unwrap_or_default())
        };
        let (volumes, flows) = (
            list("filament_multitool_ramming_volume")?,
            list("filament_multitool_ramming_flow")?,
        );
        let ramming: Vec<Option<Ramming>> = settings
            .texts("filament_multitool_ramming")
            .map(|rammed| {
                // A filament the lists have no entry for goes by the first.
                (0..rammed.len().max(filament_count(settings)))
                    .filter_map(|filament| rammed.get(filament).or(rammed.first()))
                    .enumerate()
                    .map(|(filament, rammed)| {
                        let of = |values: &[Option<f64>]| {
                            values
                                .get(filament)
                                .or(values.first())
                                .copied()
                                .flatten()
                                .unwrap_or(10.0)
                        };
                        let (volume, flow) = (of(&volumes), of(&flows));
                        (rammed == "1" && volume > 0.0 && flow > 0.0)
                            .then_some(Ramming { volume, flow })
                    })
                    .collect()
            })
            .unwrap_or_default();
        // A printer of one nozzle (Print.cpp `_make_wipe_tower`,
        // ToolOrdering.cpp `reorder_extruders_for_minimum_flush_volume`).
        let single_nozzle = settings
            .flag("single_extruder_multi_material")?
            .unwrap_or(defaults.single_nozzle);
        let count = filament_count(settings).max(1);
        let rams = settings
            .flag("enable_filament_ramming")?
            .unwrap_or(defaults.printer_ramming);
        let swapping = match enabled && single_nozzle && rams && !bambu_tower {
            true => Some(Swapping::from_settings(settings, count)?),
            false => None,
        };
        // One nozzle rams by its printer's switch, not by the filament's.
        let ramming = if single_nozzle && !bambu_tower {
            let of = |own: &Swapped| Ramming {
                volume: own.volume(),
                flow: own.ram.first().copied().unwrap_or(0.0),
            };
            (swapping.iter().flat_map(|all| &all.filaments))
                .map(|own| Some(of(own)))
                .collect()
        } else {
            ramming
        };
        let combined_most = match combined && !bambu_tower {
            true => most_by_filament(settings, count, single_nozzle)?,
            false => Vec::new(),
        };
        let purge_in = settings.flag("purge_in_prime_tower")?.unwrap_or(true);
        let purge_in_tower = single_nozzle && purge_in && !bambu_tower;
        let flush_matrix: Vec<f64> = settings
            .floats("flush_volumes_matrix")
            .ok()
            .flatten()
            .unwrap_or_default()
            .into_iter()
            .map(|volume| volume.unwrap_or(0.0))
            .collect();
        let flush_multiplier = (settings.flush_multiplier()).unwrap_or(defaults.flush_multiplier);
        let nozzle_multipliers = match settings.flushes_fast() {
            true => (0..settings.texts("nozzle_diameter").map_or(1, <[String]>::len))
                .map(|nozzle| settings.flush_multiplier_on(nozzle).unwrap_or(1.0))
                .collect(),
            false => Vec::new(),
        };
        let wall_kind = match settings.text("wipe_tower_wall_type") {
            Some("rib") => Some("rib"),
            Some("cone") => Some("cone"),
            _ => None,
        };
        let max_purge_speed = number("wipe_tower_max_purge_speed", defaults.max_purge_speed)?;
        if enabled && bambu_tower {
            let on = |key: &str| settings.text(key).is_some_and(|value| value != "0");
            // Bambu's own interface switch (`enable_tower_interface_features`)
            // is followed where it acts, on printers of two nozzles
            // (edge-tower `type1`); Edge's own options are not on its tower.
            for key in [
                "wipe_tower_interface_temp",
                "wipe_tower_interface_run_in",
                "wipe_tower_interface_extra_prime",
            ] {
                if on(key) {
                    unsupported.push(format!(
                        "{key} \"1\": not done on Bambu Lab's tower; a change between two kinds of \
                         filament is primed on it as any other"
                    ));
                }
            }
            // The tower of every other printer has no such run-in.
            if on("wipe_tower_interface_run_in")
                && settings.text("wipe_tower_run_in_trigger") == Some("nozzle_change")
            {
                unsupported.push(
                    "wipe_tower_run_in_trigger \"nozzle_change\": not done; a change to the other \
                     nozzle starts on the tower"
                        .to_owned(),
                );
            }
        }
        // Every layer of it has to be there: not with those without a
        // change left out or laid as one, which a smooth timelapse does not
        // do.
        let on = |key: &str| Ok::<_, ConfigError>(settings.flag(key)? == Some(true));
        let timed = enabled
            && on("consistent_layer_time")?
            && settings.flag("consistent_layer_time_tower")? != Some(false)
            && !on("spiral_mode")?
            && settings.text("print_sequence") != Some("by object")
            && (settings.text("timelapse_type") == Some("1")
                || !on("wipe_tower_no_sparse_layers")?
                    && !on("wipe_tower_sparse_layers_combination")?);
        // The other tower is for them too, where the printer has G-code that
        // takes one: the reference plans only its first layer (Print.cpp
        // `_make_wipe_tower` stops before the first layer with no
        // `wipe_tower_partitions`), under photos to the top of the print.
        let smooth = enabled
            && (bambu_tower
                || (settings.text("time_lapse_gcode"))
                    .is_some_and(|template| !template.trim().is_empty()))
            && settings.text("timelapse_type") == Some("1")
            && settings.flag("spiral_mode")? != Some(true);
        let time_loops = if timed {
            Some(number("consistent_layer_time_tower_loops", 2.0)?.max(0.0) as usize)
        } else {
            None
        };
        let wall_gap = (settings.flag("wipe_tower_wall_gap")?).unwrap_or(defaults.wall_gap);
        Ok(Self {
            enabled,
            x: placed("wipe_tower_x", defaults.x)?,
            y: placed("wipe_tower_y", defaults.y)?,
            width: number("prime_tower_width", defaults.width)?,
            prime_volume: number("prime_volume", defaults.prime_volume)?,
            brim_width: number("prime_tower_brim_width", defaults.brim_width)?,
            nozzle_diameter: settings
                .floats("nozzle_diameter")?
                .and_then(|nozzles| nozzles.first().copied().flatten())
                .unwrap_or(defaults.nozzle_diameter),
            filament_nozzles: Vec::new(),
            extra_spacing: share("wipe_tower_extra_spacing", defaults.extra_spacing)?.max(0.5),
            extra_flow: share("wipe_tower_extra_flow", defaults.extra_flow)?.max(0.1),
            bridging: number("wipe_tower_bridging", defaults.bridging)?.max(1.0),
            wall: if wall_kind == Some("rib") {
                Wall::Ribs {
                    width: number("wipe_tower_rib_width", 8.0)?.max(0.0),
                    extra: number("wipe_tower_extra_rib_length", 0.0)?.max(0.0),
                    rounded: settings.flag("wipe_tower_fillet_wall")?.unwrap_or(true),
                }
            } else if wall_kind == Some("cone") && !bambu_tower {
                Wall::Cone {
                    angle: number("wipe_tower_cone_angle", 30.0)?.clamp(0.0, 90.0),
                }
            } else {
                Wall::Box
            },
            wall_gap,
            interfaces: match enabled && !bambu_tower {
                true => Interfaces::from_settings(settings, wall_gap)?,
                false => Interfaces::default(),
            },
            ram_width: number("ramming_line_width_ratio", defaults.ram_width)?.max(1.0),
            ram_widths: if single_nozzle && !bambu_tower {
                settings
                    .texts("filament_ramming_parameters")
                    .unwrap_or_default()
                    .iter()
                    .map(|parameters| {
                        let first = parameters.trim_matches('"').split_whitespace().next();
                        Ok(match first {
                            Some(width) => {
                                width.parse::<f64>().map_err(|_| ConfigError::BadValue {
                                    key: "filament_ramming_parameters".to_owned(),
                                    found: parameters.clone(),
                                    expected: "numbers",
                                })? / 100.0
                            }
                            None => 1.0,
                        })
                    })
                    .collect::<Result<_, ConfigError>>()?
            } else {
                Vec::new()
            },
            ramming,
            swapping,
            brim_chamfer: settings
                .flag("prime_tower_brim_chamfer")?
                .unwrap_or(defaults.brim_chamfer),
            brim_chamfer_max: number(
                "prime_tower_brim_chamfer_max_width",
                defaults.brim_chamfer_max,
            )?
            .max(0.0),
            single_nozzle,
            printer_ramming: settings
                .flag("enable_filament_ramming")?
                .unwrap_or(defaults.printer_ramming),
            bambu_tower,
            purge_in_tower,
            order_by_flush: single_nozzle || bambu_tower,
            flush_matrix,
            filaments: filament_count(settings),
            flush_multiplier,
            nozzle_multipliers,
            minimal_purge: list("filament_minimal_purge_on_wipe_tower")?
                .into_iter()
                .map(|volume| volume.unwrap_or(15.0))
                .collect(),
            stagger: settings
                .flag("wipe_tower_stagger_toolchange_start")?
                .unwrap_or(defaults.stagger),
            // A speed of 0 is the reference's "work it out", which the
            // tower takes as these (WipeTower2.cpp, its constructor).
            first_layer_speed: Some(first_of("initial_layer_speed", defaults.first_layer_speed)?)
                .filter(|speed| *speed > 0.0)
                .unwrap_or(30.0),
            max_purge_speed,
            infill_speed: Some(first_of("sparse_infill_speed", defaults.infill_speed)?)
                .filter(|speed| *speed > 0.0)
                .unwrap_or(80.0),
            iron_areas: list("filament_tower_ironing_area")?
                .into_iter()
                .map(|area| area.unwrap_or(4.0))
                .collect(),
            material_blocks: !bambu_tower
                && settings
                    .flag("wipe_tower_material_blocks")?
                    .unwrap_or(false),
            kinds: kinds(settings)?,
            forced_filament: number("wipe_tower_filament", 0.0)? > 0.0,
            cone_wall: wall_kind == Some("cone"),
            skip_sparse,
            idle: time_loops.is_some() || smooth,
            time_loops,
            smooth,
            combined_most,
            flush_into_tower: enabled
                && bambu
                && settings.flag("flush_into_prime_tower")? == Some(true)
                && (settings.text("printer_model")).is_some_and(flush_into_tower_supported),
            turned: if enabled && !bambu_tower {
                number("wipe_tower_rotation_angle", 0.0)?
            } else {
                0.0
            },
            unsupported,
        })
    }

    /// The same with several filaments in the print, whose layers are not
    /// brought to one time.
    pub fn several(&mut self) {
        if self.time_loops.take().is_some() {
            self.idle = self.smooth;
        }
    }

    /// `flush_volumes_matrix` from filament `old` to filament `new`
    /// (counting from 0), as given, in the matrix of `nozzle` (from 0)
    /// where the project carries one to each nozzle of its `filaments`
    /// filaments (the last for a nozzle past them); none where the matrix
    /// does not reach. A matrix not sized by the filaments is read as one
    /// square, as in the reference (`flush_matrix_layout`).
    fn flush_in(&self, old: usize, new: usize, nozzle: usize, filaments: usize) -> Option<f64> {
        let square = filaments * filaments;
        if square > 0
            && !self.flush_matrix.is_empty()
            && self.flush_matrix.len().is_multiple_of(square)
        {
            let nozzle = nozzle.min(self.flush_matrix.len() / square - 1);
            return (old < filaments && new < filaments)
                .then(|| self.flush_matrix[nozzle * square + old * filaments + new]);
        }
        let count = ((self.flush_matrix.len() as f64).sqrt() + 1e-9) as usize;
        (old < count && new < count).then(|| self.flush_matrix[old * count + new])
    }

    /// [`Self::flush_in`] the first nozzle's matrix.
    fn flush(&self, old: usize, new: usize) -> Option<f64> {
        self.flush_in(old, new, 0, self.filaments)
    }

    /// What a change from filament `old` to filament `new` (counting from
    /// 0) lays down on the tower, in mm³: the flushing volume times the
    /// multiplier where the project purges in the tower, `prime_volume`
    /// otherwise (Print.cpp `_make_wipe_tower`), and never less than the
    /// new filament's `filament_minimal_purge_on_wipe_tower`. A pair the
    /// matrix does not reach takes `prime_volume`. Worked in single
    /// precision, as there.
    pub fn wipe_volume(&self, old: usize, new: usize) -> f64 {
        self.wipe_volume_on(old, new, 0)
    }

    /// [`Self::wipe_volume`] on a printer of more than one nozzle: from
    /// the matrix of `nozzle` (from 0), the new filament's, where the
    /// project carries one to each nozzle.
    pub fn wipe_volume_on(&self, old: usize, new: usize, nozzle: usize) -> f64 {
        match (self.flush_in(old, new, nozzle, self.filaments)).filter(|_| self.purge_in_tower) {
            Some(volume) => {
                let least = self.least_purge(new);
                let flushed = volume as f32 * self.multiplier_on(nozzle) as f32 - least;
                f64::from(flushed.max(0.0) + least)
            }
            None => self.prime_volume,
        }
    }

    /// What a flush into `nozzle` (from 0) is multiplied by.
    fn multiplier_on(&self, nozzle: usize) -> f64 {
        (self.nozzle_multipliers.get(nozzle).copied()).unwrap_or(self.flush_multiplier)
    }

    /// What a change flushes that may go into the print instead, in mm³ and
    /// single precision (Print.cpp `_make_wipe_tower`): on Bambu's tower the
    /// flushing volume times the multiplier, on the other, where the project
    /// purges in it, what of that is over [`Self::least_purge`]. None where
    /// nothing is flushed so.
    pub fn flushed_on(&self, old: usize, new: usize, nozzle: usize) -> Option<f32> {
        if !self.enabled || !(self.bambu_tower || self.purge_in_tower) {
            return None;
        }
        let volume = self.flush_in(old, new, nozzle, self.filaments)?;
        let flushed = (f64::from(volume as f32) * self.multiplier_on(nozzle)) as f32;
        Some(match self.bambu_tower {
            true => flushed,
            false => flushed - self.least_purge(new),
        })
    }

    /// The least a change onto filament `new` lays on the tower, in mm³
    /// (`filament_minimal_purge_on_wipe_tower`).
    pub fn least_purge(&self, new: usize) -> f32 {
        (self.minimal_purge.get(new))
            .or(self.minimal_purge.first())
            .copied()
            .unwrap_or(15.0) as f32
    }

    /// What going from filament `old` to filament `new` (counting from 0)
    /// costs when the tools on a layer are put in order: the flushing
    /// volume as given where the order goes by it, `prime_volume`
    /// otherwise (ToolOrdering.cpp
    /// `reorder_extruders_for_minimum_flush_volume`).
    pub fn change_cost(&self, old: usize, new: usize) -> f32 {
        match self.flush(old, new).filter(|_| self.order_by_flush) {
            Some(volume) => volume as f32,
            None => self.prime_volume as f32,
        }
    }

    /// [`Self::change_cost`] on a printer of more than one nozzle, where
    /// the project may carry a flush matrix to each nozzle (`filaments` ×
    /// `filaments` values each, one after the other, as Bambu Studio
    /// writes an H2D project): that of `nozzle` (from 0), the nozzle the
    /// new filament prints from. A project of one matrix is read as
    /// [`Self::change_cost`] reads it, for every nozzle.
    pub fn change_cost_on(&self, old: usize, new: usize, nozzle: usize, filaments: usize) -> f32 {
        match self
            .flush_in(old, new, nozzle, filaments)
            .filter(|_| self.order_by_flush)
        {
            Some(volume) => volume as f32,
            None => self.prime_volume as f32,
        }
    }

    /// A tower line on a layer `height` mm thick.
    pub fn flow(&self, height: f64) -> Result<Flow, FlowError> {
        Flow::new(
            WIDTH_TO_NOZZLE * self.nozzle_diameter,
            height,
            self.nozzle_diameter,
        )
    }

    /// What one tool change takes of a tower `span` mm wide on a layer
    /// `height` mm thick, when the filament put away is rammed as `ram`
    /// says and the new one lays down `volume` mm³ (WipeTower2.cpp
    /// `set_toolchange`, `get_wipe_depth`): rows enough, across a width a
    /// little less than the tower's, to lay down `volume`, after the rows
    /// the ram takes.
    #[cfg(test)]
    fn planned(
        &self,
        span: f64,
        height: f64,
        first_layer: bool,
        ram: Option<Ramming>,
        volume: f64,
    ) -> Planned {
        self.planned_by(span, height, first_layer, ram, volume, self.beads(None, 0))
    }

    /// The width of a tower line of filament `tool`'s, counting from 0.
    fn line_of(&self, tool: usize) -> f64 {
        WIDTH_TO_NOZZLE * self.nozzle_of(tool)
    }

    /// The nozzle that lays it.
    fn nozzle_of(&self, tool: usize) -> f64 {
        let nozzle = self.filament_nozzles.get(tool).copied();
        nozzle.unwrap_or(self.nozzle_diameter)
    }

    /// The lines of a change from filament `old` to `new`: the ram is laid
    /// by the nozzle going out and the purge by the one coming in.
    fn beads(&self, old: Option<usize>, new: usize) -> Beads {
        let out = old.map_or(WIDTH_TO_NOZZLE * self.nozzle_diameter, |old| {
            self.line_of(old)
        });
        Beads {
            ram: out * self.ram_ratio(old),
            step: self.ram_step(old),
            wipe: self.line_of(new),
        }
    }

    /// [`Self::planned`], with lines as `beads` says.
    fn planned_by(
        &self,
        span: f64,
        height: f64,
        first_layer: bool,
        ram: Option<Ramming>,
        volume: f64,
        beads: Beads,
    ) -> Planned {
        let line = WIDTH_TO_NOZZLE * self.nozzle_diameter;
        let Beads {
            ram: wide,
            step,
            wipe,
        } = beads;
        let per_mm = |width: f64| height * (width - height * (1.0 - PI / 4.0));
        let across = (span - line - 2.0 * wide).max(line);
        let (ram_length, ramming, first_wipe, ramming32) = match ram {
            Some(ram) => {
                let length = ram.volume / per_mm(wide);
                let rows = (length / across).ceil().max(1.0);
                // The new nozzle's first line finishes the ram's last row.
                let over = length - (length / across).floor() * across;
                (
                    length,
                    rows * wide * step * self.extra_spacing,
                    across - over,
                    rows as f32 * wide as f32 * step as f32 * self.extra_spacing as f32,
                )
            }
            None => (0.0, 0.0, 0.0, 0.0),
        };
        let already = first_wipe * per_mm(wipe * self.extra_flow);
        let length = ((volume - already) / per_mm(wipe) / self.extra_flow).max(0.0);
        let rows = (length / across).floor() + 1.0;
        Planned {
            ram_length,
            ramming,
            first_wipe,
            wiping: rows * wipe * self.row_step(first_layer),
            ramming32,
            wiping32: rows as f32 * wipe as f32 * self.row_step32(first_layer),
        }
    }

    /// What kind filament `tool`, counting from 0, is.
    fn kind(&self, tool: usize) -> Kind {
        self.kinds.get(tool).copied().unwrap_or_default()
    }

    /// How far in the rows of a layer's `index`th change start, of `rows`
    /// mm of them `line` wide (WipeTower2.cpp `stagger_offset_for`): never
    /// on the tower's first layer.
    fn stagger_in(&self, layer: usize, index: usize, rows: f64, line: f64) -> f64 {
        if !self.stagger || layer == 0 {
            return 0.0;
        }
        let step = line * self.row_step(false);
        let room = (rows - 4.0 * line * self.extra_flow).max(0.0);
        (stagger_slot(layer, index) as f64 * step).min(room)
    }

    /// How much of the tower's depth a tool change with no ramming takes.
    #[cfg(test)]
    fn block_depth(&self, span: f64, height: f64, first_layer: bool) -> f64 {
        self.planned(span, height, first_layer, None, self.prime_volume)
            .depth()
    }

    /// The speed a block's rows build up to, in mm/min, worked in single
    /// precision as there: on the first layer that layer's speed, above
    /// it the purge speed held to the infill's (WipeTower2.cpp
    /// `toolchange_Wipe`).
    fn wipe_target(&self, first_layer: bool) -> f32 {
        let first = self.first_layer_speed as f32 * 60.0;
        let purge = self.max_purge_speed as f32 * 60.0;
        if first_layer {
            first
        } else {
            purge.min(self.infill_speed as f32 * 60.0)
        }
    }

    /// Where a nozzle that comes in to a block with a staggered start
    /// irons the tower: up to four half lines either side of where it
    /// is, by the block's `slot`, and clear of the block's sides
    /// (WipeTower2.cpp `toolchange_Wipe`, `staggered_ironing_center_x`).
    fn iron_middle(&self, x: f64, area: f64, left: f64, right: f64, slot: usize) -> f64 {
        let line = WIDTH_TO_NOZZLE * self.nozzle_diameter;
        let shift = ((slot % 9) as f64 - 4.0) * 0.5 * line;
        let reach = f64::from(((area.max(0.0) as f32).sqrt() / line as f32 / 2.0).ceil()) * line;
        let margin = (1.5 * line).max(reach + 0.5 * line);
        let (low, high) = (left + margin, right - margin);
        if low > high {
            x
        } else {
            (x + shift).clamp(low, high)
        }
    }

    /// How many tower lines wide a ramming line is, and so how much
    /// narrower than the tower a block's rows are planned, for a change
    /// from filament `old`: on one nozzle the first figure of that
    /// filament's `filament_ramming_parameters` (WipeTower2.cpp
    /// `set_extruder`), otherwise `ramming_line_width_ratio`.
    fn ram_ratio(&self, old: Option<usize>) -> f64 {
        old.and_then(|old| self.ram_widths.get(old).or(self.ram_widths.first()))
            .copied()
            .unwrap_or(self.ram_width)
    }

    /// How far apart the ram's rows are, in its line widths: on one nozzle
    /// the second figure of `filament_ramming_parameters`.
    fn ram_step(&self, old: Option<usize>) -> f64 {
        (self.swapping.as_ref().zip(old))
            .and_then(|(all, old)| all.filaments.get(old))
            .map_or(1.0, |own| own.row_step)
    }

    /// How far apart a block's rows are, in line widths.
    /// [`Self::row_step`] in single precision (`wipe_planning_spacing`).
    fn row_step32(&self, first_layer: bool) -> f32 {
        if first_layer {
            self.extra_flow as f32
        } else {
            (self.extra_spacing * self.extra_flow) as f32
        }
    }

    fn row_step(&self, first_layer: bool) -> f64 {
        if first_layer {
            self.extra_flow
        } else {
            self.extra_spacing * self.extra_flow
        }
    }
}

/// Which of the staggered starts a change has
/// (WipeTower2.cpp `toolchange_entry_stagger_slot`).
fn stagger_slot(layer: usize, index: usize) -> usize {
    (layer * 7 + index * 5) % STAGGER_SLOTS
}

/// What kind each filament is (WipeTower2.cpp `set_extruder`). A list too
/// short gives its first entry (`ConfigOptionVector::get_at`).
fn kinds(settings: &Settings) -> Result<Vec<Kind>, ConfigError> {
    let texts = |key: &str| settings.texts(key).unwrap_or_default();
    let materials = texts("filament_type");
    let flag = |key: &str, filament: usize| {
        let all = texts(key);
        all.get(filament).or(all.first()).is_some_and(|v| v == "1")
    };
    let categories = settings
        .floats("filament_adhesiveness_category")?
        .unwrap_or_default();
    let forced = settings
        .floats("wipe_tower_filament")?
        .and_then(|values| values.first().copied().flatten())
        .unwrap_or(0.0) as usize;
    let count = texts("filament_colour").len().max(materials.len());
    Ok((0..count)
        .map(|filament| {
            let material = (materials.get(filament).or(materials.first()))
                .map(String::as_str)
                .unwrap_or_default();
            let support = flag("filament_is_support", filament);
            let configured = (categories.get(filament).or(categories.first()))
                .copied()
                .flatten()
                .unwrap_or(0.0) as i32;
            let category = type1::adhesiveness_category(configured, material, support);
            Kind {
                category,
                soluble: if forced == 0 {
                    flag("filament_soluble", filament)
                } else {
                    filament != forced - 1
                },
                support: forced == 0 && support,
                flexible: category == 600
                    || type1::adhesiveness_category(0, material, support) == 600,
            }
        })
        .collect())
}

/// The room one tool change is given.
#[derive(Clone, Copy, Debug)]
struct Planned {
    /// How long the ram is, in mm; nothing when there is none.
    ram_length: f64,
    /// The depth the ram's rows take.
    ramming: f64,
    /// How much of the ram's last row is left for the new nozzle.
    first_wipe: f64,
    /// The depth the new nozzle's rows take.
    wiping: f64,
    /// The same two depths as the reference works them out, in single
    /// precision (WipeTower2.cpp `plan_toolchange`, `get_wipe_depth`).
    ramming32: f32,
    wiping32: f32,
}

impl Planned {
    fn depth(&self) -> f64 {
        self.ramming + self.wiping
    }

    /// `required_depth`: the ram's depth and the rows', in single
    /// precision.
    fn depth32(&self) -> f32 {
        self.ramming32 + self.wiping32
    }
}

/// What the nozzle being put away lays down first.
#[derive(Clone, Debug)]
pub struct Rammed {
    pub lines: Vec<ExtrusionPath>,
    /// How fast it is laid, in mm a second: the filament's ramming flow.
    pub speed: f64,
    /// On a printer of one nozzle, the filament rammed and put away move by
    /// move, in place of `lines` at `speed`.
    pub moves: Vec<SwapMove>,
    /// Where that nozzle is then taken, clear of what it has just laid.
    pub park: Point2,
}

/// What one tool change has on the tower.
#[derive(Clone, Debug, Default)]
pub struct Block {
    /// The ram, when the filament put away is rammed.
    pub ram: Option<Rammed>,
    /// The way in, before the block's own moves: through the gap left in
    /// the wall to a point a line inside it, where the wall has gaps; and
    /// for a ram, then to the block's corner, where the change starts.
    pub enter: Vec<Point2>,
    /// Where the old nozzle may go to and fro over the tower while it
    /// cools (`toolchange_Unload`, `precool_travel_moves`): from where its
    /// ram ends, or would start, to the farther end of that row. On a
    /// printer with a nozzle for each filament.
    pub cool: Option<[Point2; 2]>,
    /// What the new nozzle lays down: the lines of `wipe`.
    pub lines: Vec<ExtrusionPath>,
    /// How it lays them, move by move.
    pub wipe: Option<Wipe>,
    /// What the new filament fills of its own band after its rows, where
    /// the tower has bands and it does not lay the wall there
    /// ([`TowerLayer::finish`] has that).
    pub fill: Vec<ExtrusionPath>,
}

/// What a new nozzle does on the tower, move by move, from where it
/// starts (WipeTower2.cpp `toolchange_Wipe`).
#[derive(Clone, Debug, PartialEq)]
pub struct Wipe {
    /// Where the nozzle is taken first, to lay from.
    pub start: Point2,
    /// On a printer of one nozzle that rams, how the new filament is pushed
    /// down there before the strokes.
    pub load: Vec<SwapMove>,
    pub strokes: Vec<TowerStroke>,
    /// What each line lays.
    pub flow: Flow,
    /// Where the nozzle wipes on its way back to the part, from where it
    /// ends; nothing for back along the row it laid last.
    pub wipe_path: Vec<Point2>,
}

impl Wipe {
    fn new(start: Point2, flow: Flow) -> Self {
        Self {
            start,
            load: Vec::new(),
            strokes: Vec::new(),
            flow,
            wipe_path: Vec::new(),
        }
    }

    /// Where the nozzle is after the strokes so far.
    fn at(&self) -> Point2 {
        match self.strokes.iter().rev().find_map(|stroke| match stroke {
            TowerStroke::Lay(to, _)
            | TowerStroke::Move(to, _)
            | TowerStroke::Travel(to)
            | TowerStroke::RunIn(to, ..) => Some(*to),
            _ => None,
        }) {
            Some(at) => at,
            None => self.start,
        }
    }

    fn lay(&mut self, to: Point2, speed: f64) {
        if to != self.at() {
            self.strokes.push(TowerStroke::Lay(to, speed));
        }
    }

    /// A move that goes nowhere is left out, as the reference's writer
    /// leaves it out.
    fn go(&mut self, to: Point2, speed: Option<f64>) {
        if to != self.at() {
            self.strokes.push(TowerStroke::Move(to, speed));
        }
    }

    /// What is laid, as lines: each run of lines laid one after another.
    pub fn lines(&self) -> Vec<ExtrusionPath> {
        let mut lines: Vec<(Vec<Point2>, Flow)> = Vec::new();
        let mut at = self.start;
        let mut goes_on = false;
        for stroke in &self.strokes {
            let (to, flow) = match stroke {
                TowerStroke::Lay(to, _) => (*to, self.flow),
                TowerStroke::RunIn(to, flow, _) => (*to, *flow),
                TowerStroke::Move(to, _) | TowerStroke::Travel(to) => {
                    (at, goes_on) = (*to, false);
                    continue;
                }
                _ => continue,
            };
            match lines.last_mut() {
                Some((points, own)) if goes_on && *own == flow => points.push(to),
                _ => lines.push((vec![at, to], flow)),
            }
            (at, goes_on) = (to, true);
        }
        lines
            .into_iter()
            .map(|(points, flow)| ExtrusionPath {
                points,
                role: Role::PrimeTower,
                flow,
                in_turn: false,
                part: 0,
            })
            .collect()
    }
}

/// What the tower has on one layer.
#[derive(Clone, Debug, Default)]
pub struct TowerLayer {
    /// What fills the depth no tool change uses, the wall, and the brim.
    /// Printed once, by one filament.
    pub finish: Vec<ExtrusionPath>,
    /// Which of the layer's changes `finish` is laid right after, by the
    /// nozzle it takes up; none for before them all, by the one in hand,
    /// and for a layer without a change.
    pub finish_after: Option<usize>,
    /// What the filament in hand fills of its own band before the layer's
    /// changes, where it does not lay `finish` then.
    pub before: Vec<ExtrusionPath>,
    /// What each tool change on the layer has, in order.
    pub changes: Vec<Block>,
    /// On a layer with no tool change, how `finish` is laid move by move,
    /// where the tower lays it so (WipeTower.cpp `finish_layer`); none
    /// where its lines are laid nearest first.
    pub sparse: Option<Wipe>,
    /// With the layers that have no tool change left out
    /// ([`TowerSettings::skip_sparse`]): the top of the tower's own layer,
    /// which stands lower than the print's by every layer left out under
    /// it (WipeTower.cpp `compute_compacted_wipe_tower_z`). None for a
    /// layer the tower is not laid on, and where nothing is left out.
    pub z: Option<f64>,
    /// How many of the layer's changes, and the time before them, have the
    /// tower's fill, wall and brim laid at the first layer's speed: what is
    /// laid after fewer of its changes than this. All on the first layer,
    /// and on a printer's own tower (WipeTower2.cpp) with layers left out
    /// those before the tower's second change (`finish_layer`, "it must be
    /// still the first layer").
    pub first_speed: usize,
    /// On the tower's last layer: the last filament unloaded over the
    /// tower once the print is done, where it is.
    pub final_purge: Option<FinalPurge>,
}

impl TowerLayer {
    /// The left and the right of the tower on the layer, to the middles of
    /// the outermost lines of its wall and brim, in mm (WipeTower2.cpp
    /// `wait_for_temp_park_x`); none where it lays none.
    ///
    /// On a tower turned by `degrees` its left and right are measured along
    /// the way its rows run then, from the bed's origin.
    pub fn sides(&self, degrees: f64) -> Option<[f64; 2]> {
        let points = || (self.finish.iter()).flat_map(|line| &line.points);
        if degrees != 0.0 {
            let (sin, cos) = degrees.to_radians().sin_cos();
            let across = || points().map(|p| unscaled(p.x) * cos + unscaled(p.y) * sin);
            let (low, high) = (across().reduce(f64::min)?, across().reduce(f64::max)?);
            return Some([low, high]);
        }
        let across = || points().map(|point| point.x);
        Some([unscaled(across().min()?), unscaled(across().max()?)])
    }
}

/// The whole tower.
#[derive(Clone, Debug, Default)]
pub struct Tower {
    /// One entry for each layer of the print; empty above the last tool change.
    pub layers: Vec<TowerLayer>,
    /// The ground the tower takes, ribs and brim included, as min x, min
    /// y, max x, max y in mm; none when there is no tower. Of a turned one
    /// the box round it: [`Self::outline`] has what it takes itself.
    pub footprint: Option<[f64; 4]>,
    /// How a tower that is no box square to the bed stands there: a turned
    /// one ([`TowerSettings::turned`]) and one with a cone round it.
    pub outline: Option<Outline>,
    /// The corners of that ground as the reference counts it for the skirt
    /// and the first layer's hull, on the bed (Print.cpp
    /// `first_layer_wipe_tower_corners`): to the middle of the outermost
    /// lines, or on Bambu Lab's tower to half a line's spacing past it, and
    /// round a ribbed wall its own outline; none where there is no tower.
    pub corners: Option<Polygon>,
    /// Where the nozzle goes round on its way into the tower through a
    /// gap in its wall: the box round the middles of its first layer's
    /// lines, brim and ribs included, as min x, min y, max x, max y in mm
    /// (GCode.cpp `travel_to_tower_gap`, the first-layer envelope). Only
    /// for a tower whose wall has gaps (`wipe_tower_wall_gap`) and is not
    /// Bambu Lab's, whose nozzle goes in straight, as there.
    pub envelope: Option<[f64; 4]>,
    /// Bambu Lab's tower: the ground its mesh stands on as the reference
    /// works it out (type1 `Plan::mesh_bottom`), on the bed; the
    /// timelapse photo's spot is kept clear of it.
    pub mesh_bottom: Option<[f64; 4]>,
    /// How wide the body of a tower that is there for the time its loops
    /// take is, ribs aside, the way it is narrowest, in mm; not for Bambu's.
    pub body: Option<f64>,
    /// Whether it is there for the time its loops take
    /// ([`TowerSettings::time_loops`]).
    pub timed: bool,
    /// Whether each filament material has a band of its own (`blocks.rs`).
    pub banded: bool,
    /// Where purges run in from outside it, beside its two sides and as far
    /// as any can start ([`Interfaces`]), or the nozzle goes down round it to
    /// scrape on its side: no brim or skirt is laid there.
    pub run_ins: Vec<Polygon>,
    /// The filaments primed along the front of the bed before the print
    /// ([`priming`]); set by the pipeline.
    pub primed: Vec<Primed>,
}

/// The outline of a tower on the bed.
#[derive(Clone, Debug, PartialEq)]
pub struct Outline {
    /// How far it is turned about its corner, counter-clockwise, in degrees
    /// (`wipe_tower_rotation_angle`).
    pub degrees: f64,
    /// The ground it takes, as [`Tower::footprint`] and as
    /// [`Tower::corners`] count it.
    pub ground: Polygon,
    pub corners: Polygon,
    /// Where along the way its rows run, in mm from the bed's origin, the
    /// middle of its first layer is.
    pub middle: f64,
}

/// The last filament unloaded over the tower once the print is done
/// (Print.cpp `_make_wipe_tower`, `need_final_purge`; WipeTower2.cpp
/// `tool_change(-1)`): where the printer is of one nozzle, or rams and
/// the filament is set to be rammed. It goes on a layer of its own on top
/// of the tower, in the frame of the tower's last layer.
#[derive(Clone, Debug)]
pub struct FinalPurge {
    /// Where the nozzle goes on the tower: the corner of its whole depth.
    pub start: Point2,
    /// The ram, when the filament is rammed there. With
    /// it the nozzle goes down onto the tower to lay it, where it clears
    /// the print ([`purge_drop_clears`]); without it the filament is
    /// unloaded where the nozzle is, at the print's height.
    pub ram: Option<Rammed>,
    /// On a printer of one nozzle that rams, the same with nothing laid:
    /// the filament only drawn up, cooled and parked, for where the nozzle
    /// stays at the print's height (`toolchange_Unload`,
    /// `m_suppress_ramming`).
    pub still: Option<Rammed>,
    /// The tower's layer it sits on, and how thick its own is.
    pub layer: usize,
    pub height: f64,
}

/// The speed of a block's next row, in mm/min, from the last
/// (WipeTower2.cpp and WipeTower.cpp `toolchange_Wipe`): a third of
/// `target` first, then three eighths, eleven twenty-fourths and seven
/// eighths of it, then 50 mm/min more a row up to it. The middle step is
/// compared in double precision, as there.
fn next_feed(feed: f32, target: f32) -> f32 {
    if feed < 0.34 * target {
        0.375 * target
    } else if f64::from(feed) < 0.377 * f64::from(target) {
        0.458 * target
    } else if feed < 0.46 * target {
        0.875 * target
    } else {
        target.min(feed + 50.0)
    }
}

/// The least depth a tower as tall as `height` mm should have to stand
/// (WipeTower.cpp `get_limit_depth_by_height`): 20 mm up to 100 mm tall,
/// 40 mm from 250 mm, and in proportion between.
pub(crate) fn least_depth(height: f64) -> f64 {
    if height <= 100.0 {
        20.0
    } else if height >= 250.0 {
        40.0
    } else {
        20.0 + (height - 100.0) / 150.0 * 20.0
    }
}

/// The sine and cosine of an angle, in single precision.
///
/// Taken in double precision and rounded, not with `f32`'s own: an
/// optimised build makes one call of the two on macOS (`__sincosf_stret`,
/// as the reference's build does), a plain one makes two (`sinf`, `cosf`),
/// and these round one angle in seventy to the other neighbour. That moved
/// a corner of the tower by a micron from one build to the next. Rounded
/// from double they are the same in every build, and those of the
/// reference's call but for one angle in three thousand.
fn single_sin_cos(angle: f32) -> (f32, f32) {
    let (sin, cos) = f64::from(angle).sin_cos();
    (sin as f32, cos as f32)
}

/// A closed outline with every corner that turns between 30 and 150
/// degrees replaced by an arc that leaves each side `ROUNDING` mm from
/// the corner, or less on a short side (WipeTower2.cpp `rounding_polygon`).
fn rounded(points: &[Point2]) -> Vec<Point2> {
    let count = points.len();
    if count < 3 {
        return points.to_vec();
    }
    let tolerance = (30.0 / 180.0 * PI).cos().abs();
    let mm = |p: Point2| (p.x as f64 * 1e-6, p.y as f64 * 1e-6);
    // `scaled` of a point or a length: truncated.
    let truncated = |(x, y): (f64, f64)| Point2 {
        x: (x / 1e-6) as i64,
        y: (y / 1e-6) as i64,
    };
    let mut out: Vec<Point2> = Vec::with_capacity(count * 2);
    for i in 0..count {
        let (a, b, c) = (
            mm(points[(i + count - 1) % count]),
            mm(points[i]),
            mm(points[(i + 1) % count]),
        );
        let (before, after) = ((a.0 - b.0).hypot(a.1 - b.1), (b.0 - c.0).hypot(b.1 - c.1));
        if before == 0.0 || after == 0.0 {
            out.push(points[i]);
            continue;
        }
        let (ab, bc) = (
            ((b.0 - a.0) / before, (b.1 - a.1) / before),
            ((c.0 - b.0) / after, (c.1 - b.1) / after),
        );
        // `float cosangle`.
        let cos = ((ab.0 * bc.0 + ab.1 * bc.1) as f32).clamp(-1.0, 1.0);
        let ccw = ab.0 * bc.1 - ab.1 * bc.0 > 0.0;
        if f64::from(cos.abs()) >= tolerance {
            out.push(points[i]);
            continue;
        }
        // `float real_rounding_dis`.
        let reach = f64::from(ROUNDING.min(before / 2.1).min(after / 2.1) as f32);
        let left = (b.0 - ab.0 * reach, b.1 - ab.1 * reach);
        let right = (b.0 + bc.0 * reach, b.1 + bc.1 * reach);
        let half_angle = cos.acos() * 0.5;
        let (cx, cy) = (right.0 - left.0, right.1 - left.1);
        let chord = (cx * cx + cy * cy).sqrt();
        let mut inward = (-(cy / chord), cx / chord);
        if !ccw {
            inward = (-inward.0, -inward.1);
        }
        // `dis` is worked in single precision: `real_rounding_dis` and
        // `sin(half_angle)` are both singles.
        let away = f64::from(reach as f32 / half_angle.sin());
        let middle = (b.0 + inward.0 * away, b.1 + inward.1 * away);
        let radius = (left.0 - middle.0).hypot(left.1 - middle.1);
        // `ArcSegment(scaled(center), scaled(radius), scaled(left),
        // scaled(right), ...)` (Circle.hpp / Circle.cpp).
        let center = truncated(middle);
        let radius = ((radius / 1e-6) as i64) as f64;
        let (start, end) = (truncated(left), truncated(right));
        let polar = |p: Point2| {
            let angle = ((p.y - center.y) as f64).atan2((p.x - center.x) as f64);
            if angle < 0.0 { 2.0 * PI + angle } else { angle }
        };
        let start_theta = polar(start);
        let mut sweep = polar(end) - start_theta;
        if sweep < 0.0 && ccw {
            sweep += 2.0 * PI;
        } else if sweep > 0.0 && !ccw {
            sweep -= 2.0 * PI;
        }
        if radius != 0.0 && start != center && end != center && start != end {
            for piece in 0..ARC_PIECES {
                // `float cur_angle`.
                // Fused, as the reference's build works it out.
                let mut angle =
                    f64::from(piece as f32 / ARC_PIECES as f32).mul_add(sweep, start_theta) as f32;
                if f64::from(angle) > 2.0 * PI {
                    angle = (f64::from(angle) - 2.0 * PI) as f32;
                } else if angle < 0.0 {
                    angle = (f64::from(angle) + 2.0 * PI) as f32;
                }
                let (sin, cos) = single_sin_cos(angle);
                out.push(Point2 {
                    x: center.x + (radius * f64::from(cos)).round() as i64,
                    y: center.y + (radius * f64::from(sin)).round() as i64,
                });
            }
        } else {
            // An arc of nothing: the reference leaves its angles at 0 and
            // lays every one of its points on its start.
            for _ in 0..ARC_PIECES {
                out.push(Point2 {
                    x: center.x + radius.round() as i64,
                    y: center.y,
                });
            }
        }
        out.push(truncated(right));
    }
    out.dedup();
    if out.len() > 1 && out.first() == out.last() {
        out.pop();
    }
    out
}

fn region(points: &[(f64, f64)]) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: points
                .iter()
                .map(|(x, y)| Point2::from_mm(*x, *y))
                .collect(),
        },
        holes: Vec::new(),
    }
}

/// Where a line across at `y` from the wall's left side (or its right)
/// first meets the outline going outward: how far along the outline
/// that is from its first point, and the place itself.
fn crossing(outline: &[(f64, f64)], left: bool, from: f64, y: f64) -> Option<(f64, (f64, f64))> {
    let mut along = 0.0;
    let mut best: Option<(f64, f64, (f64, f64))> = None;
    for (index, a) in outline.iter().enumerate() {
        let b = outline[(index + 1) % outline.len()];
        let length = (b.0 - a.0).hypot(b.1 - a.1);
        if (a.1 - y) * (b.1 - y) <= 0.0 && a.1 != b.1 {
            let share = (y - a.1) / (b.1 - a.1);
            let x = a.0 + share * (b.0 - a.0);
            let out = if left { from - x } else { x - from };
            if out >= -1e-6 && best.is_none_or(|(least, ..)| out < least) {
                best = Some((out, along + share * length, (x, y)));
            }
        }
        along += length;
    }
    best.map(|(_, along, place)| (along, place))
}

/// A closed outline with a stretch `half` mm either side of each of
/// `gaps` left out, each given as how far along the outline it is from
/// its first point. What is left, as open lines.
fn opened(outline: &[(f64, f64)], gaps: &[f64], half: f64) -> Vec<Vec<(f64, f64)>> {
    let count = outline.len();
    let mut marks = Vec::with_capacity(count + 1);
    let mut total = 0.0;
    for (index, a) in outline.iter().enumerate() {
        marks.push(total);
        let b = outline[(index + 1) % count];
        total += (b.0 - a.0).hypot(b.1 - a.1);
    }
    if gaps.is_empty() || total <= 0.0 {
        return vec![outline.iter().chain(outline.first()).copied().collect()];
    }
    let place = |along: f64| -> (f64, f64) {
        let along = along.rem_euclid(total);
        let index = marks.partition_point(|mark| *mark <= along).max(1) - 1;
        let (a, b) = (outline[index], outline[(index + 1) % count]);
        let length = (b.0 - a.0).hypot(b.1 - a.1);
        let share = if length > 0.0 {
            (along - marks[index]) / length
        } else {
            0.0
        };
        (a.0 + share * (b.0 - a.0), a.1 + share * (b.1 - a.1))
    };
    // A gap's end within 0.01 mm of a point of the outline is that point
    // (WipeTower2.cpp `insert_points`), so no speck of wall is left
    // between them.
    let snap = |along: f64| -> f64 {
        let along = along.rem_euclid(total);
        let index = marks.partition_point(|mark| *mark <= along).max(1) - 1;
        let end = place(along);
        let close = |p: (f64, f64)| (p.0 - end.0).powi(2) + (p.1 - end.1).powi(2) < 1e-4;
        if close(outline[index]) {
            marks[index]
        } else if close(outline[(index + 1) % count]) {
            if index + 1 == count {
                total
            } else {
                marks[index + 1]
            }
        } else {
            along
        }
    };
    // Measured from the far end of the first gap, so none lies across
    // the start.
    let origin = snap(gaps[0] + half);
    let mut out: Vec<(f64, f64)> = Vec::new();
    for gap in gaps {
        let from = (snap(gap - half) - origin).rem_euclid(total);
        let mut to = (snap(gap + half) - origin).rem_euclid(total);
        if to < from {
            to += total;
        }
        if to > total {
            out.push((from, total));
            out.push((0.0, to - total));
        } else {
            out.push((from, to));
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut pieces = Vec::new();
    let mut at = 0.0;
    for (from, to) in out.into_iter().chain([(total, total)]) {
        if from - at > 1e-6 {
            let (start, end) = (origin + at, origin + from);
            let mut piece = vec![place(start)];
            let base = start.rem_euclid(total);
            for turn in 0..2 * count {
                let mark = marks[turn % count] + (turn / count) as f64 * total;
                if mark > base + 1e-9 && mark < base + (end - start) - 1e-9 {
                    piece.push(outline[turn % count]);
                }
            }
            piece.push(place(end));
            pieces.push(piece);
        }
        at = at.max(to);
    }
    pieces
}

/// A closed outline with a point put in at each end of every gap of
/// `gaps` (each how far along the outline it is from its first point,
/// `half` mm either side), unless it falls within 0.01 mm of a point
/// already there (WipeTower2.cpp `remove_points_from_polygon`,
/// `move_point_along_polygon`, `insert_points`).
fn with_gap_ends(outline: &[(f64, f64)], gaps: &[f64], half: f64) -> Vec<(f64, f64)> {
    let count = outline.len();
    if gaps.is_empty() || count < 3 {
        return outline.to_vec();
    }
    let mut marks = Vec::with_capacity(count);
    let mut total = 0.0;
    for (index, a) in outline.iter().enumerate() {
        marks.push(total);
        let b = outline[(index + 1) % count];
        total += (b.0 - a.0).hypot(b.1 - a.1);
    }
    if total <= 0.0 {
        return outline.to_vec();
    }
    // Each end: the edge it lies on, how far along that edge, and where.
    let mut ends: Vec<(usize, f64, (f64, f64))> = Vec::with_capacity(2 * gaps.len());
    for gap in gaps {
        for along in [gap - half, gap + half] {
            let along = along.rem_euclid(total);
            let index = (marks.partition_point(|mark| *mark <= along).max(1) - 1).min(count - 1);
            let (a, b) = (outline[index], outline[(index + 1) % count]);
            let length = (b.0 - a.0).hypot(b.1 - a.1);
            let into = along - marks[index];
            let share = if length > 0.0 { into / length } else { 0.0 };
            ends.push((
                index,
                into,
                (a.0 + share * (b.0 - a.0), a.1 + share * (b.1 - a.1)),
            ));
        }
    }
    ends.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let near = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2) < 1e-4;
    let mut out = Vec::with_capacity(count + ends.len());
    let mut next = 0;
    for (index, point) in outline.iter().enumerate() {
        out.push(*point);
        let following = outline[(index + 1) % count];
        while next < ends.len() && ends[next].0 == index {
            let end = ends[next].2;
            if !near(end, *out.last().unwrap_or(point)) && !near(end, following) {
                out.push(end);
            }
            next += 1;
        }
    }
    out
}

/// An offset outline's points as ClipperLib's `FixupOutPolygon` leaves
/// them for the reference: a point that repeats the one before, or lies in
/// exact line with its neighbours, is taken out, again and again until
/// none is; two within a few nanometres count as one. Exactly in line
/// means here along one of the bed's axes, where the reference's points
/// are in line too; on a slanted stretch its points, worked in single
/// precision, are not, and stay.
fn clipper_one_points(points: &[Point2]) -> Vec<Point2> {
    let close = |a: Point2, b: Point2| (a.x - b.x).abs() <= 10 && (a.y - b.y).abs() <= 10;
    let mut out: Vec<Point2> = points.to_vec();
    loop {
        let count = out.len();
        if count < 3 {
            return out;
        }
        let mut kept = Vec::with_capacity(count);
        let mut changed = false;
        for index in 0..count {
            let (a, b) = (out[(index + count - 1) % count], out[index]);
            let c = out[(index + 1) % count];
            // In line along the bed's axes only: on a slanted stretch the
            // reference's points come from single precision and never lie
            // exactly in line, so ClipperLib keeps them there.
            let in_line = (a.x == b.x && b.x == c.x) || (a.y == b.y && b.y == c.y);
            if close(a, b) || in_line {
                changed = true;
                // Taken out one at a time, so a run is judged afresh.
                kept.extend_from_slice(&out[index + 1..]);
                break;
            }
            kept.push(b);
        }
        if !changed {
            return out;
        }
        out = kept;
    }
}

/// The loops inside the `wall` of a tower that a layer's time is evened out
/// on: up to `count` of them, a line's width inward each, as long as they
/// are worth laying (WipeTower.cpp `time_tower_loops`).
pub(crate) fn time_loops(
    wall: &ExPolygon,
    count: usize,
    line: f64,
) -> Result<Vec<Polygon>, ClipError> {
    let mut loops = Vec::with_capacity(count);
    for index in 1..=count {
        let inward = -scaled(index as f64 * line);
        let inner = edge_clip::offset(std::slice::from_ref(wall), inward, Join::MITER)?;
        let biggest = (inner.into_iter().map(|region| region.contour)).max_by(|a, b| {
            a.signed_area_mm2()
                .abs()
                .total_cmp(&b.signed_area_mm2().abs())
        });
        let long = |own: &Polygon| own.perimeter_mm() >= 4.0 * line;
        let Some(own) = biggest.filter(long) else {
            break;
        };
        loops.push(own);
    }
    Ok(loops)
}

/// How the tower is laid out, in mm from the corner of its wall: the
/// reference's `m_wipe_tower_width`, `m_wipe_tower_depth` and
/// `m_wipe_tower_height`.
struct Shape {
    /// From the middle of one side wall to the middle of the other.
    span: f64,
    /// What the busiest layer's tool changes take, front to back.
    blocks: f64,
    /// The top of the tower's last layer.
    height: f64,
    line: f64,
    wall: Wall,
    /// What the busiest layer's tool changes take, as the reference sums
    /// it, in single precision (`m_wipe_tower_depth` less the line).
    blocks32: f32,
}

impl Shape {
    /// How far back a layer `deep` mm deep starts, so that it sits in
    /// the middle of the tower (`m_y_shift`).
    fn lift(&self, deep: f64) -> f64 {
        if deep < self.blocks - 1e-9 {
            (self.blocks - deep) / 2.0
        } else {
            0.0
        }
    }

    /// The middle of the wall's line on the layer whose top is `z` mm
    /// up (WipeTower2.cpp `support_rib_wall_polygon`).
    /// `deep` is what that layer's blocks and those above it take, which
    /// may be less than the tower's: its box is then that much shallower
    /// and sits in the middle, or on a tower with bands `shift` back
    /// (`m_y_shift`), while the ribs stay where they are.
    fn wall(
        &self,
        z: f64,
        deep: f64,
        deep32: f32,
        shift: Option<f32>,
    ) -> Result<Vec<(f64, f64)>, ClipError> {
        // The tower's depth is what its blocks take and the wall's line.
        let (span, depth) = (self.span, self.blocks + self.line);
        let front = shift.map_or_else(|| self.lift(deep), f64::from);
        let back = front + deep + self.line;
        let plain = [(0.0, front), (span, front), (span, back), (0.0, back)];
        if let Wall::Cone { angle } = self.wall {
            // `generate_support_cone_wall`: the box with the cone's arcs out
            // of its front and back, where it stands out of them there.
            let (_, scale) = cone_base(span, self.height, depth, angle);
            let radius = (angle / 2.0).to_radians().tan() * (self.height - z);
            let (half, deep) = (span / 2.0, deep + self.line);
            let single = |value: f64| unscaled((f64::from(value as f32) / 1e-6) as i64);
            let mut arc = Vec::new();
            if radius > 0.5 * deep + 0.01 {
                let start = (0.5 * deep / radius).asin();
                let step = (PI - 2.0 * start) / 40.0;
                let mut at = start;
                while at < PI - start + 0.001 {
                    arc.push((
                        single(half + radius * at.cos() / scale),
                        deep / 2.0 + radius * at.sin(),
                    ));
                    at += step;
                }
            }
            let (right, top) = (single(span), single(deep));
            let mut outline = vec![(right, top)];
            outline.extend(arc.iter().map(|(x, y)| (*x, single(*y))));
            outline.extend([(0.0, top), (0.0, 0.0)]);
            outline.extend(arc.iter().rev().map(|(x, y)| (*x, single(deep - y))));
            outline.push((right, 0.0));
            return Ok(outline.into_iter().map(|(x, y)| (x, y + front)).collect());
        }
        let Wall::Ribs {
            width,
            extra,
            rounded: round,
        } = self.wall
        else {
            // `generate_rectange_polygon`: the box's corners in the layer's
            // own frame, scaled from single precision and truncated.
            let new_scale = |value: f64| unscaled((f64::from(value as f32) / 1e-6) as i64);
            let (right, top) = (new_scale(span), new_scale(deep + self.line));
            return Ok(vec![
                (0.0, front),
                (right, front),
                (right, top + front),
                (0.0, top + front),
            ]);
        };
        // A rib is at least as long as the diagonal it lies on; a tower
        // too slight for its height gets its ribs lengthened, not its
        // depth (`generate`). Worked as the reference works it, in single
        // precision and in scaled integers truncated where it truncates,
        // in the layer's own frame (the box at the front, the ribs moved
        // back by the layer's y shift), so that the wall's points are the
        // reference's to the unit: which end of a symmetric wall the writer
        // begins at turns on them (`nearest_side`).
        let line32 = self.line as f32;
        let (span32, depth32) = (span as f32, self.blocks32 + line32);
        let diagonal = (span32 * span32 + depth32 * depth32).sqrt();
        let mut length = 0.0f32;
        let least = least_depth(self.height) as f32;
        if depth32 + 1e-4 < least {
            length = least * 2f32.sqrt();
        }
        let length = (length.max(diagonal) + extra as f32).max(diagonal);
        let half = width.min(depth.min(span) / 2.0) as f32;
        let new_scale = |value: f32| (f64::from(value) / 1e-6) as i64;
        let scaled32 = |value: f32| (value / 1e-6f32) as i64;
        let (sa, sb) = (new_scale(span32), new_scale(depth32));
        let diagonal_length = ((sa as f64).powi(2) + (sb as f64).powi(2)).sqrt();
        let past = (length - (diagonal_length * 1e-6) as f32).max(0.0) / 2.0;
        let (top, z32) = (self.height as f32, z as f32);
        let past = scaled32((top - z32).abs() / top * past) as f32;
        let shift = if let Some(shift) = shift {
            scaled32(shift)
        } else if deep32 < self.blocks32 {
            scaled32((depth32 - deep32 - line32) / 2.0)
        } else {
            scaled32(front as f32)
        };
        let half_width = scaled32(half) / 2;
        let mut shapes = Vec::with_capacity(3);
        for ((ax, ay), (bx, by)) in [((0, 0), (sa, sb)), ((sa, 0), (0, sb))] {
            // `Line::extend`, `translate`, then `generate_rectange`.
            let (dx, dy) = ((bx - ax) as f64, (by - ay) as f64);
            let norm = dx.hypot(dy);
            let (ox, oy) = (
                (f64::from(past) * (dx / norm)) as i64,
                (f64::from(past) * (dy / norm)) as i64,
            );
            let (ax, ay, bx, by) = (ax - ox, ay - oy - shift, bx + ox, by + oy - shift);
            let (dx, dy) = ((bx - ax) as f64, (by - ay) as f64);
            let norm = (dx * dx + dy * dy).sqrt();
            let (ux, uy) = (dx / norm, dy / norm);
            let (ox, oy) = (-uy * half_width as f64, ux * half_width as f64);
            let corner = |x: i64, y: i64, sign: f64| Point2 {
                x: (x as f64 + sign * ox).round() as i64,
                y: (y as f64 + sign * oy).round() as i64,
            };
            shapes.push(ExPolygon {
                contour: Polygon {
                    points: vec![
                        corner(ax, ay, 1.0),
                        corner(ax, ay, -1.0),
                        corner(bx, by, -1.0),
                        corner(bx, by, 1.0),
                    ],
                },
                holes: Vec::new(),
            });
        }
        // The box, from the layer's own front (`wt_box`).
        let box_depth = new_scale(deep32 + line32);
        let boxed = ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2 { x: 0, y: 0 },
                    Point2 { x: sa, y: 0 },
                    Point2 {
                        x: sa,
                        y: box_depth,
                    },
                    Point2 { x: 0, y: box_depth },
                ],
            },
            holes: Vec::new(),
        };
        shapes.push(boxed.clone());
        let to_mm = |points: &[Point2]| -> Vec<(f64, f64)> {
            points
                .iter()
                .map(|p| (unscaled(p.x), unscaled(p.y) + front))
                .collect()
        };
        let union = |shapes: &[ExPolygon]| -> Result<Vec<Point2>, ClipError> {
            let mut outline = edge_clip::union_ex(shapes)?
                .into_iter()
                .next()
                .map(|whole| whole.contour.points)
                .unwrap_or_default();
            clipper_one_crossings(&mut outline, shapes);
            Ok(outline)
        };
        // Where a rib ends at the tower's corner (no length past it), the
        // corner lies on the rib's end. Unrounded, it stays a point of the
        // outline, as ClipperLib leaves it. Rounded, the last union keeps
        // it only where a rounded side passes it a unit or two off and
        // ClipperLib's crossings are put back (`clipper_one_box_corner`);
        // putting every such corner back as well added one the reference
        // does not have (cc1_four_rib_y, (0, 0)), and the brim's loops
        // grown from it a point more.
        let ribbed = union(&shapes)?;
        if !round {
            return Ok(with_corners(&to_mm(&ribbed), &plain));
        }
        let rounded = ExPolygon {
            contour: Polygon {
                points: rounded(&ribbed),
            },
            holes: Vec::new(),
        };
        let mut done = union(&[rounded, boxed])?;
        clipper_one_box_corner(
            &mut done,
            Point2 { x: 0, y: 0 },
            Point2 {
                x: sa,
                y: box_depth,
            },
        );
        Ok(to_mm(&done))
    }
}

/// Where two sides of `shapes` cross, the point of `outline` there put
/// where ClipperLib, which the reference unites the ribs and the box
/// with, puts it (clipper.cpp `IntersectPoint`, and `TopX` against a
/// side along x): the crossing worked from each side's lower end and its
/// slope in double precision and rounded half up. Clipper2, which this
/// engine unites with, can land a unit off it, and the rounding that
/// follows carries that to the wall's arcs.
pub(crate) fn clipper_one_crossings(outline: &mut [Point2], shapes: &[ExPolygon]) {
    // A side as ClipperLib keeps it: its end of greater y (`Bot`), the
    // other (`Top`) and x per y (`Dx`), or none for one along x.
    struct Side {
        bot: Point2,
        top: Point2,
        dx: Option<f64>,
    }
    let round = |value: f64| (value + 0.5).floor() as i64;
    let mut sides = Vec::new();
    let mut corners = std::collections::HashSet::new();
    for shape in shapes {
        let points = &shape.contour.points;
        for (index, a) in points.iter().enumerate() {
            corners.insert((a.x, a.y));
            let b = points[(index + 1) % points.len()];
            let (bot, top) = if a.y >= b.y { (*a, b) } else { (b, *a) };
            let dy = top.y - bot.y;
            let dx = (dy != 0).then(|| (top.x - bot.x) as f64 / dy as f64);
            sides.push(Side { bot, top, dx });
        }
    }
    let top_x = |side: &Side, y: i64| match side.dx {
        _ if y == side.top.y => side.top.x,
        Some(dx) => side.bot.x + round(dx * (y - side.bot.y) as f64),
        None => side.bot.x,
    };
    // Most points are corners of the shapes; the rest are crossings. Few
    // of them look through every side; many, through the sides in the
    // millimetre cells their bounds cover.
    let crossing: Vec<usize> = (0..outline.len())
        .filter(|index| !corners.contains(&(outline[*index].x, outline[*index].y)))
        .collect();
    const CELL: i64 = 1_000_000;
    let cell = |value: i64| value.div_euclid(CELL);
    let mut grid: std::collections::HashMap<(i64, i64), Vec<usize>> =
        std::collections::HashMap::new();
    let everything: Vec<usize> = (0..sides.len()).collect();
    let indexed = crossing.len() * sides.len() > 20_000;
    if indexed {
        for (index, side) in sides.iter().enumerate() {
            let (low_x, high_x) = (
                side.bot.x.min(side.top.x) - 3,
                side.bot.x.max(side.top.x) + 3,
            );
            let (low_y, high_y) = (side.top.y - 3, side.bot.y + 3);
            for x in cell(low_x)..=cell(high_x) {
                for y in cell(low_y)..=cell(high_y) {
                    grid.entry((x, y)).or_default().push(index);
                }
            }
        }
    }
    for at in crossing {
        let point = &mut outline[at];
        let candidates = if indexed {
            match grid.get(&(cell(point.x), cell(point.y))) {
                Some(candidates) => candidates,
                None => continue,
            }
        } else {
            &everything
        };
        let near: Vec<&Side> = candidates
            .iter()
            .map(|index| &sides[*index])
            .filter(|side| {
                let (dx, dy) = (
                    (side.top.x - side.bot.x) as f64,
                    (side.top.y - side.bot.y) as f64,
                );
                let length = dx.hypot(dy);
                let off =
                    ((point.x - side.bot.x) as f64 * dy - (point.y - side.bot.y) as f64 * dx).abs();
                let along = (point.x - side.bot.x) as f64 * dx + (point.y - side.bot.y) as f64 * dy;
                length > 0.0
                    && off / length < 3.0
                    && along > -3.0 * length
                    && along < length * length + 3.0 * length
            })
            .collect();
        let [one, two] = near[..] else { continue };
        let (x, y) = match (one.dx, two.dx) {
            (None, None) => continue,
            (None, Some(_)) => (top_x(two, one.bot.y), one.bot.y),
            (Some(_), None) => (top_x(one, two.bot.y), two.bot.y),
            (Some(d1), Some(d2)) if d1 == d2 => continue,
            (Some(d1), Some(d2)) if d1 == 0.0 || d2 == 0.0 => {
                let (upright, other, d) = if d1 == 0.0 {
                    (one, two, d2)
                } else {
                    (two, one, d1)
                };
                let x = upright.bot.x;
                (
                    x,
                    round(x as f64 / d + other.bot.y as f64 - other.bot.x as f64 / d),
                )
            }
            (Some(d1), Some(d2)) => {
                let b1 = one.bot.x as f64 - one.bot.y as f64 * d1;
                let b2 = two.bot.x as f64 - two.bot.y as f64 * d2;
                let q = (b2 - b1) / (d1 - d2);
                let x = if d1.abs() < d2.abs() {
                    round(d1 * q + b1)
                } else {
                    round(d2 * q + b2)
                };
                (x, round(q))
            }
        };
        if (x - point.x).abs() <= 2 && (y - point.y).abs() <= 2 {
            *point = Point2 { x, y };
        }
    }
}

/// Where a side of the rounded ribs runs within a unit or two of a corner
/// of the box (the ribs end at the box's corners), ClipperLib, uniting
/// them, keeps three points there: where the side crosses the box's side
/// along x, the corner, and where it crosses the box's side along y, each
/// as ClipperLib works it out (clipper.cpp `TopX`, `IntersectPoint`
/// against an upright side). Clipper2 keeps the first, a unit off, and the
/// corner. Measured on cc1_four_rib_y's first layer at (28.5, 0): the
/// reference's wall goes (28.499998, 0), (28.5, 0), (28.5, 0.000001);
/// here it went (28.499998, 0), (28.5, 0) and missed a corner of the
/// wall's line.
pub(crate) fn clipper_one_box_corner(outline: &mut Vec<Point2>, low: Point2, high: Point2) {
    let corner = |p: Point2| (p.x == low.x || p.x == high.x) && (p.y == low.y || p.y == high.y);
    let round = |value: f64| (value + 0.5).floor() as i64;
    let mut index = 0;
    while outline.len() >= 4 && index < outline.len() {
        let count = outline.len();
        let here = index;
        let at =
            |offset: isize| outline[(here as isize + offset).rem_euclid(count as isize) as usize];
        let c = at(0);
        index += 1;
        if !corner(c) {
            continue;
        }
        // The near crossing on the side along x, before the corner or
        // after it, and the rib's side through it from the points beyond.
        let near = |n: Point2| n.y == c.y && n.x != c.x && (n.x - c.x).abs() <= 2;
        let (n_at, far_a, far_b, v_after) = if near(at(-1)) && at(1).x != c.x {
            (-1, at(-2), at(1), true)
        } else if near(at(1)) && at(-1).x != c.x {
            (1, at(-1), at(2), false)
        } else {
            continue;
        };
        let (bot, top) = if far_a.y >= far_b.y {
            (far_a, far_b)
        } else {
            (far_b, far_a)
        };
        if top.y == bot.y || top.x == bot.x {
            continue;
        }
        let dx = (top.x - bot.x) as f64 / (top.y - bot.y) as f64;
        let y = round(c.x as f64 / dx + bot.y as f64 - bot.x as f64 / dx);
        if (y - c.y).abs() > 2 || y == c.y {
            continue;
        }
        let x = if c.y == top.y {
            top.x
        } else {
            bot.x + round(dx * (c.y - bot.y) as f64)
        };
        let n_index = (here as isize + n_at).rem_euclid(count as isize) as usize;
        outline[n_index] = Point2 { x, y: c.y };
        let c_index = here;
        let v = Point2 { x: c.x, y };
        if v_after {
            outline.insert(c_index + 1, v);
        } else {
            outline.insert(c_index, v);
        }
        index += 2;
    }
}

/// `points` (a closed outline) with the points ClipperLib's offsetter
/// leaves out when its shortest edge is `shortest` units (clipper.cpp
/// `ClipperOffset::AddPath`): the trailing ones as near the first, then
/// each one as near the last kept.
fn without_short_edges(points: &[Point2], shortest: f64) -> Vec<Point2> {
    let near = |a: Point2, b: Point2| {
        let (dx, dy) = ((a.x - b.x) as f64, (a.y - b.y) as f64);
        dx * dx + dy * dy < shortest * shortest
    };
    let Some(first) = points.first().copied() else {
        return Vec::new();
    };
    let mut high = points.len() - 1;
    while high > 0 && near(points[high], first) {
        high -= 1;
    }
    let mut kept = vec![first];
    for point in &points[1..=high] {
        if !near(*point, kept[kept.len() - 1]) {
            kept.push(*point);
        }
    }
    kept
}

/// A closed outline grown by `delta` units with mitred corners, as the
/// reference grows the tower's brim loops: ClipperLib's offsetter
/// (clipper.cpp `ClipperOffset::AddPath` with ClipperUtils.cpp's shortest
/// edge, `DoOffset`, `OffsetPoint`, `DoMiter`, `DoSquare`) lays the raw
/// outline, each point rounded half up, and unites it with a positive
/// winding; the crossings that union makes are put where ClipperLib puts
/// them. Clipper2's own offset joins nearly straight corners and inner
/// corners otherwise, and its loops came out a few hundredths of a
/// millimetre off the reference's at such corners. Only a
/// counter-clockwise outline grown outward is done this way; anything
/// else gets `None`.
pub(crate) fn clipper_one_offset(
    points: &[Point2],
    delta: f64,
    miter_limit: f64,
) -> Option<Vec<Point2>> {
    let source = without_short_edges(points, (delta * 0.005).abs());
    let count = source.len();
    let area: i128 = (0..count)
        .map(|i| {
            let (a, b) = (source[i], source[(i + 1) % count]);
            i128::from(a.x) * i128::from(b.y) - i128::from(b.x) * i128::from(a.y)
        })
        .sum();
    if count < 3 || area < 0 || delta <= 0.0 {
        return None;
    }
    let round = |value: f64| (value + 0.5).floor() as i64;
    let normal = |a: Point2, b: Point2| {
        if a == b {
            return (0.0, 0.0);
        }
        let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        let f = 1.0 / (dx * dx + dy * dy).sqrt();
        (dy * f, -(dx * f))
    };
    let normals: Vec<(f64, f64)> = (0..count)
        .map(|j| normal(source[j], source[(j + 1) % count]))
        .collect();
    let limit = if miter_limit > 2.0 {
        2.0 / (miter_limit * miter_limit)
    } else {
        0.5
    };
    let mut raw = Vec::with_capacity(count * 2);
    let mut k = count - 1;
    for j in 0..count {
        let (nk, nj, at) = (normals[k], normals[j], source[j]);
        let along = |n: (f64, f64)| Point2 {
            x: round(at.x as f64 + n.0 * delta),
            y: round(at.y as f64 + n.1 * delta),
        };
        let mut sin = nk.0 * nj.1 - nj.0 * nk.1;
        let cos = nk.0 * nj.0 + nj.1 * nk.1;
        if (sin * delta).abs() < 1.0 {
            if cos > 0.0 {
                raw.push(along(nk));
                k = j;
                continue;
            }
        } else {
            sin = sin.clamp(-1.0, 1.0);
        }
        if sin * delta < 0.0 {
            raw.push(along(nk));
            raw.push(at);
            raw.push(along(nj));
        } else {
            let r = 1.0 + (nj.0 * nk.0 + nj.1 * nk.1);
            if r >= limit {
                let q = delta / r;
                raw.push(Point2 {
                    x: round(at.x as f64 + (nk.0 + nj.0) * q),
                    y: round(at.y as f64 + (nk.1 + nj.1) * q),
                });
            } else {
                let dx = (sin.atan2(nk.0 * nj.0 + nk.1 * nj.1) / 4.0).tan();
                raw.push(Point2 {
                    x: round(at.x as f64 + delta * (nk.0 - nk.1 * dx)),
                    y: round(at.y as f64 + delta * (nk.1 + nk.0 * dx)),
                });
                raw.push(Point2 {
                    x: round(at.x as f64 + delta * (nj.0 + nj.1 * dx)),
                    y: round(at.y as f64 + delta * (nj.1 - nj.0 * dx)),
                });
            }
        }
        k = j;
    }
    let path = Polygon { points: raw };
    let mut grown = edge_clip::union_positive([&path])
        .ok()?
        .into_iter()
        .next()?
        .contour
        .points;
    clipper_one_crossings(
        &mut grown,
        &[ExPolygon {
            contour: path,
            holes: Vec::new(),
        }],
    );
    Some(grown)
}

/// A side of the wall, from one point to the next, in mm.
type Side = ((f64, f64), (f64, f64));

/// Which of `sides` the wall begins with: the first whose start is nearest
/// `from`, measured as the reference measures it (WipeTower2.cpp
/// `generate_path`, `get_closet_idx`): in single precision, in the
/// layer's own frame (`lift` mm lower than the one planned here), each
/// start a scaled integer point unscaled to single precision, the
/// distance squared, and only a strictly nearer start taking over. A rib
/// wall is symmetric: the writer often stands as far from two starts in
/// exact numbers, and which one is nearer is decided in single precision
/// (cc1_two_rib, layer 0.6: (34.925, 223.925) to (35.286, 220.736) and
/// to (38.114, 223.564)).
fn nearest_side(sides: &[Side], from: (f64, f64), lift: f64) -> Option<usize> {
    let anchor = (from.0 as f32, (from.1 - lift) as f32);
    let unscaled = |value: f64| (scaled(value) as f32) * 1e-6f32;
    let mut best: Option<(usize, f32)> = None;
    for (index, (start, _)) in sides.iter().enumerate() {
        let dx = unscaled(start.0) - anchor.0;
        let dy = unscaled(start.1 - lift) - anchor.1;
        let distance = dx * dx + dy * dy;
        if best.is_none_or(|(_, least)| distance < least) {
            best = Some((index, distance));
        }
    }
    best.map(|(index, _)| index)
}

/// The pieces a loop is cut into, each side of them in turn round from the
/// one whose start is nearest `from`, as the lines that makes: the piece it
/// begins in is laid in two (WipeTower2.cpp `generate_path`).
fn laid_round(pieces: &[Vec<(f64, f64)>], from: (f64, f64), lift: f64) -> Vec<Vec<(f64, f64)>> {
    let mut sides: Vec<Side> = (pieces.iter())
        .flat_map(|piece| piece.windows(2).map(|pair| (pair[0], pair[1])))
        .collect();
    if let Some(first) = nearest_side(&sides, from, lift) {
        sides.rotate_left(first);
    }
    let mut runs: Vec<Vec<(f64, f64)>> = Vec::new();
    for (a, b) in sides {
        match runs.last_mut() {
            Some(run) if run.last() == Some(&a) => run.push(b),
            _ => runs.push(vec![a, b]),
        }
    }
    runs
}

/// `outline` with each of `corners` that lies on one of its slanted sides,
/// within a micrometre, and is not a point of it already, put in as a point.
fn with_corners(outline: &[(f64, f64)], corners: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let count = outline.len();
    let mut out = Vec::with_capacity(count + corners.len());
    for (index, a) in outline.iter().enumerate() {
        out.push(*a);
        let b = outline[(index + 1) % count];
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let length = dx.hypot(dy);
        // Only on a slanted side: one along the bed's axes is in line with
        // a corner on it exactly, there too, and loses it.
        if length <= 0.0 || dx.abs() < 1e-6 || dy.abs() < 1e-6 {
            continue;
        }
        let mut on: Vec<(f64, (f64, f64))> = corners
            .iter()
            .filter_map(|c| {
                let along = ((c.0 - a.0) * dx + (c.1 - a.1) * dy) / length;
                let off = ((c.0 - a.0) * dy - (c.1 - a.1) * dx).abs() / length;
                (off < 1e-3 && along > 1e-3 && along < length - 1e-3).then_some((along, *c))
            })
            .collect();
        on.sort_by(|x, y| x.0.total_cmp(&y.0));
        out.extend(on.into_iter().map(|(_, c)| c));
    }
    out
}

/// The lines a cone's foot is filled with where it stands out of the box
/// `span` wide and `deep` deep, `front` mm back, on the bed: slanted ones
/// side by side, left to right, first in front and the same turned about
/// the middle behind (WipeTower2.cpp `generate_support_cone_wall`).
fn cone_fill(
    wall: &[(f64, f64)],
    (span, front, deep): (f64, f64, f64),
    spacing: f64,
) -> Result<Vec<Vec<(f64, f64)>>, ClipError> {
    if span <= 2.0 * spacing || deep <= 2.0 * spacing {
        return Ok(Vec::new());
    }
    let boxed = [
        (0.0, front),
        (span, front),
        (span, front + deep),
        (0.0, front + deep),
    ];
    let inset = |points: &[(f64, f64)]| {
        edge_clip::offset(&[region(points)], -scaled(spacing / 2.0), Join::MITER)
    };
    let mut feet = edge_clip::difference(&inset(wall)?, &inset(&boxed)?)?;
    if feet.len() != 2 {
        return Ok(Vec::new());
    }
    feet.sort_by_key(|foot| foot.contour.points.iter().map(|p| p.y).min());
    // Where each slanted line, `at` along the way across them, crosses the
    // foot's edge: how far along itself.
    let turn = std::f64::consts::FRAC_1_SQRT_2;
    let edge: Vec<(f64, f64)> = (feet[0].contour.points.iter())
        .map(|p| (unscaled(p.x), unscaled(p.y)))
        .map(|(x, y)| ((x + y) * turn, (x - y) * turn))
        .collect();
    let [_, low, _, high] = bounds(edge.iter().copied());
    let count = ((high - low) / spacing).floor().max(1.0);
    let pitch = (high - low) / count;
    let mut lines = Vec::new();
    for row in 0..count as usize {
        let at = low + (row as f64 + 0.5) * pitch;
        let mut along: Vec<f64> = (edge.iter().zip(edge.iter().cycle().skip(1)))
            .filter(|(a, b)| (a.1 > at) != (b.1 > at))
            .map(|(a, b)| a.0 + (at - a.1) / (b.1 - a.1) * (b.0 - a.0))
            .collect();
        along.sort_by(f64::total_cmp);
        for [start, end] in along.as_chunks::<2>().0 {
            if end - start <= 1e-3 {
                continue;
            }
            let point = |along: f64| ((along + at) * turn, (along - at) * turn);
            let (from, to) = (point(*start), point(*end));
            lines.push(if row % 2 == 0 {
                vec![from, to]
            } else {
                vec![to, from]
            });
        }
    }
    let behind: Vec<Vec<(f64, f64)>> = (lines.iter())
        .map(|line| {
            (line.iter())
                .map(|(x, y)| (span - x, 2.0 * front + deep - y))
                .collect()
        })
        .collect();
    lines.extend(behind);
    Ok(lines)
}

/// Where a point of the tower's goes on the bed, worked as the reference
/// works it out, in single precision: turned with its layer about the
/// tower's middle (`WipeTowerWriter2::rotate`, with the layer's
/// `m_y_shift` and `m_internal_rotation`), moved by the ribs' offset,
/// written to three places in the tower's own frame, read back, turned
/// about the tower's corner with a turned tower and moved to the tower's
/// place (GCode.cpp `post_process_wipe_tower_moves`), and
/// written to three places again. So a point the reference writes a
/// micrometre one way, where its value falls about half way between two,
/// is written here the same way.
struct Frame {
    /// `m_wipe_tower_width`, `m_wipe_tower_depth`.
    span: f32,
    depth: f32,
    /// `m_rib_offset`.
    offset: (f32, f32),
    /// `m_wipe_tower_pos`.
    at: (f32, f32),
    /// The sine and cosine of `m_wipe_tower_rotation`, where it is turned.
    turn: Option<(f32, f32)>,
}

impl Frame {
    /// The point `x`, `y` of layer `layer`, planned in a frame `lift` mm
    /// up (the layer's y shift), as the G-code gives it.
    fn place(&self, layer: usize, lift: f64, x: f64, y: f64) -> Point2 {
        // The reference turns by 180° before each layer, from 0
        // (WipeTower2.cpp `generate`); its sum is exact in single
        // precision, its angle in radians is not.
        let degrees = 180.0 * (layer + 1) as f32;
        let angle = f64::from(degrees * (std::f64::consts::PI / 180.0) as f32);
        let (sin, cos) = angle.sin_cos();
        let (half_span, half_depth) = (self.span / 2.0, self.depth / 2.0);
        let px = x as f32 - half_span;
        let py = (y - lift) as f32 + (lift as f32 - half_depth);
        let (px, py) = (f64::from(px), f64::from(py));
        let rx = ((px * cos - py * sin) as f32 + half_span) + self.offset.0;
        let ry = ((px * sin + py * cos) as f32 + half_depth) + self.offset.1;
        // To the micrometre, exactly: a single's value times 1000 is
        // exact in double precision.
        let thousandths = |value: f32| (f64::from(value) * 1000.0).round_ties_even();
        let local = |value: f32| (thousandths(value) / 1000.0) as f32;
        let on_bed = |value: f32, at: f32| thousandths(value + at) as i64 * 1000;
        let (x, y) = (local(rx), local(ry));
        let (x, y) = match self.turn {
            Some((sin, cos)) => (cos * x - sin * y, sin * x + cos * y),
            None => (x, y),
        };
        Point2 {
            x: on_bed(x, self.at.0),
            y: on_bed(y, self.at.1),
        }
    }
}

/// Plans the tower for a print whose layers are `heights` mm thick.
/// `changes` has, for each layer, its tool changes in order: for each,
/// how the filament put away is rammed, or none when it is not. Every
/// change lays down `prime_volume`.
pub fn plan(
    changes: &[Vec<Option<Ramming>>],
    heights: &[f64],
    settings: &TowerSettings,
) -> Result<Tower, TowerError> {
    let changes: Vec<Vec<Change>> = changes
        .iter()
        .map(|layer| {
            layer
                .iter()
                .map(|ram| Change {
                    ram: *ram,
                    volume: settings.prime_volume,
                    filament: 0,
                    old: None,
                })
                .collect()
        })
        .collect();
    plan_changes(&changes, heights, settings)
}

/// Whether a printer can flush into its prime tower
/// (`flush_into_prime_tower`; PrintConfig.cpp
/// `flush_into_prime_tower_supported`): one whose change G-code flushes only
/// what it is told to.
pub fn flush_into_tower_supported(printer_model: &str) -> bool {
    matches!(
        printer_model,
        "Bambu Lab X1"
            | "Bambu Lab X1 Carbon"
            | "Bambu Lab X1E"
            | "Bambu Lab P1P"
            | "Bambu Lab P1S"
    ) || flush_into_tower_experimental(printer_model)
}

/// Those of them whose firmware flushes on its own by the flushing volumes
/// it reads in the file, which are zeros there for it
/// (`flush_into_prime_tower_experimental`).
pub fn flush_into_tower_experimental(printer_model: &str) -> bool {
    matches!(
        printer_model,
        "Bambu Lab A1" | "Bambu Lab A1 mini" | "Bambu Lab H2S"
    )
}

/// The tallest layer the nozzle of each of `count` filaments lays: its
/// `max_layer_height`, or three quarters of its width where none is given
/// (WipeTower.cpp `filament_max_layer_height`).
fn most_by_filament(
    settings: &Settings,
    count: usize,
    single_nozzle: bool,
) -> Result<Vec<f64>, ConfigError> {
    let list = |key: &str| settings.floats(key).map(Option::unwrap_or_default);
    let (most, widths) = (list("max_layer_height")?, list("nozzle_diameter")?);
    Ok((0..count.max(1))
        .map(|filament| {
            let nozzle = if single_nozzle { 0 } else { filament };
            let of = |all: &[Option<f64>]| all.get(nozzle).or(all.first()).copied().flatten();
            of(&most)
                .filter(|most| *most > 0.0)
                .unwrap_or(0.75 * of(&widths).unwrap_or(0.4))
        })
        .collect())
}

/// Folds each run of layers without a tool change into its last, whose
/// height becomes the run's, and marks the others as not laid. A run ends
/// before the layer that would make it higher than `most` for the filament
/// in hand, and the tower's first layer, which has the brim, is in none
/// (WipeTower.cpp `combine_sparse_wipe_tower_layers`, WipeTower.hpp
/// `combine_sparse_wipe_tower_plan`).
fn combine_sparse(changes: &[Vec<Change>], heights: &mut [f64], laid: &mut [bool], most: &[f64]) {
    let mut in_hand = (changes.iter().flatten().next())
        .and_then(|change| change.old)
        .unwrap_or(0);
    let mut pending = 0.0;
    for layer in 0..laid.len() {
        if let Some(change) = changes[layer].last() {
            in_hand = change.filament;
        }
        if layer == 0 || !changes[layer].is_empty() {
            pending = 0.0;
            continue;
        }
        let merged = pending + heights[layer];
        let most = most.get(in_hand).or(most.first()).copied().unwrap_or(0.0);
        let next_takes_it = laid.get(layer + 1).is_some()
            && changes[layer + 1].is_empty()
            && merged + heights[layer + 1] <= most + 1e-4;
        if next_takes_it {
            laid[layer] = false;
            pending = merged;
        } else {
            heights[layer] = merged;
            pending = 0.0;
        }
    }
}

/// [`plan`], with what each change lays down given with it: on a
/// printer of one nozzle, the flushing volume between the two filaments
/// ([`TowerSettings::wipe_volume`]). Blocks are planned each from its own
/// volume (WipeTower2.cpp `plan_toolchange`), so a layer whose changes
/// flush more takes more of the tower's depth.
pub fn plan_changes(
    changes: &[Vec<Change>],
    heights: &[f64],
    settings: &TowerSettings,
) -> Result<Tower, TowerError> {
    let count = changes.len();
    let mut tower = Tower {
        layers: vec![TowerLayer::default(); count],
        footprint: None,
        outline: None,
        corners: None,
        run_ins: Vec::new(),
        envelope: None,
        mesh_bottom: None,
        body: None,
        banded: false,
        timed: false,
        primed: Vec::new(),
    };
    // For the time its loops take, or for the photos of a smooth timelapse,
    // it stands on every layer, with no change of filament on any: its wall,
    // and the loops there are.
    let last = changes.iter().rposition(|changes| !changes.is_empty());
    let timed = (settings.time_loops)
        .or(settings.smooth.then_some(0))
        .filter(|_| last.is_none());
    let Some(last) = last.or_else(|| timed.and_then(|_| count.checked_sub(1))) else {
        return Ok(tower);
    };
    if !settings.enabled {
        return Ok(tower);
    }
    tower.timed = timed.is_some() && settings.time_loops.is_some();
    let line = WIDTH_TO_NOZZLE * settings.nozzle_diameter;
    // The layers the tower is laid on: every one up to the last tool
    // change, or with the layers that have none left out, only those that
    // have one. The tower's first layer stays the print's first all the
    // same, laid or not (WipeTower2.cpp `plan_toolchange`, which takes the
    // first layer planned for it; GCode.cpp `is_empty_wipe_tower_gcode`,
    // which leaves it out when it has no change).
    let skip = settings.skip_sparse;
    let mut laid: Vec<bool> = (0..=last)
        .map(|layer| !skip || !changes[layer].is_empty())
        .collect();
    // Or a run of those that have none is laid as one, by its last.
    let own_heights = heights;
    let mut heights = heights.to_vec();
    if !settings.combined_most.is_empty() {
        combine_sparse(changes, &mut heights, &mut laid, &settings.combined_most);
    }
    let heights = &heights[..];
    // With a band to each kind of material, those say how deep each layer
    // is and where its changes go.
    let banded_at =
        |span: f64| blocks::Blocks::plan(&changes[..=last], heights, &laid, settings, span);
    // What each layer's tool changes take of a tower `span` wide.
    let used_at = |span: f64, layer: usize| -> f64 {
        changes[layer]
            .iter()
            .map(|change| {
                settings
                    .planned_by(
                        span,
                        heights[layer],
                        layer == 0,
                        change.ram,
                        change.volume,
                        settings.beads(change.old, change.filament),
                    )
                    .depth()
            })
            .sum()
    };
    // A layer is as deep as its tool changes need, and no shallower than
    // any layer above it, so nothing is laid over air.
    let blocks_at = |span: f64| {
        (0..=last)
            .map(|layer| used_at(span, layer))
            .fold(0.0, f64::max)
    };
    let mut span = settings.width.max(6.0 * line);
    // A tower with a ribbed wall takes the ground of the one set but as
    // a square, to the next whole line (WipeTower2.cpp `generate`).
    if matches!(settings.wall, Wall::Ribs { .. }) {
        let deep = banded_at(span).map_or_else(|| blocks_at(span), |b| f64::from(b.total()));
        span = (((deep + line) * span).sqrt() / line).ceil() * line;
    }
    let banded = banded_at(span);
    // The time tower is as deep all the way up as its height needs, and with
    // ribs a square (`apply_time_tower_depth`).
    let timed_depth = timed.map(|_| least_depth(heights.iter().sum()));
    if let Some(depth) = timed_depth.filter(|_| matches!(settings.wall, Wall::Ribs { .. })) {
        span = (depth / line - 1e-6).ceil() * line;
    }
    // The same, summed as the reference sums them, in single precision
    // (WipeTower2.cpp `toolchanges_depth`, `plan_tower`): the ribs are
    // laid from these to the unit.
    let used32 = |layer: usize| -> f32 {
        changes[layer]
            .iter()
            .map(|change| {
                settings
                    .planned_by(
                        span,
                        heights[layer],
                        layer == 0,
                        change.ram,
                        change.volume,
                        settings.beads(change.old, change.filament),
                    )
                    .depth32()
            })
            .fold(0.0f32, |sum, depth| sum + depth)
    };
    let mut deep32 = vec![0.0f32; last + 1];
    let mut most32 = 0.0f32;
    for layer in (0..=last).rev() {
        most32 = most32.max(used32(layer));
        deep32[layer] = most32;
    }
    if let Some(depth) = timed_depth {
        most32 = (depth - line) as f32;
        deep32.fill(most32);
    }
    if let Some(banded) = &banded {
        most32 = banded.total();
        for (layer, deep) in deep32.iter_mut().enumerate() {
            *deep = banded.layer(layer).0;
        }
    }
    // WipeTower2.cpp `plan_tower`, WipeTower.cpp `get_auto_brim_by_height`.
    let brim_width = if settings.brim_width < 0.0 {
        own_heights[..=last].iter().sum::<f64>().min(100.0) * 0.08
    } else {
        settings.brim_width
    };
    let shape = Shape {
        span,
        blocks: match (timed_depth, &banded) {
            (Some(depth), _) => depth - line,
            (None, Some(banded)) => f64::from(banded.total()),
            (None, None) => blocks_at(span),
        },
        height: own_heights[..=last].iter().sum(),
        line,
        wall: settings.wall,
        blocks32: most32,
    };
    // A layer is as deep as its own tool changes and those of the layers
    // above it need, and no deeper (`plan_tower`).
    let mut deep = vec![0.0; last + 1];
    let mut most: f64 = 0.0;
    for layer in (0..=last).rev() {
        most = most.max(used_at(span, layer));
        deep[layer] = most;
    }
    tower.banded = banded.is_some();
    if banded.is_some() {
        deep = deep32.iter().map(|deep| f64::from(*deep)).collect();
    }
    if let Some(depth) = timed_depth {
        deep.fill(depth - line);
        // Its middle lines, as the reference takes it (`z_and_depth_pairs`).
        tower.body = Some((depth - line).min(span));
    }
    // How far back each layer is laid (`m_y_shift`): in the middle of the
    // tower, or with bands where they stand on their own ground.
    let shift_of = |layer: usize| banded.as_ref().map(|banded| banded.layer(layer).1);
    // The tower is turned end for end on every other layer, about its
    // middle (WipeTower2.cpp `generate`: `m_internal_rotation += 180`
    // before each layer, starting from 0, so the first layer is turned;
    // `WipeTowerWriter2::rotate`). Everything a layer lays is planned
    // unturned, as there, and turned as it is placed: its blocks, rams,
    // gaps and the nozzle's way in, its fill, wall and brim. The
    // reference turns by a sum of 180s in single precision, a few
    // micrometres off on a tall tower; here the turn is exact.
    let depth = shape.blocks + line;
    let turned = |layer: usize| layer.is_multiple_of(2);
    let turn = |turned: bool, (x, y): (f64, f64)| {
        if turned {
            (span - x, depth - y)
        } else {
            (x, y)
        }
    };
    // The tower stands where the wall of its first layer, ribs and all,
    // turned as it is laid, has its corner on the place set
    // (`set_rib_offset`).
    let first_wall = shape.wall(heights[0], deep[0], deep32[0], shift_of(0))?;
    let corner = match settings.wall {
        // A cone goes round the box, which stands there.
        Wall::Cone { .. } => (0.0, 0.0),
        _ => first_wall
            .iter()
            .map(|p| turn(turned(0), *p))
            .fold((f64::MAX, f64::MAX), |(x, y), p| (x.min(p.0), y.min(p.1))),
    };
    let frame = Frame {
        span: span as f32,
        depth: depth as f32,
        offset: (-corner.0 as f32, -corner.1 as f32),
        at: (settings.x as f32, settings.y as f32),
        turn: (settings.turned != 0.0).then(|| {
            let angle = settings.turned as f32 / 180.0 * std::f32::consts::PI;
            angle.sin_cos()
        }),
    };
    // A point of layer `layer`'s, planned in its frame `lift` mm up.
    let place_turned = |layer: usize, lift: f64, x: f64, y: f64| frame.place(layer, lift, x, y);

    let first_laid = laid.iter().position(|laid| *laid).unwrap_or(0);
    // The layer laid last before each, which a layer is laid on.
    let laid_below = |layer: usize| (0..layer).rev().find(|below| laid[*below]);
    // How each new nozzle comes in, and which changes are interfaces, with
    // the gaps their run-ins go through, by layer.
    let ways: Vec<Vec<WayIn>> = (0..=last)
        .map(|layer| {
            let mut taken = 0.0;
            (changes[layer].iter().enumerate())
                .map(|(index, change)| {
                    let planned = settings.planned_by(
                        span,
                        heights[layer],
                        layer == 0,
                        change.ram,
                        change.volume,
                        settings.beads(change.old, change.filament),
                    );
                    let own = banded.as_ref().map(|banded| banded.change(layer, index));
                    let first_row = (banded.as_ref().zip(own)).map(|(banded, own)| {
                        let wipe = settings.beads(change.old, change.filament).wipe;
                        f64::from(banded.first_row(settings, own.at.wipe, layer == 0, wipe))
                    });
                    let way = way_in(
                        settings,
                        layer,
                        index,
                        change,
                        &planned,
                        taken,
                        own.as_ref(),
                        first_row,
                        span,
                    );
                    taken += planned.depth();
                    way
                })
                .collect()
        })
        .collect();
    let run_in_gaps = interface::run_in_gaps(&ways, &laid, depth, |layer| {
        shift_of(layer).map_or_else(|| shape.lift(deep[layer]), f64::from)
    });
    // Tool changes made on the layers below (`m_num_tool_changes`).
    let mut made = 0usize;
    // Which way the tower's writer last laid a row, which picks the
    // corner its frame is begun at (WipeTower2.cpp `m_left_to_right`):
    // set by each change's rows, kept from layer to layer.
    let mut left_to_right = true;
    // How tall the tower stands, by the layers laid.
    let mut tower_top = 0.0;

    let mut top = 0.0;
    for layer in 0..=last {
        let first = layer == 0;
        let height = heights[layer];
        top += own_heights[layer];
        if laid[layer] {
            tower_top += height;
        }
        // With layers left out, the tower's lines and its frame go at the
        // first layer's speed as long as no more than one tool change has
        // been made, "it must be still the first layer" (WipeTower2.cpp
        // `toolchange_Wipe`, `finish_layer`); their rows stay spaced as
        // the print's first layer has them only on it.
        let slow = |made: usize| first || (skip && made <= 1);
        // Which change the wall and the fill go after.
        let finish_after = match &banded {
            Some(banded) => banded.wall_after(layer),
            None => blocks::wall_after(&changes[layer], settings),
        };
        let finish_slow = slow(made + finish_after.map_or(0, |after| after + 1));
        let flow = settings.flow(height)?;
        let path = |points: Vec<Point2>| ExtrusionPath {
            points,
            role: Role::PrimeTower,
            flow,
            in_turn: false,
            part: 0,
        };
        let per_mm = |width: f64| height * (width - height * (1.0 - PI / 4.0));
        // What the layer lays is measured from its own front, and turned
        // with the layer.
        let blocks = deep[layer];
        let lift = shift_of(layer).map_or_else(|| shape.lift(blocks), f64::from);
        let place = |x: f64, y: f64| place_turned(layer, lift, x, y);
        let at = |x: f64, y: f64| place(x, y + lift);

        // Tool changes take their blocks from the front
        // (`toolchange_Unload`, `toolchange_Wipe`).
        let mut taken = 0.0;
        // Where the wall is left open, the nozzle coming in irons the
        // tower flat first (WipeTower2.cpp `toolchange_Wipe`, with
        // `m_use_gap_wall`).
        let iron = settings.wall_gap;
        // Lines for what a box `low` to `high` deep, a line in from the
        // wall's, has no purge in (WipeTower2.cpp `fill_region`): a frame,
        // and inside it lines solid on the bed, or above it from front to
        // back close enough together to carry the layer over them; and
        // where `solid`, for what does not bridge, rows a line and a half
        // apart. Laid in the reference's order, as given (`TOWER_FILL`):
        // the frame from its top corner on the side the writer is on,
        // `rightward`, round, then along its sides to its lower left
        // (`TOWER_WAY`, from `way`) and the fill. Gives where the writer
        // ends, in the layer's frame without its lift.
        let (left, right) = (line, span - line);
        let fill_path = |points: Vec<Point2>| ExtrusionPath {
            part: ExtrusionPath::TOWER_FILL,
            ..path(points)
        };
        let way_path = |points: Vec<Point2>| ExtrusionPath {
            part: ExtrusionPath::TOWER_WAY,
            ..path(points)
        };
        let fill_box = |out: &mut Vec<ExtrusionPath>,
                        (low, high): (f64, f64),
                        rightward: bool,
                        slow: bool,
                        solid: bool|
         -> (f64, f64) {
            let fill = high - low;
            let begun = if rightward {
                (right, high)
            } else {
                (left, high)
            };
            if fill > line - 1e-3 {
                let corners = [
                    at(left, low),
                    at(right, low),
                    at(right, high),
                    at(left, high),
                ];
                // `rectangle` from that corner.
                let first = if rightward { 2 } else { 3 };
                out.push(fill_path(
                    (0..=4).map(|step| corners[(first + step) % 4]).collect(),
                ));
            }
            let mut way = vec![begun];
            if begun.0 > left + WT_EPSILON {
                way.push((left, begun.1));
            }
            if begun.1 > low + WT_EPSILON {
                way.push((left, low));
            }
            if way.len() == 1 {
                way.push(begun);
            }
            out.push(way_path(way.into_iter().map(|(x, y)| at(x, y)).collect()));
            // Where the tower's writer is once the frame and fill are
            // down: at the fill box's lower left, where it goes after the
            // frame whether there is one or not, or where the fill ends.
            let mut ends = (left, low);
            let room = fill - line;
            if room > line {
                let start = left + 2.0 * line;
                if slow || solid {
                    // On the bed, lines that touch the frame.
                    let (inset, factor) = if slow { (1.0, 1.0) } else { (2.0, 1.5) };
                    let (left, right) = (left + inset * line, right - inset * line);
                    let count = (room / (line * factor)) as usize;
                    // The reference divides by nothing for a single row
                    // (`fill_region`, `n - 1`), which lays it at the first.
                    let pitch = if count > 1 {
                        (room - line) / (count - 1) as f64
                    } else {
                        0.0
                    };
                    let mut points = vec![at(start, low)];
                    let mut x = start;
                    for row in 0..count {
                        let y = low + line + row as f64 * pitch;
                        points.push(at(x, y));
                        x = if row % 2 == 1 { left } else { right };
                        points.push(at(x, y));
                    }
                    points.push(at(x, high));
                    ends = (x, high);
                    out.push(fill_path(points));
                } else {
                    // One line up the left, then one every so far across,
                    // each from the end the last stopped at.
                    out.push(fill_path(vec![at(start, low), at(start, high)]));
                    let (left, right) = (start, right - 2.0 * line);
                    let count = 1 + ((right - left) / settings.bridging) as usize;
                    let pitch = (right - left) / count as f64;
                    let mut from = high;
                    for column in 1..=count {
                        let x = left + column as f64 * pitch;
                        let to = if column % 2 == 1 { low } else { high };
                        out.push(fill_path(vec![at(x, from), at(x, to)]));
                        ends = (x, to);
                        from = to;
                    }
                }
            }
            ends
        };
        // What bands have left, one after another (`finish_layer_impl`
        // with its `band_fills`): to the nearer top corner of each along
        // the tower's side first, so that the tower is crossed level.
        let fill_bands = |out: &mut Vec<ExtrusionPath>,
                          fills: &[blocks::Fill],
                          rightward: bool,
                          slow: bool|
         -> (f64, f64) {
            let mut writer: Option<(f64, f64)> = None;
            for fill in fills {
                let (low, high) = (f64::from(fill.low), f64::from(fill.high));
                let mut rightward = rightward;
                if let Some((x, y)) = writer {
                    rightward = (x - left).abs() >= (x - right).abs();
                    let corner = if rightward { right } else { left };
                    out.push(way_path(vec![at(x, y), at(x, high), at(corner, high)]));
                }
                writer = Some(fill_box(out, (low, high), rightward, slow, fill.solid));
            }
            // With nothing to fill the writer starts at the tower's corner.
            writer.unwrap_or((line, line))
        };
        // The layer's lines before its first change, by the filament in
        // hand, where that does not lay the wall as well.
        let (first_slow, before_right) = (slow(made), left_to_right);
        if let Some(banded) = banded.as_ref().filter(|_| finish_after.is_some()) {
            let fills = banded.fills(layer, blocks::FillBy::Start, false, first_slow);
            if !fills.is_empty() {
                let mut lines = Vec::new();
                fill_bands(&mut lines, &fills, before_right, first_slow);
                tower.layers[layer].before = lines;
            }
        }
        // The corner of each change's block.
        let mut block_corners: Vec<Point2> = Vec::with_capacity(changes[layer].len());
        let mut finish_left_to_right = left_to_right;
        for (index, change) in changes[layer].iter().enumerate() {
            let ram = &change.ram;
            let beads = settings.beads(change.old, change.filament);
            let (wide, wipe_line) = (beads.ram, beads.wipe);
            let step = wipe_line * settings.row_step(first);
            let row = wipe_line * settings.extra_flow;
            // A block's rows lay `wipe_tower_extra_flow` times a tower line.
            let own_flow = if wipe_line == line {
                flow
            } else {
                Flow::new(wipe_line, height, wipe_line / WIDTH_TO_NOZZLE)?
            };
            let wipe_flow = own_flow.with_spacing(own_flow.spacing * settings.extra_flow)?;
            let planned = settings.planned_by(
                span,
                height,
                first,
                *ram,
                change.volume,
                settings.beads(change.old, change.filament),
            );
            // With bands the change's box, or its ram, is where its band
            // has got to, and a split change's rows are in another.
            let mut used = taken;
            let mut full = used + planned.depth();
            let mut first_row = used + step - (wipe_line + row - line) / 2.0;
            let (mut split, mut slow_first) = (false, false);
            if let Some(banded) = &banded {
                let change = banded.change(layer, index);
                used = f64::from(change.at.ram);
                full = f64::from(change.at.wipe) + f64::from(change.rows);
                if !change.split {
                    full += f64::from(change.ramming);
                }
                first_row = f64::from(banded.first_row(settings, change.at.wipe, first, wipe_line));
                (split, slow_first) = (change.split, change.slow_first_row);
            }
            // How far in this change's rows start.
            let slot = stagger_slot(layer, index);
            let way = ways[layer][index];
            let staggered = way.staggered;
            let mut block = Block::default();
            let (mut x, mut y, mut rightward) = (1.5 * line, first_row, true);
            if let Some(ram) = ram {
                // The ram: a wide line from the left, turning at the far
                // side for as long as it lasts.
                let spacing = wide * settings.ram_step(change.old);
                let pitch = spacing * settings.extra_spacing;
                let (left, right) = (1.5 * line, span - 1.5 * line);
                y = line / 2.0 + used + pitch / 2.0;
                let mut room = right - left;
                let mut lines = Vec::new();
                let mut moves = Vec::new();
                // Where the ram would end over the open part of the layer
                // below, a line is laid up to it first for it to rest on.
                // Below is the tower's layer laid last, under one with
                // layers left out between: not as the reference, which
                // looks at the print's layer below whether the tower was
                // laid on it or not (WipeTower2.cpp `toolchange_Unload`).
                let below = match laid_below(layer) {
                    Some(below) if below != first_laid => Some(used_at(span, below) + line),
                    _ => None,
                };
                let lead = planned.first_wipe - wide;
                // On bands no ram ends over nothing.
                let leads = banded.is_none()
                    && below.is_some_and(|open| used + planned.ramming > open + 0.5 * line)
                    && lead > 0.0;
                let rammed = Flow::new(wide, height, settings.nozzle_diameter)?;
                if let Some(swapping) = &settings.swapping {
                    let site = unload::Site {
                        left,
                        right,
                        y,
                        line,
                        flow: rammed,
                        pitch,
                        spacing,
                        lead: if leads { lead } else { 0.0 },
                        lead_flow: flow,
                        at: &at,
                    };
                    let out = swapping.unload(change.old.unwrap_or(0), &site);
                    (lines, moves) = (out.lines, out.moves);
                    (x, y, rightward) = (out.x, out.y, out.rightward);
                } else {
                    if leads {
                        lines.push(path(vec![at(x, y), at(x + lead, y)]));
                        x += lead;
                        room -= lead;
                    }
                    let mut left_over = planned.ram_length;
                    let mut points = vec![at(x, y)];
                    while left_over > 1e-4 {
                        let stretch = left_over.min(room);
                        x += if rightward { stretch } else { -stretch };
                        points.push(at(x, y));
                        left_over -= stretch;
                        room -= stretch;
                        if room < 1e-3 {
                            lines.push(ExtrusionPath {
                                points: std::mem::take(&mut points),
                                role: Role::PrimeTower,
                                flow: rammed,
                                in_turn: false,
                                part: 0,
                            });
                            y += pitch;
                            rightward = !rightward;
                            room = right - left;
                            points.push(at(x, y));
                        }
                    }
                    if points.len() >= 2 {
                        lines.push(ExtrusionPath {
                            points,
                            role: Role::PrimeTower,
                            flow: rammed,
                            in_turn: false,
                            part: 0,
                        });
                    }
                    // To and fro along the row it ended on, while it cools.
                    let far = if (left - x).abs() >= (right - x).abs() {
                        left
                    } else {
                        right
                    };
                    block.cool = Some([at(x, y), at(far, y)]);
                    // The new nozzle's rows carry on in the far half of the
                    // ram's last, and the old one waits a line beyond that.
                    y += (wide - wipe_line) / 2.0;
                }
                block.ram = Some(Rammed {
                    lines,
                    speed: ram.flow / per_mm(wide),
                    moves,
                    park: at(x, y + line),
                });
            }
            if ram.is_none() && settings.swapping.is_none() {
                // Along the row a ram would start.
                let pitch = wide * settings.ram_step(change.old) * settings.extra_spacing;
                let y = line / 2.0 + used + pitch / 2.0;
                block.cool = Some([at(1.5 * line, y), at(span - 1.5 * line, y)]);
            }
            block_corners.push(at(line / 2.0, line / 2.0 + used));

            // The new nozzle's rows, from side to side: until the block
            // is full where nothing was rammed, and otherwise until the
            // plastic asked for is down (`toolchange_Wipe`). Each row is
            // laid faster than the one before, from a third of the speed
            // the tower is laid at up to all of it.
            let (left, right) = (line / 2.0, span - line / 2.0);
            let whole = ram.is_none() || split;
            let mut owed = change.volume / per_mm(wipe_line) / settings.extra_flow;
            if split {
                // In the new filament's band, from the side the ram ended
                // nearer, the whole of its first row.
                rightward = way.from_left;
                x = if way.from_left {
                    left + line
                } else {
                    right - line
                };
                y = first_row;
            }
            let split_start = (x, y);
            // The new filament is pushed down where the old was put away, a
            // line behind its first row.
            let load = settings.swapping.as_ref().map(|swapping| {
                let from = (x, y + line);
                let sides = (line / 2.0, span - line / 2.0);
                (from, swapping.load(change.filament, sides, line, from, &at))
            });
            if (if rightward { right - x } else { x - left }) < 2.5 * row {
                x = if rightward { right - row } else { left + row };
                y += step;
                rightward = !rightward;
            }
            let target = settings.wipe_target(slow(made + index));
            // The first row on another kind of material as slowly as the
            // tower's first layer begins.
            let mut feed = 0.33
                * if slow_first {
                    target.min(settings.first_layer_speed as f32 * 60.0)
                } else {
                    target
                };
            // A block with nothing rammed starts where the reference's
            // does, in the corner of the space it cleans (WipeTower2.cpp
            // `emit_planned_tool_change`: `cleaning_box.ld` and the depth
            // used before it), and the new nozzle moves to its first row
            // from there; a nozzle changed over the tower is changed there.
            // On the way it goes where the unload leaves it, a line further
            // back than the first row's start, and from there to that
            // start (`toolchange_Unload` with `m_whole_row_wipe`, the move
            // to the current position in `toolchange_Change`, and
            // `emit_planned_tool_change`'s travel a line down).
            let mut wipe = if split || load.is_some() || (way.interface && !whole) {
                // The new nozzle is taken to its band before its filament
                // is pushed on, then a line down to its first row.
                let (from, first_row) = split_start;
                let mut wipe = Wipe::new(at(from, first_row + line), wipe_flow);
                wipe.go(at(from, first_row), None);
                wipe
            } else if whole {
                let mut wipe = Wipe::new(at(line / 2.0, line / 2.0 + used), wipe_flow);
                wipe.go(at(1.5 * line, first_row + line), None);
                wipe.go(at(1.5 * line, first_row), None);
                wipe
            } else {
                Wipe::new(at(x, y), wipe_flow)
            };
            let contact = way.interface.then(|| Contact {
                interfaces: &settings.interfaces,
                filament: change.filament,
                way,
                line,
                span,
                flow: own_flow,
                speed: 0.33 * f64::from(settings.wipe_target(false)) / 60.0,
            });
            if let Some(contact) = &contact {
                contact.before(&mut wipe, &at);
            }
            wipe.go(at(x, y), None);
            if let Some((_, load)) = load {
                wipe.load = load;
            }
            // Every tool change but the tower's first layer's starts so
            // many rows further in, in turn (`stagger_offset_for`); what
            // it skips is filled at the end.
            let hop = staggered.min((full - y).max(0.0));
            let (start_x, start_y, start_rightward) = (x, y, rightward);
            if hop > WT_EPSILON {
                y += hop;
                wipe.go(at(x, y), None);
            }
            for row_index in 0.. {
                if row_index != 0 {
                    feed = next_feed(feed, target);
                }
                let speed = f64::from(feed) / 60.0;
                let before = x;
                let end = if rightward {
                    right - line / 2.0
                } else {
                    left + line / 2.0
                };
                if row_index == 0 && iron {
                    // The nozzle that has just come in through the gap in
                    // the wall lays a little, is pulled back and irons the
                    // tower flat round where it is, then lays the row.
                    let toward = if rightward { 1.0 } else { -1.0 };
                    let edge = if rightward { right } else { left };
                    let length = IRON_LENGTH.min((edge - x).abs());
                    x += toward * length;
                    wipe.lay(at(x, y), speed);
                    wipe.strokes.push(TowerStroke::Retract);
                    x -= toward * 1.5 * length;
                    wipe.go(at(x, y), Some(IRON_BACK_SPEED));
                    x += toward * 0.5 * length;
                    wipe.go(at(x, y), Some(IRON_SLOW_SPEED));
                    let area = (settings.iron_areas.get(change.filament))
                        .or(settings.iron_areas.first())
                        .copied()
                        .unwrap_or(4.0);
                    if staggered > 0.0 {
                        x = settings.iron_middle(x, area, left, right, slot);
                        wipe.go(at(x, y), Some(IRON_SLOW_SPEED));
                    }
                    let mut onward = x + toward * length;
                    if settings.stagger {
                        onward = if rightward {
                            onward.min(right - line / 2.0)
                        } else {
                            onward.max(left + line / 2.0)
                        };
                    }
                    // A square spiral out from where the nozzle is, a
                    // line further out each turn (`spiral_flat_ironing`).
                    let turns = ((area.max(0.0) as f32).sqrt() / line as f32 / 2.0).ceil() as usize;
                    let (mut low, mut high) = ((x - line, y - line), (x + line, y + line));
                    let mut at_y = y;
                    for _ in 0..turns {
                        for (to_x, to_y) in [
                            (high.0, at_y),
                            (high.0, high.1),
                            (low.0, high.1),
                            (low.0, low.1),
                        ] {
                            at_y = to_y;
                            wipe.go(at(to_x, to_y), Some(IRON_SPEED));
                        }
                        high = (high.0 + line, high.1 + line);
                        low = (low.0 - line, low.1 - line);
                    }
                    x = onward;
                    wipe.go(at(x, y), Some(speed));
                    wipe.strokes.push(TowerStroke::Unretract);
                }
                x = end;
                wipe.lay(at(x, y), speed);
                if y + 1e-4 > full - 0.5 * row {
                    break;
                }
                owed -= (before - x).abs();
                if !whole && owed < 1e-3 {
                    break;
                }
                y += step;
                wipe.lay(at(x, y), speed);
                rightward = !rightward;
            }
            // What the stagger skipped, from where the rows would have
            // started up to where they did.
            if hop > WT_EPSILON && (owed > WT_EPSILON || whole) {
                let speed = f64::from(feed) / 60.0;
                (x, y, rightward) = (start_x, start_y, start_rightward);
                // As fast as the last row was really laid, which may be
                // slower than the tower asks: the reference's travel there
                // names no speed.
                wipe.go(at(x, y), None);
                let top = start_y + hop;
                while y + 1e-4 < top {
                    let before = x;
                    x = if rightward {
                        right - line / 2.0
                    } else {
                        left + line / 2.0
                    };
                    wipe.lay(at(x, y), speed);
                    owed -= (before - x).abs();
                    if (!whole && owed < WT_EPSILON) || y + step + 1e-4 >= top {
                        break;
                    }
                    y += step;
                    wipe.lay(at(x, y), speed);
                    rightward = !rightward;
                }
            }
            if let Some(contact) = &contact {
                contact.after(&mut wipe);
            }
            block.lines.extend(wipe.lines());
            block.wipe = Some(wipe);
            tower.layers[layer].changes.push(block);
            if banded.is_none() {
                taken += planned.depth();
            }
            // As the rows left it, turned once more where the layer's
            // last tool is still to come (`toolchange_Wipe`, its end); the
            // frame goes on after the layer's first change.
            left_to_right = rightward;
            if changes[layer]
                .last()
                .is_some_and(|last| last.filament != change.filament)
            {
                left_to_right = !left_to_right;
            }
            if finish_after == Some(index) {
                finish_left_to_right = left_to_right;
            } else if let Some(banded) = &banded {
                let fills = banded.fills(layer, blocks::FillBy::Change(index), false, first_slow);
                if !fills.is_empty() {
                    let mut lines = Vec::new();
                    let slow = slow(made + index + 1);
                    fill_bands(&mut lines, &fills, left_to_right, slow);
                    if let Some(block) = tower.layers[layer].changes.last_mut() {
                        block.fill = lines;
                    }
                }
            }
        }

        // The depth no tool change uses, or what of the bands the filament
        // that lays the wall has to fill (`finish_layer`).
        let mut finish = Vec::new();
        // Above its first layer the time tower has no fill, but loops.
        let loops_here = timed.filter(|_| !first);
        let ends = if loops_here.is_some() {
            let x = if finish_left_to_right {
                span - line
            } else {
                line
            };
            (x, blocks)
        } else if let Some(banded) = &banded {
            let by = finish_after.map_or(blocks::FillBy::Start, blocks::FillBy::Change);
            let fills = banded.fills(layer, by, true, first_slow);
            fill_bands(&mut finish, &fills, finish_left_to_right, finish_slow)
        } else {
            let fill = ((blocks - taken).max(0.0) - line).max(0.0);
            // Under a soluble filament the fill is laid close.
            let solid = changes
                .get(layer + 1)
                .is_some_and(|above| blocks::changes_soluble(above, settings));
            fill_box(
                &mut finish,
                (blocks - fill, blocks),
                finish_left_to_right,
                finish_slow,
                solid,
            )
        };
        // Where the writer is then, in the layer's frame with its lift, as
        // the wall and brim are.
        let mut writer_at = (ends.0, ends.1 + lift);

        // The wall, its line's middle on the outline, left open where a
        // nozzle comes in.
        let wall = shape.wall(top, blocks, deep32[layer], shift_of(layer))?;
        let closed = |outline: &[(f64, f64)]| -> Vec<Point2> {
            outline
                .iter()
                .chain(outline.first())
                .map(|(x, y)| place(*x, *y))
                .collect()
        };
        let mut gaps = Vec::new();
        let mut first_gap_left = None;
        let ways_in = ways[layer].iter().zip(&block_corners);
        for (block, (way, corner)) in tower.layers[layer].changes.iter_mut().zip(ways_in) {
            // The nozzle comes in through the gap to a point level with
            // it, a line in from the block's side on the gap's side, the
            // column the block's first moves take (WipeTower2.cpp
            // `emit_planned_tool_change`, `gap_entry`; GCode.cpp
            // `travel_to_tower_gap`).
            if settings.wall_gap {
                let side = if way.from_left { 0.0 } else { span };
                if let Some((along, _)) = crossing(&wall, way.from_left, side, way.gap + lift) {
                    gaps.push(along);
                    first_gap_left.get_or_insert(way.from_left);
                    let inward = 1.5 * line;
                    let x = if way.from_left { inward } else { span - inward };
                    block.enter = vec![place(x, way.gap + lift)];
                }
            }
            // A ram starts from the block's corner, where the change
            // starts (`toolchange_Unload`: the travel to
            // `ramming_start_pos` from the change's start position).
            if block.ram.is_some() {
                block.enter.push(*corner);
            }
        }
        // And where a purge runs in, here or on one of the next layers
        // (`combined_gaps`).
        let run_ins = &run_in_gaps[layer];
        for (left, y) in run_ins {
            let side = if *left { 0.0 } else { span };
            if let Some((along, _)) = crossing(&wall, *left, side, *y)
                && gaps.iter().all(|gap: &f64| (gap - along).abs() > 1e-3)
            {
                gaps.push(along);
                first_gap_left.get_or_insert(*left);
            }
        }
        // The wall, whole or in pieces, known as the wall by its part
        // number: the writer lays it as one, as the reference's
        // (WipeTower2.cpp `generate_path`).
        let wall_path = |points: Vec<Point2>| ExtrusionPath {
            part: ExtrusionPath::TOWER_WALL,
            ..path(points)
        };
        // Begun at the side whose start is nearest the writer, and round
        // from there (`generate_path`); the writer then ends where the
        // side before it ends.
        // A wall cut open is handed on through single precision
        // (WipeTower2.cpp `remove_points_from_polygon`: each point
        // unscaled to a single and scaled back, truncated), which moves
        // some of its points by a unit.
        let wall = if gaps.is_empty() {
            wall
        } else {
            let through = |value: f64| {
                let single = (scaled(value) as f64 * 1e-6) as f32;
                unscaled((single / 1e-6f32) as i64)
            };
            wall.iter()
                .map(|(x, y)| (through(*x), through(*y - lift) + lift))
                .collect()
        };
        let pieces = if gaps.is_empty() {
            vec![wall.iter().chain(wall.first()).copied().collect()]
        } else {
            opened(&wall, &gaps, GAP_HALF * line)
        };
        // What a cone covers of the bed past the box is filled.
        let mut pieces = pieces;
        if first && matches!(settings.wall, Wall::Cone { .. }) {
            pieces.extend(cone_fill(&wall, (span, lift, blocks + line), flow.spacing)?);
        }
        let runs = laid_round(&pieces, writer_at, lift);
        // The writer is handed each point unscaled to single precision
        // (`generate_path`: `unscaled<float>`, the integer as a single
        // times the scaling factor as a single).
        let single = |value: f64| f64::from((scaled(value) as f32) * 1e-6f32);
        let handed = |run: &[(f64, f64)]| -> Vec<Point2> {
            (run.iter())
                .map(|(x, y)| place(single(*x), single(*y - lift) + lift))
                .collect()
        };
        for run in &runs {
            finish.push(wall_path(handed(run)));
        }
        if let Some(end) = runs.last().and_then(|run| run.last()) {
            writer_at = *end;
        }

        // The brim holds the tower to the bed: loops out from the wall,
        // all of them on the first layer and one fewer each layer above
        // it, from no wider than the chamfer allows.
        let spacing = flow.spacing;
        let mut loops = ((brim_width + spacing / 2.0) / spacing) as usize;
        if !finish_slow {
            // The brim does not go on up a tower that has got shallower.
            let as_deep = (blocks - deep[0]).abs() < 1e-9;
            // A loop fewer for each layer of the tower laid above the
            // print's first, as the reference counts them with layers left
            // out (WipeTower2.cpp `finish_layer`,
            // `wipe_tower_printed_layer_distance` from `m_first_layer_idx`,
            // which is the plan's first layer: `plan_toolchange` sets it
            // while the plan has one layer). So with layers left out the
            // tower's first laid layer above the print's first counts as
            // a step, though it was laid with the whole brim, and the next
            // has two loops fewer. Before the pin the print's layers
            // between were counted too, laid or not.
            let climbed = (1..=layer).filter(|at| laid[*at]).count();
            loops = if settings.brim_chamfer && as_deep {
                loops
                    .min((settings.brim_chamfer_max / spacing) as usize)
                    .saturating_sub(climbed)
            } else {
                0
            };
        }
        // The loops go out from the wall with each gap's ends in it as
        // points of its own, as the reference offsets the wall it cut
        // the gaps into (WipeTower2.cpp `generate_support_rib_wall`
        // returns `insert_skip_polygon`). Where such a point lies on a
        // slanted stretch it stays a corner of the loops, all but in
        // line with its neighbours.
        let mut base = with_gap_ends(&wall, &gaps, GAP_HALF * line);
        // Begun, as the reference begins the outline it cuts the gaps into
        // and grows the loops from, at the wall's point nearest the corner
        // of its bounds on the far side from the first gap
        // (WipeTower2.cpp `remove_points_from_polygon`: `anchor_point`,
        // `closest_point_index`, `split_at_index`): where two points lie
        // nearer each other than the offsetter's shortest edge, which one
        // it keeps turns on where the outline begins.
        if let Some(left) = first_gap_left {
            let units = |p: &(f64, f64)| (scaled(p.0), scaled(p.1 - lift));
            let points: Vec<(i64, i64)> = wall.iter().map(units).collect();
            let low_x = points.iter().map(|p| p.0).min().unwrap_or(0);
            let high_x = points.iter().map(|p| p.0).max().unwrap_or(0);
            let low_y = points.iter().map(|p| p.1).min().unwrap_or(0);
            let anchor = (if left { high_x } else { low_x }, low_y);
            let away = |p: (i64, i64)| {
                let (dx, dy) = ((p.0 - anchor.0) as f64, (p.1 - anchor.1) as f64);
                dx * dx + dy * dy
            };
            let mut nearest: Option<((i64, i64), f64)> = None;
            for point in &points {
                if nearest.is_none_or(|(_, least)| away(*point) < least) {
                    nearest = Some((*point, away(*point)));
                }
            }
            if let Some(start) =
                nearest.and_then(|(start, _)| base.iter().position(|p| units(p) == start))
            {
                base.rotate_left(start);
            }
        }
        let mut ring = vec![region(&base)];
        for _ in 0..loops {
            // Grown as ClipperLib grows it for the reference (see
            // `clipper_one_offset`, which first drops points nearer the
            // last one kept than 0.005 of the offset: a wall point a unit
            // from the box's corner would otherwise grow into a notch).
            // `scale_(spacing)`, handed on as a single.
            let delta = f64::from((f64::from(spacing as f32) / 1e-6) as f32);
            let grown = ring
                .first()
                .and_then(|region| clipper_one_offset(&region.contour.points, delta, 3.0));
            ring = match grown {
                Some(points) => vec![ExPolygon {
                    contour: Polygon { points },
                    holes: Vec::new(),
                }],
                None => edge_clip::offset_keeping_points(&ring, scaled(spacing), Join::MITER)?,
            };
            ring.truncate(1);
            let Some(outer) = ring.first() else { break };
            // Points as ClipperLib leaves them, which the reference offsets
            // with: one in exact line with its neighbours goes, one the
            // least bit off the line stays (a gap's end on a slanted
            // stretch), and so does one of two a few nanometres apart
            // that Clipper2 makes of such a point.
            let points = clipper_one_points(&outer.contour.points);
            let outline: Vec<(f64, f64)> = points
                .iter()
                .map(|p| (unscaled(p.x), unscaled(p.y)))
                .collect();
            // A run-in crosses the brim too: open there, and laid as the
            // wall is (`finish_layer`, `interface_gaps_of_layer`,
            // `generate_path`).
            let across: Vec<f64> = (run_ins.iter())
                .filter_map(|(left, y)| {
                    let side = if *left { 0.0 } else { span };
                    crossing(&outline, *left, side, *y).map(|(along, _)| along)
                })
                .collect();
            if !across.is_empty() {
                let pieces = opened(&outline, &across, GAP_HALF * line);
                let runs = laid_round(&pieces, writer_at, lift);
                for (index, run) in runs.iter().enumerate() {
                    finish.push(ExtrusionPath {
                        part: match index {
                            0 => ExtrusionPath::TOWER_BRIM,
                            _ => ExtrusionPath::TOWER_BRIM_ON,
                        },
                        ..path(handed(run))
                    });
                }
                if let Some(end) = runs.last().and_then(|run| run.last()) {
                    writer_at = *end;
                }
                ring = vec![region(&outline)];
                continue;
            }
            // Begun at its point nearest the writer, which ends there
            // again (`finish_layer`, `closest_point_index`).
            let mut begun = outline.clone();
            if let Some(nearest) = (0..begun.len()).min_by(|a, b| {
                let away = |point: usize| {
                    let (x, y) = begun[point];
                    (x - writer_at.0).hypot(y - writer_at.1)
                };
                away(*a).total_cmp(&away(*b))
            }) {
                begun.rotate_left(nearest);
                writer_at = begun[0];
            }
            finish.push(ExtrusionPath {
                part: ExtrusionPath::TOWER_BRIM,
                ..path(closed(&begun))
            });
            ring = vec![region(&outline)];
        }
        // The loops inside the wall, a line apart, for the time they take
        // (WipeTower2.cpp `finish_layer`, `time_tower_loops`).
        let insides = match loops_here {
            Some(count) => time_loops(&region(&wall), count, line)?,
            None => Vec::new(),
        };
        for (index, inside) in insides.iter().enumerate() {
            let points: Vec<(f64, f64)> = (inside.points.iter())
                .map(|p| (unscaled(p.x), unscaled(p.y)))
                .collect();
            let round = points.iter().chain(points.first()).copied();
            let round: Vec<(f64, f64)> = round.collect();
            let mut sides: Vec<_> = round.windows(2).map(|pair| (pair[0], pair[1])).collect();
            if let Some(first) = nearest_side(&sides, writer_at, lift) {
                sides.rotate_left(first);
            }
            writer_at = sides.first().map_or(writer_at, |side| side.0);
            let laid = (sides.iter().map(|side| side.0)).chain([writer_at]);
            finish.push(ExtrusionPath {
                part: if index + 1 == insides.len() {
                    ExtrusionPath::TOWER_LAST
                } else {
                    ExtrusionPath::TOWER_LOOP
                },
                ..path(laid.map(|(x, y)| place(x, y)).collect())
            });
        }
        let made_before = made;
        made += changes[layer].len();
        let out = &mut tower.layers[layer];
        if laid[layer] {
            out.finish = finish;
            out.finish_after = finish_after;
            out.first_speed = if first {
                usize::MAX
            } else if skip {
                2usize.saturating_sub(made_before)
            } else {
                0
            };
            out.z = skip.then_some(tower_top);
        } else {
            // Planned like any other layer, and not laid.
            *out = TowerLayer::default();
        }
    }
    // The last filament is unloaded over the tower once the print is
    // done, on a layer of its own on top of it, where the printer is of
    // one nozzle, or rams and the filament is set to be rammed (Print.cpp
    // `_make_wipe_tower`, `need_final_purge`; WipeTower2.cpp
    // `tool_change(-1)`, `toolchange_Unload`). It is laid out in the
    // frame of the tower's last layer, which the reference does not turn
    // again for it, from the corner of the whole tower's depth.
    if let Some(filament) = changes[last].last().map(|change| change.filament) {
        let rammed = (settings.ramming.get(filament))
            .or(settings.ramming.first())
            .copied()
            .flatten();
        let needed = settings.single_nozzle || (settings.printer_ramming && rammed.is_some());
        if needed {
            let height = heights[last];
            let lift = shift_of(last).map_or_else(|| shape.lift(deep[last]), f64::from);
            let at = |x: f64, y: f64| place_turned(last, lift, x, y + lift);
            // With bands, on the last filament's own.
            let cursor = banded.as_ref().map_or(0.0, |b| f64::from(b.last_band()));
            let mut still = None;
            let ram = match (rammed, &settings.swapping) {
                (None, _) => None,
                (Some(_), Some(swapping)) => {
                    let wide = settings.beads(Some(filament), filament).ram;
                    let spacing = wide * settings.ram_step(Some(filament));
                    let pitch = spacing * settings.extra_spacing;
                    let flow = Flow::new(wide, height, settings.nozzle_diameter)?;
                    let site = unload::Site {
                        left: 1.5 * line,
                        right: span - 1.5 * line,
                        y: line / 2.0 + cursor + pitch / 2.0,
                        line,
                        flow,
                        pitch,
                        spacing,
                        lead: 0.0,
                        lead_flow: flow,
                        at: &at,
                    };
                    let put_away = |out: unload::Unloaded| Rammed {
                        lines: out.lines,
                        speed: 0.0,
                        moves: out.moves,
                        park: at(out.x, out.y + line),
                    };
                    still = Some(put_away(swapping.without_rams().unload(filament, &site)));
                    Some(put_away(swapping.unload(filament, &site)))
                }
                (Some(ram), None) => {
                    let wide = settings.beads(Some(filament), filament).ram;
                    let per_mm = |width: f64| height * (width - height * (1.0 - PI / 4.0));
                    let pitch = wide * settings.extra_spacing;
                    let (left, right) = (1.5 * line, span - 1.5 * line);
                    let rammed_flow = Flow::new(wide, height, settings.nozzle_diameter)?;
                    let mut left_over = ram.volume / per_mm(wide);
                    let (mut x, mut y, mut rightward) =
                        (left, line / 2.0 + cursor + pitch / 2.0, true);
                    let mut room = right - left;
                    let mut lines = Vec::new();
                    let mut points = vec![at(x, y)];
                    let ram_path = |points: Vec<Point2>| ExtrusionPath {
                        points,
                        role: Role::PrimeTower,
                        flow: rammed_flow,
                        in_turn: false,
                        part: 0,
                    };
                    while left_over > 1e-4 {
                        let stretch = left_over.min(room);
                        x += if rightward { stretch } else { -stretch };
                        points.push(at(x, y));
                        left_over -= stretch;
                        room -= stretch;
                        if room < 1e-3 {
                            lines.push(ram_path(std::mem::take(&mut points)));
                            y += pitch;
                            rightward = !rightward;
                            room = right - left;
                            points.push(at(x, y));
                        }
                    }
                    if points.len() >= 2 {
                        lines.push(ram_path(points));
                    }
                    y += (wide - line) / 2.0;
                    Some(Rammed {
                        lines,
                        speed: ram.flow / per_mm(wide),
                        moves: Vec::new(),
                        park: at(x, y + line),
                    })
                }
            };
            tower.layers[last].final_purge = Some(FinalPurge {
                start: at(line / 2.0, line / 2.0 + cursor),
                ram,
                still,
                height,
                layer: last,
            });
        }
    }
    // The ground it takes: its first layer, out to the edge of the lines.
    let half = line / 2.0;
    let middles = tower.layers[first_laid]
        .finish
        .iter()
        .flat_map(|path| &path.points)
        .map(|p| (unscaled(p.x), unscaled(p.y)))
        .fold(None, |ground: Option<[f64; 4]>, (x, y)| {
            Some(match ground {
                None => [x, y, x, y],
                Some([a, b, c, d]) => [a.min(x), b.min(y), c.max(x), d.max(y)],
            })
        });
    tower.footprint = middles.map(|[a, b, c, d]| [a - half, b - half, c + half, d + half]);
    let on_ground = (tower.layers[first_laid].finish.iter()).flat_map(|path| &path.points);
    tower.corners = middles.map(|_| edge_geom::convex_hull(on_ground.copied()));
    tower.envelope = middles.filter(|_| settings.wall_gap);
    // Beside its sides, as far out as a run-in can start.
    let mut on_it: Vec<usize> = (changes.iter().flatten())
        .flat_map(|change| [Some(change.filament), change.old])
        .flatten()
        .collect();
    on_it.sort_unstable();
    on_it.dedup();
    let reserve = settings.interfaces.reserve(&on_it, line);
    if reserve > 0.0 {
        tower.run_ins = [(-reserve, 0.0), (span, span + reserve)]
            .map(|(left, right)| {
                let corners = [(left, 0.0), (right, 0.0), (right, depth), (left, depth)];
                Polygon {
                    points: corners.map(|(x, y)| place_turned(0, 0.0, x, y)).to_vec(),
                }
            })
            .to_vec();
    }
    if settings.turned != 0.0 || matches!(settings.wall, Wall::Cone { .. }) {
        let points = (tower.layers[first_laid].finish.iter()).flat_map(|path| &path.points);
        let corners = edge_geom::convex_hull(points.copied());
        let ground = edge_clip::offset(
            &[ExPolygon {
                contour: corners.clone(),
                holes: Vec::new(),
            }],
            scaled(half),
            Join::MITER,
        )?;
        let ground = ground.into_iter().next().map(|region| region.contour);
        let (sin, cos) = settings.turned.to_radians().sin_cos();
        // The box round the tower as it stands unturned, and the box round
        // that one turned, which the nozzle goes round (GCode.cpp
        // `travel_to_tower_gap`).
        let own: Vec<(f64, f64)> = (corners.points.iter())
            .map(|p| (unscaled(p.x), unscaled(p.y)))
            .map(|(x, y)| (x * cos + y * sin, y * cos - x * sin))
            .collect();
        let [a, b, c, d] = bounds(own);
        let round =
            [(a, b), (c, b), (c, d), (a, d)].map(|(x, y)| (x * cos - y * sin, x * sin + y * cos));
        tower.envelope = tower.envelope.map(|_| bounds(round));
        let ground = ground.unwrap_or_else(|| corners.clone());
        let edges: Vec<(f64, f64)> = (ground.points.iter())
            .map(|p| (unscaled(p.x), unscaled(p.y)))
            .collect();
        tower.footprint = Some(bounds(edges));
        tower.outline = Some(Outline {
            degrees: settings.turned,
            ground,
            corners,
            middle: (a + c) / 2.0,
        });
    }
    Ok(tower)
}

#[cfg(test)]
mod tests {
    use edge_geom::unscaled;

    use super::*;

    fn on() -> TowerSettings {
        TowerSettings {
            enabled: true,
            x: 100.0,
            y: 50.0,
            width: 30.0,
            brim_width: 5.0,
            extra_spacing: 1.2,
            ..TowerSettings::default()
        }
    }

    /// So many tool changes a layer, none of them with a ram.
    fn counts(changes: &[usize]) -> Vec<Vec<Option<Ramming>>> {
        changes.iter().map(|count| vec![None; *count]).collect()
    }

    fn extent<'a>(paths: impl IntoIterator<Item = &'a ExtrusionPath>) -> [f64; 4] {
        paths
            .into_iter()
            .flat_map(|path| &path.points)
            .map(|p| (unscaled(p.x), unscaled(p.y)))
            .fold(
                [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
                |[a, b, c, d], (x, y)| [a.min(x), b.min(y), c.max(x), d.max(y)],
            )
    }

    /// Angles whose sine or cosine `f32`'s own calls round otherwise alone
    /// than together: what comes out is the nearest single in every build.
    #[test]
    fn a_sine_is_the_nearest_single_in_every_build() {
        let (mut sum, mut off) = (0u64, 0);
        for step in 0..100_000 {
            let angle = step as f32 * 6.8e-5 - 3.4;
            let (sin, cos) = single_sin_cos(angle);
            for (single, exact) in [(sin, f64::from(angle).sin()), (cos, f64::from(angle).cos())] {
                let error = (f64::from(single) - exact).abs();
                let step = f64::from(f32::from_bits(single.abs().to_bits() + 1) - single.abs());
                off += usize::from(error > 0.501 * step);
                sum += u64::from(single.to_bits() & 0xff);
            }
        }
        assert_eq!(off, 0);
        assert_eq!(sum, 25_566_833);
    }

    #[test]
    fn a_block_lays_down_the_prime_volume() {
        let settings = TowerSettings {
            wall_gap: false,
            ..on()
        };
        let tower = plan(&counts(&[0, 1, 0]), &[0.2; 3], &settings).unwrap();
        let change = &tower.layers[1].changes[0];
        // Its rows are one line, from one row to the next.
        let block = &change.lines;
        assert_eq!(block.len(), 1);
        assert_eq!(block[0].role, Role::PrimeTower);
        let volume: f64 = block.iter().map(ExtrusionPath::volume_mm3).sum();
        // At least what was asked for, and not much more than a row over.
        assert!((45.0..45.0 * 1.2).contains(&volume), "{volume} mm³");
        // 0.5 mm lines on a 0.4 mm nozzle, rows 1.2 line widths apart.
        assert_eq!(block[0].flow.width, 0.5);
        let mut rows: Vec<f64> = block[0].points.iter().map(|p| unscaled(p.y)).collect();
        rows.dedup();
        assert!(
            rows.windows(2)
                .all(|pair| (pair[1] - pair[0] - 0.6).abs() < 1e-6),
            "{rows:?}"
        );
        // The block is full: its last row is a row's step short of the
        // next block's first.
        let depth = settings.block_depth(settings.width, 0.2, false);
        assert!((rows.len() as f64 * 0.6 - depth).abs() < 1e-6);
        assert_eq!(block[0].points.len(), 2 * rows.len());
        // Each row is laid faster than the one before, and the step to
        // the next at the row's speed: a third of the 90 mm/s the tower
        // is laid at (the purge speed, under the infill's 100), three
        // eighths, eleven twenty-fourths, seven eighths, then 50 mm/min
        // more a row (WipeTower2.cpp `toolchange_Wipe`).
        let wipe = change.wipe.as_ref().unwrap();
        let speeds: Vec<f64> = (wipe.strokes.iter())
            .filter_map(|stroke| match stroke {
                TowerStroke::Lay(_, speed) => Some(*speed * 60.0),
                _ => None,
            })
            .collect();
        assert_eq!(speeds.len(), 2 * rows.len() - 1);
        let rows_at: Vec<f64> = speeds.iter().step_by(2).map(|feed| feed.round()).collect();
        assert_eq!(
            rows_at[..6],
            [1782.0, 2025.0, 2473.0, 4725.0, 4775.0, 4825.0]
        );
        assert!(
            speeds
                .chunks(2)
                .all(|row| row.len() == 1 || row[0] == row[1])
        );
        assert!(speeds.iter().all(|feed| *feed <= 5400.0 + 1e-3));
        // On the first layer it builds up to that layer's speed.
        let first = plan(&counts(&[1]), &[0.2], &settings).unwrap();
        let wipe = first.layers[0].changes[0].wipe.as_ref().unwrap();
        // The block starts in the corner of the space it cleans, half a
        // line in (WipeTower2.cpp `cleaning_box.ld`), goes where the
        // unload leaves it, a line further in and a line back from its
        // first row, and to that row (the first layer is turned end for
        // end, so in from the other corner).
        let (TowerStroke::Move(unload, None), TowerStroke::Move(row, None)) =
            (wipe.strokes[0], wipe.strokes[1])
        else {
            panic!("{:?}", &wipe.strokes[..2]);
        };
        let ahead = (unscaled(row.x) - unscaled(wipe.start.x)).abs();
        assert!((ahead - 0.5).abs() < 1e-6, "{ahead}");
        assert_eq!(unload.x, row.x);
        assert!((unscaled(unload.y - row.y).abs() - 0.5).abs() < 1e-6);
        let TowerStroke::Lay(_, speed) = wipe.strokes[2] else {
            panic!("{:?}", wipe.strokes[2]);
        };
        assert_eq!((speed * 60.0).round(), (0.33f32 * 1800.0).round() as f64);
    }

    #[test]
    fn each_change_starts_somewhere_else_in_its_block_when_staggered() {
        let plain = TowerSettings {
            wall_gap: false,
            ..on()
        };
        let staggered = TowerSettings {
            stagger: true,
            ..plain.clone()
        };
        let changes = counts(&[1, 2, 2]);
        let (a, b) = (
            plan(&changes, &[0.2; 3], &plain).unwrap(),
            plan(&changes, &[0.2; 3], &staggered).unwrap(),
        );
        let rows = |tower: &Tower, layer: usize, change: usize| -> Vec<i64> {
            let mut rows: Vec<i64> = tower.layers[layer].changes[change].lines[..]
                .iter()
                .flat_map(|line| &line.points)
                .map(|p| p.y)
                .collect();
            rows.sort();
            rows.dedup();
            rows
        };
        let first_row = |tower: &Tower, layer: usize, change: usize| {
            let wipe = tower.layers[layer].changes[change].wipe.as_ref().unwrap();
            wipe.strokes
                .iter()
                .find_map(|stroke| match stroke {
                    TowerStroke::Lay(to, _) => Some(to.y),
                    _ => None,
                })
                .unwrap()
        };
        // Not on the tower's first layer.
        assert_eq!(first_row(&a, 0, 0), first_row(&b, 0, 0));
        // Above it, so many rows in by the slot each change has in turn:
        // (7 a layer + 5 a change) of 17, no further than the block allows.
        let step = 0.5 * 1.2;
        let depth = plain.block_depth(plain.width, 0.2, false);
        for (layer, change) in [(1, 0), (1, 1), (2, 0), (2, 1)] {
            let slot = (layer * 7 + change * 5) % 17;
            let hop = (slot as f64 * step).min(depth - 4.0 * 0.5);
            // Layer 2 is turned end for end: in from the back.
            let moved = unscaled(first_row(&b, layer, change) - first_row(&a, layer, change)).abs();
            assert!(
                (moved - hop).abs() < 1e-6,
                "{layer} {change}: {moved} for {hop}"
            );
            // What it skipped is filled after: the same rows are laid.
            assert_eq!(rows(&a, layer, change), rows(&b, layer, change));
            // The way back to it after the last row names no speed
            // (WipeTower2.cpp `toolchange_Wipe`, "Wrap-around").
            let strokes = &(b.layers[layer].changes[change].wipe.as_ref())
                .unwrap()
                .strokes;
            let laid = |stroke: &TowerStroke| matches!(stroke, TowerStroke::Lay(..));
            let back: Vec<&TowerStroke> = (strokes.iter())
                .skip_while(|stroke| !laid(stroke))
                .filter(|stroke| matches!(stroke, TowerStroke::Move(..)))
                .collect();
            let [TowerStroke::Move(to, None)] = back[..] else {
                panic!("{layer} {change}: {back:?}");
            };
            assert_eq!(to.y, first_row(&a, layer, change));
        }
        // The nozzle comes in level with where it starts.
        assert_eq!(a.footprint, b.footprint);
    }

    #[test]
    fn a_nozzle_coming_in_irons_the_tower_flat() {
        let settings = on();
        let tower = plan(&counts(&[0, 1]), &[0.2; 2], &settings).unwrap();
        let change = &tower.layers[1].changes[0];
        let wipe = change.wipe.as_ref().unwrap();
        let x = |point: &Point2| unscaled(point.x);
        // From the block's corner, by where the unload leaves the nozzle,
        // to its first row, and from there:
        let TowerStroke::Move(row, None) = wipe.strokes[1] else {
            panic!("{:?}", wipe.strokes[1]);
        };
        let start = x(&row);
        // 3 mm laid towards the far side, the filament pulled back, back
        // 4.5 mm at 600 mm/min and on 1.5 mm at 240, a square spiral of
        // two turns a line apart round where it is at 600 mm/min, then on
        // to 3 mm past it, the filament pushed on and the row laid.
        let moves: Vec<(String, f64, f64)> = (wipe.strokes.iter().skip(2))
            .map(|stroke| match stroke {
                TowerStroke::Lay(to, speed) => ("lay".into(), x(to) - start, *speed * 60.0),
                TowerStroke::Move(to, speed) => {
                    ("move".into(), x(to) - start, speed.unwrap_or(0.0) * 60.0)
                }
                TowerStroke::Retract => ("retract".into(), 0.0, 0.0),
                TowerStroke::Unretract => ("unretract".into(), 0.0, 0.0),
                other => (format!("{other:?}"), 0.0, 0.0),
            })
            .take(15)
            .collect();
        let kinds: Vec<&str> = moves.iter().map(|(kind, ..)| kind.as_str()).collect();
        assert_eq!(
            kinds,
            [
                "lay",
                "retract",
                "move",
                "move",
                "move",
                "move",
                "move",
                "move",
                "move",
                "move",
                "move",
                "move",
                "move",
                "unretract",
                "lay"
            ]
        );
        let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
        assert!(near(moves[0].1, 3.0) && near(moves[0].2.round(), 1782.0));
        assert!(near(moves[2].1, -1.5) && near(moves[2].2, 600.0));
        assert!(near(moves[3].1, 0.0) && near(moves[3].2, 240.0));
        assert!(near(moves[4].1, 0.5) && near(moves[11].1, -1.0));
        assert!(moves[4..12].iter().all(|(_, _, feed)| near(*feed, 600.0)));
        assert!(near(moves[12].1, 3.0) && near(moves[12].2.round(), 1782.0));
        // What it irons is no part of what it lays, which is one line
        // for the first 3 mm and one for the rows.
        assert_eq!(change.lines.len(), 2);
        assert!(near(change.lines[0].length_mm(), 3.0));
        // Without the gap in the wall there is no ironing.
        let shut = TowerSettings {
            wall_gap: false,
            ..on()
        };
        let tower = plan(&counts(&[0, 1]), &[0.2; 2], &shut).unwrap();
        let strokes = &tower.layers[1].changes[0].wipe.as_ref().unwrap().strokes;
        assert!(matches!(strokes[0], TowerStroke::Move(_, None)));
        assert!(matches!(strokes[1], TowerStroke::Move(_, None)));
        assert!(
            strokes[2..]
                .iter()
                .all(|stroke| matches!(stroke, TowerStroke::Lay(..)))
        );
    }

    #[test]
    fn a_gap_s_ends_are_points_of_the_outline_the_brim_grows_from() {
        // A box with one corner cut off: 10 + 10 + 6 mm, then the cut.
        let outline = [
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 10.0),
            (4.0, 10.0),
            (0.0, 6.0),
        ];
        let with = with_gap_ends(&outline, &[28.0], 1.0);
        assert_eq!(with.len(), 7);
        for end in &with[4..6] {
            assert!((end.0 - end.1 + 6.0).abs() < 1e-9, "{end:?} on the cut");
        }
        // Grown, a point on the slanted cut stays one, a point in line
        // along an axis does not (ClipperLib's way).
        let points: Vec<Point2> = [
            (0.0, 0.0),
            (5.0, 0.0),
            (10.0, 0.0),
            (10.0, 10.0),
            (4.0, 10.0),
            (2.0, 8.0),
            (0.0, 6.0),
        ]
        .iter()
        .map(|(x, y)| Point2::from_mm(*x, *y))
        .collect();
        let kept = clipper_one_points(&points);
        assert_eq!(kept.len(), 6);
        assert!(!kept.contains(&Point2::from_mm(5.0, 0.0)));
        assert!(kept.contains(&Point2::from_mm(2.0, 8.0)));
    }

    #[test]
    fn a_corner_on_a_rib_s_end_stays_a_point_of_the_wall() {
        // A rib's end running through the box's corner (10, 10), and a
        // box side along an axis through another corner (0, 10).
        let outline = [
            (0.0, 0.0),
            (10.0, 0.0),
            (12.0, 8.0),
            (8.0, 12.0),
            (-2.0, 10.0),
        ];
        let corners = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
        let with = with_corners(&outline, &corners);
        assert_eq!(with.len(), 6);
        assert_eq!(with[3], (10.0, 10.0));
    }

    #[test]
    fn the_tower_s_own_lines_are_given_in_the_reference_s_order() {
        let settings = TowerSettings {
            brim_chamfer: false,
            ..on()
        };
        let tower = plan(&counts(&[0, 1, 0, 2, 0, 0]), &[0.2; 6], &settings).unwrap();
        // A layer with no change: the frame from a corner of its top side,
        // then the writer's way along it to its lower left, then the fill
        // two lines in from there, then the wall in one piece.
        let finish = &tower.layers[2].finish;
        let parts: Vec<u32> = finish.iter().map(|path| path.part).collect();
        assert_eq!(
            parts[..3],
            [
                ExtrusionPath::TOWER_FILL,
                ExtrusionPath::TOWER_WAY,
                ExtrusionPath::TOWER_FILL
            ]
        );
        let frame = &finish[0].points;
        assert_eq!(frame.len(), 5);
        let way = &finish[1].points;
        assert_eq!(way[0], frame[0]);
        let lower_left = way[way.len() - 1];
        assert!(frame.contains(&lower_left));
        let fill = finish[2].points[0];
        assert_eq!(fill.y, lower_left.y);
        assert!((unscaled((fill.x - lower_left.x).abs()) - 1.0).abs() < 1e-3);
        assert_eq!(parts.last(), Some(&ExtrusionPath::TOWER_WALL));
    }

    #[test]
    fn the_tower_is_turned_end_for_end_on_alternate_layers() {
        let settings = TowerSettings {
            brim_width: 0.0,
            wall_gap: false,
            ..on()
        };
        let tower = plan(&counts(&[1, 1, 1]), &[0.2; 3], &settings).unwrap();
        let start = |layer: usize| {
            let at = tower.layers[layer].changes[0].wipe.as_ref().unwrap().start;
            (unscaled(at.x), unscaled(at.y))
        };
        // The wall stands in the same place on every layer.
        let walls: Vec<[f64; 4]> = (0..3).map(|layer| wall_extent(&tower, layer)).collect();
        assert!(walls.windows(2).all(|pair| pair[0] == pair[1]), "{walls:?}");
        let [min_x, min_y, max_x, max_y] = walls[0];
        let middle = ((min_x + max_x) / 2.0, (min_y + max_y) / 2.0);
        // The first layer is turned (the reference adds 180° before each
        // layer, from 0), the second is not, the third is again: the
        // block starts in the corner across the tower from the last one.
        let (a, b, c) = (start(0), start(1), start(2));
        assert!(b.0 < middle.0 && b.1 < middle.1, "{b:?}");
        for turned in [a, c] {
            assert!(
                (turned.0 + b.0 - 2.0 * middle.0).abs() < 2e-3,
                "{turned:?} {b:?}"
            );
            assert!(
                (turned.1 + b.1 - 2.0 * middle.1).abs() < 2e-3,
                "{turned:?} {b:?}"
            );
        }
        // Written to the micrometre in the tower's own frame, as there.
        for layer in &tower.layers {
            for path in layer
                .finish
                .iter()
                .chain(layer.changes.iter().flat_map(|b| &b.lines))
            {
                assert!(
                    path.points
                        .iter()
                        .all(|p| p.x % 1000 == 0 && p.y % 1000 == 0)
                );
            }
        }
    }

    /// The wall on a layer of a tower with no brim above the bed: the
    /// last thing laid.
    fn wall_of(tower: &Tower, layer: usize) -> &ExtrusionPath {
        tower.layers[layer].finish.last().unwrap()
    }

    /// The box round the wall on a layer, all its pieces.
    fn wall_extent(tower: &Tower, layer: usize) -> [f64; 4] {
        extent(
            (tower.layers[layer].finish.iter())
                .filter(|path| path.part == ExtrusionPath::TOWER_WALL),
        )
    }

    #[test]
    fn the_tower_stands_on_every_layer_up_to_the_last_change() {
        let settings = TowerSettings {
            brim_chamfer: false,
            wall_gap: false,
            ..on()
        };
        // Changes on layers 1 and 3 of six; two on layer 3.
        let tower = plan(&counts(&[0, 1, 0, 2, 0, 0]), &[0.2; 6], &settings).unwrap();
        for layer in 0..=3 {
            assert!(
                !tower.layers[layer].finish.is_empty(),
                "no tower on {layer}"
            );
        }
        assert!(tower.layers[4].finish.is_empty() && tower.layers[5].finish.is_empty());
        assert_eq!(
            tower
                .layers
                .iter()
                .map(|l| l.changes.len())
                .collect::<Vec<_>>(),
            [0, 1, 0, 2, 0, 0]
        );
        // The wall is the same on every layer: as deep as the busiest
        // needs, its line's middle from the place set.
        let wall = |layer: usize| wall_extent(&tower, layer);
        assert_eq!(wall(1), wall(3));
        let [min_x, min_y, max_x, max_y] = wall(3);
        assert!((min_x - 100.0).abs() < 1e-6 && (min_y - 50.0).abs() < 1e-6);
        assert!((max_x - 130.0).abs() < 1e-6);
        let two_blocks = 2.0 * settings.block_depth(settings.width, 0.2, false) + 0.5;
        // To the micrometre the tower's points are written to.
        assert!(
            (max_y - min_y - two_blocks).abs() < 2e-3,
            "{} for {two_blocks}",
            max_y - min_y
        );
        // Everything a change lays down is inside the wall.
        for layer in &tower.layers {
            for block in &layer.changes {
                let [a, b, c, d] = extent(&block.lines);
                assert!(a > min_x && b > min_y && c < max_x && d < max_y);
            }
        }
        // Where a layer uses no depth, a frame goes round it and lines
        // cross it no further apart than the layer above can bridge.
        // The writer's way between them is not a line of the tower's.
        let finish: Vec<&ExtrusionPath> = (tower.layers[2].finish.iter())
            .filter(|path| path.part != ExtrusionPath::TOWER_WAY)
            .collect();
        assert_eq!(finish[0].points.len(), 5);
        let columns: Vec<f64> = finish[1..finish.len() - 1]
            .iter()
            .map(|line| {
                assert_eq!(line.points.len(), 2);
                assert_eq!(line.points[0].x, line.points[1].x);
                unscaled(line.points[0].x)
            })
            .collect();
        // Right to left: layer 2 is turned end for end.
        assert!(
            columns
                .windows(2)
                .all(|pair| pair[1] < pair[0] && pair[0] - pair[1] <= 10.0),
            "{columns:?}"
        );
        assert_eq!(columns.len(), 4);
        // Each starts at the end the last stopped at, so the nozzle
        // only moves across between them.
        for pair in finish[1..finish.len() - 1].windows(2) {
            assert_eq!(pair[0].points[1].y, pair[1].points[0].y);
        }
    }

    #[test]
    fn the_first_layer_is_solid_and_has_a_brim() {
        let settings = on();
        let tower = plan(&counts(&[0, 1]), &[0.25, 0.2], &settings).unwrap();
        let first: Vec<&ExtrusionPath> = (tower.layers[0].finish.iter())
            .filter(|path| path.part != ExtrusionPath::TOWER_WAY)
            .collect();
        // A frame, solid fill, the wall, and brim loops out to 5 mm.
        let spacing = settings.flow(0.25).unwrap().spacing;
        let loops = ((5.0 + spacing / 2.0) / spacing).floor() as usize;
        assert_eq!(first.len(), 3 + loops);
        let fill = &first[1];
        let rows: Vec<f64> = fill.points[1..fill.points.len() - 1]
            .iter()
            .step_by(2)
            .map(|p| unscaled(p.y))
            .collect();
        assert!(rows.len() > 10);
        // Back to front: the first layer is turned end for end.
        assert!(
            rows.windows(2)
                .all(|pair| (0.5..0.56).contains(&(pair[0] - pair[1]))),
            "{rows:?}"
        );
        let [min_x, min_y, max_x, max_y] = extent(first);
        let reach = 100.0 - min_x;
        assert!(
            (reach - loops as f64 * spacing).abs() < 1e-3,
            "brim reaches {reach}"
        );
        assert!(reach > 4.5 && reach <= 5.0 + spacing / 2.0);
        // The ground it takes is known, for the skirt and the bed's
        // edge: out to the edge of the outermost line.
        // To those lines' middles, as the reference tells the skirt.
        let corners = tower.corners.unwrap().points;
        let middles: Vec<(f64, f64)> = (corners.iter())
            .map(|p| (unscaled(p.x), unscaled(p.y)))
            .collect();
        let corners = bounds(middles);
        for (corner, side) in corners.iter().zip([min_x, min_y, max_x, max_y]) {
            assert!((corner - side).abs() < 1e-3, "{corners:?}");
        }
        let [a, b, c, d] = tower.footprint.unwrap();
        for (ground, line) in [
            (a, min_x - 0.25),
            (b, min_y - 0.25),
            (c, max_x + 0.25),
            (d, max_y + 0.25),
        ] {
            assert!((ground - line).abs() < 1e-6);
        }
    }

    #[test]
    fn an_automatic_brim_goes_by_the_tower_s_height() {
        let width = |brim_width: f64, layers: usize| {
            let settings = TowerSettings { brim_width, ..on() };
            let mut changes = vec![0; layers];
            changes[layers - 1] = 1;
            let tower = plan(&counts(&changes), &vec![0.2; layers], &settings).unwrap();
            let [left, _, right, _] = extent(&tower.layers[0].finish);
            right - left
        };
        // 20 mm, 100 mm and 120 mm tall: 1.6 mm of brim, and at most 8.
        assert_eq!(width(-1.0, 100), width(1.6, 100));
        assert_eq!(width(-1.0, 500), width(8.0, 500));
        assert_eq!(width(-1.0, 600), width(8.0, 600));
        assert!(width(-1.0, 100) > width(0.0, 100) + 2.0);
    }

    #[test]
    fn the_brim_steps_in_a_loop_a_layer_above_the_first() {
        let settings = on();
        let heights = [0.2; 12];
        let mut changes = [0; 12];
        changes[11] = 1;
        let loops = |settings: &TowerSettings, layer: usize| {
            // Every closed line but the frame and the wall.
            let tower = plan(&counts(&changes), &heights, settings).unwrap();
            let closed = tower.layers[layer]
                .finish
                .iter()
                .filter(|path| path.points.first() == path.points.last())
                .count();
            closed - 2
        };
        let spacing = settings.flow(0.2).unwrap().spacing;
        // From no wider than the 4 mm the chamfer allows.
        let widest = (4.0 / spacing) as usize;
        assert_eq!(widest, 8);
        for layer in 1..=9 {
            assert_eq!(
                loops(&settings, layer),
                widest.saturating_sub(layer),
                "layer {layer}"
            );
        }
        // Each loop is a line's spacing outside the last.
        let tower = plan(&counts(&changes), &heights, &settings).unwrap();
        let finish = &tower.layers[3].finish;
        let outer = extent([&finish[finish.len() - 1]]);
        let inner = extent([&finish[finish.len() - 2]]);
        assert!((inner[0] - outer[0] - spacing).abs() < 1e-3);
        // Without the chamfer the brim is on the bed and nowhere else.
        let flat = TowerSettings {
            brim_chamfer: false,
            ..on()
        };
        assert_eq!(loops(&flat, 1), 0);
    }

    fn ribbed() -> TowerSettings {
        TowerSettings {
            wall: Wall::Ribs {
                width: 8.0,
                extra: 8.0,
                rounded: true,
            },
            brim_width: 0.0,
            ..on()
        }
    }

    #[test]
    fn ribs_run_past_the_corners_and_shorten_on_the_way_up() {
        let settings = ribbed();
        let tower = plan(&counts(&[1, 5, 5, 5, 5]), &[0.2; 5], &settings).unwrap();
        // The rows give the tower's own box: a line inside each wall.
        let [left, front, right, _] = extent(&tower.layers[1].changes[0].lines);
        let (box_left, box_right) = (left - 0.5, right + 0.5);
        // The first layer's wall has its corner on the place set.
        let [min_x, min_y, max_x, _] = wall_extent(&tower, 0);
        assert!((min_x - 100.0).abs() < 1e-3 && (min_y - 50.0).abs() < 1e-3);
        // Each rib reaches past the box by a share of its 4 mm and of
        // half its width, both along the diagonal.
        let past = box_left - min_x;
        assert!((3.0..6.0).contains(&past), "{past}");
        assert!((max_x - box_right - past).abs() < 0.05);
        assert!(front - 0.5 - min_y > 3.0);
        // Higher up it reaches less, and the wall never comes inside
        // the box.
        let mut last = past;
        for layer in 1..5 {
            let [min_x, ..] = wall_extent(&tower, layer);
            let past = box_left - min_x;
            assert!(past < last && past >= 0.0, "layer {layer}: {past}");
            last = past;
        }
        // The same ribs unrounded reach further: their corners are whole.
        let sharp = TowerSettings {
            wall: Wall::Ribs {
                width: 8.0,
                extra: 8.0,
                rounded: false,
            },
            wall_gap: false,
            ..ribbed()
        };
        let tower = plan(&counts(&[1, 5, 5, 5, 5]), &[0.2; 5], &sharp).unwrap();
        let wall = wall_of(&tower, 0);
        let [left, ..] = extent(&tower.layers[1].changes[0].lines);
        let [min_x, ..] = extent([wall]);
        assert!(left - 0.5 - min_x > past);
        // A box with two bars across it: each bar's end is two corners,
        // and it leaves the box at two more.
        assert_eq!(wall.points.len(), 16 + 1);
    }

    #[test]
    fn the_wall_is_left_open_where_each_nozzle_comes_in() {
        let settings = TowerSettings {
            brim_chamfer: false,
            ..on()
        };
        let whole = TowerSettings {
            wall_gap: false,
            ..settings.clone()
        };
        let changes = counts(&[1, 2, 2]);
        let heights = [0.2; 3];
        let open = plan(&changes, &heights, &settings).unwrap();
        let shut = plan(&changes, &heights, &whole).unwrap();
        // Shut, the wall is one closed line and nothing says how to come in.
        let wall = wall_of(&shut, 1);
        assert_eq!(wall.points.first(), wall.points.last());
        assert!(
            shut.layers[1]
                .changes
                .iter()
                .all(|block| block.enter.is_empty())
        );
        // Open, it is short by 2.5 mm for each of the layer's two changes:
        // two and a half lines either side of where the nozzle comes in.
        // (The layer's changes take all its depth, so nothing but wall
        // is laid here.)
        let pieces: Vec<&ExtrusionPath> = open.layers[1]
            .finish
            .iter()
            .filter(|path| path.points.first() != path.points.last())
            .collect();
        let laid: f64 = pieces.iter().map(|piece| piece.length_mm()).sum();
        assert!((wall.length_mm() - laid - 2.0 * 2.5).abs() < 1e-3, "{laid}");
        // Each way in is to a point a line and a half in from the wall,
        // level with the block's first row and a quarter of a line below
        // it (WipeTower2.cpp `gap_entry`).
        let depth = settings.block_depth(settings.width, 0.2, false);
        for (index, block) in open.layers[1].changes.iter().enumerate() {
            let [into] = block.enter[..] else {
                panic!("one point on the way in")
            };
            assert!((unscaled(into.x) - 100.75).abs() < 1e-6);
            let level = 50.0 + index as f64 * depth + 0.25;
            assert!((unscaled(into.y) - level).abs() < 1e-3);
            let first = block.lines[0].points[0];
            assert!((unscaled(first.y) - level - 0.1).abs() < 1e-3);
            // No piece of wall lies across it.
            for piece in &pieces {
                for pair in piece.points.windows(2) {
                    let on_left = unscaled(pair[0].x) < 100.001 && unscaled(pair[1].x) < 100.001;
                    let (low, high) = (pair[0].y.min(pair[1].y), pair[0].y.max(pair[1].y));
                    assert!(!(on_left && low < into.y && into.y < high));
                }
            }
        }
    }

    /// A tower with a change between two materials on each of six layers,
    /// purged with every interface option.
    fn interfaces(more: impl Fn(&mut TowerSettings)) -> (TowerSettings, Tower) {
        interfaces_on(&[0, 1, 2, 3, 4, 5], more)
    }

    /// The same with a change on some of the layers only.
    fn interfaces_on(
        layers: &[usize],
        more: impl Fn(&mut TowerSettings),
    ) -> (TowerSettings, Tower) {
        let material = |name: &str, temperature, distance| Material {
            name: name.to_owned(),
            support: false,
            temperature: Some(temperature),
            distance,
            prime: 1.0,
        };
        let mut settings = TowerSettings {
            wall: Wall::Box,
            stagger: true,
            interfaces: Interfaces {
                heat: true,
                run_in: true,
                extra_prime: true,
                materials: vec![material("PLA", 245.0, 10.0), material("PETG", 260.0, 6.0)],
                ..Interfaces::default()
            },
            ..on()
        };
        more(&mut settings);
        let changes: Vec<Vec<Change>> = (0..6)
            .map(|layer| {
                let change = Change {
                    ram: None,
                    volume: settings.prime_volume,
                    filament: (layer + 1) % 2,
                    old: Some(layer % 2),
                };
                vec![change; usize::from(layers.contains(&layer))]
            })
            .collect();
        let tower = plan_changes(&changes, &[0.2; 6], &settings).unwrap();
        (settings, tower)
    }

    #[test]
    fn a_purge_onto_another_material_runs_in_hot_from_outside() {
        let (settings, tower) = interfaces(|_| {});
        let line = WIDTH_TO_NOZZLE * settings.nozzle_diameter;
        // Never on the first layer.
        let first = tower.layers[0].changes[0].wipe.as_ref().unwrap();
        assert!(!first.strokes.iter().any(|stroke| {
            matches!(
                stroke,
                TowerStroke::Heat(_) | TowerStroke::RunIn(..) | TowerStroke::Prime(..)
            )
        }));
        for layer in 1..6 {
            let wipe = tower.layers[layer].changes[0].wipe.as_ref().unwrap();
            let own = &settings.interfaces.materials[(layer + 1) % 2];
            let heat = own.temperature.unwrap();
            // Down to the first row, hot, out, pushed on, and in again.
            let begins = (wipe.strokes.iter())
                .position(|stroke| *stroke == TowerStroke::Heat(heat))
                .unwrap();
            let [
                TowerStroke::Travel(inside),
                TowerStroke::Travel(outside),
                TowerStroke::Prime(length, _),
                TowerStroke::RunIn(back, ..),
                TowerStroke::RunIn(start, ..),
            ] = wipe.strokes[begins + 1..begins + 6]
            else {
                panic!("{:?}", wipe.strokes);
            };
            assert_eq!(length, own.prime + EXTRA_PRIME);
            assert!(inside == back && inside.y == outside.y);
            let out = (unscaled(outside.x) - unscaled(inside.x)).abs();
            assert!((out - own.distance - line).abs() < 2e-3, "{out}");
            // From outside the wall to where the nozzle was.
            let x = unscaled(outside.x);
            assert!(!(settings.x..settings.x + settings.width).contains(&x));
            assert!(wipe.strokes[..begins].contains(&TowerStroke::Move(start, None)));
            assert_eq!(wipe.strokes.last(), Some(&TowerStroke::Usual(heat, false)));
            // Nothing is in its way: neither the wall nor the brim of its
            // own layer and the three under it.
            let (low, high) = (inside.x.min(outside.x), inside.x.max(outside.x));
            for below in layer.saturating_sub(3)..=layer {
                let crossed = (tower.layers[below].finish.iter())
                    .filter(|path| {
                        [
                            ExtrusionPath::TOWER_WALL,
                            ExtrusionPath::TOWER_BRIM,
                            ExtrusionPath::TOWER_BRIM_ON,
                        ]
                        .contains(&path.part)
                    })
                    .flat_map(|path| path.points.windows(2))
                    .any(|pair| {
                        let (a, b) = (pair[0], pair[1]);
                        a.x == b.x
                            && (low..=high).contains(&a.x)
                            && (a.y.min(b.y)..=a.y.max(b.y)).contains(&inside.y)
                    });
                assert!(!crossed, "layer {layer} over {below}");
            }
        }
        // Room for it on both sides.
        assert_eq!(tower.run_ins.len(), 2);
        let reach = tower.run_ins.iter().flat_map(|side| &side.points);
        let widest = reach.map(|p| unscaled(p.x)).fold(0.0, f64::max);
        assert!((widest - settings.x - settings.width - 10.0 - line / 2.0).abs() < 2e-3);
    }

    #[test]
    fn the_wall_and_brim_are_open_for_a_run_in_three_layers_down() {
        let open = |only: &[usize], part: u32| -> Vec<bool> {
            let (_, tower) = interfaces_on(only, |settings| {
                (settings.brim_chamfer, settings.brim_chamfer_max) = (true, 5.0);
            });
            (tower.layers.iter())
                .map(|layer| {
                    (layer.finish.iter().find(|path| path.part == part))
                        .is_some_and(|line| line.points.first() != line.points.last())
                })
                .collect()
        };
        let expected = [false, false, true, true, true, true];
        assert_eq!(open(&[5], ExtrusionPath::TOWER_WALL), expected);
        assert_eq!(open(&[5], ExtrusionPath::TOWER_BRIM), expected);
        let expected = [true, true, true, false, false, false];
        assert_eq!(open(&[2], ExtrusionPath::TOWER_BRIM)[..3], expected[..3]);
    }

    #[test]
    fn a_loop_cut_open_is_laid_round_from_the_side_nearest_the_nozzle() {
        // A 10 mm square open for 2 mm in the middle of its right side.
        let square = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
        let pieces = opened(&square, &[15.0], 1.0);
        assert_eq!(pieces.len(), 1);
        // Begun at the far corner, in the middle of the piece: on to the
        // gap, and from its other side back to that corner.
        let runs = laid_round(&pieces, (-1.0, 0.0), 0.0);
        assert_eq!(
            runs,
            [
                vec![(0.0, 0.0), (10.0, 0.0), (10.0, 4.0)],
                vec![(10.0, 6.0), (10.0, 10.0), (0.0, 10.0), (0.0, 0.0)],
            ]
        );
        // The pieces of a loop of the brim are known as one loop's.
        let (_, tower) = interfaces_on(&[2], |settings| {
            (settings.brim_chamfer, settings.brim_chamfer_max) = (true, 5.0);
        });
        let brim: Vec<&ExtrusionPath> = (tower.layers[1].finish.iter())
            .filter(|path| {
                [ExtrusionPath::TOWER_BRIM, ExtrusionPath::TOWER_BRIM_ON].contains(&path.part)
            })
            .collect();
        let loops: Vec<&[&ExtrusionPath]> = brim
            .chunk_by(|_, next| next.part == ExtrusionPath::TOWER_BRIM_ON)
            .collect();
        assert!(!loops.is_empty());
        for pieces in loops {
            assert!(pieces.len() > 1, "{pieces:?}");
            let last = pieces[pieces.len() - 1].points.last();
            assert_eq!(pieces[0].points.first(), last);
        }
    }

    #[test]
    fn a_run_in_keeps_to_the_bed_and_interfaces_are_not_staggered() {
        // The tower's right side 4 mm from the bed's edge.
        let (settings, tower) =
            interfaces(|settings| settings.interfaces.bed = Some([0.0, 0.0, 134.0, 200.0]));
        for layer in &tower.layers {
            for stroke in &layer.changes[0].wipe.as_ref().unwrap().strokes {
                if let TowerStroke::Travel(to) = stroke {
                    assert!(unscaled(to.x) <= 134.0 + 1e-6);
                }
            }
        }
        // Every block's rows start at its first, where plain ones move on.
        let starts = |tower: &Tower| -> Vec<bool> {
            (tower.layers[1..].iter())
                .map(|layer| {
                    let block = &layer.changes[0];
                    let wipe = block.wipe.as_ref().unwrap();
                    let lines = &block.lines;
                    let first = lines.iter().flat_map(|line| &line.points).map(|p| p.y);
                    let (low, high) =
                        first.fold((i64::MAX, i64::MIN), |(a, b), y| (a.min(y), b.max(y)));
                    let start = (wipe.strokes.iter())
                        .find_map(|stroke| match stroke {
                            TowerStroke::Lay(to, _) => Some(to.y),
                            _ => None,
                        })
                        .unwrap();
                    start == low || start == high
                })
                .collect()
        };
        let (_, plain) = interfaces(|settings| settings.interfaces = Interfaces::default());
        assert!(plain.run_ins.is_empty() && starts(&plain).contains(&false));
        let (_, hot) = interfaces(|settings| settings.interfaces.run_in = false);
        assert!(hot.run_ins.is_empty() && starts(&hot).iter().all(|at_first| *at_first));
        assert!(settings.stagger);
    }

    #[test]
    fn an_outline_is_opened_either_side_of_each_gap() {
        let square = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
        let length = |piece: &[(f64, f64)]| {
            piece
                .windows(2)
                .map(|pair| (pair[1].0 - pair[0].0).hypot(pair[1].1 - pair[0].1))
                .sum::<f64>()
        };
        // Going across from the left side at half height, the outline is
        // met on its last side, 35 mm round.
        let (along, place) = crossing(&square, true, 0.0, 5.0).unwrap();
        assert!((along - 35.0).abs() < 1e-9 && place == (0.0, 5.0));
        let (along, place) = crossing(&square, false, 10.0, 2.0).unwrap();
        assert!((along - 12.0).abs() < 1e-9 && place == (10.0, 2.0));
        // One gap leaves one line, from its far end round to its near.
        let pieces = opened(&square, &[35.0], 1.0);
        assert_eq!(pieces.len(), 1);
        assert_eq!(
            (pieces[0][0], *pieces[0].last().unwrap()),
            ((0.0, 4.0), (0.0, 6.0))
        );
        assert!((length(&pieces[0]) - 38.0).abs() < 1e-9);
        assert_eq!(pieces[0].len(), 6);
        // Two leave two; a gap across the outline's first point is whole.
        let pieces = opened(&square, &[0.5, 20.0], 1.0);
        assert_eq!(pieces.len(), 2);
        assert!((pieces.iter().map(|p| length(p)).sum::<f64>() - 36.0).abs() < 1e-9);
        assert!(pieces.iter().flatten().all(|p| *p != (0.0, 0.0)));
        // Gaps that run into each other leave one line.
        let pieces = opened(&square, &[5.0, 6.0], 1.0);
        assert_eq!(pieces.len(), 1);
        assert!((length(&pieces[0]) - 37.0).abs() < 1e-9);
        // With no gap the outline is closed.
        let pieces = opened(&square, &[], 1.0);
        assert_eq!(pieces[0].len(), 5);
    }

    #[test]
    fn a_rammed_filament_is_pushed_out_before_the_new_nozzle_primes() {
        let settings = TowerSettings {
            wall_gap: false,
            brim_chamfer: false,
            ..on()
        };
        let ram = Ramming {
            volume: 0.5,
            flow: 20.0,
        };
        let plain = plan(&counts(&[0, 1]), &[0.2; 2], &settings).unwrap();
        let rammed = plan(&[vec![], vec![Some(ram)]], &[0.2; 2], &settings).unwrap();
        assert!(plain.layers[1].changes[0].ram.is_none());
        let block = &rammed.layers[1].changes[0];
        let laid = block.ram.as_ref().unwrap();
        // One line twice as wide as the tower's, as long as holds the
        // half cubic millimetre, at the speed that makes 20 mm³ a second.
        assert_eq!(laid.lines.len(), 1);
        let line = &laid.lines[0];
        assert_eq!(line.flow.width, 1.0);
        assert!((line.volume_mm3() - 0.5).abs() < 1e-3);
        assert!((line.length_mm() - 2.612).abs() < 1e-3);
        assert!((laid.speed - 104.48).abs() < 0.01, "{}", laid.speed);
        // It starts a line and a half in from the wall and its row is
        // 1.2 mm deep; the tool then waits three quarters of a line on.
        let (from, to) = (line.points[0], line.points[1]);
        assert!(
            (unscaled(from.x) - 100.75).abs() < 1e-6 && (unscaled(from.y) - 50.85).abs() < 1e-6
        );
        assert_eq!((laid.park.x, unscaled(laid.park.y)), (to.x, 51.6));
        // It may cool to and fro from where its ram ended to the far end of
        // the row, and with no ram along the row one would start.
        assert_eq!(block.cool.unwrap(), [to, Point2::from_mm(129.25, 50.85)]);
        let [from, far] = plain.layers[1].changes[0].cool.unwrap();
        assert_eq!(from, line.points[0]);
        assert_eq!(far, Point2::from_mm(129.25, 50.85));
        // The new nozzle carries on from where the ram stopped, in the
        // far half of its row, to the far wall.
        let first = &block.lines[0];
        assert_eq!(first.role, Role::PrimeTower);
        assert_eq!(first.points[0].x, to.x);
        assert!((unscaled(first.points[0].y) - 51.1).abs() < 1e-6);
        assert!((unscaled(first.points[1].x) - 129.5).abs() < 1e-6);
        // It lays what was asked for and stops; the block is planned
        // with the ram's row and one row to spare.
        let volume: f64 = block.lines.iter().map(ExtrusionPath::volume_mm3).sum();
        assert!((45.0..45.0 * 1.1).contains(&volume), "{volume} mm³");
        let (with, without) = (
            settings.planned(30.0, 0.2, false, Some(ram), 45.0),
            settings.planned(30.0, 0.2, false, None, 45.0),
        );
        assert!((with.ramming - 1.2).abs() < 1e-9 && without.ramming == 0.0);
        assert!(
            (with.depth() - (1.2 + 17.0 * 0.6)).abs() < 1e-9,
            "{}",
            with.depth()
        );
        assert!((without.depth() - 18.0 * 0.6).abs() < 1e-9);
        // The wall is as deep as that.
        let [_, min_y, _, max_y] = wall_extent(&rammed, 1);
        assert!((max_y - min_y - with.depth() - 0.5).abs() < 1e-6);
    }

    #[test]
    fn the_last_filament_is_unloaded_over_the_tower_where_it_rams() {
        let ram = Ramming {
            volume: 0.5,
            flow: 20.0,
        };
        let changes = |filament: usize| {
            vec![
                vec![],
                vec![Change {
                    ram: None,
                    volume: 45.0,
                    filament,
                    old: Some(1 - filament),
                }],
            ]
        };
        let rams = TowerSettings {
            single_nozzle: false,
            ramming: vec![None, Some(ram)],
            ..on()
        };
        // The printer rams and the last filament is set to be rammed: a
        // ram from the tower's front corner, in its last layer's frame.
        let tower = plan_changes(&changes(1), &[0.2; 2], &rams).unwrap();
        let purge = tower.layers[1].final_purge.as_ref().unwrap();
        assert_eq!((purge.layer, purge.height), (1, 0.2));
        let laid = purge.ram.as_ref().unwrap();
        let length: f64 = laid.lines.iter().map(ExtrusionPath::length_mm).sum();
        assert!((length - 2.612).abs() < 2e-3, "{length}");
        assert!((laid.speed - 104.48).abs() < 0.01, "{}", laid.speed);
        // A filament not set to be rammed, or a printer that does not ram,
        // has none on a printer of a nozzle for each filament.
        assert!(
            plan_changes(&changes(0), &[0.2; 2], &rams).unwrap().layers[1]
                .final_purge
                .is_none()
        );
        let still = TowerSettings {
            printer_ramming: false,
            ..rams.clone()
        };
        assert!(
            plan_changes(&changes(1), &[0.2; 2], &still).unwrap().layers[1]
                .final_purge
                .is_none()
        );
        // One nozzle always unloads over the tower, rammed or not.
        let one = TowerSettings {
            single_nozzle: true,
            ramming: Vec::new(),
            ..still
        };
        let purge = plan_changes(&changes(1), &[0.2; 2], &one).unwrap().layers[1]
            .final_purge
            .clone()
            .unwrap();
        assert!(purge.ram.is_none());
    }

    #[test]
    fn a_long_ram_turns_at_the_far_side() {
        let settings = TowerSettings {
            wall_gap: false,
            ..on()
        };
        // 12 mm³ is 62.7 mm of ramming line; a row holds 28.5 mm.
        let ram = Ramming {
            volume: 12.0,
            flow: 10.0,
        };
        let tower = plan(&[vec![], vec![Some(ram)]], &[0.2; 2], &settings).unwrap();
        let block = &tower.layers[1].changes[0];
        let laid = block.ram.as_ref().unwrap();
        assert_eq!(laid.lines.len(), 3);
        let length: f64 = laid.lines.iter().map(ExtrusionPath::length_mm).sum();
        assert!((length - 12.0 / (0.2 * (1.0 - 0.2 * (1.0 - PI / 4.0)))).abs() < 5e-3);
        let rows: Vec<f64> = laid.lines.iter().map(|l| unscaled(l.points[0].y)).collect();
        assert!((rows[1] - rows[0] - 1.2).abs() < 1e-6 && (rows[2] - rows[1] - 1.2).abs() < 1e-6);
        // Out, back, and part of the way out again.
        let ends: Vec<f64> = laid.lines.iter().map(|l| unscaled(l.points[1].x)).collect();
        assert!((ends[0] - 129.25).abs() < 1e-6 && (ends[1] - 100.75).abs() < 1e-6);
        assert!(ends[2] > 100.75 && ends[2] < 129.25);
        // The room planned for it is three rows, and the new nozzle's
        // lines start above them.
        let planned = settings.planned(30.0, 0.2, false, Some(ram), 45.0);
        assert!((planned.ramming - 3.0 * 1.2).abs() < 1e-9);
        assert!(unscaled(block.lines[0].points[0].y) > rows[2]);
    }

    #[test]
    fn a_layer_is_no_deeper_than_it_and_those_above_need() {
        // Two changes a layer, then one, then one more layer of one.
        let settings = TowerSettings {
            wall_gap: false,
            ..on()
        };
        let tower = plan(&counts(&[2, 2, 1, 1]), &[0.2; 4], &settings).unwrap();
        let one = settings.block_depth(settings.width, 0.2, false);
        let wall = |layer: usize| {
            // The wall is the one closed line that is not a brim loop:
            // the innermost.
            let closed: Vec<&ExtrusionPath> = tower.layers[layer]
                .finish
                .iter()
                .filter(|path| {
                    path.part != ExtrusionPath::TOWER_WAY
                        && path.points.first() == path.points.last()
                })
                .collect();
            closed
                .iter()
                .map(|path| extent([*path]))
                .min_by(|a, b| (a[3] - a[1]).total_cmp(&(b[3] - b[1])))
                .unwrap()
        };
        // Below, the box is two blocks deep and starts at the place set.
        let [_, front, _, back] = wall(1);
        assert!((front - 50.0).abs() < 1e-6 && (back - front - 2.0 * one - 0.5).abs() < 1e-6);
        // Above, it is one block deep and sits in the middle of that.
        let [left, front, right, back] = wall(2);
        assert!((back - front - one - 0.5).abs() < 1e-6, "{}", back - front);
        assert!((front - 50.0 - one / 2.0).abs() < 1e-6, "{front}");
        assert!((left - 100.0).abs() < 1e-6 && (right - 130.0).abs() < 1e-6);
        assert_eq!(wall(2), wall(3));
        // Its one block is inside it, and nothing is laid across depth
        // the layer does not have.
        let [_, low, _, high] = extent(&tower.layers[2].changes[0].lines);
        assert!(low > front && high < back);
        // The wall and the writer's way to it, no more.
        assert_eq!(tower.layers[2].finish.len(), 2);
        assert_eq!(tower.layers[2].finish[0].part, ExtrusionPath::TOWER_WAY);
        // A layer below that has a change to spare gets its frame and
        // lines across, as before.
        let spare = plan(&counts(&[1, 2]), &[0.2; 2], &settings).unwrap();
        assert!(spare.layers[0].finish.len() > 3);
        // The brim steps in up the tower only while the tower is as deep
        // as it was on the bed.
        let brimmed = |layer: usize| {
            tower.layers[layer]
                .finish
                .iter()
                .filter(|path| path.part == ExtrusionPath::TOWER_BRIM)
                .count()
        };
        assert!(brimmed(1) > 0);
        assert_eq!(brimmed(2), 0);
    }

    #[test]
    fn the_wall_begins_at_the_start_nearest_in_single_precision() {
        // cc1_two_rib's first layer: the writer at (0.5, 16.5) stands as far
        // from the two ends of a rib, in exact numbers, to within 4e-6 mm²;
        // the reference (WipeTower2.cpp `generate_path`) measures in single
        // precision and begins at (-2.839211, 17.010784).
        let sides = [
            ((-0.010785, 19.839212), (-2.839211, 17.010784)),
            ((-2.839211, 17.010784), (-2.945810, 16.895468)),
        ];
        assert_eq!(nearest_side(&sides, (0.5, 16.5), 0.0), Some(1));
        // The same a layer higher, in a frame 1.5 mm up.
        let lifted = sides.map(|(a, b)| ((a.0, a.1 + 1.5), (b.0, b.1 + 1.5)));
        assert_eq!(nearest_side(&lifted, (0.5, 18.0), 1.5), Some(1));
        // Of two starts exactly as far, the first.
        let even = [((1.0, 0.0), (0.0, 1.0)), ((0.0, 1.0), (1.0, 0.0))];
        assert_eq!(nearest_side(&even, (0.0, 0.0), 0.0), Some(0));
    }

    #[test]
    fn the_rib_corners_round_as_the_reference_rounds_them() {
        // cc1_two_rib's first layer: the union of the ribs and the box, and
        // the first points of what the reference's `rounding_polygon` made
        // of it (read from the pinned build).
        let union: Vec<Point2> = [
            (21253426, 1403428),
            (17000000, 5656854),
            (17000000, 11343146),
            (21253426, 15596572),
            (15596572, 21253426),
            (11343146, 17000000),
            (5656854, 17000000),
            (1403428, 21253426),
            (-4253426, 15596572),
            (0, 11343146),
            (0, 5656854),
            (-4253426, 1403428),
            (1403428, -4253426),
            (5656854, 0),
            (11343146, 0),
            (15596572, -4253426),
        ]
        .map(|(x, y)| Point2 { x, y })
        .to_vec();
        let round = rounded(&union);
        let expected = [
            (19839211, -10784),
            (19945810, 104533),
            (20043032, 227859),
            (20130278, 358432),
            (20207010, 495447),
            (20272756, 638062),
            (20327110, 785394),
            (20369737, 936538),
            (20400374, 1090559),
            (20418832, 1246510),
            (20424997, 1403428),
            (20418832, 1560347),
        ];
        let got: Vec<(i64, i64)> = round
            .iter()
            .take(expected.len())
            .map(|p| (p.x, p.y))
            .collect();
        assert_eq!(got, expected);
    }

    #[test]
    fn crossings_are_put_where_clipper_one_puts_them() {
        // cc1_four_rib_y: a rib's side crosses the box's right side at
        // y = 23293308.88, which ClipperLib rounds up.
        let rib = |points: [(i64, i64); 4]| ExPolygon {
            contour: Polygon {
                points: points.map(|(x, y)| Point2 { x, y }).to_vec(),
            },
            holes: Vec::new(),
        };
        let shapes = [
            rib([
                (-2852914, 2803726),
                (2852914, -2803726),
                (31352914, 26196274),
                (25647086, 31803726),
            ]),
            rib([
                (25647086, -2803726),
                (31352914, 2803726),
                (2852914, 31803726),
                (-2852914, 26196274),
            ]),
            rib([(0, 0), (28500000, 0), (28500000, 29000000), (0, 29000000)]),
        ];
        let mut outline = vec![
            Point2 {
                x: 31352914,
                y: 2803726,
            },
            Point2 {
                x: 28500000,
                y: 5706691,
            },
            Point2 {
                x: 28500000,
                y: 23293308,
            },
            Point2 {
                x: 31352914,
                y: 26196274,
            },
        ];
        clipper_one_crossings(&mut outline, &shapes);
        assert_eq!(
            outline[2],
            Point2 {
                x: 28500000,
                y: 23293309
            }
        );
        assert_eq!(
            outline[1],
            Point2 {
                x: 28500000,
                y: 5706691
            }
        );
    }

    #[test]
    fn a_side_past_a_box_corner_keeps_three_points_there() {
        // cc1_four_rib_y's first layer at (28.5, 0), as the reference's
        // union has it (its wall, through single precision, then reads
        // (28.499998, 0), (28.5, 0), (28.5, 0.000001)).
        let mut outline: Vec<Point2> = [
            (26982193, -1491637),
            (28499999, 0),
            (28500000, 0),
            (29970549, 1445195),
            (28500000, 20000000),
            (0, 29000000),
        ]
        .map(|(x, y)| Point2 { x, y })
        .to_vec();
        clipper_one_box_corner(
            &mut outline,
            Point2 { x: 0, y: 0 },
            Point2 {
                x: 28500000,
                y: 29000000,
            },
        );
        let got: Vec<(i64, i64)> = outline.iter().take(5).map(|p| (p.x, p.y)).collect();
        assert_eq!(
            got,
            [
                (26982193, -1491637),
                (28499999, 0),
                (28500000, 0),
                (28500000, 1),
                (29970549, 1445195)
            ]
        );
    }

    #[test]
    fn a_rounded_rib_through_a_box_corner_keeps_only_clipper_one_s_points() {
        // cc1_four_rib_y's first layer: ribs with no length past the box's
        // corners. The reference's wall keeps (28.5, 0) with its two
        // crossings, as ClipperLib unites it, and has no point at (0, 0).
        let shape = Shape {
            span: 28.5,
            blocks: 28.5,
            height: 6.0,
            line: 0.5,
            wall: Wall::Ribs {
                width: 8.0,
                extra: 0.0,
                rounded: true,
            },
            blocks32: 28.5,
        };
        let wall = shape.wall(6.0, 28.5, 28.5, None).unwrap();
        let has = |x: f64, y: f64| {
            wall.iter()
                .any(|p| (p.0 - x).abs() < 1e-9 && (p.1 - y).abs() < 1e-9)
        };
        assert!(!has(0.0, 0.0), "{wall:?}");
    }

    #[test]
    fn brim_loops_grow_as_clipper_one_grows_them() {
        let square: Vec<Point2> = [(0, 0), (1000000, 0), (1000000, 1000000), (0, 1000000)]
            .map(|(x, y)| Point2 { x, y })
            .to_vec();
        let mut grown = clipper_one_offset(&square, 400000.0, 3.0).unwrap();
        grown.sort_by_key(|p| (p.x, p.y));
        // Mitred: the square's corners pushed out along both sides.
        assert_eq!(
            grown,
            [
                (-400000, -400000),
                (-400000, 1400000),
                (1400000, -400000),
                (1400000, 1400000)
            ]
            .map(|(x, y)| Point2 { x, y })
        );
        // An inner corner: ClipperLib lays both offset ends and the corner
        // and the union cuts the loop off where the two sides cross.
        let notched: Vec<Point2> = [
            (0, 0),
            (2000000, 0),
            (2000000, 2000000),
            (1000000, 2000000),
            (1000000, 1000000),
            (0, 1000000),
        ]
        .map(|(x, y)| Point2 { x, y })
        .to_vec();
        let grown = clipper_one_offset(&notched, 100000.0, 3.0).unwrap();
        assert!(
            grown.contains(&Point2 {
                x: 900000,
                y: 1100000
            }),
            "{grown:?}"
        );
        // Clockwise, or shrinking: not done here.
        let reversed: Vec<Point2> = square.iter().rev().copied().collect();
        assert!(clipper_one_offset(&reversed, 400000.0, 3.0).is_none());
        assert!(clipper_one_offset(&square, -400000.0, 3.0).is_none());
    }

    #[test]
    fn the_offsetter_drops_points_nearer_than_its_shortest_edge() {
        let points: Vec<Point2> = [
            (0, 0),
            (1000, 0),
            (1001, 1),
            (1000, 1000),
            (0, 1000),
            (0, 1),
        ]
        .map(|(x, y)| Point2 { x, y })
        .to_vec();
        let kept: Vec<(i64, i64)> = without_short_edges(&points, 2.0)
            .iter()
            .map(|p| (p.x, p.y))
            .collect();
        assert_eq!(kept, [(0, 0), (1000, 0), (1000, 1000), (0, 1000)]);
    }

    #[test]
    fn corners_are_rounded_to_arcs_that_stay_inside_them() {
        // In scaled integers, as the reference rounds them.
        let rounded = |points: &[(f64, f64)]| -> Vec<(f64, f64)> {
            let points: Vec<Point2> = points
                .iter()
                .map(|(x, y)| Point2::from_mm(*x, *y))
                .collect();
            super::rounded(&points)
                .iter()
                .map(|p| (unscaled(p.x), unscaled(p.y)))
                .collect()
        };
        let near =
            |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() < 2e-6 && (a.1 - b.1).abs() < 2e-6;
        let square = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
        let round = rounded(&square);
        // Each corner becomes twenty pieces of arc and its far end.
        assert_eq!(round.len(), 4 * (ARC_PIECES + 1));
        for (x, y) in &round {
            assert!((-2e-6..=10.0 + 2e-6).contains(x) && (-2e-6..=10.0 + 2e-6).contains(y));
        }
        // The arc leaves each side 2 mm from the corner and is a
        // quarter of a circle of that radius.
        assert!(round.iter().any(|p| near(*p, (8.0, 0.0))));
        let nearest = round
            .iter()
            .map(|(x, y)| (10.0 - x).hypot(*y))
            .fold(f64::MAX, f64::min);
        assert!(
            (nearest - 2.0 * (std::f64::consts::SQRT_2 - 1.0)).abs() < 0.01,
            "{nearest}"
        );
        // A side too short for that is rounded by less.
        let sliver = [(0.0, 0.0), (10.0, 0.0), (10.0, 1.05), (0.0, 1.05)];
        let round = rounded(&sliver);
        assert!(round.iter().all(|(_, y)| (-2e-6..=1.05 + 2e-6).contains(y)));
        // A corner that barely turns is left alone.
        let blunt = [(0.0, 0.0), (5.0, -0.1), (10.0, 0.0), (5.0, 10.0)];
        assert!(rounded(&blunt).iter().any(|p| near(*p, (5.0, -0.1))));
    }

    #[test]
    fn a_slight_tower_is_given_longer_ribs_to_stand_on() {
        assert_eq!(least_depth(50.0), 20.0);
        assert_eq!(least_depth(175.0), 30.0);
        assert_eq!(least_depth(300.0), 40.0);
        // One change a layer makes a tower about 18 mm square, less than
        // the 20 mm its height asks for: its ribs are as long as a 20 mm
        // square's diagonal, and the extra on top.
        let settings = ribbed();
        let tower = plan(&counts(&[1, 1]), &[0.2; 2], &settings).unwrap();
        let [left, _, right, _] = extent(&tower.layers[1].changes[0].lines);
        let span = right - left + 1.0;
        assert!(span < 20.0, "{span}");
        let [min_x, _, max_x, _] = wall_extent(&tower, 0);
        let shape = Shape {
            span,
            blocks: settings.block_depth(span, 0.2, false),
            height: 0.4,
            line: 0.5,
            wall: settings.wall,
            blocks32: settings.block_depth(span, 0.2, false) as f32,
        };
        let diagonal = span.hypot(shape.blocks);
        // The first of two layers has half of what a rib has over the
        // diagonal, shared between its ends. Along x that is the rib's
        // half length, and at most half its width for its end.
        let length = 20.0 * std::f64::consts::SQRT_2 + 8.0;
        let half_rib = diagonal / 2.0 + (length - diagonal) / 4.0;
        let reach = (max_x - min_x) / 2.0;
        let along = half_rib * span / diagonal;
        assert!(
            reach > along - 1.0 && reach < along + 4.0,
            "{reach} for {along}"
        );
    }

    #[test]
    fn no_tool_changes_or_no_tower_asked_for_means_no_tower() {
        let none = plan(&counts(&[0, 0, 0]), &[0.2; 3], &on()).unwrap();
        assert!(none.footprint.is_none() && none.layers.iter().all(|l| l.finish.is_empty()));
        let off = TowerSettings {
            enabled: false,
            ..on()
        };
        let tower = plan(&counts(&[0, 1]), &[0.2; 2], &off).unwrap();
        assert!(tower.footprint.is_none() && tower.layers[1].changes.is_empty());
    }

    #[test]
    fn one_nozzle_plans_its_rows_by_each_filament_s_own_ramming_width() {
        let json = r#"{"enable_prime_tower": "1", "single_extruder_multi_material": "1",
            "filament_ramming_parameters": ["\"120 100 6.6 6.8\"", "\"150 100 7\""],
            "ramming_line_width_ratio": "2", "prime_tower_width": "35"}"#;
        let settings =
            TowerSettings::from_settings(&Settings::from_json(json).unwrap(), 0).unwrap();
        assert_eq!(settings.ram_widths, [1.2, 1.5]);
        assert_eq!(settings.ram_ratio(Some(0)), 1.2);
        assert_eq!(settings.ram_ratio(Some(1)), 1.5);
        // One the list has no entry for reads the first, as there.
        assert_eq!(settings.ram_ratio(Some(5)), 1.2);
        assert_eq!(settings.ram_ratio(None), 2.0);
        // Rows planned 2 x 0.8 mm wider than with the ratio of 2: on
        // 45 mm³ and a 35 mm tower that is a row fewer.
        let change = |old: Option<usize>| Change {
            ram: None,
            volume: 45.0,
            filament: 1,
            old,
        };
        let depth = |old| {
            let tower = plan_changes(&[vec![change(old)]], &[0.2], &settings).unwrap();
            let [_, a, _, b] = tower.footprint.unwrap();
            b - a
        };
        assert!(
            depth(Some(0)) < depth(None),
            "{} {}",
            depth(Some(0)),
            depth(None)
        );
        // With a nozzle for each filament the ratio is the printer's.
        let many = r#"{"single_extruder_multi_material": "0",
            "filament_ramming_parameters": ["120 100 6.6"]}"#;
        let settings =
            TowerSettings::from_settings(&Settings::from_json(many).unwrap(), 0).unwrap();
        assert!(settings.ram_widths.is_empty());
    }

    #[test]
    fn settings_are_read_for_the_plate() {
        let read = |json: &str, plate: usize| {
            TowerSettings::from_settings(&Settings::from_json(json).unwrap(), plate).unwrap()
        };
        assert_eq!(read("{}", 0), TowerSettings::default());
        let json = r#"{"enable_prime_tower": "1", "prime_tower_width": "30", "prime_volume": "45",
            "prime_tower_brim_width": "5", "wipe_tower_x": ["13", "40", "13"],
            "wipe_tower_y": ["214.5", "200", "214.5"], "wipe_tower_extra_spacing": "120%",
            "wipe_tower_extra_flow": "100%", "wipe_tower_wall_type": "rib",
            "nozzle_diameter": ["0.4", "0.4"], "filament_multitool_ramming": ["0", "1"],
            "single_extruder_multi_material": "0"}"#;
        let second = read(json, 1);
        assert!(second.enabled);
        assert_eq!(
            second.wall,
            Wall::Ribs {
                width: 8.0,
                extra: 0.0,
                rounded: true
            }
        );
        assert_eq!((second.x, second.y, second.width), (40.0, 200.0, 30.0));
        assert_eq!((second.extra_spacing, second.extra_flow), (1.2, 1.0));
        // A plate past the end of the list takes the last place given.
        assert_eq!(read(json, 9).x, 13.0);
        // The second filament is rammed, with the reference's own
        // amounts where none are given.
        assert_eq!(
            second.ramming,
            [
                None,
                Some(Ramming {
                    volume: 10.0,
                    flow: 10.0
                })
            ]
        );
        assert_eq!(second.ram_width, 2.0);
        assert!(second.wall_gap && second.unsupported.is_empty());
        let rammed = read(
            r#"{"filament_multitool_ramming": ["1", "1"], "filament_multitool_ramming_volume": ["0.5", "0"],
                "filament_multitool_ramming_flow": ["20", "20"], "ramming_line_width_ratio": "4",
                "wipe_tower_wall_gap": "0", "single_extruder_multi_material": "0"}"#,
            0,
        );
        assert_eq!(
            rammed.ramming,
            [
                Some(Ramming {
                    volume: 0.5,
                    flow: 20.0
                }),
                None
            ]
        );
        assert!(!rammed.wall_gap && rammed.ram_width == 4.0);
        // Lists for two, and a third filament, which goes by the first's.
        let short = read(
            r##"{"filament_colour": ["#FFFFFF", "#202020", "#FF0000"], "filament_multitool_ramming": ["1", "1"],
                "filament_multitool_ramming_volume": ["10", "30"],
                "filament_multitool_ramming_flow": ["8", "4"], "single_extruder_multi_material": "0"}"##,
            0,
        );
        assert_eq!(short.ramming.len(), 3);
        assert_eq!(short.ramming[2], short.ramming[0]);
        assert_ne!(short.ramming[2], short.ramming[1]);
        // A cone and a turn, but not on Bambu's tower, where the turn is said.
        let json = r#"{"enable_prime_tower": "1", "wipe_tower_wall_type": "cone",
            "wipe_tower_cone_angle": "15", "wipe_tower_rotation_angle": "90",
            "single_extruder_multi_material": "0"}"#;
        let cone = read(json, 0);
        assert_eq!(cone.wall, Wall::Cone { angle: 15.0 });
        assert!(cone.turned == 90.0 && cone.unsupported.is_empty());
        let bambus = json.replace('{', r#"{"wipe_tower_type": "type1", "#);
        let bambus = read(&bambus, 0);
        assert!(bambus.wall == Wall::Box && bambus.turned == 0.0);
        assert!(bambus.unsupported[0].starts_with("wipe_tower_rotation_angle"));
        // The interface options are done on one kind of tower and said on
        // the other.
        let options = |kind: &str| {
            read(
                &format!(
                    r#"{{"enable_prime_tower": "1", "wipe_tower_type": "{kind}",
                        "wipe_tower_interface_temp": "1", "wipe_tower_interface_run_in": "1",
                        "wipe_tower_run_in_trigger": "nozzle_change"}}"#
                ),
                0,
            )
        };
        let (bambus, other) = (options("type1"), options("type2"));
        assert!(!bambus.interfaces.any() && bambus.unsupported.len() == 3);
        assert!(bambus.unsupported[0].starts_with("wipe_tower_interface_temp"));
        assert!(bambus.unsupported[2].starts_with("wipe_tower_run_in_trigger"));
        assert!(other.interfaces.heat && other.interfaces.run_in && other.unsupported.is_empty());
        // The run-in goes through the gap in the wall: none without it.
        let closed = read(
            r#"{"enable_prime_tower": "1", "wipe_tower_interface_run_in": "1",
                "wipe_tower_wall_gap": "0"}"#,
            0,
        );
        assert!(!closed.interfaces.any());
        assert!(
            read(r#"{"wipe_tower_wall_type": "rib"}"#, 0)
                .unsupported
                .is_empty()
        );
    }

    #[test]
    fn a_tower_with_a_ribbed_wall_is_made_square() {
        // Five changes on a layer make a 30 mm tower 54 mm deep; as a
        // square of the same ground it is about 40 mm each way.
        let size = |settings: &TowerSettings| {
            let tower = plan(&counts(&[1, 5, 5]), &[0.2; 3], settings).unwrap();
            let rows: Vec<&ExtrusionPath> = tower.layers[1]
                .changes
                .iter()
                .flat_map(|block| &block.lines)
                .collect();
            let [min_x, min_y, max_x, max_y] = extent(rows);
            (max_x - min_x + 1.0, max_y - min_y + 0.6)
        };
        let (width, depth) = size(&on());
        assert!(
            (width - 30.0).abs() < 1e-6 && (depth - 54.0).abs() < 1e-6,
            "{width} x {depth}"
        );
        let (width, depth) = size(&ribbed());
        assert!((width - depth).abs() < 2.5, "{width} x {depth}");
        assert!((width - 40.5).abs() < 1e-6, "{width} x {depth}");
        // Every block still carries the plastic asked for.
        let tower = plan(&counts(&[1, 5, 5]), &[0.2; 3], &ribbed()).unwrap();
        for block in &tower.layers[1].changes {
            let volume: f64 = block.lines.iter().map(ExtrusionPath::volume_mm3).sum();
            assert!((45.0..45.0 * 1.2).contains(&volume), "{volume} mm³");
        }
    }

    /// A bare model's filaments are its presets', though one colour is all
    /// that is said of them: each is swapped at its own speeds.
    #[test]
    fn filaments_past_the_colours_named_are_swapped_at_their_own_speeds() {
        let settings = Settings::from_json(
            r##"{"enable_prime_tower": "1", "single_extruder_multi_material": "1",
                "enable_filament_ramming": "1", "filament_colour": "#F2754E",
                "filament_diameter": ["1.75", "1.75"], "filament_loading_speed": ["28", "55"]}"##,
        )
        .unwrap();
        let settings = TowerSettings::from_settings(&settings, 1).unwrap();
        assert_eq!(settings.filaments, 2);
        let loading: Vec<f64> = (settings.swapping.unwrap().filaments.iter())
            .map(|filament| filament.loading.1)
            .collect();
        assert_eq!(loading, [28.0, 55.0]);
    }

    #[test]
    fn one_nozzle_purges_the_flushing_volume_in_the_tower_where_asked() {
        let read = |json: &str| {
            TowerSettings::from_settings(&Settings::from_json(json).unwrap(), 0).unwrap()
        };
        let base = r#""enable_prime_tower": "1", "prime_volume": "45",
            "flush_volumes_matrix": ["0", "418", "228", "0"], "flush_multiplier": "0.3",
            "filament_minimal_purge_on_wipe_tower": ["15", "70"], "enable_filament_ramming": "0",
            "flush_into_support": "0""#;
        // The Centauri Carbon's own setting: its change G-code flushes, and
        // the tower takes prime_volume, whatever the pair; the order of
        // tools goes by what that G-code flushes.
        let printer = read(&format!(r#"{{{base}, "purge_in_prime_tower": "0"}}"#));
        assert!(!printer.purge_in_tower && printer.order_by_flush);
        assert_eq!(
            (printer.wipe_volume(0, 1), printer.wipe_volume(1, 0)),
            (45.0, 45.0)
        );
        assert_eq!(printer.change_cost(0, 1), 418.0);
        assert!(printer.unsupported.is_empty(), "{:?}", printer.unsupported);
        // Purging in the tower: the flushing volume times the multiplier,
        // and never less than the new filament's least.
        let tower = read(&format!(r#"{{{base}, "purge_in_prime_tower": "1"}}"#));
        assert!(tower.purge_in_tower && tower.order_by_flush);
        assert!((tower.wipe_volume(0, 1) - 125.4).abs() < 1e-4);
        assert!((tower.wipe_volume(1, 0) - 68.4).abs() < 1e-4);
        assert_eq!(tower.wipe_volume(1, 1), 70.0);
        assert_eq!(tower.wipe_volume(0, 0), 15.0);
        // A pair past the matrix takes prime_volume.
        assert_eq!(tower.wipe_volume(2, 0), 45.0);
        // The order goes by the volumes as given.
        assert_eq!(
            (tower.change_cost(0, 1), tower.change_cost(1, 0)),
            (418.0, 228.0)
        );
        // A printer with a nozzle for each filament is not changed.
        let tools = read(&format!(
            r#"{{{base}, "purge_in_prime_tower": "1", "single_extruder_multi_material": "0"}}"#
        ));
        assert!(!tools.purge_in_tower && !tools.order_by_flush);
        assert_eq!(tools.wipe_volume(0, 1), 45.0);
        // A Bambu Lab printer's change G-code flushes; its tools are put in
        // order by the flush all the same, and its tower is the
        // reference's own for it, with nothing to say.
        let bambu = read(&format!(
            r#"{{{base}, "purge_in_prime_tower": "1", "printer_model": "Bambu Lab A1"}}"#
        ));
        assert!(bambu.bambu_tower && !bambu.purge_in_tower && bambu.order_by_flush);
        assert_eq!(bambu.wipe_volume(0, 1), 45.0);
        assert_eq!(bambu.change_cost(0, 1), 418.0);
        assert!(bambu.unsupported.is_empty(), "{:?}", bambu.unsupported);
        // On two nozzles, one matrix serves both; a matrix to each nozzle
        // (2 × 2 × 2 here) is read at the new filament's nozzle's, where the
        // reference would read the eight values as one 2 × 2 square.
        assert_eq!(bambu.change_cost_on(0, 1, 1, 2), 418.0);
        assert_eq!(bambu.change_cost_on(1, 0, 0, 2), 228.0);
        let each = read(
            r#"{"enable_prime_tower": "1", "printer_model": "Bambu Lab H2D",
                "flush_volumes_matrix": ["0", "418", "228", "0", "0", "300", "120", "0"]}"#,
        );
        assert_eq!(each.change_cost_on(0, 1, 0, 2), 418.0);
        assert_eq!(each.change_cost_on(0, 1, 1, 2), 300.0);
        assert_eq!(each.change_cost_on(1, 0, 1, 2), 120.0);
        assert_eq!(each.change_cost(0, 1), 418.0);
        // A filament past the count, or a nozzle past the matrices, keeps
        // to what there is.
        assert_eq!(each.change_cost_on(1, 0, 5, 2), 120.0);
        assert_eq!(each.change_cost_on(2, 0, 1, 2), each.change_cost(2, 0));
        // Three filaments and a matrix to each nozzle (2 × 3 × 3): every
        // reading of the tower's own goes by the filament count, the first
        // nozzle's where none is named, never as one square of four.
        let three = read(
            r##"{"enable_prime_tower": "1", "printer_model": "Bambu Lab H2D",
                "filament_colour": ["#FFFFFF", "#000000", "#FF0000"],
                "flush_volumes_matrix": ["0", "1", "2", "3", "0", "5", "6", "7", "0",
                                         "0", "11", "12", "13", "0", "15", "16", "17", "0"]}"##,
        );
        assert_eq!(three.filaments, 3);
        assert_eq!(three.change_cost(2, 1), 7.0);
        assert_eq!(three.change_cost_on(2, 1, 1, 3), 17.0);
        assert_eq!(three.change_cost_on(1, 2, 0, 3), 5.0);
        // Bambu Studio's names for its tower are read for it; nozzles of
        // two sizes are laid as the reference lays them (edge-tower
        // `type1`), so nothing is said of them.
        let named = read(&format!(
            r#"{{{base}, "printer_model": "Bambu Lab A1", "prime_tower_rib_wall": "1",
                "prime_tower_rib_width": "6", "prime_tower_max_speed": "70",
                "timelapse_type": "1", "nozzle_diameter": ["0.4", "0.6"],
                "prime_tower_acceleration": "3000"}}"#
        ));
        assert_eq!(
            named.wall,
            Wall::Ribs {
                width: 6.0,
                extra: 0.0,
                rounded: true
            }
        );
        assert_eq!(named.max_purge_speed, 70.0);
        let said: Vec<&str> = (named.unsupported.iter())
            .map(|note| note.split(' ').next().unwrap())
            .collect();
        assert!(said.is_empty(), "{said:?}");
        // And for any other printer, as the reference reads them.
        let other = read(&format!(r#"{{{base}, "prime_tower_rib_wall": "1"}}"#));
        assert!(matches!(other.wall, Wall::Ribs { .. }), "{:?}", other.wall);
        // With nothing rammed, pressure advance is left alone as it is there.
        let pressure = read(
            r#"{"enable_prime_tower": "1", "enable_change_pressure_when_wiping": "1",
            "single_extruder_multi_material": "0"}"#,
        );
        assert!(
            pressure.unsupported.is_empty(),
            "{:?}",
            pressure.unsupported
        );
    }

    /// A U1 with a 0.4 mm nozzle on its first tool and a 0.8 on its
    /// second, as the reference lays 45 mm³ after a change (pin
    /// 2611c93e95): the 0.8's rows are 1 mm wide, 1.2 mm apart and feed
    /// 2.3079 mm of filament over 29 mm; the 0.4's are half as wide.
    #[test]
    fn each_nozzle_purges_at_its_own_width() {
        let settings = TowerSettings {
            filament_nozzles: vec![0.4, 0.8],
            wall_gap: false,
            brim_chamfer: false,
            ram_width: 2.0,
            ..on()
        };
        let change = |old: usize, filament: usize| Change {
            ram: None,
            volume: 45.0,
            filament,
            old: Some(old),
        };
        let layers = [vec![], vec![change(0, 1)], vec![change(1, 0)]];
        let tower = plan_changes(&layers, &[0.2; 3], &settings).unwrap();
        let filament = PI * (1.75f64 / 2.0).powi(2);
        for (layer, width, pitch, feed, rows) in
            [(1, 1.0, 1.2, 2.3079, 10), (2, 0.5, 0.6, 1.1022, 20)]
        {
            let lines = &tower.layers[layer].changes[0].lines;
            assert!(lines.iter().all(|line| line.flow.width == width));
            let long: Vec<(f64, f64)> = (lines.iter())
                .flat_map(|line| line.points.windows(2).map(move |pair| (line, pair)))
                .map(|(line, pair)| {
                    let across = unscaled(pair[1].x - pair[0].x).abs();
                    (
                        unscaled(pair[0].y),
                        across * line.flow.mm3_per_mm() / filament,
                    )
                })
                .filter(|(_, fed)| *fed > 0.9 * feed)
                .collect();
            assert_eq!(long.len(), rows, "{long:?}");
            assert!((long[1].1 - feed).abs() < 1e-3, "{long:?}");
            for pair in long.windows(2) {
                assert!(((pair[1].0 - pair[0].0).abs() - pitch).abs() < 1e-3);
            }
        }
    }

    #[test]
    fn each_block_is_planned_from_its_own_volume() {
        let settings = TowerSettings {
            wall_gap: false,
            brim_chamfer: false,
            ..on()
        };
        let change = |volume: f64| Change {
            ram: None,
            volume,
            filament: 0,
            old: None,
        };
        // Two changes on a layer, one flushing three times what the other does.
        let tower = plan_changes(
            &[vec![], vec![change(45.0), change(135.0)]],
            &[0.2; 2],
            &settings,
        )
        .unwrap();
        let laid = |index: usize| -> f64 {
            tower.layers[1].changes[index]
                .lines
                .iter()
                .map(ExtrusionPath::volume_mm3)
                .sum()
        };
        assert!((45.0..45.0 * 1.2).contains(&laid(0)), "{}", laid(0));
        assert!((135.0..135.0 * 1.1).contains(&laid(1)), "{}", laid(1));
        // The layer is as deep as the two blocks, each planned from its own.
        let depth = |volume: f64| settings.planned(30.0, 0.2, false, None, volume).depth();
        let [_, front, _, back] = wall_extent(&tower, 1);
        assert!((back - front - depth(45.0) - depth(135.0) - 0.5).abs() < 1e-6);
        assert!(depth(135.0) > 2.5 * depth(45.0));
        // Given prime_volume each, it is the tower plan() makes.
        let same = plan_changes(&[vec![], vec![change(45.0); 2]], &[0.2; 2], &settings).unwrap();
        let old = plan(&counts(&[0, 2]), &[0.2; 2], &settings).unwrap();
        assert_eq!(same.footprint, old.footprint);
        assert_eq!(
            same.layers[1].changes[1].lines[0].points,
            old.layers[1].changes[1].lines[0].points
        );
    }

    #[test]
    fn layers_without_a_change_are_laid_as_one_up_to_the_nozzle_s_most() {
        let change = |filament: usize| Change {
            ram: None,
            volume: 45.0,
            filament,
            old: Some(1 - filament),
        };
        // Changes on layers 3 and 9, to filament 1 and back.
        let mut changes = vec![Vec::new(); 10];
        changes[3] = vec![change(1)];
        changes[9] = vec![change(0)];
        let settings = TowerSettings {
            combined_most: vec![0.32, 0.45],
            ..on()
        };
        let heights = [0.2, 0.15, 0.15, 0.15, 0.15, 0.15, 0.15, 0.15, 0.15, 0.15];
        let tower = plan_changes(&changes, &heights, &settings).unwrap();
        let laid: Vec<(usize, f64)> = (tower.layers.iter().enumerate())
            .filter_map(|(index, layer)| Some((index, layer.finish.first()?.flow.height)))
            .map(|(index, height)| (index, (height * 1e6).round() / 1e6))
            .collect();
        // Two of filament 0's fit under 0.32, three of filament 1's under
        // 0.45 and the last two are left; the first layer and those with a
        // change are laid as they are.
        assert_eq!(
            laid,
            [
                (0, 0.2),
                (2, 0.3),
                (3, 0.15),
                (6, 0.45),
                (8, 0.3),
                (9, 0.15)
            ]
        );
        // They stand at the print's own heights, not lower.
        assert!(tower.layers.iter().all(|layer| layer.z.is_none()));

        let read = |more: &str| {
            let json = format!(
                r#"{{"enable_prime_tower": "1", "wipe_tower_sparse_layers_combination": "1",
                    "filament_colour": ["a", "b"], "nozzle_diameter": ["0.4", "0.6"],
                    "max_layer_height": ["0.32", "0"], "single_extruder_multi_material": "0"{more}}}"#
            );
            let read = TowerSettings::from_settings(&Settings::from_json(&json).unwrap(), 0);
            read.unwrap().combined_most
        };
        let most = read("");
        assert!((most[0] - 0.32).abs() < 1e-9 && (most[1] - 0.45).abs() < 1e-9);
        // Left out altogether, or wanted on every layer, none are.
        assert!(read(r#", "wipe_tower_no_sparse_layers": "1""#).is_empty());
        assert!(read(r#", "timelapse_type": "1""#).is_empty());
    }

    /// ConsistentLayerTime.cpp `consistent_layer_time_tower_possible`, and
    /// the reference's test "when the time tower is asked for".
    #[test]
    fn one_filament_has_loops_on_the_tower_for_its_layers_time() {
        let read = |more: &str| {
            let json = format!(
                r#"{{"consistent_layer_time": "1", "enable_prime_tower": "1",
                    "wipe_tower_type": "type2"{more}}}"#
            );
            TowerSettings::from_settings(&Settings::from_json(&json).unwrap(), 0).unwrap()
        };
        let own = read("");
        assert!(own.idle && own.time_loops == Some(2));
        assert_eq!(
            read(r#", "consistent_layer_time_tower_loops": "5""#).time_loops,
            Some(5)
        );
        for off in [
            r#", "consistent_layer_time_tower": "0""#,
            r#", "spiral_mode": "1""#,
            r#", "print_sequence": "by object""#,
            r#", "wipe_tower_no_sparse_layers": "1""#,
            r#", "wipe_tower_sparse_layers_combination": "1""#,
        ] {
            let off = read(off);
            assert!(!off.idle && off.time_loops.is_none());
        }
        // Several filaments have their usual tower.
        let mut several = own;
        several.several();
        assert!(!several.idle && several.time_loops.is_none());
    }

    #[test]
    fn a_turned_tower_is_the_same_tower_turned_about_its_corner() {
        let changes = counts(&[1, 1, 1]);
        let heights = [0.2; 3];
        let square = plan(&changes, &heights, &on()).unwrap();
        assert!(square.outline.is_none());
        for degrees in [90.0, 30.0] {
            let settings = TowerSettings {
                turned: degrees,
                wall_gap: true,
                ..on()
            };
            let plain = TowerSettings {
                turned: 0.0,
                ..settings.clone()
            };
            let square = plan(&changes, &heights, &plain).unwrap();
            let tower = plan(&changes, &heights, &settings).unwrap();
            let (sin, cos) = f64::to_radians(degrees).sin_cos();
            let turned = |x: f64, y: f64| {
                let (x, y) = (x - 100.0, y - 50.0);
                (100.0 + x * cos - y * sin, 50.0 + x * sin + y * cos)
            };
            for (own, plain) in tower.layers.iter().zip(&square.layers) {
                let points = |layer: &TowerLayer| -> Vec<Point2> {
                    let blocks = layer.changes.iter().flat_map(|block| {
                        let lines = block.lines.iter().flat_map(|line| line.points.clone());
                        block.enter.clone().into_iter().chain(lines)
                    });
                    (layer.finish.iter())
                        .flat_map(|line| line.points.clone())
                        .chain(blocks)
                        .collect()
                };
                let (own, plain) = (points(own), points(plain));
                assert!(own.len() == plain.len() && own.len() > 20);
                for (a, b) in own.iter().zip(&plain) {
                    let (x, y) = turned(unscaled(b.x), unscaled(b.y));
                    let off = (unscaled(a.x) - x).hypot(unscaled(a.y) - y);
                    assert!(off < 2e-3, "{degrees}: {a:?} {b:?}");
                }
            }
            // Its ground is the box turned, not the box round that.
            let outline = tower.outline.unwrap();
            let [a, b, c, d] = square.footprint.unwrap();
            let area = outline.ground.signed_area_mm2().abs();
            assert!((area - (c - a) * (d - b)).abs() < 0.1, "{area}");
            let round = bounds([(a, b), (c, b), (c, d), (a, d)].map(|(x, y)| turned(x, y)));
            let own = tower.footprint.unwrap();
            assert!(
                (0..4).all(|at| (own[at] - round[at]).abs() < 3e-3),
                "{own:?} {round:?}"
            );
            // The middle of it along its rows, and its sides there.
            let sides = tower.layers[0].sides(degrees).unwrap();
            assert!((outline.middle - (sides[0] + sides[1]) / 2.0).abs() < 3e-3);
            let [left, right] = square.layers[0].sides(0.0).unwrap();
            assert!((sides[1] - sides[0] - (right - left)).abs() < 3e-3);
        }
    }

    #[test]
    fn a_cone_stands_out_of_the_box_and_narrows_to_the_top() {
        // WipeTower2.cpp `get_wipe_tower_cone_base`, by hand: 30 mm wide, 20
        // deep, 100 tall at 30 degrees: 100 tan 15 = 26.795; the box's half
        // diagonal is 14.071 (9.9, 10), so 12.724 past it at 10 / 14.071 is
        // 9.0427, and (9.9 + 9.0427 / 1.0101 + 9.0427 * 1.0101) / 9.9.
        let (radius, scale) = cone_base(30.0, 100.0, 20.0, 30.0);
        assert!((radius - 26.7949).abs() < 1e-4, "{radius}");
        assert!((scale - 2.8269).abs() < 1e-3, "{scale}");
        assert_eq!(cone_base(30.0, 10.0, 20.0, 30.0).1, 1.0);

        let settings = TowerSettings {
            wall: Wall::Cone { angle: 30.0 },
            brim_width: 0.0,
            ..on()
        };
        let count = 200;
        let changes = counts(&vec![1; count]);
        let heights = vec![0.2; count];
        let plain = TowerSettings {
            wall: Wall::Box,
            ..settings.clone()
        };
        let square = plan(&changes, &heights, &plain).unwrap();
        let tower = plan(&changes, &heights, &settings).unwrap();
        let deep = |tower: &Tower, layer: usize| {
            let [_, low, _, high] = extent(&tower.layers[layer].finish);
            high - low
        };
        // 40 mm tall: 10.718 mm round the middle on the bed, less at 0.2 mm
        // up, where the first layer's top is, and the box alone at the top.
        let first = deep(&tower, 0);
        let own = 2.0 * 15f64.to_radians().tan() * (40.0 - 0.2);
        assert!((first - own).abs() < 0.05, "{first} {own}");
        assert!(first > deep(&square, 0) + 0.5);
        assert!((deep(&tower, count - 1) - deep(&square, count - 1)).abs() < 1e-3);
        // The box's own corner stays where the tower is put.
        let [left, _, right, _] = extent(&tower.layers[count - 1].finish);
        assert!((left - 100.0).abs() < 1e-3 && (right - 130.0).abs() < 1e-3);
        let outline = tower.outline.unwrap();
        assert!(outline.degrees == 0.0 && outline.ground.points.len() > 8);
    }

    #[test]
    fn the_loops_are_laid_inside_the_wall_the_last_one_last() {
        let heights = [0.2; 10];
        let none = counts(&[0; 10]);
        let of = |time_loops: Option<usize>| {
            let settings = TowerSettings { time_loops, ..on() };
            plan(&none, &heights, &settings).unwrap()
        };
        assert!(of(None).footprint.is_none());
        let tower = of(Some(3));
        assert!(tower.timed && tower.body.is_some());
        let parts = |layer: usize| -> Vec<u32> {
            tower.layers[layer]
                .finish
                .iter()
                .map(|path| path.part)
                .collect()
        };
        assert!(!parts(0).contains(&ExtrusionPath::TOWER_LAST));
        let (looped, last) = (ExtrusionPath::TOWER_LOOP, ExtrusionPath::TOWER_LAST);
        for layer in 1..10 {
            assert!(parts(layer).ends_with(&[looped, looped, last]), "{layer}");
            assert!(!parts(layer).contains(&ExtrusionPath::TOWER_FILL));
        }
        // Each a line's width further in than the one before.
        let line = tower.layers[5].finish.last().unwrap().flow.width;
        let wide = |path: &ExtrusionPath| {
            let x = path.points.iter().map(|p| unscaled(p.x));
            x.clone().fold(f64::MIN, f64::max) - x.fold(f64::MAX, f64::min)
        };
        let loops: Vec<f64> = (tower.layers[5].finish.iter().rev().take(3))
            .map(wide)
            .collect();
        assert!((loops[1] - loops[0] - 2.0 * line).abs() < 0.01, "{loops:?}");
        assert!((loops[2] - loops[1] - 2.0 * line).abs() < 0.01, "{loops:?}");
    }

    #[test]
    fn without_sparse_layers_only_the_layers_with_a_change_are_laid() {
        let mut changes = counts(&[0, 0, 0, 1, 0, 0, 0, 0, 1, 0]);
        changes.truncate(10);
        let heights = [0.2; 10];
        let off = plan(&changes, &heights, &on()).unwrap();
        let skip = TowerSettings {
            skip_sparse: true,
            ..on()
        };
        let tower = plan(&changes, &heights, &skip).unwrap();
        let laid: Vec<(usize, f64)> = (tower.layers.iter().enumerate())
            .filter_map(|(index, layer)| layer.z.map(|z| (index, z)))
            .collect();
        assert_eq!(laid.len(), 2);
        assert_eq!((laid[0].0, laid[1].0), (3, 8));
        assert!((laid[0].1 - 0.2).abs() < 1e-9 && (laid[1].1 - 0.4).abs() < 1e-9);
        assert!(tower.layers[0].finish.is_empty() && tower.layers[5].finish.is_empty());
        // Each change purges what it purges with every layer laid; the
        // tower's first layer laid stays spaced as any above the print's
        // first, and goes at the first layer's speed with its full brim.
        for layer in [3, 8] {
            let rows = |tower: &Tower| -> usize {
                tower.layers[layer]
                    .changes
                    .iter()
                    .map(|block| block.lines.len())
                    .sum()
            };
            assert_eq!(rows(&tower), rows(&off));
        }
        assert!(tower.layers[3].first_speed > 0);
        assert!(tower.layers[8].finish.len() > off.layers[8].finish.len());
        assert_eq!(
            tower.footprint.map(|f| f[2] - f[0]),
            off.footprint.map(|f| f[2] - f[0])
        );
        // Off, nothing is said of its height.
        assert!(off.layers.iter().all(|layer| layer.z.is_none()));
    }

    #[test]
    fn a_smooth_timelapse_in_one_filament_has_its_wall_on_every_layer() {
        let read = |more: &str| {
            let json = format!(
                r#"{{"enable_prime_tower": "1", "timelapse_type": "1", "filament_type": ["PLA"]{more}}}"#
            );
            TowerSettings::from_settings(&Settings::from_json(&json).unwrap(), 0).unwrap()
        };
        let photos = r#", "time_lapse_gcode": "TIMELAPSE_TAKE_FRAME""#;
        let own = read(photos);
        assert!(own.smooth && own.idle && own.time_loops.is_none());
        // Nothing to take one with, or no stop to take one at.
        assert!(!read("").idle);
        assert!(!read(&format!(r#"{photos}, "spiral_mode": "1""#)).idle);
        // To the top, closed all round, and nothing inside it above the bed.
        let tower = plan(&counts(&[0; 20]), &[0.2; 20], &own).unwrap();
        assert!(!tower.timed);
        for layer in &tower.layers[1..] {
            let kinds: Vec<u32> = layer.finish.iter().map(|path| path.part).collect();
            assert!(kinds.contains(&ExtrusionPath::TOWER_WALL));
            assert!(
                (kinds.iter()).all(|kind| {
                    [ExtrusionPath::TOWER_WALL, ExtrusionPath::TOWER_BRIM].contains(kind)
                }),
                "{kinds:?}"
            );
        }
        // One that purges ends where its changes do.
        let purging = plan(&counts(&[1, 1, 0, 0]), &[0.2; 4], &own).unwrap();
        assert!(purging.layers[1].finish.len() > 1 && purging.layers[2].finish.is_empty());
    }

    #[test]
    fn the_setting_is_read_and_a_smooth_timelapse_keeps_every_layer() {
        let read = |json: &str| {
            TowerSettings::from_settings(&Settings::from_json(json).unwrap(), 0).unwrap()
        };
        let skipped = read(r#"{"enable_prime_tower": "1", "wipe_tower_no_sparse_layers": "1"}"#);
        assert!(skipped.skip_sparse);
        assert!(
            skipped
                .unsupported
                .iter()
                .all(|note| !note.contains("no_sparse"))
        );
        let smooth = read(
            r#"{"enable_prime_tower": "1", "wipe_tower_no_sparse_layers": "1", "timelapse_type": "1"}"#,
        );
        assert!(!smooth.skip_sparse);
    }
}
