use std::sync::Arc;

use super::*;

fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    session
        .call(name, &args)
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn refused(session: &Arc<Session>, name: &str, args: Value) -> String {
    session
        .call(name, &args)
        .expect_err("the call should be refused")
}

/// The file is the reference's to the letter (`dump(4)`), and what does
/// not belong in one is passed over.
#[test]
fn a_file_is_laid_out_as_the_references() {
    let set = Set {
        name: "Easy off".to_owned(),
        created: "2026-09-02T14:05:11Z".to_owned(),
        app_version: "2.4".to_owned(),
        interface_filament: "PETG".to_owned(),
        values: BTreeMap::from([("support_type".to_owned(), "tree(auto)".to_owned())]),
        ..Set::default()
    };
    let text = r#"{
    "app_version": "2.4",
    "created": "2026-09-02T14:05:11Z",
    "description": "",
    "interface_filament_type": "PETG",
    "name": "Easy off",
    "type": "support_set",
    "values": {
        "support_type": "tree(auto)"
    },
    "version": 1
}
"#;
    assert_eq!(set.text().unwrap(), text);
    assert_eq!(Set::of(text), Some(set));
    let odd =
        r#"{"name":"x","values":{"raft_layers":"3","support_style":"snug","support_angle":4}}"#;
    let read = Set::of(odd).unwrap();
    assert_eq!(read.interface_filament, SAME);
    assert_eq!(
        read.values.into_iter().collect::<Vec<_>>(),
        [("support_style".to_owned(), "snug".to_owned())]
    );
    for not_one in [
        "",
        "[]",
        r#"{"values":{}}"#,
        r#"{"name":"x","type":"process"}"#,
        r#"{"name":"x","version":2}"#,
    ] {
        assert_eq!(Set::of(not_one), None, "{not_one}");
    }
}

#[test]
fn a_files_name_is_safe_and_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let name = |name: &str| {
        let path = file_for(dir.path(), name);
        assert_eq!(path.parent(), Some(dir.path()));
        path.file_name().unwrap().to_str().unwrap().to_owned()
    };
    assert_eq!(name("Easy off 0.2"), "Easy off 0.2.json");
    assert_eq!(name("../../é/x"), ".._..____x.json");
    assert_eq!(name(".."), "support_set.json");
    assert_eq!(name("  "), "support_set.json");
    std::fs::write(dir.path().join("a.json"), "{}").unwrap();
    assert_eq!(name("a"), "a (2).json");
}

#[test]
fn a_filament_type_becomes_a_filament_of_the_project() {
    let settled = Settings::from_json(
        r#"{"filament_type":["PLA-CF","PLA","PVA","PETG"],"filament_soluble":["0","0","0","0"]}"#,
    )
    .unwrap();
    let slot = |kind: &str| interface_filament(kind, &settled).0;
    assert_eq!([slot("same"), slot(""), slot("pla")], [0, 0, 2]);
    assert_eq!(slot("soluble"), 3, "no soluble one: a PVA");
    let (none, warning) = interface_filament("ABS", &settled);
    assert_eq!(none, 0);
    assert_eq!(
        warning.unwrap(),
        "No ABS filament is loaded; the support interface will use the current filament."
    );
    let only = Settings::from_json(
        r#"{"filament_type":["PETG","PLA-CF"],"filament_soluble":["0","1"],"support_interface_filament":"2"}"#,
    )
    .unwrap();
    assert_eq!(interface_filament("PLA", &only).0, 2, "one of the family");
    assert_eq!(interface_filament("soluble", &only).0, 2);
    assert_eq!(type_of_interface(&only), SOLUBLE);
}

/// Every key is one the pages know, or the one they leave out.
#[test]
fn the_keys_are_the_pages() {
    let unknown: Vec<_> = KEYS.iter().filter(|key| option(key).is_none()).collect();
    assert_eq!(unknown, [&"support_interface_loop_pattern"]);
    assert!(KEYS.is_sorted());
}

#[test]
fn a_set_is_saved_applied_edited_and_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::with_settings(None, Some(dir.path().to_owned())));
    let profiles = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer/resources/profiles");
    ask(&session, "set_profiles", json!({ "dir": profiles }));
    let id = ask(&session, "project_new", json!({}))["id"].clone();
    let with = |more: Value| {
        let mut all = json!({ "project": id });
        for (key, value) in more.as_object().unwrap() {
            all[key] = value.clone();
        }
        all
    };
    let set = |key: &str, value: Value| {
        ask(
            &session,
            "process_set",
            with(json!({ "key": key, "value": value, "answers": ["yes", "yes", "yes"] })),
        )
    };
    set("enable_support", json!("1"));
    set("support_type", json!("normal(auto)"));
    set("support_threshold_angle", json!("41"));
    let saved = ask(
        &session,
        "support_set_save",
        with(json!({ "name": " Mine " })),
    );
    assert_eq!(saved["sets"], json!(["Mine"]));
    assert_eq!(saved["note"], "Saved \"Mine\".");
    let file = dir.path().join("user/default/support_set/Mine.json");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        text.contains(r#""support_threshold_angle": "41""#),
        "{text}"
    );
    assert!(
        text.contains(r#""interface_filament_type": "same""#),
        "{text}"
    );

    // Once more under that name: asked first.
    let again = with(json!({ "name": "Mine" }));
    let question = ask(&session, "support_set_save", again.clone());
    assert_eq!(
        question["question"]["text"],
        "A support set named \"Mine\" already exists. Replace it?"
    );

    // What is already so is said to be; else the values are put over the
    // preset.
    let same = ask(&session, "support_set_apply", again.clone());
    assert_eq!(
        same["note"],
        "\"Mine\" is already applied; nothing changed."
    );
    ask(&session, "process_set", with(json!({ "reset": true })));
    let applied = ask(&session, "support_set_apply", again.clone());
    assert_eq!(
        applied["note"],
        "Applied \"Mine\". The process preset now shows as modified."
    );
    let values = &applied["settings"]["set"];
    assert_eq!(values["support_threshold_angle"], "41");
    assert_eq!(values["enable_support"], "1");

    // The edit window writes the file and leaves the project alone.
    let window = ask(&session, "support_set", again.clone());
    assert_eq!(window["title"], "Edit Support Set - Mine");
    assert_eq!(window["values"]["support_threshold_angle"], "41");
    assert_eq!(window["filament"], "same");
    assert_eq!(window["filaments"][0]["label"], "Same as the part");
    let change = json!({
        "name": "Mine",
        "values": { "support_threshold_angle": "33" },
        "filament": "HIPS",
    });
    ask(&session, "support_set_change", with(change));
    let now = ask(&session, "process", with(json!({})));
    assert_eq!(now["set"]["support_threshold_angle"], "41");
    let applied = ask(&session, "support_set_apply", again.clone());
    assert_eq!(applied["warns"], true);
    assert_eq!(
        applied["note"],
        "No HIPS filament is loaded; the support interface will use the current filament."
    );
    assert_eq!(applied["settings"]["set"]["support_threshold_angle"], "33");
    let bad = json!({ "name": "Mine", "values": { "raft_layers": "2" } });
    refused(&session, "support_set_change", with(bad));
    let bad = json!({ "name": "Mine", "values": { "support_threshold_angle": "1000" } });
    refused(&session, "support_set_change", with(bad));

    let question = ask(&session, "support_set_delete", again.clone());
    assert_eq!(question["question"]["title"], "Delete support set");
    assert!(file.exists());
    let gone = with(json!({ "name": "Mine", "answers": ["yes"] }));
    let left = ask(&session, "support_set_delete", gone);
    assert_eq!(left["sets"], json!([]));
    assert!(!file.exists());
    assert_eq!(
        refused(&session, "support_set_apply", again),
        "There is no support set named \"Mine\"."
    );
}
