use super::*;

/// A solid through rings of points (z, radius) about a point, closed flat
/// below and above.
pub(in crate::tops) fn turned(middle: [f64; 2], rings: &[(f64, f64)]) -> Mesh {
    const ROUND: u32 = 96;
    let mut mesh = Mesh::default();
    for (z, r) in rings {
        for i in 0..ROUND {
            let (sin, cos) = (f64::from(i) * std::f64::consts::TAU / f64::from(ROUND)).sin_cos();
            let p = [middle[0] + r * cos, middle[1] + r * sin, *z];
            mesh.vertices.push(p.map(|c| c as f32));
        }
    }
    for ring in 0..rings.len() as u32 - 1 {
        for i in 0..ROUND {
            let j = (i + 1) % ROUND;
            let [a, b] = [ring * ROUND + i, ring * ROUND + j];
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

/// A disc `r` wide to either side up to `rim`, and a cap `rise` high on it.
pub(in crate::tops) fn dome(rim: f64, r: f64, rise: f64) -> Mesh {
    let ball = (r * r + rise * rise) / (2.0 * rise);
    let mut rings = vec![(0.0, r)];
    for step in 0..=24 {
        let at = r * (1.0 - f64::from(step) / 24.0).max(0.004);
        rings.push((rim + rise - ball + (ball * ball - at * at).sqrt(), at));
    }
    turned([50.0, 50.0], &rings)
}

#[test]
fn a_gentle_cap_is_one_surface_to_its_rim() {
    let mesh = dome(5.0, 20.0, 1.8);
    let gentle = Model::new(&mesh).gentle(15.0).unwrap();
    assert_eq!(gentle.pieces.len(), 1);
    let whole = gentle.pieces[0].area_mm2();
    assert!((whole - 1256.0).abs() < 4.0, "{whole}");
    let steepest = gentle.facets.iter().map(|f| f.slope).fold(0.0, f64::max);
    assert!((steepest - 10.1).abs() < 0.1, "{steepest}");
    let low = gentle
        .facets
        .iter()
        .map(|f| f.low)
        .fold(f64::INFINITY, f64::min);
    assert!((low - 5.0).abs() < 1e-5);
}

/// Where a cap gets steeper than allowed its surface ends, on the very
/// line, not along the triangles.
#[test]
fn a_steeper_cap_is_gentle_up_to_where_it_reaches_the_angle() {
    // A quarter-inch rise over 15 mm: 46 degrees at the rim.
    let mesh = dome(2.0, 15.0, 6.35);
    let ball = (15.0f64.powi(2) + 6.35f64.powi(2)) / 12.7;
    for angle in [8.0f64, 15.0, 20.0] {
        let gentle = Model::new(&mesh).gentle(angle).unwrap();
        let reach = (gentle.pieces[0].area_mm2() / std::f64::consts::PI).sqrt();
        let meant = ball * angle.to_radians().sin();
        assert!((reach - meant).abs() < 0.12, "{angle}: {reach} {meant}");
        assert!(
            gentle
                .facets
                .iter()
                .all(|f| f.slope <= angle + EDGE_TOLERANCE)
        );
    }
}

#[test]
fn what_the_model_covers_or_shows_from_below_is_no_top() {
    // A disc over a disc, 3 mm apart: only the upper one's top.
    let mut mesh = turned([50.0, 50.0], &[(0.0, 10.0), (2.0, 10.0)]);
    let over = turned([50.0, 50.0], &[(5.0, 6.0), (7.0, 6.0)]);
    let from = mesh.vertices.len() as u32;
    mesh.vertices.extend(over.vertices);
    mesh.triangles
        .extend(over.triangles.iter().map(|t| t.map(|v| v + from)));
    let model = Model::new(&mesh);
    let gentle = model.gentle(15.0).unwrap();
    assert!(gentle.facets.iter().any(|f| f.high > 6.9));
    let under = gentle.facets.iter().filter(|f| f.high < 6.9);
    // The lower one's fan has triangles that reach out beside the upper.
    assert!(under.clone().all(|f| f.high > 1.9 && f.slope < 1e-6));
    let middle = Point2::from_mm(50.0, 50.0);
    assert!((model.height(middle).unwrap() - 7.0).abs() < 1e-5);
    assert!((model.height(Point2::from_mm(58.0, 50.0)).unwrap() - 2.0).abs() < 1e-5);
    assert_eq!(model.height(Point2::from_mm(61.0, 50.0)), None);
}
