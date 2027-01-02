//! "Reopen the open projects at the next start" (Preferences): as the app
//! closes, its projects are written beside the settings as they are, and
//! the next run opens them again (ProjectStrip.cpp
//! `save_session_for_restart`, `restore_session`).

use std::path::PathBuf;

use serde_json::{Value, json};

use super::{MAX_OPEN, Session, lock, prefs, shown};

pub(super) const JSON: [&str; 2] = ["session_keep", "session_reopen"];

pub(super) const REOPEN: &str = "project_strip_restore_session";

/// What was open, and which of it was shown; written last and read first.
const MANIFEST: &str = "session.json";
const VERSION: u64 = 1;

impl Session {
    fn session_dir(&self) -> Option<PathBuf> {
        lock(&self.state).store.dir().map(|dir| dir.join("session"))
    }

    pub(super) fn reopening_json(&self, name: &str) -> Result<Value, String> {
        match name {
            "session_keep" => self.session_keep(),
            "session_reopen" => self.session_reopen(),
            other => Err(format!("there is no call named {other}")),
        }
    }

    /// The app is closing: every project with something in it is written,
    /// unsaved changes and all, if Preferences say so. Answers how many
    /// were, and the names of those that could not be, with why.
    fn session_keep(&self) -> Result<Value, String> {
        let nothing = json!({ "kept": 0, "failed": [] });
        let Some(dir) = self.session_dir() else {
            return Ok(nothing);
        };
        let (projects, active) = {
            let state = lock(&self.state);
            if !prefs::on(&state.store.data.prefs, REOPEN) {
                return Ok(nothing);
            }
            let projects: Vec<_> = (state.projects.iter())
                // A G-code file only looked at has nothing to keep.
                .filter(|project| !project.empty() && !project.preview_only())
                .filter_map(|project| {
                    let file = project.file.clone()?;
                    let origin = (file.path.as_deref())
                        .filter(|path| {
                            path.extension()
                                .is_some_and(|ext| ext.eq_ignore_ascii_case("3mf"))
                        })
                        .map(shown);
                    let about = json!({
                        "name": project.name,
                        "origin": origin,
                        "dirty": project.dirty(),
                        "plate": project.plate,
                    });
                    let prints = project.prints.lists();
                    let pricing = project.pricing.now();
                    Some((
                        project.id,
                        about,
                        file,
                        project.choices.clone(),
                        prints,
                        pricing,
                    ))
                })
                .collect();
            (projects, state.active)
        };
        if projects.is_empty() {
            return Ok(nothing);
        }
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let (mut kept, mut failed, mut front) = (Vec::new(), Vec::new(), None);
        // A copy that could not be opened again is still there under its
        // number, and is left alone.
        let mut free = (1..).map(|number| format!("{number}.3mf"));
        for (id, mut about, file, choices, prints, pricing) in projects {
            let name = free
                .find(|name| !dir.join(name).exists())
                .expect("there is always another number");
            let written = self.saving(&choices, Some(&file)).and_then(|saving| {
                let mut model = file.model.clone();
                model.set_inside(choices.inside.clone());
                model.set_print_histories(prints);
                model.set_pricing(pricing.text());
                model
                    .save(&dir.join(&name), &saving, None)
                    .map_err(|error| error.to_string())
            });
            if let Err(error) = written {
                failed.push(json!({ "name": about["name"], "error": error }));
                continue;
            }
            if id == active {
                front = Some(kept.len());
            }
            about["file"] = json!(name);
            kept.push(about);
        }
        let count = kept.len();
        if count > 0 {
            let manifest = json!({ "version": VERSION, "active": front, "projects": kept });
            super::menu::write_whole(&dir.join(MANIFEST), manifest.to_string().as_bytes())?;
        }
        Ok(json!({ "kept": count, "failed": failed }))
    }

    /// The start: what the run before kept is opened again, as it was, but
    /// for the plates' slices. A project opened meanwhile (the file the app
    /// was started with) stays in front. Answers the strip, with the ids of
    /// those `reopened` and, for each that `failed`, its name, why, and
    /// where its copy is.
    fn session_reopen(&self) -> Result<Value, String> {
        let (mut reopened, mut failed) = (Vec::new(), Vec::new());
        let dir = self.session_dir();
        let manifest = dir.as_deref().and_then(|dir| {
            let path = dir.join(MANIFEST);
            let text = std::fs::read_to_string(&path).ok()?;
            // Gone before anything is opened: a project that brings the app
            // down does so once.
            std::fs::remove_file(&path).ok()?;
            let manifest: Value = serde_json::from_str(&text).ok()?;
            (manifest["version"].as_u64() == Some(VERSION)).then_some(manifest)
        });
        let (Some(dir), Some(manifest)) = (dir, manifest) else {
            return Ok(lock(&self.state).listing_with(json!({ "reopened": [], "failed": [] })));
        };
        let front = {
            let state = lock(&self.state);
            let shown = &state.projects[state.active_index()];
            (!shown.blank()).then_some(shown.id)
        };
        let mut was_front = None;
        let projects = manifest["projects"]
            .as_array()
            .map_or(&[][..], Vec::as_slice);
        for (at, about) in projects.iter().enumerate() {
            let name = about["name"].as_str().unwrap_or_default();
            // A name in the folder, whatever the file says.
            let Some(path) = (about["file"].as_str())
                .and_then(|file| std::path::Path::new(file).file_name())
                .map(|file| dir.join(file))
            else {
                continue;
            };
            let room = {
                let state = lock(&self.state);
                // All that were open come back, whatever the limit is now.
                state.projects.len() < MAX_OPEN || state.projects[state.active_index()].blank()
            };
            let origin = about["origin"].as_str().map(PathBuf::from);
            let opened = if room {
                self.open_backup(&path, origin, name.to_owned())
            } else {
                Err(super::i18n::tr("Too many open projects"))
            };
            match opened {
                Ok(id) => {
                    let mut state = lock(&self.state);
                    let index = state.index_of(id).ok_or("a project is gone")?;
                    let project = &mut state.projects[index];
                    if about["dirty"] == false {
                        project.opened = project.file.clone();
                    }
                    let plate = (about["plate"].as_u64()).and_then(|id| u32::try_from(id).ok());
                    let there = |id| {
                        (project.file.as_ref())
                            .is_some_and(|file| file.plates.iter().any(|plate| plate.id == id))
                    };
                    if plate.is_some_and(there) {
                        project.plate = plate;
                    }
                    if manifest["active"].as_u64() == Some(at as u64) {
                        was_front = Some(id);
                    }
                    reopened.push(id);
                    let _ = std::fs::remove_file(&path);
                }
                Err(error) => {
                    failed.push(json!({ "name": name, "error": error, "copy": shown(&path) }));
                }
            }
        }
        let mut state = lock(&self.state);
        if let Some(id) = front.or(was_front).or(reopened.first().copied()) {
            state.active = id;
        }
        Ok(state.listing_with(json!({ "reopened": reopened, "failed": failed })))
    }
}

#[cfg(test)]
mod tests;
