//! Which nozzle a filament prints on, set by hand: "Print on nozzle" of a
//! toolchanger (`filament_nozzle_assignment`, the reference's
//! PresetBundle.cpp `set_filament_nozzle`) and "Print on" of a printer with
//! a left and a right nozzle (`filament_side_pin`, Plater.cpp
//! `set_filament_side`).

use std::sync::Arc;

use edge_config::{Settings, Value};

use crate::{Bed, Failure, Model};

const TOOLS: &str = "filament_nozzle_assignment";
const PINS: &str = "filament_side_pin";
const MAP: &str = "filament_map";
const MODE: &str = "filament_map_mode";
const AUTOMATIC: &str = "Auto For Flush";

/// How a printer's nozzles are chosen for a filament.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NozzleChoice {
    /// One of so many tools: each filament is on the tool of its own number
    /// unless it is put on another.
    Tools(usize),
    /// Left (1) or right (2), or automatic.
    Sides,
}

fn numbers(settings: &Settings, key: &str) -> Vec<usize> {
    (settings.texts(key).unwrap_or_default().iter())
        .map(|number| number.trim().parse().unwrap_or(0))
        .collect()
}

fn list(numbers: &[usize]) -> Value {
    Value::Many(numbers.iter().map(usize::to_string).collect())
}

fn by_hand(settings: &Settings) -> bool {
    settings.text(MODE).is_some_and(crate::rack::hand_set)
}

/// The nozzle, from 1, each of `filaments` is set to print on; 0 for one
/// that is on its own tool, or put on a side while slicing.
///
/// A project mapped by hand without pins, as other slicers save it, reads as
/// its map does. The reference's badge says "A" there, though nothing is
/// automatic in it.
pub fn set_nozzles(settings: &Settings, choice: NozzleChoice, filaments: usize) -> Vec<usize> {
    let mut on = match choice {
        NozzleChoice::Tools(_) => numbers(settings, TOOLS),
        NozzleChoice::Sides if by_hand(settings) => numbers(settings, MAP),
        NozzleChoice::Sides => numbers(settings, PINS),
    };
    let most = match choice {
        NozzleChoice::Tools(tools) => tools,
        NozzleChoice::Sides => 2,
    };
    on.resize(filaments, 0);
    for nozzle in &mut on {
        if *nozzle > most {
            *nozzle = 0;
        }
    }
    on
}

/// Puts them in the settings. With every filament on a side the map is one
/// made by hand, as the reference saves it; with some, the others are
/// shared out over both while slicing (`crate::side_pins`).
fn put(settings: &mut Settings, choice: NozzleChoice, on: &[usize]) {
    match choice {
        NozzleChoice::Tools(_) => {
            // PresetBundle.cpp `filament_nozzle_assignment_stored`.
            let on = if on.iter().all(|tool| *tool == 0) {
                &[]
            } else {
                on
            };
            settings.insert(TOOLS, list(on));
        }
        NozzleChoice::Sides => {
            if on.iter().all(|side| *side > 0) {
                settings.insert(MODE, Value::One("Manual".into()));
                settings.insert(MAP, list(on));
            } else if by_hand(settings) {
                settings.insert(MODE, Value::One(AUTOMATIC.into()));
            }
            let none = on.iter().all(|side| *side == 0);
            settings.insert(PINS, list(if none { &[0] } else { on }));
        }
    }
}

/// The filament just added is on no nozzle by hand, whatever the one it was
/// made from is on.
pub(crate) fn added(settings: &mut Settings, filaments: usize) {
    if settings.get(TOOLS).is_some() {
        let mut on = numbers(settings, TOOLS);
        if on.len() == filaments {
            on[filaments - 1] = 0;
            put(settings, NozzleChoice::Tools(0), &on);
        }
    }
    let mut on = numbers(settings, PINS);
    if on.len() == filaments && on.iter().any(|side| *side > 0) {
        on[filaments - 1] = 0;
        put(settings, NozzleChoice::Sides, &on);
    }
}

impl Model {
    /// Puts filament `filament` (from 1) on nozzle `nozzle` (from 1; 0 for
    /// its own tool, or automatic).
    pub fn set_filament_nozzle(
        &mut self,
        bed: Option<&Bed>,
        filament: usize,
        nozzle: usize,
        choice: NozzleChoice,
    ) -> Result<(), Failure> {
        let count = self.filament_count();
        let most = match choice {
            NozzleChoice::Tools(tools) => tools,
            NozzleChoice::Sides => 2,
        };
        if !(1..=count).contains(&filament) {
            return Err(format!("the project has no filament {filament}").into());
        }
        if nozzle > most {
            return Err(format!("the printer has no nozzle {nozzle}").into());
        }
        // Its lists laid out for all its filaments, and settled in place.
        let colour = self.filament_colours()[filament - 1].clone();
        self.set_filament_colour(bed, filament, &colour, None)?;
        let mut settings = self
            .underlying()
            .map_or_else(Settings::default, |held| (**held).clone());
        // A plate mapped by hand elsewhere: its map is where this starts,
        // and is the project's from here on.
        for plate in &mut self.plates {
            let Some(kept) = &plate.kept else { continue };
            if choice != NozzleChoice::Sides || kept.value(MODE) != Some("Manual") {
                continue;
            }
            if !by_hand(&settings)
                && numbers(&settings, PINS).iter().all(|side| *side == 0)
                && let Some(map) = kept.value("filament_maps")
            {
                let map: Vec<usize> = (map.split([' ', ',']))
                    .filter_map(|side| side.parse().ok())
                    .collect();
                settings.insert(MODE, Value::One("Manual".into()));
                settings.insert(MAP, list(&map));
            }
            let freed = kept.with(MODE, None).with("filament_maps", None);
            plate.kept = Some(Arc::new(freed));
        }
        let mut on = set_nozzles(&settings, choice, count);
        // Its own tool is 0, unless there are more filaments than tools:
        // those without one then go by the map
        // (`filament_nozzle_assignment_value`).
        let own = matches!(choice, NozzleChoice::Tools(tools) if count <= tools);
        on[filament - 1] = if own && nozzle == filament { 0 } else { nozzle };
        put(&mut settings, choice, &on);
        self.set_underlying(settings);
        Ok(())
    }

    /// Takes every filament off the nozzle it was put on, for a printer
    /// that has others (NozzleProcess.cpp `reset_filament_routing`).
    /// Whether any was on one.
    pub fn clear_filament_nozzles(&mut self) -> bool {
        let Some(held) = self.underlying() else {
            return false;
        };
        let set = |key| numbers(held, key).iter().any(|nozzle| *nozzle > 0);
        if !set(TOOLS) && !set(PINS) && !by_hand(held) {
            return false;
        }
        let mut settings = (**held).clone();
        settings.insert(TOOLS, list(&[]));
        if set(PINS) || by_hand(held) {
            put(&mut settings, NozzleChoice::Sides, &[0]);
        }
        self.set_underlying(settings);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(settings: &Settings, choice: NozzleChoice, filaments: usize) -> Vec<usize> {
        set_nozzles(settings, choice, filaments)
    }

    fn put_on(model: &mut Model, filament: usize, nozzle: usize, choice: NozzleChoice) -> Settings {
        model
            .set_filament_nozzle(None, filament, nozzle, choice)
            .unwrap();
        (**model.underlying().unwrap()).clone()
    }

    fn model(filaments: usize) -> Model {
        let mut model = Model::new();
        let basis = crate::FlushBasis::default();
        for _ in 1..filaments {
            model.add_filament(None, "#202020", &basis).unwrap();
        }
        model
    }

    #[test]
    fn a_tool_is_stored_as_the_reference_stores_it() {
        let choice = NozzleChoice::Tools(4);
        let mut two = model(2);
        let held = put_on(&mut two, 2, 4, choice);
        assert_eq!(held.texts(TOOLS).unwrap(), ["0", "4"]);
        // A filament added is on none, though made from the last.
        let basis = crate::FlushBasis::default();
        two.add_filament(None, "#303030", &basis).unwrap();
        assert_eq!(on(two.underlying().unwrap(), choice, 3), [0, 4, 0]);
        // One taken away takes its own along.
        two.remove_filament(None, 1, None).unwrap();
        assert_eq!(on(two.underlying().unwrap(), choice, 2), [4, 0]);
        // Back on its own: nothing is left.
        let held = put_on(&mut two, 1, 1, choice);
        assert!(held.texts(TOOLS).unwrap().is_empty());
        assert!(two.set_filament_nozzle(None, 1, 5, choice).is_err());
        // More filaments than tools: its own is said.
        let held = put_on(&mut model(5), 3, 3, choice);
        assert_eq!(held.texts(TOOLS).unwrap(), ["0", "0", "3", "0", "0"]);
    }

    #[test]
    fn sides_make_a_map_by_hand_once_every_filament_has_one() {
        let choice = NozzleChoice::Sides;
        let mut two = model(2);
        let held = put_on(&mut two, 2, 1, choice);
        assert_eq!(held.texts(PINS).unwrap(), ["0", "1"]);
        assert!(!by_hand(&held));
        let held = put_on(&mut two, 1, 2, choice);
        assert_eq!(held.text(MODE), Some("Manual"));
        assert_eq!(held.texts(MAP).unwrap(), ["2", "1"]);
        // One added is shared out, so the map is not by hand any more.
        let basis = crate::FlushBasis::default();
        two.add_filament(None, "#303030", &basis).unwrap();
        let held = two.underlying().unwrap();
        assert_eq!(held.text(MODE), Some(AUTOMATIC));
        assert_eq!(on(held, choice, 3), [2, 1, 0]);
        assert!(two.clear_filament_nozzles());
        assert_eq!(on(two.underlying().unwrap(), choice, 3), [0, 0, 0]);
        assert!(!two.clear_filament_nozzles());
    }
}
