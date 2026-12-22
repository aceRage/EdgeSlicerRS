//! Which turn of its layer each support line is laid in: that of the
//! filament chosen for it (`support_filament`,
//! `support_interface_filament`, of the plate, an object or a part), or
//! of one already in use where any will do (GCode.cpp `process_layer`).

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use edge_config::{ConfigError, Settings};
use edge_extrusion::{ExtrusionPath, Role};

/// Takes the filament each line is asked to be laid in off the lines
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
                .map(|line| match std::mem::take(&mut line.part) {
                    edge_support::WOVEN => woven,
                    asked => asked as usize,
                })
                .map(|asked| match asked {
                    beyond if beyond > count => 1,
                    asked => asked,
                })
                .collect()
        })
        .collect()
}

/// The filament a part's supports are woven with where none is chosen for
/// their body: the first of `model`, those it is printed in, that is not
/// their dense layers' and does not dissolve; 0 for any without one.
pub(crate) fn weaves_with(
    settings: &Settings,
    model: impl IntoIterator<Item = usize>,
) -> Result<usize, ConfigError> {
    let dense = settings.integer("support_interface_filament")?.unwrap_or(0);
    let soluble = settings.texts("filament_soluble").unwrap_or_default();
    Ok((model.into_iter())
        .filter(|filament| {
            *filament as i64 != dense
                && (soluble.get(filament.wrapping_sub(1))).is_none_or(|own| own.trim() != "1")
        })
        .min()
        .unwrap_or(0))
}

/// What each support line may be laid in.
pub(crate) struct Tools {
    /// The group of objects each line is of, by layer.
    group: Vec<Vec<usize>>,
    /// The filament each is asked to be laid in, from 1, and 0 for any.
    asked: Vec<Vec<usize>>,
    /// Which filaments dissolve.
    soluble: Vec<bool>,
    /// By group, the filament of its dense layers, 0 for any, and those
    /// only some part's dense layers are laid in.
    dense: Vec<usize>,
    a_parts: BTreeMap<usize, BTreeSet<usize>>,
}

impl Tools {
    /// `group` is each line's group of objects, whose settings are
    /// `groups`' from 1 on and the plate's for 0; none where all are the
    /// plate's.
    pub(crate) fn new(
        supports: &[Vec<ExtrusionPath>],
        group: Vec<Vec<usize>>,
        asked: Vec<Vec<usize>>,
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
            soluble: plate
                .texts("filament_soluble")
                .map(|all| all.iter().map(|one| one.trim() == "1").collect())
                .unwrap_or_default(),
            dense,
            a_parts: BTreeMap::new(),
        };
        for (layer, lines) in supports.iter().enumerate() {
            for (at, line) in lines.iter().enumerate() {
                let (own, filament) = (tools.group_of(layer, at), tools.asked[layer][at]);
                if line.role == Role::SupportInterface
                    && filament != 0
                    && filament != tools.dense[own]
                {
                    tools.a_parts.entry(own).or_default().insert(filament);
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

    /// Whether `filament` does for a line of `role` that may be laid in
    /// any: not one that dissolves, one only a part's dense layers are laid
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
        let a_parts = (self.a_parts.get(&own)).is_some_and(|all| all.contains(&filament));
        let dense = role != Role::SupportInterface && filament == self.dense[own];
        Some(!soluble && !a_parts && !dense)
    }

    /// The turn, an index into `entries` (each one's layer and filament),
    /// of every support line: the first in a filament that suits it, else
    /// the first of its layer. Empty where all of each layer's go with the
    /// turn that starts it. A layer's turns need not follow one another:
    /// between those of a shared pass lie the other layers' of the pass.
    pub(crate) fn turns(
        &self,
        supports: &[Vec<ExtrusionPath>],
        entries: &[(usize, usize)],
    ) -> Vec<Vec<usize>> {
        let mut on: Vec<Vec<usize>> = vec![Vec::new(); supports.len()];
        for (entry, (layer, _)) in entries.iter().enumerate() {
            if let Some(turns) = on.get_mut(*layer) {
                turns.push(entry);
            }
        }
        let mut turns = Vec::with_capacity(supports.len());
        let mut apart = false;
        for (layer, (lines, here)) in supports.iter().zip(&on).enumerate() {
            let first = here.first().copied().unwrap_or(entries.len());
            let on_layer: Vec<usize> = (lines.iter().enumerate())
                .map(|(at, line)| {
                    (here.iter().copied())
                        .find(|turn| {
                            let filament = entries[*turn].1;
                            (self.suits(layer, at, line.role, filament))
                                .unwrap_or_else(|| self.asked[layer][at] == filament)
                        })
                        .unwrap_or(first)
                })
                .collect();
            apart |= on_layer.iter().any(|turn| *turn != first);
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

    #[test]
    fn a_woven_stripe_is_laid_in_what_the_part_is_printed_in() {
        let mut lines = vec![vec![
            line(Role::Support, edge_support::WOVEN),
            line(Role::Support, 0),
            line(Role::SupportInterface, 2),
            line(Role::SupportInterface, 9),
        ]];
        assert_eq!(taken(&mut lines, 4, 3), [[3, 0, 2, 1]]);
        assert!(lines[0].iter().all(|line| line.part == 0));
        // Not in the dense layers' own, nor in one that dissolves.
        let plate = plate("0", "1", ["0", "1", "0"]);
        assert_eq!(weaves_with(&plate, [3, 1, 2]).unwrap(), 3);
        assert_eq!(weaves_with(&plate, [1, 2]).unwrap(), 0);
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
        let supports = [vec![
            line(Role::Support, 0),
            line(Role::SupportInterface, 0),
        ]];
        Tools::new(&supports, Vec::new(), vec![asked.to_vec()], plate, &[])
            .unwrap()
            .turns(&supports, entries)
            .pop()
            .unwrap_or_default()
    }

    #[test]
    fn a_line_is_laid_in_the_filament_asked_for() {
        let plate = plate("3", "2", ["0"; 3]);
        assert_eq!(turns_of(&plate, [3, 2], &[(0, 1), (0, 2), (0, 3)]), [2, 1]);
    }

    #[test]
    fn a_shared_pass_goes_from_layer_to_layer_and_back() {
        // Layers 1 and 2 in one pass of filament 1, then of 2.
        let plate = plate("0", "2", ["0"; 3]);
        let lines = || vec![line(Role::Support, 0), line(Role::SupportInterface, 0)];
        let supports = [Vec::new(), lines(), lines()];
        let asked = vec![Vec::new(), vec![0, 2], vec![0, 2]];
        let entries = [(0, 1), (1, 1), (2, 1), (1, 2), (2, 2)];
        let turns = Tools::new(&supports, Vec::new(), asked, &plate, &[])
            .unwrap()
            .turns(&supports, &entries);
        assert_eq!(turns, [vec![], vec![1, 3], vec![2, 4]]);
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
        let turns = Tools::new(&supports, Vec::new(), vec![vec![3, 2]; 2], &plate, &[])
            .unwrap()
            .turns(&supports, &entries);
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
