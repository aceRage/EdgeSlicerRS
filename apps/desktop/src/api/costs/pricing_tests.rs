use super::*;

/// 0.5 h at 20, 0.25 an object, 0.10 a part, 2 for setting up and 1.50 for
/// packaging (tests/libslic3r/test_cost_pricing.cpp `fees`).
fn fees() -> Map<String, Value> {
    let fees = json!({
        "assembly_hours": 0.5, "assembly_rate_per_h": 20.0, "fee_per_object": 0.25,
        "fee_per_part": 0.1, "fee_per_plate": 2.0, "packaging_per_plate": 1.5,
    });
    fees.as_object().unwrap().clone()
}

fn by(mut fields: Map<String, Value>, markup: Value) -> Pricing {
    fields.insert("markup".into(), markup);
    Pricing::read(&fields)
}

fn close(value: &Value, wanted: f64) {
    let value = value.as_f64().unwrap();
    assert!((value - wanted).abs() < 1e-9, "{value}, not {wanted}");
}

const COUNTS: Counts = Counts {
    objects: 3,
    parts: 7,
};

#[test]
fn every_fee_counts_what_it_says() {
    let none = priced(10.0, 5.0, COUNTS, &Pricing::default());
    close(&none["fees"], 0.0);
    close(&none["selling_price"], 15.0);
    let all = priced(10.0, 5.0, COUNTS, &Pricing::read(&fees()));
    for (line, wanted) in [
        ("assembly", 10.0),
        ("object_fees", 0.75),
        ("part_fees", 0.7),
        ("setup_fees", 2.0),
        ("packaging", 1.5),
        ("fees", 14.95),
        ("total_cost", 29.95),
        ("markup", 0.0),
        ("selling_price", 29.95),
    ] {
        close(&all[line], wanted);
    }
}

#[test]
fn a_markup_is_on_the_material_the_total_or_a_plate() {
    for (kind, basis, value, wanted) in [
        ("percent", "overall", 100.0, 29.95),
        ("percent", "overall", 35.0, 10.48),
        ("percent", "material", 35.0, 3.5),
        ("flat", "overall", 5.0, 5.0),
        ("flat", "material", 5.0, 5.0),
        ("percent", "overall", 0.0, 0.0),
    ] {
        let markup = json!({ "type": kind, "basis": basis, "value": value });
        let sold = priced(10.0, 5.0, COUNTS, &by(fees(), markup));
        close(&sold["markup"], wanted);
        close(&sold["selling_price"], 29.95 + wanted);
    }
}

#[test]
fn a_projects_own_are_over_the_usual_and_come_back_from_its_file() {
    let usual = Pricing::read(&fees());
    let own = Project::of(Some(
        r#"{"v":2,"fee_per_part":0,"markup":{"type":"flat","value":4},"later":[1],"fee_per_object":-3}"#,
    ));
    assert_eq!(own.json().len(), 2, "a fee below 0 is none");
    let applied = usual.with(&own).json();
    assert_eq!(applied["fee_per_part"], json!(0.0));
    assert_eq!(applied["fee_per_object"], json!(0.25));
    assert_eq!(applied["markup"]["type"], "flat");
    let text: Value = serde_json::from_str(&own.text()).unwrap();
    assert_eq!(text["later"], json!([1]));
    assert_eq!(text["v"], 1);
    assert_eq!(Project::of(Some(&own.text())), own);

    // Changed, one field at a time, and gone when none is left.
    let args = |value: Value| value.as_object().unwrap().clone();
    let less = own.changed(&args(json!({ "markup": null }))).unwrap();
    assert_eq!(less.json().len(), 1);
    let none = less
        .changed(&args(json!({ "fee_per_part": null })))
        .unwrap();
    assert_eq!(none.text(), "");
    for wrong in [
        json!({ "fee_per_part": -1 }),
        json!({ "fee_per_part": "1" }),
        json!({ "tax": 1 }),
        json!({ "markup": { "type": "half", "value": 1 } }),
    ] {
        assert!(own.changed(&args(wrong)).is_err());
    }
    for text in [None, Some(""), Some("[1]"), Some("{")] {
        assert_eq!(Project::of(text), Project::default());
    }
}
