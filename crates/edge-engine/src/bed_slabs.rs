//! What a plate's nozzles of two sizes lay on the bed where the first layer
//! is too thin for the larger: a slab of several layers in its place
//! ([`crate::slabs::Printed::bed`]), up to whose top the filament prints as
//! on the first layer, or the thin layer as it is, which the person is told.

use std::collections::{BTreeMap, BTreeSet};

use edge_config::Settings;

use crate::slabs::Range;
use crate::{Failure, Names};

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Beds {
    /// The filaments (from 1) that lay a slab on the bed, and the height of
    /// its top (GCode.cpp `m_bed_slab_top_z`).
    pub(crate) slabs: BTreeMap<usize, f64>,
    /// Those that lay the first layer though it is too thin for their nozzle.
    pub(crate) thin: BTreeSet<usize>,
}

/// Whether a layer of `height` is too thin for a nozzle of `size` to lay on
/// the bed.
fn too_thin(height: f64, size: f64) -> bool {
    height < Range::of(size).min - 1e-4
}

impl Beds {
    /// `regions` are the filaments each prints in, in
    /// [`crate::features::Features::lines`]' order; `slab_top` tells the
    /// height of the slab one lays on the bed, `on_bed` whether it has
    /// anything there, and `first` is the first layer's height.
    pub(crate) fn of(
        settings: &Settings,
        regions: &[(usize, Vec<usize>)],
        on_bed: &dyn Fn(usize) -> bool,
        slab_top: &dyn Fn(usize) -> Option<f64>,
        first: f64,
    ) -> Result<Self, Failure> {
        let mut beds = Self::default();
        let Some(tools) = crate::nozzle_process::mixed(settings)?.filter(|tools| !tools.one_size)
        else {
            return Ok(beds);
        };
        for (slot, (_, lines)) in regions.iter().enumerate() {
            // Its walls, and all of its fill there, which is its bottom.
            let laid = [0, 1, 5].map(|line| lines[line]);
            if let Some(top) = slab_top(slot) {
                for filament in laid {
                    let own = beds.slabs.entry(filament).or_insert(top);
                    *own = own.max(top);
                }
            } else if on_bed(slot) {
                beds.thin
                    .extend((laid.into_iter()).filter(|own| too_thin(first, tools.size_of(*own))));
            }
        }
        Ok(beds)
    }

    /// With another group of objects' own.
    pub(crate) fn merge(&mut self, other: &Self) {
        for (filament, top) in &other.slabs {
            let own = self.slabs.entry(*filament).or_insert(*top);
            *own = own.max(*top);
        }
        self.thin.extend(&other.thin);
    }

    /// What the person is told of a first layer `first` mm high, `supports`
    /// being the filaments its supports are laid in.
    pub(crate) fn note(
        &self,
        settings: &Settings,
        supports: &BTreeSet<usize>,
        first: f64,
        names: Names,
    ) -> Result<Option<String>, Failure> {
        let Some(tools) = crate::nozzle_process::mixed(settings)? else {
            return Ok(None);
        };
        let size = |filament: usize| tools.size_of(filament);
        let widest = (self.thin.iter().chain(supports).copied())
            .filter(|filament| *filament > 0 && too_thin(first, size(*filament)))
            .reduce(|best, own| {
                if size(own) > size(best) + 1e-4 {
                    own
                } else {
                    best
                }
            });
        Ok(widest.map(|filament| {
            format!(
                "Filament {} prints the {} mm first layer from a {} mm nozzle, which is too thin \
                 for that nozzle to stick well, and no thicker slab fits in its place there. Print \
                 the bottom of the model from one nozzle size, or set a thicker first layer.",
                names.of(filament),
                crate::nozzle_process::size_text(first),
                crate::nozzle_process::size_text(size(filament))
            )
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_filament_is_on_its_first_layer_up_to_its_highest_slab() {
        let settings = Settings::from_json(
            r#"{"nozzle_diameter": ["0.8", "0.2"], "filament_diameter": ["1.75", "1.75", "1.75"],
                "filament_map": ["1", "2", "1"], "filament_map_mode": "Manual"}"#,
        )
        .unwrap();
        let regions = [
            (1, vec![1; 6]),
            (2, vec![2; 6]),
            (1, vec![1, 1, 1, 1, 1, 3]),
        ];
        let of = |tops: [Option<f64>; 3]| {
            Beds::of(&settings, &regions, &|_| true, &|slot| tops[slot], 0.1).unwrap()
        };
        let mut beds = of([Some(0.4), None, Some(0.3)]);
        assert_eq!(beds.slabs, BTreeMap::from([(1, 0.4), (3, 0.3)]));
        assert!(beds.thin.is_empty(), "{beds:?}");
        let thin = of([None, None, Some(0.3)]);
        assert_eq!(thin.thin, BTreeSet::from([1]));
        beds.merge(&thin);
        assert_eq!(beds.slabs[&3], 0.3);
        let note = |beds: &Beds, supports: &[usize]| {
            let supports = supports.iter().copied().collect();
            (beds.note(&settings, &supports, 0.1, Names::default())).unwrap()
        };
        assert!(
            note(&thin, &[])
                .unwrap()
                .starts_with("Filament 1 prints the 0.1")
        );
        assert!(note(&of([Some(0.4), None, Some(0.4)]), &[2, 0]).is_none());
        assert!(note(&of([Some(0.4), None, Some(0.4)]), &[3]).is_some());
    }
}
