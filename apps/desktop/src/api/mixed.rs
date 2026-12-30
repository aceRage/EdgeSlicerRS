//! The project's mixed filaments, as the sidebar's "Mixed Filaments" edits
//! them (MixedFilamentDialog.cpp "Add Mix", "Edit Mix"): two loaded ones in a
//! ratio ("Ratio"), any of them in an order given by hand ("Cycle"), or from
//! one at the bottom to another at the top ("Gradient"). Each edit is a
//! `filament_edit`, one step of the history like those of the loaded ones.
//!
//! What a row holds beside these (a curve, weights) is kept as it is. Of a mix
//! of three or more by weight the dialog has the method, the bias and the limit
//! of its thinner layers; a row it has no page for (a gradient of several
//! colours, a picture) is listed, chosen and deleted, not changed.
//!
//! **Differs** from the reference: `mixed_filament_component_bias_enabled`,
//! without which no bias is used, is on none of its pages. Here the dialog that
//! holds the bias has it too, set in the same step of the history.

use edge_config::Settings;
use edge_config::mixed::{Curve, Mixed, Row, Turns, Way, most_bias};
use edge_engine::Model;
use serde_json::{Value, json};

use super::i18n::tr;
use super::{needed, whole};

/// Whether the bias of mixes is used: a setting of the process.
pub(super) const BIAS: &str = "mixed_filament_component_bias_enabled";

fn on(settled: Option<&Settings>, key: &str) -> bool {
    (settled.and_then(|settled| settled.text(key))).is_some_and(|text| text.trim() == "1")
}

/// What the settings a slice reads say of the bias of mixes.
#[derive(Default)]
pub(super) struct Bias {
    asked: bool,
    /// Layers are split in turns, which leaves the surface where it is.
    split: bool,
    /// How wide each nozzle is, mm.
    widths: Vec<f64>,
}

impl Bias {
    pub(super) fn of(settled: Option<&Settings>) -> Self {
        let widths = settled.and_then(|settled| settled.floats("nozzle_diameter").ok().flatten());
        Self {
            asked: on(settled, BIAS),
            split: on(settled, "dithering_local_z_mode"),
            widths: widths.unwrap_or_default().into_iter().flatten().collect(),
        }
    }

    pub(super) fn is_used(&self) -> bool {
        self.asked && !self.split
    }

    /// The nozzle a row's first filament prints from: a mix on nozzles of two
    /// sizes is not sliced with a bias.
    fn width(&self, row: &Row) -> f64 {
        let own = self.widths.get(row.a.saturating_sub(1));
        own.or(self.widths.first()).copied().unwrap_or(0.4)
    }

    /// The shares a pair looks like where its bias shifts them, percent.
    fn apparent(&self, row: &Row) -> Option<(i32, i32)> {
        let width = self.width(row);
        let shifts = self.is_used() && row.is_seen_by_shares() && row.bias_within(width) != 0.0;
        shifts.then(|| row.apparent(width))
    }

    /// The colour of a mixed filament.
    fn colour(
        &self,
        mixed: &Mixed,
        number: usize,
        loaded: &[String],
        walls: usize,
    ) -> Option<String> {
        match mixed.row(number) {
            Some(row) if self.is_used() => {
                mixed.colour_with_bias(number, loaded, walls, self.width(row))
            }
            _ => mixed.colour(number, loaded, walls),
        }
    }
}

/// Whether any mix of a model has a bias, and so may look other than its
/// shares ([`listed_with`], [`colours_with`]).
pub(super) fn any_bias(model: &Model) -> bool {
    model.mixed().numbered().any(|(_, row)| row.bias() != 0.0)
}

/// The mixed filaments of a model for the page, in the order of their numbers.
pub(super) fn listed(model: &Model) -> Vec<Value> {
    listed_with(model, &Bias::default())
}

pub(super) fn listed_with(model: &Model, bias: &Bias) -> Vec<Value> {
    let mixed = model.mixed();
    let colours = colours_with(model, bias);
    (mixed.numbered())
        .map(|(number, row)| {
            let mut said = json!({
                "number": number,
                "colour": colours.get(number - 1),
                "made": mixed.made_of(number),
                "way": way(row),
                "a": row.a,
                "b": row.b,
                "mix": row.mix_b,
                "method": method(row.way),
                "in_order": row.in_order,
                // To the thousandth, as the dialog has it.
                "bias": (f64::from(row.bias()) * 1e3).round() / 1e3,
                // At most so many thinner layers before its turns begin again.
                "limit": row.most_split,
            });
            if let Some((first, second)) = bias.apparent(row) {
                said["apparent"] = json!([first, second]);
            }
            if !row.pattern.is_empty() {
                said["pattern"] = json!(typed(row));
            }
            if row.takes_several() && !row.weights.is_empty() {
                said["weights"] = json!(row.weights);
            }
            if row.gradient {
                // The share of the first at the bottom and at the top, percent.
                said["from"] = json!((row.start * 100.0).round());
                said["to"] = json!((row.end * 100.0).round());
                said["each_part"] = json!(row.each_part);
            }
            said
        })
        .collect()
}

/// The colour of every number a filament has: the loaded ones', then the mixed
/// ones' as they look laid in turns.
pub(super) fn colours(model: &Model) -> Vec<String> {
    colours_with(model, &Bias::default())
}

pub(super) fn colours_with(model: &Model, bias: &Bias) -> Vec<String> {
    let mixed = model.mixed();
    let mut colours = model.filament_colours();
    colours.truncate(model.filament_count());
    let loaded = colours.clone();
    let walls = walls(model);
    colours.extend((mixed.numbered()).map(|(number, _)| {
        (bias.colour(&mixed, number, &loaded, walls)).unwrap_or_else(|| "#26A69A".to_owned())
    }));
    colours
}

/// Which page of the dialog a row belongs to; none for one it has no page for.
fn way(row: &Row) -> Option<&'static str> {
    if row.turns == Turns::Picture || !row.stops.is_empty() {
        None
    } else if !row.pattern.is_empty() {
        Some("cycle")
    } else if row.takes_several() {
        Some("several")
    } else if row.gradient {
        Some("gradient")
    } else {
        Some("ratio")
    }
}

/// A row's pattern with the numbers of filaments: in the row itself `1` and `2`
/// are its pair, whatever filaments those are.
fn typed(row: &Row) -> String {
    let mut plain = row.clone();
    for token in plain.pattern.iter_mut().flatten() {
        match token.as_str() {
            "1" => *token = row.a.to_string(),
            "2" => *token = row.b.to_string(),
            _ => {}
        }
    }
    plain.pattern_text()
}

/// The rows after an edit, and what it is called in the history. `settled` is
/// what a slice would read now, for the filaments' materials.
pub(super) fn edited(
    model: &Model,
    op: &str,
    args: &Value,
    settled: Option<&Settings>,
) -> Result<(Vec<Row>, &'static str), String> {
    let mixed = model.mixed();
    let mut rows = mixed.rows().to_vec();
    let place = |rows: &[Row]| -> Result<usize, String> {
        let number = whole(args, "filament")? as usize;
        let id = (mixed.row(number))
            .ok_or_else(|| format!("there is no mixed filament {number}"))?
            .id;
        (rows.iter().position(|row| row.id == id))
            .ok_or_else(|| format!("there is no mixed filament {number}"))
    };
    let done = match op {
        "mix_delete" => {
            let at = place(&rows)?;
            rows.remove(at);
            return Ok((rows, "Delete mixed filament"));
        }
        "mix_change" => {
            let at = place(&rows)?;
            if way(&rows[at]).is_none() {
                return Err(tr("This mix cannot be changed here."));
            }
            set(&mut rows[at], args, &Bias::of(settled))?;
            check(&rows[at], model, settled)?;
            "Edit Mix"
        }
        _ => {
            let mut row = Row::pair(1, 2, 50);
            set(&mut row, args, &Bias::of(settled))?;
            check(&row, model, settled)?;
            rows.push(row);
            "Add Mix"
        }
    };
    Ok((rows, done))
}

/// Sets what the dialog holds on a row.
fn set(row: &mut Row, args: &Value, bias: &Bias) -> Result<(), String> {
    let part = |key: &str| Ok::<_, String>((whole(args, key)?.min(100)) as i32);
    let way = needed(args, "way")?;
    set_method(row, args)?;
    // A row the reference made by itself is one made by hand from here on, as
    // when it is edited there.
    row.custom = true;
    if way == "several" {
        if self::way(row) != Some("several") {
            return Err(tr("This mix cannot be changed here."));
        }
        if let Some(limit) = args.get("limit").and_then(Value::as_u64) {
            row.most_split = match limit {
                0 => 0,
                limit => limit.clamp(2, 999) as _,
            };
        }
        return set_bias(row, args, bias);
    }
    if way == "cycle" {
        if row.pattern.is_empty() {
            // Its pair is another from here on, and the dialog has no bias
            // for a pattern, as in the reference.
            (row.inset_a, row.inset_b) = (0.0, 0.0);
        }
        let mut read = Row::pair(1, 2, 50);
        if !read.set_pattern(needed(args, "pattern")?) {
            return Err(tr(
                "Unrecognized pattern format. Please check the pattern syntax.",
            ));
        }
        (row.a, row.b) = (1, 2);
        (row.pattern, row.mix_b) = (read.pattern, read.mix_b);
        row.gradient = false;
        return Ok(());
    }
    row.a = whole(args, "a")? as usize;
    row.b = whole(args, "b")? as usize;
    row.pattern.clear();
    row.gradient = way == "gradient";
    if row.gradient {
        let (start, end) = (part("from")? as f32 / 100.0, part("to")? as f32 / 100.0);
        if (start, end) != (row.start, row.end) {
            // A curve drawn for other ends is not one for these.
            row.curve = Curve::default();
        }
        (row.start, row.end) = (start, end);
        if let Some(asked) = args.get("each_part").and_then(Value::as_bool) {
            row.each_part = asked;
        }
        row.mix_b = 50;
    } else {
        row.mix_b = part("mix")?;
    }
    set_bias(row, args, bias)
}

/// Takes the bias, where it is said: no more than the pair's nozzles allow.
fn set_bias(row: &mut Row, args: &Value, bias: &Bias) -> Result<(), String> {
    if let Some(asked) = args.get("bias").and_then(Value::as_f64) {
        row.set_bias(asked as f32, bias.width(row));
    }
    Ok(())
}

/// How a mix lays its layers, as the page says it (`MixedSublayerMethod`).
fn method(way: Way) -> &'static str {
    match way {
        Way::AsSet => "auto",
        Way::Whole => "whole",
        Way::Split => "split",
        Way::Shared => "shared",
    }
}

/// Takes the method and the order of the thinner layers, where they are said.
fn set_method(row: &mut Row, args: &Value) -> Result<(), String> {
    if let Some(asked) = args.get("method").and_then(Value::as_str) {
        let ways = [Way::AsSet, Way::Whole, Way::Split, Way::Shared];
        row.way = (ways.into_iter())
            .find(|way| method(*way) == asked)
            .ok_or_else(|| format!("there is no method {asked}"))?;
    }
    if let Some(asked) = args.get("in_order").and_then(Value::as_bool) {
        row.in_order = asked;
    }
    Ok(())
}

/// How `row` is laid with the process as it is set (MixedSublayerUi.cpp
/// `effective_method`): never "auto".
fn laid(model: &Model, row: &Row, settled: Option<&Settings>) -> &'static str {
    let on = |key: &str| on(settled, key);
    let number = model.filament_count() + 1;
    let alone: Mixed = model.mixed().with_rows(vec![row.clone()]);
    let way = alone.way(
        number,
        on("enable_mixed_color_sublayer"),
        on("dithering_local_z_mode"),
    );
    match way {
        _ if !row.splits() => "whole",
        Way::Shared if !row.gradient && alone.shares(number, None).len() < 2 => "whole",
        way => method(way),
    }
}

/// That a row can be laid with the project's filaments.
fn check(row: &Row, model: &Model, settled: Option<&Settings>) -> Result<(), String> {
    let count = model.filament_count();
    let made = row.made_of(count);
    if row.pattern.is_empty() && row.a == row.b || made.len() < 2 {
        return Err(tr("A mix needs two different filaments."));
    }
    if !row.fits(count) {
        return Err(tr(
            "Unrecognized pattern format. Please check the pattern syntax.",
        ));
    }
    if settled.is_some_and(|settled| edge_engine::filament_kinds(settled, &made).len() > 1) {
        return Err(tr(
            "Different filament types cannot be mixed. Please correct the settings.",
        ));
    }
    Ok(())
}

/// The colour a mix would have (`Session::mix_preview`).
pub(super) fn preview(model: &Model, args: &Value, settled: Option<&Settings>) -> Value {
    let mut bias = Bias::of(settled);
    if let Some(asked) = args.get("bias_on").and_then(Value::as_bool) {
        bias.asked = asked;
    }
    // Of a mix by weight the dialog says only what it changes.
    let mixed = model.mixed();
    let held = (args.get("filament").and_then(Value::as_u64))
        .and_then(|number| mixed.row(number as usize))
        .filter(|row| args["way"] == "several" && way(row) == Some("several"));
    let mut row = held.cloned().unwrap_or_else(|| Row::pair(1, 2, 50));
    if let Err(error) = set(&mut row, args, &bias).and_then(|()| check(&row, model, settled)) {
        return json!({ "error": error });
    }
    let ends = row.gradient.then(|| {
        [row.start, row.end].map(|share| {
            let of_b = ((1.0 - share) * 100.0).round() as i32;
            colour_of(model, Row::pair(row.a, row.b, of_b), &Bias::default())
        })
    });
    let auto = Row {
        way: Way::AsSet,
        ..row.clone()
    };
    json!({
        "auto": laid(model, &auto, settled),
        "laid": laid(model, &row, settled),
        "splits": row.splits(),
        // A part in a gradient laid as Ratio is split without being asked for.
        "whole_parts": row.gradient && laid(model, &row, settled) == "shared"
            || (settled.and_then(|settled| settled.text("dithering_local_z_whole_objects")))
                .is_some_and(|text| text.trim() == "1"),
        "ends": ends,
        "bias": {
            "asked": bias.asked,
            "most": (f64::from(most_bias(bias.width(&row))) * 1e3).round() / 1e3,
            // Splitting layers in turns leaves the surface where it is.
            "split": bias.split,
            // The filament that is moved in; with no bias, the one that a
            // positive one would move, as in the reference.
            "of": if row.bias() < 0.0 { row.a } else { row.b },
            "apparent": bias.apparent(&row).map(|(first, second)| [first, second]),
        },
        "colour": colour_of(model, row, &bias),
    })
}

/// The colour a row would have among the model's mixed filaments.
fn colour_of(model: &Model, row: Row, bias: &Bias) -> Option<String> {
    let count = model.filament_count();
    let alone: Mixed = model.mixed().with_rows(vec![row]);
    bias.colour(&alone, count + 1, &model.filament_colours(), walls(model))
}

/// How many walls a pattern with an order for each is seen over.
fn walls(model: &Model) -> usize {
    (model.underlying())
        .and_then(|own| own.text("wall_loops")?.trim().parse().ok())
        .unwrap_or(2)
}
