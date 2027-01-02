use std::f64::consts::PI;

use edge_config::{ConfigError, FloatOrPercent, Settings};
use edge_extrusion::{Feature, FeatureLines, Flow, FlowError, LineWidths};
use edge_geom::{Coord, scaled};

use crate::{
    AirBridges, AirPattern, Anchoring, BridgeDirection, Curve, Ensure, FillParams, Follow,
    InternalBridgeFilter, LoopOrder, Loops, NarrowFill, OverInfill, Shells, Spacings, WallsAround,
};

/// Sparse fill patterns this engine can lay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pattern {
    /// One set of parallel lines, turned 90° each layer (`rectilinear`).
    Lines,
    /// Lines that lean from one gap to the next, every other one, and are
    /// joined by straight steps; turned 90° each layer (`line`).
    Line,
    /// One set of parallel lines, the same way on every layer
    /// (`alignedrectilinear`).
    AlignedLines,
    /// Two crossing sets of lines on every layer.
    Grid,
    /// Three sets of lines 60° apart, all through the same points.
    Triangles,
    /// Three sets of lines 60° apart, the third moved half its pitch,
    /// leaving hexagons between triangles (`tri-hexagon`).
    Stars,
    /// Three sets of lines 60° apart that move sideways as the layers go
    /// up, making cubes stood on a corner.
    Cubic,
    /// Two sets of lines square to each other, each doubled and moving
    /// apart and together as the layers go up (`quartercubic`).
    QuarterCubic,
    /// Straight lines one way for some layers, then the other, turning
    /// from one to the other through zigzags (`crosshatch`).
    CrossHatch,
    /// Waves that swing between two directions as the layers go up.
    Gyroid,
    /// Hexagons, turned a third of the way round on each layer.
    Honeycomb,
    /// Two sets of lines the same way that lean against each other as
    /// the layers go up (`lateral-lattice`).
    LateralLattice,
    /// Zigzags along one axis, then the other, that open and close as
    /// the layers go up: cells with eight sides and six (`3dhoneycomb`).
    Honeycomb3D,
    /// Honeycomb stood on edge: one set of lines that splits in two and
    /// closes again as the layers go up (`lateral-honeycomb`).
    LateralHoneycomb,
    /// Waves along the diagonals that open and close as the layers go up,
    /// after the Schwarz D surface (`tpmsd`).
    TpmsD,
    /// A zigzag in two bands, a skin along the walls and a skeleton inside
    /// it ([`crate::Locked`], `lockedzag`).
    LockedZag,
    /// The Fischer-Koch S surface, a hollow one of two sides that meet
    /// nowhere (`tpmsfk`).
    TpmsFk,
    /// One line that visits every square of a grid over the object
    /// (`hilbertcurve`).
    Hilbert,
    /// One spiral out from the middle of the object, in short chords
    /// (`archimedeanchords`).
    Archimedean,
    /// One spiral of eight-pointed stars out from the middle of the
    /// object (`octagramspiral`).
    Octagram,
    /// Lines turned 90° each layer, joined on the same side layer after
    /// layer (`zigzag`).
    ZigZag,
    /// Lines turned 90° each layer, each direction's moved a step
    /// sideways every second layer (`crosszag`).
    CrossZag,
    /// Cubic whose cells are halved again and again towards the part's
    /// surface (`adaptivecubic`).
    AdaptiveCubic,
    /// The same, but only towards what hangs over inside the part
    /// (`supportcubic`).
    SupportCubic,
    /// Loops that follow the edge of the area inwards (`concentric`).
    Concentric,
    /// Branches under what has nothing below it, and nothing else
    /// (`lightning`).
    Lightning,
}

/// Which bridges get a second layer of bridge laid over them
/// (`enable_extra_bridge_layer`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtraBridgeLayer {
    /// `disabled`, the default.
    None,
    /// `external_bridge_only`: bridges over air.
    External,
    /// `internal_bridge_only`: bridges over infill.
    Internal,
    /// `apply_to_all`.
    All,
}

impl ExtraBridgeLayer {
    /// Whether bridges over air get one.
    pub fn external(self) -> bool {
        matches!(self, Self::External | Self::All)
    }

    /// Whether bridges over infill get one.
    pub fn internal(self) -> bool {
        matches!(self, Self::Internal | Self::All)
    }
}

/// The settings infill depends on, read once per print. Defaults are the
/// reference's (PrintConfig.cpp).
#[derive(Clone, Debug, PartialEq)]
pub struct InfillSettings {
    pub top_shell_layers: usize,
    pub bottom_shell_layers: usize,
    /// Bottoms over air that come to lie on support material are laid as
    /// bottoms, not as bridges (`over_support_surfaces`).
    pub over_support_surfaces: bool,
    /// The least a top shell and a bottom shell are to measure, in mm
    /// (`top_shell_thickness`, `bottom_shell_thickness`): layers are
    /// added to the count until it is reached. Zero leaves it to the
    /// count, and so does a count of zero, which is no shell at all.
    pub top_shell_thickness: f64,
    pub bottom_shell_thickness: f64,
    pub sparse_infill_density_percent: f64,
    pub pattern: Pattern,
    /// The configured sparse pattern when it is one not implemented here,
    /// in which case `pattern` is the grid used in its place.
    pub unsupported_pattern: Option<String>,
    /// Degrees counter-clockwise from +x.
    pub infill_direction: f64,
    pub solid_infill_direction: f64,
    /// The direction of top surfaces' lines and of bottom surfaces',
    /// in degrees, where it is set (`top_layer_direction`,
    /// `bottom_layer_direction`, from 0 up; -1, the default, leaves
    /// them to `solid_infill_direction`).
    pub top_layer_direction: Option<f64>,
    pub bottom_layer_direction: Option<f64>,
    /// How closely top and bottom surfaces are laid, from 0 to 1
    /// (`top_surface_density`, from 0%; `bottom_surface_density`, from
    /// 10%).
    pub top_surface_density: f64,
    pub bottom_surface_density: f64,
    /// How the solid fill just under a top surface is laid, where
    /// `undertop_surface_pattern` sets it apart: whether its lines are
    /// joined and swept in order, or are loops along its edge instead
    /// ([`crate::FillParams::under_top`]).
    pub under_top: Option<crate::SolidLines>,
    /// Sparse fill made denser right below top shells
    /// (`under_top_infill_*`), and whether this region's can be: not a
    /// pattern that sets its own density.
    pub reinforcement: Option<crate::Reinforcement>,
    pub can_reinforce: bool,
    /// How far from the upright lightning's branches lean at most out from
    /// a wall, how fast their loose ends draw back and how fast they are
    /// straightened, in degrees (`lightning_overhang_angle`,
    /// `lightning_prune_angle`, `lightning_straightening_angle`).
    pub lightning_angles: [f64; 3],
    /// Whether sparse lines turn back where they would cross
    /// ([`crate::FillParams::non_crossing`]).
    pub non_crossing: bool,
    /// The layers whose sparse fill is made solid (`extra_solid_infills`,
    /// read by [`extra_solid_layer`]); empty for none.
    pub extra_solid_infills: String,
    /// How much a sparse pattern's corners are rounded, from 0 to 1
    /// (`sparse_infill_smooth_factor`), and the G-code resolution in mm
    /// (`resolution`) the curves keep to.
    pub smooth_factor: f64,
    /// How many lines of a sparse pattern lie beside one another
    /// (`fill_multiline`).
    pub side_by_side: usize,
    /// Whether adaptive and support cubic laid so are joined as the other
    /// patterns are (`sparse_infill_strategy` at `crossing`), not by hooks.
    pub octree_crossing: bool,
    /// Whether a gyroid comes round sooner with height the sparser it is
    /// (`gyroid_optimized`).
    pub gyroid_optimized: bool,
    /// How a gyroid, TPMS-D or TPMS-FK grows sparser from the part's
    /// surface inwards (`adaptive_infill_mode`); None for any other
    /// pattern, and where nothing of it is left open.
    pub graded: Option<crate::Graded>,
    pub resolution: f64,
    /// The most a group of layers whose sparse fill is laid once may
    /// come to, in mm, where that is done (`infill_combination`, with
    /// `infill_combination_max_layer_height`): see
    /// [`crate::combine_infill`].
    pub combination: Option<f64>,
    /// Whether what is laid so is the solid fill inside the part, all of
    /// the inside being solid (a `sparse_infill_density` of 100%), and
    /// then whether its pattern reaches into the walls as straight lines
    /// joined at their ends do.
    pub combines_solid: Option<bool>,
    /// Whether the fill keeps one direction on every layer rather than
    /// turning a quarter on each odd one: Z contouring's
    /// `zaa_dont_alternate_fill_direction`, which counts only with
    /// `zaa_enabled` (Fill.cpp `Layer::make_fills`, FillBase.cpp
    /// `_infill_direction`).
    pub steady_direction: bool,
    /// What turns sparse and solid fill from layer to layer in place of
    /// `infill_direction` and `solid_infill_direction` and the usual quarter
    /// turn (`sparse_infill_rotate_template`,
    /// `solid_infill_rotate_template`): see [`Self::turns`].
    pub sparse_turns: Option<crate::TurnTemplate>,
    pub solid_turns: Option<crate::TurnTemplate>,
    /// How far the two sets of a lateral lattice lean, in degrees
    /// (`lateral_lattice_angle_1` and `_2`).
    pub lateral_lattice_angles: (f64, f64),
    /// How far a cross zag's lines move sideways every second layer, in
    /// mm (`infill_shift_step`).
    pub infill_shift_step: f64,
    /// Whether fill turns with the object it is in
    /// (`align_infill_direction_to_model`).
    pub align_to_model: bool,
    /// Whether fill is laid about each connected body of an object by
    /// itself (`separated_infills`).
    pub separated: bool,
    /// What the curves of tops and bottoms are laid about
    /// (`center_of_surface_pattern`).
    pub centre: crate::SurfaceCentre,
    /// Whether 3D honeycomb's cells are closed at the top
    /// (`infill_complete_top`).
    pub closed_tops: bool,
    /// Whether a zigzag is mirrored about the object's middle
    /// (`symmetric_infill_y_axis`).
    pub mirrored: bool,
    /// The bands of `lockedzag`, where it is the sparse pattern.
    pub locked: Option<crate::Locked>,
    /// How steeply a lateral honeycomb's walls lean, in degrees from
    /// upright (`infill_overhang_angle`).
    pub infill_overhang_angle: f64,
    /// In mm².
    pub minimum_sparse_infill_area: f64,
    /// Longest stretch of wall two sparse lines are joined along; a
    /// percentage is of the sparse line width, and zero joins nothing.
    pub infill_anchor_max: FloatOrPercent,
    /// How far a sparse line's end runs along the wall when it is joined
    /// to no other, in mm or as a share of the line spacing.
    pub infill_anchor: FloatOrPercent,
    pub sparse_infill_line_width: FloatOrPercent,
    pub internal_solid_infill_line_width: FloatOrPercent,
    pub top_surface_line_width: FloatOrPercent,
    /// In mm: what the first layer's fill takes in place of the first
    /// layer's own width; 0 for that.
    pub initial_layer_infill_line_width: f64,
    pub outer_wall_line_width: FloatOrPercent,
    pub inner_wall_line_width: FloatOrPercent,
    /// How many walls there are, which sets how far a surface reaches
    /// into solid fill to anchor.
    pub wall_loops: usize,
    /// Whether a top surface below the last layer keeps only its outer
    /// wall, and a bottom one above the first (`only_one_wall_top`,
    /// `only_one_wall_bottom`).
    pub one_wall: [bool; 2],
    /// How far top surfaces are grown and how far from the walls, in mm,
    /// and which way (`top_surface_expansion`, `.._margin`,
    /// `.._direction`); then the same for bottom ones. No distance leaves
    /// them.
    pub surface_growth: [(f64, f64, crate::GrowthDirection); 2],
    pub widths: LineWidths,
    /// Fill over air: its plastic as a share of a normal line's, whether
    /// it is a round thread instead of a flattened line, and how closely
    /// its lines are laid, from 0 to 1.
    pub bridge_flow: f64,
    pub thick_bridges: bool,
    pub bridge_density: f64,
    /// How much further a bridge reaches into solid fill and into a top
    /// or bottom surface beside it than a surface otherwise does, in mm
    /// (`bridge_expansion_extra`).
    pub bridge_expansion_extra: f64,
    /// The width set for bridges and bridges over infill, in mm
    /// (`bridge_line_width`); none leaves a round thread as thick as the
    /// nozzle's bore and a flattened line as wide as solid fill.
    pub bridge_line_width: Option<f64>,
    /// Each feature's widths and nozzle, where they print from nozzles of
    /// two sizes; `widths` are then the inner walls'.
    pub by_feature: Option<FeatureLines>,
    /// Solid fill laid over sparse fill: whether it is a round thread,
    /// and how closely its lines are laid. Its thread is sized by
    /// `bridge_flow`, as the reference sizes it; `internal_bridge_flow` is
    /// applied to the plastic when the G-code is written.
    pub thick_internal_bridges: bool,
    pub internal_bridge_density: f64,
    /// How small bridges over infill are sorted out
    /// (`dont_filter_internal_bridges`).
    pub internal_bridge_filter: InternalBridgeFilter,
    /// The direction bridges over infill are laid in, in degrees, where
    /// it is not zero (`internal_bridge_angle`); with
    /// `relative_bridge_angle` it turns the direction found instead.
    pub internal_bridge_angle: f64,
    /// The direction of a bridge over air, in degrees; zero finds each its
    /// own (`bridge_angle`).
    pub bridge_angle: f64,
    pub relative_bridge_angle: bool,
    /// Which bridges get a second layer (`enable_extra_bridge_layer`).
    pub extra_bridge_layer: ExtraBridgeLayer,
    /// Whether top surface, bottom surface and internal solid lines are
    /// joined end to end (`top_surface_pattern`, `bottom_surface_pattern`,
    /// `internal_solid_infill_pattern`): `monotonicline` leaves them
    /// separate, `monotonic` and `rectilinear` join them.
    pub top_joined: bool,
    pub bottom_joined: bool,
    pub solid_joined: bool,
    /// Whether each is laid with loops along its edge instead
    /// (`concentric`, `contourconcentric`), and a top's and a bottom's in
    /// which order (`top_surface_fill_order`, `bottom_surface_fill_order`).
    pub top_loops: Option<(Follow, LoopOrder)>,
    pub bottom_loops: Option<(Follow, LoopOrder)>,
    pub solid_loops: Option<Follow>,
    /// How a bridge over air is laid that is held on two sides, and one held
    /// on one alone (`bridge_pattern`, `cantilever_bridge_pattern`), and the
    /// order its loops go in (`bridge_fill_order`).
    pub bridge_patterns: [AirPattern; 2],
    pub bridge_order: LoopOrder,
    /// Whether the lines of waves are round threads of the nozzle's own width
    /// whatever `thick_bridges` says (`thick_wave_bridges`).
    pub thick_waves: bool,
    /// Whether each is laid along a curve instead (`archimedeanchords`,
    /// `octagramspiral`, `hilbertcurve`), and in which order its pieces.
    pub curves: [Option<(Curve, LoopOrder)>; 3],
    /// Whether a top surface of Archimedean chords keeps the flow rate calibration's order:
    /// chords first, the middle spiral last and from the inside out
    /// (`calib_flowrate_topinfill_special_order`).
    pub flow_calib_order: bool,
    /// Whether the straight lines of a top surface, a bottom surface and a
    /// bridge over air are laid in one sweep across the holes
    /// (`top_surface_global_fill`, `bottom_surface_global_fill`,
    /// `bridge_global_fill`).
    pub across: [bool; 3],
    /// Whether the lines of a top surface, a bottom surface and solid fill
    /// inside the part keep their direction from layer to layer
    /// (`alignedrectilinear`).
    pub steady: [bool; 3],
    /// Whether each is swept from one side to the other, no line laid
    /// between two already down: so for `monotonic` and `monotonicline`,
    /// not for `rectilinear`.
    pub top_ordered: bool,
    pub bottom_ordered: bool,
    pub solid_ordered: bool,
    /// Which solid fill has what its lines leave bare filled with lines
    /// of whatever width fits (`gap_fill_target`), and the shortest such
    /// line worth laying, in mm (`filter_out_gap_fill`).
    pub gap_fill_target: crate::GapFillTarget,
    pub filter_out_gap_fill: f64,
    /// How closely walls that lean are backed by solid fill
    /// (`ensure_vertical_shell_thickness`), for lines of no spacing yet.
    pub ensure_vertical_shells: Ensure,
    /// How closely solid fill inside the part is laid on the second
    /// layer, from 0 to 1 (`elefant_foot_layers_density`), and how many
    /// layers from there it takes to come back to full
    /// (`elefant_foot_compensation_layers`, which is also how many
    /// layers are shrunk for the elephant's foot).
    pub elephant_foot_density: f64,
    pub elephant_foot_layers: usize,
    /// Whether the narrow parts of solid fill inside the part are told
    /// from the rest and filled with loops along their outline
    /// (`detect_narrow_internal_solid_infill`).
    pub detect_narrow_solid: bool,
    /// How far short of where it began such a loop stops, in mm or as a
    /// share of the nozzle (`seam_gap`), and the smallest nozzle on the
    /// printer, in mm, which sets how thin a loop may be.
    pub seam_gap: FloatOrPercent,
    pub smallest_nozzle: f64,
    /// Settings present in the input that are not honoured, each with
    /// what is done instead.
    pub unsupported: Vec<String>,
}

/// Whether the sparse fill of a layer, counted from 0 at the bed, is
/// made solid by `extra_solid_infills` (utils.cpp
/// `check_layer_id_pattern`, called from PrintObject.cpp
/// `discover_horizontal_shells`). Layers are counted from 1 there. The
/// pattern, spaces and surrounding quotes left out, is a list ("5,9,18",
/// each entry possibly "N#K", K layers from N on), or one "N#K" (or "N",
/// for "N#1"): K layers from every Nth on. What does not read as a number
/// is passed over in a list and matches nothing on its own, as there.
pub fn extra_solid_layer(pattern: &str, layer_index: usize) -> bool {
    // `std::stoi`: an optional sign and at least one digit; what follows
    // is not read; a number outside an `int` is no number.
    fn stoi(text: &str) -> Option<i64> {
        let digits_from = usize::from(text.starts_with(['+', '-']));
        let digits = text[digits_from..]
            .bytes()
            .take_while(u8::is_ascii_digit)
            .count();
        if digits == 0 {
            return None;
        }
        let value: i64 = text[..digits_from + digits].parse().ok()?;
        (i64::from(i32::MIN)..=i64::from(i32::MAX))
            .contains(&value)
            .then_some(value)
    }
    let Ok(layer) = i64::try_from(layer_index + 1) else {
        return false;
    };
    let mut text: String = pattern
        .chars()
        .filter(|c| !matches!(c, ' ' | '\t' | '\n' | '\r'))
        .collect();
    if text.starts_with(['"', '\'']) {
        text.remove(0);
    }
    if text.ends_with(['"', '\'']) {
        text.pop();
    }
    if text.is_empty() {
        return false;
    }
    if text.contains(',') {
        return text
            .split(',')
            .filter(|token| !token.is_empty())
            .any(|token| match token.split_once('#') {
                None => stoi(token) == Some(layer),
                Some((base, count)) => {
                    let (Some(base), Some(count)) = (
                        stoi(base),
                        if count.is_empty() {
                            Some(1)
                        } else {
                            stoi(count)
                        },
                    ) else {
                        return false;
                    };
                    base > 0 && count > 0 && layer >= base && layer < base + count
                }
            });
    }
    let (interval, count) = match text.split_once('#') {
        None => (stoi(&text), Some(1)),
        Some((interval, count)) => (
            stoi(interval),
            if count.is_empty() {
                Some(1)
            } else {
                stoi(count)
            },
        ),
    };
    let (Some(interval), Some(count)) = (interval, count) else {
        return false;
    };
    interval > 0 && count > 0 && layer >= interval && layer % interval < count
}

/// Whether fill keeps one direction on every layer: with Z contouring on
/// and `zaa_dont_alternate_fill_direction` set (Fill.cpp, where each
/// filler's `dont_alternate_fill_direction` is set from the two). Only
/// the turn from layer to layer goes; a bridge keeps its own direction.
pub fn steady_direction(settings: &Settings) -> Result<bool, ConfigError> {
    Ok(settings.flag("zaa_enabled")?.unwrap_or(false)
        && settings
            .flag("zaa_dont_alternate_fill_direction")?
            .unwrap_or(false))
}

impl Default for InfillSettings {
    fn default() -> Self {
        let unset = FloatOrPercent::Value(0.0);
        Self {
            top_shell_layers: 4,
            bottom_shell_layers: 3,
            over_support_surfaces: false,
            top_shell_thickness: 0.6,
            bottom_shell_thickness: 0.0,
            sparse_infill_density_percent: 20.0,
            pattern: Pattern::CrossHatch,
            unsupported_pattern: None,
            infill_direction: 45.0,
            solid_infill_direction: 45.0,
            top_layer_direction: None,
            bottom_layer_direction: None,
            top_surface_density: 1.0,
            bottom_surface_density: 1.0,
            under_top: None,
            reinforcement: None,
            can_reinforce: true,
            lightning_angles: [45.0; 3],
            non_crossing: false,
            extra_solid_infills: String::new(),
            smooth_factor: 0.0,
            side_by_side: 1,
            octree_crossing: false,
            gyroid_optimized: false,
            graded: None,
            resolution: 0.01,
            combination: None,
            combines_solid: None,
            steady_direction: false,
            sparse_turns: None,
            solid_turns: None,
            lateral_lattice_angles: (-45.0, 45.0),
            infill_shift_step: 0.4,
            align_to_model: false,
            separated: false,
            centre: crate::SurfaceCentre::Surface,
            closed_tops: false,
            mirrored: false,
            locked: None,
            infill_overhang_angle: 60.0,
            minimum_sparse_infill_area: 15.0,
            infill_anchor_max: FloatOrPercent::Value(20.0),
            infill_anchor: FloatOrPercent::Percent(400.0),
            sparse_infill_line_width: unset,
            internal_solid_infill_line_width: unset,
            top_surface_line_width: unset,
            initial_layer_infill_line_width: 0.0,
            outer_wall_line_width: unset,
            inner_wall_line_width: unset,
            wall_loops: 2,
            one_wall: [false; 2],
            surface_growth: [(0.0, 0.0, crate::GrowthDirection::Both); 2],
            widths: LineWidths {
                line_width: unset,
                initial_layer_line_width: unset,
                nozzle_diameter: 0.4,
            },
            bridge_flow: 1.0,
            thick_bridges: false,
            bridge_density: 1.0,
            bridge_expansion_extra: 0.0,
            bridge_line_width: None,
            by_feature: None,
            thick_internal_bridges: true,
            internal_bridge_density: 1.0,
            internal_bridge_filter: InternalBridgeFilter::Filter,
            internal_bridge_angle: 0.0,
            bridge_angle: 0.0,
            relative_bridge_angle: false,
            extra_bridge_layer: ExtraBridgeLayer::None,
            top_ordered: true,
            bottom_ordered: true,
            solid_ordered: true,
            gap_fill_target: crate::GapFillTarget::Nowhere,
            filter_out_gap_fill: 0.0,
            top_joined: false,
            bottom_joined: true,
            solid_joined: true,
            top_loops: None,
            bottom_loops: None,
            solid_loops: None,
            bridge_patterns: [AirPattern::Lines; 2],
            bridge_order: LoopOrder::Inward,
            thick_waves: true,
            curves: [None; 3],
            flow_calib_order: false,
            across: [false; 3],
            steady: [false; 3],
            ensure_vertical_shells: Ensure::All(0),
            elephant_foot_density: 1.0,
            elephant_foot_layers: 1,
            detect_narrow_solid: true,
            seam_gap: FloatOrPercent::Percent(10.0),
            smallest_nozzle: 0.4,
            unsupported: Vec::new(),
        }
    }
}

/// `key`, how far a kind of surface is grown, with its margin and its
/// direction.
fn surface_growth(
    settings: &Settings,
    [distance, margin, way]: [&str; 3],
) -> Result<(f64, f64, crate::GrowthDirection), ConfigError> {
    use crate::GrowthDirection::{Both, Inward, Outward};
    let direction = match settings.text(way) {
        None | Some("inward_and_outward") => Both,
        Some("inward") => Inward,
        Some("outward") => Outward,
        Some(other) => {
            return Err(ConfigError::BadValue {
                key: way.into(),
                found: other.into(),
                expected: "inward_and_outward, inward or outward",
            });
        }
    };
    Ok((
        settings.float(distance)?.unwrap_or(0.0),
        settings.float(margin)?.unwrap_or(0.0),
        direction,
    ))
}

/// The sparse pattern the reference calls this (PrintConfig.cpp
/// `s_keys_map_InfillPattern`), of those laid here.
fn pattern_named(name: &str) -> Option<Pattern> {
    Some(match name {
        "grid" => Pattern::Grid,
        "line" => Pattern::Line,
        "rectilinear" | "zig-zag" => Pattern::Lines,
        "alignedrectilinear" => Pattern::AlignedLines,
        "triangles" => Pattern::Triangles,
        "tri-hexagon" => Pattern::Stars,
        "cubic" => Pattern::Cubic,
        "quartercubic" => Pattern::QuarterCubic,
        "crosshatch" => Pattern::CrossHatch,
        "gyroid" => Pattern::Gyroid,
        "honeycomb" => Pattern::Honeycomb,
        "lateral-lattice" => Pattern::LateralLattice,
        "zigzag" => Pattern::ZigZag,
        "3dhoneycomb" => Pattern::Honeycomb3D,
        "lateral-honeycomb" => Pattern::LateralHoneycomb,
        "tpmsd" => Pattern::TpmsD,
        "tpmsfk" => Pattern::TpmsFk,
        "hilbertcurve" => Pattern::Hilbert,
        "archimedeanchords" => Pattern::Archimedean,
        "octagramspiral" => Pattern::Octagram,
        "crosszag" => Pattern::CrossZag,
        "concentric" => Pattern::Concentric,
        "adaptivecubic" => Pattern::AdaptiveCubic,
        "supportcubic" => Pattern::SupportCubic,
        "lightning" => Pattern::Lightning,
        "lockedzag" => Pattern::LockedZag,
        _ => return None,
    })
}

/// How `adaptive_infill_mode` and its two settings grade a pattern
/// (Fill.cpp `group_fills`).
fn graded(settings: &Settings) -> Result<Option<crate::Graded>, ConfigError> {
    let bad = |key: &str, found: &str, expected: &'static str| ConfigError::BadValue {
        key: key.into(),
        found: found.into(),
        expected,
    };
    let mode = match settings.text("adaptive_infill_mode") {
        None | Some("disabled") => return Ok(None),
        Some(name) => crate::GradedMode::named(name).ok_or_else(|| {
            bad(
                "adaptive_infill_mode",
                name,
                "disabled, distance_warp, smooth_blend, stepped_shells, lobes, normal_x, normal_y or normal_z",
            )
        })?,
    };
    let gradient = match settings.text("adaptive_infill_gradient") {
        None | Some("linear") => crate::Gradient::Linear,
        Some("quadratic") => crate::Gradient::Quadratic,
        Some("exponential") => crate::Gradient::Exponential,
        Some(name) => {
            return Err(bad(
                "adaptive_infill_gradient",
                name,
                "linear, quadratic or exponential",
            ));
        }
    };
    let percent = match settings.float_or_percent("adaptive_infill_interior_density")? {
        Some(FloatOrPercent::Percent(percent) | FloatOrPercent::Value(percent)) => percent,
        None => 5.0,
    };
    Ok(Some(crate::Graded {
        mode,
        gradient,
        interior: f64::from((0.01 * percent.max(1.0)) as f32),
    }))
}

impl InfillSettings {
    /// Reads what is present; anything absent keeps its default. Lists are
    /// per extruder and the first extruder's entry is used.
    pub fn from_settings(settings: &Settings) -> Result<Self, ConfigError> {
        let defaults = Self::default();
        let width = |key: &str| {
            settings
                .float_or_percent(key)
                .map(|found| found.unwrap_or(FloatOrPercent::Value(0.0)))
        };
        let count = |key: &str, default: usize| -> Result<usize, ConfigError> {
            settings.integer(key)?.map_or(Ok(default), |found| {
                usize::try_from(found).map_err(|_| ConfigError::BadValue {
                    key: key.into(),
                    found: found.to_string(),
                    expected: "zero or more",
                })
            })
        };
        // From nothing up, as the reference allows.
        let thickness = |key: &str, default: f64| -> Result<f64, ConfigError> {
            match settings.float(key)? {
                Some(found) if found.is_nan() || found < 0.0 => Err(ConfigError::BadValue {
                    key: key.into(),
                    found: found.to_string(),
                    expected: "zero or more",
                }),
                found => Ok(found.unwrap_or(default)),
            }
        };
        let (pattern, unsupported_pattern) = match settings
            .texts("sparse_infill_pattern")
            .and_then(|p| p.first())
        {
            None => (defaults.pattern, defaults.unsupported_pattern),
            Some(name) => match pattern_named(name) {
                Some(pattern) => (pattern, None),
                None => (Pattern::Grid, Some(name.clone())),
            },
        };
        // A share of full density, written as a percentage.
        // How closely a bridge's lines lie, from a tenth to a quarter closer
        // than side by side (PrintConfig.cpp, `bridge_density` and
        // `internal_bridge_density`).
        let share = |key: &str, default: f64| -> Result<f64, ConfigError> {
            Ok(match settings.float_or_percent(key)? {
                Some(FloatOrPercent::Percent(percent) | FloatOrPercent::Value(percent)) => {
                    (percent / 100.0).clamp(0.1, 1.25)
                }
                None => default,
            })
        };
        let number = |key: &str, default: f64| -> Result<f64, ConfigError> {
            Ok(settings.float(key)?.unwrap_or(default))
        };
        let flag = |key: &str, default: bool| -> Result<bool, ConfigError> {
            Ok(settings.flag(key)?.unwrap_or(default))
        };
        // Set from 0 degrees up; below that the solid fill's direction is
        // kept (Fill.cpp `group_fills`, `>= 0.`).
        let surface_direction = |key: &str| -> Result<Option<f64>, ConfigError> {
            Ok(settings.float(key)?.filter(|degrees| *degrees >= 0.0))
        };
        // A percentage within the reference's bounds (PrintConfig.cpp:
        // `top_surface_density` from 0, `bottom_surface_density` from 10,
        // both to 100), which it will not slice outside.
        let surface_density = |key: &str, least: f64| -> Result<f64, ConfigError> {
            match settings.float_or_percent(key)? {
                Some(FloatOrPercent::Percent(percent) | FloatOrPercent::Value(percent)) => {
                    if !(least..=100.0).contains(&percent) {
                        return Err(ConfigError::BadValue {
                            key: key.into(),
                            found: percent.to_string(),
                            expected: if least > 0.0 {
                                "from 10% to 100%"
                            } else {
                                "from 0% to 100%"
                            },
                        });
                    }
                    Ok(percent / 100.0)
                }
                None => Ok(1.0),
            }
        };
        let top_surface_density = surface_density("top_surface_density", 0.0)?;
        let bottom_surface_density = surface_density("bottom_surface_density", 10.0)?;
        // Asked for and not done: said, never passed over.
        let mut unsupported = Vec::new();
        // What the profile asks of a sparse pattern that is not done.
        let side_by_side = match settings.integer("fill_multiline")? {
            None => 1,
            // The reference's own bounds (PrintConfig.cpp).
            Some(lines @ 1..=5) => lines as usize,
            Some(lines) => {
                return Err(ConfigError::BadValue {
                    key: "fill_multiline".into(),
                    found: lines.to_string(),
                    expected: "a whole number from 1 to 5",
                });
            }
        };
        let side_by_side = if side_by_side > 1 && !crate::side_by_side::takes_several(pattern) {
            unsupported.push(format!(
                "fill_multiline \"{side_by_side}\": this sparse pattern is laid one line at a time"
            ));
            1
        } else {
            side_by_side
        };
        let octree = matches!(pattern, Pattern::AdaptiveCubic | Pattern::SupportCubic);
        // Fill.cpp `group_fills`, "Align infill angle to model".
        let align_to_model = flag("align_infill_direction_to_model", false)?;
        let separated = flag("separated_infills", false)?;
        // Adaptive and support cubic stand on their corners however the
        // fill is turned, and lightning grows as it must.
        let turns = |key: &str| -> (Option<crate::TurnTemplate>, Option<String>) {
            let Some((template, unread)) = settings.text(key).and_then(crate::TurnTemplate::read)
            else {
                return (None, None);
            };
            let note = (!unread.is_empty()).then(|| {
                format!(
                    "{key}: \"{}\" means nothing in a template and is passed over",
                    unread.join("\", \"")
                )
            });
            (Some(template), note)
        };
        let (sparse_turns, unread) = turns("sparse_infill_rotate_template");
        unsupported.extend(unread);
        let (solid_turns, unread) = turns("solid_infill_rotate_template");
        unsupported.extend(unread);
        let closed_tops =
            pattern == Pattern::Honeycomb3D && settings.flag("infill_complete_top")? == Some(true);
        let mirrored = matches!(
            pattern,
            Pattern::ZigZag | Pattern::CrossZag | Pattern::LockedZag
        ) && settings.flag("symmetric_infill_y_axis")? == Some(true);
        // PrintConfig.hpp `is_adaptive_infill_pattern`: the pattern denser near
        // the part's surface than deep inside it.
        let graded = if matches!(pattern, Pattern::Gyroid | Pattern::TpmsD | Pattern::TpmsFk) {
            graded(settings)?
        } else {
            None
        };
        // Fill.cpp `group_fills`, FillRectilinear.cpp `FillLockedZag`.
        let locked = if pattern == Pattern::LockedZag {
            // Bands are sparse fill, from its nozzle.
            let nozzle = match FeatureLines::from_settings(settings)? {
                Some(lines) => lines.of(Feature::SparseInfill).nozzle_diameter,
                None => (settings.floats("nozzle_diameter")?)
                    .and_then(|nozzles| nozzles.first().copied().flatten())
                    .unwrap_or(defaults.widths.nozzle_diameter),
            };
            let mut band = |[width, density, key]: [&str; 3]| -> Result<crate::Band, ConfigError> {
                let width = match settings.float_or_percent(width)? {
                    Some(width) => width.resolve(nozzle),
                    None => nozzle,
                };
                let density = match settings.float_or_percent(density)? {
                    Some(FloatOrPercent::Percent(percent) | FloatOrPercent::Value(percent)) => {
                        (percent / 100.0).clamp(0.0, 1.0)
                    }
                    None => 0.25,
                };
                // The octree patterns and lightning are the zigzag there
                // too: they need more of the part than a band knows.
                let own = [
                    "default",
                    "lockedzag",
                    "adaptivecubic",
                    "supportcubic",
                    "lightning",
                ];
                let pattern = (settings.text(key)).filter(|name| !own.contains(name));
                let laid = pattern.and_then(pattern_named);
                if let (Some(asked), None) = (pattern, laid) {
                    unsupported.push(format!("{key} \"{asked}\": laid as a zigzag"));
                }
                Ok(crate::Band {
                    pattern: laid,
                    density,
                    width: if width > 0.0 {
                        width
                    } else {
                        Flow::auto_width(nozzle)
                    },
                })
            };
            Some(crate::Locked {
                skin: band([
                    "skin_infill_line_width",
                    "skin_infill_density",
                    "locked_skin_infill_pattern",
                ])?,
                skeleton: band([
                    "skeleton_infill_line_width",
                    "skeleton_infill_density",
                    "locked_skeleton_infill_pattern",
                ])?,
                skin_depth: settings.float("skin_infill_depth")?.unwrap_or(2.0).max(0.0),
                lock_depth: settings.float("infill_lock_depth")?.unwrap_or(1.0).max(0.0),
                all: settings.flag("infill_instead_top_bottom_surfaces")? == Some(true),
                bearing: false,
            })
        } else {
            None
        };
        // A pattern of infill, but none surfaces are ironed in
        // (`enum_values_only`, aceRage/EdgeSlicer#1791).
        if let Some(other) = settings.text("ironing_pattern")
            && !matches!(other, "rectilinear" | "zig-zag" | "concentric")
        {
            unsupported.push(format!(
                "ironing_pattern \"{other}\": not a pattern surfaces are ironed in; straight \
                 lines are laid"
            ));
        }
        // Straight lines and loops are what this engine lays on a surface; any other
        // pattern is laid as joined lines and said so.
        let mut lines = |key: &str, joined: bool, ordered: bool| {
            let plain = crate::SolidLines {
                joined: true,
                ..crate::SolidLines::default()
            };
            let pattern = settings.texts(key).and_then(|pattern| pattern.first());
            match pattern.map(String::as_str) {
                None => crate::SolidLines {
                    joined,
                    ordered,
                    ..plain
                },
                Some("monotonicline") => crate::SolidLines {
                    joined: false,
                    ordered: true,
                    ..plain
                },
                Some("monotonic") => crate::SolidLines {
                    ordered: true,
                    ..plain
                },
                Some("rectilinear") => plain,
                Some("alignedrectilinear") => crate::SolidLines {
                    steady: true,
                    ..plain
                },
                Some("concentric") => crate::SolidLines {
                    loops: Some(Follow::Edges),
                    ..plain
                },
                Some("contourconcentric") => crate::SolidLines {
                    loops: Some(Follow::Contour),
                    ..plain
                },
                Some("spiralinset") => crate::SolidLines {
                    loops: Some(Follow::Spiral),
                    ..plain
                },
                Some("archimedeanchords") => crate::SolidLines {
                    curve: Some(Curve::Archimedean),
                    ..plain
                },
                Some("octagramspiral") => crate::SolidLines {
                    curve: Some(Curve::Octagram),
                    ..plain
                },
                Some("hilbertcurve") => crate::SolidLines {
                    curve: Some(Curve::Hilbert),
                    ..plain
                },
                Some(other) => {
                    unsupported.push(format!(
                        "{key} \"{other}\": laid as straight lines joined at their ends"
                    ));
                    plain
                }
            }
        };
        let top_lines = lines(
            "top_surface_pattern",
            defaults.top_joined,
            defaults.top_ordered,
        );
        // The flow rate calibration's order for its top surfaces
        // (`calib_flowrate_topinfill_special_order`, set on its tiles by
        // Plater.cpp `adjust_settings_for_flowrate_calib`): the chords
        // first, then the spiral in the middle from the inside out. The
        // reference follows it only while the surface's fill order is
        // the default (FillPlanePath.cpp). Read whatever the pattern, so
        // that it is followed set on an object.
        let fill_order = settings
            .text("top_surface_fill_order")
            .unwrap_or("default")
            .to_owned();
        let flow_calib_order =
            flag("calib_flowrate_topinfill_special_order", false)? && fill_order == "default";
        let bottom_lines = lines(
            "bottom_surface_pattern",
            defaults.bottom_joined,
            defaults.bottom_ordered,
        );
        let solid_lines = lines(
            "internal_solid_infill_pattern",
            defaults.solid_joined,
            defaults.solid_ordered,
        );
        // The solid fill under a top surface has a pattern of its own only
        // with more than two top shell layers and a top surface laid
        // short of full (Fill.cpp `group_fills`); otherwise the setting
        // changes nothing.
        let top_shell_layers = count("top_shell_layers", defaults.top_shell_layers)?;
        // `crossing` lays these patterns as `default` does: the two differ
        // for the octree ones alone, laid several lines wide (Fill.cpp
        // `group_fills`).
        let octree_crossing = octree
            && side_by_side > 1
            && settings.text("sparse_infill_strategy") == Some("crossing");
        let non_crossing = match settings.text("sparse_infill_strategy") {
            None | Some("default" | "crossing") => false,
            Some("non_crossing") => unsupported_pattern.is_none(),
            Some(other) => {
                return Err(ConfigError::BadValue {
                    key: "sparse_infill_strategy".into(),
                    found: other.into(),
                    expected: "default, crossing or non_crossing",
                });
            }
        };
        // PrintConfig.hpp `supports_under_top_infill`.
        let can_reinforce = pattern != Pattern::LockedZag
            && !octree
            && pattern != Pattern::Lightning
            && graded.is_none();
        let reinforcement = {
            let layers = settings.integer("under_top_infill_layers")?.unwrap_or(0);
            let percent = match settings.float_or_percent("under_top_infill_density")? {
                Some(FloatOrPercent::Percent(percent) | FloatOrPercent::Value(percent)) => percent,
                None => 40.0,
            };
            let topmost = match settings.text("under_top_infill_scope") {
                None | Some("all_exposed") => false,
                Some("topmost") => true,
                Some(other) => {
                    return Err(ConfigError::BadValue {
                        key: "under_top_infill_scope".into(),
                        found: other.into(),
                        expected: "all_exposed or topmost",
                    });
                }
            };
            let min_width = settings.float("under_top_infill_min_width")?.unwrap_or(0.0);
            usize::try_from(layers)
                .ok()
                .filter(|layers| *layers > 0 && (1.0..=99.0).contains(&percent))
                .map(|layers| crate::Reinforcement {
                    layers,
                    density: percent / 100.0,
                    topmost,
                    min_width,
                })
        };
        let under_top = match settings.text("undertop_surface_pattern") {
            Some(pattern)
                if pattern != "default" && top_shell_layers > 2 && top_surface_density < 1.0 =>
            {
                Some(lines("undertop_surface_pattern", true, false))
            }
            _ => None,
        };
        // A spiral turns about the middle of each surface, or a top's and a
        // bottom's about the body's or the object's
        // (FillPlanePath.cpp `_fill_surface_single`; a Hilbert curve is laid
        // from that box's corner).
        let centre = settings
            .text("center_of_surface_pattern")
            .unwrap_or("each_surface");
        let centre = match centre {
            "each_model" => crate::SurfaceCentre::Model,
            "each_assembly" => crate::SurfaceCentre::Assembly,
            _ => crate::SurfaceCentre::Surface,
        };
        // One pattern over the whole surface (Fill.cpp `group_fills`,
        // PrintConfig.hpp `is_global_fill_pattern`): straight lines that are
        // not `monotonic` are swept across the holes, and what is laid along
        // the contour or a spiral is laid from its start on where no order
        // is set. The loops of `concentric` are left as they are.
        let across = |key: &str, lines: &str| -> Result<bool, ConfigError> {
            Ok(flag(key, false)?
                && match settings.texts(lines).and_then(|pattern| pattern.first()) {
                    // The reference's default.
                    None => lines == "top_surface_pattern",
                    Some(pattern) => matches!(
                        pattern.as_str(),
                        "monotonicline" | "rectilinear" | "alignedrectilinear"
                    ),
                })
        };
        // A bridge over air by what holds it (Fill.cpp `bridge_pattern`).
        let named = |key: &'static str| match settings.text(key) {
            None | Some("rectilinear") => Ok(Some(AirPattern::Lines)),
            Some("onewayrectilinear") => Ok(Some(AirPattern::OneWay)),
            Some("contourconcentric") => Ok(Some(AirPattern::Loops(Follow::Contour))),
            Some("spiralinset") => Ok(Some(AirPattern::Loops(Follow::Spiral))),
            Some("wave") => Ok(Some(AirPattern::Waves { zig_zag: false })),
            Some("wavezigzag") => Ok(Some(AirPattern::Waves { zig_zag: true })),
            Some("auto") => Ok(None),
            // As the other bridges: no pattern of theirs, and the reference
            // refuses it there (PrintConfig.cpp `validate`).
            Some("same") if key == "cantilever_bridge_pattern" => Ok(None),
            Some(other) => Err(ConfigError::BadValue {
                key: key.into(),
                found: other.into(),
                expected: "auto, rectilinear, onewayrectilinear, contourconcentric, \
                    spiralinset, wave or wavezigzag",
            }),
        };
        let automatic = settings.text("bridge_pattern") == Some("auto");
        let held = named("bridge_pattern")?.unwrap_or_default();
        // Read whatever the others are: a name it may not have is refused
        // with `auto` for them too.
        let alone = named("cantilever_bridge_pattern")?;
        let cantilever = match settings.text("cantilever_bridge_pattern") {
            None | Some("same") if !automatic => held,
            // Lines in the air that something else holds up need no waves.
            _ if automatic && flag("enable_support", false)? => held,
            Some("auto") if flag("enable_support", false)? => held,
            _ if automatic => AirPattern::Waves { zig_zag: false },
            Some("auto") => AirPattern::Waves { zig_zag: false },
            _ => alone.unwrap_or(held),
        };
        // Never the order of least travel: with it a loop might be laid in
        // the air before those that hold it.
        let bridge_order = match settings.text("bridge_fill_order") {
            Some("outward") => LoopOrder::Outward,
            _ => LoopOrder::Inward,
        };
        let bridge_lines = [held, cantilever].contains(&AirPattern::Lines);
        let across = [
            across("top_surface_global_fill", "top_surface_pattern")?,
            across("bottom_surface_global_fill", "bottom_surface_pattern")?,
            flag("bridge_global_fill", false)? && bridge_lines,
        ];
        let order_of = |key: &str, whole: LoopOrder| match settings.text(key) {
            None | Some("default") => Ok(whole),
            Some("outward") => Ok(LoopOrder::Outward),
            Some("inward") => Ok(LoopOrder::Inward),
            Some(other) => Err(ConfigError::BadValue {
                key: key.into(),
                found: other.into(),
                expected: "default, inward or outward",
            }),
        };
        let whole = |global: &str, order: LoopOrder| -> Result<LoopOrder, ConfigError> {
            Ok(if flag(global, false)? {
                order
            } else {
                LoopOrder::Default
            })
        };
        let loops = |follow: Option<Follow>, order: &str, global: &str| {
            let Some(follow) = follow else {
                return Ok(None);
            };
            let whole = match follow {
                Follow::Edges | Follow::Spiral => LoopOrder::Default,
                Follow::Contour => whole(global, LoopOrder::Inward)?,
            };
            Ok(Some((follow, order_of(order, whole)?)))
        };
        let top_loops = loops(
            top_lines.loops,
            "top_surface_fill_order",
            "top_surface_global_fill",
        )?;
        let bottom_loops = loops(
            bottom_lines.loops,
            "bottom_surface_fill_order",
            "bottom_surface_global_fill",
        )?;
        // Along a spiral from the middle out; a Hilbert curve has no order
        // (Fill.cpp `group_fills`).
        let along = |curve: Option<Curve>, order: &str, global: &str| {
            let Some(curve) = curve else {
                return Ok(None);
            };
            let order = match curve {
                Curve::Hilbert => LoopOrder::Default,
                _ => order_of(order, whole(global, LoopOrder::Outward)?)?,
            };
            Ok(Some((curve, order)))
        };
        let curves = [
            along(
                top_lines.curve,
                "top_surface_fill_order",
                "top_surface_global_fill",
            )?,
            along(
                bottom_lines.curve,
                "bottom_surface_fill_order",
                "bottom_surface_global_fill",
            )?,
            (solid_lines.curve).map(|curve| (curve, LoopOrder::Default)),
        ];
        // Sparse fill laid once every few layers (PrintObject.cpp
        // `combine_infill`): never with no sparse fill. Their height
        // together stays under the nozzle's bore, or under
        // `infill_combination_max_layer_height` where that is less (a
        // percentage of the bore; 0 is the bore).
        let mut combines_solid = None;
        let combination = if flag("infill_combination", false)? {
            let nozzle = match FeatureLines::from_settings(settings)? {
                // The finest that lays the walls or the fill inside them.
                Some(lines) => [
                    Feature::InnerWall,
                    Feature::SparseInfill,
                    Feature::SolidInfill,
                ]
                .map(|feature| lines.of(feature).nozzle_diameter)
                .into_iter()
                .fold(f64::INFINITY, f64::min),
                None => settings
                    .floats("nozzle_diameter")?
                    .and_then(|nozzles| nozzles.first().copied().flatten())
                    .unwrap_or(defaults.widths.nozzle_diameter),
            };
            let most = settings
                .float_or_percent("infill_combination_max_layer_height")?
                .unwrap_or(FloatOrPercent::Percent(100.0))
                .resolve(nozzle);
            let density = match settings.float_or_percent("sparse_infill_density")? {
                Some(FloatOrPercent::Percent(percent) | FloatOrPercent::Value(percent)) => percent,
                None => defaults.sparse_infill_density_percent,
            };
            if density >= 100.0 {
                combines_solid = Some(matches!(
                    settings.text("internal_solid_infill_pattern"),
                    None | Some("monotonic" | "rectilinear")
                ));
            }
            if density > 0.0 {
                Some(if most > 0.0 { most.min(nozzle) } else { nozzle })
            } else {
                None
            }
        } else {
            None
        };
        // Bambu Studio's projects have three words of their own, and older
        // ones a switch (Format/BambuKeyAliases.cpp `make_enum_aliases`,
        // PrintConfig.cpp `handle_legacy`).
        let ensure_vertical_shells = match settings
            .texts("ensure_vertical_shell_thickness")
            .and_then(|found| found.first())
            .map(String::as_str)
        {
            None | Some("ensure_all" | "enabled" | "1") => Ensure::All(0),
            Some("ensure_moderate" | "partial" | "0") => Ensure::Moderate,
            Some("ensure_critical_only") => Ensure::CriticalOnly,
            Some("none" | "disabled") => Ensure::None,
            Some(other) => {
                unsupported.push(format!(
                    "ensure_vertical_shell_thickness \"{other}\" is not a value of it: \"ensure_all\" is taken"
                ));
                Ensure::All(0)
            }
        };
        // From half to all of it: the reference will not slice a project
        // that says anything else ("not in range [50,100]").
        let elephant_foot_density =
            match settings.float_or_percent("elefant_foot_layers_density")? {
                Some(FloatOrPercent::Percent(percent) | FloatOrPercent::Value(percent)) => {
                    if !(50.0..=100.0).contains(&percent) {
                        return Err(ConfigError::BadValue {
                            key: "elefant_foot_layers_density".into(),
                            found: percent.to_string(),
                            expected: "from 50% to 100%",
                        });
                    }
                    percent / 100.0
                }
                None => defaults.elephant_foot_density,
            };
        let density = match settings.float_or_percent("sparse_infill_density")? {
            // A percentage whether or not the sign is written.
            Some(FloatOrPercent::Percent(percent) | FloatOrPercent::Value(percent)) => percent,
            None => defaults.sparse_infill_density_percent,
        };
        Ok(Self {
            top_shell_layers,
            bottom_shell_layers: count("bottom_shell_layers", defaults.bottom_shell_layers)?,
            over_support_surfaces: settings.flag("over_support_surfaces")?.unwrap_or(false),
            top_shell_thickness: thickness("top_shell_thickness", defaults.top_shell_thickness)?,
            bottom_shell_thickness: thickness(
                "bottom_shell_thickness",
                defaults.bottom_shell_thickness,
            )?,
            sparse_infill_density_percent: density,
            pattern,
            unsupported_pattern,
            infill_direction: settings
                .float("infill_direction")?
                .unwrap_or(defaults.infill_direction),
            lateral_lattice_angles: (
                settings
                    .float("lateral_lattice_angle_1")?
                    .unwrap_or(defaults.lateral_lattice_angles.0),
                settings
                    .float("lateral_lattice_angle_2")?
                    .unwrap_or(defaults.lateral_lattice_angles.1),
            ),
            align_to_model,
            separated,
            centre,
            closed_tops,
            mirrored,
            locked,
            infill_shift_step: settings
                .float("infill_shift_step")?
                .unwrap_or(defaults.infill_shift_step),
            infill_overhang_angle: settings
                .float("infill_overhang_angle")?
                .unwrap_or(defaults.infill_overhang_angle),
            solid_infill_direction: settings
                .float("solid_infill_direction")?
                .unwrap_or(defaults.solid_infill_direction),
            top_surface_density,
            bottom_surface_density,
            under_top,
            reinforcement,
            can_reinforce,
            // PrintConfig.cpp: from 5 to 85 degrees each.
            lightning_angles: {
                let angle = |key: &str| -> Result<f64, ConfigError> {
                    Ok(settings.float(key)?.unwrap_or(45.0).clamp(5.0, 85.0))
                };
                [
                    angle("lightning_overhang_angle")?,
                    angle("lightning_prune_angle")?,
                    angle("lightning_straightening_angle")?,
                ]
            },
            non_crossing,
            extra_solid_infills: settings
                .text("extra_solid_infills")
                .unwrap_or_default()
                .to_owned(),
            // A percentage, 0 to 100 in the reference; the fills clamp
            // what is outside (`sanitize_smooth_factor`).
            side_by_side,
            octree_crossing,
            gyroid_optimized: settings
                .flag("gyroid_optimized")?
                .unwrap_or(defaults.gyroid_optimized),
            graded,
            smooth_factor: match settings.float_or_percent("sparse_infill_smooth_factor")? {
                Some(FloatOrPercent::Percent(percent) | FloatOrPercent::Value(percent)) => {
                    0.01 * percent
                }
                None => defaults.smooth_factor,
            },
            resolution: number("resolution", defaults.resolution)?,
            combination,
            combines_solid,
            top_layer_direction: surface_direction("top_layer_direction")?,
            bottom_layer_direction: surface_direction("bottom_layer_direction")?,
            steady_direction: steady_direction(settings)?,
            sparse_turns,
            solid_turns,
            minimum_sparse_infill_area: settings
                .float("minimum_sparse_infill_area")?
                .unwrap_or(defaults.minimum_sparse_infill_area),
            infill_anchor_max: settings
                .float_or_percent("infill_anchor_max")?
                .unwrap_or(defaults.infill_anchor_max),
            infill_anchor: settings
                .float_or_percent("infill_anchor")?
                .unwrap_or(defaults.infill_anchor),
            sparse_infill_line_width: width("sparse_infill_line_width")?,
            internal_solid_infill_line_width: width("internal_solid_infill_line_width")?,
            top_surface_line_width: width("top_surface_line_width")?,
            initial_layer_infill_line_width: edge_extrusion::initial_layer_infill_line_width(
                settings,
            )?,
            outer_wall_line_width: width("outer_wall_line_width")?,
            inner_wall_line_width: width("inner_wall_line_width")?,
            wall_loops: count("wall_loops", defaults.wall_loops)?,
            one_wall: [
                flag("only_one_wall_top", false)?,
                flag("only_one_wall_bottom", false)?,
            ],
            surface_growth: [
                surface_growth(
                    settings,
                    [
                        "top_surface_expansion",
                        "top_surface_expansion_margin",
                        "top_surface_expansion_direction",
                    ],
                )?,
                surface_growth(
                    settings,
                    [
                        "bottom_surface_expansion",
                        "bottom_surface_expansion_margin",
                        "bottom_surface_expansion_direction",
                    ],
                )?,
            ],
            widths: LineWidths {
                line_width: width("line_width")?,
                initial_layer_line_width: width("initial_layer_line_width")?,
                nozzle_diameter: settings
                    .floats("nozzle_diameter")?
                    .and_then(|nozzles| nozzles.first().copied().flatten())
                    .unwrap_or(defaults.widths.nozzle_diameter),
            },
            bridge_flow: number("bridge_flow", defaults.bridge_flow)?,
            thick_bridges: flag("thick_bridges", defaults.thick_bridges)?,
            bridge_density: share("bridge_density", defaults.bridge_density)?,
            // From nothing to 999 mm, as the reference allows.
            bridge_expansion_extra: match settings.float("bridge_expansion_extra")? {
                Some(extra) if !(0.0..=999.0).contains(&extra) => {
                    return Err(ConfigError::BadValue {
                        key: "bridge_expansion_extra".into(),
                        found: extra.to_string(),
                        expected: "from 0 to 999",
                    });
                }
                found => found.unwrap_or(defaults.bridge_expansion_extra),
            },
            bridge_line_width: edge_extrusion::bridge_line_width(settings, Feature::SolidInfill)?,
            by_feature: FeatureLines::from_settings(settings)?,
            thick_internal_bridges: flag(
                "thick_internal_bridges",
                defaults.thick_internal_bridges,
            )?,
            internal_bridge_density: share(
                "internal_bridge_density",
                defaults.internal_bridge_density,
            )?,
            internal_bridge_filter: match settings.text("dont_filter_internal_bridges") {
                None => defaults.internal_bridge_filter,
                Some("disabled") => InternalBridgeFilter::Filter,
                Some("limited") => InternalBridgeFilter::Limited,
                Some("nofilter") => InternalBridgeFilter::NoFilter,
                Some(other) => {
                    return Err(ConfigError::BadValue {
                        key: "dont_filter_internal_bridges".into(),
                        found: other.to_owned(),
                        expected: "disabled, limited or nofilter",
                    });
                }
            },
            internal_bridge_angle: number("internal_bridge_angle", defaults.internal_bridge_angle)?,
            bridge_angle: number("bridge_angle", defaults.bridge_angle)?,
            relative_bridge_angle: flag("relative_bridge_angle", defaults.relative_bridge_angle)?,
            extra_bridge_layer: match settings.text("enable_extra_bridge_layer") {
                None => defaults.extra_bridge_layer,
                Some("disabled") => ExtraBridgeLayer::None,
                Some("external_bridge_only") => ExtraBridgeLayer::External,
                Some("internal_bridge_only") => ExtraBridgeLayer::Internal,
                Some("apply_to_all") => ExtraBridgeLayer::All,
                Some(other) => {
                    return Err(ConfigError::BadValue {
                        key: "enable_extra_bridge_layer".into(),
                        found: other.to_owned(),
                        expected: "disabled, external_bridge_only, internal_bridge_only or apply_to_all",
                    });
                }
            },
            top_ordered: top_lines.ordered,
            bottom_ordered: bottom_lines.ordered,
            solid_ordered: solid_lines.ordered,
            across,
            steady: [top_lines, bottom_lines, solid_lines].map(|lines| lines.steady),
            gap_fill_target: match settings.text("gap_fill_target") {
                None => defaults.gap_fill_target,
                Some("everywhere") => crate::GapFillTarget::Everywhere,
                Some("topbottom") => crate::GapFillTarget::TopBottom,
                Some("nowhere") => crate::GapFillTarget::Nowhere,
                Some(other) => {
                    return Err(ConfigError::BadValue {
                        key: "gap_fill_target".into(),
                        found: other.to_owned(),
                        expected: "everywhere, topbottom or nowhere",
                    });
                }
            },
            filter_out_gap_fill: number("filter_out_gap_fill", defaults.filter_out_gap_fill)?,
            top_joined: top_lines.joined,
            curves,
            flow_calib_order,
            bottom_joined: bottom_lines.joined,
            solid_joined: solid_lines.joined,
            top_loops,
            bottom_loops,
            solid_loops: solid_lines.loops,
            bridge_patterns: [held, cantilever],
            bridge_order,
            thick_waves: flag("thick_wave_bridges", defaults.thick_waves)?,
            ensure_vertical_shells,
            elephant_foot_density,
            // Fill.cpp takes it for one where it is set to less.
            elephant_foot_layers: settings
                .integer("elefant_foot_compensation_layers")?
                .map_or(defaults.elephant_foot_layers, |layers| {
                    usize::try_from(layers).unwrap_or(0).max(1)
                }),
            detect_narrow_solid: flag(
                "detect_narrow_internal_solid_infill",
                defaults.detect_narrow_solid,
            )?,
            seam_gap: settings
                .float_or_percent("seam_gap")?
                .unwrap_or(defaults.seam_gap),
            // Whichever tool lays them (`min_physical_nozzle_diameter`).
            smallest_nozzle: settings
                .floats("nozzle_diameter")?
                .and_then(|nozzles| nozzles.into_iter().flatten().reduce(f64::min))
                .unwrap_or(defaults.smallest_nozzle),
            unsupported,
        })
    }

    /// What the width of a line of `feature` falls back on, and the nozzle
    /// that lays it.
    fn widths_of(&self, feature: Feature) -> LineWidths {
        (self.by_feature.as_ref()).map_or(self.widths, |lines| lines.of(feature))
    }

    /// A line of `feature` on a layer of this height, on the bed (`first`)
    /// or not (`LayerRegion::flow`).
    fn laid(&self, feature: Feature, height: f64, first: bool) -> Result<Flow, FlowError> {
        self.laid_over(&self.widths_of(feature), feature, height, first)
    }

    /// The same, above the bed.
    fn line(&self, feature: Feature, height: f64) -> Result<Flow, FlowError> {
        self.laid(feature, height, false)
    }

    /// The same for a feature that is fill, which on the bed may have a
    /// width of its own (`initial_layer_infill_line_width`).
    fn filled(&self, feature: Feature, height: f64, first: bool) -> Result<Flow, FlowError> {
        let mut widths = self.widths_of(feature);
        if self.initial_layer_infill_line_width > 0.0 {
            widths.initial_layer_line_width =
                FloatOrPercent::Value(self.initial_layer_infill_line_width);
        }
        self.laid_over(&widths, feature, height, first)
    }

    fn laid_over(
        &self,
        widths: &LineWidths,
        feature: Feature,
        height: f64,
        first: bool,
    ) -> Result<Flow, FlowError> {
        let nozzle = widths.nozzle_diameter;
        let (width, auto) = match feature {
            Feature::OuterWall => (self.outer_wall_line_width, Flow::auto_width(nozzle)),
            Feature::InnerWall => (self.inner_wall_line_width, Flow::auto_width(nozzle)),
            Feature::SparseInfill => (self.sparse_infill_line_width, Flow::auto_width(nozzle)),
            Feature::SolidInfill => (
                self.internal_solid_infill_line_width,
                Flow::auto_width(nozzle),
            ),
            // A top surface left unset is drawn at the nozzle's own width.
            Feature::TopSurface => (self.top_surface_line_width, nozzle),
            Feature::BottomSurface => (
                (self.by_feature.as_ref())
                    .map_or(self.internal_solid_infill_line_width, |lines| lines.bottom),
                Flow::auto_width(nozzle),
            ),
        };
        Flow::from_widths(widths, width, auto, height, first)
    }

    /// What classifying surfaces needs for layers of this height.
    pub fn shells(&self, layer_height: f64) -> Result<Shells, FlowError> {
        let outer = self.line(Feature::OuterWall, layer_height)?;
        let solid = self.line(Feature::SolidInfill, layer_height)?;
        Ok(Shells {
            top_layers: self.top_shell_layers,
            bottom_layers: self.bottom_shell_layers,
            top_thickness: self.top_shell_thickness,
            bottom_thickness: self.bottom_shell_thickness,
            sparse_density: self.sparse_infill_density_percent / 100.0,
            opening: scaled(outer.width / 10.0),
            ensure: match self.ensure_vertical_shells {
                Ensure::All(_) => Ensure::All(scaled(solid.spacing)),
                other => other,
            },
            solid_width: solid.scaled_width(),
            // Set by the caller, who knows how high the first layer is.
            first_solid_width: solid.scaled_width(),
            first_outer_width: outer.scaled_width(),
            outer_spacing: outer.scaled_spacing(),
            outer_width: outer.scaled_width(),
            // The width of the walls: the outer one's and every inner
            // one's (`offset_distance` in `detect_surfaces_type`).
            second_bridge: if self.extra_bridge_layer.external() {
                let inner = self.line(Feature::InnerWall, layer_height)?;
                Some(
                    outer.scaled_width()
                        + inner.scaled_width() * self.wall_loops.saturating_sub(1) as Coord,
                )
            } else {
                None
            },
            // Set by the caller where shares are shells of their own.
            interface: false,
            held_up: false,
            top_growth: self.growth(layer_height, layer_height, true)?[0],
            bottom_growth: self.growth(layer_height, layer_height, true)?[1],
        })
    }

    /// How wide solid lines inside the part and an outer wall are on the
    /// first layer, which only on the bed has widths of its own.
    pub fn first_shell_widths(
        &self,
        first_layer_height: f64,
        on_bed: bool,
    ) -> Result<(Coord, Coord), FlowError> {
        let auto = Flow::auto_width(self.widths.nozzle_diameter);
        let mut infill = self.widths;
        if self.initial_layer_infill_line_width > 0.0 {
            infill.initial_layer_line_width =
                FloatOrPercent::Value(self.initial_layer_infill_line_width);
        }
        let of = |widths, width| -> Result<Coord, FlowError> {
            let flow = Flow::from_widths(widths, width, auto, first_layer_height, on_bed)?;
            Ok(flow.scaled_width())
        };
        Ok((
            of(&infill, self.internal_solid_infill_line_width)?,
            of(&self.widths, self.outer_wall_line_width)?,
        ))
    }

    /// How top surfaces are grown and how bottom ones, if they are, given
    /// the heights of the first layer and of the others, and whether the
    /// first is laid on the bed and not on a raft. A top surface with
    /// no fill has nothing to grow, and one without shell layers is none
    /// (PrintObject.cpp `detect_surfaces_type`).
    pub fn growth(
        &self,
        first_layer_height: f64,
        layer_height: f64,
        on_bed: bool,
    ) -> Result<[Option<crate::Growth>; 2], FlowError> {
        let grown = [
            self.top_shell_layers > 0 && self.top_surface_density > 0.0,
            self.bottom_shell_layers > 0,
        ];
        let mut found = [None; 2];
        for (at, grows) in grown.into_iter().enumerate() {
            let (distance, margin, direction) = self.surface_growth[at];
            if !grows || distance <= 0.0 {
                continue;
            }
            let loops = if self.one_wall[at] {
                self.wall_loops.min(1)
            } else {
                self.wall_loops
            };
            // On the first layer, then on the others.
            let sizes = |first: bool| -> Result<(Coord, Coord), FlowError> {
                let height = if first {
                    first_layer_height
                } else {
                    layer_height
                };
                let first = first && on_bed;
                let wall = |feature| self.laid(feature, height, first);
                let walls = if loops == 0 {
                    0
                } else {
                    wall(Feature::OuterWall)?.scaled_width()
                        + wall(Feature::InnerWall)?.scaled_spacing() * (loops - 1) as Coord
                };
                let line = self.filled(
                    match at {
                        0 => Feature::TopSurface,
                        _ => Feature::SolidInfill,
                    },
                    height,
                    first,
                )?;
                Ok((walls, line.scaled_width()))
            };
            let (first, others) = (sizes(true)?, sizes(false)?);
            found[at] = Some(crate::Growth {
                distance: scaled(distance),
                direction,
                margin: scaled(margin),
                walls: [first.0, others.0],
                least: [first.1, others.1],
            });
        }
        Ok(found)
    }

    /// What the walls take of a face's size on both its sides together, as
    /// the reference counts it off before it looks whether a bridge is
    /// short (PrintObject.cpp `detect_surfaces_type`, `wall_band`).
    pub fn wall_band(&self, layer_height: f64) -> Result<Coord, FlowError> {
        let inner = self.line(Feature::InnerWall, layer_height)?;
        Ok(2 * self.wall_loops as Coord * inner.scaled_spacing())
    }

    /// The one set of walls a layer of this height, on the bed (`first`) or
    /// above it, would have were it all in one filament, or none with no
    /// walls (`PrintObject::discover_vertical_shells`).
    pub fn walls_around(
        &self,
        layer_height: f64,
        first: bool,
    ) -> Result<Option<WallsAround>, FlowError> {
        if self.wall_loops == 0 {
            return Ok(None);
        }
        let (outer, inner) = (
            self.laid(Feature::OuterWall, layer_height, first)?,
            self.laid(Feature::InnerWall, layer_height, first)?,
        );
        Ok(Some(WallsAround {
            depth: 0.5 * (outer.scaled_width() + outer.scaled_spacing()) as f64
                + (inner.scaled_spacing() * (self.wall_loops - 1) as Coord) as f64,
            spacing: outer.scaled_spacing().min(inner.scaled_spacing()),
        }))
    }

    /// How closely the lines a shell is measured by lie on a layer of this
    /// height, on the bed (`first`) or above it (`LayerRegion::flow`).
    pub fn spacings(&self, layer_height: f64, first: bool) -> Result<Spacings, FlowError> {
        Ok(Spacings {
            solid: (self.filled(Feature::SolidInfill, layer_height, first)?).scaled_spacing(),
            outer: (self.laid(Feature::OuterWall, layer_height, first)?).scaled_spacing(),
        })
    }

    /// How far outward-facing surfaces reach into the fill beside them on a
    /// layer of this height, on the bed (`first`) or above it
    /// (`LayerRegion::process_external_surfaces`).
    pub fn anchoring(&self, layer_height: f64, first: bool) -> Result<Anchoring, FlowError> {
        let (outer, inner) = (
            self.laid(Feature::OuterWall, layer_height, first)?,
            self.laid(Feature::InnerWall, layer_height, first)?,
        );
        let solid = self.filled(Feature::SolidInfill, layer_height, first)?;
        // With no walls there is nothing to reach past.
        let (shell, least) = if self.wall_loops > 0 {
            (
                0.5 * outer.scaled_width() as f64
                    + (outer.scaled_spacing()
                        + inner.scaled_spacing() * (self.wall_loops - 1) as Coord)
                        as f64,
                inner.scaled_spacing(),
            )
        } else {
            (100.0, 100)
        };
        Ok(Anchoring {
            into_sparse: least,
            into_solid: (shell * std::f64::consts::SQRT_2) as Coord,
            bridge_extra: scaled(self.bridge_expansion_extra),
            bridge_angle: (self.bridge_angle > 0.0)
                .then(|| (self.bridge_angle.to_radians(), self.relative_bridge_angle)),
            align_to_model: self.align_to_model,
            closing: (0.55 * 0.65 * 1.05 * solid.scaled_spacing() as f64) as Coord,
            // An empty inside is not filled however small it is
            // (LayerRegion.cpp `process_external_surfaces`).
            minimum_sparse_area: if self.sparse_infill_density_percent > 0.0 {
                self.minimum_sparse_infill_area
            } else {
                0.0
            },
        })
    }

    /// What laying bridges over infill needs on layers of this height
    /// (`PrintObject::bridge_over_infill`).
    pub fn over_infill(&self, layer_height: f64) -> Result<OverInfill, FlowError> {
        let params = self.params(layer_height, false)?;
        // The round thread of a thick bridge, whether or not bridges
        // over infill are laid thick (`bridging_flow(frSolidInfill, true)`).
        let thread = params
            .solid
            .bridging_sized(self.bridge_flow, true, self.bridge_line_width)?;
        Ok(OverInfill {
            spacing: params.solid.scaled_spacing(),
            spacings: Vec::new(),
            filter: self.internal_bridge_filter,
            thread_spacing: thread.scaled_spacing(),
            thread_width: thread.scaled_width(),
            thread_height: thread.height,
            direction: self.bridged_across(self.infill_direction),
            // PrintObject.cpp, "Preserve the user's absolute or relative
            // internal bridge angle override": only one above zero counts.
            set_angle: (self.internal_bridge_angle > 0.0).then(|| {
                (
                    self.internal_bridge_angle.to_radians(),
                    self.relative_bridge_angle,
                )
            }),
        })
    }

    /// Whether some fill goes by the connected bodies of an object.
    pub fn goes_by_body(&self) -> bool {
        self.by_body() != (false, false) || self.centre == crate::SurfaceCentre::Model
    }

    /// Which of the sparse and the inner solid fill is laid about each
    /// connected body by itself: patterns that lie by the object and not by
    /// the surface they fill (PrintConfig.hpp `is_separable_infill_pattern`).
    fn by_body(&self) -> (bool, bool) {
        let by_surface = matches!(
            self.pattern,
            Pattern::Concentric
                | Pattern::AdaptiveCubic
                | Pattern::SupportCubic
                | Pattern::Lightning
        );
        (
            self.separated && !by_surface,
            self.separated && self.solid_loops.is_none(),
        )
    }

    /// Which way a bridge is laid over sparse fill that runs at `direction`,
    /// in degrees. (For 3D honeycomb and cross hatch the reference goes by
    /// `infill_direction` where a template turns the fill, which then says
    /// nothing of how it lies.)
    pub fn bridged_across(&self, direction: f64) -> BridgeDirection {
        match self.pattern {
            Pattern::Hilbert | Pattern::Octagram => {
                BridgeDirection::AcrossPattern(direction.to_radians())
            }
            Pattern::Honeycomb3D | Pattern::CrossHatch => {
                BridgeDirection::Fixed((direction + 45.0) * 2.0 * PI / 360.0)
            }
            _ => BridgeDirection::FromLines,
        }
    }

    /// Which way sparse and solid fill run on each layer of an object, where
    /// templates turn them: its `layers` from bottom to top above its foot
    /// and `height`, in mm.
    pub fn turns(&self, layers: &[(f64, f64)], layer_height: f64, height: f64) -> crate::Turns {
        let object = crate::TurnedObject {
            layers,
            layer_height,
            height,
            bottom_shell_layers: self.bottom_shell_layers,
            top_shell_layers: self.top_shell_layers,
        };
        let directions = |template: &Option<crate::TurnTemplate>| {
            template.as_ref().map(|turns| turns.directions(&object))
        };
        crate::Turns {
            sparse: directions(&self.sparse_turns),
            solid: directions(&self.solid_turns),
        }
    }

    /// Lays the sparse lines of a layer apart as on a layer of the
    /// object's own height, `layer_height`, with their anchors (Fill.cpp
    /// `group_fills`: internal sparse fill takes its spacing from the
    /// object's `layer_height`, so a layer of another height does not
    /// shift the pattern).
    pub fn space_sparse(
        &self,
        params: &mut FillParams,
        layer_height: f64,
    ) -> Result<(), FlowError> {
        // In single precision there (`SurfaceFillParams::spacing`).
        let line = self.line(Feature::SparseInfill, layer_height)?;
        let spacing = f64::from(line.float_spacing());
        params.sparse_spacing = spacing;
        params.sparse_link_max = self.infill_anchor_max.resolve(spacing).max(0.0);
        params.sparse_anchor = self
            .infill_anchor
            .resolve(spacing)
            .min(self.infill_anchor_max.resolve(spacing))
            .max(0.0);
        Ok(())
    }

    /// A sparse line laid this high: the line of a layer of sparse fill
    /// laid for several (`LayerRegion::flow(frInfill, thickness)`).
    pub fn sparse_flow(&self, height: f64) -> Result<Flow, FlowError> {
        self.line(Feature::SparseInfill, height)
    }

    /// A line of the band behind light walls, laid as the inner walls are
    /// (Fill.cpp `split_light_wall_bands`).
    pub fn band_flow(&self, height: f64, first_layer: bool) -> Result<Flow, FlowError> {
        self.laid_over(
            &self.widths_of(Feature::InnerWall),
            Feature::InnerWall,
            height,
            first_layer,
        )
    }

    /// The smallest nozzle and the seam gap, which the loops of a band go by.
    pub fn band_loops(&self) -> NarrowFill {
        NarrowFill {
            nozzle: self.smallest_nozzle,
            seam_gap: self.seam_gap,
        }
    }

    /// The same for a line of `laid`: each band of a locked zigzag keeps its
    /// own width (Fill.cpp `group_fills`, `skin_flow_params`).
    pub fn sparse_flow_as(&self, laid: Flow, height: f64) -> Result<Flow, FlowError> {
        if self.locked.is_some() {
            return Flow::new(laid.width, height, laid.nozzle_diameter);
        }
        self.sparse_flow(height)
    }

    /// The width of a sparse line past the first layer, in mm, which an
    /// octree pattern and lightning are spaced for: its own, else the
    /// common one, else what the nozzle that lays it does by itself
    /// (PrintRegion.cpp `sparse_infill_width`).
    fn sparse_layout_width(&self) -> f64 {
        let widths = self.widths_of(Feature::SparseInfill);
        let nozzle = widths.nozzle_diameter;
        [self.sparse_infill_line_width, widths.line_width]
            .map(|width| width.resolve(nozzle))
            .into_iter()
            .find(|width| *width > 0.0)
            .unwrap_or_else(|| Flow::auto_width(nozzle))
    }

    /// How far apart an octree pattern's lines lie at their closest, where
    /// the sparse fill is one (FillAdaptive.cpp `adaptive_fill_line_spacing`:
    /// the line's width over a third of the density, for three sets of
    /// lines share it). Each region has its own.
    pub fn octree_spacing(&self) -> Option<crate::OctreeSpacing> {
        let overhangs_only = match self.pattern {
            Pattern::AdaptiveCubic => false,
            Pattern::SupportCubic => true,
            _ => return None,
        };
        let density = self.sparse_infill_density_percent / 100.0;
        (density > 0.0).then(|| crate::OctreeSpacing {
            lines: self.sparse_layout_width() * self.side_by_side as f64 / (density / 3.0),
            overhangs_only,
        })
    }

    /// How lightning's branches grow, where the sparse fill is that
    /// (Generator.cpp, `Generator::Generator`).
    ///
    /// The reference takes the width, density and angles of an object's
    /// first region for all of it; here each region has its own.
    pub fn lightning_how(&self) -> Option<crate::LightningHow> {
        if self.pattern != Pattern::Lightning || self.sparse_infill_density_percent <= 0.0 {
            return None;
        }
        let whole = edge_geom::scaled(self.sparse_layout_width()) as f64 * 100.0;
        let [overhang, prune, straighten] =
            (self.lightning_angles).map(|angle| angle.to_radians().tan());
        Some(crate::LightningHow {
            radius: (whole * self.side_by_side as f64 / self.sparse_infill_density_percent)
                as Coord,
            overhang,
            prune,
            straighten,
        })
    }

    /// How far, in units, the sparse fill laid for several layers is
    /// kept off the rest of each layer's (PrintObject.cpp
    /// `combine_infill`): half an inner wall's width and a solid line's
    /// width and a half for the patterns whose fill reaches into the
    /// walls, half otherwise; and the least area, in units squared,
    /// worth laying so (`infill_area_threshold`, a solid line's spacing
    /// squared).
    pub fn combination_clearance(&self, layer_height: f64) -> Result<(Coord, f64), FlowError> {
        let (wall, solid) = (
            self.line(Feature::InnerWall, layer_height)?,
            self.line(Feature::SolidInfill, layer_height)?,
        );
        let reaches = self.combines_solid.unwrap_or(matches!(
            self.pattern,
            Pattern::Lines
                | Pattern::Line
                | Pattern::Grid
                | Pattern::LateralLattice
                | Pattern::Honeycomb
                | Pattern::LateralHoneycomb
        ));
        let reach = if reaches { 1.5 } else { 0.5 };
        let clearance = (0.5 * wall.scaled_width() as f32
            + reach as f32 * solid.scaled_width() as f32) as Coord;
        let spacing = solid.scaled_spacing() as f64;
        Ok((clearance, spacing * spacing))
    }

    /// What filling a layer of this height needs.
    pub fn params(&self, layer_height: f64, first_layer: bool) -> Result<FillParams, FlowError> {
        let flow = |feature| self.filled(feature, layer_height, first_layer);
        let sparse = flow(Feature::SparseInfill)?;
        let solid = flow(Feature::SolidInfill)?;
        let bottom = flow(Feature::BottomSurface)?;
        // `LayerRegion::bridging_flow`, with `bridge_line_width` where it
        // is set. Nothing bridges on the bed, and the first layer may be
        // too tall for a line of that width: there the width is left out
        // (Print.cpp `Print::validate` checks it against the print's
        // layer height alone).
        // A bridge over air is a bottom surface.
        let width = |feature| {
            let width = match &self.by_feature {
                Some(lines) => lines.bridge(feature),
                None => self.bridge_line_width,
            };
            if first_layer {
                return Ok(None);
            }
            edge_extrusion::check_bridge_line_width(
                width,
                layer_height,
                self.thick_bridges,
                self.thick_internal_bridges,
            )?;
            Ok(width)
        };
        let bridge = bottom.bridging_sized(
            self.bridge_flow,
            self.thick_bridges,
            width(Feature::BottomSurface)?,
        )?;
        // Lines in the air stay round, and melt into the one beside only when
        // laid closer than they are wide: 0.15 mm³/mm every 0.35 mm with a
        // 0.4 mm nozzle, from the research on wave overhangs (Fill.cpp
        // `group_fills`).
        let wave = if self.thick_waves {
            let thread =
                bottom.bridging_sized(self.bridge_flow, true, width(Feature::BottomSurface)?)?;
            let width = 1.09 * thread.width;
            let thread = Flow {
                width,
                height: width,
                spacing: width + (thread.spacing - thread.width),
                ..thread
            };
            (thread, 0.8 * width)
        } else {
            (bridge, bridge.spacing)
        };
        let internal_bridge = solid.bridging_sized(
            self.bridge_flow,
            self.thick_internal_bridges,
            width(Feature::SolidInfill)?,
        )?;
        let non_crossing = self.non_crossing && crate::turning::turns_back(self.pattern);
        let loops = NarrowFill {
            nozzle: self.smallest_nozzle,
            seam_gap: self.seam_gap,
        };
        Ok(FillParams {
            closed: None,
            side_by_side: self.side_by_side,
            octree_crossing: self.octree_crossing,
            // For a gyroid alone, so that two regions of another pattern
            // that differ in it are still filled as one.
            // Nor for one that is graded.
            gyroid_optimized: self.gyroid_optimized
                && self.pattern == Pattern::Gyroid
                && self.graded.is_none(),
            graded: None,
            octree: None,
            lightning: None,
            solid,
            bottom,
            bridge,
            bridge_spacing: bridge.spacing / self.bridge_density,
            internal_bridge,
            internal_bridge_spacing: internal_bridge.spacing / self.internal_bridge_density,
            top: flow(Feature::TopSurface)?,
            sparse,
            sparse_spacing: sparse.spacing,
            density: self.sparse_infill_density_percent / 100.0,
            pattern: self.pattern,
            sparse_angle: self.infill_direction.to_radians(),
            solid_angle: self.solid_infill_direction.to_radians(),
            top_angle: self.top_layer_direction.map(f64::to_radians),
            bottom_angle: self.bottom_layer_direction.map(f64::to_radians),
            top_density: self.top_surface_density,
            bottom_density: self.bottom_surface_density,
            under_top: self.under_top,
            non_crossing: non_crossing
                || self.non_crossing
                    && matches!(self.pattern, Pattern::AdaptiveCubic | Pattern::SupportCubic),
            reinforced: self.reinforcement.map(|how| how.density).filter(|density| {
                self.can_reinforce && self.sparse_infill_density_percent / 100.0 < *density
            }),
            // Only where it rounds anything, so that two regions that
            // differ in it alone are still filled as one (Fill.cpp).
            smooth: (crate::smooth::sanitize(self.smooth_factor) > 0.0
                && (non_crossing
                    || matches!(
                        self.pattern,
                        Pattern::Hilbert
                            | Pattern::Octagram
                            | Pattern::Honeycomb
                            | Pattern::Honeycomb3D
                            | Pattern::CrossHatch
                            | Pattern::Concentric
                            | Pattern::Lightning
                    )))
            .then_some((
                self.smooth_factor,
                crate::smooth::tolerance(self.resolution),
            )),
            sparse_alternate: !self.steady_direction,
            solid_alternate: !self.steady_direction,
            // Both are shares of the line spacing when given as percentages
            // (Fill.cpp), and an anchor is never longer than a join may be.
            resolution: self.resolution,
            sparse_link_max: self.infill_anchor_max.resolve(sparse.spacing).max(0.0),
            sparse_anchor: self
                .infill_anchor
                .resolve(sparse.spacing)
                .min(self.infill_anchor_max.resolve(sparse.spacing))
                .max(0.0),
            origin: edge_geom::Point2::from_mm(0.0, 0.0),
            z: 0.0,
            lattice_leans: (
                self.lateral_lattice_angles.0.to_radians(),
                self.lateral_lattice_angles.1.to_radians(),
            ),
            align_to_model: self.align_to_model,
            by_body: self.by_body(),
            centre: self.centre,
            closed_tops: self.closed_tops,
            mirrored: self.mirrored,
            locked: self.locked,
            cross_step: self.infill_shift_step,
            overhang_lean: self.infill_overhang_angle.to_radians(),
            top_joined: self.top_joined,
            curves: self.curves,
            flow_calib_order: self.flow_calib_order,
            across: self.across,
            steady: self.steady,
            bottom_joined: self.bottom_joined,
            solid_joined: self.solid_joined,
            top_ordered: self.top_ordered,
            bottom_ordered: self.bottom_ordered,
            solid_ordered: self.solid_ordered,
            gap_fill: self.gap_fill_target,
            gap_shortest: self.filter_out_gap_fill,
            elephant_foot_density: self.elephant_foot_density,
            elephant_foot_layers: self.elephant_foot_layers,
            narrow: self.detect_narrow_solid.then_some(loops),
            loops: Loops {
                top: self.top_loops,
                bottom: self.bottom_loops,
                solid: self.solid_loops,
                with: loops,
            },
            air: AirBridges {
                held: self.bridge_patterns[0],
                cantilever: self.bridge_patterns[1],
                order: self.bridge_order,
                wave: wave.0,
                wave_spacing: wave.1,
                walls: self.wall_loops as f64 * self.line(Feature::InnerWall, layer_height)?.width,
                below: None,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use edge_extrusion::FeatureTexts;

    #[test]
    fn templates_turn_sparse_and_solid_fill_each_their_own_way() {
        let read = |json: &str| {
            let read = InfillSettings::from_settings(&Settings::from_json(json).unwrap()).unwrap();
            assert!(read.unsupported.is_empty(), "{:?}", read.unsupported);
            let layers = [(0.0, 0.2), (0.2, 0.4), (0.4, 0.6)];
            let mut params = read.params(0.2, false).unwrap();
            read.turns(&layers, 0.2, 0.6).turn(&mut params, 1);
            let of = |angle: f64, alternate| (angle.to_degrees().round(), alternate);
            [
                of(params.sparse_angle, params.sparse_alternate),
                of(params.solid_angle, params.solid_alternate),
            ]
        };
        assert_eq!(read("{}"), [(45.0, true), (45.0, true)]);
        assert_eq!(
            read(r#"{"sparse_infill_rotate_template": "0,30"}"#),
            [(30.0, false), (45.0, true)]
        );
        assert_eq!(
            read(r#"{"solid_infill_rotate_template": "0,30"}"#),
            [(45.0, true), (30.0, false)]
        );
        // The region's own shell layers: past the one, 10° on.
        assert_eq!(
            read(
                r#"{"sparse_infill_rotate_template": "B!,+10", "bottom_shell_layers": "1",
                    "solid_infill_rotate_template": "B!,+10"}"#
            )[0],
            (10.0, false)
        );
    }

    #[test]
    fn a_bridge_over_turned_fill_lies_across_it() {
        let read = |pattern: &str| {
            let json = format!(r#"{{"sparse_infill_pattern": "{pattern}"}}"#);
            InfillSettings::from_settings(&Settings::from_json(&json).unwrap()).unwrap()
        };
        let fixed = |angle: f64| BridgeDirection::Fixed(angle.to_radians());
        assert_eq!(read("crosshatch").bridged_across(30.0), fixed(75.0));
        assert_eq!(
            read("hilbertcurve").bridged_across(30.0),
            BridgeDirection::AcrossPattern(30f64.to_radians())
        );
        assert_eq!(
            read("grid").bridged_across(30.0),
            BridgeDirection::FromLines
        );
    }

    #[test]
    fn every_way_of_ensuring_the_vertical_shell_is_read() {
        let read = |value: &str| {
            let json = format!(r#"{{"ensure_vertical_shell_thickness": "{value}"}}"#);
            InfillSettings::from_settings(&Settings::from_json(&json).unwrap()).unwrap()
        };
        let all = |ensure| matches!(ensure, Ensure::All(spacing) if spacing > 0);
        // Bambu Studio's words, and the old switch, are the same.
        for value in ["ensure_all", "enabled", "1"] {
            let found = read(value);
            assert!(all(found.shells(0.2).unwrap().ensure), "{value}");
            assert!(found.unsupported.is_empty(), "{value}");
        }
        for (value, ensure) in [
            ("ensure_moderate", Ensure::Moderate),
            ("partial", Ensure::Moderate),
            ("0", Ensure::Moderate),
            ("ensure_critical_only", Ensure::CriticalOnly),
            ("none", Ensure::None),
            ("disabled", Ensure::None),
        ] {
            let found = read(value);
            assert_eq!(found.shells(0.2).unwrap().ensure, ensure, "{value}");
            assert!(found.unsupported.is_empty(), "{value}");
        }
        let unknown = read("ensure_some");
        assert!(all(unknown.shells(0.2).unwrap().ensure));
        assert!(unknown.unsupported[0].starts_with("ensure_vertical_shell_thickness"));
        // Absent, it is the reference's default.
        let absent = InfillSettings::from_settings(&Settings::default()).unwrap();
        assert!(all(absent.shells(0.2).unwrap().ensure));
    }

    #[test]
    fn narrow_solid_areas_are_told_apart_unless_that_is_turned_off() {
        let read = |json: &str| InfillSettings::from_settings(&Settings::from_json(json).unwrap());
        // On unless turned off, as in the reference, and nothing is
        // said of it either way.
        let unset = read("{}").unwrap();
        assert!(unset.detect_narrow_solid && unset.unsupported.is_empty());
        let on = read(r#"{"detect_narrow_internal_solid_infill": "1"}"#).unwrap();
        assert!(on.detect_narrow_solid && on.unsupported.is_empty());
        let off = read(r#"{"detect_narrow_internal_solid_infill": "0"}"#).unwrap();
        assert!(!off.detect_narrow_solid && off.unsupported.is_empty());
        assert_eq!(off.params(0.2, false).unwrap().narrow, None);
        // The loops stop the seam gap short, a share of the nozzle the
        // fill is laid with, and are no thinner than the smallest
        // nozzle on the printer allows.
        let set = read(r#"{"seam_gap": "15%", "nozzle_diameter": ["0.6", "0.4", "0.8"]}"#).unwrap();
        let narrow = set.params(0.2, false).unwrap().narrow.unwrap();
        let gap = |fill: &NarrowFill, nozzle| fill.gap(&Flow::new(0.5, 0.2, nozzle).unwrap());
        assert_eq!(
            (gap(&narrow, 0.6), gap(&narrow, 0.8)),
            (90_000.0, 120_000.0)
        );
        assert_eq!(narrow.nozzle, 0.4);
        let stock = unset.params(0.2, false).unwrap().narrow.unwrap();
        assert_eq!(gap(&stock, 0.4), 40_000.0);
        assert_eq!(stock.nozzle, 0.4);
    }

    /// The 0.4 mm nozzle's walls round the 0.8's sparse fill and bottoms:
    /// each line by the nozzle that lays it, and what goes by the walls
    /// (how far surfaces reach) by theirs.
    #[test]
    fn features_from_nozzles_of_two_sizes_are_laid_each_at_its_own_width() {
        let text = |nozzle: &str, first: &str, solid: &str, bridge: &str| FeatureTexts {
            nozzle: nozzle.into(),
            initial_layer_line_width: first.into(),
            line_width: "0".into(),
            bridge_line_width: bridge.into(),
            solid_infill_line_width: solid.into(),
        };
        let fine = || text("0.4", "0.5", "0.42", "0");
        let wide = || text("0.8", "0.82", "0.82", "0.6");
        let mut settings = Settings::from_json(
            r#"{"nozzle_diameter": ["0.4"], "outer_wall_line_width": "0.42",
                "inner_wall_line_width": "0.45", "sparse_infill_line_width": "0",
                "internal_solid_infill_line_width": "0.42", "top_surface_line_width": "0",
                "infill_combination": "1", "bridge_flow": "1"}"#,
        )
        .unwrap();
        let all = [fine(), fine(), wide(), fine(), wide(), wide()];
        edge_extrusion::set_feature_lines(&mut settings, &all);
        let own = InfillSettings::from_settings(&settings).unwrap();
        let line = |flow: Flow| (flow.width, flow.nozzle_diameter);
        let params = own.params(0.2, false).unwrap();
        assert_eq!(line(params.sparse), (0.9, 0.8));
        assert_eq!(line(params.solid), (0.42, 0.4));
        assert_eq!(line(params.bottom), (0.82, 0.8));
        assert_eq!(line(params.top), (0.8, 0.8));
        assert_eq!(line(params.internal_bridge), (0.4, 0.4));
        assert_eq!(params.bridge.nozzle_diameter, 0.8);
        assert!((params.bridge.width - 0.6).abs() < 1e-9);
        let first = own.params(0.2, true).unwrap();
        assert_eq!(line(first.sparse), (0.82, 0.8));
        assert_eq!(line(first.solid), (0.5, 0.4));
        // No higher than the finest of the three can lay.
        assert_eq!(own.combination, Some(0.4));
        // A locked zigzag's bands by the sparse fill's nozzle too.
        let mut banded = settings.clone();
        for (key, value) in [
            ("sparse_infill_pattern", "lockedzag"),
            ("skin_infill_line_width", "100%"),
            ("skeleton_infill_line_width", "0"),
        ] {
            banded.insert(key, edge_config::Value::One(value.into()));
        }
        let locked = InfillSettings::from_settings(&banded).unwrap().locked;
        let locked = locked.unwrap();
        assert_eq!((locked.skin.width, locked.skeleton.width), (0.8, 0.9));
        let mut plain = settings.clone();
        for key in edge_extrusion::FEATURE_LINE_KEYS {
            plain.remove(key);
        }
        let plain = InfillSettings::from_settings(&plain).unwrap();
        assert_eq!(own.shells(0.2).unwrap(), plain.shells(0.2).unwrap());
        assert_eq!(
            own.anchoring(0.2, false).unwrap(),
            plain.anchoring(0.2, false).unwrap()
        );
    }

    #[test]
    fn the_density_of_solid_fill_over_the_first_layer_is_read() {
        let read = |json: &str| InfillSettings::from_settings(&Settings::from_json(json).unwrap());
        // Full, and for one layer, unless set.
        let unset = read("{}").unwrap();
        assert_eq!(
            (unset.elephant_foot_density, unset.elephant_foot_layers),
            (1.0, 1)
        );
        assert_eq!(unset.params(0.2, false).unwrap().solid_density(1), 1.0);
        let set = read(
            r#"{"elefant_foot_layers_density": "70%", "elefant_foot_compensation_layers": "3"}"#,
        )
        .unwrap();
        assert_eq!(
            (set.elephant_foot_density, set.elephant_foot_layers),
            (0.7, 3)
        );
        assert!(set.unsupported.is_empty());
        let params = set.params(0.2, false).unwrap();
        assert!((params.solid_density(1) - 0.7).abs() < 1e-12);
        assert!((params.solid_density(3) - 0.9).abs() < 1e-12);
        assert_eq!(params.solid_density(4), 1.0);
        // Less than one layer is taken for one, as in the reference.
        let none = read(
            r#"{"elefant_foot_layers_density": "50%", "elefant_foot_compensation_layers": "0"}"#,
        )
        .unwrap();
        assert_eq!(
            (none.elephant_foot_density, none.elephant_foot_layers),
            (0.5, 1)
        );
        // Under half and over everything are refused, as the reference
        // refuses them.
        assert!(read(r#"{"elefant_foot_layers_density": "30%"}"#).is_err());
        assert!(read(r#"{"elefant_foot_layers_density": "49.9%"}"#).is_err());
        assert!(read(r#"{"elefant_foot_layers_density": "120%"}"#).is_err());
        assert!(read(r#"{"elefant_foot_layers_density": "100%"}"#).is_ok());
    }

    #[test]
    fn the_fills_own_gap_fill_is_read() {
        let read = |json: &str| InfillSettings::from_settings(&Settings::from_json(json).unwrap());
        // Nowhere unless asked for, as in the reference.
        let unset = read("{}").unwrap();
        assert_eq!(unset.gap_fill_target, crate::GapFillTarget::Nowhere);
        let set =
            read(r#"{"gap_fill_target": "topbottom", "filter_out_gap_fill": "0.4"}"#).unwrap();
        let params = set.params(0.2, false).unwrap();
        assert_eq!(
            (params.gap_fill, params.gap_shortest),
            (crate::GapFillTarget::TopBottom, 0.4)
        );
        assert_eq!(
            read(r#"{"gap_fill_target": "everywhere"}"#)
                .unwrap()
                .gap_fill_target,
            crate::GapFillTarget::Everywhere
        );
        assert!(read(r#"{"gap_fill_target": "sometimes"}"#).is_err());
    }

    #[test]
    fn absent_settings_keep_reference_defaults() {
        let settings = InfillSettings::from_settings(&Settings::default()).unwrap();
        assert_eq!(settings, InfillSettings::default());
        let params = settings.params(0.2, false).unwrap();
        assert_eq!(
            (params.solid.width, params.top.width, params.density),
            (0.45, 0.4, 0.2)
        );
        let shells = settings.shells(0.2).unwrap();
        assert_eq!(
            (shells.top_layers, shells.bottom_layers, shells.opening),
            (4, 3, 45_000)
        );
        // The reference's 0.6 mm under a top, and no least over a bottom.
        assert_eq!((shells.top_thickness, shells.bottom_thickness), (0.6, 0.0));
    }

    #[test]
    fn reads_how_thick_the_shells_are_to_be() {
        let read = |json: &str| InfillSettings::from_settings(&Settings::from_json(json).unwrap());
        let settings = read(
            r#"{"top_shell_layers": "6", "top_shell_thickness": "1.0",
                "bottom_shell_layers": "4", "bottom_shell_thickness": "0.8"}"#,
        )
        .unwrap();
        assert_eq!(
            (
                settings.top_shell_thickness,
                settings.bottom_shell_thickness
            ),
            (1.0, 0.8)
        );
        let shells = settings.shells(0.16).unwrap();
        assert_eq!((shells.top_layers, shells.bottom_layers), (6, 4));
        assert_eq!((shells.top_thickness, shells.bottom_thickness), (1.0, 0.8));
        assert!(settings.unsupported.is_empty());
        // Zero leaves it to the count; less than nothing is no thickness.
        let unset = read(r#"{"top_shell_thickness": "0", "bottom_shell_thickness": "0"}"#).unwrap();
        assert_eq!(
            (unset.top_shell_thickness, unset.bottom_shell_thickness),
            (0.0, 0.0)
        );
        assert!(read(r#"{"top_shell_thickness": "-1"}"#).is_err());
        assert!(read(r#"{"bottom_shell_thickness": "-0.2"}"#).is_err());
        assert!(read(r#"{"top_shell_thickness": "thick"}"#).is_err());
    }

    #[test]
    fn surface_patterns_say_whether_lines_are_joined() {
        let read = |json: &str| InfillSettings::from_settings(&Settings::from_json(json).unwrap());
        // Absent, the reference's defaults: separate on top, joined below.
        let unset = read("{}").unwrap();
        assert_eq!(
            (unset.top_joined, unset.bottom_joined, unset.solid_joined),
            (false, true, true)
        );
        let set = read(
            r#"{"top_surface_pattern": "monotonic", "bottom_surface_pattern": "monotonicline",
                "internal_solid_infill_pattern": "rectilinear"}"#,
        )
        .unwrap();
        assert_eq!(
            (set.top_joined, set.bottom_joined, set.solid_joined),
            (true, false, true)
        );
        // Both monotonic patterns are swept in order; rectilinear is not.
        assert_eq!(
            (unset.top_ordered, unset.bottom_ordered, unset.solid_ordered),
            (true, true, true)
        );
        assert_eq!(
            (set.top_ordered, set.bottom_ordered, set.solid_ordered),
            (true, true, false)
        );
        assert!(set.unsupported.is_empty());
        // A pattern not laid here is said, and laid as joined lines.
        let other = read(r#"{"top_surface_pattern": "gyroid"}"#).unwrap();
        assert!(other.top_joined && !other.top_ordered);
        assert!(other.unsupported[0].starts_with("top_surface_pattern \"gyroid\""));
        // Loops, on all four kinds of solid surface and as sparse fill,
        // the top's and the bottom's in the order set. One pattern over
        // the whole surface changes nothing for them.
        let loops = read(
            r#"{"top_surface_pattern": "concentric", "top_surface_fill_order": "inward",
                "bottom_surface_pattern": "concentric", "bottom_surface_global_fill": "1",
                "internal_solid_infill_pattern": "concentric", "top_surface_density": "80%",
                "undertop_surface_pattern": "concentric", "sparse_infill_pattern": "concentric"}"#,
        )
        .unwrap();
        assert!(loops.unsupported.is_empty(), "{:?}", loops.unsupported);
        assert_eq!(loops.pattern, Pattern::Concentric);
        assert_eq!(
            loops.under_top.map(|lines| lines.loops),
            Some(Some(Follow::Edges))
        );
        let laid = loops.params(0.2, false).unwrap().loops;
        assert_eq!(
            (laid.top, laid.bottom, laid.solid),
            (
                Some((Follow::Edges, LoopOrder::Inward)),
                Some((Follow::Edges, LoopOrder::Default)),
                Some(Follow::Edges)
            )
        );
        // Loops along the contour alone, from the outside in where one
        // pattern is to go over the whole surface and no order is set.
        let contour = |more: &str| {
            let set = format!(
                r#"{{"top_surface_pattern": "contourconcentric", "bottom_surface_pattern":
                    "contourconcentric", "bottom_surface_fill_order": "outward",
                    "internal_solid_infill_pattern": "contourconcentric"{more}}}"#
            );
            let laid = read(&set).unwrap();
            assert!(laid.unsupported.is_empty(), "{:?}", laid.unsupported);
            let loops = laid.params(0.2, false).unwrap().loops;
            assert_eq!(loops.bottom, Some((Follow::Contour, LoopOrder::Outward)));
            assert_eq!(loops.solid, Some(Follow::Contour));
            loops.top
        };
        assert_eq!(contour(""), Some((Follow::Contour, LoopOrder::Default)));
        assert_eq!(
            contour(r#", "top_surface_global_fill": "1", "bottom_surface_global_fill": "1""#),
            Some((Follow::Contour, LoopOrder::Inward))
        );
        // A bridge's loops are never in the order of least travel, and its
        // straight lines may be swept whatever the top's are.
        let bridge = |json: &str| {
            let laid = read(json).unwrap().params(0.2, false).unwrap();
            let order = match laid.air.held {
                AirPattern::Loops(follow) => Some((follow, laid.air.order)),
                _ => None,
            };
            (order, laid.across[2])
        };
        let (inward, outward) = (LoopOrder::Inward, LoopOrder::Outward);
        let global = r#"{"bridge_global_fill": "1", "bridge_pattern": "contourconcentric"}"#;
        let spiral = r#"{"bridge_pattern": "spiralinset", "bridge_fill_order": "outward"}"#;
        assert_eq!(bridge("{}"), (None, false));
        assert_eq!(bridge(r#"{"bridge_global_fill": "1"}"#), (None, true));
        assert_eq!(bridge(global), (Some((Follow::Contour, inward)), false));
        assert_eq!(bridge(spiral), (Some((Follow::Spiral, outward)), false));
        for refused in [
            r#"{"bridge_pattern": "gyroid"}"#,
            r#"{"bridge_pattern": "same"}"#,
            r#"{"cantilever_bridge_pattern": "gyroid"}"#,
            r#"{"bridge_pattern": "auto", "cantilever_bridge_pattern": "gyroid"}"#,
        ] {
            assert!(read(refused).is_err(), "{refused}");
        }
        // One that is held on one side alone: as the others, or in waves,
        // unless supports hold it up.
        let sides = |json: &str| {
            let air = read(json).unwrap().params(0.2, false).unwrap().air;
            (air.held, air.cantilever)
        };
        let waves = AirPattern::Waves { zig_zag: false };
        let zig_zag = AirPattern::Waves { zig_zag: true };
        for (json, held, cantilever) in [
            ("{}", AirPattern::Lines, AirPattern::Lines),
            (r#"{"bridge_pattern": "auto"}"#, AirPattern::Lines, waves),
            (
                r#"{"bridge_pattern": "auto", "cantilever_bridge_pattern": "same", "enable_support": "1"}"#,
                AirPattern::Lines,
                AirPattern::Lines,
            ),
            (r#"{"bridge_pattern": "wave"}"#, waves, waves),
            (
                r#"{"bridge_pattern": "onewayrectilinear", "cantilever_bridge_pattern": "wavezigzag"}"#,
                AirPattern::OneWay,
                zig_zag,
            ),
            (
                r#"{"cantilever_bridge_pattern": "auto"}"#,
                AirPattern::Lines,
                waves,
            ),
        ] {
            assert_eq!(sides(json), (held, cantilever), "{json}");
        }
        // Lines of waves are round, whatever the bridges' are, and closer
        // than they are wide.
        let thread = |json: &str| {
            let air = read(json).unwrap().params(0.2, false).unwrap().air;
            (air.wave.width, air.wave.height, air.wave_spacing)
        };
        let (width, height, apart) = thread(r#"{"bridge_pattern": "wave"}"#);
        assert!((width - 0.436).abs() < 1e-6 && width == height, "{width}");
        assert!((apart - 0.8 * width).abs() < 1e-9);
        let (thin, low, _) = thread(r#"{"bridge_pattern": "wave", "thick_wave_bridges": "0"}"#);
        assert!(low < thin, "{thin} {low}");
        // Straight lines over the holes, but for `monotonic` ones, which
        // the bottom's are where nothing is set.
        for (pattern, over, steady) in [
            ("monotonicline", true, false),
            ("rectilinear", true, false),
            ("alignedrectilinear", true, true),
            ("monotonic", false, false),
            ("concentric", false, false),
        ] {
            let set = format!(
                r#"{{"top_surface_pattern": "{pattern}", "top_surface_global_fill": "1",
                    "bottom_surface_global_fill": "1"}}"#
            );
            let laid = read(&set).unwrap().params(0.2, false).unwrap();
            assert_eq!(laid.across, [over, false, false], "{pattern}");
            assert_eq!(laid.steady, [steady, false, false], "{pattern}");
        }
        // Archimedean chords on a top are laid as such, in whatever order,
        // each surface's about its own middle.
        let chords = read(r#"{"top_surface_pattern": "archimedeanchords"}"#).unwrap();
        let chord = |order| Some((Curve::Archimedean, order));
        assert_eq!(chords.curves[0], chord(LoopOrder::Default));
        assert!(chords.unsupported.is_empty());
        // Nor are the bridges swept in order then, as under any top that is
        // not `monotonic` or `monotonicline`.
        assert!(!chords.top_ordered);
        let outward = read(
            r#"{"top_surface_pattern": "archimedeanchords", "top_surface_fill_order": "outward",
                "calib_flowrate_topinfill_special_order": "1"}"#,
        )
        .unwrap();
        assert!(outward.unsupported.is_empty());
        assert_eq!(outward.curves[0], chord(LoopOrder::Outward));
        let whole =
            read(r#"{"top_surface_pattern": "archimedeanchords", "top_surface_global_fill": "1"}"#)
                .unwrap();
        assert_eq!(whole.curves[0], chord(LoopOrder::Outward));
        // On every kind of solid surface; one pattern over the whole
        // surface is one from the middle out, and a Hilbert curve has no
        // order.
        let other = read(
            r#"{"bottom_surface_pattern": "octagramspiral", "bottom_surface_global_fill": "1",
                "top_surface_pattern": "hilbertcurve", "top_surface_fill_order": "inward",
                "internal_solid_infill_pattern": "archimedeanchords",
                "undertop_surface_pattern": "hilbertcurve", "top_surface_density": "80%"}"#,
        )
        .unwrap();
        assert!(other.unsupported.is_empty(), "{:?}", other.unsupported);
        assert_eq!(other.across, [false; 3]);
        assert_eq!(
            other.params(0.2, false).unwrap().curves,
            [
                Some((Curve::Hilbert, LoopOrder::Default)),
                Some((Curve::Octagram, LoopOrder::Outward)),
                chord(LoopOrder::Default)
            ]
        );
        assert_eq!(
            other.under_top.map(|lines| lines.curve),
            Some(Some(Curve::Hilbert))
        );
        // About another middle than each surface's own, where asked.
        for (asked, centre) in [
            ("each_surface", crate::SurfaceCentre::Surface),
            ("each_model", crate::SurfaceCentre::Model),
            ("each_assembly", crate::SurfaceCentre::Assembly),
        ] {
            let set = read(&format!(
                r#"{{"top_surface_pattern": "octagramspiral", "center_of_surface_pattern": "{asked}"}}"#
            ))
            .unwrap();
            assert!(set.unsupported.is_empty(), "{:?}", set.unsupported);
            assert_eq!(set.params(0.2, false).unwrap().centre, centre);
            assert_eq!(set.goes_by_body(), asked == "each_model");
        }
        // Patterns that go by the surface have no bodies to go by.
        let separated = |pattern: &str| {
            let set =
                format!(r#"{{"sparse_infill_pattern": "{pattern}", "separated_infills": "1"}}"#);
            read(&set).unwrap().params(0.2, false).unwrap().by_body
        };
        assert_eq!(separated("gyroid"), (true, true));
        assert_eq!(separated("concentric"), (false, true));
        // The calibration's order gives way to an order set by hand, as
        // in the reference.
        assert!(!outward.flow_calib_order);
        let calibration = read(
            r#"{"top_surface_pattern": "archimedeanchords", "calib_flowrate_topinfill_special_order": "1"}"#,
        )
        .unwrap();
        assert!(calibration.flow_calib_order);
    }

    #[test]
    fn surface_directions_and_the_bottom_fill_order_are_read() {
        let read = |json: &str| InfillSettings::from_settings(&Settings::from_json(json).unwrap());
        // From 0 up they are set; below, the solid fill's is kept.
        let set = read(r#"{"top_layer_direction": "0", "bottom_layer_direction": "30"}"#).unwrap();
        assert_eq!(
            (set.top_layer_direction, set.bottom_layer_direction),
            (Some(0.0), Some(30.0))
        );
        let params = set.params(0.2, false).unwrap();
        assert_eq!(params.bottom_angle, Some(30f64.to_radians()));
        let unset =
            read(r#"{"top_layer_direction": "-1", "bottom_layer_direction": "-1"}"#).unwrap();
        assert_eq!(unset.params(0.2, false).unwrap().top_angle, None);
        assert!(set.unsupported.is_empty() && unset.unsupported.is_empty());
        // The bottom's order changes nothing with lines, as in the
        // reference; with a spiral it is followed.
        let lines = read(r#"{"bottom_surface_fill_order": "inward"}"#).unwrap();
        assert!(lines.unsupported.is_empty());
        let wound = read(
            r#"{"bottom_surface_pattern": "spiralinset", "bottom_surface_fill_order": "inward"}"#,
        )
        .unwrap();
        assert!(wound.unsupported.is_empty());
        assert_eq!(
            wound.bottom_loops,
            Some((Follow::Spiral, LoopOrder::Inward))
        );
    }

    #[test]
    fn top_and_bottom_surface_densities_are_read_within_bounds() {
        let read = |json: &str| InfillSettings::from_settings(&Settings::from_json(json).unwrap());
        let set =
            read(r#"{"top_surface_density": "0%", "bottom_surface_density": "40%"}"#).unwrap();
        let params = set.params(0.2, false).unwrap();
        assert_eq!((params.top_density, params.bottom_density), (0.0, 0.4));
        assert!(set.unsupported.is_empty());
        let unset = read("{}").unwrap().params(0.2, false).unwrap();
        assert_eq!((unset.top_density, unset.bottom_density), (1.0, 1.0));
        // The reference will not slice below 10% for a bottom.
        assert!(read(r#"{"bottom_surface_density": "5%"}"#).is_err());
        assert!(read(r#"{"top_surface_density": "120%"}"#).is_err());
        // So is a spiral top's, joined or not.
        let spiral =
            read(r#"{"top_surface_pattern": "archimedeanchords", "top_surface_density": "50%"}"#)
                .unwrap();
        assert!(spiral.unsupported.is_empty());
    }

    #[test]
    fn the_pattern_under_a_top_counts_only_with_a_thinned_top_and_three_shells() {
        let read = |json: &str| InfillSettings::from_settings(&Settings::from_json(json).unwrap());
        let set = |json: &str| read(json).unwrap().params(0.2, false).unwrap().under_top;
        assert_eq!(
            set(r#"{"undertop_surface_pattern": "monotonicline", "top_surface_density": "80%"}"#),
            Some(crate::SolidLines {
                ordered: true,
                ..crate::SolidLines::default()
            })
        );
        // Full top, two shell layers, or the default: nothing.
        assert_eq!(
            set(r#"{"undertop_surface_pattern": "monotonicline"}"#),
            None
        );
        assert_eq!(
            set(
                r#"{"undertop_surface_pattern": "monotonic", "top_surface_density": "80%",
                    "top_shell_layers": "2"}"#
            ),
            None
        );
        assert_eq!(set(r#"{"top_surface_density": "80%"}"#), None);
        // A pattern not laid here is said, and laid as joined lines.
        let other = read(r#"{"undertop_surface_pattern": "gyroid", "top_surface_density": "80%"}"#)
            .unwrap();
        assert_eq!(
            other.under_top,
            Some(crate::SolidLines {
                joined: true,
                ..crate::SolidLines::default()
            })
        );
        assert!(other.unsupported[0].starts_with("undertop_surface_pattern \"gyroid\""));
    }

    #[test]
    fn extra_solid_layers_are_matched_as_the_reference_matches_them() {
        // Layer indices from 0; the pattern counts from 1.
        let layers = |pattern: &str| -> Vec<usize> {
            (0..30)
                .filter(|index| extra_solid_layer(pattern, *index))
                .collect()
        };
        assert!(layers("").is_empty());
        // Every Nth layer, K from each.
        assert_eq!(layers("10"), [9, 19, 29]);
        assert_eq!(layers("10#3"), [9, 10, 11, 19, 20, 21, 29]);
        assert_eq!(layers(" \"10#\" "), [9, 19, 29]);
        // A list, with runs.
        assert_eq!(layers("1,7, 9"), [0, 6, 8]);
        assert_eq!(layers("5,9#2,18"), [4, 8, 9, 17]);
        // What does not read as a number: passed over in a list, nothing
        // alone; a number with more after it is read up to there.
        assert_eq!(layers("x,4,y#2"), [3]);
        assert!(layers("x").is_empty());
        assert!(layers("0").is_empty() && layers("-3#2").is_empty());
        assert_eq!(layers("12abc"), [11, 23]);
        assert!(layers("99999999999").is_empty());
        let read = InfillSettings::from_settings(
            &Settings::from_json(r#"{"extra_solid_infills": "5#2"}"#).unwrap(),
        )
        .unwrap();
        assert_eq!(read.extra_solid_infills, "5#2");
        assert!(read.unsupported.is_empty());
    }

    #[test]
    fn the_smoothing_factor_counts_for_the_patterns_it_rounds() {
        let read = |json: &str| {
            InfillSettings::from_settings(&Settings::from_json(json).unwrap())
                .unwrap()
                .params(0.2, false)
                .unwrap()
                .smooth
        };
        assert_eq!(
            read(
                r#"{"sparse_infill_pattern": "honeycomb", "sparse_infill_smooth_factor": "40%", "resolution": "0.012"}"#
            ),
            Some((0.4, 0.012))
        );
        // Corners are cut no finer than 5 microns (OrcaSlicer #17630).
        assert_eq!(
            read(
                r#"{"sparse_infill_pattern": "honeycomb", "sparse_infill_smooth_factor": "40%", "resolution": "0.001"}"#
            ),
            Some((0.4, 0.005))
        );
        assert_eq!(read(r#"{"sparse_infill_pattern": "honeycomb"}"#), None);
        // Grid is not rounded in the reference: nothing to tell apart.
        assert_eq!(
            read(r#"{"sparse_infill_pattern": "grid", "sparse_infill_smooth_factor": "40%"}"#),
            None
        );
    }

    #[test]
    fn combined_sparse_fill_is_read_with_its_height() {
        let read = |json: &str| {
            InfillSettings::from_settings(&Settings::from_json(json).unwrap()).unwrap()
        };
        // Up to the bore, or less where a smaller height is set.
        assert_eq!(
            read(r#"{"infill_combination": "1"}"#).combination,
            Some(0.4)
        );
        let set = read(
            r#"{"infill_combination": "1", "infill_combination_max_layer_height": "75%",
                "nozzle_diameter": ["0.6"]}"#,
        );
        assert!((set.combination.unwrap() - 0.45).abs() < 1e-9);
        assert_eq!(
            read(r#"{"infill_combination": "1", "infill_combination_max_layer_height": "0"}"#)
                .combination,
            Some(0.4)
        );
        assert_eq!(
            read(r#"{"infill_combination": "1", "infill_combination_max_layer_height": "1.2"}"#)
                .combination,
            Some(0.4)
        );
        // Off, or no sparse fill: nothing.
        assert_eq!(read("{}").combination, None);
        assert_eq!(
            read(r#"{"infill_combination": "1", "sparse_infill_density": "0%"}"#).combination,
            None
        );
        let solid = read(r#"{"infill_combination": "1", "sparse_infill_density": "100%"}"#);
        assert_eq!(
            (solid.combination, solid.combines_solid),
            (Some(0.4), Some(true))
        );
        assert!(solid.unsupported.is_empty());
        // A thick line keeps its width.
        let thick = read("{}").sparse_flow(0.4).unwrap();
        assert_eq!((thick.width, thick.height), (0.45, 0.4));
        // Kept half an inner wall and a solid line and a half off for a
        // grid, half of each for a gyroid.
        let grid = read(r#"{"sparse_infill_pattern": "grid"}"#);
        let (clearance, least) = grid.combination_clearance(0.2).unwrap();
        assert_eq!(clearance, 2 * 449_999);
        assert!(least > 0.0);
        let gyroid = read(r#"{"sparse_infill_pattern": "gyroid"}"#);
        assert_eq!(gyroid.combination_clearance(0.2).unwrap().0, 449_999);
        // By the solid fill's pattern where that is what is laid thick.
        for (pattern, off) in [("monotonic", 2 * 449_999), ("monotonicline", 449_999)] {
            let solid = read(&format!(
                r#"{{"sparse_infill_pattern": "gyroid", "infill_combination": "1",
                    "sparse_infill_density": "100%",
                    "internal_solid_infill_pattern": "{pattern}"}}"#
            ));
            assert_eq!(solid.combination_clearance(0.2).unwrap().0, off);
        }
    }

    #[test]
    fn reads_shells_density_pattern_and_widths() {
        let read = |json: &str| InfillSettings::from_settings(&Settings::from_json(json).unwrap());
        let settings = read(
            r#"{"top_shell_layers": "5", "bottom_shell_layers": "0", "sparse_infill_density": "15%",
                "sparse_infill_pattern": "line", "infill_direction": "30", "top_surface_line_width": "0.42",
                "sparse_infill_line_width": "0.5", "nozzle_diameter": ["0.6"], "minimum_sparse_infill_area": "10"}"#,
        )
        .unwrap();
        assert_eq!(
            (settings.top_shell_layers, settings.bottom_shell_layers),
            (5, 0)
        );
        assert_eq!(
            (settings.pattern, settings.unsupported_pattern.as_deref()),
            (Pattern::Line, None)
        );
        let params = settings.params(0.3, false).unwrap();
        assert_eq!(
            (params.top.width, params.sparse.width, params.density),
            (0.42, 0.5, 0.15)
        );
        assert!((params.solid.width - 0.675).abs() < 1e-12);
        assert!((params.sparse_angle - 30f64.to_radians()).abs() < 1e-12);

        // Every pattern laid here is known by the reference's name for it.
        for (name, pattern) in [
            ("grid", Pattern::Grid),
            ("rectilinear", Pattern::Lines),
            ("alignedrectilinear", Pattern::AlignedLines),
            ("triangles", Pattern::Triangles),
            ("tri-hexagon", Pattern::Stars),
            ("cubic", Pattern::Cubic),
            ("quartercubic", Pattern::QuarterCubic),
            ("crosshatch", Pattern::CrossHatch),
            ("gyroid", Pattern::Gyroid),
            ("honeycomb", Pattern::Honeycomb),
            ("3dhoneycomb", Pattern::Honeycomb3D),
            ("lateral-honeycomb", Pattern::LateralHoneycomb),
            ("lateral-lattice", Pattern::LateralLattice),
            ("zigzag", Pattern::ZigZag),
            ("crosszag", Pattern::CrossZag),
            ("hilbertcurve", Pattern::Hilbert),
            ("archimedeanchords", Pattern::Archimedean),
            ("octagramspiral", Pattern::Octagram),
            ("tpmsd", Pattern::TpmsD),
            ("tpmsfk", Pattern::TpmsFk),
            ("lightning", Pattern::Lightning),
            ("lockedzag", Pattern::LockedZag),
        ] {
            let found = read(&format!(r#"{{"sparse_infill_pattern": "{name}"}}"#)).unwrap();
            assert_eq!((found.pattern, found.unsupported_pattern), (pattern, None));
        }
        // One that is not is laid as a grid, and said.
        let other = read(r#"{"sparse_infill_pattern": "spiralinset"}"#).unwrap();
        assert_eq!(
            (other.pattern, other.unsupported_pattern.as_deref()),
            (Pattern::Grid, Some("spiralinset"))
        );
        // With none set it is the reference's default.
        assert_eq!(read("{}").unwrap().pattern, Pattern::CrossHatch);
        // How many lines lie side by side, within the reference's bounds.
        for (asked, lines) in [("{}", 1), (r#"{"fill_multiline": "3"}"#, 3)] {
            let read = read(asked).unwrap();
            assert_eq!(read.side_by_side, lines);
            assert_eq!(read.params(0.2, false).unwrap().side_by_side, lines);
        }
        assert!(read(r#"{"fill_multiline": "0"}"#).is_err());
        assert!(read(r#"{"fill_multiline": "6"}"#).is_err());
        // The stiffer gyroid is asked of a gyroid alone.
        for (pattern, stiffer) in [("gyroid", true), ("tpmsd", false)] {
            let asked =
                format!(r#"{{"sparse_infill_pattern": "{pattern}", "gyroid_optimized": "1"}}"#);
            let read = read(&asked).unwrap();
            assert_eq!(read.params(0.2, false).unwrap().gyroid_optimized, stiffer);
        }
        // What is asked of a pattern and not done is said.
        for (asked, key) in [
            (
                r#"{"sparse_infill_rotate_template": "+30S5"}"#,
                "sparse_infill_rotate_template",
            ),
            (
                r#"{"solid_infill_rotate_template": "D3"}"#,
                "solid_infill_rotate_template",
            ),
            (
                r#"{"sparse_infill_pattern": "zigzag", "fill_multiline": "2"}"#,
                "fill_multiline",
            ),
        ] {
            let notes = read(asked).unwrap().unsupported;
            assert!(notes.iter().any(|note| note.starts_with(key)), "{asked}");
        }
        // Each is followed by the patterns it touches, and no others.
        let followed = |pattern: &str| {
            let read = read(&format!(
                r#"{{"sparse_infill_pattern": "{pattern}", "infill_complete_top": "1", "symmetric_infill_y_axis": "1"}}"#
            ))
            .unwrap();
            assert!(read.unsupported.is_empty(), "{:?}", read.unsupported);
            let params = read.params(0.2, false).unwrap();
            (params.closed_tops, params.mirrored)
        };
        assert_eq!(followed("grid"), (false, false));
        assert_eq!(followed("3dhoneycomb"), (true, false));
        for pattern in ["zigzag", "crosszag", "lockedzag"] {
            assert_eq!(followed(pattern), (false, true), "{pattern}");
        }
        // What shapes the lateral patterns and the cross zag is read.
        let leaning = read(
            r#"{"sparse_infill_pattern": "lateral-lattice", "lateral_lattice_angle_1": "-30",
                "lateral_lattice_angle_2": "60", "infill_shift_step": "0.6", "infill_overhang_angle": "50"}"#,
        )
        .unwrap()
        .params(0.2, false)
        .unwrap();
        assert!((leaning.lattice_leans.0 + 30f64.to_radians()).abs() < 1e-12);
        assert!((leaning.lattice_leans.1 - 60f64.to_radians()).abs() < 1e-12);
        assert_eq!(leaning.cross_step, 0.6);
        assert!((leaning.overhang_lean - 50f64.to_radians()).abs() < 1e-12);
        let line = read(r#"{"sparse_infill_pattern": "line"}"#).unwrap();
        assert_eq!(line.pattern, Pattern::Line);
        assert!(
            !line
                .unsupported
                .iter()
                .any(|note| note.contains("\"line\""))
        );
        let skin =
            r#"{"sparse_infill_pattern": "lockedzag", "locked_skin_infill_pattern": "line"}"#;
        let skin = read(skin).unwrap();
        assert!(skin.unsupported.is_empty(), "{:?}", skin.unsupported);
        let bands = skin.locked.unwrap();
        assert_eq!(bands.skin.pattern, Some(Pattern::Line));
        assert_eq!(bands.skeleton.pattern, None);
        assert!(
            read(r#"{"sparse_infill_pattern": "crosshatch"}"#)
                .unwrap()
                .unsupported
                .is_empty()
        );
        assert!(read(r#"{"top_shell_layers": "-2"}"#).is_err());
        assert!(read(r#"{"sparse_infill_density": "lots"}"#).is_err());
    }

    #[test]
    fn a_top_surfaces_spiral_is_cut_by_the_resolution_set() {
        let corners = |resolution: &str| -> usize {
            let json = format!(
                r#"{{"resolution": "{resolution}", "top_surface_pattern": "archimedeanchords"}}"#
            );
            let settings = InfillSettings::from_settings(&Settings::from_json(&json).unwrap());
            let params = settings.unwrap().params(0.2, false).unwrap();
            let square = [(-20.0, -20.0), (20.0, -20.0), (20.0, 20.0), (-20.0, 20.0)];
            let area = edge_geom::ExPolygon {
                contour: edge_geom::Polygon {
                    points: square
                        .map(|(x, y)| edge_geom::Point2::from_mm(x, y))
                        .to_vec(),
                },
                holes: Vec::new(),
            };
            let top = crate::Surface {
                kind: crate::SurfaceKind::Top,
                area,
                angle: None,
            };
            let laid = crate::fill(&[top], 0, &params).unwrap();
            laid.iter().map(|path| path.points.len()).sum()
        };
        // A chord leaves its arc by the square of its length: four times
        // as far is half as many.
        let (fine, coarse) = (corners("0.01"), corners("0.04"));
        let share = fine as f64 / coarse as f64;
        assert!((1.8..2.2).contains(&share), "{fine} against {coarse}");
    }

    #[test]
    fn a_direction_set_for_bridges_is_read() {
        let read = |json: &str| InfillSettings::from_settings(&Settings::from_json(json).unwrap());
        let of = |json: &str| read(json).unwrap().anchoring(0.2, false).unwrap();
        assert_eq!(of(r#"{"bridge_angle": "0"}"#).bridge_angle, None);
        let set = read(r#"{"bridge_angle": "30", "internal_bridge_angle": "45"}"#).unwrap();
        assert!(set.unsupported.is_empty(), "{:?}", set.unsupported);
        assert_eq!(
            set.anchoring(0.2, false).unwrap().bridge_angle,
            Some((30f64.to_radians(), false))
        );
        let added = of(r#"{"bridge_angle": "30", "relative_bridge_angle": "1"}"#);
        assert_eq!(added.bridge_angle, Some((30f64.to_radians(), true)));
        let over = set.over_infill(0.2).unwrap();
        assert_eq!(over.set_angle, Some((45f64.to_radians(), false)));
        let turned = read(r#"{"internal_bridge_angle": "45", "relative_bridge_angle": "1"}"#)
            .unwrap()
            .over_infill(0.2)
            .unwrap();
        assert_eq!(turned.set_angle, Some((45f64.to_radians(), true)));
        assert_eq!(
            read("{}").unwrap().over_infill(0.2).unwrap().set_angle,
            None
        );
    }

    #[test]
    fn bridges_take_the_width_set_for_them() {
        let read = |json: &str| InfillSettings::from_settings(&Settings::from_json(json).unwrap());
        // Left at zero, as it is by default, nothing changes and nothing is said.
        let unset = read(r#"{"bridge_flow": "0.8", "thick_bridges": "0"}"#).unwrap();
        let zero =
            read(r#"{"bridge_flow": "0.8", "thick_bridges": "0", "bridge_line_width": "0"}"#)
                .unwrap();
        assert_eq!(unset.bridge_line_width, None);
        assert_eq!(zero.params(0.2, false), unset.params(0.2, false));
        assert!(zero.unsupported.is_empty());
        // Set, a flattened bridge is that wide before `bridge_flow` thins
        // it, and a round thread over infill that thick.
        let set = read(
            r#"{"bridge_flow": "0.8", "thick_bridges": "0", "bridge_line_width": "0.3",
                "bridge_density": "80%"}"#,
        )
        .unwrap();
        assert!(set.unsupported.is_empty());
        let params = set.params(0.2, false).unwrap();
        let flat = Flow::new(0.3, 0.2, 0.4).unwrap().bridging(0.8, false);
        assert_eq!(params.bridge, flat);
        assert!((params.bridge_spacing - flat.spacing / 0.8).abs() < 1e-12);
        let thread = 0.3 * 0.8f64.sqrt();
        assert!((params.internal_bridge.width - thread).abs() < 1e-12);
        assert!((params.internal_bridge.height - thread).abs() < 1e-12);
        assert!((params.internal_bridge_spacing - (thread + 0.05)).abs() < 1e-12);
        // Up to a quarter closer than side by side.
        let close = read(r#"{"bridge_density": "125%", "internal_bridge_density": "125%"}"#)
            .unwrap()
            .params(0.2, false)
            .unwrap();
        assert!((close.bridge.spacing / close.bridge_spacing - 1.25).abs() < 1e-12);
        let threads = close.internal_bridge.spacing / close.internal_bridge_spacing;
        assert!((threads - 1.25).abs() < 1e-12);
        // Nothing else is touched.
        let plain = unset.params(0.2, false).unwrap();
        assert_eq!(
            (params.solid, params.top, params.sparse),
            (plain.solid, plain.top, plain.sparse)
        );
        // A percentage is of the nozzle.
        let share = read(r#"{"bridge_line_width": "75%", "thick_bridges": "1"}"#).unwrap();
        assert!((share.params(0.2, false).unwrap().bridge.width - 0.3).abs() < 1e-12);
        // Wider than the nozzle is refused when read; no wider than the
        // layer is tall when layers are made, unless every bridge is a
        // round thread. The first layer, where nothing bridges, is not
        // judged and is left as it was.
        assert!(read(r#"{"bridge_line_width": "0.45"}"#).is_err());
        let thin = read(r#"{"bridge_line_width": "0.19", "thick_bridges": "0"}"#).unwrap();
        assert!(thin.params(0.2, false).is_err());
        assert_eq!(thin.params(0.25, true), unset_first(&thin));
        let threads = read(
            r#"{"bridge_line_width": "0.15", "thick_bridges": "1", "thick_internal_bridges": "1"}"#,
        )
        .unwrap();
        assert!((threads.params(0.2, false).unwrap().bridge.width - 0.15).abs() < 1e-12);
    }

    #[test]
    fn how_small_bridges_over_infill_are_sorted_out_is_read() {
        let read = |json: &str| InfillSettings::from_settings(&Settings::from_json(json).unwrap());
        // Filtered unless asked otherwise, as in the reference.
        assert_eq!(
            read("{}").unwrap().internal_bridge_filter,
            InternalBridgeFilter::Filter
        );
        for (value, filter) in [
            ("disabled", InternalBridgeFilter::Filter),
            ("limited", InternalBridgeFilter::Limited),
            ("nofilter", InternalBridgeFilter::NoFilter),
        ] {
            let found = read(&format!(r#"{{"dont_filter_internal_bridges": "{value}"}}"#)).unwrap();
            assert_eq!(found.internal_bridge_filter, filter);
            assert!(found.unsupported.is_empty());
            assert_eq!(found.over_infill(0.2).unwrap().filter, filter);
        }
        assert!(read(r#"{"dont_filter_internal_bridges": "1"}"#).is_err());
        // Solid lines 0.45 mm wide; a thick bridge's thread is the
        // nozzle's 0.4 mm across, whatever the layer height. (How deep it
        // sinks was counted in layers here once; it is now measured
        // against the layers' own heights.)
        let unset = read("{}").unwrap();
        let over = unset.over_infill(0.2).unwrap();
        assert_eq!(
            (over.spacing, over.thread_spacing),
            (
                unset.params(0.2, false).unwrap().solid.scaled_spacing(),
                450_000
            )
        );
        assert_eq!((over.thread_width, over.thread_height), (400_000, 0.4));
        assert_eq!(unset.over_infill(0.1).unwrap().thread_height, 0.4);
        // A thread thinned by `bridge_line_width` is thinner every way.
        let thin = read(r#"{"bridge_line_width": "0.3", "thick_bridges": "1"}"#).unwrap();
        let over = thin.over_infill(0.1).unwrap();
        assert_eq!(over.thread_spacing, 350_000);
        assert_eq!((over.thread_width, over.thread_height), (300_000, 0.3));
        // Which way it runs goes by the pattern beneath.
        let pattern = |name: &str| {
            read(&format!(
                r#"{{"sparse_infill_pattern": "{name}", "infill_direction": "30"}}"#
            ))
            .unwrap()
            .over_infill(0.2)
            .unwrap()
            .direction
        };
        assert_eq!(pattern("grid"), BridgeDirection::FromLines);
        assert_eq!(pattern("gyroid"), BridgeDirection::FromLines);
        assert_eq!(
            pattern("hilbertcurve"),
            BridgeDirection::AcrossPattern(30f64.to_radians())
        );
        assert_eq!(
            pattern("3dhoneycomb"),
            BridgeDirection::Fixed(75.0 * 2.0 * PI / 360.0)
        );
        assert_eq!(pattern("crosshatch"), pattern("3dhoneycomb"));
    }

    #[test]
    fn which_bridges_get_a_second_layer_is_read() {
        let read = |json: &str| InfillSettings::from_settings(&Settings::from_json(json).unwrap());
        // None unless asked for.
        let unset = read("{}").unwrap();
        assert_eq!(unset.extra_bridge_layer, ExtraBridgeLayer::None);
        assert_eq!(unset.shells(0.2).unwrap().second_bridge, None);
        for (value, which, external, internal) in [
            ("disabled", ExtraBridgeLayer::None, false, false),
            (
                "external_bridge_only",
                ExtraBridgeLayer::External,
                true,
                false,
            ),
            (
                "internal_bridge_only",
                ExtraBridgeLayer::Internal,
                false,
                true,
            ),
            ("apply_to_all", ExtraBridgeLayer::All, true, true),
        ] {
            let found = read(&format!(r#"{{"enable_extra_bridge_layer": "{value}"}}"#)).unwrap();
            assert_eq!(found.extra_bridge_layer, which);
            assert_eq!(
                (which.external(), which.internal()),
                (external, internal),
                "{value}"
            );
            assert_eq!(found.shells(0.2).unwrap().second_bridge.is_some(), external);
            assert!(found.unsupported.is_empty());
        }
        assert!(read(r#"{"enable_extra_bridge_layer": "1"}"#).is_err());
        assert!(read(r#"{"enable_extra_bridge_layer": "both"}"#).is_err());
        // A bridge worth a second layer is wider than its walls twice
        // over: the outer wall's width and each inner wall's.
        let walls = read(
            r#"{"enable_extra_bridge_layer": "apply_to_all", "wall_loops": "3",
                "outer_wall_line_width": "0.42", "inner_wall_line_width": "0.45"}"#,
        )
        .unwrap();
        assert_eq!(
            walls.shells(0.2).unwrap().second_bridge,
            Some(419_999 + 2 * 449_999)
        );
        let none = read(
            r#"{"enable_extra_bridge_layer": "apply_to_all", "wall_loops": "0",
                "outer_wall_line_width": "0.42"}"#,
        )
        .unwrap();
        assert_eq!(none.shells(0.2).unwrap().second_bridge, Some(419_999));
    }

    #[test]
    fn a_bridge_s_extra_reach_is_read() {
        let read = |json: &str| InfillSettings::from_settings(&Settings::from_json(json).unwrap());
        // None unless asked for, and then nothing changes.
        let unset = read("{}").unwrap();
        assert_eq!(unset.bridge_expansion_extra, 0.0);
        assert_eq!(unset.anchoring(0.2, false).unwrap().bridge_extra, 0);
        let zero = read(r#"{"bridge_expansion_extra": "0"}"#).unwrap();
        assert_eq!(zero.anchoring(0.2, false), unset.anchoring(0.2, false));
        // Set, it is added to a bridge's reach and to nothing else.
        let set = read(r#"{"bridge_expansion_extra": "2.5"}"#).unwrap();
        assert!(set.unsupported.is_empty());
        assert_eq!(
            set.anchoring(0.2, false).unwrap(),
            Anchoring {
                bridge_extra: 2_500_000,
                ..unset.anchoring(0.2, false).unwrap()
            }
        );
        // Outside what the reference allows, or not a number.
        assert!(read(r#"{"bridge_expansion_extra": "-1"}"#).is_err());
        assert!(read(r#"{"bridge_expansion_extra": "1000"}"#).is_err());
        assert!(read(r#"{"bridge_expansion_extra": "far"}"#).is_err());
        assert!(read(r#"{"bridge_expansion_extra": "999"}"#).is_ok());
    }

    /// The first layer's parameters with no bridge width set.
    fn unset_first(settings: &InfillSettings) -> Result<FillParams, FlowError> {
        InfillSettings {
            bridge_line_width: None,
            ..settings.clone()
        }
        .params(0.25, true)
    }

    /// PrintRegion.cpp `PrintRegion::flow`: the first layer's fill at a
    /// width of its own, unless each nozzle's process has one.
    /// PrintObject.cpp `prepare_under_top_infill`, PrintConfig.hpp
    /// `supports_under_top_infill`.
    #[test]
    fn denser_fill_below_tops_is_read_where_the_pattern_can_have_it() {
        let read = |more: &str| {
            let settings = format!(
                r#"{{"under_top_infill_layers": "3", "sparse_infill_density": "15%"{more}}}"#
            );
            InfillSettings::from_settings(&Settings::from_json(&settings).unwrap()).unwrap()
        };
        let density = |more: &str| read(more).params(0.2, false).unwrap().reinforced;
        assert_eq!(
            read("").reinforcement,
            Some(crate::Reinforcement {
                layers: 3,
                density: 0.4,
                topmost: false,
                min_width: 0.0
            })
        );
        assert_eq!(density(""), Some(0.4));
        let own = r#", "under_top_infill_density": "70%", "under_top_infill_scope": "topmost",
            "under_top_infill_min_width": "2.5""#;
        assert_eq!(
            read(own).reinforcement,
            Some(crate::Reinforcement {
                layers: 3,
                density: 0.7,
                topmost: true,
                min_width: 2.5
            })
        );
        // Never less than there is, nor for a pattern that sets its own.
        assert_eq!(density(r#", "under_top_infill_density": "15%""#), None);
        assert_eq!(density(r#", "sparse_infill_pattern": "lightning""#), None);
        assert_eq!(density(r#", "sparse_infill_pattern": "gyroid""#), Some(0.4));
        let graded = r#", "sparse_infill_pattern": "gyroid", "adaptive_infill_mode": "lobes""#;
        assert_eq!(density(graded), None);
        // Which is for the patterns that can be graded alone.
        let own = |more: &str| read(more).graded;
        for pattern in ["gyroid", "tpmsd", "tpmsfk"] {
            let set = format!(
                r#", "sparse_infill_pattern": "{pattern}", "adaptive_infill_mode": "normal_y",
                "adaptive_infill_gradient": "quadratic",
                "adaptive_infill_interior_density": "0.5%""#
            );
            let how = own(&set).unwrap();
            assert_eq!(how.mode, crate::GradedMode::Normal(1));
            assert_eq!(how.gradient, crate::Gradient::Quadratic);
            // No sparser than 1 %.
            assert!((how.interior - 0.01).abs() < 1e-8);
            assert!(read(&set).unsupported.is_empty());
        }
        assert!((own(graded).unwrap().interior - 0.05).abs() < 1e-8);
        assert_eq!(own(r#", "adaptive_infill_mode": "lobes""#), None);
        let off = r#", "sparse_infill_pattern": "gyroid", "adaptive_infill_mode": "disabled""#;
        assert_eq!(own(off), None);
        let off = InfillSettings::from_settings(&Settings::from_json("{}").unwrap()).unwrap();
        assert_eq!(off.reinforcement, None);
    }

    /// Fill.cpp `group_fills`, PrintConfig.hpp `has_infill_strategy`.
    #[test]
    fn lines_turn_back_only_in_patterns_that_would_cross() {
        let read = |strategy: &str, pattern: &str| {
            let settings = format!(
                r#"{{"sparse_infill_strategy": "{strategy}", "sparse_infill_pattern": "{pattern}",
                    "sparse_infill_smooth_factor": "50%"}}"#
            );
            InfillSettings::from_settings(&Settings::from_json(&settings).unwrap())
                .map(|settings| settings.params(0.2, false).unwrap())
        };
        for pattern in ["grid", "triangles", "tri-hexagon", "cubic", "quartercubic"] {
            let params = read("non_crossing", pattern).unwrap();
            // Only then are there corners to round.
            assert!(params.non_crossing && params.smooth.is_some(), "{pattern}");
            for strategy in ["default", "crossing"] {
                let params = read(strategy, pattern).unwrap();
                assert!(!params.non_crossing && params.smooth.is_none(), "{pattern}");
            }
        }
        assert!(!read("non_crossing", "gyroid").unwrap().non_crossing);
        // An octree's lines turn back in a way of their own, with nothing
        // to round.
        for pattern in ["adaptivecubic", "supportcubic"] {
            let params = read("non_crossing", pattern).unwrap();
            assert!(params.non_crossing && params.smooth.is_none(), "{pattern}");
            assert!(!read("default", pattern).unwrap().non_crossing);
        }
        assert!(read("sideways", "grid").is_err());
    }

    /// FillAdaptive.cpp `adaptive_fill_line_spacing`: a line's width over a
    /// third of the density.
    #[test]
    fn an_octree_pattern_has_a_third_of_the_density_each_way() {
        let read = |pattern: &str, more: &str| {
            InfillSettings::from_settings(
                &Settings::from_json(&format!(
                    r#"{{"sparse_infill_pattern": "{pattern}", "sparse_infill_density": "30%",
                    "sparse_infill_line_width": "0.45", "nozzle_diameter": ["0.4"]{more}}}"#
                ))
                .unwrap(),
            )
            .unwrap()
        };
        for (pattern, overhangs_only) in [("adaptivecubic", false), ("supportcubic", true)] {
            let own = read(pattern, "");
            let spacing = own.octree_spacing().unwrap();
            assert!((spacing.lines - 4.5).abs() < 1e-9, "{spacing:?}");
            assert_eq!(spacing.overhangs_only, overhangs_only);
            assert!(own.unsupported.is_empty(), "{:?}", own.unsupported);
            let turning = read(pattern, r#", "sparse_infill_strategy": "non_crossing""#);
            assert!(turning.unsupported.is_empty(), "{:?}", turning.unsupported);
            // A width of 0 is the common one, and without that the nozzle's
            // own.
            let common = r#", "sparse_infill_line_width": "0", "line_width": "0.5""#;
            let spacing = read(pattern, common).octree_spacing().unwrap();
            assert!((spacing.lines - 5.0).abs() < 1e-9, "{spacing:?}");
            let auto = r#", "sparse_infill_line_width": "0", "line_width": "0""#;
            let auto = read(pattern, auto);
            let width = Flow::auto_width(0.4);
            assert!((auto.octree_spacing().unwrap().lines - 10.0 * width).abs() < 1e-9);
        }
        assert_eq!(read("cubic", "").octree_spacing(), None);
    }

    /// Generator.cpp: a tip holds up a line's width over the density, and
    /// a branch leans by the tangents of the angles set.
    #[test]
    fn lightning_grows_by_its_density_and_angles() {
        let read = |more: &str| {
            InfillSettings::from_settings(
                &Settings::from_json(&format!(
                    r#"{{"sparse_infill_pattern": "lightning", "sparse_infill_density": "15%",
                    "line_width": "0.6", "nozzle_diameter": ["0.4"]{more}}}"#
                ))
                .unwrap(),
            )
            .unwrap()
        };
        let own = read(r#", "sparse_infill_line_width": "0.45""#);
        let how = own.lightning_how().unwrap();
        assert_eq!(how.radius, 3_000_000);
        for share in [how.overhang, how.prune, how.straighten] {
            assert!((share - 1.0).abs() < 1e-9);
        }
        assert!(own.unsupported.is_empty(), "{:?}", own.unsupported);
        // No width of its own: the common one.
        assert_eq!(read("").lightning_how().unwrap().radius, 4_000_000);
        let set = read(
            r#", "lightning_overhang_angle": "30", "lightning_prune_angle": "60",
            "lightning_straightening_angle": "89""#,
        );
        let how = set.lightning_how().unwrap();
        assert!((how.overhang - 3f64.sqrt() / 3.0).abs() < 1e-9);
        assert!((how.prune - 3f64.sqrt()).abs() < 1e-9);
        // 85 degrees at most.
        assert!((how.straighten - 11.430052).abs() < 1e-5);
        assert_eq!(
            read(r#", "sparse_infill_density": "0%""#).lightning_how(),
            None
        );
    }

    /// PrintObject.cpp `detect_surfaces_type`: what surfaces are grown by.
    #[test]
    fn surfaces_are_grown_inside_the_walls_they_keep() {
        let growth = |json: &str| {
            InfillSettings::from_settings(&Settings::from_json(json).unwrap())
                .unwrap()
                .growth(0.2, 0.2, true)
                .unwrap()
        };
        assert_eq!(growth("{}"), [None, None]);
        let base = r#""wall_loops": "3", "outer_wall_line_width": "0.42",
            "inner_wall_line_width": "0.45", "top_surface_expansion": "1.5",
            "top_surface_expansion_margin": "0.3",
            "top_surface_expansion_direction": "inward",
            "bottom_surface_expansion": "2""#;
        let [top, bottom] = growth(&format!("{{{base}}}"));
        let (top, bottom) = (top.unwrap(), bottom.unwrap());
        assert_eq!((top.distance, top.margin), (scaled(1.5), scaled(0.3)));
        assert_eq!(top.direction, crate::GrowthDirection::Inward);
        assert_eq!((bottom.distance, bottom.margin), (scaled(2.0), 0));
        assert_eq!(bottom.direction, crate::GrowthDirection::Both);
        // An outer wall and two spacings of 0.45 - 0.2 * (1 - pi / 4).
        let near = |found: Coord, mm: f64| (found - scaled(mm)).abs() < 20;
        assert!(near(top.walls[1], 0.42 + 2.0 * 0.407_08), "{:?}", top.walls);
        assert_eq!(top.walls, bottom.walls);
        // One wall where the surface keeps only one.
        let [top, bottom] = growth(&format!(
            r#"{{{base}, "only_one_wall_top": "1", "only_one_wall_bottom": "1"}}"#
        ));
        assert!(near(top.unwrap().walls[1], 0.42));
        assert!(near(bottom.unwrap().walls[1], 0.42));
        // No fill, or no shell, and there is nothing to grow.
        let none = growth(&format!(
            r#"{{{base}, "top_surface_density": "0%", "bottom_shell_layers": "0"}}"#
        ));
        assert_eq!(none, [None, None]);
        assert!(
            InfillSettings::from_settings(
                &Settings::from_json(r#"{"top_surface_expansion_direction": "up"}"#).unwrap()
            )
            .is_err()
        );
    }

    #[test]
    fn the_first_layers_fill_has_a_width_of_its_own() {
        let widths = |more: &str, first: bool| {
            let json = format!(
                r#"{{"initial_layer_line_width": "0.5", "sparse_infill_line_width": "0.45",
                "internal_solid_infill_line_width": "0.42", "top_surface_line_width": "0.4",
                "nozzle_diameter": ["0.4"]{more}}}"#
            );
            let settings = Settings::from_json(&json).unwrap();
            let fill = InfillSettings::from_settings(&settings).unwrap();
            let params = fill.params(0.2, first).unwrap();
            [params.sparse, params.solid, params.top].map(|flow| flow.width)
        };
        let own = r#", "initial_layer_infill_line_width": "0.62""#;
        assert_eq!(widths("", true), [0.5; 3]);
        assert_eq!(widths(own, true), [0.62; 3]);
        assert_eq!(widths(own, false), [0.45, 0.42, 0.4]);
        let nozzles = format!(r#"{own}, "nozzle_initial_layer_line_width": ["0.5", "0.62"]"#);
        assert_eq!(widths(&nozzles, true), [0.5; 3]);
    }

    /// Lines of one width lie further apart in a thin layer, and walls are
    /// as much deeper; on the bed they have the first layer's width
    /// (`LayerRegion::flow`).
    #[test]
    fn what_is_measured_in_lines_goes_by_the_layer() {
        let set = InfillSettings::from_settings(
            &edge_config::Settings::from_json(
                r#"{"wall_loops": "5", "outer_wall_line_width": "0.42",
                "inner_wall_line_width": "0.45", "internal_solid_infill_line_width": "0.42",
                "initial_layer_line_width": "0.5"}"#,
            )
            .unwrap(),
        )
        .unwrap();
        // What a line is wider than its place, by the height.
        let less = |height: f64| height * (1.0 - std::f64::consts::FRAC_PI_4);
        let near = |is: f64, mm: f64| (is * 1e-6 - mm).abs() < 2e-5;
        for height in [0.12, 0.2, 0.28] {
            let walls = set.walls_around(height, false).unwrap().unwrap();
            let depth = 0.42 - 0.5 * less(height) + 4.0 * (0.45 - less(height));
            assert!(near(walls.depth, depth), "{height}: {walls:?}");
            let spacings = set.spacings(height, false).unwrap();
            assert!(near(spacings.solid as f64, 0.42 - less(height)));
            let anchoring = set.anchoring(height, false).unwrap();
            assert!(near(anchoring.into_sparse as f64, 0.45 - less(height)));
        }
        let bed = set.walls_around(0.2, true).unwrap().unwrap();
        assert!(near(
            bed.depth,
            0.5 - 0.5 * less(0.2) + 4.0 * (0.5 - less(0.2))
        ));
    }

    #[test]
    fn a_pattern_nothing_is_ironed_in_is_said() {
        let notes = |pattern: &str| {
            let set = format!(r#"{{"ironing_pattern": "{pattern}"}}"#);
            let read = InfillSettings::from_settings(&Settings::from_json(&set).unwrap());
            read.unwrap().unsupported
        };
        assert!(notes("zig-zag").is_empty() && notes("concentric").is_empty());
        assert!(notes("lightning")[0].starts_with("ironing_pattern \"lightning\""));
    }
}
