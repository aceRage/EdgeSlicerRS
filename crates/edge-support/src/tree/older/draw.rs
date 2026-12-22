//! What the branches of the older styles come to on each layer
//! (TreeSupport.cpp `draw_circles`): an ellipse for each, dense at the top
//! and over the part, cut to keep the set distances.

use edge_clip::Join;
use edge_geom::{Coord, ExPolygon, Point2, Polygon, scaled};
use rayon::prelude::*;

use super::super::geometry::{Polys, area, diff, extent, intersection, offset, simplify, union};
use super::contacts::lie;
use super::nodes::{Node, Nodes, Rules};
use super::space::Space;
use crate::raft::spread_out;
use crate::{Claims, Job, NEIGHBOUR_GAP, SupportError};

/// The supports of one layer.
#[derive(Clone, Default)]
pub(super) struct Drawn {
    pub base: Vec<Body>,
    /// Dense layers under what is held up, and the lowest of each.
    pub roofs: Polys,
    pub lowest_roofs: Polys,
    /// Dense layers over the part.
    pub floors: Polys,
    /// The dense areas by how many layers they are under the topmost, the
    /// next one's first, and what may not be woven
    /// ([`crate::interlock`]). Empty where nothing is.
    pub under: Vec<Polys>,
    pub not_woven: Polys,
}

/// One island of a support's body.
#[derive(Clone)]
pub(super) struct Body {
    pub area: ExPolygon,
    /// As wide as what it holds up, and filled like a normal support.
    pub wide: bool,
    /// Leans far enough for a second wall.
    pub leans: bool,
}

/// The width a branch's foot reaches on the bed at the least and the most,
/// in mm (`MIN_BRANCH_RADIUS_FIRST_LAYER`, `MAX_BRANCH_RADIUS_FIRST_LAYER`).
const FOOT: (f64, f64) = (2.0, 12.0);
const EPSILON: f64 = 1e-4;

/// Draws every layer. `slices` are the part's own.
pub(super) fn draw(
    job: &Job<'_>,
    claims: &Claims,
    slices: &[&[ExPolygon]],
    rules: &Rules,
    space: &Space,
    nodes: &Nodes,
    contacts: &Nodes,
) -> Result<Vec<Drawn>, SupportError> {
    // Squares where there are very many, turned the way they lie.
    let (each, angle) = lie(contacts);
    let outline = if each > 200 {
        Outline::Square(angle)
    } else {
        Outline::Round
    };
    // What of the part another layer does not cover: where a support may
    // stand on it.
    let stands: Vec<Polys> = if job.settings.on_build_plate_only {
        vec![Polys::new(); slices.len()]
    } else {
        (0..slices.len())
            .into_par_iter()
            .map(|layer| match slices.get(layer + 1) {
                Some(over) => diff(slices[layer], over),
                None => Ok(slices[layer].to_vec()),
            })
            .collect::<Result<_, _>>()?
    };
    (0..nodes.by_layer.len())
        .into_par_iter()
        .map(|layer| {
            let own: Vec<&Node> = nodes.by_layer[layer]
                .iter()
                .map(|at| &nodes.all[*at])
                .collect();
            if own.is_empty() {
                return Ok(Drawn::default());
            }
            Layer {
                job,
                claims,
                slices,
                rules,
                space,
                layer,
            }
            .draw(&own, outline, &stands)
        })
        .collect()
}

#[derive(Clone, Copy)]
enum Outline {
    Round,
    Square(f64),
}

struct Layer<'a> {
    job: &'a Job<'a>,
    claims: &'a Claims,
    slices: &'a [&'a [ExPolygon]],
    rules: &'a Rules,
    space: &'a Space,
    layer: usize,
}

impl Layer<'_> {
    fn draw(
        &self,
        nodes: &[&Node],
        outline: Outline,
        stands: &[Polys],
    ) -> Result<Drawn, SupportError> {
        let settings = self.job.settings;
        let width = scaled(self.rules.line_width);
        let near = self.collision(false)?;
        let near_tail = self.collision(true)?;
        let on_bed = self.layer == 0;
        // Everything of a roof reaches over the whole of what it holds up.
        let reaching = |overhang: &ExPolygon| -> Result<Polys, SupportError> {
            let own = std::slice::from_ref(overhang);
            if overhang.contour.points.len() > 100 || overhang.holes.len() > 1 {
                Ok(own.to_vec())
            } else {
                offset(own, scaled(settings.xy_distance), Join::MITER)
            }
        };
        let (mut base, mut roofs, mut lowest, mut gaps) =
            (Polys::new(), Polys::new(), Polys::new(), Polys::new());
        let (mut wide, mut leaning) = (Polys::new(), Polys::new());
        let woven = (self.claims.settings.iter())
            .filter_map(|own| own.interlock)
            .map(|interlock| interlock.layers)
            .max()
            .filter(|_| !on_bed);
        let mut under_top = vec![Polys::new(); woven.unwrap_or(0)];
        let mut not_woven = Polys::new();
        for node in nodes {
            let off = if node.sharp_tail && node.over <= 0 {
                &near_tail
            } else {
                &near
            };
            let mut area = if node.area || (node.over < 0 && !node.sharp_tail) {
                let area = diff(&reaching(&node.overhang)?, off)?;
                if node.area {
                    wide.extend(area.iter().cloned());
                }
                area
            } else {
                let circle = self.branch(node, outline)?;
                let mut area = largest(diff(&circle, off)?);
                // Some nodes under it may be gone when only the bed will do.
                if node.roofs > 0 && !settings.on_build_plate_only && !node.sharp_tail {
                    area.extend(reaching(&node.overhang)?);
                }
                area
            };
            let moved =
                edge_geom::unscaled(node.movement.x).hypot(edge_geom::unscaled(node.movement.y));
            if node.done && moved > self.rules.line_width / 2.0 {
                leaning.extend(area.iter().cloned());
            }
            if woven.is_some() {
                // A deeper one's area can reach over a neighbour's topmost.
                if node.sharp_tail || node.over < 0 || (node.roofs > 0 && node.over == 0) {
                    not_woven.extend(area.iter().cloned());
                } else if node.roofs > 0
                    && let Some(own) = under_top.get_mut(node.over as usize - 1)
                {
                    own.extend(area.iter().cloned());
                }
            }
            let into = if on_bed {
                &mut base
            } else if node.over < 0 {
                &mut gaps
            } else if node.roofs > 0 && !node.sharp_tail {
                if node.roofs == 1 {
                    &mut lowest
                } else {
                    &mut roofs
                }
            } else {
                &mut base
            };
            into.append(&mut area);
        }
        // Dense areas a line apart are one.
        let over_part = settings.top_z_overrides_xy;
        let off = if over_part { &near_tail } else { &near };
        let joined = |areas: &Polys| -> Result<Polys, SupportError> {
            if areas.is_empty() {
                return Ok(Polys::new());
            }
            let grown = offset(&union(areas)?, width, Join::MITER)?;
            offset(&grown, -width, Join::MITER)
        };
        let roofs = self.on_bed(diff(&joined(&roofs)?, off)?)?;
        let lowest = if over_part {
            diff(&joined(&lowest)?, &offset(off, width / 2, Join::MITER)?)?
        } else {
            diff(&joined(&lowest)?, off)?
        };
        let lowest = self.on_bed(diff(&lowest, &roofs)?)?;
        let dense: Polys = [&roofs, &lowest, &gaps]
            .into_iter()
            .flatten()
            .cloned()
            .collect();
        let mut base = self.on_bed(diff(&base, &dense)?)?;
        if matches!(outline, Outline::Square(_)) {
            base = simplify(&base, width / 2)?;
        }
        let (mut base, floors) = self.over_part(base, stands)?;
        if on_bed
            && self.job.raft.is_none()
            && settings.first_layer_expansion > 0.0
            && !wide.is_empty()
        {
            base = self.spread(base, &wide)?;
        }
        // Clear of the part under it as the gap says.
        let mut under = Polys::new();
        for layer in self.layer.saturating_sub(self.job.gap_below)..self.layer {
            under.extend(offset(
                self.slices[layer],
                scaled(NEIGHBOUR_GAP),
                Join::MITER,
            )?);
        }
        let mut base = diff(&diff(&base, &under)?, self.slices[self.layer])?;
        let (mut roofs, mut lowest, mut floors) = (roofs, lowest, floors);
        for areas in [&mut base, &mut roofs, &mut lowest, &mut floors] {
            for area in areas.iter_mut() {
                area.holes.retain(|hole| {
                    let hole = ExPolygon {
                        contour: hole.clone(),
                        holes: Vec::new(),
                    };
                    extent(&[hole]).is_some_and(|[x0, y0, x1, y1]| {
                        x1 - x0 >= scaled(2.0) || y1 - y0 >= scaled(2.0)
                    })
                });
            }
        }
        if woven.is_some() {
            // Nor what is right under the part itself.
            let top = self.rules.tops[self.layer];
            let gap = settings.top_z_distance + EPSILON;
            for (slice, (over, height)) in
                (self.slices.iter()).zip(self.rules.tops.iter().zip(&self.rules.heights))
            {
                let bottom = over - height;
                if bottom >= top - EPSILON && bottom <= top + gap {
                    let by = scaled(settings.xy_distance) + width;
                    not_woven.extend(offset(slice, by, Join::MITER)?);
                }
            }
            not_woven = union(&not_woven)?;
        }
        let meets = |own: &ExPolygon, areas: &Polys| -> Result<bool, SupportError> {
            Ok(!intersection(std::slice::from_ref(own), areas)?.is_empty())
        };
        Ok(Drawn {
            base: base
                .into_iter()
                .map(|area| {
                    let wide = meets(&area, &wide)?;
                    Ok(Body {
                        wide,
                        leans: !wide && meets(&area, &leaning)?,
                        area,
                    })
                })
                .collect::<Result<_, SupportError>>()?,
            roofs,
            lowest_roofs: lowest,
            floors,
            under: under_top,
            not_woven,
        })
    }

    fn on_bed(&self, areas: Polys) -> Result<Polys, SupportError> {
        match &self.job.bed {
            Some(bed) => intersection(&areas, std::slice::from_ref(bed)),
            None => Ok(areas),
        }
    }

    /// Where nothing may be on this layer: within the set distance of the
    /// part, or for a sharp tail within that kept over a support, which is
    /// also kept from the layers above within it.
    fn collision(&self, tail: bool) -> Result<Polys, SupportError> {
        let settings = self.job.settings;
        let gap = settings.top_z_distance;
        let apart = if tail {
            gap
        } else if self.layer == 0 {
            settings.first_layer_gap
        } else {
            settings.xy_distance
        };
        let mut near = offset(&self.space.outlines[self.layer], scaled(apart), Join::MITER)?;
        let mut over = 0.0;
        if gap > EPSILON {
            for layer in self.layer + 1..self.space.outlines.len() {
                over += self.rules.heights[layer];
                if over > gap + EPSILON {
                    break;
                }
                near.extend(offset(
                    &self.space.outlines[layer],
                    scaled(gap),
                    Join::MITER,
                )?);
            }
        }
        union(&near)
    }

    /// A branch where it passes the layer: longer the way it leans, and
    /// wider where it stands on the bed.
    fn branch(&self, node: &Node, outline: Outline) -> Result<Polys, SupportError> {
        let radius = scaled(node.radius) as f64;
        let (x, y) = (
            node.movement.x as f64 / radius,
            node.movement.y as f64 / radius,
        );
        let (count, turn) = match outline {
            Outline::Round => (100, 0.0),
            Outline::Square(angle) => (4, std::f64::consts::FRAC_PI_4 + angle),
        };
        let leans = count > 4 && x.abs() > 0.001 && y.abs() > 0.001;
        let by = if leans {
            0.5 / (0.01 + x.hypot(y))
        } else {
            0.0
        };
        let points = (0..count)
            .map(|at| {
                let (sin, cos) =
                    (f64::from(at) / f64::from(count) * std::f64::consts::TAU + turn).sin_cos();
                let along = (x * cos + y * sin) * by;
                Point2 {
                    x: node.position.x + (radius * (cos + x * along)) as Coord,
                    y: node.position.y + (radius * (sin + y * along)) as Coord,
                }
            })
            .collect();
        let circle = vec![ExPolygon {
            contour: Polygon { points },
            holes: Vec::new(),
        }];
        if self.layer != 0 || self.job.raft.is_some() {
            return Ok(circle);
        }
        let settings = self.job.settings;
        let brim = if settings.tree_auto_brim {
            ((node.radius + node.drop / node.radius * 0.5).min(FOOT.1) - node.radius).max(FOOT.0)
        } else {
            settings.tree_brim_width
        };
        offset(&circle, scaled(brim), Join::MITER)
    }

    /// Leaves the gap over what of the part a support stands on, and makes
    /// the layers over that dense.
    fn over_part(&self, base: Polys, stands: &[Polys]) -> Result<(Polys, Polys), SupportError> {
        let (mut base, mut floors) = (base, Polys::new());
        let heights = &self.rules.heights;
        let gap = self.job.settings.bottom_z_distance;
        // As deep as the part that asks for the most.
        let most = (self.claims.settings.iter())
            .map(|own| own.interface_bottom_layers)
            .max()
            .unwrap_or(0);
        let dense = most as f64 * self.rules.layer_height;
        // From the lowest that reaches this layer.
        let mut under = self.layer;
        let mut depth = 0.0;
        while under > 0 && depth < gap + dense + EPSILON {
            under -= 1;
            depth += heights[under];
        }
        let bottom = self.rules.tops[self.layer] - heights[self.layer];
        let below = stands.iter().enumerate().take(self.layer).skip(under);
        for (layer, stands) in below {
            let from = bottom - self.rules.tops[layer];
            if from < gap - EPSILON {
                base = diff(&base, stands)?;
            } else if from < gap + dense - EPSILON {
                let floor = intersection(&base, stands)?;
                let floor = self.dense_over(&floor, layer, from - gap)?;
                base = diff(&base, &floor)?;
                floors.extend(floor);
            }
        }
        Ok((base, floors))
    }

    /// What of `floor`, `height` over the gap above layer `under`, is dense
    /// by the settings of the part it stands on.
    fn dense_over(&self, floor: &Polys, under: usize, height: f64) -> Result<Polys, SupportError> {
        let mut dense = Polys::new();
        for (group, own) in self.claims.settings.iter().enumerate() {
            let depth = own.interface_bottom_layers as f64 * self.rules.layer_height;
            if height < depth - EPSILON {
                dense.extend(self.claims.piece(floor, under + self.job.ground(), group)?);
            }
        }
        Ok(dense)
    }

    /// Spreads the wide areas out on the bed, as normal supports are.
    fn spread(&self, base: Polys, wide: &Polys) -> Result<Polys, SupportError> {
        let settings = self.job.settings;
        let flow = settings.flow(self.job.height_of(0), true)?;
        let trimming = offset(
            self.slices[0],
            scaled(settings.first_layer_gap),
            Join::Square,
        )?;
        let mut spread = Polys::new();
        for area in base {
            let own = vec![area];
            if intersection(&own, wide)?.is_empty() {
                spread.extend(own);
            } else {
                let by = scaled(settings.first_layer_expansion);
                spread.extend(spread_out(own, by, &flow, &trimming)?);
            }
        }
        // Not as the reference, which leaves those that now meet as they
        // are, one drawn over the other.
        self.on_bed(union(&spread)?)
    }
}

/// Has walls under the walls of a hollow body's holes: a hole over a layer
/// that has none there goes on down in it, a quarter of a line wider all
/// round on each, until it meets the outside (`draw_circles`, "move the
/// holes to contour so they can be well supported").
///
/// The reference means to move it to the nearest outline as well, but reads
/// where that is only where the two already meet, so there it does not
/// move either.
pub(super) fn hold_holes(layers: &mut [Drawn], width: f64) -> Result<(), SupportError> {
    for layer in (1..layers.len()).rev() {
        let (under, over) = layers.split_at_mut(layer);
        let Some(under) = under.iter_mut().rev().find(|under| !under.base.is_empty()) else {
            break;
        };
        for hole in over[0].base.iter().flat_map(|body| &body.area.holes) {
            let mut points = hole.points.clone();
            points.reverse();
            let hole = [ExPolygon {
                contour: Polygon { points },
                holes: Vec::new(),
            }];
            for at in 0..under.base.len() {
                let body = std::slice::from_ref(&under.base[at].area);
                if !diff(&hole, body)?.is_empty() {
                    continue;
                }
                let wider = offset(&hole, scaled(width / 4.0), Join::Square)?;
                let left = diff(body, &wider)?;
                let body = under.base.remove(at);
                under.base.extend(left.into_iter().map(|area| Body {
                    area,
                    ..body.clone()
                }));
                break;
            }
        }
    }
    Ok(())
}

/// The largest of some regions alone (`avoid_object_remove_extra_small_parts`).
fn largest(regions: Polys) -> Polys {
    let size = |region: &ExPolygon| area(std::slice::from_ref(region));
    (regions.into_iter())
        .max_by(|a, b| size(a).total_cmp(&size(b)))
        .into_iter()
        .collect()
}
