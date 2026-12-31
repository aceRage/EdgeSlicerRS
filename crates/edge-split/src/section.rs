//! What a plane of the grid cuts through.

use edge_geom::ExPolygon;
use edge_mesh::Mesh;
use edge_slice::SlicingMode;

use crate::{Error, outline, plan::CONTACT_HEIGHT};

/// The smallest face worth calling a cut face (mm²; `MIN_FACE_AREA`).
pub(crate) const LEAST_FACE: f64 = 1e-2;

/// The axes a plane across `axis` is drawn in: the mesh turned so that the
/// axis is up, which keeps outlines anticlockwise.
pub(crate) const fn u_axis(axis: usize) -> usize {
    (axis + 1) % 3
}

pub(crate) const fn v_axis(axis: usize) -> usize {
    (axis + 2) % 3
}

/// The mesh cut across `axis` at every height, which must be in order
/// (`slice_mesh_ex` over `axis_to_z`; heights in single precision, as there).
pub(crate) fn sections(
    mesh: &Mesh,
    axis: usize,
    heights: &[f64],
) -> Result<Vec<Vec<ExPolygon>>, Error> {
    if heights.is_empty() {
        return Ok(Vec::new());
    }
    let turned;
    let mesh = if axis == 2 {
        mesh
    } else {
        turned = Mesh {
            vertices: mesh
                .vertices
                .iter()
                .map(|v| [v[u_axis(axis)], v[v_axis(axis)], v[axis]])
                .collect(),
            triangles: mesh.triangles.clone(),
        };
        &turned
    };
    let heights: Vec<f64> = heights.iter().map(|z| f64::from(*z as f32)).collect();
    edge_slice::slice(mesh, &heights)
        .into_iter()
        .map(|layer| Ok(SlicingMode::Regular.regions(layer.polygons)?))
        .collect()
}

/// The part of a section inside a rectangle.
pub(crate) fn inside(section: &[ExPolygon], rect: [[f64; 2]; 2]) -> Result<Vec<ExPolygon>, Error> {
    if section.is_empty() {
        return Ok(Vec::new());
    }
    Ok(edge_clip::intersection(
        section,
        &[outline::rectangle(rect)],
    )?)
}

/// Sections across one axis at many heights, found again by height
/// (`AxisSections`).
pub(crate) struct Stack {
    heights: Vec<f32>,
    pub slices: Vec<Vec<ExPolygon>>,
    /// The material of each, in mm².
    pub areas: Vec<f64>,
}

impl Stack {
    pub fn new(mesh: &Mesh, axis: usize, heights: &[f64]) -> Result<Self, Error> {
        let mut heights: Vec<f32> = heights.iter().map(|z| *z as f32).collect();
        heights.sort_by(f32::total_cmp);
        heights.dedup();
        let at: Vec<f64> = heights.iter().map(|z| f64::from(*z)).collect();
        let slices = sections(mesh, axis, &at)?;
        let areas = slices
            .iter()
            .map(|slice| {
                slice
                    .iter()
                    .map(ExPolygon::area_mm2)
                    .filter(|area| *area >= LEAST_FACE)
                    .sum()
            })
            .collect();
        Ok(Self {
            heights,
            slices,
            areas,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.heights.is_empty()
    }

    pub fn index(&self, z: f64) -> usize {
        self.heights
            .partition_point(|h| *h < z as f32)
            .min(self.heights.len() - 1)
    }
}

/// What a mesh would stand on if it were let down as it is: its section
/// [`CONTACT_HEIGHT`] over its lowest point, in mm² (`contact_area_of`).
pub fn contact_area(mesh: &Mesh) -> Result<f64, Error> {
    let Some((lo, hi)) = mesh.bounds() else {
        return Ok(0.0);
    };
    let (lo, hi) = (f64::from(lo[2]), f64::from(hi[2]));
    let cut = sections(mesh, 2, &[lo + CONTACT_HEIGHT.min(0.5 * (hi - lo))])?;
    Ok(cut.first().map_or(0.0, |cut| outline::area(cut)))
}
