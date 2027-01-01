//! What the engine does with each setting on the process, filament and
//! printer pages: followed (and in which prints), no value of the print,
//! or not followed. The page's "Not followed" mark goes by this list
//! alone: that the last preparation did not read a setting
//! ([`edge_engine::followed_in`]) says only that this plate has no use for
//! it, as the temperatures of the other bed types have none.
//!
//! A setting that is not here is marked, and the tests fail on it, so that
//! a new one is looked at: it goes under [`FOLLOWED`] or [`WHEN`] when a
//! change of it moves the G-code as it moves the reference's. An item's
//! pages have reasons of their own (`items::item_followed`).

/// What the engine does with a setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Standing {
    /// Followed; where not every print has a use for it, when it counts.
    Followed(Option<&'static str>),
    /// Of no print: notes, names, which presets suit each other, what is
    /// warned of, sent or counted beside the G-code.
    Information,
    /// Nothing follows it, and what that means.
    Not(&'static str),
}

/// Whether a list, its settings parted by spaces, has `key`.
fn has(list: &str, key: &str) -> bool {
    list.split(' ').any(|listed| listed == key)
}

/// How a setting stands. One that is not in the lists is not known to be
/// followed.
pub(super) fn standing(key: &str) -> Standing {
    if let Some((_, why)) = NOT.iter().find(|(not, _)| *not == key) {
        return Standing::Not(why);
    }
    if has(INFORMATION, key) {
        return Standing::Information;
    }
    if let Some((when, _)) = WHEN.iter().find(|(_, keys)| has(keys, key)) {
        return Standing::Followed(Some(when));
    }
    if has(FOLLOWED, key) {
        return Standing::Followed(None);
    }
    Standing::Not(UNKNOWN)
}

/// Said of what is followed and is not read for this plate, where the lists
/// do not say when it counts.
pub(super) const NOT_NEEDED: &str =
    "Followed, but this print has no use for it as it is set up now.";

/// Said of a setting the lists do not have.
const UNKNOWN: &str = "Not followed yet: changing it changes nothing in the print.";

/// What nothing follows, each with what is done instead.
const NOT: &[(&str, &str)] = &[
    (
        "gcode_add_line_number",
        "Not followed: the lines of the file are not numbered.",
    ),
    (
        "post_process",
        "Not followed: post-processing scripts are not run: the file is as it was before them.",
    ),
    (
        "overhang_totally_speed",
        "Not followed yet: these walls print at the speed they have without it.",
    ),
    (
        "flush_light_wall_protection",
        "Not followed yet: no band is printed behind light walls.",
    ),
    (
        "flush_light_wall_depth",
        "Not followed yet: no band is printed behind light walls.",
    ),
    (
        "flush_light_wall_brightness",
        "Not followed yet: no band is printed behind light walls.",
    ),
    (
        "toolchange_prime_in_model",
        "Not followed yet: without a prime tower, tools are not primed in the model.",
    ),
];

const INFORMATION: &str = "\
    filename_format notes filament_vendor required_nozzle_HRC \
    default_filament_colour compatible_printers compatible_printers_condition \
    compatible_prints compatible_prints_condition filament_notes \
    support_multi_bed_types preferred_orientation pellet_modded_printer \
    bbl_use_printhost time_cost nozzle_type nozzle_hrc support_air_filtration \
    unload_filaments_at_end extruders_count printer_notes";

/// What is followed in some prints only, by when.
const WHEN: &[(&str, &str)] = &[
    (
        "Used when the print changes filaments.",
        "\
         filament_is_support filament_adhesiveness_category idle_temperature \
         filament_cooling_before_tower filament_tower_ironing_area \
         filament_prime_tower_speed_factor_curve filament_long_retractions_when_cut \
         filament_retraction_distances_when_cut filament_retract_length_toolchange \
         filament_retract_restart_extra_toolchange \
         filament_minimal_purge_on_wipe_tower filament_prime_volume \
         change_filament_gcode manual_filament_change \
         multiace_purge_from_flush_volumes wipe_tower_type purge_in_prime_tower \
         tool_slot_model support_filament_nozzle_mapping machine_load_filament_time \
         machine_unload_filament_time machine_tool_change_time \
         retract_length_toolchange retract_restart_extra_toolchange \
         long_retractions_when_cut retraction_distances_when_cut",
    ),
    (
        "Used where the printer's G-code names it.",
        "\
         fins_extrude_safe_temp chamber_minimal_temperature filament_flush_temp \
         filament_flush_temp_fast filament_flush_volumetric_speed bed_mesh_min \
         bed_mesh_max bed_mesh_probe_distance adaptive_bed_mesh_margin \
         cooling_filter_enabled",
    ),
    (
        "Used when this plate is the bed type chosen.",
        "\
         supertack_plate_temp_initial_layer supertack_plate_temp \
         cool_plate_temp_initial_layer cool_plate_temp \
         textured_cool_plate_temp_initial_layer textured_cool_plate_temp \
         eng_plate_temp_initial_layer eng_plate_temp hot_plate_temp_initial_layer \
         hot_plate_temp textured_plate_temp_initial_layer textured_plate_temp \
         graphic_effect_plate_temp_initial_layer graphic_effect_plate_temp",
    ),
    (
        "Used with the interface features of the prime tower.",
        "\
         filament_tower_interface_print_temp \
         filament_tower_interface_pre_extrusion_dist \
         filament_tower_interface_pre_extrusion_length \
         filament_tower_interface_purge_volume",
    ),
    (
        "Used on a prime tower that rams and reloads the filament in one nozzle (Type 2 tower).",
        "\
         filament_loading_speed_start filament_loading_speed \
         filament_unloading_speed_start filament_unloading_speed \
         filament_toolchange_delay filament_cooling_moves \
         filament_cooling_initial_speed filament_cooling_final_speed \
         filament_stamping_loading_speed filament_stamping_distance \
         filament_ramming_parameters enable_filament_ramming cooling_tube_retraction \
         cooling_tube_length parking_pos_retraction extra_loading_move \
         high_current_on_filament_swap",
    ),
    (
        "Used on a prime tower between several toolheads.",
        "\
         filament_multitool_ramming filament_multitool_ramming_volume \
         filament_multitool_ramming_flow tool_change_on_wipe_tower \
         wait_for_temp_on_wipe_tower ramming_line_width_ratio \
         enable_change_pressure_when_wiping ramming_pressure_advance_value \
         tool_change_temprature_wait",
    ),
    (
        "Used when a filament leaves its nozzle on a printer with a nozzle rack.",
        "\
         filament_prime_volume_nc filament_change_length_nc \
         filament_ramming_travel_time_nc filament_ramming_volumetric_speed_nc \
         filament_pre_cooling_temperature_nc",
    ),
    (
        "Used when the print changes between two nozzles.",
        "\
         long_retractions_when_ec retraction_distances_when_ec \
         filament_change_length filament_ramming_travel_time \
         filament_ramming_volumetric_speed filament_pre_cooling_temperature \
         filament_idle_travel_cooling_enabled enable_pre_heating hotend_cooling_rate \
         hotend_heating_rate tower_precool_max_time",
    ),
    (
        "Used when objects are printed one after another, and in arranging them.",
        "\
         best_object_pos extruder_clearance_radius extruder_clearance_max_radius \
         extruder_clearance_dist_to_rod extruder_clearance_height_to_rod \
         extruder_clearance_height_to_lid printing_by_object_gcode",
    ),
    (
        "Used for the pictures in the file.",
        "\
         thumbnails",
    ),
    (
        "Used for the head's path over what is printed.",
        "\
         head_nozzle_protrusion head_max_surface_angle head_nozzle_contact_record",
    ),
    (
        "Used where the print pauses.",
        "\
         machine_pause_gcode",
    ),
];

/// Followed, whatever else the print is.
const FOLLOWED: &str = "\
    layer_height initial_layer_print_height line_width initial_layer_line_width \
    initial_layer_infill_line_width outer_wall_line_width inner_wall_line_width \
    top_surface_line_width sparse_infill_line_width internal_solid_infill_line_width \
    support_line_width bridge_line_width seam_position staggered_inner_seams \
    seam_prefer_part_joints seam_gap seam_slope_type seam_slope_conditional \
    scarf_angle_threshold scarf_overhang_threshold scarf_joint_speed \
    seam_slope_start_height seam_slope_entire_loop seam_slope_min_length \
    seam_slope_steps scarf_joint_flow_ratio seam_slope_inner_walls \
    role_based_wipe_speed wipe_speed wipe_on_loops wipe_inward wipe_inward_distance \
    wipe_before_external_loop retract_after_outer_wall slice_closing_radius \
    resolution enable_arc_fitting xy_hole_compensation xy_contour_compensation \
    enable_circle_compensation circle_compensation_manual_offset \
    apply_scarf_seam_on_circles elefant_foot_compensation \
    elefant_foot_layers_density elefant_foot_compensation_layers precise_outer_wall \
    precise_z_height hole_to_polyhole hole_to_polyhole_threshold \
    hole_to_polyhole_twisted hole_to_polyhole_max_edges ironing_type ironing_pattern \
    ironing_flow ironing_spacing ironing_inset ironing_angle ironing_angle_fixed \
    zaa_enabled zaa_minimize_perimeter_height zaa_min_z \
    zaa_dont_alternate_fill_direction zaa_speed_scaling zaa_max_segment_rate \
    curved_tops_enabled curved_tops_layers curved_tops_max_angle \
    curved_tops_nozzle_tolerance curved_tops_pattern curved_tops_dev_angle_ceiling \
    curved_tops_dev_head_lowest_part curved_tops_dev_clearance_margin \
    curved_tops_dev_flank_margin curved_tops_dev_land_tolerance \
    curved_tops_dev_reach_margin curved_tops_dev_speed_cap \
    curved_tops_dev_wipe_speed_cap curved_tops_dev_safe_lift \
    curved_tops_dev_contact_warning_only curved_tops_dev_allow_multiple_objects \
    curved_tops_dev_allow_by_object curved_tops_dev_allow_multi_filament \
    curved_tops_dev_allow_supports_in_reach curved_tops_dev_allow_material_beside \
    curved_tops_dev_allow_z_contouring curved_tops_dev_allow_raft \
    curved_tops_dev_allow_variable_layer_height curved_tops_dev_allow_tall_skirt \
    curved_tops_dev_allow_unverified_head \
    curved_tops_dev_nozzle_tolerance_unrecorded wall_generator fine_detail \
    thin_feature_line_width thin_feature_min_size fine_detail_speed min_feature_size \
    min_bead_width initial_layer_min_bead_width min_length_factor \
    min_odd_wall_line_width min_even_wall_line_width wall_transition_angle \
    wall_transition_filter_deviation wall_transition_length wall_distribution_count \
    wall_maximum_resolution wall_maximum_deviation wall_sequence is_infill_first \
    first_layer_infill_first wall_direction print_flow_ratio \
    top_solid_infill_flow_ratio bottom_solid_infill_flow_ratio only_one_wall_top \
    min_width_top_surface only_one_wall_first_layer only_one_wall_bottom \
    reduce_crossing_wall max_travel_detour_distance \
    small_area_infill_flow_compensation small_area_infill_flow_compensation_model \
    bridge_flow internal_bridge_flow bridge_density internal_bridge_density \
    bridge_pattern cantilever_bridge_pattern bridge_fill_order bridge_global_fill \
    bridge_expansion_extra thick_bridges thick_internal_bridges thick_wave_bridges \
    enable_extra_bridge_layer dont_filter_internal_bridges counterbore_hole_bridging \
    detect_overhang_wall unsupported_wall_last make_overhang_printable \
    make_overhang_printable_angle make_overhang_printable_hole_size \
    extra_perimeters_on_overhangs overhang_reverse overhang_reverse_internal_only \
    overhang_reverse_threshold wall_loops alternate_extra_wall detect_thin_wall \
    offset_layers top_surface_pattern top_surface_fill_order top_surface_global_fill \
    top_surface_density undertop_surface_pattern top_shell_layers \
    top_shell_thickness resin_well_mode resin_rim_layers resin_rim_wall_loops \
    top_layer_direction top_surface_expansion top_surface_expansion_margin \
    top_surface_expansion_direction top_color_penetration_layers \
    bottom_surface_pattern bottom_surface_fill_order bottom_surface_global_fill \
    bottom_surface_density bottom_shell_layers bottom_shell_thickness \
    bottom_layer_direction bottom_surface_expansion bottom_surface_expansion_margin \
    bottom_surface_expansion_direction center_of_surface_pattern \
    bottom_color_penetration_layers top_bottom_infill_wall_overlap hollow_interior \
    hollow_shell_thickness sparse_infill_density fill_multiline \
    sparse_infill_pattern sparse_infill_strategy adaptive_infill_mode \
    adaptive_infill_interior_density adaptive_infill_gradient gyroid_optimized \
    under_top_infill_layers under_top_infill_density under_top_infill_scope \
    under_top_infill_min_width sparse_infill_smooth_factor infill_direction \
    sparse_infill_rotate_template locked_skin_infill_pattern skin_infill_density \
    locked_skeleton_infill_pattern skeleton_infill_density infill_lock_depth \
    skin_infill_depth skin_infill_line_width skeleton_infill_line_width \
    infill_instead_top_bottom_surfaces symmetric_infill_y_axis infill_complete_top \
    infill_shift_step lateral_lattice_angle_1 lateral_lattice_angle_2 \
    infill_overhang_angle lightning_overhang_angle lightning_prune_angle \
    lightning_straightening_angle infill_anchor_max infill_anchor \
    internal_solid_infill_pattern solid_infill_direction \
    solid_infill_rotate_template gap_fill_target filter_out_gap_fill \
    separated_infills infill_wall_overlap align_infill_direction_to_model \
    extra_solid_infills bridge_angle internal_bridge_angle relative_bridge_angle \
    minimum_sparse_infill_area infill_combination \
    infill_combination_max_layer_height detect_narrow_internal_solid_infill \
    ensure_vertical_shell_thickness initial_layer_speed initial_layer_infill_speed \
    initial_layer_travel_speed slow_down_layers outer_wall_speed inner_wall_speed \
    small_perimeter_speed small_perimeter_threshold sparse_infill_speed \
    internal_solid_infill_speed top_surface_speed gap_infill_speed ironing_speed \
    support_speed support_interface_speed small_support_perimeter_speed \
    small_support_perimeter_threshold enable_height_slowdown slowdown_start_height \
    slowdown_start_speed slowdown_start_acc slowdown_end_height slowdown_end_speed \
    slowdown_end_acc enable_overhang_speed slowdown_for_curled_perimeters \
    overhang_shadow_inner_wall overhang_shadow_speed_ratio overhang_shadow_distance \
    overhang_1_4_speed overhang_2_4_speed overhang_3_4_speed overhang_4_4_speed \
    bridge_speed internal_bridge_speed wave_bridge_speed layer_time_speed_smoothing \
    layer_time_speed_max_variation layer_time_speed_max_speedup \
    layer_time_speed_max_slowdown layer_time_speed_max_time_increase \
    layer_time_speed_slowdown_scope consistent_layer_time \
    consistent_layer_time_target consistent_layer_time_auto_percentile \
    consistent_layer_time_max_time_increase consistent_layer_time_tolerance \
    consistent_layer_time_start_layer consistent_layer_time_max_speedup \
    consistent_layer_time_max_slowdown consistent_layer_time_wait \
    consistent_layer_time_wait_retract consistent_layer_time_dip \
    consistent_layer_time_dip_min_wait consistent_layer_time_tower \
    consistent_layer_time_tower_loops consistent_layer_time_tower_min_speed \
    consistent_layer_time_infill_lines_max consistent_layer_time_infill_density_max \
    travel_speed default_acceleration outer_wall_acceleration \
    inner_wall_acceleration bridge_acceleration overhang_ramp_acceleration \
    sparse_infill_acceleration internal_solid_infill_acceleration \
    initial_layer_acceleration first_layer_travel_acceleration \
    initial_layer_travel_acceleration top_surface_acceleration travel_acceleration \
    accel_to_decel_enable accel_to_decel_factor default_junction_deviation \
    default_jerk outer_wall_jerk inner_wall_jerk infill_jerk top_surface_jerk \
    initial_layer_jerk first_layer_travel_jerk travel_jerk \
    max_volumetric_extrusion_rate_slope \
    max_volumetric_extrusion_rate_slope_segment_length \
    extrusion_rate_smoothing_external_perimeter_only enable_support support_type \
    support_style support_threshold_angle support_threshold_overlap \
    raft_first_layer_density raft_first_layer_expansion support_on_build_plate_only \
    support_critical_regions_only support_remove_small_overhang raft_layers \
    raft_contact_distance raft_expansion support_filament support_interface_filament \
    support_interface_nozzle_temperature support_filament_matching \
    support_interface_not_for_body support_interface_interlock \
    support_interface_interlock_layers support_interface_interlock_beam_lines \
    support_anchors support_anchor_direction support_anchor_tip_diameter \
    support_anchor_gap support_anchor_count support_anchor_spacing support_ironing \
    support_ironing_pattern support_ironing_flow support_ironing_spacing \
    support_ironing_speed support_ironing_inset support_ironing_direction \
    over_support_surfaces over_support_flow over_support_speed \
    support_top_z_distance support_bottom_z_distance tree_support_wall_count \
    support_base_pattern support_base_pattern_spacing support_angle \
    support_interface_top_layers support_interface_bottom_layers \
    support_interface_pattern support_interface_spacing \
    support_bottom_interface_spacing support_expansion support_object_xy_distance \
    top_z_overrides_xy_distance support_object_first_layer_gap bridge_no_support \
    max_bridge_length independent_support_layer_height tree_support_tip_diameter \
    tree_support_branch_distance tree_support_branch_distance_organic \
    tree_support_top_rate tree_support_branch_diameter \
    tree_support_branch_diameter_organic tree_support_branch_diameter_angle \
    tree_support_branch_angle tree_support_branch_angle_organic \
    tree_support_angle_slow tree_support_auto_brim tree_support_brim_width \
    stabilizer_supports stabilizer_ring_spacing stabilizer_points_per_ring \
    stabilizer_tip_diameter stabilizer_tip_gap stabilizer_pillar_diameter \
    stabilizer_max_island_width stabilizer_pillar_base_diameter stabilizer_bracing \
    stabilizer_brace_max_unbraced stabilizer_brace_max_span stabilizer_column_shape \
    stabilizer_column_width stabilizer_column_length stabilizer_column_min_height \
    stabilizer_rib_tine_spacing stabilizer_rib_grip_from stabilizer_wall_loops \
    stabilizer_infill_density stabilizer_infill_pattern support_fins \
    support_fin_thickness support_fin_depth support_fin_height support_fin_spacing \
    support_fin_gap support_fin_tine_spacing support_fin_tine_depth \
    support_fin_tine_base_rows support_fin_lean_side_only support_fin_walls \
    support_fin_wall_spacing support_fin_wall_cutouts enable_prime_tower \
    prime_tower_width prime_volume_mode prime_volume prime_tower_brim_width \
    prime_tower_brim_chamfer prime_tower_brim_chamfer_max_width \
    wipe_tower_rotation_angle wipe_tower_bridging wipe_tower_extra_spacing \
    wipe_tower_material_blocks wipe_tower_extra_flow wipe_tower_max_purge_speed \
    flush_into_prime_tower mixed_layering_shared_pass prime_tower_acceleration \
    prime_tower_line_width prime_tower_infill_gap prime_tower_enable_framework \
    prime_tower_flat_ironing prime_tower_line_ironing prime_tower_ironing_speed \
    prime_tower_feedrate_factor prime_tower_tail_speed_factor \
    prime_tower_tail_slowdown_volume prime_tower_side_scrape \
    prime_tower_side_scrape_face prime_tower_side_scrape_length \
    prime_tower_side_scrape_height prime_tower_side_scrape_speed \
    prime_tower_side_scrape_wall_gap prime_tower_side_scrape_point_spacing \
    prime_tower_side_scrape_along_length prime_tower_wipe_speed \
    prime_tower_wipe_distance wipe_tower_wall_type wipe_tower_cone_angle \
    wipe_tower_extra_rib_length wipe_tower_rib_width wipe_tower_fillet_wall \
    wipe_tower_no_sparse_layers wipe_tower_sparse_layers_combination \
    wipe_tower_wall_gap wipe_tower_stagger_toolchange_start \
    wipe_tower_interface_run_in wipe_tower_run_in_trigger \
    enable_tower_interface_features enable_tower_interface_cooldown_during_tower \
    wipe_tower_interface_temp wipe_tower_interface_extra_prime \
    wipe_tower_interface_trigger single_extruder_multi_material_priming \
    preload_all_filaments prime_tower_per_object object_prime_tower wall_filament \
    outer_wall_filament sparse_infill_filament solid_infill_filament \
    top_surface_filament bottom_surface_filament ironing_filament brim_filament_id \
    wipe_tower_filament ooze_prevention standby_temperature_delta preheat_time \
    preheat_steps delta_temperature flush_into_infill flush_into_objects \
    flush_into_support interlocking_beam toolchange_ordering toolchange_cyclic_order \
    toolchange_cyclic_first_layer interface_shells \
    enable_order_independent_overlap_carving paint_depth_mode paint_depth_walls \
    paint_depth_mm paint_infill_override paint_depth_solid_interfaces \
    mmu_segmented_region_interlocking_depth interlocking_beam_width \
    interlocking_orientation interlocking_beam_layer_count interlocking_depth \
    interlocking_boundary_avoidance dithering_local_z_mode \
    enable_mixed_color_sublayer dithering_local_z_whole_objects \
    dithering_local_z_infill skirt_loops skirt_type min_skirt_length skirt_distance \
    skirt_start_angle skirt_speed skirt_height draft_shield single_loop_draft_shield \
    brim_type brim_filament_source brim_width brim_object_gap brim_flow_ratio \
    brim_use_efc_outline combine_brims brim_ears_max_angle \
    brim_ears_detection_length brim_ears_outer_only brim_fins brim_fin_radius \
    brim_fin_height brim_fin_gap brim_fin_web_gap brim_fin_web_width \
    brim_fin_web_layout brim_fin_web_offset brim_fin_corner_angle \
    brim_fin_corner_radius brim_fin_count slicing_mode print_sequence print_order \
    spiral_mode spiral_mode_smooth spiral_mode_max_xy_smoothing \
    spiral_starting_flow_ratio spiral_finishing_flow_ratio timelapse_type fuzzy_skin \
    fuzzy_skin_mode fuzzy_skin_noise_type fuzzy_skin_point_distance \
    fuzzy_skin_thickness fuzzy_skin_scale fuzzy_skin_octaves fuzzy_skin_persistence \
    fuzzy_skin_ripples_per_layer fuzzy_skin_ripple_offset \
    fuzzy_skin_layers_between_ripple_offset fuzzy_skin_first_layer \
    fuzzy_skin_skip_overhangs reduce_infill_retraction_mode gcode_comments \
    gcode_label_objects exclude_object exclude_object_tolerance \
    process_change_extrusion_role_gcode obj_override_filament obj_z_hop \
    obj_z_hop_types obj_retract_lift_above obj_retract_lift_below \
    obj_retraction_length obj_retraction_speed obj_deretraction_speed \
    obj_retraction_minimum_travel obj_wipe obj_wipe_distance obj_retract_before_wipe \
    obj_filament_max_volumetric_speed obj_pressure_advance obj_fan_min_speed \
    obj_fan_max_speed obj_fan_cooling_layer_time obj_additional_cooling_fan_speed \
    obj_optional_cooling_fan_speed obj_overhang_fan_threshold obj_overhang_fan_speed \
    obj_internal_bridge_fan_speed obj_support_material_interface_fan_speed \
    obj_ironing_fan_speed obj_close_fan_the_first_x_layers obj_full_fan_speed_layer \
    obj_slow_down_layer_time obj_slow_down_min_speed obj_dont_slow_down_outer_wall \
    obj_slow_down_for_layer_cooling obj_nozzle_temperature_delta \
    obj_temperature_change_in_layers mixed_filament_component_bias_enabled \
    filament_type filament_soluble filament_metal_stickiness filament_diameter \
    filament_density filament_shrink filament_shrinkage_compensation_z filament_cost \
    filament_z_offset temperature_vitrification nozzle_temperature_range_low \
    nozzle_temperature_range_high pellet_flow_coefficient filament_flow_ratio \
    enable_pressure_advance pressure_advance adaptive_pressure_advance \
    adaptive_pressure_advance_overhangs adaptive_pressure_advance_bridges \
    adaptive_pressure_advance_model activate_chamber_temp_control \
    chamber_temperature nozzle_temperature_initial_layer nozzle_temperature \
    filament_max_volumetric_speed filament_max_print_speed \
    filament_adaptive_volumetric_speed filament_adaptive_flow_table \
    filament_nozzle_variants close_fan_the_first_x_layers initial_layer_fan_speed \
    full_fan_speed_layer fan_min_speed fan_cooling_layer_time fan_max_speed \
    slow_down_layer_time reduce_fan_stop_start_freq slow_down_for_layer_cooling \
    dont_slow_down_outer_wall slow_down_min_speed enable_overhang_bridge_fan \
    overhang_fan_threshold overhang_fan_speed pre_start_fan_time \
    internal_bridge_fan_speed support_material_interface_fan_speed ironing_fan_speed \
    close_additional_fan_first_x_layers first_x_layer_fan_speed \
    additional_fan_full_speed_layer additional_cooling_fan_speed \
    close_optional_fan_first_x_layers first_x_layer_optional_fan_speed \
    optional_fan_full_speed_layer optional_cooling_fan_speed activate_air_filtration \
    activate_air_filtration_during_print during_print_exhaust_fan_speed \
    activate_air_filtration_on_completion complete_print_exhaust_fan_speed \
    filament_retraction_length filament_z_hop filament_z_hop_types \
    filament_retract_lift_above filament_retract_lift_below \
    filament_retract_lift_enforce filament_retraction_speed \
    filament_deretraction_speed filament_retract_restart_extra \
    filament_retraction_minimum_travel filament_retract_when_changing_layer \
    filament_wipe filament_wipe_distance filament_retract_before_wipe \
    filament_retract_after_wipe override_process_overhang_speed \
    filament_enable_overhang_speed filament_overhang_1_4_speed \
    filament_overhang_2_4_speed filament_overhang_3_4_speed \
    filament_overhang_4_4_speed filament_overhang_totally_speed \
    filament_bridge_speed filament_ironing_flow filament_ironing_spacing \
    filament_ironing_inset filament_ironing_speed filament_start_gcode \
    filament_change_extrusion_role_gcode filament_end_gcode printable_area \
    bed_exclude_area printable_height nozzle_volume z_offset printer_structure \
    gcode_flavor gcode_skip_config_block enable_power_loss_recovery disable_m73 \
    bed_leveling_tool use_relative_e_distances use_firmware_retraction fan_kickstart \
    part_cooling_fan_min_pwm auxiliary_fan support_chamber_temp_control \
    file_start_gcode machine_start_gcode machine_end_gcode before_layer_change_gcode \
    layer_change_gcode time_lapse_gcode change_extrusion_role_gcode \
    template_custom_gcode single_extruder_multi_material machine_prepare_time \
    nozzle_diameter min_layer_height max_layer_height extruder_offset \
    tool_part_fan_name retraction_length retract_restart_extra retraction_speed \
    deretraction_speed retraction_minimum_travel retract_when_changing_layer wipe \
    wipe_distance retract_before_wipe retract_after_wipe retract_lift_enforce \
    z_hop_types z_hop z_hop_when_prime travel_slope retract_lift_above \
    retract_lift_below emit_machine_limits_to_gcode resonance_avoidance \
    min_resonance_avoidance_speed max_resonance_avoidance_speed input_shaping_emit \
    input_shaping_type input_shaping_freq_x input_shaping_freq_y \
    input_shaping_damp_x input_shaping_damp_y machine_max_speed_x \
    machine_max_speed_y machine_max_speed_z machine_max_speed_e \
    machine_max_acceleration_x machine_max_acceleration_y machine_max_acceleration_z \
    machine_max_acceleration_e machine_max_acceleration_extruding \
    machine_max_acceleration_retracting machine_max_acceleration_travel \
    machine_max_junction_deviation machine_max_jerk_x machine_max_jerk_y \
    machine_max_jerk_z machine_max_jerk_e";

#[cfg(test)]
mod tests;
