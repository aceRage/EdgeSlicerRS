//! Where a curved top goes: which surfaces, from what height, and whether
//! the head can lay it (the planning part of the reference's
//! `apply_curved_tops`). Nothing of the print is changed here, so a
//! refusal leaves it as it was.
//!
//! The curved layers are laid as one block after everything flat, so with
//! the nozzle at the block's lowest point its highest is under the head.
//! Where a surface rises more than the head allows, or something flat
//! beside it stands in the block's way, the block is cut: over the cut the
//! surface is curved, up to it it is printed flat.

use edge_clip::{ClipError, Join};
use edge_geom::{ExPolygon, Point2, scaled, unscaled};

use super::limits::{Dev, HeadLimits, NozzleTolerance, deg, mm, reach};
use super::surface::{EDGE_TOLERANCE, Gentle, Model, holds};

/// Heights this near are one (`EPSILON`).
pub(super) const NEAR: f64 = 1e-4;
/// Smaller surfaces stay flat, in mm².
const SMALLEST: f64 = 4.0;
/// How much of a layer may stand beside the surfaces all the same, in mm².
const SLIVER: f64 = 1.0;

/// Why there is no curved top.
#[derive(Debug)]
pub(super) enum Stop {
    /// In words for the user: the part is printed flat.
    Refused(String),
    Failed(ClipError),
    Unread(edge_config::ConfigError),
}

impl From<edge_config::ConfigError> for Stop {
    fn from(error: edge_config::ConfigError) -> Self {
        Stop::Unread(error)
    }
}

impl From<ClipError> for Stop {
    fn from(error: ClipError) -> Self {
        Stop::Failed(error)
    }
}

fn refuse<T>(why: impl Into<String>) -> Result<T, Stop> {
    Err(Stop::Refused(why.into()))
}

/// The print as it is planned flat, from the bed up.
pub(super) struct Flat<'a> {
    /// The top of each layer.
    pub tops: &'a [f64],
    /// The part's outline on each.
    pub outlines: Vec<&'a [ExPolygon]>,
    /// The middles of the lines laid on one of them: walls and fill.
    pub lines: &'a dyn Fn(usize) -> Vec<Vec<Point2>>,
    /// What each layer of the supports covers, and its top.
    pub supports: Vec<(f64, Vec<ExPolygon>)>,
}

/// What the settings ask for.
pub(super) struct Asked<'a> {
    pub layers: usize,
    pub height: f64,
    pub max_angle: f64,
    pub printable_height: f64,
    pub head: &'a HeadLimits,
    pub dev: &'a Dev,
    pub nozzle: &'a NozzleTolerance,
}

/// The block to lay.
#[derive(Clone, Debug)]
pub(super) struct Plan {
    /// Where the top of the body is taken away for it.
    pub footprint: Vec<ExPolygon>,
    /// Where each of its layers goes, from the lowest.
    pub areas: Vec<Vec<ExPolygon>>,
    /// Up to where the body stays flat, where the block is cut.
    pub cut: Option<f64>,
    /// The lowest point of its surfaces, or the cut, and the highest.
    pub low: f64,
    pub high: f64,
    /// Over this nothing flat may stand beside it.
    pub bottom: f64,
    /// The steepest slope it follows, in degrees.
    pub slope: f64,
    /// At what height the ways between its lines go.
    pub safe: f64,
    pub surfaces: usize,
    /// How much of the height is curved.
    pub rise: f64,
    pub notes: Vec<String>,
}

/// A surface to curve.
struct Surface {
    footprint: ExPolygon,
    low: f64,
    high: f64,
    slope: f64,
}

pub(super) fn area(regions: &[ExPolygon]) -> f64 {
    regions.iter().map(ExPolygon::area_mm2).sum()
}

/// The model cut at each of these heights, from the lowest.
pub(super) fn sections(model: &Model<'_>, at: &[f64]) -> Result<Vec<Vec<ExPolygon>>, ClipError> {
    (edge_slice::slice(model.mesh, at).iter())
        .map(|layer| edge_clip::union(&layer.polygons))
        .collect()
}

impl Flat<'_> {
    /// The highest layer over `over` with more than a sliver beside `of`.
    fn beside(&self, of: &[ExPolygon], over: f64) -> Result<Option<f64>, ClipError> {
        let grown = edge_clip::offset(of, scaled(0.5), Join::MITER)?;
        for (top, outline) in self.tops.iter().zip(&self.outlines).rev() {
            if *top <= over + NEAR {
                break;
            }
            if area(&edge_clip::difference(outline, &grown)?) > SLIVER {
                return Ok(Some(*top));
            }
        }
        Ok(None)
    }

    /// The highest layer over `over` with a line laid flat beside `of`.
    fn laid_beside(&self, of: &[ExPolygon], over: f64) -> Result<Option<f64>, ClipError> {
        let grown = edge_clip::offset(of, scaled(0.05), Join::MITER)?;
        for (index, top) in self.tops.iter().enumerate().rev() {
            if *top <= over + NEAR {
                break;
            }
            let outside = edge_clip::lines_outside(&(self.lines)(index), &grown)?;
            if outside.iter().map(|line| length(line)).sum::<f64>() > 0.1 {
                return Ok(Some(*top));
            }
        }
        Ok(None)
    }
}

/// How long a line is, in mm.
pub(super) fn length(line: &[Point2]) -> f64 {
    (line.windows(2))
        .map(|pair| unscaled(pair[1].x - pair[0].x).hypot(unscaled(pair[1].y - pair[0].y)))
        .sum()
}

/// The surfaces that rise at least a layer and are large enough.
fn surfaces(gentle: &Gentle, height: f64) -> Vec<Surface> {
    (gentle.pieces.iter())
        .filter_map(|piece| {
            let mut surface = Surface {
                footprint: piece.clone(),
                low: f64::INFINITY,
                high: f64::NEG_INFINITY,
                slope: 0.0,
            };
            for facet in gentle
                .facets
                .iter()
                .filter(|facet| holds(piece, facet.probe))
            {
                surface.low = surface.low.min(facet.low);
                surface.high = surface.high.max(facet.high);
                surface.slope = surface.slope.max(facet.slope);
            }
            let enough = piece.area_mm2() >= SMALLEST && surface.high - surface.low >= height;
            enough.then_some(surface)
        })
        .collect()
}

/// Where the block is cut, and why.
#[derive(Default)]
struct Cut {
    at: Option<f64>,
    /// The highest of what stands beside, where that raised it.
    beside: Option<f64>,
    by_rise: bool,
    left_flat: usize,
    /// How many surfaces it goes through, and the tallest of them.
    through: usize,
    tallest: f64,
}

/// The surfaces that are curved, and the cut under them.
fn cut(
    found: Vec<Surface>,
    flat: &Flat<'_>,
    asked: &Asked<'_>,
) -> Result<(Vec<Surface>, Cut), Stop> {
    let (h, head, dev) = (asked.height, asked.head, asked.dev);
    let tolerance = asked.nozzle.used;
    // With a tolerance, what is beside may stand that much higher than the
    // lowest curved line, which is a layer over the block's bottom.
    let allowed = if tolerance > 0.0 { h + tolerance } else { 0.0 };
    let high = found
        .iter()
        .map(|s| s.high)
        .fold(f64::NEG_INFINITY, f64::max);
    let low = found.iter().map(|s| s.low).fold(f64::INFINITY, f64::min);
    let floor = high - head.rise;
    let mut out = Cut {
        by_rise: low < floor - NEAR,
        ..Cut::default()
    };
    let mut least = floor;
    if !out.by_rise {
        if !dev.material_beside {
            let all: Vec<ExPolygon> = found.iter().map(|s| s.footprint.clone()).collect();
            let bottom = low - asked.layers as f64 * h;
            out.beside = flat.beside(&all, bottom + allowed)?;
            if out.beside.is_none() && tolerance > 0.0 {
                out.beside = flat.laid_beside(&all, bottom + allowed)?;
            }
        }
        let Some(beside) = out.beside else {
            return Ok((found, out));
        };
        least = beside - allowed;
    }
    let last = flat.tops.last().copied().unwrap_or_default();
    loop {
        // The lowest layer it can be at, higher each time round.
        let at = (flat.tops.iter().copied())
            .find(|top| *top >= least - NEAR && out.at.is_none_or(|cut| *top > cut + NEAR))
            .filter(|top| *top + h <= high + NEAR && *top < last - NEAR);
        let Some(at) = at else {
            return refuse(match out.beside {
                Some(beside) => format!(
                    "part of it next to the curved surface rises into the curved layers (at Z {} \
                     mm), and no layer leaves a curved part above it.",
                    mm(beside)
                ),
                None => format!(
                    "its curved top surface rises {} mm, more than the {} mm the print head \
                     allows (lowest head part {} mm above the nozzle tip, less a {} mm margin), \
                     and no layer leaves a curved part above it.",
                    mm(high - low),
                    mm(head.rise),
                    mm(head.rise + head.clearance_margin),
                    mm(head.clearance_margin)
                ),
            });
        };
        out.at = Some(at);
        if !dev.material_beside {
            let kept: Vec<ExPolygon> = (found.iter())
                .filter(|s| s.high >= at + h - NEAR)
                .map(|s| s.footprint.clone())
                .collect();
            let beside = match flat.beside(&kept, at + allowed)? {
                None => flat.laid_beside(&kept, at + h + tolerance)?,
                beside => beside,
            };
            if let Some(beside) = beside {
                out.beside = Some(beside);
                least = beside - allowed;
                continue;
            }
        }
        let mut curved = Vec::new();
        for surface in found {
            if surface.high < at + h - NEAR {
                out.left_flat += 1;
                continue;
            }
            if surface.low < at - NEAR {
                out.through += 1;
                out.tallest = out.tallest.max(surface.high - surface.low);
            }
            curved.push(surface);
        }
        return Ok((curved, out));
    }
}

/// Plans the block over `model`.
pub(super) fn plan(model: &Model<'_>, flat: &Flat<'_>, asked: &Asked<'_>) -> Result<Plan, Stop> {
    let (h, head, dev) = (asked.height, asked.head, asked.dev);
    let layers = asked.layers.max(1);
    let angle = head.angle(asked.max_angle);
    let gentle = model.gentle(angle)?;
    if gentle.facets.is_empty() || gentle.pieces.is_empty() {
        return refuse(format!(
            "it has no top surface flatter than {} degrees.",
            deg(angle)
        ));
    }
    let found = surfaces(&gentle, h);
    if found.is_empty() {
        return refuse(
            "it has no top surface that is curved (rises at least one layer) and large enough.",
        );
    }
    let (curved, cut) = cut(found, flat, asked)?;
    let footprint: Vec<ExPolygon> = curved.iter().map(|s| s.footprint.clone()).collect();
    let high = curved
        .iter()
        .map(|s| s.high)
        .fold(f64::NEG_INFINITY, f64::max);
    let lowest = curved.iter().map(|s| s.low).fold(f64::INFINITY, f64::min);
    let mut slope = curved.iter().map(|s| s.slope).fold(0.0, f64::max);
    let mut areas = vec![footprint.clone(); layers];
    if let Some(at) = cut.at {
        // Only what is over the cut is followed.
        slope = (gentle.facets.iter())
            .filter(|facet| facet.high > at + NEAR)
            .filter(|facet| footprint.iter().any(|piece| holds(piece, facet.probe)))
            .map(|facet| facet.slope)
            .fold(0.0, f64::max);
        // Each layer goes where it lies a layer over the cut.
        let over: Vec<f64> = (1..=layers)
            .map(|m| at + m as f64 * h - 0.5 * NEAR)
            .collect();
        let over = sections(model, &over)?;
        for (area, over) in areas.iter_mut().zip(over.iter().rev()) {
            *area = edge_clip::intersection(&footprint, over)?;
        }
        if areas.last().is_none_or(Vec::is_empty) {
            return refuse(format!(
                "no part of its curved top surface lies a layer above Z {} mm, the lowest a \
                 curved layer may start for the print head.",
                mm(at)
            ));
        }
    }
    let low = cut.at.unwrap_or(lowest);
    let curved_low = lowest.max(low);
    let bottom = cut.at.unwrap_or(lowest - layers as f64 * h);
    let mut plan = Plan {
        areas,
        cut: cut.at,
        low,
        high,
        bottom,
        slope,
        safe: 0.0,
        surfaces: curved.len(),
        rise: high - curved_low,
        notes: Vec::new(),
        footprint,
    };
    beside(&mut plan, flat, asked)?;
    supports(&mut plan, flat, asked)?;
    let last = flat.tops.last().copied().unwrap_or_default();
    plan.safe = high.max(last) + dev.safe_lift;
    if plan.safe > asked.printable_height + NEAR {
        return refuse(format!(
            "the travels over the curved surface would need Z {} mm, above the printable height \
             of {} mm.",
            mm(plan.safe),
            mm(asked.printable_height)
        ));
    }
    plan.notes.extend(asked.nozzle.note.clone());
    said(&mut plan, &cut, curved_low, angle, asked);
    Ok(plan)
}

/// Whether anything of the part stands in the block's way after all.
fn beside(plan: &mut Plan, flat: &Flat<'_>, asked: &Asked<'_>) -> Result<(), Stop> {
    let tolerance = asked.nozzle.used;
    let allowed = if tolerance > 0.0 {
        asked.height + tolerance
    } else {
        0.0
    };
    let grown = edge_clip::offset(&plan.footprint, scaled(0.5), Join::MITER)?;
    for (top, outline) in flat.tops.iter().zip(&flat.outlines) {
        if *top <= plan.bottom + allowed + NEAR
            || area(&edge_clip::difference(outline, &grown)?) <= SLIVER
        {
            continue;
        }
        let why = format!(
            "part of it next to the curved surface rises into the curved layers (at Z {} mm).",
            mm(*top)
        );
        if !asked.dev.material_beside {
            return refuse(why);
        }
        plan.notes
            .push(format!("Developer override: curved although {why}"));
        break;
    }
    Ok(())
}

/// Whether supports stand where the head passes.
fn supports(plan: &mut Plan, flat: &Flat<'_>, asked: &Asked<'_>) -> Result<(), Stop> {
    let tip = plan.areas.last().map(Vec::as_slice).unwrap_or_default();
    for (top, covers) in &flat.supports {
        if *top <= plan.bottom + NEAR || covers.is_empty() {
            continue;
        }
        let height = top - plan.bottom;
        // With no head known, only a developer's figure, all count.
        let reach = (asked.head.head.as_ref()).map_or(f64::INFINITY, |head| {
            reach(head, height) + asked.dev.reach_margin
        });
        let met = reach.is_infinite() || {
            let near = edge_clip::offset(tip, scaled(reach), Join::MITER)?;
            area(&edge_clip::intersection(covers, &near)?) > 0.01
        };
        if !met {
            continue;
        }
        let (top, bottom) = (mm(*top), mm(plan.bottom));
        if asked.dev.supports_in_reach {
            plan.notes.push(format!(
                "Developer override: curved although its supports (or side stabilizers) reach Z \
                 {top} mm, into the curved layers (from Z {bottom} mm), within the print head's \
                 reach."
            ));
            break;
        }
        return refuse(if reach.is_infinite() {
            format!(
                "its supports (or side stabilizers) reach Z {top} mm, into the curved layers \
                 (from Z {bottom} mm), and the print head's gantry would pass over them."
            )
        } else {
            format!(
                "its supports (or side stabilizers) reach Z {top} mm, into the curved layers \
                 (from Z {bottom} mm), within {} mm of the curved surface, where the print head \
                 passes.",
                mm(reach)
            )
        });
    }
    Ok(())
}

/// What the user is told of the block.
fn said(plan: &mut Plan, cut: &Cut, low: f64, angle: f64, asked: &Asked<'_>) {
    let head = asked.head;
    let mut notes = Vec::new();
    if let Some(at) = cut.at {
        let floor = plan.high - head.rise;
        let by_beside = cut.beside.is_some() && (!cut.by_rise || at > floor + NEAR);
        if cut.through > 0 || by_beside {
            let why = if by_beside {
                format!(
                    "below Z {} mm, parts of the object next to the curved surface stand where \
                     the print head would pass, so the curved layers start above them.",
                    mm(at)
                )
            } else {
                format!(
                    "{} surface(s) rise up to {} mm, more than the {} mm the print head allows.",
                    cut.through,
                    mm(cut.tallest),
                    mm(head.rise)
                )
            };
            notes.push(format!(
                "Partly curved: {why} The top {} mm (from Z {} mm to {} mm) is curved; the part \
                 below Z {} mm prints as flat layers.",
                mm(plan.rise),
                mm(low),
                mm(plan.high),
                mm(at)
            ));
        }
        if cut.left_flat > 0 {
            notes.push(format!(
                "{} lower surface(s) stay flat: the curved layers print as one block, which may \
                 span at most {} mm in height, and only the highest part of the object is curved.",
                cut.left_flat,
                mm(head.rise)
            ));
        }
    }
    if asked.max_angle > angle + 0.05 {
        notes.push(format!(
            "Curved tops max angle is set to {} degrees; {} degrees is used, the most this print \
             head allows (curved tops never goes above {} degrees).",
            deg(asked.max_angle),
            deg(angle),
            deg(head.angle_ceiling)
        ));
    }
    if plan.slope > angle + 0.05 {
        notes.push(format!(
            "The edge of the curved surface follows the line where the surface reaches {} degrees \
             smoothly across the model's facets; along it the facets slope up to {} degrees (at \
             most {} degrees over the limit).",
            deg(angle),
            deg(plan.slope),
            deg(EDGE_TOLERANCE)
        ));
    }
    let beyond = plan.rise > head.verified_rise + NEAR || plan.slope > head.verified_angle + 0.05;
    if head.verified_rise > 0.0 && beyond {
        notes.push(format!(
            "This curved surface (rise {} mm, slope {} degrees) goes beyond what has been printed \
             on this printer so far (rise {} mm, slope {} degrees, {}). Watch the first print.",
            mm(plan.rise),
            deg(plan.slope),
            mm(head.verified_rise),
            deg(head.verified_angle),
            head.verified_on
        ));
    }
    plan.notes.append(&mut notes);
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
