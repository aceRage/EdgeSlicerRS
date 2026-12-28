//! How many extruders a printer has, set by hand ("Extruders" of the
//! printer's "Multimaterial" page, Tab.cpp
//! `TabPrinter::extruders_count_changed`).
//!
//! No preset holds the number: it is how many `nozzle_diameter` has. Set by
//! hand it is kept as [`COUNT`] among what is set over the printer's
//! preset, and the preset itself is read with its lists that long
//! ([`edge_config::extruders`]), so that whatever goes by the printer's
//! preset (its pages, the nozzles' tiles, the engine) sees that many. With
//! it go the two others that say what its nozzles are, the way its
//! filaments reach them and their sizes: the reference reads them from the
//! preset as it is edited, not as it is saved.
//!
//! **Differs** from the reference: an extruder of the preset's own that was
//! taken away and is brought back has the preset's values again, not those
//! of the first (`set_num_extruders` has forgotten them by then).

use std::collections::BTreeMap;
use std::sync::Arc;

use edge_config::extruders::{extruder_count, set_extruder_count};
use edge_config::{Settings, Value as Setting};

use super::super::{Choices, File, Project, Session, edit, lock, printers};
use super::{Asked, Book, address, values_in};

/// What the pages call it.
pub(in crate::api) const COUNT: &str = "extruders_count";
/// All filaments through one nozzle.
pub(in crate::api) const ONE_NOZZLE: &str = "single_extruder_multi_material";
const SIZE: &str = "nozzle_diameter";
/// What a step of the history calls it.
const STEP: &str = "Extruders count";

/// The number set by hand.
fn by_hand(own: &BTreeMap<String, String>) -> Option<usize> {
    own.get(COUNT)?.trim().parse().ok()
}

/// Whether anything of a printer's nozzles is set over its preset.
fn is_set(own: &BTreeMap<String, String>) -> bool {
    own.keys()
        .any(|name| name == COUNT || name == ONE_NOZZLE || address(name).0 == SIZE)
}

/// A printer's preset with as many extruders as are set over it.
pub(in crate::api) fn counted(preset: &Settings, own: &BTreeMap<String, String>) -> Settings {
    let mut printer = preset.clone();
    if let Some(count) = by_hand(own) {
        set_extruder_count(&mut printer, count);
    }
    printer
}

/// A printer's preset as [`super::Basis`] holds it, with its nozzles as they
/// are set by hand, and by the pages' names what the preset itself has of
/// what that changed. None where nothing of them is set.
pub(super) fn laid(
    preset: &Settings,
    own: &BTreeMap<String, String>,
) -> Option<(Settings, BTreeMap<String, String>)> {
    if !is_set(own) {
        return None;
    }
    let mut printer = counted(preset, own);
    let asked = Asked {
        book: Book::Printer,
        filament: 0,
        view: Default::default(),
        tool: None,
        nozzles: Default::default(),
    };
    let mut was = values_in(asked, Some(&printer));
    was.retain(|name, _| name == ONE_NOZZLE || address(name).0 == SIZE);
    was.insert(COUNT.into(), extruder_count(preset).to_string());
    if let Some(one) = own.get(ONE_NOZZLE) {
        printer.insert(ONE_NOZZLE, Setting::One(one.clone()));
    }
    if let Some(sizes) = printer.texts(SIZE) {
        let sizes = (sizes.iter().enumerate())
            .map(|(at, size)| own.get(&format!("{SIZE}#{at}")).unwrap_or(size).clone())
            .collect();
        printer.insert(SIZE, Setting::Many(sizes));
    }
    Some((printer, was))
}

/// Whether a printer's preset holds this for its extruders, on its pages or
/// not (Preset.cpp `nozzle_options`; and how the values of each nozzle's
/// variant are laid out).
pub(super) fn is_of(key: &str) -> bool {
    edge_config::extruders::EXTRUDER_KEYS.contains(&key)
        || edge_config::extruders::LAYOUT_KEYS.contains(&key)
}

/// Puts another number in what is set over a printer whose preset has
/// `preset` extruders and which has `now`: what was set for one that goes,
/// goes with it, and one that comes has what the first has (or the
/// preset's own, where the preset has that one).
pub(super) fn put(own: &mut BTreeMap<String, String>, preset: usize, now: usize, to: usize) {
    if to == preset {
        own.remove(COUNT);
    } else {
        own.insert(COUNT.into(), to.to_string());
    }
    own.retain(|name, _| {
        address(name)
            .1
            .is_none_or(|extruder| extruder < to.min(now))
    });
    let first: Vec<(String, String)> = (own.iter())
        .filter(|(name, _)| address(name).1 == Some(0))
        .map(|(name, value)| (address(name).0.to_owned(), value.clone()))
        .collect();
    for extruder in now.max(preset)..to {
        for (key, value) in &first {
            own.insert(format!("{key}#{extruder}"), value.clone());
        }
    }
}

/// Lets go of the number of another printer, and of what was set for its
/// extruders.
pub(in crate::api) fn forget(own: &mut BTreeMap<String, String>) {
    if own.remove(COUNT).is_some() {
        own.retain(|name, _| address(name).1.is_none());
    }
}

/// What a step of the history carries: on which printer, and of what is set
/// over it the number, the way the filaments reach the nozzles and the
/// values of the extruders from `least` on, which only one side has.
pub(in crate::api) struct Counted {
    machine: Option<String>,
    least: usize,
    own: BTreeMap<String, String>,
}

impl Counted {
    fn holds(name: &str, least: usize) -> bool {
        name == COUNT || name == ONE_NOZZLE || address(name).1.is_some_and(|at| at >= least)
    }

    /// Puts back what a step of the history carries and answers what was
    /// there; on another printer it stays in the step.
    pub(in crate::api) fn swap(self, project: &mut Project) -> Self {
        if printers::machine_of(project) != self.machine {
            return self;
        }
        let over = &mut project.choices.printer_over;
        let held = std::mem::take(over);
        let (was, kept): (BTreeMap<_, _>, BTreeMap<_, _>) =
            (held.into_iter()).partition(|(name, _)| Self::holds(name, self.least));
        *over = kept;
        over.extend(self.own);
        project.forget();
        Self { own: was, ..self }
    }
}

impl Session {
    /// After the printer of a project that was on `was` got `nozzles`
    /// extruders instead of `before`: a filament for each new one, unless
    /// all go through one nozzle (Tab.cpp `on_value_change`; there are
    /// never fewer for it), and no filament put on a nozzle that is gone
    /// (Plater.cpp `fit_filament_maps`). All of it is one step of the
    /// history; where it fails nothing is changed.
    pub(super) fn count_changed(
        &self,
        id: u32,
        was: Choices,
        file: Option<Arc<File>>,
        (before, nozzles): (usize, usize),
        shared: bool,
    ) -> Result<(), String> {
        let revision = |project: &Project| project.history.revision();
        let start = {
            let state = lock(&self.state);
            (state.index_of(id)).map(|at| revision(&state.projects[at]))
        };
        let grown = match shared {
            true => Ok(()),
            false => self.filament_for_each_nozzle(id, nozzles, false),
        };
        let mut state = lock(&self.state);
        let at = (state.index_of(id)).ok_or_else(|| format!("there is no project {id}"))?;
        let project = &mut state.projects[at];
        if let Err(why) = grown {
            project.choices = was;
            project.forget();
            return Err(why);
        }
        if start == Some(revision(project)) {
            edit::push_step(project, STEP, file, None);
        }
        if let Some(now) = &project.file {
            let mut model = now.model.clone();
            if model.fit_filament_nozzles(nozzles) {
                let path = now.path.clone();
                project.file = Some(Arc::new(File {
                    path,
                    ..File::of(model)
                }));
            }
        }
        let least = before.min(nozzles);
        let own = (was.printer_over.into_iter())
            .filter(|(name, _)| Counted::holds(name, least))
            .collect();
        let machine = printers::machine_of(project);
        let step = Counted {
            machine,
            least,
            own,
        };
        project.history.name_last(STEP, step);
        project.forget();
        Ok(())
    }
}

#[cfg(test)]
mod tests;
