//! The time-lapses a Snapmaker U1 keeps: the second tab of "Camera" on its
//! own page (the reference's bundled resources/web/flutter_web).
//!
//! That page asks `camera.get_timelapse_instance` with `page_index`,
//! `page_rows` and `thumbnail_direct` true, and takes from each of the
//! answer's `instances` the `gcode_name`, `thumbnail_base64`,
//! `video_duration`, `video_file_size`, `unix_timestamp_s` and
//! `video_local_url_suffix`: the film is at `http://<printer>/server<suffix>`.
//! Assumed, as with the live camera (`u1_camera`): that the printer's own
//! websocket takes the call.
//!
//! Deleting and exporting them, which that page has too, is not here.

use std::time::Duration;

use serde_json::{Value, json};

use super::DeviceFile;
use crate::hosts::{Http, rpc::Failure, snapmaker::encode};

/// How long that page waits for the list.
const WITHIN: Duration = Duration::from_secs(15);
/// How many are asked for at a time, and in all.
const ROWS: u64 = 20;
const PAGES: u64 = 10;

pub fn list(http: &Http) -> Result<Vec<DeviceFile>, String> {
    let mut films = Vec::new();
    for page in 1..=PAGES {
        let params = json!({ "page_index": page, "page_rows": ROWS, "thumbnail_direct": true });
        let answer = match http.rpc("camera.get_timelapse_instance", &params, WITHIN) {
            Ok(answer) => answer,
            Err(Failure::NoSuchMethod) => {
                return Err(
                    "This printer's firmware does not offer its time-lapses on the local network."
                        .into(),
                );
            }
            Err(Failure::Error(error)) => return Err(error),
        };
        let Some(some) = answer["instances"].as_array() else {
            if page == 1 && answer["state"] != "success" {
                return Err("The printer did not list its time-lapses.".into());
            }
            break;
        };
        films.extend(some.iter().filter_map(|one| film(http, one)));
        let total = answer["total_count"].as_u64().unwrap_or(0);
        if some.is_empty() || page * ROWS >= total {
            break;
        }
    }
    films.sort_by(|a, b| b.time.unwrap_or(0.0).total_cmp(&a.time.unwrap_or(0.0)));
    Ok(films)
}

/// One of them; none where it names no film on the printer itself.
fn film(http: &Http, one: &Value) -> Option<DeviceFile> {
    let path = repaired(one["video_local_url_suffix"].as_str()?);
    if !path.starts_with('/') || path.contains("..") || path.chars().any(char::is_control) {
        return None;
    }
    let file = path.rsplit('/').next().unwrap_or_default();
    let name = match one["gcode_name"].as_str() {
        Some(name) if !name.is_empty() => name,
        _ => file,
    };
    Some(DeviceFile {
        name: name.to_owned(),
        time: one["unix_timestamp_s"].as_f64().filter(|t| *t > 0.0),
        size: one["video_file_size"].as_u64().filter(|size| *size > 0),
        url: Some(format!(
            "{}server{}",
            http.address.base,
            encode(&path, true)
        )),
        length: one["video_duration"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        picture: picture(one["thumbnail_base64"].as_str().unwrap_or_default()),
        path,
    })
}

/// A path whose UTF-8 bytes were each read as a character, which that page
/// puts right too; any other as it is.
fn repaired(path: &str) -> String {
    let bytes: Option<Vec<u8>> = path.chars().map(|c| u8::try_from(c).ok()).collect();
    bytes
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or_else(|| path.to_owned())
}

/// The picture as data for the page: a JPEG or PNG, by how its base64
/// begins, and nothing but base64.
fn picture(data: &str) -> Option<String> {
    let data = data.rsplit("base64,").next().unwrap_or_default();
    let kind = if data.starts_with("/9j/") {
        "image/jpeg"
    } else if data.starts_with("iVBORw0KGgo") {
        "image/png"
    } else {
        return None;
    };
    let plain = |c: char| c.is_ascii_alphanumeric() || "+/=".contains(c);
    data.chars()
        .all(plain)
        .then(|| format!("data:{kind};base64,{data}"))
}
