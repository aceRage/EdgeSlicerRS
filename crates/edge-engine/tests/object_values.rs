//! An object's own values in place of its filament's (`obj_*`, the
//! reference's `GCode/ObjectFilamentOverrides.cpp`).

use std::path::{Path, PathBuf};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Chosen, Model, Overrides, Unwatched};
use edge_mesh::{Mesh, primitives::cuboid};

fn reference(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(path)
}

/// Two blocks an object each, 40 mm apart, of which the right sets `own`:
/// the G-code of an X1 Carbon, and the notes and warnings.
fn sliced(own: &[(&str, &str)], set: &str) -> (String, Vec<String>) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("blocks.stl");
    let soup = [80.0, 140.0]
        .into_iter()
        .flat_map(|x: f32| cuboid([x, 100.0, 0.0], [x + 20.0, 120.0, 3.0]));
    let mesh = Mesh::from_triangle_soup(soup);
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.split_to_objects(None, object).unwrap();
    let right = model.objects()[1].id();
    let own: Vec<(String, Option<String>)> = (own.iter())
        .map(|(key, value)| ((*key).to_owned(), Some((*value).to_owned())))
        .collect();
    model.set_object_settings(None, right, &own).unwrap();

    let vendor = Vendor::open(&reference("resources/profiles"), "BBL").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let chosen = Chosen {
        machine: Some(preset(Kind::Machine, "Bambu Lab X1 Carbon 0.4 nozzle")),
        process: Some(preset(Kind::Process, "0.20mm Standard @BBL X1C")),
        filaments: vec![preset(Kind::Filament, "Bambu PLA Basic @BBL X1C")],
    };
    let mut settings = Settings::from_json(
        r#"{"enable_pressure_advance": ["1"], "pressure_advance": ["0.03"], "skirt_loops": "0",
            "brim_type": "no_brim", "wipe": ["0"], "enable_arc_fitting": "0"}"#,
    )
    .unwrap();
    settings.overlay(&Settings::from_json(set).unwrap());
    let overrides = Overrides {
        settings,
        profiles: Some(reference("resources/profiles")),
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).unwrap(), &chosen, &overrides).unwrap();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    let mut notes: Vec<String> = sliced.notes().cloned().collect();
    let gcode = sliced.gcode("2001-01-01 at 00:00:00").unwrap();
    notes.extend(gcode.warnings.iter().map(ToString::to_string));
    (String::from_utf8(gcode.text).unwrap(), notes)
}

/// A line a printer lays: which block it is in, its filament, and what is
/// in force there.
#[derive(Clone, Debug, PartialEq)]
struct Laid {
    /// Of the right object, as it lies.
    right: bool,
    layer: usize,
    fed: f64,
    speed: f64,
    fan: u32,
    advance: f64,
    /// How high the travel before went over the layer.
    lift: f64,
    /// How far the filament was pulled back before it.
    pulled: f64,
}

/// What is laid of the print with block `skipped` of each layer left out, as
/// a printer does that skips an object: its number among those met.
fn laid(text: &str, skipped: Option<usize>) -> Vec<Laid> {
    let mut out = Vec::new();
    let mut met: Vec<&str> = Vec::new();
    let mut inside: Option<usize> = None;
    let (mut x, mut z, mut top, mut feed) = (0.0, 0.0, 0.0_f64, 0.0);
    let (mut fan, mut advance, mut layer) = (0, 0.0, 0);
    let (mut pulled, mut most) = (0.0_f64, 0.0_f64);
    for line in text.lines() {
        if line.starts_with("; CHANGE_LAYER") {
            layer += 1;
        }
        if layer == 0 && !line.starts_with("M900 K") {
            continue;
        }
        if let Some(block) = line.strip_prefix("M624 ") {
            let at = met.iter().position(|had| *had == block);
            inside = Some(at.unwrap_or(met.len()));
            if at.is_none() {
                met.push(block);
            }
            continue;
        }
        if line.starts_with("M625") {
            inside = None;
            continue;
        }
        if inside.is_some() && inside == skipped {
            continue;
        }
        let word = |letter: char| -> Option<f64> {
            line.split(';').next()?.split(' ').skip(1).find_map(|word| {
                let rest = word.strip_prefix(letter)?;
                rest.parse().ok()
            })
        };
        if line.starts_with("M106 S") {
            fan = word('S').unwrap() as u32;
        } else if line.starts_with("M900 K") {
            advance = word('K').unwrap();
        } else if line.starts_with("G1 ") {
            feed = word('F').unwrap_or(feed);
            x = word('X').unwrap_or(x);
            z = word('Z').unwrap_or(z);
            top = top.max(z);
            let Some(fed) = word('E') else { continue };
            if word('X').is_none() && word('Y').is_none() {
                pulled -= fed;
                most = most.max(pulled);
                continue;
            }
            out.push(Laid {
                right: x > 120.0,
                layer,
                fed,
                speed: feed / 60.0,
                fan,
                advance,
                lift: top - z,
                pulled: most,
            });
            assert!(
                pulled.abs() < 2e-3,
                "laid with {pulled} mm pulled back: {line}"
            );
            (top, most) = (z, 0.0);
        }
    }
    out
}

const OWN: &[(&str, &str)] = &[
    ("obj_retraction_length", "2.5"),
    ("obj_z_hop", "1.2"),
    ("obj_z_hop_types", "Normal Lift"),
    ("obj_filament_max_volumetric_speed", "4"),
    ("obj_pressure_advance", "0.09"),
    ("obj_fan_min_speed", "20"),
    ("obj_fan_max_speed", "40"),
];

fn most(lines: &[Laid], right: bool, of: impl Fn(&Laid) -> f64) -> f64 {
    (lines.iter())
        .filter(|line| line.right == right)
        .map(of)
        .fold(0.0, f64::max)
}

#[test]
fn an_object_prints_with_its_own_values_and_the_other_with_the_filaments() {
    let (plain, _) = sliced(&[], "{}");
    let (text, notes) = sliced(OWN, "{}");
    assert!(!notes.iter().any(|note| note.contains("obj_")), "{notes:?}");
    let (before, now) = (laid(&plain, None), laid(&text, None));
    // The way to the right one pulls back and lifts by its values.
    assert!((most(&now, true, |line| line.pulled) - 2.5).abs() < 1e-3);
    // The way from it too; between the other's own lines, the filament's.
    let among = (now
        .windows(2)
        .filter(|pair| !pair[0].right && !pair[1].right))
    .map(|pair| pair[1].pulled)
    .fold(0.0, f64::max);
    assert!(among < 0.8 + 1e-3, "{among}");
    assert!((most(&now, true, |line| line.lift) - 1.2).abs() < 1e-3);
    assert!(most(&now, false, |line| line.lift) < 0.5);
    // Laid with its pressure advance, its fan and no faster than 4 mm³/s.
    for line in &now {
        assert_eq!(
            line.advance,
            if line.right { 0.09 } else { 0.03 },
            "{line:?}"
        );
        // Under the bridges over the infill: those have a fan of their own.
        if (3..10).contains(&line.layer) && line.right {
            assert!(line.fan <= 102, "{line:?}");
        }
    }
    // 4 mm³/s of the narrowest line, a little under 0.4 by 0.2 mm.
    assert!(most(&now, true, |line| line.speed) < 60.0);
    assert!(most(&before, true, |line| line.speed) > 100.0);
    // The same plastic in the same places, whoever's values it is laid by.
    let fed = |lines: &[Laid]| lines.iter().map(|line| line.fed).sum::<f64>();
    assert!((fed(&before) - fed(&now)).abs() < 0.02);
    let left = |lines: &[Laid]| -> Vec<(usize, u32)> {
        (lines.iter().filter(|line| !line.right))
            .map(|line| (line.layer, (line.fed * 1e4) as u32))
            .collect()
    };
    assert_eq!(left(&before), left(&now));
}

#[test]
fn a_skipped_object_takes_nothing_with_it_the_other_needs() {
    let (text, _) = sliced(OWN, "{}");
    let whole = laid(&text, None);
    for skipped in 0..2 {
        // `laid` checks that nothing is laid pulled back.
        let rest = laid(&text, Some(skipped));
        let right = rest[0].right;
        assert!(rest.iter().all(|line| line.right == right));
        let theirs = whole.iter().filter(|line| line.right == right);
        assert_eq!(theirs.clone().count(), rest.len());
        for (was, is) in theirs.zip(&rest) {
            assert_eq!(
                (was.fed, was.speed, was.fan, was.advance),
                (is.fed, is.speed, is.fan, is.advance),
                "{was:?}"
            );
        }
    }
}

#[test]
fn values_at_their_filaments_change_nothing() {
    let follows = [
        ("obj_retraction_length", "-1"),
        ("obj_z_hop_types", "follow"),
        ("obj_fan_max_speed", "-1"),
    ];
    let gcode = |own: &[(&str, &str)]| -> Vec<String> {
        (sliced(own, "{}").0.lines())
            .filter(|line| !line.starts_with(';'))
            .map(str::to_owned)
            .collect()
    };
    assert_eq!(gcode(&[]), gcode(&follows));
    // Nor do those for a filament that prints nothing of it.
    let another = [OWN, &[("obj_override_filament", "2")]].concat();
    let (text, _) = sliced(&another, "{}");
    let lines = laid(&text, None);
    assert!(lines.iter().all(|line| line.advance == 0.03));
}

#[test]
fn what_is_not_used_is_said() {
    let own = [
        ("obj_pressure_advance", "0.09"),
        ("obj_slow_down_min_speed", "15"),
    ];
    let (text, notes) = sliced(
        &own,
        r#"{"enable_pressure_advance": ["0"], "consistent_layer_time": "1"}"#,
    );
    assert!(!text.contains("\nM900 K0.09"));
    for part in ["pressure advance 0.09 is not used", "slowing down"] {
        assert!(
            notes.iter().any(|note| note.contains(part)),
            "{part}: {notes:?}"
        );
    }
}

/// ObjectFilamentOverrides.cpp `OBJECT_AUX_FAN_SHORT_VISIT_S`: an auxiliary
/// fan takes seconds to change speed.
#[test]
fn visits_too_short_for_an_auxiliary_fan_are_said() {
    let own = [("obj_additional_cooling_fan_speed", "30")];
    let thin = r#"{"wall_loops": "1", "sparse_infill_density": "0%", "top_shell_layers": "0",
        "bottom_shell_layers": "0", "slow_down_for_layer_cooling": ["0"]}"#;
    let said = |own: &[(&str, &str)], set: &str| {
        (sliced(own, set).1.iter()).any(|note| note.contains("fan for object visits of"))
    };
    assert!(said(&own, thin));
    // Nothing where the visits are long, or where the object is printed in
    // one go.
    assert!(!said(&own, "{}"));
    let by_object = thin.replace('{', r#"{"print_sequence": "by object", "#);
    assert!(!said(&own, &by_object));
    // Nor where the filament's own speed holds, or without such a fan.
    assert!(!said(&[("obj_fan_max_speed", "30")], thin));
    let without = thin.replace('{', r#"{"auxiliary_fan": "0", "#);
    assert!(!said(&own, &without));
}

/// A skirt round an object goes at the object's own `support_speed`
/// (GCode.cpp `generate_skirt`, after the object's settings are applied), and
/// the one beside it at the plate's.
#[test]
fn an_objects_own_skirt_goes_at_its_own_speed() {
    let set = r#"{"skirt_type": "perobject", "skirt_loops": "2", "skirt_height": "3",
        "skirt_speed": "0", "support_speed": "77", "slow_down_for_layer_cooling": ["0"]}"#;
    let speeds = |own: &[(&str, &str)]| -> Vec<String> {
        let (text, _) = sliced(own, set);
        (text.split("; FEATURE: Skirt").skip(1))
            .flat_map(|skirt| skirt.split("; FEATURE: ").next().unwrap().lines())
            .filter_map(|line| line.split(' ').find(|word| word.starts_with('F')))
            .filter(|speed| ["F1980", "F4620"].contains(speed))
            .map(str::to_owned)
            .collect()
    };
    let both = speeds(&[("support_speed", "33")]);
    let slow = both.iter().filter(|speed| *speed == "F1980").count();
    assert!(slow > 0 && slow * 2 == both.len(), "{both:?}");
    assert_eq!(speeds(&[]).len(), both.len());
    assert!(!speeds(&[]).contains(&"F1980".to_owned()));
}
