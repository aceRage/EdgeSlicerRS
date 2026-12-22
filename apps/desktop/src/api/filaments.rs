//! The project's list of filaments, as the sidebar's "Filament
//! Management" edits it (Plater.cpp `Sidebar`): "Add one filament",
//! "Remove last filament", a row's "Delete" and "Merge with", its colour
//! ("Click to select filament color"), and "Apply All".
//!
//! What each filament is lives in two places: the model's own settings
//! (how many there are, their colours, what is flushed between them, and
//! for a project on its own settings every filament's values), which go
//! with the model through the undo history and into a save
//! (`edge_engine::Model::add_filament` and the rest); and the project's
//! choices (the preset each has, what is set over it), which a step of
//! the history here carries with it.
//!
//! The reference takes no snapshot for any of these (Plater.cpp
//! `on_filaments_change`, `on_filaments_delete`, `Sidebar::delete_filament`):
//! its filament list is not in the undo stack, while the renumbering of
//! the model a deletion makes is in the model that the stack holds, so an
//! undo after a deletion gives the objects back their old numbers against
//! the shorter list. Here each edit is one step, list and model together.

use std::collections::BTreeMap;
use std::sync::Arc;

use edge_config::Settings;
use edge_engine::{FlushBasis, Model, NEXT_COLOURS};
use serde_json::{Value, json};

use super::flushing::{self, Multiplier};
use super::printers::machine_of;
use super::{Choices, File, Project, Session, lock, needed, settings, whole};

/// The calls answered here.
pub(super) const JSON: [&str; 3] = ["filament_edit", "flush_volumes", "flush_calc"];

/// The choices a step of the history carries for the filaments: the
/// preset each has and what is set over it, as they were.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct FilamentChoices {
    pub(super) presets: Vec<String>,
    pub(super) over: Vec<BTreeMap<String, String>>,
    /// For a step that set the flushing multiplier, the printer it was set
    /// on and where the multiplier came from: put back only on that
    /// printer, as another has its own.
    pub(super) flushing: Option<(Option<String>, Multiplier)>,
}

impl FilamentChoices {
    pub(super) fn of(project: &Project) -> Self {
        Self {
            presets: project.choices.filaments.clone(),
            over: project.choices.filament_over.clone(),
            flushing: None,
        }
    }

    /// Puts these in the project's choices and answers what was there.
    pub(super) fn swap_into(self, project: &mut Project) -> Self {
        let mut was = Self::of(project);
        if let Some((machine, multiplier)) = self.flushing {
            if machine == machine_of(project) {
                was.flushing = Some((machine, project.choices.flushing));
                project.choices.flushing = multiplier;
            } else {
                was.flushing = Some((machine, multiplier));
            }
        }
        project.choices.filaments = self.presets;
        project.choices.filament_over = self.over;
        was
    }
}

/// Each filament's preset made one entry for each of `count` filaments:
/// a filament past the last named has the last, as a slice reads it.
fn spread(presets: &[String], count: usize) -> Vec<String> {
    match presets.last() {
        None => Vec::new(),
        Some(last) => (0..count)
            .map(|at| presets.get(at).unwrap_or(last).clone())
            .collect(),
    }
}

/// What is set over each filament's preset with empty ones at the end
/// left out, as the session keeps it.
fn tidied(mut over: Vec<BTreeMap<String, String>>) -> Vec<BTreeMap<String, String>> {
    while over.last().is_some_and(BTreeMap::is_empty) {
        over.pop();
    }
    over
}

/// The flushing multiplier of the settings a slice reads.
fn multiplier_of(settled: &Settings) -> Option<f64> {
    let values = settled.floats("flush_multiplier").ok().flatten()?;
    values.first().copied().flatten()
}

impl Session {
    pub(super) fn filaments_json(&self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "filament_edit" => self.filament_edit(args),
            "flush_volumes" => self.flush_volumes(args),
            "flush_calc" => self.flush_calc(args),
            other => Err(format!("there is no call named {other}")),
        }
    }

    /// The settings a slice would read now; none while they cannot be put
    /// together (a preset is missing).
    fn sliced_with(&self, choices: &Choices, file: Option<&File>) -> Option<Settings> {
        let basis = self.basis(choices, file).ok()?;
        let overrides = settings::overrides(choices, &basis);
        edge_engine::settled(&basis.chosen, &overrides, basis.project.as_deref()).ok()
    }

    /// What working out flushing volumes needs of each filament, from the
    /// settings a slice would read now; a filament past their end reads
    /// the last, as one added does.
    pub(super) fn flush_basis(
        &self,
        choices: &Choices,
        file: Option<&File>,
        count: usize,
    ) -> FlushBasis {
        let Some(settled) = self.sliced_with(choices, file) else {
            return FlushBasis {
                minimums: vec![0; count],
                support: vec![false; count],
            };
        };
        let minimums = edge_engine::flush::min_flush_volumes(&settled);
        let support: Vec<bool> = settled
            .texts("filament_is_support")
            .map(|items| items.iter().map(|item| item.trim() == "1").collect())
            .unwrap_or_default();
        fn stretch<T: Copy>(list: Vec<T>, count: usize, otherwise: T) -> Vec<T> {
            let last = list.last().copied().unwrap_or(otherwise);
            (0..count)
                .map(|at| list.get(at).copied().unwrap_or(last))
                .collect()
        }
        FlushBasis {
            minimums: stretch(minimums, count, 0),
            support: stretch(support, count, false),
        }
    }

    /// The flushing volumes (n × n) and multiplier a slice works out from
    /// the colours for a project that names its filaments' colours but
    /// holds no volumes (`edge_engine::prepare`, as the reference's command
    /// line does): the settled settings' own, so that the dialog shows and
    /// an edit starts from what is sliced. None for any other project.
    ///
    /// **Differs** from the reference's window, which gives such a project
    /// the default 280 mm³ from each to each when it opens it (PresetBundle.cpp `load_config_file_config`, `project_config`
    /// from the defaults) and works volumes out only when a colour changes,
    /// a filament is added or "Re-calculate" is pressed: it shows, slices
    /// and saves that under-purge. The app slices what the command line
    /// slices (PR 110) and shows and saves the same.
    fn worked_out_flushing(
        &self,
        choices: &Choices,
        file: Option<&File>,
        model: &Model,
    ) -> Option<(Vec<f64>, f64)> {
        if !model.flushing_from_colours() {
            return None;
        }
        let settled = self.sliced_with(choices, file)?;
        let matrix: Vec<f64> = settled
            .floats("flush_volumes_matrix")
            .ok()
            .flatten()?
            .into_iter()
            .map(|volume| volume.unwrap_or(0.0))
            .collect();
        let multiplier = multiplier_of(&settled)?;
        // A filament past the colours named (one an object prints in) as
        // the list is laid out for it.
        let (_, vector) = model.flush_volumes();
        let (matrix, _) = edge_engine::flush::resized(&matrix, &vector, model.filament_count());
        Some((matrix, multiplier))
    }

    /// What the "Flushing volumes" dialog shows (Plater.cpp, the button in
    /// the head of the filaments; WipeTowerDialog.cpp `WipingDialog`): the
    /// filaments' colours, the volumes from each to each before the
    /// multiplier (n × n, from i to j at `i * n + j`), the multiplier a
    /// slice would use now, the least each filament flushes, and the
    /// bounds the dialog keeps to.
    fn flush_volumes(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let (model, choices) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            let model = project
                .file
                .as_ref()
                .map_or_else(Model::new, |file| file.model.clone());
            (model, project.choices.clone())
        };
        let count = model.filament_count();
        let basis = self.flush_basis(&choices, stage.file.as_deref(), count);
        let worked_out = self.worked_out_flushing(&choices, stage.file.as_deref(), &model);
        let (matrix, held) = match worked_out {
            Some((matrix, multiplier)) => (matrix, Some(multiplier)),
            None => (model.flush_volumes().0, model.flush_multiplier()),
        };
        let multiplier = self
            .sliced_with(&choices, stage.file.as_deref())
            .and_then(|settled| multiplier_of(&settled))
            .or(held);
        Ok(json!({
            "count": count,
            "colours": model.filament_colours(),
            "matrix": matrix,
            "multiplier": multiplier.unwrap_or(1.0),
            "minimums": basis.minimums,
            "max_volume": edge_engine::flush::MAX_FLUSH,
            "typical_max": edge_engine::flush::TYPICAL_MAX_FLUSH,
            "max_multiplier": edge_engine::flush::MAX_MULTIPLIER,
        }))
    }

    /// "Re-calculate": every pair's volume worked out again from the
    /// colours (`colours`, the filaments' as shown), before the
    /// multiplier. Nothing is changed until the dialog's OK.
    fn flush_calc(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let choices = {
            let state = lock(&self.state);
            state.projects[state.target(args)?].choices.clone()
        };
        let colours: Vec<String> = args
            .get("colours")
            .and_then(Value::as_array)
            .ok_or("colours: a list is needed")?
            .iter()
            .map(|colour| colour.as_str().unwrap_or_default().to_owned())
            .collect();
        let basis = self.flush_basis(&choices, stage.file.as_deref(), colours.len());
        Ok(json!({
            "matrix": edge_engine::flush::calculated(&colours, &basis.minimums, &basis.support),
        }))
    }

    /// One edit of the filament list: `op` and what it takes.
    ///
    /// - `add` (`colour?`): "Add one filament": after the last, its preset
    ///   and settings the last one's, in the next colour of the
    ///   reference's palette.
    /// - `remove_last`: "Remove last filament".
    /// - `delete` (`filament`): the row menu's "Delete".
    /// - `merge` (`filament`, `into`): "Merge with": the filament goes and
    ///   what printed in it prints in `into`.
    /// - `colour` (`filament`, `colour` "#RRGGBB").
    /// - `apply_all` (`preset`): "Apply All", that preset for every one.
    /// - `flush` (`matrix`, `multiplier`): the "Flushing volumes" dialog's
    ///   OK: the volumes before the multiplier, n × n, and the multiplier.
    ///
    /// Answers `{ project, scene, done }`, as `scene_edit` does.
    fn filament_edit(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let bed = stage.bed();
        let op = needed(args, "op")?;
        let filament = || -> Result<usize, String> { Ok(whole(args, "filament")? as usize) };
        let (mut model, count, mut wanted, choices, next) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            if project.id != stage.id {
                return Err("the project changed meanwhile; nothing was done".into());
            }
            let model = project
                .file
                .as_ref()
                .map_or_else(Model::new, |file| file.model.clone());
            let count = model.filament_count();
            (
                model,
                count,
                FilamentChoices::of(project),
                project.choices.clone(),
                state.next_colour,
            )
        };
        // Worked out with the session free: it may read presets.
        let worked_out = match op {
            "apply_all" => None,
            _ => self.worked_out_flushing(&choices, stage.file.as_deref(), &model),
        };
        let basis = match op {
            "add" => Some(self.flush_basis(&choices, stage.file.as_deref(), count + 1)),
            "colour" => Some(self.flush_basis(&choices, stage.file.as_deref(), count)),
            _ => None,
        };
        // The presets each filament has, one entry for each, when they are
        // chosen here.
        let named = !wanted.presets.is_empty();
        wanted.presets = spread(&wanted.presets, count);
        // A project whose volumes a slice works out from the colours is
        // given them first, so the edit starts from what was sliced (and a
        // colour changed recalculates its own row and column, the others
        // kept).
        if let Some((matrix, multiplier)) = &worked_out
            && op != "flush"
        {
            model
                .set_flush_volumes(bed.as_ref(), matrix, *multiplier)
                .map_err(|e| e.to_string())?;
        }
        let mut used_colour = false;
        // What the dialog sets the multiplier to is kept with the printer.
        let mut set_multiplier = None;
        let done = match op {
            "add" => {
                let colour = match args.get("colour").and_then(Value::as_str) {
                    Some(colour) => colour.to_owned(),
                    None => {
                        used_colour = true;
                        NEXT_COLOURS[next % NEXT_COLOURS.len()].to_owned()
                    }
                };
                model
                    .add_filament(bed.as_ref(), &colour, basis.as_ref().expect("worked out"))
                    .map_err(|e| e.to_string())?;
                if let Some(last) = wanted.presets.last().cloned() {
                    wanted.presets.push(last);
                }
                if let Some(last) = wanted.over.get(count - 1).cloned() {
                    wanted.over.resize_with(count, BTreeMap::new);
                    wanted.over.push(last);
                }
                "Add one filament"
            }
            "remove_last" | "delete" | "merge" => {
                let gone = if op == "remove_last" {
                    count
                } else {
                    filament()?
                };
                let into = match op {
                    "merge" => Some(whole(args, "into")? as usize),
                    _ => None,
                };
                model
                    .remove_filament(bed.as_ref(), gone, into)
                    .map_err(|e| e.to_string())?;
                if gone <= wanted.presets.len() {
                    wanted.presets.remove(gone - 1);
                }
                if gone <= wanted.over.len() {
                    wanted.over.remove(gone - 1);
                }
                match op {
                    "remove_last" => "Remove last filament",
                    "delete" => "Delete this filament",
                    _ => "Merge with",
                }
            }
            "colour" => {
                let colour = needed(args, "colour")?;
                model
                    .set_filament_colour(bed.as_ref(), filament()?, colour, basis.as_ref())
                    .map_err(|e| e.to_string())?;
                "Change Filament Color"
            }
            // "Print on nozzle", "Print on": 0 for its own, or automatic.
            "nozzle" => {
                let basis = self.basis(&choices, stage.file.as_deref())?;
                let choice =
                    super::nozzles::choice(&choices, &basis).ok_or("the printer has one nozzle")?;
                let nozzle = whole(args, "nozzle")? as usize;
                model
                    .set_filament_nozzle(bed.as_ref(), filament()?, nozzle, choice)
                    .map_err(|e| e.to_string())?;
                match choice {
                    edge_engine::NozzleChoice::Tools(_) => "Print on nozzle",
                    edge_engine::NozzleChoice::Sides => "Print on",
                }
            }
            "flush" => {
                let matrix: Vec<f64> = args
                    .get("matrix")
                    .and_then(Value::as_array)
                    .ok_or("matrix: a list is needed")?
                    .iter()
                    .map(|volume| volume.as_f64().ok_or("matrix: a list of numbers is needed"))
                    .collect::<Result<_, _>>()?;
                let multiplier = args
                    .get("multiplier")
                    .and_then(Value::as_f64)
                    .ok_or("multiplier: a number is needed")?;
                let settled = self.sliced_with(&choices, stage.file.as_deref());
                let held = settled.as_ref().and_then(multiplier_of);
                let now = match &worked_out {
                    Some((matrix, _)) => matrix.clone(),
                    None => model.flush_volumes().0,
                };
                if now == matrix && held.or(model.flush_multiplier()) == Some(multiplier) {
                    return self.edited(stage.id, json!({ "done": null }));
                }
                // Sliced with presets, the multiplier is the printer's: the
                // project's own stays for its own settings.
                let own = model.flush_multiplier().filter(|_| choices.from_presets);
                for multiplier in [Some(multiplier), own].into_iter().flatten() {
                    model
                        .set_flush_volumes(bed.as_ref(), &matrix, multiplier)
                        .map_err(|e| e.to_string())?;
                }
                let now = if choices.from_presets {
                    Multiplier::Kept(multiplier)
                } else {
                    Multiplier::Own
                };
                set_multiplier = Some((now, flushing::kept(multiplier, settled.as_ref())));
                "Flushing volumes"
            }
            "apply_all" => {
                let preset = needed(args, "preset")?;
                if !named {
                    return Err(
                        "the project is sliced with its own settings: choose presets for it first"
                            .into(),
                    );
                }
                if wanted.presets.iter().all(|held| held == preset) {
                    return self.edited(stage.id, json!({ "done": null }));
                }
                wanted.presets = vec![preset.to_owned(); count];
                "Apply All"
            }
            other => return Err(format!("there is no filament edit named {other}")),
        };
        wanted.over = tidied(wanted.over);
        if !named {
            wanted.presets.clear();
        }
        // A changed model is a new state of it; Apply All leaves the
        // model as it is.
        let model_changed = op != "apply_all";
        {
            let mut state = lock(&self.state);
            let at = state
                .index_of(stage.id)
                .ok_or_else(|| format!("there is no project {}", stage.id))?;
            if used_colour {
                state.next_colour += 1;
            }
            let project = &mut state.projects[at];
            let machine = machine_of(project);
            if let Some((now, _)) = &set_multiplier {
                wanted.flushing = Some((machine.clone(), *now));
            }
            let still = match (&project.file, &stage.file) {
                (Some(now), Some(then)) => Arc::ptr_eq(now, then),
                (None, None) => true,
                _ => false,
            };
            if !still {
                return Err("the project changed meanwhile; nothing was done".into());
            }
            let before_choices = wanted.clone().swap_into(project);
            let before = if model_changed {
                let next = Arc::new(File::of(model));
                project.file.replace(next)
            } else {
                project.file.clone()
            };
            super::edit::push_step(project, done, before, Some(before_choices));
            // What every plate is sliced with has changed: the filaments
            // listed with each print, and their colours.
            project.forget();
            // The presets are what was last used with the printer
            // (PresetBundle.cpp `export_selections`, after each of these).
            // With the filaments' colours and flushing volumes, whatever
            // the project is sliced with.
            let presets = if named {
                json!({ "filaments": project.choices.filaments, "colours": true })
            } else {
                json!({ "colours": true })
            };
            super::printers::remember(&mut state, at, &presets);
            if let (Some((_, multiplier)), Some(machine)) = (set_multiplier, machine) {
                super::printers::keep(&mut state, |data| {
                    data.printers.entry(machine).or_default().flush_multiplier = multiplier;
                });
            }
        }
        self.edited(stage.id, json!({ "done": done }))
    }
}

#[cfg(test)]
mod tests;
