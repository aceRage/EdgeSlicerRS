use super::*;

/// The expected names are the reference's
/// (tests/libslic3r/test_cost_overrides.cpp).
#[test]
fn a_name_is_without_its_printer_and_nozzle() {
    for (preset, name) in [
        ("Bambu PLA Basic @BBL X1C", "Bambu PLA Basic"),
        ("Bambu PLA Basic @BBL A1 0.2 nozzle", "Bambu PLA Basic"),
        ("Generic PLA @System", "Generic PLA"),
        ("Afinia ABS+@HS", "Afinia ABS+"),
        ("Anker Generic ABS 0.2 nozzle", "Anker Generic ABS"),
        ("Some PETG (0.6 nozzle)", "Some PETG"),
        ("Some PETG 0.4mm nozzle", "Some PETG"),
        ("  My   PLA  ", "My PLA"),
        ("0.4 nozzle", "0.4 nozzle"),
        ("nozzle", "nozzle"),
        ("PLA\u{e9}nozzle", "PLA\u{e9}nozzle"),
    ] {
        assert_eq!(filament_name(preset), name, "{preset}");
    }
    assert_eq!(
        printer_name("Bambu Lab X1 Carbon 0.4 nozzle"),
        "Bambu Lab X1 Carbon"
    );
    assert_eq!(printer_name("My Voron (0.6 nozzle)"), "My Voron");
    assert_eq!(printer_name("Snapmaker U1"), "Snapmaker U1");
}

fn pla(preset: &str) -> Identity {
    Identity {
        preset: preset.into(),
        vendor: "Bambu Lab".into(),
        kind: "PLA".into(),
        name: "Bambu PLA Basic".into(),
        parent: None,
    }
}

fn u1() -> Identity {
    Identity {
        preset: "Snapmaker U1 (0.4 nozzle)".into(),
        vendor: "Snapmaker".into(),
        name: "Snapmaker U1".into(),
        ..Identity::default()
    }
}

#[test]
fn the_narrowest_applies_and_a_presets_own_price_is_over_the_wide_one() {
    let mut own = Own::default();
    let mut id = pla("Mine");
    let of = |own: &Own, id: &Identity| {
        let by = own.resolve(Of::Filaments, id, 25.0);
        (by.amount, by.source, by.shadowed)
    };
    assert_eq!(of(&own, &id), (25.0, Source::Preset, None));
    // However it is spelt.
    let spelt = Identity {
        vendor: " bambu  LAB".into(),
        kind: "pla".into(),
        name: "bambu pla basic".into(),
        ..Identity::default()
    };
    assert!(own.set(Of::Filaments, &spelt, false, Some(18.0)).unwrap());
    assert!(!own.set(Of::Filaments, &id, false, Some(18.0)).unwrap());
    assert_eq!(of(&own, &id), (18.0, Source::All, None));
    // As the preset it is made from says, or another.
    id.parent = Some(25.0);
    assert_eq!(of(&own, &id), (18.0, Source::All, None));
    id.parent = Some(30.0);
    assert_eq!(of(&own, &id), (25.0, Source::OwnPreset, Some(18.0)));
    // Free is a price.
    assert!(own.set(Of::Filaments, &id, true, Some(0.0)).unwrap());
    assert_eq!(of(&own, &id), (0.0, Source::PresetOnly, None));
    assert_eq!(of(&own, &pla("Another")), (18.0, Source::All, None));
    assert!(own.set(Of::Filaments, &id, true, None).unwrap());
    assert!(!own.set(Of::Filaments, &id, true, None).unwrap());
    assert_eq!(of(&own, &id).1, Source::OwnPreset);

    assert!(own.set(Of::Filaments, &id, false, Some(-1.0)).is_err());
    assert!(own.set(Of::Filaments, &id, false, Some(f64::NAN)).is_err());
    let nameless = Identity::default();
    assert!(own.set(Of::Filaments, &nameless, false, Some(1.0)).is_err());
}

#[test]
fn a_printer_without_a_rate_of_yours_goes_by_your_default() {
    let mut own = Own::default();
    let of = |own: &Own| {
        let by = own.resolve(Of::Machines, &u1(), 1.0);
        (by.amount, by.source)
    };
    own.set_default_rate(Some(2.0)).unwrap();
    assert_eq!(of(&own), (2.0, Source::Default));
    own.set(Of::Machines, &u1(), false, Some(3.0)).unwrap();
    assert_eq!(of(&own), (3.0, Source::All));
    own.set(Of::Machines, &u1(), false, None).unwrap();
    own.set_default_rate(None).unwrap();
    assert_eq!(of(&own), (1.0, Source::Preset));
    // The default is for printers alone.
    own.set_default_rate(Some(2.0)).unwrap();
    let by = own.resolve(Of::Filaments, &pla("Mine"), 25.0);
    assert_eq!(by.source, Source::Preset);
}

/// A file as the reference writes it, with what a later version might add.
const FILE: &str = r#"{
  "version": 4, "later": { "a": 1 },
  "filament": [
    { "scope": "family", "vendor": "Bambu Lab", "type": "PLA", "family": "Bambu PLA Basic", "price_per_kg": 20, "updated": 5, "note": "x" },
    { "scope": "family", "vendor": "bambu lab", "type": "pla", "family": "Bambu PLA Basic", "price_per_kg": 21 },
    { "scope": "preset", "preset": "Mine", "vendor": "", "type": "PLA", "family": "Mine", "price_per_kg": 0 },
    { "scope": "shop", "shop": "A", "price_per_kg": 9 },
    { "scope": "family", "family": "Bad", "price_per_kg": -4 }
  ],
  "machine": [{ "scope": "model", "vendor": "Snapmaker", "model": "Snapmaker U1", "rate_per_h": 1.5, "updated": 6 }],
  "machine_default": { "rate_per_h": 0.5, "updated": 7, "why": "y" },
  "pricing": { "fee_per_plate": 2, "tax": 19 }
}"#;

#[test]
fn a_file_comes_back_with_what_it_had_and_is_whole_after_a_failure() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("cost").join("filament_overrides.json");
    assert_eq!(Own::open(&path).unwrap(), Own::default());
    let own = Own::read(FILE.as_bytes()).unwrap();
    assert_eq!(own.for_all(Of::Filaments, &pla("")), Some(21.0));
    assert_eq!(own.for_preset(Of::Filaments, "Mine"), Some(0.0));
    assert_eq!(own.for_all(Of::Machines, &u1()), Some(1.5));
    own.save(&path).unwrap();
    assert_eq!(Own::open(&path).unwrap(), own);
    let json = own.json();
    assert_eq!(json["version"], 4);
    assert_eq!(json["later"], json!({ "a": 1 }));
    assert_eq!(json["machine_default"]["why"], "y");
    assert_eq!(json["pricing"]["tax"], 19);
    assert_eq!(json["filament"].as_array().unwrap().len(), 3);
    assert!(json["filament"][2]["shop"] == "A", "{json}");

    // One that cannot be read is said, and set aside before it is written.
    std::fs::write(&path, "{ not json").unwrap();
    assert!(Own::open(&path).is_err());
    own.save(&path).unwrap();
    let aside = folder
        .path()
        .join("cost/filament_overrides.json.unreadable");
    assert_eq!(std::fs::read_to_string(aside).unwrap(), "{ not json");
    assert_eq!(Own::open(&path).unwrap(), own);
}
