//! What is printed around a part to help it stick: the skirt, loops at a
//! distance that prime the nozzle, and the brim, loops against the first
//! layer's outline that hold it down.
//!
//! After the reference's `Print::_make_skirt` and Brim.cpp. A setting that
//! asks for what is not done is listed in [`AdhesionSettings::unsupported`].

mod ears;
mod nearest_wall;

pub use ears::{Corners, Ear, nearest_on};
pub use nearest_wall::{BrimPiece, Cutting, WallSamples, cut_line, share_brim};

use edge_clip::{ClipError, Join};
use edge_config::{ConfigError, FloatOrPercent, Settings};
use edge_extrusion::{ExtrusionLoop, ExtrusionPath, Flow, FlowError, LineWidths, Role};
use edge_geom::{Coord, ExPolygon, Point2, Polygon, convex_hull, scaled, unscaled};

#[derive(Debug, thiserror::Error)]
pub enum AdhesionError {
    #[error(transparent)]
    Clip(#[from] ClipError),
    #[error(transparent)]
    Flow(#[from] FlowError),
}

/// Which parts get a brim, and where (`brim_type`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrimKind {
    None,
    /// Around the outside of every part, `brim_width` wide.
    Outer,
    /// In the parts' holes, `brim_width` wide.
    Inner,
    /// Both.
    OuterAndInner,
    /// Around the parts that need one, as wide as each needs: see [`auto_width`].
    Auto,
    /// A pad at each sharp corner ([`Corners`]), in holes too without
    /// `brim_ears_outer_only`.
    Ears,
    /// Pads where they were put by hand ([`Footing::ears`]).
    Painted,
}

impl BrimKind {
    /// Whether any of the brim is outside the parts (Brim.cpp
    /// `has_outer_brim`).
    fn outside(self) -> bool {
        !matches!(self, Self::None | Self::Inner)
    }

    /// Whether any of it is in their holes (Brim.cpp `has_inner_brim`).
    fn in_holes(self, ears_outer_only: bool) -> bool {
        match self {
            Self::Inner | Self::OuterAndInner => true,
            Self::Ears | Self::Painted => !ears_outer_only,
            Self::None | Self::Outer | Self::Auto => false,
        }
    }
}

/// Parts of an object that stand together, apart from its others.
#[derive(Clone, Debug)]
pub struct Group {
    /// What of the object's first layer is theirs.
    pub footprint: Vec<ExPolygon>,
    /// How tall they are together, in mm.
    pub height: f64,
    /// As [`Footing::materials`], of these parts.
    pub materials: Vec<String>,
}

/// One object on the bed, as the brim sees it.
#[derive(Clone, Copy, Debug)]
pub struct Footing<'a> {
    /// The object's first layer.
    pub footprint: &'a [ExPolygon],
    /// How tall the object is, in mm.
    pub height: f64,
    /// Its own brim (`brim_type`, `brim_width`, `brim_object_gap` set for
    /// the object alone), where it has one; none takes the plate's.
    pub own: Option<&'a AdhesionSettings>,
    /// The first layer as printed, shrunk against elephant foot, where
    /// the brim follows that rather than the footprint
    /// (`brim_use_efc_outline`): the brim is laid against it and kept off
    /// it, while how wide an automatic brim is still goes by the
    /// footprint (Brim.cpp `get_print_object_bottom_layer_expolygons`).
    pub outline: Option<&'a [ExPolygon]>,
    /// The brim ears put on it by hand, laid with [`BrimKind::Painted`].
    pub ears: &'a [Ear],
    /// The materials of its parts that stand on the bed, such as "PLA",
    /// in their order, for how wide an automatic brim is; empty takes
    /// [`AdhesionSettings::filament_type`].
    pub materials: &'a [String],
    /// Its parts by which of them touch, where not all of them do: an
    /// automatic brim is as wide as each group needs. Empty takes the
    /// object for one.
    pub groups: &'a [Group],
}

/// The settings skirt and brim depend on. Defaults are the reference's
/// (PrintConfig.cpp).
#[derive(Clone, Debug, PartialEq)]
pub struct AdhesionSettings {
    pub skirt_loops: usize,
    /// Gap between the part (or its brim) and the innermost skirt loop, in mm.
    pub skirt_distance: f64,
    /// How many layers the skirt is printed on.
    pub skirt_height: usize,
    /// Whether each copy on the plate has a skirt of its own, those that
    /// would meet having one together (`skirt_type` "perobject"), rather
    /// than one round everything.
    pub skirt_per_object: bool,
    /// How much filament a skirt takes at the least, in mm: it has as many
    /// loops more as that needs (`min_skirt_length`); 0 for no such least.
    pub min_skirt_length: f64,
    /// How much of the filament that lays the skirt goes into a mm³ of it,
    /// in mm (Extruder.cpp `m_e_per_mm3`).
    pub filament_per_mm3: f64,
    /// Whether the skirt goes on to the top of the print, as a wall that
    /// keeps draughts off it (`draft_shield` "enabled").
    pub shield: bool,
    /// Where the skirt starts, in degrees anticlockwise from +X as seen
    /// from its middle.
    pub skirt_start_angle: f64,
    /// Whether the skirt is one loop, its innermost, above the first
    /// layer (`single_loop_draft_shield`; GCode.cpp l.7129, whether the
    /// skirt stands as a draft shield or is only some layers tall).
    pub single_loop_above_first: bool,
    pub brim: BrimKind,
    /// Width of a brim that is not automatic, in mm; the reach of an ear.
    pub brim_width: f64,
    /// Which corners [`BrimKind::Ears`] puts a pad at.
    pub corners: Corners,
    /// Whether ears are kept out of holes (`brim_ears_outer_only`).
    pub ears_outer_only: bool,
    /// The first filament's material, such as "PLA", for an object that
    /// does not say its own, and the fastest the print goes in mm/s: both
    /// weigh on how wide an automatic brim is.
    pub filament_type: String,
    pub max_speed: f64,
    /// Gap between the part and its brim, in mm, so it breaks off cleanly.
    pub brim_object_gap: f64,
    /// Whether the brim follows the first layer as shrunk against
    /// elephant foot rather than the footprint as modelled
    /// (`brim_use_efc_outline`); the caller gives that outline.
    pub efc_outline: bool,
    /// Whether the brims of objects that meet are filled as one
    /// (`combine_brims`), rather than each object's by itself.
    pub combine: bool,
    pub line_width: FloatOrPercent,
    pub initial_layer_line_width: FloatOrPercent,
    pub inner_wall_line_width: FloatOrPercent,
    pub nozzle_diameter: f64,
    /// Settings present in the input that are not honoured, each with what
    /// is done instead.
    pub unsupported: Vec<String>,
}

impl Default for AdhesionSettings {
    fn default() -> Self {
        Self {
            skirt_loops: 1,
            skirt_distance: 2.0,
            skirt_height: 1,
            skirt_per_object: false,
            min_skirt_length: 0.0,
            filament_per_mm3: per_mm3(1.75, 1.0),
            shield: false,
            skirt_start_angle: -135.0,
            single_loop_above_first: false,
            brim: BrimKind::Auto,
            brim_width: 0.0,
            corners: Corners {
                max_angle: 125.0,
                detection_length: 1.0,
            },
            ears_outer_only: false,
            filament_type: String::new(),
            max_speed: 100.0,
            brim_object_gap: 0.0,
            efc_outline: false,
            combine: false,
            line_width: FloatOrPercent::Value(0.4),
            initial_layer_line_width: FloatOrPercent::Value(0.4),
            inner_wall_line_width: FloatOrPercent::Value(0.4),
            nozzle_diameter: 0.4,
            unsupported: Vec::new(),
        }
    }
}

impl AdhesionSettings {
    /// Reads what is present; anything absent keeps its default.
    pub fn from_settings(settings: &Settings) -> Result<Self, ConfigError> {
        let defaults = Self::default();
        let mut unsupported = Vec::new();
        let count = |key: &str, default: usize| -> Result<usize, ConfigError> {
            settings.integer(key)?.map_or(Ok(default), |found| {
                usize::try_from(found).map_err(|_| ConfigError::BadValue {
                    key: key.into(),
                    found: found.to_string(),
                    expected: "zero or more",
                })
            })
        };
        let width = |key: &str, default| {
            settings
                .float_or_percent(key)
                .map(|found| found.unwrap_or(default))
        };
        let brim = match settings.text("brim_type") {
            None | Some("auto_brim") => BrimKind::Auto,
            Some("outer_only") => BrimKind::Outer,
            Some("no_brim") => BrimKind::None,
            Some("inner_only") => BrimKind::Inner,
            Some("outer_and_inner") => BrimKind::OuterAndInner,
            Some("brim_ears") => BrimKind::Ears,
            Some("painted") => BrimKind::Painted,
            Some(other) => {
                unsupported.push(format!("brim_type \"{other}\": no brim is added"));
                BrimKind::None
            }
        };
        // The fastest of the speeds the reference looks at (Model.cpp
        // `setPrintSpeedTable`), each at its default when not given.
        let mut max_speed: f64 = 0.0;
        for (key, default) in [
            ("inner_wall_speed", 60.0),
            ("outer_wall_speed", 60.0),
            ("sparse_infill_speed", 100.0),
            ("internal_solid_infill_speed", 100.0),
            ("top_surface_speed", 100.0),
            ("support_speed", 80.0),
        ] {
            let speed = settings
                .floats(key)?
                .and_then(|values| values.first().copied().flatten())
                .unwrap_or(default);
            max_speed = max_speed.max(speed);
        }
        Ok(Self {
            skirt_loops: count("skirt_loops", defaults.skirt_loops)?,
            skirt_distance: settings
                .float("skirt_distance")?
                .unwrap_or(defaults.skirt_distance),
            skirt_height: count("skirt_height", defaults.skirt_height)?,
            skirt_per_object: settings.text("skirt_type") == Some("perobject"),
            min_skirt_length: settings
                .float("min_skirt_length")?
                .unwrap_or(defaults.min_skirt_length),
            filament_per_mm3: defaults.filament_per_mm3,
            // "limited", from older projects, is no shield, as the
            // reference reads it (PrintConfig.cpp `handle_legacy`).
            shield: settings.text("draft_shield") == Some("enabled"),
            skirt_start_angle: settings
                .float("skirt_start_angle")?
                .unwrap_or(defaults.skirt_start_angle),
            single_loop_above_first: settings
                .flag("single_loop_draft_shield")?
                .unwrap_or(defaults.single_loop_above_first),
            brim,
            brim_width: settings.float("brim_width")?.unwrap_or(defaults.brim_width),
            corners: Corners {
                max_angle: settings
                    .float("brim_ears_max_angle")?
                    .unwrap_or(defaults.corners.max_angle),
                detection_length: settings
                    .float("brim_ears_detection_length")?
                    .unwrap_or(defaults.corners.detection_length),
            },
            ears_outer_only: settings
                .flag("brim_ears_outer_only")?
                .unwrap_or(defaults.ears_outer_only),
            filament_type: settings
                .texts("filament_type")
                .and_then(|types| types.first())
                .cloned()
                .unwrap_or_default(),
            max_speed,
            brim_object_gap: settings
                .float("brim_object_gap")?
                .unwrap_or(defaults.brim_object_gap),
            efc_outline: settings
                .flag("brim_use_efc_outline")?
                .unwrap_or(defaults.efc_outline),
            combine: settings.flag("combine_brims")?.unwrap_or(defaults.combine),
            line_width: width("line_width", defaults.line_width)?,
            initial_layer_line_width: width(
                "initial_layer_line_width",
                defaults.initial_layer_line_width,
            )?,
            inner_wall_line_width: width("inner_wall_line_width", defaults.inner_wall_line_width)?,
            nozzle_diameter: settings
                .floats("nozzle_diameter")?
                .and_then(|nozzles| nozzles.first().copied().flatten())
                .unwrap_or(defaults.nozzle_diameter),
            unsupported,
        })
    }

    /// The same with the skirt laid in `filament` (from 1), for how long
    /// `min_skirt_length` makes it.
    ///
    /// The reference counts by the lowest filament of the print, and goes on
    /// to the next once that one has enough, though the first filament of the
    /// layer lays all of the skirt (GCode.cpp
    /// `skirt_loops_per_extruder_all_printing`).
    pub fn skirt_in(self, settings: &Settings, filament: usize) -> Result<Self, ConfigError> {
        let of = |key: &str, default: f64| -> Result<f64, ConfigError> {
            Ok((settings.floats(key)?)
                .and_then(|all| (all.get(filament.saturating_sub(1)).or(all.first())).copied()?)
                .unwrap_or(default))
        };
        Ok(Self {
            filament_per_mm3: per_mm3(
                of("filament_diameter", 1.75)?,
                of("filament_flow_ratio", 1.0)?,
            ),
            ..self
        })
    }

    fn widths(&self) -> LineWidths {
        LineWidths {
            line_width: self.line_width,
            initial_layer_line_width: self.initial_layer_line_width,
            nozzle_diameter: self.nozzle_diameter,
        }
    }

    /// The skirt's line on a layer `height` mm thick: the first layer's
    /// width, or else the general one (`Print::skirt_flow`).
    pub fn skirt_flow(&self, height: f64) -> Result<Flow, FlowError> {
        Flow::from_widths(
            &self.widths(),
            FloatOrPercent::Value(0.0),
            Flow::auto_width(self.nozzle_diameter),
            height,
            true,
        )
    }

    /// The brim's line: the first layer's width, or else the inner wall's
    /// (`Print::brim_flow`).
    pub fn brim_flow(&self, height: f64) -> Result<Flow, FlowError> {
        Flow::from_widths(
            &self.widths(),
            self.inner_wall_line_width,
            Flow::auto_width(self.nozzle_diameter),
            height,
            true,
        )
    }

    /// Whether the layer with this index has a skirt.
    pub fn has_skirt(&self, layer: usize) -> bool {
        self.skirt_loops > 0 && (self.shield || layer < self.skirt_height)
    }

    /// How many of a print's `layers` the skirt stands beside
    /// (Print.cpp `_make_skirt`, `skirt_layers`).
    pub fn skirt_layers(&self, layers: usize) -> usize {
        if self.shield && self.skirt_loops > 0 {
            layers
        } else {
            layers.min(self.skirt_height)
        }
    }
}

/// Area in mm², centre, and second moments of area about that centre
/// (about the X axis, then the Y axis, in mm⁴) of one region.
fn moments(region: &ExPolygon) -> Option<(f64, [f64; 2], [f64; 2])> {
    // Sums over one ring taken anticlockwise: its area, its first moments
    // and its second moments about the origin.
    let ring = |polygon: &Polygon| {
        let points = &polygon.points;
        let (mut doubled, mut first, mut second) = (0.0, [0.0; 2], [0.0; 2]);
        for index in 0..points.len() {
            let (a, b) = (points[index], points[(index + 1) % points.len()]);
            let (x1, y1) = (unscaled(a.x), unscaled(a.y));
            let (x2, y2) = (unscaled(b.x), unscaled(b.y));
            let cross = x1 * y2 - x2 * y1;
            doubled += cross;
            first[0] += (x1 + x2) * cross / 6.0;
            first[1] += (y1 + y2) * cross / 6.0;
            second[0] += (y1 * y1 + y1 * y2 + y2 * y2) * cross / 12.0;
            second[1] += (x1 * x1 + x1 * x2 + x2 * x2) * cross / 12.0;
        }
        // A ring given clockwise comes out negated throughout.
        let sign = if doubled < 0.0 { -1.0 } else { 1.0 };
        (
            sign * doubled / 2.0,
            first.map(|sum| sign * sum),
            second.map(|sum| sign * sum),
        )
    };
    if region.contour.points.len() < 3 {
        return None;
    }
    let (mut area, mut first, mut second) = ring(&region.contour);
    for hole in &region.holes {
        let (hole_area, hole_first, hole_second) = ring(hole);
        area -= hole_area;
        for axis in 0..2 {
            first[axis] -= hole_first[axis];
            second[axis] -= hole_second[axis];
        }
    }
    if area <= 0.0 {
        return None;
    }
    let centre = [first[0] / area, first[1] / area];
    // Moved from the origin to the region's own centre.
    Some((
        area,
        centre,
        [
            second[0] - centre[1] * centre[1] * area,
            second[1] - centre[0] * centre[0] * area,
        ],
    ))
}

/// Extent of some regions' contours in mm: width, then depth.
fn spread<'a>(regions: impl IntoIterator<Item = &'a ExPolygon>) -> [f64; 2] {
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
    for point in regions
        .into_iter()
        .flat_map(|region| &region.contour.points)
    {
        (min_x, max_x) = (min_x.min(point.x), max_x.max(point.x));
        (min_y, max_y) = (min_y.min(point.y), max_y.max(point.y));
    }
    if min_x > max_x {
        return [0.0, 0.0];
    }
    [unscaled(max_x - min_x), unscaled(max_y - min_y)]
}

/// How wide a brim an object needs, in mm, by the reference's rule of
/// thumb (Brim.cpp `configBrimWidthByVolumeGroups`): wider the taller the
/// object stands on a footprint that resists tipping little, the faster it
/// is printed, and the longer it is across, since a long first layer pulls
/// harder at its ends as it cools. Under 5 mm it is not worth having and
/// is zero; 18 mm is the most.
///
/// The object's groups are not looked at here: each has a width of its own
/// ([`Footing::groups`]).
pub fn auto_width(object: &Footing<'_>, settings: &AdhesionSettings) -> f64 {
    let materials = object.materials;
    group_width(
        object.footprint,
        object.height,
        materials,
        materials,
        settings,
    )
}

/// [`auto_width`] of a group of parts, made of `materials`, of an object
/// made of `all`, which decide how well it sticks.
fn group_width(
    footprint: &[ExPolygon],
    height: f64,
    materials: &[String],
    all: &[String],
    settings: &AdhesionSettings,
) -> f64 {
    let parts: Vec<_> = footprint.iter().filter_map(moments).collect();
    let total: f64 = parts.iter().map(|(area, ..)| area).sum();
    if parts.is_empty() || total <= 0.0 {
        return 0.0;
    }
    // Second moments of the whole footprint about its common centre.
    let centre: [f64; 2] =
        std::array::from_fn(|axis| parts.iter().map(|(a, c, _)| a * c[axis]).sum::<f64>() / total);
    let (mut about_x, mut about_y) = (0.0, 0.0);
    for (area, own, second) in &parts {
        about_x += second[0] + area * (own[1] - centre[1]).powi(2);
        about_y += second[1] + area * (own[0] - centre[0]).powi(2);
    }
    let [width, depth] = spread(footprint);
    let across = width.hypot(depth);
    // How far a first layer of this material reaches before shrinkage
    // matters, and how well it sticks (Model.cpp `getThermalLength`,
    // Brim.cpp `getadhesionCoeff`). Of several materials the one that
    // reaches least decides, and the last with a grip of its own.
    let only = std::slice::from_ref(&settings.filament_type);
    fn or<'a>(own: &'a [String], only: &'a [String]) -> &'a [String] {
        match own {
            [] => only,
            several => several,
        }
    }
    let reach = (or(materials, only).iter())
        .map(|material| match material.as_str() {
            "ABS" | "PA-CF" | "PET-CF" => 100.0,
            "PC" => 40.0,
            "TPU" => 1000.0,
            _ => 200.0,
        })
        .fold(f64::INFINITY, f64::min);
    let grip = (or(all, only).iter())
        .filter_map(|material| match material.as_str() {
            "PETG" | "PCTG" => Some(2.0),
            "TPU" => Some(0.5),
            _ => None,
        })
        .next_back()
        .unwrap_or(1.0);
    let tipping = (height / about_x * depth).max(height / about_y * width) * height / 1920.0;
    let shrinking = across * 8.0 / reach * height.min(30.0) / 30.0;
    let wanted = grip
        * (tipping * settings.max_speed)
            .max(shrinking)
            .min(18.0)
            .min(1.5 * across);
    if wanted < 5.0 && wanted < 1.5 * across {
        0.0
    } else {
        wanted.min(18.0)
    }
}

/// The brim's width for one island of an object whose brim is `width` mm,
/// as Brim.cpp `outer_inner_brim_area` settles it. Widths are whole pairs
/// of lines `spacing` apart.
fn island_width(
    island: &ExPolygon,
    width: f64,
    object_height: f64,
    automatic: bool,
    spacing: f64,
) -> f64 {
    // Counted in pairs of lines and not in mm, which would lose a pair to
    // rounding where a whole number of them is measured again.
    let pairs = |width: f64| (width / spacing / 2.0).floor();
    let mut count = pairs(width);
    if automatic {
        // A tall object with no brim still gets one round an island too
        // slight to hold on by itself: under 1.1 mm of area per mm of outline.
        let slight = island.area_mm2() / island.contour.perimeter_mm() < 1.1;
        if object_height > 10.0 && slight && count == 0.0 {
            count = pairs(5.0);
        }
        // Never wider than the island is long.
        let [across, deep] = spread([island]);
        count = count.min(pairs(across.max(deep)));
    }
    count * spacing * 2.0
}

/// An island with its holes filled in.
fn filled(island: &ExPolygon) -> ExPolygon {
    ExPolygon {
        contour: island.contour.clone(),
        holes: Vec::new(),
    }
}

/// An island's holes, each as the ground in it.
fn holes_of(island: &ExPolygon) -> Vec<ExPolygon> {
    (island.holes.iter())
        .map(|hole| {
            let mut contour = hole.clone();
            if !contour.is_ccw() {
                contour.points.reverse();
            }
            ExPolygon {
                contour,
                holes: Vec::new(),
            }
        })
        .collect()
}

/// The ground some objects keep brims off, whosever they are, and of it
/// what they stand on with the gap round it. No brim runs over a part, or
/// closer to one than its gap; and a line's width, `spacing` mm, of the
/// ground along an outline that is given no brim of its own stays free of
/// another's: round an object without one, and in the holes of one with a
/// brim only outside.
pub fn kept_off(
    objects: &[Footing<'_>],
    settings: &AdhesionSettings,
    spacing: f64,
) -> Result<(Vec<ExPolygon>, Vec<ExPolygon>), AdhesionError> {
    let join = Join::Round {
        tolerance: scaled(0.0125),
    };
    let line = scaled(spacing);
    let mut keep_off = Vec::new();
    let mut standing = Vec::new();
    for object in objects {
        let own = object.own.unwrap_or(settings);
        let islands = object.outline.unwrap_or(object.footprint);
        let grown = edge_clip::offset(islands, scaled(own.brim_object_gap), join)?;
        standing.extend(grown.iter().cloned());
        keep_off.extend(grown);
        if !own.brim.in_holes(own.ears_outer_only) {
            let holes: Vec<ExPolygon> = islands.iter().flat_map(holes_of).collect();
            let middle = edge_clip::offset(&holes, -line, Join::MITER)?;
            keep_off.extend(edge_clip::difference(&holes, &middle)?);
        }
        if !own.brim.outside() {
            let whole: Vec<ExPolygon> = islands.iter().map(filled).collect();
            let round = edge_clip::offset(&whole, line, Join::MITER)?;
            keep_off.extend(edge_clip::difference(&round, &whole)?);
        }
    }
    Ok((keep_off, standing))
}

/// The brim around the first layer of some objects, one piece of it
/// after another, each outermost loop first.
/// Each island's outline, holes filled in, is given a band of its width
/// beyond the gap, its holes one within them, or pads at its corners
/// ([`BrimKind`]); these are united, kept off every island, and filled
/// with loops a line apart working in from both edges (Brim.cpp
/// `outer_inner_brim_area`, `tryExPolygonOffset`). No brim is laid on
/// `taken`, ground something else stands on, such as supports or the prime
/// tower. The reference keeps the brim
/// off the tower's wall only and lets it cross the tower's own brim; here
/// `taken` is given with that brim, so the two never overlap.
pub fn brim(
    objects: &[Footing<'_>],
    taken: &[ExPolygon],
    settings: &AdhesionSettings,
    height: f64,
) -> Result<Vec<ExtrusionLoop>, AdhesionError> {
    // Each object's brim is its own where it sets one (Brim.cpp: the
    // brim type, width and gap are read from each object's config).
    fn of<'s>(object: &Footing<'s>, settings: &'s AdhesionSettings) -> &'s AdhesionSettings {
        object.own.unwrap_or(settings)
    }
    if objects
        .iter()
        .all(|object| of(object, settings).brim == BrimKind::None)
    {
        return Ok(Vec::new());
    }
    let flow = settings.brim_flow(height)?;
    let join = Join::Round {
        tolerance: scaled(0.0125),
    };
    // Each object's band, by object.
    let mut bands: Vec<Vec<ExPolygon>> = vec![Vec::new(); objects.len()];
    for (object, bands) in objects.iter().zip(&mut bands) {
        let own = of(object, settings);
        if own.brim == BrimKind::None {
            continue;
        }
        // Ears put by hand carry their own size (Brim.cpp
        // `make_brim_ears`); with the brim that follows the shrunk first
        // layer they go to the nearest place on its outline.
        if own.brim == BrimKind::Painted {
            let mut pads = Vec::with_capacity(object.ears.len());
            for ear in object.ears.iter().filter(|ear| ear.radius > 0.0) {
                let at = match object.outline {
                    Some(outline) => ears::on_outline(outline, object.footprint, ear.at)?,
                    None => ear.at,
                };
                pads.push(ears::pad(&Ear { at, ..*ear }));
            }
            *bands = if own.ears_outer_only {
                let whole: Vec<ExPolygon> = object.footprint.iter().map(filled).collect();
                edge_clip::difference(&pads, &whole)?
            } else {
                pads
            };
            continue;
        }
        let automatic = own.brim == BrimKind::Auto;
        let gap = scaled(own.brim_object_gap);
        // What is given a width together, with the width and how tall it is.
        let stands: Vec<(&[ExPolygon], f64, f64)> = if !automatic {
            vec![(object.footprint, own.brim_width, object.height)]
        } else if object.groups.is_empty() {
            let width = auto_width(object, own);
            vec![(object.footprint, width, object.height)]
        } else {
            (object.groups.iter())
                .map(|group| {
                    let (footprint, height) = (&group.footprint[..], group.height);
                    let all = object.materials;
                    let width = group_width(footprint, height, &group.materials, all, own);
                    (footprint, width, height)
                })
                .collect()
        };
        // Following the shrunk first layer, each island is what of it is
        // left after shrinking (Brim.cpp: the volume group's slices
        // intersected with the compensated outline).
        let mut islands = Vec::new();
        for (footprint, width, height) in stands {
            let own = match object.outline {
                Some(outline) => edge_clip::intersection(outline, footprint)?,
                None => footprint.to_vec(),
            };
            islands.extend(own.into_iter().map(|island| (island, width, height)));
        }
        for (island, width, height) in &islands {
            let width = island_width(island, *width, *height, automatic, flow.spacing);
            if width <= 0.0 {
                continue;
            }
            // An ear's middle is a corner of the outline grown by the gap
            // (Brim.cpp l.576).
            let reach = width - own.brim_object_gap - flow.spacing;
            let pads = |outlines: &[ExPolygon], inward: bool| -> Vec<ExPolygon> {
                if reach <= 0.0 {
                    return Vec::new();
                }
                (outlines.iter())
                    .flat_map(|outline| own.corners.of(outline, inward))
                    .map(|at| ears::pad(&Ear { at, radius: reach }))
                    .collect()
            };
            if own.brim.outside() {
                let inner = edge_clip::offset(&[filled(island)], gap, join)?;
                let outer = match own.brim {
                    BrimKind::Ears => pads(&inner, false),
                    _ => edge_clip::offset(&inner, scaled(width), join)?,
                };
                bands.extend(edge_clip::difference(&outer, &inner)?);
            }
            if own.brim.in_holes(own.ears_outer_only) && !island.holes.is_empty() {
                let holes = holes_of(island);
                let near = edge_clip::offset(&holes, -gap, Join::MITER)?;
                let band = match own.brim {
                    BrimKind::Ears => edge_clip::intersection(&pads(&near, true), &near)?,
                    _ => {
                        let far = edge_clip::offset(&near, scaled(-width), Join::MITER)?;
                        edge_clip::difference(&near, &far)?
                    }
                };
                bands.extend(band);
            }
        }
    }
    if bands.iter().all(Vec::is_empty) {
        return Ok(Vec::new());
    }
    let line = scaled(flow.spacing);
    let (mut keep_off, standing) = kept_off(objects, settings, flow.spacing)?;
    keep_off.extend(taken.iter().cloned());
    // Nor in a gap between those too narrow for two lines (Brim.cpp l.684).
    let keep_off = edge_clip::closing(&edge_clip::union_ex(&keep_off)?, line, Join::MITER)?;
    let all: Vec<ExPolygon> = bands.iter().flatten().cloned().collect();
    let area = edge_clip::difference(&edge_clip::union_ex(&all)?, &keep_off)?;
    // A piece cut off from every part holds nothing down: it stays only
    // within two lines of one, or of another piece (Brim.cpp l.692).
    let mut held = Vec::with_capacity(area.len());
    for (at, piece) in area.iter().enumerate() {
        let near = edge_clip::offset(std::slice::from_ref(piece), 2 * line, join)?;
        let others = area.iter().enumerate();
        let others: Vec<ExPolygon> = (others.filter(|(other, _)| *other != at))
            .map(|(_, other)| other.clone())
            .collect();
        if !edge_clip::intersection(&near, &standing)?.is_empty()
            || !edge_clip::intersection(&near, &others)?.is_empty()
        {
            held.push(piece.clone());
        }
    }
    let pieces = shared_out(&held, &bands, &keep_off, settings.combine)?;

    let detail = scaled(0.0125);
    let spacing = flow.spacing;
    // One piece of the band at a time, so the nozzle finishes the brim
    // of one part before it leaves for the next (the reference lays each
    // object's brim by itself).
    let mut loops = Vec::new();
    for piece in &pieces {
        let mut left = edge_clip::offset(
            &edge_clip::simplify(std::slice::from_ref(piece), detail)?,
            scaled(-0.5 * spacing),
            join,
        )?;
        // Each pass gives the next line in from every edge: outlines working
        // inward, and the edges nearest the parts working outward.
        let (mut from_outside, mut from_parts) = (Vec::new(), Vec::new());
        let mut pass = 0;
        while !left.is_empty() {
            left = edge_clip::simplify(&left, detail)?;
            for region in &left {
                from_outside.push((region.contour.clone(), false, pass));
                from_parts.extend(region.holes.iter().map(|hole| (hole.clone(), true, pass)));
            }
            let shrunk = edge_clip::offset(&left, scaled(-1.3 * spacing), join)?;
            left = edge_clip::offset(
                &edge_clip::simplify(&shrunk, detail)?,
                scaled(0.3 * spacing),
                join,
            )?;
            pass += 1;
        }
        // Printed from the outside in, ending against the parts.
        from_parts.reverse();
        loops.extend(from_outside.into_iter().chain(from_parts).map(
            |(polygon, is_hole, depth)| ExtrusionLoop {
                starts: None,
                widths: Vec::new(),
                clockwise: false,
                circle_compensation: false,
                no_seam_gap: false,
                polygon,
                role: Role::Brim,
                is_hole,
                depth,
                flow,
                brick: Default::default(),
            },
        ));
    }
    Ok(loops)
}

/// The pieces of the brim's `area` (all objects' `bands` together, less
/// `keep_off`) as they are filled with loops. Where the brims of several
/// objects meet in one piece, they are filled as one only with
/// `combine_brims` (Print.cpp `_make_skirt`, l.6727); otherwise each
/// object's brim is filled by itself, an object's brim keeping none of
/// the ground an object before it already has (Brim.cpp `make_brim`,
/// l.859, objects in their order). A piece only one object's brim
/// reaches is the same either way.
///
/// The reference also closes a combined brim's ground by its resolution
/// (an `offset2` of 0.01 mm out and back), to tidy what its union leaves;
/// the union here leaves nothing to tidy, and that is not done.
fn shared_out(
    area: &[ExPolygon],
    bands: &[Vec<ExPolygon>],
    keep_off: &[ExPolygon],
    combine: bool,
) -> Result<Vec<ExPolygon>, ClipError> {
    if combine || bands.iter().filter(|band| !band.is_empty()).count() < 2 {
        return Ok(area.to_vec());
    }
    let boxed = |regions: &[ExPolygon]| {
        let points = regions.iter().flat_map(|region| &region.contour.points);
        points.fold(None, |box_: Option<[i64; 4]>, point| {
            let [x0, y0, x1, y1] = box_.unwrap_or([point.x, point.y, point.x, point.y]);
            Some([
                x0.min(point.x),
                y0.min(point.y),
                x1.max(point.x),
                y1.max(point.y),
            ])
        })
    };
    let apart = |a: Option<[i64; 4]>, b: Option<[i64; 4]>| match (a, b) {
        (Some(a), Some(b)) => a[2] < b[0] || b[2] < a[0] || a[3] < b[1] || b[3] < a[1],
        _ => true,
    };
    // Each object's own ground, as the reference has it before any is
    // shared out: worked out only for an object whose band reaches a
    // piece another's band reaches too.
    let boxes: Vec<_> = bands.iter().map(|band| boxed(band)).collect();
    let mut owned: Vec<Option<Vec<ExPolygon>>> = vec![None; bands.len()];
    let mut pieces = Vec::with_capacity(area.len());
    for piece in area {
        let at = boxed(std::slice::from_ref(piece));
        let near: Vec<usize> = (0..bands.len())
            .filter(|object| !apart(at, boxes[*object]))
            .collect();
        if near.len() < 2 {
            pieces.push(piece.clone());
            continue;
        }
        let mut shares = Vec::new();
        for object in near {
            let own = match &owned[object] {
                Some(own) => own,
                None => owned[object].insert(edge_clip::difference(
                    &edge_clip::union_ex(&bands[object])?,
                    keep_off,
                )?),
            };
            let share = edge_clip::intersection(std::slice::from_ref(piece), own)?;
            if !share.is_empty() {
                shares.push(share);
            }
        }
        if shares.len() < 2 {
            pieces.push(piece.clone());
            continue;
        }
        let mut claimed: Vec<ExPolygon> = Vec::new();
        for share in shares {
            pieces.extend(edge_clip::difference(&share, &claimed)?);
            claimed.extend(share);
        }
    }
    Ok(pieces)
}

/// How much filament of a diameter in mm goes into a mm³ laid, in mm.
fn per_mm3(diameter: f64, flow_ratio: f64) -> f64 {
    let across = std::f64::consts::PI * diameter * diameter / 4.0;
    if across > 0.0 {
        flow_ratio / across
    } else {
        0.0
    }
}

/// The corners of what a skirt goes round: the convex hull of everything
/// in `outlines` and `supports` (the layers the skirt stands beside), and
/// `brim`.
pub fn occupied(
    outlines: &[&[ExPolygon]],
    brim: &[ExtrusionLoop],
    supports: &[&[ExtrusionPath]],
) -> Result<Vec<Point2>, AdhesionError> {
    // The gap is kept from the brim's edge, half a line beyond the middle
    // of its outer loop (Print.cpp l.8560: the brim's area, not its lines).
    let brim_edge = match brim.first() {
        Some(line) => {
            let around = ExPolygon {
                contour: convex_hull(brim.iter().flat_map(|l| &l.polygon.points).copied()),
                holes: Vec::new(),
            };
            let join = Join::Round {
                tolerance: scaled(0.0125),
            };
            edge_clip::offset(&[around], scaled(line.flow.spacing / 2.0), join)?
        }
        None => Vec::new(),
    };
    let points = outlines
        .iter()
        .flat_map(|layer| layer.iter())
        .chain(&brim_edge)
        .flat_map(|island| &island.contour.points)
        .chain(
            supports
                .iter()
                .flat_map(|layer| layer.iter())
                .flat_map(|line| &line.points),
        )
        .copied();
    Ok(convex_hull(points).points)
}

/// The skirt, outermost loop first: loops around the convex hull of
/// `points`, the corners of what it goes round ([`occupied`]) and of
/// anything else on the bed it is to take in, such as the prime tower
/// (Print.cpp `_make_skirt`). It is laid out for a first layer `height` mm
/// thick; [`skirt_above`] has it on the layers over that.
pub fn skirt(
    points: impl IntoIterator<Item = Point2>,
    settings: &AdhesionSettings,
    height: f64,
) -> Result<Vec<ExtrusionLoop>, AdhesionError> {
    let flow = settings.skirt_flow(height)?;
    let hull = convex_hull(points);
    if settings.skirt_loops == 0 || hull.points.len() < 3 {
        return Ok(Vec::new());
    }
    let hull = [ExPolygon {
        contour: hull,
        holes: Vec::new(),
    }];
    let join = Join::Round {
        tolerance: scaled(0.1),
    };
    // From the inside out, as many as asked for and then as many as it
    // takes to use up the least length.
    let per_mm = flow.mm3_per_mm() * settings.filament_per_mm3;
    let mut used = 0.0;
    let mut loops = Vec::new();
    for index in 0.. {
        let short = used < settings.min_skirt_length && per_mm > 0.0;
        if index >= settings.skirt_loops && !short {
            break;
        }
        // The innermost loop's centre is half a line beyond the gap.
        let distance = settings.skirt_distance + (index as f64 + 0.5) * flow.spacing;
        let grown = edge_clip::offset(&hull, scaled(distance), join)?;
        let grown = edge_clip::simplify(&grown, scaled(0.05))?;
        let Some(region) = grown.into_iter().next() else {
            break;
        };
        used += region.contour.perimeter_mm() * per_mm;
        loops.push(ExtrusionLoop {
            starts: None,
            widths: Vec::new(),
            clockwise: false,
            circle_compensation: false,
            no_seam_gap: false,
            polygon: region.contour,
            role: Role::Skirt,
            is_hole: false,
            depth: index,
            flow,
            brick: Default::default(),
        });
    }
    loops.reverse();
    if let Some(first) = loops.first_mut() {
        start_at_angle(&mut first.polygon, settings.skirt_start_angle);
    }
    Ok(loops)
}

/// Copies that have one skirt together, by their places, and the corners of
/// all it goes round.
pub type SkirtGroup = (Vec<usize>, Vec<Point2>);

/// Which of the copies on the plate have one skirt together: `copies` are
/// what each stands on ([`occupied`]), and `also` the corners of what else
/// is on the bed, such as the prime tower, which gets no skirt but goes
/// into the one that would meet it. Each comes with its copies, in their
/// order, and everything it goes round (Print.cpp `_make_skirt`,
/// `skirt_type` "perobject"). `kinds` are the settings of each nozzle that
/// may lay one; there is room for the farthest reaching of them.
pub fn skirt_groups(
    copies: &[Vec<Point2>],
    also: &[Vec<Point2>],
    kinds: &[AdhesionSettings],
    height: f64,
) -> Result<Vec<SkirtGroup>, AdhesionError> {
    // With as many loops as the least length asks for: the reference keeps
    // room for `skirt_loops` only, and lays the others across what stands
    // beside.
    let reach = |points: &[Point2]| -> Result<f64, AdhesionError> {
        kinds.iter().try_fold(0.0, |far: f64, settings| {
            let loops = skirt(points.iter().copied(), settings, height)?.len();
            let spacing = settings.skirt_flow(height)?.spacing;
            Ok(far.max(settings.skirt_distance + loops.max(settings.skirt_loops) as f64 * spacing))
        })
    };
    let join = Join::Round {
        tolerance: scaled(0.1),
    };
    let mut groups: Vec<SkirtGroup> = (copies.iter().enumerate())
        .map(|(at, points)| (vec![at], points.clone()))
        .chain(also.iter().map(|points| (Vec::new(), points.clone())))
        .filter(|(_, points)| points.len() >= 3)
        .collect();
    // Until none of the skirts as put together meets another one or
    // something it is not to be laid over.
    loop {
        let envelopes = (groups.iter())
            .map(|(copies, points)| {
                let hull = [ExPolygon {
                    contour: convex_hull(points.iter().copied()),
                    holes: Vec::new(),
                }];
                Ok(match copies.is_empty() {
                    true => hull.to_vec(),
                    false => edge_clip::offset(&hull, scaled(reach(points)?), join)?,
                })
            })
            .collect::<Result<Vec<_>, AdhesionError>>()?;
        let mut into: Vec<usize> = (0..groups.len()).collect();
        for a in 0..groups.len() {
            for b in a + 1..groups.len() {
                if into[a] != into[b]
                    && !edge_clip::intersection(&envelopes[a], &envelopes[b])?.is_empty()
                {
                    let (from, to) = (into[a].max(into[b]), into[a].min(into[b]));
                    into.iter_mut()
                        .filter(|at| **at == from)
                        .for_each(|at| *at = to);
                }
            }
        }
        if into.iter().enumerate().all(|(at, to)| at == *to) {
            break;
        }
        let mut merged: Vec<SkirtGroup> = vec![Default::default(); groups.len()];
        for ((copies, points), to) in groups.into_iter().zip(into) {
            merged[to].0.extend(copies);
            merged[to].1.extend(points);
        }
        merged.retain(|(_, points)| !points.is_empty());
        groups = merged;
    }
    groups.retain(|(copies, _)| !copies.is_empty());
    for (copies, _) in &mut groups {
        copies.sort_unstable();
    }
    Ok(groups)
}

/// The skirt of [`skirt`] on a layer above the first, `height` mm over the
/// skirt under it: the same loops, so that each lies on the one below, with
/// as much in them as the layer takes (GCode.cpp `generate_skirt`,
/// `Flow::with_height`). With `single_loop_draft_shield` only the
/// innermost, the last laid (GCode.cpp l.8453).
pub fn skirt_above(
    first: &[ExtrusionLoop],
    settings: &AdhesionSettings,
    height: f64,
) -> Result<Vec<ExtrusionLoop>, AdhesionError> {
    let from = if settings.single_loop_above_first {
        first.len().saturating_sub(1)
    } else {
        0
    };
    (first[from..].iter())
        .map(|line| {
            Ok(ExtrusionLoop {
                flow: Flow::new(line.flow.width, height, settings.nozzle_diameter)?,
                ..line.clone()
            })
        })
        .collect()
}

/// Turns a loop so it starts where it is nearest the point `degrees` round
/// from +X on the circle through its bounding box's corners, on a corner or
/// between two (GCode.cpp `Skirt::find_start_point`, `extrude_loop`).
fn start_at_angle(polygon: &mut Polygon, degrees: f64) {
    let points = &polygon.points;
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
    for point in points {
        (min_x, max_x) = (min_x.min(point.x), max_x.max(point.x));
        (min_y, max_y) = (min_y.min(point.y), max_y.max(point.y));
    }
    let (centre_x, centre_y) = (unscaled(min_x + max_x) / 2.0, unscaled(min_y + max_y) / 2.0);
    let radius = (unscaled(max_x - min_x) / 2.0).hypot(unscaled(max_y - min_y) / 2.0);
    let angle = degrees.to_radians();
    let target = Point2::from_mm(
        centre_x + radius * angle.cos(),
        centre_y + radius * angle.sin(),
    );
    let on = |at: usize| {
        let (a, b) = (points[at], points[(at + 1) % points.len()]);
        let (ex, ey) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        let (px, py) = ((target.x - a.x) as f64, (target.y - a.y) as f64);
        let long = ex * ex + ey * ey;
        let along = if long > 0.0 {
            ((px * ex + py * ey) / long).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let nearest = Point2 {
            x: a.x + (along * ex).round() as Coord,
            y: a.y + (along * ey).round() as Coord,
        };
        let far = (px - along * ex).hypot(py - along * ey);
        (far, nearest)
    };
    let nearest = (0..points.len())
        .map(|at| (on(at), at))
        .min_by(|a, b| a.0.0.total_cmp(&b.0.0));
    let Some(((_, start), edge)) = nearest else {
        return;
    };
    let next = (edge + 1) % points.len();
    let first = if start == points[edge] {
        edge
    } else if start == points[next] {
        next
    } else {
        polygon.points.insert(edge + 1, start);
        edge + 1
    };
    polygon.points.rotate_left(first);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The skirt round some parts, a brim and corners.
    fn round(
        outlines: &[&[ExPolygon]],
        brim: &[ExtrusionLoop],
        also: &[Point2],
        settings: &AdhesionSettings,
        height: f64,
    ) -> Result<Vec<ExtrusionLoop>, AdhesionError> {
        let all = occupied(outlines, brim, &[])?
            .into_iter()
            .chain(also.iter().copied());
        skirt(all, settings, height)
    }

    fn square(x: f64, y: f64, side: f64) -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: [(x, y), (x + side, y), (x + side, y + side), (x, y + side)]
                    .map(|(x, y)| Point2::from_mm(x, y))
                    .to_vec(),
            },
            holes: Vec::new(),
        }
    }

    #[test]
    fn copies_whose_skirts_would_meet_have_one_together() {
        let set = |min_skirt_length| AdhesionSettings {
            skirt_loops: 2,
            skirt_distance: 2.0,
            min_skirt_length,
            filament_per_mm3: per_mm3(1.75, 1.0),
            ..settings()
        };
        // Two lines and 2 mm off each: under 3 mm on every side. The second
        // is 5 mm from the first, the third 8 mm from the second.
        let corners = |x: f64| square(x, 0.0, 10.0).contour.points;
        let copies = [corners(0.0), corners(15.0), corners(33.0)];
        let who = |also: &[Vec<Point2>], settings: &AdhesionSettings| -> Vec<Vec<usize>> {
            (skirt_groups(&copies, also, std::slice::from_ref(settings), 0.2)
                .unwrap()
                .into_iter())
            .map(|(copies, _)| copies)
            .collect()
        };
        assert_eq!(who(&[], &set(0.0)), [vec![0, 1], vec![2]]);
        // A tower between the two has them go round it together, and has no
        // skirt of its own where it stands apart.
        assert_eq!(who(&[corners(26.0)], &set(0.0)), [vec![0, 1, 2]]);
        assert_eq!(who(&[corners(80.0)], &set(0.0)), [vec![0, 1], vec![2]]);
        // Loops laid for the least length need room as well.
        assert_eq!(who(&[], &set(60.0)), [vec![0, 1, 2]]);
        // Each goes round what is its own.
        let groups = skirt_groups(&copies, &[], &[set(0.0)], 0.2).unwrap();
        let lone = skirt(groups[1].1.iter().copied(), &set(0.0), 0.2).unwrap();
        assert_eq!(lone.len(), 2);
        assert!(
            lone.iter()
                .flat_map(|l| &l.polygon.points)
                .all(|p| p.x > Point2::from_mm(29.0, 0.0).x)
        );
    }

    #[test]
    fn a_skirt_has_loops_until_its_least_length_is_laid() {
        let cube = [square(0.0, 0.0, 20.0)];
        let made = |skirt_loops, min_skirt_length| {
            let settings = AdhesionSettings {
                skirt_loops,
                min_skirt_length,
                filament_per_mm3: per_mm3(1.75, 1.0),
                ..settings()
            };
            round(&[&cube], &[], &[], &settings, 0.2).unwrap()
        };
        let used = |loops: &[ExtrusionLoop]| -> f64 {
            // 2.405 mm³ to a mm of filament.
            (loops.iter())
                .map(|l| l.polygon.perimeter_mm() * l.flow.mm3_per_mm() / 2.405_28)
                .sum()
        };
        let one = made(1, 0.0);
        assert_eq!(one.len(), 1);
        let each = used(&one);
        assert_eq!(made(1, each * 0.9).len(), 1);
        let more = made(1, each * 2.5);
        assert_eq!(more.len(), 3);
        assert!(used(&more) >= each * 2.5 && used(&more[1..]) < each * 2.5);
        // Outermost first, and never fewer than asked for.
        assert!(more[0].polygon.perimeter_mm() > more[2].polygon.perimeter_mm());
        assert_eq!(made(4, each).len(), 4);
        // None asked for is none.
        assert!(made(0, 100.0).is_empty());
    }

    fn settings() -> AdhesionSettings {
        AdhesionSettings {
            line_width: FloatOrPercent::Value(0.45),
            initial_layer_line_width: FloatOrPercent::Value(0.5),
            ..AdhesionSettings::default()
        }
    }

    /// Extent of a loop in mm: min x, min y, max x, max y.
    fn extent(polygon: &Polygon) -> [f64; 4] {
        polygon.points.iter().fold(
            [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
            |[min_x, min_y, max_x, max_y], p| {
                let (x, y) = (unscaled(p.x), unscaled(p.y));
                [min_x.min(x), min_y.min(y), max_x.max(x), max_y.max(y)]
            },
        )
    }

    #[test]
    fn the_skirt_stands_off_the_hull_of_everything() {
        let parts = [square(0.0, 0.0, 10.0), square(30.0, 0.0, 10.0)];
        let two = AdhesionSettings {
            skirt_loops: 2,
            ..settings()
        };
        let loops = round(&[&parts], &[], &[], &two, 0.2).unwrap();
        assert_eq!(loops.len(), 2);
        let flow = two.skirt_flow(0.2).unwrap();
        assert_eq!((flow.width, loops[0].role), (0.5, Role::Skirt));
        // Outermost first; the inner loop's centre is the gap and half a
        // line from the parts, the outer one a line further.
        let inner = 2.0 + flow.spacing / 2.0;
        for (line, distance) in [(&loops[1], inner), (&loops[0], inner + flow.spacing)] {
            let [min_x, min_y, max_x, max_y] = extent(&line.polygon);
            for (found, expected) in [
                (min_x, -distance),
                (min_y, -distance),
                (max_x, 40.0 + distance),
                (max_y, 10.0 + distance),
            ] {
                assert!((found - expected).abs() < 0.11, "{found} for {expected}");
            }
            assert!(line.polygon.is_ccw());
        }
        // It starts at the front left, where the loop is nearest the point
        // the start angle gives on the circle round it: along the front, for
        // it is wider than deep. Round one part that is a corner.
        let [min_x, min_y, max_x, max_y] = extent(&loops[0].polygon);
        let start = loops[0].polygon.points[0];
        let across = (max_x + min_x) / 2.0
            - ((max_x - min_x) / 2.0).hypot((max_y - min_y) / 2.0) * 0.5f64.sqrt();
        assert!((unscaled(start.x) - across).abs() < 0.01, "{start:?}");
        assert!((unscaled(start.y) - min_y).abs() < 0.01, "{start:?}");
        let one = round(&[&parts[..1]], &[], &[], &two, 0.2).unwrap();
        let start = one[0].polygon.points[0];
        assert!(
            unscaled(start.x) < 0.0 && unscaled(start.y) < 0.0,
            "{start:?}"
        );

        let none = AdhesionSettings {
            skirt_loops: 0,
            ..settings()
        };
        assert!(round(&[&parts], &[], &[], &none, 0.2).unwrap().is_empty());
        assert!(round(&[&[]], &[], &[], &two, 0.2).unwrap().is_empty());
        assert!(two.has_skirt(0) && !two.has_skirt(1) && !none.has_skirt(0));
    }

    fn rectangle(x: f64, y: f64, width: f64, depth: f64) -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: [
                    (x, y),
                    (x + width, y),
                    (x + width, y + depth),
                    (x, y + depth),
                ]
                .map(|(x, y)| Point2::from_mm(x, y))
                .to_vec(),
            },
            holes: Vec::new(),
        }
    }

    fn outer(width: f64) -> AdhesionSettings {
        AdhesionSettings {
            brim: BrimKind::Outer,
            brim_width: width,
            ..settings()
        }
    }

    #[test]
    fn the_brim_fills_its_width_with_whole_pairs_of_lines() {
        let part = [square(0.0, 0.0, 10.0)];
        let on_bed = [Footing {
            own: None,
            outline: None,
            ears: &[],
            groups: &[],
            materials: &[],
            footprint: &part,
            height: 5.0,
        }];
        let wide = AdhesionSettings {
            brim_object_gap: 0.1,
            ..outer(3.0)
        };
        let flow = wide.brim_flow(0.2).unwrap();
        let loops = brim(&on_bed, &[], &wide, 0.2).unwrap();
        let count = 2 * (3.0 / flow.spacing / 2.0).floor() as usize;
        assert_eq!(loops.len(), count);
        assert!(loops.iter().all(|line| line.role == Role::Brim));
        // Outermost first, the innermost half a line beyond the gap.
        let reach = |line: &ExtrusionLoop| -extent(&line.polygon)[0];
        assert!(
            loops
                .windows(2)
                .all(|pair| reach(&pair[0]) > reach(&pair[1]))
        );
        let nearest = reach(loops.last().unwrap());
        assert!(
            (nearest - (0.1 + flow.spacing / 2.0)).abs() < 0.02,
            "{nearest}"
        );
        let furthest = reach(&loops[0]);
        let expected = 0.1 + (count as f64 - 0.5) * flow.spacing;
        assert!(
            (furthest - expected).abs() < 0.02,
            "{furthest} for {expected}"
        );

        // Too narrow for a pair of lines, or no brim asked for: nothing.
        assert!(brim(&on_bed, &[], &outer(0.6), 0.2).unwrap().is_empty());
        let none = AdhesionSettings {
            brim: BrimKind::None,
            ..outer(3.0)
        };
        assert!(brim(&on_bed, &[], &none, 0.2).unwrap().is_empty());

        // The skirt goes round the brim, not just the part.
        let around = round(&[&part], &loops, &[], &wide, 0.2).unwrap();
        assert!(reach(&around[0]) > furthest + 2.0);
    }

    #[test]
    fn a_brim_that_follows_the_shrunk_first_layer_lies_against_it() {
        let part = [square(0.0, 0.0, 10.0)];
        // The first layer as printed, 0.15 mm in from the footprint.
        let shrunk = [square(0.15, 0.15, 9.7)];
        let settings = AdhesionSettings {
            brim_object_gap: 0.1,
            efc_outline: true,
            ..outer(3.0)
        };
        let flow = settings.brim_flow(0.2).unwrap();
        let reach = |line: &ExtrusionLoop| -extent(&line.polygon)[0];
        let laid = |outline| {
            let on_bed = [Footing {
                own: None,
                outline,
                ears: &[],
                groups: &[],
                materials: &[],
                footprint: &part,
                height: 5.0,
            }];
            brim(&on_bed, &[], &settings, 0.2).unwrap()
        };
        let (plain, following) = (laid(None), laid(Some(&shrunk[..])));
        // As many lines, each 0.15 mm further in, the innermost half a
        // line beyond the gap from the shrunk outline.
        assert_eq!(plain.len(), following.len());
        for (a, b) in plain.iter().zip(&following) {
            assert!((reach(a) - reach(b) - 0.15).abs() < 0.02);
        }
        let nearest = reach(following.last().unwrap());
        let expected = 0.1 + flow.spacing / 2.0 - 0.15;
        assert!((nearest - expected).abs() < 0.02, "{nearest}");
        assert!(
            AdhesionSettings::from_settings(
                &Settings::from_json(r#"{"brim_use_efc_outline": "1"}"#).unwrap()
            )
            .unwrap()
            .efc_outline
        );
    }

    /// A thin tall bar beside a broad low block, as one and as two that do
    /// not touch: the bar has the brim it needs only as the second.
    #[test]
    fn an_automatic_brim_is_as_wide_as_each_group_needs() {
        let auto = AdhesionSettings {
            brim: BrimKind::Auto,
            ..outer(0.0)
        };
        let block = square(0.0, 0.0, 40.0);
        let bar = ExPolygon {
            contour: Polygon {
                points: [(60.0, 10.0), (61.0, 10.0), (61.0, 30.0), (60.0, 30.0)]
                    .map(|(x, y)| Point2::from_mm(x, y))
                    .to_vec(),
            },
            holes: Vec::new(),
        };
        let footprint = [block.clone(), bar.clone()];
        let group = |island: &ExPolygon, height| Group {
            footprint: vec![island.clone()],
            height,
            materials: Vec::new(),
        };
        let apart = [group(&block, 3.0), group(&bar, 20.0)];
        let reach = |groups| {
            let on_bed = [Footing {
                own: None,
                outline: None,
                ears: &[],
                groups,
                materials: &[],
                footprint: &footprint,
                height: 20.0,
            }];
            let loops = brim(&on_bed, &[], &auto, 0.2).unwrap();
            let left = (loops.iter()).map(|line| extent(&line.polygon)[0]);
            left.fold(f64::INFINITY, f64::min)
        };
        // Round the bar alone, by its own height and size or by the two's.
        let (together, alone) = (reach(&[]), reach(&apart));
        assert!((55.0..57.0).contains(&together), "{together}");
        assert!((47.0..50.0).contains(&alone), "{alone}");
    }

    #[test]
    fn brims_of_objects_that_meet_are_filled_as_one_only_when_combined() {
        let (first, second) = ([square(0.0, 0.0, 10.0)], [square(12.0, 0.0, 10.0)]);
        let on_bed = [&first, &second].map(|part| Footing {
            own: None,
            outline: None,
            ears: &[],
            groups: &[],
            materials: &[],
            footprint: part,
            height: 5.0,
        });
        let spanning = |loops: &[ExtrusionLoop]| {
            loops
                .iter()
                .filter(|line| {
                    let [min_x, _, max_x, _] = extent(&line.polygon);
                    min_x < 0.0 && max_x > 22.0
                })
                .count()
        };
        let apart = brim(&on_bed, &[], &outer(3.0), 0.2).unwrap();
        let combined = AdhesionSettings {
            combine: true,
            ..outer(3.0)
        };
        let together = brim(&on_bed, &[], &combined, 0.2).unwrap();
        // Combined, the outer lines go round both; apart, the first
        // object's brim goes all round it and the second's round the rest.
        assert!(spanning(&together) > 0);
        assert_eq!(spanning(&apart), 0);
        let round_first = apart.iter().filter(|line| {
            let [min_x, _, max_x, _] = extent(&line.polygon);
            min_x < 0.0 && max_x > 10.0 && max_x < 12.0
        });
        assert!(round_first.count() > 0);
        // Objects whose brims do not meet are filled the same either way.
        let far = [square(40.0, 0.0, 10.0)];
        let spread_out = [&first, &far].map(|part| Footing {
            own: None,
            outline: None,
            ears: &[],
            groups: &[],
            materials: &[],
            footprint: part,
            height: 5.0,
        });
        assert_eq!(
            brim(&spread_out, &[], &outer(3.0), 0.2).unwrap(),
            brim(&spread_out, &[], &combined, 0.2).unwrap()
        );
    }

    #[test]
    fn two_parts_close_together_share_a_brim_that_stays_off_both() {
        let parts = [square(0.0, 0.0, 10.0), square(11.0, 0.0, 10.0)];
        let on_bed = [Footing {
            own: None,
            outline: None,
            ears: &[],
            groups: &[],
            materials: &[],
            footprint: &parts,
            height: 5.0,
        }];
        let loops = brim(&on_bed, &[], &outer(3.0), 0.2).unwrap();
        // The outermost loop goes round both.
        let [min_x, _, max_x, _] = extent(&loops[0].polygon);
        assert!(min_x < -2.0 && max_x > 23.0, "{min_x} to {max_x}");
        // No loop has a corner inside either part.
        let inside = |p: &Point2| {
            let (x, y) = (unscaled(p.x), unscaled(p.y));
            y > 0.1 && y < 9.9 && ((x > 0.1 && x < 9.9) || (x > 11.1 && x < 20.9))
        };
        assert!(
            loops
                .iter()
                .all(|line| !line.polygon.points.iter().any(inside))
        );
    }

    #[test]
    fn moments_are_those_of_the_shape() {
        // A 10 x 4 rectangle away from the origin: b h^3 / 12 each way.
        let (area, centre, second) = moments(&rectangle(20.0, 30.0, 10.0, 4.0)).unwrap();
        assert!((area - 40.0).abs() < 1e-9);
        assert!((centre[0] - 25.0).abs() < 1e-9 && (centre[1] - 32.0).abs() < 1e-9);
        assert!((second[0] - 10.0 * 64.0 / 12.0).abs() < 1e-6, "{second:?}");
        assert!((second[1] - 4.0 * 1000.0 / 12.0).abs() < 1e-6, "{second:?}");
        // A square frame is the outer square less the inner one.
        let mut frame = square(0.0, 0.0, 10.0);
        let mut hole = square(3.0, 3.0, 4.0).contour;
        hole.points.reverse();
        frame.holes.push(hole);
        let (area, _, second) = moments(&frame).unwrap();
        assert!((area - 84.0).abs() < 1e-9);
        assert!((second[0] - (10_000.0 - 256.0) / 12.0).abs() < 1e-6);
    }

    #[test]
    fn an_automatic_brim_is_as_wide_as_the_object_needs() {
        let pla = AdhesionSettings {
            filament_type: "PLA".into(),
            ..settings()
        };
        let width = |footprint: &[ExPolygon], height: f64, settings: &AdhesionSettings| {
            auto_width(
                &Footing {
                    footprint,
                    height,
                    own: None,
                    outline: None,
                    ears: &[],
                    groups: &[],
                    materials: &[],
                },
                settings,
            )
        };
        // A low, wide plate holds itself down.
        assert_eq!(width(&[square(0.0, 0.0, 100.0)], 2.0, &pla), 0.0);
        // A tall thin tower tips easily: as wide as allowed, which for a
        // footprint 7 mm across is one and a half times that.
        let tower = [square(0.0, 0.0, 5.0)];
        let needed = width(&tower, 100.0, &pla);
        assert!((needed - 1.5 * 50.0_f64.sqrt()).abs() < 1e-9, "{needed}");
        // A long bar pulls at its ends as it cools: 8 mm for 200 mm of
        // PLA 30 mm tall, twice that for ABS, and twice for PETG's grip.
        let bar = [rectangle(0.0, 0.0, 200.0, 10.0)];
        let across = 200.0_f64.hypot(10.0);
        let of = |material: &str| {
            let settings = AdhesionSettings {
                filament_type: material.into(),
                ..settings()
            };
            width(&bar, 30.0, &settings)
        };
        assert!((of("PLA") - across * 8.0 / 200.0).abs() < 1e-9);
        assert!((of("ABS") - across * 8.0 / 100.0).abs() < 1e-9);
        assert!((of("PETG") - 2.0 * across * 8.0 / 200.0).abs() < 1e-9);
        // An object's own materials go before the first filament's; of
        // two the one that shrinks sooner decides, and PETG's grip.
        let made_of = |materials: &[&str]| {
            let materials: Vec<String> = materials.iter().map(|m| (*m).to_owned()).collect();
            let object = Footing {
                own: None,
                outline: None,
                ears: &[],
                groups: &[],
                materials: &materials,
                footprint: &bar,
                height: 30.0,
            };
            auto_width(&object, &pla)
        };
        assert_eq!(made_of(&[]), of("PLA"));
        assert_eq!(made_of(&["PETG"]), of("PETG"));
        assert_eq!(made_of(&["ABS", "PLA"]), of("ABS"));
        assert_eq!(
            made_of(&["ABS", "PETG"]),
            (2.0 * of("ABS")).min(18.0 * 2.0).min(18.0)
        );
        // Never more than 18 mm: 250 mm of ABS would otherwise ask for 20.
        let abs = AdhesionSettings {
            filament_type: "ABS".into(),
            ..settings()
        };
        assert_eq!(
            width(&[rectangle(0.0, 0.0, 250.0, 20.0)], 200.0, &abs),
            18.0
        );
        // The same bar half as tall needs half the brim, which is too
        // little to bother with.
        assert_eq!(width(&bar, 15.0, &pla), 0.0);

        // Loops come out for the objects that need them and not the others.
        let plate = [square(50.0, 50.0, 60.0)];
        let on_bed = [
            Footing {
                own: None,
                outline: None,
                ears: &[],
                groups: &[],
                materials: &[],
                footprint: &tower,
                height: 100.0,
            },
            Footing {
                own: None,
                outline: None,
                ears: &[],
                groups: &[],
                materials: &[],
                footprint: &plate,
                height: 2.0,
            },
        ];
        let loops = brim(&on_bed, &[], &pla, 0.2).unwrap();
        assert!(!loops.is_empty());
        // Held to the tower's own 5 mm, in whole pairs of lines.
        let reach = loops
            .iter()
            .map(|line| extent(&line.polygon)[2])
            .fold(0.0, f64::max);
        assert!(reach > 5.0 + 4.0 && reach < 5.0 + 5.0, "reaches {reach}");
    }

    #[test]
    fn a_slight_island_of_a_tall_object_gets_a_brim_anyway() {
        let spacing = 0.5;
        let sliver = rectangle(0.0, 0.0, 30.0, 1.0);
        // No brim by the rule of thumb, but tall and barely holding on.
        assert_eq!(island_width(&sliver, 0.0, 20.0, true, spacing), 5.0);
        assert_eq!(island_width(&sliver, 0.0, 8.0, true, spacing), 0.0);
        assert_eq!(
            island_width(&square(0.0, 0.0, 30.0), 0.0, 20.0, true, spacing),
            0.0
        );
        // A set width is only rounded to pairs of lines.
        assert_eq!(island_width(&sliver, 3.4, 20.0, false, spacing), 3.0);
        // And a width of whole pairs is not rounded again, to a pair less.
        for (width, spacing) in [0.432_079_6, 0.457_079_6, 0.457_079_63]
            .into_iter()
            .flat_map(|spacing| (1..40).map(move |pairs| (f64::from(pairs) * 2.0, spacing)))
        {
            let whole = width * spacing;
            let settled = island_width(&sliver, whole + 0.01, 20.0, false, spacing);
            assert!((settled - whole).abs() < 1e-9, "{settled} {whole}");
        }
    }

    #[test]
    fn settings_say_what_is_not_done() {
        let read = |json: &str| {
            AdhesionSettings::from_settings(&Settings::from_json(json).unwrap()).unwrap()
        };
        assert_eq!(read("{}"), AdhesionSettings::default());
        let outer = read(
            r#"{"skirt_loops": "2", "skirt_distance": "3", "skirt_height": "2", "brim_type": "outer_only",
                "brim_width": "5", "brim_object_gap": "0.1", "nozzle_diameter": ["0.4", "0.4"],
                "initial_layer_line_width": "0.5", "filament_type": ["PETG", "PLA"],
                "outer_wall_speed": "200", "sparse_infill_speed": ["300"]}"#,
        );
        assert_eq!((outer.skirt_loops, outer.skirt_distance), (2, 3.0));
        assert_eq!(
            (outer.brim, outer.brim_width, outer.brim_object_gap),
            (BrimKind::Outer, 5.0, 0.1)
        );
        assert_eq!(
            (outer.filament_type.as_str(), outer.max_speed),
            ("PETG", 300.0)
        );
        assert!(outer.has_skirt(1) && !outer.has_skirt(2));
        assert!(outer.unsupported.is_empty());

        let auto =
            read(r#"{"brim_type": "auto_brim", "brim_width": "5", "draft_shield": "enabled"}"#);
        assert_eq!((auto.brim, auto.unsupported.len()), (BrimKind::Auto, 0));
        // A shield goes on to the top; "limited", from older projects, is
        // none, and there is none without a loop.
        assert!(auto.shield && auto.has_skirt(500) && auto.skirt_layers(500) == 500);
        let limited = read(r#"{"draft_shield": "limited"}"#);
        assert!(!limited.shield && !limited.has_skirt(1) && limited.skirt_layers(500) == 1);
        let bare = read(r#"{"draft_shield": "enabled", "skirt_loops": "0"}"#);
        assert!(!bare.has_skirt(0) && bare.skirt_layers(500) == 1);
        assert_eq!(read(r#"{"brim_type": "no_brim"}"#).brim, BrimKind::None);
        for (name, kind) in [
            ("inner_only", BrimKind::Inner),
            ("outer_and_inner", BrimKind::OuterAndInner),
            ("brim_ears", BrimKind::Ears),
            ("painted", BrimKind::Painted),
        ] {
            let found = read(&format!(
                r#"{{"brim_type": "{name}", "brim_width": "5", "brim_ears_max_angle": "100",
                    "brim_ears_detection_length": "0.5", "brim_ears_outer_only": "1"}}"#
            ));
            assert_eq!((found.brim, found.unsupported.len()), (kind, 0));
            assert!(found.ears_outer_only);
            assert_eq!(
                (found.corners.max_angle, found.corners.detection_length),
                (100.0, 0.5)
            );
        }
        let other = read(r#"{"brim_type": "raft"}"#);
        assert_eq!((other.brim, other.unsupported.len()), (BrimKind::None, 1));
    }

    #[test]
    fn each_parts_brim_is_laid_whole_before_the_next() {
        // Two squares too far apart for their brims to meet.
        let (left, right) = ([square(0.0, 0.0, 20.0)], [square(60.0, 0.0, 20.0)]);
        let on_bed = [
            Footing {
                own: None,
                outline: None,
                ears: &[],
                groups: &[],
                materials: &[],
                footprint: &left,
                height: 10.0,
            },
            Footing {
                own: None,
                outline: None,
                ears: &[],
                groups: &[],
                materials: &[],
                footprint: &right,
                height: 10.0,
            },
        ];
        let settings = AdhesionSettings {
            brim: BrimKind::Outer,
            brim_width: 5.0,
            ..AdhesionSettings::default()
        };
        let loops = brim(&on_bed, &[], &settings, 0.2).unwrap();
        let sides: Vec<bool> = loops
            .iter()
            .map(|line| unscaled(line.polygon.points[0].x) > 40.0)
            .collect();
        assert!(sides.len() >= 4 && sides.contains(&true) && sides.contains(&false));
        // One change of side in all: every loop of one, then of the other.
        assert_eq!(
            sides.windows(2).filter(|pair| pair[0] != pair[1]).count(),
            1
        );
        // And each part's loops still work in from the outside.
        let own: Vec<f64> = loops
            .iter()
            .zip(&sides)
            .filter(|(line, side)| !**side && !line.is_hole)
            .map(|(line, _)| line.length_mm())
            .collect();
        assert!(own.windows(2).all(|pair| pair[0] > pair[1]));
    }

    #[test]
    fn brim_and_skirt_give_way_to_what_else_is_on_the_bed() {
        let part = [square(0.0, 0.0, 20.0)];
        let on_bed = [Footing {
            own: None,
            outline: None,
            ears: &[],
            groups: &[],
            materials: &[],
            footprint: &part,
            height: 10.0,
        }];
        let settings = AdhesionSettings {
            brim: BrimKind::Outer,
            brim_width: 5.0,
            skirt_loops: 1,
            skirt_distance: 2.0,
            ..AdhesionSettings::default()
        };
        // A tower whose ground reaches into where the brim would be.
        let tower = [square(22.0, 5.0, 10.0)];
        let free = brim(&on_bed, &[], &settings, 0.2).unwrap();
        let clear = brim(&on_bed, &tower, &settings, 0.2).unwrap();
        // How many points along the lines, a quarter of a millimetre
        // apart, lie on the tower's ground.
        let reach = |loops: &[ExtrusionLoop]| {
            let mut inside = 0;
            for line in loops {
                let points = &line.polygon.points;
                for (index, from) in points.iter().enumerate() {
                    let to = points[(index + 1) % points.len()];
                    let (ax, ay) = (unscaled(from.x), unscaled(from.y));
                    let (bx, by) = (unscaled(to.x), unscaled(to.y));
                    let steps = ((bx - ax).hypot(by - ay) / 0.25).ceil().max(1.0) as usize;
                    for step in 0..steps {
                        let along = step as f64 / steps as f64;
                        let (x, y) = (ax + (bx - ax) * along, ay + (by - ay) * along);
                        if x > 22.01 && x < 31.99 && y > 5.01 && y < 14.99 {
                            inside += 1;
                        }
                    }
                }
            }
            inside
        };
        assert!(reach(&free) > 0, "the brim would cross the tower's ground");
        assert_eq!(reach(&clear), 0, "no brim point lies on the tower's ground");
        assert!(!clear.is_empty());

        // The skirt goes round the tower as well as the part.
        let corners: Vec<Point2> = tower[0].contour.points.clone();
        let around = round(&[&part], &clear, &corners, &settings, 0.2).unwrap();
        let furthest = around[0]
            .polygon
            .points
            .iter()
            .map(|point| unscaled(point.x))
            .fold(f64::MIN, f64::max);
        assert!(
            furthest > 32.0 + 2.0,
            "skirt reaches {furthest}, beyond the tower"
        );
    }

    /// A 30 mm square with a 14 mm square hole in its middle.
    fn frame() -> ExPolygon {
        let mut frame = square(0.0, 0.0, 30.0);
        let mut hole = square(8.0, 8.0, 14.0).contour;
        hole.points.reverse();
        frame.holes.push(hole);
        frame
    }

    fn laid(part: &[ExPolygon], ears: &[Ear], settings: &AdhesionSettings) -> Vec<ExtrusionLoop> {
        let on_bed = [Footing {
            own: None,
            outline: None,
            ears,
            groups: &[],
            materials: &[],
            footprint: part,
            height: 5.0,
        }];
        brim(&on_bed, &[], settings, 0.2).unwrap()
    }

    /// Whether a point lies in the frame's hole, `by` or more from its edge.
    fn in_hole(point: &Point2, by: f64) -> bool {
        [point.x, point.y]
            .map(unscaled)
            .iter()
            .all(|at| *at > 8.0 + by && *at < 22.0 - by)
    }

    #[test]
    fn a_brim_goes_in_the_holes_where_it_is_asked_to() {
        let part = [frame()];
        let kind = |brim: BrimKind| AdhesionSettings {
            brim_object_gap: 0.1,
            brim,
            ..outer(3.0)
        };
        let inside = |line: &ExtrusionLoop| {
            let points = &line.polygon.points;
            let held = points.iter().filter(|point| in_hole(point, 0.0)).count();
            assert!(held == 0 || held == points.len());
            held > 0
        };
        let count = |brim: BrimKind| {
            let loops = laid(&part, &[], &kind(brim));
            let within = loops.iter().filter(|line| inside(line)).count();
            (loops.len() - within, within)
        };
        let lines = 2 * (3.0 / settings().brim_flow(0.2).unwrap().spacing / 2.0).floor() as usize;
        assert_eq!(count(BrimKind::Outer), (lines, 0));
        assert_eq!(count(BrimKind::Inner), (0, lines));
        assert_eq!(count(BrimKind::OuterAndInner), (lines, lines));

        // The outermost line in the hole is the gap and half a line off
        // its edge, and none reaches further in than the width.
        let loops = laid(&part, &[], &kind(BrimKind::Inner));
        let half = loops[0].flow.spacing / 2.0;
        let near = (loops.iter())
            .map(|line| extent(&line.polygon)[0])
            .fold(f64::MAX, f64::min);
        assert!((near - (8.1 + half)).abs() < 0.02, "{near}");
        let deep = (loops.iter())
            .map(|line| extent(&line.polygon)[0])
            .fold(f64::MIN, f64::max);
        assert!(deep < 8.1 + 3.0, "{deep}");
    }

    #[test]
    fn a_part_standing_in_anothers_hole_has_its_brim_too() {
        // A 4 mm peg in the frame's hole.
        let part = [frame(), square(13.0, 13.0, 4.0)];
        let loops = laid(&part, &[], &outer(2.0));
        let round_peg = (loops.iter())
            .filter(|line| (line.polygon.points.iter()).all(|point| in_hole(point, 0.0)));
        assert!(round_peg.count() >= 4);
        // A wide one stops a line short of the hole's edge.
        let loops = laid(&part, &[], &outer(8.0));
        let spacing = loops[0].flow.spacing;
        for point in loops.iter().flat_map(|line| &line.polygon.points) {
            let outside = [point.x, point.y]
                .map(unscaled)
                .iter()
                .any(|at| *at < 0.0 || *at > 30.0);
            assert!(outside || in_hole(point, 1.4 * spacing), "{point:?}");
        }
    }

    #[test]
    fn ears_sit_at_sharp_corners_alone() {
        let ears = AdhesionSettings {
            brim: BrimKind::Ears,
            ..outer(5.0)
        };
        // A square's four corners; its hole's are the part's hollows.
        let loops = laid(&[frame()], &[], &ears);
        let spacing = loops[0].flow.spacing;
        let width = (5.0 / spacing / 2.0).floor() * spacing * 2.0;
        let mut at = std::collections::BTreeSet::new();
        for point in loops.iter().flat_map(|line| &line.polygon.points) {
            let corner = [point.x, point.y].map(|at| if unscaled(at) < 15.0 { 0 } else { 30 });
            let far = (unscaled(point.x) - f64::from(corner[0]))
                .hypot(unscaled(point.y) - f64::from(corner[1]));
            assert!(far < width - spacing, "{far} mm from a corner");
            at.insert(corner);
        }
        assert_eq!(at.len(), 4);
        // No corner of a square is under 80 degrees, and a round part of
        // small steps has none.
        let sharper = AdhesionSettings {
            corners: Corners {
                max_angle: 80.0,
                ..ears.corners
            },
            ..ears.clone()
        };
        assert!(laid(&[frame()], &[], &sharper).is_empty());
        let round = ears::pad(&Ear {
            at: Point2::from_mm(0.0, 0.0),
            radius: 40.0,
        });
        let plain = AdhesionSettings {
            corners: Corners {
                detection_length: 0.0,
                ..ears.corners
            },
            ..ears.clone()
        };
        assert!(laid(&[round], &[], &plain).is_empty());

        // A corner of the part that points into a hole has one, unless
        // they are kept outside.
        let mut notched = square(0.0, 0.0, 60.0);
        let mut hole = Polygon {
            points: [
                (10.0, 10.0),
                (50.0, 10.0),
                (50.0, 50.0),
                (30.0, 20.0),
                (10.0, 50.0),
            ]
            .map(|(x, y)| Point2::from_mm(x, y))
            .to_vec(),
        };
        hole.points.reverse();
        notched.holes.push(hole);
        let within = |settings: &AdhesionSettings| {
            laid(std::slice::from_ref(&notched), &[], settings)
                .iter()
                .filter(|line| {
                    let [min_x, min_y, max_x, max_y] = extent(&line.polygon);
                    min_x > 10.0 && min_y > 10.0 && max_x < 50.0 && max_y < 50.0
                })
                .count()
        };
        assert!(within(&ears) > 0);
        let outside = AdhesionSettings {
            ears_outer_only: true,
            ..ears
        };
        assert_eq!(within(&outside), 0);
    }

    #[test]
    fn ears_put_by_hand_are_laid_where_they_are_put() {
        let painted = AdhesionSettings {
            brim: BrimKind::Painted,
            // Their size is their own, whatever the brim's width.
            ..outer(0.0)
        };
        let ear = |x, y| Ear {
            at: Point2::from_mm(x, y),
            radius: 4.0,
        };
        let (edge, hole) = (ear(0.0, 15.0), ear(8.0, 15.0));
        assert!(laid(&[frame()], &[], &painted).is_empty());
        let loops = laid(&[frame()], &[edge, hole], &painted);
        let (within, outside): (Vec<_>, Vec<_>) = (loops.iter())
            .partition(|line| (line.polygon.points.iter()).all(|point| in_hole(point, 0.0)));
        assert!(!within.is_empty() && !outside.is_empty());
        for line in &outside {
            let [min_x, _, max_x, _] = extent(&line.polygon);
            assert!(min_x > -4.0 && max_x < 0.0);
        }
        let outer_only = AdhesionSettings {
            ears_outer_only: true,
            ..painted.clone()
        };
        assert_eq!(
            laid(&[frame()], &[edge, hole], &outer_only).len(),
            outside.len()
        );
        // One put beside every part holds nothing down.
        assert!(laid(&[frame()], &[ear(-20.0, 15.0)], &painted).is_empty());
    }

    #[test]
    fn a_skirt_stands_on_itself_as_it_goes_up() {
        let part = [square(0.0, 0.0, 10.0)];
        let shield = AdhesionSettings {
            skirt_loops: 2,
            shield: true,
            ..settings()
        };
        let first = round(&[&part], &[], &[], &shield, 0.28).unwrap();
        let above = skirt_above(&first, &shield, 0.12).unwrap();
        assert_eq!(above.len(), 2);
        for (low, high) in first.iter().zip(&above) {
            assert_eq!(low.polygon, high.polygon);
            assert_eq!((high.flow.width, high.flow.height), (low.flow.width, 0.12));
            assert!(high.flow.mm3_per_mm() < low.flow.mm3_per_mm());
        }
        let single = AdhesionSettings {
            single_loop_above_first: true,
            ..shield
        };
        let above = skirt_above(&first, &single, 0.2).unwrap();
        assert_eq!(above.len(), 1);
        assert_eq!(above[0].polygon, first[1].polygon);
    }

    #[test]
    fn a_skirt_keeps_its_gap_from_the_edge_of_the_brim() {
        let part = [square(0.0, 0.0, 10.0)];
        let settings = AdhesionSettings {
            skirt_distance: 2.0,
            ..outer(4.0)
        };
        let brim = laid(&part, &[], &settings);
        let round = round(&[&part], &brim, &[], &settings, 0.2).unwrap();
        let left = |line: &ExtrusionLoop| extent(&line.polygon)[0];
        let apart = brim.iter().map(left).fold(f64::MAX, f64::min) - left(&round[0]);
        let halves = (brim[0].flow.spacing + round[0].flow.spacing) / 2.0;
        assert!((apart - (2.0 + halves)).abs() < 0.06, "{apart}");
    }

    #[test]
    fn an_ear_on_the_shrunk_first_layer_stays_with_its_own_island() {
        // An ear 0.1 mm inside the left one's edge: the right one is nearer
        // than what is left of its own, and it is not to go there.
        let modelled = [square(0.0, 0.0, 10.0), square(11.0, 0.0, 10.0)];
        let shrunk = [square(3.0, 3.0, 4.0), square(11.0, 0.0, 10.0)];
        let ear = Point2::from_mm(9.9, 5.0);
        let on = ears::on_outline(&shrunk, &modelled, ear).unwrap();
        assert_eq!(on, Point2::from_mm(7.0, 5.0));
    }
}
