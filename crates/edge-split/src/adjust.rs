//! Moving the planes to better places to cut: away from fine detail, thin
//! pieces and frilly outlines, to where a dowel has room
//! (SplitToVolume.cpp `split_section_cost`, `adjust_planes`).

use edge_clip::Join;
use edge_geom::ExPolygon;
use edge_mesh::Mesh;

use crate::{
    Error, Options, POS_EPS, Plan, Warning,
    dowels::Fit,
    outline::units,
    section::{LEAST_FACE, Stack},
};

/// What the terms of a section's cost weigh, and the hard rules
/// (`SplitAdjustConstants`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weights {
    /// For each island too small for a dowel and its wall.
    pub small: f64,
    /// For the share of the section with no room for a dowel.
    pub no_dowel: f64,
    /// For how fast the section changes round the plane.
    pub busy: f64,
    /// For how frilly the outline is beside a circle of the same area.
    pub ragged: f64,
    /// For how far the plane is from where the layout put it.
    pub away: f64,
    /// Between places tried, in mm.
    pub step: f64,
    /// No plane within `jump_distance` of where the section changes by more
    /// than `jump_ratio` of itself: a cut that shaves a flat face leaves a
    /// skin as thin as paper.
    pub jump_ratio: f64,
    pub jump_distance: f64,
    /// An axis with more planes is left as laid out.
    pub most_planes: usize,
}

impl Default for Weights {
    fn default() -> Self {
        Self {
            small: 1.0,
            no_dowel: 2.0,
            busy: 1.0,
            ragged: 0.5,
            away: 0.2,
            step: 1.0,
            jump_ratio: 0.30,
            jump_distance: 1.0,
            most_planes: 64,
        }
    }
}

/// The terms of one place's cost, not weighed, and the weighed sum.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SectionCost {
    pub small_islands: usize,
    pub no_dowel: f64,
    pub busy: f64,
    pub ragged: f64,
    pub away: f64,
    /// The material on the section, in mm².
    pub area: f64,
    pub total: f64,
}

/// Why a plane was moved (`SplitAdjustReason`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Adjusted {
    /// A cheaper place over all.
    Better,
    /// Fewer small, thin pieces on the cut face.
    ThinPieces,
    /// More of the face has room for a dowel.
    DowelRoom,
    FineDetail,
    RaggedOutline,
    /// The layout's place was too near a flat face.
    FlatFace,
    /// For a neighbour's sake, which would not fit otherwise.
    KeepFit,
}

/// The cost of cutting through `section`, with `before` and `after` the
/// material a step to either side (mm²), `shift` mm from the plane's own
/// place.
pub fn section_cost(
    section: &[ExPolygon],
    before: f64,
    after: f64,
    shift: f64,
    options: &Options,
    fit: &Fit,
) -> Result<SectionCost, Error> {
    use std::f64::consts::PI;
    let weigh = &options.weights;
    let dowels = &options.dowels;
    let room = 0.5 * dowels.diameter.max(0.0) + dowels.wall_margin;
    let small = PI * room * room;
    let with_dowels = dowels.enabled && dowels.diameter > 0.0 && dowels.length > 0.0;
    let inset = if with_dowels {
        units(dowels.wall_margin + (fit.footprint)(dowels.diameter, 0.5 * dowels.length))
    } else {
        0
    };
    let mut out = SectionCost::default();
    let (mut around, mut takes) = (0.0, 0.0);
    for region in section {
        let area = region.area_mm2();
        if area < LEAST_FACE {
            continue;
        }
        out.area += area;
        around += region.rings().map(|ring| ring.perimeter_mm()).sum::<f64>();
        if area < small {
            out.small_islands += 1;
        }
        if with_dowels
            && !edge_clip::offset(std::slice::from_ref(region), -inset, Join::MITER)?.is_empty()
        {
            takes += area;
        }
    }
    if out.area > 0.0 {
        if with_dowels {
            out.no_dowel = (1.0 - takes / out.area).clamp(0.0, 1.0);
        }
        out.ragged = (around / (2.0 * (PI * out.area).sqrt()) - 1.0).clamp(0.0, 1.0);
    }
    out.busy = ((after - before).abs() / out.area.max(1.0)).min(1.0);
    if options.adjust_limit > 0.0 {
        out.away = (shift.abs() / options.adjust_limit).min(1.0);
    }
    out.total = weigh.small * out.small_islands as f64
        + weigh.no_dowel * out.no_dowel
        + weigh.busy * out.busy
        + weigh.ragged * out.ragged
        + weigh.away * out.away;
    Ok(out)
}

#[derive(Clone, Copy, Default)]
struct Place {
    at: f64,
    step: i64,
    /// Too near a jump in the section.
    jump: bool,
    cost: SectionCost,
}

/// Moves each free plane at most `adjust_limit` from its place to the
/// cheapest set of places along its axis that keeps every part within the
/// usable size and no thinner than the least, by dynamic programming over
/// the planes in order. An axis whose planes break those rules as they
/// stand is left alone, and so are the planes the user moved.
pub(crate) fn adjust(
    plan: &mut Plan,
    mesh: &Mesh,
    options: &Options,
    fit: &Fit,
    stop: &dyn Fn() -> Result<(), Error>,
) -> Result<(), Error> {
    let weigh = &options.weights;
    let limit = options.adjust_limit.clamp(0.0, 100.0);
    let step = if weigh.step > 0.0 { weigh.step } else { 1.0 };
    let most = (limit / step + 1e-9).floor() as i64;
    if most <= 0 {
        return Ok(());
    }
    // Sections are taken every half step.
    let half = 0.5 * step;
    let beside = ((weigh.jump_distance / half).round() as i64).clamp(0, 2);
    // The smaller move first, which wins a tie.
    let steps: Vec<i64> = std::iter::once(0)
        .chain((1..=most).flat_map(|k| [-k, k]))
        .collect();

    for axis in 0..3 {
        let (lo, hi) = (plan.bounds.min[axis], plan.bounds.max[axis]);
        let own: Vec<usize> = (0..plan.planes.len())
            .filter(|&i| plan.planes[i].axis == axis)
            .collect();
        if own.is_empty()
            || own.len() > weigh.most_planes
            || own.iter().all(|&i| plan.planes[i].pinned)
        {
            continue;
        }
        let largest = plan.usable.size[axis];
        let thinnest = options.least_thickness.min(0.5 * largest);
        let fits = |span: f64| span <= largest + POS_EPS;
        let sound = |span: f64| fits(span) && span >= thinnest - POS_EPS;
        let ends: Vec<f64> = std::iter::once(lo)
            .chain(own.iter().map(|&i| plan.planes[i].at))
            .chain([hi])
            .collect();
        if !ends.windows(2).all(|pair| sound(pair[1] - pair[0])) {
            continue;
        }

        let heights: Vec<f64> = own
            .iter()
            .filter(|&&i| !plan.planes[i].pinned)
            .flat_map(|&i| {
                let from = plan.planes[i].nominal;
                (-(2 * most + 2)..=2 * most + 2).map(move |j| from + j as f64 * half)
            })
            .collect();
        let cuts = Stack::new(mesh, axis, &heights)?;
        stop()?;

        let mut places: Vec<Vec<Place>> = Vec::with_capacity(own.len());
        for &i in &own {
            let plane = &plan.planes[i];
            if plane.pinned {
                places.push(vec![Place {
                    at: plane.at,
                    ..Place::default()
                }]);
                continue;
            }
            let index = |j: i64| cuts.index(plane.nominal + j as f64 * half);
            let area = |j: i64| cuts.areas[index(j)];
            let mut tried = Vec::with_capacity(steps.len());
            for &k in &steps {
                stop()?;
                let jump = (2 * k - beside..2 * k + beside).any(|j| {
                    let (a, b) = (area(j), area(j + 1));
                    let big = a.max(b);
                    big >= LEAST_FACE && (b - a).abs() > weigh.jump_ratio * big
                });
                let shift = k as f64 * step;
                tried.push(Place {
                    at: plane.nominal + shift,
                    step: k,
                    jump,
                    cost: section_cost(
                        &cuts.slices[index(2 * k)],
                        area(2 * k - 2),
                        area(2 * k + 2),
                        shift,
                        options,
                        fit,
                    )?,
                });
            }
            places.push(tried);
        }

        // The cheapest way to each place, and the place before it.
        let mut best: Vec<Vec<(f64, usize)>> = Vec::with_capacity(own.len());
        for (i, tried) in places.iter().enumerate() {
            let ways = tried
                .iter()
                .map(|place| {
                    let mut way = (f64::INFINITY, 0);
                    if place.jump {
                        return way;
                    }
                    if i == 0 {
                        if sound(place.at - lo) {
                            way.0 = place.cost.total;
                        }
                        return way;
                    }
                    for (p, before) in places[i - 1].iter().enumerate() {
                        let so_far = best[i - 1][p].0;
                        if so_far < f64::INFINITY
                            && sound(place.at - before.at)
                            && so_far + place.cost.total < way.0 - 1e-12
                        {
                            way = (so_far + place.cost.total, p);
                        }
                    }
                    way
                })
                .collect();
            best.push(ways);
        }
        let last = own.len() - 1;
        let mut end: Option<(f64, usize)> = None;
        for (c, place) in places[last].iter().enumerate() {
            let total = best[last][c].0;
            if total < f64::INFINITY
                && sound(hi - place.at)
                && end.is_none_or(|(least, _)| total < least - 1e-12)
            {
                end = Some((total, c));
            }
        }
        let Some((_, end)) = end else {
            plan.warnings.push(Warning::AdjustImpossible { axis });
            continue;
        };
        let mut chosen = vec![end; own.len()];
        for i in (0..last).rev() {
            chosen[i] = best[i + 1][chosen[i + 1]].1;
        }

        for (i, &index) in own.iter().enumerate() {
            if plan.planes[index].pinned {
                continue;
            }
            let taken = places[i][chosen[i]];
            let laid = places[i][0];
            let plane = &mut plan.planes[index];
            plane.at = taken.at;
            plane.adjusted = taken.step != 0;
            let nominal = plane.nominal;
            let before = if i == 0 {
                lo
            } else {
                places[i - 1][chosen[i - 1]].at
            };
            let after = if i == last {
                hi
            } else {
                places[i + 1][chosen[i + 1]].at
            };
            if taken.step != 0 {
                let (from, to) = (&laid.cost, &taken.cost);
                let why = if laid.jump {
                    Adjusted::FlatFace
                } else if from.total <= to.total + 1e-12 {
                    Adjusted::KeepFit
                } else {
                    // The term that gained the most.
                    let gains = [
                        (
                            weigh.small * (from.small_islands as f64 - to.small_islands as f64),
                            Adjusted::ThinPieces,
                        ),
                        (
                            weigh.no_dowel * (from.no_dowel - to.no_dowel),
                            Adjusted::DowelRoom,
                        ),
                        (weigh.busy * (from.busy - to.busy), Adjusted::FineDetail),
                        (
                            weigh.ragged * (from.ragged - to.ragged),
                            Adjusted::RaggedOutline,
                        ),
                    ];
                    gains
                        .into_iter()
                        .fold((1e-9, Adjusted::Better), |top, gain| {
                            if gain.0 > top.0 { gain } else { top }
                        })
                        .1
                };
                plan.warnings.push(Warning::PlaneMoved {
                    plane: index,
                    by: taken.at - nominal,
                    why,
                });
            }
            // The cheapest place clear of jumps, if only the usable size
            // kept the plane from it.
            let mut free: Option<&Place> = None;
            for place in places[i].iter().filter(|place| !place.jump) {
                if free.is_none_or(|free| place.cost.total < free.cost.total - 1e-12) {
                    free = Some(place);
                }
            }
            if let Some(free) = free
                && free.cost.total < taken.cost.total - 1e-9
                && (!fits(free.at - before) || !fits(after - free.at))
            {
                plan.warnings.push(Warning::AdjustRefused {
                    plane: index,
                    by: free.at - nominal,
                });
            }
            if taken.cost.busy >= 0.5 || taken.cost.small_islands > 0 {
                plan.warnings.push(Warning::PlaneInDetail {
                    plane: index,
                    limit,
                });
            }
        }
    }
    Ok(())
}
