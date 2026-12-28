//! What each plate of a project has been through: when, to where and as
//! what it was sent or written to a file (the reference's
//! libslic3r/PlatePrintHistory.hpp and .cpp), kept in the project file as
//! one `edgeslicer_print_history` metadata of the plate, JSON as the
//! reference writes it, so that either application reads the other's.

use std::{collections::BTreeMap, fmt::Write as _};

use edge_mesh::Transform;
use serde_json::{Value, json};

use crate::{
    Object, Part, PartKind, PreciseSeam,
    kept::{self, PRECISE_SEAM_PREFIX},
    write::extras_of,
};

/// The plate metadata a history is kept in (bbs_3mf.cpp
/// `PRINT_HISTORY_ATTR`): of a project alone, never in a file for Bambu
/// Studio or a sliced one.
pub const PRINT_HISTORY: &str = "edgeslicer_print_history";

/// What was done with a plate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PrintAction {
    #[default]
    Sent,
    SentAndStarted,
    UploadedOnly,
    /// Written to a file: on the list, but no send.
    Exported,
}

impl PrintAction {
    /// The word it is kept by.
    pub fn key(self) -> &'static str {
        match self {
            Self::Sent => "sent",
            Self::SentAndStarted => "sent_started",
            Self::UploadedOnly => "uploaded",
            Self::Exported => "exported",
        }
    }

    /// The action a word stands for; one not known here is a plain send.
    fn of(key: &str) -> Self {
        match key {
            "sent_started" => Self::SentAndStarted,
            "uploaded" => Self::UploadedOnly,
            "exported" => Self::Exported,
            _ => Self::Sent,
        }
    }

    /// Whether it put the plate on a printer.
    pub fn is_send(self) -> bool {
        self != Self::Exported
    }
}

/// One send or export of a plate. What is not known is empty, or 0.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PrintEntry {
    pub uid: String,
    /// `YYYY-MM-DDTHH:MM:SSZ`, in UTC.
    pub time_utc: String,
    /// How far local time was from UTC then, in minutes.
    pub utc_offset_min: i32,
    pub printer_name: String,
    pub printer_model: String,
    /// How it got there: `bambu_lan`, `snapmaker_lan`, `octoprint`, `file`…
    pub connection: String,
    pub action: PrintAction,
    /// The name the printer was given, or the file's without its folder.
    pub file_name: String,
    /// The plate's number, from 1, and its name, as they were then.
    pub plate_number: u32,
    pub plate_name: String,
    /// The project's name.
    pub title: String,
    pub time_estimate_s: u32,
    pub filament_g: f64,
    /// What the plate would have been sliced from ([`fingerprint`]).
    pub input_hash: String,
}

impl PrintEntry {
    /// When it was, on the clock it was done by: `2026-10-05 16:03`; empty
    /// where the time cannot be read.
    pub fn local_time(&self) -> String {
        let Some(at) = seconds_of(&self.time_utc) else {
            return String::new();
        };
        let at = at + i64::from(self.utc_offset_min) * 60;
        let (days, of_day) = (at.div_euclid(86_400), at.rem_euclid(86_400));
        let (year, month, day) = date_of(days);
        format!(
            "{year:04}-{month:02}-{day:02} {:02}:{:02}",
            of_day / 3_600,
            of_day / 60 % 60
        )
    }

    /// By key, as the reference's are written: a [`Value`] keeps its own
    /// order where an application asks serde_json to.
    fn json(&self) -> BTreeMap<&'static str, Value> {
        let mut out = BTreeMap::from([
            ("t", json!(self.time_utc)),
            ("off", json!(self.utc_offset_min)),
            ("action", json!(self.action.key())),
        ]);
        for (key, text) in [
            ("id", &self.uid),
            ("printer", &self.printer_name),
            ("model", &self.printer_model),
            ("conn", &self.connection),
            ("file", &self.file_name),
            ("pname", &self.plate_name),
            ("title", &self.title),
            ("hash", &self.input_hash),
        ] {
            if !text.is_empty() {
                out.insert(key, json!(text));
            }
        }
        for (key, number) in [
            ("plate", self.plate_number),
            ("est_s", self.time_estimate_s),
        ] {
            if number > 0 {
                out.insert(key, json!(number));
            }
        }
        if self.filament_g > 0.0 {
            out.insert("fil_g", json!(self.filament_g));
        }
        out
    }

    /// None for one whose time cannot be read: it has no place on the list.
    fn read(from: &Value) -> Option<Self> {
        let text = |key: &str| from[key].as_str().unwrap_or_default().to_owned();
        let whole = |key: &str| {
            let number = from[key].as_i64().unwrap_or(0);
            number.clamp(0, i64::from(i32::MAX)) as u32
        };
        let time_utc = text("t");
        seconds_of(&time_utc)?;
        Some(Self {
            uid: text("id"),
            time_utc,
            utc_offset_min: from["off"].as_i64().unwrap_or(0).clamp(-14 * 60, 14 * 60) as i32,
            printer_name: text("printer"),
            printer_model: text("model"),
            connection: text("conn"),
            action: PrintAction::of(&text("action")),
            file_name: text("file"),
            plate_number: whole("plate"),
            plate_name: text("pname"),
            title: text("title"),
            time_estimate_s: whole("est_s"),
            filament_g: from["fil_g"].as_f64().unwrap_or(0.0).max(0.0),
            input_hash: text("hash"),
        })
    }
}

/// A plate's sends and exports, the oldest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PrintHistory {
    entries: Vec<PrintEntry>,
}

impl PrintHistory {
    /// How many a plate keeps.
    pub const MOST: usize = 50;

    pub fn entries(&self) -> &[PrintEntry] {
        &self.entries
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Puts one in its place by its time, after those of the same; past
    /// [`Self::MOST`] the oldest go.
    pub fn add(&mut self, entry: PrintEntry) {
        let at = (self.entries).partition_point(|own| own.time_utc <= entry.time_utc);
        self.entries.insert(at, entry);
        let over = self.entries.len().saturating_sub(Self::MOST);
        self.entries.drain(..over);
    }

    /// The last that put the plate on a printer.
    pub fn last_sent(&self) -> Option<&PrintEntry> {
        self.entries.iter().rfind(|entry| entry.action.is_send())
    }

    /// Whether the plate is not what was last sent of it, `now` being its
    /// [`fingerprint`]. Not known is no.
    pub fn changed_since_sent(&self, now: &str) -> bool {
        self.last_sent().is_some_and(|last| {
            !last.input_hash.is_empty() && !now.is_empty() && last.input_hash != now
        })
    }

    /// As the project file has it; empty for none.
    pub fn text(&self) -> String {
        if self.is_empty() {
            return String::new();
        }
        let entries: Vec<_> = self.entries.iter().map(PrintEntry::json).collect();
        let entries = serde_json::to_string(&entries).unwrap_or_else(|_| "[]".into());
        format!(r#"{{"entries":{entries},"v":1}}"#)
    }

    /// What can be read of a file's: nothing, or some, of what is no
    /// history.
    pub fn read(text: &str) -> Self {
        let mut history = Self::default();
        let root: Value = serde_json::from_str(text).unwrap_or_default();
        for entry in root["entries"].as_array().into_iter().flatten() {
            if let Some(entry) = PrintEntry::read(entry) {
                history.add(entry);
            }
        }
        history
    }
}

/// `YYYY-MM-DDTHH:MM:SSZ` as seconds since 1970.
fn seconds_of(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    let shaped = bytes.len() == 20
        && (bytes.iter().zip(b"0000-00-00T00:00:00Z")).all(|(own, like)| match like {
            b'0' => own.is_ascii_digit(),
            _ => own == like,
        });
    if !shaped {
        return None;
    }
    let number = |from: usize, to: usize| text[from..to].parse::<i64>().ok();
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    Some(days_to(year, month, day) * 86_400 + hour * 3_600 + minute * 60 + second)
}

/// Days from 1970 to a date (Howard Hinnant's `days_from_civil`), and back.
fn days_to(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let shifted = if month > 2 { month - 3 } else { month + 9 };
    let of_year = (153 * shifted + 2) / 5 + day - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

fn date_of(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let of_era = days.rem_euclid(146_097);
    let year = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let shifted = (5 * of_year + 2) / 153;
    let day = of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    (year + era * 400 + i64::from(month <= 2), month, day)
}

/// FNV-1a over 64-bit numbers and texts, from the start the reference
/// gives it (a digit short of FNV's own).
struct Hasher(u64);

impl Hasher {
    fn new() -> Self {
        Self(1_469_598_103_934_665_603)
    }

    fn bytes(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(1_099_511_628_211);
        }
    }

    fn number(&mut self, number: i64) {
        self.bytes(&number.to_le_bytes());
    }

    fn text(&mut self, text: &str) {
        self.number(text.len() as i64);
        self.bytes(text.as_bytes());
    }

    /// To the nearest `step`, which writing and reading a file keeps.
    fn measure(&mut self, value: f64, step: f64) {
        self.number((value / step).round() as i64);
    }

    /// Settings in the order of their names. Filament 1 is what one
    /// without any has.
    fn settings(&mut self, mut settings: Vec<(String, String)>, filament: Option<usize>) {
        if let Some(filament) = filament.filter(|filament| *filament > 1) {
            settings.push(("extruder".into(), filament.to_string()));
        }
        settings.sort();
        for (key, value) in settings {
            self.text(&key);
            self.text(&value);
        }
    }
}

/// What a plate would be sliced from, in short: each copy on it, by its
/// object and where it stands measured from the plate's corner. The same
/// wherever the plate is among the others, in any order and by any name,
/// and after a save (PlatePrintHistory.cpp `plate_input_fingerprint`).
/// Empty for an empty plate.
pub fn fingerprint<'a>(copies: impl IntoIterator<Item = (&'a Object, Transform)>) -> String {
    let mut each: Vec<u64> = copies
        .into_iter()
        .map(|(object, copy)| of_copy(object, &copy))
        .collect();
    if each.is_empty() {
        return String::new();
    }
    each.sort_unstable();
    let mut all = Hasher::new();
    for one in each {
        all.number(one as i64);
    }
    let mut text = String::new();
    let _ = write!(text, "{:016x}", all.0);
    text
}

fn of_copy(object: &Object, copy: &Transform) -> u64 {
    let mut hasher = Hasher::new();
    // An only part's filament is its object's.
    let sole = (object.parts.len() == 1)
        .then(|| object.parts[0].own_filament)
        .flatten();
    let own = (object.kept.as_deref()).map_or_else(Vec::new, |kept| kept.settings());
    hasher.settings(own, sole.or(object.filament));
    hasher.number(object.parts.len() as i64);
    for part in &object.parts {
        hasher.number(kind_of(part));
        let own = (part.kept.as_deref()).map_or_else(Vec::new, kept::PartKept::settings_in_force);
        hasher.settings(own, part.own_filament.filter(|_| object.parts.len() > 1));
        let placed = part.transform.then(copy);
        // The turn and the scale, row by row.
        let corner = placed.apply([0.0; 3]);
        let axes =
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|axis| placed.apply(axis));
        for row in 0..3 {
            for axis in &axes {
                hasher.measure(axis[row] - corner[row], 1e-4);
            }
        }
        hasher.number(part.mesh.vertices.len() as i64);
        hasher.number(part.mesh.triangles.len() as i64);
        let reach = (part.mesh.vertices.iter())
            .map(|vertex| placed.apply(vertex.map(f64::from)))
            .fold(None, |reach: Option<[[f64; 3]; 2]>, at| {
                let [low, high] = reach.unwrap_or([at, at]);
                Some([
                    std::array::from_fn(|axis| low[axis].min(at[axis])),
                    std::array::from_fn(|axis| high[axis].max(at[axis])),
                ])
            });
        if let Some([low, high]) = reach {
            for axis in 0..3 {
                hasher.measure(low[axis], 1e-2);
                hasher.measure(high[axis], 1e-2);
            }
        }
        // Fuzzy skin was once written `paint_fuzzy`.
        for kinds in [
            &["paint_supports"][..],
            &["paint_seam"],
            &["paint_color"],
            &["paint_fuzzy_skin", "paint_fuzzy"],
        ] {
            let (triangles, bits) = painted(part, kinds);
            hasher.number(triangles);
            hasher.number(bits);
        }
    }
    hasher.0
}

/// The reference's number for what a part is (Model.hpp `ModelVolumeType`).
fn kind_of(part: &Part) -> i64 {
    match part.kind {
        PartKind::Normal => 0,
        PartKind::Negative => 1,
        PartKind::Modifier => 2,
        PartKind::SupportBlocker => 3,
        PartKind::SupportEnforcer => 4,
        PartKind::PreciseSeam => match part.precise_seam().unwrap_or_default() {
            PreciseSeam::Center => 5,
            PreciseSeam::Left => 6,
            PreciseSeam::Right => 7,
            PreciseSeam::Enforced => 8,
            PreciseSeam::Blocked => 9,
            PreciseSeam::Neutral => 10,
        },
    }
}

/// How many of a part's triangles are painted one way, and by how much is
/// said of them (four bits a digit).
fn painted(part: &Part, kinds: &[&str]) -> (i64, i64) {
    let said =
        (extras_of(part).into_iter().flat_map(|extras| extras.iter())).filter_map(|(_, own)| {
            kinds.iter().find_map(|kind| {
                let (_, rest) = own.split_once(&format!(" {kind}=\""))?;
                rest.split('"').next()
            })
        });
    (said.filter(|digits| !digits.is_empty())).fold((0, 0), |(count, bits), digits| {
        (count + 1, bits + 4 * digits.len() as i64)
    })
}

impl kept::PartKept {
    /// Its settings but those a Precise Seam part only keeps for when it
    /// is another kind of part again.
    fn settings_in_force(&self) -> Vec<(String, String)> {
        let mut held = self.clone();
        held.entries
            .retain(|entry| (entry.key()).is_none_or(|key| !key.starts_with(PRECISE_SEAM_PREFIX)));
        held.settings()
    }
}

#[cfg(test)]
mod tests;
