//! The shared tool pass (MixedLayeringTower.cpp
//! `mixed_layering_shared_groups`): layers of different objects that lie
//! less than the finest layer height apart are printed in one pass of each
//! filament, so that they share their tool changes.

use edge_geom::{ExPolygon, Polygon, scaled};

const EPSILON: f64 = 1e-4;

/// One layer of the print as the grouping sees it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SharedLayer {
    pub z: f64,
    /// The objects that print a layer or a support layer there.
    pub objects: Vec<usize>,
    /// Whether an object's own layer is there, and it is not the first.
    pub groupable: bool,
    /// A group that starts here spans less than this
    /// ([`crate::Ladder::threshold`]); 0 for no group.
    pub span: f64,
}

/// For each layer, the one that anchors its group: itself where it is
/// alone. A group is a run of layers from its lowest up, holding each
/// object once, every two of which `may_share`.
pub fn shared_groups(
    layers: &[SharedLayer],
    may_share: impl Fn(usize, usize) -> bool,
) -> Vec<usize> {
    let mut anchors: Vec<usize> = (0..layers.len()).collect();
    let mut at = 0;
    while at < layers.len() {
        let anchor = &layers[at];
        let mut next = at + 1;
        if anchor.groupable && anchor.span > EPSILON {
            let mut members = anchor.objects.clone();
            while let Some(layer) = layers.get(next) {
                let joins = layer.groupable
                    && layer.z - anchor.z + EPSILON < anchor.span
                    && (layer.objects.iter()).all(|object| {
                        (members.iter())
                            .all(|member| object != member && may_share(*object, *member))
                    });
                if !joins {
                    break;
                }
                members.extend(&layer.objects);
                anchors[next] = at;
                next += 1;
            }
        }
        at = next;
    }
    anchors
}

/// How many tool changes the layers' filaments make as they stand, and
/// with each group in one pass (`mixed_layering_shared_tool_changes`).
pub fn shared_tool_changes(filaments: &[Vec<usize>], anchors: &[usize]) -> (usize, usize) {
    let count = |passes: &[Vec<usize>]| {
        let (mut changes, mut loaded) = (0, None);
        for pass in passes {
            let mut pass = pass.clone();
            pass.sort_unstable();
            pass.dedup();
            if let Some(first) = pass.iter().position(|filament| Some(*filament) == loaded) {
                pass.rotate_left(first);
            }
            for filament in pass {
                changes += usize::from(loaded.is_some_and(|loaded| loaded != filament));
                loaded = Some(filament);
            }
        }
        changes
    };
    let mut grouped: Vec<Vec<usize>> = Vec::new();
    for (at, own) in filaments.iter().enumerate() {
        match grouped.last_mut() {
            Some(group) if anchors[at] != at => group.extend(own),
            _ => grouped.push(own.clone()),
        }
    }
    (count(filaments), count(&grouped))
}

/// How far apart objects have to stand to share a pass, in mm
/// (`mixed_layering_shared_clearance`), by the widest nozzle.
pub fn shared_clearance(nozzle: f64) -> f64 {
    (3.0 * nozzle).max(2.0)
}

/// Whether two sets of outlines are `clearance` mm apart everywhere
/// (`mixed_layering_hulls_clear`).
pub fn hulls_clear(
    a: &[Polygon],
    b: &[Polygon],
    clearance: f64,
) -> Result<bool, edge_clip::ClipError> {
    let solid = |hulls: &[Polygon]| -> Vec<ExPolygon> {
        (hulls.iter())
            .map(|hull| ExPolygon {
                contour: hull.clone(),
                holes: Vec::new(),
            })
            .collect()
    };
    let round = edge_clip::Join::Round {
        tolerance: scaled(0.01),
    };
    for hull in solid(a) {
        let grown = edge_clip::offset(&[hull], scaled(clearance - EPSILON), round)?;
        if !edge_clip::intersection(&grown, &solid(b))?.is_empty() {
            return Ok(false);
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Layers from each (z, object, whether it is the object's own layer).
    fn layers(zs: &[(f64, usize, bool)]) -> Vec<SharedLayer> {
        let mut layers: Vec<SharedLayer> = Vec::new();
        for (z, object, own) in zs {
            if layers.last().is_none_or(|layer| z - layer.z > EPSILON) {
                layers.push(SharedLayer {
                    z: *z,
                    span: 0.12,
                    ..SharedLayer::default()
                });
            }
            let first = layers.len() == 1;
            if let Some(layer) = layers.last_mut() {
                layer.objects.push(*object);
                layer.groupable |= *own && !first;
            }
        }
        layers
    }

    /// The reference's "a support-only Z between two members splits the
    /// group" and "objects that may not share are never grouped".
    #[test]
    fn layers_of_different_objects_near_each_other_are_one_pass() {
        let plain = [
            (0.20, 0, true),
            (0.20, 1, true),
            (0.32, 0, true),
            (0.40, 1, true),
            (0.44, 0, true),
        ];
        assert_eq!(shared_groups(&layers(&plain), |_, _| true), [0, 1, 1, 3]);
        assert_eq!(shared_groups(&layers(&plain), |_, _| false), [0, 1, 2, 3]);
        let mut supported = plain.to_vec();
        supported.insert(3, (0.36, 1, false));
        assert_eq!(
            shared_groups(&layers(&supported), |_, _| true),
            [0, 1, 2, 3, 3]
        );
    }

    /// "The tool change count decides".
    #[test]
    fn a_group_saves_the_changes_its_layers_share() {
        let both = vec![vec![0, 1]; 5];
        assert_eq!(shared_tool_changes(&both, &[0, 1, 1, 3, 3]), (5, 3));
        let one = vec![vec![0]; 4];
        assert_eq!(shared_tool_changes(&one, &[0, 1, 1, 3]), (0, 0));
        let (without, with) =
            shared_tool_changes(&[vec![0, 1], vec![1], vec![1], vec![1]], &[0, 1, 1, 3]);
        assert_eq!(without, with);
    }

    /// "The clearance between object footprints".
    #[test]
    fn objects_share_from_the_clearance_on() {
        let square = |x: f64, y: f64, side: f64| Polygon {
            points: [(0.0, 0.0), (side, 0.0), (side, side), (0.0, side)]
                .map(|(dx, dy)| edge_geom::Point2 {
                    x: scaled(x + dx),
                    y: scaled(y + dy),
                })
                .to_vec(),
        };
        assert_eq!(shared_clearance(0.4), 2.0);
        assert!((shared_clearance(0.8) - 2.4).abs() < 1e-9);
        let clear = |x: f64, y: f64| {
            hulls_clear(&[square(0.0, 0.0, 20.0)], &[square(x, y, 20.0)], 2.0).unwrap()
        };
        assert!(!clear(21.0, 0.0) && !clear(20.0, 0.0) && !clear(21.0, 21.0));
        assert!(clear(22.01, 0.0) && clear(25.0, 0.0) && clear(21.5, 21.5));
    }
}
