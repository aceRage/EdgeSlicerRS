//! The printers this hub was told of: the same list and the same store of
//! secrets as the desktop app's (`edge_devices::hosts::kept`,
//! `edge_devices::secrets`), in the hub's own folder.

use std::{
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    time::SystemTime,
};

use edge_devices::{
    desk::{Desk, Found, Reach},
    hosts::{
        Connection, Timeouts,
        kept::{self, Device, Kept},
    },
    secrets::{self, Kind, Secrets},
};
use edge_hub::printers::{Listed, Printers};

pub struct Own {
    folder: PathBuf,
    /// As the file was when it was last read: `add` and `remove` are other
    /// runs of this program.
    read: Mutex<(Option<SystemTime>, Vec<Device>)>,
    secrets: Mutex<Box<dyn Secrets>>,
}

/// The list's file, where `Kept` keeps it.
fn file(folder: &Path) -> PathBuf {
    folder.join(kept::FILE)
}

pub fn open_secrets(folder: &Path) -> Box<dyn Secrets> {
    secrets::open(Kind::File, Some(folder))
}

impl Own {
    pub fn new(folder: &Path) -> Self {
        Self {
            folder: folder.to_owned(),
            read: Mutex::default(),
            secrets: Mutex::new(open_secrets(folder)),
        }
    }

    fn devices(&self) -> Vec<Device> {
        let changed = std::fs::metadata(file(&self.folder))
            .and_then(|m| m.modified())
            .ok();
        let mut read = self.read.lock().unwrap_or_else(PoisonError::into_inner);
        if read.0 != changed || changed.is_none() {
            let kept = Kept::open(Some(self.folder.clone()));
            *read = (
                changed,
                kept.all().map(|(_, device)| device.clone()).collect(),
            );
        }
        read.1.clone()
    }
}

impl Printers for Own {
    fn list(&self) -> Vec<Listed> {
        self.devices().iter().map(Listed::of).collect()
    }

    fn found(&self, desk: &Desk, id: &str) -> Result<Option<Found>, String> {
        let device = (self.devices().into_iter().find(|device| device.id == id))
            .ok_or("That printer is not in the list any more.")?;
        let mut held = kept::Held::default();
        if device.has_key || device.has_login {
            let mut store = self.secrets.lock().unwrap_or_else(PoisonError::into_inner);
            // Another run of this program may have written it.
            store.reread();
            let mut get = |id: String| store.get(&id).map_err(|refused| refused.0);
            held.key = get(kept::key_id(&device.id))?;
            held.login = get(kept::login_id(&device.id))?;
        }
        desk.page(Reach {
            key: format!("{}|{}", device.id, device.print_host),
            name: device.shown().to_owned(),
            connection: Connection {
                host_type: device.host_type,
                print_host: kept::with_login(&device.print_host, held.login.as_deref()),
                print_host_webui: device.print_host_webui,
                printhost_cafile: device.printhost_cafile,
                apikey: held.key,
                serial: device.serial,
                printer_model: device.printer_model,
            },
            timeouts: Timeouts::default(),
        })
    }
}
