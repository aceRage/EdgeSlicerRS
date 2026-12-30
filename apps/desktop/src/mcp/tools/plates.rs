//! The plates (PlateTools.cpp): what is on each, slicing, arranging, and
//! what happens at a layer.

use std::{sync::Arc, time::Duration};

use serde_json::{Value, json};

use super::{Stand, index, label, list, projects::until};
use crate::mcp::{
    Fail, Mcp, Reply,
    catalogue::{Entry, Guard},
    jobs::Job,
};

pub const TOOLS: &[Entry] = &[
    Entry {
        name: "plate_list",
        guard: Guard::Look,
        run: plate_list,
        here: "Different here: `problems` are what the page says of the plate, all told as `source` check, slice or \
               gcode without what they lead to; no flushed grams, filament maps or `gcode_file` (get_gcode_text \
               reads it); `print_history` has action, time and what the plate's history shows as `lines`.",
    },
    Entry {
        name: "plate_select",
        guard: Guard::Change,
        run: plate_select,
        here: "",
    },
    Entry {
        name: "plate_add",
        guard: Guard::Change,
        run: plate_add,
        here: "",
    },
    Entry {
        name: "plate_delete",
        guard: Guard::Change,
        run: plate_delete,
        here: "Different here: the objects of a plate deleted go to another plate or beside the plates, as this app has it.",
    },
    Entry {
        name: "plate_slice",
        guard: Guard::Change,
        run: plate_slice,
        here: "Different here: a plate's numbers are those of plate_list; the filament arrangement is asked about on the \
               page only, so `no_dialog` changes nothing.",
    },
    Entry {
        name: "plate_arrange",
        guard: Guard::Change,
        run: plate_arrange,
        here: "",
    },
    Entry {
        name: "layer_command",
        guard: Guard::Change,
        run: layer_command,
        here: "Different here: the Preview need not be shown.",
    },
];

/// The layers of a plate that is sliced.
fn tops(mcp: &Mcp, plate: &Value) -> Vec<Value> {
    let layers = mcp.session.agent_layers(&json!({ "plate": plate }), false);
    layers.map(|(layers, _)| layers).unwrap_or_default()
}

/// What is set at a plate's layers, `tops`; which one is not known of a
/// plate that is not sliced.
fn commands(mcp: &Mcp, plate: &Value, tops: &[Value]) -> Result<Vec<Value>, Fail> {
    if Stand::of(mcp)?.objects().is_empty() {
        return Ok(Vec::new());
    }
    let codes = mcp.ask("layer_codes", json!({ "plate": plate }))?;
    Ok((list(&codes, "items").iter())
        .map(|item| {
            let z = item["print_z"].as_f64().unwrap_or(0.0);
            let near = |layer: &Value| {
                layer["z"]
                    .as_f64()
                    .is_some_and(|top| (top - z).abs() < 0.01)
            };
            let layer = tops.iter().position(near).map(|at| at + 1);
            let mut said = json!({ "z": z, "type": item["kind"], "layer": layer });
            match item["kind"].as_str() {
                Some("custom") => {
                    said["type"] = json!("custom_gcode");
                    let gcode = item["extra"].as_str().unwrap_or_default();
                    said["gcode"] = json!(gcode.chars().take(1000).collect::<String>());
                    if gcode.chars().count() > 1000 {
                        said["cut"] = json!(true);
                    }
                }
                Some("filament" | "tool_change") => {
                    said["type"] = json!("filament_change");
                    said["filament"] = item["extruder"].clone();
                    said["color"] = item["color"].clone();
                }
                Some("colour" | "color") => said["type"] = json!("color_change"),
                _ => {}
            }
            said
        })
        .collect())
}

/// What the app says of a plate: what keeps it from slicing, what it warns
/// of, and what a slice or its G-code gave.
fn problems(mcp: &Mcp, held: &Value, plate: &Value, sliced: bool) -> Vec<Value> {
    let key = plate["id"].as_u64().unwrap_or(0).to_string();
    let mut all = Vec::new();
    let mut say = |level: &str, source: &str, text: &Value| {
        if let Some(text) = text.as_str().filter(|text| !text.is_empty()) {
            let text: String = text.chars().take(1000).collect();
            all.push(json!({ "level": level, "source": source, "text": text }));
        }
    };
    say("error", "check", &held["plates"][&key]);
    say("error", "slice", &plate["failed"]);
    say("warning", "check", &held["warned"][&key]);
    if sliced && let Ok(summary) = mcp.ask("summary", json!({ "plate": plate["id"] })) {
        say("error", "gcode", &summary["gcode"]["error"]);
        for (kind, source) in [("problems", "gcode"), ("gaps", "slice")] {
            for text in list(&summary, kind) {
                say("warning", source, text);
            }
        }
    }
    all
}

/// A plate as plate_list and plate_slice tell of it.
fn told(mcp: &Mcp, stand: &Stand, held: &Value, at: usize) -> Result<Value, Fail> {
    // A model without plates is sliced whole.
    let alone = json!({ "id": null, "name": "", "sliced": stand.project["sliced"], "failed": stand.project["failed"] });
    let plate = stand.plates().get(at).unwrap_or(&alone);
    let sliced = plate["sliced"] == true;
    let names: Vec<&Value> = (0..stand.objects().len())
        .filter(|object| stand.plate_of(*object) == at as i64 || stand.plates().is_empty())
        .map(|object| &stand.objects()[object]["name"])
        .collect();
    let printable = (list(&stand.scene, "placings").iter()).any(|copy| {
        copy["printable"] == true && (copy["plate"] == plate["id"] || stand.plates().is_empty())
    });
    let problems = problems(mcp, held, plate, sliced);
    let warnings: Vec<Value> = problems
        .iter()
        .map(|problem| problem["text"].clone())
        .collect();
    let stopped = problems
        .iter()
        .any(|problem| problem["source"] == "check" && problem["level"] == "error");
    let mut told = json!({
        "index": at,
        "name": plate["name"],
        "current": at == stand.current(),
        "locked": plate["locked"] == true,
        "printable": printable && !stopped,
        "sliced": sliced,
        "was_sent": plate["was_sent"] == true,
        "checked": "current",
        "objects": names,
        "problems": problems,
        "warnings": warnings,
    });
    if sliced
        && let Ok(Value::Object(facts)) = mcp.session.agent_facts(&json!({ "plate": plate["id"] }))
        && let Some(told) = told.as_object_mut()
    {
        told.extend(facts);
    }
    Ok(told)
}

fn plate_list(mcp: &Arc<Mcp>, _: &Value, _: &Job) -> Result<Reply, Fail> {
    let stand = Stand::of(mcp)?;
    let held = mcp.ask("held", json!({})).unwrap_or_default();
    let mut plates = Vec::new();
    for at in 0..stand.plates().len().max(1) {
        let mut plate = told(mcp, &stand, &held, at)?;
        let id = stand.plate(Some(at))?.1;
        if stand.project["preview_only"] != true {
            plate["layer_commands"] = json!(commands(mcp, &id, &tops(mcp, &id))?);
            plate["print_history"] = mcp
                .ask("print_history", json!({ "plate": id }))
                .map(|history| json!(list(&history, "entries")))
                .unwrap_or_else(|_| json!([]));
        }
        plates.push(plate);
    }
    Ok(json!({
        "current": stand.current(),
        "gcode_viewer": stand.project["preview_only"],
        "plates": plates,
        "slicing": stand.project["slicing"],
    })
    .into())
}

fn plate_select(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    let stand = Stand::of(mcp)?;
    idle(&stand)?;
    let (at, id) = stand.plate(index(args, "plate"))?;
    if !id.is_null() {
        mcp.ask("project_set", json!({ "plate": id }))?;
        mcp.shown(None)?;
    }
    Ok(json!({ "current": at }).into())
}

fn idle(stand: &Stand) -> Result<(), Fail> {
    if stand.project["slicing"] == true {
        return Err(Fail::new(
            "slicing",
            "A slice is running: wait for it or stop it with job_cancel",
        ));
    }
    Ok(())
}

/// The names of the objects that stand on no plate.
fn beside(stand: &Stand) -> Vec<&Value> {
    (0..stand.objects().len())
        .filter(|object| stand.plate_of(*object) < 0)
        .map(|object| &stand.objects()[object]["name"])
        .collect()
}

fn plate_add(mcp: &Arc<Mcp>, _: &Value, _: &Job) -> Result<Reply, Fail> {
    idle(&Stand::of(mcp)?)?;
    let answer = mcp.edit(json!({ "op": "add_plate" }))?;
    let stand = Stand::of(mcp)?;
    Ok(json!({
        "plate": stand.current(),
        "count": stand.plates().len(),
        "current": stand.current(),
        "objects_on_no_plate": beside(&stand),
        "undo_label": label(&answer),
    })
    .into())
}

fn plate_delete(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    let stand = Stand::of(mcp)?;
    idle(&stand)?;
    let (at, id) = stand.plate(index(args, "plate"))?;
    if stand.plates().len() < 2 {
        return Err(Fail::new("last_plate", "A project keeps one plate"));
    }
    let answer = mcp.edit(json!({ "op": "delete_plate", "plate": id }))?;
    let stand = Stand::of(mcp)?;
    Ok(json!({
        "deleted": at,
        "count": stand.plates().len(),
        "current": stand.current(),
        "objects_on_no_plate": beside(&stand),
        "undo_label": label(&answer),
    })
    .into())
}

fn plate_slice(mcp: &Arc<Mcp>, args: &Value, job: &Job) -> Result<Reply, Fail> {
    mcp.no_viewer()?;
    let stand = Stand::of(mcp)?;
    idle(&stand)?;
    let held = mcp.ask("held", json!({})).unwrap_or_default();
    let asked = &args["plates"];
    let all = asked == "all";
    let wanted: Vec<usize> = match asked.as_f64() {
        _ if all => (0..stand.plates().len().max(1)).collect(),
        Some(at) => vec![stand.plate(Some(at as usize))?.0],
        None => vec![stand.current()],
    };
    // Each plate asked for, and why it is left out where it is.
    let mut plates = Vec::new();
    for at in wanted {
        let plate = told(mcp, &stand, &held, at)?;
        let empty = list(&plate, "objects").is_empty();
        if !all && empty {
            return Err(Fail::new(
                "plate_empty",
                format!("Plate {at} has nothing to print"),
            ));
        }
        let left_out = match (empty, plate["printable"] == true) {
            (true, _) => Some("empty"),
            (_, false) => Some("skipped"),
            _ => None,
        };
        plates.push((at, stand.plate(Some(at))?.1, left_out));
    }
    // What the page asks before it slices (app.js `slice`).
    let risk = mcp.ask("curved_tops_risk", json!({}))?;
    if !risk.is_null() {
        let question = json!({ "title": risk["title"], "text": risk["text"], "yes": risk["ok"], "no": risk["cancel"] });
        if !mcp.question(&question)? {
            return Err(Fail::new(
                "cancelled",
                "The slice was called off at the app's question",
            ));
        }
        mcp.ask("curved_tops_accept", json!({ "key": risk["key"] }))?;
    }
    mcp.hold(job)?;
    let begun = std::time::Instant::now();
    let within = Duration::from_secs_f64(args["timeout_s"].as_f64().unwrap_or(1800.0));
    let project = stand.project["id"].clone();
    let (mut cancelled, mut superseded) = (false, false);
    for (_, id, left_out) in &plates {
        if left_out.is_some() || cancelled || superseded {
            continue;
        }
        let started = mcp.ask("slice", json!({ "project": project, "plate": id }));
        let run = match started {
            // Said beside its plate, below.
            Err(_) if all => continue,
            Err(fail) => return Err(Fail::new("check_failed", fail.message)),
            Ok(status) => status["run"].clone(),
        };
        mcp.shown(Some("preview"))?;
        let status = || mcp.ask("status", json!({ "project": project }));
        let mut last = status()?;
        let done = until(within.saturating_sub(begun.elapsed()), job, || {
            last = status()?;
            Ok(last["state"] != "slicing" || (!run.is_null() && last["run"] != run))
        })?;
        if job.stopped() {
            mcp.ask("cancel", json!({ "project": project }))?;
            until(Duration::from_secs(20), &Job::none(), || {
                Ok(status()?["state"] != "slicing")
            })?;
            cancelled = true;
        } else if !done {
            return Err(Fail::new(
                "timeout",
                "The slice goes on: app_wait {for: \"idle\"}",
            ));
        } else {
            superseded = !run.is_null() && last["run"] != run;
            cancelled = last["state"] == "cancelled";
        }
    }
    mcp.shown(Some("preview"))?;
    let stand = Stand::of(mcp)?;
    let mut ok = true;
    let mut answers = Vec::new();
    for (at, _, left_out) in plates {
        let mut plate = told(mcp, &stand, &held, at)?;
        let failed = (list(&plate, "problems").iter())
            .find(|problem| problem["level"] == "error")
            .map(|problem| problem["text"].clone());
        let outcome = match left_out {
            Some(why) => why,
            None if plate["sliced"] == true => "ok",
            None if cancelled => "cancelled",
            None if failed.is_some() => "error",
            None => "skipped",
        };
        plate["outcome"] = json!(outcome);
        if outcome == "skipped" {
            let code = if failed.is_some() {
                "check_failed"
            } else {
                "not_reached"
            };
            plate["reason_code"] = json!(code);
            plate["reason"] = json!(failed);
        } else if outcome == "error" {
            plate["error"] = json!(failed);
        }
        ok &= matches!(outcome, "ok" | "empty");
        answers.push(plate);
    }
    Ok(json!({
        "ok": ok,
        "cancelled": cancelled,
        "status": if superseded { "superseded" } else { "done" },
        "plates": answers,
    })
    .into())
}

fn plate_arrange(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    let begun = std::time::Instant::now();
    let stand = Stand::of(mcp)?;
    idle(&stand)?;
    let (at, id) = stand.plate(index(args, "plate"))?;
    if stand
        .plates()
        .get(at)
        .is_some_and(|plate| plate["locked"] == true)
    {
        return Err(Fail::new("locked", format!("Plate {at} is locked")));
    }
    let on = |stand: &Stand| -> Vec<Value> {
        (0..stand.objects().len())
            .filter(|object| stand.plate_of(*object) == at as i64)
            .flat_map(|object| stand.copies(object).into_iter().map(move |_| object))
            .map(|object| stand.objects()[object]["name"].clone())
            .collect()
    };
    if on(&stand).is_empty() {
        return Err(Fail::new(
            "plate_empty",
            format!("Plate {at} has nothing on it to arrange"),
        ));
    }
    let answer = mcp.edit(json!({ "op": "arrange", "plate": id }))?;
    let stand = Stand::of(mcp)?;
    Ok(json!({
        "plate": at,
        "objects": on(&stand),
        "satisfied": true,
        "waited_ms": begun.elapsed().as_millis() as u64,
        "note": answer["note"],
        "undo_label": label(&answer),
    })
    .into())
}

fn layer_command(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    mcp.no_viewer()?;
    let stand = Stand::of(mcp)?;
    let (at, id) = stand.plate(None)?;
    let (layers, _) =
        (mcp.session.agent_layers(&json!({ "plate": id }), false)).map_err(|why| {
            Fail::new(
                "not_sliced",
                format!("Plate {at}: {why}; plate_slice first"),
            )
        })?;
    let layer = index(args, "layer").unwrap_or(0);
    let top = (layer.checked_sub(1).and_then(|layer| layers.get(layer))).ok_or_else(|| {
        let text = format!("There is no layer {layer}: the plate has {}", layers.len());
        Fail::new("no_such_layer", text)
    })?;
    let z = top["z"].clone();
    let before = commands(mcp, &id, &layers)?;
    let there = before.iter().find(|item| item["layer"] == json!(layer));
    let kind = args["type"]
        .as_str()
        .or(there.and_then(|item| item["type"].as_str()));
    let named = |kind: &str| -> Result<&str, Fail> {
        Ok(match kind {
            "pause" => "pause",
            "custom_gcode" => "custom",
            "template" => "template",
            "filament_change" => "filament",
            _ => {
                return Err(Fail::new(
                    "unsupported",
                    "The slider cannot add a colour change",
                ));
            }
        })
    };
    let action = args["action"].as_str().unwrap_or_default();
    match (action, there) {
        ("add", Some(there)) => {
            let text = format!(
                "Layer {layer} holds a {} already",
                there["type"].as_str().unwrap_or("command")
            );
            return Err(Fail::new("already_there", text));
        }
        ("change" | "remove", None) => {
            return Err(Fail::new(
                "nothing_there",
                format!("Nothing is set at layer {layer}"),
            ));
        }
        ("change" | "remove", Some(there)) if json!(kind) != there["type"] => {
            let text = format!(
                "Layer {layer} holds a {}",
                there["type"].as_str().unwrap_or("command")
            );
            return Err(Fail::new("wrong_type", text));
        }
        _ => {}
    }
    if action == "remove" {
        mcp.ask("layer_code_delete", json!({ "plate": id, "print_z": z }))?;
    } else {
        let kind = kind.ok_or_else(|| Fail::new("invalid_argument", "add needs type"))?;
        let mut asked = json!({ "plate": id, "print_z": z, "kind": named(kind)? });
        if kind == "custom_gcode" {
            let gcode = args["gcode"].as_str().unwrap_or_default();
            if gcode.is_empty() || gcode.len() > 65536 {
                return Err(Fail::new(
                    "invalid_argument",
                    "custom_gcode needs gcode, 1 to 65536 bytes",
                ));
            }
            asked["extra"] = json!(gcode);
        }
        if kind == "filament_change" {
            let filament = index(args, "filament");
            asked["extruder"] = json!(filament.ok_or_else(|| {
                Fail::new(
                    "invalid_argument",
                    "filament_change needs filament, 1-based",
                )
            })?);
        }
        mcp.ask("layer_code_set", asked)?;
    }
    mcp.shown(None)?;
    Ok(json!({
        "action": action,
        "layer": layer,
        "z": z,
        "plate": at,
        "layer_commands": commands(mcp, &id, &layers)?,
        "needs_slice": true,
        "undo_steps_added": 0,
    })
    .into())
}
