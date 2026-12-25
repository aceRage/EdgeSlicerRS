//! The wells of a plate's objects. A plate is sliced as one here, or a
//! group of its objects with the same layers is, where the reference slices
//! object by object: so each object's own pieces are taken out of the
//! layers, its wells made in them, and what they are then put back.

use std::collections::BTreeMap;

use edge_3mf::Body;
use edge_config::Settings;
use edge_geom::{ExPolygon, Point2};
use edge_infill::Surface;
use edge_slice::LayerRegions;

use super::{Asked, HAIR, Lines, Mode, Object, PaintedOver, Piece, ResinWells, TopShell, Wells};
use crate::layer_heights::LayerHeights;
use crate::regions::{Regions, StageSettings};
use crate::{Failure, OwnObject};

/// What a group of objects is made of, by layer and region.
pub(crate) struct Group<'a> {
    pub(crate) plate: &'a Settings,
    pub(crate) own: &'a [OwnObject],
    pub(crate) regions: &'a Regions,
    /// Every region's key, and what its walls and fill are laid by.
    pub(crate) keys: &'a [usize],
    pub(crate) stages: &'a [StageSettings],
    pub(crate) bodies: &'a [Body],
    pub(crate) body_keys: &'a [usize],
    /// The objects' places on the plate, and whose a piece of a layer is, by
    /// its place among them; neither for a bare model.
    pub(crate) places: &'a [usize],
    pub(crate) owner: &'a dyn Fn(&ExPolygon, usize) -> Result<usize, Failure>,
    /// How many layers each has.
    pub(crate) counts: Vec<usize>,
    pub(crate) planes: &'a [f64],
    pub(crate) heights: &'a LayerHeights,
    /// Where the filament is changed at a layer: by layer, the keys regions
    /// have there in place of their own.
    pub(crate) turned: &'a [BTreeMap<usize, usize>],
    /// What painted regions are painted over, by the place of their object.
    pub(crate) painted: &'a [(Option<usize>, PaintedOver)],
    pub(crate) vase: bool,
}

/// One object's wells.
#[derive(Debug)]
struct Own {
    /// Its place in the group.
    at: usize,
    summary: ResinWells,
    /// The regions it has anything in.
    regions: Vec<usize>,
    layers: Vec<Wells>,
}

/// The wells of a group of objects.
#[derive(Debug, Default)]
pub(crate) struct Made {
    objects: Vec<Own>,
    /// Those of all of them together, by layer; empty where there are none.
    layers: Vec<Wells>,
}

/// What a group's layers are held in.
pub(crate) struct Layers<'a> {
    pub(crate) whole: &'a mut [LayerRegions],
    /// By region and layer; empty with one region.
    pub(crate) shares: &'a mut [Vec<Vec<ExPolygon>>],
    /// The outlines of the first layers from before they were made narrower
    /// against elephant foot.
    pub(crate) modelled: &'a mut [Vec<ExPolygon>],
    pub(crate) marks: &'a mut crate::holes::CircleMarks,
}

/// What each of `keys` asks for.
pub(crate) fn asked(
    plate: &Settings,
    regions: &Regions,
    keys: &[usize],
    stages: &[StageSettings],
) -> Result<Vec<Asked>, Failure> {
    (keys.iter().zip(stages))
        .map(|(key, stage)| {
            let settings = regions.own(*key).map_or(plate, |own| &*own.settings);
            Ok(Asked::of(settings, stage.walls.wall_loops)?)
        })
        .collect()
}

/// Makes the wells of every object of a group that asks for any.
pub(crate) fn make(group: &Group, asked: &[Asked], layers: &mut Layers) -> Result<Made, Failure> {
    let mut all = Made::default();
    if asked.iter().all(|asked| asked.mode == Mode::Off) {
        return Ok(all);
    }
    let count = layers.whole.len();
    // Every piece of every region, by region and layer, with whose it is.
    let single = layers.shares.is_empty();
    type Owned = (Piece, usize);
    let mut pieces: Vec<Vec<Vec<Owned>>> = (0..group.keys.len())
        .map(|slot| {
            (0..count)
                .map(|layer| {
                    let own = match single {
                        true => &layers.whole[layer].regions,
                        false => &layers.shares[slot][layer],
                    };
                    (own.iter().enumerate())
                        .map(|(at, piece)| {
                            let owner = (group.owner)(piece, layer)?;
                            Ok(((piece.clone(), Some(at)), owner))
                        })
                        .collect::<Result<Vec<Owned>, Failure>>()
                })
                .collect::<Result<Vec<_>, _>>()
        })
        .collect::<Result<_, _>>()?;
    // What each region is where its filament is not changed.
    let origin = |key: usize| -> usize {
        (group.turned.iter())
            .find_map(|turned| turned.iter().find(|(_, now)| **now == key))
            .map_or(key, |(origin, _)| *origin)
    };
    let origins: Vec<usize> = group.keys.iter().map(|key| origin(*key)).collect();
    let slot_at = |region: usize, layer: usize| -> Option<usize> {
        let turned = group.turned.get(layer);
        let key = turned
            .and_then(|turned| turned.get(&region))
            .unwrap_or(&region);
        group.keys.iter().position(|own| own == key)
    };
    let mut changed = vec![false; count];
    for (at, layers_of) in group.counts.iter().enumerate() {
        let layers_of = (*layers_of).min(count);
        let place = group.places.get(at).copied();
        let its = |body: &Body| match body.object {
            Some(object) => Some(object) == place,
            None => true,
        };
        let painted = |key: usize| {
            (group.painted.iter())
                .filter(|(object, _)| object.is_none() || *object == place)
                .find_map(|(_, over)| over.get(&key).copied())
        };
        // Its regions: those it has something in, and those a wall may be
        // added to.
        let of_parts: Vec<usize> = (group.bodies.iter().zip(group.body_keys))
            .filter(|(body, _)| its(body))
            .map(|(_, key)| *key)
            .collect();
        let mut regions: Vec<usize> = (0..group.keys.len())
            .filter(|slot| {
                (pieces[*slot].iter().flatten()).any(|(_, owner)| *owner == at)
                    || of_parts.contains(&origins[*slot])
            })
            .map(|slot| origins[slot])
            .collect();
        let bases: Vec<usize> = regions.iter().filter_map(|key| painted(*key)).collect();
        regions.extend(bases.into_iter().filter(|key| origins.contains(key)));
        regions.sort_unstable();
        regions.dedup();
        let first_slot = |region: usize| origins.iter().position(|own| *own == region);
        let slots: Vec<usize> = regions.iter().filter_map(|own| first_slot(*own)).collect();
        let theirs: Vec<Asked> = slots.iter().map(|slot| asked[*slot]).collect();
        if theirs.iter().all(|asked| asked.mode == Mode::Off) {
            continue;
        }
        if group.vase {
            let summary = ResinWells {
                vase: true,
                ..ResinWells::default()
            };
            all.objects.push(Own {
                at,
                summary,
                regions: Vec::new(),
                layers: Vec::new(),
            });
            continue;
        }
        let base: Vec<usize> = (regions.iter().enumerate())
            .map(|(index, key)| {
                // One that a part is in too is that part's.
                (!of_parts.contains(key))
                    .then(|| painted(*key))
                    .flatten()
                    .and_then(|under| regions.iter().position(|own| *own == under))
                    .unwrap_or(index)
            })
            .collect();
        let lines: Vec<Vec<Lines>> = (regions.iter().zip(&slots))
            .map(|(region, first)| {
                (0..layers_of)
                    .map(|layer| {
                        let slot = slot_at(*region, layer).unwrap_or(*first);
                        let params = (group.stages[slot].walls).params_at(
                            group.heights.height_of(layer),
                            layer,
                            layers_of,
                        )?;
                        Ok(Lines {
                            outer: params.outer,
                            inner: params.inner,
                            classic: params.arachne.is_none(),
                        })
                    })
                    .collect::<Result<_, Failure>>()
            })
            .collect::<Result<_, _>>()?;
        let own = group.own.iter().find(|own| Some(own.object) == place);
        let sets = |key: &str| {
            let set = own?.settings.iter().rev().find(|(own, _)| own == key);
            set.map(|(_, value)| value.as_str())
        };
        let mode = match sets(super::MODE).and_then(Mode::named) {
            Some(mode) => mode,
            None => Mode::of(group.plate)?,
        };
        let level = super::level_tops(
            group.bodies.iter().filter(|body| its(body)),
            &group.planes[..layers_of],
        )?;
        let mut shares: Vec<Vec<Vec<Piece>>> = vec![vec![Vec::new(); layers_of]; regions.len()];
        // Which region a slot's pieces on a layer are of: the first there.
        for layer in 0..layers_of {
            let mut taken: Vec<usize> = Vec::new();
            for (region, key) in regions.iter().enumerate() {
                let Some(slot) = slot_at(*key, layer).filter(|slot| !taken.contains(slot)) else {
                    continue;
                };
                taken.push(slot);
                shares[region][layer] = (pieces[slot][layer].iter())
                    .filter(|(_, owner)| *owner == at)
                    .map(|(piece, _)| piece.clone())
                    .collect();
            }
        }
        let made = super::make(
            &Object {
                asked: &theirs,
                mode,
                base: &base,
                lines: &|region, layer| lines[region][layer],
                level: &level,
            },
            &mut shares,
        )?;
        let mut summary = made.summary;
        for layer in 0..layers_of {
            let (cut, added) = (&made.cut[layer], &made.added[layer]);
            if cut.is_empty() && added.is_empty() {
                continue;
            }
            changed[layer] = true;
            let mut whole: Vec<ExPolygon> = Vec::new();
            let mut parts = 0;
            for (region, key) in regions.iter().enumerate() {
                let now = std::mem::take(&mut shares[region][layer]);
                let Some(slot) = slot_at(*key, layer) else {
                    if now.is_empty() {
                        continue;
                    }
                    return Err("a wall round a resin well has no region to be of".into());
                };
                let own = &mut pieces[slot][layer];
                if now.is_empty() && !own.iter().any(|(_, owner)| *owner == at) {
                    continue;
                }
                own.retain(|(_, owner)| *owner != at);
                whole.extend(now.iter().map(|(area, _)| area.clone()));
                parts += usize::from(!now.is_empty());
                own.extend(now.into_iter().map(|piece| (piece, at)));
            }
            if !single {
                // As `Layer::make_slices` has it.
                if parts > 1 {
                    let near = crate::neighbours::SAFETY;
                    whole = edge_clip::offset(&whole, near, edge_clip::Join::MITER)?;
                }
                let mut others = Vec::new();
                for island in std::mem::take(&mut layers.whole[layer].regions) {
                    if (group.owner)(&island, layer)? != at {
                        others.push(island);
                    }
                }
                others.extend(whole);
                layers.whole[layer].regions = others;
            }
            // The outlines from before the elephant foot compensation.
            if let Some(modelled) = layers.modelled.get_mut(layer) {
                if !cut.is_empty() {
                    *modelled = edge_clip::difference(modelled, cut)?;
                }
                if !added.is_empty() {
                    modelled.extend_from_slice(added);
                    *modelled = edge_clip::closing(modelled, HAIR, edge_clip::Join::MITER)?;
                }
            }
        }
        if summary.made > 0 {
            const CURVED: &str = "curved_tops_enabled";
            summary.curved_tops_off = match sets(CURVED) {
                Some(on) => on.trim() == "1",
                None => group.plate.flag(CURVED)?.unwrap_or(false),
            };
            for slot in &slots {
                let own = (group.regions.own(group.keys[*slot]))
                    .map_or(group.plate, |own| &*own.settings);
                summary.zaa_off |= edge_contour::ZaaSettings::read(own)?.zaa.is_some();
                summary.offset_layers_off |= own.flag("offset_layers")?.unwrap_or(false);
            }
        }
        if all.layers.is_empty() {
            all.layers = vec![Wells::default(); count];
        }
        for (all, own) in all.layers.iter_mut().zip(&made.layers) {
            all.extend(own);
        }
        // All the slots its regions have, on whichever layers.
        let slots = (0..group.keys.len())
            .filter(|slot| regions.contains(&origins[*slot]))
            .collect();
        all.objects.push(Own {
            at,
            summary,
            regions: slots,
            layers: made.layers,
        });
    }
    for (slot, by_layer) in pieces.into_iter().enumerate() {
        for (layer, pieces) in by_layer.into_iter().enumerate() {
            if !changed[layer] {
                continue;
            }
            let was: Vec<Option<usize>> = pieces.iter().map(|((_, was), _)| *was).collect();
            layers.marks.reorder(slot, layer, &was);
            let now = pieces.into_iter().map(|((area, _), _)| area).collect();
            match single {
                true => layers.whole[layer].regions = now,
                false => layers.shares[slot][layer] = now,
            }
        }
    }
    Ok(all)
}

impl Made {
    /// What is known of the wells on a layer; none where there is none.
    pub(crate) fn on(&self, layer: usize) -> Option<&Wells> {
        self.layers.get(layer)
    }

    pub(crate) fn any(&self) -> bool {
        self.objects.iter().any(|own| own.summary.made > 0)
    }

    /// Whether the object at a place of the group has a well: its walls and
    /// floors stay in their layer.
    pub(crate) fn has(&self, at: usize) -> bool {
        (self.objects.iter()).any(|own| own.at == at && own.summary.made > 0)
    }

    /// What became of what each object asks for, by its place in the group.
    pub(crate) fn summaries(&self) -> impl Iterator<Item = (usize, &ResinWells)> {
        self.objects.iter().map(|own| (own.at, &own.summary))
    }

    /// Takes the regions `gone` out, by their number.
    pub(crate) fn without(&mut self, gone: &[usize]) {
        for own in &mut self.objects {
            own.regions.retain(|region| !gone.contains(region));
            for region in &mut own.regions {
                *region -= gone.iter().filter(|gone| *gone < region).count();
            }
        }
    }

    /// Makes the floors of the wells solid ([`super::solidify`]).
    pub(crate) fn solidify(
        &mut self,
        shell: &dyn Fn(usize) -> TopShell,
        surfaces: &mut [Vec<Vec<Surface>>],
        heights: &LayerHeights,
    ) -> Result<(), edge_clip::ClipError> {
        for own in &mut self.objects {
            let regions: Vec<(usize, TopShell)> = (own.regions.iter())
                .map(|region| (*region, shell(*region)))
                .collect();
            super::solidify(&mut own.layers, &regions, surfaces, heights)?;
            for (all, own) in self.layers.iter_mut().zip(&own.layers) {
                all.solid.extend_from_slice(&own.solid);
            }
        }
        Ok(())
    }
}

/// Whose a piece of a layer is where the objects' bounds tell.
pub(crate) fn owner_of(objects: &[(Point2, Point2, Point2)], piece: &ExPolygon) -> usize {
    match (objects.len(), piece.contour.points.first()) {
        (0 | 1, _) | (_, None) => 0,
        (_, Some(first)) => crate::pipeline::owner_of(objects, *first),
    }
}
