//! STEP files: what they are cut into triangles by, asked for before one is
//! opened (StepMeshDialog.cpp; Plater.cpp l.16384 for a file opened or
//! imported, GUI_ObjectList.cpp l.2412 for one loaded as a part), and kept
//! for the next (AppConfig.cpp l.721).
//!
//! The reference puts both deflections back to their defaults at every
//! start: AppConfig.cpp l.724 asks for `angle_defletion` in a section named
//! `linear_defletion`, which there is none of. Here they stay as kept.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use edge_engine::{Fineness, Opened, StepFile, is_step, step_opened};
use serde_json::{Value, json};

use super::{Session, i18n::tr, lock, needed, prefs};

/// The calls answered here.
pub(super) const JSON: [&str; 4] = ["step_look", "step_count", "step_done", "step_keep"];

/// Whether the deflections are asked for (Preferences.cpp l.2795).
pub(super) const ASKS: &str = "enable_step_mesh_setting";
const LINEAR: &str = "linear_defletion";
const ANGULAR: &str = "angle_defletion";
const SPLIT: &str = "is_split_compound";
/// Whether the notice about names that are not UTF-8 is off.
const QUIET_NAMES: &str = "step_not_utf8_no_warn";

/// What the dialog takes, ends included (`validate_number_range`).
const LINEAR_RANGE: (f64, f64) = (0.001, 0.1);
const ANGULAR_RANGE: (f64, f64) = (0.01, 1.0);

/// The file the dialog is about, read once, and the count under way.
#[derive(Default)]
pub(super) struct Held {
    file: Option<(PathBuf, Stamp, Arc<StepFile>)>,
    counting: Option<Arc<AtomicBool>>,
}

/// When a file was last written, and how long it is: whether it is still
/// the one that was read.
type Stamp = (Option<SystemTime>, u64);

fn stamp(path: &Path) -> Stamp {
    std::fs::metadata(path).map_or((None, 0), |data| (data.modified().ok(), data.len()))
}

/// How a file is cut.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Cutting {
    fine: Fineness,
    split: bool,
}

/// The two deflections as given, when they are in range.
fn fineness(args: &Value) -> Result<Fineness, String> {
    let within = |name: &str, (low, high): (f64, f64), wrong: &str| {
        (args.get(name).and_then(Value::as_f64))
            .filter(|value| (low..=high).contains(value))
            .ok_or_else(|| wrong.to_owned())
    };
    Ok(Fineness {
        linear: within(
            "linear",
            LINEAR_RANGE,
            "Please input a valid value (0.001 < linear deflection < 0.1)",
        )?,
        angular: within(
            "angular",
            ANGULAR_RANGE,
            "Please input a valid value (0.01 < angle deflection < 1.0)",
        )?,
    })
}

/// What of a STEP file does not fit together, or of a project is not
/// printed, for the person to know: it is opened all the same. Nothing for a
/// file that is all right.
pub(super) fn notice(path: &Path, notes: &[String]) -> Option<Value> {
    (!notes.is_empty()).then(|| {
        json!({
            "title": match is_step(path) {
                true => tr("This file does not fit together everywhere"),
                false => tr("Not everything in this file is printed"),
            },
            "text": notes.join("\n"),
        })
    })
}

impl Session {
    /// What a file is cut by when nobody is asked.
    fn step_kept(&self) -> Cutting {
        let state = lock(&self.state);
        let kept = &state.store.data.prefs;
        let number = |key: &str, (low, high): (f64, f64), default: f64| {
            (kept.get(key).and_then(|text| text.parse::<f64>().ok()))
                .filter(|value| (low..=high).contains(value))
                .unwrap_or(default)
        };
        let own = Fineness::default();
        Cutting {
            fine: Fineness {
                linear: number(LINEAR, LINEAR_RANGE, own.linear),
                angular: number(ANGULAR, ANGULAR_RANGE, own.angular),
            },
            split: prefs::on(kept, SPLIT),
        }
    }

    /// The file as read before, or read now, with the session free to
    /// answer other calls.
    fn step_file(&self, path: &Path) -> Result<Arc<StepFile>, String> {
        let now = stamp(path);
        if let Some((held, then, file)) = &lock(&self.step).file
            && held == path
            && *then == now
        {
            return Ok(file.clone());
        }
        let file = StepFile::open(path).map_err(|error| format!("{}: {error}", path.display()))?;
        let file = Arc::new(file);
        lock(&self.step).file = Some((path.to_owned(), now, file.clone()));
        Ok(file)
    }

    /// Calls off the count under way.
    fn step_stop(&self) {
        if let Some(stop) = lock(&self.step).counting.take() {
            stop.store(true, Ordering::Relaxed);
        }
    }

    /// Opens a model file: a STEP file cut as `args` say (`step`, with
    /// `linear`, `angular` and `split`), or else as is kept; any other as
    /// ever.
    pub(super) fn open_model(&self, path: &Path, args: &Value) -> Result<Opened, String> {
        if !is_step(path) {
            return edge_engine::open(path, None).map_err(|error| error.to_string());
        }
        let cutting = match args.get("step").filter(|step| !step.is_null()) {
            Some(step) => Cutting {
                fine: fineness(step)?,
                split: step.get("split").and_then(Value::as_bool) == Some(true),
            },
            None => self.step_kept(),
        };
        self.step_stop();
        let file = self.step_file(path)?;
        let never = AtomicBool::new(false);
        let opened = step_opened(path, &file, cutting.fine, cutting.split, &never)
            .map_err(|error| error.to_string());
        // It is a model now, and the shapes are not needed any more.
        lock(&self.step).file = None;
        opened
    }

    pub(super) fn step_json(&self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            // What to ask before a file is opened: nothing for one that is no
            // STEP file.
            "step_look" => {
                let path = Path::new(needed(args, "path")?);
                if !is_step(path) {
                    return Ok(Value::Null);
                }
                let file = self.step_file(path)?;
                let kept = self.step_kept();
                let state = lock(&self.state);
                let prefs = &state.store.data.prefs;
                Ok(json!({
                    "ask": prefs::on(prefs, ASKS),
                    "linear": kept.fine.linear,
                    "angular": kept.fine.angular,
                    "split": kept.split,
                    "garbled": file.names_not_utf8() && !prefs::on(prefs, QUIET_NAMES),
                }))
            }
            // How many triangles it comes to; one count at a time.
            "step_count" => {
                let path = Path::new(needed(args, "path")?);
                let fine = fineness(args)?;
                let stop = Arc::new(AtomicBool::new(false));
                if let Some(before) = lock(&self.step).counting.replace(stop.clone()) {
                    before.store(true, Ordering::Relaxed);
                }
                let count = self
                    .step_file(path)?
                    .count(fine, &stop)
                    .map_err(|error| error.to_string())?;
                Ok(json!({ "count": count }))
            }
            // The dialog was called off: the file is let go.
            "step_done" => {
                self.step_stop();
                lock(&self.step).file = None;
                Ok(Value::Null)
            }
            // "OK": what was chosen is kept, and with "Don't show again" (or
            // "Remember my choice.") what is not asked any more.
            "step_keep" => {
                let mut kept = Vec::new();
                if args.get("linear").is_some() {
                    let fine = fineness(args)?;
                    let split = args.get("split").and_then(Value::as_bool) == Some(true);
                    kept.push((LINEAR, format!("{:.3}", fine.linear)));
                    kept.push((ANGULAR, format!("{:.2}", fine.angular)));
                    kept.push((SPLIT, split.to_string()));
                }
                let on = |name: &str| args.get(name).and_then(Value::as_bool) == Some(true);
                if on("quiet") {
                    kept.push((ASKS, "false".into()));
                }
                if on("quiet_names") {
                    kept.push((QUIET_NAMES, "true".into()));
                }
                lock(&self.state).store.change(|data| {
                    for (key, value) in kept {
                        data.prefs.insert(key.to_owned(), value);
                    }
                })?;
                Ok(Value::Null)
            }
            other => Err(format!("there is no call named {other}")),
        }
    }
}

#[cfg(test)]
mod tests;
