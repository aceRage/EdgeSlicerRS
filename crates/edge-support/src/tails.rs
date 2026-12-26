//! "Sharp tails": what of a part starts in mid-air and stays narrow, a cone
//! hanging on its tip or a thin fin. They tip over or come loose long before
//! an overhang's angle says they need holding, so normal supports hold every
//! step of them (SupportMaterial.cpp `detect_overhangs`, "check whether this
//! is a sharp tail region", and `top_contact_layers`, "check if the sharp
//! tails should be extended higher"). Those of trees are found on what is
//! wide enough to print and by other limits (`tree/overhangs.rs`).

use edge_clip::Join;
use edge_geom::{ExPolygon, scaled, unscaled};
use rayon::prelude::*;

use crate::{Job, SupportError, bounds};

/// What starts in mid-air larger than this, in square mm, stands by itself.
const AREA: f64 = 36.0;
/// So does what rests on more than this both ways, in mm.
const LENGTH: f64 = 6.0;
/// How high a tail is one, in mm.
const HEIGHT: f64 = 16.0;
/// A tail that spreads out further than this both ways on a layer, in mm,
/// has met the rest of the part.
const SPREAD: f64 = 5.0;

/// What of a sharp tail is on a layer, and how high the tail is up to its
/// top.
struct Tail {
    area: Vec<ExPolygon>,
    height: f64,
}

/// Each layer's sharp tails, and what of them the layer below leaves
/// hanging: of those that start there, and of those that go on upward.
pub(crate) struct Tails {
    pub slices: Vec<Vec<ExPolygon>>,
    pub starts: Vec<Vec<ExPolygon>>,
    pub rises: Vec<Vec<ExPolygon>>,
}

impl Tails {
    /// None on any of `count` layers.
    pub fn none(count: usize) -> Self {
        Self {
            slices: vec![Vec::new(); count],
            starts: vec![Vec::new(); count],
            rises: vec![Vec::new(); count],
        }
    }
}

/// Width and depth of the box round some regions, in mm.
fn size(regions: &[ExPolygon]) -> (f64, f64) {
    let all = (regions.iter())
        .map(bounds)
        .reduce(|[a, b, c, d], [e, f, g, h]| [a.min(e), b.min(f), c.max(g), d.max(h)]);
    all.map_or((0.0, 0.0), |[a, b, c, d]| {
        (unscaled(c - a), unscaled(d - b))
    })
}

fn large(regions: &[ExPolygon]) -> bool {
    let (x, y) = size(regions);
    x > LENGTH && y > LENGTH
}

/// The sharp tails of a part whose walls are `wall_width` wide, but for
/// what of them `blockers` cover. They start only on the layers that
/// `looked_at` names.
pub(crate) fn find(
    job: &Job<'_>,
    wall_width: f64,
    blockers: &[Vec<ExPolygon>],
    looked_at: impl Fn(usize) -> bool + Sync,
) -> Result<Tails, SupportError> {
    let (slices, ground, settings) = (job.slices, job.ground(), job.settings);
    let line_width = match settings.line_width.resolve(settings.nozzle_diameter) {
        width if width > 0.0 => width,
        _ => wall_width,
    };
    let grown = |region: &ExPolygon, by: f64| {
        edge_clip::offset(
            std::slice::from_ref(region),
            scaled(by * wall_width),
            Join::MITER,
        )
    };
    // Where one starts: with nothing of the layer below within half a wall.
    // Of that layer, what no wall fits in does not count. With each the
    // ground to hold it up on, a hair wider.
    type Start = (Tail, Vec<ExPolygon>);
    let start = |index: usize| -> Result<Vec<Start>, SupportError> {
        let mut found = Vec::new();
        if index < ground {
            return Ok(found);
        }
        let height = job.thickness_of(index);
        // On a raft, whatever is narrow. What stands on the bed itself is
        // not looked at there (`layer_id_start`).
        if index == ground {
            let narrow = (slices[index].iter())
                .filter(|slice| ground > 0 && !large(std::slice::from_ref(slice)));
            found.extend(narrow.map(|slice| {
                let area = vec![slice.clone()];
                (Tail { area, height }, Vec::new())
            }));
            return Ok(found);
        }
        // Nor looked for where all that hangs over is held up.
        if !looked_at(index) {
            return Ok(found);
        }
        for slice in slices[index] {
            if slice.area_mm2() >= AREA || grown(slice, -0.5)?.is_empty() {
                continue;
            }
            let near = grown(slice, 0.5)?;
            let mut rests = false;
            let mut wide = Vec::new();
            for lower in slices[index - 1] {
                if !grown(lower, -0.5)?.is_empty() {
                    let one = std::slice::from_ref(lower);
                    rests |= !edge_clip::intersection(&near, one)?.is_empty();
                    wide.push(lower.clone());
                }
            }
            if !rests {
                let mut area = vec![slice.clone()];
                let hanging = edge_clip::difference(&area, &wide)?;
                let hanging = edge_clip::offset(&hanging, scaled(0.05 * wall_width), Join::MITER)?;
                if !blockers[index].is_empty() {
                    area = edge_clip::difference(&area, &blockers[index])?;
                }
                found.push((Tail { area, height }, hanging));
            }
        }
        Ok(found)
    };
    let starts: Vec<Vec<Start>> = (0..slices.len())
        .into_par_iter()
        .map(start)
        .collect::<Result<_, _>>()?;
    let mut found = Tails::none(slices.len());
    let mut below: Vec<Tail> = Vec::new();
    for (index, starts) in starts.into_iter().enumerate() {
        let (mut tails, hanging): (Vec<Tail>, Vec<Vec<ExPolygon>>) = starts.into_iter().unzip();
        found.starts[index] = hanging.concat();
        // Those of the layer below, while they stay narrow.
        let under = found.slices[..index].last().map_or(&[][..], |under| under);
        if !under.is_empty() {
            let under_size = size(under);
            for slice in slices[index] {
                let one = std::slice::from_ref(slice);
                let rests = edge_clip::intersection(one, under)?;
                if rests.is_empty() || large(&rests) {
                    continue;
                }
                let mut height = job.thickness_of(index);
                for tail in &below {
                    if !edge_clip::intersection(one, &tail.area)?.is_empty() {
                        height += tail.height;
                        break;
                    }
                }
                if height > HEIGHT {
                    continue;
                }
                let fresh = edge_clip::difference(one, under)?;
                let (x, y) = size(&fresh);
                let spreads = x - under_size.0 > SPREAD && y - under_size.1 > SPREAD;
                if spreads
                    || !edge_clip::offset(&fresh, scaled(-5.0 * line_width), Join::MITER)?
                        .is_empty()
                {
                    continue;
                }
                let mut hanging = edge_clip::difference(one, slices[index - 1])?;
                if !blockers[index].is_empty() {
                    hanging = edge_clip::difference(&hanging, &blockers[index])?;
                }
                found.rises[index].extend(hanging);
                let area = vec![slice.clone()];
                tails.push(Tail { area, height });
            }
        }
        found.slices[index] = (tails.iter())
            .flat_map(|tail| tail.area.iter().cloned())
            .collect();
        below = tails;
    }
    Ok(found)
}
