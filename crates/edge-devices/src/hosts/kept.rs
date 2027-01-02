//! The printers added by their address, kept between runs: a list for each
//! printer model, as `Utils/PrintHostDevices.cpp` keeps them ("Devices").
//!
//! A printer preset carries one address; somebody with three printers of
//! one model has three devices beside it, shared by every preset of the
//! model ("0.4 nozzle", "0.2 nozzle", the person's own). The file is
//! `print_host_devices.json` in this app's data folder (the folder
//! `settings.json` is in, `store.rs`):
//!
//! `{ "version": 1, "models": { "<printer_model>": { "devices": [{ "id",
//! "name", "host_type", "print_host", "print_host_webui",
//! "printhost_cafile", "printer_model", "created", "last_used",
//! "api_key_kept", "login_kept", "serial" (a Flashforge's) }], "last_used": "<id>", "presets": {
//! "<preset>": "<id>" } } }, "imported": ["<preset>|<address>"] }`
//!
//! Where it differs from the reference, on purpose:
//!
//! - its file holds the keys and passwords in plain text. Here it only says
//!   whether there is one; the key, and the user and password an address
//!   was typed with (`http://user:password@host`), are in `crate::secrets`
//!   under [`key_id`] and [`login_id`];
//! - each device has its own "Device UI"; the reference has the preset's
//!   alone, which it uses for the one device at the preset's address;
//! - addresses are compared as they are reached (`http://` or not, the same
//!   host in capitals), not as they are typed;
//! - a preset's own address is not put in the list: forty-seven vendor
//!   presets carry one nobody typed. It is used while the model has no
//!   device.
//!
//! ## What an older build kept
//!
//! One connection for each printer preset: `print_hosts.json` and, apart
//! from it, `print_host_secrets.json`. Each becomes a device the first time
//! it is seen, named by its preset, under `preset:<name>` until the model of
//! that preset is known ([`Kept::adopt`]), and stays the one that preset is
//! sent to until another is picked. What was taken over is remembered
//! (`imported`), so a device removed stays removed, and one an older build
//! adds later is still found. `print_hosts.json` stays, for the older build.
//! A key stays in its old file (the device's `old` names the entry) until
//! it is first needed or changed, for the system's store may ask the person
//! and is never read when the app starts; it is then moved.
//!
//! Every file is written whole or not at all; one that cannot be read is
//! said and left as it is until something is saved, then set aside.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde_json::{Map, Value, json};

use super::Address;

pub const FILE: &str = "print_host_devices.json";
/// The older build's files.
const OLD_FILE: &str = "print_hosts.json";
const OLD_SECRETS: &str = "print_host_secrets.json";
/// The list of a printer with no model: its preset's own.
const PRESET: &str = "preset:";

/// The id a device's API key is kept under in `crate::secrets`. No serial
/// begins with `@`, and an older build passes over such an entry.
pub fn key_id(device: &str) -> String {
    format!("@host-key:{device}")
}

/// The id of the user and password its address was typed with.
pub fn login_id(device: &str) -> String {
    format!("@host-login:{device}")
}

/// One printer of a model, but its secrets.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Device {
    /// Made once, never given to another.
    pub id: String,
    /// What the person calls it; empty: its address.
    pub name: String,
    pub host_type: String,
    /// Never with a user or password in it.
    pub print_host: String,
    pub print_host_webui: String,
    pub printhost_cafile: String,
    pub printer_model: String,
    /// A Flashforge printer's serial number, else empty.
    pub serial: String,
    /// Seconds since the epoch; `last_used` 0 is never.
    pub created: u64,
    pub last_used: u64,
    pub has_key: bool,
    pub has_login: bool,
    /// The entry of the older build's files its secrets are still in.
    pub old: Option<String>,
}

impl Device {
    /// `display_name`: what to show when nobody named it.
    pub fn shown(&self) -> &str {
        if self.name.is_empty() {
            &self.print_host
        } else {
            &self.name
        }
    }
}

/// The printers of one model.
#[derive(Clone, Debug, Default, PartialEq)]
struct Model {
    devices: Vec<Device>,
    /// The one last sent to, or picked in Device ("(last used)").
    last_used: String,
    /// The device an older build kept for a preset, until that preset's
    /// printer is picked anew.
    presets: BTreeMap<String, String>,
}

/// A device's secrets, as handed to a host.
#[derive(Clone, Default, PartialEq)]
pub struct Held {
    pub key: Option<String>,
    pub login: Option<String>,
}

#[derive(Debug, Default)]
pub struct Kept {
    dir: Option<PathBuf>,
    models: BTreeMap<String, Model>,
    imported: BTreeSet<String>,
    /// Why a file could not be read: said, and set aside when next saved.
    pub problem: Option<String>,
    unreadable: Vec<PathBuf>,
}

fn text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn now() -> std::time::Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
}

/// The list a printer's devices are in: its model's, so that every preset
/// of a machine shares it; a preset without a model has its own
/// (`model_key`).
pub fn model_key(printer_model: &str, preset: &str) -> String {
    let model = printer_model.trim();
    if model.is_empty() {
        format!("{PRESET}{}", preset.trim())
    } else {
        model.to_owned()
    }
}

/// An address and the `user:password` typed in it.
pub fn split_login(typed: &str) -> (String, Option<String>) {
    let typed = typed.trim();
    let start = typed.find("://").map_or(0, |at| at + 3);
    let end = typed[start..]
        .find('/')
        .map_or(typed.len(), |at| start + at);
    match typed[start..end].rfind('@') {
        Some(at) => (
            format!("{}{}", &typed[..start], &typed[start + at + 1..]),
            Some(typed[start..start + at].to_owned()).filter(|login| !login.is_empty()),
        ),
        None => (typed.to_owned(), None),
    }
}

/// An address with its `user:password` put back.
pub fn with_login(address: &str, login: Option<&str>) -> String {
    let Some(login) = login else {
        return address.to_owned();
    };
    let start = address.find("://").map_or(0, |at| at + 3);
    format!("{}{login}@{}", &address[..start], &address[start..])
}

/// An address as two are compared (`normalize_address`): where it leads.
pub fn normal_address(typed: &str) -> String {
    let (address, _) = split_login(typed);
    match Address::parse(&address) {
        Ok(parsed) => parsed.shown().trim_end_matches('/').to_lowercase(),
        Err(_) => address.trim_end_matches('/').to_lowercase(),
    }
}

fn device_of(entry: &Value) -> Device {
    let number = |key: &str| entry.get(key).and_then(Value::as_u64).unwrap_or(0);
    let flag = |key: &str| entry.get(key).and_then(Value::as_bool).unwrap_or(false);
    Device {
        id: text(entry, "id"),
        name: text(entry, "name"),
        host_type: text(entry, "host_type"),
        print_host: text(entry, "print_host"),
        print_host_webui: text(entry, "print_host_webui"),
        printhost_cafile: text(entry, "printhost_cafile"),
        printer_model: text(entry, "printer_model"),
        serial: text(entry, "serial"),
        created: number("created"),
        last_used: number("last_used"),
        has_key: flag("api_key_kept"),
        has_login: flag("login_kept"),
        old: Some(text(entry, "old")).filter(|old| !old.is_empty()),
    }
}

fn json_of(device: &Device) -> Value {
    let mut out = json!({
        "id": device.id,
        "name": device.name,
        "host_type": device.host_type,
        "print_host": device.print_host,
        "print_host_webui": device.print_host_webui,
        "printhost_cafile": device.printhost_cafile,
        "printer_model": device.printer_model,
        "created": device.created,
        "last_used": device.last_used,
        "api_key_kept": device.has_key,
        "login_kept": device.has_login,
    });
    if !device.serial.is_empty() {
        out["serial"] = json!(device.serial);
    }
    if let Some(old) = &device.old {
        out["old"] = json!(old);
    }
    out
}

impl Kept {
    /// What is kept in `dir`; with none, for the run only.
    pub fn open(dir: Option<PathBuf>) -> Self {
        let mut kept = Kept {
            dir: dir.clone(),
            ..Kept::default()
        };
        let Some(dir) = dir else { return kept };
        if let Some(root) = kept.read(&dir.join(FILE)) {
            for (key, entry) in root
                .get("models")
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
            {
                let devices: Vec<Device> = entry["devices"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(device_of)
                    .filter(|device| !device.id.is_empty() && !device.print_host.is_empty())
                    .collect();
                let presets = entry["presets"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .filter_map(|(preset, id)| Some((preset.clone(), id.as_str()?.to_owned())))
                    .collect();
                kept.models.insert(
                    key.clone(),
                    Model {
                        devices,
                        last_used: text(entry, "last_used"),
                        presets,
                    },
                );
            }
            kept.imported = root
                .get("imported")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|one| one.as_str().map(str::to_owned))
                .collect();
        }
        kept.import(&dir);
        kept
    }

    /// The connections an older build kept, each once.
    fn import(&mut self, dir: &Path) {
        let Some(root) = self.read(&dir.join(OLD_FILE)) else {
            return;
        };
        let secrets = self.read(&dir.join(OLD_SECRETS)).unwrap_or_default();
        let mut models = self.models.clone();
        let mut imported = self.imported.clone();
        for entry in root
            .get("printers")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let preset = text(entry, "printer");
            let (address, login) = split_login(&text(entry, "print_host"));
            let webui = text(entry, "print_host_webui");
            // A "Device UI" alone is nothing to send to, but it was kept.
            let address = if address.is_empty() {
                split_login(&webui).0
            } else {
                address
            };
            if preset.is_empty() || address.is_empty() {
                continue;
            }
            if !imported.insert(format!("{preset}|{}", normal_address(&address))) {
                continue;
            }
            let has_key = secrets
                .get(&preset)
                .is_some_and(|entry| !text(entry, "printhost_apikey").is_empty());
            let device = Device {
                id: new_id(&models),
                name: preset.clone(),
                host_type: text(entry, "host_type"),
                print_host: address,
                print_host_webui: split_login(&webui).0,
                printhost_cafile: text(entry, "printhost_cafile"),
                created: now().as_secs(),
                has_key,
                has_login: login.is_some(),
                old: (has_key || login.is_some()).then(|| preset.clone()),
                ..Device::default()
            };
            let model = models.entry(model_key("", &preset)).or_default();
            model.presets.insert(preset, device.id.clone());
            model.devices.push(device);
        }
        if imported == self.imported {
            return;
        }
        // Read-only disk or an unreadable list: used for the run, taken
        // over again the next time.
        if self.unreadable.is_empty()
            && let Err(error) = self.write(&models, &imported)
        {
            self.problem = Some(error);
        }
        self.models = models;
        self.imported = imported;
    }

    fn read(&mut self, file: &Path) -> Option<Map<String, Value>> {
        // The file's name only: its folder is the user's, and the reason
        // never holds what is in it.
        let named = file
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        match std::fs::read_to_string(file) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => {
                self.problem = Some(format!("{named}: {}", error.kind()));
                self.unreadable.push(file.to_owned());
                None
            }
            Ok(text) => match serde_json::from_str::<Value>(&text) {
                Ok(Value::Object(root)) => Some(root),
                _ => {
                    self.problem = Some(format!("{named} could not be read"));
                    self.unreadable.push(file.to_owned());
                    None
                }
            },
        }
    }

    /// The devices of a list, in the order they were added.
    pub fn devices(&self, key: &str) -> &[Device] {
        self.models.get(key).map_or(&[], |model| &model.devices)
    }

    /// Every device of every model, with its list.
    pub fn all(&self) -> impl Iterator<Item = (&str, &Device)> {
        self.models.iter().flat_map(|(key, model)| {
            model
                .devices
                .iter()
                .map(move |device| (key.as_str(), device))
        })
    }

    /// A device by its id, whatever its model.
    pub fn find(&self, id: &str) -> Option<(&str, &Device)> {
        self.all().find(|(_, device)| device.id == id)
    }

    /// The device last sent to or picked ("(last used)"), if any was.
    pub fn last_used(&self, key: &str) -> Option<&Device> {
        let model = self.models.get(key)?;
        (model.devices.iter()).find(|device| device.id == model.last_used)
    }

    /// The device a preset is sent to when none is named: the one an older
    /// build kept for it, else the model's last used, else the first.
    pub fn chosen(&self, key: &str, preset: &str) -> Option<&Device> {
        let model = self.models.get(key)?;
        (model.presets.get(preset))
            .and_then(|id| model.devices.iter().find(|device| device.id == *id))
            .or_else(|| self.last_used(key))
            .or_else(|| model.devices.first())
    }

    /// The presets whose devices wait under the preset's name for its model.
    pub fn waiting(&self) -> Vec<String> {
        self.models
            .iter()
            .filter(|(_, model)| !model.devices.is_empty())
            .filter_map(|(key, _)| key.strip_prefix(PRESET))
            .map(str::to_owned)
            .collect()
    }

    /// The model of a preset is known: what was taken over under the
    /// preset's name joins the model's list. Two presets that kept the same
    /// printer become one device; where they say different things of one
    /// address (another key), both stay.
    pub fn adopt(&mut self, preset: &str, printer_model: &str) {
        let (from, to) = (model_key("", preset), model_key(printer_model, preset));
        if from == to || !self.models.contains_key(&from) {
            return;
        }
        let mut models = self.models.clone();
        let Some(waiting) = models.remove(&from) else {
            return;
        };
        let old = self.old_secrets();
        let same_secrets = |a: &Device, b: &Device| match (&a.old, &b.old) {
            (Some(a), Some(b)) => old.get(a) == old.get(b),
            _ => false,
        };
        // Whether `a` says all that `b` says.
        let covers = |a: &Device, b: &Device| {
            let field = |a: &str, b: &str| b.is_empty() || a == b;
            normal_address(&a.print_host) == normal_address(&b.print_host)
                && field(&a.host_type, &b.host_type)
                && field(&a.print_host_webui, &b.print_host_webui)
                && field(&a.printhost_cafile, &b.printhost_cafile)
                && (!(b.has_key || b.has_login) || same_secrets(a, b))
        };
        let model = models.entry(to).or_default();
        // The entries of the older build's files said twice.
        let mut twice = Vec::new();
        for mut device in waiting.devices {
            device.printer_model = printer_model.trim().to_owned();
            let id = if let Some(there) = model.devices.iter().find(|d| covers(d, &device)) {
                twice.extend(device.old.filter(|old| Some(old) != there.old.as_ref()));
                there.id.clone()
            } else if let Some(there) = model.devices.iter_mut().find(|d| covers(&device, d)) {
                *there = Device {
                    id: there.id.clone(),
                    name: there.name.clone(),
                    created: there.created,
                    last_used: there.last_used,
                    ..device
                };
                there.id.clone()
            } else {
                let id = device.id.clone();
                model.devices.push(device);
                id
            };
            model.presets.insert(preset.trim().to_owned(), id);
        }
        // Not written: used so for the run, and done again the next time.
        let written = (self.write(&models, &self.imported.clone()))
            .and_then(|()| twice.iter().try_for_each(|old| self.clear_old(old)));
        if let Err(error) = written {
            self.problem = Some(error);
        }
        self.models = models;
    }

    /// A new device's id: one no device of any model has.
    pub fn new_id(&self) -> String {
        new_id(&self.models)
    }

    /// Whether another device of the list is reached at `address`.
    fn taken(&self, key: &str, id: &str, address: &str) -> bool {
        let address = normal_address(address);
        (self.devices(key).iter())
            .any(|device| device.id != id && normal_address(&device.print_host) == address)
    }

    /// Whether `device` can be put in the list: it has an address, and none
    /// of the model's others has the same (`add`, `update`).
    pub fn check(&self, key: &str, device: &Device) -> Result<(), String> {
        if device.print_host.trim().is_empty() {
            return Err("The address is empty.".into());
        }
        // A device whose address is not being changed is not held up by a
        // second one taken over with it.
        let unchanged = self.find(&device.id).is_some_and(|(_, was)| {
            normal_address(&was.print_host) == normal_address(&device.print_host)
        });
        if !unchanged && self.taken(key, &device.id, &device.print_host) {
            return Err("That address is already in this printer's list.".into());
        }
        Ok(())
    }

    /// Adds a device to a list, or changes the one with its id.
    pub fn put(&mut self, key: &str, mut device: Device) -> Result<(), String> {
        self.check(key, &device)?;
        let mut models = self.models.clone();
        let model = models.entry(key.to_owned()).or_default();
        match model.devices.iter_mut().find(|d| d.id == device.id) {
            Some(was) => {
                device.created = was.created;
                device.last_used = was.last_used;
                *was = device;
            }
            None => {
                device.created = now().as_secs();
                model.devices.push(device);
            }
        }
        self.replace(models)
    }

    /// Takes a device out of its list, and what the older build's files
    /// still hold of its secrets with it.
    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        let Some((_, device)) = self.find(id) else {
            return Ok(());
        };
        let old = device.old.clone();
        let mut models = self.models.clone();
        for model in models.values_mut() {
            model.devices.retain(|device| device.id != id);
            model.presets.retain(|_, picked| picked != id);
            if model.last_used == id {
                model.last_used.clear();
            }
        }
        self.replace(models)?;
        old.map_or(Ok(()), |old| self.clear_old(&old))
    }

    /// A device was sent to, or picked in Device: the next send and Device
    /// start with it (`set_last_used`).
    pub fn used(&mut self, key: &str, preset: &str, id: &str) -> Result<(), String> {
        let mut models = self.models.clone();
        let Some(model) = models.get_mut(key) else {
            return Ok(());
        };
        let Some(device) = model.devices.iter_mut().find(|device| device.id == id) else {
            return Ok(());
        };
        device.last_used = now().as_secs();
        model.last_used = id.to_owned();
        model.presets.remove(preset);
        self.replace(models)
    }

    /// The secrets of a device still in the older build's files.
    pub fn old_held(&self, device: &Device) -> Held {
        (device.old.as_ref())
            .and_then(|old| self.old_secrets().remove(old))
            .unwrap_or_default()
    }

    /// Every secret of the older build's files, by preset.
    fn old_secrets(&self) -> BTreeMap<String, Held> {
        let mut out: BTreeMap<String, Held> = BTreeMap::new();
        let Some(dir) = &self.dir else { return out };
        for (preset, entry) in read_quietly(&dir.join(OLD_SECRETS)) {
            let key = text(&entry, "printhost_apikey");
            out.entry(preset).or_default().key = Some(key).filter(|key| !key.is_empty());
        }
        let root = read_quietly(&dir.join(OLD_FILE));
        for entry in root
            .get("printers")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            out.entry(text(entry, "printer")).or_default().login =
                split_login(&text(entry, "print_host")).1;
        }
        out
    }

    /// The secrets of the older build's entry `old` are in the store now:
    /// out of its files, and off every device that named it.
    pub fn moved(&mut self, id: &str) -> Result<(), String> {
        let mut models = self.models.clone();
        let mut old = None;
        for device in models.values_mut().flat_map(|model| &mut model.devices) {
            if device.id == id {
                old = device.old.take();
            }
        }
        let Some(old) = old else { return Ok(()) };
        self.replace(models)?;
        // Another device may still wait for the same entry (it cannot, but
        // a key is not thrown away on that belief).
        if self
            .all()
            .any(|(_, device)| device.old.as_deref() == Some(&old))
        {
            return Ok(());
        }
        self.clear_old(&old)
    }

    /// Takes one entry's key and login out of the older build's files; its
    /// connection stays there for that build.
    fn clear_old(&self, preset: &str) -> Result<(), String> {
        let Some(dir) = &self.dir else { return Ok(()) };
        let mut secrets = read_quietly(&dir.join(OLD_SECRETS));
        if secrets.remove(preset).is_some() {
            let file = dir.join(OLD_SECRETS);
            if secrets.is_empty() {
                std::fs::remove_file(&file).map_err(|error| failed(OLD_SECRETS, &error))?;
            } else {
                write_json(&file, &Value::Object(secrets), true)
                    .map_err(|error| failed(OLD_SECRETS, &error))?;
            }
        }
        let mut root = read_quietly(&dir.join(OLD_FILE));
        let mut changed = false;
        for entry in root
            .get_mut("printers")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            if text(entry, "printer") != preset {
                continue;
            }
            for key in ["print_host", "print_host_webui"] {
                if let (address, Some(_)) = split_login(&text(entry, key)) {
                    entry[key] = json!(address);
                    changed = true;
                }
            }
        }
        if changed {
            write_json(&dir.join(OLD_FILE), &Value::Object(root), false)
                .map_err(|error| failed(OLD_FILE, &error))?;
        }
        Ok(())
    }

    fn replace(&mut self, models: BTreeMap<String, Model>) -> Result<(), String> {
        self.write(&models, &self.imported.clone())?;
        self.models = models;
        Ok(())
    }

    fn write(
        &mut self,
        models: &BTreeMap<String, Model>,
        imported: &BTreeSet<String>,
    ) -> Result<(), String> {
        let Some(dir) = &self.dir else { return Ok(()) };
        std::fs::create_dir_all(dir).map_err(|error| failed("folder", &error))?;
        for file in std::mem::take(&mut self.unreadable) {
            if file.exists() {
                let aside = file.with_extension("unreadable.json");
                std::fs::rename(&file, &aside).map_err(|error| failed(FILE, &error))?;
            }
        }
        self.problem = None;
        let models: Map<String, Value> = models
            .iter()
            .filter(|(_, model)| !model.devices.is_empty())
            .map(|(key, model)| {
                (
                    key.clone(),
                    json!({
                        "devices": model.devices.iter().map(json_of).collect::<Vec<_>>(),
                        "last_used": model.last_used,
                        "presets": model.presets,
                    }),
                )
            })
            .collect();
        let root = json!({ "version": 1, "models": models, "imported": imported });
        write_json(&dir.join(FILE), &root, false).map_err(|error| failed(FILE, &error))
    }
}

/// Milliseconds since the epoch, or the next number no device has.
fn new_id(models: &BTreeMap<String, Model>) -> String {
    let mut number = now().as_millis();
    loop {
        let id = format!("d{number:x}");
        let taken = models
            .values()
            .flat_map(|model| &model.devices)
            .any(|device| device.id == id);
        if !taken {
            return id;
        }
        number += 1;
    }
}

fn failed(what: &str, error: &std::io::Error) -> String {
    format!(
        "The printer connection could not be saved ({what}: {})",
        error.kind()
    )
}

/// A JSON object of a file, or nothing.
fn read_quietly(file: &Path) -> Map<String, Value> {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn write_json(file: &Path, value: &Value, private: bool) -> std::io::Result<()> {
    let text = serde_json::to_string_pretty(value).expect("plain JSON");
    write_whole(file, text.as_bytes(), private)
}

/// Written beside the file, then put in its place; `private` makes it
/// readable by this user alone from the moment it is made.
pub fn write_whole(file: &Path, bytes: &[u8], private: bool) -> std::io::Result<()> {
    use std::io::Write;
    let beside = file.with_extension("json.new");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    #[cfg(not(unix))]
    let _ = private;
    let mut out = options.open(&beside)?;
    #[cfg(unix)]
    if private {
        // A file left from before keeps its mode: set it.
        use std::os::unix::fs::PermissionsExt;
        out.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    out.write_all(bytes)?;
    out.write_all(b"\n")?;
    out.sync_all()?;
    drop(out);
    std::fs::rename(&beside, file)
}

#[cfg(test)]
#[path = "kept_tests.rs"]
mod tests;
