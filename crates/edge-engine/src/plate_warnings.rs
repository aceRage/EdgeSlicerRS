//! What the reference warns of before it slices, by the settings alone
//! (Print.cpp `Print::validate`, its `warn`), and one it finds in the
//! filaments that were used (GCodeProcessor.cpp `update_slice_warnings`).
//! None of it stops a slice. Settings are looked at unnoted, as
//! [`crate::unfollowed`] does: saying something of one does not follow it.

use edge_config::{Settings, Value};

use crate::OwnObject;
use crate::layering::object_settings;
use crate::warnings::{Grip, Motion, Warning};

/// The first entry of a setting, as a number is read by the reference's
/// `values.front()`.
fn first<'a>(settings: &'a Settings, key: &str) -> Option<&'a str> {
    match settings.unnoted(key)? {
        Value::One(text) => Some(text.trim()),
        Value::Many(texts) => texts.first().map(|text| text.trim()),
    }
}

/// A number, a percentage of what it is set over
/// (`ConfigBase::get_abs_value`).
fn number(settings: &Settings, key: &str) -> Option<f64> {
    let text = first(settings, key)?;
    let Some(share) = text.strip_suffix('%') else {
        return text.parse().ok();
    };
    let over = match key {
        "bridge_acceleration" => "outer_wall_acceleration",
        "sparse_infill_acceleration" | "internal_solid_infill_acceleration" => {
            "default_acceleration"
        }
        "first_layer_travel_acceleration" => "travel_acceleration",
        _ => return None,
    };
    Some(share.trim().parse::<f64>().ok()? * number(settings, over)? / 100.0)
}

fn on(settings: &Settings, key: &str) -> bool {
    matches!(first(settings, key), Some("1" | "true"))
}

/// The first of `keys` set above `limit`.
fn above(settings: &Settings, keys: &[&'static str], limit: f64) -> Option<&'static str> {
    (keys.iter().copied()).find(|key| number(settings, key).is_some_and(|set| set > limit))
}

/// Jerk, junction deviation and acceleration above what the printer takes:
/// one warning at most, travel's in the place of the others'.
fn motion(settings: &Settings) -> Option<Warning> {
    let said = |of, key| Some(Warning::Motion { of, key });
    let flavor = first(settings, "gcode_flavor");
    let deviation = number(settings, "machine_max_junction_deviation").unwrap_or(0.0);
    let set = |key: &str| number(settings, key).unwrap_or(0.0);
    // The reference goes on to the accelerations only where the jerk is in
    // order, but after a junction deviation that is not.
    let mut found = None;
    let mut jerky = false;
    if flavor == Some("marlin2") && deviation > 0.0 {
        if set("default_junction_deviation") > deviation {
            found = said(Motion::Deviation, "default_junction_deviation");
        }
    } else {
        let slow = ["outer_wall_jerk", "inner_wall_jerk", "default_jerk"];
        if let Some(key) = slow.into_iter().find(|key| set(key) == 1.0) {
            (found, jerky) = (said(Motion::LowJerk, key), true);
        } else if set("default_jerk") > 0.0
            && let (Some(x), Some(y)) = (
                number(settings, "machine_max_jerk_x"),
                number(settings, "machine_max_jerk_y"),
            )
            && let Some(key) = above(
                settings,
                &[
                    "default_jerk",
                    "outer_wall_jerk",
                    "inner_wall_jerk",
                    "infill_jerk",
                    "top_surface_jerk",
                    "initial_layer_jerk",
                    "travel_jerk",
                ],
                x.min(y),
            )
        {
            (found, jerky) = (said(Motion::Jerk, key), true);
        }
    }
    let most = set("machine_max_acceleration_extruding");
    if jerky || set("default_acceleration") <= 0.0 || most <= 0.0 {
        return found;
    }
    let apart = matches!(flavor, Some("repetier" | "marlin2" | "reprapfirmware"));
    let printing = [
        "default_acceleration",
        "inner_wall_acceleration",
        "outer_wall_acceleration",
        "bridge_acceleration",
        "initial_layer_acceleration",
        "sparse_infill_acceleration",
        "internal_solid_infill_acceleration",
        "top_surface_acceleration",
    ];
    let travel = ["travel_acceleration", "first_layer_travel_acceleration"];
    if let Some(key) = above(settings, &printing, most) {
        found = said(Motion::Acceleration, key);
    } else if !apart && let Some(key) = above(settings, &travel, most) {
        found = said(Motion::Acceleration, key);
    }
    let most = set("machine_max_acceleration_travel");
    if apart
        && most > 0.0
        && let Some(key) = above(settings, &travel, most)
    {
        found = said(Motion::Travel, key);
    }
    found
}

/// Whether supports are wanted on an object that has none
/// (`PrintObject::has_support`).
fn paint_without_supports(settings: &Settings, own: &OwnObject) -> bool {
    let supported = on(settings, "enable_support")
        || number(settings, "enforce_support_layers").is_some_and(|layers| layers > 0.0);
    let enforcers = (own.volumes.iter())
        .any(|volume| volume.kind == edge_3mf::PartKind::SupportEnforcer)
        || (own.support_paint.iter()).any(|(_, kind)| *kind == edge_3mf::SeamPaint::Enforcer);
    !supported && enforcers
}

/// Whether infill with these settings is laid so often over itself at each
/// crossing that it may lay too much.
fn crosses(settings: &Settings) -> bool {
    first(settings, "sparse_infill_strategy") == Some("crossing")
        && number(settings, "fill_multiline").is_some_and(|lines| lines > 3.0)
        && matches!(
            first(settings, "sparse_infill_pattern"),
            Some(
                "grid"
                    | "triangles"
                    | "tri-hexagon"
                    | "cubic"
                    | "quartercubic"
                    | "adaptivecubic"
                    | "supportcubic"
            )
        )
        && first(settings, "sparse_infill_density")
            .and_then(|text| text.trim_end_matches('%').trim().parse::<f64>().ok())
            .is_some_and(|density| density > 0.0 && density < 100.0)
}

/// Whether organic trees are to have walls and a pattern that do not go
/// together.
fn trees_with_both(settings: &Settings) -> bool {
    (on(settings, "enable_support"))
        && first(settings, "support_type").is_some_and(|kind| kind.starts_with("tree"))
        && matches!(
            first(settings, "support_style"),
            None | Some("default" | "organic")
        )
        && number(settings, "tree_support_wall_count").is_some_and(|walls| walls > 1.0)
        && !matches!(
            first(settings, "support_base_pattern"),
            None | Some("default" | "hollow")
        )
}

/// How hard a nozzle is (`resources/info/nozzle_info.json`), by its own
/// `nozzle_hrc` or what it is made of; none where neither says.
fn hardness(settings: &Settings) -> Option<f64> {
    let own = number(settings, "nozzle_hrc").filter(|hrc| *hrc > 0.0);
    own.or_else(|| match first(settings, "nozzle_type")? {
        "hardened_steel" => Some(55.0),
        "stainless_steel" => Some(20.0),
        "brass" => Some(2.0),
        _ => None,
    })
}

/// The entry of filament `filament`, from 1, or the first where the list is
/// shorter.
fn entry(settings: &Settings, key: &str, filament: usize) -> Option<f64> {
    text_of(settings, key, filament)?.parse().ok()
}

fn text_of<'a>(settings: &'a Settings, key: &str, filament: usize) -> Option<&'a str> {
    let texts = match settings.unnoted(key)? {
        Value::One(text) => std::slice::from_ref(text),
        Value::Many(texts) => texts.as_slice(),
    };
    let at = filament.checked_sub(1)?;
    Some(texts.get(at).or(texts.first())?.trim())
}

/// How the filaments hold on to the smooth or the graphic effect plate,
/// where that wants a word: `evaluate_graphic_effect_bed_filament_mismatch`
/// and `evaluate_pei_bed_filament_mismatch_tpu` and `_not_pla` of
/// FilamentHotBedNozzleRules.cpp, by the lists of
/// `filament_hot_bed_nozzles.json` (which names no nozzle).
fn grip(settings: &Settings, used: &[usize]) -> Option<Grip> {
    let kinds = || {
        (used.iter())
            .filter_map(|filament| text_of(settings, "filament_type", *filament))
            .filter(|kind| !kind.is_empty())
            .map(str::to_ascii_uppercase)
    };
    let pla = |kind: &String| kind.contains("PLA");
    let tpu = |kind: &String| kind.contains("TPU");
    match first(settings, "curr_bed_type")? {
        "Graphic Effect Plate" => kinds()
            .any(|kind| !pla(&kind) && !tpu(&kind))
            .then_some(Grip::Slips),
        "High Temp Plate" if kinds().any(|kind| tpu(&kind)) => Some(Grip::Strong),
        "High Temp Plate" => kinds().any(|kind| !pla(&kind)).then_some(Grip::Weak),
        _ => None,
    }
}

/// The highest temperature the bed is told to take in a file, in whole
/// degrees; 0 where it is told none (GCodeProcessor.cpp `process_M140`,
/// `process_M190`).
fn hottest_bed(gcode: &[u8]) -> i64 {
    let told = gcode.split(|byte| *byte == b'\n').filter_map(|line| {
        let line = line.trim_ascii_start();
        if !line.starts_with(b"M140") && !line.starts_with(b"M190") {
            return None;
        }
        let code = std::str::from_utf8(line.split(|byte| *byte == b';').next()?).ok()?;
        let mut words = code.split_whitespace();
        if !matches!(words.next(), Some("M140" | "M190")) {
            return None;
        }
        let degrees: f64 = words
            .find_map(|word| word.strip_prefix('S'))?
            .parse()
            .ok()?;
        Some(degrees as i64)
    });
    told.max().unwrap_or(0)
}

/// The filaments of `used`, from 1, that soften at what the bed is heated to
/// in the file: in a closed printer they may clog the nozzle
/// (GCodeProcessor.cpp `update_slice_warnings`, its first).
pub(crate) fn softened(
    settings: &Settings,
    used: &[usize],
    gcode: &[u8],
    names: crate::Names<'_>,
) -> Option<Warning> {
    let bed = hottest_bed(gcode);
    let soft: Vec<usize> = (used.iter())
        .filter(|filament| {
            entry(settings, "temperature_vitrification", **filament)
                .map(|degrees| degrees as i64)
                .is_some_and(|degrees| degrees != 0 && bed != 0 && bed >= degrees)
        })
        .map(|filament| names.of(*filament))
        .collect();
    (!soft.is_empty()).then_some(Warning::Softens(soft))
}

/// Counterbore holes bridged in strips, which are laid in loops
/// (Print.cpp `validate`).
fn strips_in_loops(settings: &Settings) -> bool {
    first(settings, "counterbore_hole_bridging") == Some("partiallybridge")
        && matches!(
            first(settings, "bridge_pattern"),
            Some("contourconcentric" | "spiralinset")
        )
}

/// What there is to say of a plate printed in the filaments `used`, from 1,
/// with a prime tower or without: each with the object it is said of.
pub(crate) fn of_plate(
    settings: &Settings,
    objects: &[(String, Option<&OwnObject>)],
    used: &[usize],
    tower: bool,
    names: crate::Names<'_>,
) -> Vec<(usize, Warning)> {
    let entry = |key: &str, filament: usize| entry(settings, key, filament);
    let mut found: Vec<(usize, Warning)> = Vec::new();
    for (at, (name, own)) in objects.iter().enumerate() {
        let theirs;
        let object: &Settings = match own {
            Some(own) => {
                theirs = object_settings(settings, &own.settings);
                &theirs
            }
            None => settings,
        };
        if own.is_some_and(|own| paint_without_supports(object, own)) {
            found.push((at, Warning::PaintWithoutSupports));
        }
        if trees_with_both(object) {
            found.push((at, Warning::TreeWalls));
        }
        let parts = (own.iter()).flat_map(|own| {
            let volumes = own.volumes.iter().map(|volume| &volume.settings);
            volumes.chain(own.ranges.iter().map(|range| &range.settings))
        });
        let each: Vec<Settings> = parts.map(|own| object_settings(object, own)).collect();
        let any = |what: fn(&Settings) -> bool| what(object) || each.iter().any(what);
        if any(crosses) {
            found.push((at, Warning::Crossing { name: name.clone() }));
        }
        if any(strips_in_loops) {
            found.push((at, Warning::BridgedInLoops));
        }
    }
    if tower {
        let across: Vec<f64> = (used.iter())
            .filter_map(|filament| entry("filament_diameter", *filament))
            .collect();
        if let Some(one) = across.first()
            && across.iter().any(|other| ((other - one) / one).abs() > 0.1)
        {
            found.push((0, Warning::Diameters));
        }
    }
    if tower
        && first(settings, "wipe_tower_type") == Some("type1")
        && !first(settings, "change_filament_gcode")
            .is_some_and(|gcode| gcode.contains("flush_length"))
    {
        found.push((0, Warning::FlushNotAskedFor));
    }
    found.extend(grip(settings, used).map(|grip| (0, Warning::Plate(grip))));
    found.extend(motion(settings).map(|warning| (0, warning)));
    if on(settings, "precise_outer_wall")
        && matches!(
            first(settings, "wall_sequence"),
            Some("outer wall/inner wall" | "inner-outer-inner wall")
        )
    {
        found.push((0, Warning::PreciseWall));
    }
    if let Some(nozzle) = hardness(settings) {
        let harder: Vec<usize> = (used.iter())
            .filter(|filament| {
                entry("required_nozzle_HRC", **filament).is_some_and(|hrc| hrc > nozzle)
            })
            .map(|filament| names.of(*filament))
            .collect();
        if !harder.is_empty() {
            found.push((0, Warning::SoftNozzle(harder)));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_type_1_tower_nothing_is_flushed_into_is_told_of() {
        let said = |kind: &str, gcode: &str, tower: bool| {
            let settings = Settings::from_json(&format!(
                r#"{{"wipe_tower_type": "{kind}", "change_filament_gcode": "{gcode}"}}"#
            ))
            .unwrap();
            let names = crate::Names::default();
            let said = of_plate(&settings, &[], &[1, 2], tower, names);
            said == [(0, Warning::FlushNotAskedFor)]
        };
        let plain = "T[next_extruder]";
        assert!(said("type1", plain, true));
        assert!(!said("type1", "G1 E{flush_length}", true));
        assert!(!said("type2", plain, true));
        assert!(!said("type1", plain, false), "no tower");
    }
}
