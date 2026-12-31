//! The dowels that join the pieces: where each goes on the faces between
//! them, and how large (SplitToVolume.cpp `split_pick_sites`,
//! `place_dowels`).

use std::f64::consts::PI;

use edge_clip::Join;
use edge_geom::{ExPolygon, Point2};
use edge_mesh::raycast::Tree;
use edge_slice::centroid;

use crate::{
    Error, Options, Plan, Warning,
    outline::{self, Sides, any_holds, mm, units},
    pieces::on_plane,
    plan::Grid,
    section::{LEAST_FACE, inside, u_axis, v_axis},
};

/// The thinnest a dowel is made to fit a small face (mm).
const THINNEST: f64 = 2.0;
/// A dowel shorter than this share of its diameter to either side holds
/// nothing.
const LEAST_HALF: f64 = 0.75;
/// What a ray meets nearer than this is the plane's own surface (mm).
const RAY_EPS: f64 = 1e-4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DowelKind {
    /// The Cut tool's dowel.
    #[default]
    Dowel,
    /// The push-fit pin, always round.
    Pin,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DowelShape {
    #[default]
    Round,
    Square,
    Hexagon,
    Triangle,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DowelOptions {
    pub enabled: bool,
    pub kind: DowelKind,
    pub shape: DowelShape,
    /// In mm; half the length goes into each part.
    pub diameter: f64,
    pub length: f64,
    /// For each pair of pieces, on one face.
    pub most: usize,
    /// Between a dowel's hole and the outline of its face.
    pub wall_margin: f64,
    /// Between the middles of two on one face.
    pub spacing: f64,
    /// What a hole is wider to each side, and deeper.
    pub tolerance: f64,
    pub depth_tolerance: f64,
    /// Whether a face with no room takes one of three quarters or half the
    /// size.
    pub scale_down: bool,
    /// Kept clear of every other plane.
    pub keep_out: f64,
    /// Left beyond the end of a hole.
    pub least_material: f64,
}

impl Default for DowelOptions {
    fn default() -> Self {
        Self {
            enabled: false,
            kind: DowelKind::Dowel,
            shape: DowelShape::Round,
            diameter: 6.0,
            length: 20.0,
            most: 3,
            wall_margin: 3.0,
            spacing: 20.0,
            tolerance: 0.1,
            depth_tolerance: 0.1,
            scale_down: true,
            keep_out: 2.0,
            least_material: 1.5,
        }
    }
}

impl DowelOptions {
    pub fn is_round(&self) -> bool {
        self.kind == DowelKind::Pin || self.shape == DowelShape::Round
    }
}

/// The room a dowel's hole takes, which is known to what makes them.
pub struct Fit<'a> {
    /// The circle round the hole of one of a diameter and half length.
    pub footprint: &'a dyn Fn(f64, f64) -> f64,
    /// How much further than the dowel the hole goes in.
    pub extra_depth: f64,
}

/// A dowel added by a click on a cut face, or taken off by a click on it.
/// It holds while its plane stands where it did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ManualSite {
    pub axis: usize,
    pub index: usize,
    pub plane_at: f64,
    pub at: [f64; 3],
    pub add: bool,
}

/// Why one added was not placed (`SplitManualRefusal`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ManualRefusal {
    NotOnFace,
    NearEdge,
    NearOtherPlane,
    NearDowel,
    TooLittleMaterial,
}

/// Where a dowel goes, half in each part.
#[derive(Clone, Debug, PartialEq)]
pub struct Site {
    pub plane: usize,
    pub face: usize,
    pub mate: usize,
    pub at: [f64; 3],
    pub diameter: f64,
    pub half_length: f64,
    pub footprint: f64,
    pub shortened: bool,
    pub scaled_down: bool,
    pub manual: bool,
    /// "X1.2-1": the pair's code and which of its dowels.
    pub name: String,
}

/// How much material there is from a point on.
pub(crate) struct MaterialDepth<'a>(pub &'a Tree);

impl MaterialDepth<'_> {
    /// To the first surface along an axis, either way; 0 where there is
    /// none, which is outside.
    pub fn along(&self, from: [f64; 3], axis: usize, up: bool) -> f64 {
        let mut toward = [0.0; 3];
        toward[axis] = if up { 1.0 } else { -1.0 };
        self.0
            .hit(from, toward, (RAY_EPS, f64::INFINITY), &|_| true)
            .map_or(0.0, |hit| hit.t)
    }
}

/// Up to `most` middles on one island, each `inset` from its outline and
/// inside `allowed`, at least `spacing` apart: the first as far from the
/// outline as can be, each next as far as can be from it and from those
/// chosen, off a square grid. `accept` may turn one down, and the next best
/// is tried, up to 40 times.
pub fn pick_sites(
    island: &ExPolygon,
    allowed: [[f64; 2]; 2],
    inset: f64,
    most: usize,
    spacing: f64,
    accept: &mut dyn FnMut([f64; 2]) -> bool,
) -> Result<Vec<[f64; 2]>, Error> {
    const TIE: f64 = 1e-3;
    const MOST_REJECTS: usize = 40;
    let mut out: Vec<[f64; 2]> = Vec::new();
    if most == 0 || (0..2).any(|a| allowed[1][a] <= allowed[0][a]) {
        return Ok(out);
    }
    let inner = edge_clip::offset(
        std::slice::from_ref(island),
        -units(inset.max(0.0)),
        Join::MITER,
    )?;
    let room = inside(&inner, allowed)?;
    let Some([lo, hi]) = outline::extents(&room) else {
        return Ok(out);
    };
    let step = (0.25 * inset)
        .max(1.0)
        .max((outline::area(&room) / 4000.0).sqrt());
    let mut places = Vec::new();
    let mut y = lo[1] + 0.5 * step;
    while y < hi[1] {
        let mut x = lo[0] + 0.5 * step;
        while x < hi[0] {
            if any_holds(&room, [x, y]) {
                places.push([x, y]);
            }
            x += step;
        }
        y += step;
    }
    if places.is_empty() {
        // Smaller than the grid: its middle, or a corner of it.
        for region in &room {
            let middle = centroid(&region.contour.points);
            let on = if outline::holds(region, middle) {
                middle
            } else {
                region.contour.points[0]
            };
            places.push(mm(on));
        }
    }
    let sides = Sides::of(std::slice::from_ref(island));
    let clear: Vec<f64> = places.iter().map(|p| sides.distance(*p)).collect();
    // A long face has a whole ridge as far from its outline: of those the
    // one nearest the middle, so that one dowel sits there.
    let middle = [0, 1].map(|a| places.iter().map(|p| p[a]).sum::<f64>() / places.len() as f64);
    let apart = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let mut left = vec![true; places.len()];
    let mut rejects = 0;
    while out.len() < most {
        let mut best: Option<(usize, f64, f64)> = None;
        for (index, place) in places.iter().enumerate() {
            if !left[index] {
                continue;
            }
            let nearest = out
                .iter()
                .map(|p| apart(*p, *place))
                .fold(f64::INFINITY, f64::min);
            if nearest < spacing - 1e-9 {
                continue;
            }
            let score = clear[index].min(0.5 * nearest);
            let off = apart(*place, middle);
            if best.is_none_or(|(_, top, least)| {
                score > top + TIE || (score > top - TIE && off < least - 1e-9)
            }) {
                best = Some((index, score, off));
            }
        }
        let Some((index, ..)) = best else { break };
        left[index] = false;
        if accept(places[index]) {
            out.push(places[index]);
        } else {
            rejects += 1;
            if rejects > MOST_REJECTS {
                break;
            }
        }
    }
    Ok(out)
}

#[derive(Clone, Copy)]
struct Chosen {
    at: [f64; 2],
    half: f64,
    island: usize,
    manual: bool,
}

/// Every island its first before any its second, up to `most`.
fn in_turn(islands: &[Vec<Chosen>], most: usize) -> Vec<Chosen> {
    let rounds = islands.iter().map(Vec::len).max().unwrap_or(0);
    (0..rounds)
        .flat_map(|round| {
            islands
                .iter()
                .filter_map(move |own| own.get(round).copied())
        })
        .take(most)
        .collect()
}

/// Places the dowels of every pair of pieces: on each patch, clear of its
/// outline, of the other planes and of each other, with material enough
/// behind them; smaller ones where the size asked for has no room, and two
/// smaller ones rather than one round one, on which the parts could turn.
/// What the user added or took off comes after, by the same rules.
pub(crate) fn place(
    plan: &mut Plan,
    options: &Options,
    fit: &Fit,
    depth: &MaterialDepth,
    grid: &Grid,
    stop: &dyn Fn() -> Result<(), Error>,
) -> Result<(), Error> {
    let own = &options.dowels;
    if own.diameter <= 0.0 || own.length <= 0.0 || own.most == 0 {
        return Ok(());
    }
    let asked = 0.5 * own.length;
    let extra = fit.extra_depth;
    let footprint = |diameter: f64| (fit.footprint)(diameter, asked);
    // An island this small could not hold the smallest one.
    let worth = PI * (own.wall_margin + 0.5 * THINNEST).powi(2);
    let mut scales = vec![1.0];
    if own.scale_down {
        scales.extend(
            [0.75, 0.5]
                .into_iter()
                .filter(|s| own.diameter * s >= THINNEST - 1e-9),
        );
    }
    let mut handled = vec![false; options.manual.len()];

    for (face_index, mates) in plan.mates_by_face().into_iter().enumerate() {
        stop()?;
        let plane_index = plan.faces[face_index].plane;
        let plane = plan.planes[plane_index];
        let axis = plane.axis;
        let across = [u_axis(axis), v_axis(axis)];
        let cell = plan.parts[plan.faces[face_index].below].cell;
        let rect = grid.rectangle(axis, across.map(|a| cell[a]));
        // To the next plane of the axis; the model's end is the depth's.
        let beside = &grid.planes[axis];
        let under = plane
            .index
            .checked_sub(1)
            .map_or(f64::INFINITY, |i| plane.at - beside[i]);
        let over = beside
            .get(plane.index + 1)
            .map_or(f64::INFINITY, |next| next - plane.at);

        for mate_index in mates {
            let mate = &plan.mates[mate_index];
            let mut islands: Vec<ExPolygon> = mate
                .patches
                .iter()
                .filter(|patch| patch.area_mm2() >= LEAST_FACE)
                .cloned()
                .collect();
            islands.sort_by(|a, b| b.area_mm2().total_cmp(&a.area_mm2()));
            plan.faces[face_index].islands += islands.len();
            if islands.is_empty() {
                continue;
            }
            let mut had_room = false;
            // Half of what a dowel at a place may be, by the material round
            // its hole.
            let half_at = |at: [f64; 2], wide: f64| {
                let (mut up, mut down) = (f64::INFINITY, f64::INFINITY);
                for k in 0..9 {
                    let mut p = at;
                    if k > 0 {
                        let turn = 2.0 * PI * f64::from(k - 1) / 8.0;
                        p[0] += wide * turn.cos();
                        p[1] += wide * turn.sin();
                    }
                    let from = on_plane(axis, plane.at, p);
                    up = up.min(depth.along(from, axis, true));
                    down = down.min(depth.along(from, axis, false));
                }
                asked
                    .min(up.min(down) - own.least_material - extra)
                    .min(over.min(under) - own.keep_out - extra)
            };
            // The rectangle, less a band along each plane it ends at.
            let allowed = |wide: f64| {
                let band = wide + own.keep_out;
                let mut out = rect;
                for (k, a) in across.into_iter().enumerate() {
                    if cell[a] > 0 {
                        out[0][k] += band;
                    }
                    if cell[a] + 1 < grid.counts[a] {
                        out[1][k] -= band;
                    }
                }
                out
            };
            let mut chosen_at = |scale: f64| -> Result<Vec<Chosen>, Error> {
                let diameter = own.diameter * scale;
                let wide = footprint(diameter);
                let mut found = Vec::with_capacity(islands.len());
                for (island, region) in islands.iter().enumerate() {
                    let mut own_places = Vec::new();
                    let mut accept = |at: [f64; 2]| {
                        had_room = true;
                        let half = half_at(at, wide);
                        let holds = half >= LEAST_HALF * diameter;
                        if holds {
                            own_places.push(Chosen {
                                at,
                                half,
                                island,
                                manual: false,
                            });
                        }
                        holds
                    };
                    pick_sites(
                        region,
                        allowed(wide),
                        own.wall_margin + wide,
                        own.most,
                        own.spacing,
                        &mut accept,
                    )?;
                    found.push(own_places);
                }
                Ok(in_turn(&found, own.most))
            };
            let mut chosen = Vec::new();
            let mut level = 0;
            for (index, scale) in scales.iter().enumerate() {
                chosen = chosen_at(*scale)?;
                level = index;
                if !chosen.is_empty() {
                    break;
                }
            }
            if chosen.len() == 1 && own.is_round() && own.most >= 2 {
                for (index, scale) in scales.iter().enumerate().skip(level + 1) {
                    let two = chosen_at(*scale)?;
                    if two.len() >= 2 {
                        chosen = two;
                        level = index;
                        break;
                    }
                }
            }

            let none_found = chosen.is_empty();
            if none_found {
                level = 0;
            }
            let diameter = own.diameter * scales[level];
            let wide = footprint(diameter);
            let on_this = |site: &ManualSite| {
                site.axis == axis
                    && site.index == plane.index
                    && (site.plane_at - plane.at).abs() <= 1e-6
            };
            let place_of = |site: &ManualSite| {
                let at = across.map(|a| site.at[a]);
                let p = Point2::from_mm(at[0], at[1]);
                let island = islands.iter().position(|i| outline::holds(i, p))?;
                Some((at, island))
            };
            let apart = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
            let mut taken_off = false;
            for (index, site) in options.manual.iter().enumerate() {
                if site.add || handled[index] || !on_this(site) {
                    continue;
                }
                let Some((at, _)) = place_of(site) else {
                    continue;
                };
                handled[index] = true;
                let reach = wide.max(1.0) + 0.5;
                let nearest = chosen
                    .iter()
                    .enumerate()
                    .map(|(index, one)| (apart(one.at, at), index))
                    .filter(|(away, _)| *away <= reach)
                    .min_by(|a, b| a.0.total_cmp(&b.0));
                if let Some((_, nearest)) = nearest {
                    chosen.remove(nearest);
                    taken_off = true;
                }
            }
            for (index, site) in options.manual.iter().enumerate() {
                if !site.add || handled[index] || !on_this(site) {
                    continue;
                }
                let Some((at, island)) = place_of(site) else {
                    continue;
                };
                handled[index] = true;
                let [lo, hi] = allowed(wide);
                let edge = Sides::of(std::slice::from_ref(&islands[island])).distance(at);
                let half = half_at(at, wide);
                let refusal = if (0..2).any(|a| at[a] < lo[a] || at[a] > hi[a]) {
                    Some(ManualRefusal::NearOtherPlane)
                } else if edge < own.wall_margin + wide - 1e-6 {
                    Some(ManualRefusal::NearEdge)
                } else if chosen
                    .iter()
                    .any(|one| apart(one.at, at) < own.spacing - 1e-6)
                {
                    Some(ManualRefusal::NearDowel)
                } else if half < LEAST_HALF * diameter {
                    Some(ManualRefusal::TooLittleMaterial)
                } else {
                    None
                };
                match refusal {
                    Some(why) => plan
                        .warnings
                        .push(Warning::ManualRefused { site: index, why }),
                    None => chosen.push(Chosen {
                        at,
                        half,
                        island,
                        manual: true,
                    }),
                }
            }
            if chosen.is_empty() {
                // One whose dowels the user took off is as asked for.
                if !taken_off {
                    plan.warnings.push(Warning::NoDowel {
                        mate: mate_index,
                        too_thin: had_room,
                    });
                }
                continue;
            }

            let mut has = vec![false; islands.len()];
            for one in &chosen {
                has[one.island] = true;
                let index = plan.sites.len();
                let mate = &mut plan.mates[mate_index];
                mate.sites.push(index);
                plan.faces[face_index].sites.push(index);
                plan.sites.push(Site {
                    plane: plane_index,
                    face: face_index,
                    mate: mate_index,
                    at: on_plane(axis, plane.at, one.at),
                    diameter,
                    half_length: one.half,
                    footprint: wide,
                    shortened: one.half < asked - 1e-6,
                    scaled_down: level > 0,
                    manual: one.manual,
                    name: format!("{}-{}", mate.code, mate.sites.len()),
                });
            }
            let without = islands
                .iter()
                .zip(&has)
                .filter(|(island, has)| !**has && island.area_mm2() >= worth)
                .count();
            if without > 0 {
                plan.warnings.push(Warning::IslandsWithoutDowel {
                    mate: mate_index,
                    count: without,
                });
            }
            if chosen.len() == 1 && own.is_round() {
                plan.warnings
                    .push(Warning::DowelCanTurn { mate: mate_index });
            }
            if level > 0 {
                plan.warnings.push(Warning::DowelScaledDown {
                    mate: mate_index,
                    diameter,
                });
            }
            let shortest = chosen.iter().map(|one| one.half).fold(asked, f64::min);
            if shortest < asked - 1e-6 {
                plan.warnings.push(Warning::DowelShortened {
                    mate: mate_index,
                    length: 2.0 * shortest,
                });
            }
        }
    }
    // One added on a plane that stands where it did, but on no material.
    for (index, site) in options.manual.iter().enumerate() {
        let stands = plan
            .plane_index(site.axis, site.index)
            .is_some_and(|plane| (plan.planes[plane].at - site.plane_at).abs() <= 1e-6);
        if site.add && !handled[index] && stands {
            plan.warnings.push(Warning::ManualRefused {
                site: index,
                why: ManualRefusal::NotOnFace,
            });
        }
    }
    Ok(())
}
