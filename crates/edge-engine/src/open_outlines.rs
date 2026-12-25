//! Objects whose mesh is open by more than slicing closes.
//!
//! A cut through a mesh with a hole gives pieces of an outline, which are
//! joined over gaps under [`edge_slice::LARGEST_GAP`]. What a wider hole
//! leaves open goes round nothing, and so a whole part can be missing from
//! a print that otherwise looks right. The reference drops it without a
//! word, with only the sign at the object that its mesh has "non-manifold
//! edges" (which counts holes that do no harm the same); here the object
//! and the heights are named as well.

use edge_slice::{LARGEST_GAP, Layer};

use crate::layer_heights::LayerHeights;

/// The most stretches of an object that are named.
const NAMED: usize = 5;

/// An object that is not whole on some of its layers.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenOutlines {
    pub object: String,
    /// Whether it is a modifier of the object that is open, not the object.
    pub modifier: bool,
    /// How many layers it is on.
    pub layers: usize,
    /// From the bottom of the first of some layers in a row to the top of
    /// the last, in mm.
    pub spans: Vec<(f64, f64)>,
}

impl std::fmt::Display for OpenOutlines {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let short = |height: f64| (height * 1e4).round() / 1e4;
        let spans: Vec<String> = (self.spans.iter().take(NAMED))
            .map(|(from, to)| format!("{} to {} mm", short(*from), short(*to)))
            .collect();
        let more = match self.spans.len() > NAMED {
            true => " and higher up",
            false => "",
        };
        let (whose, lost) = match self.modifier {
            true => ("A modifier's mesh", "changes nothing"),
            false => ("Its mesh", "is not printed"),
        };
        write!(
            f,
            "Object: {}\n{whose} has a hole {LARGEST_GAP} mm wide or wider at {}{more} \
             ({} layers). An outline there can't be closed, and what it goes round {lost}. \
             Repair the model.",
            self.object,
            spans.join(", "),
            self.layers,
        )
    }
}

/// What was found of one object, by its place on the plate.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Found {
    pub(crate) place: usize,
    modifier: bool,
    layers: usize,
    spans: Vec<(f64, f64)>,
}

impl Found {
    /// What `cuts`, all of the object at `place`, leave open; `None` if
    /// nothing.
    pub(crate) fn of(
        place: usize,
        modifier: bool,
        cuts: &[Vec<Layer>],
        heights: &LayerHeights,
    ) -> Option<Found> {
        let count = cuts.iter().map(Vec::len).max().unwrap_or(0);
        let open: Vec<usize> = (0..count)
            .filter(|&at| {
                (cuts.iter()).any(|cut| cut.get(at).is_some_and(|layer| layer.open_chains > 0))
            })
            .collect();
        let spans = (open.chunk_by(|a, b| a + 1 == *b))
            .map(|run| {
                (
                    heights.bottom_of(run[0]),
                    heights.top_of(run[run.len() - 1]),
                )
            })
            .collect();
        (!open.is_empty()).then_some(Found {
            place,
            modifier,
            layers: open.len(),
            spans,
        })
    }

    pub(crate) fn named(self, object: String) -> OpenOutlines {
        OpenOutlines {
            object,
            modifier: self.modifier,
            layers: self.layers,
            spans: self.spans,
        }
    }
}
