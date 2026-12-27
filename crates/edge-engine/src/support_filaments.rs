//! Which turn of its layer each support line is laid in: that of the
//! filament chosen for it (`support_filament`,
//! `support_interface_filament`, of the plate, an object or a part), or
//! of one already in use where any will do, a change flushed into it first
//! of all (`crate::flush_into_support`; GCode.cpp `process_layer`).

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use edge_config::{ConfigError, Settings};
use edge_extrusion::{ExtrusionPath, Role};
use edge_support::Nozzle;

use crate::flush_into_support::Taken;

/// Takes the filament each line is asked to be laid in off the lines, and
/// nothing else their part numbers say
/// (`edge_support::generate_with`), those above `count` the first, as the
/// reference has it (PrintObject.cpp `clamp_exturder_to_default`). The
/// body's stripes in woven layers are asked for in `woven` where no
/// filament is chosen for them: a layer of nothing but supports has only
/// the dense layers' in use (ToolOrdering.cpp, `interlock_woven`).
pub(crate) fn taken(
    supports: &mut [Vec<ExtrusionPath>],
    count: usize,
    woven: usize,
) -> Vec<Vec<usize>> {
    (supports.iter_mut())
        .map(|lines| {
            (lines.iter_mut())
                .map(|line| {
                    let round = edge_support::round(line.part);
                    match std::mem::replace(&mut line.part, round) {
                        edge_support::WOVEN => woven,
                        asked => match edge_support::made_for(asked) {
                            Some((own, planned)) => usize::from(planned) * own as usize,
                            None => (asked & !round) as usize,
                        },
                    }
                })
                .map(|asked| match asked {
                    beyond if beyond > count => 1,
                    asked => asked,
                })
                .collect()
        })
        .collect()
}

/// Which lines are the body's stripes in woven layers, before [`taken`]
/// takes that off them.
pub(crate) fn woven(supports: &[Vec<ExtrusionPath>]) -> Vec<Vec<bool>> {
    (supports.iter())
        .map(|lines| (lines.iter().map(|line| edge_support::is_stripe(line.part))).collect())
        .collect()
}

/// On nozzles of two sizes, or for a line one nozzle does not reach, what
/// lays a support line that no filament is chosen for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Lean {
    /// The filament its width is of; 0 for none more than the others.
    pub own: usize,
    /// Those that lay it as well: their nozzles lay its height and are no
    /// finer than its own. None for one planned for its own.
    pub others: Vec<usize>,
    /// Whether no other nozzle than theirs reaches it.
    pub bound: bool,
}

impl Lean {
    pub(crate) fn may(&self, filament: usize) -> bool {
        filament == self.own || self.others.contains(&filament)
    }
}

/// By layer and line, what lays those no filament is chosen for on nozzles
/// of two sizes, `nozzles` those of the plate, before [`taken`] takes that
/// off the lines.
pub(crate) fn leaning(
    supports: &[Vec<ExtrusionPath>],
    nozzles: &[Nozzle],
) -> Vec<Vec<Option<Lean>>> {
    let lean = |line: &ExtrusionPath| {
        let (own, planned) = edge_support::made_for(line.part)?;
        let own = own as usize;
        let size = (nozzles.iter())
            .find(|nozzle| nozzle.filament == own)?
            .diameter;
        let others = (nozzles.iter())
            .filter(|nozzle| {
                !planned
                    && nozzle.filament != own
                    && !nozzle.soluble
                    && nozzle.diameter > size - 1e-4
                    && nozzle.lays(line.flow.height)
            })
            .map(|nozzle| nozzle.filament)
            .collect();
        Some(Lean {
            own,
            others,
            bound: false,
        })
    };
    (supports.iter())
        .map(|lines| lines.iter().map(lean).collect())
        .collect()
}

/// Asks for the own filament of each line that goes by its nozzle.
pub(crate) fn ask_for_own(asked: &mut [Vec<usize>], leans: &[Vec<Option<Lean>>]) {
    for (asked, lean) in (asked.iter_mut().flatten()).zip(leans.iter().flatten()) {
        if let Some(own) = lean {
            *asked = own.own;
        }
    }
}

/// Asks for the own filament of a line that none of its layer's lays.
/// `on` gives those something else on a layer is laid in, of all of `used`;
/// where that is none, the one in hand lays it, whichever it is.
pub(crate) fn settle_leaning(
    asked: &mut [Vec<usize>],
    leans: &[Vec<Option<Lean>>],
    used: &[usize],
    on: &dyn Fn(usize) -> BTreeSet<usize>,
) {
    for (layer, (asked, leans)) in asked.iter_mut().zip(leans).enumerate() {
        if leans.iter().all(Option::is_none) {
            continue;
        }
        let mut here = on(layer);
        here.extend(asked.iter().copied().filter(|filament| *filament != 0));
        for (asked, lean) in asked.iter_mut().zip(leans) {
            let Some(own) = lean.as_ref().filter(|_| *asked == 0) else {
                continue;
            };
            let laid = match here.is_empty() {
                true => used.iter().all(|filament| own.may(*filament)),
                false => here.iter().any(|filament| own.may(*filament)),
            };
            if !laid {
                *asked = own.own;
            }
        }
    }
}

/// Keeps the supports no filament is chosen for, and that one of two nozzles
/// does not reach, to the filaments that are not on that nozzle. What an
/// object (`owners`, by layer and line; none where there is one) has of them
/// on a layer goes together, in one filament (SupportFilament.cpp
/// `support_layer_filaments`): not one side of a part in another than the
/// rest. Where no nozzle reaches all of it, each line goes by itself; the
/// reference leaves it to a nozzle that does not reach.
///
/// `kept_off` has for each nozzle (from 0) the filaments (from 1) known not
/// to be on it, of which `filaments` may lay supports, and `last` where none
/// of those does: the ones that dissolve. On a layer where none
/// of them prints, `on` giving those that do, the supports ask for one.
/// Where there are none, `free` says that the map is still to be made: the
/// first that does for them is then kept off that nozzle.
#[expect(clippy::too_many_arguments, reason = "one use")]
pub(crate) fn settle_reach(
    asked: &mut [Vec<usize>],
    leans: &mut Vec<Vec<Option<Lean>>>,
    supports: &[Vec<ExtrusionPath>],
    owners: &[Vec<usize>],
    kept_off: &mut [BTreeSet<usize>],
    filaments: &[usize],
    last: &[usize],
    free: bool,
    lays: &dyn Fn(usize, usize, &ExtrusionPath) -> bool,
    on: &dyn Fn(usize) -> BTreeSet<usize>,
) {
    leans.resize_with(supports.len(), Vec::new);
    for (layer, lines) in supports.iter().enumerate() {
        leans[layer].resize(lines.len(), None);
        // The nozzles that do not reach a line, of those left to any.
        let missed: Vec<Option<Vec<usize>>> = (lines.iter().enumerate())
            .map(|(at, line)| {
                let out = |nozzle: &usize| !lays(*nozzle, layer, line);
                (asked[layer][at] == 0).then(|| (0..kept_off.len()).filter(out).collect())
            })
            .collect();
        if missed.iter().flatten().all(Vec::is_empty) {
            continue;
        }
        let owner = |at: usize| owners.get(layer).and_then(|own| own.get(at)).copied();
        let mut parts: Vec<(Vec<usize>, Vec<usize>)> = Vec::new();
        for (at, own) in missed.iter().enumerate() {
            let Some(own) = own else { continue };
            let alike = |(lines, _): &&mut (Vec<usize>, Vec<usize>)| {
                owner(lines[0]) == owner(at) && leans[layer][lines[0]] == leans[layer][at]
            };
            match parts.iter_mut().find(alike) {
                Some((lines, out)) => {
                    lines.push(at);
                    out.extend(
                        own.iter()
                            .filter(|own| !out.contains(own))
                            .copied()
                            .collect::<Vec<_>>(),
                    );
                }
                None => parts.push((vec![at], own.clone())),
            }
        }
        let parts = parts.into_iter().flat_map(|(lines, out)| match out.len() {
            2.. => (lines.into_iter())
                .map(|at| (vec![at], missed[at].clone().unwrap_or_default()))
                .collect(),
            _ => vec![(lines, out)],
        });
        let mut here = on(layer);
        here.extend(asked[layer].iter().copied().filter(|own| *own != 0));
        for (lines, out) in parts {
            // A line neither reaches is refused with the rest of the plan.
            let [nozzle] = out[..] else { continue };
            let lean = leans[layer][lines[0]].clone();
            let does = |of: &[usize], filament: &usize| {
                of.contains(filament) && (lean.as_ref()).is_none_or(|own| own.may(*filament))
            };
            let beyond = |filament: &usize| {
                (kept_off.iter().enumerate())
                    .any(|(other, own)| other != nozzle && own.contains(filament))
            };
            if free && !(kept_off[nozzle].iter()).any(|own| does(filaments, own)) {
                let first = [filaments, last].into_iter().find_map(|of| {
                    (here.iter().chain(of)).find(|own| does(of, own) && !beyond(own))
                });
                if let Some(first) = first.copied() {
                    kept_off[nozzle].insert(first);
                }
            }
            let of = |of: &[usize]| -> Vec<usize> {
                (kept_off[nozzle].iter().copied())
                    .filter(|own| does(of, own))
                    .collect()
            };
            let may = Some(of(filaments)).filter(|own| !own.is_empty());
            let may = may.unwrap_or_else(|| of(last));
            let printing = may.iter().any(|own| here.contains(own));
            let Some(first) = may.first().copied() else {
                continue;
            };
            // Of those the layer is printed in the one that comes first on it
            // (`Tools::settle`), unless the line is as wide as one's nozzle.
            let own = match (printing, &lean) {
                (false, _) => first,
                (true, Some(lean)) if may.contains(&lean.own) => lean.own,
                (true, _) => 0,
            };
            let lean = Lean {
                own,
                others: may.into_iter().filter(|other| *other != own).collect(),
                bound: true,
            };
            for at in lines {
                if !printing {
                    asked[layer][at] = own;
                    here.insert(own);
                }
                leans[layer][at] = Some(lean.clone());
            }
        }
    }
}

/// The filament a part's supports are woven with where none is chosen for
/// their body: the first of `model`, those it is printed in, that is not
/// their dense layers' and does not dissolve; 0 for any without one.
pub(crate) fn weaves_with(
    settings: &Settings,
    model: impl IntoIterator<Item = usize>,
    names: crate::Names,
) -> Result<usize, ConfigError> {
    let dense = settings.integer("support_interface_filament")?.unwrap_or(0);
    let soluble = settings.texts("filament_soluble").unwrap_or_default();
    Ok((model.into_iter())
        .filter(|filament| {
            *filament as i64 != dense
                && (soluble.get(filament.wrapping_sub(1))).is_none_or(|own| own.trim() != "1")
        })
        .min_by_key(|filament| names.of(*filament))
        .unwrap_or(0))
}

/// What each support line may be laid in.
pub(crate) struct Tools {
    /// The group of objects each line is of, by layer.
    group: Vec<Vec<usize>>,
    /// The filament each is asked to be laid in, from 1, and 0 for any.
    asked: Vec<Vec<usize>>,
    /// What lays those that go by their nozzles; empty where none does.
    leans: Vec<Vec<Option<Lean>>>,
    /// Which filaments dissolve.
    soluble: Vec<bool>,
    /// By group, the filament of its dense layers, 0 for any.
    dense: Vec<usize>,
    /// Whose each line is, the place of an object among the plate's; none
    /// where there is only one.
    whose: Vec<Vec<usize>>,
    /// By object, the filaments only some part's dense layers are laid in
    /// (`PrintObject::support_group_interface_extruders`). Not by group:
    /// another object in the same settings knows nothing of the part.
    a_parts: BTreeMap<usize, BTreeSet<usize>>,
    /// The filament each line is laid in ([`Self::settle`]), from 1, and
    /// whether it is among those a change is flushed into, which are laid
    /// before anything else in that filament.
    laid: Vec<Vec<(usize, bool)>>,
}

impl Tools {
    /// `group` is each line's group of objects, whose settings are
    /// `groups`' from 1 on and the plate's for 0; none where all are the
    /// plate's. `whose` is each line's object.
    pub(crate) fn new(
        supports: &[Vec<ExtrusionPath>],
        (group, whose): (Vec<Vec<usize>>, Vec<Vec<usize>>),
        asked: Vec<Vec<usize>>,
        leans: Vec<Vec<Option<Lean>>>,
        plate: &Settings,
        groups: &[Arc<Settings>],
    ) -> Result<Self, ConfigError> {
        let count = crate::regions::filaments_in(plate);
        let dense = std::iter::once(plate)
            .chain(groups.iter().map(|own| &**own))
            .map(|settings| {
                let filament = settings.integer("support_interface_filament")?;
                let filament = filament.map_or(0, |own| usize::try_from(own).unwrap_or(0));
                Ok(if filament > count { 1 } else { filament })
            })
            .collect::<Result<Vec<usize>, ConfigError>>()?;
        let mut tools = Self {
            group,
            asked,
            leans,
            soluble: plate
                .texts("filament_soluble")
                .map(|all| all.iter().map(|one| one.trim() == "1").collect())
                .unwrap_or_default(),
            dense,
            whose,
            a_parts: BTreeMap::new(),
            laid: Vec::new(),
        };
        for (layer, lines) in supports.iter().enumerate() {
            for (at, line) in lines.iter().enumerate() {
                let (own, filament) = (tools.group_of(layer, at), tools.asked[layer][at]);
                if line.role != Role::Support
                    && filament != 0
                    && tools.lean(layer, at).is_none()
                    && filament != tools.dense[own]
                {
                    let whose = tools.object_of(layer, at);
                    tools.a_parts.entry(whose).or_default().insert(filament);
                }
            }
        }
        Ok(tools)
    }

    fn group_of(&self, layer: usize, line: usize) -> usize {
        (self.group.get(layer).and_then(|lines| lines.get(line)))
            .copied()
            .unwrap_or(0)
    }

    fn object_of(&self, layer: usize, line: usize) -> usize {
        (self.whose.get(layer).and_then(|lines| lines.get(line)))
            .copied()
            .unwrap_or(0)
    }

    fn lean(&self, layer: usize, line: usize) -> Option<&Lean> {
        self.leans.get(layer)?.get(line)?.as_ref()
    }

    /// Whether `filament` does for a line of `role` that may be laid in
    /// any: not one whose nozzle does not lay it, one that dissolves, one only a part's dense layers are laid
    /// in, or for the body the dense layers' own. None for a line that is
    /// asked to be laid in one.
    pub(crate) fn suits(
        &self,
        layer: usize,
        line: usize,
        role: Role,
        filament: usize,
    ) -> Option<bool> {
        if self.asked[layer][line] != 0 {
            return None;
        }
        let own = self.group_of(layer, line);
        let soluble = (self.soluble.get(filament - 1)).is_some_and(|soluble| *soluble);
        let a_parts = (self.a_parts.get(&self.object_of(layer, line)))
            .is_some_and(|all| all.contains(&filament));
        let dense = role == Role::Support && filament == self.dense[own];
        let lays = (self.lean(layer, line)).is_none_or(|own| own.may(filament));
        Some(lays && !soluble && !a_parts && !dense)
    }

    /// The filament every line is laid in, of those of `order`, its layer's
    /// from 1 in the order they print there, on a shared pass the whole
    /// pass's: the one asked for, else the one flushed into it (`taken`, by
    /// layer and line), else its own nozzle's, else the first that suits it,
    /// else the first.
    pub(crate) fn settle(
        &mut self,
        supports: &[Vec<ExtrusionPath>],
        order: &dyn Fn(usize) -> Vec<usize>,
        taken: &dyn Fn(usize, usize) -> Taken,
    ) {
        self.laid = (supports.iter().enumerate())
            .map(|(layer, lines)| {
                let order = match lines.is_empty() {
                    true => Vec::new(),
                    false => order(layer),
                };
                (lines.iter().enumerate())
                    .map(|(at, line)| {
                        let taken = taken(layer, at);
                        let [body, dense] = [taken.body, taken.dense]
                            .map(|filament| filament.map(|filament| filament + 1));
                        let is_body = line.role == Role::Support;
                        let into = if is_body { body } else { dense };
                        let filament = match self.asked[layer][at] {
                            0 => into.unwrap_or_else(|| {
                                let own = self.lean(layer, at).map(|own| own.own);
                                (order.iter().copied())
                                    .filter(|filament| Some(*filament) == own)
                                    .chain(order.iter().copied())
                                    .find(|filament| {
                                        !(is_body && dense == Some(*filament))
                                            && self.suits(layer, at, line.role, *filament)
                                                == Some(true)
                                    })
                                    // Rather in the dense layers' own, or one
                                    // that dissolves, than from a nozzle that
                                    // does not lay it.
                                    .or_else(|| {
                                        let lean = self.lean(layer, at).filter(|own| own.bound)?;
                                        order.iter().copied().find(|own| lean.may(*own))
                                    })
                                    .or(order.first().copied())
                                    .unwrap_or(0)
                            }),
                            asked => asked,
                        };
                        let flushed = filament != 0 && [body, dense].contains(&Some(filament));
                        (filament, flushed)
                    })
                    .collect()
            })
            .collect();
    }

    /// Whether some of the layer's lines are laid in `filament`, those a
    /// change is flushed into or the others.
    pub(crate) fn lays(&self, layer: usize, filament: usize, flushed: bool) -> bool {
        (self.laid.get(layer)).is_some_and(|lines| lines.contains(&(filament, flushed)))
    }

    /// The filament, from 1, a line is laid in; 0 for whichever comes first.
    pub(crate) fn laid_in(&self, layer: usize, line: usize) -> usize {
        (self.laid.get(layer).and_then(|lines| lines.get(line)))
            .map_or(0, |(filament, _)| *filament)
    }

    /// The turn, an index into `entries` (each one's layer and filament, and
    /// whether it lays what a change is flushed into, supports first), of every support
    /// line: the first in its filament, else the first of its layer. Empty where all of each layer's go with the
    /// turn that starts it. A layer's turns need not follow one another:
    /// between those of a shared pass lie the other layers' of the pass.
    /// `own_height` is which of them end at their layer's own top, as
    /// supports do, and not with a thinner layer under it
    /// (`crate::sublayers`); all of them where it is empty.
    /// `one_by_one` says that the copies are printed one after another: the
    /// filament that starts the plate's layer need not start a copy's, so
    /// each line's turn is told wherever a layer has more than one.
    pub(crate) fn turns(
        &self,
        supports: &[Vec<ExtrusionPath>],
        entries: &[(usize, usize, bool)],
        own_height: &[bool],
        one_by_one: bool,
    ) -> Vec<Vec<usize>> {
        let mut on: Vec<Vec<usize>> = vec![Vec::new(); supports.len()];
        for (entry, (layer, ..)) in entries.iter().enumerate() {
            if own_height.get(entry) != Some(&false)
                && let Some(turns) = on.get_mut(*layer)
            {
                turns.push(entry);
            }
        }
        let mut turns = Vec::with_capacity(supports.len());
        let mut apart = own_height.contains(&false);
        for (layer, (lines, here)) in supports.iter().zip(&on).enumerate() {
            let first = here.first().copied().unwrap_or(entries.len());
            let on_layer: Vec<usize> = (0..lines.len())
                .map(|at| {
                    let (filament, flushed) = self.laid[layer][at];
                    (here.iter().copied())
                        .find(|turn| entries[*turn] == (layer, filament, flushed))
                        .unwrap_or(first)
                })
                .collect();
            apart |= on_layer.iter().any(|turn| *turn != first)
                || (one_by_one && here.len() > 1 && !lines.is_empty());
            turns.push(on_layer);
        }
        if !apart {
            turns.clear();
        }
        turns
    }
}

#[cfg(test)]
mod tests {
    use edge_config::Value;
    use edge_extrusion::Flow;

    use super::*;

    fn line(role: Role, part: u32) -> ExtrusionPath {
        ExtrusionPath {
            points: Vec::new(),
            role,
            flow: Flow::new(0.4, 0.2, 0.4).unwrap(),
            in_turn: false,
            part,
        }
    }

    /// Nozzle 0 reaches lines of parts 1 and 2, nozzle 1 those of 1 and 3.
    #[test]
    fn an_objects_supports_on_a_layer_go_together() {
        let lays = |nozzle: usize, _: usize, line: &ExtrusionPath| match line.part {
            1 => true,
            2 => nozzle == 0,
            _ => nozzle == 1,
        };
        let settled = |parts: &[u32], owners: &[usize]| {
            let lines: Vec<_> = (parts.iter())
                .map(|own| line(Role::Support, *own))
                .collect();
            let (mut asked, mut leans) = (vec![vec![0; lines.len()]], Vec::new());
            // Filament 1 is on nozzle 0, filament 2 on nozzle 1.
            let mut off = [BTreeSet::from([2]), BTreeSet::from([1])];
            settle_reach(
                &mut asked,
                &mut leans,
                &[lines],
                &[owners.to_vec()],
                &mut off,
                &[1, 2],
                &[],
                false,
                &lays,
                &|_| BTreeSet::from([1, 2]),
            );
            let laid = |own: &Option<Lean>| own.as_ref().map_or(vec![], |own| own.others.clone());
            leans[0].iter().map(laid).collect::<Vec<_>>()
        };
        // One's lines all follow the one that a single nozzle reaches.
        assert_eq!(settled(&[1, 2, 1], &[0, 0, 0]), [[1], [1], [1]]);
        let other = settled(&[1, 3, 1, 1], &[0, 0, 0, 1]);
        assert_eq!(other, [vec![2], vec![2], vec![2], vec![]]);
        // No nozzle reaches all of it: line by line.
        assert_eq!(settled(&[1, 2, 3], &[0, 0, 0]), [vec![], vec![1], vec![2]]);
    }

    #[test]
    fn a_woven_stripe_is_laid_in_what_the_part_is_printed_in() {
        let mut lines = vec![vec![
            line(Role::Support, edge_support::WOVEN),
            line(Role::Support, 0),
            line(Role::SupportInterface, 2),
            line(Role::SupportInterface, 9),
        ]];
        assert_eq!(woven(&lines), [[true, false, false, false]]);
        assert_eq!(taken(&mut lines, 4, 3), [[3, 0, 2, 1]]);
        assert!(lines[0].iter().all(|line| line.part == 0));
        // Not in the dense layers' own, nor in one that dissolves.
        let plate = plate("0", "1", ["0", "1", "0"]);
        assert_eq!(
            weaves_with(&plate, [3, 1, 2], crate::Names::default()).unwrap(),
            3
        );
        assert_eq!(
            weaves_with(&plate, [1, 2], crate::Names::default()).unwrap(),
            0
        );
    }

    /// A line that may begin anywhere still may once its filament is known.
    #[test]
    fn a_line_that_goes_round_still_does() {
        let round = ExtrusionPath::ROUND;
        let mut lines = vec![vec![
            line(Role::Support, round),
            line(Role::SupportInterface, round | 2),
            line(Role::SupportInterface, 2),
        ]];
        assert_eq!(taken(&mut lines, 4, 0), [[0, 2, 2]]);
        let parts: Vec<u32> = lines[0].iter().map(|line| line.part).collect();
        assert_eq!(parts, [round, round, 0]);
        assert!(lines[0][1].goes_round() && !lines[0][2].goes_round());
    }

    fn lean(own: usize, others: &[usize]) -> Option<Lean> {
        Some(Lean {
            own,
            others: others.to_vec(),
            bound: false,
        })
    }

    /// On nozzles of two sizes the filament a line is made for is asked for
    /// only where nothing beside it lays it.
    #[test]
    fn a_line_goes_to_another_nozzle_only_where_its_own_lays_nothing_else() {
        let asked = || vec![vec![0, 1], vec![0, 0], vec![0, 0]];
        let leans = || {
            vec![
                vec![lean(2, &[1, 3]), None],
                vec![lean(2, &[3]), None],
                vec![lean(2, &[1, 3]), None],
            ]
        };
        let on = |layer: usize| BTreeSet::from_iter([1].into_iter().filter(|_| layer == 1));
        let mut filaments = asked();
        settle_leaning(&mut filaments, &leans(), &[1, 2, 3], &on);
        // The second layer's only other is no match for it; on the third is
        // nothing at all, and whichever is in hand lays it.
        assert_eq!(filaments, [[0, 1], [2, 0], [0, 0]]);
        // But for one of the plate's that cannot.
        let mut filaments = asked();
        settle_leaning(&mut filaments, &leans(), &[1, 2, 3, 4], &on);
        assert_eq!(filaments[2], [2, 0]);
        let mut filaments = asked();
        ask_for_own(&mut filaments, &leans());
        assert_eq!(filaments, [[2, 1], [2, 0], [2, 0]]);
        // Laid in its own where that is there, else in one that lays it,
        // or in what is flushed into it.
        let plate = plate("0", "0", ["0", "0", "0"]);
        let supports = [vec![line(Role::Support, 0)]];
        let laid = |order: &[usize], flushed: Option<usize>| {
            let mut tools = Tools::new(
                &supports,
                Default::default(),
                vec![vec![0]],
                vec![vec![lean(2, &[3])]],
                &plate,
                &[],
            )
            .unwrap();
            let taken = Taken {
                body: flushed.map(|filament| filament - 1),
                dense: None,
            };
            tools.settle(&supports, &|_| order.to_vec(), &|_, _| taken);
            tools.laid[0][0].0
        };
        assert_eq!(laid(&[1, 3, 2], None), 2);
        assert_eq!(laid(&[1, 3], None), 3);
        assert_eq!(laid(&[1, 3, 2], Some(3)), 3);
    }

    fn plate(body: &str, dense: &str, soluble: [&str; 3]) -> Settings {
        let mut plate = Settings::default();
        plate.insert("support_filament", Value::One(body.to_owned()));
        plate.insert("support_interface_filament", Value::One(dense.to_owned()));
        let all = |values: [&str; 3]| Value::Many(values.map(str::to_owned).to_vec());
        plate.insert("filament_diameter", all(["1.75"; 3]));
        plate.insert("filament_soluble", all(soluble));
        plate
    }

    /// The turns of a body line and a dense line on one layer.
    fn turns_of(plate: &Settings, asked: [usize; 2], entries: &[(usize, usize)]) -> Vec<usize> {
        turns_with(plate, asked, entries, Taken::default())
    }

    /// The same where changes are flushed into them.
    fn turns_with(
        plate: &Settings,
        asked: [usize; 2],
        entries: &[(usize, usize)],
        taken: Taken,
    ) -> Vec<usize> {
        let supports = [vec![
            line(Role::Support, 0),
            line(Role::SupportInterface, 0),
        ]];
        let mut tools = Tools::new(
            &supports,
            Default::default(),
            vec![asked.to_vec()],
            Vec::new(),
            plate,
            &[],
        )
        .unwrap();
        let order: Vec<usize> = entries.iter().map(|entry| entry.1).collect();
        tools.settle(&supports, &|_| order.clone(), &|_, _| taken);
        let entries: Vec<_> = (entries.iter())
            .flat_map(|(layer, filament)| {
                let flushes = tools.lays(*layer, *filament, true);
                let own = (*layer, *filament, false);
                (flushes.then_some((*layer, *filament, true)).into_iter()).chain([own])
            })
            .collect();
        tools
            .turns(&supports, &entries, &[], false)
            .pop()
            .unwrap_or_default()
    }

    #[test]
    fn a_line_is_laid_in_the_filament_asked_for() {
        let plate = plate("3", "2", ["0"; 3]);
        assert_eq!(turns_of(&plate, [3, 2], &[(0, 1), (0, 2), (0, 3)]), [2, 1]);
    }

    #[test]
    fn a_filament_of_one_objects_part_is_free_to_the_next() {
        // Two objects in the plate's settings, a part of the second with
        // dense layers of its own in filament 2, which comes first.
        let plate = plate("0", "0", ["0"; 3]);
        let (body, dense) = (line(Role::Support, 0), line(Role::SupportInterface, 0));
        let supports = [vec![body.clone(), dense.clone(), body, dense]];
        let whose = vec![vec![0, 0, 1, 1]];
        let asked = vec![vec![0, 0, 0, 2]];
        let mut tools = Tools::new(
            &supports,
            (Vec::new(), whose),
            asked,
            Vec::new(),
            &plate,
            &[],
        )
        .unwrap();
        tools.settle(&supports, &|_| vec![2, 1], &|_, _| Taken::default());
        let laid: Vec<usize> = tools.laid[0]
            .iter()
            .map(|(filament, _)| *filament)
            .collect();
        assert_eq!(laid, [2, 2, 1, 2]);
    }

    #[test]
    fn a_shared_pass_goes_from_layer_to_layer_and_back() {
        // Layers 1 and 2 in one pass of filament 1, then of 2.
        let plate = plate("0", "2", ["0"; 3]);
        let lines = || vec![line(Role::Support, 0), line(Role::SupportInterface, 0)];
        let supports = [Vec::new(), lines(), lines()];
        let asked = vec![Vec::new(), vec![0, 2], vec![0, 2]];
        let entries = [(0, 1), (1, 1), (2, 1), (1, 2), (2, 2)];
        let mut tools = Tools::new(
            &supports,
            Default::default(),
            asked,
            Vec::new(),
            &plate,
            &[],
        )
        .unwrap();
        tools.settle(&supports, &|_| vec![1, 2], &|_, _| Taken::default());
        let turns = tools.turns(
            &supports,
            &entries.map(|(layer, own)| (layer, own, false)),
            &[],
            false,
        );
        assert_eq!(turns, [vec![], vec![1, 3], vec![2, 4]]);
    }

    #[test]
    fn what_a_change_is_flushed_into_has_a_turn_of_its_own() {
        let into = |body: Option<usize>, dense: Option<usize>| Taken { body, dense };
        let entries = [(0, 1), (0, 2)];
        let any = plate("0", "0", ["0"; 3]);
        // Turns: filament 1, 2 flushing, 2.
        assert_eq!(
            turns_with(&any, [0, 0], &entries, into(Some(1), Some(1))),
            [1, 1]
        );
        // The dense layers left over go with the layer's first filament.
        assert_eq!(
            turns_with(&any, [0, 0], &entries, into(Some(1), None)),
            [1, 0]
        );
        // The body keeps off what the dense layers took: turns 1 flushing,
        // 1, 2.
        assert_eq!(
            turns_with(&any, [0, 0], &entries, into(None, Some(0))),
            [2, 0]
        );
        // A named filament stays.
        let named = plate("0", "1", ["0"; 3]);
        assert_eq!(
            turns_with(&named, [0, 1], &entries, into(Some(1), None)),
            [1, 0]
        );
    }

    #[test]
    fn a_body_in_any_filament_keeps_off_the_dense_layers_own() {
        // Filament 2, the dense layers', starts the layer.
        let entries = [(0, 2), (0, 1)];
        let dense = plate("0", "2", ["0"; 3]);
        assert_eq!(turns_of(&dense, [0, 2], &entries), [1, 0]);
        // Alone on the layer it lays both.
        assert!(turns_of(&dense, [0, 2], &[(0, 2)]).is_empty());
    }

    #[test]
    fn a_layer_printed_in_a_pass_with_another_finds_its_own_turns() {
        let plate = plate("3", "2", ["0"; 3]);
        let supports = vec![vec![line(Role::Support, 0), line(Role::SupportInterface, 0)]; 2];
        let entries = [(0, 2), (1, 2), (0, 3), (1, 3)];
        let asked = vec![vec![3, 2]; 2];
        let mut tools = Tools::new(
            &supports,
            Default::default(),
            asked,
            Vec::new(),
            &plate,
            &[],
        )
        .unwrap();
        tools.settle(&supports, &|_| vec![2, 3], &|_, _| Taken::default());
        let turns = tools.turns(
            &supports,
            &entries.map(|(layer, own)| (layer, own, false)),
            &[],
            false,
        );
        assert_eq!(turns, [[2, 0], [3, 1]]);
    }

    #[test]
    fn any_filament_is_one_that_does_not_dissolve() {
        let entries = [(0, 1), (0, 2)];
        let plain = plate("0", "0", ["0"; 3]);
        assert!(turns_of(&plain, [0, 0], &entries).is_empty());
        let dissolving = plate("0", "0", ["1", "0", "0"]);
        assert_eq!(turns_of(&dissolving, [0, 0], &entries), [1, 1]);
    }

    #[test]
    fn a_filament_the_print_has_not_is_the_first() {
        let mut supports = vec![vec![
            line(Role::Support, 5),
            line(Role::SupportInterface, 2),
        ]];
        assert_eq!(taken(&mut supports, 3, 0), [vec![1, 2]]);
        assert!(supports[0].iter().all(|line| line.part == 0));
    }
}
