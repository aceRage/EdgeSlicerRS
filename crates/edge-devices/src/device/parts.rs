//! The objects of the running print, one of which can be left out while the
//! rest goes on (GUI/SkipObjects.cpp): what a printer says of them, and how
//! a Klipper is asked and told (its `exclude_object`).
//!
//! It cannot be undone, and a Klipper takes any name without a word
//! (`EXCLUDE_OBJECT NAME=`), so whoever tells it looks first: only names the
//! printer listed, of the print that runs now, and never the last ones.

use std::time::{Duration, Instant};

use serde_json::Value;

/// Millimetres from the left and from the front of the bed.
pub type Point = [f64; 2];

/// One object of the print.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Part {
    /// The printer's own name for it, as it spells it.
    pub id: String,
    /// A name for people, where the job has one; else it is made of the id.
    pub name: Option<String>,
    pub center: Option<Point>,
    /// Its outline; empty when the file has none.
    pub outline: Vec<Point>,
    pub skipped: bool,
    /// The one being printed.
    pub current: bool,
}

/// The objects as they are at one moment.
#[derive(Clone, Debug, PartialEq)]
pub struct Parts {
    /// "moonraker" or "bambu", as the apps are told.
    pub source: &'static str,
    /// Printing or paused: only then can one be skipped.
    pub printing: bool,
    pub job: Job,
    /// The lowest and the highest corner.
    pub bed: Option<[Point; 2]>,
    pub all: Vec<Part>,
}

/// Which print it is: its file, and how long it had run when.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub file: String,
    pub ran: Option<Duration>,
    pub at: Instant,
}

/// How far two readings of one print's start may lie apart: an answer that
/// was long on its way.
const APART: Duration = Duration::from_secs(12);

impl Job {
    /// Whether `later` may be the same print, however long this program or
    /// this computer slept meanwhile: its clock did not go back.
    pub fn may_be(&self, later: &Self) -> bool {
        self.file == later.file
            && match (self.ran, later.ran) {
                (Some(then), Some(now)) => now + APART >= then,
                (then, now) => then == now,
            }
    }

    /// Whether `later` is the same print and not the same file once more.
    pub fn is(&self, later: &Self) -> bool {
        if self.file != later.file {
            return false;
        }
        let (Some(then), Some(now)) = (self.ran, later.ran) else {
            return self.ran == later.ran;
        };
        // The clock of a print runs on while it is paused (Klipper's
        // `total_duration`), so it is as old as it was and the time since.
        let expected = then + later.at.saturating_duration_since(self.at);
        expected.abs_diff(now) <= APART
    }
}

/// Why nothing can be skipped.
#[derive(Clone, Debug, PartialEq)]
pub struct Cannot {
    /// The HTTP status and the word the apps know it by.
    pub status: u16,
    pub code: &'static str,
    pub message: String,
}

impl Cannot {
    pub fn new(status: u16, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
        }
    }
}

/// Why a printer that was to skip something did not say it did.
#[derive(Clone, Debug, PartialEq)]
pub enum Unskipped {
    /// It was not told, or refused: nothing comes of it.
    Not(String),
    /// Told, or on the way: it may still happen, much later even.
    Unclear(String),
}

/// What a reading says of it in passing.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum Skipping {
    /// Nothing prints, or this kind of printer has no such thing.
    #[default]
    Not,
    Cannot(Cannot),
    Can {
        total: usize,
        skipped: usize,
    },
}

/// SkipObjects.hpp `Msg`.
pub const LABELS_OFF: &str = "This print was sliced without object labels, so its objects can't be skipped. Turn on \"Exclude objects\" (Klipper) or \"Label objects\" when slicing.";
const NO_MODULE: &str =
    "This printer can't skip objects: its Klipper configuration has no [exclude_object] section.";
pub const NOT_KLIPPER: &str = "Objects can't be skipped on this printer from here.";

pub fn unsupported(message: &str) -> Cannot {
    Cannot::new(501, "unsupported", message)
}

/// More than any print has: such a list is not worth keeping.
const MOST: usize = 4096;
/// The corners of an outline that are drawn.
const CORNERS: usize = 1024;

fn point(value: &Value) -> Option<Point> {
    let at = |i: usize| value.get(i)?.as_f64().filter(|n| n.is_finite());
    Some([at(0)?, at(1)?])
}

/// The middle of an outline's box.
pub fn middle(outline: &[Point]) -> Option<Point> {
    let first = *outline.first()?;
    let (low, high) = outline.iter().fold((first, first), |(low, high), p| {
        (
            [low[0].min(p[0]), low[1].min(p[1])],
            [high[0].max(p[0]), high[1].max(p[1])],
        )
    });
    Some([(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0])
}

/// Klipper compares names in capitals.
pub fn same(one: &str, other: &str) -> bool {
    one.eq_ignore_ascii_case(other)
}

/// Klipper's `exclude_object` (`parse_status`). Without the module the
/// object is left out of the answer, null, or empty.
fn klipper_all(status: &Value) -> Result<Vec<Part>, Cannot> {
    let said = &status["exclude_object"];
    let objects = (said["objects"].as_array()).ok_or_else(|| unsupported(NO_MODULE))?;
    if objects.len() > MOST {
        return Err(Cannot::new(
            502,
            "printer_error",
            "The printer lists more objects than can be shown.",
        ));
    }
    let gone: Vec<&str> = (said["excluded_objects"].as_array().into_iter().flatten())
        .filter_map(Value::as_str)
        .collect();
    let current = said["current_object"].as_str().unwrap_or_default();
    Ok((objects.iter())
        .filter_map(|object| {
            let id = object["name"].as_str().filter(|id| !id.is_empty())?;
            let corners = object["polygon"].as_array().map_or(&[][..], Vec::as_slice);
            Some(Part {
                id: id.to_owned(),
                name: None,
                center: point(&object["center"]),
                outline: match corners.len() <= CORNERS {
                    true => corners.iter().filter_map(point).collect(),
                    false => Vec::new(),
                },
                skipped: gone.iter().any(|gone| same(gone, id)),
                current: same(current, id),
            })
        })
        .collect())
}

/// What a printing Klipper's state says of it, for the printer's row.
pub fn klipper_skipping(status: &Value) -> Skipping {
    match klipper_all(status) {
        Err(cannot) => Skipping::Cannot(cannot),
        Ok(all) if all.is_empty() => Skipping::Cannot(Cannot::new(409, "labels_off", LABELS_OFF)),
        Ok(all) => Skipping::Can {
            total: all.len(),
            skipped: all.iter().filter(|part| part.skipped).count(),
        },
    }
}

/// What a Klipper is asked for its objects (`read_printer`), and its answer.
pub const KLIPPER_QUERY: &str =
    "printer/objects/query?print_stats&exclude_object&toolhead=axis_minimum,axis_maximum";

pub fn klipper_parts(status: &Value, at: Instant) -> Result<Parts, Cannot> {
    let stats = &status["print_stats"];
    let state = stats["state"].as_str().ok_or_else(|| {
        Cannot::new(
            502,
            "printer_error",
            "The printer did not say what it is doing.",
        )
    })?;
    let axes = &status["toolhead"];
    let ran = (stats["total_duration"].as_f64())
        .and_then(|seconds| Duration::try_from_secs_f64(seconds).ok());
    Ok(Parts {
        source: "moonraker",
        printing: matches!(state, "printing" | "paused"),
        job: Job {
            file: stats["filename"].as_str().unwrap_or_default().to_owned(),
            ran,
            at,
        },
        bed: (point(&axes["axis_minimum"]).zip(point(&axes["axis_maximum"])))
            .filter(|(low, high)| high[0] > low[0] && high[1] > low[1])
            .map(|(low, high)| [low, high]),
        all: klipper_all(status)?,
    })
}

/// The G-code that skips them. A name Klipper's own reading of a line would
/// take apart is refused: it would skip something else, or nothing.
pub fn klipper_script(ids: &[String]) -> Result<String, String> {
    let plain = |id: &String| {
        !id.is_empty()
            && !id.contains(|c: char| {
                c.is_whitespace()
                    || c.is_control()
                    || matches!(c, ';' | '#' | '*' | '"' | '\'' | '\\')
            })
    };
    if ids.is_empty() || !ids.iter().all(plain) {
        return Err("The printer cannot be told that object's name.".into());
    }
    let lines: Vec<String> = (ids.iter())
        .map(|id| format!("EXCLUDE_OBJECT NAME={id}"))
        .collect();
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn status() -> Value {
        json!({
            "print_stats": { "state": "paused", "filename": "a.gcode", "total_duration": 100.5 },
            "toolhead": { "axis_minimum": [0, -2, 0, 0], "axis_maximum": [270, 270, 270, 0] },
            "exclude_object": {
                "objects": [
                    { "name": "CUBE_ID_0_COPY_0", "center": [10, 20.5], "polygon": [[0, 0], [20, 0], ["x", 1], [20, 41]] },
                    { "name": "CUBE_ID_0_COPY_1" },
                    { "name": "" }, 7,
                ],
                "excluded_objects": ["cube_id_0_copy_1", "OTHER"],
                "current_object": "CUBE_ID_0_COPY_0",
            },
        })
    }

    #[test]
    fn a_klippers_objects_are_read() {
        let parts = klipper_parts(&status(), Instant::now()).unwrap();
        assert!(parts.printing);
        assert_eq!(parts.bed, Some([[0.0, -2.0], [270.0, 270.0]]));
        assert_eq!(parts.all.len(), 2);
        let [one, two] = [&parts.all[0], &parts.all[1]];
        assert_eq!(one.center, Some([10.0, 20.5]));
        assert_eq!(one.outline.len(), 3);
        assert_eq!((one.skipped, one.current), (false, true));
        assert_eq!((two.skipped, two.current), (true, false));
        assert_eq!((two.center, two.outline.len()), (None, 0));
        assert_eq!(
            klipper_skipping(&status()),
            Skipping::Can {
                total: 2,
                skipped: 1
            }
        );
    }

    #[test]
    fn what_a_klipper_without_it_says_is_no_empty_list() {
        for said in [Value::Null, json!({}), json!({ "objects": null })] {
            let mut status = status();
            status["exclude_object"] = said;
            assert_eq!(
                klipper_parts(&status, Instant::now()).unwrap_err().status,
                501
            );
        }
        let mut unlabelled = status();
        unlabelled["exclude_object"]["objects"] = json!([]);
        assert!(
            matches!(klipper_skipping(&unlabelled), Skipping::Cannot(why) if why.code == "labels_off")
        );
        let mut silent = status();
        silent["print_stats"] = json!({});
        assert_eq!(
            klipper_parts(&silent, Instant::now()).unwrap_err().status,
            502
        );
    }

    #[test]
    fn the_same_file_printed_again_is_another_print() {
        let start = Instant::now();
        let job = |ran: Option<u64>, after: u64| Job {
            file: "a.gcode".into(),
            ran: ran.map(Duration::from_secs),
            at: start + Duration::from_secs(after),
        };
        let first = job(Some(600), 0);
        assert!(first.is(&job(Some(900), 300)));
        assert!(first.is(&job(Some(905), 300)));
        assert!(!first.is(&job(Some(20), 300)));
        // It was looked at when it had just begun, and then begun anew.
        assert!(!job(Some(2), 0).is(&job(Some(30), 300)));
        assert!(!first.is(&job(None, 300)));
        assert!(job(None, 0).is(&job(None, 300)));
        let other = Job {
            file: "b.gcode".into(),
            ..job(Some(900), 300)
        };
        assert!(!first.is(&other));
    }

    #[test]
    fn only_a_name_klipper_reads_as_one_is_sent() {
        let ids = |ids: &[&str]| ids.iter().map(|id| id.to_string()).collect::<Vec<_>>();
        assert_eq!(
            klipper_script(&ids(&["3DBENCHY.STL_ID_0_COPY_0", "WÜRFEL_ID_1_COPY_0"])).unwrap(),
            "EXCLUDE_OBJECT NAME=3DBENCHY.STL_ID_0_COPY_0\nEXCLUDE_OBJECT NAME=WÜRFEL_ID_1_COPY_0"
        );
        for bad in [
            "", "A B", "A\nM112", "A;B", "A#B", "A\"B", "A'B", "A\\B", "A*12",
        ] {
            assert!(klipper_script(&ids(&["GOOD", bad])).is_err(), "{bad:?}");
        }
        assert!(klipper_script(&[]).is_err());
    }
}
