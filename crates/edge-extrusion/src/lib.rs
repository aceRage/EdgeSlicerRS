//! What the printer lays down: the cross-section of an extruded line and the
//! paths lines follow. Perimeters and infill produce these; G-code export
//! consumes them.

use std::f64::consts::PI;

use edge_config::{ConfigError, FloatOrPercent, Settings};
use edge_geom::{Coord, ExPolygon, Point2, Polygon, UNITS_PER_MM};

mod bridge_width;
mod chain;
mod chain_points;
mod exchange;
mod feature_lines;
mod nearest;

pub use bridge_width::{bridge_line_width, check_bridge_line_width};
pub use chain::{chain, chain_open};
pub use chain_points::chain_points;
pub use feature_lines::{
    Feature, FeatureLines, FeatureTexts, KEYS as FEATURE_LINE_KEYS, set_feature_lines,
};

#[derive(Debug, PartialEq, thiserror::Error)]
pub enum FlowError {
    #[error("layer height {0} mm is not positive")]
    InvalidHeight(f64),
    #[error("a {width} mm line is too narrow for a {height} mm layer")]
    TooNarrow { width: f64, height: f64 },
}

/// Air left between neighbouring bridge threads, in mm (Flow.hpp).
pub const BRIDGE_EXTRA_SPACING: f64 = 0.05;

/// Share of the nominal spacing two neighbouring lines may give up before
/// there is no room for both (libslic3r.h, `INSET_OVERLAP_TOLERANCE`).
pub const INSET_OVERLAP_TOLERANCE: f64 = 0.4;

/// The cross-section of one extruded line: a rectangle with semicircular
/// ends, `width` across and `height` tall. Formulas follow the reference's
/// Flow.cpp, computed in `f64` where it uses `f32`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flow {
    /// Width of the line in mm, edge to edge.
    pub width: f64,
    /// Layer height in mm.
    pub height: f64,
    /// Distance in mm between the centres of two adjacent lines. Less than
    /// the width, because the rounded edges of neighbours overlap.
    pub spacing: f64,
    pub nozzle_diameter: f64,
}

impl Flow {
    pub fn new(width: f64, height: f64, nozzle_diameter: f64) -> Result<Self, FlowError> {
        if height.is_nan() || height <= 0.0 {
            return Err(FlowError::InvalidHeight(height));
        }
        let spacing = width - height * (1.0 - 0.25 * PI);
        if spacing.is_nan() || spacing <= 0.0 {
            return Err(FlowError::TooNarrow { width, height });
        }
        Ok(Self {
            width,
            height,
            spacing,
            nozzle_diameter,
        })
    }

    /// The width used when a line width setting is left at zero.
    pub fn auto_width(nozzle_diameter: f64) -> f64 {
        1.125 * nozzle_diameter
    }

    /// The same of a support line, which is as wide as the nozzle and no
    /// wider (Flow.cpp `auto_extrusion_width`).
    pub fn auto_support_width(nozzle_diameter: f64) -> f64 {
        nozzle_diameter
    }

    /// Builds a flow from line width settings, in the reference's order of
    /// precedence (`PrintRegion::flow`, then `Flow::new_from_config_width`):
    /// the first layer's own width, the role's width, the general line
    /// width, and last `auto_width`. A width of zero means "not set"; a
    /// percentage is of the nozzle diameter.
    pub fn from_widths(
        widths: &LineWidths,
        role_width: FloatOrPercent,
        auto_width: f64,
        height: f64,
        first_layer: bool,
    ) -> Result<Self, FlowError> {
        let is_set = |width: FloatOrPercent| match width {
            FloatOrPercent::Value(value) | FloatOrPercent::Percent(value) => value > 0.0,
        };
        let chosen = if first_layer && is_set(widths.initial_layer_line_width) {
            widths.initial_layer_line_width
        } else if is_set(role_width) {
            role_width
        } else {
            widths.line_width
        };
        let width = if is_set(chosen) {
            of_nozzle(chosen, widths.nozzle_diameter)
        } else {
            auto_width
        };
        Self::new(width, height, widths.nozzle_diameter)
    }

    /// The same layer and nozzle with lines this far apart, each as wide
    /// as fills that spacing (`Flow::with_spacing`).
    pub fn with_spacing(&self, spacing: f64) -> Result<Self, FlowError> {
        self.with_width(Self::width_of_spacing(spacing, self.height))
    }

    /// How wide a line is that fills a spacing, on a layer so high
    /// (`Flow::rounded_rectangle_extrusion_width_from_spacing`).
    pub fn width_of_spacing(spacing: f64, height: f64) -> f64 {
        spacing + height * (1.0 - 0.25 * PI)
    }

    /// The same layer and nozzle with a different line width.
    pub fn with_width(&self, width: f64) -> Result<Self, FlowError> {
        Self::new(width, self.height, self.nozzle_diameter)
    }

    /// This line as it is laid over air (`LayerRegion::bridging_flow`).
    /// `thick` is the round thread of the nozzle's own bore, `ratio` times
    /// its section. Otherwise the line is given `ratio` times its plastic
    /// (`Flow::with_cross_section`): less by narrowing it, its spacing
    /// following its width, or by making it a round thread once it would
    /// be narrower than it is tall; more by letting it stand taller once
    /// it fills its spacing.
    pub fn bridging(&self, ratio: f64, thick: bool) -> Self {
        if thick {
            let diameter = ratio.max(0.0).sqrt() * self.nozzle_diameter;
            return Self {
                width: diameter,
                height: diameter,
                spacing: diameter + BRIDGE_EXTRA_SPACING,
                nozzle_diameter: self.nozzle_diameter,
            };
        }
        let area = self.mm3_per_mm();
        let wanted = area * ratio;
        if wanted > area + 1e-9 {
            if wanted / self.height > self.spacing {
                let height = wanted / self.spacing;
                return Self {
                    width: self.spacing + height * (1.0 - 0.25 * PI),
                    height,
                    ..*self
                };
            }
            return *self;
        }
        if wanted < area - 1e-9 {
            let width = self.width - (area - wanted) / self.height;
            if width > self.height {
                return Self {
                    width,
                    spacing: width - self.height * (1.0 - 0.25 * PI),
                    ..*self
                };
            }
            let thread = 2.0 * (wanted / PI).sqrt();
            return Self {
                width: thread,
                height: thread,
                ..*self
            };
        }
        *self
    }

    /// This line with `share` of its plastic, in a layer that much thinner
    /// (GCode.cpp `apply_local_z_flow_height_override`). Its spacing stays, so
    /// that beside its neighbours it fills as much of its layer as the whole
    /// line does of the whole one; a round thread stays round.
    pub fn shared(&self, share: f64) -> Self {
        if (self.width - self.height).abs() < 1e-9 {
            let thread = self.width * share.max(0.0).sqrt();
            return Self {
                width: thread,
                height: thread,
                ..*self
            };
        }
        let height = self.height * share;
        Self {
            width: self.width - (self.height - height) * (1.0 - 0.25 * PI),
            height,
            ..*self
        }
    }

    /// Plastic laid down per mm of travel, in mm³.
    pub fn mm3_per_mm(&self) -> f64 {
        self.height * (self.width - self.height * (1.0 - 0.25 * PI))
    }

    /// In whole units as the reference has it (`Flow::scaled_width`): its
    /// widths are floats and what is over a unit is dropped, so 0.42 mm is
    /// 419 999 nm. A nanometre shows nowhere, but it settles which of two
    /// equally far points of a round outline goes when it is simplified.
    pub fn scaled_width(&self) -> Coord {
        whole_units(self.width as f32)
    }

    /// As [`Flow::scaled_width`] (`Flow::scaled_spacing`).
    pub fn scaled_spacing(&self) -> Coord {
        whole_units(self.float_spacing())
    }

    /// The spacing as the reference's floats have it, which now and then is
    /// not the nearest float to `spacing`. A line's is one fused step, as
    /// the reference's build for ARM takes it; one for x86 rounds twice and
    /// has a unit more or less at one width and height in several hundred.
    pub fn float_spacing(&self) -> f32 {
        let (width, height) = (self.width as f32, self.height as f32);
        if self.spacing == self.width - self.height * (1.0 - 0.25 * PI) {
            (-height).mul_add((1.0 - 0.25 * PI) as f32, width)
        } else if self.spacing == self.width + BRIDGE_EXTRA_SPACING {
            (f64::from(width) + BRIDGE_EXTRA_SPACING) as f32
        } else {
            self.spacing as f32
        }
    }

    /// From the middle of this line to the middle of one of `other` laid
    /// beside it, in whole units (`scaled<coord_t>` of a float).
    pub fn scaled_spacing_to(&self, other: &Self) -> Coord {
        whole_units_in_floats(0.5 * (self.float_spacing() + other.float_spacing()))
    }

    /// As [`Flow::scaled_spacing_to`] with the lines edge to edge.
    pub fn scaled_width_to(&self, other: &Self) -> Coord {
        whole_units_in_floats(0.5 * (self.width as f32 + other.width as f32))
    }
}

/// A line width given for a nozzle: a share of it is taken of the nozzle's
/// size in single precision and kept so, as the reference does
/// (`Flow::new_from_config_width`). 105% of 0.4 mm comes a hair wider there
/// than 0.42 mm told outright, and a tree support may stand elsewhere for it.
fn of_nozzle(width: FloatOrPercent, nozzle_diameter: f64) -> f64 {
    match width {
        FloatOrPercent::Value(width) => width,
        FloatOrPercent::Percent(_) => {
            f64::from(width.resolve(f64::from(nozzle_diameter as f32)) as f32)
        }
    }
}

/// `coord_t(scale_(mm))` of a float.
fn whole_units(mm: f32) -> Coord {
    (f64::from(mm) / 0.000_001) as Coord
}

/// `scaled<coord_t>(mm)` of a float, which divides in floats.
fn whole_units_in_floats(mm: f32) -> Coord {
    (mm / 0.000_001) as Coord
}

/// The width settings every role falls back on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineWidths {
    /// Used wherever a role's own width is not set.
    pub line_width: FloatOrPercent,
    /// Replaces every width on the first layer when set.
    pub initial_layer_line_width: FloatOrPercent,
    pub nozzle_diameter: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    /// The wall that forms the visible surface.
    ExternalPerimeter,
    /// Walls behind the external one.
    Perimeter,
    /// A stretch of wall with nothing under it, printed as a bridge.
    OverhangPerimeter,
    /// A stretch of wall over air with support material under it, printed as
    /// the wall it is part of (`over_support_surfaces`).
    OverSupportPerimeter,
    /// Partial fill inside the part.
    SparseInfill,
    /// Full fill inside the part, backing up a top or bottom surface.
    SolidInfill,
    /// The topmost, visible fill.
    TopSolidInfill,
    /// Fill resting on the bed.
    BottomSurface,
    /// Fill over air with support material under it, laid as a bottom surface
    /// (`over_support_surfaces`).
    BottomOverSupport,
    /// Lines laid again over a finished surface, close together and with
    /// next to no plastic, to smooth it (the reference's `erIroning`).
    Ironing,
    /// Fill laid over air.
    BridgeInfill,
    /// Solid fill laid across the sparse fill beneath it, the first layer
    /// of a shell that closes over it.
    InternalBridge,
    /// A line of whatever width fills a gap too narrow for a wall.
    GapFill,
    /// Loops around the print that prime the nozzle and show the bed is level.
    Skirt,
    /// Loops against the first layer's outline that hold the part down.
    Brim,
    /// Scaffolding under an overhang, made to break away.
    Support,
    /// The dense top of a support, which the part rests on.
    SupportInterface,
    /// Such a top gone over again to smooth it (`support_ironing`).
    SupportIroning,
    /// The prime tower: where a nozzle just brought into use is primed.
    PrimeTower,
    /// The first line a fresh nozzle lays on the tower, put down slowly.
    PrimeLine,
}

/// Which of what hangs over air on a layer comes to lie on support material
/// (Print.hpp `OverSupportSettings`, `over_support_below`).
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Landing {
    /// None of it: every overhang is over air.
    #[default]
    Nowhere,
    /// All of it.
    Everywhere,
    /// What lies within these areas.
    On(Vec<ExPolygon>),
    /// All but what lies within these areas.
    Off(Vec<ExPolygon>),
}

/// An open line: the centre line the nozzle follows and what it extrudes.
#[derive(Clone, Debug, PartialEq)]
pub struct ExtrusionPath {
    pub points: Vec<Point2>,
    pub role: Role,
    pub flow: Flow,
    /// Laid straight after the path before it in its list, and from its
    /// first point to its last: where the order lines go down in is part
    /// of the pattern, as in a surface swept from one side to the other.
    /// A path without this may be taken in any order and from either end.
    pub in_turn: bool,
    /// Which area of its layer the path helps to fill, from 1; 0 for a
    /// path that stands by itself (the reference's collection of
    /// extrusions for a surface). The lines of an island are chained
    /// whatever their areas; the number says which gap lines belong among
    /// lines laid in turn. Numbers from [`Self::LOOPED`] up are kept for
    /// areas filled with loops.
    pub part: u32,
}

/// The lines a tower's text and the file carry round what a layer's time is
/// evened out on (ConsistentLayerTime.hpp `CLT_PACE_START_TAG`, WipeTower.cpp
/// `time_tower_visit`), as the reference has them.
pub mod tower_marks {
    pub const PACE_START: &str = ";CLT_PACE_START\n";
    pub const PACE_END: &str = ";CLT_PACE_END\n";
    pub const LAST_LOOP: &str = ";CLT_CONDITIONING_LOOP\n";
    /// How far down a scrape on the tower's side goes and what it comes up
    /// to, and where the filament is pushed on again after it (WipeTower.cpp
    /// `toolchange_side_scrape`; put in by GCode.cpp `append_tcr`).
    pub const SCRAPE_LOW: &str = "[wipe_tower_scrape_z_low]";
    pub const SCRAPE_TOP: &str = "[wipe_tower_scrape_z_top]";
    pub const SCRAPED: &str = "[wipe_tower_deretract_gcode]\n";
}

impl ExtrusionPath {
    /// Part numbers from here up are areas filled with loops along
    /// their outline, not with straight lines across them: the narrow
    /// solid areas of `detect_narrow_internal_solid_infill`. Their
    /// paths are solid fill in everything but how short a stretch of
    /// one may be, which says nothing of the size of the area.
    pub const LOOPED: u32 = 1 << 31;
    /// The part number of a prime tower's wall, in one piece or cut by
    /// the gaps a nozzle comes in through: laid as one, in the order its
    /// pieces are given, crossing each gap with the filament pulled back
    /// (WipeTower2.cpp `generate_path`). The tower's lines are then all
    /// laid in the order given, each from its first point, as the
    /// reference's tower lays them (`finish_layer`).
    pub const TOWER_WALL: u32 = 1;
    /// The part number of such a tower's frame and fill.
    pub const TOWER_FILL: u32 = 2;
    /// The part number of a loop of such a tower's brim.
    pub const TOWER_BRIM: u32 = 3;
    /// The part number of the way such a tower's writer goes between its
    /// lines: travelled through, point by point, and not laid.
    pub const TOWER_WAY: u32 = 4;
    /// The part numbers of the loops inside such a tower's wall that a
    /// layer's time is evened out on (`consistent_layer_time_tower`): those
    /// that are slowed for it, and the last, which brings the nozzle back
    /// to what the part's outer walls take.
    pub const TOWER_LOOP: u32 = 5;
    pub const TOWER_LAST: u32 = 6;
    /// Set on the part number of an area whose lines may be taken in any
    /// order but each only from its first point: a sparse grid, whose
    /// lines the reference marks as not to be turned (Fill.cpp
    /// `make_fills`, `params.can_reverse = false` for `ipGrid`, and
    /// FillBase.cpp `set_reverse`). By itself on a stretch of a wall that is
    /// laid in several, each the way round the wall goes.
    pub const KEPT_WAY: u32 = 1 << 30;
    /// Set on the part number of a bridge laid in waves, each line held by
    /// the one before it: laid before the walls of its island, which hold
    /// on to it, and at a speed of its own (`wave_bridge_speed`;
    /// ExtrusionEntityCollection.hpp `print_before_walls`).
    pub const WAVES: u32 = 1 << 29;
    /// Set with [`Self::KEPT_WAY`] on a line of a bridge that hangs on the
    /// one before it, in the order the bridge asks for: the nozzle is not
    /// wiped back over it, soft and in the air as it is (GCode.cpp
    /// `extrude_infill`). A line laid in turn for its look alone, as a
    /// monotonic one is, has only the other.
    pub const HANGING: u32 = 1 << 28;
    /// Set on the part number of the solid band behind light walls
    /// (ExtrusionEntityCollection.hpp `light_wall_band`): laid in the walls'
    /// filament, and never with what is flushed.
    pub const BAND: u32 = 1 << 26;
    /// The part number of a further piece of the loop of a tower's brim
    /// before it, where a gap cuts the loop ([`Self::TOWER_BRIM`]): the
    /// gap is crossed as one in the wall is.
    pub const TOWER_BRIM_ON: u32 = 7;
    /// All that may be set on a part number.
    pub const PART_FLAGS: u32 =
        Self::LOOPED | Self::KEPT_WAY | Self::WAVES | Self::HANGING | Self::BAND;
    /// Set on the part number of a support line that goes once round and is
    /// begun wherever the nozzle is nearest, short of its end by the seam gap
    /// (the reference's `ExtrusionLoop`). By itself once the line's filament
    /// is known, which the rest of the number says until then.
    pub const ROUND: u32 = 1 << 27;

    /// Whether the path is one of the loops an area is filled with
    /// ([`Self::LOOPED`]).
    pub fn looped(&self) -> bool {
        self.part >= Self::LOOPED
    }

    /// Whether the path is of the band behind light walls ([`Self::BAND`]).
    pub fn is_band(&self) -> bool {
        self.looped() && self.part & Self::BAND != 0
    }

    /// Whether the path is of a numbered area.
    pub fn of_an_area(&self) -> bool {
        self.part & !Self::KEPT_WAY != 0
    }

    /// Whether the path is laid only from its first point when the lines
    /// of its area are ordered ([`Self::KEPT_WAY`]).
    pub fn keeps_way(&self) -> bool {
        self.part & Self::KEPT_WAY != 0
    }

    /// Whether the path is a bridge's line that hangs on the one before it
    /// ([`Self::HANGING`]).
    pub fn hangs(&self) -> bool {
        self.part & Self::HANGING != 0
    }

    /// Which area of its layer the path helps to fill ([`Self::part`]),
    /// wherever it begins.
    pub fn area(&self) -> u32 {
        self.part & !Self::ROUND
    }

    /// Whether the path is a support line begun anywhere on it
    /// ([`Self::ROUND`]).
    pub fn goes_round(&self) -> bool {
        self.part == Self::ROUND
    }

    /// Whether the path is a line of a bridge laid in waves
    /// ([`Self::WAVES`]).
    pub fn waves(&self) -> bool {
        self.part & Self::WAVES != 0
    }

    pub fn length_mm(&self) -> f64 {
        self.points
            .windows(2)
            .map(|pair| ((pair[1].x - pair[0].x) as f64).hypot((pair[1].y - pair[0].y) as f64))
            .sum::<f64>()
            / UNITS_PER_MM
    }

    /// Plastic in the path, in mm³.
    pub fn volume_mm3(&self) -> f64 {
        self.length_mm() * self.flow.mm3_per_mm()
    }
}

/// One move of a nozzle on the prime tower, as the reference's tower
/// writes them (WipeTower2.cpp `WipeTowerWriter2`): each move with a
/// speed of its own, and the filament pulled back and pushed on again
/// where the nozzle irons the tower flat, without anything the rest of a
/// print's moves are given in between.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TowerStroke {
    /// A line to here, at so many mm a second.
    Lay(Point2, f64),
    /// A move to here without laying anything, at so many mm a second,
    /// or at the travel speed for none.
    Move(Point2, Option<f64>),
    /// The filament pulled back by its retraction length, at its
    /// retraction speed.
    Retract,
    /// The filament pushed on again by as much.
    Unretract,
    /// To here laying nothing, at the travel speed whatever is in force.
    Travel(Point2),
    /// A line of this flow to here, at so many mm a second: a purge run in
    /// from outside the tower.
    RunIn(Point2, Flow, f64),
    /// So many mm of filament pushed out standing still, at so many mm a
    /// second.
    Prime(f64, f64),
    /// The nozzle taken to this temperature for a purge onto another kind
    /// of material, and waited for; where it is waited for beside the tower,
    /// there.
    Heat(f64),
    /// The filament's usual temperature again after [`Self::Heat`] to this
    /// one, before the purge without waiting (`true`) or after it.
    Usual(f64, bool),
}

/// One move of a filament put away over the prime tower, or of the next one
/// taken up there, on a printer of one nozzle: rammed out, drawn back up
/// the tube, cooled, and the other pushed down (WipeTower2.cpp
/// `toolchange_Unload`, `toolchange_Load`). Speeds are in mm a second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SwapMove {
    /// A line of this flow to here.
    Lay(Point2, Flow, f64),
    /// To here laying nothing, at the speed in force for none.
    Go(Point2, Option<f64>),
    /// To here at a speed while so many mm of filament go down, or up where
    /// it is negative, inside the tube.
    Ride(Point2, f64, f64),
    /// So many mm of filament at a speed, the nozzle standing.
    Push(f64, f64),
    /// The ram's pressure advance, or the filament's own again.
    Advance(bool),
    /// The new filament's temperature, not waited for; where it is the one
    /// in force only if the flag says so.
    Heat(bool),
    /// The old filament's temperature less so many degrees.
    Cool(f64),
    /// The printer's filament sensor watched or not (Prusa's `M591`).
    Watch(bool),
    /// So many seconds of waiting.
    Wait(f64),
}

/// A closed line: the centre line the nozzle follows and what it extrudes.
#[derive(Clone, Debug, PartialEq)]
pub struct ExtrusionLoop {
    /// Counter-clockwise around material, clockwise around a hole.
    pub polygon: Polygon,
    pub role: Role,
    /// Whether the loop walls a hole rather than an outer boundary.
    pub is_hole: bool,
    /// How many walls lie between this one and the surface; 0 is outermost.
    pub depth: usize,
    /// What the loop is laid with; for a loop whose width changes, at its
    /// average width.
    pub flow: Flow,
    /// For a loop whose width changes along it: the width at each point
    /// of `polygon`, in scaled units, as the wall generator gives it (the
    /// line that lays it is wider by what its rounded edges leave empty).
    /// Empty for a loop of one width.
    pub widths: Vec<Coord>,
    /// Laid clockwise where walls otherwise go counter-clockwise: set
    /// over a steep overhang on every other layer, so that a wall with
    /// little under it is not always pulled the same way
    /// (`overhang_reverse`). Which way round `polygon` is held does not
    /// change.
    pub clockwise: bool,
    /// The wall goes round a circle that the auto circle compensation
    /// resized, one small enough to be printed at the speed the
    /// compensation was measured at (the reference's
    /// `ExtrusionLoop::circle_compensation`).
    pub circle_compensation: bool,
    /// Closed right up to where it starts, whatever `seam_gap` is: a wall
    /// along a resin well, which would leak through the gap (the
    /// reference's `Layer::borders_resin_well`).
    pub no_seam_gap: bool,
    /// How the wall is laid among others half a layer up.
    pub brick: Brick,
    /// Where it starts, where that was settled before it is written: beside
    /// walls that were opened and cut, which say no more where a seam would
    /// go. None for where the seams are planned to be.
    pub starts: Option<WallStart>,
}

/// Where a wall is opened.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WallStart {
    pub at: Point2,
    /// How far the outer wall's line hangs out at the seam the wall starts at
    /// or beside, in mm; without end where nothing is known of that.
    pub unsupported: f32,
    /// Only for want of knowing where the nozzle comes from: a wall that is
    /// laid whole starts at the corner nearest that after all.
    pub by_nozzle: bool,
}

/// A wall laid as one of a course of bricks (`offset_layers`): how far
/// above the layer's top, and with how much of its plastic (the reference's
/// `ExtrusionPath::z_offset` and `extrusion_multiplier`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Brick {
    /// Up from the layer's top, as a share of the wall's height.
    pub raise: f64,
    /// How much of its plastic it is laid with.
    pub flow: f64,
}

impl Brick {
    /// A wall at its layer's height with all of its plastic.
    pub const FLAT: Self = Self {
        raise: 0.0,
        flow: 1.0,
    };
}

impl Default for Brick {
    fn default() -> Self {
        Self::FLAT
    }
}

impl ExtrusionLoop {
    pub fn length_mm(&self) -> f64 {
        self.polygon.perimeter_mm()
    }

    /// Plastic in the loop, in mm³.
    pub fn volume_mm3(&self) -> f64 {
        self.length_mm() * self.flow.mm3_per_mm() * self.brick.flow
    }
}

/// `initial_layer_infill_line_width` in mm: how wide the first layer's
/// fill is laid in place of `initial_layer_line_width`. 0 leaves it that,
/// and so do first-layer widths set nozzle by nozzle (Flow.hpp
/// `use_initial_layer_infill_width`).
pub fn initial_layer_infill_line_width(settings: &Settings) -> Result<f64, ConfigError> {
    let by_nozzle = settings
        .texts("nozzle_initial_layer_line_width")
        .is_some_and(|widths| !widths.is_empty());
    let width = settings.float("initial_layer_infill_line_width")?;
    Ok(if by_nozzle { 0.0 } else { width.unwrap_or(0.0) })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The figures are what the reference's own arithmetic gives, floats
    /// and all.
    #[test]
    fn a_share_of_the_nozzle_is_taken_in_single_precision() {
        let of = |width| of_nozzle(width, 0.4);
        // 0.42 mm told outright is just under it in single precision, and
        // 105% of 0.4 mm the next number up.
        assert_eq!(of(FloatOrPercent::Value(0.42)), 0.42);
        assert_eq!(
            of(FloatOrPercent::Percent(105.0)) as f32,
            f32::from_bits(0.42_f32.to_bits() + 1)
        );
        let widths = LineWidths {
            line_width: FloatOrPercent::Percent(105.0),
            initial_layer_line_width: FloatOrPercent::Value(0.0),
            nozzle_diameter: 0.4,
        };
        let width = |role| {
            Flow::from_widths(&widths, role, 0.45, 0.2, false)
                .unwrap()
                .width
        };
        assert!(width(FloatOrPercent::Percent(105.0)) > width(FloatOrPercent::Value(0.42)));
    }

    #[test]
    fn widths_lose_what_is_over_a_unit_as_the_references_do() {
        let whole = |width: f64| {
            let flow = Flow::new(width, 0.2, 0.4).unwrap();
            (flow.scaled_width(), flow.scaled_spacing())
        };
        assert_eq!(whole(0.42), (419_999, 377_079));
        assert_eq!(whole(0.45), (449_999, 407_079));
        assert_eq!(whole(0.5), (500_000, 457_079));
        let flow = |width: f64| Flow::new(width, 0.2, 0.4).unwrap();
        assert_eq!(flow(0.42).scaled_spacing_to(&flow(0.45)), 392_079);
        // A round thread's spacing is above what its own float says.
        let thread = flow(0.42).bridging(1.0, true);
        assert_eq!(thread.scaled_spacing(), 450_000);
    }

    #[test]
    fn spacing_and_volume_follow_the_rounded_rectangle() {
        let flow = Flow::new(0.45, 0.2, 0.4).unwrap();
        assert!((flow.spacing - 0.407_079_632_679).abs() < 1e-12);
        // Area of a 0.45 x 0.2 rectangle whose ends are semicircles.
        let area = 0.2 * (0.45 - 0.2) + PI * 0.1 * 0.1;
        assert!((flow.mm3_per_mm() - area).abs() < 1e-12);
        assert_eq!(
            (flow.scaled_width(), flow.scaled_spacing()),
            (449_999, 407_079)
        );
        assert_eq!(Flow::auto_width(0.4), 0.45);
        assert_eq!(Flow::auto_support_width(0.4), 0.4);
    }

    /// Flow.cpp `with_flow_ratio`, OrcaSlicer #17643.
    #[test]
    fn a_line_over_air_has_the_share_of_its_plastic_asked_for() {
        // The last leaves a line narrower than it is tall: a round thread.
        let flow = Flow::new(0.45, 0.3, 0.4).unwrap();
        for ratio in [0.95, 0.8, 0.5] {
            let laid = flow.bridging(ratio, false).mm3_per_mm() / flow.mm3_per_mm();
            assert!((laid - ratio).abs() < 1e-9, "{ratio}: {laid}");
        }
        let thread = flow.bridging(0.5, false);
        assert_eq!(thread.width, thread.height);
    }

    #[test]
    fn impossible_flows_are_rejected() {
        assert_eq!(Flow::new(0.4, 0.0, 0.4), Err(FlowError::InvalidHeight(0.0)));
        assert!(matches!(
            Flow::new(0.4, f64::NAN, 0.4),
            Err(FlowError::InvalidHeight(_))
        ));
        // A line cannot be narrower than about a fifth of its height.
        assert_eq!(
            Flow::new(0.04, 0.2, 0.4),
            Err(FlowError::TooNarrow {
                width: 0.04,
                height: 0.2
            })
        );
        assert!(Flow::new(0.45, 0.2, 0.4).unwrap().with_width(0.01).is_err());
    }

    #[test]
    fn widths_fall_back_from_first_layer_to_role_to_general_to_auto() {
        let unset = FloatOrPercent::Value(0.0);
        let mut widths = LineWidths {
            line_width: unset,
            initial_layer_line_width: unset,
            nozzle_diameter: 0.4,
        };
        let width = |widths: &LineWidths, role, first| {
            Flow::from_widths(widths, role, 0.4, 0.2, first)
                .unwrap()
                .width
        };
        assert_eq!(width(&widths, unset, false), 0.4);
        widths.line_width = FloatOrPercent::Percent(150.0);
        assert!((width(&widths, unset, false) - 0.6).abs() < 1e-7);
        assert_eq!(width(&widths, FloatOrPercent::Value(0.42), false), 0.42);
        widths.initial_layer_line_width = FloatOrPercent::Value(0.5);
        assert_eq!(width(&widths, FloatOrPercent::Value(0.42), true), 0.5);
        assert_eq!(width(&widths, FloatOrPercent::Value(0.42), false), 0.42);
    }

    #[test]
    fn path_length_follows_every_segment() {
        let flow = Flow::new(0.45, 0.2, 0.4).unwrap();
        let points = [(0.0, 0.0), (3.0, 4.0), (3.0, 10.0)]
            .map(|(x, y)| Point2::from_mm(x, y))
            .to_vec();
        let path = ExtrusionPath {
            points,
            role: Role::SolidInfill,
            flow,
            in_turn: false,
            part: 0,
        };
        assert_eq!(path.length_mm(), 11.0);
        assert!((path.volume_mm3() - 11.0 * flow.mm3_per_mm()).abs() < 1e-12);
    }

    #[test]
    fn loop_volume_is_length_times_cross_section() {
        let flow = Flow::new(0.5, 0.2, 0.4).unwrap();
        let square = Polygon {
            points: [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)]
                .map(|(x, y)| Point2::from_mm(x, y))
                .to_vec(),
        };
        let wall = ExtrusionLoop {
            starts: None,
            widths: Vec::new(),
            clockwise: false,
            circle_compensation: false,
            no_seam_gap: false,
            polygon: square,
            role: Role::ExternalPerimeter,
            is_hole: false,
            depth: 0,
            flow,
            brick: Default::default(),
        };
        assert_eq!(wall.length_mm(), 40.0);
        assert!((wall.volume_mm3() - 40.0 * flow.mm3_per_mm()).abs() < 1e-12);
    }

    #[test]
    fn a_shared_line_lays_just_its_share() {
        let line = Flow::new(0.42, 0.2, 0.4).unwrap();
        let round = line.bridging(1.0, true);
        for flow in [line, round] {
            for share in [0.3, 0.5, 1.0] {
                let own = flow.shared(share);
                assert!((own.mm3_per_mm() - share * flow.mm3_per_mm()).abs() < 1e-12);
                assert_eq!(own.spacing, flow.spacing);
            }
        }
        assert_eq!(line.shared(0.5).height, 0.1);
        let thread = round.shared(0.5);
        assert_eq!(thread.width, thread.height);
    }
}
