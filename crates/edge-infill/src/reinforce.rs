//! Sparse fill made denser right below top shells (`under_top_infill_*`;
//! Fill/UnderTopInfill.hpp, PrintObject.cpp `prepare_under_top_infill`).

use edge_clip::{ClipError, Join};
use edge_geom::{Coord, ExPolygon, scaled};

use crate::{Surface, SurfaceKind};

/// What an object asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reinforcement {
    /// How many layers under each top shell are made denser.
    pub layers: usize,
    /// The density they get, from 0 to 1.
    pub density: f64,
    /// Only below the object's highest top surface.
    pub topmost: bool,
    /// Tops nowhere wider than this, in mm, are passed over.
    pub min_width: f64,
}

/// An object's fill on one layer, of all its regions.
#[derive(Clone, Debug, Default)]
pub struct Column<'a> {
    /// Tops with a shell below them and fill of their own.
    pub tops: Vec<ExPolygon>,
    pub solid: Vec<ExPolygon>,
    /// Sparse fill that can be made denser, and that of it which is as
    /// dense already.
    pub sparse: Vec<ExPolygon>,
    pub dense: Vec<ExPolygon>,
    /// The widest spacing of its lines, in mm.
    pub spacing: f64,
    /// The outline that covers what is below; none where the layer is
    /// walls alone, which hide no floor beneath them.
    pub outline: Option<&'a [ExPolygon]>,
}

/// Where each layer's sparse fill is made denser, given the object's
/// layers from the bed up.
///
/// The layers are gone through once from the top down. Ground is in a top
/// shell from an exposed top on for as long as it is solid, and then for
/// so many layers of sparse fill in a band below it: neither a gap nor
/// solid fill further down starts a band again. A layer that is dense
/// enough already counts as one of the band's.
pub fn reinforced(
    layers: &[Column<'_>],
    how: &Reinforcement,
) -> Result<Vec<Vec<ExPolygon>>, ClipError> {
    let mut masks = vec![Vec::new(); layers.len()];
    if how.layers == 0 {
        return Ok(masks);
    }
    let half_width = scaled(0.5 * how.min_width);
    let mut shell: Vec<ExPolygon> = Vec::new();
    let mut bands: Vec<(usize, Vec<ExPolygon>)> = Vec::new();
    let mut seen = false;
    for (index, layer) in layers.iter().enumerate().rev() {
        let mut solid = layer.solid.clone();
        // A top another part covers carries a shell on, but starts none.
        solid.extend(layer.tops.iter().cloned());
        let mut tops = if how.topmost && seen {
            Vec::new()
        } else {
            layer.tops.clone()
        };
        if let Some(above) = layers.get(index + 1).and_then(|above| above.outline)
            && !tops.is_empty()
        {
            tops = edge_clip::difference(&tops, above)?;
        }
        if half_width > 0 && !tops.is_empty() {
            tops = edge_clip::opening(&tops, half_width, Join::MITER)?;
        }
        seen |= !tops.is_empty();
        if !shell.is_empty() {
            let still = edge_clip::intersection(&shell, &solid)?;
            bands.push((how.layers, std::mem::replace(&mut shell, still)));
        }
        shell.extend(tops);

        let mut mask = Vec::new();
        for (left, area) in &mut bands {
            *area = edge_clip::intersection(area, &layer.sparse)?;
            *left -= 1;
            mask.extend(area.iter().cloned());
        }
        bands.retain(|(left, area)| *left > 0 && !area.is_empty());
        if mask.is_empty() {
            continue;
        }
        // On a slope the bands come as slivers: gaps too narrow for a line
        // of their own at that density are closed, over sparse fill alone.
        let gap: Coord = scaled(0.5 * layer.spacing / how.density);
        mask =
            edge_clip::intersection(&edge_clip::closing(&mask, gap, Join::MITER)?, &layer.sparse)?;
        if !layer.dense.is_empty() {
            mask = edge_clip::difference(&mask, &layer.dense)?;
        }
        masks[index] = mask;
    }
    Ok(masks)
}

/// What of a layer is laid as it was, and the sparse fill laid denser.
pub type Split = (Vec<Surface>, Vec<Surface>);

/// A layer's surfaces with its sparse fill split by `mask` (Fill.cpp
/// `group_fills`). None where no sparse fill lies in it.
pub fn split_reinforced(
    surfaces: &[Surface],
    mask: &[ExPolygon],
) -> Result<Option<Split>, ClipError> {
    if mask.is_empty() {
        return Ok(None);
    }
    let (sparse, mut rest): (Vec<Surface>, Vec<Surface>) =
        (surfaces.iter().cloned()).partition(|surface| surface.kind == SurfaceKind::Sparse);
    let sparse: Vec<ExPolygon> = sparse.into_iter().map(|surface| surface.area).collect();
    if sparse.is_empty() {
        return Ok(None);
    }
    let dense = edge_clip::intersection(&sparse, mask)?;
    if dense.is_empty() {
        return Ok(None);
    }
    let of = |areas: Vec<ExPolygon>| {
        (areas.into_iter()).map(|area| Surface::new(SurfaceKind::Sparse, area))
    };
    rest.extend(of(edge_clip::difference(&sparse, mask)?));
    Ok(Some((rest, of(dense).collect())))
}

#[cfg(test)]
mod tests {
    use edge_geom::{Point2, Polygon};

    use super::*;

    fn block(x0: f64, x1: f64) -> Vec<ExPolygon> {
        vec![ExPolygon {
            contour: Polygon {
                points: [(x0, 0.0), (x1, 0.0), (x1, 10.0), (x0, 10.0)]
                    .map(|(x, y)| Point2::from_mm(x, y))
                    .to_vec(),
            },
            holes: Vec::new(),
        }]
    }

    const HOW: Reinforcement = Reinforcement {
        layers: 2,
        density: 0.4,
        topmost: false,
        min_width: 0.0,
    };

    /// Each mask's ends along x, in mm.
    fn spans(masks: &[Vec<ExPolygon>]) -> Vec<Vec<(f64, f64)>> {
        (masks.iter())
            .map(|mask| {
                (mask.iter())
                    .map(|area| {
                        let xs = area.contour.points.iter().map(|p| edge_geom::unscaled(p.x));
                        (
                            xs.clone().fold(f64::MAX, f64::min),
                            xs.fold(f64::MIN, f64::max),
                        )
                    })
                    .collect()
            })
            .collect()
    }

    /// A part 30 mm wide, its right 20 mm three layers higher: a shell of
    /// a top and one solid layer on each step, sparse fill below.
    fn stepped(outlines: &[Vec<ExPolygon>; 9]) -> Vec<Column<'_>> {
        let sparse = |areas: Vec<ExPolygon>| Column {
            sparse: areas,
            spacing: 0.4,
            ..Column::default()
        };
        let mut layers = vec![sparse(block(0.0, 30.0)); 9];
        layers[4] = Column {
            solid: block(0.0, 10.0),
            ..sparse(block(10.0, 30.0))
        };
        layers[5] = Column {
            tops: block(0.0, 10.0),
            ..sparse(block(10.0, 30.0))
        };
        layers[6] = sparse(block(10.0, 30.0));
        layers[7] = Column {
            solid: block(10.0, 30.0),
            ..Column::default()
        };
        layers[8] = Column {
            tops: block(10.0, 30.0),
            ..Column::default()
        };
        for (layer, outline) in layers.iter_mut().zip(outlines) {
            layer.outline = Some(outline);
        }
        layers
    }

    fn outlines() -> [Vec<ExPolygon>; 9] {
        std::array::from_fn(|index| block(if index > 5 { 10.0 } else { 0.0 }, 30.0))
    }

    #[test]
    fn sparse_fill_is_made_denser_below_each_shell_and_no_further() {
        let outlines = outlines();
        let layers = stepped(&outlines);
        let none = Vec::new;
        // Two layers below the high shell, on 5 and 6, and two below the
        // low one, on 2 and 3.
        let (low, high) = (vec![(0.0, 10.0)], vec![(10.0, 30.0)]);
        assert_eq!(
            spans(&reinforced(&layers, &HOW).unwrap()),
            [
                none(),
                none(),
                low.clone(),
                low,
                none(),
                high.clone(),
                high.clone(),
                none(),
                none()
            ]
        );
        // Only below the highest; or below those wide enough.
        for how in [
            Reinforcement {
                topmost: true,
                ..HOW
            },
            Reinforcement {
                min_width: 10.5,
                ..HOW
            },
        ] {
            // The higher top is 20 mm by 10, no wider than 10.
            let found = spans(&reinforced(&layers, &how).unwrap());
            let expected = if how.topmost { high.clone() } else { none() };
            assert_eq!(found[5], expected);
            assert_eq!(found[2], none());
        }
        let nothing = Reinforcement { layers: 0, ..HOW };
        assert!((reinforced(&layers, &nothing).unwrap().iter()).all(Vec::is_empty));
    }

    #[test]
    fn a_band_ends_at_a_void_and_counts_what_is_dense_already() {
        let outlines = outlines();
        // A void 4 mm wide right under the high shell: the band has a hole
        // there on the layer below it as well.
        let mut layers = stepped(&outlines);
        layers[6].sparse = [block(10.0, 14.0), block(18.0, 30.0)].concat();
        let mut found = spans(&reinforced(&layers, &HOW).unwrap());
        found[5].sort_by(|a, b| a.0.total_cmp(&b.0));
        assert_eq!(found[5], [(10.0, 14.0), (18.0, 30.0)]);
        // A gap of 0.9 mm holds no line at 40 %, a millimetre apart: it is
        // closed where there is sparse fill in it.
        layers[6].sparse = [block(10.0, 14.0), block(14.9, 30.0)].concat();
        let mut found = spans(&reinforced(&layers, &HOW).unwrap());
        found[6].sort_by(|a, b| a.0.total_cmp(&b.0));
        assert_eq!(found[5], [(10.0, 30.0)]);
        assert_eq!(found[6], [(10.0, 14.0), (14.9, 30.0)]);
        // The first layer of the band dense already: one more is made so.
        let mut layers = stepped(&outlines);
        layers[6].dense = block(10.0, 30.0);
        let found = spans(&reinforced(&layers, &HOW).unwrap());
        assert_eq!(found[6], []);
        assert_eq!(found[5], [(10.0, 30.0)]);
        assert_eq!(found[4], []);
    }

    #[test]
    fn only_sparse_fill_is_split() {
        let of = |kind, x0, x1| Surface::new(kind, block(x0, x1).remove(0));
        let layer = [
            of(SurfaceKind::Sparse, 0.0, 10.0),
            of(SurfaceKind::InternalSolid, 10.0, 20.0),
        ];
        let (rest, dense) = split_reinforced(&layer, &block(6.0, 15.0))
            .unwrap()
            .unwrap();
        let areas = |surfaces: &[Surface]| -> Vec<(SurfaceKind, f64)> {
            (surfaces.iter())
                .map(|surface| (surface.kind, surface.area.area_mm2().round()))
                .collect()
        };
        assert_eq!(areas(&dense), [(SurfaceKind::Sparse, 40.0)]);
        assert_eq!(
            areas(&rest),
            [
                (SurfaceKind::InternalSolid, 100.0),
                (SurfaceKind::Sparse, 60.0)
            ]
        );
        assert!(
            split_reinforced(&layer, &block(12.0, 15.0))
                .unwrap()
                .is_none()
        );
    }
}
