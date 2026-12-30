//! Supports on a plate printed from nozzles of two sizes: which filament
//! lays each of their lines, as wide as its nozzle asks, and which of
//! their layers a larger nozzle lays as one, like the part's own slabs
//! (SupportMergePlan.cpp `make_support_merge_plan`,
//! `merge_support_layers_multi_diameter`; TreeSupport.cpp
//! `fold_base_areas_multi_diameter`, which comes to the same here).
//!
//! The areas are worked out as on any plate, a layer at a time, and are
//! folded together before lines are laid in them:
//!
//! - Dense layers from the part down: one that no nozzle meant for it lays
//!   at its height is taken together with those under it, as many as the
//!   nozzle's ladder has ending there, or into the one over it.
//! - Bodies likewise, each slab as wide as its top layer, without what is
//!   dense in any of its layers and clear of the part over its whole
//!   height. What a slab leaves of the layers in it stays as it is.
//! - A dense layer whose body went into a slab that ends further down is
//!   laid down to there.
//!
//! What is chosen for no nozzle here (`support_filament` 0) is made for the
//! part's own filament, and where that lays no line so thin, for the finest
//! nozzle that has something else to print there. No filament is asked for
//! on its account ([`crate::made_for`]): where that one prints nothing else
//! on the layer, or a change is flushed there, another lays it. The
//! reference leaves those lines to whichever filament the layer starts
//! with, as wide as the first extruder's nozzle asks, whichever lays them.
//! So does this one where no nozzle takes layers together and nothing is
//! chosen for the supports ([`Nozzles::planned_only`]): only dense layers are
//! planned there, for the finest of the part's own.

use edge_clip::Join;
use edge_config::FloatOrPercent;
use edge_extrusion::{ExtrusionPath, Flow, LineWidths};
use edge_geom::{Coord, ExPolygon, scaled};
use rayon::prelude::*;

use crate::settings::DenseLine;
use crate::{Job, NEIGHBOUR_GAP, SupportError, SupportSettings};

const EPSILON: f64 = 1e-4;

/// A filament, and how the nozzle it prints from lays supports.
#[derive(Clone, Debug)]
pub struct Nozzle {
    /// Counted from 1.
    pub filament: usize,
    pub diameter: f64,
    /// Its process's widths, those of the plate's where it has none.
    pub line_width: FloatOrPercent,
    pub support_line_width: FloatOrPercent,
    pub initial_layer_line_width: FloatOrPercent,
    /// The least and the most it lays in one, in mm.
    pub heights: (f64, f64),
    /// The first and the last of the part's layers it takes together, from
    /// the bed up; none where it lays every layer.
    pub bands: Option<Vec<(usize, usize)>>,
    pub soluble: bool,
}

impl Nozzle {
    /// Whether it lays a line `height` mm high.
    pub fn lays(&self, height: f64) -> bool {
        height >= self.heights.0 - EPSILON && height <= self.heights.1 + EPSILON
    }

    /// The lowest layer of what it lays in one on `top`.
    fn band(&self, top: usize) -> Option<usize> {
        match &self.bands {
            None => Some(top),
            Some(bands) => {
                (bands.binary_search_by_key(&top, |band| band.1).ok()).map(|at| bands[at].0)
            }
        }
    }
}

/// What lays the supports of one object. Layers are the part's own, from
/// the first on the bed or on its raft.
#[derive(Clone, Debug, Default)]
pub struct Nozzles {
    pub all: Vec<Nozzle>,
    /// By layer, which of `all` the part is printed in there.
    pub own: Vec<Vec<usize>>,
    /// Those chosen for the bodies and for the dense layers.
    pub body: Option<usize>,
    pub dense: Option<usize>,
    /// The height of each layer, in mm.
    pub heights: Vec<f64>,
    /// By layer, the areas of the part's slabs it is in.
    pub slabs: Vec<Vec<ExPolygon>>,
    /// By layer, the finest nozzle's filament that prints something on the
    /// plate there.
    pub beside: Vec<Option<usize>>,
    /// Lines nothing is planned for are laid as on a plate of one nozzle
    /// size: in any filament, as wide as the settings say.
    pub planned_only: bool,
}

/// What a line is part of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Kind {
    Body,
    Dense,
}

/// How a line is laid.
pub(crate) struct Line {
    pub flow: Flow,
    /// The filament it is asked for, where that is settled here.
    filament: Option<u32>,
    /// What marks how it is asked for ([`crate::made_for`]).
    mark: u32,
}

impl Line {
    /// Has `lines` laid in its filament, where that is settled.
    pub(crate) fn ask(&self, lines: &mut [ExtrusionPath]) {
        if let Some(filament) = self.filament {
            for line in lines {
                line.part = filament | self.mark | crate::round(line.part);
            }
        }
    }
}

impl Nozzles {
    /// Whether some nozzle takes the first layers together from the bed up,
    /// the first being too thin for it.
    pub(crate) fn slab_on_bed(&self) -> bool {
        (self
            .all
            .iter()
            .filter_map(|nozzle| nozzle.bands.as_ref()?.first()))
        .any(|(bottom, top)| *bottom == 0 && *top > 0)
    }

    fn chosen(&self, kind: Kind) -> Option<usize> {
        match kind {
            Kind::Body => self.body,
            Kind::Dense => self.dense,
        }
    }

    /// `settings` with the widths of the nozzles chosen for the bodies and
    /// for the dense layers, by which the areas are made; those of
    /// `settings` for what none is chosen for, and nothing where none is for
    /// either.
    pub(crate) fn widened(&self, settings: &SupportSettings) -> Option<SupportSettings> {
        let of = |at: Option<usize>| at.and_then(|at| self.all.get(at));
        let (body, dense) = (of(self.body), of(self.dense));
        if body.is_none() && dense.is_none() {
            return None;
        }
        let dense_line = match dense {
            Some(nozzle) => DenseLine {
                support_line_width: nozzle.support_line_width,
                line_width: nozzle.line_width,
                nozzle_diameter: nozzle.diameter,
            },
            None => DenseLine {
                support_line_width: settings.support_line_width,
                line_width: settings.line_width,
                nozzle_diameter: settings.nozzle_diameter,
            },
        };
        let mut widened = SupportSettings {
            dense_line: Some(dense_line),
            ..settings.clone()
        };
        if let Some(nozzle) = body {
            widened.support_line_width = nozzle.support_line_width;
            widened.line_width = nozzle.line_width;
            widened.initial_layer_line_width = nozzle.initial_layer_line_width;
            widened.nozzle_diameter = nozzle.diameter;
        }
        Some(widened)
    }

    /// Which lays a line `height` mm high that nothing was planned for, on
    /// `layer`; none for a raft's.
    fn thin(&self, layer: Option<usize>, height: f64, chosen: Option<usize>) -> usize {
        if let Some(chosen) = chosen {
            return chosen;
        }
        let here = (layer.and_then(|at| self.own.get(at)))
            .filter(|own| !own.is_empty())
            .or_else(|| self.own.iter().find(|own| !own.is_empty()));
        let own = here.map_or(&[][..], Vec::as_slice);
        let lays = |at: &usize| self.all[*at].lays(height);
        // On the bed and in a raft each prints what there is.
        let whole = layer.unwrap_or(0) == 0;
        let steady =
            (own.iter().copied()).find(|at| lays(at) && (whole || self.all[*at].bands.is_none()));
        let beside = || (layer.and_then(|at| self.beside.get(at).copied().flatten())).filter(lays);
        let any = || {
            let off = |at: &usize| {
                let (least, most) = self.all[*at].heights;
                (least - height).max(height - most).max(0.0)
            };
            (0..self.all.len())
                .filter(|at| !self.all[*at].soluble)
                .min_by(|a, b| off(a).total_cmp(&off(b)))
        };
        steady
            .or_else(beside)
            .or_else(|| own.iter().copied().find(&lays))
            .or_else(any)
            .or_else(|| own.first().copied())
            .unwrap_or(0)
    }

    /// The lines of nozzle `at`, `height` mm high.
    fn line(
        &self,
        at: usize,
        height: f64,
        first_layer: bool,
        settings: &SupportSettings,
    ) -> Result<Line, SupportError> {
        let Some(nozzle) = self.all.get(at) else {
            return plain(settings, height, first_layer);
        };
        let flow = Flow::from_widths(
            &LineWidths {
                line_width: nozzle.line_width,
                initial_layer_line_width: nozzle.initial_layer_line_width,
                nozzle_diameter: nozzle.diameter,
            },
            nozzle.support_line_width,
            Flow::auto_support_width(nozzle.diameter),
            height,
            first_layer,
        )?;
        Ok(Line {
            flow,
            filament: Some(nozzle.filament as u32),
            mark: 0,
        })
    }

    /// Whether nozzle `at` may lay the body's stripes where none is chosen.
    fn weaves(&self, at: usize, own: &SupportSettings) -> bool {
        !self.all[at].soluble && self.all[at].filament != own.interface_filament
    }

    /// The lines of a raft's layer.
    fn of_raft(
        &self,
        kind: Kind,
        height: f64,
        first_layer: bool,
        settings: &SupportSettings,
    ) -> Result<Line, SupportError> {
        let chosen = self.chosen(kind);
        Ok(Line {
            mark: match chosen {
                Some(_) => 0,
                None => crate::PLANNED,
            },
            ..self.line(
                self.thin(None, height, chosen),
                height,
                first_layer,
                settings,
            )?
        })
    }

    /// Which of `all` may lay a support of `kind` that goes through layers
    /// `low..=top`: the one chosen, else the part's own there.
    fn candidates(&self, kind: Kind, top: usize, low: usize) -> Vec<usize> {
        if let Some(chosen) = self.chosen(kind) {
            // One that dissolves is laid as it comes for a body.
            let skip = kind == Kind::Body && self.all[chosen].soluble;
            return if skip { Vec::new() } else { vec![chosen] };
        }
        let within = |low: usize, top: usize| {
            let mut found: Vec<usize> = Vec::new();
            let top = top.min(self.own.len().saturating_sub(1));
            for at in self.own.iter().take(top + 1).skip(low).flatten() {
                if !self.all[*at].soluble && !found.contains(at) {
                    found.push(*at);
                }
            }
            found
        };
        let found = within(low, top);
        if found.is_empty() {
            return within(low.saturating_sub(1), top + 1);
        }
        found
    }

    /// The nozzle that lays layers `low..=top` in one: the largest for a
    /// body, the finest for a dense layer.
    fn slab(&self, kind: Kind, top: usize, low: usize) -> Option<usize> {
        let mut best: Option<usize> = None;
        for at in self.candidates(kind, top, low) {
            if self.all[at].band(top) != Some(low) {
                continue;
            }
            let better = best.is_none_or(|best| match kind {
                Kind::Body => self.all[at].diameter > self.all[best].diameter,
                Kind::Dense => self.all[at].diameter < self.all[best].diameter,
            });
            if better {
                best = Some(at);
            }
        }
        best
    }

    /// The lowest layer any of them takes together with `top`.
    fn reach(&self, kind: Kind, top: usize, low: usize) -> Option<usize> {
        (self.candidates(kind, top, low).into_iter())
            .filter_map(|at| self.all[at].band(top))
            .min()
    }

    fn height(&self, top: usize, low: usize) -> f64 {
        self.heights[low..=top].iter().sum()
    }
}

/// A line as the settings have it, whichever nozzle lays it.
fn plain(settings: &SupportSettings, height: f64, first: bool) -> Result<Line, SupportError> {
    Ok(Line {
        flow: settings.flow(height, first)?,
        filament: None,
        mark: 0,
    })
}

/// The line of a tine on the part's layer `layer`, laid with its dense layers
/// in `filament`, or in whichever those are in for 0.
pub(crate) fn tine_line(
    nozzles: Option<&Nozzles>,
    layer: usize,
    height: f64,
    filament: usize,
    settings: &SupportSettings,
) -> Result<Line, SupportError> {
    let Some(nozzles) = nozzles else {
        return plain(settings, height, false);
    };
    if nozzles.planned_only {
        return plain(settings, height, false);
    }
    let own = (nozzles.all.iter()).position(|nozzle| filament > 0 && nozzle.filament == filament);
    let at = nozzles.thin(Some(layer), height, own.or(nozzles.dense));
    nozzles.line(at, height, false, settings)
}

/// The lines of a raft's layer `height` mm high.
pub(crate) fn raft_line(
    nozzles: Option<&Nozzles>,
    kind: Kind,
    height: f64,
    first_layer: bool,
    settings: &SupportSettings,
) -> Result<Line, SupportError> {
    match nozzles {
        Some(nozzles) => nozzles.of_raft(kind, height, first_layer, settings),
        None => plain(settings, height, first_layer),
    }
}

impl Stripes {
    /// How far apart lines of `line` are in a stripe: as many to one of the
    /// widest nozzle's as fill it. The reference leaves a finer nozzle's as
    /// far apart as the widest's, which fills half of a stripe.
    pub(crate) fn step(&self, line: &Line) -> Coord {
        let own = line.flow.scaled_spacing().max(1) as f64;
        self.spacing / ((self.spacing as f64 / own).round() as Coord).max(1)
    }
}

/// Some areas of a support, laid in one with the `down` layers under them.
#[derive(Clone, Debug, Default)]
pub(crate) struct Piece {
    pub areas: Vec<ExPolygon>,
    pub down: usize,
}

/// What of `levels` is laid in a slab that lies on the bed, on every layer
/// but the first.
pub(crate) fn slabs_on_bed(levels: &[Level]) -> Vec<ExPolygon> {
    (levels.iter().enumerate().skip(1))
        .flat_map(|(top, level)| {
            [&level.slab, &level.contact, &level.dense]
                .into_iter()
                .filter(move |piece| piece.down == top)
        })
        .flat_map(|piece| piece.areas.iter().cloned())
        .collect()
}

/// What of a support is on one layer.
#[derive(Clone, Debug, Default)]
pub(crate) struct Level {
    /// Dense layers over the part.
    pub feet: Piece,
    /// The topmost dense layers and those under them, where a support has
    /// them apart.
    pub contact: Piece,
    pub dense: Piece,
    /// The body as it was made, and what of it is laid in a slab.
    pub body: Piece,
    pub slab: Piece,
    /// The nozzles planned for what is dense and for the slab.
    pub dense_by: Option<usize>,
    pub slab_by: Option<usize>,
    /// Woven ([`crate::interlock`]), so laid by itself and in no slab
    /// (Support/SupportMergePlan.cpp `frozen`).
    pub woven: bool,
}

impl Level {
    /// Whether anything of the support is on the layer.
    pub(crate) fn is_laid(&self) -> bool {
        [
            &self.feet,
            &self.contact,
            &self.dense,
            &self.body,
            &self.slab,
        ]
        .into_iter()
        .any(|piece| !piece.areas.is_empty())
    }
}

/// How the stripes of a woven layer are laid.
pub(crate) struct Stripes {
    /// From one line of the widest nozzle to the next, for both kinds and on
    /// every layer.
    pub spacing: Coord,
    pub body: Line,
    pub dense: Line,
}

impl Level {
    fn tops(&self) -> [&Piece; 2] {
        [&self.contact, &self.dense]
    }

    fn has_top(&self) -> bool {
        self.tops().iter().any(|piece| !piece.areas.is_empty())
    }

    fn is_empty(&self) -> bool {
        !self.has_top() && self.body.areas.is_empty()
    }

    fn faces(&self) -> [&Piece; 3] {
        [&self.feet, &self.contact, &self.dense]
    }

    /// All of it.
    pub(crate) fn covered(&self) -> Result<Vec<ExPolygon>, SupportError> {
        let all: Vec<ExPolygon> = (self.faces().into_iter())
            .chain([&self.body, &self.slab])
            .flat_map(|piece| piece.areas.iter().cloned())
            .collect();
        Ok(edge_clip::union_ex(&all)?)
    }
}

impl Job<'_> {
    /// The lines of `kind` on layer `index`, a raft's layers counted, laid
    /// in one with the `down` layers under it. `own` has the settings of
    /// the dense layers' part, where that is one of several.
    pub(crate) fn line(
        &self,
        kind: Kind,
        index: usize,
        down: usize,
        planned: Option<&Level>,
        own: Option<&SupportSettings>,
    ) -> Result<Line, SupportError> {
        // Dense lines on the bed are as wide as those above it; only the
        // body and a raft take the first layer's width (SupportCommon.cpp
        // `generate_support_toolpaths`, `interface_as_base`, `first_layer_flow`).
        // A body's slab on the bed is its first layer.
        let first_layer = match kind {
            Kind::Body => index == down,
            Kind::Dense => index == 0 && self.ground() > 0,
        };
        let Some(nozzles) = self.nozzles else {
            return plain(self.settings, self.laid_by(index), first_layer);
        };
        let Some(layer) = index.checked_sub(self.ground()) else {
            return nozzles.of_raft(kind, self.height_of(index), first_layer, self.settings);
        };
        let height = nozzles.height(layer, layer - down);
        let planned = planned.and_then(|level| match kind {
            Kind::Dense => level.dense_by,
            Kind::Body if down > 0 => level.slab_by,
            Kind::Body => None,
        });
        // A part may have its dense layers in a filament of its own.
        let chosen = match own.filter(|_| kind == Kind::Dense) {
            Some(own) => {
                (nozzles.all.iter()).position(|nozzle| nozzle.filament == own.interface_filament)
            }
            None => nozzles.chosen(kind),
        };
        if nozzles.planned_only && planned.or(chosen).is_none() {
            return plain(self.settings, self.laid_by(index), first_layer);
        }
        let at = planned.unwrap_or_else(|| nozzles.thin(Some(layer), height, chosen));
        Ok(Line {
            mark: match planned {
                Some(at) if nozzles.chosen(kind) == Some(at) => 0,
                Some(_) => crate::PLANNED,
                None if chosen.is_some() => 0,
                None => crate::LEANS,
            },
            ..nozzles.line(at, height, first_layer, self.settings)?
        })
    }

    /// Lays `areas` of layer `index` dense in `line`, `gap` mm between lines.
    ///
    /// Solid ones lie as near to one another as the layer they are in asks
    /// for, where the part has layers of several heights. The reference has
    /// them apart as in a layer of `layer_height` and only their plastic by
    /// the layer (SupportCommon.cpp `generate_support_toolpaths`,
    /// `filler->spacing` against `with_height`): 7 % too much in 0.08 mm
    /// layers of a 0.2 mm object, 9 % too little in 0.28 mm ones of a 0.12
    /// mm one. On purpose not here. Those with a gap between them stay as
    /// they are there: each lies on the one under it, as all run one way,
    /// and would drift over the gaps otherwise.
    pub(crate) fn lay_dense(
        &self,
        areas: &[ExPolygon],
        own: &SupportSettings,
        (gap, turn): (f64, usize),
        index: usize,
        line: &Line,
        paths: &mut Vec<ExtrusionPath>,
    ) -> Result<(), SupportError> {
        let from = paths.len();
        let mut apart = line.flow;
        let height = self.thickness_of(index);
        // Another nozzle's line is as high as its layer already.
        if index > 0
            && line.filament.is_none()
            && apart.spacing / (apart.spacing + gap) > 0.95
            && (height - self.height_of(index)).abs() > 1e-9
        {
            apart = Flow::new(apart.width, height, apart.nozzle_diameter)?;
        }
        crate::dense::lay(areas, own, gap, turn, &apart, paths)?;
        for path in &mut paths[from..] {
            path.flow = line.flow;
        }
        Ok(())
    }

    /// How far apart the lines of an object's stripes are: as the widest of
    /// those that lay them has them, so that both kinds are on one grid
    /// (SupportParameters.hpp `interlock_line_spacing`).
    pub(crate) fn stripe_spacing(&self, own: &SupportSettings) -> Result<Coord, SupportError> {
        let plain = self.settings.flow(self.layer_height, false)?;
        let Some(nozzles) = self.nozzles else {
            return Ok(plain.scaled_spacing());
        };
        let weavers = (0..nozzles.all.len()).filter(|at| match nozzles.body {
            Some(body) => *at == body,
            None => nozzles.weaves(*at, own),
        });
        let dense = (nozzles.all.iter())
            .position(|nozzle| nozzle.filament == own.interface_filament)
            .or(nozzles.dense);
        let mut widest = None;
        for at in weavers.chain(dense) {
            let line = nozzles.line(at, self.layer_height, false, self.settings)?;
            widest = widest.max(Some(line.flow.scaled_spacing()));
        }
        Ok(widest.unwrap_or_else(|| plain.scaled_spacing()))
    }

    /// The stripes of layer `index`, a raft's layers counted. The body's are
    /// never in the dense layers' filament where another is there.
    pub(crate) fn stripes(
        &self,
        index: usize,
        own: &SupportSettings,
    ) -> Result<Stripes, SupportError> {
        let mut body = self.line(Kind::Body, index, 0, None, None)?;
        if let Some(nozzles) = self.nozzles
            && nozzles.body.is_none()
            && body.filament == Some(own.interface_filament as u32)
        {
            let here = (index.checked_sub(self.ground()))
                .and_then(|layer| nozzles.own.get(layer))
                .into_iter()
                .flatten()
                .copied();
            if let Some(at) = (here.chain(0..nozzles.all.len())).find(|at| nozzles.weaves(*at, own))
            {
                body = nozzles.line(at, self.laid_by(index), index == 0, self.settings)?;
            }
        }
        // They are asked for in their own filament: no change is flushed into
        // the body of a woven layer, nor do they go with whatever is laid
        // beside them, which may be the dense layers' (ToolOrdering.cpp
        // `mark_wiping_extrusions`, `collect_extruders`).
        if self
            .nozzles
            .is_some_and(|nozzles| nozzles.chosen(Kind::Body).is_none())
        {
            body.mark = crate::PLANNED | crate::STRIPE;
        }
        Ok(Stripes {
            spacing: self.stripe_spacing(own)?,
            body,
            dense: self.line(Kind::Dense, index, 0, None, Some(own))?,
        })
    }

    /// Folds what a larger nozzle lays in one; `levels` are the supports'
    /// layers from the part's first on. The first layer is laid as it is
    /// but for what goes into a slab that lies on the bed
    /// ([`Nozzles::slab_on_bed`]), and so is what is dense where `tops` is false.
    pub(crate) fn fold(&self, levels: &mut [Level], tops: bool) -> Result<(), SupportError> {
        let Some(nozzles) = self.nozzles else {
            return Ok(());
        };
        if levels.iter().skip(1).all(Level::is_empty) {
            return Ok(());
        }
        let near = (self.slices[self.ground()..].par_iter())
            .map(|slice| edge_clip::offset(slice, scaled(self.settings.gap_beside()), Join::MITER))
            .collect::<Result<_, _>>()?;
        let fold = Fold {
            job: self,
            nozzles,
            near,
            floor: usize::from(!nozzles.slab_on_bed()),
            spread_out: !tops,
        };
        if tops {
            fold.tops(levels)?;
        }
        fold.bodies(levels)?;
        if tops {
            fold.land(levels)?;
        }
        Ok(())
    }
}

struct Fold<'a> {
    job: &'a Job<'a>,
    nozzles: &'a Nozzles,
    /// The part on each of its layers with the distance kept beside it.
    near: Vec<Vec<ExPolygon>>,
    /// The lowest layer that is folded with others.
    floor: usize,
    /// Whether the first layer is spread out already, as the older trees'
    /// is where they are drawn.
    spread_out: bool,
}

fn minus(area: &[ExPolygon], taken: &[ExPolygon]) -> Result<Vec<ExPolygon>, SupportError> {
    if area.is_empty() || taken.is_empty() {
        return Ok(area.to_vec());
    }
    Ok(edge_clip::difference(area, taken)?)
}

impl Fold<'_> {
    /// Where nothing may be that is laid in one through `low..=top`: near
    /// the part on any of these layers, and in the gap over what of it lies
    /// under them. (The reference leaves that gap to chance.)
    fn clearance(&self, low: usize, top: usize) -> Result<Vec<ExPolygon>, SupportError> {
        let mut near: Vec<ExPolygon> = self.near[low..=top.min(self.near.len() - 1)]
            .iter()
            .flatten()
            .cloned()
            .collect();
        let slices = &self.job.slices[self.job.ground()..];
        for under in &slices[low.saturating_sub(self.job.air.below(low + self.job.ground()))..low] {
            near.extend(edge_clip::offset(
                under,
                scaled(NEIGHBOUR_GAP),
                Join::MITER,
            )?);
        }
        Ok(edge_clip::union_ex(&near)?)
    }

    /// Where the part begins in the gap over `top`: what was placed lower
    /// for it is not to be lifted there.
    fn gap_over(&self, top: usize) -> Result<Vec<ExPolygon>, SupportError> {
        let mut zone = Vec::new();
        for layer in top + 1..=top + self.job.air.above(top + self.job.ground()) {
            zone.extend(self.near.get(layer).into_iter().flatten().cloned());
            if let Some(slabs) = self.nozzles.slabs.get(layer).filter(|own| !own.is_empty()) {
                zone.extend(edge_clip::offset(
                    slabs,
                    scaled(self.job.settings.gap_beside()),
                    Join::MITER,
                )?);
            }
        }
        Ok(edge_clip::union_ex(&zone)?)
    }

    /// The nozzle that lays the dense layers `low..=top` in one, and what
    /// is dense over the part on `top` as high as that layer.
    fn dense(&self, level: &Level, top: usize, low: usize) -> Option<usize> {
        (self.nozzles.slab(Kind::Dense, top, low)).filter(|at| self.feet_fit(level, top, *at))
    }

    fn feet_fit(&self, level: &Level, top: usize, at: usize) -> bool {
        level.feet.areas.is_empty() || self.nozzles.all[at].lays(self.nozzles.heights[top])
    }

    fn tops(&self, levels: &mut [Level]) -> Result<(), SupportError> {
        let mut top = levels.len();
        while top > self.floor {
            top -= 1;
            if !levels[top].has_top() || levels[top].woven {
                continue;
            }
            if let Some(at) = self.dense(&levels[top], top, top) {
                levels[top].dense_by = Some(at);
                continue;
            }
            let mut low = top;
            let mut found = None;
            while found.is_none()
                && low > self.floor
                && !levels[low - 1].is_empty()
                && !levels[low - 1].woven
            {
                if (self.nozzles.reach(Kind::Dense, top, low - 1)).is_none_or(|most| most > low - 1)
                {
                    break;
                }
                low -= 1;
                found = self.dense(&levels[top], top, low);
            }
            if let Some(at) = found
                && self.join(levels, top, low, at)?
            {
                // On with the highest that kept something in the gap.
                top = (low..top)
                    .rev()
                    .find(|under| levels[*under].has_top())
                    .map_or(low, |under| under + 1);
                continue;
            }
            // Or into the one over it.
            let Some(over) = (top + 1..levels.len()).find(|over| levels[*over].has_top()) else {
                continue;
            };
            let reaches = !levels[top..=over].iter().any(|level| level.woven)
                && (levels[over].tops().iter())
                    .filter(|piece| !piece.areas.is_empty())
                    .any(|piece| over - piece.down <= top + 1);
            if reaches && let Some(at) = self.dense(&levels[over], over, top) {
                self.join(levels, over, top, at)?;
            }
        }
        Ok(())
    }

    /// Lays what is dense on layers `low..=top` in one. False where the
    /// part leaves no room for it.
    fn join(
        &self,
        levels: &mut [Level],
        top: usize,
        low: usize,
        at: usize,
    ) -> Result<bool, SupportError> {
        let gap = self.gap_over(top)?;
        let mut all = Vec::new();
        for (layer, level) in levels.iter().enumerate().take(top + 1).skip(low) {
            for piece in level.tops() {
                if layer == top {
                    all.extend(piece.areas.iter().cloned());
                } else {
                    all.extend(minus(&piece.areas, &gap)?);
                }
            }
        }
        let slab = minus(&edge_clip::union_ex(&all)?, &self.clearance(low, top)?)?;
        if slab.is_empty() {
            return Ok(false);
        }
        for (layer, level) in levels.iter_mut().enumerate().take(top + 1).skip(low) {
            level.body.areas = minus(&level.body.areas, &slab)?;
            level.dense_by = None;
            let contact = !level.contact.areas.is_empty();
            for piece in [&mut level.contact, &mut level.dense] {
                piece.areas = if layer == top || gap.is_empty() {
                    Vec::new()
                } else {
                    minus(&edge_clip::intersection(&piece.areas, &gap)?, &slab)?
                };
            }
            if layer == top {
                let piece = if contact {
                    &mut level.contact
                } else {
                    &mut level.dense
                };
                *piece = Piece {
                    areas: slab.clone(),
                    down: top - low,
                };
                level.dense_by = Some(at);
            }
        }
        Ok(true)
    }

    fn bodies(&self, levels: &mut [Level]) -> Result<(), SupportError> {
        let mut top = levels.len();
        while top > self.floor {
            top -= 1;
            if levels[top].body.areas.is_empty() || levels[top].woven {
                continue;
            }
            // Down to the last that ends a slab: heights between may be no
            // nozzle's and still lead to one.
            let mut found = None;
            let mut low = top;
            while low > self.floor
                && !levels[low - 1].body.areas.is_empty()
                && !levels[low - 1].woven
            {
                if (self.nozzles.reach(Kind::Body, top, low - 1)).is_none_or(|most| most > low - 1)
                {
                    break;
                }
                low -= 1;
                if let Some(at) = self.nozzles.slab(Kind::Body, top, low) {
                    found = Some((low, at));
                }
            }
            if let Some((low, at)) = found {
                self.join_bodies(levels, top, low, at)?;
                top = low;
            }
        }
        Ok(())
    }

    fn join_bodies(
        &self,
        levels: &mut [Level],
        top: usize,
        low: usize,
        at: usize,
    ) -> Result<(), SupportError> {
        let dense: Vec<ExPolygon> = (levels[low..=top].iter())
            .flat_map(Level::faces)
            .flat_map(|piece| piece.areas.iter().cloned())
            .collect();
        let dense = edge_clip::union_ex(&dense)?;
        let slab = minus(&levels[top].body.areas, &dense)?;
        let slab = minus(&slab, &self.clearance(low, top)?)?;
        // Where a line of that nozzle fits; the reference lays nothing where
        // none does.
        let height = self.nozzles.height(top, low);
        let line = (self.nozzles).line(at, height, low == 0, self.job.settings)?;
        let mut wide = Vec::with_capacity(slab.len());
        for piece in slab {
            let inner = edge_clip::offset(
                std::slice::from_ref(&piece),
                -line.flow.scaled_width() / 2,
                Join::MITER,
            )?;
            if !inner.is_empty() {
                wide.push(piece);
            }
        }
        if wide.is_empty() {
            return Ok(());
        }
        if low == 0 {
            wide = self.spread(levels, top, wide, dense, &line.flow)?;
        }
        // What is narrower than this beside a slab is the slant of a column
        // from one layer to the next, or lies right by the part.
        let least = scaled(self.job.settings.flow(self.job.layer_height, false)?.width);
        for layer in low..=top {
            let mut landing: Vec<ExPolygon> = Vec::new();
            for (over, level) in levels.iter().enumerate().take(top + 1).skip(layer + 1) {
                for piece in level.faces() {
                    if over - piece.down > layer {
                        landing.extend(piece.areas.iter().cloned());
                    }
                }
            }
            let body = &mut levels[layer].body.areas;
            let mut kept = if landing.is_empty() {
                Vec::new()
            } else {
                edge_clip::intersection(body, &edge_clip::union_ex(&landing)?)?
            };
            for island in edge_clip::union_ex(body)? {
                let island = std::slice::from_ref(&island);
                let rest = minus(island, &wide)?;
                if edge_clip::intersection(island, &wide)?.is_empty() {
                    kept.extend(rest);
                } else {
                    kept.extend(edge_clip::opening(&rest, least, Join::MITER)?);
                }
            }
            *body = minus(&edge_clip::union_ex(&kept)?, &wide)?;
        }
        levels[top].slab = Piece {
            areas: wide,
            down: top - low,
        };
        levels[top].slab_by = Some(at);
        Ok(())
    }

    /// The body's slab `wide` on the bed, through the layers up to `top`,
    /// spread out for a firmer footing as a first layer is: off the part on
    /// each of these layers and in the gap under it, off what is dense there
    /// and off columns that end lower. (The reference spreads the first
    /// layer and then lays the slab as wide as its top layer, so that
    /// `raft_first_layer_expansion` does nothing for it.)
    fn spread(
        &self,
        levels: &[Level],
        top: usize,
        wide: Vec<ExPolygon>,
        dense: Vec<ExPolygon>,
        flow: &Flow,
    ) -> Result<Vec<ExPolygon>, SupportError> {
        let settings = self.job.settings;
        let spread = scaled(settings.first_layer_expansion).max(0);
        if spread == 0 && !self.spread_out {
            return Ok(wide);
        }
        let mut off = dense;
        off.extend(edge_clip::offset(
            self.job.slices[0],
            scaled(settings.first_layer_gap),
            Join::Square,
        )?);
        off.extend(self.near[1..=top.min(self.near.len() - 1)].concat());
        off.extend(self.gap_over(top)?);
        let mut foot = wide.clone();
        for (layer, level) in levels[..top].iter().enumerate() {
            for island in edge_clip::union_ex(&level.body.areas)? {
                if edge_clip::intersection(std::slice::from_ref(&island), &wide)?.is_empty() {
                    off.push(island);
                } else if layer == 0 && self.spread_out {
                    foot.push(island);
                }
            }
        }
        let off = edge_clip::union_ex(&off)?;
        let foot = edge_clip::union_ex(&foot)?;
        let mut grown = match self.spread_out {
            true => minus(&foot, &off)?,
            false => crate::raft::spread_out(foot, spread, flow, &off)?,
        };
        if let Some(bed) = &self.job.bed {
            grown = edge_clip::intersection(&grown, std::slice::from_ref(bed))?;
        }
        Ok(edge_clip::union_ex(&[wide, grown].concat())?)
    }

    /// Lays what is dense down to the support it stands on, where a slab
    /// that was cut out under it ends further down.
    fn land(&self, levels: &mut [Level]) -> Result<(), SupportError> {
        for top in (1..levels.len()).rev() {
            for contact in [true, false] {
                let level = &levels[top];
                let piece = if contact {
                    &level.contact
                } else {
                    &level.dense
                };
                if piece.areas.is_empty() || level.woven {
                    continue;
                }
                let low = top - piece.down;
                let Some(most) = self.nozzles.reach(Kind::Dense, top, low) else {
                    continue;
                };
                if most >= low {
                    continue;
                }
                let mut lands = None;
                for under in (most.saturating_sub(1)..top).rev() {
                    let own = &levels[under];
                    let mut meets = own.woven;
                    for other in own.faces().into_iter().chain([&own.body, &own.slab]) {
                        meets |= !other.areas.is_empty()
                            && !edge_clip::intersection(&other.areas, &piece.areas)?.is_empty();
                    }
                    if meets {
                        lands = Some(under);
                        break;
                    }
                }
                let Some(to) = lands.map(|under| under + 1).filter(|to| *to < low) else {
                    continue;
                };
                let mut by_part = false;
                for near in &self.near[to..low] {
                    by_part |= !edge_clip::intersection(near, &piece.areas)?.is_empty();
                }
                if by_part {
                    continue;
                }
                let Some(at) = self.dense(level, top, to) else {
                    continue;
                };
                let beside = if contact {
                    &level.dense
                } else {
                    &level.contact
                };
                let height = self.nozzles.height(top, top - beside.down);
                if !beside.areas.is_empty() && !self.nozzles.all[at].lays(height) {
                    continue;
                }
                let level = &mut levels[top];
                let piece = if contact {
                    &mut level.contact
                } else {
                    &mut level.dense
                };
                piece.down = top - to;
                level.dense_by = Some(at);
            }
        }
        Ok(())
    }
}
