//! The tools this build has: each is one of the reference's, with its name
//! and arguments as the reference's own `tools/list` gives them
//! (`reference_tools.json`, tools/make_mcp_tools.py), and what runs it here.

use std::{collections::BTreeMap, sync::Arc};

use serde_json::{Map, Value, json};

use super::{Fail, Mcp, Reply, jobs::Job};

const REFERENCE: &str = include_str!("reference_tools.json");

/// What the reference's tools take that this app has nothing for yet: the
/// tool, the argument, and the values it lacks (none: all of it). Left out of
/// what is listed, so that a call with it is refused and not taken for done.
const LACKS: &[(&str, &str, &[&str])] = &[
    ("view_set", "settings_view", &[]),
    ("view_set", "custom_view", &[]),
    ("view_set", "gizmo", &["inset", "no_top_layers"]),
    ("settings_page_select", "setting", &[]),
    ("widget_click", "button", &["left_slow"]),
    ("paint_facets", "kind", &["inset", "open_top"]),
    ("paint_facets", "state", &["inset", "open_top"]),
    ("paint_facets", "painted_state", &["inset", "open_top"]),
    ("paint_facets", "slot", &[]),
    ("paint_facets", "painted_slot", &[]),
    ("clear_painting", "kind", &["inset", "open_top"]),
];

/// Takes what a tool lacks here out of its arguments.
fn without_lacks(name: &str, schema: &mut Value) {
    for (_, argument, values) in LACKS.iter().filter(|(tool, ..)| *tool == name) {
        let Some(all) = schema["properties"].as_object_mut() else {
            continue;
        };
        if values.is_empty() {
            all.remove(*argument);
        } else if let Some(known) =
            (all.get_mut(*argument)).and_then(|one| one["enum"].as_array_mut())
        {
            known.retain(|one| !values.iter().any(|value| one == value));
        }
    }
}

/// Which calls a tool may go beside (CommandTypes.hpp `GuardClass`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Guard {
    /// Only looks: answered at once, whatever goes on.
    Look,
    /// Ends what holds the others up: allowed beside a dialog and a slice.
    Recover,
    /// Changes something: refused behind a dialog and while a slice, or
    /// another long operation of a tool's, holds the project.
    Change,
}

pub type Run = fn(&Arc<Mcp>, &Value, &Job) -> Result<Reply, Fail>;

/// A tool as this app has it.
pub struct Entry {
    pub name: &'static str,
    pub guard: Guard,
    pub run: Run,
    /// What differs here from the reference's description, for its reader.
    pub here: &'static str,
}

pub struct Tool {
    pub entry: &'static Entry,
    pub schema: Value,
    listed: Value,
}

pub struct Catalogue {
    tools: Vec<Tool>,
    /// The reference's tools this app has nothing for.
    later: Vec<String>,
}

impl Catalogue {
    /// The tools of `entries`, in the reference's order.
    pub fn new(entries: &[&'static [Entry]]) -> Self {
        let mut here: BTreeMap<&str, &'static Entry> = entries
            .iter()
            .flat_map(|family| family.iter())
            .map(|entry| (entry.name, entry))
            .collect();
        let reference: Vec<Value> =
            serde_json::from_str(REFERENCE).expect("the file is written by a script");
        let (mut tools, mut later) = (Vec::new(), Vec::new());
        for mut listed in reference {
            let name = listed["name"].as_str().unwrap_or_default().to_owned();
            let Some(entry) = here.remove(name.as_str()) else {
                later.push(name);
                continue;
            };
            if !entry.here.is_empty() {
                let text = listed["description"].as_str().unwrap_or_default();
                listed["description"] = json!(format!("{} In the reference: {text}", entry.here));
            }
            without_lacks(entry.name, &mut listed["inputSchema"]);
            tools.push(Tool {
                entry,
                schema: listed["inputSchema"].clone(),
                listed,
            });
        }
        assert!(
            here.is_empty(),
            "not tools of the reference: {:?}",
            here.keys()
        );
        Self { tools, later }
    }

    pub fn listed(&self) -> Vec<&Value> {
        self.tools.iter().map(|tool| &tool.listed).collect()
    }

    pub fn find(&self, name: &str) -> Option<&Tool> {
        self.tools.iter().find(|tool| tool.entry.name == name)
    }

    pub fn unknown(&self, name: &str) -> String {
        if self.later.iter().any(|one| one == name) {
            return format!(
                "Unknown tool: {name}; the reference has it; this app has nothing for it to work on"
            );
        }
        format!("Unknown tool: {name}")
    }

    /// The names nearest to `name` (`similar`), at most three.
    pub fn similar(&self, name: &str) -> Vec<&'static str> {
        let mut near: Vec<(usize, &'static str)> = (self.tools.iter())
            .map(|tool| tool.entry.name)
            .map(|one| {
                (
                    if one.contains(name) {
                        0
                    } else {
                        distance(name, one)
                    },
                    one,
                )
            })
            .filter(|(far, _)| *far <= (name.len() / 2).max(3))
            .collect();
        near.sort_unstable();
        near.into_iter().take(3).map(|(_, name)| name).collect()
    }

    #[cfg(test)]
    pub fn later(&self) -> &[String] {
        &self.later
    }
}

/// How many letters are put in, taken out or changed (`edit_distance`).
fn distance(a: &str, b: &str) -> usize {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, left) in a.iter().enumerate() {
        let mut across = row[0];
        row[0] = i + 1;
        for (j, right) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (above + 1)
                .min(row[j] + 1)
                .min(across + usize::from(left != right));
            across = above;
        }
    }
    row[b.len()]
}

// ---- arguments (McpArguments.cpp) ----

fn type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(number) if number.is_f64() => "number",
        Value::Number(_) => "integer",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn fits(value: &Value, kind: &Value) -> bool {
    match kind {
        Value::Array(kinds) => kinds.iter().any(|kind| fits(value, kind)),
        Value::String(kind) => match kind.as_str() {
            "number" => value.is_number(),
            // Whole however it was written, 3.0 too.
            "integer" => value
                .as_f64()
                .is_some_and(|number| number.fract() == 0.0 && number.abs() < 9e15),
            kind => type_name(value) == kind,
        },
        _ => true,
    }
}

/// What is wrong with a value, or nothing (`validate_value`).
fn wrong(schema: &Value, value: &Value, path: &str) -> Option<String> {
    let dotted = |key: &str| match path {
        "" => key.to_owned(),
        path => format!("{path}.{key}"),
    };
    if let Some(kind) = schema.get("type")
        && !fits(value, kind)
    {
        let kind = kind
            .as_str()
            .map_or_else(|| kind.to_string(), str::to_owned);
        return Some(format!(
            "{path} must be of type {kind}, got {}",
            type_name(value)
        ));
    }
    if let Some(Value::Array(choices)) = schema.get("enum")
        && !choices.contains(value)
    {
        return Some(format!("{path} must be one of {}", schema["enum"]));
    }
    if let Some(number) = value.as_f64() {
        let bound = |key: &str| schema.get(key).and_then(Value::as_f64);
        for (key, sign, bad) in [
            (
                "minimum",
                ">=",
                bound("minimum").is_some_and(|b| number < b),
            ),
            (
                "exclusiveMinimum",
                ">",
                bound("exclusiveMinimum").is_some_and(|b| number <= b),
            ),
            (
                "maximum",
                "<=",
                bound("maximum").is_some_and(|b| number > b),
            ),
        ] {
            if bad {
                return Some(format!("{path} must be {sign} {}", schema[key]));
            }
        }
    }
    if let Value::Array(items) = value {
        let bound = |key: &str| schema.get(key).and_then(Value::as_u64);
        if let Some(least) = bound("minItems").filter(|least| (items.len() as u64) < *least) {
            let s = if least == 1 { "" } else { "s" };
            return Some(format!("{path} must hold at least {least} item{s}"));
        }
        // Left to the tools by the reference; here refused with the rest.
        if let Some(most) = bound("maxItems").filter(|most| (items.len() as u64) > *most) {
            return Some(format!("{path} must hold at most {most} items"));
        }
        if let Some(inner) = schema.get("items") {
            for (at, item) in items.iter().enumerate() {
                if let Some(error) = wrong(inner, item, &format!("{path}[{at}]")) {
                    return Some(error);
                }
            }
        }
    }
    if let (Value::Object(given), Some(Value::Object(known))) = (value, schema.get("properties")) {
        for (key, item) in given {
            match known.get(key) {
                Some(inner) => {
                    if let Some(error) = wrong(inner, item, &dotted(key)) {
                        return Some(error);
                    }
                }
                None if schema["additionalProperties"] == false => {
                    let names: Vec<&String> = known.keys().collect();
                    return Some(format!(
                        "unknown argument {} (accepted: {})",
                        dotted(key),
                        json!(names)
                    ));
                }
                None => {}
            }
        }
        for key in schema["required"].as_array().into_iter().flatten() {
            if let Some(key) = key.as_str().filter(|key| !given.contains_key(*key)) {
                return Some(format!("{} is required", dotted(key)));
            }
        }
    }
    None
}

/// Names reached for in place of the ones the tools take
/// (`argument_aliases`).
const ALIASES: [(&str, &str); 10] = [
    ("ref", "target"),
    ("key", "keys"),
    ("text", "value"),
    ("action", "id"),
    ("action", "button"),
    ("object", "objects"),
    ("plate", "plates"),
    ("filter", "query"),
    ("settings", "values"),
    ("type", "shape"),
];

/// A value written in another JSON form than the one wanted: a number or a
/// list as text, a single item where a list goes (`coerce_value`).
fn coerce(schema: &Value, value: &mut Value) {
    let Some(kind) = schema.get("type") else {
        return;
    };
    if let Some(text) = value.as_str()
        && let Ok(read) = serde_json::from_str::<Value>(text)
    {
        let whole = kind == "integer"
            || kind
                .as_array()
                .is_some_and(|kinds| kinds.iter().any(|kind| kind == "integer"));
        if (!fits(value, kind) && fits(&read, kind)) || (whole && (read.is_i64() || read.is_u64()))
        {
            *value = read;
            return;
        }
    }
    if kind == "array" && !value.is_array() {
        let mut item = value.clone();
        if let Some(inner) = schema.get("items") {
            coerce(inner, &mut item);
        }
        let list = json!([item]);
        if wrong(schema, &list, "").is_none() {
            *value = list;
        }
    }
}

/// Puts the arguments in the tool's own form (`normalize_arguments`), and
/// says what is wrong with them.
pub fn check(tool: &Tool, args: &mut Value) -> Result<(), Fail> {
    let name = tool.entry.name;
    let refuse = |error: &str| {
        Fail::new(
            "invalid_argument",
            format!("Invalid arguments for {name}: {error}"),
        )
        .with(json!({
            "hint": format!("The inputSchema of {name} in tools/list gives its parameters"),
        }))
    };
    let Value::Object(given) = args else {
        return Err(refuse("arguments must be an object"));
    };
    let none = Map::new();
    let known = tool.schema["properties"].as_object().unwrap_or(&none);
    for (alias, wanted) in ALIASES {
        if known.contains_key(alias) || given.contains_key(wanted) {
            continue;
        }
        let (Some(schema), Some(value)) = (known.get(wanted), given.get(alias)) else {
            continue;
        };
        let mut value = value.clone();
        coerce(schema, &mut value);
        if wrong(schema, &value, wanted).is_none() {
            given.remove(alias);
            given.insert(wanted.to_owned(), value);
        }
    }
    for (key, value) in given.iter_mut() {
        if let Some(schema) = known.get(key) {
            coerce(schema, value);
        }
    }
    match wrong(&tool.schema, args, "") {
        Some(error) => Err(refuse(&error)),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nothing(_: &Arc<Mcp>, _: &Value, _: &Job) -> Result<Reply, Fail> {
        Ok(json!({}).into())
    }

    fn tool(schema: Value) -> Tool {
        static ENTRY: Entry = Entry {
            name: "a_tool",
            guard: Guard::Look,
            run: nothing,
            here: "",
        };
        Tool {
            entry: &ENTRY,
            schema,
            listed: Value::Null,
        }
    }

    #[test]
    fn arguments_are_checked_as_the_reference_checks_them() {
        let tool = tool(json!({
            "type": "object", "additionalProperties": false, "required": ["shape"],
            "properties": {
                "shape": { "type": "string", "enum": ["cube", "sphere"] },
                "objects": { "type": "array", "items": { "type": "integer", "minimum": 0 }, "minItems": 1 },
                "plates": { "type": ["string", "integer"] },
                "size": { "type": "number", "exclusiveMinimum": 0, "maximum": 10 },
            },
        }));
        let read = |mut args: Value| {
            check(&tool, &mut args)
                .map(|()| args)
                .map_err(|fail| fail.message)
        };
        for (given, wanted) in [
            (json!({ "shape": "cube" }), json!({ "shape": "cube" })),
            (json!({ "type": "cube" }), json!({ "shape": "cube" })),
            (
                json!({ "shape": "cube", "object": 2, "plate": "1", "size": "2.5" }),
                json!({ "shape": "cube", "objects": [2], "plates": 1, "size": 2.5 }),
            ),
            (
                json!({ "shape": "cube", "plates": "current" }),
                json!({ "shape": "cube", "plates": "current" }),
            ),
        ] {
            assert_eq!(read(given.clone()), Ok(wanted), "{given}");
        }
        for (given, said) in [
            (json!({}), "shape is required"),
            (
                json!({ "shape": "Cube" }),
                "shape must be one of [\"cube\",\"sphere\"]",
            ),
            (
                json!({ "shape": "cube", "objects": [-1] }),
                "objects[0] must be >= 0",
            ),
            (
                json!({ "shape": "cube", "objects": [] }),
                "objects must hold at least 1 item",
            ),
            (json!({ "shape": "cube", "size": 0 }), "size must be > 0"),
            (json!({ "shape": "cube", "size": 11 }), "size must be <= 10"),
            (
                json!({ "shape": "cube", "size": true }),
                "size must be of type number, got boolean",
            ),
            (
                json!({ "shape": "cube", "x": 1 }),
                "unknown argument x (accepted: ",
            ),
            (json!([]), "arguments must be an object"),
        ] {
            let error = read(given.clone()).unwrap_err();
            assert!(
                error.starts_with(&format!("Invalid arguments for a_tool: {said}")),
                "{given}: {error}"
            );
        }
    }

    /// The reference's list of tools is the one its source registers: a new
    /// pin's tool shows here until tools/make_mcp_tools.py was run.
    #[test]
    fn the_list_is_the_references_source() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/EdgeSlicer/src/slic3r/GUI/Mcp/Tools");
        let mut source = std::collections::BTreeSet::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
            for (at, _) in text.match_indices("tool(") {
                let Some(rest) = text[at + 5..].trim_start().strip_prefix('"') else {
                    continue;
                };
                let Some((name, _)) = rest.split_once("\",") else {
                    continue;
                };
                if !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
                    source.insert(name.to_owned());
                }
            }
        }
        // Not listed there: what `widget_set` uses inside.
        assert!(source.remove("canvas_field_set"));
        let listed: Vec<Value> = serde_json::from_str(REFERENCE).unwrap();
        let listed: std::collections::BTreeSet<String> = listed
            .iter()
            .map(|tool| tool["name"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(source, listed);
    }

    /// What a tool lacks here is refused, not passed over, and each entry of
    /// the table is one of the reference's.
    #[test]
    fn what_a_tool_lacks_is_not_offered() {
        let reference: Vec<Value> = serde_json::from_str(REFERENCE).unwrap();
        let offered = Catalogue::new(super::super::tools::ALL);
        for (name, argument, values) in LACKS {
            let listed = reference.iter().find(|one| one["name"] == *name).unwrap();
            let theirs = &listed["inputSchema"]["properties"][argument];
            assert!(theirs.is_object(), "{name} {argument}");
            let here = &offered.find(name).unwrap().schema["properties"][argument];
            assert_eq!(here.is_null(), values.is_empty(), "{name} {argument}");
            for value in *values {
                let has = |one: &Value| {
                    (one["enum"].as_array()).is_some_and(|all| all.iter().any(|one| one == value))
                };
                assert!(has(theirs) && !has(here), "{name} {argument} {value}");
            }
        }
    }

    /// Every other tool of the reference is here.
    #[test]
    fn what_is_left_out_has_nothing_to_work_on() {
        // No phone hub, no "Skip objects" window; of pin 4609f57f92 a
        // pointer's drag, groups that fold, Apply Inset and the numbers of
        // one layer's shape.
        let left = [
            "widget_drag",
            "get_layer_shape",
            "apply_inset",
            "settings_groups",
            "settings_group_fold",
            "skip_objects_sample",
            "private_hub_state",
            "private_hub_printers",
            "private_hub_request",
        ];
        assert_eq!(Catalogue::new(super::super::tools::ALL).later(), left);
    }
}
