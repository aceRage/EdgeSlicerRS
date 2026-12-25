//! What a printer's bed is marked with (PartPlate.cpp
//! `calc_exclude_triangles`, `update_extruder_only_triangles`): the ground
//! it keeps clear, and the strips only one of its nozzles reaches.

use edge_config::Settings;
use edge_geom::{ExPolygon, Point2, Polygon, unscaled};

use crate::Failure;

/// Regions in convex pieces, each its corners in mm.
pub type Pieces = Vec<Vec<[f64; 2]>>;

/// The marks of a bed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BedMarks {
    /// What nothing may stand on (`bed_exclude_area`).
    pub excluded: Pieces,
    /// What only one nozzle reaches, with that nozzle, counting from 1.
    pub one_nozzle: Vec<(usize, Pieces)>,
}

/// The marks of the bed of a printer's settings.
pub fn bed_marks(settings: &Settings) -> Result<BedMarks, Failure> {
    let excluded = crate::excluded::points(settings.texts("bed_exclude_area").unwrap_or_default());
    let mut one_nozzle = Vec::new();
    for (nozzle, alone) in crate::reach::alone(settings)? {
        one_nozzle.push((nozzle + 1, convex(&alone)?));
    }
    Ok(BedMarks {
        excluded: convex(&crate::excluded::areas(&excluded)?)?,
        one_nozzle,
    })
}

/// Cut level with each of its corners a region falls into pieces of three
/// or four corners.
fn convex(regions: &[ExPolygon]) -> Result<Pieces, Failure> {
    let mut pieces = Vec::new();
    for region in regions {
        let rings = || std::iter::once(&region.contour).chain(&region.holes);
        let corners = || rings().flat_map(|ring| &ring.points);
        let (Some(left), Some(right)) =
            (corners().map(|p| p.x).min(), corners().map(|p| p.x).max())
        else {
            continue;
        };
        let mut heights: Vec<_> = corners().map(|p| p.y).collect();
        heights.sort_unstable();
        heights.dedup();
        for level in heights.windows(2) {
            let band = ExPolygon {
                contour: Polygon {
                    points: vec![
                        Point2 {
                            x: left,
                            y: level[0],
                        },
                        Point2 {
                            x: right,
                            y: level[0],
                        },
                        Point2 {
                            x: right,
                            y: level[1],
                        },
                        Point2 {
                            x: left,
                            y: level[1],
                        },
                    ],
                },
                holes: Vec::new(),
            };
            let cut = edge_clip::intersection(std::slice::from_ref(region), &[band])?;
            pieces.extend(cut.into_iter().map(|piece| {
                (piece.contour.points.iter())
                    .map(|p| [unscaled(p.x), unscaled(p.y)])
                    .collect()
            }));
        }
    }
    Ok(pieces)
}

#[cfg(test)]
mod tests {
    use edge_config::Value;

    use super::*;

    fn area(piece: &[[f64; 2]]) -> f64 {
        let next = piece.iter().cycle().skip(1);
        let sum: f64 = (piece.iter().zip(next))
            .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
            .sum();
        sum.abs() / 2.0
    }

    #[test]
    fn a_bed_is_marked_where_it_is_kept_clear_and_where_one_nozzle_prints() {
        let mut own = Settings::default();
        let mut many = |key: &str, values: &[&str]| {
            let values = values.iter().map(|value| (*value).to_owned()).collect();
            own.insert(key, Value::Many(values));
        };
        many("printable_area", &["0x0", "350x0", "350x320", "0x320"]);
        many("nozzle_diameter", &["0.4", "0.4"]);
        many(
            "extruder_printable_area",
            &["0x0,325x0,325x320,0x320", "25x0,350x0,350x320,0x320"],
        );
        // An L: 40 x 10 and 10 x 20 on it.
        many(
            "bed_exclude_area",
            &["0x0", "40x0", "40x10", "10x10", "10x30", "0x30"],
        );
        let marks = bed_marks(&own).unwrap();
        assert_eq!(marks.excluded.len(), 2);
        let ground: f64 = marks.excluded.iter().map(|piece| area(piece)).sum();
        assert!((ground - 600.0).abs() < 1e-6, "{ground}");
        // The left nozzle's is a triangle, the right one's a strip.
        let [(1, left), (2, right)] = marks.one_nozzle.as_slice() else {
            panic!("{:?}", marks.one_nozzle);
        };
        assert_eq!((left.len(), left[0].len()), (1, 3));
        assert!((area(&left[0]) - 4000.0).abs() < 1e-3);
        assert!((area(&right[0]) - 8000.0).abs() < 1e-3);
        assert_eq!(
            bed_marks(&Settings::default()).unwrap(),
            BedMarks::default()
        );
    }
}
