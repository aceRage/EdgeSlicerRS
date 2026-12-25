//! "Color Mixing Match" through the session: what is found, what becomes of
//! the model, its settings and the filaments, and one step back.

use std::{path::Path, sync::Arc};

use serde_json::{Value, json};

use edge_engine::PaintKind;

use super::super::Session;
use super::*;

const MACHINE: &str = "Snapmaker U1 (0.4 nozzle)";

fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    session
        .call(name, &args)
        .unwrap_or_else(|error| panic!("{name} {args}: {error}"))
}

/// Two copies of a model on presets of the U1, with filaments of these
/// colours; each copy an object, the first in filament 1, the second in the
/// last.
fn two_objects(session: &Arc<Session>, colours: &[&str]) -> u64 {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer/resources/handy_models/OrcaToleranceTest.stl");
    let id = ask(session, "project_open", json!({ "path": path }))["id"]
        .as_u64()
        .unwrap();
    let presets = ask(
        session,
        "presets",
        json!({ "vendor": "Snapmaker", "machine": MACHINE }),
    );
    ask(
        session,
        "project_set",
        json!({
            "project": id, "source": "presets", "vendor": "Snapmaker",
            "machine": MACHINE, "process": presets["processes"][0],
            "filaments": [presets["filaments"][0]], "initial": true,
        }),
    );
    for (at, colour) in colours.iter().enumerate() {
        let args = match at {
            0 => json!({ "project": id, "op": "colour", "filament": 1, "colour": colour }),
            _ => json!({ "project": id, "op": "add", "colour": colour }),
        };
        ask(session, "filament_edit", args);
    }
    ask(
        session,
        "scene_edit",
        json!({ "project": id, "op": "add", "path": path }),
    );
    {
        let mut state = lock(&session.state);
        let project = &mut state.projects[0];
        let mut model = project.file.as_ref().unwrap().model.clone();
        // The first has no filament of its own, and prints in filament 1.
        assert_eq!(model.objects()[0].filament(), None);
        let second = model.objects()[1].id();
        model.set_filament(None, second, colours.len()).unwrap();
        project.file = Some(Arc::new(File::of(model)));
    }
    id
}

/// Each object's filament, the filaments' colours and the mixes' texts.
fn held(session: &Arc<Session>) -> (Vec<Option<usize>>, Vec<String>, Vec<Row>) {
    let state = lock(&session.state);
    let model = &state.projects[0].file.as_ref().unwrap().model;
    (
        model
            .objects()
            .iter()
            .map(|object| object.filament())
            .collect(),
        model.filament_colours(),
        model.mixed().rows().to_vec(),
    )
}

/// "Manual": the third colour is nearly the first's and is printed in it, the
/// fourth is mixed of the first two; the filaments no longer needed go.
#[test]
fn the_colours_of_filaments_left_out_are_mixed_of_those_chosen() {
    let session = Arc::new(Session::new(None));
    let id = two_objects(&session, &["#00C3FF", "#FAE727", "#00C3FE", "#58C95A"]);
    {
        // The walls in the third filament, the fill in the fourth.
        let mut state = lock(&session.state);
        let over = &mut state.projects[0].choices.over;
        over.insert("wall_filament".into(), "3".into());
        over.insert("sparse_infill_filament".into(), "4".into());
    }
    let before = held(&session);
    let choice = json!({ "project": id, "mode": "manual", "filaments": [1, 2] });
    let told = ask(&session, "filament_match", choice.clone());
    let rows = told["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[2]["parts"], json!([[1, 100]]));
    let mixed = &rows[3]["parts"];
    assert_eq!((&mixed[0][0], &mixed[1][0]), (&json!(1), &json!(2)));
    let share = mixed[1][1].as_i64().unwrap() as i32;
    assert_eq!(held(&session), before, "asking changes nothing");

    let mut taken = choice;
    taken["op"] = json!("match");
    let done = ask(&session, "filament_edit", taken);
    assert_eq!(done["done"], "Color Mixing Match");
    let (objects, colours, rows) = held(&session);
    assert_eq!(objects, [None, Some(3)]);
    assert_eq!(colours, ["#00C3FF", "#FAE727"]);
    let [row] = &rows[..] else { panic!("{rows:?}") };
    assert_eq!((row.a, row.b, row.mix_b, row.page), (1, 2, share, 2));
    {
        let state = lock(&session.state);
        let choices = &state.projects[0].choices;
        assert_eq!(choices.over["wall_filament"], "1");
        assert_eq!(choices.over["sparse_infill_filament"], "3");
        assert_eq!(choices.filaments.len(), 2);
    }
    ask(&session, "undo", json!({ "project": id }));
    assert_eq!(held(&session), before);
}

/// The first filament left out: what printed in it prints in a mix of others,
/// which all go down by one.
#[test]
fn the_first_filament_can_be_left_out() {
    let session = Arc::new(Session::new(None));
    let id = two_objects(&session, &["#F2754E", "#00B5A2", "#F2DFC0", "#E8212E"]);
    // A triangle of the second object painted in filament 1, one in 3.
    let painted = |codes: Option<[(u32, &str); 2]>| {
        let mut state = lock(&session.state);
        let project = &mut state.projects[0];
        let mut model = project.file.as_ref().unwrap().model.clone();
        let object = &model.objects()[1];
        let (object, part) = (object.id(), object.shape().part_ids()[0]);
        if let Some(codes) = codes {
            let codes = codes.map(|(at, code)| (at, code.to_owned())).into();
            model
                .set_paint(None, object, PaintKind::Color, &[(part, codes)])
                .unwrap();
            project.file = Some(Arc::new(File::of(model.clone())));
        }
        model.objects()[1].shape().parts()[0].paint_codes(PaintKind::Color)
    };
    painted(Some([(0, "4"), (5, "0C")]));
    let args = json!({ "project": id, "op": "match", "mode": "manual", "filaments": [2, 3, 4] });
    ask(&session, "filament_edit", args);
    let (objects, colours, rows) = held(&session);
    assert_eq!(colours, ["#00B5A2", "#F2DFC0", "#E8212E"]);
    let [row] = &rows[..] else { panic!("{rows:?}") };
    assert_eq!((row.a, row.b), (2, 3));
    assert_eq!(objects, [Some(4), Some(3)]);
    assert_eq!(painted(None), [(0, "1C".to_owned()), (5, "8".to_owned())]);
}

/// Chosen in another order the numbers are still the project's.
#[test]
fn the_order_the_filaments_are_chosen_in_does_not_matter() {
    let session = Arc::new(Session::new(None));
    let id = two_objects(&session, &["#00C3FF", "#FAE727", "#F54399", "#58C95A"]);
    // The fourth looks just as the first two do half and half.
    let half = json!({ "project": id, "way": "ratio", "a": 1, "b": 2, "mix": 50 });
    let colour = ask(&session, "mix_preview", half)["colour"].clone();
    let own = json!({ "project": id, "op": "colour", "filament": 4, "colour": colour });
    ask(&session, "filament_edit", own);
    let with = |filaments: Value| {
        let args = json!({ "project": id, "mode": "manual", "filaments": filaments });
        ask(&session, "filament_match", args)["rows"][3].clone()
    };
    let (one, other) = (with(json!([1, 2, 3])), with(json!([3, 2, 1])));
    assert_eq!(one["parts"], json!([[1, 50], [2, 50]]));
    assert_eq!(other["parts"], json!([[2, 50], [1, 50]]));
    let refused = json!({ "project": id, "mode": "manual", "filaments": [2] });
    assert!(ask(&session, "filament_match", refused)["error"].is_string());
}

/// "Auto" on a printer the made-for-it filaments are for: the first four take
/// their colours and preset, shares stay among those that print well.
#[test]
fn auto_prints_with_the_four_made_to_be_mixed() {
    let session = Arc::new(Session::new(None));
    let id = two_objects(&session, &["#E03C28", "#3CA046"]);
    let offer = ask(
        &session,
        "filament_match",
        json!({ "project": id, "mode": "palette" }),
    );
    let palette = offer["palette"].as_array().unwrap();
    let four: Vec<&Value> = (offer["slots"].as_array().unwrap().iter())
        .map(|at| &palette[at.as_u64().unwrap() as usize])
        .collect();
    let colours: Vec<&Value> = four.iter().map(|one| &one["colour"]).collect();
    assert_eq!(
        json!(colours),
        json!(["#00C3FF", "#F54399", "#FAE727", "#F5F4F2"])
    );
    assert!(four.iter().all(|one| one["preset"].is_string()), "{four:?}");
    let preset = "Snapmaker PLA Full Spectrum @U1 0.4 nozzle";
    let before = held(&session);
    let args = json!({ "project": id, "mode": "auto", "colours": colours, "op": "match" });
    ask(&session, "filament_edit", args);
    let (objects, now, rows) = held(&session);
    assert_eq!(json!(now), json!(colours));
    assert_eq!(objects, [Some(5), Some(6)]);
    for row in &rows {
        let shares = if row.weights.is_empty() {
            vec![100 - row.mix_b, row.mix_b]
        } else {
            row.weights.clone()
        };
        assert!(
            shares.iter().all(|share| (15..=85).contains(share)),
            "{row:?}"
        );
    }
    {
        let state = lock(&session.state);
        let given = &state.projects[0].choices.filaments;
        assert_eq!(given.len(), 4);
        assert!(given.iter().all(|held| held == preset), "{given:?}");
    }
    ask(&session, "undo", json!({ "project": id }));
    assert_eq!(held(&session), before);
}
