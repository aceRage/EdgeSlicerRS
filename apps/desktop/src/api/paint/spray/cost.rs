//! What an object's paint adds to a print, estimated without slicing it
//! (AirbrushBake.cpp `airbrush_estimate_cost`, AirbrushSession.cpp
//! `make_cost_job`): the filaments each layer needs, how often they are
//! changed, and the purge and the time that takes.

use std::collections::BTreeSet;

use edge_config::{Settings, mixed::Place};
use edge_engine::{Model, ModelObject, selector::code};

use super::*;
use crate::api::settings::items::{global, laid_over};

/// How the layers lie.
#[derive(Clone, Copy)]
struct Layers {
    first: f64,
    height: f64,
}

impl Layers {
    fn top(&self, layer: usize) -> f64 {
        self.first + layer as f64 * self.height
    }

    /// The layer a height is in.
    fn at(&self, z: f64) -> usize {
        if z <= self.first {
            0
        } else {
            ((z - self.first) / self.height - 1e-9).ceil().max(0.0) as usize
        }
    }

    fn middle(&self, layer: usize) -> f64 {
        let own = if layer == 0 { self.first } else { self.height };
        self.top(layer) - 0.5 * own
    }

    fn place(&self, layer: usize) -> Place {
        Place {
            layer,
            print_z: self.top(layer),
            height: if layer == 0 { self.first } else { self.height },
        }
    }
}

/// How many changes layers needing these filaments take: each begins with
/// the one loaded where it needs that (`airbrush_cost_from_layers`).
fn changes(layers: &[BTreeSet<usize>]) -> usize {
    let mut loaded = None;
    let mut changes = 0;
    for need in layers {
        let order = (loaded.filter(|held| need.contains(held)).into_iter())
            .chain(need.iter().copied().filter(|one| Some(*one) != loaded));
        for one in order.collect::<Vec<_>>() {
            changes += usize::from(loaded.is_some_and(|held| held != one));
            loaded = Some(one);
        }
    }
    changes
}

/// The filaments each layer of an object needs.
fn needed_by_layer(
    model: &Model,
    object: &ModelObject,
    matrix: &Affine,
    layers: Layers,
) -> Vec<BTreeSet<usize>> {
    let mixed = model.mixed();
    let mut out: Vec<BTreeSet<usize>> = Vec::new();
    let mut need = |layer: usize, filament: usize| {
        if out.len() <= layer {
            out.resize(layer + 1, BTreeSet::new());
        }
        out[layer].insert(mixed.at(filament, layers.place(layer)));
    };
    for part in object.shape().parts() {
        if part.kind != PartKind::Normal {
            continue;
        }
        let world = matrix.after(&Affine::from_transform(&part.transform));
        let height = |p: [f32; 3]| world.apply64(p.map(f64::from))[2];
        let (low, high) = part
            .mesh
            .vertices
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), p| {
                (low.min(height(*p)), high.max(height(*p)))
            });
        let low = low.max(0.0);
        if high <= low {
            continue;
        }
        // Its own filament on every layer it reaches (what is not painted,
        // and inside).
        let last = layers.at(high);
        let own = model.part_filament(object, part).max(1);
        for layer in 0..=last {
            if layers.top(layer) > low {
                need(layer, own);
            }
        }
        for (triangle, text) in part.paint_codes(PaintKind::Color) {
            if triangle as usize >= part.mesh.triangles.len() {
                continue;
            }
            let pieces = code::pieces(&text, part.mesh.triangle(triangle as usize));
            for (corners, state) in pieces.unwrap_or_default() {
                if state == 0 {
                    continue;
                }
                let z = corners.map(height);
                let (low, high) = (z[0].min(z[1]).min(z[2]), z[0].max(z[1]).max(z[2]));
                // The layers whose middle it crosses; one between two
                // middles is printed on the layer it is in.
                let (from, to) = (
                    layers.at(low.max(0.0)).min(last),
                    layers.at(high.max(0.0)).min(last),
                );
                for layer in from..=to {
                    if from == to || (low..=high).contains(&layers.middle(layer)) {
                        need(layer, usize::from(state));
                    }
                }
            }
        }
    }
    out
}

fn mean(values: impl Iterator<Item = f64>) -> Option<f64> {
    let (sum, count) = values.fold((0.0, 0), |(sum, count), value| (sum + value, count + 1));
    (count > 0).then(|| sum / f64::from(count))
}

fn list(settings: &Settings, key: &str) -> Vec<f64> {
    let values = settings.floats(key).ok().flatten().unwrap_or_default();
    values
        .into_iter()
        .map(|value| value.unwrap_or(0.0))
        .collect()
}

impl Session {
    /// `spray_cost { project, copy, matrix }`: `changes`, `grams` of purge,
    /// `seconds` of changing, and whether 60 s a change was `assumed`.
    pub(in crate::api) fn spray_cost(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let copy = whole(args, "copy")?;
        let matrix = affine_of(args.get("matrix"), "matrix")?;
        let file = stage.file.as_ref().ok_or("the project has no objects")?;
        let model = &file.model;
        let object = (model.objects().iter())
            .find(|object| object.copies().iter().any(|held| held.id() == copy))
            .ok_or_else(|| format!("there is no copy {copy}"))?;
        let (settings, _) = global(self, stage.id)?;
        let settings = laid_over(&settings, &object.settings());
        let first = |key: &str| list(&settings, key).first().copied().unwrap_or(0.0);
        let or = |value: f64, other: f64| if value > 0.0 { value } else { other };
        let height = or(first("layer_height"), 0.2);
        let layers = Layers {
            first: or(first("initial_layer_print_height"), height),
            height,
        };
        let changes = changes(&needed_by_layer(model, object, &matrix, layers));

        // What a change flushes: the mean between the filaments in play.
        let loaded = model.filament_count();
        let mixed = model.mixed();
        let mut play: BTreeSet<usize> = BTreeSet::new();
        for part in object.shape().parts() {
            if part.kind == PartKind::Normal {
                play.extend(mixed.made_of(model.part_filament(object, part).max(1)));
                for slot in part.airbrush().iter().flat_map(|field| field.slots()) {
                    play.extend(mixed.made_of(usize::from(*slot)));
                }
            }
        }
        play.retain(|filament| (1..=loaded).contains(filament));
        let volumes = list(&settings, "flush_volumes_matrix");
        let pairs = (play.iter())
            .flat_map(|a| play.iter().map(move |b| (a - 1, b - 1)))
            .filter(|(a, b)| a != b);
        let flush = (volumes.len() >= loaded * loaded)
            .then(|| mean(pairs.map(|(a, b)| volumes[a * loaded + b])))
            .flatten()
            .unwrap_or(280.0);
        let densities = list(&settings, "filament_density");
        let density = mean(
            (play.iter())
                .filter_map(|filament| densities.get(filament - 1).copied())
                .filter(|density| *density > 0.0),
        )
        .unwrap_or(1.24);
        let multiplier = or(first("flush_multiplier"), 1.0);
        let swap = first("machine_load_filament_time") + first("machine_unload_filament_time");
        Ok(json!({
            "changes": changes,
            "grams": changes as f64 * flush * multiplier / 1000.0 * density,
            "seconds": changes as f64 * or(swap, 60.0),
            "assumed": swap <= 0.0,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A layer goes on with what is loaded; heights at a layer's top are in
    /// it.
    #[test]
    fn changes_begin_with_the_filament_loaded() {
        let layers = |needs: &[&[usize]]| -> Vec<BTreeSet<usize>> {
            needs
                .iter()
                .map(|need| need.iter().copied().collect())
                .collect()
        };
        assert_eq!(changes(&layers(&[&[1], &[1], &[1]])), 0);
        assert_eq!(changes(&layers(&[&[1, 2], &[1, 2], &[1, 2]])), 3);
        assert_eq!(changes(&layers(&[&[1, 2], &[1], &[], &[1, 3]])), 3);
        let layers = Layers {
            first: 0.3,
            height: 0.2,
        };
        let at = [0.0, 0.3, 0.31, 0.5, 0.51].map(|z| layers.at(z));
        assert_eq!(at, [0, 0, 1, 1, 2]);
        assert!((layers.middle(1) - 0.4).abs() < 1e-9);
    }
}
