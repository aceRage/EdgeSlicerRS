//! A Creality printer's page over its own WebSocket (`hosts::creality`):
//! the K3, and the K2 and K1 families by the same questions. Beyond the
//! reference, which shows the printer's own page.
//!
//! What the printer says and takes is from the notes at
//! <https://github.com/DaviBe92/k2-websocket-re> and
//! <https://github.com/3dg1luk43/ha_creality_ws> (facts alone), which are of
//! K1 and K2 printers; a K3's four nozzles and its slots are as the
//! reference reads them (`CrealityPrintModel.hpp`). None of it was tried on
//! a real one here:
//!
//! - a command is not answered. So the printer is asked after every one, and
//!   one that changed nothing is said to have failed;
//! - what the printer does not say is not drawn;
//! - a K3's nozzles are looked at only: the one command for a nozzle's heat
//!   names none of the four;
//! - the fans are looked at only: how their own commands are to be given is
//!   written nowhere, only G-code for the same;
//! - no moves but the home, no loading, and a slot is not said to hold
//!   something else, for the same reason (`setPosition`, a K3's
//!   `feedInOrOut`, the `rfid` of `modifyMaterial`);
//! - newer printers send their camera by WebRTC, which is not built. A
//!   stream on port 8080 is shown where one answers.

use std::{
    net::{TcpStream, ToSocketAddrs},
    sync::Arc,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::{
    Caps, Command, Device, FanCap, Heater, HeaterCap, JogCap, Reading, Slot, SpeedCap,
    elegoo_camera::{Failed, Relays, Source, Target},
    flashforge::UNCHANGED,
    state_said,
};
use crate::{
    hosts::creality::{self as host, Creality},
    hosts::flashforge::number,
    words::{fill, tr},
};

const CAMERA_PORT: u16 = 8080;
const CAMERA_PATH: &str = "/?action=stream";

/// The tests' port of the camera while it is not 0; a test that sets it
/// holds `hosts::creality::TEST_LOCK`.
#[cfg(any(test, feature = "mock"))]
pub static TEST_CAMERA: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);

/// How long the printer has to show that it did something, that it pauses,
/// goes on or stops (it parks the head first), and to home two axes.
const SHOWS: Duration = Duration::from_secs(8);
const JOBS: Duration = Duration::from_secs(20);
const HOMES: Duration = Duration::from_secs(60);

const NOT_HOMING: &str =
    "The printer was told to home %s, but does not say that it does. Look at its screen.";
const STILL_HOMING: &str = "The printer is still homing %s. Look at its screen.";
const TAKEN: &str = "The printer began something else while it homed, so Z was not homed.";

const NO_STREAM: &str = "This printer does not send its camera as a plain stream (newer ones use WebRTC, which this app does not play). Look at it on the printer's own page.";

/// The most a nozzle and a bed are set to: what the filaments of the K3's
/// profiles ask for, which hold no limits of the printer; and the chamber of
/// a K2. The printer's own limit where it is lower.
const NOZZLE_MOST: f64 = 300.0;
const BED_MOST: f64 = 110.0;
const CHAMBER_MOST: f64 = 60.0;

fn at(now: &Value, key: &str) -> Option<f64> {
    now.get(key).and_then(number).filter(|n| n.is_finite())
}

/// What a message of a K3 says of its four nozzles: now and the target.
fn nozzles(now: &Value) -> Vec<(f64, f64)> {
    let list = (now.get("nozzleState")).and_then(|state| state.get("nozzles")?.as_array());
    let mut all: Vec<(i64, f64, f64)> = (list.into_iter().flatten().take(8))
        .filter_map(|one| {
            let id = at(one, "id").filter(|id| (1.0..=8.0).contains(id))?;
            let target = at(one, "targetTemp").unwrap_or(0.0);
            Some((id as i64, at(one, "temperature")?, target))
        })
        .collect();
    all.sort_by_key(|one| one.0);
    all.dedup_by_key(|one| one.0);
    (all.into_iter())
        .map(|(_, now, target)| (now, target))
        .collect()
}

/// The heaters: what each can, where now and the target are.
fn heaters_of(model: &str, now: &Value) -> Vec<(HeaterCap, f64, f64)> {
    let of = |id: String, label: String, most: (&str, f64), settable: bool| HeaterCap {
        id,
        label,
        max: (at(now, most.0).filter(|own| *own >= 20.0))
            .unwrap_or(most.1)
            .min(most.1),
        settable,
    };
    let mut all = Vec::new();
    let four = nozzles(now);
    for (index, (is, target)) in four.iter().enumerate() {
        let id = format!("nozzle{index}");
        let label = format!("{} {}", tr("Nozzle"), index + 1);
        let cap = of(id, label, ("maxNozzleTemp", NOZZLE_MOST), false);
        all.push((cap, *is, *target));
    }
    if let Some(is) = at(now, "nozzleTemp").filter(|_| four.is_empty()) {
        // A K3 that does not name its nozzles says one's heat at most.
        let settable = host::one_nozzle(model);
        let most = ("maxNozzleTemp", NOZZLE_MOST);
        let cap = of("nozzle".into(), tr("Nozzle"), most, settable);
        all.push((cap, is, at(now, "targetNozzleTemp").unwrap_or(0.0)));
    }
    if let Some(is) = at(now, "bedTemp0") {
        let cap = of("bed".into(), tr("Bed"), ("maxBedTemp", BED_MOST), true);
        all.push((cap, is, at(now, "targetBedTemp0").unwrap_or(0.0)));
    }
    if let Some(is) = at(now, "boxTemp").filter(|is| *is > -50.0) {
        // Of the others only a sensor is known.
        let settable = matches!(model, "K2 Plus" | "K2 Pro");
        let most = ("maxBoxTemp", CHAMBER_MOST);
        let cap = of("chamber".into(), tr("Chamber"), most, settable);
        all.push((cap, is, at(now, "targetBoxTemp").unwrap_or(0.0)));
    }
    all
}

/// The fans: the id, its label, where it is read.
const FANS: [(&str, &str, &str); 3] = [
    ("part", "Part", "modelFanPct"),
    ("chamber", "Cham", "caseFanPct"),
    ("aux", "Aux", "auxiliaryFanPct"),
];

/// `stream`: whether a camera answers on port 8080.
pub fn caps_of(model: &str, now: &Value, stream: bool) -> Caps {
    let has = |key: &str| at(now, key).is_some();
    let state = has("state");
    Caps {
        family: "creality",
        pause: state,
        resume: state,
        stop: state,
        heaters: (heaters_of(model, now).into_iter())
            .map(|(cap, ..)| cap)
            .collect(),
        fans: (FANS.iter().filter(|(.., key)| has(key)))
            .map(|(id, label, _)| FanCap {
                id: (*id).into(),
                label: tr(label),
                settable: false,
            })
            .collect(),
        speed: has("curFeedratePct").then_some(SpeedCap::Percent { min: 50, max: 150 }),
        light: has("lightSw").then(|| "light".into()),
        // Seen to begin and end by `deviceState` alone.
        jog: has("deviceState").then(|| JogCap {
            z_label: "Z".into(),
            extrude: false,
        }),
        home_only: true,
        slots: match host::feed_in(now, model) {
            feed if feed.holders => Some("holders"),
            feed => feed.cfs.then_some("cfs"),
        },
        camera_frames: stream,
        unavailable: if stream {
            Vec::new()
        } else {
            vec![("camera", tr(NO_STREAM))]
        },
        ..Caps::default()
    }
}

/// " · 35 % · 28 °C", by the boxes' ids: the air in them.
fn airs(now: &Value) -> Vec<(i64, String)> {
    let boxes = (now.get("boxsInfo")).and_then(|info| info.get("materialBoxs")?.as_array());
    (boxes.into_iter().flatten().take(8))
        .filter_map(|one| {
            let mut more = String::new();
            if let Some(humidity) = at(one, "humidity").filter(|n| (0.0..=100.0).contains(n)) {
                more += &format!(" · {humidity:.0} %");
            }
            if let Some(temp) = at(one, "temp").filter(|n| (-50.0..=150.0).contains(n)) {
                more += &format!(" · {temp:.0} °C");
            }
            Some((at(one, "id")? as i64, more))
        })
        .collect()
}

fn slots_of(model: &str, now: &Value) -> Vec<(String, Vec<Slot>)> {
    let feed = host::feed_in(now, model);
    let air = airs(now);
    let said = (now.get("boxsInfo")).and_then(|info| info.get("materialBoxs")?.as_array());
    let material = |unit: i64, slot: i64| {
        (said.into_iter().flatten())
            .find(|one| at(one, "id") == Some(unit as f64))
            .and_then(|one| one.get("materials")?.as_array())
            .and_then(|all| all.iter().find(|one| at(one, "id") == Some(slot as f64)))
    };
    let mut groups: Vec<(i64, String, Vec<Slot>)> = Vec::new();
    for slot in &feed.slots {
        let own = material(slot.box_id, slot.material).filter(|_| !feed.holders);
        let of_own = |key: &str| own.and_then(|own| at(own, key));
        let shown = Slot {
            name: if feed.holders {
                (slot.head.index + 1).to_string()
            } else if slot.external {
                tr("External")
            } else {
                let letter = char::from(b'A' + slot.material.clamp(0, 25) as u8);
                format!("{}{letter}", slot.box_id)
            },
            kind: slot.head.filament_type.clone(),
            color: slot.head.color.clone(),
            loaded: slot.head.loaded,
            active: slot.head.loaded && of_own("selected") == Some(1.0),
            remain: (of_own("percent").filter(|n| (0.0..=100.0).contains(n)))
                .map_or(-1, |percent| percent as i64),
            detail: [&slot.head.vendor, &slot.head.sub_type]
                .into_iter()
                .filter(|part| !part.is_empty())
                .cloned()
                .collect::<Vec<_>>()
                .join(" "),
            ..Slot::default()
        };
        let (id, name) = if feed.holders {
            (-1, tr("Spool holders"))
        } else if slot.external {
            (-2, tr("External"))
        } else {
            let more = (air.iter().find(|(id, _)| *id == slot.box_id)).map(|(_, more)| more);
            // "CFS Nano 1", from the slot's "CFS Nano 1A".
            let unit = slot.name.trim_end_matches(|c: char| c.is_ascii_uppercase());
            let more = more.cloned().unwrap_or_default();
            (slot.box_id, format!("{unit}{more}"))
        };
        match groups.iter_mut().find(|(other, ..)| *other == id) {
            Some((.., slots)) => slots.push(shown),
            None => groups.push((id, name, vec![shown])),
        }
    }
    (groups.into_iter())
        .map(|(_, name, slots)| (name, slots))
        .collect()
}

pub fn reading_of(model: &str, now: &Value) -> Reading {
    let homing = host::homing(now);
    let error = host::error_of(now);
    let state = match host::state_of(now) {
        "standby" | "complete" | "cancelled" if homing => "busy",
        "standby" if error.is_some() => "error",
        "standby" => "idle",
        "complete" => "finished",
        "" => "busy",
        other => other,
    };
    let on_job = super::on_job(state);
    let shown = on_job || matches!(state, "finished" | "cancelled" | "error");
    let count = |key: &str| {
        (at(now, key).filter(|n| *n > 0.0 && *n < 1e9))
            .map(|n| n as u32)
            .filter(|_| shown)
    };
    let testing = at(now, "withSelfTest").is_some_and(|test| (1.0..100.0).contains(&test));
    Reading {
        state: state.into(),
        said: if testing {
            tr("Calibrating")
        } else if homing {
            tr("Homing")
        } else {
            state_said(state)
        },
        file: if shown {
            host::file_of(now)
        } else {
            String::new()
        },
        percent: (at(now, "printProgress").or_else(|| at(now, "dProgress")))
            .filter(|_| shown && !testing)
            .map(|percent| percent.clamp(0.0, 100.0) as u32),
        left: count("printLeftTime").filter(|_| on_job),
        layer: count("layer"),
        total_layers: count("TotalLayer"),
        message: error.map_or(String::new(), |code| {
            let key = (now["err"].get("key").and_then(number)).filter(|key| *key != 0.0);
            let key = key.map_or(String::new(), |key| format!(" ({key})"));
            format!("{}: {code}{key}", tr("Error code"))
        }),
        heaters: (heaters_of(model, now).into_iter())
            .map(|(cap, now, target)| Heater {
                id: cap.id,
                now,
                target,
            })
            .collect(),
        fans: (FANS.iter())
            .filter_map(|(id, _, key)| {
                Some(((*id).to_owned(), at(now, key)?.clamp(0.0, 100.0) as u32))
            })
            .collect(),
        speed: at(now, "curFeedratePct").map(|speed| speed as i64),
        light: at(now, "lightSw").map(|on| on != 0.0),
        slots: slots_of(model, now),
        ..Reading::default()
    }
}

pub struct CrealityPage {
    pub host: Creality,
    pub relays: Arc<Relays>,
    /// Where its camera would stream.
    pub camera_port: u16,
}

/// The port of the camera: 8080, or the tests' own.
pub fn camera_port() -> u16 {
    #[cfg(any(test, feature = "mock"))]
    {
        let own = TEST_CAMERA.load(std::sync::atomic::Ordering::SeqCst);
        if own != 0 {
            return own;
        }
    }
    CAMERA_PORT
}

impl CrealityPage {
    fn camera_at(&self) -> Target {
        Target {
            host: self.host.address().host.clone(),
            port: self.camera_port,
            path: CAMERA_PATH.into(),
        }
    }

    /// Whether anything listens where the camera would be.
    fn streams(&self) -> bool {
        let target = self.camera_at();
        if crate::test_mode::reach(&target.host, "a printer's camera").is_err() {
            return false;
        }
        let address = (target.host.as_str(), target.port).to_socket_addrs();
        let address = address.ok().and_then(|mut all| all.next());
        let most = (self.host.timeouts().connect).min(Duration::from_secs(1));
        address.is_some_and(|address| TcpStream::connect_timeout(&address, most).is_ok())
    }

    /// Sends one command, then looks until the printer shows that it did it.
    fn tell(&self, params: Value, did: &dyn Fn(&Value, &Reading) -> bool) -> Result<(), String> {
        self.host.set(params)?;
        self.until(SHOWS, did)
    }

    /// The same for the print: `pause` and `stop`.
    fn job(&self, params: Value, did: &dyn Fn(&str) -> bool) -> Result<(), String> {
        self.host.set(params)?;
        self.until(JOBS, &|_, now| did(&now.state))
    }

    fn until(&self, most: Duration, did: &dyn Fn(&Value, &Reading) -> bool) -> Result<(), String> {
        let most = most.min(self.host.timeouts().start);
        let until = Instant::now() + most;
        loop {
            if let Ok(now) = self.host.reading()
                && did(&now, &reading_of("", &now))
            {
                return Ok(());
            }
            if Instant::now() >= until {
                return Err(tr(UNCHANGED));
            }
            std::thread::sleep((most / 15).min(Duration::from_millis(500)));
        }
    }

    fn heat(&self, caps: &Caps, heater: &str, target: f64) -> Result<(), String> {
        // Never a K3's "nozzle": which of the four that would be is not known.
        if !(caps.heaters.iter()).any(|cap| cap.id == heater && cap.settable) {
            return Err(tr(super::NOT_HERE));
        }
        let params = match heater {
            "nozzle" => json!({ "nozzleTempControl": target as i64 }),
            "bed" => json!({ "bedTempControl": { "num": 0, "val": target as i64 } }),
            "chamber" => json!({ "boxTempControl": target as i64 }),
            _ => return Err(tr(super::NOT_HERE)),
        };
        self.tell(params, &|_, now| {
            (now.heater(heater)).is_some_and(|heater| (heater.target - target).abs() < 1.0)
        })
    }

    /// X and Y, and once those are done Z, unless the printer began
    /// something else meanwhile.
    fn home(&self) -> Result<(), String> {
        for axes in ["X Y", "Z"] {
            let named = if axes == "Z" { "Z" } else { "X, Y" };
            self.host.set(json!({ "autohome": axes }))?;
            (self.until(SHOWS, &|now, _| host::homing(now)))
                .map_err(|_| fill(&tr(NOT_HOMING), &[&named]))?;
            let taken = std::cell::Cell::new(false);
            (self.until(HOMES, &|now, shown| {
                taken.set(super::on_job(&shown.state));
                !host::homing(now)
            }))
            .map_err(|_| fill(&tr(STILL_HOMING), &[&named]))?;
            if taken.get() && axes != "Z" {
                return Err(tr(TAKEN));
            }
        }
        Ok(())
    }
}

impl Device for CrealityPage {
    fn caps(&self) -> Result<Caps, String> {
        let (model, now) = self.host.everything(None)?;
        Ok(caps_of(&model, &now, self.streams()))
    }

    fn read(&self, caps: &Caps) -> Result<Reading, String> {
        let (model, now) = self.host.everything(Some(caps.slots.is_some()))?;
        Ok(reading_of(&model, &now))
    }

    /// The camera (`elegoo_camera`'s relay, which reads any such stream).
    fn camera(&self, action: &str, args: &Value) -> Result<Value, String> {
        let own = &self.host.address().host;
        match action {
            "start" => Ok(self.relays.start(Source {
                target: self.camera_at(),
                viewers: None,
                turn_on: Box::new(|| Err(Failed::Other)),
            })),
            "frame" => self.relays.frame(own, args["after"].as_u64()),
            "stop" => {
                self.relays.stop(own);
                Ok(json!({}))
            }
            _ => Err(tr(super::NOT_HERE)),
        }
    }

    fn command(&self, caps: &Caps, command: &Command) -> Result<(), String> {
        match command {
            Command::Pause => self.job(json!({ "pause": 1 }), &|state| state == "paused"),
            Command::Resume => self.job(json!({ "pause": 0 }), &|state| state != "paused"),
            Command::Stop => self.job(json!({ "stop": 1 }), &|state| !super::on_job(state)),
            Command::Temperature { heater, target } => self.heat(caps, heater, *target),
            Command::Speed(speed) => self.tell(json!({ "setFeedratePct": speed }), &|_, now| {
                now.speed == Some(*speed)
            }),
            Command::Light(on) => self.tell(json!({ "lightSw": i32::from(*on) }), &|_, now| {
                now.light == Some(*on)
            }),
            Command::Home { xy: false } => self.home(),
            _ => Err(tr(super::NOT_HERE)),
        }
    }
}
