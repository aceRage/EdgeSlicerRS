//! Ribs in place of struts and pillars: thin walls on the bed, edge-on to the
//! part, one in each direction a ring has a point in, that follow the part's
//! side at a small gap and are tied to it with a comb of short lines laid
//! over that gap (`plan_ribs` and `slice_ribs` of the reference's
//! Support/Stabilizers.cpp).
//!
//! The idea is that of the sway braces of Support Fins
//! (gittrahan/support-fins, printfins.com, MIT), which the reference took
//! from its description.

use edge_clip::Nearby;

use super::{Contact, StabilizerReport, StabilizerSettings, around, contact_of, cut_at, nearest};
use crate::SupportError;
use crate::fins::paint::Spot;
use crate::fins::{
    self, EPSILON, Fin, Layer, Slice, clearance, dot, in_mm, less, placed, times, whole,
};
use edge_geom::ExPolygon;

/// How deep a rib is on the bed for its height, and at its top in mm
/// (`RIB_DEPTH_RATIO`, `RIB_TOP_DEPTH`).
const DEPTH_FOR_HEIGHT: f64 = 0.15;
const TOP_DEPTH: f64 = 4.0;
/// How thick it is, and how much more for its height, in mm
/// (`RIB_BASE_THICKNESS`, `RIB_THICKNESS_PER_MM`, `RIB_MAX_THICKNESS`).
const THICKNESS: f64 = 1.2;
const THICKER_FOR_HEIGHT: f64 = 0.004;
const MOST_THICKNESS: f64 = 2.4;
/// The least it is off the part, in mm (`RIB_MIN_GAP`).
pub const LEAST_GAP: f64 = 0.2;
/// How far a tine reaches into the part, and how much more than the gap it
/// bridges, in mm (`RIB_TINE_DEPTH`, `RIB_TINE_MAX_EXTRA_SPAN`).
const TINE_DEPTH: f64 = 0.3;
const TINE_MAX_EXTRA_SPAN: f64 = 1.0;
/// Points whose directions have a cosine over this and that are no further
/// aside than this in mm share a rib (`RIB_MERGE_COS`, `RIB_MERGE_DISTANCE`).
const SAME_WAY: f64 = 0.996;
const SAME_LINE: f64 = 1.0;
/// How far behind a painted spot the middle line of its rib begins, in mm.
const PAINTED_INSET: f64 = 2.0;
/// How far a rib's middle line goes at all, in mm.
const FAR: f64 = 1000.0;

/// A rib (`Rib`).
#[derive(Clone, Debug)]
pub(crate) struct Rib {
    /// Its middle line, from within the part away from it. The rib ends on
    /// it by itself ([`Rib::outer_at`]).
    line: Fin,
    /// The part's outermost point on that line, up to the rib's top.
    pub(crate) edge: f64,
    /// Where another piece of the part stands in its way.
    stop: Option<f64>,
    gap: f64,
    pub(crate) top: f64,
    pub(crate) thickness: f64,
    /// The heights of the painted spots it is for, and those.
    spots: Vec<(f64, [f64; 3])>,
}

impl Rib {
    /// How far past the gap it reaches at height `z` (`Rib::depth_at`).
    pub(crate) fn depth_at(&self, z: f64) -> f64 {
        let foot = TOP_DEPTH.max(DEPTH_FOR_HEIGHT * self.top.max(0.0));
        let up = match self.top > EPSILON {
            true => (z / self.top).clamp(0.0, 1.0),
            false => 1.0,
        };
        foot + (TOP_DEPTH - foot) * up
    }

    /// Where it ends at height `z`.
    fn outer_at(&self, z: f64) -> f64 {
        let own = self.edge + self.gap + self.depth_at(z);
        self.stop.map_or(own, |stop| own.min(stop - self.gap))
    }

    /// Finds where the part ends on the rib's middle line, `contact` mm along
    /// it: only what begins before that counts, and of what begins past it
    /// the nearest is in the rib's way (`rib_edge`). Whether the part is on
    /// the line at all.
    fn meet(&mut self, layers: &[Layer<'_>], contact: f64) -> Result<bool, SupportError> {
        let band = [self.line.band(0.0, FAR, 0.5 * self.thickness)];
        let (mut edge, mut stop): (Option<f64>, Option<f64>) = (None, None);
        for layer in layers {
            if cut_at(layer) > self.top + EPSILON {
                break;
            }
            for piece in edge_clip::intersection(layer.islands, &band)? {
                let Some((from, to)) = self.line.span(std::slice::from_ref(&piece)) else {
                    continue;
                };
                if from > contact + 1.0 {
                    stop = Some(stop.map_or(from, |stop| stop.min(from)));
                } else {
                    edge = Some(edge.map_or(to, |edge| edge.max(to)));
                }
            }
        }
        self.edge = edge.unwrap_or(0.0);
        self.stop = stop.filter(|stop| *stop > self.edge);
        Ok(edge.is_some())
    }

    /// Whether `contact` is on the piece of the part the rib's middle line
    /// begins in (`rib_same_island`): two in a line have a rib each, a part
    /// that gets thinner on its way up has one.
    fn on_same_piece(&self, layers: &[Layer<'_>], contact: &Contact) -> Result<bool, SupportError> {
        let from = placed(self.line.origin);
        // Just within the contact, which is on the outline.
        let to = placed(less(contact.at, times(contact.way, 0.05)));
        for island in layers[contact.layer].islands {
            let own = [ExPolygon {
                contour: island.contour.clone(),
                holes: Vec::new(),
            }];
            if !crate::tree::geometry::contains(&own, from) {
                continue;
            }
            let outside: f64 = (edge_clip::lines_outside(&[vec![from, to]], &own)?.iter())
                .flat_map(|line| line.windows(2))
                .map(|pair| fins::length(less(in_mm(pair[1]), in_mm(pair[0]))))
                .sum();
            return Ok(outside < 0.1);
        }
        Ok(false)
    }
}

/// The layers up to `top` that have tines (`rib_tine_layers`): never the
/// first, never two in a row.
pub(crate) fn tine_layers(
    layers: &[Layer<'_>],
    settings: &StabilizerSettings,
    top: f64,
) -> Vec<usize> {
    let mut found: Vec<usize> = Vec::new();
    if settings.tine_spacing <= EPSILON || layers.len() < 2 {
        return found;
    }
    let mut z = settings.grip_from;
    while z <= top + EPSILON {
        let index = nearest(layers, z);
        z += settings.tine_spacing.max(0.1);
        if index > found.last().map_or(0, |last| last + 1)
            && cut_at(&layers[index]) <= top + EPSILON
        {
            found.push(index);
        }
    }
    found
}

/// The ribs of a part (`plan_ribs`): one for each direction points of the
/// rings and `painted` spots lie in, up to the highest of those.
pub(crate) fn plan(
    layers: &[Layer<'_>],
    settings: &StabilizerSettings,
    painted: &[Spot],
    report: &mut StabilizerReport,
) -> Result<Vec<Rib>, SupportError> {
    report.ribs = true;
    if layers.len() < 2 {
        return Ok(Vec::new());
    }
    // With the place of the first point of each along its middle line.
    let mut found: Vec<(Rib, f64)> = Vec::new();
    let mut add = |contact: &Contact, spot: Option<[f64; 3]>| -> Result<(), SupportError> {
        let spot = spot.map(|at| (contact.z, at));
        for (rib, _) in &mut found {
            let aside = dot(less(contact.at, rib.line.origin), rib.line.across());
            if dot(rib.line.way, contact.way) > SAME_WAY
                && aside.abs() < SAME_LINE
                && rib.on_same_piece(layers, contact)?
            {
                rib.top = rib.top.max(contact.z);
                rib.spots.extend(spot);
                return Ok(());
            }
        }
        let back = match contact.inward > EPSILON {
            true => contact.inward,
            false => PAINTED_INSET,
        };
        let rib = Rib {
            line: Fin {
                origin: less(contact.at, times(contact.way, back)),
                way: contact.way,
                edge: FAR,
                reach: FAR,
                top: f64::MAX,
                painted: None,
            },
            edge: 0.0,
            stop: None,
            gap: settings.gap.max(LEAST_GAP),
            top: contact.z,
            thickness: THICKNESS,
            spots: spot.into_iter().collect(),
        };
        found.push((rib, back));
        Ok(())
    };
    if settings.auto {
        for contact in around(layers, settings) {
            add(&contact, None)?;
        }
    }
    for spot in painted {
        match contact_of(layers, spot) {
            Some(contact) => add(&contact, Some(spot.at))?,
            None => report.unreachable.push(spot.at),
        }
    }
    let mut ribs = Vec::with_capacity(found.len());
    for (mut rib, contact) in found {
        // Two lines at least, or it is one line that wobbles.
        rib.thickness = (THICKNESS + THICKER_FOR_HEIGHT * rib.top.max(0.0))
            .min(MOST_THICKNESS)
            .max(2.0 * settings.line_width);
        if rib.meet(layers, contact)? {
            ribs.push(rib);
        } else {
            (report.unreachable).extend(rib.spots.iter().map(|(_, at)| *at));
        }
    }
    report.ribs_planned = ribs.len();
    Ok(ribs)
}

/// The ribs on every layer (`slice_ribs`). Each layer of one stands on the
/// layer under it and reaches out from it at 45 degrees at most, as the part
/// draws back; it keeps the gap off the part, and what of it other things
/// laid as support (`obstacles`) take is not laid, though it stands on that.
pub(crate) fn slice(
    layers: &[Layer<'_>],
    settings: &StabilizerSettings,
    ribs: &[Rib],
    obstacles: &[Vec<ExPolygon>],
    report: &mut StabilizerReport,
) -> Result<Vec<Slice>, SupportError> {
    let mut slices = vec![Slice::default(); layers.len()];
    if ribs.is_empty() {
        return Ok(slices);
    }
    let width = settings.line_width;
    let near = |areas: Vec<Vec<ExPolygon>>| -> Vec<Nearby> {
        areas.iter().map(|areas| Nearby::new(areas)).collect()
    };
    let clear = near(clearance(layers, settings.gap.max(LEAST_GAP), false)?);
    let taken = near(fins::grown_obstacles(layers.len(), obstacles, width)?);
    let nothing = near(vec![Vec::new(); layers.len()]);
    let top = ribs.iter().map(|rib| rib.top).fold(0.0, f64::max);
    let tines = tine_layers(layers, settings, top);
    for rib in ribs {
        let band = |index: usize| {
            let z = cut_at(&layers[index]);
            Ok((z <= rib.top + EPSILON)
                .then(|| vec![rib.line.band(0.0, rib.outer_at(z), 0.5 * rib.thickness)]))
        };
        // On the bed only what reaches the rib's outer end, not bits behind
        // the part.
        let on_bed = |section: &mut Vec<ExPolygon>| {
            let outer = rib.outer_at(cut_at(&layers[0]));
            section.retain(|piece| {
                (rib.line.span(std::slice::from_ref(piece)))
                    .is_some_and(|(_, high)| high >= outer - width)
            });
        };
        let mut reached = -1.0;
        let on_layer = |index: usize, section: Vec<ExPolygon>| {
            let layer = &layers[index];
            reached = cut_at(layer);
            let laid = match taken[index].is_empty() {
                true => section.clone(),
                false => taken[index].outside(&section)?,
            };
            if index == 0 {
                report.ribs_standing += 1;
                let left: f64 = laid.iter().map(ExPolygon::area_mm2).sum();
                if left < fins::SPECK {
                    report.ribs_lost += 1;
                }
            }
            if tines.binary_search(&index).is_ok() {
                // A tine is left out where something else is laid.
                let most = rib.gap + TINE_MAX_EXTRA_SPAN;
                let look = 0.5 * width;
                let tine = fins::bridge(&rib.line, layer, &section, width, TINE_DEPTH, look, most)?;
                let tine = match tine {
                    Some((line, area))
                        if (taken[index].within(std::slice::from_ref(&area))?).is_empty() =>
                    {
                        Some((line, area))
                    }
                    _ => None,
                };
                if let Some((line, area)) = tine {
                    slices[index].tines.push(line);
                    slices[index].tine_areas.push(area);
                    report.tines += 1;
                } else {
                    report.tines_skipped += 1;
                }
            }
            slices[index].body.extend(laid);
            // What the next one may stand on.
            let more = (layers.get(index + 1)).map_or(0.0, |over| cut_at(over) - reached);
            Ok(edge_clip::offset_by(
                &section,
                fins::distance(more.max(0.0)),
                edge_clip::Join::MITER,
            )?)
        };
        fins::upright(width, &clear, &nothing, None, band, on_bed, on_layer)?;
        let missed = rib.spots.iter().filter(|(z, _)| *z > reached + EPSILON);
        report.unreachable.extend(missed.map(|(_, at)| *at));
    }
    for slice in &mut slices {
        slice.body = whole(std::mem::take(&mut slice.body))?;
    }
    Ok(slices)
}
