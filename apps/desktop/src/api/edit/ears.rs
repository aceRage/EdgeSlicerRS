//! "Brim Ears" (GLGizmoBrimEars.cpp): the ears of a copy's object for the
//! tool to show, and the edits it makes. Each edit is one step of the
//! history, under the reference's names.

use edge_engine::{BrimEar, EAR_RADIUS, Model};
use serde_json::{Value, json};

use super::super::{Session, lock, settings::overrides, whole};

/// The calls answered here.
pub(in crate::api) const JSON: [&str; 1] = ["brim_ears"];

/// The steps "brim_ears" may be named by.
const STEPS: [&str; 4] = [
    "Add brim ear",
    "Delete brim ear",
    "Change brim ear radius",
    "Move brim ear",
];

/// `ears` of an edit: a list of [x, y, radius].
pub(super) fn ears_of(args: &Value) -> Result<Vec<BrimEar>, String> {
    let ears = args.get("ears").and_then(Value::as_array);
    let one = |ear: &Value| -> Option<BrimEar> {
        let numbers: Vec<f64> = (ear.as_array()?.iter())
            .map(Value::as_f64)
            .collect::<Option<_>>()?;
        let [x, y, radius] = <[f64; 3]>::try_from(numbers).ok()?;
        Some(BrimEar { at: [x, y], radius })
    };
    (ears.ok_or("ears was not given")?.iter())
        .map(|ear| one(ear).ok_or_else(|| "an ear is not three numbers".into()))
        .collect()
}

/// What an edit of the ears is called in the history.
pub(super) fn step_of(args: &Value) -> Result<&'static str, String> {
    let name = args.get("name").and_then(Value::as_str);
    (STEPS.iter().find(|step| Some(**step) == name).copied())
        .ok_or_else(|| "name is not a step of the brim ears".into())
}

/// "Auto-generate points" on a copy: how many it found.
pub(super) fn auto(
    model: &mut Model,
    bed: Option<&edge_engine::Bed>,
    args: &Value,
) -> Result<usize, String> {
    let number = |key: &str, least: f64, most: f64| -> Result<f64, String> {
        (args.get(key).and_then(Value::as_f64))
            .filter(|value| (least..=most).contains(value))
            .ok_or_else(|| format!("{key} is not a number from {least} to {most}"))
    };
    let corners = [
        number("max_angle", 0.0, 180.0)?,
        number("detection", 0.0, 100.0)?,
    ];
    let radius = number("radius", EAR_RADIUS[0], EAR_RADIUS[1])?;
    model
        .auto_brim_ears(bed, whole(args, "copy")?, corners, radius)
        .map_err(|e| e.to_string())
}

impl Session {
    pub(in crate::api) fn ears_json(&self, _name: &str, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let copy = whole(args, "copy")?;
        let bed = stage.bed();
        let file = stage
            .file
            .ok_or("the project is empty: it has no objects")?;
        let found = file
            .model
            .brim_ears(bed.as_ref(), copy)
            .map_err(|e| e.to_string())?;
        let object = (file.model.objects().iter())
            .find(|object| object.copies().iter().any(|one| one.id() == copy))
            .ok_or_else(|| format!("there is no copy {copy}"))?;

        // The brim the object is given, and how large a new ear is: eight
        // first layer lines (`get_brim_default_radius`).
        let choices = {
            let state = lock(&self.state);
            state.projects[state.target(args)?].choices.clone()
        };
        let (choices, basis) = self.fitted(stage.id, choices, Some(&file))?;
        let over = edge_engine::Overrides {
            profiles: None,
            ..overrides(&choices, &basis)
        };
        let settled = edge_engine::settled(&basis.chosen, &over, basis.project.as_deref())
            .map_err(|e| e.to_string())?;
        let own = object.settings();
        let setting = |key: &str| -> Option<String> {
            (own.iter()
                .find(|(set, _)| set == key)
                .map(|(_, value)| value.clone()))
            .or_else(|| settled.text(key).map(str::to_owned))
        };
        let nozzle = (settled.floats("nozzle_diameter").ok().flatten())
            .and_then(|sizes| *sizes.first()?)
            .unwrap_or(0.4);
        let line = settled.text("initial_layer_line_width").unwrap_or_default();
        let line = match line.trim().strip_suffix('%') {
            Some(share) => share
                .trim()
                .parse::<f64>()
                .map(|share| share / 100.0 * nozzle),
            None => line.trim().parse(),
        };
        // 0 is a width worked out from the nozzle.
        let line = line.ok().filter(|width| *width > 0.0).unwrap_or(nozzle);
        Ok(json!({
            "project": stage.id,
            "copy": copy,
            "object": object.id(),
            "ears": found.ears.iter().map(|ear| json!([ear.at[0], ear.at[1], ear.radius])).collect::<Vec<_>>(),
            "apart": found.apart,
            "longest": found.longest,
            "radius": (line * 8.0).clamp(EAR_RADIUS[0], EAR_RADIUS[1]),
            "painted": setting("brim_type").as_deref() == Some("painted"),
        }))
    }
}
