//! "Export Toolpaths as OBJ...": the lines Preview shows as a model, with
//! the colours it shows them in (GCodeViewer.cpp `export_toolpaths_to_obj`).
//!
//! The page knows what is shown and in which colour, so it says so: the
//! first move, and from it on runs of so many moves of one colour.

use std::{
    io::{BufWriter, Write},
    path::{Path, PathBuf},
};

use serde_json::{Value, json};

use super::{Session, Shown};
use crate::api::{needed, shown, whole};

/// The colours, as red, green and blue.
fn colours_of(args: &Value) -> Result<Vec<[u8; 3]>, String> {
    let wrong = || "colours cannot be read".to_owned();
    (args.get("colours").and_then(Value::as_array))
        .ok_or("colours was not given")?
        .iter()
        .map(|colour| {
            let parts = colour.as_array().filter(|parts| parts.len() == 3);
            let mut out = [0; 3];
            for (part, value) in out.iter_mut().zip(parts.ok_or_else(wrong)?) {
                let value = value.as_u64().and_then(|value| u8::try_from(value).ok());
                *part = value.ok_or_else(wrong)?;
            }
            Ok(out)
        })
        .collect()
}

/// `runs`: how many moves, and the colour's place in the list or -1 for
/// moves that are not shown, one after another.
fn runs_of(args: &Value, colours: usize) -> Result<Vec<(usize, Option<usize>)>, String> {
    let wrong = || "runs cannot be read".to_owned();
    let list: Vec<i64> = (args.get("runs").and_then(Value::as_array))
        .ok_or("runs was not given")?
        .iter()
        .map(|value| value.as_i64().ok_or_else(wrong))
        .collect::<Result<_, _>>()?;
    let (runs, rest) = list.as_chunks::<2>();
    if !rest.is_empty() {
        return Err(wrong());
    }
    (runs.iter())
        .map(|[count, colour]| {
            let count = usize::try_from(*count).map_err(|_| wrong())?;
            match usize::try_from(*colour) {
                Ok(colour) if colour < colours => Ok((count, Some(colour))),
                Err(_) if *colour == -1 => Ok((count, None)),
                _ => Err(wrong()),
            }
        })
        .collect()
}

/// Writes a file beside its place and puts it there once it is whole.
/// Answers what `write` did, and how long the file is.
fn put<T>(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<std::fs::File>) -> std::io::Result<T>,
) -> Result<(T, u64), String> {
    let mut beside = path.as_os_str().to_owned();
    beside.push(".tmp");
    let beside = PathBuf::from(beside);
    let made = (|| {
        let mut out = BufWriter::new(std::fs::File::create(&beside)?);
        let done = write(&mut out)?;
        out.flush()?;
        let length = out.get_ref().metadata()?.len();
        drop(out);
        std::fs::rename(&beside, path)?;
        Ok((done, length))
    })();
    made.map_err(|error: std::io::Error| {
        let _ = std::fs::remove_file(&beside);
        format!("{}: {error}", path.display())
    })
}

impl Session {
    /// `export_toolpaths { path, first, runs, colours, replace? }`: the
    /// model at `path` (`.obj`) and its materials beside it (`.mtl`).
    /// Without `replace`, a file there already, of the two, is only named
    /// (`{ exists, path }`). Answers `{ path, materials, bytes, triangles }`.
    pub(super) fn export_toolpaths(&self, args: &Value) -> Result<Value, String> {
        let colours = colours_of(args)?;
        let runs = runs_of(args, colours.len())?;
        let first = whole(args, "first")? as usize;
        let mut path = PathBuf::from(needed(args, "path")?.trim());
        if !(path.extension()).is_some_and(|ext| ext.eq_ignore_ascii_case("obj")) {
            let mut named = path.into_os_string();
            named.push(".obj");
            path = PathBuf::from(named);
        }
        let materials = path.with_extension("mtl");
        if args.get("replace").and_then(Value::as_bool) != Some(true)
            && let Some(there) = [&path, &materials].into_iter().find(|path| path.exists())
        {
            return Ok(json!({ "exists": true, "path": shown(there) }));
        }
        let (of, _) = self.shown(args)?;
        let moves = match &of {
            Shown::Sliced(done) if done.gcode.is_err() => done.sliced.toolpath_of_lines(),
            _ => edge_engine::read_toolpath(of.gcode()?),
        };
        let name = (materials.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let (triangles, bytes) = put(&path, |out| {
            edge_engine::write_obj(out, &moves, first, &runs, &name)
        })?;
        put(&materials, |out| edge_engine::write_mtl(out, &colours))?;
        Ok(json!({
            "path": shown(&path),
            "materials": shown(&materials),
            "bytes": bytes,
            "triangles": triangles,
        }))
    }
}
