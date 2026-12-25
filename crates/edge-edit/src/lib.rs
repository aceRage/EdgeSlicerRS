//! A mesh edited by its faces and edges, as the reference's "Edit" tool
//! does (MeshEdit.cpp): a face or a chain of edges found from the
//! triangle under the pointer, a face pushed or pulled along the way it
//! faces, and edges given a chamfer or a rounding.
//!
//! Everything is seen as the part stands in the scene: angles, distances
//! and widths are those of the part as it is scaled there, where the
//! reference takes them in the part's own frame. The mesh that comes back
//! is in the part's own frame again.

mod bevel;
mod push;
mod select;

#[cfg(test)]
mod tests;

pub use bevel::{Bevel, BevelError, Beveled, MOST_SEGMENTS, bevel};
pub use edge_measure::distance;
pub use push::{PushError, push};
pub use select::{Chain, Grow, Region, Seen};
