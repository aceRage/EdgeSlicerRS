//! The nozzles fitted in a project's printer, over the ones its preset is
//! made for: the tiles of the Printer section and what a tile's menu sets
//! (the reference's Widgets/NozzleStrip.cpp, NozzleStripModel.cpp,
//! ExtruderSettingsDialog.cpp).
//!
//! - A size is the project's (`nozzle_diameter_override`, 0 for the
//!   preset's own); the printer preset stays. Where every nozzle comes to
//!   one size the printer has a preset for, that preset is chosen instead
//!   (Plater.cpp `follow_nozzle_sizes_with_printer_variant`).
//! - A flow is the nozzle's (`nozzle_volume_type`), and each filament
//!   prints at the flow of the nozzle it is on (`filament_volume_type`).
//!   Where filaments are shared out over the nozzles while slicing and
//!   the nozzles differ, all print at Standard flow, which the engine says.
//!
//! Both are kept with the printer, as its flushing multiplier is.
//!
//! **Differs** from the reference: on a toolchanger whose nozzles differ in
//! flow it prints every filament at Standard flow unless they are mapped
//! by hand in a dialog of their own (PrintConfig.hpp
//! `slice_sync_target_filament_volume_type`).

use edge_config::{Settings, Value as Setting};
use edge_engine::{NozzleChoice, set_nozzles};
use serde_json::{Value, json};

use super::settings::Basis;
use super::{Choices, Session, State, i18n, lock, needed, printers};

/// What is set of them, by the reference's names.
pub(super) const KEYS: [&str; 3] = [
    "nozzle_diameter_override",
    "nozzle_volume_type",
    "filament_volume_type",
];

const STANDARD: &str = "Standard";
const HIGH_FLOW: &str = "High Flow";

/// What is set of a project's nozzles; none of a kind where the project's
/// own is in force.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Nozzles {
    /// Each nozzle's size in mm, 0 for the printer preset's.
    sizes: Option<Vec<f64>>,
    /// Each nozzle's flow by the reference's name for it, "" for the
    /// printer preset's.
    flows: Option<Vec<String>>,
}

/// Two sizes that are one (ToolSlots.cpp `same_nozzle_diameter`).
fn same(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-3
}

fn numbers(settings: Option<&Settings>, key: &str) -> Vec<f64> {
    settings
        .and_then(|settings| settings.floats(key).ok().flatten())
        .unwrap_or_default()
        .into_iter()
        .map(|number| number.unwrap_or(0.0))
        .collect()
}

fn texts(settings: Option<&Settings>, key: &str) -> Vec<String> {
    settings
        .and_then(|settings| settings.texts(key))
        .map(<[String]>::to_vec)
        .unwrap_or_default()
}

fn many<T: ToString>(items: &[T]) -> Setting {
    Setting::Many(items.iter().map(T::to_string).collect())
}

impl Nozzles {
    /// What a project that comes to a printer takes: what was last set on
    /// it, else its preset's.
    pub(super) fn of_printer(state: &State, machine: &str) -> Self {
        let kept = state.store.data.printers.get(machine);
        let list = |text: Option<&String>| -> Vec<String> {
            text.map(|text| text.split(',').map(str::to_owned).collect())
                .unwrap_or_default()
        };
        let sizes = list(kept.and_then(|kept| kept.nozzle_diameter_override.as_ref()))
            .iter()
            .map(|size| size.parse::<f64>().ok().filter(|size| plausible(*size)))
            .map(|size| size.unwrap_or(0.0))
            .collect();
        let flows = list(kept.and_then(|kept| kept.nozzle_volume_type.as_ref()));
        Self {
            sizes: Some(sizes),
            flows: Some(flows),
        }
    }

    /// Whether anything of it is set here.
    pub(super) fn is_set(&self) -> bool {
        self.sizes.is_some() || self.flows.is_some()
    }

    /// The settings it comes to, put over the presets and the project. A
    /// printer of one nozzle has none of its own, and what neither it nor
    /// the project says is left unsaid.
    pub(super) fn over(&self, choices: &Choices, basis: &Basis, settings: &mut Settings) {
        let project = basis.project.as_deref();
        let holds = |key: &str| project.is_some_and(|project| project.get(key).is_some());
        let set = Set::of(choices, basis);
        // Tools a filament was put on are a toolchanger's: left and right
        // are chosen otherwise (PresetBundle.cpp `full_fff_config`,
        // `supports_filament_nozzle_assignment`).
        if set.as_ref().is_none_or(|set| set.sides) && holds("filament_nozzle_assignment") {
            settings.insert("filament_nozzle_assignment", many::<String>(&[]));
        }
        if self.sizes.is_some() {
            let sizes = set.as_ref().map(|set| set.own.clone()).unwrap_or_default();
            // As the reference stores no size of the project's own.
            if sizes.iter().any(|size| *size > 0.0) {
                settings.insert("nozzle_diameter_override", many(&sizes));
            } else if holds("nozzle_diameter_override") {
                settings.insert("nozzle_diameter_override", many(&["0"]));
            }
        }
        if self.flows.is_some() {
            let flows = set.as_ref().map(|set| set.flows.clone());
            let flows = flows.unwrap_or_else(|| vec![STANDARD.to_owned()]);
            let raised = flows.iter().any(|flow| flow != STANDARD);
            if raised || holds("nozzle_volume_type") {
                settings.insert("nozzle_volume_type", many(&flows));
            }
            if raised || holds("filament_volume_type") {
                let of = |high| if high { "high_flow" } else { "standard" };
                let filaments: Vec<&str> = match &set {
                    Some(set) => set.high_flow(basis).into_iter().map(of).collect(),
                    None => vec![of(false); basis.filaments.max(1)],
                };
                settings.insert("filament_volume_type", many(&filaments));
            }
        }
    }
}

/// A size a nozzle can have (NozzleOverride.cpp `plausible_size`).
fn plausible(size: f64) -> bool {
    size > 0.05 && size < 3.0
}

/// The nozzles of a printer with several, as they stand in a project.
struct Set {
    /// The printer preset's sizes.
    preset: Vec<f64>,
    /// The project's own, 0 where the preset's is in force.
    own: Vec<f64>,
    flows: Vec<String>,
    /// Left and right (Bambu's two-nozzle printers) rather than numbered.
    sides: bool,
    /// Whether High Flow can be chosen.
    high: bool,
}

impl Set {
    fn of(choices: &Choices, basis: &Basis) -> Option<Self> {
        let project = basis.project.as_deref();
        let printer = basis.printer()?;
        let preset = numbers(Some(printer), "nozzle_diameter");
        let shared = printer
            .flag("single_extruder_multi_material")
            .ok()
            .flatten();
        if preset.len() < 2 || shared == Some(true) {
            return None;
        }
        let set = &choices.nozzles;
        let mut own =
            (set.sizes.clone()).unwrap_or_else(|| numbers(project, "nozzle_diameter_override"));
        own.resize(preset.len(), 0.0);
        for (own, preset) in own.iter_mut().zip(&preset) {
            if same(*own, *preset) || !plausible(*own) {
                *own = 0.0;
            }
        }
        let usual = texts(Some(printer), "default_nozzle_volume_type");
        let mut flows = (set.flows.clone()).unwrap_or_else(|| texts(project, "nozzle_volume_type"));
        flows.resize(preset.len(), String::new());
        for (nozzle, flow) in flows.iter_mut().enumerate() {
            if flow.is_empty() {
                let usual = usual.get(nozzle).filter(|usual| !usual.is_empty());
                *flow = usual.map_or(STANDARD, String::as_str).to_owned();
            }
        }
        let lists = texts(Some(printer), "extruder_variant_list");
        let kinds: std::collections::BTreeSet<&str> = (lists.iter())
            .flat_map(|list| list.split(','))
            .map(str::trim)
            .filter(|kind| !kind.is_empty())
            .collect();
        let declared = texts(Some(printer), "printer_flow_support");
        Some(Self {
            own,
            flows,
            // PrintConfig.cpp `support_different_extruders`.
            sides: preset.len() == 2 && kinds.len() > 1,
            high: if declared.iter().all(String::is_empty) {
                offers_high_flow(&lists)
            } else {
                declared.iter().any(|flow| flow == "high_flow")
            },
            preset,
        })
    }

    fn choice(&self) -> NozzleChoice {
        match self.sides {
            true => NozzleChoice::Sides,
            false => NozzleChoice::Tools(self.preset.len()),
        }
    }

    /// The nozzle, from 1, each filament was put on by hand, else 0.
    fn by_hand(&self, basis: &Basis) -> Vec<usize> {
        let filaments = basis.filaments.max(1);
        match basis.project.as_deref() {
            Some(project) => set_nozzles(project, self.choice(), filaments),
            None => vec![0; filaments],
        }
    }

    fn size(&self, nozzle: usize) -> f64 {
        if self.own[nozzle] > 0.0 {
            self.own[nozzle]
        } else {
            self.preset[nozzle]
        }
    }

    /// The nozzle, from 0, each filament prints from; none for all of them
    /// where that is worked out while slicing.
    fn of_filaments(&self, basis: &Basis) -> Option<Vec<usize>> {
        let project = basis.project.as_deref();
        let mode = project.and_then(|project| project.text("filament_map_mode"));
        // PrintConfig.hpp `FilamentMapMode`.
        if self.sides && !matches!(mode, Some("Manual" | "Nozzle Manual")) {
            return None;
        }
        // What `process_extruder` reads.
        let mut read = Settings::default();
        for key in ["filament_map", "filament_nozzle_assignment"] {
            if let Some(value) = project.and_then(|project| project.get(key)) {
                read.insert(key, value.clone());
            }
        }
        if let Some(lists) = basis
            .printer()
            .and_then(|printer| printer.get("extruder_variant_list"))
        {
            read.insert("extruder_variant_list", lists.clone());
        }
        read.insert(
            "filament_diameter",
            many(&vec!["1.75"; basis.filaments.max(1)]),
        );
        Some(
            (0..basis.filaments.max(1))
                .map(|filament| {
                    edge_config::variants::process_extruder(&read, self.preset.len(), filament)
                })
                .collect(),
        )
    }

    /// Whether each filament prints at High Flow: as its nozzle does
    /// (BambuFlowSupport.cpp `slicing_flow_of_nozzle`).
    fn high_flow(&self, basis: &Basis) -> Vec<bool> {
        let high = |flow: &String| matches!(flow.as_str(), HIGH_FLOW | "E3D High Flow");
        match self.of_filaments(basis) {
            Some(on) => on.iter().map(|nozzle| high(&self.flows[*nozzle])).collect(),
            None => vec![self.flows.iter().all(high); basis.filaments.max(1)],
        }
    }

    /// A tile's label ("T1", "L") and what it is called ("T1", "Left").
    fn names(&self, nozzle: usize) -> (String, String) {
        match (self.sides, nozzle) {
            (true, 0) => ("L".into(), i18n::tr("Left")),
            (true, _) => ("R".into(), i18n::tr("Right")),
            (false, _) => {
                let name = format!("T{}", nozzle + 1);
                (name.clone(), name)
            }
        }
    }
}

/// What a filament map, a side and a tool assignment mean on a printer:
/// they are for another only where this is the same (NozzleProcess.cpp
/// `filament_routing_layout`).
pub(super) fn layout(printer: &Settings) -> (usize, Vec<String>, bool) {
    let shared = printer.flag("single_extruder_multi_material").ok();
    (
        printer.texts("nozzle_diameter").map_or(0, <[String]>::len),
        texts(Some(printer), "extruder_max_nozzle_count"),
        shared.flatten() == Some(true),
    )
}

/// How a filament is put on a nozzle of the project's printer by hand;
/// none on a printer with one.
pub(super) fn choice(choices: &Choices, basis: &Basis) -> Option<NozzleChoice> {
    Set::of(choices, basis).map(|set| set.choice())
}

/// Whether the extruders' nozzle kinds leave Standard and High Flow to
/// choose from (BambuFlowSupport.cpp `printer_variants_offer_high_flow`).
fn offers_high_flow(lists: &[String]) -> bool {
    let kinds = |list: &String| -> Vec<String> {
        list.split(',').map(|kind| kind.trim().to_owned()).collect()
    };
    lists
        .iter()
        .all(|list| !kinds(list).iter().any(|kind| kind.starts_with("Bowden")))
        && lists.iter().any(|list| {
            let has = |wanted: &str| kinds(list).iter().any(|kind| kind == wanted);
            has("Direct Drive Standard") && has("Direct Drive High Flow")
        })
}

/// A size in the page's list: "0.4".
fn shown(size: f64) -> String {
    format!("{}", (size * 1000.0).round() / 1000.0)
}

impl Session {
    /// The sizes the model a project is on has presets for.
    fn variants(&self, choices: &Choices) -> Vec<(f64, String)> {
        let (Some(vendor), Some(machine), true) =
            (&choices.vendor, &choices.machine, choices.from_presets)
        else {
            return Vec::new();
        };
        let Some((model, _)) = self.located(vendor, machine) else {
            return Vec::new();
        };
        (model.machines.iter())
            .filter_map(|preset| Some((preset.variant.parse().ok()?, preset.variant.clone())))
            .collect()
    }

    /// The nozzles of a project for the Printer section (in `settled`):
    /// `tiles`, each with `label`, `name`, `size` in mm, `own` (the
    /// project's size, not the preset's), `flow`, and `filaments` (from 1)
    /// that print from it; the `sizes` and `flows` a tile offers; and
    /// `automatic`, whether filaments are put on nozzles while slicing;
    /// `sides`, whether they are left and right; and `by_hand`, the nozzle
    /// (from 1) each filament was put on by hand, else 0.
    /// Null for a printer with one nozzle.
    pub(super) fn nozzles_json(&self, choices: &Choices, basis: &Basis) -> Value {
        let Some(set) = Set::of(choices, basis) else {
            return Value::Null;
        };
        let on = set.of_filaments(basis);
        let by_hand = set.by_hand(basis);
        let count = set.preset.len();
        // NozzleOverride.cpp `nozzle_size_choices`.
        let mut sizes: Vec<f64> = vec![0.2, 0.4, 0.6, 0.8];
        sizes.extend(self.variants(choices).iter().map(|(size, _)| *size));
        sizes.extend(set.preset.iter().copied());
        sizes.extend((0..count).map(|nozzle| set.size(nozzle)));
        sizes.sort_by(f64::total_cmp);
        sizes.dedup_by(|a, b| same(*a, *b));
        let mut flows = vec![STANDARD.to_owned()];
        if set.high {
            flows.push(HIGH_FLOW.to_owned());
        }
        for flow in &set.flows {
            if !flows.contains(flow) {
                flows.push(flow.clone());
            }
        }
        let tiles: Vec<Value> = (0..count)
            .map(|nozzle| {
                let (label, name) = set.names(nozzle);
                // Shared out while slicing: those kept on it are known.
                let filaments: Vec<usize> = match &on {
                    Some(on) => on.iter().map(|on| on + 1).collect::<Vec<_>>(),
                    None => by_hand.clone(),
                }
                .iter()
                .enumerate()
                .filter(|(_, on)| **on == nozzle + 1)
                .map(|(filament, _)| filament + 1)
                .collect();
                json!({
                    "label": label,
                    "name": name,
                    "size": shown(set.size(nozzle)),
                    "own": set.own[nozzle] > 0.0,
                    "flow": set.flows[nozzle],
                    "filaments": filaments,
                })
            })
            .collect();
        json!({
            "tiles": tiles,
            "sizes": sizes.iter().map(|size| shown(*size)).collect::<Vec<_>>(),
            "flows": flows,
            "automatic": on.is_none(),
            "sides": set.sides,
            "by_hand": by_hand,
        })
    }

    /// Sets one nozzle (`nozzle`, from 1) of a project: its `size` in mm,
    /// its `flow`, or both. Answers the project.
    pub(super) fn nozzle_set(&self, args: &Value) -> Result<Value, String> {
        let (id, choices, file) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            (project.id, project.choices.clone(), project.file.clone())
        };
        let basis = self.basis(&choices, file.as_deref())?;
        let set = Set::of(&choices, &basis).ok_or("the printer has one nozzle")?;
        let count = set.preset.len();
        let nozzle = (args.get("nozzle").and_then(Value::as_u64))
            .and_then(|number| usize::try_from(number).ok())
            .filter(|number| (1..=count).contains(number))
            .ok_or_else(|| format!("nozzle is not a number from 1 to {count}"))?
            - 1;
        let mut next = choices.nozzles.clone();
        if let Some(size) = args.get("size") {
            let size = (size.as_f64())
                .or_else(|| size.as_str()?.parse().ok())
                .filter(|size| plausible(*size))
                .ok_or_else(|| format!("{size} is no nozzle size"))?;
            let mut own = set.own.clone();
            own[nozzle] = if same(size, set.preset[nozzle]) {
                0.0
            } else {
                size
            };
            next.sizes = Some(own);
        }
        if args.get("flow").is_some() {
            let flow = needed(args, "flow")?;
            let offered = flow == STANDARD || (flow == HIGH_FLOW && set.high);
            if !offered && set.flows[nozzle] != flow {
                return Err(format!("the printer has no {flow} nozzle"));
            }
            let mut flows = set.flows.clone();
            flow.clone_into(&mut flows[nozzle]);
            next.flows = Some(flows);
        }
        // All of one size the printer has a preset for: that preset, with
        // no size of the project's own. Not from a preset with changes,
        // nor one of the person's own.
        let sizes = Set::of(
            &Choices {
                nozzles: next.clone(),
                ..choices.clone()
            },
            &basis,
        )
        .map(|set| (0..count).map(|at| set.size(at)).collect::<Vec<f64>>())
        .unwrap_or_default();
        let one = sizes.first().copied().unwrap_or(0.0);
        if sizes.iter().all(|size| same(*size, one))
            && set.preset.iter().any(|preset| !same(*preset, one))
            && choices.printer_over.is_empty()
            && self.is_vendors(&choices)
            && let Some((_, variant)) =
                (self.variants(&choices).into_iter()).find(|(size, _)| same(*size, one))
        {
            next.sizes = Some(Vec::new());
            self.nozzles_put(id, next.clone())?;
            self.printer_select(&json!({ "project": id, "variant": variant }))?;
        }
        self.nozzles_put(id, next)
    }

    /// Whether the printer chosen is a vendor's, not the person's own nor
    /// one kept in the project.
    fn is_vendors(&self, choices: &Choices) -> bool {
        choices.machine.as_deref().is_some_and(|machine| {
            choices.from_presets
                && !self.is_users(edge_config::Kind::Machine, machine)
                && !self.is_inside_printer(machine, &choices.inside)
        })
    }

    /// Puts nozzles in a project and keeps them with its printer.
    fn nozzles_put(&self, id: u32, nozzles: Nozzles) -> Result<Value, String> {
        let mut state = lock(&self.state);
        let at = state
            .index_of(id)
            .ok_or_else(|| format!("there is no project {id}"))?;
        let project = &mut state.projects[at];
        if project.choices.nozzles != nozzles {
            project.choices.nozzles = nozzles.clone();
            project.forget();
        }
        let detail = project.detail();
        if let Some(machine) = printers::machine_of(project) {
            let list = |items: Vec<String>, none: &str| {
                (items.iter().any(|item| item != none && !item.is_empty())).then(|| items.join(","))
            };
            printers::keep(&mut state, |data| {
                let kept = data.printers.entry(machine).or_default();
                if let Some(sizes) = &nozzles.sizes {
                    let sizes = sizes.iter().map(f64::to_string).collect();
                    kept.nozzle_diameter_override = list(sizes, "0");
                }
                if let Some(flows) = &nozzles.flows {
                    kept.nozzle_volume_type = list(flows.clone(), STANDARD);
                }
            });
        }
        Ok(detail)
    }
}

#[cfg(test)]
mod tests;
