//! Modifiers that do nothing, and objects that float, are said, in the
//! reference's words (PrintObjectSlice.cpp `PrintObject::slice`).

use std::path::Path;

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{
    Bed, Chosen, Idle, Model, NewPart, Overrides, PaintKind, PartKind, SettingChange, Transform,
    Unwatched, Warning,
};
use edge_mesh::{Mesh, primitives::cuboid};

const BED: Bed = Bed {
    min: [0.5, 1.0],
    max: [270.5, 271.0],
};

/// Two blocks of 12 x 12 x 2 mm, `Rest` and `Other`.
fn blocks() -> Model {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("block.stl");
    let mesh = Mesh::from_triangle_soup(cuboid([100.0, 100.0, 0.0], [112.0, 112.0, 2.0]));
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let more = Model::open(&path).unwrap();
    model.import(Some(&BED), &more, None).unwrap();
    for (at, name) in ["Rest", "Other"].into_iter().enumerate() {
        let id = model.objects()[at].id();
        model.rename(Some(&BED), id, name).unwrap();
    }
    model
}

/// Adds a modifier called `name` to the second object, `off` mm along x
/// from its middle, that sets `settings`.
fn modify(model: &mut Model, name: &str, off: f32, settings: &[(&str, &str)]) {
    let object = &model.objects()[1];
    let (low, high) = object.shape().parts()[0].mesh.bounds().unwrap();
    let id = object.id();
    let at = [
        (low[0] + high[0]) / 2.0 + off,
        (low[1] + high[1]) / 2.0,
        low[2],
    ];
    let mesh = cuboid(
        [at[0] - 2.0, at[1] - 2.0, at[2]],
        [at[0] + 2.0, at[1] + 2.0, at[2] + 1.0],
    );
    let part = NewPart {
        name: name.into(),
        kind: PartKind::Modifier,
        mesh: Mesh::from_triangle_soup(mesh),
        transform: Transform::translation([0.0; 3]),
    };
    let part = model.add_part(Some(&BED), id, part).unwrap();
    let given = settings.iter().find(|(key, _)| *key == "extruder");
    if let Some((_, filament)) = given {
        let filament = filament.parse().ok();
        (model.set_part_filament(Some(&BED), id, &[part], filament)).unwrap();
    }
    let changes: Vec<SettingChange> = (settings.iter())
        .filter(|(key, _)| *key != "extruder")
        .map(|(key, value)| ((*key).to_owned(), Some((*value).to_owned())))
        .collect();
    model
        .set_part_settings(Some(&BED), id, part, &changes)
        .unwrap();
}

/// Paints the second object whole in filament 2.
fn paint(model: &mut Model) {
    let object = &model.objects()[1];
    let (id, part) = (object.id(), object.shape().part_ids()[0]);
    let count = object.shape().parts()[0].mesh.triangles.len() as u32;
    let codes = (0..count).map(|at| (at, "8".to_owned())).collect();
    (model.set_paint(Some(&BED), id, PaintKind::Color, &[(part, codes)])).unwrap();
}

/// What is said of modifiers and of floating when `model` is sliced.
fn said(model: &Model, set: &str) -> Vec<Warning> {
    let profiles =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/EdgeSlicer/resources/profiles");
    let vendor = Vendor::open(&profiles, "Snapmaker").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let chosen = Chosen {
        machine: Some(preset(Kind::Machine, "Snapmaker U1 (0.4 nozzle)")),
        process: Some(preset(
            Kind::Process,
            "0.20mm Standard @Snapmaker U1 (0.4 nozzle)",
        )),
        filaments: vec![preset(Kind::Filament, "Generic PLA @U1 0.4 nozzle"); 2],
    };
    let overrides = Overrides {
        settings: Settings::from_json(set).unwrap(),
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).unwrap(), &chosen, &overrides).unwrap();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    (sliced.warnings.into_iter())
        .filter(|one| matches!(one, Warning::IdleModifiers { .. } | Warning::Floats { .. }))
        .collect()
}

fn idle(modifiers: &str, why: Idle) -> Warning {
    Warning::IdleModifiers {
        name: "Other".to_owned(),
        modifiers: modifiers.to_owned(),
        why,
    }
}

#[test]
fn a_modifier_that_changes_nothing_is_told_of() {
    let mut model = blocks();
    assert_eq!(said(&model, "{}"), []);
    modify(&mut model, "Works", 0.0, &[("wall_loops", "5")]);
    assert_eq!(said(&model, "{}"), []);
    // What the plate has already, however it came to have it.
    assert_eq!(
        said(&model, r#"{"wall_loops": "5"}"#),
        [idle("\"Works\"", Idle::NoSettings)]
    );
    modify(&mut model, "Empty", 1.0, &[]);
    modify(&mut model, "Bare", -1.0, &[]);
    let found = said(&model, "{}");
    assert_eq!(found, [idle("\"Empty\", \"Bare\"", Idle::NoSettings)]);
    assert_eq!(
        found[0].to_string(),
        "Modifier \"Empty\", \"Bare\" on \"Other\" changes no settings and has no effect."
    );
}

#[test]
fn a_modifier_beside_its_object_is_told_of() {
    let mut model = blocks();
    modify(&mut model, "Lost", 20.0, &[("wall_loops", "5")]);
    let found = said(&model, "{}");
    assert_eq!(found, [idle("\"Lost\"", Idle::Beside)]);
    assert_eq!(
        found[0].to_string(),
        "Modifier \"Lost\" does not overlap any part of \"Other\" and has no effect."
    );
}

#[test]
fn a_modifier_for_a_group_of_supports_is_not_idle() {
    let mut model = blocks();
    modify(&mut model, "Group", 0.0, &[("support_group", "A")]);
    assert_eq!(said(&model, "{}"), []);
}

#[test]
fn paint_over_a_modifiers_filament_is_told_of() {
    for (settings, why) in [
        (vec![("extruder", "1")], Some(Idle::SameFilament)),
        (vec![("extruder", "2")], Some(Idle::Painted)),
        (vec![("extruder", "2"), ("override_paint", "1")], None),
        (vec![("outer_wall_filament", "2")], Some(Idle::Painted)),
        // Neither its filament nor paint is why it does something.
        (vec![("extruder", "1"), ("wall_loops", "5")], None),
        (vec![("wall_loops", "5")], None),
        (vec![], Some(Idle::NoSettings)),
    ] {
        let mut model = blocks();
        paint(&mut model);
        modify(&mut model, "Colour", 0.0, &settings);
        let told: Vec<_> = why.map(|why| idle("\"Colour\"", why)).into_iter().collect();
        assert_eq!(said(&model, "{}"), told, "{settings:?}");
    }
    // Without the paint the first changes no settings, and the second does.
    for (filament, why) in [("1", Some(Idle::NoSettings)), ("2", None)] {
        let mut model = blocks();
        modify(&mut model, "Colour", 0.0, &[("extruder", filament)]);
        let told: Vec<_> = why.map(|why| idle("\"Colour\"", why)).into_iter().collect();
        assert_eq!(said(&model, "{}"), told, "{filament}");
    }
}

#[test]
fn an_object_that_floats_is_told_of_with_its_gap() {
    // From the bottom of the first layer that has anything of it.
    for (up, gap) in [(0.0, None), (0.04, None), (1.0, Some(1.05))] {
        let mut model = blocks();
        let id = model.objects()[1].id();
        model.set_auto_drop(Some(&BED), &[id], false).unwrap();
        let copy = &model.objects()[1].copies()[0];
        let lifted = copy
            .transform()
            .then(&Transform::translation([0.0, 0.0, up]));
        let to = [(copy.id(), lifted)];
        model.set_transforms(Some(&BED), &to).unwrap();
        let found = said(&model, r#"{"enable_support": "1"}"#);
        match gap {
            None => assert_eq!(found, [], "{up}"),
            Some(gap) => {
                let [Warning::Floats { name, gap: told }] = &found[..] else {
                    panic!("{found:?}")
                };
                assert_eq!(name, "Other");
                assert!((told - gap).abs() < 1e-6, "{told}");
                assert_eq!(
                    found[0].to_string(),
                    "Other floats 1.05 mm above the bed. It needs supports under it, or turn \
                     Auto-Drop on to put it on the bed."
                );
            }
        }
    }
}
