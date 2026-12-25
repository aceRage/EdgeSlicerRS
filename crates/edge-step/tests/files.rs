//! The files of `tools/make_step.py`, one for each kind of surface, curve,
//! unit and assembly, against what they measure by formula.

use std::collections::HashMap;
use std::path::PathBuf;

use edge_mesh::Mesh;
use edge_step::{Fineness, Part, StepFile};

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("files")
}

fn open(name: &str) -> StepFile {
    let path = folder().join(format!("{name}.step"));
    StepFile::open(path).unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn parts(name: &str, fine: Fineness, split: bool) -> Vec<Part> {
    (open(name).parts(fine, split)).unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn area(mesh: &Mesh) -> f64 {
    (mesh.triangles.iter())
        .map(|triangle| {
            let [a, b, c] = triangle.map(|k| mesh.vertices[k as usize].map(f64::from));
            let [p, q] = [b, c].map(|end| [0, 1, 2].map(|k| end[k] - a[k]));
            let cross = [
                p[1] * q[2] - p[2] * q[1],
                p[2] * q[0] - p[0] * q[2],
                p[0] * q[1] - p[1] * q[0],
            ];
            0.5 * cross.iter().map(|c| c * c).sum::<f64>().sqrt()
        })
        .sum()
}

/// Sides that no other triangle runs back along.
fn open_sides(mesh: &Mesh) -> usize {
    let mut sides: HashMap<(u32, u32), i32> = HashMap::new();
    for &[a, b, c] in &mesh.triangles {
        for (a, b) in [(a, b), (b, c), (c, a)] {
            *sides.entry((a.min(b), a.max(b))).or_default() += if a < b { 1 } else { -1 };
        }
    }
    sides.values().filter(|&&count| count != 0).count()
}

#[test]
fn every_file_measures_what_its_formula_says() {
    let table = std::fs::read_to_string(folder().join("expected.tsv")).unwrap();
    let mut wrong = Vec::new();
    let mut count = 0;
    for line in table.lines().filter(|line| !line.starts_with('#')) {
        let cells: Vec<&str> = line.split('\t').collect();
        let number = |text: &str| text.parse::<f64>().ok();
        let (name, bodies) = (cells[0], cells[1].parse::<usize>().unwrap());
        let parts = parts(name, Fineness::default(), false);
        count += 1;
        let volume: f64 = parts.iter().map(|part| part.mesh.signed_volume()).sum();
        let own_area: f64 = parts.iter().map(|part| area(&part.mesh)).sum();
        let mut low = [f32::INFINITY; 3];
        let mut high = [f32::NEG_INFINITY; 3];
        for point in parts.iter().flat_map(|part| &part.mesh.vertices) {
            for k in 0..3 {
                low[k] = low[k].min(point[k]);
                high[k] = high[k].max(point[k]);
            }
        }
        let mut say = |what: String| wrong.push(format!("{name}: {what}"));
        if parts.len() != bodies {
            say(format!("{} bodies for {bodies}", parts.len()));
        }
        for part in &parts {
            if open_sides(&part.mesh) != 0 || !part.notes.is_empty() {
                say(format!("{} open, {:?}", open_sides(&part.mesh), part.notes));
            }
            if part.mesh.signed_volume() <= 0.0 {
                say("inside out".into());
            }
        }
        for (what, own, wanted) in [("volume", volume, cells[2]), ("area", own_area, cells[3])] {
            if let Some(wanted) = number(wanted)
                && (own / wanted - 1.0).abs() > 0.0015
            {
                say(format!("{what} {own} for {wanted}"));
            }
        }
        for (k, wanted) in cells[4].split(' ').enumerate() {
            let own = f64::from(high[k.min(2)] - low[k.min(2)]);
            if let Some(wanted) = number(wanted)
                && (own - wanted).abs() > 0.012
            {
                say(format!("{own} wide for {wanted}"));
            }
        }
    }
    assert!(count >= 38, "{count} files");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn smaller_deflections_come_closer() {
    let volume = |linear: f64| {
        let fine = Fineness {
            linear,
            angular: 0.5,
        };
        parts("sphere_seam", fine, false)[0].mesh.signed_volume()
    };
    let whole = 4.0 / 3.0 * std::f64::consts::PI * 216.0;
    let off = [0.1, 0.03, 0.01, 0.003].map(|linear| (whole - volume(linear)) / whole);
    assert!(
        off.windows(2)
            .all(|pair| 0.0 < pair[1] && pair[1] < 0.6 * pair[0]),
        "{off:?}"
    );
}

#[test]
fn a_products_solids_stay_together_unless_they_are_split() {
    let fine = Fineness::default();
    assert_eq!(parts("two_solids", fine, false).len(), 1);
    let split = parts("two_solids", fine, true);
    let names: Vec<&str> = split.iter().map(|part| &*part.name).collect();
    let whole = &parts("two_solids", fine, false)[0].name;
    assert_eq!(
        names,
        [format!("{whole}-SOLID-1"), format!("{whole}-SOLID-2")]
    );
    assert_eq!(
        open("two_solids").count(fine, &Default::default()).unwrap(),
        24
    );
}

#[test]
fn the_parts_of_an_assembly_have_the_names_of_their_products() {
    let names: Vec<String> = (parts("assembly", Fineness::default(), false).into_iter())
        .map(|part| part.name)
        .collect();
    assert_eq!(names, ["plate", "Zapfen ä阿", "Zapfen ä阿"]);
}

#[test]
fn any_number_of_threads_makes_the_same_mesh() {
    for name in ["sphere_drilled", "hollow", "lofted", "assembly", "bracket"] {
        let [one, four] = [1, 4].map(|threads| {
            (rayon::ThreadPoolBuilder::new().num_threads(threads).build())
                .unwrap()
                .install(|| parts(name, Fineness::default(), false))
        });
        assert_eq!(one.len(), four.len());
        for (a, b) in one.iter().zip(&four) {
            assert_eq!(a.mesh.vertices, b.mesh.vertices, "{name}");
            assert_eq!(a.mesh.triangles, b.mesh.triangles, "{name}");
        }
    }
}

#[test]
fn the_references_own_files_are_read() {
    // The model of its Max flowrate calibration, as Rhino wrote it and as
    // another program did: 572 faces, a good part of them splines.
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer/resources/calib/volumetric_speed");
    assert!(folder.is_dir(), "the submodule is missing");
    for name in ["SpeedTestStructure.step", "SpeedTestStructure.stp"] {
        let parts = StepFile::open(folder.join(name)).unwrap();
        let parts = parts.parts(Fineness::default(), false).unwrap();
        assert_eq!(parts.len(), 1, "{name}");
        let mesh = &parts[0].mesh;
        assert_eq!((open_sides(mesh), parts[0].notes.len()), (0, 0), "{name}");
        // 3187292 mm³ is what ever finer cuts come to; Open CASCADE's mesh
        // at these deflections has 3187271.
        let volume = mesh.signed_volume();
        assert!((volume - 3_187_292.0).abs() < 40.0, "{name}: {volume}");
    }
}
