use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};
use zip::write::SimpleFileOptions;

use super::{CLEANS, DAYS, Session};

fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    session
        .call(name, &args)
        .unwrap_or_else(|error| panic!("{name} {args}: {error}"))
}

fn archive(path: &Path, files: &[(&str, &[u8])]) {
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, bytes) in files {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
}

fn block() -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("block.stl");
    crate::api::edit::tests::boxes(&path, &[([0.0; 3], [20.0; 3])]);
    std::fs::read(path).unwrap()
}

#[test]
fn an_archive_is_listed_and_the_files_chosen_of_it_are_opened() {
    let dir = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::with_settings(None, Some(data.path().to_owned())));
    let path = dir.path().join("things.zip");
    let block = block();
    let files: [(&str, &[u8]); 9] = [
        ("a/block.STL", &block),
        ("a/cup.obj", b"mtllib cup.mtl\n"),
        ("a/cup.mtl", b"newmtl red\n"),
        ("a/pictures/red.png", b"png"),
        ("b/other.png", b"png"),
        ("print.gcode", b"G1 X1\n"),
        ("more.zip", b""),
        ("__MACOSX/a/._block.STL", b"x"),
        ("../outside.stl", &block),
    ];
    archive(&path, &files);
    let list = ask(&session, "zip_list", json!({ "path": path }));
    assert_eq!(list["name"], "things.zip");
    let kinds: Vec<(&str, &str)> = (list["entries"].as_array().unwrap().iter())
        .map(|entry| {
            (
                entry["name"].as_str().unwrap(),
                entry["kind"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        kinds,
        [
            ("a/block.STL", "model"),
            ("a/cup.obj", "model"),
            ("a/cup.mtl", "unsupported"),
            ("a/pictures/red.png", "unsupported"),
            ("b/other.png", "unsupported"),
            ("print.gcode", "gcode"),
            ("more.zip", "nested"),
            ("../outside.stl", "unsupported"),
        ]
    );

    let take =
        |entries: &[usize]| session.call("zip_take", &json!({ "path": path, "entries": entries }));
    // The OBJ brings what it is coloured by.
    let taken = take(&[0, 1]).unwrap();
    let models: Vec<&Path> = (taken["models"].as_array().unwrap().iter())
        .map(|path| Path::new(path.as_str().unwrap()))
        .collect();
    assert_eq!(std::fs::read(models[0]).unwrap(), block);
    let folder = models[1].parent().unwrap();
    assert!(folder.join("cup.mtl").is_file() && folder.join("pictures/red.png").is_file());
    assert!(!folder.join("../b").exists());
    assert!(models[0].starts_with(data.path()));
    let gcode = take(&[5]).unwrap();
    assert!(gcode["gcode"].as_str().unwrap().ends_with("print.gcode"));

    // Not with a model, nor what cannot be chosen.
    for wrong in [&[0, 5][..], &[], &[6], &[8], &[99]] {
        assert!(take(wrong).is_err(), "{wrong:?}");
    }
    assert!(!data.path().join("outside.stl").exists());
}

#[test]
fn what_is_no_archive_or_grows_too_much_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::with_settings(None, Some(data.path().to_owned())));
    let path = dir.path().join("bomb.zip");
    std::fs::write(&path, "not a zip").unwrap();
    let error = session.call("zip_list", &json!({ "path": path }));
    assert!(error.unwrap_err().contains("bomb.zip"));

    archive(&path, &[("flat.stl", &vec![0; 8 << 20])]);
    let args = json!({ "path": path, "entries": [0] });
    assert!(session.call("zip_take", &args).is_err());
}

#[test]
fn a_project_out_of_an_archive_is_saved_elsewhere() {
    let dir = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::with_settings(None, Some(data.path().to_owned())));
    let project = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer/tests/mcbrim_test.3mf");
    let path = dir.path().join("project.zip");
    archive(&path, &[("arms.3mf", &std::fs::read(project).unwrap())]);
    let taken = ask(
        &session,
        "zip_take",
        json!({ "path": path, "entries": [0] }),
    );
    let opened = ask(
        &session,
        "project_open",
        json!({ "path": taken["models"][0] }),
    );
    let id = &opened["id"];
    assert_eq!(
        ask(&session, "project", json!({ "project": id }))["name"],
        "arms"
    );
    let save = ask(&session, "project_save", json!({ "project": id }));
    assert_eq!(save["ask"], "path", "{save}");
}

#[test]
fn old_folders_go_but_for_what_an_open_project_uses() {
    let dir = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::with_settings(None, Some(data.path().to_owned())));
    let path = dir.path().join("things.zip");
    archive(&path, &[("block.stl", &block())]);
    let take = || {
        let taken = ask(
            &session,
            "zip_take",
            json!({ "path": path, "entries": [0] }),
        );
        std::path::PathBuf::from(taken["models"][0].as_str().unwrap())
    };
    let age = |file: &Path, days: u64| {
        let then = SystemTime::now() - Duration::from_secs(days * 24 * 60 * 60 + 60);
        let folder = std::fs::File::open(file.parent().unwrap()).unwrap();
        folder.set_modified(then).unwrap();
    };
    let set = |key: &str, value: &str| {
        ask(
            &session,
            "preference_set",
            json!({ "key": key, "value": value }),
        );
    };
    let (used, old, young) = (take(), take(), take());
    ask(&session, "project_open", json!({ "path": used }));
    age(&used, 40);
    age(&old, 31);
    age(&young, 29);

    set(CLEANS, "false");
    ask(&session, "zip_clear", json!({}));
    assert!(old.exists());
    set(CLEANS, "true");
    ask(&session, "zip_clear", json!({}));
    assert!(used.exists() && !old.exists() && young.exists());
    // And after a ZIP is opened, by the days that are set.
    set(DAYS, "28");
    let fresh = take();
    assert!(used.exists() && !young.exists() && fresh.exists());
}
