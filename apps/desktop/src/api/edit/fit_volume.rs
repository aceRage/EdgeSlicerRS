//! "Scale to build volume" (ScaleToVolumeDialog.cpp, Plater.cpp
//! `scale_selection_to_fit_print_volume`): what its window shows, what it
//! was last asked for, and the scaling.

use edge_engine::{BedEdge, BuildVolume, FitVolume, GAP_MOST, Model};
use serde_json::{Value, json};

use super::super::{Session, height_of, i18n::tr, lock, scene::Stage};
use super::ids;

/// The fields kept, under the reference's keys in its `scale_to_volume`
/// section: "mode", "edge_gap", "top_gap", "auto_center".
fn kept_as(fit: &FitVolume) -> [(&'static str, String); 4] {
    [
        (
            "mode",
            if fit.uniform { "uniform" } else { "nonuniform" }.into(),
        ),
        ("edge_gap", format!("{:.2}", fit.edge)),
        ("top_gap", format!("{:.2}", fit.top)),
        ("auto_center", fit.centre.to_string()),
    ]
}

/// With those of the window's `values` that are given.
fn with(mut fit: FitVolume, values: &Value) -> Result<FitVolume, String> {
    if let Some(on) = values.get("uniform").and_then(Value::as_bool) {
        fit.uniform = on;
    }
    if let Some(on) = values.get("centre").and_then(Value::as_bool) {
        fit.centre = on;
    }
    for (key, held) in [("edge", &mut fit.edge), ("top", &mut fit.top)] {
        if let Some(value) = values.get(key) {
            *held = value
                .as_f64()
                .filter(|number| number.is_finite())
                .ok_or_else(|| tr("Invalid numeric."))?
                .clamp(0.0, GAP_MOST);
        }
    }
    Ok(fit)
}

/// What the printer chosen can print in; an error where that is nothing a
/// selection is scaled into (`can_scale_to_print_volume`).
fn volume(stage: &Stage) -> Result<BuildVolume, String> {
    let printer = stage.printer.as_deref().ok_or("no printer is chosen")?;
    let bed = stage.bed().ok_or("the printer's bed has no size")?;
    let height = height_of(printer).unwrap_or(0.0);
    BuildVolume::of(bed, BedEdge::in_settings(printer).as_ref(), height)
        .ok_or_else(|| "this printer's bed is neither a box nor round".into())
}

/// The op `scale_to_volume`: `copies` scaled by `fit`. Whether anything
/// changed.
pub(super) fn apply(
    model: &mut Model,
    stage: &Stage,
    args: &Value,
    fit: &FitVolume,
) -> Result<bool, String> {
    model
        .scale_to_volume(&ids(args, "copies")?, &volume(stage)?, stage.plate, fit)
        .map_err(|error| error.to_string())
}

impl Session {
    /// What was last asked for, with the call's own `values` over it.
    pub(super) fn volume_fit(&self, args: &Value) -> Result<FitVolume, String> {
        let first = FitVolume::default();
        let kept = {
            let state = lock(&self.state);
            let kept = &state.store.data.scale_to_volume;
            let gap = |key: &str, first: f64| {
                (kept.get(key).and_then(|text| text.parse::<f64>().ok()))
                    .filter(|gap| gap.is_finite())
                    .map_or(first, |gap| gap.clamp(0.0, GAP_MOST))
            };
            FitVolume {
                uniform: kept.get("mode").is_none_or(|mode| mode != "nonuniform"),
                edge: gap("edge_gap", first.edge),
                top: gap("top_gap", first.top),
                centre: (kept.get("auto_center"))
                    .map_or(first.centre, |on| matches!(on.as_str(), "true" | "1")),
            }
        };
        with(kept, args.get("values").unwrap_or(&Value::Null))
    }

    pub(super) fn volume_fit_keep(&self, fit: &FitVolume) -> Result<(), String> {
        lock(&self.state).store.change(|data| {
            for (key, value) in kept_as(fit) {
                data.scale_to_volume.insert(key.to_owned(), value);
            }
        })
    }

    /// `scale_to_volume`: the window for `copies`: `{ values, warning,
    /// fits }`, with `values` those given or last used. `fits` is false
    /// where the gaps leave no room.
    pub(super) fn scale_to_volume(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let volume = volume(&stage)?;
        let fit = self.volume_fit(args)?;
        let copies = ids(args, "copies")?;
        let bed = stage.bed();
        let model = stage.file.as_ref().map(|file| &file.model);
        // `Selection::is_axis_aligned`: each axis of a copy along one of
        // the bed's.
        let turned = copies.iter().any(|copy| {
            let Some((at, _)) = model.and_then(|model| model.in_scene(bed.as_ref(), *copy)) else {
                return false;
            };
            at.rows[..3].iter().any(|row| {
                let most = row.iter().fold(0.0_f64, |most, part| most.max(part.abs()));
                row.iter().filter(|part| part.abs() > most * 1e-4).count() != 1
            })
        });
        let eaten = volume.is_eaten_by(&fit);
        let warning = if eaten {
            Some(tr("The gaps leave no room to scale into. Reduce them."))
        } else if fit.uniform {
            None
        } else if turned {
            Some(tr(
                "The selection is rotated; non-uniform scaling will shear it. Uniform keeps its shape.",
            ))
        } else if volume.is_round() {
            Some(tr(
                "This bed is round, so non-uniform scaling fills the largest square that fits inside it.",
            ))
        } else {
            None
        };
        Ok(json!({
            "values": { "uniform": fit.uniform, "edge": fit.edge, "top": fit.top, "centre": fit.centre },
            "warning": warning,
            "fits": !eaten,
        }))
    }
}
