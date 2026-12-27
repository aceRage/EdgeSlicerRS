//! The layer heights that mixed filaments ask for where they are painted
//! (PrintObject.cpp `update_layer_height_profile`): thin ones all alike
//! (`dithering_z_step_size`), or each as thick as the part of the mix its
//! filament has (`mixed_filament_gradient_mode`). They stand in for the
//! object's own ranges and profile, as there; an object nothing is painted
//! on keeps its own.

use std::collections::BTreeMap;

use edge_config::Settings;
use edge_config::mixed::Mixed;
use edge_slice::layering::HeightRange;

use crate::Failure;

const EPSILON: f64 = 1e-4;
/// How high a level triangle is taken to reach.
const LEVEL: f64 = 0.01;
/// More turns than any print has: the reference stops at as many.
const MOST_TURNS: usize = 200_000;

/// From and to, in the object's own heights.
type Reach = (f64, f64);

/// How thick the layers of a mix's first and second filament are.
type Turn = (f64, f64);

/// How the heights go.
#[derive(Clone, Debug, PartialEq)]
enum How {
    /// Every layer as thick as this; everywhere, or where a mix is painted.
    Step { height: f64, everywhere: bool },
    /// The two filaments of each mix by turns, each as thick as its part.
    Turns(BTreeMap<usize, Turn>),
}

/// What a plate's mixes ask of its layers' heights.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Heights {
    how: Option<How>,
    /// Where each mix is painted on each object, by the object's place.
    painted: BTreeMap<usize, BTreeMap<usize, Vec<Reach>>>,
}

impl Heights {
    /// `painted` as the project has it, the objects anywhere in height.
    pub(crate) fn of(settings: &Settings, painted: &[edge_3mf::Painted]) -> Result<Self, Failure> {
        let mixed = Mixed::read(settings)?;
        let number = |key: &str, usual: f64| settings.float(key).map(|own| own.unwrap_or(usual));
        let step = number("dithering_z_step_size", 0.0)?;
        let how = if settings.flag("mixed_filament_gradient_mode")? == Some(true) {
            let low = number("mixed_filament_height_lower_bound", 0.04)?.max(0.01);
            let high = number("mixed_filament_height_upper_bound", 0.16)?.max(low);
            let over = |share: f64| (low + share * (high - low)).max(0.01);
            let turns = mixed.numbered().map(|(number, row)| {
                let second = f64::from(row.mix_b.clamp(0, 100)) / 100.0;
                (number, (over(1.0 - second), over(second)))
            });
            How::Turns(turns.collect())
        } else if settings.flag("dithering_local_z_mode")? != Some(true) && step > EPSILON {
            How::Step {
                height: step,
                everywhere: settings.flag("dithering_step_painted_zones_only")? == Some(false),
            }
        } else {
            return Ok(Self::default());
        };
        let mut reaches: BTreeMap<usize, BTreeMap<usize, Vec<Reach>>> = BTreeMap::new();
        for object in painted {
            let bottom = (object.facets.iter().flat_map(|facet| facet.corners))
                .map(|corner| f64::from(corner[2]))
                .fold(f64::INFINITY, f64::min);
            let its = reaches.entry(object.object.unwrap_or(0)).or_default();
            for facet in &object.facets {
                let number = usize::from(facet.filament);
                if mixed.row(number).is_none() {
                    continue;
                }
                let heights = facet.corners.map(|corner| f64::from(corner[2]) - bottom);
                let low = heights.iter().copied().fold(f64::INFINITY, f64::min);
                let high = heights.iter().copied().fold(0.0, f64::max);
                its.entry(number).or_default().push((low.max(0.0), high));
            }
        }
        for reach in reaches.values_mut().flat_map(BTreeMap::values_mut) {
            merge(reach);
        }
        Ok(Self {
            how: Some(how),
            painted: reaches,
        })
    }

    /// The ranges that say how thick the layers of the object at `place` are,
    /// over `own` (its ranges that set a layer height, from the bottom up);
    /// none where its mixes ask for nothing. `height` is the object's and
    /// `usual` its layer height.
    pub(crate) fn ranges(
        &self,
        place: usize,
        own: &[HeightRange],
        height: f64,
        usual: f64,
    ) -> Option<Vec<HeightRange>> {
        let how = self.how.as_ref()?;
        let nothing = BTreeMap::new();
        let painted = self.painted.get(&place).unwrap_or(&nothing);
        // How thick the layers are to be over each reach at a height.
        let mut asked: Vec<(Vec<Reach>, Option<Turn>)> = Vec::new();
        match how {
            How::Step { everywhere, .. } => {
                let mut reach: Vec<Reach> = match everywhere {
                    true => vec![(0.0, height)],
                    false => painted.values().flatten().copied().collect(),
                };
                merge(&mut reach);
                asked.push((reach, None));
            }
            How::Turns(turns) => asked.extend(
                (painted.iter())
                    .filter_map(|(mix, reach)| Some((reach.clone(), Some(*turns.get(mix)?)))),
            ),
        }
        asked.retain(|(reach, _)| !reach.is_empty());
        if asked.is_empty() || height <= EPSILON {
            return None;
        }
        let mut kept: Vec<HeightRange> = Vec::with_capacity(own.len());
        for range in own {
            let low = range.low.max(kept.last().map_or(0.0, |last| last.high));
            let high = range.high.min(height);
            if low + EPSILON < high {
                kept.push(HeightRange {
                    low,
                    high,
                    ..*range
                });
            }
        }
        let mut edges = vec![0.0, height];
        edges.extend(kept.iter().flat_map(|range| [range.low, range.high]));
        for (reach, turns) in &asked {
            for (low, high) in reach {
                edges.extend([*low, *high]);
                if let Some((first, second)) = turns {
                    let turn = first + second;
                    let from = (low / turn).floor() - 1.0;
                    // Summed as the reference sums them.
                    let mut at = from * turn;
                    for _ in 0..MOST_TURNS {
                        if at > high + turn + EPSILON {
                            break;
                        }
                        edges.extend(
                            [at, at + first]
                                .into_iter()
                                .filter(|edge| *edge > low + EPSILON && *edge < high - EPSILON),
                        );
                        at += turn;
                    }
                }
            }
        }
        edges.sort_by(f64::total_cmp);
        edges.dedup_by(|edge, before| (*edge - *before).abs() <= EPSILON);
        let mut ranges: Vec<HeightRange> = Vec::with_capacity(edges.len());
        for edge in edges.windows(2) {
            let (low, high) = (edge[0], edge[1]);
            if high <= low + EPSILON {
                continue;
            }
            let middle = 0.5 * (low + high);
            let thinnest = (asked.iter())
                .filter(|(reach, _)| reach.iter().any(|reach| within(*reach, middle)))
                .map(|(_, turns)| match (turns, how) {
                    (Some((first, second)), _) => {
                        let turn = (first + second).max(0.01);
                        if middle.max(0.0) % turn < *first {
                            *first
                        } else {
                            *second
                        }
                    }
                    (None, How::Step { height, .. }) => *height,
                    (None, How::Turns(_)) => usual,
                })
                .reduce(f64::min);
            let set = (kept.iter()).find(|range| within((range.low, range.high), middle));
            let layer_height =
                thinnest.unwrap_or_else(|| set.map_or(usual, |range| range.layer_height));
            if (layer_height - usual).abs() <= EPSILON {
                continue;
            }
            match ranges.last_mut() {
                Some(last)
                    if (last.layer_height - layer_height).abs() <= EPSILON
                        && (last.high - low).abs() <= EPSILON =>
                {
                    last.high = high;
                }
                _ => ranges.push(HeightRange {
                    low,
                    high,
                    layer_height,
                }),
            }
        }
        Some(ranges)
    }
}

fn within((low, high): Reach, at: f64) -> bool {
    at + EPSILON >= low && at < high - EPSILON
}

/// Sorts what is painted and joins what touches (`sort_and_merge_layer_ranges`),
/// a level triangle taken for a hundredth of a millimetre.
fn merge(reaches: &mut Vec<Reach>) {
    for reach in reaches.iter_mut() {
        if reach.1 <= reach.0 + EPSILON {
            let middle = reach.0;
            *reach = ((middle - LEVEL * 0.5).max(0.0), middle + LEVEL * 0.5);
        }
    }
    reaches.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut merged: Vec<Reach> = Vec::with_capacity(reaches.len());
    for reach in reaches.iter() {
        match merged.last_mut() {
            Some(last) if reach.0 <= last.1 + EPSILON => last.1 = last.1.max(reach.1),
            _ => merged.push(*reach),
        }
    }
    *reaches = merged;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A wall from `low` to `high` painted in filament 3, a mix of 1 and 2,
    /// on an object from 5 mm up.
    fn painted(low: f32, high: f32) -> Vec<edge_3mf::Painted> {
        let wall = |low: f32, high: f32, filament| edge_3mf::Facet {
            corners: [
                [0.0, 0.0, 5.0 + low],
                [5.0, 0.0, 5.0 + low],
                [0.0, 0.0, 5.0 + high],
            ],
            filament,
        };
        vec![edge_3mf::Painted {
            name: "cube".into(),
            object: Some(0),
            negative: None,
            facets: vec![wall(0.0, 10.0, 0), wall(low, high, 3)],
            parts: Vec::new(),
            painted_parts: Vec::new(),
            part_cuts: Vec::new(),
            negative_cut: None,
        }]
    }

    fn heights(set: &str, painted: &[edge_3mf::Painted]) -> Heights {
        let json = format!(
            r#"{{"filament_diameter": ["1.75", "1.75"],
                "mixed_filament_definitions": "1,2,1,1,25", {set}}}"#
        );
        Heights::of(&Settings::from_json(&json).unwrap(), painted).unwrap()
    }

    fn told(ranges: Option<Vec<HeightRange>>) -> Option<Vec<[f64; 3]>> {
        let round = |value: f64| (value * 1e4).round() / 1e4;
        ranges.map(|ranges| {
            (ranges.iter())
                .map(|own| [round(own.low), round(own.high), round(own.layer_height)])
                .collect()
        })
    }

    #[test]
    fn layers_are_thin_where_a_mix_is_painted_or_everywhere() {
        let paint = painted(2.0, 4.0);
        let step = heights(r#""dithering_z_step_size": "0.1""#, &paint);
        assert_eq!(
            told(step.ranges(0, &[], 10.0, 0.2)),
            Some(vec![[2.0, 4.0, 0.1]])
        );
        // Its own range keeps what the paint leaves of it.
        let own = [HeightRange {
            low: 3.0,
            high: 6.0,
            layer_height: 0.3,
        }];
        assert_eq!(
            told(step.ranges(0, &own, 10.0, 0.2)),
            Some(vec![[2.0, 4.0, 0.1], [4.0, 6.0, 0.3]])
        );
        // An object nothing is painted on keeps its own layers.
        assert_eq!(told(step.ranges(1, &own, 10.0, 0.2)), None);
        let all = r#""dithering_z_step_size": "0.1", "dithering_step_painted_zones_only": "0""#;
        let all = heights(all, &paint);
        assert_eq!(
            told(all.ranges(1, &own, 10.0, 0.2)),
            Some(vec![[0.0, 10.0, 0.1]])
        );
        // Split layers go before it.
        let split = r#""dithering_z_step_size": "0.1", "dithering_local_z_mode": "1""#;
        assert_eq!(heights(split, &paint).ranges(0, &[], 10.0, 0.2), None);
    }

    #[test]
    fn layers_are_as_thick_as_each_filaments_part_of_the_mix() {
        // A quarter of the second between 0.04 and 0.16 mm: 0.13 and 0.07.
        let turns = heights(r#""mixed_filament_gradient_mode": "1""#, &painted(2.0, 2.4));
        assert_eq!(
            told(turns.ranges(0, &[], 10.0, 0.2)),
            Some(vec![
                [2.0, 2.13, 0.13],
                [2.13, 2.2, 0.07],
                [2.2, 2.33, 0.13],
                [2.33, 2.4, 0.07],
            ])
        );
    }
}
