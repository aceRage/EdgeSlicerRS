//! "Color Pattern...": bands of an object by height
//! (HeightPatternDialog.cpp, GUI_ObjectHeightPattern.cpp). The engine makes
//! them ([`edge_engine::expand_pattern`]) as height ranges; the session
//! answers what the dialog shows as it is filled in (`color_pattern`) and
//! how the patterns of the project stand (`color_patterns`). Every change is
//! a `scene_edit`, one step of the undo history.

use std::fmt::Display;

use edge_config::Settings;
use edge_engine::{
    Bed, Expansion, Gap, GapUse, HandEdit, HeightPattern, Model, ModelObject, PatternGrid,
    PatternHealth, PatternProblem, expand_pattern, pattern_changes, pattern_clashes, pattern_edits,
};
use serde_json::{Value, json};

use super::{Session, items::global, lock};
use crate::api::{
    File,
    i18n::{fill, tr},
};

/// The calls answered here.
pub(in crate::api) const JSON: [&str; 2] = ["color_pattern", "color_patterns"];

/// The `scene_edit` operations made here.
pub(in crate::api) const OPS: [&str; 4] = [
    "pattern_set",
    "pattern_remove",
    "pattern_detach",
    "pattern_reset",
];

/// A height as the dialog says it: two places at most.
fn mm(value: f64) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn say(text: String, with: &[&dyn Display]) -> String {
    fill(&text, with)
}

fn problem_text(problem: PatternProblem) -> String {
    match problem {
        PatternProblem::NoSequence => tr("Pick at least one filament for the sequence."),
        PatternProblem::FilamentsStartAtOne => tr("Filament numbers start at 1."),
        PatternProblem::NoFilament(filament, count) => say(
            tr("Filament %1% is not in the project (%2% filaments)."),
            &[&filament, &count],
        ),
        PatternProblem::NoBandHeight => tr("The band height must be above zero."),
        PatternProblem::GapBelowZero => tr("The filament gap cannot be negative."),
        PatternProblem::SequenceGapBelowZero => tr("The sequence gap cannot be negative."),
        PatternProblem::StartBelowZero => tr("The start cannot be negative."),
        PatternProblem::NoGapFilament => tr("Pick the filament the gaps use."),
        PatternProblem::NoSequenceGapFilament => tr("Pick the filament the sequence gap uses."),
        PatternProblem::NoLayerHeight => tr("The layer height must be above zero."),
        PatternProblem::NoHeight => tr("The object has no height."),
        PatternProblem::NothingFits => tr("No band fits inside the object."),
    }
}

/// The pattern the dialog's fields describe, for an object of these layers
/// (`height_pattern_from_input`): what is typed in layers is made
/// millimetres here. What is no number is one that is refused.
fn typed(input: &Value, grid: &PatternGrid) -> Result<HeightPattern, String> {
    let layers = input["layers"].as_bool().unwrap_or(false);
    let number = |key: &str| input[key].as_f64().unwrap_or(-1.0);
    let height = |key: &str| {
        let value = number(key);
        if layers {
            value * grid.layer_height
        } else {
            value
        }
    };
    let gap = |key: &str| -> Result<Gap, String> {
        let uses = input[format!("{key}_uses")].as_i64().unwrap_or(0);
        let uses = GapUse::of(uses).ok_or("a gap cannot use that")?;
        let filament = input[format!("{key}_filament")].as_u64().unwrap_or(0) as usize;
        Ok(Gap {
            height: height(key),
            uses,
            filament: if uses == GapUse::Fixed { filament } else { 0 },
        })
    };
    let start = number("start");
    let to_top = input["to_top"].as_bool().unwrap_or(false);
    let repeat = input["repeat"].as_u64().unwrap_or(0) as usize;
    if !to_top && repeat < 1 {
        return Err(tr("The repeat count must be at least 1."));
    }
    Ok(HeightPattern {
        id: 0,
        start: if layers && start >= 0.0 {
            grid.start_of(start)
        } else {
            start
        },
        band: height("band"),
        gap: gap("gap")?,
        sequence_gap: gap("sequence_gap")?,
        repeat: if to_top { 0 } else { repeat },
        sequence: (input["sequence"].as_array().into_iter().flatten())
            .map(|filament| filament.as_u64().unwrap_or(0) as usize)
            .collect(),
        snap: input["snap"].as_bool().unwrap_or(true),
        made: Vec::new(),
    })
}

/// A pattern as the dialog's fields: in millimetres, as it is kept.
fn fields(pattern: &HeightPattern) -> Value {
    json!({
        "layers": false,
        "start": pattern.start,
        "band": pattern.band,
        "gap": pattern.gap.height,
        "gap_uses": pattern.gap.uses.number(),
        "gap_filament": pattern.gap.filament,
        "sequence_gap": pattern.sequence_gap.height,
        "sequence_gap_uses": pattern.sequence_gap.uses.number(),
        "sequence_gap_filament": pattern.sequence_gap.filament,
        "to_top": pattern.repeat == 0,
        "repeat": if pattern.repeat == 0 { 3 } else { pattern.repeat },
        "sequence": pattern.sequence,
        "snap": pattern.snap,
    })
}

/// What the bands are, in a line (`height_pattern_short_summary`).
fn summary(made: &Expansion, pattern: &HeightPattern) -> String {
    let mut said = match made.bands {
        1 => tr("1 band"),
        bands => say(tr("%1% bands"), &[&bands]),
    };
    let mut add = |text: String| {
        said.push_str(", ");
        said.push_str(&text);
    };
    if made.cut_off {
        add(say(
            tr("last repeat cut off at the object top after filament %1% (of %2% planned bands)"),
            &[&made.last_filament, &made.planned],
        ));
    } else if made.clipped {
        add(tr("last band cut short by the top of the object"));
    }
    if made.dropped > 0 {
        let text = tr("bands too thin for the layers left out: %1%");
        add(say(text, &[&made.dropped]));
    }
    if pattern.repeat > 0 {
        let of = say(
            tr("%1% x %2% filaments"),
            &[&pattern.repeat, &pattern.sequence.len()],
        );
        said = format!("{said} ({of})");
    }
    said
}

fn heights(ranges: &[[f64; 2]], most: usize) -> String {
    let mut said: Vec<String> = (ranges.iter().take(most))
        .map(|[low, high]| format!("{}-{}", mm(*low), mm(*high)))
        .collect();
    if ranges.len() > most {
        said.push("...".into());
    }
    format!("{} {}", said.join(", "), tr("mm"))
}

fn object(model: &Model, id: u64) -> Result<&ModelObject, String> {
    (model.objects().iter())
        .find(|object| object.id() == id)
        .ok_or_else(|| format!("there is no object {id}"))
}

fn name_of(object: &ModelObject) -> String {
    match object.name() {
        "" => tr("Object"),
        name => name.to_owned(),
    }
}

fn pattern_of(object: &ModelObject, id: u64) -> Result<&HeightPattern, String> {
    (object.height_patterns().iter())
        .find(|pattern| u64::from(pattern.id) == id)
        .ok_or_else(|| "the object has no such color pattern".to_owned())
}

/// The filaments of the project, the mixed ones with them
/// (`hpo_filament_count`).
fn all_filaments(model: &Model, loaded: usize) -> usize {
    (loaded + model.mixed().numbered().count()).max(1)
}

/// A pattern's row in the object list, and what is wrong with it
/// (`hpo_row_label`).
fn label(pattern: &HeightPattern, health: &PatternHealth) -> String {
    let mut distinct = pattern.sequence.clone();
    distinct.sort_unstable();
    distinct.dedup();
    let bands = pattern.made.iter().filter(|band| !band.gap).count();
    let mut said = say(
        tr("Color Pattern (filaments: %1%, bands: %2%)"),
        &[&distinct.len(), &bands],
    );
    let mut add = |text: String| {
        said.push_str(" - ");
        said.push_str(&text);
    };
    if health.modified {
        add(tr("modified"));
    }
    for filament in &health.missing {
        add(say(tr("filament %d missing"), &[filament]));
    }
    if health.stale {
        add(tr("layer height changed"));
    }
    said
}

/// What was changed by hand in a pattern, for its dialog.
fn edits_text(object: &ModelObject, pattern: &HeightPattern) -> Option<String> {
    let edits = pattern_edits(&object.layer_ranges(), pattern);
    let said: Vec<String> = (edits.iter())
        .map(|(number, band, edit)| {
            let what = match number {
                Some(number) => say(tr("band %d"), &[number]),
                None => tr("gap"),
            };
            let how = match edit {
                HandEdit::Gone => tr("moved or removed"),
                HandEdit::Filament(now) => {
                    say(tr("filament %d instead of %d"), &[now, &band.filament])
                }
                HandEdit::Settings => tr("other settings"),
            };
            format!("{what} {}-{} ({how})", mm(band.low), mm(band.high))
        })
        .collect();
    (!said.is_empty()).then(|| {
        format!(
            "{}: {}. {}",
            tr("Edited by hand"),
            said.join("; "),
            tr("Apply writes every band again; use Reset in the object list to put back only these.")
        )
    })
}

/// The filament changes the bands add to an object, and what is flushed for
/// them where the project's volumes say.
fn changes_text(
    file: &File,
    object: &ModelObject,
    made: &Expansion,
    top: f64,
    filaments: usize,
    global: &Settings,
) -> String {
    let changes = pattern_changes(&made.made, top, object.filament().unwrap_or(1).max(1));
    if changes.is_empty() {
        return tr("Adds no filament changes.");
    }
    let mut said = match changes.len() {
        1 => tr("Adds about 1 filament change per object"),
        count => say(tr("Adds about %d filament changes per object"), &[&count]),
    };
    let numbers = |settings: &Settings, key: &str| -> Vec<f64> {
        (settings
            .floats(key)
            .ok()
            .flatten()
            .unwrap_or_default()
            .into_iter())
        .map(|number| number.unwrap_or(0.0))
        .collect()
    };
    let volumes = (file.settings.as_ref())
        .map(|own| numbers(own, "flush_volumes_matrix"))
        .unwrap_or_default();
    let densities = numbers(global, "filament_density");
    let multiplier = file.model.flush_multiplier().unwrap_or(1.0);
    let square = filaments * filaments;
    // Unknown as a whole where one change of it is.
    let grams = (volumes.len() >= square && volumes.len().is_multiple_of(square))
        .then(|| {
            (changes.iter())
                .map(|[from, to]| {
                    let volume = volumes.get((from - 1) * filaments + to - 1)?;
                    let density = densities.get(to - 1).filter(|density| **density > 0.0)?;
                    Some(volume * multiplier / 1000.0 * density)
                })
                .sum::<Option<f64>>()
        })
        .flatten();
    if let Some(grams) = grams.filter(|grams| *grams > 0.0) {
        said.push_str(&say(tr(", about %.1f g of purge"), &[&grams]));
    }
    said.push('.');
    said
}

/// The other objects a pattern is to go on, in the call's `objects`.
fn others(args: &Value, first: u64) -> Vec<u64> {
    (args["objects"].as_array().into_iter().flatten())
        .filter_map(Value::as_u64)
        .filter(|id| *id != first)
        .collect()
}

/// Makes one of [`OPS`]: its name in the history, none where nothing
/// changed, and what there is to say of it.
pub(in crate::api) fn apply(
    model: &mut Model,
    bed: Option<&Bed>,
    op: &str,
    args: &Value,
    global: &Settings,
    filaments: usize,
) -> Result<(Option<&'static str>, Option<String>), String> {
    let failed = |error: edge_engine::Failure| error.to_string();
    let first = args["object"].as_u64().ok_or("object was not given")?;
    let filaments = all_filaments(model, filaments);
    let number = args["pattern"].as_u64();
    if op == "pattern_set" {
        let mut skipped = Vec::new();
        for id in std::iter::once(first).chain(others(args, first)) {
            let grid = model.pattern_grid(global, id).map_err(failed)?;
            let mut pattern = typed(&args["input"], &grid)?;
            if id == first
                && let Some(number) = number
            {
                pattern.id = pattern_of(object(model, id)?, number)?.id;
            }
            match expand_pattern(&pattern, &grid, filaments) {
                Ok(made) => {
                    model
                        .set_height_pattern(bed, id, pattern, made.made)
                        .map_err(failed)?;
                }
                Err(problem) if id == first => return Err(problem_text(problem)),
                Err(problem) => skipped.push(format!(
                    "{}: {}",
                    name_of(object(model, id)?),
                    problem_text(problem)
                )),
            }
        }
        let note = (!skipped.is_empty())
            .then(|| format!("{} {}", tr("Not applied to:"), skipped.join("; ")));
        return Ok((Some("Color Pattern"), note));
    }
    let number = number.ok_or("pattern was not given")?;
    let held = pattern_of(object(model, first)?, number)?.clone();
    let name = match op {
        "pattern_remove" => {
            (model.remove_height_pattern(bed, first, held.id, true)).map_err(failed)?;
            "Remove Color Pattern"
        }
        "pattern_detach" => {
            (model.remove_height_pattern(bed, first, held.id, false)).map_err(failed)?;
            "Detach Color Pattern"
        }
        "pattern_reset" => {
            let grid = model.pattern_grid(global, first).map_err(failed)?;
            match reset(object(model, first)?, &held, &grid, filaments) {
                Reset::Nothing => return Ok((None, None)),
                // Only the bands changed by hand.
                Reset::Bands => {
                    (model.reset_height_pattern_bands(bed, first, held.id)).map_err(failed)?;
                    "Reset Color Pattern bands"
                }
                Reset::Whole(Ok(made)) => {
                    (model.set_height_pattern(bed, first, held, made.made)).map_err(failed)?;
                    "Reset Color Pattern"
                }
                Reset::Whole(Err(problem)) => return Err(problem_text(problem)),
            }
        }
        other => return Err(format!("there is no edit named {other}")),
    };
    Ok((Some(name), None))
}

/// What "Reset edited bands" does (`height_pattern_reset`).
enum Reset {
    Nothing,
    Bands,
    Whole(Result<Expansion, PatternProblem>),
}

fn reset(
    object: &ModelObject,
    pattern: &HeightPattern,
    grid: &PatternGrid,
    filaments: usize,
) -> Reset {
    let ranges = object.layer_ranges();
    let health = PatternHealth::of(&ranges, pattern, filaments, grid.layer_height);
    if health.is_well() {
        Reset::Nothing
    } else if health.missing.is_empty() && !health.stale {
        Reset::Bands
    } else {
        Reset::Whole(expand_pattern(pattern, grid, filaments))
    }
}

impl Session {
    pub(in crate::api) fn color_pattern_json(
        &self,
        name: &str,
        args: &Value,
    ) -> Result<Value, String> {
        let (id, file) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            (project.id, project.file.clone())
        };
        let file = file.ok_or("the project has no model")?;
        let (global, loaded) = global(self, id)?;
        let filaments = all_filaments(&file.model, loaded);
        match name {
            "color_pattern" => dialog(&file, args, &global, filaments),
            "color_patterns" => patterns(&file.model, &global, filaments),
            _ => Err(format!("there is no call {name}")),
        }
    }
}

/// What the dialog shows for what is typed in it (`update_preview`); of a
/// pattern the object has, its fields where nothing is typed yet. With
/// `reset`, what there is to ask before that.
fn dialog(file: &File, args: &Value, global: &Settings, filaments: usize) -> Result<Value, String> {
    let model = &file.model;
    let first = args["object"].as_u64().ok_or("object was not given")?;
    let held = object(model, first)?;
    let own = (args["pattern"].as_u64())
        .map(|number| pattern_of(held, number))
        .transpose()?;
    let grid = |id: u64| {
        model
            .pattern_grid(global, id)
            .map_err(|error| error.to_string())
    };
    let layers = grid(first)?;
    let ranges = held.layer_ranges();
    if args["reset"] == json!(true) {
        let own = own.ok_or("pattern was not given")?;
        let (mut problem, mut ask) = (None, None);
        match reset(held, own, &layers, filaments) {
            Reset::Whole(Err(why)) => {
                let edit = tr("Use Edit to pick filaments the project has.");
                problem = Some(format!("{} {edit}", problem_text(why)));
            }
            Reset::Whole(Ok(made)) => {
                let clashes = pattern_clashes(&ranges, &made.made, Some(own));
                ask = (!clashes.is_empty()).then(|| {
                    let text = tr(
                        "Resetting the pattern overlaps height ranges that were added by hand. Replace them?",
                    );
                    format!("{text}\n{}", heights(&clashes, 6))
                });
            }
            _ => {}
        }
        return Ok(json!({ "problem": problem, "ask": ask }));
    }
    let input = match (args.get("input"), own) {
        (Some(input), _) if input.is_object() => input.clone(),
        (_, Some(own)) => fields(own),
        _ => return Err("input was not given".into()),
    };
    let top = layers.top();
    let mut answer = json!({
        "name": name_of(held),
        "filaments": filaments,
        "layer_height": layers.layer_height,
        "top": top,
        "input": input,
        "edits": own.and_then(|own| edits_text(held, own)),
        "problem": null, "summary": null, "made": [], "clipped": false,
        "notes": [], "clash": null, "changes": null, "ask": null,
    });
    let made = typed(&input, &layers).and_then(|pattern| {
        let made = expand_pattern(&pattern, &layers, filaments).map_err(problem_text)?;
        Ok((pattern, made))
    });
    let (pattern, made) = match made {
        Ok(made) => made,
        Err(problem) => {
            answer["problem"] = json!(problem);
            return Ok(answer);
        }
    };
    let mut notes = Vec::new();
    if let Some(band) = made.made.first()
        && pattern.snap
        && (band.low - pattern.start).abs() > 0.005
    {
        notes.push(say(
            tr("The start snaps from %s to %s mm to fall on a layer boundary."),
            &[&mm(pattern.start), &mm(band.low)],
        ));
    }
    // The others it goes on: each by its own height, and what it would
    // replace there is asked before it is applied.
    let mut asked = Vec::new();
    let mut differ = false;
    let first_height = layers.height;
    for id in others(args, first) {
        let other = object(model, id)?;
        let layers = grid(id)?;
        differ |= (layers.height - first_height).abs() > 0.05;
        let Ok(made) = expand_pattern(&typed(&input, &layers)?, &layers, filaments) else {
            continue;
        };
        let clashes = pattern_clashes(&other.layer_ranges(), &made.made, None);
        if !clashes.is_empty() {
            asked.push(format!("{}: {}", name_of(other), heights(&clashes, 6)));
        }
    }
    if differ {
        notes.push(tr("The objects are not all the same height: each gets the pattern worked out from its own bottom, so the bands will not line up."));
    }
    let clashes = pattern_clashes(&ranges, &made.made, own);
    answer["summary"] = json!(summary(&made, &pattern));
    answer["clipped"] = json!(made.clipped);
    answer["notes"] = json!(notes);
    answer["changes"] = json!(changes_text(file, held, &made, top, filaments, global));
    answer["clash"] = json!((!clashes.is_empty()).then(|| {
        let text = tr("Overlaps existing height ranges: %1%.");
        let replaced = tr("Applying replaces them.");
        format!("{} {replaced}", say(text, &[&heights(&clashes, 4)]))
    }));
    answer["ask"] = json!((!asked.is_empty()).then(|| {
        let text =
            tr("The pattern overlaps height ranges these objects already have. Replace them?");
        format!("{text}\n{}", asked.join("\n"))
    }));
    answer["made"] = json!(bands(&made.made));
    Ok(answer)
}

fn bands(made: &[edge_engine::Band]) -> Vec<Value> {
    (made.iter())
        .map(|band| {
            json!({ "low": band.low, "high": band.high, "filament": band.filament, "gap": band.gap })
        })
        .collect()
}

/// The patterns of the project's objects as the object list shows them, and
/// what of them no longer fits the project
/// (`check_height_patterns_after_load`).
fn patterns(model: &Model, global: &Settings, filaments: usize) -> Result<Value, String> {
    let mut objects = Vec::new();
    let mut lines = Vec::new();
    let mut stale = Vec::new();
    for held in model.objects() {
        if held.height_patterns().is_empty() {
            continue;
        }
        let ranges = held.layer_ranges();
        let grid = (model.pattern_grid(global, held.id())).map_err(|error| error.to_string())?;
        let mut rows = Vec::new();
        for pattern in held.height_patterns() {
            let health = PatternHealth::of(&ranges, pattern, filaments, grid.layer_height);
            let mut line = |text: String| lines.push(format!("{}: {text}", name_of(held)));
            if health.stale {
                line(tr(
                    "made for another layer height; the bands would print with the old one",
                ));
                stale.push(json!({ "object": held.id(), "pattern": pattern.id }));
            }
            for filament in &health.missing {
                line(say(
                    tr("uses filament %d, but the project has %d"),
                    &[filament, &filaments],
                ));
            }
            rows.push(json!({
                "id": pattern.id,
                "label": label(pattern, &health),
                "well": health.is_well(),
                "made": bands(&pattern.made),
            }));
        }
        objects.push(json!({ "id": held.id(), "patterns": rows }));
    }
    let said = (!lines.is_empty()).then(|| {
        let what = if stale.is_empty() {
            tr("Open the pattern's row in the object list and use Edit to pick other filaments.")
        } else {
            tr("Reset the patterns to the current layer height? A pattern that uses a missing filament cannot be reset and stays as it is.")
        };
        let head = tr("Some color patterns in this project no longer match it:");
        format!("{head}\n{}\n\n{what}", lines.join("\n"))
    });
    Ok(json!({ "objects": objects, "unfit": said, "stale": stale }))
}

#[cfg(test)]
mod tests;
