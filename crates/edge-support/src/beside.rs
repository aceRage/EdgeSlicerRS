//! What is laid as support beside the supports themselves, on the part's own
//! layers and whether or not there are supports: fins (`fins`), walls under
//! overhangs (`fins::walls`), and fins at the corners of the first layer
//! (`fins::brim`), posts that keep a tall part from swaying (`stabilizers`);
//! and, with supports, tines from those to the part (`anchors`). A port of the end of the reference's
//! `PrintObject::generate_support_material` and of
//! `displace_supports_for_fins` and `emit_fin_slices` (Support/Fins.cpp).
//!
//! It is planned before the supports are made ([`plan`]), as what the walls
//! hold needs no other support and trees grow round them, and laid once
//! they are ([`lay`]). Fins at the corners give way to all of it, and are
//! planned then.

use std::collections::BTreeMap;
use std::f64::consts::{FRAC_PI_2, FRAC_PI_3, FRAC_PI_4};

use edge_clip::Join;
use edge_extrusion::{ExtrusionPath, Flow, Role};
use edge_geom::{ExPolygon, Point2, unscaled};

use crate::anchors::{self, AnchorSettings};
use crate::fins::brim::{self, BrimFinReport};
use crate::fins::walls::{self, WallReport};
use crate::fins::{self, EPSILON, FinReport, Layer, distance, whole};
use crate::groups::Claims;
use crate::nozzles::{Nozzles, tine_line};
use crate::stabilizers::{self, Filling, Shape, StabilizerReport, StabilizerSettings, ribs};
use crate::{Annotations, SupportError, SupportSettings, Supports};

pub(crate) mod bake;

/// What a part is painted with for the things laid beside its supports
/// (`EnforcerBlockerType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// A stabilizer that touches the part here (`STABILIZER`).
    Stabilizer,
    /// A fin here (`SUPPORT_FIN`), or a wall where that looks down.
    Fin,
    /// A tine from the supports to the part (`ANCHOR`).
    Anchor,
}

/// What there is of tines from the supports to the part (`AnchorReport`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AnchorReport {
    /// Those under it, and those beside it.
    pub dots: usize,
    pub beads: usize,
}

/// What came of what is laid beside the supports.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Beside {
    /// Of the fins, where there are to be any.
    pub fins: Option<FinReport>,
    /// Of the walls under overhangs, likewise.
    pub walls: Option<WallReport>,
    /// Of the fins at the corners of the first layer, likewise.
    pub brim_fins: Option<BrimFinReport>,
    /// Of the stabilizers, likewise.
    pub stabilizers: Option<StabilizerReport>,
    /// Of the tines from the supports to the part, likewise.
    pub anchors: Option<AnchorReport>,
}

/// The fins of a part with nothing else about them (`FinStepPlan`).
#[derive(Clone, Debug, Default)]
struct FinsPlanned {
    plan: fins::Plan,
    /// What they keep off on each layer, and what they cover.
    clear: Vec<Vec<ExPolygon>>,
    foot: Vec<Vec<ExPolygon>>,
    /// What planning found, and how many stand.
    found: FinReport,
    free: FinReport,
}

/// What is to stand beside a part, about the part's middle: planned before
/// its supports are made.
#[derive(Clone, Debug, Default)]
pub struct Planned {
    fins: Option<FinsPlanned>,
    walls: Option<walls::Plan>,
    /// The ground trees keep off on each layer, the walls' with a gap and a
    /// line to it.
    way: Vec<Vec<ExPolygon>>,
    /// Where the stabilizers' pillars stand on a raft, which is laid under
    /// them too, and how far the part's first layer is over it, in mm.
    pub(crate) feet: Vec<ExPolygon>,
    gap: f64,
}

impl Planned {
    /// Whether walls hold all that hangs over (`walls_hold_all`).
    pub fn holds_all(&self) -> bool {
        (self.walls.as_ref()).is_some_and(|plan| !plan.walls.is_empty() && plan.report.bare < 1.0)
    }

    /// What of each layer walls hold, about the part's middle.
    fn held(&self) -> &[Vec<ExPolygon>] {
        (self.walls.as_ref()).map_or(&[], |plan| &plan.held)
    }

    /// The same on the plate, where `centre` is the part's middle.
    pub fn held_on_plate(&self, centre: Point2) -> Vec<Vec<ExPolygon>> {
        let back = Point2 {
            x: -centre.x,
            y: -centre.y,
        };
        let moved = |ring| crate::moved(ring, back);
        (self.held().iter())
            .map(|layer| {
                (layer.iter())
                    .map(|area| ExPolygon {
                        contour: moved(&area.contour),
                        holes: area.holes.iter().map(moved).collect(),
                    })
                    .collect()
            })
            .collect()
    }

    /// What walls hold gets no other support (`append_fin_wall_blockers`).
    pub(crate) fn keep_supports_off(&self, annotations: &mut Annotations) {
        let held = self.held();
        if held.iter().all(Vec::is_empty) {
            return;
        }
        let blockers = &mut annotations.blockers;
        blockers.resize(blockers.len().max(held.len()), Vec::new());
        for (blockers, held) in blockers.iter_mut().zip(held) {
            blockers.extend(held.iter().cloned());
        }
    }

    /// What the walls take of layer `index`, for trees to grow round
    /// (`append_fin_wall_obstacles`).
    pub(crate) fn in_the_way(&self, index: usize) -> &[ExPolygon] {
        self.way.get(index).map_or(&[], Vec::as_slice)
    }

    /// The same with what they hold, which is where no branch of an organic
    /// tree may be (TreeModelVolumes.cpp `m_anti_overhang`).
    pub(crate) fn walled(&self, index: usize) -> impl Iterator<Item = &ExPolygon> {
        let held = self.held().get(index).into_iter().flatten();
        held.chain(self.in_the_way(index))
    }
}

/// The part's layers and what of them the things beside its supports go by.
struct Stand<'a> {
    layers: Vec<Layer<'a>>,
    settings: &'a SupportSettings,
    annotations: &'a Annotations,
    /// How wide a line of them is, in mm.
    line_width: f64,
    /// How many layers of a raft there are under the part's.
    under: usize,
    /// How far over the raft the first of the part's is, in mm.
    gap: f64,
}

impl<'a> Stand<'a> {
    fn new(
        slices: &'a [&[ExPolygon]],
        heights: &[f64],
        settings: &'a SupportSettings,
        annotations: &'a Annotations,
    ) -> Result<Self, SupportError> {
        let mut top = 0.0;
        let layers = (slices.iter().zip(heights))
            .map(|(islands, height)| {
                top += height;
                Layer {
                    top,
                    height: *height,
                    islands,
                }
            })
            .collect();
        Ok(Self {
            layers,
            settings,
            annotations,
            line_width: settings
                .flow(*heights.get(1).unwrap_or(&heights[0]), false)?
                .width,
            under: 0,
            gap: 0.0,
        })
    }

    /// How thick and wide a line of a stabilizer is on a layer. On a raft
    /// the first ones start on it and not where the part does, which is the
    /// gap higher so that it comes off: they fill that too, as far as the
    /// nozzle can (`generate_stabilizer_supports`, `raft_gap`,
    /// aceRage/EdgeSlicer#1800).
    fn stabilizer_flow(&self, index: usize) -> Result<Flow, SupportError> {
        let height = self.layers[index].height;
        let first = index == 0 && self.under == 0;
        if index > 0 || self.gap <= EPSILON {
            return Ok(self.settings.flow(height, first)?);
        }
        let filled = (height + self.gap).min(self.settings.nozzle_diameter);
        Ok(self.settings.flow(height.max(filled), false)?)
    }

    fn fin_settings(&self) -> Option<fins::FinSettings> {
        let asked = self.settings.fins.as_ref()?;
        Some(asked.laid_with(self.line_width))
    }

    fn wall_settings(&self) -> Option<walls::WallSettings> {
        let asked = self.settings.walls.as_ref()?;
        Some(asked.laid_with(self.line_width))
    }

    /// The places painted as `mark`, one so often along each.
    fn spots(&self, mark: Mark, spacing: f64) -> Vec<fins::paint::Spot> {
        fins::paint::spots_along(&painted(self.annotations, mark), spacing)
    }
}

/// Plans what is asked for beside the supports of a part on the bed, whose
/// layers are `slices` and as thick as `heights`.
pub(crate) fn plan(
    slices: &[&[ExPolygon]],
    heights: &[f64],
    settings: &SupportSettings,
    annotations: &Annotations,
) -> Result<Planned, SupportError> {
    let mut planned = Planned::default();
    if slices.len() < 2 || !settings.stands_beside() {
        return Ok(planned);
    }
    let stand = Stand::new(slices, heights, settings, annotations)?;
    let layers = &stand.layers;
    let volumes = &annotations.blocking_volumes;
    let blocked = &annotations.painted_blockers;
    let walls = stand.wall_settings();
    if let Some(own) = &stand.fin_settings() {
        let mut found = FinReport::default();
        let spots = stand.spots(Mark::Fin, own.spacing);
        let plan = fins::plan(layers, own, &spots, walls.is_some(), &mut found)?;
        let mut fins = FinsPlanned {
            plan,
            found,
            ..FinsPlanned::default()
        };
        if !fins.plan.fins.is_empty() {
            fins.clear = fins::clearance(layers, own.gap, false)?;
            // With nothing but what is kept off supports in the way: what
            // the supports make room for.
            let (plan, clear, free) = (&fins.plan, &fins.clear, &mut fins.free);
            let slices = fins::slice(layers, own, plan, volumes, blocked, clear, free)?;
            fins.foot = (slices.into_iter())
                .map(|slice| whole([slice.body, slice.tine_areas].concat()))
                .collect::<Result<_, _>>()?;
        }
        planned.fins = Some(fins);
    }
    if let Some(own) = &walls {
        let wall = annotations.wall_width(settings, heights[1])?;
        let reaches = walls::reaches(layers, settings.threshold_angle, || {
            wall - settings.threshold_overlap.resolve(wall)
        });
        // The fins' spots, those on faces that look down.
        let spots = stand.spots(Mark::Fin, own.fin.spacing);
        let fins = planned.fins.as_ref().map_or(&[][..], |fins| &fins.foot);
        let plan = walls::plan(layers, own, &reaches, volumes, blocked, &spots, fins)?;
        let apart = distance(own.fin.gap + own.fin.line_width);
        planned.way = (plan.foot.iter())
            .map(|foot| match foot.is_empty() {
                true => Ok(Vec::new()),
                false => edge_clip::offset_by(foot, apart, Join::MITER),
            })
            .collect::<Result<_, _>>()?;
        planned.walls = Some(plan);
    }
    Ok(planned)
}

/// Plans what stands on the raft beside a part, whose own layers are `slices`
/// and lie `gap` mm over it: where the stabilizers' pillars do, with a margin
/// so that the outermost line of a foot is not laid along the raft's edge
/// (`stabilizer_raft_feet`, aceRage/EdgeSlicer#1800). Ribs never do.
pub(crate) fn plan_on_raft(
    slices: &[&[ExPolygon]],
    heights: &[f64],
    settings: &SupportSettings,
    annotations: &Annotations,
    gap: f64,
) -> Result<Planned, SupportError> {
    let mut planned = Planned {
        gap,
        ..Planned::default()
    };
    let struts = (settings.stabilizers.as_ref()).filter(|own| own.shape != Shape::Rib);
    if let Some(own) = struts
        && slices.len() >= 2
    {
        let stand = Stand::new(slices, heights, settings, annotations)?;
        let own = own.laid_with(stand.line_width);
        let spots = fins::paint::spots_up(&painted(annotations, Mark::Stabilizer), own.spacing);
        let plan = stabilizers::plan(
            &stand.layers,
            &own,
            &spots,
            &mut StabilizerReport::default(),
        );
        let feet: Vec<ExPolygon> = (plan.pillars.iter())
            .map(|pillar| pillar.section(0.0, &own))
            .collect();
        if !feet.is_empty() {
            planned.feet = edge_clip::offset_by(&whole(feet)?, distance(0.5), Join::MITER)?;
        }
    }
    Ok(planned)
}

/// Lays what is `planned` beside the supports in `supports`, whose layers
/// are those of `slices`, `under` empty ones for a raft's first, and cuts
/// them back where it is to stand. `heights` are the layers'.
#[allow(clippy::too_many_arguments)]
pub(crate) fn lay(
    slices: &[&[ExPolygon]],
    heights: &[f64],
    settings: &SupportSettings,
    annotations: &Annotations,
    planned: &Planned,
    layer_height: f64,
    under: usize,
    nozzles: Option<&Nozzles>,
    supports: &mut Supports,
) -> Result<Beside, SupportError> {
    supports.added.resize(slices.len(), Vec::new());
    let mut report = add_ons(
        slices,
        heights,
        settings,
        annotations,
        planned,
        layer_height,
        under > 0,
        supports,
    )?;
    // Struts stand on a raft as on the bed.
    if let Some(own) = (settings.stabilizers.as_ref())
        .filter(|own| under > 0 && own.shape != Shape::Rib && slices.len() >= under + 2)
    {
        let mut stand = Stand::new(&slices[under..], &heights[under..], settings, annotations)?;
        (stand.under, stand.gap) = (under, planned.gap);
        let own = own.laid_with(stand.line_width);
        report.stabilizers = Some(stand.stabilizers(&own, supports)?);
    }
    // After all else, to keep out of its way; on a raft as well, as they
    // stand on supports.
    if let Some(own) = settings.anchors.as_ref().filter(|_| settings.enabled)
        && slices.len() >= under + 2
    {
        let mut stand = Stand::new(&slices[under..], &heights[under..], settings, annotations)?;
        stand.under = under;
        report.anchors = Some(stand.anchors(own, layer_height, nozzles, supports)?);
    }
    Ok(report)
}

/// Those of them that need no supports.
#[allow(clippy::too_many_arguments)]
fn add_ons(
    slices: &[&[ExPolygon]],
    heights: &[f64],
    settings: &SupportSettings,
    annotations: &Annotations,
    planned: &Planned,
    layer_height: f64,
    on_raft: bool,
    supports: &mut Supports,
) -> Result<Beside, SupportError> {
    let mut report = Beside::default();
    // On a raft they would stand on it and not on the bed, and their tines
    // would not be where they are planned: none, and that is said.
    if on_raft {
        report.fins = settings.fins.as_ref().map(|_| FinReport {
            on_raft: true,
            ..FinReport::default()
        });
        report.walls = settings.walls.as_ref().map(|_| WallReport {
            on_raft: true,
            ..WallReport::default()
        });
        report.brim_fins = settings.brim_fins.as_ref().map(|_| BrimFinReport {
            on_raft: true,
            ..BrimFinReport::default()
        });
        let ribs = (settings.stabilizers.as_ref()).filter(|own| own.shape == Shape::Rib);
        report.stabilizers = ribs.map(|_| StabilizerReport {
            on_raft: true,
            ribs: true,
            ..StabilizerReport::default()
        });
        return Ok(report);
    }
    if slices.is_empty() || !settings.stands_beside() {
        return Ok(report);
    }
    let stand = Stand::new(slices, heights, settings, annotations)?;
    let cut = stand.make_room(planned, layer_height, supports)?;
    // Before the fins, which keep out of their way.
    if let Some(own) = &settings.stabilizers {
        let own = own.laid_with(stand.line_width);
        report.stabilizers = Some(stand.stabilizers(&own, supports)?);
    }
    if let (Some(own), Some(fins)) = (&stand.fin_settings(), &planned.fins) {
        report.fins = Some(stand.fins(own, fins, supports)?);
    }
    if let (Some(own), Some(plan)) = (&stand.wall_settings(), &planned.walls) {
        let walls = stand.walls(own, plan, supports)?;
        report.walls = Some(WallReport {
            floating: cut.floating,
            floating_from: cut.floating_from,
            ..walls
        });
    }
    if let Some(own) = &settings.brim_fins {
        let own = own.laid_with(stand.line_width);
        report.brim_fins = Some(stand.brim_fins(&own, supports)?);
    }
    Ok(report)
}

/// What cutting supports back left of trees with nothing under it any more,
/// and the height of the lowest (`FinDisplaceReport`).
#[derive(Default)]
struct Cut {
    floating: usize,
    floating_from: Option<f64>,
}

/// What is to be laid of something upright on a layer: a body to be filled
/// with rings, lines, and what those cover.
#[derive(Default)]
struct Laid {
    body: Vec<ExPolygon>,
    lines: Vec<Vec<Point2>>,
    covers: Vec<ExPolygon>,
}

impl From<fins::Slice> for Laid {
    fn from(slice: fins::Slice) -> Self {
        Self {
            body: slice.body,
            lines: slice.tines.iter().map(|tine| tine.to_vec()).collect(),
            covers: slice.tine_areas,
        }
    }
}

impl From<walls::Slice> for Laid {
    fn from(slice: walls::Slice) -> Self {
        let mut lines = slice.tips;
        lines.extend(slice.tines.iter().map(|tine| tine.to_vec()));
        Self {
            body: slice.body,
            lines,
            covers: [slice.tip_areas, slice.tine_areas].concat(),
        }
    }
}

/// The places painted as `mark`, each part's patches by themselves.
fn painted(annotations: &Annotations, mark: Mark) -> Vec<Vec<fins::paint::Painted>> {
    (annotations.painted.iter())
        .filter(|(as_what, _)| *as_what == mark)
        .flat_map(|(_, triangles)| fins::paint::patches(triangles))
        .collect()
}

impl Stand<'_> {
    /// Lays the stabilizers, out of the way of the supports
    /// (`generate_stabilizer_supports`).
    fn stabilizers(
        &self,
        settings: &StabilizerSettings,
        supports: &mut Supports,
    ) -> Result<StabilizerReport, SupportError> {
        let mut report = StabilizerReport::default();
        let patches = painted(self.annotations, Mark::Stabilizer);
        let spots = fins::paint::spots_up(&patches, settings.spacing);
        if settings.shape == Shape::Rib {
            let ribs = ribs::plan(&self.layers, settings, &spots, &mut report)?;
            if !ribs.is_empty() {
                let covered = self.covered(supports)?;
                let slices = ribs::slice(&self.layers, settings, &ribs, &covered, &mut report)?;
                report.beyond = self.beyond(slices.iter().flat_map(|slice| &slice.body));
                self.emit(slices, supports)?;
            }
            return Ok(report);
        }
        let plan = stabilizers::plan(&self.layers, settings, &spots, &mut report);
        if plan.struts.is_empty() {
            return Ok(report);
        }
        let mut slices = stabilizers::slice(&self.layers, settings, &plan)?;
        let nominal = self.settings.flow(self.layers[1].height, false)?;
        let sparse = stabilizers::sparse(&slices, settings, nominal.width, nominal.spacing)?;
        // Lines of infill lie about the middle of all there is.
        let middle = bounds(slices.iter().flatten()).map(|(low, high)| Point2 {
            x: (low.x + high.x) / 2,
            y: (low.y + high.y) / 2,
        });
        let middle = middle.unwrap_or_default();
        // Nothing is laid twice where a support is. The reference looks at
        // the lines of the layer of the same height alone, and at none of the
        // older trees'.
        let covered = self.covered(supports)?;
        for (index, (slice, covered)) in slices.iter_mut().zip(&covered).enumerate() {
            if slice.is_empty() || covered.is_empty() {
                continue;
            }
            let line = self.stabilizer_flow(index)?.width;
            let mut left = Vec::new();
            for island in std::mem::take(slice) {
                let own = std::slice::from_ref(&island);
                if edge_clip::intersection(own, covered)?.is_empty() {
                    left.push(island);
                    continue;
                }
                // Nor are strips beside a support that are thinner than a
                // line, round which the reference goes.
                for rest in edge_clip::difference(own, covered)? {
                    let within = [rest];
                    if !edge_clip::offset_by(&within, -distance(0.5 * line), Join::MITER)?
                        .is_empty()
                    {
                        left.extend(within);
                    }
                }
            }
            *slice = left;
        }
        for (index, slice) in slices.into_iter().enumerate() {
            let flow = self.stabilizer_flow(index)?;
            let at = self.under + index;
            let mut covers = Vec::new();
            for island in slice {
                // A speck.
                if island.area_mm2() < 0.2 * 0.2 {
                    continue;
                }
                let lines = &mut supports.added[at];
                let ring = |points: Vec<Point2>| ExtrusionPath {
                    points,
                    role: Role::Support,
                    flow,
                    in_turn: false,
                    part: ExtrusionPath::ROUND,
                };
                let filled =
                    self.filled(&island, &sparse[index], settings, &flow, index, middle)?;
                if let Some((rings, filling)) = filled {
                    lines.extend(rings.into_iter().map(ring));
                    lines.extend(filling);
                } else {
                    let mut rings = rings(&island, &flow)?;
                    // The very tip is thinner than a line, and is what
                    // touches the part: its outline is laid.
                    if rings.is_empty() {
                        rings = island.rings().map(closed).collect();
                    }
                    lines.extend(rings.into_iter().map(ring));
                }
                covers.push(island);
            }
            if !covers.is_empty() {
                let islands = &mut supports.islands[index];
                covers.append(islands);
                *islands = whole(covers)?;
            }
        }
        Ok(report)
    }

    /// Walls round `island` with infill in what of `sparse` is within them,
    /// and rings in the rest; none where none of it is.
    #[allow(clippy::type_complexity)]
    fn filled(
        &self,
        island: &ExPolygon,
        sparse: &[ExPolygon],
        settings: &StabilizerSettings,
        flow: &Flow,
        index: usize,
        middle: Point2,
    ) -> Result<Option<(Vec<Vec<Point2>>, Vec<ExtrusionPath>)>, SupportError> {
        if sparse.is_empty() {
            return Ok(None);
        }
        let own = std::slice::from_ref(island);
        let half = f64::from(0.5 * flow.scaled_width() as f32);
        let apart = f64::from(flow.scaled_spacing() as f32);
        let walls = 2.0 * half + (settings.walls - 1) as f64 * apart;
        let inside = edge_clip::offset_by(own, -walls, Join::MITER)?;
        let mut sparse = edge_clip::intersection(&inside, sparse)?;
        sparse.retain(|piece| piece.area_mm2() >= 4.0 * flow.spacing * flow.spacing);
        if sparse.is_empty() {
            return Ok(None);
        }
        let mut found = rings_within(own, flow, settings.walls)?;
        found.extend(rings_within(
            &edge_clip::difference(&inside, &sparse)?,
            flow,
            usize::MAX,
        )?);
        let line = |points: Vec<Point2>| ExtrusionPath {
            points,
            role: Role::Support,
            flow: *flow,
            in_turn: false,
            part: 0,
        };
        let by = |[x, y]: [i64; 2]| move |at: &mut Point2| (at.x, at.y) = (at.x + x, at.y + y);
        let mut lines = Vec::new();
        for area in &sparse {
            let (density, turn) = (settings.density, FRAC_PI_4);
            let laid = match settings.filling {
                // Across one another on every other layer.
                Filling::Lines => {
                    let angle = if index % 2 == 1 {
                        turn + FRAC_PI_2
                    } else {
                        turn
                    };
                    let through = Some(middle);
                    edge_infill::swept_lines(area, flow.spacing, density, angle, through)?
                }
                Filling::Grid => {
                    let mut about = area.clone();
                    let rings = std::iter::once(&mut about.contour).chain(&mut about.holes);
                    (rings.flat_map(|ring| &mut ring.points)).for_each(by([-middle.x, -middle.y]));
                    let grid = edge_infill::DensePattern::Grid;
                    let mut laid = edge_infill::support_pattern(&about, flow, density, turn, grid)?;
                    laid.iter_mut().flatten().for_each(by([middle.x, middle.y]));
                    laid
                }
                Filling::Honeycomb => {
                    let angle = turn + (index % 3) as f64 * FRAC_PI_3;
                    edge_infill::support_cells(area, flow.spacing, density, angle)?
                }
                Filling::Gyroid => {
                    edge_infill::support_waves(area, flow, density, self.layers[index].top)?
                }
            };
            lines.extend(laid.into_iter().map(line));
        }
        Ok(Some((found, lines)))
    }

    /// Lays the fins planned, out of the way of all that is laid already
    /// (`generate_support_fins`).
    fn fins(
        &self,
        settings: &fins::FinSettings,
        planned: &FinsPlanned,
        supports: &mut Supports,
    ) -> Result<FinReport, SupportError> {
        let mut report = planned.found.clone();
        if planned.plan.fins.is_empty() {
            return Ok(report);
        }
        let slices = fins::slice(
            &self.layers,
            settings,
            &planned.plan,
            &self.obstacles(self.covered(supports)?)?,
            &self.annotations.painted_blockers,
            &planned.clear,
            &mut report,
        )?;
        let free = &planned.free;
        report.fins_lost = free.standing.saturating_sub(report.standing);
        report.tines_lost = free.tines.saturating_sub(report.tines);
        report.beyond = self.beyond(slices.iter().flat_map(|slice| &slice.body));
        self.emit(slices, supports)?;
        Ok(report)
    }

    /// Lays the walls planned, out of the way of all that is laid already
    /// (`generate_fin_wall_supports`).
    fn walls(
        &self,
        settings: &walls::WallSettings,
        plan: &walls::Plan,
        supports: &mut Supports,
    ) -> Result<WallReport, SupportError> {
        let mut report = plan.report.clone();
        if plan.walls.is_empty() {
            return Ok(report);
        }
        let covered = self.covered(supports)?;
        // With nothing laid they stand as they are planned.
        let slices = if covered.iter().all(Vec::is_empty) {
            plan.slices.clone()
        } else {
            let mut live = WallReport::default();
            let slices = walls::slice(
                &self.layers,
                settings,
                plan,
                &self.obstacles(covered)?,
                &self.annotations.painted_blockers,
                &mut live,
            )?;
            // Beside what the fins took of them already.
            report.walls_lost += report.standing.saturating_sub(live.standing);
            report.tines_lost += report.tines.saturating_sub(live.tines);
            report.standing = live.standing;
            report.on_part = live.on_part;
            report.tines = live.tines;
            report.windows = live.windows;
            slices
        };
        report.beyond = self.beyond(slices.iter().flat_map(|slice| &slice.body));
        self.emit(slices, supports)?;
        Ok(report)
    }

    /// Lays fins at the corners of the first layer, out of the way of all
    /// that is laid already and of what is kept off supports
    /// (`generate_brim_fins`).
    fn brim_fins(
        &self,
        settings: &brim::BrimFinSettings,
        supports: &mut Supports,
    ) -> Result<BrimFinReport, SupportError> {
        let mut report = BrimFinReport::default();
        let ground = self.layers[0].islands;
        let sites = brim::plan(ground, settings, &self.annotations.ears);
        if sites.is_empty() {
            return Ok(report);
        }
        let mut taken = self.obstacles(self.covered(supports)?)?;
        for (areas, painted) in taken.iter_mut().zip(&self.annotations.painted_blockers) {
            areas.extend(painted.iter().cloned());
        }
        let slices = brim::slice(&self.layers, settings, &sites, &taken, &mut report)?;
        if let Some(first) = slices.first() {
            report.foot = whole([&first.body[..], &first.tine_areas].concat())?;
            report.beyond = past(ground, &report.foot);
        }
        self.emit(slices, supports)?;
        Ok(report)
    }

    /// Lays tines from the supports to the part, out of the way of all that
    /// is laid already (`generate_support_anchors`).
    fn anchors(
        &self,
        settings: &AnchorSettings,
        layer_height: f64,
        nozzles: Option<&Nozzles>,
        supports: &mut Supports,
    ) -> Result<AnchorReport, SupportError> {
        let line = |layer: usize, filament: usize| {
            tine_line(
                nozzles,
                layer,
                self.layers[layer].height,
                filament,
                self.settings,
            )
        };
        let lines = (0..self.layers.len())
            .map(|layer| Ok(line(layer, 0)?.flow))
            .collect::<Result<Vec<_>, SupportError>>()?;
        let tines = anchors::plan(
            &anchors::Part {
                layers: &self.layers,
                covered: &self.covered(supports)?,
                lines: &lines,
                beside: self.settings.xy_distance,
                under: self.settings.top_z_distance,
                lifted: self.annotations.lifted,
                painted: &painted(self.annotations, Mark::Anchor),
            },
            settings,
        )?;
        let groups = &self.annotations.groups;
        let claims = match groups.len() > 1 && !tines.is_empty() {
            true => Some(Claims::new(groups, layer_height, self.under)?),
            false => None,
        };
        let filament = |tine: &anchors::Tine| {
            (claims.as_ref()).map_or(0, |claims| {
                claims.filament_at(tine.at, self.under + tine.layer)
            })
        };
        // By layer and filament: tines that run into one another are one.
        let mut slabs: BTreeMap<(usize, usize), Vec<ExPolygon>> = BTreeMap::new();
        let mut beads: BTreeMap<(usize, usize), Vec<[Point2; 2]>> = BTreeMap::new();
        for tine in &tines {
            let filament = filament(tine);
            for (layer, slab) in &tine.slabs {
                let own = slabs.entry((*layer, filament)).or_default();
                own.extend(slab.iter().cloned());
            }
            if !tine.beads.is_empty() {
                let own = (tine.layer, filament);
                beads.entry(own).or_default().extend(&tine.beads);
                slabs.entry(own).or_default();
            }
        }
        for ((layer, filament), area) in slabs {
            let beads = beads.remove(&(layer, filament)).unwrap_or_default();
            let own = line(layer, filament)?;
            let area = whole(area)?;
            let mut lines: Vec<ExtrusionPath> = (anchors::dots(&area, &own.flow)?.into_iter())
                .map(|dot| (dot.points, dot.flow, dot.round))
                .chain(beads.iter().map(|bead| (bead.to_vec(), own.flow, false)))
                .map(|(points, flow, round)| ExtrusionPath {
                    points,
                    role: Role::SupportInterface,
                    flow,
                    in_turn: false,
                    part: filament as u32 | if round { ExtrusionPath::ROUND } else { 0 },
                })
                .collect();
            if lines.is_empty() {
                continue;
            }
            own.ask(&mut lines);
            let at = self.under + layer;
            supports.lines[at].extend(lines);
            let islands = &mut supports.islands[at];
            islands.extend(area);
            islands.extend((beads.into_iter()).map(|bead| anchors::footprint(bead, &own.flow)));
            *islands = whole(std::mem::take(islands))?;
        }
        let beads = tines.iter().filter(|tine| !tine.beads.is_empty()).count();
        Ok(AnchorReport {
            dots: tines.len() - beads,
            beads,
        })
    }

    /// What is `covered` on each layer, with what is kept off supports.
    fn obstacles(
        &self,
        mut covered: Vec<Vec<ExPolygon>>,
    ) -> Result<Vec<Vec<ExPolygon>>, SupportError> {
        for (areas, volumes) in covered.iter_mut().zip(&self.annotations.blocking_volumes) {
            if !volumes.is_empty() {
                areas.extend(volumes.iter().cloned());
                *areas = whole(std::mem::take(areas))?;
            }
        }
        Ok(covered)
    }

    /// How far `regions` reach past the part's own bounds, in mm.
    fn beyond<'b>(&self, regions: impl Iterator<Item = &'b ExPolygon>) -> f64 {
        past(
            (self.layers.iter()).flat_map(|layer| layer.islands),
            regions,
        )
    }

    /// From where to where what is laid on layer `index` reaches: down from
    /// the layer's top by its height, or by that of a line laid for several
    /// layers at once (`support_layer_bottom`).
    fn reach(&self, index: usize, supports: &Supports) -> (f64, f64) {
        let layer = &self.layers[index];
        let at = self.under + index;
        let height = (supports.lines[at].iter().chain(&supports.added[at]))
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
                let beside = (reach.iter().enumerate())
                    .filter(|(_, (from, to))| *to > bottom + EPSILON && *from < layer.top - EPSILON)
                    .flat_map(|(index, _)| {
                        let at = self.under + index;
                        let dense = supports.dense.get(at).into_iter().flatten();
                        supports.islands[at].iter().chain(dense).cloned()
                    });
                whole(beside.collect())
            })
            .collect()
    }

    /// Cuts the supports back from what is to stand in their place, by a gap
    /// and a line: their lines and what they cover, on every layer that lies
    /// beside it. Under what walls hold as well, down through the gap and
    /// the dense layers there would be: the supports next to it, made a
    /// little wider than what they hold, would reach under it
    /// (`displace_supports_for_fins`).
    fn make_room(
        &self,
        planned: &Planned,
        layer_height: f64,
        supports: &mut Supports,
    ) -> Result<Cut, SupportError> {
        let mut report = Cut::default();
        let of_fins = planned.fins.as_ref().map_or(&[][..], |fins| &fins.foot);
        let of_walls = planned.walls.as_ref().map_or(&[][..], |plan| &plan.foot);
        let own = (self.fin_settings()).or_else(|| Some(self.wall_settings()?.fin));
        let all = of_fins.iter().chain(of_walls);
        let (Some(own), false) = (own, all.clone().all(Vec::is_empty)) else {
            return Ok(report);
        };
        let feet = |index: usize| {
            [of_fins, of_walls]
                .into_iter()
                .filter_map(move |foot| foot.get(index))
                .flatten()
                .cloned()
        };
        let apart = distance(own.gap + own.line_width);
        let deep = self.settings.top_z_distance
            + (self.settings.interface_top_layers + 2) as f64 * layer_height;
        // Of trees, what of a layer stood on the one under it before and
        // does not after.
        let track = planned.walls.is_some() && self.settings.style.is_tree();
        let mut under: Option<[Vec<ExPolygon>; 2]> = None;
        for index in 0..self.layers.len() {
            if supports.lines[index].is_empty() && supports.islands[index].is_empty() {
                continue;
            }
            let (bottom, top) = self.reach(index, supports);
            let beside: Vec<ExPolygon> = (self.layers.iter().enumerate())
                .filter(|(_, layer)| {
                    layer.top > bottom + EPSILON && layer.top - layer.height < top - EPSILON
                })
                .flat_map(|(at, _)| feet(at))
                .collect();
            let mut mask = match beside.is_empty() {
                true => beside,
                false => edge_clip::offset_by(&edge_clip::union_ex(&beside)?, apart, Join::MITER)?,
            };
            let held = (self.layers.iter().zip(planned.held()))
                .filter(|(layer, _)| {
                    let bottom = layer.top - layer.height;
                    top <= bottom + EPSILON && top >= bottom - deep - EPSILON
                })
                .flat_map(|(_, held)| held.iter().cloned());
            mask.extend(held);
            let before = under.take();
            let mut was = Vec::new();
            let mut cut = false;
            if !mask.is_empty() {
                let mask = edge_clip::union_ex(&mask)?;
                if track {
                    was.clone_from(&supports.islands[index]);
                }
                let lines = std::mem::take(&mut supports.lines[index]);
                (supports.lines[index], cut) = cut_lines(lines, &mask, own.line_width)?;
                let islands = &mut supports.islands[index];
                if !islands.is_empty() && !edge_clip::intersection(islands, &mask)?.is_empty() {
                    *islands = edge_clip::difference(islands, &mask)?;
                }
                if let Some(dense) = supports.dense.get_mut(index)
                    && !dense.is_empty()
                {
                    *dense = edge_clip::difference(dense, &mask)?;
                }
            }
            let islands = &supports.islands[index];
            if let Some([was, is]) = &before {
                for island in islands.chunks(1) {
                    if !edge_clip::intersection(island, was)?.is_empty()
                        && edge_clip::intersection(island, is)?.is_empty()
                    {
                        report.floating += 1;
                        report.floating_from.get_or_insert(top);
                    }
                }
            }
            under = (track && cut).then(|| [was, islands.clone()]);
        }
        Ok(report)
    }

    /// Lays `slices`: walls as rings, from the outside in, for one a few
    /// lines thick is all wall, and tips and tines as one line each
    /// (`emit_fin_slices`).
    fn emit(
        &self,
        slices: Vec<impl Into<Laid>>,
        supports: &mut Supports,
    ) -> Result<(), SupportError> {
        for (index, slice) in slices.into_iter().enumerate() {
            let slice: Laid = slice.into();
            if slice.body.is_empty() && slice.lines.is_empty() {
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
            lines.extend((slice.lines.into_iter()).map(|points| line(points, 0)));
            covers.extend(slice.covers);
            if !covers.is_empty() {
                // One with what they touch. The reference lists each by
                // itself (Fins.cpp `emit_fin_slices`), and so pulls back on
                // the way from a web to the wedge it is laid onto, though
                // it never leaves the support.
                let islands = &mut supports.islands[index];
                covers.append(islands);
                *islands = whole(covers)?;
            }
        }
        Ok(())
    }
}

/// A ring as a line that ends where it begins.
fn closed(ring: &edge_geom::Polygon) -> Vec<Point2> {
    let mut points = ring.points.clone();
    points.extend(ring.points.first());
    points
}

/// `island` filled with rings, from the outside in, each closed.
pub(crate) fn rings(island: &ExPolygon, flow: &Flow) -> Result<Vec<Vec<Point2>>, SupportError> {
    rings_within(std::slice::from_ref(island), flow, usize::MAX)
}

/// The same of `regions`, `most` rings of them.
fn rings_within(
    regions: &[ExPolygon],
    flow: &Flow,
    most: usize,
) -> Result<Vec<Vec<Point2>>, SupportError> {
    let half = f64::from(0.5 * flow.scaled_width() as f32);
    let apart = f64::from(flow.scaled_spacing() as f32);
    let mut found = Vec::new();
    let mut ring = edge_clip::offset_by(regions, -half, Join::MITER)?;
    for _ in 0..most {
        if ring.is_empty() {
            break;
        }
        found.extend(ring.iter().flat_map(ExPolygon::rings).map(closed));
        ring = edge_clip::offset_by(&ring, -apart, Join::MITER)?;
    }
    Ok(found)
}

/// How far `regions` reach past the bounds of `part`, in mm.
fn past<'a, 'b>(
    part: impl IntoIterator<Item = &'a ExPolygon>,
    regions: impl IntoIterator<Item = &'b ExPolygon>,
) -> f64 {
    let (part, regions) = (bounds(part.into_iter()), bounds(regions.into_iter()));
    let (Some((low, high)), Some((from, to))) = (part, regions) else {
        return 0.0;
    };
    let most = [low.x - from.x, low.y - from.y, to.x - high.x, to.y - high.y];
    unscaled(most.into_iter().fold(0, i64::max))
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

/// What is left of `lines` outside `mask`, and whether any is cut: one that
/// does not come near it stays as it is, of another the pieces that are no
/// shorter than `least` mm (`fin_cut_entities`).
fn cut_lines(
    lines: Vec<ExtrusionPath>,
    mask: &[ExPolygon],
    least: f64,
) -> Result<(Vec<ExtrusionPath>, bool), SupportError> {
    let mut kept: Vec<ExtrusionPath> = Vec::with_capacity(lines.len());
    let mut cut = false;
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
        cut = true;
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
    Ok((kept, cut))
}
