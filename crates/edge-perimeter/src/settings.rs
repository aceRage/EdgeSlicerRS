use edge_config::{ConfigError, FloatOrPercent, Settings};
use edge_extrusion::{Feature, Flow, FlowError, LineWidths};
use edge_fuzzy::{FuzzyConfig, FuzzyMode, FuzzyType, NoiseType};
use edge_geom::{Coord, scaled};

use crate::Params;

/// The settings walls depend on, read once per print. Defaults are the
/// reference's (PrintConfig.cpp).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WallSettings {
    pub wall_loops: usize,
    /// Line widths: zero means "not set", a percentage is of the nozzle diameter.
    pub outer_wall_line_width: FloatOrPercent,
    pub inner_wall_line_width: FloatOrPercent,
    pub internal_solid_infill_line_width: FloatOrPercent,
    /// Used wherever a more specific width is not set.
    pub line_width: FloatOrPercent,
    /// Replaces every width on the first layer when set.
    pub initial_layer_line_width: FloatOrPercent,
    /// In mm: what the first layer's fill takes in its place; 0 for the same
    /// (`edge_extrusion::initial_layer_infill_line_width`).
    pub initial_layer_infill_line_width: f64,
    pub nozzle_diameter: f64,
    /// Each feature's widths and nozzle, where they print from nozzles of
    /// two sizes; `nozzle_diameter` is then the inner walls'.
    pub by_feature: Option<edge_extrusion::FeatureLines>,
    /// The smallest nozzle on the printer, whichever lays the walls: what
    /// `arachne`'s percentages are of (`min_physical_nozzle_diameter`).
    pub smallest_nozzle: f64,
    pub infill_wall_overlap_percent: f64,
    /// The same on the first layer and the last, where the fill is a
    /// bottom or a top surface (`top_bottom_infill_wall_overlap`).
    pub top_bottom_infill_wall_overlap_percent: f64,
    /// Outline detail in mm below which vertices are dropped.
    pub resolution: f64,
    pub enable_arc_fitting: bool,
    /// Print the object's last layer with a single wall.
    pub only_one_wall_top: bool,
    /// Print the first layer with a single wall.
    pub only_one_wall_first_layer: bool,
    /// A bottom surface above the first layer keeps only its outer wall.
    pub only_one_wall_bottom: bool,
    /// Whether top fill is grown under the walls beside it
    /// (`top_surface_expansion`, where a top surface has any fill): the
    /// inner walls over a top surface are then cut away, and otherwise go
    /// round it (PerimeterGenerator.cpp `top_fill_replaces_inner_walls`).
    pub top_fill_grows: bool,
    /// How many layers of raft the object stands on: none of its layers is
    /// then on the bed, and those told apart by turns (an extra wall,
    /// overhangs reversed) are counted from the raft's first, as in the
    /// reference (`Layer::id`). Set by whoever plans the raft.
    pub raft_layers: usize,
    /// A top surface narrower than this keeps all its walls, in mm or as
    /// a share of the inner wall's width.
    pub min_width_top_surface: FloatOrPercent,
    /// The sparse infill's line width; zero is the nozzle's own.
    pub sparse_infill_line_width: FloatOrPercent,
    /// The one-wall options only apply where there is a solid shell behind
    /// the wall, as in the reference.
    pub top_shell_layers: usize,
    pub bottom_shell_layers: usize,
    /// Gaps between walls are filled when this speed, in mm/s, is above
    /// zero; the reference has no other switch for it.
    pub gap_infill_speed: f64,
    /// Gap lines shorter than this many mm are left out.
    pub filter_out_gap_fill: f64,
    /// Set where walls are of changing width (`wall_generator` at
    /// `arachne`, which is the reference's default); none for `classic`.
    pub arachne: Option<ArachneSettings>,
    /// The outer wall keeps its full width clear of the wall behind it
    /// (`precise_outer_wall`). Only with inner walls laid first, as in
    /// the reference; false otherwise, whatever was asked.
    pub precise_outer_wall: bool,
    /// Walls are checked against the layer below (`detect_overhang_wall`).
    pub detect_overhang_wall: bool,
    /// Fill that hangs over air and cannot be bridged gets walls of its
    /// own (`extra_perimeters_on_overhangs`).
    pub extra_perimeters_on_overhangs: bool,
    /// How much plastic a line over air gets, and whether as a round
    /// thread: what the walls over overhangs are laid with.
    pub bridge_flow: f64,
    pub thick_bridges: bool,
    /// The width set for everything laid as a bridge, in mm
    /// (`bridge_line_width`); none leaves a wall over air as wide as the
    /// inner walls.
    pub bridge_line_width: Option<f64>,
    pub fuzzy: FuzzySettings,
    /// Every other layer has one wall more, which ties the sparse fill
    /// to the walls (`alternate_extra_wall`). False where there is no
    /// sparse fill to tie, whatever was asked, as in the reference.
    pub alternate_extra_wall: bool,
    /// Parts too thin for two walls get one line (`detect_thin_wall`).
    pub detect_thin_wall: bool,
    /// Parts thinner than a wall get a line thinner than the narrowest
    /// one there is otherwise (`fine_detail`); none where it is off.
    pub fine_detail: Option<FineDetail>,
    /// Whether there is sparse fill (`sparse_infill_density` over 0):
    /// without it, no gap inside the innermost wall is filled.
    pub sparse_infill: bool,
    /// On every other layer walls over a steep overhang are laid the
    /// other way round (`overhang_reverse`), where the way round is not
    /// set outright (`wall_direction` at `auto`): none otherwise.
    pub overhang_reverse: Option<crate::OverhangReverse>,
    /// Set where a hole that narrows on the way up is bridged without
    /// walls on the first layer of its narrow part
    /// (`counterbore_hole_bridging`).
    pub counterbore: Option<crate::Counterbore>,
}

/// Fuzzy skin as the settings ask for it (`fuzzy_skin` and the settings
/// that tune it), lengths in mm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FuzzySettings {
    pub kind: FuzzyType,
    pub thickness: f64,
    pub point_distance: f64,
    pub first_layer: bool,
    pub noise: NoiseType,
    pub scale: f64,
    pub octaves: i32,
    pub persistence: f64,
    pub mode: FuzzyMode,
    pub ripples_per_layer: i32,
    /// A percentage of a ripple.
    pub ripple_offset: f64,
    pub layers_between_ripple_offset: i32,
    /// Walls that hang over air are left smooth.
    pub skip_overhangs: bool,
}

impl Default for FuzzySettings {
    fn default() -> Self {
        Self {
            kind: FuzzyType::None,
            thickness: 0.2,
            point_distance: 0.3,
            first_layer: false,
            noise: NoiseType::Classic,
            scale: 1.0,
            octaves: 4,
            persistence: 0.5,
            mode: FuzzyMode::Displacement,
            ripples_per_layer: 15,
            ripple_offset: 50.0,
            layers_between_ripple_offset: 1,
            skip_overhangs: false,
        }
    }
}

impl FuzzySettings {
    /// What the fuzzing is done to on layer `index`, as the reference
    /// builds it (`group_region_by_fuzzify`, FuzzySkin.cpp).
    pub fn config(&self, index: usize) -> FuzzyConfig {
        FuzzyConfig {
            kind: self.kind,
            // Cut short as `scaled<coord_t>` cuts them.
            thickness: (self.thickness / 1e-6) as Coord,
            point_distance: (self.point_distance / 1e-6) as Coord,
            first_layer: self.first_layer,
            noise: self.noise,
            scale: self.scale,
            octaves: self.octaves,
            persistence: self.persistence,
            mode: self.mode,
            ripples_per_layer: self.ripples_per_layer,
            ripple_offset: self.ripple_offset,
            layers_between_ripple_offset: self.layers_between_ripple_offset,
            layer_id: index as i32,
            skip_overhangs: self.skip_overhangs,
        }
    }
}

/// How thin a line, and how thin a part, `fine_detail` goes down to, in
/// percent of the nozzle; 0 leaves the usual limit (FineDetail.hpp
/// `Floors`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FineDetail {
    pub line_percent: f64,
    pub feature_percent: f64,
}

impl FineDetail {
    /// What the settings ask for: a named level means the same whatever
    /// the two raw values say, which only `custom` reads (FineDetail.cpp
    /// `floors`).
    pub fn from_settings(settings: &Settings) -> Result<Option<Self>, ConfigError> {
        let level = |line_percent: f64, feature_percent: f64| Self {
            line_percent,
            feature_percent,
        };
        let percent = |key: &str, default: f64| -> Result<f64, ConfigError> {
            Ok(match settings.float_or_percent(key)? {
                Some(FloatOrPercent::Percent(percent) | FloatOrPercent::Value(percent)) => {
                    percent.max(0.0)
                }
                None => default,
            })
        };
        // Read whatever the level, so that a bad one is never passed over.
        let custom = level(
            percent("thin_feature_line_width", 60.0)?,
            percent("thin_feature_min_size", 0.0)?,
        );
        Ok(match settings.text("fine_detail") {
            None | Some("off") => None,
            Some("balanced") => Some(level(60.0, 0.0)),
            Some("fine_text") => Some(level(45.0, 15.0)),
            Some("custom") => Some(custom),
            Some(other) => {
                return Err(ConfigError::BadValue {
                    key: "fine_detail".into(),
                    found: other.to_owned(),
                    expected: "off, balanced, fine_text or custom",
                });
            }
        })
    }
}

/// What `wall_generator = arachne` is tuned by. The percentages are of
/// the smallest nozzle's diameter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArachneSettings {
    pub min_bead_width_percent: f64,
    pub initial_layer_min_bead_width_percent: f64,
    pub min_feature_size_percent: f64,
    /// Where one line is made two, and where one is added between two; 0
    /// for `min_bead_width_percent`.
    pub min_odd_wall_line_width_percent: f64,
    pub min_even_wall_line_width_percent: f64,
    pub min_length_factor: f64,
    pub wall_transition_length_percent: f64,
    /// In degrees.
    pub wall_transition_angle: f64,
    pub wall_transition_filter_deviation_percent: f64,
    pub wall_distribution_count: i32,
    /// In mm.
    pub wall_maximum_resolution: f64,
    pub wall_maximum_deviation: f64,
}

impl Default for ArachneSettings {
    fn default() -> Self {
        Self {
            min_bead_width_percent: 85.0,
            initial_layer_min_bead_width_percent: 85.0,
            min_feature_size_percent: 25.0,
            min_odd_wall_line_width_percent: 0.0,
            min_even_wall_line_width_percent: 0.0,
            min_length_factor: 0.5,
            wall_transition_length_percent: 100.0,
            wall_transition_angle: 10.0,
            wall_transition_filter_deviation_percent: 25.0,
            wall_distribution_count: 1,
            wall_maximum_resolution: 0.5,
            wall_maximum_deviation: 0.025,
        }
    }
}

impl Default for WallSettings {
    fn default() -> Self {
        let unset = FloatOrPercent::Value(0.0);
        Self {
            wall_loops: 2,
            outer_wall_line_width: unset,
            inner_wall_line_width: unset,
            internal_solid_infill_line_width: unset,
            line_width: unset,
            initial_layer_line_width: unset,
            initial_layer_infill_line_width: 0.0,
            nozzle_diameter: 0.4,
            by_feature: None,
            smallest_nozzle: 0.4,
            infill_wall_overlap_percent: 15.0,
            top_bottom_infill_wall_overlap_percent: 25.0,
            resolution: 0.01,
            enable_arc_fitting: false,
            only_one_wall_top: false,
            only_one_wall_first_layer: false,
            only_one_wall_bottom: false,
            top_fill_grows: false,
            raft_layers: 0,
            min_width_top_surface: FloatOrPercent::Percent(300.0),
            sparse_infill_line_width: FloatOrPercent::Value(0.0),
            top_shell_layers: 4,
            bottom_shell_layers: 3,
            gap_infill_speed: 30.0,
            filter_out_gap_fill: 0.0,
            arachne: Some(ArachneSettings::default()),
            precise_outer_wall: false,
            detect_overhang_wall: true,
            extra_perimeters_on_overhangs: false,
            bridge_flow: 1.0,
            thick_bridges: false,
            bridge_line_width: None,
            fuzzy: FuzzySettings::default(),
            alternate_extra_wall: false,
            detect_thin_wall: false,
            fine_detail: None,
            sparse_infill: true,
            overhang_reverse: None,
            counterbore: None,
        }
    }
}

impl WallSettings {
    /// Reads what is present; anything absent keeps its default. Lists are
    /// per extruder and the first extruder's entry is used.
    pub fn from_settings(settings: &Settings) -> Result<Self, ConfigError> {
        let defaults = Self::default();
        let width = |key: &str, default| {
            settings
                .float_or_percent(key)
                .map(|found| found.unwrap_or(default))
        };
        let overlap = match settings.float_or_percent("infill_wall_overlap")? {
            // The setting is a percentage whether or not the sign is written.
            Some(FloatOrPercent::Percent(percent) | FloatOrPercent::Value(percent)) => percent,
            None => defaults.infill_wall_overlap_percent,
        };
        let outside_overlap = match settings.float_or_percent("top_bottom_infill_wall_overlap")? {
            Some(FloatOrPercent::Percent(percent) | FloatOrPercent::Value(percent)) => percent,
            None => defaults.top_bottom_infill_wall_overlap_percent,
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
        // A percentage whether or not the sign is written.
        let percent = |key: &str, default: f64| -> Result<f64, ConfigError> {
            Ok(match settings.float_or_percent(key)? {
                Some(FloatOrPercent::Percent(percent) | FloatOrPercent::Value(percent)) => percent,
                None => default,
            })
        };
        let number = |key: &str, default: f64| -> Result<f64, ConfigError> {
            Ok(settings.float(key)?.unwrap_or(default))
        };
        let fine_detail = FineDetail::from_settings(settings)?;
        let arachne = match settings.text("wall_generator") {
            Some("classic") => None,
            Some("arachne") | None => {
                let defaults = ArachneSettings::default();
                Some(ArachneSettings {
                    min_bead_width_percent: percent(
                        "min_bead_width",
                        defaults.min_bead_width_percent,
                    )?,
                    initial_layer_min_bead_width_percent: percent(
                        "initial_layer_min_bead_width",
                        defaults.initial_layer_min_bead_width_percent,
                    )?,
                    min_feature_size_percent: percent(
                        "min_feature_size",
                        defaults.min_feature_size_percent,
                    )?,
                    min_odd_wall_line_width_percent: percent(
                        "min_odd_wall_line_width",
                        defaults.min_odd_wall_line_width_percent,
                    )?,
                    min_even_wall_line_width_percent: percent(
                        "min_even_wall_line_width",
                        defaults.min_even_wall_line_width_percent,
                    )?,
                    min_length_factor: number("min_length_factor", defaults.min_length_factor)?,
                    wall_transition_length_percent: percent(
                        "wall_transition_length",
                        defaults.wall_transition_length_percent,
                    )?,
                    wall_transition_angle: number(
                        "wall_transition_angle",
                        defaults.wall_transition_angle,
                    )?,
                    wall_transition_filter_deviation_percent: percent(
                        "wall_transition_filter_deviation",
                        defaults.wall_transition_filter_deviation_percent,
                    )?,
                    wall_distribution_count: settings
                        .integer("wall_distribution_count")?
                        .map_or(defaults.wall_distribution_count, |count| count as i32),
                    wall_maximum_resolution: number(
                        "wall_maximum_resolution",
                        defaults.wall_maximum_resolution,
                    )?,
                    wall_maximum_deviation: number(
                        "wall_maximum_deviation",
                        defaults.wall_maximum_deviation,
                    )?,
                })
            }
            Some(other) => {
                return Err(ConfigError::BadValue {
                    key: "wall_generator".into(),
                    found: other.to_owned(),
                    expected: "classic or arachne",
                });
            }
        };
        let flag = |key: &str, default: bool| -> Result<bool, ConfigError> {
            Ok(settings.flag(key)?.unwrap_or(default))
        };
        // PerimeterGenerator.cpp: "ignore precise_outer_wall if
        // wall_sequence is not InnerOuter".
        let inner_first = matches!(
            settings.text("wall_sequence"),
            None | Some("inner wall/outer wall")
        );
        // One of a setting's named values.
        fn named<T>(
            settings: &Settings,
            key: &str,
            default: T,
            read: fn(&str) -> Option<T>,
            expected: &'static str,
        ) -> Result<T, ConfigError> {
            match settings.text(key) {
                None => Ok(default),
                Some(text) => read(text).ok_or_else(|| ConfigError::BadValue {
                    key: key.into(),
                    found: text.to_owned(),
                    expected,
                }),
            }
        }
        let whole = |key: &str, default: i32| -> Result<i32, ConfigError> {
            Ok(settings.integer(key)?.map_or(default, |found| found as i32))
        };
        let unfuzzed = FuzzySettings::default();
        let fuzzy = FuzzySettings {
            kind: named(
                settings,
                "fuzzy_skin",
                unfuzzed.kind,
                FuzzyType::from_text,
                "none, external, hole, all, allwalls or disabled_fuzzy",
            )?,
            thickness: number("fuzzy_skin_thickness", unfuzzed.thickness)?,
            point_distance: number("fuzzy_skin_point_distance", unfuzzed.point_distance)?,
            first_layer: flag("fuzzy_skin_first_layer", unfuzzed.first_layer)?,
            noise: named(
                settings,
                "fuzzy_skin_noise_type",
                unfuzzed.noise,
                NoiseType::from_text,
                "classic, perlin, billow, ridgedmulti, voronoi or ripple",
            )?,
            scale: number("fuzzy_skin_scale", unfuzzed.scale)?,
            octaves: whole("fuzzy_skin_octaves", unfuzzed.octaves)?,
            persistence: number("fuzzy_skin_persistence", unfuzzed.persistence)?,
            mode: named(
                settings,
                "fuzzy_skin_mode",
                unfuzzed.mode,
                FuzzyMode::from_text,
                "displacement, extrusion or combined",
            )?,
            ripples_per_layer: whole("fuzzy_skin_ripples_per_layer", unfuzzed.ripples_per_layer)?,
            ripple_offset: percent("fuzzy_skin_ripple_offset", unfuzzed.ripple_offset)?,
            layers_between_ripple_offset: whole(
                "fuzzy_skin_layers_between_ripple_offset",
                unfuzzed.layers_between_ripple_offset,
            )?,
            skip_overhangs: flag("fuzzy_skin_skip_overhangs", unfuzzed.skip_overhangs)?,
        };
        // What the reference's limits keep out and its code cannot take:
        // a point distance of nothing never gets along a wall.
        if let Err(error) = fuzzy.config(1).validate() {
            let (key, expected) = match error {
                edge_fuzzy::Error::PointDistance(_) => {
                    ("fuzzy_skin_point_distance", "more than zero")
                }
                edge_fuzzy::Error::Octaves(_) => ("fuzzy_skin_octaves", "1 to 30"),
                _ => ("fuzzy_skin_scale", "a number other than zero"),
            };
            return Err(ConfigError::BadValue {
                key: key.into(),
                found: error.to_string(),
                expected,
            });
        }
        // `counterbore_hole_bridging`, and what the reference reads with
        // it where it bridges such a hole (PerimeterGenerator.cpp
        // `process_no_bridge` and `printable_slices`).
        let counterbore = match settings.text("counterbore_hole_bridging") {
            None | Some("none") => None,
            Some(value) => {
                let mode = match value {
                    "partiallybridge" => crate::CounterboreMode::Partial,
                    "sacrificiallayer" => crate::CounterboreMode::Sacrificial,
                    other => {
                        return Err(ConfigError::BadValue {
                            key: "counterbore_hole_bridging".into(),
                            found: other.to_owned(),
                            expected: "none, partiallybridge or sacrificiallayer",
                        });
                    }
                };
                let angle = number("bridge_angle", 0.0)?;
                let relative = flag("relative_bridge_angle", false)?;
                let nozzles = settings.floats("nozzle_diameter")?;
                let smallest = (nozzles.into_iter().flatten().flatten())
                    .reduce(f64::min)
                    .unwrap_or(defaults.smallest_nozzle);
                let unprintable = match &arachne {
                    Some(arachne) => {
                        let usual = arachne.min_feature_size_percent;
                        // The thinnest part there is a line in.
                        let least = match &fine_detail {
                            Some(fine) if fine.feature_percent > 0.0 => {
                                usual.min(fine.feature_percent)
                            }
                            _ => usual,
                        };
                        least * 0.01 * smallest
                    }
                    None => smallest / 3.0,
                };
                Some(crate::Counterbore {
                    mode,
                    fixed_angle: (angle > 0.0 && !relative).then(|| angle.to_radians()),
                    added_angle: if angle > 0.0 && relative {
                        angle.to_radians()
                    } else {
                        0.0
                    },
                    unprintable,
                })
            }
        };
        Ok(Self {
            arachne,
            fine_detail,
            fuzzy,
            counterbore,
            detect_thin_wall: flag("detect_thin_wall", false)?,
            // `sparse_infill_density.value == 0`, the percentage as it is.
            sparse_infill: percent("sparse_infill_density", 20.0)? != 0.0,
            overhang_reverse: (flag("overhang_reverse", false)?
                && matches!(settings.text("wall_direction"), None | Some("auto")))
            .then_some(crate::OverhangReverse {
                threshold: settings
                    .float_or_percent("overhang_reverse_threshold")?
                    .unwrap_or(FloatOrPercent::Percent(50.0)),
                internal_only: flag("overhang_reverse_internal_only", false)?,
            }),
            alternate_extra_wall: flag("alternate_extra_wall", false)?
                // Cut to a whole number, as the reference reads it.
                && percent("sparse_infill_density", 20.0)? as i64 > 0,
            precise_outer_wall: inner_first && flag("precise_outer_wall", false)?,
            detect_overhang_wall: flag("detect_overhang_wall", defaults.detect_overhang_wall)?,
            extra_perimeters_on_overhangs: flag(
                "extra_perimeters_on_overhangs",
                defaults.extra_perimeters_on_overhangs,
            )?,
            bridge_flow: number("bridge_flow", defaults.bridge_flow)?,
            thick_bridges: flag("thick_bridges", defaults.thick_bridges)?,
            bridge_line_width: edge_extrusion::bridge_line_width(settings, Feature::InnerWall)?,
            wall_loops: count("wall_loops", defaults.wall_loops)?,
            outer_wall_line_width: width("outer_wall_line_width", defaults.outer_wall_line_width)?,
            inner_wall_line_width: width("inner_wall_line_width", defaults.inner_wall_line_width)?,
            internal_solid_infill_line_width: width(
                "internal_solid_infill_line_width",
                defaults.internal_solid_infill_line_width,
            )?,
            line_width: width("line_width", defaults.line_width)?,
            initial_layer_line_width: width(
                "initial_layer_line_width",
                defaults.initial_layer_line_width,
            )?,
            initial_layer_infill_line_width: edge_extrusion::initial_layer_infill_line_width(
                settings,
            )?,
            nozzle_diameter: settings
                .floats("nozzle_diameter")?
                .and_then(|nozzles| nozzles.first().copied().flatten())
                .unwrap_or(defaults.nozzle_diameter),
            by_feature: edge_extrusion::FeatureLines::from_settings(settings)?,
            smallest_nozzle: settings
                .floats("nozzle_diameter")?
                .and_then(|nozzles| nozzles.into_iter().flatten().reduce(f64::min))
                .unwrap_or(defaults.smallest_nozzle),
            infill_wall_overlap_percent: overlap,
            top_bottom_infill_wall_overlap_percent: outside_overlap,
            resolution: settings.float("resolution")?.unwrap_or(defaults.resolution),
            enable_arc_fitting: settings
                .flag("enable_arc_fitting")?
                .unwrap_or(defaults.enable_arc_fitting),
            only_one_wall_top: settings
                .flag("only_one_wall_top")?
                .unwrap_or(defaults.only_one_wall_top),
            only_one_wall_first_layer: settings
                .flag("only_one_wall_first_layer")?
                .unwrap_or(defaults.only_one_wall_first_layer),
            only_one_wall_bottom: settings
                .flag("only_one_wall_bottom")?
                .unwrap_or(defaults.only_one_wall_bottom),
            top_fill_grows: settings.float("top_surface_expansion")?.unwrap_or(0.0) > 0.0
                && settings
                    .float_or_percent("top_surface_density")?
                    .is_none_or(|density| density.resolve(1.0) > 0.0),
            raft_layers: 0,
            min_width_top_surface: settings
                .float_or_percent("min_width_top_surface")?
                .unwrap_or(defaults.min_width_top_surface),
            sparse_infill_line_width: settings
                .float_or_percent("sparse_infill_line_width")?
                .unwrap_or(defaults.sparse_infill_line_width),
            top_shell_layers: count("top_shell_layers", defaults.top_shell_layers)?,
            bottom_shell_layers: count("bottom_shell_layers", defaults.bottom_shell_layers)?,
            gap_infill_speed: settings
                .floats("gap_infill_speed")?
                .and_then(|speeds| speeds.first().copied().flatten())
                .unwrap_or(defaults.gap_infill_speed),
            filter_out_gap_fill: settings
                .float("filter_out_gap_fill")?
                .unwrap_or(defaults.filter_out_gap_fill),
        })
    }

    /// What `settings` ask of the walls that is not done, each with
    /// what is done instead.
    pub fn notes(&self, settings: &Settings) -> Vec<String> {
        let mut notes = Vec::new();
        // A hole that narrows is bridged (`counterbore`). With one
        // direction set for every bridge, the reference turns that
        // direction with the model where the fill is to keep to the
        // model's axes; the model's turn on the bed is not known here.
        if self
            .counterbore
            .is_some_and(|bore| bore.fixed_angle.is_some())
            && settings
                .flag("align_infill_direction_to_model")
                .ok()
                .flatten()
                == Some(true)
        {
            notes.push(
                "counterbore_hole_bridging with bridge_angle and align_infill_direction_to_model: \
                 the bridges over a hole that narrows are turned by the bed's axes, not the model's"
                    .to_owned(),
            );
        }
        notes
    }

    /// What the generator needs for layer `index` of `layer_count`, which
    /// adds to [`Self::params`] the rules that depend on where a layer is.
    /// The object's very last layer gets the single top wall all over; a
    /// layer below it is told how to thin the walls over whatever top
    /// surface it has ([`crate::OneWall`]).
    pub fn params_at(
        &self,
        layer_height: f64,
        index: usize,
        layer_count: usize,
    ) -> Result<Params, FlowError> {
        let mut params = self.params(layer_height, index == 0 && self.raft_layers == 0)?;
        let number = index + self.raft_layers;
        // PerimeterGenerator.cpp: "add alternating extra wall", before
        // the layers held to one wall are.
        if self.alternate_extra_wall && number % 2 == 1 {
            params.wall_loops += 1;
        }
        let one_wall = (index == 0
            && self.only_one_wall_first_layer
            && self.bottom_shell_layers > 0)
            || (index + 1 == layer_count && self.only_one_wall_top && self.top_shell_layers > 0);
        if one_wall {
            params.wall_loops = params.wall_loops.min(1);
        }
        // The first layer and the last overlap their walls by the amount
        // set for top and bottom surfaces (PerimeterGenerator.cpp, where
        // `layer_id == 0` or there are no slices above).
        if number == 0 || index + 1 == layer_count {
            params.infill_overlap_percent = self.top_bottom_infill_wall_overlap_percent;
        }
        // Below the last layer a top surface keeps only its outer wall,
        // where there is a top shell to make one of it.
        if let Some(arachne) = &mut params.arachne {
            arachne.is_top_or_bottom_layer = index == 0 || index + 1 == layer_count;
        }
        // PerimeterGenerator.cpp `traverse_loops`: "only calculate
        // overhang degree on even (from GUI POV) layers", where walls
        // are checked against the layer below at all.
        if index > 0 && number % 2 == 1 && self.detect_overhang_wall {
            params.overhang_reverse = self.overhang_reverse;
        }
        // A fuzzy skin on this layer's walls, where any is asked for.
        let config = self.fuzzy.config(number);
        let layer = number as i32;
        if (0..2).any(|depth| {
            edge_fuzzy::should_fuzzify(&config, layer, depth, true)
                || edge_fuzzy::should_fuzzify(&config, layer, depth, false)
        }) {
            params.fuzzy = Some(crate::Fuzzy {
                config,
                slice_z: 0.0,
                // FuzzySkin.cpp `fuzzy_skip_overhangs_wanted`.
                smooth_over_air: (index > 0 && self.detect_overhang_wall && config.skip_overhangs)
                    .then_some(self.nozzle_diameter),
            });
            // PerimeterGenerator.cpp: arc fitting's finer outline is
            // for walls that are not about to be roughened.
            if edge_fuzzy::should_fuzzify(&config, layer, 0, true) {
                params.resolution = scaled(self.resolution.max(1e-4));
            }
        }
        // Fill over air gets walls of its own where walls are checked
        // against the layer below at all, there are walls, and there is
        // a layer below (`PerimeterGenerator::apply_extra_perimeters`).
        if index > 0
            && self.detect_overhang_wall
            && self.extra_perimeters_on_overhangs
            && self.wall_loops > 0
        {
            params.over_air = Some(crate::OverAir {
                // `LayerRegion::bridging_flow` of the inner wall's.
                flow: params.inner.bridging_sized(
                    self.bridge_flow,
                    self.thick_bridges,
                    self.bridge_line_width,
                )?,
                grow_lower: scaled(self.nozzle_diameter / 2.0),
                wall_loops: self.wall_loops,
            });
        }
        // Below the last layer a top surface keeps only its outer wall,
        // where there is a top shell to make one of it, and above the first
        // a bottom surface does.
        let one_top =
            self.only_one_wall_top && self.top_shell_layers > 0 && index + 1 < layer_count;
        let one_bottom = self.only_one_wall_bottom && self.bottom_shell_layers > 0 && index > 0;
        if one_top || one_bottom {
            let infill = self.sparse_infill_line_width.resolve(self.nozzle_diameter);
            let infill = if infill > 0.0 {
                infill
            } else {
                Flow::auto_width(self.nozzle_diameter)
            };
            let one = crate::OneWall {
                min_width: scaled(self.min_width_top_surface.resolve(params.inner.width)),
                infill_width: scaled(infill),
                // libslic3r.h `BRIDGE_INFILL_MARGIN`, 1 mm on a 0.4 mm nozzle.
                bridge_margin: scaled(1f64.min(self.nozzle_diameter / 0.4)),
                wall_loops: self.wall_loops,
                overlap_percent: self.top_bottom_infill_wall_overlap_percent,
                cut_inner: true,
            };
            params.one_wall_top = one_top.then_some(crate::OneWall {
                cut_inner: self.top_fill_grows,
                ..one
            });
            params.one_wall_bottom = one_bottom.then_some(one);
        }
        Ok(params)
    }

    /// Whether classic walls lay a line down a part too thin for a wall
    /// on each side: asked for by itself, or brought by fine detail
    /// (FineDetail.cpp `classic_thin_walls`).
    pub fn finds_thin_walls(&self) -> bool {
        self.detect_thin_wall || self.fine_detail.is_some()
    }

    /// The printer's smallest nozzle, where these settings name only the one
    /// they print from; what counterbores keep goes by it too.
    pub fn set_smallest_nozzle(&mut self, smallest: f64) {
        if let Some(bore) = &mut self.counterbore {
            bore.unprintable *= smallest / self.smallest_nozzle;
        }
        self.smallest_nozzle = smallest;
    }

    /// What the generator needs for a layer of this height.
    pub fn params(&self, layer_height: f64, first_layer: bool) -> Result<Params, FlowError> {
        let flow = |feature, width, first| self.flow(feature, width, layer_height, first);
        let outer = flow(Feature::OuterWall, self.outer_wall_line_width, first_layer)?;
        let inner = flow(Feature::InnerWall, self.inner_wall_line_width, first_layer)?;
        let solid_infill = if first_layer && self.initial_layer_infill_line_width > 0.0 {
            let width = FloatOrPercent::Value(self.initial_layer_infill_line_width);
            flow(Feature::SolidInfill, width, false)?
        } else {
            flow(
                Feature::SolidInfill,
                self.internal_solid_infill_line_width,
                first_layer,
            )?
        };
        // Arc fitting needs the detail that simplifying would remove.
        let resolution =
            self.resolution.max(1e-4) * if self.enable_arc_fitting { 0.2 } else { 1.0 };
        Ok(Params {
            wall_loops: self.wall_loops,
            outer,
            inner,
            solid_infill_spacing: solid_infill.scaled_spacing(),
            infill_overlap_percent: self.infill_wall_overlap_percent,
            resolution: scaled(resolution),
            infill_resolution: scaled(self.resolution.max(1e-4)),
            gap_fill: (self.gap_infill_speed > 0.0).then_some(crate::GapFill {
                flow: solid_infill,
                shortest: scaled(self.filter_out_gap_fill),
            }),
            gaps_inside: self.sparse_infill,
            one_wall_top: None,
            one_wall_bottom: None,
            precise_outer_wall: self.precise_outer_wall,
            over_air: None,
            fuzzy: None,
            overhang_reverse: None,
            thin_walls: self.finds_thin_walls() && self.arachne.is_none(),
            spiral: false,
            arachne: self.arachne.map(|arachne| {
                // Of the smallest nozzle's diameter, and kept in single precision,
                // as the reference keeps them (`make_paths_params`).
                let of_nozzle = |percent: f64| (percent * 0.01 * self.smallest_nozzle) as f32;
                // Not on the first layer, whose own narrowest line does
                // for all of these.
                let later = |percent: f64| if first_layer { 0.0 } else { of_nozzle(percent) };
                let fine = self
                    .fine_detail
                    .filter(|_| !first_layer)
                    .unwrap_or(FineDetail {
                        line_percent: 0.0,
                        feature_percent: 0.0,
                    });
                crate::ArachneParams {
                    min_bead_width: of_nozzle(if first_layer {
                        arachne.initial_layer_min_bead_width_percent
                    } else {
                        arachne.min_bead_width_percent
                    }),
                    min_feature_size: of_nozzle(arachne.min_feature_size_percent),
                    thin_bead_width: of_nozzle(fine.line_percent),
                    thin_feature_size: of_nozzle(fine.feature_percent),
                    min_odd_wall_width: later(arachne.min_odd_wall_line_width_percent),
                    min_even_wall_width: later(arachne.min_even_wall_line_width_percent),
                    min_length_factor: arachne.min_length_factor as f32,
                    wall_transition_length: of_nozzle(arachne.wall_transition_length_percent),
                    wall_transition_angle: arachne.wall_transition_angle as f32,
                    wall_transition_filter_deviation: of_nozzle(
                        arachne.wall_transition_filter_deviation_percent,
                    ),
                    wall_distribution_count: arachne.wall_distribution_count,
                    is_top_or_bottom_layer: false,
                    wall_maximum_resolution: (arachne.wall_maximum_resolution / 1e-6) as Coord,
                    wall_maximum_deviation: (arachne.wall_maximum_deviation / 1e-6) as Coord,
                }
            }),
        })
    }

    fn flow(
        &self,
        feature: Feature,
        role_width: FloatOrPercent,
        layer_height: f64,
        first_layer: bool,
    ) -> Result<Flow, FlowError> {
        let widths = match &self.by_feature {
            Some(lines) => lines.of(feature),
            None => LineWidths {
                line_width: self.line_width,
                initial_layer_line_width: self.initial_layer_line_width,
                nozzle_diameter: self.nozzle_diameter,
            },
        };
        Flow::from_widths(
            &widths,
            role_width,
            Flow::auto_width(widths.nozzle_diameter),
            layer_height,
            first_layer,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_settings_keep_reference_defaults() {
        let settings = WallSettings::from_settings(&Settings::default()).unwrap();
        assert_eq!(settings, WallSettings::default());
        let params = settings.params(0.2, false).unwrap();
        assert_eq!(params.wall_loops, 2);
        assert_eq!(params.outer.width, 0.45);
        assert_eq!(params.resolution, 10_000);
        assert_eq!(params.infill_resolution, 10_000);
    }

    /// A wall by its own nozzle, and the room the fill is given by the
    /// solid fill's.
    #[test]
    fn walls_and_fill_from_nozzles_of_two_sizes_go_each_by_their_own() {
        let text = |nozzle: &str, first: &str| edge_extrusion::FeatureTexts {
            nozzle: nozzle.into(),
            initial_layer_line_width: first.into(),
            line_width: "0".into(),
            bridge_line_width: "0".into(),
            solid_infill_line_width: "0".into(),
        };
        let (fine, wide) = (text("0.4", "0.5"), text("0.8", "0.82"));
        let mut settings = Settings::from_json(
            r#"{"nozzle_diameter": ["0.8"], "outer_wall_line_width": "0.42",
                "inner_wall_line_width": "0", "internal_solid_infill_line_width": "100%"}"#,
        )
        .unwrap();
        let all = [&fine, &wide, &wide, &wide, &fine, &fine].map(Clone::clone);
        edge_extrusion::set_feature_lines(&mut settings, &all);
        let walls = WallSettings::from_settings(&settings).unwrap();
        let line = |flow: Flow| (flow.width, flow.nozzle_diameter);
        let params = walls.params(0.2, false).unwrap();
        assert_eq!(line(params.outer), (0.42, 0.4));
        assert_eq!(line(params.inner), (0.9, 0.8));
        assert_eq!(
            params.solid_infill_spacing,
            Flow::new(0.8, 0.2, 0.8).unwrap().scaled_spacing()
        );
        let first = walls.params(0.2, true).unwrap();
        assert_eq!((first.outer.width, first.inner.width), (0.5, 0.82));
    }

    #[test]
    fn widths_fall_back_from_role_to_general_to_nozzle() {
        let settings = WallSettings::from_settings(
            &Settings::from_json(
                r#"{"wall_loops": "3", "outer_wall_line_width": "0.42", "inner_wall_line_width": "0",
                    "line_width": "110%", "internal_solid_infill_line_width": "0",
                    "initial_layer_line_width": "0.5", "nozzle_diameter": ["0.6", "0.4"],
                    "infill_wall_overlap": "25%", "resolution": "0.012", "enable_arc_fitting": "1"}"#,
            )
            .unwrap(),
        )
        .unwrap();
        let params = settings.params(0.2, false).unwrap();
        assert_eq!((params.wall_loops, params.outer.width), (3, 0.42));
        assert!((params.inner.width - 0.66).abs() < 1e-12);
        assert_eq!(params.infill_overlap_percent, 25.0);
        // Arc fitting's finer outline is for the walls; what is left for
        // infill is outlined at the resolution itself.
        assert_eq!(params.resolution, 2_400);
        assert_eq!(params.infill_resolution, 12_000);

        let first = settings.params(0.25, true).unwrap();
        assert_eq!(
            (first.outer.width, first.inner.width, first.outer.height),
            (0.5, 0.5, 0.25)
        );

        let auto = WallSettings {
            nozzle_diameter: 0.8,
            ..WallSettings::default()
        };
        assert!((auto.params(0.3, false).unwrap().outer.width - 0.9).abs() < 1e-12);
    }

    #[test]
    fn end_layers_overlap_their_walls_by_the_surface_amount() {
        let settings = WallSettings::from_settings(
            &Settings::from_json(
                r#"{"infill_wall_overlap": "15%", "top_bottom_infill_wall_overlap": "30%"}"#,
            )
            .unwrap(),
        )
        .unwrap();
        let overlap = |index| {
            settings
                .params_at(0.2, index, 10)
                .unwrap()
                .infill_overlap_percent
        };
        assert_eq!(
            [overlap(0), overlap(1), overlap(8), overlap(9)],
            [30.0, 15.0, 15.0, 30.0]
        );
        // Left unset it is the reference's quarter.
        let unset = WallSettings::default();
        assert_eq!(
            unset.params_at(0.2, 0, 10).unwrap().infill_overlap_percent,
            25.0
        );
    }

    #[test]
    fn fine_detail_is_what_its_level_says() {
        let read = |own: &str| {
            let text = format!(r#"{{"nozzle_diameter": ["0.4"], {own}}}"#);
            WallSettings::from_settings(&Settings::from_json(&text).unwrap())
        };
        let raw = r#""thin_feature_line_width": "50%", "thin_feature_min_size": "20%""#;
        let limits = |own: &str, first: bool| {
            let made = read(own).unwrap().params(0.2, first).unwrap();
            let made = made.arachne.unwrap();
            [
                made.thin_bead_width,
                made.thin_feature_size,
                made.min_odd_wall_width,
                made.min_even_wall_width,
            ]
            .map(|limit| (f64::from(limit) * 1e4).round() / 1e4)
        };
        // Off takes no notice of the two values, nor does a named level.
        assert_eq!(limits(raw, false), [0.0; 4]);
        for (level, line, part) in [
            ("off", 0.0, 0.0),
            ("balanced", 0.24, 0.0),
            ("fine_text", 0.18, 0.06),
            ("custom", 0.2, 0.08),
        ] {
            let own = format!(r#""fine_detail": "{level}", {raw}"#);
            assert_eq!(limits(&own, false), [line, part, 0.0, 0.0], "{level}");
            assert_eq!(limits(&own, true), [0.0; 4], "{level}, first layer");
        }
        let minimums = r#""min_odd_wall_line_width": "45%", "min_even_wall_line_width": "30%""#;
        assert_eq!(limits(minimums, false), [0.0, 0.0, 0.18, 0.12]);
        assert_eq!(limits(minimums, true), [0.0; 4]);
        assert!(read(r#""fine_detail": "finest""#).is_err());

        // Classic walls find thin parts with it, the first layer's too.
        let thin = |own: &str| {
            let own = format!(r#""wall_generator": "classic", {own}"#);
            let settings = read(&own).unwrap();
            [true, false].map(|first| settings.params(0.2, first).unwrap().thin_walls)
        };
        assert_eq!(thin(r#""fine_detail": "off""#), [false; 2]);
        assert_eq!(thin(r#""fine_detail": "balanced""#), [true; 2]);
        assert_eq!(thin(r#""detect_thin_wall": "1""#), [true; 2]);
    }

    #[test]
    fn layers_below_the_last_are_told_how_to_thin_walls_under_a_top() {
        let settings = WallSettings::from_settings(
            &Settings::from_json(
                r#"{"only_one_wall_top": "1", "top_shell_layers": "4", "wall_loops": "3",
                    "wall_generator": "classic",
                    "min_width_top_surface": "200%", "inner_wall_line_width": "0.45",
                    "sparse_infill_line_width": "0.5", "nozzle_diameter": ["0.4"],
                    "top_bottom_infill_wall_overlap": "25%"}"#,
            )
            .unwrap(),
        )
        .unwrap();
        let top = settings
            .params_at(0.2, 3, 10)
            .unwrap()
            .one_wall_top
            .unwrap();
        assert_eq!(top.min_width, scaled(0.9));
        assert_eq!(top.infill_width, scaled(0.5));
        assert_eq!((top.wall_loops, top.overlap_percent), (3, 25.0));
        // The last layer is one wall all over, with nothing to split.
        let last = settings.params_at(0.2, 9, 10).unwrap();
        assert_eq!((last.wall_loops, last.one_wall_top), (1, None));
        // Off, or with no top shell to make of it, nothing is thinned.
        let off = WallSettings {
            only_one_wall_top: false,
            ..settings
        };
        assert_eq!(off.params_at(0.2, 3, 10).unwrap().one_wall_top, None);
        let no_shell = WallSettings {
            top_shell_layers: 0,
            ..settings
        };
        assert_eq!(no_shell.params_at(0.2, 3, 10).unwrap().one_wall_top, None);
    }

    #[test]
    fn end_layers_can_be_held_to_one_wall() {
        let settings = WallSettings::from_settings(
            &Settings::from_json(
                r#"{"wall_loops": "3", "only_one_wall_top": "1", "only_one_wall_first_layer": "1",
                    "top_shell_layers": "4", "bottom_shell_layers": "0"}"#,
            )
            .unwrap(),
        )
        .unwrap();
        let walls = |index| settings.params_at(0.2, index, 10).unwrap().wall_loops;
        // No bottom shell, so the first layer keeps its walls; the last has a top shell.
        assert_eq!((walls(0), walls(5), walls(9)), (3, 3, 1));
        let off = WallSettings {
            wall_loops: 3,
            ..WallSettings::default()
        };
        assert_eq!(off.params_at(0.2, 9, 10).unwrap().wall_loops, 3);
        let none = WallSettings {
            wall_loops: 0,
            only_one_wall_top: true,
            ..WallSettings::default()
        };
        assert_eq!(none.params_at(0.2, 9, 10).unwrap().wall_loops, 0);
    }

    #[test]
    fn the_wall_generator_and_what_tunes_it_are_read() {
        let read = |json: &str| WallSettings::from_settings(&Settings::from_json(json).unwrap());
        // Walls of changing width unless classic ones are asked for.
        assert_eq!(
            read("{}").unwrap().arachne,
            Some(ArachneSettings::default())
        );
        assert_eq!(
            read(r#"{"wall_generator": "classic"}"#).unwrap().arachne,
            None
        );
        assert!(read(r#"{"wall_generator": "spiral"}"#).is_err());
        let set = read(
            r#"{"wall_generator": "arachne", "min_bead_width": "70%", "initial_layer_min_bead_width": "90%",
                "min_feature_size": "20%", "wall_transition_length": "150%", "wall_transition_angle": "15",
                "wall_transition_filter_deviation": "30%", "wall_distribution_count": "2",
                "min_length_factor": "0.7", "wall_maximum_resolution": "0.3", "wall_maximum_deviation": "0.02",
                "nozzle_diameter": ["0.6"]}"#,
        )
        .unwrap();
        // Shares of the nozzle's diameter, the first layer with its own.
        let (first, later) = (
            set.params(0.2, true).unwrap().arachne.unwrap(),
            set.params(0.2, false).unwrap().arachne.unwrap(),
        );
        assert!((first.min_bead_width - 0.54).abs() < 1e-6);
        assert!((later.min_bead_width - 0.42).abs() < 1e-6);
        assert!((later.min_feature_size - 0.12).abs() < 1e-6);
        assert!((later.wall_transition_length - 0.9).abs() < 1e-6);
        assert!((later.wall_transition_filter_deviation - 0.18).abs() < 1e-6);
        assert_eq!(
            (
                later.wall_transition_angle,
                later.wall_distribution_count,
                later.min_length_factor
            ),
            (15.0, 2, 0.7)
        );
        assert_eq!(
            (later.wall_maximum_resolution, later.wall_maximum_deviation),
            (300_000, 20_000)
        );
        // The first layer and the last are told what they are.
        let ends = |index| {
            set.params_at(0.2, index, 10)
                .unwrap()
                .arachne
                .unwrap()
                .is_top_or_bottom_layer
        };
        assert_eq!((ends(0), ends(4), ends(9)), (true, false, true));
        assert!(
            read(r#"{"wall_generator": "classic"}"#)
                .unwrap()
                .params(0.2, false)
                .unwrap()
                .arachne
                .is_none()
        );

        // One wall over top surfaces is told to these walls as to the
        // classic ones.
        let asked = read(r#"{"only_one_wall_top": "1"}"#).unwrap();
        assert!(asked.notes(&Settings::default()).is_empty());
        assert!(asked.params_at(0.2, 4, 10).unwrap().one_wall_top.is_some());
    }

    #[test]
    fn a_precise_outer_wall_needs_inner_walls_first() {
        let read = |json: &str| {
            WallSettings::from_settings(&Settings::from_json(json).unwrap())
                .unwrap()
                .params(0.2, false)
                .unwrap()
                .precise_outer_wall
        };
        assert!(!read("{}"));
        assert!(read(r#"{"precise_outer_wall": "1"}"#));
        assert!(read(
            r#"{"precise_outer_wall": "1", "wall_sequence": "inner wall/outer wall"}"#
        ));
        assert!(!read(
            r#"{"precise_outer_wall": "1", "wall_sequence": "outer wall/inner wall"}"#
        ));
        assert!(!read(
            r#"{"precise_outer_wall": "1", "wall_sequence": "inner-outer-inner wall"}"#
        ));
    }

    #[test]
    fn walls_over_air_are_asked_for_above_the_first_layer() {
        let settings = WallSettings::from_settings(
            &Settings::from_json(
                r#"{"extra_perimeters_on_overhangs": "1", "bridge_flow": "0.8", "wall_loops": "3",
                    "nozzle_diameter": ["0.4"]}"#,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(settings.params_at(0.2, 0, 10).unwrap().over_air, None);
        let asked = settings.params_at(0.2, 3, 10).unwrap();
        let over_air = asked.over_air.unwrap();
        assert_eq!((over_air.grow_lower, over_air.wall_loops), (200_000, 3));
        assert_eq!(over_air.flow, asked.inner.bridging(0.8, false));
        // At the width set for bridges, where one is (`bridge_line_width`).
        let sized = WallSettings {
            bridge_line_width: Some(0.3),
            ..settings
        };
        assert_eq!(
            sized.params_at(0.2, 3, 10).unwrap().over_air.unwrap().flow,
            asked.inner.with_width(0.3).unwrap().bridging(0.8, false)
        );
        let read = |json: &str| WallSettings::from_settings(&Settings::from_json(json).unwrap());
        assert_eq!(
            read(r#"{"bridge_line_width": "75%"}"#)
                .unwrap()
                .bridge_line_width
                .map(|width| (width * 1e6_f64).round()),
            Some(300_000.0)
        );
        assert_eq!(
            read(r#"{"bridge_line_width": "0"}"#)
                .unwrap()
                .bridge_line_width,
            None
        );
        assert!(read(r#"{"bridge_line_width": "0.5"}"#).is_err());
        // Not without the check against the layer below, nor with no walls.
        for off in [
            WallSettings {
                detect_overhang_wall: false,
                ..settings
            },
            WallSettings {
                wall_loops: 0,
                ..settings
            },
            WallSettings {
                extra_perimeters_on_overhangs: false,
                ..settings
            },
        ] {
            assert_eq!(off.params_at(0.2, 3, 10).unwrap().over_air, None);
        }
    }

    #[test]
    fn a_fuzzy_skin_is_read_and_told_to_the_layers_it_is_on() {
        let read = |json: &str| WallSettings::from_settings(&Settings::from_json(json).unwrap());
        // None unless asked for.
        let unset = read("{}").unwrap();
        assert_eq!(unset.fuzzy, FuzzySettings::default());
        assert_eq!(unset.params_at(0.2, 3, 10).unwrap().fuzzy, None);
        let disabled = read(r#"{"fuzzy_skin": "disabled_fuzzy"}"#).unwrap();
        assert_eq!(disabled.params_at(0.2, 3, 10).unwrap().fuzzy, None);

        let set = read(
            r#"{"fuzzy_skin": "allwalls", "fuzzy_skin_thickness": "0.3", "fuzzy_skin_point_distance": "0.8",
                "fuzzy_skin_first_layer": "0", "fuzzy_skin_noise_type": "perlin", "fuzzy_skin_scale": "2",
                "fuzzy_skin_octaves": "5", "fuzzy_skin_persistence": "0.4", "fuzzy_skin_mode": "combined",
                "fuzzy_skin_ripples_per_layer": "20", "fuzzy_skin_ripple_offset": "25%",
                "fuzzy_skin_layers_between_ripple_offset": "2", "fuzzy_skin_skip_overhangs": "1",
                "enable_arc_fitting": "1", "resolution": "0.01", "nozzle_diameter": ["0.4"]}"#,
        )
        .unwrap();
        // Not on the first layer unless that is asked for too.
        assert_eq!(set.params_at(0.2, 0, 10).unwrap().fuzzy, None);
        let params = set.params_at(0.2, 4, 10).unwrap();
        let fuzzy = params.fuzzy.unwrap();
        let config = fuzzy.config;
        assert_eq!(
            (config.kind, config.noise, config.mode),
            (FuzzyType::AllWalls, NoiseType::Perlin, FuzzyMode::Combined)
        );
        assert_eq!(
            (config.thickness, config.point_distance),
            (300_000, 800_000)
        );
        assert_eq!(
            (config.scale, config.octaves, config.persistence),
            (2.0, 5, 0.4)
        );
        assert_eq!(
            (
                config.ripples_per_layer,
                config.ripple_offset,
                config.layers_between_ripple_offset
            ),
            (20, 25.0, 2)
        );
        assert_eq!((config.layer_id, config.skip_overhangs), (4, true));
        // Smooth over air where walls are checked against the layer below.
        assert_eq!(fuzzy.smooth_over_air, Some(0.4));
        let unchecked = WallSettings {
            detect_overhang_wall: false,
            ..set
        };
        assert_eq!(
            unchecked
                .params_at(0.2, 4, 10)
                .unwrap()
                .fuzzy
                .unwrap()
                .smooth_over_air,
            None
        );
        // A wall about to be roughened is not given arc fitting's finer
        // outline; the first layer, which stays smooth, is.
        assert_eq!(params.resolution, 10_000);
        assert_eq!(set.params_at(0.2, 0, 10).unwrap().resolution, 2_000);
        let first = WallSettings {
            fuzzy: FuzzySettings {
                first_layer: true,
                ..set.fuzzy
            },
            ..set
        };
        assert!(first.params_at(0.2, 0, 10).unwrap().fuzzy.is_some());

        // What cannot be carried out is refused.
        assert!(read(r#"{"fuzzy_skin": "furry"}"#).is_err());
        assert!(read(r#"{"fuzzy_skin_noise_type": "pink"}"#).is_err());
        assert!(read(r#"{"fuzzy_skin_mode": "both"}"#).is_err());
        assert!(read(r#"{"fuzzy_skin": "external", "fuzzy_skin_point_distance": "0"}"#).is_err());
        assert!(
            read(r#"{"fuzzy_skin": "external", "fuzzy_skin_noise_type": "perlin", "fuzzy_skin_octaves": "0"}"#)
                .is_err()
        );
    }

    #[test]
    fn every_other_layer_can_have_a_wall_more() {
        let read =
            |json: &str| WallSettings::from_settings(&Settings::from_json(json).unwrap()).unwrap();
        let set = read(
            r#"{"alternate_extra_wall": "1", "wall_loops": "2", "sparse_infill_density": "15%",
                "only_one_wall_top": "1", "top_shell_layers": "3"}"#,
        );
        let walls = |index| set.params_at(0.2, index, 10).unwrap().wall_loops;
        // Odd layers, counting from 0; the last layer is still held to one.
        assert_eq!(
            [walls(0), walls(1), walls(2), walls(3), walls(9)],
            [2, 3, 2, 3, 1]
        );
        // Nothing to tie to where there is no sparse fill.
        let solid = read(r#"{"alternate_extra_wall": "1", "sparse_infill_density": "0%"}"#);
        assert_eq!(solid.params_at(0.2, 1, 10).unwrap().wall_loops, 2);
    }

    #[test]
    fn walls_over_steep_overhangs_can_turn_about_on_every_other_layer() {
        let read =
            |json: &str| WallSettings::from_settings(&Settings::from_json(json).unwrap()).unwrap();
        let set = read(
            r#"{"overhang_reverse": "1", "overhang_reverse_threshold": "0.3",
                "overhang_reverse_internal_only": "1"}"#,
        );
        let at = |settings: &WallSettings, index| {
            settings.params_at(0.2, index, 10).unwrap().overhang_reverse
        };
        assert_eq!((at(&set, 0), at(&set, 2)), (None, None));
        let asked = at(&set, 3).unwrap();
        assert_eq!(
            (asked.threshold, asked.internal_only),
            (FloatOrPercent::Value(0.3), true)
        );
        // Half a line's width unless set.
        assert_eq!(
            at(&read(r#"{"overhang_reverse": "1"}"#), 1)
                .unwrap()
                .threshold,
            FloatOrPercent::Percent(50.0)
        );
        // Not with the way round set outright, nor with walls unchecked.
        assert_eq!(
            at(
                &read(r#"{"overhang_reverse": "1", "wall_direction": "ccw"}"#),
                1
            ),
            None
        );
        assert_eq!(
            at(
                &read(r#"{"overhang_reverse": "1", "detect_overhang_wall": "0"}"#),
                1
            ),
            None
        );
        assert_eq!(at(&read("{}"), 1), None);
    }

    #[test]
    fn counterbore_bridging_is_read_with_what_goes_with_it() {
        let read = |json: &str| WallSettings::from_settings(&Settings::from_json(json).unwrap());
        assert_eq!(read("{}").unwrap().counterbore, None);
        assert_eq!(
            read(r#"{"counterbore_hole_bridging": "none"}"#)
                .unwrap()
                .counterbore,
            None
        );
        // Classic walls: a third of the smallest nozzle is unprintable.
        let partial = read(
            r#"{"counterbore_hole_bridging": "partiallybridge", "wall_generator": "classic",
                "nozzle_diameter": ["0.6", "0.4"]}"#,
        )
        .unwrap()
        .counterbore
        .unwrap();
        assert_eq!(partial.mode, crate::CounterboreMode::Partial);
        assert_eq!(partial.fixed_angle, None);
        assert_eq!(partial.added_angle, 0.0);
        assert!((partial.unprintable - 0.4 / 3.0).abs() < 1e-12);
        // Arachne: its least feature size, of the smallest nozzle; and one
        // direction for every bridge.
        let fixed = read(
            r#"{"counterbore_hole_bridging": "sacrificiallayer", "wall_generator": "arachne",
                "nozzle_diameter": ["0.4"], "min_feature_size": "25%", "bridge_angle": "90"}"#,
        )
        .unwrap()
        .counterbore
        .unwrap();
        assert_eq!(fixed.mode, crate::CounterboreMode::Sacrificial);
        assert!((fixed.fixed_angle.unwrap() - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
        assert!((fixed.unprintable - 0.1).abs() < 1e-12);
        let mut two = read(
            r#"{"counterbore_hole_bridging": "partiallybridge", "wall_generator": "arachne",
                "nozzle_diameter": ["0.4", "0.2"], "min_feature_size": "25%",
                "fine_detail": "fine_text"}"#,
        )
        .unwrap();
        let kept = |walls: &WallSettings| walls.counterbore.as_ref().unwrap().unprintable;
        assert!((kept(&two) - 0.03).abs() < 1e-12);
        two.set_smallest_nozzle(0.4);
        assert!((kept(&two) - 0.06).abs() < 1e-12);
        // As fine detail's own lines and parts are.
        let params = two.params(0.2, false).unwrap().arachne.unwrap();
        assert!((params.thin_bead_width - 0.18).abs() < 1e-6);
        assert!((params.thin_feature_size - 0.06).abs() < 1e-6);
        // Or a turn added to the direction found.
        let added = read(
            r#"{"counterbore_hole_bridging": "partiallybridge", "bridge_angle": "90",
                "relative_bridge_angle": "1"}"#,
        )
        .unwrap()
        .counterbore
        .unwrap();
        assert_eq!(added.fixed_angle, None);
        assert!((added.added_angle - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
        assert!(read(r#"{"counterbore_hole_bridging": "always"}"#).is_err());
    }

    #[test]
    fn what_is_asked_of_walls_and_not_done_is_said() {
        let notes = |json: &str| {
            let settings = Settings::from_json(json).unwrap();
            WallSettings::from_settings(&settings)
                .unwrap()
                .notes(&settings)
        };
        // Nothing to say of settings at what turns them off.
        assert!(
            notes(
                r#"{"counterbore_hole_bridging": "none",
                    "top_surface_expansion": "0", "only_one_wall_top": "1"}"#
            )
            .is_empty()
        );
        let said = notes(
            r#"{"hole_to_polyhole": "1",
                "counterbore_hole_bridging": "partiallybridge",
                "top_surface_expansion": "0.5", "only_one_wall_top": "1",
                "only_one_wall_bottom": "1"}"#,
        );
        // Polyholes are made (edge-slice), holes that narrow are bridged
        // (`counterbore`) and surfaces are grown (edge-infill), and nothing
        // is said of any.
        assert!(said.is_empty(), "{said:?}");
        // But one direction for every bridge is not turned with the model.
        let turned = notes(
            r#"{"counterbore_hole_bridging": "sacrificiallayer", "bridge_angle": "30",
                "align_infill_direction_to_model": "1"}"#,
        );
        assert_eq!(turned.len(), 1, "{turned:?}");
        assert!(turned[0].starts_with("counterbore_hole_bridging with bridge_angle"));
        let relative = notes(
            r#"{"counterbore_hole_bridging": "sacrificiallayer", "bridge_angle": "30",
                "relative_bridge_angle": "1", "align_infill_direction_to_model": "1"}"#,
        );
        assert!(relative.is_empty(), "{relative:?}");
    }

    /// PerimeterGenerator.cpp `has_bottom_shell_layers` and
    /// `top_fill_replaces_inner_walls`.
    #[test]
    fn surfaces_of_one_wall_are_cut_or_walled_round_by_what_fills_them() {
        let at = |json: &str, index: usize| {
            WallSettings::from_settings(&Settings::from_json(json).unwrap())
                .unwrap()
                .params_at(0.2, index, 10)
                .unwrap()
        };
        let cuts = |json: &str| at(json, 4).one_wall_top.map(|top| top.cut_inner);
        assert_eq!(cuts(r#"{"only_one_wall_top": "1"}"#), Some(false));
        assert_eq!(
            cuts(r#"{"only_one_wall_top": "1", "top_surface_expansion": "1"}"#),
            Some(true)
        );
        // No fill to take the walls' place.
        assert_eq!(
            cuts(
                r#"{"only_one_wall_top": "1", "top_surface_expansion": "1",
                    "top_surface_density": "0%"}"#
            ),
            Some(false)
        );
        // Above the first layer, and only with a shell to make one of.
        let bottom = r#"{"only_one_wall_bottom": "1", "bottom_shell_layers": "3"}"#;
        assert_eq!(at(bottom, 0).one_wall_bottom, None);
        assert!(at(bottom, 4).one_wall_bottom.unwrap().cut_inner);
        assert!(at(bottom, 9).one_wall_bottom.is_some());
        let none = r#"{"only_one_wall_bottom": "1", "bottom_shell_layers": "0"}"#;
        assert_eq!(at(none, 4).one_wall_bottom, None);
    }

    /// LayerRegion.cpp `LayerRegion::flow`: the fill's overlap with the
    /// walls goes by the width the first layer's fill is laid at.
    #[test]
    fn the_first_layers_fill_can_be_wider_than_its_walls() {
        let params = |first: bool| {
            let settings = Settings::from_json(
                r#"{"initial_layer_line_width": "0.5", "initial_layer_infill_line_width": "0.62",
                    "internal_solid_infill_line_width": "0.42", "nozzle_diameter": ["0.4"]}"#,
            )
            .unwrap();
            let walls = WallSettings::from_settings(&settings).unwrap();
            walls.params(0.2, first).unwrap()
        };
        let spacing = |width: f64| Flow::new(width, 0.2, 0.4).unwrap().scaled_spacing();
        assert_eq!(params(true).solid_infill_spacing, spacing(0.62));
        assert_eq!(params(true).inner.width, 0.5);
        assert_eq!(params(false).solid_infill_spacing, spacing(0.42));
    }

    #[test]
    fn bad_values_are_errors() {
        let read = |json: &str| WallSettings::from_settings(&Settings::from_json(json).unwrap());
        assert!(read(r#"{"wall_loops": "-1"}"#).is_err());
        assert!(read(r#"{"wall_loops": "two"}"#).is_err());
        assert!(read(r#"{"line_width": "wide"}"#).is_err());
        let thin = WallSettings {
            line_width: FloatOrPercent::Value(0.03),
            ..WallSettings::default()
        };
        assert!(thin.params(0.2, false).is_err());
    }
}
