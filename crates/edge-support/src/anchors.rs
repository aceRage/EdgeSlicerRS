//! Support anchors: tines of the dense layers' material that fill the gap
//! over a support under a few points of a part the bed does not hold, so
//! that the part's first layer is laid onto something it touches (a port of
//! the reference's Support/SupportAnchors.cpp).
//!
//! They stand under the lowest points of a part that floats over the bed or
//! rests on it on next to nothing, and where they are painted. A tine is a
//! dot in the gap over the support, or a bead from the support beside a wall
//! to that wall. They go by what is laid already and change none of it.

use edge_clip::Join;
use edge_config::{ConfigError, Settings};
use edge_extrusion::Flow;
use edge_geom::{ExPolygon, Point2, Polygon, scaled, unscaled};

use crate::along::{self, Spot};
use crate::beside::rings;
use crate::fins::paint::Painted;
use crate::fins::{
    EPSILON, Layer, Vec2, area_and_middle, distance, dot, in_mm, length, less, placed, plus, times,
    unit, whole,
};
use crate::tree::geometry;
use crate::{SupportError, bounds};

/// What a dot widens to on its way down, across in mm
/// (`ANCHOR_SHAFT_DIAMETER`).
const SHAFT: f64 = 2.0;
/// How far over the lowest layer that is held up others may take tines of
/// the same place, in mm (`ANCHOR_FIELD_HEIGHT`).
const FIELD: f64 = 2.0;
/// A part held by less than this, in mm², and by less than this share of its
/// largest layer, is not held by the bed (`ANCHOR_MIN_BED_CONTACT`,
/// `ANCHOR_MIN_BED_SHARE`).
const LEAST_CONTACT: f64 = 25.0;
const LEAST_CONTACT_SHARE: f64 = 0.1;
/// How many layers past the gap the support under a tip is looked for
/// (`ANCHOR_SCAN_EXTRA_LAYERS`).
const DEEPER: usize = 2;
/// A tip that loses more than this share of its disc is none
/// (`ANCHOR_TIP_MIN_SHARE`).
const LEAST_TIP: f64 = 0.5;
/// The shortest ring and the shortest stroke there are, in mm
/// (`ANCHOR_MIN_LOOP_LENGTH`, `ANCHOR_MIN_STROKE`).
const LEAST_RING: f64 = 0.5;
const LEAST_STROKE: f64 = 0.3;
/// Beads are laid on so many layers of a place (`ANCHOR_SIDE_LAYERS`), from
/// its lowest up to so high over it (`ANCHOR_SIDE_SCAN_HEIGHT`), and reach so
/// much further than the gap beside a support (`ANCHOR_SIDE_REACH`), in mm.
const BEAD_LAYERS: usize = 3;
const BEAD_HEIGHT: f64 = 5.0;
const BEAD_REACH: f64 = 1.5;
/// What looks further down than this asks for a dot, the rest for a bead
/// (`ANCHOR_DOWN_FACING`).
const DOWN: f64 = std::f64::consts::FRAC_1_SQRT_2;
/// How much wider than it is painted a patch is taken, in mm
/// (`ANCHOR_PAINT_GROW`).
const PAINT_GROWN: f64 = 0.05;

/// How support anchors are to be (`support_anchor_...`). Lengths are in mm.
#[derive(Clone, Debug, PartialEq)]
pub struct AnchorSettings {
    /// Under a part the bed does not hold by themselves, beside those
    /// painted; otherwise the painted ones alone.
    pub(crate) auto: bool,
    /// Dots under the part, and beads beside it.
    pub(crate) dots: bool,
    pub(crate) beads: bool,
    /// Across, where a dot meets the part.
    pub(crate) tip: f64,
    /// Between a tine and the part.
    pub(crate) gap: f64,
    /// The most there are to a place, and how far apart at least.
    pub(crate) count: usize,
    pub(crate) spacing: f64,
}

impl AnchorSettings {
    /// What `settings` ask of anchors, `None` where there are to be none.
    pub fn from_settings(settings: &Settings) -> Result<Option<Self>, ConfigError> {
        let auto = match settings.text("support_anchors") {
            None | Some("off" | "0") => return Ok(None),
            Some(mode) => matches!(mode, "auto" | "1"),
        };
        let number = |key: &str, default: f64| -> Result<f64, ConfigError> {
            Ok(settings.float(key)?.unwrap_or(default))
        };
        let direction = settings.text("support_anchor_direction");
        let tip = number("support_anchor_tip_diameter", 0.8)?;
        Ok(Some(Self {
            auto,
            dots: !matches!(direction, Some("horizontal" | "1")),
            beads: matches!(direction, Some("horizontal" | "both" | "1" | "2")),
            tip,
            gap: number("support_anchor_gap", 0.0)?,
            count: number("support_anchor_count", 6.0)?.max(1.0) as usize,
            spacing: number("support_anchor_spacing", 5.0)?.max(2.0 * tip),
        }))
    }
}

/// The part that is to be held, and what is laid as support about it.
pub(crate) struct Part<'a> {
    pub(crate) layers: &'a [Layer<'a>],
    /// By layer, what is laid as support beside it.
    pub(crate) covered: &'a [Vec<ExPolygon>],
    /// By layer, how wide a line of the dense layers is.
    pub(crate) lines: &'a [Flow],
    /// What supports keep off the part beside it and under it, in mm.
    pub(crate) beside: f64,
    pub(crate) under: f64,
    /// Whether it is meant to hang over the bed (`floating_gap`).
    pub(crate) lifted: bool,
    /// The patches painted to have anchors.
    pub(crate) painted: &'a [Vec<Painted>],
}

/// One tine (`Tine`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Tine {
    /// Where it meets the part.
    pub(crate) at: Point2,
    /// The layer it holds.
    pub(crate) layer: usize,
    /// Of a dot, what is laid of it on each layer, from the tip down.
    pub(crate) slabs: Vec<(usize, Vec<ExPolygon>)>,
    /// Of a bead, its one or two lines, on the layer it holds.
    pub(crate) beads: Vec<[Point2; 2]>,
    /// Which of the places anchors are asked for it is of.
    site: usize,
}

/// Why a part has anchors by themselves (`SiteKind`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Unheld {
    /// Nothing of it is on the bed.
    Floating,
    /// Next to nothing is.
    Contact,
}

/// Whether the bed does not hold a part, and why (`auto_site_kind`).
pub(crate) fn unheld(layers: &[Layer<'_>], lifted: bool) -> Option<Unheld> {
    let area = |layer: &Layer<'_>| layer.islands.iter().map(ExPolygon::area_mm2).sum::<f64>();
    let first = layers.iter().position(|layer| !layer.islands.is_empty())?;
    if first > 0 && lifted {
        return Some(Unheld::Floating);
    }
    // Of a ball's pole the first layer may have nothing.
    let contact = if first == 0 { area(&layers[0]) } else { 0.0 };
    let largest = layers.iter().map(area).fold(0.0, f64::max);
    (contact < LEAST_CONTACT && contact < LEAST_CONTACT_SHARE * largest).then_some(Unheld::Contact)
}

/// A patch painted to have anchors (`PaintedSite`).
#[derive(Debug, Default)]
struct Patch {
    /// By layer, from the bottom up, what is painted of the underside that
    /// is new on it.
    field: Vec<(usize, Vec<ExPolygon>)>,
    side: Option<Side>,
}

/// The steep part of a painted patch.
#[derive(Debug)]
struct Side {
    /// Its middle, and which way it looks from there.
    at: Vec2,
    way: Vec2,
    /// From where to where it reaches.
    low: f64,
    high: f64,
}

/// Which height layer `index` is cut at.
fn cut_at(layers: &[Layer<'_>], index: usize) -> f64 {
    layers[index].top - 0.5 * layers[index].height
}

impl Patch {
    /// What `painted` asks of a part's `layers` (`painted_anchor_sites`).
    fn of(painted: &[Painted], layers: &[Layer<'_>]) -> Result<Self, SupportError> {
        let heights = |triangle: &Painted| {
            let [a, b, c] = triangle.corners.map(|corner| corner[2]);
            (a.min(b).min(c), a.max(b).max(c))
        };
        let (mut middle, mut way, mut area) = ([0.0; 2], [0.0; 2], 0.0);
        let (mut low, mut high) = (f64::MAX, f64::MIN);
        for steep in painted.iter().filter(|own| own.normal[2] > -DOWN) {
            let at = steep.middle();
            middle = plus(middle, times([at[0], at[1]], steep.area));
            way = plus(way, times([steep.normal[0], steep.normal[1]], steep.area));
            area += steep.area;
            let (from, to) = heights(steep);
            (low, high) = (low.min(from), high.max(to));
        }
        let side = (area > 0.0 && length(way) > EPSILON).then(|| Side {
            at: times(middle, 1.0 / area),
            way: unit(way),
            low,
            high,
        });
        let mut field = Vec::new();
        for (index, layer) in layers.iter().enumerate() {
            if layer.islands.is_empty() {
                continue;
            }
            // What is new on a layer lies between where it is cut and where
            // the one under it is.
            let from = match index {
                0 => f64::MIN,
                _ => cut_at(layers, index - 1),
            };
            let to = cut_at(layers, index);
            let above: Vec<ExPolygon> = (painted.iter())
                .filter(|own| own.normal[2] <= -DOWN)
                .filter(|own| {
                    let (low, high) = heights(own);
                    high >= from - EPSILON && low <= to + EPSILON
                })
                .filter_map(|own| {
                    let mut contour = Polygon {
                        points: own.corners.map(|at| placed([at[0], at[1]])).to_vec(),
                    };
                    let area = contour.signed_area_mm2();
                    if area < 0.0 {
                        contour.points.reverse();
                    }
                    (area != 0.0).then(|| ExPolygon {
                        contour,
                        holes: Vec::new(),
                    })
                })
                .collect();
            if above.is_empty() {
                continue;
            }
            let above = edge_clip::union_ex(&above)?;
            let above = edge_clip::offset_by(&above, distance(PAINT_GROWN), Join::MITER)?;
            let own = edge_clip::intersection(&underside(layers, index)?, &above)?;
            if !own.is_empty() {
                field.push((index, own));
            }
        }
        Ok(Self { field, side })
    }
}

/// What of layer `index` has nothing of the part under it.
fn underside(layers: &[Layer<'_>], index: usize) -> Result<Vec<ExPolygon>, SupportError> {
    let islands = layers[index].islands;
    Ok(
        match index.checked_sub(1).map(|under| layers[under].islands) {
            None | Some([]) => islands.to_vec(),
            Some(under) => edge_clip::difference(islands, under)?,
        },
    )
}

/// The point furthest inside `island`, found by shrinking it until nothing
/// is left (`deepest_point`).
fn deepest(island: &ExPolygon) -> Result<Point2, SupportError> {
    let [low_x, low_y, high_x, high_y] = bounds(island);
    let (mut least, mut most) = (0.0, 0.5 * (high_x - low_x).max(high_y - low_y) as f64);
    let mut best = vec![island.clone()];
    for _ in 0..24 {
        if most - least <= 2000.0 {
            break;
        }
        let by = 0.5 * (least + most);
        let left = edge_clip::offset_by(
            std::slice::from_ref(island),
            -f64::from(by as f32),
            Join::MITER,
        )?;
        if left.is_empty() {
            most = by;
        } else {
            least = by;
            best = left;
        }
    }
    let core = largest(&best).unwrap_or(island);
    let [low_x, low_y, high_x, high_y] = bounds(core);
    let middle = Point2 {
        x: (low_x + high_x) / 2,
        y: (low_y + high_y) / 2,
    };
    let own = std::slice::from_ref(core);
    if contains(own, middle) {
        return Ok(middle);
    }
    let outline = ExPolygon {
        contour: core.contour.clone(),
        holes: Vec::new(),
    };
    let middle = placed(area_and_middle(&[outline]).1);
    Ok(match (contains(own, middle), core.contour.points.first()) {
        (false, Some(first)) => *first,
        _ => middle,
    })
}

/// The largest of `regions`, the first of those as large.
fn largest(regions: &[ExPolygon]) -> Option<&ExPolygon> {
    regions.iter().reduce(|best, region| {
        if region.area_mm2() > best.area_mm2() {
            region
        } else {
            best
        }
    })
}

/// Whether `at` lies in `regions` or on their outlines.
fn contains(regions: &[ExPolygon], at: Point2) -> bool {
    geometry::contains(regions, at) || regions.iter().any(|region| on_edge(region, at))
}

/// How far apart two points are, in mm.
fn apart(a: Point2, b: Point2) -> f64 {
    let (x, y) = ((a.x - b.x) as f64, (a.y - b.y) as f64);
    unscaled(1) * (x * x + y * y).sqrt()
}

/// Up to `count` of `points` spread as far as they go, by index: the first
/// of them, then always the one furthest from all there are, while that is
/// `spacing` mm from them; of those as far, one on the first's layer before
/// others. One that `accept` turns down is passed over
/// (`farthest_point_pick`).
pub(crate) fn spread(
    points: &[(Point2, usize)],
    count: usize,
    spacing: f64,
    mut accept: impl FnMut(usize) -> Result<bool, SupportError>,
) -> Result<Vec<usize>, SupportError> {
    let Some(&(first, layer)) = points.first().filter(|_| count > 0) else {
        return Ok(Vec::new());
    };
    let mut chosen = vec![0];
    let mut free: Vec<f64> = points.iter().map(|(at, _)| apart(*at, first)).collect();
    const TIE: f64 = 0.01;
    while chosen.len() < count {
        let mut best: Option<usize> = None;
        for (at, own) in free.iter().enumerate() {
            if *own <= 0.0 {
                continue;
            }
            let better = best.is_none_or(|best| {
                *own > free[best] + TIE
                    || *own > free[best] - TIE && points[at].1 == layer && points[best].1 != layer
            });
            if better {
                best = Some(at);
            }
        }
        let Some(best) = best.filter(|best| free[*best] >= spacing) else {
            break;
        };
        if !accept(best)? {
            free[best] = -1.0;
            continue;
        }
        chosen.push(best);
        for (free, (at, _)) in free.iter_mut().zip(points) {
            if *free > 0.0 {
                *free = free.min(apart(*at, points[best].0));
            }
        }
    }
    Ok(chosen)
}

/// Places every `step` mm along `outline`, the first half a step from where
/// it begins, and which way is out at each (`outline_spots`).
pub(crate) fn places(outline: &Polygon, step: f64) -> (Vec<Spot>, Vec<Vec2>) {
    let (mut spots, mut ways) = (Vec::new(), Vec::new());
    let points = &outline.points;
    if points.len() < 3 || step <= 0.0 {
        return (spots, ways);
    }
    let sign = if outline.is_ccw() { 1.0 } else { -1.0 };
    let (mut behind, mut next) = (0.0, 0.5 * step);
    for (index, point) in points.iter().enumerate() {
        let from = in_mm(*point);
        let edge = less(in_mm(points[(index + 1) % points.len()]), from);
        let long = length(edge);
        if long <= 0.0 {
            continue;
        }
        while next < behind + long {
            spots.push(Spot {
                at: placed(plus(from, times(edge, (next - behind) / long))),
                along: next,
            });
            ways.push(times([edge[1], -edge[0]], sign / long));
            next += step;
        }
        behind += long;
    }
    (spots, ways)
}

/// A disc `across` mm wide.
fn disc(at: Point2, across: f64) -> ExPolygon {
    let radius = 0.5 * across / 1e-6;
    let points = (0..32).map(|index| {
        let (sin, cos) = (std::f64::consts::TAU / 32.0 * f64::from(index)).sin_cos();
        Point2 {
            x: at.x + (cos * radius) as i64,
            y: at.y + (sin * radius) as i64,
        }
    });
    ExPolygon {
        contour: Polygon {
            points: points.collect(),
        },
        holes: Vec::new(),
    }
}

/// Where a tine may be asked for, and the layer it would hold.
type Place = (Point2, usize);

/// A place anchors are asked for: where the first is best, and whether it is
/// tried right there; and whether it is painted.
struct Site {
    number: usize,
    target: Place,
    there: bool,
    painted: bool,
}

struct Planner<'a> {
    part: &'a Part<'a>,
    settings: &'a AnchorSettings,
    kind: Option<Unheld>,
    /// The lowest layer the part has anything on.
    first: usize,
    /// By layer, the part with the gap beside it and what is laid as
    /// support there, once it is known.
    taken: Vec<Option<Vec<ExPolygon>>>,
    tines: Vec<Tine>,
    /// Whether one was left out as another place's is near enough.
    crowded: bool,
}

/// The tines that hold a part (`plan_support_anchors`).
pub(crate) fn plan(part: &Part<'_>, settings: &AnchorSettings) -> Result<Vec<Tine>, SupportError> {
    let layers = part.layers;
    let kind = (settings.auto)
        .then(|| unheld(layers, part.lifted))
        .flatten();
    if kind.is_none() && part.painted.is_empty() {
        return Ok(Vec::new());
    }
    let first = layers.iter().position(|layer| !layer.islands.is_empty());
    let Some(first) = first.filter(|first| first + 1 < layers.len()) else {
        return Ok(Vec::new());
    };
    let mut planner = Planner {
        part,
        settings,
        kind,
        first,
        taken: vec![None; layers.len()],
        tines: Vec::new(),
        crowded: false,
    };
    let sites = match kind {
        Some(kind) => planner.unasked(kind)?,
        None => 0,
    };
    for (at, patch) in part.painted.iter().enumerate() {
        planner.painted(sites + at, &Patch::of(patch, layers)?)?;
    }
    Ok(planner.tines)
}

impl Planner<'_> {
    /// Whether there are dots at all: a gap as large as the support's own
    /// leaves no room for any.
    fn dots(&self) -> bool {
        self.settings.dots && self.settings.gap < self.part.under - EPSILON
    }

    /// Places tines where the part has the most need of them, and says how
    /// many such places there are.
    fn unasked(&mut self, kind: Unheld) -> Result<usize, SupportError> {
        let (layers, first) = (self.part.layers, self.first);
        let bottom = |index: usize| layers[index].top - layers[index].height;
        // On the bed there is no support under the lowest layer.
        let low = match kind {
            Unheld::Floating => first,
            Unheld::Contact => first + 1,
        };
        let within = |index: &usize| bottom(*index) < bottom(low) + FIELD - EPSILON;
        let more = (low + 1..layers.len()).take_while(within).count();
        let ground = layers[first].islands;
        let targets: Vec<Point2> = match kind {
            Unheld::Floating => ground.iter().map(deepest).collect::<Result<_, _>>()?,
            Unheld::Contact => largest(ground)
                .map(deepest)
                .into_iter()
                .collect::<Result<_, _>>()?,
        };
        let mut fields: Vec<Vec<Place>> = vec![Vec::new(); targets.len()];
        if self.dots() {
            for index in low..=low + more {
                let area = match index == first {
                    true => layers[index].islands.to_vec(),
                    false => {
                        edge_clip::difference(layers[index].islands, layers[index - 1].islands)?
                    }
                };
                for at in self.field(index, &area, false)? {
                    let mut nearest = (0, f64::MAX);
                    for (site, target) in targets.iter().enumerate() {
                        let off = apart(at, *target);
                        if off < nearest.1 {
                            nearest = (site, off);
                        }
                    }
                    fields[nearest.0].push((at, index));
                }
            }
            for (number, (target, field)) in targets.iter().zip(&fields).enumerate() {
                // Under an island narrower than a tip there is no field, and
                // its own middle is tried all the same.
                let there = kind == Unheld::Floating;
                if there || !field.is_empty() {
                    let site = Site {
                        number,
                        target: (*target, first),
                        there,
                        painted: false,
                    };
                    self.dots_of(&site, field)?;
                }
            }
        }
        if self.settings.beads {
            for (number, target) in targets.iter().enumerate() {
                let site = Site {
                    number,
                    target: (*target, low),
                    there: true,
                    painted: false,
                };
                self.beads_of(&site)?;
            }
        }
        Ok(targets.len())
    }

    /// Places the tines of a painted patch.
    fn painted(&mut self, number: usize, patch: &Patch) -> Result<(), SupportError> {
        if let Some((low, ground)) = patch.field.first()
            && let Some(ground) = largest(ground)
        {
            let site = Site {
                number,
                target: (deepest(ground)?, *low),
                there: true,
                painted: true,
            };
            if self.dots() {
                let mut field = Vec::new();
                for (index, area) in &patch.field {
                    let found = self.field(*index, area, true)?;
                    field.extend(found.into_iter().map(|at| (at, *index)));
                }
                self.dots_of(&site, &field)?;
            }
            if self.settings.beads {
                self.beads_of(&site)?;
            }
        }
        // A steep side asks for beads whatever is asked of the others.
        match &patch.side {
            Some(side) => self.beads_at(number, side),
            None => Ok(()),
        }
    }

    /// The layer the tip of a dot that holds layer `index` is on: under it
    /// by the gap in whole layers (`gap_in_layers`, `top_slab_layer`).
    fn tip_layer(&self, index: usize) -> Option<usize> {
        let (mut layers, mut gap) = (0, 0.0);
        for under in (0..index).rev() {
            if gap >= self.settings.gap - EPSILON {
                break;
            }
            gap += self.part.layers[under].height;
            layers += 1;
        }
        index.checked_sub(1 + layers)
    }

    /// The layers under `tip` a support for it is looked for on, from the
    /// top down.
    fn below(&self, tip: usize) -> impl Iterator<Item = usize> + use<> {
        let height = self.part.layers[tip].height;
        let count = (self.part.under / height - EPSILON).ceil().max(0.0) as usize + DEEPER;
        (tip.saturating_sub(count)..tip).rev()
    }

    /// The part on layer `index` with the gap beside it, and what is laid as
    /// support there.
    fn taken(&mut self, index: usize) -> Result<&[ExPolygon], SupportError> {
        if self.taken[index].is_none() {
            let part = self.part.layers[index].islands;
            let mut taken = edge_clip::offset_by(part, distance(self.part.beside), Join::MITER)?;
            taken.extend(self.part.covered[index].iter().cloned());
            self.taken[index] = Some(whole(taken)?);
        }
        Ok(self.taken[index].as_deref().unwrap_or_default())
    }

    /// Where under `area` of layer `index` there may be a dot: on a grid, a
    /// tip's radius from the edge, with support in reach under it and nothing
    /// beside it (`field_candidates`). An `area` too small for that is taken
    /// as it is where it is asked for by hand.
    fn field(
        &mut self,
        index: usize,
        area: &[ExPolygon],
        by_hand: bool,
    ) -> Result<Vec<Point2>, SupportError> {
        let mut found = Vec::new();
        let Some(tip) = self.tip_layer(index).filter(|_| !area.is_empty()) else {
            return Ok(found);
        };
        let inner = -distance(0.5 * self.settings.tip);
        let mut under = edge_clip::offset_by(area, inner, Join::MITER)?;
        if under.is_empty() {
            if !by_hand {
                return Ok(found);
            }
            under = area.to_vec();
        }
        let below: Vec<ExPolygon> = (self.below(tip))
            .flat_map(|layer| self.part.covered[layer].iter().cloned())
            .collect();
        if below.is_empty() {
            return Ok(found);
        }
        let held = edge_clip::intersection(&under, &edge_clip::union_ex(&below)?)?;
        let field = edge_clip::difference(&held, self.taken(tip)?)?;
        let step = scaled((self.settings.spacing / 4.0).clamp(0.5, 2.0));
        for region in &field {
            let [low_x, low_y, high_x, high_y] = bounds(region);
            let before = found.len();
            let own = std::slice::from_ref(region);
            for y in (low_y / step * step..=high_y).step_by(step as usize) {
                for x in (low_x / step * step..=high_x).step_by(step as usize) {
                    let at = Point2 { x, y };
                    if geometry::contains(own, at) && !on_edge(region, at) {
                        found.push(at);
                    }
                }
            }
            if found.len() == before {
                found.push(deepest(region)?);
            }
        }
        Ok(found)
    }

    /// Whether another place has a tine about as high and nearer than tines
    /// are to be, and so holds this one too.
    fn is_held(&mut self, (at, index): Place, site: &Site) -> bool {
        let bottom = |index: usize| {
            let layer = &self.part.layers[index];
            layer.top - layer.height
        };
        let held = site.painted
            && self.tines.iter().any(|tine| {
                tine.site != site.number
                    && (bottom(tine.layer) - bottom(index)).abs() < FIELD
                    && apart(tine.at, at) < self.settings.spacing
            });
        self.crowded |= held;
        held
    }

    /// A dot at `at` under layer `index`; none where no support stands under
    /// it, or too little of its tip is left (`build`).
    fn dot(&mut self, at: Place, site: &Site) -> Result<bool, SupportError> {
        if self.is_held(at, site) {
            return Ok(false);
        }
        let (at, index) = at;
        let covered = self.part.covered;
        let Some(tip) = (self.tip_layer(index)).filter(|tip| !contains(&covered[*tip], at)) else {
            return Ok(false);
        };
        let Some(foot) = self.below(tip).find(|layer| contains(&covered[*layer], at)) else {
            return Ok(false);
        };
        let across = self.settings.tip;
        let least = LEAST_TIP * disc(at, across).area_mm2();
        let mut slabs = Vec::new();
        let mut wider = 0.0;
        for layer in (foot + 1..=tip).rev() {
            let round = disc(at, (across + 2.0 * wider).min(SHAFT.max(across)));
            let mut slab = edge_clip::difference(std::slice::from_ref(&round), self.taken(layer)?)?;
            if layer == tip {
                if slab.iter().map(ExPolygon::area_mm2).sum::<f64>() < least {
                    // Round a point narrower than a tip the support under the
                    // layers over it may leave no more than the gap beside
                    // the point itself, which is then the tine.
                    let point = self.kind == Some(Unheld::Floating)
                        && index == self.first
                        && (self.part.layers[index].islands.iter()).any(|island| {
                            contains(std::slice::from_ref(island), at)
                                && island.area_mm2() < round.area_mm2()
                        });
                    slab.retain(|piece| point && contains(std::slice::from_ref(piece), at));
                    if slab.is_empty() {
                        return Ok(false);
                    }
                }
            } else {
                // A sliver's stroke would reach past it.
                slab.retain(|piece| piece.area_mm2() >= least);
            }
            if !slab.is_empty() {
                slabs.push((layer, slab));
            }
            wider += self.part.layers[layer].height;
        }
        self.tines.push(Tine {
            at,
            layer: index,
            slabs,
            beads: Vec::new(),
            site: site.number,
        });
        Ok(true)
    }

    /// The dots of one place: at its target, or in `field` on the lowest
    /// layer of it as near as they come, and the others from there
    /// (`plan_site`).
    fn dots_of(&mut self, site: &Site, field: &[Place]) -> Result<(), SupportError> {
        let mut first = None;
        if site.there && self.dot(site.target, site)? {
            first = Some(site.target);
        }
        if first.is_none()
            && let Some(lowest) = field.iter().map(|(_, layer)| *layer).min()
        {
            let mut near: Vec<Place> = (field.iter().copied())
                .filter(|(_, layer)| *layer == lowest)
                .collect();
            let off = |place: &Place| apart(place.0, site.target.0);
            near.sort_by(|a, b| off(a).total_cmp(&off(b)));
            for at in near {
                if self.dot(at, site)? {
                    first = Some(at);
                    break;
                }
            }
        }
        let Some(first) = first else {
            return Ok(());
        };
        let points: Vec<Place> = std::iter::once(first)
            .chain(field.iter().copied())
            .collect();
        let (count, spacing) = (self.settings.count, self.settings.spacing);
        spread(&points, count, spacing, |at| self.dot(points[at], site))?;
        Ok(())
    }

    /// A bead on layer `index` from the wall at `at` out along `way` into the
    /// support beside it; none where there is no support in reach, where it
    /// touches the wall already, or where the part is in the way (`bead`).
    fn bead(&mut self, (at, index): Place, way: Vec2, site: usize) -> Result<bool, SupportError> {
        let support = &self.part.covered[index];
        let from = [at.x as f64, at.y as f64];
        let there = |off: f64| Point2 {
            x: (from[0] + way[0] * off) as i64,
            y: (from[1] + way[1] * off) as i64,
        };
        let width = self.part.lines[index].scaled_width() as f64;
        let reach = scaled(self.part.beside + BEAD_REACH) as f64;
        let steps = std::iter::successors(Some(0.0), |off| Some(off + 5e4));
        let Some(enters) =
            (steps.take_while(|off| *off <= reach)).find(|off| contains(support, there(*off)))
        else {
            return Ok(false);
        };
        let gap = self.settings.gap.clamp(0.0, self.part.beside);
        let end = gap / 1e-6 + 0.5 * width;
        if enters + 0.25 * width <= end {
            return Ok(false);
        }
        let middle = [
            there(end),
            there((enters + 0.25 * width).max(end + LEAST_STROKE / 1e-6)),
        ];
        let inside = edge_clip::offset_by(
            self.part.layers[index].islands,
            -distance(0.01),
            Join::MITER,
        )?;
        if !edge_clip::clip_lines(&[middle.to_vec()], &inside)?.is_empty() {
            return Ok(false);
        }
        let beads = if self.settings.tip / 1e-6 >= 2.0 * width {
            // Two side by side.
            let aside = [-way[1] * 0.5 * width, way[0] * 0.5 * width];
            [-1.0, 1.0]
                .map(|side| {
                    middle.map(|at| Point2 {
                        x: at.x + (aside[0] * side) as i64,
                        y: at.y + (aside[1] * side) as i64,
                    })
                })
                .to_vec()
        } else {
            vec![middle]
        };
        self.tines.push(Tine {
            at,
            layer: index,
            slabs: Vec::new(),
            beads,
            site,
        });
        Ok(true)
    }

    /// Beads all round the island a place's target lies in, on its layer and
    /// those over it until enough have some (`plan_side`).
    fn beads_of(&mut self, site: &Site) -> Result<(), SupportError> {
        let layers = self.part.layers;
        let (target, from) = site.target;
        let bottom = |index: usize| layers[index].top - layers[index].height;
        let (count, spacing) = (self.settings.count, self.settings.spacing);
        let step = (spacing / 10.0).clamp(0.25, 0.5);
        let mut done = 0;
        for (index, layer) in layers.iter().enumerate().skip(from) {
            if bottom(index) >= bottom(from) + BEAD_HEIGHT || done == BEAD_LAYERS {
                break;
            }
            let island = (layer.islands.iter())
                .find(|island| contains(std::slice::from_ref(island), target));
            let Some(island) = island.filter(|_| !self.part.covered[index].is_empty()) else {
                continue;
            };
            let (spots, ways) = places(&island.contour, step);
            let mut failed = None;
            let long = island.contour.perimeter_mm();
            let taken = along::pick(&spots, long, in_mm(target), count, spacing, |spot| {
                let at = (spots[spot].at, index);
                if self.is_held(at, site) {
                    return false;
                }
                match self.bead(at, ways[spot], site.number) {
                    Ok(laid) => laid,
                    Err(error) => {
                        failed = Some(error);
                        false
                    }
                }
            });
            if let Some(error) = failed {
                return Err(error);
            }
            done += usize::from(!taken.is_empty());
        }
        Ok(())
    }

    /// Beads at a painted steep `side`, from the wall nearest to it the way
    /// it looks, on the lowest layers it reaches over (`plan_painted_side`).
    fn beads_at(&mut self, number: usize, side: &Side) -> Result<(), SupportError> {
        let site = Site {
            number,
            target: (placed(side.at), 0),
            there: true,
            painted: true,
        };
        let layers = self.part.layers;
        let mut done = 0;
        for (index, layer) in layers.iter().enumerate() {
            if done == BEAD_LAYERS {
                break;
            }
            let cut = cut_at(layers, index);
            if cut < side.low - layer.height || cut > side.high + layer.height {
                continue;
            }
            let Some(at) = nearest(layer.islands, side.at) else {
                continue;
            };
            let at = (at, index);
            if !self.is_held(at, &site) && self.bead(at, side.way, number)? {
                done += 1;
            }
        }
        Ok(())
    }
}

/// Whether `at` lies on the outline of `region`.
fn on_edge(region: &ExPolygon, at: Point2) -> bool {
    region.rings().any(|ring| {
        let points = &ring.points;
        (points.iter().enumerate()).any(|(index, a)| {
            let b = points[(index + 1) % points.len()];
            let within = |at: i64, a: i64, b: i64| at >= a.min(b) && at <= a.max(b);
            within(at.x, a.x, b.x)
                && within(at.y, a.y, b.y)
                && i128::from(b.x - a.x) * i128::from(at.y - a.y)
                    == i128::from(b.y - a.y) * i128::from(at.x - a.x)
        })
    })
}

/// The point of the outlines of `islands` nearest to `at`.
fn nearest(islands: &[ExPolygon], at: Vec2) -> Option<Point2> {
    let mut best: Option<(f64, Vec2)> = None;
    for island in islands {
        let points = &island.contour.points;
        for (index, a) in points.iter().enumerate() {
            let a = in_mm(*a);
            let edge = less(in_mm(points[(index + 1) % points.len()]), a);
            let long = dot(edge, edge);
            let on = match long > 0.0 {
                true => (dot(less(at, a), edge) / long).clamp(0.0, 1.0),
                false => 0.0,
            };
            let there = plus(a, times(edge, on));
            let off = less(there, at);
            let off = dot(off, off);
            if best.is_none_or(|(least, _)| off < least) {
                best = Some((off, there));
            }
        }
    }
    best.map(|(_, there)| Point2::from_mm(there[0], there[1]))
}

/// A line of a tine.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Laid {
    pub(crate) points: Vec<Point2>,
    /// Once round, its last point its first.
    pub(crate) round: bool,
    pub(crate) flow: Flow,
}

/// `area` of dots filled with rings from the outside in, and a piece too
/// small for one with a stroke. One that is a single line has as much laid in
/// it as fills it, within a fifth less and a quarter more
/// (`tine_extrusions`).
pub(crate) fn dots(area: &[ExPolygon], flow: &Flow) -> Result<Vec<Laid>, SupportError> {
    let mut found = Vec::new();
    for piece in area {
        if piece.area_mm2() < 0.01 {
            continue;
        }
        let mut lines: Vec<Laid> = (rings(piece, flow)?.into_iter())
            .map(|points| Laid {
                points,
                round: true,
                flow: *flow,
            })
            .filter(|line| long(&line.points) >= LEAST_RING)
            .collect();
        if lines.is_empty() {
            let [low_x, low_y, high_x, high_y] = bounds(piece);
            let (x, y) = (high_x - low_x, high_y - low_y);
            let middle = deepest(piece)?;
            let half = (0.5 * (x.max(y) - flow.scaled_width()) as f64)
                .max(0.5 * LEAST_STROKE / 1e-6) as i64;
            let (x, y) = if x >= y { (half, 0) } else { (0, half) };
            let end = |side: i64| Point2 {
                x: middle.x + side * x,
                y: middle.y + side * y,
            };
            lines.push(Laid {
                points: vec![end(-1), end(1)],
                round: false,
                flow: *flow,
            });
        }
        if let [line] = &mut lines[..] {
            let own = flow.mm3_per_mm();
            let wanted =
                (piece.area_mm2() * flow.height / long(&line.points)).clamp(0.8 * own, 1.25 * own);
            // The line of that section: as high, and wider or narrower.
            let width = flow.width + (wanted - own) / flow.height;
            line.flow = Flow::new(width, flow.height, flow.nozzle_diameter)?;
        }
        found.extend(lines);
    }
    Ok(found)
}

/// How long a line through `points` is, in mm.
fn long(points: &[Point2]) -> f64 {
    points.windows(2).map(|ends| apart(ends[0], ends[1])).sum()
}

/// What a bead covers.
pub(crate) fn footprint(bead: [Point2; 2], flow: &Flow) -> ExPolygon {
    let half = 0.5 * flow.scaled_width() as f64;
    let [a, b] = bead.map(in_mm);
    let way = unit(less(b, a));
    let aside = times([-way[1], way[0]], half * 1e-6);
    let points = [
        less(a, aside),
        less(b, aside),
        plus(b, aside),
        plus(a, aside),
    ];
    ExPolygon {
        contour: Polygon {
            points: points.map(placed).to_vec(),
        },
        holes: Vec::new(),
    }
}

#[cfg(test)]
mod tests;
