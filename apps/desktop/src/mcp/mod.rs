//! The MCP endpoint of a copy that an agent drives (`--mcp --datadir
//! <scratch folder>`): it is started, looked at, changed and tested over
//! HTTP on this computer, with the tools the C++ application has
//! (src/slic3r/GUI/Mcp, tests/design_orca_mcp_port.md), by the same names
//! and arguments and with the same answers where the thing exists here.
//!
//! Such a copy is in agent test mode (`crate::test_mode`): it reaches no
//! printer, cloud or other program, and keeps everything in the folder
//! named. Its window is never shown. No other start has any of this.
//!
//! - `guard`: whether the start may go ahead;
//! - `http`, `protocol`: the endpoint and what it speaks;
//! - `catalogue`, `jobs`: the tools, and the calls that take long;
//! - `page`: how the tools reach the page (`agent.js`);
//! - `tools`: what each does.

mod catalogue;
pub mod guard;
mod http;
mod jobs;
pub mod log;
pub mod page;
mod protocol;
mod tools;

use std::{
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use tiny_http::Server;

use crate::api::Session;
use catalogue::{Catalogue, Guard, Tool};
use guard::Launch;
use jobs::{Job, Jobs};
use page::Page;

/// What a client is told once, as it starts.
const INSTRUCTIONS: &str = "This drives one running test copy of EdgeSlicerRS, on a scratch data folder. It reaches only this \
computer: sends to printers, printer control, cloud sign-ins, the search for printers and opening browsers or programs \
are refused. The tools have the names and arguments of EdgeSlicer's own MCP server, and answer as it does where the \
thing exists here; a description that starts with what is different here says so.\n\
`app_wait {for:\"ready\"}` once, then `app_state` before and after acting; `app_log` if something looks wrong. \
A path is only read, and only an absolute local one; a file is written to <datadir>/mcp/out/ under the name given. \
A call that takes long returns `{status:\"running\", job}` and goes on: never repeat it, `app_wait {for:\"job\", job}` \
waits for it. While a dialog is open changes are refused. `app_quit` ends the copy.";

/// How long a call may run before it is answered with its job.
const BUDGET: Duration = Duration::from_secs(45);
/// How long before it is asked whether a dialog holds it up.
const SOFT: Duration = Duration::from_millis(1500);

/// The app's version, as it says it.
pub fn version() -> &'static str {
    option_env!("EDGE_BUILD").unwrap_or(env!("CARGO_PKG_VERSION"))
}

/// Why a tool did not do what it was asked: a sentence, and data with a
/// `code` a script can go by.
#[derive(Clone, Debug, PartialEq)]
pub struct Fail {
    pub message: String,
    pub data: Value,
}

impl Fail {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            data: json!({ "code": code }),
        }
    }

    /// With more in its data.
    pub fn with(mut self, more: Value) -> Self {
        if let (Some(data), Value::Object(more)) = (self.data.as_object_mut(), more) {
            data.extend(more);
        }
        self
    }
}

/// What a tool answers: its data, and pictures beside it.
#[derive(Clone, Debug, Default)]
pub struct Reply {
    pub data: Value,
    pub content: Vec<Value>,
}

impl From<Value> for Reply {
    fn from(data: Value) -> Self {
        Self {
            data,
            content: Vec::new(),
        }
    }
}

/// One copy's endpoint, and what its tools work on.
pub struct Mcp {
    session: Arc<Session>,
    catalogue: Catalogue,
    jobs: Jobs,
    /// The page, once there is one to ask.
    page: OnceLock<Arc<dyn Page>>,
    datadir: PathBuf,
    /// `<datadir>/mcp`, or the instance's folder in it.
    folder: PathBuf,
    port: u16,
    token: String,
    token_source: &'static str,
    server: Option<Arc<Server>>,
}

impl Mcp {
    /// Opens the endpoint for `launch`. Its folders are made for this user
    /// alone, and where it is, with its token, is written to `server.json`.
    pub fn start(session: Arc<Session>, launch: &Launch) -> Result<Arc<Self>, String> {
        let folder = mcp_folder(launch)?;
        let (token, token_source) = token(&launch.datadir.join("mcp"))?;
        let server = Server::http(("127.0.0.1", launch.port))
            .map_err(|error| format!("the MCP endpoint could not be opened ({error})"))?;
        let port = (server.server_addr().to_ip())
            .map(|address| address.port())
            .ok_or("the MCP endpoint has no port")?;
        let server = Arc::new(server);
        let mcp = Arc::new(Self {
            session,
            catalogue: Catalogue::new(tools::ALL),
            jobs: Jobs::default(),
            page: OnceLock::new(),
            datadir: launch.datadir.clone(),
            folder,
            port,
            token,
            token_source,
            server: Some(server.clone()),
        });
        let answering = mcp.clone();
        std::thread::Builder::new()
            .name("mcp".into())
            .spawn(move || http::serve(&server, &answering))
            .map_err(|error| error.to_string())?;
        let about = json!({
            "pid": std::process::id(),
            "port": port,
            "token": mcp.token,
            "url": mcp.url(),
            "version": version(),
        });
        let text = serde_json::to_string_pretty(&about).unwrap_or_default();
        write_own(&mcp.server_file(), text.as_bytes())?;
        Ok(mcp)
    }

    /// Gives the tools the page to work on.
    pub fn attach(&self, page: Arc<dyn Page>) {
        let _ = self.page.set(page);
    }

    /// The page, where there is one now.
    fn page(&self) -> Option<&Arc<dyn Page>> {
        self.page.get().filter(|page| page.there())
    }

    /// The scratch folder everything of this copy is in.
    pub fn datadir(&self) -> &Path {
        &self.datadir
    }

    fn url(&self) -> String {
        format!("http://127.0.0.1:{}/mcp", self.port)
    }

    fn server_file(&self) -> PathBuf {
        self.folder.join("server.json")
    }

    /// Closes the endpoint and takes its file away.
    pub fn close(&self) {
        if let Some(server) = &self.server {
            server.unblock();
        }
        let _ = std::fs::remove_file(self.server_file());
    }

    /// Runs a tool: at once when it only looks, else as a job, whose answer
    /// is waited for as long as a call may take (`McpCore::run`).
    pub fn call(self: &Arc<Self>, tool: &Tool, mut args: Value) -> Result<Reply, Fail> {
        catalogue::check(tool, &mut args)?;
        let entry = tool.entry;
        if entry.guard == Guard::Look {
            return (entry.run)(self, &args, &Job::none());
        }
        if entry.guard == Guard::Change {
            self.may_change("")?;
        }
        let job = self.jobs.start(entry.name);
        let (mcp, own) = (self.clone(), job.clone());
        std::thread::spawn(move || {
            let run = std::panic::AssertUnwindSafe(|| (entry.run)(&mcp, &args, &own));
            let outcome = std::panic::catch_unwind(run).unwrap_or_else(|_| {
                log::line(
                    log::Level::Error,
                    &format!("{} stopped on an error", entry.name),
                );
                Err(Fail::new(
                    "internal_error",
                    "Internal error: the tool stopped on an error of its own",
                ))
            });
            mcp.jobs.finish(&own.id, outcome);
        });
        let begun = Instant::now();
        let wait = |within| self.jobs.wait(&job.id, within).unwrap_or(None);
        let envelope = |status: &str, more: Value| -> Reply {
            let mut data = json!({ "status": status, "job": job.id, "tool": entry.name });
            if let (Some(data), Value::Object(more)) = (data.as_object_mut(), more) {
                data.extend(more);
            }
            data.into()
        };
        while let Some(left) = BUDGET.checked_sub(begun.elapsed()) {
            if let Some(outcome) = wait(left.min(SOFT)) {
                return outcome;
            }
            let dialogs = self.dialogs();
            if !dialogs.is_empty() && entry.guard == Guard::Change {
                if let Some(outcome) = wait(Duration::ZERO) {
                    return outcome;
                }
                let note = format!(
                    "The call is waiting on a dialog and continues after it closes; do not retry it. Answer the dialog \
                     (`widget_list`, `dialog_answer`), then `app_wait {{for:\"job\", job:\"{}\"}}`.",
                    job.id
                );
                return Ok(envelope(
                    "blocked_by_dialog",
                    json!({ "dialogs": dialogs, "note": note }),
                ));
            }
        }
        let note = format!(
            "The call is still running and will finish on its own; do not retry it. Use `app_wait {{for:\"job\", job:\"{}\"}}` \
             for its result.",
            job.id
        );
        Ok(envelope("running", json!({ "note": note })))
    }

    /// Whether something may be changed now by the job `own`: not behind a
    /// dialog, and not while another holds the project.
    fn may_change(&self, own: &str) -> Result<(), Fail> {
        let dialogs = self.dialogs();
        if let Some(top) = dialogs.last() {
            let title = top["title"].as_str().unwrap_or_default();
            let text = format!(
                "A dialog is open (\"{title}\"): read it with widget_list {{target:\"dialog\"}}, answer it with dialog_answer"
            );
            return Err(Fail::new("dialog_open", text).with(json!({ "dialogs": dialogs })));
        }
        match self.jobs.operation(own) {
            Some(job) => Err(busy(&job)),
            None => Ok(()),
        }
    }

    /// Takes the project for a long operation of `job`.
    #[cfg_attr(not(test), allow(dead_code))]
    #[allow(dead_code, reason = "asked by the tools that slice, which come next")]
    fn hold(&self, job: &Job) -> Result<(), Fail> {
        self.jobs.hold(job).map_err(|other| busy(&other))
    }

    /// The dialogs open in the page, outermost first.
    fn dialogs(&self) -> Vec<Value> {
        let answer = self
            .page()
            .map(|page| page.ask("dialogs", &json!({}), page::QUICK));
        match answer {
            Some(Ok(Value::Array(dialogs))) => dialogs,
            _ => Vec::new(),
        }
    }

    /// Asks the session, as the page does; what it says went wrong is the
    /// tool's failure.
    fn ask(&self, name: &str, args: Value) -> Result<Value, Fail> {
        (self.session.call(name, &args)).map_err(|error| Fail::new("refused", error))
    }
}

fn busy(job: &str) -> Fail {
    let text = format!(
        "Busy: job {job} is running an operation (a slice or an arrangement); wait for it or stop it with job_cancel \
         before changing the project"
    );
    Fail::new("busy", text).with(json!({ "job": job }))
}

/// `<datadir>/mcp`, or the instance's folder in it, for this user alone. A
/// link in its place is not followed.
fn mcp_folder(launch: &Launch) -> Result<PathBuf, String> {
    let mut folder = launch.datadir.join("mcp");
    let wrong =
        |folder: &Path, why: String| format!("{} could not be used: {why}", folder.display());
    std::fs::create_dir_all(&launch.datadir)
        .map_err(|error| wrong(&launch.datadir, error.to_string()))?;
    let make = |folder: &Path| -> Result<(), String> {
        match std::fs::symlink_metadata(folder) {
            Ok(there) if there.is_dir() => {}
            Ok(_) => return Err(wrong(folder, "it is not a folder of its own".into())),
            Err(_) => {
                std::fs::create_dir(folder).map_err(|error| wrong(folder, error.to_string()))?
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let own = std::fs::Permissions::from_mode(0o700);
            std::fs::set_permissions(folder, own)
                .map_err(|error| wrong(folder, error.to_string()))?;
        }
        Ok(())
    };
    make(&folder)?;
    if let Some(instance) = &launch.instance {
        folder = folder.join(format!("instance-{instance}"));
        make(&folder)?;
    }
    Ok(folder)
}

/// Writes a file only this user can read, whole or not at all.
fn write_own(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let wrong = |error: std::io::Error| format!("{} could not be written: {error}", path.display());
    let beside = path.with_extension(format!("{}.tmp", std::process::id()));
    let _ = std::fs::remove_file(&beside);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&beside).map_err(wrong)?;
    file.write_all(bytes).map_err(wrong)?;
    drop(file);
    std::fs::rename(&beside, path).map_err(wrong)
}

/// The token a call must carry: `EDGE_MCP_TOKEN`'s, else the folder's own,
/// made the first time (McpToken.cpp).
fn token(folder: &Path) -> Result<(String, &'static str), String> {
    if let Ok(token) = std::env::var("EDGE_MCP_TOKEN")
        && !token.is_empty()
    {
        if token.len() < 16 || !token.bytes().all(|b| b.is_ascii_graphic()) {
            return Err("EDGE_MCP_TOKEN needs 16 characters or more, without spaces".into());
        }
        return Ok((token, "environment"));
    }
    let path = folder.join("token");
    let kept = std::fs::read_to_string(&path).unwrap_or_default();
    let kept = kept.trim();
    if kept.len() == 64 && kept.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok((kept.to_owned(), "file"));
    }
    let mut random = [0u8; 32];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut random)
        .map_err(|_| "the system gave no random numbers for a token")?;
    let token: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    write_own(&path, token.as_bytes())?;
    Ok((token, "file"))
}

#[cfg(test)]
mod tests;
