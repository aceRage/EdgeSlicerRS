//! Flushing into supports (`flush_into_support`): the plastic a filament
//! change flushes goes into the supports of the layer it is made on, laid
//! first in the new filament, as far as they name no filament of their own,
//! and only what they do not take is flushed elsewhere (ToolOrdering.cpp
//! `WipingExtrusions::mark_wiping_extrusions`).

use std::collections::{BTreeMap, BTreeSet};

use edge_config::{ConfigError, Settings};
use edge_extrusion::{ExtrusionPath, Role};
use edge_geom::Point2;
use edge_mesh::Mesh;
use edge_tower::TowerSettings;

use crate::{
    Failure,
    pipeline::{OverRaft, owner_of},
    support_filaments::Lean,
};

/// Which of the plate's copies are one object of the reference's
/// (`PrintObject`): for each copy the first that is the same object turned
/// and sized the same way, `labels` saying whose copies they are.
pub(crate) fn print_objects(copies: &[Mesh], labels: &[crate::InstanceLabel]) -> Vec<usize> {
    let corner = |mesh: &Mesh| mesh.bounds().unwrap_or_default().0;
    let alike = |a: &Mesh, b: &Mesh| {
        let (from, to) = (corner(a), corner(b));
        a.vertices.len() == b.vertices.len()
            && (a.vertices.iter().zip(&b.vertices)).all(|(a, b)| {
                (0..3).all(|axis| ((a[axis] - from[axis]) - (b[axis] - to[axis])).abs() < 1e-3)
            })
    };
    (0..copies.len().max(1))
        .map(|copy| {
            (0..copy)
                .find(|first| match (labels.get(*first), labels.get(copy)) {
                    (Some(a), Some(b)) => {
                        a.object == b.object && alike(&copies[*first], &copies[copy])
                    }
                    _ => false,
                })
                .unwrap_or(copy)
        })
        .collect()
}

/// An object of the plate, its copies as one (`PrintObject`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Object {
    /// Whether the body of its supports, and their dense layers, may take a
    /// flush (`is_support_overriddable`).
    pub(crate) body: bool,
    pub(crate) dense: bool,
    /// The filament, from 0, that its body keeps off, new or put away: that
    /// of its dense layers (`support_interface_not_for_body`).
    pub(crate) keeps_off: Option<usize>,
}

impl Object {
    /// By the plate's settings and the object's own over them. `parts_own`
    /// says that a part of it has dense layers in a filament of its own:
    /// its supports are then left alone (`has_support_group_interface_filament`).
    pub(crate) fn read(
        plate: &Settings,
        own: &[(String, String)],
        parts_own: bool,
    ) -> Result<Self, ConfigError> {
        let mut settings = Settings::default();
        for key in [
            "flush_into_support",
            "support_filament",
            "support_interface_filament",
            "support_interface_not_for_body",
            "support_filament_matching",
            "enable_support",
            "enforce_support_layers",
            "raft_layers",
        ] {
            let own = (own.iter().find(|(name, _)| name == key)).map(|(_, value)| value.as_str());
            if let Some(value) = own.or_else(|| plate.text(key)) {
                settings.insert(key, edge_config::Value::One(value.to_owned()));
            }
        }
        // Dense layers matched to the walls they hold up take no other
        // colour, nor does the support beside them.
        // Without supports or a raft what there is are stabilizers, fins or
        // fin walls, which stay in their own (`has_support_addons`).
        let some = |key| Ok::<_, ConfigError>(settings.integer(key)?.unwrap_or(0) > 0);
        let supports = settings.flag("enable_support")? == Some(true)
            || some("enforce_support_layers")?
            || some("raft_layers")?;
        let into = supports
            && settings.flag("flush_into_support")?.unwrap_or(true)
            && settings.flag("support_filament_matching")? != Some(true)
            && !parts_own;
        let named = |key| -> Result<Option<usize>, ConfigError> {
            Ok((settings.integer(key)?)
                .and_then(|filament| usize::try_from(filament).ok())
                .and_then(|filament| filament.checked_sub(1)))
        };
        let dense = named("support_interface_filament")?;
        let apart = settings
            .flag("support_interface_not_for_body")?
            .unwrap_or(true);
        Ok(Self {
            body: into && named("support_filament")?.is_none(),
            dense: into && dense.is_none(),
            keeps_off: dense.filter(|_| apart),
        })
    }
}

/// A filament change: from one filament to another, both from 0, and what it
/// flushes, in mm³.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Change {
    pub(crate) old: usize,
    pub(crate) new: usize,
    pub(crate) volume: f32,
    /// Whether thinner layers are still to be laid under the layer's top
    /// after it (`crate::sublayers`): nothing takes its flush.
    pub(crate) early: bool,
}

/// What an object's supports take on a layer: the filament, from 0, their
/// body and their dense layers are laid in, where a change was flushed into
/// them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Taken {
    pub(crate) body: Option<usize>,
    pub(crate) dense: Option<usize>,
}

/// Flushes the changes of a layer, in their order, into its supports.
/// `laid` is the plastic in each object's body and dense layers there, in
/// mm³, and none for an object with no support layer or none of its own
/// layers there; a filament of `keeps_out`, soluble or a support material,
/// is neither flushed into supports nor out of the nozzle into them, and
/// one of an object's `unfit` prints from a nozzle that does not lay its
/// body or its dense layers there. The
/// objects have their `turns` as [`crate::flush_into_objects::turns`] says,
/// `into` flushing into the walls and fill of each ahead of its supports.
/// Gives what each object's supports take and what is left of each change.
pub(crate) fn flush(
    objects: &[Object],
    laid: &[Option<[f64; 2]>],
    unfit: &[[BTreeSet<usize>; 2]],
    changes: &[Change],
    keeps_out: &dyn Fn(usize) -> bool,
    turns: &[(usize, bool)],
    into: &mut dyn FnMut(usize, bool, usize, &mut f32) -> bool,
) -> (Vec<Taken>, Vec<f32>) {
    let mut taken = vec![Taken::default(); objects.len()];
    let left = (changes.iter())
        .map(|change| {
            let mut left = change.volume.max(0.0);
            if left <= 0.0 || change.early || keeps_out(change.old) || keeps_out(change.new) {
                return left;
            }
            for &(at, done) in turns {
                if into(at, done, change.new, &mut left) {
                    return 0.0;
                }
                let (object, taken) = (&objects[at], &mut taken[at]);
                let Some([body, dense]) = laid[at] else {
                    continue;
                };
                let off =
                    (object.keeps_off).is_some_and(|own| own == change.new || own == change.old);
                let fits = |kind: usize| {
                    (unfit.get(at)).is_none_or(|unfit| !unfit[kind].contains(&change.new))
                };
                for (may, volume, taken) in [
                    (object.body && !off && fits(0), body, &mut taken.body),
                    (object.dense && fits(1), dense, &mut taken.dense),
                ] {
                    // Of what it has not, nothing is taken, so that the rest
                    // of the supports goes by the filament that lays them.
                    if !may || taken.is_some() || volume <= 0.0 {
                        continue;
                    }
                    *taken = Some(change.new);
                    left = (f64::from(left) - volume) as f32;
                    if left <= 0.0 {
                        return 0.0;
                    }
                }
            }
            left
        })
        .collect();
    (taken, left)
}

/// Whether a layer is an object's own, over the raft of its `group`.
pub(crate) fn over_raft(
    rafts: &[OverRaft],
    heights: &crate::layer_heights::LayerHeights,
    layer: usize,
    group: usize,
) -> bool {
    let top = heights.top_of(layer);
    (rafts.iter().filter(|raft| raft.group == group)).all(|raft| {
        let at = raft.tops.partition_point(|own| *own < top - 1e-4);
        (raft.tops.get(at)).is_some_and(|own| crate::shared_pass::same_top(*own, top))
    })
}

/// What the filament changes flush into supports.
pub(crate) struct Flushes {
    /// By pass (its lowest layer) and object, what its supports take.
    taken: Vec<Vec<Taken>>,
    /// Whose each support line is, by layer.
    whose: Vec<Vec<usize>>,
    /// By pass, what each of its changes has left to flush, in mm³; none
    /// for all of it.
    pub(crate) left: Vec<Vec<Option<f64>>>,
}

impl Flushes {
    /// What tools are primed in without a tower (`crate::prime_into_model`):
    /// `taken` by layer and object, `whose` the object of each support line.
    pub(crate) fn primed(taken: Vec<Vec<Taken>>, whose: Vec<Vec<usize>>) -> Self {
        Self {
            taken,
            whose,
            left: Vec::new(),
        }
    }

    /// What the supports of the object `line` of `layer` is of take.
    pub(crate) fn taken(&self, pass: usize, layer: usize, line: usize) -> Taken {
        (self.taken.get(pass))
            .and_then(|taken| taken.get(*self.whose.get(layer)?.get(line)?))
            .copied()
            .unwrap_or_default()
    }
}

/// Flushes the plate's filament changes, `changes` by pass, into its
/// supports ([`flush`]), leaving in `changes` what the
/// tower that purges takes. `first` is the filament, from 0, the print
/// starts with, none for a plate printed object by object, whose towers
/// take it all. `early` says of each change whether it is a
/// [`Change::early`] one. `alike` is which copies are one object (`print_objects`);
/// what their supports take is counted once, as there. Only an object's own
/// layers count, not the raft under it, which has no layer of the object;
/// and nothing goes into the body of supports on a layer it is woven into
/// the dense one (`woven`, line by line): the two hold together by the
/// filaments they are of.
#[allow(clippy::too_many_arguments)]
pub(crate) fn plan(
    settings: &Settings,
    tower: &TowerSettings,
    nozzles: Option<&edge_gcode::NozzleMap>,
    passes: &crate::shared_pass::Passes,
    heights: &crate::layer_heights::LayerHeights,
    rafts: &[OverRaft],
    own: &[crate::OwnObject],
    alike: &[usize],
    boxes: &[(Point2, Point2, Point2)],
    supports: &[Vec<ExtrusionPath>],
    support_group: &[Vec<usize>],
    support_filament: &[Vec<usize>],
    leans: &[Vec<Option<Lean>>],
    woven: &[Vec<bool>],
    group_of: &[usize],
    changes: &mut [Vec<edge_tower::Change>],
    early: &[Vec<bool>],
    first: Option<usize>,
    mut pieces: Option<&mut crate::flush_into_objects::Pieces>,
    order: &dyn Fn(usize) -> Vec<usize>,
) -> Result<Flushes, Failure> {
    let mut flushes = Flushes {
        taken: Vec::new(),
        whose: Vec::new(),
        left: Vec::new(),
    };
    let wide = Object::read(settings, &[], false)?;
    let purges = tower.enabled && (tower.bambu_tower || tower.purge_in_tower);
    let Some(first) = first.filter(|_| {
        // What a flush may go into is put in order beside any tower.
        (tower.enabled && pieces.is_some())
            || (purges && supports.iter().any(|lines| !lines.is_empty()))
    }) else {
        return Ok(flushes);
    };
    let group_at = |layer: usize, line: usize| -> usize {
        (support_group.get(layer).and_then(|lines| lines.get(line)))
            .copied()
            .unwrap_or(0)
    };
    // Objects are sliced together: whose a line is goes by the box of an
    // object of its group it is in or nearest to.
    let copy_of = |layer: usize, line: usize, path: &ExtrusionPath| -> usize {
        let (Some(at), true) = (path.points.first(), alike.len() > 1) else {
            return 0;
        };
        let group = group_at(layer, line);
        let theirs: Vec<usize> = (0..boxes.len())
            .filter(|copy| group_of.get(*copy).copied().unwrap_or(0) == group)
            .collect();
        let among: Vec<_> = theirs.iter().map(|copy| boxes[*copy]).collect();
        theirs.get(owner_of(&among, *at)).copied().unwrap_or(0)
    };
    let copies: Vec<Vec<usize>> = (supports.iter().enumerate())
        .map(|(layer, lines)| {
            (lines.iter().enumerate())
                .map(|(line, path)| copy_of(layer, line, path))
                .collect()
        })
        .collect();
    let mut parts_own = vec![false; alike.len()];
    let dense: Vec<usize> = (0..alike.len())
        .map(|copy| {
            let own = own.iter().find(|own| own.object == copy);
            let named = (own.and_then(|own| {
                (own.settings.iter()).find(|(key, _)| key == "support_interface_filament")
            }))
            .map(|(_, value)| value.as_str())
            .or_else(|| settings.text("support_interface_filament"));
            named
                .and_then(|value| value.trim().parse().ok())
                .unwrap_or(0)
        })
        .collect();
    let count = crate::regions::filaments_in(settings);
    for (layer, lines) in supports.iter().enumerate() {
        for (line, path) in lines.iter().enumerate() {
            let (asked, copy) = (support_filament[layer][line], copies[layer][line]);
            let objects = if dense[copy] > count { 1 } else { dense[copy] };
            // What a nozzle was planned for is no part's choice.
            let planned = leans.get(layer).is_some_and(|lines| lines[line].is_some());
            if path.role != Role::Support && asked != 0 && asked != objects && !planned {
                parts_own[alike[copy]] = true;
            }
        }
    }
    let objects = (0..alike.len())
        .map(|copy| match own.iter().find(|own| own.object == copy) {
            Some(own) => Object::read(settings, &own.settings, parts_own[copy]),
            None => Ok(wide),
        })
        .collect::<Result<Vec<Object>, ConfigError>>()?;
    let marked = |key: &str| -> Vec<bool> {
        (settings.texts(key).into_iter().flatten())
            .map(|one| one.trim() == "1")
            .collect()
    };
    let (soluble, supporting) = (marked("filament_soluble"), marked("filament_is_support"));
    let keeps_out = |filament: usize| -> bool {
        [&soluble, &supporting]
            .iter()
            .any(|all| all.get(filament).copied().unwrap_or(false))
    };
    // What each nozzle holds, on a printer of two.
    let mut held: BTreeMap<usize, usize> = BTreeMap::new();
    if let Some(map) = nozzles {
        held.insert(map.nozzle(first), first);
    }
    let turns = crate::flush_into_objects::turns(alike, &|copy| {
        (pieces.as_ref()).is_some_and(|pieces| pieces.takes[copy].all)
    });
    let last = changes.iter().rposition(|changes| !changes.is_empty());
    for (pass, changes) in changes.iter_mut().enumerate() {
        let volumes: Vec<Change> = (changes.iter().zip(&early[pass]))
            .filter_map(|(change, early)| {
                let (old, new) = (change.old?, change.filament);
                let on = nozzles.map_or(0, |map| map.extruder(new));
                // Onto another nozzle, what that one holds is flushed out of
                // it (`cross_extruder_flush_volume`).
                let out = match nozzles {
                    Some(map) => {
                        let before = held.insert(map.nozzle(new), new);
                        match map.nozzle(old) == map.nozzle(new) {
                            true => Some(old),
                            false => before.filter(|before| *before != new),
                        }
                    }
                    None => Some(old),
                };
                let volume = out.and_then(|out| tower.flushed_on(out, new, on));
                Some(Change {
                    old,
                    new,
                    volume: volume.unwrap_or(0.0),
                    early: *early,
                })
            })
            .collect();
        // The plastic in each copy's supports on the pass; an object's is
        // that of the first of its copies.
        let mut laid: Vec<Option<[f64; 2]>> = vec![None; objects.len()];
        let mut unfit: Vec<[BTreeSet<usize>; 2]> = vec![Default::default(); objects.len()];
        if !volumes.is_empty() {
            for layer in passes.members(pass) {
                let weaves: BTreeSet<usize> = (woven.get(layer).into_iter().flatten())
                    .zip(&copies[layer])
                    .filter_map(|(woven, copy)| woven.then_some(*copy))
                    .collect();
                for (line, path) in supports.get(layer).into_iter().flatten().enumerate() {
                    if support_filament[layer][line] != 0
                        || !over_raft(rafts, heights, layer, group_at(layer, line))
                    {
                        continue;
                    }
                    let lean = (leans.get(layer).and_then(|lines| lines.get(line)))
                        .and_then(Option::as_ref);
                    if let Some(lean) = lean {
                        let kind = usize::from(path.role == Role::SupportInterface);
                        unfit[alike[copies[layer][line]]][kind].extend(
                            (volumes.iter().map(|change| change.new))
                                .filter(|filament| !lean.may(filament + 1)),
                        );
                    }
                    let both = laid[copies[layer][line]].get_or_insert_default();
                    match path.role {
                        Role::Support if weaves.contains(&copies[layer][line]) => {}
                        Role::Support => both[0] += path.volume_mm3(),
                        Role::SupportInterface => both[1] += path.volume_mm3(),
                        _ => {}
                    }
                }
            }
            for copy in (0..alike.len()).rev() {
                if alike[copy] != copy {
                    let theirs = laid[copy].take();
                    laid[alike[copy]] = laid[alike[copy]].or(theirs);
                }
            }
        }
        let (members, order) = (passes.members(pass).collect::<Vec<_>>(), order(pass));
        let (taken, left) = flush(
            &objects,
            &laid,
            &unfit,
            &volumes,
            &keeps_out,
            &turns,
            &mut |copy, done, new, left| {
                (pieces.as_mut())
                    .is_some_and(|pieces| pieces.flush(&members, copy, done, &order, new, left))
            },
        );
        if let Some(pieces) = pieces.as_mut().filter(|_| Some(pass) <= last) {
            pieces.settle(&members, &order, &keeps_out);
        }
        let of_a_change = changes.iter_mut().filter(|change| change.old.is_some());
        flushes.left.push(
            (of_a_change.zip(volumes.iter().zip(left)))
                .map(|(change, (whole, left))| {
                    (left < whole.volume).then(|| {
                        if tower.purge_in_tower {
                            change.volume = f64::from(left + tower.least_purge(whole.new));
                        }
                        f64::from(left)
                    })
                })
                .collect(),
        );
        flushes.taken.push(taken);
    }
    // On the raft nothing is taken.
    flushes.whose = (copies.into_iter().enumerate())
        .map(|(layer, lines)| {
            (lines.into_iter().enumerate())
                .map(
                    |(line, copy)| match over_raft(rafts, heights, layer, group_at(layer, line)) {
                        true => alike[copy],
                        false => usize::MAX,
                    },
                )
                .collect()
        })
        .collect();
    Ok(flushes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANY: Object = Object {
        body: true,
        dense: true,
        keeps_off: None,
    };

    fn change(old: usize, new: usize, volume: f32) -> Change {
        Change {
            old,
            new,
            volume,
            early: false,
        }
    }

    /// Without anything flushed into walls and fill.
    fn flushed(
        objects: &[Object],
        laid: &[Option<[f64; 2]>],
        changes: &[Change],
        keeps_out: &dyn Fn(usize) -> bool,
    ) -> (Vec<Taken>, Vec<f32>) {
        let turns: Vec<_> = (0..objects.len()).map(|at| (at, true)).collect();
        flush(
            objects,
            laid,
            &[],
            changes,
            keeps_out,
            &turns,
            &mut |_, _, _, _| false,
        )
    }

    fn taken(body: Option<usize>, dense: Option<usize>) -> Taken {
        Taken { body, dense }
    }

    #[test]
    fn a_change_goes_into_the_supports_until_it_is_used_up() {
        // The first object's body takes 30 of 100, its dense layers 20, the
        // second's body the rest, though there is more of it; its dense
        // layers wait for the next change.
        let (all, left) = flushed(
            &[ANY, ANY],
            &[Some([30.0, 20.0]), Some([80.0, 10.0])],
            &[change(0, 1, 100.0), change(1, 2, 25.0)],
            &|_| false,
        );
        assert_eq!(all, [taken(Some(1), Some(1)), taken(Some(1), Some(2))]);
        assert_eq!(left, [0.0, 15.0]);
    }

    #[test]
    fn a_named_filament_and_an_empty_layer_take_nothing() {
        let named = Object { body: false, ..ANY };
        let (all, left) = flushed(
            &[named, ANY],
            &[Some([30.0, 20.0]), None],
            &[change(0, 1, 100.0)],
            &|_| false,
        );
        assert_eq!(all, [taken(None, Some(1)), taken(None, None)]);
        assert_eq!(left, [80.0]);
    }

    #[test]
    fn a_nozzle_that_does_not_lay_them_is_not_flushed_into_supports() {
        // The body is too thin for filament 1's nozzle, not for the next's.
        let unfit = [[BTreeSet::from([1]), BTreeSet::new()]];
        let (all, left) = flush(
            &[ANY],
            &[Some([30.0, 20.0])],
            &unfit,
            &[change(0, 1, 100.0), change(1, 2, 100.0)],
            &|_| false,
            &[(0, true)],
            &mut |_, _, _, _| false,
        );
        assert_eq!(all, [taken(Some(2), Some(1))]);
        assert_eq!(left, [80.0, 70.0]);
    }

    #[test]
    fn a_change_with_the_layers_top_still_to_lay_is_flushed_nowhere() {
        let laid = [Some([30.0, 20.0])];
        let early = Change {
            early: true,
            ..change(0, 1, 100.0)
        };
        let (all, left) = flushed(&[ANY], &laid, &[early, change(1, 2, 100.0)], &|_| false);
        assert_eq!(all, [taken(Some(2), Some(2))]);
        assert_eq!(left, [100.0, 50.0]);
    }

    #[test]
    fn soluble_and_support_filaments_are_not_flushed_into_supports() {
        let laid = [Some([30.0, 20.0])];
        for change in [change(0, 1, 100.0), change(1, 0, 100.0)] {
            let (all, left) = flushed(&[ANY], &laid, &[change], &|filament| filament == 1);
            assert_eq!((all, left), (vec![taken(None, None)], vec![100.0]));
        }
        // Nothing to flush: nothing taken.
        let (all, left) = flushed(&[ANY], &laid, &[change(0, 1, 0.0)], &|_| false);
        assert_eq!((all, left), (vec![taken(None, None)], vec![0.0]));
    }

    #[test]
    fn a_body_keeps_off_the_dense_layers_own_filament() {
        let own = Object {
            body: true,
            dense: false,
            keeps_off: Some(1),
        };
        let laid = [Some([30.0, 20.0])];
        let changes = [change(0, 1, 50.0), change(1, 2, 50.0), change(2, 0, 50.0)];
        let (all, left) = flushed(&[own], &laid, &changes, &|_| false);
        assert_eq!(all, [taken(Some(0), None)]);
        assert_eq!(left, [50.0, 50.0, 20.0]);
    }

    /// Stabilizers, fins and fin walls stand without supports, and nothing
    /// is flushed into them there (`is_support_overriddable`,
    /// `has_support_addons`).
    #[test]
    fn what_stands_without_supports_takes_no_flush() {
        let read = |process: &str, own: &[(&str, &str)]| {
            let own: Vec<(String, String)> = (own.iter())
                .map(|(key, value)| ((*key).into(), (*value).into()))
                .collect();
            let made = Object::read(&Settings::from_json(process).unwrap(), &own, false).unwrap();
            [made.body, made.dense]
        };
        let alone = r#"{"stabilizer_supports": "auto"}"#;
        assert_eq!(read(alone, &[]), [false; 2]);
        for (key, value) in [
            ("enable_support", "1"),
            ("enforce_support_layers", "3"),
            ("raft_layers", "2"),
        ] {
            assert_eq!(read(alone, &[(key, value)]), [true; 2], "{key}");
        }
        let on = r#"{"enable_support": "1"}"#;
        assert_eq!(read(on, &[]), [true; 2]);
        assert_eq!(read(on, &[("enable_support", "0")]), [false; 2]);
        assert_eq!(read(on, &[("flush_into_support", "0")]), [false; 2]);
    }
}
