//! What a plate's nozzles of two sizes lay on the bed where the first layer
//! is too thin for the larger: a slab of several layers in its place
//! ([`crate::slabs::Printed::bed`]), up to whose top the filament prints as
//! on the first layer, or the thin layer as it is, which the person is told.

use std::collections::{BTreeMap, BTreeSet};

use edge_config::Settings;
use edge_extrusion::ExtrusionPath;

use crate::slabs::Range;
use crate::{Failure, Names};

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Beds {
    /// The filaments (from 1) that lay a slab on the bed, and the height of
    /// its top (GCode.cpp `m_bed_slab_top_z`).
    pub(crate) slabs: BTreeMap<usize, f64>,
    /// Those that lay the first layer though it is too thin for their nozzle.
    pub(crate) thin: BTreeSet<usize>,
    /// Those a layer of whose is left out higher up, too thin for the nozzle
    /// with nothing to go with ([`crate::slabs::Plan::left_out`]): how high
    /// the lowest is, and how many there are.
    pub(crate) left_out: BTreeMap<usize, (f64, usize)>,
}

/// Whether a layer of `height` is too thin for a nozzle of `size` to lay on
/// the bed.
fn too_thin(height: f64, size: f64) -> bool {
    height < Range::of(size).min - 1e-4
}

/// The layers and places of the lines of supports that go through every
/// layer down to the bed.
fn from_the_bed<'a>(
    supports: &'a [Vec<ExtrusionPath>],
    top_of: &'a dyn Fn(usize) -> f64,
) -> impl Iterator<Item = (usize, usize)> + 'a {
    (supports.iter().enumerate().skip(1)).flat_map(move |(layer, lines)| {
        let top = top_of(layer);
        (lines.iter().enumerate())
            .filter(move |(_, line)| line.flow.height > top - 1e-4)
            .map(move |(at, _)| (layer, at))
    })
}

impl Beds {
    /// Every line of the supports that lies on the bed, those of slabs too
    /// where there are any.
    pub(crate) fn supports_on(
        &self,
        supports: &[Vec<ExtrusionPath>],
        top_of: &dyn Fn(usize) -> f64,
    ) -> Vec<ExtrusionPath> {
        let mut lines = supports.first().cloned().unwrap_or_default();
        if !self.slabs.is_empty() {
            let slabs = from_the_bed(supports, top_of);
            lines.extend(slabs.map(|(layer, line)| supports[layer][line].clone()));
        }
        lines
    }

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

    /// Notes the slabs that supports lay on the bed: `supports` are their
    /// lines by layer, `filaments` what lays each and `top_of` how high a
    /// layer ends (GCode.cpp `m_bed_slab_top_z`; the reference counts bodies
    /// alone, though what is dense may lie on the bed as well).
    pub(crate) fn add_supports(
        &mut self,
        supports: &[Vec<ExtrusionPath>],
        filaments: &[Vec<usize>],
        top_of: &dyn Fn(usize) -> f64,
    ) {
        for (layer, line) in from_the_bed(supports, top_of) {
            let asked = filaments.get(layer).and_then(|own| own.get(line));
            if let Some(filament) = asked.copied().filter(|own| *own > 0) {
                let own = self.slabs.entry(filament).or_insert(0.0);
                *own = own.max(top_of(layer));
            }
        }
    }

    /// With another group of objects' own.
    pub(crate) fn merge(&mut self, other: &Self) {
        for (filament, top) in &other.slabs {
            let own = self.slabs.entry(*filament).or_insert(*top);
            *own = own.max(*top);
        }
        self.thin.extend(&other.thin);
        for (filament, (lowest, count)) in &other.left_out {
            let own = self.left_out.entry(*filament).or_insert((*lowest, 0));
            *own = (own.0.min(*lowest), own.1 + count);
        }
    }

    /// Notes that the walls' filament `filament` leaves out a layer that ends
    /// at `height`.
    pub(crate) fn leave_out(&mut self, filament: usize, height: f64) {
        let own = self.left_out.entry(filament).or_insert((height, 0));
        *own = (own.0.min(height), own.1 + 1);
    }

    /// What the person is told of the layers left out.
    pub(crate) fn left_out_notes(
        &self,
        settings: &Settings,
        names: Names,
    ) -> Result<Vec<String>, Failure> {
        if self.left_out.is_empty() {
            return Ok(Vec::new());
        }
        let Some(tools) = crate::nozzle_process::mixed(settings)? else {
            return Ok(Vec::new());
        };
        Ok((self.left_out.iter())
            .map(|(filament, (lowest, count))| {
                format!(
                    "Filament {}: {count} layer(s) of a part, the lowest at {} mm, are too thin \
                     for its {} mm nozzle and have none of their own above or below to be laid \
                     with. They are left out.",
                    names.of(*filament),
                    crate::nozzle_process::size_text(*lowest),
                    crate::nozzle_process::size_text(tools.size_of(*filament))
                )
            })
            .collect())
    }

    /// What the person is told of a first layer `first` mm high, `supports`
    /// being the filaments its supports are laid in: of the parts and of the
    /// supports the one from the largest nozzle each, and what to change.
    pub(crate) fn notes(
        &self,
        settings: &Settings,
        supports: &BTreeSet<usize>,
        first: f64,
        names: Names,
    ) -> Result<Vec<String>, Failure> {
        let Some(tools) = crate::nozzle_process::mixed(settings)? else {
            return Ok(Vec::new());
        };
        let size = |filament: usize| tools.size_of(filament);
        let widest = |among: &BTreeSet<usize>| {
            (among.iter().copied())
                .filter(|filament| *filament > 0 && too_thin(first, size(*filament)))
                .reduce(|best, own| {
                    if size(own) > size(best) + 1e-4 {
                        own
                    } else {
                        best
                    }
                })
        };
        let text = crate::nozzle_process::size_text;
        let says = |filament: usize, what: &str, change: &str| {
            format!(
                "Filament {} prints the {} mm first layer {what}from a {} mm nozzle, which is too \
                 thin for that nozzle to stick well{change}, or set a first layer of at least {} \
                 mm.",
                names.of(filament),
                text(first),
                text(size(filament)),
                text(Range::of(size(filament)).min),
            )
        };
        let part = widest(&self.thin).map(|filament| {
            says(
                filament,
                "",
                ", and no thicker slab fits in its place there. Print the bottom of the model \
                 from one nozzle size",
            )
        });
        let held = widest(supports).map(|filament| {
            says(
                filament,
                "of the supports ",
                ". Choose a filament on a finer nozzle for \"Support/raft base\"",
            )
        });
        Ok(part.into_iter().chain(held).collect())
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
        // What is left out is told of by its filament, once.
        assert!((beds.left_out_notes(&settings, Names::default()).unwrap()).is_empty());
        let mut others = thin.clone();
        others.leave_out(1, 0.5);
        beds.leave_out(1, 2.5);
        beds.merge(&others);
        let notes = beds.left_out_notes(&settings, Names::default()).unwrap();
        assert_eq!(notes.len(), 1);
        assert!(
            notes[0].starts_with("Filament 1: 2 layer(s) of a part, the lowest at 0.5 mm")
                && notes[0].contains("0.8 mm nozzle"),
            "{notes:?}"
        );
        let note = |beds: &Beds, supports: &[usize]| {
            let supports = supports.iter().copied().collect();
            (beds.notes(&settings, &supports, 0.1, Names::default())).unwrap()
        };
        let part = note(&thin, &[]);
        assert!(
            part.len() == 1
                && part[0].starts_with("Filament 1 prints the 0.1 mm first layer from a 0.8 mm")
                && part[0].contains("bottom of the model")
                && part[0].ends_with("or set a first layer of at least 0.16 mm."),
            "{part:?}"
        );
        // Of supports it says what to choose for them, beside the parts'.
        let slabs = of([Some(0.4), None, Some(0.4)]);
        assert!(note(&slabs, &[2, 0]).is_empty());
        let held = note(&slabs, &[3]);
        assert!(
            held.len() == 1
                && held[0].starts_with("Filament 3 prints the 0.1 mm first layer of the supports")
                && held[0].contains("finer nozzle for \"Support/raft base\"")
                && !held[0].contains("bottom of the model"),
            "{held:?}"
        );
        assert_eq!(note(&thin, &[3]).len(), 2);
    }
}
