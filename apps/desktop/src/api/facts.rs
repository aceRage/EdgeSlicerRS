//! What is said of the object or part selected: its name, size, volume and
//! triangles (Plater.cpp `show_object_info`).

use edge_engine::PartKind;
use serde_json::{Value, json};

use super::{
    Session,
    i18n::{fill, tr},
    lock,
};

const INCH: f64 = 25.4;

/// Two places, and none that are nothing.
fn figure(value: f64) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

impl Session {
    /// `object_facts { project?, copies, parts? }`: `{ lines }`, of one copy or
    /// one part of it; of several how many there are.
    pub(super) fn object_facts(&self, args: &Value) -> Result<Value, String> {
        let ids = |key: &str| -> Vec<u64> {
            (args
                .get(key)
                .and_then(Value::as_array)
                .into_iter()
                .flatten())
            .filter_map(Value::as_u64)
            .collect()
        };
        let (copies, parts) = (ids("copies"), ids("parts"));
        let said = |lines: Vec<String>| {
            let lines: Vec<&str> = lines.iter().map(|line| line.trim_end()).collect();
            json!({ "lines": lines })
        };
        if parts.len() > 1 || copies.len() > 1 {
            let (words, count) = if parts.len() > 1 {
                ("Number of currently selected parts: %1%\n", parts.len())
            } else {
                ("Number of currently selected objects: %1%\n", copies.len())
            };
            return Ok(said(vec![fill(&tr(words), &[&count.to_string()])]));
        }
        let stage = self.stage_of(args)?;
        let bed = stage.bed();
        let model = &stage.file.as_ref().ok_or("the project has no model")?.model;
        let copy = *copies.first().ok_or("copies were not given")?;
        let object = (model.objects().iter())
            .find(|object| object.copies().iter().any(|own| own.id() == copy))
            .ok_or("there is no such copy")?;
        let (scene, _) = model
            .in_scene(bed.as_ref(), copy)
            .ok_or("there is no such copy")?;
        let shape = object.shape();
        let chosen: Vec<_> = (shape.parts().iter().zip(shape.part_ids()))
            .filter(|(_, id)| parts.is_empty() || parts.contains(id))
            .map(|(part, _)| part)
            .collect();
        let whole = parts.is_empty();
        let (mut low, mut high) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        let (mut volume, mut triangles) = (0.0, 0);
        for part in &chosen {
            let to = part.transform.then(&scene);
            triangles += part.mesh.triangles.len();
            // An object is its own parts: no modifier, nothing cut out.
            if whole && part.kind != PartKind::Normal {
                continue;
            }
            for vertex in &part.mesh.vertices {
                let at = to.apply(vertex.map(f64::from));
                for axis in 0..3 {
                    low[axis] = low[axis].min(at[axis]);
                    high[axis] = high[axis].max(at[axis]);
                }
            }
            volume += part.mesh.signed_volume().abs() * to.determinant().abs();
        }
        let name = match (whole, chosen.first()) {
            (false, Some(part)) => fill(
                &tr("Part name: %1%\n"),
                &[&part.name.as_deref().unwrap_or_default()],
            ),
            (true, Some(_)) => fill(&tr("Object name: %1%\n"), &[&object.name()]),
            (_, None) => return Err("there is no such part".into()),
        };
        let mut lines = vec![name];
        let imperial = super::prefs::on(&lock(&self.state).store.data.prefs, "use_inches");
        let per = if imperial { INCH } else { 1.0 };
        if low[0] <= high[0] {
            let size: [String; 3] =
                std::array::from_fn(|axis| figure((high[axis] - low[axis]) / per));
            let words = if imperial {
                "Size: %1% x %2% x %3% in\n"
            } else {
                "Size: %1% x %2% x %3% mm\n"
            };
            lines.push(fill(&tr(words), &[&size[0], &size[1], &size[2]]));
            let words = if imperial {
                "Volume: %1% in³\n"
            } else {
                "Volume: %1% mm³\n"
            };
            lines.push(fill(&tr(words), &[&figure(volume / per.powi(3))]));
        }
        lines.push(fill(&tr("Triangles: %1%\n"), &[&triangles.to_string()]));
        Ok(said(lines))
    }
}

#[cfg(test)]
#[path = "facts_tests.rs"]
mod tests;
