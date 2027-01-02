//! Settings that belong to one object, one part or one region of a print:
//! the reference's region model (PrintApply.cpp `generate_print_object_regions`,
//! PrintObject.cpp `region_config_from_model_volume`).
//!
//! The reference slices each object by itself and gives every set of its
//! volumes that share one region config a `PrintRegion`; each stage reads
//! a region-level option from the region and an object-level one from the
//! object. Here everything on a plate is sliced together, and each layer
//! is shared out among keys, a key standing for one region: a filament
//! number for a region with the plate's settings in that filament, as it
//! always was, and a number from [`BASE`] up for one with settings of its
//! own. Each stage that reads region-level settings reads them from the
//! region's own [`Settings`] (the plate's with the region's laid over
//! them), so a plate without settings of its own anywhere has one region
//! per filament, keyed by its number, and slices as it did before.

use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, OnceLock},
};

use edge_config::{Reads, Settings, Value};

use crate::features::Features;

/// The first key of a region with settings of its own. Below it, a key is
/// a filament number and its region has the plate's settings.
pub(crate) const BASE: usize = 1 << 20;

/// The settings of the reference's `PrintObjectConfig` (PrintConfig.hpp),
/// which an object may set for itself, in order of name.
pub const OBJECT_KEYS: [&str; 276] = [
    "apply_scarf_seam_on_circles",
    "bridge_acceleration",
    "bridge_no_support",
    "brim_ears_detection_length",
    "brim_ears_max_angle",
    "brim_ears_outer_only",
    "brim_filament_id",
    "brim_fin_corner_angle",
    "brim_fin_corner_radius",
    "brim_fin_count",
    "brim_fin_gap",
    "brim_fin_height",
    "brim_fin_radius",
    "brim_fin_web_gap",
    "brim_fin_web_layout",
    "brim_fin_web_offset",
    "brim_fin_web_width",
    "brim_fins",
    "brim_flow_ratio",
    "brim_object_gap",
    "brim_type",
    "brim_use_efc_outline",
    "brim_width",
    "calib_flowrate_topinfill_special_order",
    "circle_compensation_manual_offset",
    "curved_tops_dev_allow_by_object",
    "curved_tops_dev_allow_material_beside",
    "curved_tops_dev_allow_multi_filament",
    "curved_tops_dev_allow_multiple_objects",
    "curved_tops_dev_allow_raft",
    "curved_tops_dev_allow_supports_in_reach",
    "curved_tops_dev_allow_tall_skirt",
    "curved_tops_dev_allow_unverified_head",
    "curved_tops_dev_allow_variable_layer_height",
    "curved_tops_dev_allow_z_contouring",
    "curved_tops_dev_angle_ceiling",
    "curved_tops_dev_clearance_margin",
    "curved_tops_dev_contact_warning_only",
    "curved_tops_dev_flank_margin",
    "curved_tops_dev_head_lowest_part",
    "curved_tops_dev_land_tolerance",
    "curved_tops_dev_nozzle_tolerance_unrecorded",
    "curved_tops_dev_reach_margin",
    "curved_tops_dev_safe_lift",
    "curved_tops_dev_speed_cap",
    "curved_tops_dev_wipe_speed_cap",
    "curved_tops_enabled",
    "curved_tops_layers",
    "curved_tops_max_angle",
    "curved_tops_nozzle_tolerance",
    "curved_tops_pattern",
    "default_acceleration",
    "default_jerk",
    "default_junction_deviation",
    "detect_narrow_internal_solid_infill",
    "dont_filter_internal_bridges",
    "elefant_foot_compensation",
    "elefant_foot_compensation_layers",
    "elefant_foot_layers_density",
    "enable_circle_compensation",
    "enable_extra_bridge_layer",
    "enable_support",
    "enforce_support_layers",
    "first_layer_travel_acceleration",
    "first_layer_travel_jerk",
    "flush_into_infill",
    "flush_into_objects",
    "flush_into_support",
    "flush_light_wall_brightness",
    "flush_light_wall_depth",
    "flush_light_wall_protection",
    "gap_fill_target",
    "image_fill_detail",
    "image_fill_params",
    "infill_jerk",
    "initial_layer_acceleration",
    "initial_layer_jerk",
    "initial_layer_min_bead_width",
    "initial_layer_travel_acceleration",
    "inner_wall_acceleration",
    "inner_wall_jerk",
    "inset_depth",
    "inset_depth_2",
    "inset_depth_3",
    "inset_depth_4",
    "inset_edge_wall",
    "interface_shells",
    "interlocking_beam",
    "interlocking_beam_layer_count",
    "interlocking_beam_width",
    "interlocking_boundary_avoidance",
    "interlocking_depth",
    "interlocking_orientation",
    "internal_bridge_density",
    "internal_solid_infill_acceleration",
    "layer_height",
    "line_width",
    "make_overhang_printable_angle",
    "make_overhang_printable_hole_size",
    "max_bridge_length",
    "min_bead_width",
    "min_even_wall_line_width",
    "min_feature_size",
    "min_length_factor",
    "min_odd_wall_line_width",
    "mmu_segmented_region_interlocking_depth",
    "mmu_segmented_region_max_width",
    "nozzle_support_line_width",
    "obj_additional_cooling_fan_speed",
    "obj_close_fan_the_first_x_layers",
    "obj_deretraction_speed",
    "obj_dont_slow_down_outer_wall",
    "obj_fan_cooling_layer_time",
    "obj_fan_max_speed",
    "obj_fan_min_speed",
    "obj_filament_max_volumetric_speed",
    "obj_full_fan_speed_layer",
    "obj_internal_bridge_fan_speed",
    "obj_ironing_fan_speed",
    "obj_nozzle_temperature_delta",
    "obj_optional_cooling_fan_speed",
    "obj_overhang_fan_speed",
    "obj_overhang_fan_threshold",
    "obj_override_filament",
    "obj_pressure_advance",
    "obj_retract_before_wipe",
    "obj_retract_lift_above",
    "obj_retract_lift_below",
    "obj_retraction_length",
    "obj_retraction_minimum_travel",
    "obj_retraction_speed",
    "obj_slow_down_for_layer_cooling",
    "obj_slow_down_layer_time",
    "obj_slow_down_min_speed",
    "obj_support_material_interface_fan_speed",
    "obj_temperature_change_in_layers",
    "obj_wipe",
    "obj_wipe_distance",
    "obj_z_hop",
    "obj_z_hop_types",
    "object_prime_tower",
    "outer_wall_acceleration",
    "outer_wall_jerk",
    "overhang_ramp_acceleration",
    "paint_depth_mm",
    "paint_depth_mode",
    "paint_depth_solid_interfaces",
    "paint_depth_walls",
    "paint_infill_override",
    "precise_z_height",
    "prime_tower_offset_x",
    "prime_tower_offset_y",
    "raft_contact_distance",
    "raft_expansion",
    "raft_first_layer_density",
    "raft_first_layer_expansion",
    "raft_layers",
    "seam_position",
    "seam_prefer_part_joints",
    "skirt_start_angle",
    "slice_closing_radius",
    "slicing_mode",
    "small_support_perimeter_speed",
    "small_support_perimeter_threshold",
    "sparse_infill_acceleration",
    "stabilizer_brace_max_span",
    "stabilizer_brace_max_unbraced",
    "stabilizer_bracing",
    "stabilizer_column_length",
    "stabilizer_column_min_height",
    "stabilizer_column_shape",
    "stabilizer_column_width",
    "stabilizer_infill_density",
    "stabilizer_infill_pattern",
    "stabilizer_max_island_width",
    "stabilizer_pillar_base_diameter",
    "stabilizer_pillar_diameter",
    "stabilizer_points_per_ring",
    "stabilizer_rib_grip_from",
    "stabilizer_rib_tine_spacing",
    "stabilizer_ring_spacing",
    "stabilizer_supports",
    "stabilizer_tip_diameter",
    "stabilizer_tip_gap",
    "stabilizer_wall_loops",
    "staggered_inner_seams",
    "support_anchor_count",
    "support_anchor_direction",
    "support_anchor_gap",
    "support_anchor_spacing",
    "support_anchor_tip_diameter",
    "support_anchors",
    "support_angle",
    "support_base_pattern",
    "support_base_pattern_spacing",
    "support_bottom_interface_spacing",
    "support_bottom_z_distance",
    "support_critical_regions_only",
    "support_expansion",
    "support_filament",
    "support_filament_matching",
    "support_fin_depth",
    "support_fin_gap",
    "support_fin_height",
    "support_fin_lean_side_only",
    "support_fin_spacing",
    "support_fin_thickness",
    "support_fin_tine_base_rows",
    "support_fin_tine_depth",
    "support_fin_tine_spacing",
    "support_fin_wall_cutouts",
    "support_fin_wall_spacing",
    "support_fin_walls",
    "support_fins",
    "support_interface_bottom_layers",
    "support_interface_filament",
    "support_interface_interlock",
    "support_interface_interlock_beam_lines",
    "support_interface_interlock_layers",
    "support_interface_loop_pattern",
    "support_interface_not_for_body",
    "support_interface_nozzle_temperature",
    "support_interface_pattern",
    "support_interface_spacing",
    "support_interface_speed",
    "support_interface_top_layers",
    "support_ironing",
    "support_ironing_direction",
    "support_ironing_flow",
    "support_ironing_inset",
    "support_ironing_pattern",
    "support_ironing_spacing",
    "support_ironing_speed",
    "support_line_width",
    "support_object_first_layer_gap",
    "support_object_xy_distance",
    "support_on_build_plate_only",
    "support_remove_small_overhang",
    "support_speed",
    "support_style",
    "support_threshold_angle",
    "support_threshold_overlap",
    "support_top_z_distance",
    "support_type",
    "thick_bridges",
    "thick_internal_bridges",
    "top_surface_acceleration",
    "top_surface_jerk",
    "travel_acceleration",
    "travel_jerk",
    "tree_support_angle_slow",
    "tree_support_auto_brim",
    "tree_support_branch_angle",
    "tree_support_branch_angle_organic",
    "tree_support_branch_diameter",
    "tree_support_branch_diameter_angle",
    "tree_support_branch_diameter_organic",
    "tree_support_branch_distance",
    "tree_support_branch_distance_organic",
    "tree_support_brim_width",
    "tree_support_tip_diameter",
    "tree_support_top_rate",
    "tree_support_wall_count",
    "under_top_infill_density",
    "under_top_infill_layers",
    "under_top_infill_min_width",
    "under_top_infill_scope",
    "wall_distribution_count",
    "wall_generator",
    "wall_maximum_deviation",
    "wall_maximum_resolution",
    "wall_transition_angle",
    "wall_transition_filter_deviation",
    "wall_transition_length",
    "xy_contour_compensation",
    "xy_hole_compensation",
];

/// The settings of the reference's `PrintRegionConfig` (PrintConfig.hpp),
/// which an object, a part, a modifier or a height range may set, in order
/// of name.
pub const REGION_KEYS: [&str; 224] = [
    "adaptive_infill_gradient",
    "adaptive_infill_interior_density",
    "adaptive_infill_mode",
    "align_infill_direction_to_model",
    "alternate_extra_wall",
    "bottom_color_penetration_layers",
    "bottom_layer_direction",
    "bottom_shell_layers",
    "bottom_shell_thickness",
    "bottom_solid_infill_flow_ratio",
    "bottom_surface_density",
    "bottom_surface_expansion",
    "bottom_surface_expansion_direction",
    "bottom_surface_expansion_margin",
    "bottom_surface_filament",
    "bottom_surface_fill_order",
    "bottom_surface_global_fill",
    "bottom_surface_pattern",
    "bridge_angle",
    "bridge_density",
    "bridge_expansion_extra",
    "bridge_fill_order",
    "bridge_flow",
    "bridge_global_fill",
    "bridge_line_width",
    "bridge_pattern",
    "bridge_speed",
    "cantilever_bridge_pattern",
    "center_of_surface_pattern",
    "counterbore_hole_bridging",
    "detect_overhang_wall",
    "detect_thin_wall",
    "enable_height_slowdown",
    "enable_overhang_speed",
    "ensure_vertical_shell_thickness",
    "extra_perimeters_on_overhangs",
    "extra_solid_infills",
    "filament_ironing_flow",
    "filament_ironing_inset",
    "filament_ironing_spacing",
    "filament_ironing_speed",
    "fill_multiline",
    "filter_out_gap_fill",
    "fine_detail",
    "fine_detail_speed",
    "first_layer_infill_first",
    "fuzzy_skin",
    "fuzzy_skin_first_layer",
    "fuzzy_skin_layers_between_ripple_offset",
    "fuzzy_skin_mode",
    "fuzzy_skin_noise_type",
    "fuzzy_skin_octaves",
    "fuzzy_skin_persistence",
    "fuzzy_skin_point_distance",
    "fuzzy_skin_ripple_offset",
    "fuzzy_skin_ripples_per_layer",
    "fuzzy_skin_scale",
    "fuzzy_skin_skip_overhangs",
    "fuzzy_skin_thickness",
    "gap_infill_speed",
    "gyroid_optimized",
    "hole_to_polyhole",
    "hole_to_polyhole_max_edges",
    "hole_to_polyhole_threshold",
    "hole_to_polyhole_twisted",
    "hollow_interior",
    "hollow_shell_thickness",
    "infill_anchor",
    "infill_anchor_max",
    "infill_combination",
    "infill_combination_max_layer_height",
    "infill_complete_top",
    "infill_direction",
    "infill_instead_top_bottom_surfaces",
    "infill_lock_depth",
    "infill_overhang_angle",
    "infill_shift_step",
    "infill_wall_overlap",
    "inner_wall_line_width",
    "inner_wall_speed",
    "internal_bridge_angle",
    "internal_bridge_flow",
    "internal_bridge_speed",
    "internal_solid_infill_line_width",
    "internal_solid_infill_pattern",
    "internal_solid_infill_speed",
    "ironing_angle",
    "ironing_angle_fixed",
    "ironing_direction",
    "ironing_filament",
    "ironing_flow",
    "ironing_inset",
    "ironing_pattern",
    "ironing_spacing",
    "ironing_speed",
    "ironing_type",
    "is_infill_first",
    "lateral_lattice_angle_1",
    "lateral_lattice_angle_2",
    "lightning_overhang_angle",
    "lightning_prune_angle",
    "lightning_straightening_angle",
    "locked_skeleton_infill_pattern",
    "locked_skin_infill_pattern",
    "make_overhang_printable",
    "min_width_top_surface",
    "minimum_sparse_infill_area",
    "nozzle_bridge_line_width",
    "nozzle_inner_wall_line_width",
    "nozzle_internal_solid_infill_line_width",
    "nozzle_outer_wall_line_width",
    "nozzle_region_values",
    "nozzle_skeleton_infill_line_width",
    "nozzle_skin_infill_line_width",
    "nozzle_sparse_infill_line_width",
    "nozzle_top_surface_line_width",
    "offset_layers",
    "only_one_wall_bottom",
    "only_one_wall_first_layer",
    "only_one_wall_top",
    "outer_wall_filament",
    "outer_wall_line_width",
    "outer_wall_speed",
    "over_support_flow",
    "over_support_speed",
    "over_support_surfaces",
    "overhang_1_4_speed",
    "overhang_2_4_speed",
    "overhang_3_4_speed",
    "overhang_4_4_speed",
    "overhang_reverse",
    "overhang_reverse_internal_only",
    "overhang_reverse_threshold",
    "overhang_shadow_distance",
    "overhang_shadow_inner_wall",
    "overhang_shadow_speed_ratio",
    "overhang_totally_speed",
    "override_paint",
    "precise_outer_wall",
    "print_flow_ratio",
    "relative_bridge_angle",
    "resin_rim_layers",
    "resin_rim_wall_loops",
    "resin_well_mode",
    "retract_after_outer_wall",
    "role_based_wipe_speed",
    "scarf_angle_threshold",
    "scarf_joint_flow_ratio",
    "scarf_joint_speed",
    "scarf_overhang_threshold",
    "seam_gap",
    "seam_slope_conditional",
    "seam_slope_entire_loop",
    "seam_slope_inner_walls",
    "seam_slope_min_length",
    "seam_slope_start_height",
    "seam_slope_steps",
    "seam_slope_type",
    "separated_infills",
    "skeleton_infill_density",
    "skeleton_infill_line_width",
    "skin_infill_density",
    "skin_infill_depth",
    "skin_infill_line_width",
    "slowdown_end_acc",
    "slowdown_end_height",
    "slowdown_end_speed",
    "slowdown_for_curled_perimeters",
    "slowdown_start_acc",
    "slowdown_start_height",
    "slowdown_start_speed",
    "small_area_infill_flow_compensation",
    "small_perimeter_speed",
    "small_perimeter_threshold",
    "solid_infill_direction",
    "solid_infill_filament",
    "solid_infill_rotate_template",
    "sparse_infill_density",
    "sparse_infill_filament",
    "sparse_infill_line_width",
    "sparse_infill_pattern",
    "sparse_infill_rotate_template",
    "sparse_infill_smooth_factor",
    "sparse_infill_speed",
    "sparse_infill_strategy",
    "symmetric_infill_y_axis",
    "thick_wave_bridges",
    "thin_feature_line_width",
    "thin_feature_min_size",
    "top_bottom_infill_wall_overlap",
    "top_color_penetration_layers",
    "top_layer_direction",
    "top_shell_layers",
    "top_shell_thickness",
    "top_solid_infill_flow_ratio",
    "top_surface_density",
    "top_surface_expansion",
    "top_surface_expansion_direction",
    "top_surface_expansion_margin",
    "top_surface_filament",
    "top_surface_fill_order",
    "top_surface_global_fill",
    "top_surface_line_width",
    "top_surface_pattern",
    "top_surface_speed",
    "undertop_surface_pattern",
    "unsupported_wall_last",
    "wall_direction",
    "wall_filament",
    "wall_infill_order",
    "wall_loops",
    "wall_sequence",
    "wave_bridge_speed",
    "wipe_before_external_loop",
    "wipe_inward",
    "wipe_inward_distance",
    "wipe_on_loops",
    "wipe_speed",
    "zaa_dont_alternate_fill_direction",
    "zaa_enabled",
    "zaa_max_segment_rate",
    "zaa_min_z",
    "zaa_minimize_perimeter_height",
    "zaa_speed_scaling",
];

/// Where a setting may be set for less than the whole plate, as the
/// reference's key lists have it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Object-level (`PrintObjectConfig`): on an object only.
    Object,
    /// Region-level (`PrintRegionConfig`): on an object, a part, a
    /// modifier or a height range.
    Region,
    /// Neither: the whole plate's alone. The reference takes no notice of
    /// it set on an object or a part.
    Plate,
}

/// Which of the reference's lists a setting is in.
pub fn scope(key: &str) -> Scope {
    if REGION_KEYS.binary_search(&key).is_ok() {
        Scope::Region
    } else if OBJECT_KEYS.binary_search(&key).is_ok() || BAMBU_OBJECT_KEYS.contains(&key) {
        Scope::Object
    } else {
        Scope::Plate
    }
}

/// Settings only Bambu Studio has that this engine follows, which an object
/// may set for itself; the reference has none of them.
const BAMBU_OBJECT_KEYS: [&str; 1] = ["seam_placement_away_from_overhangs"];

/// What may be set where, and what the engine does with it there: for the
/// desktop app's object and part settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settable {
    /// Whether the reference reads it set on an object, on a part or
    /// modifier, and on a height range.
    pub on_object: bool,
    pub on_part: bool,
    pub on_range: bool,
    /// Whether this engine follows it set on an object, on a part or a
    /// modifier, and on a height range. Where it may be set but is not
    /// followed, a slice says so in a note.
    pub followed_on_object: bool,
    pub followed_on_part: bool,
    pub followed_on_range: bool,
}

/// [`Settable`] for one setting.
pub fn settable(key: &str) -> Settable {
    let scope = scope(key);
    let region = scope == Scope::Region;
    let followed = per_region(key);
    Settable {
        on_object: scope != Scope::Plate,
        on_part: region
            || PART_SUPPORT_FOLLOWED.contains(&key)
            || PART_SUPPORT_OTHER.contains(&key),
        // A height range is laid over the object's parts as a region's
        // config is (`region_config_from_model_volume`), and its
        // `layer_height` sets the range's layers' height.
        on_range: region || key == "layer_height",
        followed_on_object: scope != Scope::Plate && (followed || on_an_object(key)),
        followed_on_part: (region && followed) || PART_SUPPORT_FOLLOWED.contains(&key),
        followed_on_range: (region && followed) || key == "layer_height",
    }
}

/// The note a slice gives for `key` set on `on` (an object, a part, a
/// modifier or a height range, as the note names it) where it is not
/// followed there, in the words [`Sliced::gaps`](crate::Sliced) uses; none
/// where it is followed, or where the reference takes no notice of it
/// either. For the desktop app's pages of an object's settings.
pub fn unfollowed_note(key: &str, on: &str) -> Option<String> {
    let mut set = BTreeMap::new();
    set.insert(key.to_owned(), BTreeSet::from([on.to_owned()]));
    unfollowed(&set).into_iter().next()
}

/// The settings every stage that is worked out region by region reads:
/// what a region's own settings change. Found by doing that work's
/// reading with defaults and with each kind of fill, wall and skin, as
/// [`crate::followed`] finds what a slice reads.
fn region_reads() -> &'static BTreeSet<String> {
    static READS: OnceLock<BTreeSet<String>> = OnceLock::new();
    READS.get_or_init(|| {
        let reads = Reads::default();
        let mut variants: Vec<Vec<(&str, &str)>> = vec![
            vec![],
            vec![("ironing_type", "top"), ("fuzzy_skin", "allwalls")],
            vec![("wall_generator", "arachne"), ("ironing_type", "solid")],
            vec![("sparse_infill_pattern", "gyroid")],
            vec![("sparse_infill_pattern", "cubic")],
            vec![("infill_combination", "1")],
            vec![
                ("sparse_infill_pattern", "gyroid"),
                ("adaptive_infill_mode", "lobes"),
            ],
            vec![
                ("top_surface_pattern", "concentric"),
                ("bottom_surface_pattern", "concentric"),
                ("bridge_pattern", "contourconcentric"),
            ],
        ];
        for pattern in [
            "rectilinear",
            "alignedrectilinear",
            "line",
            "honeycomb",
            "lightning",
            "adaptivecubic",
            "supportcubic",
            "concentric",
            "crosshatch",
            "zigzag",
            "crosszag",
            "lockedzag",
            "tpmsd",
            "tpmsfk",
            "3dhoneycomb",
            "hilbertcurve",
            "archimedeanchords",
            "octagramspiral",
            "triangles",
            "tri-hexagon",
            "quartercubic",
        ] {
            variants.push(vec![("sparse_infill_pattern", pattern)]);
        }
        for variant in variants {
            let mut settings = edge_config::reference_defaults().clone();
            for (key, value) in variant {
                settings.insert(key, Value::One(value.to_owned()));
            }
            settings.noted_by(&reads);
            let _ = StageSettings::read(&settings, 1);
        }
        reads.keys()
    })
}

/// Whether a setting set for one object, part, modifier or range is
/// followed there: read by a stage worked out region by region, or one
/// the G-code writer takes from a region's own settings as it lays the
/// region's walls and fill.
pub(crate) fn per_region(key: &str) -> bool {
    (region_reads().contains(key)
        || WRITTEN_BY_REGION.contains(&key)
        || WALLS_WRITTEN_BY_REGION.contains(&key)
        || LANDED_BY_REGION.contains(&key)
        || SHAPED_BY_REGION.contains(&key)
        || CONTOURED_BY_REGION.contains(&key)
        || crate::features::KEYS.contains(&key))
        && !PLATE_WIDE.contains(&key)
}

/// What the G-code writer reads from a region's own settings that does
/// not keep two regions' fill apart ([`written_alike`]): how an inner wall
/// in an overhang's shadow is slowed, how a wall is closed (its gap, its
/// scarf) and the nozzle wiped off it, and the minimum layer time a layer
/// with the region on it is paused to make up, whether the way off an
/// outer wall is always retracted, whether walls over ones that curl up
/// are slowed (GCode.cpp `_extrude`, `slowdown_for_curled_perimeters`), and
/// what is laid on supports.
const WALLS_WRITTEN_BY_REGION: [&str; 28] = [
    "seam_gap",
    "seam_slope_type",
    "seam_slope_conditional",
    "seam_slope_entire_loop",
    "seam_slope_inner_walls",
    "seam_slope_min_length",
    "seam_slope_start_height",
    "seam_slope_steps",
    "scarf_angle_threshold",
    "scarf_joint_flow_ratio",
    "scarf_joint_speed",
    "scarf_overhang_threshold",
    "wipe_on_loops",
    "wipe_before_external_loop",
    "wipe_inward",
    "wipe_inward_distance",
    "role_based_wipe_speed",
    "wipe_speed",
    "wall_direction",
    "unsupported_wall_last",
    "overhang_shadow_inner_wall",
    "overhang_shadow_distance",
    "overhang_shadow_speed_ratio",
    "retract_after_outer_wall",
    "fine_detail_speed",
    "over_support_flow",
    "over_support_speed",
    "slowdown_for_curled_perimeters",
];

/// What the stages worked out region by region read but take from the
/// plate's settings all the same, where the work is done for every
/// region at once: bridges over sparse fill and their second layer, and
/// how many layers elephant foot compensation runs over.
const PLATE_WIDE: [&str; 4] = [
    "dont_filter_internal_bridges",
    "enable_extra_bridge_layer",
    "internal_bridge_density",
    "elefant_foot_compensation_layers",
];

/// What is done to a region's outline and lines by its own settings
/// outside the stages above: its round holes made polyholes
/// (`crate::holes`), its overhangs made printable (`crate::printable`),
/// how many layers colour painted on its faces goes through
/// (`crate::paint::shells`), and whether it takes any, its resin wells
/// (`crate::resin_wells`), its parts made hollow (`crate::hollow`), and
/// every other wall of it raised (`crate::brick`).
const SHAPED_BY_REGION: [&str; 14] = [
    "bottom_color_penetration_layers",
    "hole_to_polyhole",
    "hole_to_polyhole_max_edges",
    "hole_to_polyhole_threshold",
    "hole_to_polyhole_twisted",
    "hollow_interior",
    "hollow_shell_thickness",
    "make_overhang_printable",
    "offset_layers",
    "override_paint",
    "resin_rim_layers",
    "resin_rim_wall_loops",
    "resin_well_mode",
    "top_color_penetration_layers",
];

/// What a region is contoured in height by (`crate::contour`), beside
/// `zaa_enabled`.
const CONTOURED_BY_REGION: [&str; 5] = [
    "zaa_dont_alternate_fill_direction",
    "zaa_max_segment_rate",
    "zaa_min_z",
    "zaa_minimize_perimeter_height",
    "zaa_speed_scaling",
];

/// What the writer lays what of a region lies on supports by: it keeps
/// two regions' fill apart where there is any ([`landed_alike`]).
const LANDED_BY_REGION: [&str; 3] = [
    "over_support_surfaces",
    "over_support_flow",
    "over_support_speed",
];

/// What the G-code writer reads from a region's own settings as it lays
/// its walls and fill (`edge_gcode::Layer::region`): how fast, how hard
/// and with how much plastic each line is laid, and in what order an
/// island's walls and fill come.
const WRITTEN_BY_REGION: [&str; 57] = [
    // Object-level: how hard a line may be started and turned, on the
    // first layer too and near overhangs, how the nozzle travels, and
    // whether a round hole's wall is closed with a scarf.
    "default_jerk",
    "default_junction_deviation",
    "outer_wall_jerk",
    "inner_wall_jerk",
    "infill_jerk",
    "top_surface_jerk",
    "initial_layer_acceleration",
    "initial_layer_jerk",
    "travel_acceleration",
    "travel_jerk",
    "first_layer_travel_acceleration",
    "first_layer_travel_jerk",
    "initial_layer_travel_acceleration",
    "overhang_ramp_acceleration",
    "apply_scarf_seam_on_circles",
    "zaa_enabled",
    "small_area_infill_flow_compensation",
    "outer_wall_speed",
    "inner_wall_speed",
    "small_perimeter_speed",
    "small_perimeter_threshold",
    "sparse_infill_speed",
    "internal_solid_infill_speed",
    "top_surface_speed",
    "gap_infill_speed",
    "bridge_speed",
    "wave_bridge_speed",
    "internal_bridge_speed",
    "ironing_speed",
    "filament_ironing_speed",
    "enable_overhang_speed",
    "overhang_1_4_speed",
    "overhang_2_4_speed",
    "overhang_3_4_speed",
    "overhang_4_4_speed",
    "default_acceleration",
    "outer_wall_acceleration",
    "inner_wall_acceleration",
    "top_surface_acceleration",
    "sparse_infill_acceleration",
    "internal_solid_infill_acceleration",
    "bridge_acceleration",
    "enable_height_slowdown",
    "slowdown_start_height",
    "slowdown_end_height",
    "slowdown_start_speed",
    "slowdown_end_speed",
    "slowdown_start_acc",
    "slowdown_end_acc",
    "print_flow_ratio",
    "top_solid_infill_flow_ratio",
    "bottom_solid_infill_flow_ratio",
    "bridge_flow",
    "internal_bridge_flow",
    "wall_sequence",
    "is_infill_first",
    "first_layer_infill_first",
];

/// The settings of the stages worked out region by region.
#[derive(Clone)]
pub(crate) struct StageSettings {
    pub(crate) walls: edge_perimeter::WallSettings,
    pub(crate) infill: edge_infill::InfillSettings,
    pub(crate) ironing: edge_infill::IroningSettings,
}

impl StageSettings {
    /// Reads them from a region's settings, as filament `filament` (from
    /// 1) prints that region.
    pub(crate) fn read(settings: &Settings, filament: usize) -> Result<Self, crate::Failure> {
        let walls = edge_perimeter::WallSettings::from_settings(settings)?;
        let infill = edge_infill::InfillSettings::from_settings(settings)?;
        let ironing = edge_infill::IroningSettings::from_settings(settings)?;
        // What is read only once they are worked out at a height.
        for first in [false, true] {
            let _ = walls.params(0.2, first);
            let _ = infill.params(0.2, first);
        }
        let _ = infill.shells(0.2);
        let _ = infill.anchoring(0.2, false);
        let _ = ironing.for_filament(filament, 0.2);
        Ok(Self {
            walls,
            infill,
            ironing,
        })
    }
}

/// One region with settings of its own.
#[derive(Clone, Debug)]
pub(crate) struct Region {
    /// The filament it prints in, from 1.
    pub(crate) filament: usize,
    /// What it sets over the plate's settings, each differing from them.
    pub(crate) overrides: BTreeMap<String, String>,
    /// The plate's settings with `overrides` laid over them.
    pub(crate) settings: Arc<Settings>,
    /// The region this is taken out of, by key, for what of it prints in
    /// a filament that is not its walls' (`crate::features`).
    pub(crate) part_of: Option<usize>,
    /// The object it is of, where each has regions of its own
    /// ([`Regions::set_apart`]).
    home: Option<usize>,
    /// The mixed filament it prints in, `filament` being the first of those it
    /// is made of, whose nozzle its lines are worked out for (`crate::mixed`).
    mixed: Option<usize>,
    /// Whether it is painted in a mixed filament whose layers are laid as
    /// thinner ones, which a part in the same one may not be
    /// (`crate::sublayers`).
    painted: bool,
    /// Which of a layer's thinner ones in its filament it is, where it is what
    /// [`Regions::taken_out`] of a layer is laid thinner.
    thinner: Option<usize>,
    /// The part it is of, where a picture is laid on it: each part has it its
    /// own way (`crate::picture`).
    pictured: Option<OnPart>,
    /// The region this is of on the layers a mix of it has gone over to the
    /// loaded filament whose turn it is ([`Regions::turned`]).
    turned: Option<usize>,
}

/// A part a picture may be laid on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OnPart {
    /// The object and the part of it, by their places among those with
    /// settings of their own.
    pub(crate) part: (usize, usize),
    /// The filament it is given, or painted in, for what the picture leaves
    /// bare: its walls' own is the picture's.
    pub(crate) base: usize,
}

/// Which object something in a region is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Whose {
    /// One with settings of its own, by its place among those.
    Own(usize),
    /// One without, by its place on the plate; none for a body that is no
    /// object's. Two such objects are two all the same: the reference
    /// counts the regions of each by itself.
    Plain(Option<usize>),
}

impl Whose {
    /// The object `body` is of.
    pub(crate) fn of(body: &edge_3mf::Body) -> Self {
        match body.part {
            Some((object, _)) => Self::Own(object),
            None => Self::Plain(body.object),
        }
    }
}

/// Every region of a plate with settings of its own, by key from
/// [`BASE`]; below it a key is a filament number.
#[derive(Clone, Debug, Default)]
pub(crate) struct Regions {
    own: Vec<Region>,
    /// What each filament's regions print with over the plate's settings
    /// on a printer whose nozzles differ in size, by filament from 1
    /// (`crate::nozzle_process::filament_overrides`): laid under a
    /// region's own settings, which win, as the reference stamps a
    /// nozzle's process into a region and puts the object's and part's
    /// values back over it (PrintObject.cpp `region_config_from_model_volume`).
    nozzle: Vec<BTreeMap<String, String>>,
    /// Which objects have something in each region, and in which of their
    /// height ranges: 0 for the layers outside every one, and from 1 for
    /// those of each.
    homes: BTreeMap<usize, BTreeSet<(Whose, usize)>>,
    /// The regions something of a painted part is in, each with the object
    /// that part is of: from those alone its paint takes
    /// ([`Self::takes_paint`]).
    painted_on: BTreeSet<(usize, usize)>,
    /// Whether no two objects have a region together.
    apart: bool,
    /// The plate's mixed filaments.
    mixed: edge_config::mixed::Mixed,
    /// Those of them whose layers are laid as thinner ones, which each object
    /// has by its own layers (`crate::sublayers`).
    split: BTreeSet<usize>,
    /// Those of them that are laid by a picture, and whether one is painted
    /// with, which then lies on each part its own way wherever that is.
    pictures: BTreeSet<usize>,
    pictures_painted: bool,
}

/// The plate's settings with `pairs` laid over them, each kept a list
/// where the plate has one.
pub(crate) fn laid_over<'a>(
    plate: &Settings,
    pairs: impl IntoIterator<Item = (&'a String, &'a String)>,
) -> Settings {
    let mut settings = plate.clone();
    for (key, value) in pairs {
        let value = match plate.get(key) {
            Some(Value::Many(_)) => Value::Many(
                value
                    .split(',')
                    .map(|item| item.trim().to_owned())
                    .collect(),
            ),
            _ => Value::One(value.clone()),
        };
        settings.insert(key.clone(), value);
    }
    settings
}

/// A value as the plate's settings give it, in the text a file gives it in.
fn plate_text(settings: &Settings, key: &str) -> Option<String> {
    match settings.get(key)? {
        Value::One(text) => Some(text.clone()),
        Value::Many(texts) => Some(texts.join(",")),
    }
}

/// Whether two values of a setting are the same: as text, or as numbers.
fn same_value(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim(), b.trim());
    a == b
        || matches!((a.parse::<f64>(), b.parse::<f64>()), (Ok(x), Ok(y)) if x == y)
        || matches!(
            (a, b),
            ("1" | "true", "1" | "true") | ("0" | "false", "0" | "false")
        )
}

/// Lays `pairs` over `overrides`, keeping only what `allowed` lets through
/// and what differs from the plate's own value: a value that comes back
/// to the plate's takes the setting out again, so a part that sets what
/// its object changed back to what the plate has shares the plate's
/// region, as the reference finds it by comparing configs.
pub(crate) fn lay_over(
    overrides: &mut BTreeMap<String, String>,
    plate: &Settings,
    pairs: &[(String, String)],
    allowed: impl Fn(&str) -> bool,
) {
    for (key, value) in pairs {
        // A feature's filament is laid over apart (`crate::features`).
        if !allowed(key) || crate::features::KEYS.contains(&key.as_str()) {
            continue;
        }
        let same = plate_text(plate, key).is_some_and(|own| same_value(&own, value));
        if same {
            overrides.remove(key);
        } else {
            overrides.insert(key.clone(), value.clone());
        }
    }
}

impl Regions {
    /// The key of the region printed in `filament` with `overrides` over
    /// the plate's settings: the filament itself when there are none.
    #[cfg(test)]
    pub(crate) fn key(
        &mut self,
        plate: &Settings,
        filament: usize,
        overrides: &BTreeMap<String, String>,
    ) -> usize {
        self.key_in(plate, filament, overrides, None)
    }

    /// As [`Self::key`], for `object` (its place on the plate), which has a
    /// region to itself where objects are kept apart.
    pub(crate) fn key_in(
        &mut self,
        plate: &Settings,
        filament: usize,
        overrides: &BTreeMap<String, String>,
        object: Option<usize>,
    ) -> usize {
        self.key_of(plate, filament, overrides, object, (false, None), None)
    }

    /// As [`Self::key_in`], for a part of an object (their places among those
    /// with settings of their own), which has a region to itself where a
    /// picture is laid on it.
    pub(crate) fn key_for(
        &mut self,
        plate: &Settings,
        filament: usize,
        overrides: &BTreeMap<String, String>,
        object: Option<usize>,
        part: Option<OnPart>,
    ) -> usize {
        self.key_of(plate, filament, overrides, object, (false, None), part)
    }

    fn key_of(
        &mut self,
        plate: &Settings,
        filament: usize,
        overrides: &BTreeMap<String, String>,
        object: Option<usize>,
        (painted, turned): (bool, Option<usize>),
        part: Option<OnPart>,
    ) -> usize {
        let features = Features::of(filament, overrides);
        let pictured = part.filter(|_| {
            let own = [features.outer_wall(), features.solid];
            self.pictures_painted || own.iter().any(|own| self.pictures.contains(own))
        });
        let home = object.filter(|_| self.apart);
        let mixed = self.mixed.row(filament).map(|_| filament);
        // Lines in a mixed filament are worked out for the nozzle of the
        // first of those it is made of.
        let features = features.each(|own| self.first_of(own));
        let filament = self.first_of(filament);
        let nozzle = match self.nozzle.is_empty() {
            true => Default::default(),
            false => crate::nozzle_features::of_region(&self.nozzle, plate, &features, overrides),
        };
        let overrides = &*self.told(plate, &features, &nozzle, overrides);
        if overrides.is_empty()
            && nozzle.is_empty()
            && home.is_none()
            && mixed.is_none()
            && !painted
            && turned.is_none()
            && pictured.is_none()
        {
            return filament;
        }
        if let Some(at) = (self.own.iter()).position(|region| {
            region.part_of.is_none()
                && region.filament == filament
                && region.mixed == mixed
                && region.home == home
                && region.painted == painted
                && region.turned == turned
                && region.pictured == pictured
                && region.overrides == *overrides
        }) {
            return BASE + at;
        }
        let mut settings = laid_over(plate, nozzle.settings.iter().chain(overrides));
        if let Some(lines) = &nozzle.lines {
            edge_extrusion::set_feature_lines(&mut settings, lines);
        }
        self.own.push(Region {
            filament,
            overrides: overrides.clone(),
            settings: Arc::new(settings),
            part_of: None,
            home,
            mixed,
            painted,
            thinner: None,
            pictured,
            turned,
        });
        BASE + self.own.len() - 1
    }

    /// Region `key` on a layer on which each of its features in a mix is laid
    /// in the loaded filament `of` gives for it, by that one's nozzle.
    pub(crate) fn turned(
        &mut self,
        key: usize,
        plate: &Settings,
        of: impl Fn(usize) -> usize,
    ) -> usize {
        let features = self.features(key).each(&of);
        let mut overrides = self.overrides(key);
        features.store(&mut overrides);
        let (home, part) = (self.home(key), self.pictured(key));
        let made = self.key_of(
            plate,
            features.wall,
            &overrides,
            home,
            (false, Some(key)),
            part,
        );
        if let Some(homes) = self.homes.get(&key).cloned() {
            self.homes.entry(made).or_default().extend(homes);
        }
        made
    }

    /// The region `key` is of, as its part has it: itself, but on a layer of a
    /// mix that has gone over to a loaded filament.
    pub(crate) fn before_turns(&self, key: usize) -> usize {
        self.own(key)
            .and_then(|region| region.turned)
            .unwrap_or(key)
    }

    /// The key of what of region `key`, which has settings of its own,
    /// prints in `filament` and not in its walls'.
    /// With `thinner` it is what is laid in a thinner layer, and in the how
    /// manieth of its filament (`crate::sublayers`).
    pub(crate) fn taken_out(
        &mut self,
        key: usize,
        filament: usize,
        thinner: Option<usize>,
    ) -> usize {
        if let Some(at) = (self.own.iter()).position(|region| {
            region.part_of == Some(key) && region.filament == filament && region.thinner == thinner
        }) {
            return BASE + at;
        }
        let Some(region) = self.own(key).cloned() else {
            return filament;
        };
        self.own.push(Region {
            filament,
            part_of: Some(key),
            mixed: None,
            thinner,
            ..region
        });
        BASE + self.own.len() - 1
    }

    /// The region `key` was taken out of ([`Self::taken_out`]), or itself.
    pub(crate) fn root(&self, key: usize) -> usize {
        self.own(key)
            .and_then(|region| region.part_of)
            .unwrap_or(key)
    }

    /// Whether `key` is a region of its own and not something taken out
    /// of one ([`Self::taken_out`]).
    pub(crate) fn whole(&self, key: usize) -> bool {
        self.own(key).is_none_or(|region| region.part_of.is_none())
    }

    /// The filament of each feature of region `key`.
    pub(crate) fn features(&self, key: usize) -> Features {
        match self.own(key) {
            Some(region) => {
                let own = Features::of(region.mixed.unwrap_or(region.filament), &region.overrides);
                match region.pictured {
                    Some(on) => own.given_as(on.base),
                    None => own,
                }
            }
            None => Features::all_in(key),
        }
    }

    /// The same as the region's lines are laid ([`Features::laid_by`]).
    pub(crate) fn laid(&self, key: usize) -> Features {
        let features = self.features(key);
        match self.own(key) {
            Some(region) => (features.laid_by(&region.settings))
                .beside_a_picture(|own| self.pictures.contains(&own)),
            None => features,
        }
    }

    /// Sets what each filament's regions print with over the plate's
    /// settings (see `nozzle`), before any region is made.
    pub(crate) fn set_nozzles(&mut self, nozzle: Vec<BTreeMap<String, String>>) {
        self.nozzle = nozzle;
    }

    /// The plate's settings without what a nozzle's process has of its own:
    /// what an object or a part of it sets is told from. A value that is the
    /// plate's goes before that of the nozzle it prints from all the same
    /// (`region_config_from_model_volume` puts what they set back over it).
    pub(crate) fn told_from<'a>(&self, plate: &'a Settings) -> Cow<'a, Settings> {
        if !self.by_nozzle() {
            return Cow::Borrowed(plate);
        }
        let mut without = plate.clone();
        for key in self.nozzle.iter().flat_map(BTreeMap::keys) {
            without.remove(key);
        }
        Cow::Owned(without)
    }

    /// `overrides` without what is the plate's value and nothing of the
    /// nozzle's that prints what it is about: parts that print alike share a
    /// region.
    fn told<'a>(
        &self,
        plate: &Settings,
        features: &Features,
        nozzle: &crate::nozzle_features::Own,
        overrides: &'a BTreeMap<String, String>,
    ) -> Cow<'a, BTreeMap<String, String>> {
        let nothing = |key: &str, value: &str| {
            !crate::features::KEYS.contains(&key)
                && !nozzle.has(&self.nozzle, features, key)
                && plate_text(plate, key).is_some_and(|own| same_value(&own, value))
        };
        if !self.by_nozzle() || !overrides.iter().any(|(key, value)| nothing(key, value)) {
            return Cow::Borrowed(overrides);
        }
        let mut theirs = overrides.clone();
        theirs.retain(|key, value| !nothing(key, value));
        Cow::Owned(theirs)
    }

    /// Sets the plate's mixed filaments, before any region is made.
    pub(crate) fn set_mixed(&mut self, mixed: edge_config::mixed::Mixed) {
        self.mixed = mixed;
    }

    /// Sets the mixed filaments whose layers are laid as thinner ones, before
    /// any region is made.
    pub(crate) fn set_split(&mut self, numbers: BTreeSet<usize>) {
        self.split = numbers;
    }

    /// Which mixed filaments are laid by a picture, `painted` being those that
    /// are painted with, before any region is made.
    pub(crate) fn set_pictures(&mut self, numbers: BTreeSet<usize>, painted: &[usize]) {
        self.pictures_painted = painted.iter().any(|number| numbers.contains(number));
        self.pictures = numbers;
    }

    /// The part a picture is laid on in region `key`.
    pub(crate) fn pictured(&self, key: usize) -> Option<OnPart> {
        self.own(key).and_then(|region| region.pictured)
    }

    /// The loaded filament the lines of `filament` are worked out for: itself,
    /// or the first of those a mixed one is made of.
    pub(crate) fn first_of(&self, filament: usize) -> usize {
        self.mixed
            .made_of(filament)
            .first()
            .copied()
            .unwrap_or(filament)
    }

    /// Keeps objects apart, before any region is made: slabs are settled
    /// object by object (`crate::slabs`).
    pub(crate) fn set_apart(&mut self) {
        self.apart = true;
    }

    /// Whether objects are kept apart.
    pub(crate) fn are_apart(&self) -> bool {
        self.apart
    }

    /// Whether region `key` is painted in a mix laid in thinner layers
    /// ([`Self::painted`]).
    pub(crate) fn is_painted(&self, key: usize) -> bool {
        self.own(key).is_some_and(|region| region.painted)
    }

    /// The mixed filament region `key` was made for.
    pub(crate) fn mix(&self, key: usize) -> Option<usize> {
        self.own(key).and_then(|region| region.mixed)
    }

    /// The object region `key` is of, where objects are kept apart.
    pub(crate) fn home(&self, key: usize) -> Option<usize> {
        self.own(key).and_then(|region| region.home)
    }

    /// Puts what the nozzles of the filaments that regions `keys` print in
    /// have of their own in `set`, for the notes on what is not followed
    /// ([`unfollowed`]).
    pub(crate) fn note_nozzles(
        &self,
        plate: &Settings,
        keys: &[usize],
        set: &mut BTreeMap<String, BTreeSet<String>>,
    ) {
        let filaments: BTreeSet<usize> = keys.iter().map(|key| self.filament(*key)).collect();
        for filament in filaments {
            let Some(own) = (filament.checked_sub(1)).and_then(|at| self.nozzle.get(at)) else {
                continue;
            };
            let own: Vec<(String, String)> = (own.iter())
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect();
            let what = crate::nozzle_process::nozzle_of(plate, filament);
            note_set(set, plate, &own, |key| scope(key) == Scope::Region, &what);
        }
    }

    /// Whether two regions' lines may be laid as one as far as mixed filaments
    /// go: not those of two objects where one is in a gradient or in thinner
    /// layers, whose turns go by its own object's (`crate::mixed::Turns::over`,
    /// `crate::sublayers`), nor what is painted in one and what is not, nor
    /// those of two parts where one has a picture and the other not the same,
    /// or is in another filament under it.
    pub(crate) fn turn_alike(&self, a: usize, b: usize) -> bool {
        let base = |key: usize| self.pictured(key).map(|on| on.base);
        base(a) == base(b) && self.walls_turn_alike(a, b)
    }

    /// The same of their walls, which one picture lies on whatever the part is
    /// painted in under it. Parts of one object in the same row are walled as
    /// one too, as the reference has them: each place then has the picture of
    /// the part it is on ([`crate::picture::Base`]).
    fn walls_turn_alike(&self, a: usize, b: usize) -> bool {
        let part = |key: usize| self.pictured(key).map(|on| on.part);
        let row = |key: usize| {
            Some(self.laid(key).outer_wall()).filter(|own| self.pictures.contains(own))
        };
        let one_row = (part(a).zip(part(b))).is_some_and(|(one, other)| one.0 == other.0)
            && row(a).is_some()
            && row(a) == row(b);
        let gradient = |key: usize| {
            (self.features(key).used().iter())
                .any(|filament| self.mixed.is_gradient(*filament) || self.split.contains(filament))
        };
        // What is in a mix is not one with what is in the filament whose turn
        // it is: the reference keeps the mix's own number on its regions.
        let mix = |key: usize| {
            let was = self.before_turns(key);
            (was != key).then(|| self.features(was))
        };
        self.is_painted(a) == self.is_painted(b)
            && mix(a) == mix(b)
            && (part(a) == part(b) || one_row)
            && (self.home(a) == self.home(b) || !(gradient(a) || gradient(b)))
    }

    /// Whether one row lies on the solid fill of both regions, which may be
    /// painted in different filaments under it, or two parts walled as one.
    pub(crate) fn one_picture_on_solid(&self, a: usize, b: usize) -> bool {
        let solid = self.laid(a).solid;
        self.pictures.contains(&solid)
            && solid == self.laid(b).solid
            && self.pictured(a).is_some()
            && self.walls_turn_alike(a, b)
    }

    /// Whether filaments print with settings of their nozzle's own.
    pub(crate) fn by_nozzle(&self) -> bool {
        self.nozzle.iter().any(|own| !own.is_empty())
    }

    /// The region `key` stands for when it has settings of its own.
    pub(crate) fn own(&self, key: usize) -> Option<&Region> {
        key.checked_sub(BASE).and_then(|at| self.own.get(at))
    }

    /// The filament region `key` prints in, from 1.
    pub(crate) fn filament(&self, key: usize) -> usize {
        self.own(key).map_or(key, |region| region.filament)
    }

    /// What region `key` sets over the plate's settings: nothing for a
    /// filament's own region.
    pub(crate) fn overrides(&self, key: usize) -> BTreeMap<String, String> {
        self.own(key)
            .map(|region| region.overrides.clone())
            .unwrap_or_default()
    }

    /// The same region printed in another filament: what a filament
    /// change set at a layer makes of it.
    pub(crate) fn in_filament(&mut self, key: usize, plate: &Settings, filament: usize) -> usize {
        let mut overrides = self.overrides(key);
        Features::all_in(filament).store(&mut overrides);
        let home = self.home(key);
        let part = self.pictured(key).map(|on| OnPart {
            base: filament,
            ..on
        });
        let made = self.key_for(plate, filament, &overrides, home, part);
        if let Some(homes) = self.homes.get(&key).cloned() {
            self.homes.entry(made).or_default().extend(homes);
        }
        made
    }

    /// The region that what is painted in `colour` over region `key` is
    /// printed as: the same settings, in the paint's filament but for what
    /// keeps its own (`crate::features::Features::painted`). A region that
    /// overrides the paint (`override_paint`, "Override paint" on a
    /// modifier) keeps all that is its own (PrintApply.cpp
    /// `paint_targets_parent_region`).
    pub(crate) fn painted(
        &mut self,
        key: usize,
        plate: &Settings,
        colour: usize,
        own_sparse: bool,
        object: Option<Whose>,
    ) -> usize {
        let settings = self.own(key).map_or(plate, |region| &region.settings);
        if settings.flag("override_paint").ok().flatten() == Some(true) {
            return key;
        }
        let mut overrides = self.overrides(key);
        let features =
            (self.features(key)).painted(colour, own_sparse, |own| self.pictures.contains(&own));
        features.store(&mut overrides);
        let home = self.home(key);
        // What is laid in thinner layers is not one with a part in the same.
        let splits = self.split.contains(&colour);
        let part = self.pictured(key).map(|on| OnPart { base: colour, ..on });
        let made = self.key_of(plate, features.wall, &overrides, home, (splits, None), part);
        match (object, self.homes.get(&key).cloned()) {
            // Another object in the same region is not painted for that.
            (Some(of), homes) => {
                let ranges: BTreeSet<usize> = (homes.into_iter().flatten())
                    .filter(|(home, _)| *home == of || *home == Whose::Plain(None))
                    .map(|(_, range)| range)
                    .collect();
                if ranges.is_empty() {
                    self.met(made, of);
                }
                for range in ranges {
                    self.met_in(made, of, range);
                }
            }
            (None, Some(homes)) => self.homes.entry(made).or_default().extend(homes),
            (None, None) => {}
        }
        made
    }

    /// Sets down that a painted part of `object` (its place among those
    /// with settings of their own) is in region `key`.
    pub(crate) fn met_painted(&mut self, key: usize, object: usize) {
        self.painted_on.insert((object, key));
    }

    /// Whether paint on `object` takes from region `key`: it does from what
    /// a painted part of it is in, and from what a modifier or a height range
    /// makes of that. A part with no paint of its own keeps all it has,
    /// however far into it the paint on one beside it would reach
    /// (PrintApply.cpp `mm_paint_applies_to_parent_region`).
    pub(crate) fn takes_paint(&self, key: usize, object: usize) -> bool {
        self.painted_on.contains(&(object, key))
    }

    /// Region `child` was made from region `key` for `object`.
    fn takes_paint_as(&mut self, child: usize, key: usize, object: usize) {
        if self.takes_paint(key, object) {
            self.met_painted(child, object);
        }
    }

    /// The regions something of `object` (its place on the plate) is in.
    pub(crate) fn met_by(&self, object: usize) -> impl Iterator<Item = usize> + '_ {
        (self.homes.iter())
            .filter(move |(_, homes)| homes.iter().any(|(of, _)| *of == Whose::Own(object)))
            .map(|(key, _)| *key)
    }

    /// Sets down that an object has something in region `key`.
    pub(crate) fn met(&mut self, key: usize, object: Whose) {
        self.met_in(key, object, 0);
    }

    /// The same of what is in one of the object's height ranges, counted
    /// from 1.
    fn met_in(&mut self, key: usize, object: Whose, range: usize) {
        self.homes.entry(key).or_default().insert((object, range));
    }

    /// Whether some object has something in both regions.
    pub(crate) fn share_an_object(&self, a: usize, b: usize) -> bool {
        if self.apart {
            return self.home(a) == self.home(b);
        }
        let objects = |key: usize| -> Option<BTreeSet<Whose>> {
            Some(self.homes.get(&key)?.iter().map(|(of, _)| *of).collect())
        };
        match (objects(a), objects(b)) {
            (Some(a), Some(b)) => !a.is_disjoint(&b),
            _ => true,
        }
    }

    /// Whether some object may have something in both regions on one layer:
    /// not where one of them is a height range's and the other what the
    /// object is below and above it.
    fn share_a_layer(&self, a: usize, b: usize) -> bool {
        if self.apart {
            return self.home(a) == self.home(b);
        }
        match (self.homes.get(&a), self.homes.get(&b)) {
            (Some(a), Some(b)) => !a.is_disjoint(b),
            _ => true,
        }
    }

    /// Whether `object` has something in region `key`, as far as is known:
    /// what is no object's may be any one's.
    pub(crate) fn holds(&self, key: usize, object: Whose) -> bool {
        (self.homes.get(&key)).is_none_or(|homes| {
            (homes.iter()).any(|(of, _)| *of == object || *of == Whose::Plain(None))
        })
    }

    /// Whether `object` is in more than one region, on whichever layers
    /// (`m_regions.size()`, which is the same on each of its layers). What of
    /// a region prints in another filament than its walls is no other.
    pub(crate) fn several(&self, object: Whose) -> bool {
        (self.homes.iter())
            .filter(|(_, homes)| homes.iter().any(|(of, _)| *of == object))
            .filter(|(key, _)| self.own(**key).is_none_or(|own| own.part_of.is_none()))
            .nth(1)
            .is_some()
    }

    /// Whether any region has settings of its own.
    pub(crate) fn any(&self) -> bool {
        !self.own.is_empty()
    }
}

/// What a printed part's region sets over the plate's settings: its
/// object's settings, object-level and region-level, then the part's
/// own, region-level alone, as `region_config_from_model_volume` lays the
/// object's config and then the volume's over the print's. Each setting
/// that differs from the plate's is put in `set`, with what set it, for
/// the notes on what is not followed.
pub(crate) fn part_overrides(
    plate: &Settings,
    regions: &Regions,
    object: &crate::OwnObject,
    volume: &crate::OwnVolume,
    set: &mut BTreeMap<String, BTreeSet<String>>,
) -> (usize, BTreeMap<String, String>) {
    let mut overrides = BTreeMap::new();
    let told_from = regions.told_from(plate);
    lay_over(&mut overrides, &told_from, &object.settings, |key| {
        scope(key) != Scope::Plate
    });
    note_set(
        set,
        plate,
        &object.settings,
        |key| scope(key) != Scope::Plate,
        &format!("{OBJECT}\"{}\"", object.name),
    );
    lay_over(&mut overrides, &told_from, &volume.settings, |key| {
        scope(key) == Scope::Region
    });
    let part = format!("{PART}\"{}\" of \"{}\"", volume.name, object.name);
    note_set(
        set,
        plate,
        &volume.settings,
        |key| scope(key) == Scope::Region,
        &part,
    );
    // Its supports' settings lie over its object's.
    let whole = |key: &str| {
        (object.settings.iter().rev().find(|(own, _)| own == key))
            .map(|(_, value)| value.clone())
            .or_else(|| plate_text(plate, key))
    };
    if whole("enable_support").is_some_and(|on| same_value(&on, "1")) {
        let older = whole("support_type").is_some_and(|kind| kind.starts_with("tree"))
            && whole("support_style").is_some_and(|style| OLDER_TREES.contains(&style.as_str()));
        for (key, value) in &volume.settings {
            if (PART_SUPPORT_OTHER.contains(&key.as_str())
                || older && PART_SUPPORT_COUNTS.contains(&key.as_str()))
                && !(key == "support_top_z_distance" && wants_no_gap(volume))
                && !whole(key).is_some_and(|own| same_value(&own, value))
            {
                set.entry(key.clone()).or_default().insert(part.clone());
            }
        }
    }
    let features = Features::of_part(
        plate,
        (object.filament, &object.settings),
        (volume.filament, &volume.settings),
    )
    .within(crate::mixed::numbers(plate));
    features.store(&mut overrides);
    (features.wall, overrides)
}

/// How a part is named in what is said of its settings ([`unfollowed`]).
const PART: &str = "part ";
/// The same of an object.
const OBJECT: &str = "object ";

/// How many filaments the plate's settings describe.
pub(crate) fn filaments_in(plate: &Settings) -> usize {
    plate
        .texts("filament_diameter")
        .map_or(1, <[String]>::len)
        .max(1)
}

/// Puts each of `pairs` that differs from the plate's settings in `set`,
/// as set on `what`.
pub(crate) fn note_set(
    set: &mut BTreeMap<String, BTreeSet<String>>,
    plate: &Settings,
    pairs: &[(String, String)],
    applies: impl Fn(&str) -> bool,
    what: &str,
) {
    for (key, value) in pairs.iter().filter(|(key, _)| applies(key)) {
        // Set where nothing reads it to the value that does nothing: the
        // print there is the reference's (the plate's, if not, is said).
        if crate::unfollowed::off_where_set(key, value) {
            continue;
        }
        if !plate_text(plate, key).is_some_and(|own| same_value(&own, value)) {
            set.entry(key.clone()).or_default().insert(what.to_owned());
        }
    }
}

/// What an object may set for itself that is followed for the object as a
/// whole rather than region by region: its brim, and the filament it is
/// laid in (`crate::features::brim_filament`; Brim.cpp reads
/// `brim_type`, `brim_width`, `brim_object_gap`, `brim_use_efc_outline` and
/// the `brim_ears_*` from each object's config, GCode.cpp `_extrude`
/// `brim_flow_ratio`); where its skirt starts (GCode.cpp
/// `generate_object_skirt_group`).
const OBJECT_FOLLOWED: [&str; 14] = [
    "brim_ears_detection_length",
    "brim_ears_max_angle",
    "brim_ears_outer_only",
    "brim_filament_id",
    "brim_flow_ratio",
    "brim_type",
    "brim_width",
    "brim_object_gap",
    "brim_use_efc_outline",
    "flush_into_infill",
    "flush_into_objects",
    "flush_into_support",
    "skirt_start_angle",
    // What its supports' body keeps off as it takes a flush
    // (`crate::flush_into_support`).
    "support_interface_not_for_body",
];

/// What an object may set for itself that decides where it is cut
/// (`crate::layering`): its layer height, and whether its last layers
/// are tuned to its height.
const LAYERING_FOLLOWED: [&str; 2] = ["layer_height", "precise_z_height"];

/// What an object may set for itself that a slice reads for the object
/// as a whole, the objects that agree in it sliced together
/// (`crate::layering::Group`): how its outline is cut and closed, made up
/// for in size and against elephant foot, its round holes, how its
/// overhangs are made printable, whether its regions are shells of their
/// own, and how what is inside is bridged. The reference reads each from
/// the object's config (PrintObjectSlice.cpp `slice_volumes`,
/// PrintObject.cpp), and how fast its supports are laid as they are
/// written (GCode.cpp `extrude_support`). The settings its supports are
/// made by come with them ([`support_keys`]).
const OBJECT_WIDE: [&str; 65] = [
    // How its materials are keyed into each other (`crate::interlocking`).
    "interlocking_beam",
    "interlocking_beam_layer_count",
    "interlocking_beam_width",
    "interlocking_boundary_avoidance",
    "interlocking_depth",
    "interlocking_orientation",
    // How deep the colours painted on it go (`crate::paint`).
    "mmu_segmented_region_interlocking_depth",
    "paint_depth_mm",
    "paint_depth_mode",
    "paint_depth_solid_interfaces",
    "paint_depth_walls",
    "paint_infill_override",
    "circle_compensation_manual_offset",
    // Whether its top is laid curved and how (`crate::tops`;
    // CurvedTops.cpp `apply_curved_tops` reads the object's config).
    "curved_tops_dev_allow_by_object",
    "curved_tops_dev_allow_material_beside",
    "curved_tops_dev_allow_multi_filament",
    "curved_tops_dev_allow_multiple_objects",
    "curved_tops_dev_allow_raft",
    "curved_tops_dev_allow_supports_in_reach",
    "curved_tops_dev_allow_tall_skirt",
    "curved_tops_dev_allow_unverified_head",
    "curved_tops_dev_allow_variable_layer_height",
    "curved_tops_dev_allow_z_contouring",
    "curved_tops_dev_angle_ceiling",
    "curved_tops_dev_clearance_margin",
    "curved_tops_dev_contact_warning_only",
    "curved_tops_dev_flank_margin",
    "curved_tops_dev_head_lowest_part",
    "curved_tops_dev_land_tolerance",
    "curved_tops_dev_nozzle_tolerance_unrecorded",
    "curved_tops_dev_reach_margin",
    "curved_tops_dev_safe_lift",
    "curved_tops_dev_speed_cap",
    "curved_tops_dev_wipe_speed_cap",
    "curved_tops_enabled",
    "curved_tops_layers",
    "curved_tops_max_angle",
    "curved_tops_nozzle_tolerance",
    "curved_tops_pattern",
    // Whether its supports leave its bridges alone (`crate::support_bridges`),
    // and what is laid as resting on them goes by it too.
    "bridge_no_support",
    // What a support line is laid with, beside its speeds.
    "default_acceleration",
    "default_jerk",
    "default_junction_deviation",
    "initial_layer_acceleration",
    "initial_layer_jerk",
    "dont_filter_internal_bridges",
    "elefant_foot_compensation",
    "elefant_foot_compensation_layers",
    "enable_circle_compensation",
    "enable_extra_bridge_layer",
    "interface_shells",
    "internal_bridge_density",
    "line_width",
    "make_overhang_printable_angle",
    "make_overhang_printable_hole_size",
    "slice_closing_radius",
    "slicing_mode",
    // What its supports are laid in (`crate::support_matching`).
    "support_filament_matching",
    "small_support_perimeter_speed",
    "small_support_perimeter_threshold",
    "support_interface_speed",
    "support_ironing_speed",
    "support_speed",
    "xy_contour_compensation",
    "xy_hole_compensation",
];

/// What a part may set of its supports that is followed for the dense
/// layers that hold it up or stand on it ([`support_groups`]).
const PART_SUPPORT_FOLLOWED: [&str; 11] = [
    "support_bottom_interface_spacing",
    "support_interface_bottom_layers",
    "support_interface_filament",
    "support_interface_loop_pattern",
    "support_interface_pattern",
    "support_interface_spacing",
    "support_interface_top_layers",
    "support_ironing",
    "support_ironing_flow",
    "support_ironing_pattern",
    "support_ironing_spacing",
];

/// The rest of what the reference has a part set of its supports
/// (PrintConfig.cpp `part_support_keys`; `over_support_surfaces` and its
/// like are followed region by region): object-wide there too, which keeps
/// them with the part and says so.
const PART_SUPPORT_OTHER: [&str; 3] = [
    "support_style",
    "support_threshold_angle",
    "support_top_z_distance",
];

/// Of [`PART_SUPPORT_FOLLOWED`], how many dense layers: the object's for
/// all its parts under the [`OLDER_TREES`], as in the reference, whose
/// warning says so (PrintObject.cpp
/// `has_support_group_interface_layer_override`).
const PART_SUPPORT_COUNTS: [&str; 2] = [
    "support_interface_bottom_layers",
    "support_interface_top_layers",
];

/// The styles of `support_style` the older tree generator builds.
const OLDER_TREES: [&str; 3] = ["tree_slim", "tree_strong", "tree_hybrid"];

/// Whether a part of `object` asks for its supports to touch it
/// (PrintObject.cpp `support_groups_want_soluble`): all of the object's do
/// then.
fn wants_no_gap(volume: &crate::OwnVolume) -> bool {
    volume.kind == crate::PartKind::Normal
        && (volume.settings.iter()).any(|(key, value)| counts_on_a_part(key, value))
}

/// Whether `value` of a setting of its supports that a part has from its
/// object ([`unfollowed_note`] says so of it) counts all the same set on the
/// part: no gap over them, which the whole object then has. For the desktop
/// app's page of a part's settings.
pub fn counts_on_a_part(key: &str, value: &str) -> bool {
    key == "support_top_z_distance" && (value.trim().parse::<f64>()).is_ok_and(|gap| gap < 1e-4)
}

/// What an object may set for itself that the G-code writer reads for the
/// object: where its seams go and whether to where its parts meet
/// (SeamPlacer.cpp `init`), whether they are kept off overhangs, and whether
/// the walls behind the outer one start on round from it; and what its supports' dense layers are printed
/// at ([`crate::interface_temperature`]).
const OBJECT_WRITTEN: [&str; 5] = [
    "seam_placement_away_from_overhangs",
    "seam_position",
    "seam_prefer_part_joints",
    "staggered_inner_seams",
    "support_interface_nozzle_temperature",
];

/// What an object may set for itself of its own prime tower, printing object
/// by object (`crate::object_towers`).
const OBJECT_TOWER: [&str; 3] = [
    "object_prime_tower",
    "prime_tower_offset_x",
    "prime_tower_offset_y",
];

/// Whether `key`, object-level, is followed set on an object for the
/// object as a whole.
fn on_an_object(key: &str) -> bool {
    scope(key) == Scope::Object
        && (OBJECT_FOLLOWED.contains(&key)
            || LAYERING_FOLLOWED.contains(&key)
            || OBJECT_WIDE.contains(&key)
            || OBJECT_WRITTEN.contains(&key)
            || OBJECT_TOWER.contains(&key)
            || support_keys().contains(key)
            || edge_config::object_own::is_one(key))
}

/// The object-level settings supports are made by, which an object may
/// set for itself: those `edge_support` reads and follows, found by
/// asking it. One it answers with a note, that it is not done, is not
/// among them, and a slice says it was set and is not followed. The raft
/// is among them: it lifts the object's layers.
fn support_keys() -> &'static BTreeSet<String> {
    static KEYS: OnceLock<BTreeSet<String>> = OnceLock::new();
    KEYS.get_or_init(|| {
        let supported = |(kind, style): (&str, &str)| {
            let mut settings = edge_config::reference_defaults().clone();
            settings.insert("enable_support", Value::One("1".to_owned()));
            settings.insert("support_type", Value::One(kind.to_owned()));
            settings.insert("support_style", Value::One(style.to_owned()));
            // How they are ironed is read only where they are, and how
            // deep two filaments are woven into each other where they are.
            settings.insert("support_ironing", Value::One("1".to_owned()));
            settings.insert("support_interface_interlock", Value::One("1".to_owned()));
            settings.insert("support_interface_filament", Value::One("2".to_owned()));
            // What stands beside them has settings of its own, and so have
            // the tines that hold a part to them.
            for key in crate::beside::ASKED_BY
                .into_iter()
                .chain(["support_anchors"])
            {
                settings.insert(key, Value::One("auto".to_owned()));
            }
            settings
        };
        // The older tree styles have branch settings of their own.
        let kinds = [
            ("normal(auto)", "default"),
            ("tree(auto)", "default"),
            ("tree(auto)", "tree_slim"),
        ];
        let reads = Reads::default();
        for kind in kinds {
            let mut settings = supported(kind);
            settings.noted_by(&reads);
            let _ = edge_support::SupportSettings::from_settings(&settings);
        }
        // Each as it would be set to ask for something.
        let asked = [("independent_support_layer_height", "1")];
        let not_done = |key: &str| {
            (asked.iter().filter(|(own, _)| *own == key)).any(|(key, value)| {
                kinds.into_iter().any(|kind| {
                    let mut settings = supported(kind);
                    settings.insert(*key, Value::One((*value).to_owned()));
                    edge_support::SupportSettings::from_settings(&settings).is_ok_and(|read| {
                        read.unsupported.iter().any(|note| {
                            note.strip_prefix(key)
                                .is_some_and(|rest| rest.starts_with([' ', ':']))
                        })
                    })
                })
            })
        };
        (reads.keys().into_iter())
            .filter(|key| scope(key) == Scope::Object && !not_done(key))
            .collect()
    })
}

/// What `object` sets, over the plate's settings, of what is read for an
/// object as a whole as it is sliced: [`OBJECT_WIDE`], its supports' and what
/// it prints with in its filament's place.
pub(crate) fn object_wide(plate: &Settings, object: &crate::OwnObject) -> BTreeMap<String, String> {
    let mut overrides = BTreeMap::new();
    lay_over(&mut overrides, plate, &object.settings, |key| {
        OBJECT_WIDE.contains(&key)
            || support_keys().contains(key)
            || edge_config::object_own::is_one(key)
    });
    if object.volumes.iter().any(wants_no_gap) {
        lay_over(
            &mut overrides,
            plate,
            &[("support_top_z_distance".to_owned(), "0".to_owned())],
            |_| true,
        );
    }
    overrides
}

/// Whether and how low an object's layers are cut for Z contouring, put
/// in `overrides` where that is not as the plate's settings have it. All
/// of an object is cut at one plane a layer: `zaa_min_z` above its bottom
/// where any of its regions is contoured, the least of theirs
/// (PrintObjectSlice.cpp `compute_slice_z`), and through its middle where
/// none is. A region's is its nozzle's where neither the object nor
/// anything of it sets one: `nozzles` as for [`Regions::set_nozzles`], and
/// `walls` the wall filaments of an object that sets nothing. An object
/// with a variable layer height profile, or with layers laid as `thinned`
/// ones, is not contoured (PrintObject.cpp `need_z_contouring`), and not as
/// the reference, which cuts it low all the same, is cut through its middle
/// then.
pub(crate) fn contouring(
    plate: &Settings,
    nozzles: &[BTreeMap<String, String>],
    (place, object): (usize, Option<&crate::OwnObject>),
    walls: &[usize],
    thinned: &crate::sublayers::Thinned,
    overrides: &mut BTreeMap<String, String>,
) {
    const KEYS: [&str; 2] = ["zaa_enabled", "zaa_min_z"];
    /// The filaments of a region and what is set on it.
    #[derive(Clone, PartialEq)]
    struct Found {
        features: Features,
        set: BTreeMap<String, String>,
    }
    impl Found {
        fn over(&self, filament: Option<usize>, pairs: &[(String, String)], count: usize) -> Self {
            let mut theirs = self.clone();
            theirs.features.lay(filament, pairs);
            theirs.features = theirs.features.within(count);
            theirs.lay(pairs);
            theirs
        }
        fn lay(&mut self, pairs: &[(String, String)]) {
            let ours = pairs.iter().filter(|(key, _)| KEYS.contains(&key.as_str()));
            self.set.extend(ours.cloned());
        }
    }
    /// The filament a part names, and what it sets.
    type Part<'a> = (Option<usize>, &'a [(String, String)]);
    let count = crate::mixed::numbers(plate);
    let mut found: Vec<Found> = Vec::new();
    let add = |theirs: Vec<Found>, found: &mut Vec<Found>| {
        for one in theirs {
            if !found.contains(&one) {
                found.push(one);
            }
        }
    };
    if let Some(object) = object {
        let whole = (object.filament, &object.settings[..]);
        let mut parts: Vec<Part> = (object.volumes.iter())
            .filter(|volume| volume.kind == crate::PartKind::Normal)
            .map(|volume| (volume.filament, &volume.settings[..]))
            .collect();
        if parts.is_empty() {
            parts.push((None, &[]));
        }
        for part in parts {
            let mut one = Found {
                features: Features::of_part(plate, whole, part).within(count),
                set: BTreeMap::new(),
            };
            one.lay(whole.1);
            one.lay(part.1);
            add(vec![one], &mut found);
        }
        for range in &object.ranges {
            let theirs = (found.iter())
                .map(|found| found.over(None, &range.settings, count))
                .collect();
            add(theirs, &mut found);
        }
        for modifier in (object.volumes.iter()).filter(|v| v.kind == crate::PartKind::Modifier) {
            let theirs = (found.iter())
                .map(|found| found.over(modifier.filament, &modifier.settings, count))
                .collect();
            add(theirs, &mut found);
        }
    } else {
        let theirs = (walls.iter())
            .map(|filament| Found {
                features: Features::all_in(*filament),
                set: BTreeMap::new(),
            })
            .collect();
        add(theirs, &mut found);
    }
    if found.is_empty() {
        return;
    }
    let value = |found: &Found, key: &str| -> Option<String> {
        let nozzle =
            || (found.features.wall.checked_sub(1)).and_then(|at| nozzles.get(at)?.get(key));
        (found.set.get(key).or_else(nozzle).cloned()).or_else(|| plate_text(plate, key))
    };
    let is_on = |on: Option<String>| on.is_some_and(|on| same_value(&on, "1"));
    let flat = object.is_some_and(|object| object.layer_height_profile.is_some())
        || thinned.painted(place)
        || found.iter().any(|found| thinned.lays(&found.features));
    let least = (found.iter())
        .filter(|found| is_on(value(found, KEYS[0])) && !flat)
        .map(|found| value(found, KEYS[1]).unwrap_or_else(|| "0.05".to_owned()))
        .min_by(|a, b| {
            let mm = |text: &str| text.trim().parse::<f64>().unwrap_or(f64::MAX);
            mm(a).total_cmp(&mm(b))
        });
    if least.is_some() != is_on(plate_text(plate, KEYS[0])) {
        let on = if least.is_some() { "1" } else { "0" };
        overrides.insert(KEYS[0].to_owned(), on.to_owned());
    }
    if let Some(least) = least
        && !(plate_text(plate, KEYS[1])).is_some_and(|plate| same_value(&plate, &least))
    {
        overrides.insert(KEYS[1].to_owned(), least);
    }
}

/// The width of an object's support lines where a filament is chosen for
/// them, on nozzles of one size, put in `overrides`: that of the filament's
/// nozzle (`widths`, one for each filament), unless the object sets one,
/// or sets the `line_width` that a width of 0 stands for (PrintObject.cpp
/// `object_config_from_model_object`, NozzleProcess.cpp
/// `stamp_nozzle_line_widths`). Supports in no filament of their own keep
/// the plate's.
pub(crate) fn support_width(
    plate: &Settings,
    widths: &[String],
    object: Option<&crate::OwnObject>,
    overrides: &mut BTreeMap<String, String>,
) {
    let set = |key: &str| {
        (object.into_iter())
            .flat_map(|object| object.settings.iter().rev())
            .find(|(own, _)| own == key)
            .map(|(_, value)| value.clone())
    };
    let ours = plate_text(plate, "support_line_width");
    let follows_line = ours.as_deref().is_none_or(|own| same_value(own, "0"));
    if set("support_line_width").is_some() || follows_line && set("line_width").is_some() {
        return;
    }
    let filament = set("support_filament").or_else(|| plate_text(plate, "support_filament"));
    let filament = filament.map_or(0, |filament| crate::features::number(&filament));
    let width = filament.checked_sub(1).and_then(|at| widths.get(at));
    if let Some(width) = width
        && !ours.is_some_and(|own| same_value(&own, width))
    {
        overrides.insert("support_line_width".to_owned(), width.clone());
    }
}

/// The plate's settings with an object's own brim laid over them, when it
/// sets one that differs.
pub(crate) fn object_brim(plate: &Settings, object: &crate::OwnObject) -> Option<Settings> {
    let mut overrides = BTreeMap::new();
    lay_over(&mut overrides, plate, &object.settings, |key| {
        OBJECT_FOLLOWED.contains(&key)
    });
    if overrides.is_empty() {
        return None;
    }
    let mut theirs = plate.clone();
    for (key, value) in overrides {
        theirs.insert(key, Value::One(value));
    }
    Some(theirs)
}

/// What an object, a part or a modifier sets that is not followed there,
/// each as a note that starts with the setting's name: `set` is each
/// setting with what it was set on, already reduced to what differs from
/// the plate's settings.
pub(crate) fn unfollowed(set: &BTreeMap<String, BTreeSet<String>>) -> Vec<String> {
    set.iter()
        .filter_map(|(key, on)| {
            // What of its supports a part sets goes over its object's.
            let part_support = PART_SUPPORT_OTHER.contains(&key.as_str())
                || PART_SUPPORT_COUNTS.contains(&key.as_str());
            let (parts, on): (Vec<&str>, Vec<&str>) = (on.iter().map(String::as_str))
                .partition(|on| part_support && on.starts_with(PART));
            let parts = (!parts.is_empty()).then(|| {
                format!(
                    "{key}: set on {}, not followed there; the object's value is used",
                    parts.join(", ")
                )
            });
            if on.is_empty() {
                return parts;
            }
            let on = on.join(", ");
            // EdgeSlicer's support groups: a modifier named into one has
            // what it meets supported by its own settings.
            if key == "support_group" {
                return Some(format!(
                    "support_group: set on {on}, not followed; what it covers is supported by its part's settings"
                ));
            }
            match scope(key) {
                // The reference takes no notice of it there either.
                Scope::Plate => None,
                _ if per_region(key) => None,
                // Set on a part, a modifier or a range it is not the
                // reference's either; set on an object it is followed.
                Scope::Object if on_an_object(key) => None,
                // One nothing reads, the plate's value no more than this,
                // is said as the plate's would be.
                _ => Some(
                    crate::unfollowed::note_where_set(key, &on).unwrap_or_else(|| {
                        format!("{key}: set on {on}, not followed there; the plate's value is used")
                    }),
                ),
            }
        })
        .collect()
}

/// Whether two regions' lines are written alike: the same in all the
/// G-code writer takes from a region (speeds, accelerations, flow, what the
/// object sets in its filament's place), as
/// the reference fills two regions' surfaces together only where their
/// lines go at the same speed (Fill.cpp `SurfaceFillParams::role_speed`).
pub(crate) fn written_alike(a: &Settings, b: &Settings) -> bool {
    // How a region is contoured matters where it is: not as the
    // reference, whose fill groups (Fill.cpp `SurfaceFillParams`) do not
    // tell a region that is contoured from one that is not, so that a
    // modifier that only turns contouring on or off changes nothing of
    // the top surface it shares with the part.
    let contoured = plate_text(a, "zaa_enabled").is_some_and(|on| same_value(&on, "1"));
    let contouring: &[&str] = if contoured { &CONTOURED_BY_REGION } else { &[] };
    all_alike(&WRITTEN_BY_REGION, a, b)
        && all_alike(contouring, a, b)
        && edge_config::object_own::alike(a, b)
}

/// The same of their fill of `kind` alone, whose lines are written by what is
/// set for them: neither the walls' speeds nor another fill's keep two
/// regions' apart (Fill.cpp `group_fills`, where a surface has the speed of
/// its own role).
pub(crate) fn fill_written_alike(
    a: &Settings,
    b: &Settings,
    kind: edge_infill::SurfaceKind,
) -> bool {
    use edge_infill::SurfaceKind::{Bottom, Bridge, InternalBridge, OverSupport, Sparse, Top};
    if written_alike(a, b) {
        return true;
    }
    let waves = (["bridge_pattern", "cantilever_bridge_pattern"].iter()).any(|key| {
        a.text(key)
            .is_some_and(|pattern| pattern.starts_with("wave"))
    });
    let matters = |key: &&str| match *key {
        // Lines on supports go by the outer wall's speed where they have none
        // of their own (`over_support_speed`).
        "outer_wall_speed" => kind == OverSupport,
        "outer_wall_jerk"
        | "inner_wall_jerk"
        | "inner_wall_speed"
        | "small_perimeter_speed"
        | "small_perimeter_threshold"
        | "enable_overhang_speed"
        | "overhang_1_4_speed"
        | "overhang_2_4_speed"
        | "overhang_3_4_speed"
        | "overhang_4_4_speed"
        | "outer_wall_acceleration"
        | "inner_wall_acceleration"
        | "overhang_ramp_acceleration"
        | "ironing_speed"
        | "filament_ironing_speed" => false,
        "sparse_infill_speed" | "sparse_infill_acceleration" => kind == Sparse,
        "top_surface_speed"
        | "top_surface_acceleration"
        | "top_surface_jerk"
        | "top_solid_infill_flow_ratio" => kind == Top,
        "bottom_solid_infill_flow_ratio" => matches!(kind, Bottom | OverSupport),
        "bridge_speed" | "bridge_acceleration" => matches!(kind, Bridge | InternalBridge),
        "bridge_flow" => kind == Bridge,
        "wave_bridge_speed" => kind == Bridge && waves,
        "internal_bridge_speed" | "internal_bridge_flow" => kind == InternalBridge,
        "internal_solid_infill_speed" | "internal_solid_infill_acceleration" => kind != Sparse,
        _ => true,
    };
    let keys: Vec<&str> = (WRITTEN_BY_REGION.into_iter()).filter(matters).collect();
    all_alike(&keys, a, b)
        && edge_config::object_own::alike(a, b)
        && (!plate_text(a, "zaa_enabled").is_some_and(|on| same_value(&on, "1"))
            || all_alike(&CONTOURED_BY_REGION, a, b))
}

/// Whether what of two regions lies on supports is written alike: asked
/// where some does, as other fill is laid together all the same (Fill.cpp
/// `group_fills`, `SurfaceFillParams::over_support_flow`).
pub(crate) fn landed_alike(a: &Settings, b: &Settings) -> bool {
    all_alike(&LANDED_BY_REGION, a, b)
}

/// Whether two regions' settings agree in all of `keys`.
fn all_alike(keys: &[&str], a: &Settings, b: &Settings) -> bool {
    keys.iter()
        .all(|key| match (plate_text(a, key), plate_text(b, key)) {
            (Some(x), Some(y)) => same_value(&x, &y),
            (x, y) => x == y,
        })
}

/// What decides whether two regions' walls are alike enough to be laid
/// round both at once (Layer.cpp `Layer::is_perimeter_compatible`). The
/// filaments of the walls are among it too ([`wall_groups`]). Fuzzy skin
/// is not: each piece of the walls is fuzzed by its own region's.
const PERIMETER_KEYS: [&str; 44] = [
    "wall_loops",
    "wall_sequence",
    "is_infill_first",
    "first_layer_infill_first",
    "inner_wall_speed",
    "outer_wall_speed",
    "over_support_surfaces",
    "over_support_flow",
    "over_support_speed",
    "small_perimeter_speed",
    "bridge_speed",
    "enable_overhang_speed",
    "overhang_1_4_speed",
    "overhang_2_4_speed",
    "overhang_3_4_speed",
    "overhang_4_4_speed",
    "slowdown_for_curled_perimeters",
    "gap_infill_speed",
    "filter_out_gap_fill",
    "detect_overhang_wall",
    "unsupported_wall_last",
    "overhang_reverse",
    "overhang_reverse_threshold",
    "wall_direction",
    "inner_wall_line_width",
    "outer_wall_line_width",
    "detect_thin_wall",
    "infill_wall_overlap",
    "top_bottom_infill_wall_overlap",
    "only_one_wall_first_layer",
    "only_one_wall_bottom",
    "only_one_wall_top",
    "min_width_top_surface",
    "seam_slope_type",
    "seam_slope_conditional",
    "scarf_angle_threshold",
    "scarf_overhang_threshold",
    "scarf_joint_speed",
    "scarf_joint_flow_ratio",
    "seam_slope_start_height",
    "seam_slope_entire_loop",
    "seam_slope_min_length",
    "seam_slope_steps",
    "seam_slope_inner_walls",
];

/// Whether two objects' walls are laid alike: by everything they are laid
/// by. The reference has no need to compare more than [`PERIMETER_KEYS`],
/// since only regions of one object meet there; that leaves out which kind
/// the walls are and what those of changing width are tuned by, which an
/// object sets as a whole, and what is just not among the keys, as an extra
/// wall on every second layer. Fuzzy skin is each piece's own.
fn walls_laid_alike(a: &Settings, b: &Settings) -> bool {
    let laid_by = |settings: &Settings| {
        let walls = edge_perimeter::WallSettings::from_settings(settings).ok()?;
        Some(edge_perimeter::WallSettings {
            fuzzy: edge_perimeter::WallSettings::default().fuzzy,
            // Which leaves the walls alone where none is taken away over a
            // top surface.
            top_fill_grows: walls.top_fill_grows && walls.only_one_wall_top,
            ..walls
        })
    };
    laid_by(a) == laid_by(b)
}

/// For each region of `keys` (printed in `used`), the first region whose
/// walls are alike enough to be laid with its own: itself where none
/// before it is. Regions of the plate's settings, one to a filament, are
/// never alike. Regions no object has both of on one layer, which the
/// reference never lays together, are alike only where the walls are laid
/// and written alike too.
/// `loops` says how many walls one has along a resin well.
pub(crate) fn wall_groups(
    keys: &[usize],
    used: &[usize],
    regions: &Regions,
    plate: &Settings,
    loops: &dyn Fn(usize) -> usize,
) -> Vec<usize> {
    let settings_of = |slot: usize| -> &Settings {
        regions
            .own(keys[slot])
            .map_or(plate, |region| &region.settings)
    };
    // Whether inner walls are cut away over top surfaces or go round them.
    // The reference leaves this out, and lays both regions' walls by the
    // first one's setting.
    let cuts_inner = |settings: &Settings| {
        settings.flag("only_one_wall_top").ok().flatten() == Some(true)
            && (settings.float("top_surface_expansion").ok().flatten())
                .is_some_and(|distance| distance > 0.0)
    };
    // How thin a line and a part fine detail goes down to and how fast,
    // whatever it is set to where it is off (FineDetail.cpp `same_walls`).
    let fine_detail = |settings: &Settings| {
        let floors = (edge_perimeter::FineDetail::from_settings(settings).ok()).flatten()?;
        let speed = settings.float("fine_detail_speed").ok().flatten();
        Some((floors, speed.unwrap_or(50.0)))
    };
    let alike = |a: usize, b: usize| {
        let (own, other) = (regions.features(keys[a]), regions.features(keys[b]));
        used[a] == used[b]
            && loops(a) == loops(b)
            && regions.walls_turn_alike(keys[a], keys[b])
            && own.outer_wall() == other.outer_wall()
            && (regions.share_a_layer(keys[a], keys[b])
                || (written_alike(settings_of(a), settings_of(b))
                    && all_alike(&WALLS_WRITTEN_BY_REGION, settings_of(a), settings_of(b))
                    && walls_laid_alike(settings_of(a), settings_of(b))))
            && all_alike(&PERIMETER_KEYS, settings_of(a), settings_of(b))
            // Nor does the reference have this among its keys: what a modifier
            // sets is lost there wherever its part has walls beside it.
            && all_alike(&["offset_layers"], settings_of(a), settings_of(b))
            && cuts_inner(settings_of(a)) == cuts_inner(settings_of(b))
            && fine_detail(settings_of(a)) == fine_detail(settings_of(b))
    };
    // First those of one object, as the reference has them. A region that
    // went with another object's before that would leave its own object's
    // others behind, with a wall between them right through the part.
    let mut groups: Vec<usize> = Vec::with_capacity(keys.len());
    for slot in 0..keys.len() {
        let leader = (0..slot).find(|other| {
            groups[*other] == *other
                && regions.share_a_layer(keys[*other], keys[slot])
                && alike(*other, slot)
        });
        groups.push(leader.unwrap_or(slot));
    }
    // Then whole groups that are alike throughout.
    let of = |groups: &[usize], leader: usize| -> Vec<usize> {
        (0..groups.len())
            .filter(|slot| groups[*slot] == leader)
            .collect()
    };
    for slot in 0..keys.len() {
        if groups[slot] != slot {
            continue;
        }
        let own = of(&groups, slot);
        let leader = (0..slot).find(|other| {
            groups[*other] == *other
                && (of(&groups, *other).iter()).all(|a| own.iter().all(|b| alike(*a, *b)))
        });
        if let Some(leader) = leader {
            for member in own {
                groups[member] = leader;
            }
        }
    }
    groups
}

/// Of several regions' surfaces on a layer, those region `own` lays the
/// fill of, by region. Those that meet, also by way of others, are filled
/// together, by the region that `laid_by` names for the first region with a
/// part in it. The regions of an object meet along their edges, those of two
/// objects never.
pub(crate) fn fills_that_meet(
    regions: &[&[edge_infill::Surface]],
    laid_by: &[usize],
    own: usize,
) -> Result<Vec<Vec<edge_infill::Surface>>, edge_clip::ClipError> {
    let all: Vec<(usize, &edge_infill::Surface)> = (regions.iter().enumerate())
        .flat_map(|(region, surfaces)| surfaces.iter().map(move |surface| (region, surface)))
        .collect();
    let bounds: Vec<_> = (all.iter())
        .map(|(_, surface)| {
            let points = &surface.area.contour.points;
            points.iter().fold(
                (i64::MAX, i64::MAX, i64::MIN, i64::MIN),
                |(left, front, right, back), at| {
                    let (x, y) = (at.x, at.y);
                    (left.min(x), front.min(y), right.max(x), back.max(y))
                },
            )
        })
        .collect();
    // Wider than the seam `merge_surfaces` closes.
    let near = 2 * crate::neighbours::SAFETY;
    let mut first: Vec<usize> = (0..all.len()).collect();
    let root = |first: &[usize], mut at: usize| {
        while first[at] != at {
            at = first[at];
        }
        at
    };
    for a in 0..all.len() {
        for b in a + 1..all.len() {
            let (one, two) = (bounds[a], bounds[b]);
            if all[a].0 == all[b].0
                || one.0 > two.2 + near
                || two.0 > one.2 + near
                || one.1 > two.3 + near
                || two.1 > one.3 + near
            {
                continue;
            }
            let (low, high) = (root(&first, a), root(&first, b));
            if low == high {
                continue;
            }
            let grown = edge_clip::offset(
                std::slice::from_ref(&all[a].1.area),
                near,
                edge_clip::Join::MITER,
            )?;
            if !edge_clip::intersection(&grown, std::slice::from_ref(&all[b].1.area))?.is_empty() {
                first[low.max(high)] = low.min(high);
            }
        }
    }
    let mut mine = vec![Vec::new(); regions.len()];
    for (at, (region, surface)) in all.iter().enumerate() {
        // The surfaces are listed by region, so that the first of those
        // that meet is of the first region.
        if laid_by[all[root(&first, at)].0] == own {
            mine[*region].push((*surface).clone());
        }
    }
    Ok(mine)
}

/// The surfaces of several regions filled as one: those of a kind and a
/// direction united across them, in the order each first comes; and
/// what is inside all of their walls.
pub(crate) fn merge_surfaces<'a>(
    surfaces: impl Iterator<Item = &'a [edge_infill::Surface]>,
    no_overlap: impl Iterator<Item = &'a [edge_geom::ExPolygon]>,
) -> Result<(Vec<edge_infill::Surface>, Vec<edge_geom::ExPolygon>), edge_clip::ClipError> {
    let mut kinds: Vec<(
        edge_infill::SurfaceKind,
        Option<u64>,
        Vec<edge_geom::ExPolygon>,
    )> = Vec::new();
    for surface in surfaces.flatten() {
        let angle = surface.angle.map(f64::to_bits);
        match (kinds.iter_mut()).find(|(kind, at, _)| *kind == surface.kind && *at == angle) {
            Some((_, _, areas)) => areas.push(surface.area.clone()),
            None => kinds.push((surface.kind, angle, vec![surface.area.clone()])),
        }
    }
    let mut merged = Vec::new();
    for (kind, angle, areas) in kinds {
        let united = if areas.len() > 1 {
            // Pieces that meet along a region's edge are made one, the
            // seam between them closed (Fill.cpp `group_fills`:
            // `union_safety_offset_ex`).
            let grown =
                edge_clip::union_ex(&edge_clip::offset(&areas, 10, edge_clip::Join::MITER)?)?;
            // Solid fill is told apart into wide and narrow by its width to
            // the unit, of the pieces as they are grown there. Of several
            // pieces `told_apart` grows them itself; of one it cannot know
            // that it was several.
            if kind == edge_infill::SurfaceKind::InternalSolid && grown.len() == 1 {
                grown
            } else {
                edge_clip::offset(&grown, -10, edge_clip::Join::MITER)?
            }
        } else {
            areas
        };
        merged.extend(united.into_iter().map(|area| edge_infill::Surface {
            kind,
            area,
            angle: angle.map(f64::from_bits),
        }));
    }
    let all: Vec<edge_geom::ExPolygon> =
        no_overlap.flat_map(|areas| areas.iter().cloned()).collect();
    Ok((merged, edge_clip::union_ex(&all)?))
}

/// One step of what is laid over an object's parts on a layer, in order:
/// a height range, then each modifier.
struct Step {
    /// The layers it applies to by their cutting height, from and below.
    span: (f64, f64),
    /// Its mesh cut at every layer, as regions; none for a range, which
    /// takes the whole of the object on its layers.
    cut: Option<Vec<Vec<edge_geom::ExPolygon>>>,
    /// The key each key it may meet becomes.
    becomes: BTreeMap<usize, usize>,
}

/// Lays an object's height ranges and modifiers over its parts' regions
/// on every layer, as the reference shares an object's layer out among
/// its regions (PrintObjectSlice.cpp `slices_to_regions`): on the layers
/// of a height range each part's area takes the range's settings over its
/// own (`region_config_from_model_volume` with the range's config); then
/// each modifier in the object's order takes what of the object's areas
/// lies inside it, every region it meets becoming one with the modifier's
/// settings over that region's (`modifier_region_config`), a modifier's
/// region among them, so that a later modifier is laid over an earlier.
/// What a modifier sets that changes nothing leaves its parent's region
/// as it is, as the reference gives such a modifier its parent's region.
///
/// The object's parts come before its modifiers here, as the reference's
/// window sorts them (`ModelObject::sort_volumes`). Its command line leaves
/// a project's parts as they are listed, and there lays a modifier listed
/// before a part not over that part (PrintApply.cpp,
/// `generate_print_object_regions`).
///
/// A range's `layer_height` is followed where the object is cut
/// (`crate::layering`), not here.
///
/// Where objects are `touching`, what lies over one is laid over its own
/// outlines alone.
///
/// Gives back what each modifier came to (`crate::idle_modifiers`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn lay_over_parts(
    layers: &mut [edge_slice::LayerRegions],
    planes: &[f64],
    making: edge_slice::Making,
    own: &[crate::OwnObject],
    bodies: &[edge_3mf::Body],
    body_keys: &[usize],
    regions: &mut Regions,
    plate: &Settings,
    set: &mut BTreeMap<String, BTreeSet<String>>,
    touching: Option<&crate::owners::Owners<'_>>,
) -> Result<Vec<crate::idle_modifiers::Laid>, crate::Failure> {
    use crate::PartKind;
    use rayon::prelude::*;
    let count = crate::mixed::numbers(plate);
    let told_from = regions.told_from(plate).into_owned();
    let mut laid = Vec::new();
    for (at, object) in own.iter().enumerate() {
        let mut ground = crate::idle_modifiers::Ground::of(bodies, body_keys, at);
        let modifiers: Vec<(usize, &crate::OwnVolume)> = (object.volumes.iter().enumerate())
            .filter(|(_, volume)| volume.kind == PartKind::Modifier)
            .collect();
        let first = (bodies.iter().filter_map(|body| body.part)).find(|(of, _)| *of == at);
        if modifiers.is_empty() && object.ranges.is_empty() {
            continue;
        }
        // The keys the object's parts are under, and what each step
        // makes of every key it may meet, in the order the regions come to
        // be: of several that share their walls and are filled alike the
        // first says how they are laid.
        fn meet(met: &mut Vec<usize>, keys: impl IntoIterator<Item = usize>) {
            for key in keys {
                if !met.contains(&key) {
                    met.push(key);
                }
            }
        }
        let mut met = Vec::new();
        meet(
            &mut met,
            (bodies.iter().zip(body_keys))
                .filter(|(body, _)| body.part.is_some_and(|(of, _)| of == at))
                .map(|(_, key)| *key),
        );
        let mut steps: Vec<Step> = Vec::new();
        let mut range_children = Vec::new();
        // Which of the object's height ranges each key is met in.
        let mut within: BTreeMap<usize, BTreeSet<usize>> = (met.iter())
            .map(|key| (*key, BTreeSet::from([0])))
            .collect();
        for (number, range) in (1..).zip(&object.ranges) {
            let label = format!(
                "height range {}-{} mm of \"{}\"",
                range.min_z, range.max_z, object.name
            );
            note_set(
                set,
                plate,
                &range.settings,
                |key| scope(key) == Scope::Region,
                &label,
            );
            let mut becomes = BTreeMap::new();
            for key in &met {
                let mut overrides = regions.overrides(*key);
                lay_over(&mut overrides, &told_from, &range.settings, |key| {
                    scope(key) == Scope::Region
                });
                let mut features = regions.features(*key);
                features.lay(None, &range.settings);
                let features = features.within(count);
                features.store(&mut overrides);
                let home = regions.home(*key);
                // A range that brings the picture itself has it on the first of
                // the object's parts.
                let part = regions.pictured(*key).map(|on| on.part).or(first);
                let on = part.map(|part| OnPart {
                    part,
                    base: features.given(),
                });
                let child = regions.key_for(plate, features.wall, &overrides, home, on);
                regions.takes_paint_as(child, *key, at);
                becomes.insert(*key, child);
                range_children.push(child);
                within.entry(child).or_default().insert(number);
            }
            ground.range((range.min_z, range.max_z), |key| becomes.get(&key).copied());
            steps.push(Step {
                span: (range.min_z, range.max_z),
                cut: None,
                becomes,
            });
        }
        meet(&mut met, range_children);
        for &(modifier_at, modifier) in &modifiers {
            note_set(
                set,
                plate,
                &modifier.settings,
                |key| scope(key) == Scope::Region || key == "support_group",
                &format!("modifier \"{}\" of \"{}\"", modifier.name, object.name),
            );
            let mut becomes = BTreeMap::new();
            let mut children = Vec::new();
            // The region made last is laid over first, as in the reference
            // (PrintApply.cpp `generate_print_object_regions`).
            for key in met.iter().rev() {
                let mut overrides = regions.overrides(*key);
                lay_over(&mut overrides, &told_from, &modifier.settings, |key| {
                    scope(key) == Scope::Region
                });
                let mut features = regions.features(*key);
                features.lay(modifier.filament, &modifier.settings);
                let features = features.within(count);
                features.store(&mut overrides);
                let home = regions.home(*key);
                // A modifier that brings the picture itself has it on its own
                // mesh; one that only changes something else leaves it as it
                // lies on the part, where the reference goes over to the
                // modifier's box all the same (`wall_owning_volume`).
                let brings = crate::features::KEYS[1..]
                    .iter()
                    .any(|name| (modifier.settings.iter()).any(|(key, _)| key == name));
                let part = regions.pictured(*key).map(|on| on.part);
                let part = part.filter(|_| !brings).or(Some((at, modifier_at)));
                let on = part.map(|part| OnPart {
                    part,
                    base: features.given(),
                });
                let child = regions.key_for(plate, features.wall, &overrides, home, on);
                regions.takes_paint_as(child, *key, at);
                becomes.insert(*key, child);
                children.push(child);
                let from = within.get(key).cloned().unwrap_or_default();
                within.entry(child).or_default().extend(from);
            }
            meet(&mut met, children);
            laid.push(crate::idle_modifiers::Laid {
                object: at,
                modifier: modifier_at,
                ..ground.lay(
                    modifier.mesh.bounds(),
                    |key| becomes.get(&key).copied(),
                    |key| regions.features(key),
                )
            });
            let cut = match &modifier.cut {
                Some(cut) => edge_slice::slice_cut(cut, planes),
                None => edge_slice::slice(&modifier.mesh, planes),
            };
            for (layer, cut) in layers.iter_mut().zip(&cut) {
                layer.open_chains += cut.open_chains;
            }
            let cut: Vec<Vec<edge_geom::ExPolygon>> = (cut.into_par_iter())
                .map(|layer| making.mode.regions(layer.polygons))
                .collect::<Result<_, _>>()?;
            steps.push(Step {
                span: (f64::NEG_INFINITY, f64::INFINITY),
                cut: Some(cut),
                becomes,
            });
        }
        for (key, ranges) in &within {
            for range in ranges {
                regions.met_in(*key, Whose::Own(at), *range);
            }
        }
        if steps
            .iter()
            .all(|step| step.becomes.iter().all(|(from, to)| from == to))
        {
            continue;
        }
        // The object's own outline on every layer: what a step may take.
        let parts: Vec<edge_slice::Body<'_>> = (bodies.iter())
            .filter(|body| body.part.is_some_and(|(of, _)| of == at))
            .map(|body| edge_slice::Body {
                solid: &body.solid,
                negative: body.negative.as_ref(),
                filament: 1,
                cut: body.cuts(),
            })
            .collect();
        let outline = edge_slice::slice_regions(&parts, planes, making)?;
        let single = body_keys.first().copied().unwrap_or(1);
        let lone = (bodies.iter()).all(|body| body.part.is_some_and(|(of, _)| of == at));
        layers
            .par_iter_mut()
            .zip(outline)
            .enumerate()
            .try_for_each(
                |(index, (layer, outline))| -> Result<(), edge_clip::ClipError> {
                    if outline.regions.is_empty() {
                        return Ok(());
                    }
                    // `alone`: nothing of another object is on the layer.
                    let lay = |layer: &mut edge_slice::LayerRegions, alone: bool| {
                        for step in &steps {
                            // As a float, as the reference asks
                            // (PrintObjectSlice.cpp `slices_to_regions`): a
                            // layer cut at the very edge of a range is of
                            // the side it is rounded to.
                            let z = f64::from(planes[index] as f32);
                            if z < step.span.0 || z >= step.span.1 {
                                continue;
                            }
                            let cut = step.cut.as_ref().map(|cut| cut[index].as_slice());
                            if cut.is_some_and(<[_]>::is_empty) {
                                continue;
                            }
                            let whole = layer.regions.clone();
                            for shares in [&mut layer.by_filament, &mut layer.cut_by_filament] {
                                if shares.is_empty() {
                                    *shares = vec![(single, whole.clone())];
                                }
                                let mut moved: Vec<(usize, Vec<edge_geom::ExPolygon>)> = Vec::new();
                                for (key, area) in shares.iter_mut() {
                                    let Some(child) =
                                        step.becomes.get(key).filter(|child| *child != key)
                                    else {
                                        continue;
                                    };
                                    let (own, others) = match alone {
                                        true => (std::mem::take(area), Vec::new()),
                                        false => {
                                            of_outline(std::mem::take(area), &outline.regions)?
                                        }
                                    };
                                    *area = others;
                                    let inside = match cut {
                                        // A range takes all there is. What it
                                        // left when the outline was taken off
                                        // instead, slivers with no area to
                                        // speak of, grew to walls in the
                                        // filament beneath once the outline
                                        // was grown (`xy_contour_compensation`).
                                        None => own,
                                        Some(cut) => {
                                            let inside = edge_clip::intersection(&own, cut)?;
                                            match inside.is_empty() {
                                                true => area.extend(own),
                                                false => {
                                                    area.extend(edge_clip::difference(&own, cut)?);
                                                }
                                            }
                                            inside
                                        }
                                    };
                                    if !inside.is_empty() {
                                        moved.push((*child, inside));
                                    }
                                }
                                for (child, inside) in moved {
                                    match shares.iter_mut().find(|(key, _)| *key == child) {
                                        Some((_, area)) => {
                                            area.extend(inside);
                                            *area = edge_clip::union_ex(area)?;
                                        }
                                        None => shares.push((child, inside)),
                                    }
                                }
                                shares.retain(|(_, area)| !area.is_empty());
                                shares.sort_by_key(|(key, _)| *key);
                            }
                        }
                        Ok::<_, edge_clip::ClipError>(())
                    };
                    let Some((owners, at)) =
                        touching.and_then(|owners| Some((owners, owners.at(object.object)?)))
                    else {
                        return lay(layer, lone);
                    };
                    let mut apart = owners.split(layer, index)?;
                    lay(&mut apart[at], true)?;
                    crate::owners::together(layer, apart, single)
                },
            )?;
    }
    // A layer left all one key's while others were shared out is set down
    // as that key's, as slicing sets down a layer of several keys.
    if layers.iter().any(|layer| !layer.by_filament.is_empty()) {
        let single = body_keys.first().copied().unwrap_or(1);
        for layer in layers.iter_mut() {
            for shares in [&mut layer.by_filament, &mut layer.cut_by_filament] {
                if shares.is_empty() && !layer.regions.is_empty() {
                    *shares = vec![(single, layer.regions.clone())];
                }
            }
        }
    }
    Ok(laid)
}

/// The pieces of `area` that belong to the object whose outline is given,
/// and the rest: a piece is of the object that has most of it. They are
/// kept whole, since an outline cut a second time is not the same to the
/// last nanometre.
#[allow(clippy::type_complexity)]
fn of_outline(
    area: Vec<edge_geom::ExPolygon>,
    outline: &[edge_geom::ExPolygon],
) -> Result<(Vec<edge_geom::ExPolygon>, Vec<edge_geom::ExPolygon>), edge_clip::ClipError> {
    let bounds = |region: &edge_geom::ExPolygon| {
        (region.contour.points.iter()).fold(
            [i64::MAX, i64::MAX, i64::MIN, i64::MIN],
            |[x0, y0, x1, y1], p| [x0.min(p.x), y0.min(p.y), x1.max(p.x), y1.max(p.y)],
        )
    };
    let boxes: Vec<_> = outline.iter().map(bounds).collect();
    let (mut own, mut others) = (Vec::new(), Vec::new());
    for piece in area {
        let [x0, y0, x1, y1] = bounds(&piece);
        let near: Vec<edge_geom::ExPolygon> = (outline.iter().zip(&boxes))
            .filter(|(_, [a0, b0, a1, b1])| *a0 <= x1 && *a1 >= x0 && *b0 <= y1 && *b1 >= y0)
            .map(|(region, _)| region.clone())
            .collect();
        let shared: f64 = match near.is_empty() {
            true => 0.0,
            false => (edge_clip::intersection(std::slice::from_ref(&piece), &near)?.iter())
                .map(edge_geom::ExPolygon::area_mm2)
                .sum(),
        };
        match shared > 0.5 * piece.area_mm2() {
            true => own.push(piece),
            false => others.push(piece),
        }
    }
    Ok((own, others))
}

/// Where supports are asked for and kept off on every layer.
#[derive(Default)]
pub(crate) struct Annotated {
    /// For each object, in the order asked for: its support enforcers and
    /// blockers cut at the layer, each whole though it may reach over
    /// another object, and what is painted under its parts
    /// (PrintObjectSlice.cpp `slice_support_volumes`).
    pub(crate) by_object: Vec<edge_support::Annotations>,
    /// Those of all of them together, each only where it lies over its own
    /// object.
    pub(crate) over_parts: edge_support::Annotations,
}

/// What is asked for of supports on the objects at `places`, with one or
/// none of them all that `own` tells. Where there are to be `anchors`, what
/// is painted for them has supports as an enforcer has (PrintObject.cpp
/// `append_anchor_paint_enforcers`).
pub(crate) fn support_annotations(
    own: &[crate::OwnObject],
    places: &[usize],
    bodies: &[edge_3mf::Body],
    planes: &[f64],
    making: edge_slice::Making,
    anchors: bool,
) -> Result<Annotated, crate::Failure> {
    use crate::PartKind;
    use rayon::prelude::*;
    let none = edge_support::Annotations {
        enforcers: vec![Vec::new(); planes.len()],
        blockers: vec![Vec::new(); planes.len()],
        bridges: Vec::new(),
        blocking_volumes: vec![Vec::new(); planes.len()],
        painted_blockers: vec![Vec::new(); planes.len()],
        ..edge_support::Annotations::default()
    };
    let mut found = Annotated {
        by_object: vec![none.clone(); places.len().max(1)],
        over_parts: none,
    };
    for (at, object) in own.iter().enumerate() {
        let place = match places {
            [] | [_] => 0,
            places => match places.iter().position(|place| *place == object.object) {
                Some(place) => place,
                None => continue,
            },
        };
        let annotations = &mut found.by_object[place];
        let mut marked = None;
        let over_parts = &mut found.over_parts;
        let volumes: Vec<&crate::OwnVolume> = (object.volumes.iter())
            .filter(|volume| {
                matches!(
                    volume.kind,
                    PartKind::SupportEnforcer | PartKind::SupportBlocker
                )
            })
            .collect();
        if !volumes.is_empty() {
            let parts: Vec<edge_slice::Body<'_>> = (bodies.iter())
                .filter(|body| body.part.is_some_and(|(of, _)| of == at))
                .map(|body| edge_slice::Body {
                    solid: &body.solid,
                    negative: body.negative.as_ref(),
                    filament: 1,
                    cut: body.cuts(),
                })
                .collect();
            let outline = edge_slice::slice_regions(&parts, planes, making)?;
            for volume in volumes {
                // An enforcer is taken whole as a blocker is, for all that it
                // asks for supports under its own object alone: cut to the
                // part here, and once more to what hangs over, its outline
                // has other corners, and tree supports set their tips from
                // those (TreeSupport.cpp `detect_overhangs`).
                let cut: Vec<Vec<edge_geom::ExPolygon>> = match &volume.cut {
                    Some(cut) => edge_slice::slice_cut(cut, planes),
                    None => edge_slice::slice(&volume.mesh, planes),
                }
                .into_par_iter()
                .map(|layer| match layer.polygons.is_empty() {
                    true => Ok(Vec::new()),
                    false => edge_clip::union(&layer.polygons),
                })
                .collect::<Result<_, edge_clip::ClipError>>()?;
                let enforces = volume.kind == PartKind::SupportEnforcer;
                let over: Vec<Vec<edge_geom::ExPolygon>> = (cut.par_iter().zip(&outline))
                    .map(|(cut, outline)| match enforces || own.len() > 1 {
                        true => edge_clip::intersection(cut, &outline.regions),
                        false => Ok(cut.clone()),
                    })
                    .collect::<Result<_, _>>()?;
                let into = match enforces {
                    true => &mut over_parts.enforcers,
                    false => &mut over_parts.blockers,
                };
                for (layer, areas) in into.iter_mut().zip(over) {
                    layer.extend(areas);
                }
                if enforces {
                    for (layer, areas) in annotations.enforcers.iter_mut().zip(cut) {
                        layer.extend(areas);
                    }
                } else {
                    for ((layer, volumes), areas) in (annotations.blockers.iter_mut())
                        .zip(annotations.blocking_volumes.iter_mut())
                        .zip(cut)
                    {
                        volumes.extend(areas.iter().cloned());
                        layer.extend(areas);
                    }
                }
            }
        }
        for kind in [
            edge_3mf::SupportPaint::Enforcer,
            edge_3mf::SupportPaint::Blocker,
            edge_3mf::SupportPaint::Mark(edge_3mf::SupportMark::Anchor),
        ] {
            let (into, over) = match kind {
                edge_3mf::SupportPaint::Blocker => {
                    (&mut annotations.blockers, &mut over_parts.blockers)
                }
                edge_3mf::SupportPaint::Mark(_) if !anchors => continue,
                _ => (&mut annotations.enforcers, &mut over_parts.enforcers),
            };
            // What faces down of it, up to the plane the layer over it is
            // cut at (PrintObject.cpp `project_and_append_custom_facets`:
            // "Project downward facing painted areas upwards to their
            // respective slicing plane"). Not as the reference: upright
            // pieces, which it hands tree supports as points to grow a tip
            // from, are not followed.
            let Some((_, cut)) = object.support_paint_cut.iter().find(|(of, _)| *of == kind) else {
                continue;
            };
            let laid = (edge_slice::facing_down(cut, planes).into_par_iter())
                .map(|pieces| match pieces.is_empty() {
                    true => Ok(Vec::new()),
                    false => edge_clip::union(&pieces),
                })
                .collect::<Result<Vec<Vec<edge_geom::ExPolygon>>, _>>()?;
            if kind == edge_3mf::SupportPaint::Blocker {
                for (layer, areas) in annotations.painted_blockers.iter_mut().zip(&laid) {
                    layer.extend(areas.iter().cloned());
                }
            }
            for ((layer, over), areas) in into.iter_mut().zip(over).zip(laid) {
                over.extend(areas.iter().cloned());
                layer.extend(areas);
            }
        }
        for (corners, mark, part) in &object.support_marks {
            let mark = match mark {
                edge_3mf::SupportMark::Fin => edge_support::Mark::Fin,
                edge_3mf::SupportMark::Anchor => edge_support::Mark::Anchor,
                edge_3mf::SupportMark::Stabilizer => edge_support::Mark::Stabilizer,
            };
            // Patches are one part's alone.
            let of = (mark, *part);
            if marked != Some(of) {
                marked = Some(of);
                annotations.painted.push((mark, Vec::new()));
            }
            if let Some((_, triangles)) = annotations.painted.last_mut() {
                triangles.push(corners.map(|corner| corner.map(f64::from)));
            }
        }
    }
    Ok(found)
}

/// Whether supports are painted onto an upright part of an object, which
/// the reference grows branches to and [`support_annotations`]
/// leaves out.
pub(crate) fn paints_a_wall(object: &crate::OwnObject) -> bool {
    object.support_paint.iter().any(|(triangle, kind)| {
        let [a, b, c] = triangle.map(|corner| corner.map(f64::from));
        let across =
            |i: usize, j: usize| (b[i] - a[i]) * (c[j] - a[j]) - (b[j] - a[j]) * (c[i] - a[i]);
        let upright = across(0, 1) == 0.0 && (across(1, 2) != 0.0 || across(2, 0) != 0.0);
        *kind == edge_3mf::SeamPaint::Enforcer && upright
    })
}

/// Refuses organic supports whose tips or branches are thinner than the
/// lines they are laid in, as the reference does before it slices
/// ([`edge_support::SupportSettings::branch_fault`]).
pub(crate) fn check_branches(
    settings: &Settings,
    support: &edge_support::SupportSettings,
    height: f64,
) -> Result<(), crate::Failure> {
    // Filament 1's nozzle for whichever filament is in use, as there
    // (Flow.cpp `support_material_flow`).
    let filaments = [support.filament.max(1), support.interface_filament.max(1)];
    let nozzles: Vec<f64> = (crate::nozzle_process::nozzles_of(settings, &filaments)?.into_iter())
        .map(|(_, diameter)| diameter)
        .filter(|diameter| *diameter > 0.0)
        .collect();
    match support.branch_fault(height, &nozzles)? {
        Some(fault) => Err(fault.into()),
        None => Ok(()),
    }
}

/// The parts of each object, by its place among `places`, whose supports'
/// dense layers have settings of their own, first the object's others
/// (PrintObject.cpp `support_groups`, `support_group_masks`); none for an
/// object whose parts all go by its settings.
pub(crate) fn support_groups(
    settings: &Settings,
    support: &edge_support::SupportSettings,
    own: &[crate::OwnObject],
    places: &[usize],
    bodies: &[edge_3mf::Body],
    planes: &[f64],
    making: edge_slice::Making,
) -> Result<Vec<Vec<edge_support::PartGroup>>, crate::Failure> {
    let of_object = |place: &usize| -> Result<Vec<edge_support::PartGroup>, crate::Failure> {
        let Some((at, object)) = (own.iter().enumerate()).find(|(_, own)| own.object == *place)
        else {
            return Ok(Vec::new());
        };
        let mut found = vec![support.clone()];
        let mut group_of = vec![0; object.volumes.len()];
        for (volume, group) in object.volumes.iter().zip(&mut group_of) {
            let mut theirs = BTreeMap::new();
            if volume.kind == crate::PartKind::Normal {
                lay_over(&mut theirs, settings, &volume.settings, |key| {
                    PART_SUPPORT_FOLLOWED.contains(&key)
                });
            }
            if theirs.is_empty() {
                continue;
            }
            let theirs =
                edge_support::SupportSettings::from_settings(&laid_over(settings, &theirs))?;
            *group = match found.iter().position(|seen| *seen == theirs) {
                Some(seen) => seen,
                None => {
                    found.push(theirs);
                    found.len() - 1
                }
            };
        }
        if found.len() < 2 {
            return Ok(Vec::new());
        }
        (found.into_iter().enumerate())
            .map(|(group, settings)| {
                let parts: Vec<edge_slice::Body<'_>> = (bodies.iter())
                    .filter(|body| {
                        (body.part).is_some_and(|(of, part)| of == at && group_of[part] == group)
                    })
                    .map(|body| edge_slice::Body {
                        solid: &body.solid,
                        negative: body.negative.as_ref(),
                        filament: 1,
                        cut: body.cuts(),
                    })
                    .collect();
                let mask = edge_slice::slice_regions(&parts, planes, making)?
                    .into_iter()
                    .map(|layer| layer.regions)
                    .collect();
                Ok(edge_support::PartGroup { settings, mask })
            })
            .collect()
    };
    places.iter().map(of_object).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use edge_mesh::{Mesh, primitives};

    use crate::{Chosen, Loaded, Overrides, OwnObject, OwnVolume, PartKind, Sliced, Unwatched};

    /// Two 10 mm cubes 5 mm apart, each an object; the second sets
    /// `object` for itself and its part `part`, and `extra` are its
    /// modifiers and the like, already in world coordinates.
    pub(crate) fn two_cubes(
        object: &[(&str, &str)],
        part: &[(&str, &str)],
        extra: Vec<OwnVolume>,
        ranges: Vec<edge_3mf::LayerRange>,
        process: &str,
    ) -> Sliced {
        let cube = |x: f32| {
            Mesh::from_triangle_soup(primitives::cuboid([x, 0.0, 0.0], [x + 10.0, 10.0, 10.0]))
        };
        two_of(&cube, object, part, extra, ranges, process)
    }

    /// The same of two of `cube`, 10 mm in each direction from the x it is
    /// given.
    fn two_of(
        cube: &dyn Fn(f32) -> Mesh,
        object: &[(&str, &str)],
        part: &[(&str, &str)],
        extra: Vec<OwnVolume>,
        ranges: Vec<edge_3mf::LayerRange>,
        process: &str,
    ) -> Sliced {
        laid(loaded_two(cube, object, part, extra, ranges), process)
    }

    fn loaded_two(
        cube: &dyn Fn(f32) -> Mesh,
        object: &[(&str, &str)],
        part: &[(&str, &str)],
        extra: Vec<OwnVolume>,
        ranges: Vec<edge_3mf::LayerRange>,
    ) -> Loaded {
        let pairs = |list: &[(&str, &str)]| -> Vec<(String, String)> {
            list.iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect()
        };
        let mut volumes = vec![OwnVolume {
            placed: None,
            kind: PartKind::Normal,
            name: "cube".into(),
            filament: Some(1),
            settings: pairs(part),
            mesh: Mesh::default(),
            cut: None,
        }];
        volumes.extend(extra);
        Loaded {
            pictures: Default::default(),
            bodies: vec![
                edge_3mf::Body {
                    solid: cube(0.0),
                    negative: None,
                    filament: 1,
                    given: true,
                    of_object: None,
                    part: None,
                    object: None,
                    cut: None,
                    negative_cut: None,
                },
                edge_3mf::Body {
                    solid: cube(15.0),
                    negative: None,
                    filament: 1,
                    given: true,
                    of_object: None,
                    part: Some((0, 0)),
                    object: None,
                    cut: None,
                    negative_cut: None,
                },
            ],
            painted: Vec::new(),
            fuzzy_painted: Vec::new(),
            settings: None,
            unread: Vec::new(),
            own: vec![OwnObject {
                object: 1,
                name: "second".into(),
                filament: None,
                settings: pairs(object),
                volumes,
                ranges,
                support_paint: Vec::new(),
                support_paint_cut: Vec::new(),
                support_marks: Vec::new(),
                layer_height_profile: None,
                solid: cube(15.0),
            }],
            objects: vec![cube(0.0), cube(15.0)],
            middles: Vec::new(),
            sizes: Vec::new(),
            turns: Vec::new(),
            labels: Vec::new(),
            brim_ears: Vec::new(),
            parts: Vec::new(),
            plate: 0,
            first_layer_sequence: Vec::new(),
            plate_name: String::new(),
            plate_settings: Default::default(),
            bounds: ([0.0; 3], [25.0, 10.0, 10.0]),
            placed: true,
            lone: false,
            on_bed: false,
            custom_gcode: None,
        }
    }

    /// The same two cubes with nothing set for either: known by their places
    /// on the plate only.
    fn plain_two(cube: &dyn Fn(f32) -> Mesh, process: &str) -> Sliced {
        plain_two_in([1, 1], cube, process)
    }

    /// The same, each in a filament of its own.
    fn plain_two_in(filaments: [usize; 2], cube: &dyn Fn(f32) -> Mesh, process: &str) -> Sliced {
        let body = |x: f32, place: usize| edge_3mf::Body {
            solid: cube(x),
            negative: None,
            filament: filaments[place],
            given: true,
            of_object: None,
            part: None,
            object: Some(place),
            cut: None,
            negative_cut: None,
        };
        let loaded = Loaded {
            pictures: Default::default(),
            bodies: vec![body(0.0, 0), body(15.0, 1)],
            painted: Vec::new(),
            fuzzy_painted: Vec::new(),
            settings: None,
            unread: Vec::new(),
            own: Vec::new(),
            objects: vec![cube(0.0), cube(15.0)],
            middles: Vec::new(),
            sizes: Vec::new(),
            turns: Vec::new(),
            labels: Vec::new(),
            brim_ears: Vec::new(),
            parts: Vec::new(),
            plate: 0,
            first_layer_sequence: Vec::new(),
            plate_name: String::new(),
            plate_settings: Default::default(),
            bounds: ([0.0; 3], [25.0, 10.0, 10.0]),
            placed: true,
            lone: false,
            on_bed: false,
            custom_gcode: None,
        };
        laid(loaded, process)
    }

    fn laid(loaded: Loaded, process: &str) -> Sliced {
        let printer = Settings::from_json(
            r#"{"machine_start_gcode": "G28", "before_layer_change_gcode": "G92 E0", "printable_area": ["-50x-50", "150x-50", "150x150", "-50x150"],
                "nozzle_diameter": ["0.4"], "printable_height": "200"}"#,
        )
        .unwrap();
        let chosen = Chosen {
            machine: Some(("printer".into(), printer)),
            process: Some(("process".into(), Settings::from_json(process).unwrap())),
            filaments: Vec::new(),
        };
        let job = crate::prepare(loaded, &chosen, &Overrides::default()).unwrap();
        crate::slice(job, &Unwatched).unwrap()
    }

    /// The reference counts the regions of each object by itself, so that a
    /// part's shell is the same whatever its neighbour prints in: its own
    /// walls bound it, not one set of walls about both. It shows where a top
    /// has one wall alone (`only_one_wall_top`): on the U1 two shallow bowls
    /// with three walls, one in each of two filaments, have 785.1 mm of solid
    /// fill in the reference as in one filament; here it was 715.3.
    #[test]
    fn a_neighbour_in_another_filament_leaves_a_parts_shell_as_it_is() {
        let mound = |x: f32| {
            let steps = (0..10).map(|step| {
                let (inset, low) = (1.3 * step as f32, 0.2 * step as f32);
                let far = 30.0 - inset;
                let low = if step == 0 { 0.0 } else { 1.0 + low };
                primitives::cuboid(
                    [3.0 * x + inset, inset, low],
                    [3.0 * x + far, far, 1.2 + 0.2 * step as f32],
                )
            });
            Mesh::from_triangle_soup(steps.flatten().collect::<Vec<_>>())
        };
        let process = r#"{"filament_diameter": ["1.75", "1.75"], "wall_loops": "3",
            "only_one_wall_top": "1", "top_shell_layers": "4", "bottom_shell_layers": "2", "enable_prime_tower": "0",
            "ensure_vertical_shell_thickness": "ensure_all", "sparse_infill_density": "15%",
            "layer_height": "0.2", "initial_layer_print_height": "0.2", "skirt_loops": "0"}"#;
        // How long the fill of each kind is over the whole plate.
        let fill = |filaments: [usize; 2]| -> std::collections::BTreeMap<String, f64> {
            let sliced = plain_two_in(filaments, &mound, process);
            let mut long = std::collections::BTreeMap::new();
            for path in sliced.fills_by.iter().flatten().flatten() {
                *long.entry(format!("{:?}", path.role)).or_default() += path.length_mm();
            }
            long
        };
        let (alone, beside) = (fill([1, 1]), fill([1, 2]));
        assert!(alone.len() > 2, "{alone:?}");
        assert_eq!(
            alone.keys().collect::<Vec<_>>(),
            beside.keys().collect::<Vec<_>>()
        );
        for (role, long) in &alone {
            assert!(
                (beside[role] - long).abs() < 1e-3 * long,
                "{role}: {alone:?} {beside:?}"
            );
        }
    }

    /// The walls of the layer `index` that lie in x from `low` to `high`.
    pub(crate) fn loops_within(sliced: &Sliced, index: usize, low: f64, high: f64) -> usize {
        (0..sliced.slots.len())
            .flat_map(|slot| &sliced.walls_by[slot][index].loops)
            .filter(|wall| {
                wall.polygon.points.iter().all(|point| {
                    let x = edge_geom::unscaled(point.x);
                    x >= low && x <= high
                })
            })
            .count()
    }

    /// Each slot's filament, how many outer and inner walls it lays and
    /// the kinds of its lines, over the whole print.
    fn laid_in(sliced: &Sliced, slot: usize) -> (usize, usize, usize, BTreeSet<String>) {
        let loops = || sliced.walls_by[slot].iter().flat_map(|walls| &walls.loops);
        (
            sliced.slots[slot],
            loops().filter(|wall| wall.depth == 0).count(),
            loops().filter(|wall| wall.depth > 0).count(),
            (sliced.fills_by[slot].iter().flatten())
                .map(|path| format!("{:?}", path.role))
                .collect(),
        )
    }

    const FOUR: &str = r#"{"filament_diameter": ["1.75", "1.75", "1.75", "1.75"],
        "wall_loops": "2", "only_one_wall_top": "0", "detect_thin_wall": "0"}"#;

    /// Surfaces of several regions are filled together where they meet, by
    /// the first region with a part in it, and else by their own.
    #[test]
    fn surfaces_that_meet_are_filled_by_the_first_of_their_regions() {
        let square = |x: f64| edge_infill::Surface {
            kind: edge_infill::SurfaceKind::Sparse,
            area: edge_geom::ExPolygon {
                contour: edge_geom::Polygon {
                    points: [(0.0, 0.0), (5.0, 0.0), (5.0, 5.0), (0.0, 5.0)]
                        .map(|(left, y)| edge_geom::Point2::from_mm(x + left, y))
                        .to_vec(),
                },
                holes: Vec::new(),
            },
            angle: None,
        };
        let regions = [
            vec![square(0.0), square(100.0)],
            vec![square(5.0), square(50.0)],
            vec![square(10.0), square(55.0), square(200.0)],
        ];
        let regions: Vec<&[edge_infill::Surface]> = regions.iter().map(Vec::as_slice).collect();
        let mine = |laid_by: [usize; 3], own: usize| -> Vec<Vec<f64>> {
            (fills_that_meet(&regions, &laid_by, own).unwrap().iter())
                .map(|surfaces| {
                    (surfaces.iter())
                        .map(|surface| edge_geom::unscaled(surface.area.contour.points[0].x))
                        .collect()
                })
                .collect()
        };
        let apart = [0, 1, 2];
        assert_eq!(mine(apart, 0), [vec![0.0, 100.0], vec![5.0], vec![10.0]]);
        assert_eq!(mine(apart, 1), [vec![], vec![50.0], vec![55.0]]);
        assert_eq!(mine(apart, 2), [vec![], vec![], vec![200.0]]);
        // The third's walls are laid with the first's.
        let walled = [0, 1, 0];
        assert_eq!(
            mine(walled, 0),
            [vec![0.0, 100.0], vec![5.0], vec![10.0, 200.0]]
        );
        assert_eq!(mine(walled, 1), [vec![], vec![50.0], vec![55.0]]);
        assert!(mine(walled, 2).iter().all(Vec::is_empty));
    }

    #[test]
    fn features_of_an_object_print_in_filaments_of_their_own() {
        let sliced = two_cubes(
            &[
                ("outer_wall_filament", "2"),
                ("sparse_infill_filament", "3"),
                ("top_surface_filament", "4"),
            ],
            &[],
            Vec::new(),
            Vec::new(),
            FOUR,
        );
        assert_eq!(sliced.used, [1, 2, 3, 4]);
        assert!(sliced.gaps().iter().all(|note| !note.contains("_filament")));
        let layers = sliced.layers.len();
        let mut seen = Vec::new();
        for slot in 0..sliced.slots.len() {
            let (filament, outer, inner, lines) = laid_in(&sliced, slot);
            let islands: usize = (sliced.walls_by[slot].iter())
                .flat_map(|walls| &walls.islands)
                .map(|island| island.len())
                .sum();
            assert_eq!(islands, outer + inner);
            let lines: Vec<String> = lines.into_iter().collect();
            seen.push((filament, outer, inner, lines.join(" ")));
        }
        seen.sort();
        let all = "BottomSurface InternalBridge SolidInfill SparseInfill TopSolidInfill";
        assert_eq!(
            seen,
            [
                // The second cube, but for its other features; the first.
                (1, 0, layers, "InternalBridge SolidInfill".to_owned()),
                (1, layers, layers, all.to_owned()),
                (2, layers, 0, "BottomSurface".to_owned()),
                (3, 0, 0, "SparseInfill".to_owned()),
                (4, 0, 0, "TopSolidInfill".to_owned()),
            ]
        );
        // Each has its turn on a layer it lays something on, and no other.
        let turns = |layer: usize| -> BTreeSet<usize> {
            (sliced.entries.iter())
                .filter(|entry| entry.layer == layer)
                .map(|entry| sliced.slots[entry.filament])
                .collect()
        };
        assert_eq!(turns(0), BTreeSet::from([1, 2]));
        assert_eq!(turns(layers / 2), BTreeSet::from([1, 2, 3]));
        assert_eq!(turns(layers - 1), BTreeSet::from([1, 2, 4]));
    }

    #[test]
    fn a_modifier_and_a_height_range_name_filaments_for_features() {
        let sliced = two_cubes(
            &[],
            &[],
            vec![modifier(
                [20.0, -1.0, -1.0],
                [30.0, 11.0, 11.0],
                &[("sparse_infill_filament", "2")],
            )],
            vec![edge_3mf::LayerRange {
                min_z: 0.0,
                max_z: 5.0,
                settings: vec![("extruder".into(), "3".into())],
            }],
            FOUR,
        );
        let lays = |filament: usize, layer: usize| {
            (0..sliced.slots.len()).any(|slot| {
                sliced.slots[slot] == filament
                    && !(sliced.walls_by[slot][layer].loops.is_empty()
                        && sliced.fills_by[slot][layer].is_empty())
            })
        };
        let (low, high) = (12, sliced.layers.len() / 2 + 5);
        assert!(lays(3, low) && !lays(3, high));
        // The modifier is laid over the range, whose filament its parent
        // has there.
        assert!(lays(2, low) && lays(2, high));
    }

    /// Regions laid alike are filled as one, by the first of them that
    /// has anything on the layer. The first having nothing there, both
    /// laid the lines of the other.
    #[test]
    fn what_a_height_range_fills_is_laid_once() {
        let sliced = two_cubes(
            &[],
            &[],
            Vec::new(),
            vec![edge_3mf::LayerRange {
                min_z: 0.0,
                max_z: 5.0,
                settings: vec![("wall_loops".into(), "3".into())],
            }],
            r#"{"wall_loops": "2"}"#,
        );
        for layer in 0..sliced.layers.len() {
            let paths: Vec<_> = (sliced.fills_by.iter())
                .flat_map(|fills| &fills[layer])
                .map(|path| &path.points)
                .collect();
            for (at, path) in paths.iter().enumerate() {
                assert!(!paths[..at].contains(path), "twice on layer {layer}");
            }
        }
    }

    #[test]
    fn an_objects_brim_is_laid_in_the_filament_named_for_it() {
        let brim = r#"{"filament_diameter": ["1.75", "1.75", "1.75"], "brim_type": "outer_only",
            "brim_width": "2"}"#;
        let own = [("brim_filament_id", "3")];
        let sliced = two_cubes(&own, &[], Vec::new(), Vec::new(), brim);
        assert_eq!(sliced.used, [1, 3]);
        let first: Vec<usize> = (sliced.entries.iter())
            .filter(|entry| entry.layer == 0)
            .map(|entry| sliced.slots[entry.filament])
            .collect();
        assert_eq!(first, [1, 3]);
        assert!(
            (sliced.entries.iter())
                .filter(|entry| entry.layer > 0)
                .all(|entry| sliced.slots[entry.filament] == 1)
        );
        // The second cube stands from 15 mm in x.
        for (filament, piece) in sliced.brim_shares.as_ref().unwrap() {
            let edge_adhesion::BrimPiece::Whole(line) = piece else {
                panic!("a brim of one filament is laid whole")
            };
            let far = line.polygon.points.iter().map(|point| point.x).max();
            let second = edge_geom::unscaled(far.unwrap()) > 14.0;
            assert_eq!(*filament, if second { 3 } else { 1 });
        }
        // Not chosen, it goes with the filament that prints the object.
        let own = [("extruder", "3")];
        let sliced = two_cubes(&own, &[], Vec::new(), Vec::new(), brim);
        assert!(
            sliced
                .brim_shares
                .is_none_or(|shares| shares.iter().all(|(own, _)| *own == 1))
        );
        // Without a brim, or with one the plate has not, nothing changes.
        for plate in [
            r#"{"filament_diameter": ["1.75", "1.75", "1.75"], "brim_type": "no_brim"}"#,
            "{}",
        ] {
            assert_eq!(
                two_cubes(&own, &[], Vec::new(), Vec::new(), plate).used,
                [1]
            );
        }
    }

    #[test]
    fn an_object_and_a_part_set_their_own_walls() {
        let plain = two_cubes(&[], &[], Vec::new(), Vec::new(), r#"{"wall_loops": "2"}"#);
        assert_eq!(plain.slots.len(), 1);
        assert_eq!(loops_within(&plain, 20, -1.0, 11.0), 2);
        assert_eq!(loops_within(&plain, 20, 14.0, 26.0), 2);
        // The second object's own count, and the part's over it.
        let own = two_cubes(
            &[("wall_loops", "4")],
            &[],
            Vec::new(),
            Vec::new(),
            r#"{"wall_loops": "2"}"#,
        );
        assert_eq!(own.slots, vec![1, 1]);
        assert_eq!(loops_within(&own, 20, -1.0, 11.0), 2);
        assert_eq!(loops_within(&own, 20, 14.0, 26.0), 4);
        let part = two_cubes(
            &[("wall_loops", "4")],
            &[("wall_loops", "3")],
            Vec::new(),
            Vec::new(),
            r#"{"wall_loops": "2"}"#,
        );
        assert_eq!(loops_within(&part, 20, 14.0, 26.0), 3);
        // A part that sets back what its object changed is the plate's.
        let back = two_cubes(
            &[("wall_loops", "4")],
            &[("wall_loops", "2")],
            Vec::new(),
            Vec::new(),
            r#"{"wall_loops": "2"}"#,
        );
        assert_eq!(back.slots.len(), 1);
        // What is set and not followed is said; what a part may not set
        // is not, as the reference takes no notice of it either.
        let noted = two_cubes(
            &[
                ("seam_position", "back"),
                ("raft_layers", "2"),
                ("support_base_pattern", "honeycomb"),
                ("bridge_no_support", "1"),
                ("support_interface_interlock_layers", "3"),
                ("bridge_fill_order", "outward"),
                ("mmu_segmented_region_max_width", "2"),
                ("travel_speed", "50"),
            ],
            &[("brim_width", "9")],
            Vec::new(),
            Vec::new(),
            "{}",
        );
        let gaps = noted.gaps();
        assert!(
            (gaps.iter())
                .any(|gap| gap
                    .starts_with("mmu_segmented_region_max_width: set on object \"second\"")),
            "{gaps:?}"
        );
        for followed in [
            "bridge_no_support",
            "support_interface_interlock",
            "bridge_fill_order",
        ] {
            assert!(
                !gaps.iter().any(|gap| gap.starts_with(followed)),
                "{gaps:?}"
            );
        }
        assert!(!(gaps.iter()).any(|gap| gap.starts_with("support_base_pattern")));
        assert!(!gaps.iter().any(|gap| gap.starts_with("seam_position")));
        assert!(!gaps.iter().any(|gap| gap.starts_with("raft_layers")));
        assert!(!gaps.iter().any(|gap| gap.starts_with("travel_speed")));
        assert!(!gaps.iter().any(|gap| gap.starts_with("brim_width")));
    }

    #[test]
    fn what_is_an_objects_and_what_is_a_parts_is_told_apart() {
        // Of the reference's `PrintObjectConfig`: an object's alone.
        for key in [
            "bridge_no_support",
            "support_base_pattern",
            "support_interface_interlock",
            "support_interface_interlock_beam_lines",
            "support_interface_interlock_layers",
            "support_interface_not_for_body",
        ] {
            let at = settable(key);
            assert!(at.on_object && at.followed_on_object, "{key}");
            assert!(!at.on_part && !at.on_range, "{key}");
        }
        // Of its `PrintRegionConfig`: a part's and a height range's too.
        for key in ["bridge_fill_order", "filament_ironing_speed"] {
            let at = settable(key);
            assert!(
                at.followed_on_object && at.followed_on_part && at.followed_on_range,
                "{key}"
            );
        }
    }

    /// A table: a 4 mm leg 5 mm high under a 10 mm top, 10 mm high in all.
    fn table(x: f32) -> Mesh {
        let mut whole =
            Mesh::from_triangle_soup(primitives::cuboid([x + 3.0, 3.0, 0.0], [x + 7.0, 7.0, 5.0]));
        whole.append(
            &Mesh::from_triangle_soup(primitives::cuboid([x, 0.0, 5.0], [x + 10.0, 10.0, 10.0])),
            &edge_mesh::Transform::IDENTITY,
        );
        whole
    }

    /// How many support lines start in x from `low` to `high`.
    fn supports_within(sliced: &Sliced, low: f64, high: f64) -> usize {
        (sliced.supports.iter().flatten())
            .filter(|line| {
                let x = edge_geom::unscaled(line.points[0].x);
                x >= low && x <= high
            })
            .count()
    }

    /// The filaments the dense layers of supports are laid in, and how many
    /// layers have some, in x from `low` to `high`.
    fn dense_within(sliced: &Sliced, low: f64, high: f64) -> (BTreeSet<usize>, usize) {
        let (mut filaments, mut layers) = (BTreeSet::new(), BTreeSet::new());
        for (at, entry) in sliced.entries.iter().enumerate() {
            for line in sliced.supports_in(at) {
                let x = edge_geom::unscaled(line.points[0].x);
                if line.role == edge_extrusion::Role::SupportInterface && x >= low && x <= high {
                    filaments.insert(sliced.slots[entry.filament]);
                    layers.insert(entry.layer);
                }
            }
        }
        (filaments, layers.len())
    }

    const HELD: &str = r#"{"enable_support": "1", "support_type": "normal(auto)",
        "support_top_z_distance": "0.2", "support_interface_top_layers": "2",
        "slow_down_for_layer_cooling": ["0", "0", "0"],
        "filament_max_volumetric_speed": ["30", "30", "30"],
        "filament_diameter": ["1.75", "1.75", "1.75"]}"#;

    #[test]
    fn dense_layers_are_a_filament_of_their_objects_or_parts() {
        let sliced = |object: &[(&str, &str)], part: &[(&str, &str)]| {
            two_of(&table, object, part, Vec::new(), Vec::new(), HELD)
        };
        let filament = [("support_interface_filament", "2")];
        for own in [sliced(&filament, &[]), sliced(&[], &filament)] {
            // The first's go in whichever is in hand.
            assert_eq!(dense_within(&own, -5.0, 13.0).1, 2);
            assert_eq!(dense_within(&own, 13.0, 30.0), (BTreeSet::from([2]), 2));
            assert_eq!(own.used, [1, 2]);
            assert!(!own.gaps().iter().any(|gap| gap.contains("_filament")));
        }
        // A part's over its object's; what lies under them stays in the
        // tool in hand.
        let both = sliced(&filament, &[("support_interface_filament", "3")]);
        assert_eq!(dense_within(&both, 13.0, 30.0).0, BTreeSet::from([3]));
        assert_eq!(both.used, [1, 3]);
    }

    /// A layer whose only inner line is what fills the gap between two
    /// outer walls has the walls' filament among its own, as there
    /// (ToolOrdering.cpp `collect_extruders`), and one with outer walls
    /// alone does not, where the reference changes to it for nothing.
    #[test]
    fn gap_fill_alone_brings_the_walls_filament_to_its_layers() {
        // A block 2 mm tall with a fin on it: two outer walls 0.45 mm wide
        // and 0.3 mm between them.
        let finned = |x: f32| {
            let mut whole =
                Mesh::from_triangle_soup(primitives::cuboid([x, 0.0, 0.0], [x + 10.0, 10.0, 2.0]));
            let fin = primitives::cuboid([x + 2.0, 4.0, 2.0], [x + 8.0, 5.2, 10.0]);
            whole.append(
                &Mesh::from_triangle_soup(fin),
                &edge_mesh::Transform::IDENTITY,
            );
            whole
        };
        let process = r#"{"wall_generator": "classic", "wall_loops": "1",
            "filament_diameter": ["1.75", "1.75"], "gap_infill_speed": "50",
            "gap_fill_target": "everywhere", "filter_out_gap_fill": "0"}"#;
        // All of the second in 1, but its walls behind the outer one.
        let part = [
            ("wall_filament", "2"),
            ("outer_wall_filament", "1"),
            ("sparse_infill_filament", "1"),
            ("solid_infill_filament", "1"),
        ];
        let sliced = two_of(&finned, &[], &part, Vec::new(), Vec::new(), process);
        let mut gaps = BTreeSet::new();
        for (slot, layers) in sliced.fills_by.iter().enumerate() {
            for (layer, lines) in layers.iter().enumerate() {
                if sliced.slots[slot] == 2 && !lines.is_empty() {
                    let gap = |line: &edge_extrusion::ExtrusionPath| {
                        line.role == edge_extrusion::Role::GapFill
                    };
                    assert!(lines.iter().all(gap));
                    gaps.insert(layer);
                }
            }
        }
        let turns: BTreeSet<usize> = (sliced.entries.iter())
            .filter(|entry| sliced.slots[entry.filament] == 2)
            .map(|entry| entry.layer)
            .collect();
        assert!(
            gaps.len() > 10 && gaps.iter().all(|layer| *layer >= 10),
            "{gaps:?}"
        );
        assert_eq!(turns, gaps);
    }

    /// Two posts 6 mm apart with a deck across them.
    fn bridge(x: f32) -> Mesh {
        let mut whole =
            Mesh::from_triangle_soup(primitives::cuboid([x, 0.0, 0.0], [x + 2.0, 10.0, 5.0]));
        for (low, high) in [
            ([x + 8.0, 0.0, 0.0], [x + 10.0, 10.0, 5.0]),
            ([x, 0.0, 5.0], [x + 10.0, 10.0, 7.0]),
        ] {
            whole.append(
                &Mesh::from_triangle_soup(primitives::cuboid(low, high)),
                &edge_mesh::Transform::IDENTITY,
            );
        }
        whole
    }

    #[test]
    fn an_object_leaves_its_own_bridges_without_support() {
        let sliced = |object: &[(&str, &str)], process: &str| {
            two_of(&bridge, object, &[], Vec::new(), Vec::new(), process)
        };
        let none = HELD.replacen('{', r#"{"bridge_no_support": "1", "#, 1);
        let held = sliced(&[], HELD);
        let whole = supports_within(&held, 13.0, 30.0);
        assert!(whole > 0);
        // One of its own, against the plate's either way.
        let left = sliced(&[("bridge_no_support", "1")], HELD);
        assert_eq!(supports_within(&left, 13.0, 30.0), 0);
        assert_eq!(
            supports_within(&left, -5.0, 13.0),
            supports_within(&held, -5.0, 13.0)
        );
        let kept = sliced(&[("bridge_no_support", "0")], &none);
        assert_eq!(supports_within(&kept, 13.0, 30.0), whole);
        assert_eq!(supports_within(&kept, -5.0, 13.0), 0);
        for sliced in [left, kept] {
            assert!(
                !sliced
                    .gaps()
                    .iter()
                    .any(|gap| gap.starts_with("bridge_no_support"))
            );
        }
    }

    #[test]
    fn a_part_sets_the_dense_layers_that_hold_it_up() {
        let sliced =
            |part: &[(&str, &str)]| two_of(&table, &[], part, Vec::new(), Vec::new(), HELD);
        let more = sliced(&[("support_interface_top_layers", "4")]);
        assert_eq!(dense_within(&more, -5.0, 13.0).1, 2);
        assert_eq!(dense_within(&more, 13.0, 30.0).1, 4);
        // The gap over supports is an object's: one part that wants none
        // has none left anywhere in its object, and in no other
        // (PrintObject.cpp `support_groups_want_soluble`).
        let highest = |sliced: &Sliced, low: f64, high: f64| {
            (0..sliced.supports.len())
                .rfind(|layer| {
                    sliced.supports[*layer].iter().any(|line| {
                        let x = edge_geom::unscaled(line.points[0].x);
                        x >= low && x <= high
                    })
                })
                .unwrap()
        };
        let touching = sliced(&[("support_top_z_distance", "0")]);
        assert_eq!(
            highest(&touching, 13.0, 30.0),
            highest(&touching, -5.0, 13.0) + 1
        );
        // Its bottom then lies on them and is no bridge.
        let bridges = |sliced: &Sliced, low: f64, high: f64| {
            (sliced.fills_by.iter().flatten().flatten()).any(|line| {
                let x = edge_geom::unscaled(line.points[0].x);
                line.role == edge_extrusion::Role::BridgeInfill && x >= low && x <= high
            })
        };
        assert!(bridges(&more, 13.0, 30.0));
        assert!(bridges(&touching, -5.0, 13.0));
        assert!(!bridges(&touching, 13.0, 30.0));
        // At the speed of the first layer's fill, 60 mm/s unless set.
        let speeds = |sliced: &Sliced| -> BTreeSet<String> {
            let text = String::from_utf8(sliced.gcode("").unwrap().text).unwrap();
            let (mut layer, mut role, mut speed) = (0, String::new(), String::new());
            let mut found = BTreeSet::new();
            for line in text.lines() {
                layer += usize::from(line.starts_with(";LAYER_CHANGE"));
                if let Some(name) = line.strip_prefix(";TYPE:") {
                    role = name.to_owned();
                }
                if line.starts_with("G1 ")
                    && let Some(own) = line.split(' ').find_map(|word| word.strip_prefix('F'))
                {
                    speed = own.to_owned();
                }
                let lays = line.contains(" X") && line.contains(" E");
                if layer > 1 && role == "Bottom surface" && lays {
                    found.insert(speed.clone());
                }
            }
            found
        };
        assert_eq!(speeds(&more), BTreeSet::new());
        assert_eq!(speeds(&touching), BTreeSet::from(["3600".to_owned()]));
        // What is an object's in the reference too is said to be.
        let said = |sliced: &Sliced, key: &str| {
            (sliced.gaps().iter())
                .any(|gap| gap.starts_with(key) && gap.contains("the object's value is used"))
        };
        let wider = sliced(&[
            ("support_top_z_distance", "0.4"),
            ("support_threshold_angle", "50"),
            ("support_interface_spacing", "1"),
        ]);
        assert!(said(&wider, "support_top_z_distance"));
        assert!(said(&wider, "support_threshold_angle"));
        assert!(!said(&wider, "support_interface_spacing"));
        assert!(!said(&touching, "support_top_z_distance"));
        // So is how many under the older tree styles, and there alone.
        assert!(!said(&more, "support_interface_top_layers"));
        let tree = |style: &str| {
            let process = HELD.replace(
                r#""normal(auto)","#,
                &format!(r#""tree(auto)", "support_style": "{style}","#),
            );
            let part = [("support_interface_top_layers", "4")];
            two_of(&table, &[], &part, Vec::new(), Vec::new(), &process)
        };
        for style in ["tree_slim", "tree_hybrid"] {
            let older = tree(style);
            assert!(said(&older, "support_interface_top_layers"), "{style}");
            assert_eq!(dense_within(&older, 13.0, 30.0).1, 2, "{style}");
        }
        let organic = tree("organic");
        assert!(!said(&organic, "support_interface_top_layers"));
        assert_eq!(dense_within(&organic, 13.0, 30.0).1, 4);
        assert!(settable("support_interface_spacing").followed_on_part);
        assert!(settable("support_threshold_angle").on_part);
        assert!(!settable("support_threshold_angle").followed_on_part);
        assert!(!settable("enable_support").on_part);
    }

    /// PrintConfig.cpp `part_support_keys`: the pattern and the ironing of
    /// what holds a part up are its own.
    #[test]
    fn a_part_has_its_supports_ironed_and_laid_its_own_way() {
        let sliced =
            |part: &[(&str, &str)]| two_of(&table, &[], part, Vec::new(), Vec::new(), HELD);
        let of = |sliced: &Sliced, role: edge_extrusion::Role, low: f64, high: f64| -> f64 {
            (sliced.supports.iter().flatten())
                .filter(|line| {
                    let x = edge_geom::unscaled(line.points[0].x);
                    line.role == role && x >= low && x <= high
                })
                .map(edge_extrusion::ExtrusionPath::length_mm)
                .sum()
        };
        use edge_extrusion::Role::{SupportInterface, SupportIroning};
        let plain = sliced(&[]);
        assert_eq!(of(&plain, SupportIroning, -5.0, 30.0), 0.0);
        let ironed = sliced(&[
            ("support_ironing", "1"),
            ("support_ironing_spacing", "0.2"),
            ("support_ironing_flow", "20%"),
        ]);
        assert_eq!(ironed.gaps(), plain.gaps());
        assert_eq!(of(&ironed, SupportIroning, -5.0, 13.0), 0.0);
        assert!(of(&ironed, SupportIroning, 13.0, 30.0) > 100.0);
        // Solid where it is ironed, and as it was elsewhere.
        assert_eq!(
            of(&ironed, SupportInterface, -5.0, 13.0),
            of(&plain, SupportInterface, -5.0, 13.0)
        );
        assert!(
            of(&ironed, SupportInterface, 13.0, 30.0)
                > 1.5 * of(&plain, SupportInterface, 13.0, 30.0)
        );
        // Half as far apart, twice as long.
        let close = sliced(&[
            ("support_ironing", "1"),
            ("support_ironing_spacing", "0.1"),
            ("support_ironing_pattern", "concentric"),
        ]);
        let ratio =
            of(&close, SupportIroning, 13.0, 30.0) / of(&ironed, SupportIroning, 13.0, 30.0);
        assert!((ratio - 2.0).abs() < 0.1, "{ratio}");
        let grid = sliced(&[("support_interface_pattern", "grid")]);
        assert_eq!(grid.gaps(), plain.gaps());
        assert_ne!(
            of(&grid, SupportInterface, 13.0, 30.0),
            of(&plain, SupportInterface, 13.0, 30.0)
        );
        // What of it lies on them has a speed of its own as well, in fill
        // and walls: 33 mm/s.
        let over = sliced(&[("over_support_surfaces", "1"), ("over_support_speed", "33")]);
        assert_eq!(over.gaps(), plain.gaps());
        let text = String::from_utf8(over.gcode("").unwrap().text).unwrap();
        let (mut role, mut speed) = ("", "");
        let mut speeds = BTreeMap::<&str, BTreeSet<&str>>::new();
        for line in text.lines() {
            role = line.strip_prefix(";TYPE:").unwrap_or(role);
            if line.starts_with("G1 ") {
                speed = (line.split(' ').find_map(|word| word.strip_prefix('F'))).unwrap_or(speed);
                if line.contains(" X") && line.contains(" E") {
                    speeds.entry(role).or_default().insert(speed);
                }
            }
        }
        assert_eq!(
            speeds["Bottom surface over support"],
            BTreeSet::from(["1980"])
        );
        // Where nothing lies on supports they keep no fill apart, only walls
        // (the baseline `twopart_groups_oversupport`).
        let [mut own, other] = [Settings::default(), Settings::default()];
        own.insert("over_support_flow", Value::One("0.9".to_owned()));
        assert!(written_alike(&own, &other) && !landed_alike(&own, &other));
        assert!(!all_alike(&PERIMETER_KEYS, &own, &other));
        for key in (PART_SUPPORT_FOLLOWED.into_iter()).chain([
            "over_support_surfaces",
            "over_support_flow",
            "over_support_speed",
        ]) {
            assert!(settable(key).followed_on_part, "{key}");
        }
        // Of those the plate's and an object's, a part has the first four.
        for key in ["inset", "speed", "direction"] {
            let key = format!("support_ironing_{key}");
            assert!(settable(&key).followed_on_object, "{key}");
            assert!(!settable(&key).on_part, "{key}");
        }
    }

    /// What hangs over is judged by how thick the layer below is, not by the
    /// plate's layer height (SupportOverhangDetect.cpp, `lower_layer->height`):
    /// a slope the threshold angle lets stand has no supports in a range of
    /// thicker layers, and a flatter one is held up in one of thinner layers.
    #[test]
    fn supports_go_by_the_layers_as_thick_as_they_are() {
        // How many lines of support a slope of `run` mm out for each up has,
        // the threshold being 30 degrees and one: 1.66.
        let held = |run: f32, thick: &str, kind: &str| -> usize {
            let slope = |x: f32| {
                let out = 4.0 + 3.0 * run;
                let side = [[0.0, 0.0], [4.0, 0.0], [4.0, 2.0], [out, 5.0], [0.0, 5.0]];
                let at = |corner: usize, y: f32| [x + side[corner][0], y, side[corner][1]];
                let mut soup = Vec::new();
                for (a, b) in [(0, 1), (1, 2), (2, 3), (3, 4), (4, 0)] {
                    soup.push([at(a, 0.0), at(b, 0.0), at(b, 10.0)]);
                    soup.push([at(a, 0.0), at(b, 10.0), at(a, 10.0)]);
                }
                for (a, b) in [(0, 1), (1, 2), (2, 3)] {
                    soup.push([at(4, 0.0), at(b, 0.0), at(a, 0.0)]);
                    soup.push([at(4, 10.0), at(a, 10.0), at(b, 10.0)]);
                }
                Mesh::from_triangle_soup(soup)
            };
            let range = edge_3mf::LayerRange {
                min_z: 0.0,
                max_z: 10.0,
                settings: vec![("layer_height".into(), thick.into())],
            };
            let plate = format!(
                r#"{{"enable_support": "1", {kind}, "layer_height": "0.2",
                    "support_threshold_angle": "30", "support_remove_small_overhang": "0"}}"#
            );
            let sliced = two_of(&slope, &[], &[], Vec::new(), vec![range], &plate);
            supports_within(&sliced, 13.0, 30.0)
        };
        for kind in [
            r#""support_type": "normal(auto)""#,
            r#""support_type": "tree(auto)", "support_style": "tree_slim""#,
        ] {
            assert_eq!(held(1.43, "0.28", kind), 0, "{kind}");
            assert_eq!(held(1.43, "0.2", kind), 0, "{kind}");
            assert!(held(1.88, "0.2", kind) > 0, "{kind}");
            assert!(held(1.88, "0.12", kind) > 0, "{kind}");
        }
    }

    #[test]
    fn supports_are_each_objects_own() {
        let sliced = |object: &[(&str, &str)], process: &str| {
            two_of(&table, object, &[], Vec::new(), Vec::new(), process)
        };
        let off = r#"{"enable_support": "0", "support_type": "normal(auto)"}"#;
        let on = r#"{"enable_support": "1", "support_type": "normal(auto)"}"#;
        let both = sliced(&[], on);
        let (left, right) = (
            supports_within(&both, -5.0, 13.0),
            supports_within(&both, 13.0, 30.0),
        );
        assert!(left > 0 && right > 0);
        // On the second alone, and on the first alone.
        let second = sliced(&[("enable_support", "1")], off);
        assert_eq!(supports_within(&second, -5.0, 13.0), 0);
        assert_eq!(supports_within(&second, 13.0, 30.0), right);
        assert!(second.support_used);
        let first = sliced(&[("enable_support", "0")], on);
        assert_eq!(supports_within(&first, -5.0, 13.0), left);
        assert_eq!(supports_within(&first, 13.0, 30.0), 0);
        // The same layers for both: nothing says otherwise in the file.
        assert!(second.below.is_none());
        assert_eq!(second.gaps(), both.gaps());
        // And made its own way, at its own speed: a gap of three layers
        // below the top where the plate leaves one, and 13 mm/s.
        let own = sliced(
            &[
                ("support_top_z_distance", "0.6"),
                ("support_speed", "13"),
                ("small_support_perimeter_threshold", "0"),
            ],
            r#"{"enable_support": "1", "support_type": "normal(auto)",
                "support_top_z_distance": "0.2", "support_speed": "21",
                "small_support_perimeter_threshold": "0"}"#,
        );
        let highest = |low: f64, high: f64| {
            (own.supports.iter().enumerate())
                .filter(|(_, lines)| {
                    lines.iter().any(|line| {
                        let x = edge_geom::unscaled(line.points[0].x);
                        x >= low && x <= high
                    })
                })
                .map(|(layer, _)| layer)
                .max()
                .unwrap()
        };
        assert_eq!(highest(-5.0, 13.0), highest(13.0, 30.0) + 2);
        let text = String::from_utf8(own.gcode("").unwrap().text).unwrap();
        // Each line of support above the first layer, by where it goes.
        let (mut role, mut z, mut speed) = (String::new(), 0.0, 0.0);
        let mut speeds = [BTreeSet::new(), BTreeSet::new()];
        for line in text.lines() {
            if let Some(name) = line.strip_prefix(";TYPE:") {
                role = name.to_owned();
            }
            let word = |letter: char| {
                (line.split(' ').skip(1))
                    .find_map(|word| word.strip_prefix(letter))
                    .and_then(|value| value.parse::<f64>().ok())
            };
            if !line.starts_with("G1 ") {
                continue;
            }
            z = word('Z').unwrap_or(z);
            speed = word('F').unwrap_or(speed);
            if let (Some(x), Some(e)) = (word('X'), word('E'))
                && role == "Support"
                && z > 0.3
                && e > 0.0
            {
                speeds[usize::from(x > 13.0)].insert(speed.round() as i64);
            }
        }
        assert_eq!(speeds.each_ref().map(BTreeSet::len), [1, 1], "{speeds:?}");
        assert!(
            speeds[0].contains(&(21 * 60)) && speeds[1].contains(&(13 * 60)),
            "{speeds:?}"
        );
    }

    /// The least and greatest x of the outlines of layer `index` that lie
    /// within `low` and `high`, in mm.
    fn reach(sliced: &Sliced, index: usize, low: f64, high: f64) -> (f64, f64) {
        (sliced.layers[index].regions.iter())
            .flat_map(|region| &region.contour.points)
            .map(|point| edge_geom::unscaled(point.x))
            .filter(|x| *x > low && *x < high)
            .fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(x), b.max(x)))
    }

    #[test]
    fn an_objects_outline_is_made_up_for_its_own_way() {
        let own = two_cubes(
            &[
                ("xy_contour_compensation", "0.1"),
                ("elefant_foot_compensation", "0.3"),
                ("elefant_foot_compensation_layers", "1"),
            ],
            &[],
            Vec::new(),
            Vec::new(),
            r#"{"xy_contour_compensation": "0", "elefant_foot_compensation": "0"}"#,
        );
        let near = |(a, b): (f64, f64), (x, y): (f64, f64)| {
            assert!((a - x).abs() < 0.002 && (b - y).abs() < 0.002, "{a} {b}");
        };
        near(reach(&own, 20, -3.0, 12.5), (0.0, 10.0));
        near(reach(&own, 20, 12.5, 28.0), (14.9, 25.1));
        near(reach(&own, 0, -3.0, 12.5), (0.0, 10.0));
        near(reach(&own, 0, 12.5, 28.0), (15.2, 24.8));
    }

    /// The lists are the reference's `PrintObjectConfig` and
    /// `PrintRegionConfig` (PrintConfig.hpp): a bump of the reference that
    /// adds or takes away one fails here.
    #[test]
    fn overhangs_are_made_printable_where_asked_for() {
        // The layer under the tops, which are 10 mm wide over a leg of 4:
        // grown to the top's width less 0.2 mm at 55 degrees each side.
        let grown = 10.0 - 2.0 * 0.2 * 55f64.to_radians().tan();
        let width = |sliced: &Sliced, low: f64, high: f64| {
            let (from, to) = reach(sliced, 24, low, high);
            to - from
        };
        let on = [("make_overhang_printable", "1")];
        let object = two_of(&table, &on, &[], Vec::new(), Vec::new(), "{}");
        assert!((width(&object, -1.0, 11.0) - 4.0).abs() < 1e-3);
        assert!((width(&object, 14.0, 26.0) - grown).abs() < 1e-3);
        // Off for the part of an object that has it on.
        let off = [("make_overhang_printable", "0")];
        let part = two_of(&table, &on, &off, Vec::new(), Vec::new(), "{}");
        assert!((width(&part, 14.0, 26.0) - 4.0).abs() < 1e-3);
        // In a modifier over the right half alone: the left half's edge
        // stays the leg's, at 18 mm.
        let half = modifier([20.0, -1.0, -1.0], [30.0, 11.0, 11.0], &on);
        let half = two_of(&table, &[], &[], vec![half], Vec::new(), "{}");
        let (from, to) = reach(&half, 24, 14.0, 26.0);
        assert!((from - 18.0).abs() < 1e-3, "{from}");
        assert!((to - (20.0 + grown / 2.0)).abs() < 1e-3, "{to}");
    }

    /// A slab over a block, with a fin 0.12 mm thick under its edge that no
    /// wall is laid in: the slab's walls hang over air there as they do
    /// without the fin (LayerRegion.cpp `make_perimeters`,
    /// `printable_slices`).
    #[test]
    fn a_fin_too_thin_to_be_printed_holds_no_wall_up() {
        let over_air = |fin: Option<f32>| -> f64 {
            let table = |x: f32| {
                let mut soup = primitives::cuboid([x, 0.0, 0.0], [x + 10.0, 10.0, 1.0]);
                soup.extend(primitives::cuboid([x, 0.0, 1.0], [x + 12.0, 10.0, 2.0]));
                if let Some(thick) = fin {
                    let from = x + 11.7;
                    soup.extend(primitives::cuboid(
                        [from, 0.0, 0.0],
                        [from + thick, 10.0, 1.0],
                    ));
                }
                Mesh::from_triangle_soup(soup)
            };
            let process = r#"{"wall_loops": "2", "wall_generator": "classic",
                "layer_height": "0.2", "initial_layer_print_height": "0.2"}"#;
            let sliced = two_of(&table, &[], &[], Vec::new(), Vec::new(), process);
            let text = String::from_utf8(sliced.gcode("").unwrap().text).unwrap();
            let (mut on, mut at, mut length) = (false, (0.0, 0.0), 0.0);
            for line in text.lines() {
                if let Some(name) = line.strip_prefix(";TYPE:") {
                    on = name == "Overhang wall";
                } else if line.starts_with("G1 ") {
                    let word = |letter: char| {
                        (line.split(' '))
                            .find_map(|word| word.strip_prefix(letter)?.parse::<f64>().ok())
                    };
                    let to = (word('X').unwrap_or(at.0), word('Y').unwrap_or(at.1));
                    if on && word('E').is_some_and(|fed| fed > 0.0) {
                        length += (to.0 - at.0).hypot(to.1 - at.1);
                    }
                    at = to;
                }
            }
            length
        };
        let without = over_air(None);
        assert!(without > 40.0, "{without}");
        let thin = over_air(Some(0.12));
        assert!((thin - without).abs() < 0.05, "{thin} for {without}");
        // One that is printed does.
        let printed = over_air(Some(0.2));
        assert!(printed < without - 20.0, "{printed} for {without}");
    }

    /// The x of every extruding move of the G-code that says a height.
    fn heights_said(sliced: &Sliced) -> Vec<f64> {
        let text = String::from_utf8(sliced.gcode("").unwrap().text).unwrap();
        (text.lines().filter(|line| line.starts_with("G1 X")))
            .filter_map(|line| {
                let word = |letter: char| {
                    (line.split(' '))
                        .find_map(|word| word.strip_prefix(letter)?.parse::<f64>().ok())
                };
                (word('E')? > 0.0 && word('Z').is_some()).then(|| word('X'))?
            })
            .collect()
    }

    /// A modifier with sparse fill of its own, on the U1 and the Centauri
    /// Carbon: the reference lays a top surface of 40 by 30 mm over it in 126
    /// lines from wall to wall, as it lays one without. In two pieces that
    /// met at the modifier's edge it was 206 and 236.
    #[test]
    fn a_modifier_of_the_sparse_fill_leaves_the_solid_fill_whole() {
        let block = |x: f32| {
            Mesh::from_triangle_soup(primitives::cuboid([x, 0.0, 0.0], [x + 10.0, 10.0, 4.0]))
        };
        // Lines laid as `kind`, over all layers.
        let lines = |settings: &[(&str, &str)], kinds: &[&str]| {
            let half = (!settings.is_empty())
                .then(|| modifier([18.0, 3.0, -1.0], [22.0, 7.0, 11.0], settings));
            let sliced = two_of(
                &block,
                &[],
                &[],
                half.into_iter().collect(),
                Vec::new(),
                "{}",
            );
            let text = String::from_utf8(sliced.gcode("").unwrap().text).unwrap();
            let mut kind = "";
            (text.lines())
                .filter(|line| {
                    if let Some(of) = line.strip_prefix(";TYPE:") {
                        kind = kinds.iter().find(|kind| **kind == of).map_or("", |own| own);
                    }
                    !kind.is_empty() && line.starts_with("G1 X") && line.contains(" E")
                })
                .count()
        };
        let solid = ["Top surface", "Bottom surface"];
        let plain = lines(&[], &solid);
        assert!(plain > 50, "{plain}");
        for own in [
            ("sparse_infill_density", "60%"),
            ("sparse_infill_pattern", "gyroid"),
            ("sparse_infill_speed", "33"),
            ("top_surface_speed", "33"),
        ] {
            let kinds: &[&str] = match own.0 {
                "top_surface_speed" => &solid[1..],
                _ => &solid,
            };
            assert_eq!(lines(&[own], kinds), lines(&[], kinds), "{own:?}");
        }
        assert!(
            lines(&[("sparse_infill_density", "60%")], &["Sparse infill"])
                > lines(&[], &["Sparse infill"])
        );
        // What the surface goes by itself keeps it apart.
        let top = |settings: &[(&str, &str)]| lines(settings, &solid[..1]);
        assert!(top(&[("top_surface_speed", "33")]) > top(&[]));
        assert!(top(&[("top_layer_direction", "0")]) != top(&[]));
    }

    /// Sparse fill laid for two layers at once is one across a modifier that
    /// sets nothing of it: on the X1C, 16.162 mm of filament a layer on a
    /// block of 30 by 25 mm in the reference, with or without the modifier.
    /// In two pieces, each joined along its own edge, it was 18.328.
    #[test]
    fn sparse_fill_laid_for_several_layers_goes_on_across_a_modifier() {
        let block = |x: f32| {
            Mesh::from_triangle_soup(primitives::cuboid([x, 0.0, 0.0], [x + 10.0, 10.0, 6.0]))
        };
        let sparse = |settings: &[(&str, &str)]| -> f64 {
            let half = (!settings.is_empty())
                .then(|| modifier([18.0, 3.0, -1.0], [22.0, 11.0, 11.0], settings));
            let sliced = two_of(
                &block,
                &[],
                &[],
                half.into_iter().collect(),
                Vec::new(),
                r#"{"infill_combination": "1", "sparse_infill_density": "30%"}"#,
            );
            let text = String::from_utf8(sliced.gcode("").unwrap().text).unwrap();
            let mut on = false;
            (text.lines())
                .filter_map(|line| {
                    if let Some(of) = line.strip_prefix(";TYPE:") {
                        on = of == "Sparse infill";
                    }
                    let fed = (line.split(' ')).find_map(|word| word.strip_prefix('E'))?;
                    (on && line.starts_with("G1 X")).then(|| fed.parse::<f64>().ok())?
                })
                .sum()
        };
        let plain = sparse(&[]);
        assert!(plain > 1.0, "{plain}");
        let over = sparse(&[("solid_infill_direction", "10")]);
        assert!((over - plain).abs() < 0.01 * plain, "{over} for {plain}");
    }

    /// PrintObject.cpp `discover_vertical_shells`: the one set of walls that
    /// is laid round all regions is as deep as the deepest of the object's
    /// regions has them, on the layer or not. A modifier at the foot of a part
    /// with a narrow ledge then leaves what is above it as it was. On the
    /// Centauri Carbon such a part has 51.5 mm of bridge over sparse fill
    /// above the modifier in both programs, 52.4 without one, and it had
    /// 50.4 here.
    #[test]
    fn a_modifier_at_the_foot_leaves_the_shell_above_it() {
        // Beside a small cube, a plate with another over it but for a ledge
        // of 0.8 mm on one side.
        let part = |x: f32| {
            if x < 5.0 {
                let cube = primitives::cuboid([0.0; 3], [5.0; 3]);
                return Mesh::from_triangle_soup(cube);
            }
            let mut both = primitives::cuboid([20.0, 0.0, 0.0], [48.0, 19.0, 5.8]);
            both.extend(primitives::cuboid([20.0, 0.8, 0.0], [42.0, 19.0, 7.8]));
            Mesh::from_triangle_soup(both)
        };
        let process = r#"{"only_one_wall_top": "1", "infill_wall_overlap": "15%",
            "outer_wall_line_width": "0.42", "inner_wall_line_width": "0.45",
            "sparse_infill_line_width": "0.45", "sparse_infill_pattern": "grid",
            "top_shell_layers": "5", "top_shell_thickness": "1",
            "ensure_vertical_shell_thickness": "ensure_all", "line_width": "0.42",
            "internal_solid_infill_line_width": "0.42", "top_surface_line_width": "0.42",
            "sparse_infill_density": "15%", "bottom_shell_layers": "3", "wall_loops": "2",
            "wall_generator": "classic", "nozzle_diameter": ["0.4"], "layer_height": "0.2",
            "initial_layer_print_height": "0.2"}"#;
        let bridged = |foot: Option<OwnVolume>| -> f64 {
            let extra = foot.into_iter().collect();
            let sliced = two_of(&part, &[], &[], extra, Vec::new(), process);
            let text = String::from_utf8(sliced.gcode("").unwrap().text).unwrap();
            let mut on = false;
            (text.lines())
                .filter_map(|line| {
                    if let Some(of) = line.strip_prefix(";TYPE:") {
                        on = of == "Internal Bridge";
                    }
                    let fed = (line.split(' ')).find_map(|word| word.strip_prefix('E'))?;
                    (on && line.starts_with("G1 X")).then(|| fed.parse::<f64>().ok())?
                })
                .sum()
        };
        let plain = bridged(None);
        assert!(plain > 1.0, "{plain}");
        let foot = modifier([28.0, 8.0, -1.0], [36.0, 21.0, 1.0], &[("wall_loops", "4")]);
        let with = bridged(Some(foot));
        assert!((with - plain).abs() < 0.025 * plain, "{with} for {plain}");
    }

    /// Layer.cpp `generate_sparse_infill_polylines_for_anchoring`: the lines a
    /// bridge over sparse fill is run out to are laid as they are printed, as
    /// one over regions whose sparse fill is alike. On a U1 part of 34 by 24 mm
    /// with a wedge that sets `bridge_flow` in it, 78.78 mm of filament of such
    /// bridges in both programs; with each region's lines by themselves it was
    /// 78.40 here.
    #[test]
    fn bridges_over_fill_are_run_out_to_lines_laid_across_a_modifier() {
        let block = |x: f32| {
            let high = if x < 5.0 {
                [5.0, 5.0, 1.0]
            } else {
                [50.0, 24.0, 4.0]
            };
            let low = [if x < 5.0 { 0.0 } else { 16.0 }, 0.0, 0.0];
            Mesh::from_triangle_soup(primitives::cuboid(low, high))
        };
        // Its right side leans in from 0.9 mm up.
        let mut wedge = modifier([0.0; 3], [1.0; 3], &[("bridge_flow", "1.1")]);
        let steps = (0..14).map(|step| {
            let (low, right) = (0.2 * step as f32, (38.8 - 0.8 * step as f32).min(38.0));
            let from = if step == 0 { -1.0 } else { low };
            primitives::cuboid([29.8, 19.0, from], [right, 38.0, low + 0.2])
        });
        wedge.mesh = Mesh::from_triangle_soup(steps.flatten().collect::<Vec<_>>());
        let process = r#"{"internal_bridge_angle": "30", "sparse_infill_pattern": "grid",
            "only_one_wall_top": "1", "infill_wall_overlap": "15%",
            "outer_wall_line_width": "0.42", "inner_wall_line_width": "0.45",
            "sparse_infill_line_width": "0.45", "line_width": "0.42",
            "internal_solid_infill_line_width": "0.42", "top_surface_line_width": "0.42",
            "sparse_infill_density": "15%", "bottom_shell_layers": "3",
            "top_shell_layers": "5", "ensure_vertical_shell_thickness": "ensure_all"}"#;
        let sliced = two_of(&block, &[], &[], vec![wedge], Vec::new(), process);
        let text = String::from_utf8(sliced.gcode("").unwrap().text).unwrap();
        let mut on = false;
        let bridged: f64 = (text.lines())
            .filter_map(|line| {
                if let Some(of) = line.strip_prefix(";TYPE:") {
                    on = of == "Internal Bridge";
                }
                let fed = (line.split(' ')).find_map(|word| word.strip_prefix('E'))?;
                (on && line.starts_with("G1 X")).then(|| fed.parse::<f64>().ok())?
            })
            .sum();
        // 93.70 with the lines of each region by themselves.
        assert!((bridged - 93.90).abs() < 0.05, "{bridged}");
    }

    /// Layer.cpp `make_perimeters`: the walls laid round a part and its
    /// modifier are those of the region with the densest sparse fill, and so
    /// are the speeds and seams they are written with. A U1 block with such a
    /// modifier has its outer walls at 100 mm/s in the reference, where they
    /// were at 162 here.
    #[test]
    fn shared_walls_are_written_as_the_densest_regions() {
        let block = |x: f32| {
            Mesh::from_triangle_soup(primitives::cuboid([x, 0.0, 0.0], [x + 10.0, 10.0, 3.0]))
        };
        let process = r#"{"outer_wall_speed": "200", "small_perimeter_speed": "50",
            "small_perimeter_threshold": "0", "sparse_infill_density": "15%",
            "slow_down_for_layer_cooling": ["0"], "filament_max_volumetric_speed": ["0"]}"#;
        // How many layers' outer walls were laid at the speed of small ones.
        let slowed = |density: &str| -> usize {
            let half = modifier(
                [18.0, -1.0, 1.0],
                [27.0, 11.0, 2.0],
                &[
                    ("small_perimeter_threshold", "10"),
                    ("sparse_infill_density", density),
                ],
            );
            let sliced = two_of(&block, &[], &[], vec![half], Vec::new(), process);
            let text = String::from_utf8(sliced.gcode("").unwrap().text).unwrap();
            let (mut on, mut layers) = (false, std::collections::BTreeSet::new());
            let mut layer = 0;
            for line in text.lines() {
                if line.starts_with(";LAYER_CHANGE") {
                    layer += 1;
                }
                if let Some(of) = line.strip_prefix(";TYPE:") {
                    on = of == "Outer wall";
                }
                if on && line.starts_with("G1") && line.split(' ').any(|word| word == "F3000") {
                    layers.insert(layer);
                }
            }
            layers.len()
        };
        // The modifier's five layers, where its fill is the denser.
        assert_eq!(slowed("60%"), 5);
        assert_eq!(slowed("5%"), 0);
    }

    /// Layer.cpp `make_perimeters`: regions that share their walls are grown
    /// by the safety offset to become one. A bar that sticks out of a block
    /// at a slant meets it where no whole nanometre lies on its edge, and
    /// what of the block it leaves is a hair off it: the walls went into
    /// that crack and out again, right through the block. In a U1 plate of
    /// such parts, 2143.6 mm of filament for the reference's 2130.8.
    #[test]
    fn walls_two_parts_share_do_not_go_in_between_them() {
        let block = |x: f32| {
            Mesh::from_triangle_soup(primitives::cuboid([x, 0.0, 0.0], [x + 10.0, 10.0, 1.0]))
        };
        let process = r#"{"wall_loops": "2", "sparse_infill_density": "15%",
            "only_one_wall_top": "0", "detect_thin_wall": "0"}"#;
        let length = |turn: f32, density: &str| -> f64 {
            let (sin, cos) = turn.to_radians().sin_cos();
            let turned =
                |[x, y, z]: [f32; 3]| [17.0 + x * cos - y * sin, 5.0 + x * sin + y * cos, z];
            let flat = primitives::cuboid([-6.0, -1.5, 0.0], [5.0, 1.5, 1.0]);
            let bar = Mesh::from_triangle_soup(
                flat.into_iter()
                    .map(|own| own.map(turned))
                    .collect::<Vec<_>>(),
            );
            let mut loaded = loaded_two(&block, &[], &[], Vec::new(), Vec::new());
            loaded.bodies.push(edge_3mf::Body {
                solid: bar.clone(),
                part: Some((0, 1)),
                ..loaded.bodies[1].clone()
            });
            loaded.own[0].volumes.push(OwnVolume {
                placed: None,
                kind: PartKind::Normal,
                name: "bar".into(),
                filament: Some(1),
                settings: vec![("sparse_infill_density".into(), density.into())],
                mesh: Mesh::default(),
                cut: None,
            });
            let sliced = laid(loaded, process);
            (sliced.walls_by.iter().flatten())
                .flat_map(|walls| &walls.loops)
                .map(|wall| {
                    let points = &wall.polygon.points;
                    (points.iter().zip(points.iter().cycle().skip(1)))
                        .map(|(a, b)| ((a.x - b.x) as f64).hypot((a.y - b.y) as f64) * 1e-6)
                        .sum::<f64>()
                })
                .sum()
        };
        for turn in [7.0, 19.0, 23.0, 31.0, 37.0, 41.0] {
            // As one region the two are joined as they are cut.
            let (one, two) = (length(turn, "15%"), length(turn, "5%"));
            assert!((one - two).abs() < 0.05, "at {turn}: {one} and {two}");
        }
    }

    /// Where a modifier lies half over another, its two regions share their
    /// walls, and those are laid by the settings of the one over the other
    /// modifier, which is made first: on every second layer one more here.
    /// On a U1 block of 30 by 24 mm so made, 7.607 mm of filament a layer in
    /// the reference; by the other's it was 6.340.
    #[test]
    fn walls_two_modifiers_share_go_by_the_region_made_first() {
        let block = |x: f32| {
            Mesh::from_triangle_soup(primitives::cuboid([x, 0.0, 0.0], [x + 10.0, 10.0, 3.0]))
        };
        let sliced = two_of(
            &block,
            &[],
            &[],
            vec![
                modifier(
                    [16.0, 2.0, -1.0],
                    [23.0, 8.0, 11.0],
                    &[("alternate_extra_wall", "1")],
                ),
                modifier(
                    [12.0, 2.0, -1.0],
                    [19.0, 8.0, 11.0],
                    &[("inner_wall_line_width", "0.55")],
                ),
            ],
            Vec::new(),
            "{}",
        );
        let text = String::from_utf8(sliced.gcode("").unwrap().text).unwrap();
        let mut wide: Vec<usize> = Vec::new();
        for layer in text.split(";LAYER_CHANGE").skip(1) {
            let mut on = false;
            wide.push(
                (layer.lines())
                    .filter(|line| {
                        if let Some(of) = line.strip_prefix(";WIDTH:") {
                            on = of.starts_with("0.55");
                        }
                        on && line.starts_with("G1 X") && line.contains(" E")
                    })
                    .count(),
            );
        }
        assert!(wide[3] > wide[2] && wide[5] > wide[4], "{wide:?}");
    }

    #[test]
    fn an_object_or_a_part_is_contoured_for_itself() {
        // Blocks whose tops rise 4 degrees.
        let wedge = |x: f32| {
            let rise = 10.0 * 4f32.to_radians().tan();
            let soup = primitives::cuboid([x, 0.0, 0.0], [x + 10.0, 10.0, 9.0]);
            Mesh::from_triangle_soup(soup.into_iter().map(|triangle| {
                triangle.map(|[at, y, z]| [at, y, if z == 9.0 && at > x { z + rise } else { z }])
            }))
        };
        let sliced = |object: &[(&str, &str)], part: &[(&str, &str)], extra, process: &str| {
            two_of(&wedge, object, part, extra, Vec::new(), process)
        };
        let on = r#"{"zaa_enabled": "1"}"#;
        assert!(heights_said(&sliced(&[], &[], Vec::new(), "{}")).is_empty());
        let both = heights_said(&sliced(&[], &[], Vec::new(), on));
        assert!(both.iter().any(|x| *x < 12.0) && both.iter().any(|x| *x > 12.0));
        // On the second alone, cut `zaa_min_z` above each layer's bottom,
        // and the first through its layers' middles as without.
        let own = sliced(&[("zaa_enabled", "1")], &[], Vec::new(), "{}");
        let said = heights_said(&own);
        assert!(said.len() > 50 && said.iter().all(|x| *x > 12.0));
        // Off for the part of an object that has it on, and with it off
        // on the object: the plate's.
        let off = [("zaa_enabled", "0")];
        let part = sliced(&[("zaa_enabled", "1")], &off, Vec::new(), "{}");
        assert!(heights_said(&part).is_empty());
        let object = heights_said(&sliced(&off, &[], Vec::new(), on));
        assert!(object.len() > 50 && object.iter().all(|x| *x < 12.0));
        // A modifier over the right half of the second alone: its top
        // surface there, which is filled apart from the rest.
        let half = modifier(
            [20.0, -1.0, -1.0],
            [30.0, 11.0, 11.0],
            &[("zaa_enabled", "1")],
        );
        let half = heights_said(&sliced(&[], &[], vec![half], "{}"));
        assert!(half.len() > 20 && half.iter().all(|x| *x > 19.0));
    }

    #[test]
    fn where_an_object_is_cut_for_contouring_goes_by_all_its_regions() {
        let pairs = |list: &[(&str, &str)]| -> Vec<(String, String)> {
            (list.iter())
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect()
        };
        let object = |own: &[(&str, &str)], volumes, profile| OwnObject {
            object: 0,
            name: "wedge".into(),
            filament: None,
            settings: pairs(own),
            volumes,
            ranges: Vec::new(),
            support_paint: Vec::new(),
            support_paint_cut: Vec::new(),
            support_marks: Vec::new(),
            layer_height_profile: profile,
            solid: Mesh::default(),
        };
        let found = |plate: &str, object: OwnObject| {
            let mut overrides = BTreeMap::new();
            contouring(
                &Settings::from_json(plate).unwrap(),
                &[],
                (0, Some(&object)),
                &[],
                &crate::sublayers::Thinned::default(),
                &mut overrides,
            );
            (overrides.into_iter())
                .map(|(key, value)| format!("{key}={value}"))
                .collect::<Vec<_>>()
        };
        let off = r#"{"zaa_enabled": "0", "zaa_min_z": "0.05"}"#;
        let on = r#"{"zaa_enabled": "1", "zaa_min_z": "0.05"}"#;
        assert!(found(off, object(&[], Vec::new(), None)).is_empty());
        assert!(found(on, object(&[], Vec::new(), None)).is_empty());
        // A lowest plane of none that is contoured is not asked after.
        assert!(found(off, object(&[("zaa_min_z", "0.02")], Vec::new(), None)).is_empty());
        let low = [("zaa_enabled", "1"), ("zaa_min_z", "0.02")];
        let lower = || modifier([0.0; 3], [1.0; 3], &low);
        assert_eq!(
            found(off, object(&[], vec![lower()], None)),
            ["zaa_enabled=1", "zaa_min_z=0.02"]
        );
        assert_eq!(
            found(on, object(&[], vec![lower()], None)),
            ["zaa_min_z=0.02"]
        );
        // With a variable layer height profile nothing is contoured.
        assert_eq!(
            found(on, object(&[], vec![lower()], Some(vec![0.0, 0.2]))),
            ["zaa_enabled=0"]
        );
    }

    #[test]
    fn an_object_has_its_seams_sloped_for_itself() {
        let sloped = [("seam_slope_type", "all")];
        let sliced = two_cubes(&sloped, &[], Vec::new(), Vec::new(), "{}");
        let said = heights_said(&sliced);
        assert!(said.len() > 50 && said.iter().all(|x| *x > 12.0));
        let part = two_cubes(&[], &sloped, Vec::new(), Vec::new(), "{}");
        assert_eq!(heights_said(&part), said);
        assert!(sliced.gaps().iter().all(|gap| !gap.starts_with("seam_")));
    }

    /// Where the printing moves of each layer go that lie from `low` to
    /// `high` in x.
    fn moves_within(sliced: &Sliced, low: f64, high: f64) -> Vec<String> {
        let text = sliced.gcode("2001-01-01 at 00:00:00").unwrap().text;
        (String::from_utf8(text).unwrap().lines())
            .filter(|line| line.starts_with("G1 X") && line.contains(" E"))
            .filter(|line| {
                let x = line.split(['X', ' ']).nth(2).unwrap();
                (low..high).contains(&x.parse::<f64>().unwrap())
            })
            .map(|line| line.split(" E").next().unwrap().to_owned())
            .collect()
    }

    /// SeamPlacer.cpp `place_seam` reads `staggered_inner_seams` from the
    /// config of the object a wall is of.
    #[test]
    fn an_object_has_its_inner_seams_staggered_for_itself() {
        let set = |on| [("staggered_inner_seams", on)];
        let sliced = |object: &[_], process: &str| {
            let sliced = two_cubes(object, &[], Vec::new(), Vec::new(), process);
            let gaps = sliced.gaps();
            assert!(!gaps.iter().any(|gap| gap.contains("staggered")));
            [(-1.0, 12.0), (13.0, 26.0)].map(|(low, high)| moves_within(&sliced, low, high))
        };
        let walls = r#"{"wall_loops": "4", "staggered_inner_seams": "0"}"#;
        let staggered = &walls.replace(r#""0""#, r#""1""#);
        let (none, both) = (sliced(&[], walls), sliced(&[], staggered));
        assert!(none[0] != both[0] && none[1] != both[1]);
        let [first, second] = sliced(&set("1"), walls);
        assert!(first == none[0] && second == both[1]);
        let [first, second] = sliced(&set("0"), staggered);
        assert!(first == both[0] && second == none[1]);
    }

    /// Walls raised in turn (LayerRegion.cpp), how fast the lines of a wave
    /// bridge go (Fill.cpp) and how finely a contoured line is cut
    /// (ContourZ.cpp) are read of a region: a part's, a modifier's and a
    /// height range's count as its object's do, and for it alone.
    #[test]
    fn what_a_region_is_laid_by_counts_on_a_part_and_a_range_too() {
        let deck = |x: f32| {
            let mut deck = bridge(x);
            for corner in deck.vertices.iter_mut().filter(|at| at[2] == 7.0) {
                corner[2] += (corner[0] - x) * 0.07;
            }
            deck
        };
        // In one region or in two, a line may end a micrometre further on and
        // come in another order.
        let near = |a: &[String], b: &[String]| {
            let of = |line: &String| -> Vec<f64> {
                (line.split(['X', 'Y', 'Z', ' ']))
                    .filter_map(|word| word.parse().ok())
                    .collect()
            };
            let (a, b): (Vec<_>, Vec<_>) = (a.iter().map(of).collect(), b.iter().map(of).collect());
            a.len() == b.len()
                && a.iter().all(|a| {
                    b.iter()
                        .any(|b| (a.iter().zip(b)).all(|(a, b)| (a - b).abs() < 0.0015))
                })
        };
        let zaa = r#"{"zaa_enabled": "1"}"#;
        for (own, process) in [
            (("offset_layers", "1"), r#"{"wall_loops": "4"}"#),
            (
                ("wave_bridge_speed", "5.5"),
                r#"{"bridge_pattern": "wave"}"#,
            ),
            (("zaa_max_segment_rate", "5"), zaa),
        ] {
            let set = [own];
            let sliced = |object: &[_], part: &[_], extra, ranges| {
                let sliced = two_of(&deck, object, part, extra, ranges, process);
                assert!(!sliced.gaps().iter().any(|gap| gap.contains(own.0)));
                let text = sliced.gcode("2001-01-01 at 00:00:00").unwrap().text;
                let text = String::from_utf8(text).unwrap();
                // What the places of the lines don't tell: how fast they
                // are laid, 5.5 mm/s, and how often the nozzle is lifted.
                let told = match own.0 {
                    "wave_bridge_speed" => text.contains(" F330").to_string(),
                    "offset_layers" => text.matches("\nG1 Z").count().to_string(),
                    _ => String::new(),
                };
                let first = moves_within(&sliced, -1.0, 12.0);
                let mut second = moves_within(&sliced, 13.0, 26.0);
                second.push(told);
                (first, second)
            };
            let none = sliced(&[], &[], vec![], vec![]);
            let object = sliced(&set, &[], vec![], vec![]);
            assert!(near(&none.0, &object.0), "{own:?}");
            assert!(none.1 != object.1, "{own:?}");
            assert!(sliced(&[], &set, vec![], vec![]) == object, "{own:?}");
            let all = modifier([14.0, -1.0, -1.0], [27.0, 11.0, 11.0], &set);
            let by_modifier = sliced(&[], &[], vec![all], vec![]);
            assert!(near(&by_modifier.0, &object.0), "{own:?}");
            assert!(by_modifier.1 != none.1, "{own:?}");
            let [plain, all, its] = [&none, &by_modifier, &object].map(|laid| laid.1.last());
            assert!(all != plain || its == plain, "{own:?}");
            let up = edge_3mf::LayerRange {
                min_z: 0.0,
                max_z: 20.0,
                settings: vec![(own.0.to_owned(), own.1.to_owned())],
            };
            let up = sliced(&[], &[], vec![], vec![up]);
            assert!(near(&up.0, &none.0), "{own:?}");
            assert!(up.1 != none.1, "{own:?}");
        }
    }

    /// The first layer's outer walls go first from a brim outside
    /// (PerimeterGenerator.cpp, by the object's `brim_type`): also of an
    /// object that has some setting of its own, which went the other way.
    #[test]
    fn an_objects_outer_wall_comes_first_from_a_brim_whatever_it_has_of_its_own() {
        let brim = r#"{"brim_type": "outer_only", "brim_width": "3", "wall_loops": "3"}"#;
        let order = |own: &[(&str, &str)], process: &str| -> Vec<String> {
            let sliced = two_cubes(own, &[], Vec::new(), Vec::new(), process);
            let text = sliced.gcode("2001-01-01 at 00:00:00").unwrap().text;
            let text = String::from_utf8(text).unwrap();
            let first = text.split(";LAYER_CHANGE").nth(1).unwrap();
            (first.lines().filter(|line| line.ends_with(" wall")))
                .map(str::to_owned)
                .collect()
        };
        let own = [("fuzzy_skin_octaves", "7")];
        let whole = order(&[], brim);
        assert!(
            whole[0].ends_with("Outer wall") && whole.len() > 3,
            "{whole:?}"
        );
        assert_eq!(order(&own, brim), whole);
        let bare = r#"{"brim_type": "no_brim", "wall_loops": "3"}"#;
        assert!(order(&own, bare)[0].ends_with("Inner wall"));
    }

    #[test]
    fn walls_of_two_objects_are_laid_together_only_where_written_alike() {
        // No setting that tells walls apart within an object, so a part's
        // would be laid with its neighbour's; an object's never are.
        let hard = [("outer_wall_acceleration", "1234")];
        let sliced = two_cubes(&hard, &[], Vec::new(), Vec::new(), "{}");
        assert_eq!(sliced.keys.len(), 2);
        assert_eq!(loops_within(&sliced, 20, -1.0, 26.0), 4);
        for slot in 0..2 {
            assert_eq!(sliced.walls_by[slot][20].loops.len(), 2);
        }
    }

    /// Layer.cpp `make_perimeters`: a part and its modifier have their walls
    /// laid as one. So they do where the part's are also like another
    /// object's and the modifier's, written differently, are not: the part
    /// went with the other object, and a wall ran along the modifier's edge
    /// right through it.
    #[test]
    fn a_modifier_stays_with_its_part_whatever_another_object_is_like() {
        let half = modifier(
            [14.0, -1.0, -1.0],
            [35.0, 5.0, 11.0],
            &[("sparse_infill_density", "60%"), ("seam_gap", "3%")],
        );
        let sliced = two_cubes(&[("ironing_type", "top")], &[], vec![half], vec![], "{}");
        assert_eq!(sliced.keys.len(), 3);
        // Two walls round each cube, and none along the modifier's edge.
        assert_eq!(loops_within(&sliced, 20, -1.0, 40.0), 4);
    }

    #[test]
    fn an_object_has_an_extra_wall_on_every_second_layer_for_itself() {
        // The reference leaves the setting out of what it compares two
        // regions' walls by, which only regions of one object are.
        let extra = [("alternate_extra_wall", "1")];
        let sliced = two_cubes(&extra, &[], Vec::new(), Vec::new(), "{}");
        let loops = |slot: usize, index: usize| sliced.walls_by[slot][index].loops.len();
        assert_eq!([loops(0, 20), loops(1, 20)], [2, 2]);
        assert_eq!([loops(0, 21), loops(1, 21)], [2, 3]);
    }

    #[test]
    fn a_height_range_has_walls_of_its_own() {
        // Its region and the rest of the object's are never on one layer, so
        // that neither lays the other's walls.
        let range = edge_3mf::LayerRange {
            min_z: 2.0,
            max_z: 7.0,
            settings: vec![("alternate_extra_wall".into(), "1".into())],
        };
        let sliced = two_cubes(&[], &[], Vec::new(), vec![range], "{}");
        let loops = |index: usize| -> Vec<usize> {
            (sliced.walls_by.iter())
                .map(|layers| layers[index].loops.len())
                .collect()
        };
        // Both cubes under it, and one beside it.
        assert_eq!(loops(5), [4, 0]);
        assert_eq!([loops(20), loops(21)], [[2, 2], [2, 3]]);
        assert_eq!(loops(45), [4, 0]);
    }

    /// A modifier through a height range that is like the object in all but
    /// its fill: beside each other there, the two have their walls laid as
    /// one, as without the range. A block so made on a U1 has 195 mm of
    /// outer wall in the C++ and had 218 here, the modifier's piece walled
    /// off within the range.
    #[test]
    fn a_modifier_shares_its_walls_in_a_height_range_too() {
        let range = edge_3mf::LayerRange {
            min_z: 2.0,
            max_z: 7.0,
            settings: vec![("sparse_infill_density".into(), "45%".into())],
        };
        let shell = modifier(
            [20.0, -1.0, -1.0],
            [31.0, 11.0, 11.0],
            &[("top_shell_layers", "7")],
        );
        let sliced = two_cubes(&[], &[], vec![shell], vec![range], "{}");
        let loops = |index: usize| -> Vec<usize> {
            (sliced.walls_by.iter())
                .map(|layers| layers[index].loops.len())
                .filter(|count| *count > 0)
                .collect()
        };
        // Under it, in it and over it: the first cube's two walls and the
        // second's two, in one or two lots.
        for index in [5, 20, 45] {
            assert_eq!(loops(index).iter().sum::<usize>(), 4, "{index}");
        }
    }

    #[test]
    fn walls_of_two_objects_are_of_the_kind_each_asks_for() {
        // A fin twice: how many walls go round it and how many lines down
        // it, half way up, for each region that lays its own. It stands on a
        // foot that prints in any case.
        let laid = |thick: f32, second: &[(&str, &str)]| -> Vec<(usize, usize)> {
            let fin = |x: f32| {
                let mut soup = primitives::cuboid([x, 0.0, 0.0], [x + thick, 20.0, 4.0]);
                soup.extend(primitives::cuboid([x, 0.0, 0.0], [x + 2.0, 20.0, 0.5]));
                Mesh::from_triangle_soup(soup)
            };
            let plate = r#"{"wall_generator": "arachne", "detect_thin_wall": "0"}"#;
            let sliced = two_of(&fin, second, &[], Vec::new(), Vec::new(), plate);
            (sliced.walls_by.iter())
                .map(|layers| (layers[10].loops.len(), layers[10].gap_fill.len()))
                .collect()
        };
        // Too thin for a wall down each side: walls of changing width lay a
        // line down it, and classic ones nothing.
        let thin = |second: &[(&str, &str)]| laid(0.3, second);
        assert_eq!(thin(&[]), [(0, 2)]);
        assert_eq!(thin(&[("wall_generator", "classic")]), [(0, 1), (0, 0)]);
        // Fine detail brings the thin line to classic walls, and to one
        // object alone; how thin it may be is nothing while it is off, and
        // the first region then lays both objects' lines.
        let fine = [("wall_generator", "classic"), ("fine_detail", "balanced")];
        assert_eq!(thin(&fine), [(0, 1), (0, 1)]);
        assert_eq!(thin(&[("fine_detail", "balanced")]), [(0, 1), (0, 1)]);
        assert_eq!(
            thin(&[("thin_feature_line_width", "30%")]),
            [(0, 2), (0, 0)]
        );
        // One line, and one made two early.
        assert_eq!(
            laid(0.5, &[("min_odd_wall_line_width", "20%")]),
            [(0, 1), (1, 0)]
        );
    }

    #[test]
    fn an_object_is_filled_as_it_is_alone_whatever_another_sets() {
        // Two stepped blocks, 20 mm deep and half as high in front. Three
        // walls for the second alone or for both: its fill is the same, and
        // so is the first one's whether the second has two walls or three.
        // With one wall on the step, how deep the walls are there is not
        // told by their number.
        let steps = |x: f32| {
            let mut soup = primitives::cuboid([x, 0.0, 0.0], [x + 10.0, 20.0, 5.0]);
            soup.extend(primitives::cuboid([x, 10.0, 4.0], [x + 10.0, 20.0, 10.0]));
            Mesh::from_triangle_soup(soup)
        };
        let solid = |sliced: &Sliced, low: f64, high: f64| -> f64 {
            (sliced.surfaces_by.iter())
                .flat_map(|layers| layers.iter().flatten())
                .filter(|surface| {
                    surface.kind == edge_infill::SurfaceKind::InternalSolid
                        || surface.kind == edge_infill::SurfaceKind::InternalBridge
                })
                .filter(|surface| {
                    let x = edge_geom::unscaled(surface.area.contour.points[0].x);
                    (low..high).contains(&x)
                })
                .map(|surface| surface.area.area_mm2())
                .sum()
        };
        let two = |loops: &str, second: &[(&str, &str)]| {
            two_of(
                &steps,
                second,
                &[],
                Vec::new(),
                Vec::new(),
                &format!(r#"{{"wall_loops": "{loops}", "only_one_wall_top": "1"}}"#),
            )
        };
        let (mixed, twos, threes) = (
            two("2", &[("wall_loops", "3")]),
            two("2", &[]),
            two("3", &[]),
        );
        assert_eq!((mixed.keys.len(), twos.keys.len()), (2, 1));
        let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-6 * b && b > 0.0, "{a} {b}");
        near(solid(&mixed, -1.0, 11.0), solid(&twos, -1.0, 11.0));
        near(solid(&mixed, 14.0, 26.0), solid(&threes, 14.0, 26.0));
    }

    #[test]
    fn each_object_has_its_own_denser_fill_below_its_own_tops() {
        // The first cube half as high as the second: each has a highest top.
        let cube = |x: f32| {
            let high = if x < 5.0 { 5.0 } else { 10.0 };
            Mesh::from_triangle_soup(primitives::cuboid([x, 0.0, 0.0], [x + 10.0, 10.0, high]))
        };
        let lines = |second: &[(&str, &str)], process: &str| -> Vec<(f64, f64)> {
            let sliced = two_of(&cube, second, &[], Vec::new(), Vec::new(), process);
            let at = |layer: usize, low: f64| -> f64 {
                (sliced.fills_by.iter().flat_map(|fills| &fills[layer]))
                    .filter(|path| path.role == edge_extrusion::Role::SparseInfill)
                    .filter(|path| {
                        let x = edge_geom::unscaled(path.points[0].x);
                        (low..low + 12.0).contains(&x)
                    })
                    .map(edge_extrusion::ExtrusionPath::length_mm)
                    .sum()
            };
            (0..50)
                .map(|layer| (at(layer, -1.0), at(layer, 14.0)))
                .collect()
        };
        let base = r#""top_shell_layers": "3", "top_shell_thickness": "0",
            "sparse_infill_density": "15%""#;
        let plain = lines(&[], &format!("{{{base}}}"));
        let on = format!(
            r#"{{{base}, "under_top_infill_layers": "2", "under_top_infill_density": "60%",
                "under_top_infill_scope": "topmost"}}"#
        );
        // Layers 0 to 24 and 0 to 49, the top three solid.
        let changed = |found: &[(f64, f64)]| -> (Vec<usize>, Vec<usize>) {
            let more = |one: fn(&(f64, f64)) -> f64| -> Vec<usize> {
                (0..50)
                    .filter(|&at| one(&found[at]) > 2.0 * one(&plain[at]))
                    .collect()
            };
            (more(|pair| pair.0), more(|pair| pair.1))
        };
        assert_eq!(changed(&lines(&[], &on)), (vec![20, 21], vec![45, 46]));
        // The second one's own, and none of its own.
        let own = [("under_top_infill_layers", "4")];
        assert_eq!(
            changed(&lines(&own, &on)),
            (vec![20, 21], vec![43, 44, 45, 46])
        );
        let none = [("under_top_infill_layers", "0")];
        assert_eq!(changed(&lines(&none, &on)), (vec![20, 21], vec![]));
    }

    /// Adaptive cubic takes its small cubes from each object's own mesh, at
    /// each region's own density, and from the object's foot on a raft too.
    /// The sparse fill of two cubes by layer, laid in `pattern`: both at
    /// 10%, both at 40%, the second alone at 40%, and the second alone on
    /// a raft.
    fn each_objects_own(pattern: &str) -> [[Vec<f64>; 2]; 4] {
        let cube = |x: f32| {
            let x = x * 2.0;
            Mesh::from_triangle_soup(primitives::cuboid([x, 0.0, 0.0], [x + 20.0, 20.0, 10.0]))
        };
        let process = |density: &str| {
            format!(
                r#"{{"sparse_infill_pattern": "{pattern}",
                    "sparse_infill_density": "{density}"}}"#
            )
        };
        // Sparse fill by layer, of the first cube and of the second.
        let lines = |second: &[(&str, &str)], density: &str| -> [Vec<f64>; 2] {
            let sliced = two_of(
                &cube,
                second,
                &[],
                Vec::new(),
                Vec::new(),
                &process(density),
            );
            [0.0, 28.0].map(|low| {
                let layers = sliced.fills_by.iter().map(Vec::len).max().unwrap();
                (0..layers)
                    .map(|layer| -> f64 {
                        (sliced.fills_by.iter())
                            .filter_map(|fills| fills.get(layer))
                            .flatten()
                            .filter(|path| path.role == edge_extrusion::Role::SparseInfill)
                            .filter(|path| {
                                let x = edge_geom::unscaled(path.points[0].x);
                                (low - 1.0..low + 22.0).contains(&x)
                            })
                            .map(edge_extrusion::ExtrusionPath::length_mm)
                            .sum()
                    })
                    .filter(|length| *length > 0.0)
                    .collect()
            })
        };
        [
            lines(&[], "10%"),
            lines(&[], "40%"),
            lines(&[("sparse_infill_density", "40%")], "10%"),
            lines(&[("raft_layers", "3")], "10%"),
        ]
    }

    #[test]
    fn loops_laid_for_two_layers_hold_as_much_as_the_density_asks() {
        let cube = |x: f32| {
            Mesh::from_triangle_soup(primitives::cuboid([x, 0.0, 0.0], [x + 10.0, 10.0, 10.0]))
        };
        // The plastic in the sparse fill, in mm³.
        let laid = |combined: &str| -> f64 {
            let process = format!(
                r#"{{"sparse_infill_pattern": "concentric", "sparse_infill_density": "30%",
                    "layer_height": "0.2", "initial_layer_print_height": "0.2",
                    "top_shell_layers": "0", "bottom_shell_layers": "0",
                    "infill_combination": "{combined}",
                    "infill_combination_max_layer_height": "0.4"}}"#
            );
            let sliced = two_of(&cube, &[], &[], Vec::new(), Vec::new(), &process);
            (sliced.fills_by.iter().flatten().flatten())
                .filter(|path| path.role == edge_extrusion::Role::SparseInfill)
                .map(|path| path.length_mm() * path.flow.mm3_per_mm())
                .sum()
        };
        let (apart, together) = (laid("0"), laid("1"));
        assert!(
            (together / apart - 1.0).abs() < 0.01,
            "{together} for {apart}"
        );
    }

    /// PrintObject.cpp `combine_infill`, `use_solid_infill`.
    #[test]
    fn a_solid_parts_fill_is_laid_for_two_layers_too() {
        let cube = |x: f32| {
            Mesh::from_triangle_soup(primitives::cuboid([x, 0.0, 0.0], [x + 10.0, 10.0, 10.0]))
        };
        // The solid fill inside: its plastic, in mm³, by how high it is laid.
        let laid = |combined: &str| -> [f64; 2] {
            let process = format!(
                r#"{{"sparse_infill_density": "100%", "layer_height": "0.2",
                    "initial_layer_print_height": "0.2",
                    "infill_combination": "{combined}"}}"#
            );
            let sliced = two_of(&cube, &[], &[], Vec::new(), Vec::new(), &process);
            assert!(
                !sliced
                    .notes()
                    .any(|note| note.contains("infill_combination"))
            );
            let mut by_height = [0.0; 2];
            for path in sliced.fills_by.iter().flatten().flatten() {
                if path.role == edge_extrusion::Role::SolidInfill {
                    by_height[usize::from(path.flow.height > 0.3)] +=
                        path.length_mm() * path.flow.mm3_per_mm();
                }
            }
            by_height
        };
        let ([apart, none], [thin, thick]) = (laid("0"), laid("1"));
        assert_eq!(none, 0.0);
        assert!(thick > 10.0 * thin, "{thick} beside {thin}");
        let together = thin + thick;
        assert!(
            (together / apart - 1.0).abs() < 0.02,
            "{together} for {apart}"
        );
    }

    #[test]
    fn a_locked_zigzags_bands_keep_their_widths_where_two_layers_are_laid_as_one() {
        let cube = |x: f32| {
            Mesh::from_triangle_soup(primitives::cuboid([x, 0.0, 0.0], [x + 20.0, 20.0, 6.0]))
        };
        let process = r#"{"sparse_infill_pattern": "lockedzag", "sparse_infill_line_width": "0.45",
            "skin_infill_line_width": "0.5", "skeleton_infill_line_width": "0.6",
            "layer_height": "0.2", "initial_layer_print_height": "0.2",
            "infill_combination": "1", "infill_combination_max_layer_height": "0.4"}"#;
        let sliced = two_of(&cube, &[], &[], Vec::new(), Vec::new(), process);
        let mut lines = std::collections::BTreeMap::new();
        for path in sliced.fills_by.iter().flatten().flatten() {
            if path.role == edge_extrusion::Role::SparseInfill && path.flow.height > 0.3 {
                *lines
                    .entry((path.flow.width * 100.0).round() as i64)
                    .or_insert(0) += 1;
            }
        }
        assert_eq!(lines.into_keys().collect::<Vec<_>>(), [50, 60]);
    }

    #[test]
    fn infill_laid_for_three_layers_at_once_says_how_thick_it_is() {
        // The heights each kind of line is said to have above the first
        // layer, in hundredths of a mm.
        let said = |own: &str| {
            let cube = |x: f32| {
                Mesh::from_triangle_soup(primitives::cuboid([x, 0.0, 0.0], [x + 20.0, 20.0, 6.0]))
            };
            let process = format!(
                r#"{{"layer_height": "0.12", "initial_layer_print_height": "0.12", {own}}}"#
            );
            let sliced = two_of(&cube, &[], &[], Vec::new(), Vec::new(), &process);
            let text = String::from_utf8(sliced.gcode("").unwrap().text).unwrap();
            let mut heights = std::collections::BTreeMap::<String, Vec<i64>>::new();
            let (mut kind, mut height, mut layers) = (String::new(), 0, 0);
            for line in text.lines() {
                if let Some(name) = line.strip_prefix(";TYPE:") {
                    name.clone_into(&mut kind);
                } else if let Some(value) = line.strip_prefix(";HEIGHT:") {
                    height = (value.parse::<f64>().unwrap() * 100.0).round() as i64;
                } else if line == ";LAYER_CHANGE" {
                    layers += 1;
                } else if layers > 1 && line.starts_with("G1 X") && line.contains(" E") {
                    let of_kind = heights.entry(kind.clone()).or_default();
                    if !of_kind.contains(&height) {
                        of_kind.push(height);
                        of_kind.sort_unstable();
                    }
                }
            }
            heights
        };
        let plain = said(r#""infill_combination": "0""#);
        assert_eq!(plain["Sparse infill"], [12]);
        let together =
            r#""infill_combination": "1", "infill_combination_max_layer_height": "0.36""#;
        let sparse = said(together);
        assert!(sparse["Sparse infill"].contains(&36), "{sparse:?}");
        for walls in ["Inner wall", "Outer wall"] {
            assert_eq!(sparse[walls], [12], "{sparse:?}");
        }
        let solid = said(&format!(r#"{together}, "sparse_infill_density": "100%""#));
        assert!(solid["Internal solid infill"].contains(&36), "{solid:?}");
        assert_eq!(solid["Outer wall"], [12], "{solid:?}");
    }

    #[test]
    fn one_object_may_have_a_slicing_mode_of_its_own() {
        // A block with a post through it that runs the way it does.
        let block = |x: f32| {
            let shell = |low, high| primitives::cuboid(low, high);
            Mesh::from_triangle_soup(
                shell([x, 0.0, 0.0], [x + 10.0, 10.0, 4.0])
                    .into_iter()
                    .chain(shell([x + 3.0, 3.0, 0.0], [x + 7.0, 7.0, 4.0])),
            )
        };
        let process = r#"{"wall_loops": "1", "only_one_wall_top": "0"}"#;
        let loops = |object: &[(&str, &str)]| {
            let sliced = two_of(&block, object, &[], Vec::new(), Vec::new(), process);
            let own = loops_within(&sliced, 5, 0.0, 10.0);
            (own, loops_within(&sliced, 5, 15.0, 25.0))
        };
        let plain = loops(&[]);
        assert_eq!(plain, (1, 1));
        let odd = loops(&[("slicing_mode", "even_odd")]);
        assert_eq!((odd.0.min(odd.1), odd.0.max(odd.1)), (1, 2));
        assert!(settable("slicing_mode").followed_on_object);
    }

    #[test]
    fn an_objects_last_layer_is_laid_as_such_beside_a_taller_one() {
        // 10 mm and 5 mm high: layer 24 is the last of the lower one, and an
        // inner one of the other.
        let cube = |lower: f32| {
            move |x: f32| {
                let high = if x > 0.0 { lower } else { 10.0 };
                Mesh::from_triangle_soup(primitives::cuboid([x, 0.0, 0.0], [x + 10.0, 10.0, high]))
            }
        };
        // The fill of the object at 15 on a layer: how many lines and how long.
        let fill = |sliced: &Sliced, layer: usize| -> (usize, f64) {
            let own: Vec<_> = (sliced.fills_by.iter())
                .flat_map(|fills| &fills[layer])
                .filter(|path| {
                    (path.points.first()).is_some_and(|at| edge_geom::unscaled(at.x) > 12.5)
                })
                .collect();
            (own.len(), own.iter().map(|path| path.length_mm()).sum())
        };
        let (ends, last) = (24, 49);
        // What the last layer of one as tall as the other has: the fill
        // reaches as far over the walls, and behind the one wall there is no
        // thread of gap fill.
        for set in [
            r#""only_one_wall_top": "0", "top_bottom_infill_wall_overlap": "60%",
               "infill_wall_overlap": "10%""#,
            r#""only_one_wall_top": "1", "outer_wall_line_width": "0.59""#,
        ] {
            let process = format!(
                r#"{{{set}, "wall_loops": "3", "layer_height": "0.2",
                    "initial_layer_print_height": "0.2"}}"#
            );
            let lower = plain_two(&cube(5.0), &process);
            let level = plain_two(&cube(10.0), &process);
            let (own, like) = (fill(&lower, ends), fill(&level, last));
            assert_eq!(own.0, like.0, "{set}");
            assert!((own.1 - like.1).abs() < 0.01, "{set}: {own:?} {like:?}");
            assert_eq!(
                loops_within(&lower, ends, 15.0, 25.0),
                loops_within(&level, last, 15.0, 25.0),
                "{set}"
            );
            assert_eq!(loops_within(&lower, ends, 0.0, 10.0), 3, "{set}");
        }
    }

    #[test]
    fn a_template_that_goes_by_height_goes_by_each_objects_own() {
        // 10 mm and 5 mm high.
        let cube = |x: f32| {
            let high = if x > 0.0 { 5.0 } else { 10.0 };
            Mesh::from_triangle_soup(primitives::cuboid([x, 0.0, 0.0], [x + 10.0, 10.0, high]))
        };
        // The direction of each layer's sparse lines, in whole degrees.
        let within = |ranges: Option<Vec<_>>, raft: &str, template: &str, low: f64| -> Vec<f64> {
            let process = format!(
                r#"{{"sparse_infill_pattern": "alignedrectilinear", "sparse_infill_density": "30%",
                    "raft_layers": "{raft}", "layer_height": "0.2",
                    "initial_layer_print_height": "0.2", "top_shell_layers": "0",
                    "bottom_shell_layers": "0", "sparse_infill_rotate_template": "{template}"}}"#
            );
            let sliced = match ranges {
                Some(ranges) => two_of(&cube, &[], &[], Vec::new(), ranges, &process),
                None => plain_two(&cube, &process),
            };
            let count = sliced.fills_by.iter().map(Vec::len).max().unwrap();
            (0..count)
                .filter_map(|layer| {
                    (sliced.fills_by.iter())
                        .filter_map(|fills| fills.get(layer))
                        .flatten()
                        .filter(|path| path.role == edge_extrusion::Role::SparseInfill)
                        .flat_map(|path| path.points.windows(2))
                        .filter(|pair| {
                            let x = edge_geom::unscaled(pair[0].x);
                            (low..low + 10.0).contains(&x)
                        })
                        .map(|pair| {
                            let along = [pair[1].x - pair[0].x, pair[1].y - pair[0].y];
                            along.map(|along| along as f64)
                        })
                        .max_by(|a, b| a[0].hypot(a[1]).total_cmp(&b[0].hypot(b[1])))
                        .map(|[x, y]| y.atan2(x).to_degrees().round().rem_euclid(180.0))
                })
                .collect()
        };
        let directions =
            |raft: &str, template: &str, low: f64| within(Some(Vec::new()), raft, template, low);
        for raft in ["0", "3"] {
            // 80° over the whole height: 1.6° a layer, and 3.2°.
            let (tall, low) = (
                directions(raft, "+80/100%", 0.0),
                directions(raft, "+80/100%", 15.0),
            );
            assert_eq!((tall.len(), low.len()), (50, 25));
            assert_eq!((tall[24], tall[49]), (40.0, 80.0), "raft {raft}");
            assert_eq!((low[9], low[24]), (32.0, 80.0), "raft {raft}");
        }
        assert_eq!(directions("0", "0,70", 15.0)[..3], [0.0, 70.0, 0.0]);
        // With nothing set for either of them they are told apart all the
        // same.
        let (tall, low) = (
            within(None, "0", "+80/100%", 0.0),
            within(None, "0", "+80/100%", 15.0),
        );
        assert_eq!((tall[24], low[9], low[24]), (40.0, 32.0, 80.0));
        // So does one that only a range of heights has.
        let range = edge_3mf::LayerRange {
            min_z: 1.0,
            max_z: 5.0,
            settings: vec![(
                "sparse_infill_rotate_template".to_owned(),
                "+80/100%".to_owned(),
            )],
        };
        let low = within(Some(vec![range]), "0", "0", 15.0);
        assert_eq!((low[0], low[9], low[24]), (0.0, 32.0, 80.0));
    }

    #[test]
    fn the_branches_of_lightning_are_each_objects_own() {
        let [thin, dense, mixed, raised] = each_objects_own("lightning");
        assert_eq!(mixed, [thin[0].clone(), dense[1].clone()]);
        assert_eq!(raised[1], thin[1]);
        // Most of them right under the top, so that a shift would show.
        let own = &thin[1];
        assert!(own[own.len() - 1] > 1.5 * own[own.len() / 2], "{own:?}");
    }

    #[test]
    fn the_cubes_of_adaptive_cubic_are_each_objects_own() {
        let near = |a: &[f64], b: &[f64], share: f64| {
            assert_eq!(a.len(), b.len());
            for (layer, (a, b)) in a.iter().zip(b).enumerate() {
                assert!((a - b).abs() <= share * b, "{layer}: {a} {b}");
            }
        };
        let [thin, dense, mixed, raised] = each_objects_own("adaptivecubic");
        near(&mixed[0], &thin[0], 1e-6);
        near(&mixed[1], &dense[1], 1e-6);
        near(&raised[1], &thin[1], 1e-6);
        // Densest at half height, so that a shift would show.
        assert!(thin[1][20] > 1.15 * thin[1][0]);
    }

    #[test]
    fn a_graded_gyroid_is_sparser_inside_each_object() {
        // Two blocks 24 mm wide and 10 mm high, 30 mm apart.
        let cube = |x: f32| {
            let low = 3.6 * x;
            Mesh::from_triangle_soup(primitives::cuboid(
                [low, 0.0, 0.0],
                [low + 24.0, 24.0, 10.0],
            ))
        };
        for mode in [
            "disabled",
            "distance_warp",
            "smooth_blend",
            "stepped_shells",
            "lobes",
        ] {
            // Outlines that are grown leave the object's bounds.
            for (raft, grown) in [("0", "0"), ("2", "0"), ("0", "0.1")] {
                let process = format!(
                    r#"{{"sparse_infill_pattern": "gyroid", "sparse_infill_density": "30%",
                        "adaptive_infill_mode": "{mode}", "raft_layers": "{raft}",
                        "xy_contour_compensation": "{grown}"}}"#
                );
                let sliced = two_of(&cube, &[], &[], Vec::new(), Vec::new(), &process);
                // Half way up, mm of sparse line to the mm² in the middle
                // 8 mm of a cube, and over the rest of it.
                let dense = |middle: f64| -> [f64; 2] {
                    let mut laid = [0.0; 2];
                    for path in (sliced.fills_by.iter())
                        .flat_map(|fills| &fills[20..30])
                        .flatten()
                    {
                        if path.role != edge_extrusion::Role::SparseInfill {
                            continue;
                        }
                        for pair in path.points.windows(2) {
                            let at = |v: i64| edge_geom::unscaled(v);
                            let off = (at(pair[0].x) - middle)
                                .abs()
                                .max((at(pair[0].y) - 12.0).abs());
                            if off < 12.0 {
                                laid[usize::from(off > 4.0)] +=
                                    at(pair[1].x - pair[0].x).hypot(at(pair[1].y - pair[0].y));
                            }
                        }
                    }
                    [laid[0] / 64.0, laid[1] / (22.0 * 22.0 - 64.0)]
                };
                for middle in [12.0, 66.0] {
                    let [inside, round] = dense(middle);
                    assert!(round > 0.0);
                    let sparser = inside < 0.6 * round;
                    assert_eq!(
                        sparser,
                        mode != "disabled",
                        "{mode} {raft} {grown} {middle}: {inside} {round}"
                    );
                }
            }
        }
    }

    #[test]
    fn walls_cut_over_a_top_are_not_laid_with_those_that_go_round_it() {
        // One wall on tops for both cubes, the second one's grown: its
        // inner walls are cut there, and the first one's are not. Were
        // there no single wall, growing would leave the walls alone.
        for (one_wall, groups) in [("1", 2), ("0", 1)] {
            let sliced = two_cubes(
                &[],
                &[("top_surface_expansion", "1")],
                Vec::new(),
                Vec::new(),
                &format!(r#"{{"only_one_wall_top": "{one_wall}"}}"#),
            );
            assert_eq!(sliced.keys.len(), 2);
            let apart = (sliced.walls_by.iter())
                .filter(|walls| !walls[20].loops.is_empty())
                .count();
            assert_eq!(apart, groups, "{one_wall}");
        }
    }

    #[test]
    fn the_key_lists_are_the_references() {
        let header = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../reference/EdgeSlicer/src/libslic3r/PrintConfig.hpp"),
        )
        .unwrap();
        // Some are commented out, and so not the class's.
        let header: String = header
            .lines()
            .map(|line| line.split("//").next().unwrap_or_default().to_owned() + "\n")
            .collect();
        let declared = |class: &str| -> Vec<String> {
            let start = ["", "DERIVED_"]
                .iter()
                .find_map(|kind| {
                    header.find(&format!("PRINT_CONFIG_CLASS_{kind}DEFINE(\n    {class},"))
                })
                .unwrap_or_else(|| panic!("no {class}"));
            let body = &header[start..start + header[start..].find("\n)").unwrap()];
            let mut keys: Vec<String> = body
                .split("((")
                .skip(1)
                .filter_map(|entry| {
                    let entry = entry.split("))").next()?;
                    let key = entry.rsplit(',').next()?.trim();
                    entry
                        .trim_start()
                        .starts_with("Config")
                        .then(|| key.to_owned())
                })
                .collect();
            keys.sort();
            keys
        };
        // An object's settings are in two classes, the second derived from
        // the first (macro nesting in the reference's Windows compiler), and
        // so are a region's.
        assert!(header.contains("PrintObjectConfig,\n    (PrintObjectOverflowConfig),"));
        let mut object = declared("PrintObjectOverflowConfig");
        object.extend(declared("PrintObjectConfig"));
        object.sort();
        assert_eq!(object, OBJECT_KEYS);
        assert!(header.contains("PrintRegionConfig,\n    (PrintRegionOverflowConfig),"));
        let mut region = declared("PrintRegionOverflowConfig");
        region.extend(declared("PrintRegionConfig"));
        region.sort();
        assert_eq!(region, REGION_KEYS);
    }

    /// `tests/object_settings.rs` tries all that are in its table.
    #[test]
    fn every_setting_of_an_object_is_tried_on_one() {
        let tried: BTreeSet<&str> = (include_str!("../tests/object_settings.tsv").lines())
            .filter_map(|line| line.split('\t').next())
            .collect();
        let missing: Vec<&str> = (OBJECT_KEYS.iter().chain(&REGION_KEYS).copied())
            .filter(|key| {
                let offered = settable(key);
                offered.followed_on_object && !tried.contains(key)
            })
            .collect();
        // Where the prime tower of an object of its own stands
        // (`crate::object_towers`), which that shape has none of.
        assert_eq!(missing, ["prime_tower_offset_x", "prime_tower_offset_y"]);
    }

    #[test]
    fn the_key_lists_are_sorted_and_apart() {
        assert!(OBJECT_KEYS.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(REGION_KEYS.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(OBJECT_KEYS.iter().all(|key| !REGION_KEYS.contains(key)));
        assert_eq!(scope("wall_loops"), Scope::Region);
        assert_eq!(scope("layer_height"), Scope::Object);
        assert_eq!(scope("enable_support"), Scope::Object);
        assert_eq!(scope("travel_speed"), Scope::Plate);
    }

    #[test]
    fn what_is_settable_where_and_followed() {
        let walls = settable("wall_loops");
        assert!(walls.on_object && walls.on_part && walls.on_range);
        assert!(walls.followed_on_object && walls.followed_on_part);
        let density = settable("sparse_infill_density");
        assert!(density.followed_on_part);
        let layer = settable("layer_height");
        assert!(layer.on_object && !layer.on_part && layer.on_range);
        // Followed where the object is cut (`crate::layering`).
        assert!(layer.followed_on_object && layer.followed_on_range && !layer.followed_on_part);
        let travel = settable("travel_speed");
        assert!(!travel.on_object && !travel.on_part);
        let curled = settable("slowdown_for_curled_perimeters");
        assert!(curled.followed_on_object && curled.followed_on_part);
        assert!(settable("brim_flow_ratio").followed_on_object);
        assert!(settable("skirt_start_angle").followed_on_object);
    }

    /// A box from `low` to `high` as a modifier setting `settings`.
    fn modifier(low: [f32; 3], high: [f32; 3], settings: &[(&str, &str)]) -> OwnVolume {
        OwnVolume {
            placed: None,
            kind: PartKind::Modifier,
            name: "box".into(),
            filament: None,
            settings: (settings.iter())
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            mesh: Mesh::from_triangle_soup(primitives::cuboid(low, high)),
            cut: None,
        }
    }

    #[test]
    fn a_modifier_takes_what_it_overlaps_of_its_object_alone() {
        // A box through the right half of the second cube and on into the
        // first's place is not: it reaches over to x = -5, but only its
        // own object is modified.
        let walls = modifier(
            [20.0, -1.0, -1.0],
            [30.0, 11.0, 11.0],
            &[("wall_loops", "4")],
        );
        let sliced = two_cubes(&[], &[], vec![walls], Vec::new(), r#"{"wall_loops": "2"}"#);
        assert_eq!(sliced.slots.len(), 2);
        // The first cube keeps its two walls; the right half of the second
        // has four of its own, the left half two.
        assert_eq!(loops_within(&sliced, 20, -1.0, 11.0), 2);
        assert_eq!(loops_within(&sliced, 20, 14.0, 20.5), 2);
        assert_eq!(loops_within(&sliced, 20, 19.5, 26.0), 4);
        // A modifier that changes only the fill leaves the walls laid round
        // the whole of the object (Layer.cpp `make_perimeters`).
        let density = modifier(
            [20.0, -1.0, -1.0],
            [30.0, 11.0, 11.0],
            &[("sparse_infill_density", "50%")],
        );
        let sliced = two_cubes(
            &[],
            &[],
            vec![density],
            Vec::new(),
            r#"{"wall_loops": "2"}"#,
        );
        assert_eq!(loops_within(&sliced, 20, 14.0, 26.0), 2);
        // Two modifiers: the later is laid over the earlier where they
        // overlap, so the overlap has both.
        let first = modifier(
            [20.0, -1.0, -1.0],
            [30.0, 11.0, 11.0],
            &[("wall_loops", "4")],
        );
        let second = modifier(
            [10.0, -1.0, -1.0],
            [30.0, 5.0, 11.0],
            &[("sparse_infill_density", "50%")],
        );
        let sliced = two_cubes(&[], &[], vec![first, second], Vec::new(), "{}");
        let both = (0..sliced.slots.len()).find(|slot| {
            let own = sliced.regions.overrides(sliced.keys[*slot]);
            own.len() == 2
        });
        assert!(both.is_some(), "{:?}", sliced.keys);
        // A modifier with a filament of its own prints what it takes in
        // it, and the plate in two tools.
        let mut own_filament = modifier([20.0, -1.0, -1.0], [30.0, 11.0, 11.0], &[]);
        own_filament.filament = Some(2);
        let sliced = two_cubes(&[], &[], vec![own_filament], Vec::new(), "{}");
        assert_eq!(sliced.used, vec![1, 2]);
        assert_eq!(sliced.slots, vec![1, 2]);
    }

    #[test]
    fn an_object_of_its_own_layer_height_is_cut_at_its_own() {
        let sliced = two_cubes(
            &[("layer_height", "0.12")],
            &[],
            Vec::new(),
            Vec::new(),
            "{}",
        );
        // 50 layers of the first cube, 83 of the second, 17 of them at
        // the same tops.
        assert_eq!(sliced.layers.len(), 116);
        assert!((sliced.top_of(0) - 0.2).abs() < 1e-9);
        assert!((sliced.top_of(1) - 0.32).abs() < 1e-9);
        assert!((sliced.top_of(2) - 0.4).abs() < 1e-9);
        assert!((sliced.height_of(2) - 0.08).abs() < 1e-9);
        assert_eq!(loops_within(&sliced, 1, -1.0, 11.0), 0);
        assert!(loops_within(&sliced, 1, 14.0, 26.0) > 0);
        assert!(loops_within(&sliced, 2, -1.0, 11.0) > 0);
        assert_eq!(loops_within(&sliced, 2, 14.0, 26.0), 0);
        // The second cube's walls are 0.12 mm thick.
        let second: Vec<f64> = (0..sliced.slots.len())
            .flat_map(|slot| &sliced.walls_by[slot][1].loops)
            .map(|wall| wall.flow.height)
            .collect();
        assert!(
            !second.is_empty() && second.iter().all(|height| (height - 0.12).abs() < 1e-9),
            "{second:?}"
        );
        assert!(
            !sliced
                .gaps()
                .iter()
                .any(|gap| gap.starts_with("layer_height"))
        );
    }

    #[test]
    fn a_height_range_sets_its_own_layers() {
        let range = edge_3mf::LayerRange {
            min_z: 4.0,
            max_z: 6.0,
            settings: vec![
                ("wall_loops".into(), "3".into()),
                ("layer_height".into(), "0.1".into()),
            ],
        };
        let sliced = two_cubes(&[], &[], Vec::new(), vec![range], r#"{"wall_loops": "2"}"#);
        // Below, within and above the range.
        assert_eq!(loops_within(&sliced, 10, 14.0, 26.0), 2);
        assert_eq!(loops_within(&sliced, 25, 14.0, 26.0), 3);
        assert_eq!(loops_within(&sliced, 40, 14.0, 26.0), 2);
        assert_eq!(loops_within(&sliced, 25, -1.0, 11.0), 2);
        // Its layers are 0.1 mm thick, laid between the other cube's.
        assert!((sliced.top_of(19) - 4.0).abs() < 1e-9);
        assert!((sliced.top_of(20) - 4.1).abs() < 1e-9);
        assert!((sliced.height_of(20) - 0.1).abs() < 1e-9);
        assert_eq!(loops_within(&sliced, 20, -1.0, 11.0), 0);
        assert_eq!(loops_within(&sliced, 20, 14.0, 26.0), 3);
        assert_eq!(sliced.layers.len(), 20 + 20 + 20);
        let gaps = sliced.gaps();
        assert!(
            !gaps.iter().any(|gap| gap.starts_with("layer_height")),
            "{gaps:?}"
        );
    }

    /// A height range takes all of its object on its layers. Cut out by
    /// the object's outline sliced anew, whose points are not thinned out
    /// as the layer's are, it left slivers in the object's own filament
    /// along what curves inwards, which `xy_contour_compensation`
    /// grew and `detect_thin_wall` laid as walls, with a change of
    /// filament on every layer.
    #[test]
    fn a_height_range_leaves_nothing_of_its_layers_behind() {
        let notched = |x: f32| {
            let mut outline = vec![[x, 10.0], [x, 0.0], [x + 10.0, 0.0], [x + 10.0, 10.0]];
            outline.extend((0..=250u8).map(|at| {
                let (sin, cos) = (f32::from(at) * std::f32::consts::PI / 250.0).sin_cos();
                [x + 5.0 + 4.0 * cos, 10.0 - 4.0 * sin]
            }));
            primitives::prism(&[(outline, Vec::new())], 0.0, 3.0).unwrap()
        };
        let range = edge_3mf::LayerRange {
            min_z: 1.0,
            max_z: 9.0,
            settings: vec![("extruder".into(), "3".into())],
        };
        let plate = r#"{"filament_diameter": ["1.75", "1.75", "1.75"],
            "xy_contour_compensation": "0.1", "detect_thin_wall": "1"}"#;
        let sliced = two_of(&notched, &[], &[], Vec::new(), vec![range], plate);
        assert_eq!(sliced.used, [1, 3]);
        for (slot, filament) in sliced.slots.iter().enumerate() {
            for layer in 0..sliced.layers.len() {
                let walls = &sliced.walls_by[slot][layer];
                let far = (walls.loops.iter())
                    .flat_map(|wall| &wall.polygon.points)
                    .chain(walls.gap_fill.iter().flat_map(|line| &line.points))
                    .any(|point| edge_geom::unscaled(point.x) > 12.5);
                let above = sliced.top_of(layer) > 1.1;
                assert!(!far || (*filament == 3) == above, "{filament} on {layer}");
            }
        }
    }

    /// A layer whose middle is the lower edge of a height range lies below
    /// it where the middle is a hair less as a float, as the reference has it.
    #[test]
    fn a_layer_cut_at_the_edge_of_a_range_goes_by_the_middle_as_a_float() {
        let range = edge_3mf::LayerRange {
            min_z: 4.16,
            max_z: 5.76,
            settings: vec![("extruder".into(), "3".into())],
        };
        let plate = r#"{"filament_diameter": ["1.75", "1.75", "1.75"],
            "layer_height": "0.08", "initial_layer_print_height": "0.2"}"#;
        let sliced = two_cubes(&[], &[], Vec::new(), vec![range], plate);
        let tops: Vec<f64> = (0..sliced.layers.len())
            .filter(|&layer| {
                let slot = sliced.slots.iter().position(|slot| *slot == 3).unwrap();
                !sliced.walls_by[slot][layer].loops.is_empty()
            })
            .map(|layer| sliced.top_of(layer))
            .collect();
        assert!((tops[0] - 4.28).abs() < 1e-6, "{tops:?}");
        assert!((tops.last().unwrap() - 5.72).abs() < 1e-6, "{tops:?}");
    }

    /// Only an object of several regions has one set of walls thought round
    /// it when its shells are made. A cube of one region, whose every other
    /// layer has a wall more, keeps the solid ring where that wall is not,
    /// though the cube beside it, in the same settings, has a modifier.
    #[test]
    fn a_modifier_of_one_object_leaves_the_shells_of_another_alone() {
        let plate = r#"{"wall_loops": "2", "alternate_extra_wall": "1",
            "sparse_infill_density": "15%", "ensure_vertical_shell_thickness": "ensure_all"}"#;
        let solid = |extra: Vec<OwnVolume>| -> f64 {
            let sliced = two_cubes(&[], &[], extra, Vec::new(), plate);
            (sliced.fills_by.iter())
                .flat_map(|fills| &fills[24])
                .filter(|path| path.role == edge_extrusion::Role::SolidInfill)
                .flat_map(|path| path.points.windows(2))
                .filter(|ends| edge_geom::unscaled(ends[0].x) < 12.5)
                .map(|ends| (ends[1].x - ends[0].x).abs() + (ends[1].y - ends[0].y).abs())
                .map(edge_geom::unscaled)
                .sum()
        };
        let fuzzy = modifier(
            [14.0, -1.0, 4.0],
            [27.0, 11.0, 8.0],
            &[("fuzzy_skin", "external")],
        );
        let (alone, beside) = (solid(Vec::new()), solid(vec![fuzzy]));
        assert!(alone > 20.0, "{alone}");
        assert!((alone - beside).abs() < 1e-3, "{alone} {beside}");
    }

    /// The one set of walls round an object in two filaments goes round its
    /// first layers as modelled, so that what they were shrunk by against
    /// elephant foot is not a step to be closed above them. One in a single
    /// filament has the walls that are there, and its step is closed, in the
    /// reference too (PrintObject.cpp `discover_vertical_shells`).
    #[test]
    fn no_solid_ring_over_the_layers_shrunk_against_elephant_foot() {
        let plate = r#"{"wall_loops": "2", "sparse_infill_density": "15%",
            "bottom_shell_layers": "3", "bottom_shell_thickness": "0",
            "elefant_foot_compensation": "0.6", "elefant_foot_compensation_layers": "3",
            "ensure_vertical_shell_thickness": "ensure_all"}"#;
        // Of the second cube, which the range is for.
        let solid = |ranges: Vec<edge_3mf::LayerRange>| -> Vec<usize> {
            let sliced = two_cubes(&[], &[], Vec::new(), ranges, plate);
            (3..10)
                .filter(|layer| {
                    (sliced.fills_by.iter())
                        .flat_map(|fills| &fills[*layer])
                        .filter(|path| path.role == edge_extrusion::Role::SolidInfill)
                        .flat_map(|path| &path.points)
                        .any(|point| edge_geom::unscaled(point.x) > 12.5)
                })
                .collect()
        };
        let upper = edge_3mf::LayerRange {
            min_z: 5.0,
            max_z: 8.0,
            settings: vec![("extruder".into(), "2".into())],
        };
        assert_eq!(solid(vec![upper]), Vec::<usize>::new());
        assert_eq!(solid(Vec::new()), [3]);
    }

    /// Fuzzy skin painted on makes a region of its own of what it is on, in
    /// the same filament too, and the object has the one set of walls round
    /// it (PrintApply.cpp `fuzzy_skin_painted_regions`). Its neighbour in
    /// the same settings has not.
    #[test]
    fn fuzzy_skin_painted_on_counts_as_a_region_of_its_own() {
        let plate = r#"{"wall_loops": "2", "sparse_infill_density": "15%",
            "bottom_shell_layers": "3", "bottom_shell_thickness": "0",
            "elefant_foot_compensation": "0.6", "elefant_foot_compensation_layers": "3",
            "ensure_vertical_shell_thickness": "ensure_all"}"#;
        let cube = |x: f32| {
            Mesh::from_triangle_soup(primitives::cuboid([x, 0.0, 0.0], [x + 10.0, 10.0, 10.0]))
        };
        // Whether the layer above the shrunk ones has solid fill, in the
        // first cube and in the second.
        let solid = |fuzzy: bool| -> [bool; 2] {
            let mut loaded = loaded_two(&cube, &[], &[], Vec::new(), Vec::new());
            for (at, body) in loaded.bodies.iter_mut().enumerate() {
                body.object = Some(at);
            }
            if fuzzy {
                let side = [[25.0, 0.0, 4.0], [25.0, 10.0, 4.0], [25.0, 5.0, 9.0]];
                loaded.fuzzy_painted.push(edge_3mf::Painted {
                    name: "cube".into(),
                    object: Some(1),
                    negative: None,
                    facets: vec![edge_3mf::Facet {
                        corners: side,
                        filament: 1,
                    }],
                    parts: vec![cube(15.0)],
                    painted_parts: Vec::new(),
                    part_cuts: Vec::new(),
                    negative_cut: None,
                });
            }
            let sliced = laid(loaded, plate);
            [false, true].map(|second| {
                (sliced.fills_by.iter())
                    .flat_map(|fills| &fills[3])
                    .filter(|path| path.role == edge_extrusion::Role::SolidInfill)
                    .flat_map(|path| &path.points)
                    .any(|point| (edge_geom::unscaled(point.x) > 12.5) == second)
            })
        };
        assert_eq!(solid(false), [true, true]);
        assert_eq!(solid(true), [true, false]);
    }

    /// An enforcer is each object's own and is not cut to its part: tree
    /// supports set their tips from the corners of what hangs over in it,
    /// and cutting it twice makes other corners.
    #[test]
    fn an_enforcer_is_taken_whole_and_for_its_own_object_alone() {
        let block = |x: [f32; 2], y: [f32; 2]| {
            Mesh::from_triangle_soup(primitives::cuboid([x[0], y[0], 0.0], [x[1], y[1], 2.0]))
        };
        let mut loaded = loaded_two(
            &|x| block([x, x + 10.0], [0.0, 10.0]),
            &[],
            &[],
            vec![OwnVolume {
                placed: None,
                kind: PartKind::SupportEnforcer,
                name: "enforcer".into(),
                filament: None,
                settings: Vec::new(),
                mesh: block([5.0, 20.0], [-3.0, 4.0]),
                cut: None,
            }],
            Vec::new(),
        );
        // The first cube is an object of its own, without an enforcer.
        loaded.bodies[0].part = Some((1, 0));
        loaded.own.push(OwnObject {
            object: 0,
            volumes: Vec::new(),
            ..loaded.own[0].clone()
        });
        let making = edge_slice::Making::from(edge_geom::scaled(0.049));
        let found = support_annotations(
            &loaded.own,
            &[0, 1],
            &loaded.bodies,
            &[0.5, 1.0],
            making,
            false,
        )
        .unwrap();
        let area = |of: &[edge_geom::ExPolygon]| {
            of.iter().map(edge_geom::ExPolygon::area_mm2).sum::<f64>()
        };
        for layer in 0..2 {
            assert!(found.by_object[0].enforcers[layer].is_empty());
            let whole = area(&found.by_object[1].enforcers[layer]);
            assert!((whole - 15.0 * 7.0).abs() < 1e-3, "{whole}");
            let over = area(&found.over_parts.enforcers[layer]);
            assert!((over - 5.0 * 4.0).abs() < 1e-3, "{over}");
        }
    }

    #[test]
    fn paint_that_asks_for_supports_on_a_wall_is_seen() {
        let object = |triangle: [[f32; 3]; 3], kind| OwnObject {
            object: 0,
            name: "box".into(),
            filament: None,
            settings: Vec::new(),
            volumes: Vec::new(),
            ranges: Vec::new(),
            support_paint: vec![(triangle, kind)],
            support_paint_cut: Vec::new(),
            support_marks: Vec::new(),
            layer_height_profile: None,
            solid: Mesh::default(),
        };
        let wall = [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [10.0, 0.0, 10.0]];
        let leaning = [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [10.0, 1.0, 10.0]];
        assert!(paints_a_wall(&object(wall, edge_3mf::SeamPaint::Enforcer)));
        assert!(!paints_a_wall(&object(
            leaning,
            edge_3mf::SeamPaint::Enforcer
        )));
        assert!(!paints_a_wall(&object(wall, edge_3mf::SeamPaint::Blocker)));
    }

    #[test]
    fn an_object_may_set_what_its_supports_of_any_tree_style_are_made_by() {
        for key in [
            "tree_support_branch_angle",
            "tree_support_branch_angle_organic",
            "tree_support_branch_diameter",
            "tree_support_branch_distance",
            "tree_support_auto_brim",
            "tree_support_brim_width",
            "support_interface_nozzle_temperature",
        ] {
            assert!(on_an_object(key), "{key}");
        }
    }

    #[test]
    fn an_object_sets_its_own_brim() {
        let first_layer_brim = |sliced: &Sliced| -> usize {
            (sliced.around[0].iter())
                .filter(|line| line.role == edge_extrusion::Role::Brim)
                .count()
        };
        let none = two_cubes(
            &[],
            &[],
            Vec::new(),
            Vec::new(),
            r#"{"brim_type": "no_brim"}"#,
        );
        assert_eq!(first_layer_brim(&none), 0);
        let own = two_cubes(
            &[("brim_type", "outer_only"), ("brim_width", "3")],
            &[],
            Vec::new(),
            Vec::new(),
            r#"{"brim_type": "no_brim"}"#,
        );
        // Round the second cube alone, and said nowhere as not followed.
        assert!(first_layer_brim(&own) > 0);
        assert!(
            (own.around[0].iter())
                .filter(|line| line.role == edge_extrusion::Role::Brim)
                .flat_map(|line| &line.polygon.points)
                .all(|point| edge_geom::unscaled(point.x) > 11.0)
        );
        assert!(!own.gaps().iter().any(|gap| gap.starts_with("brim")));
        assert!(settable("brim_width").followed_on_object);
        assert!(settable("brim_use_efc_outline").followed_on_object);
    }

    #[test]
    fn a_single_loop_skirt_stands_above_the_first_layer() {
        let skirt = |single: &str| {
            let sliced = two_cubes(
                &[],
                &[],
                Vec::new(),
                Vec::new(),
                &format!(
                    r#"{{"skirt_loops": "3", "skirt_height": "3", "brim_type": "no_brim",
                        "single_loop_draft_shield": "{single}"}}"#
                ),
            );
            (0..3)
                .map(|layer| sliced.around[layer].clone())
                .collect::<Vec<_>>()
        };
        let (all, single) = (skirt("0"), skirt("1"));
        assert!(all.iter().all(|loops| loops.len() == 3));
        // The first layer keeps all its loops; above it the innermost, the
        // last laid, is left.
        assert_eq!(single[0], all[0]);
        for layer in 1..3 {
            assert_eq!(single[layer].as_slice(), &all[layer][2..]);
        }
    }

    /// What acts where a region sets it is not said to be left out: also
    /// what is read only with another setting on.
    #[test]
    fn what_acts_with_another_setting_on_is_followed() {
        for key in [
            "adaptive_infill_gradient",
            "adaptive_infill_interior_density",
            "bottom_surface_fill_order",
            "over_support_flow",
            "over_support_speed",
            "top_surface_fill_order",
        ] {
            assert!(per_region(key), "{key}");
        }
    }

    /// A mixed filament's lines are made for the nozzle of the first it is
    /// made of, for a part in it as for paint in it.
    #[test]
    fn a_mixed_filament_prints_with_the_process_of_its_nozzle() {
        let plate = Settings::from_json(
            r#"{"nozzle_diameter": ["0.4", "0.8", "0.8"], "sparse_infill_density": "15%"}"#,
        )
        .unwrap();
        let dense = [("sparse_infill_density".to_owned(), "20%".to_owned())];
        let dense: BTreeMap<String, String> = dense.into();
        let mut regions = Regions::default();
        regions.set_nozzles(vec![BTreeMap::new(), dense.clone(), dense]);
        // Filament 4 is of 2 and 3, 5 of 1 alone and 2.
        regions.set_mixed(edge_config::mixed::Mixed::parse("2,3,1,50;1,2,1,50", 3));
        let density = |regions: &Regions, key: usize| {
            let settings = regions.own(key).map_or(&plate, |region| &region.settings);
            settings.text("sparse_infill_density").map(str::to_owned)
        };
        let mixed = regions.key(&plate, 4, &BTreeMap::new());
        assert_eq!(density(&regions, mixed).as_deref(), Some("20%"));
        let thin = regions.key(&plate, 5, &BTreeMap::new());
        assert_eq!(density(&regions, thin).as_deref(), Some("15%"));
        assert_eq!((regions.mix(mixed), regions.mix(thin)), (Some(4), Some(5)));
        let painted = regions.painted(1, &plate, 4, false, None);
        assert_eq!(density(&regions, painted).as_deref(), Some("20%"));
    }

    /// Of two objects without settings of their own in one filament, the
    /// one that is painted alone has the paint's region.
    #[test]
    fn paint_on_one_object_is_no_region_of_the_one_beside_it() {
        let plate = Settings::from_json("{}").unwrap();
        let mut regions = Regions::default();
        let [painted, beside] = [0, 1].map(|at| Whose::Plain(Some(at)));
        regions.met(1, painted);
        regions.met(1, beside);
        let made = regions.painted(1, &plate, 2, false, Some(painted));
        assert_ne!(made, 1);
        assert!(regions.holds(made, painted) && !regions.holds(made, beside));
        assert!(regions.several(painted) && !regions.several(beside));
        assert!(regions.holds(1, beside));
    }

    #[test]
    fn regions_are_found_again_by_what_they_set() {
        let plate =
            Settings::from_json(r#"{"wall_loops": "2", "sparse_infill_density": "15%"}"#).unwrap();
        let mut regions = Regions::default();
        let mut overrides = BTreeMap::new();
        // Nothing of its own: the filament's region.
        assert_eq!(regions.key(&plate, 2, &overrides), 2);
        lay_over(
            &mut overrides,
            &plate,
            &[("wall_loops".into(), "5".into())],
            |_| true,
        );
        let five = regions.key(&plate, 1, &overrides);
        assert_eq!(five, BASE);
        assert_eq!(regions.key(&plate, 1, &overrides), BASE);
        assert_eq!(regions.key(&plate, 2, &overrides), BASE + 1);
        assert_eq!(regions.filament(BASE + 1), 2);
        assert_eq!(
            regions
                .own(five)
                .unwrap()
                .settings
                .integer("wall_loops")
                .unwrap(),
            Some(5)
        );
        // A part that sets it back to the plate's value is the plate's.
        lay_over(
            &mut overrides,
            &plate,
            &[("wall_loops".into(), "2".into())],
            |_| true,
        );
        assert!(overrides.is_empty());
    }
}
