//! What of each layer hangs over the one below, for a picture of it: what the
//! supports hold up and what nothing does (Support/SupportOverhangHighlight.cpp
//! `support_overhang_overlay`, the "Supported overhangs" and "Unsupported
//! overhangs" of the reference's Preview).
//!
//! What normal supports hold up is what they were made for. A tree does not put
//! a branch under all it finds: of what hangs over a layer that counts as held
//! which lies on the support under it.

use edge_clip::Join;
use edge_geom::{ExPolygon, scaled};
use rayon::prelude::*;

use crate::settings::Style;
use crate::{Job, Layers, SupportError, overhang, tree, unsupported};

/// What of a layer hangs over the one below.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hanging {
    pub held: Vec<ExPolygon>,
    pub loose: Vec<ExPolygon>,
}

/// Every layer's by the settings' threshold alone, whether supports are asked for
/// or not: without what is held up or left out for other reasons, such as sharp
/// tails, small overhangs, bridges and blockers (`support_overhangs_from_slices`).
fn by_threshold(job: &Job<'_>, wall_width: f64) -> Result<Layers, SupportError> {
    let (slices, settings) = (job.slices, job.settings);
    let over = |of: &(dyn Fn(usize) -> Result<Vec<ExPolygon>, SupportError> + Sync)| {
        (0..slices.len())
            .into_par_iter()
            .map(|index| match index <= job.ground() {
                true => Ok(Vec::new()),
                false => of(index),
            })
            .collect()
    };
    if settings.style == Style::Normal {
        return over(&|index| {
            let reach = unsupported(
                job.thickness_of(index - 1),
                settings,
                wall_width,
                job.enforced(index),
            );
            let hangs = overhang(slices[index], slices[index - 1], reach, None)?;
            // Slivers hold nothing up (`normal_support_overhang_too_thin`).
            let core = edge_clip::offset(&hangs, scaled(-0.1 * wall_width), Join::MITER)?;
            Ok(if core.is_empty() { Vec::new() } else { hangs })
        });
    }
    let width = scaled(settings.line_width.resolve(settings.nozzle_diameter));
    let printable: Layers = (slices.par_iter())
        .map(|layer| tree::overhangs::extrudable(layer, width))
        .collect::<Result<_, _>>()?;
    over(&|index| {
        let reach = scaled(tree::overhangs::reach(job, index));
        let lower = edge_clip::offset(&printable[index - 1], reach, Join::Square)?;
        Ok(edge_clip::difference(&printable[index], &lower)?)
    })
}

/// Each layer's. `made_for` is what the supports were made for and `covers` what
/// they cover on each layer; both empty where there are none.
pub(crate) fn of(
    job: &Job<'_>,
    made_for: &[Vec<ExPolygon>],
    covers: &[Vec<ExPolygon>],
) -> Result<Vec<Hanging>, SupportError> {
    // A picture is no reason to stop a print.
    let Ok(wall_width) = job.wall_width() else {
        return Ok(vec![Hanging::default(); job.slices.len()]);
    };
    let normal = job.settings.style == Style::Normal;
    // Slivers along the edge of what is held up are not shown.
    let sliver = scaled(0.1 * wall_width);
    // A support keeps its distance from the part, so that what hangs right
    // beside the wall below never has any under it though it rests on the wall.
    let beside = scaled(job.settings.xy_distance + 0.1);
    (by_threshold(job, wall_width)?.into_par_iter().enumerate())
        .map(|(index, mut hangs)| {
            // What stands on the bed hangs over nothing, though a tree is
            // asked to hold a slim foot.
            if index <= job.ground() {
                return Ok(Hanging::default());
            }
            let own = made_for.get(index).map_or(&[][..], Vec::as_slice);
            let held = if normal {
                own.to_vec()
            } else {
                if !own.is_empty() {
                    hangs.extend(own.iter().cloned());
                    hangs = edge_clip::union_ex(&hangs)?;
                }
                // A support ends as many layers under what it holds up as are
                // left as air. The reference looks at the topmost layer that any
                // support has under it, which has none here where one beside it
                // goes on higher.
                let lowest = index.saturating_sub(job.air_under(index) + 1);
                let under = (covers.iter().take(index).skip(lowest))
                    .flatten()
                    .cloned()
                    .collect::<Vec<_>>();
                if hangs.is_empty() || under.is_empty() {
                    Vec::new()
                } else {
                    // Back to the wall below, so that a tip holds up its own
                    // spot only, but all of that; not past the layer's own
                    // edge, as there.
                    let reach = scaled(tree::overhangs::reach(job, index));
                    let hangs = edge_clip::intersection(
                        &edge_clip::offset(&hangs, reach, Join::Square)?,
                        job.slices[index],
                    )?;
                    edge_clip::intersection(
                        &hangs,
                        &edge_clip::offset(&under, beside, Join::Square)?,
                    )?
                }
            };
            if !held.is_empty() && !hangs.is_empty() {
                let held = edge_clip::offset(&held, sliver, Join::Square)?;
                hangs = edge_clip::difference(&hangs, &held)?;
            }
            Ok(Hanging {
                held,
                loose: edge_clip::offset2(&hangs, -sliver, sliver, Join::MITER)?,
            })
        })
        .collect()
}
