//! A Bambu Lab printer through the UltraNet bridge: the page the template
//! is made from (StatusPanel.cpp), its readings from the printer's MQTT
//! reports (`ultranet::machine`) and its commands as the reference
//! publishes them (DeviceManager.cpp), each through the bridge's
//! `send_message_to_printer`, which the contract already has
//! (ULTRANET_BRIDGE.md section 5). The camera, Storage and a firmware
//! update need more of the bridge, proposed for a later protocol minor
//! (section 15, not in force): built here against that proposal and the
//! mock bridge, each drawn only when the bridge offers its methods, and
//! said to be unavailable, with why, when it answers protocol 1.0.
//! What is told to its AMS is in `bambu_ams`.

use crate::ultranet::client::{CAMERA, FILES, UPDATE};

use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
};

use serde_json::{Value, json};

use super::{
    Caps, Command, Confirm, Device, FanCap, Heater, HeaterCap, Hms, JogCap, RackNozzle, Reading,
    Slot, SpeedCap, bambu_ams, bambu_drying, bambu_options, bambu_service,
    parts::{self, Cannot, Part, Parts, Skipping},
};
use crate::ultranet::{
    client::{Client, Session as Link, sequence},
    live::Job,
    machine::{Machine, Nozzle, Tray},
    sent_parts::{Search, SentJob, SentPart},
};
use crate::words::{fill, tr};

pub struct Bambu {
    pub client: Arc<Client>,
    pub dev_id: String,
    /// The reference's `resources/hms`, for the HMS texts.
    pub hms_dir: Option<PathBuf>,
    /// The catalog's language ("de", "pt-BR"), for the HMS texts.
    pub language: String,
}

/// StatusPanel.cpp's ranges (`nozzle_temp_range`, `bed_temp_range`,
/// `nozzle_chamber_range`), the printer's own limit not being reported here.
const NOZZLE_MAX: f64 = 300.0;
const BED_MAX: f64 = 120.0;
const CHAMBER_MAX: f64 = 60.0;

/// An extruder as the printer counts them: 0 the right, 1 the left.
fn extruder_name(id: i64) -> String {
    tr(if id == 1 {
        "Left extruder"
    } else {
        "Right extruder"
    })
}

fn slot(name: String, active: bool, tray: &Tray) -> Slot {
    Slot {
        held: false,
        edit: false,
        name,
        kind: tray.display_type(),
        // Seen through is a colour the printer does not know.
        color: if tray.color.len() >= 6 && !tray.color[6..].starts_with("00") {
            format!("#{}", &tray.color[..6])
        } else {
            String::new()
        },
        loaded: tray.exists,
        active,
        remain: tray.remain,
        detail: tray.sub_brands.clone(),
        can: None,
    }
}

/// `rack_heaters` (BambuRackTemps.hpp): one entry for each place of a rack
/// that says how warm its nozzles are, in order; none for any other. The
/// nozzle in the extruder has no reading of its own there. The H2C's rack,
/// beside two extruders, tells no temperature: the reference shows nothing
/// of it there, here its places are listed with the nozzle each holds.
fn rack(m: &Machine) -> Vec<RackNozzle> {
    let on_rack = |n: &Nozzle| (n.id >> 4) & 0xF == 1;
    let beside_two = m.is_two() && m.rack_named();
    if !beside_two && !m.nozzles.iter().any(|n| on_rack(n) && n.temp.is_some()) {
        return Vec::new();
    }
    let mut places = BTreeMap::new();
    for n in &m.nozzles {
        let mounted = !on_rack(n);
        let Some(place) = n.addr.or((!mounted).then_some(n.id & 0xF)) else {
            continue;
        };
        if !(0..=15).contains(&place) || (!mounted && places.contains_key(&place)) {
            continue;
        }
        let temp = n.temp.filter(|_| n.exists && !mounted);
        let state = match (temp, n.heating) {
            // Only the H3C's kind of rack has these bits.
            (Some(_), state) if m.is_rack() => {
                ["idle", "heating", "holding", "cooling"][(state & 3) as usize]
            }
            _ => "",
        };
        places.insert(
            place,
            RackNozzle {
                name: (place + 1).to_string(),
                size: if n.diameter > 0.0 && beside_two {
                    let kind = match n.flow {
                        'H' => "High Flow",
                        'U' => "TPU High Flow",
                        'E' => "E3D High Flow",
                        _ => "Standard",
                    };
                    format!("{} mm {}", n.diameter, tr(kind))
                } else if n.diameter > 0.0 {
                    format!("{} mm", n.diameter)
                } else {
                    String::new()
                },
                present: mounted || n.exists,
                mounted,
                temp,
                state,
            },
        );
    }
    places.into_values().collect()
}

/// `get_stage_string` (DeviceManager.cpp l.59-137): the stage a print is on.
pub(super) fn stage(stage: i64) -> Option<String> {
    Some(tr(match stage {
        1 => "Auto bed leveling",
        2 => "Heatbed preheating",
        3 => "Sweeping XY mech mode",
        4 => "Changing filament",
        5 => "M400 pause",
        6 => "Paused due to filament runout",
        7 => "Heating hotend",
        8 => "Calibrating extrusion",
        9 => "Scanning bed surface",
        10 => "Inspecting first layer",
        11 => "Identifying build plate type",
        12 => "Calibrating Micro Lidar",
        13 => "Homing toolhead",
        14 => "Cleaning nozzle tip",
        15 => "Checking extruder temperature",
        16 => "Printing was paused by the user",
        17 => "Pause of front cover falling",
        18 => "Calibrating the micro lidar",
        19 => "Calibrating extrusion flow",
        20 => "Paused due to nozzle temperature malfunction",
        21 => "Paused due to heat bed temperature malfunction",
        22 => "Filament unloading",
        23 => "Skip step pause",
        24 => "Filament loading",
        25 => "Motor noise calibration",
        26 => "Paused due to AMS lost",
        27 => "Paused due to low speed of the heat break fan",
        28 => "Paused due to chamber temperature control error",
        29 => "Cooling chamber",
        30 => "Paused by the G-code inserted by user",
        31 => "Motor noise showoff",
        32 => "Nozzle filament covered detected pause",
        33 => "Cutter error pause",
        34 => "First layer error pause",
        35 => "Nozzle clog pause",
        _ => return None,
    }))
}

/// A fan's 0..255 as the popup's percent in tens (StatusPanel.cpp l.2694:
/// `round(speed / 25.5) * 10`).
fn fan_percent(byte: i64) -> u32 {
    ((byte as f64 / 25.5).round() * 10.0).clamp(0.0, 100.0) as u32
}

/// The HMS item (`HMSItem::parse_hms_info`, `get_long_error_code`).
pub fn hms_of(attr: u64, code: u64) -> (String, i64, String) {
    let module = (attr >> 24) & 0xFF;
    let number = (attr >> 16) & 0xFF;
    let part = (attr >> 8) & 0xFF;
    let level = (code >> 16) as i64;
    let level = if (1..=4).contains(&level) { level } else { 0 };
    let long = format!(
        "{module:02X}{number:02X}{part:02X}00000{level:01X}{:04X}",
        code & 0xFFFF
    );
    let module_name = match module {
        3 => "MC".to_owned(),
        5 => "MainBoard".to_owned(),
        7 => "AMS".to_owned(),
        8 => "TH".to_owned(),
        12 => "XCam".to_owned(),
        other => format!("{}0x{other:x}", tr("Unknown")),
    };
    (long, level, module_name)
}

fn level_said(level: i64) -> String {
    match level {
        1 => tr("Fatal"),
        2 => tr("Serious"),
        3 => tr("Common"),
        4 => tr("Info"),
        _ => tr("Unknown"),
    }
}

/// The HMS texts of one file, by their long code.
type Texts = Arc<HashMap<String, String>>;

/// The texts of one HMS file (`device_hms` in the language), read once.
fn hms_texts(file: PathBuf, language: &str) -> Texts {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Texts>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Mutex::default);
    if let Some(found) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&file) {
        return found.clone();
    }
    let mut texts = HashMap::new();
    if let Some(json) = std::fs::read_to_string(&file)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
    {
        for item in json["data"]["device_hms"][language]
            .as_array()
            .into_iter()
            .flatten()
        {
            if let (Some(code), Some(intro)) = (item["ecode"].as_str(), item["intro"].as_str()) {
                texts.insert(code.to_uppercase(), intro.to_owned());
            }
        }
    }
    let texts = Arc::new(texts);
    cache
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(file, texts.clone());
    texts
}

impl Bambu {
    fn machine(&self) -> Result<Machine, String> {
        let remote = self.client.remote(&self.dev_id);
        if remote.session != Link::Connected || !remote.machine.ready() {
            return Err(tr("Offline"));
        }
        Ok(remote.machine)
    }

    /// An HMS message's text: the printer model's file (the serial's first
    /// three characters), in the language, else English
    /// (HMSQuery::describe_error, without its cloud refresh).
    fn hms_text(&self, long: &str) -> String {
        let Some(dir) = &self.hms_dir else {
            return String::new();
        };
        let kind: String = self.dev_id.chars().take(3).collect();
        for language in [self.language.as_str(), "en"] {
            let file = dir.join(format!("hms_{language}_{kind}.json"));
            if let Some(text) = hms_texts(file, language).get(long) {
                return text.clone();
            }
        }
        fill(
            &tr("Printer error %s - see the printer screen or Bambu's error-code page"),
            &[&long],
        )
    }

    fn publish(&self, message: Value) -> Result<(), String> {
        let ret = self.client.publish(&self.dev_id, &message, 1)?;
        if ret != 0 {
            return Err(format!("The printer was not sent the command ({ret})."));
        }
        Ok(())
    }

    /// The file the printer is on, when this app sent it and the printer can
    /// skip objects of it (SkipObjects.cpp `Bambu::refusal`).
    fn skippable(&self, m: &Machine) -> Result<Arc<SentJob>, Cannot> {
        if !m.skips {
            return Err(parts::unsupported(NO_SKIPS));
        }
        takes_commands(m).map_err(|why| parts::unsupported(&why))?;
        let unknown = |why| Err(Cannot::new(409, "not_from_edgeslicer", why));
        let waits = || {
            self.client.ask_all(&self.dev_id, m.print);
            Err(Cannot::new(409, "printer_error", WAITS))
        };
        let sent = match self.client.sent_job(&self.dev_id, m) {
            Search::Found(sent) => sent,
            Search::Unclear => return unknown(UNCLEAR),
            Search::Later => return unknown(LATER),
            Search::Other => return unknown(OTHER),
            Search::Waits => return waits(),
            Search::None => return unknown(NOT_SENT),
        };
        if !sent.labelled || sent.parts.is_empty() {
            return Err(Cannot::new(409, "labels_off", parts::LABELS_OFF));
        }
        if sent.parts.len() > MOST_SKIPS {
            return Err(parts::unsupported(TOO_MANY));
        }
        // Until then what it left out of this print is not known, and the
        // last one could be left out with it.
        if !m.told.skipped {
            return waits();
        }
        Ok(sent)
    }

    fn skipping(&self, m: &Machine) -> Skipping {
        if !is_on(m) {
            return Skipping::Not;
        }
        match self.skippable(m) {
            Err(cannot) => Skipping::Cannot(cannot),
            Ok(sent) => Skipping::Can {
                total: sent.parts.len(),
                skipped: (sent.parts.iter())
                    .filter(|part| m.skipped.contains(&part.number))
                    .count(),
            },
        }
    }

    /// Why a part of section 15 cannot be had from the bridge running.
    fn needs(&self, methods: &[&str]) -> String {
        format!(
            "This needs a newer UltraNet bridge ({}).",
            methods.join(", ")
        )
    }

    /// A section 15 request, its `ret` checked.
    fn bridge(&self, method: &str, params: Value) -> Result<Value, String> {
        let result = self.client.ask(method, params)?;
        match result["ret"].as_i64() {
            Some(0) => Ok(result),
            ret => Err(match result["refused"].as_str() {
                Some(why) if !why.is_empty() => self.client.scrub(why),
                _ => format!("The printer did not take it ({}).", ret.unwrap_or(-1)),
            }),
        }
    }

    /// `publish_gcode`.
    fn gcode(&self, gcode: &str) -> Result<(), String> {
        self.publish(json!({ "print": { "command": "gcode_line", "param": gcode, "sequence_id": sequence() } }))
    }
}

/// Every `print` and `system` command of a printer not in Developer Mode is
/// refused unsigned (BambuSendDiagnosis.cpp l.131).
/// SkipObjects.hpp `Bambu::Msg`, and `MAX_OBJECTS`.
const NOT_SENT: &str =
    "Skipping objects on this Bambu printer works for prints sent from EdgeSlicer.";
const NO_SKIPS: &str = "This printer's firmware doesn't support skipping objects. Update the printer's firmware and try again.";
const TOO_MANY: &str = "This plate has more than 64 objects. Bambu printers can only skip objects on plates with up to 64.";
const MOST_SKIPS: usize = 64;
/// Its own.
const LATER: &str = "This may not be the print this app sent: another one of that name ran since, or the app was closed or away from the printer meanwhile. So its objects can't be skipped from here.";
const OTHER: &str = "The printer is on another file of this name: it has other layers than the one this app sent, so its objects can't be skipped from here.";
const WAITS: &str =
    "The printer has not said yet what it has printed so far. Look again in a moment.";
const UNCLEAR: &str = "Different files of this name were sent to the printer, and it doesn't say which one is printing, so its objects can't be skipped from here.";

/// Only a print that runs or is paused has objects to skip.
fn is_on(m: &Machine) -> bool {
    matches!(m.print_status.as_str(), "RUNNING" | "PAUSE")
}

fn takes_commands(m: &Machine) -> Result<(), String> {
    if m.secured == Some(true) {
        return Err(tr(
            "This printer is not in Developer Mode, so it rejects commands from EdgeSlicer. Turn on LAN Only + Developer Mode on the printer.",
        ));
    }
    Ok(())
}

impl Device for Bambu {
    fn caps(&self) -> Result<Caps, String> {
        let m = self.machine()?;
        // Of two extruders the left first, by the printer's own number.
        let mut heaters: Vec<HeaterCap> = if m.is_two() {
            [1, 0]
                .map(|id| HeaterCap {
                    id: format!("nozzle{id}"),
                    label: extruder_name(id),
                    max: NOZZLE_MAX,
                    settable: true,
                })
                .into()
        } else {
            vec![HeaterCap {
                id: "nozzle".into(),
                label: tr("Nozzle"),
                max: NOZZLE_MAX,
                settable: true,
            }]
        };
        heaters.push(HeaterCap {
            id: "bed".into(),
            label: tr("Bed"),
            max: BED_MAX,
            settable: true,
        });
        if m.chamber.is_some() {
            heaters.push(HeaterCap {
                id: "chamber".into(),
                label: tr("Chamber"),
                max: CHAMBER_MAX,
                // Read only unless the printer says it can be set
                // (`is_support_chamber_edit`).
                settable: m.chamber_edit,
            });
        }
        let mut fans = vec![FanCap {
            id: "part".into(),
            label: tr("Part"),
            settable: true,
        }];
        if m.has_aux_fan {
            fans.push(FanCap {
                id: "aux".into(),
                label: tr("Aux"),
                settable: true,
            });
        }
        if m.has_chamber_fan {
            fans.push(FanCap {
                id: "chamber".into(),
                label: tr("Cham"),
                settable: true,
            });
        }
        // An H2's fans are named by its air duct, and take a message of
        // their own; without that report what a fan of these printers takes
        // is not certain, so it is only shown.
        let special = m.is_two() || m.is_rack();
        if special {
            match m.airduct {
                Some(reported) => {
                    fans = [("part", "Part"), ("aux", "Aux"), ("chamber", "Cham")]
                        .into_iter()
                        .zip(reported)
                        .filter(|(_, percent)| percent.is_some())
                        .map(|((id, label), _)| FanCap {
                            id: id.into(),
                            label: tr(label),
                            settable: true,
                        })
                        .collect();
                }
                None => fans.iter_mut().for_each(|fan| fan.settable = false),
            }
        }
        Ok(Caps {
            fine: false,
            tools: 0,
            timelapse: false,
            family: "bambu",
            pause: true,
            resume: true,
            stop: true,
            clear: false,
            heaters,
            fans,
            speed: Some(SpeedCap::Levels(vec![
                (1, tr("Silent")),
                (2, tr("Standard")),
                (3, tr("Sport")),
                (4, tr("Ludicrous")),
            ])),
            light: Some("chamber_light".into()),
            jog: Some(JogCap {
                // `is_core_xy`: every printer the bridge reaches but the A1
                // series (whose serials start "039" and "030").
                z_label: if self.dev_id.starts_with("039") || self.dev_id.starts_with("030") {
                    "Z".into()
                } else {
                    tr("Bed")
                },
                // `G0 E10` does not say which of two extruders, or which
                // slot of a rack, it moves.
                extrude: !special,
            }),
            home_only: false,
            slots: Some("ams"),
            camera: false,
            camera_page: false,
            hms: true,
            versions: true,
            camera_frames: self.client.offers(&CAMERA),
            storage: self.client.offers(&FILES),
            update: self.client.offers(&UPDATE),
            unavailable: [
                ("camera", &CAMERA[..]),
                ("storage", &FILES[..]),
                ("update", &UPDATE[..]),
            ]
            .into_iter()
            .filter(|(_, methods)| !self.client.offers(methods))
            .map(|(part, methods)| (part, self.needs(methods)))
            .collect(),
        })
    }

    fn read(&self, caps: &Caps) -> Result<Reading, String> {
        let m = self.machine()?;
        let state = match m.print_status.as_str() {
            "IDLE" => "idle",
            "PREPARE" | "SLICING" => "preparing",
            "RUNNING" => "printing",
            "PAUSE" => "paused",
            "FINISH" => "finished",
            "FAILED" => "cancelled",
            _ => "idle",
        };
        let on_job = m.printing() || m.print_status == "FINISH";
        let said = match (state, m.stage.and_then(stage)) {
            ("printing" | "paused", Some(stage)) => stage,
            _ => super::state_said(state),
        };
        let mut heaters = Vec::new();
        for hotend in m.hotends.iter().filter(|_| m.is_two()) {
            if let Some((now, target)) = hotend.temp {
                heaters.push(Heater {
                    id: format!("nozzle{}", hotend.id),
                    now,
                    target,
                });
            }
        }
        // A newer printer says it of its extruder alone.
        let nozzle = m.nozzle.or(m.hotends.first().and_then(|e| e.temp));
        if let Some((now, target)) = nozzle.filter(|_| !m.is_two()) {
            heaters.push(Heater {
                id: "nozzle".into(),
                now,
                target,
            });
        }
        if let Some((now, target)) = m.bed {
            heaters.push(Heater {
                id: "bed".into(),
                now,
                target,
            });
        }
        if let Some(now) = m.chamber {
            heaters.push(Heater {
                id: "chamber".into(),
                now,
                target: m.chamber_target,
            });
        }
        let mut fans = Vec::new();
        for (id, value) in [
            ("part", m.fan_part),
            ("aux", m.fan_aux),
            ("chamber", m.fan_chamber),
        ] {
            if let Some(value) = value
                && caps.fans.iter().any(|f| f.id == id)
            {
                fans.push((id.to_owned(), fan_percent(value)));
            }
        }
        if let Some(reported) = m.airduct.filter(|_| m.is_two() || m.is_rack()) {
            fans = ["part", "aux", "chamber"]
                .into_iter()
                .zip(reported)
                .filter_map(|(id, percent)| Some((id.to_owned(), percent? as u32)))
                .collect();
        }
        let mut slots: Vec<(String, Vec<Slot>)> = m
            .ams
            .iter()
            .map(|ams| {
                let unit = ams.id.parse::<i64>().unwrap_or(0);
                let trays = ams
                    .trays
                    .iter()
                    .map(|tray| {
                        let id = m.number(&ams.id, &tray.id);
                        let own = tray.id.parse().unwrap_or(0);
                        Slot {
                            can: Some(bambu_ams::allowed(&m, unit, own)),
                            ..slot(m.tray_name(id), m.feeding(unit, own) == Some(true), tray)
                        }
                    })
                    .collect();
                let name = match () {
                    () if m.is_two() => {
                        format!("{} · {}", m.unit_name(ams), extruder_name(ams.extruder))
                    }
                    () if ams.is_rack() || unit >= 128 => m.unit_name(ams),
                    () => format!("{} {}", tr("AMS"), unit + 1),
                };
                (name, trays)
            })
            .collect();
        if m.is_two() || m.is_rack() {
            // "Ext-L" before "Ext-R", "1-Ext" before "9-Ext".
            let mut holders: Vec<(i64, &Tray)> = (m.holders.iter())
                .filter_map(|tray| Some((tray.id.parse().ok()?, tray)))
                .collect();
            holders.sort_by_key(|(id, _)| if m.is_two() { *id } else { -id });
            let held: Vec<Slot> = holders
                .into_iter()
                .map(|(id, tray)| Slot {
                    can: Some(bambu_ams::allowed(&m, id, 0)),
                    ..slot(m.tray_name(id), m.loaded(id), tray)
                })
                .collect();
            if !held.is_empty() {
                slots.push((tr("Ext Spool"), held));
            }
        }
        // The one holder of a printer with one extruder
        // (`ams_support_virtual_tray`).
        else if let Some(tray) = &m.external {
            let held = Slot {
                can: Some(bambu_ams::allowed(&m, 254, 0)),
                ..slot("Ext".into(), m.feeding(254, 0) == Some(true), tray)
            };
            slots.push((tr("Ext Spool"), vec![held]));
        }
        let hms = m
            .hms
            .iter()
            .map(|(attr, code)| {
                let (long, level, module) = hms_of(*attr, *code);
                Hms {
                    text: self.client.scrub(&self.hms_text(&long)),
                    code: long,
                    level: level_said(level),
                    module,
                }
            })
            .collect();
        let homed: String = ['x', 'y', 'z'].iter().filter(|a| m.homed(**a)).collect();
        Ok(Reading {
            extruder: None,
            state: state.into(),
            said,
            file: self.client.scrub(if m.subtask.is_empty() {
                &m.gcode_file
            } else {
                &m.subtask
            }),
            percent: m.percent.filter(|_| on_job).map(|p| p.clamp(0, 100) as u32),
            left: m.left.filter(|_| on_job).map(|l| l.max(0) as u32),
            layer: m.layer.filter(|_| on_job).map(|l| l.max(0) as u32),
            total_layers: m.total_layers.filter(|_| on_job).map(|l| l.max(0) as u32),
            message: if m.print_error != 0 {
                self.hms_text(&format!("{:08X}", m.print_error))
            } else {
                String::new()
            },
            heaters,
            rack: rack(&m),
            fans,
            speed: m.speed_level,
            light: m.light,
            storage: m.sdcard,
            homed: m.home_flag.map(|_| homed),
            slots,
            withdraw: bambu_ams::withdraw(&m),
            panels: json!({
                "ams": bambu_options::ams(&m),
                "print": bambu_options::print(&m),
                "calibration": bambu_service::calibration(&m),
                "parts": bambu_service::parts(&m),
                "drying": bambu_drying::units(&m),
            }),
            camera: None,
            hms,
            versions: m
                .modules
                .iter()
                .map(|(name, sw, hw, sn)| {
                    (name.clone(), sw.clone(), hw.clone(), self.client.scrub(sn))
                })
                .collect(),
            update: m.upgrade.display.map(|_| m.upgrade.clone()),
            picture: self.client.picture_of(
                &self.dev_id,
                Job {
                    subtask: m.subtask.clone(),
                    gcode_file: m.gcode_file.clone(),
                    id: m.job_id.clone(),
                },
            ),
            skipping: self.skipping(&m),
        })
    }

    fn parts(&self) -> Result<Parts, Cannot> {
        let m = (self.machine()).map_err(|error| Cannot::new(409, "offline", error))?;
        let sent = match self.skippable(&m) {
            Ok(sent) => Some(sent),
            Err(cannot) if is_on(&m) => return Err(cannot),
            Err(_) => None,
        };
        let part = |part: &SentPart| Part {
            id: part.number.to_string(),
            name: Some(part.name.clone()).filter(|name| !name.is_empty()),
            center: parts::middle(&part.outline),
            outline: part.outline.clone(),
            skipped: m.skipped.contains(&part.number),
            current: false,
        };
        Ok(Parts {
            source: "bambu",
            printing: is_on(&m),
            job: parts::Job {
                file: format!("{}/{}/{}", m.print, m.job_id, m.subtask),
                ran: None,
                at: std::time::Instant::now(),
            },
            bed: sent.as_ref().and_then(|sent| sent.bed),
            all: sent.map_or_else(Vec::new, |sent| sent.parts.iter().map(part).collect()),
        })
    }

    /// `command_task_partskip`.
    fn skip(&self, ids: &[String]) -> Result<(), parts::Unskipped> {
        use parts::Unskipped::{Not, Unclear};
        let m = self.machine().map_err(Not)?;
        takes_commands(&m).map_err(Not)?;
        let numbers: Vec<i64> = (ids.iter())
            .map(|id| id.parse().map_err(|_| "no such object".to_owned()))
            .collect::<Result<_, _>>()
            .map_err(Not)?;
        self.publish(json!({ "print": {
            "command": "skip_objects", "obj_list": numbers, "sequence_id": sequence(),
        } }))
        .map_err(Unclear)
    }

    fn ask(&self, order: &bambu_ams::Order, printer: &str) -> Result<Confirm, String> {
        let m = self.machine()?;
        takes_commands(&m)?;
        Ok(bambu_ams::order(&m, order, printer)?.0)
    }

    fn command(&self, _caps: &Caps, command: &Command) -> Result<(), String> {
        let m = self.machine()?;
        takes_commands(&m)?;
        let print = |command: &str| {
            self.publish(
                json!({ "print": { "command": command, "param": "", "sequence_id": sequence() } }),
            )
        };
        match command {
            Command::Bambu(order) => {
                self.publish(bambu_ams::order(&m, order, "")?.1)?;
                // What a slot holds, then its "PA Profile".
                match bambu_ams::after(&m, order) {
                    Some(more) => self.publish(more),
                    None => Ok(()),
                }
            }
            // `command_task_pause`, `_resume`, `_abort`.
            Command::Pause => print("pause"),
            Command::Resume => print("resume"),
            Command::Stop => print("stop"),
            // `command_set_nozzle`, `command_set_bed`, `command_set_chamber`.
            Command::Temperature { heater, target } => match heater.as_str() {
                "nozzle" if !m.is_two() => self.gcode(&format!("M104 S{}\n", target.round())),
                // `command_set_nozzle_new`, by the printer's own number.
                "nozzle0" | "nozzle1" if m.is_two() => {
                    let id = i64::from(heater == "nozzle1");
                    if !m.hotends.iter().any(|e| e.id == id && e.hotend) {
                        return Err(fill(
                            &tr("%s hotend not detected. Cannot set nozzle temperature."),
                            &[&extruder_name(id)],
                        ));
                    }
                    self.publish(json!({ "print": { "sequence_id": sequence(), "command": "set_nozzle_temp", "extruder_index": id, "target_temp": target.round() as i64 } }))
                }
                "bed" => self.gcode(&format!("M140 S{}\n", target.round())),
                "chamber" => self.publish(json!({ "print": { "sequence_id": sequence(), "command": "set_ctt", "ctt_val": target.round() as i64 } })),
                _ => Err(tr(super::NOT_HERE)),
            },
            // `command_control_fan_val`: `M106 P<1|2|3> S<0..255>`, the
            // popup's tens as `floor(step * 25.5)`.
            Command::Fan { fan, percent } => {
                let index = match fan.as_str() {
                    "part" => 1,
                    "aux" => 2,
                    "chamber" => 3,
                    _ => return Err(tr(super::NOT_HERE)),
                };
                // BambuFans.hpp `set_fan_command`: percent, in tens.
                if (m.is_two() || m.is_rack()) && m.airduct.is_some() {
                    return self.publish(json!({ "print": { "sequence_id": sequence(), "command": "set_fan", "fan_index": index, "speed": percent / 10 * 10 } }));
                }
                let byte = (f64::from(*percent / 10) * 25.5).floor() as i64;
                self.gcode(&format!("M106 P{index} S{byte} \n"))
            }
            // `command_set_printing_speed`.
            Command::Speed(level) => self.publish(json!({ "print": { "command": "print_speed", "sequence_id": sequence(), "param": level.to_string() } })),
            // `command_set_chamber_light` (ChamberLights.hpp l.92).
            Command::Light(on) => self.publish(json!({ "system": {
                "command": "ledctrl", "led_node": "chamber_light", "sequence_id": sequence(),
                "led_mode": if *on { "on" } else { "off" },
                "led_on_time": 500, "led_off_time": 500, "loop_times": 1, "interval_time": 1000,
            } })),
            // `command_axis_control` (DeviceManager.cpp l.2604): Y and Z
            // the other way round on a printer that is not CoreXY.
            Command::Jog { axis, mm } => {
                let core_xy = !(self.dev_id.starts_with("039") || self.dev_id.starts_with("030"));
                let value = if !core_xy && *axis != 'x' { -mm } else { *mm };
                let speed = if *axis == 'z' { 900 } else { 3000 };
                self.gcode(&format!(
                    "M211 S \nM211 X1 Y1 Z1\nM1002 push_ref_mode\nG91 \nG1 {}{value:.1} F{speed}\nM1002 pop_ref_mode\nM211 R\n",
                    axis.to_ascii_uppercase()
                ))
            }
            // RecenterDialog's "Go Home" (`command_go_home`).
            // `command_go_home2` where the printer says it knows it; the
            // others are left as they are.
            Command::Home { .. } if (m.is_two() || m.is_rack()) && m.homing => self.publish(
                json!({ "print": { "command": "back_to_center", "sequence_id": sequence() } }),
            ),
            Command::Home { .. } => self.gcode("G28 \n"),
            // `command_axis_control("E", 1.0, ±10, 900)`: StatusPanel.cpp
            // l.3636-3662, the reference's own extruder buttons.
            Command::Extrude(mm) => self.gcode(&format!("M83 \nG0 E{mm:.1} F900\n")),
            // Section 15's `firmware_upgrade` (proposed): the bridge sends
            // the reference's `command_upgrade_confirm` (DeviceManager.cpp
            // l.2095) only to a printer that offers that version and is
            // not printing. Never through `send_message_to_printer`.
            Command::Tool { .. }
            | Command::Filament { .. }
            | Command::Spool(_)
            | Command::Clear
            | Command::Material(_) => {
                Err(tr(super::NOT_HERE))
            }
            Command::Update { version } => {
                if !self.client.offers(&UPDATE) {
                    return Err(self.needs(&UPDATE));
                }
                self.bridge(
                    "firmware_upgrade",
                    json!({ "dev_id": self.dev_id, "module": "ota", "version": version }),
                )
                .map(|_| ())
            }
        }
    }

    /// The camera (section 15.1): started by the bridge with the code it
    /// holds; its pictures handed to the page as data, never the printer's
    /// address. "start" takes `h264`, whether the page can play that; then
    /// "frame", for a camera that sends it, takes `after`, the page's last
    /// picture, and gives `units`, all since.
    fn camera(&self, action: &str, args: &Value) -> Result<Value, String> {
        if !self.client.offers(&CAMERA) {
            return Err(self.needs(&CAMERA));
        }
        match action {
            "start" => {
                self.machine()?;
                let accept: &[&str] = match args["h264"] == json!(true) {
                    true => &["jpeg", "h264"],
                    false => &["jpeg"],
                };
                self.client.camera_from_now(&self.dev_id);
                let result = self
                    .bridge(
                        "camera_start",
                        json!({ "dev_id": self.dev_id, "accept": accept }),
                    )
                    .map_err(|why| tr(&why))
                    .inspect_err(|_| self.client.forget_camera(&self.dev_id))?;
                let kind = result["kind"].as_str().unwrap_or("jpeg");
                Ok(json!({ "kind": kind, "pace": if kind == "h264" { 100 } else { 250 } }))
            }
            "frame" => {
                let after = args["after"].as_u64();
                let (jpeg, units, state) = self
                    .client
                    .camera(&self.dev_id, |live| {
                        (live.jpeg(), live.units(after), live.state().cloned())
                    })
                    .unwrap_or((None, json!([]), None));
                // "waiting": it was cut and is being connected again.
                let waiting = match state {
                    Some((state, said)) if state == "ended" => return Err(tr(&said)),
                    Some((state, said)) if state == "waiting" => Some(tr(&said)),
                    _ => None,
                };
                Ok(json!({
                    "seq": jpeg.as_ref().map(|(seq, _)| seq),
                    "picture": jpeg.map(|(_, jpeg)| format!("data:image/jpeg;base64,{jpeg}")),
                    "units": units,
                    "waiting": waiting,
                }))
            }
            "stop" => {
                self.client.forget_camera(&self.dev_id);
                self.bridge("camera_stop", json!({ "dev_id": self.dev_id }))?;
                Ok(json!({}))
            }
            other => Err(format!("there is no camera action {other}")),
        }
    }

    fn picture(&self, number: u64) -> Option<String> {
        (self.client.plate_picture(&self.dev_id, number))
            .map(|png| format!("data:image/png;base64,{png}"))
    }

    /// Section 15's `files_list` (`PrinterFileSystem` `LIST_INFO`): the
    /// card's timelapses, videos or models.
    fn files(&self, kind: &str) -> Result<Vec<super::DeviceFile>, String> {
        if !self.client.offers(&FILES) {
            return Err(self.needs(&FILES));
        }
        if !matches!(kind, "timelapse" | "video" | "model") {
            return Err(format!("there are no files of the kind {kind}"));
        }
        self.machine()?;
        let result = self.bridge(
            "files_list",
            json!({ "dev_id": self.dev_id, "type": kind, "storage": "external" }),
        )?;
        Ok(result["files"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|file| {
                let path = file["path"].as_str().filter(|p| !p.is_empty())?;
                Some(super::DeviceFile {
                    name: self.client.scrub(file["name"].as_str().unwrap_or(path)),
                    path: path.to_owned(),
                    time: file["time"].as_f64().filter(|t| *t > 0.0),
                    size: file["size"].as_u64(),
                    ..super::DeviceFile::default()
                })
            })
            .collect())
    }

    /// Section 15's `files_delete` (`FILE_DEL`), once confirmed; never the
    /// file a print is on.
    fn delete_file(&self, path: &str) -> Result<(), String> {
        if !self.client.offers(&FILES) {
            return Err(self.needs(&FILES));
        }
        let m = self.machine()?;
        let name = path.rsplit('/').next().unwrap_or(path);
        let on = |file: &str| !file.is_empty() && file.rsplit('/').next() == Some(name);
        if m.printing() && (on(&m.gcode_file) || on(&m.subtask)) {
            return Err(
                "The printer is printing this file. Finish or cancel the print first.".into(),
            );
        }
        self.bridge(
            "files_delete",
            json!({ "dev_id": self.dev_id, "paths": [path] }),
        )
        .map(|_| ())
    }
}

#[cfg(test)]
#[path = "bambu_parts_tests.rs"]
mod parts_tests;
