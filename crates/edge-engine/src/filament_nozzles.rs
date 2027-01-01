//! Which nozzle a filament prints on, set by hand: "Print on nozzle" of a
//! toolchanger (`filament_nozzle_assignment`, the reference's
//! PresetBundle.cpp `set_filament_nozzle`) and "Print on" of a printer with
//! a left and a right nozzle (`filament_side_pin`, Plater.cpp
//! `set_filament_side`).

use std::sync::Arc;

use edge_config::{Settings, Value};

use edge_group::VolumeType;

use crate::{Bed, Failure, Model};

const TOOLS: &str = "filament_nozzle_assignment";
const PINS: &str = "filament_side_pin";
const MAP: &str = "filament_map";
const MODE: &str = "filament_map_mode";
const AUTOMATIC: &str = "Auto For Flush";
const RACK_SIZE: &str = "filament_rack_nozzle_diameter";
const RACK_SLOT: &str = "filament_rack_nozzle_slot";
const KINDS: &str = "filament_volume_map";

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

/// The size (mm) and the slot (from 1) of its nozzle's rack each of
/// `filaments` is pinned to; 0 for none.
pub fn rack_pins(settings: &Settings, filaments: usize) -> Vec<(f64, usize)> {
    let sizes = settings.floats(RACK_SIZE).ok().flatten();
    let sizes = sizes.unwrap_or_default();
    let slots = numbers(settings, RACK_SLOT);
    (0..filaments)
        .map(|filament| {
            let size = sizes.get(filament).copied().flatten().unwrap_or(0.0);
            (size.max(0.0), slots.get(filament).copied().unwrap_or(0))
        })
        .collect()
}

/// The kind of nozzle each of `filaments` is kept to in its nozzle's rack,
/// by the setting's name ("High Flow"); none for one that may go on any
/// (`crate::rack::kind_pin`).
pub fn kind_pins(settings: &Settings, filaments: usize) -> Vec<Option<&'static str>> {
    (0..filaments)
        .map(|filament| crate::rack::kept_kind(settings, filament).map(VolumeType::name))
        .collect()
}

/// Puts those in the settings, as a list made by hand is known by
/// (`crate::rack::kind_pin`): a 2, any kind, after the last filament.
fn put_kinds(settings: &mut Settings, kinds: &[Option<&str>]) {
    let number = |kind: Option<&str>| {
        (kind.and_then(VolumeType::from_name))
            .unwrap_or(VolumeType::HYBRID)
            .0
            .to_string()
    };
    if kinds.iter().any(Option::is_some) {
        let list = (kinds.iter().copied().chain([None])).map(number);
        settings.insert(KINDS, Value::Many(list.collect()));
    } else if settings.get(KINDS).is_some() {
        settings.insert(KINDS, Value::Many(vec!["0".into()]));
    }
}

/// The kinds of `before` for another list of filaments, of which filament
/// n + 1 is filament `sources[n]` + 1 there.
pub(crate) fn relay_kinds(before: &Settings, settings: &mut Settings, sources: &[usize]) {
    let most = sources.iter().max().map_or(0, |last| last + 1);
    let held = kind_pins(before, most);
    if held.iter().any(Option::is_some) {
        let kinds: Vec<_> = sources.iter().map(|own| held[*own]).collect();
        put_kinds(settings, &kinds);
    }
}

/// Puts the pins in the settings: a list that pins nothing is "0", as the
/// reference stores it (ToolSlots.cpp `set_filament_rack_pin`).
fn put_pins(settings: &mut Settings, pins: &[(f64, usize)]) {
    let sizes: Vec<String> = pins.iter().map(|(size, _)| size.to_string()).collect();
    let slots: Vec<String> = pins.iter().map(|(_, slot)| slot.to_string()).collect();
    for (key, list) in [(RACK_SIZE, sizes), (RACK_SLOT, slots)] {
        if list.iter().any(|pin| pin != "0") {
            settings.insert(key, Value::Many(list));
        } else if settings.get(key).is_some() {
            settings.insert(key, Value::Many(vec!["0".into()]));
        }
    }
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
    let mut pins = rack_pins(settings, filaments);
    if let Some(last) = pins.last_mut()
        && *last != (0.0, 0)
    {
        *last = (0.0, 0);
        put_pins(settings, &pins);
    }
    let mut kinds = kind_pins(settings, filaments);
    if kinds.last().is_some_and(Option::is_some) {
        kinds[filaments - 1] = None;
        put_kinds(settings, &kinds);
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
            if choice != NozzleChoice::Sides
                || kept.value(MODE) != Some("Manual")
                || plate.confirmation().is_some()
            {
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
        // One arranged in its own window keeps its arrangement, this
        // filament's side in it.
        if choice == NozzleChoice::Sides {
            let none_left = on.iter().all(|side| *side == 0);
            self.arrange_again(filament, nozzle, none_left);
        }
        Ok(())
    }

    /// Pins filament `filament` (from 1) to a size of its nozzle's rack, or
    /// to a slot of it (from 1), which decides the size; 0 and 0 for
    /// neither (PresetBundle.cpp `set_filament_rack_slot`). Or keeps it to
    /// the nozzles of one kind in it ("High Flow"), whatever their size,
    /// under the key the reference's grouping reads (`crate::rack::kind_pin`).
    pub fn set_filament_rack_pin(
        &mut self,
        filament: usize,
        size: f64,
        slot: usize,
        kind: Option<&str>,
    ) -> Result<(), Failure> {
        let count = self.filament_count();
        if !(1..=count).contains(&filament) {
            return Err(format!("the project has no filament {filament}").into());
        }
        let mut settings = self
            .underlying()
            .map_or_else(Settings::default, |held| (**held).clone());
        let mut pins = rack_pins(&settings, count);
        let pin = if slot > 0 { (0.0, slot) } else { (size, 0) };
        let mut kinds = kind_pins(&settings, count);
        let kind = kind.and_then(VolumeType::from_name).map(VolumeType::name);
        let kind = kind.filter(|_| slot == 0);
        let same = pins[filament - 1] == pin;
        if same && kinds[filament - 1] == kind {
            return Ok(());
        }
        if !same {
            pins[filament - 1] = pin;
            put_pins(&mut settings, &pins);
        }
        if kinds[filament - 1] != kind {
            kinds[filament - 1] = kind;
            put_kinds(&mut settings, &kinds);
        }
        self.set_underlying(settings);
        Ok(())
    }

    /// After the printer got `nozzles` of them: takes every filament off
    /// the nozzle it was put on where one was on a nozzle that is gone, or
    /// where there is one left (Plater.cpp `fit_filament_maps`,
    /// PartPlate.cpp `on_extruder_count_changed`). Whether any was.
    pub fn fit_filament_nozzles(&mut self, nozzles: usize) -> bool {
        let gone = self.underlying().is_some_and(|held| {
            let on = |key| numbers(held, key).into_iter().max().unwrap_or(0);
            let map = if by_hand(held) { on(MAP) } else { 0 };
            let highest = on(TOOLS).max(on(PINS)).max(map);
            highest > nozzles || nozzles < 2 && highest > 0
        });
        gone && self.clear_filament_nozzles()
    }

    /// Takes every filament off the nozzle it was put on, for a printer
    /// that has others (NozzleProcess.cpp `reset_filament_routing`), and
    /// makes every plate's grouping automatically again (PartPlate.cpp
    /// `reset_filament_routing`). Whether any was on one.
    pub fn clear_filament_nozzles(&mut self) -> bool {
        let arranged = self.clear_arrangements();
        let Some(held) = self.underlying() else {
            return arranged;
        };
        let set = |key| numbers(held, key).iter().any(|nozzle| *nozzle > 0);
        let kept = kind_pins(held, self.filament_count());
        let pinned = crate::rack::any_pins_kept(held) || kept.iter().any(Option::is_some);
        if !set(TOOLS) && !set(PINS) && !by_hand(held) && !pinned {
            return arranged;
        }
        let mut settings = (**held).clone();
        settings.insert(TOOLS, list(&[]));
        if set(PINS) || by_hand(held) {
            put(&mut settings, NozzleChoice::Sides, &[0]);
        }
        put_pins(&mut settings, &[]);
        put_kinds(&mut settings, &[]);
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
    fn a_filament_leaves_a_nozzle_that_is_gone_and_only_then() {
        let choice = NozzleChoice::Tools(4);
        let mut three = model(3);
        assert!(!three.fit_filament_nozzles(1), "none was put on one");
        put_on(&mut three, 1, 3, choice);
        assert!(!three.fit_filament_nozzles(5));
        assert!(!three.fit_filament_nozzles(3));
        assert_eq!(on(three.underlying().unwrap(), choice, 3), [3, 0, 0]);
        assert!(three.fit_filament_nozzles(2));
        assert_eq!(on(three.underlying().unwrap(), choice, 3), [0, 0, 0]);
        // Of two, on the first: nothing to choose once it is the only one.
        put_on(&mut three, 2, 1, choice);
        assert!(!three.fit_filament_nozzles(2));
        assert!(three.fit_filament_nozzles(1));
    }

    #[test]
    fn a_rack_pin_is_a_size_or_a_slot_and_goes_with_its_filament() {
        let mut two = model(2);
        two.set_filament_rack_pin(2, 0.6, 0, None).unwrap();
        let pins = |model: &Model| {
            let held = model.underlying().unwrap();
            rack_pins(held, model.filament_count())
        };
        assert_eq!(pins(&two), [(0.0, 0), (0.6, 0)]);
        // A slot decides the size.
        two.set_filament_rack_pin(2, 0.6, 5, None).unwrap();
        assert_eq!(pins(&two), [(0.0, 0), (0.0, 5)]);
        let held = two.underlying().unwrap();
        assert_eq!(held.texts(RACK_SIZE).unwrap(), ["0"]);
        // One added has none, though made from the last.
        let basis = crate::FlushBasis::default();
        two.add_filament(None, "#303030", &basis).unwrap();
        assert_eq!(pins(&two), [(0.0, 0), (0.0, 5), (0.0, 0)]);
        two.remove_filament(None, 1, None).unwrap();
        assert_eq!(pins(&two), [(0.0, 5), (0.0, 0)]);
        assert!(two.clear_filament_nozzles());
        assert_eq!(pins(&two), [(0.0, 0), (0.0, 0)]);
        assert!(two.set_filament_rack_pin(3, 0.6, 0, None).is_err());
    }

    #[test]
    fn a_filament_kept_to_a_kind_of_nozzle_is_kept_to_it_as_the_list_changes() {
        let mut two = model(2);
        let kinds = |model: &Model| {
            let held = model.underlying().unwrap();
            kind_pins(held, model.filament_count())
        };
        let high = Some("High Flow");
        two.set_filament_rack_pin(1, 0.0, 0, high).unwrap();
        two.set_filament_rack_pin(2, 0.0, 0, Some("Standard"))
            .unwrap();
        assert_eq!(kinds(&two), [high, Some("Standard")]);
        // Known to be made by hand on an automatic map too.
        let held = two.underlying().unwrap();
        assert_eq!(held.texts(KINDS).unwrap(), ["1", "0", "2"]);
        let basis = crate::FlushBasis::default();
        two.add_filament(None, "#303030", &basis).unwrap();
        assert_eq!(kinds(&two), [high, Some("Standard"), None]);
        two.remove_filament(None, 1, None).unwrap();
        assert_eq!(kinds(&two), [Some("Standard"), None]);
        // A slot takes its place.
        two.set_filament_rack_pin(1, 0.0, 3, None).unwrap();
        assert_eq!(kinds(&two), [None, None]);
        let held = two.underlying().unwrap();
        assert_eq!(held.texts(KINDS).unwrap(), ["0"]);
        two.set_filament_rack_pin(2, 0.0, 0, high).unwrap();
        assert!(two.clear_filament_nozzles());
        assert_eq!(kinds(&two), [None, None]);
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
