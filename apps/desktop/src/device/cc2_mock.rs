//! A Centauri Carbon 2 that is not there: its broker on 127.0.0.1, on a
//! port the system picks, and what it was told. For the tests only.

use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{Arc, Mutex, atomic::Ordering},
    time::Duration,
};

use serde_json::{Value, json};

use crate::{
    hosts::mock,
    snapmaker::mqtt::{self, Packet},
};

pub const SERIAL: &str = "MOCK0001";

/// What it does and what it heard.
pub struct Printer {
    pub code: &'static str,
    /// The registration's "error".
    pub register: &'static str,
    /// The answer to 1002, its "error_code" 0 put in.
    pub status: Value,
    /// "canvas_info" of 2005, or null.
    pub canvas: Value,
    /// "mono_filament_info" of 1061, or null: a firmware without it.
    pub spool: Value,
    /// The "error_code" a command is answered with; none, no answer.
    pub takes: Option<i64>,
    /// Changes to be told, each once.
    pub changes: Vec<Value>,
    pub methods: Vec<i64>,
    /// What came with the last command.
    pub params: Value,
    pub ids: Vec<String>,
    pub beats: usize,
    pub open: usize,
    pub most: usize,
    /// Its firmware has no `/system/info`: 404.
    pub no_info: bool,
    /// What 1042 says of the camera.
    pub video: String,
    /// Breaks the connections there are.
    pub cut: bool,
}

impl Printer {
    /// 2003 and 1055: the slot or the spool holds what it was told.
    fn set(&mut self, method: i64) {
        let told = &self.params;
        let tray = match method {
            2003 => {
                let at = |key: &str| told[key].as_u64().unwrap() as usize;
                &mut self.canvas["canvas_list"][at("canvas_id")]["tray_list"][at("tray_id")]
            }
            1055 => &mut self.spool,
            _ => return,
        };
        for key in [
            "brand",
            "filament_type",
            "filament_name",
            "filament_code",
            "filament_color",
        ] {
            tray[key] = told[key].clone();
        }
        tray["min_nozzle_temp"] = told["filament_min_temp"].clone();
        tray["max_nozzle_temp"] = told["filament_max_temp"].clone();
    }
}

pub struct Mock {
    pub port: u16,
    pub http: mock::Printer,
    pub printer: Arc<Mutex<Printer>>,
}

impl Mock {
    pub fn start(code: &'static str, status: Value) -> Self {
        let printer = Arc::new(Mutex::new(Printer {
            code,
            register: "ok",
            status,
            canvas: Value::Null,
            spool: Value::Null,
            takes: Some(0),
            changes: Vec::new(),
            methods: Vec::new(),
            params: Value::Null,
            ids: Vec::new(),
            beats: 0,
            open: 0,
            most: 0,
            no_info: false,
            video: String::new(),
            cut: false,
        }));
        let seen = printer.clone();
        let http = mock::Printer::start(
            Box::new(move |got: &mock::Got, _: &[mock::Got]| {
                let (code, none) = {
                    let printer = seen.lock().unwrap();
                    (printer.code, printer.no_info)
                };
                if none {
                    return (404, "Not Found".into());
                }
                let answer = if got.url == format!("/system/info?X-Token={code}") {
                    json!({ "error_code": 0, "system_info": { "sn": SERIAL } })
                } else {
                    json!({ "error_code": 1000 })
                };
                (200, answer.to_string())
            }),
            None,
        );
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let shared = printer.clone();
        std::thread::spawn(move || {
            for socket in listener.incoming().flatten() {
                let printer = shared.clone();
                std::thread::spawn(move || {
                    {
                        let mut printer = printer.lock().unwrap();
                        printer.open += 1;
                        printer.most = printer.most.max(printer.open);
                    }
                    serve(socket, &printer);
                    printer.lock().unwrap().open -= 1;
                });
            }
        });
        Self {
            port,
            http,
            printer,
        }
    }

    /// The session's adapters go to it, while the test holds the lock.
    pub fn used(&self) {
        super::cc2::TEST_PORT.store(self.port, Ordering::SeqCst);
    }
}

fn text(body: &[u8], at: &mut usize) -> String {
    let length = usize::from(u16::from_be_bytes([body[*at], body[*at + 1]]));
    let from = *at + 2;
    *at = from + length;
    String::from_utf8(body[from..*at].to_vec()).unwrap()
}

fn serve(mut socket: TcpStream, printer: &Mutex<Printer>) -> Option<()> {
    let tell = |socket: &mut TcpStream, topic: &str, body: &Value| {
        socket.write_all(&mqtt::publish(9, topic, body.to_string().as_bytes()))
    };
    socket
        .set_read_timeout(Some(Duration::from_millis(10)))
        .ok()?;
    let mut bytes = Vec::new();
    let mut some = [0; 4096];
    let mut id = String::new();
    loop {
        match socket.read(&mut some) {
            Ok(0) => return None,
            Ok(read) => bytes.extend(&some[..read]),
            Err(_) => {}
        }
        if std::mem::take(&mut printer.lock().unwrap().cut) {
            return None;
        }
        while let Some((first, body)) = mqtt::whole(&mut bytes).ok()? {
            match first >> 4 {
                1 => {
                    let mut at = 10;
                    id = text(&body, &mut at);
                    let login = (text(&body, &mut at), text(&body, &mut at));
                    let mut printer = printer.lock().unwrap();
                    printer.ids.push(id.clone());
                    let fine = login == ("elegoo".into(), printer.code.into());
                    socket
                        .write_all(&[0x20, 2, 0, if fine { 0 } else { 5 }])
                        .ok()?;
                }
                8 => socket.write_all(&[0x90, 3, body[0], body[1], 1]).ok()?,
                3 => {
                    let Packet::Publish { topic, payload, .. } = mqtt::read(first, &body).ok()?
                    else {
                        return None;
                    };
                    let asked: Value = serde_json::from_slice(&payload).ok()?;
                    let mut printer = printer.lock().unwrap();
                    if topic == format!("elegoo/{SERIAL}/api_register") {
                        let request = asked["request_id"].as_str()?;
                        let answer = json!({ "client_id": id, "error": printer.register });
                        let to = format!("elegoo/{SERIAL}/{request}/register_response");
                        tell(&mut socket, &to, &answer).ok()?;
                        continue;
                    }
                    assert_eq!(topic, format!("elegoo/{SERIAL}/{id}/api_request"));
                    let to = format!("elegoo/{SERIAL}/{id}/api_response");
                    if asked["type"] == "PING" {
                        printer.beats += 1;
                        tell(&mut socket, &to, &json!({ "type": "PONG" })).ok()?;
                        continue;
                    }
                    let method = asked["method"].as_i64()?;
                    printer.methods.push(method);
                    let mut result = match method {
                        1002 => printer.status.clone(),
                        2005 => json!({ "canvas_info": printer.canvas }),
                        1061 => json!({ "mono_filament_info": printer.spool }),
                        1042 => json!({ "url": printer.video }),
                        _ => {
                            printer.params = asked["params"].clone();
                            if printer.takes == Some(0) {
                                printer.set(method);
                            }
                            json!({})
                        }
                    };
                    result["error_code"] = match method {
                        1002 | 2005 => json!(0),
                        1061 if printer.spool.is_null() => json!(1001),
                        1061 => json!(0),
                        _ => match printer.takes {
                            Some(code) => json!(code),
                            None => continue,
                        },
                    };
                    let answer = json!({ "id": asked["id"], "method": method, "result": result });
                    tell(&mut socket, &to, &answer).ok()?;
                }
                14 => return None,
                _ => {}
            }
        }
        let changes = std::mem::take(&mut printer.lock().unwrap().changes);
        for change in changes {
            tell(&mut socket, &format!("elegoo/{SERIAL}/api_status"), &change).ok()?;
        }
    }
}
