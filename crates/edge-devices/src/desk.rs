//! From a print host's connection to its adapter (`crate::device`), and
//! what is kept between two questions to it: what it has, which kind of
//! host its address is, and the connections that stay open. The desktop
//! app and the hub for phones each have one.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use crate::{
    device::{self, Caps, Device, Reading},
    hosts::{self, Connection, Http, Timeouts, snapmaker},
};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
pub struct Desk {
    caps: Mutex<HashMap<String, Caps>>,
    kinds: Mutex<HashMap<String, &'static str>>,
    /// The cameras of U1s running (`u1_camera`).
    pub monitors: Arc<device::u1_camera::Monitors>,
    /// The pictures of the files Klipper and Flashforge printers are on.
    pub pictures: Arc<device::klipper_picture::Pictures>,
    /// The cameras of Centauri Carbons, Flashforge and Creality printers being read
    /// (`elegoo_camera`).
    pub relays: Arc<device::elegoo_camera::Relays>,
    /// What the CANVASes of Centauri Carbons last said (`elegoo_canvas`).
    pub canvases: Arc<device::elegoo_canvas::Canvases>,
    /// The connections to Centauri Carbon 2s (`cc2`), one a printer.
    pub cc2: Arc<device::cc2::Links>,
}

/// A printer's page: its adapter, the key its facts are kept under, its
/// name for the questions.
pub struct Found {
    pub device: Box<dyn Device>,
    pub key: String,
    pub name: String,
}

/// A print host as it is asked, its secrets with it: what a page is made
/// of. Never shown.
pub struct Reach {
    pub key: String,
    pub name: String,
    pub connection: Connection,
    pub timeouts: Timeouts,
}

/// Why a printer said nothing, and what is known of it all the same.
pub struct Silent {
    pub error: String,
    pub caps: Option<Box<Caps>>,
}

impl Desk {
    /// Which kind of host an "Octo/Klipper" address is: a Moonraker answers
    /// `server/info`; an OctoPrint `api/version` with "OctoPrint". Asked
    /// once for an address.
    fn octo_kind(
        &self,
        connection: &Connection,
        timeouts: Timeouts,
    ) -> Result<&'static str, String> {
        let address = connection.print_host.trim().to_owned();
        if let Some(kind) = lock(&self.kinds).get(&address) {
            return Ok(kind);
        }
        let http = Http::new(connection, timeouts)?;
        let moonraker = http.get("server/info")?;
        let kind = if moonraker.ok() && moonraker.json().is_some_and(|j| j.get("result").is_some())
        {
            "moonraker"
        } else if moonraker.status == 401 || moonraker.status == 403 {
            // A Moonraker that wants a key it was not given, or OctoPrint
            // refusing the key: OctoPrint answers `api/version` 403 too.
            match http.get("api/version") {
                Ok(answer) if answer.json().is_some_and(|j| j.get("api").is_some()) => "octoprint",
                _ => return Err(hosts::http_error(&moonraker)),
            }
        } else {
            hosts::octoprint::version(&http)?;
            "octoprint"
        };
        lock(&self.kinds).insert(address, kind);
        Ok(kind)
    }

    /// The page of a print host; none for a family without a native one.
    pub fn page(&self, reach: Reach) -> Result<Option<Found>, String> {
        let Reach {
            key,
            name,
            connection,
            timeouts,
        } = reach;
        let device: Box<dyn Device> = match connection.host_type.as_str() {
            "octoprint" if snapmaker::is_u1(&connection.printer_model) => {
                Box::new(device::klipper::Klipper {
                    http: Http::new(&connection, timeouts)?,
                    u1: true,
                    monitors: self.monitors.clone(),
                    pictures: self.pictures.clone(),
                })
            }
            "octoprint" => match self.octo_kind(&connection, timeouts)? {
                "moonraker" => Box::new(device::klipper::Klipper {
                    http: Http::new(&connection, timeouts)?,
                    u1: false,
                    monitors: self.monitors.clone(),
                    pictures: self.pictures.clone(),
                }),
                _ => Box::new(device::octo::Octo {
                    http: Http::new(&connection, timeouts)?,
                }),
            },
            "elegoolink" if hosts::elegoo::is_cc2(&connection.printer_model) => {
                Box::new(device::cc2::Cc2::new(
                    &connection,
                    timeouts,
                    self.cc2.clone(),
                    self.relays.clone(),
                )?)
            }
            "elegoolink" => Box::new(device::sdcp::Sdcp {
                link: hosts::elegoo::ElegooLink::new(&connection, timeouts)?,
                relays: self.relays.clone(),
                canvases: self.canvases.clone(),
            }),
            "flashforge" => Box::new(device::flashforge::Flashforge {
                local: hosts::flashforge::Local::new(&connection, timeouts)?,
                relays: self.relays.clone(),
                pictures: self.pictures.clone(),
            }),
            "crealityprint" => Box::new(device::creality::CrealityPage {
                host: hosts::creality::Creality::new(&connection, timeouts)?,
                relays: self.relays.clone(),
                camera_port: device::creality::camera_port(),
            }),
            "prusalink" | "prusaconnect" => Box::new(device::prusalink::PrusaLink {
                http: Http::new(&connection, timeouts)?,
            }),
            _ => return Ok(None),
        };
        Ok(Some(Found { device, key, name }))
    }

    /// What a printer has and shows now. What it has is asked once, and
    /// again with `refresh`.
    pub fn read(&self, found: &Found, refresh: bool) -> Result<(Caps, Reading), Silent> {
        let kept = if refresh {
            None
        } else {
            lock(&self.caps).get(&found.key).cloned()
        };
        let caps = match kept {
            Some(caps) => caps,
            None => {
                let caps = (found.device.caps()).map_err(|error| Silent { error, caps: None })?;
                lock(&self.caps).insert(found.key.clone(), caps.clone());
                caps
            }
        };
        match found.device.read(&caps) {
            Ok(reading) => Ok((caps, reading)),
            Err(error) => Err(Silent {
                error,
                caps: Some(Box::new(caps)),
            }),
        }
    }

    /// What a printer had when it was last asked.
    pub fn known(&self, found: &Found) -> Option<Caps> {
        lock(&self.caps).get(&found.key).cloned()
    }

    /// No printer is left with its camera running for this program, or with
    /// a connection of the few it has.
    pub fn end(&self) {
        self.monitors.end();
        self.relays.end();
        self.cc2.end();
    }
}
