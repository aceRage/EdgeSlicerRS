//! Organic tree supports, a port of the reference's (TreeSupport3D.cpp,
//! TreeModelVolumes.cpp), which is what `tree(auto)` with the default
//! style builds (SupportParameters.hpp: "Orca: use organic as default").
//!
//! The steps are the reference's, each in its own module:
//!
//! - `overhangs`: what is held up (TreeSupport::detect_overhangs);
//! - `volumes`: where a branch of each radius may be on each layer, worked
//!   out up front (TreeModelVolumes);
//! - `tips`: roofs under the overhangs and tips under them
//!   (generate_initial_areas);
//! - `pathing`: every branch carried down as the whole area its centre
//!   could be in, areas that meet merged (create_layer_pathing);
//! - `nodes`: a centre picked in each area from the bed up
//!   (create_nodes_from_area);
//! - `branch`: the branches smoothed, built as tubes and sliced
//!   (organic_draw_branches);
//! - this module: dense layers at the top and foot
//!   (generate_interface_layers), the first layer spread out
//!   (generate_raft_base) and the lines (generate_support_toolpaths,
//!   with `paths` for a branch's walls).

mod branch;
mod config;
mod element;
pub(crate) mod geometry;
mod nodes;
pub(crate) mod older;
pub(crate) mod overhangs;
mod pathing;
pub(crate) mod paths;
mod tips;
mod volumes;

use edge_clip::Join;
use edge_extrusion::{ExtrusionPath, Flow};
use edge_geom::{ExPolygon, scaled};
use rayon::prelude::*;

use crate::nozzles::{Kind, Level, Piece};
use crate::raft::{Raft, Reaching, sheathed, spread_out};
use crate::settings::Pattern;
use crate::{Claims, Job, Laid, SupportError};
use config::{EPSILON, SCALED_EPSILON, TreeConfig};
use geometry::{Polys, diff, intersection, offset, simplify, union};

/// What the trees put on each layer, before it is turned into lines.
struct Layers {
    base: Vec<Polys>,
    /// Dense layers: the contact right under what is held up, and the
    /// interfaces under it and at a foot on the part.
    /// By the parts whose settings they go by (`Claims`).
    dense: Vec<Dense>,
}

struct Dense {
    contacts: Vec<Polys>,
    interfaces: Vec<Polys>,
    /// Interfaces that come from a foot, laid at the foot's spacing.
    bottom_interfaces: Vec<Polys>,
}

pub(crate) fn build(
    job: &Job<'_>,
    claims: &Claims,
) -> Result<(Vec<Vec<ExtrusionPath>>, Reaching), SupportError> {
    let count = job.slices.len();
    let mut clock = Clock::new();
    let config = TreeConfig::new(job)?;
    let held = overhangs::detect_typed(job)?;
    let overhangs = overhangs::detect(&held)?;
    let made_for = held.into_iter().map(|held| held.areas).collect();
    clock.lap("overhangs");
    // The highest layer a tip can be on (`precalculate`).
    let Some(highest) = overhangs
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(_, overhang)| !overhang.is_empty())
        .map(|(layer, _)| layer)
        .max()
    else {
        return Ok((vec![Vec::new(); count], Reaching::default()));
    };
    let max_layer = highest.saturating_sub(config.z_distance_top_layers);
    if max_layer == 0 {
        let reaching = Reaching {
            made_for,
            ..Reaching::default()
        };
        return Ok((vec![Vec::new(); count], reaching));
    }
    let mut volumes = volumes::Volumes::new(job.slices, &config)?;
    volumes.anti_overhang = (0..count)
        .map(|layer| {
            // Nor through what walls hold, or the walls themselves
            // (`append_fin_wall_blockers`, `append_fin_wall_obstacles`).
            let mut kept_off = job.annotations.blocking_volume(layer).to_vec();
            if let Some(planned) = &job.annotations.planned {
                kept_off.extend(planned.walled(layer).cloned());
            }
            kept_off
        })
        .collect();
    volumes.precalculate(&config, max_layer)?;
    clock.lap("volumes");
    let mut tips = tips::place(&volumes, &config, &overhangs, job.settings.angle, claims)?;
    clock.lap("tips");
    let mut elements = tips.layers;
    elements.resize(max_layer, Vec::new());
    if let Some(raft) = job.raft {
        over_raft(job, raft, &mut elements, &mut tips.roofs)?;
    }
    pathing::create_layer_pathing(&volumes, &config, &mut elements)?;
    clock.lap("pathing");
    nodes::create_nodes_from_area(&volumes, &config, &mut elements)?;
    clock.lap("nodes");
    let mut drawn = branch::draw(job, &volumes, &config, &mut elements)?;
    for (polys, layer, above) in std::mem::take(&mut drawn.roofs) {
        tips.roofs.add(polys, layer, above);
    }
    clock.lap("draw");
    let mut layers = finish(job, &config, claims, drawn, tips.roofs)?;
    // What of them is in the raft is drawn with it.
    let mut reaching = match job.raft {
        Some(raft) => in_raft(raft, &mut layers),
        None => Reaching::default(),
    };
    clock.lap("interfaces");
    // The topmost ones as they were made: the layers under them are woven by
    // these, whatever is laid in one.
    let tops: Vec<Vec<Polys>> = (layers.dense.iter())
        .map(|dense| dense.contacts.clone())
        .collect();
    let covers = covers(claims, &layers)?;
    let turns = turns(job, claims, &layers, &reaching.dense_on);
    let levels = folded(job, claims, &mut layers)?;
    let plan = Plan {
        tops: &tops,
        covers: &covers,
        turns: &turns,
        levels: levels.as_deref(),
    };
    let (mut out, islands) = toolpaths(job, claims, &layers, &plan)?;
    clock.lap("toolpaths");
    out.resize(count, Vec::new());
    reaching.islands = islands;
    reaching.made_for = made_for;
    Ok((out, reaching))
}

/// Takes the tips and roofs out of a raft that would start in it
/// (TreeSupport3D.cpp `finalize_raft_contact`): tips under its contact
/// layer are dropped, and those on it wherever they are inside it. The
/// contact layer itself is a roof like the others (`generate_raft_contact`),
/// so the branches passing right by it are dense there too.
fn over_raft(
    job: &Job<'_>,
    raft: &Raft,
    elements: &mut [Vec<element::Element>],
    roofs: &mut tips::Roofs,
) -> Result<(), SupportError> {
    let contact_layer = raft.layers.len() - 1;
    let contact = offset(
        job.slices[job.ground()],
        scaled(job.settings.raft_expansion.max(0.0)),
        Join::MITER,
    )?;
    for (layer, tips) in elements.iter_mut().enumerate().take(contact_layer + 1) {
        if layer < contact_layer {
            tips.clear();
        } else {
            tips.retain(|tip| !geometry::contains(&contact, tip.state.target_position));
        }
    }
    for layers in [&mut roofs.contacts, &mut roofs.interfaces] {
        for polys in layers.iter_mut().take(contact_layer) {
            polys.clear();
        }
    }
    if roofs.contacts.len() <= contact_layer {
        roofs.contacts.resize(contact_layer + 1, Polys::new());
    }
    roofs.contacts[contact_layer].extend(contact);
    Ok(())
}

/// Takes what of the supports is in the raft out of their layers.
fn in_raft(raft: &Raft, layers: &mut Layers) -> Reaching {
    let count = raft.layers.len();
    let taken = |layers: &mut Vec<Polys>| -> Vec<Polys> {
        let mut taken: Vec<Polys> = (layers.iter_mut().take(count))
            .map(std::mem::take)
            .collect();
        taken.resize(count, Polys::new());
        taken
    };
    // The raft is the object's (`Claims::new`), the first group's.
    let own = &mut layers.dense[0];
    let mut dense = taken(&mut own.interfaces);
    Reaching {
        dense_on: dense.iter().map(|polys| !polys.is_empty()).collect(),
        contacts: taken(&mut own.contacts).swap_remove(count - 1),
        // The raft is made round the lowest of them (`generate_raft_base`
        // takes the first).
        dense: (dense.iter().find(|polys| !polys.is_empty()))
            .cloned()
            .unwrap_or_default(),
        beside: dense.swap_remove(count - 1),
        bodies: taken(&mut layers.base),
        trees: true,
        ..Reaching::default()
    }
}

/// Times each step when `EDGE_TREE_TIMES` is set, to stderr.
struct Clock {
    on: bool,
    last: std::time::Instant,
}

impl Clock {
    fn new() -> Self {
        Self {
            on: std::env::var_os("EDGE_TREE_TIMES").is_some(),
            last: std::time::Instant::now(),
        }
    }

    fn lap(&mut self, step: &str) {
        if self.on {
            eprintln!(
                "tree supports: {step} {:.1} ms",
                self.last.elapsed().as_secs_f64() * 1e3
            );
            self.last = std::time::Instant::now();
        }
    }
}

/// `organic_draw_branches`' last step and `generate_interface_layers`:
/// each layer's body, its contacts taken out, and the dense layers.
fn finish(
    job: &Job<'_>,
    config: &TreeConfig,
    claims: &Claims,
    drawn: branch::Drawn,
    roofs: tips::Roofs,
) -> Result<Layers, SupportError> {
    let count = drawn
        .base
        .len()
        .max(roofs.contacts.len())
        .max(roofs.interfaces.len());
    let at = |layers: &[Polys], layer: usize| layers.get(layer).cloned().unwrap_or_default();
    let contacts: Vec<Polys> = (0..count)
        .into_par_iter()
        .map(|layer| union(&at(&roofs.contacts, layer)))
        .collect::<Result<_, _>>()?;
    let roof_interfaces: Vec<Polys> = (0..count)
        .into_par_iter()
        .map(|layer| union(&at(&roofs.interfaces, layer)))
        .collect::<Result<_, _>>()?;
    // The body, less the contacts, and the feet.
    let simplify_to = scaled(0.03).min(config.resolution);
    let pieces: Vec<(Polys, Polys)> = (0..count)
        .into_par_iter()
        .map(|layer| -> Result<(Polys, Polys), SupportError> {
            // Both come united from the drawing. The notches between branches
            // that run into each other are filled, so that their walls are
            // one outline.
            let mut base = crate::smooth::outward(&at(&drawn.base, layer), config.line_width);
            base = simplify(&base, simplify_to)?;
            let mut feet = at(&drawn.bottom_contacts, layer);
            if !contacts[layer].is_empty() && !base.is_empty() {
                base = diff(&base, &contacts[layer])?;
                feet = diff(&feet, &contacts[layer])?;
            }
            if !feet.is_empty() {
                base = diff(&base, &feet)?;
            }
            Ok((union(&base)?, feet))
        })
        .collect::<Result<_, _>>()?;
    let (mut base, feet): (Vec<Polys>, Vec<Polys>) = pieces.into_iter().unzip();

    // Dense layers over the body (generate_interface_layers): the contacts
    // of the layer and the one above projected onto it, and the feet of the
    // layers below, each closed up and rounded, inside the body; and the
    // roofs the tips were placed under.
    let settings = job.settings;
    let flow = settings.flow(job.layer_height, false)?;
    let spacing = flow.scaled_spacing();
    // A foot is printed as the first of its dense layers and projected
    // onto the rest. The reference comes to the same by another way: its
    // organic feet are seeds that are not printed (SupportCommon.cpp
    // `generate_interface_layers`), and lie a layer under the foot
    // (TreeSupport3D.cpp `organic_draw_branches`).
    // What of each layer is a part's: what it holds up is on the part's
    // layer of the same height or one over it, what stands on it over the gap
    // there (`clone_contacts_masked`).
    let split =
        |layers: &[Polys], group: usize, lower: usize| -> Result<Vec<Polys>, SupportError> {
            (layers.par_iter().enumerate())
                .map(|(layer, polys)| claims.piece(polys, layer.saturating_sub(lower), group))
                .collect()
        };
    let mut dense_by = Vec::with_capacity(claims.settings.len());
    for (group, own) in claims.settings.iter().enumerate() {
        let contacts = split(&contacts, group, 0)?;
        let roof_interfaces = split(&roof_interfaces, group, 0)?;
        let feet = split(&feet, group, 1 + job.gap_below)?;
        let top_density = (flow.spacing / (flow.spacing + own.top_gap())).min(1.0);
        let bottom_density =
            (flow.spacing / (flow.spacing + own.bottom_interface_spacing)).min(1.0);
        let island_top = (spacing as f64 / top_density) as i64;
        let island_bottom = (spacing as f64 / bottom_density) as i64;
        let num_top = own.interface_top_layers.saturating_sub(1);
        let num_bottom = own.interface_bottom_layers.saturating_sub(1);
        let present: Vec<usize> = (0..count)
            .filter(|layer| !base[*layer].is_empty())
            .collect();
        let found: Vec<(usize, Polys, bool)> = present
            .par_iter()
            .enumerate()
            .map(
                |(k, &layer)| -> Result<(usize, Polys, bool), SupportError> {
                    let mut top = Vec::new();
                    if num_top > 0 {
                        let top_layer = present[(k + num_top - 1).min(present.len() - 1)];
                        for contact in &contacts[layer..=(top_layer + 1).min(count - 1)] {
                            top.extend(contact.iter().cloned());
                        }
                    }
                    let mut bottom = Vec::new();
                    if num_bottom > 0 && layer > 0 {
                        let lowest = present[k.saturating_sub(num_bottom - 1)].saturating_sub(1);
                        for foot in &feet[lowest..layer] {
                            bottom.extend(foot.iter().cloned());
                        }
                    }
                    let from_feet_only = top.is_empty();
                    let mut dense = regularize(&bottom, spacing, island_bottom)?;
                    dense.extend(regularize(&top, spacing, island_top)?);
                    let mut dense = intersection(&dense, &base[layer])?;
                    if !roof_interfaces[layer].is_empty() {
                        dense = geometry::union2(&roof_interfaces[layer], &dense)?;
                    }
                    Ok((
                        layer,
                        dense,
                        from_feet_only && roof_interfaces[layer].is_empty(),
                    ))
                },
            )
            .collect::<Result<_, _>>()?;
        let mut interfaces: Vec<Polys> = roof_interfaces;
        let mut bottom_interfaces: Vec<Polys> = vec![Vec::new(); count];
        for (layer, foot) in feet.iter().enumerate() {
            if !foot.is_empty() {
                bottom_interfaces[layer] = foot.clone();
            }
        }
        for (layer, dense, from_feet) in found {
            if dense.is_empty() {
                continue;
            }
            base[layer] = diff(&base[layer], &dense)?;
            if from_feet {
                bottom_interfaces[layer] = geometry::union2(&bottom_interfaces[layer], &dense)?;
                interfaces[layer].clear();
            } else {
                interfaces[layer] = dense;
            }
        }
        dense_by.push(Dense {
            contacts,
            interfaces,
            bottom_interfaces,
        });
    }
    Ok(Layers {
        base,
        dense: dense_by,
    })
}

/// Areas that dense layers are made for, closed up by one and a half times
/// a line's `spacing`, `radius` wider and rounded (SupportCommon.cpp
/// `generate_interface_layers`, `regularize`).
fn regularize(polys: &[ExPolygon], spacing: i64, radius: i64) -> Result<Polys, SupportError> {
    let (closed, smoothing) = closed_up(polys, spacing, radius)?;
    Ok(crate::smooth::outward(&closed, smoothing))
}

/// [`regularize`] before its corners are rounded, and how far they are to be.
pub(crate) fn closed_up(
    polys: &[ExPolygon],
    spacing: i64,
    radius: i64,
) -> Result<(Polys, i64), SupportError> {
    let smoothing = (spacing as f64 * 1.5) as i64;
    if polys.is_empty() {
        return Ok((Vec::new(), smoothing));
    }
    let closed = offset(
        &offset(polys, smoothing + radius, Join::Square)?,
        -smoothing,
        Join::Square,
    )?;
    Ok((closed, smoothing))
}

/// Folds what a larger nozzle lays in one (`crate::nozzles`): `layers` are
/// left as they come out, with what of each is laid how in the answer. As
/// for normal supports, none on a plate of one nozzle size nor where parts
/// have dense layers of their own.
fn folded(
    job: &Job<'_>,
    claims: &Claims,
    layers: &mut Layers,
) -> Result<Option<Vec<Level>>, SupportError> {
    if job.nozzles.is_none() || claims.settings.len() != 1 {
        return Ok(None);
    }
    let own = &mut layers.dense[0];
    let settings = &claims.settings[0];
    let spacing = job.stripe_spacing(settings)?;
    let woven = (0..layers.base.len())
        .into_par_iter()
        .map(|layer| -> Result<bool, SupportError> {
            let woven = crate::interlock::weave(
                &mut own.interfaces[layer].clone(),
                &crate::interlock::over(&own.contacts, layer + 1, settings),
                &own.contacts[layer],
                crate::interlock::margin(settings, spacing),
                settings,
                spacing,
            )?;
            Ok(!woven.is_empty())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let piece = |areas: &Polys| Piece {
        areas: areas.clone(),
        down: 0,
    };
    let mut levels: Vec<Level> = (0..layers.base.len())
        .map(|layer| Level {
            feet: piece(&own.bottom_interfaces[layer]),
            contact: piece(&own.contacts[layer]),
            dense: piece(&own.interfaces[layer]),
            body: piece(&layers.base[layer]),
            woven: woven[layer],
            ..Level::default()
        })
        .collect();
    if levels.len() > job.ground() {
        job.fold(&mut levels[job.ground()..], true)?;
    }
    for (layer, level) in levels.iter().enumerate() {
        own.contacts[layer].clone_from(&level.contact.areas);
        own.interfaces[layer].clone_from(&level.dense.areas);
        layers.base[layer].clone_from(&level.body.areas);
    }
    Ok(Some(levels))
}

/// What the lines of a layer are laid by that takes the other layers.
struct Plan<'a> {
    /// Each part's contacts as they were made.
    tops: &'a [Vec<Polys>],
    /// Everything on each layer ([`covers`]).
    covers: &'a [Polys],
    /// The number of each layer's dense layer ([`crate::dense::numbered`]).
    turns: &'a [usize],
    levels: Option<&'a [Level]>,
}

/// What the supports cover on every layer, where some are ironed: nothing
/// is under it.
fn covers(claims: &Claims, layers: &Layers) -> Result<Vec<Polys>, SupportError> {
    if claims.settings.iter().all(|own| own.ironing.is_none()) {
        return Ok(Vec::new());
    }
    (layers.base.par_iter().enumerate())
        .map(|(layer, base)| {
            let mut all = base.clone();
            for own in &layers.dense {
                all.extend(own.contacts[layer].iter().cloned());
                all.extend(own.interfaces[layer].iter().cloned());
                all.extend(own.bottom_interfaces[layer].iter().cloned());
            }
            union(&all)
        })
        .collect()
}

fn turns(job: &Job<'_>, claims: &Claims, layers: &Layers, in_raft: &[bool]) -> Vec<usize> {
    use crate::dense::Has;
    let raft = job.raft.map(|raft| (raft, in_raft));
    crate::dense::turns(&claims.settings, raft, layers.base.len(), |layer| {
        let any = |of: fn(&Dense) -> &Vec<Polys>| {
            (layers.dense.iter()).any(|own| !of(own)[layer].is_empty())
        };
        if any(|own| &own.interfaces) || any(|own| &own.bottom_interfaces) {
            Has::Dense
        } else if any(|own| &own.contacts) {
            Has::Contact
        } else if !layers.base[layer].is_empty() {
            Has::Body
        } else {
            Has::Nothing
        }
    })
}

/// The lines of every layer (`generate_raft_base` for the first layer and
/// `generate_support_toolpaths`).
fn toolpaths(
    job: &Job<'_>,
    claims: &Claims,
    layers: &Layers,
    plan: &Plan<'_>,
) -> Result<(Vec<Vec<ExtrusionPath>>, Vec<Polys>), SupportError> {
    let settings = job.settings;
    let Plan {
        tops,
        covers,
        turns,
        levels,
    } = *plan;
    let count = layers.base.len();
    let under = crate::layers_under(count, |layer| {
        layer < job.raft_layers()
            || !layers.base[layer].is_empty()
            || levels.is_some_and(|levels| levels[layer].is_laid())
            || (layers.dense.iter()).any(|own| {
                [&own.interfaces, &own.bottom_interfaces, &own.contacts]
                    .into_iter()
                    .any(|of| !of[layer].is_empty())
            })
    });
    // Hollow branches, or an outline filled as the pattern asks (one wall
    // then, whatever `tree_support_wall_count` is, in the reference too).
    let body = |areas: &[ExPolygon], flow: &Flow, under: usize, paths: &mut Vec<_>| {
        if matches!(settings.base_pattern, Pattern::Default | Pattern::Hollow) {
            return paths::walls(areas, flow, settings.double_wall_over(), paths);
        }
        let (open, angle) = (job.open(flow)?, settings.body_angle(under));
        let laid = settings.body_laid(Laid::Swept);
        sheathed(areas, (open, angle), flow, laid, false, paths)
    };
    let slabs_on_bed = match levels {
        Some(levels) if job.ground() == 0 => crate::nozzles::slabs_on_bed(levels),
        _ => Vec::new(),
    };
    (0..count)
        .into_par_iter()
        .map(|layer| -> Result<_, SupportError> {
            // Over a raft no layer of theirs is on the bed.
            let first = layer == 0 && job.raft.is_none();
            let level = levels.map(|levels| &levels[layer]);
            let line = job.line(Kind::Body, layer, 0, level, None)?;
            let flow = line.flow;
            let mut paths = Vec::new();
            let mut base = layers.base[layer].clone();
            if first {
                // On the bed the body spreads out in steps, so that it does
                // not leak through a wall, keeping its own small gap from
                // the part.
                let mut dense = Vec::new();
                for own in &layers.dense {
                    dense.extend(offset(&own.contacts[layer], SCALED_EPSILON, Join::Square)?);
                    dense.extend(offset(
                        &own.interfaces[layer],
                        SCALED_EPSILON,
                        Join::Square,
                    )?);
                }
                let inflate = scaled(settings.first_layer_expansion) - scaled(EPSILON);
                if !base.is_empty() {
                    let part = job.slices.first().copied().unwrap_or(&[]);
                    let mut trimming =
                        offset(part, scaled(settings.first_layer_gap), Join::Square)?;
                    if !slabs_on_bed.is_empty() {
                        trimming = geometry::union2(&trimming, &slabs_on_bed)?;
                    }
                    base = spread_out(base, inflate, &flow, &trimming)?;
                    if !dense.is_empty() {
                        base = diff(&base, &dense)?;
                    }
                    if let Some(bed) = &job.bed {
                        base = intersection(&base, std::slice::from_ref(bed))?;
                    }
                }
                // Outlined, and filled at the first layer's density.
                sheathed(
                    &base,
                    (
                        flow.spacing / settings.first_layer_density.clamp(0.1, 1.0),
                        settings.angle + 90.0,
                    ),
                    &flow,
                    Laid::Swept,
                    true,
                    &mut paths,
                )?;
            } else {
                body(&base, &flow, under[layer], &mut paths)?;
            }
            line.ask(&mut paths);
            let slab = level.map(|level| &level.slab);
            if let Some(slab) = slab.filter(|slab| !slab.areas.is_empty()) {
                let from = paths.len();
                let line = job.line(Kind::Body, layer, slab.down, level, None)?;
                if slab.down == layer {
                    // On the bed, as the first layer is.
                    let open = line.flow.spacing / settings.first_layer_density.clamp(0.1, 1.0);
                    let how = (open, settings.angle + 90.0);
                    sheathed(&slab.areas, how, &line.flow, Laid::Swept, true, &mut paths)?;
                } else {
                    body(&slab.areas, &line.flow, under[layer], &mut paths)?;
                }
                line.ask(&mut paths[from..]);
                base.extend(slab.areas.iter().cloned());
            }
            let mut ironed = Vec::new();
            for ((dense, tops), own) in layers.dense.iter().zip(tops).zip(&claims.settings) {
                let from = paths.len();
                let mut contacts = dense.contacts[layer].clone();
                let mut interfaces = dense.interfaces[layer].clone();
                if let Some(bed) = &job.bed {
                    contacts = intersection(&contacts, std::slice::from_ref(bed))?;
                    interfaces = intersection(&interfaces, std::slice::from_ref(bed))?;
                }
                let foot = job.line(Kind::Dense, layer, 0, level, Some(own))?;
                job.lay_dense(
                    &dense.bottom_interfaces[layer],
                    own,
                    (own.bottom_interface_spacing, turns[layer]),
                    layer,
                    &foot,
                    &mut paths,
                )?;
                // On slabs the layers that are woven are set beforehand.
                let woven = if level.is_none_or(|level| level.woven) {
                    let stripe_line = job.stripe_spacing(own)?;
                    crate::interlock::weave(
                        &mut interfaces,
                        &crate::interlock::over(tops, layer + 1, own),
                        &contacts,
                        crate::interlock::margin(own, stripe_line),
                        own,
                        stripe_line,
                    )?
                } else {
                    crate::interlock::Woven::default()
                };
                own.asks_for(&mut paths[from..]);
                foot.ask(&mut paths[from..]);
                if own.ironing.is_some() && !contacts.is_empty() {
                    let down = level.map_or(0, |level| level.contact.down);
                    let line = job.line(Kind::Dense, layer, down, level, Some(own))?;
                    let above = covers.get(layer + 1).map_or(&[][..], Vec::as_slice);
                    let (turn, from) = (turns[layer], ironed.len());
                    let nominal = settings.flow(job.height_of(layer), false)?;
                    crate::dense::iron(&contacts, above, own, turn, &nominal, &mut ironed)?;
                    own.asks_for(&mut ironed[from..]);
                    line.ask(&mut ironed[from..]);
                }
                // Those laid in one with others apart from those that are not.
                let mut pieces = Vec::with_capacity(2);
                match level {
                    Some(level) if level.contact.down != level.dense.down => {
                        pieces.push((contacts, level.contact.down));
                        pieces.push((diff(&interfaces, &pieces[0].0)?, level.dense.down));
                    }
                    _ => pieces.push((
                        geometry::union2(&contacts, &interfaces)?,
                        level.map_or(0, |level| level.dense.down),
                    )),
                }
                for (dense, down) in pieces {
                    let from = paths.len();
                    let line = job.line(Kind::Dense, layer, down, level, Some(own))?;
                    let how = (own.top_gap(), turns[layer]);
                    job.lay_dense(&dense, own, how, layer, &line, &mut paths)?;
                    own.asks_for(&mut paths[from..]);
                    line.ask(&mut paths[from..]);
                }
                if !woven.is_empty() {
                    woven.lay(own, &job.stripes(layer, own)?, &mut paths)?;
                }
            }
            paths.extend(ironed);
            // The bodies and every part's dense layers.
            let mut covered = base;
            for own in &layers.dense {
                covered.extend(own.contacts[layer].iter().cloned());
                covered.extend(own.interfaces[layer].iter().cloned());
                covered.extend(own.bottom_interfaces[layer].iter().cloned());
            }
            if let Some(bed) = &job.bed {
                covered = intersection(&covered, std::slice::from_ref(bed))?;
            }
            Ok((paths, union(&covered)?))
        })
        .collect::<Result<Vec<_>, _>>()
        .map(|laid| laid.into_iter().unzip())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SupportSettings;
    use edge_geom::Point2;

    #[test]
    fn the_notch_between_two_joined_branches_is_filled() {
        let settings = SupportSettings::default();
        let job = Job {
            slices: &[&[]],
            first_layer_height: 0.2,
            layer_height: 0.2,
            settings: &settings,
            gap_above: 1,
            gap_below: 1,
            air: crate::air::Air::default(),
            bed: None,
            annotations: &crate::NO_ANNOTATIONS,
            raft: None,
            nozzles: None,
        };
        let config = TreeConfig::new(&job).unwrap();
        // Two circles of 1 mm that meet at a sharp angle at (0, 0.2).
        let apart = (1.0_f64 - 0.04).sqrt();
        let circle = |x: f64| edge_geom::ExPolygon {
            contour: edge_geom::Polygon {
                points: (0..64)
                    .map(|i| {
                        let turn = std::f64::consts::TAU * f64::from(i) / 64.0;
                        Point2::from_mm(x + turn.cos(), turn.sin())
                    })
                    .collect(),
            },
            holes: Vec::new(),
        };
        let both = union(&[circle(-apart), circle(apart)]).unwrap();
        let reach = |body: &[edge_geom::ExPolygon]| {
            let s = scaled(0.01);
            let slit = geometry::rectangle(-s, 0, s, scaled(1.0));
            let cut = intersection(body, &[slit]).unwrap();
            let ys = cut.iter().flat_map(|r| &r.contour.points).map(|p| p.y);
            edge_geom::unscaled(ys.max().unwrap())
        };
        assert!(reach(&both) < 0.25);
        let drawn = branch::Drawn {
            base: vec![both],
            bottom_contacts: vec![Polys::new()],
            roofs: Vec::new(),
        };
        let claims = Claims::whole(&settings);
        let layers = finish(&job, &config, &claims, drawn, tips::Roofs::default()).unwrap();
        // The cut lies where the circles are a line's width apart. They
        // leave it at 131 degrees, still sharper than 135, so its ends are
        // cut in their turn, which takes its middle a little further.
        let half = edge_geom::unscaled(config.line_width) / 2.0;
        let wanted = (1.0 - (apart - half).powi(2)).sqrt();
        let filled = reach(&layers.base[0]);
        assert!(
            (wanted..wanted + 0.05).contains(&filled),
            "{filled}, not {wanted}"
        );
    }
}
