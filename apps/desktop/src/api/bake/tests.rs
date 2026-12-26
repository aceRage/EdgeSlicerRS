use super::*;

fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    session
        .call(name, &args)
        .unwrap_or_else(|error| panic!("{name} {args}: {error}"))
}

/// A post 6 mm square and 50 mm high, opened as a project: fins go to two
/// of its sides.
fn post() -> (Arc<Session>, u64) {
    let [x, y, z] = [6.0, 6.0, 50.0];
    let corner = |at: usize| {
        [
            if at & 1 == 0 { 0.0 } else { x },
            if at & 2 == 0 { 0.0 } else { y },
            if at & 4 == 0 { 0.0 } else { z },
        ]
    };
    let sides = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [1, 3, 7, 5],
        [3, 2, 6, 7],
        [2, 0, 4, 6],
    ];
    let mut text = String::from("solid post\n");
    for [a, b, c, d] in sides {
        for corners in [[a, b, c], [a, c, d]] {
            text.push_str("facet normal 0 0 0\nouter loop\n");
            for [x, y, z] in corners.map(corner) {
                text.push_str(&format!("vertex {x} {y} {z}\n"));
            }
            text.push_str("endloop\nendfacet\n");
        }
    }
    text.push_str("endsolid post\n");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("post.stl");
    std::fs::write(&path, text).unwrap();
    let session = Arc::new(Session::new(None));
    ask(&session, "project_open", json!({ "path": path }));
    let object = ask(&session, "scene", json!({}))["objects"][0]["id"]
        .as_u64()
        .unwrap();
    (session, object)
}

fn set(session: &Arc<Session>, object: u64, key: &str, value: &str) {
    let args = json!({ "op": "item_set", "object": object, "key": key, "value": value });
    ask(session, "scene_edit", args);
}

#[test]
fn fins_become_a_part_and_one_undo_takes_it_back() {
    let (session, object) = post();
    let which = json!({ "object": object, "what": "fins" });
    assert_eq!(
        session.call("bake_start", &which).unwrap_err(),
        "Turn on the object's support fins, fin walls or brim fins before baking them."
    );
    set(&session, object, "support_fins", "auto");
    let about = ask(&session, "bake_start", which.clone());
    assert_eq!(about["mode"], "Auto");
    assert_eq!(
        [
            &about["fins"],
            &about["walls"],
            &about["brim"],
            &about["as_part"]
        ],
        [true, false, false, true]
    );
    assert!((about["gap"].as_f64().unwrap()) > 0.0);
    let answer = ask(&session, "bake", which.clone());
    assert_eq!(answer["done"], "Bake fins");
    assert_eq!(answer["project"]["edit"]["undo"], "Bake fins");
    let said = answer["said"].as_str().unwrap();
    assert!(
        said.starts_with("Baked ") && said.contains(" tines of \""),
        "{said}"
    );
    assert!(said.contains("They are a part of the object, so their tines fuse into it."));
    assert!(
        said.contains("The object's live fins are now off."),
        "{said}"
    );
    let parts = answer["scene"]["objects"][0]["part_list"]
        .as_array()
        .unwrap();
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[1]["name"], "Fins");
    assert_eq!(parts[1]["id"], answer["part"]);
    let own = ask(&session, "item_settings", json!({ "object": object }));
    assert_eq!(own["set"]["support_fins"], "off");
    let undone = ask(&session, "undo", json!({}));
    let parts = undone["scene"]["objects"][0]["part_list"]
        .as_array()
        .unwrap();
    assert_eq!(parts.len(), 1);
    let own = ask(&session, "item_settings", json!({ "object": object }));
    assert_eq!(own["set"]["support_fins"], "auto");
}

#[test]
fn stabilizers_become_an_object_of_their_own() {
    let (session, object) = post();
    set(&session, object, "stabilizer_supports", "auto");
    let which = json!({ "object": object, "what": "stabilizers", "apart": true });
    let about = ask(&session, "bake_start", which.clone());
    assert_eq!(about["mode"], "Auto");
    let answer = ask(&session, "bake", which);
    let said = answer["said"].as_str().unwrap();
    assert!(
        said.contains("it does not follow moves of the part or arrange"),
        "{said}"
    );
    assert!(said.contains("The object's live side stabilizers are now off."));
    let objects = answer["scene"]["objects"].as_array().unwrap();
    assert_eq!(objects.len(), 2);
    let name = objects[1]["name"].as_str().unwrap();
    assert!(name.ends_with(" stabilizers"), "{name}");
    assert_eq!(answer["copies"].as_array().unwrap().len(), 1);
    // Nothing is left of what could be called off.
    assert_eq!(ask(&session, "bake_cancel", json!({})), json!({}));
}

#[test]
fn what_cannot_be_baked_changes_nothing() {
    let (session, object) = post();
    set(&session, object, "support_fins", "auto");
    set(&session, object, "raft_layers", "2");
    let before = ask(&session, "scene", json!({}))["objects"].clone();
    let which = json!({ "object": object, "what": "fins" });
    let why = session.call("bake", &which).unwrap_err();
    assert!(why.starts_with("Could not bake the fins of \""), "{why}");
    assert!(
        why.ends_with("objects printed on a raft are not supported."),
        "{why}"
    );
    assert_eq!(ask(&session, "scene", json!({}))["objects"], before);
}
