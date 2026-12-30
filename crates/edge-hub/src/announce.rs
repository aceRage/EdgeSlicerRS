//! The hub made known on the network, so that the apps find it by itself
//! (section 1 of the reference's docs/hub_lan_discovery.md): the service
//! `_edgeslicer-hub._tcp`, by multicast DNS (RFC 6762, RFC 6763).
//!
//! The C++ hub has the system do it, and does not do it at all on Linux.
//! Here it is a small answerer of the hub's own, the same on every system
//! and with nothing to install on a Raspberry Pi: it says the hub is there
//! when it starts, answers those who ask, and says good-bye. It never asks
//! anything itself. What it tells is who the hub is; never the link.

use std::{
    net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use edge_devices::test_mode;
use socket2::{Domain, Protocol, Socket, Type};

const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
const PORT: u16 = 5353;
pub const SERVICE: &str = "_edgeslicer-hub._tcp.local";
const SERVICES: &str = "_services._dns-sd._udp.local";

const A: u16 = 1;
const PTR: u16 = 12;
const TXT: u16 = 16;
const SRV: u16 = 33;
const ANY: u16 = 255;
/// Seconds a listener keeps a record (RFC 6762, section 10).
const LONG: u32 = 4500;
const SHORT: u32 = 120;

/// What is told.
#[derive(Clone, Debug, PartialEq)]
pub struct Told {
    /// The name shown ("EdgeSlicer on shed").
    pub name: String,
    pub hubid: String,
    pub instance: String,
    pub version: String,
    pub pairing: bool,
    pub port: u16,
}

/// The start of `text` that fits in `most` bytes, whole characters.
fn clip(text: &str, most: usize) -> &str {
    &text[..text.floor_char_boundary(most)]
}

impl Told {
    /// The one label the service goes by. With the hub's id, so that two
    /// hubs of one computer (this one and the C++ one) do not take each
    /// other's name.
    fn label(&self) -> String {
        format!("{} ({})", clip(&self.name, 54), clip(&self.hubid, 4))
    }

    /// A name for this computer that is the hub's own: the computer's
    /// `.local` name is the system's to answer for.
    fn host(&self) -> String {
        format!("edgeslicer-hub-{}.local", self.hubid)
    }

    /// `txt_entries`: who it is, and nothing that lets anybody in.
    fn txt(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for (key, value) in [
            ("id", self.hubid.as_str()),
            ("inst", &self.instance),
            ("name", &self.name),
            ("ver", &self.version),
            ("proto", "1"),
            ("pair", if self.pairing { "1" } else { "0" }),
        ] {
            let one = format!("{key}={}", clip(value, 240));
            out.push(one.len() as u8);
            out.extend_from_slice(one.as_bytes());
        }
        out
    }
}

/// A name's labels, each with its length. The service's label may hold
/// dots, so it comes on its own.
fn put_name(out: &mut Vec<u8>, first: Option<&str>, name: &str) {
    for label in first.into_iter().chain(name.split('.')) {
        out.push(label.len() as u8);
        out.extend_from_slice(label.as_bytes());
    }
    out.push(0);
}

/// One record; `own` for one that is this hub's alone and replaces what a
/// listener kept.
fn put(out: &mut Vec<u8>, name: (Option<&str>, &str), kind: u16, own: bool, ttl: u32, data: &[u8]) {
    put_name(out, name.0, name.1);
    out.extend(kind.to_be_bytes());
    out.extend((1u16 | if own { 0x8000 } else { 0 }).to_be_bytes());
    out.extend(ttl.to_be_bytes());
    out.extend((data.len() as u16).to_be_bytes());
    out.extend_from_slice(data);
}

/// All of the hub's records in one answer. `ttl` 0 is good-bye.
fn records(told: &Told, ips: &[Ipv4Addr], id: u16, gone: bool) -> Vec<u8> {
    let (label, host) = (told.label(), told.host());
    let named = (Some(label.as_str()), SERVICE);
    let time = |ttl: u32| if gone { 0 } else { ttl };
    let mut out = Vec::with_capacity(512);
    out.extend(id.to_be_bytes());
    out.extend(0x8400u16.to_be_bytes());
    let count = if gone { 1 } else { 4 + ips.len() as u16 };
    for n in [0, count, 0, 0] {
        out.extend(u16::to_be_bytes(n));
    }
    let mut whole = Vec::new();
    put_name(&mut whole, Some(&label), SERVICE);
    put(&mut out, (None, SERVICE), PTR, false, time(LONG), &whole);
    if gone {
        return out;
    }
    let mut at = vec![0, 0, 0, 0];
    at.extend(told.port.to_be_bytes());
    put_name(&mut at, None, &host);
    put(&mut out, named, SRV, true, SHORT, &at);
    put(&mut out, named, TXT, true, LONG, &told.txt());
    for ip in ips {
        put(&mut out, (None, &host), A, true, SHORT, &ip.octets());
    }
    let mut service = Vec::new();
    put_name(&mut service, None, SERVICE);
    put(&mut out, (None, SERVICES), PTR, false, LONG, &service);
    out
}

/// A name in a packet, in lower case with its labels joined by dots, and
/// where what follows it starts. A name may point back into the packet.
fn name_at(packet: &[u8], mut at: usize) -> Option<(String, usize)> {
    let mut name = String::new();
    let mut after = None;
    for _ in 0..64 {
        let length = usize::from(*packet.get(at)?);
        match length {
            0 => return Some((name, after.unwrap_or(at + 1))),
            1..=63 => {
                let label = packet.get(at + 1..at + 1 + length)?;
                if !name.is_empty() {
                    name.push('.');
                }
                name.push_str(&String::from_utf8_lossy(label).to_lowercase());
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

/// Whether `packet` asks for something the hub answers for, and whether it
/// wants the answer sent to itself alone.
fn asks(packet: &[u8], told: &Told) -> Option<bool> {
    let word = |at: usize| Some(u16::from_be_bytes([*packet.get(at)?, *packet.get(at + 1)?]));
    // A question, not an answer.
    if word(2)? & 0xf800 != 0 {
        return None;
    }
    let mine = format!("{}.{SERVICE}", told.label()).to_lowercase();
    let host = told.host();
    let mut at = 12;
    let mut asked = None;
    for _ in 0..word(4)?.min(64) {
        let (name, next) = name_at(packet, at)?;
        let (kind, class) = (word(next)?, word(next + 2)?);
        at = next + 4;
        let hit = match name.as_str() {
            SERVICE | SERVICES => matches!(kind, PTR | ANY),
            name if name == mine => matches!(kind, SRV | TXT | ANY),
            name if name == host => matches!(kind, A | ANY),
            _ => false,
        };
        if hit && matches!(class & 0x7fff, 1 | 255) {
            let alone = class & 0x8000 != 0;
            asked = Some(asked.unwrap_or(true) && alone);
        }
    }
    asked
}

/// Where the hub is made known.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    Network,
    /// On this computer alone, for a test: a port the system picks.
    Here,
}

pub struct Announcer {
    told: Arc<Told>,
    network: bool,
    stop: Arc<AtomicBool>,
    socket: Arc<UdpSocket>,
    waits: Option<JoinHandle<()>>,
}

fn open(place: Place) -> std::io::Result<UdpSocket> {
    if place == Place::Network && test_mode::refuse("announcing the Mobile Hub") {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            test_mode::refusal("announcing the Mobile Hub"),
        ));
    }
    if place == Place::Here || edge_devices::MOCKED {
        return UdpSocket::bind((Ipv4Addr::LOCALHOST, 0));
    }
    // The system's own answerer has the port too.
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_reuse_address(true)?;
    #[cfg(unix)]
    socket.set_reuse_port(true)?;
    socket.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, PORT)).into())?;
    socket.set_multicast_ttl_v4(255)?;
    socket.set_multicast_loop_v4(true)?;
    Ok(socket.into())
}

/// Sends `packet` to everybody on each of this computer's networks.
fn to_all(socket: &UdpSocket, ips: &[Ipv4Addr], packet: &[u8]) {
    let shared = socket2::SockRef::from(socket);
    for ip in ips {
        // Joined again and again is an error that says it is joined.
        let _ = socket.join_multicast_v4(&GROUP, ip);
        if shared.set_multicast_if_v4(ip).is_ok() {
            let _ = socket.send_to(packet, SocketAddrV4::new(GROUP, PORT));
        }
    }
}

impl Announcer {
    /// Makes `told` known until it is dropped.
    pub fn start(place: Place, told: Told) -> Result<Self, String> {
        let said = |error: std::io::Error| format!("The hub is not announced: {error}");
        let socket = Arc::new(open(place).map_err(said)?);
        let network = place == Place::Network && !edge_devices::MOCKED;
        let stop = Arc::new(AtomicBool::new(false));
        let told = Arc::new(told);
        let waits = {
            let (stop, socket, told) = (stop.clone(), socket.clone(), told.clone());
            std::thread::Builder::new()
                .name("hub announcer".into())
                .stack_size(128 * 1024)
                .spawn(move || run(&socket, &told, &stop, network))
                .map_err(said)?
        };
        Ok(Self {
            told,
            network,
            stop,
            socket,
            waits: Some(waits),
        })
    }

    #[cfg(test)]
    fn port(&self) -> u16 {
        self.socket.local_addr().unwrap().port()
    }
}

impl Drop for Announcer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if self.network {
            // Good-bye, which comes back here as well and wakes the thread
            // that waits. It is not waited for: were it not to come, that
            // thread ends within the minute, and holds nothing but itself.
            let ips = crate::net::addresses();
            to_all(&self.socket, &ips, &records(&self.told, &ips, 0, true));
        } else if let Ok(at) = self.socket.local_addr() {
            let _ = self.socket.send_to(&[0], at);
            if let Some(waits) = self.waits.take() {
                let _ = waits.join();
            }
        }
    }
}

fn run(socket: &UdpSocket, told: &Told, stop: &AtomicBool, network: bool) {
    let ips_now = || {
        if network {
            crate::net::addresses()
        } else {
            vec![Ipv4Addr::LOCALHOST]
        }
    };
    let mut ips = ips_now();
    let tell = |ips: &[Ipv4Addr]| {
        if network {
            to_all(socket, ips, &records(told, ips, 0, false));
        }
    };
    tell(&ips);
    // Said twice, a second apart (RFC 6762, section 8.3).
    let mut again = Some(Instant::now() + Duration::from_secs(1));
    let mut last = Instant::now();
    let mut packet = [0; 2048];
    loop {
        let wait = again.map_or(Duration::from_secs(60), |at| {
            at.saturating_duration_since(Instant::now())
        });
        let _ = socket.set_read_timeout(Some(wait.max(Duration::from_millis(5))));
        let got = socket.recv_from(&mut packet);
        if stop.load(Ordering::SeqCst) {
            return;
        }
        if again.is_some_and(|at| Instant::now() >= at) {
            again = None;
            tell(&ips);
        }
        let Ok((length, from)) = got else {
            // Quiet for a minute, or a socket in trouble: the addresses may
            // be others by now.
            let now = ips_now();
            if now != ips {
                ips = now;
                again = Some(Instant::now() + Duration::from_secs(1));
                tell(&ips);
            } else if got.is_err_and(|e| {
                !matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                )
            }) {
                std::thread::sleep(Duration::from_secs(1));
            }
            continue;
        };
        if !crate::pairing::is_private(from.ip()) && !from.ip().is_loopback() {
            continue;
        }
        let Some(alone) = asks(&packet[..length], told) else {
            continue;
        };
        if alone || from.port() != PORT || !network {
            let id = u16::from_be_bytes([packet[0], packet[1]]);
            let _ = socket.send_to(&records(told, &ips, id, false), from);
        } else if last.elapsed() >= Duration::from_secs(1) {
            // Everybody hears it, so once a second is enough.
            last = Instant::now();
            tell(&ips);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told() -> Told {
        Told {
            name: "EdgeSlicer on shed.lan".into(),
            hubid: "0123456789abcdef".into(),
            instance: "00112233445566778899aabbccddeeff".into(),
            version: "1.2.3".into(),
            pairing: true,
            port: 4321,
        }
    }

    fn question(names: &[(&str, u16, u16)]) -> Vec<u8> {
        let mut out = vec![0x12, 0x34, 0, 0, 0, names.len() as u8, 0, 0, 0, 0, 0, 0];
        for (name, kind, class) in names {
            put_name(&mut out, None, name);
            out.extend(kind.to_be_bytes());
            out.extend(class.to_be_bytes());
        }
        out
    }

    /// Each record of an answer: its name, kind, time and data.
    fn read(packet: &[u8]) -> Vec<(String, u16, u32, Vec<u8>)> {
        let count = u16::from_be_bytes([packet[6], packet[7]]);
        let mut at = 12;
        let read = (0..count)
            .map(|_| {
                let (name, next) = name_at(packet, at).unwrap();
                let kind = u16::from_be_bytes([packet[next], packet[next + 1]]);
                let ttl = u32::from_be_bytes(packet[next + 4..next + 8].try_into().unwrap());
                let length = usize::from(packet[next + 8]) << 8 | usize::from(packet[next + 9]);
                at = next + 10 + length;
                (name, kind, ttl, packet[next + 10..at].to_vec())
            })
            .collect();
        assert_eq!(at, packet.len());
        read
    }

    #[test]
    fn it_tells_who_the_hub_is_and_where() {
        let packet = records(&told(), &[Ipv4Addr::new(192, 0, 2, 7)], 0, false);
        let all = read(&packet);
        let kinds: Vec<u16> = all.iter().map(|r| r.1).collect();
        assert_eq!(kinds, [PTR, SRV, TXT, A, PTR]);
        let mine = "edgeslicer on shed.lan (0123)._edgeslicer-hub._tcp.local";
        assert_eq!((all[0].0.as_str(), all[1].0.as_str()), (SERVICE, mine));
        assert_eq!(name_at(&all[0].3, 0).unwrap().0, mine);
        assert_eq!(all[1].3[4..6], 4321u16.to_be_bytes());
        assert_eq!(
            name_at(&all[1].3, 6).unwrap().0,
            "edgeslicer-hub-0123456789abcdef.local"
        );
        assert_eq!(all[3].3, [192, 0, 2, 7]);
        let txt = String::from_utf8_lossy(&all[2].3).into_owned();
        for part in [
            "id=0123456789abcdef",
            "inst=00112233445566778899aabbccddeeff",
            "name=EdgeSlicer on shed.lan",
            "ver=1.2.3",
            "proto=1",
            "pair=1",
        ] {
            assert!(txt.contains(part), "{part}");
        }
        let gone = read(&records(&told(), &[], 0, true));
        assert_eq!((gone.len(), gone[0].1, gone[0].2), (1, PTR, 0));
    }

    #[test]
    fn it_answers_for_its_own_names_only() {
        let told = told();
        let asked = |names: &[(&str, u16, u16)]| asks(&question(names), &told);
        assert_eq!(
            asked(&[("_EdgeSlicer-Hub._tcp.local", PTR, 1)]),
            Some(false)
        );
        assert_eq!(asked(&[(SERVICE, PTR, 0x8001)]), Some(true));
        assert_eq!(
            asked(&[(SERVICE, PTR, 0x8001), (SERVICES, PTR, 1)]),
            Some(false)
        );
        assert_eq!(
            asked(&[("edgeslicer-hub-0123456789abcdef.local", A, 1)]),
            Some(false)
        );
        assert_eq!(
            asked(&[("_ipp._tcp.local", PTR, 1), ("shed.local", A, 1)]),
            None
        );
        assert_eq!(asked(&[(SERVICE, A, 1)]), None);
        // An answer is no question; a packet cut anywhere or pointing at
        // itself is passed over.
        let mut answer = question(&[(SERVICE, PTR, 1)]);
        for cut in 0..answer.len() {
            assert_eq!(asks(&answer[..cut], &told), None);
        }
        answer[2] = 0x84;
        assert_eq!(asks(&answer, &told), None);
        let mut round = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0xc0, 12, 0, 12, 0, 1];
        assert_eq!(asks(&round, &told), None);
        round[13] = 0xff;
        assert_eq!(asks(&round, &told), None);
    }

    #[test]
    fn it_answers_on_this_computer_and_stops() {
        let up = Announcer::start(Place::Here, told()).unwrap();
        let phone = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        phone
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let ask = question(&[(SERVICE, PTR, 1)]);
        phone
            .send_to(&ask, (Ipv4Addr::LOCALHOST, up.port()))
            .unwrap();
        let mut packet = [0; 2048];
        let (length, _) = phone.recv_from(&mut packet).unwrap();
        assert_eq!(packet[..2], [0x12, 0x34]);
        assert_eq!(read(&packet[..length]).len(), 5);
        let started = Instant::now();
        drop(up);
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn an_agents_copy_announces_nothing() {
        test_mode::during(|| {
            let said = open(Place::Network).unwrap_err().to_string();
            assert!(said.contains("agent test mode"), "{said}");
        });
    }
}
