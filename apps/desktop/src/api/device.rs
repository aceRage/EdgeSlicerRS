//! The Device page as the page asks for it (`crate::device`): which family
//! the project's printer is and what its page has (`device_info`), what it
//! shows now (`device_read`), and a command, asked first and then sent
//! (`device_command`).
//!
//! A Bambu Lab printer is the one picked among those added (UltraNet,
//! `bambu_lan`); any other is the project's printer through its connection
//! (`print_host`). Nothing is asked of a printer but when the page asks,
//! while Device is looked at. No answer holds a key or an access code.

use std::{collections::HashMap, sync::Mutex};

use serde_json::{Value, json};

use super::{Session, all_printers::BAMBU, lock, print_host::Chosen, snapmaker_account::CLOUD};
use crate::api::i18n::tr;
use crate::device::{self, Command};
use crate::hosts::{self, Connection, Http, snapmaker};
use edge_devices::desk::{Desk, Found, Reach};

/// The calls answered here.
pub(super) const JSON: [&str; 11] = [
    "device_info",
    "device_read",
    "device_command",
    "device_camera",
    "device_picture",
    "multiace_device",
    "device_files",
    "device_file_delete",
    "device_slot",
    "device_slot_profiles",
    "device_online",
];

/// The way to each printer and what is kept of it (`edge_devices::desk`),
/// and what only the app keeps.
#[derive(Default)]
pub(super) struct Devices {
    desk: Desk,
    /// "Storage"'s starts the person was asked about: the advice they
    /// read, by printer and file; one confirmation, one start
    /// (ElegooSdcpFiles.cpp `m_confirmed_plan`).
    pub(super) confirmed: Mutex<HashMap<String, String>>,
    /// What each printer of "Printers" last answered (`all_printers`).
    pub(super) board: Mutex<HashMap<String, super::all_printers::Known>>,
}

impl std::ops::Deref for Devices {
    type Target = Desk;

    fn deref(&self) -> &Desk {
        &self.desk
    }
}

/// The HMS files' name for a language (`de_DE` "de", `pt_BR` "pt-BR",
/// `zh_CN` "zh-cn").
fn hms_language(code: &str) -> String {
    match code {
        "pt_BR" => "pt-BR".into(),
        "pt_PT" => "pt-PT".into(),
        "zh_CN" => "zh-cn".into(),
        "zh_TW" => "zh-tw".into(),
        other => other.chars().take(2).collect(),
    }
}

impl Devices {
    /// What a print host shows now, as `device_read` answers it.
    pub(super) fn ask(&self, reach: Reach, refresh: bool) -> Value {
        self.answer(self.page(reach), refresh)
    }

    pub(super) fn answer(&self, found: Result<Option<Found>, String>, refresh: bool) -> Value {
        let offline =
            |error: String| json!({ "online": false, "said": tr("Offline"), "error": error });
        let found = match found {
            Ok(Some(found)) => found,
            Ok(None) => return json!({ "native": false }),
            Err(error) => return offline(error),
        };
        match self.read(&found, refresh) {
            Ok((caps, reading)) => json!({
                "printer": found.name,
                "caps": device::caps_json(&caps),
                "reading": device::reading_json(&reading),
            }),
            Err(silent) => {
                let mut answer = offline(silent.error);
                if let Some(caps) = &silent.caps {
                    answer["printer"] = json!(found.name);
                    answer["caps"] = device::caps_json(caps);
                }
                answer
            }
        }
    }
}

/// The `deviceId` of a printer of the Snapmaker account, where `device`
/// names one.
pub(super) fn cloud(args: &Value) -> Option<&str> {
    args.get("device")?.as_str()?.strip_prefix(CLOUD)
}

impl Session {
    /// The app ends: no printer is left with its camera running for it, or
    /// with a connection of the few it has.
    pub fn cameras_off(&self) {
        self.devices.end();
    }

    pub(super) fn device_json(&self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "device_info" => self.device_info(args),
            "device_read" => self.device_read(args),
            "device_command" => self.device_command(args),
            "multiace_device" => self.multiace_device(args),
            "device_camera" => {
                let found = self.found(args)?.ok_or_else(|| tr(device::NOT_HERE))?;
                found.device.camera(super::needed(args, "action")?, args)
            }
            // `{ picture }`: null for one that has gone.
            "device_picture" => {
                let found = self.found(args)?.ok_or_else(|| tr(device::NOT_HERE))?;
                let number = args.get("number").and_then(Value::as_u64);
                Ok(json!({ "picture": number.and_then(|n| found.device.picture(n)) }))
            }
            "device_files" => self.device_files(args),
            "device_slot" => self.device_slot(args),
            "device_slot_profiles" => self.device_slot_profiles(args),
            "device_online" => self.device_online(args),
            "device_file_delete" => self.device_file_delete(args),
            other => Err(format!("there is no call named {other}")),
        }
    }

    fn is_bambu_project(&self, args: &Value) -> Result<bool, String> {
        let state = lock(&self.state);
        let project = &state.projects[state.target(args)?];
        Ok(super::export::is_bambu(
            &project.choices,
            project.file.as_deref(),
        ))
    }

    /// The page of the project's printer, or why it has none (`Ok(None)`:
    /// a family without a native page; the printer's own page is shown).
    /// With `row`, that one of "Printers" instead, whatever the project.
    pub(super) fn found(&self, args: &Value) -> Result<Option<Found>, String> {
        let row = args.get("row").and_then(Value::as_str);
        if let Some(id) = cloud(args) {
            let (http, name) = self.snapmaker_printer(id)?;
            return Ok(Some(Found {
                device: Box::new(device::klipper::Klipper {
                    http,
                    u1: true,
                    monitors: self.devices.monitors.clone(),
                    pictures: self.devices.pictures.clone(),
                }),
                key: format!("{CLOUD}{id}"),
                name,
            }));
        }
        let bambu = match row.map(|row| row.strip_prefix(BAMBU)) {
            Some(Some(dev_id)) => Some(self.bambu_printer(&json!({ "dev_id": dev_id }))?),
            Some(None) => None,
            None if self.is_bambu_project(args)? => Some(self.bambu_printer(args)?),
            None => None,
        };
        if let Some(printer) = bambu {
            let hms_dir = lock(&self.state)
                .library
                .as_ref()
                .map(|library| library.dir().join("..").join("hms"));
            return Ok(Some(Found {
                device: Box::new(device::bambu::Bambu {
                    client: self.bambu.client.clone(),
                    dev_id: printer.dev_id.clone(),
                    hms_dir,
                    language: hms_language(super::i18n::current().code),
                }),
                key: format!("{BAMBU}{}", printer.dev_id),
                name: printer.name,
            }));
        }
        let chosen = match row {
            Some(row) => self.chosen_of_all(row)?,
            None => self.target(args)?.1,
        };
        self.page_of(&chosen)
    }

    /// The page of a print host: a device of any model, or a preset's own
    /// connection.
    fn page_of(&self, chosen: &Chosen) -> Result<Option<Found>, String> {
        self.devices.page(self.reach(chosen)?)
    }

    /// How a print host is asked, with its secrets (`with_secrets`, which
    /// may ask the person).
    pub(super) fn reach(&self, chosen: &Chosen) -> Result<Reach, String> {
        if chosen.connection.print_host.trim().is_empty() {
            return Err(tr(
                "Please set up your printer connection to view the device.",
            ));
        }
        Ok(Reach {
            // Two devices are never taken for one another, wherever they are.
            key: format!(
                "{}|{}|{}|{}",
                chosen.id().unwrap_or_default(),
                chosen.connection.host_type,
                chosen.connection.printer_model,
                chosen.connection.print_host.trim()
            ),
            name: chosen.name.clone(),
            connection: self.with_secrets(chosen)?,
            timeouts: self.hosts.timeouts,
        })
    }

    /// Which page the project's printer has: `{ native, family, printer }`;
    /// `native` false for a family drawn by the printer's own page alone.
    /// Asks the printer nothing, but which kind an "Octo/Klipper" host is.
    fn device_info(&self, args: &Value) -> Result<Value, String> {
        if let Some(id) = cloud(args) {
            let (_, name) = self.snapmaker_printer(id)?;
            return Ok(json!({ "native": true, "family": "u1", "printer": name }));
        }
        if self.is_bambu_project(args)? {
            return Ok(json!({ "native": true, "family": "bambu" }));
        }
        let Some(printer) = self.printer(args)? else {
            return Ok(json!({ "native": false, "family": null }));
        };
        let chosen = self.chosen(args, &printer)?;
        let connection = &chosen.connection;
        let family = match connection.host_type.as_str() {
            "octoprint" if snapmaker::is_u1(&connection.printer_model) => "u1",
            "octoprint" => "octo_klipper",
            "elegoolink" => "elegoo",
            "prusalink" | "prusaconnect" => "prusalink",
            "flashforge" => "flashforge",
            "crealityprint" => "creality",
            _ => {
                return Ok(
                    json!({ "native": false, "family": connection.host_type, "printer": chosen.name }),
                );
            }
        };
        Ok(json!({ "native": true, "family": family, "printer": chosen.name }))
    }

    /// Whether the printer's address answers at all: `{ online }`. For the
    /// list at Device's left, of the printers that are not looked at: one
    /// request for the address's own page, without its key (which may make
    /// the system ask the person), and none of the few control connections
    /// a Centauri Carbon has.
    fn device_online(&self, args: &Value) -> Result<Value, String> {
        let chosen = self.target(args)?.1;
        let mut print_host = hosts::kept::split_login(&chosen.connection.print_host).0;
        // Its interface is on a port of its own, and it has no page.
        if chosen.connection.host_type == "flashforge" {
            print_host = hosts::flashforge::address(&print_host).map_or(print_host, |at| at.base);
        }
        let connection = Connection {
            print_host,
            apikey: None,
            ..chosen.connection
        };
        let online = !connection.print_host.trim().is_empty()
            && Http::new(&connection, self.hosts.timeouts)
                .and_then(|http| http.get(""))
                .is_ok();
        Ok(json!({ "online": online }))
    }

    /// `{ caps, reading }`, or `{ online: false, error }` when the printer
    /// does not answer (the page keeps the last caps then). `refresh` asks
    /// what the printer has again, and one of the account's at once,
    /// however often it was tried before.
    fn device_read(&self, args: &Value) -> Result<Value, String> {
        let refresh = args.get("refresh").and_then(Value::as_bool) == Some(true);
        if let (true, Some(id)) = (refresh, cloud(args)) {
            self.snapmaker_afresh(id);
        }
        Ok(self.devices.answer(self.found(args), refresh))
    }

    /// A command: without `confirmed` the question to ask (`{ confirm }`),
    /// or why it cannot be done (an error); with it, checked again against
    /// what the printer does now and sent (`{ sent }`). The lamp is not
    /// asked about: it is switched at once, as the reference's button does.
    fn device_command(&self, args: &Value) -> Result<Value, String> {
        let mut command = match args["action"].as_str() {
            // What a slot holds is said with a filament preset's own, or
            // with one the printer's family lists itself.
            Some("holds") => match self.found(args)?.and_then(|found| found.device.holds(args)) {
                Some(own) => own?,
                None => Command::Bambu(self.slot_holds(args)?),
            },
            Some("keep_profile") => Command::Bambu(self.slot_keeps(args)?),
            _ => device::command_of(args)?,
        };
        let found = self.found(args)?.ok_or_else(|| tr(device::NOT_HERE))?;
        let caps = match self.devices.known(&found) {
            Some(caps) => caps,
            None => found.device.caps()?,
        };
        let reading = found.device.read(&caps)?;
        let confirm = match &command {
            Command::Bambu(order) => found.device.ask(order, &found.name)?,
            _ => device::gate(&mut command, &caps, &reading, &found.name)?,
        };
        let asks = !matches!(command, Command::Light(_));
        if asks && args.get("confirmed").and_then(Value::as_bool) != Some(true) {
            return Ok(json!({ "confirm": confirm.json() }));
        }
        found.device.command(&caps, &command)?;
        if let Some(row) = args.get("row").and_then(Value::as_str) {
            self.told(row);
        }
        Ok(json!({ "sent": args["action"] }))
    }

    /// The printer's files of a `kind` (Bambu's "Storage", section 15 of
    /// ULTRANET_BRIDGE.md): `{ files: [{ name, path, time, size }] }`.
    fn device_files(&self, args: &Value) -> Result<Value, String> {
        let found = self.found(args)?.ok_or_else(|| tr(device::NOT_HERE))?;
        let files = found.device.files(super::needed(args, "kind")?)?;
        Ok(json!({
                   "files": files
                       .iter()
                       .map(|f| json!({
        "name": f.name, "path": f.path, "time": f.time, "size": f.size,
        "url": f.url, "length": f.length, "picture": f.picture,
        }))
                       .collect::<Vec<_>>(),
               }))
    }

    /// "Delete" in Bambu's "Storage": without `confirmed` the reference's
    /// question (MediaFilePanel.cpp l.580); with it, the file deleted.
    fn device_file_delete(&self, args: &Value) -> Result<Value, String> {
        let path = super::needed(args, "path")?;
        let found = self.found(args)?.ok_or_else(|| tr(device::NOT_HERE))?;
        if args.get("confirmed").and_then(Value::as_bool) != Some(true) {
            let name = path.rsplit('/').next().unwrap_or(path);
            let confirm = device::Confirm {
                title: tr("Delete file"),
                lines: vec![crate::api::i18n::fill(
                    &tr("Do you want to delete the file '%s' from printer?"),
                    &[&name],
                )],
                ok: tr("Delete"),
            };
            return Ok(json!({ "confirm": confirm.json() }));
        }
        found.device.delete_file(path)?;
        Ok(json!({ "deleted": path }))
    }
}

#[cfg(test)]
#[path = "device_tests.rs"]
pub(super) mod tests;
