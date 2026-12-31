//! "AMS Materials Setting" (AMSMaterialsSetting.cpp): what a slot of a
//! Bambu Lab printer can be said to hold: the filament presets made for
//! that printer and its nozzle, whatever printer the project is for.
//!
//! **Differs** from the reference: on two extruders the presets are those
//! of the nozzle the slot feeds, where it asks after the right one always.
//! The slot's "PA Profile" is one of the printer's own flow dynamics
//! results (`device/bambu_pa.rs`).

use serde_json::{Value, json};

use edge_config::Kind;

use super::{Choices, Session, lock, needed};
use crate::api::i18n::{fill, tr};
use crate::device::{
    bambu_ams::{Filament, Order, allowed, name, tray},
    bambu_pa::{self, Choice, DEFAULT},
};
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
        let nozzle = bambu_pa::diameter(m, unit)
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
            // What it is comes from its tag: only the profile is chosen.
            "tagged": held.tagged(),
            "profiles": bambu_pa::has(&m),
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

    /// The printer's flow dynamics results for a slot. Without `after` it is
    /// asked for them, and `{ after }` answers; with it, the same until its
    /// answer is there, then `{ chosen, profiles [{ index, name, filament,
    /// k }] }`. Nothing on the printer moves for it.
    pub(super) fn device_slot_profiles(&self, args: &Value) -> Result<Value, String> {
        let (unit, slot) = ids(args)?;
        let (_, m) = self.slot_printer(args)?;
        if !bambu_pa::has(&m) {
            return Err(tr("The printer keeps no flow dynamics results."));
        }
        let Some(after) = args["after"].as_u64() else {
            let printer = match args["row"].as_str() {
                Some(row) => row
                    .strip_prefix(super::all_printers::BAMBU)
                    .map(str::to_owned),
                None => None,
            };
            let dev_id = match printer {
                Some(dev_id) => dev_id,
                None => self.bambu_printer(args)?.dev_id,
            };
            let ret = (self.bambu.client).publish(&dev_id, &bambu_pa::question(&m, unit), 0)?;
            if ret != 0 {
                return Err(format!("The printer was not sent the command ({ret})."));
            }
            return Ok(json!({ "after": m.pa.answers }));
        };
        if m.pa.answers <= after {
            return Ok(json!({ "after": after }));
        }
        Ok(json!({
            "chosen": bambu_pa::chosen(&m, unit, slot),
            "profiles": bambu_pa::listed(&m, unit).iter().map(|one| json!({
                "index": one.index, "name": one.name, "filament": one.filament, "k": one.k,
            })).collect::<Vec<_>>(),
        }))
    }

    /// The profile the page chose for a slot with this filament, of those
    /// the printer listed.
    fn slot_profile(
        m: &Machine,
        unit: i64,
        id: &str,
        args: &Value,
    ) -> Result<Option<Choice>, String> {
        let Some(index) = args["profile"].as_i64().filter(|_| bambu_pa::has(m)) else {
            return Ok(None);
        };
        let name = if index == DEFAULT {
            tr("Default")
        } else {
            (bambu_pa::listed(m, unit).iter())
                .find(|one| one.index == index && one.filament == id)
                .map(|one| one.name.clone())
                .ok_or_else(|| tr("The printer has no such profile for this filament."))?
        };
        Ok(Some(Choice {
            index,
            name,
            filament: id.to_owned(),
        }))
    }

    /// The order of the page's `keep_profile`: a flow dynamics result `name`
    /// with factor `k` of a `filament`, an id of the slot's list, or of the
    /// spool with a tag that is in it.
    pub(super) fn slot_keeps(&self, args: &Value) -> Result<Order, String> {
        let (unit, slot) = ids(args)?;
        let (model, m) = self.slot_printer(args)?;
        let id = needed(args, "filament")?;
        let preset = (self.slot_filaments(&model, &m, unit)?.into_iter()).find(|one| one.id == id);
        let tagged =
            tray(&m, unit, slot).is_some_and(|tray| tray.tagged() && tray.setting_id == id);
        if preset.is_none() && !tagged {
            return Err(tr("The filament must be selected."));
        }
        // The thousandths the reference keeps of it; none typed is no factor.
        let k = (args["k"].as_f64()).map_or(-1.0, |k| (k * 1000.0).round() / 1000.0);
        Ok(Order::Keep {
            unit,
            slot,
            new: bambu_pa::New {
                name: needed(args, "name")?.trim().to_owned(),
                k,
                filament: id.to_owned(),
                setting_id: preset.map(|own| own.setting_id).unwrap_or_default(),
            },
        })
    }

    /// The order of the page's `holds`: `filament` an id of the list and
    /// `color` "#RRGGBB"; without a filament the slot is cleared. `profile`
    /// is its "PA Profile"; of a spool with a tag it is all there is.
    pub(super) fn slot_holds(&self, args: &Value) -> Result<Order, String> {
        let (unit, slot) = ids(args)?;
        let mut profile = None;
        let filament = match args["filament"].as_str() {
            None => None,
            Some(id) => {
                let (model, m) = self.slot_printer(args)?;
                let held = tray(&m, unit, slot);
                if let Some(held) = held.filter(|tray| tray.tagged()) {
                    let choice = Self::slot_profile(&m, unit, &held.setting_id, args)?;
                    if let Some(choice) = choice {
                        return Ok(Order::Profile { unit, slot, choice });
                    }
                }
                profile = Self::slot_profile(&m, unit, id, args)?;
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
            profile,
        })
    }
}

fn ids(args: &Value) -> Result<(i64, i64), String> {
    let number = |key: &str| (args[key].as_i64()).ok_or(format!("{key} was not given"));
    Ok((number("unit")?, number("slot")?))
}
