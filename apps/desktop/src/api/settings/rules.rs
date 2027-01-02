//! Which process options are shown and which can be set, by what the
//! others are set to: a port of the reference's
//! `ConfigManipulation::toggle_print_fff_options`
//! (src/slic3r/GUI/ConfigManipulation.cpp), statement by statement and in
//! its order, so that a later rule for an option replaces an earlier one
//! as it does there. `toggle_line` hides an option's line; `toggle_field`
//! greys the option out.
//!
//! The values the reference changes by itself while it toggles are changed
//! with the edit that calls for them (`needs.rs`), never by looking.
//! `brim_width` keeps one label; the reference calls it "Brim ear radius"
//! with brim ears.

use std::collections::BTreeMap;

use edge_config::Settings;

/// The settings the rules read, every one of them present: what a slice
/// would be given, over the reference's defaults.
pub(super) struct Config<'a>(pub(super) &'a Settings);

impl<'a> Config<'a> {
    /// A setting's text; of a list, its first entry.
    pub(super) fn text(&self, key: &str) -> &'a str {
        self.0
            .texts(key)
            .and_then(|texts| texts.first())
            .map_or("", |text| text.trim())
    }

    pub(super) fn on(&self, key: &str) -> bool {
        matches!(self.text(key), "1" | "true")
    }

    /// A number, with or without a `%` after it.
    pub(super) fn number(&self, key: &str) -> f64 {
        self.text(key)
            .trim_end_matches('%')
            .trim()
            .parse()
            .unwrap_or(0.0)
    }

    pub(super) fn whole(&self, key: &str) -> i64 {
        self.number(key) as i64
    }

    pub(super) fn is(&self, key: &str, value: &str) -> bool {
        self.text(key) == value
    }

    pub(super) fn among(&self, key: &str, values: &[&str]) -> bool {
        values.contains(&self.text(key))
    }
}

/// What the rules say of each option they name; an option they do not
/// name is shown and can be set.
#[derive(Default)]
pub(super) struct Toggles {
    line: BTreeMap<String, bool>,
    field: BTreeMap<String, bool>,
}

impl Toggles {
    pub(super) fn line(&mut self, key: &str, shown: bool) {
        self.line.insert(key.to_owned(), shown);
    }

    pub(super) fn lines(&mut self, keys: &[&str], shown: bool) {
        for key in keys {
            self.line(key, shown);
        }
    }

    pub(super) fn field(&mut self, key: &str, enabled: bool) {
        self.field.insert(key.to_owned(), enabled);
    }

    pub(super) fn fields(&mut self, keys: &[&str], enabled: bool) {
        for key in keys {
            self.field(key, enabled);
        }
    }

    /// Whether an option's line is hidden.
    pub(super) fn hidden(&self, key: &str) -> bool {
        self.line.get(key) == Some(&false)
    }

    /// Whether an option is greyed out.
    pub(super) fn off(&self, key: &str) -> bool {
        self.field.get(key) == Some(&false)
    }
}

/// The sparse infill patterns that can lay several lines side by side.
pub(super) const MULTILINE_INFILL: [&str; 16] = [
    "gyroid",
    "grid",
    "rectilinear",
    "tpmsd",
    "tpmsfk",
    "crosshatch",
    "honeycomb",
    "lateral-lattice",
    "lateral-honeycomb",
    "cubic",
    "tri-hexagon",
    "alignedrectilinear",
    "lightning",
    "3dhoneycomb",
    "adaptivecubic",
    "supportcubic",
];

/// The rules, for the settings a slice would be given (`settled`, the
/// printer's and the filaments' among them) in a project of `filaments`
/// filaments. `global` is the reference's `is_global_config`: the settings
/// of the whole print, not of one object, part or height range.
pub(super) fn toggles(settled: &Settings, filaments: usize, global: bool) -> Toggles {
    let mut complete = edge_config::reference_defaults().clone();
    complete.overlay(settled);
    let config = Config(&complete);
    let mut t = Toggles::default();

    let gcf_is_marlin_firmware = config.is("gcode_flavor", "marlin2");
    let gcf_is_klipper = config.is("gcode_flavor", "klipper");
    let semm = config.on("single_extruder_multi_material");
    // The reference asks the vendor of the printer selected
    // (`PresetBundle::is_bbl_vendor`); the printer's model says the same
    // for every profile it ships (WipeTowerEstimate.cpp
    // `resolve_wipe_tower_type`), and a project's own settings have it.
    let is_bbl_printer = config.text("printer_model").starts_with("Bambu Lab");

    let have_volumetric_extrusion_rate_slope =
        config.number("max_volumetric_extrusion_rate_slope") > 0.0;
    t.field("enable_arc_fitting", !have_volumetric_extrusion_rate_slope);
    t.line(
        "max_volumetric_extrusion_rate_slope_segment_length",
        have_volumetric_extrusion_rate_slope,
    );
    t.line(
        "extrusion_rate_smoothing_external_perimeter_only",
        have_volumetric_extrusion_rate_slope,
    );

    let have_perimeters = config.whole("wall_loops") > 0;
    t.fields(
        &[
            "extra_perimeters_on_overhangs",
            "ensure_vertical_shell_thickness",
            "detect_thin_wall",
            "detect_overhang_wall",
            "seam_position",
            "staggered_inner_seams",
            "wall_sequence",
            "outer_wall_line_width",
            "inner_wall_speed",
            "outer_wall_speed",
            "small_perimeter_speed",
            "small_perimeter_threshold",
        ],
        have_perimeters,
    );
    t.line("first_layer_infill_first", config.on("is_infill_first"));

    // Part joints only steer the Aligned family.
    t.field(
        "seam_prefer_part_joints",
        have_perimeters
            && config.among(
                "seam_position",
                &["aligned", "aligned_back", "left", "right", "aligned_front"],
            ),
    );

    let have_infill = config.number("sparse_infill_density") > 0.0;
    t.lines(
        &[
            "sparse_infill_pattern",
            "infill_combination",
            "fill_multiline",
            "infill_direction",
            "infill_complete_top",
            "minimum_sparse_infill_area",
            "infill_shift_step",
            "sparse_infill_rotate_template",
            "symmetric_infill_y_axis",
        ],
        have_infill,
    );

    let pattern = config.text("sparse_infill_pattern");
    {
        let have_infill_anchor = have_infill && !matches!(pattern, "concentric" | "spiralinset");
        t.line("infill_anchor", have_infill_anchor);
        t.line("infill_anchor_max", have_infill_anchor);
    }

    let have_combined_infill = config.on("infill_combination") && have_infill;
    t.line("infill_combination_max_layer_height", have_combined_infill);

    let have_multiline_infill_pattern = MULTILINE_INFILL.contains(&pattern);

    // PrintConfig.hpp `is_adaptive_infill_pattern`.
    let have_adaptive_infill_pattern = have_infill
        && config.number("sparse_infill_density") < 100.0
        && matches!(pattern, "gyroid" | "tpmsd" | "tpmsfk");
    t.line("adaptive_infill_mode", have_adaptive_infill_pattern);
    let have_adaptive_infill =
        have_adaptive_infill_pattern && !config.is("adaptive_infill_mode", "disabled");
    t.line("adaptive_infill_interior_density", have_adaptive_infill);
    t.line("adaptive_infill_gradient", have_adaptive_infill);

    // Sparse infill made denser under the top surfaces. PrintConfig.hpp
    // `supports_under_top_infill`: not with the patterns whose spacing is
    // one field for the object or their own.
    let can_reinforce = have_infill
        && config.number("sparse_infill_density") < 100.0
        && config.whole("top_shell_layers") > 0
        && config.number("top_surface_density") > 0.0
        && !matches!(
            pattern,
            "adaptivecubic" | "supportcubic" | "lightning" | "lockedzag"
        )
        && (!matches!(pattern, "gyroid" | "tpmsd" | "tpmsfk")
            || config.is("adaptive_infill_mode", "disabled"));
    t.field("under_top_infill_layers", can_reinforce);
    let reinforce = can_reinforce && config.whole("under_top_infill_layers") > 0;
    t.lines(
        &[
            "under_top_infill_density",
            "under_top_infill_scope",
            "under_top_infill_min_width",
        ],
        reinforce,
    );

    t.line(
        "gyroid_optimized",
        have_infill && pattern == "gyroid" && !have_adaptive_infill,
    );
    // PrintConfig.hpp `has_infill_strategy`: the patterns whose lines cross.
    t.line(
        "sparse_infill_strategy",
        have_infill
            && matches!(
                pattern,
                "grid"
                    | "triangles"
                    | "tri-hexagon"
                    | "cubic"
                    | "quartercubic"
                    | "adaptivecubic"
                    | "supportcubic"
            ),
    );
    // PrintConfig.hpp `is_smoothable_infill_pattern`: crossing lines are
    // straight and have no corner to round.
    let non_crossing = config.is("sparse_infill_strategy", "non_crossing");
    t.line(
        "sparse_infill_smooth_factor",
        matches!(
            pattern,
            "hilbertcurve"
                | "octagramspiral"
                | "lightning"
                | "honeycomb"
                | "3dhoneycomb"
                | "concentric"
                | "crosshatch"
        ) || (non_crossing
            && matches!(
                pattern,
                "grid" | "triangles" | "tri-hexagon" | "cubic" | "quartercubic"
            )),
    );

    if have_infill {
        t.field("fill_multiline", have_multiline_infill_pattern);
        let infill_anchor = pattern != "line";
        t.field("infill_anchor_max", infill_anchor);
        // Only allow configuration of open anchors if the anchoring is enabled.
        let has_infill_anchors = infill_anchor && config.number("infill_anchor_max") > 0.0;
        t.field("infill_anchor", has_infill_anchors);
    }

    let is_cross_zag = pattern == "crosszag";
    let is_locked_zig = pattern == "lockedzag";
    t.line(
        "infill_shift_step",
        have_infill && (is_cross_zag || is_locked_zig),
    );
    t.lines(
        &[
            "skeleton_infill_density",
            "skin_infill_density",
            "infill_lock_depth",
            "skin_infill_depth",
            "skin_infill_line_width",
            "skeleton_infill_line_width",
            "locked_skin_infill_pattern",
            "locked_skeleton_infill_pattern",
            "infill_instead_top_bottom_surfaces",
        ],
        is_locked_zig,
    );
    let is_zig_zag = pattern == "zigzag";
    t.line(
        "symmetric_infill_y_axis",
        have_infill && (is_zig_zag || is_cross_zag || is_locked_zig),
    );
    t.line(
        "infill_complete_top",
        have_infill && pattern == "3dhoneycomb",
    );

    let has_spiral_vase = config.on("spiral_mode");
    t.line("spiral_mode_smooth", has_spiral_vase);
    t.line(
        "spiral_mode_max_xy_smoothing",
        has_spiral_vase && config.on("spiral_mode_smooth"),
    );
    t.line("spiral_starting_flow_ratio", has_spiral_vase);
    t.line("spiral_finishing_flow_ratio", has_spiral_vase);
    let has_top_shell_layers = config.whole("top_shell_layers") > 0
        || (has_spiral_vase && config.whole("bottom_shell_layers") > 1);
    let has_top_shell = has_top_shell_layers && config.number("top_surface_density") > 0.0;
    let has_bottom_shell = config.whole("bottom_shell_layers") > 0;
    let has_solid_infill = has_top_shell_layers || has_bottom_shell;
    t.field("top_surface_pattern", has_top_shell);
    t.field("top_surface_filament", has_top_shell);
    t.field("bottom_surface_filament", has_bottom_shell);
    t.field("undertop_surface_pattern", has_top_shell_layers);
    t.line(
        "undertop_surface_pattern",
        config.number("top_surface_density") < 100.0 && config.whole("top_shell_layers") > 2,
    );
    t.field("bottom_surface_pattern", has_bottom_shell);
    t.field("top_surface_density", has_top_shell_layers);
    t.field(
        "resin_rim_layers",
        config.among(
            "resin_well_mode",
            &["lower_highest", "lower_backdrop", "lower_all"],
        ),
    );
    t.field("resin_rim_wall_loops", !config.is("resin_well_mode", "off"));
    t.field("bottom_surface_density", has_bottom_shell);
    t.field("top_layer_direction", has_top_shell);
    t.field("bottom_layer_direction", has_bottom_shell);

    t.line("top_surface_expansion", has_top_shell);
    t.line("top_surface_expansion_margin", has_top_shell);
    let has_top_surface_expansion = config.number("top_surface_expansion") > 0.0;
    t.field("top_surface_expansion_margin", has_top_surface_expansion);
    t.line("top_surface_expansion_direction", has_top_shell);
    t.field("top_surface_expansion_direction", has_top_surface_expansion);

    t.lines(
        &[
            "bottom_surface_expansion",
            "bottom_surface_expansion_margin",
            "bottom_surface_expansion_direction",
        ],
        has_bottom_shell,
    );
    t.fields(
        &[
            "bottom_surface_expansion_margin",
            "bottom_surface_expansion_direction",
        ],
        config.number("bottom_surface_expansion") > 0.0,
    );

    // Archimedean Chords and Octagram Spiral are the centred surface
    // patterns the pattern-centring and separated-infill features act on.
    let centred = |key: &str| config.among(key, &["archimedeanchords", "octagramspiral"]);
    let has_centered_surface = (has_top_shell && centred("top_surface_pattern"))
        || (has_bottom_shell && centred("bottom_surface_pattern"));
    t.line("center_of_surface_pattern", has_centered_surface);

    // PrintConfig.hpp `is_separable_infill_pattern`.
    t.line(
        "separated_infills",
        matches!(
            pattern,
            "monotonic"
                | "monotonicline"
                | "rectilinear"
                | "alignedrectilinear"
                | "zigzag"
                | "crosszag"
                | "lockedzag"
                | "line"
                | "grid"
                | "triangles"
                | "tri-hexagon"
                | "cubic"
                | "quartercubic"
                | "honeycomb"
                | "3dhoneycomb"
                | "lateral-honeycomb"
                | "lateral-lattice"
                | "crosshatch"
                | "tpmsd"
                | "tpmsfk"
                | "gyroid"
                | "hilbertcurve"
                | "archimedeanchords"
                | "octagramspiral"
        ),
    );

    // Fill order is only meaningful for the centre-based surface patterns.
    let centred_fill = |key: &str| {
        config.among(
            key,
            &[
                "concentric",
                "contourconcentric",
                "spiralinset",
                "archimedeanchords",
                "octagramspiral",
            ],
        )
    };
    t.line(
        "top_surface_fill_order",
        has_top_shell && centred_fill("top_surface_pattern"),
    );
    t.line(
        "bottom_surface_fill_order",
        has_bottom_shell && centred_fill("bottom_surface_pattern"),
    );
    // PrintConfig.hpp `is_global_fill_pattern`; Outward and Inward already
    // print in a single sweep.
    let can_fill_globally = |pattern: &str, order: &str| {
        config.among(
            pattern,
            &[
                "monotonicline",
                "rectilinear",
                "alignedrectilinear",
                "contourconcentric",
                "archimedeanchords",
                "octagramspiral",
            ],
        ) && (!centred_fill(pattern) || config.is(order, "default"))
    };
    t.line(
        "top_surface_global_fill",
        has_top_shell && can_fill_globally("top_surface_pattern", "top_surface_fill_order"),
    );
    t.line(
        "bottom_surface_global_fill",
        has_bottom_shell
            && can_fill_globally("bottom_surface_pattern", "bottom_surface_fill_order"),
    );
    // A bridge in loops has a direction to fill in; in lines, a sweep.
    // A ledge has the bridges' pattern where it has none of its own.
    let bridges = "bridge_pattern";
    let ledges = if config.is(bridges, "auto") || config.is("cantilever_bridge_pattern", "same") {
        bridges
    } else {
        "cantilever_bridge_pattern"
    };
    t.line("cantilever_bridge_pattern", !config.is(bridges, "auto"));
    t.line(
        "bridge_fill_order",
        centred_fill(bridges) || centred_fill(ledges),
    );
    t.line(
        "bridge_global_fill",
        config.among(bridges, &["auto", "rectilinear"]) || config.is(ledges, "rectilinear"),
    );
    let waves = |pattern: &str| config.among(pattern, &["auto", "wave", "wavezigzag"]);
    t.lines(
        &["wave_bridge_speed", "thick_wave_bridges"],
        waves(bridges) || waves(ledges),
    );

    t.fields(
        &[
            "infill_direction",
            "sparse_infill_line_width",
            "gap_fill_target",
            "filter_out_gap_fill",
            "infill_wall_overlap",
            "sparse_infill_speed",
            "bridge_speed",
            "internal_bridge_speed",
            "bridge_angle",
            "internal_bridge_angle",
            "relative_bridge_angle",
            "bridge_expansion_extra",
            "solid_infill_direction",
            "solid_infill_rotate_template",
            "internal_solid_infill_pattern",
            "solid_infill_filament",
        ],
        have_infill || has_solid_infill,
    );

    t.field(
        "top_shell_thickness",
        !has_spiral_vase && has_top_shell_layers,
    );
    t.field("bottom_shell_thickness", has_bottom_shell);

    t.field("wall_direction", !has_spiral_vase);

    // Gap fill is allowed between perimeter lines even with no infill.
    t.field("gap_infill_speed", have_perimeters);

    t.fields(
        &["top_surface_line_width", "top_surface_speed"],
        has_top_shell,
    );

    let have_default_acceleration = config.number("default_acceleration") > 0.0;
    t.fields(
        &[
            "outer_wall_acceleration",
            "inner_wall_acceleration",
            "initial_layer_acceleration",
            "first_layer_travel_acceleration",
            "top_surface_acceleration",
            "travel_acceleration",
            "bridge_acceleration",
            "overhang_ramp_acceleration",
            "sparse_infill_acceleration",
            "internal_solid_infill_acceleration",
        ],
        have_default_acceleration,
    );

    // Marlin 2 plans with the junction deviation once the printer's own
    // value is above zero: it replaces the jerk settings, which go away.
    let junction_deviation_enabled =
        gcf_is_marlin_firmware && config.number("machine_max_junction_deviation") > 0.0;
    t.line("default_junction_deviation", gcf_is_marlin_firmware);
    t.field("default_junction_deviation", junction_deviation_enabled);
    t.field("default_jerk", !junction_deviation_enabled);
    const JERK: [&str; 7] = [
        "outer_wall_jerk",
        "inner_wall_jerk",
        "initial_layer_jerk",
        "first_layer_travel_jerk",
        "top_surface_jerk",
        "travel_jerk",
        "infill_jerk",
    ];
    if junction_deviation_enabled {
        t.lines(&JERK, false);
    } else {
        let have_default_jerk = config.number("default_jerk") > 0.0;
        t.lines(&JERK, true);
        t.fields(&JERK, have_default_jerk);
    }

    let have_skirt = config.whole("skirt_loops") > 0;
    let shielded = config.is("draft_shield", "enabled");
    t.field("skirt_height", have_skirt && !shielded);
    t.line("single_loop_draft_shield", have_skirt);
    t.fields(
        &[
            "skirt_type",
            "min_skirt_length",
            "skirt_distance",
            "skirt_start_angle",
            "skirt_speed",
            "draft_shield",
        ],
        have_skirt,
    );

    let brim_type = config.text("brim_type");
    let have_brim = brim_type != "no_brim";
    t.field("brim_object_gap", have_brim);
    t.field("brim_use_efc_outline", have_brim);
    t.field("combine_brims", have_brim);
    let have_brim_width = have_brim && brim_type != "auto_brim" && brim_type != "painted";
    t.field("brim_width", have_brim_width);
    t.field("brim_flow_ratio", have_brim);
    t.field("brim_filament_id", have_brim);
    // wall_filament uses the same logic as in Print::extruders()
    t.field("wall_filament", have_perimeters || have_brim);
    t.field("outer_wall_filament", have_perimeters);

    let have_auto_brim_ear = brim_type == "brim_ears";
    let have_painted_brim_ear = brim_type == "painted";
    let brim_width = config.number("brim_width");
    // Automatic brim ear settings require a non-zero brim width.
    t.field("brim_ears_max_angle", brim_width > 0.0);
    t.field("brim_ears_detection_length", brim_width > 0.0);
    // Painted ears carry their own radius and do not depend on brim_width.
    t.field(
        "brim_ears_outer_only",
        have_painted_brim_ear || brim_width > 0.0,
    );
    t.line("brim_ears_max_angle", have_auto_brim_ear);
    t.line("brim_ears_detection_length", have_auto_brim_ear);
    t.line(
        "brim_ears_outer_only",
        have_auto_brim_ear || have_painted_brim_ear,
    );

    // Brim fins: a switch of their own, with any brim type or none, but
    // not on a raft; the webs need a gap to cross.
    {
        let fins = config.text("brim_fins");
        let on = fins != "off";
        t.field("brim_fins", config.whole("raft_layers") == 0);
        t.lines(
            &[
                "brim_fin_height",
                "brim_fin_gap",
                "brim_fin_web_gap",
                "brim_fin_web_width",
                "brim_fin_web_layout",
            ],
            on,
        );
        // Painted fins take each point's own radius and place.
        t.lines(
            &[
                "brim_fin_radius",
                "brim_fin_corner_angle",
                "brim_fin_corner_radius",
                "brim_fin_count",
            ],
            fins == "auto",
        );
        t.fields(
            &[
                "brim_fin_web_gap",
                "brim_fin_web_width",
                "brim_fin_web_layout",
                "brim_fin_web_offset",
            ],
            on && config.number("brim_fin_gap") > 0.0,
        );
        t.line(
            "brim_fin_web_offset",
            on && !config.is("brim_fin_web_layout", "corner"),
        );
    }

    // The elephant foot's layers show while its compensation or its
    // layers' density is in use.
    t.line(
        "elefant_foot_compensation_layers",
        config.number("elefant_foot_compensation") > 0.0
            || config.number("elefant_foot_layers_density") / 100.0 < 1.0,
    );

    let have_raft = config.whole("raft_layers") > 0;
    let have_support_material = config.on("enable_support") || have_raft;
    // Side stabilizers do not depend on "Enable support".
    let stab_mode = config.text("stabilizer_supports");
    let stab_on = stab_mode != "off";

    let support_type = config.text("support_type");
    let is_tree = matches!(support_type, "tree(auto)" | "tree(manual)");
    let is_auto = matches!(support_type, "normal(auto)" | "tree(auto)");
    let have_support_interface = config.whole("support_interface_top_layers") > 0
        || config.whole("support_interface_bottom_layers") > 0;
    let have_support_soluble =
        have_support_material && config.number("support_top_z_distance") == 0.0;
    let support_style = config.text("support_style");
    t.fields(
        &[
            "support_style",
            "support_base_pattern",
            "support_base_pattern_spacing",
            "support_expansion",
            "support_angle",
            "support_interface_pattern",
            "support_interface_top_layers",
            "support_interface_bottom_layers",
            "bridge_no_support",
            "max_bridge_length",
            "support_top_z_distance",
            "support_bottom_z_distance",
            "support_type",
            "support_on_build_plate_only",
            "support_critical_regions_only",
            "support_interface_not_for_body",
            "support_object_xy_distance",
            "support_object_first_layer_gap",
            "independent_support_layer_height",
            "top_z_overrides_xy_distance",
        ],
        have_support_material,
    );
    t.line("hollow_shell_thickness", config.on("hollow_interior"));
    t.field("stabilizer_supports", true);
    t.field(
        "support_object_xy_distance",
        have_support_material || stab_on,
    );
    {
        t.lines(
            &[
                "stabilizer_ring_spacing",
                "stabilizer_points_per_ring",
                "stabilizer_tip_gap",
                "stabilizer_max_island_width",
                "stabilizer_column_shape",
            ],
            stab_on,
        );
        // The Rib column shape builds ribs in place of struts and pillars.
        let shape = config.text("stabilizer_column_shape");
        let ribs = stab_on && shape == "rib";
        let struts = stab_on && shape != "rib";
        // Manual places struts at the painted points only.
        t.fields(
            &[
                "stabilizer_ring_spacing",
                "stabilizer_points_per_ring",
                "stabilizer_max_island_width",
            ],
            stab_on && stab_mode == "auto",
        );
        t.lines(
            &["stabilizer_rib_tine_spacing", "stabilizer_rib_grip_from"],
            ribs,
        );
        t.field(
            "stabilizer_rib_grip_from",
            ribs && config.number("stabilizer_rib_tine_spacing") > 0.0,
        );
        let bracing = struts && config.on("stabilizer_bracing");
        let columns = struts && shape != "round";
        let walls = struts && config.whole("stabilizer_wall_loops") > 0;
        t.lines(
            &[
                "stabilizer_tip_diameter",
                "stabilizer_pillar_diameter",
                "stabilizer_pillar_base_diameter",
                "stabilizer_bracing",
                "stabilizer_wall_loops",
            ],
            struts,
        );
        t.lines(
            &["stabilizer_brace_max_unbraced", "stabilizer_brace_max_span"],
            bracing || (stab_on && shape == "auto"),
        );
        t.lines(
            &["stabilizer_column_width", "stabilizer_column_length"],
            columns,
        );
        t.line("stabilizer_column_min_height", stab_on && shape == "auto");
        t.lines(
            &["stabilizer_infill_density", "stabilizer_infill_pattern"],
            walls,
        );
    }

    // Support fins and the walls under overhangs: a switch each, supports
    // on or off. They share the thickness, gap and tine settings.
    let fins_on = !config.is("support_fins", "off");
    let walls_on = !config.is("support_fin_walls", "off");
    t.fields(&["support_fins", "support_fin_walls"], true);
    t.lines(
        &[
            "support_fin_depth",
            "support_fin_height",
            "support_fin_spacing",
            "support_fin_lean_side_only",
        ],
        fins_on,
    );
    // Painted fins stand where they are painted.
    t.fields(
        &["support_fin_spacing", "support_fin_lean_side_only"],
        config.is("support_fins", "auto"),
    );
    t.line("support_fin_wall_spacing", walls_on);
    t.field("support_fin_wall_cutouts", walls_on);
    t.lines(
        &[
            "support_fin_thickness",
            "support_fin_gap",
            "support_fin_tine_spacing",
            "support_fin_tine_depth",
            "support_fin_tine_base_rows",
        ],
        fins_on || walls_on,
    );
    // Support anchors stand on the support.
    let supports = config.on("enable_support");
    t.field("support_anchors", supports);
    t.lines(
        &[
            "support_anchor_direction",
            "support_anchor_tip_diameter",
            "support_anchor_gap",
            "support_anchor_count",
            "support_anchor_spacing",
        ],
        supports && !config.is("support_anchors", "off"),
    );
    // The threshold is what the fin walls call an overhang, and what the
    // stabilizers and fins are shown against.
    let threshold_on = (have_support_material && is_auto) || stab_on || fins_on || walls_on;
    t.field("support_threshold_angle", threshold_on);
    t.field(
        "support_threshold_overlap",
        config.whole("support_threshold_angle") == 0 && threshold_on,
    );

    let support_is_tree = config.on("enable_support") && is_tree;
    // Organic is what "default" means.
    let support_is_normal_tree =
        support_is_tree && support_style != "organic" && support_style != "default";
    let support_is_organic = support_is_tree && !support_is_normal_tree;
    t.lines(
        &[
            "tree_support_branch_angle",
            "tree_support_branch_distance",
            "tree_support_branch_diameter",
        ],
        support_is_normal_tree,
    );
    t.lines(
        &["tree_support_auto_brim", "tree_support_brim_width"],
        support_is_normal_tree,
    );
    t.lines(
        &[
            "tree_support_branch_angle_organic",
            "tree_support_branch_distance_organic",
            "tree_support_branch_diameter_organic",
            "tree_support_angle_slow",
            "tree_support_tip_diameter",
            "tree_support_top_rate",
            "tree_support_branch_diameter_angle",
        ],
        support_is_organic,
    );
    t.field(
        "tree_support_brim_width",
        support_is_tree && !config.on("tree_support_auto_brim"),
    );
    // Tree supports use max_bridge_length instead of bridge_no_support.
    t.line("max_bridge_length", support_is_tree);
    t.line("bridge_no_support", !support_is_tree);
    t.line("support_critical_regions_only", is_auto && support_is_tree);

    t.fields(
        &[
            "support_interface_filament",
            "support_filament_matching",
            "support_interface_loop_pattern",
            "support_bottom_interface_spacing",
        ],
        have_support_material && have_support_interface,
    );
    // The dense layers' temperature needs a filament of their own.
    t.line(
        "support_interface_nozzle_temperature",
        config.whole("support_interface_filament") != 0,
    );
    t.field(
        "support_interface_nozzle_temperature",
        have_support_material && have_support_interface && !config.on("support_filament_matching"),
    );

    let can_over_support = have_support_material && config.number("support_top_z_distance") > 0.0;
    t.field("over_support_surfaces", can_over_support);
    t.fields(
        &["over_support_flow", "over_support_speed"],
        can_over_support && config.on("over_support_surfaces"),
    );

    let can_ironing_support =
        have_raft || (have_support_material && config.whole("support_interface_top_layers") > 0);
    t.field("support_ironing", can_ironing_support);
    let has_support_ironing = can_ironing_support && config.on("support_ironing");
    t.lines(
        &[
            "support_ironing_pattern",
            "support_ironing_flow",
            "support_ironing_spacing",
            "support_ironing_inset",
            "support_ironing_speed",
            "support_ironing_direction",
        ],
        has_support_ironing,
    );
    // A solid support interface is forced with support ironing.
    t.field(
        "support_interface_spacing",
        have_support_material && have_support_interface && !has_support_ironing,
    );

    let have_skirt_height = have_skirt && (config.whole("skirt_height") > 1 || !shielded);
    t.line(
        "support_speed",
        have_support_material || have_skirt_height || stab_on,
    );
    t.line(
        "support_interface_speed",
        have_support_material && have_support_interface,
    );
    // The interface temperature needs one interface filament, which the
    // matching of filaments picks wall by wall instead.
    t.line(
        "support_interface_nozzle_temperature",
        config.whole("support_interface_filament") != 0,
    );
    t.field(
        "support_interface_nozzle_temperature",
        have_support_material && have_support_interface && !config.on("support_filament_matching"),
    );
    t.lines(
        &[
            "small_support_perimeter_speed",
            "small_support_perimeter_threshold",
        ],
        have_support_material,
    );

    t.field(
        "inner_wall_line_width",
        have_perimeters || have_skirt || have_brim,
    );
    t.field(
        "support_filament",
        have_support_material || have_skirt || stab_on,
    );

    t.line("raft_contact_distance", have_raft && !have_support_soluble);
    t.line("raft_expansion", have_raft);
    // Slim, Strong and Hybrid trees size their raft by the first layer's
    // expansion only.
    t.field(
        "raft_expansion",
        !(is_tree && matches!(support_style, "tree_slim" | "tree_strong" | "tree_hybrid")),
    );
    t.field("raft_first_layer_density", have_support_material);
    t.field(
        "raft_first_layer_expansion",
        have_support_material
            && ((!support_is_normal_tree || support_style == "tree_hybrid") || have_raft),
    );

    let has_ironing = !config.is("ironing_type", "no ironing");
    t.lines(
        &[
            "ironing_pattern",
            "ironing_flow",
            "ironing_spacing",
            "ironing_angle",
            "ironing_inset",
            "ironing_angle_fixed",
        ],
        has_ironing,
    );
    t.line("ironing_speed", has_ironing || has_support_ironing);
    t.field("ironing_filament", has_ironing);

    // The detail settings only matter once Z contouring is on.
    let has_zaa = config.on("zaa_enabled");
    t.lines(
        &[
            "zaa_minimize_perimeter_height",
            "zaa_min_z",
            "zaa_dont_alternate_fill_direction",
            "zaa_speed_scaling",
            "zaa_max_segment_rate",
        ],
        has_zaa,
    );

    // The developer lines among them show in Develop mode only, which the
    // page sees to by their mode.
    t.lines(
        &[
            "curved_tops_layers",
            "curved_tops_max_angle",
            "curved_tops_nozzle_tolerance",
            "curved_tops_pattern",
            "curved_tops_dev_angle_ceiling",
            "curved_tops_dev_head_lowest_part",
            "curved_tops_dev_clearance_margin",
            "curved_tops_dev_flank_margin",
            "curved_tops_dev_land_tolerance",
            "curved_tops_dev_reach_margin",
            "curved_tops_dev_speed_cap",
            "curved_tops_dev_wipe_speed_cap",
            "curved_tops_dev_safe_lift",
            "curved_tops_dev_contact_warning_only",
            "curved_tops_dev_allow_multiple_objects",
            "curved_tops_dev_allow_by_object",
            "curved_tops_dev_allow_multi_filament",
            "curved_tops_dev_allow_supports_in_reach",
            "curved_tops_dev_allow_material_beside",
            "curved_tops_dev_allow_z_contouring",
            "curved_tops_dev_allow_raft",
            "curved_tops_dev_allow_variable_layer_height",
            "curved_tops_dev_allow_tall_skirt",
            "curved_tops_dev_allow_unverified_head",
            "curved_tops_dev_nozzle_tolerance_unrecorded",
        ],
        config.on("curved_tops_enabled"),
    );

    let have_sequential_printing = config.is("print_sequence", "by object");
    t.field("print_order", !have_sequential_printing);

    t.field("single_extruder_multi_material", !is_bbl_printer);

    // Ooze prevention never acts with one extruder for every filament or on
    // a Bambu Lab printer; ticked already, it can still be turned off.
    let have_ooze_prevention = config.on("ooze_prevention");
    t.field(
        "ooze_prevention",
        have_ooze_prevention || (!semm && !is_bbl_printer),
    );
    t.line("standby_temperature_delta", have_ooze_prevention);
    t.line("preheat_time", have_ooze_prevention);
    t.line(
        "preheat_steps",
        have_ooze_prevention && config.whole("preheat_steps") > 0,
    );

    let have_prime_tower = config.on("enable_prime_tower");
    // The options of the second tower generator follow the printer's
    // tower type; a Bambu Lab printer is always on the first.
    let supports_wipe_tower_2 = !is_bbl_printer && !config.is("wipe_tower_type", "type1");
    t.lines(
        &[
            "prime_tower_width",
            "prime_tower_brim_width",
            "prime_tower_per_object",
        ],
        have_prime_tower,
    );
    // An object's own way out of the towers belongs to its settings only.
    t.line(
        "object_prime_tower",
        !global && have_prime_tower && config.on("prime_tower_per_object"),
    );
    // The chute flush on the first tower; PrintConfig.cpp
    // `flush_into_prime_tower_supported` names the printers that can.
    t.line("flush_into_prime_tower", have_prime_tower && is_bbl_printer);
    t.field(
        "flush_into_prime_tower",
        have_prime_tower
            && config.among(
                "printer_model",
                &[
                    "Bambu Lab X1",
                    "Bambu Lab X1 Carbon",
                    "Bambu Lab X1E",
                    "Bambu Lab P1P",
                    "Bambu Lab P1S",
                    "Bambu Lab A1",
                    "Bambu Lab A1 mini",
                    "Bambu Lab H2S",
                ],
            ),
    );

    // Dual-extruder Bambu machines only
    // (`DynamicPrintConfig::support_different_extruders`).
    {
        let nozzles = complete.texts("nozzle_diameter").map_or(0, <[String]>::len);
        let mut variants: Vec<&str> = complete
            .texts("extruder_variant_list")
            .unwrap_or_default()
            .iter()
            .take(nozzles)
            .flat_map(|list| list.split(','))
            .filter(|variant| !variant.is_empty())
            .collect();
        variants.sort_unstable();
        variants.dedup();
        let is_grouping_machine = variants.len() > 1 && nozzles <= 2;
        t.line("preload_all_filaments", is_grouping_machine);
        t.field(
            "preload_all_filaments",
            is_grouping_machine && have_prime_tower,
        );
    }

    // "Filament for Features": shown whenever the project has more than
    // one filament, on every printer.
    let have_multiple_filaments = filaments > 1;
    t.lines(
        &[
            "wall_filament",
            "outer_wall_filament",
            "sparse_infill_filament",
            "solid_infill_filament",
            "top_surface_filament",
            "bottom_surface_filament",
            "ironing_filament",
            "brim_filament_id",
            "wipe_tower_filament",
        ],
        have_multiple_filaments,
    );

    let purge_in_primetower = config.on("purge_in_prime_tower");

    t.lines(
        &[
            "wipe_tower_max_purge_speed",
            "wipe_tower_wall_type",
            "wipe_tower_extra_rib_length",
            "wipe_tower_rib_width",
            "wipe_tower_fillet_wall",
        ],
        have_prime_tower,
    );
    t.lines(
        &[
            "wipe_tower_cone_angle",
            "wipe_tower_extra_spacing",
            "wipe_tower_bridging",
            "wipe_tower_extra_flow",
            "wipe_tower_material_blocks",
        ],
        have_prime_tower && supports_wipe_tower_2,
    );
    t.lines(
        &[
            "prime_tower_acceleration",
            "prime_tower_line_width",
            "prime_tower_infill_gap",
            "prime_tower_enable_framework",
            "prime_tower_flat_ironing",
            "prime_tower_line_ironing",
            "prime_tower_ironing_speed",
            "prime_tower_side_scrape",
        ],
        have_prime_tower && !supports_wipe_tower_2,
    );
    // Flat ironing irons the start of a purge behind its wall gap.
    t.field(
        "prime_tower_flat_ironing",
        have_prime_tower && config.on("wipe_tower_wall_gap"),
    );
    t.lines(
        &[
            "prime_tower_side_scrape_face",
            "prime_tower_side_scrape_length",
            "prime_tower_side_scrape_height",
            "prime_tower_side_scrape_speed",
            "prime_tower_side_scrape_wall_gap",
            "prime_tower_side_scrape_point_spacing",
            "prime_tower_side_scrape_along_length",
        ],
        have_prime_tower && !supports_wipe_tower_2 && config.on("prime_tower_side_scrape"),
    );
    let hotend_as_extruder = config.on("handle_hotend_as_extruder");
    t.lines(
        &[
            "prime_tower_feedrate_factor",
            "prime_tower_tail_speed_factor",
            "prime_tower_tail_slowdown_volume",
        ],
        have_prime_tower && !supports_wipe_tower_2 && hotend_as_extruder,
    );
    t.lines(
        &["prime_tower_wipe_speed", "prime_tower_wipe_distance"],
        have_prime_tower,
    );
    t.line("wipe_tower_rotation_angle", have_prime_tower);
    t.field(
        "wipe_tower_rotation_angle",
        have_prime_tower && supports_wipe_tower_2,
    );

    t.line("wipe_tower_no_sparse_layers", have_prime_tower);
    t.line(
        "wipe_tower_sparse_layers_combination",
        have_prime_tower && !config.on("wipe_tower_no_sparse_layers"),
    );

    t.lines(
        &[
            "wipe_tower_interface_temp",
            "wipe_tower_interface_run_in",
            "wipe_tower_interface_extra_prime",
            "wipe_tower_interface_trigger",
        ],
        have_prime_tower,
    );
    t.field(
        "wipe_tower_interface_run_in",
        have_prime_tower && config.on("wipe_tower_wall_gap"),
    );
    // Bambu Studio's interface features, on the first tower of a printer
    // with several extruders (WipeTowerInterface.cpp
    // `bambu_features_supported`), take the place of the options below.
    let bbs_interface_supported = have_prime_tower
        && !supports_wipe_tower_2
        && (hotend_as_extruder || complete.texts("nozzle_diameter").map_or(0, <[String]>::len) > 1);
    t.line("enable_tower_interface_features", bbs_interface_supported);
    let bbs_interface = bbs_interface_supported && config.on("enable_tower_interface_features");
    t.fields(
        &[
            "wipe_tower_interface_temp",
            "wipe_tower_interface_extra_prime",
        ],
        have_prime_tower && !bbs_interface,
    );
    let run_in_on = have_prime_tower
        && config.on("wipe_tower_wall_gap")
        && config.on("wipe_tower_interface_run_in");
    t.line(
        "wipe_tower_run_in_trigger",
        have_prime_tower && !supports_wipe_tower_2,
    );
    t.field("wipe_tower_run_in_trigger", run_in_on);
    let run_in_at_interfaces =
        run_in_on && (supports_wipe_tower_2 || config.is("wipe_tower_run_in_trigger", "interface"));
    let have_tower_interface = config.on("wipe_tower_interface_temp")
        || run_in_at_interfaces
        || config.on("wipe_tower_interface_extra_prime");
    t.field(
        "wipe_tower_interface_trigger",
        have_prime_tower && !bbs_interface && have_tower_interface,
    );
    // Only where an interface heats the nozzle up.
    t.line(
        "enable_tower_interface_cooldown_during_tower",
        have_prime_tower,
    );
    t.field(
        "enable_tower_interface_cooldown_during_tower",
        have_prime_tower && (bbs_interface || config.on("wipe_tower_interface_temp")),
    );

    let local_z_dithering_enabled = config.on("dithering_local_z_mode");
    t.line("dithering_local_z_whole_objects", local_z_dithering_enabled);
    t.line("dithering_local_z_infill", local_z_dithering_enabled);
    t.line(
        "dithering_local_z_direct_multicolor",
        local_z_dithering_enabled,
    );

    let wall_type = config.text("wipe_tower_wall_type");
    t.line(
        "wipe_tower_cone_angle",
        have_prime_tower && supports_wipe_tower_2 && wall_type == "cone",
    );
    t.line(
        "wipe_tower_extra_rib_length",
        have_prime_tower && wall_type == "rib",
    );
    t.line(
        "wipe_tower_rib_width",
        have_prime_tower && wall_type == "rib",
    );
    t.line(
        "wipe_tower_fillet_wall",
        have_prime_tower && wall_type == "rib",
    );

    t.field("prime_tower_width", have_prime_tower && wall_type != "rib");

    t.line(
        "single_extruder_multi_material_priming",
        !semm && have_prime_tower && supports_wipe_tower_2,
    );
    t.line("wipe_tower_stagger_toolchange_start", have_prime_tower);

    let use_cyclic_ordering = config.is("toolchange_ordering", "cyclic");
    t.line("toolchange_cyclic_order", use_cyclic_ordering);
    t.line("toolchange_cyclic_first_layer", use_cyclic_ordering);

    // A tool changer that primes in the infill (and support) without a tower.
    let primes_in_model = !have_prime_tower
        && !semm
        && have_multiple_filaments
        && config.on("toolchange_prime_in_model");
    t.line(
        "prime_volume",
        (have_prime_tower && (!purge_in_primetower || !semm)) || primes_in_model,
    );
    // A Bambu Lab tower primes `filament_prime_volume` instead.
    t.field(
        "prime_volume",
        (have_prime_tower && !is_bbl_printer) || primes_in_model,
    );
    t.line("prime_volume_mode", is_bbl_printer);

    t.field("flush_into_infill", have_prime_tower || primes_in_model);
    // Without a tower the infill's switch turns the priming on, and the
    // support's only adds to it.
    let into_infill = config.on("flush_into_infill");
    t.field(
        "flush_into_support",
        have_prime_tower || (primes_in_model && into_infill),
    );
    t.field("flush_into_objects", have_prime_tower);
    // Protecting light walls is of what is flushed into the infill.
    let protects = config.on("flush_light_wall_protection");
    let can_protect = into_infill
        && (primes_in_model
            || (have_prime_tower
                && have_multiple_filaments
                && (!supports_wipe_tower_2 || (purge_in_primetower && semm))));
    t.field("flush_light_wall_protection", can_protect);
    for key in ["flush_light_wall_depth", "flush_light_wall_brightness"] {
        t.line(key, protects);
        t.field(key, protects && can_protect);
    }

    let have_avoid_crossing_perimeters = config.on("reduce_crossing_wall");
    t.line("max_travel_detour_distance", have_avoid_crossing_perimeters);

    let has_overhang_speed = config.on("enable_overhang_speed");
    t.lines(
        &[
            "overhang_1_4_speed",
            "overhang_2_4_speed",
            "overhang_3_4_speed",
            "overhang_4_4_speed",
            "overhang_totally_speed",
        ],
        has_overhang_speed,
    );
    t.line("slowdown_for_curled_perimeters", has_overhang_speed);
    t.lines(
        &[
            "slowdown_start_height",
            "slowdown_start_speed",
            "slowdown_start_acc",
            "slowdown_end_height",
            "slowdown_end_speed",
            "slowdown_end_acc",
        ],
        config.on("enable_height_slowdown"),
    );
    t.line("overhang_shadow_inner_wall", has_overhang_speed);
    let has_overhang_shadow = has_overhang_speed && config.on("overhang_shadow_inner_wall");
    t.line("overhang_shadow_speed_ratio", has_overhang_shadow);
    t.line("overhang_shadow_distance", has_overhang_shadow);

    // Consistent layer time: its fields show while it is on; the target's
    // share and time budget act with the automatic target (0), the tower's
    // with the tower, the retraction with a wait.
    {
        let on = config.on("consistent_layer_time");
        let automatic = on && config.number("consistent_layer_time_target") <= 0.0;
        t.lines(
            &[
                "consistent_layer_time_target",
                "consistent_layer_time_auto_percentile",
                "consistent_layer_time_max_time_increase",
                "consistent_layer_time_tolerance",
                "consistent_layer_time_start_layer",
                "consistent_layer_time_max_speedup",
                "consistent_layer_time_max_slowdown",
                "consistent_layer_time_infill_lines_max",
                "consistent_layer_time_infill_density_max",
                "consistent_layer_time_wait",
                "consistent_layer_time_wait_retract",
                "consistent_layer_time_dip",
                "consistent_layer_time_dip_min_wait",
                "consistent_layer_time_tower",
                "consistent_layer_time_tower_loops",
                "consistent_layer_time_tower_min_speed",
            ],
            on,
        );
        t.fields(
            &[
                "consistent_layer_time_tower_loops",
                "consistent_layer_time_tower_min_speed",
            ],
            on && config.on("consistent_layer_time_tower"),
        );
        t.fields(
            &[
                "consistent_layer_time_auto_percentile",
                "consistent_layer_time_max_time_increase",
            ],
            automatic,
        );
        t.field(
            "consistent_layer_time_wait_retract",
            on && !config.is("consistent_layer_time_wait", "off"),
        );
        // The nozzle cooled in a wait over the tower: not on a Bambu Lab
        // printer, and only where both of the hotend's rates are known.
        let rate = |key: &str| {
            let first = config.text(key);
            let first = first.split(',').next().unwrap_or("").trim();
            first.parse::<f64>().is_ok_and(|rate| rate > 0.0)
        };
        let dip = on
            && !is_bbl_printer
            && rate("hotend_cooling_rate")
            && rate("hotend_heating_rate")
            && !config.is("consistent_layer_time_wait", "off")
            && config.on("consistent_layer_time_tower");
        t.field("consistent_layer_time_dip", dip);
        t.field(
            "consistent_layer_time_dip_min_wait",
            dip && config.number("consistent_layer_time_dip") > 0.0,
        );
        // It takes the place of the layer time speed smoothing, but does
        // nothing in spiral vase or printing by object. (The reference's
        // Low RAM mode, which this app has not, is left out.)
        t.fields(
            &[
                "layer_time_speed_smoothing",
                "layer_time_speed_max_variation",
                "layer_time_speed_max_speedup",
                "layer_time_speed_max_slowdown",
                "layer_time_speed_max_time_increase",
                "layer_time_speed_slowdown_scope",
            ],
            !on || has_spiral_vase || have_sequential_printing,
        );
    }

    // Layer-time speed smoothing: the speed-up fields for the speed-up
    // modes, the slow-down fields for "Slow down".
    {
        let mode = config.text("layer_time_speed_smoothing");
        let speed_up = matches!(mode, "speed_up_exclude_outer" | "speed_up_all");
        let slow_down = mode == "slow_down";
        t.line("layer_time_speed_max_variation", speed_up || slow_down);
        t.line("layer_time_speed_max_speedup", speed_up);
        t.line("layer_time_speed_max_slowdown", slow_down);
        t.line("layer_time_speed_max_time_increase", slow_down);
        t.line("layer_time_speed_slowdown_scope", slow_down);
    }

    // Flushing into objects is set object by object.
    t.line("flush_into_objects", !global);

    // An object's own filament values: for the plate they are every
    // filament's (Tab.cpp `TabPrint::build`), and those that cannot act
    // are greyed out. With firmware retraction the printer has the length
    // and the speeds.
    t.line("obj_override_filament", !global);
    t.fields(
        &[
            "obj_retraction_length",
            "obj_retraction_speed",
            "obj_deretraction_speed",
        ],
        !config.on("use_firmware_retraction"),
    );
    t.fields(
        &["obj_wipe_distance", "obj_retract_before_wipe"],
        !config.is("obj_wipe", "off"),
    );
    t.fields(
        &[
            "obj_z_hop_types",
            "obj_retract_lift_above",
            "obj_retract_lift_below",
        ],
        config.number("obj_z_hop") != 0.0,
    );

    t.line(
        "support_interface_not_for_body",
        config.whole("support_interface_filament") != 0 && config.whole("support_filament") == 0,
    );

    // The interface interlock needs an interface filament that is not
    // the support's own.
    {
        let iface_filament = config.whole("support_interface_filament");
        let separate_iface =
            iface_filament != 0 && iface_filament != config.whole("support_filament");
        let interlock_visible = separate_iface && have_support_interface;
        t.line("support_interface_interlock", interlock_visible);
        let interlock_on = interlock_visible && config.on("support_interface_interlock");
        t.line("support_interface_interlock_layers", interlock_on);
        t.line("support_interface_interlock_beam_lines", interlock_on);
        // With filament matching on it stays: turning either on asks which
        // to keep (`needs.rs`).
        let interlock_editable = have_support_material;
        t.fields(
            &[
                "support_interface_interlock",
                "support_interface_interlock_layers",
                "support_interface_interlock_beam_lines",
            ],
            interlock_editable,
        );
    }

    // The fuzzy skin rows show unless fuzzy skin is "Disabled"; "None"
    // keeps them, for what is painted on.
    let has_fuzzy_skin = !config.is("fuzzy_skin", "disabled_fuzzy");
    t.lines(
        &[
            "fuzzy_skin_mode",
            "fuzzy_skin_noise_type",
            "fuzzy_skin_point_distance",
            "fuzzy_skin_thickness",
            "fuzzy_skin_first_layer",
        ],
        has_fuzzy_skin,
    );
    let noise = config.text("fuzzy_skin_noise_type");
    let is_ripple = noise == "ripple";
    t.line(
        "fuzzy_skin_scale",
        noise != "classic" && !is_ripple && has_fuzzy_skin,
    );
    t.line(
        "fuzzy_skin_octaves",
        noise != "classic" && noise != "voronoi" && !is_ripple && has_fuzzy_skin,
    );
    t.line(
        "fuzzy_skin_persistence",
        matches!(noise, "perlin" | "billow") && !is_ripple && has_fuzzy_skin,
    );
    t.line("fuzzy_skin_ripples_per_layer", is_ripple && has_fuzzy_skin);
    t.line("fuzzy_skin_ripple_offset", is_ripple && has_fuzzy_skin);
    t.line(
        "fuzzy_skin_layers_between_ripple_offset",
        is_ripple && has_fuzzy_skin,
    );
    t.line(
        "fuzzy_skin_skip_overhangs",
        config.on("detect_overhang_wall") && has_fuzzy_skin,
    );

    let have_arachne = config.is("wall_generator", "arachne");
    t.lines(
        &[
            "wall_transition_length",
            "wall_transition_filter_deviation",
            "wall_transition_angle",
            "min_feature_size",
            "min_length_factor",
            "min_bead_width",
            "wall_distribution_count",
            "initial_layer_min_bead_width",
            "wall_maximum_resolution",
            "wall_maximum_deviation",
            "min_odd_wall_line_width",
            "min_even_wall_line_width",
            "thin_feature_line_width",
            "thin_feature_min_size",
        ],
        have_arachne,
    );
    t.field("detect_thin_wall", !have_arachne);
    // Fine detail works with both generators; its floors are Arachne's.
    t.fields(
        &[
            "thin_feature_line_width",
            "thin_feature_min_size",
            "fine_detail_speed",
        ],
        !config.is("fine_detail", "off"),
    );

    t.field("wipe_speed", !config.on("role_based_wipe_speed"));

    t.line("wipe_inward_distance", config.on("wipe_inward"));

    t.lines(
        &["accel_to_decel_enable", "accel_to_decel_factor"],
        gcf_is_klipper,
    );
    if gcf_is_klipper {
        t.field("accel_to_decel_factor", config.on("accel_to_decel_enable"));
    }

    // Only Klipper's EXCLUDE_OBJECT_DEFINE carries the outline.
    t.line(
        "exclude_object_tolerance",
        gcf_is_klipper && config.on("exclude_object"),
    );

    let have_make_overhang_printable = config.on("make_overhang_printable");
    t.line(
        "make_overhang_printable_angle",
        have_make_overhang_printable,
    );
    t.line(
        "make_overhang_printable_hole_size",
        have_make_overhang_printable,
    );

    // The one-wall options act on top and bottom surfaces, which exist
    // only with a shell.
    t.line("only_one_wall_first_layer", has_bottom_shell);
    t.line("only_one_wall_bottom", has_bottom_shell);
    t.line("only_one_wall_top", has_top_shell_layers);
    t.line(
        "min_width_top_surface",
        (has_top_shell_layers && config.on("only_one_wall_top"))
            || (has_bottom_shell && config.on("only_one_wall_bottom"))
            || (config.number("min_length_factor") > 0.5 && have_arachne),
    );

    t.lines(
        &[
            "hole_to_polyhole_threshold",
            "hole_to_polyhole_twisted",
            "hole_to_polyhole_max_edges",
        ],
        config.on("hole_to_polyhole"),
    );

    {
        let circle_compensation = config.on("enable_circle_compensation");
        t.field("xy_hole_compensation", !circle_compensation);
        t.field("xy_contour_compensation", !circle_compensation);
        t.line("circle_compensation_manual_offset", circle_compensation);
        t.line("apply_scarf_seam_on_circles", circle_compensation);
    }

    let has_detect_overhang_wall = config.on("detect_overhang_wall");
    t.line("unsupported_wall_last", has_detect_overhang_wall);
    let has_overhang_reverse = config.on("overhang_reverse");
    let force_wall_direction = !config.is("wall_direction", "auto");
    let allow_overhang_reverse = !has_spiral_vase && !force_wall_direction;
    t.line("overhang_reverse", allow_overhang_reverse);
    t.line(
        "overhang_reverse_internal_only",
        allow_overhang_reverse && has_overhang_reverse,
    );
    let has_overhang_reverse_internal_only = config.on("overhang_reverse_internal_only");
    t.line(
        "overhang_reverse_threshold",
        has_detect_overhang_wall
            && allow_overhang_reverse
            && has_overhang_reverse
            && !has_overhang_reverse_internal_only,
    );
    t.line("timelapse_type", is_bbl_printer);

    t.line(
        "small_area_infill_flow_compensation_model",
        config.on("small_area_infill_flow_compensation"),
    );

    t.field("seam_slope_type", !has_spiral_vase);
    let has_seam_slope = !has_spiral_vase && !config.is("seam_slope_type", "none");
    t.lines(
        &[
            "seam_slope_conditional",
            "seam_slope_start_height",
            "seam_slope_entire_loop",
            "seam_slope_min_length",
            "seam_slope_steps",
            "seam_slope_inner_walls",
            "scarf_joint_speed",
            "scarf_joint_flow_ratio",
        ],
        has_seam_slope,
    );
    t.field(
        "seam_slope_min_length",
        !config.on("seam_slope_entire_loop"),
    );
    let conditional = has_seam_slope && config.on("seam_slope_conditional");
    t.line("scarf_angle_threshold", conditional);
    t.line("scarf_overhang_threshold", conditional);

    // The walls and millimetres of a paint depth are for their own mode.
    let paint_depth_mode = config.text("paint_depth_mode");
    t.line("paint_depth_walls", paint_depth_mode == "walls");
    t.line("paint_depth_mm", paint_depth_mode == "millimeters");
    t.line("paint_infill_override", paint_depth_mode != "unlimited");
    t.line(
        "paint_depth_solid_interfaces",
        paint_depth_mode != "unlimited",
    );

    let use_beam_interlocking = config.on("interlocking_beam");
    t.line(
        "mmu_segmented_region_interlocking_depth",
        !use_beam_interlocking,
    );
    t.lines(
        &[
            "interlocking_beam_width",
            "interlocking_orientation",
            "interlocking_beam_layer_count",
            "interlocking_depth",
            "interlocking_boundary_avoidance",
        ],
        use_beam_interlocking,
    );

    t.lines(
        &["lateral_lattice_angle_1", "lateral_lattice_angle_2"],
        pattern == "lateral-lattice",
    );

    // Adaptive Cubic and Support Cubic do not take an infill rotation.
    let fill_adaptive = matches!(pattern, "adaptivecubic" | "supportcubic");
    t.field("sparse_infill_rotate_template", !fill_adaptive);
    t.field(
        "infill_direction",
        config.text("sparse_infill_rotate_template").is_empty() && !fill_adaptive,
    );
    t.field(
        "solid_infill_direction",
        config.text("solid_infill_rotate_template").is_empty(),
    );

    t.line("infill_overhang_angle", pattern == "lateral-honeycomb");

    t.lines(
        &[
            "lightning_overhang_angle",
            "lightning_prune_angle",
            "lightning_straightening_angle",
        ],
        pattern == "lightning" && have_infill,
    );
    t
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// Every option functions of Tab.cpp show, hide or grey has its rule in
    /// `ruled`, but for `besides`, so that a move of the pin cannot leave
    /// one out. An extruder's own is looked for as the first one's.
    pub(in crate::api::settings) fn ruled_as_in_tab_cpp(
        functions: &[&str],
        ruled: &Toggles,
        besides: &[&str],
    ) {
        let has = |key: &str| {
            let first = format!("{key}#0");
            [key, &first].iter().any(|key| {
                besides.contains(key)
                    || ruled.line.contains_key(*key)
                    || ruled.field.contains_key(*key)
            })
        };
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../reference/EdgeSlicer/src/slic3r/GUI/Tab.cpp"
        );
        let Ok(source) = std::fs::read_to_string(path) else {
            eprintln!("no reference checkout; skipped");
            return;
        };
        // Windows may have it with line ends of its own.
        let source = source.replace("\r\n", "\n");
        for function in functions {
            let start = source.find(function).expect(function);
            let end = start + source[start..].find("\n}\n").unwrap();
            let body: String = source[start..end]
                .lines()
                .map(|line| line.split("//").next().unwrap_or("").to_owned() + "\n")
                .collect();
            let first = |at: usize| body[at..].split('"').nth(1).unwrap_or("").to_owned();
            let mut keys: Vec<String> = Vec::new();
            for call in ["toggle_line(\"", "toggle_option(\""] {
                keys.extend(body.match_indices(call).map(|(at, _)| first(at)));
            }
            // The lists a loop goes through, straight or by a name.
            let lists = [
                "for (auto el : {",
                "for (const char *opt_key : {",
                "for (auto is : {",
            ];
            let named = [
                "for (const std::string opt_key : {",
                "vec = {",
                "opt_keys = {",
            ];
            for list in lists.iter().chain(&named) {
                for (at, _) in body.match_indices(list) {
                    let close = at + body[at..].find('}').unwrap();
                    let words = body[at..close].split('"').skip(1).step_by(2);
                    keys.extend(words.map(str::to_owned));
                }
            }
            assert!(keys.len() > 10, "{function}: {} keys", keys.len());
            let missing: Vec<&String> = (keys.iter())
                .filter(|key| !has(key.split('#').next().unwrap_or(key)))
                .collect();
            assert!(missing.is_empty(), "{function}: no rule for {missing:?}");
        }
    }

    fn with(json: &str) -> Toggles {
        toggles(&Settings::from_json(json).unwrap(), 1, true)
    }

    #[test]
    fn the_dense_layers_temperature_needs_a_filament_of_their_own() {
        let key = "support_interface_nozzle_temperature";
        assert!(with(r#"{"enable_support": "1"}"#).hidden(key));
        let own = with(r#"{"enable_support": "1", "support_interface_filament": "2"}"#);
        assert!(!own.hidden(key) && !own.off(key));
        assert!(with(r#"{"support_interface_filament": "2"}"#).off(key));
        let matching = r#"{"enable_support": "1", "support_interface_filament": "2",
            "support_filament_matching": "1"}"#;
        assert!(with(matching).off(key));
    }

    #[test]
    fn a_dependent_option_follows_the_one_it_depends_on() {
        // The reference's defaults: no scarf seam, no ironing, Arachne
        // walls, walls and shells there.
        let plain = with("{}");
        for hidden in [
            "seam_slope_conditional",
            "seam_slope_steps",
            "scarf_angle_threshold",
            "ironing_flow",
            "ironing_pattern",
            "zaa_min_z",
            "make_overhang_printable_angle",
            "hole_to_polyhole_threshold",
            "wipe_inward_distance",
            "max_travel_detour_distance",
            "small_area_infill_flow_compensation_model",
            "circle_compensation_manual_offset",
        ] {
            assert!(plain.hidden(hidden), "{hidden} is shown");
        }
        for shown in [
            "wall_transition_angle",
            "min_bead_width",
            "only_one_wall_top",
            "seam_slope_type",
            "layer_height",
        ] {
            assert!(!plain.hidden(shown), "{shown} is hidden");
            assert!(!plain.off(shown), "{shown} is off");
        }
        // Arachne has no use for thin wall detection.
        assert!(plain.off("detect_thin_wall"));

        let scarf = with(
            r#"{"seam_slope_type": "all", "seam_slope_conditional": "1", "seam_slope_entire_loop": "1"}"#,
        );
        for shown in [
            "seam_slope_conditional",
            "seam_slope_steps",
            "scarf_angle_threshold",
            "scarf_overhang_threshold",
            "scarf_joint_speed",
        ] {
            assert!(!scarf.hidden(shown), "{shown} is hidden");
        }
        // A scarf over the whole loop has no least length.
        assert!(scarf.off("seam_slope_min_length"));

        let classic = with(r#"{"wall_generator": "classic", "ironing_type": "top"}"#);
        assert!(classic.hidden("wall_transition_angle") && classic.hidden("min_bead_width"));
        assert!(!classic.off("detect_thin_wall"));
        assert!(!classic.hidden("ironing_flow") && !classic.hidden("ironing_angle_fixed"));
    }

    #[test]
    fn nothing_to_act_on_greys_an_option_out() {
        let no_walls = with(r#"{"wall_loops": "0"}"#);
        for off in [
            "seam_position",
            "wall_sequence",
            "outer_wall_line_width",
            "detect_overhang_wall",
            "seam_prefer_part_joints",
        ] {
            assert!(no_walls.off(off), "{off} can be set");
        }
        let no_shells = with(r#"{"top_shell_layers": "0", "bottom_shell_layers": "0"}"#);
        assert!(no_shells.hidden("only_one_wall_top"));
        assert!(no_shells.hidden("only_one_wall_first_layer"));
        assert!(no_shells.off("top_surface_line_width"));
        assert!(no_shells.off("top_surface_filament") && no_shells.off("bottom_surface_filament"));
        // A filament for what is not printed.
        assert!(with(r#"{"brim_type": "no_brim"}"#).off("brim_filament_id"));
        assert!(with(r#"{"ironing_type": "no ironing"}"#).off("ironing_filament"));
        assert!(!with(r#"{"ironing_type": "top"}"#).off("ironing_filament"));
        // Vase mode holds the wall direction and the scarf seam.
        let vase = with(r#"{"spiral_mode": "1"}"#);
        assert!(vase.off("wall_direction") && vase.off("seam_slope_type"));
        assert!(vase.hidden("overhang_reverse"));
        // The fixed compensation gives way to the one worked out.
        let circles = with(r#"{"enable_circle_compensation": "1"}"#);
        assert!(circles.off("xy_hole_compensation") && circles.off("xy_contour_compensation"));
        assert!(!circles.hidden("apply_scarf_seam_on_circles"));
    }

    #[test]
    fn rules_of_the_other_pages() {
        let plain = with("{}");
        // Supports are off by default: their options are greyed out.
        assert!(plain.off("support_type") && plain.off("support_threshold_angle"));
        assert!(plain.hidden("tree_support_tip_diameter"));
        let tree = with(r#"{"enable_support": "1", "support_type": "tree(auto)"}"#);
        assert!(!tree.off("support_type") && !tree.hidden("tree_support_tip_diameter"));
        assert!(tree.hidden("bridge_no_support") && !tree.hidden("max_bridge_length"));
        // A printer's own flavour decides what its speeds can be given.
        let klipper = with(r#"{"gcode_flavor": "klipper"}"#);
        assert!(!klipper.hidden("accel_to_decel_enable"));
        assert!(plain.hidden("accel_to_decel_enable"));
        // The tower's options need a tower; the second generator's are
        // not a Bambu Lab printer's.
        assert!(plain.hidden("prime_tower_width") && plain.off("flush_into_infill"));
        let tower = with(r#"{"enable_prime_tower": "1"}"#);
        assert!(!tower.hidden("prime_tower_width") && !tower.hidden("wipe_tower_extra_spacing"));
        let bambu = with(r#"{"enable_prime_tower": "1", "printer_model": "Bambu Lab X1 Carbon"}"#);
        assert!(bambu.hidden("wipe_tower_extra_spacing") && !bambu.hidden("timelapse_type"));
        assert!(!bambu.hidden("prime_tower_line_width"));
        assert!(plain.hidden("timelapse_type"));
        // Without a tower a tool changer's profile may have its tools prime
        // in the infill, and in the support with it.
        let primes = |semm: u8, more: &str| {
            let json = format!(
                r#"{{"toolchange_prime_in_model": "1", "single_extruder_multi_material": "{semm}"{more}}}"#
            );
            toggles(&Settings::from_json(&json).unwrap(), 2, true)
        };
        let off = primes(0, "");
        assert!(!off.off("flush_into_infill") && off.off("flush_into_support"));
        assert!(!off.off("prime_volume") && !off.hidden("prime_volume"));
        assert!(off.off("flush_light_wall_protection") && off.off("flush_into_objects"));
        let on = primes(0, r#", "flush_into_infill": "1""#);
        assert!(!on.off("flush_into_support") && !on.off("flush_light_wall_protection"));
        assert!(on.hidden("flush_light_wall_depth"));
        let protects = primes(
            0,
            r#", "flush_into_infill": "1", "flush_light_wall_protection": "1""#,
        );
        assert!(!protects.hidden("flush_light_wall_depth"));
        assert!(!protects.off("flush_light_wall_brightness"));
        assert!(primes(1, "").off("flush_into_infill"));
        // One filament has nothing to share out among features.
        assert!(plain.hidden("wall_filament"));
        let two = toggles(&Settings::default(), 2, true);
        assert!(!two.hidden("wall_filament") && !two.hidden("sparse_infill_filament"));
        // Brim, skirt, fuzzy skin.
        let brim = with(r#"{"brim_type": "brim_ears", "brim_width": "5", "skirt_loops": "0"}"#);
        assert!(!brim.hidden("brim_ears_max_angle") && !brim.off("brim_width"));
        assert!(brim.off("skirt_distance") && plain.hidden("brim_ears_max_angle"));
        let fuzzy = with(r#"{"fuzzy_skin": "all", "fuzzy_skin_noise_type": "ripple"}"#);
        assert!(!fuzzy.hidden("fuzzy_skin_ripples_per_layer") && fuzzy.hidden("fuzzy_skin_scale"));
    }

    /// Every option the reference's function shows, hides or greys has its
    /// rule here, so that a move of the pin cannot leave one out.
    #[test]
    fn every_option_the_reference_toggles_has_a_rule() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../reference/EdgeSlicer/src/slic3r/GUI/ConfigManipulation.cpp"
        );
        let Ok(source) = std::fs::read_to_string(path) else {
            eprintln!("no reference checkout; skipped");
            return;
        };
        let start = source
            .find("void ConfigManipulation::toggle_print_fff_options")
            .unwrap();
        let end = start + source[start..].find("::update_print_sla_config").unwrap();
        let body: String = source[start..end]
            .lines()
            .map(|line| line.split("//").next().unwrap_or("").to_owned() + "\n")
            .collect();
        // The keys named straight in a call, and those of the lists a loop
        // hands to one.
        let quoted = |text: &str| -> Vec<String> {
            text.split('"')
                .skip(1)
                .step_by(2)
                .map(str::to_owned)
                .collect()
        };
        let mut keys: Vec<String> = Vec::new();
        for call in ["toggle_line(\"", "toggle_field(\""] {
            for (at, _) in body.match_indices(call) {
                keys.extend(quoted(&body[at..]).into_iter().next());
            }
        }
        for (at, _) in body.match_indices("for (auto el") {
            let open = at + body[at..].find('{').unwrap();
            let close = open + body[open..].find('}').unwrap();
            keys.extend(quoted(&body[open..close]));
        }
        assert!(keys.len() > 400, "{} keys", keys.len());
        let ruled = with("{}");
        let missing: BTreeMap<&str, ()> = keys
            .iter()
            .map(String::as_str)
            .filter(|key| !ruled.line.contains_key(*key) && !ruled.field.contains_key(*key))
            .map(|key| (key, ()))
            .collect();
        assert!(missing.is_empty(), "no rule for {missing:?}");
    }

    #[test]
    fn rules_of_the_settings_of_the_new_pin() {
        let shown = |toggles: &Toggles, key: &str| !toggles.hidden(key);
        // Under-top infill needs sparse infill below 100%, and a pattern
        // whose spacing is its own to change.
        let under = with(r#"{"under_top_infill_layers": "2", "sparse_infill_pattern": "grid"}"#);
        assert!(!under.off("under_top_infill_layers") && shown(&under, "under_top_infill_density"));
        let lightning =
            with(r#"{"under_top_infill_layers": "2", "sparse_infill_pattern": "lightning"}"#);
        assert!(lightning.off("under_top_infill_layers"));
        assert!(lightning.hidden("under_top_infill_density"));
        // Crossing lines have no corner to round.
        let grid = r#"{"sparse_infill_pattern": "grid""#;
        let crossing = with(&format!("{grid}}}"));
        assert!(shown(&crossing, "sparse_infill_strategy"));
        assert!(crossing.hidden("sparse_infill_smooth_factor"));
        let not = with(&format!(
            "{grid}, \"sparse_infill_strategy\": \"non_crossing\"}}"
        ));
        assert!(shown(&not, "sparse_infill_smooth_factor"));
        // A single sweep, where Outward and Inward are not one already.
        let sweep = |order: &str| {
            with(&format!(
                r#"{{"top_surface_pattern": "archimedeanchords", "top_surface_fill_order": "{order}"}}"#
            ))
        };
        assert!(shown(&sweep("default"), "top_surface_global_fill"));
        assert!(sweep("inward").hidden("top_surface_global_fill"));
        assert!(with(r#"{"top_surface_pattern": "monotonic"}"#).hidden("top_surface_global_fill"));
        // Ribs in place of struts.
        let ribs = with(r#"{"stabilizer_supports": "auto", "stabilizer_column_shape": "rib"}"#);
        assert!(ribs.hidden("stabilizer_pillar_diameter") && ribs.hidden("stabilizer_wall_loops"));
        assert!(shown(&ribs, "stabilizer_rib_tine_spacing") && shown(&ribs, "stabilizer_tip_gap"));
        // The fins' shared rows follow either switch, and hold the
        // threshold open without supports.
        let plain = with("{}");
        assert!(plain.hidden("support_fin_gap") && plain.off("support_threshold_angle"));
        let walls = with(r#"{"support_fin_walls": "auto"}"#);
        assert!(shown(&walls, "support_fin_gap") && walls.hidden("support_fin_depth"));
        assert!(!walls.off("support_threshold_angle"));
        assert!(plain.off("support_anchors") && plain.hidden("brim_fin_height"));
        // Painted brim fins have no radius of their own to set.
        let painted = with(r#"{"brim_fins": "painted", "brim_fin_gap": "0"}"#);
        assert!(shown(&painted, "brim_fin_height") && painted.hidden("brim_fin_radius"));
        assert!(painted.off("brim_fin_web_gap"));
        // Consistent layer time takes the place of the smoothing, but not
        // printing by object.
        let steady = with(r#"{"consistent_layer_time": "1", "consistent_layer_time_target": "0"}"#);
        assert!(steady.off("layer_time_speed_smoothing"));
        assert!(!steady.off("consistent_layer_time_auto_percentile"));
        let by_object = with(r#"{"consistent_layer_time": "1", "print_sequence": "by object"}"#);
        assert!(!by_object.off("layer_time_speed_smoothing"));
        // The rows of a Bambu Lab printer's tower.
        let bambu = with(
            r#"{"printer_model": "Bambu Lab X1 Carbon", "enable_prime_tower": "1",
                "prime_tower_side_scrape": "1"}"#,
        );
        assert!(!bambu.off("flush_into_prime_tower") && bambu.off("prime_volume"));
        assert!(
            shown(&bambu, "prime_volume_mode") && shown(&bambu, "prime_tower_side_scrape_face")
        );
        assert!(bambu.off("ooze_prevention") && bambu.hidden("wipe_tower_material_blocks"));
        assert!(
            bambu.hidden("enable_tower_interface_features"),
            "one nozzle"
        );
        let other = with(r#"{"printer_model": "Snapmaker U1", "enable_prime_tower": "1"}"#);
        assert!(other.hidden("flush_into_prime_tower") && other.hidden("prime_volume_mode"));
        // The first layer's own order needs fill before walls; a bridge in
        // loops has a direction, in lines a sweep.
        assert!(with("{}").hidden("first_layer_infill_first"));
        assert!(shown(
            &with(r#"{"is_infill_first": "1"}"#),
            "first_layer_infill_first"
        ));
        let lines = with("{}");
        assert!(lines.hidden("bridge_fill_order") && shown(&lines, "bridge_global_fill"));
        assert!(lines.hidden("wave_bridge_speed") && lines.hidden("thick_wave_bridges"));
        // Waves have a speed and a thickness; Auto decides for ledges too.
        for (json, own) in [
            (r#"{"bridge_pattern": "auto"}"#, false),
            (r#"{"bridge_pattern": "wavezigzag"}"#, true),
            (r#"{"cantilever_bridge_pattern": "wave"}"#, true),
        ] {
            let waves = with(json);
            assert!(shown(&waves, "wave_bridge_speed") && shown(&waves, "thick_wave_bridges"));
            assert_eq!(shown(&waves, "cantilever_bridge_pattern"), own, "{json}");
        }
        let ledges = with(
            r#"{"bridge_pattern": "contourconcentric", "cantilever_bridge_pattern": "rectilinear"}"#,
        );
        assert!(shown(&ledges, "bridge_fill_order") && shown(&ledges, "bridge_global_fill"));
        // A well's depth is for the modes that cut one.
        for (mode, depth, loops) in [
            ("off", true, true),
            ("seal", true, false),
            ("lower_all", false, false),
            ("border", true, false),
        ] {
            let wells = with(&format!(r#"{{"resin_well_mode": "{mode}"}}"#));
            assert_eq!(wells.off("resin_rim_layers"), depth, "{mode}");
            assert_eq!(wells.off("resin_rim_wall_loops"), loops, "{mode}");
        }
        let loops = with(r#"{"bridge_pattern": "spiralinset"}"#);
        assert!(shown(&loops, "bridge_fill_order") && loops.hidden("bridge_global_fill"));
        // The dip in a long wait needs the wait, the tower and both rates.
        let dip = |wait: &str, rates: &str, drop: &str| {
            with(&format!(
                r#"{{"consistent_layer_time": "1", "consistent_layer_time_wait": "{wait}",
                    "consistent_layer_time_tower": "1", "consistent_layer_time_dip": "{drop}",
                    "hotend_cooling_rate": ["{rates}"], "hotend_heating_rate": ["{rates}"]}}"#
            ))
        };
        let least = "consistent_layer_time_dip_min_wait";
        assert!(with("{}").hidden("consistent_layer_time_dip"));
        assert!(!dip("prime_tower", "2", "30").off("consistent_layer_time_dip"));
        assert!(
            !dip("prime_tower", "2", "30").off(least) && dip("prime_tower", "2", "0").off(least)
        );
        assert!(dip("off", "2", "30").off("consistent_layer_time_dip"));
        assert!(dip("prime_tower", "nil", "30").off("consistent_layer_time_dip"));
        // An object's own settings.
        let settings =
            Settings::from_json(r#"{"enable_prime_tower": "1", "prime_tower_per_object": "1"}"#)
                .unwrap();
        assert!(toggles(&settings, 2, true).hidden("object_prime_tower"));
        assert!(toggles(&settings, 2, true).hidden("flush_into_objects"));
        assert!(shown(&toggles(&settings, 2, false), "object_prime_tower"));
        assert!(shown(&toggles(&settings, 2, false), "flush_into_objects"));
        // The filament an object's own filament values are for is the
        // object's alone; those that cannot act are greyed out.
        assert!(toggles(&settings, 2, true).hidden("obj_override_filament"));
        assert!(shown(
            &toggles(&settings, 2, false),
            "obj_override_filament"
        ));
        let own = with("{}");
        for key in [
            "obj_retraction_length",
            "obj_wipe_distance",
            "obj_z_hop_types",
        ] {
            assert!(!own.off(key), "{key}");
        }
        let firmware = with(r#"{"use_firmware_retraction": "1"}"#);
        assert!(firmware.off("obj_deretraction_speed") && !firmware.off("obj_wipe_distance"));
        assert!(with(r#"{"obj_wipe": "off"}"#).off("obj_retract_before_wipe"));
        assert!(with(r#"{"obj_z_hop": "0"}"#).off("obj_retract_lift_below"));
    }
}
