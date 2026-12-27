//! Support fins: thin upright walls beside a part that stands tilted on an
//! edge or a corner, tied to it by one-layer tines (a port of the
//! reference's Support/Fins.cpp).
//!
//! A fin stands on the bed in the plane of the way the part would tip. Its
//! inner edge follows the part's side at the fin gap, and it reaches so far
//! out on the bed. Every few millimetres a tine, one line on one layer,
//! bridges the gap and runs a little into the part, whose own wall then
//! melts to it. Tines snap off by bending.
//!
//! Fins are laid as support, on the part's own layers, with or without
//! supports of any kind, and they win the space: what supports there are is
//! cut back from them (`beside.rs`).

pub(crate) mod brim;
pub(crate) mod paint;
pub(crate) mod walls;

use edge_clip::{Join, Nearby};
use edge_config::{ConfigError, Settings};
use edge_geom::{ExPolygon, Point2, Polygon, unscaled};

use crate::SupportError;
use paint::Spot;

/// The reference's `EPSILON`, in mm.
pub(crate) const EPSILON: f64 = 1e-4;
/// Tines on every other layer up to this height with the rows at the foot
/// on, in mm (`TINE_BASE_ROWS_HEIGHT`).
const TINE_BASE_ROWS_HEIGHT: f64 = 2.0;
/// Up to this height a fin's foot is wider by up to so much on each side
/// (`FOOT_HEIGHT`, `FOOT_GROWTH`).
const FOOT_HEIGHT: f64 = 1.0;
const FOOT_GROWTH: f64 = 1.0;
/// A part whose middle lies less than this past what it stands on is
/// balanced, and has fins on both sides (`LEAN_MIN`).
const LEAN_MIN: f64 = 0.5;
/// How far behind the painted spot the middle line of its fin begins
/// (`PAINTED_INSET`).
const PAINTED_INSET: f64 = 2.0;
/// How much more than the fin gap a tine bridges (`TINE_MAX_EXTRA_SPAN`).
const TINE_MAX_EXTRA_SPAN: f64 = 1.0;

/// A place or a direction on the bed, in mm.
pub(crate) type Vec2 = [f64; 2];

pub(crate) fn plus(a: Vec2, b: Vec2) -> Vec2 {
    [a[0] + b[0], a[1] + b[1]]
}

pub(crate) fn less(a: Vec2, b: Vec2) -> Vec2 {
    [a[0] - b[0], a[1] - b[1]]
}

pub(crate) fn times(a: Vec2, by: f64) -> Vec2 {
    [a[0] * by, a[1] * by]
}

pub(crate) fn dot(a: Vec2, b: Vec2) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

pub(crate) fn length(a: Vec2) -> f64 {
    dot(a, a).sqrt()
}

/// `a` made one long.
pub(crate) fn unit(a: Vec2) -> Vec2 {
    let long = length(a);
    if long > 0.0 { times(a, 1.0 / long) } else { a }
}

pub(crate) fn in_mm(point: Point2) -> Vec2 {
    [unscaled(point.x), unscaled(point.y)]
}

/// In whole units, cut toward zero as the reference's `scaled` cuts them.
pub(crate) fn placed(at: Vec2) -> Point2 {
    let cut = |mm: f64| (mm / 1e-6) as i64;
    Point2 {
        x: cut(at[0]),
        y: cut(at[1]),
    }
}

/// A distance as the reference hands it to its offsets: in single
/// precision (`scaled<float>`).
pub(crate) fn distance(mm: f64) -> f64 {
    f64::from((mm / 1e-6) as f32)
}

/// How fins are to be (`FinSettings`). Lengths are in mm.
#[derive(Clone, Debug, PartialEq)]
pub struct FinSettings {
    /// On the side the part leans to, by themselves, beside those painted;
    /// otherwise the painted ones alone.
    pub(crate) auto: bool,
    pub(crate) thickness: f64,
    /// How far a fin reaches out from the part on the bed.
    pub(crate) depth: f64,
    /// Over the bed; 0 is the height of the part's middle.
    pub(crate) height: f64,
    /// The most there is between two fins along the part.
    pub(crate) spacing: f64,
    /// Between fin and part, beside it and under it.
    pub(crate) gap: f64,
    pub(crate) tine_spacing: f64,
    /// How far a tine reaches into the part.
    pub(crate) tine_depth: f64,
    pub(crate) tine_base_rows: bool,
    pub(crate) lean_side_only: bool,
    /// A support line's, once it is known ([`Self::laid_with`]).
    pub(crate) line_width: f64,
}

impl FinSettings {
    /// What `settings` ask of fins, whether or not there are to be any: the
    /// fin walls go by the same (`FinSettings::from_config`).
    pub(crate) fn from_settings(settings: &Settings) -> Result<Self, ConfigError> {
        let number = |key: &str, default: f64| -> Result<f64, ConfigError> {
            Ok(settings.float(key)?.unwrap_or(default))
        };
        let flag =
            |key: &str| -> Result<bool, ConfigError> { Ok(settings.flag(key)?.unwrap_or(true)) };
        Ok(Self {
            auto: settings.text("support_fins") == Some("auto"),
            thickness: number("support_fin_thickness", 1.2)?,
            depth: number("support_fin_depth", 8.0)?.max(1.0),
            height: number("support_fin_height", 0.0)?.max(0.0),
            spacing: number("support_fin_spacing", 15.0)?.max(2.0),
            gap: number("support_fin_gap", 0.2)?.max(0.1),
            tine_spacing: number("support_fin_tine_spacing", 3.0)?.max(0.5),
            tine_depth: number("support_fin_tine_depth", 0.3)?.clamp(0.0, 2.0),
            tine_base_rows: flag("support_fin_tine_base_rows")?,
            lean_side_only: flag("support_fin_lean_side_only")?,
            line_width: 0.42,
        })
    }

    /// The same, for walls of lines this wide: two of them at least, or a
    /// wall is one line that wobbles.
    pub(crate) fn laid_with(&self, line_width: f64) -> Self {
        let line_width = if line_width > EPSILON {
            line_width
        } else {
            0.42
        };
        Self {
            line_width,
            thickness: self.thickness.max(2.0 * line_width),
            ..self.clone()
        }
    }
}

/// A layer of the part: where it ends, how thick it is, and its outline.
#[derive(Clone, Copy)]
pub(crate) struct Layer<'a> {
    pub(crate) top: f64,
    pub(crate) height: f64,
    pub(crate) islands: &'a [ExPolygon],
}

/// The highest layer the part itself is on: with something taller on the
/// plate the layers go on over it with nothing in them, which the
/// reference's `object.layers()` do not.
pub(crate) fn highest<'a, 'b>(layers: &'a [Layer<'b>]) -> Option<&'a Layer<'b>> {
    (layers.iter().rev()).find(|layer| !layer.islands.is_empty())
}

/// A fin: its middle line runs from `origin` along `way`, away from the
/// part, and nothing of it lies behind the origin.
#[derive(Clone, Debug)]
pub(crate) struct Fin {
    pub(crate) origin: Vec2,
    pub(crate) way: Vec2,
    /// How far along it the part reaches on the lowest layer where it is in
    /// the fin's way at all.
    pub(crate) edge: f64,
    /// Where the fin ends on the bed.
    pub(crate) reach: f64,
    pub(crate) top: f64,
    /// The height of the painted spot it stands for, of one that does.
    pub(crate) painted: Option<f64>,
}

impl Fin {
    pub(crate) fn across(&self) -> Vec2 {
        [-self.way[1], self.way[0]]
    }

    pub(crate) fn at(&self, along: f64) -> Vec2 {
        plus(self.origin, times(self.way, along))
    }

    fn along(&self, point: Point2) -> f64 {
        dot(less(in_mm(point), self.origin), self.way)
    }

    /// Where it ends at height `z`: straight up, and then a slope of 45
    /// degrees that meets the part's edge at its top.
    pub(crate) fn outer_at(&self, z: f64) -> f64 {
        self.reach - (z - (self.top - (self.reach - self.edge))).max(0.0)
    }

    /// Half its thickness at height `z`, its foot with it.
    fn half_at(&self, settings: &FinSettings, z: f64) -> f64 {
        0.5 * settings.thickness + (FOOT_HEIGHT - z).clamp(0.0, FOOT_GROWTH)
    }

    /// The stretch from `from` to `to` along its middle line, `half` to
    /// either side.
    pub(crate) fn band(&self, from: f64, to: f64, half: f64) -> ExPolygon {
        let aside = times(self.across(), half);
        let corners = [
            less(self.at(from), aside),
            less(self.at(to), aside),
            plus(self.at(to), aside),
            plus(self.at(from), aside),
        ];
        let mut contour = Polygon {
            points: corners.map(placed).to_vec(),
        };
        if !contour.is_ccw() {
            contour.points.reverse();
        }
        ExPolygon {
            contour,
            holes: Vec::new(),
        }
    }

    /// From where to where along its middle line the outlines' corners lie.
    pub(crate) fn span(&self, regions: &[ExPolygon]) -> Option<(f64, f64)> {
        (regions.iter())
            .flat_map(|region| &region.contour.points)
            .map(|point| self.along(*point))
            .fold(None, |span: Option<(f64, f64)>, at| {
                Some(span.map_or((at, at), |(low, high)| (low.min(at), high.max(at))))
            })
    }
}

/// The fins of a part, and the layers on which each that stands there has a
/// tine.
#[derive(Clone, Debug, Default)]
pub(crate) struct Plan {
    pub(crate) fins: Vec<Fin>,
    pub(crate) tines: Vec<usize>,
}

/// What came of the fins, to be told before printing (`FinReport`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FinReport {
    /// None, for the part stands on a raft, and they would stand on it.
    pub on_raft: bool,
    /// Painted spots no fin that stands on the bed gets to.
    pub unreachable: Vec<[f64; 3]>,
    /// Fins that stand, and their tines.
    pub standing: usize,
    pub tines: usize,
    /// Fins and tines other things laid as support took the place of.
    pub fins_lost: usize,
    pub tines_lost: usize,
    /// How far they reach past the part, in mm.
    pub beyond: f64,
}

/// The area of `regions` in mm² and its middle in mm (`area_centroid`).
pub(crate) fn area_and_middle(regions: &[ExPolygon]) -> (f64, Vec2) {
    let (mut area, mut moment) = (0.0, [0.0; 2]);
    for region in regions {
        for (at, ring) in region.rings().enumerate() {
            let points = &ring.points;
            if points.len() < 3 {
                continue;
            }
            let from = in_mm(points[0]);
            let (mut twice, mut middle) = (0.0, [0.0; 2]);
            for (index, point) in points.iter().enumerate() {
                let a = less(in_mm(*point), from);
                let b = less(in_mm(points[(index + 1) % points.len()]), from);
                let cross = a[0] * b[1] - a[1] * b[0];
                twice += cross;
                middle = plus(middle, times(plus(a, b), cross));
            }
            if twice == 0.0 {
                continue;
            }
            let sign = if at == 0 { 1.0 } else { -1.0 };
            let own = sign * 0.5 * twice.abs();
            area += own;
            let middle = plus(from, times(middle, 1.0 / (3.0 * twice)));
            moment = plus(moment, times(middle, own));
        }
    }
    if area > EPSILON {
        (area, times(moment, 1.0 / area))
    } else {
        (area, [0.0; 2])
    }
}

/// The way the points spread least, and how much further they spread the
/// other way (`minor_axis`).
fn least_spread(points: &[Vec2]) -> (Vec2, f64) {
    if points.len() < 2 {
        return ([0.0, 1.0], 1.0);
    }
    let sum = points.iter().fold([0.0; 2], |sum, at| plus(sum, *at));
    let middle = times(sum, 1.0 / points.len() as f64);
    let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
    for point in points {
        let [x, y] = less(*point, middle);
        xx += x * x;
        xy += x * y;
        yy += y * y;
    }
    let turn = 0.5 * f64::atan2(2.0 * xy, xx - yy);
    let trace = xx + yy;
    let determinant = xx * yy - xy * xy;
    let half = (0.25 * trace * trace - determinant).max(0.0).sqrt();
    let most = 0.5 * trace + half;
    let least = (0.5 * trace - half).max(1e-12);
    ([-turn.sin(), turn.cos()], most / least)
}

fn corners(regions: &[ExPolygon]) -> impl Iterator<Item = Vec2> + '_ {
    (regions.iter()).flat_map(|region| region.contour.points.iter().map(|at| in_mm(*at)))
}

/// Gives a fin the place it stands in: the part's edge where the fin's band
/// first meets it, from the bed up. None where it never does.
///
/// Of a painted one, only those pieces of the part count that its band
/// meets at the spot or before it: another further out is something else
/// that stands before the painted face. One of those in the fin's way under
/// the spot leaves no fin that stands on the bed and gets to it
/// (`complete_fin`).
fn stand(
    layers: &[Layer<'_>],
    settings: &FinSettings,
    mut fin: Fin,
    top: f64,
) -> Result<Option<Fin>, SupportError> {
    let band = [fin.band(0.0, 1000.0, 0.5 * settings.thickness)];
    let own_from = PAINTED_INSET + settings.gap + 0.5;
    // How far its own pieces reach, and where the nearest other begins.
    let pieces = |fin: &Fin, hit: &[ExPolygon]| {
        let (mut own, mut other) = (None::<f64>, f64::MAX);
        for piece in hit {
            let Some((low, high)) = fin.span(std::slice::from_ref(piece)) else {
                continue;
            };
            if low > own_from {
                other = other.min(low);
            } else {
                own = Some(own.map_or(high, |own| own.max(high)));
            }
        }
        (own, other)
    };
    for layer in layers {
        if layer.top > top + EPSILON {
            break;
        }
        if layer.islands.is_empty() {
            continue;
        }
        let hit = edge_clip::intersection(layer.islands, &band)?;
        let edge = match fin.painted {
            Some(_) => pieces(&fin, &hit).0,
            None => fin.span(&hit).map(|(_, high)| high),
        };
        let Some(edge) = edge else {
            continue;
        };
        fin.edge = edge;
        fin.reach = edge + settings.gap + settings.depth;
        fin.top = top;
        if let Some(height) = fin.painted {
            for below in layers {
                if below.top > top.min(height.max(layer.top)) + EPSILON {
                    break;
                }
                if below.islands.is_empty() {
                    continue;
                }
                let hit = edge_clip::intersection(below.islands, &band)?;
                if pieces(&fin, &hit).1 < fin.reach + settings.gap {
                    return Ok(None);
                }
            }
        }
        return Ok(Some(fin));
    }
    Ok(None)
}

/// The layers up to `top` that have tines: never the first, never two in a
/// row; every other up to [`TINE_BASE_ROWS_HEIGHT`] where the foot has rows
/// of them, and then one every so often (`tine_layers`).
pub(crate) fn tine_layers(layers: &[Layer<'_>], settings: &FinSettings, top: f64) -> Vec<usize> {
    let mut found: Vec<usize> = Vec::new();
    let mut last = 0.0;
    for (index, layer) in layers.iter().enumerate().skip(1) {
        if layer.top > top + EPSILON {
            break;
        }
        if found.last().is_some_and(|last| index - last < 2) {
            continue;
        }
        let foot = settings.tine_base_rows && layer.top <= TINE_BASE_ROWS_HEIGHT + EPSILON;
        if foot || layer.top - last >= settings.tine_spacing - EPSILON {
            found.push(index);
            last = layer.top;
        }
    }
    found
}

/// Where a part's fins stand (`plan_fins`): on the side it leans to, on both
/// of one that is balanced, spread along it; and one for each painted spot
/// no other holds. `walls` says that there are fin walls, which a spot
/// painted on a face that looks down is left to.
pub(crate) fn plan(
    layers: &[Layer<'_>],
    settings: &FinSettings,
    painted: &[Spot],
    walls: bool,
    report: &mut FinReport,
) -> Result<Plan, SupportError> {
    let mut plan = Plan::default();
    let Some(first) = layers.iter().find(|layer| !layer.islands.is_empty()) else {
        return Ok(plan);
    };
    if layers.len() < 2 {
        return Ok(plan);
    }
    // What it stands on, and its middle, each layer by its volume.
    let contact = first.islands;
    let (_, foot) = area_and_middle(contact);
    let (mut volume, mut moment) = (0.0, [0.0; 3]);
    for layer in layers.iter().filter(|layer| !layer.islands.is_empty()) {
        let (area, middle) = area_and_middle(layer.islands);
        let own = area * layer.height;
        volume += own;
        for (sum, at) in
            (moment.iter_mut()).zip([middle[0], middle[1], layer.top - 0.5 * layer.height])
        {
            *sum += own * at;
        }
    }
    if volume <= EPSILON {
        return Ok(plan);
    }
    let middle = moment.map(|sum| sum / volume);
    let part_top = highest(layers).map_or(0.0, |layer| layer.top);
    // As high as asked, or up to the part's middle.
    let top = if settings.height > EPSILON {
        settings.height.min(part_top)
    } else {
        middle[2].clamp(part_top.min(5.0), part_top)
    };
    let lean = less([middle[0], middle[1]], foot);

    if settings.auto {
        let back = |way: Vec2| times(way, -1.0);
        let ways = if length(lean) > LEAN_MIN {
            let way = unit(lean);
            match settings.lean_side_only {
                true => vec![way],
                false => vec![way, back(way)],
            }
        } else {
            // Balanced on an edge it can tip either way over it.
            let points: Vec<Vec2> = corners(contact).collect();
            let (mut way, spread) = least_spread(&points);
            if spread < 2.0 {
                // A corner, or something round, says nothing: what is over
                // it does, up to where the fins end.
                let points: Vec<Vec2> = (layers.iter())
                    .filter(|layer| layer.top <= top + EPSILON)
                    .flat_map(|layer| corners(layer.islands))
                    .collect();
                let (over, spread) = least_spread(&points);
                way = if spread < 1.5 { [0.0, 1.0] } else { over };
            }
            vec![way, back(way)]
        };
        for way in ways {
            let across = [-way[1], way[0]];
            // How wide the part is across the fins.
            let wide = (layers.iter())
                .take_while(|layer| layer.top <= top + EPSILON)
                .flat_map(|layer| corners(layer.islands))
                .map(|at| dot(at, across))
                .fold(None, |wide: Option<(f64, f64)>, at| {
                    Some(wide.map_or((at, at), |(low, high)| (low.min(at), high.max(at))))
                });
            let Some((low, high)) = wide else {
                continue;
            };
            // One in the middle of a short part; otherwise one near each
            // end and as many between as it takes.
            let span = high - low;
            let inset = (0.25 * span).min(2.0 + 0.5 * settings.thickness);
            let usable = span - 2.0 * inset;
            let places: Vec<f64> = if usable < 0.5 * settings.spacing {
                vec![0.5 * (low + high)]
            } else {
                let count = (usable / settings.spacing - EPSILON).ceil().max(0.0) as usize + 1;
                (0..count)
                    .map(|k| low + inset + usable * k as f64 / (count - 1) as f64)
                    .collect()
            };
            for place in places {
                let fin = Fin {
                    origin: plus(foot, times(across, place - dot(foot, across))),
                    way,
                    edge: 0.0,
                    reach: 0.0,
                    top: 0.0,
                    painted: None,
                };
                plan.fins.extend(stand(layers, settings, fin, top)?);
            }
        }
    }

    for spot in painted {
        let [x, y, height] = spot.at;
        let level = [spot.normal[0], spot.normal[1]];
        // What looks down asks for a wall under it.
        if walls && spot.looks_down() && height <= part_top + EPSILON {
            continue;
        }
        if length(level) < 0.3 || height > part_top + EPSILON {
            report.unreachable.push(spot.at);
            continue;
        }
        let way = unit(level);
        // One stands there already.
        let beside = |fin: &Fin| dot(less([x, y], fin.origin), fin.across()).abs();
        let held = plan.fins.iter().any(|fin| {
            dot(fin.way, way) > 0.9
                && match fin.painted {
                    None => beside(fin) < 0.25 * settings.spacing,
                    Some(_) => {
                        beside(fin) < 0.5 * settings.thickness + settings.line_width
                            && fin.top >= height - 2.0 - EPSILON
                    }
                }
        });
        if held {
            continue;
        }
        let fin = Fin {
            origin: less([x, y], times(way, PAINTED_INSET)),
            way,
            edge: 0.0,
            reach: 0.0,
            top: 0.0,
            painted: Some(height),
        };
        let top = top.max(height + 1.0).clamp(0.0, part_top);
        match stand(layers, settings, fin, top)? {
            Some(fin) => plan.fins.push(fin),
            None => report.unreachable.push(spot.at),
        }
    }
    let top = plan.fins.iter().fold(0.0, |top: f64, fin| top.max(fin.top));
    plan.tines = tine_layers(layers, settings, top);
    Ok(plan)
}

/// What is laid of fins on a layer.
#[derive(Clone, Debug, Default)]
pub(crate) struct Slice {
    pub(crate) body: Vec<ExPolygon>,
    /// The tines, each from the fin to the part, and what each covers.
    pub(crate) tines: Vec<[Point2; 2]>,
    pub(crate) tine_areas: Vec<ExPolygon>,
}

/// A line over the gap between something upright and the part, from the one
/// to the other, and what it covers.
type Bridge = ([Point2; 2], ExPolygon);

/// The tine of `fin` on `layer`, where its wall is `section` (`make_tine`).
pub(crate) fn tine(
    fin: &Fin,
    layer: &Layer<'_>,
    section: &[ExPolygon],
    settings: &FinSettings,
) -> Result<Option<Bridge>, SupportError> {
    let width = settings.line_width;
    let most = settings.gap + TINE_MAX_EXTRA_SPAN;
    bridge(
        fin,
        layer,
        section,
        width,
        settings.tine_depth,
        0.5 * width,
        most,
    )
}

/// One line along the middle of `fin` from within its wall, which is
/// `section`, over the gap and `sink` mm into the part. None where the wall
/// is not on the middle line, looked at `look` to either side, the part not
/// before it or more than `most` off.
pub(crate) fn bridge(
    fin: &Fin,
    layer: &Layer<'_>,
    section: &[ExPolygon],
    width: f64,
    sink: f64,
    look: f64,
    most: f64,
) -> Result<Option<Bridge>, SupportError> {
    if layer.islands.is_empty() {
        return Ok(None);
    }
    let whole = [fin.band(0.0, fin.outer_at(layer.top), look)];
    let Some((wall, wall_end)) = fin.span(&edge_clip::intersection(section, &whole)?) else {
        return Ok(None);
    };
    let before = [fin.band(0.0, wall, look)];
    let Some((_, part)) = fin.span(&edge_clip::intersection(layer.islands, &before)?) else {
        return Ok(None);
    };
    let gap = wall - part;
    if gap <= 0.0 || gap > most {
        return Ok(None);
    }
    let half = 0.5 * width;
    let from = (wall + half).min(wall_end);
    let to = part - sink;
    Ok(Some((
        [placed(fin.at(from)), placed(fin.at(to))],
        fin.band(to - half, from, half),
    )))
}

/// What a fin keeps the gap off on each layer: the part there and on the
/// layers up to the gap over it, the next always, or what hangs over would
/// be laid straight onto the fin. With `whole_layers` the layers that begin
/// less than the gap over it count too, which makes the gap one of whole
/// layers, as what stands under an overhang needs it (`part_clearance`).
pub(crate) fn clearance(
    layers: &[Layer<'_>],
    gap: f64,
    whole_layers: bool,
) -> Result<Vec<Vec<ExPolygon>>, SupportError> {
    use rayon::prelude::*;
    (0..layers.len())
        .into_par_iter()
        .map(|index| {
            let top = layers[index].top;
            let part: Vec<ExPolygon> = (layers.iter().enumerate().skip(index))
                .take_while(|(over, layer)| {
                    *over <= index + 1
                        || match whole_layers {
                            true => layer.top - layer.height < top + gap - EPSILON,
                            false => layer.top <= top + gap + EPSILON,
                        }
                })
                .flat_map(|(_, layer)| layer.islands.iter().cloned())
                .collect();
            if part.is_empty() {
                return Ok(part);
            }
            let part = edge_clip::union_ex(&part)?;
            Ok(edge_clip::offset_by(&part, distance(gap), Join::MITER)?)
        })
        .collect()
}

/// `obstacles` grown by half a line (`grown_obstacles`).
pub(crate) fn grown_obstacles(
    count: usize,
    obstacles: &[Vec<ExPolygon>],
    line_width: f64,
) -> Result<Vec<Vec<ExPolygon>>, SupportError> {
    (0..count)
        .map(|index| match obstacles.get(index) {
            Some(areas) if !areas.is_empty() => Ok(edge_clip::offset_by(
                areas,
                distance(0.5 * line_width),
                Join::MITER,
            )?),
            _ => Ok(Vec::new()),
        })
        .collect()
}

/// Specks smaller than this are left out of a fin, in mm².
pub(crate) const SPECK: f64 = 0.3 * 0.3;

/// Without slivers thinner than half a line, and without specks.
pub(crate) fn sturdy(
    section: &[ExPolygon],
    line_width: f64,
) -> Result<Vec<ExPolygon>, SupportError> {
    let quarter = f64::from(0.5 * (0.5 * distance(line_width)) as f32);
    let mut kept = edge_clip::offset2_by(section, -quarter, quarter, Join::MITER)?;
    kept.retain(|piece| piece.area_mm2() >= SPECK);
    Ok(kept)
}

/// `regions`, made one where there are several.
pub(crate) fn whole(regions: Vec<ExPolygon>) -> Result<Vec<ExPolygon>, SupportError> {
    Ok(match regions.len() {
        0 | 1 => regions,
        _ => edge_clip::union_ex(&regions)?,
    })
}

/// Slices what stands upright, from the bed up (`slice_band`): its outline
/// on a layer is `band`'s, which has none from where it ends on, less the
/// part and the gap (`clear`) and less `keep_off`. It stands on what is
/// under it and so never grows, or, where there is `standable`, may begin on
/// the part there. `on_bed` is asked what of it stays on the first layer,
/// and `on_layer` is given each layer's section and says what the next one
/// stands on.
pub(crate) fn upright(
    line_width: f64,
    clear: &[Nearby],
    keep_off: &[Nearby],
    standable: Option<&[Nearby]>,
    band: impl Fn(usize) -> Result<Option<Vec<ExPolygon>>, SupportError>,
    on_bed: impl Fn(&mut Vec<ExPolygon>),
    mut on_layer: impl FnMut(usize, Vec<ExPolygon>) -> Result<Vec<ExPolygon>, SupportError>,
) -> Result<(), SupportError> {
    let mut under: Vec<ExPolygon> = Vec::new();
    for (index, (clear, keep_off)) in clear.iter().zip(keep_off).enumerate() {
        let Some(band) = band(index)? else {
            break;
        };
        let mut section = clear.outside(&band)?;
        if !keep_off.is_empty() {
            section = keep_off.outside(&section)?;
        }
        if index == 0 {
            on_bed(&mut section);
        } else {
            let mut held = match under.is_empty() {
                true => Vec::new(),
                false => edge_clip::intersection(&section, &under)?,
            };
            if let Some(standable) = standable.filter(|areas| !areas[index].is_empty()) {
                held.extend(standable[index].within(&section)?);
                held = whole(held)?;
            }
            section = held;
        }
        let section = sturdy(&section, line_width)?;
        if !section.is_empty() {
            under = on_layer(index, section)?;
        } else if standable.is_none() {
            break;
        } else {
            under.clear();
        }
    }
    Ok(())
}

/// The fins of `plan` on every layer (`slice_fins`). Each stands on what is
/// under it and never grows, keeps the gap off the part (`clear`) and half a
/// line off `obstacles`; one that comes near anything painted against
/// supports (`blocked`) is left out whole.
pub(crate) fn slice(
    layers: &[Layer<'_>],
    settings: &FinSettings,
    plan: &Plan,
    obstacles: &[Vec<ExPolygon>],
    blocked: &[Vec<ExPolygon>],
    clear: &[Vec<ExPolygon>],
    report: &mut FinReport,
) -> Result<Vec<Slice>, SupportError> {
    let mut slices = vec![Slice::default(); layers.len()];
    if plan.fins.is_empty() {
        return Ok(slices);
    }
    let width = settings.line_width;
    let near = |areas: &[Vec<ExPolygon>]| -> Vec<Nearby> {
        areas.iter().map(|areas| Nearby::new(areas)).collect()
    };
    let keep_off = near(&grown_obstacles(layers.len(), obstacles, width)?);
    let clear = near(clear);
    'fins: for fin in &plan.fins {
        for (layer, painted) in layers.iter().zip(blocked) {
            if layer.top > fin.top + EPSILON {
                break;
            }
            let near = fin.half_at(settings, layer.top) + settings.gap + width;
            if !painted.is_empty()
                && !edge_clip::intersection(painted, &[fin.band(0.0, fin.reach, near)])?.is_empty()
            {
                continue 'fins;
            }
        }
        let mut reached = fin.painted.is_none();
        let band = |index: usize| {
            let top = layers[index].top;
            let outer = fin.outer_at(top);
            Ok((top <= fin.top + EPSILON && outer > 0.0)
                .then(|| vec![fin.band(0.0, outer, fin.half_at(settings, top))]))
        };
        // On the bed only what reaches the fin's outer end, not bits behind
        // what the part stands on.
        let on_bed = |section: &mut Vec<ExPolygon>| {
            let outer = fin.outer_at(layers[0].top);
            section.retain(|piece| {
                (fin.span(std::slice::from_ref(piece)))
                    .is_some_and(|(_, high)| high >= outer - width)
            });
        };
        let on_layer = |index: usize, section: Vec<ExPolygon>| {
            let layer = &layers[index];
            if index == 0 {
                report.standing += 1;
            }
            reached |= (fin.painted).is_some_and(|height| layer.top >= height - 2.0 - EPSILON);
            // A tine is left out where something else is laid.
            if plan.tines.binary_search(&index).is_ok()
                && let Some((line, area)) = tine(fin, layer, &section, settings)?
                && (keep_off[index].within(std::slice::from_ref(&area))?).is_empty()
            {
                slices[index].tines.push(line);
                slices[index].tine_areas.push(area);
                report.tines += 1;
            }
            slices[index].body.extend(section.iter().cloned());
            Ok(section)
        };
        upright(width, &clear, &keep_off, None, band, on_bed, on_layer)?;
        if let (false, Some(height)) = (reached, fin.painted) {
            let [x, y] = fin.at(PAINTED_INSET);
            report.unreachable.push([x, y, height]);
        }
    }
    for slice in &mut slices {
        slice.body = whole(std::mem::take(&mut slice.body))?;
    }
    Ok(slices)
}

#[cfg(test)]
pub(crate) mod synth;
#[cfg(test)]
mod tests;
