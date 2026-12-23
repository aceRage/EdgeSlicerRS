//! Dense layers woven into the body under them
//! (`support_interface_interlock`), so that two filaments that do not
//! stick to each other hold on: on the layers right under the topmost one,
//! stripes of the body's filament and of the dense layers' by turns, the
//! other way round on each layer (SupportInterlock.cpp, SupportCommon.cpp
//! `support_interlock_weave_layers`). The layer that touches the part
//! stays as it is.

use edge_clip::Join;
use edge_config::{ConfigError, Settings};
use edge_extrusion::{ExtrusionPath, Role};
use edge_geom::{Coord, ExPolygon, Point2, Polygon, scaled};

use crate::nozzles::Stripes;
use crate::{SupportError, SupportSettings};

type Polys = Vec<ExPolygon>;

/// How many layers are woven, and how many lines wide a stripe is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Interlock {
    pub layers: usize,
    pub lines: usize,
}

impl Interlock {
    /// What `settings` ask for, with `top` dense layers; none where there
    /// is nothing to weave: with one filament for both, or no room for the
    /// woven layers under the topmost (SupportParameters.hpp).
    pub(crate) fn from_settings(
        settings: &Settings,
        top: usize,
        notes: &mut Vec<String>,
    ) -> Result<Option<Self>, ConfigError> {
        let whole = |key: &str, default: i64| -> Result<i64, ConfigError> {
            Ok(settings.integer(key)?.unwrap_or(default))
        };
        let dense = whole("support_interface_filament", 0)?;
        if settings.flag("support_interface_interlock")? != Some(true)
            || settings.flag("support_filament_matching")? == Some(true)
            || dense == 0
            || dense == whole("support_filament", 0)?
        {
            return Ok(None);
        }
        let layers = whole("support_interface_interlock_layers", 2)?.clamp(2, 4) as usize;
        let lines = whole("support_interface_interlock_beam_lines", 2)?.clamp(1, 4) as usize;
        if top <= layers {
            notes.push(format!(
                "support_interface_interlock \"1\": {layers} layers woven under the topmost take \
                 support_interface_top_layers of {} or more; with {top} none is",
                layers + 1
            ));
            return Ok(None);
        }
        Ok(Some(Self { layers, lines }))
    }
}

/// Stripes of one kind on one layer, `angle` degrees the way they run.
struct Woof {
    areas: Polys,
    angle: f64,
    body: bool,
}

/// What is woven of one layer.
#[derive(Default)]
pub(crate) struct Woven {
    stripes: Vec<Woof>,
}

/// Weaves `dense`, a layer's dense areas, where they lie at most so many
/// layers under a topmost one: `under` are those areas by how many layers
/// they are over this one, the next one's first. `reach` is how far beyond
/// a topmost area what was made for it may go. What is woven is taken out
/// of `dense`; `keep`, as the topmost areas of this layer, is let be.
pub(crate) fn weave(
    dense: &mut Polys,
    under: &[&[ExPolygon]],
    keep: &[ExPolygon],
    reach: Coord,
    settings: &SupportSettings,
    spacing: Coord,
) -> Result<Woven, SupportError> {
    let mut woven = Woven::default();
    let Some(interlock) = settings.interlock else {
        return Ok(woven);
    };
    if dense.is_empty() || spacing <= 0 || under.iter().all(|areas| areas.is_empty()) {
        return Ok(woven);
    }
    let mut rest = edge_clip::difference(&edge_clip::union_ex(dense)?, keep)?;
    let mut at_depth: Vec<Polys> = vec![Vec::new(); under.len()];
    let passes: &[Coord] = if reach > 0 { &[0, reach] } else { &[0] };
    for &reach in passes {
        for (areas, at) in under.iter().zip(&mut at_depth) {
            if areas.is_empty() || rest.is_empty() {
                continue;
            }
            let areas = edge_clip::offset(&edge_clip::union_ex(areas)?, reach, Join::MITER)?;
            let part = edge_clip::intersection(&rest, &areas)?;
            if !part.is_empty() {
                rest = edge_clip::difference(&rest, &part)?;
                at.extend(part);
            }
        }
    }
    let across = settings.dense_angle();
    for (depth, areas) in at_depth.iter().enumerate() {
        let angle = if depth % 2 == 0 {
            across + 90.0
        } else {
            across
        };
        let beam = spacing * interlock.lines as Coord;
        let (body, own) = split(&edge_clip::union_ex(areas)?, angle, beam, spacing)?;
        for (areas, body) in [(body, true), (own, false)] {
            if !areas.is_empty() {
                *dense = edge_clip::difference(dense, &areas)?;
                woven.stripes.push(Woof { areas, angle, body });
            }
        }
    }
    Ok(woven)
}

impl Woven {
    pub(crate) fn is_empty(&self) -> bool {
        self.stripes.is_empty()
    }

    /// Lays the stripes, each solid with lines along it.
    pub(crate) fn lay(
        &self,
        settings: &SupportSettings,
        by: &Stripes,
        paths: &mut Vec<ExtrusionPath>,
    ) -> Result<(), SupportError> {
        for stripes in &self.stripes {
            let from = paths.len();
            let line = if stripes.body { &by.body } else { &by.dense };
            for points in lines(&stripes.areas, stripes.angle, by.step(line))? {
                paths.push(ExtrusionPath {
                    points,
                    role: if stripes.body {
                        Role::Support
                    } else {
                        Role::SupportInterface
                    },
                    flow: line.flow,
                    in_turn: false,
                    part: 0,
                });
            }
            if stripes.body {
                for line in &mut paths[from..] {
                    line.part = crate::WOVEN;
                }
            } else {
                settings.asks_for(&mut paths[from..]);
            }
            line.ask(&mut paths[from..]);
        }
        Ok(())
    }
}

/// A plane turned so that stripes at an angle stand upright in it.
struct Turned {
    sin: f64,
    cos: f64,
}

impl Turned {
    fn new(angle: f64) -> Self {
        let (sin, cos) = angle.to_radians().sin_cos();
        Self { sin, cos }
    }

    /// Across the stripes, and along them.
    fn of(&self, point: Point2) -> (f64, f64) {
        let (x, y) = (point.x as f64, point.y as f64);
        (y * self.cos - x * self.sin, x * self.cos + y * self.sin)
    }

    fn back(&self, across: f64, along: f64) -> Point2 {
        Point2 {
            x: (along * self.cos - across * self.sin).round() as Coord,
            y: (along * self.sin + across * self.cos).round() as Coord,
        }
    }

    /// How far some regions go across and along: least and most of each.
    fn extent(&self, regions: &[ExPolygon]) -> [f64; 4] {
        let none = [f64::MAX, f64::MIN, f64::MAX, f64::MIN];
        (regions.iter().flat_map(|region| &region.contour.points)).fold(none, |all, point| {
            let (across, along) = self.of(*point);
            [
                all[0].min(across),
                all[1].max(across),
                all[2].min(along),
                all[3].max(along),
            ]
        })
    }
}

/// Cuts `area` into stripes `beam` wide on one grid for the whole object,
/// the body's and the dense layers' own by turns
/// (`support_interlock_split`). An island too small for one of each is left
/// whole, and a sliver of the body's that no line fits in goes to the other.
fn split(
    area: &[ExPolygon],
    angle: f64,
    beam: Coord,
    line: Coord,
) -> Result<(Polys, Polys), SupportError> {
    let mut wide = Polys::new();
    for island in area {
        let radius = (0.99 * beam as f64) as Coord;
        if !edge_clip::opening(std::slice::from_ref(island), radius, Join::MITER)?.is_empty() {
            wide.push(island.clone());
        }
    }
    if wide.is_empty() {
        return Ok((Polys::new(), Polys::new()));
    }
    let turned = Turned::new(angle);
    let [first, last, low, high] = turned.extent(&wide);
    let beam = beam as f64;
    let mask: Polys = ((first / beam).floor() as i64..=(last / beam).floor() as i64)
        .filter(|stripe| stripe % 2 == 0)
        .map(|stripe| {
            let from = stripe as f64 * beam;
            ExPolygon {
                contour: Polygon {
                    points: vec![
                        turned.back(from, high + beam),
                        turned.back(from, low - beam),
                        turned.back(from + beam, low - beam),
                        turned.back(from + beam, high + beam),
                    ],
                },
                holes: Vec::new(),
            }
        })
        .collect();
    let mut body = Polys::new();
    for piece in edge_clip::intersection(&wide, &mask)? {
        let radius = (0.49 * line as f64) as Coord;
        if !edge_clip::opening(std::slice::from_ref(&piece), radius, Join::MITER)?.is_empty() {
            body.push(piece);
        }
    }
    let own = edge_clip::difference(&wide, &body)?;
    Ok((body, own))
}

/// Lines along the stripes on the one grid, half a line short of the ends,
/// those of a piece joined to a zigzag (`support_interlock_fill_lines`).
fn lines(
    areas: &[ExPolygon],
    angle: f64,
    spacing: Coord,
) -> Result<Vec<Vec<Point2>>, SupportError> {
    let turned = Turned::new(angle);
    let step = spacing as f64;
    let mut out: Vec<Vec<Point2>> = Vec::new();
    for piece in edge_clip::union_ex(areas)? {
        let piece = [piece];
        let [first, last, low, high] = turned.extent(&piece);
        let started = out.len();
        let mut number = (first / step - 0.5).ceil();
        while number + 0.5 <= last / step {
            let across = (number + 0.5) * step;
            number += 1.0;
            let line = vec![
                turned.back(across, low - step),
                turned.back(across, high + step),
            ];
            let mut runs: Vec<(f64, f64)> = (edge_clip::clip_lines(&[line], &piece)?.iter())
                .filter_map(|run| {
                    let (a, b) = (turned.of(*run.first()?).1, turned.of(*run.last()?).1);
                    Some((a.min(b), a.max(b)))
                })
                .filter(|(from, to)| to - from >= 1.5 * step)
                .map(|(from, to)| (from + 0.5 * step, to - 0.5 * step))
                .collect();
            runs.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (from, to) in runs {
                let mut run = [turned.back(across, from), turned.back(across, to)];
                let joined = (out.len() > started).then(|| out.last_mut()).flatten();
                if let Some(before) = joined
                    && let Some(end) = before.last().copied()
                {
                    let far = |to: Point2| ((to.x - end.x) as f64).hypot((to.y - end.y) as f64);
                    if far(run[1]) < far(run[0]) {
                        run.reverse();
                    }
                    if far(run[0]) <= 2.0 * step {
                        before.extend(run);
                        continue;
                    }
                }
                out.push(run.to_vec());
            }
        }
    }
    Ok(out)
}

/// The areas `at` holds from layer `first` on, as many as are woven.
pub(crate) fn over<'a>(
    at: &'a [Polys],
    first: usize,
    settings: &SupportSettings,
) -> Vec<&'a [ExPolygon]> {
    let layers = settings.interlock.map_or(0, |interlock| interlock.layers);
    (at.iter().skip(first).take(layers))
        .map(Vec::as_slice)
        .collect()
}

/// How far beyond a topmost area the dense ones under it may go: three
/// lines and one at their spacing (`margin`).
pub(crate) fn margin(settings: &SupportSettings, spacing: Coord) -> Coord {
    4 * spacing + scaled(settings.interface_spacing.max(0.0))
}

#[cfg(test)]
mod tests {
    use edge_config::Value;

    use super::*;

    const LINE: Coord = 400_000;

    fn square(side: f64) -> Polys {
        let half = scaled(side / 2.0);
        vec![ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2 { x: -half, y: -half },
                    Point2 { x: half, y: -half },
                    Point2 { x: half, y: half },
                    Point2 { x: -half, y: half },
                ],
            },
            holes: Vec::new(),
        }]
    }

    fn mm2(areas: &[ExPolygon]) -> f64 {
        areas.iter().map(ExPolygon::area_mm2).sum()
    }

    fn asked(pairs: &[(&str, &str)], top: usize) -> Option<Interlock> {
        let mut settings = Settings::default();
        for (key, value) in [
            ("support_interface_interlock", "1"),
            ("support_interface_filament", "2"),
        ]
        .iter()
        .chain(pairs)
        {
            settings.insert(*key, Value::One((*value).to_owned()));
        }
        Interlock::from_settings(&settings, top, &mut Vec::new()).unwrap()
    }

    #[test]
    fn it_takes_two_filaments_and_a_layer_more_than_it_weaves() {
        let two = Some(Interlock {
            layers: 2,
            lines: 2,
        });
        assert_eq!(asked(&[], 3), two);
        assert_eq!(asked(&[], 2), None);
        assert_eq!(
            asked(&[("support_interface_interlock_layers", "3")], 3),
            None
        );
        assert_eq!(asked(&[("support_interface_interlock", "0")], 3), None);
        assert_eq!(asked(&[("support_interface_filament", "0")], 3), None);
        assert_eq!(asked(&[("support_filament", "2")], 3), None);
        assert_eq!(asked(&[("support_filament", "1")], 3), two);
        assert_eq!(asked(&[("support_filament_matching", "1")], 3), None);
    }

    #[test]
    fn too_few_dense_layers_to_weave_are_said() {
        let settings = Settings::from_json(
            r#"{"support_interface_interlock": "1", "support_interface_filament": "2"}"#,
        )
        .unwrap();
        let notes = |top: usize| {
            let mut notes = Vec::new();
            Interlock::from_settings(&settings, top, &mut notes).unwrap();
            notes
        };
        assert!(notes(3).is_empty());
        assert!(notes(2)[0].contains("3 or more; with 2 none is"));
    }

    #[test]
    fn stripes_go_by_turns_on_one_grid_and_cover_everything() {
        // 8 mm across, stripes of 0.8 mm: ten, five of each.
        let (body, own) = split(&square(8.0), 0.0, 2 * LINE, LINE).unwrap();
        assert_eq!((body.len(), own.len()), (5, 5));
        assert!((mm2(&body) - 32.0).abs() < 1e-3 && (mm2(&own) - 32.0).abs() < 1e-3);
        // The one from 0 to 0.8 is the body's.
        let mid = |piece: &ExPolygon| {
            let (low, high) = piece
                .contour
                .points
                .iter()
                .fold((Coord::MAX, Coord::MIN), |all, p| {
                    (all.0.min(p.y), all.1.max(p.y))
                });
            (low + high) / 2
        };
        assert!(body.iter().any(|piece| (mid(piece) - LINE).abs() < 10));
        // One too small for a stripe of each is no part of it.
        let (body, own) = split(&square(1.5), 0.0, 2 * LINE, LINE).unwrap();
        assert!(body.is_empty() && own.is_empty());
    }

    #[test]
    fn a_stripe_holds_its_lines_joined_at_one_end() {
        let (body, _) = split(&square(8.0), 0.0, 2 * LINE, LINE).unwrap();
        let laid = lines(&body, 0.0, LINE).unwrap();
        assert_eq!(laid.len(), 5);
        for line in laid {
            assert_eq!(line.len(), 4);
            // Half a line short at both ends, the second 0.4 mm on.
            assert_eq!((line[0].x, line[1].x), (-3_800_000, 3_800_000));
            assert_eq!((line[2].x, line[2].y - line[1].y), (3_800_000, LINE));
        }
    }

    #[test]
    fn the_layers_under_the_topmost_are_woven_each_across_the_other() {
        let settings = SupportSettings {
            interlock: asked(&[], 3),
            ..SupportSettings::default()
        };
        let top = square(8.0);
        let none = Polys::new();
        let woven = |under: &[&[ExPolygon]], keep: &[ExPolygon]| {
            let mut dense = square(8.0);
            let woven = weave(&mut dense, under, keep, 0, &settings, LINE).unwrap();
            let angles: Vec<f64> = woven.stripes.iter().map(|own| own.angle % 180.0).collect();
            (mm2(&dense), angles)
        };
        let across = (settings.angle + 90.0) % 180.0;
        let (left, first) = woven(&[&top, &none], &[]);
        assert!(left < 1e-3);
        assert_eq!(first, [(across + 90.0) % 180.0; 2]);
        let (left, second) = woven(&[&none, &top], &[]);
        assert!(left < 1e-3);
        assert_eq!(second, [across; 2]);
        // Not what touches the part itself, nor what no topmost is over.
        assert_eq!(woven(&[&top, &none], &top).1, [0.0; 0]);
        assert_eq!(woven(&[&none, &none], &[]).1, [0.0; 0]);
    }
}
