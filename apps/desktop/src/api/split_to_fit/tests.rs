use super::{
    super::edit::tests::{boxes, choose_presets},
    *,
};

fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    session
        .call(name, &args)
        .unwrap_or_else(|error| panic!("{name} {args}: {error}"))
}

/// A bar too long for the U1's bed (270 x 270 mm), on it.
fn bar(session: &Arc<Session>, dir: &std::path::Path) -> Value {
    let path = boxes(&dir.join("bar.stl"), &[([0.0; 3], [400.0, 60.0, 60.0])]);
    let project = ask(session, "project_open", json!({ "path": path }))["id"].as_u64();
    choose_presets(session, project.unwrap());
    ask(session, "scene", json!({}))["placings"][0]["id"].clone()
}

fn plan(session: &Arc<Session>, copy: &Value, options: Value) -> Value {
    ask(
        session,
        "split_fit_plan",
        json!({ "copy": copy, "options": options }),
    )
}

fn len(value: &Value) -> usize {
    value.as_array().unwrap().len()
}

#[test]
fn a_plan_is_shown_changed_by_hand_and_carried_out_in_one_step() {
    let dir = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::new(None));
    let copy = bar(&session, dir.path());
    let options = ask(&session, "split_fit_options", json!({}))["options"].clone();
    let first = plan(&session, &copy, options.clone());
    assert_eq!(first["valid"], true);
    assert_eq!(first["counts"], json!([2, 1, 1]));
    assert_eq!(first["parts"], 2);
    assert_eq!(first["misfits"], 0);
    let sites = len(&first["sites"]);
    assert!(sites >= 2);
    assert!(len(&first["planes"][0]["cut"]) >= 4 * 6);
    assert!(len(&first["labels"]) > 0);
    assert_eq!(first["pieces"][0]["name"], "X1");
    assert_eq!(first["pieces"][0]["holes"], sites);

    // A dowel under the pointer, looked at along the bar, is found and
    // taken away; the plan before is no longer there to be asked.
    let site = &first["sites"][0];
    let mut from = point(&site["at"]).unwrap();
    from[0] -= 500.0;
    let along = json!({ "id": first["id"], "origin": from, "direction": [1.0, 0.0, 0.0] });
    assert_eq!(ask(&session, "split_fit_pick", along)["site"], 0);
    let mut by_hand = options.clone();
    by_hand["manual"] = json!([{
        "axis": 0, "index": 0, "plane_at": site["plane_at"], "at": site["at"], "add": false,
    }]);
    let less = plan(&session, &copy, by_hand.clone());
    assert_eq!(len(&less["sites"]), sites - 1);
    let gone = json!({ "id": first["id"], "origin": from, "direction": [1.0, 0.0, 0.0] });
    assert!(session.call("split_fit_pick", &gone).is_err());

    // A plane put by hand, and a part too long for it, said and marked.
    let start = first["bounds"][0][0].as_f64().unwrap();
    let mut moved = options.clone();
    moved["pinned"] = json!([{ "axis": 0, "index": 0, "at": start + 100.0 }]);
    let far = plan(&session, &copy, moved);
    assert_eq!(far["planes"][0]["pinned"], true);
    assert_eq!(far["misfits"], 1);
    let error = (far["warnings"].as_array().unwrap().iter())
        .find(|each| each["level"] == "error")
        .unwrap();
    assert_eq!(
        error["text"],
        "Part X2 (300.0 x 60.0 x 60.0 mm) does not fit the printer."
    );
    let marked = error["box"][0][0].as_f64().unwrap();
    assert!((marked - start - 100.0).abs() < 0.01, "{marked}");

    let last = plan(&session, &copy, by_hand);
    let applied = ask(
        &session,
        "split_fit_apply",
        json!({ "id": last["id"], "lay_flat": false }),
    );
    assert_eq!(applied["project"]["edit"]["undo"], "Split to Fit");
    assert_eq!(len(&applied["made"]), 2);
    let names: Vec<&str> = (applied["scene"]["objects"].as_array().unwrap().iter())
        .map(|object| object["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["bar.stl X1", "bar.stl X2", "bar.stl-Dowel 6x20"]);
    let note = applied["note"].as_str().unwrap();
    assert!(
        note.starts_with(&format!(
            "\"bar.stl\" was split into 2 parts. {} dowels to print were added.",
            sites - 1
        )),
        "{note}"
    );
    assert!(
        note.contains("Split to Fit arranged the result. parts: "),
        "{note}"
    );
    assert!(
        session
            .call("split_fit_apply", &json!({ "id": last["id"] }))
            .is_err()
    );

    // One step back, and the bar is there again, to be planned anew.
    ask(&session, "undo", json!({}));
    let scene = ask(&session, "scene", json!({}));
    assert_eq!(len(&scene["objects"]), 1);
    let again = plan(&session, &scene["placings"][0]["id"], options);
    assert_eq!(again["parts"], 2);
}

#[test]
fn a_plan_of_another_model_is_not_carried_out() {
    let dir = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::new(None));
    let copy = bar(&session, dir.path());
    let made = plan(&session, &copy, json!({}));
    ask(
        &session,
        "scene_edit",
        json!({ "op": "clone", "copies": [copy], "count": 1 }),
    );
    let error = session
        .call("split_fit_apply", &json!({ "id": made["id"] }))
        .unwrap_err();
    assert!(error.contains("the project changed meanwhile"), "{error}");
}

#[test]
fn what_was_asked_last_is_kept_but_for_what_starts_again() {
    let dir = tempfile::tempdir().unwrap();
    let kept = dir.path().join("data");
    let session = Arc::new(Session::with_settings(None, Some(kept.clone())));
    let copy = bar(&session, dir.path());
    let first = ask(&session, "split_fit_options", json!({}));
    assert_eq!(first["options"], first["defaults"]);
    assert_eq!(first["defaults"]["dowels"]["diameter"], 6.0);
    plan(
        &session,
        &copy,
        json!({
            "margin_xy": 500.0,
            "layout": "full",
            "adjust": false,
            "dowels": { "type": "pin", "most": 2, "tolerance": 0.15 },
            "labels": { "enabled": false },
        }),
    );
    let next = Arc::new(Session::with_settings(None, Some(kept)));
    let now = ask(&next, "split_fit_options", json!({}))["options"].clone();
    assert_eq!(now["margin_xy"], 100.0, "held to the field's limit");
    assert_eq!(now["layout"], "full");
    assert_eq!(now["dowels"]["type"], "pin");
    assert_eq!(now["dowels"]["most"], 2);
    assert_eq!(now["dowels"]["tolerance"], 0.15);
    assert_eq!(now["adjust"], true);
    assert_eq!(now["labels"]["enabled"], true);
}

#[test]
fn plates_are_read_as_ranges() {
    assert_eq!(range(&[1, 2, 3, 5]), "1-3, 5");
    assert_eq!(range(&[2]), "2");
    assert_eq!(range(&[1, 3, 4]), "1, 3-4");
}
