//! What can be measured on a model: the points, edges, circles and faces
//! of a mesh, found where the pointer is (`Surface`), the distances and
//! angles between two of them (`measure`), and how one part is moved or
//! turned to meet another (`mate`, `fit`). A port of libslic3r/Measure.cpp,
//! of the moves of Gizmos/GLGizmoMeasure.cpp and GLGizmoAssembly.cpp and of
//! UltraFitGeometry.hpp.

pub mod auto_fit;
mod between;
mod feature;
pub mod fit;
pub mod mate;
mod stretch;
mod surface;
pub mod vec3;

pub use between::{Angle, Measurement, Span, in_front, measure};
pub use feature::{Edge, Face, FaceKind, Feature};
pub use stretch::stretch;
pub use surface::{Pick, Surface};
pub use vec3::{Vec3, distance, parallel};
