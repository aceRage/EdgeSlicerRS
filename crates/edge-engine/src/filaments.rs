//! The project's filaments as a list: how many there are, each one's
//! colour, and what is flushed between them; adding one, taking one away
//! (and with it what printed in it), merging one into another.
//!
//! The reference keeps these in its project config and its filament
//! presets (PresetBundle.cpp `set_num_filaments`, `update_num_filaments`,
//! `update_multi_material_filament_presets`) and renumbers the model when
//! one goes (Plater.cpp `on_filaments_delete`, PartPlate.cpp
//! `on_filament_deleted`). Here they are the model's own settings: the
//! settings a project was saved with, laid out for the filaments as they
//! now are ([`edge_config::filaments::reslot`]), so that a slice, a save
//! and taking an edit back all have them with the model. A model with no
//! settings of its own is given the few that say what its filaments are
//! (their colours and flushing volumes) the first time they change.

use std::sync::Arc;

use edge_3mf::{CustomKind, PartKind};
use edge_config::{Settings, Value, filaments as lists};

use edge_config::mixed::{Mixed, Row};

use super::{Bed, Model, ModelObject, Shape, refused};
use crate::{Failure, flush};

/// The most filaments a project may have (libslic3r.h
/// `MAXIMUM_EXTRUDER_NUMBER`, `MAXIMUM_FILAMENT_NUMBER`).
pub const MAX_FILAMENTS: usize = 64;

/// The highest number a mixed filament may have: paint keeps a filament in a
/// byte (TriangleSelector.hpp).
const MOST_NUMBERS: usize = 255;

/// What working out flushing volumes from colours needs to know of each
/// filament after the edit, from the settings a slice would read: the
/// least each flushes ([`flush::min_flush_volumes`]) and whether it is a
/// support filament (`filament_is_support`).
#[derive(Clone, Debug, Default)]
pub struct FlushBasis {
    pub minimums: Vec<i32>,
    pub support: Vec<bool>,
}

/// The reference's palette for a filament added (Plater.cpp
/// `get_next_color_for_filament`), taken in turn.
pub const NEXT_COLOURS: [&str; 16] = [
    "#00C1AE", "#F4E2C1", "#ED1C24", "#00FF7F", "#F26722", "#FFEB31", "#7841CE", "#115877",
    "#ED1E79", "#2EBDEF", "#345B2F", "#800080", "#FA8173", "#800000", "#F7B763", "#A4C41E",
];

fn numbers(settings: Option<&Settings>, key: &str) -> Vec<f64> {
    let from = |settings: &Settings| {
        settings
            .iter()
            .find(|(name, _)| *name == key)
            .map(|(_, value)| match value {
                Value::One(text) => vec![text.clone()],
                Value::Many(items) => items.clone(),
            })
    };
    settings
        .and_then(from)
        .or_else(|| from(edge_config::reference_defaults()))
        .unwrap_or_default()
        .iter()
        .filter_map(|text| text.trim().parse::<f64>().ok())
        .collect()
}

/// A number as the reference writes a float of a list: the shortest
/// text that reads back to it.
fn written(number: f64) -> String {
    let text = format!("{number}");
    text.strip_suffix(".0").map(str::to_owned).unwrap_or(text)
}

impl Model {
    /// How many filaments the project has: as many as its settings
    /// describe. What is given one past them prints in the first (see
    /// `crate::missing_filaments`). A model with no settings that speak
    /// of filaments has as many as the highest anything is printed in.
    ///
    /// Its mixed filaments are not among them ([`Self::mixed`]).
    pub fn filament_count(&self) -> usize {
        self.underlying()
            .and_then(|own| crate::missing_filaments::project_loads(own))
            .unwrap_or_else(|| self.filaments().into_iter().max().unwrap_or(1))
    }

    /// The filament an object or a part is set to, when the project has
    /// it: one it does not have counts as none, "default".
    pub fn filament_it_has(&self, filament: Option<usize>) -> Option<usize> {
        filament.filter(|filament| *filament <= self.numbers())
    }

    /// The highest number a filament has, the mixed ones after the loaded.
    fn numbers(&self) -> usize {
        self.filament_count().max(self.own_count().unwrap_or(0))
    }

    /// The project's mixed filaments: rows of two or more loaded ones that are
    /// laid in turns, numbered after them ([`edge_config::mixed`]).
    pub fn mixed(&self) -> Mixed {
        (self.underlying().and_then(|own| Mixed::read(own).ok())).unwrap_or_default()
    }

    /// What each filament's number is once `rows` are the mixed ones
    /// ([`Self::set_mixed`]), that of filament 1 first; 0 for one that is no more.
    pub fn renumbered_by_mixing(&self, rows: &[Row]) -> Vec<usize> {
        let (count, before) = (self.filament_count(), self.mixed());
        let after = before.with_rows(rows.to_vec());
        (1..=self.numbers())
            .map(|old| match before.row(old) {
                Some(row) => (after.numbered().find(|(_, now)| now.id == row.id))
                    .map_or(0, |(number, _)| number),
                None if old > count => 0,
                None => old,
            })
            .collect()
    }

    /// What printed in each filament or mix (from 1) prints in the one `to`
    /// has at its place: objects, parts, height ranges and paint, and what
    /// their settings name (MixedColorMatchHelpers.cpp
    /// `apply_batch_match_to_model`, which leaves the ranges and the settings
    /// behind). An object with no filament of its own prints in the first. A
    /// number `to` has no place for stays.
    pub fn print_in(&mut self, bed: Option<&Bed>, to: &[usize]) {
        self.settle(bed);
        if to.first().is_some_and(|first| *first != 1) {
            for object in &mut self.objects {
                object.filament.get_or_insert(1);
            }
        }
        self.renumber_objects(&|old: usize| {
            (old.checked_sub(1).and_then(|at| to.get(at))).map_or(old, |new| *new)
        });
        self.filaments_edited = true;
    }

    /// Sets the project's mixed filaments. What prints in one whose row is
    /// still there, by [`Row::id`], follows it to its number now; what printed
    /// in one that is gone or off prints as if it had been given none.
    pub fn set_mixed(&mut self, bed: Option<&Bed>, rows: Vec<Row>) -> Result<(), Failure> {
        let count = self.filament_count();
        if let Some(row) = rows.iter().find(|row| !row.fits(count)) {
            return Err(refused(format!(
                "a mixed filament is made of two or more of the project's {count} filaments, \
                 each once: {}",
                row.text()
            )));
        }
        let before = self.mixed();
        let mut after = before.with_rows(rows);
        if after.count() > MOST_NUMBERS {
            return Err(refused(format!(
                "a project has at most {MOST_NUMBERS} filaments and mixed filaments"
            )));
        }
        self.settle(bed);
        let table = self.renumbered_by_mixing(after.rows());
        let map = |old: usize| match old.checked_sub(1) {
            Some(at) => table.get(at).copied().unwrap_or(0),
            None => 0,
        };
        let mut settings = match self.underlying() {
            Some(own) => {
                let same: Vec<usize> = (0..lists::count(own)).collect();
                lists::reslot(own, &same, map)
            }
            // A model with no settings is given what says what its filaments are.
            None => {
                let mut settings = Settings::default();
                settings.insert("filament_colour", Value::Many(self.filament_colours()));
                settings
            }
        };
        self.renumber_objects(&map);
        after.settle_ids();
        after.write(&mut settings);
        self.set_underlying(settings);
        self.filaments_edited = true;
        Ok(())
    }

    /// The filament a setting that names `filament` prints in, 0 for what
    /// it follows: one the project does not have goes to the first or to
    /// that (`crate::missing_filaments`). `extruder` is a height range's.
    pub fn filament_named(&self, key: &str, filament: usize) -> usize {
        if filament > self.numbers() {
            return crate::missing_filaments::instead(key);
        }
        filament
    }

    /// The filament a part of one of its objects prints in: its own, its
    /// object's or the first, whichever the project has.
    pub fn part_filament(&self, object: &ModelObject, part: &edge_3mf::Part) -> usize {
        object.prints(part, Some(self.numbers()))
    }

    /// Each filament's colour, `#RRGGBB` (with its alpha when it has one).
    pub fn filament_colours(&self) -> Vec<String> {
        let count = self.filament_count();
        let held: Vec<String> = self
            .underlying()
            .and_then(|settings| {
                settings
                    .iter()
                    .find(|(key, _)| *key == "filament_colour")
                    .map(|(_, value)| match value {
                        Value::One(text) => vec![text.clone()],
                        Value::Many(items) => items.clone(),
                    })
            })
            .unwrap_or_default();
        (0..count)
            .map(|at| match held.get(at) {
                Some(colour) if !colour.trim().is_empty() => colour.clone(),
                _ if at == 0 => lists::FIRST_COLOUR.to_owned(),
                _ => lists::OTHER_COLOUR.to_owned(),
            })
            .collect()
    }

    /// The flushing volumes, the matrix (n × n) and the vector (2n), the
    /// size of the filament list. Of a project with a matrix to each nozzle
    /// (a Bambu Studio project for the H2D), the larger of each pair's
    /// volumes; it is sliced with each nozzle's own until they are changed.
    pub fn flush_volumes(&self) -> (Vec<f64>, Vec<f64>) {
        let settings = self.underlying().map(|settings| &**settings);
        let nozzles = numbers(settings, "nozzle_diameter").len();
        flush::resized(
            &flush::in_one(&numbers(settings, "flush_volumes_matrix"), nozzles),
            &numbers(settings, "flush_volumes_vector"),
            self.filament_count(),
        )
    }

    /// Whether a slice works its flushing volumes out from the colours:
    /// its settings name the filaments' colours but hold no volumes
    /// ([`flush::colours_without_matrix`]). Until they are set, what it is
    /// sliced with is the settled settings' `flush_volumes_matrix` and a
    /// `flush_multiplier`, not [`Model::flush_volumes`]' defaults.
    pub fn flushing_from_colours(&self) -> bool {
        self.underlying()
            .is_some_and(|settings| flush::colours_without_matrix(settings).is_some())
    }

    /// The flushing multiplier the project holds (`flush_multiplier`, a
    /// project setting in the reference), none where it holds none.
    pub fn flush_multiplier(&self) -> Option<f64> {
        let settings = self.underlying()?;
        let held = match settings.get("flush_multiplier")? {
            Value::One(text) => text.clone(),
            Value::Many(items) => items.first()?.clone(),
        };
        held.trim().parse().ok()
    }

    /// Sets what is flushed between the filaments, as the reference's
    /// "Flushing volumes" dialog does (Plater.cpp, WipeTowerDialog.cpp):
    /// `matrix` the volumes as worked out before the multiplier, n × n in
    /// mm³ from filament i to filament j at `i * n + j`, and the
    /// multiplier. Nothing is flushed from a filament to itself; a volume
    /// must be a number from 0 to 20000 and the multiplier from 0 to 3.
    pub fn set_flush_volumes(
        &mut self,
        bed: Option<&Bed>,
        matrix: &[f64],
        multiplier: f64,
    ) -> Result<(), Failure> {
        let count = self.filament_count();
        if matrix.len() != count * count {
            return Err(refused(format!(
                "{} flushing volumes were given for {count} filaments, which need {}",
                matrix.len(),
                count * count
            )));
        }
        if let Some(wrong) = matrix
            .iter()
            .find(|volume| !(0.0..=f64::from(flush::MAX_FLUSH)).contains(*volume))
        {
            return Err(refused(format!(
                "a flushing volume of {wrong} mm³ is not from 0 to {}",
                flush::MAX_FLUSH
            )));
        }
        if !(0.0..=flush::MAX_MULTIPLIER).contains(&multiplier) {
            return Err(refused(format!(
                "the multiplier should be from 0 to {}, not {multiplier}",
                flush::MAX_MULTIPLIER
            )));
        }
        self.settle(bed);
        let held = self
            .underlying()
            .map_or(1, |settings| lists::count(settings));
        let sources: Vec<usize> = (0..count).map(|at| at.min(held - 1)).collect();
        let colours = self.filament_colours();
        let mut matrix = matrix.to_vec();
        for at in 0..count {
            matrix[at * count + at] = 0.0;
        }
        let (_, vector) = self.flush_volumes();
        self.relay(&sources, &|at| at, &colours, &matrix, &vector);
        let settings = match (&mut self.settings, &mut self.filament_lists) {
            (Some(own), _) | (None, Some(own)) => Arc::make_mut(own),
            (None, None) => unreachable!("relay keeps the settings"),
        };
        settings.insert("flush_multiplier", Value::One(written(multiplier)));
        Ok(())
    }

    /// What the reference gives the project it starts on a printer from
    /// what it kept with that printer (PresetBundle.cpp `load_selections`
    /// l.2456–2468): as many filaments as it was left with, each one's
    /// colour, and the flushing volumes where they are of that size.
    /// A model with settings of its own keeps them: they are its file's.
    /// Whether anything was taken.
    pub fn take_remembered(&mut self, colours: &[String], matrix: &[f64], vector: &[f64]) -> bool {
        if self.settings.is_some() {
            return false;
        }
        let count = (self.filament_count().max(colours.len())).min(MAX_FILAMENTS);
        let mut now = self.filament_colours();
        if let Some(last) = now.last().cloned() {
            now.resize(count, last);
        }
        for (at, colour) in colours.iter().enumerate().take(count) {
            if is_colour(colour) {
                now[at] = colour.to_ascii_uppercase();
            }
        }
        let (flush_matrix, flush_vector) = self.flush_volumes();
        let (mut flush_matrix, mut flush_vector) =
            flush::resized(&flush_matrix, &flush_vector, count);
        if matrix.len() == count * count {
            flush_matrix = matrix.to_vec();
        }
        if vector.len() == 2 * count {
            flush_vector = vector.to_vec();
        }
        let held = self
            .underlying()
            .map_or(1, |settings| lists::count(settings));
        let sources: Vec<usize> = (0..count).map(|at| at.min(held - 1)).collect();
        self.relay(&sources, &|at| at, &now, &flush_matrix, &flush_vector);
        true
    }

    /// Whether the filaments, or where a prime tower stands, have been changed
    /// since the file was read: its own settings, as they were, no longer say
    /// what they are.
    pub fn filaments_edited(&self) -> bool {
        self.filaments_edited
    }

    /// Lays its settings out for a new list of filaments (`sources[n]` the
    /// filament that filament n + 1 was, from 0), with their colours and
    /// flushing volumes.
    fn relay(
        &mut self,
        sources: &[usize],
        number: &dyn Fn(usize) -> usize,
        colours: &[String],
        matrix: &[f64],
        vector: &[f64],
    ) {
        let mut settings = match self.underlying() {
            Some(own) => {
                let mut laid = lists::reslot(own, sources, number);
                super::filament_nozzles::relay_kinds(own, &mut laid, sources);
                laid
            }
            None => Settings::default(),
        };
        settings.insert("filament_colour", Value::Many(colours.to_vec()));
        if let Some(Value::Many(multi)) = settings.get("filament_multi_colors").cloned()
            && multi.len() == colours.len()
        {
            // A plain colour is its own one colour.
            let multi = multi
                .iter()
                .zip(colours)
                .map(|(held, colour)| {
                    if held.contains(' ') {
                        held.clone()
                    } else {
                        colour.clone()
                    }
                })
                .collect();
            settings.insert("filament_multi_colors", Value::Many(multi));
        }
        settings.insert(
            "flush_volumes_matrix",
            Value::Many(matrix.iter().copied().map(written).collect()),
        );
        settings.insert(
            "flush_volumes_vector",
            Value::Many(vector.iter().copied().map(written).collect()),
        );
        self.set_underlying(settings);
        self.filaments_edited = true;
    }

    /// Adds a filament after the last ("Add one filament", Plater.cpp
    /// l.3573): it is the last one again (its preset and settings,
    /// `filament_presets.back()`) in `colour`, and what is flushed to and
    /// from it is worked out from the colours
    /// (`auto_calc_flushing_volumes`). Answers its number.
    pub fn add_filament(
        &mut self,
        bed: Option<&Bed>,
        colour: &str,
        basis: &FlushBasis,
    ) -> Result<usize, Failure> {
        let count = self.filament_count();
        if count >= MAX_FILAMENTS {
            return Err(refused(format!(
                "a project has at most {MAX_FILAMENTS} filaments"
            )));
        }
        self.settle(bed);
        // What is set to a filament the project does not have does not
        // wait for one to come: as the reference's list does when it
        // changes, it is set to none (GUI_ObjectList.cpp
        // `update_filament_values_for_items`), a part to its object's.
        // The mixed filaments come after the one that is added.
        let table = self.renumbered_by_adding();
        let map = |old: usize| match old.checked_sub(1) {
            Some(at) => table.get(at).copied().unwrap_or(0),
            None => 0,
        };
        self.renumber_objects(&map);
        let held = self
            .underlying()
            .map_or(1, |settings| lists::count(settings));
        // A filament a part prints in but the settings had no entry for
        // reads the last, as the engine reads it.
        let mut sources: Vec<usize> = (0..count).map(|at| at.min(held - 1)).collect();
        sources.push(held - 1);
        let mut colours = self.filament_colours();
        colours.push(colour.to_owned());
        let (matrix, vector) = self.flush_volumes();
        let (mut matrix, vector) = flush::resized(&matrix, &vector, count + 1);
        flush::auto_calc(
            &mut matrix,
            &colours,
            &basis.minimums,
            &basis.support,
            count,
        );
        self.relay(&sources, &map, &colours, &matrix, &vector);
        if let Some(held) = self.underlying() {
            let mut settings = (**held).clone();
            super::filament_nozzles::added(&mut settings, count + 1);
            self.set_underlying(settings);
        }
        Ok(count + 1)
    }

    /// What each filament's number is once one is added ([`Self::add_filament`]),
    /// that of filament 1 first: the mixed ones come after it.
    pub fn renumbered_by_adding(&self) -> Vec<usize> {
        let count = self.filament_count();
        (1..=self.numbers())
            .map(|old| if old > count { old + 1 } else { old })
            .collect()
    }

    /// What each filament's number is once `gone` is taken away or merged into
    /// `into` ([`Self::remove_filament`]), that of filament 1 first; 0 for one
    /// that is no more.
    pub fn renumbered_by_removing(&self, gone: usize, into: Option<usize>) -> Vec<usize> {
        self.without(gone, into).1
    }

    /// The mixed filaments that are left without filament `gone`, and what each
    /// number is then ([`Self::renumbered_by_removing`]). One made of it goes
    /// with it; merged, it is made of the one it was merged into, or is that
    /// one where nothing else is left of it.
    fn without(&self, gone: usize, into: Option<usize>) -> (Mixed, Vec<usize>) {
        let count = self.filament_count();
        let renumber = |old: usize| if old > gone { old - 1 } else { old };
        let loaded = |old: usize| match old {
            old if old == gone => into.map_or(0, renumber),
            old => renumber(old),
        };
        let mixed = self.mixed();
        let one = |old: usize| Some(loaded(old)).filter(|new| *new > 0);
        let (left, numbers) = mixed.moved(count.saturating_sub(1), one);
        let table = (1..=self.numbers()).map(|old| {
            if old <= count {
                return loaded(old);
            }
            if let Some(Some(new)) = numbers.get(old - 1) {
                return *new;
            }
            let mut made: Vec<usize> = match mixed.row(old) {
                Some(_) => mixed.made_of(old).into_iter().map(loaded).collect(),
                None => Vec::new(),
            };
            made.dedup();
            match made.as_slice() {
                [only] => *only,
                _ => 0,
            }
        });
        let table = table.collect();
        (left, table)
    }

    /// Takes filament `gone` (from 1) away ("Delete", "Remove last
    /// filament"), or merges it into filament `into` ("Merge with"), as
    /// the reference does (Plater.cpp `on_filaments_delete`, l.28076):
    /// the filaments after it are numbered one less wherever they are
    /// named; what was in it prints in `into`, or, with none, in its
    /// object's filament (a part), in filament 1 (an object) or as it
    /// would unpainted (a painted colour); a plate's own order of
    /// filaments, and its filament map, lose it; a filament change to it
    /// at a layer is taken out. Its flushing volumes go with it.
    pub fn remove_filament(
        &mut self,
        bed: Option<&Bed>,
        gone: usize,
        into: Option<usize>,
    ) -> Result<(), Failure> {
        let count = self.filament_count();
        if count <= 1 {
            return Err(refused("the project's last filament cannot be deleted"));
        }
        if gone == 0 || gone > count {
            return Err(refused(format!("there is no filament {gone}")));
        }
        if let Some(into) = into
            && (into == 0 || into > count || into == gone)
        {
            return Err(refused(format!(
                "filament {gone} cannot be merged into filament {into}"
            )));
        }
        self.settle(bed);
        // Asked before the list is shorter: a mix of its last filament is none
        // of the project's after.
        let mixes = !self.mixed().rows().is_empty();
        let (left, table) = self.without(gone, into);
        let map = |old: usize| match old.checked_sub(1) {
            Some(at) => table.get(at).copied().unwrap_or(0),
            None => 0,
        };
        let held = self
            .underlying()
            .map_or(1, |settings| lists::count(settings));
        let sources: Vec<usize> = (0..count)
            .filter(|at| *at + 1 != gone)
            .map(|at| at.min(held - 1))
            .collect();
        let mut colours = self.filament_colours();
        colours.remove(gone - 1);
        let (matrix, vector) = self.flush_volumes();
        let (matrix, vector) = flush::without(&matrix, &vector, gone - 1);
        self.relay(&sources, &map, &colours, &matrix, &vector);
        if mixes && let Some(own) = self.underlying() {
            let mut settings = (**own).clone();
            left.write(&mut settings);
            self.set_underlying(settings);
        }
        self.renumber_objects(&map);
        self.renumber_plates(gone, &map);
        Ok(())
    }

    /// Sets a filament's colour (from 1), and with it what is flushed to
    /// and from it when `basis` is given (Plater.cpp
    /// `on_filament_color_changed`: "Flushing volumes: Auto-calculate every
    /// time the color changed", on unless turned off).
    pub fn set_filament_colour(
        &mut self,
        bed: Option<&Bed>,
        filament: usize,
        colour: &str,
        basis: Option<&FlushBasis>,
    ) -> Result<(), Failure> {
        let count = self.filament_count();
        if filament == 0 || filament > count {
            return Err(refused(format!("there is no filament {filament}")));
        }
        if !is_colour(colour) {
            return Err(refused(format!("{colour} is not a colour (#RRGGBB)")));
        }
        self.settle(bed);
        let held = self
            .underlying()
            .map_or(1, |settings| lists::count(settings));
        let sources: Vec<usize> = (0..count).map(|at| at.min(held - 1)).collect();
        let mut colours = self.filament_colours();
        colours[filament - 1] = colour.to_ascii_uppercase();
        let (mut matrix, vector) = self.flush_volumes();
        if let Some(basis) = basis {
            flush::auto_calc(
                &mut matrix,
                &colours,
                &basis.minimums,
                &basis.support,
                filament - 1,
            );
        }
        self.relay(&sources, &|at| at, &colours, &matrix, &vector);
        Ok(())
    }

    /// Sets the colours a filament (from 1) itself has: several for a spool
    /// of more than one, else none beside its colour (PresetBundle.cpp
    /// `sync_ams_list`, `reset_colour_split_where_colours_changed`: other
    /// colours take equal parts of it).
    pub fn set_filament_multi_colours(
        &mut self,
        filament: usize,
        colours: &[String],
    ) -> Result<(), Failure> {
        let main = self.filament_colours();
        if filament == 0 || filament > main.len() {
            return Err(refused(format!("there is no filament {filament}")));
        }
        if let Some(odd) = colours.iter().find(|colour| !is_colour(colour)) {
            return Err(refused(format!("{odd} is not a colour (#RRGGBB)")));
        }
        let mut settings =
            (self.underlying()).map_or_else(Settings::default, |own| (**own).clone());
        let held = (settings.texts("filament_multi_colors"))
            .filter(|multi| multi.len() == main.len())
            .map(<[String]>::to_vec);
        if held.is_none() && colours.len() < 2 {
            return Ok(());
        }
        let mut multi = held.unwrap_or_else(|| main.clone());
        let own = if colours.len() < 2 {
            main[filament - 1].clone()
        } else {
            colours.join(" ").to_ascii_uppercase()
        };
        if multi[filament - 1] == own {
            return Ok(());
        }
        multi[filament - 1] = own;
        settings.insert("filament_multi_colors", Value::Many(multi));
        if let Some(mut split) = settings
            .texts("filament_colour_split")
            .map(<[String]>::to_vec)
            && let Some(parts) = split.get_mut(filament - 1)
        {
            parts.clear();
            settings.insert("filament_colour_split", Value::Many(split));
        }
        self.set_underlying(settings);
        self.filaments_edited = true;
        Ok(())
    }

    /// What is flushed to and from `filaments` (numbers from 1) worked out
    /// again from the colours, as after another preset is chosen for them
    /// (`auto_calc_flushing_volumes`). Answers whether a volume changed.
    pub fn flush_anew(&mut self, filaments: &[usize], basis: &FlushBasis) -> bool {
        let count = self.filament_count();
        let colours = self.filament_colours();
        let (matrix, vector) = self.flush_volumes();
        let (held, vector) = flush::resized(&matrix, &vector, count);
        let mut matrix = held.clone();
        for filament in filaments {
            flush::auto_calc(
                &mut matrix,
                &colours,
                &basis.minimums,
                &basis.support,
                filament - 1,
            );
        }
        if matrix == held {
            return false;
        }
        let held = self
            .underlying()
            .map_or(1, |settings| lists::count(settings));
        let sources: Vec<usize> = (0..count).map(|at| at.min(held - 1)).collect();
        self.relay(&sources, &|at| at, &colours, &matrix, &vector);
        true
    }

    /// Every filament the objects name renumbered by `map` (old number
    /// from 1 to new, 0 for none).
    pub(super) fn renumber_objects(&mut self, map: &dyn Fn(usize) -> usize) {
        for object in &mut self.objects {
            let own = object.filament.map(map).filter(|filament| *filament > 0);
            let default = own.unwrap_or(1);
            object.filament = own;
            if let Some(kept) = &object.kept {
                object.kept = Some(Arc::new(kept.with_filaments(map)));
            }
            let parts: Vec<_> = (object.shape.parts.iter())
                .map(|part| renumbered_part(part, default, map))
                .collect();
            let same = parts.iter().zip(&object.shape.parts).all(|(now, was)| {
                now.filament == was.filament
                    && now.own_filament == was.own_filament
                    && option_ptr_eq(&now.paint, &was.paint)
                    && option_ptr_eq(&now.kept, &was.kept)
            });
            if !same {
                object.shape = Shape::keeping(parts, object.shape.ids.clone());
            }
        }
    }

    /// Gives an object other filaments, all at once: what its printed
    /// parts are painted, sprayed and print in goes from each `map` names
    /// first to the one it names second (from 1), so two can change places
    /// ("Remap filaments", GLGizmoMmuSegmentation.cpp
    /// `remap_filament_assignments`). A part that follows its object takes
    /// the object along, and a modifier keeps its own; what the settings
    /// name for features stays. False when nothing changed.
    pub fn remap_filaments(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
        map: &[(usize, usize)],
    ) -> Result<bool, Failure> {
        let at = self.object_at(object)?;
        if map.iter().any(|(from, to)| *from == 0 || *to == 0) {
            return Err(refused("filaments are counted from 1"));
        }
        let to = |old: usize| {
            let found = map.iter().find(|(from, _)| *from == old);
            found.map_or(old, |(_, to)| *to)
        };
        let shape = self.objects[at].shape.clone();
        let mut parts = shape.parts.clone();
        // What each prints in as it stands, before any of it changes.
        let printed: Vec<usize> = (parts.iter())
            .map(|part| self.part_filament(&self.objects[at], part))
            .collect();
        let mut own = self.objects[at].filament;
        let mut changed = false;
        for (part, printed) in parts.iter_mut().zip(printed) {
            if part.kind != PartKind::Normal {
                continue;
            }
            let was = part.clone();
            repaint(part, &to);
            if let Some(kept) = &part.kept {
                let kept = kept.repainted(&to);
                if Some(&kept) != part.kept.as_deref() {
                    part.kept = Some(Arc::new(kept));
                }
            }
            changed |=
                !option_ptr_eq(&part.paint, &was.paint) || !option_ptr_eq(&part.kept, &was.kept);
            let now = to(printed);
            if now != printed {
                changed = true;
                match &mut part.own_filament {
                    Some(filament) => *filament = now,
                    None => own = Some(now),
                }
            }
        }
        if !changed {
            return Ok(false);
        }
        self.settle(bed);
        self.objects[at].filament = own;
        for part in &mut parts {
            part.filament = part.own_filament.or(own).unwrap_or(1);
        }
        self.objects[at].shape = Shape::keeping(parts, shape.ids.clone());
        Ok(true)
    }

    /// Every filament the plates name renumbered by `map`, `gone` taken
    /// out.
    fn renumber_plates(&mut self, gone: usize, map: &dyn Fn(usize) -> usize) {
        for at in 0..self.plates.len() {
            let mut own = self.plates[at].settings();
            let before = own.clone();
            // PartPlate.cpp `update_first_layer_print_sequence_when_delete_filament`:
            // the filament goes from each order and those after it move up
            // one; merged, it goes too (the reference is not told where).
            let strip = |order: &mut Vec<u32>| {
                order.retain(|filament| *filament as usize != gone);
                for filament in order.iter_mut() {
                    if *filament as usize > gone {
                        *filament -= 1;
                    }
                }
            };
            strip(&mut own.first_layer_sequence);
            for range in &mut own.other_layers_sequence {
                strip(&mut range.order);
            }
            if own != before {
                // A range whose order is left empty is gone: the reference
                // keeps it empty, which its dialog then refuses to take.
                own.other_layers_sequence
                    .retain(|range| !range.order.is_empty());
                let id = self.plates[at].id;
                // What was valid stays valid with a filament taken out.
                let _ = self.set_plate_settings(id, &own);
            }
            // PartPlate.cpp `on_filament_deleted`: its filament map loses
            // the filament's entry.
            let plate = &mut self.plates[at];
            if let Some(kept) = &plate.kept
                && let Some(maps) = kept.value("filament_maps")
            {
                let mut entries: Vec<&str> = maps.split_whitespace().collect();
                if gone <= entries.len() {
                    entries.remove(gone - 1);
                    let joined = entries.join(" ");
                    let mapped = kept.with("filament_maps", Some(&joined));
                    let kept = crate::model::arrangement::confirmed_without_slots(&mapped)
                        .unwrap_or(mapped);
                    plate.kept = Some(Arc::new(kept));
                }
            }
            if let Some(info) = &mut plate.custom_gcode {
                renumber_changes(info, map);
            }
        }
        if let Some(info) = &mut self.loose_custom_gcode {
            renumber_changes(info, map);
        }
    }
}

/// A part with every filament it names renumbered by `map` (old number from 1
/// to new, 0 for none); `default` is its object's.
pub(crate) fn renumbered_part(
    part: &edge_3mf::Part,
    default: usize,
    map: &dyn Fn(usize) -> usize,
) -> edge_3mf::Part {
    let mut part = part.clone();
    part.own_filament = part.own_filament.map(map).filter(|filament| *filament > 0);
    part.filament = part.own_filament.unwrap_or(default);
    repaint(&mut part, map);
    if let Some(kept) = &part.kept {
        let renumbered = kept.with_filaments(map);
        if renumbered != **kept {
            part.kept = Some(Arc::new(renumbered));
        }
    }
    part
}

/// What a part's triangles are painted with renumbered by `map`.
fn repaint(part: &mut edge_3mf::Part, map: &dyn Fn(usize) -> usize) {
    if let Some(paint) = &part.paint
        && paint.iter().any(|facet| {
            facet.filament > 0 && map(usize::from(facet.filament)) != usize::from(facet.filament)
        })
    {
        part.paint = Some(Arc::new(
            paint
                .iter()
                .map(|facet| {
                    let mut facet = *facet;
                    if facet.filament > 0 {
                        facet.filament =
                            u8::try_from(map(usize::from(facet.filament))).unwrap_or(0);
                    }
                    facet
                })
                .collect(),
        ));
    }
    // Nothing painted left is no paint, as a file without
    // it reads.
    if part
        .paint
        .as_ref()
        .is_some_and(|paint| paint.iter().all(|facet| facet.filament == 0))
    {
        part.paint = None;
    }
}

/// A plate's filament changes at layers after a filament is taken away
/// (Plater.cpp `on_filaments_delete`, "update customize gcode"): one to
/// it is taken out, or, merged, goes to the filament it was merged into;
/// one to a later filament goes to its new number. What else is set at
/// layers names the filament in hand when it was made and is left as it
/// is, as there.
///
/// The reference, merging, sets the target on the first change to the
/// filament gone only, leaves the others in the unspecified tail
/// `std::remove_if` leaves, and then numbers that first one down once more
/// (Plater.cpp l.28187–28198); not followed.
pub(crate) fn renumber_changes(info: &mut edge_3mf::CustomGcode, map: &dyn Fn(usize) -> usize) {
    info.items.retain_mut(|item| {
        if item.kind != CustomKind::ToolChange || item.extruder <= 0 {
            return true;
        }
        match map(item.extruder as usize) {
            0 => false,
            new => {
                item.extruder = new as i32;
                true
            }
        }
    });
}

fn option_ptr_eq<T>(a: &Option<Arc<T>>, b: &Option<Arc<T>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}

/// Whether a text is a colour as the page sets one: `#RRGGBB`.
fn is_colour(text: &str) -> bool {
    text.len() == 7 && text.starts_with('#') && text[1..].chars().all(|c| c.is_ascii_hexdigit())
}
