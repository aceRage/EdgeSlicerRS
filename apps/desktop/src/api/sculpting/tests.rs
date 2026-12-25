use std::{path::Path, sync::Arc};

use super::*;

const BARE: &str = "resources/handy_models/OrcaToleranceTest.stl";

fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    session
        .call(name, &args)
        .unwrap_or_else(|error| panic!("{name} {args}: {error}"))
}

struct Try {
    session: Arc<Session>,
    copy: u64,
    part: u64,
    /// A place over the part, and how high the part is there.
    at: [f64; 3],
}

/// An answer in bytes: its JSON and the stretches of triangles, each the
/// first and how many, with the marks of all.
struct Answer {
    is: Value,
    runs: Vec<[u32; 2]>,
    marks: Vec<u8>,
}

impl Try {
    fn new() -> Self {
        let model = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/EdgeSlicer")
            .join(BARE);
        let session = Arc::new(Session::new(None));
        ask(&session, "project_open", json!({ "path": model }));
        let scene = ask(&session, "scene", json!({}));
        let [low, high]: [[f64; 3]; 2] =
            serde_json::from_value(scene["placings"][0]["box"].clone()).unwrap();
        let from = [
            low[0] + (high[0] - low[0]) * 0.02,
            (low[1] + high[1]) / 2.0,
            500.0,
        ];
        let look = ask(
            &session,
            "sculpt_look",
            json!({ "origin": from, "direction": [0, 0, -1] }),
        );
        assert_eq!(look["is"], Value::Null);
        let hit = &look["hit"];
        Self {
            copy: hit["copy"].as_u64().unwrap(),
            part: hit["part"].as_u64().unwrap(),
            at: serde_json::from_value(hit["at"].clone()).unwrap(),
            session,
        }
    }

    /// How a brush is put to the part, straight down at the place.
    fn args(&self, more: Value) -> Value {
        let mut args = json!({
            "copy": self.copy, "part": self.part, "tool": "inflate", "radius": 4,
            "strength": 1, "soft": true, "keep": false, "clay": 0.12, "bed": true,
            "sharp": null, "rays": [self.ray(0.0)], "forward": [0, 0, -1], "turned": false,
        });
        for (key, value) in more.as_object().unwrap() {
            args[key] = value.clone();
        }
        args
    }

    fn ray(&self, on: f64) -> [f64; 6] {
        let [x, y, _] = self.at;
        [x + on, y, 500.0, 0.0, 0.0, -1.0]
    }

    fn bytes(&self, name: &str, args: Value) -> Result<Answer, String> {
        let bytes = self.session.call_bytes(name, &args)?;
        let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        let length = word(0) as usize;
        let is = serde_json::from_slice(&bytes[4..4 + length]).unwrap();
        let mut at = (4 + length).next_multiple_of(4);
        let (mut runs, mut marks) = (Vec::new(), Vec::new());
        while at < bytes.len() {
            let run = [word(at), word(at + 4)];
            at += 8;
            marks.extend((0..run[1] as usize).map(|t| bytes[at + 48 * t + 15]));
            at += 48 * run[1] as usize;
            runs.push(run);
        }
        assert_eq!(at, bytes.len());
        Ok(Answer { is, runs, marks })
    }

    fn look(&self, more: Value) -> Value {
        ask(&self.session, "sculpt_look", self.args(more))["is"].clone()
    }

    /// Cut until the brush has something to move.
    fn fine(&self) {
        for _ in 0..2 {
            let args = json!({ "copy": self.copy, "part": self.part });
            let done = ask(&self.session, "sculpt_subdivide", args);
            assert_eq!(done["done"], json!("Subdivide for sculpting"));
        }
    }
}

#[test]
fn a_stroke_is_one_step_of_the_history() {
    let tool = Try::new();
    let was = tool.look(json!({}));
    tool.fine();
    let is = tool.look(json!({}));
    assert_eq!(
        is["triangles"].as_u64().unwrap(),
        16 * was["triangles"].as_u64().unwrap()
    );
    let near = |look: &Value| look["edges"].as_f64().unwrap();
    assert!((near(&is) - near(&was) / 4.0).abs() < 1e-3);
    assert_eq!(is["masked"], json!(false));

    let radius = json!({ "radius": 20 });
    let press = tool
        .bytes("sculpt_press", tool.args(radius.clone()))
        .unwrap();
    assert_eq!(press.is["pressed"], json!(true));
    assert!(!press.runs.is_empty() && press.runs.is_sorted());
    let rays = json!({ "rays": [tool.ray(0.5), tool.ray(1.0)] });
    let draw = tool.bytes("sculpt_draw", tool.args(rays)).unwrap();
    assert!(!draw.runs.is_empty());
    assert!((draw.is["at"][0].as_f64().unwrap() - tool.at[0] - 1.0).abs() < 1e-6);
    let done = ask(&tool.session, "sculpt_keep", json!({}));
    assert_eq!(done["done"], json!("Sculpt"));
    let high = |tool: &Try| {
        let args = json!({ "origin": &tool.ray(0.0)[..3], "direction": [0, 0, -1] });
        ask(&tool.session, "sculpt_look", args)["hit"]["at"][2]
            .as_f64()
            .unwrap()
    };
    assert!(high(&tool) > tool.at[2] + 1.0, "{}", high(&tool));
    ask(&tool.session, "undo", json!({}));
    assert!((high(&tool) - tool.at[2]).abs() < 1e-4);
    // Nothing is let go of twice, and a stroke taken back leaves no step.
    assert_eq!(ask(&tool.session, "sculpt_keep", json!({})), Value::Null);
    tool.bytes("sculpt_press", tool.args(radius)).unwrap();
    assert!(
        !tool
            .bytes("sculpt_back", json!({}))
            .unwrap()
            .runs
            .is_empty()
    );
    assert_eq!(ask(&tool.session, "sculpt_keep", json!({})), Value::Null);
}

#[test]
fn what_is_held_is_marked() {
    let tool = Try::new();
    tool.fine();
    let bed = tool.bytes("sculpt_held", tool.args(json!({}))).unwrap();
    assert!(!bed.marks.is_empty() && bed.marks.iter().all(|mark| *mark == MARK_HELD));
    let free = json!({ "bed": false });
    let none = tool.bytes("sculpt_held", tool.args(free.clone())).unwrap();
    assert!(none.marks.is_empty());
    let mask = json!({ "tool": "mask", "radius": 20, "soft": false, "bed": false });
    let press = tool.bytes("sculpt_press", tool.args(mask)).unwrap();
    assert!(press.marks.contains(&MARK_HELD) && press.marks.contains(&1));
    assert_eq!(ask(&tool.session, "sculpt_keep", json!({})), Value::Null);
    assert_eq!(tool.look(free.clone())["masked"], json!(true));
    ask(&tool.session, "sculpt_clear", tool.args(free.clone()));
    assert_eq!(tool.look(free)["masked"], json!(false));
}

#[test]
fn a_call_that_makes_no_sense_is_refused() {
    let tool = Try::new();
    for more in [
        json!({ "tool": "hammer" }),
        json!({ "radius": "wide" }),
        json!({ "rays": [] }),
        json!({ "rays": [[1, 2, 3]] }),
        json!({ "forward": [1] }),
        json!({ "copy": 999_999 }),
        json!({ "part": -1 }),
    ] {
        assert!(
            tool.bytes("sculpt_press", tool.args(more.clone())).is_err(),
            "{more}"
        );
    }
    let missed = tool.bytes(
        "sculpt_press",
        tool.args(json!({ "rays": [tool.ray(5000.0)] })),
    );
    assert_eq!(missed.unwrap().is["pressed"], json!(false));
    // Nothing is held: nothing to draw, to take back or to close.
    assert!(
        tool.bytes("sculpt_draw", tool.args(json!({})))
            .unwrap()
            .runs
            .is_empty()
    );
    assert!(
        tool.bytes("sculpt_back", json!({}))
            .unwrap()
            .runs
            .is_empty()
    );
    ask(&tool.session, "sculpt_close", json!({}));
    let gone = ask(
        &tool.session,
        "sculpt_look",
        tool.args(json!({ "part": 999_999 })),
    );
    assert_eq!(gone["is"], Value::Null);
}
