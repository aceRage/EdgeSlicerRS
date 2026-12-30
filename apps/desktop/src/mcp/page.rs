//! How the tools reach the page: its own script for that (`agent.js`, `agent_widgets.js`,
//! `agent_view.js`), which
//! only a copy with an MCP endpoint is given. A tool names one of the
//! script's functions and waits for what it answers.

use std::{
    collections::{HashMap, VecDeque},
    sync::{Condvar, Mutex, MutexGuard, PoisonError, mpsc},
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::Fail;

/// The script, run before the page's own.
pub const SCRIPT: &str = concat!(
    include_str!("agent.js"),
    "\n",
    include_str!("agent_widgets.js"),
    "\n",
    include_str!("agent_view.js")
);

/// How long a question the page answers by itself may take: on a computer
/// busy with other work it can be some seconds until the page gets to it.
pub const QUICK: Duration = Duration::from_secs(20);

/// The page of the copy, wherever it is shown.
pub trait Page: Send + Sync {
    /// Runs the script's function `name`, and gives what it answers.
    fn ask(&self, name: &str, args: &Value, within: Duration) -> Result<Value, Fail>;
    /// Its window: title, size, whether it is shown.
    fn window(&self) -> Value;
    /// Gives the window another size, that of what it shows.
    fn resize(&self, width: u32, height: u32) -> Result<(), Fail>;
    /// Whether there is a page to ask at all.
    fn there(&self) -> bool {
        true
    }
    /// Ends the copy, once the call that asked was answered.
    fn quit(&self);
}

/// The page in the app's own window, which is asked by running a line of
/// script in it.
pub struct Window<R: tauri::Runtime> {
    window: tauri::WebviewWindow<R>,
}

impl<R: tauri::Runtime> Window<R> {
    pub fn new(window: tauri::WebviewWindow<R>) -> Self {
        Self { window }
    }

    /// Runs a line and gives its value.
    fn eval(&self, line: String, within: Duration) -> Result<Value, Fail> {
        let gone = || Fail::new("page_gone", "The page did not answer");
        let (send, receive) = mpsc::channel();
        let answered = move |text: String| {
            let _ = send.send(text);
        };
        self.window
            .eval_with_callback(line, answered)
            .map_err(|error| {
                Fail::new(
                    "page_gone",
                    format!("The page could not be asked ({error})"),
                )
            })?;
        let text = receive.recv_timeout(within).map_err(|_| gone())?;
        serde_json::from_str(&text).map_err(|_| gone())
    }
}

impl<R: tauri::Runtime> Page for Window<R> {
    fn ask(&self, name: &str, args: &Value, within: Duration) -> Result<Value, Fail> {
        // The page answers in its own time: the question is begun, and then
        // asked after. The web view hands back no promise's value.
        let begin = format!(
            "window.EdgeAgent ? EdgeAgent.begin({}, {args}) : null",
            json!(name)
        );
        let until = Instant::now() + within;
        let left = || until.saturating_duration_since(Instant::now());
        let number = self.eval(begin, within)?;
        if number.is_null() {
            return Err(Fail::new("not_ready", "The page has not loaded yet"));
        }
        let mut pause = 2;
        loop {
            let answer = self.eval(format!("EdgeAgent.take({number})"), left().max(QUICK))?;
            if let Some(outcome) = outcome(&answer) {
                return outcome;
            }
            if left().is_zero() {
                let text = format!("The page did not finish {name} in time");
                return Err(Fail::new("timeout", text));
            }
            std::thread::sleep(Duration::from_millis(pause));
            pause = (pause * 2).min(50);
        }
    }

    fn window(&self) -> Value {
        let window = &self.window;
        let scale = window.scale_factor().unwrap_or(1.0);
        let size = window
            .inner_size()
            .map(|size| size.to_logical::<f64>(scale))
            .map(|size| [size.width.round(), size.height.round()])
            .unwrap_or_default();
        json!({
            "title": window.title().unwrap_or_default(),
            "size": size,
            "maximized": window.is_maximized().unwrap_or(false),
            "minimized": window.is_minimized().unwrap_or(false),
            "shown": window.is_visible().unwrap_or(false),
        })
    }

    fn resize(&self, width: u32, height: u32) -> Result<(), Fail> {
        let size = tauri::LogicalSize::new(f64::from(width), f64::from(height));
        (self.window.set_size(size))
            .map_err(|error| Fail::new("unsupported", format!("The window took no size ({error})")))
    }

    fn quit(&self) {
        use tauri::Manager;
        self.window.app_handle().exit(0);
    }
}

/// The page in a browser, for a copy without a window (`--serve`): it asks
/// for its next question by itself, and sends what came of it.
pub struct Served {
    port: u16,
    held: Mutex<Questions>,
    bell: Condvar,
}

#[derive(Default)]
struct Questions {
    last: u64,
    asked: VecDeque<Value>,
    waiting: HashMap<u64, mpsc::Sender<Value>>,
    /// When a page last asked.
    seen: Option<Instant>,
}

/// How long the page's question for more is held open.
const HELD: Duration = Duration::from_secs(10);

impl Served {
    pub fn new(port: u16) -> Self {
        Self {
            port,
            held: Mutex::default(),
            bell: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Questions> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The next question for the page, or null when there is none for a
    /// while.
    pub fn next(&self) -> Value {
        let mut held = self.lock();
        held.seen = Some(Instant::now());
        let mut held = (self.bell)
            .wait_timeout_while(held, HELD, |held| held.asked.is_empty())
            .unwrap_or_else(PoisonError::into_inner)
            .0;
        held.seen = Some(Instant::now());
        held.asked.pop_front().unwrap_or_default()
    }

    /// Takes what came of one.
    pub fn answered(&self, answer: Value) {
        let number = answer["number"].as_u64().unwrap_or(0);
        if let Some(waiting) = self.lock().waiting.remove(&number) {
            let _ = waiting.send(answer);
        }
    }
}

impl Page for Served {
    fn ask(&self, name: &str, args: &Value, within: Duration) -> Result<Value, Fail> {
        let (send, receive) = mpsc::channel();
        let number = {
            let mut held = self.lock();
            held.last += 1;
            let number = held.last;
            held.asked
                .push_back(json!({ "number": number, "name": name, "args": args }));
            held.waiting.insert(number, send);
            number
        };
        self.bell.notify_one();
        let answer = receive.recv_timeout(within);
        let mut held = self.lock();
        held.waiting.remove(&number);
        held.asked.retain(|asked| asked["number"] != number);
        drop(held);
        let text = format!("The page did not finish {name} in time");
        (answer.ok().as_ref().and_then(outcome)).unwrap_or_else(|| Err(Fail::new("timeout", text)))
    }

    fn window(&self) -> Value {
        json!({ "shown": false, "served_at": format!("http://127.0.0.1:{}/", self.port) })
    }

    fn resize(&self, _: u32, _: u32) -> Result<(), Fail> {
        let text = "The page is in a browser: the browser's window has its size";
        Err(Fail::new("unsupported", text))
    }

    fn there(&self) -> bool {
        (self.lock().seen).is_some_and(|seen| seen.elapsed() < HELD + QUICK)
    }

    fn quit(&self) {
        std::process::exit(0);
    }
}

/// What the script's `take` gave: nothing yet, the answer, or why not.
pub fn outcome(answer: &Value) -> Option<Result<Value, Fail>> {
    if let Some(fail) = answer.get("fail") {
        let code = fail["code"].as_str().unwrap_or("page_error");
        let text = fail["message"].as_str().unwrap_or_default();
        let more = fail.get("data").cloned().unwrap_or_default();
        return Some(Err(Fail::new(code, text).with(more)));
    }
    answer.get("done").map(|done| Ok(done.clone()))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn a_served_page_fetches_its_questions() {
        let page = Arc::new(Served::new(1));
        assert!(!page.there());
        let other = page.clone();
        let browser = std::thread::spawn(move || {
            for _ in 0..2 {
                let asked = other.next();
                let answer = match asked["name"].as_str() {
                    Some("state") => json!({ "number": asked["number"], "done": asked["args"] }),
                    _ => {
                        json!({ "number": asked["number"], "fail": { "code": "no_menu", "message": "none", "data": { "a": 1 } } })
                    }
                };
                other.answered(answer);
            }
        });
        assert_eq!(
            page.ask("state", &json!({ "b": 2 }), QUICK),
            Ok(json!({ "b": 2 }))
        );
        let fail = page.ask("menu", &json!({}), QUICK).unwrap_err();
        assert_eq!(
            (fail.message.as_str(), &fail.data),
            ("none", &json!({ "code": "no_menu", "a": 1 }))
        );
        browser.join().unwrap();
        assert!(page.there());
        let late = page
            .ask("state", &json!({}), Duration::from_millis(5))
            .unwrap_err();
        assert_eq!(late.data["code"], "timeout");
        assert!(page.lock().asked.is_empty());
    }
}
