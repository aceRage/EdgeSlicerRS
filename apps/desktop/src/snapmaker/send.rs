//! Sending a print to a U1 through its account: the file to the storage
//! Snapmaker's service names, then the printer told to take it from there.
//!
//! As Snapmaker's bundled page does it (what it asks, none of its code):
//! - `POST .../user/device/upload/create` with the name, the size's parts
//!   (5 MiB each, for a longer file) and the SHA-256 of the file and of
//!   each part; the answer has an address for each.
//! - The bytes `PUT` there with their SHA-256 and nothing of the account.
//! - `POST .../user/device/upload/completed`, answered with the address the
//!   printer takes the file from; `.../upload/cancel` when it goes wrong.
//! - Firmware 1.3.0 and newer: `server.files.start_cloud_print`, with the
//!   toolhead of each filament and the preferences in it. Older: those as
//!   the G-code a U1 on the local network is told ([`mapping_script`]),
//!   then `server.files.pull`.
//!
//! The printer answers once it has taken the order, and fetches the file
//! then: whether it began to print is seen in Status.

use std::{io::Read, sync::atomic::Ordering, time::Duration};

use serde_json::{Value, json};

use super::service::{CERTIFICATE_OVER, Service, Trouble};
use crate::hosts::{
    Failure, Host, Http, NO_UNLOAD, Progress, Status, Stored, Toolhead, Upload, base64, rpc,
    snapmaker::{Preferences, SnapmakerLan, file_name, identity_mapping, mapping_script},
};

/// A longer file goes in parts of this size.
const PART: usize = 5 * 1024 * 1024;
/// How often a part is tried.
const TRIES: usize = 3;

/// A U1 of the account.
pub struct SnapmakerCloud {
    pub lan: SnapmakerLan,
    pub service: Service,
    pub token: String,
    /// `deviceId`.
    pub id: String,
}

/// The firmware from which a print is started with its options in one call.
const IN_ONE: [u32; 3] = [1, 3, 0];

/// Whether `version` is [`IN_ONE`] or newer; one that cannot be read is
/// not, as the page has it.
fn in_one(version: &str) -> bool {
    let version = version.trim().trim_start_matches(['v', 'V']);
    let (core, before) = match version.split_once(['-', '+']) {
        // `1.3.0-beta` comes before `1.3.0`.
        Some((core, _)) => (core, version[core.len()..].starts_with('-')),
        None => (version, false),
    };
    let parts: Option<Vec<u32>> = core.split('.').map(|part| part.parse().ok()).collect();
    let Some(mut parts) = parts.filter(|parts| parts.len() > 1) else {
        return false;
    };
    parts.resize(IN_ONE.len(), 0);
    if before {
        parts.as_slice() > IN_ONE.as_slice()
    } else {
        parts.as_slice() >= IN_ONE.as_slice()
    }
}

fn sum(bytes: &[u8]) -> String {
    base64(ring::digest::digest(&ring::digest::SHA256, bytes).as_ref())
}

fn said(trouble: Trouble) -> String {
    match trouble {
        Trouble::Ended => crate::api::i18n::tr("Login information expired. Please login again."),
        Trouble::Unreachable => "Snapmaker's service could not be reached.".into(),
        Trouble::Certificate => CERTIFICATE_OVER.into(),
        Trouble::Said(said) => said,
    }
}

/// An address the service gave: https alone (a test's stand-in aside).
fn fit(url: &Value) -> Option<&str> {
    let text = url.as_str()?;
    let url = url::Url::parse(text).ok()?;
    let ok = url.scheme() == "https" || (cfg!(test) && url.host_str() == Some("127.0.0.1"));
    (ok && url.username().is_empty() && url.password().is_none()).then_some(text)
}

/// The last part of the address's path, after its last dot.
fn kind(url: &str) -> String {
    (url::Url::parse(url).ok())
        .and_then(|url| {
            let (_, kind) = url.path().rsplit('/').next()?.rsplit_once('.')?;
            Some(kind.to_owned())
        })
        .filter(|kind| !kind.is_empty())
        .unwrap_or_else(|| "gcode".into())
}

/// Bytes as they go, counted, and stopped when the sending is called off.
struct Going<'a> {
    left: &'a [u8],
    before: usize,
    all: usize,
    progress: &'a Progress,
}

impl Read for Going<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.progress.cancelled() {
            return Err(std::io::Error::other("cancelled"));
        }
        let at_most = buf.len().min(64 * 1024);
        let read = self.left.read(&mut buf[..at_most])?;
        let sent = self.before + self.all - self.left.len();
        self.progress.sent.store(sent as u64, Ordering::Relaxed);
        Ok(read)
    }
}

impl SnapmakerCloud {
    fn ask(&self, what: &str, body: &Value) -> Result<Value, Failure> {
        (self.service.upload(&self.token, what, body))
            .map_err(|trouble| Failure::Error(said(trouble)))
    }

    /// `bytes` to `url`: its `ETag`, without the quotes.
    fn put(
        &self,
        url: &str,
        bytes: &[u8],
        checksum: &str,
        before: usize,
        progress: &Progress,
    ) -> Result<String, Failure> {
        let timeouts = self.lan.http.timeouts;
        let agent = crate::test_mode::agent(
            ureq::Agent::config_builder()
                .http_status_as_error(false)
                .max_redirects(0)
                .user_agent("EdgeSlicerRS")
                .timeout_connect(Some(timeouts.connect))
                .timeout_per_write(Some(timeouts.write))
                .timeout_recv_response(Some(timeouts.answer))
                .timeout_recv_body(Some(timeouts.ask))
                .build(),
        );
        let mut why = String::new();
        for _ in 0..TRIES {
            let mut going = Going {
                left: bytes,
                before,
                all: bytes.len(),
                progress,
            };
            let sent = agent
                .put(url)
                .header("Content-Type", "application/octet-stream")
                .header("Content-Length", &bytes.len().to_string())
                .header("x-amz-checksum-sha256", checksum)
                .send(ureq::SendBody::from_reader(&mut going));
            if progress.cancelled() {
                return Err(Failure::Cancelled);
            }
            // Never the address: whoever has it can write there.
            why = match sent {
                Ok(answer) if answer.status().is_success() => {
                    let tag = (answer.headers().get("etag")).and_then(|tag| tag.to_str().ok());
                    return Ok(tag.unwrap_or_default().replace('"', ""));
                }
                Ok(answer) => {
                    let status = answer.status();
                    let why = format!(
                        "Snapmaker's storage refused the file (HTTP {}).",
                        status.as_u16()
                    );
                    if !status.is_server_error() {
                        return Err(Failure::Error(why));
                    }
                    why
                }
                Err(_) => "The file could not be sent to Snapmaker's storage.".into(),
            };
        }
        Err(Failure::Error(why))
    }

    /// The file to the account's storage: where the printer finds it, and
    /// its checksum.
    fn store(&self, upload: &Upload, progress: &Progress) -> Result<(String, String), Failure> {
        let data = upload.data.as_slice();
        let checksum = sum(data);
        let mut create = json!({
            "fileName": file_name(&upload.name), "checkSum": checksum,
            "contentType": "application/octet-stream", "deviceId": self.id,
        });
        let in_parts = data.len() > PART;
        let sums: Vec<String> = data.chunks(PART).map(sum).collect();
        if in_parts {
            let parts = sums.iter().enumerate();
            create["uploadParts"] = parts
                .map(|(at, sum)| json!({ "partNumber": at + 1, "checkSum": sum }))
                .collect();
        }
        let made = self.ask("create", &create)?;
        let nowhere = || Failure::Error("Snapmaker's service named no place for the file.".into());
        let done = if in_parts {
            let sent = self.parts(data, &sums, &made, progress);
            if sent.is_err() && made["uploadId"].is_string() {
                let _ = self.ask("cancel", &json!({ "uploadId": made["uploadId"] }));
            }
            let mut body = made.clone();
            body["uploadParts"] = sent?;
            for key in ["checkSum", "deviceId", "fileName"] {
                body[key] = create[key].clone();
            }
            if let Some(body) = body.as_object_mut() {
                body.remove("method");
                body.remove("contentType");
            }
            self.ask("completed", &body)?
        } else {
            if made["method"]
                .as_str()
                .is_some_and(|how| !how.eq_ignore_ascii_case("put"))
            {
                return Err(nowhere());
            }
            let url = fit(&made["url"]).ok_or_else(nowhere)?;
            self.put(url, data, &checksum, 0, progress)?;
            self.ask("completed", &create)?
        };
        let place = (fit(&done["url"]).or_else(|| fit(&done["filePath"]))).ok_or_else(nowhere)?;
        Ok((place.to_owned(), checksum))
    }

    /// The parts sent one after the other: the service's list of them with
    /// what the storage answered to each.
    fn parts(
        &self,
        data: &[u8],
        sums: &[String],
        made: &Value,
        progress: &Progress,
    ) -> Result<Value, Failure> {
        let mut parts = Vec::new();
        for (at, (bytes, sum)) in data.chunks(PART).zip(sums).enumerate() {
            let mut part = (made["uploadParts"].as_array().into_iter().flatten())
                .find(|part| part["partNumber"] == at + 1)
                .cloned()
                .unwrap_or_default();
            let Some(url) = fit(&part["url"]) else {
                return Err(Failure::Error(
                    "Snapmaker's service named no place for a part of the file.".into(),
                ));
            };
            let tag = self.put(url, bytes, sum, at * PART, progress)?;
            part["checkSum"] = json!(sum);
            part["etag"] = json!(tag);
            parts.push(part);
        }
        Ok(parts.into())
    }

    /// `method`, which has the printer act: an answer that did not come
    /// leaves open whether it does.
    fn order(&self, method: &str, params: &Value) -> Result<(), String> {
        let within = self.lan.http.timeouts.start;
        let answer = (self.lan.http.rpc(method, params, within)).map_err(|failure| match failure {
            rpc::Failure::NoSuchMethod => {
                "The printer's firmware takes no print through the account.".to_owned()
            }
            rpc::Failure::Error(why) => {
                format!("{why}\nLook at the printer before sending again: it may have taken the file.")
            }
        })?;
        match answer["state"].as_str() {
            None | Some("success") => Ok(()),
            Some(state) => Err(match answer["message"].as_str().filter(|m| !m.is_empty()) {
                Some(why) => format!("the printer refused the file: {why}"),
                None => format!("the printer refused the file ({state})."),
            }),
        }
    }

    fn firmware(&self) -> Result<String, String> {
        let within = self.lan.http.timeouts.ask;
        match (self.lan.http).rpc("machine.system_info", &json!({}), within) {
            Ok(info) => Ok(info["system_info"]["product_info"]["firmware_version"]
                .as_str()
                .unwrap_or_default()
                .to_owned()),
            Err(rpc::Failure::NoSuchMethod) => Ok(String::new()),
            Err(rpc::Failure::Error(why)) => Err(why),
        }
    }
}

impl Host for SnapmakerCloud {
    fn test(&self) -> Result<(), String> {
        self.lan.state().map(|_| ())
    }

    fn test_ok(&self) -> String {
        self.lan.test_ok()
    }

    fn test_failed(&self, reason: &str) -> String {
        reason.to_owned()
    }

    /// Newer firmware takes no G-code with a start, and what stands for
    /// it there is not known.
    fn unloads(&self) -> Result<bool, String> {
        Ok(!in_one(&self.firmware()?))
    }

    fn upload(&self, upload: &Upload, progress: &Progress) -> Result<(), Failure> {
        let size = upload.data.len();
        progress.total.store(size as u64, Ordering::Relaxed);
        if size == 0 {
            return Err(Failure::Error("The file is empty.".into()));
        }
        // All that can be refused is, before anything is sent.
        if upload.start {
            self.lan.idle()?;
        }
        let in_one = in_one(&self.firmware()?);
        let options = &upload.options;
        if upload.start && options.unload_at_end && in_one {
            return Err(Failure::Error(NO_UNLOAD.into()));
        }
        let (url, checksum) = self.store(upload, progress)?;
        if progress.cancelled() {
            return Err(Failure::Cancelled);
        }
        let mut order = json!({
            "type": kind(&url), "url": url, "auto_start": upload.start,
            "checksum": checksum, "size": size,
        });
        if upload.start {
            progress.set_stage("Starting the print");
            // Checked again just before the start: the file took a while.
            self.lan.idle()?;
            let mapping = if options.mapping.is_empty() {
                identity_mapping(&options.filaments, 0)
            } else {
                options.mapping.clone()
            };
            let preferences = Preferences {
                bed_level: options.bed_level,
                flow_calibrate: options.flow_calibrate,
                time_lapse: options.time_lapse,
            };
            if in_one {
                let map: Vec<Value> = (mapping.iter().enumerate())
                    .filter(|(_, toolhead)| **toolhead >= 0)
                    .map(|(filament, toolhead)| json!([filament, toolhead]))
                    .collect();
                order["options"] = json!({
                    "map_table": map,
                    "bed_level": u8::from(preferences.bed_level),
                    "flow_calibrate": u8::from(preferences.flow_calibrate),
                    "time_lapse_camera": u8::from(preferences.time_lapse),
                });
            } else {
                let script = mapping_script(&mapping, preferences, options.unload_at_end);
                if !script.is_empty() {
                    let params = json!({ "script": script });
                    (self.lan.http)
                        .rpc("printer.gcode.script", &params, Duration::from_secs(60))
                        .map_err(|failure| match failure {
                            rpc::Failure::Error(why) => {
                                format!("the printer refused the toolhead mapping: {why}")
                            }
                            rpc::Failure::NoSuchMethod => {
                                "the printer refused the toolhead mapping".into()
                            }
                        })?;
                }
            }
        }
        if progress.cancelled() {
            return Err(Failure::Cancelled);
        }
        self.order(
            if in_one {
                "server.files.start_cloud_print"
            } else {
                "server.files.pull"
            },
            &order,
        )?;
        progress.arrived.store(true, Ordering::Relaxed);
        Ok(())
    }

    fn uploaded(&self) -> (String, Option<String>) {
        (
            "The printer fetches the file from Snapmaker's service.".into(),
            None,
        )
    }

    fn started(&self) -> String {
        "The printer fetches the file from Snapmaker's service and starts the print.".into()
    }

    fn toolheads(&self) -> Option<Result<Vec<Toolhead>, String>> {
        self.lan.toolheads()
    }

    fn nozzles(&self) -> Option<Result<Vec<(f64, String)>, String>> {
        self.lan.nozzles()
    }

    fn status(&self) -> Option<Result<Status, String>> {
        self.lan.status()
    }

    fn files(&self) -> Option<Result<Vec<Stored>, String>> {
        self.lan.files()
    }

    fn thumbnail(&self, path: &str) -> Option<Result<Vec<u8>, String>> {
        self.lan.thumbnail(path)
    }

    fn delete(&self, name: &str) -> Result<(), String> {
        self.lan.delete(name)
    }

    fn print(&self, name: &str) -> Result<(), String> {
        self.lan.print(name)
    }
}

/// The printer's own side over `http`.
pub fn lan(http: Http) -> SnapmakerLan {
    SnapmakerLan { http }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_firmware_says_how_a_print_is_started() {
        for version in ["1.3.0", "1.3", "v1.4.2", "2.0.0", "1.4.0-beta.2", "1.10.0"] {
            assert!(in_one(version), "{version}");
        }
        for version in ["", "1.2.9", "1.3.0-beta", "0.9.0", "1", "new", "1.x"] {
            assert!(!in_one(version), "{version}");
        }
    }

    #[test]
    fn a_checksum_and_a_kind() {
        // SHA-256 of "abc", FIPS 180-2.
        assert_eq!(sum(b"abc"), "ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0=");
        assert_eq!(kind("https://a.example.com/x/part.gcode?sign=a.b"), "gcode");
        assert_eq!(kind("https://a.example.com/x/part.3mf"), "3mf");
        assert_eq!(kind("https://a.example.com/x.y/part"), "gcode");
        for bad in [
            "http://a.example.com/x",
            "ftp://a",
            "",
            "https://u:p@a.example.com/",
        ] {
            assert_eq!(fit(&json!(bad)), None, "{bad}");
        }
    }
}
