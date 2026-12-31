//! "Split to fit the printer": where a model too large for the printer is
//! cut into parts that each fit it, on a grid of planes along the axes
//! (libslic3r/SplitToVolume.cpp, SplitLabels.cpp).
//!
//! [`plan`] works on plain values, a mesh as it stands in the scene, the
//! box a part may take ([`usable`]) and the options, and says everything
//! there is to know before a cut is made: the planes, moved to a better
//! place to cut where asked ([`adjust`]); the sections (cells of the grid)
//! and the pieces of material in each; the faces where two pieces meet,
//! with the dowels that join them and the labels that tell them apart; and
//! what to warn about. Carrying it out is `edge-engine`'s, which has the
//! objects, their paint and their settings.
//!
//! The same mesh and options give the same plan, at any thread count.

mod adjust;
mod dowels;
mod labels;
mod outline;
mod pieces;
mod plan;
mod pose;
mod section;
#[cfg(test)]
mod tests;
mod usable;

pub use adjust::{Adjusted, SectionCost, Weights, section_cost};
pub use dowels::{
    DowelKind, DowelOptions, DowelShape, Fit, ManualRefusal, ManualSite, Site, pick_sites,
};
pub use labels::{
    Label, LabelOptions, LabelStyle, label_lines, label_mesh, label_pattern_shapes,
    label_text_shapes,
};
pub use outline::extents;
pub use pieces::{Mate, Piece, nudged_off};
pub use plan::{
    CONTACT_HEIGHT, Error, Face, LARGEST_GRID, LEAST_CONTACT_AREA, Layout, Options, Part,
    PinnedPlane, Plan, Plane, Warning, plan,
};
pub use pose::{LaidFlat, PickTarget, lay_flat, overhang_area, pick};
pub use section::contact_area;
pub use usable::{PrinterVolume, Usable, usable};

/// Two positions closer than this are one (mm).
pub(crate) const POS_EPS: f64 = 1e-6;

/// A cell of the grid: its number along each axis, from 0.
pub type Cell = [usize; 3];

/// A box in mm, empty until something is put in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Box3 {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl Default for Box3 {
    fn default() -> Self {
        Self {
            min: [f64::INFINITY; 3],
            max: [f64::NEG_INFINITY; 3],
        }
    }
}

impl Box3 {
    pub fn add(&mut self, p: [f64; 3]) {
        for (a, x) in p.into_iter().enumerate() {
            self.min[a] = self.min[a].min(x);
            self.max[a] = self.max[a].max(x);
        }
    }

    pub fn join(&mut self, other: &Box3) {
        for a in 0..3 {
            self.min[a] = self.min[a].min(other.min[a]);
            self.max[a] = self.max[a].max(other.max[a]);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.min[0] > self.max[0]
    }

    /// Its three sides; nothing for an empty box.
    pub fn size(&self) -> [f64; 3] {
        if self.is_empty() {
            return [0.0; 3];
        }
        std::array::from_fn(|a| self.max[a] - self.min[a])
    }

    pub fn centre(&self) -> [f64; 3] {
        std::array::from_fn(|a| 0.5 * (self.min[a] + self.max[a]))
    }

    /// Whether the boxes come within `gap` of each other.
    pub fn touches(&self, other: &Box3, gap: f64) -> bool {
        !self.is_empty()
            && !other.is_empty()
            && (0..3)
                .all(|a| self.max[a] >= other.min[a] - gap && other.max[a] >= self.min[a] - gap)
    }

    pub fn holds(&self, p: [f64; 3], gap: f64) -> bool {
        !self.is_empty() && (0..3).all(|a| p[a] >= self.min[a] - gap && p[a] <= self.max[a] + gap)
    }
}

pub(crate) fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|k| a[k] - b[k])
}

pub(crate) fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(crate) fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn norm(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

/// `a + (b - a) t`.
pub(crate) fn between(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)
}
