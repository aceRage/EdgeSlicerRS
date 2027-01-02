//! Settings: of the presets chosen, of an object, a part or a height
//! range, and the project's own (PresetTools.cpp, ReachTools.cpp).

use std::{collections::BTreeSet, sync::Arc};

use serde_json::{Map, Value, json};

use super::{Stand, heights, index, label, list};
use crate::{
    api::Session,
    mcp::{
        Fail, Mcp, Reply,
        catalogue::{Entry, Guard},
        jobs::Job,
    },
};

pub const TOOLS: &[Entry] = &[
    Entry {
        name: "settings_get",
        guard: Guard::Look,
        run: settings_get,
        here: "",
    },
    Entry {
        name: "settings_set",
        guard: Guard::Change,
        run: settings_set,
        here: "Different here: a setting that brings others with it asks first, as its field does; a value out of range \
               is refused and what was set before it is put back.",
    },
    Entry {
        name: "project_get_settings",
        guard: Guard::Look,
        run: project_get,
        here: "Different here: no filament maps (the slice works them out), no filament_colour, and `bed_type` has the project's and the \
               plate's own choice.",
    },
    Entry {
        name: "project_set_settings",
        guard: Guard::Change,
        run: project_set,
        here: "Different here: filament maps and filament_colour are not set; the towers, the flushing and the bed type are each a step of \
               their own.",
    },
];

/// What a command never sets, by class (McpSettingRules.cpp
/// `refused_write_class`), and why.
pub(super) fn refused_write(key: &str) -> Option<(&'static str, &'static str)> {
    const CONNECTION: [&str; 6] = [
        "host_type",
        "print_host",
        "print_host_webui",
        "bbl_use_printhost",
        "flashforge_serial_number",
        "hub_token",
    ];
    if CONNECTION.contains(&key) || key.starts_with("printhost_") || key.starts_with("print_host_")
    {
        let why = "it says where the app reaches a printer; a test copy gets its printer from a preset, not from a command";
        return Some(("connection", why));
    }
    if key.starts_with("post_process") || key.contains("plugin") {
        return Some(("program", "it names a program or plugin to run"));
    }
    if ["bed_custom_model", "bed_custom_texture"].contains(&key) {
        return Some(("file", "it names a file the app would open by itself"));
    }
    None
}

/// What is not told (`refused_read`, `refused_read_value`).
fn refused_read(key: &str, value: &str) -> bool {
    const SECRET: [&str; 6] = [
        "printhost_apikey",
        "printhost_user",
        "printhost_password",
        "hub_token",
        "printhost_cafile",
        "flashforge_serial_number",
    ];
    SECRET.contains(&key)
        || (["print_host", "print_host_webui"].contains(&key) && value.contains('@'))
}

fn text_of(key: &str, value: &Value) -> Result<String, Fail> {
    let bad = |text: &str| {
        Fail::new("invalid_value", format!("{key}: {text}")).with(json!({ "key": key }))
    };
    Ok(match value {
        Value::String(text) => text.clone(),
        Value::Bool(on) => if *on { "1" } else { "0" }.into(),
        Value::Number(number) => number.to_string(),
        Value::Array(all) => {
            let texts = (all.iter())
                .map(|one| match one {
                    Value::Array(_) | Value::Object(_) | Value::Null => {
                        Err(bad("a list holds texts, numbers or booleans"))
                    }
                    one => text_of(key, one),
                })
                .collect::<Result<Vec<_>, _>>()?;
            texts.join(",")
        }
        _ => {
            return Err(bad(
                "give the value as text, a number, a boolean or a list of those",
            ));
        }
    })
}

/// What an object, a part of it or a height range is asked for by.
struct Item {
    object: usize,
    held: Value,
    part: Option<usize>,
    range: Option<usize>,
}

impl Item {
    /// The one `target` names; none for the presets.
    fn of(stand: &Stand, args: &Value) -> Result<Option<Self>, Fail> {
        let target = args["target"].as_str().unwrap_or("global");
        if target == "global" {
            return Ok(None);
        }
        let object = match index(args, "object") {
            Some(object) => object,
            None if stand.objects().len() == 1 => 0,
            None => {
                return Err(Fail::new(
                    "invalid_argument",
                    "Give object: which one is meant",
                ));
            }
        };
        let held = stand.object(object)?.clone();
        let mut item = Self {
            object,
            held,
            part: None,
            range: None,
        };
        match target {
            "part" => {
                let part = index(args, "part")
                    .ok_or_else(|| Fail::new("invalid_argument", "target part needs part"))?;
                if part >= list(&item.held, "part_list").len() {
                    return Err(Fail::new(
                        "no_such_part",
                        format!("Object {object} has no part {part}"),
                    ));
                }
                item.part = Some(part);
            }
            "height_range" => {
                let (Some(min), Some(max)) = (args["min_z"].as_f64(), args["max_z"].as_f64())
                else {
                    return Err(Fail::new(
                        "invalid_argument",
                        "target height_range needs min_z and max_z",
                    ));
                };
                item.range = Some(heights::found(&item.held, object, min, max)?);
            }
            _ => {}
        }
        Ok(Some(item))
    }

    /// How the session names it.
    fn named(&self) -> Value {
        let mut named = json!({ "object": self.held["id"] });
        if let Some(part) = self.part {
            named["part"] = self.held["part_list"][part]["id"].clone();
        }
        if let Some(range) = self.range {
            named["range"] = json!(range);
        }
        named
    }

    fn target(&self) -> &'static str {
        match (self.part, self.range) {
            (Some(_), _) => "part",
            (_, Some(_)) => "height_range",
            _ => "object",
        }
    }
}

fn with(mut one: Value, more: Value) -> Value {
    if let (Some(one), Value::Object(more)) = (one.as_object_mut(), more) {
        one.extend(more);
    }
    one
}

/// The names of the settings an item has set.
fn own_keys(mcp: &Mcp, named: Value) -> Result<Vec<String>, Fail> {
    let held = mcp.ask("item_settings", named)?;
    Ok(held["set"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(key, _)| key.clone())
        .collect())
}

fn item_facts(mcp: &Mcp, item: &Item, keys: Option<Vec<&str>>) -> Result<Value, Fail> {
    let held = mcp.ask("item_settings", item.named())?;
    let own = held["set"].as_object().cloned().unwrap_or_default();
    let mut told = json!({
        "target": item.target(),
        "object": item.object,
        "name": item.held["name"],
        "overrides": own.keys().collect::<Vec<_>>(),
    });
    let mut unknown = Vec::new();
    let keys = keys.unwrap_or_else(|| own.keys().map(String::as_str).collect());
    let (mut values, mut effective) = (Map::new(), Map::new());
    for key in keys {
        let over = &held["values"][key];
        if over.is_null() && !own.contains_key(key) {
            unknown.push(key);
            continue;
        }
        let own = own.get(key).cloned();
        effective.insert(key.into(), own.clone().unwrap_or_else(|| over.clone()));
        values.insert(key.into(), own.unwrap_or(Value::Null));
    }
    told["values"] = Value::Object(values);
    told["effective"] = Value::Object(effective);
    if !unknown.is_empty() {
        told["unknown"] = json!(unknown);
    }
    if let Some(part) = item.part {
        told["part"] = json!(part);
        told["part_name"] = item.held["part_list"][part]["name"].clone();
    } else if let Some(range) = item.range {
        told["min_z"] = item.held["ranges"][range]["min_z"].clone();
        told["max_z"] = item.held["ranges"][range]["max_z"].clone();
    } else {
        let parts = list(&item.held, "part_list").iter().enumerate();
        told["parts"] = parts
            .map(|(at, part)| {
                let named = json!({ "object": item.held["id"], "part": part["id"] });
                Ok(json!({
                    "part": at, "name": part["name"], "kind": part["kind"], "overrides": own_keys(mcp, named)?,
                }))
            })
            .collect::<Result<Vec<_>, Fail>>()?
            .into();
        told["height_ranges"] = json!(heights::ranges(mcp, &item.held)?);
    }
    Ok(told)
}

fn scope(args: &Value) -> (&str, Value) {
    let scope = args["scope"].as_str().unwrap_or("process");
    let mut asked = json!({ "kind": scope });
    if scope == "filament" {
        asked["filament"] = json!(1);
    }
    (scope, asked)
}

fn settings_get(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    let keys: Option<Vec<&str>> =
        (args["keys"].as_array()).map(|keys| keys.iter().filter_map(Value::as_str).collect());
    if let Some(item) = Item::of(&Stand::of(mcp)?, args)? {
        return Ok(item_facts(mcp, &item, keys)?.into());
    }
    let (scope, asked) = scope(args);
    Ok(preset_facts(mcp, scope, &asked, keys)?.into())
}

fn preset_facts(
    mcp: &Mcp,
    scope: &str,
    asked: &Value,
    keys: Option<Vec<&str>>,
) -> Result<Value, Fail> {
    let held = mcp.ask("settings", asked.clone())?;
    let set = held["set"].as_object().cloned().unwrap_or_default();
    // An extruder's own is told under the setting's name.
    let modified: BTreeSet<&str> = set
        .keys()
        .map(|key| key.split('#').next().unwrap_or_default())
        .collect();
    let whole = match scope {
        "filament" => Map::new(),
        _ => {
            (mcp.session.agent_settings(&json!({}))).map_err(|why| Fail::new("no_settings", why))?
        }
    };
    let (mut values, mut unknown, mut refused) = (Map::new(), Vec::new(), Vec::new());
    for key in keys.unwrap_or_else(|| modified.iter().copied().collect()) {
        let value = (Session::agent_setting(scope, key))
            .and_then(|_| whole.get(key).or(set.get(key)).or(held["values"].get(key)));
        match value {
            None | Some(Value::Null) => unknown.push(key),
            Some(value) if refused_read(key, value.as_str().unwrap_or_default()) => {
                refused.push(key)
            }
            Some(value) => _ = values.insert(key.into(), value.clone()),
        }
    }
    let mut told =
        json!({ "scope": scope, "preset": held["name"], "values": values, "modified": modified });
    if !unknown.is_empty() {
        told["unknown"] = json!(unknown);
    }
    if !refused.is_empty() {
        told["refused"] = json!(refused);
    }
    Ok(told)
}

fn invalid(key: &str, fail: Fail) -> Fail {
    if fail.data["code"] == "asks" {
        return fail;
    }
    Fail::new(
        "invalid_value",
        format!("Bad value for {key}: {}", fail.message),
    )
    .with(json!({ "key": key }))
}

fn settings_set(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    mcp.no_viewer()?;
    let stand = Stand::of(mcp)?;
    if stand.project["slicing"] == true {
        return Err(Fail::new("slicing", "A slice is running"));
    }
    let values = args["values"]
        .as_object()
        .filter(|values| !values.is_empty());
    let values = values.ok_or_else(|| Fail::new("invalid_argument", "values names no setting"))?;
    for key in values.keys() {
        if let Some((class, why)) = refused_write(key) {
            let text = format!("settings_set does not change {key}: {why}");
            return Err(Fail::new("refused_key", text).with(json!({ "key": key, "class": class })));
        }
    }
    let keys = || values.keys().map(String::as_str).collect();
    if let Some(item) = Item::of(&stand, args)? {
        set_on_item(mcp, &item, values)?;
        // Its places are as they were; what it holds is new.
        let stand = Stand::of(mcp)?;
        let item = Item {
            held: stand.object(item.object)?.clone(),
            ..item
        };
        return Ok(item_facts(mcp, &item, Some(keys()))?.into());
    }
    let (scope, asked) = scope(args);
    let mut steps = Vec::new();
    for (key, value) in values {
        if PROJECT.contains(&key.as_str()) {
            let text =
                format!("{key} is a setting of the project: project_set_settings changes it");
            return Err(Fail::new("project_key", text).with(json!({ "key": key })));
        }
        let each = Session::agent_setting(scope, key).ok_or_else(|| {
            let text = format!("{key} is not a setting of the {scope} preset");
            Fail::new("unknown_key", text).with(json!({ "key": key }))
        })?;
        if value.is_null() {
            return Err(invalid(
                key,
                Fail::new("", "null is for an object's settings only"),
            ));
        }
        let text = text_of(key, value)?;
        if each {
            for (at, one) in text.split(',').enumerate() {
                steps.push((format!("{key}#{at}"), one.trim().to_owned()));
            }
        } else {
            steps.push((key.clone(), text));
        }
    }
    // All or nothing: what is set before one that is refused goes back.
    let before = mcp.ask("settings", asked.clone())?["set"].clone();
    for (at, (key, value)) in steps.iter().enumerate() {
        let one = with(asked.clone(), json!({ "key": key, "value": value }));
        if let Err(fail) = mcp.answered("settings_set", &one) {
            for (key, _) in &steps[..at] {
                let old = with(
                    asked.clone(),
                    json!({ "key": key, "value": before[key], "answers": [] }),
                );
                let _ = mcp.ask("settings_set", old);
            }
            mcp.shown(None)?;
            return Err(invalid(key.split('#').next().unwrap_or(key), fail));
        }
    }
    mcp.shown(None)?;
    Ok(preset_facts(mcp, scope, &asked, Some(keys()))?.into())
}

fn set_on_item(mcp: &Mcp, item: &Item, values: &Map<String, Value>) -> Result<(), Fail> {
    let named = item.named();
    let held = mcp.ask("item_settings", named.clone())?;
    let mut steps = Vec::new();
    for (key, value) in values {
        if held["values"][key].is_null() && held["set"][key].is_null() {
            let text = format!("{key} is not a setting of {}", item.target());
            return Err(Fail::new("unknown_key", text).with(json!({ "key": key })));
        }
        let text = match value {
            Value::Null => Value::Null,
            value => json!(text_of(key, value)?),
        };
        steps.push((key, text));
    }
    // A value that was there already makes no step: only those made are
    // taken back when a later one is refused.
    let revision = || -> Result<Value, Fail> {
        Ok(mcp.ask("project", json!({}))?["edit"]["revision"].clone())
    };
    let mut made = 0;
    for (key, value) in steps {
        let before = revision()?;
        let one = with(named.clone(), json!({ "key": key, "value": value }));
        let set = mcp.answered("item_needs", &one).and_then(|needs| {
            let mut edit = with(json!({ "op": "item_set", "with": needs["with"] }), one);
            if edit["with"].is_null()
                && let Some(edit) = edit.as_object_mut()
            {
                edit.remove("with");
            }
            mcp.ask("scene_edit", edit)
        });
        if let Err(fail) = set {
            for _ in 0..made {
                mcp.ask("undo", json!({}))?;
            }
            mcp.shown(None)?;
            return Err(invalid(key, fail));
        }
        if revision()? != before {
            made += 1;
        }
    }
    mcp.shown(None)
}

// ---- the project's own ----

const PROJECT: [&str; 10] = [
    "wipe_tower_x",
    "wipe_tower_y",
    "flush_volumes_matrix",
    "flush_multiplier",
    "filament_map",
    "filament_map_2",
    "filament_volume_map",
    "filament_nozzle_map",
    "filament_map_mode",
    "curr_bed_type",
];

/// Where a plate's front left corner is in the scene.
fn origin(stand: &Stand, id: &Value) -> [f64; 2] {
    let plate = list(&stand.scene, "plates")
        .iter()
        .find(|plate| plate["id"] == *id);
    [0, 1].map(|axis| {
        plate
            .and_then(|plate| plate["origin"][axis].as_f64())
            .unwrap_or(0.0)
    })
}

/// The prime tower's corner on each plate, from the plate's own; null for
/// a plate without one.
fn towers(mcp: &Mcp, stand: &Stand) -> Result<Vec<[Value; 2]>, Fail> {
    let told = mcp.ask("plate_towers", json!({}))?;
    Ok((stand.plates().iter())
        .map(|plate| {
            let own = list(&told, "towers")
                .iter()
                .find(|tower| tower["plate"] == plate["id"]);
            let from = origin(stand, &plate["id"]);
            [0, 1].map(|axis| {
                let at = own.and_then(|tower| tower["corner"][axis].as_f64());
                at.map_or(Value::Null, |at| {
                    json!(((at - from[axis]) * 1e4).round() / 1e4)
                })
            })
        })
        .collect())
}

fn numbers(all: &Value) -> String {
    let all = all.as_array().into_iter().flatten();
    all.map(Value::to_string).collect::<Vec<_>>().join(",")
}

fn project_facts(mcp: &Mcp, args: &Value) -> Result<Value, Fail> {
    let stand = Stand::of(mcp)?;
    let (at, id) = stand.plate(index(args, "plate"))?;
    let towers = towers(mcp, &stand)?;
    let flush = mcp.ask("flush_volumes", json!({}))?;
    let detail = mcp.ask("project", json!({ "detail": true }))?;
    let types = &detail["printer"]["bed_types"];
    let bed = &stand.project["choices"]["bed_type"];
    let scene_plate = list(&stand.scene, "plates")
        .iter()
        .find(|plate| plate["id"] == id);
    let own = scene_plate.map_or(Value::Null, |plate| plate["settings"]["bed_type"].clone());
    let shown_type = if bed.is_null() { &types["value"] } else { bed };
    let tower = |axis: usize| {
        towers
            .get(at)
            .map_or(Value::Null, |tower| tower[axis].clone())
    };
    let values = json!({
        "wipe_tower_x": tower(0),
        "wipe_tower_y": tower(1),
        "flush_volumes_matrix": numbers(&flush["matrix"]),
        "flush_multiplier": flush["multiplier"].to_string(),
        "curr_bed_type": shown_type,
    });
    let mut told = json!({
        "plate": at,
        "per_plate": {
            "wipe_tower_x": towers.iter().map(|tower| &tower[0]).collect::<Vec<_>>(),
            "wipe_tower_y": towers.iter().map(|tower| &tower[1]).collect::<Vec<_>>(),
        },
        "bed_type": {
            "project": shown_type,
            "plate_own": own,
            "plate_uses": if own.is_null() { shown_type } else { &own },
            "project_choices": types["types"],
        },
    });
    if let Some(keys) = args["keys"].as_array() {
        let mut chosen = Map::new();
        let mut unknown = Vec::new();
        for key in keys.iter().filter_map(Value::as_str) {
            match values.get(key) {
                Some(value) => _ = chosen.insert(key.into(), value.clone()),
                None => unknown.push(key),
            }
        }
        told["values"] = Value::Object(chosen);
        if !unknown.is_empty() {
            told["unknown"] = json!(unknown);
        }
    } else {
        told["values"] = values;
    }
    Ok(told)
}

fn project_get(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    Ok(project_facts(mcp, args)?.into())
}

fn project_set(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    mcp.no_viewer()?;
    let stand = Stand::of(mcp)?;
    let (at, _) = stand.plate(index(args, "plate"))?;
    let values = args["values"]
        .as_object()
        .filter(|values| !values.is_empty());
    let values = values.ok_or_else(|| Fail::new("invalid_argument", "values names no setting"))?;
    let bad = |key: &str, text: String| {
        Fail::new("invalid_value", format!("{key}: {text}")).with(json!({ "key": key }))
    };
    for key in values.keys() {
        if key.starts_with("filament_") && PROJECT.contains(&key.as_str()) {
            let text = format!("{key} is not set here: the slice works the filament maps out");
            return Err(Fail::new("unsupported", text).with(json!({ "key": key })));
        }
        if !PROJECT.contains(&key.as_str()) {
            let text = format!("{key} is not a setting of the project");
            return Err(Fail::new("unknown_key", text).with(json!({ "key": key })));
        }
    }
    if values.contains_key("curr_bed_type") && values.len() > 1 {
        return Err(Fail::new("invalid_argument", "curr_bed_type is set alone"));
    }
    let before = towers(mcp, &stand)?;
    // The corner each plate's tower is to go to.
    let mut corners: std::collections::BTreeMap<usize, [Option<f64>; 2]> = Default::default();
    for (axis, key) in ["wipe_tower_x", "wipe_tower_y"].into_iter().enumerate() {
        let Some(value) = values.get(key) else {
            continue;
        };
        let (plate, to) = match value {
            Value::Object(one) => (
                one.get("index")
                    .and_then(Value::as_u64)
                    .map(|at| at as usize),
                &value["value"],
            ),
            value => (Some(at), value),
        };
        let to =
            (to.as_f64().or_else(|| to.as_str()?.trim().parse().ok())).filter(|to| to.is_finite());
        let (Some(plate), Some(to)) = (plate, to) else {
            return Err(bad(key, "a number, or {index, value}, is needed".into()));
        };
        stand.plate(Some(plate))?;
        corners.entry(plate).or_default()[axis] = Some(to);
    }
    let mut flush = None;
    if values.contains_key("flush_volumes_matrix") || values.contains_key("flush_multiplier") {
        let held = mcp.ask("flush_volumes", json!({}))?;
        let mut matrix = held["matrix"].clone();
        let mut multiplier = held["multiplier"].clone();
        if let Some(value) = values.get("flush_volumes_matrix") {
            let key = "flush_volumes_matrix";
            let read: Option<Vec<f64>> = text_of(key, value)?
                .split(',')
                .map(|one| one.trim().parse().ok())
                .collect();
            let wanted = list(&held, "matrix").len();
            let read = read
                .filter(|all| {
                    all.len() == wanted && all.iter().all(|one| (0.0..=20_000.0).contains(one))
                })
                .ok_or_else(|| {
                    bad(
                        key,
                        format!("{wanted} volumes of 0 to 20000 mm3 are needed"),
                    )
                })?;
            matrix = json!(read);
        }
        if let Some(value) = values.get("flush_multiplier") {
            let key = "flush_multiplier";
            let read = (text_of(key, value)?.trim().parse::<f64>().ok())
                .filter(|one| (0.0..=3.0).contains(one));
            multiplier = json!(read.ok_or_else(|| bad(key, "0 to 3 is needed".into()))?);
        }
        flush = Some(json!({ "op": "flush", "matrix": matrix, "multiplier": multiplier }));
    }
    let revision = |project: &Value| project["edit"]["revision"].clone();
    let choices = |project: &Value| project["choices"].clone();
    let mut moved = Vec::new();
    for (plate, to) in &corners {
        let (_, id) = stand.plate(Some(*plate))?;
        let from = origin(&stand, &id);
        let corner: Option<Vec<f64>> = (0..2)
            .map(|axis| Some(to[axis].or(before[*plate][axis].as_f64())? + from[axis]))
            .collect();
        let corner = corner
            .filter(|_| !before[*plate][0].is_null())
            .ok_or_else(|| Fail::new("no_tower", format!("Plate {plate} has no prime tower")))?;
        mcp.edit(json!({ "op": "plate_tower_move", "plate": id, "corner": corner }))?;
        let now = towers(mcp, &Stand::of(mcp)?)?;
        let there = |axis: usize| match (to[axis], now[*plate][axis].as_f64()) {
            (Some(to), Some(now)) => (to - now).abs() < 0.01,
            _ => true,
        };
        if !there(0) || !there(1) {
            moved.push(*plate);
        }
    }
    if let Some(flush) = flush {
        mcp.ask("filament_edit", flush)?;
    }
    if let Some(bed) = values.get("curr_bed_type") {
        let detail = mcp.ask("project", json!({ "detail": true }))?;
        let types = list(&detail["printer"]["bed_types"], "types");
        let known = types
            .iter()
            .any(|one| one == bed || one["value"] == *bed || one["name"] == *bed);
        if !types.is_empty() && !known {
            return Err(
                bad("curr_bed_type", "the printer has no such plate type".into())
                    .with(json!({ "choices": types })),
            );
        }
        mcp.ask("project_set", json!({ "bed_type": bed }))?;
    }
    mcp.shown(None)?;
    let after = mcp.ask("project", json!({}))?;
    let changed =
        revision(&after) != revision(&stand.project) || choices(&after) != choices(&stand.project);
    let mut told = project_facts(
        mcp,
        &json!({ "plate": at, "keys": values.keys().collect::<Vec<_>>() }),
    )?;
    told["requested"] = json!(values);
    told["changed"] = json!(changed);
    told["undo_label"] = if changed {
        label(&json!({ "project": after }))
    } else {
        Value::Null
    };
    if !moved.is_empty() {
        told["moved"] = json!(moved);
    }
    Ok(told.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_sets_no_connection_program_or_file() {
        let class = |key: &str| refused_write(key).map(|(class, _)| class);
        for key in [
            "print_host",
            "printhost_apikey",
            "host_type",
            "print_host_webui",
        ] {
            assert_eq!(class(key), Some("connection"), "{key}");
        }
        for key in [
            "post_process",
            "post_process_at_export",
            "slicing_pipeline_plugin",
        ] {
            assert_eq!(class(key), Some("program"), "{key}");
        }
        assert_eq!(class("bed_custom_model"), Some("file"));
        assert_eq!(class("wall_loops"), None);
        assert!(refused_read("printhost_apikey", ""));
        assert!(
            refused_read("print_host", "me:secret@10.0.0.1")
                && !refused_read("print_host", "10.0.0.1")
        );
    }

    #[test]
    fn a_value_is_written_as_a_preset_has_it() {
        let text = |value: Value| text_of("k", &value).map_err(|fail| fail.data["code"].clone());
        assert_eq!(text(json!(true)).unwrap(), "1");
        assert_eq!(text(json!(0.2)).unwrap(), "0.2");
        assert_eq!(text(json!([1, "2", false])).unwrap(), "1,2,0");
        assert_eq!(text(json!({})).unwrap_err(), "invalid_value");
        assert_eq!(text(json!([[1]])).unwrap_err(), "invalid_value");
    }
}
