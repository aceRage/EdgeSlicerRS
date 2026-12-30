//! The few things done to flat shapes over and over (OutlineObjects.cpp).

use edge_clip::{ClipError, Join};
use edge_geom::{Coord, ExPolygon, Point2, Polygon, scaled, unscaled};

/// Outlines are simplified by this after offsets, in mm: far below what a
/// printer shows (`OUTLINE_SIMPLIFY`).
const SIMPLIFY: f64 = 0.01;
/// How far a drawn arc may be from the true one, in mm. Not as the
/// reference, whose arcs keep to 3 nm (its miter limit of 3 is handed to
/// ClipperLib as the arc's tolerance): a thousand corners round a shape's
/// point that no printer and no eye tells from these.
const ARC: f64 = 0.001;

pub(crate) const ROUND: Join = Join::Round {
    tolerance: (ARC * edge_geom::UNITS_PER_MM) as Coord,
};

pub(crate) fn area(shape: &[ExPolygon]) -> f64 {
    shape.iter().map(ExPolygon::area_mm2).sum()
}

/// Lowest and highest corner.
pub(crate) fn extents(shape: &[ExPolygon]) -> Option<(Point2, Point2)> {
    edge_text::extents(shape)
}

pub(crate) fn centre((low, high): (Point2, Point2)) -> Point2 {
    Point2 {
        x: low.x + (high.x - low.x) / 2,
        y: low.y + (high.y - low.y) / 2,
    }
}

/// Width and height in mm, nothing for nothing.
pub(crate) fn size(shape: &[ExPolygon]) -> [f64; 2] {
    extents(shape).map_or([0.0; 2], |(low, high)| {
        [unscaled(high.x - low.x), unscaled(high.y - low.y)]
    })
}

pub(crate) fn longest(shape: &[ExPolygon]) -> f64 {
    let [w, h] = size(shape);
    w.max(h)
}

pub(crate) fn simplified(shape: &[ExPolygon]) -> Result<Vec<ExPolygon>, ClipError> {
    edge_clip::simplify(shape, scaled(SIMPLIFY))
}

/// Every point put elsewhere; what is a contour and what a hole is found
/// again after it, however the rings are wound then (`flip`, `mirror_x`).
pub(crate) fn turned(
    shape: &[ExPolygon],
    to: impl Fn(Point2) -> Point2,
) -> Result<Vec<ExPolygon>, ClipError> {
    let rings: Vec<Polygon> = shape
        .iter()
        .flat_map(ExPolygon::rings)
        .map(|ring| Polygon {
            points: ring.points.iter().map(|p| to(*p)).collect(),
        })
        .collect();
    edge_clip::union_even_odd(&rings)
}

pub(crate) fn mirrored(shape: &[ExPolygon]) -> Result<Vec<ExPolygon>, ClipError> {
    turned(shape, |p| Point2 { x: -p.x, y: p.y })
}

pub(crate) fn scale(shape: &mut [ExPolygon], by: f64) {
    for region in shape {
        for ring in std::iter::once(&mut region.contour).chain(&mut region.holes) {
            for p in &mut ring.points {
                p.x = (p.x as f64 * by).round() as Coord;
                p.y = (p.y as f64 * by).round() as Coord;
            }
        }
    }
}

pub(crate) fn without_holes(shape: &[ExPolygon]) -> Result<Vec<ExPolygon>, ClipError> {
    edge_clip::union(shape.iter().map(|region| &region.contour))
}

pub(crate) fn grown_round(shape: &[ExPolygon], by: f64) -> Result<Vec<ExPolygon>, ClipError> {
    edge_clip::offset(shape, scaled(by), ROUND)
}

/// Moved inwards with sharp corners, so that a wall's inner side follows
/// the outline.
pub(crate) fn inset(shape: &[ExPolygon], by: f64) -> Result<Vec<ExPolygon>, ClipError> {
    if by <= 0.0 {
        return Ok(shape.to_vec());
    }
    edge_clip::offset(shape, -scaled(by), Join::MITER)
}

pub(crate) fn united(a: &[ExPolygon], b: &[ExPolygon]) -> Result<Vec<ExPolygon>, ClipError> {
    edge_clip::union(a.iter().chain(b).flat_map(ExPolygon::rings))
}

/// Whether a point lies in the shape, by how often its rings are crossed
/// on the way out.
pub(crate) fn contains(region: &ExPolygon, p: Point2) -> bool {
    let mut inside = false;
    for ring in region.rings() {
        let points = &ring.points;
        for (i, a) in points.iter().enumerate() {
            let b = points[(i + 1) % points.len()];
            if (a.y > p.y) != (b.y > p.y) {
                // Which side of the edge the point is on, in whole numbers.
                let side = i128::from(b.x - a.x) * i128::from(p.y - a.y)
                    - i128::from(b.y - a.y) * i128::from(p.x - a.x);
                if (side > 0) == (b.y > a.y) && side != 0 {
                    inside = !inside;
                }
            }
        }
    }
    inside
}

/// A polygon of these corners in mm.
pub(crate) fn polygon(corners: impl IntoIterator<Item = [f64; 2]>) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: corners
                .into_iter()
                .map(|[x, y]| Point2::from_mm(x, y))
                .collect(),
        },
        holes: Vec::new(),
    }
}

pub(crate) fn rectangle([x, y]: [f64; 2], [w, h]: [f64; 2]) -> ExPolygon {
    let (w, h) = (w / 2.0, h / 2.0);
    polygon([
        [x - w, y - h],
        [x + w, y - h],
        [x + w, y + h],
        [x - w, y + h],
    ])
}

pub(crate) fn square(at: [f64; 2], side: f64) -> ExPolygon {
    rectangle(at, [side, side])
}

pub(crate) fn circle([x, y]: [f64; 2], radius: f64, corners: usize) -> ExPolygon {
    polygon((0..corners).map(|i| {
        let turn = std::f64::consts::TAU * i as f64 / corners as f64;
        [x + radius * turn.cos(), y + radius * turn.sin()]
    }))
}
