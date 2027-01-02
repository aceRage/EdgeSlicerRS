//! "Send" and "Send all" for a Bambu Lab printer: the sliced file put on
//! the printer's card, and nothing started (SendToPrinter.cpp
//! `SendToPrinterDialog`, Jobs/SendJob.cpp). Printing it is chosen on the
//! printer. How the send goes is asked of `bambu_task`, as for a print.
//!
//! **Differs**: no small file is sent first to try the access code: the
//! file itself says as much. A printer that does not say whether it takes
//! files is sent to. One that prints may be sent to, as in the reference.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use serde_json::{Value, json};

use super::{
    Session,
    bambu_lan::{Status, bambu_folder},
    bambu_objects,
    i18n::tr,
    lock, needed,
    print_history::{Way, plain_name},
    sent::Carried,
};
use crate::ultranet::{
    client::{Remote, Session as Link},
    printers::{self, Printer},
    send::{self, Plan, Progress},
};
use edge_engine::PrintAction;

/// The calls answered here.
pub(super) const JSON: [&str; 2] = ["bambu_store_prepare", "bambu_store"];

fn all_plates(args: &Value) -> bool {
    args.get("all").and_then(Value::as_bool) == Some(true)
}

/// The name as the printer can take it (UploadName.hpp
/// `sanitize_upload_filename`, the rules of `bambu`), or why it is none
/// (SendToPrinter.cpp `on_rename_enter`).
fn clean_name(name: &str) -> Result<String, String> {
    let mut kept = String::new();
    let mut removed = false;
    for letter in name.chars() {
        if letter.is_ascii_control() || "<>[]:/\\|?*\"".contains(letter) {
            removed = true;
        } else if letter != ' ' || !kept.ends_with(' ') {
            kept.push(letter);
        }
    }
    // What stood round a letter taken out is not left doubled or loose.
    if removed {
        while kept.contains("__") {
            kept = kept.replace("__", "_");
        }
        kept = kept.trim_matches([' ', '.']).to_owned();
        if kept.is_empty() {
            kept = "plate_1".into();
        }
    }
    let wrong = if kept.is_empty() {
        "The name is not allowed to be empty."
    } else if kept.starts_with(' ') {
        "The name is not allowed to start with space character."
    } else if kept.ends_with(' ') {
        "The name is not allowed to end with space character."
    } else {
        return Ok(kept);
    };
    Err(tr(wrong))
}

impl Session {
    pub(super) fn bambu_store_json(
        self: &Arc<Self>,
        name: &str,
        args: &Value,
    ) -> Result<Value, String> {
        self.bambu_project(args)?;
        match name {
            "bambu_store_prepare" => self.bambu_store_prepare(args),
            "bambu_store" => self.bambu_store(args),
            other => Err(format!("there is no call named {other}")),
        }
    }

    /// `SendToPrinterDialog::update_show_status`.
    fn bambu_store_status(
        &self,
        printer: &Printer,
        remote: &Remote,
        model: Option<&str>,
    ) -> Status {
        if let Some(reading) = self.bambu_reading(remote) {
            return reading;
        }
        let machine = &remote.machine;
        let (key, why) = if !printer.model.is_empty()
            && model.is_some_and(|m| !printers::matches(m, &printer.model, &self.bambu_models()))
        {
            (
                "unsupported_printer",
                "The selected printer is incompatible with the chosen printer presets.",
            )
        } else if machine.upgrade.display == Some(2) {
            (
                "in_upgrading",
                "Cannot send the print task when the upgrade is in progress",
            )
        } else if machine.calibrating() {
            (
                "in_system_printing",
                "The printer is executing instructions. Please restart printing after it ends",
            )
        } else if machine.sdcard == Some(false) {
            (
                "no_sdcard",
                "An SD card needs to be inserted before send to printer SD card.",
            )
        } else if machine.takes_files == Some(false) {
            (
                "not_supported",
                "The printer does not support sending to printer SD card.",
            )
        } else {
            return Status::new("ready", String::new(), false, true);
        };
        Status::new(key, tr(why), true, false)
    }

    /// `bambu_store_prepare { project?, all?, dev_id?, connect? }`: the
    /// dialog as it stands: `{ printers, account_printers, nearby, printer,
    /// name, status { key, message, warning, can_send }, refused }`, the
    /// name without its ending.
    fn bambu_store_prepare(&self, args: &Value) -> Result<Value, String> {
        let list = self.bambu_printers()?;
        let all = all_plates(args);
        let ready = self.sliced_project(args, all)?;
        let (file, project, plate) = ready.naming();
        let name = super::export::suggested_sliced(file, project, plate, all, false);
        let name = name.trim_end_matches(".gcode.3mf");
        let mut answer = json!({
            "printers": list["printers"],
            "account_printers": list["account_printers"],
            "nearby": list["nearby"],
            "printer": null,
            "name": clean_name(name.trim()).unwrap_or_else(|_| "plate_1".into()),
            "refused": false,
        });
        let status = match self.bambu_printer(args) {
            Ok(printer) => {
                if args.get("connect").and_then(Value::as_bool) == Some(true)
                    && self.bambu.client.remote(&printer.dev_id).session != Link::Connected
                {
                    let _ = self.bambu_connect(&json!({ "dev_id": printer.dev_id }));
                }
                let remote = self.bambu.client.remote(&printer.dev_id);
                answer["printer"] = json!(printer.dev_id);
                answer["refused"] = json!(remote.refused);
                self.bambu_store_status(&printer, &remote, ready.model_id.as_deref())
            }
            Err(_) => Status::new("invalid_printer", tr("No available printers"), true, false),
        };
        answer["status"] = status.json();
        Ok(answer)
    }

    /// `bambu_store { project?, all?, dev_id, name, pictures? }`: writes the
    /// sliced file of the plate shown, or of every plate, and puts it on
    /// the printer's card under `name`: `{ task }`.
    fn bambu_store(self: &Arc<Self>, args: &Value) -> Result<Value, String> {
        needed(args, "dev_id")?;
        let name = clean_name(needed(args, "name")?)?;
        let all = all_plates(args);
        let printer = self.bambu_printer(args)?;
        let code = self
            .bambu_code(&printer.dev_id)?
            .ok_or("Not sent: no access code has been entered for this printer.")?;
        let ready = self.sliced_project(args, all)?;
        let remote = self.bambu.client.remote(&printer.dev_id);
        let status = self.bambu_store_status(&printer, &remote, ready.model_id.as_deref());
        if !status.can_send {
            return Err(status.message);
        }
        let folder = bambu_folder()?;
        let file_name = format!("{name}.gcode.3mf");
        let path = folder.join(&file_name);
        let written = (|| {
            let saving = self.saving(&ready.choices, Some(&ready.file))?;
            let pictures = super::export::pictures(args)?;
            ready.write(&path, saving, all, pictures, &Default::default())
        })();
        if written.is_err() {
            let _ = std::fs::remove_dir_all(&folder);
            return Err(tr("Abnormal print file data. Please slice again"));
        }
        let plate = match all {
            // `PLATE_ALL_IDX`.
            true => 0,
            false => ready.naming().2.unwrap_or(1),
        };
        let ftp_folder = (self.bambu_models().iter())
            .find(|model| model.id == printer.model)
            .map(|model| model.ftp_folder.clone())
            .unwrap_or_default();
        let params = json!({
            "dev_id": printer.dev_id,
            "task_name": "",
            "project_name": file_name,
            "preset_name": name,
            "filename": path.to_string_lossy(),
            "config_filename": "",
            "plate_index": plate,
            "ftp_folder": ftp_folder,
            "ftp_file": "", "ftp_file_md5": "",
            "ams_mapping": "", "ams_mapping2": "", "ams_mapping_info": "", "nozzles_info": "",
            "connection_type": "lan",
            "comments": "",
            "origin_profile_id": 0, "stl_design_id": 0, "origin_model_id": "",
            "print_type": "from_normal",
            "dst_file": "",
            "dev_name": printer.name,
            "use_ssl_for_ftp": true,
            "use_ssl_for_mqtt": true,
            "task_bed_leveling": false, "task_flow_cali": false, "task_vibration_cali": false,
            "task_layer_inspect": false, "task_record_timelapse": false, "task_use_ams": false,
            "task_bed_type": "auto",
            "extra_options": "",
            "auto_bed_leveling": 0, "auto_flow_cali": 0, "auto_offset_cali": 0,
            "nozzle_mapping_request": "",
            "extruder_cali_manual_mode": 0,
        });
        let sent_name = file_name.clone();
        let way = Way {
            action: PrintAction::UploadedOnly,
            connection: "bambu_lan",
            // Never its serial number, which stands for a name it has not
            // (plain_name).
            printer: plain_name(&printer.name, &printer.ip, &[&printer.dev_id, &code]),
            file: file_name,
        };
        let sending = (self.sending(args, &ready.plates(), &way)?)
            .carrying(self.sent_store(), || Carried::passing(&path));
        let plan = Plan {
            dev_id: printer.dev_id,
            ip: printer.ip,
            code,
            params,
            verify: None,
            file: path,
        };
        let task = self.bambu.next_task.fetch_add(1, Ordering::SeqCst);
        let progress = Arc::new(Mutex::new(Progress::default()));
        let cancel = Arc::new(AtomicBool::new(false));
        lock(&self.bambu.tasks).insert(task, (progress.clone(), cancel.clone()));
        let client = self.bambu.client.clone();
        let session = Arc::downgrade(self);
        let sent = move || {
            if let Some(session) = session.upgrade() {
                session.sent(sending, None);
            }
        };
        let language = lock(&self.language).clone();
        std::thread::spawn(move || {
            crate::api::i18n::with(language, || {
                let objects = bambu_objects::of_file(&plan.file, &plan.dev_id, &sent_name, false);
                let sent = || {
                    client.sent_jobs(objects);
                    sent();
                };
                send::store(&client, plan, &progress, &cancel, sent);
            });
            let _ = std::fs::remove_dir_all(folder);
        });
        Ok(json!({ "task": task }))
    }
}

#[cfg(test)]
#[path = "bambu_store_tests.rs"]
mod tests;
