//! Beams between the materials of an object (`interlocking_beam`): each two
//! of its regions whose outer walls are in different filaments, parts,
//! modifiers and painted colours alike, are keyed into each other where
//! they touch (InterlockingGenerator.cpp `generate_interlocking_structure`;
//! `edge_slice::interlock` does it for two).

use std::collections::BTreeMap;

use edge_config::{ConfigError, Settings};
use edge_geom::{Coord, ExPolygon, Point2, scaled};
use edge_perimeter::WallSettings;
use edge_slice::{Beams, LayerRegions, Side};
use rayon::prelude::*;

use crate::{Failure, regions::Regions};

/// The beams asked for, if any: none with a width, height or depth of
/// nothing, as in the reference.
pub(crate) fn asked(settings: &Settings) -> Result<Option<Beams>, ConfigError> {
    let on = settings.flag("interlocking_beam")? == Some(true);
    let count = |key: &str| -> Result<usize, ConfigError> {
        Ok(usize::try_from(settings.integer(key)?.unwrap_or(2)).unwrap_or(0))
    };
    let width = settings.float("interlocking_beam_width")?.unwrap_or(0.8);
    let beams = Beams {
        width: scaled(width),
        layers: count("interlocking_beam_layer_count")?,
        depth: count("interlocking_depth")?,
        avoidance: count("interlocking_boundary_avoidance")?,
        angle: settings.float("interlocking_orientation")?.unwrap_or(22.5),
    };
    let some = on && width >= 1e-4 && beams.layers > 0 && beams.depth > 0;
    Ok(some.then_some(beams))
}

/// One object's share of a plate's layers.
pub(crate) struct Object {
    /// Its middle, which the beams are laid out from.
    pub(crate) middle: Point2,
    /// The regions of its parts, in the order the parts come.
    pub(crate) keys: Vec<usize>,
}

/// Each region's layers, those of one object, from its middle.
type Shares = BTreeMap<usize, Vec<Vec<ExPolygon>>>;

/// Lays the beams in every one of `objects`; `owner` tells which of them an
/// island starting at a point is of.
pub(crate) fn lay(
    layers: &mut [LayerRegions],
    beams: &Beams,
    objects: &[Object],
    owner: &(dyn Fn(Point2) -> usize + Sync),
    regions: &Regions,
    plate: &Settings,
) -> Result<(), Failure> {
    // One on another is a layer in one filament on a layer in another.
    let mut keys = (layers.iter()).flat_map(|layer| layer.by_filament.iter().map(|(key, _)| *key));
    let first = keys.next();
    if keys.all(|key| Some(key) == first) {
        return Ok(());
    }
    // Whose each piece is.
    let of = |piece: &ExPolygon| (piece.contour.points.first()).map_or(0, |point| owner(*point));
    let count = layers.len();
    let mut shares: Vec<Shares> = objects.iter().map(|_| Shares::new()).collect();
    for (index, layer) in layers.iter().enumerate() {
        for (key, own) in &layer.by_filament {
            for piece in own {
                let at = of(piece);
                let (Some(shares), Some(object)) = (shares.get_mut(at), objects.get(at)) else {
                    continue;
                };
                let theirs = shares
                    .entry(*key)
                    .or_insert_with(|| vec![Vec::new(); count]);
                theirs[index].push(moved(piece, -object.middle.x, -object.middle.y));
            }
        }
    }
    let mut walls: BTreeMap<usize, Coord> = BTreeMap::new();
    for key in shares.iter().flat_map(Shares::keys) {
        let own = regions.own(*key).map_or(plate, |region| &region.settings);
        let outer = WallSettings::from_settings(own)?.params(0.1, false)?.outer;
        walls.insert(*key, outer.scaled_width());
    }
    for (at, (mut shares, object)) in shares.into_iter().zip(objects).enumerate() {
        // The parts' own first, in their order, then what modifiers and
        // paint made of them: which of two is the first says which has the
        // first half of each cell.
        let mut keys: Vec<usize> = Vec::with_capacity(shares.len());
        for key in object.keys.iter().chain(shares.keys()) {
            if shares.contains_key(key) && !keys.contains(key) {
                keys.push(*key);
            }
        }
        // Its own layers and no more (`layer_count`): over its last one is
        // no face, though another object on the plate go on higher.
        let high = (shares.values())
            .filter_map(|own| own.iter().rposition(|pieces| !pieces.is_empty()))
            .max()
            .map_or(0, |last| last + 1);
        shares.values_mut().for_each(|own| own.truncate(high));
        let mut changed = vec![false; high];
        for (first, a) in keys.iter().enumerate() {
            for b in &keys[first + 1..] {
                if regions.features(*a).outer_wall() == regions.features(*b).outer_wall() {
                    continue;
                }
                let mut of_a = shares.remove(a).unwrap_or_default();
                let mut of_b = shares.remove(b).unwrap_or_default();
                let keyed = edge_slice::interlock(
                    Side {
                        layers: &mut of_a,
                        wall: walls[a],
                    },
                    Side {
                        layers: &mut of_b,
                        wall: walls[b],
                    },
                    beams,
                )?;
                for (changed, keyed) in changed.iter_mut().zip(keyed) {
                    *changed |= keyed;
                }
                shares.insert(*a, of_a);
                shares.insert(*b, of_b);
            }
        }
        layers
            .par_iter_mut()
            .enumerate()
            .filter(|(index, _)| changed.get(*index) == Some(&true))
            .try_for_each(|(index, layer)| put_back(layer, index, at, &of, object.middle, &shares))
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// Puts what an object's regions have now in place of what they had on a
/// layer.
fn put_back(
    layer: &mut LayerRegions,
    index: usize,
    at: usize,
    of: &(dyn Fn(&ExPolygon) -> usize + Sync),
    middle: Point2,
    shares: &Shares,
) -> Result<(), edge_clip::ClipError> {
    /// A micrometre: less than that past the outline is rounding.
    const HAIR: Coord = 1_000;
    let mut now: BTreeMap<usize, Vec<ExPolygon>> = std::mem::take(&mut layer.by_filament)
        .into_iter()
        .map(|(key, mut own)| {
            own.retain(|piece| of(piece) != at);
            (key, own)
        })
        .collect();
    let mut all = Vec::new();
    for (key, own) in shares {
        let own = (own[index].iter()).map(|piece| moved(piece, middle.x, middle.y));
        let from = all.len();
        all.extend(own);
        now.entry(*key)
            .or_default()
            .extend(all[from..].iter().cloned());
    }
    // Beams across a gap between two parts make the layer larger.
    let past = edge_clip::difference(&all, &layer.regions)?;
    if !edge_clip::opening(&past, HAIR, edge_clip::Join::MITER)?.is_empty() {
        layer.regions.extend(past);
        layer.regions = edge_clip::closing(&layer.regions, 10, edge_clip::Join::MITER)?;
    }
    layer.by_filament = (now.into_iter())
        .filter(|(_, own)| !own.is_empty())
        .collect();
    layer.cut_by_filament.clone_from(&layer.by_filament);
    Ok(())
}

fn moved(piece: &ExPolygon, x: Coord, y: Coord) -> ExPolygon {
    let ring = |ring: &edge_geom::Polygon| edge_geom::Polygon {
        points: (ring.points.iter())
            .map(|point| Point2 {
                x: point.x + x,
                y: point.y + y,
            })
            .collect(),
    };
    ExPolygon {
        contour: ring(&piece.contour),
        holes: piece.holes.iter().map(ring).collect(),
    }
}

#[cfg(test)]
mod tests {
    use edge_geom::Polygon;

    use super::*;

    fn block(x: [f64; 2]) -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: [(x[0], 0.0), (x[1], 0.0), (x[1], 20.0), (x[0], 20.0)]
                    .map(|(x, y)| Point2::from_mm(x, y))
                    .to_vec(),
            },
            holes: Vec::new(),
        }
    }

    fn layer(shares: Vec<(usize, Vec<ExPolygon>)>) -> LayerRegions {
        let all: Vec<ExPolygon> = shares.iter().flat_map(|(_, own)| own.clone()).collect();
        LayerRegions {
            z: 0.0,
            regions: edge_clip::union_ex(&all).unwrap(),
            cut_by_filament: shares.clone(),
            by_filament: shares,
            open_chains: 0,
        }
    }

    fn settings(text: &str) -> Settings {
        Settings::from_json(text).unwrap()
    }

    fn laid(layers: Vec<LayerRegions>, objects: &[[f64; 2]]) -> Vec<LayerRegions> {
        laid_as(r#"{"interlocking_beam": "1"}"#, layers, objects)
    }

    fn laid_as(
        asks: &str,
        mut layers: Vec<LayerRegions>,
        objects: &[[f64; 2]],
    ) -> Vec<LayerRegions> {
        let beams = asked(&settings(asks)).unwrap().unwrap();
        let middles: Vec<Object> = (objects.iter())
            .map(|x| Object {
                middle: Point2::from_mm((x[0] + x[1]) / 2.0, 10.0),
                keys: vec![2, 1],
            })
            .collect();
        let ends: Vec<Coord> = objects.iter().map(|x| scaled(x[1] + 1e-3)).collect();
        let owner = |point: Point2| ends.iter().position(|end| point.x <= *end).unwrap();
        let (regions, plate) = (Regions::default(), settings("{}"));
        lay(&mut layers, &beams, &middles, &owner, &regions, &plate).unwrap();
        layers
    }

    fn area(regions: &[ExPolygon]) -> f64 {
        regions.iter().map(ExPolygon::area_mm2).sum()
    }

    #[test]
    fn what_is_asked_for_is_read_and_nothing_is_no_beam() {
        let read = |text| asked(&settings(text)).unwrap();
        assert_eq!(read("{}"), None);
        let some = Beams {
            width: scaled(0.8),
            layers: 2,
            depth: 2,
            avoidance: 2,
            angle: 22.5,
        };
        assert_eq!(read(r#"{"interlocking_beam": "1"}"#), Some(some));
        assert_eq!(
            read(r#"{"interlocking_beam": "1", "interlocking_beam_width": "0"}"#),
            None
        );
        assert_eq!(
            read(r#"{"interlocking_beam": "1", "interlocking_depth": "0"}"#),
            None
        );
        let open = Beams {
            avoidance: 0,
            ..some
        };
        assert_eq!(
            read(r#"{"interlocking_beam": "1", "interlocking_boundary_avoidance": "0"}"#),
            Some(open)
        );
    }

    /// Two objects alike are keyed alike wherever they stand, each from its
    /// own middle, and not to each other though the second's first filament
    /// is a hair from the first's second.
    #[test]
    fn each_object_is_keyed_by_itself() {
        let apart = 40.05;
        let shares = |x: f64| [block([x, x + 20.0]), block([x + 20.0, x + 40.0])];
        let ([a, b], [c, d]) = (shares(0.0), shares(apart));
        let two = layer(vec![(1, vec![a.clone(), c]), (2, vec![b.clone(), d])]);
        let one = laid(
            vec![layer(vec![(1, vec![a]), (2, vec![b])]); 12],
            &[[0.0, 40.0]],
        );
        let both = laid(vec![two; 12], &[[0.0, 40.0], [apart, apart + 40.0]]);
        for (one, both) in one.iter().zip(&both) {
            for (alone, two) in one.by_filament.iter().zip(&both.by_filament) {
                assert_eq!(alone.0, two.0);
                assert!((2.0 * area(&alone.1) - area(&two.1)).abs() < 1e-3);
            }
            assert!((area(&both.regions) - 1600.0).abs() < 1e-3);
            assert_eq!(both.by_filament, both.cut_by_filament);
        }
        // Keyed in the middle and not at the bed.
        assert_eq!(one[0].by_filament[0].1.len(), 1);
        let reach = |own: &[ExPolygon]| {
            let xs = own.iter().flat_map(|own| &own.contour.points);
            xs.map(|point| point.x).max().unwrap()
        };
        assert_eq!(reach(&one[0].by_filament[0].1), scaled(20.0));
        assert!(reach(&one[5].by_filament[0].1) > scaled(21.0));
    }

    /// One part on another: every layer is in one filament, and beams of
    /// each go into the other.
    #[test]
    fn a_part_on_another_is_keyed_too() {
        let own = |key| layer(vec![(key, vec![block([0.0, 20.0])])]);
        let mut layers = vec![own(1); 12];
        layers.extend(vec![own(2); 12]);
        let keyed = laid(layers, &[[0.0, 20.0]]);
        let of = |layer: &LayerRegions| -> Vec<usize> {
            layer.by_filament.iter().map(|(key, _)| *key).collect()
        };
        assert_eq!(of(&keyed[0]), [1]);
        assert_eq!(of(&keyed[11]), [1, 2]);
        assert_eq!(of(&keyed[12]), [1, 2]);
        assert_eq!(of(&keyed[23]), [2]);
    }

    /// The top of an object is where its own layers end, however high
    /// another beside it goes on.
    #[test]
    fn a_taller_object_beside_it_changes_nothing() {
        // A narrow part, and a wider one on it.
        let own = |at: usize, high: bool| {
            let mut shares = match at < 7 {
                true => vec![(1, vec![block([0.0, 20.0])])],
                false => vec![(2, vec![block([-6.0, 26.0])])],
            };
            if high {
                shares.push((3, vec![block([60.0, 80.0])]));
            }
            layer(shares)
        };
        let stack = |high| -> Vec<LayerRegions> { (0..11).map(|at| own(at, high)).collect() };
        // Beams up to the outside, where the top's cells count.
        let asks = r#"{"interlocking_beam": "1", "interlocking_boundary_avoidance": "0"}"#;
        let alone = laid_as(asks, stack(false), &[[-6.0, 26.0]]);
        let mut layers = stack(true);
        layers.extend(vec![layer(vec![(3, vec![block([60.0, 80.0])])]); 4]);
        let beside = laid_as(asks, layers, &[[-6.0, 26.0], [60.0, 80.0]]);
        for (at, (alone, beside)) in alone.iter().zip(&beside).enumerate() {
            for key in [1, 2] {
                let of = |layer: &LayerRegions| -> f64 {
                    let its = layer.by_filament.iter().find(|(own, _)| *own == key);
                    its.map_or(0.0, |(_, own)| area(own))
                };
                assert!((of(alone) - of(beside)).abs() < 1e-3, "layer {at}, {key}");
            }
        }
    }
}
