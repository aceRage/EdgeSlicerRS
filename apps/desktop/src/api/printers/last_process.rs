//! "Prefer Last Used Print Profile" (Preferences.cpp
//! `prefer_last_print_profile`): the process last picked or sliced with at
//! each layer height (Plater.cpp `record_preferred_print_profile`), for a
//! printer the process a project is on does not fit (PresetBundle.cpp
//! `PreferedPrintProfileMatch`).

use edge_config::{Kind, Settings};

use super::super::{Choices, Session, lock, prefs};

pub(in crate::api) const PREFERS_LAST: &str = "prefer_last_print_profile";

/// A layer height as the processes are kept by (`layer_height_key`).
fn key(height: f64) -> String {
    format!("{height:.2}")
}

impl Session {
    /// The layer height of the process a project is on.
    fn height_of_process(&self, choices: &Choices) -> Option<f64> {
        let shelf = self.shelf(choices.vendor.as_deref()?).ok()?;
        let name = choices.process.as_deref()?;
        let process = self.resolve_in(&shelf, Kind::Process, name, &choices.inside);
        process.ok()?.float("layer_height").ok()?
    }

    /// Keeps the process a project is on as the last used at its height.
    pub(in crate::api) fn last_process(&self, choices: &Choices) {
        if !choices.from_presets || !prefs::on(&lock(&self.state).store.data.prefs, PREFERS_LAST) {
            return;
        }
        let Some((name, height)) = (choices.process.clone()).zip(self.height_of_process(choices))
        else {
            return;
        };
        let mut state = lock(&self.state);
        if state.store.data.last_processes.get(&key(height)) != Some(&name) {
            super::keep(&mut state, |data| {
                data.last_processes.insert(key(height), name);
            });
        }
    }

    /// The process last used at the layer height a project has, where that
    /// is preferred. `saved`: its own settings, while it is on them.
    pub(super) fn used_at_the_height(
        &self,
        choices: &Choices,
        saved: Option<&Settings>,
    ) -> Option<String> {
        if !prefs::on(&lock(&self.state).store.data.prefs, PREFERS_LAST) {
            return None;
        }
        let height = match saved {
            Some(settings) => settings.float("layer_height").ok()?,
            None => self.height_of_process(choices),
        }?;
        (lock(&self.state).store.data.last_processes)
            .get(&key(height))
            .cloned()
    }
}

#[cfg(test)]
mod tests {
    use std::{path::Path, sync::Arc};

    use serde_json::{Value, json};

    use super::*;

    const U1: &str = "Snapmaker U1 (0.4 nozzle)";

    fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
        session
            .call(name, &args)
            .unwrap_or_else(|error| panic!("{name}: {error}"))
    }

    fn session(dir: &Path) -> Arc<Session> {
        let session = Arc::new(Session::with_settings(None, Some(dir.to_owned())));
        let profiles = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/EdgeSlicer/resources/profiles");
        ask(&session, "set_profiles", json!({ "dir": profiles }));
        let models = json!([
            { "vendor": "Snapmaker", "model": "Snapmaker U1" },
            { "vendor": "Elegoo", "model": "Elegoo Centauri Carbon" },
        ]);
        ask(&session, "printers_save", json!({ "models": models }));
        session
    }

    fn set(session: &Arc<Session>, key: &str, on: bool) {
        ask(
            session,
            "preference_set",
            json!({ "key": key, "value": on.to_string() }),
        );
    }

    fn go(session: &Arc<Session>, vendor: &str, model: &str) -> String {
        let args = json!({ "vendor": vendor, "model": model });
        let detail = ask(session, "printer_select", args);
        detail["choices"]["process"].as_str().unwrap().to_owned()
    }

    #[test]
    fn the_process_last_used_at_the_same_height_is_preferred() {
        let dir = tempfile::tempdir().unwrap();
        let own = session(dir.path());
        // So that the printer's own memory does not answer first.
        set(&own, "remember_printer_config", false);
        let usual = go(&own, "Snapmaker", "Snapmaker U1");
        let liked = "0.20mm High Quality @Snapmaker U1 (0.4 nozzle)";
        assert_ne!(usual, liked);
        ask(&own, "project_set", json!({ "process": liked }));
        let kept = || lock(&own.state).store.data.last_processes.clone();
        assert_eq!(kept()["0.20"], liked);

        // One of the other printer's own, whose name this one has not.
        go(&own, "Elegoo", "Elegoo Centauri Carbon");
        let theirs = ask(&own, "project", json!({}))["choices"]["machine"].clone();
        let lists = ask(
            &own,
            "presets",
            json!({ "vendor": "Elegoo", "machine": theirs }),
        );
        let strength = (lists["processes"].as_array().unwrap().iter())
            .find(|name| name.as_str().unwrap().starts_with("0.20mm Strength"))
            .unwrap();
        // As in a project made for it, which has been on no other printer.
        let leave = || {
            go(&own, "Elegoo", "Elegoo Centauri Carbon");
            let project = &mut lock(&own.state).projects[0];
            project.taken = Default::default();
            project.choices.process = Some(strength.as_str().unwrap().to_owned());
        };
        leave();
        assert_eq!(go(&own, "Snapmaker", "Snapmaker U1"), liked);
        // Kept for the next start, as the reference keeps it.
        let file = std::fs::read_to_string(dir.path().join("settings.json")).unwrap();
        let file: Value = serde_json::from_str(&file).unwrap();
        assert_eq!(file["last_print_profiles"]["0.20"], liked);
        // Not preferred: the printer's usual one, and none is kept.
        set(&own, PREFERS_LAST, false);
        leave();
        assert_eq!(go(&own, "Snapmaker", "Snapmaker U1"), usual);
        ask(&own, "project_set", json!({ "process": usual }));
        assert_eq!(kept()["0.20"], liked);
    }

    #[test]
    fn a_generic_filament_the_printer_has_its_own_of_is_hidden() {
        let dir = tempfile::tempdir().unwrap();
        let own = session(dir.path());
        go(&own, "Snapmaker", "Snapmaker U1");
        let (generic, theirs) = ("Fiberon PA6-CF @System", "Fiberon PA6-CF20 @U1");
        // Ticked for a printer that prints with the library's.
        let show = |names: &[&str]| {
            let names = names.iter().map(|name| (*name).to_owned()).collect();
            lock(&own.state).store.data.filaments = Some(names);
            ask(
                &own,
                "presets",
                json!({ "vendor": "Snapmaker", "machine": U1 }),
            )
        };
        let apart = "DREMC PA6-CF @System";
        let now = show(&[generic, theirs, apart]);
        for name in [generic, theirs, apart] {
            assert!(
                now["filaments"].as_array().unwrap().contains(&json!(name)),
                "{name}"
            );
        }
        assert_eq!(now["shadowed_filaments"], json!([generic]));
        // With the printer's own not shown, the library's is the one there is.
        assert_eq!(show(&[generic, apart])["shadowed_filaments"], json!([]));
        set(&own, crate::api::presets::HIDES_GENERIC, false);
        assert_eq!(show(&[generic, theirs])["shadowed_filaments"], json!([]));
    }
}
