//! The open projects (ProjectTools.cpp), and taking steps back.

use std::{path::Path, sync::Arc, time::Duration};

use serde_json::{Value, json};

use super::{Stand, label, list, local_file, out_file};
use crate::mcp::{
    Fail, Mcp, Reply,
    catalogue::{Entry, Guard},
    jobs::Job,
};

const IN_PLACE: &str = "Different here: a project opened is a tile of its own in the strip, and the one it replaces is \
closed after it; undo also takes back a change of the filament list.";

pub const TOOLS: &[Entry] = &[
    Entry {
        name: "project_new",
        guard: Guard::Change,
        run: project_new,
        here: "",
    },
    Entry {
        name: "project_open",
        guard: Guard::Change,
        run: project_open,
        here: IN_PLACE,
    },
    Entry {
        name: "project_import",
        guard: Guard::Change,
        run: project_import,
        here: "",
    },
    Entry {
        name: "project_save",
        guard: Guard::Change,
        run: project_save,
        here: "",
    },
    Entry {
        name: "project_list",
        guard: Guard::Look,
        run: project_list,
        here: "",
    },
    Entry {
        name: "project_select",
        guard: Guard::Change,
        run: project_select,
        here: "",
    },
    Entry {
        name: "project_close",
        guard: Guard::Change,
        run: project_close,
        here: "",
    },
    Entry {
        name: "undo",
        guard: Guard::Change,
        run: undo,
        here: "",
    },
    Entry {
        name: "redo",
        guard: Guard::Change,
        run: redo,
        here: "",
    },
];

/// What several answer (`project_state`).
fn state(mcp: &Mcp) -> Result<Value, Fail> {
    let stand = Stand::of(mcp)?;
    Ok(json!({
        "project": stand.project["path"].as_str().unwrap_or_default(),
        "id": stand.project["id"],
        "dirty": stand.project["dirty"],
        "objects": stand.objects().len(),
        "plates": stand.plates().len().max(1),
    }))
}

fn shown_project(listing: &Value) -> Value {
    (list(listing, "projects").iter())
        .find(|project| project["id"] == listing["active"])
        .cloned()
        .unwrap_or_default()
}

/// The project that is to give way, once it may.
fn giving_way(mcp: &Mcp, args: &Value, what: &str) -> Result<Value, Fail> {
    let shown = shown_project(&mcp.ask("projects", json!({}))?);
    if shown["dirty"] == true && args["discard"] != true {
        let text = format!(
            "The project has unsaved changes, which {what} would drop. Save first (project_save), or pass discard: true."
        );
        return Err(Fail::new("unsaved_changes", text).with(json!({ "project": true })));
    }
    Ok(shown["id"].clone())
}

/// Closes the project `id`, dropping what it holds.
fn drop_project(mcp: &Mcp, id: &Value) -> Result<(), Fail> {
    mcp.ask(
        "project_close",
        json!({ "id": id, "discard": true, "stop": true }),
    )?;
    // The copy its file was opened from has served.
    Ok(())
}

fn too_many(listing: &Value) -> Result<(), Fail> {
    if listing["full"] != true {
        return Ok(());
    }
    let text = "As many projects are open as Preferences allow: close one with project_close first";
    Err(Fail::new("too_many_projects", text).with(json!({ "max": listing["max_open"] })))
}

fn project_new(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    if args["slot"] == "new" {
        too_many(&mcp.ask("project_new", json!({}))?)?;
        mcp.shown(Some("prepare"))?;
        return Ok(state(mcp)?.into());
    }
    let old = giving_way(mcp, args, "a new project")?;
    drop_project(mcp, &old)?;
    // Closing the last leaves an empty one; among others a new one is made.
    if shown_project(&mcp.ask("projects", json!({}))?)["empty"] != true {
        too_many(&mcp.ask("project_new", json!({}))?)?;
    }
    mcp.shown(Some("prepare"))?;
    Ok(state(mcp)?.into())
}

/// Puts the file at `path` in `<datadir>/mcp/in`, in a folder of its own so
/// that it keeps its name.
pub(super) fn taken_in(mcp: &Mcp, path: &Path) -> Result<std::path::PathBuf, Fail> {
    let failed = |error: std::io::Error| {
        Fail::new(
            "load_failed",
            format!("The file could not be copied: {error}"),
        )
    };
    let folder = mcp.datadir.join("mcp").join("in");
    std::fs::create_dir_all(&folder).map_err(failed)?;
    let mut number = 1;
    let own = loop {
        let own = folder.join(number.to_string());
        match std::fs::create_dir(&own) {
            Ok(()) => break own,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => number += 1,
            Err(error) => return Err(failed(error)),
        }
    };
    let copy = own.join(path.file_name().unwrap_or_default());
    std::fs::copy(path, &copy).map_err(failed)?;
    Ok(copy)
}

/// What the session asks of files brought in (bringing.rs), until it is all
/// answered: the number they are taken by, or null for one there is nothing
/// to take of.
fn brought(mcp: &Mcp, begun: Value) -> Result<Value, Fail> {
    let mut now = begun;
    while !now["ask"].is_null() {
        let (id, ask) = (now["id"].clone(), &now["ask"]);
        // "Import project file": a project file's models alone are taken,
        // as project_import says.
        let yes = match ask["options"].is_null() {
            true => mcp.question(ask)?,
            false => false,
        };
        now = mcp.ask("bring_answer", json!({ "id": id, "yes": yes }))?;
    }
    if now["nothing"] == true {
        mcp.ask("bring_drop", json!({ "id": now["id"] }))?;
        return Ok(Value::Null);
    }
    Ok(now["id"].clone())
}

fn project_open(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    let given = args["path"].as_str().unwrap_or_default();
    let source = local_file(given, &[".3mf", ".gcode"])?;
    let old = giving_way(mcp, args, "opening another")?;
    let copy = taken_in(mcp, &source)?;
    let failed = |fail: Fail| Fail::new("load_failed", fail.message);
    let open = |more: Value| -> Result<Value, Fail> {
        let mut asked = json!({ "path": copy, "questions": true });
        if let (Some(asked), Value::Object(more)) = (asked.as_object_mut(), more) {
            asked.extend(more);
        }
        mcp.ask("project_open", asked).map_err(failed)
    };
    let mut listing = open(json!({}))?;
    if listing["full"] == true {
        // The one that gives way gives it now.
        drop_project(mcp, &old)?;
        listing = open(json!({}))?;
        too_many(&listing)?;
    }
    if !listing["bring"].is_null() {
        let number = brought(mcp, listing["bring"].clone())?;
        if number.is_null() {
            return Err(Fail::new("load_failed", "The file holds nothing to open"));
        }
        listing = open(json!({ "brought": number }))?;
    }
    let id = listing["id"].clone();
    if args["presets"] == "preferences" && listing["preview_only"] != true {
        mcp.ask("kept_printer", json!({ "project": id }))?;
    }
    let still = |listing: &Value| list(listing, "projects").iter().any(|one| one["id"] == old);
    if id != old && still(&mcp.ask("projects", json!({}))?) {
        drop_project(mcp, &old)?;
    }
    let project = mcp.ask("project", json!({}))?;
    let viewer = project["preview_only"] == true;
    mcp.shown(Some(if viewer { "preview" } else { "prepare" }))?;
    let mut reply = state(mcp)?;
    reply["source"] = json!(source);
    reply["gcode_viewer"] = json!(viewer);
    reply["selection"] = super::presets::selection(mcp)?;
    if let Some(notice) = listing.get("notice").filter(|notice| !notice.is_null()) {
        reply["notice"] = notice.clone();
    }
    if viewer {
        let layers = mcp.ask("summary", json!({}))?["layers"].clone();
        reply["view"] = json!({ "tab": "preview", "layer_count": layers });
    }
    Ok(reply.into())
}

fn project_import(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    const MODELS: [&str; 9] = [
        ".stl", ".step", ".stp", ".amf", ".obj", ".gltf", ".glb", ".fbx", ".3mf",
    ];
    mcp.no_viewer()?;
    let path = local_file(args["path"].as_str().unwrap_or_default(), &MODELS)?;
    let before = Stand::of(mcp)?.objects().len();
    let begun = mcp.ask(
        "bring_begin",
        json!({ "files": [{ "path": path }], "settings": "leave" }),
    )?;
    if let Some(why) = list(&begun, "failed").first() {
        return Err(Fail::new("load_failed", why.as_str().unwrap_or_default()));
    }
    let number = brought(mcp, begun)?;
    if number.is_null() {
        return Err(Fail::new("load_failed", "The file holds nothing to add"));
    }
    let answer = mcp.edit(json!({ "op": "add", "brought": number }))?;
    let stand = Stand::of(mcp)?;
    let added: Vec<Value> = (before..stand.objects().len())
        .map(|at| json!({ "index": at, "name": stand.objects()[at]["name"], "plate": stand.plate_of(at) }))
        .collect();
    Ok(json!({
        "source": path,
        "added": added,
        "objects": stand.objects().len(),
        "undo_label": label(&answer),
    })
    .into())
}

fn project_save(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    mcp.no_viewer()?;
    if Stand::of(mcp)?.objects().is_empty() {
        return Err(Fail::new(
            "empty_project",
            "The project is empty: there is nothing to save",
        ));
    }
    let name = args["name"].as_str().unwrap_or_default();
    let path = out_file(mcp, name, &[".3mf"], args["overwrite"] == true)?;
    let mut losses = Value::Null;
    let mut drawn = Value::Null;
    if args["copy"] == true {
        mcp.ask("export_generic", json!({ "path": path, "replace": true }))?;
    } else {
        // The page draws the plates; without one, or when it does not
        // answer, the file has the pictures that still show them.
        drawn = (mcp.page())
            .and_then(|page| {
                page.ask("covers", &json!({ "path": path }), Duration::from_secs(10))
                    .ok()
            })
            .unwrap_or_default();
        let covers = drawn["covers"].take();
        // What the file it was opened from held that is not kept is said,
        // not asked: the file saved is another one.
        let mut answer = mcp.ask("project_save", json!({ "path": path, "covers": covers }))?;
        if answer["ask"] == "losses" {
            losses = answer["losses"].clone();
            answer = mcp.ask(
                "project_save",
                json!({ "path": path, "accept": true, "covers": covers }),
            )?;
        }
        if answer["saved"] != true {
            return Err(Fail::new("save_failed", "The project was not saved"));
        }
        mcp.shown(None)?;
    }
    let mut reply = state(mcp)?;
    reply["bytes"] = json!(std::fs::metadata(&path).map_or(0, |file| file.len()));
    if drawn["ms"].is_number() {
        reply["pictures_ms"] = drawn["ms"].take();
    }
    if args["copy"] == true {
        reply["copy"] = json!(path);
    }
    if !losses.is_null() {
        reply["not_kept"] = losses;
    }
    Ok(reply.into())
}

fn project_list(mcp: &Arc<Mcp>, _: &Value, _: &Job) -> Result<Reply, Fail> {
    let listing = mcp.ask("projects", json!({}))?;
    let projects: Vec<Value> = (list(&listing, "projects").iter())
        .map(|project| {
            json!({
                "id": project["id"],
                "name": project["name"],
                "path": project["path"].as_str().unwrap_or_default(),
                "active": project["id"] == listing["active"],
                "dirty": project["dirty"],
                "empty": project["empty"],
                "slicing": project["slicing"],
                "plates_with_objects": project["plates_with_objects"],
                "plates_sliced": project["plates_sliced"],
            })
        })
        .collect();
    Ok(
        json!({ "active": listing["active"], "count": projects.len(), "projects": projects })
            .into(),
    )
}

fn the_project(mcp: &Mcp, id: &Value) -> Result<Value, Fail> {
    let listing = mcp.ask("projects", json!({}))?;
    (list(&listing, "projects").iter())
        .find(|project| project["id"] == *id)
        .cloned()
        .ok_or_else(|| {
            Fail::new(
                "no_such_project",
                format!("There is no project {id}: see project_list"),
            )
        })
}

fn project_select(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    the_project(mcp, &args["id"])?;
    mcp.ask("project_select", json!({ "id": args["id"] }))?;
    mcp.shown(None)?;
    Ok(state(mcp)?.into())
}

fn project_close(mcp: &Arc<Mcp>, args: &Value, job: &Job) -> Result<Reply, Fail> {
    let project = the_project(mcp, &args["id"])?;
    let discard = args["discard"] == true;
    for (held, code, what) in [
        ("slicing", "slicing", "is slicing"),
        ("dirty", "unsaved_changes", "has unsaved changes"),
    ] {
        if project[held] == true && !discard {
            let text = format!("The project {what}: pass discard: true to close it all the same");
            return Err(Fail::new(code, text));
        }
    }
    drop_project(mcp, &args["id"])?;
    mcp.shown(None)?;
    let mut reply = project_list(mcp, &json!({}), job)?;
    reply.data["closed"] = args["id"].clone();
    Ok(reply)
}

fn step(mcp: &Mcp, back: bool) -> Result<Reply, Fail> {
    let marks = mcp.ask("project", json!({}))?["edit"].clone();
    let (name, code) = if back {
        ("undo", "nothing_to_undo")
    } else {
        ("redo", "nothing_to_redo")
    };
    if marks[name].is_null() {
        return Err(Fail::new(code, format!("There is nothing to {name}")));
    }
    let answer = mcp.ask(name, json!({}))?;
    mcp.shown(None)?;
    let project = &answer["project"];
    Ok(json!({
        "snapshot": marks[name],
        "can_undo": !project["edit"]["undo"].is_null(),
        "can_redo": !project["edit"]["redo"].is_null(),
        "dirty": project["dirty"],
        "objects": list(&answer["scene"], "objects").len(),
    })
    .into())
}

fn undo(mcp: &Arc<Mcp>, _: &Value, _: &Job) -> Result<Reply, Fail> {
    step(mcp, true)
}

fn redo(mcp: &Arc<Mcp>, _: &Value, _: &Job) -> Result<Reply, Fail> {
    step(mcp, false)
}

/// Waits for a condition, giving up after `within` or when the job is asked
/// to stop.
pub(super) fn until(
    within: Duration,
    job: &Job,
    mut holds: impl FnMut() -> Result<bool, Fail>,
) -> Result<bool, Fail> {
    let begun = std::time::Instant::now();
    while begun.elapsed() < within && !job.stopped() {
        if holds()? {
            return Ok(true);
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    holds()
}
