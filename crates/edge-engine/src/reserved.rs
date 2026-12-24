//! Words the slicer writes into the G-code for itself, met in a person's own
//! G-code (GCodeProcessor.cpp `Reserved_Tags`, `contains_reserved_tags`;
//! GCode.cpp `validate_custom_gcode`): what reads the file takes them for
//! the slicer's. The reference tells of them where a preset is edited and in
//! its log, and slices.

use edge_config::{Settings, Value};

use crate::warnings::Warning;

/// No more than so many are told of (`MAX_TAGS_COUNT`).
const MOST: usize = 5;

/// The G-codes looked through, in the reference's order.
const LOOKED_AT: [&str; 14] = [
    "machine_start_gcode",
    "machine_end_gcode",
    "before_layer_change_gcode",
    "layer_change_gcode",
    "time_lapse_gcode",
    "change_filament_gcode",
    "printing_by_object_gcode",
    "change_extrusion_role_gcode",
    "process_change_extrusion_role_gcode",
    "machine_pause_gcode",
    "template_custom_gcode",
    "filament_start_gcode",
    "filament_end_gcode",
    "filament_change_extrusion_role_gcode",
];

/// In a Bambu Lab printer's file.
const BAMBU: [&str; 9] = [
    " FEATURE: ",
    " WIPE_START",
    " WIPE_END",
    " LAYER_HEIGHT: ",
    " LINE_WIDTH: ",
    " CHANGE_LAYER",
    " COLOR_CHANGE",
    " PAUSE_PRINTING",
    " CUSTOM_GCODE",
];

/// In any other's.
const OTHERS: [&str; 9] = [
    "TYPE:",
    "WIPE_START",
    "WIPE_END",
    "HEIGHT:",
    "WIDTH:",
    "LAYER_CHANGE",
    "COLOR_CHANGE",
    "PAUSE_PRINT",
    "CUSTOM_GCODE",
];

/// In either.
const BOTH: [&str; 22] = [
    "_GP_FIRST_LINE_M73_PLACEHOLDER",
    "_GP_LAST_LINE_M73_PLACEHOLDER",
    "_GP_ESTIMATED_PRINTING_TIME_PLACEHOLDER",
    "_GP_TOTAL_LAYER_NUMBER_PLACEHOLDER",
    " MANUAL_TOOL_CHANGE ",
    "_DURING_PRINT_EXHAUST_FAN",
    " WIPE_TOWER_START",
    " WIPE_TOWER_END",
    " PA_CHANGE:",
    "@PRINT_TIME_TOTAL_SEC@",
    "@PRINT_TIME_DAY@",
    "@PRINT_TIME_HOUR@",
    "@PRINT_TIME_MINUTE@",
    "@PRINT_TIME_SEC@",
    "@USED_FILAMENT_LENGTH@",
    "@NORMAL_PRINT_TIME@",
    "@SILENT_PRINT_TIME@",
    "@TOTAL_WEIGHT@",
    "@TOTAL_COST@",
    "@TOTAL_WIPE_TOWER_COST@",
    "@TOTAL_WIPE_TOWER_FILAMENT@",
    "_GP_LAYER_TIME_SPREAD_PLACEHOLDER",
];

/// The comments of `text` that start as one of the slicer's own does.
fn found(text: &str, bambu: bool) -> impl Iterator<Item = &str> {
    let own: &[&str] = if bambu { &BAMBU } else { &OTHERS };
    text.lines().filter_map(move |line| {
        let line = line.trim_start_matches([' ', '\t']);
        let comment = line.strip_prefix(';').filter(|comment| comment.len() > 1)?;
        (own.iter().chain(&BOTH))
            .any(|tag| comment.starts_with(tag))
            .then_some(line)
    })
}

/// What there is to say of a plate's custom G-codes: each line once.
pub(crate) fn warnings(settings: &Settings, bambu: bool) -> Vec<Warning> {
    let mut all: Vec<Warning> = Vec::new();
    for key in LOOKED_AT {
        let texts = match settings.unnoted(key) {
            Some(Value::One(text)) => std::slice::from_ref(text),
            Some(Value::Many(texts)) => texts.as_slice(),
            None => continue,
        };
        for line in texts.iter().flat_map(|text| found(text, bambu)) {
            let line = line.trim_end().to_owned();
            let warning = Warning::Reserved { key, line };
            if !all.contains(&warning) {
                all.push(warning);
            }
        }
    }
    all.truncate(MOST);
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tags as the reference's source has them.
    #[test]
    fn they_are_the_references() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/EdgeSlicer/src/libslic3r/GCode/GCodeProcessor.cpp");
        let source = std::fs::read_to_string(path).unwrap();
        for (name, own) in [
            ("Reserved_Tags", &BAMBU),
            ("Reserved_Tags_compatible", &OTHERS),
        ] {
            let start = format!("GCodeProcessor::{name} = {{");
            let list = source.split(&start).nth(1).unwrap();
            let list = list.split("};").next().unwrap();
            let mut theirs: Vec<&str> = list.split('"').skip(1).step_by(2).collect();
            let mut ours: Vec<&str> = own.iter().chain(&BOTH).copied().collect();
            theirs.sort_unstable();
            ours.sort_unstable();
            assert_eq!(ours, theirs, "{name}");
        }
    }

    #[test]
    fn a_line_counts_by_how_its_comment_starts() {
        let lines = |text, bambu| found(text, bambu).collect::<Vec<_>>();
        assert_eq!(
            lines("G28\n \t;TYPE:Custom\n; TYPE:x", false),
            [";TYPE:Custom"]
        );
        assert_eq!(lines("G1 X1 ;TYPE:Custom\n;\n;T", false), [""; 0]);
        // Each kind of printer has its own.
        assert_eq!(lines(";TYPE:x\n; FEATURE: x", true), ["; FEATURE: x"]);
        assert_eq!(
            lines("; FEATURE: x\n;@TOTAL_COST@", false),
            [";@TOTAL_COST@"]
        );
    }

    #[test]
    fn five_at_most_and_each_once() {
        let settings = Settings::from_json(
            r#"{"machine_start_gcode": ";WIPE_START\n;WIPE_START\n;WIPE_END",
                "filament_start_gcode": [";HEIGHT:1", ";HEIGHT:1", ";HEIGHT:2", ";HEIGHT:3",
                                         ";HEIGHT:4"]}"#,
        )
        .unwrap();
        let said = warnings(&settings, false);
        assert_eq!(said.len(), 5);
        assert_eq!(
            said[1],
            Warning::Reserved {
                key: "machine_start_gcode",
                line: ";WIPE_END".to_owned()
            }
        );
    }
}
