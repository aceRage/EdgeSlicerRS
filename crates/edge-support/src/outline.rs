//! How the areas of normal supports are evened out (`support_style`,
//! SupportMaterial.cpp `SupportGridPattern`).

use edge_clip::Join;
use edge_extrusion::Flow;
use edge_geom::{ExPolygon, Point2, Polygon, scaled};

use crate::{GRID_MARGIN, SupportError, SupportSettings, snap};

/// Notches of a snug support up to twice this wide, in mm, are filled
/// (`support_closing_radius`).
const CLOSING: f64 = 2.0;
/// How far a grid that is turned may be off after turning there and back,
/// in scaled units (`expansion_to_propagate`).
const TURNED: i64 = 3;

/// Rounds off concave corners over `distance`. The reference does it as
/// `smooth::outward` does; for normal supports a closing by half as much
/// fills the same notches, and leaves the body nearer the reference's (the
/// 3DBenchy's 1% under it, 3% the other way).
pub(crate) fn fill_notches(
    regions: &[ExPolygon],
    distance: i64,
) -> Result<Vec<ExPolygon>, SupportError> {
    let (half, join) = (distance / 2, Join::MITER);
    Ok(edge_clip::offset(
        &edge_clip::offset(regions, half, join)?,
        -half,
        join,
    )?)
}

/// The outline the areas of normal supports are given.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Outline {
    /// Squared off to a grid `cell` wide that lies through the part's
    /// middle, turned as the supports' lines are.
    Grid { cell: i64, turn: f64 },
    /// As what is held up, narrow notches filled: closed by `closing` and
    /// the corners left cut over `corner`.
    Snug { closing: i64, corner: i64 },
}

impl Outline {
    /// Of supports whose lines are `flow`.
    pub fn new(settings: &SupportSettings, flow: &Flow) -> Self {
        if settings.snug {
            Self::Snug {
                closing: scaled(CLOSING),
                corner: flow.scaled_spacing(),
            }
        } else {
            Self::Grid {
                cell: scaled(flow.spacing + settings.base_spacing),
                turn: settings.angle.rem_euclid(90.0),
            }
        }
    }

    pub fn even(&self, regions: &[ExPolygon]) -> Result<Vec<ExPolygon>, SupportError> {
        match *self {
            _ if regions.is_empty() => Ok(Vec::new()),
            // A grid turned by a right angle is the same grid.
            Self::Grid { cell, turn: 0.0 } => snap(regions, cell),
            Self::Grid { cell, turn } => {
                // A square that is reached into by no more than the
                // rounding is not: the areas would grow a square a layer.
                let level = edge_clip::offset(&turned(regions, -turn), -TURNED, Join::MITER)?;
                Ok(edge_clip::union_ex(&turned(&snap(&level, cell)?, turn))?)
            }
            Self::Snug { closing, corner } => {
                let closed = edge_clip::offset(
                    &edge_clip::offset(regions, closing, Join::Square)?,
                    -closing,
                    Join::Square,
                )?;
                fill_notches(&closed, corner)
            }
        }
    }

    /// How far beyond an evened area lines of `flow` may reach: on a grid
    /// half a line and a little, so the outermost lines lie on it.
    pub fn reach(&self, flow: &Flow) -> i64 {
        match self {
            Self::Grid { .. } => flow.scaled_spacing() / 2 + GRID_MARGIN,
            Self::Snug { .. } => 0,
        }
    }
}

fn turned(regions: &[ExPolygon], degrees: f64) -> Vec<ExPolygon> {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let ring = |ring: &Polygon| Polygon {
        points: (ring.points.iter())
            .map(|p| {
                let (x, y) = (p.x as f64, p.y as f64);
                Point2 {
                    x: (x * cos - y * sin).round() as i64,
                    y: (x * sin + y * cos).round() as i64,
                }
            })
            .collect(),
    };
    (regions.iter())
        .map(|region| ExPolygon {
            contour: ring(&region.contour),
            holes: region.holes.iter().map(ring).collect(),
        })
        .collect()
}
