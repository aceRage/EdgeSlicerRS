use edge_avoid::Detour;
use edge_config::{ConfigError, FloatOrPercent, Settings, Value as Setting};
use edge_extrusion::{ExtrusionPath, Flow, FlowError, LineWidths};
use edge_geom::Point2;
use edge_template::{Value, Variables};

use crate::overhang_ramp::{Asked as OverhangRamp, LEAST_ACCELERATION};
use crate::{
    even::{ConsistentLayerTime, Wait},
    fan_mover::FanTiming,
    flow_table::FlowTable,
    layer_time::{LayerTimeMode, LayerTimes},
    scarf::Scarf,
    seam::Seam,
    small_area::SmallArea,
    smoothing::RateSmoothing,
};

/// How the nozzle rises before a travel (`z_hop_types`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lift {
    /// Straight up, then across.
    Normal,
    /// Up a ramp along the start of the travel.
    Slope,
    /// Up a turn of a spiral, then across.
    Spiral,
    /// A ramp, or a spiral where the travel starts a new layer. The
    /// reference also spirals when the ramp would cross an overhang; that
    /// is not looked at here.
    Auto,
}

/// After which surfaces a retraction lifts the nozzle
/// (`retract_lift_enforce`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LiftOver {
    #[default]
    All,
    /// Where the last line was a top surface's, or ironing.
    Top,
    /// On the first layer.
    Bottom,
    TopAndBottom,
}

/// Which wall of an island is printed first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WallOrder {
    InnerOuter,
    OuterInner,
    /// The outer wall between the inner ones: those behind the first
    /// inner wall, then the outer wall, then the first inner wall. Above
    /// the first layer, which goes inner wall first.
    InnerOuterInner,
}

/// Which way round walls are laid (`wall_direction`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WallDirection {
    /// Counter-clockwise, round holes as round the part
    /// (PerimeterGenerator.cpp: "all walls are counter-clockwise
    /// initially").
    Auto,
    CounterClockwise,
    Clockwise,
}

/// The fan for whatever is laid over air.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverhangFan {
    /// In percent.
    pub speed: f64,
    /// A wall gets it where no more than this share of its width is
    /// supported; none gives it to every outer wall. Bridges always get it.
    pub at: Option<f64>,
}

/// The layers of objects cut at the same heights.
#[derive(Clone, Debug, PartialEq)]
pub struct OwnLayers {
    /// How many layers the raft under them has, 0 without one. What is laid
    /// in the gap over it is none.
    pub raft: usize,
    /// The tops of the layers above, in mm over the bed.
    pub tops: std::sync::Arc<[f64]>,
}

/// The copies whose brims are laid with an object's own values in place of
/// the filament's, and their skirts where each has one (GCode.cpp
/// `ObjectOverrideVisit` round `generate_object_brim` and
/// `generate_object_skirt_group`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectRound {
    /// The filament, from 0.
    pub filament: usize,
    /// By label.
    pub copies: Vec<usize>,
    pub skirts: bool,
}

/// What an object sets of its cooling in its filament's place, to tell the
/// objects that are cooled alike.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectCooling {
    /// The filament, from 0.
    pub filament: usize,
    /// Of the fans, by setting.
    pub fans: Vec<(String, String)>,
    /// Of how it is slowed down.
    pub slows: Vec<(String, String)>,
}

impl ObjectCooling {
    /// The speeds of the auxiliary fans among it.
    pub(crate) fn auxiliary(&self) -> Vec<&str> {
        (self.fans.iter())
            .filter(|(key, _)| key.ends_with("_cooling_fan_speed"))
            .map(|(_, speed)| speed.as_str())
            .collect()
    }
}

/// The settings G-code export depends on, read once per print. Defaults
/// are the reference's (PrintConfig.cpp). Speeds are in mm/s, lengths in mm,
/// temperatures in °C.
#[derive(Clone, Debug, PartialEq)]
pub struct PrintSettings {
    pub outer_wall_speed: f64,
    pub inner_wall_speed: f64,
    pub sparse_infill_speed: f64,
    pub internal_solid_infill_speed: f64,
    pub top_surface_speed: f64,
    /// Ironing lines: the process's speed, or the filament's own where
    /// it sets one (`ironing_speed`, `filament_ironing_speed`).
    pub ironing_speed: f64,
    /// The same for the tops of supports (`support_ironing_speed`); 0 for
    /// the ironing's own.
    pub support_ironing_speed: f64,
    /// The part fan while ironing, in percent; none when ironing gets
    /// the layer's (`ironing_fan_speed` below zero).
    pub ironing_fan_speed: Option<f64>,
    /// The part fan on bridges over sparse infill, in percent; none when
    /// they get what other bridges do (`internal_bridge_fan_speed` below
    /// zero).
    pub internal_bridge_fan_speed: Option<f64>,
    /// The part fan on all of the first layer, in percent, which a ramp
    /// goes on from; none without one, or where the fan is kept off then
    /// (`initial_layer_fan_speed`, `close_fan_the_first_x_layers`).
    pub initial_layer_fan_speed: Option<f64>,
    /// The part fan while support interfaces are laid, in percent; none
    /// when they get the layer's (`support_material_interface_fan_speed`
    /// below zero).
    pub support_interface_fan_speed: Option<f64>,
    pub bridge_speed: f64,
    /// Lines that fill the gaps between walls.
    pub gap_infill_speed: f64,
    /// Whether a stretch of wall with nothing under it is printed as a
    /// bridge, in its own kind of line.
    pub detect_overhang_wall: bool,
    /// Whether a wall loop wholly over air is laid after the island's
    /// other walls, innermost first, and one that touches none of them
    /// after the island's fill (`unsupported_wall_last`).
    pub unsupported_wall_last: bool,
    /// Whether walls slow down as less of them is supported, and the
    /// speeds where a quarter, a half, three quarters and nearly all of
    /// the line hangs over; zero for the wall's own speed.
    pub enable_overhang_speed: bool,
    pub overhang_speeds: [FloatOrPercent; 4],
    /// The speed of a wall with nothing under it at all, where the
    /// filament gives one of its own (`filament_overhang_totally_speed`).
    pub unsupported_speed: Option<f64>,
    /// The speed of a wall with nothing under it that is no straight line
    /// (`overhang_totally_speed`), where the process slows its overhangs.
    pub curve_speed: Option<FloatOrPercent>,
    /// Outer walls kept out of the printer's resonance band
    /// (`resonance_avoidance`): a wall speed from `min_resonance_avoidance_speed`
    /// up to below `max_resonance_avoidance_speed` is moved to the nearer
    /// end of it (GCode.cpp `_extrude`, "resonance-avoidance").
    pub resonance_avoidance: Option<(f64, f64)>,
    /// Set with `fine_detail`: walls narrower than the narrowest line there
    /// is without it (`min_bead_width`, here as a spacing in mm) go no
    /// faster than the second (`fine_detail_speed`).
    pub fine_detail: Option<(f64, f64)>,
    /// Walls and bridges go slower over edges of the layer beneath that are
    /// expected to have curled up (`slowdown_for_curled_perimeters`,
    /// `curled.rs`), and a wall with nothing under it goes at the last of
    /// the overhang speeds, not at the bridge's.
    pub slowdown_for_curled_perimeters: bool,
    /// EdgeSlicer's overhang shadow (`overhang_shadow_inner_wall`): an
    /// inner wall is graded as if it were further out over the layer
    /// beneath, by `overhang_shadow_speed_ratio` of
    /// `overhang_shadow_distance` (each in percent, the distance of the
    /// line's width), so the wall an overhang is laid against is slowed
    /// and cooled as part of it. None when off.
    pub overhang_shadow: Option<(f64, f64)>,
    /// What hangs over air but comes to lie on support material is laid as
    /// the wall or the bottom it is part of (`over_support_surfaces`), with
    /// its own share of the plastic (`over_support_flow`) and its own speed
    /// (`over_support_speed`, 0 for the outer wall's).
    pub over_support_surfaces: bool,
    pub over_support_flow: f64,
    pub over_support_speed: f64,
    /// The supports leave out a straight wall over air no longer than this
    /// between two that hold it up (`max_bridge_length` with tree supports);
    /// 0 for none left out.
    pub bridges_left_out: f64,
    /// The fan for bridges and overhangs; none when they get the layer's.
    pub overhang_fan: Option<OverhangFan>,
    /// A bridge's plastic as a share of a normal line's, and whether it
    /// is a round thread instead of a flattened line.
    pub bridge_flow: f64,
    pub thick_bridges: bool,
    /// The width set for everything laid as a bridge, in mm
    /// (`bridge_line_width`); none leaves a wall over air as wide as the
    /// inner walls.
    pub bridge_line_width: Option<f64>,
    /// How wide a wall over air is before the bridge's share of plastic
    /// thins it.
    pub over_air: OverAirWidth,
    /// May be a percentage of the outer wall's acceleration.
    pub bridge_acceleration: FloatOrPercent,
    /// Solid fill laid over sparse fill; a percentage is of the bridge's speed.
    pub internal_bridge_speed: FloatOrPercent,
    /// Of a bridge laid in waves, a percentage being of `bridge_speed`.
    pub wave_bridge_speed: FloatOrPercent,
    /// A wall loop no longer than a circle of this radius, in mm, is laid
    /// at `small_perimeter_speed`, which as a percentage is of the outer
    /// wall's speed; at nothing, at half that speed. A threshold of zero
    /// leaves every wall at its own speed.
    pub small_perimeter_threshold: f64,
    pub small_perimeter_speed: FloatOrPercent,
    /// The same for a support line, its speed as a percentage of the
    /// support's or the interface's (`small_support_perimeter_threshold`,
    /// `small_support_perimeter_speed`).
    pub small_support_perimeter_threshold: f64,
    pub small_support_perimeter_speed: FloatOrPercent,
    /// Walls on the first layer.
    pub initial_layer_speed: f64,
    /// All fill on the first layer.
    pub initial_layer_infill_speed: f64,
    /// Over how many layers the speeds climb from the first layer's to
    /// their own (`slow_down_layers`; 1 or less for none), counted from
    /// the first layer above the raft's (`over_raft`).
    pub slow_down_layers: usize,
    /// The tops of an object's own layers, in mm over the bed, where it
    /// stands on a raft: what goes by an object's first layers is told by
    /// these there, and the layers below them are the raft's. One list for
    /// each cut of layers among the objects printed by these settings.
    pub over_raft: Vec<std::sync::Arc<[f64]>>,
    /// The layers of the plate's objects, by the heights they are cut at,
    /// where they are not simply the file's: over a raft, or with objects
    /// of different layer heights.
    pub own_layers: Vec<OwnLayers>,
    pub travel_speed: f64,
    /// Speed of moves that only change height: `travel_speed_z` or else the
    /// travel speed, held to the machine's Z limit.
    pub z_speed: f64,
    /// `travel_speed_z`: how fast a spiral lift goes round, where the Z axis
    /// can climb with it; none for as fast as a travel.
    pub spiral_speed: Option<f64>,
    /// The fastest the Z axis may go (`machine_max_speed_z`); none for no
    /// limit.
    pub z_limit: Option<f64>,
    /// Both on the first layer (`initial_layer_travel_speed`, a speed or a
    /// share of `travel_speed`).
    pub first_layer_travel_speed: f64,
    pub first_layer_z_speed: f64,
    /// Most plastic the hot end can melt, in mm³/s; zero for no limit.
    pub filament_max_volumetric_speed: f64,
    /// Whether these are an object's with values of its own in its
    /// filament's place (`obj_*`, `edge_config::object_own`).
    pub object_own: bool,
    /// Whether how far or when the filament is pulled back, or the lift, is
    /// among them.
    pub object_travels: bool,
    /// The pressure advance the object sets, for a filament that has one.
    pub object_advance: Option<f64>,
    /// What an object that changes its nozzle's temperature inside every
    /// layer (`obj_temperature_change_in_layers`) is laid at: on the first
    /// layer and on the others.
    pub object_nozzle: Option<[f64; 2]>,
    /// The object's own volumetric limit in mm³/s, 0 for none, where it
    /// sets one.
    pub object_flow: Option<f64>,
    /// How fast each nozzle cools and heats (`hotend_cooling_rate`,
    /// `hotend_heating_rate`), in degrees a second.
    pub nozzle_rates: [Vec<f64>; 2],
    /// The cooling the object sets.
    pub object_cooling: Option<ObjectCooling>,
    /// Whose brims are laid with these, where they are for what lies round
    /// objects with values of their own.
    pub object_round: Option<ObjectRound>,
    /// The same as fitted to a line's height `h` and width `w`, in mm:
    /// `a·h² + b·w² + c·h·w + d·h + e·w + f`, where the filament is to be
    /// held to that too (`filament_adaptive_volumetric_speed`,
    /// `volumetric_speed_coefficients`).
    pub volumetric_fit: Option<[f64; 6]>,
    /// The filament's own table in place of that fit
    /// (`filament_adaptive_flow_table`).
    pub flow_table: FlowTable,
    /// The fastest the filament is printed (`filament_max_print_speed`), in
    /// mm/s; endless where nothing is set.
    pub fastest: f64,

    pub retraction_length: f64,
    pub retraction_speed: f64,
    /// Zero means "same as retraction".
    pub deretraction_speed: f64,
    /// Filament pushed back over and above what was pulled back, in mm,
    /// after a travel (`retract_restart_extra`) and after a change of
    /// filament (`retract_restart_extra_toolchange`); less where negative.
    pub retract_restart_extra: f64,
    pub retract_restart_extra_toolchange: f64,
    /// Travels shorter than this are made without retracting.
    pub retraction_minimum_travel: f64,
    pub z_hop: f64,
    /// Added to every height the nozzle is sent to: the printer's
    /// `z_offset` and this filament's `filament_z_offset`. The print
    /// takes the first printing filament's (GCode.cpp `_do_export`,
    /// "fold the first printing filament's Z offset into the job's").
    pub z_offset: f64,
    pub lift: Lift,
    /// Steepness of a ramped lift, in degrees.
    pub travel_slope: f64,
    /// The nozzle is only lifted between these heights; zero for no limit.
    pub retract_lift_above: f64,
    pub retract_lift_below: f64,
    /// After which surfaces it is lifted at all (`retract_lift_enforce`).
    pub lift_over: LiftOver,
    pub retract_when_changing_layer: bool,
    /// After retracting, drag the nozzle back over what it just printed.
    pub wipe: bool,
    pub wipe_distance: f64,
    /// Shares of the retraction made before and after the wipe; the rest
    /// happens during it.
    pub retract_before_wipe: f64,
    pub retract_after_wipe: f64,
    /// Absent to wipe at the speed of the line just printed.
    pub wipe_speed: Option<f64>,
    /// The speed and the length of the wipe before a change of filament,
    /// in place of the usual ones (`prime_tower_wipe_speed`,
    /// `prime_tower_wipe_distance`; none where they are 0; GCode.cpp
    /// `toolchange_wipe_speed`, `toolchange_wipe_distance`).
    pub change_wipe_speed: Option<f64>,
    pub change_wipe_distance: Option<f64>,
    /// The printer can put the speed override set on its screen aside and
    /// take it up again (`M220 B`, `M220 R`): Marlin does, and Snapmaker's
    /// U1 (WipeTower2.cpp `speed_override_backup`, `is_snapmaker_u1`). What
    /// a change of filament lays on the prime tower is then laid at the
    /// speeds it was worked out for.
    pub speed_backup: bool,
    /// A move contoured in height is slowed as it is made thinner
    /// (`zaa_speed_scaling`, `contour.rs`).
    pub contour_speed: bool,
    /// A wall loop ends with a small move in toward the part before the
    /// nozzle leaves it (`wipe_on_loops`, `wipe.rs`).
    pub wipe_on_loops: bool,
    /// An outer wall is come at from a little way inside the part, and
    /// the filament fed forward again there
    /// (`wipe_before_external_loop`).
    pub wipe_before_external_loop: bool,
    /// The nozzle is wiped after an outer wall over the walls behind it,
    /// this far in from the wall, in mm or as a percentage of the wall's
    /// width (`wipe_inward`, `wipe_inward_distance`); none where it is
    /// wiped along the wall.
    pub wipe_inward: Option<FloatOrPercent>,
    /// How many walls a part is set to have (`wall_loops`).
    pub wall_loops: usize,

    pub nozzle_diameter: f64,
    pub seam: Seam,
    /// Each inner wall starts a little further round than the wall
    /// outside it, so the seams do not lie one behind another
    /// (`staggered_inner_seams`).
    pub staggered_inner_seams: bool,
    /// Whether seams are kept off overhangs wherever the wall has a place
    /// that is not one (`seam_placement_away_from_overhangs`): a setting of
    /// Bambu Studio's which the reference does not have.
    pub seam_off_overhangs: bool,
    /// How far short of its start a wall loop stops, in mm.
    pub seam_gap: f64,
    /// Which wall loops are joined on a slope instead, and how.
    pub scarf: Scarf,
    /// Curves are cut into segments that stray no further than this, in mm.
    pub resolution: f64,
    /// Whether stretches of a path that lie on a circle are written as
    /// arcs, `G2` and `G3` (`enable_arc_fitting`), within `resolution`
    /// of the path. Never in spiral vase mode, as in the reference
    /// (LayerRegion.cpp `simplify_path`).
    pub arc_fitting: bool,
    /// The bed's extent in mm: min x, min y, max x, max y.
    pub bed: Option<[f64; 4]>,
    /// The corners of `printable_area`, and the box round
    /// `bed_exclude_area` where it has three corners or more.
    pub bed_outline: Vec<[f64; 2]>,
    pub bed_exclusions: Vec<[f64; 4]>,
    /// How tall a print the printer takes (`printable_height`); 0 for no
    /// limit.
    pub printable_height: f64,
    /// How far the head reaches round the nozzle, which a copy printed
    /// before is kept clear of object by object
    /// (`extruder_clearance_radius`; on a Bambu Lab printer
    /// `extruder_clearance_max_radius`).
    pub head_clearance: f64,
    /// The ground the prime tower takes, brim included
    /// (`edge_tower::Tower::footprint`): min x, min y, max x, max y in mm.
    /// Set by the pipeline; none for no tower.
    pub tower_footprint: Option<[f64; 4]>,
    /// Bambu Lab's tower: the ground its mesh stands on as the reference
    /// works it out, which the timelapse photo's spot is kept clear of
    /// (`timelapse`); else [`Self::tower_footprint`] is.
    pub tower_mesh_bottom: Option<[f64; 4]>,
    /// How wide the body of a tower that is there for the time its loops
    /// take is the way it is narrowest (`edge_tower::Tower::body`), in mm:
    /// the wait over it goes to and fro on that. None for the head to stand.
    pub tower_body: Option<f64>,
    /// Where the nozzle goes round on its way into the prime tower
    /// (`edge_tower::Tower::envelope`): min x, min y, max x, max y in mm.
    /// Set by the pipeline; none for no tower, Bambu Lab's tower, or a
    /// wall without gaps.
    pub tower_envelope: Option<[f64; 4]>,
    /// How far the tower is turned about its corner, in radians, and where
    /// along the way its rows run then the middle of it is, in mm from the
    /// bed's origin (`wipe_tower_rotation_angle`); none where it stands
    /// square to the bed.
    pub tower_turned: Option<(f64, f64)>,
    /// The last filament unloaded over the prime tower once the print is
    /// done (`edge_tower::FinalPurge`); set by the pipeline.
    pub final_purge: Option<FinalPurge>,
    /// Every filament primed along the front of the bed before the first
    /// layer; set by the pipeline.
    pub priming: Option<crate::Priming>,

    pub filament_diameter: f64,
    pub filament_flow_ratio: f64,
    pub print_flow_ratio: f64,
    /// Further shares of the plastic for particular kinds of line
    /// (GCode.cpp `_extrude`).
    pub top_solid_infill_flow_ratio: f64,
    pub bottom_solid_infill_flow_ratio: f64,
    pub internal_bridge_flow: f64,
    pub brim_flow_ratio: f64,
    /// The curve short lines of solid fill are thinned by, where the
    /// profile asks (`small_area_infill_flow_compensation`).
    pub small_area: Option<SmallArea>,
    /// In g/cm³, when the filament profile gives one.
    pub filament_density: Option<f64>,
    /// The sparse infill's pattern where it is one that makes a printer
    /// vibrate (`vibration.rs`).
    pub short_turns: Option<crate::ShortTurns>,
    /// What a kilogram of the filament costs (`filament_cost`); 0 for not
    /// said.
    pub filament_cost: f64,
    /// Whether the file says what its filament costs: the prices in its
    /// settings and the costs in its closing notes (Print.cpp
    /// `set_gcode_filament_prices`). See [`PrintSettings::without_prices`].
    pub prices: bool,

    pub nozzle_temperature: f64,
    pub nozzle_temperature_initial_layer: f64,
    /// Where a nozzle the first layer is too thin for lays its first lines as
    /// a slab on the bed: the layer's top, in mm, that slab is laid on. Up to
    /// it the filament prints as on the first layer (GCode.cpp
    /// `m_bed_slab_top_z`); 0 for one that has the first layer alone.
    pub first_phase: f64,
    /// Absent when the settings name no bed type this engine knows.
    pub bed_temperature: Option<f64>,
    pub bed_temperature_initial_layer: Option<f64>,

    pub wall_order: WallOrder,
    pub wall_direction: WallDirection,
    pub infill_first: bool,
    /// With `infill_first`, on the layer on the bed too, whose walls go
    /// first otherwise.
    pub first_layer_infill_first: bool,
    /// Skip retraction on moves between fill lines that stay inside the walls.
    pub reduce_infill_retraction: bool,
    /// The tool the start G-code probes the bed with, counting from 0, where
    /// the printer names one it has (GCode.cpp
    /// `resolve_bed_leveling_extruder`); none for the first that prints.
    pub bed_leveling_tool: Option<usize>,
    /// Travel goes round the inside of the walls where a straight move
    /// would cross them (`reduce_crossing_wall`), unless the way round is
    /// longer than the straight move by more than `max_travel_detour`
    /// (`max_travel_detour_distance`; none for any length).
    pub reduce_crossing_wall: bool,
    pub max_travel_detour: Option<Detour>,
    /// Part cooling fan, as percentages: the speed on layers that take
    /// `fan_cooling_layer_time` seconds or longer, and the speed on layers
    /// as short as `slow_down_layer_time`. Between the two it is scaled.
    pub fan_min_speed: f64,
    pub fan_max_speed: f64,
    pub fan_cooling_layer_time: f64,
    pub slow_down_layer_time: f64,
    /// The fan stays off for this many layers at the start.
    pub close_fan_the_first_x_layers: usize,
    /// The layer the fan reaches full speed on, ramping up; zero for no ramp.
    pub full_fan_speed_layer: usize,
    /// On layers long enough to need no cooling, keep the fan at its
    /// minimum instead of stopping it.
    pub reduce_fan_stop_start_freq: bool,
    /// Slow layers shorter than `slow_down_layer_time` down to that long,
    /// though no line goes below `slow_down_min_speed`.
    pub slow_down_for_layer_cooling: bool,
    pub slow_down_min_speed: f64,
    pub dont_slow_down_outer_wall: bool,
    /// The speed of the walls round a circle the auto circle
    /// compensation resized, in mm/s: the filament's
    /// `circle_compensation_speed`, the speed its compensation was
    /// measured at. Zero leaves them at the walls' own speeds.
    pub circle_compensation_speed: f64,
    /// The printer's auxiliary fans, the standard one first; none where it
    /// has none (`auxiliary_fan`).
    pub auxiliary_fans: Vec<crate::AuxiliaryFan>,
    /// How many seconds ahead of an overhang the part fan is raised for it
    /// (`pre_start_fan_time`): 0 where `fan_speedup_time` moves every rise.
    pub pre_start_fan_time: f64,
    /// The filament is changed by hand (`manual_filament_change`).
    pub manual_filament_change: bool,
    /// The least the part fan is run at where it runs at all, as `M106 S`
    /// takes it (`part_cooling_fan_min_pwm`, in percent; 0 for none).
    pub part_fan_floor: u8,
    /// The tools' part fans by Klipper's name for each, in the order they
    /// are told, and whether it is this tool's (`tool_part_fan_name`):
    /// empty where the tools have one fan between them, or the firmware
    /// sees to it.
    pub tool_part_fans: Vec<(String, bool)>,
    /// One tool for everything, or a copy laid by a second head
    /// (`print_mode`); none for "Multi".
    pub print_mode: Option<crate::print_mode::ModePrint>,
    /// Whether this filament has the chamber heated to its
    /// `chamber_temperature`, in °C, before the start G-code and the heater
    /// put off at the end (GCode.cpp `_do_export`; the print takes the
    /// hottest of its filaments' once any of them asks).
    pub activate_chamber_temp_control: bool,
    pub chamber_temperature: f64,
    /// Whether the printer can heat its chamber at all
    /// (`support_chamber_temp_control`).
    pub chamber_controlled: bool,
    /// The part fan told early and kick-started (`fan_speedup_time`,
    /// `fan_speedup_overhangs`, `fan_kickstart`), where asked.
    pub fan_timing: Option<FanTiming>,
    /// How quickly the volume laid a second may change
    /// (`max_volumetric_extrusion_rate_slope`), where asked; without arcs
    /// then, which could not be cut up.
    pub rate_smoothing: Option<RateSmoothing>,
    /// How far apart the times of neighbouring layers may be
    /// (`layer_time_speed_smoothing`), where asked; not in spiral vase mode.
    pub layer_times: Option<LayerTimes>,
    /// Every layer brought to one time instead (`consistent_layer_time`,
    /// `even.rs`), where asked; not in spiral vase mode nor printing object
    /// by object.
    pub even: Option<ConsistentLayerTime>,
    /// How far this filament's nozzle cools in a long wait of that; never on
    /// a Bambu Lab printer, as in the reference.
    pub wait_dip: Option<crate::even::WaitDip>,
    /// Speed of the skirt; zero for the usual speeds.
    pub skirt_speed: f64,
    /// Speeds of a support's sparse body and of its dense top.
    pub support_speed: f64,
    pub support_interface_speed: f64,
    /// The fastest a nozzle lays plastic on the prime tower.
    pub wipe_tower_max_purge_speed: f64,

    /// Accelerations in mm/s²; zero means "leave it as it is".
    pub default_acceleration: f64,
    /// What the prime tower is laid at above the first layer
    /// (`prime_tower_acceleration`), rounded; 0 for the default one.
    pub prime_tower_acceleration: f64,
    pub outer_wall_acceleration: f64,
    /// What an outer wall goes at where it slows down for an overhang and
    /// speeds up again (`overhang_ramp_acceleration`); none where it is no
    /// lower than the wall's own.
    pub overhang_ramp: Option<OverhangRamp>,
    pub inner_wall_acceleration: f64,
    pub initial_layer_acceleration: f64,
    /// What travel goes at on the first layer where that is set apart
    /// from the first layer's own: Bambu Studio's
    /// `initial_layer_travel_acceleration`, or failing that
    /// `first_layer_travel_acceleration`, which may be a share of
    /// `travel_acceleration` (GCode.cpp
    /// `first_layer_travel_acceleration_override`); 0 for neither.
    pub first_layer_travel_acceleration: f64,
    pub top_surface_acceleration: f64,
    /// Fill accelerations may be a percentage of the default.
    pub sparse_infill_acceleration: FloatOrPercent,
    pub internal_solid_infill_acceleration: FloatOrPercent,
    pub travel_acceleration: f64,
    /// Klipper also takes a deceleration limit, as a share of the acceleration.
    pub accel_to_decel_factor: Option<f64>,
    pub klipper: bool,
    /// How the printer is told an acceleration, by its firmware
    /// (GCodeWriter.cpp `set_acceleration_internal`).
    pub acceleration_form: AccelerationForm,
    /// What a printing and a travel acceleration are held to, 0 for no
    /// limit (GCodeWriter.cpp `apply_print_config`, `m_max_acceleration`
    /// and `m_max_travel_acceleration`; see [`acceleration_limits`]).
    pub max_print_acceleration: f64,
    pub max_travel_acceleration: f64,
    /// The jerk each kind of move is set to, where the process sets a
    /// default jerk (`default_jerk` above 0); none otherwise.
    pub jerks: Option<Jerks>,
    /// `M205 J` told on the first layer: the process's junction deviation
    /// held to the machine's, on Marlin 2 with both above 0 (GCode.cpp
    /// `process_layer`, GCodeWriter.cpp `set_junction_deviation`).
    pub junction_deviation: Option<(f64, f64)>,
    /// RepRapFirmware's or Sprinter's G-code (`gcode_flavor` `reprapfirmware`
    /// or `reprap`), which sets pressure advance with `M572`.
    pub reprap: bool,
    /// The pressure advance a filament is pushed out with when it is rammed
    /// on the prime tower, where the printer is to change it for that
    /// (`enable_change_pressure_when_wiping`, `ramming_pressure_advance_value`).
    pub ram_advance: Option<f64>,
    /// The extruder motor is given more current while filaments are swapped
    /// over the prime tower on one nozzle (`high_current_on_filament_swap`).
    pub swap_current: bool,
    /// What the machine can do, for timing the print; none without a
    /// printer profile.
    pub limits: Option<edge_time::Limits>,

    pub pressure_advance: Option<f64>,
    /// Another for each speed, flow and acceleration
    /// (`adaptive_pressure_advance`); none with the filament's off.
    pub adaptive_advance: Option<crate::AdaptiveAdvance>,
    /// A part slowed as it grows taller (`enable_height_slowdown`), where
    /// asked.
    pub height_slowdown: Option<crate::HeightSlowdown>,

    /// The printer's and filament's own G-code, as templates. Without a
    /// start template a generic preamble is written instead.
    pub machine_start_gcode: Option<String>,
    pub machine_end_gcode: Option<String>,
    pub before_layer_change_gcode: Option<String>,
    pub layer_change_gcode: Option<String>,
    /// Written between two objects printed one after the other
    /// (`printing_by_object_gcode`, GCode.cpp `_do_export`).
    pub printing_by_object_gcode: Option<String>,
    pub filament_start_gcode: Option<String>,
    pub filament_end_gcode: Option<String>,
    /// The printer's own G-code for swapping tools.
    pub change_filament_gcode: Option<String>,
    /// How far a filament is pulled back when its tool is put away.
    pub retract_length_toolchange: f64,
    /// For PVA where rack hotends count as extruders: the printer's own
    /// `retract_length_toolchange` and `retract_restart_extra_toolchange`,
    /// which it is changed with in a hotend it shares
    /// ([`crate::two_nozzles::Paths`]).
    pub change_in_shared_hotend: Option<[f64; 2]>,
    /// The firmware pulls the filament back and gives it back by itself
    /// (`use_firmware_retraction`): the two commands for it.
    pub firmware_retraction: Option<[&'static str; 2]>,
    /// Whether the printer has more tools than heads and picks the head of
    /// each at its change (the U1 with multiACE; PrintConfig.cpp
    /// `has_virtual_tools`): only the tool in use is ever given a
    /// temperature, as another's could go to the head that prints.
    pub any_head: bool,
    /// What a tool waiting its turn is cooled by, when the profile keeps
    /// idle nozzles from oozing (0: not cooled, only switched off once it
    /// is not needed again); and how long before its turn it is heated
    /// again, in seconds.
    pub standby_temperature_delta: Option<f64>,
    /// The filament's own temperature for its tool while it waits, in
    /// place of the delta, when the profile keeps idle nozzles from oozing
    /// (`idle_temperature`; 0, the default, for none).
    pub idle_temperature: Option<f64>,
    pub preheat_time: f64,
    /// What is added to the temperature it is then heated to
    /// (`delta_temperature`).
    pub preheat_delta: f64,
    /// In how many steps, at even times over `preheat_time`, it is told
    /// (`preheat_steps`), at least one.
    pub preheat_steps: usize,
    /// The tool cooled over the prime tower before it is put away
    /// (`enable_pre_heating`; [`crate::tower_cool`]).
    pub tower_cooling: Option<crate::tower_cool::TowerCooling>,
    /// A Prusa XL (`printer_notes`; PrintConfig.cpp `is_XL_printer`), told
    /// to preheat with `M104.1` and how long it has.
    pub xl: bool,
    /// Whether the tool's temperature is waited for after a change.
    pub tool_change_temperature_wait: bool,
    /// One nozzle takes every filament in turn
    /// (`single_extruder_multi_material`): a change sets the new
    /// filament's temperature without waiting for it, and only where the
    /// reference's tower or tool change does (WipeTower2.cpp
    /// `toolchange_Unload`, GCode.cpp `set_extruder`).
    pub single_nozzle: bool,
    /// A tool that is not rammed is taken over the prime tower before it
    /// is changed (`tool_change_on_wipe_tower`); otherwise, on a printer
    /// of a nozzle for each filament, it is changed where it is, except
    /// first thing on a layer (GCode.cpp `append_tcr2`,
    /// `should_travel_to_tower`).
    pub change_on_tower: bool,
    /// The nozzle is lifted on its way to the reference's own prime tower
    /// however near it is, and the filament pulled back
    /// (`z_hop_when_prime`; GCode.cpp `append_tcr2`).
    pub hop_to_tower: bool,
    /// A new tool's temperature is waited for beside the prime tower, not
    /// at the change (`wait_for_temp_on_wipe_tower`; WipeTower2.cpp
    /// `wait_for_temp_enabled`): never with one nozzle for all, nor on
    /// Bambu's tower.
    pub wait_at_tower: bool,
    /// An Elegoo printer, whose `M6211` changes filament and purges
    /// (`printer_model`).
    pub elegoo: bool,
    /// Whether a prime tower is printed (`enable_prime_tower`).
    pub prime_tower: bool,
    /// The printer gets the reference's Bambu Lab tower (WipeTower.cpp):
    /// a Bambu Lab printer, or `wipe_tower_type` `type1`.
    pub bambu_tower: bool,
    /// A Bambu Lab printer (`printer_model`, or failing that the preset's
    /// name, starting "Bambu Lab"), which the reference writes its file
    /// for in Bambu Studio's form (Print.hpp `is_BBL_printer`, set by the
    /// command line's `is_bbl_vendor_preset`): the tags its firmware reads
    /// (`; FEATURE:`, `; CHANGE_LAYER`), the objects labelled for skipping,
    /// the settings block at the top.
    pub bambu: bool,
    /// How the file labels each copy so the printer can cancel it
    /// (GCode.cpp `m_enable_exclude_object`): on a Bambu Lab printer
    /// always, elsewhere where `exclude_object` is on, in the commands of
    /// the printer's firmware. None where nothing is labelled.
    pub labels: Option<Labelling>,
    /// Whether each copy is named in comments where it starts and stops
    /// (`gcode_label_objects`), whether or not it is labelled for
    /// cancelling (GCode.cpp `process_layer`).
    pub label_comments: bool,
    /// Whether the file counts the filament up instead of saying what each
    /// line feeds (`use_relative_e_distances` off): `absolute.rs`.
    pub absolute_e: bool,
    /// Whether a travel off an outer wall pulls the filament back however
    /// short it is (`retract_after_outer_wall`).
    pub retract_after_outer_wall: bool,
    /// The printer's, the filament's and the process's own G-code for a
    /// change from one kind of line to another, in the order they are run
    /// (`change_extrusion_role_gcode` and its two companions).
    pub role_gcode: [Option<String>; 3],
    /// Lines of the printer's put ahead of everything else in the file
    /// (`file_start_gcode`).
    pub file_start_gcode: Option<String>,
    /// Whether the file says how far through the print is (`M73`), and
    /// whether it lists the settings it was made with (`disable_m73`,
    /// `gcode_skip_config_block`).
    pub progress: bool,
    pub config_block: bool,
    /// Whether the copies on a layer are printed as the project lists
    /// them, not nearest first (`print_order` `as_obj_list`).
    pub listed_order: bool,
    /// Where each tool's nozzle sits off the first's, in mm
    /// (`extruder_offset`): every position written is taken back by it
    /// (GCode.cpp `point_to_gcode`). Bambu Lab's P1 and X1 have 0x2.
    pub extruder_offset: [f64; 2],
    /// What the reference works out of the whole plate for the templates.
    pub plate: Plate,
    /// The machine's limits as the file tells a Marlin or RepRapFirmware
    /// printer them before its start G-code (`emit_machine_limits_to_gcode`;
    /// GCode.cpp `print_machine_envelope`): `M201`, `M203`, `M204`, `M205`.
    pub machine_envelope: Option<String>,
    /// What turns power-loss recovery on from the second layer and off at
    /// the end (`enable_power_loss_recovery` `enable` or `disable`;
    /// GCodeWriter.cpp `enable_power_loss_recovery`): Bambu Lab's
    /// `M1003`, Marlin 2's `M413`. None leaves it to the printer.
    pub power_loss_recovery: Option<(&'static str, &'static str)>,
    /// A Bambu Lab printer scans the first layer before the second
    /// (`scan_first_layer`, `M976 S1 P1`).
    pub scan_first_layer: bool,
    /// The printer's timelapse G-code and where in a layer it goes
    /// (`time_lapse_gcode`; GCode.cpp `process_layer`).
    pub time_lapse: Option<(String, Timelapse)>,
    /// The idle nozzle's pre-cooling and pre-heating of a Bambu Lab printer
    /// of two nozzles, or of a rack whose hotends count as extruders
    /// (`enable_pre_heating`; GCode/PreCoolingInjector.cpp):
    /// done where the plate's filaments are grouped onto its nozzles.
    pub pre_heating: Option<crate::pre_heating::PreHeating>,
    /// How many tools the printer has.
    pub tools: usize,
    /// What is flushed going from filament i to filament j, in mm³
    /// (`flush_volumes_matrix` at `i * n + j`, n filaments), times
    /// `flush_multiplier`; empty where nothing is said of it.
    pub flush_volumes: Vec<f64>,
    /// The head of every tool where multiACE is told how much to flush
    /// (`multiace_purge_from_flush_volumes`); empty elsewhere.
    pub ace_heads: Vec<usize>,
    /// How much of a filament the nozzle holds, in mm³, which the next one
    /// pushes out (`nozzle_volume`, one figure for the printer: its first).
    pub nozzle_volume: f64,
    /// How much filament a Bambu Lab printer's filament change pushes out
    /// to detect it, in mm (`grab_length`, the first extruder's: one
    /// nozzle); the flush counts it (Print.cpp `_make_wipe_tower`).
    pub grab_length: f64,
    /// `grab_length` of every extruder; on a printer of two nozzles the new
    /// filament's extruder's counts (Print.cpp `_make_wipe_tower`).
    pub grab_lengths: Vec<f64>,
    /// What Bambu's tower interface features (`enable_tower_interface_features`,
    /// on printers of more than one nozzle only) tell a change onto this
    /// filament on a contact layer of the tower.
    pub tower_interface: TowerInterface,
    /// The tower's wall is left open where purges come in
    /// (`wipe_tower_wall_gap`); a change on the tower keeps the head clear
    /// of it on its way back (`wipe_avoid_perimeter`).
    pub tower_wall_gap: bool,
    /// How many filaments the project is set up with, used or not.
    pub filaments: usize,
    /// Every setting, by name, for the templates to refer to.
    pub variables: Variables,
    /// Every setting as the file's settings block lists it, in order.
    /// Printers and their hosts read the material, nozzle and
    /// temperatures from there.
    pub config: Vec<(String, String)>,
    /// The nozzles' sizes and kinds, listed after the settings where they
    /// differ in size or the printer asks for them
    /// (`physical_nozzle_properties`).
    pub physical_nozzles: Option<String>,
    /// When the file is made, as `2026-11-10 at 07:21:37`, for its first
    /// lines; none leaves the time out.
    pub produced_at: Option<String>,
    /// Objects of their own layer heights are printed on one layer, or the
    /// prime tower's layers without a change are laid as one: each line's
    /// height is said where it changes, as the reference says it
    /// (GCode.cpp `_extrude`, the Height tag), not only the layer's.
    pub own_heights: bool,
    /// Some lines are laid thinner or thicker than their layer, in passes of
    /// one mixed filament's filaments or as infill laid for several layers at
    /// once: each line's height is said where it changes, as with
    /// `own_heights`, and nothing else goes by it.
    pub line_heights: bool,
    /// A calibration print's change from layer to layer (`calib.rs`);
    /// none for any other print.
    pub calibration: Option<crate::calib::Calibration>,
    /// Spiral vase mode (`spiral_mode`): how its spiral is laid; none
    /// with it off.
    pub spiral: Option<crate::spiral_vase::Spiral>,

    /// What this filament asks of the printer's exhaust fan
    /// (`activate_air_filtration`), in percent: during the print
    /// (`during_print_exhaust_fan_speed`, where
    /// `activate_air_filtration_during_print`) and once it is done
    /// (`complete_print_exhaust_fan_speed`, where
    /// `activate_air_filtration_on_completion`); none where it asks
    /// nothing ([`exhaust_fan`]).
    pub exhaust_fan: [Option<i64>; 2],

    /// Settings present in the input that export does not honour yet, each
    /// with what is done instead.
    pub unsupported: Vec<String>,
}

/// What a wall over air is as wide as, before the bridge's share of
/// plastic thins it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverAirWidth {
    /// Walls of changing width (`wall_generator` arachne): each keeps the
    /// width it has there (PerimeterGenerator.cpp `traverse_extrusions`,
    /// `append_overhang`). Classic walls are all as wide as the inner ones
    /// (LayerRegion.cpp `make_perimeters`, `overhang_flow`), and so are a
    /// vase's, which are classic whatever is set.
    pub own: bool,
    /// `inner_wall_line_width` and `line_width`, for a layer with no inner
    /// wall to go by, as every layer of a vase.
    pub inner_wall: FloatOrPercent,
    pub general: FloatOrPercent,
}

impl Default for OverAirWidth {
    fn default() -> Self {
        Self {
            own: true,
            inner_wall: FloatOrPercent::Value(0.0),
            general: FloatOrPercent::Value(0.0),
        }
    }
}

impl OverAirWidth {
    fn from_settings(settings: &Settings) -> Result<Self, ConfigError> {
        let width = |key: &str| -> Result<FloatOrPercent, ConfigError> {
            Ok(settings
                .float_or_percent(key)?
                .unwrap_or(FloatOrPercent::Value(0.0)))
        };
        Ok(Self {
            own: settings.text("wall_generator") != Some("classic"),
            inner_wall: width("inner_wall_line_width")?,
            general: width("line_width")?,
        })
    }
}

impl PrintSettings {
    /// What a wall laid with `flow` is laid with over air, given the inner
    /// walls' flow on the layer, if it has any, and whether it is a vase's.
    /// `slab` says that it is a wall of several layers laid as one, which
    /// is all that fills their height: it is laid as high as the slab, never
    /// as a round thread nor at a bridge's own width (LayerRegion.cpp
    /// `make_perimeters`, `overhang_flow`).
    pub(crate) fn over_air_flow(
        &self,
        flow: &Flow,
        inner: Option<Flow>,
        vase: bool,
        slab: bool,
    ) -> Result<Flow, FlowError> {
        let widths = self.over_air;
        if widths.own && !vase && !self.thick_bridges && !slab {
            // A line no wider than it is tall is left as it is.
            return Ok(if flow.width > flow.height {
                flow.bridging(self.bridge_flow, false)
            } else {
                *flow
            });
        }
        let base = match inner {
            Some(inner) => inner,
            None => Flow::from_widths(
                &LineWidths {
                    line_width: widths.general,
                    initial_layer_line_width: FloatOrPercent::Value(0.0),
                    nozzle_diameter: flow.nozzle_diameter,
                },
                widths.inner_wall,
                Flow::auto_width(flow.nozzle_diameter),
                flow.height,
                false,
            )?,
        };
        if slab {
            return Ok(base.bridging(self.bridge_flow, false));
        }
        base.bridging_sized(self.bridge_flow, self.thick_bridges, self.bridge_line_width)
    }
}

impl Default for PrintSettings {
    fn default() -> Self {
        Self {
            outer_wall_speed: 60.0,
            inner_wall_speed: 60.0,
            sparse_infill_speed: 100.0,
            internal_solid_infill_speed: 100.0,
            top_surface_speed: 100.0,
            ironing_speed: 20.0,
            support_ironing_speed: 0.0,
            ironing_fan_speed: None,
            internal_bridge_fan_speed: None,
            initial_layer_fan_speed: None,
            support_interface_fan_speed: None,
            bridge_speed: 25.0,
            gap_infill_speed: 30.0,
            detect_overhang_wall: true,
            unsupported_wall_last: false,
            enable_overhang_speed: true,
            overhang_speeds: [FloatOrPercent::Value(0.0); 4],
            unsupported_speed: None,
            curve_speed: None,
            resonance_avoidance: None,
            fine_detail: None,
            slowdown_for_curled_perimeters: false,
            overhang_shadow: None,
            over_support_surfaces: false,
            over_support_flow: 1.0,
            over_support_speed: 0.0,
            bridges_left_out: 0.0,
            overhang_fan: Some(OverhangFan {
                speed: 100.0,
                at: Some(0.05),
            }),
            bridge_flow: 1.0,
            thick_bridges: false,
            bridge_line_width: None,
            over_air: OverAirWidth::default(),
            bridge_acceleration: FloatOrPercent::Percent(50.0),
            internal_bridge_speed: FloatOrPercent::Percent(150.0),
            wave_bridge_speed: FloatOrPercent::Value(7.0),
            small_perimeter_threshold: 0.0,
            small_perimeter_speed: FloatOrPercent::Percent(50.0),
            small_support_perimeter_threshold: 0.0,
            small_support_perimeter_speed: FloatOrPercent::Percent(50.0),
            initial_layer_speed: 30.0,
            initial_layer_infill_speed: 60.0,
            slow_down_layers: 0,
            over_raft: Vec::new(),
            own_layers: Vec::new(),
            travel_speed: 120.0,
            z_speed: 120.0,
            spiral_speed: None,
            z_limit: None,
            first_layer_travel_speed: 120.0,
            first_layer_z_speed: 120.0,
            filament_max_volumetric_speed: 0.0,
            object_own: false,
            object_travels: false,
            object_advance: None,
            object_nozzle: None,
            object_flow: None,
            nozzle_rates: Default::default(),
            object_cooling: None,
            object_round: None,
            volumetric_fit: None,
            flow_table: FlowTable::default(),
            fastest: f64::INFINITY,
            retraction_length: 0.8,
            retraction_speed: 30.0,
            deretraction_speed: 0.0,
            retract_restart_extra: 0.0,
            retract_restart_extra_toolchange: 0.0,
            retraction_minimum_travel: 2.0,
            z_hop: 0.4,
            z_offset: 0.0,
            lift: Lift::Slope,
            travel_slope: 3.0,
            retract_lift_above: 0.0,
            retract_lift_below: 0.0,
            lift_over: LiftOver::All,
            retract_when_changing_layer: false,
            wipe: false,
            wipe_distance: 1.0,
            retract_before_wipe: 1.0,
            retract_after_wipe: 0.0,
            wipe_speed: None,
            change_wipe_speed: None,
            change_wipe_distance: None,
            speed_backup: false,
            contour_speed: true,
            wipe_on_loops: false,
            wipe_before_external_loop: false,
            wipe_inward: None,
            wall_loops: 2,
            nozzle_diameter: 0.4,
            seam: Seam::Aligned,
            staggered_inner_seams: false,
            seam_off_overhangs: false,
            seam_gap: 0.04,
            scarf: Scarf::default(),
            resolution: 0.01,
            arc_fitting: false,
            bed: None,
            bed_outline: Vec::new(),
            bed_exclusions: Vec::new(),
            printable_height: 0.0,
            head_clearance: 0.0,
            tower_footprint: None,
            tower_mesh_bottom: None,
            tower_body: None,
            tower_envelope: None,
            tower_turned: None,
            final_purge: None,
            priming: None,
            filament_diameter: 1.75,
            filament_flow_ratio: 1.0,
            print_flow_ratio: 1.0,
            top_solid_infill_flow_ratio: 1.0,
            bottom_solid_infill_flow_ratio: 1.0,
            internal_bridge_flow: 1.0,
            brim_flow_ratio: 1.0,
            small_area: None,
            filament_density: None,
            short_turns: None,
            filament_cost: 0.0,
            prices: true,
            nozzle_temperature: 200.0,
            nozzle_temperature_initial_layer: 200.0,
            first_phase: 0.0,
            bed_temperature: None,
            bed_temperature_initial_layer: None,
            wall_order: WallOrder::InnerOuter,
            wall_direction: WallDirection::Auto,
            infill_first: false,
            first_layer_infill_first: false,
            reduce_infill_retraction: false,
            bed_leveling_tool: None,
            reduce_crossing_wall: false,
            max_travel_detour: None,
            fan_min_speed: 20.0,
            fan_max_speed: 100.0,
            fan_cooling_layer_time: 60.0,
            slow_down_layer_time: 5.0,
            close_fan_the_first_x_layers: 1,
            full_fan_speed_layer: 0,
            reduce_fan_stop_start_freq: false,
            slow_down_for_layer_cooling: true,
            slow_down_min_speed: 10.0,
            dont_slow_down_outer_wall: false,
            circle_compensation_speed: 200.0,
            auxiliary_fans: Vec::new(),
            pre_start_fan_time: 0.0,
            manual_filament_change: false,
            part_fan_floor: 0,
            tool_part_fans: Vec::new(),
            print_mode: None,
            activate_chamber_temp_control: false,
            chamber_temperature: 0.0,
            chamber_controlled: true,
            fan_timing: None,
            rate_smoothing: None,
            layer_times: None,
            even: None,
            wait_dip: None,
            skirt_speed: 50.0,
            support_speed: 80.0,
            support_interface_speed: 80.0,
            wipe_tower_max_purge_speed: 90.0,
            default_acceleration: 0.0,
            prime_tower_acceleration: 0.0,
            outer_wall_acceleration: 0.0,
            overhang_ramp: None,
            inner_wall_acceleration: 0.0,
            initial_layer_acceleration: 0.0,
            first_layer_travel_acceleration: 0.0,
            top_surface_acceleration: 0.0,
            sparse_infill_acceleration: FloatOrPercent::Percent(100.0),
            internal_solid_infill_acceleration: FloatOrPercent::Percent(100.0),
            travel_acceleration: 0.0,
            accel_to_decel_factor: None,
            klipper: false,
            acceleration_form: AccelerationForm::Single,
            max_print_acceleration: 0.0,
            max_travel_acceleration: 0.0,
            jerks: None,
            junction_deviation: None,
            reprap: false,
            // The reference's: on, at 0.
            ram_advance: Some(0.0),
            swap_current: false,
            limits: None,
            pressure_advance: None,
            adaptive_advance: None,
            height_slowdown: None,
            machine_start_gcode: None,
            machine_end_gcode: None,
            before_layer_change_gcode: None,
            layer_change_gcode: None,
            printing_by_object_gcode: None,
            filament_start_gcode: None,
            filament_end_gcode: None,
            change_filament_gcode: None,
            retract_length_toolchange: 10.0,
            change_in_shared_hotend: None,
            firmware_retraction: None,
            any_head: false,
            standby_temperature_delta: None,
            idle_temperature: None,
            preheat_time: 30.0,
            preheat_delta: 0.0,
            preheat_steps: 1,
            tower_cooling: None,
            xl: false,
            tool_change_temperature_wait: true,
            single_nozzle: true,
            change_on_tower: false,
            hop_to_tower: true,
            wait_at_tower: false,
            elegoo: false,
            prime_tower: false,
            bambu_tower: false,
            bambu: false,
            labels: None,
            label_comments: true,
            absolute_e: false,
            retract_after_outer_wall: false,
            role_gcode: [None, None, None],
            file_start_gcode: None,
            progress: true,
            config_block: true,
            listed_order: false,
            extruder_offset: [0.0, 0.0],
            plate: Plate::default(),
            machine_envelope: None,
            power_loss_recovery: None,
            scan_first_layer: false,
            time_lapse: None,
            pre_heating: None,
            tools: 1,
            flush_volumes: Vec::new(),
            ace_heads: Vec::new(),
            nozzle_volume: 0.0,
            grab_length: 0.0,
            grab_lengths: Vec::new(),
            tower_interface: TowerInterface {
                purge_volume: 20.0,
                ..TowerInterface::default()
            },
            tower_wall_gap: true,
            filaments: 1,
            variables: variables(&Settings::default(), 0, None, None, None, None),
            config: Vec::new(),
            physical_nozzles: None,
            produced_at: None,
            own_heights: false,
            line_heights: false,
            calibration: None,
            spiral: None,
            exhaust_fan: [None, None],
            unsupported: Vec::new(),
        }
    }
}

/// A filament's own overhang and bridge speeds, in mm/s; 0 leaves the
/// wall, or the bridge, at its own.
struct OwnOverhangs {
    enabled: bool,
    speeds: [f64; 4],
    unsupported: f64,
    bridge: f64,
}

/// The six numbers of a volumetric speed fit; none where there are more or
/// fewer, one is no number, or all are 0, which is no fit (PrintConfig.cpp
/// `parse_volumetric_speed_coefficients`).
pub(crate) fn volumetric_fit(text: &str) -> Option<[f64; 6]> {
    let numbers: Vec<f64> = (text.split_whitespace())
        .map(|word| word.parse().ok().filter(|number: &f64| number.is_finite()))
        .collect::<Option<_>>()?;
    let fit: [f64; 6] = numbers.try_into().ok()?;
    fit.iter().any(|number| *number != 0.0).then_some(fit)
}

/// What a fit says of a line of this height and width, in mm³/s.
pub(crate) fn fitted([a, b, c, d, e, f]: [f64; 6], h: f64, w: f64) -> f64 {
    a * h * h + b * w * w + c * h * w + d * h + e * w + f
}

/// The fastest a filament's own settings let a line of `area` mm² go on a
/// layer of this height, in mm/s, beside its volumetric speed: what it is
/// printed at at most, and what its table lets it flow
/// (`filament_max_print_speed`, `filament_adaptive_flow_table`).
pub fn own_speed_limit(settings: &Settings, filament: usize, area: f64, height: f64) -> f64 {
    let text = |key: &str| {
        let texts = settings.texts(key)?;
        texts.get(filament).or(texts.first())
    };
    let number = |key: &str| text(key)?.trim().parse::<f64>().ok();
    let most = number("filament_max_print_speed").filter(|speed| *speed > 0.0);
    let table = (text("filament_adaptive_flow_table"))
        .filter(|_| number("filament_adaptive_volumetric_speed").is_some_and(|on| on != 0.0))
        .and_then(|text| FlowTable::read(text).at(height))
        .map(|flow| flow / area);
    [most, table]
        .into_iter()
        .flatten()
        .fold(f64::INFINITY, f64::min)
}

impl PrintSettings {
    /// The most the hot end can melt for a line of this height and width,
    /// in mm³/s, 0 for no limit (PrintConfig.hpp
    /// `adaptive_max_volumetric_speed`). A fit that comes to nothing or
    /// less is a bad one, and is left aside.
    pub(crate) fn most_melted(&self, flow: &Flow) -> f64 {
        let most = self.filament_max_volumetric_speed;
        if self.flow_table.at(flow.height).is_some() {
            return self.melted_at(flow.height);
        }
        let Some(fit) = self.volumetric_fit else {
            return most;
        };
        let fitted = fitted(fit, flow.height, flow.width);
        if fitted.is_nan() || fitted <= 0.0 {
            most
        } else if most > 0.0 {
            most.min(fitted)
        } else {
            fitted
        }
    }

    /// The same for a layer of this height as far as the filament's table
    /// goes, which knows no widths.
    pub(crate) fn melted_at(&self, height: f64) -> f64 {
        let most = self.filament_max_volumetric_speed;
        match self.flow_table.at(height) {
            Some(table) if most > 0.0 => most.min(table),
            Some(table) => table,
            None => most,
        }
    }

    /// How the printer is told a pressure advance.
    pub(crate) fn advance_firmware(&self) -> crate::AdvanceFirmware {
        use crate::AdvanceFirmware as Firmware;
        if self.bambu {
            Firmware::Bambu
        } else if self.klipper {
            Firmware::Klipper
        } else if self.reprap {
            Firmware::RepRapFirmware
        } else {
            Firmware::Marlin
        }
    }

    /// Whether lines are slowed over edges expected to have curled up.
    pub(crate) fn slows_over_curls(&self) -> bool {
        self.enable_overhang_speed && self.slowdown_for_curled_perimeters
    }

    /// Reads what is present; anything absent keeps its default. Lists are
    /// per extruder or filament and the first entry is used.
    pub fn from_settings(settings: &Settings) -> Result<Self, ConfigError> {
        Self::for_filament(settings, 0)
    }

    /// The settings for printing with one filament, counting from 0.
    /// Lists are per filament or per tool, and that filament's entry is
    /// used, or the last entry of a list too short to have one.
    ///
    /// A process setting listed per flow mode or per extruder and nozzle
    /// variant is not one of those: `edge_config::variants::process_entry`
    /// says which of its entries the filament reads.
    pub fn for_filament(settings: &Settings, index: usize) -> Result<Self, ConfigError> {
        Self::for_filament_from(settings, index, None)
    }

    /// [`Self::fine_detail`] of these settings. The narrowest line is of the
    /// printer's `smallest` nozzle, whichever lays it (GCode.cpp `_extrude`,
    /// `min_physical_nozzle_diameter`), as it is where the walls are made;
    /// none takes the smallest the settings list.
    pub fn fine_detail_of(
        settings: &Settings,
        smallest: Option<f64>,
    ) -> Result<Option<(f64, f64)>, ConfigError> {
        let speed = settings.float("fine_detail_speed")?.unwrap_or(50.0);
        let usual = match settings.float_or_percent("min_bead_width")? {
            Some(FloatOrPercent::Percent(share) | FloatOrPercent::Value(share)) => share,
            None => 85.0,
        };
        let nozzles = settings.floats("nozzle_diameter")?.unwrap_or_default();
        let smallest = smallest
            .or(nozzles.into_iter().flatten().reduce(f64::min))
            .unwrap_or(Self::default().nozzle_diameter);
        let on = !matches!(settings.text("fine_detail"), None | Some("off"));
        Ok((on && speed > 0.0).then_some((usual * 0.01 * smallest, speed)))
    }

    /// A Bambu Lab printer, by its model or its preset's name.
    pub fn is_bambu(settings: &Settings) -> bool {
        (settings
            .text("printer_model")
            .filter(|model| !model.is_empty()))
        .or(settings.text("printer_settings_id"))
        .is_some_and(|name| name.starts_with("Bambu Lab"))
    }

    /// The same for a filament that prints from a nozzle of `nozzle` mm,
    /// where that is known: on a printer of two nozzles a filament's own
    /// entry of `nozzle_diameter` is not its nozzle's, which `filament_map`
    /// names.
    pub fn for_filament_from(
        settings: &Settings,
        index: usize,
        nozzle: Option<f64>,
    ) -> Result<Self, ConfigError> {
        // The file lists the settings whole.
        let whole = settings;
        let listed = edge_config::variants::process_for(settings, index);
        // Its own retraction settings in the place of the printer's; the
        // templates are given every filament's (`variables`).
        let own = edge_config::filaments::with_own_retraction(&listed, index);
        let settings = &*own;
        let defaults = Self::default();
        let first = |key: &str| -> Result<Option<f64>, ConfigError> {
            Ok(settings
                .floats(key)?
                .and_then(|values| values.get(index).or(values.first()).copied().flatten()))
        };
        // The machine's limits are listed for its normal and quiet modes,
        // not per filament.
        let limit = |key: &str| -> Result<Option<f64>, ConfigError> {
            Ok(settings
                .floats(key)?
                .and_then(|values| values.first().copied().flatten()))
        };
        let number = |key: &str, default: f64| first(key).map(|found| found.unwrap_or(default));
        // A template is the setting's text; for per-filament ones, the first
        // filament's. An empty one is the same as none.
        let template = |key: &str| -> Option<String> {
            settings
                .texts(key)
                .and_then(|texts| texts.get(index).or(texts.first()))
                .filter(|text| !text.trim().is_empty())
                .map(|text| unescaped(text))
        };
        let mut unsupported = Vec::new();
        unsupported.extend(crate::bambu_vars::fixed_note(settings));

        let wall_order = match settings
            .texts("wall_sequence")
            .and_then(|v| v.first())
            .map(String::as_str)
        {
            None | Some("inner wall/outer wall") => WallOrder::InnerOuter,
            Some("outer wall/inner wall") => WallOrder::OuterInner,
            Some("inner-outer-inner wall") => WallOrder::InnerOuterInner,
            Some(other) => {
                unsupported.push(format!(
                    "wall_sequence \"{other}\": inner wall first is used"
                ));
                WallOrder::InnerOuter
            }
        };
        let wall_direction = match settings.text("wall_direction") {
            None | Some("auto") => WallDirection::Auto,
            Some("ccw") => WallDirection::CounterClockwise,
            Some("cw") => WallDirection::Clockwise,
            Some(other) => {
                return Err(ConfigError::BadValue {
                    key: "wall_direction".into(),
                    found: other.to_owned(),
                    expected: "auto, ccw or cw",
                });
            }
        };
        let first_text = |key: &str| settings.texts(key).and_then(|v| v.get(index).or(v.first()));
        let lift = match first_text("z_hop_types").map(String::as_str) {
            None | Some("Slope Lift") => Lift::Slope,
            Some("Normal Lift") => Lift::Normal,
            Some("Spiral Lift") => Lift::Spiral,
            Some("Auto Lift") => Lift::Auto,
            Some(other) => {
                unsupported.push(format!("z_hop_types \"{other}\": a ramped lift is used"));
                Lift::Slope
            }
        };
        let seam = match settings.text("seam_position") {
            None => Seam::Aligned,
            Some(name) => Seam::named(name).unwrap_or_else(|| {
                unsupported.push(format!("seam_position \"{name}\": aligned seams are used"));
                Seam::Aligned
            }),
        };
        let lift_over = match first_text("retract_lift_enforce").map(String::as_str) {
            None | Some("All Surfaces") => LiftOver::All,
            Some("Top Only") => LiftOver::Top,
            Some("Bottom Only") => LiftOver::Bottom,
            Some("Top and Bottom") => LiftOver::TopAndBottom,
            Some(other) => {
                unsupported.push(format!(
                    "retract_lift_enforce \"{other}\": the nozzle lifts over every surface"
                ));
                LiftOver::All
            }
        };
        if settings.flag("exclude_object")?.unwrap_or(false) && labelling(settings)?.is_none() {
            unsupported.push(format!(
                "exclude_object: the firmware (gcode_flavor \"{}\") has no command for it, so objects are not labelled for cancelling",
                settings.text("gcode_flavor").unwrap_or("marlin")
            ));
        }
        let scarf = Scarf::read(settings, index, &mut unsupported)?;
        // A share written as a percentage, such as "100%".
        let share = |key: &str, default: f64| -> Result<f64, ConfigError> {
            match first_text(key) {
                None => Ok(default),
                Some(text) => text
                    .trim()
                    .trim_end_matches('%')
                    .parse::<f64>()
                    .map(|percent| percent / 100.0)
                    .map_err(|_| ConfigError::BadValue {
                        key: key.into(),
                        found: text.clone(),
                        expected: "a percentage",
                    }),
            }
        };
        let flag = |key: &str, default: bool| -> Result<bool, ConfigError> {
            Ok(match first_text(key).map(String::as_str) {
                None => default,
                Some("1" | "true") => true,
                Some("0" | "false") => false,
                Some(other) => {
                    return Err(ConfigError::BadValue {
                        key: key.into(),
                        found: other.into(),
                        expected: "0 or 1",
                    });
                }
            })
        };
        let sets_advance = flag("enable_pressure_advance", false)?;
        let adaptive_advance = if sets_advance && flag("adaptive_pressure_advance", false)? {
            let measured = first_text("adaptive_pressure_advance_model")
                .map(|text| unescaped(text))
                .unwrap_or_default();
            let model = crate::AdvanceModel::read(&measured)
                .map_err(|wrong| {
                    unsupported.push(format!(
                        "adaptive_pressure_advance_model: {wrong}; the filament's one pressure advance is used"
                    ));
                })
                .ok();
            Some(crate::AdaptiveAdvance {
                model,
                bridges: number("adaptive_pressure_advance_bridges", 0.0)?,
                within: flag("adaptive_pressure_advance_overhangs", false)?,
            })
        } else {
            None
        };
        // This filament's entry of a list of numbers that may each be a
        // percentage.
        let listed_share =
            |key: &str, default: FloatOrPercent| -> Result<FloatOrPercent, ConfigError> {
                let Some(text) = first_text(key) else {
                    return Ok(default);
                };
                let bad = || ConfigError::BadValue {
                    key: key.into(),
                    found: text.clone(),
                    expected: "a number or a percentage",
                };
                let text = text.trim();
                match text.strip_suffix('%') {
                    Some(percent) => percent.trim().parse().map(FloatOrPercent::Percent),
                    None => text.parse().map(FloatOrPercent::Value),
                }
                .map_err(|_| bad())
            };
        let nozzle_diameter = match nozzle {
            Some(size) => size,
            None => number("nozzle_diameter", defaults.nozzle_diameter)?,
        };
        let close_fan = number(
            "close_fan_the_first_x_layers",
            defaults.close_fan_the_first_x_layers as f64,
        )?
        .max(0.0) as usize;
        let travel_speed = number("travel_speed", defaults.travel_speed)?;
        // The first layer's travel speed, a speed or a share of
        // `travel_speed` (GCodeWriter.cpp `active_travel_speed`); nothing is
        // no speed at all.
        let first_travel =
            listed_share("initial_layer_travel_speed", FloatOrPercent::Percent(100.0))?
                .resolve(travel_speed);
        let first_travel = if first_travel > 0.0 {
            first_travel
        } else {
            travel_speed
        };
        // Moves up and down go as fast as the others where they have no
        // speed of their own (`z_travel_speed`).
        let z_wanted = first("travel_speed_z")?.filter(|speed| *speed > 0.0);
        let z_limit = limit("machine_max_speed_z")?.filter(|limit| *limit > 0.0);
        let z_speed =
            |travel: f64| (z_wanted.unwrap_or(travel)).min(z_limit.unwrap_or(f64::INFINITY));
        // The bed is the box around the corners of `printable_area`, each "XxY".
        let bed = settings.texts("printable_area").and_then(|corners| {
            let mut extent: Option<[f64; 4]> = None;
            for corner in corners {
                let (x, y) = corner.split_once('x')?;
                let (x, y): (f64, f64) = (x.trim().parse().ok()?, y.trim().parse().ok()?);
                let [min_x, min_y, max_x, max_y] = extent.unwrap_or([x, y, x, y]);
                extent = Some([min_x.min(x), min_y.min(y), max_x.max(x), max_y.max(y)]);
            }
            extent
        });

        let corners = |key: &str| -> Vec<[f64; 2]> {
            (settings.texts(key).unwrap_or_default().iter())
                .flat_map(|item| item.split(','))
                .filter_map(|corner| {
                    let (x, y) = corner.split_once('x')?;
                    Some([x.trim().parse().ok()?, y.trim().parse().ok()?])
                })
                .collect()
        };
        let bed_outline = corners("printable_area");
        let excluded = corners("bed_exclude_area");
        let bed_exclusions: Vec<[f64; 4]> = (excluded.len() >= 3)
            .then(|| {
                (excluded.iter()).fold(
                    [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
                    |[a, b, c, d], [x, y]| [a.min(*x), b.min(*y), c.max(*x), d.max(*y)],
                )
            })
            .into_iter()
            .collect();
        // The bed temperature lives under a key named after the plate in use
        // (PrintConfig.hpp `get_bed_temp_key`, `get_bed_temp_1st_layer_key`).
        // The reference falls back to the High Temp Plate's keys for a plate
        // without its own ("Default Plate"), to avoid a null pointer
        // (GCode.cpp `_do_export`, `get_bed_temperature`); not followed: such
        // a plate is listed below and gets no bed temperature.
        let bed_key = match settings.text("curr_bed_type") {
            Some("Cool Plate") => Some("cool_plate_temp"),
            Some("Engineering Plate") => Some("eng_plate_temp"),
            Some("High Temp Plate") => Some("hot_plate_temp"),
            Some("Textured PEI Plate") => Some("textured_plate_temp"),
            Some("Textured Cool Plate") => Some("textured_cool_plate_temp"),
            Some("Graphic Effect Plate") => Some("graphic_effect_plate_temp"),
            Some("Supertack Plate") => Some("supertack_plate_temp"),
            Some(other) => {
                unsupported.push(format!(
                    "curr_bed_type \"{other}\": no bed temperature is set"
                ));
                None
            }
            None => None,
        };
        let (bed_temperature, bed_temperature_initial_layer) = match bed_key {
            Some(key) => (first(key)?, first(&format!("{key}_initial_layer"))?),
            None => (None, None),
        };

        let part_fan_floor = crate::cooling::pwm(
            number("part_cooling_fan_min_pwm", 0.0)?
                .round()
                .clamp(0.0, 100.0),
        );
        let bambu = Self::is_bambu(settings);
        // Idle tools kept cooler, on a printer with a nozzle for each
        // filament: not on one nozzle, nor on any Bambu Lab printer, whose
        // own firmware cools the nozzle it leaves (Print.hpp
        // `ooze_prevention_unsupported`, aceRage/EdgeSlicer#1487).
        let ooze_prevention = settings.flag("ooze_prevention")? == Some(true)
            && !bambu
            && !settings
                .flag("single_extruder_multi_material")?
                .unwrap_or(defaults.single_nozzle);
        // GCode.cpp `_do_export`, `SlicingChamberNoControl`.
        if flag("activate_chamber_temp_control", false)?
            && first("chamber_temperature")?.is_some_and(|heat| heat > 0.0)
            && !flag("support_chamber_temp_control", true)?
        {
            unsupported.push(
                "activate_chamber_temp_control: this printer cannot control its chamber's temperature, so no command for it is written"
                    .into(),
            );
        }
        // LayerTimeSpeedSmoothingFilter.cpp, its constructor.
        let layer_times = match settings.text("layer_time_speed_smoothing") {
            _ if flag("spiral_mode", false)? => None,
            Some("speed_up_exclude_outer") => Some(LayerTimeMode::SpeedUpExcludeOuter),
            Some("speed_up_all") => Some(LayerTimeMode::SpeedUpAll),
            Some("slow_down") => Some(LayerTimeMode::SlowDown {
                outer: settings.text("layer_time_speed_slowdown_scope") == Some("all"),
            }),
            _ => None,
        };
        let layer_times = match layer_times {
            Some(mode) => {
                let share = |key: &str, default: f64| -> Result<f64, ConfigError> {
                    Ok(match settings.float_or_percent(key)? {
                        Some(FloatOrPercent::Percent(value) | FloatOrPercent::Value(value)) => {
                            value / 100.0
                        }
                        None => default,
                    })
                };
                Some(LayerTimes {
                    mode,
                    variation: share("layer_time_speed_max_variation", 0.25)?,
                    speedup: share("layer_time_speed_max_speedup", 1.0)?,
                    slowdown: share("layer_time_speed_max_slowdown", 2.0)?,
                    increase: share("layer_time_speed_max_time_increase", 0.2)?,
                })
            }
            None => None,
        };
        // ConsistentLayerTime.cpp `consistent_layer_time_effective_target`:
        // off in spiral vase mode. Object by object, as with more filaments
        // than one, short layers only wait (`even::Waits`).
        let even = if flag("consistent_layer_time", false)? && !flag("spiral_mode", false)? {
            let share = |key: &str, default: f64| -> Result<f64, ConfigError> {
                Ok(match settings.float_or_percent(key)? {
                    Some(FloatOrPercent::Percent(value) | FloatOrPercent::Value(value)) => {
                        value / 100.0
                    }
                    None => default,
                })
            };
            let number = |key: &str, default: f64| -> Result<f64, ConfigError> {
                Ok(settings.float(key)?.unwrap_or(default))
            };
            Some(ConsistentLayerTime {
                by_object: settings.text("print_sequence") == Some("by object"),
                target: settings
                    .float("consistent_layer_time_target")?
                    .filter(|target| *target > 0.0),
                tolerance: number("consistent_layer_time_tolerance", 2.0)?,
                start_layer: number("consistent_layer_time_start_layer", 2.0)?.max(1.0) as usize,
                speedup: share("consistent_layer_time_max_speedup", 0.5)?,
                slowdown: share("consistent_layer_time_max_slowdown", 1.0)?,
                share: share("consistent_layer_time_auto_percentile", 0.9)?.clamp(0.01, 1.0),
                increase: share("consistent_layer_time_max_time_increase", 1.0)?,
                wait: match settings.text("consistent_layer_time_wait") {
                    Some("off") => Wait::Off,
                    Some("away") => Wait::Away,
                    None | Some("prime_tower") => Wait::PrimeTower,
                    Some(other) => {
                        return Err(ConfigError::BadValue {
                            key: "consistent_layer_time_wait".into(),
                            found: other.to_owned(),
                            expected: "off, prime_tower or away",
                        });
                    }
                },
                wait_retract: number("consistent_layer_time_wait_retract", 0.0)?.max(0.0),
                tower_min_speed: number("consistent_layer_time_tower_min_speed", 10.0)?.max(1.0),
            })
        } else {
            None
        };
        let adapts = first_text("filament_adaptive_volumetric_speed")
            .is_some_and(|text| text.trim() != "nil")
            && flag("filament_adaptive_volumetric_speed", false)?;
        // Both heads would have to cool for a copy, and nothing is known of
        // the second (GCode.cpp `consistent_layer_time_dip`).
        let print_mode = crate::print_mode::ModePrint::of(settings)?;
        let wait_dip = if even.is_some() && !bambu && print_mode.is_none() {
            let rate = |key: &str| -> Result<f64, ConfigError> {
                let rates = settings.floats(key)?.unwrap_or_default();
                Ok((rates.get(index).or(rates.first()).copied().flatten()).unwrap_or(0.0))
            };
            crate::even::WaitDip::of(
                number("nozzle_temperature", defaults.nozzle_temperature)?,
                settings.float("consistent_layer_time_dip")?.unwrap_or(0.0),
                number("nozzle_temperature_range_low", 190.0)?,
                (settings.float("consistent_layer_time_dip_min_wait")?).unwrap_or(30.0),
                [rate("hotend_cooling_rate")?, rate("hotend_heating_rate")?],
            )
        } else {
            None
        };
        // PressureEqualizer.cpp, its constructor.
        // A filament's own overhang speeds in place of the process's, all
        // of them at once (PrintConfig.cpp `filament_overhang_override`).
        // `nil` leaves a setting at its default.
        let given = |key: &str| {
            first_text(key)
                .filter(|text| text.trim() != "nil")
                .is_some()
        };
        let own_flag = |key: &str, default: bool| {
            if given(key) {
                flag(key, default)
            } else {
                Ok(default)
            }
        };
        let overhangs = if own_flag("override_process_overhang_speed", false)? {
            let speed = |key: &str, default: f64| -> Result<f64, ConfigError> {
                Ok(first(key)?.unwrap_or(default).clamp(0.0, f64::MAX))
            };
            Some(OwnOverhangs {
                enabled: own_flag("filament_enable_overhang_speed", true)?,
                speeds: [
                    speed("filament_overhang_1_4_speed", 0.0)?,
                    speed("filament_overhang_2_4_speed", 0.0)?,
                    speed("filament_overhang_3_4_speed", 0.0)?,
                    speed("filament_overhang_4_4_speed", 0.0)?,
                ],
                unsupported: speed("filament_overhang_totally_speed", 10.0)?,
                bridge: speed("filament_bridge_speed", 25.0)?,
            })
        } else {
            None
        };
        // The standard fan, and the optional one where it is driven by
        // itself or along with the standard one (PrintConfig.cpp
        // `collect_aux_fan_slots`).
        let auxiliary_fans = if flag("auxiliary_fan", false)? {
            let off_layers = match number("close_additional_fan_first_x_layers", -1.0)? {
                // As many layers as the part fan is kept off for
                // (PrintConfig.hpp `aux_fan_initial_layers`).
                layers if layers < 0.0 => number(
                    "close_fan_the_first_x_layers",
                    defaults.close_fan_the_first_x_layers as f64,
                )?
                .max(0.0),
                layers => layers,
            };
            let standard = crate::AuxiliaryFan {
                index: 2,
                speed: number("additional_cooling_fan_speed", 0.0)? as i32,
                first_speed: number("first_x_layer_fan_speed", 0.0)? as i32,
                first_layers: off_layers as i32,
                full_speed_layer: number("additional_fan_full_speed_layer", 0.0)? as i32,
            };
            let mut fans = vec![standard];
            if flag("aux_fan_independent_control", false)? {
                fans.push(crate::AuxiliaryFan {
                    index: 10,
                    speed: number("optional_cooling_fan_speed", 0.0)? as i32,
                    first_speed: number("first_x_layer_optional_fan_speed", 0.0)? as i32,
                    first_layers: number("close_optional_fan_first_x_layers", 1.0)? as i32,
                    full_speed_layer: number("optional_fan_full_speed_layer", 0.0)? as i32,
                });
            } else if flag("sync_auxiliary_fan_to_second_fan", false)? {
                fans.push(crate::AuxiliaryFan {
                    index: 10,
                    ..standard
                });
            }
            fans
        } else {
            Vec::new()
        };
        let height_slowdown = if flag("enable_height_slowdown", false)? {
            Some(crate::HeightSlowdown {
                start: number("slowdown_start_height", 0.0)?,
                end: number("slowdown_end_height", 400.0)?,
                speeds: [
                    number("slowdown_start_speed", 1000.0)?,
                    number("slowdown_end_speed", 1000.0)?,
                ],
                accelerations: [
                    number("slowdown_start_acc", 100_000.0)?,
                    number("slowdown_end_acc", 100_000.0)?,
                ],
            })
        } else {
            None
        };
        let slope = number("max_volumetric_extrusion_rate_slope", 0.0)?;
        let rate_smoothing = if slope > 0.0 {
            Some(RateSmoothing {
                slope,
                piece: number("max_volumetric_extrusion_rate_slope_segment_length", 3.0)?.max(0.1),
                outer_only: flag("extrusion_rate_smoothing_external_perimeter_only", false)?,
            })
        } else {
            None
        };
        Ok(Self {
            outer_wall_speed: number("outer_wall_speed", defaults.outer_wall_speed)?,
            inner_wall_speed: number("inner_wall_speed", defaults.inner_wall_speed)?,
            sparse_infill_speed: number("sparse_infill_speed", defaults.sparse_infill_speed)?,
            internal_solid_infill_speed: number(
                "internal_solid_infill_speed",
                defaults.internal_solid_infill_speed,
            )?,
            top_surface_speed: number("top_surface_speed", defaults.top_surface_speed)?,
            // "The active filament's ironing speed override wins when
            // set" (GCode.cpp `_extrude`); a filament the list has no
            // entry for keeps the process's speed, and does not borrow
            // another's (PrintConfig.hpp `ironing_filament_override`).
            ironing_speed: match settings
                .floats("filament_ironing_speed")?
                .and_then(|speeds| speeds.get(index).copied().flatten())
                .filter(|speed| *speed > 0.0)
            {
                Some(own) => own,
                None => number("ironing_speed", defaults.ironing_speed)?,
            },
            support_ironing_speed: number("support_ironing_speed", defaults.support_ironing_speed)?,
            ironing_fan_speed: first("ironing_fan_speed")?.filter(|speed| *speed >= 0.0),
            internal_bridge_fan_speed: first("internal_bridge_fan_speed")?
                .filter(|speed| *speed >= 0.0),
            initial_layer_fan_speed: first("initial_layer_fan_speed")?
                .filter(|speed| *speed >= 0.0 && close_fan == 0),
            support_interface_fan_speed: first("support_material_interface_fan_speed")?
                .filter(|speed| *speed >= 0.0),
            bridge_speed: match overhangs.as_ref().map(|own| own.bridge) {
                Some(own) if own >= 0.5 => own,
                _ => number("bridge_speed", defaults.bridge_speed)?,
            },
            gap_infill_speed: number("gap_infill_speed", defaults.gap_infill_speed)?,
            detect_overhang_wall: flag("detect_overhang_wall", defaults.detect_overhang_wall)?,
            unsupported_wall_last: flag("unsupported_wall_last", defaults.unsupported_wall_last)?,
            enable_overhang_speed: match &overhangs {
                Some(own) => own.enabled,
                None => flag("enable_overhang_speed", defaults.enable_overhang_speed)?,
            },
            unsupported_speed: (overhangs.as_ref())
                .map(|own| own.unsupported)
                .filter(|speed| *speed >= 0.5),
            // "with the filament's overhang override on, the process
            // slowdown has to be on as well for the process's speed".
            curve_speed: {
                let slows = flag("enable_overhang_speed", defaults.enable_overhang_speed)?
                    && overhangs.as_ref().is_none_or(|own| own.enabled);
                Some(listed_share(
                    "overhang_totally_speed",
                    FloatOrPercent::Value(0.0),
                )?)
                .filter(|speed| slows && speed.resolve(1.0) > 0.0)
            },
            fine_detail: Self::fine_detail_of(settings, None)?,
            resonance_avoidance: if flag("resonance_avoidance", false)? {
                Some((
                    number("min_resonance_avoidance_speed", 70.0)?,
                    number("max_resonance_avoidance_speed", 120.0)?,
                ))
            } else {
                None
            },
            overhang_speeds: match &overhangs {
                Some(own) => own.speeds.map(FloatOrPercent::Value),
                None => [
                    listed_share("overhang_1_4_speed", defaults.overhang_speeds[0])?,
                    listed_share("overhang_2_4_speed", defaults.overhang_speeds[1])?,
                    listed_share("overhang_3_4_speed", defaults.overhang_speeds[2])?,
                    listed_share("overhang_4_4_speed", defaults.overhang_speeds[3])?,
                ],
            },
            slowdown_for_curled_perimeters: flag("slowdown_for_curled_perimeters", false)?,
            over_support_surfaces: flag("over_support_surfaces", false)?,
            over_support_flow: number("over_support_flow", 1.0)?,
            over_support_speed: number("over_support_speed", 0.0)?,
            bridges_left_out: if settings.text("support_type") == Some("tree(auto)") {
                number("max_bridge_length", 10.0)?.max(0.0)
            } else {
                0.0
            },
            overhang_shadow: if flag("overhang_shadow_inner_wall", false)? {
                let percent = |key: &str, default: f64| -> Result<f64, ConfigError> {
                    Ok(match settings.float_or_percent(key)? {
                        Some(FloatOrPercent::Percent(value) | FloatOrPercent::Value(value)) => {
                            value
                        }
                        None => default,
                    })
                };
                Some((
                    percent("overhang_shadow_speed_ratio", 30.0)?,
                    percent("overhang_shadow_distance", 200.0)?,
                ))
            } else {
                None
            },
            overhang_fan: if flag("enable_overhang_bridge_fan", true)? {
                Some(OverhangFan {
                    speed: number("overhang_fan_speed", 100.0)?,
                    // How much of a line may hang over before the fan
                    // comes on, written as that share (GCode.cpp
                    // `overhang_fan_overlap_threshold`).
                    at: match first_text("overhang_fan_threshold").map(String::as_str) {
                        Some("0%") => None,
                        Some("10%") => Some(0.9),
                        Some("25%") => Some(0.75),
                        Some("50%") => Some(0.5),
                        Some("75%") => Some(0.25),
                        None | Some("95%") => Some(0.05),
                        Some(other) => {
                            return Err(ConfigError::BadValue {
                                key: "overhang_fan_threshold".into(),
                                found: other.into(),
                                expected: "0%, 10%, 25%, 50%, 75% or 95%",
                            });
                        }
                    },
                })
            } else {
                None
            },
            bridge_flow: number("bridge_flow", defaults.bridge_flow)?,
            thick_bridges: flag("thick_bridges", defaults.thick_bridges)?,
            bridge_line_width: edge_extrusion::bridge_line_width(
                settings,
                edge_extrusion::Feature::InnerWall,
            )?,
            over_air: OverAirWidth::from_settings(settings)?,
            bridge_acceleration: listed_share("bridge_acceleration", defaults.bridge_acceleration)?,
            internal_bridge_speed: listed_share(
                "internal_bridge_speed",
                defaults.internal_bridge_speed,
            )?,
            wave_bridge_speed: listed_share("wave_bridge_speed", defaults.wave_bridge_speed)?,
            small_perimeter_threshold: number(
                "small_perimeter_threshold",
                defaults.small_perimeter_threshold,
            )?,
            small_perimeter_speed: listed_share(
                "small_perimeter_speed",
                defaults.small_perimeter_speed,
            )?,
            small_support_perimeter_threshold: number("small_support_perimeter_threshold", 0.0)?,
            small_support_perimeter_speed: listed_share(
                "small_support_perimeter_speed",
                defaults.small_support_perimeter_speed,
            )?,
            initial_layer_speed: number("initial_layer_speed", defaults.initial_layer_speed)?,
            slow_down_layers: number("slow_down_layers", 0.0)?.max(0.0) as usize,
            over_raft: Vec::new(),
            own_layers: Vec::new(),
            initial_layer_infill_speed: number(
                "initial_layer_infill_speed",
                defaults.initial_layer_infill_speed,
            )?,
            travel_speed,
            spiral_speed: first("travel_speed_z")?.filter(|speed| *speed > 0.0),
            z_limit: limit("machine_max_speed_z")?.filter(|limit| *limit > 0.0),
            z_speed: z_speed(travel_speed),
            first_layer_travel_speed: first_travel,
            first_layer_z_speed: z_speed(first_travel),
            object_own: false,
            object_travels: false,
            object_advance: None,
            object_nozzle: None,
            object_flow: None,
            nozzle_rates: {
                let rates = |key: &str| -> Result<Vec<f64>, ConfigError> {
                    Ok((settings.floats(key)?.unwrap_or_default().into_iter())
                        .map(|rate| rate.unwrap_or(0.0))
                        .collect())
                };
                [rates("hotend_cooling_rate")?, rates("hotend_heating_rate")?]
            },
            object_cooling: None,
            object_round: None,
            filament_max_volumetric_speed: number(
                "filament_max_volumetric_speed",
                defaults.filament_max_volumetric_speed,
            )?,
            volumetric_fit: first_text("volumetric_speed_coefficients")
                .filter(|_| adapts)
                .and_then(|text| volumetric_fit(text)),
            flow_table: first_text("filament_adaptive_flow_table")
                .filter(|_| adapts)
                .map(|text| FlowTable::read(text))
                .unwrap_or_default(),
            fastest: first("filament_max_print_speed")?
                .filter(|speed| *speed > 0.0)
                .unwrap_or(f64::INFINITY),
            retraction_length: number("retraction_length", defaults.retraction_length)?,
            retraction_speed: number("retraction_speed", defaults.retraction_speed)?,
            deretraction_speed: number("deretraction_speed", defaults.deretraction_speed)?,
            retract_restart_extra: number("retract_restart_extra", 0.0)?,
            retract_restart_extra_toolchange: number("retract_restart_extra_toolchange", 0.0)?,
            retraction_minimum_travel: number(
                "retraction_minimum_travel",
                defaults.retraction_minimum_travel,
            )?,
            z_hop: number("z_hop", defaults.z_hop)?,
            z_offset: number("z_offset", 0.0)? + number("filament_z_offset", 0.0)?,
            lift,
            height_slowdown,
            travel_slope: number("travel_slope", defaults.travel_slope)?,
            retract_lift_above: number("retract_lift_above", 0.0)?,
            retract_lift_below: number("retract_lift_below", 0.0)?,
            lift_over,
            retract_when_changing_layer: flag(
                "retract_when_changing_layer",
                defaults.retract_when_changing_layer,
            )?,
            wipe: flag("wipe", defaults.wipe)?,
            // A filament's own wipe distance over the printer's
            // (PrintApply.cpp `print_config_diffs`, `filament_wipe_distance`).
            wipe_distance: number("wipe_distance", defaults.wipe_distance)?,
            retract_before_wipe: share("retract_before_wipe", defaults.retract_before_wipe)?
                .clamp(0.0, 1.0),
            retract_after_wipe: share("retract_after_wipe", defaults.retract_after_wipe)?
                .clamp(0.0, 1.0),
            speed_backup: speed_backup(settings),
            contour_speed: flag("zaa_speed_scaling", defaults.contour_speed)?,
            change_wipe_speed: settings
                .float("prime_tower_wipe_speed")?
                .filter(|speed| *speed > 0.0),
            change_wipe_distance: settings
                .float("prime_tower_wipe_distance")?
                .filter(|distance| *distance > 0.0),
            wipe_speed: if flag("role_based_wipe_speed", true)? {
                None
            } else {
                // The reference never wipes slower than 10 mm/s.
                Some(
                    settings
                        .float_or_percent("wipe_speed")?
                        .unwrap_or(FloatOrPercent::Percent(80.0))
                        .resolve(travel_speed)
                        .max(10.0),
                )
            },
            wipe_on_loops: flag("wipe_on_loops", defaults.wipe_on_loops)?,
            wipe_before_external_loop: flag(
                "wipe_before_external_loop",
                defaults.wipe_before_external_loop,
            )?,
            // PrintConfig.cpp: half the outer wall's width unless set.
            wipe_inward: if flag("wipe_inward", false)? {
                Some(
                    settings
                        .float_or_percent("wipe_inward_distance")?
                        .unwrap_or(FloatOrPercent::Percent(50.0)),
                )
            } else {
                None
            },
            wall_loops: settings
                .integer("wall_loops")?
                .map_or(defaults.wall_loops, |count| count.max(0) as usize),
            nozzle_diameter,
            seam,
            staggered_inner_seams: flag("staggered_inner_seams", false)?,
            seam_off_overhangs: flag("seam_placement_away_from_overhangs", false)?,
            seam_gap: settings
                .float_or_percent("seam_gap")?
                .unwrap_or(FloatOrPercent::Percent(10.0))
                .resolve(nozzle_diameter)
                .max(0.0),
            scarf,
            resolution: number("resolution", defaults.resolution)?,
            arc_fitting: flag("enable_arc_fitting", defaults.arc_fitting)?
                && !flag("spiral_mode", false)?
                && rate_smoothing.is_none(),
            // GCode.cpp `_do_export` (`SpiralVase`, `set_max_xy_smoothing`
            // over the nozzle's diameter) and PrintConfig.cpp.
            spiral: if flag("spiral_mode", false)? {
                Some(crate::spiral_vase::Spiral {
                    smooth: flag("spiral_mode_smooth", false)?,
                    max_xy_smoothing: settings
                        .float_or_percent("spiral_mode_max_xy_smoothing")?
                        .unwrap_or(FloatOrPercent::Percent(200.0))
                        .resolve(nozzle_diameter),
                    starting_flow_ratio: number("spiral_starting_flow_ratio", 0.0)?,
                    finishing_flow_ratio: number("spiral_finishing_flow_ratio", 0.0)?,
                })
            } else {
                None
            },
            bed,
            bed_outline,
            bed_exclusions,
            printable_height: settings.float("printable_height")?.unwrap_or(0.0),
            head_clearance: {
                // PrintConfig.cpp `sequential_clearance_radius`.
                let bambu = (settings.text("printer_model"))
                    .is_some_and(|model| model.starts_with("Bambu Lab"));
                let widest = settings
                    .float("extruder_clearance_max_radius")?
                    .filter(|radius| bambu && *radius > 0.0);
                match widest {
                    Some(radius) => radius,
                    None => settings.float("extruder_clearance_radius")?.unwrap_or(0.0),
                }
            },
            tower_footprint: None,
            tower_mesh_bottom: None,
            tower_body: None,
            tower_envelope: None,
            tower_turned: None,
            final_purge: None,
            priming: None,
            filament_diameter: number("filament_diameter", defaults.filament_diameter)?,
            filament_flow_ratio: number("filament_flow_ratio", defaults.filament_flow_ratio)?,
            print_flow_ratio: number("print_flow_ratio", defaults.print_flow_ratio)?,
            top_solid_infill_flow_ratio: number("top_solid_infill_flow_ratio", 1.0)?,
            bottom_solid_infill_flow_ratio: number("bottom_solid_infill_flow_ratio", 1.0)?,
            internal_bridge_flow: number("internal_bridge_flow", 1.0)?,
            brim_flow_ratio: number("brim_flow_ratio", 1.0)?,
            small_area: SmallArea::read(settings)?,
            filament_density: first("filament_density")?.filter(|density| *density > 0.0),
            short_turns: crate::ShortTurns::of(settings.text("sparse_infill_pattern")),
            filament_cost: number("filament_cost", 0.0)?,
            prices: true,
            nozzle_temperature: number("nozzle_temperature", defaults.nozzle_temperature)?,
            first_phase: 0.0,
            nozzle_temperature_initial_layer: number(
                "nozzle_temperature_initial_layer",
                defaults.nozzle_temperature_initial_layer,
            )?,
            bed_temperature,
            bed_temperature_initial_layer,
            wall_order,
            wall_direction,
            infill_first: settings
                .flag("is_infill_first")?
                .unwrap_or(defaults.infill_first),
            first_layer_infill_first: settings
                .flag("first_layer_infill_first")?
                .unwrap_or(defaults.first_layer_infill_first),
            // Only with sparse fill to shelter in, as in the reference.
            bed_leveling_tool: settings
                .float("bed_leveling_tool")?
                .filter(|tool| {
                    let tools = settings.texts("nozzle_diameter").map_or(1, <[String]>::len);
                    (1.0..=tools as f64).contains(tool)
                })
                .map(|tool| tool as usize - 1),
            // "Auto" goes by how much the filament sticks to the nozzle's
            // metal (PrintConfig.hpp `reduce_infill_retraction_applies`).
            reduce_infill_retraction: match settings.text("reduce_infill_retraction_mode") {
                None => defaults.reduce_infill_retraction,
                Some("Enabled") => true,
                Some("Disabled") => false,
                Some("Auto") => settings
                    .texts("filament_metal_stickiness")
                    .and_then(|texts| texts.get(index).or(texts.first()))
                    .is_none_or(|sticks| matches!(sticks.as_str(), "" | "None" | "Low")),
                Some(other) => {
                    return Err(ConfigError::BadValue {
                        key: "reduce_infill_retraction_mode".to_owned(),
                        found: other.to_owned(),
                        expected: "Disabled, Auto or Enabled",
                    });
                }
            } && settings
                .float_or_percent("sparse_infill_density")?
                .is_none_or(|density| density.resolve(100.0) > 0.0),
            reduce_crossing_wall: settings
                .flag("reduce_crossing_wall")?
                .unwrap_or(defaults.reduce_crossing_wall),
            // Nought, as a length or a share, is no limit.
            max_travel_detour: match settings.float_or_percent("max_travel_detour_distance")? {
                Some(FloatOrPercent::Value(mm)) if mm > 0.0 => Some(Detour::Length(mm)),
                Some(FloatOrPercent::Percent(share)) if share > 0.0 => Some(Detour::Percent(share)),
                _ => defaults.max_travel_detour,
            },
            fan_min_speed: number("fan_min_speed", defaults.fan_min_speed)?,
            fan_max_speed: number("fan_max_speed", defaults.fan_max_speed)?,
            fan_cooling_layer_time: number(
                "fan_cooling_layer_time",
                defaults.fan_cooling_layer_time,
            )?,
            slow_down_layer_time: number("slow_down_layer_time", defaults.slow_down_layer_time)?,
            close_fan_the_first_x_layers: number(
                "close_fan_the_first_x_layers",
                defaults.close_fan_the_first_x_layers as f64,
            )?
            .max(0.0) as usize,
            full_fan_speed_layer: number("full_fan_speed_layer", 0.0)?.max(0.0) as usize,
            reduce_fan_stop_start_freq: flag(
                "reduce_fan_stop_start_freq",
                defaults.reduce_fan_stop_start_freq,
            )?,
            slow_down_for_layer_cooling: flag(
                "slow_down_for_layer_cooling",
                defaults.slow_down_for_layer_cooling,
            )?,
            slow_down_min_speed: number("slow_down_min_speed", defaults.slow_down_min_speed)?,
            dont_slow_down_outer_wall: flag("dont_slow_down_outer_wall", false)?,
            circle_compensation_speed: number(
                "circle_compensation_speed",
                defaults.circle_compensation_speed,
            )?
            .max(0.0),
            auxiliary_fans,
            pre_start_fan_time: if number("fan_speedup_time", 0.0)? == 0.0 {
                number("pre_start_fan_time", 0.0)?
            } else {
                0.0
            },
            manual_filament_change: flag("manual_filament_change", false)?,
            part_fan_floor,
            // One tool alone has nothing to hand over (CoolingBuffer.cpp).
            tool_part_fans: match print_mode {
                Some(_) => Vec::new(),
                None => tool_part_fans(settings, index),
            },
            print_mode,
            activate_chamber_temp_control: flag("activate_chamber_temp_control", false)?,
            chamber_temperature: number("chamber_temperature", 0.0)?,
            chamber_controlled: flag("support_chamber_temp_control", true)?,
            fan_timing: FanTiming::of(
                number("fan_speedup_time", 0.0)?,
                flag("fan_speedup_overhangs", true)?,
                number("fan_kickstart", 0.0)?,
            )
            .map(|timing| timing.with_floor(part_fan_floor)),
            rate_smoothing,
            layer_times,
            even,
            wait_dip,
            skirt_speed: number("skirt_speed", defaults.skirt_speed)?,
            support_speed: number("support_speed", defaults.support_speed)?,
            support_interface_speed: number(
                "support_interface_speed",
                defaults.support_interface_speed,
            )?,
            wipe_tower_max_purge_speed: number(
                "wipe_tower_max_purge_speed",
                defaults.wipe_tower_max_purge_speed,
            )?,
            default_acceleration: number("default_acceleration", 0.0)?,
            prime_tower_acceleration: (number("prime_tower_acceleration", 0.0)? + 0.5).floor(),
            outer_wall_acceleration: number("outer_wall_acceleration", 0.0)?,
            overhang_ramp: overhang_ramp(
                settings,
                &number,
                &listed_share,
                [defaults.bridge_acceleration, FloatOrPercent::Value(0.0)],
            )?,
            inner_wall_acceleration: number("inner_wall_acceleration", 0.0)?,
            initial_layer_acceleration: number("initial_layer_acceleration", 0.0)?,
            first_layer_travel_acceleration: match number("initial_layer_travel_acceleration", 0.0)?
            {
                bambu if bambu > 0.0 => bambu,
                _ => match settings.float_or_percent("first_layer_travel_acceleration")? {
                    Some(FloatOrPercent::Value(value)) => value,
                    Some(FloatOrPercent::Percent(percent)) => {
                        percent / 100.0 * number("travel_acceleration", 0.0)?
                    }
                    None => 0.0,
                },
            },
            top_surface_acceleration: number("top_surface_acceleration", 0.0)?,
            sparse_infill_acceleration: settings
                .float_or_percent("sparse_infill_acceleration")?
                .unwrap_or(defaults.sparse_infill_acceleration),
            internal_solid_infill_acceleration: settings
                .float_or_percent("internal_solid_infill_acceleration")?
                .unwrap_or(defaults.internal_solid_infill_acceleration),
            travel_acceleration: number("travel_acceleration", 0.0)?,
            accel_to_decel_factor: match settings.flag("accel_to_decel_enable")? {
                Some(true) => match settings.float_or_percent("accel_to_decel_factor")? {
                    Some(FloatOrPercent::Percent(percent) | FloatOrPercent::Value(percent)) => {
                        Some(percent / 100.0)
                    }
                    None => Some(0.5),
                },
                _ => None,
            },
            klipper: settings.text("gcode_flavor") == Some("klipper"),
            acceleration_form: AccelerationForm::of(settings.text("gcode_flavor")),
            max_print_acceleration: acceleration_limits(settings)?.0,
            jerks: Jerks::of(settings, &number, bambu)?,
            junction_deviation: {
                let deviation = number("default_junction_deviation", 0.0)?;
                // The machine's, as the writer keeps it for the flavours
                // that use the machine's limits (GCodeWriter.cpp
                // `apply_print_config`).
                let max = settings
                    .floats("machine_max_junction_deviation")?
                    .and_then(|values| values.first().copied().flatten())
                    .unwrap_or(0.0);
                (settings.text("gcode_flavor") == Some("marlin2") && deviation > 0.0 && max > 0.0)
                    .then_some((deviation, max))
            },
            max_travel_acceleration: acceleration_limits(settings)?.1,
            reprap: matches!(
                settings.text("gcode_flavor"),
                Some("reprapfirmware" | "reprap")
            ),
            swap_current: settings
                .flag("single_extruder_multi_material")?
                .unwrap_or(true)
                && settings.flag("high_current_on_filament_swap")? == Some(true),
            ram_advance: match settings
                .flag("enable_change_pressure_when_wiping")?
                .unwrap_or(true)
            {
                true => Some(number("ramming_pressure_advance_value", 0.0)?),
                false => None,
            },
            limits: match settings.get("gcode_flavor") {
                Some(_) => Some(edge_time::Limits::from_settings(settings)?),
                None => None,
            },
            pressure_advance: match sets_advance {
                true => Some(number("pressure_advance", 0.02)?),
                false => None,
            },
            adaptive_advance,
            machine_start_gcode: template("machine_start_gcode"),
            machine_end_gcode: template("machine_end_gcode"),
            before_layer_change_gcode: template("before_layer_change_gcode"),
            layer_change_gcode: template("layer_change_gcode"),
            printing_by_object_gcode: template("printing_by_object_gcode"),
            filament_start_gcode: template("filament_start_gcode"),
            filament_end_gcode: template("filament_end_gcode"),
            // Prusa's presets write it as a list of one.
            change_filament_gcode: gcode_template(settings, "change_filament_gcode"),
            retract_length_toolchange: number(
                "retract_length_toolchange",
                defaults.retract_length_toolchange,
            )?,
            change_in_shared_hotend: {
                let kind = (settings.texts("filament_type"))
                    .and_then(|kinds| kinds.get(index).or(kinds.first()));
                let printers = |key: &str, default: f64| -> Result<f64, ConfigError> {
                    let list = listed.floats(key)?.unwrap_or_default();
                    Ok(list
                        .get(index)
                        .or(list.first())
                        .copied()
                        .flatten()
                        .unwrap_or(default))
                };
                match kind.is_some_and(|kind| kind == "PVA") && settings.hotends_as_extruders()? {
                    true => Some([
                        printers(
                            "retract_length_toolchange",
                            defaults.retract_length_toolchange,
                        )?,
                        printers("retract_restart_extra_toolchange", 0.0)?,
                    ]),
                    false => None,
                }
            },
            firmware_retraction: match (
                settings.flag("use_firmware_retraction")?.unwrap_or(false),
                settings.text("gcode_flavor"),
            ) {
                (false, _) => None,
                (true, Some("machinekit")) => Some(["G22 ; retract", "G23 ; unretract"]),
                (true, _) => Some(["G10 ; retract", "G11 ; unretract"]),
            },
            any_head: crate::tower_cool::any_head(settings)?,
            standby_temperature_delta: match ooze_prevention {
                true => Some(settings.float("standby_temperature_delta")?.unwrap_or(-5.0)),
                false => None,
            },
            idle_temperature: match ooze_prevention {
                true => first("idle_temperature")?.filter(|idle| *idle > 0.0),
                false => None,
            },
            preheat_time: settings
                .float("preheat_time")?
                .unwrap_or(defaults.preheat_time),
            preheat_delta: settings.float("delta_temperature")?.unwrap_or(0.0),
            preheat_steps: settings
                .float("preheat_steps")?
                .map_or(1, |steps| steps.max(1.0) as usize),
            tower_cooling: crate::tower_cool::TowerCooling::from_settings(
                settings,
                index,
                bambu,
                ooze_prevention,
                first_travel,
            )?,
            xl: settings.text("printer_notes").is_some_and(|notes| {
                notes.contains("PRINTER_VENDOR_PRUSA3D") && notes.contains("PRINTER_MODEL_XL")
            }),
            tool_change_temperature_wait: settings
                .flag("tool_change_temprature_wait")?
                .unwrap_or(defaults.tool_change_temperature_wait),
            // The reference's defaults where the settings are silent.
            elegoo: settings
                .text("printer_model")
                .is_some_and(|model| model.to_ascii_lowercase().starts_with("elegoo")),
            single_nozzle: settings
                .flag("single_extruder_multi_material")?
                .unwrap_or(defaults.single_nozzle),
            hop_to_tower: flag("z_hop_when_prime", defaults.hop_to_tower)?,
            change_on_tower: settings
                .flag("tool_change_on_wipe_tower")?
                .unwrap_or(defaults.change_on_tower),
            wait_at_tower: settings.flag("wait_for_temp_on_wipe_tower")? == Some(true)
                && settings.flag("enable_prime_tower")? == Some(true)
                && settings.flag("single_extruder_multi_material")? != Some(true),
            prime_tower: settings.flag("enable_prime_tower")?.unwrap_or(false),
            bambu_tower: settings
                .text("printer_model")
                .filter(|model| !model.is_empty())
                .or(settings.text("printer_settings_id"))
                .is_some_and(|name| name.starts_with("Bambu Lab"))
                || settings.text("wipe_tower_type") == Some("type1"),
            bambu,
            labels: labelling(settings)?,
            label_comments: settings.flag("gcode_label_objects")?.unwrap_or(true),
            absolute_e: !settings.flag("use_relative_e_distances")?.unwrap_or(true),
            retract_after_outer_wall: settings.flag("retract_after_outer_wall")?.unwrap_or(false),
            role_gcode: [
                gcode_template(settings, "change_extrusion_role_gcode"),
                template("filament_change_extrusion_role_gcode"),
                gcode_template(settings, "process_change_extrusion_role_gcode"),
            ],
            file_start_gcode: gcode_template(settings, "file_start_gcode"),
            progress: !settings.flag("disable_m73")?.unwrap_or(false),
            config_block: !settings.flag("gcode_skip_config_block")?.unwrap_or(false),
            listed_order: match settings.text("print_order") {
                None | Some("default") => false,
                Some("as_obj_list") => true,
                Some(other) => {
                    return Err(ConfigError::BadValue {
                        key: "print_order".into(),
                        found: other.to_owned(),
                        expected: "default or as_obj_list",
                    });
                }
            },
            extruder_offset: settings
                .texts("extruder_offset")
                // As `ConfigOptionVector::get_at`: past the end, the first.
                .and_then(|offsets| offsets.get(index).or(offsets.first()))
                .and_then(|offset| {
                    let (x, y) = offset.trim().split_once('x')?;
                    Some([x.trim().parse().ok()?, y.trim().parse().ok()?])
                })
                .unwrap_or([0.0, 0.0]),
            plate: Plate::default(),
            machine_envelope: machine_envelope(settings)?,
            power_loss_recovery: {
                let bambu = settings
                    .text("printer_model")
                    .filter(|model| !model.is_empty())
                    .or(settings.text("printer_settings_id"))
                    .is_some_and(|name| name.starts_with("Bambu Lab"));
                let marlin2 = settings.text("gcode_flavor") == Some("marlin2");
                let (on, off) = match (bambu, marlin2) {
                    (true, _) => (
                        "; open powerlost recovery\nM1003 S1\n",
                        "; close powerlost recovery\nM1003 S0\n",
                    ),
                    (false, true) => ("M413 S1\n", "M413 S0\n"),
                    (false, false) => ("", ""),
                };
                match settings.text("enable_power_loss_recovery") {
                    Some("enable") if !on.is_empty() => Some((on, off)),
                    // Turned off from the second layer on, and never back on.
                    Some("disable") if !on.is_empty() => Some((off, "")),
                    _ => None,
                }
            },
            scan_first_layer: settings.flag("scan_first_layer")?.unwrap_or(false),
            pre_heating: crate::pre_heating::PreHeating::from_settings(
                settings,
                settings
                    .text("printer_model")
                    .filter(|model| !model.is_empty())
                    .or(settings.text("printer_settings_id"))
                    .is_some_and(|name| name.starts_with("Bambu Lab")),
            )?,
            time_lapse: {
                let bambu = settings
                    .text("printer_model")
                    .filter(|model| !model.is_empty())
                    .or(settings.text("printer_settings_id"))
                    .is_some_and(|name| name.starts_with("Bambu Lab"));
                // Any other name is a bed that stays under the head. (On a
                // Bambu i3 without such G-code the reference still pulls back
                // and lifts for the photo on every layer; nothing is done
                // here, as on other printers there.)
                let i3 = settings.text("printer_structure") == Some("i3");
                let by_layer = settings.text("print_sequence") != Some("by object");
                let nozzles = settings.texts("nozzle_diameter").map_or(1, <[String]>::len);
                // Bambu's bed-slingers take none by object, with any G-code
                // (GCode.cpp `process_layer`, `is_BBL_Printer() && psI3`):
                // the head would go to the spot across finished objects.
                let template = gcode_template(settings, "time_lapse_gcode")
                    .filter(|_| by_layer || !(i3 && bambu));
                template.map(|template| {
                    let place = match (i3 && by_layer, bambu) {
                        (true, _) => Timelapse::Traditional,
                        (false, true) if nozzles >= 2 => Timelapse::TwoNozzles,
                        (false, true) => Timelapse::LayerStart { bambu: true },
                        (false, false) => Timelapse::LayerStart { bambu: false },
                    };
                    (template, place)
                })
            },
            flush_volumes: flush_volumes(settings),
            ace_heads: crate::ace_purge::heads(settings)?,
            nozzle_volume: settings
                .floats("nozzle_volume")?
                .and_then(|volumes| volumes.first().copied().flatten())
                .unwrap_or(0.0),
            grab_length: settings
                .floats("grab_length")?
                .and_then(|lengths| lengths.first().copied().flatten())
                .unwrap_or(0.0),
            grab_lengths: settings
                .floats("grab_length")?
                .unwrap_or_default()
                .into_iter()
                .map(|length| length.unwrap_or(0.0))
                .collect(),
            tower_interface: TowerInterface {
                features: settings.flag("enable_tower_interface_features")? == Some(true)
                    && (settings.hotends_as_extruders()?
                        || settings.texts("nozzle_diameter").map_or(0, <[String]>::len) > 1),
                purge_volume: number("filament_tower_interface_purge_volume", 20.0)?,
                print_temperature: {
                    let set = number("filament_tower_interface_print_temp", -1.0)?;
                    if set == -1.0 {
                        number("nozzle_temperature_range_high", 0.0)?
                    } else {
                        set
                    }
                },
                pre_extrusion_length: number("filament_tower_interface_pre_extrusion_length", 0.0)?,
            },
            tower_wall_gap: settings.flag("wipe_tower_wall_gap")?.unwrap_or(true),
            tools: settings
                .texts("nozzle_diameter")
                .map_or(defaults.tools, |nozzles| nozzles.len().max(1)),
            filaments: settings
                .texts("filament_diameter")
                .map_or(defaults.filaments, |filaments| filaments.len().max(1)),
            variables: variables(
                &listed,
                index,
                bed_temperature,
                bed_temperature_initial_layer,
                bed_key,
                bed,
            ),
            config: {
                // The settings the reference knows and would list. That
                // leaves out the print host's address and keys, which a
                // project carries but a file sent to a printer must not,
                // and what only names the preset a setting came from.
                let mut config: Vec<(String, String)> = whole
                    .iter()
                    .filter(|(key, value)| listed_when_off(key, value))
                    .filter(|(key, _)| {
                        edge_config::reference_knows(key)
                            || crate::bambu_vars::listed_mass_model(settings, key)
                            || crate::two_nozzles::listed_pre_heating(settings, key)
                            || listed_per_nozzle(settings, key)
                    })
                    .map(|(key, value)| (key.to_owned(), edge_config::serialized(key, value)))
                    .collect();
                config.sort();
                config
            },
            physical_nozzles: physical_nozzle_properties(settings),
            produced_at: None,
            own_heights: false,
            line_heights: false,
            calibration: None,
            exhaust_fan: exhaust_fan(settings, index)?,
            unsupported,
        })
    }
}

impl PrintSettings {
    /// The same, for a file that does not say what its filament and the
    /// printer's time cost (GCode.cpp `append_full_config`,
    /// `dump_filament_prices`).
    pub fn without_prices(&mut self) {
        self.prices = false;
        (self.config).retain(|(key, _)| key != "filament_cost" && key != "time_cost");
    }
}

/// False for a setting that is off and that the reference lists only when
/// it is on (GCode.cpp `append_full_config`), so that a file which never
/// used it keeps the settings block it had.
fn listed_when_off(key: &str, value: &Setting) -> bool {
    let off = || matches!(value, Setting::One(text) if matches!(text.trim(), "0" | "false" | ""));
    key != "first_layer_infill_first" || !off()
}

/// Whether some filament has a line width that reads otherwise than the
/// plate's. Widths given as a share of the nozzle read the same on nozzles
/// of two sizes, and the reference lists none then.
fn own_widths(settings: &Settings) -> bool {
    (settings.iter()).any(|(key, _)| {
        let plate = (key.strip_prefix("nozzle_")).filter(|key| key.ends_with("line_width"));
        plate.is_some_and(|plate| {
            let plate = settings.text(plate).unwrap_or("0");
            (settings.texts(key)).is_some_and(|own| own.iter().any(|own| own != plate))
        })
    })
}

/// The per-nozzle process settings the reference lists only for a job
/// that has them (GCode.cpp l.10898-10912): each filament's line widths
/// (`nozzle_*_line_width`) where they were worked out, and
/// `nozzle_process_presets` and `process_extruder_values` where a nozzle
/// prints with values of its own. `nozzle_region_values` never.
fn listed_per_nozzle(settings: &Settings, key: &str) -> bool {
    if key.starts_with("nozzle_") && key.ends_with("_line_width") {
        return settings.texts(key).is_some_and(|values| !values.is_empty())
            && (settings.get("nozzle_region_values").is_some() || own_widths(settings));
    }
    // A nozzle rack set by hand and the filaments pinned to its sizes and
    // slots, listed only when set (GCode.cpp `per_nozzle_p4_key_unused`); so
    // are the changes to single nozzles' processes.
    match key {
        "extruder_rack_nozzle_diameter"
        | "extruder_rack_nozzle_override"
        | "filament_nozzle_variants"
        | "nozzle_process_edits"
        | "nozzle_slot_process_presets"
        | "process_nozzle_line_widths" => {
            return (settings.texts(key))
                .is_some_and(|texts| texts.iter().any(|text| !text.trim().is_empty()));
        }
        "filament_rack_nozzle_diameter"
        | "filament_rack_nozzle_slot"
        | "filament_side_pin"
        | "line_width_nozzle_diameter"
        | "print_extruder_nozzle_diameter"
        | "support_filament_nozzle_mapping"
        | "tool_slot_model" => {
            return (settings.texts(key)).is_some_and(|texts| {
                texts
                    .iter()
                    .any(|text| text.trim().parse::<f64>().is_ok_and(|value| value > 0.0))
            });
        }
        _ => {}
    }
    matches!(key, "nozzle_process_presets" | "process_extruder_values")
        && (settings.flag("process_extruder_values").ok().flatten() == Some(true)
            || (settings.texts("nozzle_process_presets"))
                .is_some_and(|names| names.iter().any(|name| !name.trim().is_empty())))
}

/// ToolSlots.cpp `physical_nozzle_properties` and
/// `emit_physical_nozzle_properties`: every nozzle's size and kind
/// ("0.4-standard,0.6-standard"), where the printer asks for it
/// (`support_filament_nozzle_mapping`), or two or more nozzles differ in
/// size and one nozzle is not fed by many filaments.
fn physical_nozzle_properties(settings: &Settings) -> Option<String> {
    let diameters: Vec<f64> = (settings.floats("nozzle_diameter").ok().flatten()?)
        .into_iter()
        .map(|diameter| diameter.unwrap_or(0.0))
        .collect();
    let on = |key: &str| settings.flag(key).ok().flatten() == Some(true);
    if diameters.is_empty() {
        return None;
    }
    if !on("support_filament_nozzle_mapping")
        && (on("single_extruder_multi_material")
            || (diameters.iter()).all(|diameter| (diameter - diameters[0]).abs() < 0.001))
    {
        return None;
    }
    let kinds = settings.texts("nozzle_volume_type").unwrap_or_default();
    let size = |diameter: f64| {
        let text = format!("{diameter:.2}");
        let text = text.trim_end_matches('0');
        text.trim_end_matches('.').to_owned()
    };
    Some(
        (diameters.iter().enumerate())
            .map(|(extruder, diameter)| {
                let word = match kinds.get(extruder).map(|kind| kind.trim()) {
                    Some("High Flow") => "high_flow",
                    Some("Hybrid") => "hybrid",
                    Some("TPU High Flow") => "tpu_high_flow",
                    Some("TPU285") => "tpu285",
                    Some("E3D High Flow") => "e3d_high_flow",
                    _ => "standard",
                };
                format!("{}-{word}", size(*diameter))
            })
            .collect::<Vec<_>>()
            .join(","),
    )
}

impl PrintSettings {
    /// Whether the idle nozzle is pre-cooled and pre-heated: on a Bambu Lab
    /// printer of two nozzles, or of a rack whose hotends count as
    /// extruders, with `enable_pre_heating`, where the plate's
    /// filaments were grouped onto the nozzles (PreCoolingInjector.cpp
    /// `pre_cooling_active`).
    pub(crate) fn pre_heats(&self) -> bool {
        self.pre_heating.is_some() && self.plate.nozzles.is_some()
    }

    /// Whether the printer's screen is told the filament changes left
    /// (`M73 E`; GCode.cpp `end_machine_start_gcode`): a Bambu Lab
    /// printer's. `disable_m73` leaves them out as well: the reference
    /// writes these in spite of it.
    pub(crate) fn counts_changes(&self) -> bool {
        self.bambu && self.progress && self.machine_start_gcode.is_some()
    }
}

/// GCode.cpp `print_machine_envelope`, `write_input_shaping`: the input
/// shaper the printer is told before the print when asked
/// (`input_shaping_emit`): never for Marlin before 2 or a Bambu Lab
/// printer; for RepRapFirmware, or with "Disable", one line for both axes.
fn input_shaping_override(settings: &Settings, flavor: &str) -> Result<String, ConfigError> {
    let bambu = settings
        .text("printer_model")
        .filter(|model| !model.is_empty())
        .or(settings.text("printer_settings_id"))
        .is_some_and(|name| name.starts_with("Bambu Lab"));
    if settings.flag("input_shaping_emit")? != Some(true) || flavor == "marlin" || bambu {
        return Ok(String::new());
    }
    let firmware = match crate::calib::ShaperFirmware::of(Some(flavor)) {
        Ok(firmware) => firmware,
        // Only Marlin 2, RepRapFirmware and Klipper are told it.
        Err(_) => return Ok(String::new()),
    };
    let number =
        |key: &str| -> Result<f32, ConfigError> { Ok(settings.float(key)?.unwrap_or(0.0) as f32) };
    let shaper = settings.text("input_shaping_type").unwrap_or("Default");
    let comments = settings.flag("gcode_comments")?.unwrap_or(false);
    let refused = |reason: String| ConfigError::BadValue {
        key: "input_shaping_type".to_owned(),
        found: reason,
        expected: "input shaping values the firmware takes",
    };
    let mut out = crate::calib::input_shaping_line(
        firmware,
        'X',
        number("input_shaping_damp_x")?,
        number("input_shaping_freq_x")?,
        shaper,
        comments,
    )
    .map_err(refused)?;
    if flavor != "reprapfirmware" && shaper != "Disable" {
        out += &crate::calib::input_shaping_line(
            firmware,
            'Y',
            number("input_shaping_damp_y")?,
            number("input_shaping_freq_y")?,
            "",
            comments,
        )
        .map_err(refused)?;
    }
    Ok(out)
}

/// Whether the printer keeps a speed override it is told to
/// ([`PrintSettings::speed_backup`]). None is known of without a printer.
///
/// Not as the reference, which on every other printer sets the override to
/// 100 % at each change of filament and never puts it back: a print slowed
/// down on the screen goes on at full speed from the first change on. There
/// the override is left alone.
fn speed_backup(settings: &Settings) -> bool {
    let model = (settings.text("printer_model").unwrap_or_default()).to_ascii_lowercase();
    matches!(settings.text("gcode_flavor"), Some("marlin" | "marlin2"))
        || model.contains("snapmaker") && model.contains("u1")
}

/// GCode.cpp `print_machine_envelope`: the machine's limits, for a Marlin
/// or RepRapFirmware printer that is to be told them, and the input
/// shaper where asked ([`input_shaping_override`]), which Klipper is told
/// too.
fn machine_envelope(settings: &Settings) -> Result<Option<String>, ConfigError> {
    // Only for a printer the settings describe: without one the file has
    // a generic preamble and no limits to tell (as `limits`).
    let Some(flavor) = settings.text("gcode_flavor") else {
        return Ok(None);
    };
    let emit = settings
        .flag("emit_machine_limits_to_gcode")?
        .unwrap_or(true);
    if flavor == "klipper" {
        let shaping = input_shaping_override(settings, flavor)?;
        return Ok((!shaping.is_empty()).then_some(shaping));
    }
    if !emit || !matches!(flavor, "marlin" | "marlin2" | "reprapfirmware") {
        return Ok(None);
    }
    let first = |key: &str| -> Result<f64, ConfigError> {
        Ok(settings
            .floats(key)?
            .and_then(|values| values.first().copied().flatten())
            .unwrap_or(0.0))
    };
    let whole = |value: f64| (value + 0.5) as i64;
    let rrf = flavor == "reprapfirmware";
    let factor = if rrf { 60.0 } else { 1.0 };
    let axes = |stem: &str, by: f64| -> Result<Vec<i64>, ConfigError> {
        ["x", "y", "z", "e"]
            .iter()
            .map(|axis| Ok(whole(first(&format!("{stem}_{axis}"))? * by)))
            .collect()
    };
    let accelerations = axes("machine_max_acceleration", 1.0)?;
    let speeds = axes("machine_max_speed", factor)?;
    let mut out = format!(
        "M201 X{} Y{} Z{} E{}\nM203 X{} Y{} Z{} E{}\n",
        accelerations[0],
        accelerations[1],
        accelerations[2],
        accelerations[3],
        speeds[0],
        speeds[1],
        speeds[2],
        speeds[3]
    );
    let extruding = whole(first("machine_max_acceleration_extruding")?);
    let retracting = whole(first("machine_max_acceleration_retracting")?);
    let travel = whole(first("machine_max_acceleration_travel")?);
    out += &match flavor {
        "reprapfirmware" => {
            format!("M204 P{extruding} T{travel} ; sets acceleration (P, T), mm/sec^2\n")
        }
        "marlin2" => format!(
            "M204 P{extruding} R{retracting} T{travel} ; sets acceleration (P, T) and retract acceleration (R), mm/sec^2\n"
        ),
        // Marlin before 2 travels at the printing acceleration.
        _ => format!("M204 P{extruding} R{retracting} T{extruding}\n"),
    };
    let jerk = |axis: &str| first(&format!("machine_max_jerk_{axis}")).map(|jerk| jerk * factor);
    out += &format!(
        "{} X{:.2} Y{:.2} Z{:.2} E{:.2} ; sets the jerk limits, {}\n",
        if rrf { "M566" } else { "M205" },
        jerk("x")?,
        jerk("y")?,
        jerk("z")?,
        jerk("e")?,
        if rrf { "mm/min" } else { "mm/sec" }
    );
    let deviation = first("machine_max_junction_deviation")?;
    if flavor == "marlin2" && deviation > 0.0 {
        out += &format!("M205 J{deviation:.3}\n");
    }
    out += &input_shaping_override(settings, flavor)?;
    Ok(Some(out))
}

/// What filament `index` asks of the exhaust fan, during the print and
/// once it is done, in percent (GCode.cpp `_do_export`, l.4621-4634 and
/// 4949-4959 at the pin): nothing unless `activate_air_filtration`, then
/// each of `during_print_exhaust_fan_speed` and
/// `complete_print_exhaust_fan_speed` where its own switch
/// (`activate_air_filtration_during_print`, `_on_completion`) is on. Each
/// a per-filament list, read at the filament's place or else at the first
/// (`ConfigOptionVector::get_at`); the reference's defaults where absent:
/// off, on, on, 60 and 80. The printer's `support_air_filtration` is not
/// asked, as the reference does not ask it there.
fn exhaust_fan(settings: &Settings, index: usize) -> Result<[Option<i64>; 2], ConfigError> {
    let at = |key: &str| {
        settings
            .texts(key)
            .and_then(|values| values.get(index).or(values.first()))
            .map(|text| text.trim().to_owned())
    };
    let flag = |key: &'static str, default: bool| -> Result<bool, ConfigError> {
        match at(key).as_deref() {
            None => Ok(default),
            Some("1" | "true") => Ok(true),
            Some("0" | "false") => Ok(false),
            Some(other) => Err(ConfigError::BadValue {
                key: key.into(),
                found: other.to_owned(),
                expected: "1 or 0",
            }),
        }
    };
    let speed = |key: &'static str, default: i64| -> Result<i64, ConfigError> {
        match at(key) {
            None => Ok(default),
            // "80%" is 80, as the reference's stream reads it (Sovol Zero).
            Some(text) => (text.trim_end_matches('%').parse()).map_err(|_| ConfigError::BadValue {
                key: key.into(),
                found: text,
                expected: "a whole number",
            }),
        }
    };
    if !flag("activate_air_filtration", false)? {
        return Ok([None, None]);
    }
    Ok([
        flag("activate_air_filtration_during_print", true)?
            .then(|| speed("during_print_exhaust_fan_speed", 60))
            .transpose()?,
        flag("activate_air_filtration_on_completion", true)?
            .then(|| speed("complete_print_exhaust_fan_speed", 80))
            .transpose()?,
    ])
}

/// GCodeWriter.cpp `set_exhaust_fan`: the exhaust fan (fan 3) at the
/// highest speed, in percent, the print's filaments ask for at `when` (0
/// during the print, 1 once done); nothing where none asks.
pub(crate) fn exhaust_fan_command(
    filaments: impl IntoIterator<Item = [Option<i64>; 2]>,
    when: usize,
) -> Option<String> {
    let speed = filaments
        .into_iter()
        .filter_map(|asked| asked[when])
        .max()?;
    // `(int)(speed / 100.0 * 255)`: towards zero.
    Some(format!(
        "M106 P3 S{}\n",
        (speed as f64 / 100.0 * 255.0) as i64
    ))
}

/// How the firmware is told an acceleration (GCodeWriter.cpp
/// `set_acceleration_internal`), by `gcode_flavor`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccelerationForm {
    /// Klipper: `SET_VELOCITY_LIMIT ACCEL=`, with the deceleration share
    /// where one is set; printing and travel alike.
    Klipper,
    /// Marlin 2 and RepRapFirmware: `M204 P` for printing and `M204 T`
    /// for travel, each kept track of apart.
    PrintTravel,
    /// Repetier: `M201 X Y` for printing and `M202 X Y` for travel, each
    /// kept track of apart.
    Repetier,
    /// Every other firmware (Marlin before 2 among them): `M204 S`,
    /// printing and travel alike.
    Single,
}

impl AccelerationForm {
    pub fn of(flavor: Option<&str>) -> Self {
        match flavor {
            Some("klipper") => Self::Klipper,
            Some("marlin2" | "reprapfirmware") => Self::PrintTravel,
            Some("repetier") => Self::Repetier,
            _ => Self::Single,
        }
    }

    /// Whether a travel acceleration is said and kept track of apart from
    /// the printing one (GCodeWriter.cpp
    /// `supports_separate_travel_acceleration`).
    pub fn separate_travel(self) -> bool {
        matches!(self, Self::PrintTravel | Self::Repetier)
    }

    /// The line that sets `acceleration` (mm/s², whole) for printing or,
    /// where the firmware has one apart, for travel. Klipper's
    /// deceleration share is `accel_to_decel`, as
    /// `PrintSettings::accel_to_decel_factor`.
    pub fn command(self, travel: bool, acceleration: f64, accel_to_decel: Option<f64>) -> String {
        let travel = travel && self.separate_travel();
        match (self, accel_to_decel) {
            // The limit is said both ways (GCodeWriter.cpp
            // `append_klipper_accel_to_decel`): Klipper before 0.13 and
            // vendor forks read ACCEL_TO_DECEL, current Klipper only
            // MINIMUM_CRUISE_RATIO, which is one less the same share.
            (Self::Klipper, Some(factor)) if factor > 0.0 => {
                let factor = factor.min(1.0);
                let ratio = format!("{:.6}", 1.0 - factor);
                let ratio = ratio.trim_end_matches('0').trim_end_matches('.');
                format!(
                    "SET_VELOCITY_LIMIT ACCEL={acceleration:.0} ACCEL_TO_DECEL={:.0} MINIMUM_CRUISE_RATIO={ratio}\n",
                    acceleration * factor
                )
            }
            (Self::Klipper, _) => format!("SET_VELOCITY_LIMIT ACCEL={acceleration:.0}\n"),
            (Self::PrintTravel, _) => {
                format!("M204 {}{acceleration:.0}\n", if travel { 'T' } else { 'P' })
            }
            (Self::Repetier, _) => format!(
                "{} X{acceleration:.0} Y{acceleration:.0}\n",
                if travel { "M202" } else { "M201" }
            ),
            (Self::Single, _) => format!("M204 S{acceleration:.0}\n"),
        }
    }
}

/// GCode.cpp `plan_overhang_ramp`, what does not change from wall to wall.
fn overhang_ramp(
    settings: &Settings,
    number: &dyn Fn(&str, f64) -> Result<f64, ConfigError>,
    share: &dyn Fn(&str, FloatOrPercent) -> Result<FloatOrPercent, ConfigError>,
    [bridge, none]: [FloatOrPercent; 2],
) -> Result<Option<OverhangRamp>, ConfigError> {
    let asked = share("overhang_ramp_acceleration", none)?;
    let default = number("default_acceleration", 0.0)?;
    let outer = number("outer_wall_acceleration", 0.0)?;
    let wall = if outer > 0.0 { outer } else { default };
    let acceleration = asked.resolve(wall);
    let spiral = settings.flag("spiral_mode")? == Some(true);
    if acceleration <= 0.0 || default <= 0.0 || spiral {
        return Ok(None);
    }
    let bridge = share("bridge_acceleration", bridge)?.resolve(outer);
    let own = wall.max(if bridge > 0.0 { bridge } else { default });
    let acceleration = (acceleration.max(LEAST_ACCELERATION) + 0.5).floor();
    if acceleration >= own {
        return Ok(None);
    }
    let machine = |key: &'static str| -> Result<Vec<f64>, ConfigError> {
        Ok((settings.floats(key)?.unwrap_or_default().into_iter())
            .flatten()
            .collect())
    };
    let jerk = number("default_jerk", 0.0)?;
    let deviation = machine("machine_max_junction_deviation")?;
    let corner = match deviation.first() {
        Some(&deviation) if deviation > 0.0 && settings.text("gcode_flavor") == Some("marlin2") => {
            (own * deviation / (2f64.sqrt() - 1.0)).sqrt()
        }
        _ if jerk > 0.0 => jerk.max(number("outer_wall_jerk", 0.0)?),
        _ => (machine("machine_max_jerk_x")?.into_iter())
            .chain(machine("machine_max_jerk_y")?)
            .fold(0.0, f64::max),
    };
    Ok(Some(OverhangRamp {
        acceleration,
        corner,
    }))
}

/// The jerks of a process with a default jerk (GCode.cpp `_extrude`,
/// `travel_to`, `process_layer`), each 0 where it is not set, and how the
/// printer is told one (GCodeWriter.cpp `set_jerk_xy`,
/// `set_accel_and_jerk`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Jerks {
    pub default: f64,
    pub outer_wall: f64,
    pub inner_wall: f64,
    pub infill: f64,
    pub top_surface: f64,
    pub initial_layer: f64,
    pub travel: f64,
    /// `first_layer_travel_jerk`, a share of `travel_jerk` where it is a
    /// percentage.
    pub first_layer_travel: f64,
    pub form: crate::JerkForm,
    /// The machine's x and y jerk as the writer keeps them (`std::lrint`)
    /// for the flavours that use the machine's limits, else 0.
    pub max: [f64; 2],
    /// A Bambu Lab printer's z and e jerk, told beside it.
    pub bambu: Option<[f64; 2]>,
}

impl Jerks {
    fn of(
        settings: &Settings,
        number: &dyn Fn(&str, f64) -> Result<f64, ConfigError>,
        bambu: bool,
    ) -> Result<Option<Self>, ConfigError> {
        let default = number("default_jerk", 0.0)?;
        if default <= 0.0 {
            return Ok(None);
        }
        let flavor = settings.text("gcode_flavor").unwrap_or("marlin");
        let machine = |key: &str| -> Result<f64, ConfigError> {
            Ok(settings
                .floats(key)?
                .and_then(|values| values.first().copied().flatten())
                .unwrap_or(0.0))
        };
        let limits = matches!(flavor, "marlin" | "marlin2" | "klipper" | "reprapfirmware");
        let kept = |key: &str| -> Result<f64, ConfigError> {
            Ok(if limits {
                machine(key)?.round_ties_even()
            } else {
                0.0
            })
        };
        let travel = number("travel_jerk", 0.0)?;
        Ok(Some(Self {
            default,
            outer_wall: number("outer_wall_jerk", 0.0)?,
            inner_wall: number("inner_wall_jerk", 0.0)?,
            infill: number("infill_jerk", 0.0)?,
            top_surface: number("top_surface_jerk", 0.0)?,
            initial_layer: number("initial_layer_jerk", 0.0)?,
            travel,
            first_layer_travel: match settings.float_or_percent("first_layer_travel_jerk")? {
                Some(FloatOrPercent::Value(value)) => value,
                Some(FloatOrPercent::Percent(percent)) => percent / 100.0 * travel,
                None => 0.0,
            },
            form: match flavor {
                "klipper" => crate::JerkForm::Klipper,
                "repetier" => crate::JerkForm::Repetier,
                _ => crate::JerkForm::Marlin,
            },
            max: [kept("machine_max_jerk_x")?, kept("machine_max_jerk_y")?],
            bambu: bambu
                .then(|| -> Result<[f64; 2], ConfigError> {
                    Ok([
                        machine("machine_max_jerk_z")?,
                        machine("machine_max_jerk_e")?,
                    ])
                })
                .transpose()?,
        }))
    }

    /// The jerk a line of `role` is laid with (GCode.cpp `_extrude`,
    /// "adjust X Y jerk").
    pub fn of_line(&self, role: edge_extrusion::Role, first_layer: bool) -> f64 {
        use edge_extrusion::Role::*;
        let set = |jerk: f64| (jerk > 0.0).then_some(jerk);
        let own = if first_layer {
            set(self.initial_layer)
        } else {
            None
        };
        own.or_else(|| match role {
            ExternalPerimeter => set(self.outer_wall),
            _ => None,
        })
        .or_else(|| match role {
            Perimeter => set(self.inner_wall),
            _ => None,
        })
        .or_else(|| match role {
            TopSolidInfill => set(self.top_surface),
            _ => None,
        })
        .or_else(|| match role {
            BridgeInfill | InternalBridge | SparseInfill | SolidInfill | TopSolidInfill
            | BottomSurface | BottomOverSupport | Ironing => set(self.infill),
            _ => None,
        })
        .unwrap_or(self.default)
    }
}

/// What a printing and a travel acceleration are held to, 0 for no limit
/// (GCodeWriter.cpp `apply_print_config`, `set_acceleration_internal`,
/// `set_accel_and_jerk`). On Marlin, Marlin 2, RepRapFirmware and Klipper
/// printing is held to `machine_max_acceleration_extruding`, on Klipper
/// also to `machine_max_acceleration_x` and `_y`, since its one limit
/// covers every move. Travel is held to `machine_max_acceleration_travel`
/// where the firmware has a travel acceleration of its own (Marlin 2,
/// RepRapFirmware), on Klipper to the printing limit (its travel goes
/// through `set_accel_and_jerk`), elsewhere to nothing. Without a printer
/// (no `gcode_flavor`) nothing is held, as the file then tells no limits.
pub(crate) fn acceleration_limits(settings: &Settings) -> Result<(f64, f64), ConfigError> {
    let Some(flavor) = settings.text("gcode_flavor") else {
        return Ok((0.0, 0.0));
    };
    if !matches!(flavor, "marlin" | "marlin2" | "klipper" | "reprapfirmware") {
        return Ok((0.0, 0.0));
    }
    let first = |key: &str| -> Result<f64, ConfigError> {
        Ok(settings
            .floats(key)?
            .and_then(|values| values.first().copied().flatten())
            .unwrap_or(0.0)
            .max(0.0))
    };
    // `std::lrint`, in the default rounding: halves to even.
    let mut print = first("machine_max_acceleration_extruding")?.round_ties_even();
    if flavor == "klipper" {
        for axis in ["machine_max_acceleration_x", "machine_max_acceleration_y"] {
            let limit = first(axis)?.round_ties_even();
            if limit > 0.0 {
                print = if print > 0.0 { print.min(limit) } else { limit };
            }
        }
    }
    let travel = match flavor {
        // `std::round`: halves away from zero, as Rust's `round`.
        "marlin2" | "reprapfirmware" => first("machine_max_acceleration_travel")?.round(),
        "klipper" => print,
        _ => 0.0,
    };
    Ok((print, travel))
}

/// The commands a file labels each copy with so the printer can cancel
/// it (GCode.cpp `process_layer`, `set_object_info`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Labelling {
    /// A Bambu Lab printer's: `M624` with the copy's place among the
    /// plate's numbers as a bit in base 64, `M625`, and comments naming
    /// its number; the numbers listed in the file's header.
    Bambu,
    /// Klipper's `EXCLUDE_OBJECT_DEFINE`, `_START` and `_END`, by name.
    Klipper,
    /// Marlin's `M486 S<n>`, the names given with `M486 A<name>`.
    Marlin,
    /// RepRapFirmware's `M486 S<n> A"<name>"`.
    RepRap,
}

/// Whether and how a file labels its copies: on a Bambu Lab printer
/// always (GCode.cpp `_do_export` turns it on whatever `exclude_object`
/// says), elsewhere as `exclude_object` and the firmware say. A firmware
/// with no command for it gets none, as there.
fn labelling(settings: &Settings) -> Result<Option<Labelling>, ConfigError> {
    let bambu = settings
        .text("printer_model")
        .filter(|model| !model.is_empty())
        .or(settings.text("printer_settings_id"))
        .is_some_and(|name| name.starts_with("Bambu Lab"));
    if bambu {
        return Ok(Some(Labelling::Bambu));
    }
    if !settings.flag("exclude_object")?.unwrap_or(false) {
        return Ok(None);
    }
    Ok(match settings.text("gcode_flavor").unwrap_or("marlin") {
        "klipper" => Some(Labelling::Klipper),
        "marlin" | "marlin2" => Some(Labelling::Marlin),
        "reprapfirmware" => Some(Labelling::RepRap),
        _ => None,
    })
}

/// Where in a layer the printer's timelapse G-code goes (GCode.cpp
/// `process_layer`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Timelapse {
    /// As the layer starts, after the layer change. On a Bambu Lab
    /// printer the filament is pulled back first, where the printer
    /// retracts at layer changes, and the nozzle is put back to its height
    /// after (`generate_timelapse_gcode`).
    LayerStart { bambu: bool },
    /// A bed-slinger printing layer by layer takes the picture in the
    /// middle of the layer (`need_insert_timelapse_gcode_for_traditional`):
    /// before the first tool's work on the prime tower where the layer has
    /// any, else once the first island with fill has its walls, else at the
    /// layer's end; retracted first, the height put back after. With a
    /// smooth timelapse's tower on the plate the tower takes the timelapse
    /// and the picture goes as the layer starts, not pulled back first.
    Traditional,
    /// A Bambu Lab printer of two nozzles, which takes its picture with the
    /// nozzle that prints on the most layers: at the layer's farthest
    /// point in passing, else parked at a safe spot inside a change or
    /// before one, else at the layer's end; with a smooth timelapse's
    /// tower, as the layer starts (`timelapse`).
    TwoNozzles,
}

/// What the reference works out of the whole plate before it writes the
/// file, which the printer's templates are given (GCode.cpp `_do_export`).
/// Positions are on the bed, before any `extruder_offset`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plate {
    /// The box round the first layer's convex hull, min x, min y, max x,
    /// max y (`first_layer_print_min`, `_max`, `_size`): the skirt's hull
    /// out to its last loop (there whenever `skirt_height` is above 0, with
    /// no loops at `skirt_distance`), the first layer's islands, the brim's
    /// ground and the prime tower's corners (Print.cpp
    /// `finalize_first_layer_convex_hull`). None leaves it to what the
    /// first layer extrudes.
    pub first_layer_box: Option<[f64; 4]>,
    /// The middle of the box round the objects' first layers, each one's
    /// brim included, the prime tower left out
    /// (`first_layer_center_no_wipe_tower`, `PrintObject::get_first_layer_bbox`).
    pub first_layer_centre: Option<[f64; 2]>,
    /// Whether an object, or the first layer's hull, reaches into the
    /// printer's `head_wrap_detect_zone` (`in_head_wrap_detect_zone`).
    pub in_head_wrap_detect_zone: bool,
    /// Each object's box across the bed: min x, min y, max x, max y.
    pub objects: Vec<[f64; 4]>,
    /// Each copy on the plate as the file labels it for cancelling, in
    /// the order the reference numbers them (its objects in the
    /// project's order, each one's copies in theirs). Empty for a print
    /// whose copies are not known apart.
    pub labels: Vec<ObjectLabel>,
    /// How much of each of those copies' brim is laid (`brim_flow_ratio`),
    /// where an object sets that for itself; otherwise empty, and
    /// [`PrintSettings::brim_flow_ratio`] is every brim's.
    pub brim_flow: Vec<f64>,
    /// Which of those copies have their outer walls laid before the inner
    /// ones on the bed, whatever [`PrintSettings::wall_order`] says: those
    /// with a brim outside alone, which the walls go on inward from
    /// (PerimeterGenerator.cpp `brim_puts_outer_walls_first`). Empty where
    /// none has.
    pub outer_first: Vec<bool>,
    /// Where the prime tower is set to stand (`wipe_tower_x`,
    /// `wipe_tower_y`), which the copies a tool prints on a layer with a
    /// tower are ordered from.
    pub tower_at: Option<Point2>,
    /// Printing object by object (`print_sequence` "by object"): each
    /// copy in the order it is printed, with the entries of the layers
    /// handed to the writer that are its own. Empty for a print laid
    /// layer by layer.
    pub by_object: Vec<ObjectRun>,
    /// The copies' own prime towers are asked for (`prime_tower_per_object`),
    /// so that there is none of the plate's, whether any copy has one or not.
    pub own_towers: bool,
    /// On a Bambu Lab printer of two nozzles (the H2D), which nozzle each
    /// filament prints from, as the filament grouping worked it out
    /// (edge-engine `grouping`). None on a printer of one nozzle, and
    /// where nothing was grouped.
    pub nozzles: Option<NozzleMap>,
    /// The plate's number, from 1, and its name.
    pub named: Option<(usize, String)>,
}

/// Bambu's tower interface features as a filament's change on the tower
/// reads them (GCode.cpp `append_tcr`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TowerInterface {
    /// `enable_tower_interface_features` where it acts
    /// (WipeTowerInterface.cpp `bambu_features_supported`).
    pub features: bool,
    /// `filament_tower_interface_purge_volume`, in mm³.
    pub purge_volume: f64,
    /// `filament_tower_interface_print_temp`, -1 read as
    /// `nozzle_temperature_range_high`.
    pub print_temperature: f64,
    /// `filament_tower_interface_pre_extrusion_length`, pushed out more at
    /// a contact change's start outside the tower.
    pub pre_extrusion_length: f64,
}

/// Which nozzle each of the project's filaments prints from on a printer
/// of two nozzles of one each extruder (the H2D), as the reference keeps
/// it (MultiNozzleUtils.hpp `LayeredNozzleGroupResult`) and writes it in
/// the file's settings (GCode.cpp `append_full_config`,
/// `grouping_header_maps`). One entry for each filament of the project,
/// used or not.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NozzleMap {
    /// Each filament's extruder, from 1 (`filament_map`).
    pub extruders: Vec<u32>,
    /// Each filament's nozzle, by its number among the printer's, -1 for
    /// one on no nozzle (`filament_nozzle_map`). On the H2D, one nozzle to
    /// each extruder, the extruder from 0.
    pub nozzles: Vec<i32>,
    /// The kind of nozzle (`NozzleVolumeType` by number) each filament the
    /// plate uses landed on; the project's own value for the others
    /// (`filament_volume_map`).
    pub volumes: Vec<i32>,
    /// On a printer with a nozzle rack, every nozzle's diameter and kind as
    /// the templates read them ("0.6", "TPU High Flow"), by its number;
    /// empty where each extruder has one nozzle.
    pub rack: Vec<(String, String)>,
    /// Every hotend of the rack keeps a filament of its own and counts as an
    /// extruder (`handle_hotend_as_extruder`, the H3C and P3C).
    pub hotends: bool,
}

impl NozzleMap {
    /// The extruder a filament prints from, from 0: the first for one the
    /// map does not name (as the reference's `filament_map` placeholder
    /// keeps 1 there).
    pub fn extruder(&self, filament: usize) -> usize {
        self.extruders
            .get(filament)
            .map_or(0, |extruder| extruder.saturating_sub(1) as usize)
    }

    /// The nozzle a filament prints from, by its number among the
    /// printer's, or its extruder's where the map names none.
    pub fn nozzle(&self, filament: usize) -> usize {
        match self.nozzles.get(filament) {
            Some(nozzle) if *nozzle >= 0 => *nozzle as usize,
            _ => self.extruder(filament),
        }
    }
}

/// One copy printed whole before the next starts (GCode.cpp `_do_export`,
/// the loop over `print_object_instances_ordering`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ObjectRun {
    /// The copy, by its place among [`Plate::labels`].
    pub copy: usize,
    /// Its entries among the layers handed to the writer, every one of
    /// them its own and nothing of any other copy's.
    pub entries: std::ops::Range<usize>,
    /// Its own prime tower, which its changes of filament are made on.
    pub tower: Option<OwnTower>,
    /// The filaments, from 0, whose nozzle has another temperature for
    /// another copy (`obj_nozzle_temperature_delta`), with this one's on the
    /// first layer and on the others. The same filaments in every run.
    pub nozzles: Vec<(usize, [f64; 2])>,
}

impl ObjectRun {
    /// `all`, the plate's settings by filament, at this copy's temperatures;
    /// none where no copy has its own.
    pub(crate) fn heated(&self, all: &[PrintSettings]) -> Option<Vec<PrintSettings>> {
        (!self.nozzles.is_empty()).then(|| {
            let mut all = all.to_vec();
            for (filament, [first, other]) in &self.nozzles {
                all[*filament].nozzle_temperature_initial_layer = *first;
                all[*filament].nozzle_temperature = *other;
            }
            all
        })
    }
}

/// How the prime tower of one copy stands (`prime_tower_per_object`), as
/// the fields of [`PrintSettings`] of like names say it of the plate's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OwnTower {
    /// Its corner, as [`Plate::tower_at`].
    pub at: Point2,
    pub envelope: Option<[f64; 4]>,
    pub turned: Option<(f64, f64)>,
    pub footprint: Option<[f64; 4]>,
    pub mesh_bottom: Option<[f64; 4]>,
}

impl OwnTower {
    /// The ground it takes, its brim included.
    pub(crate) fn ground(&self) -> Option<[f64; 4]> {
        self.mesh_bottom.or(self.footprint)
    }

    /// `all`, the plate's settings by filament, for the copy it stands
    /// beside.
    pub(crate) fn settings(&self, all: &[PrintSettings]) -> Vec<PrintSettings> {
        (all.iter().cloned())
            .map(|mut own| {
                own.prime_tower = true;
                own.tower_envelope = self.envelope;
                own.tower_turned = self.turned;
                own.tower_footprint = self.footprint;
                own.tower_mesh_bottom = self.mesh_bottom;
                own.plate.tower_at = Some(self.at);
                own
            })
            .collect()
    }
}

/// One copy on the plate as the file labels it, so a printer can cancel
/// it (GCode.cpp `set_object_info`, `instance_name`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ObjectLabel {
    /// Its object's name.
    pub name: String,
    /// Its object's number among the plate's (`PrintObject::get_id`), its
    /// copy's among the object's (`PrintInstance::id`) and its number
    /// among all the plate's copies (`unique_id`).
    pub object: usize,
    pub copy: usize,
    pub unique: usize,
    /// The number a Bambu Lab printer knows it by (`identify_id`).
    pub identify: u32,
    /// The middle of its box across the bed, in mm.
    pub centre: [f64; 2],
    /// Where the project has it, to the unit (`PrintInstance::shift`), by
    /// which copies are put in order: not the middle of its box where it is
    /// turned otherwise than its object's first. None goes by that middle.
    pub shift: Option<Point2>,
    /// Its outline across the bed: the convex hull, thinned by
    /// `exclude_object_tolerance` and rounded to 0.1 mm
    /// (`PrintInstance::get_convex_hull_2d`).
    pub hull: Vec<Point2>,
    /// Its box on the plate, in mm: min x, y, z, then max x, y, z (the
    /// copy's mesh; `PrintInstance::get_bounding_box`), which the
    /// timelapse photo's spot is kept clear of (`timelapse`).
    pub bounds: [f64; 6],
}

/// A template as the reference reads it from a preset: a backslash makes
/// `\n` a line break and `\r` a carriage return, and stands any other
/// character after it for itself (Config.cpp `unescape_string_cstyle`).
/// Vendor presets write their G-code that way; a project's is already plain.
/// One of the printer's G-code settings as the template it is, its
/// escapes taken out; none when it is empty (`machine_pause_gcode`,
/// `template_custom_gcode`).
pub fn gcode_template(settings: &Settings, key: &str) -> Option<String> {
    settings
        .texts(key)
        .and_then(|texts| texts.first())
        .filter(|text| !text.trim().is_empty())
        .map(|text| unescaped(text))
}

fn unescaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some(other) => out.push(other),
                None => out.push('\\'),
            },
            _ => out.push(c),
        }
    }
    out
}

/// The settings that are lists of points (PrintConfig.cpp, `coPoints`).
const POINT_LISTS: [&str; 7] = [
    "printable_area",
    "bed_exclude_area",
    "extruder_offset",
    "start_end_points",
    "print_mode_copy_exclude_area",
    "print_mode_mirror_exclude_area",
    "head_wrap_detect_zone",
];

/// Every setting under its own name, plus the names templates use that are
/// not settings: the tool in use (always the first, for now) and the bed
/// temperature of the plate in use. `filament` is the one a print that starts
/// with it is told of where a name has one value for them all.
fn variables(
    settings: &Settings,
    filament: usize,
    bed: Option<f64>,
    bed_initial: Option<f64>,
    bed_key: Option<&str>,
    area: Option<[f64; 4]>,
) -> Variables {
    let mut variables = Variables::default();
    for (key, value) in settings.iter() {
        let decimal = edge_config::float_number(key);
        match value {
            // Points (`coPoints`), which an expression writes its own way.
            _ if POINT_LISTS.contains(&key) => {
                let points = settings.texts(key).unwrap_or_default();
                variables.set_points(key, points.iter().map(Value::text).collect());
            }
            // A filament's option is a list in the reference, one entry
            // for each filament, even where only its default stands for
            // all of them: a template may ask for any filament's
            // (Prusa's MMU3 start G-code, `required_nozzle_HRC[4]`).
            // So is one of an extruder's: Qidi's change G-code asks
            // `long_retractions_when_cut[previous_extruder]`, which its
            // presets do not set.
            Setting::One(text)
                if edge_config::filaments::is_per_filament(key)
                    || edge_config::variants::PRINTER_EXTRUDER_VARIANT_KEYS.contains(&key)
                    || matches!(key, "hotend_cooling_rate" | "hotend_heating_rate") =>
            {
                variables.set_list(key, vec![setting_value(text, decimal)])
            }
            Setting::One(text) => variables.set(key, setting_value(text, decimal)),
            Setting::Many(texts) => variables.set_list(
                key,
                texts
                    .iter()
                    .map(|text| setting_value(text, decimal))
                    .collect(),
            ),
        }
    }
    filament_retraction_overrides(settings, &mut variables);
    // A list of choices reads in an expression as the number of each
    // choice (PlaceholderParser.cpp, `coEnums` read with `set_i`): Bambu
    // Lab's change G-code asks `z_hop_types[current_extruder] == 0`.
    // (The older `[name]` form writes the choice's name there; here it
    // writes the number too.)
    for (key, choices) in VECTOR_ENUMS {
        let Some(values) = variables.list(key) else {
            continue;
        };
        let numbers: Option<Vec<Value>> = values
            .iter()
            .map(|value| {
                let text = value.to_string();
                let text = text.trim();
                choices
                    .iter()
                    .find(|(name, _)| *name == text)
                    .map(|(_, number)| Value::Int(*number))
                    .or_else(|| text.parse::<i64>().ok().map(Value::Int))
            })
            .collect();
        if let Some(numbers) = numbers {
            variables.set_list(*key, numbers);
        }
    }
    // Pressure advance is an on/off setting per filament that templates
    // compare with the text "true", and one a profile may leave out: it
    // is given as the reference gives it, with the reference's defaults
    // (PrintConfig.cpp) when absent.
    let enabled: Vec<Value> =
        settings
            .texts("enable_pressure_advance")
            .map_or(vec![Value::Bool(false)], |flags| {
                flags
                    .iter()
                    .map(|flag| Value::Bool(matches!(flag.trim(), "1" | "true")))
                    .collect()
            });
    variables.set_list("enable_pressure_advance", enabled);
    if !variables.contains("pressure_advance") {
        variables.set_list("pressure_advance", vec![Value::Float(0.02)]);
    }
    for name in [
        "initial_extruder",
        "initial_tool",
        "initial_no_support_extruder",
        "initial_no_support_tool",
        "current_extruder",
    ] {
        variables.set(name, Value::Int(0));
    }
    if let Some([min_x, min_y, max_x, max_y]) = area {
        let pair = |x: f64, y: f64| vec![Value::Float(x), Value::Float(y)];
        variables.set_list("print_bed_min", pair(min_x, min_y));
        variables.set_list("print_bed_max", pair(max_x, max_y));
        variables.set_list("print_bed_size", pair(max_x - min_x, max_y - min_y));
    }
    let whole = |temperature: f64| Value::Int(temperature.round() as i64);
    // The lists have an entry for each filament, as the plate's own
    // setting has, so a template can ask for any tool's; a filament with
    // none of its own takes this one's.
    let for_each = |suffix: &str, own: f64| -> Vec<Value> {
        let listed = bed_key.and_then(|key| settings.floats(&format!("{key}{suffix}")).ok()?);
        match listed {
            Some(all) if !all.is_empty() => all
                .iter()
                .map(|temperature| whole(temperature.unwrap_or(own)))
                .collect(),
            _ => vec![whole(own)],
        }
    };
    if let Some(bed) = bed_initial.or(bed) {
        variables.set("bed_temperature_initial_layer_single", whole(bed));
        variables.set_list(
            "bed_temperature_initial_layer",
            for_each("_initial_layer", bed),
        );
        // The older name of the same list (GCode.cpp `_do_export`), which
        // Prusa's and Anker's start G-code index.
        variables.set_list(
            "first_layer_bed_temperature",
            for_each("_initial_layer", bed),
        );
    }
    if let Some(bed) = bed.or(bed_initial) {
        variables.set_list("bed_temperature", for_each("", bed));
    }
    // The presets' names (PrintApply.cpp `Print::apply`), where the settings
    // say which they are.
    for (name, key) in [
        ("print_preset", "print_settings_id"),
        ("printer_preset", "printer_settings_id"),
    ] {
        if let Some(preset) = settings.text(key).filter(|preset| !preset.is_empty()) {
            variables.set(name, Value::text(preset));
        }
    }
    if let Some(presets) = settings.texts("filament_settings_id") {
        variables.set_list("filament_preset", presets.iter().map(Value::text).collect());
    }
    // One filament and no tool changes, until the writer has the print's.
    variables.set("has_wipe_tower", Value::Bool(false));
    variables.set(
        "has_single_extruder_multi_material_priming",
        Value::Bool(false),
    );
    variables.set("total_toolchanges", Value::Int(0));
    let number = |key: &str| settings.float(key).ok().flatten();
    let own = |key: &str| {
        let values = settings.floats(key).ok().flatten()?;
        *values.get(filament).or(values.first())?
    };
    if let Some(height) = number("initial_layer_print_height") {
        variables.set("first_layer_height", Value::Float(height));
    }
    if let Some(height) = number("printable_height") {
        variables.set("max_print_height", Value::Int(height as i64));
    }
    if let Some(nozzles) = settings.texts("nozzle_diameter") {
        variables.set("num_extruders", Value::Int(nozzles.len() as i64));
    }
    // Each filament's exhaust fan speed during the print as the fan takes
    // it, 0 to 255, cut towards zero (GCode.cpp, where the start
    // G-code's variables are set); the reference's 60 % where unset.
    let exhaust = settings
        .floats("during_print_exhaust_fan_speed")
        .ok()
        .flatten()
        .unwrap_or_else(|| vec![Some(60.0)]);
    variables.set_list(
        "during_print_exhaust_fan_speed_num",
        exhaust
            .iter()
            .map(|speed| Value::Int((speed.unwrap_or(0.0) / 100.0 * 255.0) as i64))
            .collect(),
    );
    if let Some(lengths) = settings.texts("retraction_length") {
        variables.set_list("retract_length", lengths.iter().map(Value::text).collect());
    }
    // The flow each filament slot was sliced for, which the U1's firmware
    // reads from the end G-code: standard unless the slot says high flow.
    if let Some(filaments) = settings.texts("filament_type") {
        let kinds = settings.texts("filament_volume_type").unwrap_or(&[]);
        let list: Vec<&str> = (0..filaments.len())
            .map(|slot| match kinds.get(slot).map(String::as_str) {
                Some("high_flow") => "high_flow",
                _ => "standard",
            })
            .collect();
        variables.set("filament_volume_type_list", Value::text(list.join(",")));
    }
    // Of every filament, until the writer knows which are printed.
    let filaments = (settings.texts("filament_diameter")).map_or(1, <[String]>::len);
    let named = ["temperature_vitrification", "chamber_temperature"]
        .into_iter()
        .filter_map(|key| settings.texts(key).map(<[String]>::len));
    let all: Vec<usize> = (0..named.fold(filaments, usize::max)).collect();
    chamber(&mut variables, &all);
    // How much plastic the outer wall takes per second, held to what the
    // filament can melt (GCode.cpp, where the start G-code's variables are set).
    // Of the filament the print starts with, which the reference's plate-wide
    // speed is held to (`initial_non_support_extruder_id`).
    let speeds = settings.floats("outer_wall_speed").ok().flatten();
    if let (Some(speed), Some(height), Some(nozzle)) = (
        number("outer_wall_speed").or(speeds.and_then(|speeds| *speeds.first()?)),
        number("layer_height"),
        own("nozzle_diameter"),
    ) {
        let width = ["outer_wall_line_width", "line_width"]
            .into_iter()
            .filter_map(|key| settings.float_or_percent(key).ok().flatten())
            .map(|width| width.resolve(nozzle))
            .find(|width| *width > 0.0)
            .unwrap_or(nozzle);
        if let Ok(flow) = Flow::new(width, height, nozzle) {
            let wanted = speed * flow.mm3_per_mm();
            let volumetric = match own("filament_max_volumetric_speed") {
                Some(limit) if limit > 0.0 => wanted.min(limit),
                _ => wanted,
            };
            let area = flow.mm3_per_mm();
            let own = own_speed_limit(settings, filament, area, height) * area;
            let volumetric = volumetric.min(own);
            variables.set("outer_wall_volumetric_speed", Value::Float(volumetric));
        }
    }
    // Names older profiles still use for the nozzle temperatures.
    for (old, new) in [
        (
            "first_layer_temperature",
            "nozzle_temperature_initial_layer",
        ),
        ("temperature", "nozzle_temperature"),
    ] {
        if let Some(texts) = settings.texts(new) {
            variables.set_list(old, texts.iter().map(Value::text).collect());
        }
    }
    variables
}

/// The chamber as the start G-code is told of it, over the filaments a print
/// uses: a filament that is loaded and not printed neither heats it nor has
/// it cooled (GCode.cpp `_do_export`).
pub(crate) fn chamber(variables: &mut Variables, used: &[usize]) {
    let of = |key: &str, filament: usize| -> Option<f64> {
        let list = variables.list(key)?;
        (list.get(filament).or(list.first())?.to_string())
            .trim()
            .parse()
            .ok()
    };
    // How hard it is cooled, from how easily the filaments soften: 2 with
    // any at a glass transition of 50 °C or under, 1 up to 70, else 0; one
    // for high temperatures has no say.
    let cooling = (used.iter())
        .filter(|filament| of("filament_is_high_temperature", **filament) != Some(1.0))
        .map(|filament| of("temperature_vitrification", *filament).unwrap_or(100.0))
        .map(|softens| match softens as i64 {
            ..=50 => 2,
            51..=70 => 1,
            _ => 0,
        })
        .max()
        .unwrap_or(0);
    // The hottest any of them asks for; none by default.
    let hottest = (used.iter())
        .filter_map(|filament| of("chamber_temperature", *filament))
        .fold(0.0, f64::max);
    variables.set("chamber_cooling_mode", Value::Int(cooling));
    variables.set(
        "overall_chamber_temperature",
        Value::Int(hottest.round() as i64),
    );
}

/// A setting's value as a template reads it: as text, except a setting
/// the reference declares as a decimal, which is a decimal even where it
/// is written as a whole number ("21" of `filament_max_volumetric_speed`
/// halves to 10.5, as in the reference, not 10).
fn setting_value(text: &str, decimal: bool) -> Value {
    match decimal.then(|| text.trim().parse::<f64>()) {
        Some(Ok(number)) if number.is_finite() => Value::Float(number),
        _ => Value::text(text),
    }
}

/// The settings that are lists of choices (`coEnums` in PrintConfig.cpp),
/// each choice with its number (the `s_keys_map_*` tables there).
const VECTOR_ENUMS: &[(&str, &[(&str, i64)])] = &[
    (
        "overhang_fan_threshold",
        &[
            ("0%", 0),
            ("10%", 1),
            ("25%", 2),
            ("50%", 3),
            ("75%", 4),
            ("95%", 5),
        ],
    ),
    ("nozzle_volume_type", NOZZLE_VOLUME_TYPES),
    ("default_nozzle_volume_type", NOZZLE_VOLUME_TYPES),
    ("extruder_nozzle_volume_type", NOZZLE_VOLUME_TYPES),
    ("extruder_type", &[("Direct Drive", 0), ("Bowden", 1)]),
    ("filament_volume_type", &[("standard", 0), ("high_flow", 1)]),
    (
        "z_hop_types",
        &[
            ("Auto Lift", 0),
            ("Normal Lift", 1),
            ("Slope Lift", 2),
            ("Spiral Lift", 3),
        ],
    ),
    (
        "retract_lift_enforce",
        &[
            ("All Surfaces", 0),
            ("Top Only", 1),
            ("Bottom Only", 2),
            ("Top and Bottom", 3),
        ],
    ),
];

const NOZZLE_VOLUME_TYPES: &[(&str, i64)] = &[
    ("Standard", 0),
    ("High Flow", 1),
    ("Hybrid", 2),
    ("TPU High Flow", 3),
    ("TPU285", 4),
    ("E3D High Flow", 5),
];

/// The printer's retraction settings a filament may set for itself
/// (PrintConfig.cpp `is_extruder_retract_key`).
const EXTRUDER_RETRACT_KEYS: &[&str] = &[
    "retraction_length",
    "z_hop",
    "travel_slope",
    "retract_lift_above",
    "retract_lift_below",
    "retract_lift_enforce",
    "z_hop_types",
    "retraction_speed",
    "deretraction_speed",
    "retraction_minimum_travel",
    "retract_when_changing_layer",
    "wipe",
    "wipe_distance",
    "retract_before_wipe",
    "retract_after_wipe",
    "retract_length_toolchange",
    "retract_restart_extra",
    "retract_restart_extra_toolchange",
    "long_retractions_when_cut",
    "retraction_distances_when_cut",
];

/// Templates read a printer's retraction settings with each filament's own
/// laid over them, one entry per filament, as the reference gives them
/// (PrintApply.cpp `print_config_diffs`: `filament_<key>` applied to
/// `<key>` with `ConfigOptionVector::apply_override`, an entry of `nil`
/// taking the printer's first). The two settings of the long retraction
/// when cutting are taken from the filament only where the printer says
/// so (`enable_long_retraction_when_cut` 2, `EnableFilament`). Then a
/// filament's long retraction counts as on only with a distance above 0
/// (GCode.cpp `effective_long_retractions_when_cut`).
fn filament_retraction_overrides(settings: &Settings, variables: &mut Variables) {
    let by_filament = settings
        .text("enable_long_retraction_when_cut")
        .and_then(|level| level.trim().parse::<i64>().ok())
        == Some(2);
    for key in EXTRUDER_RETRACT_KEYS {
        if !by_filament && key.ends_with("_when_cut") {
            continue;
        }
        let Some(own) = settings.texts(&format!("filament_{key}")) else {
            continue;
        };
        let nil = |text: &String| text.trim() == "nil";
        if own.is_empty() || own.iter().all(nil) {
            continue;
        }
        let Some(printer) = settings.texts(key).and_then(|values| values.first()) else {
            continue;
        };
        let values = own
            .iter()
            .map(|text| Value::text(if nil(text) { printer } else { text }))
            .collect();
        variables.set_list(*key, values);
    }
    let (Some(on), Some(lengths)) = (
        variables.list("long_retractions_when_cut"),
        variables.list("retraction_distances_when_cut"),
    ) else {
        return;
    };
    let at = |values: &[Value], index: usize| values.get(index).or(values.first()).cloned();
    let effective = (0..on.len())
        .map(|index| {
            let on =
                at(on, index).is_some_and(|value| matches!(value.to_string().trim(), "1" | "true"));
            let length = at(lengths, index)
                .and_then(|value| value.to_string().trim().parse::<f64>().ok())
                .unwrap_or(0.0);
            Value::Int(i64::from(on && length > 0.0))
        })
        .collect();
    variables.set_list("long_retractions_when_cut", effective);
}

/// CoolingBuffer.cpp, its constructor: on Klipper, where the tools name at
/// least two fans between them, each fan once from the highest tool down.
/// Nothing for a tool that names none.
fn tool_part_fans(settings: &Settings, tool: usize) -> Vec<(String, bool)> {
    if settings.text("gcode_flavor") != Some("klipper") {
        return Vec::new();
    }
    let names: Vec<&str> = (settings.texts("tool_part_fan_name").unwrap_or_default())
        .iter()
        .map(|name| name.trim())
        .collect();
    let own = names.get(tool).copied().unwrap_or_default();
    let mut fans: Vec<(String, bool)> = Vec::new();
    for name in names.iter().rev().filter(|name| !name.is_empty()) {
        if !fans.iter().any(|(fan, _)| fan == name) {
            fans.push(((*name).to_owned(), *name == own));
        }
    }
    if own.is_empty() || fans.len() < 2 {
        fans.clear();
    }
    fans
}

/// `flush_volumes_matrix` times what a flush is multiplied by. Where the two
/// nozzles of a printer that flushes fast are multiplied differently, a
/// matrix to each nozzle, as a project may hold it, the one matrix for both
/// taken twice. What cannot be read flushes nothing, as an empty matrix.
fn flush_volumes(settings: &Settings) -> Vec<f64> {
    let volumes: Vec<f64> = (settings.floats("flush_volumes_matrix").ok().flatten())
        .unwrap_or_default()
        .into_iter()
        .map(|volume| volume.unwrap_or(0.0))
        .collect();
    let count = |key: &str| settings.texts(key).map_or(0, <[String]>::len);
    let on = |nozzle: usize| settings.flush_multiplier_on(nozzle).unwrap_or(1.0);
    let square = count("filament_diameter").pow(2);
    let own = count("nozzle_diameter") == 2
        && on(0) != on(1)
        && square > 0
        && (volumes.len() == square || volumes.len() == 2 * square);
    if !own {
        return volumes.iter().map(|volume| volume * on(0)).collect();
    }
    (0..2)
        .flat_map(|nozzle| {
            let from = (nozzle * square).min(volumes.len() - square);
            (volumes[from..from + square].iter()).map(move |volume| (nozzle, volume))
        })
        .map(|(nozzle, volume)| volume * on(nozzle))
        .collect()
}

#[cfg(test)]
mod flush_volumes_tests {
    use super::*;

    #[test]
    fn each_nozzle_flushes_by_its_own_fast_figure() {
        let read = |matrix: &str, rest: &str| {
            let json = format!(
                r#"{{"filament_diameter": ["1.75", "1.75"], "nozzle_diameter": ["0.4", "0.4"],
                    "flush_multiplier": "1", "flush_multiplier_fast": ["0.5", "2"],
                    "support_fast_purge_mode": "1",
                    "flush_volumes_matrix": {matrix}{rest}}}"#
            );
            flush_volumes(&Settings::from_json(&json).unwrap())
        };
        let fast = r#", "prime_volume_mode": "Fast""#;
        let one = r#"["0", "100", "200", "0"]"#;
        assert_eq!(read(one, ""), [0.0, 100.0, 200.0, 0.0]);
        assert_eq!(
            read(one, fast),
            [0.0, 50.0, 100.0, 0.0, 0.0, 200.0, 400.0, 0.0]
        );
        let two = r#"["0", "100", "200", "0", "0", "10", "20", "0"]"#;
        assert_eq!(
            read(two, fast),
            [0.0, 50.0, 100.0, 0.0, 0.0, 20.0, 40.0, 0.0]
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fine_detail_holds_thin_walls_to_its_speed() {
        let read = |own: &str| {
            let text = format!(r#"{{"nozzle_diameter": ["0.4"]{own}}}"#);
            PrintSettings::from_settings(&Settings::from_json(&text).unwrap())
                .unwrap()
                .fine_detail
        };
        let near = |found: Option<(f64, f64)>, wide: f64, speed: f64| {
            let (width, at) = found.unwrap();
            assert!((width - wide).abs() < 1e-9 && at == speed, "{width}, {at}");
        };
        assert_eq!(read(""), None);
        assert_eq!(
            read(r#", "fine_detail": "off", "fine_detail_speed": "30""#),
            None
        );
        near(read(r#", "fine_detail": "balanced""#), 0.34, 50.0);
        let own =
            r#", "fine_detail": "custom", "fine_detail_speed": "30", "min_bead_width": "70%""#;
        near(read(own), 0.28, 30.0);
        // Nothing leaves their speed alone.
        assert_eq!(
            read(r#", "fine_detail": "fine_text", "fine_detail_speed": "0""#),
            None
        );
    }

    /// Of nozzles of two sizes the narrowest line is the smaller's for both,
    /// and the plate's for a region that names its own nozzle alone.
    #[test]
    fn fine_detail_goes_by_the_smallest_nozzle() {
        let two = r#"{"nozzle_diameter": ["0.4", "0.2"], "fine_detail": "balanced"}"#;
        let two = Settings::from_json(two).unwrap();
        for (filament, nozzle) in [(0, 0.4), (1, 0.2)] {
            let own = PrintSettings::for_filament_from(&two, filament, Some(nozzle)).unwrap();
            assert!((own.fine_detail.unwrap().0 - 0.17).abs() < 1e-9);
        }
        let one = r#"{"nozzle_diameter": ["0.4"], "fine_detail": "balanced"}"#;
        let one = Settings::from_json(one).unwrap();
        let own = PrintSettings::fine_detail_of(&one, Some(0.2)).unwrap();
        assert!((own.unwrap().0 - 0.17).abs() < 1e-9);
    }

    /// A gap in percent is of the nozzle that lays the wall, not of the
    /// entry of `nozzle_diameter` with the filament's number, as it is in
    /// the reference (GCode.cpp `extrude_loop`).
    #[test]
    fn the_seam_gap_is_a_share_of_the_nozzle_in_use() {
        let crossed = r#"{"nozzle_diameter": ["0.4", "0.6"], "filament_map": ["2", "1"],
            "seam_gap": "10%"}"#;
        let crossed = Settings::from_json(crossed).unwrap();
        for (filament, nozzle, gap) in [(0, 0.6, 0.06), (1, 0.4, 0.04)] {
            let own = PrintSettings::for_filament_from(&crossed, filament, Some(nozzle)).unwrap();
            assert!((own.seam_gap - gap).abs() < 1e-9);
        }
    }

    /// PrintConfig.hpp `reduce_infill_retraction_applies`, and the switch it
    /// was before.
    #[test]
    fn the_infill_retraction_goes_by_the_filament_on_auto() {
        let read = |json: &str, filament: usize| {
            PrintSettings::for_filament(&Settings::from_json(json).unwrap(), filament)
                .unwrap()
                .reduce_infill_retraction
        };
        assert!(read(r#"{"reduce_infill_retraction": "1"}"#, 0));
        assert!(!read(r#"{"reduce_infill_retraction": "0"}"#, 0));
        assert!(read(r#"{"reduce_infill_retraction_mode": "Enabled"}"#, 0));
        assert!(!read(r#"{}"#, 0));
        let auto = r#"{"reduce_infill_retraction_mode": "Auto",
            "filament_metal_stickiness": ["None", "Low", "Medium", "High"]}"#;
        assert_eq!(
            [0, 1, 2, 3].map(|filament| read(auto, filament)),
            [true, true, false, false]
        );
    }

    /// The settings of a change of tools: a wipe of its own (0: the usual
    /// one), the steps of a preheat, a Prusa XL by its notes
    /// (GCodeProcessor.cpp `m_is_XL_printer`), and the wait at the tower,
    /// which takes a tower and a tool to each filament
    /// (WipeTower2.cpp `wait_for_temp_enabled`).
    #[test]
    fn a_change_of_tools_has_settings_of_its_own() {
        let read = |json: &str| {
            let settings = Settings::from_json(json).unwrap();
            PrintSettings::from_settings(&settings).unwrap()
        };
        let none = read(r#"{"prime_tower_wipe_speed": "0", "prime_tower_wipe_distance": "0"}"#);
        assert_eq!(none.change_wipe_speed, None);
        assert_eq!(none.change_wipe_distance, None);
        assert_eq!((none.preheat_steps, none.xl), (1, false));
        let own = read(
            r#"{"prime_tower_wipe_speed": "60", "prime_tower_wipe_distance": "4",
                "preheat_steps": "10",
                "printer_notes": "PRINTER_VENDOR_PRUSA3D\\nPRINTER_MODEL_XL"}"#,
        );
        assert_eq!(own.change_wipe_speed, Some(60.0));
        assert_eq!(own.change_wipe_distance, Some(4.0));
        assert_eq!((own.preheat_steps, own.xl), (10, true));
        let waits = |tower: u8, shared: u8| {
            read(&format!(
                r#"{{"wait_for_temp_on_wipe_tower": "1", "enable_prime_tower": "{tower}",
                    "single_extruder_multi_material": "{shared}"}}"#
            ))
            .wait_at_tower
        };
        assert!(waits(1, 0));
        assert!(!waits(0, 0) && !waits(1, 1));
    }

    /// GCode.cpp `resolve_bed_leveling_extruder`: tools count from 1, and
    /// one the printer has not is as none.
    #[test]
    fn the_bed_leveling_tool_is_one_of_the_printers() {
        let read = |tool: u32| {
            let json =
                format!(r#"{{"bed_leveling_tool": "{tool}", "nozzle_diameter": ["0.4", "0.4"]}}"#);
            PrintSettings::from_settings(&Settings::from_json(&json).unwrap())
                .unwrap()
                .bed_leveling_tool
        };
        assert_eq!([0, 1, 2, 3].map(read), [None, Some(0), Some(1), None]);
    }

    /// The first layer's travel speed, a speed or a share of the travel
    /// speed, and the moves up and down that go by it unless they have a
    /// speed of their own (GCodeWriter.cpp `active_travel_speed`,
    /// `z_travel_speed`).
    #[test]
    fn the_first_layer_travels_at_its_own_speed() {
        let read = |own: &str| {
            let json = format!(r#"{{"travel_speed": ["300"]{own}}}"#);
            let s = PrintSettings::from_settings(&Settings::from_json(&json).unwrap()).unwrap();
            assert!(!(s.unsupported.iter()).any(|note| note.starts_with("initial_layer_travel")));
            assert_eq!(s.travel_speed, 300.0);
            [s.first_layer_travel_speed, s.first_layer_z_speed, s.z_speed]
        };
        assert_eq!(read(""), [300.0; 3]);
        let half = r#", "initial_layer_travel_speed": ["50%"]"#;
        assert_eq!(read(half), [150.0, 150.0, 300.0]);
        let set = r#", "initial_layer_travel_speed": ["120"], "travel_speed_z": "20""#;
        assert_eq!(read(set), [120.0, 20.0, 20.0]);
        let held = r#", "initial_layer_travel_speed": ["120"], "machine_max_speed_z": ["200"]"#;
        assert_eq!(read(held), [120.0, 120.0, 200.0]);
        // Nothing is no speed.
        let none = r#", "initial_layer_travel_speed": ["0"]"#;
        assert_eq!(read(none), [300.0; 3]);
    }

    /// CoolingBuffer.cpp `has_initial_layer_override`: only where the fan
    /// is on from the first layer.
    #[test]
    fn a_first_layer_fan_speed_counts_where_the_fan_is_not_kept_off() {
        let read = |first: &str, off: &str, fill: &str| {
            let json = format!(
                r#"{{"initial_layer_fan_speed": ["{first}"], "internal_bridge_fan_speed": ["{fill}"],
                    "close_fan_the_first_x_layers": ["{off}"]}}"#
            );
            let s = PrintSettings::from_settings(&Settings::from_json(&json).unwrap()).unwrap();
            assert!(!(s.unsupported.iter()).any(|note| note.contains("fan_speed")));
            (s.initial_layer_fan_speed, s.internal_bridge_fan_speed)
        };
        assert_eq!(read("30", "0", "-1"), (Some(30.0), None));
        assert_eq!(read("0", "0", "0"), (Some(0.0), Some(0.0)));
        assert_eq!(read("30", "1", "70"), (None, Some(70.0)));
        assert_eq!(read("-1", "0", "70"), (None, Some(70.0)));
    }

    /// A filament's option that only its default gives is still a list,
    /// so a template may ask for any filament's entry.
    #[test]
    fn a_filament_option_left_at_its_default_is_a_list() {
        let settings =
            Settings::from_json(r#"{"required_nozzle_HRC": "0", "layer_height": "0.2"}"#).unwrap();
        let variables = variables(&settings, 0, None, None, None, None);
        assert_eq!(
            variables.list("required_nozzle_HRC").map(<[Value]>::len),
            Some(1)
        );
        assert!(variables.list("layer_height").is_none());
    }

    #[test]
    fn absent_settings_keep_reference_defaults() {
        assert_eq!(
            PrintSettings::from_settings(&Settings::default()).unwrap(),
            PrintSettings::default()
        );
    }

    #[test]
    fn reads_first_entries_and_the_plate_in_use() {
        let read = |json: &str| PrintSettings::from_settings(&Settings::from_json(json).unwrap());
        let settings = read(
            r#"{"outer_wall_speed": "200", "inner_wall_speed": ["300", "600"], "retraction_length": ["1.5", "1.5"],
                "filament_flow_ratio": ["0.98"], "filament_density": ["1.24"], "nozzle_temperature": ["220", "240"],
                "curr_bed_type": "Cool Plate", "cool_plate_temp": ["35"], "cool_plate_temp_initial_layer": ["40"],
                "hot_plate_temp": ["55"], "wall_sequence": "outer wall/inner wall", "is_infill_first": "1",
                "z_hop_types": ["Normal Lift"]}"#,
        )
        .unwrap();
        assert_eq!(
            (settings.outer_wall_speed, settings.inner_wall_speed),
            (200.0, 300.0)
        );
        assert_eq!(
            (settings.retraction_length, settings.filament_flow_ratio),
            (1.5, 0.98)
        );
        assert_eq!(
            (settings.filament_density, settings.nozzle_temperature),
            (Some(1.24), 220.0)
        );
        assert_eq!(
            (
                settings.bed_temperature,
                settings.bed_temperature_initial_layer
            ),
            (Some(35.0), Some(40.0))
        );
        // A Snapmaker U1's Graphic Effect Plate has keys of its own.
        let graphic = read(
            r#"{"curr_bed_type": "Graphic Effect Plate", "graphic_effect_plate_temp": ["65", "70"],
                "graphic_effect_plate_temp_initial_layer": ["68"], "hot_plate_temp": ["55"]}"#,
        )
        .unwrap();
        assert_eq!(
            (
                graphic.bed_temperature,
                graphic.bed_temperature_initial_layer
            ),
            (Some(65.0), Some(68.0))
        );
        assert!(graphic.unsupported.is_empty());
        assert_eq!(
            (settings.wall_order, settings.infill_first),
            (WallOrder::OuterInner, true)
        );
        assert!(settings.unsupported.is_empty());
    }

    #[test]
    fn reads_templates_fan_acceleration_and_pressure_advance() {
        let read =
            |json: &str| PrintSettings::from_settings(&Settings::from_json(json).unwrap()).unwrap();
        let settings = read(
            r#"{"machine_start_gcode": "G28\nM140 S{bed_temperature_initial_layer_single}", "machine_end_gcode": " ",
                "filament_start_gcode": ["; first", "; second"], "curr_bed_type": "Cool Plate",
                "cool_plate_temp_initial_layer": ["40"], "nozzle_temperature": ["220"],
                "fan_min_speed": ["80"], "close_fan_the_first_x_layers": ["3"],
                "default_acceleration": "10000", "sparse_infill_acceleration": "50%", "gcode_flavor": "klipper",
                "accel_to_decel_enable": "1", "accel_to_decel_factor": "40%",
                "enable_pressure_advance": ["1"], "pressure_advance": ["0.03"]}"#,
        );
        assert_eq!(
            settings.machine_start_gcode.as_deref(),
            Some("G28\nM140 S{bed_temperature_initial_layer_single}")
        );
        // Vendor presets escape their line breaks and quotes.
        assert_eq!(
            read(r#"{"machine_start_gcode": "G28\\n{if curr_bed_type==\\\"Cool Plate\\\"}G29\\n{endif}"}"#)
                .machine_start_gcode
                .as_deref(),
            Some("G28\n{if curr_bed_type==\"Cool Plate\"}G29\n{endif}")
        );
        // Blank templates count as absent; per-filament ones take the first filament's.
        assert_eq!(
            (
                settings.machine_end_gcode,
                settings.filament_start_gcode.as_deref()
            ),
            (None, Some("; first"))
        );
        assert_eq!(
            (
                settings.fan_min_speed,
                settings.close_fan_the_first_x_layers
            ),
            (80.0, 3)
        );
        assert_eq!(
            settings.sparse_infill_acceleration,
            FloatOrPercent::Percent(50.0)
        );
        assert_eq!(
            (
                settings.klipper,
                settings.accel_to_decel_factor,
                settings.pressure_advance
            ),
            (true, Some(0.4), Some(0.03))
        );

        let expand = |template: &str| edge_template::expand(template, &settings.variables).unwrap();
        assert_eq!(
            expand("M140 S{bed_temperature_initial_layer_single} T{initial_extruder}"),
            "M140 S40 T0"
        );
        assert_eq!(
            expand("M104 S{nozzle_temperature[initial_extruder] - 90} ; {curr_bed_type}"),
            "M104 S130 ; Cool Plate"
        );
        // An older name for the nozzle temperature still works.
        assert_eq!(expand("[temperature]"), "220");
        // The change G-code, as text or as Prusa's presets write it.
        for change in [r#""M600\\nG1 E0.3""#, r#"["M600\\nG1 E0.3"]"#] {
            let read = read(&format!(r#"{{"change_filament_gcode": {change}}}"#));
            assert_eq!(read.change_filament_gcode.unwrap(), "M600\nG1 E0.3");
        }
        // Lists of a value for each filament or extruder, given once.
        assert_eq!(
            expand("{first_layer_bed_temperature[0]} [first_layer_bed_temperature]"),
            "40 40"
        );
        let cut = read(r#"{"long_retractions_when_cut": "0", "hotend_cooling_rate": "2"}"#);
        assert_eq!(
            edge_template::expand(
                "{long_retractions_when_cut[1]} {hotend_cooling_rate[0]}",
                &cut.variables
            )
            .unwrap(),
            "0 2"
        );

        let off = read(r#"{"enable_pressure_advance": ["0"], "accel_to_decel_enable": "0"}"#);
        assert_eq!(
            (off.pressure_advance, off.accel_to_decel_factor, off.klipper),
            (None, None, false)
        );
    }

    #[test]
    fn filaments_override_retraction_and_z_moves_respect_the_machine() {
        let read =
            |json: &str| PrintSettings::from_settings(&Settings::from_json(json).unwrap()).unwrap();
        let settings = read(
            r#"{"retraction_length": ["0.8"], "filament_retraction_length": ["1", "2"],
                "retraction_speed": ["50"], "filament_retraction_speed": ["40"],
                "z_hop": ["0.3"], "filament_z_hop": ["nil", "0.4"],
                "deretraction_speed": ["30"], "filament_deretraction_speed": ["nil"],
                "travel_speed": "500", "travel_speed_z": "0", "machine_max_speed_z": ["20", "12"]}"#,
        );
        assert_eq!(
            (settings.retraction_length, settings.retraction_speed),
            (1.0, 40.0)
        );
        assert_eq!((settings.z_hop, settings.deretraction_speed), (0.3, 30.0));
        assert_eq!((settings.travel_speed, settings.z_speed), (500.0, 20.0));
        let own = read(
            r#"{"travel_speed": "200", "travel_speed_z": "8", "machine_max_speed_z": ["20"]}"#,
        );
        assert_eq!((own.z_speed, own.spiral_speed), (8.0, Some(8.0)));
        assert_eq!(own.z_limit, Some(20.0));
        assert_eq!(read(r#"{"travel_speed": "200"}"#).z_speed, 200.0);
    }

    #[test]
    fn a_filaments_own_overhang_speeds_replace_the_process_s() {
        let read = |own: &str| {
            let json = format!(
                r#"{{"enable_overhang_speed": "1", "bridge_speed": "50",
                    "overhang_1_4_speed": "80%", "overhang_4_4_speed": "10"{own}}}"#
            );
            PrintSettings::from_settings(&Settings::from_json(&json).unwrap()).unwrap()
        };
        let plain = read(r#", "filament_bridge_speed": ["33"]"#);
        assert_eq!(plain.bridge_speed, 50.0);
        assert_eq!(plain.overhang_speeds[0], FloatOrPercent::Percent(80.0));
        assert_eq!(plain.unsupported_speed, None);
        assert_eq!(plain.curve_speed, None);
        // The process's own for curves over air, where it slows overhangs,
        // and the filament does too where it says so itself.
        let curved =
            |more: &str| read(&format!(r#", "overhang_totally_speed": "40%"{more}"#)).curve_speed;
        assert_eq!(curved(""), Some(FloatOrPercent::Percent(40.0)));
        assert_eq!(curved(r#", "enable_overhang_speed": "0""#), None);
        let over = r#", "override_process_overhang_speed": ["1"]"#;
        assert!(curved(over).is_some());
        let off = format!(r#"{over}, "filament_enable_overhang_speed": ["0"]"#);
        assert_eq!(curved(&off), None);
        // All of them at once, the ones left out at their defaults.
        let own = read(
            r#", "override_process_overhang_speed": ["1"], "filament_overhang_1_4_speed": ["60"],
                "filament_overhang_2_4_speed": ["nil"], "filament_bridge_speed": ["33"]"#,
        );
        assert!(own.enable_overhang_speed);
        assert_eq!(
            (own.bridge_speed, own.unsupported_speed),
            (33.0, Some(10.0))
        );
        assert_eq!(
            own.overhang_speeds,
            [60.0, 0.0, 0.0, 0.0].map(FloatOrPercent::Value)
        );
        // Below half a millimetre a second the process's bridge speed.
        let off = read(
            r#", "override_process_overhang_speed": ["1"], "filament_bridge_speed": ["0"],
                "filament_enable_overhang_speed": ["0"], "filament_overhang_totally_speed": ["0"]"#,
        );
        assert!(!off.enable_overhang_speed);
        assert_eq!((off.bridge_speed, off.unsupported_speed), (50.0, None));
    }

    #[test]
    fn a_volumetric_limit_fitted_to_the_line_holds_beside_the_plain_one() {
        let read = |own: &str| {
            let json = format!(r#"{{"filament_adaptive_volumetric_speed": ["1"]{own}}}"#);
            PrintSettings::from_settings(&Settings::from_json(&json).unwrap()).unwrap()
        };
        let line = |width: f64, height: f64| Flow::new(width, height, 0.4).unwrap();
        let fit = r#", "volumetric_speed_coefficients": ["100 -10 5 1 20 -4"]"#;
        // 100·0.04 - 10·0.25 + 5·0.1 + 0.2 + 10 - 4.
        let own = read(fit);
        assert!((own.most_melted(&line(0.5, 0.2)) - 8.2).abs() < 1e-6);
        // Its own table goes before the fit, at whatever width.
        let table = read(&format!(
            r#"{fit}, "filament_adaptive_flow_table": ["0.1=4 0.3=8"]"#
        ));
        for width in [0.4, 0.5] {
            assert!((table.most_melted(&line(width, 0.2)) - 6.0).abs() < 1e-6);
        }
        // Nothing left at this width: a bad fit, which holds nothing.
        assert_eq!(own.most_melted(&line(0.05, 0.05)), 0.0);
        let both = read(&format!(r#"{fit}, "filament_max_volumetric_speed": ["6"]"#));
        assert_eq!(both.most_melted(&line(0.5, 0.2)), 6.0);
        assert_eq!(both.most_melted(&line(0.05, 0.05)), 6.0);
        for unusable in [
            "1 2 3 4 5",
            "1 2 3 4 5 6 7",
            "0 0 0 0 0 0",
            "1 2 3 4 5 x",
            "",
        ] {
            assert_eq!(volumetric_fit(unusable), None, "{unusable}");
        }
    }

    #[test]
    fn reads_seams_wipe_lift_and_cooling() {
        let read =
            |json: &str| PrintSettings::from_settings(&Settings::from_json(json).unwrap()).unwrap();
        let settings = read(
            r#"{"seam_position": "aligned_back", "seam_gap": "15%", "nozzle_diameter": ["0.4", "0.4"],
                "wipe": ["1"], "wipe_distance": ["2"], "retract_before_wipe": ["70%"], "wipe_speed": "80%",
                "travel_speed": "500", "z_hop_types": ["Auto Lift"], "travel_slope": ["3"],
                "retract_lift_below": ["269"], "retract_when_changing_layer": ["1"],
                "printable_area": ["0.5x1", "270.5x1", "270.5x271", "0.5x271"],
                "slow_down_for_layer_cooling": ["0", "1"], "slow_down_min_speed": ["40"],
                "reduce_fan_stop_start_freq": ["1"], "auxiliary_fan": "1",
                "additional_cooling_fan_speed": ["50", "25"], "resolution": "0.012"}"#,
        );
        assert_eq!(settings.seam, Seam::AlignedBack);
        assert!((settings.seam_gap - 0.06).abs() < 1e-12);
        assert_eq!(
            (
                settings.wipe,
                settings.wipe_distance,
                settings.retract_before_wipe
            ),
            (true, 2.0, 0.7)
        );
        // Wiping at the speed of the line just printed, unless told otherwise.
        assert_eq!(settings.wipe_speed, None);
        assert_eq!(
            read(r#"{"role_based_wipe_speed": "0", "wipe_speed": "80%", "travel_speed": "500"}"#)
                .wipe_speed,
            Some(400.0)
        );
        assert_eq!(
            (settings.lift, settings.retract_lift_below),
            (Lift::Auto, 269.0)
        );
        assert!(settings.retract_when_changing_layer);
        assert_eq!(settings.bed, Some([0.5, 1.0, 270.5, 271.0]));
        assert_eq!(
            (
                settings.slow_down_for_layer_cooling,
                settings.slow_down_min_speed
            ),
            (false, 40.0)
        );
        assert!(settings.reduce_fan_stop_start_freq);
        // Off for as many layers as the part fan, unless told otherwise.
        let fan = crate::AuxiliaryFan {
            index: 2,
            speed: 50,
            first_speed: 0,
            first_layers: 1,
            full_speed_layer: 0,
        };
        assert_eq!(settings.auxiliary_fans, [fan]);
        let fans = |own: &str| {
            let json = format!(
                r#"{{"auxiliary_fan": "1", "additional_cooling_fan_speed": ["50"],
                    "close_fan_the_first_x_layers": ["4"], "optional_cooling_fan_speed": ["70"]{own}}}"#
            );
            read(&json).auxiliary_fans
        };
        let fan = crate::AuxiliaryFan {
            first_layers: 4,
            ..fan
        };
        assert_eq!(fans(""), [fan]);
        // The second along with the first, or by itself.
        let second = crate::AuxiliaryFan { index: 10, ..fan };
        let synced = r#", "sync_auxiliary_fan_to_second_fan": "1""#;
        assert_eq!(fans(synced), [fan, second]);
        let own = fans(&format!(
            r#"{synced}, "aux_fan_independent_control": "1", "first_x_layer_optional_fan_speed": ["15"],
                "optional_fan_full_speed_layer": ["9"], "close_additional_fan_first_x_layers": ["0"]"#
        ));
        let first = crate::AuxiliaryFan {
            first_layers: 0,
            ..fan
        };
        let second = crate::AuxiliaryFan {
            speed: 70,
            first_speed: 15,
            first_layers: 1,
            full_speed_layer: 9,
            ..second
        };
        assert_eq!(own, [first, second]);
        // Where the printer's own time moves every rise, this one is left.
        let early = |own: &str| {
            read(&format!(r#"{{"pre_start_fan_time": ["2"]{own}}}"#)).pre_start_fan_time
        };
        assert_eq!(
            (early(""), early(r#", "fan_speedup_time": "1""#)),
            (2.0, 0.0)
        );
        assert!(
            settings.unsupported.is_empty(),
            "{:?}",
            settings.unsupported
        );

        let expand = |template: &str| edge_template::expand(template, &settings.variables).unwrap();
        assert_eq!(
            expand("{print_bed_max[0]} {print_bed_size[1]}"),
            "270.5 270"
        );
        let bambu = read(
            r#"{"outer_wall_speed": "200", "layer_height": "0.2", "nozzle_diameter": ["0.4"],
                "outer_wall_line_width": "0.42", "filament_max_volumetric_speed": ["12"],
                "chamber_temperature": ["0", "45"]}"#,
        );
        let expand = |template: &str| edge_template::expand(template, &bambu.variables).unwrap();
        // 200 mm/s of a 0.42 x 0.2 line is more than the filament melts.
        assert_eq!(expand("{outer_wall_volumetric_speed}"), "12");
        assert_eq!(expand("{overall_chamber_temperature}"), "45");
        // Nor more than its table at this height, nor than 60 mm/s of it.
        for (own, flow) in [
            (r#""filament_adaptive_volumetric_speed": ["1"]"#, 9.0),
            (r#""filament_max_print_speed": ["60"]"#, 60.0 * 0.075416),
            (r#""filament_adaptive_volumetric_speed": ["0"]"#, 12.0),
        ] {
            let own = read(&format!(
                r#"{{"outer_wall_speed": "200", "layer_height": "0.2", "nozzle_diameter": ["0.4"],
                    "outer_wall_line_width": "0.42", "filament_max_volumetric_speed": ["12"],
                    "filament_adaptive_flow_table": ["0.1=6 0.3=12"], {own}}}"#
            ));
            let said =
                edge_template::expand("{outer_wall_volumetric_speed}", &own.variables).unwrap();
            assert!((said.parse::<f64>().unwrap() - flow).abs() < 1e-3, "{said}");
        }
        assert_eq!(expand("{chamber_cooling_mode}"), "0");
        // A decimal setting written as a whole number halves as a decimal
        // (the P2S start G-code's `filament_max_volumetric_speed[..]/2`); a
        // whole-number one as a whole number.
        assert_eq!(expand("{filament_max_volumetric_speed[0]/8}"), "1.5");
        assert_eq!(expand("[filament_max_volumetric_speed]"), "12");
        let whole = read(r#"{"nozzle_temperature": ["215"]}"#);
        assert_eq!(
            edge_template::expand("{nozzle_temperature[0]/2}", &whole.variables).unwrap(),
            "107"
        );
        let slots = read(
            r#"{"filament_type": ["PLA", "PLA", "PETG"], "filament_volume_type": ["standard", "high_flow"]}"#,
        );
        assert_eq!(
            edge_template::expand("{filament_volume_type_list}", &slots.variables).unwrap(),
            "standard,high_flow,standard"
        );
        let pla = read(r#"{"temperature_vitrification": ["45", "100"]}"#);
        assert_eq!(
            edge_template::expand("{chamber_cooling_mode}", &pla.variables).unwrap(),
            "2"
        );
    }

    #[test]
    fn settings_not_honoured_are_listed_not_hidden() {
        let read =
            |json: &str| PrintSettings::from_settings(&Settings::from_json(json).unwrap()).unwrap();
        let settings = read(
            r#"{"wall_sequence": "outer wall last", "seam_position": "hidden", "curr_bed_type": "Glass"}"#,
        );
        assert_eq!(settings.wall_order, WallOrder::InnerOuter);
        assert_eq!(
            read(r#"{"wall_sequence": "inner-outer-inner wall"}"#).wall_order,
            WallOrder::InnerOuterInner
        );
        let seams = read(r#"{"seam_position": "random", "staggered_inner_seams": "1"}"#);
        assert_eq!(
            (seams.seam, seams.staggered_inner_seams),
            (Seam::Random, true)
        );
        assert!(seams.unsupported.is_empty());
        assert_eq!(settings.bed_temperature, None);
        assert_eq!(settings.unsupported.len(), 3);
        assert!(
            PrintSettings::from_settings(
                &Settings::from_json(r#"{"travel_speed": "fast"}"#).unwrap()
            )
            .is_err()
        );
    }

    #[test]
    fn settings_are_listed_for_the_file_without_what_is_private() {
        let settings = PrintSettings::from_settings(
            &Settings::from_json(
                r#"{"filament_type": ["PLA", "PETG"], "nozzle_diameter": ["0.4", "0.4"],
                    "filament_settings_id": ["Generic PLA", "Generic PETG"],
                    "filament_notes": ["", ""], "z_hop_types": ["Auto Lift", "Auto Lift"],
                    "printable_area": ["0x0", "270x0", "270x270", "0x270"],
                    "print_settings_id": "0.20 Standard @Snapmaker U1 (0.4 nozzle)",
                    "accel_to_decel_factor": "50%", "retraction_length": ["0.8", "nil"],
                    "machine_end_gcode": "PRINT_END\nTIMELAPSE_STOP",
                    "printhost_apikey": "secret", "print_host": "192.168.1.20",
                    "printhost_password": "secret", "name": "project_settings", "from": "project",
                    "different_settings_to_system": ["brim_type;enable_support", "", "z_hop"]}"#,
            )
            .unwrap(),
        )
        .unwrap();
        let listed: Vec<(&str, &str)> = settings
            .config
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect();
        assert_eq!(
            listed,
            [
                ("accel_to_decel_factor", "50%"),
                // An entry holding ";" in quotes (aceRage/EdgeSlicer#1035),
                // so it reads back as one.
                (
                    "different_settings_to_system",
                    "\"brim_type;enable_support\";;z_hop"
                ),
                ("filament_notes", ";"),
                ("filament_settings_id", "\"Generic PLA\";\"Generic PETG\""),
                ("filament_type", "PLA;PETG"),
                ("machine_end_gcode", "PRINT_END\\nTIMELAPSE_STOP"),
                ("nozzle_diameter", "0.4,0.4"),
                (
                    "print_settings_id",
                    "0.20 Standard @Snapmaker U1 (0.4 nozzle)"
                ),
                ("printable_area", "0x0,270x0,270x270,0x270"),
                ("retraction_length", "0.8,0.8"),
                ("z_hop_types", "Auto Lift,Auto Lift"),
            ]
        );
    }

    #[test]
    fn a_filaments_own_length_at_a_tool_change_replaces_the_printers() {
        let read = |own: &str| {
            let json = format!(
                r#"{{"retract_length_toolchange": ["1.4"], "filament_retract_length_toolchange": ["{own}"]}}"#
            );
            PrintSettings::from_settings(&Settings::from_json(&json).unwrap())
                .unwrap()
                .retract_length_toolchange
        };
        assert_eq!(read("5.004"), 5.004);
        assert_eq!(read("nil"), 1.4);
    }

    #[test]
    fn templates_are_told_which_presets_were_chosen() {
        let settings = PrintSettings::from_settings(
            &Settings::from_json(
                r#"{"printer_settings_id": "Snapmaker A350 (0.4 nozzle)", "print_settings_id": "0.20 Standard",
                    "filament_settings_id": ["PLA", "PETG"]}"#,
            )
            .unwrap(),
        )
        .unwrap();
        let text = "[printer_preset]|[print_preset]|{filament_preset[1]}";
        assert_eq!(
            edge_template::expand(text, &settings.variables).unwrap(),
            "Snapmaker A350 (0.4 nozzle)|0.20 Standard|PETG"
        );
    }

    #[test]
    fn a_filaments_retraction_is_what_templates_read() {
        let read =
            |json: &str| PrintSettings::from_settings(&Settings::from_json(json).unwrap()).unwrap();
        // Bambu Lab's: the long retraction when cutting is the filament's
        // where the printer says so (2), and on only with a distance.
        let settings = read(
            r#"{"enable_long_retraction_when_cut": "2", "long_retractions_when_cut": ["0"],
                "retraction_distances_when_cut": ["18"], "filament_long_retractions_when_cut": ["1", "1", "nil"],
                "filament_retraction_distances_when_cut": ["18", "0", "nil"],
                "retraction_length": ["0.8"], "filament_retraction_length": ["nil", "1.2", "nil"],
                "z_hop_types": ["Auto Lift"], "filament_z_hop_types": ["nil", "Spiral Lift", "nil"]}"#,
        );
        let list = |name: &str| -> Vec<String> {
            settings
                .variables
                .list(name)
                .unwrap()
                .iter()
                .map(Value::to_string)
                .collect()
        };
        assert_eq!(list("long_retractions_when_cut"), ["1", "0", "0"]);
        assert_eq!(list("retraction_distances_when_cut"), ["18", "0", "18"]);
        assert_eq!(list("retraction_length"), ["0.8", "1.2", "0.8"]);
        // A list of choices reads as each choice's number.
        assert_eq!(list("z_hop_types"), ["0", "3", "0"]);
        // The H2D's and the H2C's presets write the level as a list of one,
        // and the printer's pair once for each kind of nozzle.
        let settings = read(
            r#"{"enable_long_retraction_when_cut": ["2"], "long_retractions_when_cut": ["0", "0", "0"],
                "retraction_distances_when_cut": ["10", "10", "10"],
                "filament_long_retractions_when_cut": ["1", "nil"],
                "filament_retraction_distances_when_cut": ["2", "nil"]}"#,
        );
        let list = |name: &str| -> Vec<String> {
            (settings.variables.list(name).unwrap().iter())
                .map(Value::to_string)
                .collect()
        };
        assert_eq!(list("long_retractions_when_cut"), ["1", "0"]);
        assert_eq!(list("retraction_distances_when_cut"), ["2", "10"]);
        // Anywhere else the printer's own pair stands.
        let settings = read(
            r#"{"enable_long_retraction_when_cut": "0", "long_retractions_when_cut": ["1"],
                "retraction_distances_when_cut": ["18"], "filament_long_retractions_when_cut": ["0"]}"#,
        );
        let on: Vec<String> = (settings
            .variables
            .list("long_retractions_when_cut")
            .unwrap()
            .iter())
        .map(Value::to_string)
        .collect();
        assert_eq!(on, ["1"]);
    }

    #[test]
    fn who_keeps_a_speed_override() {
        for (own, kept) in [
            (r#"{}"#, false),
            (r#"{"gcode_flavor": "marlin"}"#, true),
            (r#"{"gcode_flavor": "marlin2"}"#, true),
            (r#"{"gcode_flavor": "klipper"}"#, false),
            (
                r#"{"gcode_flavor": "klipper", "printer_model": "Snapmaker U1"}"#,
                true,
            ),
            (
                r#"{"gcode_flavor": "klipper", "printer_model": "Snapmaker J1"}"#,
                false,
            ),
        ] {
            let read = Settings::from_json(own).unwrap();
            assert_eq!(
                PrintSettings::from_settings(&read).unwrap().speed_backup,
                kept,
                "{own}"
            );
        }
    }

    #[test]
    fn a_marlin_printer_is_told_its_limits() {
        let read =
            |json: &str| PrintSettings::from_settings(&Settings::from_json(json).unwrap()).unwrap();
        let limits = r#""machine_max_acceleration_x": ["20000"], "machine_max_acceleration_y": ["20000"],
            "machine_max_acceleration_z": ["500"], "machine_max_acceleration_e": ["5000"],
            "machine_max_speed_x": ["500"], "machine_max_speed_y": ["500"], "machine_max_speed_z": ["20"],
            "machine_max_speed_e": ["30"], "machine_max_acceleration_extruding": ["20000"],
            "machine_max_acceleration_retracting": ["5000"], "machine_max_acceleration_travel": ["9000"],
            "machine_max_jerk_x": ["9"], "machine_max_jerk_y": ["9"], "machine_max_jerk_z": ["3"],
            "machine_max_jerk_e": ["2.5"]"#;
        let marlin = read(&format!(r#"{{"gcode_flavor": "marlin", {limits}}}"#));
        assert_eq!(
            marlin.machine_envelope.as_deref(),
            Some(
                "M201 X20000 Y20000 Z500 E5000\nM203 X500 Y500 Z20 E30\nM204 P20000 R5000 T20000\n\
                 M205 X9.00 Y9.00 Z3.00 E2.50 ; sets the jerk limits, mm/sec\n"
            )
        );
        let klipper = read(&format!(r#"{{"gcode_flavor": "klipper", {limits}}}"#));
        assert_eq!(klipper.machine_envelope, None);
        let kept = read(&format!(
            r#"{{"gcode_flavor": "marlin", "emit_machine_limits_to_gcode": "0", {limits}}}"#
        ));
        assert_eq!(kept.machine_envelope, None);
    }

    #[test]
    fn a_bambu_lab_printers_own_settings_are_read() {
        let read =
            |json: &str| PrintSettings::from_settings(&Settings::from_json(json).unwrap()).unwrap();
        let a1 = read(
            r#"{"printer_model": "Bambu Lab A1", "printer_structure": "i3", "extruder_offset": ["0x2"],
                "enable_power_loss_recovery": "enable", "scan_first_layer": "1",
                "time_lapse_gcode": "M971 S11 C11 O0"}"#,
        );
        assert!(a1.bambu && a1.scan_first_layer);
        assert_eq!(a1.extruder_offset, [0.0, 2.0]);
        assert_eq!(
            a1.power_loss_recovery.unwrap().0,
            "; open powerlost recovery\nM1003 S1\n"
        );
        assert_eq!(a1.time_lapse.unwrap().1, Timelapse::Traditional);
        // By object it takes none.
        let a1 = read(
            r#"{"printer_model": "Bambu Lab A1", "printer_structure": "i3",
                "print_sequence": "by object", "time_lapse_gcode": "M971 S11 C11 O0"}"#,
        );
        assert_eq!(a1.time_lapse, None);
        let x1 = read(
            r#"{"printer_model": "Bambu Lab X1 Carbon", "printer_structure": "corexy", "time_lapse_gcode": "M971"}"#,
        );
        assert_eq!(
            x1.time_lapse.unwrap().1,
            Timelapse::LayerStart { bambu: true }
        );
        let u1 = read(
            r#"{"printer_model": "Snapmaker U1", "gcode_flavor": "marlin2", "enable_power_loss_recovery": "enable"}"#,
        );
        assert!(!u1.bambu);
        assert_eq!(u1.power_loss_recovery, Some(("M413 S1\n", "M413 S0\n")));
    }

    /// Every retraction setting a filament has of its own takes the
    /// printer's place for it, and `nil` leaves the printer's
    /// (PrintApply.cpp `print_config_diffs`, PrintConfig.cpp
    /// `m_extruder_retract_keys`).
    /// A list with fewer entries than filaments gives its first to those it
    /// has none for (Config.hpp `ConfigOptionVector::get_at`).
    #[test]
    fn a_filament_past_a_list_s_end_reads_its_first_entry() {
        let settings = Settings::from_json(
            r#"{"nozzle_temperature": ["210", "240"], "filament_flow_ratio": ["0.9", "1.1"],
                "filament_start_gcode": ["; A", "; B"], "retraction_length": ["0.8"],
                "filament_retraction_length": ["0.4", "1.6"]}"#,
        )
        .unwrap();
        let read = |filament: usize| {
            let s = PrintSettings::for_filament(&settings, filament).unwrap();
            let start = s.filament_start_gcode.clone().unwrap_or_default();
            (s.nozzle_temperature, s.retraction_length, start)
        };
        assert_eq!(read(1).1, 1.6);
        assert_ne!(read(0), read(1));
        assert_eq!(read(2), read(0));
    }

    #[test]
    fn a_filaments_own_retraction_takes_the_printers_place() {
        let settings = Settings::from_json(
            r#"{"nozzle_diameter": ["0.4", "0.4"], "filament_diameter": ["1.75", "1.75"],
                "retraction_length": ["0.8", "0.9"], "z_hop": ["0.4", "0.4"],
                "z_hop_types": ["Auto Lift", "Auto Lift"], "wipe": ["1", "1"],
                "retract_when_changing_layer": ["1", "1"], "retract_before_wipe": ["70%", "70%"],
                "retract_after_wipe": ["0%", "0%"], "retract_lift_above": ["0", "0"],
                "retract_lift_below": ["269", "269"], "travel_slope": ["3", "3"],
                "retract_length_toolchange": ["10", "10"],
                "filament_retraction_length": ["nil", "1.5"], "filament_z_hop": ["nil", "0.2"],
                "filament_z_hop_types": ["nil", "Normal Lift"], "filament_wipe": ["nil", "0"],
                "filament_retract_when_changing_layer": ["nil", "0"],
                "filament_retract_before_wipe": ["nil", "0%"],
                "filament_retract_after_wipe": ["nil", "20%"],
                "filament_retract_lift_above": ["nil", "1"],
                "filament_retract_lift_below": ["nil", "5"], "filament_travel_slope": ["nil", "7"],
                "filament_retract_length_toolchange": ["nil", "4"],
                "filament_retract_lift_enforce": ["nil", "Top Only"]}"#,
        )
        .unwrap();
        let read = |filament: usize| {
            let s = PrintSettings::for_filament(&settings, filament).unwrap();
            let lengths = [
                s.retraction_length,
                s.z_hop,
                s.retract_before_wipe,
                s.retract_after_wipe,
                s.retract_lift_above,
                s.retract_lift_below,
                s.travel_slope,
                s.retract_length_toolchange,
            ];
            let flags = (s.lift, s.wipe, s.retract_when_changing_layer);
            assert!(!(s.unsupported.iter()).any(|note| note.starts_with("retract_lift")));
            (lengths, flags, s.lift_over)
        };
        assert_eq!(
            read(0),
            (
                [0.8, 0.4, 0.7, 0.0, 0.0, 269.0, 3.0, 10.0],
                (Lift::Auto, true, true),
                LiftOver::All
            )
        );
        assert_eq!(
            read(1),
            (
                [1.5, 0.2, 0.0, 0.2, 1.0, 5.0, 7.0, 4.0],
                (Lift::Normal, false, false),
                LiftOver::Top
            )
        );
        // Templates are still given every filament's.
        let first = PrintSettings::for_filament(&settings, 1).unwrap();
        let listed: Vec<String> = (first.variables.list("retraction_length").unwrap().iter())
            .map(ToString::to_string)
            .collect();
        assert_eq!(listed, ["0.8", "1.5"]);
    }

    /// Each filament says for itself whether its pressure advance is set
    /// (GCode.cpp `set_filament_pressure_advance`).
    #[test]
    fn each_filament_has_its_own_pressure_advance_switch() {
        let advances = |switches: &str| -> Vec<(Option<f64>, bool)> {
            let settings = Settings::from_json(&format!(
                r#"{{"enable_pressure_advance": {switches}, "pressure_advance": ["0.03", "0.05"],
                    "adaptive_pressure_advance": ["1", "1"],
                    "adaptive_pressure_advance_model": ["0.04,3,1000\n0.03,9,1000", "0.04,3,1000\n0.03,9,1000"]}}"#
            ))
            .unwrap();
            (0..2)
                .map(|filament| PrintSettings::for_filament(&settings, filament).unwrap())
                .map(|s| (s.pressure_advance, s.adaptive_advance.is_some()))
                .collect()
        };
        assert_eq!(
            advances(r#"["0", "1"]"#),
            [(None, false), (Some(0.05), true)]
        );
        assert_eq!(
            advances(r#"["1", "0"]"#),
            [(Some(0.03), true), (None, false)]
        );
    }

    /// Each filament's widths are listed where one reads otherwise than the
    /// plate's, or where a nozzle has a process of its own, and not where
    /// all are the same share of nozzles of two sizes.
    #[test]
    fn widths_in_the_same_share_are_not_listed_for_each_filament() {
        let listed = |own: &str, more: &str| {
            let json = format!(
                r#"{{"outer_wall_line_width": "105%", "nozzle_outer_wall_line_width": {own}{more}}}"#
            );
            let settings = Settings::from_json(&json).unwrap();
            listed_per_nozzle(&settings, "nozzle_outer_wall_line_width")
        };
        assert!(!listed(r#"["105%", "105%"]"#, ""));
        assert!(listed(r#"["105%", "0.62"]"#, ""));
        let process = r#", "nozzle_region_values": ["", "wall_loops = 4"]"#;
        assert!(listed(r#"["105%", "105%"]"#, process));
        assert!(!listed("[]", process));
    }

    #[test]
    fn the_acceleration_near_overhangs_is_the_walls_share_and_no_higher() {
        let read = |more: &str| {
            let json = format!(
                r#"{{"default_acceleration": ["10000"], "outer_wall_acceleration": ["5000"], "machine_max_jerk_x": ["9", "12"], {more}}}"#
            );
            PrintSettings::from_settings(&Settings::from_json(&json).unwrap())
                .unwrap()
                .overhang_ramp
                .map(|ramp| (ramp.acceleration, ramp.corner))
        };
        let asked = |value: &str| read(&format!(r#""overhang_ramp_acceleration": ["{value}"]"#));
        assert_eq!(asked("0"), None);
        assert_eq!(asked("30%"), Some((1500.0, 12.0)));
        assert_eq!(asked("2000"), Some((2000.0, 12.0)));
        assert_eq!(asked("30"), Some((500.0, 12.0)));
        assert_eq!(asked("6000"), None);
        let two = r#""overhang_ramp_acceleration": ["2000"]"#;
        assert_eq!(read(&format!(r#"{two}, "spiral_mode": "1""#)), None);
        assert_eq!(
            read(&format!(
                r#"{two}, "default_jerk": ["7"], "outer_wall_jerk": ["8"]"#
            )),
            Some((2000.0, 8.0))
        );
    }
}

/// The last filament unloaded over the reference's own prime tower once
/// the print is done (GCode.cpp `WipeTowerIntegration::finalize`).
#[derive(Clone, Debug, PartialEq)]
pub struct FinalPurge {
    /// Where the nozzle goes over the tower.
    pub start: Point2,
    /// Down onto the tower to ram the filament there, where it clears the
    /// print; none to unload where the nozzle is, at the print's height.
    pub drop: Option<PurgeDrop>,
    /// Without a drop, how a printer of one nozzle that rams puts the
    /// filament away there: as after a ram, with nothing rammed.
    pub still: Option<PutAway>,
}

/// A filament drawn up out of the nozzle, cooled and parked.
#[derive(Clone, Debug, PartialEq)]
pub struct PutAway {
    pub from: Point2,
    pub moves: Vec<edge_extrusion::SwapMove>,
    /// Where the nozzle then waits.
    pub park: Point2,
}

/// The final purge's ram on the tower.
#[derive(Clone, Debug, PartialEq)]
pub struct PurgeDrop {
    /// The top of the tower's layer it is laid on, in mm.
    pub z: f64,
    pub lines: Vec<ExtrusionPath>,
    /// How fast the lines are laid, in mm a second.
    pub speed: f64,
    /// On a printer of one nozzle, the filament rammed and put away move by
    /// move in place of the lines.
    pub moves: Vec<edge_extrusion::SwapMove>,
    /// Where the nozzle then waits, clear of them.
    pub park: Point2,
}
