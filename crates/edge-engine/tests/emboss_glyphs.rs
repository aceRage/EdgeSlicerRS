//! Text placed letter by letter ("Per glyph", TextLines.cpp with
//! EmbossJob.cpp `create_mesh_per_glyph` and `cut_per_glyph_surface`): on a
//! flat face it is the flat text, round a cylinder every letter stands
//! square to it as far along as it is wide, and with "Use surface" it is
//! cut from it where it stands.

use edge_engine::{PartKind, emboss};
use edge_mesh::Mesh;

mod emboss_common;
use emboss_common::*;

/// The pieces of a mesh, each its corners, in the order of their first
/// triangle.
fn pieces(mesh: &Mesh) -> Vec<Vec<[f32; 3]>> {
    let mut owner: Vec<usize> = (0..mesh.vertices.len()).collect();
    fn root(owner: &mut [usize], mut at: usize) -> usize {
        while owner[at] != at {
            owner[at] = owner[owner[at]];
            at = owner[at];
        }
        at
    }
    for t in &mesh.triangles {
        for k in 1..3 {
            let (a, b) = (
                root(&mut owner, t[0] as usize),
                root(&mut owner, t[k] as usize),
            );
            owner[a.max(b)] = a.min(b);
        }
    }
    let mut found: Vec<(usize, Vec<[f32; 3]>)> = Vec::new();
    for at in 0..owner.len() {
        let of = root(&mut owner, at);
        match found.iter_mut().find(|(id, _)| *id == of) {
            Some((_, list)) => list.push(mesh.vertices[at]),
            None => found.push((of, vec![mesh.vertices[at]])),
        }
    }
    found.into_iter().map(|(_, list)| list).collect()
}

fn per_glyph(text: &str) -> edge_engine::TextConfiguration {
    edge_engine::TextConfiguration {
        per_glyph: true,
        ..config(text)
    }
}

/// The text made on `placed` where `frame` puts it.
fn made(
    placed: &Placed,
    frame: &edge_engine::Transform,
    text: &str,
    surface: Option<&emboss::Surface>,
    kind: PartKind,
) -> Mesh {
    let font = nanum();
    let config = per_glyph(text);
    let centers = emboss::line_centers(&font, &config);
    let lines = placed
        .model
        .emboss_lines(placed.object, None, frame, &centers)
        .unwrap();
    assert_eq!(lines.len(), centers.len());
    emboss::emboss_per_glyph(fonts(&font), &config, 1.0, kind, &lines, 0.0, surface)
        .unwrap()
        .mesh
}

#[test]
fn on_a_flat_face_it_is_the_flat_text() {
    let dir = tempfile::tempdir().unwrap();
    let mut on = placed(dir.path(), &cube([0.0; 3], [120.0, 20.0, 60.0]));
    let (frame, surface) = on.frame([60.0, 0.0, 30.0], [0.0, -1.0, 0.0]);
    let font = nanum();
    // With spaces on both sides of the middle, and two lines.
    for text in ["ab cd ef", "Il l\nm n o"] {
        let flat = emboss::emboss(fonts(&font), &config(text), 1.0, PartKind::Normal)
            .unwrap()
            .mesh;
        let mesh = made(&on, &frame, text, None, PartKind::Normal);
        assert!(closed(&mesh));
        let (a, b) = (flat.bounds().unwrap(), mesh.bounds().unwrap());
        for i in 0..3 {
            assert!((a.0[i] - b.0[i]).abs() < 2e-3, "{text:?} {a:?} {b:?}");
            assert!((a.1[i] - b.1[i]).abs() < 2e-3, "{text:?} {a:?} {b:?}");
        }
        assert!((volume(&flat) - volume(&mesh)).abs() < 1e-2 * volume(&flat));
        let cut = made(&on, &frame, text, Some(&surface), PartKind::Normal);
        assert!(closed(&cut));
        // The cut is 0.015 mm deeper, as the reference makes it.
        assert!((volume(&cut) - 1.015 * volume(&mesh)).abs() < 2e-3 * volume(&flat));
    }
}

#[test]
fn round_a_cylinder_every_letter_stands_square_to_it() {
    let dir = tempfile::tempdir().unwrap();
    let radius = 20.0;
    let mut on = placed(dir.path(), &cylinder(radius, 40.0, 720));
    let (frame, surface) = on.frame([0.0, -radius, 20.0], [0.0, -1.0, 0.0]);
    // One letter many times over: their middles are evenly apart.
    let text = "HHHHHHHHH";
    let mesh = made(&on, &frame, text, None, PartKind::Normal);
    assert!(closed(&mesh));
    let letters = pieces(&mesh);
    assert_eq!(letters.len(), 9);
    let font = nanum();
    let flat = emboss::emboss(fonts(&font), &config(text), 1.0, PartKind::Normal)
        .unwrap()
        .mesh;
    let flat: Vec<f64> = pieces(&flat)
        .iter()
        .map(|piece| {
            let (low, high) = piece
                .iter()
                .fold((f32::MAX, f32::MIN), |(l, h), p| (l.min(p[0]), h.max(p[0])));
            f64::from(low + high) / 2.0
        })
        .collect();
    let apart = flat[1] - flat[0];
    let mut angles = Vec::new();
    for letter in &letters {
        // In the text's frame the cylinder's axis is 20 mm behind it.
        let points: Vec<[f64; 2]> = letter
            .iter()
            .map(|p| [f64::from(p[0]), f64::from(p[2]) + radius])
            .collect();
        let middle = points
            .iter()
            .fold([0.0; 2], |m, p| [m[0] + p[0], m[1] + p[1]]);
        let angle = middle[0].atan2(middle[1]);
        angles.push(angle);
        // Its front and back are flat, square to the way it faces.
        let (sin, cos) = angle.sin_cos();
        for p in &points {
            let off = p[0] * sin + p[1] * cos - radius;
            assert!(
                (off + emboss::SAFE_SURFACE_OFFSET).abs() < 5e-3
                    || (off - 1.0 + 0.015).abs() < 5e-3
                    || (off - 1.0).abs() < 2e-2,
                "{off}"
            );
        }
    }
    // As far apart in a straight line as the flat letters are.
    let step = 2.0 * (apart / 2.0 / radius).asin();
    for pair in angles.windows(2) {
        assert!((pair[1] - pair[0] - step).abs() < 2e-3, "{angles:?} {step}");
    }
    assert!((angles[4] - flat[4] / radius).abs() < 2e-3);

    // Cut from the surface, each follows the cylinder.
    let cut = made(&on, &frame, text, Some(&surface), PartKind::Normal);
    assert!(closed(&cut));
    assert_eq!(pieces(&cut).len(), 9);
    for v in &cut.vertices {
        let out = f64::from(v[0]).hypot(f64::from(v[2]) + radius) - radius;
        assert!((-0.02..=1.001).contains(&out), "{out}");
    }
    let into = made(&on, &frame, text, Some(&surface), PartKind::Negative);
    for v in &into.vertices {
        let out = f64::from(v[0]).hypot(f64::from(v[2]) + radius) - radius;
        assert!((-1.001..=0.016).contains(&out), "{out}");
    }
}

#[test]
fn spaces_left_of_the_middle_do_not_move_the_line() {
    // The reference counts "ab cd " as five letters and so starts the
    // right half with the "d".
    let dir = tempfile::tempdir().unwrap();
    let radius = 30.0;
    let mut on = placed(dir.path(), &cylinder(radius, 40.0, 720));
    let (frame, _) = on.frame([0.0, -radius, 20.0], [0.0, -1.0, 0.0]);
    let mesh = made(&on, &frame, "I I I I I I", None, PartKind::Normal);
    let mut middles: Vec<f64> = pieces(&mesh)
        .iter()
        .map(|piece| piece.iter().map(|p| f64::from(p[0])).sum::<f64>() / piece.len() as f64)
        .collect();
    assert_eq!(middles.len(), 6);
    assert!(middles.is_sorted(), "{middles:?}");
    let last = middles.pop().unwrap();
    assert!((middles[0] + last).abs() < 0.05, "{} {last}", middles[0]);
}

#[test]
fn on_a_part_thinner_than_the_letters_look_they_face_off_it() {
    let dir = tempfile::tempdir().unwrap();
    let radius = 1.5;
    let mut on = placed(dir.path(), &cylinder(radius, 40.0, 90));
    let (frame, _) = on.frame([0.0, -radius, 20.0], [0.0, -1.0, 0.0]);
    let mesh = made(&on, &frame, "I", None, PartKind::Normal);
    let (low, high) = mesh.bounds().unwrap();
    // Off the rod, not along the text.
    assert!((high[2] - 1.0).abs() < 0.03, "{high:?}");
    assert!((low[2] + 0.015).abs() < 0.03, "{low:?}");
}

#[test]
fn a_line_that_meets_nothing_takes_the_middles_outline_and_none_stays_flat() {
    let dir = tempfile::tempdir().unwrap();
    let mut on = placed(dir.path(), &cylinder(20.0, 10.0, 360));
    let (frame, _) = on.frame([0.0, -20.0, 5.0], [0.0, -1.0, 0.0]);
    let font = nanum();
    // The lines above and below the cylinder.
    let config = per_glyph("one\ntwo\nthree");
    let centers = emboss::line_centers(&font, &config);
    assert!(centers[0] > 5.0 && centers[2] < -5.0, "{centers:?}");
    let lines = on
        .model
        .emboss_lines(on.object, None, &frame, &centers)
        .unwrap();
    for (line, y) in lines.iter().zip(&centers) {
        let points: Vec<_> = line.points().collect();
        assert!(points.len() >= 360);
        assert!(points.iter().all(|p| (p[1] - y).abs() < 1e-9));
    }
    // An object with nothing else printed in it.
    let empty = on
        .model
        .emboss_lines(
            on.object,
            Some(on.model.objects()[0].shape().part_ids()[0]),
            &frame,
            &centers,
        )
        .unwrap();
    let mesh = emboss::emboss_per_glyph(
        fonts(&font),
        &config,
        1.0,
        PartKind::Normal,
        &empty,
        0.0,
        None,
    )
    .unwrap()
    .mesh;
    let flat = emboss::emboss(fonts(&font), &config, 1.0, PartKind::Normal)
        .unwrap()
        .mesh;
    let (a, b) = (flat.bounds().unwrap(), mesh.bounds().unwrap());
    for i in 0..3 {
        assert!((a.0[i] - b.0[i]).abs() < 1e-3 && (a.1[i] - b.1[i]).abs() < 1e-3);
    }
}
