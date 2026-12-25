//! "Fill bed with copies" (FillBedDialog.cpp, Plater.cpp
//! `fill_bed_with_instances`): what its window shows, what it was last
//! filled with, and the fill.

use edge_config::Settings;
use edge_engine::{ArrangeOptions, Bed, FILL_CAP, FillLayout, FillOptions, Model};
use serde_json::{Value, json};

use super::super::{
    Session,
    i18n::{fill, tr},
    lock, text, whole,
};

/// The most a gap or a margin can be (`MARGIN_MAX`), in mm.
const MOST: f64 = 50.0;

/// The window's fields: their names here, and the reference's keys for
/// them in its settings.
const KEYS: [(&str, &str); 7] = [
    ("gap", "min_gap"),
    ("rotate", "allow_rotation"),
    ("grid", "layout"),
    ("ignore_clearance", "ignore_support_clearance"),
    ("edge", "edge_margin"),
    ("keep_front", "front_margin_enabled"),
    ("front", "front_margin"),
];

/// The fields as the window has them: `front` holds its number while the
/// front edge is not kept clear by itself.
#[derive(Clone, Copy)]
struct Fields {
    fill: FillOptions,
    keep_front: bool,
    front: f64,
}

impl Fields {
    /// Where nothing was filled before.
    fn first(
        model: &Model,
        global: &Settings,
        options: &ArrangeOptions,
        copy: u64,
        shown: Option<u32>,
    ) -> Result<Self, String> {
        let (fill, front) = model
            .fill_defaults(global, options, copy, shown)
            .map_err(|e| e.to_string())?;
        Ok(Self {
            fill,
            keep_front: false,
            front,
        })
    }

    /// With those of `values` that are given, by name.
    fn with(mut self, values: &Value) -> Result<Self, String> {
        let number = |key: &str, held: &mut f64| match values.get(key) {
            None | Some(Value::Null) => Ok(()),
            Some(value) => {
                *held = value
                    .as_f64()
                    .filter(|number| number.is_finite())
                    .ok_or_else(|| tr("Invalid numeric."))?;
                Ok::<_, String>(())
            }
        };
        let switch = |key: &str, held: &mut bool| {
            if let Some(on) = values.get(key).and_then(Value::as_bool) {
                *held = on;
            }
        };
        number("gap", &mut self.fill.gap)?;
        number("edge", &mut self.fill.edge)?;
        number("front", &mut self.front)?;
        switch("rotate", &mut self.fill.rotate);
        switch("ignore_clearance", &mut self.fill.ignore_clearance);
        switch("keep_front", &mut self.keep_front);
        let mut grid = self.fill.layout == FillLayout::Grid;
        switch("grid", &mut grid);
        self.fill.layout = if grid {
            FillLayout::Grid
        } else {
            FillLayout::Compact
        };
        for held in [&mut self.fill.gap, &mut self.fill.edge, &mut self.front] {
            *held = held.clamp(0.0, MOST);
        }
        self.fill.front = self.keep_front.then_some(self.front);
        Ok(self)
    }

    fn json(&self) -> Value {
        json!({
            "gap": self.fill.gap,
            "rotate": self.fill.rotate,
            "grid": self.fill.layout == FillLayout::Grid,
            "ignore_clearance": self.fill.ignore_clearance,
            "edge": self.fill.edge,
            "keep_front": self.keep_front,
            "front": self.front,
        })
    }
}

/// Whether an object may be filled with (`can_increase_instances`): not one
/// a cut made, and none of its copies set not to print.
fn refusal(model: &Model, copy: u64) -> Option<String> {
    let object = (model.objects().iter())
        .find(|object| object.copies().iter().any(|held| held.id() == copy))?;
    if object.is_cut() {
        return Some(tr("An object made by a cut cannot fill the plate."));
    }
    (!object.copies().iter().all(|held| held.printable()))
        .then(|| tr("An object that is not printable cannot fill the plate."))
}

/// The op `fill_bed`: `copy`'s plate filled by `values`. Answers the new
/// copies.
pub(super) fn apply(
    model: &mut Model,
    bed: Option<&Bed>,
    shown: Option<u32>,
    args: &Value,
    global: &Settings,
    options: &ArrangeOptions,
    kept: &Value,
) -> Result<Vec<u64>, String> {
    let copy = whole(args, "copy")?;
    if let Some(why) = refusal(model, copy) {
        return Err(why);
    }
    let bed = bed.ok_or("no printer is chosen")?;
    let fields = Fields::first(model, global, options, copy, shown)?
        .with(kept)?
        .with(args.get("values").unwrap_or(&Value::Null))?;
    model
        .fill_bed(bed, global, options, &fields.fill, copy, shown)
        .map_err(|e| e.to_string())
}

impl Session {
    /// What was last filled with, as the window's fields.
    pub(super) fn fill_kept(&self) -> Value {
        let state = lock(&self.state);
        let kept = &state.store.data.fill_bed;
        let values = KEYS.iter().filter_map(|(name, key)| {
            let text = kept.get(*key)?;
            let value = match (*name, text.as_str()) {
                ("grid", layout) => json!(layout == "grid"),
                (_, "true" | "1") => json!(true),
                (_, "false") => json!(false),
                (_, number) => json!(number.parse::<f64>().ok()?),
            };
            Some(((*name).to_owned(), value))
        });
        Value::Object(values.collect())
    }

    /// Keeps the fields filled with, as the reference keeps them.
    pub(super) fn fill_keep(&self, args: &Value) -> Result<(), String> {
        let Some(values) = args.get("values").and_then(Value::as_object) else {
            return Ok(());
        };
        let mut state = lock(&self.state);
        state.store.change(|data| {
            for (name, key) in KEYS {
                let Some(value) = values.get(name) else {
                    continue;
                };
                let text = match (name, value) {
                    ("grid", value) if value == &json!(true) => "grid".to_owned(),
                    ("grid", _) => "compact".to_owned(),
                    (_, Value::Number(number)) => {
                        format!("{:.2}", number.as_f64().unwrap_or(0.0).clamp(0.0, MOST))
                    }
                    (_, value) => value.to_string(),
                };
                data.fill_bed.insert(key.to_owned(), text);
            }
        })
    }

    /// `fill_bed`: the window for `copy`: its fields (those of `values`
    /// where given, else what was last filled with, else the first ones),
    /// how many copies that comes to, and what there is to warn of
    /// (`update_estimate`).
    pub(super) fn fill_bed(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let file = stage.file.as_ref().ok_or("the project has no model")?;
        let bed = stage.bed().ok_or("no printer is chosen")?;
        let copy = whole(args, "copy")?;
        if let Some(why) = refusal(&file.model, copy) {
            return Err(why);
        }
        let (options, global) = self.arrange_choice(stage.id)?;
        let fields = Fields::first(&file.model, &global, &options, copy, stage.plate)?
            .with(&self.fill_kept())?
            .with(args.get("values").unwrap_or(&Value::Null))?;
        let plan = file
            .model
            .fill_plan(&bed, &global, &options, &fields.fill, copy, stage.plate)
            .map_err(|e| e.to_string())?;
        let count = plan.copies.to_string();
        let copies = if plan.exact {
            fill(&tr("Copies: %d"), &[&count])
        } else {
            fill(&tr("Estimated copies: %d"), &[&count])
        };
        let mut warnings = Vec::new();
        let floor = if fields.fill.ignore_clearance {
            0.0
        } else {
            plan.clearance
        };
        if plan.by_object {
            warnings.push(tr("Printing by object: the gap will be raised to the extruder clearance where it is smaller."));
        } else if fields.fill.gap < floor {
            // What raises it is the room for supports alone; the C++ names
            // the brim here where that is the wider, which it does not keep.
            warnings.push(fill(
                &tr("The template's support clearance is %.1f mm, so the gap used will be at least that much. Tick \"Ignore support clearance\" to pack at the gap above."),
                &[&format!("{floor:.1}")],
            ));
        }
        if plan.grid_instead {
            warnings.push(fill(
                &tr("Grid layout will be used above %d copies."),
                &[&FILL_CAP.to_string()],
            ));
        }
        let name = (file.model.objects().iter())
            .find(|object| object.copies().iter().any(|held| held.id() == copy))
            .map(|object| object.name().to_owned());
        Ok(json!({
            "name": text(args, "name").map(str::to_owned).or(name),
            "values": fields.json(),
            "copies": copies,
            "warnings": warnings,
        }))
    }
}
