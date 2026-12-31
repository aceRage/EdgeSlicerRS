//! The progress of a print on the phone while its app is closed
//! (LiveActivityPush.cpp): an iPhone's Live Activity, which the app starts
//! or, for a print it did not see begin, this hub; and Android's ongoing
//! notification. Off for a phone until its person turns it on there.
//!
//! What a Live Activity is told is read by Apple and by the push service,
//! as ActivityKit has it: a state, how far, and when it will be done. So it
//! names neither the printer nor the file. Android's is sealed like any
//! notification.
//!
//! Apple counts urgent ones against a share of its own for each hour. A
//! pause and an end are urgent, routine progress is not.

use ring::digest;
use serde_json::{Value, json};

use crate::settings::hex;

/// Seconds from 1970 to Apple's reference date.
const APPLE: i64 = 978_307_200;
/// Between two urgent ones for one print; between two of its progress; and
/// how long nothing new may go unsaid.
const URGENT_GAP_MS: i64 = 10_000;
const PROGRESS_GAP_MS: i64 = 30_000;
const PULSE_MS: i64 = 3 * 60 * 1000;
/// An end moved by less is no news.
const MOVED_S: i64 = 60;
/// Without another word the phone says after this that it is out of date.
const STALE_S: i64 = 5 * 60;
/// Apple ends an activity after eight hours: another takes over before.
const RESTART_MS: i64 = (7 * 60 + 20) * 60 * 1000;
/// How long a print must have been seen before the hub starts one: the app
/// may be about to.
const GRACE_MS: i64 = 30_000;
/// How long a printer may be out of reach before what was told of it ends:
/// a network that is down for a while stops no print.
const AWAY_S: i64 = 60 * 60;
/// Whether a start got through is not always known. The phone has this long
/// to say so before another is sent: two would stand side by side.
const UNCLEAR_MS: i64 = 5 * 60 * 1000;
/// How long a finished one stays on the lock screen.
const SHOWN_S: i64 = 10 * 60;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Phase {
    Preparing,
    Printing,
    Paused,
    Finished,
    Failed,
    Cancelled,
    #[default]
    Idle,
}

impl Phase {
    /// Of the state in a row of `/summary`.
    pub fn of(state: &str) -> Self {
        match state {
            "printing" => Self::Printing,
            "preparing" => Self::Preparing,
            "paused" => Self::Paused,
            "complete" => Self::Finished,
            "error" => Self::Failed,
            "cancelled" => Self::Cancelled,
            _ => Self::Idle,
        }
    }

    /// The app's own word for it (`PrintPhase`).
    fn word(self) -> &'static str {
        match self {
            Self::Preparing => "preparing",
            Self::Printing => "printing",
            Self::Paused => "paused",
            Self::Finished => "finished",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Idle => "idle",
        }
    }

    pub fn is_on(self) -> bool {
        matches!(self, Self::Preparing | Self::Printing | Self::Paused)
    }

    fn is_end(self) -> bool {
        matches!(self, Self::Finished | Self::Failed | Self::Cancelled)
    }
}

/// What the phone shows (the app's `ProgressContent`); times in seconds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Content {
    pub phase: Phase,
    percent: i64,
    layer: i64,
    layers: i64,
    ends: Option<i64>,
    began: Option<i64>,
    stale: bool,
    /// When it was read. It makes no other content.
    read: i64,
}

impl Content {
    /// Of a printer's row in `/summary`.
    pub fn of(row: &Value, now: i64) -> Self {
        let number = |key: &str| row[key].as_i64().unwrap_or(0).max(0);
        let phase = Phase::of(row["state"].as_str().unwrap_or_default());
        let percent = number("percent").min(100);
        let read = now / 1000 - number("age_s");
        let left = number("left_time_s");
        let counts = matches!(phase, Phase::Printing | Phase::Preparing) && left > 0;
        let ends = counts.then_some(read + left);
        // Where a bar must have begun to be so far now and full at the end.
        let began = |end: i64| match percent {
            100.. => None,
            0 => Some(read),
            done => Some(end - left * 100 / (100 - done)),
        };
        Self {
            phase,
            percent: match phase {
                Phase::Finished => 100,
                _ => percent,
            },
            layer: number("layer"),
            layers: number("total_layers"),
            ends,
            began: ends.and_then(began),
            stale: row["stale"] == true || row["online"] == false,
            read,
        }
    }

    /// Which of several prints a phone shows first.
    fn weight(&self) -> f64 {
        match self.phase {
            Phase::Paused => 60.0,
            Phase::Printing | Phase::Preparing => 30.0 + self.percent as f64 / 10.0,
            _ => 10.0,
        }
    }

    fn told(&self) -> Value {
        let mut out = json!({
            "state": self.phase.word(),
            "stale": self.stale,
            "percent": self.percent,
            "layer": self.layer,
            "asOf": self.read - APPLE,
        });
        if self.layers > 0 {
            out["totalLayers"] = json!(self.layers);
        }
        if let Some(ends) = self.ends {
            out["eta"] = json!(ends - APPLE);
        }
        if let Some(began) = self.began {
            out["barStart"] = json!(began - APPLE);
        }
        out
    }

    /// The `aps` of an update.
    pub fn update(&self, now: i64) -> Value {
        json!({
            "event": "update",
            "timestamp": now / 1000,
            "content-state": self.told(),
            "stale-date": now / 1000 + STALE_S,
            "relevance-score": self.weight(),
        })
    }

    /// That of an end; the phone takes it away at `gone`, in seconds.
    pub fn end(&self, now: i64, gone: i64) -> Value {
        json!({
            "event": "end",
            "timestamp": now / 1000,
            "content-state": self.told(),
            "dismissal-date": gone,
        })
    }

    /// That of a start. `printer` is the id that tells nothing, which the
    /// app finds in `/summary` too ("push_id").
    pub fn start(&self, printer: &str, now: i64) -> Value {
        let mut out = self.update(now);
        out["event"] = json!("start");
        out["attributes-type"] = json!("PrintActivityAttributes");
        out["attributes"] = json!({ "printerId": printer, "printerName": "", "jobKey": "" });
        out["alert"] = json!({
            "title": "Print in progress",
            "body": "Live progress is on your Lock Screen",
        });
        out
    }
}

/// Whether `token` can be one of an activity: hex, as Apple's are.
pub fn is_token(token: &str) -> bool {
    (64..=400).contains(&token.len())
        && token.len().is_multiple_of(2)
        && token.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The app's name for a job, from its file's.
pub fn job_key(row: &Value) -> String {
    match row["job"].as_str().unwrap_or_default().trim() {
        "" => String::new(),
        job => hex(&digest::digest(&digest::SHA256, job.as_bytes()).as_ref()[..8]),
    }
}

/// What the hub knows of one print on one phone.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    /// Where an iPhone's activity is told; empty while it has none.
    pub token: String,
    pub job: String,
    pub started: i64,
    /// A print whose activity the person took away: it gets no other.
    pub dismissed: String,
    /// What it was last told; none since the app registered it.
    last: Option<Content>,
    sent: i64,
    urgent: i64,
    /// Apple may drop an urgent one and say nothing: it is said once more.
    again: bool,
    /// Since when a print has been seen under way.
    seen: i64,
    /// The job an activity was asked to start for.
    asked: Option<String>,
    /// When to ask once more, if it is not known that one got through.
    retry: i64,
    /// One is on its way.
    pub busy: bool,
    /// The last one did not get through: nothing more before then.
    pub held: i64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
    Update,
    /// The last one once more.
    Repeat,
    End,
    Start,
    /// The old one ends and another starts.
    Restart,
}

/// One thing to tell a phone of a print.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub what: Do,
    pub urgent: bool,
    pub content: Content,
    /// For an end: when it goes, in seconds.
    pub gone: i64,
}

impl Track {
    /// The activity the app says it has.
    /// `started` is none when it does not say since when.
    pub fn register(&mut self, token: String, job: String, started: Option<i64>, now: i64) {
        let job = match job.is_empty() {
            // One this hub started: the app does not know of which file.
            true => self.asked.clone().unwrap_or_default(),
            false => job,
        };
        // It says so again at each start of the app.
        let before = Some(self.started).filter(|at| *at > 0 && self.token == token);
        let started = started.or(before).unwrap_or(now);
        *self = Self {
            token,
            job,
            started,
            dismissed: std::mem::take(&mut self.dismissed),
            asked: self.asked.take(),
            seen: self.seen,
            ..Self::default()
        };
    }

    /// What is kept over a restart of the hub.
    pub fn kept(&self, printer: &str) -> Option<Value> {
        let any = !self.token.is_empty() || !self.dismissed.is_empty() || self.asked.is_some();
        any.then(|| {
            json!({
                "printer": printer, "token": self.token, "job": self.job, "started": self.started,
                "dismissed": self.dismissed, "asked": self.asked, "retry": self.retry,
            })
        })
    }

    /// The printer and the track of what was kept.
    pub fn read(kept: &Value) -> Option<(String, Self)> {
        let text = |key: &str| kept[key].as_str().unwrap_or_default().to_owned();
        let track = Self {
            token: Some(text("token"))
                .filter(|t| is_token(t))
                .unwrap_or_default(),
            job: text("job"),
            started: kept["started"].as_i64().unwrap_or(0),
            dismissed: text("dismissed"),
            asked: kept["asked"].as_str().map(str::to_owned),
            retry: kept["retry"].as_i64().unwrap_or(0),
            ..Self::default()
        };
        Some((kept["printer"].as_str()?.to_owned(), track))
    }

    /// The app ended it, or the person took it away.
    pub fn end(&mut self, dismissed: bool) {
        if dismissed && !self.job.is_empty() {
            self.dismissed.clone_from(&self.job);
        }
        self.token.clear();
        self.last = None;
        self.started = 0;
    }

    #[cfg(test)]
    pub fn under_way_since(&mut self, at: i64) {
        self.seen = at;
    }

    /// Whether there is anything to keep of it.
    pub fn is_empty(&self) -> bool {
        let told = self.last.is_some() || self.asked.is_some();
        self.token.is_empty() && !told && self.dismissed.is_empty() && !self.busy && self.seen == 0
    }

    /// What to tell now (`decide`). `row` is none when the printer is not
    /// set up any more, `android` a phone that has no activities but a
    /// notification of its own, and `can_start` one that lets the hub start
    /// them.
    pub fn next(
        &mut self,
        row: Option<&Value>,
        android: bool,
        can_start: bool,
        now: i64,
    ) -> Option<Step> {
        let content = row.map(|row| Content::of(row, now));
        let on = content.as_ref().is_some_and(|c| c.phase.is_on());
        self.seen = match (on, self.seen) {
            (false, _) => 0,
            (true, 0) => now,
            (true, seen) => seen,
        };
        // What a printer that never answered does is not known.
        let silent = row.is_some_and(|row| row["state"] == "unknown");
        if self.busy || silent || now < self.held {
            return None;
        }
        let there = android || !self.token.is_empty();
        if row.is_some() && !on && !there {
            // That print is over: the next of the same file is another.
            self.asked = None;
            self.dismissed.clear();
        }
        let step = |what, urgent, content: &Content| {
            Some(Step {
                what,
                urgent,
                content: content.clone(),
                gone: now / 1000,
            })
        };
        let Some(content) = &content else {
            let last = self.last.clone().unwrap_or_default();
            return match (there, android && self.last.is_none()) {
                (true, false) => step(Do::End, true, &last),
                _ => None,
            };
        };
        let job = row.map(job_key).unwrap_or_default();
        // Nobody knows how the print goes on: nothing is started of it, and
        // what was told gets old, once, and then ends.
        let away = row.is_some_and(|row| row["online"] == false);
        if !there {
            let waits = self.retry == 0 || now < self.retry;
            let asked = self.asked.as_ref() == Some(&job) && waits;
            let dismissed = !job.is_empty() && self.dismissed == job;
            let may = on && !away && can_start && !asked && !dismissed;
            let start = may && now - self.seen >= GRACE_MS;
            return start.then(|| step(Do::Start, true, content)).flatten();
        }
        if away && on {
            let over = now / 1000 - content.read >= AWAY_S;
            return match &self.last {
                None if android => None,
                last if over => step(Do::End, true, last.as_ref().unwrap_or(content)),
                Some(last) if last.stale => None,
                _ => step(Do::Update, false, content),
            };
        }
        let Some(last) = &self.last else {
            // The first: nothing to an Android phone before a print is on.
            if android && !on {
                return None;
            }
            if on {
                return step(Do::Update, false, content);
            }
            return self.ended(content, content, now);
        };
        let another = !self.job.is_empty() && !job.is_empty() && job != self.job;
        if another || on && last.percent >= 50 && content.percent <= 5 {
            return match (android, can_start && on) {
                (true, _) => step(Do::Update, true, content),
                (_, true) => step(Do::Restart, true, content),
                _ => step(Do::End, true, last),
            };
        }
        if !on {
            return self.ended(content, last, now);
        }
        if !android && self.started > 0 && now - self.started >= RESTART_MS && can_start {
            return step(Do::Restart, true, content);
        }
        if last.phase != content.phase || last.ends.is_some() != content.ends.is_some() {
            let urgent = last.phase != content.phase && content.phase == Phase::Paused;
            // Not lost: the next look tells what is so by then.
            if urgent && now - self.urgent < URGENT_GAP_MS {
                return None;
            }
            return step(Do::Update, urgent, content);
        }
        let since = now - self.sent;
        let moved = match (last.ends, content.ends) {
            (Some(before), Some(ends)) => (ends - before).abs() >= MOVED_S,
            _ => false,
        };
        let news = last.stale != content.stale
            || since >= PULSE_MS
            || since >= PROGRESS_GAP_MS && (content.percent > last.percent || moved);
        match (news, self.again && now - self.urgent >= URGENT_GAP_MS) {
            (true, _) => step(Do::Update, false, content),
            (false, true) => step(Do::Repeat, false, last),
            _ => None,
        }
    }

    /// The print is over: how, or, when it was not seen, what was last told.
    fn ended(&self, content: &Content, last: &Content, now: i64) -> Option<Step> {
        let end = content.phase.is_end();
        let stays = end && content.phase != Phase::Cancelled;
        Some(Step {
            what: Do::End,
            urgent: true,
            content: if end { content } else { last }.clone(),
            gone: now / 1000 + if stays { SHOWN_S } else { 0 },
        })
    }

    /// `step` was told at `now` (`apply`).
    pub fn done(&mut self, step: &Step, row: Option<&Value>, android: bool, now: i64) {
        let job = row.map(job_key).unwrap_or_default();
        match step.what {
            Do::Repeat => self.again = false,
            Do::Update => {
                self.last = Some(step.content.clone());
                self.sent = now;
                if step.urgent {
                    self.urgent = now;
                }
                self.again = step.urgent && !android;
                if !job.is_empty() {
                    self.job = job;
                }
            }
            Do::End => {
                self.end(false);
                self.asked = None;
                (self.again, self.sent, self.urgent) = (false, 0, now);
                self.job.clear();
            }
            Do::Start | Do::Restart => {
                // The app registers it once the phone has made it.
                self.end(false);
                (self.again, self.sent, self.urgent) = (false, now, now);
                self.job.clone_from(&job);
                self.asked = Some(job);
                self.retry = 0;
            }
        }
    }

    /// An activity may have been started at `now`: the phone says so if it
    /// was.
    pub fn unclear(&mut self, row: Option<&Value>, now: i64) {
        self.asked = Some(row.map(job_key).unwrap_or_default());
        self.retry = now + UNCLEAR_MS;
    }

    /// The phone had it, and said so, before the service had answered.
    pub fn answered_late(&mut self, row: Option<&Value>) {
        let job = row.map(job_key).unwrap_or_default();
        if self.job.is_empty() {
            self.job.clone_from(&job);
        }
        self.asked = Some(job);
    }
}

/// What an Android phone reads of a print (`progress_plaintext`): a row as
/// in `/summary`, of the fields it needs for its notification.
pub fn sealed_text(row: &Value, now: i64) -> String {
    let mut small = json!({ "print_error": null });
    for key in [
        "id",
        "name",
        "model",
        "kind",
        "vendor",
        "state",
        "status",
        "print_status",
        "online",
        "printing",
        "percent",
        "left_time_s",
        "layer",
        "total_layers",
        "job",
        "task",
        "stale",
        "age_s",
    ] {
        small[key] = row[key].clone();
    }
    json!({
        "kind": "progress", "v": 1, "title": "", "body": "", "severity": "info",
        "printer_id": row["id"], "time": now, "row": small,
    })
    .to_string()
}

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;
