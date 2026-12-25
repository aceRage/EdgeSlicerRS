use std::sync::Arc;

use super::*;

/// A project of one cube of 20 x 20 x 40 mm and `more` others, with four
/// filaments.
struct Bench {
    session: Arc<Session>,
    project: Value,
    objects: Vec<u64>,
    _dir: tempfile::TempDir,
}

impl Bench {
    fn new(sizes: &[f64]) -> Self {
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
        let filament = &presets["filaments"][0];
        ask(
            "project_set",
            json!({
                "project": project, "source": "presets", "vendor": "Snapmaker",
                "machine": machine, "process": "0.20mm Standard @Snapmaker U1 (0.4 nozzle)",
                "filaments": [filament, filament, filament, filament], "initial": true,
            }),
        );
        let mut objects = Vec::new();
        for height in sizes {
            let made = ask(
                "scene_edit",
                json!({ "project": project, "op": "primitive_add", "shape": "Cube", "size": [20.0, 20.0, height] }),
            );
            let list = made["scene"]["objects"].as_array().unwrap();
            objects.push(list[list.len() - 1]["id"].as_u64().unwrap());
        }
        for _ in 1..4 {
            ask("filament_edit", json!({ "project": project, "op": "add" }));
        }
        Self {
            session,
            project,
            objects,
            _dir: dir,
        }
    }

    fn call(&self, name: &str, mut args: Value) -> Result<Value, String> {
        args["project"] = self.project.clone();
        if args.get("object").is_none() {
            args["object"] = json!(self.objects[0]);
        }
        self.session.call(name, &args)
    }

    fn edit(&self, args: Value) -> Value {
        self.call("scene_edit", args).unwrap()
    }

    fn ranges(&self, at: usize) -> Vec<Value> {
        let scene = self.call("scene", json!({})).unwrap();
        scene["objects"][at]["ranges"].as_array().unwrap().clone()
    }

    fn rows(&self) -> Value {
        self.call("color_patterns", json!({})).unwrap()
    }
}

fn input() -> Value {
    json!({
        "layers": false, "start": 2, "band": 5, "gap": 5, "gap_uses": 0, "gap_filament": 0,
        "sequence_gap": 5, "sequence_gap_uses": 0, "sequence_gap_filament": 0,
        "repeat": 1, "to_top": false, "snap": true, "sequence": [2, 3],
    })
}

#[test]
fn the_dialog_says_what_the_bands_are() {
    let bench = Bench::new(&[40.0, 16.0]);
    let ask = |change: fn(&mut Value)| {
        let mut input = input();
        change(&mut input);
        bench
            .call("color_pattern", json!({ "input": input }))
            .unwrap()
    };
    let shown = ask(|_| {});
    assert_eq!(shown["filaments"], 4);
    assert_eq!(shown["summary"], "2 bands (1 x 2 filaments)");
    // The first layer is 0.25 mm, so the layers end at 2.05 and not at 2.
    assert_eq!(shown["made"][1]["low"], 12.05);
    assert_eq!(shown["problem"], Value::Null);
    // 1 to 2 and back, 1 to 3 and back.
    let changes = shown["changes"].as_str().unwrap();
    assert!(
        changes.starts_with("Adds about 4 filament changes per object"),
        "{changes}"
    );
    // In layers: ten of 0.2 mm, off the object's own.
    let layers = ask(|input| {
        input["layers"] = json!(true);
        (input["start"], input["band"]) = (json!(10), json!(10));
    });
    assert_eq!(layers["made"][0]["high"], 4.05);
    let moved = ask(|input| input["start"] = json!(2.07));
    assert_eq!(
        moved["notes"][0],
        "The start snaps from 2.07 to 2.05 mm to fall on a layer boundary."
    );
    let cut = ask(|input| input["repeat"] = json!(3));
    assert_eq!(
        cut["summary"],
        "4 bands, last repeat cut off at the object top after filament 3 (of 6 planned bands) (3 x 2 filaments)"
    );
    for (change, said) in [
        (
            (|input| input["sequence"] = json!([5])) as fn(&mut Value),
            "Filament 5 is not in the project (4 filaments).",
        ),
        (
            |input| input["band"] = Value::Null,
            "The band height must be above zero.",
        ),
        (
            |input| input["repeat"] = Value::Null,
            "The repeat count must be at least 1.",
        ),
    ] {
        assert_eq!(ask(change)["problem"], said);
    }
}

#[test]
fn a_pattern_is_set_edited_and_taken_away_in_one_step_each() {
    let bench = Bench::new(&[40.0]);
    // One by hand in its way.
    bench.edit(json!({ "op": "range_add" }));
    bench.edit(json!({ "op": "range_set", "range": 0, "min_z": 3, "max_z": 4 }));
    let shown = bench
        .call("color_pattern", json!({ "input": input() }))
        .unwrap();
    assert_eq!(
        shown["clash"],
        "Overlaps existing height ranges: 3-4 mm. Applying replaces them."
    );
    let made = bench.edit(json!({ "op": "pattern_set", "input": input() }));
    assert_eq!(made["done"], "Color Pattern");
    let ranges = bench.ranges(0);
    assert_eq!(ranges.len(), 2);
    assert!(ranges.iter().all(|range| range["pattern"] == true));
    assert_eq!(ranges[0]["filament"], 2);
    assert_eq!(ranges[0]["layer_height"], "0.2");
    let row = &bench.rows()["objects"][0]["patterns"][0];
    assert_eq!(row["label"], "Color Pattern (filaments: 2, bands: 2)");
    assert_eq!((&row["id"], &row["well"]), (&json!(1), &json!(true)));

    // "Height range Modifier" beside it: one of its own, on the last band.
    bench.edit(json!({ "op": "range_add" }));
    let ranges = bench.ranges(0);
    assert_eq!((ranges.len(), &ranges[2]["min_z"]), (3, &json!(17.05)));
    assert_eq!(ranges[2]["pattern"], false);

    // A band changed by hand, and put back.
    bench.edit(json!({ "op": "range_filament", "range": 1, "filament": 4 }));
    let row = &bench.rows()["objects"][0]["patterns"][0];
    assert_eq!(
        row["label"],
        "Color Pattern (filaments: 2, bands: 2) - modified"
    );
    let shown = bench
        .call("color_pattern", json!({ "pattern": 1 }))
        .unwrap();
    assert_eq!(shown["input"]["band"], 5.0);
    let edits = shown["edits"].as_str().unwrap();
    assert!(
        edits.starts_with("Edited by hand: band 2 12.05-17.05 (filament 4 instead of 3)."),
        "{edits}"
    );
    let asked = json!({ "pattern": 1, "reset": true });
    assert_eq!(
        bench.call("color_pattern", asked).unwrap(),
        json!({ "problem": null, "ask": null })
    );
    let made = bench.edit(json!({ "op": "pattern_reset", "pattern": 1 }));
    assert_eq!(made["done"], "Reset Color Pattern bands");
    assert_eq!(bench.ranges(0)[1]["filament"], 3);
    let again = bench.edit(json!({ "op": "pattern_reset", "pattern": 1 }));
    assert_eq!(again["done"], Value::Null);

    // Another layer height: said when the project is opened, and made again.
    bench.edit(json!({ "op": "item_set", "key": "layer_height", "value": 0.16 }));
    let rows = bench.rows();
    assert!(
        rows["unfit"]
            .as_str()
            .unwrap()
            .contains("another layer height")
    );
    assert_eq!(rows["stale"].as_array().unwrap().len(), 1);
    bench.edit(json!({ "op": "pattern_reset", "pattern": 1 }));
    assert_eq!(bench.rows()["unfit"], Value::Null);
    assert_eq!(bench.ranges(0)[0]["layer_height"], "0.16");

    bench.edit(json!({ "op": "pattern_detach", "pattern": 1 }));
    assert_eq!(bench.ranges(0).len(), 3);
    assert!(
        bench
            .ranges(0)
            .iter()
            .all(|range| range["pattern"] == false)
    );
    bench.call("undo", json!({})).unwrap();
    assert_eq!(bench.rows()["objects"][0]["patterns"][0]["id"], 1);
    let made = bench.edit(json!({ "op": "pattern_remove", "pattern": 1 }));
    assert_eq!(made["done"], "Remove Color Pattern");
    assert_eq!(bench.ranges(0).len(), 1);
}

#[test]
fn several_objects_each_get_one_by_their_own_height() {
    let bench = Bench::new(&[40.0, 16.0, 1.0]);
    let others = json!(bench.objects[1..]);
    bench.edit(json!({ "op": "range_add", "object": bench.objects[1] }));
    bench.edit(json!({ "op": "range_set", "object": bench.objects[1], "range": 0, "max_z": 3 }));
    let args = json!({ "input": input(), "objects": others });
    let shown = bench.call("color_pattern", args).unwrap();
    assert_eq!(shown["notes"].as_array().unwrap().len(), 2);
    assert_eq!(shown["clash"], Value::Null);
    let ask = shown["ask"].as_str().unwrap();
    assert!(ask.ends_with(": 0-3 mm"), "{ask}");
    let made = bench.edit(json!({ "op": "pattern_set", "input": input(), "objects": others }));
    let note = made["note"].as_str().unwrap();
    assert!(
        note.starts_with("Not applied to: ") && note.ends_with("No band fits inside the object.")
    );
    assert_eq!(bench.ranges(0).len(), 2);
    let second = bench.ranges(1);
    assert_eq!((second.len(), &second[1]["max_z"]), (2, &json!(16.05)));
    assert_eq!(bench.ranges(2).len(), 0);
}
