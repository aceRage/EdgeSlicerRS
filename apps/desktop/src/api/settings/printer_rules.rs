//! Which printer options are shown and which can be set: a port of the
//! reference's `TabPrinter::toggle_options` (src/slic3r/GUI/Tab.cpp), in
//! its order, every page's rules, and an extruder page's for each
//! extruder (its options named `key#n`, n from 0). With it the one rule a
//! group of `build_unregular_pages` keeps for itself: "Enable pressure
//! change when wiping" turns its value on and off.
//!
//! Left out, each where it stands: the values the reference changes by
//! itself while it toggles (`manual_filament_change` turned off without
//! single extruder multi-material, and the question that turns wiping off
//! under firmware retraction); the input shaper's list being cut to what
//! the G-code flavor takes (`update_input_shaper_menu`).

use edge_config::Settings;

use super::rules::Toggles;

struct Printer<'a>(&'a Settings);

impl Printer<'_> {
    /// Entry `index` of a list, or a setting's one value.
    fn at(&self, key: &str, index: usize) -> &str {
        self.0
            .texts(key)
            .and_then(|texts| texts.get(index).or(texts.last()))
            .map_or("", |text| text.trim())
    }

    fn text(&self, key: &str) -> &str {
        self.at(key, 0)
    }

    fn on(&self, key: &str) -> bool {
        matches!(self.text(key), "1" | "true")
    }

    fn on_at(&self, key: &str, index: usize) -> bool {
        matches!(self.at(key, index), "1" | "true")
    }

    fn number_at(&self, key: &str, index: usize) -> f64 {
        self.at(key, index)
            .trim_end_matches('%')
            .trim()
            .parse()
            .unwrap_or(0.0)
    }
}

/// How many extruders the settings describe: an entry of
/// `nozzle_diameter` each.
pub(super) fn extruders(settled: &Settings) -> usize {
    settled
        .texts("nozzle_diameter")
        .map_or(1, |sizes| sizes.len().max(1))
}

/// What of a printer's cooling a slice reads, of its raw settings.
pub(super) struct Tools {
    /// A rack of several hotends on some extruder.
    pub(super) rack: bool,
    /// Its hotends driven as extruders, each keeping its filament.
    pub(super) as_extruders: bool,
    /// More tools than heads, which a changer on the printer feeds
    /// (PrintConfig.cpp `virtual_tool_count`).
    pub(super) virtual_tools: bool,
    /// Its Type 2 tower can cool the tool going out
    /// (`tower_precool_printer`).
    cools_on_tower: bool,
    several: bool,
    bambu: bool,
    pre_heating: bool,
}

impl Tools {
    /// `settings` over the reference's defaults.
    pub(super) fn of(settings: &Settings) -> Self {
        let p = Printer(settings);
        let extruders = extruders(settings);
        let several = extruders > 1;
        let bambu = p.text("printer_model").starts_with("Bambu Lab");
        let one_material = p.on("single_extruder_multi_material");
        let counts = settings.texts("extruder_max_nozzle_count").unwrap_or(&[]);
        let rack = (counts.iter()).any(|count| count.trim().parse::<i64>().is_ok_and(|n| n > 1));
        let tools = settings
            .texts("physical_extruder_map")
            .map_or(0, <[_]>::len);
        let virtual_tools = several && !one_material && tools > extruders;
        Self {
            rack,
            as_extruders: p.on("handle_hotend_as_extruder")
                || (rack && !several && counts.len() == 1),
            virtual_tools,
            cools_on_tower: !bambu
                && several
                && !one_material
                && !virtual_tools
                && p.text("wipe_tower_type") == "type2",
            several,
            bambu,
            pre_heating: p.on("enable_pre_heating"),
        }
    }

    /// Whether the prime tower has Bambu Lab's interface features
    /// (WipeTowerInterface.cpp `bambu_features_supported`).
    pub(super) fn has_interface_features(&self, settings: &Settings) -> bool {
        Printer(settings).on("handle_hotend_as_extruder") || self.several
    }

    fn bambu_several(&self) -> bool {
        self.bambu && (self.several || self.as_extruders)
    }

    // What `precool_field_use` answers.

    /// The temperature a nozzle is cooled to when its extruder is left.
    pub(super) fn cools_extruder(&self) -> bool {
        self.pre_heating && (self.bambu_several() || self.cools_on_tower)
    }

    /// The travel after ramming when an extruder is left.
    pub(super) fn travels_after_ramming(&self) -> bool {
        self.bambu_several() || self.waits_on_tower()
    }

    /// The same two for a change of hotends on one extruder.
    pub(super) fn changes_hotends(&self) -> bool {
        self.bambu && self.rack && !self.as_extruders
    }

    /// How long the tool going out waits on the tower.
    fn waits_on_tower(&self) -> bool {
        self.pre_heating && self.cools_on_tower
    }
}

/// The rules, for the settings a slice would be given (`settled`).
pub(super) fn toggles(settled: &Settings) -> Toggles {
    let mut complete = edge_config::reference_defaults().clone();
    complete.overlay(settled);
    let p = Printer(&complete);
    let mut t = Toggles::default();
    let is_bbl_printer = p.text("printer_model").starts_with("Bambu Lab");
    let flavor = p.text("gcode_flavor");
    let extruders_count = extruders(&complete);

    // "Basic information"
    for key in [
        "scan_first_layer",
        "bbl_calib_mark_logo",
        "bbl_use_printhost",
    ] {
        t.line(key, is_bbl_printer);
    }
    for key in [
        "use_firmware_retraction",
        "use_relative_e_distances",
        "support_multi_bed_types",
        "pellet_modded_printer",
        "bed_mesh_max",
        "bed_mesh_min",
        "bed_mesh_probe_distance",
        "adaptive_bed_mesh_margin",
        "thumbnails",
    ] {
        t.line(key, !is_bbl_printer);
    }
    t.line(
        "enable_power_loss_recovery",
        is_bbl_printer || flavor == "marlin2",
    );
    // PrintConfig.cpp `is_snapmaker_toolchanger`.
    let toolchanger = p.text("printer_model").to_lowercase().contains("snapmaker")
        && extruders_count >= 2
        && !p.on("single_extruder_multi_material");
    t.line("unload_filaments_at_end", toolchanger);
    t.line("bed_leveling_tool", extruders_count > 1);
    // Two accessories for one duct: the one the printer says it has.
    let cooling_filter = p.on("support_cooling_filter");
    t.line("support_air_filtration", !cooling_filter);
    t.line("cooling_filter_enabled", cooling_filter);

    // "Multimaterial"
    t.line("wipe_tower_type", !is_bbl_printer);
    let supports_wipe_tower_2 = !is_bbl_printer && p.text("wipe_tower_type") == "type2";
    for key in [
        "enable_filament_ramming",
        "cooling_tube_retraction",
        "cooling_tube_length",
        "parking_pos_retraction",
        "extra_loading_move",
        "high_current_on_filament_swap",
    ] {
        t.field(key, supports_wipe_tower_2);
    }
    let semm = p.on("single_extruder_multi_material");
    t.field("extruders_count", !semm);
    t.field("manual_filament_change", semm);
    let tools = Tools::of(&complete);
    t.line("multiace_purge_from_flush_volumes", tools.virtual_tools);
    t.field("purge_in_prime_tower", semm && supports_wipe_tower_2);
    t.field(
        "tool_change_on_wipe_tower",
        !semm && supports_wipe_tower_2 && extruders_count > 1,
    );
    t.field(
        "wait_for_temp_on_wipe_tower",
        !semm && supports_wipe_tower_2 && extruders_count > 1,
    );
    // Both rates time the dip of a consistent layer time's long waits too,
    // on any printer but a Bambu Lab one.
    for key in ["hotend_cooling_rate", "hotend_heating_rate"] {
        t.line(key, !is_bbl_printer);
        t.field(key, !is_bbl_printer);
    }
    t.line("tower_precool_max_time", !is_bbl_printer);
    t.field("tower_precool_max_time", tools.waits_on_tower());
    // The group's own rule (`build_unregular_pages`, "Wipe tower").
    t.field(
        "ramming_pressure_advance_value",
        p.on("enable_change_pressure_when_wiping"),
    );

    // "Extruder n"
    let use_firmware_retraction = p.on("use_firmware_retraction");
    let have_multiple_extruders = true;
    for i in 0..extruders_count {
        let mut field = |key: &str, enabled: bool| t.field(&format!("{key}#{i}"), enabled);
        let have_retract_length = p.number_at("retraction_length", i) > 0.0;
        field("retraction_length", !use_firmware_retraction);
        field(
            "retraction_minimum_travel",
            have_retract_length || use_firmware_retraction,
        );
        let retraction = have_retract_length || use_firmware_retraction;
        for key in ["z_hop", "retract_when_changing_layer"] {
            field(key, retraction);
        }
        let lifts = retraction && p.number_at("z_hop", i) > 0.0;
        for key in [
            "retract_lift_above",
            "retract_lift_below",
            "retract_lift_enforce",
        ] {
            field(key, lifts);
        }
        for key in [
            "retraction_speed",
            "deretraction_speed",
            "retract_restart_extra",
        ] {
            field(key, retraction && !use_firmware_retraction);
        }
        let wipe = retraction && p.on_at("wipe", i);
        // Before and after shares add up to at most 100% (Orca #11015);
        // the firmware's retraction is all before the wipe (Orca #17302).
        let split = wipe && !use_firmware_retraction;
        let full = |key: &str| (p.number_at(key, i) - 100.0).abs() < 1e-9;
        field("retract_before_wipe", split && !full("retract_after_wipe"));
        field("retract_after_wipe", split && !full("retract_before_wipe"));
        field("wipe_distance", wipe);
        field("retract_length_toolchange", have_multiple_extruders);
        let toolchange_retraction = p.number_at("retract_length_toolchange", i) > 0.0;
        field(
            "retract_restart_extra_toolchange",
            have_multiple_extruders && toolchange_retraction,
        );
        field(
            "long_retractions_when_cut",
            !use_firmware_retraction && p.number_at("enable_long_retraction_when_cut", 0) != 0.0,
        );
        field("travel_slope", p.at("z_hop_types", i) != "Normal Lift");
        t.line(
            &format!("retraction_distances_when_cut#{i}"),
            p.on_at("long_retractions_when_cut", i),
        );
    }

    // "Motion ability"
    let marlin_legacy = flavor == "marlin";
    let marlin_firmware = flavor == "marlin2";
    let klipper = flavor == "klipper";
    let reprap_firmware = flavor == "reprapfirmware";
    t.field(
        "machine_max_acceleration_travel",
        !marlin_legacy && !klipper,
    );
    t.line(
        "machine_max_acceleration_travel",
        !marlin_legacy && !klipper,
    );
    t.field("machine_max_junction_deviation", marlin_firmware);
    t.line("machine_max_junction_deviation", marlin_firmware);
    let enable_jerk = !marlin_firmware
        || complete
            .texts("machine_max_junction_deviation")
            .is_none_or(|values| {
                values
                    .iter()
                    .all(|value| value.trim().parse::<f64>().ok() == Some(0.0))
            });
    for key in [
        "machine_max_jerk_x",
        "machine_max_jerk_y",
        "machine_max_jerk_z",
        "machine_max_jerk_e",
    ] {
        t.field(key, enable_jerk);
    }
    t.field(
        "emit_machine_limits_to_gcode",
        marlin_legacy || marlin_firmware || reprap_firmware,
    );
    let resonance_avoidance = p.on("resonance_avoidance");
    t.field("min_resonance_avoidance_speed", resonance_avoidance);
    t.field("max_resonance_avoidance_speed", resonance_avoidance);
    let input_shaping_compatible =
        (marlin_firmware || reprap_firmware || klipper) && !is_bbl_printer;
    for key in [
        "input_shaping_emit",
        "input_shaping_type",
        "input_shaping_freq_x",
        "input_shaping_freq_y",
        "input_shaping_damp_x",
        "input_shaping_damp_y",
    ] {
        t.line(key, input_shaping_compatible);
    }
    if input_shaping_compatible {
        let emit = klipper || p.on("emit_machine_limits_to_gcode");
        t.field("input_shaping_emit", emit);
        let shaping = emit && p.on("input_shaping_emit");
        t.field("input_shaping_type", shaping);
        t.field("input_shaping_freq_x", shaping);
        t.field("input_shaping_freq_y", shaping && !reprap_firmware);
        t.field("input_shaping_damp_x", shaping);
        t.field("input_shaping_damp_y", shaping && !reprap_firmware);
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(json: &str) -> Toggles {
        toggles(&Settings::from_json(json).unwrap())
    }

    #[test]
    fn each_extruder_has_its_own_rules() {
        let t = with(
            r#"{"nozzle_diameter": ["0.4", "0.4"], "retraction_length": ["0.8", "0"],
                "z_hop": ["0.4", "0.4"], "wipe": ["1", "1"]}"#,
        );
        assert!(!t.off("z_hop#0") && t.off("z_hop#1"));
        assert!(!t.off("retract_lift_above#0") && t.off("retract_lift_above#1"));
        assert!(!t.off("wipe_distance#0") && t.off("wipe_distance#1"));
    }

    #[test]
    fn firmware_retraction_greys_the_length() {
        let t = with(r#"{"nozzle_diameter": ["0.4"], "use_firmware_retraction": "1"}"#);
        assert!(t.off("retraction_length#0"));
        assert!(t.off("retraction_speed#0"));
        assert!(!t.off("z_hop#0"));
    }

    #[test]
    fn the_flavor_decides_the_motion_limits() {
        let klipper = with(r#"{"gcode_flavor": "klipper"}"#);
        assert!(klipper.hidden("machine_max_acceleration_travel"));
        assert!(klipper.hidden("machine_max_junction_deviation"));
        assert!(!klipper.hidden("input_shaping_type") && !klipper.off("input_shaping_emit"));
        let marlin2 =
            with(r#"{"gcode_flavor": "marlin2", "machine_max_junction_deviation": ["0.02", "0"]}"#);
        assert!(!marlin2.hidden("machine_max_junction_deviation"));
        assert!(marlin2.off("machine_max_jerk_x"));
        assert!(!marlin2.hidden("enable_power_loss_recovery"));
    }

    #[test]
    fn a_snapmaker_toolchanger_unloads_at_the_end() {
        let u1 = with(
            r#"{"printer_model": "Snapmaker U1", "single_extruder_multi_material": "0", "nozzle_diameter": ["0.4", "0.4", "0.4", "0.4"]}"#,
        );
        assert!(!u1.hidden("unload_filaments_at_end"));
        let one = with(r#"{"printer_model": "Snapmaker U1", "nozzle_diameter": ["0.4"]}"#);
        assert!(one.hidden("unload_filaments_at_end"));
    }

    #[test]
    fn rows_of_the_newer_settings() {
        let u1 = r#""printer_model": "Snapmaker U1", "nozzle_diameter": ["0.4", "0.4"],
            "wipe_tower_type": "type2", "single_extruder_multi_material": "0""#;
        // A tool to level with, where there are several.
        let one = with(r#"{"nozzle_diameter": ["0.4"]}"#);
        assert!(one.hidden("bed_leveling_tool"));
        let two = with(&format!("{{{u1}}}"));
        assert!(!two.hidden("bed_leveling_tool"));
        // The accessory on the duct: one or the other.
        assert!(one.hidden("cooling_filter_enabled") && !one.hidden("support_air_filtration"));
        let filter = with(r#"{"support_cooling_filter": "1"}"#);
        assert!(!filter.hidden("cooling_filter_enabled"));
        assert!(filter.hidden("support_air_filtration"));
        // The wait on the tower: read with pre-heating on a tool changer
        // with a Type 2 tower, no row of a Bambu Lab printer's.
        assert!(!two.hidden("tower_precool_max_time") && two.off("tower_precool_max_time"));
        assert!(!two.off("hotend_cooling_rate") && !two.off("hotend_heating_rate"));
        assert!(!two.hidden("hotend_heating_rate"));
        let heats = with(&format!(r#"{{{u1}, "enable_pre_heating": "1"}}"#));
        assert!(!heats.off("tower_precool_max_time") && !heats.off("hotend_cooling_rate"));
        let bambu = with(
            r#"{"printer_model": "Bambu Lab H2D", "nozzle_diameter": ["0.4", "0.4"],
                "enable_pre_heating": "1"}"#,
        );
        assert!(bambu.hidden("tower_precool_max_time") && bambu.hidden("hotend_cooling_rate"));
        assert!(bambu.hidden("hotend_heating_rate"));
        // More tools than heads.
        assert!(two.hidden("multiace_purge_from_flush_volumes"));
        let ace = with(&format!(
            r#"{{{u1}, "physical_extruder_map": ["0", "1", "0", "1"], "enable_pre_heating": "1"}}"#
        ));
        assert!(!ace.hidden("multiace_purge_from_flush_volumes"));
        assert!(ace.off("tower_precool_max_time"));
        // The firmware's retraction is all before the wipe.
        let wipes = r#""wipe": ["1"], "retraction_length": ["1"]"#;
        assert!(!with(&format!("{{{wipes}}}")).off("retract_before_wipe#0"));
        let firmware = with(&format!(r#"{{{wipes}, "use_firmware_retraction": "1"}}"#));
        assert!(firmware.off("retract_before_wipe#0") && firmware.off("retract_after_wipe#0"));
        assert!(!firmware.off("wipe_distance#0"));
    }

    #[test]
    fn every_option_the_reference_toggles_has_a_rule() {
        crate::api::settings::rules::tests::ruled_as_in_tab_cpp(
            &["void TabPrinter::toggle_options()"],
            &with(r#"{"gcode_flavor": "marlin2"}"#),
            &[],
        );
    }
}
