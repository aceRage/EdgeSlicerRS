//! What stands on the plates (SceneTools.cpp, ObjectTools.cpp).

use std::sync::Arc;

use serde_json::{Value, json};

use super::{Stand, index, label, list};
use crate::mcp::{
    Fail, Mcp, Reply,
    catalogue::{Entry, Guard},
    jobs::Job,
    page,
};

const CLONES: &str = "Different here: this app has no \"Add instance\"; more copies are made by Clone, each an object of \
its own, and the reply lists them in `added_objects`. Fewer takes instances away, where a file brought several.";

pub const TOOLS: &[Entry] = &[
    Entry {
        name: "object_list",
        guard: Guard::Look,
        run: object_list,
        here: "Different here: `row` is always null; the object list's marks are `errors`, `sunk` and `auto_drop`.",
    },
    Entry {
        name: "object_select",
        guard: Guard::Change,
        run: object_select,
        here: "",
    },
    Entry {
        name: "add_shape",
        guard: Guard::Change,
        run: add_shape,
        here: "",
    },
    Entry {
        name: "add_volume",
        guard: Guard::Change,
        run: add_volume,
        here: "",
    },
    Entry {
        name: "transform_objects",
        guard: Guard::Change,
        run: transform_objects,
        here: "",
    },
    Entry {
        name: "set_instance_count",
        guard: Guard::Change,
        run: set_instance_count,
        here: CLONES,
    },
    Entry {
        name: "delete_objects",
        guard: Guard::Change,
        run: delete_objects,
        here: "",
    },
];

/// The indexes named, each an object there is, none twice.
fn chosen(stand: &Stand, args: &Value) -> Result<Vec<usize>, Fail> {
    let mut chosen: Vec<usize> = Vec::new();
    for at in list(args, "objects") {
        let at = at.as_f64().unwrap_or(-1.0) as usize;
        stand.object(at)?;
        if !chosen.contains(&at) {
            chosen.push(at);
        }
    }
    Ok(chosen)
}

fn some(chosen: Vec<usize>) -> Result<Vec<usize>, Fail> {
    match chosen.is_empty() {
        true => Err(Fail::new("invalid_argument", "objects names no object")),
        false => Ok(chosen),
    }
}

/// The numbers of the copies of these objects.
fn copies(stand: &Stand, objects: &[usize]) -> Vec<Value> {
    (objects.iter())
        .flat_map(|at| stand.copies(*at))
        .map(|copy| copy["id"].clone())
        .collect()
}

/// The box round these copies in the scene: `[low, high]`.
fn reach<'a>(copies: impl Iterator<Item = &'a Value>) -> Option<[[f64; 3]; 2]> {
    let mut all: Option<[[f64; 3]; 2]> = None;
    for copy in copies {
        let corner = |at: usize, axis: usize| copy["box"][at][axis].as_f64();
        for axis in 0..3 {
            let (low, high) = (corner(0, axis)?, corner(1, axis)?);
            let all = all.get_or_insert([[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]]);
            all[0][axis] = all[0][axis].min(low);
            all[1][axis] = all[1][axis].max(high);
        }
    }
    all
}

fn size(copy: Option<&&Value>) -> Value {
    match copy.and_then(|copy| reach(std::iter::once(*copy))) {
        Some([low, high]) => json!([high[0] - low[0], high[1] - low[1], high[2] - low[2]]),
        None => Value::Null,
    }
}

/// The objects selected in the page; none without one.
fn selected(mcp: &Mcp, stand: &Stand) -> Vec<usize> {
    let ids = mcp
        .page()
        .map(|page| page.ask("selected", &json!({}), page::QUICK));
    let Some(Ok(Value::Array(ids))) = ids else {
        return Vec::new();
    };
    (0..stand.objects().len())
        .filter(|at| {
            let copies = stand.copies(*at);
            !copies.is_empty() && copies.iter().all(|copy| ids.contains(&copy["id"]))
        })
        .collect()
}

fn object_list(mcp: &Arc<Mcp>, _: &Value, _: &Job) -> Result<Reply, Fail> {
    let stand = Stand::of(mcp)?;
    let selected = selected(mcp, &stand);
    let mut objects = Vec::new();
    for (at, object) in stand.objects().iter().enumerate() {
        let copies = stand.copies(at);
        let painting = match copies.first() {
            Some(copy) => super::painting::kinds(mcp, copy)?,
            None => Value::Null,
        };
        objects.push(json!({
            "index": at,
            "name": object["name"],
            "instances": copies.len(),
            "parts": list(object, "part_list").len(),
            "printable": copies.iter().any(|copy| copy["printable"] == true),
            "plate": stand.plate_of(at),
            "size_mm": size(copies.first()),
            "selected": selected.contains(&at),
            "painting": painting,
            "filaments": object["filaments"],
            "errors": object["errors"],
            "sunk": copies.iter().any(|copy| copy["sunk"] == true),
            "auto_drop": object["auto_drop"],
            "row": null,
        }));
    }
    Ok(json!({ "objects": objects }).into())
}

fn object_select(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    let stand = Stand::of(mcp)?;
    let chosen = chosen(&stand, args)?;
    let Some(page) = mcp.page() else {
        return Err(Fail::new("not_shown", "This copy has no page to select on"));
    };
    page.ask(
        "select",
        &json!({ "copies": copies(&stand, &chosen) }),
        super::SHOW,
    )?;
    Ok(json!({ "selected": selected(mcp, &stand) }).into())
}

/// The reference's names of the shapes, as this app's are written.
fn shape(args: &Value) -> &'static str {
    match args["shape"].as_str() {
        Some("cylinder") => "Cylinder",
        Some("sphere") => "Sphere",
        _ => "Cube",
    }
}

fn add_shape(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    let answer = mcp.edit(json!({ "op": "primitive_add", "shape": shape(args) }))?;
    let objects = list(&answer["scene"], "objects");
    let at = objects.len().saturating_sub(1);
    Ok(json!({
        "index": at,
        "name": objects.last().map(|object| &object["name"]),
        "objects": objects.len(),
        "undo_label": label(&answer),
    })
    .into())
}

fn add_volume(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    let stand = Stand::of(mcp)?;
    let at = index(args, "object").unwrap_or(0);
    let object = stand.object(at)?;
    let kind = match args["volume_type"].as_str() {
        Some("negative_volume") => "negative",
        Some("modifier") => "modifier",
        Some("support_blocker") => "support_blocker",
        Some("support_enforcer") => "support_enforcer",
        _ => "part",
    };
    let (shape, unit) = match shape(args) {
        "Cube" => ("Cube", json!([1, 1, 1])),
        "Sphere" => ("Sphere", json!([1])),
        shape => (shape, json!([1, 1])),
    };
    let sizes: Vec<f64> = list(args, "size")
        .iter()
        .filter_map(Value::as_f64)
        .collect();
    let mut asked =
        json!({ "op": "part_add", "object": object["id"], "kind": kind, "shape": shape });
    if let [x, y, z] = sizes[..] {
        // Its middle where it is asked for, else in the object's.
        let to: Vec<f64> = match list(args, "position") {
            [] => middle(object),
            given => given.iter().filter_map(Value::as_f64).collect(),
        };
        asked["size"] = unit;
        asked["matrix"] = json!([
            x, 0.0, 0.0, 0.0, 0.0, y, 0.0, 0.0, 0.0, 0.0, z, 0.0, to[0], to[1], to[2], 1.0
        ]);
    }
    let answer = mcp.edit(asked)?;
    let parts = list(&answer["scene"]["objects"][at], "part_list");
    Ok(json!({
        "object": at,
        "part": parts.len().saturating_sub(1),
        "part_name": parts.last().map(|part| &part["name"]),
        "volume_type": args["volume_type"],
        "undo_label": label(&answer),
    })
    .into())
}

/// The middle of the box round an object's parts, in its own coordinates.
fn middle(object: &Value) -> Vec<f64> {
    let (mut low, mut high) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for part in list(object, "part_list") {
        let m = |at: usize| part["matrix"][at].as_f64().unwrap_or(0.0);
        for corner in 0..8 {
            let p: [f64; 3] = std::array::from_fn(|axis| {
                part["box"][(corner >> axis) & 1][axis]
                    .as_f64()
                    .unwrap_or(0.0)
            });
            for axis in 0..3 {
                let at = m(axis) * p[0] + m(4 + axis) * p[1] + m(8 + axis) * p[2] + m(12 + axis);
                low[axis] = low[axis].min(at);
                high[axis] = high[axis].max(at);
            }
        }
    }
    (0..3)
        .map(|axis| (low[axis] + high[axis]) / 2.0)
        .map(|at| if at.is_finite() { at } else { 0.0 })
        .collect()
}

type Matrix = [[f64; 4]; 4];

/// `a` after `b`, both by columns.
fn after(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|column| {
        std::array::from_fn(|row| (0..4).map(|at| a[at][row] * b[column][at]).sum())
    })
}

fn moved([x, y, z]: [f64; 3]) -> Matrix {
    [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [x, y, z, 1.0],
    ]
}

/// Scale, then the turns round X, Y and Z, round `about`; then the way
/// (`transform_objects`).
fn change(about: [f64; 3], scale: [f64; 3], turn: [f64; 3], way: [f64; 3]) -> Matrix {
    let mut all = moved(about.map(|at| -at));
    let mut stretched = moved([0.0; 3]);
    for axis in 0..3 {
        stretched[axis][axis] = scale[axis];
    }
    all = after(&stretched, &all);
    for (axis, degrees) in turn.into_iter().enumerate() {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let mut turned = moved([0.0; 3]);
        turned[u][u] = cos;
        turned[u][v] = sin;
        turned[v][u] = -sin;
        turned[v][v] = cos;
        all = after(&turned, &all);
    }
    let to: [f64; 3] = std::array::from_fn(|axis| about[axis] + way[axis]);
    after(&moved(to), &all)
}

fn transform_objects(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    let stand = Stand::of(mcp)?;
    let objects = some(chosen(&stand, args)?)?;
    let three = |key: &str, otherwise: f64| -> [f64; 3] {
        let given = list(args, key);
        std::array::from_fn(|axis| given.get(axis).and_then(Value::as_f64).unwrap_or(otherwise))
    };
    let (scale, turn, way) = (
        three("scale", 1.0),
        three("rotate", 0.0),
        three("translate", 0.0),
    );
    if scale == [1.0; 3] && turn == [0.0; 3] && way == [0.0; 3] {
        let text = "Give translate, rotate or scale: nothing would change";
        return Err(Fail::new("invalid_argument", text));
    }
    let placed: Vec<&Value> = objects.iter().flat_map(|at| stand.copies(*at)).collect();
    let [low, high] = reach(placed.iter().copied())
        .ok_or_else(|| Fail::new("no_size", "The objects have no size"))?;
    let about = std::array::from_fn(|axis| (low[axis] + high[axis]) / 2.0);
    let change = change(about, scale, turn, way);
    let to: Vec<Value> = (placed.iter())
        .map(|copy| {
            let now: Matrix = std::array::from_fn(|column| {
                std::array::from_fn(|row| copy["matrix"][column * 4 + row].as_f64().unwrap_or(0.0))
            });
            json!({ "id": copy["id"], "matrix": after(&change, &now).concat() })
        })
        .collect();
    let mut answer = mcp.edit(json!({ "op": "transform", "copies": to }))?;
    let on_bed = args["place_on_bed"] != false;
    let all = copies(&stand, &objects);
    let now = |answer: &Value| {
        let placings = list(&answer["scene"], "placings").to_vec();
        reach(placings.iter().filter(|copy| all.contains(&copy["id"])))
    };
    // An object left to stand in the air ("Auto-Drop" off) is put back.
    if on_bed && now(&answer).is_some_and(|[low, _]| low[2].abs() > 1e-3) {
        answer = mcp.edit(json!({ "op": "drop", "copies": all }))?;
    }
    let size =
        now(&answer).map(|[low, high]| [high[0] - low[0], high[1] - low[1], high[2] - low[2]]);
    Ok(json!({
        "objects": objects,
        "size": size,
        "place_on_bed": on_bed,
        "undo_label": label(&answer),
    })
    .into())
}

fn set_instance_count(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    let stand = Stand::of(mcp)?;
    let at = index(args, "object").unwrap_or(0);
    stand.object(at)?;
    let wanted = index(args, "count").unwrap_or(1);
    let copies = stand.copies(at);
    let answer = match wanted.cmp(&copies.len()) {
        std::cmp::Ordering::Equal => None,
        std::cmp::Ordering::Less => {
            let gone: Vec<&Value> = copies[wanted..].iter().map(|copy| &copy["id"]).collect();
            Some(mcp.edit(json!({ "op": "delete", "copies": gone }))?)
        }
        std::cmp::Ordering::Greater => Some(mcp.edit(json!({
            "op": "clone", "copies": [copies[copies.len() - 1]["id"]], "count": wanted - copies.len(),
        }))?),
    };
    let after = Stand::of(mcp)?;
    let added: Vec<usize> = (stand.objects().len()..after.objects().len()).collect();
    Ok(json!({
        "object": at,
        "instances": after.copies(at).len(),
        "added_objects": added,
        "changed": answer.is_some(),
        "undo_label": answer.as_ref().map(label),
    })
    .into())
}

fn delete_objects(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    let stand = Stand::of(mcp)?;
    let objects = some(chosen(&stand, args)?)?;
    let answer = mcp.edit(json!({ "op": "delete", "copies": copies(&stand, &objects) }))?;
    Ok(json!({
        "deleted": objects,
        "objects": list(&answer["scene"], "objects").len(),
        "undo_label": label(&answer),
    })
    .into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_is_scaled_turned_and_moved_in_that_order() {
        let at = |m: &Matrix, p: [f64; 3]| -> [f64; 3] {
            std::array::from_fn(|row| {
                let sum = m[0][row] * p[0] + m[1][row] * p[1] + m[2][row] * p[2] + m[3][row];
                (sum * 1e6).round() / 1e6
            })
        };
        let m = change(
            [10.0, 0.0, 0.0],
            [2.0, 1.0, 1.0],
            [0.0, 0.0, 90.0],
            [0.0, 0.0, 5.0],
        );
        assert_eq!(at(&m, [10.0, 0.0, 0.0]), [10.0, 0.0, 5.0]);
        assert_eq!(at(&m, [11.0, 0.0, 0.0]), [10.0, 2.0, 5.0]);
        assert_eq!(at(&m, [10.0, 1.0, 0.0]), [9.0, 0.0, 5.0]);
        let m = change([0.0; 3], [1.0; 3], [90.0, 0.0, 0.0], [0.0; 3]);
        assert_eq!(at(&m, [0.0, 1.0, 0.0]), [0.0, 0.0, 1.0]);
    }
}
