use std::sync::Arc;

use super::*;

/// A project of one object: two solid parts, a modifier and a blocker.
struct Bench {
    session: Arc<Session>,
    project: Value,
    object: u64,
    parts: Vec<u64>,
    _dir: tempfile::TempDir,
}

impl Bench {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let session = Arc::new(Session::with_settings(None, Some(dir.path().to_owned())));
        let profiles = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/EdgeSlicer/resources/profiles");
        let ask = |name: &str, args: Value| session.call(name, &args).unwrap();
        ask("set_profiles", json!({ "dir": profiles }));
        let project = ask("project_new", json!({}))["id"].clone();
        let machine = "Snapmaker U1 (0.4 nozzle)";
        let presets = ask(
            "presets",
            json!({ "vendor": "Snapmaker", "machine": machine }),
        );
        let chosen = json!({
            "project": project, "source": "presets", "vendor": "Snapmaker",
            "machine": machine, "process": presets["processes"][0],
            "filaments": [presets["filaments"][0]], "initial": true,
        });
        ask("project_set", chosen);
        let made = ask(
            "scene_edit",
            json!({ "project": project, "op": "primitive_add", "shape": "Cube" }),
        );
        let object = made["scene"]["objects"][0]["id"].as_u64().unwrap();
        let mut bench = Self {
            session,
            project,
            object,
            parts: Vec::new(),
            _dir: dir,
        };
        for kind in ["part", "modifier", "support_blocker"] {
            bench.edit(json!({ "op": "part_add", "kind": kind, "shape": "Cube" }));
        }
        bench.parts = (bench.parts_shown().iter())
            .map(|part| part["id"].as_u64().unwrap())
            .collect();
        bench
    }

    fn call(&self, name: &str, mut args: Value) -> Result<Value, String> {
        args["project"] = self.project.clone();
        if args.get("object").is_none() {
            args["object"] = json!(self.object);
        }
        self.session.call(name, &args)
    }

    fn edit(&self, args: Value) -> Value {
        self.call("scene_edit", args).unwrap()
    }

    fn set(&self, parts: &[u64], to: &str, name: &str) -> Value {
        self.edit(json!({ "op": "support_group_set", "parts": parts, "to": to, "name": name }))
    }

    fn parts_shown(&self) -> Vec<Value> {
        let scene = self.call("scene", json!({})).unwrap();
        scene["objects"][0]["part_list"].as_array().unwrap().clone()
    }

    fn groups(&self) -> Value {
        let shown = self.parts_shown();
        shown.iter().map(|part| part["group"].clone()).collect()
    }

    fn window(&self) -> Value {
        self.call("support_groups", json!({})).unwrap()
    }

    /// A part's own settings, as its file has them.
    fn own(&self, part: usize) -> Own {
        let state = lock(&self.session.state);
        let file = state.projects[0].file.clone().unwrap();
        file.model.objects()[0].shape().parts()[part].settings()
    }

    fn has(&self, part: usize, key: &str) -> Option<String> {
        let own = self.own(part);
        own.into_iter()
            .find(|(held, _)| held == key)
            .map(|(_, value)| value)
    }

    fn process(&self, key: &str, value: &str) {
        let args = json!({ "key": key, "value": value, "answers": ["yes", "yes", "yes"] });
        self.call("process_set", args).unwrap();
    }
}

#[test]
fn parts_are_put_in_a_group_renamed_and_taken_out() {
    let bench = Bench::new();
    let [one, two, modifier, blocker] = bench.parts[..] else {
        panic!("four parts");
    };
    assert_eq!(bench.window()["rows"].as_array().unwrap().len(), 1);
    assert_eq!(bench.window()["rows"][0]["title"], "Object settings");
    assert_eq!(bench.window()["rows"][0]["cells"][0], "2 parts");

    // A new group starts from the object's settings; a blocker is of none.
    let made = bench.set(&[two, blocker], "new", "");
    assert_eq!(made["done"], "Support group assigned");
    assert_eq!(bench.groups(), json!([null, "Group", null, null]));
    assert_eq!(bench.own(1).len(), KEYS.len() + 1);
    bench.set(&[one], "new", "");
    assert_eq!(bench.groups(), json!(["Group 2", "Group", null, null]));

    // One that joins has the group's settings, and no others of supports.
    bench.edit(json!({
        "op": "item_set", "part": two, "key": "support_interface_top_layers", "value": "5",
    }));
    bench.set(&[one, modifier], "group", "Group");
    assert_eq!(bench.groups(), json!(["Group", "Group", "Group", null]));
    for part in 0..3 {
        let layers = bench.has(part, "support_interface_top_layers");
        assert_eq!(layers.as_deref(), Some("5"));
    }
    let window = bench.window();
    let row = &window["rows"][1];
    assert_eq!(row["cells"][0], "2 parts, 1 modifier");
    assert!(row["cells"][3].as_str().unwrap().starts_with("5 / "));
    assert_eq!(row["cells"][6], "-");
    let said = window["notices"].to_string();
    assert!(!said.contains("not on this machine"), "{said}");
    assert!(said.contains("has modifiers"), "{said}");

    // The label alone moves; one in use is refused; one step each.
    let rename = |to: &str| json!({ "op": "support_group_rename", "group": "Group", "name": to });
    assert_eq!(bench.edit(rename(" "))["done"], Value::Null);
    bench.edit(rename(" Tabs "));
    let said = bench.window()["notices"].to_string();
    assert!(said.contains("not on this machine"), "{said}");
    assert_eq!(bench.groups(), json!(["Tabs", "Tabs", "Tabs", null]));
    let layers = bench.has(0, "support_interface_top_layers");
    assert_eq!(layers.as_deref(), Some("5"));
    bench.call("undo", json!({})).unwrap();
    assert_eq!(bench.groups(), json!(["Group", "Group", "Group", null]));
    bench.set(&[one], "new", "");
    let taken = bench.call("scene_edit", rename("Group 2")).unwrap_err();
    assert_eq!(taken, "This object already has a group called \"Group 2\".");

    // Out of it: nothing of a group is left on the part.
    bench.set(&[one], "none", "");
    assert_eq!(bench.own(0), Own::new());
    bench.edit(json!({ "op": "support_group_delete", "group": "Group" }));
    assert_eq!(bench.groups(), json!([null, null, null, null]));
    assert_eq!(bench.own(1), Own::new());
}

/// "Change type": a modifier keeps its group, a blocker has none.
#[test]
fn a_part_that_becomes_a_helper_leaves_its_group() {
    let bench = Bench::new();
    let two = bench.parts[1];
    bench.set(&[two], "new", "");
    let turn = |kind: &str| {
        bench.edit(json!({ "op": "part_type", "parts": [two], "kind": kind }));
    };
    turn("modifier");
    assert_eq!(bench.groups().to_string().matches("Group").count(), 1);
    turn("support_blocker");
    turn("part");
    assert_eq!(bench.groups().to_string().matches("Group").count(), 0);
    let left = (0..4).any(|at| bench.has(at, "support_interface_filament").is_some());
    assert!(!left);
}

#[test]
fn a_group_is_of_the_support_set_of_its_name() {
    let bench = Bench::new();
    let [one, two, ..] = bench.parts[..] else {
        panic!("four parts");
    };
    bench.process("support_interface_top_layers", "4");
    bench
        .call("support_set_save", json!({ "name": "Easy" }))
        .unwrap();
    bench.process("support_interface_top_layers", "2");
    let change = |layers: &str, filament: &str, apply: bool| {
        let values = json!({ "support_interface_top_layers": layers });
        let args =
            json!({ "name": "Easy", "values": values, "filament": filament, "apply": apply });
        bench.call("support_set_change", args).unwrap()
    };
    // No group uses it yet.
    assert!(change("4", "same", true).get("applied").is_none());

    bench.set(&[two], "set", "Easy");
    assert_eq!(bench.groups(), json!([null, "Easy", null, null]));
    let layers = |part| bench.has(part, "support_interface_top_layers");
    assert_eq!(layers(1).as_deref(), Some("4"));
    let row = || bench.window()["rows"][1].clone();
    assert_eq!(row()["set"], true);
    assert_eq!(row()["cells"][6], "Easy");
    // What a group does not hold stays out of it.
    assert_eq!(bench.has(1, "support_type"), None);

    // The set edited: the group is no longer as it is, until it is given
    // the values again.
    assert!(change("6", "same", false).get("applied").is_none());
    assert_eq!(row()["cells"][6], "Easy (modified)");
    bench.edit(json!({ "op": "support_group_reapply", "group": "Easy" }));
    assert_eq!(layers(1).as_deref(), Some("6"));
    assert_eq!(row()["cells"][6], "Easy");

    // "Apply to Groups".
    bench.set(&[one], "group", "Easy");
    let said = change("7", "HIPS", true);
    assert_eq!(
        said["applied"],
        "Saved changes to \"Easy\" and applied them to the groups that use it."
    );
    let made = bench.edit(json!({ "op": "support_group_apply", "name": "Easy" }));
    assert_eq!(made["done"], "Support set applied to groups");
    assert_eq!(
        made["note"],
        "No HIPS filament is loaded; the support interface will use the current filament."
    );
    assert_eq!(layers(0).as_deref(), Some("7"));
    assert_eq!(layers(1).as_deref(), Some("7"));
    // A second group of the set has a name of its own.
    bench.set(&[one], "set", "Easy");
    assert_eq!(bench.groups(), json!(["Easy 2", "Easy", null, null]));
}

/// The keys are the reference's own list.
#[test]
fn the_keys_are_the_references() {
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer/src/libslic3r/PrintConfig.cpp");
    let text = std::fs::read_to_string(source).unwrap();
    let from = text.split("part_support_keys()\n{").nth(1).unwrap();
    let body = from.split("\n}").next().unwrap();
    let mut theirs: Vec<&str> = (body.lines())
        .filter_map(|line| line.split("//").next())
        .flat_map(|line| line.split('"').skip(1).step_by(2))
        .collect();
    let mut ours = KEYS.to_vec();
    theirs.sort_unstable();
    ours.sort_unstable();
    assert_eq!(ours, theirs);
}
