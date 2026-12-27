//! What the branches of the older styles come to on each layer
//! (TreeSupport.cpp `draw_circles`): an ellipse for each, dense at the top
//! and over the part, cut to keep the set distances.

use edge_clip::Join;
use edge_geom::{Coord, ExPolygon, Point2, Polygon, scaled};
use rayon::prelude::*;

use super::super::geometry::{
    Polys, SAFETY, area, closed_line, diff, extent, grown, intersection, offset, union,
};
use super::contacts::lie;
use super::nodes::{Node, Nodes, Rules, crosses};
use super::space::{Space, along, apart, simplified, within};
use crate::raft::spread_out;
use crate::tree::overhangs::Overhangs;
use crate::{Job, NEIGHBOUR_GAP, SupportError, top_of};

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

impl Drawn {
    fn is_empty(&self) -> bool {
        self.base.is_empty()
            && self.roofs.is_empty()
            && self.lowest_roofs.is_empty()
            && self.floors.is_empty()
    }
}

/// One island of a support's body.
#[derive(Clone, Default)]
pub(super) struct Body {
    pub area: ExPolygon,
    /// As wide as what it holds up, and filled like a normal support.
    pub wide: bool,
    /// Leans far enough for a second wall.
    pub leans: bool,
}

/// Whether one of some areas lies over a body or only touches it along an
/// edge (`ExPolygon::overlaps`): one the dense layers were cut out of has
/// their branches beside it, and is as much a part of them.
pub(super) fn meets(own: &ExPolygon, areas: &[ExPolygon]) -> Result<bool, SupportError> {
    let Some(first) = own.contour.points.first() else {
        return Ok(false);
    };
    let one = std::slice::from_ref(own);
    let Some([x0, y0, x1, y1]) = extent(one) else {
        return Ok(false);
    };
    let near = areas.iter().filter(|area| {
        extent(std::slice::from_ref(area))
            .is_some_and(|[a, b, c, d]| a <= x1 && c >= x0 && b <= y1 && d >= y0)
    });
    for area in near {
        let rings: Vec<Vec<Point2>> = area.rings().map(closed_line).collect();
        if within(std::slice::from_ref(area), *first)
            || !edge_clip::clip_lines(&rings, one)?.is_empty()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The width a branch's foot reaches on the bed at the least and the most,
/// in mm (`MIN_BRANCH_RADIUS_FIRST_LAYER`, `MAX_BRANCH_RADIUS_FIRST_LAYER`).
const FOOT: (f64, f64) = (2.0, 12.0);
const EPSILON: f64 = 1e-4;
/// A unit in mm.
const UNIT: f64 = 0.000_001;

/// Draws every layer. `slices` are the part's own.
pub(super) fn draw(
    job: &Job<'_>,
    slices: &[&[ExPolygon]],
    rules: &Rules,
    space: &Space,
    nodes: &Nodes,
    contacts: &Nodes,
    held: &[Overhangs],
) -> Result<Vec<Drawn>, SupportError> {
    // Squares where there are very many, turned the way they lie.
    let (each, angle) = lie(contacts);
    let outline = if each > 200 {
        Outline::Square(angle)
    } else {
        Outline::Round
    };
    // What of the part a support may stand on: its tops, and all of its
    // first layer, which on the bed is a bottom that hangs over nothing
    // (`contact_surfaces`, of `stTop` and `stBottom`).
    let wall_width = job.wall_width()?;
    let on_bed = job.raft.is_none() || job.settings.top_z_distance <= 0.0;
    let stands: Vec<Polys> = if job.settings.on_build_plate_only {
        vec![Polys::new(); slices.len()]
    } else {
        (0..slices.len())
            .into_par_iter()
            .map(|layer| {
                if layer == 0 && on_bed {
                    return Ok(slices[layer].to_vec());
                }
                let next = |at: Option<usize>| at.and_then(|at| slices.get(at)).copied();
                let under = next(layer.checked_sub(1)).unwrap_or_default();
                let over = next(Some(layer + 1)).unwrap_or_default();
                top_of(slices[layer], under, over, wall_width)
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
                slices,
                rules,
                space,
                tails: held.get(layer).map_or(&[], |held| &held.narrow),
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
    slices: &'a [&'a [ExPolygon]],
    rules: &'a Rules,
    space: &'a Space,
    /// The part's slices that are a sharp tail on this layer.
    tails: &'a [ExPolygon],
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
        let width = self.rules.line_width;
        let near = self.collision(false)?;
        let near_tail = self.collision(true)?;
        let on_bed = self.layer == 0;
        // Everything of a roof reaches over the whole of what it holds up.
        let reaching = |overhang: &ExPolygon| -> Result<Polys, SupportError> {
            let own = std::slice::from_ref(overhang);
            if overhang.contour.points.len() > 100 || overhang.holes.len() > 1 {
                Ok(own.to_vec())
            } else {
                grown(own, settings.xy_distance, Join::MITER)
            }
        };
        let (mut base, mut roofs, mut lowest, mut gaps) =
            (Polys::new(), Polys::new(), Polys::new(), Polys::new());
        let (mut wide, mut leaning) = (Polys::new(), Polys::new());
        let woven = (settings.interlock)
            .map(|interlock| interlock.layers)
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
                // A deeper one's area can reach over a neighbour's topmost. An
                // area that took in branches is as deep as its dense layers
                // say, not as far down as the branches are.
                let depth = settings
                    .interface_top_layers
                    .saturating_sub(usize::try_from(node.roofs).unwrap_or(0));
                if node.sharp_tail || node.over < 0 || (node.roofs > 0 && depth == 0) {
                    not_woven.extend(area.iter().cloned());
                } else if node.roofs > 0
                    && let Some(own) = under_top.get_mut(depth - 1)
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
            grown(&grown(areas, width, Join::MITER)?, -width, Join::MITER)
        };
        let roofs = self.on_bed(diff(&joined(&roofs)?, off)?)?;
        let lowest = if over_part {
            diff(&joined(&lowest)?, &grown(off, width / 2.0, Join::MITER)?)?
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
            base = simplified(&base, scaled(width / 2.0))?;
        }
        let (mut base, floors) = self.over_part(base, stands)?;
        if on_bed
            && self.job.raft.is_none()
            && settings.first_layer_expansion > 0.0
            && !wide.is_empty()
        {
            base = self.spread(base, &wide)?;
        }
        // Clear of the part under it as the gap says, and as far from a
        // sharp tail beside it (`get_trim_support_regions`).
        let mut under = Polys::new();
        for slice in self.slices[self.layer] {
            let one = std::slice::from_ref(slice);
            if !self.tails.is_empty() && !intersection(one, self.tails)?.is_empty() {
                under.extend(offset(one, scaled(NEIGHBOUR_GAP), Join::Square)?);
            }
        }
        let gap = self.job.gap_below as f64 * self.rules.layer_height;
        let (mut layer, mut depth) = (self.layer, 0.0);
        while layer > 0 && depth < gap - EPSILON {
            layer -= 1;
            depth += self.rules.heights[layer];
            under.extend(offset(
                self.slices[layer],
                scaled(NEIGHBOUR_GAP),
                Join::Square,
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
                    let by = settings.xy_distance + width;
                    not_woven.extend(grown(slice, by, Join::MITER)?);
                }
            }
            not_woven = union(&not_woven)?;
        }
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
        // A float in the reference, as is what it adds up below.
        let gap = settings.top_z_distance as f32;
        let apart = if tail {
            f64::from(gap)
        } else if self.layer == 0 {
            settings.first_layer_gap
        } else {
            settings.xy_distance
        };
        let mut near = grown(&self.space.outlines[self.layer], apart, Join::MITER)?;
        let mut over = 0.0f32;
        if f64::from(gap) > EPSILON {
            for layer in self.layer + 1..self.space.outlines.len() {
                over = (f64::from(over) + self.rules.heights[layer]) as f32;
                if over > gap {
                    break;
                }
                let outline = &self.space.outlines[layer];
                near.extend(grown(outline, f64::from(gap), Join::MITER)?);
            }
        }
        union(&near)
    }

    /// A branch where it passes the layer: longer the way it leans, and
    /// wider where it stands on the bed.
    fn branch(&self, node: &Node, outline: Outline) -> Result<Polys, SupportError> {
        let own = self.rules.base_radius / UNIT;
        let scale = node.radius / self.rules.base_radius;
        let (x, y) = (
            node.movement.x as f64 / (scale * own),
            node.movement.y as f64 / (scale * own),
        );
        let (count, turn) = match outline {
            Outline::Round => (100, 0.0),
            Outline::Square(angle) => (4, std::f64::consts::FRAC_PI_4 + angle),
        };
        let leans = (count > 4 && x.abs() > 0.001 && y.abs() > 0.001)
            .then(|| 0.5 / (0.01 + (x * x + y * y).sqrt()));
        // A circle of the least radius, its corners in whole units, made as
        // large as this branch is there.
        let points = (0..count)
            .map(|at| {
                let turned = f64::from(at) / f64::from(count) * std::f64::consts::TAU + turn;
                let (a, b) = ((turned.cos() * own).round(), (turned.sin() * own).round());
                let (a, b) = match leans {
                    Some(by) => (
                        (scale * (1.0 + x * x * by) * a + scale * (x * y * by) * b).round(),
                        (scale * (x * y * by) * a + scale * (1.0 + y * y * by) * b).round(),
                    ),
                    None => ((a * scale).round(), (b * scale).round()),
                };
                Point2 {
                    x: node.position.x + a as Coord,
                    y: node.position.y + b as Coord,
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
        grown(&circle, brim, Join::MITER)
    }

    /// Leaves the gap over what of the part a support stands on, and makes
    /// the layers over that dense.
    fn over_part(&self, base: Polys, stands: &[Polys]) -> Result<(Polys, Polys), SupportError> {
        let (mut base, mut floors) = (base, Polys::new());
        let heights = &self.rules.heights;
        // Whole layers of it, none where it is less than half of one
        // (Slicing.cpp, `gap_object_support`).
        let gap = self.job.gap_below as f64 * self.rules.layer_height;
        let layers = self.job.settings.interface_bottom_layers;
        let dense = layers as f64 * self.rules.layer_height;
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
                base = diff(&base, &offset(&floor, SAFETY, Join::MITER)?)?;
                floors.extend(floor);
            }
        }
        Ok((base, floors))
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
/// round on each and half a line towards an outline that passes through it,
/// until it meets one (`draw_circles`, "move the holes to contour so they
/// can be well supported"). From there it goes on the way it went, half a
/// line narrower on each layer, for no more than [`KEPT`].
///
/// Then the lowest dense layer inside such a hole is made as large as it
/// (`expand the interface`), clear of the part, of the other dense layers and,
/// not as the reference, of the bodies that stand in the hole themselves: in a
/// hole round a whole part it lays the dense lines right through those.
pub(super) fn hold_holes(
    layers: &mut [Drawn],
    space: &Space,
    width: f64,
) -> Result<(), SupportError> {
    // How each hole that was made here goes on, by the body it is in.
    let mut made: Vec<Vec<Option<Going>>> = Vec::new();
    for layer in (1..layers.len()).rev() {
        let (under, over) = layers.split_at_mut(layer);
        let own = &mut over[0];
        if own.is_empty() {
            continue;
        }
        let Some(under) = under.iter_mut().rev().find(|under| !under.is_empty()) else {
            break;
        };
        let mut next: Vec<Vec<Option<Going>>> = (under.base.iter())
            .map(|body| vec![None; body.area.holes.len()])
            .collect();
        let bodies: Polys = own.base.iter().map(|body| body.area.clone()).collect();
        for (at, body) in own.base.iter().enumerate() {
            for (index, hole) in body.area.holes.iter().enumerate() {
                let going = made.get(at).and_then(|of| of.get(index)).copied().flatten();
                go_on(hole, going, &mut under.base, &mut next, width)?;
                fill(hole, &mut own.lowest_roofs, |areas| {
                    let areas = diff(&diff(areas, &space.collision(0.0, layer)?)?, &own.roofs)?;
                    diff(&areas, &bodies)
                })?;
            }
        }
        made = next;
    }
    Ok(())
}

/// For how many layers a hole goes on after it met an outline.
const KEPT: usize = 25;

/// How a hole goes on in the layers under it: for how many, by how much
/// aside on each, and the point of it that was furthest from an outline.
#[derive(Clone, Copy)]
struct Going {
    left: usize,
    aside: Point2,
    far: Point2,
}

/// Makes the hole under `hole` in the first of `bodies` that takes it.
fn go_on(
    hole: &Polygon,
    going: Option<Going>,
    bodies: &mut [Body],
    next: &mut [Vec<Option<Going>>],
    width: f64,
) -> Result<(), SupportError> {
    let Some(&first) = hole.points.first() else {
        return Ok(());
    };
    let aside = |by: Point2| Polygon {
        points: (hole.points.iter())
            .map(|p| Point2 {
                x: p.x + by.x,
                y: p.y + by.y,
            })
            .collect(),
    };
    for (body, next) in bodies.iter_mut().zip(next) {
        let whole = |point: Point2| {
            let contour = ExPolygon {
                contour: body.area.contour.clone(),
                holes: Vec::new(),
            };
            within(&[contour], point)
        };
        let clear = match whole(first) {
            true => clear_of(hole, &body.area)?,
            false => None,
        };
        let (into, by) = if let Some((from, to, far)) = clear {
            let towards = Point2 {
                x: to.x - from.x,
                y: to.y - from.y,
            };
            let aside = along(towards, width / 2.0);
            let left = KEPT;
            (Going { left, aside, far }, width / 4.0)
        } else if let Some(going) = going.filter(|going| going.left > 0 && whole(going.far)) {
            let far = Point2 {
                x: going.far.x + going.aside.x * 2,
                y: going.far.y + going.aside.y * 2,
            };
            let left = going.left - 1;
            (Going { left, far, ..going }, -width / 2.0)
        } else {
            continue;
        };
        let mut moved = aside(into.aside);
        moved.points.reverse();
        let moved = [ExPolygon {
            contour: moved,
            holes: Vec::new(),
        }];
        if let Some(mut wider) = grown(&moved, by, Join::Square)?.into_iter().next() {
            wider.contour.points.reverse();
            body.area.holes.push(wider.contour);
            next.push(Some(into));
        }
        break;
    }
    Ok(())
}

/// Whether no outline of `area` passes through `hole` with a corner near one
/// of the hole's (`intersects_contour`). Then: the corner of the hole that
/// is nearest to one of the outlines', that one, and the hole's furthest
/// from any; all at the origin where none passes through it at all.
fn clear_of(
    hole: &Polygon,
    area: &ExPolygon,
) -> Result<Option<(Point2, Point2, Point2)>, SupportError> {
    let mut within = hole.clone();
    within.points.reverse();
    let within = [ExPolygon {
        contour: within,
        holes: Vec::new(),
    }];
    let zero = Point2 { x: 0, y: 0 };
    let mut passes = false;
    for ring in area.rings() {
        let points = &ring.points;
        for at in 0..points.len() {
            passes = passes || crosses(&within, points[at], points[(at + 1) % points.len()])?;
        }
    }
    if !passes {
        return Ok(Some((zero, zero, zero)));
    }
    let (mut near, mut far) = ((f32::MAX, zero, zero), (0.0f32, zero));
    for &from in &hole.points {
        for ring in area.rings() {
            let Some((off, to)) = (ring.points.iter())
                .map(|&to| (apart(from, to).powi(2), to))
                .reduce(|best, next| if next.0 < best.0 { next } else { best })
            else {
                continue;
            };
            if off < f64::from(near.0) {
                near = (off as f32, from, to);
            }
            if off > f64::from(far.0) {
                far = (off as f32, from);
            }
            if off < MEETS * MEETS {
                return Ok(None);
            }
        }
    }
    Ok(Some((near.1, near.2, far.1)))
}

/// How near two corners are where a hole meets an outline, in mm.
const MEETS: f64 = 0.1;

/// Makes the first of the `dense` areas that lies in `hole` as large as it,
/// `trimmed` and clear of the others.
///
/// Not as the reference, which goes on with whichever piece the trimming
/// leaves first: in a hole round the whole part that is where another dense
/// area lies, which is then laid twice, and nothing where this one was.
fn fill(
    hole: &Polygon,
    dense: &mut Polys,
    trimmed: impl Fn(&[ExPolygon]) -> Result<Polys, SupportError>,
) -> Result<(), SupportError> {
    let mut whole = hole.clone();
    whole.points.reverse();
    let whole = [ExPolygon {
        contour: whole,
        holes: Vec::new(),
    }];
    let inside = |area: &ExPolygon| (area.contour.points.iter()).all(|p| within(&whole, *p));
    let Some(at) = dense.iter().position(inside) else {
        return Ok(());
    };
    let own = dense.swap_remove(at);
    let filled = ExPolygon {
        contour: own.contour.clone(),
        holes: Vec::new(),
    };
    let both = union(&[filled, whole[0].clone()])?;
    let wider = both.into_iter().next().map(|both| ExPolygon {
        contour: both.contour,
        holes: own.holes.clone(),
    });
    let mut most = (0.0, own.clone());
    for piece in diff(&trimmed(wider.as_slice())?, dense)? {
        let kept = area(&intersection(
            std::slice::from_ref(&piece),
            std::slice::from_ref(&own),
        )?);
        if kept > most.0 {
            most = (kept, piece);
        }
    }
    dense.push(most.1);
    let last = dense.len() - 1;
    dense.swap(at, last);
    Ok(())
}

/// The largest of some regions alone, the first of those as large
/// (`avoid_object_remove_extra_small_parts`).
pub(super) fn largest(regions: Polys) -> Polys {
    let mut most = 0.0f32;
    let mut found = None;
    for region in regions {
        let size = area(std::slice::from_ref(&region));
        if size > f64::from(most) {
            (most, found) = (size as f32, Some(region));
        }
    }
    found.into_iter().collect()
}
