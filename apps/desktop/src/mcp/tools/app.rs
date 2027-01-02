//! The app itself (AppTools.cpp): how it stands, waiting, its log, ending
//! it, stopping a slice.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use crate::{
    mcp::{
        Fail, Mcp, Reply,
        catalogue::{Entry, Guard},
        jobs::Job,
        log, page,
    },
    test_mode,
};

pub const TOOLS: &[Entry] = &[
    Entry {
        name: "app_state",
        guard: Guard::Look,
        run: app_state,
        here: "Snapshot of EdgeSlicerRS, as below. Different here: `tab.id` is prepare, preview, device or printers; \
               `notifications` holds the sidebar's status line and the notices on the 3D view; `memory` has each open project's objects and sliced plates.",
    },
    Entry {
        name: "app_wait",
        guard: Guard::Look,
        run: app_wait,
        here: "",
    },
    Entry {
        name: "job_cancel",
        guard: Guard::Recover,
        run: job_cancel,
        here: "",
    },
    Entry {
        name: "app_quit",
        guard: Guard::Recover,
        run: app_quit,
        here: "",
    },
    Entry {
        name: "app_log",
        guard: Guard::Look,
        run: app_log,
        here: "The log of this copy holds what agent test mode refused, the calls the page made that failed, and what \
               went wrong in the page itself.",
    },
];

/// What the page says of itself: whether it has started, its tab, its
/// dialogs, what it shows. None when there is no page.
fn page_state(mcp: &Mcp) -> Option<Value> {
    mcp.page()?.ask("state", &json!({}), page::QUICK).ok()
}

fn app_state(mcp: &Arc<Mcp>, _: &Value, _: &Job) -> Result<Reply, Fail> {
    let page = page_state(mcp);
    let listing = mcp.ask("projects", json!({}))?;
    let project = mcp.ask("project", json!({}))?;
    let plates = project["plates"].as_array().map_or(0, Vec::len);
    let current = (project["plates"].as_array().into_iter().flatten())
        .position(|plate| plate["id"] == project["plate"])
        .unwrap_or(0);
    let choices = &project["choices"];
    let filaments: Vec<Value> = (choices["filaments"].as_array().into_iter().flatten())
        .map(|filament| filament.get("name").unwrap_or(filament).clone())
        .collect();
    let mixed = project["mixed"].as_array().map_or(0, Vec::len);
    let objects = objects_in(&project);
    let slicing = listing["projects"]
        .as_array()
        .is_some_and(|projects| projects.iter().any(|one| one["slicing"] == true));
    let platform = if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(windows) {
        "windows"
    } else {
        "linux"
    };
    let mut state = json!({
        "version": crate::mcp::version(),
        "platform": platform,
        "ready": ready(mcp, page.as_ref()),
        "dialogs": page.as_ref().map_or_else(|| json!([]), |page| page["dialogs"].clone()),
        "mcp": {
            "serving": true,
            "port": mcp.port,
            "url": mcp.url(),
            "discovery_file": mcp.server_file(),
            "token_file": mcp.datadir.join("mcp").join("token"),
            "token_source": mcp.token_source,
        },
        "agent_test_mode": { "on": test_mode::enabled(), "refused": test_mode::refused() },
        "jobs": mcp.jobs.list(),
        "network_plugin": { "loaded": false },
        "config_folder": mcp.datadir,
        "window": mcp.page.get().map(|page| page.window()),
        "tab": tab(page.as_ref(), &project),
        "project": {
            "name": project["name"],
            "path": project["path"].as_str().unwrap_or_default(),
            "dirty": project["dirty"],
        },
        "presets": {
            "printer": choices["machine"],
            "process": choices["process"],
            "filament_total": filaments.len() + mixed,
            "filaments": filaments,
            "mixed_filaments": mixed,
        },
        "plates": { "count": plates.max(1), "current": current },
        "objects": objects,
        "slicing": slicing,
        "view": page.as_ref().map_or(Value::Null, |page| page["view"].clone()),
        "notifications": page.as_ref().map_or_else(|| json!([]), |page| page["notifications"].clone()),
        "memory": {
            "projects": listing["projects"].as_array().into_iter().flatten().map(|one| json!({
                "name": one["name"],
                "active": one["id"] == listing["active"],
                "sliced_plates": one["plates_sliced"],
            })).collect::<Vec<_>>(),
        },
    });
    if state["ready"] == false {
        state["starting"] = json!(true);
    }
    Ok(state.into())
}

/// How many objects stand in the project.
fn objects_in(project: &Value) -> usize {
    let names = project["plates"].as_array().into_iter().flatten();
    names
        .map(|plate| plate["objects"].as_array().map_or(0, Vec::len))
        .sum()
}

fn tab(page: Option<&Value>, project: &Value) -> Value {
    const TABS: [(&str, &str); 5] = [
        ("home", "Home"),
        ("prepare", "Prepare"),
        ("preview", "Preview"),
        ("device", "Device"),
        ("printers", "Printers"),
    ];
    let shown = page.map_or(&project["tab"], |page| &page["tab"]);
    let at = TABS.iter().position(|(id, _)| shown == id).unwrap_or(1);
    json!({ "id": TABS[at].0, "index": at, "title": TABS[at].1 })
}

/// Whether the start is over: the page, where there is one, has put up what
/// it opens with.
fn ready(mcp: &Mcp, page: Option<&Value>) -> bool {
    match (mcp.page(), page) {
        (None, _) => true,
        (Some(_), page) => page.is_some_and(|page| page["ready"] == true),
    }
}

fn app_wait(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    let job = args["job"].as_str();
    let what = args["for"]
        .as_str()
        .unwrap_or(if job.is_some() { "job" } else { "idle" });
    let within = Duration::from_secs_f64(args["timeout_s"].as_f64().unwrap_or(30.0));
    if what == "job" {
        let job =
            job.ok_or_else(|| Fail::new("invalid_argument", "job is required for \"job\""))?;
        return match mcp.jobs.wait(job, within) {
            Ok(Some(outcome)) => outcome,
            Ok(None) => Ok(
                json!({ "status": "running", "job": job, "note": "Still running; wait again." })
                    .into(),
            ),
            Err(()) => Err(Fail::new("no_such_job", format!("There is no job {job}"))),
        };
    }
    let begun = Instant::now();
    loop {
        if holds(mcp, what)? {
            let waited = begun.elapsed().as_millis() as u64;
            return Ok(json!({ "satisfied": true, "waited_ms": waited }).into());
        }
        if begun.elapsed() >= within {
            return Ok(
                json!({ "satisfied": false, "waited_ms": begun.elapsed().as_millis() as u64 })
                    .into(),
            );
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// `condition_holds`.
fn holds(mcp: &Mcp, what: &str) -> Result<bool, Fail> {
    Ok(match what {
        "ready" => ready(mcp, page_state(mcp).as_ref()),
        "dialog" => !mcp.dialogs().is_empty(),
        "no_dialog" => mcp.dialogs().is_empty(),
        _ => {
            let listing = mcp.ask("projects", json!({}))?;
            let slicing = (listing["projects"].as_array().into_iter().flatten())
                .any(|project| project["slicing"] == true);
            !slicing
                && mcp.jobs.running().is_empty()
                && page_state(mcp).is_none_or(|page| {
                    page["busy"] != true && page["dialogs"].as_array().is_none_or(Vec::is_empty)
                })
        }
    })
}

fn job_cancel(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    let asked = args["job"].as_str();
    let stopped = mcp.jobs.stop(asked);
    if let (Some(job), None) = (asked, &stopped) {
        let text = format!("Job {job} is not a running operation");
        let running: Vec<String> = mcp.jobs.operation("").into_iter().collect();
        return Err(Fail::new("not_running", text).with(json!({ "running": running })));
    }
    // A slice someone started in the page is stopped as its Cancel does.
    let listing = mcp.ask("projects", json!({}))?;
    let slicing: Vec<&Value> = (listing["projects"].as_array().into_iter().flatten())
        .filter(|project| project["slicing"] == true)
        .collect();
    for project in &slicing {
        mcp.ask("cancel", json!({ "project": project["id"] }))?;
    }
    let mut reply = json!({ "was_running": stopped.is_some() || !slicing.is_empty() });
    if let Some(job) = stopped {
        reply["job"] = json!(job);
    }
    Ok(reply.into())
}

fn app_quit(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    let dialogs = mcp.dialogs();
    if !dialogs.is_empty() {
        let text = "A dialog is open; close it before quitting";
        return Err(Fail::new("dialog_open", text).with(json!({ "dialogs": dialogs })));
    }
    let listing = mcp.ask("projects", json!({}))?;
    let projects = listing["projects"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    let unsaved = projects.len() > 1 || projects.iter().any(|project| project["dirty"] == true);
    if unsaved && args["discard"] != true {
        let text = "The window has unsaved changes or more than one open project; pass discard: true to drop them";
        return Err(Fail::new("unsaved_changes", text));
    }
    let mcp = mcp.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(250));
        // Dropped is dropped: the next start does not offer them back.
        if unsaved {
            let _ = mcp.ask("backup_clear", json!({}));
        }
        mcp.close();
        // The answer to this call is out by now; a page is left first.
        match mcp.page.get() {
            Some(page) => page.quit(),
            // The tests' process goes on.
            None if cfg!(test) => {}
            None => std::process::exit(0),
        }
    });
    Ok(json!({ "quitting": true, "discarded_changes": unsaved }).into())
}

fn app_log(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    // What the page noted since it was last asked goes in first.
    if let Some(page) = mcp.page()
        && let Ok(Value::Array(said)) = page.ask("said", &json!({}), page::QUICK)
    {
        for one in said {
            let level = one["level"].as_str().and_then(log::Level::named);
            let text = one["text"].as_str().unwrap_or_default();
            log::line(level.unwrap_or(log::Level::Info), &format!("page: {text}"));
        }
    }
    let path = log::path().ok_or_else(|| Fail::new("no_log", "This copy keeps no log"))?;
    let text = std::fs::read(path)
        .map_err(|error| Fail::new("no_log", format!("The log could not be read ({error})")))?;
    let least = args["level"].as_str().and_then(log::Level::named);
    let most = args["lines"].as_u64().unwrap_or(50) as usize;
    let lines = log::tail(&String::from_utf8_lossy(&text), least, most);
    Ok(json!({ "file": path, "lines": lines }).into())
}
