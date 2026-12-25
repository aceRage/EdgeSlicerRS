//! Paths that cross: two objects' lines laid through one another, or an
//! object's through the prime tower (GCode/ConflictChecker.cpp
//! `find_inter_of_lines_in_diff_objs`, called at the end of Print.cpp
//! `Print::process`).
//!
//! What counts, as there: the lines of different copies, and those of a
//! copy and the tower with its brim, where they cross more than 0.01 mm from
//! their ends. An object's skirt and brim do not count, nor do two objects'
//! supports crossing one another. Supports through another object's walls or
//! the tower do.
//!
//! How it is found differs. The reference looks for two paths that cross;
//! what is looked at here is where each object's outermost lines would run,
//! half a line inside its outline, and whether two objects' share any
//! ground. Two that merely
//! touch, or overlap by less than a line, do not, there or here.
//!
//! Not as the reference:
//! - It starts every object's lines at the bed, whatever they stand on, so
//!   the first layers over a raft are held against whatever the neighbour has
//!   on the bed. Here layers are held against one another where their heights
//!   overlap. What that finds by accident is kept: a raft that reaches under
//!   another object, and so runs through the raft that one stands on, though
//!   no two objects' supports are looked at. So an object on a raft counts as
//!   if it stood on the bed for its neighbour's raft and supports. Rafts whose
//!   edges alone run into one another pass, there as here.
//! - It checks a tower by its brim, and a rib wall's outline, so a part that
//!   stands inside one and touches neither passes. Here every line the tower
//!   lays counts.
//! - It leaves plates with a variable layer height unchecked, for a tower
//!   once taken to have layers of one height; the tower's are its own here.

use std::collections::BTreeMap;

use edge_clip::{ClipError, Join};
use edge_extrusion::ExtrusionPath;
use edge_geom::{Coord, ExPolygon, Point2, scaled};
use rayon::prelude::*;

use crate::Failure;
use crate::pipeline::{Entry, ObjectStage};

/// How far from its ends a line has to be crossed (`OTHER_THRESHOLD`), in mm.
const FROM_ITS_END: f64 = 0.01;

/// Heights closer than this are one (`EPSILON`).
const EPSILON: f64 = 1e-4;

/// Two things on the plate whose lines cross.
#[derive(Clone, Debug, PartialEq)]
pub struct Conflict {
    /// Their names; the prime tower's is "WipeTower", and comes first.
    pub first: String,
    pub second: String,
    /// The lowest layer they cross on, from 1, and its top in mm.
    pub layer: usize,
    pub height: f64,
}

impl Conflict {
    /// The message as the reference has it, with where its values go
    /// (GLCanvas3D.cpp `_set_warning_notification`, `GCodeConflict`).
    pub const MESSAGE: &str = "Conflicts of G-code paths have been found at layer %d, z = %.2lf mm. \
                               Please separate the conflicted objects farther (%s <-> %s).";

    /// The message in the words of `text`, a translation of
    /// [`Self::MESSAGE`] or itself.
    pub fn said_as(&self, text: &str) -> String {
        text.replacen("%d", &self.layer.to_string(), 1)
            .replacen("%.2lf", &format!("{:.2}", self.height), 1)
            .replacen("%s", &self.first, 1)
            .replacen("%s", &self.second, 1)
    }
}

impl std::fmt::Display for Conflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.said_as(Self::MESSAGE))
    }
}

/// How a group of objects was cut, to cut one of them again by itself.
#[derive(Clone, Debug, Default)]
pub(crate) struct Cutting {
    /// The objects in it, by their place on the plate.
    pub(crate) places: Vec<usize>,
    /// Where each layer is cut, those of a raft left out.
    pub(crate) planes: Vec<f64>,
    pub(crate) making: edge_slice::Making,
    pub(crate) simplify: Coord,
    /// `slice_regions_by_object`'s, by body of the group.
    pub(crate) largest_from: Vec<Option<usize>>,
    /// XY compensation of outlines and of holes.
    pub(crate) contour: Coord,
    pub(crate) hole: Coord,
    /// The objects painted on, to which neither is done.
    pub(crate) as_cut: Vec<usize>,
    /// What the first layers are shrunk by, and how many.
    pub(crate) elephant_foot: f64,
    pub(crate) elephant_layers: usize,
    /// The raft's layers under the first of `planes`.
    pub(crate) under: usize,
}

/// Where the middle of a thing's lines may run on a layer: anywhere in
/// `core`, half a line inside its outline, and along `thin`, the middle of
/// what is narrower than a line.
#[derive(Default)]
struct Ground {
    core: Vec<ExPolygon>,
    thin: Vec<Vec<Point2>>,
}

impl Ground {
    /// `thinnest` is the narrowest that gets a line, in the units of the
    /// points; none where nothing narrower than `width` does.
    fn of(outline: &[ExPolygon], width: Coord, thinnest: Option<f64>) -> Result<Self, Failure> {
        let near = scaled(FROM_ITS_END / 2.0);
        let core = edge_clip::offset(outline, -(width / 2 + near), Join::MITER)?;
        let mut thin = Vec::new();
        if let Some(thinnest) = thinnest {
            let covered = edge_clip::offset(&core, width / 2 + 3 * near, Join::MITER)?;
            let rest = edge_clip::difference(outline, &covered)?;
            let rest = edge_clip::opening(&rest, (thinnest / 2.0) as Coord, Join::MITER)?;
            for piece in &rest {
                let lines = edge_medial::medial_axis(piece, thinnest, width as f64)
                    .map_err(|error| error.to_string())?;
                thin.extend(lines.into_iter().map(|line| line.points));
            }
        }
        Ok(Self { core, thin })
    }

    /// Where `lines` run through it, if they do.
    fn crossed_by(&self, lines: &[Vec<Point2>]) -> Result<Option<Point2>, ClipError> {
        let inside = edge_clip::clip_lines(lines, &self.core)?;
        let long = |line: &&Vec<Point2>| length(line) > 2.0 * scaled(FROM_ITS_END) as f64;
        Ok(match inside.iter().find(long) {
            Some(line) => Some(line[0]),
            None => crossing(lines, &self.thin),
        })
    }

    /// Whether lines of the two cross.
    fn meets(&self, other: &Self) -> Result<bool, ClipError> {
        Ok(
            !edge_clip::intersection(&self.core, &other.core)?.is_empty()
                || self.crossed_by(&other.thin)?.is_some()
                || other.crossed_by(&self.thin)?.is_some(),
        )
    }
}

fn length(line: &[Point2]) -> f64 {
    (line.windows(2))
        .map(|ends| ((ends[1].x - ends[0].x) as f64).hypot((ends[1].y - ends[0].y) as f64))
        .sum()
}

/// Where a line of `a` crosses one of `b` away from the ends of both
/// (`ConflictChecker::line_intersect`, by segment as there).
fn crossing(a: &[Vec<Point2>], b: &[Vec<Point2>]) -> Option<Point2> {
    let segments = |lines: &[Vec<Point2>]| -> Vec<[Point2; 2]> {
        (lines.iter())
            .flat_map(|line| line.windows(2).map(|ends| [ends[0], ends[1]]))
            .collect()
    };
    let b = segments(b);
    let least = scaled(FROM_ITS_END) as f64;
    segments(a).into_iter().find_map(|[p, q]| {
        let (along, one) = (
            [(q.x - p.x) as f64, (q.y - p.y) as f64],
            Bounds::of([p, q].iter()),
        );
        b.iter().find_map(|&[r, s]| {
            if !one.overlaps(&Bounds::of([r, s].iter())) {
                return None;
            }
            let across = [(s.x - r.x) as f64, (s.y - r.y) as f64];
            let turn = along[0] * across[1] - along[1] * across[0];
            if turn == 0.0 {
                return None;
            }
            let apart = [(r.x - p.x) as f64, (r.y - p.y) as f64];
            let t = (apart[0] * across[1] - apart[1] * across[0]) / turn;
            let u = (apart[0] * along[1] - apart[1] * along[0]) / turn;
            let from_end =
                |at: f64, line: [f64; 2]| at.min(1.0 - at) * line[0].hypot(line[1]) > least;
            (from_end(t, along) && from_end(u, across)).then(|| Point2 {
                x: p.x + (along[0] * t).round() as Coord,
                y: p.y + (along[1] * t).round() as Coord,
            })
        })
    })
}

/// A box on the bed; upside down for nothing.
#[derive(Clone, Copy, Debug)]
struct Bounds {
    low: Point2,
    high: Point2,
}

impl Bounds {
    const NOTHING: Self = Self {
        low: Point2 {
            x: Coord::MAX,
            y: Coord::MAX,
        },
        high: Point2 {
            x: Coord::MIN,
            y: Coord::MIN,
        },
    };

    fn of<'a>(points: impl Iterator<Item = &'a Point2>) -> Self {
        points.fold(Self::NOTHING, |mut bounds, point| {
            bounds.low.x = bounds.low.x.min(point.x);
            bounds.low.y = bounds.low.y.min(point.y);
            bounds.high.x = bounds.high.x.max(point.x);
            bounds.high.y = bounds.high.y.max(point.y);
            bounds
        })
    }

    fn of_all(regions: &[ExPolygon]) -> Self {
        Self::of(regions.iter().flat_map(|region| &region.contour.points))
    }

    fn grown(self, by: Coord) -> Self {
        Self {
            low: Point2 {
                x: self.low.x - by,
                y: self.low.y - by,
            },
            high: Point2 {
                x: self.high.x + by,
                y: self.high.y + by,
            },
        }
    }

    fn overlaps(&self, other: &Self) -> bool {
        self.low.x <= other.high.x
            && other.low.x <= self.high.x
            && self.low.y <= other.high.y
            && other.low.y <= self.high.y
    }
}

/// One layer of an object: from where to where it reaches up, and its outline.
struct Cut {
    bottom: f64,
    top: f64,
    outline: Vec<ExPolygon>,
    bounds: Bounds,
    width: Coord,
    thinnest: Option<f64>,
}

impl Cut {
    fn ground(&self) -> Result<Ground, Failure> {
        Ground::of(&self.outline, self.width, self.thinnest)
    }
}

/// The width of an outermost line on a layer, and the narrowest that gets
/// one of its own where it is narrower.
fn line_of(
    walls: &edge_perimeter::WallSettings,
    height: f64,
    first: bool,
) -> Result<(Coord, Option<f64>), Failure> {
    let params = walls.params(height, first)?;
    let width = scaled(params.outer.width);
    let thin = params.thin_walls || params.arachne.is_some();
    Ok((width, thin.then_some(width as f64 / 4.0)))
}

/// The bodies of a group, each with its place among them, that are the
/// object's at `place`.
fn bodies_of<'a>(
    how: &'a Cutting,
    bodies: &'a [edge_3mf::Body],
    place: usize,
) -> impl Iterator<Item = (usize, &'a edge_3mf::Body)> {
    (bodies.iter())
        .filter(|body| (body.object).is_none_or(|object| how.places.contains(&object)))
        .enumerate()
        .filter(move |(_, body)| body.object == Some(place))
}

/// The outlines of the object at `place` cut by itself, as its group was,
/// on the group's own layers.
pub(crate) fn outlines(
    how: &Cutting,
    bodies: &[edge_3mf::Body],
    place: usize,
) -> Result<Vec<Vec<ExPolygon>>, Failure> {
    let mut own = Vec::new();
    let mut largest = Vec::new();
    for (at, body) in bodies_of(how, bodies, place) {
        own.push(edge_slice::Body {
            solid: &body.solid,
            negative: body.negative.as_ref(),
            filament: 1,
            cut: body.cuts(),
        });
        largest.extend(how.largest_from.get(at));
    }
    let (contour, hole) = match how.as_cut.contains(&place) {
        true => (0, 0),
        false => (how.contour, how.hole),
    };
    let layers = edge_slice::slice_regions_by_object(
        &own,
        &vec![Some(0); own.len()],
        &how.planes,
        how.making,
        &largest,
        how.simplify,
    )?;
    (layers.into_par_iter().enumerate())
        .map(|(index, layer)| {
            let mut outline = layer.regions;
            if !outline.is_empty() && (contour != 0 || hole != 0) {
                outline = crate::pipeline::shrink_contour_holes(contour, hole, &outline)
                    .map_err(|error| error.to_string())?;
            }
            if index < how.elephant_layers {
                let share = 1.0 - index as f64 / how.elephant_layers as f64;
                let amount = scaled(how.elephant_foot * share);
                outline = edge_clip::offset(&outline, -amount, Join::MITER)
                    .map_err(|error| error.to_string())?;
            }
            Ok(outline)
        })
        .collect::<Result<_, String>>()
        .map_err(Failure::from)
}

/// The object at `place` cut by itself, and the lines it is printed with.
fn cut(stage: &ObjectStage, bodies: &[edge_3mf::Body], place: usize) -> Result<Vec<Cut>, Failure> {
    let how = &stage.cutting;
    let walls: Vec<&edge_perimeter::WallSettings> = bodies_of(how, bodies, place)
        .map(|(at, _)| {
            let slot = (stage.body_keys.get(at))
                .and_then(|key| stage.keys.iter().position(|own| own == key))
                .and_then(|slot| stage.stages.get(slot));
            &slot.unwrap_or(&stage.plate_stages).walls
        })
        .collect();
    let layers = outlines(how, bodies, place)?;
    let mut cuts = (layers.into_par_iter().enumerate())
        .map(|(index, outline)| {
            let at = how.under + index;
            // Where its parts' lines are of several widths, the widest, whose
            // middle runs the furthest in.
            let height = stage.heights.height_of(at);
            let mut width = 0;
            let mut thinnest: Option<f64> = None;
            for walls in &walls {
                let (own, thin) =
                    line_of(walls, height, at == 0).map_err(|error| error.to_string())?;
                width = width.max(own);
                thinnest = match (thinnest, thin) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (a, b) => a.or(b),
                };
            }
            Ok(Cut {
                bottom: stage.heights.bottom_of(at),
                top: stage.heights.top_of(at),
                bounds: Bounds::of_all(&outline),
                outline,
                width,
                thinnest,
            })
        })
        .collect::<Result<Vec<Cut>, String>>()?;
    // Its raft's layers, as its first over them.
    if let Some(first) = cuts.first() {
        let under: Vec<Cut> = (0..how.under)
            .map(|at| Cut {
                bottom: stage.heights.bottom_of(at),
                top: stage.heights.top_of(at),
                outline: first.outline.clone(),
                ..*first
            })
            .collect();
        cuts.splice(0..0, under);
    }
    Ok(cuts)
}

/// The layers of `cuts` that reach into the heights from `bottom` to `top`.
fn beside(cuts: &[Cut], bottom: f64, top: f64) -> &[Cut] {
    let from = cuts.partition_point(|cut| cut.top <= bottom + EPSILON);
    let to = cuts.partition_point(|cut| cut.bottom < top - EPSILON);
    &cuts[from..to.max(from)]
}

/// Which object of a group each piece of a layer is a part of, where their
/// bounds do not tell: objects that touch or are nested in one another's
/// bounds, each cut by itself.
#[derive(Default)]
pub(crate) struct Apart {
    /// By object of the group, its outlines by layer, for those whose bounds
    /// overlap another's.
    own: BTreeMap<usize, Vec<Vec<ExPolygon>>>,
    bounds: Vec<Bounds>,
}

impl Apart {
    /// `objects` are the group's, by bounds and middle; `reach` is how far
    /// out of its bounds a piece of one may lie.
    pub(crate) fn new(
        how: &Cutting,
        bodies: &[edge_3mf::Body],
        objects: &[(Point2, Point2, Point2)],
        reach: Coord,
    ) -> Result<Self, Failure> {
        let bounds: Vec<Bounds> = (objects.iter())
            .map(|&(low, high, _)| Bounds { low, high }.grown(reach))
            .collect();
        let mut own = BTreeMap::new();
        for (at, place) in how.places.iter().enumerate().take(bounds.len()) {
            let crowded = (bounds.iter().enumerate())
                .any(|(other, theirs)| other != at && theirs.overlaps(&bounds[at]));
            if crowded {
                own.insert(at, outlines(how, bodies, *place)?);
            }
        }
        Ok(Self { own, bounds })
    }

    /// Whether any two of the objects stand that close.
    pub(crate) fn crowded(&self) -> bool {
        !self.own.is_empty()
    }

    /// The object whose outline on `layer` has the most of `piece`, of those
    /// its bounds leave the choice between; None where they do not, or
    /// where none has any of it.
    pub(crate) fn owner(
        &self,
        piece: &ExPolygon,
        layer: usize,
    ) -> Result<Option<usize>, ClipError> {
        let reach = Bounds::of(piece.contour.points.iter());
        let may: Vec<usize> = (self.own.keys().copied())
            .filter(|at| self.bounds[*at].overlaps(&reach))
            .collect();
        if may.len() < 2 {
            return Ok(None);
        }
        let mut most = (0.0, None);
        for at in may {
            let Some(outline) = self.own[&at].get(layer) else {
                continue;
            };
            let shared = edge_clip::intersection(std::slice::from_ref(piece), outline)?;
            let area: f64 = shared.iter().map(ExPolygon::area_mm2).sum();
            if area > most.0 {
                most = (area, Some(at));
            }
        }
        Ok(most.1)
    }
}

/// Two objects found to cross, by their places, and the top of the lowest
/// layer they do on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Crossed {
    pub(crate) places: (usize, usize),
    pub(crate) top: f64,
}

/// The lowest layer on which lines of two objects cross. `objects` are the
/// plate's copies and `bodies` what they are made of. Next to nothing is
/// done for objects whose bounds, and those of their supports, are apart.
pub(crate) fn between(
    stages: &[ObjectStage],
    bodies: &[edge_3mf::Body],
    objects: &[edge_mesh::Mesh],
) -> Result<Option<Crossed>, Failure> {
    if objects.len() < 2 {
        return Ok(None);
    }
    // As they are modelled, and as far as they are grown.
    let bounds: Vec<Bounds> = (objects.iter().enumerate())
        .map(|(place, mesh)| {
            let grown = (stages.iter())
                .find(|stage| stage.cutting.places.contains(&place))
                .map_or(0, |stage| stage.cutting.contour.max(0));
            mesh.bounds().map_or(Bounds::NOTHING, |(low, high)| {
                let (low, high) = (
                    Point2::from_mm(low[0].into(), low[1].into()),
                    Point2::from_mm(high[0].into(), high[1].into()),
                );
                Bounds {
                    low: Point2 {
                        x: low.x - grown,
                        y: low.y - grown,
                    },
                    high: Point2 {
                        x: high.x + grown,
                        y: high.y + grown,
                    },
                }
            })
        })
        .collect();
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    for later in 0..objects.len() {
        pairs.extend(
            (0..later)
                .filter(|earlier| bounds[*earlier].overlaps(&bounds[later]))
                .map(|earlier| (later, earlier)),
        );
    }
    // Support lines by whose they are and what they come near: (owner,
    // other), with the layer's place in its stage and the lines there.
    type Near<'a> = Vec<(&'a ObjectStage, usize, Vec<&'a ExtrusionPath>)>;
    let mut held: BTreeMap<(usize, usize), Near<'_>> = BTreeMap::new();
    for stage in stages {
        let near: Vec<BTreeMap<(usize, usize), Vec<&ExtrusionPath>>> = (stage.supports)
            .par_iter()
            .zip(&stage.support_owner)
            .map(|(lines, owners)| {
                let mut near: BTreeMap<(usize, usize), Vec<&ExtrusionPath>> = BTreeMap::new();
                for (line, owner) in lines.iter().zip(owners) {
                    let reach = Bounds::of(line.points.iter());
                    for (other, bounds) in bounds.iter().enumerate() {
                        if other != *owner && bounds.overlaps(&reach) {
                            near.entry((*owner, other)).or_default().push(line);
                        }
                    }
                }
                near
            })
            .collect();
        for (index, near) in near.into_iter().enumerate() {
            for (pair, lines) in near {
                held.entry(pair).or_default().push((stage, index, lines));
            }
        }
    }
    let needed: std::collections::BTreeSet<usize> = (pairs.iter())
        .flat_map(|(a, b)| [*a, *b])
        .chain(held.keys().map(|(_, other)| *other))
        .collect();
    let mut cuts: BTreeMap<usize, Vec<Cut>> = BTreeMap::new();
    for place in needed {
        if let Some(stage) = (stages.iter()).find(|stage| stage.cutting.places.contains(&place)) {
            cuts.insert(place, cut(stage, bodies, place)?);
        }
    }

    let mut lowest: Option<Crossed> = None;
    let mut found = |places: (usize, usize), top: Option<f64>| {
        if let Some(top) = top
            && lowest.is_none_or(|lowest| top < lowest.top - EPSILON)
        {
            lowest = Some(Crossed { places, top });
        }
    };
    for (a, b) in pairs {
        let (Some(one), Some(other)) = (cuts.get(&a), cuts.get(&b)) else {
            continue;
        };
        let met = one.par_iter().find_map_first(|layer| {
            let meet = || -> Result<bool, Failure> {
                for next in beside(other, layer.bottom, layer.top) {
                    if layer.bounds.overlaps(&next.bounds)
                        && !edge_clip::intersection(&layer.outline, &next.outline)?.is_empty()
                        && layer.ground()?.meets(&next.ground()?)?
                    {
                        return Ok(true);
                    }
                }
                Ok(false)
            };
            match meet().map_err(|error| error.to_string()) {
                Ok(true) => Some(Ok(layer.top)),
                Ok(false) => None,
                Err(error) => Some(Err(error)),
            }
        });
        found((a, b), met.transpose()?);
    }
    for ((owner, other), layers) in held {
        let Some(standing) = cuts.get(&other) else {
            continue;
        };
        let met = layers.par_iter().find_map_first(|(stage, index, lines)| {
            let top = stage.heights.top_of(*index);
            let meet = || -> Result<bool, Failure> {
                let bottom = stage.heights.bottom_of(*index);
                let points: Vec<Vec<Point2>> =
                    lines.iter().map(|line| line.points.clone()).collect();
                for next in beside(standing, bottom, top) {
                    if !edge_clip::clip_lines(&points, &next.outline)?.is_empty()
                        && next.ground()?.crossed_by(&points)?.is_some()
                    {
                        return Ok(true);
                    }
                }
                Ok(false)
            };
            match meet().map_err(|error| error.to_string()) {
                Ok(true) => Some(Ok(top)),
                Ok(false) => None,
                Err(error) => Some(Err(error)),
            }
        });
        found((owner.max(other), owner.min(other)), met.transpose()?);
    }
    Ok(lowest)
}

/// What the prime tower is held against: the plate's layers as they are
/// printed.
pub(crate) struct Plate<'a> {
    pub(crate) layers: &'a [edge_slice::LayerRegions],
    pub(crate) supports: &'a [Vec<ExtrusionPath>],
    pub(crate) heights: &'a crate::layer_heights::LayerHeights,
    /// The settings of the walls that print.
    pub(crate) walls: Vec<&'a edge_perimeter::WallSettings>,
}

/// The lowest layer on which a line of the prime tower crosses one of an
/// object's, and where.
pub(crate) fn with_tower(
    entries: &[Entry],
    plate: &Plate<'_>,
) -> Result<Option<(usize, Point2)>, Failure> {
    let mut tower: BTreeMap<usize, (f64, Vec<Vec<Point2>>)> = BTreeMap::new();
    for entry in entries {
        let rammed = entry.ram.iter().flat_map(|ram| &ram.lines);
        for line in entry.before.iter().chain(rammed).chain(&entry.lines) {
            let (height, lines) = tower.entry(entry.layer).or_default();
            *height = height.max(line.flow.height);
            lines.push(line.points.clone());
        }
    }
    let tower: Vec<_> = tower.into_iter().collect();
    let met = tower.par_iter().find_map_first(|(layer, (height, lines))| {
        let meet = || -> Result<Option<Point2>, Failure> {
            let reach = Bounds::of(lines.iter().flatten());
            let top = plate.heights.top_of(*layer);
            // Layers of the objects that end inside the tower's: with
            // heights of their own there may be several.
            let mut from = *layer;
            while from > 0 && plate.heights.top_of(from - 1) > top - height + EPSILON {
                from -= 1;
            }
            for index in from..=*layer {
                let Some(objects) = plate.layers.get(index) else {
                    continue;
                };
                if Bounds::of_all(&objects.regions).overlaps(&reach)
                    && !edge_clip::clip_lines(lines, &objects.regions)?.is_empty()
                {
                    let own = plate.heights.height_of(index);
                    let mut width = 0;
                    let mut thinnest: Option<f64> = None;
                    for walls in &plate.walls {
                        let (outer, thin) = line_of(walls, own, index == 0)?;
                        width = width.max(outer);
                        thinnest = match (thinnest, thin) {
                            (Some(a), Some(b)) => Some(a.min(b)),
                            (a, b) => a.or(b),
                        };
                    }
                    let ground = Ground::of(&objects.regions, width, thinnest)?;
                    if let Some(at) = ground.crossed_by(lines)? {
                        return Ok(Some(at));
                    }
                }
                let near: Vec<Vec<Point2>> = (plate.supports.get(index).into_iter().flatten())
                    .filter(|line| Bounds::of(line.points.iter()).overlaps(&reach))
                    .map(|line| line.points.clone())
                    .collect();
                if let Some(at) = crossing(&near, lines) {
                    return Ok(Some(at));
                }
            }
            Ok(None)
        };
        match meet().map_err(|error| error.to_string()) {
            Ok(Some(at)) => Some(Ok((*layer, at))),
            Ok(None) => None,
            Err(error) => Some(Err(error)),
        }
    });
    Ok(met.transpose()?)
}

#[cfg(test)]
#[path = "conflicts_tests.rs"]
mod tests;
