//! Brim fins: low cones on the bed at the corners of a part's first layer,
//! which lift first, a gap off the part and tied to it on every layer by
//! webs, lines across the gap (a port of the reference's
//! Support/BrimFins.cpp).
//!
//! They stand where the outline turns sharply enough, and where a brim ear
//! is put by hand. Bent away from the part, a fin comes off with its webs.

use edge_clip::Nearby;
use edge_config::{ConfigError, Settings};
use edge_geom::{ExPolygon, Polygon};

use super::{
    EPSILON, Fin, Layer, Slice, TINE_MAX_EXTRA_SPAN, Vec2, area_and_middle, bridge, clearance, dot,
    grown_obstacles, in_mm, length, less, placed, plus, times, unit, upright, whole,
};
use crate::tree::geometry::contains;
use crate::{SupportError, along};

/// A fin that loses more than this share of its foot to something else is
/// left out (`MIN_FOOT_SHARE`).
const LEAST_FOOT: f64 = 0.5;
/// How wide a fin is at its top at least, from its middle in mm
/// (`TOP_RADIUS`).
const TOP: f64 = 1.5;
/// An ear put by hand makes a fin of its own size, within these
/// (`POINT_RADIUS_MIN`, `POINT_RADIUS_MAX`).
const EAR_SIZES: (f64, f64) = (2.0, 20.0);
/// One this near a corner, or this share of its radius, is that corner's
/// (`POINT_SNAP_MIN`, `POINT_SNAP_SHARE`).
const EAR_NEAR: f64 = 2.0;
const EAR_NEAR_SHARE: f64 = 0.5;
/// Two on the outline closer than this are one (`POINT_MERGE`).
const EAR_SAME: f64 = 0.5;

/// How brim fins are to be (`BrimFinSettings`). Lengths are in mm.
#[derive(Clone, Debug, PartialEq)]
pub struct BrimFinSettings {
    /// At the corners by themselves, beside the ears put by hand; otherwise
    /// at those alone.
    pub(crate) auto: bool,
    /// Of a fin's foot, from the corner.
    pub(crate) radius: f64,
    pub(crate) height: f64,
    /// Between fin and part. At none a fin touches the part and has no webs.
    pub(crate) gap: f64,
    /// Between a web's end and the part.
    pub(crate) web_gap: f64,
    /// How far a web goes on into the part where that is none: for a fin
    /// that is to be one with it (`beside::bake`).
    pub(crate) web_into: f64,
    /// How thick a web is; 0 is one line.
    pub(crate) web_width: f64,
    /// The widest corner there is a fin at, in degrees.
    pub(crate) corner_angle: f64,
    /// Corners rounded by no more count.
    pub(crate) corner_radius: f64,
    /// The most there are round an island; 0 is one at each corner.
    pub(crate) count: usize,
    /// A web into the corner's tip, and one square to each side of it, so
    /// far from the tip.
    pub(crate) tip_web: bool,
    pub(crate) side_webs: bool,
    pub(crate) aside: f64,
    /// A support line's, once it is known ([`Self::laid_with`]).
    pub(crate) line_width: f64,
}

impl BrimFinSettings {
    /// What `settings` ask of brim fins, `None` where there are to be none.
    pub fn from_settings(settings: &Settings) -> Result<Option<Self>, ConfigError> {
        let auto = match settings.text("brim_fins") {
            None | Some("off" | "0") => return Ok(None),
            Some(mode) => matches!(mode, "auto" | "1"),
        };
        let within =
            |key: &str, default: f64, (least, most): (f64, f64)| -> Result<f64, ConfigError> {
                Ok(settings.float(key)?.unwrap_or(default).clamp(least, most))
            };
        let layout = settings.text("brim_fin_web_layout");
        Ok(Some(Self {
            auto,
            radius: within("brim_fin_radius", 6.0, (2.0, 20.0))?,
            height: within("brim_fin_height", 2.0, (0.4, 10.0))?,
            gap: within("brim_fin_gap", 0.2, (0.0, 1.0))?,
            web_gap: within("brim_fin_web_gap", 0.0, (0.0, 0.3))?,
            web_into: 0.0,
            web_width: within("brim_fin_web_width", 0.0, (0.0, 2.0))?,
            corner_angle: within("brim_fin_corner_angle", 125.0, (0.0, 180.0))?,
            corner_radius: within("brim_fin_corner_radius", 2.0, (0.0, 10.0))?,
            count: within("brim_fin_count", 0.0, (0.0, 1e6))? as usize,
            tip_web: !matches!(layout, Some("side" | "1")),
            side_webs: matches!(layout, Some("side" | "both" | "1" | "2")),
            aside: within("brim_fin_web_offset", 1.5, (0.5, 10.0))?,
            line_width: 0.42,
        }))
    }

    /// The same, for lines this wide.
    pub(crate) fn laid_with(&self, line_width: f64) -> Self {
        Self {
            line_width: if line_width > EPSILON {
                line_width
            } else {
                0.42
            },
            ..self.clone()
        }
    }

    /// How many lines a web is, side by side.
    fn beads(&self) -> usize {
        match self.web_width <= self.line_width + EPSILON {
            true => 1,
            false => ((self.web_width / self.line_width).round() as usize).max(1),
        }
    }

    /// How far past its end a web needs the fin to be, to begin within it on
    /// the top layer too.
    fn hold(&self) -> f64 {
        self.gap + 2.0 * self.line_width + 0.1
    }

    /// (`effective_top_radius`.)
    fn top(&self) -> f64 {
        let need = match self.side_webs && self.gap > EPSILON {
            true => self.aside.hypot(self.hold()),
            false => self.hold(),
        };
        TOP.max(need).min(self.radius)
    }
}

/// What came of the brim fins of a part (`BrimFinReport`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BrimFinReport {
    /// There are to be some and none are, for the part stands on a raft.
    pub on_raft: bool,
    /// How many there were to be, how many stand, and how many were left out
    /// as something else takes too much of their foot.
    pub planned: usize,
    pub standing: usize,
    pub lost: usize,
    /// The lines of webs, and those left out, for the part draws away from
    /// the fin there or something else is in the way.
    pub webs: usize,
    pub webs_lost: usize,
    /// How far they reach past the part's own bounds, in mm.
    pub beyond: f64,
    /// What they and their webs cover of the bed, where the part lies.
    pub foot: Vec<ExPolygon>,
}

/// A corner of an outline (`Corner`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Corner {
    /// Its tip, or where the sides of a rounded one would meet.
    pub(crate) tip: Vec2,
    /// The way of the side that leads into it, counterclockwise round the
    /// part, and of the one that leads out.
    into: Vec2,
    out: Vec2,
    /// Straight out of the part between them.
    pub(crate) away: Vec2,
    /// How far along the outline it is.
    along: f64,
}

/// A line of webs: from `end`, on the part's outline, out along `way`. One
/// at a corner's tip is measured on its middle line alone: the gap is wider
/// there, and the fin's sides reach past the tip beside it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Web {
    pub(crate) end: Vec2,
    pub(crate) way: Vec2,
    pub(crate) tip: bool,
}

/// A fin: its foot is what of a circle lies outside the part.
#[derive(Clone, Debug)]
pub(crate) struct Site {
    pub(crate) middle: Vec2,
    pub(crate) radius: f64,
    pub(crate) webs: Vec<Web>,
}

fn cross(a: Vec2, b: Vec2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

/// Out of the part, square to a way counterclockwise round it.
fn outward(way: Vec2) -> Vec2 {
    [way[1], -way[0]]
}

/// The corners of `contour` that stick out by at least 180 degrees less
/// `widest`, sharp or rounded by no more than `radius` mm
/// (`detect_corners`).
pub(crate) fn corners(contour: &Polygon, widest: f64, radius: f64) -> Vec<Corner> {
    let mut points = contour.points.clone();
    if points.len() < 3 {
        return Vec::new();
    }
    if !contour.is_ccw() {
        points.reverse();
    }
    points.push(points[0]);
    let mut points = edge_clip::douglas_peucker(&points, 0.01 / 1e-6);
    if points.len() < 4 {
        return Vec::new();
    }
    points.pop();
    let count = points.len();
    let at: Vec<Vec2> = points.into_iter().map(in_mm).collect();
    let before = |index: usize| (index + count - 1) % count;
    let after = |index: usize| (index + 1) % count;
    let edges: Vec<Vec2> = (0..count)
        .map(|index| less(at[after(index)], at[index]))
        .collect();
    let long: Vec<f64> = edges.iter().map(|edge| length(*edge)).collect();
    let mut along = vec![0.0; count];
    for index in 1..count {
        along[index] = along[index - 1] + long[index - 1];
    }
    let round = along[count - 1] + long[count - 1];
    // A corner is between two straight sides. A side is an edge longer than
    // any chord of a rounding that counts, so that neither the chords of a
    // rounded corner nor those of a finely cut curve are any. What is round
    // or too small to have sides has no corner.
    let side = 2.0 * radius + 0.1;
    let least = (180.0 - widest).to_radians().max(1.0_f64.to_radians());
    let turn = |index: usize| {
        let (a, b) = (edges[before(index)], edges[index]);
        match length(a) > 0.0 && length(b) > 0.0 {
            true => cross(a, b).atan2(dot(a, b)),
            false => 0.0,
        }
    };
    let sides: Vec<usize> = (0..count).filter(|index| long[*index] >= side).collect();
    let mut found = Vec::new();
    for (index, own) in sides.iter().enumerate() {
        // From the end of one side to the start of the next: the same point
        // at a sharp corner.
        let first = after(*own);
        let last = sides[(index + 1) % sides.len()];
        let bends: Vec<usize> = std::iter::successors(Some(first), |at| Some(after(*at)))
            .take((last + count - first) % count + 1)
            .collect();
        let chords = &bends[..bends.len() - 1];
        let turned: f64 = bends.iter().map(|at| turn(*at)).sum();
        let span: f64 = chords.iter().map(|at| long[*at]).sum();
        // Turned far enough, and within the arc a rounding would take.
        if turned < least || span > radius * turned * 1.05 + 0.05 {
            continue;
        }
        let (into, out) = (unit(edges[before(first)]), unit(edges[last]));
        // Halfway round it, which is also the tip of a hairpin whose sides
        // are too near parallel to meet.
        let mut left = 0.5 * span;
        let mut middle = (at[first], along[first]);
        for chord in chords {
            if left <= long[*chord] {
                middle.1 += left;
                if long[*chord] > 0.0 {
                    middle.0 = plus(at[*chord], times(edges[*chord], left / long[*chord]));
                }
                break;
            }
            left -= long[*chord];
            middle.1 += long[*chord];
        }
        let mut tip = middle.0;
        let square = cross(into, out);
        if !chords.is_empty() && square.abs() > 10.0_f64.to_radians().sin() {
            let on = cross(less(at[last], at[first]), out) / square;
            if (0.0..=span + side).contains(&on) {
                tip = plus(at[first], times(into, on));
            }
        }
        let between = less(into, out);
        found.push(Corner {
            tip,
            into,
            out,
            away: match length(between) > 1e-6 {
                true => unit(between),
                false => outward(into),
            },
            along: middle.1 % round,
        });
    }
    found.sort_by(|a, b| a.along.total_cmp(&b.along));
    found
}

/// The fin at a corner (`corner_site`, `webs_for`).
fn at_corner(corner: &Corner, radius: f64, settings: &BrimFinSettings) -> Site {
    let mut webs = Vec::new();
    if settings.gap > EPSILON {
        if settings.tip_web {
            webs.push(Web {
                end: corner.tip,
                way: corner.away,
                tip: true,
            });
        }
        if settings.side_webs {
            let sides = [
                (times(corner.into, -settings.aside), corner.into),
                (times(corner.out, settings.aside), corner.out),
            ];
            webs.extend(sides.map(|(off, side)| Web {
                end: plus(corner.tip, off),
                way: outward(side),
                tip: false,
            }));
        }
    }
    Site {
        middle: corner.tip,
        radius,
        webs,
    }
}

/// An island's outline, counterclockwise, with its corners and which of them
/// have a fin by themselves (`IslandCorners`).
struct Island {
    contour: Vec<Vec2>,
    corners: Vec<Corner>,
    chosen: Vec<usize>,
}

impl Island {
    fn new(island: &ExPolygon, settings: &BrimFinSettings) -> Self {
        let mut contour = island.contour.clone();
        if !contour.is_ccw() {
            contour.points.reverse();
        }
        let corners = corners(&contour, settings.corner_angle, settings.corner_radius);
        let mut chosen: Vec<usize> = (0..corners.len()).collect();
        if settings.count > 0 && corners.len() > settings.count {
            // The one furthest from the middle, which lifts most, and the
            // others spread along the outline from there.
            let solid = ExPolygon {
                contour: contour.clone(),
                holes: Vec::new(),
            };
            let (_, middle) = area_and_middle(std::slice::from_ref(&solid));
            let off = |corner: &Corner| {
                let off = less(corner.tip, middle);
                dot(off, off)
            };
            let mut furthest = &corners[0];
            for corner in &corners[1..] {
                if off(corner) > off(furthest) + 1e-6 {
                    furthest = corner;
                }
            }
            let spots: Vec<along::Spot> = (corners.iter())
                .map(|corner| along::Spot {
                    at: placed(corner.tip),
                    along: corner.along,
                })
                .collect();
            let target = in_mm(placed(furthest.tip));
            let round = contour.perimeter_mm();
            chosen = along::pick(&spots, round, target, settings.count, 0.1, |_| true);
            chosen.sort_unstable();
        }
        Self {
            contour: contour.points.into_iter().map(in_mm).collect(),
            corners,
            chosen,
        }
    }

    /// The nearest place on the outline to `at`: how far off it is, on which
    /// edge, how far along that from 0 to 1, and where.
    fn nearest(&self, at: Vec2) -> Option<(f64, usize, f64, Vec2)> {
        let count = self.contour.len();
        let mut best: Option<(f64, usize, f64, Vec2)> = None;
        for index in 0..count {
            let from = self.contour[index];
            let edge = less(self.contour[(index + 1) % count], from);
            let square = dot(edge, edge);
            let on = match square > 0.0 {
                true => (dot(less(at, from), edge) / square).clamp(0.0, 1.0),
                false => 0.0,
            };
            let place = plus(from, times(edge, on));
            let off = length(less(at, place));
            if best.is_none_or(|(least, ..)| off < least) {
                best = Some((off, index, on, place));
            }
        }
        best
    }

    /// Straight out of the part at a place on an edge, between both edges at
    /// a point they share.
    fn outward(&self, index: usize, on: f64) -> Vec2 {
        let count = self.contour.len();
        let of = |index: usize| {
            let edge = less(self.contour[(index + 1) % count], self.contour[index]);
            match length(edge) > 0.0 {
                true => outward(unit(edge)),
                false => [1.0, 0.0],
            }
        };
        let own = of(index);
        let both = if on <= 0.0 {
            plus(own, of((index + count - 1) % count))
        } else if on >= 1.0 {
            plus(own, of((index + 1) % count))
        } else {
            own
        };
        if length(both) > 1e-9 { unit(both) } else { own }
    }
}

/// Where fins are to stand round `islands`, the part's first layer, with
/// `ears` put by hand, each a place and a radius
/// (`plan_brim_fins_with_points`).
pub(crate) fn plan(
    islands: &[ExPolygon],
    settings: &BrimFinSettings,
    ears: &[(Vec2, f64)],
) -> Vec<Site> {
    let islands: Vec<Island> = (islands.iter())
        .map(|island| Island::new(island, settings))
        .collect();
    let mut by_hand: std::collections::BTreeMap<(usize, usize), f64> = Default::default();
    let mut on_sides: Vec<Site> = Vec::new();
    for (at, radius) in ears {
        let radius = radius.clamp(EAR_SIZES.0, EAR_SIZES.1);
        let mut nearest: Option<(usize, (f64, usize, f64, Vec2))> = None;
        for (index, island) in islands.iter().enumerate() {
            if let Some(found) = island.nearest(*at)
                && nearest.is_none_or(|(_, (least, ..))| found.0 < least)
            {
                nearest = Some((index, found));
            }
        }
        let Some((index, (_, edge, on, place))) = nearest.filter(|(_, (off, ..))| *off <= radius)
        else {
            continue;
        };
        // One near a corner is that corner's.
        let mut near = radius.min(EAR_NEAR.max(EAR_NEAR_SHARE * radius));
        let mut own = None;
        for (corner, found) in islands[index].corners.iter().enumerate() {
            let off = length(less(found.tip, *at));
            if off <= near {
                near = off;
                own = Some(corner);
            }
        }
        if let Some(corner) = own {
            let held = by_hand.entry((index, corner)).or_insert(radius);
            *held = held.max(radius);
            continue;
        }
        let there = |site: &&mut Site| length(less(site.middle, place)) < EAR_SAME;
        if let Some(same) = on_sides.iter_mut().find(there) {
            same.radius = same.radius.max(radius);
            continue;
        }
        let web = Web {
            end: place,
            way: islands[index].outward(edge, on),
            tip: false,
        };
        on_sides.push(Site {
            middle: place,
            radius,
            webs: Vec::from_iter((settings.gap > EPSILON).then_some(web)),
        });
    }
    let mut sites = Vec::new();
    for (index, island) in islands.iter().enumerate() {
        for (corner, own) in island.corners.iter().enumerate() {
            let radius = match by_hand.get(&(index, corner)) {
                Some(radius) => *radius,
                None if settings.auto && island.chosen.binary_search(&corner).is_ok() => {
                    settings.radius
                }
                None => continue,
            };
            sites.push(at_corner(own, radius, settings));
        }
    }
    sites.extend(on_sides);
    sites
}

/// Where a ray from `end` along `way` last lies in `regions`, looked at every
/// `step` mm from `from` to `to`, once it has been in them.
fn within(
    regions: &[ExPolygon],
    end: Vec2,
    way: Vec2,
    (from, to, step): (f64, f64, f64),
) -> Option<f64> {
    let mut last = None;
    let mut at = from;
    while at <= to + EPSILON {
        if contains(regions, placed(plus(end, times(way, at)))) {
            last = Some(at);
        } else if last.is_some() {
            break;
        }
        at += step;
    }
    last
}

/// How far behind its end the ray of a web begins: `back`, but not past the
/// far side of a thin part, where the fin itself reaches round to
/// (`ray_start_back`).
fn begins(part: &[ExPolygon], web: &Web, back: f64) -> f64 {
    let behind = times(web.way, -1.0);
    within(part, web.end, behind, (0.05, back, 0.05)).map_or(back, |inside| inside.min(back))
}

/// How far within the part a web's end lies along its way: on the middle
/// line, at a hairpin (`anchor_depth`).
fn depth(part: &[ExPolygon], web: &Web, most: f64) -> f64 {
    // Only from the first step on.
    let first = placed(plus(web.end, times(web.way, 0.05)));
    match contains(part, first) {
        true => within(part, web.end, web.way, (0.05, most, 0.05)).unwrap_or(0.0),
        false => 0.0,
    }
}

/// `at` with `radius` round it, cut finely enough that a foot loses less
/// than a hundredth of a mm.
fn circle(at: Vec2, radius: f64) -> ExPolygon {
    let count = ((std::f64::consts::TAU * radius / 0.5).ceil() as usize).clamp(32, 256);
    let points = (0..count).map(|index| {
        let (sin, cos) = (std::f64::consts::TAU * index as f64 / count as f64).sin_cos();
        placed([at[0] + radius * cos, at[1] + radius * sin])
    });
    ExPolygon {
        contour: Polygon {
            points: points.collect(),
        },
        holes: Vec::new(),
    }
}

fn area(regions: &[ExPolygon]) -> f64 {
    regions.iter().map(ExPolygon::area_mm2).sum()
}

/// Fins whose feet overlap are one, with the webs of all of them
/// (`groups_of`).
fn together(sites: &[Site]) -> Vec<Vec<usize>> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (index, site) in sites.iter().enumerate() {
        let meets = |other: &usize| {
            let other = &sites[*other];
            length(less(site.middle, other.middle)) < site.radius + other.radius
        };
        let mut own = vec![index];
        // The first of those it meets keeps its place.
        let mut place = groups.len();
        for at in (0..groups.len()).rev() {
            if groups[at].iter().any(meets) {
                own.extend(groups.remove(at));
                place = at;
            }
        }
        own.sort_unstable();
        groups.insert(place, own);
    }
    groups
}

/// The fins of `sites` on every layer, with their webs (`brim_fin_slices`):
/// each narrows from its foot to its top, never grows from one layer to the
/// next, and keeps the gap off the part and half a line off `obstacles`.
pub(crate) fn slice(
    layers: &[Layer<'_>],
    settings: &BrimFinSettings,
    sites: &[Site],
    obstacles: &[Vec<ExPolygon>],
    report: &mut BrimFinReport,
) -> Result<Vec<Slice>, SupportError> {
    report.planned = sites.len();
    let mut slices = vec![Slice::default(); layers.len()];
    let Some(ground) = layers.first().filter(|first| !first.islands.is_empty()) else {
        return Ok(slices);
    };
    if sites.is_empty() {
        return Ok(slices);
    }
    let width = settings.line_width;
    let up = (layers.iter())
        .take_while(|layer| layer.top <= settings.height + EPSILON)
        .count()
        .max(1);
    let top = layers[up - 1].top - layers[up - 1].height;
    // Of what is over them only what the gap is kept off counts.
    let over = |layer: &&Layer<'_>| layer.top <= layers[up - 1].top + settings.gap + EPSILON;
    let counting = layers.iter().take_while(over).count().max(up + 1);
    let layers = &layers[..counting.min(layers.len())];
    let clear = clearance(layers, settings.gap, false)?;
    let back = 1.0 + settings.corner_radius;
    // At its top a fin still reaches past where its own webs begin. The gap
    // on the middle line of a web to a corner's tip is as wide as the
    // clearance, which is pointed there, has it.
    let mut tops = Vec::with_capacity(sites.len());
    let mut spans = Vec::with_capacity(sites.len());
    for site in sites {
        let mut own = settings.top();
        let mut span = vec![settings.gap + TINE_MAX_EXTRA_SPAN; site.webs.len()];
        let most = 2.0 * site.radius;
        let reach = |web: &Web, off: f64| {
            let to = plus(web.end, times(web.way, off));
            length(less(to, site.middle))
        };
        for (web, span) in site.webs.iter().zip(&mut span) {
            let depth = depth(ground.islands, web, most);
            own = own.max(reach(web, depth + settings.hold()));
            if web.tip {
                let gap = within(&clear[0], web.end, web.way, (-back, most, 0.01));
                let gap = gap.unwrap_or(0.0).max(0.0);
                own = own.max(reach(web, gap + 2.0 * width + 0.1));
                *span = settings.gap.max(gap) + TINE_MAX_EXTRA_SPAN;
            }
        }
        tops.push(own.min(site.radius));
        spans.push(span);
    }
    // A foot fills no hole or slot of the part it reaches into.
    let filled: Vec<ExPolygon> = (ground.islands.iter())
        .map(|island| ExPolygon {
            contour: island.contour.clone(),
            holes: Vec::new(),
        })
        .collect();
    let filled = edge_clip::union_ex(&filled)?;
    let near = |areas: &[Vec<ExPolygon>]| -> Vec<Nearby> {
        areas.iter().map(|areas| Nearby::new(areas)).collect()
    };
    let keep_off = near(&grown_obstacles(layers.len(), obstacles, width)?);
    let clear_near = near(&clear);
    let sink = if settings.web_gap > EPSILON {
        -settings.web_gap
    } else {
        settings.web_into
    };
    let beads = settings.beads();
    for group in together(sites) {
        let band = |index: usize| -> Result<Option<Vec<ExPolygon>>, SupportError> {
            if index >= up {
                return Ok(None);
            }
            let layer = &layers[index];
            let share = match top > EPSILON {
                true => ((layer.top - layer.height) / top).clamp(0.0, 1.0),
                false => 0.0,
            };
            let circles: Vec<ExPolygon> = (group.iter())
                .map(|at| {
                    let site = &sites[*at];
                    let radius = site.radius - (site.radius - tops[*at]) * share;
                    circle(site.middle, radius)
                })
                .collect();
            let circles = edge_clip::union_ex(&circles)?;
            Ok(Some(edge_clip::difference(&circles, &filled)?))
        };
        // With nothing else in its way.
        let free = match band(0)? {
            Some(foot) => area(&edge_clip::difference(&foot, &clear[0])?),
            None => 0.0,
        };
        let on_bed = |foot: &mut Vec<ExPolygon>| {
            if free <= EPSILON || area(foot) < LEAST_FOOT * free {
                foot.clear();
            }
        };
        let mut stands = false;
        let on_layer = |index: usize, section: Vec<ExPolygon>| {
            stands = true;
            let layer = &layers[index];
            let own = &mut slices[index];
            own.body.extend(section.iter().cloned());
            for (site, spans) in group.iter().map(|at| (&sites[*at], &spans[*at])) {
                for (web, span) in site.webs.iter().zip(spans) {
                    let back = begins(layer.islands, web, back);
                    for bead in 0..beads {
                        let aside = (bead as f64 - 0.5 * (beads - 1) as f64) * width;
                        let across = [-web.way[1], web.way[0]];
                        let reach = back + 2.0 * site.radius + 1.0;
                        // Straight up to any height: the fin ends it.
                        let ray = Fin {
                            origin: plus(
                                plus(web.end, times(web.way, -back)),
                                times(across, aside),
                            ),
                            way: web.way,
                            edge: reach,
                            reach,
                            top: f64::MAX / 4.0,
                            painted: None,
                        };
                        // One to a tip is looked for on its middle line: a
                        // line's width meets the fin's sides beside a sharp
                        // corner before the fin itself.
                        let look = if web.tip { 0.02 } else { 0.5 * width };
                        let line = bridge(&ray, layer, &section, width, sink, look, *span)?;
                        match line {
                            Some((line, area))
                                if (keep_off[index].within(std::slice::from_ref(&area))?)
                                    .is_empty() =>
                            {
                                own.tines.push(line);
                                own.tine_areas.push(area);
                                report.webs += 1;
                            }
                            _ => report.webs_lost += 1,
                        }
                    }
                }
            }
            Ok(section)
        };
        upright(width, &clear_near, &keep_off, None, band, on_bed, on_layer)?;
        match stands {
            true => report.standing += group.len(),
            false => report.lost += group.len(),
        }
    }
    for slice in &mut slices {
        slice.body = whole(std::mem::take(&mut slice.body))?;
    }
    if let Some(first) = slices.first() {
        report.foot = whole([first.body.as_slice(), &first.tine_areas].concat())?;
    }
    Ok(slices)
}

#[cfg(test)]
mod tests;
