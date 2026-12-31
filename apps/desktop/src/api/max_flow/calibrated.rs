//! What a flow rate or pressure advance test showed, saved into a filament
//! preset (CalibrationWizard.cpp `save_preset`,
//! CalibrationWizardSavePage.cpp): the block with the smoothest top surface
//! makes the filament's flow ratio, the best line its pressure advance.
//!
//! **Differs** from the reference, on purpose:
//! - The reference has these pages in its wizard for Bambu Lab printers
//!   alone; here the tests of the Calibration menu have them, for every
//!   printer, the YOLO tests too, whose tiles step the flow ratio itself.
//! - The reference writes only what the printer keeps of a pressure advance
//!   (`device/bambu_pa.rs` here). The preset's own is written here.
//! - A preset with values for two nozzle flows gets the one of the flow the
//!   test was printed at; the reference's one value takes the place of both.
//! - The flow ratio the test was printed with is shown and can be changed:
//!   the reference goes by the one it kept when it started the print.

use edge_config::{
    Settings,
    variants::{Flow, flows_of},
};
use edge_engine::calib::FlowTest;
use serde_json::{Value, json};

use super::Target;
use crate::api::{
    Choices, Session,
    calib::flow_test,
    i18n::{fill, tr},
    settings::flow_curves::short,
};

const RATIO: &str = "filament_flow_ratio";
const ADVANCE: &str = "pressure_advance";
const ADVANCE_ON: &str = "enable_pressure_advance";
const ADAPTIVE: &str = "adaptive_pressure_advance";

/// CalibUtils.cpp `MIN_PA_K_VALUE`, `MAX_PA_K_VALUE`.
const ADVANCES: std::ops::RangeInclusive<f64> = 0.0..=1.0;

/// What a result is of.
#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    FlowRatio(FlowTest),
    PressureAdvance,
}

impl What {
    fn read(args: &Value) -> Result<Self, String> {
        match args.get("test").and_then(Value::as_str) {
            Some("pressure_advance") => Ok(Self::PressureAdvance),
            _ => flow_test(args)
                .map(Self::FlowRatio)
                .ok_or_else(|| "there is no such test".into()),
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::FlowRatio(_) => RATIO,
            Self::PressureAdvance => ADVANCE,
        }
    }

    /// What is written: a pressure advance is of no use switched off.
    fn writes(self) -> &'static [&'static str] {
        match self {
            Self::FlowRatio(_) => &[RATIO],
            Self::PressureAdvance => &[ADVANCE, ADVANCE_ON],
        }
    }

    /// A new preset's name (CalibrationWizardSavePage.cpp
    /// `get_default_name`, not translated there), the printer kept behind
    /// it: "Generic PLA Flow Rate Calibrated @U1".
    fn name(self, stock: &str) -> String {
        let what = match self {
            Self::FlowRatio(_) => "Flow Rate Calibrated",
            Self::PressureAdvance => "Pressure Advance Calibrated",
        };
        match stock.find('@') {
            None | Some(0) => format!("{stock} {what}"),
            Some(at) => format!("{} {what} {}", stock[..at].trim(), &stock[at..]),
        }
    }

    /// A value as it is shown and kept: finer than any test steps.
    fn text(value: f64) -> String {
        short(value, 4)
    }
}

/// Where a preset's lists hold a flow's values; the first where it has none.
fn place(filament: &Settings, flow: Flow) -> usize {
    (flows_of(filament).iter())
        .position(|own| own == flow.name())
        .unwrap_or(0)
}

fn entry(filament: &Settings, key: &str, flow: Flow) -> Option<String> {
    let all = filament.texts(key)?;
    all.get(place(filament, flow)).or(all.first()).cloned()
}

/// Puts a value into a preset for a flow. A list shorter than the preset's
/// flows had its first value for the others, which they keep.
fn put(filament: &mut Settings, flow: Flow, key: &str, value: &str) {
    let at = place(filament, flow);
    let count = flows_of(filament).len();
    let mut all = (filament.texts(key))
        .map(<[String]>::to_vec)
        .unwrap_or_default();
    let fill = all.first().cloned().unwrap_or_else(|| value.to_owned());
    if all.len() < count {
        all.resize(count, fill);
    }
    all[at] = value.to_owned();
    filament.insert(key, edge_config::Value::Many(all));
}

fn put_all(what: What, filament: &mut Settings, flow: Flow, value: &str) {
    put(filament, flow, what.key(), value);
    if what == What::PressureAdvance {
        put(filament, flow, ADVANCE_ON, "1");
    }
}

/// The dialog, read against the presets.
struct Page {
    id: u32,
    choices: Choices,
    names: Vec<String>,
    what: What,
    target: Target,
    flow: Flow,
    /// The flow ratio the test was printed with.
    from: Option<f64>,
    /// The value to save, once there is one that can be.
    value: Option<String>,
}

impl Session {
    fn calibrated_page(&self, args: &Value) -> Result<Page, String> {
        let what = What::read(args)?;
        let number = |key: &str| args.get(key).and_then(Value::as_f64);
        let (id, choices, _) = self.max_flow_asked(args)?;
        let names = self.max_flow_filaments(&choices, &[], "")?;
        let shown = choices.filaments.first().map_or("", String::as_str);
        let name = match args.get("filament").and_then(Value::as_str) {
            Some(name) => name,
            None => shown,
        };
        let target = self
            .max_flow_target(&choices, &json!({ "filament": name }))?
            .ok_or("filament was not given")?;
        let slot = choices.filaments.iter().position(|own| own == name);
        let flows = flows_of(&target.settings);
        let flow = match args.get("flow").and_then(Value::as_str) {
            Some(asked) => asked.to_owned(),
            None => slot
                .and_then(|slot| self.calibrated_flow(slot))
                .unwrap_or_default(),
        };
        let high = flow == Flow::HighFlow.name() && flows.contains(&flow);
        let flow = if high { Flow::HighFlow } else { Flow::Standard };
        // What the project has set over the filament it prints with.
        let set = slot.and_then(|slot| choices.filament_over.get(slot)?.get(RATIO));
        let from = match what {
            What::PressureAdvance => None,
            What::FlowRatio(_) => number("from").or_else(|| {
                let own = set.cloned().or(entry(&target.settings, RATIO, flow))?;
                own.trim().parse().ok()
            }),
        };
        let value = match what {
            What::PressureAdvance => number("value").filter(|own| ADVANCES.contains(own)),
            What::FlowRatio(test) => (number("block").zip(from))
                .filter(|(block, _)| test.blocks().contains(block))
                .map(|(block, from)| test.flow_ratio(from, block))
                .filter(|own| *own > 0.0 && *own < 2.0),
        };
        Ok(Page {
            id,
            names,
            what,
            target,
            flow,
            from,
            value: value.map(What::text),
            choices,
        })
    }

    /// The flow of the nozzle a filament of the shown project prints with.
    fn calibrated_flow(&self, slot: usize) -> Option<String> {
        let (_, settings) = self.calibration_settings().ok()?;
        let all = settings.texts("filament_volume_type")?;
        Some(all.get(slot).or(all.last())?.trim().to_owned())
    }

    /// `calibrated`: what the dialog shows for what is in it: the filaments
    /// a result can go to, the blocks of the `test`, the value made of the
    /// `block` (or typed, a pressure advance's `value`), and the preset's own
    /// now. Without a `filament` it is the project's first.
    pub(in crate::api) fn calibrated(&self, args: &Value) -> Result<Value, String> {
        let page = self.calibrated_page(args)?;
        let settings = &page.target.settings;
        let on = |key: &str| {
            entry(settings, key, page.flow).is_some_and(|own| matches!(own.trim(), "1" | "true"))
        };
        // Nothing where it has none, or one that is switched off.
        let now = entry(settings, page.what.key(), page.flow)
            .filter(|_| page.what != What::PressureAdvance || on(ADVANCE_ON))
            .and_then(|own| own.trim().parse::<f64>().ok());
        let mut answer = json!({
            "filaments": page.names,
            "filament": page.target.name,
            "stock": page.target.stock,
            "name": page.what.name(&page.target.name),
            "flows": flows_of(settings),
            "flow": page.flow.name(),
            "now": now.map(What::text),
            "ok": page.value.is_some(),
            "value": page.value,
        });
        match page.what {
            What::FlowRatio(test) => {
                answer["from"] = json!(page.from.map(What::text));
                answer["blocks"] = json!(test.blocks());
            }
            What::PressureAdvance => {
                if on(ADAPTIVE) {
                    answer["note"] = json!(tr(
                        "This filament uses adaptive pressure advance, which goes before this value."
                    ));
                }
            }
        }
        Ok(answer)
    }

    /// `calibrated_save`: the value of `calibrated` written into the preset,
    /// or into a new one over a stock preset, under `name`.
    pub(in crate::api) fn calibrated_save(&self, args: &Value) -> Result<Value, String> {
        let page = self.calibrated_page(args)?;
        let what = page.what;
        let value = page.value.ok_or_else(|| match what {
            What::FlowRatio(_) => tr("Please choose a block with smoothest top surface."),
            What::PressureAdvance => fill(
                &tr("Please input a valid value (K in %.1f~%.1f)"),
                &[
                    &format!("{:.1}", ADVANCES.start()),
                    &format!("{:.1}", ADVANCES.end()),
                ],
            ),
        })?;
        let wanted = args.get("name").and_then(Value::as_str).unwrap_or_default();
        if page.target.stock && wanted.trim().is_empty() {
            return Err(tr("Please enter the name of the preset you want to save."));
        }
        let mut full = page.target.settings.clone();
        put_all(what, &mut full, page.flow, &value);
        let over = self.max_flow_over(
            &page.target.name,
            page.target.stock.then_some(page.id),
            page.flow,
            what.writes(),
            |settings| put_all(what, settings, Flow::Standard, &value),
        )?;
        let (name, undo) =
            self.keep_result(page.id, &page.choices, &page.target, &full, wanted, over)?;
        let said = match what {
            What::FlowRatio(_) => tr("Flow rate calibration result has been saved to preset."),
            What::PressureAdvance => tr("The pressure advance has been saved to the preset."),
        };
        Ok(json!({
            "text": format!("{said} {name}: {value}"),
            "filament": name,
            "undo": undo,
            "project": self.project_shown(args)?,
        }))
    }
}

#[cfg(test)]
mod tests;
