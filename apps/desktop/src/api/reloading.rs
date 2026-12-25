//! Parts read from their files again: "Reload from disk" and "Reload All"
//! (Plater.cpp `reload_from_disk`, `reload_all_from_disk`), and "Replace
//! with STL" (`replace_with_stl`).
//!
//! The page asks first which files cannot be found (`reload_files`) and has
//! each picked, one after another, then makes the edit with what was
//! picked. The files are read before anything is changed.
//!
//! A file is looked for where it was; then, as in the reference, in the
//! folder of the project, and beside the ones picked.

use std::path::{Path, PathBuf};

use edge_engine::{Bed, Model, Source};
use serde_json::{Value, json};

use super::i18n::{fill, tr};
use super::{Session, needed, text, whole};

/// The edits made here.
pub(super) const OPS: [&str; 2] = ["reload", "replace"];

/// What was painted on a part, or sprayed on it, and is not any more.
const UNPAINTED: &str = "The paint on \"%1%\" could not be kept, as its surface is another now.";

/// What a part is read from.
#[derive(Clone, Debug, PartialEq)]
enum Place {
    /// The file it was, here or in another folder.
    Same(PathBuf),
    /// Another file, whose one part takes the part's place.
    Other(PathBuf),
    /// Not to be looked for.
    Left,
    Missing,
}

/// The name of a file, whichever system's folders it was written with.
pub(super) fn name_of(path: &Path) -> String {
    let whole = path.to_string_lossy();
    (whole.rsplit(['/', '\\']).next().unwrap_or_default()).to_owned()
}

/// What the person picked for a file that was not found: `{ from, to }`, and
/// no `to` to leave it.
struct Picked {
    from: String,
    to: Option<PathBuf>,
}

impl Picked {
    /// Whether it is the same file in another folder, and not another file.
    fn same(&self) -> bool {
        let from = name_of(Path::new(&self.from)).to_lowercase();
        (self.to.as_deref()).is_some_and(|to| name_of(to).to_lowercase() == from)
    }
}

fn picked(args: &Value) -> Result<Vec<Picked>, String> {
    let Some(list) = args.get("found").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    (list.iter())
        .map(|one| {
            Ok(Picked {
                from: needed(one, "from")?.to_owned(),
                to: text(one, "to").map(PathBuf::from),
            })
        })
        .collect()
}

fn place(file: &Path, project: Option<&Path>, picked: &[Picked]) -> Place {
    let told = file.to_string_lossy();
    if let Some(one) = picked.iter().find(|one| one.from == told) {
        return match &one.to {
            None => Place::Left,
            Some(to) if one.same() => Place::Same(to.clone()),
            Some(to) => Place::Other(to.clone()),
        };
    }
    if file.is_absolute() && file.is_file() {
        return Place::Same(file.to_owned());
    }
    let name = name_of(file);
    let near = picked.iter().filter(|one| one.same());
    (project.into_iter())
        .chain(near.filter_map(|one| one.to.as_deref()))
        .filter_map(Path::parent)
        .map(|folder| folder.join(&name))
        .find(|path| path.is_file())
        .map_or(Place::Missing, Place::Same)
}

/// The parts the page names, those of `objects`, `parts` of `object`, or
/// `all` there are, that can be read again.
fn asked(model: &Model, args: &Value) -> Result<Vec<(u64, u64, Source)>, String> {
    let ids = |key| {
        (args.get(key).and_then(Value::as_array))
            .map(|list| list.iter().filter_map(Value::as_u64).collect::<Vec<_>>())
    };
    let found = if args.get("all").and_then(Value::as_bool) == Some(true) {
        let every: Vec<u64> = model.objects().iter().map(|object| object.id()).collect();
        model.sources(&every, None)
    } else if let Some(objects) = ids("objects") {
        model.sources(&objects, None)
    } else {
        model.sources(&[whole(args, "object")?], ids("parts").as_deref())
    };
    found.map_err(|error| error.to_string())
}

/// What an edit made here came to.
#[derive(Default)]
pub(super) struct Done {
    /// Its name in the history; none when nothing was done.
    pub(super) name: Option<&'static str>,
    pub(super) note: Option<String>,
    /// What could not be done, to be told in a window.
    pub(super) notice: Option<Value>,
}

/// Each one once, in the order they came.
fn once(list: Vec<String>) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for one in list {
        if !seen.contains(&one) {
            seen.push(one);
        }
    }
    seen
}

impl Session {
    /// The next file the page has to have picked before a reload, or null
    /// when every one is found.
    pub(super) fn reload_files(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let file = stage.file.as_ref().ok_or("the project has no model")?;
        let picked = picked(args)?;
        // The last by name first, as the reference has it.
        let missing = (asked(&file.model, args)?.into_iter())
            .map(|(_, _, source)| source.file)
            .filter(|path| place(path, file.model.path(), &picked) == Place::Missing)
            .max()
            .map(|path| json!({ "from": path.to_string_lossy(), "name": name_of(&path) }));
        Ok(json!({ "missing": missing }))
    }

    /// Makes one of the edits of [`OPS`].
    pub(super) fn reload_edit(
        &self,
        model: &mut Model,
        bed: Option<&Bed>,
        op: &str,
        args: &Value,
    ) -> Result<Done, String> {
        let read = |path: &Path, args: &Value| self.open_model(path, args).map(Model::as_read);
        let mut unpainted: Vec<String> = Vec::new();
        let mut failed: Vec<String> = Vec::new();
        let mut done = Done::default();
        if op == "replace" {
            let path = Path::new(needed(args, "path")?);
            let part = args.get("part").and_then(Value::as_u64);
            let made = model
                .replace_part(bed, whole(args, "object")?, part, &read(path, args)?, path)
                .map_err(|error| tr(&error.to_string()))?;
            unpainted.extend(made.unpainted.then(|| name_of(path)));
            done.name = Some("Replace with STL");
        } else {
            let picked = picked(args)?;
            let project = model.path().map(Path::to_owned);
            let mut files: Vec<(PathBuf, Option<Model>)> = Vec::new();
            for (object, part, source) in asked(model, args)? {
                let (path, other) = match place(&source.file, project.as_deref(), &picked) {
                    Place::Same(path) => (path, false),
                    Place::Other(path) => (path, true),
                    Place::Left => continue,
                    Place::Missing => {
                        failed.push(name_of(&source.file));
                        continue;
                    }
                };
                let at = match files.iter().position(|(known, _)| *known == path) {
                    Some(at) => at,
                    None => {
                        let file = read(&path, &Value::Null);
                        files.push((path.clone(), file.map_err(|error| failed.push(error)).ok()));
                        files.len() - 1
                    }
                };
                let Some(file) = &files[at].1 else { continue };
                let made = if other {
                    (model.replace_part(bed, object, Some(part), file, &path)).map(Some)
                } else {
                    model.reload_part(bed, object, part, file, &path)
                };
                match made {
                    Ok(Some(made)) => {
                        unpainted.extend(made.unpainted.then(|| name_of(&path)));
                        done.name = Some(match args.get("all").and_then(Value::as_bool) {
                            Some(true) => "Reload all",
                            _ => "Reload from disk",
                        });
                    }
                    Ok(None) => failed.push(name_of(&source.file)),
                    Err(error) => {
                        failed.push(format!("{}: {}", name_of(&path), tr(&error.to_string())));
                    }
                }
            }
        }
        if !unpainted.is_empty() {
            let names = once(unpainted).join("\", \"");
            done.note = Some(fill(&tr(UNPAINTED), &[&names]));
        }
        if !failed.is_empty() {
            done.notice = Some(json!({
                "title": tr("Error during reload"),
                "text": format!("{}\n{}", tr("Unable to reload:"), once(failed).join("\n")),
            }));
        }
        Ok(done)
    }
}

#[cfg(test)]
mod tests;
