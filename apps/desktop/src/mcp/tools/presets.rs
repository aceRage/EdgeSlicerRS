//! The printers there are and the presets chosen (PresetTools.cpp).

use std::{collections::BTreeMap, sync::Arc};

use serde_json::{Value, json};

use super::{Stand, index, list};
use crate::mcp::{
    Fail, Mcp, Reply,
    catalogue::{Entry, Guard},
    jobs::Job,
};

pub const TOOLS: &[Entry] = &[
    Entry {
        name: "vendor_list",
        guard: Guard::Look,
        run: vendor_list,
        here: "",
    },
    Entry {
        name: "preset_add_system",
        guard: Guard::Change,
        run: preset_add_system,
        here: "Different here: a printer model is added with every nozzle it has, so `nozzle` is only checked; the \
               project shown goes to the first model newly added, as after \"Select/Remove printers\"; no preset edit is lost.",
    },
    Entry {
        name: "preset_list",
        guard: Guard::Look,
        run: preset_list,
        here: "",
    },
    Entry {
        name: "preset_select",
        guard: Guard::Change,
        run: preset_select,
        here: "Different here: what is set by hand belongs to the project, and `keep` carries it to the new preset by \
               the app's own rules.",
    },
];

/// How many filaments the project shown has.
pub(super) fn filament_count(mcp: &Mcp) -> usize {
    mcp.ask("flush_volumes", json!({}))
        .ok()
        .and_then(|flush| flush["count"].as_u64())
        .map_or(1, |count| count.max(1) as usize)
}

/// The presets chosen, and which of them have settings set by hand
/// (`selection_json`).
pub(super) fn selection(mcp: &Mcp) -> Result<Value, Fail> {
    let of = |args: Value| mcp.ask("settings", args);
    let dirty = |settings: &Value| settings["changed"].as_u64().unwrap_or(0) > 0;
    let printer = of(json!({ "kind": "printer" }))?;
    let process = of(json!({ "kind": "process" }))?;
    let filaments = (1..=filament_count(mcp))
        .map(|filament| of(json!({ "kind": "filament", "filament": filament })))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(json!({
        "printer": printer["name"],
        "process": process["name"],
        "filaments": filaments.iter().map(|one| &one["name"]).collect::<Vec<_>>(),
        "dirty": {
            "printer": dirty(&printer),
            "process": dirty(&process),
            "filament": filaments.iter().any(dirty),
        },
    }))
}

/// A vendor's models, as the catalogue lists them.
fn by_vendor(catalogue: &Value) -> BTreeMap<&str, Vec<&Value>> {
    let mut vendors: BTreeMap<&str, Vec<&Value>> = BTreeMap::new();
    for row in list(catalogue, "models") {
        vendors
            .entry(row["vendor"].as_str().unwrap_or_default())
            .or_default()
            .push(row);
    }
    vendors
}

fn nozzles(row: &Value) -> Vec<&str> {
    let all = row["nozzle_diameter"].as_str().unwrap_or_default();
    all.split(';').filter(|one| !one.is_empty()).collect()
}

fn vendor_list(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    let query = args["query"].as_str().unwrap_or_default().to_lowercase();
    let holds = |text: &Value| {
        text.as_str()
            .is_some_and(|text| text.to_lowercase().contains(&query))
    };
    let catalogue = mcp.ask("printer_catalogue", json!({}))?;
    let vendors: Vec<Value> = by_vendor(&catalogue)
        .into_iter()
        .filter_map(|(vendor, rows)| {
            let whole =
                holds(&json!(vendor)) || rows.first().is_some_and(|row| holds(&row["brand"]));
            let installed = rows.iter().any(|row| row["enabled"] == true);
            let rows: Vec<_> = rows
                .into_iter()
                .filter(|row| whole || holds(&row["model"]) || holds(&row["name"]))
                .collect();
            let models: Vec<Value> = (rows.iter())
                .map(|row| {
                    let on = row["enabled"] == true;
                    let variants: Vec<Value> = (nozzles(row).into_iter())
                        .map(|nozzle| json!({ "nozzle": nozzle, "enabled": on }))
                        .collect();
                    json!({
                        "id": row["model"],
                        "name": row["name"],
                        "enabled_count": if on { variants.len() } else { 0 },
                        "variants": variants,
                    })
                })
                .collect();
            let brand = rows.first()?["brand"].clone();
            Some(json!({ "id": vendor, "name": brand, "installed": installed, "models": models }))
        })
        .collect();
    Ok(json!({ "vendors": vendors }).into())
}

fn preset_add_system(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    if Stand::of(mcp)?.project["slicing"] == true {
        return Err(Fail::new("slicing", "A slice is running"));
    }
    let catalogue = mcp.ask("printer_catalogue", json!({}))?;
    let vendor = args["vendor"].as_str().unwrap_or_default();
    let vendors = by_vendor(&catalogue);
    let rows = (vendors.get(vendor)).ok_or_else(|| {
        let text = format!("There is no system vendor \"{vendor}\": see vendor_list");
        Fail::new("no_such_vendor", text)
    })?;
    let mut wanted = rows.clone();
    if let Some(model) = args["model"].as_str() {
        let lower = model.to_lowercase();
        let named = |text: &Value| {
            text.as_str()
                .is_some_and(|text| text.to_lowercase() == lower)
        };
        wanted.retain(|row| named(&row["model"]) || named(&row["name"]));
        if wanted.is_empty() {
            let text = format!("Vendor \"{vendor}\" has no model \"{model}\": see vendor_list");
            return Err(Fail::new("no_such_model", text));
        }
    }
    if let Some(nozzle) = args["nozzle"].as_str() {
        wanted.retain(|row| nozzles(row).contains(&nozzle));
        if wanted.is_empty() {
            let text = format!("None of these models has a {nozzle} nozzle");
            return Err(Fail::new("no_such_nozzle", text));
        }
    }
    let enabled: Vec<Value> = (wanted.iter())
        .map(|row| json!({ "model": row["model"], "nozzles": nozzles(row) }))
        .collect();
    let new = wanted.iter().any(|row| row["enabled"] != true);
    if new {
        let models: Vec<Value> = (list(&catalogue, "models").iter())
            .filter(|row| row["enabled"] == true)
            .chain(wanted.iter().copied().filter(|row| row["enabled"] != true))
            .map(|row| json!({ "vendor": row["vendor"], "model": row["model"] }))
            .collect();
        mcp.ask("printers_save", json!({ "models": models }))?;
        mcp.shown(None)?;
    }
    Ok(json!({ "vendor": vendor, "enabled": enabled, "changed": new, "selection": selection(mcp)? }).into())
}

/// The presets offered of a kind: each name, and whether it is the app's.
fn offered(mcp: &Mcp, kind: &str) -> Result<Vec<(String, bool)>, Fail> {
    let printers = mcp.ask("printers", json!({}))?;
    let mut names = Vec::new();
    if kind == "printer" {
        for model in list(&printers, "installed") {
            let variants = list(model, "variants").iter();
            names.extend(
                variants.filter_map(|one| Some((one["machine"].as_str()?.to_owned(), true))),
            );
        }
        for own in ["user", "inside"] {
            let own = list(&printers, own).iter();
            names.extend(own.filter_map(|one| Some((one["name"].as_str()?.to_owned(), false))));
        }
        return Ok(names);
    }
    let selected = &printers["selected"];
    if selected["vendor"].is_null() || selected["machine"].is_null() {
        return Ok(names);
    }
    let presets = mcp.ask(
        "presets",
        json!({ "vendor": selected["vendor"], "machine": selected["machine"] }),
    )?;
    let plural = if kind == "process" {
        "processes"
    } else {
        "filaments"
    };
    for (from, system) in [("inside_", false), ("user_", false), ("", true)] {
        let those = list(&presets, &format!("{from}{plural}")).iter();
        names.extend(those.filter_map(|name| Some((name.as_str()?.to_owned(), system))));
    }
    Ok(names)
}

fn preset_list(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    let kind = args["type"].as_str().unwrap_or_default();
    let query = args["query"].as_str().unwrap_or_default().to_lowercase();
    let limit = index(args, "limit").unwrap_or(200);
    let selection = selection(mcp)?;
    let selected = |name: &str| match kind {
        "filament" => list(&selection, "filaments").iter().any(|one| one == name),
        kind => selection[kind] == name,
    };
    let names = offered(mcp, kind)?;
    let found: Vec<Value> = (names.iter())
        .filter(|(name, _)| name.to_lowercase().contains(&query))
        .map(|(name, system)| json!({ "name": name, "system": system, "selected": selected(name) }))
        .collect();
    let given = &found[..found.len().min(limit)];
    let mut reply = json!({ "type": kind, "presets": given, "selection": selection });
    if given.len() < found.len() {
        reply["omitted"] = json!(found.len() - given.len());
    }
    Ok(reply.into())
}

fn preset_select(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    if Stand::of(mcp)?.project["slicing"] == true {
        return Err(Fail::new("slicing", "A slice is running"));
    }
    let kind = args["type"].as_str().unwrap_or_default();
    let name = args["name"].as_str().unwrap_or_default();
    let slot = index(args, "slot").unwrap_or(0);
    let before = selection(mcp)?;
    let filaments = list(&before, "filaments");
    if kind == "filament" && slot >= filaments.len() {
        let text = format!(
            "There is no filament slot {slot}: the project has {}",
            filaments.len()
        );
        return Err(Fail::new("no_such_slot", text));
    }
    if !offered(mcp, kind)?.iter().any(|(one, _)| one == name) {
        let text =
            format!("The selector does not offer the {kind} preset \"{name}\": see preset_list");
        return Err(Fail::new("incompatible", text));
    }
    let now = if kind == "filament" {
        &filaments[slot]
    } else {
        &before[kind]
    };
    if now == name {
        return Ok(json!({ "changed": false, "selection": before }).into());
    }
    // What is set by hand over the presets that give way.
    let mut leaving = vec![match kind {
        "filament" => json!({ "kind": kind, "filament": slot + 1 }),
        kind => json!({ "kind": kind }),
    }];
    if kind == "printer" {
        leaving.push(json!({ "kind": "process" }));
    }
    let mut edited = Vec::new();
    for one in leaving {
        if mcp.ask("settings", one.clone())?["changed"]
            .as_u64()
            .unwrap_or(0)
            > 0
        {
            edited.push(one);
        }
    }
    let unsaved = args["unsaved"].as_str().unwrap_or("refuse");
    if !edited.is_empty() && unsaved == "refuse" {
        let text =
            format!("The {kind} preset has unsaved edits: pass unsaved: \"discard\" or \"keep\"");
        return Err(Fail::new("unsaved_changes", text).with(json!({ "dirty": before["dirty"] })));
    }
    if unsaved == "discard" {
        for mut one in edited {
            one["reset"] = json!(true);
            mcp.ask("settings_set", one)?;
        }
    }
    let printers = mcp.ask("printers", json!({}))?;
    match kind {
        "printer" => {
            let system = list(&printers, "installed").iter().find_map(|model| {
                let one = list(model, "variants").iter().find(|one| one["machine"] == name)?;
                Some(json!({ "vendor": model["vendor"], "model": model["model"], "variant": one["variant"] }))
            });
            let own = || {
                let mut all = ["user", "inside"]
                    .into_iter()
                    .flat_map(|own| list(&printers, own));
                let one = all.find(|one| one["name"] == name)?;
                Some(json!({ "vendor": one["vendor"], "machine": name }))
            };
            let wanted = system
                .or_else(own)
                .ok_or_else(|| Fail::new("incompatible", "The printer is gone"))?;
            mcp.ask("printer_select", wanted)?;
        }
        kind => {
            let selected = &printers["selected"];
            // From a file's own settings on to presets, as a pick does.
            let mut set = json!({ "source": "presets", "vendor": selected["vendor"], "machine": selected["machine"] });
            let mut names = filaments.to_vec();
            if kind == "process" {
                set["process"] = json!(name);
            } else {
                names[slot] = json!(name);
                set["process"] = before["process"].clone();
            }
            set["filaments"] = json!(names);
            mcp.ask("project_set", set)?;
        }
    }
    mcp.shown(None)?;
    Ok(json!({ "changed": true, "selection": selection(mcp)? }).into())
}
