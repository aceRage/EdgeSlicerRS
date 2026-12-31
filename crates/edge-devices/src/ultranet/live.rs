//! What the bridge says of a printer's camera (ULTRANET_BRIDGE.md section
//! 15.1), kept for the page to fetch: the latest JPEG, or the H.264
//! pictures since the last but one that needs no other ("key"), so that a
//! page which fetches every so often misses none and one that comes late
//! begins at a picture it can decode. And the pictures of the plates being
//! printed (section 15.2): asked for once for each job.

use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

/// The largest picture kept, as base64 (a line of the bridge is shorter).
const LARGEST: usize = 6 << 20;
/// The most H.264 kept for one printer: pictures, and base64.
const MOST_UNITS: usize = 600;
const MOST_BYTES: usize = 24 << 20;
/// A page this many pictures behind begins again at the last key one.
const BEHIND: usize = 60;

fn is_base64(text: &str) -> bool {
    text.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b))
}

#[derive(Clone, Debug)]
struct Unit {
    seq: u64,
    key: bool,
    time: i64,
    codec: String,
    data: Arc<str>,
}

/// One printer's camera.
#[derive(Default)]
pub struct Live {
    jpeg: Option<(u64, Arc<str>)>,
    units: VecDeque<Unit>,
    bytes: usize,
    /// `camera_state`: "playing", "waiting" or "ended", and its sentence.
    state: Option<(String, String)>,
}

impl Live {
    /// A `camera_frame`: kept if it is a JPEG (base64 of FF D8 FF begins
    /// "/9j/") or H.264 this app can hand on, whatever else it says.
    pub fn frame(&mut self, p: &Value) {
        let seq = p["seq"].as_u64().unwrap_or(0);
        if let Some(jpeg) = p["jpeg"].as_str() {
            if jpeg.starts_with("/9j/") && jpeg.len() <= LARGEST && is_base64(jpeg) {
                self.jpeg = Some((seq, jpeg.into()));
            }
            return;
        }
        let Some(data) = p["h264"].as_str() else {
            return;
        };
        // Annex B: base64 of 00 00 00 01 or 00 00 01.
        if !data.starts_with("AAAA") && !data.starts_with("AAAB")
            || data.len() > LARGEST
            || !is_base64(data)
        {
            return;
        }
        let key = p["key"] == json!(true);
        let codec = p["codec"].as_str().unwrap_or_default();
        if key && !(codec.starts_with("avc1.") && codec.len() == 11 && codec.is_ascii()) {
            return;
        }
        // One missed: nothing up to the next key picture can be shown.
        if !key && self.units.back().is_none_or(|last| last.seq + 1 != seq) {
            return;
        }
        if key {
            // From the last key picture on, and this one.
            let from = (self.units.iter().rposition(|u| u.key)).unwrap_or(0);
            for old in self.units.drain(..from) {
                self.bytes -= old.data.len();
            }
        }
        if self.units.len() >= MOST_UNITS || self.bytes + data.len() > MOST_BYTES {
            self.units.clear();
            self.bytes = 0;
            if !key {
                return;
            }
        }
        self.bytes += data.len();
        self.units.push_back(Unit {
            seq,
            key,
            time: p["time"].as_i64().unwrap_or(0),
            codec: codec.to_owned(),
            data: data.into(),
        });
    }

    pub fn said(&mut self, state: &str, said: String) {
        self.state = Some((state.to_owned(), said));
    }

    pub fn state(&self) -> Option<&(String, String)> {
        self.state.as_ref()
    }

    pub fn jpeg(&self) -> Option<(u64, Arc<str>)> {
        self.jpeg.clone()
    }

    /// The H.264 after `after`, the page's last picture: from the last key
    /// picture where that cannot be gone on from, or is long ago.
    pub fn units(&self, after: Option<u64>) -> Value {
        let next = after
            .and_then(|after| self.units.iter().position(|u| u.seq == after))
            .map(|at| at + 1)
            .filter(|from| self.units.len() - from <= BEHIND);
        let from = next
            .or_else(|| self.units.iter().rposition(|u| u.key))
            .unwrap_or(0);
        Value::from_iter(self.units.iter().skip(from).map(|u| {
            json!({ "seq": u.seq, "key": u.key, "time": u.time, "codec": u.codec, "h264": &*u.data })
        }))
    }
}

/// The job a picture is of, as the printer reports it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Job {
    pub subtask: String,
    pub gcode_file: String,
    pub id: String,
}

impl Job {
    /// The plate its G-code names ("/data/Metadata/plate_2.gcode").
    pub(super) fn plate(&self) -> Option<u32> {
        let name = self.gcode_file.rsplit('/').next()?;
        name.strip_prefix("plate_")?
            .strip_suffix(".gcode")?
            .parse()
            .ok()
    }
}

/// How often a picture is asked for that could not be had just then.
const TRIES: u32 = 3;

#[derive(Default)]
struct Plate {
    job: Job,
    picture: Option<(u64, Arc<str>)>,
    tries: u32,
    next: Option<Instant>,
    asking: bool,
}

/// The picture of a plate this app sent.
struct Sent {
    name: String,
    plate: u32,
    picture: (u64, Arc<str>),
}

/// The pictures of the plates being printed, by printer.
#[derive(Default)]
pub struct Plates {
    count: u64,
    known: HashMap<String, Plate>,
    sent: HashMap<String, Sent>,
}

impl Plates {
    fn number(&mut self) -> u64 {
        self.count += 1;
        self.count
    }

    /// This app sent plate `plate` as `name`, `png` (base64) its picture.
    pub fn sent(&mut self, dev_id: &str, name: &str, plate: u32, png: String) {
        let picture = (self.number(), png.into());
        let sent = Sent {
            name: name.to_owned(),
            plate,
            picture,
        };
        self.sent.insert(dev_id.to_owned(), sent);
    }

    /// The number of the job's picture where this app sent it.
    pub fn sent_of(&self, dev_id: &str, job: &Job) -> Option<u64> {
        let sent = self.sent.get(dev_id)?;
        (sent.name == job.subtask && job.plate().is_none_or(|plate| plate == sent.plate))
            .then_some(sent.picture.0)
    }

    /// The number of the job's picture, if there is one; and whether the
    /// printer is to be asked for it now.
    pub fn of(&mut self, dev_id: &str, job: &Job, now: Instant) -> (Option<u64>, bool) {
        if let Some(number) = self.sent_of(dev_id, job) {
            return (Some(number), false);
        }
        if job.subtask.is_empty() && job.gcode_file.is_empty() {
            return (None, false);
        }
        let known = self.known.entry(dev_id.to_owned()).or_default();
        if known.job != *job {
            *known = Plate {
                job: job.clone(),
                ..Plate::default()
            };
        }
        let ask = known.picture.is_none()
            && !known.asking
            && known.tries < TRIES
            && known.next.is_none_or(|next| now >= next);
        if ask {
            known.asking = true;
            known.tries += 1;
        }
        (known.picture.as_ref().map(|p| p.0), ask)
    }

    /// The bridge's answer for `job`: a picture, none (`ret` 1), or not
    /// now (asked again `again` later, a few times).
    pub fn answered(
        &mut self,
        dev_id: &str,
        job: &Job,
        answer: Result<Value, String>,
        again: Duration,
    ) {
        let number = self.number();
        let Some(known) = self.known.get_mut(dev_id).filter(|k| k.job == *job) else {
            return;
        };
        known.asking = false;
        let answer = answer.unwrap_or_default();
        match (answer["ret"].as_i64(), answer["png"].as_str()) {
            // base64 of a PNG's first eight bytes.
            (Some(0), Some(png))
                if png.starts_with("iVBORw0KGg") && png.len() <= LARGEST && is_base64(png) =>
            {
                known.picture = Some((number, png.into()));
            }
            (Some(0 | 1), _) => known.tries = TRIES,
            _ => known.next = Some(Instant::now() + again),
        }
    }

    /// Picture `number` of the printer.
    pub fn picture(&self, dev_id: &str, number: u64) -> Option<Arc<str>> {
        let sent = self.sent.get(dev_id).map(|sent| &sent.picture);
        let known = self.known.get(dev_id).and_then(|k| k.picture.as_ref());
        [sent, known]
            .into_iter()
            .flatten()
            .find(|(n, _)| *n == number)
            .map(|(_, png)| png.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(seq: u64, key: bool) -> Value {
        json!({ "seq": seq, "key": key, "time": seq * 1000, "codec": if key { "avc1.64001e" } else { "" }, "h264": "AAAAAWg=" })
    }

    fn seqs(units: &Value) -> Vec<u64> {
        (units.as_array().unwrap().iter())
            .map(|u| u["seq"].as_u64().unwrap())
            .collect()
    }

    #[test]
    fn a_page_gets_every_picture_after_its_last_or_begins_at_a_key_one() {
        let mut live = Live::default();
        // Nothing before the first key picture.
        live.frame(&unit(1, false));
        assert_eq!(seqs(&live.units(None)), [0u64; 0]);
        for seq in 2..=7 {
            live.frame(&unit(seq, seq == 2 || seq == 6));
        }
        assert_eq!(seqs(&live.units(None)), [6, 7]);
        // The tail before the last key picture is not lost.
        assert_eq!(seqs(&live.units(Some(4))), [5, 6, 7]);
        assert_eq!(seqs(&live.units(Some(7))), [0u64; 0]);
        // One missing: none until the next key one; the gone are gone.
        live.frame(&unit(9, false));
        live.frame(&unit(10, true));
        assert_eq!(seqs(&live.units(Some(7))), [10]);
        assert_eq!(seqs(&live.units(Some(3))), [10]);
        // Far behind: from the last key one.
        for seq in 11..=90 {
            live.frame(&unit(seq, seq == 85));
        }
        assert_eq!(live.units(Some(10))[0]["seq"], 85);
        assert!(live.units.len() <= 81);
    }

    #[test]
    fn what_is_not_a_picture_is_never_kept() {
        let mut live = Live::default();
        for bad in [
            json!({ "seq": 1, "jpeg": "PGh0bWw+" }),
            json!({ "seq": 1, "jpeg": "/9j/\"onload" }),
            json!({ "seq": 1, "key": true, "codec": "avc1.64001e", "h264": "PGh0bWw+" }),
            json!({ "seq": 1, "key": true, "codec": "text/html", "h264": "AAAAAWg=" }),
        ] {
            live.frame(&bad);
        }
        assert!(live.jpeg().is_none() && live.units.is_empty());
        // A picture larger than all that is kept makes room.
        for seq in 1..=(MOST_UNITS as u64 + 5) {
            live.frame(&unit(seq, seq == 1));
        }
        assert!(live.units.is_empty() && live.bytes == 0);
    }

    fn job(subtask: &str, plate: u32) -> Job {
        Job {
            subtask: subtask.into(),
            gcode_file: format!("/data/Metadata/plate_{plate}.gcode"),
            id: "0".into(),
        }
    }

    #[test]
    fn a_job_s_picture_is_asked_for_once_and_a_few_times_when_it_could_not_be_had() {
        let (mut plates, now) = (Plates::default(), Instant::now());
        let png = || Ok(json!({ "ret": 0, "png": "iVBORw0KGgo=" }));
        let cube = job("cube", 1);
        assert_eq!(plates.of("P", &Job::default(), now), (None, false));
        assert_eq!(plates.of("P", &cube, now), (None, true));
        assert_eq!(plates.of("P", &cube, now), (None, false));
        plates.answered("P", &cube, png(), Duration::ZERO);
        let (Some(number), false) = plates.of("P", &cube, now) else {
            panic!("no picture")
        };
        assert_eq!(&*plates.picture("P", number).unwrap(), "iVBORw0KGgo=");
        assert!(plates.picture("Q", number).is_none());
        // Another job: asked; an answer for the one before is not its.
        assert_eq!(plates.of("P", &job("boat", 1), now), (None, true));
        plates.answered("P", &cube, png(), Duration::ZERO);
        assert_eq!(plates.of("P", &job("boat", 1), now), (None, false));
        // None: not asked again.
        plates.answered(
            "P",
            &job("boat", 1),
            Ok(json!({ "ret": 1 })),
            Duration::ZERO,
        );
        assert_eq!(plates.of("P", &job("boat", 1), now), (None, false));
        // Not now: three times in all, each a while after.
        let later = now + Duration::from_secs(3600);
        for n in 1..=TRIES {
            assert!(plates.of("P", &cube, later).1, "{n}");
            plates.answered("P", &cube, Err("late".into()), Duration::from_secs(60));
            assert!(!plates.of("P", &cube, now).1);
        }
        assert!(!plates.of("P", &cube, later).1);
    }

    #[test]
    fn a_plate_this_app_sent_has_its_picture_without_the_printer() {
        let (mut plates, now) = (Plates::default(), Instant::now());
        plates.sent("P", "cube", 2, "iVBORw0KGgo=".into());
        let (Some(first), false) = plates.of("P", &job("cube", 2), now) else {
            panic!("no picture")
        };
        // Sent again: a new picture. Another plate of the same name: asked.
        plates.sent("P", "cube", 2, "iVBORw0KGgoA".into());
        assert_ne!(plates.of("P", &job("cube", 2), now).0, Some(first));
        assert_eq!(plates.of("P", &job("cube", 1), now), (None, true));
        assert_eq!(plates.of("Q", &job("cube", 2), now), (None, true));
    }
}
