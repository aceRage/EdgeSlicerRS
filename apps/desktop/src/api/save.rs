//! "Save Project" [Ctrl+S] and "Save Project as..." [Ctrl+Shift+S]
//! (MainFrame.cpp `init_menubar_as_editor`, Plater.cpp `save_project`),
//! and what is asked before a project or the window closes with
//! unsaved changes (ProjectStrip.cpp `close_project`, `confirm_close_all`).
//!
//! A project is saved as the reference's project file (`edge_3mf::write`):
//! its model as it stands and the settings it is sliced with: its file's
//! own as they were when nothing is set over them; its own with what was
//! set over them; or the presets chosen with what was set over those,
//! complete, naming the presets and what was changed over each.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use edge_config::Kind;
use edge_engine::{Changed, Model, Saving};
use serde_json::{Value, json};

use super::settings::Basis;
use super::{Choices, File, Session, bed_of, export, lock, name_from_path, settings, shown};

/// Where a project is offered to be saved when the person is asked: as
/// a project beside the file it was opened from, else under its name in
/// the strip (Plater.cpp `get_export_file`, "Untitled.3mf").
pub(super) fn suggested(file: Option<&File>, name: &str) -> String {
    let path = file.and_then(|file| file.path.as_deref());
    let stem = path
        .and_then(Path::file_stem)
        .map(|stem| stem.to_string_lossy().into_owned())
        .filter(|stem| !stem.is_empty())
        .unwrap_or_else(|| name.to_owned());
    let named = format!("{stem}.3mf");
    match path
        .and_then(Path::parent)
        .filter(|dir| !dir.as_os_str().is_empty())
    {
        Some(dir) => shown(&dir.join(named)),
        None => named,
    }
}

/// Whether a path names a project file.
fn is_project(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("3mf"))
}

/// What was set by hand over each preset, by the reference's names.
fn changed(choices: &Choices, basis: &Basis) -> Changed {
    let (process, layout) = basis.flows();
    Changed {
        process: (choices.over.keys())
            .filter(|name| layout.takes(name, process))
            .map(|name| settings::flows::split(name).0)
            .filter(|key| !settings::flows::is_switch(key))
            .map(str::to_owned)
            // Each nozzle's own values, or all linked: every list with them.
            .chain(basis.relaid.iter().cloned())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect(),
        filaments: choices
            .filament_over
            .iter()
            .map(|own| own.keys().cloned().collect())
            .collect(),
        printer: choices
            .printer_over
            .keys()
            .flat_map(
                |key| match key.split_once('#').map_or(key.as_str(), |(key, _)| key) {
                    // Every list with a value for each extruder is longer or
                    // shorter. The reference lists only those with a value the
                    // preset's first extruder does not have (Preset.cpp
                    // `add_correct_opts_to_diff`), so its project does not say
                    // that there are more extruders.
                    settings::extruder_count::COUNT => {
                        edge_config::extruders::EXTRUDER_KEYS.to_vec()
                    }
                    key => vec![key],
                },
            )
            .map(str::to_owned)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect(),
    }
}

/// Adds what a person's own presets have other than the vendors' presets
/// they inherit: the reference lists it with what was set by hand, and
/// takes whatever a project does not list from the vendor's preset when it
/// opens it.
fn changed_in_presets(
    changed: &mut Changed,
    chosen: &edge_engine::Chosen,
    filaments: usize,
    profiles: &Path,
) {
    let of = |preset: Option<&(String, edge_config::Settings)>, kind| {
        preset.map_or_else(Vec::new, |(_, preset)| {
            edge_engine::changed_from_parent(preset, kind, profiles)
        })
    };
    (changed.process).extend(of(chosen.process.as_ref(), Kind::Process));
    (changed.printer).extend(of(chosen.machine.as_ref(), Kind::Machine));
    if chosen.filaments.is_empty() {
        return;
    }
    let count = filaments.max(changed.filaments.len());
    changed.filaments.resize(count, Vec::new());
    for (at, keys) in changed.filaments.iter_mut().enumerate() {
        let preset = chosen.filaments.get(at).or(chosen.filaments.last());
        keys.extend(of(preset, Kind::Filament));
    }
}

/// The flushing volumes made to fit the project's filaments, where they are
/// for another number of them (PresetBundle.cpp
/// `update_multi_material_filament_presets`): a model without settings of
/// its own has the reference's defaults, which are for four, and those the
/// reference's command line reads wrong for five.
fn fit_flushing(settings: &mut edge_config::Settings, filaments: usize) {
    const LISTS: [&str; 2] = ["flush_volumes_matrix", "flush_volumes_vector"];
    let [matrix, vector] = LISTS.map(|key| -> Vec<f64> {
        let list = settings.floats(key).ok().flatten().unwrap_or_default();
        list.into_iter().map(Option::unwrap_or_default).collect()
    });
    let nozzles = settings.texts("nozzle_diameter").map_or(1, <[String]>::len);
    let pairs = filaments * filaments;
    if matrix.is_empty() || pairs == 0 || [pairs, pairs * nozzles].contains(&matrix.len()) {
        return;
    }
    let (matrix, vector) = edge_engine::flush::resized(&matrix, &vector, filaments);
    for (key, list) in LISTS.into_iter().zip([matrix, vector]) {
        let list = list.iter().map(f64::to_string).collect();
        settings.insert(key, edge_config::Value::Many(list));
    }
}

impl Session {
    /// The settings a project is saved with: what it is sliced with.
    pub(super) fn saving(&self, choices: &Choices, file: Option<&File>) -> Result<Saving, String> {
        let own = file.and_then(|file| file.settings.clone());
        let set_by_hand = !choices.over.is_empty()
            || choices.filament_over.iter().any(|own| !own.is_empty())
            || !choices.printer_over.is_empty()
            || choices.nozzles.is_set()
            || choices.bed_type.is_some();
        // A project that names its colours but holds no flushing volumes
        // is sliced with volumes worked out from them; it is saved with
        // them, as the reference's command line saves what it sliced, so
        // the file holds what the Flushing volumes dialog showed.
        let from_colours = file.is_some_and(|file| file.model.flushing_from_colours());
        if !choices.from_presets
            && let Some(own) = &own
        {
            if !set_by_hand && !from_colours {
                return Ok(Saving::Own);
            }
            let basis = self.basis(choices, file)?;
            let overrides = settings::overrides(choices, &basis);
            // Its own, or as "Edit nozzles separately" lays its process out.
            let laid = basis.project.as_deref().filter(|_| basis.is_laid());
            let settled = edge_engine::settled(&basis.chosen, &overrides, laid.or(Some(own)))
                .map_err(|e| e.to_string())?;
            let mut settings = edge_engine::own_settings(own, &settled, &changed(choices, &basis));
            if from_colours {
                for key in ["flush_volumes_matrix", "flush_multiplier"] {
                    if let Some(value) = settled.get(key) {
                        settings.insert(key, value.clone());
                    }
                }
            }
            for key in super::nozzles::KEYS {
                if let Some(value) = overrides.settings.get(key) {
                    settings.insert(key, value.clone());
                }
            }
            // The flows a slice reads the process's values by.
            let read = edge_engine::with_flows(&settled, &basis.chosen, &overrides);
            if let Some(flows) = read.get("process_flow_support")
                && settled.get("process_flow_support") != Some(flows)
            {
                settings.insert("process_flow_support", flows.clone());
            }
            if let Some(bed) = &choices.bed_type {
                settings.insert("curr_bed_type", edge_config::Value::One(bed.clone()));
            }
            return Ok(Saving::Settings {
                settings,
                presets: true,
            });
        }
        if choices.vendor.is_none() || choices.machine.is_none() {
            // No printer chosen yet: saved without settings.
            return Ok(Saving::None);
        }
        let basis = self.basis(choices, file)?;
        let overrides = settings::overrides(choices, &basis);
        let settled = edge_engine::settled(&basis.chosen, &overrides, basis.project.as_deref())
            .map_err(|e| e.to_string())?;
        // With the flows the slice reads the process's values by, as the
        // reference has them on every preset it loads (Preset.cpp l.434):
        // a project opened again is sliced by what it says itself.
        let settled = edge_engine::with_flows(&settled, &basis.chosen, &overrides);
        let mut changed = changed(choices, &basis);
        let filaments = (settled.texts("filament_colour")).map_or(1, <[String]>::len);
        let profiles = self.profiles();
        if let Some(profiles) = &profiles {
            changed_in_presets(&mut changed, &basis.chosen, filaments, profiles);
        }
        let mut settings = edge_engine::project_settings(&settled, &changed);
        fit_flushing(&mut settings, basis.filaments);
        if let Some(profiles) = &profiles {
            let versions = edge_engine::vendor_versions(&basis.chosen, profiles);
            if !versions.is_empty() {
                settings.insert(
                    "profile_vendor_versions",
                    edge_config::Value::Many(versions),
                );
            }
        }
        Ok(Saving::Settings {
            settings,
            presets: false,
        })
    }

    /// What a slice's G-code lists as `different_settings_to_system`: what
    /// is changed over the system presets, as the project saved now would
    /// hold it (PresetBundle.cpp `full_fff_config` writes both). Without it
    /// the file would say what the project was opened with, or nothing.
    pub(super) fn different_settings(
        &self,
        choices: &Choices,
        file: Option<&File>,
    ) -> Result<Option<edge_config::Value>, String> {
        const KEY: &str = "different_settings_to_system";
        Ok(match self.saving(choices, file)? {
            // As the file has it.
            Saving::Own => None,
            Saving::Settings { settings, .. } => Some(
                settings
                    .get(KEY)
                    .cloned()
                    .unwrap_or_else(|| edge_config::Value::Many(Vec::new())),
            ),
            Saving::None => None,
        })
    }

    /// Which plates of a project (`project?`) have no picture that shows
    /// them as they are, for the page to draw before it saves it: `{
    /// plates, of }`, `of` naming what they look like now. `later: true`
    /// when a save to `path?` would first ask for a path.
    pub(super) fn project_covers(&self, args: &Value) -> Result<Value, String> {
        let (file, choices) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            (project.file.clone(), project.choices.clone())
        };
        let Some(file) = file.filter(|file| !file.model.objects().is_empty()) else {
            return Ok(json!({ "plates": [] }));
        };
        let named = (args.get("path").and_then(Value::as_str)).is_some_and(|path| !path.is_empty());
        if !named && !file.path.as_deref().is_some_and(is_project) {
            return Ok(json!({ "plates": [], "later": true }));
        }
        let saving = self.saving(&choices, Some(&file))?;
        Ok(json!({
            "plates": file.model.plates_to_draw(&saving),
            "of": file.model.covers_token(&saving),
        }))
    }

    /// Saves a project (`project?`) to `path`, else to the project file
    /// it was opened from; with `suggest: true` only answers `suggested`. Answers the strip and `saved: true`, `path`;
    /// or `saved: false` with `ask: "path"` and `suggested` (a name to
    /// offer in the save dialog: the project has no project file of its
    /// own yet), or `ask: "losses"` with `losses`, what its file held that
    /// would not be kept (saved all the same with `accept: true`).
    /// `covers`: `{ of, pictures }`, what the page drew of the plates
    /// `project_covers` named; left out when the project changed since.
    pub(super) fn project_save(&self, args: &Value) -> Result<Value, String> {
        let accept = args.get("accept").and_then(Value::as_bool).unwrap_or(false);
        let (id, name, file, choices, prints, pricing) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            if project.preview_only() {
                return Err(format!(
                    "{} is a G-code file: there is no project to save",
                    project.name
                ));
            }
            (
                project.id,
                project.name.clone(),
                project.file.clone(),
                project.choices.clone(),
                project.prints.lists(),
                project.pricing.now(),
            )
        };
        // "Save Project as...": only where to offer it, nothing written.
        if args
            .get("suggest")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            return Ok(json!({ "suggested": suggested(file.as_deref(), &name) }));
        }
        let asked = args
            .get("path")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|path| !path.is_empty())
            .map(PathBuf::from);
        let path = match asked {
            Some(path) => path,
            None => match file
                .as_ref()
                .and_then(|file| file.path.clone())
                .filter(|path| is_project(path))
            {
                Some(path) => path,
                None => {
                    let state = lock(&self.state);
                    return Ok(state.listing_with(json!({
                        "saved": false,
                        "ask": "path",
                        "name": name,
                        "suggested": suggested(file.as_deref(), &name),
                    })));
                }
            },
        };
        // A project is a 3MF, whatever the name typed.
        let path = if is_project(&path) {
            path
        } else {
            let mut named = path.into_os_string();
            named.push(".3mf");
            PathBuf::from(named)
        };
        let saving = self.saving(&choices, file.as_deref())?;
        let mut model = file
            .as_ref()
            .map_or_else(Model::new, |file| file.model.clone());
        // The presets kept inside the project go with it, in place of
        // those its file carried (Plater.cpp `export_3mf`,
        // `get_current_project_embedded_presets`).
        if let Some(covers) = args.get("covers")
            && covers["of"].as_str() == Some(model.covers_token(&saving).as_str())
        {
            // A cover is no reason not to save.
            model.set_covers(export::pictures(covers).unwrap_or_default(), &saving);
        }
        let covered = model.clone();
        model.set_inside(choices.inside.clone());
        model.set_print_histories(prints.clone());
        model.set_pricing(pricing.text());
        let losses = model.save_losses(&saving);
        if !losses.is_empty() && !accept {
            let state = lock(&self.state);
            return Ok(state.listing_with(json!({
                "saved": false,
                "ask": "losses",
                "name": name,
                "losses": losses,
            })));
        }
        let bed = self
            .printer_of(&choices, file.as_deref())?
            .and_then(|(_, printer)| bed_of(&printer))
            .map(edge_engine::Bed::of);
        model
            .save(&path, &saving, bed.as_ref())
            .map_err(|e| e.to_string())?;

        // The project is now that file, and nothing of it is unsaved.
        let mut state = lock(&self.state);
        let at = state
            .index_of(id)
            .ok_or_else(|| format!("there is no project {id}"))?;
        let project = &mut state.projects[at];
        let unchanged = match (&project.file, &file) {
            (Some(now), Some(saved)) => std::sync::Arc::ptr_eq(now, saved),
            (None, None) => true,
            _ => false,
        };
        if file.is_some() {
            let mut model = covered;
            model.saved_as(&path);
            let renamed = std::sync::Arc::new(File {
                path: Some(path.clone()),
                ..File::of(model)
            });
            // An edit made while it was being written is not in the file.
            if unchanged {
                project.file = Some(renamed.clone());
                project.opened = Some(renamed);
                if project.choices == choices {
                    project.baseline = choices;
                }
            }
        } else if unchanged && project.choices == choices {
            project.baseline = choices;
        }
        // A plate sent while it was being written is not in the file.
        project.prints.wrote(prints);
        project.pricing.wrote(pricing);
        project.name = name_from_path(&shown(&path));
        Ok(state.listing_with(json!({
            "saved": true,
            "id": id,
            "path": shown(&path),
        })))
    }

    /// The projects that have unsaved changes, for the question asked
    /// before the window closes: `{ unsaved: [{ id, name, path }] }`.
    pub(super) fn unsaved(&self) -> Value {
        let state = lock(&self.state);
        let unsaved: Vec<Value> = state
            .projects
            .iter()
            .filter(|project| project.dirty())
            .map(|project| {
                json!({
                    "id": project.id,
                    "name": project.name,
                    "path": project
                        .file
                        .as_ref()
                        .and_then(|file| file.path.as_deref())
                        .map(shown),
                })
            })
            .collect();
        json!({ "unsaved": unsaved, "projects": state.projects.len() })
    }
}

#[cfg(test)]
mod tests;
