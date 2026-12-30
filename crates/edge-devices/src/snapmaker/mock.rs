//! An MQTT broker that is not there: TLS on 127.0.0.1 with certificates
//! made for the test, wanting the account's client certificate, and a
//! printer behind it that answers as a script says. For the tests only;
//! nothing here reaches the network.

use std::{
    collections::HashSet,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use rcgen::{BasicConstraints, CertificateParams, CertifiedIssuer, IsCa, KeyPair};
use rustls::{
    RootCertStore, ServerConfig, ServerConnection, Stream,
    pki_types::{CertificateDer, PrivateKeyDer},
    server::WebPkiClientVerifier,
};
use serde_json::{Value, json};

use super::{
    broker::Trust,
    mqtt::{self, Packet},
};

/// The printer: its serial and the request, and what it answers (`result`
/// or `error` in it); none and it stays silent.
pub type Answers = dyn Fn(&str, &Value) -> Option<Value> + Send + Sync;

/// What the broker is known by.
pub const HOST: &str = "localhost";
/// A serial whose answers the broker lets nobody hear.
pub const FORBIDDEN: &str = "NOT-YOURS";

pub struct Broker {
    pub port: u16,
    /// The authority both certificates are from.
    pub trust: Trust,
    /// The account's certificate and key, PEM.
    pub cert: String,
    pub key: String,
    /// Serials the broker is not open to yet: whoever wants to hear one is
    /// cut off without a word, as Amazon's does.
    pub closed: Arc<Mutex<HashSet<String>>>,
    /// Every request, as it came.
    pub got: Arc<Mutex<Vec<Value>>>,
    pub connections: Arc<AtomicUsize>,
    /// Set: every connection is cut, once.
    cut: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
}

impl Broker {
    /// A broker whose certificate is for `name`.
    pub fn start(name: &str, answers: Arc<Answers>) -> Self {
        let mut authority = CertificateParams::new(Vec::new()).unwrap();
        authority.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let authority =
            CertifiedIssuer::self_signed(authority, KeyPair::generate().unwrap()).unwrap();
        let signed = |name: &str| {
            let key = KeyPair::generate().unwrap();
            let params = CertificateParams::new(vec![name.to_owned()]).unwrap();
            (params.signed_by(&key, &authority).unwrap(), key)
        };
        let root: CertificateDer<'static> = authority.der().clone();
        let mut roots = RootCertStore::empty();
        roots.add(root.clone()).unwrap();
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let clients = WebPkiClientVerifier::builder_with_provider(roots.into(), provider.clone())
            .build()
            .unwrap();
        let (own, own_key) = signed(name);
        let config = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_client_cert_verifier(clients)
            .with_single_cert(
                vec![own.der().clone()],
                PrivateKeyDer::try_from(own_key.serialize_der()).unwrap(),
            )
            .unwrap();
        let config = Arc::new(config);
        let (client, client_key) = signed("account");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let broker = Broker {
            port: listener.local_addr().unwrap().port(),
            trust: Trust(vec![root]),
            cert: client.pem(),
            key: client_key.serialize_pem(),
            closed: Arc::default(),
            got: Arc::default(),
            connections: Arc::default(),
            cut: Arc::default(),
            stop: Arc::default(),
        };
        let (got, connections) = (broker.got.clone(), broker.connections.clone());
        let (cut, stop) = (broker.cut.clone(), broker.stop.clone());
        let closed = broker.closed.clone();
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                let Ok((socket, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(10));
                    continue;
                };
                let one = One {
                    answers: answers.clone(),
                    closed: closed.clone(),
                    got: got.clone(),
                    connections: connections.clone(),
                    cut: cut.clone(),
                    stop: stop.clone(),
                };
                let config = config.clone();
                std::thread::spawn(move || one.serve(socket, config));
            }
        });
        broker
    }

    /// What `/user/device/getMqttCert` answers for it.
    pub fn pass(&self) -> Value {
        json!({
            "endpoint": HOST, "port": self.port, "clientId": "app-42",
            "cert": self.cert, "key": self.key,
            "topics": {
                "subscribe": ["/response", "/status", "/notification"], "publish": ["/request"],
            },
        })
    }

    pub fn cut(&self) {
        self.cut.fetch_add(1, Ordering::Relaxed);
    }

    /// The methods asked, in order.
    pub fn methods(&self) -> Vec<String> {
        (self.got.lock().unwrap().iter())
            .map(|got| got["method"].as_str().unwrap().to_owned())
            .collect()
    }
}

impl Drop for Broker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

struct One {
    answers: Arc<Answers>,
    closed: Arc<Mutex<HashSet<String>>>,
    got: Arc<Mutex<Vec<Value>>>,
    connections: Arc<AtomicUsize>,
    cut: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
}

impl One {
    fn serve(&self, mut socket: TcpStream, config: Arc<ServerConfig>) -> Option<()> {
        socket.set_nonblocking(false).unwrap();
        (socket.set_read_timeout(Some(Duration::from_secs(5)))).unwrap();
        let mut tls = ServerConnection::new(config).unwrap();
        while tls.is_handshaking() {
            tls.complete_io(&mut socket).ok()?;
        }
        (socket.set_read_timeout(Some(Duration::from_millis(20)))).unwrap();
        let cuts = self.cut.load(Ordering::Relaxed);
        let (mut bytes, mut buffer) = (Vec::new(), [0; 4096]);
        while !self.stop.load(Ordering::Relaxed) && self.cut.load(Ordering::Relaxed) == cuts {
            let mut stream = Stream::new(&mut tls, &mut socket);
            match stream.read(&mut buffer) {
                Ok(0) => return None,
                Ok(read) => bytes.extend(&buffer[..read]),
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) => {}
                Err(_) => return None,
            }
            while let Some((first, body)) = mqtt::whole(&mut bytes).ok()? {
                if first >> 4 == 8 {
                    let topic = String::from_utf8_lossy(&body[4..body.len() - 1]);
                    let serial = topic.split('/').next().unwrap();
                    if self.closed.lock().unwrap().contains(serial) {
                        return None;
                    }
                }
                for answer in self.answer(first, &body) {
                    stream.write_all(&answer).ok()?;
                }
                stream.flush().ok()?;
            }
        }
        None
    }

    fn answer(&self, first: u8, body: &[u8]) -> Vec<Vec<u8>> {
        match first >> 4 {
            1 => {
                self.connections.fetch_add(1, Ordering::Relaxed);
                vec![vec![0x20, 2, 0, 0]]
            }
            8 => {
                let topic = String::from_utf8_lossy(&body[4..body.len() - 1]).into_owned();
                let forbidden = topic.starts_with(FORBIDDEN);
                let code = if forbidden { 0x80 } else { 1 };
                vec![vec![0x90, 3, body[0], body[1], code]]
            }
            12 => vec![vec![0xd0, 0]],
            3 => {
                let Ok(Packet::Publish { topic, payload, id }) = mqtt::read(first, body) else {
                    return Vec::new();
                };
                let serial = topic.strip_suffix("/request").unwrap();
                let request: Value = serde_json::from_slice(&payload).unwrap();
                self.got.lock().unwrap().push(request.clone());
                let mut out = vec![mqtt::acknowledge(id.unwrap())];
                if let Some(mut answer) = (self.answers)(serial, &request) {
                    let topic = format!("{serial}/response");
                    // Another program's answer comes first.
                    let other = json!({ "id": 1, "result": "another's" }).to_string();
                    out.push(mqtt::publish(1, &topic, other.as_bytes()));
                    answer["id"] = request["id"].clone();
                    answer["cli_time"] = request["cli_time"].clone();
                    answer["dev_time"] = json!(1000);
                    out.push(mqtt::publish(2, &topic, answer.to_string().as_bytes()));
                }
                out
            }
            _ => Vec::new(),
        }
    }
}
