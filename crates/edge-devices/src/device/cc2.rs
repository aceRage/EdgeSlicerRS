//! The Elegoo Centauri Carbon 2 (and Centauri 2), as the fork's own C++
//! reads and drives it (Utils/ElegooCc2Status.cpp, RemoteControl.cpp
//! `prepare_cc2`): over the connection of `cc2_link`.
//!
//! It is told to pause, stop and resume, and, **differing** from there, what
//! its nozzle, bed and light are to be, and to move and home its axes: elegoo-link names the methods and
//! leaves them commented out, and the reference with it. What they take was
//! seen between the printer and Elegoo's own programs by others
//! (xz0609/ECC2-MQTT-API, TigerTag-Studio-Manager's PROTOCOL.md). The fans
//! are readings only. The print's speed is not read there, so none is shown.
//! What a slot of its CANVAS holds can be set too, or its one spool where
//! none is attached (`elegoo_filament`).
//!
//! The camera is an addition: the reference's relay is the first Carbon's
//! and leaves this one out (GUI/ElegooCamRelay.hpp `is_cc2_name`). The
//! printer serves JPEGs at port 8080, whatever the path, to anyone on the
//! network, and may let only one viewer in; method 1042 says the address,
//! which some firmware does not answer, so it is asked only where the
//! address alone gives nothing. From what others wrote down of the printer
//! (danielcherubini/elegoo-homeassistant docs/CC2_PROTOCOL.md,
//! xz0609/ECC2-MQTT-API); elegoo-link names the method commented out.
//!
//! None of it was tried on a real one, by the reference or here; `RESUME`
//! is the least sure, since elegoo-link lists the method commented out.
//!
//! **Differs**, on purpose: the reference calls a printer that is pausing
//! or resuming "printing" and one that levels or heats by itself
//! "standby", with the step beside it. Here the step is the state's own
//! words, and what cannot be done meanwhile is not offered.

use std::{sync::Arc, time::Duration};

use serde_json::{Value, json};

pub use super::cc2_link::Links;
use super::{
    Caps, Command, Device, FanCap, Heater, HeaterCap, JogCap, Reading,
    cc2_link::{self, FIND_PORT, Link, Reach, Seen},
    elegoo_camera::{Failed, Relays, Source, Target},
    elegoo_filament::{self, Spool},
};
use crate::{
    hosts::{Connection, Http, Timeouts},
    words::{fill, tr},
};

/// The port of its broker (ElegooCc2.hpp `MQTT_PORT`).
const PORT: u16 = 1883;
/// The access code it comes with (`DEFAULT_TOKEN`), meant where the
/// device has no key.
const FACTORY: &str = "123456";

/// Its camera's stream, and the method that says where it is.
const VIDEO_PORT: u16 = 8080;
const VIDEO_PATH: &str = "/?action=stream";
const VIDEO: i64 = 1042;

/// `{"extruder": 220}` or `{"heater_bed": 60}`, one at a time, and
/// `{"power": 1}`.
const HEAT: i64 = 1028;
const LIGHT: i64 = 1029;
const HOME: i64 = 1026;
const MOVE: i64 = 1027;

/// How long the printer takes to say itself what a slot was set to.
const SETTLED: Duration = Duration::from_secs(1);

const PAUSE: i64 = 1021;
const STOP: i64 = 1022;
/// Unverified on a real Centauri Carbon 2, as the reference says of it
/// (ElegooCc2.hpp `METHOD_RESUME_PRINT`).
const RESUME: i64 = 1023;

const IDLE: i64 = 1;
const PRINTING: i64 = 2;
const EMERGENCY: i64 = 14;

/// The tests' port of the broker while it is not 0; a test that sets it
/// holds `hosts::elegoo::TEST_LOCK`.
#[cfg(any(test, feature = "mock"))]
pub static TEST_PORT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);

pub struct Cc2 {
    reach: Reach,
    link: Arc<Link>,
    /// The cameras being read (`elegoo_camera`).
    relays: Arc<Relays>,
    video_port: u16,
}

/// `cs_num_at`: a number, or one written as text.
fn number(value: &Value) -> Option<f64> {
    match value {
        Value::String(text) => text.parse().ok(),
        other => other.as_f64(),
    }
    .filter(|n: &f64| n.is_finite())
}

pub(super) fn whole(value: &Value) -> Option<i64> {
    number(value).map(|n| n.round() as i64)
}

/// `Reading::state`, and the words for it where the printer is on a step
/// (`hub_state`, `phase_text`, `can_pause`, `can_stop`).
pub fn state_of(status: &Value) -> (&'static str, Option<String>) {
    let machine = &status["machine_status"];
    let step = |state, words: &str| (state, Some(tr(words)));
    match (
        whole(&machine["status"]),
        whole(&machine["sub_status"]).unwrap_or(-1),
    ) {
        (None, _) => ("unknown", None),
        (Some(IDLE), _) => ("idle", None),
        (Some(PRINTING), sub) => match sub {
            2502 | 2505 => ("paused", None),
            2504 => ("cancelled", None),
            2077 => ("finished", None),
            // Can be stopped, not paused.
            2501 => step("preparing", "Pausing"),
            2401 => step("preparing", "Resuming"),
            2503 => step("busy", "Stopping"),
            1081 | 1082 | 1086 => step("printing", "Downloading the file"),
            1045 | 1096 => step("printing", "Preheating the nozzle"),
            1405 | 1906 => step("printing", "Preheating the bed"),
            2801 | 2802 => step("printing", "Homing"),
            2901 | 2902 => step("printing", "Auto-leveling"),
            _ => ("printing", None),
        },
        (Some(EMERGENCY), _) => ("error", None),
        // `state_name`.
        (Some(other), _) => match other {
            0 => step("busy", "Initializing"),
            3 | 4 => step("busy", "Filament operation"),
            5 => step("busy", "Auto-leveling"),
            6 => step("busy", "PID calibration"),
            7 => step("busy", "Resonance test"),
            8 => step("busy", "Self-check"),
            9 => step("busy", "Updating"),
            10 => step("busy", "Homing"),
            11 => step("busy", "Receiving a file"),
            12 => step("busy", "Making a time-lapse video"),
            13 => step("busy", "Extruder operation"),
            15 => step("busy", "Power-loss recovery"),
            _ => ("busy", None),
        },
    }
}

/// What each fan is called here and there (`caps`).
const FANS: [(&str, &str); 3] = [("part", "fan"), ("aux", "aux_fan"), ("chamber", "box_fan")];
const HEATERS: [(&str, &str, f64); 3] = [
    ("nozzle", "extruder", 300.0),
    ("bed", "heater_bed", 110.0),
    ("chamber", "ztemperature_sensor", 60.0),
];

pub fn caps_of(status: &Value) -> Caps {
    let label = |id: &str| match id {
        "nozzle" => tr("Nozzle"),
        "bed" => tr("Bed"),
        _ => tr("Chamber"),
    };
    let fan = |id: &str| match id {
        "part" => tr("Part"),
        "aux" => tr("Aux"),
        _ => tr("Cham"),
    };
    Caps {
        family: "elegoo",
        pause: true,
        resume: true,
        stop: true,
        heaters: HEATERS
            .iter()
            .filter(|(_, key, _)| number(&status[*key]["temperature"]).is_some())
            .map(|(id, _, max)| HeaterCap {
                id: (*id).into(),
                label: label(id),
                max: *max,
                settable: *id != "chamber",
            })
            .collect(),
        fans: FANS
            .iter()
            .filter(|(_, key)| number(&status["fans"][*key]["speed"]).is_some())
            .map(|(id, _)| FanCap {
                id: (*id).into(),
                label: fan(id),
                settable: false,
            })
            .collect(),
        light: number(&status["led"]["status"]).map(|_| "led".into()),
        // Said to be there or not (elegoo-link's `cameraConnected`).
        camera_frames: status["external_device"]["camera"].as_bool() != Some(false),
        slots: Some("canvas"),
        jog: Some(JogCap {
            z_label: tr("Bed"),
            extrude: false,
        }),
        ..Caps::default()
    }
}

pub fn reading_of(mut seen: Seen, caps: &Caps) -> Reading {
    let s = &seen.status;
    let print = &s["print_status"];
    let (state, step) = state_of(s);
    let on_job = matches!(state, "printing" | "paused" | "preparing")
        || (state == "busy" && whole(&s["machine_status"]["status"]) == Some(PRINTING));
    // As the AMS's: the print was started with what they hold.
    if on_job {
        let slots = seen.units.iter_mut().flat_map(|(_, slots)| slots);
        for can in slots.filter_map(|slot| slot.can.as_mut()) {
            can.edit = Some(tr(super::HOLDING));
        }
    }
    let s = &seen.status;
    let done = state == "finished";
    let shown = on_job || done;
    let count = |key: &str, least: i64| {
        whole(&print[key])
            .filter(|n| shown && *n >= least)
            .and_then(|n| u32::try_from(n).ok())
    };
    // `exception_status`: the first of its numbers.
    let trouble = s["machine_status"]["exception_status"]
        .as_array()
        .and_then(|codes| codes.iter().find_map(Value::as_i64))
        .filter(|_| on_job || state == "error");
    Reading {
        state: state.into(),
        said: step.unwrap_or_else(|| super::state_said(state)),
        file: print["filename"]
            .as_str()
            .filter(|_| shown || matches!(state, "cancelled" | "error"))
            .unwrap_or_default()
            .to_owned(),
        percent: if done {
            Some(100)
        } else {
            number(&s["machine_status"]["progress"])
                .filter(|p| on_job && *p >= 0.0)
                .map(|p| p.round().min(100.0) as u32)
        },
        left: count("remaining_time_sec", 0).map(|left| if done { 0 } else { left }),
        layer: count("current_layer", 0),
        total_layers: count("total_layer", 1),
        message: match (state, trouble) {
            ("error", _) => tr("The printer reports an emergency stop."),
            (_, Some(code)) => fill(&tr("The printer reports exception %s."), &[&code]),
            _ => String::new(),
        },
        heaters: caps
            .heaters
            .iter()
            .filter_map(|cap| {
                let (_, key, _) = HEATERS.iter().find(|(id, ..)| *id == cap.id)?;
                Some(Heater {
                    id: cap.id.clone(),
                    now: number(&s[*key]["temperature"])?,
                    target: number(&s[*key]["target"]).unwrap_or(0.0),
                })
            })
            .collect(),
        fans: caps
            .fans
            .iter()
            .filter_map(|cap| {
                let (_, key) = FANS.iter().find(|(id, _)| *id == cap.id)?;
                let speed = number(&s["fans"][*key]["speed"])?;
                // 0 to 255. The reference takes it for a percentage
                // (`caps`), so anything over 100 is a full fan there.
                let percent = (speed / 255.0 * 100.0).round().clamp(0.0, 100.0);
                Some((cap.id.clone(), percent as u32))
            })
            .collect(),
        light: number(&s["led"]["status"]).map(|on| on > 0.0),
        // "", "x", "xyz".
        homed: s["tool_head"]["homed_axes"].as_str().map(str::to_owned),
        slots: seen.units,
        ..Reading::default()
    }
}

impl Cc2 {
    pub fn new(
        connection: &Connection,
        timeouts: Timeouts,
        links: Arc<Links>,
        relays: Arc<Relays>,
    ) -> Result<Self, String> {
        let code = connection.apikey.as_deref().unwrap_or_default().trim();
        let code = if code.is_empty() { FACTORY } else { code }.to_owned();
        // `net_connector`: 4 s to reach it, 8 s for the whole answer.
        let timeouts = Timeouts {
            connect: timeouts.connect.min(Duration::from_secs(4)),
            ask: timeouts.ask.min(Duration::from_secs(8)),
            ..timeouts
        };
        let asked = Connection {
            apikey: None,
            ..connection.clone()
        };
        #[cfg(not(any(test, feature = "mock")))]
        let port = PORT;
        #[cfg(any(test, feature = "mock"))]
        let port = match TEST_PORT.load(std::sync::atomic::Ordering::SeqCst) {
            0 => PORT,
            port => port,
        };
        let reach = Reach {
            http: Http::new(&asked, timeouts)?,
            port,
            find: FIND_PORT,
            code,
        };
        let link = links.to(&reach);
        Ok(Self {
            reach,
            link,
            relays,
            video_port: VIDEO_PORT,
        })
    }
}

/// What the slot of these ids holds, and the colours of them all.
fn tray(seen: &Seen, (unit, slot): (i64, i64)) -> Option<(&Value, Vec<String>)> {
    let int = |object: &Value, key: &str, or: usize| whole(&object[key]).unwrap_or(or as i64);
    let list = |object: &'_ Value, key: &str| object[key].as_array().cloned().unwrap_or_default();
    let mut colors: Vec<String> = Vec::new();
    for slot in seen.units.iter().flat_map(|(_, slots)| slots) {
        if slot.loaded && !colors.contains(&slot.color) {
            colors.push(slot.color.clone());
        }
    }
    if unit == elegoo_filament::SPOOL {
        return seen.spool.is_object().then_some((&seen.spool, colors));
    }
    let at = list(&seen.canvas, "canvas_list")
        .iter()
        .enumerate()
        .position(|(at, one)| int(one, "canvas_id", at) == unit)?;
    let unit = &seen.canvas["canvas_list"][at];
    let at = list(unit, "tray_list")
        .iter()
        .enumerate()
        .position(|(at, one)| int(one, "tray_id", at) == slot)?;
    Some((&unit["tray_list"][at], colors))
}

impl Device for Cc2 {
    fn caps(&self) -> Result<Caps, String> {
        Ok(caps_of(&self.link.see(&self.reach)?.status))
    }

    fn read(&self, caps: &Caps) -> Result<Reading, String> {
        Ok(reading_of(self.link.see(&self.reach)?, caps))
    }

    fn slot(&self, args: &Value) -> Option<Result<Value, String>> {
        let shown = || {
            let at = elegoo_filament::ids(args)?;
            let reading = self.read(&self.caps()?)?;
            let slot = (reading.slots.iter().flat_map(|(_, slots)| slots))
                .find(|slot| slot.can.as_ref().is_some_and(|c| (c.unit, c.slot) == at));
            if let Some(why) = slot.and_then(|slot| slot.can.as_ref()?.edit.clone()) {
                return Err(why);
            }
            let seen = self.link.see(&self.reach)?;
            let not_there = || tr("The printer does not report this slot.");
            let (tray, colors) = tray(&seen, at).ok_or_else(not_there)?;
            let name = &slot.ok_or_else(not_there)?.name;
            Ok(elegoo_filament::dialog(name, tray, &colors))
        };
        Some(shown())
    }

    fn holds(&self, args: &Value) -> Option<Result<Command, String>> {
        let read = || {
            let seen = self.link.see(&self.reach)?;
            let (tray, _) = tray(&seen, elegoo_filament::ids(args)?)
                .ok_or_else(|| tr("The printer does not report this slot."))?;
            Spool::read(args, tray).map(Command::Spool)
        };
        Some(read())
    }

    /// The camera (`elegoo_camera`).
    fn camera(&self, action: &str, args: &Value) -> Result<Value, String> {
        let host = &self.reach.http.address.host;
        match action {
            "start" => {
                let (link, reach) = (self.link.clone(), self.reach.clone());
                Ok(self.relays.start(Source {
                    target: Target {
                        host: host.clone(),
                        port: self.video_port,
                        path: VIDEO_PATH.into(),
                    },
                    viewers: None,
                    turn_on: Box::new(move || {
                        let answer = link
                            .ask(&reach, VIDEO, json!({}))
                            .map_err(|_| Failed::Other)?;
                        Ok(answer["url"].as_str().map(str::to_owned))
                    }),
                }))
            }
            "frame" => self.relays.frame(host, args["after"].as_u64()),
            "stop" => {
                self.relays.stop(host);
                Ok(json!({}))
            }
            _ => Err(tr(super::NOT_HERE)),
        }
    }

    fn command(&self, _caps: &Caps, command: &Command) -> Result<(), String> {
        let (method, params) = match command {
            Command::Pause => (PAUSE, json!({})),
            Command::Resume => (RESUME, json!({})),
            Command::Stop => (STOP, json!({})),
            Command::Temperature { heater, target } => {
                let key = match heater.as_str() {
                    "nozzle" => "extruder",
                    "bed" => "heater_bed",
                    _ => return Err(tr(super::NOT_HERE)),
                };
                (HEAT, json!({ key: super::sdcp::whole(*target) }))
            }
            Command::Spool(spool) => {
                let (method, params) = spool.order();
                self.link.tell(&self.reach, method, params)?;
                // It is set. That the page shows it at once is asked for,
                // and comes with the next question where this one fails.
                std::thread::sleep(SETTLED);
                let ask = match method {
                    elegoo_filament::SET_SPOOL => cc2_link::SPOOL,
                    _ => cc2_link::CANVAS,
                };
                let _ = self.link.ask(&self.reach, ask, json!({}));
                return Ok(());
            }
            Command::Jog { axis, mm } => (
                MOVE,
                json!({ "axes": axis.to_string(), "distance": *mm as i64 }),
            ),
            Command::Home { .. } => (HOME, json!({ "homed_axes": "xyz" })),
            Command::Light(on) => (LIGHT, json!({ "power": u8::from(*on) })),
            _ => return Err(tr(super::NOT_HERE)),
        };
        self.link.tell(&self.reach, method, params)
    }
}

#[cfg(test)]
#[path = "cc2_tests.rs"]
mod tests;
