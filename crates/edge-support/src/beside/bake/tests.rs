//! Those of the reference's tests/fff_print/test_fin_bake.cpp,
//! test_brim_fin_bake.cpp and test_stabilizer_bake.cpp that need no whole
//! print, on parts given by their layers.

use std::collections::HashMap;

use edge_config::Settings;

use super::*;
use crate::fins::synth::{Synth, both, even, rect, ring};

const PART: Bake = Bake {
    what: Baking::Fins,
    apart: false,
    wide: true,
};
const PILLARS: Bake = Bake {
    what: Baking::Stabilizers,
    ..PART
};

fn asked(json: &str) -> SupportSettings {
    SupportSettings::from_settings(&Settings::from_json(json).unwrap()).unwrap()
}

/// `count` corners round `x`.
fn round(x: f64, radius: f64, count: u32) -> ExPolygon {
    ring((0..count).map(|index| {
        let turn = std::f64::consts::TAU / f64::from(count) * f64::from(index);
        [x + radius * turn.cos(), radius * turn.sin()]
    }))
}

/// A plate 4 mm thick and 30 wide that leans 25 degrees toward +y.
fn leaning() -> Synth {
    let turn = 25.0_f64.to_radians();
    let half = 2.0 / turn.cos();
    Synth::new(&even(22.0, 0.2), |z| {
        vec![rect(
            -15.0,
            z * turn.tan() - half,
            15.0,
            z * turn.tan() + half,
        )]
    })
}

/// A pin 6 mm across and 60 mm tall, on layers of two heights.
fn pin() -> Synth {
    let heights = [vec![0.3; 10], vec![0.2; 285]].concat();
    Synth::new(&heights, |_| vec![round(0.0, 3.0, 72)])
}

/// Bakes, with what is in each layer of the solid as it is told to be.
fn baked(part: &Synth, json: &str, how: Bake) -> (Result<Baked, Unbaked>, Beside) {
    let slices: Vec<&[ExPolygon]> = part.0.iter().map(|layer| &layer.2[..]).collect();
    let annotations = Annotations {
        heights: part.0.iter().map(|layer| layer.1).collect(),
        ..Annotations::default()
    };
    let centre = Point2::from_mm(0.0, 0.0);
    let heights = [part.0[0].1, 0.2];
    crate::bake(&slices, centre, heights, &asked(json), &annotations, how).unwrap()
}

/// Whether every edge has a triangle on either side.
fn is_closed(mesh: &Mesh) -> bool {
    let mut edges: HashMap<(u32, u32), i32> = HashMap::new();
    for [a, b, c] in &mesh.triangles {
        for (from, to) in [(a, b), (b, c), (c, a)] {
            *edges.entry((*from.min(to), *from.max(to))).or_default() +=
                if from < to { 1 } else { -1 };
        }
    }
    edges.values().all(|open| *open == 0)
}

/// How much of a mesh a cut at height `z` goes through, in mm².
fn cut(mesh: &Mesh, z: f64) -> f64 {
    let mut twice = 0.0;
    for corners in &mesh.triangles {
        let at = corners.map(|at| mesh.vertices[at as usize].map(f64::from));
        let over = at.map(|at| at[2] > z);
        let mut ends = [[0.0; 2]; 2];
        for side in 0..3 {
            let next = (side + 1) % 3;
            if over[side] == over[next] {
                continue;
            }
            let (a, b) = (at[side], at[next]);
            let along = (z - a[2]) / (b[2] - a[2]);
            ends[usize::from(over[side])] =
                [0, 1].map(|axis| a[axis] + along * (b[axis] - a[axis]));
        }
        twice += ends[0][0] * ends[1][1] - ends[0][1] * ends[1][0];
    }
    0.5 * twice.abs()
}

fn area(regions: &[ExPolygon]) -> f64 {
    regions.iter().map(ExPolygon::area_mm2).sum()
}

/// A cut in the middle of each layer is what is `laid` there.
fn is_as_laid(part: &Synth, mesh: &Mesh, laid: &[Vec<ExPolygon>], off: f64) {
    assert!(is_closed(mesh));
    assert!(mesh.signed_volume() > 0.0);
    assert!(area(&laid[0]) > 1.0);
    for ((top, height, _), laid) in part.0.iter().zip(laid) {
        let (is, was) = (cut(mesh, top - 0.5 * height), area(laid));
        assert!((is - was).abs() < off, "at {top}: {is} for {was}");
    }
}

#[test]
fn a_solid_of_fins_is_cut_into_what_is_laid_of_them() {
    let part = leaning();
    let json = r#"{"support_fins": "auto"}"#;
    let settings = asked(json);
    let slices: Vec<&[ExPolygon]> = part.0.iter().map(|layer| &layer.2[..]).collect();
    let none = Annotations::default();
    let heights: Vec<f64> = part.0.iter().map(|layer| layer.1).collect();
    let stand = Stand::new(&slices, &heights, &settings, &none).unwrap();
    let planned = plan(&slices, &heights, &settings, &none).unwrap();
    let (own, fins) = (stand.fin_settings().unwrap(), planned.fins.unwrap());
    let mut found = fins.found.clone();
    let live = fins::slice(
        &stand.layers,
        &own,
        &fins.plan,
        &[],
        &[],
        &fins.clear,
        &mut found,
    )
    .unwrap();
    // What is too thin for a line is not in it.
    let wide_enough = |island: &ExPolygon| {
        let inner =
            edge_clip::offset_by(std::slice::from_ref(island), -distance(0.21), Join::MITER);
        !inner.unwrap().is_empty()
    };
    let live: Vec<Vec<ExPolygon>> = (live.into_iter())
        .map(|mut slice| {
            slice.body.retain(wide_enough);
            whole([slice.body, slice.tine_areas].concat()).unwrap()
        })
        .collect();
    let (made, beside) = baked(
        &part,
        json,
        Bake {
            wide: false,
            ..PART
        },
    );
    let made = made.unwrap();
    is_as_laid(&part, &made.mesh, &live, 0.01);
    assert!(!made.brim_alone && made.filled.is_none());
    let told = beside.fins.unwrap();
    assert_eq!((told.standing, told.tines), (found.standing, found.tines));
    assert!(told.standing > 0 && told.tines > 0);
    // Wide tines are more, and end at the part where it is another object.
    let volume = |how| baked(&part, json, how).0.unwrap().mesh.signed_volume();
    let line = made.mesh.signed_volume();
    assert!(volume(PART) > line + 0.1);
    let (into, up_to) = (
        volume(PART),
        volume(Bake {
            apart: true,
            ..PART
        }),
    );
    assert!(up_to < into - 0.01);
}

#[test]
fn a_part_of_the_object_keeps_off_it_and_is_one_with_it_at_its_tines() {
    let part = leaning();
    let json = r#"{"support_fins": "auto", "support_fin_gap": "0.1"}"#;
    let settings = asked(json);
    let slices: Vec<&[ExPolygon]> = part.0.iter().map(|layer| &layer.2[..]).collect();
    let none = Annotations::default();
    let heights: Vec<f64> = part.0.iter().map(|layer| layer.1).collect();
    let stand = Stand::new(&slices, &heights, &settings, &none).unwrap();
    let planned = plan(&slices, &heights, &settings, &none).unwrap();
    // The room between them on the layers without tines, and how much of
    // them is in the part.
    let of = |gap: f64, how: Bake| {
        let own = fins::FinSettings {
            gap,
            ..stand.fin_settings().unwrap()
        };
        let clear = fins::clearance(&stand.layers, gap, false).unwrap();
        let plan = &planned.fins.as_ref().unwrap().plan;
        let mut found = fins::FinReport::default();
        let live = fins::slice(&stand.layers, &own, plan, &[], &[], &clear, &mut found).unwrap();
        let live: Vec<walls::Slice> = live.into_iter().map(laid).collect();
        stand.bands(&live, how, &[]).unwrap()
    };
    let within = |bands: &[Band]| -> f64 {
        (bands.iter().zip(&part.0))
            .map(|(band, layer)| both(&band.full, &layer.2))
            .sum()
    };
    assert!(within(&of(LEAST_GAP, PART)) > 0.1);
    assert!(
        within(&of(
            0.1,
            Bake {
                apart: true,
                ..PART
            }
        )) < 0.01
    );
    // The same solids as are made of the settings.
    for (gap, how) in [
        (LEAST_GAP, PART),
        (
            0.1,
            Bake {
                apart: true,
                ..PART
            },
        ),
    ] {
        let made = baked(&part, json, how).0.unwrap().mesh;
        let bands = of(gap, how);
        let full: Vec<Vec<ExPolygon>> = bands.into_iter().map(|band| band.full).collect();
        is_as_laid(&part, &made, &full, 0.01);
    }
}

#[test]
fn webs_of_brim_fins_reach_into_the_object_they_are_a_part_of() {
    let slab = Synth::new(&even(4.0, 0.2), |_| vec![rect(-20.0, -20.0, 20.0, 20.0)]);
    let json = r#"{"brim_fins": "auto"}"#;
    let (made, beside) = baked(&slab, json, PART);
    let (made, found) = (made.unwrap(), beside.brim_fins.unwrap());
    assert!(is_closed(&made.mesh) && made.brim_alone);
    assert!(beside.fins.is_none() && beside.walls.is_none());
    assert_eq!(found.standing, 4);
    // Its four webs go on into the slab, where those of an object of its own
    // end at its corners.
    let volume = |json: &str, how| baked(&slab, json, how).0.unwrap().mesh.signed_volume();
    let more = volume(json, PART)
        - volume(
            json,
            Bake {
                apart: true,
                ..PART
            },
        );
    assert!((1.0..5.0).contains(&more), "{more}");
    // Fins that touch the part have no webs, and stay as they are.
    let touching = r#"{"brim_fins": "auto", "brim_fin_gap": "0"}"#;
    let (made, beside) = baked(&slab, touching, PART);
    let made = made.unwrap().mesh;
    assert!(is_closed(&made));
    assert_eq!(beside.brim_fins.unwrap().webs, 0);
    let apart = volume(
        touching,
        Bake {
            apart: true,
            ..PART
        },
    );
    assert!((made.signed_volume() - apart).abs() < 1e-6);
}

#[test]
fn a_solid_of_walls_is_cut_into_what_is_laid_of_them() {
    // A post with a wide slab on it.
    let ledge = Synth::new(&even(14.0, 0.2), |z| match z < 12.0 {
        true => vec![rect(-5.0, -15.0, 5.0, 15.0)],
        false => vec![rect(-5.0, -15.0, 25.0, 15.0)],
    });
    for json in [
        r#"{"support_fin_walls": "auto"}"#,
        r#"{"support_fin_walls": "full", "support_fin_wall_cutouts": "diamond"}"#,
    ] {
        let settings = asked(json);
        let slices: Vec<&[ExPolygon]> = ledge.0.iter().map(|layer| &layer.2[..]).collect();
        let none = Annotations::default();
        let heights: Vec<f64> = ledge.0.iter().map(|layer| layer.1).collect();
        let stand = Stand::new(&slices, &heights, &settings, &none).unwrap();
        let planned = plan(&slices, &heights, &settings, &none).unwrap();
        let (own, walls) = (stand.wall_settings().unwrap(), planned.walls.unwrap());
        let mut found = WallReport::default();
        let live = walls::slice(&stand.layers, &own, &walls, &[], &[], &mut found).unwrap();
        let live: Vec<Vec<ExPolygon>> = (live.into_iter())
            .map(|slice| whole([slice.body, slice.tip_areas, slice.tine_areas].concat()).unwrap())
            .collect();
        let (made, beside) = baked(
            &ledge,
            json,
            Bake {
                wide: false,
                ..PART
            },
        );
        let made = made.unwrap().mesh;
        is_as_laid(&ledge, &made, &live, 0.05);
        assert_eq!(beside.walls.unwrap().standing, found.standing);
        // Wide tops are more, and none of it is in the part, or over what
        // the layer under it holds.
        let wide = baked(&ledge, json, PART).0.unwrap().mesh;
        assert!(is_closed(&wide) && wide.signed_volume() > made.signed_volume());
        let top = |mesh: &Mesh| mesh.vertices.iter().map(|at| at[2]).fold(0.0, f32::max);
        assert!(top(&wide) <= 12.0 && (top(&wide) - top(&made)).abs() < 1e-3);
    }
}

#[test]
fn a_solid_of_stabilizers_is_cut_into_what_is_laid_of_them() {
    let part = pin();
    let slices: Vec<&[ExPolygon]> = part.0.iter().map(|layer| &layer.2[..]).collect();
    let heights: Vec<f64> = part.0.iter().map(|layer| layer.1).collect();
    let none = Annotations::default();
    for (more, gap) in [
        ("", 0.0),
        (r#", "stabilizer_tip_gap": "0.3""#, 0.3),
        (r#", "stabilizer_pillar_base_diameter": "6""#, 0.0),
        (r#", "stabilizer_column_shape": "column""#, 0.0),
        (
            r#", "stabilizer_column_shape": "column", "stabilizer_pillar_base_diameter": "8""#,
            0.0,
        ),
    ] {
        let json = format!(r#"{{"stabilizer_supports": "auto"{more}}}"#);
        let settings = asked(&json);
        let stand = Stand::new(&slices, &heights, &settings, &none).unwrap();
        let own = settings.stabilizers.as_ref().unwrap();
        let mut own = own.laid_with(stand.line_width);
        let mut found = StabilizerReport::default();
        let plan = stabilizers::plan(&stand.layers, &own, &[], &mut found);
        let apart = Bake {
            apart: true,
            ..PILLARS
        };
        for (how, gap) in [(apart, gap), (PILLARS, f64::max(gap, LEAST_GAP))] {
            own.gap = gap;
            let live = stabilizers::slice(&stand.layers, &own, &plan).unwrap();
            let (made, beside) = baked(&part, &json, how);
            let made = made.unwrap();
            // The tip of a strut is cut along the wall it goes to.
            is_as_laid(&part, &made.mesh, &live, 0.35);
            assert_eq!(beside.stabilizers.unwrap().struts, found.struts);
            assert_eq!(made.filled, Some(Filled::SOLID));
            // Over the feet: those keep what pillars keep to it.
            let near = |mesh: &Mesh| -> f64 {
                (mesh.vertices.iter().filter(|at| at[2] > 2.0))
                    .map(|[x, y, _]| f64::from(x.hypot(*y)))
                    .fold(f64::MAX, f64::min)
            };
            assert!(
                (near(&made.mesh) - 3.0 - gap).abs() < 0.03,
                "{}",
                near(&made.mesh)
            );
        }
    }
    let within = r#"{"stabilizer_supports": "auto", "stabilizer_column_shape": "column",
        "stabilizer_wall_loops": "2", "stabilizer_infill_density": "20%",
        "stabilizer_infill_pattern": "gyroid"}"#;
    let filled = baked(&part, within, PILLARS).0.unwrap().filled.unwrap();
    let told = (filled.walls, filled.density, filled.pattern);
    assert_eq!(told, (2, 20.0, Some("gyroid")));
}

#[test]
fn ribs_are_one_with_the_object_they_are_a_part_of() {
    let json = r#"{"stabilizer_supports": "auto", "stabilizer_column_shape": "rib"}"#;
    let (made, beside) = baked(&pin(), json, PILLARS);
    let (into, found) = (made.unwrap(), beside.stabilizers.unwrap());
    assert!(is_closed(&into.mesh) && found.ribs);
    assert!(found.ribs_standing > 0 && found.tines > 0);
    // As the object is printed, for its tines are to be one with it.
    assert_eq!(into.filled, None);
    let apart = baked(
        &pin(),
        json,
        Bake {
            apart: true,
            ..PILLARS
        },
    );
    let apart = apart.0.unwrap();
    assert_eq!(apart.filled, Some(Filled::SOLID));
    let near = |mesh: &Mesh| -> f64 {
        (mesh.vertices.iter())
            .map(|[x, y, _]| f64::from(x.hypot(*y)))
            .fold(f64::MAX, f64::min)
    };
    assert!(near(&into.mesh) < 2.9 && near(&apart.mesh) > 2.98);
}

#[test]
fn it_is_said_why_there_is_nothing_to_make() {
    let slab = Synth::new(&even(4.0, 0.2), |_| vec![round(0.0, 20.0, 180)]);
    let why = |part: &Synth, json: &str, how| baked(part, json, how).0.unwrap_err();
    let off = "support fins, fin walls and brim fins are off for this object";
    assert_eq!(why(&slab, "{}", PART), off);
    assert_eq!(
        why(&slab, "{}", PILLARS),
        "side stabilizers are off for this object"
    );
    assert_eq!(
        why(&slab, r#"{"stabilizer_supports": "auto"}"#, PILLARS),
        "no stabilizer fits this object with its settings"
    );
    assert_eq!(
        why(&slab, r#"{"support_fins": "painted"}"#, PART),
        "no fin spots are painted on this object"
    );
    assert_eq!(
        why(&slab, r#"{"support_fin_walls": "auto"}"#, PART),
        "no fin wall fits this object's overhangs with its settings"
    );
    assert_eq!(
        why(&slab, r#"{"brim_fins": "auto"}"#, PART),
        "no brim fin fits this object with its settings (no corner sharp enough)"
    );
    let single = Synth::new(&[0.2], |_| vec![round(0.0, 20.0, 180)]);
    let fins = r#"{"support_fins": "auto"}"#;
    assert_eq!(why(&single, fins, PART), "the object is not sliced");
}

#[test]
fn a_solid_is_the_same_at_any_number_of_threads() {
    let part = leaning();
    let made = |threads: usize| {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build();
        let json = r#"{"support_fins": "auto"}"#;
        (pool.unwrap().install(|| baked(&part, json, PART)).0).unwrap()
    };
    let one = made(1).mesh;
    for threads in [3, 8, 8] {
        let other = made(threads).mesh;
        assert_eq!(one.vertices, other.vertices);
        assert_eq!(one.triangles, other.triangles);
    }
}
