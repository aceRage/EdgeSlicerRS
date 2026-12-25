//! "Edit Custom G-code": the placeholders a custom G-code may use and what
//! each is, and the check of the text as it is typed (EditGCodeDialog.cpp;
//! Tab.cpp `validate_custom_gcode`). The page has the window; what it
//! lists and colours comes from here. The check stops nothing.
//!
//! The list is data, `placeholders.json`, made from the reference's source
//! by `tools/make_placeholders.py`. Differences from the reference's list:
//!
//! - What a print host asks for to be let in (`printhost_apikey`,
//!   `printhost_password` and the like) is not offered: a G-code file is
//!   passed on, and a password in it with it.
//! - A setting with a value for each extruder or filament stands under the
//!   page it is on. The reference looks for it there by the name of its
//!   field (`nozzle_diameter#0`), does not find it and leaves it loose
//!   under "Printer settings".

mod lint;
#[cfg(test)]
mod tests;

use std::{collections::HashSet, sync::OnceLock};

use edge_config::Kind;
use lint::{Code, Issue};
use serde_json::{Value, json};

use super::{PAGES, Session};
use crate::api::{
    export,
    i18n::{fill, tr, trn},
    lock, needed,
};

/// The calls answered here.
pub(in crate::api) const JSON: [&str; 2] = ["gcode_placeholders", "gcode_check"];

/// The placeholders, as `tools/make_placeholders.py` writes them.
const PLACEHOLDERS: &str = include_str!("gcode_box/placeholders.json");

/// Settings that let one into a print host: known, and not offered.
const SECRETS: [&str; 5] = [
    "printhost_apikey",
    "printhost_authorization_type",
    "printhost_cafile",
    "printhost_password",
    "printhost_user",
];

/// The most reserved lines a warning names.
const RESERVED_NAMED: usize = 5;

struct Data {
    json: Value,
    known: HashSet<String>,
    keywords: HashSet<String>,
}

fn names(list: &Value) -> impl Iterator<Item = &str> {
    list.as_array().into_iter().flatten().filter_map(|each| {
        each.as_str()
            .or_else(|| each.get("key").and_then(Value::as_str))
    })
}

fn data() -> &'static Data {
    static DATA: OnceLock<Data> = OnceLock::new();
    DATA.get_or_init(|| {
        let json: Value = serde_json::from_str(PLACEHOLDERS).expect("placeholders.json is JSON");
        let mut known: HashSet<String> = ["described", "presets", "config", "runtime"]
            .into_iter()
            .flat_map(|list| names(&json[list]))
            .map(str::to_owned)
            .collect();
        for group in json["groups"].as_array().into_iter().flatten() {
            let inside = group["groups"].as_array().map_or(&[][..], Vec::as_slice);
            for each in std::iter::once(group).chain(inside) {
                known.extend(names(&each["params"]).map(str::to_owned));
            }
        }
        let keywords = names(&json["keywords"]).map(str::to_owned).collect();
        Data {
            json,
            known,
            keywords,
        }
    })
}

/// The tree of the window for one G-code (`key`), each leaf with what is
/// said of it (`init_params_list`).
fn placeholders(key: &str) -> Value {
    let json = &data().json;
    let lists: HashSet<&str> = names(&json["lists"]).collect();
    let mut groups = json["groups"].as_array().cloned().unwrap_or_default();
    let own: Vec<&Value> = names(&json["specific"][key])
        .filter_map(|name| {
            let mut all = json["described"].as_array().into_iter().flatten();
            all.find(|each| each["key"] == name)
        })
        .collect();
    if !own.is_empty() {
        groups.push(json!({
            "title": "Specific for %1%",
            "name": key,
            "open": true,
            "params": own,
        }));
    }

    // "Presets": each kind's settings by the page they stand on, then
    // those that stand on none.
    let all: Value = serde_json::from_str(PAGES).expect("settings_pages.json is JSON");
    let mut unpaged: Vec<&Value> = Vec::new();
    for option in json["settings"].as_array().into_iter().flatten() {
        if option["key"]
            .as_str()
            .is_some_and(|key| !SECRETS.contains(&key))
        {
            unpaged.push(option);
        }
    }
    let held = |book: &str| {
        let keys: HashSet<&str> = edge_config::preset_options(match book {
            "process" => Kind::Process,
            "filament" => Kind::Filament,
            _ => Kind::Machine,
        })
        .collect();
        let params: Vec<&Value> = unpaged
            .iter()
            .filter(|option| option["key"].as_str().is_some_and(|key| keys.contains(key)))
            .copied()
            .collect();
        json!(params)
    };
    let mut presets = Vec::new();
    for (title, book) in [
        ("Print settings", "process"),
        ("Filament settings", "filament"),
        ("Printer settings", "printer"),
    ] {
        let options = &all[book]["options"];
        let pages: Vec<Value> = all[book]["pages"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|page| {
                let mut keys: Vec<&str> = page["groups"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .flat_map(|group| group["lines"].as_array().into_iter().flatten())
                    .flat_map(|line| names(&line["keys"]))
                    .filter(|key| data().known.contains(*key) && !SECRETS.contains(key))
                    .collect();
                keys.sort_unstable();
                keys.dedup();
                let params: Vec<Value> = keys
                    .into_iter()
                    .map(|key| {
                        let option = &options[key];
                        let mut made = json!({
                            "key": key,
                            "type": type_name(option["type"].as_str().unwrap_or_default()),
                            "list": lists.contains(key),
                        });
                        for name in ["label", "full_label", "tooltip"] {
                            if let Some(said) =
                                option[name].as_str().filter(|said| !said.is_empty())
                            {
                                made[name] = said.into();
                            }
                        }
                        made
                    })
                    .collect();
                json!({ "title": page["title"], "params": params })
            })
            .filter(|page| {
                page["params"]
                    .as_array()
                    .is_some_and(|params| !params.is_empty())
            })
            .collect();
        presets.push(json!({ "title": title, "groups": pages, "params": held(book) }));
    }
    groups.push(json!({ "title": "Presets", "groups": presets, "params": json["presets"] }));
    json!({ "groups": groups })
}

/// The window's name for a kind of value (`selection_changed`).
fn type_name(kind: &str) -> &str {
    match kind {
        "int" => "integer",
        "strings" => "string",
        "points" => "point",
        "float_or_percent" => "float or percent",
        other => other,
    }
}

/// What is said of an issue (`issue_message`).
fn message(issue: &Issue) -> String {
    match issue.code {
        Code::UnknownPlaceholder => fill(&tr("Unknown placeholder \"%1%\""), &[&issue.name]),
        Code::UnclosedBrace => tr("'{' has no matching '}'"),
        Code::StrayClosingBrace => tr("'}' has no matching '{'"),
        Code::MalformedLegacy => tr("'[' must enclose a placeholder name, like [bed_temperature]"),
        Code::UnclosedString => tr("Unterminated string or regular expression"),
        Code::UnbalancedBracket => tr("Unbalanced parentheses or brackets"),
        Code::IfWithoutEndif => tr("'if' has no matching 'endif'"),
        Code::ElseWithoutIf => fill(&tr("'%1%' has no matching 'if'"), &[&issue.name]),
        Code::EndifWithoutIf => tr("'endif' has no matching 'if'"),
    }
}

/// The comments of `text` that say what only the slicer may (GCodeProcessor
/// `contains_reserved_tags`), at most [`RESERVED_NAMED`]: the preview and
/// the time of the print are read from them.
fn reserved(text: &str, bambu: bool) -> Vec<&str> {
    let tags = &data().json["reserved"][if bambu { "bambu" } else { "others" }];
    text.lines()
        .filter_map(|line| line.trim_start_matches([' ', '\t']).strip_prefix(';'))
        .filter(|comment| names(tags).any(|tag| comment.starts_with(tag)))
        .take(RESERVED_NAMED)
        .collect()
}

/// The check of `text`, positions in UTF-16 units as the page counts them.
fn checked(text: &str, bambu: bool) -> Value {
    let found = lint::check(text, &|name| data().known.contains(name), &|word| {
        data().keywords.contains(word)
    });
    // Both lists are sorted: one walk over the text for each.
    let units = |places: Vec<(usize, usize)>| -> Vec<(usize, usize)> {
        let (mut byte, mut unit) = (0, 0);
        let mut at = |to: usize| {
            unit += text[byte..to].encode_utf16().count();
            byte = to;
            unit
        };
        places
            .into_iter()
            .map(|(start, length)| {
                let from = at(start);
                (from, text[start..start + length].encode_utf16().count())
            })
            .collect()
    };
    let places = units(
        found
            .spans
            .iter()
            .map(|span| (span.start, span.length))
            .collect(),
    );
    let spans: Vec<Value> = found
        .spans
        .iter()
        .zip(places)
        .map(|(span, (start, length))| json!([start, length, span.style.name()]))
        .collect();
    let places = units(
        found
            .issues
            .iter()
            .map(|issue| (issue.start, issue.length))
            .collect(),
    );
    let issues: Vec<Value> = found
        .issues
        .iter()
        .zip(places)
        .map(|(issue, (start, length))| {
            json!({
                "start": start,
                "length": length,
                "line": issue.line,
                "error": issue.is_error(),
                "message": message(issue),
            })
        })
        .collect();
    let errors = found.issues.iter().filter(|issue| issue.is_error()).count();
    let status = match found.issues.first() {
        None => tr("No problems found"),
        Some(first) => fill(
            &tr("%1% error(s), %2% warning(s). Line %3%: %4%"),
            &[
                &errors,
                &(found.issues.len() - errors),
                &first.line,
                &message(first),
            ],
        ),
    };
    let tags = reserved(text, bambu);
    let warning = (!tags.is_empty()).then(|| {
        let lines: String = std::iter::once(":\n".to_owned())
            .chain(tags.iter().map(|tag| format!(";{tag}\n")))
            .collect();
        fill(
            &trn(
                "Following line %s contains reserved keywords.\nPlease remove it, or will beat G-code visualization and printing time estimation.",
                "Following lines %s contain reserved keywords.\nPlease remove them, or will beat G-code visualization and printing time estimation.",
                tags.len() as u64,
            ),
            &[&lines],
        )
    });
    json!({
        "spans": spans,
        "issues": issues,
        "errors": errors,
        "status": status,
        "reserved": warning,
    })
}

impl Session {
    /// `gcode_placeholders` { key }: the window's tree for that G-code.
    /// `gcode_check` { project, text }: the pieces to colour, what is wrong
    /// and the warning of reserved words.
    pub(in crate::api) fn gcode_box_json(&self, name: &str, args: &Value) -> Result<Value, String> {
        if name == "gcode_placeholders" {
            return Ok(placeholders(needed(args, "key")?));
        }
        let bambu = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            export::is_bambu(&project.choices, project.file.as_deref())
        };
        let text = args["text"].as_str().ok_or("text was not given")?;
        Ok(checked(text, bambu))
    }
}
