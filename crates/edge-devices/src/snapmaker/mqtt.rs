//! As much of MQTT 3.1.1 as a cloud U1 needs, over TLS: connect, subscribe,
//! publish at QoS 1, keep alive. Threads and blocking sockets, as the rest
//! of the app's talking to printers.
//!
//! Written here because the crate there is for it (rumqttc 0.25) brings a
//! second verifier of certificates (rustls-webpki 0.102 beside rustls' own)
//! and the archived rustls-pemfile; and it sends again by itself, after a
//! connection broke, what the person was told had failed. TLS is rustls with
//! ring, the ones ureq uses.

use std::{
    io::{self, Read, Write},
    net::{Shutdown, TcpStream, ToSocketAddrs},
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use rustls::{ClientConfig, ClientConnection, pki_types::ServerName};

/// The largest packet taken.
const LARGEST: usize = 4 << 20;
/// A write the socket does not take within this breaks the connection.
const WRITE: Duration = Duration::from_secs(5);

/// Why a connection could not be made, or broke.
#[derive(Debug)]
pub enum Broken {
    /// The TLS handshake: a certificate not trusted, or the client's
    /// refused.
    Tls,
    Io(io::Error),
}

impl From<io::Error> for Broken {
    fn from(error: io::Error) -> Self {
        // rustls' own errors come wrapped in the socket's.
        if error
            .get_ref()
            .is_some_and(|inner| inner.is::<rustls::Error>())
        {
            Broken::Tls
        } else {
            Broken::Io(error)
        }
    }
}

/// A packet, as far as it is of use here.
#[derive(Debug, PartialEq)]
pub enum Packet {
    /// The return code: 0 is a yes.
    ConnAck(u8),
    /// Whether the subscription of that number was taken.
    SubAck(u16, bool),
    Publish {
        topic: String,
        payload: Vec<u8>,
        /// To be acknowledged, at QoS 1.
        id: Option<u16>,
    },
    Other(u8),
}

fn text(out: &mut Vec<u8>, text: &str) {
    out.extend((text.len() as u16).to_be_bytes());
    out.extend(text.as_bytes());
}

fn packet(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![kind];
    let mut length = body.len();
    loop {
        let low = (length % 128) as u8;
        length /= 128;
        out.push(if length > 0 { low | 0x80 } else { low });
        if length == 0 {
            break;
        }
    }
    out.extend(body);
    out
}

/// A clean session: nothing asked before is still to be answered.
pub fn connect(client_id: &str, keep_alive: Duration) -> Vec<u8> {
    connect_as(client_id, keep_alive, None)
}

/// The same with a user and a password, for a broker that wants them (a
/// Centauri Carbon 2's own).
pub fn connect_as(client_id: &str, keep_alive: Duration, login: Option<(&str, &str)>) -> Vec<u8> {
    let mut body = Vec::new();
    text(&mut body, "MQTT");
    body.extend([4, if login.is_some() { 0b1100_0010 } else { 0b10 }]);
    body.extend((keep_alive.as_secs() as u16).to_be_bytes());
    text(&mut body, client_id);
    if let Some((user, password)) = login {
        text(&mut body, user);
        text(&mut body, password);
    }
    packet(0x10, &body)
}

pub fn subscribe(id: u16, topic: &str) -> Vec<u8> {
    let mut body = id.to_be_bytes().to_vec();
    text(&mut body, topic);
    body.push(1);
    packet(0x82, &body)
}

pub fn publish(id: u16, topic: &str, payload: &[u8]) -> Vec<u8> {
    let mut body = Vec::new();
    text(&mut body, topic);
    body.extend(id.to_be_bytes());
    body.extend(payload);
    packet(0x32, &body)
}

pub fn acknowledge(id: u16) -> Vec<u8> {
    packet(0x40, &id.to_be_bytes())
}

pub const PING: [u8; 2] = [0xc0, 0];
pub const DISCONNECT: [u8; 2] = [0xe0, 0];

/// The first packet of `bytes`, taken out: its first byte and its body.
/// None while it is not whole.
pub fn whole(bytes: &mut Vec<u8>) -> io::Result<Option<(u8, Vec<u8>)>> {
    let bad = |what| Err(io::Error::new(io::ErrorKind::InvalidData, what));
    let mut length = 0;
    for at in 0..4 {
        let Some(byte) = bytes.get(1 + at) else {
            return Ok(None);
        };
        length |= usize::from(byte & 0x7f) << (7 * at);
        if byte & 0x80 == 0 {
            if length > LARGEST {
                return bad("too long a packet");
            }
            let from = 2 + at;
            if bytes.len() < from + length {
                return Ok(None);
            }
            let first = bytes[0];
            let body = bytes[from..from + length].to_vec();
            bytes.drain(..from + length);
            return Ok(Some((first, body)));
        }
    }
    bad("no length")
}

/// What a packet says. One too short for its kind breaks the connection.
pub fn read(first: u8, body: &[u8]) -> io::Result<Packet> {
    let number = |at: usize| {
        (body.get(at..at + 2))
            .map(|two| u16::from_be_bytes([two[0], two[1]]))
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "too short a packet"))
    };
    Ok(match first >> 4 {
        2 => Packet::ConnAck((number(0)? & 0xff) as u8),
        9 => Packet::SubAck(
            number(0)?,
            body.len() > 2 && body[2..].iter().all(|code| *code <= 2),
        ),
        3 => {
            let end = 2 + usize::from(number(0)?);
            let topic = (body.get(2..end))
                .and_then(|topic| std::str::from_utf8(topic).ok())
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "no topic"))?;
            let id = if first & 0b110 == 0 {
                None
            } else {
                Some(number(end)?)
            };
            let from = if id.is_some() { end + 2 } else { end };
            Packet::Publish {
                topic: topic.to_owned(),
                payload: body[from..].to_vec(),
                id,
            }
        }
        kind => Packet::Other(kind),
    })
}

/// A TLS connection written to from any thread and read by one.
pub struct Wire {
    tls: Mutex<ClientConnection>,
    socket: TcpStream,
}

impl Wire {
    /// Connected and shaken hands by `until`, the certificate checked
    /// against `config`'s and against `host`.
    pub fn open(
        host: &str,
        port: u16,
        config: Arc<ClientConfig>,
        until: Instant,
    ) -> Result<Wire, Broken> {
        let left = || {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                Err(io::Error::from(io::ErrorKind::TimedOut))
            } else {
                Ok(left)
            }
        };
        let name = ServerName::try_from(host.to_owned())
            .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        let mut last = io::Error::from(io::ErrorKind::NotFound);
        let mut reached = None;
        crate::test_mode::reach(host, "the Snapmaker account's broker")?;
        for at in (host, port).to_socket_addrs()? {
            match TcpStream::connect_timeout(&at, left()?) {
                Ok(socket) => {
                    reached = Some(socket);
                    break;
                }
                Err(error) => last = error,
            }
        }
        let mut socket = reached.ok_or(last)?;
        socket.set_nodelay(true)?;
        socket.set_write_timeout(Some(WRITE))?;
        let mut tls = ClientConnection::new(config, name).map_err(|_| Broken::Tls)?;
        tls.set_buffer_limit(None);
        while tls.is_handshaking() {
            socket.set_read_timeout(Some(left()?))?;
            tls.complete_io(&mut socket)?;
        }
        Ok(Wire {
            tls: Mutex::new(tls),
            socket,
        })
    }

    pub fn send(&self, packet: &[u8]) -> io::Result<()> {
        let mut tls = self.tls.lock().unwrap_or_else(PoisonError::into_inner);
        tls.writer().write_all(packet)?;
        while tls.wants_write() {
            tls.write_tls(&mut &self.socket)?;
        }
        Ok(())
    }

    /// What came within `within`, put after `plain`; false when nothing
    /// did. The socket is waited on without holding the writers up.
    pub fn receive(&self, plain: &mut Vec<u8>, within: Duration) -> Result<bool, Broken> {
        self.socket.set_read_timeout(Some(within))?;
        let mut sealed = [0; 16 * 1024];
        let read = match (&self.socket).read(&mut sealed) {
            Ok(0) => return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into()),
            Ok(read) => read,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) =>
            {
                return Ok(false);
            }
            Err(error) => return Err(error.into()),
        };
        let mut sealed = &sealed[..read];
        let mut tls = self.tls.lock().unwrap_or_else(PoisonError::into_inner);
        while !sealed.is_empty() {
            tls.read_tls(&mut sealed)?;
            let state = tls.process_new_packets().map_err(|_| Broken::Tls)?;
            let from = plain.len();
            plain.resize(from + state.plaintext_bytes_to_read(), 0);
            tls.reader().read_exact(&mut plain[from..])?;
            while tls.wants_write() {
                tls.write_tls(&mut &self.socket)?;
            }
        }
        Ok(true)
    }

    /// Ends it, for whoever reads as well.
    pub fn close(&self) {
        let _ = self.send(&DISCONNECT);
        let _ = self.socket.shutdown(Shutdown::Both);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_are_written_as_the_standard_has_them() {
        assert_eq!(
            connect("ab", Duration::from_secs(30)),
            [
                0x10, 14, 0, 4, b'M', b'Q', b'T', b'T', 4, 2, 0, 30, 0, 2, b'a', b'b'
            ]
        );
        assert_eq!(
            connect_as("a", Duration::from_secs(30), Some(("u", "pw"))),
            [
                0x10, 20, 0, 4, b'M', b'Q', b'T', b'T', 4, 0xc2, 0, 30, 0, 1, b'a', 0, 1, b'u', 0,
                2, b'p', b'w'
            ]
        );
        assert_eq!(subscribe(258, "t"), [0x82, 6, 1, 2, 0, 1, b't', 1]);
        let long = publish(7, "t", &[9; 200]);
        assert_eq!(long[..8], [0x32, 0xcd, 1, 0, 1, b't', 0, 7]);
        let mut bytes = [long.clone(), acknowledge(7)].concat();
        let (first, body) = whole(&mut bytes).unwrap().unwrap();
        assert_eq!(
            read(first, &body).unwrap(),
            Packet::Publish {
                topic: "t".into(),
                payload: vec![9; 200],
                id: Some(7)
            }
        );
        assert_eq!(whole(&mut bytes).unwrap(), Some((0x40, vec![0, 7])));
        assert_eq!(whole(&mut bytes).unwrap(), None);
    }

    #[test]
    fn a_part_waits_and_nonsense_breaks() {
        let all = publish(7, "topic", b"payload");
        for part in 0..all.len() {
            assert_eq!(whole(&mut all[..part].to_vec()).unwrap(), None);
        }
        assert!(whole(&mut vec![0x30, 0xff, 0xff, 0xff, 0xff, 1]).is_err());
        assert!(whole(&mut vec![0x30, 0xff, 0xff, 0xff, 0x7f]).is_err());
        assert!(read(0x30, &[0, 9, b'x']).is_err());
        assert!(read(0x32, &[0, 1, b'x']).is_err());
        assert_eq!(read(0x90, &[0, 3, 0x80]).unwrap(), Packet::SubAck(3, false));
        assert_eq!(read(0x90, &[0, 3, 1]).unwrap(), Packet::SubAck(3, true));
        assert_eq!(read(0x20, &[0, 5]).unwrap(), Packet::ConnAck(5));
    }
}
