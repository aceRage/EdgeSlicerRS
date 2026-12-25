use std::collections::BTreeSet;

use super::{
    lint::{Checked, Style, check},
    *,
};

const NAMES: [&str; 8] = [
    "temperature",
    "bed_temperature",
    "current_extruder",
    "layer_z",
    "layer_num",
    "filament_type",
    "first_layer_temperature",
    "nozzle_diameter",
];

fn read(text: &str) -> Checked {
    check(text, &|name| NAMES.contains(&name), &|word| {
        data().keywords.contains(word)
    })
}

fn codes(text: &str) -> Vec<Code> {
    read(text).issues.iter().map(|issue| issue.code).collect()
}

fn style_at(found: &Checked, at: usize) -> Option<Style> {
    found
        .spans
        .iter()
        .find(|span| (span.start..span.start + span.length).contains(&at))
        .map(|span| span.style)
}

// The reference's own tests (tests/libslic3r/test_gcode_template_lint.cpp),
// what they expect unchanged.

#[test]
fn a_clean_template_has_no_issues() {
    let text = "G28 ; home all\n\
        M104 S{temperature[current_extruder]} ; nozzle\n\
        M140 S[bed_temperature]\n\
        {if layer_num == 0}\n\
        G1 Z{layer_z + 0.2} F600\n\
        {elsif layer_num > 3}M117 later\n\
        {else}\n\
        M117 [first_layer_temperature_0]\n\
        {endif}\n\
        {local purge = 5.0; global g_count = 1}G1 E{purge} ; {g_count}\n\
        {if one_of(filament_type[current_extruder], \"TPU\", \"PVA\") then 1 else 2 endif}\n\
        M117 {temperature[current_extruder] > 200 ? \"hot\" : \"cold\"}\n\
        T[current_extruder]\n";
    assert_eq!(read(text).issues, []);
}

#[test]
fn a_template_is_split_into_the_references_pieces() {
    let text =
        "G1 X10.5 Y-2 F{layer_z} ; move [layer_z]\nPRINT_START EXTRUDER=200\n{if true}M117{endif}";
    let found = read(text);
    assert_eq!(found.issues, []);
    for (piece, style) in [
        ("G1", Style::Command),
        ("X10.5", Style::Param),
        ("10.5", Style::Param),
        ("Y-2", Style::Param),
        ("{layer_z}", Style::Brace),
        ("layer_z}", Style::Variable),
        ("; move", Style::Comment),
        ("move", Style::Comment),
        ("[layer_z]", Style::Brace),
        ("layer_z]", Style::Variable),
        ("PRINT_START", Style::Command),
        ("EXTRUDER", Style::Param),
        ("200", Style::Number),
        ("if", Style::Keyword),
        ("true", Style::Keyword),
        ("endif", Style::Keyword),
    ] {
        assert_eq!(
            style_at(&found, text.find(piece).unwrap()),
            Some(style),
            "{piece}"
        );
    }
    for pair in found.spans.windows(2) {
        assert!(pair[0].start + pair[0].length <= pair[1].start);
    }
}

#[test]
fn a_pattern_is_told_from_a_division_and_its_words_are_no_placeholders() {
    let text =
        "{if filament_type[0] =~ /PLA.*/ and nozzle_diameter[0] / 2 >= 0.2}M117 \"x\"{endif}";
    let found = read(text);
    assert_eq!(found.issues, []);
    for (piece, style) in [
        ("/PLA", Style::String),
        ("/ 2", Style::Operator),
        ("0.2", Style::Number),
        ("and", Style::Keyword),
    ] {
        assert_eq!(
            style_at(&found, text.find(piece).unwrap()),
            Some(style),
            "{piece}"
        );
    }
    let text =
        "{if filament_type[0] == \"not_a_key\" or filament_type[0] =~ /.*ALSO_NOT.*/}{endif}";
    assert_eq!(read(text).issues, []);
}

#[test]
fn an_unknown_placeholder_is_a_warning() {
    let text = "M104 S{temprature}\nM140 S[bed_temp]\nM117 [temperature_1] [temperature_x]\n";
    let found = read(text).issues;
    let said: Vec<_> = found
        .iter()
        .map(|issue| (issue.name.as_str(), issue.line, issue.is_error()))
        .collect();
    assert_eq!(
        said,
        [
            ("temprature", 1, false),
            ("bed_temp", 2, false),
            ("temperature_x", 3, false)
        ]
    );
    assert_eq!((found[0].start, found[0].length), (7, 10));
    assert_eq!(codes("{my_var}{local my_var = 1}"), []);
}

#[test]
fn braces_and_brackets_are_matched() {
    let found = read("G1 Z{layer_z\nG1 X0\n").issues;
    assert_eq!(
        (found.len(), found[0].code, found[0].start),
        (1, Code::UnclosedBrace, 4)
    );
    let found = read("{layer_z {layer_num}").issues;
    assert_eq!(
        (found.len(), found[0].code, found[0].start),
        (1, Code::UnclosedBrace, 0)
    );
    let found = read("G1 X0}\n").issues;
    assert_eq!(
        (found.len(), found[0].code, found[0].start),
        (1, Code::StrayClosingBrace, 5)
    );
    let found = read("M117 [1]\nM117 [layer_z\n").issues;
    assert_eq!(found.len(), 2);
    assert_eq!(
        (found[0].code, found[1].code),
        (Code::MalformedLegacy, Code::MalformedLegacy)
    );
    assert_eq!(found[1].line, 2);
    assert_eq!(codes("M104 S[temperature[current_extruder]]"), []);
    let found = read("M104 S[temperature[extruder_idx]]").issues;
    assert_eq!((found.len(), found[0].name.as_str()), (1, "extruder_idx"));
    for text in ["{max(layer_z, 1}", "{layer_z)}", "{temperature[0)]}"] {
        assert_eq!(codes(text), [Code::UnbalancedBracket], "{text}");
    }
    assert!(codes("{if filament_type[0] == \"PLA}\nG1\n").contains(&Code::UnclosedString));
}

#[test]
fn an_if_has_its_endif() {
    let found = read("G28\n{if layer_num == 0}\nG1 Z1\n").issues;
    assert_eq!((found.len(), found[0].code), (1, Code::IfWithoutEndif));
    assert_eq!((found[0].line, found[0].start), (2, 5));
    assert_eq!(codes("G1\n{endif}\n"), [Code::EndifWithoutIf]);
    assert_eq!(
        codes("{else}{elsif true}"),
        [Code::ElseWithoutIf, Code::ElseWithoutIf]
    );
    assert_eq!(codes("{if true}{if false}a{else}b{endif}{endif}"), []);
    assert_eq!(codes("{if true}{if false}a{endif}"), [Code::IfWithoutEndif]);
    assert_eq!(codes("{if true then 1 else 2 endif}"), []);
    assert_eq!(codes("{if true then 1 else 2}"), [Code::IfWithoutEndif]);
}

/// Every G-code of every machine shipped is without an error: the window
/// must not mark a profile of the vendor's as broken.
#[test]
fn no_shipped_machine_gcode_has_an_error() {
    let profiles = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../reference/EdgeSlicer/resources/profiles"
    );
    let (mut templates, mut unknown) = (0, BTreeSet::new());
    let mut folders: Vec<_> = std::fs::read_dir(profiles)
        .expect("the profiles are there")
        .map(|vendor| vendor.unwrap().path().join("machine"))
        .filter(|folder| folder.is_dir())
        .collect();
    while let Some(folder) = folders.pop() {
        for file in std::fs::read_dir(folder).unwrap() {
            let path = file.unwrap().path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            if path.extension().is_none_or(|kind| kind != "json") {
                continue;
            }
            let Ok(Value::Object(preset)) = serde_json::from_slice(&std::fs::read(&path).unwrap())
            else {
                continue;
            };
            for (key, value) in preset.iter().filter(|(key, _)| key.contains("gcode")) {
                let Some(gcode) = value.as_str() else {
                    continue;
                };
                templates += 1;
                let found = check(
                    &super::super::unescaped(gcode),
                    &|name| data().known.contains(name),
                    &|word| data().keywords.contains(word),
                );
                for issue in found.issues {
                    assert!(
                        !issue.is_error(),
                        "{} {key} line {}: {:?}",
                        path.display(),
                        issue.line,
                        issue.code
                    );
                    unknown.insert(issue.name);
                }
            }
        }
    }
    assert!(templates > 1000, "{templates} templates");
    assert!(unknown.len() < 40, "{unknown:?}");
}

/// What the window's groups hold, by the reference's source.
#[test]
fn the_list_holds_the_references_groups() {
    let tree = placeholders("change_filament_gcode");
    let titles: Vec<&str> = tree["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| group["title"].as_str().unwrap())
        .collect();
    assert_eq!(
        titles,
        [
            "[Global] Slicing State",
            "Slicing State",
            "Print Statistics",
            "Objects Info",
            "Dimensions",
            "Temperatures",
            "Timestamps",
            "Specific for %1%",
            "Presets",
        ]
    );
    let own = &tree["groups"][7];
    let keys: Vec<&str> = names(&own["params"]).collect();
    // In the order the reference lists them, without `fan_speed`, which has no kind.
    assert_eq!(
        keys[..4],
        ["layer_num", "layer_z", "max_layer_z", "next_extruder"]
    );
    assert_eq!(keys.len(), 60);
    assert!(!keys.contains(&"fan_speed"));
    // A G-code with none of its own has no such group.
    let tree = placeholders("machine_pause_gcode");
    assert_eq!(tree["groups"].as_array().unwrap().len(), 8);

    let presets = &tree["groups"][7];
    let page = |book: usize, title: &str| -> Vec<Value> {
        let pages = presets["groups"][book]["groups"].as_array().unwrap();
        let page = pages.iter().find(|page| page["title"] == title);
        page.unwrap()["params"].as_array().unwrap().clone()
    };
    let nozzle = page(2, "Extruder %d");
    let nozzle = nozzle
        .iter()
        .find(|option| option["key"] == "nozzle_diameter")
        .unwrap();
    assert_eq!(
        (&nozzle["type"], &nozzle["list"]),
        (&json!("float"), &json!(true))
    );
    let quality = page(0, "Quality");
    let height = quality
        .iter()
        .find(|option| option["key"] == "layer_height")
        .unwrap();
    assert_eq!(
        (&height["label"], &height["list"]),
        (&json!("Layer height"), &json!(false))
    );
    // What lets one into a print host is offered nowhere.
    let all = tree.to_string();
    assert!(all.contains("\"print_host\"") && all.contains("\"printhost_port\""));
    for secret in SECRETS {
        assert!(
            !all.contains(secret) && data().known.contains(secret),
            "{secret}"
        );
    }
}

/// Positions are the page's: UTF-16 units, not bytes.
#[test]
fn the_page_gets_its_own_positions() {
    let answer = checked("M117 60°😀 {nope}", false);
    assert_eq!(answer["issues"][0]["start"], 12);
    assert_eq!(
        answer["issues"][0]["message"],
        "Unknown placeholder \"nope\""
    );
    assert_eq!(
        answer["status"],
        "0 error(s), 1 warning(s). Line 1: Unknown placeholder \"nope\""
    );
    assert_eq!(answer["errors"], 0);
    assert_eq!(checked("G28", false)["status"], "No problems found");
}

/// `contains_reserved_tags`: by the printer's kind, indented too, five at
/// the most, and only what a line begins with.
#[test]
fn reserved_comments_are_named() {
    assert_eq!(
        reserved(
            "G1\n;TYPE:Skirt\n  ;WIPE_START\n; TYPE:x\nG1 ;TYPE:y",
            false
        ),
        ["TYPE:Skirt", "WIPE_START"]
    );
    assert_eq!(
        reserved("; FEATURE: Skirt\n;TYPE:Skirt", true),
        [" FEATURE: Skirt"]
    );
    assert_eq!(reserved(&";TYPE:x\n".repeat(9), false).len(), 5);
    let said = checked(";LAYER_CHANGE", false)["reserved"].clone();
    assert!(
        said.as_str()
            .unwrap()
            .starts_with("Following line :\n;LAYER_CHANGE\n contains reserved keywords."),
        "{said}"
    );
    assert_eq!(checked("; mine", false)["reserved"], Value::Null);
}
