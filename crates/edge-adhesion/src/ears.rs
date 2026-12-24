//! Brim ears: round pads at the corners of the first layer alone, where a
//! part lifts first, instead of a brim all round it (`brim_type`
//! "brim_ears"; Brim.cpp `make_brim_ears_auto`), or where they were put by
//! hand ("painted"; `make_brim_ears`).

use edge_geom::{Coord, ExPolygon, Point2, Polygon, scaled};

/// How many sides a pad has (libslic3r.h `POLY_SIDE_COUNT`).
const SIDES: usize = 24;

/// A brim ear put on an object by hand (`BrimPoint`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ear {
    /// Its middle, on the bed.
    pub at: Point2,
    /// Its radius in mm.
    pub radius: f64,
}

/// Which corners an ear is put at (`brim_ears_max_angle`,
/// `brim_ears_detection_length`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corners {
    /// The widest angle, in degrees inside the part, that counts as one.
    pub max_angle: f64,
    /// How far, in mm, what is smoothed away before looking may stand
    /// off the outline; 0 looks at the outline as it is.
    pub detection_length: f64,
}

impl Ear {
    /// What it covers.
    pub fn pad(&self) -> ExPolygon {
        pad(self)
    }
}

/// A pad.
pub(crate) fn pad(ear: &Ear) -> ExPolygon {
    let points = (0..SIDES).map(|side| {
        let angle = std::f64::consts::TAU * side as f64 / SIDES as f64;
        Point2 {
            x: ear.at.x + scaled(ear.radius * angle.cos()),
            y: ear.at.y + scaled(ear.radius * angle.sin()),
        }
    });
    ExPolygon {
        contour: Polygon {
            points: points.collect(),
        },
        holes: Vec::new(),
    }
}

impl Corners {
    /// The corners of `outline`, a ring taken anticlockwise: those that
    /// stick out of it, or into it when `inward` (the part's corners in a
    /// hole of it).
    pub fn of(&self, outline: &ExPolygon, inward: bool) -> Vec<Point2> {
        let mut found = outline.contour.points.clone();
        if self.detection_length > 0.0 {
            let ring = ExPolygon {
                contour: outline.contour.clone(),
                holes: Vec::new(),
            };
            let thinned = edge_clip::simplify_rings(&[ring], scaled(self.detection_length));
            // Left as it is where that would leave less than a
            // four-cornered ring.
            if let Some(thinned) = thinned.into_iter().next()
                && thinned.contour.points.len() >= 4
            {
                found = thinned.contour.points;
            }
        }
        found.dedup();
        let count = found.len();
        if count < 3 {
            return Vec::new();
        }
        // The turn at a corner, from straight on, that is sharp enough.
        let least = (180.0 - self.max_angle).to_radians().max(0.0);
        let sign = if inward { -1.0 } else { 1.0 };
        let step = |from: Point2, to: Point2| -> (f64, f64) {
            let units = |a: Coord, b: Coord| (b - a) as f64;
            (units(from.x, to.x), units(from.y, to.y))
        };
        (0..count)
            .filter(|&at| {
                let here = found[at];
                let (ax, ay) = step(found[(at + count - 1) % count], here);
                let (bx, by) = step(here, found[(at + 1) % count]);
                let turn = (ax * by - ay * bx).atan2(ax * bx + ay * by);
                sign * turn > least.max(1e-9)
            })
            .map(|at| found[at])
            .collect()
    }
}

/// Where an ear put by hand at `from` goes on `outline`, a first layer
/// shrunk from `footprint`: the nearest place on what is left of the island
/// it was put on (Brim.cpp `closest_point_on_matching_island`). That is the
/// one whose outline is nearest, the way out of an island being its outline.
pub(crate) fn on_outline(
    outline: &[ExPolygon],
    footprint: &[ExPolygon],
    from: Point2,
) -> Result<Point2, edge_clip::ClipError> {
    let far = |island: &ExPolygon| {
        let on = nearest_on(std::slice::from_ref(island), from);
        ((on.x - from.x) as f64).hypot((on.y - from.y) as f64)
    };
    let island = (footprint.iter()).min_by(|a, b| far(a).total_cmp(&far(b)));
    if let Some(island) = island {
        let left = edge_clip::intersection(outline, std::slice::from_ref(island))?;
        if !left.is_empty() {
            return Ok(nearest_on(&left, from));
        }
    }
    Ok(nearest_on(outline, from))
}

/// The point of the outlines of `regions` nearest `from`; `from` itself
/// when there are none.
pub fn nearest_on(regions: &[ExPolygon], from: Point2) -> Point2 {
    let mut nearest = (f64::INFINITY, from);
    for ring in regions.iter().flat_map(ExPolygon::rings) {
        for (at, &a) in ring.points.iter().enumerate() {
            let b = ring.points[(at + 1) % ring.points.len()];
            let (vx, vy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
            let (px, py) = ((from.x - a.x) as f64, (from.y - a.y) as f64);
            let long = vx * vx + vy * vy;
            let t = if long > 0.0 {
                ((px * vx + py * vy) / long).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let far = (px - t * vx).hypot(py - t * vy);
            if far < nearest.0 {
                let on = Point2 {
                    x: a.x + (t * vx).round() as Coord,
                    y: a.y + (t * vy).round() as Coord,
                };
                nearest = (far, on);
            }
        }
    }
    nearest.1
}
