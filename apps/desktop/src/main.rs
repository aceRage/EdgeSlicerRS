//! EdgeSlicerRS on the desktop: one window holding several projects, each
//! prepared, sliced with the engine, looked through layer by layer and
//! exported as G-code, in the tabs of the C++ application.
//!
//! `edge-desktop model.3mf` opens that model. `edge-desktop --serve [port]`
//! opens no window and serves the same page to a browser on this machine
//! instead. With `EDGE_DESKTOP_TRACE` set, each thing the page asks for is
//! noted on standard error. `edge-desktop --mcp --datadir <scratch folder>`
//! starts a copy for an agent to drive, whose window is never shown (mcp).

// No console window beside the app on Windows, except in a debug build.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api;
mod mcp;
mod menubar;
mod outside;
mod serve;

/// The printers' connections, a library of their own that the phone hub
/// uses as well (crates/edge-devices).
use edge_devices::{device, hosts, secrets, snapmaker, test_mode, ultranet};

use std::sync::Arc;

use api::Session;
use serde_json::{Value, json};
use tauri::{Emitter, Manager};
use tauri_plugin_dialog::DialogExt;
use ultranet::account::{self, Message, Navigation};

/// The one window the page's commands answer: the Bambu sign-in window
/// (and any other) gets none of them, whatever Tauri would allow.
const MAIN: &str = "main";

fn main_only(webview: &tauri::Webview) -> Result<(), String> {
    if webview.label() == MAIN {
        Ok(())
    } else {
        Err("This window has no access to the app.".into())
    }
}

/// Everything the page asks of the engine. The menu's description
/// (`menu`) is also made the window's menu bar (menubar.rs).
#[tauri::command(async)]
fn call(
    app: tauri::AppHandle,
    webview: tauri::Webview,
    session: tauri::State<'_, Arc<Session>>,
    bar: tauri::State<'_, menubar::Bar>,
    name: String,
    args: Value,
) -> Result<Value, String> {
    main_only(&webview)?;
    let answer = session.call(&name, &args)?;
    if name == "menu"
        && let Err(error) = bar.apply(&app, &answer)
    {
        eprintln!("the menu bar could not be made: {error}");
    }
    Ok(answer)
}

/// The same for what is answered in bytes (a mesh, a print's moves): the
/// page is handed them as they are, not as JSON.
#[tauri::command(async)]
fn call_bytes(
    webview: tauri::Webview,
    session: tauri::State<'_, Arc<Session>>,
    name: String,
    args: Value,
) -> Result<tauri::ipc::Response, String> {
    main_only(&webview)?;
    session
        .call_bytes(&name, &args)
        .map(tauri::ipc::Response::new)
}

/// Asks the person for models to add to the project shown, one or several
/// (GUI_App.cpp `import_model`). None when they change their mind.
#[tauri::command(async)]
fn pick_models(app: tauri::AppHandle, webview: tauri::Webview) -> Vec<String> {
    if main_only(&webview).is_err() || test_mode::refuse("the system's file dialog") {
        return Vec::new();
    }
    let picked = (app.dialog().file())
        .add_filter(
            "Models",
            &[
                "3mf", "stl", "obj", "step", "stp", "glb", "gltf", "amf", "svg",
            ],
        )
        .blocking_pick_files();
    (picked.unwrap_or_default().into_iter())
        .filter_map(|file| Some(file.into_path().ok()?.to_string_lossy().into_owned()))
        .collect()
}

/// Asks the person for a model to open, a folder of profiles, or where to
/// save G-code or a project, under `title` where the page has words of its
/// own. None when they change their mind.
#[tauri::command(async)]
fn pick(
    app: tauri::AppHandle,
    webview: tauri::Webview,
    what: String,
    suggested: Option<String>,
    title: Option<String>,
) -> Option<String> {
    main_only(&webview).ok()?;
    if test_mode::refuse("the system's file dialog") {
        return None;
    }
    let mut dialog = app.dialog().file();
    if let Some(title) = title {
        dialog = dialog.set_title(title);
    }
    let picked = match what.as_str() {
        "model" => {
            let mut dialog = dialog.add_filter(
                "Models",
                &[
                    "3mf", "stl", "obj", "step", "stp", "glb", "gltf", "amf", "gcode",
                ],
            );
            // Where the file was, when it is one to be read again.
            let was = suggested.map(std::path::PathBuf::from);
            if let Some(dir) = (was.as_deref())
                .and_then(std::path::Path::parent)
                .filter(|dir| dir.is_dir())
            {
                dialog = dialog.set_directory(dir);
            }
            dialog.blocking_pick_file()
        }
        // "Import Zip Archive" (MainFrame.cpp).
        "zip" => dialog
            .add_filter("Zip files", &["zip"])
            .blocking_pick_file(),
        "import" => dialog
            .add_filter(
                "Models",
                &[
                    "3mf", "stl", "obj", "step", "stp", "glb", "gltf", "amf", "svg",
                ],
            )
            .blocking_pick_file(),
        "svg" => dialog
            .set_title("Choose SVG file for emboss:")
            .add_filter("SVG files", &["svg"])
            .blocking_pick_file(),
        "image" => {
            let was = suggested.map(std::path::PathBuf::from);
            let mut dialog = dialog
                .set_title("Choose an image")
                .add_filter("Images", &["png", "jpg", "jpeg"]);
            if let Some(dir) = (was.as_deref())
                .and_then(std::path::Path::parent)
                .filter(|dir| dir.is_dir())
            {
                dialog = dialog.set_directory(dir);
            }
            dialog.blocking_pick_file()
        }
        "svg_save" => dialog
            .set_title("Save SVG file")
            .add_filter("SVG files", &["svg"])
            .set_file_name(suggested.unwrap_or_else(|| "drawing.svg".into()))
            .blocking_save_file(),
        "dxf_save" => dialog
            .set_title("Export DXF file:")
            .add_filter("DXF files", &["dxf"])
            .set_file_name(suggested.unwrap_or_else(|| "image.dxf".into()))
            .blocking_save_file(),
        "folder" | "stl_folder" | "preset_folder" => dialog.blocking_pick_folder(),
        "gcode" => dialog
            .add_filter("G-code", &["gcode"])
            .set_file_name(suggested.unwrap_or_else(|| "print.gcode".into()))
            .blocking_save_file(),
        // "Save Project as...": the reference's title and filter
        // (Plater.cpp `get_export_file`, GUI_App.cpp `file_wildcards`).
        "project" => {
            let suggested =
                std::path::PathBuf::from(suggested.unwrap_or_else(|| "Untitled.3mf".into()));
            let mut dialog = dialog
                .set_title("Save file as:")
                .add_filter("3MF files", &["3mf"]);
            if let Some(dir) = suggested.parent().filter(|dir| dir.is_dir()) {
                dialog = dialog.set_directory(dir);
            }
            if let Some(name) = suggested.file_name() {
                dialog = dialog.set_file_name(name.to_string_lossy());
            }
            dialog.blocking_save_file()
        }
        // "Export plate sliced file..." (Plater.cpp `export_gcode_3mf`):
        // the reference's title and filter (GUI_App.cpp `file_wildcards`,
        // FT_GCODE_3MF); the system's dialog asks before a file is replaced.
        "gcode3mf" => {
            let suggested =
                std::path::PathBuf::from(suggested.unwrap_or_else(|| "Untitled.gcode.3mf".into()));
            let mut dialog = dialog
                .set_title("Save Sliced file as:")
                .add_filter("Gcode 3MF files", &["3mf"]);
            if let Some(dir) = suggested.parent().filter(|dir| dir.is_dir()) {
                dialog = dialog.set_directory(dir);
            }
            if let Some(name) = suggested.file_name() {
                dialog = dialog.set_file_name(name.to_string_lossy());
            }
            dialog.blocking_save_file()
        }
        // "Export Toolpaths as OBJ..." (Plater.cpp `get_export_file`, FT_OBJ).
        "obj" => dialog
            .set_title("Export OBJ file:")
            .add_filter("OBJ files", &["obj"])
            .set_file_name(suggested.unwrap_or_else(|| "print.obj".into()))
            .blocking_save_file(),
        // "Export all objects as one STL..." and "Export as STEP..."
        // (Plater.cpp `get_export_file`, FT_STL and FT_STEP); the system's
        // dialog asks before a file is replaced.
        "stl" | "step" => {
            let (kind, endings): (_, &[&str]) = match &*what {
                "stl" => ("STL", &["stl"]),
                _ => ("STEP", &["step", "stp"]),
            };
            let suggested = std::path::PathBuf::from(
                suggested.unwrap_or_else(|| format!("Untitled.{}", endings[0])),
            );
            let mut dialog = dialog
                .set_title(format!("Export {kind} file:"))
                .add_filter(format!("{kind} files"), endings);
            if let Some(dir) = suggested.parent().filter(|dir| dir.is_dir()) {
                dialog = dialog.set_directory(dir);
            }
            if let Some(name) = suggested.file_name() {
                dialog = dialog.set_file_name(name.to_string_lossy());
            }
            dialog.blocking_save_file()
        }
        // "Import Configs..." (MainFrame.cpp `load_config_file`).
        // The reference's title and filter (MainFrame.cpp l.4561).
        "presets" => dialog
            .set_title("Select profile to load:")
            .add_filter(
                "Config files",
                &["json", "zip", "orca_printer", "orca_filament"],
            )
            .blocking_pick_file(),
        // The flow curve's "Import CSV" and "Export CSV"
        // (CurveEditorDialog.cpp).
        "csv_open" => dialog
            .set_title("Import CSV")
            .add_filter("CSV files (*.csv)", &["csv"])
            .blocking_pick_file(),
        "csv_save" => dialog
            .set_title("Export CSV")
            .add_filter("CSV files (*.csv)", &["csv"])
            .set_file_name("curve.csv")
            .blocking_save_file(),
        // "Compare Slices"'s "Browse..." (SliceCompareFrame.cpp l.462).
        // "Import Config from G-code" (MainFrame.cpp).
        "gcode_config" => dialog
            .set_title("Select a sliced G-code file to import settings from:")
            .add_filter("G-code files", &["gcode", "g", "ngc"])
            .blocking_pick_file(),
        "compare" => dialog
            .set_title("Select a G-code or 3MF file")
            .add_filter("G-code/3MF files", &["gcode", "3mf"])
            .blocking_pick_file(),
        // "HTTPS CA File"'s "Browse ..." (PhysicalPrinterDialog.cpp l.357).
        "cafile" => dialog
            .set_title("Open CA certificate file")
            .add_filter("Certificate files (*.crt, *.pem)", &["crt", "pem"])
            .blocking_pick_file(),
        // "Create Printer/Nozzle"'s "Hot Bed STL" and "Hot Bed SVG"
        // (CreatePresetsDialog.cpp `load_model_stl`, `load_texture`), the
        // reference's titles and filters (FT_STL, FT_TEX).
        "bed_model" => dialog
            .set_title("Choose an STL file to import bed model from:")
            .add_filter("STL files", &["stl"])
            .blocking_pick_file(),
        "bed_texture" => dialog
            .set_title("Choose a file to import bed texture from (PNG/SVG):")
            .add_filter("Texture", &["png", "svg"])
            .blocking_pick_file(),
        _ => None,
    };
    let path = picked?.into_path().ok()?;
    Some(path.to_string_lossy().into_owned())
}

/// Hands a file to another application on the person's click: a
/// `bambu-connect://` URL the session made ("Send to Bambu Connect"),
/// Bambu Connect's own page, or a file for Bambu Studio ("Export && Open
/// in Bambu Studio"). The window's alone: a browser's page is answered
/// with what would be opened (outside.rs). Answers "launched",
/// "not_found" or "failed:<what was found>".
#[tauri::command(async)]
fn hand_off(
    webview: tauri::Webview,
    session: tauri::State<'_, Arc<Session>>,
    connect: Option<String>,
    page: Option<String>,
    studio: Option<String>,
) -> String {
    if main_only(&webview).is_err() {
        return "failed:".into();
    }
    let what = match (connect, page, studio) {
        (Some(url), _, _) => outside::HandOff::Connect(url),
        (_, Some(url), _) if outside::shown_page(&url) => outside::HandOff::Page(url),
        (_, _, Some(file)) => outside::HandOff::BambuStudio(file.into()),
        _ => return "failed:".into(),
    };
    match outside::perform(&what) {
        outside::Outcome::Launched => {
            if let outside::HandOff::Connect(url) = &what {
                session.handed_over(url);
            }
            "launched".into()
        }
        outside::Outcome::NotFound => "not_found".into(),
        outside::Outcome::Failed(found) => format!("failed:{found}"),
    }
}

/// Opens one of the app's own folders in the system's file manager, by its
/// name ([`Session::folder_named`]): the page can name no other.
#[tauri::command(async)]
fn show_folder(
    webview: tauri::Webview,
    session: tauri::State<'_, Arc<Session>>,
    name: String,
) -> Result<(), String> {
    main_only(&webview)?;
    let dir = session.folder_named(&name)?;
    match outside::perform(&outside::HandOff::Folder(dir)) {
        outside::Outcome::Launched => Ok(()),
        outside::Outcome::NotFound => Err(name),
        outside::Outcome::Failed(path) => Err(path),
    }
}

/// Shows a recent project's file in its folder, in the system's file
/// manager: the page can name only a file of that list.
#[tauri::command(async)]
fn show_recent(
    webview: tauri::Webview,
    session: tauri::State<'_, Arc<Session>>,
    path: String,
) -> Result<(), String> {
    main_only(&webview)?;
    let file = session.recent_file(&path)?;
    in_folder(file)
}

/// The same for a file of the Library, by its id.
#[tauri::command(async)]
fn show_library(
    webview: tauri::Webview,
    session: tauri::State<'_, Arc<Session>>,
    id: String,
) -> Result<(), String> {
    main_only(&webview)?;
    in_folder(session.library_file(&id)?)
}

/// The same for the copy of a sent print's G-code, by the print's id.
#[tauri::command(async)]
fn show_sent(
    webview: tauri::Webview,
    session: tauri::State<'_, Arc<Session>>,
    id: String,
) -> Result<(), String> {
    main_only(&webview)?;
    in_folder(session.sent_file(&id)?)
}

fn in_folder(file: std::path::PathBuf) -> Result<(), String> {
    let path = file.to_string_lossy().into_owned();
    match outside::perform(&outside::HandOff::InFolder(file)) {
        outside::Outcome::Launched => Ok(()),
        outside::Outcome::NotFound => Err(path),
        outside::Outcome::Failed(path) => Err(path),
    }
}

/// Keeps the open projects for the next start, if Preferences say so.
fn keep_projects(session: &Arc<Session>) {
    match session.call("session_keep", &json!({})) {
        Ok(kept) => {
            for failed in kept["failed"].as_array().into_iter().flatten() {
                eprintln!("not kept for the next start: {failed}");
            }
        }
        Err(error) => eprintln!("the open projects were not kept: {error}"),
    }
}

/// Closes the window once the page has asked about what is unsaved.
#[tauri::command]
fn close_window(window: tauri::Window, session: tauri::State<'_, Arc<Session>>) {
    if window.label() == MAIN {
        keep_projects(&session);
        let _ = window.destroy();
    }
}

/// A page of a sign-in window's, in the system's browser.
fn open_outside(address: &str) -> bool {
    if let Some(page) = outside::web_page(address)
        && let outside::Outcome::Failed(_) = outside::perform(&outside::HandOff::Web(page))
    {
        eprintln!("the system's browser could not be opened");
        return false;
    }
    outside::web_page(address).is_some()
}

/// What a sign-in window wants to show in a new one (a link to the terms,
/// "forgot password").
///
/// **Differs**: the reference loads it in the sign-in window itself
/// (`OnNewWindow`), which has no way back to the sign-in; here the system's
/// browser shows it.
fn new_window_outside<R: tauri::Runtime>(
    address: url::Url,
) -> tauri::webview::NewWindowResponse<R> {
    std::thread::spawn(move || open_outside(address.as_str()));
    tauri::webview::NewWindowResponse::Deny
}

/// Bambu's sign-in page in a window of its own (ULTRANET_BRIDGE.md
/// section 16.6, WebUserLoginDialog.cpp): only Bambu's https pages, no
/// other window, none of the app's commands (`main_only`), and the page's
/// message read from the navigation its script makes
/// (`account::init_script`), which the guard stops. The session asks the
/// bridge on a thread of its own and the window is closed once it has its
/// answer. Google and the others, and links elsewhere, open in the system's
/// browser.
fn open_sign_in(
    app: &tauri::AppHandle,
    session: &Arc<Session>,
    start: &url::Url,
) -> Result<(), String> {
    if test_mode::refuse("a sign-in window") {
        return Err(test_mode::refusal("a sign-in window"));
    }
    if let Some(open) = app.get_webview_window(account::WINDOW) {
        let _ = open.set_focus();
        return Ok(());
    }
    let (title, language) = session.sign_in_window_words();
    let guard_start = start.clone();
    let for_result = session.clone();
    let for_close = app.clone();
    let mut window = tauri::WebviewWindowBuilder::new(
        app,
        account::WINDOW,
        tauri::WebviewUrl::External(start.clone()),
    );
    // Where a menu bar belongs to its window, the app's is not this one's:
    // an entry chosen there would act on the project behind it.
    if cfg!(not(target_os = "macos"))
        && let Ok(none) = tauri::menu::Menu::new(app)
    {
        window = window.menu(none);
    }
    let window = window
        .title(title)
        .inner_size(650.0, 840.0)
        .user_agent(&account::user_agent(cfg!(windows), true, &language))
        .initialization_script(account::init_script())
        .on_navigation(move |url| match account::navigation(url, &guard_start) {
            Navigation::Allow => true,
            Navigation::Refuse => false,
            Navigation::Result(message) => {
                let session = for_result.clone();
                let app = for_close.clone();
                std::thread::spawn(move || {
                    let close = {
                        let app = app.clone();
                        move || {
                            if let Some(window) = app.get_webview_window(account::WINDOW) {
                                let _ = window.close();
                            }
                        }
                    };
                    match message {
                        Message::Callback(id) => {
                            if let Some(script) = session.bambu_sign_in_callback(&id, close)
                                && let Some(window) = app.get_webview_window(account::WINDOW)
                            {
                                let _ = window.eval(script);
                            }
                        }
                        Message::SignInOutside(page) => {
                            session.bambu_sign_in_outside();
                            open_outside(&page);
                        }
                        Message::Page(page) => {
                            let _ = open_outside(&page);
                        }
                        message => {
                            if session.bambu_sign_in_message(message) {
                                close();
                            }
                        }
                    }
                });
                false
            }
        })
        .on_new_window(|address, _| new_window_outside(address))
        .build()
        .map_err(|error| format!("The sign-in window could not be opened ({error})."))?;
    let session = session.clone();
    window.on_window_event(move |event| {
        if let tauri::WindowEvent::Destroyed = event {
            session.bambu_sign_in_closed();
        }
    });
    Ok(())
}

/// Snapmaker's sign-in page in a window of its own
/// (WebSMUserLoginDialog.cpp): the sign-in host and those it signs in
/// through (Google and the others on its page), no other window (a link
/// that wants one opens in the system's browser), none of the app's commands (`main_only`), and the token read from the
/// navigation that carries it, which is stopped. `incognito`: its cookies
/// go with the window, so that a sign-out leaves nothing to sign in with.
fn open_snapmaker_sign_in(
    app: &tauri::AppHandle,
    session: &Arc<Session>,
    page: &url::Url,
) -> Result<(), String> {
    if test_mode::refuse("a sign-in window") {
        return Err(test_mode::refusal("a sign-in window"));
    }
    use snapmaker::account::{Navigation, WINDOW, navigation};
    if let Some(open) = app.get_webview_window(WINDOW) {
        let _ = open.set_focus();
        return Ok(());
    }
    let (title, _) = session.sign_in_window_words();
    let guard_page = page.clone();
    let for_token = session.clone();
    let for_close = app.clone();
    let mut window =
        tauri::WebviewWindowBuilder::new(app, WINDOW, tauri::WebviewUrl::External(page.clone()));
    if cfg!(not(target_os = "macos"))
        && let Ok(none) = tauri::menu::Menu::new(app)
    {
        window = window.menu(none);
    }
    let window = window
        .title(title)
        .inner_size(650.0, 840.0)
        .incognito(true)
        .on_navigation(move |url| match navigation(url, &guard_page) {
            Navigation::Allow => true,
            Navigation::Refuse(host) => {
                for_token.snapmaker_refused(&host);
                false
            }
            Navigation::Token(token) => {
                let session = for_token.clone();
                let app = for_close.clone();
                std::thread::spawn(move || {
                    session.snapmaker_token(&token);
                    if let Some(window) = app.get_webview_window(WINDOW) {
                        let _ = window.close();
                    }
                });
                false
            }
        })
        .on_new_window(|address, _| new_window_outside(address))
        .build()
        .map_err(|error| format!("The sign-in window could not be opened ({error})."))?;
    let session = session.clone();
    window.on_window_event(move |event| {
        if let tauri::WindowEvent::Destroyed = event {
            session.snapmaker_window_closed();
        }
    });
    Ok(())
}

/// The window of a copy an agent drives: never shown, never in front, with
/// no tile in the Dock; it goes to no page but the app's own.
fn agent_window(app: &tauri::App, mcp: &Arc<mcp::Mcp>) -> tauri::Result<()> {
    let window = tauri::WebviewWindowBuilder::new(app, MAIN, tauri::WebviewUrl::default())
        .title("EdgeSlicerRS")
        .inner_size(1700.0, 900.0)
        .visible(false)
        .focused(false)
        .skip_taskbar(true)
        // What the web view keeps is this copy's alone: on a Mac nothing,
        // on Windows in the scratch folder.
        .incognito(true)
        .data_directory(mcp.datadir().join("mcp").join("web"))
        .background_throttling(tauri::utils::config::BackgroundThrottlingPolicy::Disabled)
        .initialization_script(mcp::page::SCRIPT)
        .on_navigation(|url| {
            // The app's own page: `tauri://localhost`, on Windows
            // `http://tauri.localhost`; nothing served by another program.
            let own = matches!(
                (url.scheme(), url.host_str()),
                ("tauri", Some("localhost")) | ("http" | "https", Some("tauri.localhost"))
            ) || url.as_str() == "about:blank";
            own || !test_mode::refuse("a web page")
        })
        .on_new_window(|_, _| {
            test_mode::refuse("a web page");
            tauri::webview::NewWindowResponse::Deny
        })
        .build()?;
    mcp.attach(Arc::new(mcp::page::Window::new(window)));
    Ok(())
}

/// Starts a copy for an agent to drive.
fn agent_start(launch: &mcp::guard::Launch) -> Result<(Arc<Session>, Arc<mcp::Mcp>), String> {
    test_mode::enable(&launch.datadir, |line| {
        mcp::log::line(mcp::log::Level::Warning, line)
    });
    mcp::log::open(&launch.datadir).map_err(|error| format!("no log could be kept: {error}"))?;
    let session = Arc::new(Session::with_settings(
        launch.model.clone(),
        Some(launch.datadir.clone()),
    ));
    let mcp = mcp::Mcp::start(session.clone(), launch)?;
    Ok((session, mcp))
}

fn main() {
    let given: Vec<std::ffi::OsString> = std::env::args_os().collect();
    // Before anything reads a data folder.
    let launch = match mcp::guard::asked(&given, &mcp::guard::protected_roots()) {
        Ok(launch) => launch,
        Err(why) => {
            eprintln!("error: {why}");
            std::process::exit(2);
        }
    };
    let agent = launch.as_ref().map(|launch| {
        agent_start(launch).unwrap_or_else(|why| {
            eprintln!("error: {why}");
            std::process::exit(2);
        })
    });
    let args: Vec<String> = std::env::args().collect();
    let serving = args.iter().position(|arg| arg == "--serve");
    // `edge-desktop model.3mf` opens that model, or a G-code file.
    let model = match serving {
        None => args.get(1).filter(|arg| !arg.starts_with('-')),
        Some(_) => None,
    };
    let session = match &agent {
        Some((session, _)) => session.clone(),
        None => Arc::new(Session::new(model.map(std::path::PathBuf::from))),
    };
    let mcp = agent.map(|(_, mcp)| mcp);
    session.share_printers();
    if let Some(at) = serving {
        let port = args.get(at + 1).and_then(|port| port.parse().ok());
        // An agent's copy takes a free port where none is given, so that
        // several run side by side.
        let port = launch.and_then(|launch| launch.serve).or(port);
        if let Err(error) = serve::run(session, port.unwrap_or(4710), mcp.as_ref()) {
            eprintln!("error: {error}");
            std::process::exit(1);
        }
        return;
    }
    let asking = session.clone();
    let ending = session.clone();
    let first_menu = session.clone();
    let of_agent = mcp.clone();
    let mut context = tauri::generate_context!();
    if mcp.is_some() {
        // The window of the configuration would come to the front.
        context.config_mut().app.windows.clear();
    }
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(session)
        .manage(menubar::Bar::default())
        // The menu bar is there before the page is: as the session
        // describes it until the page says how it stands.
        .setup(move |app| {
            let session = app.state::<Arc<Session>>().inner().clone();
            let handle = app.handle().clone();
            let for_window = session.clone();
            session.set_sign_in_window(Arc::new(move |start: &url::Url| {
                open_sign_in(&handle, &for_window, start)
            }));
            let handle = app.handle().clone();
            let for_window = session.clone();
            session.set_snapmaker_window(Arc::new(move |page: &url::Url| {
                open_snapmaker_sign_in(&handle, &for_window, page)
            }));
            let for_browser = Arc::downgrade(&session);
            session.set_snapmaker_browser(Arc::new(move |page: &url::Url| {
                let session = for_browser.upgrade().ok_or("The app is closing.")?;
                let page = session.snapmaker_browser_page(page)?;
                if open_outside(page.as_str()) {
                    Ok(())
                } else {
                    Err("The system's browser could not be opened.".into())
                }
            }));
            session.start_mobile_hub();
            if let Ok(tree) = first_menu.call("menu", &json!({ "window": true })) {
                app.state::<menubar::Bar>().apply(app.handle(), &tree)?;
            }
            if let Some(mcp) = &of_agent {
                agent_window(app, mcp)?;
            }
            Ok(())
        })
        // An entry chosen: its id to the page, which does what it stands for.
        .on_menu_event(|app, event| {
            let _ = app.emit("menu", event.id().0.clone());
        })
        // With a project unsaved, the window is not closed but the page
        // asks first (save.js), and closes it itself.
        .on_window_event(move |window, event| {
            // The app ends with its last window: a sign-in left open does
            // not keep it running without the page.
            if let tauri::WindowEvent::Destroyed = event
                && window.label() == MAIN
            {
                for label in [account::WINDOW, snapmaker::account::WINDOW] {
                    if let Some(sign_in) = window.app_handle().get_webview_window(label) {
                        let _ = sign_in.destroy();
                    }
                }
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event
                && window.label() == MAIN
            {
                let unsaved = asking
                    .call("unsaved", &json!({}))
                    .ok()
                    .and_then(|answer| answer["unsaved"].as_array().map(Vec::len))
                    .unwrap_or(0);
                if unsaved > 0 {
                    api.prevent_close();
                    let _ = window.emit("close-requested", ());
                } else {
                    keep_projects(&asking);
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            call,
            call_bytes,
            pick,
            pick_models,
            hand_off,
            show_folder,
            show_recent,
            show_library,
            show_sent,
            close_window
        ])
        .build(context)
        .expect("the window could not be opened");
    // An agent's copy is no application to the system: it is never in front
    // and has no tile in the Dock (MacAgentApp.mm).
    #[cfg(target_os = "macos")]
    let app = {
        let mut app = app;
        if mcp.is_some() {
            app.set_activation_policy(tauri::ActivationPolicy::Prohibited);
        }
        app
    };
    app.run(move |_, event| {
        if let tauri::RunEvent::Exit = event {
            ending.cameras_off();
            ending.stop_mobile_hub();
            ending.sends_noted();
            if let Some(mcp) = &mcp {
                mcp.close();
            }
        }
    });
}
