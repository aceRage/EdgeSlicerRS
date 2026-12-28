//! What a person is told of a project's settings when they open it: values
//! of it that were put to the installed presets'
//! ([`edge_engine::Model::catch_up`], Plater.cpp
//! `notify_project_value_resets`), with "Keep project values"; G-code in it
//! that is not the vendors' (PresetBundle.cpp `validate_presets`); and that
//! it asks for a setting there is no more (Plater.cpp
//! `notify_removed_min_layer_time_pause`).

use std::sync::Arc;

use edge_config::Settings;
use edge_engine::{Model, Replaced};
use serde_json::{Value, json};

use super::{
    Choices, File, Session, edit,
    i18n::{fill, tr},
    lock, settings,
};

/// What of a project was put to the presets' values, and what it had.
#[derive(Clone)]
pub(super) struct PutBack {
    /// Its settings as its file has them.
    was: Arc<Settings>,
    replaced: Vec<Replaced>,
    /// What the project stood on before it was put on the person's own
    /// printer as it was opened, and that printer ([`Session::kept_printer`]).
    pub(super) before: Option<(Choices, String)>,
}

/// The words on a project that asks for the minimum layer time pause, and
/// the setting its link goes to.
pub(super) fn removed_pause() -> Value {
    json!({
        "text": tr("This project uses \"Minimum layer time (pause)\". That setting was removed and is ignored. Use \"Consistent layer time\" instead (Process > Speed > Layer time control)."),
        "show": tr("Show setting"),
        "key": "consistent_layer_time",
    })
}

/// How many settings of one preset are named.
const NAMED: usize = 4;

impl PutBack {
    /// The words of the reference's notification, and its link.
    pub(super) fn said(&self) -> Value {
        let total: usize = self.replaced.iter().map(|part| part.keys.len()).sum();
        let lines: Vec<String> = (self.replaced.iter())
            .map(|part| {
                let preset = match part.filament {
                    Some(filament) => fill(
                        &tr("Filament %1% (%2%)"),
                        &[&filament.to_string(), &part.preset],
                    ),
                    None => part.preset.clone(),
                };
                let names: Vec<String> = (part.keys.iter().take(NAMED))
                    .map(|key| settings::label(key).unwrap_or_else(|| key.clone()))
                    .collect();
                let more = match part.keys.len().saturating_sub(NAMED) {
                    0 => String::new(),
                    more => format!(" {}", fill(&tr("and %1% more"), &[&more.to_string()])),
                };
                format!("{preset}: {}{more}", names.join(", "))
            })
            .collect();
        json!({
            "text": fill(
                &tr("%1% project value(s) were replaced by the system presets' values on open."),
                &[&total.to_string()],
            ),
            "lines": lines,
            "keep": tr("Keep project values"),
        })
    }
}

impl Session {
    /// A project just read, its values put to the installed presets' where
    /// it does not say that they were changed.
    pub(super) fn caught_up(&self, mut model: Model) -> (Model, Option<PutBack>) {
        let Some((profiles, was)) = self.profiles().zip(model.settings().cloned()) else {
            return (model, None);
        };
        let replaced = model.catch_up(&profiles);
        let put_back = (!replaced.is_empty()).then_some(PutBack {
            was,
            replaced,
            before: None,
        });
        (model, put_back)
    }

    /// "Keep project values" (`project?`): what was put to the presets'
    /// values has the project's again, and is one of its changes. The
    /// reference loads its settings anew, which cannot be taken back; here
    /// it is a step like any other. With `keep: false` they stay as they
    /// are, and nothing more is said of it.
    pub(super) fn keep_values(&self, args: &Value) -> Result<Value, String> {
        let mut state = lock(&self.state);
        let at = state.target(args)?;
        let project = &mut state.projects[at];
        let Some(put_back) = project.put_back.take() else {
            return Ok(state.listing());
        };
        if args.get("keep").and_then(Value::as_bool) == Some(false) {
            return Ok(state.listing());
        }
        // Put on the person's own printer as it was opened, which is not a
        // change of theirs: it goes back to its own (PresetBundle.cpp
        // `project_values_follow_printer_switch`).
        if let Some((before, on)) = &put_back.before
            && project.choices.machine.as_ref() == Some(on)
        {
            project.choices = before.clone();
        }
        let mut model = (project.file.as_ref()).map(|file| file.model.clone());
        let kept = (model.as_mut())
            .filter(|_| !project.choices.from_presets)
            .is_some_and(|model| model.keep_values(&put_back.was, &put_back.replaced));
        let Some(model) = model.filter(|_| kept) else {
            return Ok(state.listing_with(json!({
                "said": tr("The project's values can no longer be kept here (the printer changed since it was opened). Open the project again to keep them."),
            })));
        };
        let path = (project.file.as_ref()).and_then(|file| file.path.clone());
        let next = Arc::new(File {
            path,
            ..File::of(model)
        });
        let before = project.file.replace(next);
        edit::push_step(project, "Keep project values", before, None);
        project.forget();
        Ok(state.listing_with(json!({
            "said": tr("The project's own values are kept (on its own printer); the presets show them as changes."),
        })))
    }

    /// The notice of the removed pause was put aside.
    pub(super) fn removed_pause_seen(&self, args: &Value) -> Result<Value, String> {
        let mut state = lock(&self.state);
        let at = state.target(args)?;
        state.projects[at].removed_pause = false;
        Ok(state.listing())
    }

    /// What to tell of the G-code in a project's presets before it is
    /// opened: `title` and `text`; none where all of it is the vendors', or
    /// where the person does not want to know
    /// (`no_warn_when_modified_gcodes`).
    pub(super) fn code_of_its_own(&self, model: &Model) -> Option<Value> {
        let (profiles, own) = self.profiles().zip(model.settings())?;
        if super::prefs::on(
            &lock(&self.state).store.data.prefs,
            "no_warn_when_modified_gcodes",
        ) {
            return None;
        }
        let found = edge_engine::own_code(own, &profiles);
        let list = |names: &[String]| -> String {
            names.iter().map(|name| format!("-{name}\n")).collect()
        };
        let (title, first, names, last) = if !found.presets.is_empty() {
            (
                "Customized Preset",
                "The 3mf has the following customized filament or printer presets:",
                list(&found.presets),
                "Please confirm that the G-code within these presets is safe to prevent any damage to the machine!",
            )
        } else if !found.codes.is_empty() {
            let named: Vec<String> = (found.codes.iter())
                .map(|key| settings::label(key).unwrap_or_else(|| key.clone()))
                .collect();
            (
                "Modified G-code",
                "The 3mf has the following modified G-code in filament or printer presets:",
                list(&named),
                "Please confirm that all modified G-code is safe to prevent any damage to the machine!",
            )
        } else {
            return None;
        };
        Some(json!({
            "title": tr(title),
            "text": format!("{}\n{names}\n{}", tr(first), tr(last)),
            "yes": tr("OK"),
        }))
    }
}

#[cfg(test)]
mod tests;
