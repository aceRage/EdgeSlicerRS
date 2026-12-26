//! Walls under a part's overhangs that stand upright on the bed (or, asked
//! for in full, on the part too), one line thick at their top and a gap of
//! whole layers under what they hold: a port of the reference's
//! Support/FinWalls.cpp.
//!
//! What hangs over is found as normal supports find it and gathered into
//! regions, layer to layer. Under a level one stand walls along its free
//! edge and rows across it; under one that slopes, rows down the slope,
//! tied to the part at their low end by the tines of fins (`super::tine`);
//! under one that slopes several ways, rows each down the slope where it
//! starts. What they hold gets no other support, and what supports there
//! are keep out of their way (`crate::beside`).

mod curved;
mod regions;
mod windows;

use edge_clip::{Join, Nearby};
use edge_config::{ConfigError, Settings};
use edge_geom::{ExPolygon, Point2, Polygon};
use rayon::prelude::*;

use super::paint::Spot;
use super::{
    EPSILON, FOOT_GROWTH, FOOT_HEIGHT, Fin, FinSettings, Layer, SPECK, Vec2, corners, distance,
    dot, in_mm, least_spread, length, less, placed, plus, times, unit, whole,
};
use crate::SupportError;
use regions::Region;

/// So far under what they hold walls are one line thick, in mm
/// (`WALL_TIP_HEIGHT`).
const TIP_HEIGHT: f64 = 1.0;
/// The shortest wall, and the shortest where all is to be held
/// (`WALL_MIN_LENGTH`, `WALL_MIN_LENGTH_FULL`).
const SHORTEST: f64 = 3.0;
const SHORTEST_IN_FULL: f64 = 1.5;
/// No wall stands on the part in a hole or a slot narrower than this, as
/// none could be got out of it again (`WALL_SMALL_HOLE`).
const SMALL_HOLE: f64 = 6.0;
/// A wall along an edge is no longer than this, turns no further than a
/// right angle, and the next begins so far on (`WALL_RIM_MAX_LENGTH`,
/// `WALL_RIM_MAX_TURN_DEG`, `WALL_RIM_BREAK`).
const RIM_LONGEST: f64 = 40.0;
const RIM_BREAK: f64 = 1.5;
/// Between the walls along the edge and the rows within
/// (`WALL_ROW_RIM_CLEARANCE`).
const ROW_RIM_CLEARANCE: f64 = 1.5;
/// Smaller overhangs on a layer are left alone, in mm²
/// (`OVERHANG_MIN_AREA`).
const LEAST_OVERHANG: f64 = 1.0;
/// Between two rows that meet head on, beside a wall's thickness
/// (`CURVED_HEAD_ON_GAP`).
const HEAD_ON_GAP: f64 = 1.5;
/// What a curved region's bands are closed by, so that the cracks between
/// them do not cut its rows short (`CURVED_SHADOW_CLOSING`).
const SHADOW_CLOSING: f64 = 1.0;

/// How walls under overhangs are to be (`WallSettings`).
#[derive(Clone, Debug, PartialEq)]
pub struct WallSettings {
    /// On the part as well as on the bed, and short ones too, to hold all
    /// there is (`sfwFull`).
    pub(crate) full: bool,
    /// The most there is between two walls, in mm.
    pub(crate) spacing: f64,
    /// Windows are cut into them (`sfwcDiamond`).
    pub(crate) windows: bool,
    /// Thickness, gap and tines are those of the fins.
    pub(crate) fin: FinSettings,
}

impl WallSettings {
    /// What `settings` ask of walls, where there are to be any
    /// (`WallSettings::from_config`).
    pub(crate) fn from_settings(settings: &Settings) -> Result<Option<Self>, ConfigError> {
        let full = match settings.text("support_fin_walls") {
            Some("auto") => false,
            Some("full") => true,
            _ => return Ok(None),
        };
        let spacing = settings.float("support_fin_wall_spacing")?;
        Ok(Some(Self {
            full,
            spacing: spacing.unwrap_or(10.0).clamp(3.0, 30.0),
            windows: settings.text("support_fin_wall_cutouts") == Some("diamond"),
            fin: FinSettings::from_settings(settings)?,
        }))
    }

    /// The same, for walls of lines this wide.
    pub(crate) fn laid_with(&self, line_width: f64) -> Self {
        Self {
            fin: self.fin.laid_with(line_width),
            ..self.clone()
        }
    }

    fn shortest(&self) -> f64 {
        if self.full {
            SHORTEST_IN_FULL
        } else {
            SHORTEST
        }
    }

    /// Half a wall's thickness at height `z`, its foot with it.
    fn half_at(&self, z: f64) -> f64 {
        0.5 * self.fin.thickness + (FOOT_HEIGHT - z).clamp(0.0, FOOT_GROWTH)
    }
}

/// A line on the bed.
type Line = Vec<Point2>;

/// A wall, by its middle line.
#[derive(Clone, Debug, Default)]
pub(crate) struct Wall {
    pub(crate) centre: Line,
    /// The region it stands under, where that is one.
    pub(crate) region: Option<usize>,
    /// The layers it may have tines on, of a row whose first point faces
    /// the part.
    pub(crate) tined: Option<(usize, usize)>,
    pub(crate) top: f64,
    /// The painted spot it stands for, of one that does.
    pub(crate) spot: Option<[f64; 3]>,
}

/// What is laid of walls on a layer.
#[derive(Clone, Debug, Default)]
pub(crate) struct Slice {
    pub(crate) body: Vec<ExPolygon>,
    /// Where they are one line thick: the lines, and what they cover.
    pub(crate) tips: Vec<Line>,
    pub(crate) tip_areas: Vec<ExPolygon>,
    pub(crate) tines: Vec<[Point2; 2]>,
    pub(crate) tine_areas: Vec<ExPolygon>,
    /// What windows took out of the body: nothing is laid there, and
    /// nothing else is to be.
    pub(crate) cuts: Vec<ExPolygon>,
}

/// What came of the walls, to be told before printing (`WallReport`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WallReport {
    /// None, for the part stands on a raft, and they would stand on it.
    pub on_raft: bool,
    /// They stand on the part too, and are to hold all there is.
    pub full: bool,
    /// Painted spots no wall gets to.
    pub unreachable: Vec<[f64; 3]>,
    /// Walls that stand, those of them on the part, and their tines.
    pub standing: usize,
    pub on_part: usize,
    pub tines: usize,
    pub windows: usize,
    /// Walls and tines other things laid as support took the place of.
    pub walls_lost: usize,
    pub tines_lost: usize,
    /// What hangs over and is held, and what is not, layer by layer, in mm²,
    /// and the height of the lowest that is not.
    pub held: f64,
    pub bare: f64,
    pub bare_from: Option<f64>,
    /// How far they reach past the part, in mm.
    pub beyond: f64,
    /// Branches of trees they left with nothing under them, and the height
    /// of the lowest.
    pub floating: usize,
    pub floating_from: Option<f64>,
}

/// The walls of a part, and what follows from them for its supports.
#[derive(Clone, Debug, Default)]
pub(crate) struct Plan {
    pub(crate) overhangs: Vec<Vec<ExPolygon>>,
    pub(crate) regions: Vec<Region>,
    pub(crate) walls: Vec<Wall>,
    /// The layers on which there are tines.
    pub(crate) tines: Vec<usize>,
    /// What walls keep off on each layer, and where one may begin on the
    /// part, if any may.
    pub(crate) clear: Vec<Vec<ExPolygon>>,
    pub(crate) standable: Option<Vec<Vec<ExPolygon>>>,
    /// The walls with nothing but what is kept off supports, and the fins,
    /// in the way.
    pub(crate) slices: Vec<Slice>,
    /// What of each layer hangs over and is held, and what the walls cover.
    pub(crate) held: Vec<Vec<ExPolygon>>,
    pub(crate) foot: Vec<Vec<ExPolygon>>,
    pub(crate) report: WallReport,
}

fn area(regions: &[ExPolygon]) -> f64 {
    regions.iter().map(ExPolygon::area_mm2).sum()
}

/// How far each layer may reach past the one under it and count as held:
/// by the angle from which on normal supports hold it, whatever the kind of
/// supports, or by a share of the wall's width (`overhang_offsets`).
pub(crate) fn reaches(layers: &[Layer<'_>], angle: f64, overlap: impl Fn() -> f64) -> Vec<f64> {
    (0..layers.len())
        .map(|index| match index {
            0 => 0.0,
            _ if angle > 0.0 => {
                let angle = (angle + 1.0).min(89.0);
                layers[index - 1].height / angle.to_radians().tan()
            }
            _ => overlap(),
        })
        .map(|reach: f64| reach.max(0.0))
        .collect()
}

/// What of each layer hangs over the one under it (`detect_overhangs`).
fn overhangs(layers: &[Layer<'_>], reaches: &[f64]) -> Result<Vec<Vec<ExPolygon>>, SupportError> {
    (0..layers.len())
        .into_par_iter()
        .map(|index| {
            if index == 0 || layers[index].islands.is_empty() {
                return Ok(Vec::new());
            }
            let (here, under) = (layers[index].islands, layers[index - 1].islands);
            let reach = distance(reaches[index]);
            let mut over = if under.is_empty() {
                here.to_vec()
            } else if reach > 0.0 {
                // What sticks out past the layer below grown, grown back to
                // all that hangs, so that a slope's band is a step wide.
                let past =
                    edge_clip::difference(here, &edge_clip::offset_by(under, reach, Join::MITER)?)?;
                if past.is_empty() {
                    past
                } else {
                    edge_clip::intersection(
                        &edge_clip::offset_by(&past, reach, Join::MITER)?,
                        &edge_clip::difference(here, under)?,
                    )?
                }
            } else {
                edge_clip::difference(here, under)?
            };
            over.retain(|piece| piece.area_mm2() >= LEAST_OVERHANG);
            Ok(over)
        })
        .collect()
}

/// From where to where `regions` reach along `way`.
fn reach_along(regions: &[ExPolygon], way: Vec2) -> Option<(f64, f64)> {
    corners(regions)
        .map(|at| dot(at, way))
        .fold(None, |reach: Option<(f64, f64)>, at| {
            Some(reach.map_or((at, at), |(low, high)| (low.min(at), high.max(at))))
        })
}

fn long(line: &[Point2]) -> f64 {
    (line.windows(2))
        .map(|two| length(less(in_mm(two[1]), in_mm(two[0]))))
        .sum()
}

/// Rows along `along` across `area`, no further apart than `spacing`, each
/// in the middle of its share of what `cover` is wide: the pieces of them
/// within `area` that are no shorter than `shortest`, their low end along
/// `along` first (`rows_across`).
fn rows_across(
    cover: &[ExPolygon],
    area: &[ExPolygon],
    along: Vec2,
    spacing: f64,
    shortest: f64,
) -> Result<Vec<Line>, SupportError> {
    let across = [-along[1], along[0]];
    let (Some((low, high)), Some((from, to))) =
        (reach_along(cover, across), reach_along(area, along))
    else {
        return Ok(Vec::new());
    };
    let span = high - low;
    let count = (span / spacing - EPSILON).ceil().max(1.0) as usize;
    let mut rows = Vec::new();
    for row in 0..count {
        let aside = times(across, low + span * (row as f64 + 0.5) / count as f64);
        let line = [from - 1.0, to + 1.0].map(|at| placed(plus(aside, times(along, at))));
        for mut piece in edge_clip::clip_lines(&[line.to_vec()], area)? {
            if long(&piece) < shortest {
                continue;
            }
            if let (Some(first), Some(last)) = (piece.first(), piece.last())
                && dot(less(in_mm(*last), in_mm(*first)), along) < 0.0
            {
                piece.reverse();
            }
            rows.push(piece);
        }
    }
    Ok(rows)
}

/// Cuts a line along an edge into pieces no longer than [`RIM_LONGEST`]
/// that turn no more than a right angle, [`RIM_BREAK`] apart. One that is
/// closed begins with a break, so that no piece closes on itself
/// (`split_rim`).
fn split_rim(line: &[Point2], closed: bool, pieces: &mut Vec<Line>) {
    let most = std::f64::consts::FRAC_PI_2 + 1e-3;
    let mut piece: Vec<Vec2> = Vec::new();
    let (mut own, mut turned) = (0.0, 0.0);
    let mut skip = if closed { RIM_BREAK } else { 0.0 };
    let mut before: Option<Vec2> = None;
    let mut finish = |piece: &mut Vec<Vec2>, own: &mut f64| {
        if piece.len() >= 2 && *own >= SHORTEST - EPSILON {
            pieces.push(piece.iter().map(|at| placed(*at)).collect());
        }
        piece.clear();
        *own = 0.0;
    };
    for two in line.windows(2) {
        let (mut from, to) = (in_mm(two[0]), in_mm(two[1]));
        let mut left = length(less(to, from));
        if left < EPSILON {
            continue;
        }
        let way = times(less(to, from), 1.0 / left);
        if let (false, Some(before)) = (piece.is_empty(), before) {
            turned += dot(before, way).clamp(-1.0, 1.0).acos();
            if turned > most {
                finish(&mut piece, &mut own);
                (turned, skip) = (0.0, RIM_BREAK);
            }
        }
        while left > EPSILON {
            if skip > 0.0 {
                let step = skip.min(left);
                from = plus(from, times(way, step));
                left -= step;
                skip -= step;
                continue;
            }
            if piece.is_empty() {
                piece.push(from);
            }
            let room = RIM_LONGEST - own;
            if left <= room {
                piece.push(to);
                own += left;
                left = 0.0;
            } else {
                from = plus(from, times(way, room));
                piece.push(from);
                own += room;
                left -= room;
                finish(&mut piece, &mut own);
                (turned, skip) = (0.0, RIM_BREAK);
            }
        }
        before = Some(way);
    }
    finish(&mut piece, &mut own);
}

/// How far `at` is from the piece of a line between two of its points.
fn off(at: Vec2, from: Vec2, to: Vec2) -> f64 {
    let way = less(to, from);
    let share = match dot(way, way) {
        whole if whole > 0.0 => (dot(less(at, from), way) / whole).clamp(0.0, 1.0),
        _ => 0.0,
    };
    length(less(at, plus(from, times(way, share))))
}

/// How far `at` is from `line` (`distance_mm`).
fn off_line(at: Vec2, line: &[Point2]) -> f64 {
    (line.windows(2))
        .map(|two| off(at, in_mm(two[0]), in_mm(two[1])))
        .fold(f64::MAX, f64::min)
}

/// How far `at` is from `region`: nothing within it.
fn off_region(at: Vec2, region: &ExPolygon) -> f64 {
    if crate::tree::geometry::contains(std::slice::from_ref(region), placed(at)) {
        return 0.0;
    }
    (region.rings())
        .flat_map(|ring| {
            let points = &ring.points;
            (0..points.len()).map(move |index| (points[index], points[(index + 1) % points.len()]))
        })
        .map(|(from, to)| off(at, in_mm(from), in_mm(to)))
        .fold(f64::MAX, f64::min)
}

/// The way `regions` are long.
fn long_way(regions: &[ExPolygon]) -> Vec2 {
    let points: Vec<Vec2> = corners(regions).collect();
    let (short, _) = least_spread(&points);
    [short[1], -short[0]]
}

fn shrunk(regions: &[ExPolygon], by: f64) -> Result<Vec<ExPolygon>, SupportError> {
    Ok(edge_clip::offset_by(regions, -distance(by), Join::MITER)?)
}

/// The wall under a spot painted on a face that looks down: the long way of
/// the outline the spot is on, no longer than the spacing. None where the
/// spot is on no layer's outline (`painted_wall`).
fn painted_wall(
    layers: &[Layer<'_>],
    settings: &WallSettings,
    spot: &Spot,
) -> Result<Option<Wall>, SupportError> {
    let [x, y, height] = spot.at;
    // The first layer over it that has it.
    let found = (layers.iter().skip(1))
        .filter(|layer| layer.top > height + EPSILON)
        .take_while(|layer| layer.top <= height + 1.0 + layer.height)
        .find_map(|layer| {
            (layer.islands.iter())
                .map(|island| (off_region([x, y], island), island))
                .filter(|(off, _)| *off < 1.0)
                .reduce(|a, b| if b.0 < a.0 { b } else { a })
                .map(|(_, island)| (layer, island))
        });
    let Some((layer, island)) = found else {
        return Ok(None);
    };
    let island = std::slice::from_ref(island);
    let half = times(
        long_way(island),
        (0.5 * settings.spacing).max(0.5 * SHORTEST),
    );
    let line = vec![placed(less([x, y], half)), placed(plus([x, y], half))];
    let within = shrunk(island, 0.5 * settings.fin.thickness)?;
    let nearest = (edge_clip::clip_lines(&[line], &within)?.into_iter())
        .filter(|piece| long(piece) >= 1.0)
        .map(|piece| (off_line([x, y], &piece), piece))
        .reduce(|a, b| if b.0 < a.0 { b } else { a })
        .filter(|(off, _)| *off <= 1.0);
    Ok(nearest.map(|(_, centre)| Wall {
        centre,
        top: layer.top,
        spot: Some(spot.at),
        ..Wall::default()
    }))
}

/// Whether there is no room under `region` on any layer that is
/// [`SMALL_HOLE`] wide, down to where the space under it closes: the
/// ceiling of a hole or a slot no wall could be got out of. A bore is
/// widest well under the layer its ceiling begins on, so every one counts.
fn in_small_hole(layers: &[Layer<'_>], region: &Region) -> Result<bool, SupportError> {
    let round = edge_clip::offset_by(&region.shadow, distance(SMALL_HOLE), Join::MITER)?;
    let half = distance(0.5 * SMALL_HOLE);
    for layer in layers[..region.first].iter().rev() {
        let open = edge_clip::difference(&round, layer.islands)?;
        if edge_clip::intersection(&open, &region.shadow)?.is_empty() {
            return Ok(true);
        }
        let wide = edge_clip::offset2_by(&open, -half, half, Join::MITER)?;
        if !edge_clip::intersection(&wide, &region.shadow)?.is_empty() {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The walls under one region. Says that it is not curved after all where
/// none that go by that fit.
fn under_region(
    layers: &[Layer<'_>],
    settings: &WallSettings,
    reaches: &[f64],
    region: &mut Region,
) -> Result<Vec<Wall>, SupportError> {
    let half = 0.5 * settings.fin.thickness;
    let shortest = settings.shortest();
    let mut walls = Vec::new();
    // Too small to hold one.
    if region.area < shortest * settings.fin.thickness {
        return Ok(walls);
    }
    if settings.full && region.first > 0 && in_small_hole(layers, region)? {
        region.small_hole = true;
        return Ok(walls);
    }
    let top = layers[region.last].top;
    let mut add = |centre: Line, tined: bool| {
        walls.push(Wall {
            centre,
            tined: tined.then(|| (region.first.saturating_sub(1), region.last)),
            top,
            ..Wall::default()
        });
    };
    if region.curved {
        let closed = edge_clip::offset2_by(
            &region.shadow,
            distance(SHADOW_CLOSING),
            -distance(SHADOW_CLOSING),
            Join::MITER,
        )?;
        let rows = curved::rows(
            &region.slope,
            &shrunk(&closed, half)?,
            settings.spacing,
            settings.fin.thickness + HEAD_ON_GAP,
            shortest,
        )?;
        if !rows.is_empty() {
            for row in rows {
                add(row, true);
            }
            return Ok(walls);
        }
        region.curved = false;
        region.slope = Vec::new();
    }
    let inset = shrunk(&region.shadow, half)?;
    if !region.level {
        // Down the slope: their low ends meet the part sideways.
        for row in rows_across(&inset, &inset, region.uphill, settings.spacing, shortest)? {
            add(row, true);
        }
        return Ok(walls);
    }
    // Along the free edge, half a wall in, and not where the region hangs
    // from the part under it.
    let mut edge: Vec<Line> = (inset.iter())
        .flat_map(ExPolygon::rings)
        .map(|ring: &Polygon| {
            let mut points = ring.points.clone();
            points.extend(ring.points.first());
            points
        })
        .collect();
    let below = match region.first {
        0 => &[],
        first => layers[first - 1].islands,
    };
    if !below.is_empty() {
        let hung = reaches[region.first] + half + settings.fin.gap + 1.0;
        let hung = edge_clip::offset_by(below, distance(hung), Join::MITER)?;
        edge = edge_clip::lines_outside(&edge, &hung)?;
    }
    let mut pieces = Vec::new();
    for line in &edge {
        let closed = line.len() > 2 && line.first() == line.last();
        split_rim(line, closed, &mut pieces);
    }
    for piece in pieces {
        add(piece, false);
    }
    // And rows the long way, where it is further than half the spacing to
    // the edge.
    let within = shrunk(&region.shadow, half + 0.5 * settings.spacing)?;
    if !within.is_empty() {
        let area = shrunk(
            &region.shadow,
            half + settings.fin.thickness + ROW_RIM_CLEARANCE,
        )?;
        let along = long_way(&region.shadow);
        for row in rows_across(&within, &area, along, settings.spacing, shortest)? {
            add(row, false);
        }
    }
    Ok(walls)
}

/// Where the walls go: under every region, and under each painted spot no
/// other wall comes near (`place_walls`).
fn place(
    layers: &[Layer<'_>],
    settings: &WallSettings,
    reaches: &[f64],
    painted: &[Spot],
) -> Result<Plan, SupportError> {
    let overhangs = overhangs(layers, reaches)?;
    let mut regions = regions::gather(layers, &overhangs, reaches)?;
    let under: Vec<Vec<Wall>> = (regions.par_iter_mut())
        .map(|region| under_region(layers, settings, reaches, region))
        .collect::<Result<_, _>>()?;
    let mut walls: Vec<Wall> = Vec::new();
    for (index, under) in under.into_iter().enumerate() {
        walls.extend(under.into_iter().map(|wall| Wall {
            region: Some(index),
            ..wall
        }));
    }
    let top = (walls.iter().filter(|wall| wall.tined.is_some()))
        .map(|wall| wall.top)
        .fold(0.0, f64::max);
    let mut report = WallReport {
        full: settings.full,
        ..WallReport::default()
    };
    let by_themselves = walls.len();
    for spot in painted.iter().filter(|spot| spot.looks_down()) {
        let [x, y, height] = spot.at;
        let held = walls[..by_themselves].iter().any(|wall| {
            wall.top >= height - EPSILON && off_line([x, y], &wall.centre) < 0.5 * settings.spacing
        });
        if held {
            continue;
        }
        match painted_wall(layers, settings, spot)? {
            Some(wall) => walls.push(wall),
            None => report.unreachable.push(spot.at),
        }
    }
    Ok(Plan {
        overhangs,
        regions,
        walls,
        tines: match top > 0.0 {
            true => super::tine_layers(layers, &settings.fin, top),
            false => Vec::new(),
        },
        report,
        ..Plan::default()
    })
}

/// One wall on one layer.
#[derive(Default)]
struct Piece {
    layer: usize,
    laid: Slice,
}

/// One wall on all its layers.
#[derive(Default)]
struct Upright {
    pieces: Vec<Piece>,
    windows: usize,
    unreachable: Option<[f64; 3]>,
}

/// What walls are sliced with: the part, and what they keep out of.
struct Slicer<'a> {
    layers: &'a [Layer<'a>],
    settings: &'a WallSettings,
    plan: &'a Plan,
    /// On each layer: the part grown by the gap, the obstacles grown by
    /// half a line, where walls are one line thick, and where one may begin
    /// on the part.
    clear: Vec<Nearby>,
    keep_off: Vec<Nearby>,
    tips: Vec<Nearby>,
    standable: Option<Vec<Nearby>>,
    blocked: &'a [Vec<ExPolygon>],
}

impl Slicer<'_> {
    /// One wall, from the first layer it stands on up (`slice_walls`).
    fn wall(&self, wall: &Wall) -> Result<Upright, SupportError> {
        let (settings, width) = (self.settings, self.settings.fin.line_width);
        let mut upright = Upright::default();
        let grown = |by: f64| -> Result<Vec<ExPolygon>, SupportError> {
            Ok(edge_clip::thicken_by(
                [wall.centre.as_slice()],
                distance(by),
            )?)
        };
        for (layer, painted) in self.layers.iter().zip(self.blocked) {
            if layer.top > wall.top + EPSILON {
                break;
            }
            let near = settings.half_at(layer.top) + settings.fin.gap + width;
            if !painted.is_empty() && !edge_clip::intersection(painted, &grown(near)?)?.is_empty() {
                return Ok(upright);
            }
        }
        // A row as a fin, for its tine: from 3 mm behind its first point.
        let row = (wall.tined).and_then(|_| {
            let (first, last) = (in_mm(*wall.centre.first()?), in_mm(*wall.centre.last()?));
            let way = match less(last, first) {
                way if length(way) > EPSILON => unit(way),
                _ => [1.0, 0.0],
            };
            let reach = length(less(last, first)) + 3.0;
            Some(Fin {
                origin: less(first, times(way, 3.0)),
                way,
                edge: reach,
                reach,
                top: f64::MAX / 4.0,
                painted: None,
            })
        });
        // One for a painted spot has to come up under it.
        let mut reached = wall.spot.is_none();
        // The band is as wide on every layer over the foot.
        let upper = grown(settings.half_at(FOOT_HEIGHT))?;
        let band = |index: usize| -> Result<Option<Vec<ExPolygon>>, SupportError> {
            let top = self.layers[index].top;
            if top > wall.top + EPSILON {
                return Ok(None);
            }
            let band = match top < FOOT_HEIGHT {
                true => grown(settings.half_at(top))?,
                false => upper.clone(),
            };
            Ok(Some(band).filter(|band| !band.is_empty()))
        };
        let on_layer = |index: usize, section: Vec<ExPolygon>| {
            let mut laid = Slice::default();
            // One line along the middle for the last bit under what it
            // holds, and what is too thin for a ring is not there to stand
            // on either.
            let tip = match self.tips.get(index) {
                Some(tips) if !tips.is_empty() => tips.within(&section)?,
                _ => Vec::new(),
            };
            let body = match tip.is_empty() {
                true => section.clone(),
                false => self.tips[index].outside(&section)?,
            };
            let thin = distance(0.55 * width);
            laid.body = edge_clip::offset2_by(&body, -thin, thin, Join::MITER)?;
            laid.body.retain(|piece| piece.area_mm2() >= SPECK);
            if !tip.is_empty() {
                // However short: it is what the next layer stands on.
                laid.tips = edge_clip::clip_lines(std::slice::from_ref(&wall.centre), &tip)?;
                laid.tips.retain(|line| long(line) >= 0.05);
                if !laid.tips.is_empty() {
                    laid.tip_areas = edge_clip::intersection(
                        &edge_clip::thicken_by(
                            laid.tips.iter().map(Vec::as_slice),
                            distance(0.5 * width),
                        )?,
                        &section,
                    )?;
                }
            }
            let section = whole([laid.body.as_slice(), &laid.tip_areas].concat())?;
            if section.is_empty() {
                return Ok(section);
            }
            let layer = &self.layers[index];
            reached |=
                (wall.spot).is_some_and(|[_, _, height]| layer.top >= height - 2.0 - EPSILON);
            // Tines where a row meets the slope over it sideways.
            if let (Some(row), Some((from, to))) = (&row, wall.tined)
                && (from..=to).contains(&index)
                && self.plan.tines.binary_search(&index).is_ok()
                && let Some((line, area)) = super::tine(row, layer, &section, &settings.fin)?
                && self.keep_off[index]
                    .within(std::slice::from_ref(&area))?
                    .is_empty()
            {
                laid.tines.push(line);
                laid.tine_areas.push(area);
            }
            upright.pieces.push(Piece { layer: index, laid });
            Ok(section)
        };
        super::upright(
            width,
            &self.clear,
            &self.keep_off,
            self.standable.as_deref(),
            band,
            |_| {},
            on_layer,
        )?;
        if settings.windows && !upright.pieces.is_empty() {
            upright.windows = windows::cut(self.layers, settings, wall, &mut upright.pieces)?;
        }
        upright.unreachable = wall.spot.filter(|_| !reached);
        Ok(upright)
    }
}

/// The walls of `plan` on every layer (`slice_walls`): what stands is
/// counted in `report`.
pub(crate) fn slice(
    layers: &[Layer<'_>],
    settings: &WallSettings,
    plan: &Plan,
    obstacles: &[Vec<ExPolygon>],
    blocked: &[Vec<ExPolygon>],
    report: &mut WallReport,
) -> Result<Vec<Slice>, SupportError> {
    let mut slices = vec![Slice::default(); layers.len()];
    if plan.walls.is_empty() {
        return Ok(slices);
    }
    let highest = (plan.walls.iter()).fold(0.0, |top: f64, wall| top.max(wall.top));
    let near = |areas: &[Vec<ExPolygon>]| -> Vec<Nearby> {
        areas.iter().map(|areas| Nearby::new(areas)).collect()
    };
    let slicer = Slicer {
        layers,
        settings,
        plan,
        clear: near(&plan.clear),
        keep_off: near(&super::grown_obstacles(
            layers.len(),
            obstacles,
            settings.fin.line_width,
        )?),
        // What the part takes from walls on the layers up to
        // [`TIP_HEIGHT`] over each.
        tips: (layers.iter().enumerate())
            .map(|(index, layer)| {
                let mut tips = Nearby::default();
                if layer.top <= highest + EPSILON {
                    for (_, over) in (layers.iter().zip(&plan.clear).skip(index + 1))
                        .take_while(|(over, _)| over.top <= layer.top + TIP_HEIGHT + EPSILON)
                    {
                        tips.add(over);
                    }
                }
                tips
            })
            .collect(),
        standable: plan.standable.as_deref().map(near),
        blocked,
    };
    let upright: Vec<Upright> = (plan.walls.par_iter())
        .map(|wall| slicer.wall(wall))
        .collect::<Result<_, _>>()?;
    for wall in upright {
        if let Some(first) = wall.pieces.first() {
            report.standing += 1;
            report.on_part += usize::from(first.layer > 0);
        }
        report.windows += wall.windows;
        report.unreachable.extend(wall.unreachable);
        for Piece { layer, laid } in wall.pieces {
            report.tines += laid.tines.len();
            let all = &mut slices[layer];
            all.body.extend(laid.body);
            all.tips.extend(laid.tips);
            all.tip_areas.extend(laid.tip_areas);
            all.tines.extend(laid.tines);
            all.tine_areas.extend(laid.tine_areas);
            all.cuts.extend(laid.cuts);
        }
    }
    slices.par_iter_mut().try_for_each(|slice| {
        for areas in [&mut slice.body, &mut slice.tip_areas, &mut slice.cuts] {
            *areas = whole(std::mem::take(areas))?;
        }
        Ok::<_, SupportError>(())
    })?;
    Ok(slices)
}

/// What the walls take on each layer, their windows with them, as nothing
/// else is laid in those (`wall_footprints`).
fn feet(slices: &[Slice]) -> Result<Vec<Vec<ExPolygon>>, SupportError> {
    (slices.iter())
        .map(|slice| {
            whole(
                [
                    slice.body.as_slice(),
                    &slice.tip_areas,
                    &slice.tine_areas,
                    &slice.cuts,
                ]
                .concat(),
            )
        })
        .collect()
}

/// Where on each layer a wall may begin on the part's top, the gap and what
/// makes it up to whole layers over it (`part_tops`).
pub(crate) fn part_tops(
    layers: &[Layer<'_>],
    gap: f64,
) -> Result<Vec<Vec<ExPolygon>>, SupportError> {
    (0..layers.len())
        .into_par_iter()
        .map(|index| {
            let bottom = layers[index].top - layers[index].height;
            let under = (0..index)
                .rev()
                .find(|under| layers[*under].top <= bottom - gap + EPSILON);
            let Some(under) = under else {
                return Ok(Vec::new());
            };
            // Less what lies on it.
            let over: Vec<ExPolygon> = (layers[under + 1..index].iter())
                .flat_map(|layer| layer.islands.iter().cloned())
                .collect();
            let top = layers[under].islands;
            if top.is_empty() || over.is_empty() {
                return Ok(top.to_vec());
            }
            let over =
                edge_clip::offset_by(&edge_clip::union_ex(&over)?, distance(gap), Join::MITER)?;
            Ok(edge_clip::difference(top, &over)?)
        })
        .collect()
}

/// What of each layer hangs over and is held: within half the spacing of a
/// wall's top, or as near to the part it hangs from and within the spacing
/// of a wall, as it bridges from one to the other (`held_areas`).
fn held(
    layers: &[Layer<'_>],
    settings: &WallSettings,
    foot: &[Vec<ExPolygon>],
) -> Result<Vec<Vec<ExPolygon>>, SupportError> {
    (0..layers.len())
        .into_par_iter()
        .map(|index| {
            let layer = &layers[index];
            if index == 0 || layer.islands.is_empty() {
                return Ok(Vec::new());
            }
            // The tops that end under it by no more than the gap and a layer.
            let bottom = layer.top - layer.height;
            let tops: Vec<ExPolygon> = (0..index)
                .rev()
                .take_while(|under| {
                    let step = layer.height.max(layers[*under].height);
                    layers[*under].top >= bottom - settings.fin.gap - step - EPSILON
                })
                .flat_map(|under| foot[under].iter().cloned())
                .collect();
            if tops.is_empty() {
                return Ok(Vec::new());
            }
            let under = layers[index - 1].islands;
            let over = match under.is_empty() {
                true => layer.islands.to_vec(),
                false => edge_clip::difference(layer.islands, under)?,
            };
            if over.is_empty() {
                return Ok(over);
            }
            let tops = edge_clip::union_ex(&tops)?;
            let half = distance(0.5 * settings.spacing);
            let mut holding = edge_clip::offset_by(&tops, half, Join::MITER)?;
            if !under.is_empty() {
                holding.extend(edge_clip::intersection(
                    &edge_clip::offset_by(under, half, Join::MITER)?,
                    &edge_clip::offset_by(&tops, distance(settings.spacing), Join::MITER)?,
                )?);
            }
            Ok(edge_clip::intersection(
                &over,
                &edge_clip::union_ex(&holding)?,
            )?)
        })
        .collect()
}

/// The walls of a part (`plan_walls`), with nothing in their way but
/// `volumes`, `blocked` (painted against supports: a wall that comes near is
/// left out whole) and `fins`, what the part's fins cover on each layer.
pub(crate) fn plan(
    layers: &[Layer<'_>],
    settings: &WallSettings,
    reaches: &[f64],
    volumes: &[Vec<ExPolygon>],
    blocked: &[Vec<ExPolygon>],
    painted: &[Spot],
    fins: &[Vec<ExPolygon>],
) -> Result<Plan, SupportError> {
    if layers.len() < 2 {
        return Ok(Plan::default());
    }
    let mut plan = place(layers, settings, reaches, painted)?;
    plan.clear = super::clearance(layers, settings.fin.gap, true)?;
    if settings.full {
        plan.standable = Some(part_tops(layers, settings.fin.gap)?);
    }
    let of = |areas: &[Vec<ExPolygon>], index: usize| areas.get(index).cloned().unwrap_or_default();
    let with_fins: Option<Vec<Vec<ExPolygon>>> = (fins.iter().any(|areas| !areas.is_empty()))
        .then(|| {
            (0..layers.len())
                .map(|index| whole([of(volumes, index), of(fins, index)].concat()))
                .collect::<Result<_, SupportError>>()
        })
        .transpose()?;
    let placed_as = plan.report.clone();
    let slice_all = |plan: &mut Plan| -> Result<(), SupportError> {
        let mut report = placed_as.clone();
        plan.slices = match &with_fins {
            None => slice(layers, settings, plan, volumes, blocked, &mut report)?,
            Some(obstacles) => {
                // What the fins take is counted.
                let mut free = WallReport::default();
                slice(layers, settings, plan, volumes, blocked, &mut free)?;
                let slices = slice(layers, settings, plan, obstacles, blocked, &mut report)?;
                report.walls_lost = free.standing.saturating_sub(report.standing);
                report.tines_lost = free.tines.saturating_sub(report.tines);
                slices
            }
        };
        plan.report = report;
        plan.foot = feet(&plan.slices)?;
        plan.held = held(layers, settings, &plan.foot)?;
        Ok(())
    };
    slice_all(&mut plan)?;
    if settings.full {
        let more = fill(settings, &plan, layers)?;
        if !more.is_empty() {
            plan.walls.extend(more);
            slice_all(&mut plan)?;
        }
    }
    let bare = bare(&plan)?;
    let report = &mut plan.report;
    report.held = plan.held.iter().map(|held| area(held)).sum();
    for (layer, bare) in layers.iter().zip(&bare) {
        let own: f64 = (bare.iter().map(ExPolygon::area_mm2))
            .filter(|area| *area >= LEAST_OVERHANG)
            .sum();
        if own > 0.0 {
            report.bare += own;
            report.bare_from.get_or_insert(layer.top);
        }
    }
    Ok(plan)
}

/// What of each layer hangs over that no wall holds.
fn bare(plan: &Plan) -> Result<Vec<Vec<ExPolygon>>, SupportError> {
    let hair = distance(0.1);
    (plan.overhangs.par_iter().zip(&plan.held))
        .map(|(over, held)| {
            if over.is_empty() {
                return Ok(Vec::new());
            }
            let bare = edge_clip::difference(over, held)?;
            Ok(edge_clip::offset2_by(&bare, -hair, hair, Join::MITER)?)
        })
        .collect()
}

/// More rows under what the walls of `plan` leave of each region, as short
/// as they may be.
fn fill(
    settings: &WallSettings,
    plan: &Plan,
    layers: &[Layer<'_>],
) -> Result<Vec<Wall>, SupportError> {
    let bare = bare(plan)?;
    let thickness = settings.fin.thickness;
    let more: Vec<Vec<Wall>> = (plan.regions.par_iter().enumerate())
        .map(|(index, region)| {
            if region.small_hole {
                return Ok(Vec::new());
            }
            let mut left = Vec::new();
            for bare in bare[region.first..=region.last]
                .iter()
                .filter(|bare| !bare.is_empty())
            {
                left.extend(edge_clip::intersection(bare, &region.shadow)?);
            }
            if left.is_empty() {
                return Ok(Vec::new());
            }
            let half = distance(0.5);
            let left =
                edge_clip::offset2_by(&edge_clip::union_ex(&left)?, -half, half, Join::MITER)?;
            if area(&left) < SHORTEST_IN_FULL * thickness {
                return Ok(Vec::new());
            }
            let mut within = shrunk(&left, 0.5 * thickness)?;
            // The rows of a curved one run together, so what is left
            // between them reaches close to their ends.
            if region.curved && !within.is_empty() {
                let own = (plan.walls.iter())
                    .filter(|wall| wall.region == Some(index))
                    .map(|wall| wall.centre.as_slice());
                let near = edge_clip::thicken_round(
                    own,
                    distance(thickness + HEAD_ON_GAP) as i64,
                    curved::TOLERANCE,
                )?;
                within = edge_clip::difference(&within, &near)?;
            }
            if within.is_empty() {
                return Ok(Vec::new());
            }
            let rows = rows_across(
                &left,
                &within,
                long_way(&left),
                settings.spacing,
                SHORTEST_IN_FULL,
            )?;
            Ok((rows.into_iter())
                .map(|centre| Wall {
                    centre,
                    region: Some(index),
                    top: layers[region.last].top,
                    ..Wall::default()
                })
                .collect())
        })
        .collect::<Result<_, SupportError>>()?;
    Ok(more.concat())
}

#[cfg(test)]
mod tests;
