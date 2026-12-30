//! The Bambu Lab printers on the local network, from what they announce of
//! themselves every few seconds: nothing is sent and no printer is asked.
//!
//! The reference: `NetworkAgent::start_discovery(true, false)` (GUI_App.cpp
//! l.1811: listening only), whose answers `DeviceManager::on_machine_alive`
//! takes up and "Other Device" lists (SelectMachinePop.cpp
//! `update_other_devices`, SsdpConnectType.hpp `other_devices_entry`). What
//! an announcement holds is as OpenBambuAPI writes it down: an SSDP NOTIFY
//! to 239.255.255.250 port 2021 with `USN` (the serial), `Location` (the
//! address) and `Dev*.bambu.com`.
//!
//! **Differs**: the reference listens from its start; here from the first
//! look at the Bambu Lab printers, as a system may ask the person whether
//! the app may use the local network. An address is taken only from the
//! printer itself: one that names another than it was sent from is not.

use std::{
    collections::BTreeMap,
    net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket},
    sync::{
        Arc, Mutex, PoisonError, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use socket2::{Domain, Protocol, Socket, Type};

const GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 255, 250);
const PORT: u16 = 2021;

/// A test's port on this machine instead of the network:
/// `EDGE_BAMBU_NEARBY=<port>`.
pub const OVERRIDE: &str = "EDGE_BAMBU_NEARBY";

/// A printer not heard of for so long is no longer listed: they announce
/// themselves several times a minute.
const SILENT: Duration = Duration::from_secs(120);

/// The most printers kept: more is no home or workshop.
const MOST: usize = 200;

/// A printer that announced itself.
#[derive(Clone, Debug, PartialEq)]
pub struct Nearby {
    pub dev_id: String,
    pub name: String,
    pub ip: String,
    /// Its model's code ("C12"), as the printers' list has it.
    pub model: String,
    /// In LAN mode.
    pub lan: bool,
    /// Bound to nobody's account.
    pub free: bool,
}

impl Nearby {
    /// Whether "Other Device" lists it (`other_devices_entry`): one in LAN
    /// mode that is free; any other while nobody is signed in, or a free one.
    pub fn listed(&self, signed_in: bool) -> bool {
        self.free || (!self.lan && !signed_in)
    }
}

/// Where to listen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    Nowhere,
    Network,
    /// On this machine alone, for a test.
    Here(u16),
}

impl Place {
    /// As the environment says; a test build never listens to the network.
    pub fn found() -> Self {
        if crate::MOCKED {
            return Place::Nowhere;
        }
        match std::env::var(OVERRIDE) {
            // An agent's test copy hears no printer but a pretend one.
            Err(_) if crate::test_mode::enabled() => Place::Nowhere,
            Err(_) => Place::Network,
            Ok(port) => port.parse().map_or(Place::Nowhere, Place::Here),
        }
    }
}

type Heard = Mutex<BTreeMap<String, (Nearby, Instant)>>;

/// The listener. It ends with this.
pub struct Listener {
    place: Place,
    started: AtomicBool,
    heard: Arc<Heard>,
    /// The port taken, which a test leaves to the system (`Here(0)`).
    #[cfg(any(test, feature = "mock"))]
    port: std::sync::atomic::AtomicU16,
}

impl Listener {
    pub fn new(place: Place) -> Self {
        Self {
            place,
            started: AtomicBool::new(false),
            heard: Arc::default(),
            #[cfg(any(test, feature = "mock"))]
            port: Default::default(),
        }
    }

    /// The printers heard of lately, by name; the first time it begins to
    /// listen. Never fails: without the network there are none.
    pub fn printers(&self) -> Vec<Nearby> {
        if self.place != Place::Nowhere
            && !self.started.swap(true, Ordering::SeqCst)
            && self.listen().is_err()
        {
            // Tried again the next time.
            self.started.store(false, Ordering::SeqCst);
        }
        let mut heard = self.heard.lock().unwrap_or_else(PoisonError::into_inner);
        heard.retain(|_, (_, at)| at.elapsed() < SILENT);
        let mut list: Vec<Nearby> = heard.values().map(|(one, _)| one.clone()).collect();
        list.sort_by_key(|one| one.name.to_lowercase());
        list
    }

    /// Where a printer is now, if it was heard of.
    pub fn address(&self, dev_id: &str) -> Option<String> {
        (self.printers().into_iter())
            .find(|one| one.dev_id == dev_id)
            .map(|one| one.ip)
    }

    /// Where it listens, once it does.
    #[cfg(any(test, feature = "mock"))]
    pub fn port(&self) -> u16 {
        self.port.load(Ordering::SeqCst)
    }

    fn listen(&self) -> std::io::Result<()> {
        let socket = open(self.place)?;
        #[cfg(any(test, feature = "mock"))]
        (self.port).store(socket.local_addr()?.port(), Ordering::SeqCst);
        let heard: Weak<Heard> = Arc::downgrade(&self.heard);
        std::thread::Builder::new()
            .name("bambu-nearby".into())
            .spawn(move || {
                let mut datagram = [0; 4096];
                while let Some(heard) = heard.upgrade() {
                    match socket.recv_from(&mut datagram) {
                        Ok((length, from)) => {
                            if let Some(one) = read(&datagram[..length], from.ip()) {
                                take(&heard, one);
                            }
                        }
                        Err(error)
                            if matches!(
                                error.kind(),
                                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                            ) => {}
                        Err(_) => std::thread::sleep(Duration::from_secs(1)),
                    }
                }
            })?;
        Ok(())
    }
}

fn take(heard: &Heard, one: Nearby) {
    let mut heard = heard.lock().unwrap_or_else(PoisonError::into_inner);
    if heard.len() < MOST || heard.contains_key(&one.dev_id) {
        heard.insert(one.dev_id.clone(), (one, Instant::now()));
    }
}

/// The socket, shared with whatever other slicer listens as well.
fn open(place: Place) -> std::io::Result<UdpSocket> {
    if !matches!(place, Place::Here(_)) {
        crate::test_mode::reach("", "listening for printers nearby")?;
    }
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    let address = match place {
        Place::Here(port) => SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
        _ => {
            socket.set_reuse_address(true)?;
            // The BSDs share a port only where every socket on it says so.
            #[cfg(any(target_os = "macos", target_os = "freebsd"))]
            socket.set_reuse_port(true)?;
            SocketAddr::from((Ipv4Addr::UNSPECIFIED, PORT))
        }
    };
    socket.bind(&address.into())?;
    let socket: UdpSocket = socket.into();
    if place == Place::Network {
        // Without the group the printers that send to everybody are heard.
        let _ = socket.join_multicast_v4(&GROUP, &Ipv4Addr::UNSPECIFIED);
    }
    socket.set_read_timeout(Some(Duration::from_secs(1)))?;
    Ok(socket)
}

/// An announcement, if it is one of a Bambu Lab printer at `from`.
fn read(datagram: &[u8], from: IpAddr) -> Option<Nearby> {
    let text = String::from_utf8_lossy(datagram);
    let mut lines = text.lines();
    let first = lines.next()?.to_ascii_uppercase();
    if !first.starts_with("NOTIFY") && !first.starts_with("HTTP/1.1") {
        return None;
    }
    let mut said = BTreeMap::new();
    for (key, value) in lines.filter_map(|line| line.split_once(':')) {
        said.insert(key.trim().to_ascii_lowercase(), value.trim().to_owned());
    }
    let get = |key: &str| said.get(key).cloned().unwrap_or_default();
    let dev_id = get("usn");
    if !(8..=32).contains(&dev_id.len()) || !dev_id.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    let ip = get("location");
    let ip = ip.strip_prefix("http://").unwrap_or(&ip);
    let ip: Ipv4Addr = ip.trim_end_matches('/').parse().ok()?;
    let near = ip.is_private() || ip.is_link_local() || ip.is_loopback();
    if from != IpAddr::V4(ip) || !near {
        return None;
    }
    let (name, model) = (get("devname.bambu.com"), get("devmodel.bambu.com"));
    if name.is_empty() && model.is_empty() {
        return None;
    }
    let name: String = name.chars().filter(|c| !c.is_control()).take(100).collect();
    // The first X1s say their names (`MachineObject::parse_printer_type`).
    let model = match model.as_str() {
        "3DPrinter-X1-Carbon" => "BL-P001".to_owned(),
        "3DPrinter-X1" => "BL-P002".to_owned(),
        _ => model.chars().filter(char::is_ascii).take(40).collect(),
    };
    // A later batch of a model says so ("O1C2-V2"): the model is the same.
    let model = match model.rsplit_once("-V") {
        Some((code, batch))
            if !code.is_empty()
                && !batch.is_empty()
                && batch.bytes().all(|b| b.is_ascii_digit()) =>
        {
            code.to_owned()
        }
        _ => model,
    };
    // Said or not said at all: "farm" is the LAN mode of a print farm.
    let connect = get("devconnect.bambu.com").to_ascii_lowercase();
    let lan = matches!(connect.as_str(), "" | "lan" | "farm");
    let bind = get("devbind.bambu.com").to_ascii_lowercase();
    Some(Nearby {
        name: if name.is_empty() {
            dev_id.clone()
        } else {
            name
        },
        dev_id,
        ip: ip.to_string(),
        model,
        lan,
        free: connect == "farm" || matches!(bind.as_str(), "" | "free"),
    })
}

#[cfg(any(test, feature = "mock"))]
#[cfg_attr(not(test), allow(dead_code, unused_imports))]
#[path = "nearby_tests.rs"]
pub mod tests;
