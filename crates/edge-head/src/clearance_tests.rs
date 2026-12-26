use super::*;

const NOTHING: OwnValues = OwnValues {
    protrusion: 0.0,
    max_angle: 0.0,
    nozzle_contact: 0.0,
    radius: 40.0,
};

/// A change that spoils a file, and what is then said of it.
type Wrong<'a> = (&'a dyn Fn(&mut Value), &'a str);

fn small() -> Value {
    serde_json::json!({
        "schema": SCHEMA, "id": "small", "printer_models": ["A", "B"],
        "nozzle": { "profile": [[0.0, 0.5], [1.0, 1.0], [2.0, 3.0]] },
        "boxes": [
            { "name": "block", "min": [-5, -5, 3], "max": [5, 5, 9], "estimated": true },
            { "name": "rod", "min": [0, -9, 20], "max": [0, 9, 30], "spans_x": true }
        ],
        "curved_tops": {
            "verified_printer_models": ["A"], "verified_rise_mm": 1.5,
            "verified_angle_deg": 12.0, "verified_on": "a day"
        }
    })
}

#[test]
fn every_shipped_file_is_read_and_is_the_references() {
    assert_eq!(SHIPPED.len(), FILES.len());
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer/resources/head_clearance");
    if let Ok(files) = std::fs::read_dir(dir) {
        let mut names = Vec::new();
        for file in files.flatten().map(|file| file.path()) {
            let name = file.file_stem().unwrap().to_string_lossy().into_owned();
            let ours = FILES.iter().find(|(of, _)| *of == name);
            let theirs = std::fs::read_to_string(&file).unwrap();
            assert!(ours.is_some_and(|ours| ours.1 == theirs), "{name}");
            names.push(name);
        }
        assert_eq!(names.len(), FILES.len());
    }
}

#[test]
fn a_printer_has_the_head_of_the_file_that_lists_it_or_none() {
    let of = |model: &str| Head::of(model, NOTHING);
    let x1 = of("Bambu Lab X1 Carbon").unwrap();
    assert_eq!((x1.id.as_str(), x1.lowest_part()), ("bambu-x1", 2.5));
    assert!(x1.verified_for("Bambu Lab X1 Carbon").is_some());
    // Of the same file, but nobody printed a curved top on it.
    assert!(
        of("Bambu Lab X1E")
            .unwrap()
            .verified_for("Bambu Lab X1E")
            .is_none()
    );
    let u1 = of("Snapmaker U1").unwrap();
    assert_eq!((u1.lowest_part(), &u1.verified), (4.0, &None));
    assert_eq!(of("Prusa CORE One"), None);
    assert_eq!(of(""), None);
}

#[test]
fn the_nozzles_underside_and_side_go_by_its_outline() {
    let head = Head::read(&small().to_string()).unwrap();
    let under = [0.0, 0.5, 0.75, -0.75, 2.0, 3.0].map(|r| head.underside(r));
    assert_eq!(under, [0.0, 0.0, 0.5, 0.5, 1.5, 2.0]);
    assert!(head.underside(3.1).is_infinite());
    // The point 2 mm up is 2.5 mm out; the one 1 mm up is steeper.
    assert!((head.flank_angle(0.1) - 2f64.atan2(2.5).to_degrees()).abs() < 1e-12);
    // Of what is no higher than the land nothing is asked.
    assert_eq!(head.flank_angle(2.0), 90.0);
}

#[test]
fn a_file_with_anything_wrong_in_it_is_refused() {
    let refused = |change: &dyn Fn(&mut Value)| {
        let mut json = small();
        change(&mut json);
        Head::read(&json.to_string()).unwrap_err()
    };
    let wrong: [Wrong<'_>; 15] = [
        (&(|j: &mut Value| j["schema"] = "v2".into()), "schema"),
        (&|j| j["id"] = "".into(), "missing id"),
        (
            &|j| j["printer_models"] = Value::Null,
            "missing printer_models",
        ),
        (&|j| j["nozzle"] = Value::Null, "missing nozzle"),
        (
            &|j| j["nozzle"]["profile"] = serde_json::json!([]),
            "non-empty",
        ),
        (
            &|j| j["nozzle"]["profile"][1] = serde_json::json!([1.0]),
            "entries",
        ),
        (
            &|j| j["nozzle"]["profile"][0] = serde_json::json!([0.1, 0.5]),
            "start at height 0",
        ),
        (
            &|j| j["nozzle"]["profile"][2] = serde_json::json!([1.0, 3.0]),
            "must increase",
        ),
        (
            &|j| j["nozzle"]["profile"][2] = serde_json::json!([2.0, 0.9]),
            "not decrease",
        ),
        (
            &|j| j["boxes"][0]["min"] = serde_json::json!([0, 0]),
            "needs min and max",
        ),
        (&|j| j["boxes"][0]["min"][2] = 0.into(), "tip plane"),
        (&|j| j["boxes"][0]["max"][0] = (-5).into(), "empty extent"),
        (&|j| j["boxes"][1]["max"][1] = (-9).into(), "empty extent"),
        (
            &|j| j["curved_tops"]["verified_rise_mm"] = 0.into(),
            "verified_rise_mm > 0",
        ),
        (
            &|j| j["curved_tops"]["verified_printer_models"][0] = "C".into(),
            "lists 'C'",
        ),
    ];
    for (change, why) in wrong {
        let said = refused(change);
        assert!(said.contains(why), "{said} / {why}");
    }
    assert_eq!(Head::read("[]").unwrap_err(), "not a JSON object");
}

#[test]
fn the_users_own_value_counts_before_an_estimate_and_ends_what_was_verified() {
    let own = |protrusion: f64| OwnValues {
        protrusion,
        radius: 30.0,
        ..NOTHING
    };
    // Lower than every part of the file: a body of the user's own is added.
    let low = Head::of("Bambu Lab X1 Carbon", own(2.0)).unwrap();
    assert_eq!((low.lowest_part(), low.parts.len()), (2.0, 6));
    assert_eq!(
        (low.parts[0].max, low.parts[0].estimated),
        ([30.0, 30.0, 102.0], false)
    );
    assert_eq!((low.verified.as_ref(), low.calibrated), (None, false));
    // Higher than estimates: those go up to it, with their own height.
    let high = Head::of("Bambu Lab X1 Carbon", own(6.0)).unwrap();
    assert_eq!((high.lowest_part(), high.parts.len()), (6.0, 5));
    assert_eq!((high.parts[0].min[2], high.parts[0].max[2]), (6.0, 27.5));
    // Nothing known of the printer: a common nozzle under the body.
    let none = Head::of("Some printer", own(3.0)).unwrap();
    assert_eq!((none.lowest_part(), none.nozzle_radius()), (3.0, 3.5));
    assert!(none.is_of("Some printer") && none.own.is_some());
}
