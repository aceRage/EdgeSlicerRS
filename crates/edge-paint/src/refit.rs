//! What is too narrow for the line it would be laid in, given to the
//! filament beside it.

use std::collections::BTreeMap;

use edge_clip::{ClipError, Join, difference, intersection, offset, offset2, opening, union_ex};
use edge_geom::{Coord, ExPolygon};
use rayon::prelude::*;

use crate::Share;

/// How wide an area has to be for walls to go round it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Least {
    pub width: Coord,
    /// The same for an island smaller than `short`, in mm², which gets a
    /// slightly thinner wall.
    pub narrow: Coord,
    pub short: f64,
}

/// Shares each layer out anew where the nozzle of a colour cannot lay it:
/// a part of a colour narrower than `least` says of it is taken back by the
/// part's own filament, and a part of that one (colour 0) narrower than its
/// own by the colour beside it with the finest line. A colour `least` does
/// not name has room everywhere. Whether anything changed hands.
///
/// Not as the reference, which drops a colour narrower than half a line and
/// leaves the rest to walls that lay nothing below a whole one: a stripe
/// 0.6 mm wide in a filament on a 0.8 mm nozzle is a slot in the part there,
/// as deep as the paint goes.
pub fn refit(
    outlines: &[&[ExPolygon]],
    shares: &mut [Vec<Share>],
    least: &BTreeMap<usize, Least>,
) -> Result<bool, ClipError> {
    let changed: Vec<bool> = (shares.par_iter_mut().zip(outlines))
        .map(|(shares, outline)| layer(outline, shares, least))
        .collect::<Result<_, _>>()?;
    Ok(changed.contains(&true))
}

/// What of `area` no wall fits in; not the tips of corners.
fn narrow(area: &[ExPolygon], least: Least) -> Result<Vec<ExPolygon>, ClipError> {
    let mut lost = Vec::new();
    for island in area {
        let short = island.area_mm2() < least.short;
        let island = std::slice::from_ref(island);
        let width = if short { least.narrow } else { least.width };
        // A hair less than half a line, as an area just as wide as one is
        // laid.
        let half = width / 2 - 100;
        if half > 0 {
            let fits = offset2(island, -half, half, Join::MITER)?;
            let left = difference(island, &fits)?;
            lost.extend(opening(&left, width / 8, Join::MITER)?);
        }
    }
    Ok(lost)
}

fn layer(
    outline: &[ExPolygon],
    shares: &mut Vec<Share>,
    least: &BTreeMap<usize, Least>,
) -> Result<bool, ClipError> {
    /// How near two areas are that touch, in nanometres.
    const TOUCH: Coord = 10_000;
    if shares.iter().all(|(colour, _)| *colour == 0) {
        return Ok(false);
    }
    let mut changed = false;
    for (colour, own) in shares.iter_mut().filter(|(colour, _)| *colour > 0) {
        let Some(least) = least.get(&usize::from(*colour)) else {
            continue;
        };
        let lost = narrow(own, *least)?;
        if !lost.is_empty() {
            *own = difference(own, &lost)?;
            changed = true;
        }
    }
    if let Some(own) = least.get(&0) {
        let painted: Vec<ExPolygon> = (shares.iter().filter(|(colour, _)| *colour > 0))
            .flat_map(|(_, own)| own.iter().cloned())
            .collect();
        let lost = narrow(&difference(outline, &painted)?, *own)?;
        // The finest first; one that has room everywhere before all.
        let finer = |colour: u8| least.get(&usize::from(colour)).map_or(0, |of| of.width);
        let mut order: Vec<usize> = (0..shares.len())
            .filter(|at| shares[*at].0 > 0 && finer(shares[*at].0) < own.width)
            .collect();
        order.sort_by_key(|at| (finer(shares[*at].0), shares[*at].0));
        for piece in lost {
            let grown = offset(std::slice::from_ref(&piece), TOUCH, Join::MITER)?;
            for &at in &order {
                if intersection(&grown, &shares[at].1)?.is_empty() {
                    continue;
                }
                let mut wider = std::mem::take(&mut shares[at].1);
                wider.push(piece);
                shares[at].1 = union_ex(&wider)?;
                changed = true;
                break;
            }
        }
    }
    shares.retain(|(_, own)| !own.is_empty());
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use edge_geom::{Point2, Polygon, scaled};

    use super::*;

    fn block(x0: f64, x1: f64) -> ExPolygon {
        let points = [(x0, 0.0), (x1, 0.0), (x1, 10.0), (x0, 10.0)]
            .map(|(x, y)| Point2::from_mm(x, y))
            .to_vec();
        ExPolygon {
            contour: Polygon { points },
            holes: Vec::new(),
        }
    }

    fn least<const N: usize>(widths: [f64; N]) -> BTreeMap<usize, Least> {
        (widths.into_iter().enumerate())
            .map(|(colour, width)| {
                let own = Least {
                    width: scaled(width),
                    narrow: scaled(0.9 * width),
                    short: 7.8,
                };
                (colour, own)
            })
            .collect()
    }

    fn areas(shares: &[Share]) -> Vec<(u8, f64)> {
        (shares.iter())
            .map(|(colour, own)| {
                let area: f64 = own.iter().map(ExPolygon::area_mm2).sum();
                (*colour, (area * 100.0).round() / 100.0)
            })
            .collect()
    }

    #[test]
    fn a_stripe_no_line_fits_in_is_the_parts_own() {
        let outline = [block(0.0, 20.0)];
        let least = least([0.42, 0.82, 0.42]);
        let mut shares = vec![vec![
            (1, vec![block(3.0, 3.6), block(8.0, 8.82)]),
            (2, vec![block(14.0, 14.6)]),
        ]];
        assert!(refit(&[&outline], &mut shares, &least).unwrap());
        assert_eq!(areas(&shares[0]), [(1, 8.2), (2, 6.0)]);
        assert!(!refit(&[&outline], &mut shares, &least).unwrap());
        // A short one a little narrower than a line gets a thinner line.
        let mut shares = vec![vec![(1, vec![block(3.0, 3.77), block(8.0, 8.79)])]];
        assert!(refit(&[&outline], &mut shares, &least).unwrap());
        assert_eq!(areas(&shares[0]), [(1, 7.7)]);
        // Nothing is said of a colour that has room everywhere.
        let mut shares = vec![vec![(1, vec![block(3.0, 3.6)])]];
        assert!(!refit(&[&outline], &mut shares, &BTreeMap::new()).unwrap());
    }

    #[test]
    fn what_is_left_between_two_colours_goes_to_the_finer() {
        // 0.6 mm of a part from a 0.8 mm nozzle.
        let outline = [block(0.0, 20.0)];
        let least = least([0.82, 0.82, 0.42]);
        let mut shares = vec![vec![
            (1, vec![block(2.0, 9.4)]),
            (2, vec![block(10.0, 15.0)]),
        ]];
        assert!(refit(&[&outline], &mut shares, &least).unwrap());
        assert_eq!(areas(&shares[0]), [(1, 74.0), (2, 56.0)]);
        // A colour that has no more room for it than the part leaves it.
        let mut shares = vec![vec![(1, vec![block(2.0, 9.4), block(10.0, 15.0)])]];
        assert!(!refit(&[&outline], &mut shares, &least).unwrap());
    }
}
