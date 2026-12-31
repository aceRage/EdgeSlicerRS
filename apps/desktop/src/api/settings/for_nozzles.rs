//! A filament's values for the nozzles of one flow or one size: the switch
//! over its pages (Tab.cpp `TabFilament`: the flow selector and
//! `on_nozzle_size_value_change`).
//!
//! What is typed there is kept where the reference keeps the values of a
//! nozzle size, in the preset's "Values per nozzle"
//! (`filament_nozzle_variants`), so a project, a preset saved and a slice
//! have it without anything more. The reference writes a flow's value into
//! the preset's own list for the flows; that list is one value for each
//! filament in a project here, so the flow goes into the text as well,
//! which the reference reads the same. A preset of one's own is saved with
//! it in the list ([`into_lists`]).

use std::collections::BTreeMap;

use edge_config::{Settings, Value as Setting, variants};
use edge_engine::{ForNozzles, Overrides};
use serde_json::{Value, json};

use super::{Asked, Basis, Choices, FLOWS_OF_NOZZLES, flows::Flow, overrides, values_in};

pub(super) const TEXT: &str = "filament_nozzle_variants";

/// Which nozzles the pages show a filament's values for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) struct Nozzles {
    /// None for both, each at what it prints with.
    flow: Option<Flow>,
    /// In thousandths of a millimetre; none for all.
    size: Option<u32>,
}

impl Nozzles {
    pub(super) fn of(args: &Value) -> Result<Self, String> {
        let flow = match args.get("flow").and_then(Value::as_str) {
            None | Some("both") => None,
            Some(name) => Some(Flow::of(name).ok_or("flow is standard, high_flow or both")?),
        };
        let size = match args.get("size").filter(|size| !size.is_null()) {
            None => None,
            Some(size) => {
                let size = size.as_f64().filter(|size| (0.05..=5.0).contains(size));
                Some((size.ok_or("size is not a nozzle's in mm")? * 1000.0).round() as u32)
            }
        };
        Ok(Self { flow, size })
    }

    pub(super) fn any(self) -> bool {
        self == Self::default()
    }

    /// What `key` is kept for: a value that is one for both flows is not
    /// kept for one of them.
    fn on(self, key: &str) -> ForNozzles {
        let by_flow = variants::FILAMENT_FLOW_VARIANT_KEYS.contains(&key);
        ForNozzles {
            size: self.size.map(|size| f64::from(size) / 1000.0),
            high_flow: (self.flow.filter(|_| by_flow)).map(|flow| flow == Flow::High),
        }
    }

    /// Whether the pages can set `key` for these nozzles alone.
    pub(super) fn takes(self, key: &str) -> bool {
        self.any()
            || (edge_engine::goes_by_nozzle(key)
                && (self.size.is_some() || self.on(key).high_flow.is_some()))
    }
}

/// The filament's "Values per nozzle" as they stand.
pub(super) fn text(asked: Asked, choices: &Choices, preset: &BTreeMap<String, String>) -> String {
    let own = choices.filament_over.get(asked.filament);
    own.and_then(|own| own.get(TEXT))
        .or_else(|| preset.get(TEXT))
        .cloned()
        .unwrap_or_default()
}

/// The filament's values on a nozzle of the flow shown, with nothing for
/// those nozzles alone: what is set for all of them over the preset's.
fn beneath(asked: Asked, choices: &Choices, basis: &Basis) -> BTreeMap<String, String> {
    let mut over: Overrides = overrides(choices, basis);
    if let Some(flow) = asked.nozzles.flow {
        let printer = basis.printer().and_then(|p| p.texts("nozzle_diameter"));
        let nozzles = printer.map_or(1, <[String]>::len).max(1);
        let [of_nozzle, of_filament] = match flow {
            Flow::Standard => ["Standard", "standard"],
            Flow::High => ["High Flow", "high_flow"],
        };
        let [nozzle, filament] = FLOWS_OF_NOZZLES;
        let many = |word: &str, count| Setting::Many(vec![word.to_owned(); count]);
        over.settings.insert(nozzle, many(of_nozzle, nozzles));
        over.settings
            .insert(filament, many(of_filament, basis.filaments.max(1)));
    }
    let settled = edge_engine::settled(&basis.chosen, &over, basis.project.as_deref()).ok();
    values_in(asked, settled.as_ref())
}

/// Sets `key` for the nozzles shown, or gives it back to what holds for
/// all; the new text. A value that is what holds without it is not kept.
pub(super) fn set(
    asked: Asked,
    key: &str,
    value: Option<&str>,
    choices: &Choices,
    basis: &Basis,
    preset: &BTreeMap<String, String>,
) -> String {
    let on = asked.nozzles.on(key);
    let mut rest =
        edge_engine::set_filament_value_for(&text(asked, choices, preset), on, key, None);
    // For both flows of a size: neither keeps one of its own.
    if on.high_flow.is_none() && value.is_some() {
        rest = without_flows(&rest, on, key);
    }
    let Some(value) = value else {
        return rest;
    };
    let under = edge_engine::filament_value_for(&rest, on, key)
        .or_else(|| beneath(asked, choices, basis).get(key).cloned());
    match under.as_deref() == Some(value) {
        true => rest,
        false => edge_engine::set_filament_value_for(&rest, on, key, Some(value)),
    }
}

/// The text with no value of one flow alone for `key` on nozzles of `on`'s
/// size.
fn without_flows(text: &str, on: ForNozzles, key: &str) -> String {
    [Some(false), Some(true)]
        .into_iter()
        .fold(text.to_owned(), |text, high_flow| {
            edge_engine::set_filament_value_for(&text, ForNozzles { high_flow, ..on }, key, None)
        })
}

/// The new text where `key` was set for every nozzle: what one flow alone
/// had goes, as with the reference's "Both"; a size keeps its own. None
/// where the text stays.
pub(super) fn set_for_all(
    asked: Asked,
    key: &str,
    choices: &Choices,
    preset: &BTreeMap<String, String>,
) -> Option<String> {
    let was = text(asked, choices, preset);
    let has = |high| {
        let on = ForNozzles {
            size: None,
            high_flow: Some(high),
        };
        edge_engine::filament_values_set_for(&was, on)
            .iter()
            .any(|(named, _)| named == key)
    };
    (has(false) || has(true)).then(|| without_flows(&was, ForNozzles::default(), key))
}

/// Puts the values of the nozzles shown into `values` (what holds without
/// them) and `own` (what is set for them), and says what the switch offers.
pub(super) fn show(
    asked: Asked,
    choices: &Choices,
    basis: &Basis,
    prints_high: bool,
    values: &mut BTreeMap<String, String>,
    own: &mut BTreeMap<String, String>,
) -> Value {
    let text = text(asked, choices, values);
    let mm = |size: u32| f64::from(size) / 1000.0;
    if asked.nozzles.any() {
        // What the flow it prints with has of its own is what is shown.
        let on = ForNozzles {
            size: None,
            high_flow: Some(prints_high),
        };
        for (key, value) in edge_engine::filament_values_set_for(&text, on) {
            own.insert(key, value);
        }
    } else {
        let whole = std::mem::take(own);
        *values = beneath(asked, choices, basis);
        for key in values.keys().cloned().collect::<Vec<_>>() {
            let on = asked.nozzles.on(&key);
            if !asked.nozzles.takes(&key) {
                if let Some(value) = whole.get(&key) {
                    own.insert(key, value.clone());
                }
                continue;
            }
            let rest = edge_engine::set_filament_value_for(&text, on, &key, None);
            let under = edge_engine::filament_value_for(&rest, on, &key);
            let now = edge_engine::filament_value_for(&text, on, &key);
            if now != under
                && let Some(now) = now
            {
                own.insert(key.clone(), now);
            }
            if let Some(under) = under {
                values.insert(key, under);
            }
        }
    }
    // The flows the preset has values for; of a project's own settings, its
    // filament holds a value for each side by side where it has them.
    let preset = basis
        .chosen
        .filaments
        .get(asked.filament)
        .or(basis.chosen.filaments.last());
    let two = match (preset, basis.project.as_deref()) {
        (Some((_, preset)), _) => variants::flows_of(preset).len() > 1,
        (None, Some(project)) => (project.texts("filament_flow_step_size"))
            .and_then(|steps| steps.get(asked.filament))
            .is_some_and(|step| step.trim() == "2"),
        (None, None) => false,
    };
    let named = [false, true].map(|high| {
        let on = ForNozzles {
            size: None,
            high_flow: Some(high),
        };
        edge_engine::filament_values_set_for(&text, on).len()
    });
    let flows: Vec<Value> = [Flow::Standard, Flow::High]
        .iter()
        .zip(named)
        .filter(|_| two || named != [0, 0])
        .map(|(flow, set)| json!({ "flow": flow.name(), "set": set > 0 }))
        .collect();
    // The usual sizes, the printer's and those the text names (Tab.cpp
    // `nozzle_size_choices`).
    let printers = (basis.printer().and_then(|p| p.texts("nozzle_diameter")))
        .into_iter()
        .flatten()
        .filter_map(|size| size.trim().parse::<f64>().ok());
    let named = edge_engine::filament_value_sizes(&text);
    let mut sizes: Vec<u32> = ([0.2, 0.4, 0.6, 0.8].into_iter())
        .chain(printers)
        .chain(named.iter().copied())
        .chain(asked.nozzles.size.map(mm))
        .map(|size| (size * 1000.0).round() as u32)
        .collect();
    sizes.sort_unstable();
    sizes.dedup();
    let sizes: Vec<Value> = (sizes.into_iter())
        .map(|size| {
            let set = named.iter().any(|named| (named - mm(size)).abs() < 0.0005);
            json!({ "size": mm(size), "set": set })
        })
        .collect();
    json!({
        "flow": asked.nozzles.flow.map_or("both", Flow::name),
        "size": asked.nozzles.size.map(mm),
        "flows": flows,
        "sizes": sizes,
    })
}

/// A preset with what its text sets for one flow alone put into its lists
/// for the flows, where it has such lists: how the reference saves it, and
/// where its own pages show it.
pub(super) fn into_lists(preset: &mut Settings) {
    let flows = variants::flows_of(preset);
    let Some(mut text) = preset.texts(TEXT).and_then(|texts| texts.first().cloned()) else {
        return;
    };
    let was = text.clone();
    for (place, flow) in flows.iter().enumerate().filter(|_| flows.len() > 1) {
        let on = ForNozzles {
            size: None,
            high_flow: Some(flow == Flow::High.name()),
        };
        for (key, value) in edge_engine::filament_values_set_for(&text, on) {
            let list = match preset.get(&key) {
                Some(Setting::Many(list)) if list.len() == flows.len() => list.clone(),
                Some(Setting::Many(list)) if list.len() == 1 => {
                    vec![list[0].clone(); flows.len()]
                }
                _ => continue,
            };
            let mut list = list;
            list[place] = value;
            preset.insert(key.clone(), Setting::Many(list));
            text = edge_engine::set_filament_value_for(&text, on, &key, None);
        }
    }
    if text != was {
        preset.insert(TEXT, Setting::Many(vec![text]));
    }
}

/// Refuses a setting that is one for every nozzle.
pub(super) fn refuse(label: &str) -> String {
    format!("{label} is one value for all nozzles: set it with all sizes and both flows shown")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A preset saved has a flow's values in its lists, as the reference
    /// writes them, and a size's in the text.
    #[test]
    fn a_saved_preset_has_a_flows_values_in_its_lists() {
        let mut preset = Settings::from_json(
            r#"{"filament_flow_support": ["standard", "high_flow"],
                "nozzle_temperature": ["270", "280"], "filament_flow_ratio": ["0.98"],
                "filament_nozzle_variants": ["high_flow: nozzle_temperature=275, filament_flow_ratio=0.95 | 0.6: nozzle_temperature=262"]}"#,
        )
        .unwrap();
        into_lists(&mut preset);
        assert_eq!(preset.texts("nozzle_temperature").unwrap(), ["270", "275"]);
        assert_eq!(
            preset.texts("filament_flow_ratio").unwrap(),
            ["0.98", "0.95"]
        );
        assert_eq!(preset.texts(TEXT).unwrap(), ["0.6: nozzle_temperature=262"]);
        // One without values for the flows keeps the text.
        let one = r#"{"nozzle_temperature": ["270"],
                      "filament_nozzle_variants": ["high_flow: nozzle_temperature=275"]}"#;
        let mut preset = Settings::from_json(one).unwrap();
        into_lists(&mut preset);
        assert_eq!(
            preset.texts(TEXT).unwrap(),
            ["high_flow: nozzle_temperature=275"]
        );
        assert_eq!(preset.texts("nozzle_temperature").unwrap(), ["270"]);
    }
}
