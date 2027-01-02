//! A Flashforge printer's page over its own local interface
//! (`hosts::flashforge`): the Creator 5 and 5 Pro with their four nozzles,
//! and, as they answer the same questions, the Adventurer 5M, 5M Pro and
//! AD5X. Beyond the reference, whose own pages go through Flashforge's
//! closed library.
//!
//! What the printer takes and answers is known from the notes at
//! github.com/Parallel-7/flashforge-api-docs (facts only), none of it
//! tried on a real one here:
//!
//! - `POST /control` answers "Success" also to what it does not do. So
//!   `/detail` is looked at after every command, and one that changed
//!   nothing is said to have failed.
//! - Nozzles are set four at once (a negative value leaves one alone, 0
//!   turns it off); for the bed and the chamber -200 leaves alone and -100
//!   turns off.
//! - There is no command to home, move, extrude, load or unload, so none of
//!   it is drawn.
//! - Which nozzle prints is said nowhere for certain; the slot the printer
//!   calls the current one is marked while it prints.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::{
    Caps, Command, Device, FanCap, Heater, HeaterCap, Reading, Slot, SpeedCap,
    bambu_ams::Allowed,
    elegoo_camera::{Failed, Relays, Source, Target, target_of},
    klipper_picture::Pictures,
    state_said,
};
use crate::{
    hosts::{
        base64,
        flashforge::{self as host, Local, SLOTS, field, number, text},
        picture_type,
    },
    words::tr,
};

/// Left alone, and off, for the bed, the chamber, the fans and the speed.
const LEAVE: f64 = -200.0;
const OFF: f64 = -100.0;
/// Left alone, for a nozzle.
const LEAVE_NOZZLE: f64 = -1.0;

/// Where the camera is when the printer names no address.
const CAMERA_PORT: u16 = 8080;
const CAMERA_PATH: &str = "/?action=stream";

/// How long the printer has to show that it did something.
const SHOWS: Duration = Duration::from_secs(6);

/// The printer said "Success" and nothing changed.
pub const UNCHANGED: &str =
    "The printer took the command, but nothing changed on it. Look at its screen.";

/// The materials and the colours a Creator 5 knows a slot by; it stores any
/// other as its first.
const MATERIALS: [&str; 21] = [
    "PLA", "PETG", "PLA-CF", "PETG-CF", "ABS", "ASA", "SILK", "PET-CF", "PAHT-CF", "S-PAHT",
    "S-Multi", "PA-CF", "HIPS", "PVA", "TPU-90A", "TPU-95A", "TPU-64D", "PC", "PA", "PC-ABS",
    "PPS-CF",
];
const COLOURS: [(&str, &str); 24] = [
    ("White", "#FFFFFF"),
    ("Yellow", "#FFF245"),
    ("Light Green", "#DEF578"),
    ("Green", "#21CC3D"),
    ("Dark Green", "#167A4B"),
    ("Teal", "#156682"),
    ("Cyan", "#24E4A0"),
    ("Light Blue", "#7BD9F0"),
    ("Blue", "#4CAAF8"),
    ("Dark Blue", "#2E54DD"),
    ("Purple", "#48358C"),
    ("Violet", "#A341F7"),
    ("Magenta", "#F435F6"),
    ("Pink", "#D5B4DE"),
    ("Coral", "#FA6173"),
    ("Red", "#F82D29"),
    ("Brown", "#805003"),
    ("Orange", "#F9903B"),
    ("Cream", "#FCEBD7"),
    ("Tan", "#D5C5A1"),
    ("Dark Brown", "#B17C38"),
    ("Gray", "#8C8C89"),
    ("Light Gray", "#BEBEBE"),
    ("Black", "#1B1B1B"),
];

/// What a slot is to be said to hold, in the printer's own words.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    /// From 0.
    pub slot: usize,
    pub kind: &'static str,
    /// Its name, and "#RRGGBB".
    pub colour: (&'static str, &'static str),
}

impl Material {
    /// From the page's arguments: a material and a colour of the lists, and
    /// no other.
    fn read(args: &Value) -> Result<Self, String> {
        let choose = || tr("You need to select the material type and color first.");
        let slot = (args["slot"].as_u64())
            .and_then(|slot| usize::try_from(slot).ok())
            .filter(|slot| *slot < SLOTS)
            .ok_or("slot was not given")?;
        let kind = args["filament"].as_str().ok_or_else(choose)?;
        let colour = host::colour(args["color"].as_str().unwrap_or_default());
        Ok(Self {
            slot,
            kind: (MATERIALS.into_iter())
                .find(|one| *one == kind)
                .ok_or_else(choose)?,
            colour: (COLOURS.into_iter())
                .find(|(_, one)| *one == colour)
                .ok_or_else(choose)?,
        })
    }
}

/// The colour of the printer's that is nearest to another.
fn nearest(colour: &str) -> (&'static str, &'static str) {
    (COLOURS.into_iter())
        .min_by_key(|(_, one)| host::apart(one, colour))
        .unwrap_or(COLOURS[0])
}

/// What kind of printer a `detail` is of.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Kind {
    /// Four nozzles: a Creator 5 or 5 Pro.
    creator: bool,
    /// A Creator 5 Pro, whose chamber is heated.
    pro: bool,
}

fn kind_of(detail: &Value) -> Kind {
    let pid = match field(detail, "pid") {
        Some(Value::String(text)) => {
            u16::from_str_radix(text.trim().trim_start_matches("0x"), 16).ok()
        }
        Some(other) => number(other).map(|pid| pid as u16),
        None => None,
    };
    let model = text(detail, "model");
    let four = (field(detail, "nozzleTemps").and_then(Value::as_array))
        .is_some_and(|all| all.len() == SLOTS);
    Kind {
        creator: four,
        pro: four && (pid == Some(41) || (pid.is_none() && model.ends_with("Pro"))),
    }
}

/// The heaters: the id, its label, where now and the target are, the most
/// it is set to. The printer's profiles hold no limits of their own, so
/// those are the highest their filaments ask for (the Creator 5's 320 °C and
/// 110 °C, the 5 Pro's chamber 65 °C); the others' as the notes have them.
fn heaters_of(detail: &Value) -> Vec<(HeaterCap, f64, f64)> {
    let kind = kind_of(detail);
    let at = |key: &str| field(detail, key).and_then(number);
    let of = |id: String, label: String, max: f64, now: f64, target: f64, settable: bool| {
        let cap = HeaterCap {
            id,
            label,
            max,
            settable,
        };
        (cap, now, target)
    };
    let mut all = Vec::new();
    if kind.creator {
        let four = |key: &str, index: usize| {
            (field(detail, key).and_then(|all| all.get(index))).and_then(number)
        };
        for index in 0..SLOTS {
            if let Some(now) = four("nozzleTemps", index) {
                all.push(of(
                    format!("nozzle{index}"),
                    format!("T{}", index + 1),
                    320.0,
                    now,
                    four("nozzleTargetTemps", index).unwrap_or(0.0),
                    true,
                ));
            }
        }
    } else if let Some(now) = at("rightTemp") {
        let target = at("rightTargetTemp").unwrap_or(0.0);
        all.push(of("nozzle".into(), tr("Nozzle"), 265.0, now, target, true));
    }
    if let Some(now) = at("platTemp") {
        let max = if kind.creator { 110.0 } else { 100.0 };
        let target = at("platTargetTemp").unwrap_or(0.0);
        all.push(of("bed".into(), tr("Bed"), max, now, target, true));
    }
    // Far below freezing where there is no sensor; always 0 on the others.
    if let Some(now) = at("chamberTemp").filter(|now| kind.creator && *now > -50.0) {
        let target = at("chamberTargetTemp").unwrap_or(0.0);
        all.push(of(
            "chamber".into(),
            tr("Chamber"),
            65.0,
            now,
            target,
            kind.pro,
        ));
    }
    all
}

/// The fans: the id, where it is read, what it is told by.
const FANS: [(&str, &str, &str); 2] = [
    ("part", "coolingFanSpeed", "coolingFan"),
    ("chamber", "chamberFanSpeed", "chamberFan"),
];

pub fn caps_of(detail: &Value) -> Caps {
    let has = |key: &str| field(detail, key).and_then(number).is_some();
    Caps {
        family: "flashforge",
        pause: true,
        resume: true,
        stop: true,
        clear: true,
        heaters: heaters_of(detail)
            .into_iter()
            .map(|(cap, ..)| cap)
            .collect(),
        fans: (FANS.iter().filter(|(_, key, _)| has(key)))
            .map(|(id, ..)| FanCap {
                id: (*id).into(),
                label: if *id == "part" {
                    tr("Part")
                } else {
                    tr("Cham")
                },
                settable: true,
            })
            .collect(),
        // What every one of the models takes.
        speed: has("printSpeedAdjust").then_some(SpeedCap::Percent { min: 50, max: 150 }),
        light: (!text(detail, "lightStatus").is_empty()).then(|| "light".into()),
        slots: host::slots(detail).map(|_| "ifs"),
        // A Creator 5's always streams; another's only with an address.
        camera: false,
        camera_frames: kind_of(detail).creator || !text(detail, "cameraStreamUrl").is_empty(),
        ..Caps::default()
    }
}

pub fn reading_of(detail: &Value) -> Reading {
    let at = |key: &str| field(detail, key).and_then(number);
    let count = |key: &str| at(key).filter(|n| *n > 0.0).map(|n| n as u32);
    let status = text(detail, "status");
    let state = host::state_of(&status);
    let on_job = super::on_job(state);
    let shown = on_job || matches!(state, "finished" | "cancelled" | "error");
    let creator = kind_of(detail).creator;
    // The notes call it a proxy: believed only while something prints.
    let current = (field(detail, "matlStationInfo"))
        .and_then(|station| field(station, "currentSlot"))
        .and_then(number)
        .filter(|_| on_job);
    let slots = host::slots(detail).map(|slots| {
        let slots = slots.into_iter().map(|slot| Slot {
            name: (slot.index + 1).to_string(),
            kind: slot.filament_type,
            color: slot.color,
            loaded: slot.loaded,
            active: slot.loaded && current == Some((slot.index + 1) as f64),
            remain: -1,
            // The AD5X is told it in another way, and is looked at only.
            can: creator.then(|| Allowed {
                unit: 0,
                slot: slot.index as i64,
                edit: if on_job || state == "busy" {
                    Some(tr(super::HOLDING))
                } else if !slot.loaded {
                    Some(tr(
                        "Current filament not loaded, please load filament first",
                    ))
                } else {
                    None
                },
                ..Allowed::default()
            }),
            ..Slot::default()
        });
        vec![("IFS".to_owned(), slots.collect())]
    });
    let error = text(detail, "errorCode");
    Reading {
        state: state.into(),
        said: match status.as_str() {
            "calibrate_doing" => tr("Calibrating"),
            "downloading" => tr("Downloading"),
            "canceling" => tr("Canceling"),
            _ => state_said(state),
        },
        file: if shown {
            text(detail, "printFileName")
        } else {
            String::new()
        },
        percent: (at("printProgress").filter(|_| shown))
            .map(|share| (share.clamp(0.0, 1.0) * 100.0) as u32),
        left: count("estimatedTime").filter(|_| on_job),
        layer: count("printLayer").filter(|_| shown),
        total_layers: count("targetPrintLayer").filter(|_| shown),
        message: if error.is_empty() {
            String::new()
        } else {
            format!("{}: {error}", tr("Error code"))
        },
        heaters: (heaters_of(detail).into_iter())
            .map(|(cap, now, target)| Heater {
                id: cap.id,
                now,
                target,
            })
            .collect(),
        fans: (FANS.iter())
            .filter_map(|(id, key, _)| Some(((*id).to_owned(), at(key)?.clamp(0.0, 100.0) as u32)))
            .collect(),
        speed: at("printSpeedAdjust").map(|speed| speed as i64),
        light: match text(detail, "lightStatus").as_str() {
            "open" => Some(true),
            "close" => Some(false),
            _ => None,
        },
        slots: slots.unwrap_or_default(),
        ..Reading::default()
    }
}

pub struct Flashforge {
    pub local: Local,
    pub relays: Arc<Relays>,
    pub pictures: Arc<Pictures>,
}

impl Flashforge {
    /// Where the camera is: the address `/detail` names, on the printer
    /// alone, else the port the camera is always on.
    pub(super) fn camera_at(&self) -> Target {
        let own = &self.local.address().host;
        let said = (self.local.detail()).map(|detail| text(&detail, "cameraStreamUrl"));
        (said.ok().and_then(|said| target_of(&said, own))).unwrap_or_else(|| Target {
            host: own.clone(),
            port: CAMERA_PORT,
            path: CAMERA_PATH.into(),
        })
    }

    /// Sends one command, then looks until the printer shows that it did it.
    fn tell(
        &self,
        cmd: &str,
        args: &Value,
        did: &dyn Fn(&Value, &Reading) -> bool,
    ) -> Result<(), String> {
        self.local.control(cmd, args)?;
        let most = SHOWS.min(self.local.timeouts().start);
        let until = Instant::now() + most;
        loop {
            if let Ok(detail) = self.local.detail()
                && did(&detail, &reading_of(&detail))
            {
                return Ok(());
            }
            if Instant::now() >= until {
                return Err(tr(UNCHANGED));
            }
            std::thread::sleep(most / 15);
        }
    }

    fn heat(&self, heater: &str, target: f64) -> Result<(), String> {
        let creator = kind_of(&self.local.detail()?).creator;
        let stage = if target > 0.0 { target } else { OFF };
        let mut args = json!({ "platform": LEAVE, "chamber": LEAVE });
        if creator {
            args["nozzles"] = Value::from(vec![LEAVE_NOZZLE; SLOTS]);
        } else {
            args["rightNozzle"] = json!(LEAVE);
            args["leftNozzle"] = json!(LEAVE);
        }
        let index = (heater.strip_prefix("nozzle")).and_then(|index| index.parse::<usize>().ok());
        match (heater, index.filter(|index| creator && *index < SLOTS)) {
            ("bed", _) => args["platform"] = json!(stage),
            ("chamber", _) if creator => args["chamber"] = json!(stage),
            (_, Some(index)) => args["nozzles"][index] = json!(target),
            ("nozzle", _) if !creator => args["rightNozzle"] = json!(stage),
            _ => return Err(tr(super::NOT_HERE)),
        }
        self.tell("temperatureCtl_cmd", &args, &|_, now| {
            (now.heater(heater)).is_some_and(|heater| (heater.target - target).abs() < 1.0)
        })
    }

    /// The speed or a fan; what is not named is left as it is.
    fn machine(&self, key: &str, value: f64, did: &dyn Fn(&Reading) -> bool) -> Result<(), String> {
        let mut args = json!({
            "speed": LEAVE, "zAxisCompensation": LEAVE, "chamberFan": LEAVE, "coolingFan": LEAVE,
        });
        args[key] = json!(value);
        self.tell("printerCtl_cmd", &args, &|_, now| did(now))
    }

    fn job(&self, action: &str, did: &dyn Fn(&Value, &Reading) -> bool) -> Result<(), String> {
        self.tell("jobCtl_cmd", &json!({ "jobID": "", "action": action }), did)
    }
}

impl Device for Flashforge {
    fn caps(&self) -> Result<Caps, String> {
        Ok(caps_of(&self.local.detail()?))
    }

    fn read(&self, _caps: &Caps) -> Result<Reading, String> {
        let mut reading = reading_of(&self.local.detail()?);
        let file = reading.file.clone();
        let path = (!file.is_empty()).then(|| file.clone());
        let on_job = super::on_job(&reading.state);
        reading.picture = (self.pictures).of(&self.local.address().base, &file, on_job, path);
        Ok(reading)
    }

    fn picture(&self, number: u64) -> Option<String> {
        let printer = &self.local.address().base;
        self.pictures.picture(printer, number, |file| {
            let picture = self.local.picture(file)?;
            let kind = picture_type(&picture).ok_or("The printer's preview is not a picture.")?;
            Ok(format!("data:{kind};base64,{}", base64(&picture)))
        })
    }

    fn slot(&self, args: &Value) -> Option<Result<Value, String>> {
        let shown = || {
            let reading = reading_of(&self.local.detail()?);
            let slots = reading.slots.iter().flat_map(|(_, slots)| slots);
            let (slot, can) = (slots.filter_map(|slot| Some((slot, slot.can.as_ref()?))))
                .find(|(_, can)| Some(can.slot) == args["slot"].as_i64())
                .ok_or_else(|| tr("The printer does not report this slot."))?;
            if let Some(why) = &can.edit {
                return Err(why.clone());
            }
            let near = nearest(&slot.color);
            Ok(json!({
                "own": true,
                "name": slot.name,
                "type": slot.kind,
                "color": near.1,
                "exact": near.1 == slot.color,
                "palette": COLOURS.map(|(name, color)| json!({ "name": tr(name), "color": color })),
                "filament": MATERIALS.contains(&slot.kind.as_str()).then_some(&slot.kind),
                "filaments": MATERIALS.map(|kind| json!({ "id": kind, "name": kind, "type": kind })),
            }))
        };
        Some(shown())
    }

    fn holds(&self, args: &Value) -> Option<Result<Command, String>> {
        Some(Material::read(args).map(Command::Material))
    }

    /// The camera (`elegoo_camera`'s relay, which reads any such stream).
    fn camera(&self, action: &str, args: &Value) -> Result<Value, String> {
        let own = &self.local.address().host;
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

    fn command(&self, _caps: &Caps, command: &Command) -> Result<(), String> {
        match command {
            Command::Pause => self.job("pause", &|detail, now| {
                now.state == "paused" || text(detail, "status") == "pausing"
            }),
            Command::Resume => self.job("continue", &|_, now| now.state != "paused"),
            Command::Stop => self.job("cancel", &|_, now| !super::on_job(&now.state)),
            Command::Clear => self.tell(
                "stateCtrl_cmd",
                &json!({ "action": "setClearPlatform" }),
                &|_, now| now.state == "idle",
            ),
            Command::Temperature { heater, target } => self.heat(heater, *target),
            Command::Fan { fan, percent } => {
                let (id, _, key) = (FANS.iter())
                    .find(|(id, ..)| id == fan)
                    .ok_or_else(|| tr(super::NOT_HERE))?;
                self.machine(key, f64::from(*percent), &|now| {
                    let shown = now.fans.iter().find(|(one, _)| one == id);
                    shown.is_some_and(|(_, shown)| shown.abs_diff(*percent) <= 2)
                })
            }
            Command::Speed(speed) => {
                self.machine("speed", *speed as f64, &|now| now.speed == Some(*speed))
            }
            Command::Light(on) => {
                let status = if *on { "open" } else { "close" };
                self.tell("lightControl_cmd", &json!({ "status": status }), &|_, now| {
                    now.light == Some(*on)
                })
            }
            Command::Material(material) => self.tell(
                "msConfig_cmd",
                &json!({ "slot": material.slot + 1, "mt": material.kind, "rgb": material.colour.1 }),
                &|_, now| {
                    let name = (material.slot + 1).to_string();
                    (now.slots.iter().flat_map(|(_, slots)| slots))
                        .find(|slot| slot.name == name)
                        .is_some_and(|slot| {
                            (slot.kind.as_str(), slot.color.as_str())
                                == (material.kind, material.colour.1)
                        })
                },
            ),
            _ => Err(tr(super::NOT_HERE)),
        }
    }
}
