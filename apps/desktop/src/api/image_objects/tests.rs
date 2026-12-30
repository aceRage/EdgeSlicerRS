use serde_json::{Value, json};

use super::*;

fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    session
        .call(name, &args)
        .unwrap_or_else(|error| panic!("{name} {args}: {error}"))
}

fn refusal(session: &Arc<Session>, name: &str, args: Value) -> String {
    session.call(name, &args).unwrap_err()
}

/// A picture of 200 by 100 points, clear around a red rounded shape with a
/// blue square in it, as a page sends one.
fn sent() -> String {
    let (w, h) = (200usize, 100usize);
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let to = |cx: f64, cy: f64| (x as f64 - cx).hypot(y as f64 - cy);
            let red = to(55.0, 50.0).min(to(145.0, 50.0)) < 40.0
                || ((55..145).contains(&x) && (10..90).contains(&y));
            let blue = (80..120).contains(&x) && (30..70).contains(&y);
            let colour = match (blue, red) {
                (true, _) => [20, 40, 220, 255],
                (_, true) => [220, 30, 30, 255],
                _ => continue,
            };
            rgba[(y * w + x) * 4..][..4].copy_from_slice(&colour);
        }
    }
    let png = Picture::new(w, h, rgba).unwrap().png().unwrap();
    format!("data:image/png;base64,{}", crate::hosts::base64(&png))
}

fn session() -> Arc<Session> {
    let session = Arc::new(Session::new(None));
    ask(&session, "project_new", json!({}));
    session
}

fn opened(session: &Arc<Session>) -> (u64, Value) {
    let answer = ask(
        session,
        "image_object_open",
        json!({ "data": sent(), "name": "Pill.final.png" }),
    );
    assert_eq!(answer["name"], "Pill.final");
    assert_eq!(answer["size"], json!([200, 100]));
    assert_eq!(answer["alpha"], true);
    (
        answer["picture"].as_u64().unwrap(),
        answer["settings"].clone(),
    )
}

/// The object an id stands for in the scene.
fn objects(session: &Arc<Session>) -> Vec<Value> {
    let scene = ask(session, "scene", json!({}));
    scene["objects"].as_array().cloned().unwrap_or_default()
}

fn near(found: &Value, wanted: f64, by: f64) {
    let found = found.as_f64().unwrap();
    assert!((found - wanted).abs() < by, "{found} for {wanted}");
}

#[test]
fn every_kind_is_drawn_with_its_sizes() {
    let session = session();
    let (picture, mut settings) = opened(&session);
    settings["size"] = json!(80.0);
    let roles = |answer: &Value| -> Vec<String> {
        (answer["layers"].as_array().unwrap().iter())
            .map(|layer| layer["role"].as_str().unwrap().to_owned())
            .collect()
    };
    let shown = |settings: &Value| {
        ask(
            &session,
            "image_object_preview",
            json!({ "picture": picture, "settings": settings }),
        )
    };
    let cutter = shown(&settings);
    near(&cutter["width"], 80.0, 0.05);
    near(&cutter["height"], 38.0, 1.5);
    assert_eq!(roles(&cutter), ["handle", "blade", "removed"]);
    assert_eq!(cutter["fits"], true);

    settings["type"] = json!(1);
    settings["picture_colors"] = json!(2);
    let a_box = shown(&settings);
    assert_eq!(a_box["cavity"], true);
    assert_eq!(a_box["picture"], true);
    assert_eq!(a_box["colours"].as_array().unwrap().len(), 2);
    assert_eq!(roles(&a_box)[0], "body");
    assert!(roles(&a_box).contains(&"picture".to_owned()));

    // A clicker its switch does not go in says how large it has to be.
    settings["type"] = json!(2);
    settings["size"] = json!(20.0);
    let small = shown(&settings);
    assert_eq!(small["fits"], false);
    let needs = small["needs"].as_f64().unwrap();
    assert!(needs > 20.0);
    settings["size"] = json!(needs);
    assert_eq!(shown(&settings)["fits"], true);

    // Nothing left of it is said, not a failure of the call.
    settings["min_feature"] = json!(10.0);
    settings["size"] = json!(10.0);
    let nothing = shown(&settings);
    assert!(!nothing["error"].as_str().unwrap().is_empty());
}

#[test]
fn a_box_goes_on_the_plate_in_one_step_and_is_changed_in_one() {
    let session = session();
    let (picture, mut settings) = opened(&session);
    settings["type"] = json!(1);
    settings["picture_colors"] = json!(2);
    settings["size"] = json!(60.0);
    let added = ask(
        &session,
        "image_object_make",
        json!({ "picture": picture, "settings": settings }),
    );
    assert_eq!(added["done"], "Image to object");
    assert_eq!(added["made"].as_array().unwrap().len(), 2);
    assert_eq!(added["scene"]["plates"].as_array().unwrap().len(), 1);
    let made = objects(&session);
    let names: Vec<_> = made.iter().map(|o| o["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Pill.final - Box", "Pill.final - Lid"]);
    assert!(made.iter().all(|object| object["image_recipe"] == true));
    // The lid has a part for each colour besides its own.
    assert_eq!(made[1]["part_list"].as_array().unwrap().len(), 3);

    // Changed: with the picture the project keeps, not the file's.
    let lid = made[1]["id"].as_u64().unwrap();
    let again = ask(&session, "image_object_open", json!({ "object": lid }));
    assert_eq!(again["name"], "Pill.final");
    assert_eq!(again["settings"]["type"], 1);
    near(&again["settings"]["size"], 60.0, 1e-9);
    let mut changed = again["settings"].clone();
    changed["type"] = json!(0);
    let edited = ask(
        &session,
        "image_object_make",
        json!({ "picture": again["picture"], "settings": changed, "object": lid }),
    );
    assert_eq!(edited["done"], "Edit image object");
    let now = objects(&session);
    assert_eq!(now.len(), 1, "both are replaced");
    assert_eq!(now[0]["name"], "Pill.final - Cookie cutter");

    ask(&session, "undo", json!({}));
    assert_eq!(objects(&session).len(), 2);
    ask(&session, "undo", json!({}));
    assert_eq!(objects(&session).len(), 0);
    ask(&session, "redo", json!({}));
    assert_eq!(objects(&session).len(), 2);
}

#[test]
fn a_clickers_test_pieces_are_no_image_objects() {
    let session = session();
    let (picture, settings) = opened(&session);
    ask(
        &session,
        "image_object_make",
        json!({ "picture": picture, "settings": settings, "fit_test": true }),
    );
    let made = objects(&session);
    assert_eq!(made.len(), 2);
    assert_eq!(made[0]["name"], "Clicker fit test - switch");
    assert_eq!(made[0]["image_recipe"], false);
    let id = made[0]["id"].clone();
    refusal(&session, "image_object_open", json!({ "object": id }));
}

#[test]
fn the_meshes_come_as_the_page_reads_them() {
    let session = session();
    let (picture, mut settings) = opened(&session);
    settings["type"] = json!(1);
    settings["picture_colors"] = json!(2);
    let bytes = session
        .call_bytes(
            "image_object_meshes",
            &json!({ "picture": picture, "settings": settings }),
        )
        .unwrap();
    let count = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    let mut at = 4;
    for _ in 0..count(0) {
        assert!(count(at + 12) > 0);
        at += 16 + count(at + 12) * 36;
    }
    // Base, lid and two colours in it, and nothing after them.
    assert_eq!((count(0), at), (4, bytes.len()));
}

#[test]
fn a_broken_or_foreign_file_is_refused_in_words() {
    let session = session();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("broken.png");
    std::fs::write(&path, b"\x89PNG\r\n\x1a\nnot a picture").unwrap();
    let said = refusal(&session, "image_object_open", json!({ "path": path }));
    assert!(said.contains("broken.png"), "{said}");
    let gone = dir.path().join("gone.png");
    let said = refusal(&session, "image_object_open", json!({ "path": gone }));
    assert_eq!(said, "The image file could not be read.");
    // One of a picture no longer held.
    let (picture, settings) = opened(&session);
    opened(&session);
    refusal(
        &session,
        "image_object_preview",
        json!({ "picture": picture, "settings": settings }),
    );
}

/// test_image_trace.cpp "Filaments for traced colours".
#[test]
fn colours_find_their_filaments() {
    let [red, blue, purple] = [[220, 20, 20], [20, 40, 220], [140, 30, 160]];
    let [blue_too, white] = [[22, 42, 218], [255, 255, 255]];
    let own = |colours: &[&str]| -> Vec<String> { colours.iter().map(|c| (*c).into()).collect() };

    let added = plan(
        &[red, blue, blue_too, purple],
        &own(&["#DA1616", "#20A020"]),
        "add",
    )
    .unwrap();
    assert_eq!(added.add, [hex(blue), hex(purple)]);
    assert_eq!(added.filaments, [1, 3, 3, 4]);
    assert!(added.recolour.is_empty());

    let project = own(&["#000000", &hex(blue)]);
    let replaced = plan(&[red, blue, purple, white], &project, "replace").unwrap();
    assert_eq!(replaced.filaments, [1, 2, 3, 4]);
    assert_eq!(replaced.recolour, [(1, hex(red))]);
    assert_eq!(replaced.add, [hex(purple), hex(white)]);

    let project = own(&["#FFFFFF", "#E01010", "#1030E0"]);
    let nearest = plan(&[red, blue, white], &project, "nearest").unwrap();
    assert_eq!(nearest.filaments, [2, 3, 1]);
    assert!(nearest.add.is_empty() && nearest.recolour.is_empty());
    assert_eq!(plan(&[red], &[], "nearest").unwrap().filaments, [0]);
}

#[test]
fn a_colours_part_is_found_in_any_language() {
    assert_eq!(level_named("Colour 3"), Some(2));
    assert_eq!(level_named("Farbe 8"), Some(7));
    assert_eq!(level_named("颜色 1"), Some(0));
    assert_eq!(level_named("Colour 9"), None);
    assert_eq!(level_named("Lid"), None);
}

/// What the dialog promises: every kind prints as it is added, and with
/// supports switched on nothing asks for one.
#[test]
fn every_kind_is_sliced_without_supports() {
    let machine = "Snapmaker U1 (0.4 nozzle)";
    let dir = tempfile::tempdir().unwrap();
    for kind in 0..3 {
        let session = session();
        let presets = ask(
            &session,
            "presets",
            json!({ "vendor": "Snapmaker", "machine": machine }),
        );
        ask(
            &session,
            "project_set",
            json!({
                "source": "presets", "vendor": "Snapmaker", "machine": machine,
                "process": presets["processes"][0],
                "filaments": [presets["filaments"][0]], "initial": true,
            }),
        );
        let (picture, mut settings) = opened(&session);
        settings["type"] = json!(kind);
        settings["size"] = json!(60.0);
        ask(
            &session,
            "image_object_make",
            json!({ "picture": picture, "settings": settings }),
        );
        ask(
            &session,
            "settings_set",
            json!({ "key": "enable_support", "value": "1" }),
        );
        ask(&session, "slice", json!({}));
        let status = loop {
            let status = ask(&session, "status", json!({}));
            if status["state"] != "slicing" {
                break status;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert_eq!(status["state"], "done", "{status}");
        let path = dir.path().join(format!("{kind}.gcode"));
        ask(&session, "export", json!({ "path": path }));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("; enable_support = 1"));
        assert!(!text.contains(";TYPE:Support"), "kind {kind}");
    }
}
