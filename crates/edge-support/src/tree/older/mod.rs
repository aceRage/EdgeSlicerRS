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
use edge_geom::{Coord, ExPolygon, Point2, Polygon, scaled};
use rayon::prelude::*;

use super::geometry::{Polys, contains, diff, offset, offset2, union};
use super::{overhangs, paths};
use crate::nozzles::{Kind, Level, Piece};
use crate::raft::{Reaching, in_order, sheathed};
use crate::settings::{OlderTree, Pattern};
use crate::{Claims, Job, Laid, SupportError, SupportSettings, fill};
use draw::{Body, Drawn};
use nodes::Rules;

/// How thick layers asked for with `heights` come out, and where each ends
/// over the bed, `raised` by a raft. A thickness is where the layer ends
/// less where it begins, summed up from the first, and so a hair off what
/// was asked for (Slicing.cpp `generate_object_layers`, PrintObjectSlice.cpp
/// `new_layers`): a tip a step from the next is less than a step from it, or
/// not, by that hair.
fn thicknesses(heights: impl Iterator<Item = f64>, raised: f64) -> (Vec<f64>, Vec<f64>) {
    let mut top = 0.0;
    heights
        .map(|height| {
            let bottom = top;
            top += height;
            (top - bottom, top + raised)
        })
        .unzip()
}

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
    let raised: f64 = (0..ground).map(|layer| job.height_of(layer)).sum();
    let (heights, tops) = thicknesses(
        (ground..job.slices.len()).map(|layer| job.thickness_of(layer)),
        raised,
    );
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
    )?
    .round_walls(match &job.annotations.planned {
        Some(planned) => (0..count)
            .map(|layer| planned.in_the_way(ground + layer).to_vec())
            .collect(),
        None => Vec::new(),
    });
    // Nothing for a part no thicker than the gap.
    let made_for = held.iter().map(|held| held.areas.clone()).collect();
    if count <= gap_layers(job) + 2 {
        let reaching = Reaching {
            made_for,
            ..Reaching::default()
        };
        return Ok((lines, reaching));
    }
    let layout = contacts::Layout {
        apart: settings.tree_branch_distance,
        bridge: settings.max_bridge_length,
        hybrid: style == OlderTree::Hybrid,
        roofs: settings.interface_top_layers,
        gap: settings.top_z_distance,
    };
    let placed = contacts::place(
        &rules,
        &space,
        &held[ground..],
        &layout,
        job.annotations.size,
    )?;
    let mut nodes = nodes::Nodes {
        all: placed.all.clone(),
        by_layer: placed.by_layer.clone(),
    };
    nodes::drop(&mut nodes, &space, &rules)?;
    nodes::smooth(&mut nodes);
    let mut drawn = draw::draw(
        job,
        slices,
        &rules,
        &space,
        &nodes,
        &placed,
        &held[ground..],
    )?;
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
        draw::hold_holes(&mut drawn, &space, rules.line_width)?;
    }
    let covers: Vec<Polys> = (drawn.iter())
        .map(|drawn| {
            let dense = [&drawn.roofs, &drawn.lowest_roofs, &drawn.floors];
            (drawn.base.iter().map(|body| body.area.clone()))
                .chain(dense.into_iter().flatten().cloned())
                .collect()
        })
        .collect();
    let ironed = claims.settings.iter().any(|own| own.ironing.is_some());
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
        covers: if ironed { &covers } else { &[] },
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
        covers: vec![Vec::new(); ground],
        made_for,
        ..Reaching::default()
    };
    (reaching.islands).extend((drawn.iter().enumerate()).map(|(layer, drawn)| {
        let slab = (slabs.iter()).flat_map(|slabs| &slabs[layer].bodies);
        let bodies = drawn.base.iter().chain(slab);
        bodies.map(|body| body.area.clone()).collect::<Vec<_>>()
    }));
    reaching.covers.extend(covers);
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

/// How far around it the tip of a branch holds up what is over it: twice as
/// dense as lines `apart` would be, and never sparser than 15 %
/// (Generator.cpp, `generate_toolpaths`). In floats, as there: a unit more or
/// less moves every point that is held up, and which of them comes first goes
/// by where it lies.
fn held_by_a_tip(width: f64, spacing: f32, apart: f64) -> i64 {
    let spacing = f64::from(spacing);
    let density = (2.0 * spacing / (spacing + apart)).min(1.0) as f32;
    (scaled(width) as f32 / density.max(0.15)) as i64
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
    let how = edge_infill::LightningHow {
        radius: held_by_a_tip(
            settings.sparse_infill_width(),
            line.float_spacing(),
            settings.base_spacing,
        ),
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
    let level = slab.map(|slab| &slab.level);
    let mut out = Vec::new();
    let bodies = std::iter::once((&drawn.base, 0))
        .chain(slab.map(|slab| (&slab.bodies, slab.level.slab.down)))
        .filter(|(bodies, _)| !bodies.is_empty());
    for (bodies, down) in bodies {
        let from = out.len();
        let line = job.line(Kind::Body, whole, down, level, None)?;
        let flow = line.flow;
        // Lines in a body have their distance from one another in the layer
        // they are in (`support_spacing`), in a slab by its topmost.
        let open = Flow::new(flow.width, job.laid_by(whole), flow.nozzle_diameter)?.spacing
            + settings.base_spacing;
        for body in bodies {
            let from = out.len();
            // A slab on the bed is a first layer too.
            if whole == down {
                sheathed(
                    &with_strays(&body.area)?,
                    (
                        flow.spacing / settings.first_layer_density.clamp(0.1, 1.0),
                        settings.angle,
                    ),
                    &flow,
                    Laid::Swept,
                    true,
                    &mut out,
                )?;
            } else if filled == Filled::All || (filled == Filled::Wide && body.wide) {
                let own = std::slice::from_ref(&body.area);
                infilled(own, settings, open, &flow, &mut out)?;
            } else {
                let double_over = if body.leans && settings.tree_wall_count == 0 {
                    0.0
                } else {
                    settings.double_wall_over()
                };
                let own = &with_strays(&body.area)?[..];
                paths::walls(own, &flow, double_over, &mut out)?;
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
            // Its walls first and then what is in them (`base_eec`).
            in_order(&mut out[from..]);
        }
        line.ask(&mut out[from..]);
    }
    let count = job.slices.len();
    // The part's layer a roof is under, and the one a floor is on.
    let (mut over, mut depth) = (whole + 1, 0.0);
    while over < count - 1 && depth < settings.top_z_distance - 1e-4 {
        depth += job.thickness_of(over);
        over += 1;
    }
    let over = over.min(count - 1);
    let under = whole.saturating_sub(1 + job.air.below(whole));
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

/// A body as it is laid.
///
/// A hole on its way down goes to the first body that takes it, which is not
/// always the one it was in: one that is not moved aside is taken to reach
/// the object's middle (`draw_circles`, `pt_far_on_poly`), and so a branch
/// there gets the holes of the others. What of a hole lies beside its body is
/// none of it as long as each reaches into it. Where one does not, or is
/// larger than the body, all is laid but what is in one hole and no more:
/// the reference goes by which way round an outline is only within one that
/// is round it (ClipperUtils.cpp `c2_offset_as_group`, and what follows where
/// it does not hold). The walls over them stand on it.
fn with_strays(area: &ExPolygon) -> Result<Polys, SupportError> {
    let box_of = |ring: &Polygon| {
        let far = (Coord::MAX, Coord::MAX, Coord::MIN, Coord::MIN);
        ring.points.iter().fold(far, |to, p| {
            (to.0.min(p.x), to.1.min(p.y), to.2.max(p.x), to.3.max(p.y))
        })
    };
    let size = |ring: &Polygon| ring.signed_area_mm2().abs();
    let (own, round) = (size(&area.contour), box_of(&area.contour));
    let whole = [ExPolygon {
        contour: area.contour.clone(),
        holes: Vec::new(),
    }];
    let beside = |hole: &Polygon| {
        let of = box_of(hole);
        let boxed = round.0 < of.0 && round.1 < of.1 && round.2 > of.2 && round.3 > of.3;
        !boxed || size(hole) > own || !hole.points.iter().any(|&p| contains(&whole, p))
    };
    match area.holes.iter().any(beside) {
        true => union(std::slice::from_ref(area)),
        false => Ok(vec![area.clone()]),
    }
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
    // From the outside in, one piece and what is in it after another
    // (`_make_loops`).
    let mut whole = offset(area, -step / 2, Join::Square)?;
    whole.reverse();
    let mut left = vec![(walls, whole)];
    while let Some((walls, mut pieces)) = left.pop() {
        let Some(piece) = pieces.pop().filter(|_| walls > 0) else {
            continue;
        };
        let piece = [piece];
        outlines(&piece, flow, Role::Support, out);
        left.push((walls, pieces));
        if walls > 1 {
            left.push((walls - 1, offset2(&piece, -step * 7 / 5, step * 2 / 5)?));
        }
    }
    let within = offset(area, -step * walls as i64, Join::Square)?;
    let laid = settings.body_laid(Laid::Swept);
    let mut lines = Vec::new();
    let mut beside = match walls {
        0 => offset(area, -step / 2, Join::Square)?,
        _ => Polys::new(),
    };
    for region in within {
        let from = lines.len();
        let region = [region];
        fill(
            &region,
            spacing,
            settings.angle,
            Role::Support,
            flow,
            laid,
            &mut lines,
        )?;
        if !beside.is_empty() {
            beside = off_lines(beside, &lines[from..], settings.angle, flow)?;
        }
    }
    // What is left beside the lines has a wall round it, where it is wide
    // enough for one.
    let width = flow.scaled_width();
    for piece in beside {
        let piece = [piece];
        if !offset(&piece, -width, Join::MITER)?.is_empty() {
            outlines(&piece, flow, Role::Support, out);
        }
    }
    out.append(&mut lines);
    Ok(())
}

/// What of `area` lies past the first or the last of some `lines` that go
/// along `angle` (`make_perimeter_and_infill`, "extend bounding box on
/// x-axis"): their box is taken off, and 10 mm beyond their ends.
fn off_lines(
    area: Polys,
    lines: &[ExtrusionPath],
    angle: f64,
    flow: &Flow,
) -> Result<Polys, SupportError> {
    let points = || lines.iter().flat_map(|line| &line.points);
    let Some(&first) = points().next() else {
        return Ok(area);
    };
    let (mut low, mut high) = (first, first);
    for point in points() {
        (low.x, low.y) = (low.x.min(point.x), low.y.min(point.y));
        (high.x, high.y) = (high.x.max(point.x), high.y.max(point.y));
    }
    let past = scaled(10.0);
    let angle = angle.to_radians();
    if angle.cos() >= angle.sin() {
        (low.x, high.x) = (low.x - past, high.x + past);
    } else {
        (low.y, high.y) = (low.y - past, high.y + past);
    }
    let corners = [
        (low.x, low.y),
        (high.x, low.y),
        (high.x, high.y),
        (low.x, high.y),
    ];
    let reached = ExPolygon {
        contour: Polygon {
            points: corners.map(|(x, y)| Point2 { x, y }).to_vec(),
        },
        holes: Vec::new(),
    };
    let half = 0.5 * flow.scaled_width() as f64;
    diff(&area, &edge_clip::offset_by(&[reached], half, Join::MITER)?)
}

/// The outlines of some regions, each a loop begun anywhere on it.
fn outlines(regions: &[ExPolygon], flow: &Flow, role: Role, out: &mut Vec<ExtrusionPath>) {
    for ring in regions.iter().flat_map(ExPolygon::rings) {
        out.push(ExtrusionPath {
            points: super::geometry::closed_line(ring),
            role,
            flow: *flow,
            in_turn: false,
            part: ExtrusionPath::ROUND,
        });
    }
}
