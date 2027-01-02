//! The commands. `run` is the hub; the others are for the person at the
//! computer, and those that ask a running hub reach it over 127.0.0.1 with
//! a secret `run` leaves in the hub's folder, which only its owner reads.

use std::{
    io::{BufRead, IsTerminal, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use edge_devices::hosts::kept::{self, Device, Kept};
use edge_hub::{Config, Hub, Ports, Reach, qr::Code};
use serde_json::{Value, json};

use crate::printers::{Own, open_secrets};

const HELP: &str = "\
The EdgeSlicer Mobile Hub: phones on your network see and control your printers.

  edge-hub run [--port N] [--here] [--quiet-network]
      Runs the hub until it is stopped. --here: for this computer alone.
      --quiet-network: the apps cannot find it by themselves.
  edge-hub link            The code and link to pair a phone with
  edge-hub new-link [--forget]
      Another link: the one before stops working at once, but a phone paired
      before may fetch the new one by itself. --forget: none can; for a phone
      that was lost or given away.
  edge-hub notify on|off   Whether the phones are notified of what happens on
      the printers: through EdgeSlicer's push service, which cannot read it.
  edge-hub status          What it is doing, and who asks to be paired
  edge-hub allow CODE      Lets the phone in that shows CODE
  edge-hub deny            Turns the phone away that asks
  edge-hub remote [on|off]
      Whether your phone reaches the hub from anywhere, through your own
      Tailscale on this computer and the phone. Off until turned on.
  edge-hub add --name NAME --address ADDRESS [--type TYPE] [--model MODEL] [--key]
                 [--serial NUMBER]
      Adds a printer. TYPE: octoprint (also Klipper; the default),
      elegoolink, prusalink, flashforge, crealityprint. --key: its key,
      password or check code, asked for. --serial: a Flashforge printer's
      serial number.
  edge-hub list            The printers
  edge-hub remove ID       Forgets a printer

Every command takes --folder DIR, where the hub keeps its files.
";

const CONTROL: &str = "control.json";

/// The options after a command.
struct Options<'a>(&'a [String]);

impl<'a> Options<'a> {
    fn has(&self, name: &str) -> bool {
        self.0.iter().any(|arg| arg == name)
    }

    fn value(&self, name: &str) -> Result<Option<&'a str>, String> {
        let Some(at) = self.0.iter().position(|arg| arg == name) else {
            return Ok(None);
        };
        match self.0.get(at + 1) {
            Some(value) if !value.starts_with("--") => Ok(Some(value)),
            _ => Err(format!("{name} needs a value")),
        }
    }
}

/// The hub's folder where none is named: the system's place for a program's
/// data, and never the desktop app's.
fn default_folder() -> Result<PathBuf, String> {
    let of = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let folder = if cfg!(windows) {
        of("APPDATA")
    } else if cfg!(target_os = "macos") {
        of("HOME").map(|home| home.join("Library/Application Support"))
    } else {
        of("XDG_DATA_HOME").or_else(|| of("HOME").map(|home| home.join(".local/share")))
    };
    folder
        .map(|folder| folder.join("edge-hub"))
        .ok_or_else(|| "say where to keep its files: --folder DIR".into())
}

pub fn run(args: &[String]) -> Result<(), String> {
    let Some((command, rest)) = args.split_first() else {
        print!("{HELP}");
        return Ok(());
    };
    let options = Options(rest);
    let folder = match options.value("--folder")? {
        Some(folder) => PathBuf::from(folder),
        None => default_folder()?,
    };
    match command.as_str() {
        "run" => serve(&folder, &options),
        "link" => link(&ask(&folder, "state", &json!({}))?),
        "new-link" => link(&ask(
            &folder,
            "new_link",
            &json!({ "forget": options.has("--forget") }),
        )?),
        "notify" => {
            let on = match rest.first().map(String::as_str) {
                Some("on") => true,
                Some("off") => false,
                _ => return Err("notify on, or notify off?".into()),
            };
            notified(&ask(&folder, "notify", &json!({ "on": on }))?);
            Ok(())
        }
        "status" => match ask(&folder, "state", &json!({})) {
            Ok(state) => status(&state),
            Err(why) => Err(match edge_hub::left_behind(&folder) {
                Some(left) => format!("{why}\n{left}"),
                None => why,
            }),
        },
        "allow" => {
            let code = rest.first().filter(|code| !code.starts_with("--"));
            decide(
                &folder,
                Some(code.ok_or("which code does the phone show?")?),
            )
        }
        "deny" => decide(&folder, None),
        "remote" => {
            let on = match rest.first().map(String::as_str) {
                Some("on") => Some(true),
                Some("off") => Some(false),
                Some(other) if !other.starts_with("--") => {
                    return Err(format!("remote on, or remote off; not {other}"));
                }
                _ => None,
            };
            remote(&folder, on)
        }
        "add" => add(&folder, &options),
        "list" => {
            for (_, device) in Kept::open(Some(folder)).all() {
                println!(
                    "{}  {}  {}  {}",
                    device.id,
                    device.shown(),
                    device.host_type,
                    device.print_host
                );
            }
            Ok(())
        }
        "remove" => {
            let id = rest.first().ok_or("which printer? (edge-hub list)")?;
            remove(&folder, id)
        }
        "help" | "--help" | "-h" => {
            print!("{HELP}");
            Ok(())
        }
        other => Err(format!("there is no command {other} (edge-hub help)")),
    }
}

/// Makes the hub's folder, for its owner alone.
fn make(folder: &Path) -> Result<(), String> {
    let mut maker = std::fs::DirBuilder::new();
    maker.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut maker, 0o700);
    (maker.create(folder)).map_err(|error| format!("{}: {error}", folder.display()))
}

/// The hub as `run` opens it, and the file its other commands find it by.
pub fn open(folder: &Path, ports: Ports, reach: Reach, announce: bool) -> Result<Hub, String> {
    make(folder)?;
    let secret = edge_hub::secret()?;
    let hub = Hub::open(Config {
        folder: folder.to_owned(),
        version: env!("CARGO_PKG_VERSION").into(),
        ports,
        reach,
        announce,
        printers: std::sync::Arc::new(Own::new(folder)),
        control: Some(secret.clone()),
        tailscale: None,
        // A test tells nobody.
        push: (!cfg!(test)).then(|| edge_hub::PUSH_SERVICE.to_owned()),
    })?;
    // To run it is to turn it on, and to stop it ends remote access as well:
    // that comes back with the next run.
    hub.turn(true)?;
    let control = json!({ "port": hub.port(), "secret": secret });
    kept::write_whole(&folder.join(CONTROL), control.to_string().as_bytes(), true)
        .map_err(|error| format!("{CONTROL}: {error}"))?;
    Ok(hub)
}

fn serve(folder: &Path, options: &Options) -> Result<(), String> {
    let ports = match options.value("--port")? {
        Some(port) => Ports::Exactly(port.parse().map_err(|_| format!("{port} is not a port"))?),
        None => Ports::Usual,
    };
    let reach = if options.has("--here") {
        Reach::Here
    } else {
        Reach::Network
    };
    // Before any thread is there, so that each leaves the signals to this.
    let stopped = Stopped::prepare()?;
    let hub = open(folder, ports, reach, !options.has("--quiet-network"))?;
    println!(
        "The Mobile Hub is open on port {}. \"edge-hub link\" shows the code for a phone.",
        hub.port().unwrap_or(0)
    );
    stopped.wait();
    let left = hub.close();
    // What it says is no longer true.
    let _ = std::fs::remove_file(folder.join(CONTROL));
    println!("The Mobile Hub is closed.");
    if let Some(left) = left {
        eprintln!("{left}");
    }
    Ok(())
}

/// The system's wish that the program end.
struct Stopped {
    #[cfg(unix)]
    signals: nix::sys::signal::SigSet,
}

impl Stopped {
    #[cfg(unix)]
    fn prepare() -> Result<Self, String> {
        use nix::sys::signal::{SigSet, Signal};
        let mut signals = SigSet::empty();
        for signal in [Signal::SIGTERM, Signal::SIGINT, Signal::SIGHUP] {
            signals.add(signal);
        }
        signals.thread_block().map_err(|error| error.to_string())?;
        Ok(Self { signals })
    }

    #[cfg(unix)]
    fn wait(&self) {
        while self.signals.wait().is_err() {}
    }

    #[cfg(not(unix))]
    fn prepare() -> Result<Self, String> {
        Ok(Self {})
    }

    /// Windows ends a console program by itself.
    #[cfg(not(unix))]
    fn wait(&self) {
        loop {
            std::thread::park();
        }
    }
}

/// Asks the hub that runs with `folder`.
pub fn ask(folder: &Path, what: &str, args: &Value) -> Result<Value, String> {
    let not_running = "the hub is not running (edge-hub run)";
    let bytes = std::fs::read(folder.join(CONTROL)).map_err(|_| not_running)?;
    let control: Value = serde_json::from_slice(&bytes).map_err(|_| not_running)?;
    let port = (control["port"]
        .as_u64()
        .and_then(|port| u16::try_from(port).ok()))
    .ok_or(not_running)?;
    let secret = control["secret"].as_str().ok_or(not_running)?;
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream =
        TcpStream::connect_timeout(&address, Duration::from_secs(3)).map_err(|_| not_running)?;
    let failed = |error: std::io::Error| format!("the hub did not answer: {error}");
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .map_err(failed)?;
    let body = args.to_string();
    write!(
        stream,
        "POST /hub/{what} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Hub-Secret: {secret}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .map_err(failed)?;
    let mut answer = Vec::new();
    stream
        .take(1024 * 1024)
        .read_to_end(&mut answer)
        .map_err(failed)?;
    let answer = String::from_utf8_lossy(&answer);
    let (_, body) = answer.split_once("\r\n\r\n").ok_or(not_running)?;
    let said: Value = serde_json::from_str(body).map_err(|_| not_running)?;
    match said["error"].as_str() {
        Some(error) => Err(error.to_owned()),
        None => Ok(said),
    }
}

fn link(state: &Value) -> Result<(), String> {
    let link = state["link"]
        .as_str()
        .ok_or("this computer is on no network a phone could reach it by")?;
    // Into a file or another program goes the link alone.
    if std::io::stdout().is_terminal()
        && let Some(code) = Code::of(link)
    {
        println!("{}", code.text());
        println!("Scan it in the EdgeSlicer app on your phone, or open the link there.");
        println!("Whoever has it can see and control your printers.\n");
    }
    println!("{link}");
    Ok(())
}

fn notified(state: &Value) {
    let push = &state["push"];
    println!(
        "Notifications: {}, {} phones registered",
        if push["on"] == true { "on" } else { "off" },
        push["phones"].as_array().map_or(0, Vec::len)
    );
    if let Some(trouble) = push["trouble"].as_str().filter(|t| !t.is_empty()) {
        println!("They do not get through: {trouble}");
    }
    if push["other_hub"] == true {
        println!("Another hub on this computer notifies of some of these printers already.");
    }
}

fn status(state: &Value) -> Result<(), String> {
    let text = |key: &str| state[key].as_str().unwrap_or_default().to_owned();
    println!("{}: port {}", text("name"), state["port"]);
    println!(
        "The apps find it by themselves: {}",
        if state["announced"] == true {
            "yes"
        } else {
            "no"
        }
    );
    println!(
        "Phones paired before: {}",
        state["known"].as_array().map_or(0, Vec::len)
    );
    notified(state);
    println!("Connections now: {}", state["connections"]);
    let remote = &state["remote"];
    let word = |key: &str| remote[key].as_str().unwrap_or_default();
    println!(
        "Remote access: {}",
        match (word("state"), word("message")) {
            ("looking", _) => "Tailscale is being asked",
            ("off", _) if remote["on"] == false => "off",
            (_, message) => message,
        }
    );
    if let Some(left) = remote["left"].as_str() {
        println!("{left}");
    }
    if let Some(asking) = state["asking"].as_object() {
        println!(
            "\"{}\" ({}) asks to be paired and shows {}.\nIf that is your phone: edge-hub allow {}",
            asking["device"].as_str().unwrap_or("A phone"),
            asking["ip"].as_str().unwrap_or_default(),
            asking["code"].as_str().unwrap_or_default(),
            asking["code"].as_str().unwrap_or_default(),
        );
    }
    Ok(())
}

/// Turns remote access on or off, and says how it stands.
fn remote(folder: &Path, on: Option<bool>) -> Result<(), String> {
    let mut state = match on {
        Some(on) => ask(folder, "remote", &json!({ "on": on }))?,
        None => ask(folder, "state", &json!({}))?,
    };
    // The first time Tailscale fetches a certificate as well.
    let until = Instant::now() + Duration::from_secs(180);
    while state["remote"]["state"] == "looking" && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(500));
        state = ask(folder, "state", &json!({}))?;
    }
    let state = &state["remote"];
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    if let Some(left) = state["left"].as_str() {
        eprintln!("{left}");
    }
    match state["state"].as_str() {
        Some("off") => println!("Remote access is off. {}", text(&state["message"])),
        Some("serving") => {
            println!("{}\n", text(&state["message"]));
            println!("A paired phone learns the address the next time it sees the hub at home.");
            println!("For a phone that is not paired: {}", text(&state["link"]));
        }
        _ => {
            let page = text(&state["action"]["page"]);
            return Err(format!("{} {page}", text(&state["message"]))
                .trim()
                .to_owned());
        }
    }
    Ok(())
}

/// With the code the phone shows it is let in; none turns it away.
fn decide(folder: &Path, code: Option<&str>) -> Result<(), String> {
    let state = ask(folder, "state", &json!({}))?;
    let asking = &state["asking"];
    let id = asking["id"].as_str().ok_or("no phone asks to be paired")?;
    if let Some(code) = code
        && asking["code"].as_str() != Some(code)
    {
        return Err("the phone that asks shows another code: it is not let in".into());
    }
    ask(
        folder,
        "decide",
        &json!({ "id": id, "allow": code.is_some() }),
    )?;
    println!(
        "{}",
        if code.is_some() {
            "It is paired."
        } else {
            "It was turned away."
        }
    );
    Ok(())
}

fn add(folder: &Path, options: &Options) -> Result<(), String> {
    let address = options.value("--address")?.ok_or("--address is needed")?;
    let host_type = options.value("--type")?.unwrap_or("octoprint");
    let known = [
        "octoprint",
        "elegoolink",
        "prusalink",
        "flashforge",
        "crealityprint",
    ];
    if !known.contains(&host_type) {
        return Err(format!(
            "{host_type} is not a type this hub can ask (edge-hub help)"
        ));
    }
    let serial = options.value("--serial")?.unwrap_or_default();
    if host_type == "flashforge" && (serial.is_empty() || !options.has("--key")) {
        return Err("A Flashforge printer needs --serial and --key (its check code)".into());
    }
    let key = if options.has("--key") {
        eprint!("Key or password: ");
        let mut line = String::new();
        std::io::stdin()
            .lock()
            .read_line(&mut line)
            .map_err(|error| error.to_string())?;
        Some(line.trim_end_matches(['\r', '\n']).to_owned()).filter(|key| !key.is_empty())
    } else {
        None
    };
    let id = put(
        folder,
        options.value("--name")?.unwrap_or_default(),
        address,
        host_type,
        options.value("--model")?.unwrap_or_default(),
        key.as_deref(),
        serial,
    )?;
    println!("{id}");
    Ok(())
}

pub fn put(
    folder: &Path,
    name: &str,
    address: &str,
    host_type: &str,
    model: &str,
    key: Option<&str>,
    serial: &str,
) -> Result<String, String> {
    make(folder)?;
    let mut list = Kept::open(Some(folder.to_owned()));
    let (address, login) = kept::split_login(address);
    let id = list.new_id();
    let mut store = open_secrets(folder);
    for (id, secret) in [
        (kept::key_id(&id), key),
        (kept::login_id(&id), login.as_deref()),
    ] {
        if let Some(secret) = secret {
            store.set(&id, secret).map_err(|refused| refused.0)?;
        }
    }
    let device = Device {
        id: id.clone(),
        name: name.into(),
        host_type: host_type.into(),
        print_host: address,
        printer_model: model.into(),
        serial: serial.into(),
        has_key: key.is_some(),
        has_login: login.is_some(),
        ..Device::default()
    };
    let of = kept::model_key(model, "edge-hub");
    list.check(&of, &device)?;
    list.put(&of, device)?;
    Ok(id)
}

pub fn remove(folder: &Path, id: &str) -> Result<(), String> {
    let mut list = Kept::open(Some(folder.to_owned()));
    list.find(id)
        .ok_or("there is no such printer (edge-hub list)")?;
    list.remove(id)?;
    let mut store = open_secrets(folder);
    for id in [kept::key_id(id), kept::login_id(id)] {
        store.delete(&id).map_err(|refused| refused.0)?;
    }
    Ok(())
}
