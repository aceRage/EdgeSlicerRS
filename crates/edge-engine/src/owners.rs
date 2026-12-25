//! A layer's outlines taken apart by object, and put together again.
//!
//! The objects of a plate are sliced together, and the reference slices
//! each by itself (PrintObjectSlice.cpp). Where they stand apart that is the
//! same. Where they touch or overlap, or come to as they are grown, what is
//! done to the outlines of a layer all at once would make one of two: it is
//! done to each object's own, and they are put together again with an outline
//! each.

use edge_clip::ClipError;
use edge_geom::{Coord, ExPolygon, Point2, scaled};
use edge_slice::LayerRegions;

use crate::Failure;
use crate::conflicts::{Apart, Cutting};

/// Whose each piece of a layer is, of the objects sliced together.
pub(crate) struct Owners<'a> {
    apart: Apart,
    /// By bounds and middle, and by place on the plate.
    objects: &'a [(Point2, Point2, Point2)],
    places: &'a [usize],
}

impl<'a> Owners<'a> {
    /// `reach` is how far out of its bounds a piece of an object may lie.
    /// Of `how` they are cut, what is done to their outlines later is left
    /// out: pieces are told by where the objects are.
    pub(crate) fn new(
        how: &Cutting,
        bodies: &[edge_3mf::Body],
        objects: &'a [(Point2, Point2, Point2)],
        places: &'a [usize],
        reach: Coord,
    ) -> Result<Self, Failure> {
        let how = Cutting {
            contour: 0,
            hole: 0,
            elephant_layers: 0,
            ..how.clone()
        };
        Ok(Self {
            apart: Apart::new(&how, bodies, objects, reach)?,
            objects,
            places,
        })
    }

    /// Whether any two objects are so near that their outlines may meet.
    pub(crate) fn crowded(&self) -> bool {
        self.apart.crowded()
    }

    /// Which of the objects the one at `place` on the plate is.
    pub(crate) fn at(&self, place: usize) -> Option<usize> {
        self.places.iter().position(|own| *own == place)
    }

    /// Takes a layer's outlines, by object.
    pub(crate) fn split(
        &self,
        layer: &mut LayerRegions,
        index: usize,
    ) -> Result<Vec<LayerRegions>, ClipError> {
        split(layer, self.objects.len(), |piece| {
            let nested = self.apart.owner(piece, index)?;
            Ok(nested.unwrap_or_else(|| crate::resin_wells::plate::owner_of(self.objects, piece)))
        })
    }

    /// Does to each object's layers by themselves what is not done layer by
    /// layer.
    pub(crate) fn each(
        &self,
        layers: &mut [LayerRegions],
        single: usize,
        done: impl Fn(usize, &mut [LayerRegions]) -> Result<(), Failure>,
    ) -> Result<(), Failure> {
        let mut own: Vec<Vec<LayerRegions>> = vec![Vec::new(); self.objects.len()];
        for (index, layer) in layers.iter_mut().enumerate() {
            for (own, layer) in own.iter_mut().zip(self.split(layer, index)?) {
                own.push(layer);
            }
        }
        for (at, own) in own.iter_mut().enumerate() {
            done(at, own)?;
        }
        let mut own: Vec<_> = own.into_iter().map(Vec::into_iter).collect();
        for layer in layers {
            together(
                layer,
                own.iter_mut().filter_map(Iterator::next).collect(),
                single,
            )?;
        }
        Ok(())
    }

    /// For what is asked of pieces later on.
    pub(crate) fn into_apart(self) -> Apart {
        self.apart
    }
}

/// Which of `objects` (bounds and middle) an island is a part of, that may
/// lie as far as `grown` out of its object's bounds: the one with the
/// smallest bounds that hold all of it, else the one it is least out of.
pub(crate) fn of_island(
    objects: &[(Point2, Point2, Point2)],
    island: &ExPolygon,
    grown: Coord,
) -> usize {
    let near = grown + scaled(0.001);
    let ends = |axis: fn(&Point2) -> Coord| {
        let along = island.contour.points.iter().map(axis);
        (along.clone().min().unwrap_or(0), along.max().unwrap_or(0))
    };
    let ((left, right), (bottom, top)) = (ends(|point| point.x), ends(|point| point.y));
    (0..objects.len())
        .min_by_key(|&at| {
            let (low, high, _) = objects[at];
            let out = (low.x - left)
                .max(right - high.x)
                .max(low.y - bottom)
                .max(top - high.y);
            let area = i128::from(high.x - low.x) * i128::from(high.y - low.y);
            (Some(out).filter(|out| *out > near), area)
        })
        .unwrap_or(0)
}

/// Takes a layer's regions and shares apart by the object each piece is a
/// part of, which `owner` gives as its place among `count`.
fn split(
    layer: &mut LayerRegions,
    count: usize,
    owner: impl Fn(&ExPolygon) -> Result<usize, ClipError>,
) -> Result<Vec<LayerRegions>, ClipError> {
    let mut own: Vec<LayerRegions> = (0..count)
        .map(|_| LayerRegions {
            z: layer.z,
            regions: Vec::new(),
            by_filament: Vec::new(),
            cut_by_filament: Vec::new(),
            open_chains: 0,
        })
        .collect();
    for region in std::mem::take(&mut layer.regions) {
        own[owner(&region)?].regions.push(region);
    }
    for (all, of) in [
        (&mut layer.by_filament, by_filament as Shares),
        (&mut layer.cut_by_filament, cut_by_filament),
    ] {
        for (key, share) in std::mem::take(all) {
            for piece in share {
                let shares = of(&mut own[owner(&piece)?]);
                match shares.last_mut() {
                    Some((last, pieces)) if *last == key => pieces.push(piece),
                    _ => shares.push((key, vec![piece])),
                }
            }
        }
    }
    Ok(own)
}

type Shares = fn(&mut LayerRegions) -> &mut Vec<(usize, Vec<ExPolygon>)>;

fn by_filament(layer: &mut LayerRegions) -> &mut Vec<(usize, Vec<ExPolygon>)> {
    &mut layer.by_filament
}

fn cut_by_filament(layer: &mut LayerRegions) -> &mut Vec<(usize, Vec<ExPolygon>)> {
    &mut layer.cut_by_filament
}

/// Puts a layer together again that was [`split`]. Objects that touch or
/// overlap keep an outline each. Where some have shares now and others none,
/// those are in the filament `single`, as all were.
pub(crate) fn together(
    layer: &mut LayerRegions,
    mut own: Vec<LayerRegions>,
    single: usize,
) -> Result<(), ClipError> {
    for of in [by_filament as Shares, cut_by_filament] {
        let shared = own.iter_mut().any(|own| !of(own).is_empty());
        let mut all: std::collections::BTreeMap<usize, Vec<ExPolygon>> = Default::default();
        for own in &mut own {
            let mut shares = std::mem::take(of(own));
            if shared && shares.is_empty() && !own.regions.is_empty() {
                shares.push((single, own.regions.clone()));
            }
            for (key, pieces) in shares {
                all.entry(key).or_default().extend(pieces);
            }
        }
        *of(layer) = (all.into_iter())
            .map(|(key, pieces)| Ok((key, edge_slice::apart(pieces)?)))
            .collect::<Result<_, ClipError>>()?;
    }
    let regions = own.into_iter().flat_map(|own| own.regions).collect();
    layer.regions = edge_slice::apart(regions)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use edge_geom::Polygon;

    use super::*;

    fn block(x0: f64, x1: f64) -> ExPolygon {
        let corners = [(x0, 0.0), (x1, 0.0), (x1, 20.0), (x0, 20.0)];
        ExPolygon {
            contour: Polygon {
                points: corners.map(|(x, y)| Point2::from_mm(x, y)).to_vec(),
            },
            holes: Vec::new(),
        }
    }

    /// Objects 20 mm wide, the first from 0 and the last from 50 on.
    fn owner(piece: &ExPolygon) -> Result<usize, ClipError> {
        let across = piece.contour.points.iter().map(|point| point.x);
        let middle = (across.clone().min().unwrap() + across.max().unwrap()) / 2;
        Ok((middle / scaled(20.0)).min(2) as usize)
    }

    fn sizes(regions: &[ExPolygon]) -> Vec<f64> {
        (regions.iter())
            .map(|region| (region.area_mm2() * 10.0).round() / 10.0)
            .collect()
    }

    #[test]
    fn objects_that_touch_come_together_with_an_outline_each() {
        let blocks = [block(0.0, 20.0), block(20.0, 40.0), block(50.0, 70.0)];
        let shares = vec![
            (
                1,
                vec![blocks[0].clone(), block(20.0, 30.0), blocks[2].clone()],
            ),
            (2, vec![block(30.0, 40.0)]),
        ];
        let mut layer = LayerRegions {
            z: 0.1,
            regions: blocks.to_vec(),
            by_filament: shares.clone(),
            cut_by_filament: shares.clone(),
            open_chains: 3,
        };
        let own = split(&mut layer, 3, owner).unwrap();
        assert!(layer.regions.is_empty() && layer.by_filament.is_empty());
        assert_eq!(own[0].by_filament, [(1, vec![blocks[0].clone()])]);
        assert_eq!(own[1].by_filament, own[1].cut_by_filament);
        assert_eq!(own[1].by_filament[1], (2, vec![block(30.0, 40.0)]));
        together(&mut layer, own, 1).unwrap();
        assert_eq!(sizes(&layer.regions), [400.0; 3]);
        for shares in [&layer.by_filament, &layer.cut_by_filament] {
            assert_eq!(shares.len(), 2);
            assert_eq!(sizes(&shares[0].1), [400.0, 200.0, 400.0]);
            assert_eq!(sizes(&shares[1].1), [200.0]);
        }
        assert_eq!(layer.open_chains, 3);
    }

    #[test]
    fn a_share_given_to_one_object_leaves_the_others_theirs() {
        let mut layer = LayerRegions {
            z: 0.1,
            regions: vec![block(0.0, 20.0), block(20.0, 40.0)],
            by_filament: Vec::new(),
            cut_by_filament: Vec::new(),
            open_chains: 0,
        };
        let mut own = split(&mut layer, 3, owner).unwrap();
        own[1].by_filament = vec![(4, vec![block(20.0, 40.0)])];
        together(&mut layer, own, 1).unwrap();
        let expected = [(1, vec![block(0.0, 20.0)]), (4, vec![block(20.0, 40.0)])];
        assert_eq!(layer.by_filament.len(), 2);
        for ((key, share), (own, pieces)) in layer.by_filament.iter().zip(&expected) {
            assert_eq!((key, sizes(share)), (own, sizes(pieces)));
        }
        assert!(layer.cut_by_filament.is_empty());
    }

    #[test]
    fn an_island_is_told_by_the_whole_of_it() {
        let bounds = |x0: f64, x1: f64| {
            let corner = Point2::from_mm(x0, 0.0);
            (corner, Point2::from_mm(x1, 20.0), corner)
        };
        // Two that touch, and one stood within the first's bounds.
        let objects = [bounds(0.0, 20.0), bounds(20.0, 40.0), bounds(5.0, 10.0)];
        let grown = scaled(0.1);
        let of = |x0: f64, x1: f64| of_island(&objects, &block(x0, x1), grown);
        assert_eq!(of(0.0, 20.0), 0);
        assert_eq!(of(20.0, 40.0), 1);
        assert_eq!(of(-0.1, 20.1), 0);
        assert_eq!(of(19.9, 40.1), 1);
        assert_eq!(of(4.9, 10.1), 2);
        assert_eq!(of(12.0, 18.0), 0);
    }
}
