//! What is too narrow for the line it would be laid in, given to the
//! filament beside it.

use std::collections::{BTreeMap, BTreeSet};

use edge_clip::{ClipError, Join, difference, intersection, offset, offset2, opening, union_ex};
use edge_geom::{Coord, ExPolygon};
use rayon::prelude::*;

use crate::Share;

/// How near two areas are that touch, in nanometres.
const TOUCH: Coord = 10_000;

/// How wide an area has to be for walls to go round it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Least {
    pub width: Coord,
    /// The same for an island smaller than `short`, in mm², which gets a
    /// slightly thinner wall.
    pub narrow: Coord,
    pub short: f64,
}

/// What of a layer, by its place, is laid with a colour without being painted
/// in it.
pub type Beside<'a> = dyn Fn(usize, usize) -> Vec<ExPolygon> + Sync + 'a;

/// Shares each layer out anew where the nozzle of a colour cannot lay it: a
/// part of a filament's narrower than `least` says of it goes to one beside
/// it that lays it together with what it has there: the part's own (colour
/// 0) before all, then the one with the finest line. Where none does, it
/// stays as it is painted. A colour `least` does not name has room
/// everywhere, and one in `same` prints as the part does and is all one with
/// it. `beside` has what else of a layer, by its place, is laid with a
/// colour: parts that print in its filament themselves. Whether anything
/// changed hands.
///
/// Not as the reference, which drops a colour narrower than half a line and
/// leaves the rest to walls that lay nothing below a whole one: a stripe
/// 0.3 mm wide from a 0.4 mm nozzle, or 0.6 mm from a 0.8 mm one, is a slot
/// in the part there, as deep as the paint goes.
pub fn refit(
    outlines: &[&[ExPolygon]],
    shares: &mut [Vec<Share>],
    least: &BTreeMap<usize, Least>,
    same: &BTreeSet<usize>,
    beside: &Beside,
) -> Result<bool, ClipError> {
    let changed: Vec<bool> = (shares.par_iter_mut().zip(outlines))
        .enumerate()
        .map(|(at, (shares, outline))| {
            let beside = |colour: u8| beside(at, usize::from(colour));
            let (as_own, mut others): (Vec<Share>, Vec<Share>) = (std::mem::take(shares))
                .into_iter()
                .partition(|(colour, _)| *colour == 0 || same.contains(&usize::from(*colour)));
            // Where faces of two colours lie over each other the later has
            // it, as when the shares are cut out of the layer.
            let as_painted = others.clone();
            for at in 0..others.len() {
                let later: Vec<ExPolygon> = (as_painted[at + 1..].iter())
                    .flat_map(|(_, area)| area.iter().cloned())
                    .collect();
                if !later.is_empty() {
                    others[at].1 = difference(&others[at].1, &later)?;
                }
            }
            let changed = layer(outline, &mut others, least, &beside)?;
            if !changed {
                others = as_painted;
            }
            let given: Vec<ExPolygon> = (others.iter())
                .flat_map(|(_, area)| area.iter().cloned())
                .collect();
            for (colour, area) in as_own {
                let area = if changed && colour > 0 {
                    difference(&area, &given)?
                } else {
                    area
                };
                if !area.is_empty() {
                    others.push((colour, area));
                }
            }
            others.sort_by_key(|(colour, _)| *colour);
            *shares = others;
            Ok::<bool, ClipError>(changed)
        })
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
        // laid. What the hair leaves of such an area has to be over a two
        // hundredth of the distance it was shrunk by, or it is dropped as
        // too short an edge before it grows back.
        let half = width / 2 - width / 400;
        if half > 0 {
            let fits = offset2(island, -half, half, Join::MITER)?;
            let left = difference(island, &fits)?;
            lost.extend(opening(&left, width / 8, Join::MITER)?);
        }
    }
    Ok(lost)
}

/// Whether an area that is bare in `bare` leaves most of `piece` laid.
fn laid(piece: &ExPolygon, bare: &[ExPolygon]) -> Result<bool, ClipError> {
    let left = intersection(std::slice::from_ref(piece), bare)?;
    let area: f64 = left.iter().map(ExPolygon::area_mm2).sum();
    Ok(area < piece.area_mm2() / 2.0)
}

/// `area` with what of `others` no colour has taken, as one.
fn joined(
    area: &[ExPolygon],
    others: &[ExPolygon],
    shares: &[Share],
) -> Result<Vec<ExPolygon>, ClipError> {
    if others.is_empty() {
        return union_ex(area);
    }
    let painted: Vec<ExPolygon> = (shares.iter())
        .flat_map(|(_, own)| own.iter().cloned())
        .collect();
    let mut all = difference(others, &painted)?;
    all.extend_from_slice(area);
    offset2(&all, TOUCH, -TOUCH, Join::MITER)
}

/// Gives `piece` to the first colour in `shares` but `from`, the one with
/// the finest line first, that touches it and lays it. Whether one did.
fn give(
    piece: &ExPolygon,
    from: u8,
    shares: &mut [Share],
    least: &BTreeMap<usize, Least>,
    beside: &dyn Fn(u8) -> Vec<ExPolygon>,
) -> Result<bool, ClipError> {
    let finer = |colour: u8| least.get(&usize::from(colour)).map_or(0, |of| of.width);
    let mut order: Vec<usize> = (0..shares.len())
        .filter(|at| shares[*at].0 > 0 && shares[*at].0 != from)
        .collect();
    order.sort_by_key(|at| (finer(shares[*at].0), shares[*at].0));
    let grown = offset(std::slice::from_ref(piece), TOUCH, Join::MITER)?;
    for at in order {
        let (colour, own) = &shares[at];
        if intersection(&grown, own)?.is_empty() {
            continue;
        }
        let mut wider = own.clone();
        wider.push(piece.clone());
        let wider = union_ex(&wider)?;
        if let Some(theirs) = least.get(&usize::from(*colour))
            && !laid(
                piece,
                &narrow(&joined(&wider, &beside(*colour), shares)?, *theirs)?,
            )?
        {
            continue;
        }
        shares[at].1 = wider;
        return Ok(true);
    }
    Ok(false)
}

/// Whether `piece`, of the part's own, lies where that prints in a colour by
/// itself and is laid with what is painted in it.
fn as_it_is(
    piece: &ExPolygon,
    shares: &[Share],
    least: &BTreeMap<usize, Least>,
    beside: &dyn Fn(u8) -> Vec<ExPolygon>,
) -> Result<bool, ClipError> {
    for (colour, own) in shares.iter() {
        let others = beside(*colour);
        if others.is_empty() || laid(piece, &others)? {
            continue;
        }
        return match least.get(&usize::from(*colour)) {
            Some(theirs) => laid(piece, &narrow(&joined(own, &others, shares)?, *theirs)?),
            None => Ok(true),
        };
    }
    Ok(false)
}

/// What of `outline` no colour has, `taken` aside.
fn own(
    outline: &[ExPolygon],
    shares: &[Share],
    taken: &[(u8, ExPolygon)],
) -> Result<Vec<ExPolygon>, ClipError> {
    let painted: Vec<ExPolygon> = (shares.iter().filter(|(colour, _)| *colour > 0))
        .flat_map(|(_, own)| own.iter().cloned())
        .collect();
    let taken: Vec<ExPolygon> = taken.iter().map(|(_, piece)| piece.clone()).collect();
    difference(outline, &difference(&painted, &taken)?)
}

fn layer(
    outline: &[ExPolygon],
    shares: &mut Vec<Share>,
    least: &BTreeMap<usize, Least>,
    beside: &dyn Fn(u8) -> Vec<ExPolygon>,
) -> Result<bool, ClipError> {
    let mut taken: Vec<(u8, ExPolygon)> = Vec::new();
    for (colour, own) in shares.iter().filter(|(colour, _)| *colour > 0) {
        if let Some(least) = least.get(&usize::from(*colour)) {
            let mut pieces = narrow(own, *least)?;
            if !pieces.is_empty() {
                let others = beside(*colour);
                if !others.is_empty() {
                    let lost = narrow(&joined(own, &others, shares)?, *least)?;
                    pieces = opening(&intersection(&lost, own)?, least.width / 8, Join::MITER)?;
                }
            }
            taken.extend(pieces.into_iter().map(|piece| (*colour, piece)));
        }
    }
    let mut changed = false;
    if !taken.is_empty() {
        // What the part's own walls would still leave bare with all of it.
        let bare = match least.get(&0) {
            Some(least) => narrow(&own(outline, shares, &taken)?, *least)?,
            None => Vec::new(),
        };
        for (colour, piece) in taken {
            if laid(&piece, &bare)? || give(&piece, colour, shares, least, beside)? {
                for (_, own) in shares.iter_mut().filter(|(of, _)| *of == colour) {
                    *own = difference(own, std::slice::from_ref(&piece))?;
                }
                changed = true;
            }
        }
    }
    if let Some(theirs) = least.get(&0)
        && shares.iter().any(|(colour, _)| *colour > 0)
    {
        for piece in narrow(&own(outline, shares, &[])?, *theirs)? {
            if !as_it_is(&piece, shares, least, beside)? {
                changed |= give(&piece, 0, shares, least, beside)?;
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
        let none = BTreeSet::new();
        let alone = |_: usize, _: usize| Vec::new();
        let outline = [block(0.0, 20.0)];
        let least = least([0.42, 0.82, 0.42]);
        let mut shares = vec![vec![
            (1, vec![block(3.0, 3.6), block(8.0, 8.82)]),
            (2, vec![block(14.0, 14.6)]),
        ]];
        assert!(refit(&[&outline], &mut shares, &least, &none, &alone).unwrap());
        assert_eq!(areas(&shares[0]), [(1, 8.2), (2, 6.0)]);
        assert!(!refit(&[&outline], &mut shares, &least, &none, &alone).unwrap());
        // A short one a little narrower than a line gets a thinner line.
        let mut shares = vec![vec![(1, vec![block(3.0, 3.77), block(8.0, 8.79)])]];
        assert!(refit(&[&outline], &mut shares, &least, &none, &alone).unwrap());
        assert_eq!(areas(&shares[0]), [(1, 7.7)]);
        // A colour the part prints in itself is no stripe.
        let mut shares = vec![vec![(1, vec![block(3.0, 3.6)])]];
        assert!(
            !refit(
                &[&outline],
                &mut shares,
                &least,
                &BTreeSet::from([1]),
                &alone
            )
            .unwrap()
        );
        assert_eq!(areas(&shares[0]), [(1, 6.0)]);
        // Nor is one beside a part that prints in it.
        let mut shares = vec![vec![(1, vec![block(3.0, 3.6)])]];
        let beside = |_: usize, _: usize| vec![block(3.6, 9.0)];
        assert!(!refit(&[&outline], &mut shares, &least, &none, &beside).unwrap());
        // Nor is what is left of such a part between two of them.
        let mut shares = vec![vec![(1, vec![block(3.0, 6.0), block(6.6, 9.0)])]];
        let beside = |_: usize, _: usize| vec![block(6.0, 6.6)];
        let wide = BTreeMap::from([(0, least[&1]), (1, least[&1])]);
        assert!(!refit(&[&outline], &mut shares, &wide, &none, &beside).unwrap());
        // Nothing is said of a colour that has room everywhere.
        let mut shares = vec![vec![(1, vec![block(3.0, 3.6)])]];
        assert!(!refit(&[&outline], &mut shares, &BTreeMap::new(), &none, &alone).unwrap());
    }

    #[test]
    fn what_is_left_between_two_colours_goes_to_the_finer() {
        let none = BTreeSet::new();
        let alone = |_: usize, _: usize| Vec::new();
        // 0.6 mm of a part from a 0.8 mm nozzle.
        let outline = [block(0.0, 20.0)];
        let least = least([0.82, 0.82, 0.42]);
        let mut shares = vec![vec![
            (1, vec![block(2.0, 9.4)]),
            (2, vec![block(10.0, 15.0)]),
        ]];
        assert!(refit(&[&outline], &mut shares, &least, &none, &alone).unwrap());
        assert_eq!(areas(&shares[0]), [(1, 74.0), (2, 56.0)]);
        // A nozzle no finer lays it as well, with what it has beside it.
        let mut shares = vec![vec![(1, vec![block(2.0, 9.4), block(10.0, 15.0)])]];
        assert!(refit(&[&outline], &mut shares, &least, &none, &alone).unwrap());
        assert_eq!(areas(&shares[0]), [(1, 130.0)]);
        // Between two colours a third's stripe is the finer one's, the
        // part's own being nowhere near.
        let mut shares = vec![vec![
            (1, vec![block(0.0, 9.4)]),
            (2, vec![block(10.0, 20.0)]),
            (3, vec![block(9.4, 10.0)]),
        ]];
        let least = BTreeMap::from([
            (0, least[&0]),
            (1, least[&1]),
            (2, least[&2]),
            (3, least[&1]),
        ]);
        assert!(refit(&[&outline], &mut shares, &least, &none, &alone).unwrap());
        assert_eq!(areas(&shares[0]), [(1, 94.0), (2, 106.0)]);
    }

    #[test]
    fn where_two_colours_overlap_the_later_has_it() {
        let outline = [block(0.0, 20.0)];
        let least = least([0.42, 0.42, 0.42]);
        let none = BTreeSet::new();
        let alone = |_: usize, _: usize| Vec::new();
        // All but 0.3 mm of the first is under the second.
        let mut shares = vec![vec![(1, vec![block(3.0, 6.0)]), (2, vec![block(3.3, 9.0)])]];
        assert!(refit(&[&outline], &mut shares, &least, &none, &alone).unwrap());
        assert_eq!(areas(&shares[0]), [(2, 57.0)]);
        // All of it: nothing is too narrow.
        let mut shares = vec![vec![(1, vec![block(3.0, 3.3)]), (2, vec![block(3.0, 9.0)])]];
        let before = shares.clone();
        assert!(!refit(&[&outline], &mut shares, &least, &none, &alone).unwrap());
        assert_eq!(shares, before);
    }

    #[test]
    fn what_the_object_is_too_thin_for_stays_as_it_is_painted() {
        let none = BTreeSet::new();
        let alone = |_: usize, _: usize| Vec::new();
        let outline = [block(0.0, 0.3), block(5.0, 20.0)];
        let least = least([0.42, 0.42]);
        let mut shares = vec![vec![(1, vec![block(0.0, 0.3), block(5.0, 9.0)])]];
        let before = shares.clone();
        assert!(!refit(&[&outline], &mut shares, &least, &none, &alone).unwrap());
        assert_eq!(shares, before);
        // Nor does a colour take what it would not lay either.
        let outline = [block(0.0, 0.3)];
        let half = |y0: f64, y1: f64| {
            let points = [(0.0, y0), (0.3, y0), (0.3, y1), (0.0, y1)]
                .map(|(x, y)| Point2::from_mm(x, y))
                .to_vec();
            ExPolygon {
                contour: Polygon { points },
                holes: Vec::new(),
            }
        };
        let mut shares = vec![vec![(1, vec![half(0.0, 5.0)])]];
        assert!(!refit(&[&outline], &mut shares, &least, &none, &alone).unwrap());
    }
}
