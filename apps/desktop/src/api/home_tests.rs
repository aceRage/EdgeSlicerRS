use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::{Looks, MOMENT, Seen, Session, folder_of, look_at, shown};

const PAINTED: &str = "../../reference/EdgeSlicer/tests/mcbrim_test.3mf";

fn session_in(dir: &Path) -> Arc<Session> {
    Arc::new(Session::with_settings(None, Some(dir.into())))
}

fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    session
        .call(name, &args)
        .unwrap_or_else(|error| panic!("{name} {args}: {error}"))
}

/// What is known of `paths` once every file has answered.
fn checked(session: &Arc<Session>, paths: &[&str]) -> Value {
    for _ in 0..200 {
        let answer = ask(session, "home_recent_check", json!({ "paths": paths }));
        if answer["waiting"].as_array().unwrap().is_empty() {
            return answer["files"].clone();
        }
    }
    panic!("the files did not answer");
}

fn listed(session: &Arc<Session>) -> Vec<String> {
    (ask(session, "home_recent", json!({}))["recent"]
        .as_array()
        .unwrap()
        .iter())
    .map(|one| one["path"].as_str().unwrap().to_owned())
    .collect()
}

/// `names` as recent projects, the last of them the latest.
fn recent(session: &Arc<Session>, paths: &[&Path]) {
    for path in paths {
        session.note_recent(path);
    }
}

#[test]
fn the_latest_comes_first_with_its_time_and_the_open_project_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let [one, two] = ["Gear box v2.3mf", "b.3mf"].map(|name| dir.path().join(name));
    std::fs::copy(PAINTED, &one).unwrap();
    std::fs::copy(PAINTED, &two).unwrap();
    {
        let session = session_in(&data);
        assert_eq!(
            ask(&session, "home_recent", json!({})),
            json!({ "recent": [] })
        );
        ask(&session, "project_open", json!({ "path": one }));
        ask(&session, "project_open", json!({ "path": two }));
        let id = ask(&session, "projects", json!({}))["active"].clone();
        let answer = ask(&session, "home_recent", json!({}));
        assert_eq!(listed(&session), [shown(&two), shown(&one)]);
        assert_eq!(answer["recent"][0]["project"], id);
        assert_eq!(answer["recent"][1]["name"], "Gear box v2");
        assert!(answer["recent"][1]["opened"].as_u64().unwrap() > 1_700_000_000);
    }
    // Kept for the next start, when neither is open any more; taken off the
    // list, its time goes too.
    let session = session_in(&data);
    let answer = ask(&session, "home_recent", json!({}));
    assert_eq!(listed(&session), [shown(&two), shown(&one)]);
    assert_eq!(answer["recent"][0]["project"], Value::Null);
    assert!(answer["recent"][0]["opened"].is_u64());
    ask(&session, "recent_remove", json!({ "path": one }));
    let kept = super::lock(&session.state).store.data.recent_opened.clone();
    assert_eq!(kept.keys().collect::<Vec<_>>(), [&shown(&two)]);
}

#[test]
fn files_say_what_they_are_and_which_are_gone_or_broken() {
    let dir = tempfile::tempdir().unwrap();
    let [good, gone, broken] =
        ["good.3mf", "gone.3mf", "broken.3mf"].map(|name| dir.path().join(name));
    std::fs::copy(PAINTED, &good).unwrap();
    std::fs::write(&gone, "x").unwrap();
    std::fs::write(&broken, "no package").unwrap();
    let session = session_in(&dir.path().join("data"));
    recent(&session, &[&good, &gone, &broken]);
    std::fs::remove_file(&gone).unwrap();
    // The menu has looked at them first: they are looked into all the same.
    let menu = ask(&session, "menu", json!({}));
    assert_eq!(menu["recent"][1]["missing"], true);
    assert_eq!(menu["recent"][2]["missing"], false);
    let paths = [&good, &gone, &broken].map(|path| shown(path));
    let files = checked(&session, &paths.each_ref().map(String::as_str));
    let says = &files[&paths[0]];
    assert_eq!(says["here"], true);
    assert_eq!(says["plates"].as_array().unwrap().len(), 3);
    assert_eq!(says["objects"], 16);
    assert!(!says["filaments"].as_array().unwrap().is_empty());
    assert!(says["printer"].is_string() && says["saved"].is_u64());
    assert_eq!(files[&paths[1]], json!({ "here": false, "saved": null }));
    assert_eq!(files[&paths[2]]["here"], true);
    assert_eq!(files[&paths[2]].get("plates"), None);
    // A file changed since is read again.
    std::fs::copy(PAINTED, &broken).unwrap();
    let files = checked(&session, &[&paths[2]]);
    assert_eq!(files[&paths[2]]["objects"], 16);
}

#[test]
fn only_files_of_the_list_are_looked_at_shown_or_found() {
    let dir = tempfile::tempdir().unwrap();
    let [kept, other] = ["kept.3mf", "other.3mf"].map(|name| dir.path().join(name));
    std::fs::copy(PAINTED, &kept).unwrap();
    std::fs::copy(PAINTED, &other).unwrap();
    let session = session_in(&dir.path().join("data"));
    recent(&session, &[&kept]);
    let (kept, other) = (shown(&kept), shown(&other));
    assert_eq!(checked(&session, &[&other]), json!({}));
    assert!(session.recent_file(&other).is_err());
    assert_eq!(session.recent_file(&kept).unwrap(), Path::new(&kept));
    let cover = |path: &str| session.call_bytes("home_cover", &json!({ "path": path }));
    assert!(cover(&other).unwrap_err().contains("recent"));
    // This one was never sliced: it has no pictures.
    assert!(cover(&kept).unwrap().is_empty() || cover(&kept).unwrap().starts_with(b"\x89PNG"));
    let find = json!({ "path": other, "to": kept });
    assert!(session.call("home_recent_find", &find).is_err());
}

#[test]
fn a_file_found_again_keeps_its_place_and_is_listed_once() {
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str| dir.path().join(name);
    for name in ["a.3mf", "b.3mf", "c.3mf", "moved.3mf", "c.stl"] {
        std::fs::write(at(name), "x").unwrap();
    }
    let session = session_in(&at("data"));
    recent(&session, &[&at("a.3mf"), &at("b.3mf"), &at("c.3mf")]);
    std::fs::remove_file(at("b.3mf")).unwrap();
    let find = |to: &str| {
        session.call(
            "home_recent_find",
            &json!({ "path": at("b.3mf"), "to": at(to) }),
        )
    };
    // Nothing that is not there, and no model for a project.
    assert!(find("nowhere.3mf").is_err() && find("c.stl").is_err());
    let answer = find("moved.3mf").unwrap();
    assert!(answer["recent"][1]["opened"].is_u64());
    let names = ["c.3mf", "moved.3mf", "a.3mf"].map(|name| shown(&at(name)));
    assert_eq!(listed(&session), names);
    // One that is in the list already is not there twice.
    std::fs::remove_file(at("moved.3mf")).unwrap();
    ask(
        &session,
        "home_recent_find",
        json!({ "path": at("moved.3mf"), "to": at("a.3mf") }),
    );
    assert_eq!(
        listed(&session),
        ["c.3mf", "a.3mf"].map(|name| shown(&at(name)))
    );
}

#[test]
fn a_drive_that_does_not_answer_holds_up_nothing_and_is_asked_once() {
    static ASKED: AtomicUsize = AtomicUsize::new(0);
    fn slow(path: &Path, before: Option<Seen>, says: bool) -> Seen {
        if path.starts_with("/share") {
            ASKED.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_secs(3));
        }
        look_at(path, before, says)
    }
    let looks = Arc::new(Looks::default());
    let here = tempfile::NamedTempFile::new().unwrap();
    let paths = ["/share/a.3mf".to_owned(), shown(here.path())];
    let begun = Instant::now();
    let seen = looks.look(&paths, true, MOMENT, slow);
    assert!(begun.elapsed() < Duration::from_secs(2));
    assert_eq!(seen[0], (None, true));
    assert!(seen[1].0.as_ref().unwrap().here);
    // Overdue: not waited for again, nor asked a second time.
    assert!(looks.overdue(&paths[0]) && !looks.overdue(&paths[1]));
    for _ in 0..5 {
        looks.look(&paths, true, MOMENT, slow);
    }
    assert_eq!(ASKED.load(Ordering::SeqCst), 1);
    // It answers in the end.
    for _ in 0..100 {
        if let (Some(seen), false) = &looks.look(&paths[..1], true, MOMENT, slow)[0] {
            assert!(!seen.here);
            assert_eq!(ASKED.load(Ordering::SeqCst), 1);
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("the answer was lost");
}

#[test]
fn a_folder_is_said_from_the_persons_own_on() {
    let home = Some(Path::new("/home/x"));
    for (path, said) in [
        ("/home/x/Prints/Parts/a.3mf", "Prints / Parts"),
        ("/home/x/a.3mf", "/home/x"),
        ("/media/stick/a.3mf", "/media/stick"),
    ] {
        assert_eq!(folder_of(Path::new(path), home), said);
    }
}
