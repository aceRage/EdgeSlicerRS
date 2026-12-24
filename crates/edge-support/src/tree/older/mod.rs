//! The older tree styles, `tree_slim`, `tree_strong` and `tree_hybrid`, a
//! port of the reference's TreeSupport.cpp: a point under every bit of
//! overhang, carried down layer by layer as a branch.
//!
//! - `space`: where a branch may be (`TreeSupportData`);
//! - `contacts`: the points (`generate_contact_points`);
//! - `nodes`: how they come down, join and are smoothed (`drop_nodes`,
//!   `smooth_nodes`);
//! - `draw`: what they come to on each layer (`draw_circles`);
//! - `raft`: what they stand on, where the part has one;
//! - this module: the lines (`generate_toolpaths`).
//!
//! The layers are the part's, as with `independent_support_layer_height`
//! off in the reference.

mod contacts;
mod draw;
mod nodes;
pub(crate) mod raft;
mod space;
#[cfg(test)]
mod tests;

use edge_clip::Join;
use edge_extrusion::{ExtrusionPath, Flow, Role};
use edge_geom::{ExPolygon, Point2, scaled};
use rayon::prelude::*;

use super::geometry::{offset, offset2, union};
use super::{overhangs, paths};
use crate::nozzles::{Kind, Level, Piece};
use crate::raft::{Reaching, sheathed};
use crate::settings::{OlderTree, Pattern};
use crate::{Claims, Job, Laid, SupportError, SupportSettings, fill};
use draw::{Body, Drawn};
use nodes::Rules;

pub(crate) fn build(
    job: &Job<'_>,
    claims: &Claims,
    style: OlderTree,
) -> Result<(Vec<Vec<ExtrusionPath>>, Reaching), SupportError> {
    let settings = job.settings;
    // Over a raft and its gap, the part's own layers alone.
    let ground = job.ground();
    let slices = &job.slices[ground..];
    let count = slices.len();
    let mut lines = vec![Vec::new(); job.slices.len()];
    let mut top = 0.0;
    let (heights, tops): (Vec<f64>, Vec<f64>) = (0..job.slices.len())
        .map(|layer| {
            top += job.height_of(layer);
            (job.height_of(layer), top)
        })
        .skip(ground)
        .unzip();
    let base_radius = (settings.tree_branch_diameter / 2.0).max(nodes::MIN_RADIUS);
    let lean = settings.tree_branch_angle.to_radians().tan();
    let rules = Rules {
        slim: style == OlderTree::Slim,
        strong: style == OlderTree::Strong,
        on_bed_only: settings.on_build_plate_only,
        base_radius,
        growth: (settings.tree_branch_diameter_angle.to_radians())
            .clamp(0.0, std::f64::consts::FRAC_PI_2 - 1e-4),
        lean,
        walls: settings.tree_wall_count,
        line_width: settings.flow(job.layer_height, false)?.width,
        layer_height: job.layer_height,
        has_roofs: settings.interface_top_layers > 0,
        heights,
        tops,
    };
    let held = overhangs::detect_typed(job)?;
    let space = space::Space::new(
        slices,
        rules.heights.iter().map(|height| height * lean).collect(),
        settings.xy_distance,
    )?;
    // Nothing for a part no thicker than the gap.
    if count <= gap_layers(job) + 2 {
        return Ok((lines, Reaching::default()));
    }
    let layout = contacts::Layout {
        apart: settings.tree_branch_distance,
        bridge: settings.max_bridge_length,
        hybrid: style == OlderTree::Hybrid,
        roofs: settings.interface_top_layers,
        gap: settings.top_z_distance,
    };
    let placed = contacts::place(&rules, &space, &held[ground..], &layout)?;
    let mut nodes = nodes::Nodes {
        all: placed.all.clone(),
        by_layer: placed.by_layer.clone(),
    };
    nodes::drop(&mut nodes, &space, &rules)?;
    nodes::smooth(&mut nodes);
    let mut drawn = draw::draw(job, slices, &rules, &space, &nodes, &placed)?;
    let filled = match settings.base_pattern {
        Pattern::Hollow => Filled::Nothing,
        Pattern::Default if style == OlderTree::Hybrid => Filled::Wide,
        Pattern::Default => Filled::Nothing,
        // The branches alone make sure that nothing of a body is let down.
        Pattern::Lightning => Filled::Nothing,
        Pattern::Lines | Pattern::Grid | Pattern::Honeycomb => Filled::All,
    };
    let lightning = settings.base_pattern == Pattern::Lightning;
    let branches = match lightning {
        true => branches(job, &rules, &drawn)?,
        false => vec![Vec::new(); drawn.len()],
    };
    if filled == Filled::Nothing && !lightning {
        draw::hold_holes(&mut drawn, rules.line_width)?;
    }
    let covers = match claims.settings.iter().any(|own| own.ironing.is_some()) {
        true => (drawn.iter())
            .map(|drawn| {
                let dense = [&drawn.roofs, &drawn.lowest_roofs, &drawn.floors];
                (drawn.base.iter().map(|body| body.area.clone()))
                    .chain(dense.into_iter().flatten().cloned())
                    .collect()
            })
            .collect(),
        false => Vec::new(),
    };
    // Roofs and floors are counted by themselves (`roof_interface_id`), here
    // also where only a part asks for lines that turn, not as there.
    let mut turn = (0, 0);
    let turns: Vec<(usize, usize)> = (drawn.iter())
        .map(|drawn| {
            let own = turn;
            turn.0 += usize::from(!drawn.roofs.is_empty() || !drawn.lowest_roofs.is_empty());
            turn.1 += usize::from(!drawn.floors.is_empty());
            own
        })
        .collect();
    let plan = Plan {
        filled,
        covers: &covers,
        turns: &turns,
        branches: &branches,
    };
    // Lightning grows in the layers as they are
    // (`fold_base_areas_multi_diameter`).
    let slabs = match lightning {
        true => None,
        false => folded(job, claims, &mut drawn)?,
    };
    let paths: Vec<Vec<ExtrusionPath>> = (drawn.par_iter().enumerate())
        .map(|(layer, drawn)| {
            let slab = slabs.as_ref().map(|slabs| &slabs[layer]);
            toolpaths(job, claims, layer, drawn, slab, &plan)
        })
        .collect::<Result<_, _>>()?;
    for (layer, paths) in lines[ground..].iter_mut().zip(paths) {
        *layer = paths;
    }
    // A move to a line of a body that stays within that one body needs no
    // retraction: the dense layers are no part of it, and there is none on
    // a raft (GCode.cpp `needs_retraction` asks a tree's `base_areas`).
    let mut reaching = Reaching {
        islands: vec![Vec::new(); ground],
        ..Reaching::default()
    };
    (reaching.islands).extend((drawn.iter().enumerate()).map(|(layer, drawn)| {
        let slab = (slabs.iter()).flat_map(|slabs| &slabs[layer].bodies);
        let bodies = drawn.base.iter().chain(slab);
        bodies.map(|body| body.area.clone()).collect::<Vec<_>>()
    }));
    if job.raft.is_some() {
        // The raft reaches as far as what stands on it.
        let first = &drawn[0];
        reaching.bodies = vec![first.base.iter().map(|body| body.area.clone()).collect()];
        reaching.contacts = first.roofs.iter().chain(&first.floors).cloned().collect();
    }
    Ok((lines, reaching))
}

/// What is woven of a layer's dense areas, and those areas without it.
fn weave(
    job: &Job<'_>,
    drawn: &Drawn,
) -> Result<(crate::interlock::Woven, Vec<ExPolygon>), SupportError> {
    let settings = job.settings;
    let mut both: Vec<ExPolygon> = (drawn.roofs.iter().chain(&drawn.lowest_roofs))
        .cloned()
        .collect();
    let woven = crate::interlock::weave(
        &mut both,
        &crate::interlock::over(&drawn.under, 0, settings),
        &drawn.not_woven,
        0,
        settings,
        job.stripe_spacing(settings)?,
    )?;
    Ok((woven, both))
}

/// What of a layer's bodies a larger nozzle lays in one with those under
/// it (`crate::nozzles`).
struct Slab {
    bodies: Vec<Body>,
    level: Level,
}

/// Takes the slabs out of the bodies, a slab's islands as wide and as slant
/// as the one each is of; the dense layers stay as they are
/// (`fold_base_areas_multi_diameter`). None on a plate of one nozzle size.
fn folded(
    job: &Job<'_>,
    claims: &Claims,
    drawn: &mut [Drawn],
) -> Result<Option<Vec<Slab>>, SupportError> {
    if job.nozzles.is_none() {
        return Ok(None);
    }
    let woven = (drawn.par_iter())
        .map(|drawn| Ok(!weave(job, drawn)?.0.is_empty()))
        .collect::<Result<Vec<_>, SupportError>>()?;
    let piece = |areas: Vec<ExPolygon>| Piece { areas, down: 0 };
    let mut levels: Vec<Level> = (drawn.iter().zip(woven))
        .map(|(drawn, woven)| Level {
            woven,
            feet: piece(drawn.floors.clone()),
            dense: piece(
                (drawn.roofs.iter().chain(&drawn.lowest_roofs))
                    .cloned()
                    .collect(),
            ),
            body: piece(drawn.base.iter().map(|body| body.area.clone()).collect()),
            ..Level::default()
        })
        .collect();
    if claims.settings.len() == 1 {
        job.fold(&mut levels, false)?;
    }
    let slabs = (levels.into_iter().zip(drawn))
        .map(|(level, drawn)| {
            if level.slab.areas.is_empty()
                && (level.body.areas.iter()).eq(drawn.base.iter().map(|body| &body.area))
            {
                let bodies = Vec::new();
                return Ok(Slab { bodies, level });
            }
            let whole = std::mem::take(&mut drawn.base);
            let of = |areas: &[ExPolygon]| -> Result<Vec<Body>, SupportError> {
                (areas.iter())
                    .map(|area| {
                        let mut own = whole.first().cloned().unwrap_or_default();
                        for body in &whole {
                            let both =
                                [std::slice::from_ref(&body.area), std::slice::from_ref(area)];
                            if !super::intersection(both[0], both[1])?.is_empty() {
                                own = body.clone();
                                break;
                            }
                        }
                        own.area = area.clone();
                        Ok(own)
                    })
                    .collect()
            };
            drawn.base = of(&level.body.areas)?;
            let bodies = of(&level.slab.areas)?;
            Ok(Slab { bodies, level })
        })
        .collect::<Result<_, SupportError>>()?;
    Ok(Some(slabs))
}

/// How many layers the gap over a roof takes ([`Rules::gap`]).
fn gap_layers(job: &Job<'_>) -> usize {
    (job.settings.top_z_distance / job.layer_height - 1e-4)
        .ceil()
        .max(0.0) as usize
}

/// The shortest piece of a lightning branch that is laid, in units: 1 mm.
const LEAST_BRANCH: f64 = 1_000_000.0;

/// Which islands of a support's body have lines within their walls.
#[derive(Clone, Copy, PartialEq)]
enum Filled {
    Nothing,
    Wide,
    All,
}

/// What the lines of a layer are laid by that is the same for all or takes
/// the other layers.
struct Plan<'a> {
    filled: Filled,
    /// Everything on each layer, where some are ironed.
    covers: &'a [Vec<ExPolygon>],
    /// How many layers with roofs are under each, and with floors.
    turns: &'a [(usize, usize)],
    /// Each layer's branches within its bodies, where they are filled with
    /// such.
    branches: &'a [Vec<Vec<Point2>>],
}

/// Branches in the bodies that hold up what lies over them: the dense
/// layers, and bodies that end or draw in (`draw_circles`,
/// "with_lightning_infill"). The topmost layer has none, nor the first.
fn branches(
    job: &Job<'_>,
    rules: &Rules,
    drawn: &[Drawn],
) -> Result<Vec<Vec<Vec<Point2>>>, SupportError> {
    let settings = job.settings;
    let bodies = |drawn: &Drawn| -> Vec<ExPolygon> {
        drawn.base.iter().map(|body| body.area.clone()).collect()
    };
    let line = settings.flow(job.layer_height, false)?;
    let inset = -scaled(2.0 * line.width);
    let laid: Vec<usize> = (0..drawn.len())
        .filter(|&layer| {
            let own = &drawn[layer];
            !(own.base.is_empty()
                && own.roofs.is_empty()
                && own.lowest_roofs.is_empty()
                && own.floors.is_empty())
        })
        .collect();
    let (mut own, mut outlines, mut unheld) = (Vec::new(), Vec::new(), Vec::new());
    for pair in laid.windows(2) {
        let (lower, upper) = (pair[0], pair[1]);
        if lower == 0 {
            continue;
        }
        let outline = bodies(&drawn[lower]);
        let within = offset(&outline, inset, Join::MITER)?;
        unheld.push(super::diff(&within, &bodies(&drawn[upper]))?);
        outlines.push(outline);
        own.push(lower);
    }
    // Twice as dense as lines would be, and never sparser than 15 %
    // (Generator.cpp).
    let density = (2.0 * line.spacing / (line.spacing + settings.base_spacing)).clamp(0.15, 1.0);
    let how = edge_infill::LightningHow {
        radius: (scaled(settings.sparse_infill_width()) as f64 / density) as i64,
        // Tangents of 45 degrees.
        overhang: 1.0,
        prune: 1.0,
        straighten: 1.0,
    };
    let heights: Vec<f64> = own.iter().map(|&layer| rules.heights[layer]).collect();
    let mut out = vec![Vec::new(); drawn.len()];
    let grown = edge_infill::branches_under(&outlines, &unheld, &heights, how)?;
    for (layer, branches) in own.into_iter().zip(grown) {
        out[layer] = branches;
    }
    Ok(out)
}

/// One layer's lines. `layer` is the part's.
fn toolpaths(
    job: &Job<'_>,
    claims: &Claims,
    layer: usize,
    drawn: &Drawn,
    slab: Option<&Slab>,
    plan: &Plan<'_>,
) -> Result<Vec<ExtrusionPath>, SupportError> {
    let filled = plan.filled;
    let turns = plan.turns[layer];
    let settings = job.settings;
    let whole = layer + job.ground();
    let first = whole == 0;
    let level = slab.map(|slab| &slab.level);
    let mut out = Vec::new();
    let bodies = std::iter::once((&drawn.base, 0))
        .chain(slab.map(|slab| (&slab.bodies, slab.level.slab.down)))
        .filter(|(bodies, _)| !bodies.is_empty());
    for (bodies, down) in bodies {
        let from = out.len();
        let line = job.line(Kind::Body, whole, down, level, None)?;
        let flow = line.flow;
        for body in bodies {
            let own = std::slice::from_ref(&body.area);
            if first {
                sheathed(
                    own,
                    flow.spacing / settings.first_layer_density.clamp(0.1, 1.0),
                    settings.angle,
                    &flow,
                    Laid::Swept,
                    &mut out,
                )?;
            } else if filled == Filled::All || (filled == Filled::Wide && body.wide) {
                infilled(own, settings, job.open(&flow)?, &flow, &mut out)?;
            } else {
                let double_over = if body.leans && settings.tree_wall_count == 0 {
                    0.0
                } else {
                    settings.double_wall_over()
                };
                paths::walls(own, &flow, double_over, true, &mut out)?;
                let branches = &plan.branches[layer];
                if !branches.is_empty() {
                    let within = offset(own, -flow.scaled_spacing(), Join::MITER)?;
                    let mut pieces = edge_clip::clip_lines(branches, &within)?;
                    pieces.retain(|piece| super::geometry::polyline_length(piece) >= LEAST_BRANCH);
                    out.extend(pieces.into_iter().map(|points| ExtrusionPath {
                        points,
                        role: Role::Support,
                        flow,
                        in_turn: false,
                        part: 0,
                    }));
                }
            }
        }
        line.ask(&mut out[from..]);
    }
    let count = job.slices.len();
    // The part's layer a roof is under, and the one a floor is on.
    let over = (whole + 1 + gap_layers(job)).min(count - 1);
    let under = whole.saturating_sub(1 + job.gap_below);
    let mut ironed = Vec::new();
    let (mut roofs, mut lowest) = (drawn.roofs.clone(), drawn.lowest_roofs.clone());
    if settings.interlock.is_some() {
        // Woven for the object as a whole: its stripes are in the object's
        // own filament, whatever a part has the rest of its dense layers in
        // (a limit the reference states in `generate_toolpaths`).
        let (woven, both) = weave(job, drawn)?;
        if !woven.is_empty() {
            roofs = crate::tree::intersection(&roofs, &both)?;
            lowest = crate::tree::intersection(&lowest, &both)?;
            woven.lay(settings, &job.stripes(whole, settings)?, &mut out)?;
        }
    }
    for (group, own) in claims.settings.iter().enumerate() {
        let line = job.line(Kind::Dense, whole, 0, level, Some(own))?;
        let flow = line.flow;
        let dense = flow.spacing + own.top_gap();
        let roofs = claims.piece(&roofs, over, group)?;
        let lowest = claims.piece(&lowest, over, group)?;
        let from_dense = out.len();
        crate::dense::lay(&roofs, own, own.top_gap(), turns.0, &flow, &mut out)?;
        crate::dense::lay(
            &claims.piece(&drawn.floors, under, group)?,
            own,
            own.bottom_interface_spacing,
            turns.1,
            &flow,
            &mut out,
        )?;
        // The lowest dense layer lies on open walls: an edge first.
        for area in union(&lowest)? {
            let area = [area];
            let edge = offset(&area, -flow.scaled_spacing() / 2, Join::Square)?;
            outlines(&edge, &flow, Role::SupportInterface, &mut out);
            fill(
                &offset(&area, -flow.scaled_spacing(), Join::Square)?,
                dense,
                own.dense_angle(turns.0),
                Role::SupportInterface,
                &flow,
                Laid::Swept,
                &mut out,
            )?;
        }
        own.asks_for(&mut out[from_dense..]);
        line.ask(&mut out[from_dense..]);
        if own.ironing.is_some() && whole > 0 {
            // A dense layer alone is the lowest and the topmost in one. The
            // reference irons none then, as it looks for the others only.
            let alone = own.interface_top_layers == 1;
            let tops = if alone {
                &drawn.lowest_roofs
            } else {
                &drawn.roofs
            };
            let tops = claims.piece(tops, over, group)?;
            let above = plan.covers.get(layer + 1).map_or(&[][..], Vec::as_slice);
            let from = ironed.len();
            let nominal = settings.flow(job.height_of(whole), false)?;
            crate::dense::iron(&tops, above, own, 0, &nominal, &mut ironed)?;
            own.asks_for(&mut ironed[from..]);
            line.ask(&mut ironed[from..]);
        }
    }
    out.extend(ironed);
    Ok(out)
}

/// A body with lines `spacing` mm apart in it (`make_perimeter_and_infill`): as many walls as
/// are set, or none but where it is too thin to stand without.
fn infilled(
    area: &[ExPolygon],
    settings: &SupportSettings,
    spacing: f64,
    flow: &Flow,
    out: &mut Vec<ExtrusionPath>,
) -> Result<(), SupportError> {
    let thin = || -> Result<bool, SupportError> {
        Ok(offset(area, -scaled(spacing * 1.5), Join::MITER)?.is_empty())
    };
    let walls = match settings.tree_wall_count {
        0 => usize::from(thin()?),
        walls => walls,
    };
    let step = flow.scaled_spacing();
    let mut wall = offset(area, -step / 2, Join::Square)?;
    for number in 0..walls {
        if number > 0 {
            wall = offset2(&wall, -step * 7 / 5, step * 2 / 5)?;
        }
        outlines(&wall, flow, Role::Support, out);
    }
    let within = offset(area, -step * walls as i64, Join::Square)?;
    let laid = settings.body_laid(Laid::Swept);
    fill(
        &within,
        spacing,
        settings.angle,
        Role::Support,
        flow,
        laid,
        out,
    )
}

/// The outlines of some regions, each a closed line.
fn outlines(regions: &[ExPolygon], flow: &Flow, role: Role, out: &mut Vec<ExtrusionPath>) {
    for ring in regions.iter().flat_map(ExPolygon::rings) {
        out.push(ExtrusionPath {
            points: super::geometry::closed_line(ring),
            role,
            flow: *flow,
            in_turn: false,
            part: 0,
        });
    }
}
