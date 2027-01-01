//! The page as a person uses it: its elements, dialogs, file pickers and
//! menus (WidgetTools.cpp, DialogTools.cpp, MenuTools.cpp, WebTools.cpp).

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::{
    Stand, index, list, local_file, out_file, projects::taken_in, settings::refused_write,
};
use crate::mcp::{
    Fail, Mcp, Reply,
    catalogue::{Entry, Guard},
    jobs::Job,
    page,
};

const REFS: &str = "Different here: the app is one web page, so every element of it has a ref, rows and toolbar buttons too; \
the main menus' entries have refs like m:file.new.";
const WEB: &str = "Different here: the app is one web page, the view p1; web_* and widget_* work on the same elements and \
take the same refs.";

pub const TOOLS: &[Entry] = &[
    Entry {
        name: "widget_list",
        guard: Guard::Look,
        run: widget_list,
        here: REFS,
    },
    Entry {
        name: "widget_click",
        guard: Guard::Recover,
        run: widget_click,
        here: REFS,
    },
    Entry {
        name: "widget_set",
        guard: Guard::Recover,
        run: widget_set,
        here: "Different here: the reply comes once the value is given, with `before` and `after`.",
    },
    Entry {
        name: "widget_key",
        guard: Guard::Recover,
        run: widget_key,
        here: "",
    },
    Entry {
        name: "dialog_answer",
        guard: Guard::Recover,
        run: dialog_answer,
        here: "Different here: a name to save under goes to <datadir>/mcp/out, a folder to write to is made there.",
    },
    Entry {
        name: "menu_list",
        guard: Guard::Look,
        run: menu_list,
        here: "",
    },
    Entry {
        name: "menu_choose",
        guard: Guard::Recover,
        run: menu_choose,
        here: "",
    },
    Entry {
        name: "object_menu",
        guard: Guard::Change,
        run: object_menu,
        here: "",
    },
    Entry {
        name: "object_menu_click",
        guard: Guard::Change,
        run: object_menu_click,
        here: "",
    },
    Entry {
        name: "web_list",
        guard: Guard::Look,
        run: web_list,
        here: WEB,
    },
    Entry {
        name: "web_read",
        guard: Guard::Look,
        run: web_read,
        here: WEB,
    },
    Entry {
        name: "web_click",
        guard: Guard::Recover,
        run: widget_click,
        here: WEB,
    },
    Entry {
        name: "web_set",
        guard: Guard::Recover,
        run: web_set,
        here: WEB,
    },
    Entry {
        name: "web_scroll",
        guard: Guard::Look,
        run: web_scroll,
        here: WEB,
    },
    Entry {
        name: "web_wait",
        guard: Guard::Look,
        run: web_wait,
        here: WEB,
    },
];

/// How long the page may take over what it does itself.
const ACT: Duration = Duration::from_secs(30);

impl Mcp {
    /// Asks the page, where there is one.
    pub(super) fn on_page(
        &self,
        name: &str,
        args: &Value,
        within: Duration,
    ) -> Result<Value, Fail> {
        let text = "This copy has no page: start it with a window, or open the served page";
        let page = (self.page()).ok_or_else(|| Fail::new("not_shown", text))?;
        page.ask(name, args, within)
    }

    /// What is a change like any other while no dialog is open.
    fn as_a_change(&self, own: &Job) -> Result<(), Fail> {
        if self.dialogs().is_empty() {
            self.may_change(&own.id)?;
        }
        Ok(())
    }

    /// Refuses a control of a setting no command changes.
    fn settable(&self, element: &Value) -> Result<(), Fail> {
        let about = self.on_page("about", &json!({ "ref": element }), page::QUICK)?;
        let key = about["option"].as_str().unwrap_or_default();
        let key = key.split('#').next().unwrap_or_default();
        match refused_write(key) {
            Some((class, why)) => {
                let text = format!("{key} is not set by a command: {why}");
                Err(Fail::new("refused_key", text).with(json!({ "key": key, "class": class })))
            }
            None => Ok(()),
        }
    }
}

fn widget_list(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    let target = args["target"].as_str().unwrap_or("all");
    let asked = json!({
        "target": if target == "main" { "all" } else { target },
        "query": args["query"],
        "menus": args["menus"] != false,
        "max_nodes": index(args, "max_nodes").unwrap_or(400).clamp(1, 2000),
    });
    Ok(mcp.on_page("widgets", &asked, ACT)?.into())
}

fn widget_click(mcp: &Arc<Mcp>, args: &Value, own: &Job) -> Result<Reply, Fail> {
    let looks = ["wheel", "focus"].contains(&args["button"].as_str().unwrap_or_default());
    if !looks {
        mcp.as_a_change(own)?;
    }
    Ok(mcp.on_page("click", args, ACT)?.into())
}

fn widget_set(mcp: &Arc<Mcp>, args: &Value, own: &Job) -> Result<Reply, Fail> {
    mcp.as_a_change(own)?;
    mcp.settable(&args["ref"])?;
    Ok(mcp.on_page("set", args, ACT)?.into())
}

fn widget_key(mcp: &Arc<Mcp>, args: &Value, own: &Job) -> Result<Reply, Fail> {
    mcp.as_a_change(own)?;
    let key = args["key"].as_str().unwrap_or_default();
    if key.contains('+') && key.len() > 1 {
        let text = "Ctrl and Alt combinations and function keys are shortcuts of the window";
        return Err(Fail::new("refused_shortcut", text));
    }
    mcp.settable(&args["ref"])?;
    Ok(mcp.on_page("key", args, ACT)?.into())
}

// ---- dialogs and file pickers ----

enum Picks {
    /// Reads a file of one of these endings.
    Open(&'static [&'static str]),
    /// Writes one.
    Save(&'static [&'static str]),
    /// Reads a folder.
    From,
    /// Writes into a folder.
    Into,
}

/// What a picker of the page takes, by the name the page gives it (main.rs
/// `pick`).
fn picks(what: &str) -> Picks {
    const MODELS: &[&str] = &[
        ".3mf", ".stl", ".obj", ".step", ".stp", ".glb", ".gltf", ".amf", ".svg",
    ];
    match what {
        "models" | "import" => Picks::Open(MODELS),
        "model" => Picks::Open(&[
            ".3mf", ".stl", ".obj", ".step", ".stp", ".glb", ".gltf", ".amf", ".gcode",
        ]),
        "zip" => Picks::Open(&[".zip"]),
        "svg" => Picks::Open(&[".svg"]),
        "image" => Picks::Open(&[".png", ".jpg", ".jpeg"]),
        "presets" => Picks::Open(&[".json", ".zip", ".orca_printer", ".orca_filament"]),
        "gcode_config" => Picks::Open(&[".gcode", ".g", ".ngc"]),
        "compare" => Picks::Open(&[".gcode", ".3mf"]),
        "csv_open" => Picks::Open(&[".csv"]),
        "cafile" => Picks::Open(&[".crt", ".pem"]),
        "bed_model" => Picks::Open(&[".stl"]),
        "bed_texture" => Picks::Open(&[".png", ".svg"]),
        "svg_save" => Picks::Save(&[".svg"]),
        "dxf_save" => Picks::Save(&[".dxf"]),
        "gcode" => Picks::Save(&[".gcode"]),
        "gcode3mf" => Picks::Save(&[".gcode.3mf"]),
        "project" => Picks::Save(&[".3mf"]),
        "csv_save" => Picks::Save(&[".csv"]),
        "stl" => Picks::Save(&[".stl"]),
        "step" => Picks::Save(&[".step", ".stp"]),
        "obj" => Picks::Save(&[".obj"]),
        "folder" => Picks::From,
        "stl_folder" | "preset_folder" => Picks::Into,
        _ => Picks::Open(&[]),
    }
}

/// The path a picker is answered with. A project is read from a copy, as
/// project_open reads it, since the app saves to the file it opened.
fn picked(mcp: &Mcp, what: &str, given: &str, overwrite: bool) -> Result<PathBuf, Fail> {
    // The name alone, also where the whole path of a file in mcp/out is given.
    let name = |given: &str| -> Result<String, Fail> {
        let path = Path::new(given);
        if !path.is_absolute() {
            return Ok(given.to_owned());
        }
        if path.parent() != Some(&mcp.datadir.join("mcp").join("out")) {
            let text = "A test copy writes to <datadir>/mcp/out only: give a name";
            return Err(Fail::new("invalid_name", text));
        }
        let name = path.file_name().unwrap_or_default();
        Ok(name.to_string_lossy().into_owned())
    };
    match picks(what) {
        Picks::Open(endings) => {
            let file = local_file(given, endings)?;
            let project = ["model", "models", "import"].contains(&what)
                && given.to_lowercase().ends_with(".3mf");
            if project {
                taken_in(mcp, &file)
            } else {
                Ok(file)
            }
        }
        Picks::Save(endings) => out_file(mcp, &name(given)?, endings, overwrite),
        Picks::From => {
            let folder = Path::new(given);
            if given.starts_with("\\\\") || given.starts_with("//") || !folder.is_absolute() {
                return Err(Fail::new(
                    "invalid_path",
                    "The path must be a full one of this computer",
                ));
            }
            if !folder.is_dir() {
                return Err(Fail::new(
                    "no_such_file",
                    format!("There is no folder {given}"),
                ));
            }
            Ok(folder.to_owned())
        }
        Picks::Into => {
            let name = name(given)?;
            let there = mcp.datadir.join("mcp").join("out").join(&name);
            // A folder that is there is written into; the name was checked
            // when it was made.
            if !name.contains(['/', '\\'])
                && !name.starts_with('.')
                && std::fs::symlink_metadata(&there).is_ok_and(|there| there.is_dir())
            {
                return Ok(there);
            }
            let folder = out_file(mcp, &name, &[""], false)?;
            std::fs::create_dir(&folder).map_err(|error| {
                Fail::new(
                    "write_failed",
                    format!("The folder could not be made: {error}"),
                )
            })?;
            Ok(folder)
        }
    }
}

fn dialog_answer(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    let one = args["path"].as_str();
    let several = list(args, "paths");
    if one.is_none() && several.is_empty() {
        if args["button"].is_null() {
            return Err(Fail::new(
                "invalid_argument",
                "button is needed, or path for a file picker",
            ));
        }
        let asked = json!({ "button": args["button"], "dialog": args["dialog"] });
        let mut asked = asked;
        if args["dialog"].is_null()
            && let Some(asked) = asked.as_object_mut()
        {
            asked.remove("dialog");
        }
        return Ok(mcp.on_page("answer", &asked, ACT)?.into());
    }
    let dialogs = mcp.dialogs();
    let picker = (dialogs.last()).filter(|dialog| !dialog["picker"].is_null());
    let Some(picker) = picker else {
        let text = "No file picker is open: path answers one, button a dialog";
        return Err(Fail::new("no_picker", text).with(json!({ "dialogs": dialogs })));
    };
    let what = picker["picker"]["what"].as_str().unwrap_or_default();
    let multiple = picker["picker"]["multiple"] == true;
    if !several.is_empty() && !multiple {
        return Err(Fail::new(
            "invalid_argument",
            "This picker takes one file: give path",
        ));
    }
    let given = (one.into_iter()).chain(several.iter().filter_map(Value::as_str));
    let paths = given
        .map(|given| picked(mcp, what, given, args["overwrite"] == true))
        .collect::<Result<Vec<_>, _>>()?;
    let answer = if multiple {
        json!(paths)
    } else {
        json!(paths[0])
    };
    let mut reply = mcp.on_page("answer", &json!({ "path": answer }), ACT)?;
    reply["paths"] = json!(paths);
    Ok(reply.into())
}

// ---- menus ----

fn menu_list(mcp: &Arc<Mcp>, _: &Value, _: &Job) -> Result<Reply, Fail> {
    let begun = Instant::now();
    loop {
        match mcp.on_page("menu", &json!({}), page::QUICK) {
            // One asked for a moment ago is on its way.
            Err(fail) if fail.data["code"] == "no_menu" && begun.elapsed().as_secs() < 1 => {
                std::thread::sleep(Duration::from_millis(50));
            }
            answer => return Ok(answer?.into()),
        }
    }
}

fn menu_choose(mcp: &Arc<Mcp>, args: &Value, own: &Job) -> Result<Reply, Fail> {
    let dismiss = args["dismiss"] == true;
    if args["path"].is_null() && !dismiss {
        return Err(Fail::new("invalid_argument", "path or dismiss is needed"));
    }
    if !dismiss {
        mcp.may_change(&own.id)?;
    }
    let mut asked = json!({ "dismiss": dismiss, "path": args["path"] });
    if !args["menu"].is_null() {
        asked["menu"] = args["menu"].clone();
    }
    Ok(mcp.on_page("choose", &asked, ACT)?.into())
}

/// The menu of an object's row, or of a part's: read, or one of its entries
/// picked.
fn of_object(mcp: &Arc<Mcp>, args: &Value, path: Option<&Value>) -> Result<Reply, Fail> {
    let stand = Stand::of(mcp)?;
    let object = index(args, "object").unwrap_or(0);
    let held = stand.object(object)?;
    let copies = stand.copies(object);
    let mut asked = json!({ "copy": copies.first().map(|copy| &copy["id"]) });
    if let Some(at) = index(args, "part") {
        let parts = list(held, "part_list");
        // An object of one part has no rows for it (`check_part`).
        let part = parts.get(at).filter(|_| parts.len() > 1).ok_or_else(|| {
            let text = format!("Object {object} has no part row {at}");
            Fail::new("no_such_part", text).with(json!({ "parts": parts.len() }))
        })?;
        asked["parts"] = json!([part["id"]]);
    }
    if let Some(path) = path {
        asked["path"] = path.clone();
    }
    let mut reply = mcp.on_page("objectMenu", &asked, ACT)?;
    reply["object"] = json!(object);
    if !args["part"].is_null() {
        reply["part"] = args["part"].clone();
    }
    Ok(reply.into())
}

fn object_menu(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    of_object(mcp, args, None)
}

fn object_menu_click(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    of_object(mcp, args, Some(&args["path"]))
}

// ---- the page as a web page ----

/// The one view there is.
fn view(args: &Value) -> Result<(), Fail> {
    match args["view"].as_str() {
        None | Some("p1") => Ok(()),
        Some(other) => {
            let text = format!("There is no page {other}");
            Err(Fail::new("no_such_view", text).with(json!({ "views": ["p1"] })))
        }
    }
}

fn web_list(mcp: &Arc<Mcp>, _: &Value, _: &Job) -> Result<Reply, Fail> {
    let title = mcp
        .page()
        .map(|page| page.window()["title"].clone())
        .unwrap_or_default();
    let views = match mcp.page() {
        Some(_) => {
            json!([{ "view": "p1", "page": "index.html", "readable": true, "shown": true, "window": title }])
        }
        None => json!([]),
    };
    Ok(json!({ "views": views }).into())
}

fn web_read(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    view(args)?;
    let mut asked = json!({
        "menus": false,
        "max_nodes": index(args, "max_nodes").unwrap_or(300).clamp(1, 1000),
    });
    for key in ["query", "under"] {
        if !args[key].is_null() {
            asked[key] = args[key].clone();
        }
    }
    let mut reply = mcp.on_page("widgets", &asked, ACT)?;
    reply["view"] = json!("p1");
    reply["page"] = json!("index.html");
    reply["revision"] = mcp.on_page("revision", &json!({}), page::QUICK)?;
    Ok(reply.into())
}

fn web_set(mcp: &Arc<Mcp>, args: &Value, own: &Job) -> Result<Reply, Fail> {
    let commit = if args["enter"] == true {
        "enter"
    } else {
        "focus"
    };
    let asked = json!({ "ref": args["ref"], "value": args["value"], "commit": commit });
    widget_set(mcp, &asked, own)
}

fn web_scroll(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    Ok(mcp.on_page("scroll", args, page::QUICK)?.into())
}

fn web_wait(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    view(args)?;
    let text = args["text"].as_str();
    let what = args["for"]
        .as_str()
        .unwrap_or(if text.is_some() { "text" } else { "change" });
    if ["text", "no_text"].contains(&what) && text.is_none() {
        return Err(Fail::new(
            "invalid_argument",
            "text is needed for text and no_text",
        ));
    }
    let revision = || mcp.on_page("revision", &json!({}), page::QUICK);
    let since = match args["since"].as_str() {
        Some(since) => json!(since),
        None => revision()?,
    };
    let within = Duration::from_secs_f64(args["timeout_s"].as_f64().unwrap_or(10.0));
    let begun = Instant::now();
    loop {
        let holds = match what {
            "text" | "no_text" => {
                let asked = json!({ "query": text, "menus": false, "max_nodes": 1 });
                let found = mcp.on_page("widgets", &asked, ACT)?["nodes"] != 0;
                found == (what == "text")
            }
            "loaded" => mcp.on_page("state", &json!({}), page::QUICK)?["ready"] == true,
            _ => revision()? != since,
        };
        if holds || begun.elapsed() >= within {
            let waited = begun.elapsed().as_millis() as u64;
            let reply = json!({ "satisfied": holds, "waited_ms": waited, "revision": revision()? });
            return Ok(reply.into());
        }
        std::thread::sleep(Duration::from_millis(60));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picker_reads_this_computer_and_writes_one_folder() {
        let copy = crate::mcp::tests::copy();
        let code = |what: &str, given: &str| match picked(&copy.mcp, what, given, false) {
            Ok(_) => "ok".to_owned(),
            Err(fail) => fail.data["code"].as_str().unwrap().to_owned(),
        };
        let dir = tempfile::tempdir().unwrap();
        let model = dir.path().join("Cube.3mf");
        std::fs::write(&model, b"x").unwrap();
        let given = model.to_str().unwrap();
        // A project is read from a copy: what the app saves goes there.
        let taken = picked(&copy.mcp, "models", given, false).unwrap();
        assert!(taken.starts_with(copy.mcp.datadir.join("mcp").join("in")));
        assert_eq!(code("svg", given), "wrong_type");
        assert_eq!(code("bed_custom", given), "wrong_type");
        assert_eq!(code("models", "http://example.com/a.3mf"), "not_local");
        // What is written goes to mcp/out, wherever it is asked for.
        assert_eq!(code("project", given), "invalid_name");
        assert_eq!(code("project", "../x"), "invalid_name");
        let saved = picked(&copy.mcp, "gcode3mf", "plate 1", false).unwrap();
        assert!(saved.ends_with("mcp/out/plate 1.gcode.3mf"));
        assert_eq!(code("project", saved.to_str().unwrap()), "ok");
        assert_eq!(
            code("stl_folder", dir.path().to_str().unwrap()),
            "invalid_name"
        );
        let folder = picked(&copy.mcp, "stl_folder", "models", false).unwrap();
        assert!(folder.is_dir() && folder.ends_with("mcp/out/models"));
        assert_eq!(code("stl_folder", "models"), "ok");
        assert_eq!(code("stl_folder", ".."), "invalid_name");
        assert_eq!(code("folder", dir.path().to_str().unwrap()), "ok");
        assert_eq!(code("folder", "models"), "invalid_path");
    }

    #[test]
    fn every_picker_of_the_page_is_known() {
        let scripts = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/ui")).unwrap();
        let mut met = 0;
        for script in scripts.map(|file| file.unwrap().path()) {
            if script.extension().is_none_or(|ending| ending != "js") {
                continue;
            }
            let text = std::fs::read_to_string(&script).unwrap();
            for call in text.split("pick('").skip(1) {
                let what = call.split('\'').next().unwrap();
                met += 1;
                assert!(
                    !matches!(picks(what), Picks::Open([])),
                    "{what} in {}",
                    script.display()
                );
            }
        }
        assert!(met > 20, "{met}");
    }
}
