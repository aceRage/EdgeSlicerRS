//! What the tools of an agent's test copy (`crate::mcp`) need of the
//! session that the page never asks: a sliced plate's plain numbers, its
//! layers and its text, and the settings as a preset's file has them. The
//! rest they ask by the page's own calls.

use edge_engine::MoveKind;
use serde_json::{Map, Value, json};

use super::{Session, lock, scene::Shown, settings::Book};

/// The line (from 1) a layer of a G-code begins at, and its height.
pub type LayerStart = (u32, f32);

impl Session {
    /// The numbers of a sliced plate (`plate`, else the one shown).
    pub fn agent_facts(&self, args: &Value) -> Result<Value, String> {
        let (done, _) = self.done(args)?;
        let print = &done.sliced.print;
        let gcode = done.gcode.as_ref().map_err(String::clone)?;
        let summary = &gcode.summary;
        let used = summary.filament_mm3 + summary.templates_mm3;
        Ok(json!({
            "time_s": summary.seconds,
            "filament_mm3": used,
            "filament_g": print.filament_density.map(|density| used / 1e3 * density),
            "filament_changes": summary.tool_changes,
            "layer_count": done.sliced.layers.len(),
            "nozzle_diameter": done.sliced.settings.floats("nozzle_diameter").ok().flatten(),
        }))
    }

    /// The layers of a plate's G-code: `z`, `height`, `time_s`, the tool
    /// changes and the filaments (from 0) of each; with `roles`, how many
    /// mm of each kind of line. Beside them the time of all.
    pub fn agent_layers(&self, args: &Value, roles: bool) -> Result<(Vec<Value>, Value), String> {
        let (shown, _) = self.shown(args)?;
        let settings = match &shown {
            Shown::Sliced(done) => &done.sliced.settings,
            Shown::File(printed) => &printed.settings,
        };
        let text = shown.gcode()?;
        let path = edge_engine::read_toolpath(text);
        let pace = edge_engine::pace(text, &path, settings);
        let mut layers = Vec::with_capacity(path.layers.len());
        let mut at: Option<[f32; 3]> = None;
        for (index, layer) in path.layers.iter().enumerate() {
            let end = (path.layers.get(index + 1)).map_or(path.moves.len(), |next| next.first);
            let (mut changes, mut slots) = (0, std::collections::BTreeSet::new());
            let mut laid: Map<String, Value> = Map::new();
            for step in &path.moves[layer.first..end] {
                match step.kind {
                    MoveKind::ToolChange => changes += 1,
                    MoveKind::Extrude => {
                        slots.insert(step.filament);
                        if let Some(from) = at.filter(|_| roles) {
                            let far = (0..3)
                                .map(|axis| f64::from(step.to[axis] - from[axis]).powi(2))
                                .sum::<f64>()
                                .sqrt();
                            let sum = laid.entry(step.feature.name()).or_insert(json!(0.0));
                            *sum = json!(sum.as_f64().unwrap_or(0.0) + far);
                        }
                    }
                    _ => {}
                }
                at = Some(step.to);
            }
            let mut said = json!({
                "index": index,
                "z": layer.z,
                "height": layer.height,
                "time_s": pace.as_ref().and_then(|pace| pace.layers.get(index)),
                "tool_changes": changes,
                "material_slots": slots,
            });
            if roles {
                said["role_mm"] = Value::Object(laid);
            }
            layers.push(said);
        }
        Ok((layers, json!(pace.map(|pace| pace.seconds))))
    }

    /// A plate's G-code whole, and the line (from 1) each of its layers
    /// begins at.
    pub fn agent_gcode(&self, args: &Value) -> Result<(Vec<u8>, Vec<LayerStart>), String> {
        let (shown, _) = self.shown(args)?;
        let text = shown.gcode()?.to_vec();
        let layers = (edge_engine::read_toolpath(&text).layers.iter())
            .map(|layer| (layer.line, layer.z))
            .collect();
        Ok((text, layers))
    }

    /// The printer's or the process's settings as a slice would get them,
    /// each as a preset's file has it.
    pub fn agent_settings(&self, args: &Value) -> Result<Map<String, Value>, String> {
        let (id, choices, file) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            (project.id, project.choices.clone(), project.file.clone())
        };
        let (choices, basis) = self.fitted(id, choices, file.as_deref())?;
        let settled = edge_engine::settled(
            &basis.chosen,
            &super::settings::overrides(&choices, &basis),
            basis.project.as_deref(),
        )
        .map_err(|error| error.to_string())?;
        let mut whole = edge_config::reference_defaults().clone();
        whole.overlay(&settled);
        Ok((whole.iter())
            .map(|(key, value)| (key.to_string(), json!(edge_config::serialized(key, value))))
            .collect())
    }

    /// Whether a kind of preset (`printer`, `process`, `filament`) has a
    /// setting, and whether an extruder has one of its own.
    pub fn agent_setting(kind: &str, key: &str) -> Option<bool> {
        let book = Book::of(&json!({ "kind": kind })).ok()?;
        super::settings::known(book, key)
    }
}
