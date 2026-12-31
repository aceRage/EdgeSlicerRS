//! What a Bambu Lab printer reports of itself, read from its MQTT reports
//! as the reference reads them (DeviceManager.cpp `MachineObject::parse_json`
//! l.3576-5300): the print (state, file, percent, time left, layers), the
//! temperatures, the storage, the nozzle, the AMS units and their trays,
//! and its answers to commands. Only what this app shows or checks is
//! read; a report holds the fields that changed (the P1 and A1 series send
//! changes only), so a field missing from one leaves what was known.

use serde_json::Value;

/// One AMS tray (`AmsTray`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tray {
    /// Its slot, "0" to "3".
    pub id: String,
    /// The filament type as the reference reads it (`setting_id_to_type`
    /// and the two support types, "PLA-S", "PA-S").
    pub kind: String,
    /// `tray_info_idx`: the filament preset id ("GFA00").
    pub setting_id: String,
    /// "RRGGBBAA".
    pub color: String,
    /// `cols`: every colour of it, as `color`.
    pub colors: Vec<String>,
    pub sub_brands: String,
    /// Whether a spool is in it (`tray_exist_bits`).
    pub exists: bool,
    /// 0..100, -1 unknown.
    pub remain: i64,
    /// `nozzle_temp_min`, `nozzle_temp_max`: the filament's range, none
    /// where the printer says none or 0.
    pub range: Option<(i64, i64)>,
    /// `tag_uid`: the RFID tag of a Bambu spool; "" or zeros for any other.
    pub tag: String,
    /// Whether a spool is in an AMS HT, by its own bit of `tray_exist_bits`
    /// (AmsTypes.hpp `tray_bit`), where the printer sends one. `exists`
    /// keeps to what its tray says, for what is sent.
    pub present: Option<bool>,
    /// `cali_idx`: which of the printer's flow dynamics results it is
    /// printed with, -1 the default.
    pub cali_idx: Option<i64>,
}

impl Tray {
    /// What a slot of a report says it holds.
    fn read(&mut self, slot: &Value) {
        match (text(&slot["tray_info_idx"]), text(&slot["tray_type"])) {
            (Some(setting), Some(kind)) => {
                self.kind = match setting.as_str() {
                    "GFS00" => "PLA-S".into(),
                    "GFS01" => "PA-S".into(),
                    _ => kind,
                };
                self.setting_id = setting;
            }
            _ => {
                self.setting_id.clear();
                self.kind.clear();
            }
        }
        self.sub_brands = text(&slot["tray_sub_brands"]).unwrap_or_default();
        self.color = text(&slot["tray_color"]).unwrap_or_default();
        self.colors = (slot["cols"].as_array().into_iter().flatten())
            .filter_map(text)
            .collect();
        self.remain = integer(&slot["remain"]).unwrap_or(-1);
        self.range = integer(&slot["nozzle_temp_min"])
            .zip(integer(&slot["nozzle_temp_max"]))
            .filter(|(low, high)| *low > 0 && *high > 0);
        self.tag = text(&slot["tag_uid"]).unwrap_or_default();
        self.cali_idx = integer(&slot["cali_idx"]).or(self.cali_idx);
    }

    /// `is_bbl_filament`: a Bambu spool, read by its tag.
    pub fn tagged(&self) -> bool {
        self.tag.chars().any(|c| c != '0')
    }

    /// Whether a spool is there, by the best the printer says.
    pub fn there(&self) -> bool {
        self.present.unwrap_or(self.exists)
    }

    /// `AmsTray::is_tray_info_ready`: a colour and a type.
    pub fn ready(&self) -> bool {
        !self.color.is_empty() && !self.kind.is_empty()
    }

    /// `AmsTray::get_filament_type`.
    pub fn filament_type(&self) -> String {
        match self.kind.as_str() {
            "Sup.PLA" | "Support W" => "PLA-S".into(),
            "Sup.PA" | "Support G" => "PA-S".into(),
            "Support" => match self.setting_id.as_str() {
                "GFS01" => "PA-S".into(),
                _ => "PLA-S".into(),
            },
            other => other.to_owned(),
        }
    }

    /// `AmsTray::get_display_filament_type`.
    pub fn display_type(&self) -> String {
        match self.kind.as_str() {
            "PLA-S" => "Sup.PLA".into(),
            "PA-S" => "Sup.PA".into(),
            other => other.to_owned(),
        }
    }
}

/// One AMS unit (`Ams`).
/// The AMS 3H (H3C, nine slots) and the AMS 3P (P3C, seven): each slot
/// feeds the nozzle of a rack (AmsTypes.hpp `RACK_A`, `RACK_B`).
pub const RACK_A: i64 = 6;
pub const RACK_B: i64 = 7;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ams {
    pub id: String,
    /// 0 dummy, 1 AMS, 2 AMS lite, 3 N3F, 4 N3S, 5 AMS lite on an N9,
    /// 6 AMS 3H, 7 AMS 3P (`info` bits 0-3, AmsTypes.hpp).
    pub kind: i64,
    pub exists: bool,
    /// `info` bits 8-11: the extruder it feeds, as the printer counts them
    /// (0 the main one, on the right of a printer with two; 1 the left).
    pub extruder: i64,
    pub trays: Vec<Tray>,
    pub dry: Dry,
    /// `humidity`: 1 the dampest, 5 the driest.
    pub humidity: Option<i64>,
    /// `humidity_raw`, in percent.
    pub damp: Option<i64>,
    /// `temp`, in °C.
    pub temp: Option<f64>,
}

/// What an AMS says of its drying (AmsDrying.cpp `parse_dry_fields`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dry {
    /// `info` bits 4-7: 0 off, 1 checking, 2 drying, 3 cooling, 4 stopping,
    /// 5 an error, 6 cannot stop (heat out of control), 7 testing.
    pub status: Option<i64>,
    /// `info` bits 22-23: 1 heating, 2 dehumidifying.
    pub part: i64,
    /// `dry_time`: minutes left.
    pub left: Option<i64>,
    /// `dry_setting`: the filament, °C and hours it dries with.
    pub filament: String,
    pub degrees: Option<i64>,
    pub hours: Option<i64>,
    /// `dry_sf_reason`: why it cannot dry now.
    pub reasons: Option<Vec<i64>>,
}

impl Ams {
    /// The humidity, the temperature and the drying of a unit; of an AMS
    /// 3H, which says them of its zones, the dampest one's.
    fn read_drying(&mut self, unit: &Value) {
        if let Some(info) = (unit["info"].as_str()).and_then(|v| i64::from_str_radix(v, 16).ok()) {
            self.dry.status = Some((info >> 4) & 0xF);
            self.dry.part = (info >> 22) & 0x3;
        }
        if let Some(v) = integer(&unit["dry_time"]) {
            self.dry.left = Some(v);
        }
        if unit["dry_setting"].is_object() {
            let set = &unit["dry_setting"];
            if let Some(v) = text(&set["dry_filament"]) {
                self.dry.filament = v;
            }
            self.dry.degrees = integer(&set["dry_temperature"]).or(self.dry.degrees);
            self.dry.hours = integer(&set["dry_duration"]).or(self.dry.hours);
        }
        if let Some(list) = unit["dry_sf_reason"].as_array() {
            self.dry.reasons = Some(list.iter().filter_map(integer).collect());
        }
        let zones = unit["zone_info"].as_array();
        let said = if unit.get("humidity").is_some() || unit.get("humidity_raw").is_some() {
            Some(unit)
        } else {
            (zones.into_iter().flatten()).max_by_key(|zone| {
                (
                    integer(&zone["humidity_raw"]).unwrap_or(-1),
                    -integer(&zone["humidity"]).unwrap_or(5),
                )
            })
        };
        let Some(said) = said else {
            return;
        };
        self.humidity = integer(&said["humidity"])
            .filter(|v| (1..=5).contains(v))
            .or(self.humidity);
        self.damp = integer(&said["humidity_raw"]).or(self.damp);
        self.temp = number(&unit["temp"])
            .or_else(|| number(&said["temp"]))
            .or(self.temp);
    }

    /// `is_rack_ams`.
    pub fn is_rack(&self) -> bool {
        matches!(self.kind, RACK_A | RACK_B)
    }
}

/// `unit_exist_bit`: the unit's bit in `ams_exist_bits`. (An AMS HT's is
/// not read: it exists as its tray says, as before.)
fn unit_bit(kind: i64, id: i64) -> Option<i64> {
    match kind {
        0..=3 => Some(id),
        5 => Some(12),
        RACK_A => Some(13),
        RACK_B => Some(14),
        _ => None,
    }
}

/// `tray_bit`: the slot's bit in `tray_exist_bits`.
fn slot_bit(kind: i64, id: i64, slot: i64) -> Option<i64> {
    match kind {
        0..=3 => Some(id * 4 + slot),
        5 => Some(24 + slot),
        RACK_A => Some(28 + slot),
        RACK_B => Some(37 + slot),
        _ => None,
    }
}

fn bit(bits: i64, at: i64) -> bool {
    (0..63).contains(&at) && (bits >> at) & 1 == 1
}

/// `mapping_tray_index`: the number a send names a slot by.
fn slot_number(kind: i64, id: i64, slot: i64) -> i64 {
    match kind {
        RACK_A => 28 + slot,
        RACK_B => 37 + slot,
        _ => id * 4 + slot,
    }
}

/// `is_rack_virtual_slot`: a spool holder of a rack, 255 (the first) down
/// to 247.
pub fn is_holder(id: i64) -> bool {
    (247..=255).contains(&id)
}

/// One nozzle of `device.nozzle.info` (`struct Nozzle`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Nozzle {
    pub id: i64,
    /// `addr_id`: its place in the rack, from 0.
    pub addr: Option<i64>,
    /// `snow`: the slot feeding it, `ams_id << 8 | slot`.
    pub snow: Option<i64>,
    pub diameter: f64,
    /// As `Machine::nozzle_type`; "" unknown.
    pub steel: &'static str,
    /// The second letter of `type`, upper case: 'S' standard, 'H' high
    /// flow, 'U' TPU high flow, 'T' TPU285, 'E' E3D high flow.
    pub flow: char,
    /// Whether it is there (its bit of `exist`).
    pub exists: bool,
    /// (now, target), °C: a rack that heats its nozzles says it of each.
    pub temp: Option<(f64, f64)>,
    /// `stat` bits 3 and 4: 0 idle, 1 heating, 2 holding, 3 cooling.
    pub heating: i64,
    /// `stat` whole.
    pub stat: i64,
    pub wear: i64,
    /// The filament last in it (`fila_id`) and its colour (`color_m`).
    pub filament_id: String,
    pub color: String,
}

impl Nozzle {
    pub fn on_rack(&self) -> bool {
        (self.id >> 4) & 0xF == 1 || self.addr.is_some()
    }

    /// `is_normal`: the printer calls it fit to print with.
    pub fn normal(&self) -> bool {
        (self.stat >> 1) & 3 == 0
    }

    /// Its number in what the printer is asked (`add_reported_nozzles`): the
    /// extruder it is on, or 16 and its place in the rack; none for a place
    /// the printer names and says is empty.
    pub fn position(&self) -> Option<i64> {
        if (self.id >> 4) & 0xF != 1 {
            return Some(self.id & 0xF);
        }
        match self.addr.filter(|addr| *addr < 0x10) {
            Some(_) if !self.exists => None,
            Some(addr) => Some(0x10 + addr),
            None => Some(0x10 + (self.id & 0xF)),
        }
    }

    /// Its place in the rack, from 0.
    pub fn place(&self) -> i64 {
        self.addr.unwrap_or(self.id & 0xF)
    }

    /// Takes 2.85 mm filament, and that only (`nvtTPU285`).
    pub fn thick(&self) -> bool {
        self.flow == 'T'
    }
}

/// The external spool holder of a printer with two extruders
/// (BambuExtruderMap.cpp `external_spool_physical_extruder`): 255 feeds the
/// main one (0, the right), 254 the other (1, the left).
pub fn holder_extruder(id: i64) -> Option<i64> {
    match id {
        255 => Some(0),
        254 => Some(1),
        _ => None,
    }
}

/// One extruder of `device.extruder.info` (`Extder`), as the printer counts
/// them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Extruder {
    pub id: i64,
    /// (now, target), °C.
    pub temp: Option<(f64, f64)>,
    /// The slot whose filament is in it: (unit, slot).
    pub loaded: Option<(i64, i64)>,
    /// Whether a hotend is in it: it takes no target else.
    pub hotend: bool,
    /// Whether filament is at it (`info` bit 1, `ext_has_filament`).
    pub filament: Option<bool>,
    /// What the AMS is doing for it: `stat` bits 8-15, as `ams_status` has
    /// them (`ams_stat`).
    pub doing: Option<i64>,
}

/// Two numbers in one, as `device` has every temperature: now in the low 16
/// bits, the target in the high ones.
fn packed(value: &Value) -> Option<(f64, f64)> {
    let v = value.as_i64().filter(|v| *v >= 0)?;
    Some(((v & 0xFFFF) as f64, ((v >> 16) & 0xFFFF) as f64))
}

/// The printer's answer to which of its nozzles a plate's go to
/// (`NozzleMappingReply`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NozzleReply {
    /// The number of what it answers.
    pub sequence: String,
    /// `reply_is_refusal`.
    pub refused: bool,
    /// Why, in the printer's words and with its number.
    pub reason: String,
}

/// See [`Machine::told`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Told {
    pub skipped: bool,
    pub layer: bool,
    pub total_layers: bool,
}

/// What is known of a printer (`MachineObject`).
#[derive(Clone, Debug, Default)]
pub struct Machine {
    /// `gcode_state`: "IDLE", "PREPARE", "RUNNING", "PAUSE", "FINISH",
    /// "FAILED", "SLICING"; "" before the first report.
    pub print_status: String,
    pub percent: Option<i64>,
    /// Seconds (`mc_remaining_time` is in minutes).
    pub left: Option<i64>,
    pub layer: Option<i64>,
    pub total_layers: Option<i64>,
    pub subtask: String,
    pub gcode_file: String,
    pub job_id: String,
    pub print_error: i64,
    /// `stg_cur`: the stage of a print (`get_stage_string`).
    pub stage: Option<i64>,
    /// (now, target), °C.
    pub nozzle: Option<(f64, f64)>,
    pub bed: Option<(f64, f64)>,
    pub chamber: Option<f64>,
    pub chamber_target: f64,
    /// `sdcard`: whether a card is in.
    pub sdcard: Option<bool>,
    /// `support_send_to_sd`: whether it takes a file to its card.
    pub takes_files: Option<bool>,
    /// From `fun` bit 29: Developer Mode off (DeviceManager.cpp
    /// `update_secured_mode_from_fun`).
    pub secured: Option<bool>,
    /// `fun` bit 49: it can leave out objects of the running print
    /// (`is_support_partskip`); and those it left out (`s_obj`), by their
    /// numbers in the file.
    pub skips: bool,
    pub skipped: Vec<i64>,
    /// The plate that prints (`plate_idx`), where it says so.
    pub plate: Option<u32>,
    /// Which print it is among all this app saw begin: two of one file have
    /// the same names.
    pub print: u64,
    /// What it has said since that print began: until then the values here
    /// are those of the one before.
    pub told: Told,
    pub nozzle_diameter: Option<f64>,
    /// "hardened_steel", "stainless_steel", "brass".
    pub nozzle_type: Option<String>,
    /// `fun2` bit 0: prints from its internal storage without a card
    /// (`is_support_print_with_emmc`, DeviceManager.cpp l.6431).
    pub emmc: bool,
    /// `support_print_without_sd`.
    pub without_sd: bool,
    pub ams: Vec<Ams>,
    /// `vir_slot`: the external spool holders, one for each extruder of a
    /// printer with two, one for each place of a rack.
    pub holders: Vec<Tray>,
    /// `vt_tray`: the external spool of a printer with one extruder, none
    /// where the last report that names its AMS has none
    /// (`ams_support_virtual_tray`).
    pub external: Option<Tray>,
    /// `device.nozzle.info`.
    pub nozzles: Vec<Nozzle>,
    /// `device.extruder.state` bits 0-3: how many extruders it has.
    pub extruders: Option<i64>,
    /// `device.extruder.info`: (the extruder, its nozzle's id in `nozzles`).
    pub mounted: Vec<(i64, i64)>,
    /// Each extruder's temperature and loaded slot.
    pub hotends: Vec<Extruder>,
    /// `device.airduct`: the part, auxiliary and chamber fan in percent
    /// (BambuFans.hpp `parse_airduct_fans`), those it names.
    pub airduct: Option<[Option<i64>; 3]>,
    /// `fun` bit 32 (`is_support_command_homing`).
    pub homing: bool,
    /// `fun` bit 60: it has a nozzle rack (`is_support_nozzle_rack`).
    pub rack_told: bool,
    /// The last answer to `get_auto_nozzle_mapping`, the bridge's or ours.
    pub nozzle_reply: Option<NozzleReply>,
    /// `cali_version`: 0 or more where the printer keeps flow dynamics
    /// results of its own.
    pub cali_version: Option<i64>,
    /// Those, as it last listed them.
    pub pa: super::pa_profiles::Profiles,
    /// `tray_now`.
    pub tray_now: String,
    /// `ams_status`, its main part (bits 8-15, `_parse_ams_status`): 0 idle,
    /// 1 changing filament, 2 reading a tag, ...
    pub ams_status: Option<i64>,
    /// `hw_switch_state`: filament at the extruder of a printer with one.
    pub switch: Option<bool>,
    /// The newer reports (`check_enable_np`: `cfg`, `fun`, `aux` and `stat`
    /// in one), which name each extruder's own slot.
    pub newer: bool,
    /// `flag3` bit 3 (`is_support_filament_setting_inprinting`).
    pub edit_in_print: bool,
    /// `support_user_preset`, `home_flag` bit 22 or `fun` bit 11: a slot
    /// can be set to a filament of the person's own.
    pub user_filaments: bool,
    /// `insert_flag`, `power_on_flag`, `calibrate_remain_flag` (`home_flag`
    /// bit 7) and AMS filament backup (`home_flag` bit 10); of the newer
    /// reports `cfg` bits 0, 1, 18 and 19.
    pub read_insert: Option<bool>,
    pub read_start: Option<bool>,
    pub read_remain: Option<bool>,
    pub backup: Option<bool>,
    /// `support_update_remain`, `support_filament_backup`.
    pub has_remain: bool,
    pub has_backup: bool,
    /// "Calibration" (`Calibration`).
    pub calibration: Calibration,
    /// "Print Options" (`Watch`).
    pub watch: Watch,
    /// `fun2` bit 5: an AMS dries when told from here
    /// (`is_support_remote_dry`).
    pub remote_dry: bool,
    /// Push reports read (`m_push_count`).
    pub reports: u64,
    /// The printer answered `get_version` (`module_vers`).
    pub versions: bool,
    /// The printer refused a `project_file` it was sent, unsigned ("mqtt
    /// message verify failed": `project_file_refusals`).
    pub refusals: u64,
    /// The fans, 0..255 (`cooling_fan_speed`, `big_fan1_speed`,
    /// `big_fan2_speed`, or `fan_gear`), when reported.
    pub fan_part: Option<i64>,
    pub fan_aux: Option<i64>,
    pub fan_chamber: Option<i64>,
    /// `support_aux_fan`, `support_chamber_fan`, `support_chamber_temp_edit`.
    pub has_aux_fan: bool,
    pub has_chamber_fan: bool,
    pub chamber_edit: bool,
    /// `spd_lvl`: 1 silent .. 4 ludicrous.
    pub speed_level: Option<i64>,
    /// `lights_report`'s `chamber_light`: on.
    pub light: Option<bool>,
    /// `home_flag`: bit 0 X, 1 Y, 2 Z homed; negative when not reported
    /// (`is_axis_at_home` takes that as homed).
    pub home_flag: Option<i64>,
    /// `hms`: (attr, code).
    pub hms: Vec<(u64, u64)>,
    /// `info.module` of the answer to `get_version`: (name, software,
    /// hardware, serial).
    pub modules: Vec<(String, String, String, String)>,
    /// `upgrade_state` (DeviceManager.cpp l.4580-4670).
    pub upgrade: Upgrade,
}

/// What a printer can calibrate of itself, and what it says while it does.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Calibration {
    /// `support_lidar_calibration`, `support_auto_leveling`,
    /// `support_motor_noise_cali` (`home_flag` bit 21, `fun` bit 10).
    pub lidar: bool,
    pub leveling: bool,
    pub noise: bool,
    /// `stg`: the stages it goes through, by number.
    pub stages: Vec<i64>,
    /// `mc_print_stage`: 1 idle, 2 printing, 3 paused.
    pub at: Option<i64>,
    /// `calibration_done`: the last job was one, and is over.
    pub done: bool,
}

/// What a printer watches a print for: whether it can (`support_*`, or a
/// bit), and whether it does, none where it has not said.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Watch {
    pub has_ai: bool,
    pub ai: Option<bool>,
    /// `halt_print_sensitivity`: "never_halt", "low", "medium", "high".
    pub level: Option<String>,
    pub has_plate: bool,
    pub plate: Option<bool>,
    pub has_first_layer: bool,
    pub first_layer: Option<bool>,
    pub has_recovery: bool,
    pub recovery: Option<bool>,
    pub has_sound: bool,
    pub sound: Option<bool>,
    pub has_tangle: bool,
    pub tangle: Option<bool>,
}

impl Watch {
    /// `newer`: the newer reports, whose `cfg` and `fun` stand for
    /// `home_flag` (DeviceManager.cpp l.1598-1636, l.5274-5315, l.6526-6600).
    fn read(&mut self, p: &Value, newer: bool) {
        for (key, has) in [
            ("support_ai_monitoring", &mut self.has_ai),
            ("support_build_plate_marker_detect", &mut self.has_plate),
            ("support_first_layer_inspect", &mut self.has_first_layer),
            ("support_auto_recovery_step_loss", &mut self.has_recovery),
            ("support_prompt_sound", &mut self.has_sound),
            ("support_filament_tangle_detect", &mut self.has_tangle),
        ] {
            if let Some(v) = p[key].as_bool() {
                *has = v;
            }
        }
        let xcam = &p["xcam"];
        if let Some(v) = xcam["printing_monitor"].as_bool() {
            self.ai = Some(v);
        } else if let Some(v) = xcam["spaghetti_detector"].as_bool() {
            // The old way of saying it.
            self.ai = Some(v);
            if xcam["print_halt"] == true {
                self.level = Some("medium".into());
            }
        }
        if let Some(v) = text(&xcam["halt_print_sensitivity"]) {
            self.level = Some(v);
        }
        if let Some(v) = xcam["first_layer_inspector"].as_bool() {
            self.first_layer = Some(v);
        }
        if let Some(v) = xcam["buildplate_marker_detector"].as_bool() {
            self.plate = Some(v);
            self.has_plate = true;
        }
        let bits = |key: &str| {
            (p[key].as_str())
                .and_then(|v| u64::from_str_radix(v.trim().trim_start_matches("0x"), 16).ok())
        };
        if newer {
            if let Some(cfg) = bits("cfg") {
                let on = |at: u32| Some((cfg >> at) & 1 == 1);
                self.first_layer = on(13);
                self.level = ["never_halt", "low", "medium", "high"]
                    .get(((cfg >> 14) & 3) as usize)
                    .map(|v| (*v).to_owned());
                self.ai = on(16);
                self.recovery = on(17);
                self.sound = on(23);
                self.tangle = on(24);
            }
            if let Some(fun) = bits("fun") {
                self.has_sound = (fun >> 8) & 1 == 1;
                self.has_tangle = (fun >> 9) & 1 == 1;
            }
        } else if let Some(v) = integer(&p["home_flag"]).filter(|v| *v >= 0) {
            let on = |at: u32| (v >> at) & 1 == 1;
            self.recovery = Some(on(4));
            self.sound = Some(on(17));
            self.has_sound = on(18);
            self.has_tangle = on(19);
            self.tangle = Some(on(20));
        }
    }
}

/// What a printer says of its firmware update (`upgrade_state`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Upgrade {
    /// `dis_state` (`UpgradingDisplayState`): 0 nothing to update, 1 an
    /// update the printer found, 2 updating, 3 finished; `None` before the
    /// printer says.
    pub display: Option<i64>,
    /// `status`: "DOWNLOADING", "FLASHING", "UPGRADE_SUCCESS",
    /// "UPGRADE_FAIL", ...
    pub status: String,
    /// `progress`, a percent as text.
    pub progress: String,
    /// `new_version_state` 1: the printer has found a newer firmware.
    pub new_version: bool,
    /// `force_upgrade`.
    pub forced: bool,
    /// `new_ver_list`: (module, its version, the new one).
    pub versions: Vec<(String, String, String)>,
    /// `ota_new_version_number`.
    pub ota_new: String,
}

/// `BambuFans::classic_fan_byte`: "0".."15" steps as 0..255.
fn classic_fan_byte(value: &Value) -> Option<i64> {
    let step = integer(value)?;
    if step < 0 {
        return None;
    }
    let step = step.min(15) as f64;
    Some(((step / 1.5).floor() * 25.5).round() as i64)
}

fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

fn integer(value: &Value) -> Option<i64> {
    number(value).map(|n| n as i64)
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

/// `bambu_fun_secured_bit` (BambuSendDiagnosis.cpp l.101).
pub fn secured_bit(fun: &str) -> Option<bool> {
    if !fun.chars().next()?.is_ascii_hexdigit() {
        return None;
    }
    let digits: String = fun.chars().take_while(char::is_ascii_hexdigit).collect();
    u64::from_str_radix(&digits, 16)
        .ok()
        .map(|value| (value >> 29) & 1 == 1)
}

/// `bambu_reply_is_unsigned_refusal` (BambuSendDiagnosis.cpp l.116): a
/// failed reply whose error code or reason says the command was not
/// signed.
fn unsigned_refusal(reply: &Value) -> bool {
    let result = reply["result"].as_str().unwrap_or_default().to_lowercase();
    if !result.starts_with("fail") {
        return false;
    }
    let code = integer(&reply["err_code"]).unwrap_or(0);
    let reason = reply["reason"].as_str().unwrap_or_default().to_lowercase();
    (84_033_543..=84_033_548).contains(&code)
        || ["verify fail", "verification fail", "verify_fail"]
            .iter()
            .any(|needle| reason.contains(needle))
}

impl Machine {
    /// Whether the first report was read (`is_info_ready`, which wants the
    /// versions too; a printer that does not answer `get_version` would
    /// never be ready there, so a push report is enough here).
    pub fn ready(&self) -> bool {
        self.reports > 0
    }

    /// `is_in_printing`.
    pub fn printing(&self) -> bool {
        matches!(
            self.print_status.as_str(),
            "PAUSE" | "RUNNING" | "SLICING" | "PREPARE"
        )
    }

    /// What tells one print from another in the reports.
    fn job(&self) -> (String, String, String, bool) {
        let (subtask, file, id) = (&self.subtask, &self.gcode_file, &self.job_id);
        (subtask.clone(), file.clone(), id.clone(), self.printing())
    }

    fn another_print(&mut self) {
        static PRINTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        self.print = PRINTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.told = Told::default();
    }

    /// A session with it began: what happened meanwhile is not known, so no
    /// object is skipped until it has said everything anew.
    pub fn connected(&mut self) {
        self.another_print();
        self.skips = false;
    }

    /// `is_calibration_running`.
    pub fn calibrating(&self) -> bool {
        self.own_calibration() && self.stage.is_some_and(|stage| stage != 0) && self.printing()
    }

    /// The file on it is its own calibration.
    fn own_calibration(&self) -> bool {
        self.gcode_file.contains("auto_cali_for_user")
    }

    /// `parse_state_changed_event`, once the rest of a report is read.
    fn read_calibration(&mut self, p: &Value) {
        for (key, has) in [
            ("support_lidar_calibration", &mut self.calibration.lidar),
            ("support_auto_leveling", &mut self.calibration.leveling),
            ("support_motor_noise_cali", &mut self.calibration.noise),
        ] {
            if let Some(v) = p[key].as_bool() {
                *has = v;
            }
        }
        if let Some(fun) = p["fun"].as_str().filter(|_| self.newer)
            && let Ok(bits) = u64::from_str_radix(fun.trim().trim_start_matches("0x"), 16)
        {
            self.calibration.noise = (bits >> 10) & 1 == 1;
        } else if let Some(v) = integer(&p["home_flag"]).filter(|v| *v >= 0 && !self.newer) {
            self.calibration.noise = (v >> 21) & 1 == 1;
        }
        if let Some(list) = p["stg"].as_array() {
            self.calibration.stages = list.iter().filter_map(integer).collect();
        }
        if let Some(at) = integer(&p["mc_print_stage"])
            && self.calibration.at.replace(at) != Some(at)
        {
            self.calibration.done = at == 1 && self.own_calibration();
        }
        if !self.own_calibration() && self.stage.is_some_and(|stage| stage != 0) {
            self.calibration.done = false;
        }
    }

    /// `can_resume`.
    pub fn paused(&self) -> bool {
        self.print_status == "PAUSE"
    }

    pub fn has_ams(&self) -> bool {
        self.ams
            .iter()
            .any(|ams| ams.exists || !ams.trays.is_empty())
    }

    /// `is_rack_printer`: each filament feeds a nozzle of its own (H3C,
    /// P3C).
    pub fn is_rack(&self) -> bool {
        self.ams.iter().any(Ams::is_rack) || self.holders.len() > 2
    }

    /// `is_multi_extruders`: two, a left and a right one.
    pub fn is_two(&self) -> bool {
        self.extruders.is_some_and(|n| n > 1)
    }

    /// Whether a number is that of an external spool holder a filament can
    /// be sent to: a rack's, or one of a printer's with two extruders.
    fn holds(&self, number: i64) -> bool {
        (self.is_rack() && is_holder(number))
            || (self.is_two() && holder_extruder(number).is_some())
    }

    /// Whether a slot's filament is in an extruder now: by each extruder's
    /// own slot where there are two or a rack, else by `tray_now`.
    pub fn loaded(&self, number: i64) -> bool {
        if !(self.is_two() || self.is_rack()) || self.hotends.is_empty() {
            return self.tray_now == number.to_string();
        }
        (self.hotends.iter())
            .filter_map(|e| e.loaded)
            .any(|(unit, slot)| self.number(&unit.to_string(), &slot.to_string()) == number)
    }

    /// Whether the filament of a slot is the one in an extruder, by the
    /// unit's and the slot's own ids (RemoteControl.cpp `slot_loaded`);
    /// `None` when the printer has not said what is loaded.
    pub fn feeding(&self, unit: i64, slot: i64) -> Option<bool> {
        if (self.newer || self.is_two() || self.is_rack()) && !self.hotends.is_empty() {
            return Some(
                (self.hotends.iter())
                    .filter_map(|e| e.loaded)
                    .any(|(u, s)| u == unit && (s == slot || is_holder(unit))),
            );
        }
        let now = self.tray_now.parse::<i64>().ok()?;
        // `tray_now_of`.
        Some(now == if unit < 16 { unit * 4 + slot } else { unit })
    }

    /// What the AMS is doing (`ams_status_main`): 1 is changing filament. By
    /// each extruder where the printer has no word for the whole.
    pub fn ams_doing(&self) -> Option<i64> {
        self.ams_status.or_else(|| {
            let mut each = self.hotends.iter().map(|e| e.doing);
            let first = each.next()??;
            each.try_fold(first, |all, one| Some(if one? == 1 { 1 } else { all }))
        })
    }

    /// Whether filament is at the extruder of a printer with one
    /// (`hw_switch_state`, or the extruder's own word in the newer reports,
    /// where the other means nothing).
    pub fn at_the_extruder(&self) -> Option<bool> {
        if self.newer && !self.hotends.is_empty() {
            return self.hotends[0].filament;
        }
        self.switch
    }

    /// The tray the printer prints from now (`get_curr_tray`).
    pub fn current_tray(&self) -> Option<&Tray> {
        if self.tray_now == "254" {
            return self.external.as_ref();
        }
        let now: i64 = self.tray_now.parse().ok()?;
        self.ams.iter().find_map(|ams| {
            let unit: i64 = ams.id.parse().ok()?;
            let slot = if unit < 16 {
                now - unit * 4
            } else {
                now - unit
            };
            ((0..4).contains(&slot))
                .then(|| ams.trays.iter().find(|tray| tray.id == slot.to_string()))
                .flatten()
        })
    }

    /// What an AMS unit is called: by its model and the letter its slots
    /// have (AMSDryCtrlDialog.cpp l.336), a rack's by its model alone.
    pub fn unit_name(&self, ams: &Ams) -> String {
        let id: i64 = ams.id.parse().unwrap_or(0);
        let letter = char::from(b'A' + ((if id >= 128 { id - 128 } else { id }) % 26) as u8);
        match ams.kind {
            2 | 5 => format!("AMS lite {letter}"),
            3 => format!("AMS 2 Pro {letter}"),
            4 => format!("AMS HT {letter}"),
            6 => "AMS 3H".into(),
            7 => "AMS 3P".into(),
            _ => format!("AMS {letter}"),
        }
    }

    /// `has_nozzle_rack`: the printer says it has one, or names a nozzle in
    /// it.
    pub fn has_rack(&self) -> bool {
        self.rack_told || self.rack_named()
    }

    /// Whether the report names any place of a rack.
    pub fn rack_named(&self) -> bool {
        self.nozzles.iter().any(|n| (n.id >> 4) & 0xF == 1)
    }

    /// The nozzle on an extruder, as the printer counts them.
    pub fn nozzle_on(&self, extruder: i64) -> Option<&Nozzle> {
        let (_, id) = self.mounted.iter().find(|(e, _)| *e == extruder)?;
        self.nozzles.iter().find(|nozzle| nozzle.id == *id)
    }

    /// The extruder the slot with this number feeds, as the printer counts
    /// them.
    pub fn extruder_of(&self, number: i64) -> Option<i64> {
        if self.holds(number) {
            return holder_extruder(number);
        }
        let (unit, _) = self.slot(number);
        self.ams
            .iter()
            .find(|ams| ams.id == unit)
            .map(|ams| ams.extruder)
    }

    /// `tray_index_of`: the number a send names a slot by.
    pub fn number(&self, ams_id: &str, slot: &str) -> i64 {
        let id: i64 = ams_id.parse().unwrap_or(0);
        if self.holds(id) {
            return id;
        }
        let kind = self
            .ams
            .iter()
            .find(|ams| ams.id == ams_id)
            .map_or(1, |ams| ams.kind);
        slot_number(kind, id, slot.parse().unwrap_or(0))
    }

    /// `decode_tray_index`: the unit and slot a number names; a rack's
    /// first, whose numbers would read as AMS 7 to 11.
    pub fn slot(&self, number: i64) -> (String, String) {
        for ams in self.ams.iter().filter(|ams| ams.is_rack()) {
            let slot = (number - slot_number(ams.kind, 0, 0)).to_string();
            if ams.trays.iter().any(|tray| tray.id == slot) {
                return (ams.id.clone(), slot);
            }
        }
        if self.holds(number) {
            return (number.to_string(), "0".into());
        }
        ((number / 4).to_string(), (number % 4).to_string())
    }

    /// The tray a number names: of an AMS that is there, or a rack's spool
    /// holder.
    pub fn tray(&self, number: i64) -> Option<&Tray> {
        let (unit, slot) = self.slot(number);
        if self.holds(number) {
            return self.holders.iter().find(|tray| tray.id == unit);
        }
        let ams = self.ams.iter().find(|ams| ams.id == unit)?;
        ams.trays.iter().find(|tray| tray.id == slot)
    }

    /// What a slot is called: a rack's by its number ("1" to "9"), its
    /// holders "1-Ext" to "9-Ext" (`rack_tray_label`), any other "A1".
    pub fn tray_name(&self, number: i64) -> String {
        if self.is_rack() {
            match number {
                28..=36 => return (number - 27).to_string(),
                37..=45 => return (number - 36).to_string(),
                247..=255 => return format!("{}-Ext", 256 - number),
                _ => {}
            }
        }
        if self.is_two() {
            match number {
                254 => return "Ext-L".into(),
                255 => return "Ext-R".into(),
                _ => {}
            }
        }
        super::mapping::tray_name(number)
    }

    /// `slot_reported`.
    fn reported(&self, unit: i64, slot: i64) -> bool {
        let (unit, slot) = (unit.to_string(), slot.to_string());
        self.ams
            .iter()
            .any(|ams| ams.id == unit && ams.trays.iter().any(|tray| tray.id == slot))
            || self.holders.iter().any(|tray| tray.id == unit)
    }

    /// `rack_bound_slots` (AmsTypes.hpp `bound_slot`): for each nozzle of
    /// the rack the slot it is fed from: the one it says; else its own of
    /// a rack AMS with a slot for every nozzle (never a TPU285 nozzle's);
    /// else its spool holder.
    pub fn bound_slots(&self) -> Vec<(i64, i64, &Nozzle)> {
        if !self.is_rack() {
            return Vec::new();
        }
        let rack = self.ams.iter().find(|ams| ams.is_rack());
        let size = self.nozzles.iter().filter(|n| n.on_rack()).count();
        self.nozzles
            .iter()
            .filter(|nozzle| nozzle.on_rack())
            .filter_map(|nozzle| {
                if let Some(snow) = nozzle.snow.filter(|snow| *snow >= 0) {
                    let (unit, slot) = ((snow >> 8) & 0xFF, snow & 0xFF);
                    if self.reported(unit, slot) {
                        return Some((unit, if is_holder(unit) { 0 } else { slot }, nozzle));
                    }
                }
                let place = nozzle.place();
                if let Some(rack) = rack.filter(|rack| !nozzle.thick() && rack.trays.len() == size)
                    && let Ok(unit) = rack.id.parse()
                    && self.reported(unit, place)
                {
                    return Some((unit, place, nozzle));
                }
                let holder = 255 - place;
                self.reported(holder, 0).then_some((holder, 0, nozzle))
            })
            .collect()
    }

    /// The rack nozzle the slot with this number feeds.
    pub fn nozzle_of(&self, number: i64) -> Option<&Nozzle> {
        self.bound_slots()
            .into_iter()
            .find(|(unit, slot, _)| self.number(&unit.to_string(), &slot.to_string()) == number)
            .map(|(_, _, nozzle)| nozzle)
    }

    /// The numbers of the slots a plate can be printed from: every AMS
    /// slot; of a rack's AMS and holders those that feed a nozzle
    /// (BambuReprint.cpp `trays_of`).
    pub fn offered(&self) -> Vec<i64> {
        let bound = self.bound_slots();
        let feeds = |unit: i64, slot: i64| bound.iter().any(|(u, s, _)| (*u, *s) == (unit, slot));
        let mut numbers = Vec::new();
        for ams in &self.ams {
            let unit: i64 = ams.id.parse().unwrap_or(0);
            for tray in &ams.trays {
                let slot: i64 = tray.id.parse().unwrap_or(0);
                if !ams.is_rack() || feeds(unit, slot) {
                    numbers.push(slot_number(ams.kind, unit, slot));
                }
            }
        }
        if self.is_rack() || self.is_two() {
            let mut holders: Vec<i64> = self
                .holders
                .iter()
                .filter_map(|tray| tray.id.parse().ok())
                .filter(|id| self.holds(*id) && (!self.is_rack() || feeds(*id, 0)))
                .collect();
            holders.sort_unstable();
            numbers.extend(holders);
        }
        numbers
    }

    /// Reads one report (`parse_json`). Answers whether it was a push
    /// report.
    pub fn read(&mut self, message: &str) -> bool {
        let Ok(root) = serde_json::from_str::<Value>(message) else {
            return false;
        };
        if let Some(info) = root.get("info")
            && info["command"] == "get_version"
            && let Some(modules) = info["module"].as_array()
        {
            self.versions = true;
            self.modules = modules
                .iter()
                .map(|m| {
                    let field = |key: &str| text(&m[key]).unwrap_or_default();
                    (field("name"), field("sw_ver"), field("hw_ver"), field("sn"))
                })
                .collect();
        }
        let Some(print) = root.get("print") else {
            return false;
        };
        match print["command"].as_str() {
            Some("push_status") => {
                self.read_status(print);
                self.reports += 1;
                true
            }
            Some("project_file") => {
                if unsigned_refusal(print) {
                    self.refusals += 1;
                    self.secured = Some(true);
                }
                false
            }
            Some("get_auto_nozzle_mapping") => {
                let said = |key: &str| text(&print[key]).unwrap_or_default();
                let result = said("result");
                let mut reason = said("reason");
                if reason.is_empty() {
                    reason.clone_from(&result);
                }
                if let Some(number) = print["errno"].as_i64().filter(|number| *number != 0) {
                    reason = format!("{reason} {number}");
                }
                self.nozzle_reply = Some(NozzleReply {
                    sequence: text(&print["sequence_id"])
                        .or_else(|| integer(&print["sequence_id"]).map(|n| n.to_string()))
                        .unwrap_or_default(),
                    refused: ["fail", "failed"].contains(&result.to_lowercase().as_str()),
                    reason,
                });
                false
            }
            Some("extrusion_cali_get") => {
                self.pa.read(print);
                false
            }
            Some("extrusion_cali_sel") => {
                self.read_profile(print);
                false
            }
            _ => false,
        }
    }

    /// The printer's answer to a slot's "PA Profile".
    fn read_profile(&mut self, p: &Value) {
        let (Some(number), Some(index)) = (integer(&p["tray_id"]), integer(&p["cali_idx"])) else {
            return;
        };
        let place = self.ams.iter().enumerate().find_map(|(at, ams)| {
            let of = |tray: &Tray| self.number(&ams.id, &tray.id) == number;
            Some((at, ams.trays.iter().position(of)?))
        });
        let holder = self
            .holders
            .iter()
            .position(|tray| tray.id == number.to_string());
        let tray = match (place, holder) {
            (_, Some(at)) => self.holders.get_mut(at),
            (Some((ams, tray)), _) => self.ams[ams].trays.get_mut(tray),
            _ if number == 254 => self.external.as_mut(),
            _ => None,
        };
        if let Some(tray) = tray {
            tray.cali_idx = Some(index);
        }
    }

    fn read_status(&mut self, p: &Value) {
        let before = self.job();
        if let Some(v) = integer(&p["cali_version"]) {
            self.cali_version = Some(v);
        }
        if let Some(v) = integer(&p["mc_percent"]) {
            self.percent = Some(v);
        }
        if let Some(v) = integer(&p["mc_remaining_time"]) {
            self.left = Some(v * 60);
        }
        if let Some(v) = integer(&p["print_error"]) {
            self.print_error = v;
        }
        if let Some(v) = p["support_send_to_sd"].as_bool() {
            self.takes_files = Some(v);
        }
        if let Some(v) = p["sdcard"].as_bool() {
            self.sdcard = Some(v);
        }
        if let Some(v) = text(&p["gcode_state"]) {
            self.print_status = v;
        }
        if let Some(v) = text(&p["job_id"]) {
            self.job_id = v;
        } else if let Some(v) = integer(&p["job_id"]) {
            self.job_id = v.to_string();
        }
        if let Some(v) = text(&p["subtask_name"]) {
            self.subtask = v;
        }
        if let Some(v) = integer(&p["layer_num"]) {
            self.layer = Some(v);
        }
        if let Some(v) = integer(&p["total_layer_num"]) {
            self.total_layers = Some(v);
        }
        if let Some(v) = text(&p["gcode_file"]) {
            self.gcode_file = v;
        }
        // Of another print nothing stands but what this report says.
        // A name told only now is not another name.
        let now = self.job();
        let other = |was: &str, is: &str| !was.is_empty() && was != is;
        if (now.3 && !before.3)
            || other(&before.0, &now.0)
            || other(&before.1, &now.1)
            || other(&before.2, &now.2)
        {
            self.another_print();
            self.skipped.clear();
            self.plate = None;
        }
        if let Some(plate) = integer(&p["plate_idx"]).and_then(|n| u32::try_from(n).ok()) {
            self.plate = Some(plate).filter(|plate| *plate > 0);
        }
        if let Some(gone) = p["s_obj"].as_array() {
            self.skipped = gone.iter().filter_map(integer).collect();
            self.told.skipped = true;
        }
        self.told.layer |= integer(&p["layer_num"]).is_some();
        self.told.total_layers |= integer(&p["total_layer_num"]).is_some();
        if let Some(v) = integer(&p["stg_cur"]) {
            self.stage = Some(v);
        }
        self.read_calibration(p);
        let pair = |now: &Value, target: &Value, was: Option<(f64, f64)>| match (
            number(now),
            number(target),
        ) {
            (None, None) => was,
            (now, target) => {
                let (old_now, old_target) = was.unwrap_or((0.0, 0.0));
                Some((now.unwrap_or(old_now), target.unwrap_or(old_target)))
            }
        };
        self.nozzle = pair(&p["nozzle_temper"], &p["nozzle_target_temper"], self.nozzle);
        self.bed = pair(&p["bed_temper"], &p["bed_target_temper"], self.bed);
        if let Some(v) = number(&p["chamber_temper"]) {
            self.chamber = Some(v);
        }
        if let Some(fun) = p["fun"].as_str()
            && let Some(secured) = secured_bit(fun)
        {
            self.secured = Some(secured);
        }
        if let Some(fun) = p["fun"].as_str()
            && let Ok(bits) = u64::from_str_radix(fun.trim().trim_start_matches("0x"), 16)
        {
            self.user_filaments |= (bits >> 11) & 1 == 1;
            self.homing = (bits >> 32) & 1 == 1;
            self.skips = (bits >> 49) & 1 == 1;
            self.rack_told = (bits >> 60) & 1 == 1;
        }
        if let Some(fun2) = p["fun2"].as_str() {
            let digits = fun2.trim().trim_start_matches("0x");
            self.emmc = digits
                .chars()
                .last()
                .and_then(|c| c.to_digit(16))
                .is_some_and(|d| d & 1 == 1);
            // Bit 5, in the second digit from the right.
            self.remote_dry = (digits.chars().rev().nth(1))
                .and_then(|c| c.to_digit(16))
                .is_some_and(|d| d & 2 == 2);
        }
        if ["cfg", "fun", "aux", "stat"]
            .iter()
            .all(|key| p.get(key).is_some())
        {
            self.newer = true;
        }
        for (key, flag) in [
            ("support_update_remain", &mut self.has_remain),
            ("support_filament_backup", &mut self.has_backup),
        ] {
            if let Some(v) = p[key].as_bool() {
                *flag = v;
            }
        }
        for (key, flag) in [
            ("insert_flag", &mut self.read_insert),
            ("power_on_flag", &mut self.read_start),
            ("calibrate_remain_flag", &mut self.read_remain),
        ] {
            if let Some(v) = p["ams"][key].as_bool() {
                *flag = Some(v);
            }
        }
        self.watch.read(p, self.newer);
        if let Some(cfg) = p["cfg"].as_str().filter(|_| self.newer)
            && let Ok(bits) = u64::from_str_radix(cfg.trim().trim_start_matches("0x"), 16)
        {
            let on = |at: u32| Some((bits >> at) & 1 == 1);
            self.read_insert = on(0);
            self.read_start = on(1);
            self.read_remain = on(18);
            self.backup = on(19);
        } else if let Some(v) = integer(&p["home_flag"]).filter(|v| *v >= 0 && !self.newer) {
            self.read_remain = Some((v >> 7) & 1 == 1);
            self.backup = Some((v >> 10) & 1 == 1);
        }
        if let Some(v) = integer(&p["ams_status"]) {
            self.ams_status = Some((v >> 8) & 0xFF);
        }
        // l.1530: 1 there, 0 not; anything else says nothing.
        if let Some(v) = integer(&p["hw_switch_state"]) {
            self.switch = [Some(false), Some(true)].get(v as usize).copied().flatten();
        }
        if let Some(v) = integer(&p["flag3"]) {
            self.edit_in_print = (v >> 3) & 1 == 1;
        }
        if let Some(v) = p["support_user_preset"].as_bool() {
            self.user_filaments = v;
        }
        if let Some(v) = integer(&p["home_flag"]).filter(|v| *v >= 0) {
            self.user_filaments |= (v >> 22) & 1 == 1;
        }
        if let Some(v) = p["support_print_without_sd"].as_bool() {
            self.without_sd = v;
        }
        if let Some(v) = number(&p["nozzle_diameter"]) {
            self.nozzle_diameter = Some(v);
        }
        if let Some(v) = text(&p["nozzle_type"]) {
            self.nozzle_type = Some(v);
        }
        if let Some(ams) = p.get("ams") {
            self.read_ams(ams);
        }
        // l.5387: the holders are the printer's whole list each time.
        if let Some(list) = p["vir_slot"].as_array() {
            self.holders = list
                .iter()
                .filter_map(|slot| {
                    let mut tray = Tray {
                        id: text(&slot["id"])?,
                        ..Tray::default()
                    };
                    tray.read(slot);
                    tray.exists = tray.ready();
                    Some(tray)
                })
                .collect();
        }
        // l.5404: in a report of the AMS, or by itself.
        if p.get("vt_tray").is_some() {
            let mut tray = Tray {
                id: "254".into(),
                ..Tray::default()
            };
            tray.read(&p["vt_tray"]);
            tray.exists = tray.ready();
            self.external = Some(tray);
        } else if p.get("ams").is_some() {
            self.external = None;
        }
        self.read_device(&p["device"]);
        // DeviceManager.cpp l.4383: `fan_gear` packs the three, else each.
        if let Some(gear) = integer(&p["fan_gear"]) {
            self.fan_chamber = Some((gear >> 16) & 0xFF);
            self.fan_aux = Some((gear >> 8) & 0xFF);
            self.fan_part = Some(gear & 0xFF);
        } else {
            if let Some(v) = classic_fan_byte(&p["cooling_fan_speed"]) {
                self.fan_part = Some(v);
            }
            if let Some(v) = classic_fan_byte(&p["big_fan1_speed"]) {
                self.fan_aux = Some(v);
            }
            if let Some(v) = classic_fan_byte(&p["big_fan2_speed"]) {
                self.fan_chamber = Some(v);
            }
        }
        for (key, flag) in [
            ("support_aux_fan", &mut self.has_aux_fan),
            ("support_chamber_fan", &mut self.has_chamber_fan),
            ("support_chamber_temp_edit", &mut self.chamber_edit),
        ] {
            if let Some(v) = p[key].as_bool() {
                *flag = v;
            }
        }
        if let Some(v) = integer(&p["spd_lvl"]) {
            self.speed_level = Some(v);
        }
        if let Some(lights) = p["lights_report"].as_array() {
            for light in lights {
                if light["node"] == "chamber_light" {
                    self.light = Some(light["mode"] != "off");
                }
            }
        }
        if let Some(v) = integer(&p["home_flag"]) {
            self.home_flag = Some(v);
        }
        // l.4809: the list is the printer's whole list each time.
        if let Some(list) = p["hms"].as_array() {
            self.hms = list
                .iter()
                .filter_map(|item| Some((item["attr"].as_u64()?, item["code"].as_u64()?)))
                .collect();
        }
        if let Some(u) = p.get("upgrade_state").filter(|u| u.is_object()) {
            self.read_upgrade(u);
        }
    }

    /// `device`: its nozzles and how many extruders it has (l.6666-6733).
    fn read_device(&mut self, device: &Value) {
        if let Some(list) = device["nozzle"]["info"].as_array() {
            let exist = device["nozzle"]["exist"].as_i64();
            self.nozzles = list
                .iter()
                .filter_map(|item| {
                    let kind = item["type"].as_str().unwrap_or_default();
                    let id = integer(&item["id"])?;
                    Some(Nozzle {
                        id,
                        // BambuRackTemps.hpp: there, unless its bit says no.
                        exists: exist
                            .filter(|_| (0..31).contains(&id))
                            .is_none_or(|bits| (bits >> id) & 1 == 1),
                        temp: packed(&item["temp"]),
                        heating: (item["stat"].as_i64().unwrap_or(0) >> 3) & 3,
                        stat: item["stat"].as_i64().unwrap_or(0),
                        wear: item["wear"].as_i64().unwrap_or(0),
                        filament_id: text(&item["fila_id"]).unwrap_or_default(),
                        color: text(&item["color_m"]).unwrap_or_default(),
                        addr: item["addr_id"].as_i64().filter(|addr| *addr >= 0),
                        snow: item["snow"].as_i64(),
                        diameter: item["diameter"].as_f64().unwrap_or(0.0),
                        steel: match kind.get(2..4) {
                            Some("00") => "stainless_steel",
                            Some("01") => "hardened_steel",
                            _ => "",
                        },
                        flow: kind.chars().nth(1).unwrap_or('S').to_ascii_uppercase(),
                    })
                })
                .collect();
        }
        if let Some(state) = device["extruder"]["state"].as_i64() {
            self.extruders = Some(state & 0xF);
        }
        if let Some(list) = device["extruder"]["info"].as_array() {
            self.mounted = list
                .iter()
                .filter_map(|item| Some((item["id"].as_i64()?, item["hnow"].as_i64()?)))
                .collect();
        }
        if let Some(list) = device["extruder"]["info"].as_array() {
            self.hotends = list
                .iter()
                .filter_map(|item| {
                    Some(Extruder {
                        id: item["id"].as_i64()?,
                        temp: packed(&item["temp"]),
                        // Slot 255 is "nothing" (`slot_is_loaded`).
                        loaded: (item["snow"].as_i64())
                            .map(|snow| ((snow >> 8) & 0xFF, snow & 0xFF))
                            .filter(|(_, slot)| *slot != 255),
                        hotend: item["info"].as_i64().is_some_and(|v| (v >> 3) & 1 == 1),
                        filament: item["info"].as_i64().map(|v| (v >> 1) & 1 == 1),
                        doing: item["stat"].as_i64().map(|v| (v >> 8) & 0xFF),
                    })
                })
                .collect();
        }
        if let Some(bed) = packed(&device["bed_temp"]) {
            self.bed = Some(bed);
        }
        if let Some((now, target)) =
            packed(&device["ctc"]["info"]["temp"]).or_else(|| packed(&device["cham_temp"]))
        {
            self.chamber = Some(now);
            self.chamber_target = target;
        }
        if let Some(parts) = device["airduct"]["parts"].as_array() {
            let mut fans = [None; 3];
            for part in parts {
                if let (Some(id), Some(state)) = (part["id"].as_i64(), part["state"].as_i64())
                    && let Some(fan) = usize::try_from(((id >> 4) & 0x1FF) - 1)
                        .ok()
                        .and_then(|at| fans.get_mut(at))
                {
                    *fan = Some((state & 0xFF).min(100));
                }
            }
            self.airduct = Some(fans);
        }
    }

    /// `upgrade_state`, as l.4580-4670 read it (without the reference's
    /// hold count, which keeps "updating" shown for a few reports after
    /// the button: the page says what the printer says).
    fn read_upgrade(&mut self, u: &Value) {
        let up = &mut self.upgrade;
        if let Some(v) = text(&u["status"]) {
            up.status = v;
        }
        if let Some(v) =
            text(&u["progress"]).or_else(|| integer(&u["progress"]).map(|n| n.to_string()))
        {
            up.progress = v;
        }
        if let Some(v) = integer(&u["new_version_state"]) {
            up.new_version = v == 1;
        }
        if let Some(v) = u["force_upgrade"].as_bool() {
            up.forced = v;
        }
        if let Some(v) = text(&u["ota_new_version_number"]) {
            up.ota_new = v;
        }
        if let Some(v) = integer(&u["dis_state"]) {
            up.display = Some(v);
        } else {
            // "BBS compatibility with old version": from `status`.
            up.display = Some(match up.status.as_str() {
                "DOWNLOADING" | "FLASHING" | "UPGRADE_REQUEST" | "PRE_FLASH_START"
                | "PRE_FLASH_SUCCESS" => 2,
                "UPGRADE_SUCCESS" | "DOWNLOAD_FAIL" | "FLASH_FAIL" | "PRE_FLASH_FAIL"
                | "UPGRADE_FAIL" => 3,
                _ if up.new_version => 1,
                _ => 0,
            });
        }
        match u["new_ver_list"].as_array() {
            Some(list) => {
                up.versions = list
                    .iter()
                    .filter_map(|item| {
                        let name = text(&item["name"])?;
                        Some((
                            name,
                            text(&item["cur_ver"]).unwrap_or_default(),
                            text(&item["new_ver"]).unwrap_or_default(),
                        ))
                    })
                    .collect();
                if let Some((_, _, new)) = up.versions.iter().find(|(name, _, _)| name == "ota") {
                    up.ota_new = new.clone();
                }
            }
            None => up.versions.clear(),
        }
    }

    /// `is_axis_at_home`: whether `axis` ('x', 'y', 'z') is homed; a
    /// printer that does not say counts as homed.
    pub fn homed(&self, axis: char) -> bool {
        let Some(flag) = self.home_flag.filter(|flag| *flag >= 0) else {
            return true;
        };
        let bit = match axis {
            'x' => 0,
            'y' => 1,
            _ => 2,
        };
        (flag >> bit) & 1 == 1
    }

    /// The AMS block (DeviceManager.cpp l.4849-5200).
    fn read_ams(&mut self, block: &Value) {
        if let Some(now) = text(&block["tray_now"]) {
            self.tray_now = now;
        }
        let Some(units) = block["ams"].as_array() else {
            return;
        };
        let bits = |key: &str| {
            block[key]
                .as_str()
                .and_then(|text| i64::from_str_radix(text, 16).ok())
        };
        let ams_bits = bits("ams_exist_bits");
        let tray_bits = bits("tray_exist_bits");
        let mut seen = Vec::new();
        for unit in units {
            let Some(id) = text(&unit["id"]) else {
                continue;
            };
            let (kind, nozzle) = match unit["info"]
                .as_str()
                .and_then(|info| i64::from_str_radix(info, 16).ok())
            {
                Some(info) => (info & 0xF, (info >> 8) & 0xF),
                None => (1, 0),
            };
            // An AMS not set up yet; of a rack's it means the one extruder
            // (`ParseAmsInfo`, DeviceManager.cpp l.3762).
            let nozzle = match (kind, nozzle) {
                (RACK_A | RACK_B, 0xE) => 0,
                (_, 0xE) => continue,
                (_, nozzle) => nozzle,
            };
            seen.push(id.clone());
            let index = match self.ams.iter().position(|ams| ams.id == id) {
                Some(index) => index,
                None => {
                    self.ams.push(Ams {
                        id: id.clone(),
                        ..Ams::default()
                    });
                    self.ams.len() - 1
                }
            };
            let id_number: i64 = id.parse().unwrap_or(0);
            let ams = &mut self.ams[index];
            ams.kind = kind;
            ams.extruder = nozzle;
            ams.read_drying(unit);
            if let Some(bits) = ams_bits
                && let Some(at) = unit_bit(kind, id_number)
            {
                ams.exists = bit(bits, at);
            }
            let Some(trays) = unit["tray"].as_array() else {
                continue;
            };
            let mut tray_seen = Vec::new();
            for slot in trays {
                let Some(tray_id) = text(&slot["id"]) else {
                    continue;
                };
                tray_seen.push(tray_id.clone());
                let at = match ams.trays.iter().position(|tray| tray.id == tray_id) {
                    Some(at) => at,
                    None => {
                        ams.trays.push(Tray {
                            id: tray_id.clone(),
                            remain: -1,
                            ..Tray::default()
                        });
                        ams.trays.len() - 1
                    }
                };
                let tray = &mut ams.trays[at];
                tray.read(slot);
                let at = slot_bit(kind, id_number, tray_id.parse().unwrap_or(0));
                tray.exists = match (tray_bits, at) {
                    (Some(bits), Some(at)) => bit(bits, at),
                    // A unit that says nothing: a tray it describes is there.
                    _ => tray.ready(),
                };
                tray.present = tray_bits
                    .filter(|_| at.is_none() && id_number >= 128)
                    .map(|bits| bit(bits, 16 + id_number - 128));
            }
            ams.trays.retain(|tray| tray_seen.contains(&tray.id));
            ams.trays.sort_by(|a, b| a.id.cmp(&b.id));
        }
        self.ams.retain(|ams| seen.contains(&ams.id));
        self.ams
            .sort_by_key(|ams| ams.id.parse::<i64>().unwrap_or(i64::MAX));
    }
}

/// `get_bbl_monitor_time_dhm` (libslic3r/Utils.hpp l.725): "1d2h3m",
/// "2h3m", "3m".
pub fn time_dhm(seconds: i64) -> String {
    if seconds < 0 {
        return String::new();
    }
    let days = seconds / 86_400;
    let hours = seconds % 86_400 / 3_600;
    let minutes = seconds % 3_600 / 60;
    if days > 0 {
        format!("{days}d{hours}h{minutes}m")
    } else if hours > 0 {
        format!("{hours}h{minutes}m")
    } else {
        format!("{minutes}m")
    }
}
