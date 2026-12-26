//! What is laid as support beside the supports themselves, on the part's own
//! layers and whether or not there are supports: fins (`fins`). A port of the
//! end of the reference's `PrintObject::generate_support_material` and of
//! `displace_supports_for_fins` and `emit_fin_slices` (Support/Fins.cpp).

use edge_clip::Join;
use edge_extrusion::{ExtrusionPath, Flow, Role};
use edge_geom::{ExPolygon, Point2, unscaled};

use crate::fins::{self, EPSILON, FinReport, Layer, Slice, distance};
use crate::{Annotations, SupportError, SupportSettings, Supports};

/// What a part is painted with for the things laid beside its supports
/// (`EnforcerBlockerType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// A fin here (`SUPPORT_FIN`).
    Fin,
}

/// What came of what is laid beside the supports.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Beside {
    /// Of the fins, where there are to be any.
    pub fins: Option<FinReport>,
}

/// The part's layers and what of them the things beside its supports go by.
struct Stand<'a> {
    layers: Vec<Layer<'a>>,
    settings: &'a SupportSettings,
    annotations: &'a Annotations,
}

/// Lays what is asked for beside the supports in `supports`, whose layers
/// are those of `slices`, and cuts them back where it is to stand.
/// `heights` are the layers'.
pub(crate) fn lay(
    slices: &[&[ExPolygon]],
    heights: &[f64],
    settings: &SupportSettings,
    annotations: &Annotations,
    on_raft: bool,
    supports: &mut Supports,
) -> Result<Beside, SupportError> {
    let mut report = Beside::default();
    supports.added.resize(slices.len(), Vec::new());
    let Some(asked) = &settings.fins else {
        return Ok(report);
    };
    if slices.len() < 2 {
        return Ok(report);
    }
    // On a raft they would stand on it and not on the bed, and their tines
    // would not be where they are planned: none, and that is said.
    if on_raft {
        report.fins = Some(FinReport {
            on_raft: true,
            ..FinReport::default()
        });
        return Ok(report);
    }
    let mut top = 0.0;
    let stand = Stand {
        layers: (slices.iter().zip(heights))
            .map(|(islands, height)| {
                top += height;
                Layer {
                    top,
                    height: *height,
                    islands,
                }
            })
            .collect(),
        settings,
        annotations,
    };
    let line = settings.flow(stand.layers[1].height, false)?.width;
    report.fins = Some(stand.fins(&asked.laid_with(line), supports)?);
    Ok(report)
}

/// The places painted as `mark`, each part's patches by themselves.
fn painted(annotations: &Annotations, mark: Mark) -> Vec<Vec<fins::paint::Painted>> {
    (annotations.painted.iter())
        .filter(|(as_what, _)| *as_what == mark)
        .flat_map(|(_, triangles)| fins::paint::patches(triangles))
        .collect()
}

/// `regions`, made one where there are several.
fn whole(regions: Vec<ExPolygon>) -> Result<Vec<ExPolygon>, SupportError> {
    Ok(match regions.len() {
        0 | 1 => regions,
        _ => edge_clip::union_ex(&regions)?,
    })
}

impl Stand<'_> {
    fn fins(
        &self,
        settings: &fins::FinSettings,
        supports: &mut Supports,
    ) -> Result<FinReport, SupportError> {
        let layers = &self.layers;
        let mut report = FinReport::default();
        let spots =
            fins::paint::spots_along(&painted(self.annotations, Mark::Fin), settings.spacing);
        let plan = fins::plan(layers, settings, &spots, false, &mut report)?;
        if plan.fins.is_empty() {
            return Ok(report);
        }
        let clear = fins::clearance(layers, settings.gap)?;
        let volumes = &self.annotations.blocking_volumes;
        let blocked = &self.annotations.painted_blockers;
        // With nothing but what is kept off supports in the way: what the
        // supports make room for.
        let mut free = FinReport::default();
        let slices = fins::slice(layers, settings, &plan, volumes, blocked, &clear, &mut free)?;
        let mut foot = Vec::with_capacity(slices.len());
        for slice in slices {
            foot.push(whole([slice.body, slice.tine_areas].concat())?);
        }
        self.make_room(
            &foot,
            distance(settings.gap + settings.line_width),
            settings,
            supports,
        )?;
        // And now out of the way of all that is laid already.
        let mut obstacles = self.covered(supports)?;
        for (index, areas) in obstacles.iter_mut().enumerate() {
            if areas.is_empty() {
                *areas = volumes.get(index).cloned().unwrap_or_default();
            } else if let Some(volumes) = volumes.get(index) {
                areas.extend(volumes.iter().cloned());
                *areas = edge_clip::union_ex(areas)?;
            }
        }
        let slices = fins::slice(
            layers,
            settings,
            &plan,
            &obstacles,
            blocked,
            &clear,
            &mut report,
        )?;
        report.fins_lost = free.standing.saturating_sub(report.standing);
        report.tines_lost = free.tines.saturating_sub(report.tines);
        report.beyond = self.beyond(slices.iter().flat_map(|slice| &slice.body));
        self.emit(slices, supports)?;
        Ok(report)
    }

    /// How far `regions` reach past the part's own bounds, in mm.
    fn beyond<'b>(&self, regions: impl Iterator<Item = &'b ExPolygon>) -> f64 {
        let part = bounds((self.layers.iter()).flat_map(|layer| layer.islands));
        let (Some((low, high)), Some((from, to))) = (part, bounds(regions)) else {
            return 0.0;
        };
        let most = [low.x - from.x, low.y - from.y, to.x - high.x, to.y - high.y];
        unscaled(most.into_iter().fold(0, i64::max))
    }

    /// From where to where what is laid on layer `index` reaches: down from
    /// the layer's top by its height, or by that of a line laid for several
    /// layers at once (`support_layer_bottom`).
    fn reach(&self, index: usize, supports: &Supports) -> (f64, f64) {
        let layer = &self.layers[index];
        let height = (supports.lines[index].iter().chain(&supports.added[index]))
            .map(|line| line.flow.height)
            .fold(layer.height, f64::max);
        (layer.top - height, layer.top)
    }

    /// What is laid as support beside each layer of the part, whichever
    /// layer it is laid on (`support_coverage`).
    fn covered(&self, supports: &Supports) -> Result<Vec<Vec<ExPolygon>>, SupportError> {
        let reach: Vec<(f64, f64)> = (0..self.layers.len())
            .map(|index| self.reach(index, supports))
            .collect();
        (self.layers.iter())
            .map(|layer| {
                let bottom = layer.top - layer.height;
                let beside = (reach.iter().zip(&supports.islands))
                    .filter(|((from, to), islands)| {
                        !islands.is_empty() && *to > bottom + EPSILON && *from < layer.top - EPSILON
                    })
                    .flat_map(|(_, islands)| islands.iter().cloned());
                whole(beside.collect())
            })
            .collect()
    }

    /// Cuts the supports back from what is to stand in their place, `foot`,
    /// by `apart`: their lines and what they cover, on every layer that
    /// lies beside it (`displace_supports_for_fins`).
    fn make_room(
        &self,
        foot: &[Vec<ExPolygon>],
        apart: f64,
        settings: &fins::FinSettings,
        supports: &mut Supports,
    ) -> Result<(), SupportError> {
        for index in 0..self.layers.len() {
            if supports.lines[index].is_empty() && supports.islands[index].is_empty() {
                continue;
            }
            let (bottom, top) = self.reach(index, supports);
            let beside: Vec<ExPolygon> = (self.layers.iter().zip(foot))
                .filter(|(layer, foot)| {
                    !foot.is_empty()
                        && layer.top > bottom + EPSILON
                        && layer.top - layer.height < top - EPSILON
                })
                .flat_map(|(_, foot)| foot.iter().cloned())
                .collect();
            if beside.is_empty() {
                continue;
            }
            let mask = edge_clip::offset_by(&edge_clip::union_ex(&beside)?, apart, Join::MITER)?;
            let lines = std::mem::take(&mut supports.lines[index]);
            supports.lines[index] = cut_lines(lines, &mask, settings.line_width)?;
            let islands = &mut supports.islands[index];
            if !islands.is_empty() && !edge_clip::intersection(islands, &mask)?.is_empty() {
                *islands = edge_clip::difference(islands, &mask)?;
            }
        }
        Ok(())
    }

    /// Lays `slices`: walls as rings, from the outside in, for one a few
    /// lines thick is all wall, and tines as one line each
    /// (`emit_fin_slices`).
    fn emit(&self, slices: Vec<Slice>, supports: &mut Supports) -> Result<(), SupportError> {
        for (index, slice) in slices.into_iter().enumerate() {
            if slice.body.is_empty() && slice.tines.is_empty() {
                continue;
            }
            let flow = self.settings.flow(self.layers[index].height, index == 0)?;
            let line = |points: Vec<Point2>, part: u32| ExtrusionPath {
                points,
                role: Role::Support,
                flow,
                in_turn: false,
                part,
            };
            let lines = &mut supports.added[index];
            let mut covers = Vec::new();
            for island in slice.body {
                // A speck.
                if island.area_mm2() < 0.2 * 0.2 {
                    continue;
                }
                let rings = rings(&island, &flow)?;
                if rings.is_empty() {
                    continue;
                }
                lines.extend((rings.into_iter()).map(|ring| line(ring, ExtrusionPath::ROUND)));
                covers.push(island);
            }
            lines.extend((slice.tines.into_iter()).map(|tine| line(tine.to_vec(), 0)));
            covers.extend(slice.tine_areas);
            if !covers.is_empty() {
                let islands = &mut supports.islands[index];
                covers.append(islands);
                *islands = whole(covers)?;
            }
        }
        Ok(())
    }
}

/// `island` filled with rings, from the outside in, each closed.
fn rings(island: &ExPolygon, flow: &Flow) -> Result<Vec<Vec<Point2>>, SupportError> {
    let half = f64::from(0.5 * flow.scaled_width() as f32);
    let apart = f64::from(flow.scaled_spacing() as f32);
    let mut found = Vec::new();
    let mut ring = edge_clip::offset_by(std::slice::from_ref(island), -half, Join::MITER)?;
    while !ring.is_empty() {
        found.extend(ring.iter().flat_map(ExPolygon::rings).map(|ring| {
            let mut points = ring.points.clone();
            points.extend(ring.points.first());
            points
        }));
        ring = edge_clip::offset_by(&ring, -apart, Join::MITER)?;
    }
    Ok(found)
}

/// The bounds of `regions`.
fn bounds<'a>(regions: impl Iterator<Item = &'a ExPolygon>) -> Option<(Point2, Point2)> {
    regions.filter_map(ExPolygon::extents).reduce(|a, b| {
        let low = Point2 {
            x: a.0.x.min(b.0.x),
            y: a.0.y.min(b.0.y),
        };
        let high = Point2 {
            x: a.1.x.max(b.1.x),
            y: a.1.y.max(b.1.y),
        };
        (low, high)
    })
}

/// What is left of `lines` outside `mask`: one that does not come near it
/// stays as it is, of another the pieces that are no shorter than `least` mm
/// (`fin_cut_entities`).
fn cut_lines(
    lines: Vec<ExtrusionPath>,
    mask: &[ExPolygon],
    least: f64,
) -> Result<Vec<ExtrusionPath>, SupportError> {
    let mut kept: Vec<ExtrusionPath> = Vec::with_capacity(lines.len());
    // Whether anything is left of the run a line is laid in turn with.
    let mut begun = false;
    for mut line in lines {
        begun &= line.in_turn;
        let whole = std::slice::from_ref(&line.points);
        if edge_clip::clip_lines(whole, mask)?.is_empty() {
            line.in_turn &= begun;
            begun = true;
            kept.push(line);
            continue;
        }
        for points in edge_clip::lines_outside(whole, mask)? {
            let piece = ExtrusionPath {
                points,
                in_turn: line.in_turn && begun,
                part: line.part & !ExtrusionPath::ROUND,
                ..line.clone()
            };
            if piece.length_mm() >= least {
                begun = true;
                kept.push(piece);
            }
        }
    }
    Ok(kept)
}
