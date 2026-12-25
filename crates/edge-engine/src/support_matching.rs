//! `support_filament_matching`: every support line is laid in the filament
//! of what it touches, so that supports match a print in several colours:
//! that of the part's surface right above it, or of the visible wall
//! nearest it where nothing is.
//!
//! After the reference's Print.cpp (`chameleon_assign_support_interfaces`
//! and what it calls) and BrimFilament.cpp (`split_polyline_core`,
//! `chameleon_pick_projection_region`, `apply_bucket_caps`,
//! `chameleon_update_prev_kept`, `chameleon_build_support_resolvers`). It
//! is settled as soon as every object is sliced, before the order of
//! tools, the prime tower and the filaments in use, all of which go by the
//! filament each support line is asked to be laid in
//! ([`crate::support_filaments`]).
//!
//! Lines are taken one by one. The reference first asks for the most votes
//! of a wide branch's walls together (`vote_collection_as_unit`), and takes
//! the branch apart as soon as two samples in a row say otherwise; what is
//! left whole there is only what cutting a line would leave whole too.
//!
//! Which filaments a layer has already is read off what is laid on it, not
//! off its regions' settings, so a region whose solid infill has a filament
//! of its own counts for that filament only where it has solid infill.

use std::collections::{BTreeMap, BTreeSet};

use edge_adhesion::{Cutting, WallSamples, cut_line};
use edge_clip::Join;
use edge_config::Settings;
use edge_extrusion::{ExtrusionPath, Role};
use edge_geom::{Coord, ExPolygon, Point2, scaled, unscaled};
use rayon::prelude::*;

use crate::{
    Failure,
    pipeline::{ObjectStage, owner_of},
    regions::Regions,
};

const EPSILON: f64 = 1e-4;
/// How far over a support a surface is looked for, in mm (`kContactBandMm`).
const CONTACT_BAND: f64 = 2.0;
/// And over a support's body: the next few layers, and so far at most
/// (`kBaseCastMaxLayers`, `kBaseCastMaxMm`).
const BODY_LAYERS: usize = 4;
const BODY_BAND: f64 = 1.0;
/// A support this far beside a surface above still takes after it
/// (`CHAMELEON_PROJECTION_MARGIN_MM`).
const MARGIN: f64 = 1.2;
const CUTTING: Cutting = Cutting {
    shortest: 1.6,
    most: 8,
    round: true,
};
/// The shortest piece of a path that goes there and back, in mm: a turn
/// reaches a little out from under a part, and is not cut off as a piece
/// of its own for the wall it comes under there.
const SHORTEST_OF_LINES: f64 = 3.2;

/// How many lines one path is that goes there and back, each joined to the
/// next at its end. [`CUTTING`]'s most pieces are for each of them. The
/// reference allows a whole path as many, so that a dense layer of fifty
/// lines, laid across the seam between two colours, comes down to eight
/// pieces that have little to do with where the seam is.
fn lines_in(points: &[Point2]) -> usize {
    let mut last: Option<(f64, f64)> = None;
    let mut lines = 1;
    for pair in points.windows(2) {
        let (x, y) = (
            unscaled(pair[1].x - pair[0].x),
            unscaled(pair[1].y - pair[0].y),
        );
        if x.hypot(y) < CUTTING.shortest {
            continue;
        }
        if last.is_some_and(|last| last.0 * x + last.1 * y < 0.0) {
            lines += 1;
        }
        last = Some((x, y));
    }
    lines
}

/// So many filaments to a layer that it would not have without its
/// supports, and what each has to lay there to be worth a change, in mm:
/// less where the filament is in use there as it is.
const MOST_FILAMENTS: usize = 2;
const WORTH_A_CHANGE: f64 = 12.0;
const WORTH_WITHOUT: f64 = 3.0;

type Bounds = (Point2, Point2, Point2);

/// An object whose supports may be matched.
pub(crate) struct Candidate {
    /// Its bounds on the plate, and its middle.
    pub(crate) bounds: Bounds,
    /// The filaments its parts are given, from 1.
    pub(crate) given: BTreeSet<usize>,
    /// One of its parts names a filament for its own dense layers, which
    /// is then what counts (Print.cpp, `has_support_group_interface_filament`).
    pub(crate) stands_down: bool,
    /// What each filament's nozzle lays, where the plate is printed from
    /// two sizes; else empty.
    pub(crate) nozzles: Vec<edge_support::Nozzle>,
}

/// Whether an object has supports that are to be matched.
pub(crate) fn asked(plate: &Settings, own: Option<&crate::OwnObject>) -> bool {
    let number = |key: &str| -> i64 {
        (own.and_then(|own| own.settings.iter().find(|(name, _)| name == key)))
            .map(|(_, value)| value.as_str())
            .or_else(|| plate.text(key))
            .and_then(|value| value.trim().parse().ok())
            .unwrap_or(0)
    };
    number("support_filament_matching") != 0
        && ["enable_support", "enforce_support_layers", "raft_layers"]
            .iter()
            .any(|key| number(key) != 0)
}

/// What a stage's supports are matched by.
pub(crate) struct Matching {
    /// The filament chosen for the supports' bodies and for their dense
    /// layers, from 1, and 0 for any.
    body: usize,
    dense: usize,
    /// `support_expansion`, in mm.
    expansion: f64,
    /// The layers under the objects, a raft's.
    under: usize,
    objects: Vec<Candidate>,
    /// The object, of `objects`, each support line holds up.
    lines_of: Vec<Vec<usize>>,
}

impl Matching {
    /// None where `settings` do not ask for it, or have no supports.
    pub(crate) fn new(
        settings: &Settings,
        under: usize,
        objects: Vec<Candidate>,
        lines_of: Vec<Vec<usize>>,
    ) -> Result<Option<Self>, Failure> {
        if settings.flag("support_filament_matching")? != Some(true) {
            return Ok(None);
        }
        let count = crate::regions::filaments_in(settings);
        let chosen = |key: &str| -> Result<usize, Failure> {
            let filament = settings.integer(key)?.unwrap_or(0);
            Ok(match usize::try_from(filament).unwrap_or(0) {
                beyond if beyond > count => 1,
                filament => filament,
            })
        };
        Ok(Some(Self {
            body: chosen("support_filament")?,
            dense: chosen("support_interface_filament")?,
            expansion: settings.float("support_expansion")?.unwrap_or(0.0),
            under,
            objects,
            lines_of,
        }))
    }

    fn chosen(&self, role: Role) -> usize {
        match role {
            Role::Support => self.body,
            _ => self.dense,
        }
    }
}

/// A piece of the plane and its bounds.
struct Area {
    region: ExPolygon,
    low: Point2,
    high: Point2,
}

impl Area {
    fn new(region: ExPolygon) -> Self {
        let (low, high) = bounds_of(&region.contour.points);
        Self { region, low, high }
    }

    /// Whether `at` is in it or on its edge: where two filaments meet, a
    /// line along the seam goes with the first.
    fn holds(&self, at: Point2) -> bool {
        if at.x < self.low.x || at.x > self.high.x || at.y < self.low.y || at.y > self.high.y {
            return false;
        }
        let mut inside = false;
        for ring in self.region.rings() {
            let mut a = ring.points[ring.points.len() - 1];
            for &b in &ring.points {
                let level = (a.y.min(b.y)..=a.y.max(b.y)).contains(&at.y);
                if level && at.x <= a.x.max(b.x) {
                    let turn = i128::from(b.x - a.x) * i128::from(at.y - a.y)
                        - i128::from(b.y - a.y) * i128::from(at.x - a.x);
                    if turn == 0 && at.x >= a.x.min(b.x) {
                        return true;
                    }
                    if (a.y > at.y) != (b.y > at.y) && (turn > 0) == (b.y > a.y) {
                        inside = !inside;
                    }
                }
                a = b;
            }
        }
        inside
    }

    /// How far `at` is from its bounds, squared: no more than from it.
    fn beyond_bounds(&self, at: Point2) -> f64 {
        let past = |low: Coord, high: Coord, at: Coord| (low - at).max(at - high).max(0) as f64;
        let (x, y) = (
            past(self.low.x, self.high.x, at.x),
            past(self.low.y, self.high.y, at.y),
        );
        x * x + y * y
    }
}

fn bounds_of(points: &[Point2]) -> (Point2, Point2) {
    let first = points.first().copied().unwrap_or(Point2 { x: 0, y: 0 });
    points
        .iter()
        .fold((first, first), |(mut low, mut high), point| {
            (low.x, low.y) = (low.x.min(point.x), low.y.min(point.y));
            (high.x, high.y) = (high.x.max(point.x), high.y.max(point.y));
            (low, high)
        })
}

fn areas(regions: Vec<ExPolygon>) -> Vec<Area> {
    (regions.into_iter())
        .filter(|region| region.contour.points.len() >= 3)
        .map(Area::new)
        .collect()
}

/// One layer of an object as its supports see it.
#[derive(Default)]
struct Level {
    outline: Vec<Area>,
    /// The outline grown by the margin.
    grown: Vec<Area>,
    /// What of it is printed as one, with the filament of its underside.
    regions: Vec<(usize, Vec<Area>)>,
    /// The walls that can be seen (`chameleon_visible_wall_pieces`): those
    /// no deeper than one line inside the outline. Under paint of a set
    /// depth lies another outer wall, in the part's own filament, that
    /// nothing touches.
    walls: WallSamples,
    /// How much of them each filament lays.
    lengths: BTreeMap<usize, f64>,
}

impl Level {
    fn nearest_region(&self, at: Point2) -> Option<usize> {
        let mut nearest: Option<(f64, usize)> = None;
        for (filament, pieces) in &self.regions {
            for piece in pieces {
                if nearest.is_some_and(|(least, _)| piece.beyond_bounds(at) >= least) {
                    continue;
                }
                let on = edge_adhesion::nearest_on(std::slice::from_ref(&piece.region), at);
                let far = ((on.x - at.x) as f64).hypot((on.y - at.y) as f64).powi(2);
                if nearest.is_none_or(|(least, _)| far < least) {
                    nearest = Some((far, *filament));
                }
            }
        }
        nearest.map(|(_, filament)| filament)
    }
}

/// The filament most is laid in, the lower of two with as much.
fn most(lengths: &BTreeMap<usize, f64>) -> Option<usize> {
    let mut most: Option<(f64, usize)> = None;
    for (filament, length) in lengths {
        if most.is_none_or(|(best, _)| *length > best) {
            most = Some((*length, *filament));
        }
    }
    most.map(|(_, filament)| filament)
}

fn length_mm(points: &[Point2]) -> f64 {
    let pairs = points.windows(2);
    pairs
        .map(|pair| {
            unscaled(1) * ((pair[1].x - pair[0].x) as f64).hypot((pair[1].y - pair[0].y) as f64)
        })
        .sum()
}

/// The layers, by index, a support layer goes by.
struct Around {
    /// Over it, the next one up first.
    over: Vec<usize>,
    /// How many of those a support's body looks up to.
    over_body: usize,
    /// Those beside it.
    beside: Vec<usize>,
}

/// An object's layers, by the plate's index.
struct Part<'a> {
    levels: Vec<Level>,
    /// Where each layer begins and ends, in mm.
    spans: &'a [(f64, f64)],
    given: &'a BTreeSet<usize>,
    /// The filament most of its walls that can be seen are laid in.
    surface: usize,
}

impl Part<'_> {
    /// `span` is where the support layer begins and ends.
    fn around(&self, under: usize, span: (f64, f64)) -> Around {
        let own = || under..self.levels.len();
        let there = |at: &usize| !self.levels[*at].outline.is_empty();
        let over: Vec<usize> = own()
            .filter(there)
            .filter(|at| {
                let top = self.spans[*at].1;
                top > span.1 + EPSILON && top <= span.1 + CONTACT_BAND + EPSILON
            })
            .collect();
        let thinnest = (over.iter().take(BODY_LAYERS))
            .map(|at| self.spans[*at].1 - self.spans[*at].0)
            .fold(f64::INFINITY, f64::min);
        let reach = if over.is_empty() {
            0.0
        } else {
            BODY_BAND.min(BODY_LAYERS as f64 * thinnest)
        };
        Around {
            over_body: (over.iter())
                .take_while(|at| self.spans[**at].1 <= span.1 + reach + EPSILON)
                .count(),
            over,
            beside: own()
                .filter(there)
                .filter(|at| {
                    let (bottom, top) = self.spans[*at];
                    top > span.0 + EPSILON && bottom < span.1 - EPSILON
                })
                .collect(),
        }
    }

    /// The filament of the surface over `at`, on the layers `over`, the
    /// lowest first (`chameleon_pick_projection_region`,
    /// `resolve_core_hit`).
    fn above(&self, over: &[usize], at: Point2) -> Option<usize> {
        let hit = (over.iter())
            .find_map(|index| {
                let level = &self.levels[*index];
                if !level.outline.iter().any(|area| area.holds(at)) {
                    return None;
                }
                let own = (level.regions.iter())
                    .find(|(_, pieces)| pieces.iter().any(|area| area.holds(at)))
                    .map(|(filament, _)| *filament)
                    .or_else(|| level.nearest_region(at))?;
                Some((*index, own))
            })
            .or_else(|| {
                // Beside all of them: after the highest it is near.
                over.iter().rev().find_map(|index| {
                    let level = &self.levels[*index];
                    (level.grown.iter().any(|area| area.holds(at)))
                        .then(|| level.nearest_region(at))
                        .flatten()
                        .map(|own| (*index, own))
                })
            });
        let (index, filament) = hit?;
        // What a part is given and none of the layer's walls shows is its
        // core under paint: the paint round it counts.
        let level = &self.levels[index];
        if self.given.contains(&filament) && !level.lengths.contains_key(&filament) {
            return level.walls.nearest_one(at).map(|(nearest, _)| nearest);
        }
        Some(filament)
    }

    /// The filament of the wall nearest `at` on `layers`.
    fn beside(&self, layers: &[usize], at: Point2) -> Option<usize> {
        (layers.iter())
            .filter_map(|index| self.levels[*index].walls.nearest_one(at))
            .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
            .map(|(filament, _)| filament)
    }

    /// The filament most is laid in of what can be seen on the layers
    /// beside, or else over a support, or else of the object.
    fn surface_at(&self, around: &Around) -> usize {
        let on = |layers: &[usize]| {
            let mut lengths = BTreeMap::new();
            for level in layers.iter().map(|index| &self.levels[*index]) {
                for (filament, length) in &level.lengths {
                    *lengths.entry(*filament).or_insert(0.0) += length;
                }
            }
            most(&lengths)
        };
        on(&around.beside)
            .or_else(|| on(&around.over))
            .unwrap_or(self.surface)
    }
}

/// A stretch of a support line and the filament it is laid in.
struct Stretch {
    /// The line it is of.
    line: usize,
    points: Vec<Point2>,
    filament: usize,
}

/// What the layers below left to go by.
#[derive(Default)]
struct Kept {
    filaments: BTreeSet<usize>,
    /// They are of the layer before the last: none was worth a change there.
    held_over: bool,
}

impl Kept {
    /// `chameleon_update_prev_kept`.
    fn next(self, laid: BTreeSet<usize>) -> Self {
        if !laid.is_empty() {
            Self {
                filaments: laid,
                held_over: false,
            }
        } else if !self.held_over {
            Self {
                held_over: true,
                ..self
            }
        } else {
            Self::default()
        }
    }
}

/// Keeps a layer's supports to the filaments worth laying some in
/// (`apply_bucket_caps`): `near` are those in use about the layer without
/// them and `here` those in use on it. What was to be laid in another goes
/// to the nearest that is kept and `suits` it, and has none where there is
/// none. Gives back the filaments kept.
fn cap(
    stretches: &mut [Stretch],
    kept: &BTreeSet<usize>,
    near: &BTreeSet<usize>,
    here: &BTreeSet<usize>,
    suits: &dyn Fn(usize, usize) -> bool,
) -> BTreeSet<usize> {
    let mut lengths: BTreeMap<usize, f64> = BTreeMap::new();
    for stretch in stretches.iter() {
        *lengths.entry(stretch.filament).or_insert(0.0) += length_mm(&stretch.points);
    }
    let all: BTreeSet<usize> = lengths.keys().copied().collect();
    lengths.retain(|filament, length| {
        let worth = if near.contains(filament) {
            WORTH_WITHOUT
        } else {
            WORTH_A_CHANGE
        };
        *length
            >= if kept.contains(filament) {
                worth * 0.5
            } else {
                worth
            }
    });
    if lengths.len() > MOST_FILAMENTS {
        let mut ranked: Vec<(usize, f64)> = (lengths.iter())
            .filter(|(filament, _)| !here.contains(filament))
            .map(|(filament, length)| (*filament, *length))
            .collect();
        ranked.sort_by(|a, b| {
            (kept.contains(&b.0).cmp(&kept.contains(&a.0)))
                .then(b.1.total_cmp(&a.1))
                .then(a.0.cmp(&b.0))
        });
        for (filament, _) in ranked.iter().skip(MOST_FILAMENTS) {
            lengths.remove(filament);
        }
    }
    let left: BTreeSet<usize> = lengths.into_keys().collect();
    let middle = |filament: usize, stretches: &[Stretch]| -> Point2 {
        let points: Vec<Point2> = (stretches.iter())
            .filter(|stretch| stretch.filament == filament)
            .flat_map(|stretch| stretch.points.iter().copied())
            .collect();
        let (low, high) = bounds_of(&points);
        Point2 {
            x: (low.x + high.x) / 2,
            y: (low.y + high.y) / 2,
        }
    };
    let middles: Vec<(usize, Point2)> = (left.iter())
        .map(|filament| (*filament, middle(*filament, stretches)))
        .collect();
    for dropped in all.difference(&left) {
        let from = middle(*dropped, stretches);
        let mut by_distance: Vec<(i128, bool, usize)> = (middles.iter())
            .map(|(filament, at)| {
                let (x, y) = (i128::from(at.x - from.x), i128::from(at.y - from.y));
                (x * x + y * y, !kept.contains(filament), *filament)
            })
            .collect();
        by_distance.sort_unstable();
        for stretch in (stretches.iter_mut()).filter(|stretch| stretch.filament == *dropped) {
            stretch.filament = (by_distance.iter())
                .map(|(_, _, filament)| *filament)
                .find(|filament| suits(stretch.line, *filament))
                .unwrap_or(0);
        }
    }
    left
}

/// Has the supports of each of `stages` laid in the filaments of what they
/// touch, and says what comes of it that was not asked for.
pub(crate) fn apply(
    stages: &mut [ObjectStage],
    regions: &Regions,
    by_object: bool,
    names: crate::Names,
) -> Result<Vec<String>, Failure> {
    if stages.iter().all(|stage| stage.matching.is_none()) {
        return Ok(Vec::new());
    }
    // With all of the plate in one filament there is nothing to match.
    let used: BTreeSet<usize> = (stages.iter())
        .flat_map(|stage| {
            (stage.used.iter().copied()).chain(stage.support_filament.iter().flatten().copied())
        })
        .filter(|filament| *filament != 0)
        .collect();
    if used.len() < 2 {
        return Ok(Vec::new());
    }
    // What is in use at each height (`chameleon_collect_layer_filaments`).
    let mut in_use: Vec<(f64, usize)> = Vec::new();
    if !by_object {
        for stage in stages.iter() {
            in_use.extend(filaments_of(stage, &|_| true));
        }
    }
    let mut notes = Vec::new();
    let mut unlaid: BTreeSet<usize> = BTreeSet::new();
    for stage in stages.iter_mut() {
        let Some(matching) = stage.matching.take() else {
            continue;
        };
        let mut matched: Matched = Vec::new();
        matched.resize_with(stage.supports.len(), Vec::new);
        let bounds: Vec<Bounds> = matching.objects.iter().map(|own| own.bounds).collect();
        for (at, object) in matching.objects.iter().enumerate() {
            if !(matching.lines_of.iter().flatten()).any(|of| *of == at) {
                continue;
            }
            if object.stands_down {
                let note = "support_filament_matching: off for an object one of whose parts \
                            names a support_interface_filament of its own"
                    .to_owned();
                if !notes.contains(&note) {
                    notes.push(note);
                }
                continue;
            }
            let theirs = |point: Point2| bounds.len() < 2 || owner_of(&bounds, point) == at;
            let own_use;
            let in_use = if by_object {
                own_use = filaments_of(stage, &theirs);
                &own_use
            } else {
                &in_use
            };
            let made = match_object(stage, &matching, at, regions, &theirs, in_use, &mut unlaid)?;
            for (all, own) in matched.iter_mut().zip(made) {
                all.extend(own);
            }
        }
        lay(stage, matched);
    }
    if !unlaid.is_empty() {
        let list: Vec<String> = (unlaid.iter())
            .map(|own| names.of(*own).to_string())
            .collect();
        notes.push(format!(
            "support_filament_matching: some of the supports touch what is printed in filament {}, \
             whose nozzle does not lay lines of their width and height; they stay in the filament \
             they are laid out for",
            list.join(", ")
        ));
    }
    Ok(notes)
}

/// Every layer's top and the filaments in use there by what is `theirs`,
/// supports aside.
fn filaments_of(stage: &ObjectStage, theirs: &dyn Fn(Point2) -> bool) -> Vec<(f64, usize)> {
    let mut found = Vec::new();
    for (slot, filament) in stage.used.iter().enumerate() {
        for index in 0..stage.layers.len() {
            let walls = &stage.walls_by[slot][index];
            let any = (walls.loops.iter())
                .filter_map(|line| line.polygon.points.first())
                .chain(
                    (walls.gap_fill.iter().chain(&walls.over_air))
                        .chain(&stage.fills_by[slot][index])
                        .filter_map(|line| line.points.first()),
                )
                .any(|point| theirs(*point));
            if any {
                found.push((stage.heights.top_of(index), *filament));
            }
        }
    }
    found
}

/// The object's layers as its supports see them.
fn levels(
    stage: &ObjectStage,
    matching: &Matching,
    regions: &Regions,
    theirs: &(dyn Fn(Point2) -> bool + Sync),
) -> Result<Vec<Level>, Failure> {
    let of_object = |all: &[ExPolygon]| -> Vec<ExPolygon> {
        (all.iter())
            .filter(|island| (island.contour.points.first()).is_some_and(|first| theirs(*first)))
            .cloned()
            .collect()
    };
    (0..stage.layers.len())
        .into_par_iter()
        .map(|index| -> Result<Level, edge_clip::ClipError> {
            let outline = of_object(&stage.layers[index].regions);
            if outline.is_empty() {
                return Ok(Level::default());
            }
            let mut widest = 0;
            let mut lines: BTreeMap<usize, Vec<Vec<Point2>>> = BTreeMap::new();
            for (slot, filament) in stage.used.iter().enumerate() {
                let walls = &stage.walls_by[slot][index];
                for line in &walls.loops {
                    let mut points = line.polygon.points.clone();
                    if points.len() < 2 || !theirs(points[0]) {
                        continue;
                    }
                    if line.role == Role::ExternalPerimeter {
                        widest = widest.max(line.flow.scaled_width());
                    }
                    points.push(points[0]);
                    lines.entry(*filament).or_default().push(points);
                }
                for line in walls.gap_fill.iter().chain(&walls.over_air) {
                    let is_wall = matches!(
                        line.role,
                        Role::ExternalPerimeter | Role::Perimeter | Role::OverhangPerimeter
                    );
                    if is_wall && line.points.len() >= 2 && theirs(line.points[0]) {
                        if line.role == Role::ExternalPerimeter {
                            widest = widest.max(line.flow.scaled_width());
                        }
                        lines
                            .entry(*filament)
                            .or_default()
                            .push(line.points.clone());
                    }
                }
            }
            if widest > 0 {
                let within = edge_clip::offset(&outline, -widest, Join::MITER)?;
                let mut seen: BTreeMap<usize, Vec<Vec<Point2>>> = BTreeMap::new();
                for (filament, lines) in &lines {
                    let left = edge_clip::lines_outside(lines, &within)?;
                    if !left.is_empty() {
                        seen.insert(*filament, left);
                    }
                }
                if !seen.is_empty() {
                    lines = seen;
                }
            }
            let mut walls = WallSamples::default();
            let mut lengths = BTreeMap::new();
            for (filament, lines) in &lines {
                for line in lines {
                    walls.add_line(line, *filament, 0);
                    *lengths.entry(*filament).or_insert(0.0) += length_mm(line);
                }
            }
            let mut pieces = Vec::new();
            for (slot, key) in stage.keys.iter().enumerate() {
                if !regions.whole(*key) {
                    continue;
                }
                let all = match stage.shares.get(slot) {
                    Some(share) => &share[index],
                    None => &stage.layers[index].regions,
                };
                let own = areas(of_object(all));
                if !own.is_empty() {
                    pieces.push((regions.features(*key).bottom_surface(), own));
                }
            }
            let margin = scaled(MARGIN + matching.expansion);
            Ok(Level {
                grown: areas(edge_clip::offset(&outline, margin, Join::MITER)?),
                outline: areas(outline),
                regions: pieces,
                walls,
                lengths,
            })
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(Into::into)
}

/// The stretches of support lines, by layer.
type Matched = Vec<Vec<Stretch>>;

fn match_object(
    stage: &ObjectStage,
    matching: &Matching,
    at: usize,
    regions: &Regions,
    theirs: &(dyn Fn(Point2) -> bool + Sync),
    in_use: &[(f64, usize)],
    unlaid: &mut BTreeSet<usize>,
) -> Result<Matched, Failure> {
    let object = &matching.objects[at];
    let heights = &stage.heights;
    let spans: Vec<(f64, f64)> = (0..stage.layers.len())
        .map(|index| {
            let top = heights.top_of(index);
            (top - heights.height_of(index), top)
        })
        .collect();
    let mut part = Part {
        levels: levels(stage, matching, regions, theirs)?,
        spans: &spans,
        given: &object.given,
        surface: object.given.first().copied().unwrap_or(1),
    };
    // Of up to 64 layers spread over the object's height.
    let own: Vec<&Level> = (part.levels.iter())
        .filter(|level| !level.outline.is_empty())
        .collect();
    let mut lengths = BTreeMap::new();
    for level in own.iter().step_by((own.len() / 64).max(1)) {
        for (filament, length) in &level.lengths {
            *lengths.entry(*filament).or_insert(0.0) += length;
        }
    }
    if let Some(surface) = most(&lengths) {
        part.surface = surface;
    }
    // Where a layer of supports begins: supports laid several layers in one
    // are as high as their thickest line.
    let span = |index: usize, lines: &[usize]| -> (f64, f64) {
        let (bottom, top) = spans[index];
        let thickest = (lines.iter())
            .filter(|_| !object.nozzles.is_empty())
            .map(|line| stage.supports[index][*line].flow.height)
            .fold(top - bottom, f64::max);
        (top - thickest, top)
    };
    let lines_on = |index: usize| -> Vec<usize> {
        (matching.lines_of[index].iter().enumerate())
            .filter(|(_, of)| **of == at)
            .map(|(line, _)| line)
            .collect()
    };
    // Whether a line can be laid in `filament`: on a plate printed from two
    // sizes of nozzle it is as wide and high as the one it was laid out for
    // makes it.
    let suits = |index: usize, line: usize, filament: usize| -> bool {
        if object.nozzles.is_empty() {
            return true;
        }
        let of = |filament: usize| (object.nozzles.iter()).find(|own| own.filament == filament);
        let planned = stage.support_filament[index][line];
        let height = stage.supports[index][line].flow.height;
        planned == filament
            || of(planned).zip(of(filament)).is_some_and(|(own, other)| {
                (own.diameter - other.diameter).abs() < EPSILON
                    && (other.heights.0 - EPSILON..=other.heights.1 + EPSILON).contains(&height)
            })
    };
    struct Asked {
        stretches: Vec<Stretch>,
        /// Laid in what any filament does for where none is matched.
        surface: usize,
        span: (f64, f64),
        /// There is no wall to go by, over it or beside it.
        bare: bool,
        unlaid: BTreeSet<usize>,
    }
    let whole = |index: usize, lines: &[usize], surface: usize| -> Vec<Stretch> {
        (lines.iter())
            .map(|line| {
                let path = &stage.supports[index][*line];
                // Planned for a nozzle: as planned.
                let filament = if object.nozzles.is_empty() {
                    match matching.chosen(path.role) {
                        0 => surface,
                        chosen => chosen,
                    }
                } else {
                    stage.support_filament[index][*line]
                };
                Stretch {
                    line: *line,
                    points: path.points.clone(),
                    filament,
                }
            })
            .collect()
    };
    // Which filament each stretch touches: layer by layer, each by itself.
    let asked: Vec<Option<Asked>> = (0..stage.supports.len())
        .into_par_iter()
        .map(|index| {
            let lines = lines_on(index);
            // The first layer goes with what stands on it, below.
            if index == 0 || lines.is_empty() {
                return None;
            }
            let span = span(index, &lines);
            let around = part.around(matching.under, span);
            let surface = part.surface_at(&around);
            let both: Vec<usize> = {
                let mut both = around.over.clone();
                both.extend(around.beside.iter().filter(|at| !around.over.contains(at)));
                both
            };
            let bare = both.iter().all(|at| part.levels[*at].walls.is_empty());
            let mut unlaid = BTreeSet::new();
            let stretches = if bare {
                whole(index, &lines, surface)
            } else {
                let mut made = Vec::with_capacity(lines.len());
                // Beside the gap over a raft, where the reference lays no
                // supports, it is the walls over it that count.
                let beside = if around.beside.is_empty() {
                    &both
                } else {
                    &around.beside
                };
                for line in lines {
                    let path = &stage.supports[index][line];
                    let is_body = path.role == Role::Support;
                    let (over, walls) = if is_body {
                        (&around.over[..around.over_body], beside)
                    } else {
                        (&around.over[..], &both)
                    };
                    let otherwise = match matching.chosen(path.role) {
                        0 => surface,
                        chosen => chosen,
                    };
                    let mut points = path.points.as_slice();
                    let closed = points.len() > 2 && points.first() == points.last();
                    if closed {
                        points = &points[..points.len() - 1];
                    }
                    let cutting = match lines_in(points) {
                        1 => CUTTING,
                        lines => Cutting {
                            shortest: SHORTEST_OF_LINES,
                            most: CUTTING.most * lines,
                            ..CUTTING
                        },
                    };
                    let runs = cut_line(points, closed, &cutting, |at| {
                        let own = (part.above(over, at))
                            .or_else(|| part.beside(walls, at))
                            .unwrap_or(otherwise);
                        Some(own)
                    });
                    let runs = match runs {
                        Some(runs) if runs.iter().all(|run| suits(index, line, run.0)) => runs,
                        // A line that is cut only for what cannot be laid
                        // stays whole.
                        Some(runs) => {
                            let planned = stage.support_filament[index][line];
                            let mut joined: Vec<(usize, Vec<Point2>)> = Vec::new();
                            for (filament, points) in runs {
                                let own = if suits(index, line, filament) {
                                    filament
                                } else {
                                    unlaid.insert(filament);
                                    planned
                                };
                                match joined.last_mut() {
                                    Some(last) if last.0 == own => {
                                        last.1.extend(points.into_iter().skip(1));
                                    }
                                    _ => joined.push((own, points)),
                                }
                            }
                            joined
                        }
                        None => vec![(otherwise, path.points.clone())],
                    };
                    let one = runs.len() == 1;
                    let corners: BTreeSet<(Coord, Coord)> =
                        path.points.iter().map(|at| (at.x, at.y)).collect();
                    made.extend(runs.into_iter().map(|(filament, mut points)| Stretch {
                        line,
                        points: if one {
                            path.points.clone()
                        } else {
                            // Without the samples along its straights.
                            let last = points.len() - 1;
                            let mut at = 0..;
                            points.retain(|own| {
                                let at = at.next().unwrap_or(0);
                                at == 0 || at == last || corners.contains(&(own.x, own.y))
                            });
                            points
                        },
                        filament,
                    }));
                }
                made
            };
            Some(Asked {
                stretches,
                surface,
                span,
                bare,
                unlaid,
            })
        })
        .collect();
    let used_within = |low: f64, high: f64| -> BTreeSet<usize> {
        (in_use.iter())
            .filter(|(top, _)| (low - EPSILON..=high + EPSILON).contains(top))
            .map(|(_, filament)| *filament)
            .collect()
    };
    // Then, from the bed up, which are worth it.
    let mut kept = Kept::default();
    let mut matched: Matched = Vec::with_capacity(asked.len());
    for (index, asked) in asked.into_iter().enumerate() {
        let Some(mut asked) = asked else {
            matched.push(Vec::new());
            continue;
        };
        if !asked.bare {
            unlaid.append(&mut asked.unlaid);
            let (bottom, top) = asked.span;
            let left = cap(
                &mut asked.stretches,
                &kept.filaments,
                &used_within(bottom, top + CONTACT_BAND),
                &used_within(bottom, top),
                &|line, filament| suits(index, line, filament),
            );
            if left.is_empty() {
                asked.stretches = whole(index, &lines_on(index), asked.surface);
            } else {
                for stretch in (asked.stretches.iter_mut()).filter(|own| own.filament == 0) {
                    stretch.filament = stage.support_filament[index][stretch.line];
                }
            }
            kept = kept.next(left);
        }
        matched.push(asked.stretches);
    }
    // The first layer is not cut up, so as not to come off the bed, and
    // goes with most of what stands on it; on a raft, what is chosen a
    // filament stays in it.
    if let Some(lines) = matching.lines_of.first().map(|_| lines_on(0))
        && !lines.is_empty()
    {
        let mut lengths = BTreeMap::new();
        if let Some(over) = matched.iter().find(|over| !over.is_empty()) {
            for stretch in over {
                *lengths.entry(stretch.filament).or_insert(0.0) += length_mm(&stretch.points);
            }
        }
        let filament = most(&lengths).unwrap_or_else(|| {
            part.surface_at(&Around {
                over: Vec::new(),
                ..part.around(matching.under, spans[0])
            })
        });
        let stretches = (lines.iter())
            .map(|line| {
                let path = &stage.supports[0][*line];
                let chosen = matching.chosen(path.role);
                Stretch {
                    line: *line,
                    points: path.points.clone(),
                    filament: if matching.under > 0 && chosen != 0 {
                        chosen
                    } else if suits(0, *line, filament) {
                        filament
                    } else {
                        unlaid.insert(filament);
                        stage.support_filament[0][*line]
                    },
                }
            })
            .collect();
        matched[0] = stretches;
    }
    Ok(matched)
}

/// Puts the stretches of a stage's support lines in place of the lines
/// they are of; one without any stays as it is.
fn lay(stage: &mut ObjectStage, matched: Matched) {
    for (index, stretches) in matched.into_iter().enumerate() {
        if stretches.is_empty() {
            continue;
        }
        let mut of_line: BTreeMap<usize, Vec<Stretch>> = BTreeMap::new();
        for stretch in stretches {
            of_line.entry(stretch.line).or_default().push(stretch);
        }
        let lines = std::mem::take(&mut stage.supports[index]);
        let asked = std::mem::take(&mut stage.support_filament[index]);
        let woven = std::mem::take(&mut stage.support_woven[index]);
        let leans = std::mem::take(&mut stage.support_leans[index]);
        let group = (stage.support_group.get_mut(index)).map(std::mem::take);
        let owner = (stage.support_owner.get_mut(index)).map(std::mem::take);
        for (line, path) in lines.into_iter().enumerate() {
            let pieces = match of_line.remove(&line) {
                Some(stretches) => (stretches.into_iter())
                    .map(|own| (own.points, own.filament))
                    .collect(),
                None => vec![(path.points.clone(), asked[line])],
            };
            for (points, filament) in pieces {
                stage.supports[index].push(ExtrusionPath {
                    points,
                    ..path.clone()
                });
                // Matched to another, it no longer goes by its nozzle.
                let lean = leans[line].clone().filter(|_| filament == asked[line]);
                stage.support_leans[index].push(lean);
                stage.support_filament[index].push(filament);
                stage.support_woven[index].push(woven[line]);
                if let Some(group) = &group {
                    stage.support_group[index].push(group[line]);
                }
                if let Some(owner) = &owner {
                    stage.support_owner[index].push(owner[line]);
                }
            }
        }
    }
}
