//! Which nozzle lays the supports of each object, on a plate printed from
//! nozzles of two sizes, and which of their layers it lays as one: what
//! `edge_support::Nozzles` asks to know (SupportMergePlan.cpp
//! `make_support_merge_plan`).
//!
//! It is asked where a larger nozzle takes several layers together
//! (`crate::slabs`), an object's walls or supports in a filament chosen for
//! them, and wherever a filament is chosen: its lines are as wide as its
//! own nozzle's process has them (`nozzle_support_line_width`, SupportParameters.hpp
//! `support_width_for`).

use edge_config::{FloatOrPercent, Settings};
use edge_geom::ExPolygon;
use edge_support::{Nozzle, Nozzles, SupportSettings};

use crate::Failure;
use crate::nozzle_process::{Laying, OnPlate};
use crate::slabs::OfPlate;

const EPSILON: f64 = 1e-4;

/// From where to where a filament prints, in mm over the bed or the raft.
pub(crate) struct Span {
    pub filament: usize,
    pub from: f64,
    pub to: f64,
}

/// One region of the plate: the objects that have something in it, by their
/// places on the plate, the filaments it prints in and its area on each
/// layer.
pub(crate) struct Printed<'a> {
    pub of: Vec<usize>,
    pub filaments: Vec<usize>,
    /// Those of them that lay it on each layer, where that is known; empty on
    /// one that may be in any.
    pub laid: Vec<Vec<usize>>,
    pub areas: Vec<&'a [ExPolygon]>,
}

/// The nozzles of everything that prints on the plate.
pub(crate) struct Plate<'a> {
    pub settings: &'a Settings,
    pub on_plate: &'a OnPlate,
    /// Where each filament of a part prints.
    pub spans: &'a [Span],
    pub layer_height: f64,
    /// Whether some support on it is in a filament chosen for it.
    pub asked: bool,
    /// Whether it stands on the bed, on no raft.
    pub on_bed: bool,
}

/// The highest layer that what lays a raft lays, for objects of `settings`
/// and `layer_height`: the filaments chosen for it, else the best of those
/// on the plate. No limit where rafts are laid as on a plate of one nozzle
/// size: three quarters of the first nozzle, which may be more than any on
/// the plate lays (0.6 mm from a 0.8 mm nozzle that lays 0.56).
pub(crate) fn highest_raft_layer(
    settings: &Settings,
    on_plate: &OnPlate,
    layer_height: f64,
) -> Result<f64, Failure> {
    if !crate::nozzle_process::two_sizes(settings, &on_plate.used)? {
        return Ok(f64::INFINITY);
    }
    let mut chosen = Vec::new();
    for key in ["support_filament", "support_interface_filament"] {
        let filament = settings.integer(key)?.unwrap_or(0);
        chosen.push(usize::try_from(filament).unwrap_or(0));
    }
    let merges =
        crate::nozzle_process::merging(settings, on_plate, &on_plate.used, layer_height)?.is_some();
    if !merges && chosen.iter().all(|filament| *filament == 0) {
        return Ok(f64::INFINITY);
    }
    let of = |filament: usize| crate::nozzle_process::highest_layer(settings, filament);
    let mut best = 0.0_f64;
    for filament in &on_plate.used {
        best = best.max(of(*filament)?);
    }
    let mut highest = f64::INFINITY;
    for filament in chosen {
        highest = highest.min(match filament {
            0 => best,
            filament => of(filament)?,
        });
    }
    Ok(highest)
}

/// A width as the settings write it, none where it is not set.
fn width(text: &str) -> Option<FloatOrPercent> {
    let text = text.trim();
    let (number, percent) = match text.strip_suffix('%') {
        Some(number) => (number, true),
        None => (text, false),
    };
    let value: f64 = number.trim().parse().ok().filter(|value| *value > 0.0)?;
    Some(match percent {
        true => FloatOrPercent::Percent(value),
        false => FloatOrPercent::Value(value),
    })
}

/// Gives supports in a filament chosen for them the first layer's width of
/// that filament's nozzle where the plate prints from one size, as its walls
/// have (Flow.cpp `support_material_1st_layer_flow`); on two sizes
/// [`Plate::nozzles`] does. The plate's own is of the process of the finest
/// nozzle the printer has, in use or not.
pub(crate) fn first_width(settings: &Settings, support: &mut SupportSettings) {
    let own = (settings.texts("nozzle_initial_layer_line_width"))
        .and_then(|all| all.get(support.filament.checked_sub(1)?))
        .and_then(|text| width(text));
    if let Some(own) = own {
        support.initial_layer_line_width = own;
    }
}

impl Plate<'_> {
    /// How each filament that prints lays its layers.
    pub(crate) fn layings(&self) -> Result<Option<Vec<Laying>>, Failure> {
        crate::nozzle_process::layings(
            self.settings,
            self.on_plate,
            &self.on_plate.used,
            self.layer_height,
        )
    }

    fn at(&self, filament: usize) -> Option<usize> {
        (self.on_plate.used.iter()).position(|own| *own == filament)
    }

    /// Every filament's nozzle, over layers of `heights` from the bed or
    /// the raft up. `plate` are the plate's settings, `self.settings` those
    /// of the objects at hand; `from_bed` tells which sizes of nozzle begin
    /// with a slab on the bed where the first layer is too thin for them.
    fn nozzles(
        &self,
        plate: &Settings,
        layings: &[Laying],
        heights: &[f64],
        from_bed: &dyn Fn(f64) -> bool,
    ) -> Result<Vec<Nozzle>, Failure> {
        let soluble = self.settings.texts("filament_soluble").unwrap_or_default();
        let finest = (layings.iter())
            .map(|laying| laying.nozzle)
            .fold(f64::INFINITY, f64::min);
        // An object's own width goes before the process's of its nozzle: it
        // is meant for the finest, and grows with a larger one.
        let own_width = (self.settings.text("support_line_width"))
            .filter(|own| plate.text("support_line_width") != Some(own))
            .and_then(width);
        let of_plate = |key: &str| -> Result<FloatOrPercent, Failure> {
            Ok((self.settings.float_or_percent(key)?).unwrap_or(FloatOrPercent::Value(0.0)))
        };
        (self.on_plate.used.iter().zip(layings))
            .map(|(filament, laying)| {
                let scaled = |width: FloatOrPercent| match width {
                    FloatOrPercent::Value(value) => {
                        FloatOrPercent::Value(value * laying.nozzle / finest)
                    }
                    percent => percent,
                };
                let of = |array: &str, key: &str| -> Result<FloatOrPercent, Failure> {
                    let own = (self.settings.texts(array))
                        .and_then(|all| all.get(filament.checked_sub(1)?))
                        .and_then(|text| width(text));
                    match own {
                        Some(own) => Ok(own),
                        None => of_plate(key).map(scaled),
                    }
                };
                let bands = (laying.size > 1).then(|| {
                    let bed = (from_bed(laying.nozzle))
                        .then(|| {
                            let most = laying.range.max;
                            crate::slabs::bed_slab_top(heights, laying.nozzle, most)
                        })
                        .flatten();
                    crate::slabs::ladder(heights, laying.size, laying.range, bed, bed)
                        .iter()
                        .map(|band| (band.bottom, band.top))
                        .collect()
                });
                let general = of("nozzle_line_width", "line_width")?;
                Ok(Nozzle {
                    filament: *filament,
                    diameter: laying.nozzle,
                    line_width: general,
                    support_line_width: match own_width {
                        Some(own) => scaled(own),
                        None => match of("nozzle_support_line_width", "support_line_width")? {
                            FloatOrPercent::Value(value) if value <= 0.0 => general,
                            width => width,
                        },
                    },
                    initial_layer_line_width: of(
                        "nozzle_initial_layer_line_width",
                        "initial_layer_line_width",
                    )?,
                    heights: (laying.range.min, laying.range.max),
                    bands,
                    soluble: (soluble.get(filament - 1)).is_some_and(|own| own.trim() == "1"),
                })
            })
            .collect()
    }

    /// By layer, the finest nozzle's filament that prints something there.
    fn beside(&self, nozzles: &[Nozzle], heights: &[f64]) -> Vec<Option<usize>> {
        let mut top = 0.0;
        (heights.iter())
            .map(|height| {
                top += height;
                let middle = top - height / 2.0;
                let mut best: Option<usize> = None;
                for span in self.spans {
                    if middle < span.from || middle > span.to {
                        continue;
                    }
                    let Some(at) = self.at(span.filament).filter(|at| !nozzles[*at].soluble) else {
                        continue;
                    };
                    if best.is_none_or(|best| {
                        nozzles[at].diameter < nozzles[best].diameter - EPSILON
                            || (nozzles[at].diameter < nozzles[best].diameter + EPSILON
                                && at < best)
                    }) {
                        best = Some(at);
                    }
                }
                best
            })
            .collect()
    }

    /// What lays the supports of each object of `places`; empty where they
    /// are laid as on a plate of one nozzle size.
    pub(crate) fn of_objects(
        &self,
        plate: &Settings,
        support: &SupportSettings,
        places: &[usize],
        printed: &[Printed<'_>],
        slabs: &OfPlate,
        heights: &[f64],
    ) -> Result<Vec<Nozzles>, Failure> {
        let Some(layings) = self.layings()? else {
            return Ok(Vec::new());
        };
        let count = crate::regions::filaments_in(self.settings);
        let chosen = |filament: usize| match filament {
            0 => None,
            beyond if beyond > count => self.at(1),
            filament => self.at(filament),
        };
        let (body, dense) = (chosen(support.filament), chosen(support.interface_filament));
        // Asked of the whole plate: objects of other layer heights are laid
        // out by themselves, and theirs go by their nozzles too.
        let merges = layings.iter().any(|laying| laying.size > 1);
        let planned_only = !merges && !self.asked;
        // A nozzle that lays a slab on the bed, a part's or supports it is
        // chosen for, has one ladder for all it lays (Print.cpp
        // `plate_bed_slab_nozzles`, SupportMergePlan.cpp `ensure_fixed_grid`).
        let mut slabbed: Vec<f64> = Vec::new();
        if self.on_bed {
            slabbed.extend(body.map(|at| layings[at].nozzle));
            for (slot, region) in printed.iter().enumerate() {
                if slabs.bed(slot).is_some() {
                    let own = region.filaments.iter().filter_map(|own| self.at(*own));
                    slabbed.extend(own.map(|at| layings[at].nozzle));
                }
            }
        }
        let from_bed = |size: f64| slabbed.iter().any(|own| (own - size).abs() < EPSILON);
        let all = self.nozzles(plate, &layings, heights, &from_bed)?;
        let beside = self.beside(&all, heights);
        Ok((places.iter())
            .map(|place| {
                let mine = |own: &Printed<'_>| own.of.contains(place);
                let mut own: Vec<Vec<usize>> = vec![Vec::new(); heights.len()];
                let mut covered: Vec<Vec<ExPolygon>> = vec![Vec::new(); heights.len()];
                for (slot, region) in printed.iter().enumerate().filter(|(_, own)| mine(own)) {
                    for (layer, here) in own.iter_mut().enumerate() {
                        if region
                            .areas
                            .get(layer)
                            .is_some_and(|areas| !areas.is_empty())
                        {
                            // A mix in the one the layer is laid in: supports
                            // are then no change of filament.
                            let laid = (region.laid.get(layer))
                                .filter(|laid| !laid.is_empty())
                                .unwrap_or(&region.filaments);
                            for at in laid.iter().filter_map(|own| self.at(*own)) {
                                if !here.contains(&at) {
                                    here.push(at);
                                }
                            }
                        }
                        for slab in (slabs.at(slot, layer).iter()).flat_map(|laid| &laid.slabs) {
                            for covered in &mut covered[slab.bottom..=slab.top] {
                                covered.extend(slab.area.iter().cloned());
                            }
                        }
                    }
                }
                Nozzles {
                    all: all.clone(),
                    own,
                    body,
                    dense,
                    heights: heights.to_vec(),
                    slabs: covered,
                    beside: beside.clone(),
                    planned_only,
                }
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chosen_filaments_first_support_layer_is_as_wide_as_its_nozzle_lays() {
        let settings = Settings::from_json(
            r#"{"initial_layer_line_width": "0.5",
                "nozzle_initial_layer_line_width": ["0.5", "0.82"]}"#,
        )
        .unwrap();
        let of = |filament: usize| {
            let mut support = SupportSettings::from_settings(&settings).unwrap();
            support.filament = filament;
            first_width(&settings, &mut support);
            support.initial_layer_line_width
        };
        // On "Default" they keep the plate's.
        assert_eq!(of(0), FloatOrPercent::Value(0.5));
        assert_eq!(of(1), FloatOrPercent::Value(0.5));
        assert_eq!(of(2), FloatOrPercent::Value(0.82));
    }
}
