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

/// A slice that is a sharp tail, and how high the tail is up to its top.
struct Tail {
    slice: usize,
    height: f64,
}

/// Each layer's sharp tails, and what of them the layer below leaves
/// hanging.
pub(crate) struct Tails {
    pub slices: Vec<Vec<ExPolygon>>,
    pub hanging: Vec<Vec<ExPolygon>>,
}

impl Tails {
    /// None on any of `count` layers.
    pub fn none(count: usize) -> Self {
        Self {
            slices: vec![Vec::new(); count],
            hanging: vec![Vec::new(); count],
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

/// The sharp tails of a part whose walls are `wall_width` wide.
pub(crate) fn find(job: &Job<'_>, wall_width: f64) -> Result<Tails, SupportError> {
    let (slices, ground) = (job.slices, job.ground());
    let grown = |region: &ExPolygon, by: f64| {
        edge_clip::offset(
            std::slice::from_ref(region),
            scaled(by * wall_width),
            Join::MITER,
        )
    };
    // Where one starts: with nothing of the layer below within half a wall.
    // Of that layer, what no wall fits in does not count.
    let start = |index: usize| -> Result<Vec<usize>, SupportError> {
        let mut found = Vec::new();
        for (at, slice) in slices[index].iter().enumerate() {
            let one = std::slice::from_ref(slice);
            if index < ground {
                continue;
            }
            // On a raft, whatever is narrow. What stands on the bed itself is
            // not looked at there (`layer_id_start`).
            if index == ground {
                if ground > 0 && !large(one) {
                    found.push(at);
                }
                continue;
            }
            // Nor looked for where all that hangs over is held up.
            if job.enforced(index) {
                continue;
            }
            let area = slice.area_mm2();
            if area >= AREA || grown(slice, -0.5)?.is_empty() {
                continue;
            }
            let near = grown(slice, 0.5)?;
            let mut rests = false;
            if !edge_clip::intersection(&near, slices[index - 1])?.is_empty() {
                for lower in slices[index - 1] {
                    let one = std::slice::from_ref(lower);
                    rests |= !edge_clip::intersection(&near, one)?.is_empty()
                        && !grown(lower, -0.5)?.is_empty();
                }
            }
            if !rests {
                found.push(at);
            }
        }
        Ok(found)
    };
    let starts: Vec<Vec<usize>> = (0..slices.len())
        .into_par_iter()
        .map(start)
        .collect::<Result<_, _>>()?;
    let mut found = Tails::none(slices.len());
    let mut below: Vec<Tail> = Vec::new();
    for (index, starts) in starts.into_iter().enumerate() {
        let layer = slices[index];
        let height = job.height_of(index);
        let mut tails: Vec<Tail> = (starts.into_iter())
            .map(|slice| Tail { slice, height })
            .collect();
        // Those of the layer below, while they stay narrow.
        let under = found.slices[..index].last().map_or(&[][..], |under| under);
        if !under.is_empty() {
            let under_size = size(under);
            for (at, slice) in layer.iter().enumerate() {
                let one = std::slice::from_ref(slice);
                let rests = edge_clip::intersection(one, under)?;
                if rests.is_empty() || large(&rests) {
                    continue;
                }
                let mut high = height;
                for (tail, region) in below.iter().zip(under) {
                    if !edge_clip::intersection(one, std::slice::from_ref(region))?.is_empty() {
                        high += tail.height;
                        break;
                    }
                }
                if high > HEIGHT {
                    continue;
                }
                let fresh = edge_clip::difference(one, under)?;
                let (x, y) = size(&fresh);
                let spreads = x - under_size.0 > SPREAD && y - under_size.1 > SPREAD;
                if spreads
                    || !edge_clip::offset(&fresh, scaled(-5.0 * wall_width), Join::MITER)?
                        .is_empty()
                {
                    continue;
                }
                tails.push(Tail {
                    slice: at,
                    height: high,
                });
            }
        }
        found.slices[index] = (tails.iter())
            .map(|tail| layer[tail.slice].clone())
            .collect();
        if index > ground {
            found.hanging[index] = edge_clip::difference(&found.slices[index], slices[index - 1])?;
        }
        below = tails;
    }
    Ok(found)
}
