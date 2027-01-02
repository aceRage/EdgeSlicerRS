//! The Device page of every printer family, on the Bambu monitor's layout
//! (StatusPanel.cpp): what a printer can show and do (`Caps`), what it
//! shows now (`Reading`), and what it is told (`Command`), behind one trait
//! with an adapter for each family.
//!
//! The owner's decision of 2026-11-15: every family gets the native page,
//! not only Bambu (the reference shows a print host its own web page). An
//! adapter draws only what its family's API has; nothing is drawn dead.
//!
//! Safety: every command is refused here unless it was confirmed by the
//! person (`gate` answers the question to ask), and in a state where it
//! cannot act (pause when not printing, the axes while printing, a printer
//! that does not answer). Nothing here looks for printers on the network;
//! an adapter asks only the address it was given. A key or an access code
//! never goes into a `Reading`, a `Caps` or an error.

use serde_json::{Value, json};

use crate::words::{fill, tr};

pub mod bambu;
pub mod bambu_ams;
pub mod bambu_drying;
pub mod bambu_options;
pub mod bambu_pa;
pub mod bambu_service;
pub mod cc2;
mod cc2_link;
#[cfg(any(test, feature = "mock"))]
pub mod cc2_mock;
pub mod creality;
#[cfg(test)]
mod creality_tests;
pub mod elegoo_camera;
pub mod elegoo_canvas;
pub mod elegoo_filament;
pub mod flashforge;
#[cfg(test)]
mod flashforge_tests;
pub mod klipper;
pub mod klipper_picture;
pub mod octo;
pub mod parts;
pub mod prusalink;
pub mod sdcp;
mod sealed;
#[cfg(test)]
mod tests;
pub mod u1_camera;
pub mod u1_filament;
pub mod u1_timelapse;

/// One heater: a toolhead, the bed, the chamber.
#[derive(Clone, Debug, PartialEq)]
pub struct HeaterCap {
    /// What the adapter calls it ("extruder1", "heater_bed", "nozzle").
    pub id: String,
    /// Already in the page's language.
    pub label: String,
    /// The highest target the printer takes; a higher one is brought down
    /// to it, as the reference's `TempInput` does.
    pub max: f64,
    pub settable: bool,
}

/// One fan, 0..100 %.
#[derive(Clone, Debug, PartialEq)]
pub struct FanCap {
    pub id: String,
    pub label: String,
    pub settable: bool,
}

/// The printing speed: Bambu's four levels, or a percent.
#[derive(Clone, Debug, PartialEq)]
pub enum SpeedCap {
    /// (value sent, label).
    Levels(Vec<(i64, String)>),
    Percent {
        min: i64,
        max: i64,
    },
}

/// The axes: jog steps of 1 and 10 mm (StatusPanel's ring; `Caps::fine` has
/// 0.1 mm too), home, and the extruder (10 mm up or down).
#[derive(Clone, Debug, PartialEq)]
pub struct JogCap {
    /// "Bed" on a CoreXY Bambu (the bed moves), else "Z".
    pub z_label: String,
    pub extrude: bool,
}

/// What a printer can show and do: what the page draws.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Caps {
    /// "bambu", "u1", "klipper", "octoprint", "elegoo", "prusalink",
    /// "flashforge", "creality".
    pub family: &'static str,
    pub pause: bool,
    pub resume: bool,
    pub stop: bool,
    /// After a print it waits to be told that the plate is empty.
    pub clear: bool,
    pub heaters: Vec<HeaterCap>,
    pub fans: Vec<FanCap>,
    pub speed: Option<SpeedCap>,
    /// The lamp: its id.
    pub light: Option<String>,
    pub jog: Option<JogCap>,
    /// Of `jog` only the home: how it is told to move an axis is not known
    /// (a Creality).
    pub home_only: bool,
    /// A step of 0.1 mm, and a home of X and Y alone (`G28 X Y`): what a
    /// U1's own page has.
    pub fine: bool,
    /// How many toolheads can be picked up and put back (a U1's).
    pub tools: usize,
    /// The time-lapses it keeps, through `Device::files` ("timelapse").
    pub timelapse: bool,
    /// "ams", "toolheads", "canvas", "ifs" (a Flashforge printer's), "cfs"
    /// or "holders" (a Creality's, a K3's four spool holders without one).
    pub slots: Option<&'static str>,
    pub camera: bool,
    /// The camera is a page of the printer's own that plays it with scripts
    /// (camera-streamer's WebRTC one), not a plain stream.
    pub camera_page: bool,
    /// Bambu's "HMS" and "Update" tabs.
    pub hms: bool,
    pub versions: bool,
    /// The camera as frames the session hands over as data (`Device::camera`),
    /// not an address: Bambu through the bridge, a U1's own firmware, a
    /// Centauri Carbon (`elegoo_camera`).
    pub camera_frames: bool,
    /// The printer's files through `Device::files` (Bambu's "Storage").
    pub storage: bool,
    /// "Update firmware" (`Command::Update`).
    pub update: bool,
    /// The parts the page would draw but cannot now, and why ("camera",
    /// "storage", "update"): Bambu's, with a bridge of protocol 1.0.
    pub unavailable: Vec<(&'static str, String)>,
}

/// A heater now.
#[derive(Clone, Debug, PartialEq)]
pub struct Heater {
    pub id: String,
    pub now: f64,
    pub target: f64,
}

/// One slot of an AMS or one toolhead, and what it holds.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Slot {
    pub name: String,
    pub kind: String,
    /// `#RRGGBB`, or empty.
    pub color: String,
    pub loaded: bool,
    pub active: bool,
    /// 0..100, -1 unknown.
    pub remain: i64,
    /// More about it (vendor, sub-type, nozzle).
    pub detail: String,
    /// A toolhead that is on the carriage, where the printer says so.
    pub held: bool,
    /// What a toolhead holds can be changed from here (`Command::Filament`).
    pub edit: bool,
    /// What can be done with it: a Bambu Lab printer's AMS, and what a
    /// Carbon 2's CANVAS holds (`edit` alone).
    pub can: Option<bambu_ams::Allowed>,
}

/// One nozzle of a rack (BambuRackTemps.hpp `rack_heaters`): looked at only,
/// the reference sets none of them either.
#[derive(Clone, Debug, PartialEq)]
pub struct RackNozzle {
    pub name: String,
    /// "0.4 mm", or empty.
    pub size: String,
    pub present: bool,
    /// In the extruder: its temperature is the extruder's.
    pub mounted: bool,
    pub temp: Option<(f64, f64)>,
    /// "heating", "holding", "cooling", "idle", or empty where not told.
    pub state: &'static str,
}

/// One HMS message of a Bambu printer.
#[derive(Clone, Debug, PartialEq)]
pub struct Hms {
    pub code: String,
    pub level: String,
    pub module: String,
    pub text: String,
}

/// What a printer shows now.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Reading {
    /// "idle", "preparing", "printing", "paused", "finished", "cancelled",
    /// "error", "busy".
    pub state: String,
    /// The state in the page's language, or the stage the printer is on.
    pub said: String,
    pub file: String,
    pub percent: Option<u32>,
    /// Seconds.
    pub left: Option<u32>,
    pub layer: Option<u32>,
    pub total_layers: Option<u32>,
    /// Whether a card is in, where the printer says so.
    pub storage: Option<bool>,
    /// The printer's own message (an error, a stage).
    pub message: String,
    pub heaters: Vec<Heater>,
    /// The nozzles of a rack that says how warm each is.
    pub rack: Vec<RackNozzle>,
    /// (fan id, percent).
    pub fans: Vec<(String, u32)>,
    /// The level or the percent in force.
    pub speed: Option<i64>,
    pub light: Option<bool>,
    /// The axes homed ("xyz", "xy", ""), when the printer says.
    pub homed: Option<String>,
    /// The heater of the toolhead the extruder's buttons move, where a
    /// printer has several.
    pub extruder: Option<String>,
    /// Groups of slots (an AMS or a CANVAS each, or the toolheads), with their names.
    pub slots: Vec<(String, Vec<Slot>)>,
    /// "Unload" beside the extruder's buttons, where it stands: why it
    /// cannot be pressed, or nothing.
    pub withdraw: Option<Option<String>>,
    /// A Bambu Lab printer's own dialogs, as the page draws them
    /// (`bambu_options`, `bambu_drying`).
    pub panels: Value,
    pub camera: Option<String>,
    pub hms: Vec<Hms>,
    /// (module, software version, hardware version, serial).
    pub versions: Vec<(String, String, String, String)>,
    /// What the printer says of a firmware update.
    pub update: Option<crate::ultranet::machine::Upgrade>,
    /// The number of the job's picture (`Device::picture`), once there is
    /// one: another number, another picture.
    pub picture: Option<u64>,
    /// Whether objects of the running print can be skipped (`parts`).
    pub skipping: parts::Skipping,
}

impl Reading {
    pub fn heater(&self, id: &str) -> Option<&Heater> {
        self.heaters.iter().find(|heater| heater.id == id)
    }

    /// Whether it is paused since a filament ran out: only a Bambu printer
    /// says so of a pause, as its stage 6.
    pub fn ran_out(&self) -> bool {
        self.state == "paused" && Some(&self.said) == bambu::stage(6).as_ref()
    }
}

/// What a printer is told.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Pause,
    Resume,
    Stop,
    /// The plate is empty: the printer may take its next print.
    Clear,
    Temperature {
        heater: String,
        target: f64,
    },
    Fan {
        fan: String,
        percent: u32,
    },
    Speed(i64),
    Light(bool),
    /// An axis ('x', 'y', 'z') and millimetres.
    Jog {
        axis: char,
        mm: f64,
    },
    /// All axes, or X and Y alone.
    Home {
        xy: bool,
    },
    /// Picks up the toolhead of this number (from 0), or puts it back.
    Tool {
        index: usize,
        park: bool,
    },
    /// What the toolhead of this number (from 0) is said to hold.
    Filament {
        index: usize,
        filament: u1_filament::Filament,
    },
    /// What a slot of a CANVAS, or the one spool without, is said to hold.
    Spool(elegoo_filament::Spool),
    /// What a Flashforge printer's slot is said to hold.
    Material(flashforge::Material),
    /// Millimetres of filament, negative to draw it back.
    Extrude(f64),
    /// "Update firmware" to the version the person was shown.
    Update {
        version: String,
    },
    /// What a Bambu Lab printer alone is told: asked for by `Device::ask`,
    /// not `gate`.
    Bambu(bambu_ams::Order),
}

/// A file on the printer as `Device::files` lists it (Bambu's storage).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct DeviceFile {
    pub name: String,
    pub path: String,
    /// Seconds since 1970.
    pub time: Option<f64>,
    pub size: Option<u64>,
    /// Where a frame plays it, how long it is in the printer's words, and
    /// its picture as data: a U1's time-lapse.
    pub url: Option<String>,
    pub length: String,
    pub picture: Option<String>,
}

/// One family's printers.
pub trait Device: Send + Sync {
    /// What the page draws. May ask the printer (which objects a Klipper
    /// has); the session keeps the answer while Device is looked at.
    fn caps(&self) -> Result<Caps, String>;
    /// What the printer shows now.
    fn read(&self, caps: &Caps) -> Result<Reading, String>;
    /// Tells the printer. Called only once `gate` let it through and the
    /// person confirmed it.
    fn command(&self, caps: &Caps, command: &Command) -> Result<(), String>;
    /// The question a `Command::Bambu` asks first, or why it cannot be.
    fn ask(&self, _order: &bambu_ams::Order, _printer: &str) -> Result<Confirm, String> {
        Err(tr(NOT_HERE))
    }
    /// The dialog of a slot (`{ unit, slot }`) whose filaments the family
    /// itself lists; none where they are presets (Bambu's).
    fn slot(&self, _args: &Value) -> Option<Result<Value, String>> {
        None
    }
    /// The command such a dialog's answer is.
    fn holds(&self, _args: &Value) -> Option<Result<Command, String>> {
        None
    }
    /// The camera as frames (`caps.camera_frames`): "start" (`{ pace }`, how
    /// long after one frame the next is asked for, where the family says),
    /// "frame" (`{ seq, picture }`, the picture a `data:` URL), "stop"; and
    /// "check", whether the camera's own page answers (`caps.camera_page`).
    /// `args`: what the page can play and has (`bambu`).
    fn camera(&self, _action: &str, _args: &Value) -> Result<Value, String> {
        Err(tr(NOT_HERE))
    }
    /// The job's picture (`Reading::picture`), a `data:` URL.
    fn picture(&self, _number: u64) -> Option<String> {
        None
    }
    /// The printer's files of a kind ("timelapse", "video", "model").
    fn files(&self, _kind: &str) -> Result<Vec<DeviceFile>, String> {
        Err(tr(NOT_HERE))
    }
    /// Deletes one, once the person confirmed it.
    fn delete_file(&self, _path: &str) -> Result<(), String> {
        Err(tr(NOT_HERE))
    }
    /// The objects of the running print, asked now.
    fn parts(&self) -> Result<parts::Parts, parts::Cannot> {
        Err(parts::unsupported(parts::NOT_KLIPPER))
    }
    /// Skips these of them, by the names `parts` gave. It cannot be undone:
    /// called only once the person confirmed it, for the print `parts` was
    /// just read of, and never for all that are left.
    fn skip(&self, _ids: &[String]) -> Result<(), parts::Unskipped> {
        Err(parts::Unskipped::Not(tr(NOT_HERE)))
    }
}

/// The question asked before a command, in the page's language.
#[derive(Clone, Debug, PartialEq)]
pub struct Confirm {
    pub title: String,
    pub lines: Vec<String>,
    /// The confirming button's words.
    pub ok: String,
}

impl Confirm {
    pub fn json(&self) -> Value {
        json!({ "title": self.title, "lines": self.lines, "ok": self.ok, "blocking": false })
    }
}

/// The reference's lowest temperature a target is set to (StatusPanel.cpp
/// `bed_temp_range`, `nozzle_temp_range`: 20); 0 turns a heater off.
const LOWEST: f64 = 20.0;
/// Below this the reference asks before the extruder moves
/// (`TEMP_THRESHOLD_ALLOW_E_CTRL`).
const COLD_EXTRUSION: f64 = 170.0;

/// A command read from the page's arguments.
pub fn command_of(args: &Value) -> Result<Command, String> {
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .ok_or("action was not given")?;
    let text = |key: &str| {
        args.get(key)
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or(format!("{key} was not given"))
    };
    let number = |key: &str| {
        args.get(key)
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite())
            .ok_or(format!("{key} was not given"))
    };
    Ok(match action {
        "pause" => Command::Pause,
        "resume" => Command::Resume,
        "stop" => Command::Stop,
        "clear" => Command::Clear,
        "temperature" => Command::Temperature {
            heater: text("heater")?,
            target: number("target")?,
        },
        "fan" => Command::Fan {
            fan: text("fan")?,
            percent: number("percent")?.clamp(0.0, 100.0).round() as u32,
        },
        "speed" => Command::Speed(number("value")?.round() as i64),
        "light" => Command::Light(
            args.get("on")
                .and_then(Value::as_bool)
                .ok_or("on was not given")?,
        ),
        "jog" => {
            let axis = text("axis")?;
            let axis = match axis.as_str() {
                "x" | "y" | "z" => axis.chars().next().unwrap_or('x'),
                other => return Err(format!("{other} is not an axis")),
            };
            let mm = number("mm")?;
            if ![0.1, 1.0, 10.0].contains(&mm.abs()) {
                return Err("The axes move by 0.1, 1 or 10 mm.".into());
            }
            Command::Jog { axis, mm }
        }
        "home" => Command::Home {
            xy: args.get("axes").and_then(Value::as_str) == Some("xy"),
        },
        "tool" => Command::Tool {
            index: args
                .get("index")
                .and_then(Value::as_u64)
                .and_then(|index| usize::try_from(index).ok())
                .ok_or("index was not given")?,
            park: args.get("park").and_then(Value::as_bool) == Some(true),
        },
        "filament" => Command::Filament {
            index: args
                .get("index")
                .and_then(Value::as_u64)
                .and_then(|index| usize::try_from(index).ok())
                .ok_or("index was not given")?,
            filament: u1_filament::Filament::read(args)?,
        },
        "extrude" => {
            let mm = number("mm")?;
            if mm.abs() != 10.0 {
                return Err("The extruder moves by 10 mm.".into());
            }
            Command::Extrude(mm)
        }
        "update" => Command::Update {
            version: text("version")?,
        },
        other => match bambu_ams::read(other, args)? {
            Some(order) => Command::Bambu(order),
            None => return Err(format!("there is no command {other}")),
        },
    })
}

/// Whether the printer is on a job it has not finished.
fn on_job(state: &str) -> bool {
    matches!(state, "printing" | "paused" | "preparing")
}

/// The sentence every command that moves or heats the printer ends with:
/// what to look at on the printer first.
pub const CHECK: &str = "Before you go on, look at the printer: the bed and the space around the toolhead should be clear, and nobody's hands near it.";

/// Whether `command` may be sent to a printer that can do `caps` and is
/// doing `reading`, and the question to ask first (every command is
/// asked; the reference asks only before "Stop", the owner asks before
/// everything). `printer` is its name, for the question. A target above
/// the heater's limit is brought down to it (the command is changed).
pub fn gate(
    command: &mut Command,
    caps: &Caps,
    reading: &Reading,
    printer: &str,
) -> Result<Confirm, String> {
    let refuse = |why: &str| Err(why.to_owned());
    let state = reading.state.as_str();
    let confirm = |title: String, line: String, check: bool| {
        let mut lines = vec![line];
        if check {
            lines.push(tr(CHECK));
        }
        Ok(Confirm {
            title,
            lines,
            ok: tr("Confirm"),
        })
    };
    let set =
        |what: &str, value: String| fill(&tr("Set %s to %s on %s?"), &[&what, &value, &printer]);
    match command {
        Command::Bambu(_) => refuse(&tr(NOT_HERE)),
        Command::Pause => {
            if !caps.pause {
                return refuse(&tr(NOT_HERE));
            }
            if state != "printing" {
                return refuse(&tr(
                    "The printer is not printing, so there is nothing to pause.",
                ));
            }
            confirm(
                tr("Pause"),
                fill(&tr("Pause the print on %s?"), &[&printer]),
                false,
            )
        }
        Command::Resume => {
            if !caps.resume {
                return refuse(&tr(NOT_HERE));
            }
            if state != "paused" {
                return refuse(&tr("The printer has no paused print to resume."));
            }
            confirm(
                tr("Resume"),
                fill(&tr("Resume the print on %s?"), &[&printer]),
                true,
            )
        }
        Command::Stop => {
            if !caps.stop {
                return refuse(&tr(NOT_HERE));
            }
            if !on_job(state) {
                return refuse(&tr(
                    "The printer is not printing, so there is nothing to stop.",
                ));
            }
            // StatusPanel.cpp l.2051: the reference's own question.
            confirm(
                tr("Cancel print"),
                tr("Are you sure you want to cancel this print?"),
                false,
            )
        }
        Command::Clear => {
            if !caps.clear {
                return refuse(&tr(NOT_HERE));
            }
            if !matches!(state, "finished" | "cancelled") {
                return refuse(&tr(
                    "The printer is not waiting for its plate to be cleared.",
                ));
            }
            confirm(
                tr("Plate cleared"),
                fill(
                    &tr("Is the plate of %s empty? It takes its next print after this."),
                    &[&printer],
                ),
                false,
            )
        }
        Command::Temperature { heater, target } => {
            let Some(cap) = caps.heaters.iter().find(|cap| cap.id == *heater) else {
                return refuse(&tr(NOT_HERE));
            };
            if !cap.settable {
                return refuse(&tr(NOT_HERE));
            }
            if *target < 0.0 {
                return refuse(&tr("A temperature below 0 °C cannot be set."));
            }
            // TempInput: below the lowest is off, above the limit the limit.
            let mut value = target.round();
            if value > 0.0 && value < LOWEST {
                value = LOWEST;
            }
            if value > cap.max {
                value = cap.max;
            }
            *target = value;
            let shown = if value == 0.0 {
                tr("Off")
            } else {
                format!("{value} °C")
            };
            confirm(tr("Confirm"), set(&cap.label, shown), value > 0.0)
        }
        Command::Fan { fan, percent } => {
            let Some(cap) = caps.fans.iter().find(|cap| cap.id == *fan) else {
                return refuse(&tr(NOT_HERE));
            };
            if !cap.settable {
                return refuse(&tr(NOT_HERE));
            }
            confirm(
                tr("Confirm"),
                set(&cap.label, format!("{percent} %")),
                false,
            )
        }
        Command::Speed(value) => {
            let shown = match &caps.speed {
                Some(SpeedCap::Levels(levels)) => match levels.iter().find(|(v, _)| v == value) {
                    Some((_, label)) => label.clone(),
                    None => return refuse(&tr(NOT_HERE)),
                },
                Some(SpeedCap::Percent { min, max }) => {
                    *value = (*value).clamp(*min, *max);
                    format!("{value} %")
                }
                None => return refuse(&tr(NOT_HERE)),
            };
            confirm(tr("Confirm"), set(&tr("Speed"), shown), false)
        }
        Command::Light(on) => {
            if caps.light.is_none() {
                return refuse(&tr(NOT_HERE));
            }
            confirm(
                tr("Confirm"),
                set(&tr("Lamp"), if *on { tr("On") } else { tr("Off") }),
                false,
            )
        }
        Command::Jog { axis, mm } => {
            let Some(jog) = caps.jog.as_ref().filter(|_| !caps.home_only) else {
                return refuse(&tr(NOT_HERE));
            };
            if state == "printing" || state == "preparing" {
                return refuse(&tr(MOVING));
            }
            if caps.family == "elegoo" && matches!(state, "paused" | "busy") {
                return refuse(&tr(AT_WORK));
            }
            if mm.abs() < 1.0 && !caps.fine {
                return refuse(&tr(NOT_HERE));
            }
            let axis = *axis;
            let name = match axis {
                'z' => jog.z_label.clone(),
                other => other.to_ascii_uppercase().to_string(),
            };
            let mut lines = vec![fill(
                &tr("Move %s by %s mm on %s?"),
                &[&name, &format!("{mm:+}"), &printer],
            )];
            // RecenterDialog: the reference sends the move, then asks for a
            // home when the axis is not homed; here it is said first.
            if reading
                .homed
                .as_ref()
                .is_some_and(|homed| !homed.contains(axis))
            {
                lines.push(format!(
                    "{}{}",
                    tr("Please home all axes (click "),
                    tr(") to locate the toolhead's position. This prevents device moving beyond the printable boundary and causing equipment wear.")
                ));
            }
            // The first Carbon says nothing of it.
            if caps.family == "elegoo" && reading.homed.is_none() {
                lines.push(tr(NOT_TOLD));
            }
            lines.push(tr(CHECK));
            Ok(Confirm {
                title: tr("Confirm"),
                lines,
                ok: tr("Confirm"),
            })
        }
        Command::Home { xy } => {
            if caps.jog.is_none() || (*xy && !caps.fine) {
                return refuse(&tr(NOT_HERE));
            }
            if state == "printing" || state == "preparing" {
                return refuse(&tr(MOVING));
            }
            let still = caps.family == "elegoo" || caps.home_only;
            if still && matches!(state, "paused" | "busy") {
                return refuse(&tr(AT_WORK));
            }
            confirm(
                tr("Go Home"),
                if *xy {
                    fill(&tr("Home X and Y on %s?"), &[&printer])
                } else {
                    fill(&tr("Home all axes on %s?"), &[&printer])
                },
                true,
            )
        }
        // Never with a job on the printer, a paused one included: it goes on
        // with the toolhead it left off with.
        Command::Tool { index, park } => {
            if *index >= caps.tools {
                return refuse(&tr(NOT_HERE));
            }
            if on_job(state) {
                return refuse(&tr(CHANGING));
            }
            let head = format!("T{}", *index + 1);
            if *park {
                confirm(
                    tr("Park Extruder"),
                    fill(&tr("Put toolhead %s back on %s?"), &[&head, &printer]),
                    true,
                )
            } else {
                confirm(
                    tr("Pick Extruder"),
                    fill(&tr("Pick up toolhead %s on %s?"), &[&head, &printer]),
                    true,
                )
            }
        }
        // Nor what one holds: the print was started with it.
        Command::Filament { index, filament } => {
            if *index >= caps.tools {
                return refuse(&tr(NOT_HERE));
            }
            if on_job(state) {
                return refuse(&tr(CHANGING));
            }
            let head = format!("T{}", *index + 1);
            let slot = reading.slots.iter().flat_map(|(_, slots)| slots);
            if !slot.clone().any(|slot| slot.name == head && slot.loaded) {
                return refuse(&tr(
                    "Current filament not loaded, please load filament first",
                ));
            }
            if !slot.clone().any(|slot| slot.name == head && slot.edit) {
                return refuse(&tr(
                    "The printer has read this spool itself: what it holds is not changed from here.",
                ));
            }
            confirm(
                tr("Edit Filament"),
                set(&head, format!("{}, #{}", filament.name(), filament.color)),
                false,
            )
        }
        Command::Spool(spool) => {
            let slots = reading.slots.iter().flat_map(|(_, slots)| slots);
            let named = slots.filter_map(|slot| Some((slot, slot.can.as_ref()?)));
            let Some((slot, can)) = named
                .into_iter()
                .find(|(_, can)| (can.unit, can.slot) == (spool.unit, spool.slot))
            else {
                return refuse(&tr("The printer does not report this slot."));
            };
            if let Some(why) = &can.edit {
                return refuse(why);
            }
            confirm(
                tr("Edit Filament"),
                set(
                    &slot.name,
                    format!("{}, {}", spool.filament.shown(), spool.color),
                ),
                false,
            )
        }
        Command::Material(material) => {
            let name = (material.slot + 1).to_string();
            let slots = reading.slots.iter().flat_map(|(_, slots)| slots);
            let Some(can) = slots
                .filter(|slot| slot.name == name)
                .find_map(|slot| slot.can.as_ref())
            else {
                return refuse(&tr("The printer does not report this slot."));
            };
            if let Some(why) = &can.edit {
                return refuse(why);
            }
            confirm(
                tr("Edit Filament"),
                set(
                    &name,
                    format!("{}, {}", material.kind, tr(material.colour.0)),
                ),
                false,
            )
        }
        Command::Extrude(mm) => {
            if !caps.jog.as_ref().is_some_and(|jog| jog.extrude) {
                return refuse(&tr(NOT_HERE));
            }
            if state == "printing" || state == "preparing" {
                return refuse(&tr(MOVING));
            }
            let load = *mm > 0.0;
            let mut line = if load {
                fill(
                    &tr("Push %s mm of filament through the nozzle on %s?"),
                    &[&mm.abs(), &printer],
                )
            } else {
                fill(
                    &tr("Draw %s mm of filament back from the nozzle on %s?"),
                    &[&mm.abs(), &printer],
                )
            };
            // Which of several toolheads it is: not the one picked on the
            // page, but the one the printer has in use.
            let used = reading.extruder.as_ref();
            if let Some(cap) = used.and_then(|id| caps.heaters.iter().find(|h| h.id == *id)) {
                line = format!("{}: {line}", cap.label);
            }
            // StatusPanel.cpp l.3626: below 170 °C the reference warns,
            // with "Still load" / "Still unload".
            let cold = used
                .and_then(|id| reading.heater(id))
                .or(reading.heaters.first())
                .is_some_and(|nozzle| nozzle.now < COLD_EXTRUSION);
            if cold {
                return Ok(Confirm {
                    title: tr("Warning"),
                    lines: vec![
                        tr(
                            "Please heat the nozzle to above 170°C before loading or unloading filament.",
                        ),
                        line,
                    ],
                    ok: if load {
                        tr("Still load")
                    } else {
                        tr("Still unload")
                    },
                });
            }
            confirm(tr("Extruder"), line, false)
        }
        // The riskiest command here: never while a job is on the printer,
        // only to a version the printer says it found, the one the person
        // was shown, and asked with the reference's own words.
        Command::Update { version } => {
            if !caps.update {
                return refuse(&unavailable(caps, "update"));
            }
            if on_job(state) || state == "busy" {
                return refuse(&tr(
                    "The printer is printing: its firmware cannot be updated now.",
                ));
            }
            let Some(up) = reading.update.as_ref().filter(|up| up.display == Some(1)) else {
                return refuse(&tr("The printer has found no firmware update to install."));
            };
            if up.ota_new.is_empty() && up.versions.is_empty() {
                return refuse(&tr(
                    "The printer has not said which firmware it would install.",
                ));
            }
            if *version != up.ota_new {
                return refuse(&tr(
                    "The firmware the printer offers changed since it was shown. Look at it again.",
                ));
            }
            let mut lines: Vec<String> = up
                .versions
                .iter()
                .map(|(module, now, new)| format!("{module}: {now} → {new}"))
                .collect();
            if lines.is_empty() {
                lines.push(format!("ota: → {}", up.ota_new));
            }
            lines.push(tr(
                "Are you sure you want to update? This will take about 10 minutes. Do not turn off the power while the printer is updating.",
            ));
            Ok(Confirm {
                title: tr("Update firmware"),
                lines,
                ok: tr("Confirm"),
            })
        }
    }
}

/// Why a part of the page cannot be had now (`Caps::unavailable`), else
/// "cannot do that from here".
pub fn unavailable(caps: &Caps, part: &str) -> String {
    caps.unavailable
        .iter()
        .find(|(name, _)| *name == part)
        .map_or_else(|| tr(NOT_HERE), |(_, why)| why.clone())
}

/// A control the printer has not got.
pub const NOT_HERE: &str = "This printer cannot do that from here.";
/// The axes while a print runs (the reference turns them off then).
pub const MOVING: &str = "The printer is printing: the axes and the extruder cannot be moved now.";

/// A Centauri Carbon that is paused, levels, heats or homes: what a move does
/// to such a job is written nowhere.
pub const AT_WORK: &str = "The printer is at work or paused: its axes cannot be moved now.";
pub const NOT_TOLD: &str = "This printer does not say whether its axes are homed. If it was just switched on, home them first.";

/// A change of toolhead while a job is on the printer.
pub const CHANGING: &str = "There is a print on the printer: its toolheads cannot be changed now.";
/// What a slot of a CANVAS holds, meanwhile.
pub const HOLDING: &str =
    "There is a print on the printer: what a slot holds cannot be changed now.";

/// `Caps` for the page.
pub fn caps_json(caps: &Caps) -> Value {
    json!({
        "family": caps.family,
        "pause": caps.pause,
        "resume": caps.resume,
        "stop": caps.stop,
        "clear": caps.clear,
        "heaters": caps.heaters.iter().map(|h| json!({ "id": h.id, "label": h.label, "max": h.max, "settable": h.settable })).collect::<Vec<_>>(),
        "fans": caps.fans.iter().map(|f| json!({ "id": f.id, "label": f.label, "settable": f.settable })).collect::<Vec<_>>(),
        "speed": match &caps.speed {
            None => Value::Null,
            Some(SpeedCap::Levels(levels)) => json!({ "kind": "levels", "levels": levels.iter().map(|(v, l)| json!({ "value": v, "label": l })).collect::<Vec<_>>() }),
            Some(SpeedCap::Percent { min, max }) => json!({ "kind": "percent", "min": min, "max": max }),
        },
        "light": caps.light.is_some(),
        "jog": caps.jog.as_ref().map(|jog| json!({ "z_label": jog.z_label, "extrude": jog.extrude })),
        "home_only": caps.home_only,
        "fine": caps.fine,
        "tools": caps.tools,
        "filaments": if caps.tools > 0 { u1_filament::list() } else { Value::Null },
        "timelapse": caps.timelapse,
        "slots": caps.slots,
        "camera": caps.camera,
        "camera_page": caps.camera_page,
        "hms": caps.hms,
        "versions": caps.versions,
        "camera_frames": caps.camera_frames,
        "storage": caps.storage,
        "update": caps.update,
        "unavailable": caps.unavailable.iter().map(|(part, why)| (part.to_string(), Value::from(why.clone()))).collect::<serde_json::Map<_, _>>(),
    })
}

/// `Reading` for the page.
pub fn reading_json(reading: &Reading) -> Value {
    json!({
        "online": true,
        "state": reading.state,
        "said": reading.said,
        "file": reading.file,
        "percent": reading.percent,
        "left": reading.left,
        "left_text": reading.left.map(|left| crate::ultranet::machine::time_dhm(i64::from(left))),
        "layer": reading.layer,
        "total_layers": reading.total_layers,
        "storage": reading.storage,
        "message": reading.message,
        "heaters": reading.heaters.iter().map(|h| json!({ "id": h.id, "now": h.now, "target": h.target })).collect::<Vec<_>>(),
        "fans": reading.fans.iter().map(|(id, percent)| json!({ "id": id, "percent": percent })).collect::<Vec<_>>(),
        "rack": reading.rack.iter().map(|n| json!({
            "name": n.name, "size": n.size, "present": n.present, "mounted": n.mounted,
            "now": n.temp.map(|t| t.0), "target": n.temp.map(|t| t.1), "state": n.state,
        })).collect::<Vec<_>>(),
        "speed": reading.speed,
        "light": reading.light,
        "homed": reading.homed,
        "extruder": reading.extruder,
        "slots": reading.slots.iter().map(|(name, slots)| json!({
            "name": name,
            "slots": slots.iter().map(|s| json!({
                "name": s.name, "type": s.kind, "color": s.color, "loaded": s.loaded,
                "active": s.active, "held": s.held, "edit": s.edit, "remain": s.remain, "detail": s.detail,
                "can": s.can.as_ref().map(bambu_ams::Allowed::json),
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "withdraw": reading.withdraw.as_ref().map(|why| json!({ "why": why })),
        "panels": reading.panels,
        "camera": reading.camera,
        "picture": reading.picture,
        "hms": reading.hms.iter().map(|h| json!({ "code": h.code, "level": h.level, "module": h.module, "text": h.text })).collect::<Vec<_>>(),
        "versions": reading.versions.iter().map(|(name, sw, hw, sn)| json!({ "name": name, "sw": sw, "hw": hw, "sn": sn })).collect::<Vec<_>>(),
        "update": reading.update.as_ref().map(|up| json!({
            "state": up.display, "status": up.status, "progress": up.progress, "forced": up.forced,
            "version": up.ota_new,
            "versions": up.versions.iter().map(|(module, now, new)| json!({ "module": module, "now": now, "new": new })).collect::<Vec<_>>(),
        })),
    })
}

/// A state of the reference's words (`print_stats.state` and the rest made
/// one of `Reading::state`'s).
pub fn state_said(state: &str) -> String {
    match state {
        "idle" => tr("Idle"),
        "preparing" => tr("Preparing"),
        "printing" => tr("Printing"),
        "paused" => tr("Paused"),
        "finished" => tr("Finished"),
        "cancelled" => tr("Canceled"),
        "error" => tr("Error"),
        "busy" => tr("Busy"),
        _ => tr("Unknown"),
    }
}

/// An address in a printer's answer (a webcam's `/webcam/?action=stream`)
/// made whole against the printer's base address; only http and https.
pub fn absolute(base: &str, path: &str) -> Option<String> {
    let path = path.trim();
    if path.is_empty() {
        return None;
    }
    if path.starts_with("http://") || path.starts_with("https://") {
        return Some(path.to_owned());
    }
    if path.contains("://") {
        return None;
    }
    let after = base.find("://")? + 3;
    let origin_end = base[after..].find('/').map_or(base.len(), |at| after + at);
    if let Some(rest) = path.strip_prefix('/') {
        Some(format!("{}/{}", &base[..origin_end], rest))
    } else {
        Some(format!("{}{}", base, path))
    }
}
