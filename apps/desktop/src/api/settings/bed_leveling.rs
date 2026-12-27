//! The start G-code's blocks that level the bed with the tool chosen for
//! it (libslic3r/GCode/BedLevelingTool.cpp).

/// The line groups of the Snapmaker U1's start G-code that level the bed:
/// with the first tool, and with the one chosen.
const BLOCKS: [(&str, &str); 6] = [
    // The rough home picks the leveling tool.
    (
        ";===== \u{7c97}\u{56de}\u{96f6} =================\nT{initial_extruder}\n",
        ";===== \u{7c97}\u{56de}\u{96f6} =================\nT{bed_leveling_extruder}\n",
    ),
    // ... and heats it for the clean with discard.
    (
        "M109 T{initial_extruder} S{nozzle_temperature[initial_extruder] - 90}\nROUGHLY_CLEAN_NOZZLE_WITH_DISCARD",
        "M109 T{bed_leveling_extruder} S{bed_leveling_nozzle_temperature - 90}\nROUGHLY_CLEAN_NOZZLE_WITH_DISCARD",
    ),
    // The deep clean.
    (
        "M109 S{nozzle_temperature[initial_extruder] - 50}\nROUGHLY_CLEAN_NOZZLE\n",
        "M109 S{bed_leveling_nozzle_temperature - 50}\nROUGHLY_CLEAN_NOZZLE\n",
    ),
    (
        "M104 S{nozzle_temperature[initial_extruder] - 90}\nG0 Z5 F10000",
        "M104 S{bed_leveling_nozzle_temperature - 90}\nG0 Z5 F10000",
    ),
    // The fine home and the bed mesh follow at this temperature.
    (
        "M106 S255\nM109 S{nozzle_temperature[initial_extruder] - 90}\nM190 ",
        "M106 S255\nM109 S{bed_leveling_nozzle_temperature - 90}\nM190 ",
    ),
    // Back to the first tool before the purge line.
    (
        ";===== \u{753b}\u{8d77}\u{59cb}\u{7ebf} =================",
        "{if bed_leveling_extruder != initial_extruder};===== bed leveling tool -> first print tool =================\nM104 T{initial_extruder} S{nozzle_temperature_initial_layer[initial_extruder]}\nT{initial_extruder}\nM104 T{bed_leveling_extruder} S0\nM109 T{initial_extruder} S{nozzle_temperature_initial_layer[initial_extruder]}\n\n{endif};===== \u{753b}\u{8d77}\u{59cb}\u{7ebf} =================",
    ),
];

/// Whether a start G-code levels with the tool chosen.
pub(super) fn uses_placeholder(start: &str) -> bool {
    start.contains("bed_leveling_extruder")
}

/// `start` with those blocks as `vendors` has them and all else as it was.
/// None unless each is in it once as the vendors wrote it before, and once
/// in `vendors` as it is now.
pub(super) fn updated_blocks(start: &str, vendors: &str) -> Option<String> {
    let mut out = start.to_owned();
    for (before, after) in BLOCKS {
        if out.matches(before).count() != 1 || vendors.matches(after).count() != 1 {
            return None;
        }
        out = out.replacen(before, after, 1);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The start G-code installed for the Snapmaker U1 is what an older one
    /// becomes, and a line put in between by hand stays.
    #[test]
    fn an_older_start_is_brought_up_and_edits_stay() {
        let now: String = BLOCKS.map(|(_, after)| after).join("\nG4 P1\n");
        let older: String = BLOCKS.map(|(before, _)| before).join("\nG4 P1\n");
        assert_eq!(updated_blocks(&older, &now).as_deref(), Some(now.as_str()));
        let edited = older.replace("G4 P1", "G4 P2 ; mine");
        assert_eq!(
            updated_blocks(&edited, &now),
            Some(now.replace("G4 P1", "G4 P2 ; mine"))
        );
        // A block changed by hand, or a vendor's G-code without them.
        assert_eq!(
            updated_blocks(&older.replacen("- 50", "- 40", 1), &now),
            None
        );
        assert_eq!(updated_blocks(&older, &older), None);
    }
}
