//! Model files brought in: added to the project shown or opened as one of
//! their own. They are read first, and what the reference then asks about
//! them is asked one after another (Plater.cpp `load_files`:
//! `run_model_load_prompts` for each file, "Load these files as a single
//! object with multiple parts?" for several, and `load_model_objects`'s
//! "Object too large"), before anything is changed. The answers are put to
//! what was read; then the edit "add" or `project_open` takes it by its
//! number.
//!
//! Here all of them are asked before the files are in the project, so that
//! one step of the history takes all of it back.

use std::path::{Path, PathBuf};

use edge_engine::{Bed, Model, Opened};
use serde_json::{Value, json};

use super::{Session, i18n::tr, lock, needed, prefs, step, whole};

/// The calls answered here.
pub(super) const JSON: [&str; 3] = ["bring_begin", "bring_answer", "bring_drop"];

/// "Auto-Drop imported models" (Preferences.cpp l.2793).
pub(super) const AUTO_DROP: &str = "auto_drop_on_import";
/// "Load Behaviour" (Preferences.cpp l.2782).
pub(super) const LOAD_BEHAVIOUR: &str = "project_load_behaviour";

/// The two ways a project file is imported, and what is said of each
/// (Plater.cpp `ProjectDropDialog`).
const GEOMETRY: (&str, &str) = (
    "Import geometry only",
    "Adds only the models to the current project. Settings set on an object or on one of its parts (and on modifiers) are not kept, so the models follow the current project's settings. The file's printer, filament and process settings are not imported.",
);
const SETTINGS: (&str, &str) = (
    "Import with object settings",
    "Adds the models to the current project and keeps the settings set on each object, each part and each modifier (including height-range settings). Scripts, host addresses and similar settings are removed, and filaments the current project does not have become filament 1. The file's printer, filament and process settings are not imported.",
);

/// What is asked or told next; the numbers are of a file, and then of an
/// object of it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Next {
    /// What of the project files' settings comes along: "Import project
    /// file".
    Settings,
    /// "Objects with zero volume removed".
    Empty(usize),
    /// "maybe in meters or inches".
    Unit(usize),
    /// "This file contains several objects positioned at multiple heights."
    Heights(usize),
    /// "Load these files as a single object with multiple parts?"
    One,
    Large(usize, usize),
    /// G-code in a project that is not the vendors', to be told of
    /// ([`Session::code_of_its_own`]).
    Code,
    Nothing,
}

/// The files brought in last, and the number given last.
#[derive(Default)]
pub(super) struct Held {
    last: u64,
    now: Option<Brought>,
}

/// The files read, while they are asked about.
pub(super) struct Brought {
    id: u64,
    files: Vec<Model>,
    paths: Vec<PathBuf>,
    /// For a file opened as a project of its own: as it is opened when
    /// nothing was said of it.
    opened: Option<Model>,
    /// Whether something was made of a file that it does not say itself.
    changed: bool,
    bed: Option<Bed>,
    next: Next,
    /// Objects there was nothing of, by file.
    empty: Vec<usize>,
    /// What does not fit together in the files ([`step::notice`]).
    pub(super) notice: Option<Value>,
    /// What to tell of a project's own G-code.
    code: Option<Value>,
    /// The files that could not be read, and why.
    failed: Vec<String>,
    /// How many filaments there are where they are brought to.
    filaments: usize,
    /// Whether "Import with object settings" was chosen last.
    last: bool,
    /// What was changed of the settings that came along, for the person.
    pub(super) said: Vec<String>,
}

/// Several files' notices as one, under the first one's title.
pub(super) fn together(notices: Vec<Value>) -> Option<Value> {
    let mut all = notices.into_iter();
    let mut first = all.next()?;
    let rest: Vec<String> = all
        .filter_map(|one| one["text"].as_str().map(str::to_owned))
        .collect();
    if !rest.is_empty() {
        let text = first["text"].as_str().unwrap_or_default();
        first["text"] = format!("{text}\n{}", rest.join("\n")).into();
    }
    Some(first)
}

/// A file as it is opened when nothing is asked of it. A project's parts
/// say themselves where they are from.
fn as_opened(opened: Opened) -> Model {
    let project = opened.is_project();
    let mut model = Model::in_window(opened);
    if !project {
        model.note_sources();
    }
    model
}

fn name_of(path: &Path) -> String {
    (path.file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn is_3mf(path: &Path) -> bool {
    (path.extension()).is_some_and(|ext| ext.eq_ignore_ascii_case("3mf"))
}

impl Brought {
    /// A file to open just as it is, nothing asked.
    pub(super) fn as_it_is(path: &Path, opened: Opened) -> Self {
        Self {
            notice: step::notice(path, opened.notes()),
            opened: Some(as_opened(opened)),
            next: Next::Nothing,
            ..Self::empty(None)
        }
    }

    fn empty(bed: Option<Bed>) -> Self {
        Self {
            id: 0,
            files: Vec::new(),
            paths: Vec::new(),
            opened: None,
            changed: false,
            bed,
            next: Next::Empty(0),
            empty: Vec::new(),
            notice: None,
            code: None,
            failed: Vec::new(),
            filaments: 1,
            last: false,
            said: Vec::new(),
        }
    }

    /// The names of the project files that have settings on their objects.
    fn with_settings(&self) -> Vec<String> {
        (self.files.iter().zip(&self.paths))
            .filter(|(file, path)| is_3mf(path) && file.has_object_settings())
            .map(|(_, path)| name_of(path))
            .collect()
    }

    /// The project files with the settings of their objects or without them
    /// (CustomModels.cpp `apply_project_import_mode`).
    fn settle_settings(&mut self, keep: bool) {
        for (file, path) in self.files.iter_mut().zip(&self.paths) {
            if !is_3mf(path) {
                continue;
            }
            if !keep {
                file.leave_settings();
                continue;
            }
            let name = name_of(path);
            let fit = file.fit_settings(self.filaments);
            if fit.removed > 0 {
                self.said.push(
                    tr("Post-processing scripts and similar settings from \"%1%\" were removed.")
                        .replace("%1%", &name),
                );
            }
            if let Some(highest) = fit.missing {
                self.said.push(
                    tr("\"%1%\" uses filament %2%, but this project has %3% filament(s). Everything assigned to a missing filament now uses filament 1.")
                        .replace("%2%", &highest.to_string())
                        .replace("%3%", &self.filaments.to_string())
                        .replace("%1%", &name),
                );
            }
        }
    }

    /// Goes on to the next thing there is to ask, and answers it.
    fn ask(&mut self) -> Option<Value> {
        let yes_no = |title: &str, text: String| {
            Some(json!({
                "title": tr(title), "text": text, "yes": tr("Yes"), "no": tr("No"),
            }))
        };
        loop {
            match self.next {
                Next::Settings => {
                    let label = match &self.with_settings()[..] {
                        [one] => one.clone(),
                        several => format!("{} files", several.len()),
                    };
                    return Some(json!({
                        "title": tr("Import project file"),
                        "text": format!("{}: {label}", tr("Please select an action")),
                        "options": [
                            { "name": tr(GEOMETRY.0), "tip": tr(GEOMETRY.1) },
                            { "name": tr(SETTINGS.0), "tip": tr(SETTINGS.1) },
                        ],
                        "first": usize::from(self.last),
                        "yes": tr("OK"), "no": tr("Cancel"),
                    }));
                }
                Next::Empty(at) if at >= self.files.len() => {
                    // Nothing more is asked of a file with nothing in it.
                    let mut paths = std::mem::take(&mut self.paths).into_iter();
                    let files = std::mem::take(&mut self.files);
                    for (file, path) in files.into_iter().zip(&mut paths) {
                        if !file.objects().is_empty() {
                            self.files.push(file);
                            self.paths.push(path);
                        }
                    }
                    self.next = Next::One;
                }
                Next::Empty(at) => {
                    if self.empty[at] > 0 {
                        return Some(json!({
                            "title": tr("The volume of the object is zero"),
                            "text": tr("Objects with zero volume removed"),
                            "yes": tr("OK"),
                        }));
                    }
                    self.next = Next::Unit(at);
                }
                Next::Unit(at) => {
                    if self.files[at].small_unit().is_some() {
                        let name = name_of(&self.paths[at]);
                        return yes_no(
                            "Object too small",
                            tr("The object from file %s is too small, and maybe in meters or inches.\n Do you want to scale to millimeters?")
                                .replacen("%s", &name, 1),
                        );
                    }
                    self.next = Next::Heights(at);
                }
                Next::Heights(at) => {
                    if self.files[at].at_several_heights() {
                        return yes_no(
                            "Multi-part object detected",
                            tr(
                                "This file contains several objects positioned at multiple heights.\nInstead of considering them as multiple objects, should \nthe file be loaded as a single object having multiple parts?",
                            ),
                        );
                    }
                    self.next = Next::Empty(at + 1);
                }
                Next::One => {
                    // Not with a project among them, whose objects have
                    // settings (`LoadFilesType::MultipleOther`).
                    if self.files.len() > 1 && !self.paths.iter().any(|path| is_3mf(path)) {
                        return yes_no(
                            "Object with multiple parts was detected",
                            tr("Load these files as a single object with multiple parts?\n"),
                        );
                    }
                    self.next = Next::Large(0, 0);
                }
                Next::Large(file, _) if file >= self.files.len() => self.next = Next::Nothing,
                Next::Large(file, at) if at >= self.files[file].objects().len() => {
                    self.next = Next::Large(file + 1, 0);
                }
                Next::Large(file, at) => {
                    let found =
                        (self.bed.as_ref()).and_then(|bed| self.files[file].too_large(bed, at));
                    if let Some((_, must)) = found {
                        let mut ask = yes_no(
                            "Object too large",
                            tr(
                                "Your object appears to be too large, do you want to scale it down to fit the print bed automatically?",
                            ),
                        );
                        if must && let Some(ask) = &mut ask {
                            ask["no"] = Value::Null;
                        }
                        return ask;
                    }
                    self.next = Next::Large(file, at + 1);
                }
                Next::Code => return self.code.clone(),
                Next::Nothing => return None,
            }
        }
    }

    /// Puts an answer to what was asked last; to a choice, that the second
    /// was picked.
    fn answer(&mut self, yes: bool) {
        self.changed |= yes && self.next != Next::Code;
        self.next = match self.next {
            Next::Settings => {
                self.settle_settings(yes);
                Next::Empty(0)
            }
            Next::Empty(at) => {
                self.changed = true;
                Next::Unit(at)
            }
            Next::Unit(at) => {
                if yes && let Some(unit) = self.files[at].small_unit() {
                    self.files[at].take_in(unit);
                }
                Next::Heights(at)
            }
            Next::Heights(at) => {
                if yes && let Some(one) = Model::as_one(&self.files[at..=at]) {
                    self.files[at] = one;
                }
                Next::Empty(at + 1)
            }
            Next::One => {
                if yes && let Some(one) = Model::as_one(&self.files) {
                    self.files = vec![one];
                }
                Next::Large(0, 0)
            }
            Next::Large(file, at) => {
                let found = (self.bed.as_ref()).and_then(|bed| self.files[file].too_large(bed, at));
                // Ten thousand times the bed is more than can be reckoned
                // with, and is not a choice.
                if let Some((times, must)) = found
                    && (yes || must)
                {
                    self.files[file].shrink(at, times);
                    self.changed = true;
                }
                Next::Large(file, at + 1)
            }
            Next::Code | Next::Nothing => Next::Nothing,
        };
    }

    /// What the page is told: what to ask, or that all is asked, and then
    /// whether there is nothing left to bring in.
    fn said(&mut self) -> Value {
        let ask = self.ask();
        let nothing = ask.is_none() && self.files.is_empty();
        json!({ "id": self.id, "ask": ask, "nothing": nothing, "failed": self.failed })
    }

    /// The models to add, once nothing is left to ask.
    pub(super) fn models(&self) -> &[Model] {
        &self.files
    }

    /// The model of a file to open, and whether it is something else than
    /// the file.
    pub(super) fn opened(self) -> Result<(Model, bool), String> {
        let Some(as_it_is) = self.opened.filter(|_| !self.changed) else {
            let [model] = &self.files[..] else {
                return Err("one file is opened at a time".into());
            };
            // A mesh is one still, larger or not.
            if model.bare() {
                return Ok((model.clone(), true));
            }
            let mut whole = Model::new();
            (whole.import(self.bed.as_ref(), model, None)).map_err(|error| error.to_string())?;
            whole.saved_as(&self.paths[0]);
            return Ok((whole, true));
        };
        Ok((as_it_is, false))
    }
}

impl Session {
    /// The files that were read under this number, all asked about; they
    /// are the caller's then.
    pub(super) fn brought(&self, id: u64) -> Result<Brought, String> {
        (lock(&self.bringing).now)
            .take_if(|held| held.id == id && held.next == Next::Nothing)
            .ok_or_else(|| "those files are not held any more".into())
    }

    /// Reads the files, each `{ path, step }`, for the project's printer.
    fn bring(&self, args: &Value) -> Result<Brought, String> {
        let opening = args.get("opening").and_then(Value::as_bool) == Some(true);
        let stage = self.stage_of(args)?;
        let keeps = !prefs::on(&lock(&self.state).store.data.prefs, AUTO_DROP);
        // "Automatically orient stls on the Z axis upon initial import."
        let turned = (stage.printer.as_deref())
            .and_then(|printer| printer.text("preferred_orientation")?.trim().parse().ok())
            .unwrap_or(0.0);
        let files = (args.get("files").and_then(Value::as_array)).ok_or("files was not given")?;
        if opening && files.len() != 1 {
            return Err("one file is opened at a time".into());
        }
        let mut brought = Brought::empty(stage.bed());
        let mut notices = Vec::new();
        for file in files {
            let path = Path::new(needed(file, "path")?);
            let opened: Opened = match self.open_model(path, file) {
                Ok(opened) => opened,
                // One that cannot be read does not keep back the others.
                Err(error) => {
                    brought.failed.push(error);
                    continue;
                }
            };
            notices.extend(step::notice(path, opened.notes()));
            if opening {
                brought.opened = Some(as_opened(opened.clone()));
            }
            // A project opened is as it was saved; nothing is asked.
            let project = opening && opened.is_project();
            let mut model = Model::as_read(opened);
            let mut empty = 0;
            if !project {
                // Before parts of several files are put together.
                model.note_sources();
                empty = model.drop_empty();
                if !is_3mf(path) && turned != 0.0 {
                    model.turn_all(turned);
                    brought.changed = true;
                }
                if keeps {
                    model.keep_heights();
                    brought.changed = true;
                }
            }
            if project {
                brought.code = self.code_of_its_own(&model);
                brought.next = match brought.code {
                    Some(_) => Next::Code,
                    None => Next::Nothing,
                };
            }
            brought.empty.push(empty);
            brought.files.push(model);
            brought.paths.push(path.to_owned());
        }
        if brought.files.is_empty() {
            return Err(brought.failed.join("\n"));
        }
        brought.notice = together(notices);
        if !opening {
            let text = |key: &str| args.get(key).and_then(Value::as_str);
            brought.last = text("last") == Some("settings");
            if let Some(file) = &stage.file {
                brought.filaments = super::mixed::colours(&file.model).len().max(1);
            }
            let asked = match text("settings") {
                Some("keep") => Some(true),
                Some("leave") => Some(false),
                _ => self.keeps_settings(),
            };
            match asked {
                Some(keep) => brought.settle_settings(keep),
                None if brought.with_settings().is_empty() => {}
                None => brought.next = Next::Settings,
            }
        }
        Ok(brought)
    }

    /// Whether the objects of a project file keep their settings when it is
    /// imported, by "Load Behaviour"; none to ask
    /// (`decide_import_project_choice`).
    fn keeps_settings(&self) -> Option<bool> {
        let how = prefs::text(&lock(&self.state).store.data.prefs, LOAD_BEHAVIOUR);
        match how.as_str() {
            "load_all" | "load_geometry_only" => Some(false),
            "load_geometry_with_settings" => Some(true),
            _ => None,
        }
    }

    /// Keeps what was read until it is asked for, in place of what was
    /// brought in before, and answers what there is to ask.
    fn hold(&self, mut brought: Brought) -> Value {
        let mut held = lock(&self.bringing);
        held.last += 1;
        brought.id = held.last;
        let said = brought.said();
        held.now = Some(brought);
        said
    }

    /// Reads a file to open it as a project of its own; `Err` with what
    /// there is to ask first, when there is something.
    pub(super) fn bring_to_open(
        &self,
        path: &Path,
        args: &Value,
    ) -> Result<Result<Brought, Value>, String> {
        let file = json!({ "path": path, "step": args.get("step") });
        let mut brought = self.bring(&json!({ "files": [file], "opening": true }))?;
        Ok(match brought.ask() {
            None => Ok(brought),
            Some(_) => Err(self.hold(brought)),
        })
    }

    pub(super) fn bring_json(&self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            // Answers `{ id, ask, nothing, failed }`: `ask` is what to ask
            // first (`title`, `text`, `yes`, `no`, without `no` something
            // to be told; with `options` one of two to pick, the second
            // answered with `yes`), null when nothing is. `settings`:
            // whether a project file's objects "keep" theirs or "leave"
            // them, else it is asked, `last` what was chosen last.
            "bring_begin" => {
                let brought = self.bring(args)?;
                Ok(self.hold(brought))
            }
            "bring_answer" => {
                let id = whole(args, "id")?;
                let yes = args.get("yes").and_then(Value::as_bool) == Some(true);
                let mut held = lock(&self.bringing);
                let brought = (held.now.as_mut())
                    .filter(|held| held.id == id)
                    .ok_or("those files are not held any more")?;
                brought.answer(yes);
                Ok(brought.said())
            }
            "bring_drop" => {
                let id = whole(args, "id")?;
                lock(&self.bringing).now.take_if(|held| held.id == id);
                Ok(Value::Null)
            }
            other => Err(format!("there is no call named {other}")),
        }
    }
}

#[cfg(test)]
pub(super) mod tests;
