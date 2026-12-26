//! Copies of an object are sliced once, as in the reference, and what is
//! laid for each is what is laid for it by itself.

use std::path::Path;

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{
    Bed, BesideNotice, Chosen, Model, Overrides, Reached, Sliced, Transform, Unwatched, Warning,
};
use edge_extrusion::{ExtrusionPath, Flow};
use edge_geom::Point2;
use edge_mesh::{Mesh, primitives::cuboid};

const BED: Bed = Bed {
    min: [0.5, 1.0],
    max: [270.0, 270.0],
};

/// Where the three stand: nowhere round.
const AT: [[f64; 2]; 3] = [
    [61.234_567_8, 80.0],
    [120.765_432_1, 80.111_111_1],
    [90.000_000_4, 141.333_333_3],
];

fn chosen() -> Chosen {
    let profiles = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join("resources/profiles");
    let vendor = Vendor::open(&profiles, "Snapmaker").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let process = "0.20mm Standard @Snapmaker U1 (0.4 nozzle)";
    Chosen {
        machine: Some(preset(Kind::Machine, "Snapmaker U1 (0.4 nozzle)")),
        process: Some(preset(Kind::Process, process)),
        filaments: vec![preset(Kind::Filament, "Generic PLA @U1 0.4 nozzle"); 2],
    }
}

/// The copies of `which`, of a table that wants supports under its top.
fn sliced(which: &[usize], settings: &str, edit: fn(&mut Model)) -> Sliced {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("table.stl");
    let soup: Vec<_> = cuboid([0.0, 0.0, 0.0], [12.0, 14.0, 3.1])
        .into_iter()
        .chain(cuboid([0.0, 0.0, 3.0], [21.3, 14.0, 4.6]))
        .collect();
    std::fs::write(
        &path,
        edge_mesh::stl::to_binary(&Mesh::from_triangle_soup(soup)),
    )
    .unwrap();
    let mut model = Model::open(&path).unwrap();
    let first = model.objects()[0].copies()[0].id();
    model
        .set_transforms(
            Some(&BED),
            &[(first, Transform::translation([90.0, 90.0, 0.0]))],
        )
        .unwrap();
    let plate = model.plates()[0].id();
    let more = model
        .clone_in_place(Some(&BED), &[first], 2, plate)
        .unwrap();
    let all: Vec<u64> = std::iter::once(first).chain(more).collect();
    let stand: Vec<(u64, Transform)> = (all.iter().zip(AT))
        .map(|(copy, [x, y])| (*copy, Transform::translation([x, y, 0.0])))
        .collect();
    model.set_transforms(Some(&BED), &stand).unwrap();
    edit(&mut model);
    let gone: Vec<u64> = (all.iter().enumerate())
        .filter(|(at, _)| !which.contains(at))
        .map(|(_, copy)| *copy)
        .collect();
    model.remove(Some(&BED), &gone).unwrap();
    let place = model.place(None).unwrap();
    let overrides = Overrides {
        settings: Settings::from_json(settings).unwrap(),
        ..Overrides::default()
    };
    let job = edge_engine::prepare(place, &chosen(), &overrides).unwrap();
    edge_engine::slice(job, &Unwatched).unwrap()
}

type Line = (&'static str, usize, String, Vec<(i64, i64)>);

/// Every line laid for the objects: what it is, its layer, how it is laid,
/// and its points after its width and height, all in nm.
fn lines(sliced: &Sliced) -> Vec<Line> {
    let points = |points: &[Point2]| points.iter().map(|at| (at.x, at.y)).collect::<Vec<_>>();
    let laid = |flow: &Flow, along: &[Point2]| {
        let nm = |mm: f64| (mm * 1e6).round() as i64;
        let mut all = vec![(nm(flow.width), nm(flow.height))];
        all.extend(points(along));
        all
    };
    let mut lines: Vec<Line> = Vec::new();
    let (walls, fills) = sliced.combined();
    let mut path = |kind, layer, path: &ExtrusionPath| {
        let how = format!("{:?} {}", path.role, path.in_turn);
        lines.push((kind, layer, how, laid(&path.flow, &path.points)));
    };
    for (layer, walls) in walls.iter().enumerate() {
        walls
            .gap_fill
            .iter()
            .for_each(|line| path("gap", layer, line));
        walls
            .over_air
            .iter()
            .for_each(|line| path("over air", layer, line));
    }
    for (layer, fills) in fills.iter().enumerate() {
        fills.iter().for_each(|line| path("fill", layer, line));
    }
    for (layer, supports) in sliced.supports.iter().enumerate() {
        supports
            .iter()
            .for_each(|line| path("support", layer, line));
    }
    for (layer, walls) in walls.iter().enumerate() {
        for wall in &walls.loops {
            let how = format!("{:?} {}", wall.role, wall.depth);
            lines.push(("wall", layer, how, laid(&wall.flow, &wall.polygon.points)));
        }
        for island in &walls.islands {
            let outer = &walls.loops[island.clone()][0].polygon;
            lines.push(("island", layer, String::new(), points(&outer.points)));
        }
        for area in walls.infill.iter().chain(&walls.infill_no_overlap) {
            lines.push(("area", layer, String::new(), points(&area.contour.points)));
        }
    }
    lines.sort();
    lines
}

/// Which copy lies round `at`.
fn whose(at: (i64, i64)) -> usize {
    (AT.iter())
        .position(|[x, y]| {
            let (x, y) = (at.0 as f64 * 1e-6 - x, at.1 as f64 * 1e-6 - y);
            x.abs() < 28.0 && y.abs() < 28.0
        })
        .unwrap()
}

const SUPPORTED: &str = r#"{"enable_support": "1", "support_type": "normal(auto)",
    "brim_type": "outer_only"}"#;
/// Lines beside it, by an object's own planning.
const WITH_FINS: &str = r#"{"support_fins": "auto", "support_fin_walls": "auto",
    "brim_fins": "auto", "stabilizer_supports": "auto"}"#;
const ON_A_RAFT: &str = r#"{"raft_layers": "2", "wall_generator": "arachne"}"#;

#[test]
fn copies_are_laid_as_each_is_by_itself() {
    for settings in [SUPPORTED, WITH_FINS, ON_A_RAFT] {
        let together = sliced(&[0, 1, 2], settings, |_| ());
        let all = lines(&together);
        let mut each: Vec<Line> = (0..3)
            .flat_map(|at| lines(&sliced(&[at], settings, |_| ())))
            .collect();
        for kind in ["wall", "fill", "support", "island", "area"] {
            assert!(all.iter().any(|line| line.0 == kind), "{kind}");
        }
        assert_eq!(all.len(), each.len());
        // To some nm: numbers are rounded a little otherwise elsewhere on
        // the bed.
        let near = |one: &Line, other: &Line| {
            (one.0, one.1, &one.2) == (other.0, other.1, &other.2)
                && one.3.len() == other.3.len()
                && (one.3.iter().zip(&other.3))
                    .all(|(a, b)| (a.0 - b.0).abs() <= 20 && (a.1 - b.1).abs() <= 20)
        };
        for line in &all {
            let same = each.iter().position(|other| near(line, other));
            each.swap_remove(same.unwrap_or_else(|| panic!("{line:?}")));
        }
        // Lines that fill one area are one copy's.
        let (_, fills) = together.combined();
        for layer in fills.iter() {
            let mut owner = std::collections::BTreeMap::new();
            for line in layer.iter() {
                let copy = whose((line.points[0].x, line.points[0].y));
                assert_eq!(*owner.entry(line.part).or_insert(copy), copy);
            }
        }
    }
}

#[test]
fn copies_are_sliced_once() {
    // So they are the same to the nm, which three sliced where they stand
    // are not.
    let all = lines(&sliced(&[0, 1, 2], SUPPORTED, |_| ()));
    let own = [0, 1, 2].map(|copy| {
        let mut own: Vec<Line> = (all.iter())
            .filter(|line| whose(*line.3.last().unwrap()) == copy)
            .cloned()
            .collect();
        // The width and height are the first, of all but islands and areas.
        let from = |line: &Line| usize::from(!["island", "area"].contains(&line.0));
        let points = || own.iter().flat_map(|line| &line.3[from(line)..]);
        let least = (
            points().map(|at| at.0).min().unwrap(),
            points().map(|at| at.1).min().unwrap(),
        );
        for line in &mut own {
            let from = from(line);
            for at in &mut line.3[from..] {
                *at = (at.0 - least.0, at.1 - least.1);
            }
        }
        own.sort();
        own
    });
    assert!(own[0].len() > 100);
    assert!(own[0] == own[1] && own[0] == own[2]);
}

#[test]
fn a_copy_that_sets_something_is_sliced_as_it_asks() {
    let walls = |edit: fn(&mut Model)| -> [usize; 3] {
        let sliced = sliced(&[0, 1, 2], "{}", edit);
        let mut walls = [0; 3];
        for wall in &sliced.combined().0[5].loops {
            let at = wall.polygon.points[0];
            walls[whose((at.x, at.y))] += 1;
        }
        walls
    };
    assert_eq!(walls(|_| ()), [2, 2, 2]);
    let more = |model: &mut Model| {
        let object = model.objects()[1].id();
        let more = ("wall_loops".to_owned(), Some("4".to_owned()));
        model
            .set_object_settings(Some(&BED), object, &[more])
            .unwrap();
    };
    assert_eq!(walls(more), [2, 4, 2]);
}

#[test]
fn a_copy_with_brim_ears_of_its_own_has_brim_fins_of_its_own() {
    let fins = r#"{"brim_fins": "painted"}"#;
    let laid = |edit: fn(&mut Model)| -> [usize; 3] {
        let sliced = sliced(&[0, 1, 2], fins, edit);
        let mut laid = [0; 3];
        for line in sliced.supports.iter().flatten() {
            laid[whose((line.points[0].x, line.points[0].y))] += 1;
        }
        laid
    };
    assert_eq!(laid(|_| ()), [0, 0, 0]);
    let [first, second, third] = laid(|model| {
        let copy = model.objects()[1].copies()[0].id();
        (model.auto_brim_ears(Some(&BED), copy, [125.0, 1.0], 4.0)).unwrap();
        let ears = model.brim_ears(Some(&BED), copy).unwrap().ears;
        assert_eq!(ears.len(), 4);
        model.set_brim_ears(Some(&BED), copy, &ears[..1]).unwrap();
    });
    assert!(
        first == 0 && second > 0 && third == 0,
        "{first} {second} {third}"
    );
}

#[test]
fn what_the_brim_fins_of_a_copy_stand_on_is_said() {
    let said = |settings: &str| -> Vec<Warning> {
        let near: fn(&mut Model) = |model| {
            let last = model.objects()[2].copies()[0].id();
            // Its feet on the second's, 3 mm apart.
            let to = Transform::translation([AT[1][0], AT[1][1] + 17.0, 0.0]);
            model.set_transforms(Some(&BED), &[(last, to)]).unwrap();
        };
        let sliced = sliced(&[1, 2], settings, near);
        (sliced.warnings.iter())
            .filter(|warning| matches!(warning, Warning::Beside { .. }))
            .cloned()
            .collect()
    };
    let reach = BesideNotice::BrimFinsReach(Reached::Object);
    let said = said(r#"{"brim_fins": "auto"}"#);
    assert!(
        matches!(&said[..], [Warning::Beside { what, .. }] if *what == reach),
        "{said:?}"
    );
}
