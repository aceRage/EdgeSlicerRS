//! An object's own values in place of its filament's (`obj_*`,
//! PrintObjectOverflowConfig; GCode/ObjectFilamentOverrides.cpp).
//!
//! Each stands for the filament's setting of the same name without `obj_`,
//! for the filament `obj_override_filament` names, or all that print the
//! object with 0. Below 0, and "follow", the filament's holds. The object's
//! brim, skirt and supports go by them as its walls and fill do; the prime
//! tower, a skirt round everything and the filament changes do not.

use std::borrow::Cow;

use crate::{Settings, Value};

/// The filament the others are for, from 1; 0 for all.
pub const FILAMENT: &str = "obj_override_filament";

/// The change of the nozzle's temperature, in degrees; 0 for none.
pub const TEMPERATURE: &str = "obj_nozzle_temperature_delta";

/// Those a retraction by the printer's firmware leaves out: the printer has
/// its own (`use_firmware_retraction`).
const OF_FIRMWARE: [&str; 3] = [
    "obj_retraction_length",
    "obj_retraction_speed",
    "obj_deretraction_speed",
];

/// The values that stand for a filament's setting as it is named.
const VALUES: [&str; 29] = [
    "obj_z_hop",
    "obj_z_hop_types",
    "obj_retract_lift_above",
    "obj_retract_lift_below",
    "obj_retraction_length",
    "obj_retraction_speed",
    "obj_deretraction_speed",
    "obj_retraction_minimum_travel",
    "obj_wipe",
    "obj_wipe_distance",
    "obj_retract_before_wipe",
    "obj_filament_max_volumetric_speed",
    "obj_pressure_advance",
    "obj_fan_min_speed",
    "obj_fan_max_speed",
    "obj_fan_cooling_layer_time",
    "obj_additional_cooling_fan_speed",
    "obj_optional_cooling_fan_speed",
    "obj_overhang_fan_speed",
    "obj_overhang_fan_threshold",
    "obj_internal_bridge_fan_speed",
    "obj_support_material_interface_fan_speed",
    "obj_ironing_fan_speed",
    "obj_close_fan_the_first_x_layers",
    "obj_full_fan_speed_layer",
    "obj_slow_down_layer_time",
    "obj_slow_down_min_speed",
    "obj_dont_slow_down_outer_wall",
    "obj_slow_down_for_layer_cooling",
];

/// Whether a change of temperature is made within the layers objects share,
/// waiting for nothing.
pub const IN_LAYERS: &str = "obj_temperature_change_in_layers";

/// Whether `key` is one of an object's own in its filament's place.
pub fn is_one(key: &str) -> bool {
    VALUES.contains(&key) || [FILAMENT, TEMPERATURE, IN_LAYERS].contains(&key)
}

/// What `key` is set to, as the filament's setting writes it; none where it
/// follows the filament.
fn set<'a>(settings: &'a Settings, key: &str) -> Option<&'a str> {
    let text = settings.text(key)?.trim();
    match text {
        "follow" | "" => None,
        "on" => Some("1"),
        "off" => Some("0"),
        _ => match text.trim_end_matches('%').trim().parse::<f64>() {
            Ok(value) if value < 0.0 => None,
            _ => Some(text),
        },
    }
}

/// Whether two objects' settings put the same in the filaments' place.
pub fn alike(a: &Settings, b: &Settings) -> bool {
    let of = |settings| {
        let filament = is_for_all(settings)
            .then_some("0")
            .or(settings.text(FILAMENT));
        let own = chosen(settings);
        let degrees = degrees(settings);
        let filament = filament.filter(|_| !own.is_empty() || degrees != 0);
        let inside = (degrees != 0).then(|| settings.text(IN_LAYERS).map(str::trim));
        (own, degrees, inside, filament.map(str::trim))
    };
    of(a) == of(b)
}

/// Whether what the object sets is for every filament that prints it.
fn is_for_all(settings: &Settings) -> bool {
    (settings.text(FILAMENT))
        .and_then(|own| own.trim().parse::<i64>().ok())
        .is_none_or(|own| own <= 0)
}

/// Whether how far or when the filament is pulled back, or how the nozzle
/// is lifted, is among what the object sets (ObjectFilamentOverrides.cpp
/// `changes_retraction_or_lift`).
pub fn travels(settings: &Settings) -> bool {
    const KEYS: [&str; 5] = [
        "obj_retraction_length",
        "obj_retraction_minimum_travel",
        "obj_z_hop",
        "obj_retract_lift_above",
        "obj_retract_lift_below",
    ];
    (chosen(settings).iter()).any(|(key, _)| KEYS.contains(&&**key))
}

/// What the object sets of its fans, and what of how it is slowed down.
pub fn cooling(settings: &Settings) -> [Vec<(String, String)>; 2] {
    const SLOWS: [&str; 4] = [
        "obj_slow_down_layer_time",
        "obj_slow_down_min_speed",
        "obj_dont_slow_down_outer_wall",
        "obj_slow_down_for_layer_cooling",
    ];
    let own: Vec<(String, String)> = (chosen(settings).into_iter())
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    let (slows, others): (Vec<_>, Vec<_>) =
        (own.into_iter()).partition(|(key, _)| SLOWS.contains(&&**key));
    let fans = (others.into_iter())
        .filter(|(key, _)| key.contains("fan"))
        .collect();
    [fans, slows]
}

/// How many degrees the object asks its nozzle to be hotter, colder below 0.
pub fn degrees(settings: &Settings) -> i64 {
    (settings.text(TEMPERATURE))
        .and_then(|own| own.trim().parse::<f64>().ok())
        .map_or(0, |own| own.round() as i64)
}

/// Whether what the object sets is for `filament`, from 0.
pub fn is_for(settings: &Settings, filament: usize) -> bool {
    is_for_all(settings)
        || (settings.text(FILAMENT))
            .and_then(|own| own.trim().parse::<usize>().ok())
            .is_some_and(|own| own == filament + 1)
}

/// Those of the settings that stand in a filament's place, by the object's
/// name for each, whichever filament they are for. The temperature is not
/// among them.
pub fn chosen(settings: &Settings) -> Vec<(&'static str, &str)> {
    (VALUES.iter())
        .filter_map(|key| Some((*key, set(settings, key)?)))
        .collect()
}

/// The settings an object prints with in `filament`, from 0: its own values
/// in the place of the filament's. `settings` hold the object's.
pub fn applied(settings: &Settings, filament: usize) -> Cow<'_, Settings> {
    let mut own = Cow::Borrowed(settings);
    if !is_for(settings, filament) {
        return own;
    }
    let firmware = matches!(settings.flag("use_firmware_retraction"), Ok(Some(true)));
    for (key, value) in chosen(settings) {
        if firmware && OF_FIRMWARE.contains(&key) {
            continue;
        }
        let theirs = &key["obj_".len()..];
        let own = own.to_mut();
        // The filament's own retraction would come before it.
        own.remove(&format!("filament_{theirs}"));
        let mut entries = settings.texts(theirs).unwrap_or(&[]).to_vec();
        let first = entries.first().cloned().unwrap_or_else(|| value.to_owned());
        if entries.len() <= filament {
            entries.resize(filament + 1, first);
        }
        value.clone_into(&mut entries[filament]);
        own.insert(theirs, Value::Many(entries));
    }
    own
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(own: &str) -> Settings {
        Settings::from_json(&format!(
            r#"{{"filament_retraction_length": ["nil", "1.2"], "retraction_length": ["0.8"],
                "wipe": ["0"], "fan_max_speed": ["100", "60"],
                "filament_max_volumetric_speed": ["21", "12"], {own}}}"#
        ))
        .unwrap()
    }

    #[test]
    fn an_objects_values_stand_in_its_filaments_place() {
        let own = settings(
            r#""obj_retraction_length": "2", "obj_wipe": "on", "obj_fan_max_speed": "0",
               "obj_filament_max_volumetric_speed": "5", "obj_z_hop": "-1", "obj_z_hop_types": "follow""#,
        );
        let second = applied(&own, 1);
        let entry = |key: &str| second.texts(key).and_then(|own| own.get(1)).cloned();
        assert_eq!(entry("retraction_length").as_deref(), Some("2"));
        assert_eq!(second.texts("filament_retraction_length"), None);
        assert_eq!(entry("wipe").as_deref(), Some("1"));
        assert_eq!(entry("fan_max_speed").as_deref(), Some("0"));
        assert_eq!(entry("filament_max_volumetric_speed").as_deref(), Some("5"));
        // What follows the filament is not touched.
        assert_eq!(second.get("z_hop"), None);
        assert_eq!(second.get("z_hop_types"), None);
        // Nor is another filament's.
        assert_eq!(second.texts("fan_max_speed").unwrap()[0], "100");
        assert!(matches!(
            applied(&settings(r#""obj_z_hop": "-1""#), 0),
            Cow::Borrowed(_)
        ));
    }

    #[test]
    fn they_can_be_for_one_filament_alone() {
        let own = settings(r#""obj_fan_max_speed": "30", "obj_override_filament": "2""#);
        assert!(matches!(applied(&own, 0), Cow::Borrowed(_)));
        assert_eq!(applied(&own, 1).texts("fan_max_speed").unwrap()[1], "30");
    }

    #[test]
    fn firmware_keeps_its_own_retraction() {
        let own = settings(
            r#""obj_retraction_length": "2", "obj_z_hop": "0.6", "use_firmware_retraction": "1""#,
        );
        let first = applied(&own, 0);
        assert_eq!(first.texts("retraction_length").unwrap(), ["0.8"]);
        assert_eq!(first.texts("z_hop").unwrap(), ["0.6"]);
    }
}
