//! Printable objects made from the outline of a picture ("Image to
//! object"): a cookie cutter, a box with a lid and a clicker, a body for a
//! keyboard switch with its cap. A port of the C++ slicer's
//! `OutlineObjects`, `ImageObjectRecipe` and of what they need of
//! `ImageTrace` (all in libslic3r).
//!
//! The way of a picture: [`picture`] reads it and makes it smaller,
//! [`trace`] turns it into flat shapes, one for each colour, and
//! [`silhouette`] into the one shape, in mm, that [`cutter`], [`boxes`] and
//! [`clicker`] build on. Every object is a stack of bands, flat shapes
//! raised between two heights ([`bands`]), united into one closed mesh.
//! [`recipe`] is what is kept with the objects in a project, so that they
//! can be made anew with other settings. [`levels`] makes the traced colours
//! themselves parts ("Trace to shapes"), each a drawing to be raised.
//!
//! Nothing here depends on threads: the same picture and settings give the
//! same bytes.

pub mod bands;
pub mod boxes;
pub mod clicker;
pub mod cutter;
pub mod levels;
mod palette;
pub mod picture;
pub mod recipe;
mod shapes;
pub mod silhouette;
pub mod trace;

use edge_geom::ExPolygon;
use edge_mesh::Mesh;

/// Something to tell the user: a message id of the C++ slicer's catalog
/// with `%1%`, `%2%` for what is filled in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    pub id: &'static str,
    pub with: Vec<String>,
}

impl Said {
    pub fn of(id: &'static str) -> Self {
        Self {
            id,
            with: Vec::new(),
        }
    }

    /// The words of `id`, or of its translation, filled in.
    pub fn fill(&self, words: &str) -> String {
        let mut out = words.to_owned();
        for (at, with) in self.with.iter().enumerate() {
            out = out.replace(&format!("%{}%", at + 1), with);
        }
        out
    }
}

impl std::fmt::Display for Said {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.fill(self.id))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum OutlineError {
    /// Why there is nothing: for the user.
    #[error("{0}")]
    Said(Said),
    #[error(transparent)]
    Clip(#[from] edge_clip::ClipError),
    #[error(transparent)]
    Heal(#[from] edge_text::TextError),
}

impl OutlineError {
    pub(crate) fn said(id: &'static str) -> Self {
        Self::Said(Said::of(id))
    }
}

/// One closed mesh of an object, in mm (`OutlinePart`).
#[derive(Clone, Debug)]
pub struct Part {
    pub name: String,
    pub mesh: Mesh,
    /// The colour level the part shows; none for the body of the object.
    pub level: Option<usize>,
}

/// One printable object (`OutlineObject`). Its parts share one frame, and
/// it stands on z = 0 the way it is printed.
#[derive(Clone, Debug)]
pub struct Object {
    pub name: String,
    pub parts: Vec<Part>,
}

/// What was made, and what there is to say about it. Of a box and a
/// clicker the base or body comes first, the lid or cap after it.
#[derive(Clone, Debug)]
pub struct Made {
    pub objects: Vec<Object>,
    /// Whether every stack of bands became one mesh. Where not, its bands
    /// stand on each other as shells of their own, which slices the same.
    pub joined: bool,
    pub warnings: Vec<Said>,
}

/// Shapes for each colour level.
pub type Levels = [Vec<ExPolygon>];
