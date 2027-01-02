//! A G-code file opened to be looked at (Plater.cpp `load_gcode`), and a
//! sliced file (`.gcode.3mf`) that holds no objects, only what was sliced of
//! each plate (Plater.cpp `load_files`, `m_exported_file`): a project with
//! nothing to slice, whose Preview is drawn from the file.
//!
//! The settings a file was sliced with stand in for the project's own: its
//! bed, its filaments and their colours, and what they cost, from the file
//! alone.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use edge_config::Settings;
use edge_engine::{Feature, Model, MoveKind, Toolpath};
use edge_gcode::{FilamentUse, Summary};
use serde_json::{Value, json};

use super::scene::Paths;
use super::{File, MAX_OPEN, Session, State, costs, i18n, lock, scene, shown};

/// The most a G-code file may hold.
const MOST_BYTES: u64 = 2 << 30;

/// One plate's G-code, as a file holds it.
pub(super) struct Printed {
    pub text: Vec<u8>,
    /// What it was sliced with; empty where the file does not say.
    pub settings: Settings,
    pub paths: Arc<Paths>,
    /// What `summary` answers, but for the plate's number.
    summary: Value,
}

impl Printed {
    /// Nothing for a file that lays no line.
    fn of(path: &Path, text: Vec<u8>, settings: Option<&Settings>) -> Option<Self> {
        let own = edge_engine::settings_in(&text);
        let settings = own.or_else(|| settings.cloned()).unwrap_or_default();
        let made = edge_engine::read_toolpath(&text);
        if !(made.moves.iter()).any(|step| step.kind == MoveKind::Extrude) {
            return None;
        }
        let pace = edge_engine::pace(&text, &made, &settings);
        let seconds = pace.as_ref().map(|pace| pace.seconds);
        let summary = summary(path, &text, &made, &settings, seconds);
        let paths = Arc::new(scene::paths_from(
            "gcode",
            made,
            pace,
            Some(&text),
            &settings,
        ));
        Some(Self {
            text,
            settings,
            paths,
            summary,
        })
    }

    pub fn summary(&self, plate: Option<u32>) -> Value {
        let mut summary = self.summary.clone();
        summary["plate"] = json!(plate);
        summary
    }
}

/// Whether a file is opened for its G-code (utils.cpp `is_gcode_file`).
pub(super) fn is_gcode(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("gcode"))
}

/// What the lines of a file take of each filament.
fn used(made: &Toolpath, settings: &Settings) -> Vec<FilamentUse> {
    let diameters = settings.floats("filament_diameter").ok().flatten();
    let mut used: Vec<FilamentUse> = Vec::new();
    for ((filament, feature), length) in &made.fed.lines {
        let slot = usize::from(*filament).saturating_sub(1);
        let diameter = (diameters.as_ref())
            .and_then(|all| all.get(slot).or(all.first()).copied().flatten())
            .unwrap_or(1.75);
        let mm3 = length * std::f64::consts::PI * diameter * diameter / 4.0;
        if used.len() <= slot {
            used.resize(slot + 1, FilamentUse::default());
        }
        used[slot].total += mm3;
        match feature {
            Feature::Support | Feature::SupportInterface | Feature::SupportTransition => {
                used[slot].support += mm3;
            }
            Feature::PrimeTower => used[slot].tower += mm3,
            _ => {}
        }
    }
    used
}

/// What `summary` says of a slice, of a file: as much of it as the file
/// tells.
fn summary(
    path: &Path,
    text: &[u8],
    made: &Toolpath,
    settings: &Settings,
    seconds: Option<f64>,
) -> Value {
    let lines = || (made.moves.iter()).filter(|step| step.kind == MoveKind::Extrude);
    let range = |of: fn(&edge_engine::Move) -> f32| {
        lines()
            .filter(|step| step.feature != Feature::Custom)
            .map(|step| (f64::from(of(step)) * 1e3).round() / 1e3)
            .fold(None, |range: Option<[f64; 2]>, value| {
                let [least, most] = range.unwrap_or([value, value]);
                Some([least.min(value), most.max(value)])
            })
    };
    let filaments: BTreeSet<usize> = lines().map(|step| usize::from(step.filament)).collect();
    let features: BTreeSet<Feature> = lines().map(|step| step.feature).collect();
    let count = |kind: MoveKind| made.moves.iter().filter(|step| step.kind == kind).count();
    let travel: f64 = (made.moves.windows(2))
        .filter(|pair| pair[1].kind == MoveKind::Travel)
        .map(|pair| {
            (0..3)
                .map(|axis| f64::from(pair[1].to[axis] - pair[0].to[axis]).powi(2))
                .sum::<f64>()
                .sqrt()
        })
        .sum();
    let filaments_used = used(made, settings);
    let density = |slot: usize| {
        let all = settings.floats("filament_density").ok().flatten()?;
        all.get(slot).or(all.first()).copied().flatten()
    };
    let grams: Option<f64> = (filaments_used.iter().enumerate())
        .filter(|(_, used)| used.total > 0.0)
        .map(|(slot, used)| Some(used.total * 1e-3 * density(slot)?))
        .sum();
    let sums = Summary {
        seconds: seconds.unwrap_or(0.0),
        filaments: filaments_used,
        ..Summary::default()
    };
    let height = |at: usize| made.layers.get(at).map(|layer| f64::from(layer.height));
    let name =
        |name: Option<&std::ffi::OsStr>| name.map(|name| name.to_string_lossy().into_owned());
    let mut remarks: Vec<String> = Vec::new();
    if settings.is_empty() {
        remarks.push(
            "The file does not say which settings it was sliced with: what it takes and costs is \
             not worked out."
                .to_owned(),
        );
    }
    json!({
        "file": true,
        "widths": range(|step| step.width),
        "heights": range(|step| step.height),
        "model": name(path.file_name()),
        "stem": name(path.file_stem()),
        "layers": made.layers.len(),
        "layer_height": height(1).or(height(0)),
        "first_layer_height": height(0),
        "bed": Value::Null,
        "printer_ready": true,
        "view": Value::Null,
        "filaments": filaments,
        "filament_numbers": filaments,
        "colours": settings.texts("filament_colour"),
        "roles": features.iter().map(|feature| feature.name()).collect::<Vec<_>>(),
        "problems": [],
        "remarks": remarks,
        "gaps": [],
        "gcode": {
            "bytes": text.len(),
            "filament_m": made.fed.lines.values().sum::<f64>() / 1e3,
            "grams": grams,
            "travel_m": travel / 1e3,
            "minutes": seconds.map(|seconds| seconds / 60.0),
            "timed": seconds.map(|_| "acceleration"),
            "retractions": count(MoveKind::Retract),
            "tool_changes": count(MoveKind::ToolChange),
            "slowed_layers": 0,
            "costs": costs::of_plate(&sums, settings, |slot| slot, None),
        },
        "ms": Value::Null,
    })
}

impl Session {
    /// Opens a `.gcode` file as a project of its own, to be looked at.
    pub(super) fn gcode_open(&self, path: &Path) -> Result<Value, String> {
        if let Some(answer) = place(&mut lock(&self.state), path) {
            return Ok(answer);
        }
        let named = |what: &str| what.replace("%1%", &shown(path));
        let about = std::fs::metadata(path)
            .map_err(|_| named(&i18n::tr("The selected file:\n%1%\ndoes not exist.")))?;
        if about.len() > MOST_BYTES {
            return Err(format!("{}: the file is too large", shown(path)));
        }
        let text = std::fs::read(path).map_err(|e| format!("{}: {e}", shown(path)))?;
        let printed = Printed::of(path, text, None).ok_or_else(|| {
            named(&i18n::tr(
                "The selected file:\n%1%\ndoes not contain valid G-code.",
            ))
        })?;
        let model = if printed.settings.is_empty() {
            Model::new()
        } else {
            Model::of_settings(printed.settings.clone())
        };
        self.gcode_place(path, model, BTreeMap::from([(0, Arc::new(printed))]))
    }

    /// `config_from_gcode { project?, path }`: the settings a G-code file
    /// was sliced with become the project's own (MainFrame.cpp
    /// `import_config_from_gcode`). Its objects stay. A step that can be
    /// taken back, which the reference's is not.
    pub(super) fn config_from_gcode(&self, args: &Value) -> Result<Value, String> {
        let path = Path::new(super::needed(args, "path")?);
        let about = std::fs::metadata(path).map_err(|e| format!("{}: {e}", shown(path)))?;
        if about.len() > MOST_BYTES {
            return Err(format!("{}: the file is too large", shown(path)));
        }
        let text = std::fs::read(path).map_err(|e| format!("{}: {e}", shown(path)))?;
        let (settings, left_out) = edge_engine::settings_block(&text).ok_or_else(|| {
            format!(
                "{}: the file does not say which settings it was sliced with",
                shown(path)
            )
        })?;
        drop(text);
        let stage = self.stage_of(args)?;
        let bed = stage.bed();
        let mut state = lock(&self.state);
        let at = state.target(args)?;
        let project = &mut state.projects[at];
        if project.preview_only() {
            return Err("a G-code file is only looked at: open a project first".into());
        }
        let mut model = (project.file.as_ref()).map_or_else(Model::new, |file| file.model.clone());
        model.take_settings(bed.as_ref(), settings);
        let file = Arc::new(File {
            path: (project.file.as_ref()).and_then(|file| file.path.clone()),
            ..File::of(model)
        });
        let choices = super::Choices {
            from_presets: false,
            bed_type: None,
            over: BTreeMap::new(),
            filament_over: Vec::new(),
            printer_over: BTreeMap::new(),
            flushing: super::flushing::Multiplier::Own,
            nozzles: super::nozzles::Nozzles::default(),
            ..project.choices.clone()
        };
        let choices = std::mem::replace(&mut project.choices, choices);
        let was = project.file.replace(file);
        project.taken = super::printers::taken::Taken::default();
        project.dropped.clear();
        project.replaced = None;
        project.put_back = None;
        project.own_code = None;
        super::edit::push_settings(project, "Import Config from G-code", was, choices);
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let removed = (left_out > 0).then(|| {
            i18n::fill(
                &i18n::tr("Post-processing scripts and similar settings from \"%1%\" were removed. Your own settings are used instead."),
                &[&name],
            )
        });
        Ok(state.listing_with(json!({
            "title": i18n::tr("Import result"),
            "said": i18n::tr("Settings imported from the G-code file as modified presets."),
            "removed": removed,
        })))
    }

    /// The G-code of a project file that holds no objects; nothing for any
    /// other.
    pub(super) fn gcode_within(
        &self,
        path: &Path,
        model: &Model,
    ) -> Result<BTreeMap<u32, Arc<Printed>>, String> {
        if !model.objects().is_empty() {
            return Ok(BTreeMap::new());
        }
        let settings = model.settings().map(|settings| &**settings);
        Ok((edge_engine::plate_gcodes(path)
            .unwrap_or_default()
            .into_iter())
        .filter_map(|(plate, text)| Some((plate, Arc::new(Printed::of(path, text, settings)?))))
        .collect())
    }

    /// Puts what was read in a project, shown at once.
    pub(super) fn gcode_place(
        &self,
        path: &Path,
        model: Model,
        printed: BTreeMap<u32, Arc<Printed>>,
    ) -> Result<Value, String> {
        let file = Arc::new(File {
            path: Some(path.to_owned()),
            ..File::of(model)
        });
        let mut state = lock(&self.state);
        if let Some(answer) = place(&mut state, path) {
            return Ok(answer);
        }
        let shown = state.active_index();
        let at = if state.projects[shown].blank() {
            shown
        } else {
            state.add(String::new())
        };
        let project = &mut state.projects[at];
        project.load(file);
        project.printed = printed;
        // On the first plate the file holds something of.
        if project.plate.is_some() {
            project.plate = project.printed.keys().next().copied();
        }
        project.tab = "preview";
        let id = project.id;
        Ok(state.listing_with(json!({ "id": id, "preview_only": true })))
    }
}

/// The project a file is open in already, shown; or that no more fit.
fn place(state: &mut State, path: &Path) -> Option<Value> {
    if let Some(id) = state.holding(path) {
        state.active = id;
        return Some(state.listing_with(json!({ "id": id, "already": true })));
    }
    let blank = state.projects[state.active_index()].blank();
    (!blank && state.projects.len() >= MAX_OPEN)
        .then(|| state.listing_with(json!({ "full": true })))
}

#[cfg(test)]
mod tests;
