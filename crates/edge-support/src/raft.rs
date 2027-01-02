//! Rafts: layers printed under a part for it to stand on, a wide and
//! solid first layer, an open base, and dense layers the part comes off
//! (`raft_layers`). A port of the reference's: the heights from Slicing.cpp
//! `SlicingParameters::create_from_config`, what each layer covers from
//! SupportCommon.cpp `generate_raft_base`, and its lines from
//! `generate_support_toolpaths` there, with the angles of
//! SupportParameters.hpp.
//!
//! The part is lifted by the raft and by the gap over it. Where supports
//! stand beside the part on the same raft, their columns stand on it and
//! are drawn through its upper layers, and a tree's trunks go through it
//! to the bed.

use edge_clip::Join;
use edge_extrusion::{ExtrusionPath, Flow, Role};
use edge_geom::{ExPolygon, scaled};

use crate::dense::{Has, numbered};
use crate::nozzles::{Kind, Nozzles, raft_line};
use crate::outline::Outline;
use crate::settings::Style;
use crate::tree::paths::{loops, walls};
use crate::{Laid, SupportError, SupportSettings, fill};

/// How far a raft's dense layers reach past its contact layer, in mm, on
/// a raft of more than one layer (`inflate_factor_fine`).
const FINE: f64 = 0.5;
/// libslic3r's `EPSILON`, in mm and scaled units.
const EPSILON: f64 = 1e-4;
const SCALED_EPSILON: i64 = 100;

/// The layers under a part that stands on a raft.
#[derive(Clone, Debug, PartialEq)]
pub struct Raft {
    /// The height of each layer of the raft from the bed up, in mm; the
    /// last is the contact layer, which the part stands over.
    pub layers: Vec<f64>,
    /// The heights of the layers between the contact layer and the part.
    /// Nothing but supports standing beside the part is printed on them.
    pub gap: Vec<f64>,
    /// How many of `layers`, from the bed, are its base; the rest are
    /// dense. None for a raft of one layer.
    pub(crate) base: usize,
}

impl Raft {
    /// The raft `settings` ask for under a part with layers of
    /// `layer_height`, on a plate whose first layer is `first_layer_height`
    /// thick; no layer in the gap is thicker than `max_layer_height`. None
    /// where none is asked for.
    pub fn plan(
        settings: &SupportSettings,
        layer_height: f64,
        first_layer_height: f64,
        max_layer_height: f64,
        highest: f64,
    ) -> Option<Self> {
        if settings.raft_layers == 0 {
            return None;
        }
        // "Use as large as possible layer height for the intermediate raft
        // layers."
        let thick = layer_height.max((0.75 * settings.nozzle_diameter).min(highest));
        let mut layers = vec![thick; settings.raft_layers];
        layers[0] = first_layer_height;
        // No gap where the supports leave none, or the raft is to have none.
        let gap = if settings.raft_contact_distance <= 0.0 || settings.top_z_distance == 0.0 {
            0.0
        } else if settings.independent_layer_height {
            settings.raft_contact_distance
        } else {
            (settings.raft_contact_distance / layer_height + EPSILON).round() * layer_height
        };
        // TreeSupportCommon.hpp: "Layers between the raft contacts and
        // bottom of the object". Its normal supports have one thicker
        // layer from the last dense layer of the raft to the part instead,
        // up to 0.5 mm of it, more than a 0.4 mm nozzle lays; here theirs
        // stop on the contact layer and the gap's like the trees'.
        let gap = if gap > EPSILON {
            let count = ((gap - EPSILON) / max_layer_height.max(EPSILON))
                .ceil()
                .max(1.0);
            vec![gap / count; count as usize]
        } else {
            Vec::new()
        };
        Some(Self {
            base: settings.raft_layers - settings.raft_layers.div_ceil(2),
            layers,
            gap,
        })
    }

    /// How many layers there are under the part, those in the gap with them.
    pub fn count(&self) -> usize {
        self.layers.len() + self.gap.len()
    }

    /// How many of its layers are its base.
    pub(crate) fn base_layers(&self) -> usize {
        self.base
    }

    /// The height of each of them, from the bed up.
    pub fn heights(&self) -> impl Iterator<Item = f64> + '_ {
        self.layers.iter().chain(&self.gap).copied()
    }

    /// The top of each of them, in mm over the bed.
    pub fn tops(&self) -> Vec<f64> {
        let mut top = 0.0;
        self.heights()
            .map(|height| {
                top += height;
                top
            })
            .collect()
    }

    /// Where the part's bottom comes to be, in mm over the bed
    /// (`object_print_z_min`).
    pub fn top(&self) -> f64 {
        self.heights().sum()
    }

    /// The direction of the lines of its `turn`th dense layer, in degrees.
    /// Each dense layer is turned a quarter from the one below, slanted so
    /// that the part's first layer crosses the contact layer's
    /// (`raft_interface_angle`).
    pub(crate) fn dense_angle(&self, turn: usize, angle: f64) -> f64 {
        let dense = self.layers.len() - self.base;
        let straight = if self.base > 1 {
            angle + 90.0 + if dense.is_multiple_of(2) { 90.0 } else { 0.0 }
        } else if self.layers.len() > 1 {
            angle + 180.0
        } else {
            angle + 90.0
        };
        straight + if turn.is_multiple_of(2) { 45.0 } else { -45.0 }
    }

    /// What layer `index` counts as among the dense layers, `also` where
    /// supports have dense ones of their own.
    pub(crate) fn has(&self, index: usize, also: &[bool]) -> Has {
        let also = also.get(index).copied().unwrap_or_default();
        if also || (self.base..self.layers.len() - 1).contains(&index) {
            Has::Dense
        } else if index < self.base {
            Has::Body
        } else {
            Has::Contact
        }
    }

    /// `interface_id` of its layers, by which their dense lines turn: the
    /// dense layers counted from the lowest, but a contact layer comes after
    /// the layer under it even where that is the first layer. A tree's dense
    /// layers beside the contact count too, those in the raft's base
    /// although nothing of them is laid there.
    pub(crate) fn turns(&self, also: &[bool]) -> Vec<usize> {
        numbered((0..self.layers.len()).map(|index| self.has(index, also)))
    }
}

/// What of a part's supports reaches down into its raft.
#[derive(Default)]
pub(crate) struct Reaching {
    /// Contacts that would lie in the raft: made part of its contact layer.
    pub contacts: Vec<ExPolygon>,
    /// Dense layers of supports that would lie in it.
    pub dense: Vec<ExPolygon>,
    /// Where stabilizers stand on it beside the part.
    pub feet: Vec<ExPolygon>,
    /// What is dense on the contact layer beside the contact.
    pub beside: Vec<ExPolygon>,
    /// On which of the raft's layers they have dense ones.
    pub dense_on: Vec<bool>,
    /// What stands on each layer of the raft or goes through it.
    pub bodies: Vec<Vec<ExPolygon>>,
    /// Whether those are a tree's branches, drawn as walls down to the
    /// bed, and not the columns of normal supports.
    pub trees: bool,
    /// What the supports cover on every layer, those over the raft too.
    pub islands: Vec<Vec<ExPolygon>>,
    /// Likewise with the dense layers, where `islands` is without them.
    pub covers: Vec<Vec<ExPolygon>>,
    /// The overhangs the supports were made for.
    pub made_for: Vec<Vec<ExPolygon>>,
}

/// The lines of the raft under a part whose first layer is `stands` and
/// whose layers are `layer_height` thick, with what reaches into it of its
/// supports, `above` what of them lies on it; the part's middle at the
/// origin. And what is covered on the
/// contact layer, the raft's last ([`crate::Supports::islands`]).
pub(crate) fn lay(
    raft: &Raft,
    stands: &[ExPolygon],
    reaching: &Reaching,
    above: &[ExPolygon],
    layer_height: f64,
    settings: &SupportSettings,
    nozzles: Option<&Nozzles>,
) -> Result<(Vec<Vec<ExtrusionPath>>, Vec<ExPolygon>), SupportError> {
    // Nothing is planned for a raft.
    let nozzles = nozzles.filter(|nozzles| !nozzles.planned_only);
    if matches!(settings.style, Style::OlderTree(_)) {
        // The reference shelters no move on their raft: `needs_retraction`
        // asks a tree's `base_areas`, and a raft has none.
        let lines = crate::tree::older::raft::lay(raft, stands, reaching, settings, nozzles)?;
        return Ok((lines, Vec::new()));
    }
    let union = |a: &[ExPolygon], b: &[ExPolygon]| edge_clip::union_ex(&[a, b].concat());
    let count = raft.layers.len();
    let turns = raft.turns(&reaching.dense_on);
    let body = |index: usize| reaching.bodies.get(index).map_or(&[][..], Vec::as_slice);
    let expansion = settings.raft_expansion.max(0.0);
    let mut contact = edge_clip::offset(stands, scaled(expansion), Join::MITER)?;
    // Lines keep the pitch of the supports' over the raft whatever the
    // raft's layers are thick, so that they lie over one another.
    let nominal = settings.flow(layer_height, false)?;
    let (open, close) = (
        nominal.spacing + settings.base_spacing,
        nominal.spacing + settings.top_gap(),
    );
    if settings.style == Style::Normal {
        // Squared off to the grid their columns stand on, or snug, as every
        // contact of normal supports is (SupportMaterial.cpp
        // `fill_contact_layer`).
        contact = Outline::new(settings, &nominal)
            .even(&contact, &[], true)?
            .laid;
    }
    contact = union(&contact, &reaching.contacts)?;
    if !reaching.feet.is_empty() {
        // Not where a column of the supports is laid at that height
        // (`generate_raft_base`).
        let laid = [body(count - 1), &reaching.dense, &reaching.beside].concat();
        contact = union(&contact, &edge_clip::difference(&reaching.feet, &laid)?)?;
    }
    let fine = scaled(if count > 1 { FINE } else { EPSILON });
    let dense = edge_clip::offset(&union(&contact, &reaching.dense)?, fine, Join::Square)?;
    let spread = (scaled(settings.first_layer_expansion) - fine).max(0);
    let line = |kind: Kind, height: f64, first_layer: bool| {
        raft_line(nozzles, kind, height, first_layer, settings)
    };
    let first_line = line(Kind::Body, raft.layers[0], true)?;
    let first_flow = first_line.flow;
    let angle = settings.angle;
    let first_spacing = first_flow.spacing / settings.first_layer_density.clamp(0.1, 1.0);
    let mut out = vec![Vec::new(); count];

    if count == 1 {
        // The contact layer is the first layer, and supports beside the
        // part spread out round it as they do without a raft.
        let top_line = line(Kind::Dense, raft.layers[0], false)?;
        let flow = top_line.flow;
        let mut columns = body(0).to_vec();
        if !columns.is_empty() {
            // What of them is within the contact layer's own outline is none.
            columns = edge_clip::difference(&columns, &contact)?;
            let trimming =
                edge_clip::offset(stands, scaled(settings.first_layer_gap), Join::Square)?;
            columns = spread_out(columns, spread, &first_flow, &trimming)?;
            columns = edge_clip::difference(&columns, &dense)?;
            sheathed(
                &columns,
                (first_spacing, angle + 90.0),
                &first_flow,
                Laid::Swept,
                true,
                &mut out[0],
            )?;
            first_line.ask(&mut out[0]);
        }
        let from = out[0].len();
        let top = union(&contact, &reaching.beside)?;
        // Its lines are apart as a layer's as thick as the part's.
        let close = match nozzles {
            Some(_) => flow.spacing + settings.top_gap(),
            None => close,
        };
        let angle = raft.dense_angle(turns[0], angle);
        contact_layer(&contact, settings, close, angle, &flow, &mut out[0])?;
        beside_contact(
            &reaching.beside,
            settings,
            close,
            turns[0],
            &flow,
            &mut out[0],
        )?;
        let nominal = settings.flow(raft.layers[0], false)?;
        crate::dense::iron(&top, above, settings, 0, &nominal, &mut out[0])?;
        top_line.ask(&mut out[0][from..]);
        return Ok((out, union(&top, &columns)?));
    }

    // Columns stand on the raft: its base is under them as under the
    // part, and between them and the base they are drawn through the dense
    // layers. A tree's branches go down through all of it instead.
    let (columns, trunks) = if reaching.trees {
        (&[][..], true)
    } else {
        (body(count - 1), false)
    };
    let base = union(columns, &dense)?;
    let beside = edge_clip::difference(columns, &dense)?;
    // The reference leaves a raft of one layer, and the columns through one
    // of two or three, at their usual angle whatever `support_angle` is;
    // here all of it turns.
    let first_angle = if raft.base > 1 { angle + 90.0 } else { angle };
    for (index, paths) in out.iter_mut().enumerate() {
        if index == 0 {
            let mut area = if trunks {
                union(&base, body(0))?
            } else {
                base.clone()
            };
            if spread > 0 {
                area = edge_clip::offset(&area, spread, Join::MITER)?;
            }
            sheathed(
                &area,
                (first_spacing, first_angle),
                &first_flow,
                Laid::Base,
                true,
                paths,
            )?;
            first_line.ask(paths);
            continue;
        }
        let own_line = line(Kind::Body, raft.layers[index], false)?;
        let flow = own_line.flow;
        let open = match nozzles {
            Some(_) => flow.spacing + settings.base_spacing,
            None => open,
        };
        let through = if trunks { body(index) } else { &[][..] };
        let clear = |area: &[ExPolygon]| {
            if through.is_empty() {
                Ok(area.to_vec())
            } else {
                edge_clip::difference(area, through)
            }
        };
        let sparse = if index < raft.base { &base } else { &beside };
        // Under an organic tree they are outlined whatever the walls asked
        // for (TreeSupport3D.cpp, `support_params.with_sheath = true`), the
        // lines still laid as open supports' are.
        if settings.tree_wall_count > 0 || settings.style == Style::Tree {
            let laid = settings.body_laid(Laid::Swept);
            sheathed(&clear(sparse)?, (open, angle), &flow, laid, false, paths)?;
        } else {
            fill(
                &clear(sparse)?,
                open,
                angle,
                Role::Support,
                &flow,
                settings.body_laid(Laid::Grid),
                paths,
            )?;
        }
        if !through.is_empty() {
            walls(through, &flow, settings.double_wall_over(), paths)?;
        }
        own_line.ask(paths);
        if index >= raft.base {
            let area = if index + 1 == count {
                contact.clone()
            } else {
                clear(&dense)?
            };
            let own_line = line(Kind::Dense, raft.layers[index], false)?;
            let flow = own_line.flow;
            let close = match nozzles {
                Some(_) => flow.spacing + settings.top_gap(),
                None => close,
            };
            let from = paths.len();
            let turn = turns[index];
            let angle = raft.dense_angle(turn, angle);
            if index + 1 == count {
                contact_layer(&area, settings, close, angle, &flow, paths)?;
                beside_contact(&reaching.beside, settings, close, turn, &flow, paths)?;
                let nominal = settings.flow(raft.layers[index], false)?;
                let area = union(&contact, &reaching.beside)?;
                crate::dense::iron(&area, above, settings, turn, &nominal, paths)?;
            } else {
                let role = Role::SupportInterface;
                fill(&area, close, angle, role, &flow, Laid::Base, paths)?;
            }
            own_line.ask(&mut paths[from..]);
        }
    }
    let covered = union(&union(&contact, &reaching.beside)?, body(count - 1))?;
    Ok((out, covered))
}

/// The raft's layer under the part, in the pattern of the supports' dense
/// layers (`filler_raft_contact`). It is the object's, whatever its parts
/// have for theirs.
fn contact_layer(
    area: &[ExPolygon],
    settings: &SupportSettings,
    spacing: f64,
    angle: f64,
    flow: &Flow,
    paths: &mut Vec<ExtrusionPath>,
) -> Result<(), SupportError> {
    if settings.interface_top_layers > 0 {
        return crate::dense::lay_along(area, settings, spacing, angle, flow, paths);
    }
    let role = Role::SupportInterface;
    fill(area, spacing, angle, role, flow, Laid::Base, paths)
}

/// What is dense beside a raft's contact, the `turn`th dense layer, laid by
/// itself and as the dense layers over the raft are, not in the contact's
/// own direction (SupportCommon.cpp `generate_support_toolpaths`, which does
/// not merge a raft's contact with the interface layer of its height).
fn beside_contact(
    area: &[ExPolygon],
    settings: &SupportSettings,
    spacing: f64,
    turn: usize,
    flow: &Flow,
    paths: &mut Vec<ExtrusionPath>,
) -> Result<(), SupportError> {
    let angle = settings.dense_angle(turn);
    contact_layer(area, settings, spacing, angle, flow, paths)
}

/// The body of a support on the bed grown by `spread`, off `trimming`: in
/// steps, so that it does not leak through a wall of the part.
pub(crate) fn spread_out(
    mut area: Vec<ExPolygon>,
    spread: i64,
    flow: &Flow,
    trimming: &[ExPolygon],
) -> Result<Vec<ExPolygon>, SupportError> {
    if spread > SCALED_EPSILON {
        let steps = 5.max((spread as f64 / flow.scaled_width() as f64).ceil() as i64);
        for _ in 0..steps {
            let grown = edge_clip::offset(&area, spread / steps, Join::MITER)?;
            area = edge_clip::difference(&grown, trimming)?;
        }
        return Ok(area);
    }
    Ok(edge_clip::difference(&area, trimming)?)
}

/// `area` outlined and filled with lines `spacing` mm apart
/// (SupportCommon.cpp `fill_expolygons_with_sheath_generate_paths`). With
/// `edge_first` an island's outlines go down first and then its fill, as on
/// the bed, where the fill holds on to them; or else they are laid in
/// whatever order is the shortest.
pub(crate) fn sheathed(
    area: &[ExPolygon],
    (spacing, angle): (f64, f64),
    flow: &Flow,
    laid: Laid,
    edge_first: bool,
    paths: &mut Vec<ExtrusionPath>,
) -> Result<(), SupportError> {
    let crack = SCALED_EPSILON as f64;
    let half = 0.5 * flow.scaled_width() as f64;
    for island in edge_clip::offset2_by(area, crack, -(crack + half), Join::MITER)? {
        let island = std::slice::from_ref(&island);
        let from = paths.len();
        loops(island, flow, false, paths)?;
        let reach = -0.4 * flow.scaled_spacing() as f64;
        let inner = edge_clip::offset_by(island, reach, Join::MITER)?;
        fill(&inner, spacing, angle, Role::Support, flow, laid, paths)?;
        if edge_first {
            in_order(&mut paths[from..]);
        }
    }
    Ok(())
}

/// Lines that go down one after another as they are, whatever is near
/// (`no_sort`).
pub(crate) fn in_order(lines: &mut [ExtrusionPath]) {
    for line in lines.iter_mut().skip(1) {
        line.in_turn = true;
    }
}
