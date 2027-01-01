//! Settings no stage reads yet: each is said when it is set to a value
//! that would change the print, so that a profile which asks for one is
//! not followed in silence. An entry goes when the stage that should
//! follow it does.
//!
//! The table holds, for each setting, the value at which the reference
//! does nothing with it (its default, for nearly all; for some, only
//! while another setting is on), taken from the reference's
//! PrintConfig.cpp and the code that reads it. A setting that only
//! matters with another on is listed under that one (`covers`): the note
//! on the one that turns it on says it all. Settings are looked at here
//! unnoted ([`Settings::unnoted`]): saying that a setting is not followed
//! is no reading of it for the print, and what a slice reads is how the
//! desktop app tells which settings change nothing ([`crate::followed`]).

use edge_config::{Settings, Value};

/// The value at which the reference does nothing with a setting.
#[derive(Clone, Copy, Debug)]
enum Off {
    /// This value: numbers compared as numbers (with or without `%`), a
    /// flag's 0 as false; every entry of a list.
    Is(&'static str),
    /// No text: empty, or every entry empty or 0.
    Blank,
}

/// A setting no stage reads, when it would change the print.
#[derive(Clone, Copy, Debug)]
struct Silent {
    key: &'static str,
    off: Off,
    /// Another setting it needs on (not at its value here) to change the
    /// print at all.
    with: Option<(&'static str, Off)>,
    /// What only changes the print with this one on, and so is said with it.
    covers: &'static [&'static str],
}

const fn silent(key: &'static str, off: Off) -> Silent {
    Silent {
        key,
        off,
        with: None,
        covers: &[],
    }
}

use Off::{Blank, Is};

/// What the reference does with each is in the comment over it (line
/// numbers in the pinned reference's `src/libslic3r`).
const SILENT: &[Silent] = &[
    // PostProcessor.cpp l.433: each line numbered once the file is made,
    // `N1 ` before the comments too. Left out: what reads a file back goes
    // by how a line begins (its time, layers, settings and pictures), and
    // finds none of them after that.
    silent("gcode_add_line_number", Is("0")),
    // GCodeProcessor.cpp l.1443: a second estimate, by the slower of a
    // Marlin printer's two sets of limits. Obsolete there: it is dropped
    // from every preset and project opened (PrintConfig.cpp
    // `handle_legacy`), so no file it makes of one has the estimate, and it
    // is not worked out here.
    Silent {
        with: Some(("gcode_flavor", Is("klipper"))),
        ..silent("silent_mode", Is("0"))
    },
    // Taken out of the reference with 2.4.9.15, for the wait of consistent
    // layer time (PrintConfig.cpp `handle_legacy`): a project or preset from
    // before may still ask for it.
    silent("min_layer_time_pause", Is("0")),
    // Speed and motion.
    // GCode.cpp `_extrude`: the speed of a wall that hangs fully over the
    // layer below and is not one straight line. 0 leaves it as it was.
    Silent {
        with: Some(("enable_overhang_speed", Is("0"))),
        ..silent("overhang_totally_speed", Is("0"))
    },
    // Flushing.
    // LightWallProtection.cpp: a solid band behind light walls, which
    // nothing is flushed into.
    Silent {
        with: Some(("flush_into_infill", Is("0"))),
        covers: &["flush_light_wall_depth", "flush_light_wall_brightness"],
        ..silent("flush_light_wall_protection", Is("0"))
    },
    // PrimeIntoModel.cpp: with the prime tower off, each tool primes in the
    // infill of its layer.
    Silent {
        with: Some(("flush_into_infill", Is("0"))),
        ..silent("toolchange_prime_in_model", Is("0"))
    },
    // EdgeSlicer's nozzle rack (ToolSlots.cpp); not in edge-config's lists
    // of settings.
    silent("extruder_rack_nozzle_diameter", Blank),
    silent("extruder_rack_nozzle_override", Blank),
    silent("filament_rack_nozzle_diameter", Blank),
    silent("filament_rack_nozzle_slot", Blank),
];

/// Two numbers or two texts alike, as the reference would read them.
fn alike(value: &str, off: &str) -> bool {
    let (value, off) = (value.trim(), off.trim());
    let number = |text: &str| text.strip_suffix('%').unwrap_or(text).parse::<f64>();
    value == off
        || matches!((number(value), number(off)), (Ok(x), Ok(y)) if x == y)
        || matches!(
            (value, off),
            ("1" | "true", "1" | "true") | ("0" | "false", "0" | "false")
        )
}

impl Off {
    /// Whether one entry is at the value that does nothing.
    fn holds(self, entry: &str) -> bool {
        match self {
            Is(off) => alike(entry, off),
            Blank => matches!(entry.trim(), "" | "0" | "\"\""),
        }
    }

    /// The value that does nothing, as the note gives it.
    fn shown(self) -> &'static str {
        match self {
            Is(off) => off,
            Blank => "",
        }
    }

    /// The first entry of `value` that would change the print, if any.
    fn first_on(self, value: &Value) -> Option<&str> {
        match value {
            Value::One(text) => (!self.holds(text)).then_some(text.as_str()),
            Value::Many(texts) => texts
                .iter()
                .map(String::as_str)
                .find(|text| !self.holds(text)),
        }
    }
}

/// A value as a note gives it: its first line, cut short when long.
fn quoted(value: &str) -> String {
    const LONG: usize = 40;
    let line = value.lines().next().unwrap_or("");
    let cut: String = line.chars().take(LONG).collect();
    if cut.len() < value.len() {
        format!("{cut}…")
    } else {
        cut
    }
}

/// The note for `key` set to `value`, where the print is made as with
/// `off`: one sentence for every setting.
fn note(key: &str, value: &str, off: Off) -> String {
    format!(
        "{key} \"{}\": not followed; the print is made as if it were \"{}\"",
        quoted(value),
        off.shown()
    )
}

/// The scripts a project would have its finished file put through
/// (GCode/PostProcessor.cpp) are programs of its author's choosing: they
/// are not run, and it is said.
fn scripts_note(settings: &Settings) -> Option<String> {
    let script = Off::Blank.first_on(settings.unnoted("post_process")?)?;
    Some(format!(
        "post_process \"{}\": post-processing scripts are not run; the file is as it was before them",
        quoted(script)
    ))
}

/// The nozzles of a rack and what the filaments are put on of them.
const RACKS: [&str; 4] = [
    "extruder_rack_nozzle_diameter",
    "extruder_rack_nozzle_override",
    "filament_rack_nozzle_diameter",
    "filament_rack_nozzle_slot",
];

/// `crate::pipeline::groups_onto_nozzles`, without leaving a mark of having
/// read them.
fn groups_onto_nozzles(settings: &Settings) -> bool {
    let mut own = Settings::default();
    for key in ["nozzle_diameter", "extruder_variant_list"] {
        if let Some(value) = settings.unnoted(key) {
            own.insert(key, value.clone());
        }
    }
    crate::pipeline::groups_onto_nozzles(&own)
}

/// What `settings` ask for that nothing follows.
pub(crate) fn notes(settings: &Settings) -> Vec<String> {
    SILENT
        .iter()
        .filter(|silent| {
            silent.with.is_none_or(|(other, off)| {
                (settings.unnoted(other)).is_some_and(|value| off.first_on(value).is_some())
            })
        })
        // Followed where filaments are grouped onto nozzles (`crate::rack`).
        .filter(|silent| !(RACKS.contains(&silent.key) && groups_onto_nozzles(settings)))
        .filter_map(|silent| {
            let value = settings.unnoted(silent.key)?;
            let on = silent.off.first_on(value)?;
            Some(note(silent.key, on, silent.off))
        })
        .chain(leveling_note(settings))
        .chain(scripts_note(settings))
        .collect()
}

/// A bed leveling tool that cannot be had, which the reference warns of
/// (GCode.cpp `_do_export`, RequiredPlaceholders.cpp): one the printer does
/// not have, or start G-code that does not ask for it.
fn leveling_note(settings: &Settings) -> Option<String> {
    let text = |key: &str| match settings.unnoted(key)? {
        Value::One(text) => Some(text.as_str()),
        Value::Many(entries) => entries.first().map(String::as_str),
    };
    let tool: i64 = text("bed_leveling_tool")?.trim().parse().ok()?;
    if tool == 0 {
        return None;
    }
    let tools = (settings.unnoted("nozzle_diameter")).map_or(1, |value| match value {
        Value::One(_) => 1,
        Value::Many(entries) => entries.len(),
    });
    let why = if !(1..=tools as i64).contains(&tool) {
        format!("the printer has {tools} tools")
    } else if !text("machine_start_gcode")
        .is_some_and(|gcode| gcode.contains("bed_leveling_extruder"))
    {
        "the start G-code does not use bed_leveling_extruder".to_owned()
    } else {
        return None;
    };
    Some(format!(
        "bed_leveling_tool \"{tool}\": {why}; the bed is leveled with the first tool that prints"
    ))
}

/// The patterns the reference offers for what is inside a wide stabilizer
/// (PrintConfig.cpp `stabilizer_infill_pattern`), which are those laid.
const STABILIZER_FILLS: [&str; 4] = ["rectilinear", "grid", "honeycomb", "gyroid"];

/// Side stabilizers of an object of the plate (each given by the settings it
/// has of its own) that are to be filled with another pattern than the
/// reference offers for them. A file may name any (the reference reads this
/// setting by the names of all its patterns, and lays some of them).
pub(crate) fn stabilizer_notes<'a>(
    settings: &Settings,
    objects: impl Iterator<Item = &'a [(String, String)]>,
) -> Vec<String> {
    let mut notes = Vec::new();
    for own in objects {
        let text = |key: &str| {
            let own = own.iter().rfind(|(name, _)| name == key);
            own.map(|(_, value)| value.as_str())
                .or_else(|| match settings.unnoted(key)? {
                    Value::One(text) => Some(text.as_str()),
                    Value::Many(entries) => entries.first().map(String::as_str),
                })
        };
        let filled = text("stabilizer_supports").is_some_and(|on| !matches!(on, "off" | "0"))
            && text("stabilizer_column_shape") != Some("rib")
            && text("stabilizer_wall_loops").is_some_and(|walls| !alike(walls, "0"))
            && !(text("stabilizer_infill_density"))
                .is_some_and(|share| alike(share, "0") || alike(share, "100"));
        let Some(pattern) = text("stabilizer_infill_pattern").filter(|_| filled) else {
            continue;
        };
        let note = format!(
            "stabilizer_infill_pattern \"{pattern}\": not a pattern stabilizers are filled with; \
             straight lines are laid"
        );
        if !STABILIZER_FILLS.contains(&pattern) && !notes.contains(&note) {
            notes.push(note);
        }
    }
    notes
}

/// The longest one of the filaments `printing`, counted from 1, is slowed
/// down for (`consistent_layer_time_cooling_floor`).
pub(crate) fn cooling_floor(settings: &Settings, printing: &[usize]) -> f64 {
    let of = |key: &str, filament: usize| match settings.unnoted(key) {
        Some(Value::Many(entries)) => {
            (entries.get(filament - 1).or(entries.first())).map_or("", |text| text.trim())
        }
        Some(Value::One(text)) => text.trim(),
        None => "",
    };
    (printing.iter())
        .filter(|filament| matches!(of("slow_down_for_layer_cooling", **filament), "1" | "true"))
        .filter_map(|filament| of("slow_down_layer_time", *filament).parse::<f64>().ok())
        .fold(0.0, f64::max)
}

/// What `consistent_layer_time` does not do on this print, in the filaments
/// `printing`, from 1 (Print.cpp `validate`).
pub(crate) fn even_notes(settings: &Settings, printing: &[usize]) -> Vec<String> {
    let text = |key: &str| match settings.unnoted(key) {
        Some(Value::One(text)) => text.trim(),
        Some(Value::Many(entries)) => entries.first().map_or("", |text| text.trim()),
        None => "",
    };
    let on = |key: &str| matches!(text(key), "1" | "true");
    if !on("consistent_layer_time") {
        return Vec::new();
    }
    if on("spiral_mode") {
        return vec!["consistent_layer_time: does nothing in spiral vase mode".to_owned()];
    }
    let floor = cooling_floor(settings, printing);
    let own_target = (text("consistent_layer_time_target").parse::<f64>()).unwrap_or(0.0);
    let by_object = text("print_sequence") == "by object";
    if by_object || printing.len() > 1 {
        return wait_notes(
            text("consistent_layer_time_wait"),
            text("consistent_layer_time_target"),
            [own_target, floor],
            by_object,
            on("enable_prime_tower"),
        );
    }
    let mut notes = Vec::new();
    if own_target > 0.0 && floor > own_target + 1e-3 {
        notes.push(format!(
            "consistent_layer_time_target \"{}\": the filament's minimum layer time is \
             longer; layers are brought to {floor} s",
            text("consistent_layer_time_target")
        ));
    }
    // For the photos of a smooth timelapse there is one in one filament too,
    // and for the time its loops take.
    let own = edge_tower::TowerSettings::from_settings(settings, 0).ok();
    let stands = own.as_ref().is_some_and(|own| own.idle);
    let timed = own.is_some_and(|own| own.time_loops.is_some());
    if !matches!(text("consistent_layer_time_tower"), "0" | "false") && !timed {
        let why = if !on("enable_prime_tower") {
            "enable_prime_tower is off"
        } else if on("wipe_tower_no_sparse_layers") {
            "wipe_tower_no_sparse_layers leaves its layers out"
        } else {
            "wipe_tower_sparse_layers_combination lays its layers together"
        };
        notes.push(format!(
            "consistent_layer_time_tower \"1\": no tower is printed for the time a layer lacks, as \
             {why}"
        ));
    }
    if !matches!(text("consistent_layer_time_wait"), "off" | "away") && !stands {
        notes.push(
            "consistent_layer_time_wait \"prime_tower\": there is no prime tower to wait over; \
             the head waits away from the print"
                .to_owned(),
        );
    }
    notes
}

/// What is said where the layers cannot be brought to one time and the short
/// ones only wait: for the target set or the longest `floor`, whichever is
/// longer.
fn wait_notes(
    wait: &str,
    asked: &str,
    [target, floor]: [f64; 2],
    by_object: bool,
    tower: bool,
) -> Vec<String> {
    let longest = target.max(floor);
    let why = match by_object {
        true => "printing by object",
        false => "with more filaments than one in the print",
    };
    if wait == "off" {
        return vec![format!(
            "consistent_layer_time: does nothing {why} with consistent_layer_time_wait \"off\""
        )];
    }
    if longest <= 0.0 {
        return vec![format!(
            "consistent_layer_time: does nothing {why} with the automatic target (0), as no \
             filament has a minimum layer time to use instead; set consistent_layer_time_target"
        )];
    }
    let place = match () {
        () if by_object => "beside the object",
        () if tower && wait != "away" => "over the prime tower",
        () => "away from the print",
    };
    let mut notes = vec![format!(
        "consistent_layer_time: the speeds are not evened out {why}; layers shorter than \
         {longest} s wait {place}"
    )];
    if target <= 0.0 {
        notes.push(format!(
            "consistent_layer_time_target \"{asked}\": there is no automatic target {why}; \
             {longest} s, the longest minimum layer time of the filaments, is used"
        ));
    } else if longest > target + 1e-3 {
        notes.push(format!(
            "consistent_layer_time_target \"{asked}\": the longest minimum layer time of the \
             filaments is longer; layers wait for {longest} s"
        ));
    }
    notes
}

/// The table's entry that heads `key`'s note, if it has one.
fn heading(key: &str) -> Option<&'static Silent> {
    SILENT.iter().find(|silent| silent.key == key)
}

/// Whether nothing follows `key` on the plate, so that the print's notes say
/// so when it is set: what the settings pages mark.
pub fn is_not_followed(key: &str) -> bool {
    key == "post_process"
        || heading(key).is_some()
        || (SILENT.iter()).any(|silent| silent.covers.contains(&key))
}

/// Whether `value` set on an object, a part or a modifier for `key` is the
/// value at which the reference does nothing with it, where nothing reads
/// `key`: the print there is then what the reference makes, and nothing
/// is said.
pub(crate) fn off_where_set(key: &str, value: &str) -> bool {
    heading(key).is_some_and(|silent| silent.off.holds(value))
}

/// The note for `key` set on `on` (an object, a part, a modifier, a
/// range) where nothing reads it, in the same sentence as the plate's.
pub(crate) fn note_where_set(key: &str, on: &str) -> Option<String> {
    let silent = heading(key)?;
    Some(format!(
        "{key}: set on {on}, not followed; the print is made as if it were \"{}\"",
        silent.off.shown()
    ))
}

/// Every setting the table says something of: those that head a note and
/// those said with them. For the test that keeps every setting either
/// read, said or listed as changing nothing.
#[cfg(test)]
pub(crate) fn said() -> impl Iterator<Item = &'static str> {
    SILENT
        .iter()
        .flat_map(|silent| std::iter::once(silent.key).chain(silent.covers.iter().copied()))
}

#[cfg(test)]
mod tests {
    use std::{
        collections::BTreeSet,
        path::{Path, PathBuf},
    };

    use super::*;

    /// A rack's nozzles are followed on a printer that has one.
    #[test]
    fn a_racks_nozzles_are_said_only_where_nothing_takes_them() {
        let set = |kinds: &str| {
            Settings::from_json(&format!(
                r#"{{"nozzle_diameter": ["0.4", "0.4"], "extruder_variant_list": [{kinds}],
                    "extruder_rack_nozzle_diameter": ["", "0.4,0.6"],
                    "filament_rack_nozzle_diameter": ["0", "0.6"]}}"#
            ))
            .unwrap()
        };
        let one = r#""Direct Drive Standard", "Direct Drive Standard""#;
        assert_eq!(notes(&set(one)).len(), 2);
        let several = r#""Direct Drive Standard,Direct Drive High Flow", "Direct Drive Standard""#;
        assert_eq!(notes(&set(several)), Vec::<String>::new());
    }

    #[test]
    fn nothing_is_said_of_settings_left_off() {
        assert!(notes(&Settings::default()).is_empty());
        // The reference's own defaults are each at the value that does
        // nothing.
        let said = notes(edge_config::reference_defaults());
        assert!(said.is_empty(), "{said:?}");
        // Turned off in other words, nothing either.
        let off = Settings::from_json(
            r#"{"z_offset": "0.0",
                "bottom_layer_direction": "-3", "brim_fins": "off",
                "prime_volume_mode": "Saving"}"#,
        )
        .unwrap();
        let said = notes(&off);
        assert!(said.is_empty(), "{said:?}");
    }

    #[test]
    fn what_would_happen_to_the_finished_file_is_said() {
        let set = r#"{"post_process": ["", "/usr/bin/tidy -x"], "silent_mode": "1",
            "gcode_add_line_number": "1", "gcode_flavor": "marlin"}"#;
        let said = notes(&Settings::from_json(set).unwrap());
        assert!(said.iter().any(|note| note.starts_with(
            "post_process \"/usr/bin/tidy -x\": post-processing scripts are not run"
        )));
        for key in ["silent_mode", "gcode_add_line_number"] {
            assert!(said.iter().any(|note| note.starts_with(key)), "{said:?}");
        }
        // Klipper has no silent mode.
        let klipper = r#"{"silent_mode": "1", "gcode_flavor": "klipper", "post_process": ""}"#;
        assert!(notes(&Settings::from_json(klipper).unwrap()).is_empty());
    }

    #[test]
    fn the_older_tree_styles_brim_is_not_said_for_organic_trees() {
        // The reference reads them only in the older styles' generator,
        // as this engine does (measured: the same G-code for tree(auto)
        // with either set otherwise).
        let set = Settings::from_json(
            r#"{"tree_support_auto_brim": "0", "tree_support_brim_width": "10"}"#,
        )
        .unwrap();
        assert!(notes(&set).is_empty());
    }

    #[test]
    fn settings_nothing_reads_are_said_when_they_change_the_print() {
        let on = Settings::from_json(
            r#"{"gcode_add_line_number": "1",
                "post_process": "first\nline and second"}"#,
        )
        .unwrap();
        let said = notes(&on);
        assert_eq!(
            said,
            [
                "gcode_add_line_number \"1\": not followed; the print is made as if it were \"0\"",
                "post_process \"first…\": post-processing scripts are not run; the file is as it was before them",
            ]
            .map(String::from),
        );
        // Each starts with its setting's name, as the desktop app finds
        // a setting's notes by.
        let followed = crate::Followed {
            notes: said,
            ..Default::default()
        };
        assert_eq!(followed.notes_on("slow_down").count(), 0);
        assert_eq!(followed.notes_on("gcode_add_line_number").count(), 1);
        // Looking does not count as reading: what a slice reads is how the
        // desktop app tells a setting that changes nothing.
        let reads = edge_config::Reads::default();
        let mut noted = on.clone();
        noted.noted_by(&reads);
        let _ = notes(&noted);
        assert!(reads.keys().is_empty());
    }

    #[test]
    fn what_tool_changes_are_told_to_flush_is_followed() {
        // What multiACE is told to flush (edge-gcode's `ace_purge`).
        let set = Settings::from_json(r#"{"multiace_purge_from_flush_volumes": "1"}"#).unwrap();
        assert!(notes(&set).is_empty());
        // Fast flushes are followed on two nozzles too.
        let fast = r#"{"prime_volume_mode": "Fast", "support_fast_purge_mode": "1",
            "nozzle_diameter": ["0.4", "0.4"]}"#;
        assert!(notes(&Settings::from_json(fast).unwrap()).is_empty());
    }

    #[test]
    fn a_pattern_stabilizers_are_not_filled_with_is_said() {
        let said = |plate: &str, own: &[(&str, &str)]| {
            let own: Vec<(String, String)> = (own.iter())
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect();
            let settings = Settings::from_json(plate).unwrap();
            // Two objects alike: said once.
            stabilizer_notes(&settings, [&own[..], &own[..]].into_iter())
        };
        let on = r#"{"stabilizer_supports": "auto", "stabilizer_wall_loops": "1",
            "stabilizer_infill_pattern": "cubic"}"#;
        let note = "stabilizer_infill_pattern \"cubic\": not a pattern stabilizers are filled \
                    with; straight lines are laid";
        assert_eq!(said(on, &[]), [note]);
        for quiet in [
            ("stabilizer_infill_pattern", "gyroid"),
            ("stabilizer_supports", "off"),
            // Nothing between the walls, or walls all through.
            ("stabilizer_infill_density", "0%"),
            ("stabilizer_infill_density", "100%"),
            ("stabilizer_wall_loops", "0"),
            ("stabilizer_column_shape", "rib"),
        ] {
            assert!(said(on, &[quiet]).is_empty(), "{quiet:?}");
        }
        // Set on the object alone.
        let own = [
            ("stabilizer_supports", "manual"),
            ("stabilizer_wall_loops", "2"),
            ("stabilizer_infill_pattern", "cubic"),
        ];
        assert_eq!(said("{}", &own), [note]);
        assert!(said("{}", &own[1..]).is_empty());
        // Every one the reference offers is laid.
        for pattern in STABILIZER_FILLS {
            assert!(said(on, &[("stabilizer_infill_pattern", pattern)]).is_empty());
        }
    }

    /// A tool to level the bed with that the printer has not, or that its
    /// start G-code never asks for; and tool changes shared by objects of
    /// different layers.
    #[test]
    fn what_a_plate_asks_that_no_single_value_tells_is_said() {
        let said = |json: &str| notes(&Settings::from_json(json).unwrap());
        let two = r#""nozzle_diameter": ["0.4", "0.4"]"#;
        let uses = r#""machine_start_gcode": "T{bed_leveling_extruder}""#;
        let level = |tool: u32, gcode: &str| {
            said(&format!(
                r#"{{"bed_leveling_tool": "{tool}", {two}, {gcode}}}"#
            ))
        };
        assert!(level(0, uses).is_empty());
        assert!(level(2, uses).is_empty());
        assert_eq!(
            level(3, uses),
            [
                "bed_leveling_tool \"3\": the printer has 2 tools; the bed is leveled with the first \
                 tool that prints"
            ]
        );
        assert_eq!(
            level(2, r#""machine_start_gcode": "T0""#),
            [
                "bed_leveling_tool \"2\": the start G-code does not use bed_leveling_extruder; the \
                 bed is leveled with the first tool that prints"
            ]
        );
    }

    #[test]
    fn what_keeps_the_layers_from_one_time_is_said() {
        let said = |more: &str, printing: &[usize]| {
            let json = format!(
                r#"{{"consistent_layer_time": "1", "consistent_layer_time_tower": "1",
                    "consistent_layer_time_wait": "away", "enable_prime_tower": "0"{more}}}"#
            );
            even_notes(&Settings::from_json(&json).unwrap(), printing)
        };
        // The time tower: why there is none.
        let without = |why: &str| {
            format!(
                "consistent_layer_time_tower \"1\": no tower is printed for the time a layer \
                 lacks, as {why}"
            )
        };
        assert_eq!(said("", &[1]), [without("enable_prime_tower is off")]);
        // Nothing to wait for: no target, and no filament slowed for one.
        let nothing = said("", &[1, 2]);
        assert_eq!(nothing.len(), 1);
        assert!(
            nothing[0].contains("set consistent_layer_time_target"),
            "{nothing:?}"
        );
        // The longest of the filaments that print, and only of those.
        let cooled = r#", "slow_down_layer_time": ["8", "12", "30"],
            "slow_down_for_layer_cooling": ["1", "1", "1"]"#;
        assert_eq!(
            said(cooled, &[1, 2]),
            [
                "consistent_layer_time: the speeds are not evened out with more filaments than \
                 one in the print; layers shorter than 12 s wait away from the print",
                "consistent_layer_time_target \"\": there is no automatic target with more \
                 filaments than one in the print; 12 s, the longest minimum layer time of the \
                 filaments, is used"
            ]
        );
        let object = format!(
            r#"{cooled}, "print_sequence": "by object", "consistent_layer_time_target": "20""#
        );
        assert_eq!(
            said(&object, &[1]),
            [
                "consistent_layer_time: the speeds are not evened out printing by object; layers \
              shorter than 20 s wait beside the object"
            ]
        );
        assert_eq!(said(&object, &[1, 3]).len(), 2);
        let floor = r#", "consistent_layer_time_target": "6", "slow_down_layer_time": ["8"],
            "slow_down_for_layer_cooling": ["1"]"#;
        let floor = said(floor, &[1]);
        assert_eq!(floor.len(), 2, "{floor:?}");
        assert!(floor[0].ends_with("layers are brought to 8 s"), "{floor:?}");
        // A wait over a tower that is not there, and over the one that a
        // smooth timelapse has in one filament.
        let over = |more: &str| {
            let json = format!(
                r#"{{"consistent_layer_time": "1", "consistent_layer_time_tower": "0",
                    "consistent_layer_time_wait": "prime_tower",
                    "enable_prime_tower": "1", "wipe_tower_type": "type1"{more}}}"#
            );
            even_notes(&Settings::from_json(&json).unwrap(), &[1])
        };
        assert_eq!(over("").len(), 1);
        assert_eq!(over(r#", "timelapse_type": "1""#), [""; 0]);
        // With its tower there is nothing to say, on either kind, and it is
        // one to wait over.
        let tower = |more: &str| {
            let json =
                format!(r#"{{"consistent_layer_time": "1", "enable_prime_tower": "1"{more}}}"#);
            even_notes(&Settings::from_json(&json).unwrap(), &[1])
        };
        for kind in ["type1", "type2"] {
            let kind = format!(r#", "wipe_tower_type": "{kind}""#);
            assert_eq!(tower(&kind), [""; 0]);
        }
        let skipped = tower(r#", "wipe_tower_no_sparse_layers": "1""#);
        assert!(
            skipped.contains(&without(
                "wipe_tower_no_sparse_layers leaves its layers out"
            )),
            "{skipped:?}"
        );
    }

    #[test]
    fn where_set_on_an_object_the_value_that_does_nothing_is_not_said() {
        assert!(off_where_set("gcode_add_line_number", "0"));
        assert!(!off_where_set("gcode_add_line_number", "1"));
        // What a stage reads is not the table's to weigh.
        assert!(!off_where_set("brim_fins", "off"));
        assert_eq!(
            note_where_set("gcode_add_line_number", "an object").as_deref(),
            Some(
                "gcode_add_line_number: set on an object, not followed; the print is made as if it \
                 were \"0\""
            )
        );
        assert_eq!(note_where_set("brim_fins", "an object"), None);
        assert_eq!(note_where_set("wall_loops", "an object"), None);
    }

    /// Settings no stage names that change nothing in the print, or are
    /// said by another setting's note, by the classes of the settings
    /// audit of 2026-11-16 (each judged from the reference's code).
    mod allowed {
        /// Said by another setting's note, or refused: brim ears, older
        /// tree styles, support filaments, two-nozzle
        /// Bambu printers, adaptive bed mesh.
        pub const NOTED: &[&str] = &[
            "post_process",
            "adaptive_bed_mesh_margin",
            "adaptive_layer_height",
            "bed_mesh_max",
            "bed_mesh_min",
            "bed_mesh_probe_distance",
            "extruder_max_nozzle_count",
            "extruder_printable_area",
            "extruder_printable_height",
            "filament_flush_temp",
            "filament_flush_temp_fast",
            "filament_flush_volumetric_speed",
            "filament_map_mode",
            "filament_nozzle_map",
            "filament_pre_cooling_temperature",
            "filament_pre_cooling_temperature_nc",
            "filament_preheat_temperature_delta",
            "filament_retract_length_nc",
            "filament_volume_map",
            "group_algo_with_time",
            "hotend_cooling_rate",
            "hotend_heating_rate",
            "long_retractions_when_ec",
            "machine_switch_extruder_time",
            "master_extruder_id",
            "nozzle_temperature_range_high",
            "physical_extruder_map",
            "retraction_distances_when_ec",
            // Whether the printer has the "Fast" of prime_volume_mode, and
            // what it multiplies by: read by edge-config for every stage
            // (`Settings::flush_multiplier_on`).
            "support_fast_purge_mode",
            "flush_multiplier_fast",
            "support_group",
            // Of the areas painted with the Inset tool, which are said where
            // they are painted (`load::unread_on_objects`).
            "inset_depth",
            "inset_depth_2",
            "inset_depth_3",
            "inset_depth_4",
            "inset_edge_wall",
            // WipeTower2.cpp: with enable_pre_heating and
            // filament_pre_cooling_temperature.
            "tower_precool_max_time",
        ];
        /// Changing nothing in the G-code or the slice: the GUI, the network, preset
        /// choice, showcase rendering, file names, cost and time estimates, warnings.
        pub const GUI: &[&str] = &[
            "aux_fan_standard_side",
            "bbl_calib_mark_logo",
            "bbl_use_printhost",
            "bed_custom_model",
            "bed_custom_texture",
            "compatible_printers_condition",
            "compatible_prints",
            "compatible_prints_condition",
            "default_filament_colour",
            "enable_filament_dynamic_map",
            "extruder_ams_count",
            "extruder_colour",
            "extruder_nozzle_count",
            "extruder_nozzle_stats",
            "extruder_variant_list",
            "filament_colour_angle",
            "filament_colour_mode",
            "filament_colour_split",
            "filament_colour_twist",
            "filament_extruder_variant",
            "filament_flow_step_size",
            "filament_flow_support",
            "filament_glow",
            "filament_glow_colour",
            "filament_glow_intensity",
            "filament_gradient_dwell",
            "filament_gradient_transition",
            "filament_map_2",
            "filament_notes",
            "filament_self_index",
            "filename_format",
            "fins_extrude_safe_temp",
            "first_layer_sequence_choice",
            "flashforge_serial_number",
            "has_filament_switcher",
            "host_type",
            "image_fill_detail",
            "notes",
            "nozzle_flush_dataset",
            "nozzle_hrc",
            "nozzle_temperature_range_low",
            "nozzle_type",
            "other_layers_sequence_choice",
            "pellet_flow_coefficient",
            "pellet_modded_printer",
            "preferred_orientation",
            "preset_name",
            "preset_names",
            "print_extruder_id",
            "print_extruder_variant",
            "printer_extruder_id",
            "printer_extruder_variant",
            "printer_flow_support",
            // Read by `prepare` alone, which settles `flush_multiplier`
            // by it (`flush::printer_multiplier`).
            "printer_flush_multiplier",
            "printer_technology",
            "printhost_authorization_type",
            "printhost_ssl_ignore_revoke",
            "project_schema_version",
            "required_nozzle_HRC",
            "spaghetti_detector",
            "support_air_filtration",
            "support_cooling_filter",
            "support_chamber_temp_control",
            "thumb0",
            "thumb1",
            "time_cost",
            "unload_filaments_at_end",
            "upward_compatible_machine",
        ];
        /// Read by nothing in the reference either.
        pub const DEAD: &[&str] = &[
            "brim_ears",
            "filament_grouping_mode",
            "has_scarf_joint_seam",
            // What it widens is planned nowhere (WipeTower2.cpp
            // `plan_local_z_reserve` is never called): there as here each
            // change within a layer has the room its purge takes.
            "local_z_wipe_tower_purge_lines",
            "mixed_filament_auto_gradient_choice",
            "mixed_filament_auto_gradient_physical_count",
            // The way of laying they are for is turned off in every row that is
            // read (MixedFilament.cpp `disable_pointillism_mode`).
            "mixed_filament_pointillism_line_gap",
            "mixed_filament_pointillism_pixel_size",
            "tree_support_with_infill",
            "wiping_volumes_extruders",
        ];
        /// Set only as a placeholder by the reference, which this engine gives under
        /// every setting's name.
        pub const PLACEHOLDER: &[&str] = &["chamber_minimal_temperature", "cooling_filter_enabled"];
        /// Being made to be followed on branches of their own; each comes
        /// off here when it lands.
        pub const IN_HAND: &[&str] = &[];
    }

    /// Read by a stage and said where only partly followed: kept in the
    /// table though a stage names them. The rack's nozzles and the filaments' rack
    /// pins are followed where filaments are grouped onto nozzles
    /// (`crate::rack`).
    const PARTLY: [&str; 4] = [
        // Said on a printer whose filaments are not grouped onto nozzles.
        RACKS[0], RACKS[1], RACKS[2], RACKS[3],
    ];

    /// The workspace's crates.
    fn crates() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates/")
            .to_path_buf()
    }

    /// Every `"name"` in `text`, as a setting's name would be written.
    fn literals(text: &str, into: &mut BTreeSet<String>) {
        let bytes = text.as_bytes();
        let mut at = 0;
        while at < bytes.len() {
            if bytes[at] == b'"' {
                let start = at + 1;
                let mut end = start;
                while end < bytes.len()
                    && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_')
                {
                    end += 1;
                }
                if end > start
                    && bytes[start].is_ascii_alphabetic()
                    && bytes.get(end) == Some(&b'"')
                {
                    into.insert(text[start..end].to_owned());
                    at = end + 1;
                    continue;
                }
            }
            at += 1;
        }
    }

    /// A file's text without its tests: from a `#[cfg(test)]` over a
    /// `mod` to the end.
    fn without_tests(text: &str) -> &str {
        let mut offset = 0;
        for line in text.split_inclusive('\n') {
            if let Some(rest) = line.strip_prefix("#[cfg(test)]") {
                let after = &text[offset + line.len() - rest.len()..];
                let trimmed = after.trim_start();
                let gap = &after[..after.len() - trimmed.len()];
                if gap.contains('\n') && trimmed.starts_with("mod ") {
                    return &text[..offset];
                }
            }
            offset += line.len();
        }
        text
    }

    fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            if path.is_dir() {
                if !matches!(name.to_str(), Some("tests" | "benches" | "target")) {
                    sources(&path, out);
                }
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                out.push(path);
            }
        }
    }

    /// The settings named by a stage: as a literal in a crate's own code
    /// (not its tests), outside the crates and files that only write,
    /// list or carry settings, or built from one at run time.
    fn named_by_a_stage() -> BTreeSet<String> {
        const CARRIERS: [&str; 4] = ["edge-config", "edge-parity", "edge-3mf", "edge-cli"];
        const LISTS: [&str; 8] = [
            "calib",
            // Looks up which filaments a plate names, and slices nothing.
            "plate_filaments",
            // Which of an older project's values follow the presets.
            "older_project",
            "regions",
            "followed",
            "unfollowed",
            "sliced_file",
            "model",
        ];
        let mut named = BTreeSet::new();
        let (mut gcode, mut time) = (BTreeSet::new(), BTreeSet::new());
        let mut entries: Vec<_> = std::fs::read_dir(crates()).unwrap().flatten().collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            if CARRIERS.contains(&name.as_str()) {
                continue;
            }
            let mut files = Vec::new();
            sources(&entry.path(), &mut files);
            for file in files {
                let text = std::fs::read_to_string(&file).unwrap();
                let mut found = BTreeSet::new();
                literals(without_tests(&text), &mut found);
                let listing = name == "edge-engine"
                    && file
                        .parent()
                        .and_then(Path::file_name)
                        .is_some_and(|dir| dir == "src")
                    && file
                        .file_stem()
                        .and_then(|stem| stem.to_str())
                        .is_some_and(|stem| LISTS.contains(&stem));
                match name.as_str() {
                    "edge-gcode" => gcode.extend(found.iter().cloned()),
                    "edge-time" => time.extend(found.iter().cloned()),
                    _ => {}
                }
                if !listing {
                    named.extend(found);
                }
            }
        }
        // What a mixed filament's turns go by is read where its rows are,
        // a print mode where the engine, the writer and the clock share it,
        // and an object's own values where they take their filament's place.
        for file in ["mixed.rs", "print_mode.rs", "object_own.rs"] {
            let shared = crates().join("edge-config").join("src").join(file);
            let text = std::fs::read_to_string(shared).unwrap();
            literals(without_tests(&text), &mut named);
        }
        // Names built at run time: `filament_{retraction}` and
        // `{bed}_initial_layer` in the writer, the machine limits by axis.
        for stem in &gcode {
            named.insert(format!("filament_{stem}"));
            named.insert(format!("{stem}_initial_layer"));
        }
        for axis in ["x", "y", "z", "e"] {
            named.insert(format!("machine_max_jerk_{axis}"));
            for stem in &time {
                named.insert(format!("{stem}_{axis}"));
            }
        }
        named
    }

    /// Every setting the reference has, as edge-config lists them: its
    /// defaults, with those it lists without one. (The Bambu Studio keys
    /// edge-config also knows, for "Export Bambu 3MF", are not the
    /// reference's settings: it acts on none of them.)
    fn listed() -> BTreeSet<String> {
        let defaults = crates()
            .join("edge-config")
            .join("src")
            .join("reference_defaults.txt");
        std::fs::read_to_string(defaults)
            .unwrap()
            .lines()
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(|line| {
                let line = line.strip_prefix('?').unwrap_or(line);
                line.split_once(" =")
                    .map_or(line, |(key, _)| key)
                    .to_owned()
            })
            .collect()
    }

    #[test]
    fn no_setting_is_left_out_in_silence() {
        let named = named_by_a_stage();
        let said: BTreeSet<&str> = said().collect();
        let allowed: BTreeSet<&str> = [
            allowed::NOTED,
            allowed::GUI,
            allowed::DEAD,
            allowed::PLACEHOLDER,
            allowed::IN_HAND,
        ]
        .concat()
        .into_iter()
        .collect();
        // A setting is read by a stage, said when set, or listed as one
        // that changes nothing (or is said otherwise).
        let silent: Vec<String> = listed()
            .into_iter()
            .filter(|key| {
                !named.contains(key)
                    && !said.contains(key.as_str())
                    && !allowed.contains(key.as_str())
            })
            .collect();
        assert!(
            silent.is_empty(),
            "settings no stage reads, with no note and not listed as changing nothing \
             (add each to unfollowed.rs `SILENT` with the value that does nothing, or to \
             `allowed` with why): {silent:?}"
        );
        // Said and listed both: one or the other.
        let both: Vec<&&str> = said.intersection(&allowed).collect();
        assert!(both.is_empty(), "{both:?}");
        // Said, though a stage reads it now: its entry goes.
        let stale: Vec<&&str> = said
            .iter()
            .filter(|key| named.contains(**key) && !PARTLY.contains(*key))
            .collect();
        assert!(
            stale.is_empty(),
            "read by a stage now; take them out of unfollowed.rs `SILENT`: {stale:?}"
        );
    }
}
