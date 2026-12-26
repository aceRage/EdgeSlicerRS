//! Curved text ("Curve", EmbossBend.cpp and EmbossBendSurface.cpp): flat,
//! projected onto a surface, and set letter by letter on one, after the
//! reference's own checks of it.

use std::f64::consts::PI;

use edge_3mf::EmbossBend;
use edge_engine::{PartKind, emboss};

mod emboss_common;
use emboss_common::*;

fn angle(degrees: f32, inside: bool, rigid: bool) -> EmbossBend {
    EmbossBend {
        angle: Some(degrees),
        radius: None,
        inside,
        rigid,
    }
}

fn radius(mm: f32, inside: bool, rigid: bool) -> EmbossBend {
    EmbossBend {
        angle: None,
        radius: Some(mm),
        inside,
        rigid,
    }
}

#[test]
fn a_curve_of_nothing_is_the_straight_text() {
    let font = nanum();
    let config = config("Curved");
    let make = |curve: Option<&EmbossBend>| {
        emboss::emboss_bent(fonts(&font), &config, curve, 1.0, PartKind::Normal, None).unwrap()
    };
    let straight = make(None);
    let none = angle(0.0, false, false);
    let same = make(Some(&none)).mesh;
    assert_eq!(same.vertices, straight.mesh.vertices);
    assert_eq!(same.triangles, straight.mesh.triangles);
    assert_eq!(
        emboss::text_arc(fonts(&font), &config, &none).unwrap(),
        None
    );
    // As much material rigid as straight; the letters are only moved.
    let rigid = make(Some(&angle(120.0, false, true)));
    assert!(closed(&rigid.mesh));
    assert!((volume(&rigid.mesh) / volume(&straight.mesh) - 1.0).abs() < 2e-3);
    let arch = make(Some(&angle(180.0, false, false)));
    let smile = make(Some(&angle(180.0, true, false)));
    assert!(closed(&arch.mesh) && closed(&smile.mesh));
    let arc = emboss::text_arc(fonts(&font), &config, &angle(180.0, false, false))
        .unwrap()
        .unwrap();
    assert!((arc.angle_deg - 180.0).abs() < 1e-6);
    let (low, _) = arch.mesh.bounds().unwrap();
    let (_, high) = smile.mesh.bounds().unwrap();
    // Half a circle: the ends hang, or stand, by about the radius.
    assert!(f64::from(-low[1]) > arc.radius_mm * 0.9);
    assert!(f64::from(high[1]) > arc.radius_mm * 0.9);
}

#[test]
fn projected_onto_a_ball_it_follows_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut on = placed(dir.path(), &sphere(30.0, 180));
    let (_, surface) = on.frame([0.0, -30.0, 0.0], [0.0, -1.0, 0.0]);
    let font = nanum();
    let made = emboss::emboss_bent(
        fonts(&font),
        &config("Curved"),
        Some(&angle(150.0, false, false)),
        1.0,
        PartKind::Normal,
        Some(&surface),
    )
    .unwrap();
    assert!(closed(&made.mesh));
    for v in &made.mesh.vertices {
        let [x, y, z] = v.map(f64::from);
        // From the ball's own facets to 1 mm further along the text's Z.
        let out = (x * x + y * y + (z + 30.0).powi(2)).sqrt() - 30.0;
        assert!((-0.05..=1.01).contains(&out), "{out}");
    }
}

#[test]
fn letters_go_round_a_middle_on_a_ball() {
    let dir = tempfile::tempdir().unwrap();
    let ball = 30.0;
    let mut on = placed(dir.path(), &sphere(ball, 180));
    let (_, surface) = on.frame([0.0, -ball, 0.0], [0.0, -1.0, 0.0]);
    let font = nanum();
    let config = config("HHHHHHHH");
    for rigid in [true, false] {
        for degrees in [120.0, 270.0] {
            let (made, arc) = emboss::emboss_on_arc(
                fonts(&font),
                &config,
                &angle(degrees, false, rigid),
                1.0,
                PartKind::Normal,
                &surface,
            )
            .unwrap();
            assert!(closed(&made.mesh));
            assert!(!arc.limited);
            assert!((arc.span_deg - f64::from(degrees)).abs() < 1.0, "{arc:?}");
            for v in &made.mesh.vertices {
                let [x, y, z] = v.map(f64::from);
                let out = (x * x + y * y + (z + ball).powi(2)).sqrt() - ball;
                assert!((-0.05..=1.03).contains(&out), "{out}");
            }
            // The middle is on the ball, under the text for an arch, and
            // the circle as far from it as the radius says.
            let c = [arc.center[0], arc.center[1], arc.center[2] + ball];
            assert!((c[0].hypot(c[1]).hypot(c[2]) - ball).abs() < 0.03);
            assert!(c[1] < 0.0 && c[0].abs() < 0.05);
            for (p, _) in arc.circle.iter().flatten() {
                let q = [p[0], p[1], p[2] + ball];
                let cos = (c[0] * q[0] + c[1] * q[1] + c[2] * q[2]) / ball / ball;
                assert!((cos.clamp(-1.0, 1.0).acos() * ball - arc.radius_mm).abs() < 0.1);
            }
            // The text's length round the circle's own radius is the
            // angle asked for.
            let flat = emboss::text_arc(fonts(&font), &config, &angle(degrees, false, rigid))
                .unwrap()
                .unwrap();
            let around = (arc.radius_mm / ball).sin() * ball;
            assert!((around / flat.radius_mm - 1.0).abs() < 0.01);
        }
    }
}

#[test]
fn letters_go_round_the_wall_of_a_cup() {
    let dir = tempfile::tempdir().unwrap();
    let cup = 25.0;
    let mut on = placed(dir.path(), &cylinder(cup, 140.0, 360));
    let (_, surface) = on.frame([0.0, -cup, 70.0], [0.0, -1.0, 0.0]);
    let font = nanum();
    for inside in [false, true] {
        let (made, arc) = emboss::emboss_on_arc(
            fonts(&font),
            &config("HHHHHHHH"),
            &radius(30.0, inside, true),
            1.0,
            PartKind::Normal,
            &surface,
        )
        .unwrap();
        assert!(closed(&made.mesh));
        assert!((arc.radius_mm - 30.0).abs() < 1e-9 && !arc.limited);
        // Unrolled, the circle is a flat one of 30 mm.
        let unroll = |p: [f64; 3]| [cup * p[0].atan2(p[2] + cup), p[1]];
        let c = unroll(arc.center);
        assert!((c[1].abs() - 30.0).abs() < 0.1 && (c[1] > 0.0) == inside);
        for (p, _) in arc.circle.iter().flatten() {
            let q = unroll(*p);
            assert!(((q[0] - c[0]).hypot(q[1] - c[1]) - 30.0).abs() < 0.1);
        }
        let mut round: f64 = 0.0;
        for v in &made.mesh.vertices {
            let [x, _, z] = v.map(f64::from);
            let out = x.hypot(z + cup) - cup;
            assert!((-0.03..=1.03).contains(&out), "{out}");
            round = round.max(x.atan2(z + cup));
        }
        assert!(round > PI / 6.0);
    }
}

#[test]
fn what_does_not_fit_is_held_back_and_said() {
    let dir = tempfile::tempdir().unwrap();
    let mut on = placed(dir.path(), &sphere(30.0, 90));
    let (_, surface) = on.frame([0.0, -30.0, 0.0], [0.0, -1.0, 0.0]);
    let font = nanum();
    // A radius the text would go round more than once.
    let (_, arc) = emboss::emboss_on_arc(
        fonts(&font),
        &config("HHHHHHHH"),
        &radius(4.0, false, false),
        1.0,
        PartKind::Normal,
        &surface,
    )
    .unwrap();
    assert!(
        arc.limited && arc.radius_mm > 4.0 && arc.span_deg <= 360.0,
        "{arc:?}"
    );
    // An arc wider than the ball is round: the widest there is.
    let (made, arc) = emboss::emboss_on_arc(
        fonts(&font),
        &config("HHHHHHHH"),
        &angle(5.0, false, false),
        1.0,
        PartKind::Normal,
        &surface,
    )
    .unwrap();
    assert!(arc.limited, "{arc:?}");
    assert!(closed(&made.mesh));
}
