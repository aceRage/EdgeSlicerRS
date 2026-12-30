//! Height ranges and variable layer heights (HeightRangeTools.cpp).

use std::sync::Arc;

use serde_json::{Value, json};

use super::{Stand, index, label, list};
use crate::mcp::{
    Fail, Mcp, Reply,
    catalogue::{Entry, Guard},
    jobs::Job,
};

const MIDDLE: &str = "Different here: a profile of two pairs gets a third half way, so that the project file keeps it.";

pub const TOOLS: &[Entry] = &[
    Entry {
        name: "add_height_range",
        guard: Guard::Change,
        run: add,
        here: "",
    },
    Entry {
        name: "move_height_range",
        guard: Guard::Change,
        run: relocate,
        here: "",
    },
    Entry {
        name: "delete_height_ranges",
        guard: Guard::Change,
        run: delete,
        here: "",
    },
    Entry {
        name: "get_layer_height_profile",
        guard: Guard::Look,
        run: profile,
        here: "",
    },
    Entry {
        name: "set_layer_height_profile",
        guard: Guard::Change,
        run: set_profile,
        here: MIDDLE,
    },
];

/// Two heights of a range are one within this (mm).
const NEAR: f64 = 1e-3;
/// The most pairs a profile has.
const PAIRS: usize = 20_000;

fn number(args: &Value, key: &str) -> Option<f64> {
    args[key].as_f64()
}

/// The object asked for: its index, its number and its layers.
fn layers(mcp: &Mcp, args: &Value) -> Result<(usize, Value, Value), Fail> {
    let stand = Stand::of(mcp)?;
    let at = index(args, "object").unwrap_or(0);
    let object = stand.object(at)?.clone();
    let layers = mcp.ask("layer_profile", json!({ "object": object["id"] }))?;
    Ok((at, object, layers))
}

/// The ranges as an answer lists them.
pub(super) fn ranges(mcp: &Mcp, object: &Value) -> Result<Vec<Value>, Fail> {
    (0..list(object, "ranges").len())
        .map(|at| {
            let range = &object["ranges"][at];
            let own = mcp.ask(
                "item_settings",
                json!({ "object": object["id"], "range": at }),
            )?;
            let mut keys: Vec<String> = own["set"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(key, _)| key.clone())
                .collect();
            for always in ["extruder", "layer_height"] {
                if !keys.iter().any(|key| key == always) {
                    keys.push(always.into());
                }
            }
            keys.sort();
            Ok(json!({ "min_z": range["min_z"], "max_z": range["max_z"], "overrides": keys }))
        })
        .collect()
}

/// The place of the range between these heights among the object's.
pub(super) fn found(object: &Value, at: usize, min: f64, max: f64) -> Result<usize, Fail> {
    (list(object, "ranges").iter())
        .position(|range| {
            let near = |key: &str, z: f64| {
                range[key]
                    .as_f64()
                    .is_some_and(|held| (held - z).abs() < NEAR)
            };
            near("min_z", min) && near("max_z", max)
        })
        .ok_or_else(|| {
            let text = format!("Object {at} has no height range from {min} to {max} mm");
            Fail::new("no_such_range", text)
        })
}

fn within(min: f64, max: f64, height: f64) -> Result<(), Fail> {
    if max <= min || min < 0.0 {
        return Err(Fail::new(
            "invalid_argument",
            "max_z must be above min_z, and min_z not below 0",
        ));
    }
    if max > height + NEAR {
        let text = format!("The range ends above the object (max_z {max} > height {height} mm)");
        return Err(Fail::new("above_object", text).with(json!({ "object_height": height })));
    }
    Ok(())
}

fn free(object: &Value, own: Option<usize>, min: f64, max: f64) -> Result<(), Fail> {
    let over = list(object, "ranges")
        .iter()
        .enumerate()
        .any(|(at, range)| {
            let z = |key: &str| range[key].as_f64().unwrap_or(0.0);
            Some(at) != own && min < z("max_z") - NEAR && max > z("min_z") + NEAR
        });
    match over {
        true => Err(Fail::new(
            "overlaps",
            "The range overlaps another height range",
        )),
        false => Ok(()),
    }
}

/// How the ranges are after an edit.
fn after(mcp: &Mcp, at: usize, answer: &Value, height: &Value) -> Result<Reply, Fail> {
    let object = &answer["scene"]["objects"][at];
    Ok(json!({
        "object": at,
        "name": object["name"],
        "object_height": height,
        "height_ranges": ranges(mcp, object)?,
        "undo_label": label(answer),
    })
    .into())
}

fn add(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    let (at, object, layers) = layers(mcp, args)?;
    let height = layers["height"].as_f64().unwrap_or(0.0);
    let min = number(args, "min_z").unwrap_or(0.0);
    let max = number(args, "max_z").unwrap_or(height);
    within(min, max, height)?;
    free(&object, None, min, max)?;
    let answer =
        mcp.edit(json!({ "op": "range_add", "object": object["id"], "min_z": min, "max_z": max }))?;
    after(mcp, at, &answer, &layers["height"])
}

fn relocate(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    let (at, object, layers) = layers(mcp, args)?;
    let (min, max) = (
        number(args, "min_z").unwrap_or(0.0),
        number(args, "max_z").unwrap_or(0.0),
    );
    let range = found(&object, at, min, max)?;
    let to = (number(args, "new_min_z"), number(args, "new_max_z"));
    if to == (None, None) {
        return Err(Fail::new(
            "invalid_argument",
            "Give new_min_z, new_max_z or both",
        ));
    }
    let (low, high) = (to.0.unwrap_or(min), to.1.unwrap_or(max));
    within(low, high, layers["height"].as_f64().unwrap_or(0.0))?;
    free(&object, Some(range), low, high)?;
    let answer = mcp.edit(json!({
        "op": "range_set", "object": object["id"], "range": range, "min_z": low, "max_z": high,
    }))?;
    after(mcp, at, &answer, &layers["height"])
}

fn delete(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    let (at, object, layers) = layers(mcp, args)?;
    let bounds = (number(args, "min_z"), number(args, "max_z"));
    let gone: Vec<usize> = match (args["all"] == true, bounds) {
        (true, (None, None)) => (0..list(&object, "ranges").len())
            .filter(|range| object["ranges"][range]["pattern"] != true)
            .collect(),
        (false, (Some(min), Some(max))) => vec![found(&object, at, min, max)?],
        _ => {
            let text = "Give min_z and max_z of one range, or all: true alone";
            return Err(Fail::new("invalid_argument", text));
        }
    };
    let mut answer = None;
    // The highest first, so that the others keep their places.
    for range in gone.into_iter().rev() {
        answer = Some(
            mcp.edit(json!({ "op": "range_delete", "object": object["id"], "range": range }))?,
        );
    }
    match answer {
        Some(answer) => after(mcp, at, &answer, &layers["height"]),
        None => Err(Fail::new(
            "no_such_range",
            format!("Object {at} has no height range to delete"),
        )),
    }
}

/// A profile's numbers as pairs, and what holds beside them.
fn told(at: usize, object: &Value, layers: &Value) -> Value {
    let flat = list(layers, "profile");
    let own = layers["own_profile"] == true;
    let pairs: Vec<&[Value]> = if own {
        flat.chunks(2).collect()
    } else {
        Vec::new()
    };
    let ranged = !list(object, "ranges").is_empty();
    let mut told = json!({
        "object": at,
        "name": object["name"],
        "object_height": layers["height"],
        "has_custom_layering": own || ranged,
        "pair_count": pairs.len(),
        "profile": pairs,
        "layer_count": layers["layers"].as_array().map(Vec::len),
    });
    if own && ranged {
        told["height_ranges_layer_height_ignored"] = json!(true);
    }
    told
}

fn profile(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    let (at, object, layers) = layers(mcp, args)?;
    Ok(told(at, &object, &layers).into())
}

/// Why a profile is none (`check_layer_profile`), by its rule's name.
fn broken(
    pairs: &[[f64; 2]],
    height: f64,
    least: f64,
    most: f64,
) -> Option<(&'static str, String)> {
    if pairs.len() == 1 || pairs.len() > PAIRS {
        return Some((
            "pair_count",
            format!("A profile has 2 to {PAIRS} [z, height] pairs"),
        ));
    }
    let (Some(first), Some(last)) = (pairs.first(), pairs.last()) else {
        return None;
    };
    if first[0].abs() > NEAR {
        return Some(("first_z", "The first z must be 0".into()));
    }
    if pairs.windows(2).any(|pair| pair[1][0] < pair[0][0]) {
        return Some(("ascending", "z never goes down".into()));
    }
    if (last[0] - height).abs() > NEAR {
        return Some((
            "last_z",
            format!("The last z must be the object's top, {height}"),
        ));
    }
    let wrong = pairs
        .iter()
        .find(|pair| pair[1] < least - 1e-6 || pair[1] > most + 1e-6)?;
    Some((
        "height",
        format!(
            "A height of {} mm is not between {least} and {most}",
            wrong[1]
        ),
    ))
}

fn set_profile(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    let (at, object, layers) = layers(mcp, args)?;
    let action = args["action"].as_str();
    let given = args["profile"].as_array();
    let only = |keys: &[&str], with: &str| -> Result<(), Fail> {
        match keys.iter().find(|key| !args[**key].is_null()) {
            Some(key) if action != Some(with) => Err(Fail::new(
                "invalid_argument",
                format!("{key} goes only with action {with}"),
            )),
            _ => Ok(()),
        }
    };
    only(&["quality"], "adaptive")?;
    only(&["radius", "keep_min"], "smooth")?;
    let mut asked = json!({ "object": object["id"] });
    match (given, action) {
        (Some(given), None) => {
            let mut pairs: Vec<[f64; 2]> = (given.iter())
                .map(|pair| [0, 1].map(|at| pair[at].as_f64().unwrap_or(f64::NAN)))
                .collect();
            let mm = |key: &str| layers[key].as_f64().unwrap_or(0.0);
            let (least, most) = (mm("min_layer_height"), mm("max_layer_height"));
            let (least, most) = (
                least.min(mm("first_layer_height")),
                most.max(mm("first_layer_height")),
            );
            if let Some((rule, text)) = broken(&pairs, mm("height"), least, most) {
                return Err(Fail::new("invalid_argument", text).with(json!({
                    "rule": rule, "max_pairs": PAIRS, "object_height": mm("height"),
                    "min_layer_height": least, "max_layer_height": most,
                })));
            }
            // A project file is read only with more than two pairs: one half
            // way changes no layer.
            if let [first, last] = pairs[..] {
                pairs.insert(1, [0, 1].map(|at| f64::midpoint(first[at], last[at])));
            }
            asked["op"] = json!("profile_put");
            asked["profile"] = json!(pairs.concat());
        }
        (None, Some(action)) => {
            asked["op"] = json!(format!("profile_{action}"));
            for key in ["quality", "radius", "keep_min"] {
                if !args[key].is_null() {
                    asked[key] = args[key].clone();
                }
            }
        }
        _ => {
            return Err(Fail::new(
                "invalid_argument",
                "Give either profile or action",
            ));
        }
    }
    let revision = |project: &Value| project["edit"]["revision"].clone();
    let before = revision(&mcp.ask("project", json!({}))?);
    let answer = mcp.edit(asked)?;
    let changed = revision(&answer["project"]) != before;
    let layers = mcp.ask("layer_profile", json!({ "object": object["id"] }))?;
    let mut reply = told(at, &answer["scene"]["objects"][at], &layers);
    reply["changed"] = json!(changed);
    reply["undo_label"] = if changed { label(&answer) } else { Value::Null };
    Ok(reply.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_is_held_against_its_rules() {
        let rule = |pairs: &[[f64; 2]]| broken(pairs, 20.0, 0.08, 0.28).map(|(rule, _)| rule);
        assert_eq!(rule(&[]), None);
        assert_eq!(rule(&[[0.0, 0.2], [20.0, 0.2]]), None);
        assert_eq!(rule(&[[0.0, 0.2]]), Some("pair_count"));
        assert_eq!(rule(&[[1.0, 0.2], [20.0, 0.2]]), Some("first_z"));
        assert_eq!(
            rule(&[[0.0, 0.2], [9.0, 0.2], [8.0, 0.2], [20.0, 0.2]]),
            Some("ascending")
        );
        assert_eq!(rule(&[[0.0, 0.2], [19.0, 0.2]]), Some("last_z"));
        assert_eq!(rule(&[[0.0, 0.2], [20.0, 0.4]]), Some("height"));
    }
}
