//! Sparse fill laid once every few layers, as thick as those layers
//! together (`infill_combination`; PrintObject.cpp `combine_infill`); the
//! solid fill inside a part that is solid throughout, likewise.

use std::borrow::Cow;

use edge_clip::{ClipError, Join};
use edge_geom::{Coord, ExPolygon};

use crate::{Surface, SurfaceKind};

/// The fill a layer lays for itself and the layers under it.
#[derive(Clone, Debug, PartialEq)]
pub struct Combined {
    /// How many layers it stands for, this one included.
    pub layers: usize,
    /// Their heights together, in mm: the height its lines are laid at.
    pub thickness: f64,
    /// Where it is laid.
    pub areas: Vec<ExPolygon>,
}

/// Which layers are laid together, as the reference groups them: from
/// the first layer that is not `on_bed` up, layers are added to a group until the next would
/// bring it to `most` mm or more (with libslic3r's `EPSILON` to spare);
/// the group's sparse fill is laid on its top layer. Each entry is the
/// count of layers the layer at that index tops, 0 for none.
pub fn combination_plan(heights: &[f64], most: f64, on_bed: bool) -> Vec<usize> {
    const EPSILON: f64 = 1e-4;
    let mut plan = vec![0; heights.len()];
    let (mut height, mut count) = (0.0, 0);
    for (index, layer) in heights.iter().enumerate().skip(usize::from(on_bed)) {
        if height + layer >= most + EPSILON {
            if let Some(top) = index.checked_sub(1) {
                plan[top] = count;
            }
            (height, count) = (0.0, 0);
        }
        height += layer;
        count += 1;
    }
    if let Some(last) = plan.last_mut() {
        *last = count;
    }
    plan
}

/// What of a plate ends below its last layer: an object's uppermost layer
/// is laid with those left under it, however few (PrintObject.cpp
/// `combine_infill`, "Append lower layers (if any) to uppermost layer"),
/// where the plate's plan goes on.
#[derive(Clone, Copy)]
pub struct Endings<'a> {
    /// The last layers of the objects that are not the tallest, each once.
    pub lasts: &'a [usize],
    /// Whether a layer is the last of what stands at a point.
    pub ends: &'a dyn Fn(edge_geom::Point2, usize) -> bool,
    /// The most a line may be high, and whether the first layer lies on
    /// the bed, as for [`combination_plan`].
    pub most: f64,
    pub on_bed: bool,
}

impl Endings<'_> {
    /// The groups that end with an object and not with the plate's `plan`:
    /// their top layers and how many there are in each.
    fn groups(&self, heights: &[f64], plan: &[usize]) -> Vec<(usize, usize)> {
        (self.lasts.iter())
            .filter_map(|&last| {
                let own = combination_plan(heights.get(..=last)?, self.most, self.on_bed);
                let count = *own.last()?;
                (count > 1 && plan[last] == 0).then_some((last, count))
            })
            .collect()
    }
}

/// Takes the fill of `kind`, sparse or solid, that every layer of a group shares out of the
/// group's layers and gives it to the group's top layer to lay, thick
/// (PrintObject.cpp `combine_infill`). Under the top layer that area is
/// left empty. What is shared is kept a `clearance` off the rest of each
/// layer's sparse fill, so the thin and the thick lines do not cross;
/// a shared piece of no more than `least_area` (units squared) is not
/// worth it and stays as it was. Fill made denser below a top
/// (`reinforced`, by layer; [`crate::reinforced`]) stays on its own layer.
/// `bands`, by layer, are the bands behind light walls
/// ([`crate::band`]): laid on every layer, up to their edge.
/// An object that ends among a group's layers has those under its last for
/// a group (`endings`).
#[allow(clippy::too_many_arguments)]
pub fn combine_infill(
    layers: &mut [Vec<Surface>],
    kind: SurfaceKind,
    heights: &[f64],
    plan: &[usize],
    endings: Option<Endings<'_>>,
    reinforced: &[Vec<ExPolygon>],
    bands: &[Vec<ExPolygon>],
    (clearance, least_area): (Coord, f64),
) -> Result<Vec<Option<Combined>>, ClipError> {
    // That fill of a group: of what ends with it only, for one that
    // is an object's last.
    let taken = |surface: &Surface, ending: Option<usize>| {
        surface.kind == kind
            && ending.zip(endings).is_none_or(|(last, endings)| {
                (surface.area.contour.points.first())
                    .is_some_and(|&point| (endings.ends)(point, last))
            })
    };
    let of_kind = |surfaces: &[Surface], ending: Option<usize>| -> Vec<ExPolygon> {
        surfaces
            .iter()
            .filter(|surface| taken(surface, ending))
            .map(|surface| surface.area.clone())
            .collect()
    };
    let mut combined = vec![None; layers.len()];
    let own = endings.map_or_else(Vec::new, |endings| endings.groups(heights, plan));
    let groups = (own.into_iter().map(|(top, count)| (top, count, Some(top)))).chain(
        (plan.iter().enumerate())
            .filter(|(_, count)| **count > 1)
            .map(|(top, &count)| (top, count, None)),
    );
    for (top, count, ending) in groups {
        let group = top + 1 - count..=top;
        let mut shared = edge_clip::union_ex(&of_kind(&layers[*group.start()], ending))?;
        for index in group.clone().skip(1) {
            if shared.is_empty() {
                break;
            }
            shared = edge_clip::intersection(&of_kind(&layers[index], ending), &shared)?;
        }
        let mut own = Vec::new();
        for mask in group.clone().filter_map(|index| reinforced.get(index)) {
            if !mask.is_empty() && !shared.is_empty() {
                own.extend(edge_clip::intersection(&shared, mask)?);
            }
        }
        if !own.is_empty() {
            let own = edge_clip::offset(&edge_clip::union_ex(&own)?, clearance, Join::MITER)?;
            shared = edge_clip::difference(&shared, &own)?;
        }
        for band in group.clone().filter_map(|index| bands.get(index)) {
            if !band.is_empty() && !shared.is_empty() {
                shared = edge_clip::difference(&shared, band)?;
            }
        }
        if least_area > 0.0 {
            let units_per_mm2 = edge_geom::UNITS_PER_MM * edge_geom::UNITS_PER_MM;
            shared.retain(|area| area.area_mm2() * units_per_mm2 > least_area);
        }
        if shared.is_empty() {
            continue;
        }
        let cleared = edge_clip::offset(&shared, clearance, Join::MITER)?;
        for index in group.clone() {
            // The clearance would reach into a band.
            let clear = match bands.get(index).filter(|band| !band.is_empty()) {
                Some(band) => Cow::Owned(edge_clip::difference(&cleared, band)?),
                None => Cow::Borrowed(&cleared),
            };
            let rest = edge_clip::difference(&of_kind(&layers[index], ending), &clear)?;
            let layer = &mut layers[index];
            layer.retain(|surface| !taken(surface, ending));
            layer.extend(rest.into_iter().map(|area| Surface::new(kind, area)));
        }
        combined[top] = Some(Combined {
            layers: count,
            thickness: group.map(|index| heights[index]).sum(),
            areas: shared,
        });
    }
    Ok(combined)
}

#[cfg(test)]
mod tests {
    use super::*;
    use edge_geom::{Point2, Polygon};

    fn square(x0: f64, side: f64) -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: [(x0, 0.0), (x0 + side, 0.0), (x0 + side, side), (x0, side)]
                    .map(|(x, y)| Point2::from_mm(x, y))
                    .to_vec(),
            },
            holes: Vec::new(),
        }
    }

    #[test]
    fn layers_are_grouped_up_to_the_height_allowed() {
        // 0.2 mm layers under a 0.4 mm nozzle: two at a time; the first
        // layer stands alone, and the last group takes what is left.
        assert_eq!(
            combination_plan(&[0.2; 8], 0.4, true),
            [0, 0, 2, 0, 2, 0, 2, 1]
        );
        // Three layers of 0.1 come to 0.3, below 0.35; a fourth would not.
        assert_eq!(
            combination_plan(&[0.2, 0.1, 0.1, 0.1, 0.1, 0.1, 0.1], 0.35, true),
            [0, 0, 0, 3, 0, 0, 3]
        );
        // Nothing to group.
        assert_eq!(combination_plan(&[0.2, 0.2, 0.2], 0.2, true), [0, 1, 1]);
    }

    #[test]
    fn the_shared_sparse_fill_goes_to_the_top_layer_of_its_group() {
        let layer = |x0: f64| vec![Surface::new(SurfaceKind::Sparse, square(x0, 10.0))];
        let mut layers = vec![layer(0.0), layer(0.0), layer(2.0)];
        let heights = [0.2, 0.2, 0.2];
        let clearance = edge_geom::scaled(0.5);
        let combined = combine_infill(
            &mut layers,
            SurfaceKind::Sparse,
            &heights,
            &[0, 0, 2],
            None,
            &[],
            &[],
            (clearance, 0.0),
        )
        .unwrap();
        let top = combined[2].as_ref().unwrap();
        assert_eq!((top.layers, (top.thickness * 10.0).round()), (2, 4.0));
        // Shared: from 2 to 10 mm across.
        let area: f64 = top.areas.iter().map(ExPolygon::area_mm2).sum();
        assert!((area - 80.0).abs() < 1e-6, "{area}");
        // Each layer keeps only what lies a clearance off it.
        let left =
            |surfaces: &[Surface]| -> f64 { surfaces.iter().map(|s| s.area.area_mm2()).sum() };
        assert!(
            (left(&layers[1]) - 15.0).abs() < 1e-3,
            "{}",
            left(&layers[1])
        );
        assert!(
            (left(&layers[2]) - 15.0).abs() < 1e-3,
            "{}",
            left(&layers[2])
        );
        assert_eq!(left(&layers[0]), 100.0);
        // Fill made denser on one of them, 1 mm of it, stays there, and what
        // is left is kept a clearance off it.
        let mut again = vec![layer(0.0), layer(0.0), layer(2.0)];
        let masks = [Vec::new(), vec![square(9.0, 10.0)], Vec::new()];
        let some = combine_infill(
            &mut again,
            SurfaceKind::Sparse,
            &heights,
            &[0, 0, 2],
            None,
            &masks,
            &[],
            (clearance, 0.0),
        )
        .unwrap();
        let area: f64 = (some[2].as_ref().unwrap().areas.iter())
            .map(ExPolygon::area_mm2)
            .sum();
        assert!((area - 65.0).abs() < 1e-3, "{area}");
        // Too small a share is left alone.
        let mut again = vec![layer(0.0), layer(0.0), layer(2.0)];
        let none = combine_infill(
            &mut again,
            SurfaceKind::Sparse,
            &heights,
            &[0, 0, 2],
            None,
            &[],
            &[],
            (clearance, 1e15),
        )
        .unwrap();
        assert!(none.iter().all(Option::is_none));
        assert_eq!(left(&again[1]), 100.0);
    }

    #[test]
    fn an_objects_last_layers_are_laid_together_beside_a_taller_one() {
        // Three layers at a time; the object at 0 has six layers and a taller
        // one, at 20, eight. Its last two are laid as one, as they are alone,
        // and the taller one's as they would be without it.
        let layers = |low: usize| -> Vec<Vec<Surface>> {
            (0..8)
                .map(|layer| {
                    let mut own = vec![Surface::new(SurfaceKind::Sparse, square(20.0, 10.0))];
                    if layer < low {
                        own.push(Surface::new(SurfaceKind::Sparse, square(0.0, 10.0)));
                    }
                    own
                })
                .collect()
        };
        let heights = [0.12; 8];
        let plan = combination_plan(&heights, 0.4, true);
        assert_eq!(plan, [0, 0, 0, 3, 0, 0, 3, 1]);
        let ends = |point: Point2, layer: usize| {
            layer
                == if point.x < edge_geom::scaled(15.0) {
                    5
                } else {
                    7
                }
        };
        let endings = Endings {
            lasts: &[5],
            ends: &ends,
            most: 0.4,
            on_bed: true,
        };
        let mut made = layers(6);
        let combined = combine_infill(
            &mut made,
            SurfaceKind::Sparse,
            &heights,
            &plan,
            Some(endings),
            &[],
            &[],
            (0, 0.0),
        )
        .unwrap();
        let groups: Vec<_> = (combined.iter().enumerate())
            .filter_map(|(top, group)| group.as_ref().map(|own| (top, own.layers, own.areas.len())))
            .collect();
        assert_eq!(groups, [(3, 3, 2), (5, 2, 1), (6, 3, 1)]);
        let left: Vec<usize> = made.iter().map(Vec::len).collect();
        assert_eq!(left, [2, 0, 0, 0, 0, 0, 0, 1]);
    }
}
