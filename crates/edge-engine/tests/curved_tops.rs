//! Curved tops through the whole pipeline: a gentle cap on a disc is laid
//! as layers that follow it, over a body lowered to make room; where the
//! head, the plate or the finished file does not allow it the top stays
//! flat, or there is no file, and the user is told why.

use std::sync::atomic::{AtomicUsize, Ordering};

use edge_config::Value;
use edge_engine::tops::limits::Accepted;
use edge_engine::{Chosen, Model, Overrides, Sliced, Unwatched, Warning};
use edge_mesh::Mesh;

const X1C: &str = "Bambu Lab X1 Carbon";

/// A disc 30 mm wide and `rim` mm thick with a cap `rise` mm high on it.
fn capped(rim: f64, rise: f64) -> Mesh {
    const ROUND: u32 = 96;
    let r = 15.0f64;
    let ball = (r * r + rise * rise) / (2.0 * rise);
    let mut rings = vec![(0.0, r)];
    rings.extend((0..=24).map(|step| {
        let at = r * (1.0 - f64::from(step) / 24.0).max(0.004);
        (rim + rise - ball + (ball * ball - at * at).sqrt(), at)
    }));
    let mut mesh = Mesh::default();
    for (z, r) in &rings {
        for i in 0..ROUND {
            let (sin, cos) = (f64::from(i) * std::f64::consts::TAU / f64::from(ROUND)).sin_cos();
            let p = [50.0 + r * cos, 50.0 + r * sin, *z];
            mesh.vertices.push(p.map(|c| c as f32));
        }
    }
    for ring in 0..rings.len() as u32 - 1 {
        for i in 0..ROUND {
            let (a, b) = (ring * ROUND + i, ring * ROUND + (i + 1) % ROUND);
            mesh.triangles.push([a, b, b + ROUND]);
            mesh.triangles.push([a, b + ROUND, a + ROUND]);
        }
    }
    let last = (rings.len() as u32 - 1) * ROUND;
    for i in 1..ROUND - 1 {
        mesh.triangles.push([0, i + 1, i]);
        mesh.triangles.push([last, last + i, last + i + 1]);
    }
    mesh
}

/// A gable roof, 24 by 30 mm: its ridge is 7 mm up, its eaves `fall` lower.
fn roof(fall: f64) -> Mesh {
    let mut mesh = Mesh::default();
    for y in [20.0f64, 50.0] {
        let end = [
            (20.0, 0.0),
            (44.0, 0.0),
            (44.0, 7.0 - fall),
            (32.0, 7.0),
            (20.0, 7.0 - fall),
        ];
        let end = end.map(|(x, z)| [x, y, z].map(|c| c as f32));
        mesh.vertices.extend(end);
    }
    for i in 1..4 {
        mesh.triangles.push([0, i, i + 1]);
        mesh.triangles.push([5, 5 + i + 1, 5 + i]);
    }
    for i in 0..5 {
        let j = (i + 1) % 5;
        mesh.triangles.push([i, 5 + i, 5 + j]);
        mesh.triangles.push([i, 5 + j, j]);
    }
    mesh
}

fn sliced(mesh: &Mesh, accepted: Accepted, changes: &[(&str, &str)]) -> Sliced {
    sliced_with(mesh, accepted, changes, &[])
}

/// The same with settings of the object's own.
fn sliced_with(
    mesh: &Mesh,
    accepted: Accepted,
    changes: &[(&str, &str)],
    own: &[(&str, &str)],
) -> Sliced {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "edge-curved-tops-{}-{}.stl",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&path, edge_mesh::stl::to_binary(mesh)).unwrap();
    let opened = Model::open(&path);
    std::fs::remove_file(&path).unwrap();
    let mut model = opened.unwrap();
    let own: Vec<_> = (own.iter())
        .map(|(key, value)| ((*key).to_owned(), Some((*value).to_owned())))
        .collect();
    let object = model.objects()[0].id();
    model.set_object_settings(None, object, &own).unwrap();
    let loaded = model.place(None).unwrap();
    let overrides = Overrides {
        curved_tops: accepted,
        ..Overrides::default()
    };
    let mut job = edge_engine::prepare(loaded, &Chosen::default(), &overrides).unwrap();
    let set = [("printer_model", X1C), ("curved_tops_enabled", "1")];
    for (key, value) in set.iter().chain(changes) {
        job.settings.insert(*key, Value::One((*value).to_owned()));
    }
    edge_engine::slice(job, &Unwatched).unwrap()
}

fn written(sliced: &Sliced) -> Result<edge_engine::Gcode, String> {
    sliced
        .gcode("1970-01-01 at 00:00:01 UTC")
        .map_err(|error| error.to_string())
}

/// What is said of the curved tops.
fn said(sliced: &Sliced) -> String {
    let notes = sliced
        .remarks
        .iter()
        .filter(|note| note.starts_with("Curved tops"));
    notes.map(String::as_str).collect::<Vec<_>>().join("\n")
}

/// The moves of the last layer: where each ends, and whether it lays.
fn last_layer(gcode: &edge_engine::Gcode) -> Vec<([f64; 3], bool)> {
    let text = String::from_utf8(gcode.text.clone()).unwrap();
    let start = text
        .rfind(";LAYER_CHANGE")
        .or_else(|| text.rfind("; CHANGE_LAYER"));
    let mut at = [f64::NAN; 3];
    let mut out = Vec::new();
    for line in text[start.unwrap()..].lines() {
        let mut words = line.split(';').next().unwrap().split_ascii_whitespace();
        if !matches!(words.next(), Some("G0" | "G1")) {
            continue;
        }
        let mut lays = false;
        for word in words {
            let value: f64 = word[1..].parse().unwrap();
            match word.as_bytes()[0] {
                b'X' => at[0] = value,
                b'Y' => at[1] = value,
                b'Z' => at[2] = value,
                b'E' => lays = value > 0.0,
                _ => {}
            }
        }
        out.push((at, lays));
    }
    out
}

#[test]
fn a_gentle_cap_is_laid_along_its_surface() {
    let mesh = capped(4.0, 1.2);
    let print = sliced(&mesh, Accepted::default(), &[]);
    let said = said(&print);
    assert!(
        said.contains("1 surface(s), 3 curved layers; rise 1.20 mm of 2.00 mm allowed"),
        "{said}"
    );
    let gcode = written(&print).unwrap();
    let moves = last_layer(&gcode);
    // Every line is that many layers under the surface, or fills up to
    // where the lowest of them is.
    let bed = sliced_middle(&moves);
    let ball = (15.0f64 * 15.0 + 1.2 * 1.2) / 2.4;
    let surface = |at: [f64; 3]| {
        let r = (at[0] - bed[0]).hypot(at[1] - bed[1]).min(15.0);
        5.2 - ball + (ball * ball - r * r).sqrt()
    };
    let laid: Vec<[f64; 3]> = (moves.windows(2))
        .filter(|pair| pair[1].1 && pair[0].0[..2] != pair[1].0[..2])
        .map(|pair| pair[1].0)
        .collect();
    assert!(laid.len() > 1000, "{}", laid.len());
    let mut on = [0usize; 3];
    for at in &laid {
        let under = (surface(*at) - at[2]) / 0.2;
        let layer = under.round();
        assert!(
            (under - layer).abs() < 0.15 && (0.0..=2.0).contains(&layer),
            "{at:?}: {under}"
        );
        on[layer as usize] += 1;
    }
    assert!(on.iter().all(|points| *points > 300), "{on:?}");
}

/// The middle of what is laid.
fn sliced_middle(moves: &[([f64; 3], bool)]) -> [f64; 2] {
    let laid = || moves.iter().filter(|(_, lays)| *lays).map(|(at, _)| at);
    [0, 1].map(|c| {
        let low = laid().map(|at| at[c]).fold(f64::INFINITY, f64::min);
        let high = laid().map(|at| at[c]).fold(f64::NEG_INFINITY, f64::max);
        0.5 * (low + high)
    })
}

/// No way over the curved layers is lower than their highest point.
#[test]
fn the_head_goes_over_the_surface_between_its_lines() {
    let gcode = written(&sliced(&capped(4.0, 1.2), Accepted::default(), &[])).unwrap();
    let moves = last_layer(&gcode);
    let first = moves.iter().position(|(_, lays)| *lays).unwrap();
    let highest = moves
        .iter()
        .filter(|m| m.1)
        .map(|(at, _)| at[2])
        .fold(0.0, f64::max);
    let mut across = 0;
    for pair in moves[first..].windows(2) {
        let ((from, _), (to, lays)) = (pair[0], pair[1]);
        let far = (to[0] - from[0]).hypot(to[1] - from[1]);
        if !lays && far > 3.0 {
            assert!(from[2] >= highest && to[2] >= highest, "{from:?} to {to:?}");
            across += 1;
        }
    }
    assert!(across >= 4, "{across}");
}

#[test]
fn a_head_no_curved_print_has_checked_has_to_be_accepted() {
    let mesh = capped(4.0, 1.2);
    let set = [("printer_model", "Snapmaker U1")];
    let flat = said(&sliced(&mesh, Accepted::default(), &set));
    assert!(
        flat.contains(
            "is printed with flat top layers because the print head data for Snapmaker U1"
        ),
        "{flat}"
    );
    let any = Accepted {
        any_head: true,
        ..Accepted::default()
    };
    let curved = said(&sliced(&mesh, any, &set));
    assert!(curved.contains("3 curved layers"), "{curved}");
    // A printer nothing is known of stays flat all the same.
    let any = Accepted {
        any_head: true,
        ..Accepted::default()
    };
    let unknown = said(&sliced(
        &mesh,
        any,
        &[("printer_model", "Somebody's Printer")],
    ));
    assert!(
        unknown.contains("EdgeSlicer has no print head clearance data for the printer model"),
        "{unknown}"
    );
}

/// A developer's settings in a project do nothing unless they are let act.
#[test]
fn overrides_a_project_carries_are_ignored() {
    let mesh = capped(4.0, 1.2);
    let set = [("curved_tops_dev_speed_cap", "25")];
    let ignored = said(&sliced(&mesh, Accepted::default(), &set));
    assert!(
        ignored.contains("curved moves at most 40 mm/s"),
        "{ignored}"
    );
    assert!(
        ignored.contains("were ignored (Developer mode is off)"),
        "{ignored}"
    );
    let developer = Accepted {
        developer: true,
        ..Accepted::default()
    };
    let print = sliced(&mesh, developer, &set);
    assert!(said(&print).contains("curved moves at most 25 mm/s"));
    let text = String::from_utf8(written(&print).unwrap().text).unwrap();
    assert!(text.contains(";CURVED_TOPS_DEV_OVERRIDES_START"));
}

/// The block's plastic is that of the cap it is laid for: what is flat
/// under it is taken away, not laid twice.
#[test]
fn the_flat_top_under_the_block_is_gone() {
    let mesh = capped(4.0, 1.2);
    let of = |on: &str| {
        let print = sliced(&mesh, Accepted::default(), &[("curved_tops_enabled", on)]);
        written(&print).unwrap().summary.filament_mm
    };
    let (curved, flat): (f64, f64) = (of("1"), of("0"));
    assert!((curved / flat - 1.0).abs() < 0.05, "{curved} beside {flat}");
}

/// CurvedTops.cpp `apply_curved_tops` reads the object's own config: what
/// the object sets counts as set for the plate, and it alone over that.
#[test]
fn an_object_has_its_top_curved_for_itself() {
    let mesh = capped(4.0, 1.2);
    let moves = |print: &Sliced| {
        let text = String::from_utf8(written(print).unwrap().text).unwrap();
        let moves = text.lines().filter(|line| line.starts_with('G'));
        moves.map(str::to_owned).collect::<Vec<_>>()
    };
    let how = [
        ("curved_tops_layers", "2"),
        ("curved_tops_max_angle", "12"),
        ("curved_tops_pattern", "concentric"),
    ];
    let plate = sliced(&mesh, Accepted::default(), &how);
    let off = [("curved_tops_enabled", "0")];
    let own: Vec<_> = [("curved_tops_enabled", "1")]
        .into_iter()
        .chain(how)
        .collect();
    let object = sliced_with(&mesh, Accepted::default(), &off, &own);
    assert!(said(&plate).contains("2 curved layers"), "{}", said(&plate));
    assert!(
        said(&object).contains("2 curved layers"),
        "{}",
        said(&object)
    );
    assert!(moves(&object) == moves(&plate));
    assert!(!object.gaps().iter().any(|gap| gap.contains("curved_tops")));

    let flat = sliced(&mesh, Accepted::default(), &off);
    let object = sliced_with(&mesh, Accepted::default(), &[], &off);
    assert_eq!(said(&object), "");
    assert!(moves(&object) == moves(&flat));
}

/// A file in which the head would go through what is printed is not given.
#[test]
fn a_file_the_head_would_not_clear_is_refused() {
    // The land of the nozzle is let through 10 degrees and more only as the
    // slope it follows; with a developer's wider angle it is not.
    let developer = Accepted {
        developer: true,
        ..Accepted::default()
    };
    let steep = [
        ("curved_tops_max_angle", "30"),
        ("curved_tops_dev_angle_ceiling", "40"),
        ("curved_tops_dev_land_tolerance", "1"),
        ("curved_tops_dev_head_lowest_part", "6"),
        ("curved_tops_dev_flank_margin", "0"),
    ];
    let mesh = capped(4.0, 3.6);
    let print = sliced(&mesh, developer.clone(), &steep);
    assert!(said(&print).contains("curved layers"), "{}", said(&print));
    let why = written(&print).map(|_| ()).unwrap_err();
    assert!(
        why.contains("moves would bring the print head into material"),
        "{why}"
    );
    assert!(why.contains("The G-code was not exported."), "{why}");
    // Unless that is what was asked for.
    let mut warned = steep.to_vec();
    warned.push(("curved_tops_dev_contact_warning_only", "1"));
    let gcode = written(&sliced(&mesh, developer, &warned)).unwrap();
    let told = gcode.warnings.iter().any(
        |warning| matches!(warning, Warning::Head(said) if said.starts_with("EXPECTED CONTACT")),
    );
    assert!(told, "{:?}", gcode.warnings);
}

/// On the ridge a layer may be cut that is no wider than a hair: nothing is
/// laid there, and the layer is none.
#[test]
fn a_ridge_leaves_no_layer_of_its_own() {
    // Roofs with a line right along the ridge: the gap between their walls.
    for (walls, fall) in [("1", 1.1), ("4", 1.6), ("5", 1.3)] {
        let print = sliced(
            &roof(fall),
            Accepted::default(),
            &[("curved_tops_layers", "1"), ("wall_loops", walls)],
        );
        assert!(said(&print).contains("1 curved layers"), "{}", said(&print));
        let text = String::from_utf8(written(&print).unwrap().text).unwrap();
        // Of the 35 layers the one under the ridge is not there.
        assert_eq!(text.matches("; CHANGE_LAYER").count(), 34, "{walls} walls");
    }
}

/// The same bytes however many threads make them.
#[test]
fn threads_do_not_show() {
    let mesh = capped(4.0, 1.2);
    let made = |threads: usize| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        pool.install(|| {
            let text = written(&sliced(&mesh, Accepted::default(), &[]))
                .unwrap()
                .text;
            let text = String::from_utf8(text).unwrap();
            // The part is named for the file it was read from.
            (text.lines())
                .filter(|line| !line.contains("edge-curved-tops-"))
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(made(1), made(4));
}
