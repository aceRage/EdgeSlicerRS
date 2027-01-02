//! What is on screen: the tab, the camera and the layers, the 3D view under
//! a pointer, the settings pages, the window and its picture (ViewTools.cpp,
//! CanvasTools.cpp, SettingsPageTools.cpp, WindowTools.cpp).

use std::{sync::Arc, time::Duration};

use serde_json::{Value, json};

use super::{Stand, index, list};
use crate::mcp::{
    Fail, Mcp, Reply,
    catalogue::{Entry, Guard},
    jobs::Job,
};

const CANVAS: &str = "Different here: the 3D view's panels and toolbars are elements of the page, listed by widget_list and \
clicked by widget_click; a place under one is refused with under_panel. `changes` says that something was moved, selected, \
turned or edited (`undo`); what is painted is read by get_painting.";

pub const TOOLS: &[Entry] = &[
    Entry {
        name: "view_set",
        guard: Guard::Change,
        run: view_set,
        here: "",
    },
    Entry {
        name: "window_screenshot",
        guard: Guard::Look,
        run: window_screenshot,
        here: "Different here: the page draws itself again into the picture (`source` page), so it shows open menus and \
lists too, and small things may differ from the window's own pixels. `target` also takes any ref of widget_list. \
A print in Preview is shown as it looks once the view stands still: `view_averaged_of` says how many pictures it is the average of, \
0 when drawing them would take too long, and it looks as it does while it is turned.",
    },
    Entry {
        name: "window_list",
        guard: Guard::Look,
        run: window_list,
        here: "Different here: the app has one window; its dialogs are parts of the page.",
    },
    Entry {
        name: "window_set",
        guard: Guard::Recover,
        run: window_set,
        here: "Different here: the size only (of what the window shows); a test copy's window stays out of sight.",
    },
    Entry {
        name: "canvas_state",
        guard: Guard::Look,
        run: canvas_state,
        here: CANVAS,
    },
    Entry {
        name: "canvas_click",
        guard: Guard::Change,
        run: canvas_click,
        here: CANVAS,
    },
    Entry {
        name: "canvas_drag",
        guard: Guard::Change,
        run: canvas_drag,
        here: CANVAS,
    },
    Entry {
        name: "canvas_key",
        guard: Guard::Change,
        run: canvas_key,
        here: CANVAS,
    },
    Entry {
        name: "settings_list_pages",
        guard: Guard::Look,
        run: settings_list_pages,
        here: "Different here: `tabs` lists the one on screen.",
    },
    Entry {
        name: "settings_page_select",
        guard: Guard::Change,
        run: settings_page_select,
        here: "",
    },
];

/// How long a view may take to be drawn, or a press to come to its end.
const DRAW: Duration = Duration::from_secs(60);

fn view_set(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    let layers = ["layer", "layer_range", "layer_z", "layer_z_range"];
    let given = layers.iter().filter(|key| !args[**key].is_null()).count();
    if given > 1 {
        let text = format!("Give one of {}", layers.join(", "));
        return Err(Fail::new("invalid_argument", text));
    }
    let tab = args["tab"].as_str();
    if tab == Some("assemble") {
        let text =
            "This app has no Assembly View: its Assemble tool is view_set {gizmo: \"assembly\"}";
        return Err(Fail::new("unsupported", text));
    }
    let preview = tab == Some("preview") || given > 0 || !args["view_type"].is_null();
    if preview && tab == Some("prepare") {
        let text = "Layers and view types are shown on the Preview tab";
        return Err(Fail::new("invalid_argument", text));
    }
    let project = mcp.ask("project", json!({}))?;
    if project["preview_only"] == true && (tab == Some("prepare") || !args["gizmo"].is_null()) {
        let text = "A G-code file is open, not a project: project_new or project_open first";
        return Err(Fail::new("gcode_viewer", text));
    }
    if preview && project["preview_only"] != true {
        let plates = list(&project, "plates");
        let held = plates.iter().find(|plate| plate["id"] == project["plate"]);
        // A model without plates is sliced whole.
        if held.unwrap_or(&project)["sliced"] != true {
            let text = "The current plate is not sliced: plate_slice first";
            return Err(Fail::new("not_sliced", text));
        }
    }
    if !args["zoom_at"].is_null() && args["zoom"].is_null() {
        return Err(Fail::new("invalid_argument", "zoom_at goes with zoom"));
    }
    Ok(mcp.on_page("view", args, DRAW)?.into())
}

// ---- the window ----

fn window_screenshot(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    let mut asked = json!({ "max_dim": index(args, "max_dim").unwrap_or(1280).clamp(256, 2000) });
    match args["target"].as_str().unwrap_or("main") {
        "main" => {}
        "dialog" => asked["dialog"] = json!(true),
        other => asked["ref"] = json!(other),
    }
    let mut facts = mcp.on_page("picture", &asked, DRAW)?;
    let png = facts["png"].take();
    if let Some(facts) = facts.as_object_mut() {
        facts.remove("png");
    }
    facts["approximate"] = json!(true);
    facts["note"] = json!("Drawn again by the page itself, not read from the screen");
    Ok(Reply {
        data: facts,
        content: vec![json!({ "type": "image", "data": png, "mimeType": "image/png" })],
    })
}

fn window_list(mcp: &Arc<Mcp>, _: &Value, _: &Job) -> Result<Reply, Fail> {
    let Some(page) = mcp.page() else {
        return Ok(json!({ "windows": [] }).into());
    };
    let window = page.window();
    let mut main = json!({ "kind": "main", "modal": false, "title": window["title"], "shown": window["shown"] });
    if let [width, height] = list(&window, "size") {
        main["width"] = width.clone();
        main["height"] = height.clone();
        main["resizable"] = json!(true);
        let state = ["minimized", "maximized"]
            .into_iter()
            .find(|state| window[*state] == true);
        main["state"] = json!(state.unwrap_or("normal"));
    }
    if !window["served_at"].is_null() {
        main["served_at"] = window["served_at"].clone();
    }
    let mut windows = vec![main];
    windows.extend(mcp.dialogs().iter().map(|dialog| {
        json!({ "kind": "dialog", "modal": true, "title": dialog["title"], "id": dialog["id"], "native": dialog["native"] })
    }));
    Ok(json!({ "windows": windows }).into())
}

fn window_set(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    let refuse = |code: &str, text: &str| Err(Fail::new(code, text));
    if args["target"]
        .as_str()
        .is_some_and(|target| target != "main")
    {
        return refuse("no_such_window", "The app has one window, main");
    }
    if args["state"]
        .as_str()
        .is_some_and(|state| state != "normal")
        || !args["x"].is_null()
        || !args["y"].is_null()
    {
        return refuse(
            "unsupported",
            "A test copy's window stays out of sight where it is: only its size is set",
        );
    }
    let size = (index(args, "width"), index(args, "height"));
    let page = (mcp.page()).ok_or_else(|| Fail::new("not_shown", "This copy has no page"))?;
    let before = page.window();
    match size {
        (Some(width), Some(height)) => page.resize(width as u32, height as u32)?,
        (None, None) if args["state"] == "normal" => {}
        _ => return refuse("invalid_argument", "Give both width and height"),
    }
    mcp.on_page("settled", &json!({}), DRAW)?;
    Ok(json!({ "before": before["size"], "after": page.window()["size"] }).into())
}

// ---- the 3D view ----

fn canvas_state(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    Ok(mcp.on_page("canvas", args, DRAW)?.into())
}

fn canvas_click(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    Ok(mcp.on_page("canvasClick", args, DRAW)?.into())
}

fn canvas_drag(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    Ok(mcp.on_page("canvasDrag", args, DRAW)?.into())
}

fn canvas_key(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    Ok(mcp.on_page("canvasKey", args, DRAW)?.into())
}

// ---- the settings pages ----

fn settings_list_pages(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    let mut pages = mcp.on_page("pages", &json!({}), DRAW)?;
    if let (Some(kind), Some(tabs)) = (args["type"].as_str(), pages["tabs"].as_array_mut()) {
        tabs.retain(|tab| tab["type"] == kind);
    }
    Ok(pages.into())
}

fn settings_page_select(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    let refuse = |text: &str| Err(Fail::new("invalid_argument", text));
    let mut asked = json!({ "region": args["region"], "page": args["page"] });
    if let Some(object) = index(args, "object") {
        let stand = Stand::of(mcp)?;
        let held = stand.object(object)?;
        asked["copy"] = stand
            .copies(object)
            .first()
            .map(|copy| copy["id"].clone())
            .unwrap_or_default();
        if let Some(at) = index(args, "part") {
            let parts = list(held, "part_list");
            let part = parts.get(at).filter(|_| parts.len() > 1).ok_or_else(|| {
                let text = format!("Object {object} has no part row {at}");
                Fail::new("no_such_part", text).with(json!({ "parts": parts.len() }))
            })?;
            asked["part"] = part["id"].clone();
        }
        match (args["min_z"].as_f64(), args["max_z"].as_f64()) {
            (Some(low), Some(high)) => {
                let at = super::heights::found(held, object, low, high)?;
                asked["range"] = json!({ "object": held["id"], "number": at });
            }
            (None, None) => {}
            _ => return refuse("Give both min_z and max_z"),
        }
    } else if ["part", "min_z", "max_z"]
        .iter()
        .any(|key| !args[*key].is_null())
    {
        return refuse("part, min_z and max_z go with object");
    }
    Ok(mcp.on_page("page", &asked, DRAW)?.into())
}
