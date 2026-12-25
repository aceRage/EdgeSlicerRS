//! The project's mixed filaments, as the sidebar's "Mixed Filaments" edits
//! them (MixedFilamentDialog.cpp "Add Mix", "Edit Mix"): two loaded ones in a
//! ratio ("Ratio"), any of them in an order given by hand ("Cycle"), or from
//! one at the bottom to another at the top ("Gradient"). Each edit is a
//! `filament_edit`, one step of the history like those of the loaded ones.
//!
//! What a row holds beside these (split layers, bias, a curve) is kept as it
//! is. A row this dialog has no page for (a gradient of several colours, a mix
//! of three by weight, a picture) is listed, chosen and deleted, not changed.

use edge_config::Settings;
use edge_config::mixed::{Curve, Mixed, Row, Turns, Way};
use edge_engine::Model;
use serde_json::{Value, json};

use super::i18n::tr;
use super::{needed, whole};

/// The mixed filaments of a model for the page, in the order of their numbers.
pub(super) fn listed(model: &Model) -> Vec<Value> {
    let mixed = model.mixed();
    let colours = colours(model);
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
            });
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
    let mixed = model.mixed();
    let mut colours = model.filament_colours();
    colours.truncate(model.filament_count());
    let loaded = colours.clone();
    let walls = walls(model);
    colours.extend((mixed.numbered()).map(|(number, _)| {
        (mixed.colour(number, &loaded, walls)).unwrap_or_else(|| "#26A69A".to_owned())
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
        None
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
            set(&mut rows[at], args)?;
            check(&rows[at], model, settled)?;
            "Edit Mix"
        }
        _ => {
            let mut row = Row::pair(1, 2, 50);
            set(&mut row, args)?;
            check(&row, model, settled)?;
            rows.push(row);
            "Add Mix"
        }
    };
    Ok((rows, done))
}

/// Sets what the dialog holds on a row.
fn set(row: &mut Row, args: &Value) -> Result<(), String> {
    let part = |key: &str| Ok::<_, String>((whole(args, key)?.min(100)) as i32);
    let way = needed(args, "way")?;
    set_method(row, args)?;
    // A row the reference made by itself is one made by hand from here on, as
    // when it is edited there.
    row.custom = true;
    if way == "cycle" {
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
    let on = |key: &str| {
        (settled.and_then(|settled| settled.text(key))).is_some_and(|text| text.trim() == "1")
    };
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
    let mut row = Row::pair(1, 2, 50);
    if let Err(error) = set(&mut row, args).and_then(|()| check(&row, model, settled)) {
        return json!({ "error": error });
    }
    let ends = row.gradient.then(|| {
        [row.start, row.end].map(|share| {
            let of_b = ((1.0 - share) * 100.0).round() as i32;
            colour_of(model, Row::pair(row.a, row.b, of_b))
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
        "colour": colour_of(model, row),
        "ends": ends,
    })
}

/// The colour a row would have among the model's mixed filaments.
fn colour_of(model: &Model, row: Row) -> Option<String> {
    let count = model.filament_count();
    let alone: Mixed = model.mixed().with_rows(vec![row]);
    alone.colour(count + 1, &model.filament_colours(), walls(model))
}

/// How many walls a pattern with an order for each is seen over.
fn walls(model: &Model) -> usize {
    (model.underlying())
        .and_then(|own| own.text("wall_loops")?.trim().parse().ok())
        .unwrap_or(2)
}
