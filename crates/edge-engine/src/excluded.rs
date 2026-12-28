//! The parts of the bed a printer keeps clear (`bed_exclude_area`), read as
//! the reference reads them for its checks and its arranger alike.
//!
//! Ported from PrintConfig.cpp (`bed_exclude_area_is_rectangles`,
//! `is_valid_bed_exclude_area`, `bed_exclude_area_polygons`,
//! `bed_exclude_area_boxes`).

use edge_config::{Settings, Value};
use edge_geom::{ExPolygon, Point2, Polygon, unscaled};

use crate::{Failure, Model};

/// Less than this apart is the same place (`EPSILON`), in mm.
const EPSILON: f64 = 1e-4;

/// The points of a `bed_exclude_area`, each text one of them or several
/// with commas between, in mm. Fewer than three exclude nothing.
pub(crate) fn points(texts: &[String]) -> Vec<[f64; 2]> {
    let points: Vec<[f64; 2]> = (texts.iter())
        .flat_map(|text| text.split(','))
        .filter_map(|point| {
            let (x, y) = point.trim().split_once('x')?;
            Some([x.trim().parse().ok()?, y.trim().parse().ok()?])
        })
        .collect();
    match points.len() {
        0..3 => Vec::new(),
        _ => points,
    }
}

fn box_of(points: &[[f64; 2]]) -> [f64; 4] {
    let start = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    points.iter().fold(start, |b, [x, y]| {
        [b[0].min(*x), b[1].min(*y), b[2].max(*x), b[3].max(*y)]
    })
}

fn is_empty(b: [f64; 4]) -> bool {
    b[2] - b[0] < EPSILON || b[3] - b[1] < EPSILON
}

/// Four points that are a rectangle's corners, in any order, or that take
/// up no ground (vendors fill their lists up with such).
fn is_rectangle(group: &[[f64; 2]]) -> bool {
    let b = box_of(group);
    if is_empty(b) {
        return true;
    }
    let mut used = [false; 4];
    for [x, y] in group {
        let near = |a: f64, b: f64| (a - b).abs() < EPSILON;
        let (right, back) = (near(*x, b[2]), near(*y, b[3]));
        if !(right || near(*x, b[0])) || !(back || near(*y, b[1])) {
            return false;
        }
        used[usize::from(right) + 2 * usize::from(back)] = true;
    }
    used == [true; 4]
}

/// The list as rectangles of four points each, where every four are one;
/// what is over at the end is left out.
fn rectangles(points: &[[f64; 2]]) -> Option<Vec<[f64; 4]>> {
    let (groups, _) = points.as_chunks::<4>();
    (!groups.is_empty() && groups.iter().all(|group| is_rectangle(group)))
        .then(|| groups.iter().map(|group| box_of(group)).collect())
}

/// Any other list is one outline, which may go round a hole and back. One
/// that crosses itself excludes nothing, as it cannot be told what it means.
fn outline(points: &[[f64; 2]]) -> Result<Vec<ExPolygon>, Failure> {
    let mut contour = Polygon {
        points: (points.iter())
            .map(|[x, y]| Point2::from_mm(*x, *y))
            .collect(),
    };
    let signed = contour.signed_area_mm2();
    if signed < 0.0 {
        contour.points.reverse();
    }
    let filled = edge_clip::union_ex(&[ExPolygon {
        contour,
        holes: Vec::new(),
    }])?;
    let ground = |area: &ExPolygon| {
        area.contour.signed_area_mm2().abs()
            - (area.holes.iter())
                .map(|hole| hole.signed_area_mm2().abs())
                .sum::<f64>()
    };
    let area: f64 = filled.iter().map(ground).sum();
    let simple = signed != 0.0 && (signed.abs() - area).abs() <= 1e-7 * area;
    Ok(if simple { filled } else { Vec::new() })
}

/// PrintConfig.cpp `is_valid_bed_exclude_area`: whether a
/// `bed_exclude_area` says what is excluded. One of fewer than two points
/// excludes nothing, as `0x0` in most printers' presets.
pub fn is_valid_excluded(texts: &[String]) -> bool {
    let count = texts.iter().flat_map(|text| text.split(',')).count();
    let points = points(texts);
    count < 2
        || (!points.is_empty() && areas(&points).is_ok_and(|areas| !areas.is_empty()))
        || rectangles(&points).is_some()
}

impl Model {
    /// Lets go of an excluded area of the project's settings that crosses
    /// itself or takes no ground, as the reference does when it opens a
    /// project (Plater.cpp l.16072); whether there was one.
    pub fn drop_invalid_excluded(&mut self) -> bool {
        const KEY: &str = "bed_exclude_area";
        let Some(own) = self.underlying() else {
            return false;
        };
        if is_valid_excluded(own.texts(KEY).unwrap_or_default()) {
            return false;
        }
        // The default: nothing is excluded.
        let mut own = Settings::clone(own);
        own.insert(KEY, Value::Many(vec!["0x0".to_owned()]));
        self.set_underlying(own);
        true
    }
}

/// The excluded ground.
pub(crate) fn areas(points: &[[f64; 2]]) -> Result<Vec<ExPolygon>, Failure> {
    if points.is_empty() {
        return Ok(Vec::new());
    }
    let Some(rectangles) = rectangles(points) else {
        return outline(points);
    };
    Ok((rectangles.into_iter())
        .filter(|b| !is_empty(*b))
        .map(|b| ExPolygon {
            contour: Polygon {
                points: [[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]]]
                    .map(|[x, y]| Point2::from_mm(x, y))
                    .into(),
            },
            holes: Vec::new(),
        })
        .collect())
}

/// Whether `outline` lies on ground the printer keeps clear.
pub(crate) fn meets(settings: &Settings, outline: Polygon) -> Result<bool, Failure> {
    let excluded = areas(&points(
        settings.texts("bed_exclude_area").unwrap_or_default(),
    ))?;
    let outline = [ExPolygon {
        contour: outline,
        holes: Vec::new(),
    }];
    Ok(!excluded.is_empty() && !edge_clip::intersection(&excluded, &outline)?.is_empty())
}

/// The boxes the arranger keeps clear of, min x, min y, max x, max y in mm:
/// a list's rectangles, those without ground included, as there; else the
/// box round each piece of the outline, one with a hole cut first into
/// strips between the heights of its corners.
pub(crate) fn boxes(points: &[[f64; 2]]) -> Result<Vec<[f64; 4]>, Failure> {
    if points.is_empty() {
        return Ok(Vec::new());
    }
    if let Some(rectangles) = rectangles(points) {
        return Ok(rectangles);
    }
    let mut out = Vec::new();
    for area in outline(points)? {
        let mm = |ring: &Polygon| -> Vec<[f64; 2]> {
            (ring.points.iter())
                .map(|p| [unscaled(p.x), unscaled(p.y)])
                .collect()
        };
        if area.holes.is_empty() {
            out.push(box_of(&mm(&area.contour)));
            continue;
        }
        let rings: Vec<Vec<[f64; 2]>> = (std::iter::once(&area.contour).chain(&area.holes))
            .map(mm)
            .collect();
        let mut heights: Vec<f64> = rings.iter().flatten().map(|p| p[1]).collect();
        heights.sort_by(f64::total_cmp);
        heights.dedup();
        let edges: Vec<([f64; 2], [f64; 2])> = (rings.iter())
            .flat_map(|ring| (0..ring.len()).map(|i| (ring[i], ring[(i + 1) % ring.len()])))
            .filter(|(a, b)| a[1] != b[1])
            .collect();
        for pair in heights.windows(2) {
            let (low, high) = (pair[0], pair[1]);
            let across = |(a, b): ([f64; 2], [f64; 2]), y: f64| {
                a[0] + (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1])
            };
            let mut crossing: Vec<([f64; 2], [f64; 2])> = (edges.iter().copied())
                .filter(|(a, b)| a[1].min(b[1]) <= low && a[1].max(b[1]) >= high)
                .collect();
            let middle = 0.5 * (low + high);
            crossing.sort_by(|a, b| across(*a, middle).total_cmp(&across(*b, middle)));
            for sides in crossing.as_chunks::<2>().0 {
                let [left, right] = *sides;
                let corners = [
                    [across(left, low), low],
                    [across(right, low), low],
                    [across(right, high), high],
                    [across(left, high), high],
                ];
                if across(right, middle) > across(left, middle) {
                    out.push(box_of(&corners));
                }
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Vec<[f64; 2]> {
        points(&[text.to_owned()])
    }

    #[test]
    fn a_projects_crossed_area_is_let_go_of_and_a_good_one_kept() {
        let project = |area: &str| {
            let json = format!(r#"{{"bed_exclude_area": [{area}]}}"#);
            let mut model = Model::new();
            model.set_underlying(Settings::from_json(&json).unwrap());
            let dropped = model.drop_invalid_excluded();
            let own = model.underlying().unwrap();
            (dropped, own.texts("bed_exclude_area").unwrap().join(","))
        };
        let strip = r#""0x0", "6x0", "6x100", "0x100""#;
        assert_eq!(project(strip), (false, "0x0,6x0,6x100,0x100".to_owned()));
        assert_eq!(project(r#""0x0""#), (false, "0x0".to_owned()));
        let crossed = r#""0x0", "6x0", "1x100", "6x100""#;
        assert_eq!(project(crossed), (true, "0x0".to_owned()));
        assert!(!Model::new().drop_invalid_excluded());
    }

    #[test]
    fn an_outline_that_crosses_itself_is_not_one() {
        let valid = |text: &str| is_valid_excluded(&[text.to_owned()]);
        // A strip, and the same corners typed in the wrong order.
        assert!(valid("0x0,6x0,8x220,1x220"));
        assert!(!valid("0x0,6x0,1x220,6x220"));
        // No ground, and two points.
        assert!(!valid("0x0,5x5,10x10") && !valid("0x0,5x5"));
        // Nothing, as most presets have it, and a list of rectangles.
        assert!(valid("0x0") && valid("") && valid("0x0,18x0,18x28,0x28,0x0,0x0,0x0,0x0"));
    }

    #[test]
    fn a_list_of_rectangles_is_a_box_to_each() {
        // The Qidi X-Max 4's: all 29 points in one text, some only to fill up.
        let boxes = boxes(&read(
            "0x0, 16x0, 16x13, 0x13, 0x0, 0x0, 0x0, 0x0, 0x13, 6x13, 6x23, 0x23, 0x13, 0x13, \
             0x13, 0x13, 0x387, 53x387, 53x390, 0x390, 0x387, 0x387, 0x397, 0x390, 338x390, \
             338x384, 390x384, 390x390, 0x390",
        ))
        .unwrap();
        let ground: Vec<[f64; 4]> = (boxes.iter().copied()).filter(|b| !is_empty(*b)).collect();
        assert_eq!(boxes.len(), 7);
        assert_eq!(
            ground,
            [
                [0.0, 0.0, 16.0, 13.0],
                [0.0, 13.0, 6.0, 23.0],
                [0.0, 387.0, 53.0, 390.0],
                [338.0, 384.0, 390.0, 390.0],
            ]
        );
    }

    #[test]
    fn a_ring_round_the_bed_leaves_its_middle_free() {
        // Along the edge, in by a connector, round the other way and back.
        let ring = read("0x0, 100x0, 100x100, 0x100, 0x0, 5x5, 5x95, 95x95, 95x5, 5x5");
        assert_eq!(
            boxes(&ring).unwrap(),
            [
                [0.0, 0.0, 100.0, 5.0],
                [0.0, 5.0, 5.0, 95.0],
                [95.0, 5.0, 100.0, 95.0],
                [0.0, 95.0, 100.0, 100.0],
            ]
        );
        assert_eq!(areas(&ring).unwrap()[0].holes.len(), 1);
    }

    #[test]
    fn an_outline_that_crosses_itself_and_a_lone_point_exclude_nothing() {
        for text in ["0x0,6x0,1x220,6x220", "0x0", ""] {
            assert!(boxes(&read(text)).unwrap().is_empty(), "{text}");
            assert!(areas(&read(text)).unwrap().is_empty(), "{text}");
        }
    }
}
