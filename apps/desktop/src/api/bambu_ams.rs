//! "AMS Materials Setting" (AMSMaterialsSetting.cpp): what a slot of a
//! Bambu Lab printer can be said to hold: the filament presets made for
//! that printer and its nozzle, whatever printer the project is for.
//!
//! **Differs** from the reference: on two extruders the presets are those
//! of the nozzle the slot feeds, where it asks after the right one always.
//! **Not here**: the slot's "PA Profile" (`extrusion_cali_sel`), whose list
//! is of the printer's own flow dynamics results; it stays as it is.

use serde_json::{Value, json};

use edge_config::Kind;

use super::{Choices, Session, lock, needed};
use crate::api::i18n::{fill, tr};
use crate::device::bambu_ams::{Filament, Order, allowed, name, tray};
use crate::ultranet::{client::Session as Link, machine::Machine, mapping};

impl Session {
    /// The Bambu Lab printer the page is on: its model and what it last
    /// reported.
    fn slot_printer(&self, args: &Value) -> Result<(String, Machine), String> {
        use super::all_printers::BAMBU;
        let printer = match args["row"].as_str().and_then(|r| r.strip_prefix(BAMBU)) {
            Some(dev_id) => self.bambu_printer(&json!({ "dev_id": dev_id }))?,
            None => self.bambu_printer(args)?,
        };
        let remote = self.bambu.client.remote(&printer.dev_id);
        if remote.session != Link::Connected || !remote.machine.ready() {
            return Err(tr("Offline"));
        }
        let model = (self.bambu_models().into_iter())
            .find(|one| one.id == printer.model)
            .map(|one| one.name)
            .ok_or_else(|| tr("The printer's model is not known: remove the printer and add it again with its model."))?;
        Ok((model, remote.machine))
    }

    /// The list the reference warns by (`filaments_blacklist.json`).
    pub(super) fn bambu_blacklist(&self) -> Vec<mapping::Blacklisted> {
        let file = lock(&self.state).library.as_ref().map(|library| {
            (library.dir())
                .join("..")
                .join("printers")
                .join("filaments_blacklist.json")
        });
        file.and_then(|file| std::fs::read_to_string(file).ok())
            .map(|text| mapping::read_blacklist(&text))
            .unwrap_or_default()
    }

    /// The filaments the slot can be said to hold, one for each id
    /// (`Popup`): the vendor's for this printer and nozzle, and the
    /// person's own where the printer takes those.
    fn slot_filaments(&self, model: &str, m: &Machine, unit: i64) -> Result<Vec<Filament>, String> {
        const VENDOR: &str = "BBL";
        let side = (m.extruder_of(m.number(&unit.to_string(), "0"))).unwrap_or(0);
        let nozzle = (m.nozzle_on(side).map(|nozzle| nozzle.diameter))
            .filter(|size| *size > 0.0)
            .or(m.nozzle_diameter)
            .ok_or_else(|| tr("The printer has not said its nozzle size yet."))?;
        let shelf = self.shelf(VENDOR)?;
        let machine = (shelf.machines().iter())
            .filter(|one| one.starts_with(model))
            .find(|one| {
                shelf.resolve(Kind::Machine, one).is_ok_and(|own| {
                    own.text("printer_model") == Some(model)
                        && (own.texts("nozzle_diameter"))
                            .and_then(|all| all.first()?.parse::<f64>().ok())
                            .is_some_and(|size| (size - nozzle).abs() < 0.01)
                })
            })
            .cloned()
            .ok_or_else(|| {
                fill(
                    &tr("There are no filament presets for %s with a %s mm nozzle."),
                    &[&model, &nozzle],
                )
            })?;
        let choices = Choices {
            vendor: Some(VENDOR.into()),
            machine: Some(machine),
            ..Choices::default()
        };
        let blacklist = self.bambu_blacklist();
        let mut found: Vec<Filament> = Vec::new();
        for one in self.candidates(&choices)? {
            if !one.root || !(one.system || m.user_filaments) || one.id.is_empty() {
                continue;
            }
            if found.iter().any(|filament| filament.id == one.id) {
                continue;
            }
            let Ok(own) = self.resolve_named(&shelf, Kind::Filament, &one.name) else {
                continue;
            };
            let first = |key: &str| {
                own.texts(key)
                    .and_then(|all| all.first().cloned())
                    .unwrap_or_default()
            };
            let degrees = |key: &str| first(key).parse::<f64>().map_or(0, |t| t as i64);
            // `DynamicPrintConfig::get_filament_type`.
            let support = matches!(first("filament_is_support").as_str(), "1" | "true");
            let kind = match (one.kind.as_str(), one.id.as_str()) {
                (_, "GFS00") if support => "PLA-S".to_owned(),
                (_, "GFS01") if support => "PA-S".to_owned(),
                ("PLA" | "PA", _) if support => format!("{}-S", one.kind),
                (kind, _) => kind.to_owned(),
            };
            // About feeding through an AMS: not of a spool holder.
            let warned = (!crate::ultranet::machine::is_holder(unit))
                .then(|| mapping::blacklisted(&blacklist, &first("filament_vendor"), &kind))
                .flatten();
            let said = |refused: bool| {
                (warned.filter(|entry| (entry.action == "prohibition") == refused))
                    .map(|entry| tr(&entry.said))
            };
            found.push(Filament {
                name: super::filament_sync::base_name(&one.name).to_owned(),
                id: one.id,
                setting_id: one.setting_id,
                kind,
                range: (
                    degrees("nozzle_temperature_range_low"),
                    degrees("nozzle_temperature_range_high"),
                ),
                warning: said(false),
                refused: said(true),
            });
        }
        found.sort_by_key(|filament| filament.name.to_lowercase());
        Ok(found)
    }

    /// `{ name, color, filament (an id or ""), known, colors [#RRGGBB],
    /// filaments [{ id, name, type, low, high }] }`: the dialog of a slot,
    /// or why it cannot be set.
    pub(super) fn device_slot(&self, args: &Value) -> Result<Value, String> {
        if let Some(own) = self.found(args)?.and_then(|found| found.device.slot(args)) {
            return own;
        }
        let (unit, slot) = ids(args)?;
        let (model, m) = self.slot_printer(args)?;
        if let Some(why) = allowed(&m, unit, slot).edit {
            return Err(why);
        }
        let held = tray(&m, unit, slot).ok_or("the slot is not reported")?;
        let color = |tray: &crate::ultranet::machine::Tray| {
            (tray.color.get(..6))
                .filter(|_| tray.color.get(6..8) != Some("00"))
                .map(|six| format!("#{six}"))
        };
        // The colours in the printer's slots, to pick from.
        let mut colors: Vec<String> = Vec::new();
        for color in m.ams.iter().flat_map(|ams| &ams.trays).filter_map(color) {
            if !colors.contains(&color) {
                colors.push(color);
            }
        }
        let filaments = self.slot_filaments(&model, &m, unit)?;
        Ok(json!({
            "name": name(&m, unit, slot),
            "color": color(held),
            "colors": colors,
            "filament": held.setting_id,
            "type": held.display_type(),
            "filaments": filaments.iter().map(|f| json!({
                "id": f.id, "name": f.name, "type": f.kind, "low": f.range.0, "high": f.range.1,
                "refused": f.refused,
            })).collect::<Vec<_>>(),
        }))
    }

    /// The order of the page's `holds`: `filament` an id of the list and
    /// `color` "#RRGGBB"; without a filament the slot is cleared.
    pub(super) fn slot_holds(&self, args: &Value) -> Result<Order, String> {
        let (unit, slot) = ids(args)?;
        let filament = match args["filament"].as_str() {
            None => None,
            Some(id) => {
                let (model, m) = self.slot_printer(args)?;
                let filament = (self.slot_filaments(&model, &m, unit)?.into_iter())
                    .find(|one| one.id == id)
                    .ok_or_else(|| tr("You need to select the material type and color first."))?;
                let color = needed(args, "color")?
                    .trim_start_matches('#')
                    .to_uppercase();
                Some((filament, format!("{color}FF")))
            }
        };
        Ok(Order::Holds {
            unit,
            slot,
            filament,
        })
    }
}

fn ids(args: &Value) -> Result<(i64, i64), String> {
    let number = |key: &str| (args[key].as_i64()).ok_or(format!("{key} was not given"));
    Ok((number("unit")?, number("slot")?))
}
