//! "Align" and "Distribute" of the Move tool (GLGizmoAlignment.cpp
//! `align_objects`, `distribute_objects`; edge_engine align.rs).

use edge_engine::{AlignTo, Model, Side};
use serde_json::Value;

use super::super::{
    height_of,
    i18n::{fill, tr},
    measure::LIFTED,
    needed,
    scene::Stage,
    whole,
};
use super::{Outcome, ids};

/// The ops made here.
pub(super) const OPS: [&str; 2] = ["align", "distribute"];

fn side(word: &str) -> Result<Side, String> {
    match word {
        "low" => Ok(Side::Low),
        "middle" => Ok(Side::Middle),
        "high" => Ok(Side::High),
        other => Err(format!("a side cannot be {other}")),
    }
}

/// `{ op: "align", copies, parts, axis, side, origin, to, item }`: `parts`
/// of one copy, else the copies; `side` and `origin` "low", "middle" or
/// "high", without `origin` the same place as the side; `to` "plate" (the
/// one shown), "object", "selected" or "item", the one of them that stays.
/// `{ op: "distribute", copies, parts, axis }`.
pub(super) fn apply(model: &mut Model, stage: &Stage, args: &Value) -> Result<Outcome, String> {
    let copies = ids(args, "copies")?;
    let parts = match args.get("parts") {
        Some(_) => ids(args, "parts")?,
        None => Vec::new(),
    };
    let axis = usize::try_from(whole(args, "axis")?).map_err(|error| error.to_string())?;
    let bed = stage.bed();
    let (done, name) = if needed(args, "op")? == "distribute" {
        let done = model.distribute(bed.as_ref(), &copies, &parts, axis);
        (done, "Distribute")
    } else {
        let (to, name) = match needed(args, "to")? {
            "plate" => {
                let to = AlignTo::Plate {
                    plate: stage.plate.unwrap_or(1),
                    height: (stage.printer.as_deref())
                        .and_then(height_of)
                        .unwrap_or(0.0),
                };
                (to, "Align to plate")
            }
            "object" => (AlignTo::Object, "Align to object"),
            "selected" => (AlignTo::Selection, "Align selected"),
            "item" => (AlignTo::Item(whole(args, "item")?), "Align selected"),
            other => return Err(format!("nothing is aligned to {other}")),
        };
        let origin = match args.get("origin") {
            Some(_) => Some(side(needed(args, "origin")?)?),
            None => None,
        };
        let button = side(needed(args, "side")?)?;
        let done = model.align(bed.as_ref(), &copies, &parts, axis, button, origin, to);
        (done, name)
    };
    let done = done.map_err(|error| error.to_string())?;
    // `turn_off_auto_drop_after_lift`.
    let mut said: Vec<String> = (model.objects().iter())
        .filter(|object| done.lifted.contains(&object.id()))
        .map(|object| fill(&tr(LIFTED), &[&object.name(), &tr("the alignment")]))
        .collect();
    // Once for objects of one name.
    said.dedup();
    Ok(Outcome {
        name: name.into(),
        unchanged: !done.moved,
        note: (!said.is_empty()).then(|| said.join("\n")),
        ..Outcome::default()
    })
}
