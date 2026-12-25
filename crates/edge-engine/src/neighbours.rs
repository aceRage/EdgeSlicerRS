//! Bridges that hold on to the regions beside them.
//!
//! Each region of a part, a colour painted on it or a part of its own, is
//! laid inside its own outline, so a bridge that is a region of its own
//! would end at its neighbours, walled in over the air, where a bridge of
//! one region reaches on over what carries it. So the neighbours give such
//! a bridge a strip of what of them is carried, as wide as their outer
//! wall, to anchor on; and walls along the bridge are laid round it and
//! the neighbours it hangs from together, and then taken off those, which
//! leaves none between the two (Layer.cpp `anchor_bridges_in_neighbours`,
//! `neighbours_along_overhangs`, `make_perimeters`, since
//! aceRage/EdgeSlicer#1194).

use std::collections::BTreeMap;

use edge_clip::{ClipError, Join};
use edge_geom::{Coord, ExPolygon, scaled};
use rayon::prelude::*;

/// How far fill reaches past a bridge's edge in the reference
/// (`EXTERNAL_INFILL_MARGIN`), in mm.
const MARGIN: f64 = 3.0;

const JOIN: Join = Join::MITER;

/// How far regions that lie against each other are grown so that rounding
/// leaves no crack between them (`ClipperSafetyOffset`).
pub(crate) const SAFETY: Coord = 10;

/// The parts of `slices` over air wide enough to be bridged. Narrower
/// ones, as a leaning wall leaves on each layer, are laid by the walls.
fn over_air(
    slices: &[ExPolygon],
    below: &[ExPolygon],
    wall: Coord,
) -> Result<Vec<ExPolygon>, ClipError> {
    edge_clip::opening(&edge_clip::difference(slices, below)?, wall, JOIN)
}

fn touches(area: &ExPolygon, other: &[ExPolygon]) -> Result<bool, ClipError> {
    Ok(!edge_clip::intersection(std::slice::from_ref(area), other)?.is_empty())
}

/// One layer's outlines: its own, and those of the layers either side.
#[derive(Clone, Copy)]
pub(crate) struct Outlines<'a> {
    pub layer: &'a [ExPolygon],
    pub below: &'a [ExPolygon],
    pub above: &'a [ExPolygon],
}

/// Gives each of a layer's `regions` with a bridge in it the strips of the
/// others it is to anchor on, taken out of those. `walls` is how wide each
/// region's outer wall is.
pub(crate) fn anchor(
    regions: &mut [Vec<ExPolygon>],
    walls: &[Coord],
    around: Outlines<'_>,
) -> Result<(), ClipError> {
    for bridge in 0..regions.len() {
        if regions[bridge].is_empty() {
            continue;
        }
        let wall = walls[bridge];
        let own = regions[bridge].clone();
        let hanging = over_air(&own, around.below, wall)?;
        if hanging.is_empty() {
            continue;
        }
        // A top surface of a neighbour would show the bridge's filament.
        // The slivers narrower than a wall that a slope leaves bare are no
        // surface to see.
        let top = edge_clip::opening(
            &edge_clip::difference(around.layer, around.above)?,
            wall / 2,
            JOIN,
        )?;
        // The strip takes the place of the neighbour's outer wall, which
        // it keeps along the outline of the part.
        let mut strips = Vec::new();
        for (neighbour, slices) in regions.iter().enumerate() {
            if neighbour == bridge || slices.is_empty() {
                continue;
            }
            let theirs = walls[neighbour];
            let mut reach = edge_clip::intersection(
                &edge_clip::offset(&hanging, theirs, JOIN)?,
                &edge_clip::offset(around.layer, -theirs, JOIN)?,
            )?;
            if !top.is_empty() {
                reach = edge_clip::difference(&reach, &top)?;
            }
            let carried = edge_clip::intersection(slices, around.below)?;
            strips.extend(edge_clip::intersection(&carried, &reach)?);
        }
        if strips.is_empty() {
            continue;
        }
        // Gaps narrower than a wall that the strips leave in the bridge, as
        // of a neighbour's thin line between two bridges, go to the bridge
        // too, or they would be walled. Each is taken whole or left whole:
        // one cut would leave a crack along the bridge, walled again.
        let with = |strips: &[ExPolygon]| edge_clip::union_ex(&[&own[..], strips].concat());
        let anchored = with(&strips)?;
        let closed = edge_clip::closing(&anchored, wall / 2, JOIN)?;
        let near = edge_clip::intersection(
            &edge_clip::offset(&strips, wall, JOIN)?,
            &edge_clip::offset(around.layer, -wall, JOIN)?,
        )?;
        for gap in edge_clip::intersection(&edge_clip::difference(&closed, &anchored)?, &near)? {
            if top.is_empty() || !touches(&gap, &top)? {
                strips.push(gap);
            }
        }
        for (neighbour, slices) in regions.iter_mut().enumerate() {
            if neighbour != bridge && !slices.is_empty() {
                *slices = edge_clip::difference(slices, &strips)?;
            }
        }
        regions[bridge] = with(&strips)?;
    }
    Ok(())
}

/// [`anchor`] on every layer of `shares` (by region, then by layer) with
/// one below it and one above: on the last layer every strip would be a
/// top surface. `walls` is the width of a region's outer wall on a layer.
/// None where nothing is given to any bridge.
pub(crate) fn anchor_all(
    shares: &[Vec<Vec<ExPolygon>>],
    outlines: &[&[ExPolygon]],
    walls: &(dyn Fn(usize, usize) -> Result<Coord, String> + Sync),
) -> Result<Option<Vec<Vec<Vec<ExPolygon>>>>, String> {
    let anchored: Vec<Option<Vec<Vec<ExPolygon>>>> = (0..outlines.len())
        .into_par_iter()
        .map(|index| {
            let present = (shares.iter())
                .filter(|layers| !layers[index].is_empty())
                .count();
            if present < 2 || index == 0 || index + 1 >= outlines.len() {
                return Ok(None);
            }
            let widths = (0..shares.len())
                .map(|region| match shares[region][index].is_empty() {
                    true => Ok(0),
                    false => walls(region, index),
                })
                .collect::<Result<Vec<_>, _>>()?;
            let mut regions: Vec<Vec<ExPolygon>> =
                shares.iter().map(|layers| layers[index].clone()).collect();
            let around = Outlines {
                layer: outlines[index],
                below: outlines[index - 1],
                above: outlines[index + 1],
            };
            anchor(&mut regions, &widths, around).map_err(|e| e.to_string())?;
            let same = (regions.iter().zip(shares)).all(|(own, layers)| *own == layers[index]);
            Ok((!same).then_some(regions))
        })
        .collect::<Result<_, String>>()?;
    if anchored.iter().all(Option::is_none) {
        return Ok(None);
    }
    let mut all = shares.to_vec();
    for (index, regions) in anchored.into_iter().enumerate() {
        for (layers, own) in all.iter_mut().zip(regions.into_iter().flatten()) {
            layers[index] = own;
        }
    }
    Ok(Some(all))
}

/// A set of walls, as deep as it matters here.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Walls {
    pub loops: usize,
    /// The outer wall's width.
    pub outer: Coord,
    /// The spacing of the walls inside it.
    pub spacing: Coord,
}

/// The parts of the `others` on a layer that the walls round `own` are to
/// be laid round too and then taken off: those its bridges hang from,
/// within reach of its walls.
pub(crate) fn along_bridges(
    own: &[ExPolygon],
    others: &[ExPolygon],
    walls: Walls,
    layer: &[ExPolygon],
    below: &[ExPolygon],
) -> Result<Vec<ExPolygon>, ClipError> {
    if walls.loops == 0 || others.is_empty() {
        return Ok(Vec::new());
    }
    let hanging = over_air(own, below, walls.outer)?;
    if hanging.is_empty() {
        return Ok(Vec::new());
    }
    // Far enough for the walls along the far side of these parts to stay
    // off the bridge's anchor, and for walls over fill that hangs over air
    // to find the bridge anchored there.
    let deep = walls.outer + walls.loops as Coord * walls.spacing;
    let mut found = edge_clip::intersection(
        others,
        &edge_clip::offset(&hanging, deep + walls.outer + scaled(MARGIN), JOIN)?,
    )?;
    // Only those the bridge hangs from, past the strips they gave it.
    let along = edge_clip::offset(&hanging, 2 * walls.outer, JOIN)?;
    let mut kept = Vec::with_capacity(found.len());
    for part in found.drain(..) {
        if touches(&part, &along)? {
            kept.push(part);
        }
    }
    // Along the outline of the part a neighbour may be thinner than the
    // walls: the air past it goes with it, so that the walls there go too.
    // The air past the outline of `own` keeps its walls.
    if !kept.is_empty() {
        let solid = [layer, &edge_clip::offset(own, walls.outer / 2, JOIN)?[..]].concat();
        let past = edge_clip::difference(
            &edge_clip::offset(&kept, deep, JOIN)?,
            &edge_clip::union_ex(&solid)?,
        )?;
        kept.extend(past);
    }
    Ok(kept)
}

/// The pieces of a layer several regions have (`by_region`) as the walls
/// they share go round them. The walls of an object with pieces of more
/// than one are laid round all of them grown by [`SAFETY`] to become one
/// (Layer.cpp `make_perimeters`): where a corner of one region lies on
/// another's slanting edge, rounding leaves a crack of a nanometre between
/// them, which would be walled on both sides. Those of an object with one
/// region alone go round it as it is. `owner` is the object a piece is of.
pub(crate) fn as_one(
    by_region: &[&[ExPolygon]],
    owner: &dyn Fn(&ExPolygon) -> Result<usize, ClipError>,
) -> Result<Vec<ExPolygon>, ClipError> {
    // Each object's pieces, the first region it has and whether it has more.
    let mut objects: BTreeMap<usize, (Vec<ExPolygon>, usize, bool)> = BTreeMap::new();
    for (region, pieces) in by_region.iter().enumerate() {
        for piece in *pieces {
            let (own, first, several) =
                (objects.entry(owner(piece)?)).or_insert_with(|| (Vec::new(), region, false));
            own.push(piece.clone());
            *several |= *first != region;
        }
    }
    let mut united = Vec::new();
    for (own, _, several) in objects.into_values() {
        united.extend(match several {
            true => edge_clip::offset(&own, SAFETY, JOIN)?,
            false => own,
        });
    }
    Ok(united)
}

#[cfg(test)]
mod tests {
    use edge_geom::{Point2, Polygon};

    use super::*;

    fn block(x0: f64, y0: f64, x1: f64, y1: f64) -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
                    .map(|(x, y)| Point2::from_mm(x, y))
                    .to_vec(),
            },
            holes: Vec::new(),
        }
    }

    fn area(regions: &[ExPolygon]) -> f64 {
        regions.iter().map(ExPolygon::area_mm2).sum()
    }

    fn same(found: f64, wanted: f64) {
        assert!((found - wanted).abs() < 1e-3, "{found} for {wanted}");
    }

    #[test]
    fn walls_are_laid_round_one_object_at_a_time() {
        let halves = [block(0.0, 0.0, 5.0, 10.0), block(5.0, 0.0, 10.0, 10.0)];
        // Another object that stands against the first, all of one region.
        let beside = block(10.0, 0.0, 20.0, 10.0);
        let owner = |piece: &ExPolygon| {
            let middle = piece
                .contour
                .points
                .iter()
                .map(|point| point.x)
                .sum::<Coord>()
                / 4;
            Ok(usize::from(middle > scaled(10.0)))
        };
        let first = [halves[0].clone(), beside.clone()];
        let made = as_one(&[&first, &halves[1..]], &owner).unwrap();
        assert_eq!(made.len(), 2);
        assert_eq!(made[1], beside);
        let grown = 1e-6 * SAFETY as f64;
        let wanted = (10.0 + 2.0 * grown).powi(2);
        assert!((made[0].area_mm2() - wanted).abs() < 1e-7);
        // One region alone is left as it is, whatever the other object has.
        assert_eq!(
            as_one(&[&halves[..1], std::slice::from_ref(&beside)], &owner).unwrap(),
            first
        );
    }

    const WALL: Coord = 500_000;

    /// Two posts 10 x 20 mm, 10 mm apart, and a deck between their tops.
    fn posts() -> Vec<ExPolygon> {
        vec![block(0.0, 0.0, 10.0, 20.0), block(20.0, 0.0, 30.0, 20.0)]
    }

    fn deck() -> Vec<ExPolygon> {
        vec![block(10.0, 0.0, 20.0, 20.0)]
    }

    #[test]
    fn a_bridge_takes_a_strip_as_wide_as_a_wall_of_each_neighbour() {
        let whole = [block(0.0, 0.0, 30.0, 20.0)];
        let around = Outlines {
            layer: &whole,
            below: &posts(),
            above: &whole,
        };
        let mut regions = vec![posts(), deck()];
        anchor(&mut regions, &[WALL, WALL], around).unwrap();
        // 0.5 mm of each post, but for the 0.5 mm its own outer wall takes
        // at either end: 0.5 x 19 mm twice.
        same(area(&regions[0]), 381.0);
        same(area(&regions[1]), 219.0);
        same(
            area(&edge_clip::union_ex(&regions.concat()).unwrap()),
            600.0,
        );

        // As wide as the neighbour's wall, not as the bridge's.
        let mut regions = vec![posts(), deck()];
        anchor(&mut regions, &[WALL, WALL / 2], around).unwrap();
        same(area(&regions[1]), 219.0);
    }

    #[test]
    fn a_top_surface_and_a_narrow_overhang_give_no_strip() {
        let whole = [block(0.0, 0.0, 30.0, 20.0)];
        // The posts end with this layer: their tops are seen.
        let mut regions = vec![posts(), deck()];
        let ending = Outlines {
            layer: &whole,
            below: &posts(),
            above: &deck(),
        };
        anchor(&mut regions, &[WALL, WALL], ending).unwrap();
        assert_eq!(regions, [posts(), deck()]);

        // 0.9 mm over air is less than two walls: they lay it.
        let below = [block(0.0, 0.0, 10.0, 20.0), block(10.9, 0.0, 30.0, 20.0)];
        let own = [below.to_vec(), vec![block(10.0, 0.0, 10.9, 20.0)]];
        let mut regions = own.to_vec();
        let narrow = Outlines {
            layer: &whole,
            below: &below,
            above: &whole,
        };
        anchor(&mut regions, &[WALL, WALL], narrow).unwrap();
        assert_eq!(regions, own);
    }

    #[test]
    fn neither_the_first_layer_nor_the_last_gives_strips() {
        let whole = vec![block(0.0, 0.0, 30.0, 20.0)];
        let shares = vec![vec![posts(); 4], vec![Vec::new(), deck(), deck(), deck()]];
        let posts = posts();
        let outlines: Vec<&[ExPolygon]> = vec![&posts, &whole, &whole, &whole];
        let wall = |_: usize, _: usize| Ok(WALL);
        let anchored = anchor_all(&shares, &outlines, &wall).unwrap().unwrap();
        same(area(&anchored[1][1]), 219.0);
        // Carried all over by the layer below.
        assert_eq!(anchored[1][2..], shares[1][2..]);
        // The same bridge on the last layer.
        let anchored = anchor_all(
            &[vec![posts.clone(); 2], vec![Vec::new(), deck()]],
            &outlines[..2],
            &wall,
        );
        assert_eq!(anchored.unwrap(), None);
    }

    #[test]
    fn walls_are_laid_round_the_neighbours_a_bridge_hangs_from() {
        let whole = [block(0.0, 0.0, 30.0, 20.0)];
        let walls = Walls {
            loops: 2,
            outer: WALL,
            spacing: 400_000,
        };
        let found = along_bridges(&deck(), &posts(), walls, &whole, &posts()).unwrap();
        // Of each post 0.5 + 2 x 0.4 + 0.5 + 3 = 4.8 mm, 96 mm2, and past
        // its two ends a strip 1.3 mm deep and 4.8 + 2 x 1.3 = 7.4 long,
        // but for 0.25 mm round the deck: 9.62 - 1.55 x 0.25 = 9.2325.
        same(area(&found), 2.0 * (96.0 + 2.0 * 9.2325));

        // A post the deck only comes near, 1.5 mm off, is left alone.
        let near = [block(0.0, 0.0, 10.0, 20.0), block(21.5, 0.0, 30.0, 20.0)];
        let layer = [&near[..], &deck()].concat();
        let found = along_bridges(&deck(), &near, walls, &layer, &near).unwrap();
        assert!(
            found
                .iter()
                .all(|part| { (part.contour.points.iter()).all(|point| point.x < scaled(12.0)) })
        );
        // Nor is there any with no walls, or nothing over air.
        let none = Walls { loops: 0, ..walls };
        assert!(
            along_bridges(&deck(), &posts(), none, &whole, &posts())
                .unwrap()
                .is_empty()
        );
        assert!(
            along_bridges(&deck(), &posts(), walls, &whole, &whole)
                .unwrap()
                .is_empty()
        );
    }
}
