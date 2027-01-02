//! The page over HTTP, for a browser on this machine: for working on the
//! page, and for checking it where no window can be opened.
//!
//! The calls read and write files, so they are kept to this machine and
//! to the page served here: the server listens on the loopback address
//! only, answers only when addressed by it, and every call must carry a
//! token that only the served page is given. Another site open in the
//! same browser can do none of that.

use std::{
    hash::{BuildHasher, Hasher},
    io::Read,
    sync::Arc,
};

use serde_json::{Value, json};
use tiny_http::{Header, Method, Request, Response, Server};

use crate::{
    api::Session,
    mcp::{Mcp, page::Served},
};

const PAGE: &str = include_str!("../ui/index.html");
const SCRIPT: &str = include_str!("../ui/app.js");
const STYLE: &str = include_str!("../ui/style.css");
const PRINTERS_SCRIPT: &str = include_str!("../ui/printers.js");
const PRINTERS_STYLE: &str = include_str!("../ui/printers.css");
const SETTINGS_SCRIPT: &str = include_str!("../ui/settings.js");
const SETTINGS_STYLE: &str = include_str!("../ui/settings.css");
/// The 3D views' scripts, under `ui/gl`.
const GL: [(&str, &str); 14] = [
    ("math.js", include_str!("../ui/gl/math.js")),
    ("colour-sets.js", include_str!("../ui/gl/colour-sets.js")),
    ("camera.js", include_str!("../ui/gl/camera.js")),
    ("shaders.js", include_str!("../ui/gl/shaders.js")),
    ("renderer.js", include_str!("../ui/gl/renderer.js")),
    ("scene.js", include_str!("../ui/gl/scene.js")),
    ("toolpath.js", include_str!("../ui/gl/toolpath.js")),
    ("masses.js", include_str!("../ui/gl/masses.js")),
    ("touching.js", include_str!("../ui/gl/touching.js")),
    ("controls.js", include_str!("../ui/gl/controls.js")),
    ("gcode.js", include_str!("../ui/gl/gcode.js")),
    ("still.js", include_str!("../ui/gl/still.js")),
    ("stage.js", include_str!("../ui/gl/stage.js")),
    ("gl.css", include_str!("../ui/gl/gl.css")),
];
/// The files of the tools that change what stands on the plates (the
/// painting tools among them), the list of filaments, and the settings
/// of an object, a part or a height range.
const EDIT: [(&str, &str); 73] = [
    ("filaments.js", include_str!("../ui/filaments.js")),
    ("mixed.js", include_str!("../ui/mixed.js")),
    ("image-fill.js", include_str!("../ui/image-fill.js")),
    ("bake.js", include_str!("../ui/bake.js")),
    ("older.js", include_str!("../ui/older.js")),
    ("matching.js", include_str!("../ui/matching.js")),
    ("spoolman.js", include_str!("../ui/spoolman.js")),
    ("spoolman.css", include_str!("../ui/spoolman.css")),
    ("file-colours.js", include_str!("../ui/file-colours.js")),
    ("compare.css", include_str!("../ui/compare.css")),
    ("compare.js", include_str!("../ui/compare.js")),
    ("costs.js", include_str!("../ui/costs.js")),
    ("costs-window.js", include_str!("../ui/costs-window.js")),
    ("costs.css", include_str!("../ui/costs.css")),
    ("objsettings.js", include_str!("../ui/objsettings.js")),
    ("panels.js", include_str!("../ui/panels.js")),
    ("paint.js", include_str!("../ui/paint.js")),
    ("airfill.js", include_str!("../ui/airfill.js")),
    ("projector.js", include_str!("../ui/projector.js")),
    ("unwrap.js", include_str!("../ui/unwrap.js")),
    ("texture.js", include_str!("../ui/texture.js")),
    ("cut.js", include_str!("../ui/cut.js")),
    ("connectors.js", include_str!("../ui/connectors.js")),
    ("curved.js", include_str!("../ui/curved.js")),
    ("drawn.js", include_str!("../ui/drawn.js")),
    ("joints.js", include_str!("../ui/joints.js")),
    ("boolean.js", include_str!("../ui/boolean.js")),
    ("text.js", include_str!("../ui/text.js")),
    ("svg.js", include_str!("../ui/svg.js")),
    ("measure.js", include_str!("../ui/measure.js")),
    ("shaping.js", include_str!("../ui/shaping.js")),
    ("sculpting.js", include_str!("../ui/sculpting.js")),
    ("ears.js", include_str!("../ui/ears.js")),
    ("float-window.js", include_str!("../ui/float-window.js")),
    ("page-rail.js", include_str!("../ui/page-rail.js")),
    ("side-columns.js", include_str!("../ui/side-columns.js")),
    ("split-to-fit.js", include_str!("../ui/split-to-fit.js")),
    ("own-towers.js", include_str!("../ui/own-towers.js")),
    ("plate-towers.js", include_str!("../ui/plate-towers.js")),
    ("arrangement.js", include_str!("../ui/arrangement.js")),
    ("clearances.js", include_str!("../ui/clearances.js")),
    ("align.js", include_str!("../ui/align.js")),
    ("snap.js", include_str!("../ui/snap.js")),
    ("face-under.js", include_str!("../ui/face-under.js")),
    ("shapes.js", include_str!("../ui/shapes.js")),
    ("custom-models.js", include_str!("../ui/custom-models.js")),
    ("home.js", include_str!("../ui/home.js")),
    ("home.css", include_str!("../ui/home.css")),
    ("library.js", include_str!("../ui/library.js")),
    ("library.css", include_str!("../ui/library.css")),
    ("history.js", include_str!("../ui/history.js")),
    ("history.css", include_str!("../ui/history.css")),
    ("facts.js", include_str!("../ui/facts.js")),
    ("zip.js", include_str!("../ui/zip.js")),
    ("svg-made.js", include_str!("../ui/svg-made.js")),
    ("image-object.js", include_str!("../ui/image-object.js")),
    ("image-trace.js", include_str!("../ui/image-trace.js")),
    ("step.js", include_str!("../ui/step.js")),
    ("laying-out.js", include_str!("../ui/laying-out.js")),
    ("flow-curves.js", include_str!("../ui/flow-curves.js")),
    ("nozzle-table.js", include_str!("../ui/nozzle-table.js")),
    ("gcode-box.js", include_str!("../ui/gcode-box.js")),
    ("support-sets.js", include_str!("../ui/support-sets.js")),
    ("object-table.js", include_str!("../ui/object-table.js")),
    ("color-pattern.js", include_str!("../ui/color-pattern.js")),
    ("support-groups.js", include_str!("../ui/support-groups.js")),
    ("meshtools.js", include_str!("../ui/meshtools.js")),
    ("paint.css", include_str!("../ui/paint.css")),
    ("vlh.js", include_str!("../ui/vlh.js")),
    ("scene-edit.js", include_str!("../ui/scene-edit.js")),
    ("plates.js", include_str!("../ui/plates.js")),
    ("objects.js", include_str!("../ui/objects.js")),
    ("edit.css", include_str!("../ui/edit.css")),
];
/// Saving a project, and what is asked before a project or the window
/// closes.
const SAVE_SCRIPT: &str = include_str!("../ui/save.js");
/// Sending to printers, and the printer's page in Device.
const HOSTS: [(&str, &str); 16] = [
    ("hosts.js", include_str!("../ui/hosts.js")),
    ("hosts.css", include_str!("../ui/hosts.css")),
    // A Bambu Lab printer over LAN, through the UltraNet bridge.
    ("bambu.js", include_str!("../ui/bambu.js")),
    ("bambu-store.js", include_str!("../ui/bambu-store.js")),
    ("bambu.css", include_str!("../ui/bambu.css")),
    // The Snapmaker account.
    ("snapmaker.js", include_str!("../ui/snapmaker.js")),
    ("device.js", include_str!("../ui/device.js")),
    ("device.css", include_str!("../ui/device.css")),
    ("device-video.js", include_str!("../ui/device-video.js")),
    ("device-u1.js", include_str!("../ui/device-u1.js")),
    (
        "device-multiace.js",
        include_str!("../ui/device-multiace.js"),
    ),
    ("multiace-print.js", include_str!("../ui/multiace-print.js")),
    ("device-u1.css", include_str!("../ui/device-u1.css")),
    // Every printer at a glance (all_printers.rs).
    ("all-printers.js", include_str!("../ui/all-printers.js")),
    ("host-list.js", include_str!("../ui/host-list.js")),
    ("all-printers.css", include_str!("../ui/all-printers.css")),
];
/// A person's own presets: the lists' cog menus and their dialogs; setting
/// up printers and filaments.
const PRESETS: [(&str, &str); 4] = [
    ("presets.js", include_str!("../ui/presets.js")),
    ("presets.css", include_str!("../ui/presets.css")),
    ("setup.js", include_str!("../ui/setup.js")),
    ("setup.css", include_str!("../ui/setup.css")),
];
/// The menu bar: what its entries do and its keys, and the bar itself in
/// a browser.
const MENU: [(&str, &str); 9] = [
    ("menu.js", include_str!("../ui/menu.js")),
    ("mobile-hub.js", include_str!("../ui/mobile-hub.js")),
    // The Calibration menu's dialogs (calib.rs).
    ("calib.js", include_str!("../ui/calib.js")),
    ("max-flow.js", include_str!("../ui/max-flow.js")),
    ("calib-result.js", include_str!("../ui/calib-result.js")),
    ("calib.css", include_str!("../ui/calib.css")),
    // Preferences (prefs.rs).
    ("prefs.js", include_str!("../ui/prefs.js")),
    ("auto-slice.js", include_str!("../ui/auto-slice.js")),
    ("menu.css", include_str!("../ui/menu.css")),
];
/// The page's words: the table of the language chosen, and then the
/// page's other scripts (`i18n.js` loads them).
const WORDS: [(&str, &str); 1] = [("i18n.js", include_str!("../ui/i18n.js"))];
/// A file of the page. A debug build reads it from the source folder each
/// time, so a change to the page shows on reload; any other build serves
/// what it was built with.
fn asset(name: &str, built_in: &'static str) -> String {
    if cfg!(debug_assertions) {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("ui")
            .join(name);
        if let Ok(text) = std::fs::read_to_string(path) {
            return text;
        }
    }
    built_in.to_owned()
}

/// More than any call sends; a longer body is refused unread. The
/// longest is "Export plate sliced file"'s, with five pictures of each
/// plate as PNG files (512 × 512): a few hundred kilobytes a plate.
const LONGEST_CALL: u64 = 64 * 1024 * 1024;

/// Unguessable from outside: the standard library seeds each hasher from
/// the operating system.
fn token() -> String {
    let word = || {
        std::collections::hash_map::RandomState::new()
            .build_hasher()
            .finish()
    };
    format!("{:016x}{:016x}", word(), word())
}

fn respond(request: Request, status: u16, kind: &str, body: String) {
    respond_bytes(request, status, kind, body.into_bytes());
}

fn respond_bytes(request: Request, status: u16, kind: &str, body: Vec<u8>) {
    let header = Header::from_bytes("Content-Type", kind).expect("a plain header");
    let _ = request.respond(
        Response::from_data(body)
            .with_status_code(status)
            .with_header(header),
    );
}

/// The arguments of a call, from the body of its request; else what to
/// answer instead.
fn arguments(request: &mut Request, token: &str) -> Result<Value, (u16, &'static str)> {
    if header(request, "X-Edge-Token") != Some(token) {
        return Err((403, "this call is not from the page"));
    }
    let mut body = String::new();
    let read = request
        .as_reader()
        .take(LONGEST_CALL + 1)
        .read_to_string(&mut body);
    if read.is_err() || body.len() as u64 > LONGEST_CALL {
        return Err((400, "the call could not be read"));
    }
    serde_json::from_str(&body).map_err(|_| (400, "the call is not JSON"))
}

fn header<'a>(request: &'a Request, name: &'static str) -> Option<&'a str> {
    request
        .headers()
        .iter()
        .find(|header| header.field.equiv(name))
        .map(|header| header.value.as_str())
}

fn handle(
    mut request: Request,
    session: &Arc<Session>,
    token: &str,
    port: u16,
    agent: Option<&Served>,
) {
    let host = header(&request, "Host").unwrap_or_default();
    if host != format!("127.0.0.1:{port}") && host != format!("localhost:{port}") {
        return respond(
            request,
            403,
            "text/plain",
            "not served under that name".into(),
        );
    }
    let url = request.url().to_owned();
    match (request.method(), url.as_str()) {
        (Method::Get, "/") => {
            // The page's own policy: everything from here, nothing from the
            // network, but the printers' own pages in a frame, each named
            // (the connections in force when the page is loaded; the page
            // loads itself again for a new one, hosts.js `framable`).
            let frames = session.frame_origins();
            let page = asset("index.html", PAGE)
                .replace("__EDGE_TOKEN__", token)
                .replace("__EDGE_FRAMES__", &frames.join(" "));
            // How the tools of an agent's copy reach the page, before the
            // page's own scripts.
            let page = match agent {
                Some(_) => page.replacen(
                    "<title>",
                    "<script src=\"/agent.js\" data-served></script>\n<title>",
                    1,
                ),
                None => page,
            };
            let frame_src = if frames.is_empty() {
                "'none'".to_owned()
            } else {
                frames.join(" ")
            };
            let policy = format!(
                "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; frame-src {frame_src}; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'"
            );
            let html = Header::from_bytes("Content-Type", "text/html; charset=utf-8")
                .expect("a plain header");
            let csp = Header::from_bytes("Content-Security-Policy", policy.as_bytes())
                .expect("a plain header");
            let _ = request.respond(
                Response::from_data(page.into_bytes())
                    .with_header(html)
                    .with_header(csp),
            );
        }
        (Method::Get, "/agent.js") if agent.is_some() => respond(
            request,
            200,
            "text/javascript; charset=utf-8",
            crate::mcp::page::SCRIPT.into(),
        ),
        (Method::Get, "/app.js") => {
            respond(
                request,
                200,
                "text/javascript; charset=utf-8",
                asset("app.js", SCRIPT),
            );
        }
        (Method::Get, "/style.css") => {
            respond(
                request,
                200,
                "text/css; charset=utf-8",
                asset("style.css", STYLE),
            );
        }
        (Method::Get, "/printers.js") => {
            respond(
                request,
                200,
                "text/javascript; charset=utf-8",
                asset("printers.js", PRINTERS_SCRIPT),
            );
        }
        (Method::Get, "/settings.js") => {
            respond(
                request,
                200,
                "text/javascript; charset=utf-8",
                asset("settings.js", SETTINGS_SCRIPT),
            );
        }
        (Method::Get, "/settings.css") => {
            respond(
                request,
                200,
                "text/css; charset=utf-8",
                asset("settings.css", SETTINGS_STYLE),
            );
        }
        (Method::Get, "/printers.css") => {
            respond(
                request,
                200,
                "text/css; charset=utf-8",
                asset("printers.css", PRINTERS_STYLE),
            );
        }
        (Method::Get, "/save.js") => {
            respond(
                request,
                200,
                "text/javascript; charset=utf-8",
                asset("save.js", SAVE_SCRIPT),
            );
        }
        (Method::Get, path)
            if EDIT
                .iter()
                .chain(&HOSTS)
                .chain(&PRESETS)
                .chain(&WORDS)
                .chain(&MENU)
                .any(|(known, _)| path[1..] == **known) =>
        {
            let (name, built_in) = EDIT
                .iter()
                .chain(&HOSTS)
                .chain(&PRESETS)
                .chain(&WORDS)
                .chain(&MENU)
                .find(|(known, _)| path[1..] == **known)
                .expect("one of them is it");
            let kind = if name.ends_with(".css") {
                "text/css; charset=utf-8"
            } else {
                "text/javascript; charset=utf-8"
            };
            respond(request, 200, kind, asset(name, built_in));
        }
        (Method::Get, path) if path.starts_with("/gl/") => {
            let name = &path["/gl/".len()..];
            match GL.iter().find(|(known, _)| *known == name) {
                Some((name, built_in)) => {
                    let kind = if name.ends_with(".css") {
                        "text/css; charset=utf-8"
                    } else {
                        "text/javascript; charset=utf-8"
                    };
                    respond(request, 200, kind, asset(&format!("gl/{name}"), built_in));
                }
                None => respond(request, 404, "text/plain", "nothing here".into()),
            }
        }
        // An agent's copy: the page's next question, and what came of one.
        (Method::Post, "/agent/next" | "/agent/answer") if agent.is_some() => {
            let args = match arguments(&mut request, token) {
                Ok(args) => args,
                Err((status, why)) => return respond(request, status, "text/plain", why.into()),
            };
            let answer = match agent {
                Some(page) if url == "/agent/next" => page.next(),
                Some(page) => {
                    page.answered(args);
                    Value::Null
                }
                None => Value::Null,
            };
            respond(request, 200, "application/json", answer.to_string());
        }
        // A call answered in bytes: the bytes themselves, or 422 with the
        // sentence that says why not.
        (Method::Post, path) if path.starts_with("/bytes/") => {
            let args = match arguments(&mut request, token) {
                Ok(args) => args,
                Err((status, why)) => return respond(request, status, "text/plain", why.into()),
            };
            match session.call_bytes(&path["/bytes/".len()..], &args) {
                Ok(bytes) => respond_bytes(request, 200, "application/octet-stream", bytes),
                Err(error) => respond(request, 422, "text/plain; charset=utf-8", error),
            }
        }
        (Method::Post, path) if path.starts_with("/api/") => {
            let args = match arguments(&mut request, token) {
                Ok(args) => args,
                Err((status, why)) => return respond(request, status, "text/plain", why.into()),
            };
            let answer = match session.call(&path["/api/".len()..], &args) {
                Ok(value) => json!({ "ok": value }),
                Err(error) => json!({ "error": error }),
            };
            respond(request, 200, "application/json", answer.to_string());
        }
        _ => respond(request, 404, "text/plain", "nothing here".into()),
    }
}

/// Serves until the process is stopped.
pub fn run(session: Arc<Session>, port: u16, mcp: Option<&Arc<Mcp>>) -> Result<(), String> {
    let server = Server::http(("127.0.0.1", port))
        .map_err(|e| format!("port {port} could not be opened: {e}"))?;
    // The one the system picked, for 0.
    let port = server.server_addr().to_ip().map_or(port, |at| at.port());
    let token = Arc::new(token());
    let agent = mcp.map(|mcp| {
        let page = Arc::new(Served::new(port));
        mcp.attach(page.clone());
        page
    });
    println!("EdgeSlicerRS is at http://127.0.0.1:{port}/ (this machine only)");
    for request in server.incoming_requests() {
        let (session, token, agent) = (session.clone(), token.clone(), agent.clone());
        std::thread::spawn(move || handle(request, &session, &token, port, agent.as_deref()));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
