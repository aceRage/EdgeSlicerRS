//! "Add Custom Models" and "Save to Custom Models" (libslic3r
//! CustomModels.cpp, GUI CustomModelsMenu.cpp): a folder of models of the
//! person's own in the app's data folder, shown as a menu with a sub-menu
//! for each folder in it.

use std::path::{Path, PathBuf};

use edge_engine::{Model, Saving};
use serde_json::{Value, json};

use super::{
    Session, edit,
    i18n::{fill, tr},
    lock, needed, shown,
};

/// `library_folder_name`.
const FOLDER: &str = "custom_models";
/// Models listed over the whole tree, and levels of folders below the
/// first (`ScanLimits`).
const MOST_FILES: usize = 400;
const MOST_DEPTH: usize = 4;
/// The most characters of a file's name (`sanitize_download_filename`).
const LONGEST: usize = 150;

/// `natural_compare`: numbers in names by their value, letters without
/// their case, and names alike in that by their bytes.
fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    let (x, y) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0, 0);
    while i < x.len() && j < y.len() {
        if x[i].is_ascii_digit() && y[j].is_ascii_digit() {
            let number = |text: &[u8], from: usize| {
                let end = (from..text.len())
                    .find(|at| !text[*at].is_ascii_digit())
                    .unwrap_or(text.len());
                let start = (from..end - 1)
                    .find(|at| text[*at] != b'0')
                    .unwrap_or(end - 1);
                (start, end)
            };
            let ((from, end), (from2, end2)) = (number(x, i), number(y, j));
            let order = (end - from)
                .cmp(&(end2 - from2))
                .then_with(|| x[from..end].cmp(&y[from2..end2]));
            if order.is_ne() {
                return order;
            }
            (i, j) = (end, end2);
            continue;
        }
        let order = x[i].to_ascii_lowercase().cmp(&y[j].to_ascii_lowercase());
        if order.is_ne() {
            return order;
        }
        i += 1;
        j += 1;
    }
    (x.len() - i).cmp(&(y.len() - j)).then_with(|| a.cmp(b))
}

fn ending(path: &Path) -> String {
    path.extension()
        .map(|ext| ext.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// What of the folder has been listed.
#[derive(Default)]
struct Scan {
    listed: usize,
    more: bool,
}

impl Scan {
    /// The models in `dir`, files before folders, and those of its folders
    /// (`scan_into`). A folder with none is left out, and so is what starts
    /// with a dot or `~$`, and what is no model.
    fn folder(&mut self, dir: &Path, depth: usize) -> Value {
        let (mut files, mut folders) = (Vec::new(), Vec::new());
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || name.starts_with("~$") {
                continue;
            }
            let path = entry.path();
            // As a link leads.
            let Ok(kind) = std::fs::metadata(&path) else {
                continue;
            };
            if kind.is_dir() {
                if depth < MOST_DEPTH {
                    folders.push((name, path));
                }
            } else if kind.is_file()
                && matches!(
                    ending(&path).as_str(),
                    "3mf" | "stl" | "obj" | "step" | "stp"
                )
            {
                files.push((name, path));
            }
        }
        files.sort_by(|a, b| natural(&a.0, &b.0));
        folders.sort_by(|a, b| natural(&a.0, &b.0));
        if files.len() > MOST_FILES - self.listed {
            files.truncate(MOST_FILES - self.listed);
            self.more = true;
        }
        self.listed += files.len();
        let stems: Vec<String> = files.iter().map(|(_, path)| stem(path)).collect();
        let models: Vec<Value> = (files.iter().enumerate())
            .map(|(at, (_, path))| {
                // Two alike but for the ending are told apart by it.
                let twin = (stems.iter().enumerate())
                    .any(|(other, name)| other != at && name.eq_ignore_ascii_case(&stems[at]));
                let label = match twin {
                    true => format!("{} (.{})", stems[at], ending(path)),
                    false => stems[at].clone(),
                };
                json!({ "label": label, "path": shown(path) })
            })
            .collect();
        let mut inner = Vec::new();
        for (name, path) in folders {
            if self.listed >= MOST_FILES {
                self.more = true;
                break;
            }
            let mut held = self.folder(&path, depth + 1);
            let empty = |key: &str| held[key].as_array().is_none_or(Vec::is_empty);
            if empty("files") && empty("folders") {
                continue;
            }
            held["label"] = json!(name);
            inner.push(held);
        }
        json!({ "files": models, "folders": inner })
    }
}

/// The file a typed name is kept under (`library_file_name`,
/// `sanitize_download_filename`); none where nothing is left of it. What
/// no file system takes is put as `_`, and a name Windows keeps for a
/// device has one before it.
fn file_name(typed: &str) -> Option<String> {
    let typed = typed.trim();
    let bare = match typed
        .len()
        .checked_sub(4)
        .and_then(|at| typed.split_at_checked(at))
    {
        Some((stem, end)) if end.eq_ignore_ascii_case(".3mf") => stem,
        _ => typed,
    };
    let last = bare.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = (last.chars())
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let clean = clean.trim_matches(['.', ' ']);
    if clean.is_empty() {
        return None;
    }
    let first = clean.split('.').next().unwrap_or_default().trim_end();
    let first = first.to_ascii_uppercase();
    let numbered = |of: &str| {
        (first.strip_prefix(of)).is_some_and(|n| n.len() == 1 && ("1"..="9").contains(&n))
    };
    let device = matches!(
        first.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || numbered("COM")
        || numbered("LPT");
    let mut name = String::from(if device { "_" } else { "" });
    // Within the limit with its ending, and never through a letter.
    for c in clean.chars() {
        if name.len() + c.len_utf8() + ".3mf".len() > LONGEST {
            break;
        }
        name.push(c);
    }
    Some(format!("{}.3mf", name.trim_end_matches(['.', ' '])))
}

impl Session {
    /// The folder, made when it is first needed; an error in a session that
    /// keeps nothing.
    fn custom_models_dir(&self) -> Result<PathBuf, String> {
        let state = lock(&self.state);
        let dir = state.store.dir().ok_or("this run keeps no data folder")?;
        Ok(dir.join(FOLDER))
    }

    /// A folder the window may show in the system's file manager, by name:
    /// "data" ("Show Configuration Folder") or "custom_models". No other
    /// path is taken, so the page can open nothing else.
    pub fn folder_named(&self, name: &str) -> Result<PathBuf, String> {
        let dir = match name {
            "custom_models" => self.custom_models_dir()?,
            "data" => (lock(&self.state).store.dir())
                .ok_or("this run keeps no data folder")?
                .to_path_buf(),
            other => return Err(format!("there is no folder named {other}")),
        };
        std::fs::create_dir_all(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;
        Ok(dir)
    }

    /// `custom_models`: `{ files: [{ label, path }], folders: [the same,
    /// with a label], more }`, read from the folder each time.
    pub(super) fn custom_model_list(&self) -> Result<Value, String> {
        let mut scan = Scan::default();
        let mut found = match self.custom_models_dir() {
            Ok(dir) => scan.folder(&dir, 0),
            Err(_) => json!({ "files": [], "folders": [] }),
        };
        found["more"] = json!(scan.more);
        Ok(found)
    }

    /// `custom_model_save`: the objects of `copies`, one copy of each, as
    /// `name` in the folder: with their parts, own settings and paint, and
    /// none of the project's settings (`save_objects`). Answers `{ exists,
    /// name }` where there is one, unless `replace`; else `{ saved }`.
    pub(super) fn custom_model_save(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let file = stage.file.as_ref().ok_or("the project has no objects")?;
        let name = file_name(needed(args, "name")?).ok_or_else(|| {
            tr("That name cannot be used as a file name. Please choose another one.")
        })?;
        let path = self.custom_models_dir()?.join(&name);
        if path.exists() && args.get("replace").and_then(Value::as_bool) != Some(true) {
            return Ok(json!({ "exists": true, "name": name }));
        }
        // One copy of each object, where an object has several selected.
        let mut copies = edit::ids(args, "copies")?;
        let of = |copy: &u64| {
            (file.model.objects().iter())
                .find(|object| object.copies().iter().any(|held| held.id() == *copy))
                .map(|object| object.id())
        };
        let mut seen = Vec::new();
        copies.retain(|copy| {
            let object = of(copy);
            let new = !seen.contains(&object);
            seen.push(object);
            new
        });
        let failed = |error: String| fill(&tr("Could not save the custom model: %1%"), &[&error]);
        let bed = stage.bed();
        let copied =
            (file.model.copy_out(bed.as_ref(), &copies)).map_err(|e| failed(e.to_string()))?;
        let mut model = Model::new();
        (model.paste(bed.as_ref(), &copied, None)).map_err(|e| failed(e.to_string()))?;
        self.folder_named(FOLDER)?;
        // Written whole beside it and put in its place, as every project is.
        (model.save(&path, &Saving::None, bed.as_ref())).map_err(|e| failed(e.to_string()))?;
        Ok(json!({ "saved": name }))
    }
}

#[cfg(test)]
#[path = "custom_models_tests.rs"]
mod tests;
