//! A Klipper printer through Moonraker: the Snapmaker U1, and every other
//! Klipper printer behind "Octo/Klipper" that answers as a Moonraker.
//!
//! What is drawn comes from the printer's own list of objects
//! (`printer/objects/list`): its extruders, `heater_bed`, each
//! `heater_generic`, `fan` and each `fan_generic`, the first `led`, and the
//! U1's `print_task_config` (what each toolhead holds); the limits from
//! `configfile`. The commands are the ones the fork's own C++ sends a U1
//! (`DeviceControls.hpp`, `RemoteControl.cpp`): `printer/print/pause`,
//! `resume`, `cancel`, and through `printer/gcode/script`
//! `SET_HEATER_TEMPERATURE`, `M106`, `SET_FAN_SPEED`, `M220`, `SET_LED`; the
//! moves as the U1's own page writes them (`G91` / `G1 ... F3600`, Z
//! `F1800`, `G90`), `G28`, and `M83` / `G1 E`; `EXCLUDE_OBJECT` for an
//! object that is to be left out (`parts`).
//!
//! The reference shows a U1 Snapmaker's closed page and any other Klipper
//! printer its own web page: this page is the owner's decision of
//! 2026-11-15, beyond it.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::klipper_picture::Pictures;
use super::parts::{self, Cannot, Parts};
use super::u1_camera::Monitors;
use super::{Caps, Command, Device, FanCap, Heater, HeaterCap, JogCap, Reading, Slot, SpeedCap};
use crate::hosts::{
    self, Http, http_error, moonraker,
    snapmaker::{encode, moonraker_status},
};
use crate::words::tr;

pub struct Klipper {
    pub http: Http,
    /// A Snapmaker U1: its limits (bed 100 °C, toolheads 300 °C, speed
    /// 50-150 % as its own page has them) and its toolheads.
    pub u1: bool,
    /// The cameras running (`u1_camera`).
    pub monitors: Arc<Monitors>,
    /// The pictures of the printers' jobs.
    pub pictures: Arc<Pictures>,
}

/// The fork's limits for a U1 (`DeviceControls.hpp`: "U1 bed 100,
/// toolhead 300").
const U1_BED: f64 = 100.0;
const U1_TOOLHEAD: f64 = 300.0;

/// How long a home and a change of toolhead are waited for, as the U1's own
/// page waits (its "Homing..." and "Extruder %d operating...").
const WHILE_HOMING: Duration = Duration::from_secs(120);
const WHILE_CHANGING: Duration = Duration::from_secs(60);

fn number(value: &Value) -> Option<f64> {
    value.as_f64().filter(|n| n.is_finite())
}

/// `extruder`, `extruder1`, ...: its number.
fn extruder_index(name: &str) -> Option<usize> {
    let rest = name.strip_prefix("extruder")?;
    if rest.is_empty() {
        Some(0)
    } else {
        rest.parse().ok()
    }
}

impl Klipper {
    /// What this printer's picture is kept under.
    fn own(&self) -> String {
        let serial = self.http.serial().unwrap_or_default();
        format!("{} {serial}", self.http.address.base)
    }

    fn result(&self, path: &str) -> Result<Value, String> {
        moonraker::result(&self.http, path)
    }

    fn post(&self, path: &str) -> Result<(), String> {
        self.post_within(path, Duration::from_secs(30))
    }

    fn post_within(&self, path: &str, within: Duration) -> Result<(), String> {
        let answer = self.http.post_empty(path, within)?;
        if answer.ok() {
            Ok(())
        } else {
            Err(http_error(&answer))
        }
    }

    /// G-code through `printer/gcode/script` (answered once it has run).
    fn script(&self, script: &str) -> Result<(), String> {
        self.post(&format!(
            "printer/gcode/script?script={}",
            encode(script, false)
        ))
    }

    /// The same for what takes the printer a while (`WHILE_HOMING`).
    fn slow_script(&self, script: &str, within: Duration) -> Result<(), String> {
        self.post_within(
            &format!("printer/gcode/script?script={}", encode(script, false)),
            within,
        )
    }

    /// The objects this printer has.
    fn objects(&self) -> Result<Vec<String>, String> {
        Ok(self.result("printer/objects/list")?["objects"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|o| o.as_str().map(str::to_owned))
            .collect())
    }

    /// The webcam the page may show: the first enabled one Moonraker lists
    /// that is a plain MJPEG stream, or camera-streamer's own WebRTC page at
    /// `/webcam/webrtc`, which a U1 with extended firmware has (the two the
    /// reference plays: GUI/RemoteHub.cpp l.3840-3890). Every other kind
    /// wants a player of its own.
    fn webcam(&self) -> Option<Webcam> {
        let list = self.result("server/webcams/list").ok()?;
        list["webcams"].as_array()?.iter().find_map(|cam| {
            if !cam["enabled"].as_bool().unwrap_or(true) {
                return None;
            }
            let url = super::absolute(&self.http.address.base, cam["stream_url"].as_str()?)?;
            match cam["service"].as_str().unwrap_or("mjpegstreamer") {
                plain if plain.starts_with("mjpegstreamer") => Some(Webcam::Stream(url)),
                "webrtc-camerastreamer" if url.trim_end_matches('/').ends_with(WEBRTC) => {
                    Some(Webcam::Page(url))
                }
                _ => None,
            }
        })
    }
}

/// What Moonraker's list of webcams names for the page.
enum Webcam {
    /// An MJPEG stream: a frame shows it without scripts.
    Stream(String),
    /// A page of the printer's own that plays the camera.
    Page(String),
}

/// camera-streamer's page, as the reference knows it.
const WEBRTC: &str = "/webcam/webrtc";

/// The name `SET_HEATER_TEMPERATURE` takes for an object.
fn heater_name(object: &str) -> &str {
    object.strip_prefix("heater_generic ").unwrap_or(object)
}

/// The label a heater is shown with.
fn heater_label(object: &str, extruders: usize) -> String {
    if object == "heater_bed" {
        return tr("Bed");
    }
    if let Some(index) = extruder_index(object) {
        return if extruders > 1 {
            format!("T{}", index + 1)
        } else {
            tr("Nozzle")
        };
    }
    let name = heater_name(object);
    if name.contains("chamber") {
        tr("Chamber")
    } else {
        name.to_owned()
    }
}

impl Device for Klipper {
    fn caps(&self) -> Result<Caps, String> {
        let objects = self.objects()?;
        // A U1's limits are known: its settings are long, and through the
        // account they may not come at all.
        let settings = match self.u1 {
            true => Value::Null,
            false => (self.result("printer/objects/query?configfile=settings"))
                .map(|r| r["status"]["configfile"]["settings"].clone())
                .unwrap_or(Value::Null),
        };
        let extruders = objects
            .iter()
            .filter(|o| extruder_index(o).is_some())
            .count();
        let mut heaters = Vec::new();
        let mut names: Vec<&String> = objects
            .iter()
            .filter(|o| {
                extruder_index(o).is_some()
                    || *o == "heater_bed"
                    || o.starts_with("heater_generic ")
            })
            .collect();
        // Toolheads in order, then the bed, then the rest.
        names.sort_by_key(|o| match extruder_index(o) {
            Some(i) => (0, i, String::new()),
            None if *o == "heater_bed" => (1, 0, String::new()),
            None => (2, 0, o.to_string()),
        });
        for object in names {
            let limit = number(&settings[object.as_str()]["max_temp"]);
            let max = if self.u1 {
                if object == "heater_bed" {
                    U1_BED
                } else {
                    U1_TOOLHEAD
                }
            } else {
                limit.unwrap_or(if object == "heater_bed" { 120.0 } else { 300.0 })
            };
            heaters.push(HeaterCap {
                id: object.clone(),
                label: heater_label(object, extruders),
                max,
                settable: true,
            });
        }
        let mut fans = Vec::new();
        if objects.iter().any(|o| o == "fan") {
            fans.push(FanCap {
                id: "fan".into(),
                label: tr("Part"),
                settable: true,
            });
        }
        for object in objects.iter().filter(|o| o.starts_with("fan_generic ")) {
            let name = &object["fan_generic ".len()..];
            fans.push(FanCap {
                id: object.clone(),
                label: if name == "cavity_fan" {
                    tr("Cham")
                } else {
                    name.to_owned()
                },
                settable: true,
            });
        }
        let light = objects.iter().find(|o| o.starts_with("led ")).cloned();
        let webcam = self.webcam();
        Ok(Caps {
            family: if self.u1 { "u1" } else { "klipper" },
            pause: true,
            resume: true,
            stop: true,
            heaters,
            fans,
            speed: Some(if self.u1 {
                SpeedCap::Percent { min: 50, max: 150 }
            } else {
                SpeedCap::Percent { min: 10, max: 300 }
            }),
            light,
            jog: Some(JogCap {
                z_label: "Z".into(),
                extrude: extruders > 0,
            }),
            fine: self.u1,
            // A film is played from the printer's own address.
            timelapse: self.u1 && self.http.by_address_only().is_ok(),
            tools: if self.u1 { extruders } else { 0 },
            slots: objects
                .iter()
                .any(|o| o == "print_task_config")
                .then_some("toolheads"),
            camera: webcam.is_some(),
            camera_page: matches!(webcam, Some(Webcam::Page(_))),
            // A U1's own firmware lists none, and has its own call for it.
            camera_frames: self.u1 && webcam.is_none(),
            hms: false,
            versions: false,
            ..Caps::default()
        })
    }

    fn read(&self, caps: &Caps) -> Result<Reading, String> {
        let status = moonraker_status(&self.http)?;
        let mut objects: Vec<String> = caps.heaters.iter().map(|h| h.id.clone()).collect();
        objects.extend(caps.fans.iter().map(|f| f.id.clone()));
        objects.extend(caps.light.iter().cloned());
        objects.push("gcode_move".into());
        objects.push("toolhead".into());
        if caps.slots.is_some() {
            objects.push("print_task_config".into());
        }
        let on_job = matches!(status.state.as_str(), "printing" | "paused");
        // Only while it prints: every object comes with its outline.
        if on_job {
            objects.push("exclude_object".into());
        }
        let query: Vec<String> = objects.iter().map(|o| encode(o, false)).collect();
        let result = self.result(&format!("printer/objects/query?{}", query.join("&")))?;
        let s = &result["status"];
        let heaters = caps
            .heaters
            .iter()
            .filter_map(|cap| {
                Some(Heater {
                    id: cap.id.clone(),
                    now: number(&s[cap.id.as_str()]["temperature"])?,
                    target: number(&s[cap.id.as_str()]["target"]).unwrap_or(0.0),
                })
            })
            .collect();
        let fans = caps
            .fans
            .iter()
            .filter_map(|cap| {
                let speed = number(&s[cap.id.as_str()]["speed"])?;
                Some((
                    cap.id.clone(),
                    (speed * 100.0).round().clamp(0.0, 100.0) as u32,
                ))
            })
            .collect();
        let light = caps.light.as_ref().and_then(|led| {
            let data = s[led.as_str()]["color_data"].as_array()?;
            Some(data.iter().any(|led| {
                led.as_array()
                    .is_some_and(|c| c.iter().any(|v| v.as_f64().unwrap_or(0.0) > 0.0))
            }))
        });
        let state = match status.state.as_str() {
            "standby" => "idle",
            "printing" => "printing",
            "paused" => "paused",
            "complete" => "finished",
            "cancelled" => "cancelled",
            "error" => "error",
            _ => "idle",
        };
        let mut slots = Vec::new();
        if caps.slots.is_some() {
            // Klipper names one at rest too: it is marked while it works.
            let working = s["toolhead"]["extruder"].as_str().filter(|_| on_job);
            let heads: Vec<Slot> = moonraker::toolheads_of(s)
                .iter()
                .map(|head| Slot {
                    can: None,
                    // The field and its word are the U1's own page's, which
                    // offers "Park Extruder" by them.
                    held: s[moonraker::extruder_key(head.index).as_str()]["state"] == "ACTIVATE",
                    edit: s["print_task_config"]["filament_edit"][head.index] == true,
                    name: format!("T{}", head.index + 1),
                    kind: head.filament_type.clone(),
                    color: head.color.clone(),
                    loaded: head.loaded,
                    active: working == Some(moonraker::extruder_key(head.index).as_str()),
                    remain: -1,
                    detail: [head.vendor.as_str(), head.sub_type.as_str()]
                        .iter()
                        .filter(|t| !t.is_empty())
                        .copied()
                        .collect::<Vec<_>>()
                        .join(" "),
                })
                .collect();
            slots.push((tr("Toolheads"), heads));
        }
        let file = &status.filename;
        // Through the account it is asked for by the file.
        let path = status.picture.map(|path| match self.http.serial() {
            Some(_) => file.clone(),
            None => path,
        });
        let picture = self.pictures.of(&self.own(), file, on_job, path);
        Ok(Reading {
            picture,
            state: state.into(),
            said: super::state_said(state),
            file: status.filename,
            percent: (on_job || state == "finished").then_some(status.percent),
            left: on_job.then_some(status.left).filter(|l| *l > 0),
            layer: (status.total_layers > 0 && (on_job || state == "finished"))
                .then_some(status.layer),
            total_layers: (status.total_layers > 0 && (on_job || state == "finished"))
                .then_some(status.total_layers),
            message: status.message,
            rack: Vec::new(),
            heaters,
            fans,
            speed: number(&s["gcode_move"]["speed_factor"]).map(|f| (f * 100.0).round() as i64),
            light,
            homed: s["toolhead"]["homed_axes"].as_str().map(str::to_owned),
            extruder: s["toolhead"]["extruder"]
                .as_str()
                .filter(|_| caps.tools > 1)
                .map(str::to_owned),
            slots,
            withdraw: None,
            panels: serde_json::Value::Null,
            camera: if caps.camera {
                self.webcam().map(|cam| match cam {
                    Webcam::Stream(url) | Webcam::Page(url) => url,
                })
            } else {
                None
            },
            hms: Vec::new(),
            versions: Vec::new(),
            skipping: match on_job {
                true => super::parts::klipper_skipping(s),
                false => super::parts::Skipping::Not,
            },
            ..Reading::default()
        })
    }

    fn command(&self, caps: &Caps, command: &Command) -> Result<(), String> {
        match command {
            Command::Pause => self.post("printer/print/pause"),
            Command::Resume => self.post("printer/print/resume"),
            Command::Stop => self.post("printer/print/cancel"),
            Command::Temperature { heater, target } => {
                if !caps.heaters.iter().any(|h| h.id == *heater) {
                    return Err(tr(super::NOT_HERE));
                }
                self.script(&format!(
                    "SET_HEATER_TEMPERATURE HEATER={} TARGET={}",
                    heater_name(heater),
                    target.round()
                ))
            }
            Command::Fan { fan, percent } => {
                if fan == "fan" {
                    self.script(&format!(
                        "M106 S{}",
                        (f64::from(*percent) * 255.0 / 100.0).round()
                    ))
                } else {
                    let name = fan
                        .strip_prefix("fan_generic ")
                        .ok_or_else(|| tr(super::NOT_HERE))?;
                    self.script(&format!(
                        "SET_FAN_SPEED FAN={name} SPEED={:.2}",
                        f64::from(*percent) / 100.0
                    ))
                }
            }
            Command::Speed(percent) => self.script(&format!("M220 S{percent}")),
            Command::Light(on) => {
                let led = caps.light.as_ref().ok_or_else(|| tr(super::NOT_HERE))?;
                let name = led.strip_prefix("led ").unwrap_or(led);
                self.script(&format!(
                    "SET_LED LED={name} WHITE={}",
                    if *on { 1 } else { 0 }
                ))
            }
            Command::Jog { axis, mm } => {
                let feed = if *axis == 'z' { 1800 } else { 3600 };
                self.script(&format!(
                    "G91\nG1 {}{} F{feed}\nG90",
                    axis.to_ascii_uppercase(),
                    mm
                ))
            }
            // `BackHomeActionType` of the U1's own page: "G28" and "G28 X Y".
            Command::Home { xy } => {
                self.slow_script(if *xy { "G28 X Y" } else { "G28" }, WHILE_HOMING)
            }
            // The same page's "Pick Extruder" and "Park Extruder".
            Command::Tool { index, park } => self.slow_script(
                &match (park, index) {
                    (false, index) => format!("T{index} A0"),
                    (true, 0) => "PARK_EXTRUDER".to_owned(),
                    (true, index) => format!("PARK_EXTRUDER{index}"),
                },
                WHILE_CHANGING,
            ),
            // As the U1's own page does it (the reference's bundled
            // `resources/web/flutter_web/main.18a21b35cff8a197.js`, its
            // extrude buttons: "M83", then `G1 E10 F300` / `G1 E-10 F300`,
            // called with feed "300" and length "10"); its jog speeds,
            // above, are that page's too (X/Y F3600, Z F1800). The
            // reference has no other Klipper page, so every Klipper gets
            // the U1's.
            Command::Extrude(mm) => self.script(&format!("M83\nG1 E{mm} F300")),
            Command::Filament { index, filament } => self.script(&filament.script(*index)),
            Command::Update { .. }
            | Command::Spool(_)
            | Command::Clear
            | Command::Material(_)
            | Command::Bambu(_) => Err(tr(super::NOT_HERE)),
        }
    }

    fn parts(&self) -> Result<Parts, Cannot> {
        let silent = |error| Cannot::new(409, "offline", error);
        let answer = self.http.get(parts::KLIPPER_QUERY).map_err(silent)?;
        let wrong = |said: String| Cannot::new(502, "printer_error", said);
        if !answer.ok() {
            return Err(wrong(http_error(&answer)));
        }
        let said = answer.json().unwrap_or(Value::Null);
        parts::klipper_parts(&said["result"]["status"], Instant::now())
    }

    /// It answers once the script has run, after what is in its queue: one
    /// whose answer does not come in time may run minutes later.
    fn skip(&self, ids: &[String]) -> Result<(), parts::Unskipped> {
        use parts::Unskipped::{Not, Unclear};
        let script = encode(&parts::klipper_script(ids).map_err(Not)?, false);
        let path = format!("printer/gcode/script?script={script}");
        let answer = (self.http.post_empty(&path, Duration::from_secs(30))).map_err(Unclear)?;
        match answer.status {
            _ if answer.ok() => Ok(()),
            400..=499 => Err(Not(http_error(&answer))),
            _ => Err(Unclear(http_error(&answer))),
        }
    }

    fn files(&self, kind: &str) -> Result<Vec<super::DeviceFile>, String> {
        if self.u1 && kind == "timelapse" {
            super::u1_timelapse::list(&self.http)
        } else {
            Err(tr(super::NOT_HERE))
        }
    }

    fn picture(&self, number: u64) -> Option<String> {
        self.pictures.picture(&self.own(), number, |path| {
            let bytes = moonraker::thumbnail(&self.http, path)?;
            let kind = hosts::picture_type(&bytes).unwrap_or("image/png");
            Ok(format!("data:{kind};base64,{}", hosts::base64(&bytes)))
        })
    }

    fn camera(&self, action: &str, _args: &Value) -> Result<Value, String> {
        match action {
            // The frame it is shown in says nothing of a page that does not
            // answer. An address elsewhere is not asked: the key is this
            // printer's.
            "check" => {
                let Some(Webcam::Page(url)) = self.webcam() else {
                    return Err(tr(super::NOT_HERE));
                };
                if let Some(path) = url.strip_prefix(&self.http.address.base) {
                    let answer = self.http.get(path)?;
                    if !answer.ok() {
                        return Err(http_error(&answer));
                    }
                }
                Ok(json!({}))
            }
            _ if !self.u1 => Err(tr(super::NOT_HERE)),
            "start" => self.monitors.start(&self.http),
            "frame" => self.monitors.frame(&self.http),
            "stop" => self.monitors.stop(&self.http).map(|()| json!({})),
            other => Err(format!("there is no camera action {other}")),
        }
    }
}
