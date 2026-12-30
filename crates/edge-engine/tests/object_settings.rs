//! Every setting offered on an object changes that object, and that object
//! alone, or is said not to be followed. `object_settings.tsv` has what each is
//! tried beside and, last, those this shape has nothing for; that none is left
//! out of it, `regions.rs` holds.
//!
//! All of them take a minute on a Mac mini, so every run tries one in sixteen;
//! after a change to what objects set, `cargo test -p edge-engine --test
//! object_settings -- --ignored` tries every one.

use std::path::Path;

use edge_config::{Kind, Settings, Value, Vendor};
use edge_engine::{Bed, Chosen, Model, Overrides, Watcher, prepare, slice};
use edge_mesh::{Mesh, Transform, primitives};
use rayon::prelude::*;

struct Patient;

impl Watcher for Patient {}

/// The filaments of an object's parts: with them its place in the order of
/// the filaments changes, and with that how the other is come to.
const FILAMENTS: [&str; 3] = [
    "sparse_infill_filament",
    "solid_infill_filament",
    "wall_filament",
];

/// Settings that change nothing of this shape, of a region and of an object.
const NOISE: [(&str, &str); 2] = [
    ("fuzzy_skin_octaves", "7"),
    ("interlocking_beam_layer_count", "3"),
];

#[test]
fn a_setting_of_one_object_changes_that_object_alone() {
    tried(16);
}

#[test]
#[ignore = "a minute of slicing"]
fn every_setting_of_one_object_changes_that_object_alone() {
    tried(1);
}

/// Tries each setting of the table, or one in so many.
fn tried(one_in: usize) {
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
    // Two that are not quite alike, or they would be sliced as one.
    let dir = tempfile::tempdir().unwrap();
    let paths = [1.0f32, 1.01].map(|by| {
        let path = dir.path().join(format!("one{by}.stl"));
        std::fs::write(&path, edge_mesh::stl::to_binary(&shape(by))).unwrap();
        path
    });
    let mut model = Model::open(&paths[0]).unwrap();
    let second = Model::open_to_add(&paths[1]).unwrap();
    model.import(Some(&U1), &second, None).unwrap();
    let to: Vec<_> = ([-30.0, 30.0].iter().zip(model.objects()))
        .map(|(by, object)| {
            let copy = &object.copies()[0];
            // Turned, for what goes by the object's own directions.
            let (s, c) = 10.0f64.to_radians().sin_cos();
            let aside = Transform {
                rows: [[c, s, 0.0], [-s, c, 0.0], [0.0, 0.0, 1.0], [*by, 0.0, 0.0]],
            };
            (copy.id(), copy.world().then(&aside))
        })
        .collect();
    model.set_transforms(Some(&U1), &to).unwrap();
    let ground = [0, 1].map(|at| {
        let [low, high] = model.objects()[at].copies()[0].reach().unwrap();
        (
            [low[0] - 15.0, low[1] - 15.0],
            [high[0] + 15.0, high[1] + 15.0],
        )
    });
    let run = |plate: &[(&str, &str)], own: Option<(&str, &str)>| {
        let mut model = model.clone();
        let id = model.objects()[1].id();
        // What the object has besides, under the setting that is tried.
        let besides = plate.iter().filter_map(|(key, value)| {
            let key = key.strip_prefix("own:")?;
            Some((key.to_owned(), Some((*value).to_owned())))
        });
        let own: Vec<_> = besides
            .chain(own.map(|(key, value)| (key.to_owned(), Some(value.to_owned()))))
            .collect();
        if !own.is_empty() {
            model.set_object_settings(None, id, &own).unwrap();
        }
        let mut settings = Settings::default();
        // How long a layer takes changes the speeds of both.
        let off = Value::Many(vec!["0".into(); 2]);
        settings.insert("slow_down_for_layer_cooling", off);
        for (key, value) in plate.iter().filter(|(key, _)| !key.starts_with("own:")) {
            settings.insert(*key, Value::One((*value).into()));
        }
        let overrides = Overrides {
            settings,
            ..Overrides::default()
        };
        let job = prepare(model.place(None).unwrap(), &chosen, &overrides)?;
        let sliced = slice(job, &Patient)?;
        let text = String::from_utf8(sliced.gcode("2001-01-01 at 00:00:00")?.text).unwrap();
        let laid = ground.map(|(low, high)| laid(&text, low, high));
        // Every command, for what is no line: jerk, travel, temperatures.
        let mut commands: Vec<String> = (text.lines())
            .map(|line| line.split(';').next().unwrap().trim_end().to_owned())
            .filter(|line| !line.is_empty())
            .collect();
        commands.sort_unstable();
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>((laid, commands, sliced.gaps()))
    };
    let mut wrong: Vec<String> = Vec::new();
    let mut at = 0..;
    for group in include_str!("object_settings.tsv")
        .split("\nplate\t")
        .skip(1)
    {
        let (plate, keys) = group.split_once('\n').unwrap();
        if plate == "untold" {
            continue;
        }
        let keys: Vec<_> = (keys.lines())
            .zip(&mut at)
            .filter(|(_, at)| at % one_in == 0)
            .map(|(line, _)| line.split_once('\t').unwrap())
            .collect();
        if keys.is_empty() {
            continue;
        }
        let plate: Vec<_> = (plate.split('\t'))
            .map(|one| one.split_once('=').unwrap())
            .collect();
        // Two that have the same settings are sliced as one region, so what
        // a setting does is told beside the same two with one that this shape
        // does not tell: none, a region's and an object's.
        let without = [None, Some(NOISE[0]), Some(NOISE[1])].map(|own| run(&plate, own).unwrap());
        wrong.par_extend(keys.par_iter().filter_map(|(key, value)| {
            let (with, commands, notes) = match run(&plate, Some((*key, *value))) {
                Ok(done) => done,
                Err(error) => return Some(format!("{key} {value}: {error}")),
            };
            if notes
                .iter()
                .any(|note| note.starts_with(&format!("{key}:")))
            {
                return None;
            }
            let own = without.iter().all(|(_, before, _)| *before != commands);
            let other = match FILAMENTS.contains(key) {
                true => 0,
                false => (without.iter())
                    .map(|(before, ..)| apart(&before[0], &with[0]))
                    .min()
                    .unwrap(),
            };
            // Where the head comes from ends a few of its lines elsewhere.
            let much = without[0].0[0].len() / 100;
            (!own || other > much).then(|| {
                format!("{key} {value}: its own changed: {own}; {other} lines of the other's")
            })
        }));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

const U1: Bed = Bed {
    min: [0.5, 1.0],
    max: [270.5, 271.0],
};
/// A shape with something for most settings: a table with a slanting top over
/// an open space, a block with a step, a tube, and a wall that tapers.
fn shape(by: f32) -> Mesh {
    let (xs, ys, zs) = (
        [0.0f32, 4.0, 8.0, 14.0, 18.0, 22.0],
        [0.0f32, 10.0],
        [0.0f32, 3.0, 5.0],
    );
    let full = |i: i32, k: i32| (k == 0 && (i == 1 || i == 3)) || (k == 1 && (0..5).contains(&i));
    let p = |i: i32, j: i32, k: i32| {
        let (x, y, z) = (xs[i as usize], ys[j as usize], zs[k as usize]);
        [x, y, if k == 2 { z + 0.12 * x } else { z }]
    };
    let mut out = vec![];
    for i in 0..5 {
        for k in 0..2 {
            if !full(i, k) {
                continue;
            }
            let mut face = |open: bool, a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3]| {
                if open {
                    out.push([a, b, c]);
                    out.push([a, c, d]);
                }
            };
            face(
                true,
                p(i, 0, k),
                p(i + 1, 0, k),
                p(i + 1, 0, k + 1),
                p(i, 0, k + 1),
            );
            face(
                true,
                p(i + 1, 1, k),
                p(i, 1, k),
                p(i, 1, k + 1),
                p(i + 1, 1, k + 1),
            );
            face(
                !full(i - 1, k),
                p(i, 1, k),
                p(i, 0, k),
                p(i, 0, k + 1),
                p(i, 1, k + 1),
            );
            face(
                !full(i + 1, k),
                p(i + 1, 0, k),
                p(i + 1, 1, k),
                p(i + 1, 1, k + 1),
                p(i + 1, 0, k + 1),
            );
            face(
                !full(i, k - 1),
                p(i, 1, k),
                p(i + 1, 1, k),
                p(i + 1, 0, k),
                p(i, 0, k),
            );
            face(
                !full(i, k + 1),
                p(i, 0, k + 1),
                p(i + 1, 0, k + 1),
                p(i + 1, 1, k + 1),
                p(i, 1, k + 1),
            );
        }
    }
    out.extend(primitives::cuboid([0.0, 14.0, 0.0], [16.0, 28.0, 4.0]));
    out.extend(primitives::cuboid([1.0, 15.0, 3.0], [9.0, 27.0, 6.0]));
    // The tube.
    const ROUND: usize = 24;
    let ring = |r: f32, at: usize, z: f32| {
        let a = at as f32 * std::f32::consts::TAU / ROUND as f32;
        [22.0 + r * a.cos(), 20.0 + r * a.sin(), z]
    };
    let mut quad = |a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3]| {
        out.push([a, b, c]);
        out.push([a, c, d]);
    };
    for at in 0..ROUND {
        let to = (at + 1) % ROUND;
        quad(
            ring(4.0, at, 0.0),
            ring(4.0, to, 0.0),
            ring(4.0, to, 5.0),
            ring(4.0, at, 5.0),
        );
        quad(
            ring(1.5, to, 0.0),
            ring(1.5, at, 0.0),
            ring(1.5, at, 5.0),
            ring(1.5, to, 5.0),
        );
        quad(
            ring(1.5, at, 5.0),
            ring(4.0, at, 5.0),
            ring(4.0, to, 5.0),
            ring(1.5, to, 5.0),
        );
        quad(
            ring(1.5, to, 0.0),
            ring(4.0, to, 0.0),
            ring(4.0, at, 0.0),
            ring(1.5, at, 0.0),
        );
    }
    // The wall: 0.3 to 2 mm wide.
    let end = |x: f32, half: f32, z: f32| [[x, 32.0 - half, z], [x, 32.0 + half, z]];
    let ([a, b], [c, d]) = (end(0.0, 0.15, 0.0), end(20.0, 1.0, 0.0));
    let ([e, f], [g, h]) = (end(0.0, 0.15, 4.0), end(20.0, 1.0, 4.0));
    quad(a, c, g, e);
    quad(d, b, f, h);
    quad(b, a, e, f);
    quad(c, d, h, g);
    quad(e, g, h, f);
    quad(b, d, c, a);
    Mesh::from_triangle_soup(
        out.into_iter()
            .map(|t: [[f32; 3]; 3]| t.map(|p| [by * p[0], by * p[1], p[2]])),
    )
}
/// What is laid within `low` to `high` on the bed: from where to where, how
/// much, how fast and how hard, in the order of its places.
fn laid(text: &str, low: [f64; 2], high: [f64; 2]) -> Vec<[i64; 10]> {
    let (mut at, mut speed, mut hard, mut out) = ([0.0f64; 4], 0.0f64, 0.0f64, Vec::new());
    let mut relative = false;
    for line in text.lines() {
        let mut words = line.split_ascii_whitespace();
        match words.next() {
            Some("M82") => relative = false,
            Some("M83") => relative = true,
            Some("G92") => {
                at[3] = words
                    .find_map(|w| w.strip_prefix('E')?.parse().ok())
                    .unwrap_or(at[3])
            }
            Some("M204") => {
                hard = words
                    .next()
                    .and_then(|w| w[1..].parse().ok())
                    .unwrap_or(hard)
            }
            Some("SET_VELOCITY_LIMIT") => {
                hard = words
                    .find_map(|w| w.strip_prefix("ACCEL=")?.parse().ok())
                    .unwrap_or(hard)
            }
            Some("G0" | "G1" | "G2" | "G3") => {
                let from = at;
                if relative {
                    at[3] = 0.0;
                }
                let mut arc = [0.0f64; 2];
                for word in words {
                    let Ok(value) = word[1..].parse::<f64>() else {
                        continue;
                    };
                    match word.as_bytes()[0] {
                        b'X' => at[0] = value,
                        b'Y' => at[1] = value,
                        b'Z' => at[2] = value,
                        b'E' => at[3] = value,
                        b'F' => speed = value,
                        b'I' => arc[0] = value,
                        b'J' => arc[1] = value,
                        _ => {}
                    }
                }
                let pushed = if relative { at[3] } else { at[3] - from[3] };
                let there =
                    |p: [f64; 4]| (0..2).all(|axis| (low[axis]..high[axis]).contains(&p[axis]));
                if pushed > 0.0 && from[..2] != at[..2] && there(at) && there(from) {
                    let n = |v: f64| (v * 1000.0).round() as i64;
                    let ends = [[n(from[0]), n(from[1])], [n(at[0]), n(at[1])]];
                    let [a, b] = [ends[0].min(ends[1]), ends[0].max(ends[1])];
                    // Round either way: how far the middle is, not where.
                    let round = n(arc[0].hypot(arc[1]));
                    out.push([
                        n(at[2]),
                        a[0],
                        a[1],
                        b[0],
                        b[1],
                        (pushed * 1e4).round() as i64,
                        n(speed),
                        n(hard),
                        round,
                        0,
                    ]);
                }
            }
            _ => {}
        }
    }
    out.sort_unstable();
    out
}
/// How many lines of `a` and `b` are not in the other, but for the last
/// digits.
fn apart(a: &[[i64; 10]], b: &[[i64; 10]]) -> usize {
    const NEAR: [i64; 10] = [1, 2, 2, 2, 2, 2, 5000, 0, 4, 4];
    let without = |a: &[[i64; 10]], b: &[[i64; 10]]| -> Vec<[i64; 10]> {
        let mut rest = Vec::new();
        let mut at = 0;
        for line in a {
            while b.get(at).is_some_and(|other| other < line) {
                at += 1;
            }
            match b.get(at) == Some(line) {
                true => at += 1,
                false => rest.push(*line),
            }
        }
        rest
    };
    let (left, mut right) = (without(a, b), without(b, a));
    let mut out = 0;
    for line in left {
        let near = |other: &[i64; 10]| (0..10).all(|i| (line[i] - other[i]).abs() <= NEAR[i]);
        match right.iter().position(near) {
            Some(at) => {
                right.swap_remove(at);
            }
            None => out += 1,
        }
    }
    out + right.len()
}
