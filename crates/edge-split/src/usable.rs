//! What a part may measure on the printer (SplitToVolume.cpp
//! `split_usable_volume`).

use crate::POS_EPS;

/// What the usable box is worked out from, in mm on the plate.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PrinterVolume {
    /// The bed's outline.
    pub bed: Vec<[f64; 2]>,
    /// What of it cannot be printed on, a box each: least and greatest corner.
    pub excluded: Vec<[[f64; 2]; 2]>,
    pub height: f64,
    /// The box round what every nozzle reaches, on a printer where some of
    /// the bed is one nozzle's alone.
    pub every_nozzle: Option<[[f64; 2]; 2]>,
    /// How high each nozzle prints, where the printer says.
    pub nozzle_heights: Vec<f64>,
}

/// The box a part must go into, and where it came from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usable {
    /// Whether there is one at all.
    pub valid: bool,
    /// The rectangle of the bed before the margins.
    pub rect: [[f64; 2]; 2],
    /// What a part may measure, the margins taken off.
    pub size: [f64; 3],
    /// The box round the bed and its height.
    pub printer: [f64; 3],
    /// A bed of another shape: a round one's inscribed square, or the box
    /// round any other.
    pub not_rectangular: bool,
    pub round: bool,
    pub less_excluded: bool,
    pub less_reach: bool,
    /// Some of the bed is one nozzle's alone, so keeping to what every
    /// nozzle reaches is a choice.
    pub has_reach: bool,
}

fn area([lo, hi]: [[f64; 2]; 2]) -> f64 {
    (hi[0] - lo[0]).max(0.0) * (hi[1] - lo[1]).max(0.0)
}

pub(crate) fn from_segment(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let ap = [p[0] - a[0], p[1] - a[1]];
    let long = ab[0] * ab[0] + ab[1] * ab[1];
    let t = if long > 0.0 {
        ((ap[0] * ab[0] + ap[1] * ab[1]) / long).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (t * ab[0] - ap[0]).hypot(t * ab[1] - ap[1])
}

/// The box a part may take: the bed as a rectangle, less what is excluded
/// (each exclusion takes the one side off that loses least), less what not
/// every nozzle reaches where asked, `margin_xy` in from each side and
/// `margin_z` from the top.
pub fn usable(printer: &PrinterVolume, margin_xy: f64, margin_z: f64, reach: bool) -> Usable {
    let mut out = Usable::default();
    let bed = &printer.bed;
    if bed.len() < 3 || printer.height <= 0.0 {
        return out;
    }
    let mut rect = [[f64::INFINITY; 2], [f64::NEG_INFINITY; 2]];
    for p in bed {
        for a in 0..2 {
            rect[0][a] = rect[0][a].min(p[a]);
            rect[1][a] = rect[1][a].max(p[a]);
        }
    }
    let whole = rect;
    out.printer = [
        whole[1][0] - whole[0][0],
        whole[1][1] - whole[0][1],
        printer.height,
    ];
    if area(whole) <= 0.0 {
        return out;
    }
    let next = |i: usize| bed[(i + 1) % bed.len()];
    let outline = 0.5
        * (0..bed.len())
            .map(|i| bed[i][0] * next(i)[1] - next(i)[0] * bed[i][1])
            .sum::<f64>()
            .abs();
    if outline < 0.995 * area(whole) {
        out.not_rectangular = true;
        let c = [0, 1].map(|a| 0.5 * (whole[0][a] + whole[1][a]));
        let far = bed.iter().map(|p| (p[0] - c[0]).hypot(p[1] - c[1]));
        let least = far.clone().fold(f64::INFINITY, f64::min);
        let most = far.fold(0.0, f64::max);
        if bed.len() >= 8 && most > 0.0 && most - least <= 0.05 * most {
            out.round = true;
            let r = (0..bed.len())
                .map(|i| from_segment(c, bed[i], next(i)))
                .fold(f64::INFINITY, f64::min);
            let half = r / 2f64.sqrt();
            rect = [c.map(|x| x - half), c.map(|x| x + half)];
        }
    }
    for [lo, hi] in &printer.excluded {
        let reaches_in =
            (0..2).all(|a| lo[a] < rect[1][a] - POS_EPS && hi[a] > rect[0][a] + POS_EPS);
        if !reaches_in {
            continue;
        }
        let mut best: Option<[[f64; 2]; 2]> = None;
        for a in 0..2 {
            for side in 0..2 {
                let mut left = rect;
                if side == 0 {
                    left[0][a] = rect[0][a].max(hi[a]);
                } else {
                    left[1][a] = rect[1][a].min(lo[a]);
                }
                if area(left) > best.map_or(0.0, area) {
                    best = Some(left);
                }
            }
        }
        let Some(best) = best else {
            return out;
        };
        rect = best;
        out.less_excluded = true;
    }
    out.has_reach = printer.every_nozzle.is_some();
    if let (true, Some([lo, hi])) = (reach, printer.every_nozzle) {
        let shared = [
            [rect[0][0].max(lo[0]), rect[0][1].max(lo[1])],
            [rect[1][0].min(hi[0]), rect[1][1].min(hi[1])],
        ];
        if area(shared) <= 0.0 {
            return out;
        }
        out.less_reach = area(shared) < area(rect) - POS_EPS;
        rect = shared;
    }
    let height = printer
        .nozzle_heights
        .iter()
        .filter(|h| **h > 0.0 && **h < 1e6)
        .fold(printer.height, |least, h| least.min(*h));
    out.rect = rect;
    out.size = [
        rect[1][0] - rect[0][0] - 2.0 * margin_xy,
        rect[1][1] - rect[0][1] - 2.0 * margin_xy,
        height - margin_z,
    ];
    out.valid = out.size.iter().all(|s| *s > 0.0);
    out
}
