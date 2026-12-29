//! Generic shapes ("Add Primitive"; "Cube", "Cylinder" and the rest under
//! "Add part", "Add modifier"): the dimensions asked for before one is
//! added (PrimitiveSizeDialog.cpp; GUI_ObjectList.cpp `primitive_size`),
//! and those a person keeps for a shape. And the models shipped with the
//! app ("Add Handy models", GUI_Factories.cpp
//! `append_submenu_add_handy_model`).

use serde_json::{Value, json};

use super::super::{Session, lock, needed, prefs};

/// The calls answered here.
pub(in crate::api) const JSON: [&str; 3] = ["primitive", "primitive_keep", "handy_model"];

/// The models shipped, by their names in the menu (shapes.js): the files
/// of each, and whether they are arranged once they are in, lying on top
/// of each other as they are.
const HANDY: [(&str, &[&str], bool); 10] = [
    ("Orca Cube", &["OrcaCube_v2.3mf", "OrcaPlug_v2.stl"], true),
    (
        "OrcaSliced Combo",
        &["OrcaSliced.3mf", "OrcaCube_v2.3mf", "OrcaPlug_v2.stl"],
        true,
    ),
    ("Orca Badge", &["OrcaBadge.3mf"], false),
    ("Orca Tolerance Test", &["OrcaToleranceTest.stl"], false),
    ("3DBenchy", &["3DBenchy.3mf"], false),
    ("Cali Cat", &["calicat.stl"], false),
    ("Autodesk FDM Test", &["ksr_fdmtest_v4.3mf"], false),
    ("Voron Cube", &["Voron_Design_Cube_v7.3mf"], false),
    ("Stanford Bunny", &["Stanford_Bunny.3mf"], false),
    ("Orca String Hell", &["Orca_stringhell.3mf"], false),
];

/// The size an edit gives its shape, when it gives one.
pub(super) fn size_of(args: &Value) -> Result<Option<Vec<f64>>, String> {
    let Some(size) = args.get("size").filter(|size| !size.is_null()) else {
        return Ok(None);
    };
    size.as_array()
        .and_then(|size| size.iter().map(Value::as_f64).collect())
        .map(Some)
        .ok_or_else(|| "size is not a list of numbers".into())
}

/// Where the size kept for a shape is, among the preferences: the numbers
/// with a space between them (the reference's section `primitive_size`).
fn kept_under(shape: &str) -> String {
    format!("primitive_size.{shape}")
}

/// A size kept, when it still fits the shape's dimensions
/// (`apply_saved_primitive_size`).
fn read(kept: &str, count: usize) -> Option<Vec<f64>> {
    let size: Vec<f64> = (kept.split_whitespace())
        .map(|one| {
            one.parse()
                .ok()
                .filter(|one: &f64| one.is_finite() && *one > 0.0)
        })
        .collect::<Option<_>>()?;
    (size.len() == count).then_some(size)
}

impl Session {
    /// The files of a model shipped: `{ paths, arrange }`.
    fn handy_model(&self, name: &str) -> Result<Value, String> {
        let (_, files, arrange) = (HANDY.iter())
            .find(|(known, ..)| *known == name)
            .ok_or_else(|| format!("there is no model named {name}"))?;
        let dir = (self.resources_dir())
            .ok_or("the app's own models are not there")?
            .join("handy_models");
        let mut paths = Vec::new();
        for file in *files {
            let path = dir.join(file);
            if !path.is_file() {
                return Err(format!("{file} is not among the app's own models"));
            }
            paths.push(path.to_string_lossy().into_owned());
        }
        Ok(json!({ "paths": paths, "arrange": arrange }))
    }

    pub(in crate::api) fn primitives_json(
        &self,
        name: &str,
        args: &Value,
    ) -> Result<Value, String> {
        if name == "handy_model" {
            return self.handy_model(needed(args, "name")?);
        }
        let shape = needed(args, "shape")?;
        let stage = self.stage_of(args)?;
        let bed = stage
            .bed()
            .ok_or("no printer is chosen: there is no bed to size the shape by")?;
        let own = edge_engine::primitive_size(shape, &bed)
            .ok_or_else(|| format!("there is no shape named {shape}"))?;
        let mut state = lock(&self.state);
        if name == "primitive_keep" {
            let size = size_of(args)?.ok_or("size was not given")?;
            let kept: Vec<String> = size.iter().map(f64::to_string).collect();
            let kept = kept.join(" ");
            if read(&kept, own.len()).is_none() {
                return Err("The size must be greater than zero".into());
            }
            state
                .store
                .change(|data| _ = data.prefs.insert(kept_under(shape), kept))?;
            return Ok(Value::Null);
        }
        let prefs = &state.store.data.prefs;
        let kept = (prefs.get(&kept_under(shape))).and_then(|kept| read(kept, own.len()));
        let sizes: Vec<Value> = own
            .iter()
            .enumerate()
            .map(|(at, (label, size))| {
                let size = kept.as_ref().map_or(*size, |kept| kept[at]);
                json!({ "label": label, "size": size })
            })
            .collect();
        Ok(json!({
            "shape": shape,
            "sizes": sizes,
            "ask": prefs::on(prefs, prefs::ASKS_SIZE),
        }))
    }
}
