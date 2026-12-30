//! Painting by a rule (PaintTools.cpp).

use std::sync::Arc;

use serde_json::{Map, Value, json};

use super::{Stand, index, label, list};
use crate::mcp::{
    Fail, Mcp, Reply,
    catalogue::{Entry, Guard},
    jobs::Job,
};

pub const TOOLS: &[Entry] = &[
    Entry {
        name: "paint_facets",
        guard: Guard::Change,
        run: paint_facets,
        here: "",
    },
    Entry {
        name: "clear_painting",
        guard: Guard::Change,
        run: clear_painting,
        here: "",
    },
    Entry {
        name: "get_painting",
        guard: Guard::Look,
        run: get_painting,
        here: "",
    },
];

/// The kinds, by the reference's names and this app's.
const KINDS: [(&str, &str); 4] = [
    ("supports", "supports"),
    ("seam", "seam"),
    ("multi_material", "color"),
    ("fuzzy_skin", "fuzzy_skin"),
];

/// A state's name.
fn named(kind: &str, state: u64) -> String {
    match (kind, state) {
        (_, 0) => "none".into(),
        ("multi_material", slot) => format!("extruder {slot}"),
        ("fuzzy_skin", 1) => "fuzzy_skin".into(),
        (_, 1) => "enforcer".into(),
        (_, 2) => "blocker".into(),
        (_, other) => other.to_string(),
    }
}

/// A state asked for by name.
fn state(mcp: &Mcp, kind: &str, args: &Value, of: [&str; 2]) -> Result<u64, Fail> {
    let refuse = |text: String| Err(Fail::new("invalid_argument", text));
    match (args[of[0]].as_str(), kind) {
        (None, _) => refuse(format!("{} is needed", of[0])),
        (Some("none"), _) => Ok(0),
        (Some("enforcer"), "supports" | "seam") | (Some("fuzzy_skin"), "fuzzy_skin") => Ok(1),
        (Some("blocker"), "supports" | "seam") => Ok(2),
        (Some("extruder"), "multi_material") => {
            let count = super::presets::filament_count(mcp);
            match index(args, of[1]) {
                Some(slot) if (1..=count).contains(&slot) => Ok(slot as u64),
                _ => refuse(format!("{} must be a filament slot, 1 to {count}", of[1])),
            }
        }
        (Some(state), kind) => refuse(format!("{kind} has no state {state}")),
    }
}

/// How an object stands in the calls: one copy of it, and its matrix.
fn copy(stand: &Stand, args: &Value) -> Result<(usize, Value), Fail> {
    let at = index(args, "object").unwrap_or(0);
    stand.object(at)?;
    let copies = stand.copies(at);
    let instance = index(args, "instance").unwrap_or(0);
    let copy = copies.get(instance).ok_or_else(|| {
        let text = format!(
            "Object {at} has no instance {instance}: it has {}",
            copies.len()
        );
        Fail::new("no_such_instance", text)
    })?;
    Ok((at, json!({ "copy": copy["id"], "matrix": copy["matrix"] })))
}

/// Which painting an object has, by kind; for object_list.
pub(super) fn kinds(mcp: &Mcp, copy: &Value) -> Result<Value, Fail> {
    let mut there = serde_json::Map::new();
    for (name, own) in KINDS {
        let asked = json!({ "copy": copy["id"], "matrix": copy["matrix"], "kind": own });
        let parts = mcp
            .session
            .paint_states(&asked)
            .map_err(|why| Fail::new("unreadable", why))?;
        let painted = |part: &Value| list(part, "states").iter().any(|one| one["state"] != 0);
        there.insert(name.to_string(), json!(parts.iter().any(painted)));
    }
    Ok(Value::Object(there))
}

/// The parts painted, as the answers list them: the index of each in its
/// object, and what is on it.
fn parts(
    mcp: &Mcp,
    object: &Value,
    copy: &Value,
    kind: (&str, &str),
    only: Option<usize>,
) -> Result<Vec<Value>, Fail> {
    let mut asked = copy.clone();
    asked["kind"] = json!(kind.1);
    let told = mcp
        .session
        .paint_states(&asked)
        .map_err(|why| Fail::new("unreadable", why))?;
    Ok((told.iter())
        .filter_map(|part| {
            let at = list(object, "part_list")
                .iter()
                .position(|one| one["id"] == part["part"])?;
            let states: Vec<Value> = (list(part, "states").iter())
                .map(|one| {
                    let mut one = one.clone();
                    one["state"] = json!(named(kind.0, one["state"].as_u64().unwrap_or(0)));
                    one
                })
                .collect();
            (only.is_none_or(|only| only == at)).then(
                || json!({ "part": at, "facet_count": part["facet_count"], "states": states }),
            )
        })
        .collect())
}

fn check_part(object: &Value, at: usize, part: Option<usize>) -> Result<Option<Value>, Fail> {
    let Some(part) = part else { return Ok(None) };
    match list(object, "part_list").get(part) {
        Some(one) if one["kind"] == "part" => Ok(Some(one["id"].clone())),
        Some(_) => Err(Fail::new(
            "wrong_type",
            format!("Part {part} of object {at} is not printed: it takes no paint"),
        )),
        None => Err(Fail::new(
            "no_such_part",
            format!("Object {at} has no part {part}"),
        )),
    }
}

/// Paints, or clears, and says what was there and what is.
fn paint(mcp: &Mcp, args: &Value, mut rule: Value, step: &str) -> Result<Reply, Fail> {
    mcp.no_viewer()?;
    let stand = Stand::of(mcp)?;
    if stand.project["slicing"] == true {
        return Err(Fail::new("slicing", "A slice is running"));
    }
    let (at, copy) = copy(&stand, args)?;
    let object = stand.object(at)?;
    let kind = *(KINDS.iter().find(|(name, _)| args["kind"] == *name))
        .ok_or_else(|| Fail::new("invalid_argument", "kind is needed"))?;
    let only = index(args, "part");
    if let Some(id) = check_part(object, at, only)? {
        rule["part"] = id;
    }
    rule["copy"] = copy["copy"].clone();
    rule["matrix"] = copy["matrix"].clone();
    rule["kind"] = json!(kind.1);
    rule["name"] = json!(step);
    let before = parts(mcp, object, &copy, kind, only)?;
    let changed = mcp.session.paint_by_rule(&rule).map_err(|why| {
        match why.strip_prefix("too_many_facets: ") {
            Some(why) => Fail::new("too_many_facets", why),
            None => Fail::new("invalid_argument", why),
        }
    })?;
    if changed {
        mcp.shown(Some("prepare"))?;
    }
    let volumes: Vec<Value> = (parts(mcp, object, &copy, kind, only)?.into_iter())
        .zip(before)
        .map(|(mut now, was)| {
            now["changed"] = json!(now["states"] != was["states"]);
            now
        })
        .collect();
    let undo = if changed {
        label(&json!({ "project": mcp.ask("project", json!({}))? }))
    } else {
        Value::Null
    };
    Ok(json!({ "object": at, "kind": kind.0, "changed": changed, "undo_label": undo, "volumes": volumes }).into())
}

fn paint_facets(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    let kind = args["kind"].as_str().unwrap_or_default();
    let mut rule = json!({ "select": args["select"], "state": state(mcp, kind, args, ["state", "extruder"])? });
    match args["select"].as_str().unwrap_or_default() {
        "height_band" => {
            for key in ["z_min", "z_max"] {
                if !args[key].is_null() {
                    rule[key] = args[key].clone();
                }
            }
            if let (Some(low), Some(high)) = (args["z_min"].as_f64(), args["z_max"].as_f64())
                && high <= low
            {
                return Err(Fail::new("invalid_argument", "z_max must be above z_min"));
            }
            rule["split"] = json!(args["split_facets"] != false);
        }
        "normal_direction" => {
            rule["direction"] = if args["direction"].is_null() {
                json!([0, 0, -1])
            } else {
                args["direction"].clone()
            };
            if !args["max_angle"].is_null() {
                rule["max_angle"] = args["max_angle"].clone();
            }
        }
        "painted_with" => {
            rule["from"] = json!(state(
                mcp,
                kind,
                args,
                ["painted_state", "painted_extruder"]
            )?)
        }
        _ => {}
    }
    // Colour that goes only so deep is painted by hand (`paint_depth`).
    if kind == "multi_material" {
        let settings = mcp.session.agent_settings(&json!({})).unwrap_or_default();
        let depth = settings
            .get("paint_depth_mode")
            .and_then(Value::as_str)
            .unwrap_or("full");
        if !["full", "unlimited", "off", ""].contains(&depth) {
            let text = format!(
                "paint_depth_mode is {depth}: paint through facets is refused; clear_painting still works"
            );
            return Err(Fail::new("paint_depth", text).with(json!({ "paint_depth_mode": depth })));
        }
    }
    paint(mcp, args, rule, "MCP paint facets")
}

fn clear_painting(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    paint(
        mcp,
        args,
        json!({ "select": "all", "state": 0 }),
        "MCP clear painting",
    )
}

fn get_painting(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    let stand = Stand::of(mcp)?;
    let (at, copy) = copy(&stand, args)?;
    let object = stand.object(at)?;
    let only = index(args, "part");
    check_part(object, at, only)?;
    let mut volumes: Vec<(Value, Value, Map<String, Value>)> = Vec::new();
    for kind in KINDS {
        for (row, part) in parts(mcp, object, &copy, kind, only)?
            .into_iter()
            .enumerate()
        {
            if volumes.len() <= row {
                volumes.push((
                    part["part"].clone(),
                    part["facet_count"].clone(),
                    Map::new(),
                ));
            }
            if list(&part, "states")
                .iter()
                .any(|one| one["state"] != "none")
            {
                volumes[row].2.insert(kind.0.into(), part["states"].clone());
            }
        }
    }
    let volumes: Vec<Value> = (volumes.into_iter())
        .map(|(part, count, painting)| json!({ "part": part, "facet_count": count, "painting": painting }))
        .collect();
    Ok(json!({ "object": at, "volumes": volumes }).into())
}
