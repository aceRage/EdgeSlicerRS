use super::*;

fn ask(session: &Session, name: &str, args: Value) -> Result<Value, String> {
    session.mobile_hub_json(name, &args)
}

#[test]
fn the_mobile_hub_is_off_until_the_person_turns_it_on() {
    let folder = tempfile::tempdir().unwrap();
    let session = || Session::with_settings(None, Some(folder.path().to_owned()));
    let first = session();
    first.mobile_hub.start();
    assert_eq!(ask(&first, "hub_asking", json!({})).unwrap()["open"], false);
    assert!(
        !folder.path().join("hub").exists(),
        "nothing is made before"
    );

    let state = ask(&first, "hub_state", json!({})).unwrap();
    assert_eq!(
        (&state["on"], &state["open"]),
        (&json!(false), &json!(false))
    );
    assert_eq!(
        (&state["link"], &state["code"]),
        (&Value::Null, &Value::Null)
    );

    let state = ask(&first, "hub_turn", json!({ "on": true })).unwrap();
    assert_eq!((&state["on"], &state["open"]), (&json!(true), &json!(true)));
    let link = state["link"].as_str().unwrap().to_owned();
    assert!(
        link.starts_with("http://127.0.0.1:"),
        "a test's hub is here alone"
    );
    assert!(state["code"].as_str().unwrap().starts_with("<svg "));
    assert_eq!(state["announced"], false);

    let state = ask(&first, "hub_new_link", json!({})).unwrap();
    assert_ne!(state["link"], json!(link));
    let gone = ask(&first, "hub_decide", json!({ "id": "x", "allow": true }));
    assert!(gone.unwrap_err().contains("not waiting any more"));
    drop(first);

    // Left on, the app opens it when it starts.
    let second = session();
    second.mobile_hub.start();
    assert_eq!(ask(&second, "hub_asking", json!({})).unwrap()["open"], true);
    let state = ask(&second, "hub_turn", json!({ "on": false })).unwrap();
    assert_eq!(
        (&state["open"], &state["link"]),
        (&json!(false), &Value::Null)
    );
}

#[test]
fn a_session_without_a_folder_has_no_mobile_hub() {
    let session = Session::with_settings(None, None);
    session.mobile_hub.start();
    assert!(ask(&session, "hub_turn", json!({ "on": true })).is_err());
}
