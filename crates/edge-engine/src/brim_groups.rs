//! Which parts of an object stand together: how wide an automatic brim is
//! goes by each group of parts that touch, not by the whole object, so that
//! a thin post beside a broad block has the brim it needs
//! (PrintObjectSlice.cpp `groupingVolumesForBrim`, `groupingVolumes`,
//! `doesVolumeIntersect`, `reGroupingLayerPolygons`).

use edge_3mf::Body;
use edge_adhesion::Group;
use edge_clip::{ClipError, Join};
use edge_geom::{ExPolygon, scaled};
use rayon::prelude::*;

/// Parts closer than twice this, in mm, touch.
const NEAR: f64 = 0.05;

/// The part as it is cut by itself.
fn alone(body: &Body) -> edge_slice::Body<'_> {
    edge_slice::Body {
        solid: &body.solid,
        negative: None,
        filament: 1,
        cut: body.cut.as_ref().map(|cut| (cut, None)),
    }
}

/// The groups of `parts`, the parts of one object, that touch on any of the
/// layers cut at `planes`, or on two that follow each other, each with what of `footprint`, the object's first
/// layer, is its own. Empty where all of them stand together.
/// `material` gives what a part is made of, of those that stand on the bed.
pub(crate) fn groups(
    parts: &[&Body],
    footprint: &[ExPolygon],
    planes: &[f64],
    making: edge_slice::Making,
    material: impl Fn(&Body) -> Option<String>,
) -> Result<Vec<Group>, ClipError> {
    let boxes: Vec<([f32; 3], [f32; 3])> = (parts.iter())
        .map(|part| part.solid.bounds().unwrap_or(([0.0; 3], [0.0; 3])))
        .collect();
    // Those whose boxes come as near as that, on one layer or on two that
    // follow each other: the first layer cut and the one after the last.
    let layers: Vec<(usize, usize)> = (boxes.iter())
        .map(|(low, high)| {
            let below = |z: f32| planes.partition_point(|plane| *plane < f64::from(z));
            (below(low[2]), below(high[2]))
        })
        .collect();
    let near = 2.0 * NEAR as f32;
    let meet = |one: usize, other: usize| {
        let ((low, high), (its_low, its_high)) = (boxes[one], boxes[other]);
        let ((from, to), (its_from, its_to)) = (layers[one], layers[other]);
        from <= its_to
            && its_from <= to
            && (0..2).all(|axis| {
                low[axis] - near <= its_high[axis] && its_low[axis] - near <= high[axis]
            })
    };
    let pairs: Vec<(usize, usize)> = (0..parts.len())
        .flat_map(|one| (one + 1..parts.len()).map(move |other| (one, other)))
        .filter(|(one, other)| meet(*one, *other))
        .collect();
    // Each part's outlines, grown by [`NEAR`]: on every layer where it may
    // touch another, or else on the first alone.
    let cuts: Vec<Vec<Vec<ExPolygon>>> = (parts.par_iter().enumerate())
        .map(|(at, part)| {
            let all = pairs
                .iter()
                .any(|(one, other)| [*one, *other].contains(&at));
            let planes = &planes[..if all { planes.len() } else { 1 }];
            (edge_slice::slice_regions(&[alone(part)], planes, making)?.iter())
                .map(|layer| edge_clip::offset(&layer.regions, scaled(NEAR), Join::MITER))
                .collect()
        })
        .collect::<Result<_, ClipError>>()?;
    // The first part of the group each is in.
    let mut group: Vec<usize> = (0..parts.len()).collect();
    for (one, other) in pairs {
        if group[one] == group[other] {
            continue;
        }
        for (at, own) in cuts[one]
            .iter()
            .enumerate()
            .filter(|(_, own)| !own.is_empty())
        {
            let theirs = cuts[other].iter().skip(at.saturating_sub(1));
            let mut touch = false;
            for theirs in theirs.take(if at > 0 { 3 } else { 2 }) {
                touch |= !theirs.is_empty() && !edge_clip::intersection(own, theirs)?.is_empty();
            }
            if !touch {
                continue;
            }
            let (keep, give) = (group[one].min(group[other]), group[one].max(group[other]));
            for of in group.iter_mut().filter(|of| **of == give) {
                *of = keep;
            }
            break;
        }
    }
    let mut heads = group.clone();
    heads.sort_unstable();
    heads.dedup();
    if heads.len() < 2 {
        return Ok(Vec::new());
    }
    let mut found: Vec<Group> = (heads.iter())
        .map(|head| {
            let own = || (0..parts.len()).filter(|at| group[*at] == *head);
            let low = own().map(|at| boxes[at].0[2]).fold(f32::MAX, f32::min);
            let high = own().map(|at| boxes[at].1[2]).fold(f32::MIN, f32::max);
            Group {
                footprint: Vec::new(),
                height: f64::from(high - low),
                materials: own().filter_map(|at| material(parts[at])).collect(),
            }
        })
        .collect();
    // An island is the group's that has most of it.
    for island in footprint {
        let one = std::slice::from_ref(island);
        let mut most = (0.0, 0);
        for (place, head) in heads.iter().enumerate() {
            let mut area = 0.0;
            for at in (0..parts.len()).filter(|at| group[*at] == *head) {
                let first = cuts[at].first().map_or(&[][..], Vec::as_slice);
                if !first.is_empty() {
                    let shared = edge_clip::intersection(one, first)?;
                    area += shared.iter().map(ExPolygon::area_mm2).sum::<f64>();
                }
            }
            if area > most.0 {
                most = (area, place);
            }
        }
        found[most.1].footprint.push(island.clone());
    }
    found.retain(|group| !group.footprint.is_empty());
    Ok(found)
}

#[cfg(test)]
mod tests {
    use edge_mesh::{Mesh, primitives::cuboid};

    use super::*;

    fn part(low: [f32; 3], high: [f32; 3], filament: usize) -> Body {
        Body {
            solid: Mesh::from_triangle_soup(cuboid(low, high)),
            negative: None,
            filament,
            given: true,
            of_object: None,
            part: None,
            object: Some(0),
            cut: None,
            negative_cut: None,
        }
    }

    #[test]
    fn parts_that_touch_on_any_layer_stand_together() {
        let parts = [
            part([0.0, 0.0, 0.0], [20.0, 20.0, 2.0], 1),
            part([25.0, 0.0, 0.0], [26.0, 10.0, 30.0], 2),
            // On top of the first, and beside a post of its own.
            part([5.0, 5.0, 2.0], [10.0, 40.0, 8.0], 3),
            part([5.0, 40.05, 0.0], [10.0, 45.0, 6.0], 1),
        ];
        let planes: Vec<f64> = (0..150).map(|at| 0.1 + 0.2 * f64::from(at)).collect();
        let making = edge_slice::Making::from(scaled(0.049));
        let bodies: Vec<edge_slice::Body<'_>> = parts.iter().map(alone).collect();
        let first = edge_slice::slice_regions(&bodies, &planes[..1], making).unwrap();
        let all: Vec<&Body> = parts.iter().collect();
        let on_bed = |part: &Body| {
            (part.solid.bounds().unwrap().0[2] < 0.2).then(|| part.filament.to_string())
        };
        let made = groups(&all, &first[0].regions, &planes, making, on_bed).unwrap();
        let told: Vec<(usize, f64, Vec<String>)> = (made.iter())
            .map(|group| (group.footprint.len(), group.height, group.materials.clone()))
            .collect();
        let named = |all: &[&str]| all.iter().map(|one| (*one).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            told,
            [(2, 8.0, named(&["1", "1"])), (1, 30.0, named(&["2"]))]
        );
        assert!((made[1].footprint[0].area_mm2() - 10.0).abs() < 0.01);
        // All that touch are the object, and need no groups.
        let one = groups(
            &[&parts[0], &parts[2]],
            &first[0].regions,
            &planes,
            making,
            on_bed,
        );
        assert!(one.unwrap().is_empty());
    }
}
