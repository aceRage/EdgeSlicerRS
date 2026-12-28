//! What is too narrow for the line it would be laid in, given to the
//! filament beside it.

use std::collections::{BTreeMap, BTreeSet};

use edge_clip::{
    ClipError, Join, difference, intersection, intersection_near, offset, offset2, opening,
    union_ex, within,
};
use edge_geom::{Coord, ExPolygon, Point2};
use rayon::prelude::*;

use crate::Share;

/// How near two areas are that touch, in nanometres.
const TOUCH: Coord = 10_000;

/// Half of how wide something of the part's own has to be, in nanometres, to
/// be more than what rounding leaves between two colours that meet, where it
/// has room everywhere.
const HAIR: Coord = 20_000;

/// Half of how wide the thin end of a piece that changes hands has to be, in
/// nanometres, to go with it: further out it is a hair.
const TIP: Coord = 500;

/// How far over its edge a piece that changes hands is taken, in nanometres,
/// so that no hair of rounding is left between it and what it goes to
/// (twice the reference's `SCALED_EPSILON`).
const OVER: Coord = 200;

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
/// 0) before all, then the one with the finest line. The part's own is not
/// brought in where there is none, unless no colour lays it and its line is
/// the finer. Where nothing does, it stays as it is painted. A colour
/// `least` does not name has room everywhere, and one in `same` prints as
/// the part does and is all one with it. `beside` has what else of a layer,
/// by its place, is laid with a colour: parts that print in its filament
/// themselves. Whether anything changed hands.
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

/// The islands of `area` whose box comes within `margin` of `piece`'s: all
/// that can have to do with it, of what may be hundreds on a layer painted
/// with an airbrush.
fn round(piece: &ExPolygon, area: &[ExPolygon], margin: Coord) -> Vec<ExPolygon> {
    (area.iter())
        .filter(|island| island.may_reach(piece, margin))
        .cloned()
        .collect()
}

/// What of `area` no wall fits in; not the tips of corners.
fn narrow(area: &[ExPolygon], least: Least) -> Result<Vec<ExPolygon>, ClipError> {
    let mut lost = Vec::new();
    for island in area {
        let short = island.area_mm2() < least.short;
        lost.extend(narrow_in(std::slice::from_ref(island), least, short)?);
    }
    Ok(lost)
}

/// The same of one island, or of what is looked at of it: a `short` one or
/// not.
fn narrow_in(island: &[ExPolygon], least: Least, short: bool) -> Result<Vec<ExPolygon>, ClipError> {
    let width = if short { least.narrow } else { least.width };
    // A hair less than half a line, as an area just as wide as one is
    // laid. What the hair leaves of such an area has to be over a two
    // hundredth of the distance it was shrunk by, or it is dropped as
    // too short an edge before it grows back.
    let half = width / 2 - width / 400;
    if half <= 0 {
        return Ok(Vec::new());
    }
    let fits = offset2(island, -half, half, Join::MITER)?;
    whole(&difference(island, &fits)?, width)
}

/// The pieces of `left`, what no line `width` wide fits in, that are more
/// than hairs and the tips of corners, each with its thin ends as far as they
/// go: what stayed of a wedge's would be a needle in the area beside it,
/// which the walls there go round.
fn whole(left: &[ExPolygon], width: Coord) -> Result<Vec<ExPolygon>, ClipError> {
    let cores = opening(left, width / 8, Join::MITER)?;
    if cores.is_empty() {
        return Ok(cores);
    }
    let mut parts = Vec::new();
    for part in opening(left, TIP, Join::MITER)? {
        let single = std::slice::from_ref(&part);
        if !intersection(single, &round(&part, &cores, 0))?.is_empty() {
            parts.push(part);
        }
    }
    let mut pieces = intersection(&offset(&parts, 2 * TIP, Join::MITER)?, left)?;
    // The very points too, or they stay as specks.
    let points: Vec<ExPolygon> = (difference(left, &pieces)?.into_iter())
        .filter(|rest| {
            (rest.extents()).is_some_and(|(from, to)| (to.x - from.x).max(to.y - from.y) < width)
                && pieces.iter().any(|part| part.may_reach(rest, 0))
        })
        .collect();
    if !points.is_empty() {
        pieces.extend(points);
        pieces = union_ex(&pieces)?;
    }
    Ok(pieces)
}

/// Whether `piece` is a scrap at the end of an area of `own` that is laid,
/// inside `outline`: no longer than some lines are wide.
fn scrap(
    piece: &ExPolygon,
    own: &[ExPolygon],
    outline: &[ExPolygon],
    least: Least,
) -> Result<bool, ClipError> {
    let width = edge_geom::unscaled(least.width);
    if piece.area_mm2() > 3.0 * width * width {
        return Ok(false);
    }
    let single = std::slice::from_ref(piece);
    let grown = offset(single, TOUCH, Join::MITER)?;
    if !difference(&grown, outline)?.is_empty() {
        return Ok(false);
    }
    let rest = difference(&round(piece, own, 0), &grown)?;
    let beside = offset(single, 2 * TOUCH, Join::MITER)?;
    let mut laid = 0.0;
    for island in round(piece, &rest, 2 * TOUCH) {
        if !intersection(std::slice::from_ref(&island), &beside)?.is_empty() {
            laid += island.area_mm2();
        }
    }
    Ok(laid > piece.area_mm2())
}

/// `pieces` of `outline`, each a little over its edge.
fn over(pieces: &[ExPolygon], outline: &[ExPolygon]) -> Result<Vec<ExPolygon>, ClipError> {
    intersection(&offset(pieces, OVER, Join::MITER)?, outline)
}

/// Whether an area that is bare in `bare` leaves most of `piece` laid.
fn laid(piece: &ExPolygon, bare: &[ExPolygon]) -> Result<bool, ClipError> {
    let left = intersection_near(std::slice::from_ref(piece), &round(piece, bare, 0), TOUCH)?;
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
    closed(area, others, shares)
}

/// The same with gaps too small to be meant closed, as they are where there
/// is anything beside it.
fn closed(
    area: &[ExPolygon],
    others: &[ExPolygon],
    shares: &[Share],
) -> Result<Vec<ExPolygon>, ClipError> {
    let painted: Vec<ExPolygon> = (shares.iter())
        .flat_map(|(_, own)| own.iter().cloned())
        .collect();
    let mut all = difference(others, &painted)?;
    all.extend_from_slice(area);
    offset2(&all, TOUCH, -TOUCH, Join::MITER)
}

/// Whether `piece`, part of `area`, is laid in lines of `least` with that and
/// what of `others` no colour has taken.
///
/// That is settled by what lies within some lines' width of it, so no more
/// is looked at, but for how large an island is that may be a short one: as
/// much of that as it takes to tell.
fn lays(
    piece: &ExPolygon,
    area: &[ExPolygon],
    others: &[ExPolygon],
    shares: &[Share],
    least: Least,
) -> Result<bool, ClipError> {
    let Some((from, to)) = piece.extents() else {
        return Ok(true);
    };
    let corners = |margin: Coord| {
        let low = Point2 {
            x: from.x - margin,
            y: from.y - margin,
        };
        let high = Point2 {
            x: to.x + margin,
            y: to.y + margin,
        };
        (low, high)
    };
    let close = 8 * least.width;
    let mut margin = close;
    let islands = loop {
        let (low, high) = corners(margin);
        let near = |area: &[ExPolygon]| within(area, low, high);
        let all = if others.is_empty() {
            // Once more, though they are united: that takes away what is
            // left between two that have only just met.
            union_ex(&near(area)?)?
        } else {
            let shares: Vec<Share> = (shares.iter())
                .map(|(colour, own)| Ok((*colour, near(own)?)))
                .collect::<Result<_, ClipError>>()?;
            closed(&near(area)?, &near(others)?, &shares)?
        };
        let all = round(piece, &all, least.width);
        let goes_on = |island: &ExPolygon| {
            island.extents().is_some_and(|(from, to)| {
                let edge = 4 * TOUCH;
                (from.x - low.x).min(from.y - low.y) <= edge
                    || (high.x - to.x).min(high.y - to.y) <= edge
            })
        };
        if (all.iter()).all(|island| island.area_mm2() >= least.short || !goes_on(island)) {
            break all;
        }
        margin *= 2;
    };
    let (low, high) = corners(close);
    let mut bare = Vec::new();
    for island in islands {
        let short = island.area_mm2() < least.short;
        let island = if margin > close {
            within(&[island], low, high)?
        } else {
            vec![island]
        };
        bare.extend(narrow_in(&island, least, short)?);
    }
    laid(piece, &bare)
}

/// What each colour has while pieces change hands. Only the islands round a
/// piece are united with it, or have it cut out of them, and all are put in
/// order at the end.
struct Hands<'a> {
    shares: &'a mut Vec<Share>,
    /// Those whose islands lie apart from each other, which they need not as
    /// they are painted.
    apart: Vec<bool>,
    /// The others' islands united, once that is asked.
    united: Vec<Option<Vec<ExPolygon>>>,
}

impl<'a> Hands<'a> {
    fn new(shares: &'a mut Vec<Share>) -> Self {
        let count = shares.len();
        Self {
            shares,
            apart: vec![false; count],
            united: vec![None; count],
        }
    }

    /// What the colour at `at` has, with `piece`.
    fn with(&mut self, at: usize, piece: &ExPolygon) -> Result<Vec<ExPolygon>, ClipError> {
        let own = if self.apart[at] {
            &self.shares[at].1
        } else {
            if self.united[at].is_none() {
                self.united[at] = Some(union_ex(&self.shares[at].1)?);
            }
            self.united[at].as_ref().unwrap_or(&self.shares[at].1)
        };
        let (mut near, mut all): (Vec<_>, Vec<_>) =
            (own.iter().cloned()).partition(|island| island.may_reach(piece, 0));
        near.push(piece.clone());
        all.extend(union_ex(&near)?);
        Ok(all)
    }

    /// Gives the colour at `at` all of `area`.
    fn set(&mut self, at: usize, area: Vec<ExPolygon>) {
        self.shares[at].1 = area;
        self.apart[at] = true;
        self.united[at] = None;
    }

    /// Takes `piece` out of what `colour` has.
    fn take(&mut self, colour: u8, piece: &ExPolygon) -> Result<(), ClipError> {
        for at in 0..self.shares.len() {
            if self.shares[at].0 != colour {
                continue;
            }
            let own = std::mem::take(&mut self.shares[at].1);
            let apart = self.apart[at];
            let (near, mut all): (Vec<_>, Vec<_>) =
                (own.into_iter()).partition(|island| !apart || island.may_reach(piece, 0));
            all.extend(difference(&near, std::slice::from_ref(piece))?);
            self.set(at, all);
        }
        Ok(())
    }

    /// Puts the islands of what changed hands in the order all are in.
    fn settle(self) -> Result<(), ClipError> {
        for ((_, own), apart) in self.shares.iter_mut().zip(&self.apart) {
            if *apart {
                *own = union_ex(own)?;
            }
        }
        Ok(())
    }
}

/// Gives `piece` to the first colour in `hands` but `from`, the one with
/// the finest line first, that touches it and lays it. Whether one did.
fn give(
    piece: &ExPolygon,
    from: u8,
    hands: &mut Hands<'_>,
    least: &BTreeMap<usize, Least>,
    beside: &dyn Fn(u8) -> Vec<ExPolygon>,
) -> Result<bool, ClipError> {
    let finer = |colour: u8| least.get(&usize::from(colour)).map_or(0, |of| of.width);
    let mut order: Vec<usize> = (0..hands.shares.len())
        .filter(|at| hands.shares[*at].0 > 0 && hands.shares[*at].0 != from)
        .collect();
    order.sort_by_key(|at| (finer(hands.shares[*at].0), hands.shares[*at].0));
    let grown = offset(std::slice::from_ref(piece), TOUCH, Join::MITER)?;
    for at in order {
        let (colour, own) = &hands.shares[at];
        let colour = *colour;
        if intersection_near(&grown, &round(piece, own, 2 * TOUCH), TOUCH)?.is_empty() {
            continue;
        }
        let wider = hands.with(at, piece)?;
        if let Some(theirs) = least.get(&usize::from(colour))
            && !lays(piece, &wider, &beside(colour), hands.shares, *theirs)?
        {
            continue;
        }
        hands.set(at, wider);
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
            Some(theirs) => lays(piece, own, &others, shares, *theirs),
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

/// What the part's own walls would leave bare if it had all of `taken`.
/// Where a layer has nothing of the part's own beside a piece, all of it is:
/// the part's own would be there for that piece alone, for a change of
/// filament and a purge.
fn beside_own(
    outline: &[ExPolygon],
    shares: &[Share],
    taken: &[(u8, ExPolygon)],
    least: &BTreeMap<usize, Least>,
) -> Result<Vec<ExPolygon>, ClipError> {
    let half = (least.get(&0)).map_or(HAIR, |least| least.narrow / 2 - least.narrow / 400);
    let there = opening(&own(outline, shares, &[])?, half, Join::MITER)?;
    let mut bare = Vec::new();
    for island in own(outline, shares, taken)? {
        let single = std::slice::from_ref(&island);
        if there.is_empty() || intersection(single, &round(&island, &there, 0))?.is_empty() {
            bare.push(island);
        } else if let Some(least) = least.get(&0) {
            bare.extend(narrow(single, *least)?);
        }
    }
    Ok(bare)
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
                    pieces = whole(&intersection(&lost, own)?, least.width)?;
                }
            }
            let pieces = over(&pieces, outline)?;
            taken.extend(pieces.into_iter().map(|piece| (*colour, piece)));
        }
    }
    let mut changed = false;
    let mut hands = Hands::new(shares);
    let mut left = Vec::new();
    if !taken.is_empty() {
        // What the part's own walls would still leave bare with all of it.
        let bare = beside_own(outline, hands.shares, &taken, least)?;
        for (colour, piece) in taken {
            if laid(&piece, &bare)? || give(&piece, colour, &mut hands, least, beside)? {
                hands.take(colour, &piece)?;
                changed = true;
            } else {
                left.push((colour, piece));
            }
        }
    }
    // Where no colour beside it lays it either the part's own does if its line
    // is finer, rather than nothing.
    let theirs = least.get(&0);
    left.retain(|(colour, _)| {
        let width = least.get(&usize::from(*colour)).map_or(0, |of| of.width);
        theirs.is_none_or(|theirs| width > theirs.width)
    });
    if !left.is_empty() {
        let bare = match theirs {
            Some(theirs) => narrow(&own(outline, hands.shares, &left)?, *theirs)?,
            None => Vec::new(),
        };
        for (colour, piece) in left {
            if laid(&piece, &bare)? {
                hands.take(colour, &piece)?;
                changed = true;
            }
        }
    }
    if let Some(theirs) = least.get(&0)
        && hands.shares.iter().any(|(colour, _)| *colour > 0)
    {
        let mine = own(outline, hands.shares, &[])?;
        let pieces = narrow(&mine, *theirs)?;
        for piece in over(&pieces, outline)? {
            // What a line's end leaves there is less than the walls beside it
            // would go out of their way for.
            if scrap(&piece, &mine, outline, *theirs)? {
                continue;
            }
            if !as_it_is(&piece, hands.shares, least, beside)? {
                changed |= give(&piece, 0, &mut hands, least, beside)?;
            }
        }
    }
    hands.settle()?;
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
    fn a_scrap_at_the_end_of_a_line_stays_as_it_is() {
        // The part's own is 6 mm wide and goes on as a strip 0.4 mm wide
        // between two of the colour's areas, up to the edge or for 0.6 mm.
        let rect = |x0: f64, y0: f64, x1: f64, y1: f64| ExPolygon {
            contour: Polygon {
                points: [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
                    .map(|(x, y)| Point2::from_mm(x, y))
                    .to_vec(),
            },
            holes: Vec::new(),
        };
        let outline = [block(0.0, 20.0)];
        let least = least([0.42, 0.42]);
        let none = BTreeSet::new();
        let alone = |_: usize, _: usize| Vec::new();
        let painted = |to: f64| {
            let own = [rect(0.0, 0.0, 6.0, 10.0), rect(6.0, 5.0, to, 5.4)];
            vec![vec![(1, difference(&outline, &own).unwrap())]]
        };
        let mut shares = painted(6.6);
        let before = shares.clone();
        assert!(!refit(&[&outline], &mut shares, &least, &none, &alone).unwrap());
        assert_eq!(shares, before);
        // One as long as some lines are wide is laid, and so is one at the
        // outside, where it would be a slot in the wall.
        let mut shares = painted(12.0);
        assert!(refit(&[&outline], &mut shares, &least, &none, &alone).unwrap());
        assert_eq!(areas(&shares[0]), [(1, 140.0)]);
        let own = [rect(0.0, 0.0, 6.0, 10.0), rect(5.0, 9.6, 6.6, 10.0)];
        let mut shares = vec![vec![(1, difference(&outline, &own).unwrap())]];
        assert!(refit(&[&outline], &mut shares, &least, &none, &alone).unwrap());
        assert_eq!(areas(&shares[0]), [(1, 140.0)]);
    }

    /// A triangle in mm.
    fn wedge(corners: [(f64, f64); 3]) -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: (corners.iter())
                    .map(|&(x, y)| Point2::from_mm(x, y))
                    .collect(),
            },
            holes: Vec::new(),
        }
    }

    #[test]
    fn a_wedge_changes_hands_to_its_very_point() {
        // 0.3 mm wide where it is widest and 9 mm long, off the axes: a
        // needle of it, thinner than a tenth of a line, stayed its colour's.
        let outline = [block(0.0, 20.0)];
        let sliver = [wedge([(5.0, 0.0), (5.3, 0.0), (6.1, 9.0)])];
        let least = least([0.42, 0.42, 0.42]);
        let alone = |_: usize, _: usize| Vec::new();
        let none = BTreeSet::new();
        let mut shares = vec![vec![(1, sliver.to_vec())]];
        assert!(refit(&[&outline], &mut shares, &least, &none, &alone).unwrap());
        assert_eq!(shares, [vec![]]);
        // In another colour that has all the rest there is no slit left in
        // that, nor a hair of the part's own.
        let rest = difference(&outline, &sliver).unwrap();
        let mut shares = vec![vec![(1, sliver.to_vec()), (2, rest)]];
        assert!(refit(&[&outline], &mut shares, &least, &none, &alone).unwrap());
        let [(2, all)] = &shares[0][..] else {
            panic!("{shares:?}");
        };
        assert_eq!(difference(&outline, all).unwrap(), []);
        assert_eq!((all.len(), all[0].holes.len()), (1, 0));
    }

    #[test]
    fn no_hair_is_left_beside_a_piece_that_changes_hands() {
        // Two wedges side by side between two blocks, as where a border
        // between quarters crosses a facet: both too narrow near the
        // middle. What the part's own takes there is one with its block.
        let turn = |x: f64, y: f64| {
            let (sin, cos) = 0.3f64.sin_cos();
            (10.0 + x * cos - y * sin, 10.0 + x * sin + y * cos)
        };
        let shape = |corners: &[(f64, f64)]| ExPolygon {
            contour: Polygon {
                points: (corners.iter())
                    .map(|&(x, y)| turn(x, y))
                    .map(|(x, y)| Point2::from_mm(x, y))
                    .collect(),
            },
            holes: Vec::new(),
        };
        let outline = [shape(&[(-8.0, 0.0), (8.0, 0.0), (8.0, 8.0), (-8.0, 8.0)])];
        let painted = vec![
            shape(&[(-8.0, 0.0), (0.0, 0.0), (0.0, 8.0), (-8.0, 8.0)]),
            shape(&[(0.0, 0.0), (1.04, 8.0), (0.52, 8.0)]),
        ];
        let least = least([0.42, 0.42]);
        let alone = |_: usize, _: usize| Vec::new();
        let none = BTreeSet::new();
        let mut shares = vec![vec![(1, painted)]];
        assert!(refit(&[&outline], &mut shares, &least, &none, &alone).unwrap());
        let painted = &shares[0][0].1;
        // The block and the end of the wedge a line fits in.
        assert_eq!(painted.len(), 2, "{painted:?}");
        let theirs = difference(&outline, painted).unwrap();
        assert_eq!(theirs.len(), 1, "{theirs:?}");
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
    fn the_parts_own_is_not_brought_in_for_a_scrap() {
        let none = BTreeSet::new();
        let alone = |_: usize, _: usize| Vec::new();
        let rect = |x0: f64, y0: f64, x1: f64, y1: f64| ExPolygon {
            contour: Polygon {
                points: [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
                    .map(|(x, y)| Point2::from_mm(x, y))
                    .to_vec(),
            },
            holes: Vec::new(),
        };
        // Painted all over: 5 x 10 mm of colour 1 with a leg 0.4 mm wide and
        // 5 mm long, and colour 2 round it. The leg is a hair too narrow for
        // colour 1's line; by itself it is short enough for the thinner one,
        // so the part's own would lay it, and nothing else of the layer.
        let outline = [block(0.0, 20.0)];
        let first = union_ex(&[block(0.0, 5.0), rect(5.0, 3.0, 10.0, 3.4)]).unwrap();
        let second = difference(&outline, &first).unwrap();
        let least = least([0.42, 0.42, 0.42]);
        let mut shares = vec![vec![(1, first.clone()), (2, second)]];
        assert!(refit(&[&outline], &mut shares, &least, &none, &alone).unwrap());
        assert_eq!(areas(&shares[0]), [(1, 50.0), (2, 150.0)]);
        // The part's own elsewhere on the layer is no reason either.
        let rest = [block(12.0, 20.0)];
        let second = difference(&[block(0.0, 12.0)], &first).unwrap();
        let mut shares = vec![vec![(1, first.clone()), (2, second)]];
        assert!(refit(&[&outline], &mut shares, &least, &none, &alone).unwrap());
        assert_eq!(areas(&shares[0]), [(1, 50.0), (2, 70.0)]);
        let left = own(&outline, &shares[0], &[]).unwrap();
        assert_eq!(left, difference(&rest, &[]).unwrap());
        // Beside the part's own the leg is that.
        let mut shares = vec![vec![(1, first)]];
        assert!(refit(&[&outline], &mut shares, &least, &none, &alone).unwrap());
        assert_eq!(areas(&shares[0]), [(1, 50.0)]);
    }

    #[test]
    fn the_parts_own_lays_what_no_colour_can() {
        let none = BTreeSet::new();
        let alone = |_: usize, _: usize| Vec::new();
        // A leaf 0.6 mm thick, painted for a 0.8 mm nozzle on a part from a
        // 0.4 mm one: nothing at all would be there.
        let outline = [block(0.0, 0.6), block(5.0, 20.0)];
        let least = least([0.42, 0.82]);
        let mut shares = vec![vec![(1, vec![block(0.0, 0.6), block(5.0, 20.0)])]];
        assert!(refit(&[&outline], &mut shares, &least, &none, &alone).unwrap());
        assert_eq!(areas(&shares[0]), [(1, 150.0)]);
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

    /// Only the islands round a piece are looked at, and it is laid or not as
    /// by the whole layer.
    #[test]
    fn what_lies_far_off_does_not_say_whether_a_piece_is_laid() {
        let least = least([0.42])[&0];
        let strip = |x0: f64, x1: f64, y0: f64, y1: f64| {
            let points = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
                .map(|(x, y)| Point2::from_mm(x, y))
                .to_vec();
            ExPolygon {
                contour: Polygon { points },
                holes: Vec::new(),
            }
        };
        let whole = |piece: &ExPolygon, area: &[ExPolygon], others: &[ExPolygon]| {
            laid(
                piece,
                &narrow(&joined(area, others, &[]).unwrap(), least).unwrap(),
            )
            .unwrap()
        };
        let far: Vec<ExPolygon> = (0..40)
            .map(|at| strip(50.0 + f64::from(at), 50.3 + f64::from(at), 0.0, 9.0))
            .collect();
        // 0.39 mm is room enough for a line in a short island only.
        let piece = strip(3.0, 3.39, 0.0, 10.0);
        let arms = [strip(3.39, 6.0, 5.0, 5.39), strip(6.0, 30.0, 5.0, 5.39)];
        for (others, want) in [
            (vec![], true),
            (vec![strip(3.39, 3.8, 0.0, 10.0)], true),
            (vec![strip(3.5, 9.0, 0.0, 10.0)], true),
            (arms[..1].to_vec(), true),
            // The second arm is out of reach, but makes the island long.
            (arms.to_vec(), false),
        ] {
            let mut area = far.clone();
            area.push(piece.clone());
            let mut others = others;
            assert_eq!(whole(&piece, &area, &others), want, "{others:?}");
            assert_eq!(lays(&piece, &area, &others, &[], least).unwrap(), want);
            others.extend(far.iter().cloned());
            assert_eq!(lays(&piece, &area, &others, &[], least).unwrap(), want);
        }
        assert_eq!(round(&piece, &far, least.width), []);
    }

    #[test]
    fn a_short_island_is_told_from_the_end_of_a_long_one() {
        // A strip 0.4 mm wide, where a line of 0.42 does not fit and a thin
        // one of 0.378 does, which only an island of under 7.8 mm² gets.
        let least = Least {
            width: scaled(0.42),
            narrow: scaled(0.378),
            short: 7.8,
        };
        let strip = |length: f64| {
            let points = [(0.0, 0.0), (length, 0.0), (length, 0.4), (0.0, 0.4)]
                .map(|(x, y)| Point2::from_mm(x, y))
                .to_vec();
            ExPolygon {
                contour: Polygon { points },
                holes: Vec::new(),
            }
        };
        let piece = strip(1.0);
        let laid = |all: ExPolygon| lays(&piece, &[all], &[], &[], least).unwrap();
        assert!(laid(strip(3.0)));
        // 7.6 and 8 mm², both far longer than what is looked at first.
        assert!(laid(strip(19.0)));
        assert!(!laid(strip(20.0)));
    }

    #[test]
    fn what_changes_hands_piece_by_piece_is_what_it_is_all_at_once() {
        // Two that overlap, as they may be painted, and one by itself.
        let painted = vec![block(0.0, 2.0), block(1.0, 3.0), block(8.0, 9.0)];
        let mut shares = vec![(1, painted.clone()), (2, vec![block(4.0, 6.0)])];
        let mut hands = Hands::new(&mut shares);
        for piece in [block(3.0, 3.5), block(9.0, 9.5)] {
            let wider = hands.with(0, &piece).unwrap();
            hands.set(0, wider);
        }
        hands.take(2, &block(4.5, 5.0)).unwrap();
        hands.take(1, &block(8.5, 9.25)).unwrap();
        hands.settle().unwrap();
        let mut all = painted;
        all.extend([block(3.0, 3.5), block(9.0, 9.5)]);
        let first = difference(&union_ex(&all).unwrap(), &[block(8.5, 9.25)]).unwrap();
        let first = union_ex(&first).unwrap();
        let second = difference(&[block(4.0, 6.0)], &[block(4.5, 5.0)]).unwrap();
        let second = union_ex(&second).unwrap();
        assert_eq!((first.len(), second.len()), (3, 2));
        assert_eq!(shares, [(1, first), (2, second)]);
    }
}
