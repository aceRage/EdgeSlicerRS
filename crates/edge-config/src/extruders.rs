//! The number of extruders of a printer: how many entries its
//! `nozzle_diameter` has, and every other list with a value for each
//! extruder made as long (PrintConfig.cpp
//! `DynamicPrintConfig::set_num_extruders`, called by the printer page's
//! "Extruders", Tab.cpp `TabPrinter::extruders_count_changed`).

use crate::{Settings, Value, reference_defaults, variants::PRINTER_EXTRUDER_VARIANT_KEYS};

/// The most extruders a printer may have (libslic3r.h
/// `MAXIMUM_EXTRUDER_NUMBER`).
pub const MOST_EXTRUDERS: usize = 64;

/// The settings with a value for each extruder (PrintConfig.cpp
/// `init_extruder_option_keys`), but for `default_filament_profile`, which
/// is the preset's list of filaments and keeps its length there as here.
pub const EXTRUDER_KEYS: [&str; 28] = [
    "nozzle_diameter",
    "min_layer_height",
    "max_layer_height",
    "extruder_offset",
    "retraction_length",
    "z_hop",
    "z_hop_types",
    "z_hop_when_prime",
    "travel_slope",
    "retract_lift_above",
    "retract_lift_below",
    "retract_lift_enforce",
    "retraction_speed",
    "deretraction_speed",
    "retract_before_wipe",
    "retract_after_wipe",
    "retract_restart_extra",
    "retraction_minimum_travel",
    "wipe",
    "wipe_distance",
    "retract_when_changing_layer",
    "retract_length_toolchange",
    "retract_restart_extra_toolchange",
    "extruder_colour",
    "retraction_distances_when_cut",
    "long_retractions_when_cut",
    "nozzle_volume_type",
    "tool_part_fan_name",
];

/// How a printer lays out its values for each (extruder, nozzle variant),
/// which goes with the number of extruders.
pub const LAYOUT_KEYS: [&str; 3] = [
    "printer_extruder_id",
    "printer_extruder_variant",
    "extruder_variant_list",
];

fn list(settings: &Settings, key: &str) -> Vec<String> {
    match settings.unnoted(key) {
        Some(Value::Many(list)) => list.clone(),
        Some(Value::One(one)) => vec![one.clone()],
        None => Vec::new(),
    }
}

/// How many extruders a printer has: one for each `nozzle_diameter`.
pub fn extruder_count(printer: &Settings) -> usize {
    list(printer, "nozzle_diameter").len().max(1)
}

/// Where each extruder's values are in a printer's lists with a value for
/// each (extruder, nozzle variant), the first extruder's first; none on a
/// printer with one value for each extruder (PrintConfig.cpp
/// `printer_extruder_variant_slots`).
fn variant_slots(printer: &Settings) -> Vec<Vec<usize>> {
    let ids = list(printer, "printer_extruder_id");
    if ids.is_empty() || ids.len() != list(printer, "printer_extruder_variant").len() {
        return Vec::new();
    }
    let mut slots: Vec<Vec<usize>> = Vec::new();
    for (slot, id) in ids.iter().enumerate() {
        match id.trim().parse::<usize>() {
            Ok(id) if id == slots.len() + 1 => slots.push(vec![slot]),
            Ok(id) if id == slots.len() && id > 0 => slots[id - 1].push(slot),
            _ => return Vec::new(),
        }
    }
    match slots.len() == ids.len() {
        true => Vec::new(),
        false => slots,
    }
}

/// Gives a printer `count` extruders (1 to [`MOST_EXTRUDERS`]): each of
/// its lists with a value for each extruder is cut on the right, or goes on
/// with the first extruder's value. A list it does not have is made of the
/// reference's default. On a printer that keeps a value for each
/// (extruder, nozzle variant), an extruder's values stay together: the ones
/// left keep theirs, an added one gets all of the first's.
///
/// A printer with that many extruders is left as it is.
pub fn set_extruder_count(printer: &mut Settings, count: usize) {
    let count = count.clamp(1, MOST_EXTRUDERS);
    if count == list(printer, "nozzle_diameter").len() {
        return;
    }
    let slots = variant_slots(printer);
    let slot_count: usize = slots.iter().map(Vec::len).sum();
    let own = |extruder: usize| slots.get(extruder).unwrap_or(&slots[0]);
    let kept: Vec<usize> = match slots.is_empty() {
        true => Vec::new(),
        false => (0..count).flat_map(|at| own(at).clone()).collect(),
    };
    let by_slot = |list: &[String]| kept.iter().map(|slot| list[*slot].clone()).collect();
    for key in EXTRUDER_KEYS {
        let mut values = list(printer, key);
        if slot_count > 0
            && values.len() == slot_count
            && PRINTER_EXTRUDER_VARIANT_KEYS.contains(&key)
        {
            // Of as many extruders already (its nozzles alone were not).
            if slots.len() != count {
                printer.insert(key, Value::Many(by_slot(&values)));
            }
            continue;
        }
        if values.is_empty() {
            values = list(reference_defaults(), key);
        }
        let first = values.first().cloned().unwrap_or_default();
        values.resize(count, first);
        printer.insert(key, Value::Many(values));
    }
    if slot_count > 0 && slots.len() != count {
        let variants = by_slot(&list(printer, "printer_extruder_variant"));
        printer.insert("printer_extruder_variant", Value::Many(variants));
        let ids = (0..count)
            .flat_map(|at| vec![(at + 1).to_string(); own(at).len()])
            .collect();
        printer.insert("printer_extruder_id", Value::Many(ids));
        let mut each = list(printer, "extruder_variant_list");
        if each.len() == slots.len() {
            each.resize(count, each[0].clone());
            printer.insert("extruder_variant_list", Value::Many(each));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn printer(json: &str) -> Settings {
        Settings::from_json(json).unwrap()
    }

    #[test]
    fn a_list_goes_on_with_the_first_extruders_value_and_is_cut_on_the_right() {
        let mut two = printer(
            r#"{"nozzle_diameter": ["0.6", "0.4"], "retraction_length": ["0.8", "1.2"],
                "extruder_offset": ["1x2", "3x4"], "default_filament_profile": ["PLA"],
                "machine_max_jerk_x": ["9", "8"]}"#,
        );
        let was = two.clone();
        set_extruder_count(&mut two, 2);
        assert_eq!(two, was, "as many as it has: untouched");
        set_extruder_count(&mut two, 4);
        assert_eq!(extruder_count(&two), 4);
        assert_eq!(list(&two, "nozzle_diameter"), ["0.6", "0.4", "0.6", "0.6"]);
        assert_eq!(
            list(&two, "retraction_length"),
            ["0.8", "1.2", "0.8", "0.8"]
        );
        assert_eq!(list(&two, "extruder_offset"), ["1x2", "3x4", "1x2", "1x2"]);
        assert_eq!(list(&two, "default_filament_profile"), ["PLA"]);
        assert_eq!(list(&two, "machine_max_jerk_x"), ["9", "8"]);
        // One the preset does not say: the reference's default for each.
        let default = list(reference_defaults(), "z_hop")[0].clone();
        assert_eq!(list(&two, "z_hop"), vec![default; 4]);
        for key in EXTRUDER_KEYS {
            assert_eq!(list(&two, key).len(), 4, "{key}");
        }
        set_extruder_count(&mut two, 1);
        assert_eq!(list(&two, "retraction_length"), ["0.8"]);
        assert_eq!(list(&two, "extruder_offset"), ["1x2"]);
    }

    #[test]
    fn an_extruders_nozzle_variants_stay_together() {
        // Two extruders, the first with two variants, the second with three.
        let text = r#"{"nozzle_diameter": ["0.4", "0.4"],
            "printer_extruder_id": ["1", "1", "2", "2", "2"],
            "printer_extruder_variant": ["A", "B", "A", "B", "C"],
            "extruder_variant_list": ["A,B", "A,B,C"],
            "retraction_length": ["1", "2", "3", "4", "5"], "z_hop_when_prime": ["1", "0"]}"#;
        let mut one = printer(text);
        set_extruder_count(&mut one, 1);
        assert_eq!(list(&one, "retraction_length"), ["1", "2"]);
        assert_eq!(list(&one, "printer_extruder_id"), ["1", "1"]);
        assert_eq!(list(&one, "printer_extruder_variant"), ["A", "B"]);
        assert_eq!(list(&one, "extruder_variant_list"), ["A,B"]);
        assert_eq!(list(&one, "z_hop_when_prime"), ["1"]);
        let mut three = printer(text);
        set_extruder_count(&mut three, 3);
        assert_eq!(
            list(&three, "retraction_length"),
            ["1", "2", "3", "4", "5", "1", "2"]
        );
        let ids = list(&three, "printer_extruder_id");
        assert_eq!(ids, ["1", "1", "2", "2", "2", "3", "3"]);
        assert_eq!(
            list(&three, "extruder_variant_list"),
            ["A,B", "A,B,C", "A,B"]
        );
    }

    #[test]
    fn the_count_stays_within_what_a_printer_may_have() {
        let mut one = printer(r#"{"nozzle_diameter": ["0.4"]}"#);
        set_extruder_count(&mut one, 0);
        assert_eq!(extruder_count(&one), 1);
        set_extruder_count(&mut one, 500);
        assert_eq!(extruder_count(&one), MOST_EXTRUDERS);
    }
}
