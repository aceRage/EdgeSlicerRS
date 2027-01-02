//! The search for Creality printers on the network, once, because the person
//! asked (`CrealityHostDiscovery.cpp`, `cxmdns.cpp`): every service on it is
//! asked for by DNS-SD, and each printer that answers with one of Creality's
//! is asked what it is and whether it has a CFS.

use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket},
    time::{Duration, Instant},
};

use super::{Connection, Timeouts, creality};
use crate::{
    ultranet::nearby::Place,
    words::{fill, tr},
};

const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
const PORT: u16 = 5353;
const SERVICES: &str = "_services._dns-sd._udp.local";
/// How long answers are waited for; the question goes out every quarter.
pub const SEARCH_TIME: Duration = Duration::from_secs(4);
/// The most printers that are asked what they are.
const MOST: usize = 32;

/// A printer that answered.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Nearby {
    /// "Creality K3 (1A2B)".
    pub name: String,
    pub address: String,
    /// As the printer presets call it, "Creality K3", or empty.
    pub model: String,
    /// "CFS Nano", "2 x CFS", or empty.
    pub cfs: String,
}

/// The port on this computer a search asks instead of the network, for a
/// test copy of the app beside a pretend printer.
const SEARCH_OVERRIDE: &str = "EDGE_CREALITY_SEARCH_PORT";

/// Where a search asks: the network, but never in a test build, and in an
/// agent's test copy only this computer.
pub fn place() -> Place {
    if crate::MOCKED {
        return Place::Nowhere;
    }
    match std::env::var(SEARCH_OVERRIDE) {
        Err(_) => Place::Network,
        Ok(port) => port.parse().map_or(Place::Nowhere, Place::Here),
    }
}

/// A name in a packet, and where what follows it starts.
fn name_at(packet: &[u8], mut at: usize) -> Option<(String, usize)> {
    let (mut name, mut after) = (String::new(), None);
    for _ in 0..64 {
        let length = usize::from(*packet.get(at)?);
        match length {
            0 => return Some((name, after.unwrap_or(at + 1))),
            1..=63 => {
                let label = packet.get(at + 1..at + 1 + length)?;
                if !name.is_empty() {
                    name.push('.');
                }
                name.push_str(&String::from_utf8_lossy(label));
                at += 1 + length;
            }
            192..=255 => {
                after.get_or_insert(at + 2);
                at = (length & 63) << 8 | usize::from(*packet.get(at + 1)?);
            }
            _ => return None,
        }
    }
    None
}

/// Creality's services in an answer (`parse_discovery_reply`).
pub(super) fn services_in(packet: &[u8]) -> Vec<String> {
    let word = |at: usize| Some(u16::from_be_bytes([*packet.get(at)?, *packet.get(at + 1)?]));
    let mut found = Vec::new();
    let mut read = || {
        if word(0)? != 0 || word(2)? & 0x8000 == 0 {
            return None;
        }
        let mut at = 12;
        for _ in 0..word(4)? {
            at = name_at(packet, at)?.1 + 4;
        }
        for _ in 0..word(6)? {
            let (name, next) = name_at(packet, at)?;
            let (kind, class, length) = (word(next)?, word(next + 2)?, word(next + 8)?);
            let data = next + 10;
            if name.eq_ignore_ascii_case(SERVICES) && kind == 12 && class & 0x7FFF == 1 {
                let (service, _) = name_at(packet, data)?;
                if service.to_lowercase().contains("creality") {
                    found.push(service);
                }
            }
            at = data + usize::from(length);
        }
        Some(())
    };
    let _ = read();
    found
}

/// The last four characters of the device's id in its service's name
/// (`device_suffix`).
fn suffix(service: &str) -> String {
    let id = service.rsplit_once('-').map_or("", |(_, id)| id);
    let id: Vec<char> = (id.split('.').next().unwrap_or_default().chars())
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    id[id.len().saturating_sub(4)..].iter().collect()
}

/// The question: every service there is, answered to this socket.
fn question() -> Vec<u8> {
    let mut packet = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for label in SERVICES.split('.') {
        packet.push(label.len() as u8);
        packet.extend_from_slice(label.as_bytes());
    }
    // PTR, IN, and an answer to the one who asks.
    packet.extend_from_slice(&[0, 0, 12, 0x80, 1]);
    packet
}

/// Looks for printers for `time`.
pub fn search(place: Place, time: Duration, timeouts: Timeouts) -> Result<Vec<Nearby>, String> {
    let failed = |error: std::io::Error| {
        fill(
            &tr("The network could not be searched (%s)."),
            &[&error.kind()],
        )
    };
    let (own, to): (SocketAddr, SocketAddr) = match place {
        Place::Nowhere => return Err(crate::test_mode::refusal("LAN discovery (Creality)")),
        Place::Here(port) => (
            (Ipv4Addr::LOCALHOST, 0).into(),
            (Ipv4Addr::LOCALHOST, port).into(),
        ),
        Place::Network => {
            if crate::test_mode::refuse("LAN discovery (Creality)") {
                return Err(crate::test_mode::refusal("LAN discovery (Creality)"));
            }
            ((Ipv4Addr::UNSPECIFIED, 0).into(), (GROUP, PORT).into())
        }
    };
    let socket = UdpSocket::bind(own).map_err(failed)?;
    (socket.set_read_timeout(Some(Duration::from_millis(50).min(time)))).map_err(failed)?;
    let begun = Instant::now();
    let mut asked = None::<Instant>;
    let mut found: Vec<(IpAddr, String)> = Vec::new();
    let mut buffer = [0; 9000];
    while begun.elapsed() < time {
        // Again each quarter: one that missed the first has another chance.
        if asked.is_none_or(|asked| asked.elapsed() >= time / 4) {
            let sent = socket.send_to(&question(), to);
            if let (Err(error), None) = (sent, asked) {
                return Err(failed(error));
            }
            asked = Some(Instant::now());
        }
        let Ok((length, from)) = socket.recv_from(&mut buffer) else {
            continue;
        };
        let near = match from.ip() {
            IpAddr::V4(ip) => ip.is_private() || ip.is_link_local() || ip.is_loopback(),
            IpAddr::V6(_) => false,
        };
        if near
            && found.len() < MOST
            && found.iter().all(|(ip, _)| *ip != from.ip())
            && let Some(service) = services_in(&buffer[..length]).into_iter().next()
        {
            found.push((from.ip(), service));
        }
    }
    // All at once, so that several take no longer than one.
    let mut out: Vec<Nearby> = std::thread::scope(|scope| {
        let asked: Vec<_> = (found.iter())
            .map(|(ip, service)| scope.spawn(move || look_at(*ip, service, timeouts)))
            .collect();
        (asked.into_iter().filter_map(|one| one.join().ok())).collect()
    });
    out.sort_by(|a, b| (&a.name, &a.address).cmp(&(&b.name, &b.address)));
    Ok(out)
}

/// What a printer that answered is (`apply_info`, `apply_boxes`).
fn look_at(ip: IpAddr, service: &str, timeouts: Timeouts) -> Nearby {
    let short = Duration::from_secs(3);
    let timeouts = Timeouts {
        connect: timeouts.connect.min(short),
        ask: timeouts.ask.min(short),
        ..timeouts
    };
    let connection = Connection {
        print_host: ip.to_string(),
        ..Connection::default()
    };
    let feed = creality::Creality::new(&connection, timeouts).and_then(|host| host.read_feed());
    let feed = feed.unwrap_or_default();
    let model = match creality::model_name(&feed.model) {
        "" => String::new(),
        name => format!("Creality {name}"),
    };
    let name = if model.is_empty() { "Creality" } else { &model };
    let name = match suffix(service) {
        id if id.is_empty() => name.to_owned(),
        id => format!("{name} ({id})"),
    };
    Nearby {
        name,
        address: ip.to_string(),
        model,
        cfs: match feed.boxes {
            0 => String::new(),
            1 => feed.variant,
            count => format!("{count} x {}", feed.variant),
        },
    }
}
