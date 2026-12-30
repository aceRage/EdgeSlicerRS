//! The tools that need the page, against a page that only answers.

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use serde_json::{Value, json};

use super::copy;
use crate::mcp::{Fail, page::Page};

/// Notes what it is asked, and answers from a list by name.
#[derive(Default)]
struct Told {
    asked: Mutex<Vec<(String, Value)>>,
    answers: Mutex<Vec<(&'static str, Value)>>,
}

impl Told {
    fn answer(&self, name: &'static str, with: Value) {
        self.answers.lock().unwrap().insert(0, (name, with));
    }

    fn last(&self, name: &str) -> Value {
        let asked = self.asked.lock().unwrap();
        let last = asked.iter().rev().find(|(one, _)| one == name);
        last.map(|(_, args)| args.clone()).unwrap_or_default()
    }
}

impl Page for Told {
    fn ask(&self, name: &str, args: &Value, _: Duration) -> Result<Value, Fail> {
        self.asked
            .lock()
            .unwrap()
            .push((name.to_owned(), args.clone()));
        let answers = self.answers.lock().unwrap();
        let found = answers.iter().find(|(one, _)| *one == name);
        Ok(found.map(|(_, with)| with.clone()).unwrap_or_default())
    }

    fn window(&self) -> Value {
        json!({ "title": "x", "size": [1200, 800], "shown": false })
    }

    fn resize(&self, width: u32, height: u32) -> Result<(), Fail> {
        self.asked
            .lock()
            .unwrap()
            .push(("resize".into(), json!([width, height])));
        Ok(())
    }

    fn quit(&self) {}
}

fn with_page() -> (super::Copy, Arc<Told>) {
    let copy = copy();
    let page = Arc::new(Told::default());
    page.answer("dialogs", json!([]));
    copy.mcp.attach(page.clone());
    (copy, page)
}

#[test]
fn a_setting_no_command_changes_is_not_set_by_its_field() {
    let (copy, page) = with_page();
    page.answer("about", json!({ "option": "print_host" }));
    assert_eq!(
        copy.code("widget_set", json!({ "ref": "w3", "value": "x" })),
        "refused_key"
    );
    assert_eq!(page.last("set"), Value::Null);
    page.answer("about", json!({ "option": "wall_loops#2" }));
    page.answer("set", json!({ "changed": true }));
    let done = copy.done("widget_set", json!({ "ref": "w3", "value": 4 }));
    assert_eq!(done["changed"], true);
    assert_eq!(page.last("set")["value"], 4);
    copy.done(
        "web_set",
        json!({ "ref": "w3", "value": "4", "enter": true }),
    );
    assert_eq!(page.last("set")["commit"], "enter");
}

#[test]
fn a_dialog_is_answered_and_holds_up_changes() {
    let (copy, page) = with_page();
    page.answer("dialogs", json!([{ "id": 4, "title": "Save?" }]));
    assert_eq!(
        copy.code("view_set", json!({ "tab": "prepare" })),
        "dialog_open"
    );
    assert_eq!(
        copy.code("menu_choose", json!({ "path": "A" })),
        "dialog_open"
    );
    copy.done("dialog_answer", json!({ "button": "yes" }));
    assert_eq!(page.last("answer"), json!({ "button": "yes" }));
    assert_eq!(
        copy.code("dialog_answer", json!({ "path": "/x.stl" })),
        "no_picker"
    );
    assert_eq!(copy.code("dialog_answer", json!({})), "invalid_argument");
}

#[test]
fn a_file_picker_is_given_a_path() {
    let (copy, page) = with_page();
    let open = |what: &str, multiple: bool| {
        page.answer(
            "dialogs",
            json!([{ "id": 4, "title": "Open", "picker": { "what": what, "multiple": multiple } }]),
        );
        page.answer("answer", json!({ "answered": "path" }));
    };
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("a.stl");
    std::fs::write(&model, b"solid").unwrap();
    open("models", true);
    copy.done("dialog_answer", json!({ "paths": [model, model] }));
    assert_eq!(page.last("answer"), json!({ "path": [model, model] }));
    open("model", false);
    assert_eq!(
        copy.code("dialog_answer", json!({ "paths": [model] })),
        "invalid_argument"
    );
    copy.done("dialog_answer", json!({ "path": model }));
    assert_eq!(page.last("answer"), json!({ "path": model }));
    open("gcode", false);
    let done = copy.done("dialog_answer", json!({ "path": "plate" }));
    let saved = done["paths"][0].as_str().unwrap();
    assert!(
        std::path::Path::new(saved).ends_with("mcp/out/plate.gcode"),
        "{saved}"
    );
}

#[test]
fn a_view_is_set_when_there_is_one() {
    let (copy, page) = with_page();
    let code = |args: Value| copy.code("view_set", args);
    assert_eq!(code(json!({ "tab": "preview" })), "not_sliced");
    assert_eq!(code(json!({ "layer": 3 })), "not_sliced");
    assert_eq!(code(json!({ "tab": "assemble" })), "unsupported");
    assert_eq!(
        code(json!({ "layer": 3, "layer_z": 1 })),
        "invalid_argument"
    );
    assert_eq!(code(json!({ "zoom_at": [0.5, 0.5] })), "invalid_argument");
    page.answer("view", json!({ "tab": "prepare" }));
    let done = copy.done("view_set", json!({ "camera": "top", "zoom": 2 }));
    assert_eq!(done["tab"], "prepare");
    assert_eq!(page.last("view")["camera"], "top");
}

#[test]
fn a_picture_comes_beside_its_facts() {
    let (copy, page) = with_page();
    page.answer("picture", json!({ "width": 10, "png": "AAAA" }));
    let result = copy.ask(
        "tools/call",
        json!({ "name": "window_screenshot", "arguments": { "target": "w7", "max_dim": 300 } }),
    );
    let content = &result["result"]["content"];
    assert_eq!(
        content[1],
        json!({ "type": "image", "data": "AAAA", "mimeType": "image/png" })
    );
    assert!(!content[0]["text"].as_str().unwrap().contains("AAAA"));
    assert_eq!(page.last("picture"), json!({ "max_dim": 300, "ref": "w7" }));
}

#[test]
fn the_window_stays_where_it_is() {
    let (copy, page) = with_page();
    for refused in [
        json!({ "state": "maximized" }),
        json!({ "x": 0, "y": 0 }),
        json!({ "state": "closed" }),
    ] {
        assert_eq!(copy.code("window_set", refused), "unsupported");
    }
    copy.done("window_set", json!({ "width": 1000, "height": 700 }));
    assert_eq!(page.last("resize"), json!([1000, 700]));
    let windows = copy.done("window_list", json!({}));
    assert_eq!(windows["windows"][0]["width"], 1200);
    assert_eq!(windows["windows"][0]["shown"], false);
}

#[test]
fn what_needs_a_page_says_so_without_one() {
    let copy = copy();
    for (tool, args) in [
        ("widget_list", json!({})),
        ("canvas_state", json!({})),
        ("window_screenshot", json!({})),
        ("menu_list", json!({})),
    ] {
        assert_eq!(copy.code(tool, args), "not_shown", "{tool}");
    }
    assert_eq!(copy.done("web_list", json!({})), json!({ "views": [] }));
}

#[test]
fn a_page_is_waited_for() {
    let (copy, page) = with_page();
    page.answer("revision", json!("a.1"));
    let wait = |args: Value| copy.done("web_wait", args)["satisfied"].clone();
    assert_eq!(wait(json!({ "since": "a.0" })), true);
    assert_eq!(wait(json!({ "since": "a.1", "timeout_s": 0 })), false);
    page.answer("widgets", json!({ "nodes": 0 }));
    assert_eq!(wait(json!({ "for": "no_text", "text": "x" })), true);
    assert_eq!(wait(json!({ "text": "x", "timeout_s": 0 })), false);
    assert_eq!(
        copy.code("web_wait", json!({ "for": "text" })),
        "invalid_argument"
    );
    assert_eq!(
        copy.code("web_read", json!({ "view": "p2" })),
        "no_such_view"
    );
}
