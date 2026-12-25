//! Ground on the first layer that no brim is laid on: what supports and
//! rafts stand on, and what is off the bed (Brim.cpp
//! `outer_inner_brim_area`, l.640-672).

use edge_clip::Join;
use edge_config::Settings;
use edge_extrusion::ExtrusionPath;
use edge_geom::{ExPolygon, Point2, Polygon, scaled};

use crate::Failure;

/// The ground the first layer of supports and rafts takes up: `islands`,
/// what the supports cover, and what each of `lines` does. A raft has no
/// islands on its first layer, only lines, which may be as far apart as
/// ten widths (`raft_first_layer_density` 10%); it is taken whole. A line
/// that closes on itself takes what is inside it too, and so the ground
/// between a small foot and the support round it, where a line or two of
/// brim would lie against both. The reference takes each contour of what a
/// line covers for solid ground (Brim.cpp `outer_inner_brim_area`,
/// `no_brim_area_support`), the inner one of a ring as well.
pub(crate) fn under_supports(
    lines: &[ExtrusionPath],
    islands: &[ExPolygon],
) -> Result<Vec<ExPolygon>, Failure> {
    let mut taken = islands.to_vec();
    let Some(widest) = (lines.iter())
        .map(|line| line.flow.spacing)
        .max_by(f64::total_cmp)
    else {
        return Ok(taken);
    };
    let centres: Vec<Vec<Point2>> = lines.iter().map(|line| line.points.clone()).collect();
    let half = scaled(widest / 2.0);
    for line in &centres {
        let covered = edge_clip::thicken(std::iter::once(line.as_slice()), half)?;
        taken.extend(covered.into_iter().map(|area| ExPolygon {
            contour: area.contour,
            holes: Vec::new(),
        }));
    }
    let raft = edge_clip::lines_outside(&centres, islands)?;
    let raft = edge_clip::thicken(raft.iter().map(Vec::as_slice), half)?;
    if !raft.is_empty() {
        taken.extend(edge_clip::closing(
            &raft,
            scaled(5.0 * widest),
            Join::MITER,
        )?);
    }
    Ok(taken)
}

/// What is round the bed (`printable_area`), and the ground on it the
/// printer keeps clear (`bed_exclude_area`), so that a brim stops at both.
/// None for a printer that does not say how large its bed is.
pub(crate) fn off_the_bed(settings: &Settings) -> Result<Vec<ExPolygon>, Failure> {
    let of = |key: &str| crate::excluded::points(settings.texts(key).unwrap_or_default());
    let bed = Polygon {
        points: (of("printable_area").iter())
            .map(|[x, y]| Point2::from_mm(*x, *y))
            .collect(),
    };
    if bed.points.len() < 3 {
        return Ok(Vec::new());
    }
    let bed = edge_clip::union_ex(&[ExPolygon {
        contour: bed,
        holes: Vec::new(),
    }])?;
    let round = edge_clip::offset(&bed, scaled(30.0), Join::MITER)?;
    let mut off = edge_clip::difference(&round, &bed)?;
    off.extend(crate::excluded::areas(&of("bed_exclude_area"))?);
    Ok(off)
}

#[cfg(test)]
mod tests {
    use super::*;
    use edge_extrusion::{Flow, Role};

    fn line(points: &[(f64, f64)]) -> ExtrusionPath {
        let points = points.iter().map(|(x, y)| Point2::from_mm(*x, *y));
        ExtrusionPath {
            points: points.collect(),
            role: Role::Support,
            flow: Flow::new(0.5, 0.2, 0.4).unwrap(),
            in_turn: false,
            part: 0,
        }
    }

    fn area(regions: &[ExPolygon]) -> f64 {
        let whole = edge_clip::union_ex(regions).unwrap();
        whole.iter().map(ExPolygon::area_mm2).sum()
    }

    #[test]
    fn a_sparse_raft_is_taken_whole_and_so_is_what_a_support_closes_round() {
        // Rows 4 mm apart, a raft: the ground between them too.
        let rows: Vec<_> = (0..6)
            .map(|row| line(&[(0.0, f64::from(row) * 4.0), (20.0, f64::from(row) * 4.0)]))
            .collect();
        let taken = area(&under_supports(&rows, &[]).unwrap());
        assert!((400.0..=412.0).contains(&taken), "{taken}");
        // A ring of support, told as an island: its middle stays free
        // unless a line closes round it.
        let ring = |half: f64| Polygon {
            points: [(-half, -half), (half, -half), (half, half), (-half, half)]
                .map(|(x, y)| Point2::from_mm(x, y))
                .into(),
        };
        let mut hole = ring(2.0);
        hole.points.reverse();
        let island = ExPolygon {
            contour: ring(4.0),
            holes: vec![hole],
        };
        let corners = [
            (-3.0, -3.0),
            (3.0, -3.0),
            (3.0, 3.0),
            (-3.0, 3.0),
            (-3.0, -3.0),
        ];
        for (lines, expected) in [
            (vec![line(&corners[..3]), line(&corners[2..4])], 48.0),
            (vec![line(&corners)], 64.0),
        ] {
            let taken = area(&under_supports(&lines, std::slice::from_ref(&island)).unwrap());
            assert!((taken - expected).abs() < 0.01, "{taken}");
        }
    }

    #[test]
    fn a_brim_has_no_ground_off_the_bed_or_where_it_is_kept_clear() {
        let settings = Settings::from_json(
            r#"{"printable_area": ["0x0", "100x0", "100x100", "0x100"],
                "bed_exclude_area": ["0x0", "18x0", "18x28", "0x28"]}"#,
        )
        .unwrap();
        let off = off_the_bed(&settings).unwrap();
        let expected = 160.0 * 160.0 - 100.0 * 100.0 + 18.0 * 28.0;
        assert!((area(&off) - expected).abs() < 0.1);
        assert!(off_the_bed(&Settings::default()).unwrap().is_empty());
    }
}
