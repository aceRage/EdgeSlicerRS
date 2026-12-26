//! How the areas of normal supports are evened out (`support_style`,
//! SupportMaterial.cpp `SupportGridPattern`).

use edge_clip::Join;
use edge_extrusion::Flow;
use edge_geom::{ExPolygon, scaled};

use crate::grid::{Grid, Squared};
use crate::{SupportError, SupportSettings, touching};

/// Notches of a snug support up to twice this wide, in mm, are filled
/// (`support_closing_radius`).
const CLOSING: f64 = 2.0;

/// The outline the areas of normal supports are given.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Outline {
    /// Squared off to a grid.
    Grid(Grid),
    /// As what is held up, narrow notches filled: closed by `closing` and
    /// the inner corners left cut over `corner`.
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
            Self::Grid(Grid::new(settings, flow))
        }
    }

    /// `area` evened out and kept off `part`; `closed` as for
    /// [`Grid::square`].
    pub fn even(
        &self,
        area: &[ExPolygon],
        part: &[ExPolygon],
        closed: bool,
    ) -> Result<Squared, SupportError> {
        match *self {
            _ if area.is_empty() => Ok(Squared::default()),
            Self::Grid(grid) => grid.square(area, part, closed),
            Self::Snug { closing, corner } => {
                let wider = edge_clip::offset(area, closing, Join::Square)?;
                let evened = edge_clip::offset(&wider, -closing, Join::Square)?;
                let evened = edge_clip::union_ex(&crate::smooth::outward(&evened, corner))?;
                if part.is_empty() {
                    return Ok(Squared {
                        laid: evened.clone(),
                        kept: evened,
                    });
                }
                // Never into a place that was not reached already: the bore
                // of a narrow tube a snug support goes round stays empty,
                // where the reference fills it. What of the part is filled
                // goes on down with the column, as there.
                let laid = touching(edge_clip::difference(&evened, part)?, area)?;
                let within = edge_clip::intersection(&evened, part)?;
                let kept = edge_clip::union_ex(&[&laid[..], &within].concat())?;
                Ok(Squared { laid, kept })
            }
        }
    }
}
