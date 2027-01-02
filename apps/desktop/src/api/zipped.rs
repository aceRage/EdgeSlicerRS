//! "Import Zip Archive" (Plater.cpp `preview_zip_archive`,
//! FileArchiveDialog.cpp, libslic3r ZipOpen.cpp): what a ZIP archive holds
//! that can be opened, and the files chosen of it, written to a folder of
//! the app's own and then opened like any others.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};
use zip::ZipArchive;

use super::{Session, i18n::tr, lock, needed, prefs, shown};

/// What is offered of an archive: what the app opens.
const MODELS: [&str; 9] = [
    "3mf", "stl", "obj", "step", "stp", "glb", "gltf", "amf", "svg",
];
/// What an OBJ is coloured by (`zip_sidecar_image_extensions`), and what
/// names it.
const BESIDE_AN_OBJ: [&str; 9] = [
    "mtl", "png", "jpg", "jpeg", "bmp", "tga", "tif", "tiff", "webp",
];
/// The folder of the app's data the files are written to.
const FOLDER: &str = "zip";
/// Whether what is there is cleared by itself, and after how many days
/// (ZipWorkCleanup.hpp).
pub(super) const CLEANS: &str = "zip_work_cleanup";
pub(super) const DAYS: &str = "zip_work_cleanup_days";

/// `ZipCapValues`: how much is taken of an archive from elsewhere.
const MOST_ENTRIES: usize = 10_000;
const LARGEST: u64 = 2 << 30;
const MOST_BYTES: u64 = 4 << 30;
const MOST_RATIO: u64 = 200;
/// Below this the ratio does not matter.
const SMALL: u64 = 1 << 20;

/// One file of an archive.
struct Entry {
    index: usize,
    /// Its path in the archive, with `/` between folders.
    name: String,
    /// The same as a path that stays under the folder it is written to;
    /// none for one that would not.
    path: Option<PathBuf>,
    size: u64,
    packed: u64,
    encrypted: bool,
    link: bool,
}

fn extension(name: &str) -> String {
    let leaf = name.rsplit('/').next().unwrap_or_default();
    let (stem, extension) = leaf.rsplit_once('.').unwrap_or((leaf, ""));
    if stem.is_empty() {
        return String::new();
    }
    extension.to_ascii_lowercase()
}

fn folder(name: &str) -> &str {
    name.rsplit_once('/').map_or("", |(folder, _)| folder)
}

impl Entry {
    fn is_gcode(&self) -> bool {
        extension(&self.name) == "gcode"
    }

    /// What it is, as the window says it.
    fn kind(&self) -> &'static str {
        let own = extension(&self.name);
        if self.encrypted {
            "encrypted"
        } else if own == "zip" {
            "nested"
        } else if self.link || self.path.is_none() {
            "unsupported"
        } else if own == "gcode" {
            "gcode"
        } else if MODELS.contains(&own.as_str()) {
            "model"
        } else {
            "unsupported"
        }
    }

    /// Whether it can be chosen (`zip_entry_is_selectable`).
    fn usable(&self) -> bool {
        matches!(self.kind(), "model" | "gcode")
    }
}

/// What the system writes beside the files (`zip_entry_name_is_ignored`).
fn ignored(name: &str) -> bool {
    name.split('/').any(|part| part == "__MACOSX")
        || (name.rsplit('/').next()).is_some_and(|leaf| leaf.starts_with("._"))
}

/// An archive's files, those the system adds left out.
fn entries(archive: &mut ZipArchive<File>) -> Result<Vec<Entry>, String> {
    if archive.len() > MOST_ENTRIES {
        return Err(format!("the archive holds more than {MOST_ENTRIES} files"));
    }
    let mut found = Vec::new();
    for index in 0..archive.len() {
        let file = archive
            .by_index_raw(index)
            .map_err(|_| tr("Failed to read the ZIP archive."))?;
        let name = (file.name())
            .map_or_else(
                |_| String::from_utf8_lossy(file.name_raw()).into_owned(),
                std::borrow::Cow::into_owned,
            )
            .replace('\\', "/");
        if file.is_dir() || name.ends_with('/') || ignored(&name) {
            continue;
        }
        found.push(Entry {
            index,
            path: file.enclosed_name(),
            size: file.size(),
            packed: file.compressed_size(),
            encrypted: file.encrypted(),
            link: file.is_symlink(),
            name,
        });
    }
    Ok(found)
}

fn opened(path: &Path) -> Result<(ZipArchive<File>, Vec<Entry>), String> {
    let failed =
        || tr("Loading of a ZIP archive on path %1% has failed.").replace("%1%", &shown(path));
    let mut archive = File::open(path)
        .ok()
        .and_then(|file| ZipArchive::new(file).ok())
        .ok_or_else(failed)?;
    let entries = entries(&mut archive)?;
    Ok((archive, entries))
}

/// What is taken along with an OBJ: the materials and pictures in its folder
/// and below it. **Differs**: the reference reads the OBJ and its materials
/// for the ones they name.
fn beside<'a>(entries: &'a [Entry], chosen: &[&Entry]) -> Vec<&'a Entry> {
    let objs: Vec<&str> = (chosen.iter())
        .filter(|entry| extension(&entry.name) == "obj")
        .map(|entry| folder(&entry.name))
        .collect();
    (entries.iter())
        .filter(|entry| BESIDE_AN_OBJ.contains(&extension(&entry.name).as_str()))
        .filter(|entry| !entry.encrypted && !entry.link && entry.path.is_some())
        .filter(|entry| {
            let own = folder(&entry.name);
            objs.iter().any(|obj| {
                obj.is_empty()
                    || own == *obj
                    || (own.strip_prefix(obj)).is_some_and(|rest| rest.starts_with('/'))
            })
        })
        .collect()
}

/// Writes one file of an archive under `to`, and no more of it than it says
/// it holds.
fn write(archive: &mut ZipArchive<File>, entry: &Entry, to: &Path) -> Result<PathBuf, String> {
    let failed = || tr("Failed to extract the selected ZIP entries.");
    let path = to.join(entry.path.as_ref().ok_or_else(failed)?);
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(|_| failed())?;
    }
    let file = archive.by_index(entry.index).map_err(|_| failed())?;
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|_| failed())?;
    let written = std::io::copy(&mut file.take(entry.size + 1), &mut out).map_err(|_| failed())?;
    out.flush().map_err(|_| failed())?;
    if written != entry.size {
        return Err(failed());
    }
    Ok(path)
}

/// Takes away what was written `KEPT` ago and longer: folders named as
/// [`Session::zip_take`] names them, and nothing else.
fn clean(root: &Path, kept: Duration, used: &[PathBuf]) {
    let now = SystemTime::now();
    for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let ours = (name.to_string_lossy().strip_prefix("taken-"))
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit()));
        let old = (entry.metadata().ok())
            .filter(|about| about.is_dir())
            .and_then(|about| about.modified().ok())
            .and_then(|at| now.duration_since(at).ok())
            .is_some_and(|age| age > kept);
        let used = used.iter().any(|path| path.starts_with(entry.path()));
        if ours && old && !used {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

impl Session {
    /// Where the files go: the app's data folder, else, in a run that keeps
    /// none, the system's for what is not kept.
    fn zip_dir(&self) -> PathBuf {
        let state = lock(&self.state);
        match state.store.dir() {
            Some(dir) => dir.join(FOLDER),
            None => std::env::temp_dir().join("EdgeSlicerRS-zip"),
        }
    }

    /// "Delete extracted ZIP files automatically": the folders of files taken
    /// out of archives longer ago than is set go, but for those a file of an
    /// open project is in, or one its parts were read from.
    pub(super) fn clear_unzipped(&self) {
        let root = self.zip_dir();
        let (kept, files) = {
            let state = lock(&self.state);
            let kept = &state.store.data.prefs;
            if !prefs::on(kept, CLEANS) {
                return;
            }
            let days = prefs::number(kept, DAYS).unwrap_or(30).max(1);
            let files: Vec<_> = (state.projects.iter())
                .filter_map(|project| project.file.clone())
                .collect();
            (Duration::from_secs(days * 24 * 60 * 60), files)
        };
        let mut used = Vec::new();
        for file in files {
            used.extend(file.path.clone());
            let objects: Vec<u64> = file.model.objects().iter().map(|one| one.id()).collect();
            let sources = file.model.sources(&objects, None).unwrap_or_default();
            used.extend(sources.into_iter().map(|(_, _, source)| source.file));
        }
        clean(&root, kept, &used);
    }

    /// Whether a file was taken out of an archive: it is saved elsewhere, as
    /// its folder is cleared (Plater.cpp, "turns the next Save into Save
    /// As").
    pub(super) fn is_unzipped(&self, path: &Path) -> bool {
        path.starts_with(self.zip_dir())
    }

    /// `zip_list { path }`: `{ name, entries: [{ index, name, size, kind }] }`,
    /// `kind` "model", "gcode", "nested", "encrypted" or "unsupported".
    pub(super) fn zip_list(&self, args: &Value) -> Result<Value, String> {
        let path = Path::new(needed(args, "path")?);
        let (_, entries) = opened(path)?;
        if !entries.is_empty() && entries.iter().all(|entry| entry.encrypted) {
            return Err(tr("This ZIP is password-protected. %1% can't open encrypted archives; extract it with your system tool first.")
                .replace("%1%", "EdgeSlicerRS"));
        }
        let listed: Vec<Value> = (entries.iter())
            .map(|entry| {
                json!({
                    "index": entry.index,
                    "name": entry.name,
                    "size": entry.size,
                    "kind": entry.kind(),
                })
            })
            .collect();
        Ok(json!({
            "name": path.file_name().unwrap_or_default().to_string_lossy(),
            "entries": listed,
        }))
    }

    /// `zip_take { path, entries: [index] }`: writes those files, and what
    /// an OBJ among them is coloured by, to a folder of their own. `{ gcode }`
    /// or `{ models: [path] }`.
    pub(super) fn zip_take(&self, args: &Value) -> Result<Value, String> {
        let path = Path::new(needed(args, "path")?);
        let asked: BTreeSet<usize> = (args.get("entries").and_then(Value::as_array))
            .ok_or("entries were not given")?
            .iter()
            .filter_map(|index| usize::try_from(index.as_u64()?).ok())
            .collect();
        let (mut archive, entries) = opened(path)?;
        let chosen: Vec<&Entry> = (entries.iter())
            .filter(|entry| entry.usable() && asked.contains(&entry.index))
            .collect();
        if chosen.is_empty() || chosen.len() != asked.len() {
            return Err("the archive holds no such file".into());
        }
        let gcodes = chosen.iter().filter(|entry| entry.is_gcode()).count();
        if gcodes > 0 && gcodes < chosen.len() {
            return Err(tr("G-code files cannot be loaded with models together!"));
        }
        if gcodes > 1 {
            return Err(tr("Only one G-code file can be opened at the same time."));
        }
        let beside = beside(&entries, &chosen);
        let all = || beside.iter().chain(&chosen);
        let swollen = all().any(|entry| {
            entry.size > LARGEST
                || (entry.size > SMALL && entry.size / entry.packed.max(1) > MOST_RATIO)
        });
        if swollen || all().map(|entry| entry.size).sum::<u64>() > MOST_BYTES {
            return Err("the files in the archive are too large to be unpacked".into());
        }

        let root = self.zip_dir();
        self.clear_unzipped();
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        let dir = root.join(format!("taken-{stamp}"));
        std::fs::create_dir_all(&root)
            .and_then(|()| std::fs::create_dir(&dir))
            .map_err(|error| format!("{}: {error}", shown(&dir)))?;
        let mut taken = || -> Result<Vec<PathBuf>, String> {
            for entry in &beside {
                write(&mut archive, entry, &dir)?;
            }
            (chosen.iter())
                .map(|entry| write(&mut archive, entry, &dir))
                .collect()
        };
        match taken() {
            Ok(paths) if gcodes == 1 => Ok(json!({ "gcode": paths[0] })),
            Ok(paths) => Ok(json!({ "models": paths })),
            Err(error) => {
                let _ = std::fs::remove_dir_all(&dir);
                Err(error)
            }
        }
    }
}

#[cfg(test)]
#[path = "zipped_tests.rs"]
mod tests;
