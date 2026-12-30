use edge_config::{ConfigError, FloatOrPercent, Settings};
use edge_extrusion::{ExtrusionPath, Flow, FlowError, LineWidths};

use crate::anchors::AnchorSettings;
use crate::fins::FinSettings;
use crate::fins::brim::BrimFinSettings;
use crate::fins::walls::WallSettings;
use crate::stabilizers::StabilizerSettings;
use crate::{InterfacePattern, Laid, SupportIroning};

/// Branches whose wall's line goes round more than this, in mm², get a
/// second wall inside it
/// (SupportParameters.hpp `tree_branch_diameter_double_wall_area_scaled`).
pub(crate) const DOUBLE_WALL_AREA: f64 = 0.25 * std::f64::consts::PI * 25.0;

/// How supports are built (`support_type`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// Columns straight down, squared off to a grid and filled with lines.
    Normal,
    /// Thin branches from many points under the overhang that lean
    /// together into trunks on their way down.
    Tree,
    /// The same by the reference's older generator, points carried down
    /// layer by layer.
    OlderTree(OlderTree),
}

impl Style {
    pub fn is_tree(self) -> bool {
        self != Self::Normal
    }
}

/// `support_style`, where it names one of the older tree styles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OlderTree {
    /// Branches that join as early as they can, from the bed up.
    Slim,
    /// Branches that lean to the middle of their neighbours.
    Strong,
    /// Under what is wide and has nothing of the part beneath it, an area
    /// as wide, filled like a normal support.
    Hybrid,
}

/// What a support's body is filled with (`support_base_pattern`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pattern {
    /// Lines, but for trees walls alone (a hybrid's wide areas have lines).
    Default,
    Lines,
    /// Lines, turned a quarter from each layer to the next.
    Grid,
    Honeycomb,
    /// Walls, and within them branches that grow from the walls to hold up
    /// what lies over them: the older trees' alone.
    Lightning,
    /// Walls alone.
    Hollow,
}

/// The settings supports depend on. Defaults are the reference's
/// (PrintConfig.cpp). Lengths are in mm, angles in degrees.
#[derive(Clone, Debug, PartialEq)]
pub struct SupportSettings {
    pub enabled: bool,
    /// The fins there are to be beside the part, with supports or without
    /// (`support_fins`).
    pub fins: Option<FinSettings>,
    /// The walls there are to be under what hangs over, likewise
    /// (`support_fin_walls`).
    pub walls: Option<WallSettings>,
    /// The fins there are to be at the corners of the first layer, likewise
    /// (`brim_fins`).
    pub brim_fins: Option<BrimFinSettings>,
    /// The stabilizers there are to be beside the part, with supports or
    /// without (`stabilizer_supports`).
    pub stabilizers: Option<StabilizerSettings>,
    /// Tines from the supports to the part, where there are to be any
    /// (`support_anchors`).
    pub anchors: Option<AnchorSettings>,
    pub style: Style,
    /// Normal supports keep to the outline of what they hold up instead of
    /// being squared off to a grid (`support_style` "snug").
    pub snug: bool,
    /// What dense layers are laid in (`support_interface_pattern`).
    pub interface_pattern: InterfacePattern,
    /// Whether and how their tops are ironed (`support_ironing`).
    pub ironing: Option<SupportIroning>,
    /// A surface rising at less than this angle from level is held up;
    /// zero to go by `threshold_overlap` instead.
    pub threshold_angle: f64,
    /// How much of a wall must rest on the layer below for it to need no
    /// support, when no angle is set.
    pub threshold_overlap: FloatOrPercent,
    /// Only hold up what has nothing of the part beneath it.
    pub on_build_plate_only: bool,
    pub remove_small_overhang: bool,
    /// Gap beside a support, from the part on the same layer.
    pub xy_distance: f64,
    /// The same on the first layer, where the support spreads out.
    pub first_layer_gap: f64,
    /// Air left between the top of a support and what it holds up, and
    /// between the part and a support resting on it.
    pub top_z_distance: f64,
    pub bottom_z_distance: f64,
    /// Gap between the lines of the sparse body of a support.
    pub base_spacing: f64,
    /// Direction of those lines; the dense top runs across them.
    pub angle: f64,
    /// How many layers at the top of a support are dense, the contact included.
    pub interface_top_layers: usize,
    /// Gap between the lines of the dense top.
    pub interface_spacing: f64,
    /// Normal supports: the top contact edged with a loop where it faces
    /// the overhang (`support_interface_loop_pattern`).
    pub interface_loops: bool,
    /// The filaments of a support's body and of its dense layers, from 1;
    /// 0 for whichever is in use (`support_filament`,
    /// `support_interface_filament`).
    pub filament: usize,
    pub interface_filament: usize,
    /// Whether the two are not one. Found where supports are made, from what
    /// the part is printed in ([`crate::Annotations::printed_in`]).
    pub two_filaments: bool,
    /// The dense layers under the topmost woven into the body
    /// (`support_interface_interlock`).
    pub interlock: Option<crate::Interlock>,
    /// How many layers at the foot of a support that stands on the part
    /// are dense, and the gap between their lines.
    pub interface_bottom_layers: usize,
    pub bottom_interface_spacing: f64,
    /// Grows every overhang sideways before it is supported.
    pub expansion: f64,
    /// On the first layer a support is this dense and this much wider.
    pub first_layer_density: f64,
    pub first_layer_expansion: f64,
    /// How many layers of raft the part stands on, supports or none; the
    /// air left between the two, and how much wider than the part it is.
    pub raft_layers: usize,
    pub raft_contact_distance: f64,
    pub raft_expansion: f64,
    /// Whether support layers may keep other heights than the part's.
    /// Here only the gap over a raft goes by it.
    pub independent_layer_height: bool,
    /// Tree supports: how thick a branch is at its tip and once grown, how
    /// much thicker it gets on the way down (an angle), how far it may
    /// lean from upright (usually, and at most), how thickly tips are set
    /// under an overhang, and how many walls a branch has (0 for one, two
    /// where it is thick).
    pub tree_tip_diameter: f64,
    pub tree_branch_diameter: f64,
    pub tree_branch_diameter_angle: f64,
    pub tree_angle_slow: f64,
    pub tree_branch_angle: f64,
    pub tree_top_rate: f64,
    pub tree_wall_count: usize,
    /// Organic trees: how far apart tips are set where no roof is over
    /// them (`tree_support_branch_distance_organic`; the plain
    /// `tree_support_branch_distance` belongs to the older tree styles).
    pub tree_branch_distance: f64,
    /// Only cantilevers and parts that start in mid-air are held up.
    /// The older styles: a branch's foot is as wide as it is tall enough
    /// to need (`tree_support_auto_brim`), or by this much on every side.
    pub tree_auto_brim: bool,
    pub tree_brim_width: f64,
    /// Half of it is the least the points within an overhang are apart.
    pub max_bridge_length: f64,
    pub base_pattern: Pattern,
    /// How far apart lightning's branches are goes by the width of the
    /// part's sparse infill lines (`sparse_infill_line_width`), as in the
    /// reference.
    pub sparse_infill_line_width: FloatOrPercent,
    pub critical_regions_only: bool,
    /// Whether overhangs are found by themselves (`support_type` ends in
    /// "(auto)"); with "(manual)" only what support enforcers and paint
    /// ask for is held up.
    pub auto: bool,
    /// On how many layers from the first everything the layer below does not
    /// carry is held up, whatever the angle (`enforce_support_layers`), with
    /// "(manual)" supports and with supports off as well.
    pub enforced_layers: usize,
    /// With `top_z_overrides_xy_distance` the gap beside a support is
    /// held to the gap above it (at least 0.2 mm).
    pub top_z_overrides_xy: bool,
    /// The print's `resolution` and the thinnest feature it keeps
    /// (`min_feature_size`, a share of the nozzle), in mm.
    pub resolution: f64,
    pub min_feature_size: FloatOrPercent,
    /// The bed's outline in bed coordinates, mm; supports are kept on it.
    pub bed: Vec<(f64, f64)>,
    pub support_line_width: FloatOrPercent,
    pub line_width: FloatOrPercent,
    pub initial_layer_line_width: FloatOrPercent,
    pub outer_wall_line_width: FloatOrPercent,
    pub nozzle_diameter: f64,
    /// The line of the dense layers where another nozzle is chosen for them
    /// than for the bodies, whose widths are above; put in by
    /// [`crate::generate_with`].
    pub(crate) dense_line: Option<DenseLine>,
    /// Settings present in the input that are not honoured, each with what
    /// is done instead.
    pub unsupported: Vec<String>,
}

/// The nozzle the dense layers are laid from, and its widths.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DenseLine {
    pub support_line_width: FloatOrPercent,
    pub line_width: FloatOrPercent,
    pub nozzle_diameter: f64,
}

impl Default for SupportSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            fins: None,
            walls: None,
            brim_fins: None,
            stabilizers: None,
            anchors: None,
            style: Style::Normal,
            snug: false,
            interface_pattern: InterfacePattern::Auto,
            ironing: None,
            threshold_angle: 30.0,
            threshold_overlap: FloatOrPercent::Percent(50.0),
            on_build_plate_only: false,
            remove_small_overhang: true,
            xy_distance: 0.35,
            first_layer_gap: 0.2,
            top_z_distance: 0.2,
            bottom_z_distance: 0.2,
            base_spacing: 2.5,
            angle: 0.0,
            interface_top_layers: 3,
            interface_spacing: 0.5,
            interface_loops: false,
            filament: 0,
            interface_filament: 0,
            two_filaments: false,
            interlock: None,
            interface_bottom_layers: 0,
            bottom_interface_spacing: 0.5,
            expansion: 0.0,
            first_layer_density: 0.9,
            first_layer_expansion: 2.0,
            raft_layers: 0,
            raft_contact_distance: 0.1,
            raft_expansion: 1.5,
            independent_layer_height: false,
            tree_tip_diameter: 0.8,
            tree_branch_diameter: 2.0,
            tree_branch_diameter_angle: 5.0,
            tree_angle_slow: 25.0,
            tree_branch_angle: 40.0,
            tree_top_rate: 0.3,
            tree_wall_count: 0,
            tree_branch_distance: 1.0,
            tree_auto_brim: true,
            tree_brim_width: 3.0,
            max_bridge_length: 10.0,
            base_pattern: Pattern::Default,
            sparse_infill_line_width: FloatOrPercent::Value(0.0),
            critical_regions_only: false,
            auto: true,
            enforced_layers: 0,
            top_z_overrides_xy: false,
            resolution: 0.01,
            min_feature_size: FloatOrPercent::Percent(25.0),
            bed: Vec::new(),
            support_line_width: FloatOrPercent::Value(0.0),
            line_width: FloatOrPercent::Value(0.4),
            initial_layer_line_width: FloatOrPercent::Value(0.4),
            outer_wall_line_width: FloatOrPercent::Value(0.4),
            nozzle_diameter: 0.4,
            dense_line: None,
            unsupported: Vec::new(),
        }
    }
}

/// How the tops of supports are ironed, if they are (SupportParameters.hpp,
/// from `support_ironing` on).
fn ironing(
    settings: &Settings,
    unsupported: &mut Vec<String>,
) -> Result<Option<SupportIroning>, ConfigError> {
    if settings.flag("support_ironing")? != Some(true) {
        return Ok(None);
    }
    let number = |key: &str, default: f64| -> Result<f64, ConfigError> {
        Ok(settings.float(key)?.unwrap_or(default).max(0.0))
    };
    let flow = match settings.float_or_percent("support_ironing_flow")? {
        Some(FloatOrPercent::Percent(percent) | FloatOrPercent::Value(percent)) => percent / 100.0,
        None => 0.1,
    };
    let loops = match settings.text("support_ironing_pattern") {
        None | Some("rectilinear") => false,
        Some("concentric") => true,
        Some(other) => {
            unsupported.push(format!(
                "support_ironing_pattern \"{other}\": not a pattern supports are ironed in; \
                 straight lines are laid"
            ));
            false
        }
    };
    if flow <= 0.0 {
        unsupported.push(
            "support_ironing_flow \"0\": without any flow the tops of supports are not ironed"
                .to_owned(),
        );
        return Ok(None);
    }
    Ok(Some(SupportIroning {
        loops,
        flow,
        // PrintConfig.hpp `IRONING_SPACING_MIN`.
        spacing: number("support_ironing_spacing", 0.1)?.max(0.05),
        inset: number("support_ironing_inset", 0.0)?,
        direction: number("support_ironing_direction", 0.0)?,
    }))
}

impl SupportSettings {
    /// Reads what is present; anything absent keeps its default.
    pub fn from_settings(settings: &Settings) -> Result<Self, ConfigError> {
        let defaults = Self::default();
        let mut unsupported = Vec::new();
        let number = |key: &str, default: f64| -> Result<f64, ConfigError> {
            Ok(settings.float(key)?.unwrap_or(default))
        };
        let width = |key: &str, default| {
            settings
                .float_or_percent(key)
                .map(|found| found.unwrap_or(default))
        };
        let flag = |key: &str, default: bool| -> Result<bool, ConfigError> {
            Ok(settings.flag(key)?.unwrap_or(default))
        };
        let count = |key: &str, default: usize| -> Result<usize, ConfigError> {
            Ok(settings
                .integer(key)?
                .map_or(default, |found| usize::try_from(found).unwrap_or(0)))
        };

        // Layers held up in any case have supports with them switched off
        // too (PrintObject.hpp `has_support`).
        let switched_on = flag("enable_support", defaults.enabled)?;
        let enforced_layers = count("enforce_support_layers", defaults.enforced_layers)?;
        let wanted = switched_on || enforced_layers > 0;
        let raft_layers = count("raft_layers", defaults.raft_layers)?;
        let mut enabled = wanted;
        let mut style = defaults.style;
        let mut auto = defaults.auto;
        if wanted {
            match settings.text("support_type") {
                None | Some("normal(auto)") => {}
                Some("tree(auto)") => style = Style::Tree,
                // Only where enforcers and paint ask (TreeSupport.cpp and
                // SupportMaterial.cpp: `is_auto(stype)`).
                Some("normal(manual)") => auto = false,
                Some("tree(manual)") => {
                    style = Style::Tree;
                    auto = false;
                }
                Some(other) => {
                    unsupported.push(format!(
                        "support_type \"{other}\": not a support type this engine knows; \
                         NO supports are generated"
                    ));
                    enabled = false;
                }
            }
            // Those layers and no others: the reference looks at the type
            // alone and holds up the whole object with one that is "(auto)"
            // (TreeSupport.cpp `is_auto(stype)`).
            auto &= switched_on;
        } else if raft_layers > 0
            && (settings.text("support_type")).is_some_and(|kind| kind.starts_with("tree"))
        {
            // A raft with no supports is laid as that kind's.
            style = Style::Tree;
        }
        // By the older generator, whose branches have settings of their own.
        let older = match settings.text("support_style") {
            _ if style != Style::Tree => None,
            Some("tree_slim") => Some(OlderTree::Slim),
            Some("tree_strong") => Some(OlderTree::Strong),
            Some("tree_hybrid") => Some(OlderTree::Hybrid),
            _ => None,
        };
        if let Some(older) = older {
            style = Style::OlderTree(older);
        }
        // An organic tree's key, or the older styles' one.
        let branch = |key: &'static str, organic: &'static str| match older {
            Some(_) => key,
            None => organic,
        };
        if enabled {
            // A style this engine has one answer for is noted when the
            // profile names another.
            match (style, settings.text("support_style")) {
                (_, None | Some("default")) | (Style::Normal, Some("grid" | "snug")) => {}
                (Style::Tree, Some("organic")) | (Style::OlderTree(_), _) => {}
                (Style::Normal, Some(other)) => unsupported.push(format!(
                    "support_style \"{other}\": normal supports are squared off to a grid"
                )),
                // The reference has the default style for one that is not a
                // tree's (SupportParameters.hpp).
                (Style::Tree, Some("grid" | "snug")) => {}
                (Style::Tree, Some(other)) => unsupported.push(format!(
                    "support_style \"{other}\": not a style this engine knows; organic trees \
                     are built"
                )),
            }
        }
        if enabled {
            // Organic trees are built on the part's layers whatever this
            // says, in the reference too. The older trees have layers of
            // their own there.
            if style != Style::Tree
                && let Some(value) = settings.text("independent_support_layer_height")
                && value != "0"
            {
                unsupported.push(format!(
                    "independent_support_layer_height \"{value}\": support layers are the \
                     part's layers"
                ));
            }
            // What the reference lays lines for as well, most of it with a
            // warning (Print.cpp `validate`).
            let pattern = settings.text("support_base_pattern");
            if let Some(value) = pattern
                && match value {
                    "default" | "rectilinear" | "honeycomb" => false,
                    "hollow" => style == Style::Normal,
                    "lightning" => older.is_none(),
                    "rectilinear-grid" => older.is_some(),
                    _ => true,
                }
            {
                unsupported.push(format!(
                    "support_base_pattern \"{value}\": supports of this kind are filled with \
                     straight lines instead"
                ));
            }
        }
        // A share of full density, written as a percentage.
        let density = match settings.float_or_percent("raft_first_layer_density")? {
            Some(FloatOrPercent::Percent(percent) | FloatOrPercent::Value(percent)) => {
                percent / 100.0
            }
            None => defaults.first_layer_density,
        };
        let top_layers = count(
            "support_interface_top_layers",
            defaults.interface_top_layers,
        )?;
        // -1 stands for "as many as at the top".
        let bottom_layers = match settings.integer("support_interface_bottom_layers")? {
            Some(-1) => top_layers,
            Some(layers) => usize::try_from(layers).unwrap_or(0),
            None => defaults.interface_bottom_layers,
        };
        // Dense layers right against the part come off by dissolving, so a
        // dense foot under them stands on it as closely (Slicing.cpp
        // `zero_gap_interface_bottom`).
        let top_z_distance = number("support_top_z_distance", defaults.top_z_distance)?;
        let bottom_z_distance = match top_z_distance == 0.0 && bottom_layers > 0 {
            true => 0.0,
            false => number("support_bottom_z_distance", defaults.bottom_z_distance)?,
        };
        let interface_pattern = match settings.text("support_interface_pattern") {
            None => InterfacePattern::Auto,
            Some(name) => InterfacePattern::named(name).unwrap_or_else(|| {
                unsupported.push(format!(
                    "support_interface_pattern \"{name}\": not a pattern this engine knows; \
                     straight lines are laid"
                ));
                InterfacePattern::Auto
            }),
        };
        let ironing = ironing(settings, &mut unsupported)?;
        let interlock = crate::Interlock::from_settings(settings, top_layers, &mut unsupported)?;
        Ok(Self {
            enabled,
            fins: match settings.text("support_fins") {
                None | Some("off" | "0" | "") => None,
                Some(_) => Some(FinSettings::from_settings(settings)?),
            },
            walls: WallSettings::from_settings(settings)?,
            brim_fins: BrimFinSettings::from_settings(settings)?,
            stabilizers: StabilizerSettings::from_settings(settings)?,
            anchors: match wanted {
                true => AnchorSettings::from_settings(settings)?,
                false => None,
            },
            style,
            snug: style == Style::Normal && settings.text("support_style") == Some("snug"),
            interface_pattern,
            ironing,
            threshold_angle: number("support_threshold_angle", defaults.threshold_angle)?,
            threshold_overlap: width("support_threshold_overlap", defaults.threshold_overlap)?,
            on_build_plate_only: flag("support_on_build_plate_only", false)?,
            remove_small_overhang: flag(
                "support_remove_small_overhang",
                defaults.remove_small_overhang,
            )?,
            xy_distance: number("support_object_xy_distance", defaults.xy_distance)?,
            first_layer_gap: number("support_object_first_layer_gap", defaults.first_layer_gap)?,
            top_z_distance,
            bottom_z_distance,
            base_spacing: number("support_base_pattern_spacing", defaults.base_spacing)?,
            angle: number("support_angle", defaults.angle)?,
            interface_top_layers: top_layers,
            interface_spacing: number("support_interface_spacing", defaults.interface_spacing)?,
            interface_loops: flag("support_interface_loop_pattern", defaults.interface_loops)?,
            filament: count("support_filament", defaults.filament)?,
            interface_filament: count("support_interface_filament", defaults.interface_filament)?,
            two_filaments: false,
            interlock,
            interface_bottom_layers: bottom_layers,
            bottom_interface_spacing: number(
                "support_bottom_interface_spacing",
                defaults.bottom_interface_spacing,
            )?,
            expansion: number("support_expansion", defaults.expansion)?,
            first_layer_density: density,
            first_layer_expansion: number(
                "raft_first_layer_expansion",
                defaults.first_layer_expansion,
            )?,
            // A raft is laid under the part whether or not it has supports
            // (Slicing.cpp `create_from_config`).
            raft_layers,
            raft_contact_distance: number("raft_contact_distance", defaults.raft_contact_distance)?,
            raft_expansion: number("raft_expansion", defaults.raft_expansion)?,
            independent_layer_height: flag(
                "independent_support_layer_height",
                defaults.independent_layer_height,
            )?,
            tree_tip_diameter: number("tree_support_tip_diameter", defaults.tree_tip_diameter)?,
            tree_branch_diameter: number(
                branch(
                    "tree_support_branch_diameter",
                    "tree_support_branch_diameter_organic",
                ),
                if older.is_some() {
                    5.0
                } else {
                    defaults.tree_branch_diameter
                },
            )?,
            tree_branch_diameter_angle: number(
                "tree_support_branch_diameter_angle",
                defaults.tree_branch_diameter_angle,
            )?,
            tree_angle_slow: number("tree_support_angle_slow", defaults.tree_angle_slow)?,
            tree_branch_angle: number(
                branch(
                    "tree_support_branch_angle",
                    "tree_support_branch_angle_organic",
                ),
                defaults.tree_branch_angle,
            )?,
            tree_top_rate: match settings.float_or_percent("tree_support_top_rate")? {
                Some(FloatOrPercent::Percent(percent) | FloatOrPercent::Value(percent)) => {
                    percent / 100.0
                }
                None => defaults.tree_top_rate,
            },
            tree_wall_count: count("tree_support_wall_count", defaults.tree_wall_count)?,
            tree_branch_distance: number(
                branch(
                    "tree_support_branch_distance",
                    "tree_support_branch_distance_organic",
                ),
                if older.is_some() {
                    5.0
                } else {
                    defaults.tree_branch_distance
                },
            )?,
            tree_auto_brim: flag("tree_support_auto_brim", defaults.tree_auto_brim)?,
            tree_brim_width: number("tree_support_brim_width", defaults.tree_brim_width)?,
            max_bridge_length: number("max_bridge_length", defaults.max_bridge_length)?,
            base_pattern: match settings.text("support_base_pattern") {
                None | Some("default") => Pattern::Default,
                Some("hollow") if style != Style::Normal => Pattern::Hollow,
                Some("honeycomb") => Pattern::Honeycomb,
                Some("rectilinear-grid") if older.is_none() => Pattern::Grid,
                Some("lightning") if older.is_some() => Pattern::Lightning,
                Some(_) => Pattern::Lines,
            },
            sparse_infill_line_width: width(
                "sparse_infill_line_width",
                defaults.sparse_infill_line_width,
            )?,
            critical_regions_only: flag(
                "support_critical_regions_only",
                defaults.critical_regions_only,
            )?,
            auto,
            enforced_layers,
            top_z_overrides_xy: flag("top_z_overrides_xy_distance", defaults.top_z_overrides_xy)?,
            resolution: number("resolution", defaults.resolution)?,
            min_feature_size: width("min_feature_size", defaults.min_feature_size)?,
            bed: settings
                .texts("printable_area")
                .map(|corners| {
                    corners
                        .iter()
                        .filter_map(|corner| {
                            let (x, y) = corner.trim().split_once('x')?;
                            Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
                        })
                        .collect()
                })
                .unwrap_or_default(),
            support_line_width: width("support_line_width", defaults.support_line_width)?,
            line_width: width("line_width", defaults.line_width)?,
            initial_layer_line_width: width(
                "initial_layer_line_width",
                defaults.initial_layer_line_width,
            )?,
            outer_wall_line_width: width("outer_wall_line_width", defaults.outer_wall_line_width)?,
            nozzle_diameter: settings
                .floats("nozzle_diameter")?
                .and_then(|nozzles| nozzles.first().copied().flatten())
                .unwrap_or(defaults.nozzle_diameter),
            dense_line: None,
            unsupported,
        })
    }

    /// Whether a bottom surface over air lies on supports without a gap, and
    /// so is no bridge (PrintObject.cpp `detect_surfaces_type`,
    /// `bottom_is_fully_supported`): with supports that go everywhere they
    /// are needed, `settings` leaving no bridge without.
    pub fn holds_bottoms_up(&self, settings: &Settings) -> Result<bool, ConfigError> {
        Ok(self.enabled
            && self.auto
            && self.top_z_distance == 0.0
            && match self.style {
                Style::Normal => settings.flag("bridge_no_support")? != Some(true),
                Style::Tree | Style::OlderTree(_) => {
                    self.interface_top_layers > 0
                        && settings.float("max_bridge_length")?.unwrap_or(10.0) == 0.0
                        && !self.critical_regions_only
                }
            })
    }

    /// With what the object itself is printed in, filaments from 1, which is
    /// what a support's filament of 0 comes to where it is only one
    /// (SupportParameters.hpp, `can_merge_support_regions`).
    ///
    /// Not as the reference, which counts the object's from 0 there and the
    /// support's from 1, so that it takes the filament before for the same.
    pub(crate) fn printed_in(&mut self, object: &[usize]) {
        let own = |filament: usize| match (filament, object) {
            (0, [only]) => *only,
            _ => filament,
        };
        self.two_filaments = own(self.filament) != own(self.interface_filament);
    }

    /// Has `lines`, dense ones, laid in the filament of these settings.
    pub(crate) fn asks_for(&self, lines: &mut [ExtrusionPath]) {
        for line in lines {
            let asked = match self.interface_filament {
                0 => crate::ANY,
                filament => filament as u32,
            };
            line.part = asked | crate::round(line.part);
        }
    }

    fn widths(&self) -> LineWidths {
        LineWidths {
            line_width: self.line_width,
            initial_layer_line_width: self.initial_layer_line_width,
            nozzle_diameter: self.nozzle_diameter,
        }
    }

    /// Whether anything is laid as support but for a raft: supports, or what
    /// stands beside the part without them (`has_support`,
    /// `has_support_addons`).
    pub fn lays(&self) -> bool {
        self.enabled || self.stands_beside()
    }

    /// Whether anything is to stand beside the part that is laid as support
    /// but needs none (`has_support_addons`).
    pub fn stands_beside(&self) -> bool {
        self.fins.is_some()
            || self.walls.is_some()
            || self.brim_fins.is_some()
            || self.stabilizers.is_some()
    }

    /// A support line on a layer `height` mm thick: `support_line_width`,
    /// or the general width, or the first layer's own on the first layer,
    /// or as wide as the nozzle where none of them is set
    /// (Flow.cpp `support_material_flow`).
    pub fn flow(&self, height: f64, first_layer: bool) -> Result<Flow, FlowError> {
        Flow::from_widths(
            &self.widths(),
            self.support_line_width,
            Flow::auto_support_width(self.nozzle_diameter),
            height,
            first_layer,
        )
    }

    /// A line of the dense layers, `height` mm high, above the first layer:
    /// of the nozzle chosen for them (Flow.cpp
    /// `support_material_interface_flow`), and a body's where there are no
    /// dense layers at all (SupportParameters.hpp).
    pub(crate) fn dense_flow(&self, height: f64) -> Result<Flow, FlowError> {
        let dense = self.interface_top_layers > 0 || self.interface_bottom_layers > 0;
        match self.dense_line.filter(|_| dense) {
            Some(line) => Self {
                support_line_width: line.support_line_width,
                line_width: line.line_width,
                nozzle_diameter: line.nozzle_diameter,
                ..self.clone()
            }
            .flow(height, false),
            None => self.flow(height, false),
        }
    }

    /// Why an organic tree cannot be laid as set, if it cannot: a branch
    /// is a loop of the support line, so a tip has to be as thick as the
    /// line is wide, a branch as two of them and as its tip (Print.cpp
    /// `validate`). `nozzles` are the diameters of those that lay supports,
    /// the narrowest line of which counts; `height` is the layers'.
    ///
    /// The reference asks it of a raft with no supports too, which has no
    /// branches.
    pub fn branch_fault(&self, height: f64, nozzles: &[f64]) -> Result<Option<String>, FlowError> {
        if !self.enabled || self.style != Style::Tree {
            return Ok(None);
        }
        let mut line = f64::INFINITY;
        for nozzle in nozzles {
            let with = Self {
                nozzle_diameter: *nozzle,
                ..self.clone()
            };
            line = line.min(with.flow(height, false)?.width);
        }
        if !line.is_finite() {
            line = self.flow(height, false)?.width;
        }
        let (tip, branch) = (self.tree_tip_diameter, self.tree_branch_diameter);
        let mm = |value: f64| (value * 1000.0).round() / 1000.0;
        // The reference's `EPSILON`.
        let thinner = |thick: f64, than: f64| thick < than - 1e-4;
        Ok(if thinner(tip, line) {
            Some(format!(
                "Organic support tips of {} mm (tree_support_tip_diameter) are thinner than the \
                 support line of {} mm (support_line_width). Set the tip diameter to at least \
                 {} mm, or a narrower support line.",
                mm(tip),
                mm(line),
                mm(line)
            ))
        } else if thinner(branch, 2.0 * line) {
            Some(format!(
                "Organic support branches of {} mm (tree_support_branch_diameter_organic) are \
                 thinner than two support lines of {} mm (support_line_width). Set the branch \
                 diameter to at least {} mm, or a narrower support line.",
                mm(branch),
                mm(line),
                mm(2.0 * line)
            ))
        } else if branch < tip {
            Some(format!(
                "Organic support branches of {} mm (tree_support_branch_diameter_organic) are \
                 thinner than their tips of {} mm (tree_support_tip_diameter). Set the branch \
                 diameter to at least {} mm, or a smaller tip diameter.",
                mm(branch),
                mm(tip),
                mm(tip)
            ))
        } else {
            None
        })
    }

    /// The width of the part's sparse infill lines, in mm.
    pub(crate) fn sparse_infill_width(&self) -> f64 {
        [self.sparse_infill_line_width, self.line_width]
            .map(|width| width.resolve(self.nozzle_diameter))
            .into_iter()
            .find(|width| *width > 0.0)
            .unwrap_or_else(|| Flow::auto_width(self.nozzle_diameter))
    }

    /// How the lines of a body are laid, `lines` being how straight ones
    /// within a wall are (SupportParameters.hpp `base_fill_pattern`).
    pub(crate) fn body_laid(&self, lines: Laid) -> Laid {
        match self.base_pattern {
            Pattern::Honeycomb => Laid::Cells,
            _ if self.tree_wall_count > 0 => lines,
            _ => Laid::Base,
        }
    }

    /// How far a support keeps from the part beside it, in mm: no more than
    /// from the part over it with `top_z_overrides_xy_distance`
    /// (SupportParameters.hpp, `gap_xy`).
    pub(crate) fn gap_beside(&self) -> f64 {
        if self.top_z_overrides_xy {
            self.xy_distance.min(self.top_z_distance.max(0.2))
        } else {
            self.xy_distance
        }
    }

    /// The direction of a body's lines, in degrees, with `under` layers of
    /// it beneath them.
    pub(crate) fn body_angle(&self, under: usize) -> f64 {
        match self.base_pattern {
            Pattern::Grid if under % 2 == 1 => self.angle + 90.0,
            _ => self.angle,
        }
    }

    /// The area, in mm², over which a branch gets a second wall.
    pub(crate) fn double_wall_over(&self) -> f64 {
        match self.tree_wall_count {
            0 => DOUBLE_WALL_AREA,
            1 => f64::MAX,
            _ => 0.0,
        }
    }

    /// Width of the part's outer wall, which overhangs are measured against.
    pub(crate) fn wall_width(&self, height: f64) -> Result<f64, FlowError> {
        Ok(Flow::from_widths(
            &self.widths(),
            self.outer_wall_line_width,
            Flow::auto_width(self.nozzle_diameter),
            height,
            false,
        )?
        .width)
    }
}
