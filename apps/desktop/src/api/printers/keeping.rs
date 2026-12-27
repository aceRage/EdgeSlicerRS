//! "Keep my printer when opening project files" (Preferences.cpp
//! `keep_printer_on_open`, Plater.cpp `load_files`): a project made for
//! another printer goes on the one last selected or sliced with, unless it
//! uses presets saved into it that this one cannot use.

use std::sync::Arc;

use edge_config::{Kind, Settings};
use serde_json::{Value, json};

use super::super::{
    Choices, File, Session, bed_of,
    i18n::{fill, tr},
    lock, prefs,
    presets::inside_of,
};

pub(in crate::api) const KEEP_PRINTER: &str = "keep_printer_on_open";

/// Names the reference makes up for values of a project that are no
/// preset's: "PLA(cube.3mf)". They stand for whatever the file had.
fn made_up(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".3mf)")
}

/// The names of the presets a project stands on: its printer, its process
/// and its filaments.
fn stands_on(choices: &Choices, saved: Option<&Settings>) -> (Option<String>, Vec<(Kind, String)>) {
    if choices.from_presets {
        let process = choices.process.iter().map(|name| (Kind::Process, name));
        let filaments = (choices.filaments.iter()).map(|name| (Kind::Filament, name));
        let of = process.chain(filaments);
        return (
            choices.machine.clone(),
            of.map(|(kind, name)| (kind, name.clone())).collect(),
        );
    }
    let text = |key: &str| {
        (saved.and_then(|settings| settings.text(key)))
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
    };
    let filaments = (saved.and_then(|settings| settings.texts("filament_settings_id")))
        .unwrap_or_default()
        .iter()
        .map(|name| (Kind::Filament, name.clone()));
    let process = text("print_settings_id").map(|name| (Kind::Process, name));
    (
        text("printer_settings_id"),
        process.into_iter().chain(filaments).collect(),
    )
}

impl Session {
    /// Puts a project just opened (`project?`) on the person's own printer
    /// where that is wanted, its process settings going along, and in the
    /// middle of the bed what would reach over a smaller one; and on the
    /// presets it was saved with where it stays on its own
    /// ([`Session::stand_on_presets`]): the listing, with `said` why it
    /// stays on its own where it does.
    pub(in crate::api) fn kept_printer(&self, args: &Value) -> Result<Value, String> {
        let id = {
            let state = lock(&self.state);
            state.projects[state.target(args)?].id
        };
        let mut listing = self.on_the_kept_printer(args)?;
        if self.stand_on_presets(id)? {
            let said = listing["said"].take();
            listing = lock(&self.state).listing();
            if !said.is_null() {
                listing["said"] = said;
            }
        }
        Ok(listing)
    }

    fn on_the_kept_printer(&self, args: &Value) -> Result<Value, String> {
        let (id, choices, saved, last) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            if !prefs::on(&state.store.data.prefs, KEEP_PRINTER) {
                return Ok(state.listing());
            }
            let saved = (project.file.as_ref()).and_then(|file| file.settings.clone());
            (
                project.id,
                project.choices.clone(),
                saved,
                state.store.data.last.clone(),
            )
        };
        let (own, presets) = stands_on(&choices, saved.as_deref());
        let Some(((vendor, machine), own)) = last.zip(own) else {
            return Ok(lock(&self.state).listing());
        };
        let there =
            self.located(&vendor, &machine).is_some() || self.is_users(Kind::Machine, &machine);
        if own == machine || !there {
            return Ok(lock(&self.state).listing());
        }
        let shelf = self.shelf(&vendor)?;
        let inside = &choices.inside;
        let of_the_project = |kind: Kind, name: &str| {
            !made_up(name)
                && !self.is_users(kind, name)
                && !shelf.knows(kind, name)
                && inside_of(inside, kind, name).is_some()
        };
        let lost = of_the_project(Kind::Machine, &own)
            || presets.iter().any(|(kind, name)| {
                of_the_project(*kind, name) && !self.fits_in(&shelf, *kind, name, &machine, inside)
            });
        if lost {
            let words = tr(
                "This project uses presets saved into it that %1% cannot use, so it opened on its own printer, %2%.",
            );
            let said = json!({ "said": fill(&words, &[&machine, &own]) });
            return Ok(lock(&self.state).listing_with(said));
        }
        self.put_on(id, &vendor, &machine, false, true, true)?;
        let on = {
            let state = lock(&self.state);
            state.projects[state.target(&json!({ "project": id }))?]
                .choices
                .clone()
        };
        let bed = (self.printer_of(&on, None)?)
            .and_then(|(_, printer)| bed_of(&printer))
            .map(edge_engine::Bed::of);
        let mut state = lock(&self.state);
        let at = state.target(&json!({ "project": id }))?;
        let project = &mut state.projects[at];
        if let Some(put_back) = &mut project.put_back {
            put_back.before = Some((choices, machine));
        }
        if let Some((file, bed)) = project.file.clone().zip(bed) {
            let mut model = file.model.clone();
            if model.centre_overflowing(&bed) > 0 {
                let path = file.path.clone();
                project.file = Some(Arc::new(File {
                    path,
                    ..File::of(model)
                }));
                project.forget();
            }
        }
        Ok(state.listing())
    }

    /// The printer a project is sliced for is the one last used (Plater.cpp
    /// `on_action_slice_plate`, `preferred_printer`), where it is one of
    /// those added and not kept in the project.
    pub(in crate::api) fn last_used(&self, choices: &Choices, saved: Option<&Settings>) {
        if !prefs::on(&lock(&self.state).store.data.prefs, KEEP_PRINTER) {
            return;
        }
        let (Some(machine), _) = stands_on(choices, saved) else {
            return;
        };
        if inside_of(&choices.inside, Kind::Machine, &machine).is_some()
            && !self.is_users(Kind::Machine, &machine)
        {
            return;
        }
        let vendor = match &choices.vendor {
            Some(vendor) if choices.from_presets => Some(vendor.clone()),
            _ => {
                let base = self.system_printer(&machine);
                (self.installed().into_iter())
                    .find(|model| model.machines.iter().any(|own| own.name == base))
                    .map(|model| model.vendor)
            }
        };
        let Some(vendor) = vendor else { return };
        let mut state = lock(&self.state);
        let now = Some((vendor, machine));
        if state.store.data.last != now {
            super::keep(&mut state, |data| data.last = now);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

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

    fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
        session
            .call(name, &args)
            .unwrap_or_else(|error| panic!("{name}: {error}"))
    }

    fn open(session: &Arc<Session>, path: &Path) -> u64 {
        ask(session, "project_open", json!({ "path": path }))["id"]
            .as_u64()
            .unwrap()
    }

    /// A cube on the U1, saved: with its process saved inside it, or with
    /// the preset's.
    fn saved(dir: &Path, inside: bool) -> std::path::PathBuf {
        let session = session(&dir.join("made"));
        let cube = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/EdgeSlicer/resources/handy_models/OrcaToleranceTest.stl");
        let id = open(&session, &cube);
        ask(
            &session,
            "printer_select",
            json!({ "project": id, "vendor": "Snapmaker", "model": "Snapmaker U1" }),
        );
        ask(
            &session,
            "process_set",
            json!({ "project": id, "key": "wall_loops", "value": 5 }),
        );
        if inside {
            let own =
                json!({ "project": id, "kind": "process", "name": "Its own", "inside": true });
            ask(&session, "preset_save", own);
        }
        let path = dir.join(if inside { "inside.3mf" } else { "plain.3mf" });
        ask(
            &session,
            "project_save",
            json!({ "project": id, "path": path }),
        );
        path
    }

    #[test]
    fn a_project_goes_on_the_printer_last_used_where_that_is_asked_for() {
        let dir = tempfile::tempdir().unwrap();
        let session = session(&dir.path().join("own"));
        let other = ask(&session, "project_new", json!({}))["id"]
            .as_u64()
            .unwrap();
        ask(
            &session,
            "printer_select",
            json!({ "project": other, "vendor": "Elegoo", "model": "Elegoo Centauri Carbon" }),
        );
        let prefer = |keep: bool| {
            let set = json!({ "key": KEEP_PRINTER, "value": keep });
            ask(&session, "preference_set", set);
        };
        let kept = |id: u64| {
            let listing = ask(&session, "kept_printer", json!({ "project": id }));
            let project = ask(&session, "project", json!({ "project": id }));
            (listing["said"].clone(), project["choices"].clone())
        };
        let plain = saved(dir.path(), false);
        let id = open(&session, &plain);
        prefer(false);
        let (_, choices) = kept(id);
        assert_eq!(choices["machine"], "Snapmaker U1 (0.4 nozzle)", "{choices}");
        // On unless it is turned off; its process goes along with what is
        // set in it.
        prefer(true);
        let (said, choices) = kept(id);
        assert_eq!(said, Value::Null);
        assert_eq!(
            choices["machine"], "Elegoo Centauri Carbon 0.4 nozzle",
            "{choices}"
        );
        assert_eq!(choices["over"]["wall_loops"], "5", "{choices}");
        // One with a process of its own that the other cannot use stays.
        let id = open(&session, &saved(dir.path(), true));
        let (said, choices) = kept(id);
        assert_eq!(choices["machine"], "Snapmaker U1 (0.4 nozzle)", "{choices}");
        let said = said.as_str().unwrap();
        assert!(said.contains("Snapmaker U1 (0.4 nozzle)."), "{said}");
        // Saved from there, it keeps the process it carries.
        let path = dir.path().join("again.3mf");
        let answer = ask(
            &session,
            "project_save",
            json!({ "project": id, "path": path }),
        );
        assert_eq!(answer["saved"], true, "{answer}");
        let names = |path: &std::path::Path| {
            let mut file = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
            (0..file.len())
                .map(|at| file.by_index(at).unwrap().name().unwrap().into_owned())
                .filter(|name| name.contains("process_settings_"))
                .collect::<Vec<_>>()
        };
        assert_eq!(names(&path), ["Metadata/process_settings_1.config"]);
    }

    #[test]
    fn the_printer_sliced_with_is_the_last_used() {
        let dir = tempfile::tempdir().unwrap();
        let session = session(&dir.path().join("own"));
        let last = || lock(&session.state).store.data.last.clone();
        let id = open(&session, &saved(dir.path(), false));
        let elegoo = ask(&session, "project_new", json!({}))["id"].clone();
        ask(
            &session,
            "printer_select",
            json!({ "project": elegoo, "vendor": "Elegoo", "model": "Elegoo Centauri Carbon" }),
        );
        assert_eq!(last().unwrap().0, "Elegoo");
        ask(&session, "slice", json!({ "project": id }));
        assert_eq!(
            last(),
            Some(("Snapmaker".into(), "Snapmaker U1 (0.4 nozzle)".into()))
        );
    }
}
