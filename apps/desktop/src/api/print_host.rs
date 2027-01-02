//! Sending a plate to a printer, as the page asks for it: the printer's
//! connection ("Physical Printer", PhysicalPrinterDialog.cpp), "Test",
//! "Send G-code to printer host" ("Upload", "Upload and Print"), the
//! "Print host upload queue", and the files on the printer for the Device
//! tab. The requests themselves are made by `crate::hosts`.
//!
//! The printers of a model are kept as its devices (`hosts::kept`,
//! "Devices": PrintHostDevicesDialog.cpp); a model with none uses the
//! preset's own connection (`print_host` and the rest, which forty-seven
//! vendor presets carry). Every call here that reaches a printer takes
//! `device`, the one meant; without it, it is the one last used. One that
//! is not in the list any more is an error, never another printer. The key,
//! and a user and password in an address, are never answered, only whether
//! there are any.

use std::sync::Arc;

use edge_config::Settings;
use serde_json::{Value, json};

use edge_engine::PrintAction;

use super::print_history::{Way, plain_name, way_to};
use super::sent::Carried;
use super::{Session, device::cloud, lock, needed, snapmaker_account::CLOUD};
use crate::api::i18n::tr;
use crate::hosts::{
    self, Connection, HOST_TYPES, Options, Toolhead, Upload, creality, creality_search, elegoo,
    flashforge,
    kept::{self, Device, Held},
    sdcp_files,
    snapmaker::{self, FileFilament},
};
use edge_devices::words::fill;

/// The calls answered here.
pub(super) const JSON: [&str; 17] = [
    "print_host",
    "print_host_set",
    "print_host_pick",
    "print_host_test",
    "print_host_search",
    "print_send_name",
    "print_send",
    "print_queue",
    "print_cancel",
    "print_queue_clear",
    "printer_files",
    "printer_file_delete",
    "printer_file_print",
    "printer_toolheads",
    "printer_status",
    "printer_file_check",
    "printer_file_thumbnail",
];

/// The printer a project is on, as far as sending is concerned.
pub(super) struct Printer {
    /// The preset's name (or the name a project's own printer was saved
    /// under): what its connection is kept by.
    pub(super) name: String,
    pub(super) settings: Arc<Settings>,
}

impl Printer {
    fn text(&self, key: &str) -> String {
        self.settings
            .text(key)
            .unwrap_or_default()
            .trim()
            .to_owned()
    }

    pub(super) fn model(&self) -> String {
        self.text("printer_model")
    }

    /// The preset's own connection.
    fn preset(&self) -> Connection {
        let host_type = self.text("host_type");
        Connection {
            // The reference's default (PrintConfig.cpp, `host_type`).
            host_type: if host_type.is_empty() {
                "octoprint".into()
            } else {
                host_type
            },
            print_host: self.text("print_host"),
            print_host_webui: self.text("print_host_webui"),
            printhost_cafile: self.text("printhost_cafile"),
            apikey: Some(self.text("printhost_apikey")).filter(|key| !key.is_empty()),
            serial: self.text("flashforge_serial_number"),
            printer_model: self.model(),
        }
    }
}

/// The printer a call is about: one of its model's devices, or none and the
/// connection is the preset's own.
pub(super) struct Chosen {
    /// Without a device's key and login (`Session::with_secrets`).
    pub(super) connection: Connection,
    pub(super) device: Option<Device>,
    /// What to call it: the device's name, else the preset's.
    pub(super) name: String,
    /// A printer of the Snapmaker account, by its `deviceId`; then there is
    /// neither a device nor an address.
    pub(super) cloud: Option<String>,
}

impl Chosen {
    /// The id its jobs and its kept facts go by.
    pub(super) fn id(&self) -> Option<String> {
        match &self.cloud {
            Some(id) => Some(format!("{CLOUD}{id}")),
            None => self.device.as_ref().map(|device| device.id.clone()),
        }
    }
}

/// A device's connection, without its secrets.
pub(super) fn connection_of(device: &Device) -> Connection {
    Connection {
        host_type: if device.host_type.is_empty() {
            "octoprint".into()
        } else {
            device.host_type.clone()
        },
        print_host: device.print_host.clone(),
        print_host_webui: device.print_host_webui.clone(),
        printhost_cafile: device.printhost_cafile.clone(),
        apikey: None,
        serial: device.serial.clone(),
        printer_model: device.printer_model.clone(),
    }
}

/// The filaments a slice prints in (from 0), by the numbers its G-code has
/// for them: also one only a support, a raft, a brim or a change at a layer
/// is laid in, which the plate's objects do not name. A printer is told of
/// each, or it would print one from whatever toolhead has its number.
pub(super) fn printed_in(sliced: &edge_engine::Sliced) -> Vec<usize> {
    let mut slots: Vec<usize> = (sliced.used.iter())
        .filter(|filament| **filament > 0)
        .map(|filament| filament - 1)
        .collect();
    slots.sort_unstable();
    slots.dedup();
    slots
}

/// Whether a printer preset has more tools than nozzles, which a multiACE
/// feeds (ToolSlots.cpp `has_virtual_tools`).
pub(super) fn has_virtual_tools(settings: &edge_config::Settings) -> bool {
    let tools = |key: &str| settings.texts(key).map_or(0, <[_]>::len);
    tools("physical_extruder_map") > tools("nozzle_diameter")
}

/// A plate for a multiACE that prints on T4 or up: no toolhead map reaches
/// those tools (MultiAceSendDialog.cpp: "tools T0-T3 only"), so it is refused
/// here, where the reference's own dialog leaves it to the person. On a plain
/// U1 a filament past the fourth is put on a toolhead like any other, as the
/// reference does.
fn past_the_toolheads(file: &[FileFilament], settings: &edge_config::Settings) -> Option<String> {
    if !has_virtual_tools(settings) {
        return None;
    }
    let past = (file.iter()).find(|f| f.used && f.index >= snapmaker::TOOLHEADS)?;
    Some(format!(
        "Filament {} prints on tool T{}, which only multiACE can load: use \"Send to multiACE\".",
        past.number, past.index
    ))
}

/// Why a mapping cannot be sent, in the reference's order: a filament
/// without a toolhead or on one the printer has not got, a nozzle it was not
/// sliced for (which `force` does not cover), an empty toolhead.
fn send_problem(
    file: &[FileFilament],
    mapping: &[i32],
    heads: &[Toolhead],
    printer: &str,
    force: bool,
    settings: &edge_config::Settings,
) -> Option<String> {
    let problem = |force| snapmaker::mapping_problem(file, mapping, heads, printer, force);
    past_the_toolheads(file, settings)
        .or_else(|| problem(true))
        .or_else(|| snapmaker::nozzle_problem(file, mapping, heads))
        .or_else(|| problem(force))
}

/// What the sliced file says about nozzles, filled in
/// ([`snapmaker::apply_sliced_nozzles`]).
pub(super) fn apply_sliced_nozzles(
    filaments: &mut [FileFilament],
    heads: &mut [Toolhead],
    settings: &edge_config::Settings,
) {
    let texts = |key: &str| settings.texts(key).unwrap_or_default();
    let (sizes, flows) = (texts("nozzle_diameter"), texts("filament_volume_type"));
    // The file's filaments are numbered by its tools, each a nozzle; with
    // more of them than nozzles, the one it was sliced on.
    snapmaker::apply_sliced_nozzles(filaments, heads, sizes, flows, |filament| {
        edge_config::variants::process_extruder(settings, sizes.len(), filament)
    });
}

/// The file's filaments, each with its colour and type and whether the
/// print uses it (RemoteSend.cpp `file_filaments_of`).
pub(super) fn file_filaments(sliced: &edge_engine::Sliced) -> Vec<FileFilament> {
    let used = printed_in(sliced);
    let texts = |key: &str| sliced.settings.texts(key).unwrap_or_default();
    let (colours, types) = (texts("filament_colour"), texts("filament_type"));
    let count = (colours.len().max(types.len())).max(used.last().map_or(0, |last| last + 1));
    (0..count)
        .map(|index| FileFilament {
            index,
            number: super::filament_of(sliced, index + 1),
            color: colours.get(index).cloned().unwrap_or_default(),
            filament_type: types.get(index).cloned().unwrap_or_default(),
            used: used.contains(&index),
            ..FileFilament::default()
        })
        .collect()
}

impl Session {
    pub(super) fn print_host_json(
        self: &Arc<Self>,
        name: &str,
        args: &Value,
    ) -> Result<Value, String> {
        match name {
            "print_host" => self.print_host(args),
            "print_host_set" => self.print_host_set(args),
            "print_host_pick" => self.print_host_pick(args),
            "print_host_test" => self.print_host_test(args),
            "print_host_search" => self.print_host_search(args),
            "print_send_name" => self.print_send_name(args),
            "print_send" => self.print_send(args),
            "print_queue" => Ok(self.hosts.queue.listing()),
            "print_cancel" => {
                let id = args
                    .get("id")
                    .and_then(Value::as_u64)
                    .ok_or("id was not given")?;
                self.hosts.queue.cancel(id as u32)?;
                Ok(self.hosts.queue.listing())
            }
            "print_queue_clear" => {
                self.hosts.queue.clear_done();
                Ok(self.hosts.queue.listing())
            }
            "printer_files" => self.printer_files(args),
            "printer_file_delete" => self.printer_file_delete(args),
            "printer_file_check" => self.printer_file_check(args),
            "printer_toolheads" => self.printer_toolheads(args),
            "printer_status" => self.printer_status(args),
            "printer_file_thumbnail" => self.printer_file_thumbnail(args),
            "printer_file_print" => self.printer_file_print(args),
            other => Err(format!("there is no call named {other}")),
        }
    }

    pub(super) fn printer(&self, args: &Value) -> Result<Option<Printer>, String> {
        let (choices, file) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            (project.choices.clone(), project.file.clone())
        };
        let Some((_, settings)) = self.printer_of(&choices, file.as_deref())? else {
            return Ok(None);
        };
        let name = if choices.from_presets {
            choices.machine.clone()
        } else {
            settings.text("printer_settings_id").map(str::to_owned)
        };
        Ok(name
            .filter(|name| !name.is_empty())
            .map(|name| Printer { name, settings }))
    }

    /// The device a call is about: `device` of its arguments, else the one
    /// in force for the printer, else none and the preset's connection.
    /// Asks no store for a secret.
    pub(super) fn chosen(&self, args: &Value, printer: &Printer) -> Result<Chosen, String> {
        let model = printer.model();
        if let Some(id) = cloud(args) {
            if !snapmaker::is_u1(&model) {
                return Err("The project is not for a Snapmaker U1.".into());
            }
            return Ok(Chosen {
                connection: Connection {
                    host_type: "octoprint".into(),
                    printer_model: model,
                    ..Connection::default()
                },
                device: None,
                name: self.snapmaker_name(id)?,
                cloud: Some(id.to_owned()),
            });
        }
        let key = kept::model_key(&model, &printer.name);
        let device = {
            let mut kept = lock(&self.hosts.kept);
            kept.adopt(&printer.name, &model);
            match args.get("device").and_then(Value::as_str) {
                Some(id) => Some(
                    (kept.devices(&key).iter().find(|device| device.id == id))
                        .cloned()
                        .ok_or("That printer is not in the list of devices any more.")?,
                ),
                None => kept.chosen(&key, &printer.name).cloned(),
            }
        };
        Ok(match device {
            Some(device) => Chosen {
                connection: Connection {
                    printer_model: model,
                    ..connection_of(&device)
                },
                name: device.shown().to_owned(),
                device: Some(device),
                cloud: None,
            },
            None => Chosen {
                connection: printer.preset(),
                device: None,
                name: printer.name.clone(),
                cloud: None,
            },
        })
    }

    /// A device's key and login, from the store (which may ask the person,
    /// once a run); those an older build kept are moved there first.
    pub(super) fn device_secrets(&self, device: &Device) -> Result<Held, String> {
        if !device.has_key && !device.has_login {
            return Ok(Held::default());
        }
        if device.old.is_some() {
            let old = lock(&self.hosts.kept).old_held(device);
            // Where it cannot be moved it is used from where it is.
            if self.keep_secrets(&device.id, &old).is_ok() {
                let _ = lock(&self.hosts.kept).moved(&device.id);
            }
            return Ok(old);
        }
        let mut store = lock(&self.bambu.kept);
        let mut read = |there: bool, id: String| {
            if there {
                store.host_secret(&id)
            } else {
                Ok(None)
            }
        };
        Ok(Held {
            key: read(device.has_key, kept::key_id(&device.id))?,
            login: read(device.has_login, kept::login_id(&device.id))?,
        })
    }

    /// Puts a device's secrets in the store.
    fn keep_secrets(&self, id: &str, held: &Held) -> Result<(), String> {
        let mut store = lock(&self.bambu.kept);
        store.set_host_secret(&kept::key_id(id), held.key.as_deref())?;
        store.set_host_secret(&kept::login_id(id), held.login.as_deref())
    }

    /// The connection as a host is handed it, its secrets with it.
    pub(super) fn with_secrets(&self, chosen: &Chosen) -> Result<Connection, String> {
        let mut connection = chosen.connection.clone();
        if let Some(device) = &chosen.device {
            let held = self.device_secrets(device)?;
            connection.print_host = kept::with_login(&connection.print_host, held.login.as_deref());
            connection.apikey = held.key;
        }
        Ok(connection)
    }

    /// The project's printer and the device meant.
    pub(super) fn target(&self, args: &Value) -> Result<(Printer, Chosen), String> {
        let printer = self
            .printer(args)?
            .ok_or("No printer is chosen for the project.")?;
        let chosen = self.chosen(args, &printer)?;
        Ok((printer, chosen))
    }

    /// Where the printers of this one's model are, the one picked first,
    /// then the preset's own address.
    pub(super) fn known_addresses(&self, printer: &Printer, own: &str) -> Vec<String> {
        let kept = lock(&self.hosts.kept);
        let key = kept::model_key(&printer.model(), &printer.name);
        let last = kept.last_used(&key).map(|device| device.print_host.clone());
        (last.into_iter())
            .chain([kept::split_login(own).0])
            .chain((kept.devices(&key).iter()).map(|device| device.print_host.clone()))
            .collect()
    }

    /// The host for the project's printer.
    pub(super) fn host(&self, args: &Value) -> Result<Box<dyn hosts::Host>, String> {
        let (_, chosen) = self.target(args)?;
        self.host_of(&chosen)
    }

    /// The host for a printer chosen, with its secrets.
    fn host_of(&self, chosen: &Chosen) -> Result<Box<dyn hosts::Host>, String> {
        match &chosen.cloud {
            Some(id) => Ok(Box::new(self.snapmaker_host(id)?)),
            None => hosts::make(&self.with_secrets(chosen)?, self.hosts.timeouts),
        }
    }

    /// `{ multiace, multiace_addresses, printer, model, from ("kept", "preset"), device (its id),
    /// target (what to call the printer), devices [{ id, name, shown,
    /// print_host, host_type, host_label, last_used, .. }], connection {
    /// host_type, print_host, print_host_webui, printhost_cafile,
    /// has_api_key, has_login },
    /// host_types [{ value, label, built }], built, can_send, can_start,
    /// device_url, route, offers { elegoo, unload }, bed_in_force, problem }`.
    fn print_host(&self, args: &Value) -> Result<Value, String> {
        let problem = lock(&self.hosts.kept).problem.clone();
        // A Bambu Lab printer: the print button offers "Send to Bambu
        // Connect" (MainFrame.cpp `available_print_actions`).
        let bambu = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            super::export::is_bambu(&project.choices, project.file.as_deref())
        };
        let host_types: Vec<Value> = HOST_TYPES
            .iter()
            .map(|(value, label, built)| json!({ "value": value, "label": label, "built": built }))
            .collect();
        let Some(printer) = self.printer(args)? else {
            return Ok(
                json!({ "printer": null, "host_types": host_types, "problem": problem, "bambu": bambu }),
            );
        };
        let chosen = self.chosen(args, &printer)?;
        let connection = &chosen.connection;
        let model = printer.model();
        let key = kept::model_key(&model, &printer.name);
        let devices: Vec<Value> = {
            let kept = lock(&self.hosts.kept);
            let last = kept.last_used(&key).map(|device| device.id.clone());
            (kept.devices(&key).iter())
                .map(|device| device_json(device, last.as_ref() == Some(&device.id)))
                .collect()
        };
        let (address, login) = kept::split_login(&connection.print_host);
        let built = HOST_TYPES
            .iter()
            .any(|(key, _, built)| *built && *key == connection.host_type);
        let far = chosen.cloud.is_some();
        let has_key =
            (chosen.device.as_ref()).map_or(connection.apikey.is_some(), |device| device.has_key);
        let made = if far {
            self.host_of(&chosen)
        } else {
            // Whether there is a key is known without asking the store for it.
            let kept = has_key.then(|| "kept".to_owned());
            let apikey = connection.apikey.clone().or(kept);
            hosts::make(
                &Connection {
                    apikey,
                    ..connection.clone()
                },
                self.hosts.timeouts,
            )
        };
        let route = match connection.host_type.as_str() {
            "octoprint" if snapmaker::is_u1(&model) => "snapmaker",
            other => other,
        };
        // The Centauri Carbon's own options (PrintHostDialogs.cpp l.2710
        // asks for its `model_id`, which a printer preset does not carry
        // here: its `printer_model` says the same).
        let elegoo = connection.host_type == "elegoolink"
            && model.to_lowercase().starts_with("elegoo centauri")
            && !elegoo::is_cc2(&model);
        // "Unload filaments after print", for Snapmaker's tool changers
        // (Plater.cpp l.27495), ticked as the preset says.
        let unload = (route == "snapmaker").then(|| {
            json!({ "default": printer.settings.flag("unload_filaments_at_end").ok().flatten().unwrap_or(false) })
        });
        // Tools that multiACE feeds: the plate goes to its inbox first
        // (Plater.cpp `send_gcode_legacy`, `has_virtual_tools`).
        let multiace = !far && route == "snapmaker" && has_virtual_tools(&printer.settings);
        Ok(json!({
            "multiace": multiace,
            // Where it may be: the last printer used first, no cloud's.
            "multiace_addresses": if multiace {
                super::multiace_sync::addresses("", self.known_addresses(&printer, &connection.print_host))
            } else {
                Vec::new()
            },
            "printer": printer.name,
            "model": model,
            "from": if chosen.device.is_some() { "kept" } else { "preset" },
            "device": chosen.id(),
            "account": far,
            "target": chosen.name,
            "devices": devices,
            "connection": {
                "host_type": connection.host_type,
                "print_host": address,
                "print_host_webui": kept::split_login(&connection.print_host_webui).0,
                "printhost_cafile": connection.printhost_cafile,
                "serial": connection.serial,
                "has_api_key": has_key,
                "has_login": (chosen.device.as_ref())
                    .map_or(login.is_some(), |device| device.has_login),
            },
            "host_types": host_types,
            "built": built,
            "can_send": made.is_ok(),
            "why_not": made.as_ref().err(),
            "can_start": made.as_ref().is_ok_and(|host| host.can_start()),
            // Storage (PrinterStorage.cpp `target_for_host`): Moonraker's
            // file API for "Octo/Klipper"; else the reference's reason.
            "storage": matches!(route, "snapmaker" | "octoprint")
                || (route == "elegoolink" && sdcp_files::is_cc1(&model))
                || matches!(route, "flashforge" | "crealityprint"),
            // A Flashforge printer has no command that deletes one, and no
            // page of its own; a Creality's is not known.
            "storage_delete": !matches!(route, "flashforge" | "crealityprint"),
            "page": route != "flashforge",
            "storage_reason": storage_reason(&connection.host_type, &model),
            // The U1's toolhead map; the printer's state in Device.
            "toolheads": route == "snapmaker",
            "status": matches!(route, "snapmaker" | "octoprint"),
            // The native Device page (src/device): a U1, and a Klipper or an
            // OctoPrint behind "Octo/Klipper".
            "native": matches!(route, "snapmaker" | "octoprint")
                || matches!(
                    route,
                    "elegoolink" | "prusalink" | "prusaconnect" | "flashforge" | "crealityprint"
                ),
            "device_url": hosts::device_url(connection),
            "route": route,
            "offers": {
                "elegoo": elegoo, "unload": unload,
                "flashforge": route == "flashforge", "creality": route == "crealityprint",
            },
            "problem": problem,
            "bambu": bambu,
        }))
    }

    /// The fields of a connection as the page sends them, over `base`.
    fn typed(args: &Value, base: &Connection) -> Connection {
        let field = |key: &str, was: &str| {
            args.get(key)
                .and_then(Value::as_str)
                .map_or_else(|| was.to_owned(), |text| text.trim().to_owned())
        };
        Connection {
            host_type: field("host_type", &base.host_type),
            print_host: field("print_host", &base.print_host),
            print_host_webui: field("print_host_webui", &base.print_host_webui),
            printhost_cafile: field("printhost_cafile", &base.printhost_cafile),
            apikey: match args.get("apikey") {
                Some(Value::String(key)) => Some(key.clone()).filter(|key| !key.is_empty()),
                Some(Value::Null) => None,
                _ => base.apikey.clone(),
            },
            serial: field("serial", &base.serial),
            printer_model: base.printer_model.clone(),
        }
    }

    /// The connection a call starts from, and the device it is about: with
    /// `add` a new one, of the kind in force and without another printer's
    /// address or key; else the one `chosen`.
    fn base(
        &self,
        args: &Value,
        printer: &Printer,
    ) -> Result<(Connection, Option<Device>), String> {
        let chosen = self.chosen(args, printer)?;
        if args.get("add").and_then(Value::as_bool) == Some(true) {
            let blank = Connection {
                host_type: chosen.connection.host_type,
                printer_model: chosen.connection.printer_model,
                ..Connection::default()
            };
            return Ok((blank, None));
        }
        Ok((chosen.connection, chosen.device))
    }

    /// The user and password of an address as typed: those typed in it;
    /// none typed keeps what is kept while the address is the same one.
    fn typed_login(typed: &str, base: &Connection, kept: Option<String>) -> Option<String> {
        let same = || kept::normal_address(typed) == kept::normal_address(&base.print_host);
        kept::split_login(typed)
            .1
            .or_else(|| kept.filter(|_| same()))
    }

    /// Saves a device of the project's printer: the one `device` names, a
    /// new one with `add`, else the one in force (with none, the first).
    /// The fields given are as typed, `name` what to call it, `apikey` a new
    /// key ("" or null to clear it, left out to keep it). With `forget` the
    /// device is taken out of the list; a model without one goes back to
    /// the preset's connection.
    fn print_host_set(&self, args: &Value) -> Result<Value, String> {
        let printer = self
            .printer(args)?
            .ok_or("No printer is chosen for the project.")?;
        let shown = json!({ "project": args["project"] });
        let (base, device) = self.base(args, &printer)?;
        if args.get("forget").and_then(Value::as_bool) == Some(true) {
            if let Some(device) = device {
                lock(&self.hosts.kept).remove(&device.id)?;
                if device.old.is_none() && (device.has_key || device.has_login) {
                    self.keep_secrets(&device.id, &Held::default())?;
                }
            }
            return self.print_host(&shown);
        }
        let typed = Self::typed(args, &base);
        if !HOST_TYPES.iter().any(|(key, _, _)| *key == typed.host_type) {
            return Err(format!("{} is not a host type", typed.host_type));
        }
        if !typed.print_host.is_empty() {
            hosts::Address::parse(&typed.print_host)?;
        }
        let webui = kept::split_login(&typed.print_host_webui).0;
        if !webui.is_empty() {
            hosts::Address::parse(&webui)?;
        }
        let key = kept::model_key(&printer.model(), &printer.name);
        let add = args.get("add").and_then(Value::as_bool) == Some(true);
        let name = args.get("name").and_then(Value::as_str).map(str::trim);
        let mut saved = Device {
            name: match (&device, name) {
                (_, Some(name)) => name.to_owned(),
                (Some(device), None) => device.name.clone(),
                // The connection given without a list: named by its preset,
                // as the reference takes over a preset's own.
                (None, None) if !add => printer.name.clone(),
                (None, None) => String::new(),
            },
            host_type: typed.host_type.clone(),
            print_host: kept::split_login(&typed.print_host).0,
            print_host_webui: webui,
            printhost_cafile: typed.printhost_cafile.clone(),
            printer_model: printer.model(),
            serial: typed.serial.clone(),
            ..device.clone().unwrap_or_default()
        };
        if device.is_none() {
            saved.id = lock(&self.hosts.kept).new_id();
        }
        lock(&self.hosts.kept).check(&key, &saved)?;
        // The secrets are read only where one of them changes.
        let typed_login = kept::split_login(&typed.print_host).1.is_some();
        let moved_away = saved.has_login
            && Self::typed_login(&typed.print_host, &base, Some("".into())).is_none();
        if device.is_none() || args.get("apikey").is_some() || typed_login || moved_away {
            let was = match &device {
                Some(device) => self.device_secrets(device)?,
                // Saved for the first time: the preset's own come with it.
                None => Held {
                    key: base.apikey.clone(),
                    login: kept::split_login(&base.print_host).1,
                },
            };
            let held = Held {
                key: match args.get("apikey") {
                    Some(Value::String(key)) => Some(key.clone()).filter(|key| !key.is_empty()),
                    Some(Value::Null) => None,
                    _ => was.key.clone(),
                },
                login: Self::typed_login(&typed.print_host, &base, was.login.clone()),
            };
            if held != was || device.is_none() && held != Held::default() {
                self.keep_secrets(&saved.id, &held)?;
                if device.is_some() {
                    lock(&self.hosts.kept).moved(&saved.id)?;
                }
                saved.old = None;
            } else if let Some((_, now)) = lock(&self.hosts.kept).find(&saved.id) {
                // `held` may have moved them.
                saved.old = now.old.clone();
            }
            saved.has_key = held.key.is_some();
            saved.has_login = held.login.is_some();
        }
        lock(&self.hosts.kept).put(&key, saved)?;
        self.print_host(&shown)
    }

    /// "Printer:" in Device: the device its page, the next send and a sync
    /// start with (`PrinterWebView::load_picked_device`, which remembers it
    /// as the last used).
    fn print_host_pick(&self, args: &Value) -> Result<Value, String> {
        needed(args, "device")?;
        let (printer, chosen) = self.target(args)?;
        self.used(&printer, &chosen)?;
        self.print_host(&json!({ "project": args["project"] }))
    }

    fn used(&self, printer: &Printer, chosen: &Chosen) -> Result<(), String> {
        // The last used of the account's is not kept: it may leave it.
        let Some(id) = chosen.id().filter(|_| chosen.cloud.is_none()) else {
            return Ok(());
        };
        let key = kept::model_key(&printer.model(), &printer.name);
        lock(&self.hosts.kept).used(&key, &printer.name, &id)
    }

    /// "Test": the connection as typed (what is not given is as saved), of
    /// `device`, or with `add` of one not saved yet. `{ ok, message }`, the
    /// message the reference's.
    fn print_host_test(&self, args: &Value) -> Result<Value, String> {
        let printer = self
            .printer(args)?
            .ok_or("No printer is chosen for the project.")?;
        let (base, device) = self.base(args, &printer)?;
        let mut connection = Self::typed(args, &base);
        let held = match &device {
            Some(device) => self.device_secrets(device)?,
            None => Held {
                key: base.apikey.clone(),
                login: kept::split_login(&base.print_host).1,
            },
        };
        if args.get("apikey").is_none() {
            connection.apikey = held.key;
        }
        let login = Self::typed_login(&connection.print_host, &base, held.login);
        connection.print_host = kept::with_login(
            &kept::split_login(&connection.print_host).0,
            login.as_deref(),
        );
        let host = match hosts::make(&connection, self.hosts.timeouts) {
            Ok(host) => host,
            Err(why) => return Ok(json!({ "ok": false, "message": why })),
        };
        Ok(match host.test() {
            Ok(()) => json!({ "ok": true, "message": host.test_ok() }),
            Err(reason) => json!({ "ok": false, "message": host.test_failed(&reason) }),
        })
    }

    /// "Browse ..." for a Flashforge printer, or with `host_type` a
    /// Creality one (PhysicalPrinterDialog.cpp): the network is asked once,
    /// now: `{ printers: [{ name, address, serial, model, cfs }] }`.
    fn print_host_search(&self, args: &Value) -> Result<Value, String> {
        if args["host_type"] == "crealityprint" {
            let found = creality_search::search(
                creality_search::place(),
                creality_search::SEARCH_TIME,
                self.hosts.timeouts,
            )?;
            return Ok(json!({
                "printers": found.iter().map(|one| json!({
                    "name": one.name, "address": one.address, "model": one.model, "cfs": one.cfs,
                })).collect::<Vec<_>>(),
                "nobody": tr("No Creality printers were discovered on the local network."),
            }));
        }
        let found = flashforge::search(flashforge::place(), flashforge::SEARCH_EVERY)?;
        Ok(json!({
            "printers": found.iter().map(|one| json!({
                "name": one.name, "address": one.address, "serial": one.serial, "model": one.model,
            })).collect::<Vec<_>>(),
            "nobody": tr("No Flashforge printers were discovered on the local network."),
        }))
    }

    /// The plate as the sliced file a Flashforge printer takes
    /// (`Plater::send_gcode_legacy`, `use_3mf`): its bytes, what Print
    /// History keeps of it, and the notes of its pictures.
    fn sliced_for_sending(
        &self,
        args: &Value,
        done: &Arc<super::Done>,
        name: &str,
    ) -> Result<SlicedFile, String> {
        let ready = self.sliced_project(args, false)?;
        // The sliced file is of the plate shown.
        if !ready.plates().iter().any(|(_, one)| Arc::ptr_eq(one, done)) {
            return Err("Show the plate that is to be sent first.".into());
        }
        let folder = super::bambu_lan::bambu_folder()?;
        let path = folder.join(flashforge::clean_name(name));
        let written = (|| {
            let saving = self.saving(&ready.choices, Some(&ready.file))?;
            let pictures = super::export::pictures(args)?;
            let drawn = super::gcode_pictures::Drawn::of(args)?;
            let (_, notes) = ready.write(&path, saving, false, pictures, &drawn)?;
            let data = std::fs::read(&path).map_err(|error| error.to_string())?;
            let carried = self.sent_store().and_then(|_| Carried::passing(&path));
            Ok(SlicedFile {
                data,
                carried,
                notes,
            })
        })();
        // The folder is this send's own, with the one file in it.
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir(&folder);
        written
    }

    /// The name "Send G-code to printer host" offers: the printer's
    /// `filename_format` for the project, as the reference fills it in
    /// for this dialog (Plater.cpp `prepare_upload_filename_for_dialog`).
    /// "Export G-code file" offers the same (`Plater::export_gcode`,
    /// `BackgroundSlicingProcess::output_filepath_for_project`), here with
    /// the plate's number where there are several (`export: true`), so
    /// that one plate's file does not take another's place.
    fn print_send_name(&self, args: &Value) -> Result<Value, String> {
        if args["export"] == true {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            // A G-code file opened is written again as it is.
            if !project.printed.is_empty() {
                return Ok(json!({ "name": format!("{}.gcode", project.name) }));
            }
        }
        let (done, plate) = self.done(args)?;
        let project_name = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            // A project that is no file yet goes by its first object
            // (`PrintBase::output_filepath` without a path).
            let first = (project.file.as_ref())
                .filter(|file| file.path.is_none() && !file.model.objects().is_empty())
                .map(|file| super::name_from_path(&file.model.name_of(0)));
            let name = first.unwrap_or_else(|| project.name.clone());
            let plates = (project.file.as_ref()).map_or(0, |file| file.model.plates().len());
            match plate {
                Some(plate) if plates > 1 && args["export"] == true => {
                    format!("{name}_plate_{plate}")
                }
                _ => name,
            }
        };
        let initial = self
            .plate_filaments(args, plate)?
            .first()
            .copied()
            .unwrap_or(0);
        // Its number in the sliced settings, where it is on another tool.
        let initial = (done.sliced.tools.as_ref())
            .and_then(|tools| tools.get(initial).copied())
            .unwrap_or(initial);
        Ok(
            json!({ "name": upload_name(&done.sliced.settings, &project_name, done.gcode.as_ref().ok().map(|g| g.summary.seconds), initial) }),
        )
    }

    /// The filaments a plate prints in, from 0.
    pub(super) fn plate_filaments(
        &self,
        args: &Value,
        plate: Option<u32>,
    ) -> Result<Vec<usize>, String> {
        let state = lock(&self.state);
        let project = &state.projects[state.target(args)?];
        let Some(file) = project.file.as_deref() else {
            return Ok(Vec::new());
        };
        let on_plate = plate
            .and_then(|plate| file.plates.iter().find(|info| info.id == plate))
            .map(|info| info.filaments.clone())
            .unwrap_or_else(|| file.used.clone());
        Ok(on_plate
            .into_iter()
            .filter(|n| *n > 0)
            .map(|n| n - 1)
            .collect())
    }

    /// "Upload" (`start` false) or "Upload and Print": the plate's G-code,
    /// the very bytes "Export G-code file" writes, put in the queue under
    /// `name`. `{ id, queue, notes }`.
    fn print_send(self: &Arc<Self>, args: &Value) -> Result<Value, String> {
        let name = needed(args, "name")?.trim().to_owned();
        if name.is_empty() {
            return Err("The file name is empty.".into());
        }
        let start = args.get("start").and_then(Value::as_bool).unwrap_or(false);
        let (done, plate) = self.done(args)?;
        let (text, notes) = super::gcode_pictures::Drawn::of(args)?.put(&done, plate)?;
        let (printer, chosen) = self.target(args)?;
        let connection = self.with_secrets(&chosen)?;
        // "Send to multiACE": the plate as sliced, to the changer's inbox at
        // the address given, whose own page starts the print.
        let inbox = args["multiace"].as_str();
        let host: Box<dyn hosts::Host> = match inbox {
            Some(typed) => Box::new(hosts::multiace::MultiAce::new(
                typed,
                &connection.printhost_cafile,
                self.hosts.timeouts,
            )?),
            None => self.host_of(&chosen)?,
        };
        if inbox.is_some() && chosen.cloud.is_some() {
            return Err("multiACE's inbox is reached by its address only.".into());
        }
        if start && !host.can_start() {
            return Err("This printer cannot be started from here.".into());
        }
        if start && args["options"]["unload_at_end"] == true && !host.unloads()? {
            return Err(hosts::NO_UNLOAD.into());
        }
        let (name, address) = match inbox {
            Some(typed) => (
                hosts::multiace::inbox_name(&name),
                hosts::multiace::origin(typed)?,
            ),
            None => (name, connection.print_host.clone()),
        };
        let to_flashforge = inbox.is_none() && connection.host_type == "flashforge";
        let name = if to_flashforge {
            flashforge::sliced_name(&name)
        } else {
            name
        };
        let shown = match chosen.cloud {
            Some(_) => tr("Snapmaker cloud"),
            None => hosts::Address::parse(&address)?.shown().to_owned(),
        };
        let flag = |key: &str| args["options"][key].as_bool().unwrap_or(false);
        let filaments = printed_in(&done.sliced);
        // "Upload and Print" to a U1: the toolhead of each filament, as
        // chosen, else as the reference first offers it; checked against
        // what the printer holds before anything is sent (RemoteSend.cpp
        // `prepare_snapmaker`).
        let mapping = if start && snapmaker::is_u1(&connection.printer_model) {
            let mut file = file_filaments(&done.sliced);
            let mut heads = match host.toolheads() {
                Some(Ok(heads)) => heads,
                Some(Err(error)) => return Err(error),
                None => Vec::new(),
            };
            apply_sliced_nozzles(&mut file, &mut heads, &done.sliced.settings);
            let mapping = match mapping_of(args) {
                Some(chosen) => chosen,
                None => snapmaker::first_offer(&file, &heads, done.sliced.tools.is_some()),
            };
            if let Some(problem) = send_problem(
                &file,
                &mapping,
                &heads,
                &chosen.name,
                flag("force"),
                &done.sliced.settings,
            ) {
                return Err(problem);
            }
            mapping
        } else {
            Vec::new()
        };
        // A Flashforge printer: each filament's slot, checked against what
        // the slots hold now.
        let station = to_flashforge && start && flag("station");
        let slots = if to_flashforge && start {
            let file = file_filaments(&done.sliced);
            let slots = match host.toolheads().filter(|_| station) {
                Some(slots) => Some(slots?),
                None if station => {
                    return Err(tr("This printer does not report a material station."));
                }
                None => None,
            };
            let own = done.sliced.tools.is_some();
            let heads = slots.as_deref().unwrap_or_default();
            let mapping =
                mapping_of(args).unwrap_or_else(|| flashforge::first_offer(&file, heads, own));
            if let Some(problem) = flashforge::mapping_problem(&file, &mapping, slots.as_deref()) {
                return Err(problem);
            }
            flashforge::matched(&file, &mapping, heads)
        } else {
            Vec::new()
        };
        // A Creality printer: each filament's slot of the CFS, checked
        // against what it says of them and of its nozzles now.
        let to_creality = inbox.is_none() && connection.host_type == "crealityprint";
        let creality = if to_creality && start {
            let feed = host.feed().ok_or(FEEDLESS)??;
            let file = nozzled_filaments(&done.sliced);
            let station = feed.k3 || flag("station");
            let mapping = mapping_of(args).unwrap_or_else(|| creality::first_offer(&file, &feed));
            let found = creality::findings(&file, &mapping, &feed, station);
            if !found.problems.is_empty() {
                return Err(found.problems.join("\n"));
            }
            if !found.questions.is_empty() && !flag("force") {
                return Err(found.questions.join("\n"));
            }
            creality::Start {
                self_test: flag("self_test"),
                slots: if station {
                    creality::matched(&file, &mapping, &feed)
                } else {
                    Vec::new()
                },
            }
        } else {
            creality::Start::default()
        };
        let (text, carried, notes) = if to_flashforge {
            let file = self.sliced_for_sending(args, &done, &name)?;
            (Arc::new(file.data), file.carried, file.notes)
        } else {
            let text = Arc::new(text.into_owned());
            (text.clone(), Some(Carried::Text(text)), notes)
        };
        let upload = Upload {
            name,
            data: text,
            start,
            options: Options {
                timelapse: flag("timelapse"),
                leveling: flag("leveling"),
                smooth_plate: flag("smooth_plate"),
                unload_at_end: flag("unload_at_end"),
                filaments,
                mapping,
                bed_level: flag("bed_level"),
                flow_calibrate: flag("flow_calibrate"),
                time_lapse: flag("time_lapse"),
                first_layer_inspection: flag("first_layer_inspection"),
                station,
                slots,
                creality,
            },
        };
        let way = Way {
            action: PrintAction::UploadedOnly,
            connection: match inbox {
                Some(_) => "multiace",
                None if chosen.cloud.is_some() => "snapmaker_cloud",
                None => way_to(&connection.host_type, &connection.printer_model),
            },
            printer: match inbox {
                // Not at which address, as the reference has it.
                Some(_) => "multiACE".into(),
                None => plain_name(
                    &chosen.name,
                    &connection.print_host,
                    &[
                        connection.apikey.as_deref().unwrap_or_default(),
                        &connection.serial,
                    ],
                ),
            },
            file: upload.name.clone(),
        };
        let plates = [(plate, done.clone())];
        let sending = (self.sending(args, &plates, &way)?).carrying(self.sent_store(), || carried);
        let used = self.spools_used(&plates);
        let session = Arc::downgrade(self);
        let sent = Box::new(move |started: bool| {
            if let Some(session) = session.upgrade() {
                let became = started.then_some(PrintAction::SentAndStarted);
                session.sent(sending, became);
                // A file that was only uploaded has used nothing yet.
                if started {
                    session.take_off_spools(used);
                }
            }
        });
        let id = (self.hosts.queue).add(host, &shown, &chosen.name, chosen.id(), upload, sent);
        // It is sent whether or not it can be noted as the last used.
        let _ = self.used(&printer, &chosen);
        Ok(json!({ "id": id, "queue": self.hosts.queue.listing(), "notes": notes }))
    }

    /// What the U1's toolheads hold, set against the plate's filaments:
    /// `{ printer, state, toolheads [{ index, type, sub_type, vendor, color,
    /// loaded, nozzle }], filaments [{ index, number, color, type, used }], mapping,
    /// own_tools, unloads, warnings, problem }`. `mapping` given is checked; else the
    /// first offer is answered: by colour among the nozzles that fit, or, with
    /// filaments put on tools by hand (`own_tools`), each on its own tool. A filament's `index` is the G-code's,
    /// its `number` the project's.
    fn printer_toolheads(&self, args: &Value) -> Result<Value, String> {
        let (done, _) = self.done(args)?;
        let (_, chosen) = self.target(args)?;
        let host = self.host_of(&chosen)?;
        if chosen.connection.host_type == "flashforge" {
            return self.printer_slots(args, &done, &chosen, host.as_ref());
        }
        if chosen.connection.host_type == "crealityprint" {
            return printer_feed(args, &done, &chosen, host.as_ref());
        }
        let mut heads = host
            .toolheads()
            .ok_or("This printer does not say what its toolheads hold.")??;
        let state = match host.status() {
            Some(Ok(status)) => status.state,
            _ => String::new(),
        };
        let mut file = file_filaments(&done.sliced);
        apply_sliced_nozzles(&mut file, &mut heads, &done.sliced.settings);
        let mapping: Vec<i32> = match mapping_in(args) {
            Some(chosen) => chosen,
            None => snapmaker::first_offer(&file, &heads, done.sliced.tools.is_some()),
        };
        let force = args.get("force").and_then(Value::as_bool).unwrap_or(false);
        Ok(json!({
            "printer": chosen.name,
            "state": state,
            "toolheads": heads.iter().map(toolhead_json).collect::<Vec<_>>(),
            "filaments": filaments_json(&file),
            "mapping": mapping,
            "warnings": snapmaker::mapping_warnings(&file, &mapping, &heads),
            "own_tools": done.sliced.tools.is_some(),
            "unloads": host.unloads()?,
            "problem": send_problem(&file, &mapping, &heads, &chosen.name, force, &done.sliced.settings),
        }))
    }

    /// The same for a Flashforge printer's slots, with `station`: whether
    /// it says it has any.
    fn printer_slots(
        &self,
        args: &Value,
        done: &super::Done,
        chosen: &Chosen,
        host: &dyn hosts::Host,
    ) -> Result<Value, String> {
        let slots = host.toolheads().transpose()?;
        let file = file_filaments(&done.sliced);
        let heads = slots.as_deref().unwrap_or_default();
        let own = done.sliced.tools.is_some();
        let mapping =
            mapping_in(args).unwrap_or_else(|| flashforge::first_offer(&file, heads, own));
        let on = slots.is_some() && args.get("station").and_then(Value::as_bool) != Some(false);
        let used = slots.as_deref().filter(|_| on);
        Ok(json!({
            "printer": chosen.name,
            "state": "",
            "station": slots.is_some(),
            "toolheads": heads.iter().map(toolhead_json).collect::<Vec<_>>(),
            "filaments": filaments_json(&file),
            "warnings": if on { flashforge::mapping_warnings(&file, &mapping) } else { Vec::new() },
            "problem": flashforge::mapping_problem(&file, &mapping, used),
            "mapping": mapping,
            "own_tools": own,
            "unloads": true,
        }))
    }

    /// What the printer is doing, for the Device tab: `{ online, state,
    /// said, filename, message, percent, left, layer, total_layers, bed,
    /// nozzles }`, or `{ online: false, error }` when it does not answer.
    /// `{ known: false }` for a printer this app cannot ask.
    fn printer_status(&self, args: &Value) -> Result<Value, String> {
        let host = self.host(args)?;
        let Some(answer) = host.status() else {
            return Ok(json!({ "known": false }));
        };
        Ok(match answer {
            Ok(status) => json!({
                "known": true,
                "online": true,
                "state": status.state,
                "said": tr(state_said(&status.state)),
                "filename": status.filename,
                "message": status.message,
                "percent": status.percent,
                "left": status.left,
                "layer": status.layer,
                "total_layers": status.total_layers,
                "bed": status.bed.map(|(t, target)| json!([t, target])),
                "nozzles": status.nozzles.iter().map(|(t, target)| json!([t, target])).collect::<Vec<_>>(),
            }),
            Err(error) => {
                json!({ "known": true, "online": false, "said": tr("Offline"), "error": error })
            }
        })
    }

    /// The files on the printer: `{ files: [{ name, size, modified,
    /// printable, print_time, filament_mm, filament_g, filament_type,
    /// filament_name, layer_count, layer_height, object_height,
    /// nozzle_diameter, slicer, thumbnail }] }`. A printer that answers 404
    /// has no file API (the reference's `Status::NotSupported`).
    fn printer_files(&self, args: &Value) -> Result<Value, String> {
        let host = self.host(args)?;
        let files = match host
            .files()
            .ok_or("The files on this printer cannot be listed from here yet.")?
        {
            Ok(files) => files,
            Err(error) if error.starts_with("HTTP 404") => {
                return Err(tr("Storage is not available for this printer."));
            }
            Err(error) => return Err(error),
        };
        Ok(json!({
            "files": files
                .iter()
                .map(|file| json!({
                    "name": file.name, "size": file.size, "modified": file.modified,
                    "printable": file.printable, "print_time": file.print_time,
                    "filament_mm": file.filament_mm, "filament_g": file.filament_g,
                    "filament_type": file.filament_type, "filament_name": file.filament_name,
                    "layer_count": file.layer_count, "layer_height": file.layer_height,
                    "object_height": file.object_height, "nozzle_diameter": file.nozzle_diameter,
                    "slicer": file.slicer, "thumbnail": file.thumbnail,
                }))
                .collect::<Vec<_>>(),
        }))
    }

    /// A file's preview picture, fetched here with the printer's key and
    /// handed to the page as data (`data:image/png;base64,...`), never as an
    /// address: `{ picture }`, `null` when there is none.
    fn printer_file_thumbnail(&self, args: &Value) -> Result<Value, String> {
        let host = self.host(args)?;
        let path = needed(args, "path")?;
        let Some(bytes) = host.thumbnail(path) else {
            return Ok(json!({ "picture": null }));
        };
        let bytes = bytes?;
        let kind = hosts::picture_type(&bytes).ok_or("The printer's preview is not a picture.")?;
        Ok(json!({ "picture": format!("data:{kind};base64,{}", hosts::base64(&bytes)) }))
    }

    /// The key a start from Storage is kept under: the printer's
    /// connection and the file.
    fn start_key(&self, args: &Value, name: &str) -> Result<String, String> {
        let (_, chosen) = self.target(args)?;
        Ok(format!(
            "{}|{}|{}|{name}",
            chosen.id().unwrap_or_default(),
            chosen.connection.host_type,
            chosen.connection.print_host.trim()
        ))
    }

    /// Before "Print" from Storage: what the printer is doing, and on
    /// which file, and what to read before it starts (PrinterStoragePanel.cpp
    /// `on_print`, `CheckStart`). `{ state, current, busy, advice }`. A free
    /// printer's plan is kept for the one start the person confirms.
    fn printer_file_check(&self, args: &Value) -> Result<Value, String> {
        let host = self.host(args)?;
        let name = needed(args, "name")?;
        let check = host.start_check(name, &start_options(args))?;
        if !check.busy {
            lock(&self.devices.confirmed).insert(self.start_key(args, name)?, check.advice.clone());
        }
        Ok(json!({
            "state": check.state, "current": check.current, "busy": check.busy, "advice": check.advice,
        }))
    }

    /// "Print" from Storage, once confirmed: only after `printer_file_check`
    /// for that file, once; the printer is asked again before it starts.
    fn printer_file_print(&self, args: &Value) -> Result<Value, String> {
        let name = needed(args, "name")?;
        let shown = lock(&self.devices.confirmed)
            .remove(&self.start_key(args, name)?)
            .ok_or("Confirm the print first.")?;
        let host = self.host(args)?;
        host.print_confirmed(name, &start_options(args), &shown)?;
        Ok(json!({ "started": true }))
    }

    /// "Delete": `{ gone }` when it was not there any more (404).
    fn printer_file_delete(&self, args: &Value) -> Result<Value, String> {
        let host = self.host(args)?;
        let gone = match host.delete(needed(args, "name")?) {
            Ok(()) => false,
            Err(error) if error.starts_with("HTTP 404") => true,
            Err(error) => return Err(error),
        };
        Ok(json!({ "gone": gone }))
    }
}

/// A plate as the sliced file that is sent, what Print History keeps of
/// it, and what is to be said of its pictures.
struct SlicedFile {
    data: Vec<u8>,
    carried: Option<Carried>,
    notes: Vec<String>,
}

const FEEDLESS: &str = "This printer does not say what its slots hold.";

/// The file's filaments, each with the nozzle it was sliced for.
fn nozzled_filaments(sliced: &edge_engine::Sliced) -> Vec<FileFilament> {
    let mut file = file_filaments(sliced);
    apply_sliced_nozzles(&mut file, &mut [], &sliced.settings);
    file
}

/// `printer_toolheads` for a Creality printer: the slots of its CFS, or a
/// K3's spool holders, which are shown only; `creality` says which, and
/// `question` what is asked before a start.
fn printer_feed(
    args: &Value,
    done: &super::Done,
    chosen: &Chosen,
    host: &dyn hosts::Host,
) -> Result<Value, String> {
    let feed = host.feed().ok_or(FEEDLESS)??;
    let file = nozzled_filaments(&done.sliced);
    let mapping = mapping_in(args).unwrap_or_else(|| creality::first_offer(&file, &feed));
    let station = feed.k3 || args.get("station").and_then(Value::as_bool) != Some(false);
    let mut found = creality::findings(&file, &mapping, &feed, station);
    let preset = creality::model_name(&chosen.connection.printer_model);
    let own = creality::model_name(&feed.model);
    if !preset.is_empty() && !own.is_empty() && preset != own {
        found.warnings.insert(
            0,
            fill(
                &tr("This printer reports itself as a %1%, but the printer preset is for a %2%. Select a %1% printer preset before sending to it."),
                &[&own, &preset],
            ),
        );
    }
    // PrintHostDialogs.cpp `apply_device_status`.
    let note = if feed.loaded() {
        let text = if feed.k3 {
            "%1%: each filament is fed from the slot picked below."
        } else {
            "%1%: each filament is fed from the slot picked below. Untick \"Use CFS\" to print from the external spool."
        };
        fill(&tr(text), &[&feed.variant])
    } else if feed.cfs {
        tr(
            "The CFS reports no loaded slots, so there is nothing to map. The plate is sent exactly as it was sliced.",
        )
    } else if feed.holders {
        tr(
            "K3 holders are shown as the printer reports them. Mapping is set when slicing: T0-T3 go to nozzles 1-4. The send does not remap those holders.",
        )
    } else {
        tr(
            "This Creality printer did not report CFS slots, so there is nothing to map. The plate is sent exactly as it was sliced.",
        )
    };
    let notes = [note, creality::nozzle_note(&feed)];
    let notes: Vec<&str> = (notes.iter().map(String::as_str))
        .filter(|note| !note.is_empty())
        .collect();
    let slots = feed.slots.iter().map(|slot| {
        let mut one = toolhead_json(&slot.head);
        one["name"] = json!(slot.name);
        one
    });
    let said = |lines: &[String]| (!lines.is_empty()).then(|| lines.join("\n"));
    Ok(json!({
        "printer": chosen.name,
        "state": feed.state,
        "creality": { "k3": feed.k3, "cfs": feed.cfs, "holders": feed.holders, "note": notes.join("\n") },
        "toolheads": slots.collect::<Vec<_>>(),
        "filaments": filaments_json(&file),
        "warnings": found.warnings,
        "problem": said(&found.problems),
        "question": said(&found.questions),
        "mapping": mapping,
        "own_tools": done.sliced.tools.is_some(),
        "unloads": true,
    }))
}

/// A mapping as the page sends one: a toolhead or slot (from 0) for each of
/// the file's filaments, -1 for none.
fn mapping_in(args: &Value) -> Option<Vec<i32>> {
    let chosen = args.get("mapping")?.as_array()?;
    Some(
        (chosen.iter())
            .map(|one| {
                one.as_i64()
                    .and_then(|n| i32::try_from(n).ok())
                    .unwrap_or(-1)
            })
            .collect(),
    )
}

/// The one among a send's options.
fn mapping_of(args: &Value) -> Option<Vec<i32>> {
    mapping_in(args.get("options")?)
}

fn filaments_json(file: &[FileFilament]) -> Value {
    (file.iter())
        .map(|f| json!({ "index": f.index, "number": f.number, "color": f.color, "type": f.filament_type, "used": f.used }))
        .collect()
}

/// The choices a start from Storage is made with: the Centauri Carbon's
/// last send ("Time-lapse", "Heated Bed Leveling", the plate side), as the
/// page remembers them (PrintHostDialogs.cpp keeps them in `recent`).
fn start_options(args: &Value) -> Options {
    let flag = |key: &str| args["options"][key].as_bool().unwrap_or(false);
    Options {
        timelapse: flag("timelapse"),
        leveling: flag("leveling"),
        smooth_plate: flag("smooth_plate"),
        flow_calibrate: flag("flow_calibrate"),
        first_layer_inspection: flag("first_layer_inspection"),
        ..Options::default()
    }
}

impl Session {
    /// The origins of the printers' pages the page may frame: every
    /// device kept, and the address each open project's printer
    /// preset gives.
    pub fn frame_origins(&self) -> Vec<String> {
        let ids: Vec<u32> = lock(&self.state)
            .projects
            .iter()
            .map(|project| project.id)
            .collect();
        let mut origins: Vec<String> = lock(&self.hosts.kept)
            .all()
            .filter_map(|(_, device)| hosts::device_url(&connection_of(device)))
            .collect();
        for id in ids {
            if let Ok((_, chosen)) = self.target(&json!({ "project": id })) {
                origins.extend(hosts::device_url(&chosen.connection));
            }
        }
        let mut origins: Vec<String> = origins.iter().filter_map(|url| origin(url)).collect();
        origins.sort();
        origins.dedup();
        origins
    }
}

/// A device as the page lists it: never a key, a user or a password.
pub(super) fn device_json(device: &Device, last_used: bool) -> Value {
    json!({
        "id": device.id,
        "name": device.name,
        "shown": device.shown(),
        "host_type": device.host_type,
        "host_label": hosts::label_of(&device.host_type),
        "print_host": device.print_host,
        "print_host_webui": device.print_host_webui,
        "printhost_cafile": device.printhost_cafile,
        "serial": device.serial,
        "has_api_key": device.has_key,
        "has_login": device.has_login,
        "last_used": last_used,
    })
}

fn toolhead_json(head: &Toolhead) -> Value {
    json!({
        "index": head.index,
        "type": head.filament_type,
        "sub_type": head.sub_type,
        "vendor": head.vendor,
        "color": head.color,
        "loaded": head.loaded,
        "official": head.official,
        "nozzle": head.nozzle,
        "flow": head.flow,
    })
}

/// Why a printer has no "Storage" (PrinterStorage.cpp l.364–373).
fn storage_reason(host_type: &str, model: &str) -> Option<String> {
    Some(match host_type {
        "octoprint" => return None,
        "elegoolink" if sdcp_files::is_cc1(model) => return None,
        "elegoolink" => {
            "The Storage tab speaks Elegoo Link (SDCP) only to the Centauri Carbon; this printer's model is not one.".into()
        }
        // The reference lists none of its files.
        "flashforge" | "crealityprint" => return None,
        "prusalink" | "prusaconnect" => {
            "PrusaLink and Prusa Connect printers are not supported by the Storage tab.".into()
        }
        other => format!(
            "The Storage tab works with Klipper printers that run Moonraker; this printer's connection ({other}) has no file API it speaks."
        ),
    })
}

/// A Moonraker printer's state in words (`print_stats.state`).
fn state_said(state: &str) -> &'static str {
    match state {
        "standby" => "Idle",
        "printing" => "Printing",
        "paused" => "Paused",
        "complete" => "Finished",
        "cancelled" => "Canceled",
        "error" => "Error",
        _ => "Unknown",
    }
}

/// `http://host:port` of `http://host:port/path/`.
fn origin(url: &str) -> Option<String> {
    let after = url.find("://")? + 3;
    let end = url[after..].find('/').map_or(url.len(), |at| after + at);
    Some(url[..end].to_owned())
}

/// `filename_format` filled in for a plate sent to a printer. The
/// placeholders the reference's default and the vendors' own use are
/// filled in: `input_filename_base` (the project's name),
/// `filament_type[n]` and `filament_type[initial_tool]`, `print_time`,
/// `normal_print_time`, `silent_print_time` (no silent mode here: the
/// normal time), and the `.gcode` added when there is no extension
/// (PrintBase.cpp `output_filename`). Anything else in the format (a
/// condition, another variable) gives the project's name and `.gcode`, as
/// "Export G-code file" offers. The name is then folded to ASCII
/// (`fold_utf8_to_ascii`, Plater.cpp l.27382).
pub fn upload_name(
    settings: &Settings,
    project: &str,
    seconds: Option<f64>,
    initial: usize,
) -> String {
    let base = project.trim_end_matches(".3mf").trim_end_matches(".stl");
    let fallback = || fold_ascii(&format!("{base}.gcode"));
    let Some(format) = settings
        .text("filename_format")
        .filter(|format| !format.trim().is_empty())
    else {
        return fallback();
    };
    let types = settings.texts("filament_type").unwrap_or_default();
    let time = seconds.map(short_time).unwrap_or_default();
    let mut out = String::new();
    let mut rest = format;
    while let Some(open) = rest.find(['{', '[']) {
        out.push_str(&rest[..open]);
        let close_char = if rest[open..].starts_with('{') {
            '}'
        } else {
            ']'
        };
        let Some(close) = rest[open..].find(close_char) else {
            return fallback();
        };
        let inner = rest[open + 1..open + close].trim();
        let value = match inner {
            "input_filename_base" => base.to_owned(),
            "print_time" | "normal_print_time" | "silent_print_time" => time.clone(),
            _ => match inner
                .strip_prefix("filament_type[")
                .and_then(|index| index.strip_suffix(']'))
            {
                Some("initial_tool" | "initial_extruder") => {
                    types.get(initial).cloned().unwrap_or_default()
                }
                Some(index) => match index.parse::<usize>().ok().and_then(|n| types.get(n)) {
                    Some(kind) => kind.clone(),
                    None => return fallback(),
                },
                None => return fallback(),
            },
        };
        out.push_str(&value);
        rest = &rest[open + close + 1..];
    }
    out.push_str(rest);
    let name = if std::path::Path::new(&out).extension().is_none() {
        format!("{out}.gcode")
    } else {
        out
    };
    fold_ascii(&name)
}

/// `short_time(get_time_dhms(seconds))` (libslic3r/Utils.hpp l.581).
pub fn short_time(seconds: f64) -> String {
    let total = seconds.max(0.0);
    let mut days = (total / 86400.0) as u64;
    let mut hours = ((total % 86400.0) / 3600.0) as u64;
    let mut minutes = ((total % 3600.0) / 60.0) as u64;
    let secs = (total % 60.0) as u64;
    if days + hours > 0 && secs >= 30 {
        minutes += 1;
        if minutes == 60 {
            minutes = 0;
            hours += 1;
            if hours == 24 {
                hours = 0;
                days += 1;
            }
        }
    }
    if days > 0 {
        format!("{days}d{hours}h{minutes}m")
    } else if hours > 0 {
        format!("{hours}h{minutes}m")
    } else if minutes > 0 {
        format!("{minutes}m{secs}s")
    } else if secs >= 1 {
        format!("{secs}s")
    } else if total > 0.0 {
        "<1s".into()
    } else {
        "0s".into()
    }
}

/// Letters with accents to their plain letter, anything else that is not
/// ASCII to `_` (Utils/ASCIIFolding.cpp keeps more: its whole table).
pub fn fold_ascii(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_ascii() {
                return c.to_string();
            }
            let plain = match c {
                'à'..='å' => "a",
                'À'..='Å' => "A",
                'æ' => "ae",
                'Æ' => "AE",
                'ç' => "c",
                'Ç' => "C",
                'è'..='ë' => "e",
                'È'..='Ë' => "E",
                'ì'..='ï' => "i",
                'Ì'..='Ï' => "I",
                'ñ' => "n",
                'Ñ' => "N",
                'ò'..='ö' | 'ø' => "o",
                'Ò'..='Ö' | 'Ø' => "O",
                'ù'..='ü' => "u",
                'Ù'..='Ü' => "U",
                'ý' | 'ÿ' => "y",
                'Ý' => "Y",
                'ß' => "ss",
                _ => "_",
            };
            plain.to_owned()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_offered_is_the_printers_format_filled_in() {
        let with = |format: &str| {
            Settings::from_json(
                &json!({ "filename_format": format, "filament_type": ["PLA", "PETG"] }).to_string(),
            )
            .unwrap()
        };
        let settings =
            with("{input_filename_base}_{filament_type[initial_tool]}_{print_time}.gcode");
        assert_eq!(
            upload_name(&settings, "cube", Some(3725.0), 1),
            "cube_PETG_1h2m.gcode"
        );
        assert_eq!(
            upload_name(&settings, "Würfel", Some(59.0), 0),
            "Wurfel_PLA_59s.gcode"
        );
        assert_eq!(
            upload_name(&with("{input_filename_base}"), "cube", None, 0),
            "cube.gcode"
        );
        assert_eq!(
            upload_name(&with("{if x}a{endif}.gcode"), "cube", None, 0),
            "cube.gcode"
        );
        assert_eq!(
            upload_name(
                &with("[input_filename_base]-{filament_type[0]}"),
                "cube",
                None,
                0
            ),
            "cube-PLA.gcode"
        );
        assert_eq!(
            upload_name(&Settings::default(), "cube", None, 0),
            "cube.gcode"
        );
    }

    #[test]
    fn times_are_short_as_the_reference_writes_them() {
        assert_eq!(short_time(0.0), "0s");
        assert_eq!(short_time(0.5), "<1s");
        assert_eq!(short_time(42.0), "42s");
        assert_eq!(short_time(125.0), "2m5s");
        assert_eq!(short_time(3600.0 + 29.0 * 60.0 + 31.0), "1h30m");
        assert_eq!(short_time(86400.0 + 3600.0), "1d1h0m");
    }
}
