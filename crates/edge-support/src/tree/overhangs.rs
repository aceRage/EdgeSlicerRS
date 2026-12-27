//! What organic trees hold up (TreeSupport.cpp `TreeSupport::detect_overhangs`,
//! which the organic generator calls for its overhangs, with the layer rule
//! of SupportOverhangDetect.cpp): each layer's area past the one below by
//! more than the threshold angle allows, measured on what is wide enough
//! to print; parts that start in mid-air and stay narrow ("sharp tails"),
//! held up every half millimetre; and with `support_remove_small_overhang`
//! clusters of overhangs too small to need it left out, unless they are a
//! cantilever or a sharp tail.

use edge_clip::Join;
use edge_geom::{Coord, ExPolygon, Point2, scaled};
use rayon::prelude::*;

use super::geometry::{Polys, diff, extent, grown, intersection, offset, union};
use crate::{Job, SupportError};

/// SupportOverhangDetect.cpp `tree_support_extrudable`: the part of a layer
/// at least a line wide.
pub(crate) fn extrudable(slices: &[ExPolygon], width: Coord) -> Result<Polys, SupportError> {
    let wide = edge_clip::offset2(slices, -width / 2, width, Join::MITER)?;
    intersection(slices, &wide)
}

/// How far what an enforcer asks for is grown, in mm (`detect_overhangs`,
/// `enforcer_overhang_offset`).
const ENFORCED: f64 = 0.8;

fn overlaps(a: &[ExPolygon], b: &[ExPolygon]) -> Result<bool, SupportError> {
    Ok(!intersection(a, b)?.is_empty())
}

fn size(regions: &[ExPolygon]) -> (Coord, Coord) {
    extent(regions).map_or((0, 0), |[a, b, c, d]| (c - a, d - b))
}

/// Whether some point lies further than `limit` from every corner of
/// some regions. The reference measures a cantilever this way, to the
/// nearest corner (`MultiPoint::distance_to`), not to the nearest edge.
pub(crate) fn reaches_beyond(points: &[Point2], regions: &[ExPolygon], limit: f64) -> bool {
    let corners: Vec<Point2> = regions
        .iter()
        .flat_map(ExPolygon::rings)
        .flat_map(|ring| ring.points.iter().copied())
        .collect();
    let limit2 = limit * limit;
    points.iter().any(|p| {
        !corners.iter().any(|c| {
            let (dx, dy) = ((c.x - p.x) as f64, (c.y - p.y) as f64);
            dx * dx + dy * dy <= limit2
        })
    })
}

/// For each slice of a layer, the slices of the layer below it meets and
/// the box round where they meet.
type Meets = Vec<Vec<(usize, [Coord; 4])>>;

/// `support_threshold_angle` as trees take it, in radians
/// (SupportOverhangDetect.cpp `tree_support_threshold_angle`).
pub(crate) fn threshold(angle: f64) -> f64 {
    let degrees = if angle > 1e-4 { angle + 1.0 } else { 30.0 };
    degrees.min(89.0).to_radians()
}

/// How far a layer may reach past the one below, in mm. On the first layers, as
/// many as are held up in any case, not at all, as with normal supports. The
/// reference takes 0.15 of a line of what does lie on the layer below too there
/// (`tree_support_lower_layer_offset`), and sets tips against every upright wall
/// of the part.
pub(crate) fn reach(job: &Job<'_>, layer: usize) -> f64 {
    match job.enforced(layer) {
        true => 0.0,
        false => {
            let below = f64::from(job.thickness_of(layer - 1) as f32);
            below / threshold(job.settings.threshold_angle).tan()
        }
    }
}

/// A group of overhangs that touch from layer to layer.
struct Cluster {
    /// Every overhang in it, with its layer; there may be more than one on
    /// a layer.
    members: Vec<(usize, usize)>,
    merged: Polys,
    bounds: [Coord; 4],
    min_layer: usize,
    max_layer: usize,
    cantilever: bool,
}

/// What of a layer trees hold up: from `tails_from` on, sharp tails.
#[derive(Clone, Debug, Default)]
pub(crate) struct Overhangs {
    pub areas: Polys,
    pub tails_from: usize,
    /// The slices of the part that are a sharp tail here, held up or not:
    /// they begin in mid-air or narrow on the bed, and are narrow still.
    pub narrow: Polys,
}

/// The overhangs organic trees hold up, layer by layer; the sharp tails
/// among them are grown by 0.2 mm before their tips are placed, as the
/// reference does in `generate_support_areas`.
pub(crate) fn detect(held: &[Overhangs]) -> Result<Vec<Polys>, SupportError> {
    (held.iter().cloned())
        .map(|mut held| {
            let tails = held.areas.split_off(held.tails_from);
            for tail in &tails {
                let one = std::slice::from_ref(tail);
                held.areas.extend(offset(one, scaled(0.2), Join::MITER)?);
            }
            Ok(held.areas)
        })
        .collect()
}

/// The overhangs trees of any style hold up, layer by layer.
pub(crate) fn detect_typed(job: &Job<'_>) -> Result<Vec<Overhangs>, SupportError> {
    let settings = job.settings;
    let count = job.slices.len();
    // The part's own first layer, which hangs over nothing.
    let ground = job.ground();
    let width = settings.line_width.resolve(settings.nozzle_diameter);
    let width_scaled = scaled(width);
    let length_well_supported = scaled(6.0);
    // The heights of tails are floats, as in the reference: which layers get
    // tips goes by how their sums round.
    let sharp_tail_max_height = 16.0f32;

    let printable: Vec<Polys> = job
        .slices
        .par_iter()
        .map(|layer| extrudable(layer, width_scaled))
        .collect::<Result<_, _>>()?;
    struct Found {
        overhangs: Polys,
        cantilevers: Polys,
        sharp_tails: Vec<(ExPolygon, f32)>,
    }
    let found: Vec<Found> = (0..count)
        .into_par_iter()
        .map(|layer| -> Result<Found, SupportError> {
            let current = &printable[layer];
            if layer <= ground {
                // On the bed, anything small is the start of a sharp tail.
                let sharp_tails = current
                    .iter()
                    .filter(|slice| {
                        let (x, y) = size(std::slice::from_ref(slice));
                        !(x > length_well_supported && y > length_well_supported)
                    })
                    .map(|slice| (slice.clone(), job.thickness_of(layer) as f32))
                    .collect();
                return Ok(Found {
                    overhangs: Vec::new(),
                    cantilevers: Vec::new(),
                    sharp_tails,
                });
            }
            // With "(manual)" supports nothing is held up but what is enforced,
            // nor are sharp tails looked for. The reference goes on for one
            // layer more than asked for, by the angle there (TreeSupport.cpp
            // `layer_nr > enforce_support_layers`).
            let enforced = job.enforced(layer);
            if !(settings.auto || enforced) {
                return Ok(Found {
                    overhangs: Vec::new(),
                    cantilevers: Vec::new(),
                    sharp_tails: Vec::new(),
                });
            }
            let lower = &printable[layer - 1];
            let reach = reach(job, layer);
            let lower_grown = grown(lower, reach, Join::Square)?;
            let overhangs = diff(current, &lower_grown)?;
            let mut sharp_tails = Vec::new();
            {
                // Within a tenth of a line of the layer below: the layer
                // below grown, once, rather than each slice.
                let lower_near = offset(lower, scaled(0.1 * width), Join::MITER)?;
                for slice in current {
                    let one = std::slice::from_ref(slice);
                    if super::geometry::intersection_near(one, &lower_near)?.is_empty()
                        && !offset(one, -scaled(0.1 * width), Join::MITER)?.is_empty()
                    {
                        sharp_tails.push((slice.clone(), 0.0));
                    }
                }
            }
            // A cantilever reaches more than 3 mm from what it hangs from.
            let boundary_area = if overhangs.is_empty() {
                Vec::new()
            } else {
                grown(&lower_grown, (width - reach).max(0.0) + 0.1, Join::MITER)?
            };
            let mut cantilevers = Vec::new();
            for overhang in &overhangs {
                let boundary = super::geometry::intersection_near(
                    std::slice::from_ref(overhang),
                    &boundary_area,
                )?;
                if boundary.is_empty() {
                    continue;
                }
                if reaches_beyond(&overhang.contour.points, &boundary, scaled(3.0) as f64) {
                    cantilevers.push(overhang.clone());
                }
            }
            Ok(Found {
                overhangs,
                cantilevers,
                sharp_tails,
            })
        })
        .collect::<Result<_, _>>()?;
    // Sharp tails carry on up while they stay narrow, to 16 mm. Which
    // slices meet which on the layer below is worked out for every layer
    // at once; going up the layers is then only bookkeeping, with a
    // difference now and then.
    let meets: Vec<Meets> = (0..count)
        .into_par_iter()
        .map(|layer| -> Result<Meets, SupportError> {
            if layer == 0 {
                return Ok(Vec::new());
            }
            let lower = &printable[layer - 1];
            let lower_boxes: Vec<Option<[Coord; 4]>> = lower
                .iter()
                .map(|region| extent(std::slice::from_ref(region)))
                .collect();
            printable[layer]
                .iter()
                .map(|slice| {
                    let one = std::slice::from_ref(slice);
                    let Some([x0, y0, x1, y1]) = extent(one) else {
                        return Ok(Vec::new());
                    };
                    let mut out = Vec::new();
                    for (j, region) in lower.iter().enumerate() {
                        let Some([a, b, c, d]) = lower_boxes[j] else {
                            continue;
                        };
                        if a > x1 || c < x0 || b > y1 || d < y0 {
                            continue;
                        }
                        let met = intersection(one, std::slice::from_ref(region))?;
                        if let Some(bounds) = extent(&met) {
                            out.push((j, bounds));
                        }
                    }
                    Ok(out)
                })
                .collect()
        })
        .collect::<Result<_, _>>()?;
    // Tails by layer, as the slices they are and their heights.
    let mut tails_at: Vec<Vec<(usize, f32)>> = vec![Vec::new(); count];
    for (layer, layer_found) in found.iter().enumerate() {
        for (tail, height) in &layer_found.sharp_tails {
            if let Some(index) = printable[layer].iter().position(|slice| slice == tail) {
                tails_at[layer].push((index, *height));
            }
        }
    }
    for layer in 1..count {
        if tails_at[layer - 1].is_empty() {
            continue;
        }
        let below: Vec<ExPolygon> = tails_at[layer - 1]
            .iter()
            .map(|(j, _)| printable[layer - 1][*j].clone())
            .collect();
        let below_size = size(&below);
        let mut fresh_tails = Vec::new();
        for (i, slice) in printable[layer].iter().enumerate() {
            let met: Vec<&(usize, [Coord; 4])> = meets[layer][i]
                .iter()
                .filter(|(j, _)| tails_at[layer - 1].iter().any(|(t, _)| t == j))
                .collect();
            if met.is_empty() {
                continue;
            }
            let [x0, y0, x1, y1] = met.iter().fold(
                [Coord::MAX, Coord::MAX, Coord::MIN, Coord::MIN],
                |[a, b, c, d], (_, [e, f, g, h])| [a.min(*e), b.min(*f), c.max(*g), d.max(*h)],
            );
            if x1 - x0 > length_well_supported && y1 - y0 > length_well_supported {
                continue;
            }
            let mut height = job.thickness_of(layer) as f32;
            if let Some((_, tail_height)) = tails_at[layer - 1]
                .iter()
                .find(|(t, _)| met.iter().any(|(j, _)| j == t))
            {
                height += tail_height;
            }
            if height > sharp_tail_max_height {
                continue;
            }
            let fresh = diff(std::slice::from_ref(slice), &below)?;
            let (fx, fy) = size(&fresh);
            let grows = fx - below_size.0 > scaled(5.0) && fy - below_size.1 > scaled(5.0);
            if grows || !offset(&fresh, -scaled(5.0 * width), Join::MITER)?.is_empty() {
                continue;
            }
            fresh_tails.push((i, height));
        }
        tails_at[layer].extend(fresh_tails);
    }
    let sharp_tails: Vec<Vec<(ExPolygon, f32)>> = tails_at
        .iter()
        .enumerate()
        .map(|(layer, tails)| {
            tails
                .iter()
                .map(|(i, height)| (printable[layer][*i].clone(), *height))
                .collect()
        })
        .collect();
    // Clusters of overhangs that touch from layer to layer.
    let mut clusters: Vec<Cluster> = Vec::new();
    for (layer, layer_found) in found.iter().enumerate() {
        for (index, overhang) in layer_found.overhangs.iter().enumerate() {
            let one = std::slice::from_ref(overhang);
            let grown = offset(one, width_scaled, Join::MITER)?;
            let bounds = extent(&grown).unwrap_or([0; 4]);
            let mut joined = None;
            for (at, cluster) in clusters.iter_mut().enumerate() {
                if layer == 0 || cluster.max_layer + 1 < layer {
                    continue;
                }
                let [a, b, c, d] = cluster.bounds;
                if bounds[0] > c || bounds[2] < a || bounds[1] > d || bounds[3] < b {
                    continue;
                }
                let previous: Vec<ExPolygon> = cluster
                    .members
                    .iter()
                    .filter(|(l, _)| *l + 1 == layer)
                    .map(|(l, i)| found[*l].overhangs[*i].clone())
                    .collect();
                if previous.is_empty() || !overlaps(&previous, &grown)? {
                    continue;
                }
                cluster.members.push((layer, index));
                cluster.merged = union(&[cluster.merged.clone(), grown.clone()].concat())?;
                cluster.max_layer = cluster.max_layer.max(layer);
                cluster.bounds = [
                    a.min(bounds[0]),
                    b.min(bounds[1]),
                    c.max(bounds[2]),
                    d.max(bounds[3]),
                ];
                joined = Some(at);
                break;
            }
            let at = match joined {
                Some(at) => at,
                None => {
                    // The first of a cluster is not grown (the reference's
                    // offset is still zero then).
                    clusters.push(Cluster {
                        members: vec![(layer, index)],
                        merged: one.to_vec(),
                        bounds: extent(one).unwrap_or([0; 4]),
                        min_layer: layer,
                        max_layer: layer,
                        cantilever: false,
                    });
                    clusters.len() - 1
                }
            };
            if overlaps(one, &layer_found.cantilevers)? {
                clusters[at].cantilever = true;
            }
        }
    }
    let mut kept: Vec<Polys> = vec![Vec::new(); count];
    let sharp_tails = if settings.auto {
        sharp_tails
    } else {
        vec![Vec::new(); count]
    };
    for cluster in &clusters {
        let mut small = false;
        if settings.auto && settings.remove_small_overhang {
            let mut sharp = false;
            for layer_tails in &sharp_tails[cluster.min_layer..=cluster.max_layer] {
                let tails: Vec<ExPolygon> = layer_tails.iter().map(|t| t.0.clone()).collect();
                if overlaps(&tails, &cluster.merged)? {
                    sharp = true;
                    break;
                }
            }
            if !sharp && !cluster.cantilever {
                let eroded = offset(&cluster.merged, -width_scaled, Join::MITER)?;
                let (x, y) = size(&eroded);
                small = x < 2 * width_scaled || y < 2 * width_scaled;
            }
        }
        if !small {
            for &(layer, index) in &cluster.members {
                kept[layer].push(found[layer].overhangs[index].clone());
            }
        }
    }

    let overhangs: Vec<Overhangs> = kept
        .into_par_iter()
        .enumerate()
        .map(|(layer, mut out)| -> Result<Overhangs, SupportError> {
            // Blockers take away what they cover, grown by the collision
            // resolution (`radius_sample_resolution`, 0.2 mm), from the
            // overhangs, the cantilevers and the sharp tails.
            let blocker = job.annotations.blocker(layer);
            let blocker = if blocker.is_empty() {
                Vec::new()
            } else {
                offset(&union(blocker)?, scaled(0.2), Join::MITER)?
            };
            let mut cantilevers = if settings.auto {
                found[layer].cantilevers.clone()
            } else {
                Vec::new()
            };
            if !blocker.is_empty() {
                out = diff(&out, &blocker)?;
                cantilevers = diff(&cantilevers, &blocker)?;
            }
            if settings.critical_regions_only && settings.auto {
                // Only cantilevers, and sharp tails below.
                out = cantilevers;
            }
            // Bridges that need no support, before what is asked for by an
            // enforcer and before the sharp tails (`detect_overhangs`,
            // `remove_bridges_from_contacts`).
            let bridged = job.annotations.bridged(layer)?;
            // With none too, as in the reference, for a bridge may be of any
            // length above nought: the clipping begins a hole's outline at
            // another corner, and the tips along it are set from there.
            if !out.is_empty() && (settings.max_bridge_length > 0.0 || !bridged.is_empty()) {
                out = diff(&out, &bridged)?;
            }
            // Enforcers hold up what of the layer within them the layer
            // below does not, grown by 0.8 mm, whatever a tip is wide
            // (TreeSupport.cpp `detect_overhangs`: "a hack to make enforcers
            // work on steep overhangs", STUDIO-7538).
            let enforcer = job.annotations.enforcer(layer);
            if layer > ground && !enforcer.is_empty() {
                let enforced =
                    intersection(&diff(&printable[layer], &printable[layer - 1])?, enforcer)?;
                if !enforced.is_empty() {
                    let grown = offset(&enforced, scaled(ENFORCED), Join::MITER)?;
                    out.extend(diff(&grown, &printable[layer - 1])?);
                }
            }
            // Sharp tails get a tip every half millimetre of height.
            let tails: Polys = if layer <= ground {
                // Nothing to hold up of a part that stands on a raft.
                if job.raft.is_some() {
                    Vec::new()
                } else {
                    sharp_tails[layer].iter().map(|t| t.0.clone()).collect()
                }
            } else {
                let due: Vec<&ExPolygon> = sharp_tails[layer]
                    .iter()
                    .filter(|(_, height)| ((height * 10.0) as i64) % 5 == 0)
                    .map(|(tail, _)| tail)
                    .collect();
                let mut tails = Vec::new();
                if !due.is_empty() {
                    let lower = offset(&printable[layer - 1], scaled(0.0125), Join::MITER)?;
                    for tail in due {
                        tails.extend(diff(std::slice::from_ref(tail), &lower)?);
                    }
                }
                tails
            };
            let tails = if blocker.is_empty() {
                tails
            } else {
                diff(&tails, &blocker)?
            };
            let tails_from = out.len();
            out.extend(tails);
            // With "(manual)" supports those on the bed alone.
            let narrow = match settings.auto || layer > ground {
                true => &sharp_tails[layer],
                false => &found[layer].sharp_tails,
            };
            Ok(Overhangs {
                areas: out,
                tails_from,
                narrow: narrow.iter().map(|(slice, _)| slice.clone()).collect(),
            })
        })
        .collect::<Result<_, _>>()?;
    Ok(overhangs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SupportSettings;
    use crate::tree::geometry::rectangle;

    /// How far the layer below holds up what is over it is no whole number of
    /// units: 0.416 069 87 mm at 0.25 mm and 30 degrees, which count as 31.
    #[test]
    fn what_a_layer_holds_up_ends_on_part_of_a_unit() {
        let corner = |turn: i32| {
            let angle = std::f64::consts::TAU * f64::from(turn) / 24.0;
            Point2::from_mm(10.0 * angle.cos(), 10.0 * angle.sin())
        };
        let round = vec![ExPolygon {
            contour: edge_geom::Polygon {
                points: (0..24).map(corner).collect(),
            },
            holes: Vec::new(),
        }];
        let cap = vec![rectangle(
            scaled(-20.0),
            scaled(-20.0),
            scaled(20.0),
            scaled(20.0),
        )];
        let slices: Vec<&[ExPolygon]> = vec![&round, &round, &cap];
        let settings = SupportSettings {
            enabled: true,
            style: crate::Style::Tree,
            threshold_angle: 30.0,
            max_bridge_length: 0.0,
            ..SupportSettings::default()
        };
        let job = Job {
            slices: &slices,
            first_layer_height: 0.25,
            layer_height: 0.25,
            settings: &settings,
            gap_above: 1,
            gap_below: 1,
            air: crate::air::Air::default(),
            bed: None,
            annotations: &crate::NO_ANNOTATIONS,
            raft: None,
            nozzles: None,
        };
        let held = detect_typed(&job).unwrap();
        let sorted = |ring: &edge_geom::Polygon| {
            let mut points: Vec<_> = ring.points.iter().map(|p| (p.x, p.y)).collect();
            points.sort_unstable();
            points
        };
        let reach = |by: f64| {
            let grown = edge_clip::offset_by(&round, by, Join::Square).unwrap();
            sorted(&grown[0].contour)
        };
        assert_ne!(reach(416_069.87), reach(416_070.0));
        assert_eq!(sorted(&held[2].areas[0].holes[0]), reach(416_069.87));
    }

    /// What an enforcer asks for is grown by 0.8 mm, however wide the tips
    /// of an organic tree are.
    #[test]
    fn what_an_enforcer_asks_for_is_grown_by_as_much_for_any_tip() {
        let slab = |right: f64| vec![rectangle(0, 0, scaled(10.0 + right), scaled(10.0))];
        let layers = [slab(0.0), slab(0.0), slab(1.0)];
        let slices: Vec<&[ExPolygon]> = layers.iter().map(Vec::as_slice).collect();
        let annotations = crate::Annotations {
            enforcers: vec![Vec::new(), Vec::new(), slab(5.0)],
            ..crate::Annotations::default()
        };
        for tip in [0.8, 2.0] {
            let settings = SupportSettings {
                enabled: true,
                auto: false,
                style: crate::Style::Tree,
                tree_tip_diameter: tip,
                ..SupportSettings::default()
            };
            let job = Job {
                slices: &slices,
                first_layer_height: 0.2,
                layer_height: 0.2,
                settings: &settings,
                gap_above: 1,
                gap_below: 1,
                air: crate::air::Air::default(),
                bed: None,
                annotations: &annotations,
                raft: None,
                nozzles: None,
            };
            let held = detect_typed(&job).unwrap();
            assert_eq!(
                extent(&held[2].areas),
                Some([scaled(9.2), scaled(-0.8), scaled(11.8), scaled(10.8)])
            );
        }
    }

    #[test]
    fn a_sharp_tail_gets_tips_on_the_layers_the_reference_gives_it() {
        // A block, and beside it a needle that starts in mid-air on layer
        // 10, each layer 0.05 mm wider all round than the one below.
        let layers: Vec<Vec<ExPolygon>> = (0..60)
            .map(|layer| {
                let mut slices = vec![rectangle(0, 0, scaled(20.0), scaled(20.0))];
                if layer >= 10 {
                    let wide = scaled(0.6 + 0.05 * f64::from(layer - 10));
                    let (x, y) = (scaled(30.0), scaled(10.0));
                    slices.push(rectangle(x - wide, y - wide, x + wide, y + wide));
                }
                slices
            })
            .collect();
        let slices: Vec<&[ExPolygon]> = layers.iter().map(Vec::as_slice).collect();
        let settings = SupportSettings {
            enabled: true,
            style: crate::Style::Tree,
            ..SupportSettings::default()
        };
        let job = Job {
            slices: &slices,
            first_layer_height: 0.2,
            layer_height: 0.2,
            settings: &settings,
            gap_above: 1,
            gap_below: 1,
            air: crate::air::Air::default(),
            bed: None,
            annotations: &crate::NO_ANNOTATIONS,
            raft: None,
            nozzles: None,
        };
        let held: Vec<usize> = (detect_typed(&job).unwrap().iter().enumerate())
            .filter(|(_, held)| held.areas.len() > held.tails_from)
            .map(|(layer, _)| layer)
            .collect();
        // Where it starts, and then on every fifth layer, until 0.2 added
        // up in floats comes to a hair under 5 mm: that turn passes, and
        // from 5.6 mm on it is every fifth again. In doubles the third
        // would come at 1.6 mm.
        assert_eq!(held, [10, 15, 20, 25, 30, 38, 43, 48, 53, 58]);
    }
}
