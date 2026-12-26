//! What stands beside a part as a solid, for a model that is to have it as
//! geometry of its own, so that any slicer prints it: "Bake fins..." and "Bake
//! stabilizers...". A port of the reference's Support/FinBake.cpp,
//! Support/FinMesh.cpp and Support/StabilizerBake.cpp.
//!
//! It is planned as it is to be laid, with the settings of the slice, and is
//! kept out of the way of what is kept off supports alone: the supports
//! themselves are no part of the model.

use edge_clip::Join;
use edge_geom::{ExPolygon, Point2, unscaled};
use edge_mesh::boolean::{Op, Solid};
use edge_mesh::{Mesh, Transform};

use super::{Beside, Mark, Planned, Stand, painted, plan};
use crate::fins::brim::{self, BrimFinReport};
use crate::fins::walls::{self, WallReport};
use crate::fins::{self, EPSILON, distance, in_mm, length, less, paint, times, whole};
use crate::stabilizers::{self, Filled, Shape, StabilizerReport, ribs};
use crate::{Annotations, SupportError, SupportSettings};

/// How far a wall that is a part of the object keeps off it at least, in mm:
/// parts of one object run into one another where they touch
/// (`FIN_BAKE_PART_MIN_GAP`, `STABILIZER_BAKE_PART_MIN_GAP`).
pub const LEAST_GAP: f64 = 0.15;
/// How far the web of a brim fin then reaches into the object, in mm, to be
/// one with it (`BRIM_FIN_BAKE_WEB_OVERLAP`).
pub const WEB_INTO: f64 = 0.3;
/// How many lines wide a tine is that any slicer prints
/// (`FIN_BAKE_WIDE_TINE_LINES`).
pub const WIDE: f64 = 2.5;
/// How far a solid goes on over its top, in mm (`MeshOptions::cap`,
/// `FinMeshOptions::cap`): the next begins within it, and a cut at that very
/// height meets it.
pub(crate) const CAP: f64 = 0.01;
/// Islands smaller than this make no solid, in mm².
const SPECK: f64 = 0.1 * 0.1;

/// Which of what stands beside a part is made a solid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Baking {
    /// Fins, walls under overhangs and brim fins.
    Fins,
    Stabilizers,
}

/// How it is made one (`FinBakeOptions`, `StabilizerBakeOptions`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bake {
    pub what: Baking,
    /// For an object of its own, whose tines end at the part; else for a part
    /// of the object, which they are one with.
    pub apart: bool,
    /// Tines [`WIDE`] lines wide, else one line, which not every slicer
    /// prints.
    pub wide: bool,
}

/// What became of it.
#[derive(Clone, Debug)]
pub struct Baked {
    /// About the part's middle, standing on the bed.
    pub mesh: Mesh,
    /// Whether it is brim fins and nothing else.
    pub brim_alone: bool,
    /// How it is to be printed within, where that is to be said.
    pub filled: Option<Filled>,
}

/// Why there is none, in the reference's words.
pub type Unbaked = &'static str;

/// `regions` raised from `from` to `to`, none where one cannot be.
pub(crate) fn prism(regions: &[ExPolygon], from: f64, to: f64) -> Option<Mesh> {
    let ring = |ring: &edge_geom::Polygon| -> Vec<[f32; 2]> {
        (ring.points.iter())
            .map(|at| [unscaled(at.x) as f32, unscaled(at.y) as f32])
            .collect()
    };
    let flat: Vec<edge_mesh::primitives::FlatRegion> = (regions.iter())
        .map(|region| {
            let holes = region.holes.iter().map(ring).collect();
            (ring(&region.contour), holes)
        })
        .collect();
    edge_mesh::primitives::prism(&flat, from as f32, to as f32)
        .filter(|mesh| !mesh.triangles.is_empty())
}

/// `shells` in one solid; where that cannot be done all of them, each closed
/// by itself, which a slicer puts together on every layer.
fn united(shells: &[Mesh]) -> Mesh {
    fn one(shells: &[Mesh]) -> Option<Solid> {
        if let [shell] = shells {
            return Solid::new(shell).ok();
        }
        let (low, high) = shells.split_at(shells.len() / 2);
        // One after the other: the library numbers its solids as they are
        // made and puts triangles in the order of those numbers.
        let (low, high) = (one(low)?, one(high)?);
        low.boolean(&high, Op::Union).ok()
    }
    let whole = (!shells.is_empty()).then(|| one(shells)).flatten();
    (whole.and_then(|solid| solid.mesh().ok()))
        .filter(|mesh| !mesh.triangles.is_empty())
        .unwrap_or_else(|| {
            let mut all = Mesh::default();
            for shell in shells {
                all.append(shell, &Transform::IDENTITY);
            }
            all
        })
}

/// One layer of a solid: from where to where, and what of it is full
/// (`FinMeshLayer`).
struct Band {
    bottom: f64,
    top: f64,
    full: Vec<ExPolygon>,
}

/// The solid of `bands` (`fin_mesh`): layers that are alike are one prism, and
/// each reaches a hair into the next over it.
fn raised(bands: &[Band]) -> Result<Mesh, SupportError> {
    let mut shells = Vec::new();
    for alike in bands.chunk_by(|a, b| a.full == b.full) {
        let (first, last) = (&alike[0], &alike[alike.len() - 1]);
        let next = bands.iter().find(|next| next.bottom > last.bottom);
        let more = match next {
            Some(next) if !next.full.is_empty() => CAP,
            _ => 0.0,
        };
        let top = last.top + more;
        for island in &first.full {
            if island.area_mm2() < SPECK {
                continue;
            }
            let own = std::slice::from_ref(island);
            if let Some(shell) = prism(own, first.bottom, top) {
                shells.push(shell);
                continue;
            }
            // One that touches itself is not cut into triangles: a hair
            // smaller it does not.
            for island in edge_clip::offset_by(own, -distance(0.001), Join::MITER)? {
                shells.extend(prism(&[island], first.bottom, top));
            }
        }
    }
    Ok(united(&shells))
}

/// What a tine covers that is `width` wide and ends where a line of `line`
/// does (`fin_mesh_tine_rect`).
fn tine([from, to]: [Point2; 2], line: f64, width: f64) -> Option<ExPolygon> {
    let (from, to) = (in_mm(from), in_mm(to));
    let long = length(less(to, from));
    (long >= EPSILON).then(|| {
        let way = times(less(to, from), 1.0 / long);
        stabilizers::strip(from, way, long + 0.5 * line, 0.5 * width)
    })
}

/// What fins, ribs or walls are, as one.
fn laid(slice: fins::Slice) -> walls::Slice {
    walls::Slice {
        body: slice.body,
        tines: slice.tines,
        tine_areas: slice.tine_areas,
        ..walls::Slice::default()
    }
}

/// Makes a solid of what `how` asks for beside a part on the bed; what it is
/// made of is counted in `report`, in place of what is laid.
pub(crate) fn bake(
    slices: &[&[ExPolygon]],
    heights: &[f64],
    settings: &SupportSettings,
    annotations: &Annotations,
    how: Bake,
    report: &mut Beside,
) -> Result<Result<Baked, Unbaked>, SupportError> {
    let stand = Stand::new(slices, heights, settings, annotations)?;
    match how.what {
        Baking::Fins => {
            let planned = plan(slices, heights, settings, annotations)?;
            stand.bake_fins(how, &planned, report)
        }
        Baking::Stabilizers => stand.bake_stabilizers(how, report),
    }
}

impl Stand<'_> {
    /// (`plan_fin_bake`, `bake_fins`.)
    fn bake_fins(
        &self,
        how: Bake,
        planned: &Planned,
        report: &mut Beside,
    ) -> Result<Result<Baked, Unbaked>, SupportError> {
        let layers = &self.layers;
        let (fins_on, walls_on) = (self.fin_settings(), self.wall_settings());
        let brim_on = &self.settings.brim_fins;
        if fins_on.is_none() && walls_on.is_none() && brim_on.is_none() {
            return Ok(Err(
                "support fins, fin walls and brim fins are off for this object",
            ));
        }
        let off = |gap: f64| if how.apart { gap } else { gap.max(LEAST_GAP) };
        let volumes = &self.annotations.blocking_volumes;
        let blocked = &self.annotations.painted_blockers;
        let mut all = vec![walls::Slice::default(); layers.len()];
        let mut stands = false;
        if let (Some(own), Some(fins)) = (&fins_on, &planned.fins) {
            let mut found = fins.found.clone();
            if !fins.plan.fins.is_empty() {
                let own = fins::FinSettings {
                    gap: off(own.gap),
                    ..own.clone()
                };
                let clear = fins::clearance(layers, own.gap, false)?;
                let plan = &fins.plan;
                let slices = fins::slice(layers, &own, plan, volumes, blocked, &clear, &mut found)?;
                all = slices.into_iter().map(laid).collect();
                stands = true;
            }
            report.fins = Some(found);
        }
        // What the tips of walls keep off when they are made wider.
        let mut off_tips: Vec<Vec<ExPolygon>> = Vec::new();
        if let (Some(own), Some(plan)) = (&walls_on, &planned.walls) {
            let mut found = plan.report.clone();
            if !plan.walls.is_empty() {
                let mut taken = volumes.clone();
                taken.resize(layers.len(), Vec::new());
                for (taken, fins) in taken.iter_mut().zip(&all) {
                    taken.extend(fins.body.iter().chain(&fins.tine_areas).cloned());
                    *taken = whole(std::mem::take(taken))?;
                }
                let mut own = own.clone();
                own.fin.gap = off(own.fin.gap);
                let mut plan = plan.clone();
                plan.clear = fins::clearance(layers, own.fin.gap, true)?;
                if own.full {
                    plan.standable = Some(walls::part_tops(layers, own.fin.gap)?);
                }
                let mut live = WallReport::default();
                let slices = walls::slice(layers, &own, &plan, &taken, blocked, &mut live)?;
                (found.standing, found.on_part) = (live.standing, live.on_part);
                (found.tines, found.windows) = (live.tines, live.windows);
                for (all, slice) in all.iter_mut().zip(slices) {
                    all.body = whole([std::mem::take(&mut all.body), slice.body].concat())?;
                    all.tines.extend(slice.tines);
                    all.tine_areas.extend(slice.tine_areas);
                    all.tips = slice.tips;
                    all.tip_areas = slice.tip_areas;
                }
                if how.wide {
                    off_tips = fins::grown_obstacles(layers.len(), &taken, self.line_width)?;
                    for (off, clear) in off_tips.iter_mut().zip(plan.clear) {
                        off.extend(clear);
                    }
                }
                stands = true;
            }
            report.walls = Some(found);
        }
        let others = stands;
        if let Some(own) = brim_on {
            let mut found = BrimFinReport::default();
            let mut own = own.laid_with(self.line_width);
            let sites = brim::plan(layers[0].islands, &own, &self.annotations.ears);
            if !how.apart {
                if own.gap > EPSILON {
                    own.gap = off(own.gap);
                }
                match own.web_gap > EPSILON {
                    true => own.web_gap = off(own.web_gap),
                    false => own.web_into = WEB_INTO,
                }
            }
            if !sites.is_empty() {
                let taken = (all.iter().enumerate())
                    .map(|(index, slice)| {
                        let kept_off = [volumes, blocked].map(|areas| areas.get(index));
                        let own = [&slice.body, &slice.tine_areas, &slice.tip_areas];
                        let every = kept_off.into_iter().flatten().chain(own);
                        whole(every.flatten().cloned().collect())
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let slices = brim::slice(layers, &own, &sites, &taken, &mut found)?;
                for (all, slice) in all.iter_mut().zip(slices) {
                    stands |= !slice.body.is_empty();
                    all.body = whole([std::mem::take(&mut all.body), slice.body].concat())?;
                    all.tines.extend(slice.tines);
                    all.tine_areas.extend(slice.tine_areas);
                }
            }
            report.brim_fins = Some(found);
            if !stands && fins_on.is_none() && walls_on.is_none() {
                return Ok(Err(match sites.is_empty() {
                    true => {
                        "no brim fin fits this object with its settings (no corner sharp enough)"
                    }
                    false => {
                        "every brim fin was left out (support blockers, or no room beside the part)"
                    }
                }));
            }
        }
        if !stands {
            let unpainted = |own: &fins::FinSettings| {
                !own.auto && painted(self.annotations, Mark::Fin).is_empty()
            };
            return Ok(Err(match (&fins_on, &walls_on, brim_on) {
                (Some(own), None, None) if unpainted(own) => {
                    "no fin spots are painted on this object"
                }
                (Some(_), None, None) => "no fin fits this object with its settings",
                (None, Some(_), None) => {
                    "no fin wall fits this object's overhangs with its settings"
                }
                _ => "no fin, fin wall or brim fin fits this object with its settings",
            }));
        }
        let mesh = raised(&self.bands(&all, how, &off_tips)?)?;
        if mesh.triangles.is_empty() {
            let walled = (planned.walls.as_ref()).is_some_and(|plan| !plan.walls.is_empty());
            return Ok(Err(match walled {
                true => {
                    "every fin and fin wall was removed (support blockers, or no room beside or under the part)"
                }
                false => "every fin was removed (support blockers, or no room beside the part)",
            }));
        }
        Ok(Ok(Baked {
            mesh,
            brim_alone: !others,
            filled: None,
        }))
    }

    /// What of each layer is full (`fin_mesh_layers`): of the bodies what
    /// there is room for a line in, and the lines as wide as they are to be.
    fn bands(
        &self,
        slices: &[walls::Slice],
        how: Bake,
        off_tips: &[Vec<ExPolygon>],
    ) -> Result<Vec<Band>, SupportError> {
        let line = self.line_width;
        let width = if how.wide { WIDE * line } else { line };
        let mut below: Vec<ExPolygon> = Vec::new();
        let mut bands = Vec::with_capacity(slices.len());
        for (index, (layer, slice)) in self.layers.iter().zip(slices).enumerate() {
            let least = match index {
                0 => self.settings.flow(layer.height, true)?.width,
                _ => line,
            };
            let mut full = Vec::new();
            for island in &slice.body {
                let own = std::slice::from_ref(island);
                if island.area_mm2() >= 0.2 * 0.2
                    && !edge_clip::offset_by(own, -distance(0.5 * least), Join::MITER)?.is_empty()
                {
                    full.push(island.clone());
                }
            }
            full.extend(slice.tip_areas.iter().cloned());
            if how.wide {
                if !slice.tips.is_empty() {
                    let lines = slice.tips.iter().map(Vec::as_slice);
                    let mut tips = edge_clip::thicken_by(lines, distance(0.5 * width))?;
                    if let Some(off) = off_tips.get(index).filter(|off| !off.is_empty()) {
                        tips = edge_clip::difference(&tips, off)?;
                    }
                    // On what is under them.
                    full.extend(edge_clip::intersection(&tips, &below)?);
                }
                below = whole(full.clone())?;
            }
            if how.wide || how.apart {
                let mut tines: Vec<ExPolygon> = (slice.tines.iter())
                    .filter_map(|path| tine(*path, line, width))
                    .collect();
                if how.apart && !tines.is_empty() {
                    tines = edge_clip::difference(&tines, layer.islands)?;
                }
                full.extend(tines);
            } else {
                full.extend(slice.tine_areas.iter().cloned());
            }
            bands.push(Band {
                bottom: layer.top - layer.height,
                top: layer.top,
                full: whole(full)?,
            });
        }
        Ok(bands)
    }

    /// (`bake_stabilizers`.)
    fn bake_stabilizers(
        &self,
        how: Bake,
        report: &mut Beside,
    ) -> Result<Result<Baked, Unbaked>, SupportError> {
        let Some(own) = &self.settings.stabilizers else {
            return Ok(Err("side stabilizers are off for this object"));
        };
        let mut own = own.laid_with(self.line_width);
        let mut found = StabilizerReport::default();
        let patches = painted(self.annotations, Mark::Stabilizer);
        let spots = paint::spots_up(&patches, own.spacing);
        let none = "no stabilizer fits this object with its settings";
        let (mesh, filled) = if own.shape == Shape::Rib {
            let ribs = ribs::plan(&self.layers, &own, &spots, &mut found)?;
            if ribs.is_empty() {
                return Ok(Err(none));
            }
            let slices = ribs::slice(&self.layers, &own, &ribs, &[], &mut found)?;
            let slices: Vec<walls::Slice> = slices.into_iter().map(laid).collect();
            let how = Bake { wide: true, ..how };
            // All wall, as the live ones; as a part it prints as the object
            // does, or its tines would not be one with that.
            let filled = how.apart.then_some(Filled::SOLID);
            (raised(&self.bands(&slices, how, &[])?)?, filled)
        } else {
            let plan = stabilizers::plan(&self.layers, &own, &spots, &mut found);
            if plan.struts.is_empty() {
                return Ok(Err(none));
            }
            // They stand where they are planned; the gap moves their tips.
            own.gap = match how.apart {
                true => own.gap.max(0.0),
                false => own.gap.max(LEAST_GAP),
            };
            let shells = stabilizers::solid::shells(&self.layers, &own, &plan)?;
            (united(&shells), Some(own.filled()))
        };
        report.stabilizers = Some(found);
        if mesh.triangles.is_empty() {
            return Ok(Err("the stabilizer mesh came out empty"));
        }
        Ok(Ok(Baked {
            mesh,
            brim_alone: false,
            filled,
        }))
    }
}

#[cfg(test)]
mod tests;
