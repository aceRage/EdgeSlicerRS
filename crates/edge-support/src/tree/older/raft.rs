//! The raft of a part held up by the older styles, or by nothing with one
//! of them set (TreeSupport.cpp `generate_toolpaths`): every layer of it
//! reaches as far as the first layer spreads, and it is as good as solid
//! under a support's body.

use edge_clip::Join;
use edge_extrusion::{ExtrusionPath, Role};
use edge_geom::{ExPolygon, scaled};

use super::super::geometry::{Polys, diff, intersection, offset, union};
use super::outlines;
use crate::nozzles::{Kind, Nozzles, raft_line};
use crate::raft::{Raft, Reaching};
use crate::{Laid, SupportError, SupportSettings, fill};

/// The lines of the raft and of the layers in the gap over it. `stands` is
/// the part's first layer; `reaching` has the supports' areas on that
/// layer, `bodies` those of their bodies.
pub(crate) fn lay(
    raft: &Raft,
    stands: &[ExPolygon],
    reaching: &Reaching,
    settings: &SupportSettings,
    nozzles: Option<&Nozzles>,
) -> Result<Vec<Vec<ExtrusionPath>>, SupportError> {
    let bodies = reaching.bodies.first().map_or(&[][..], Vec::as_slice);
    let whole: Polys = [stands, &reaching.contacts, bodies, &reaching.feet].concat();
    let whole = offset(
        &union(&whole)?,
        scaled(settings.first_layer_expansion.max(0.0)),
        Join::MITER,
    )?;
    let base = raft.base_layers();
    let dense = settings.first_layer_density.clamp(0.1, 1.0);
    // The reference lays these square to the bed whatever `support_angle`.
    let (along, across) = (settings.angle, settings.angle + 90.0);
    let mut out = Vec::with_capacity(raft.count());
    for (index, height) in raft.heights().enumerate() {
        let body = raft_line(nozzles, Kind::Body, height, false, settings)?;
        let dense_line = raft_line(nozzles, Kind::Dense, height, false, settings)?;
        let flow = body.flow;
        let mut lines = Vec::new();
        let mut lay = |areas: &[ExPolygon], spacing: f64, angle: f64, role: Role| {
            fill(areas, spacing, angle, role, &flow, Laid::Swept, &mut lines)
        };
        // Not as the reference, which grows them by the width in mm taken
        // for scaled units, so by nothing.
        let under = offset(bodies, scaled(flow.width), Join::MITER)?;
        // A raft of one layer is a dense one.
        if index == 0 && base > 0 {
            let within = offset(&whole, -flow.scaled_spacing() / 2, Join::MITER)?;
            lay(&within, flow.spacing / dense, across, Role::Support)?;
            let filled = std::mem::take(&mut lines);
            outlines(&whole, &flow, Role::Support, &mut lines);
            lines.extend(filled);
        } else if index < base {
            let open = flow.spacing + settings.base_spacing;
            lay(&whole, open, along, Role::Support)?;
        } else if index < raft.layers.len() {
            let under = intersection(&whole, &under)?;
            let close = dense_line.flow.spacing + settings.interface_spacing;
            let rest = diff(&whole, &under)?;
            fill(
                &rest,
                close,
                across,
                Role::SupportInterface,
                &dense_line.flow,
                Laid::Swept,
                &mut lines,
            )?;
            dense_line.ask(&mut lines);
            let from = lines.len();
            fill(
                &under,
                flow.spacing / dense,
                across,
                Role::Support,
                &flow,
                Laid::Swept,
                &mut lines,
            )?;
            body.ask(&mut lines[from..]);
            out.push(lines);
            continue;
        } else {
            // Beside the part's gap, up to where the bodies begin.
            let close = flow.spacing + settings.interface_spacing;
            let edged = settings.tree_wall_count > 0;
            let within = if edged {
                offset(&under, -flow.scaled_spacing(), Join::Square)?
            } else {
                under.clone()
            };
            lay(&within, close, across, Role::Support)?;
            if edged {
                let filled = std::mem::take(&mut lines);
                let edge = offset(&under, -flow.scaled_spacing() / 2, Join::Square)?;
                outlines(&edge, &flow, Role::Support, &mut lines);
                lines.extend(filled);
            }
        }
        body.ask(&mut lines);
        out.push(lines);
    }
    Ok(out)
}
