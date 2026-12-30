//! Where a phone can reach this computer (HubAddresses.hpp), and what it is
//! called. Nothing here sends anything.

use std::net::{IpAddr, Ipv4Addr, UdpSocket};

use edge_devices::test_mode;

/// One address of one network interface.
#[derive(Clone, Debug)]
struct Interface {
    name: String,
    ip: Ipv4Addr,
}

/// Interfaces that lead to other programs on this computer and not to a
/// phone: containers, virtual machines, tunnels, and Apple's own links
/// (`is_virtual_adapter`).
const INSIDE: [&str; 34] = [
    "docker",
    "br-",
    "veth",
    "virbr",
    "vboxnet",
    "vmnet",
    "lxcbr",
    "lxdbr",
    "cni",
    "flannel",
    "cali",
    "kube",
    "podman",
    "tun",
    "tap",
    "wg",
    "zt",
    "utun",
    "awdl",
    "llw",
    "bridge",
    "gif",
    "stf",
    "anpi",
    "vmenet",
    "ap1",
    "lo",
    "ppp",
    "ipsec",
    "nordlynx",
    "tailscale",
    "vethernet",
    "virtualbox",
    "vmware",
];

/// The addresses to offer, best first: that of the way out of here, then
/// the private ones, then the rest (`candidate_ips`). A tailnet's are left
/// out: reaching the hub from outside is not built yet.
fn choose(interfaces: &[Interface], way_out: Option<Ipv4Addr>) -> Vec<Ipv4Addr> {
    let usable = |i: &&Interface| {
        let name = i.name.to_lowercase();
        !INSIDE.iter().any(|inside| name.starts_with(inside))
            && !(i.ip.is_loopback() || i.ip.is_link_local() || i.ip.is_unspecified())
    };
    let mut found: Vec<Ipv4Addr> = interfaces.iter().filter(usable).map(|i| i.ip).collect();
    found.sort_by_key(|ip| (Some(*ip) != way_out, !ip.is_private()));
    found.dedup();
    found
}

/// The address this computer would send from to the internet. A UDP socket
/// is given a direction and nothing is sent.
fn way_out() -> Option<Ipv4Addr> {
    if test_mode::enabled() {
        return None;
    }
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    // An address kept for documents (RFC 5737).
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if !ip.is_unspecified() && !ip.is_loopback() => Some(ip),
        _ => None,
    }
}

#[cfg(unix)]
fn interfaces() -> Vec<Interface> {
    use nix::{ifaddrs::getifaddrs, net::if_::InterfaceFlags};
    let each = getifaddrs().into_iter().flatten();
    each.filter(|i| i.flags.contains(InterfaceFlags::IFF_UP))
        .filter_map(|i| {
            Some(Interface {
                ip: i.address?.as_sockaddr_in()?.ip(),
                name: i.interface_name,
            })
        })
        .collect()
}

/// Windows' list of adapters is not to be had without `unsafe`: there it is
/// the way out alone.
#[cfg(not(unix))]
fn interfaces() -> Vec<Interface> {
    (way_out().into_iter())
        .map(|ip| Interface {
            name: "network".into(),
            ip,
        })
        .collect()
}

pub fn addresses() -> Vec<Ipv4Addr> {
    choose(&interfaces(), way_out())
}

/// This computer's name, without its domain.
pub fn host_name() -> String {
    #[cfg(unix)]
    let name = nix::unistd::gethostname().map(|name| name.to_string_lossy().into_owned());
    #[cfg(not(unix))]
    let name = std::env::var("COMPUTERNAME");
    let name = crate::pairing::clean(&name.unwrap_or_default());
    match name.split('.').next() {
        Some(first) if !first.is_empty() => first.to_owned(),
        _ => "this computer".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phone_is_offered_addresses_it_can_reach() {
        let there = |name: &str, ip: &str| Interface {
            name: name.into(),
            ip: ip.parse().unwrap(),
        };
        let all = [
            there("lo0", "127.0.0.1"),
            there("docker0", "172.17.0.1"),
            there("utun4", "100.90.1.2"),
            there("en5", "169.254.10.10"),
            there("en1", "10.0.0.5"),
            there("en0", "192.168.1.7"),
            there("en7", "203.0.113.9"),
        ];
        let shown = |out: Option<&str>| {
            choose(&all, out.map(|ip| ip.parse().unwrap()))
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            shown(Some("192.168.1.7")),
            ["192.168.1.7", "10.0.0.5", "203.0.113.9"]
        );
        assert_eq!(shown(None), ["10.0.0.5", "192.168.1.7", "203.0.113.9"]);
        assert_eq!(
            shown(Some("172.17.0.1")),
            ["10.0.0.5", "192.168.1.7", "203.0.113.9"]
        );
    }

    #[test]
    fn this_computer_has_a_name() {
        let name = host_name();
        assert!(!name.is_empty() && !name.contains('.'));
    }
}
