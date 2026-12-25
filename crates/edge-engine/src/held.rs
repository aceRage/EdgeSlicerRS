//! What of a layer holds up the walls on the one above: all of it but the
//! parts too thin for a line to have been laid in them
//! (`edge_perimeter::printable_slices`). The walls are laid by it, and what
//! writes them tells by it which hang over air.

use std::collections::BTreeMap;

use edge_geom::ExPolygon;
use rayon::prelude::*;

/// What holds up each of a list of entries, worked out once for those that
/// lie on the same and go by the same width.
pub(crate) struct Held {
    made: Vec<Option<Vec<ExPolygon>>>,
    /// Which of those each entry has.
    of: Vec<Option<usize>>,
}

impl Held {
    /// Of entries by slot and what lies under them, and how thin a part each
    /// slot's walls leave out, in mm; None for a slot whose walls are not
    /// looked at for what holds them up.
    pub(crate) fn of(
        entries: &[(usize, &[ExPolygon])],
        unprintable: &[Option<f64>],
    ) -> Result<Self, edge_perimeter::Error> {
        let mut places: BTreeMap<(usize, usize, u64), usize> = BTreeMap::new();
        let mut asked: Vec<(&[ExPolygon], f64)> = Vec::new();
        let of = (entries.iter())
            .map(|(slot, beneath)| {
                let width = (unprintable.get(*slot).copied().flatten())?;
                if beneath.is_empty() {
                    return None;
                }
                let kept = (beneath.as_ptr().addr(), beneath.len(), width.to_bits());
                Some(*places.entry(kept).or_insert_with(|| {
                    asked.push((beneath, width));
                    asked.len() - 1
                }))
            })
            .collect();
        let made = (asked.into_par_iter())
            .map(|(beneath, width)| edge_perimeter::printable_slices(beneath, width))
            .collect::<Result<_, _>>()?;
        Ok(Self { made, of })
    }

    /// What holds up the entry's walls, where that is not all that lies
    /// under it.
    pub(crate) fn under(&self, entry: usize) -> Option<&[ExPolygon]> {
        self.made[(*self.of.get(entry)?)?].as_deref()
    }
}
