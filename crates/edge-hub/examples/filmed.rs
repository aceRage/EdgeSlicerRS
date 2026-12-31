//! A hub on 127.0.0.1 with printers whose cameras send the H.264 of a
//! file, to look at its pages and to measure it: `filmed <file.h264>
//! <folder> [printers]`. The file is Annex B with the parameter sets before
//! each key picture, 30 pictures a second, e.g. from `ffmpeg -f lavfi -i
//! testsrc2=size=1920x1080:rate=30 -t 10 -bf 0 -g 30 -bsf:v
//! dump_extra=freq=keyframe -f h264`. It ends when its input does.

use std::{
    io::Read,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Instant,
};

use edge_devices::{
    desk::{Desk, Found},
    device::{Caps, Command, Device, Reading},
};
use edge_hub::{
    Config, Hub, Ports, Reach,
    printers::{Listed, Printers},
};
use serde_json::{Value, json};

fn base64(data: &[u8]) -> String {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len() / 3 * 4 + 4);
    for part in data.chunks(3) {
        let all = part.iter().fold(0u32, |all, b| all << 8 | u32::from(*b));
        let all = all << (8 * (3 - part.len()));
        for at in 0..4 {
            out.push(match at <= part.len() {
                true => LETTERS[(all >> (18 - 6 * at) & 63) as usize] as char,
                false => '=',
            });
        }
    }
    out
}

/// The pictures of the file: whether each needs no other, and its base64.
fn pictures(file: &[u8]) -> Vec<(bool, String)> {
    let mut starts: Vec<usize> = (0..file.len().saturating_sub(4))
        .filter(|at| file[*at..at + 3] == [0, 0, 1])
        .collect();
    starts.push(file.len());
    let (mut out, mut held) = (Vec::new(), Vec::new());
    for pair in starts.windows(2) {
        let unit = &file[pair[0]..pair[1]];
        held.push(0);
        held.extend_from_slice(unit);
        match unit[3] & 0x1f {
            // One slice a picture, its first number 0.
            1 => out.push((false, base64(&held))),
            5 => out.push((true, base64(&held))),
            _ => continue,
        }
        held.clear();
    }
    out
}

struct Filming {
    file: Arc<Vec<(bool, String)>>,
    since: Mutex<Instant>,
}

impl Device for Filming {
    fn caps(&self) -> Result<Caps, String> {
        Ok(Caps {
            family: "bambu",
            camera_frames: true,
            ..Caps::default()
        })
    }

    fn read(&self, _: &Caps) -> Result<Reading, String> {
        Ok(Reading::default())
    }

    fn command(&self, _: &Caps, _: &Command) -> Result<(), String> {
        Err("this one only films".into())
    }

    fn camera(&self, action: &str, args: &Value) -> Result<Value, String> {
        let mut since = self.since.lock().unwrap();
        match action {
            "start" => {
                *since = Instant::now();
                Ok(json!({ "kind": "h264", "pace": 100 }))
            }
            "stop" => Ok(json!({})),
            _ => {
                let now = since.elapsed().as_micros() as u64 * 30 / 1_000_000;
                let from = args["after"].as_u64().map_or(0, |after| after + 1);
                let units = (from..now).map(|seq| {
                    let (key, data) = &self.file[seq as usize % self.file.len()];
                    json!({ "seq": seq, "key": key, "time": seq * 33_333, "codec": "avc1.640028", "h264": data })
                });
                Ok(json!({ "units": Value::from_iter(units) }))
            }
        }
    }
}

struct Shown {
    count: usize,
    file: Arc<Vec<(bool, String)>>,
}

impl Printers for Shown {
    fn list(&self) -> Vec<Listed> {
        (1..=self.count)
            .map(|at| Listed {
                id: format!("filmed-{at}"),
                name: format!("Printer {at}"),
                model: "X1 Carbon".into(),
                // Not "bambu": of those only one camera at a time is shown.
                kind: "printhost",
                ip: String::new(),
                at: String::new(),
                serial: String::new(),
            })
            .collect()
    }

    fn found(&self, _: &Desk, id: &str) -> Result<Option<Found>, String> {
        Ok(Some(Found {
            device: Box::new(Filming {
                file: self.file.clone(),
                since: Mutex::new(Instant::now()),
            }),
            key: id.into(),
            name: id.into(),
        }))
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let file = std::fs::read(args.next().expect("an H.264 file")).expect("the file");
    let folder = PathBuf::from(args.next().expect("a folder of its own"));
    let count = args.next().and_then(|n| n.parse().ok()).unwrap_or(1);
    let hub = Hub::open(Config {
        folder,
        version: env!("CARGO_PKG_VERSION").into(),
        ports: Ports::Any,
        reach: Reach::Here,
        announce: false,
        printers: Arc::new(Shown {
            count,
            file: Arc::new(pictures(&file)),
        }),
        control: None,
        tailscale: None,
        push: None,
    })
    .expect("a hub");
    hub.turn(true).expect("its door");
    println!("{}", hub.link().unwrap_or_default());
    println!("port {}", hub.port().unwrap_or_default());
    let _ = std::io::stdin().read_to_end(&mut Vec::new());
}
