//! Side stabilizers: posts beside a tall, thin part that touch it with thin
//! tips every so often on the way up, and keep it from swaying while it is
//! printed (a port of the reference's Support/Stabilizers.cpp).
//!
//! From a point on the part's wall a strut runs out and down at 45 degrees to
//! a pillar that stands on the bed. The points lie in rings, evenly around
//! each thin enough piece of the part, all the same way, so that the struts
//! of all rings come down onto the same few pillars; and where they are
//! painted. Pillars may be wider at the foot, be tied to one another with
//! diagonals, and be columns in place of round ones; or there are ribs
//! instead of all of it ([`ribs`]).

pub(crate) mod ribs;
pub(crate) mod solid;

use std::collections::HashSet;
use std::f64::consts::{FRAC_PI_2, PI, SQRT_2};

use edge_clip::Join;
use edge_config::{ConfigError, FloatOrPercent, Settings};
use edge_geom::{ExPolygon, Point2, Polygon};

use crate::fins::paint::Spot;
use crate::fins::{
    EPSILON, Layer, Vec2, area_and_middle, distance, dot, highest, in_mm, length, less, placed,
    plus, times, unit, whole,
};
use crate::tree::geometry;
use crate::{SupportError, bounds};

/// No ring is nearer to the part's top than this, in mm, for its tips to
/// have a wall to touch (`RingParams::top_margin`).
const BELOW_TOP: f64 = 1.0;
/// Pillars nearer to one another than this are one, in mm
/// (`PILLAR_MERGE_DISTANCE`).
const SAME_PILLAR: f64 = 0.05;
/// How much less than the clearance is let pass, in mm: on a round part it is
/// met exactly.
const SLACK: f64 = 0.1;
/// How far painted paint may be off the layer's outline, in mm.
const PAINT_REACH: f64 = 3.0;
/// The most braces there are (`max_braces`).
const MOST_BRACES: usize = 2000;
/// Straight pieces in a circle and in a column's rounded corner
/// (`CIRCLE_SEGMENTS`, `COLUMN_CORNER_SEGMENTS`).
const CIRCLE: usize = 24;
const CORNER: usize = 6;
/// Layers that are filled whole under and over sparse infill, and how many
/// lines across what is inside the walls has to be for any
/// (`STABILIZER_BOTTOM_SOLID_LAYERS`, `STABILIZER_TOP_SOLID_LAYERS`,
/// `STABILIZER_MIN_SPARSE_LINES`).
const SOLID_BELOW: usize = 2;
const SOLID_ABOVE: usize = 3;
const LEAST_LINES: f64 = 3.0;

/// What a pillar is across (`StabilizerColumnShape`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    Round,
    /// A rectangle with round corners.
    Column,
    /// Such a one where a tall pillar stands by itself, round otherwise.
    Auto,
    /// Ribs, and no pillars at all.
    Rib,
}

/// What is inside the walls of a wide pillar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Filling {
    Lines,
    Grid,
    Honeycomb,
    Gyroid,
}

/// How something is to be printed within: its walls, and what they go round.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Filled {
    pub walls: usize,
    /// In percent.
    pub density: f64,
    /// By the name `sparse_infill_pattern` has for it; none where nothing is
    /// left of it.
    pub pattern: Option<&'static str>,
}

impl Filled {
    /// All of it.
    pub(crate) const SOLID: Self = Self {
        walls: 3,
        density: 100.0,
        pattern: None,
    };
}

/// How stabilizers are to be (`stabilizer_...`). Lengths are in mm.
#[derive(Clone, Debug, PartialEq)]
pub struct StabilizerSettings {
    /// In rings around the part, beside those painted; otherwise the painted
    /// ones alone.
    pub(crate) auto: bool,
    /// Between two rings, and from the bed to the first.
    pub(crate) spacing: f64,
    /// Points in a ring around each piece.
    pub(crate) points: usize,
    /// Across, where a tip meets the part.
    pub(crate) tip: f64,
    /// Pieces wider than this both ways have none; 0 is no limit.
    pub(crate) widest: f64,
    /// Between a tip and the part.
    pub(crate) gap: f64,
    /// Of a pillar, half across, and on the bed where that is more.
    pub(crate) radius: f64,
    pub(crate) foot_radius: f64,
    /// How far a pillar keeps off the part.
    pub(crate) clearance: f64,
    /// How far from its tip a strut's pillar may stand.
    pub(crate) longest: f64,
    /// Whether pillars are tied to one another where one stands free for
    /// longer than `free`, to none further than `span`.
    pub(crate) braced: bool,
    pub(crate) free: f64,
    pub(crate) span: f64,
    pub(crate) shape: Shape,
    /// A column's sides, along its struts and across them, and how tall a
    /// pillar is for [`Shape::Auto`] to look at it.
    pub(crate) column: [f64; 2],
    pub(crate) column_from: f64,
    /// Walls around infill of this density, 0 for a pillar that is all wall.
    pub(crate) walls: usize,
    pub(crate) density: f64,
    pub(crate) filling: Filling,
    /// Of ribs: between two tines, 0 for none, and up to the first.
    pub(crate) tine_spacing: f64,
    pub(crate) grip_from: f64,
    /// A support line's, once it is known ([`Self::laid_with`]).
    pub(crate) line_width: f64,
}

impl StabilizerSettings {
    /// How pillars that are geometry of the model are to be printed within
    /// (`set_body_infill`).
    pub(crate) fn filled(&self) -> Filled {
        if self.walls == 0 || self.density >= 0.999 {
            return Filled::SOLID;
        }
        Filled {
            walls: self.walls,
            density: (self.density * 100.0).round(),
            pattern: Some(match self.filling {
                Filling::Lines => "line",
                Filling::Grid => "grid",
                Filling::Honeycomb => "honeycomb",
                Filling::Gyroid => "gyroid",
            }),
        }
    }

    /// What `settings` ask of stabilizers, `None` where there are to be none
    /// (`StabilizerSettings::from_config`).
    pub fn from_settings(settings: &Settings) -> Result<Option<Self>, ConfigError> {
        let auto = match settings.text("stabilizer_supports") {
            None | Some("off" | "0") => return Ok(None),
            Some(mode) => matches!(mode, "auto" | "1"),
        };
        let number = |key: &str, default: f64| -> Result<f64, ConfigError> {
            Ok(settings.float(key)?.unwrap_or(default))
        };
        let tip = number("stabilizer_tip_diameter", 0.8)?;
        Ok(Some(Self {
            auto,
            spacing: number("stabilizer_ring_spacing", 15.0)?,
            points: number("stabilizer_points_per_ring", 3.0)?.max(0.0) as usize,
            tip,
            widest: number("stabilizer_max_island_width", 20.0)?,
            gap: number("stabilizer_tip_gap", 0.0)?,
            radius: 0.5 * number("stabilizer_pillar_diameter", 2.0)?,
            foot_radius: 0.5 * number("stabilizer_pillar_base_diameter", 0.0)?,
            clearance: number("support_object_xy_distance", 0.35)?.max(1.0),
            longest: 10.0,
            braced: settings.flag("stabilizer_bracing")?.unwrap_or(false),
            free: number("stabilizer_brace_max_unbraced", 10.0)?.max(1.0),
            span: number("stabilizer_brace_max_span", 25.0)?.max(1.0),
            shape: match settings.text("stabilizer_column_shape") {
                Some("rounded_rect" | "1") => Shape::Column,
                Some("auto" | "2") => Shape::Auto,
                Some("rib" | "3") => Shape::Rib,
                _ => Shape::Round,
            },
            column: [
                number("stabilizer_column_width", 6.0)?,
                number("stabilizer_column_length", 10.0)?,
            ],
            column_from: number("stabilizer_column_min_height", 30.0)?,
            walls: number("stabilizer_wall_loops", 0.0)?.max(0.0) as usize,
            density: match settings.float_or_percent("stabilizer_infill_density")? {
                Some(FloatOrPercent::Percent(share) | FloatOrPercent::Value(share)) => {
                    (share / 100.0).clamp(0.0, 1.0)
                }
                None => 0.15,
            },
            filling: match settings.text("stabilizer_infill_pattern") {
                Some("grid") => Filling::Grid,
                Some("honeycomb") => Filling::Honeycomb,
                Some("gyroid") => Filling::Gyroid,
                _ => Filling::Lines,
            },
            tine_spacing: number("stabilizer_rib_tine_spacing", 6.0)?.max(0.0),
            grip_from: number("stabilizer_rib_grip_from", 0.0)?.max(0.0),
            line_width: 0.42,
        }))
    }

    /// The same, of lines this wide: two of them on each side at least, or a
    /// pillar is one ring that wobbles.
    pub(crate) fn laid_with(&self, line_width: f64) -> Self {
        let radius = self.radius.max(2.0 * line_width);
        let mut own = Self {
            radius,
            line_width: if line_width > EPSILON {
                line_width
            } else {
                0.42
            },
            ..self.clone()
        };
        // A wide foot stands further out: room for its strut to get there.
        if own.tapered() {
            own.longest = (own.longest).max(own.foot_radius + own.clearance + 4.0);
        }
        own
    }

    fn tapered(&self) -> bool {
        self.foot_radius > self.radius + EPSILON
    }

    /// How much wider than at its top a pillar that ends at `top` is at
    /// height `z`, on each side (`taper_growth`).
    fn taper(&self, z: f64, top: f64) -> f64 {
        if !self.tapered() || top <= EPSILON {
            return 0.0;
        }
        (self.foot_radius - self.radius) * (1.0 - z / top).clamp(0.0, 1.0)
    }

    /// The same of the small foot every pillar has, at 45 degrees
    /// (`pillar_foot_at`).
    fn foot(&self, z: f64) -> f64 {
        (self.radius.min(1.0) - z).max(0.0)
    }
}

/// What came of the stabilizers, to be told before printing (`PlanReport`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StabilizerReport {
    /// Whether they are ribs, not struts and pillars.
    pub ribs: bool,
    /// None, for the part stands on a raft, and they are ribs.
    pub on_raft: bool,
    /// Painted places none gets to.
    pub unreachable: Vec<[f64; 3]>,
    pub struts: usize,
    pub pillars: usize,
    pub columns: usize,
    pub braces: usize,
    /// Ribs planned, those of them that stand on the bed, and those whose
    /// foot other things laid as support take all of.
    pub ribs_planned: usize,
    pub ribs_standing: usize,
    pub ribs_lost: usize,
    /// Tines laid, and those left out.
    pub tines: usize,
    pub tines_skipped: usize,
    /// How far ribs reach past the part, in mm.
    pub beyond: f64,
}

/// The height a layer is cut at.
pub(crate) fn cut_at(layer: &Layer<'_>) -> f64 {
    layer.top - 0.5 * layer.height
}

/// The layer cut nearest to height `z`, the upper of two that are as near
/// (`nearest_layer`): rings stand at round heights, on layers of such ones
/// often right between two.
fn nearest(layers: &[Layer<'_>], z: f64) -> usize {
    let after = layers.partition_point(|layer| cut_at(layer) < z);
    if after == layers.len() {
        return after - 1;
    }
    let off = |index: usize| (cut_at(&layers[index]) - z).abs();
    match after {
        0 => 0,
        _ if off(after - 1) + EPSILON < off(after) => after - 1,
        _ => after,
    }
}

/// A point on the part's wall that is to be held (`Contact`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Contact {
    pub(crate) at: Vec2,
    /// Away from the part.
    pub(crate) way: Vec2,
    pub(crate) layer: usize,
    pub(crate) z: f64,
    /// How far behind it the middle of the piece is, 0 where that is not
    /// known.
    pub(crate) inward: f64,
}

/// Where a ray from `from` last leaves `contour`, along `way`
/// (`outermost_crossing`).
fn last_crossing(contour: &Polygon, from: Vec2, way: Vec2) -> Option<f64> {
    let mut furthest = None;
    for (index, a) in contour.points.iter().enumerate() {
        let b = contour.points[(index + 1) % contour.points.len()];
        let (a, b) = (in_mm(*a), in_mm(b));
        let edge = less(b, a);
        let over = way[0] * edge[1] - way[1] * edge[0];
        if over.abs() < 1e-10 {
            continue;
        }
        let to = less(a, from);
        let along = (to[0] * edge[1] - to[1] * edge[0]) / over;
        let on = (to[0] * way[1] - to[1] * way[0]) / over;
        if along > 0.0 && (0.0..=1.0).contains(&on) && furthest.is_none_or(|most| along > most) {
            furthest = Some(along);
        }
    }
    furthest
}

/// The points around the part, ring by ring (`ring_contacts`). Every ring has
/// them in the same directions, so that all struts of one come down onto one
/// pillar.
pub(crate) fn around(layers: &[Layer<'_>], settings: &StabilizerSettings) -> Vec<Contact> {
    let mut found = Vec::new();
    let Some(top) = highest(layers).map(cut_at) else {
        return found;
    };
    if settings.spacing <= EPSILON || settings.points < 1 {
        return found;
    }
    let least = settings.tip * settings.tip * PI;
    let mut z = settings.spacing;
    while z <= top - BELOW_TOP {
        let index = nearest(layers, z);
        for island in layers[index].islands {
            let outline = ExPolygon {
                contour: island.contour.clone(),
                holes: Vec::new(),
            };
            if outline.contour.points.len() < 3 || outline.area_mm2() < least {
                continue;
            }
            let [low_x, low_y, high_x, high_y] = bounds(island);
            let narrow = (high_x - low_x).min(high_y - low_y);
            if settings.widest > 0.0 && narrow as f64 > distance(settings.widest) {
                continue;
            }
            let middle = in_mm(placed(area_and_middle(&[outline]).1));
            for point in 0..settings.points {
                let (sin, cos) = (point as f64 * 2.0 * PI / settings.points as f64).sin_cos();
                let way = [cos, sin];
                if let Some(inward) = last_crossing(&island.contour, middle, way) {
                    found.push(Contact {
                        at: plus(middle, times(way, inward)),
                        way,
                        layer: index,
                        z: cut_at(&layers[index]),
                        inward,
                    });
                }
            }
        }
        z += settings.spacing;
    }
    found
}

/// The point of the part's outline a painted spot stands for, and which way
/// away from the part it looks: the way the painted face does, or, for one
/// that lies flat, the way the outline does there (`painted_contact`). None
/// where the outline of the spot's layer is not near it.
pub(crate) fn contact_of(layers: &[Layer<'_>], spot: &Spot) -> Option<Contact> {
    let index = nearest(layers, spot.at[2]);
    let from = [spot.at[0], spot.at[1]];
    let mut best: Option<(f64, &ExPolygon, Vec2, Vec2)> = None;
    for island in layers[index].islands {
        let points = &island.contour.points;
        for (at, a) in points.iter().enumerate() {
            let (a, b) = (in_mm(*a), in_mm(points[(at + 1) % points.len()]));
            let edge = less(b, a);
            let long = dot(edge, edge);
            if long <= 0.0 {
                continue;
            }
            let on = plus(
                a,
                times(edge, (dot(less(from, a), edge) / long).clamp(0.0, 1.0)),
            );
            let off = length(less(on, from));
            if best.is_none_or(|(least, ..)| off < least) {
                // Outward of a ring that runs counter-clockwise.
                best = Some((off, island, on, unit([edge[1], -edge[0]])));
            }
        }
    }
    let (_, island, at, wall) = best.filter(|(off, ..)| *off <= PAINT_REACH)?;
    let normal = [spot.normal[0], spot.normal[1]];
    let mut way = match length(normal) > 0.2 {
        true => unit(normal),
        false => wall,
    };
    if geometry::contains(
        std::slice::from_ref(island),
        placed(plus(at, times(way, 0.05))),
    ) {
        way = times(way, -1.0);
    }
    Some(Contact {
        at,
        way,
        layer: index,
        z: cut_at(&layers[index]),
        inward: 0.0,
    })
}

/// A strut: from its tip on the wall it runs `run` mm out along `way`, and as
/// far down, to its pillar (`Strut`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Strut {
    pub(crate) tip: Vec2,
    pub(crate) way: Vec2,
    pub(crate) tip_z: f64,
    pub(crate) run: f64,
}

impl Strut {
    pub(crate) fn pillar(&self) -> Vec2 {
        plus(self.tip, times(self.way, self.run))
    }

    /// The height at which it meets its pillar.
    pub(crate) fn meets(&self) -> f64 {
        self.tip_z - self.run
    }

    /// Where its middle line is at height `z`.
    fn at(&self, z: f64) -> Vec2 {
        plus(self.tip, times(self.way, self.tip_z - z))
    }

    /// The same with its tip `gap` further back along it: the same cone, only
    /// set back (`gapped`).
    fn set_back(&self, gap: f64) -> Self {
        let gap = gap.clamp(0.0, (self.run - 0.1).max(0.0));
        Self {
            tip: plus(self.tip, times(self.way, gap)),
            tip_z: self.tip_z - gap,
            run: self.run - gap,
            ..*self
        }
    }
}

/// A pillar on the bed, up to the highest strut that meets it (`Pillar`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pillar {
    pub(crate) at: Vec2,
    /// The way its first strut runs out from the part.
    pub(crate) way: Vec2,
    pub(crate) top: f64,
    pub(crate) column: bool,
}

impl Pillar {
    /// Its outline at height `z` (`pillar_section`).
    pub(crate) fn section(&self, z: f64, settings: &StabilizerSettings) -> ExPolygon {
        let grown = settings.taper(z, self.top) + settings.foot(z);
        match self.column {
            true => Frame::new(self.at, self.way, settings).outline(grown),
            false => {
                let radius = settings.radius + grown;
                ellipse(self.at, [1.0, 0.0], radius, radius)
            }
        }
    }
}

/// A diagonal at 45 degrees from the middle of one pillar at height `from_z`
/// up to that of another (`Brace`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Brace {
    pub(crate) lower: usize,
    pub(crate) upper: usize,
    from: Vec2,
    to: Vec2,
    pub(crate) from_z: f64,
    radius: f64,
}

impl Brace {
    fn span(&self) -> f64 {
        length(less(self.to, self.from))
    }

    fn way(&self) -> Vec2 {
        unit(less(self.to, self.from))
    }

    pub(crate) fn top(self) -> f64 {
        self.from_z + self.span()
    }

    /// From where to where it reaches, its slant ends with it.
    fn heights(&self) -> [f64; 2] {
        let more = SQRT_2 * self.radius;
        [self.from_z - more, self.top() + more]
    }
}

/// The rectangle a column's round corners go about: its middle, its way, half
/// its sides and the radius of the corners at the top (`ColumnFrame`).
struct Frame {
    middle: Vec2,
    way: Vec2,
    half: [f64; 2],
    corner: f64,
}

impl Frame {
    /// The side that faces the part is where that of a round pillar at `at`
    /// is, so a wider column grows away from the part (`column_frame_at`).
    fn new(at: Vec2, way: Vec2, settings: &StabilizerSettings) -> Self {
        let radius = settings.radius;
        let half = settings.column.map(|side| 0.5 * side.max(2.0 * radius));
        let corner = (0.5 * half[0].min(half[1])).min(1.0);
        let way = match length(way) > EPSILON {
            true => unit(way),
            false => [1.0, 0.0],
        };
        Self {
            middle: plus(at, times(way, half[0] - radius)),
            way,
            half: half.map(|side| side - corner),
            corner,
        }
    }

    fn place(&self, along: f64, across: f64) -> Vec2 {
        let aside = times([-self.way[1], self.way[0]], across);
        plus(plus(self.middle, times(self.way, along)), aside)
    }

    /// The corners of its outline, `grown` wider on every side
    /// (`column_outline`).
    fn corners(&self, grown: f64) -> impl Iterator<Item = Vec2> {
        let radius = self.corner + grown;
        let corners = [[1.0, 1.0], [-1.0, 1.0], [-1.0, -1.0], [1.0, -1.0]];
        (corners.into_iter().enumerate()).flat_map(move |(corner, side)| {
            (0..=CORNER).map(move |step| {
                let turn = FRAC_PI_2 * (corner as f64 + step as f64 / CORNER as f64);
                let (sin, cos) = turn.sin_cos();
                self.place(
                    side[0] * self.half[0] + radius * cos,
                    side[1] * self.half[1] + radius * sin,
                )
            })
        })
    }

    fn outline(&self, grown: f64) -> ExPolygon {
        region(self.corners(grown).map(placed).collect())
    }

    /// How far its rectangle is from `ground`, up to `limit`
    /// (`core_distance`).
    fn distance(&self, ground: &Ground<'_>, limit: f64) -> f64 {
        let [u, v] = self.half;
        let corners = [[u, v], [-u, v], [-u, -v], [u, -v]].map(|[u, v]| self.place(u, v));
        let mut best = limit;
        for (at, corner) in corners.iter().enumerate() {
            best = ground.distance_to(*corner, corners[(at + 1) % 4], best);
        }
        let inside = |island: &ExPolygon| {
            island.contour.points.first().is_some_and(|first| {
                let off = less(in_mm(*first), self.middle);
                dot(off, self.way).abs() < u && dot(off, [-self.way[1], self.way[0]]).abs() < v
            })
        };
        match best > 0.0 && ground.islands.iter().any(inside) {
            true => 0.0,
            false => best,
        }
    }
}

fn region(mut points: Vec<Point2>) -> ExPolygon {
    points.dedup();
    let mut contour = Polygon { points };
    if !contour.is_ccw() {
        contour.points.reverse();
    }
    ExPolygon {
        contour,
        holes: Vec::new(),
    }
}

/// An ellipse `long` along `way` and `wide` across it, both from the middle.
fn ellipse(middle: Vec2, way: Vec2, long: f64, wide: f64) -> ExPolygon {
    let across = [-way[1], way[0]];
    region(
        (0..CIRCLE)
            .map(|at| {
                let (sin, cos) = (2.0 * PI * at as f64 / CIRCLE as f64).sin_cos();
                placed(plus(
                    plus(middle, times(way, long * cos)),
                    times(across, wide * sin),
                ))
            })
            .collect(),
    )
}

/// The rectangle from `from` on along `way`, `long` mm, `half` to either side.
pub(crate) fn strip(from: Vec2, way: Vec2, long: f64, half: f64) -> ExPolygon {
    let aside = times([-way[1], way[0]], half);
    let to = plus(from, times(way, long));
    region(vec![
        placed(less(from, aside)),
        placed(less(to, aside)),
        placed(plus(to, aside)),
        placed(plus(from, aside)),
    ])
}

/// How far `at` is from the stretch from `a` to `b`.
fn to_stretch(at: Vec2, a: Vec2, b: Vec2) -> f64 {
    let way = less(b, a);
    let long = dot(way, way);
    let on = match long > 0.0 {
        true => (dot(less(at, a), way) / long).clamp(0.0, 1.0),
        false => 0.0,
    };
    length(less(plus(a, times(way, on)), at))
}

/// How far two stretches are from one another.
fn between(a: [Vec2; 2], b: [Vec2; 2]) -> f64 {
    let turn = |a: Vec2, b: Vec2| a[0] * b[1] - a[1] * b[0];
    let (r, s) = (less(a[1], a[0]), less(b[1], b[0]));
    let crossed = |one: f64, other: f64| one > 0.0 && other < 0.0 || one < 0.0 && other > 0.0;
    if crossed(turn(r, less(b[0], a[0])), turn(r, less(b[1], a[0])))
        && crossed(turn(s, less(a[0], b[0])), turn(s, less(a[1], b[0])))
    {
        return 0.0;
    }
    to_stretch(a[0], b[0], b[1])
        .min(to_stretch(a[1], b[0], b[1]))
        .min(to_stretch(b[0], a[0], a[1]))
        .min(to_stretch(b[1], a[0], a[1]))
}

/// A layer of the part, with the bounds of each of its islands in mm.
struct Ground<'a> {
    islands: &'a [ExPolygon],
    bounds: Vec<[f64; 4]>,
}

impl<'a> Ground<'a> {
    fn new(islands: &'a [ExPolygon]) -> Self {
        let in_mm = |island| bounds(island).map(|at| at as f64 / distance(1.0));
        Self {
            islands,
            bounds: islands.iter().map(in_mm).collect(),
        }
    }

    /// How far the stretch from `a` to `b` is from the part, 0 within it, up
    /// to `limit` (`segment_distance`).
    fn distance_to(&self, a: Vec2, b: Vec2, limit: f64) -> f64 {
        let mut best = limit;
        for (island, [low_x, low_y, high_x, high_y]) in self.islands.iter().zip(&self.bounds) {
            if a[0].max(b[0]) + best < *low_x
                || a[0].min(b[0]) - best > *high_x
                || a[1].max(b[1]) + best < *low_y
                || a[1].min(b[1]) - best > *high_y
            {
                continue;
            }
            if geometry::contains(std::slice::from_ref(island), placed(a)) {
                return 0.0;
            }
            for ring in island.rings() {
                let points = &ring.points;
                for (at, from) in points.iter().enumerate() {
                    let edge = [in_mm(*from), in_mm(points[(at + 1) % points.len()])];
                    best = best.min(between([a, b], edge));
                    if best <= 0.0 {
                        return 0.0;
                    }
                }
            }
        }
        best
    }
}

/// The layers of a part and what of them is looked at often.
struct Beside<'a> {
    layers: &'a [Layer<'a>],
    grounds: Vec<Ground<'a>>,
    settings: &'a StabilizerSettings,
}

/// What is to stand beside a part (`Plan`).
#[derive(Clone, Debug, Default)]
pub(crate) struct Plan {
    pub(crate) struts: Vec<Strut>,
    pub(crate) pillars: Vec<Pillar>,
    pub(crate) braces: Vec<Brace>,
    /// The pillar each strut meets.
    pub(crate) pillar_of: Vec<usize>,
}

impl Plan {
    /// The struts with the pillars they come down onto (`plan_from_struts`).
    fn of(struts: Vec<Strut>, column: bool) -> Self {
        let mut plan = Self::default();
        for strut in &struts {
            let at = strut.pillar();
            let known =
                (plan.pillars.iter()).position(|own| length(less(own.at, at)) < SAME_PILLAR);
            match known {
                Some(own) => {
                    let pillar = &mut plan.pillars[own];
                    pillar.top = pillar.top.max(strut.meets());
                }
                None => plan.pillars.push(Pillar {
                    at,
                    way: strut.way,
                    top: strut.meets(),
                    column,
                }),
            }
            (plan.pillar_of).push(known.unwrap_or(plan.pillars.len() - 1));
        }
        plan.struts = struts;
        plan
    }

    /// The heights at which a pillar is held: the bed, its struts and the
    /// ends of its braces (`pillar_ties`).
    pub(crate) fn ties(&self, pillar: usize) -> Vec<f64> {
        let struts = (self.struts.iter().zip(&self.pillar_of))
            .filter(|(_, own)| **own == pillar)
            .map(|(strut, _)| strut.meets());
        let braces = self.braces.iter().flat_map(|brace| {
            let lower = (brace.lower == pillar).then_some(brace.from_z);
            let upper = (brace.upper == pillar).then(|| brace.top());
            lower.into_iter().chain(upper)
        });
        let top = self.pillars[pillar].top.max(0.0);
        let mut ties: Vec<f64> = (std::iter::once(0.0).chain(struts).chain(braces))
            .map(|z| z.clamp(0.0, top))
            .collect();
        ties.sort_by(f64::total_cmp);
        ties.dedup_by(|b, a| (*b - *a).abs() < EPSILON);
        ties
    }

    /// The longest stretch of a pillar that nothing holds
    /// (`longest_unbraced`).
    pub(crate) fn longest_free(&self, pillar: usize) -> f64 {
        (self.ties(pillar).windows(2))
            .map(|pair| pair[1] - pair[0])
            .fold(0.0, f64::max)
    }
}

/// Where struts, pillars and braces stand (`plan_stabilizers`), for the
/// `painted` spots and, unless only those are asked for, in rings.
pub(crate) fn plan(
    layers: &[Layer<'_>],
    settings: &StabilizerSettings,
    painted: &[Spot],
    report: &mut StabilizerReport,
) -> Plan {
    if layers.len() < 2 {
        return Plan::default();
    }
    let part = Beside {
        layers,
        grounds: (layers.iter())
            .map(|layer| Ground::new(layer.islands))
            .collect(),
        settings,
    };
    let struts = part.struts(painted, report);
    let mut plan = Plan::of(struts, settings.shape == Shape::Column);
    if settings.braced {
        part.brace(&mut plan);
    }
    if settings.shape == Shape::Auto {
        part.widen(&mut plan);
    }
    report.struts = plan.struts.len();
    report.pillars = plan.pillars.len();
    report.columns = plan.pillars.iter().filter(|own| own.column).count();
    report.braces = plan.braces.len();
    plan
}

impl Beside<'_> {
    /// The struts, those of the rings first (`plan_struts`).
    fn struts(&self, painted: &[Spot], report: &mut StabilizerReport) -> Vec<Strut> {
        let settings = self.settings;
        let mut struts: Vec<Strut> = Vec::new();
        if settings.auto {
            let contacts = around(self.layers, settings);
            struts.extend((contacts.iter()).filter_map(|contact| self.strut(contact, contact.way)));
        }
        let same = settings.tip.max(1.0);
        for spot in painted {
            let Some(contact) = contact_of(self.layers, spot) else {
                report.unreachable.push(spot.at);
                continue;
            };
            // One that touches there already will do.
            let served = struts.iter().any(|strut| {
                (strut.tip_z - contact.z).abs() < same && length(less(strut.tip, contact.at)) < same
            });
            if served {
                continue;
            }
            // Straight out, and then turned further and further to either
            // side, past what is in the way; onto the bed in any case.
            let turned = [0, 15, -15, 30, -30, 45, -45, 60, -60];
            let strut = (turned.into_iter()).find_map(|degrees: i32| {
                let (sin, cos) = f64::from(degrees).to_radians().sin_cos();
                let [x, y] = contact.way;
                self.strut(&contact, [x * cos - y * sin, x * sin + y * cos])
                    .filter(|strut| strut.meets() >= 0.0)
            });
            match strut {
                Some(strut) => struts.push(strut),
                None => (report.unreachable).push([contact.at[0], contact.at[1], contact.z]),
            }
        }
        struts
    }

    /// The shortest strut from `contact` along `way` whose pillar has a clear
    /// way down to the bed and that keeps off the part itself (`fit_strut`).
    fn strut(&self, contact: &Contact, way: Vec2) -> Option<Strut> {
        let settings = self.settings;
        let column = settings.shape == Shape::Column;
        // Checked as if it went up to the part's top: another strut may need
        // it taller.
        let top = cut_at(highest(self.layers)?);
        let mut run = settings.radius + settings.clearance.max(settings.gap + 0.5);
        while run <= settings.longest + EPSILON {
            let strut = Strut {
                tip: contact.at,
                way,
                tip_z: contact.z,
                run,
            };
            let at = strut.pillar();
            let fits = (self
                .layers
                .iter()
                .zip(&self.grounds)
                .take(contact.layer + 1))
            .all(|(layer, ground)| {
                let z = cut_at(layer);
                if z <= strut.meets() + EPSILON {
                    return !self.touches(ground, at, way, column, z, top);
                }
                // Beside the strut the part draws back at least half as
                // fast as the strut goes down: a wall at 30 degrees to it
                // does just that, whichever way its points are rounded.
                let below = contact.z - z;
                let on = strut.at(z);
                let half = 0.5 * below;
                below <= settings.tip || ground.distance_to(on, on, half) >= half - EPSILON
            });
            if fits {
                return Some(strut);
            }
            run += 0.5;
        }
        None
    }

    /// Whether a pillar at `at` that ends at `top` is nearer to the part than
    /// it may be at height `z` (`pillar_hits`).
    fn touches(
        &self,
        ground: &Ground<'_>,
        at: Vec2,
        way: Vec2,
        column: bool,
        z: f64,
        top: f64,
    ) -> bool {
        let settings = self.settings;
        let off = settings.taper(z, top) + settings.clearance - SLACK;
        if column {
            let frame = Frame::new(at, way, settings);
            let need = frame.corner + off;
            return frame.distance(ground, need) < need;
        }
        let need = settings.radius + off;
        ground.distance_to(at, at, need) < need
    }

    /// The layers cut from `low` to `high` (`layer_range`).
    fn cut_within(&self, low: f64, high: f64) -> impl Iterator<Item = (f64, &Ground<'_>)> {
        (self.layers.iter().map(cut_at).zip(&self.grounds))
            .skip_while(move |(z, _)| *z < low)
            .take_while(move |(z, _)| *z <= high)
    }

    /// Whether a brace keeps off the part (`brace_clear`): on a layer it lies
    /// within its radius of a short piece of its middle line.
    fn is_clear(&self, brace: &Brace) -> bool {
        let need = brace.radius + self.settings.clearance - SLACK;
        let half = (SQRT_2 - 1.0) * brace.radius;
        let (span, way) = (brace.span(), brace.way());
        let [low, high] = brace.heights();
        self.cut_within(low, high).all(|(z, ground)| {
            let on = z - brace.from_z;
            let at = |on: f64| plus(brace.from, times(way, on.clamp(0.0, span)));
            ground.distance_to(at(on - half), at(on + half), need) >= need
        })
    }

    /// Ties pillars to one another with diagonals wherever one stands free
    /// for longer than it may (`place_braces`): one to a stretch, that ends
    /// or begins at the top of what it may stand free, or lower where the
    /// part is in the way. As the stretches over it are braced in turn that
    /// makes a zigzag.
    fn brace(&self, plan: &mut Plan) {
        let settings = self.settings;
        let (count, radius) = (plan.pillars.len(), settings.radius);
        // Its lower end keeps off the bed and the foot.
        let lowest = SQRT_2 * radius + 0.5;
        const STEP: f64 = 0.5;
        // From the nearest on; those that are as good as one need none.
        let mut near: Vec<Vec<(f64, usize)>> = vec![Vec::new(); count];
        for a in 0..count {
            for b in a + 1..count {
                let (one, other) = (&plan.pillars[a], &plan.pillars[b]);
                let apart = length(less(one.at, other.at));
                if apart <= settings.span + EPSILON
                    && apart >= 2.0 * radius + 1.0
                    && one.top > lowest
                    && other.top > lowest
                {
                    near[a].push((apart, b));
                    near[b].push((apart, a));
                }
            }
        }
        // Those as near as one another to the micron in the order of their
        // rings: rounding is not to choose between them.
        for near in &mut near {
            near.sort_by_key(|(apart, other)| ((apart * 1000.0).round() as i64, *other));
        }
        let mut ties: Vec<Vec<f64>> = (0..count).map(|pillar| plan.ties(pillar)).collect();
        let key = |pillar: usize, from: f64, to: f64| {
            let at = |z: f64| (z * 1000.0).round() as i64;
            (pillar, at(from), at(to))
        };
        let mut failed: HashSet<(usize, i64, i64)> = HashSet::new();
        while plan.braces.len() < MOST_BRACES {
            // The lowest stretch that is too long.
            let mut lowest_free: Option<(usize, f64, f64)> = None;
            for (pillar, ties) in ties.iter().enumerate() {
                if near[pillar].is_empty() {
                    continue;
                }
                let free = (ties.windows(2))
                    .map(|pair| (pair[0], pair[1]))
                    .find(|(a, b)| {
                        b - a > settings.free + EPSILON && !failed.contains(&key(pillar, *a, *b))
                    });
                if let Some((from, to)) = free
                    && lowest_free.is_none_or(|(_, least, _)| from < least - EPSILON)
                {
                    lowest_free = Some((pillar, from, to));
                }
            }
            let Some((pillar, from, to)) = lowest_free else {
                break;
            };
            let heights = || {
                let first = (from + settings.free).min(to - STEP);
                (0..)
                    .map(move |step| first - STEP * f64::from(step))
                    .take_while(move |z| *z >= from + STEP - EPSILON)
            };
            let between = |lower: usize, upper: usize, from_z: f64| Brace {
                lower,
                upper,
                from: plan.pillars[lower].at,
                to: plan.pillars[upper].at,
                from_z,
                radius,
            };
            let free = |brace: &Brace| {
                let pair =
                    |brace: &Brace| (brace.lower.min(brace.upper), brace.lower.max(brace.upper));
                !(plan.braces.iter()).any(|own| {
                    pair(own) == pair(brace)
                        && brace.from_z < own.top() - EPSILON
                        && own.from_z < brace.top() - EPSILON
                }) && self.is_clear(brace)
            };
            // Up from this pillar first, wherever in the stretch: it ends
            // higher up on the other, which mostly needs a tie there too.
            let up = heights().find_map(|z| {
                (near[pillar].iter()).find_map(|(apart, other)| {
                    let fits = z >= lowest && z + apart <= plan.pillars[*other].top + EPSILON;
                    fits.then(|| between(pillar, *other, z)).filter(free)
                })
            });
            let brace = up.or_else(|| {
                heights().find_map(|z| {
                    (near[pillar].iter()).find_map(|(apart, other)| {
                        let foot = z - apart;
                        let fits = foot >= lowest && foot <= plan.pillars[*other].top + EPSILON;
                        fits.then(|| between(*other, pillar, foot)).filter(free)
                    })
                })
            });
            match brace {
                Some(brace) => {
                    for (pillar, z) in [(brace.lower, brace.from_z), (brace.upper, brace.top())] {
                        let ties = &mut ties[pillar];
                        ties.insert(ties.partition_point(|tie| *tie <= z), z);
                    }
                    plan.braces.push(brace);
                }
                None => {
                    failed.insert(key(pillar, from, to));
                }
            }
        }
    }

    /// Makes columns of tall pillars that stand by themselves or are free for
    /// longer than they may, where there is room for one (`auto_columns`).
    fn widen(&self, plan: &mut Plan) {
        let settings = self.settings;
        for index in 0..plan.pillars.len() {
            let pillar = plan.pillars[index];
            if pillar.column || pillar.top < settings.column_from - EPSILON || pillar.top <= 0.0 {
                continue;
            }
            let alone = !(plan.pillars.iter().enumerate()).any(|(other, own)| {
                other != index && length(less(own.at, pillar.at)) <= settings.span + EPSILON
            });
            if !alone && plan.longest_free(index) <= settings.free + EPSILON {
                continue;
            }
            plan.pillars[index].column =
                (self.cut_within(-1.0, pillar.top + EPSILON)).all(|(z, ground)| {
                    !self.touches(ground, pillar.at, pillar.way, true, z, pillar.top)
                });
        }
    }
}

/// What of `plan` there is on every layer (`slice_plan`): pillars and braces
/// up to the part, struts up to the gap before it, or to its very outline, so
/// that a tip touches it and is not one with it.
pub(crate) fn slice(
    layers: &[Layer<'_>],
    settings: &StabilizerSettings,
    plan: &Plan,
) -> Result<Vec<Vec<ExPolygon>>, SupportError> {
    use rayon::prelude::*;
    let struts: Vec<Strut> = (plan.struts.iter())
        .map(|strut| strut.set_back(settings.gap))
        .collect();
    layers
        .par_iter()
        .map(|layer| {
            let z = cut_at(layer);
            let mut standing: Vec<ExPolygon> = (plan.pillars.iter())
                .filter(|pillar| z <= pillar.top + EPSILON)
                .map(|pillar| pillar.section(z, settings))
                .collect();
            for brace in &plan.braces {
                let [low, high] = brace.heights();
                if z < low - EPSILON || z > high + EPSILON {
                    continue;
                }
                let (way, radius) = (brace.way(), brace.radius);
                let at = plus(brace.from, times(way, z - brace.from_z));
                standing.extend(edge_clip::intersection(
                    &[ellipse(at, way, SQRT_2 * radius, radius)],
                    &[strip(brace.from, way, brace.span(), 4.0 * radius)],
                )?);
            }
            let mut leaning = Vec::new();
            for strut in &struts {
                // It goes on beside its pillar until its underside comes out
                // of that, up to the pillar's middle and no further.
                if z > strut.tip_z + EPSILON || z < strut.meets() - settings.radius {
                    continue;
                }
                let tip = 0.5 * settings.tip;
                let down = ((strut.tip_z - z) / strut.run).clamp(0.0, 1.0);
                let radius = tip + (settings.radius - tip) * down;
                let size = 4.0 * (strut.run + settings.radius);
                leaning.extend(edge_clip::intersection(
                    &[ellipse(strut.at(z), strut.way, SQRT_2 * radius, radius)],
                    &[strip(
                        strut.pillar(),
                        times(strut.way, -1.0),
                        2.0 * size,
                        size,
                    )],
                )?);
            }
            let part = layer.islands;
            let mut own = match standing.is_empty() {
                true => standing,
                false => edge_clip::difference(&whole(standing)?, part)?,
            };
            if !leaning.is_empty() {
                let grown;
                let part = match settings.gap > 0.0 {
                    true => {
                        grown = edge_clip::offset_by(part, distance(settings.gap), Join::MITER)?;
                        &grown[..]
                    }
                    false => part,
                };
                own.extend(edge_clip::difference(&whole(leaning)?, part)?);
            }
            whole(own)
        })
        .collect()
}

/// Where on each layer of `slices` infill is laid within the walls
/// (`sparse_infill_areas`): where what is inside them is a few lines across,
/// and is so on the layers under and over it too, which leaves every body its
/// solid bottom and top.
pub(crate) fn sparse(
    slices: &[Vec<ExPolygon>],
    settings: &StabilizerSettings,
    line_width: f64,
    spacing: f64,
) -> Result<Vec<Vec<ExPolygon>>, SupportError> {
    let mut found = vec![Vec::new(); slices.len()];
    if settings.walls == 0 || settings.density >= 0.999 {
        return Ok(found);
    }
    let inset = distance(line_width + (settings.walls - 1) as f64 * spacing);
    let narrow = distance(0.5 * LEAST_LINES * spacing);
    let mut wide: Vec<Vec<ExPolygon>> = Vec::with_capacity(slices.len());
    for slice in slices {
        let mut inside = match slice.is_empty() {
            true => Vec::new(),
            false => edge_clip::offset_by(slice, -inset, Join::MITER)?,
        };
        let mut kept = Vec::with_capacity(inside.len());
        for piece in inside.drain(..) {
            let own = std::slice::from_ref(&piece);
            if !edge_clip::offset_by(own, -narrow, Join::MITER)?.is_empty() {
                kept.push(piece);
            }
        }
        wide.push(kept);
    }
    for index in SOLID_BELOW..slices.len().saturating_sub(SOLID_ABOVE) {
        let mut own = wide[index].clone();
        for (at, other) in (wide.iter().enumerate())
            .take(index + SOLID_ABOVE + 1)
            .skip(index - SOLID_BELOW)
        {
            if own.is_empty() {
                break;
            }
            if at != index {
                own = edge_clip::intersection(&own, other)?;
            }
        }
        found[index] = own;
    }
    Ok(found)
}

#[cfg(test)]
mod tests;
