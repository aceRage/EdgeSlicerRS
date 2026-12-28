//! The bias of a mixed filament (`mixed_filament_component_bias_enabled`, with
//! `component_a_surface_offset` and `component_b_surface_offset` of its row):
//! where one of its pair is laid, the object's surface is that much further in,
//! so that the other shows more (PrintObjectSlice.cpp
//! `apply_mixed_component_surface_offsets` for paint and
//! `apply_mixed_region_surface_offsets` for parts; MixedFilament.cpp
//! `component_surface_offset`).
//!
//! It is done to the layers as cut, once paint is shared out, so everything
//! after it (walls, tops and bottoms, supports) goes by the surface moved in.
//! As in the reference, a pattern with an order for each wall has none, and
//! with `dithering_local_z_mode` nothing has.
//!
//! Not as the reference, on purpose:
//! - It goes by the filament that is laid. The reference asks which one it is
//!   by the number of the object's layer, where a painted patch counts from its
//!   own first layer and a gradient goes by its height: it then moves in layers
//!   of the other filament, as many as not.
//! - Only the object's surface moves. The reference shrinks the whole area,
//!   also where it meets the rest of the object, and leaves a gap inside.
//! - Layers laid as a thinner one of each filament hold both, so they stay
//!   where they are, which is said; the reference moves every other one in,
//!   both filaments of it.
//! - A piece too thin to be moved in stays where it is, which is said; the
//!   reference leaves it out.

use std::collections::BTreeMap;

use edge_clip::{ClipError, Join};
use edge_config::mixed::{Mixed, Row, Turns};
use edge_config::{ConfigError, Settings};
use edge_geom::{Coord, ExPolygon, scaled};
use edge_slice::LayerRegions;

use crate::regions::Regions;
use crate::sublayers::Asked;

/// What cutting areas out of one another leaves between them, five times the
/// reference's `EPSILON`, as for paint.
const HAIR: Coord = 500;

/// What a mix moves in: the surface where `filament` is laid, by `by`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Inset {
    filament: usize,
    by: Coord,
}

/// An area of a layer whose surface moves in, and how far.
pub(crate) type Moved = (ExPolygon, Coord);

/// The bias of each mixed filament that has one, by its number.
#[derive(Clone, Debug, Default)]
pub(crate) struct Insets {
    of: BTreeMap<usize, Inset>,
    /// How wide what is left of a piece is to be at least.
    least: Coord,
}

/// Whether the project has its mixes' bias used at all.
pub(crate) fn asked(settings: &Settings) -> Result<bool, ConfigError> {
    Ok(settings
        .flag("mixed_filament_component_bias_enabled")?
        .unwrap_or(false))
}

/// Why `row` is never moved in, if it isn't.
pub(crate) fn hindered(
    settings: &Settings,
    row: &Row,
) -> Result<Option<&'static str>, ConfigError> {
    Ok(if settings.flag("dithering_local_z_mode")? == Some(true) {
        Some("with dithering_local_z_mode")
    } else if row.pattern.len() > 1 {
        Some("where each wall has an order of its own")
    } else if row.turns == Turns::Picture {
        Some("where a picture says what is laid")
    } else {
        None
    })
}

impl Insets {
    /// Those of the mixes in `used`; `nozzle` is how wide the nozzle of a
    /// loaded filament is, in mm. A row's two are on nozzles of one size
    /// ([`crate::mixed::refuse_sizes`]).
    pub(crate) fn of(
        settings: &Settings,
        mixed: &Mixed,
        used: &[usize],
        nozzle: impl Fn(usize) -> f64,
    ) -> Result<Self, ConfigError> {
        let mut insets = Self::default();
        if !asked(settings)? {
            return Ok(insets);
        }
        for number in used {
            let Some(row) = mixed.row(*number) else {
                continue;
            };
            if hindered(settings, row)?.is_some() {
                continue;
            }
            let width = nozzle(row.a);
            let bias = row.bias_within(width);
            if bias == 0.0 {
                continue;
            }
            let filament = if bias > 0.0 { row.b } else { row.a };
            let by = scaled(f64::from(bias.abs()));
            insets.least = insets.least.max(scaled(width / 2.0));
            insets.of.insert(*number, Inset { filament, by });
        }
        Ok(insets)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.of.is_empty()
    }

    /// How far the surface moves in where mix `number` is laid in `filament`.
    pub(crate) fn by(&self, number: usize, filament: usize) -> Option<Coord> {
        (self.of.get(&number))
            .filter(|inset| inset.filament == filament)
            .map(|inset| inset.by)
    }

    /// The mix that region `key` shows on its outside, where that is one to be
    /// moved in. Layers that hold each of its filaments are not.
    pub(crate) fn shown(
        &self,
        thinner: &Asked,
        mixed: &Mixed,
        regions: &Regions,
        key: usize,
    ) -> Option<usize> {
        let number = regions.laid(key).outer_wall();
        (self.of.contains_key(&number) && !thinner.region(mixed, regions, key, number))
            .then_some(number)
    }

    /// Moves the surface of a layer in: where `patches` are, which are painted,
    /// and in the regions `of_region` gives a way for. A layer all in one region
    /// is in `base`. How many pieces were too thin and stayed is given back.
    pub(crate) fn move_in(
        &self,
        layer: &mut LayerRegions,
        patches: &[Moved],
        of_region: impl Fn(usize) -> Option<Coord>,
        base: usize,
    ) -> Result<usize, ClipError> {
        let mut pieces: Vec<Moved> = patches.to_vec();
        let whole = [(base, layer.regions.clone())];
        let own = match layer.by_filament.is_empty() {
            true => &whole[..],
            false => &layer.by_filament[..],
        };
        for (key, area) in own {
            if let Some(by) = of_region(*key) {
                pieces.extend(area.iter().map(|piece| (piece.clone(), by)));
            }
        }
        if pieces.is_empty() {
            return Ok(0);
        }
        // Each object's outline by itself: those that touch keep one each.
        let mut within: BTreeMap<Coord, Vec<ExPolygon>> = BTreeMap::new();
        for (_, by) in &pieces {
            if within.contains_key(by) {
                continue;
            }
            let mut area = Vec::new();
            for outline in &layer.regions {
                let one = std::slice::from_ref(outline);
                area.extend(edge_clip::offset(one, -*by, Join::MITER)?);
            }
            within.insert(*by, area);
        }
        let mut stayed = 0;
        let mut gone: Vec<ExPolygon> = Vec::new();
        for (piece, by) in &pieces {
            let piece = std::slice::from_ref(piece);
            let left = edge_clip::intersection(piece, &within[by])?;
            let strip = edge_clip::difference(piece, &within[by])?;
            if edge_clip::opening(&strip, HAIR, Join::MITER)?.is_empty() {
                continue;
            }
            if edge_clip::opening(&left, self.least / 2, Join::MITER)?.is_empty() {
                stayed += 1;
                continue;
            }
            gone.extend(strip);
        }
        if gone.is_empty() {
            return Ok(stayed);
        }
        let gone = edge_clip::union_ex(&gone)?;
        let without = |area: &[ExPolygon]| {
            let left = edge_clip::difference(area, &gone)?;
            edge_clip::opening(&left, HAIR, Join::MITER)
        };
        let mut regions = Vec::new();
        for outline in &layer.regions {
            regions.extend(without(std::slice::from_ref(outline))?);
        }
        layer.regions = regions;
        for shares in [&mut layer.by_filament, &mut layer.cut_by_filament] {
            for (_, area) in shares.iter_mut() {
                *area = without(area)?;
            }
            shares.retain(|(_, area)| !area.is_empty());
        }
        Ok(stayed)
    }
}

/// What is said where pieces were too thin to be moved in.
pub(crate) fn stayed(pieces: usize) -> Option<String> {
    (pieces > 0).then(|| {
        format!(
            "mixed_filament_component_bias_enabled: {pieces} pieces of layers are too thin to have \
             their surface moved in, and stay as they are"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use edge_geom::{Point2, Polygon, unscaled};

    fn block(from: [f64; 2], to: [f64; 2]) -> ExPolygon {
        let corners = [from, [to[0], from[1]], to, [from[0], to[1]]];
        ExPolygon {
            contour: Polygon {
                points: corners.map(|[x, y]| Point2::from_mm(x, y)).to_vec(),
            },
            holes: Vec::new(),
        }
    }

    /// The box round some areas, in hundredths of a millimetre.
    fn reach(areas: &[ExPolygon]) -> [i64; 4] {
        let points = || areas.iter().flat_map(|area| &area.contour.points);
        let round = |at: Coord| (unscaled(at) * 100.0).round() as i64;
        [
            round(points().map(|at| at.x).min().unwrap()),
            round(points().map(|at| at.y).min().unwrap()),
            round(points().map(|at| at.x).max().unwrap()),
            round(points().map(|at| at.y).max().unwrap()),
        ]
    }

    fn layer(regions: Vec<ExPolygon>, shares: Vec<(usize, Vec<ExPolygon>)>) -> LayerRegions {
        LayerRegions {
            z: 0.1,
            regions,
            cut_by_filament: shares.clone(),
            by_filament: shares,
            open_chains: 0,
        }
    }

    fn insets(rows: &str) -> Insets {
        let on = r#"{"mixed_filament_component_bias_enabled": "1"}"#;
        let settings = Settings::from_json(on).unwrap();
        let mixed = Mixed::parse(rows, 3);
        let used: Vec<usize> = mixed.numbered().map(|(number, _)| number).collect();
        Insets::of(&settings, &mixed, &used, |_| 0.4).unwrap()
    }

    /// The part beside it stays where it is, and nothing opens between the two.
    #[test]
    fn only_the_outside_moves_in() {
        let (left, right) = (
            block([0.0, 0.0], [10.0, 10.0]),
            block([10.0, 0.0], [20.0, 10.0]),
        );
        let all = block([0.0, 0.0], [20.0, 10.0]);
        let mut layer = layer(vec![all], vec![(3, vec![left]), (4, vec![right])]);
        let insets = insets("1,2,1,1,50,0,xb0.2");
        let stayed = insets.move_in(&mut layer, &[], |key| (key == 4).then_some(scaled(0.2)), 1);
        assert_eq!(stayed.unwrap(), 0);
        for shares in [&layer.by_filament, &layer.cut_by_filament] {
            assert_eq!(reach(&shares[0].1), [0, 0, 1000, 1000]);
            assert_eq!(reach(&shares[1].1), [1000, 20, 1980, 980]);
        }
        assert_eq!(layer.regions.len(), 1);
        let area: f64 = layer.regions.iter().map(ExPolygon::area_mm2).sum();
        assert!((area - (100.0 + 9.8 * 9.6)).abs() < 1e-3, "{area}");
    }

    /// A rib too thin for that keeps its place; a patch of paint moves in alone.
    #[test]
    fn what_is_too_thin_stays() {
        let (rib, body) = (
            block([0.0, 0.0], [0.5, 10.0]),
            block([5.0, 0.0], [15.0, 10.0]),
        );
        let mut whole = layer(vec![rib.clone(), body.clone()], Vec::new());
        let insets = insets("1,2,1,1,50,0,xb0.2");
        let by = scaled(0.2);
        let stayed = insets.move_in(&mut whole, &[], |_| Some(by), 1).unwrap();
        assert_eq!(stayed, 1);
        assert_eq!(reach(&whole.regions[..1]), [0, 0, 50, 1000]);
        assert_eq!(reach(&whole.regions[1..]), [520, 20, 1480, 980]);

        let patch = block([5.0, 0.0], [15.0, 2.0]);
        let rest = block([5.0, 2.0], [15.0, 10.0]);
        let shares = vec![(1, vec![rest]), (2, vec![patch.clone()])];
        let mut painted = layer(vec![body], shares);
        let stayed = insets.move_in(&mut painted, &[(patch, by)], |_| None, 1);
        assert_eq!(stayed.unwrap(), 0);
        assert_eq!(reach(&painted.by_filament[0].1), [500, 200, 1500, 1000]);
        assert_eq!(reach(&painted.by_filament[1].1), [520, 20, 1480, 200]);
    }

    /// The second filament above 0 and the first below, no more than 0.35 mm;
    /// nothing with an order for each wall or a picture.
    #[test]
    fn a_row_says_which_filament_is_moved_in() {
        let own = |rows: &str| {
            let insets = insets(rows);
            [1, 2, 3].map(|filament| {
                insets
                    .by(4, filament)
                    .map(|by| (unscaled(by) * 1e3).round())
            })
        };
        assert_eq!(own("1,2,1,1,50,0,xb0.1"), [None, Some(100.0), None]);
        assert_eq!(own("1,2,1,1,50,0,xa0.05"), [Some(50.0), None, None]);
        assert_eq!(own("1,2,1,1,50,0,xa0.05,xb1.5"), [None, Some(350.0), None]);
        assert_eq!(own("1,2,1,1,50,0,112,xb0.1"), [None, Some(100.0), None]);
        for none in [
            "1,2,1,1,50,0,12,21,xb0.1",
            "1,2,1,1,50,0,m3,xb0.1",
            "1,2,1,1,50",
        ] {
            assert_eq!(own(none), [None; 3], "{none}");
        }
    }
}
