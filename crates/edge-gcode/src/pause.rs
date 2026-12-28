//! The wait of consistent layer time (`consistent_layer_time_wait`): a
//! layer still short of the time all the layers are to take ends with the
//! head pulled back, lifted and parked off the print while the rest of the
//! time runs out, and brought back.
//!
//! Ported from the reference's GCode/MinLayerTimePause.cpp (where the head
//! parks and how long it waits), GCodeWriter.cpp `park_and_return` (the
//! moves) and GCode.cpp `min_layer_time_pause_block` (when): the block is
//! laid out with the layer and kept, with its wait, or dropped once the
//! layer's time is known, as the reference's CoolingBuffer keeps or drops
//! it. The names are those of the minimum layer time pause it was first
//! made for, which the reference has taken out.

/// What the head parks clear of, in bed coordinates (mm), each a box as
/// min x, min y, max x, max y.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sites {
    /// The box round the printable area, and the area's corners where it
    /// is a polygon of three or more.
    pub bed: Option<[f64; 4]>,
    pub bed_outline: Vec<[f64; 2]>,
    /// Every copy's footprint.
    pub objects: Vec<[f64; 4]>,
    /// The prime tower's, brim included.
    pub tower: Option<[f64; 4]>,
    /// The box round `bed_exclude_area`.
    pub exclusions: Vec<[f64; 4]>,
}

/// The reference's `EPSILON` (libslic3r.h).
const EPSILON: f64 = 1e-4;
/// Clearance kept from objects, the prime tower and excluded areas, and
/// from the bed's edge.
const OBJECT_MARGIN: f64 = 10.0;
const EDGE_MARGIN: f64 = 5.0;
/// A shortfall below this many seconds is not worth stopping for.
pub(crate) const MIN_PAUSE_S: f32 = 0.5;

/// The markers the block is laid out between until it is kept or
/// dropped; none reaches the file.
pub(crate) const START: &[u8] = b";_MIN_LAYER_TIME_PAUSE_START ";
pub(crate) const DWELL: &[u8] = b";_MIN_LAYER_TIME_PAUSE_DWELL";
pub(crate) const END: &[u8] = b";_MIN_LAYER_TIME_PAUSE_END\n";

fn inflated(b: [f64; 4], by: f64) -> [f64; 4] {
    [b[0] - by, b[1] - by, b[2] + by, b[3] + by]
}

fn contains(b: [f64; 4], p: [f64; 2]) -> bool {
    p[0] >= b[0] && p[0] <= b[2] && p[1] >= b[1] && p[1] <= b[3]
}

fn centre(b: [f64; 4]) -> [f64; 2] {
    [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0]
}

fn merged(a: Option<[f64; 4]>, b: [f64; 4]) -> [f64; 4] {
    match a {
        None => b,
        Some(a) => [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ],
    }
}

/// The four corners and the four middles of the sides of `b`.
fn ring(b: [f64; 4]) -> Vec<[f64; 2]> {
    let c = centre(b);
    vec![
        [b[0], b[1]],
        [b[2], b[1]],
        [b[2], b[3]],
        [b[0], b[3]],
        [c[0], b[1]],
        [b[2], c[1]],
        [c[0], b[3]],
        [b[0], c[1]],
    ]
}

/// Whether `p` is inside the polygon through `points` (crossing count).
pub(crate) fn inside(points: &[[f64; 2]], p: [f64; 2]) -> bool {
    let mut odd = false;
    let mut j = points.len() - 1;
    for i in 0..points.len() {
        let (a, b) = (points[i], points[j]);
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            odd = !odd;
        }
        j = i;
    }
    odd
}

impl Sites {
    pub(crate) fn on_bed(&self, p: [f64; 2]) -> bool {
        let Some(bed) = self.bed else {
            return false;
        };
        contains(inflated(bed, -EDGE_MARGIN), p)
            && (self.bed_outline.len() < 3 || inside(&self.bed_outline, p))
    }

    /// Usable for a park: on the bed, clear of the excluded areas, the
    /// objects and the tower. (The reference also asks whether the tool
    /// in use reaches it, on printers whose tools each reach part of the
    /// bed, `extruder_printable_area`; on every printer this engine
    /// writes for, each reaches all of it.)
    fn free(&self, p: [f64; 2]) -> bool {
        self.on_bed(p)
            && !(self.exclusions.iter()).any(|b| contains(inflated(*b, OBJECT_MARGIN * 0.5), p))
            && !(self.objects.iter()).any(|b| contains(inflated(*b, OBJECT_MARGIN - EPSILON), p))
            && !self
                .tower
                .is_some_and(|b| contains(inflated(b, OBJECT_MARGIN - EPSILON), p))
    }

    /// The free one of `candidates` nearest `from`, the first of any
    /// equally near.
    fn nearest_free(&self, candidates: &[[f64; 2]], from: [f64; 2]) -> Option<[f64; 2]> {
        let mut best = None;
        let mut best_d2 = f64::MAX;
        for &p in candidates {
            if self.free(p) {
                let d2 = (p[0] - from[0]).powi(2) + (p[1] - from[1]).powi(2);
                if d2 < best_d2 - EPSILON {
                    best_d2 = d2;
                    best = Some(p);
                }
            }
        }
        best
    }

    /// Where to park, from `from`: the nearest free edge or corner of the
    /// bed, or failing that a strip just beside the print. None where no
    /// free spot is found (`park_point`).
    pub fn park_point(&self, from: [f64; 2]) -> Option<[f64; 2]> {
        let inner = inflated(self.bed?, -EDGE_MARGIN);
        let mut print: Option<[f64; 4]> = None;
        for b in &self.objects {
            print = Some(merged(print, *b));
        }
        if let Some(tower) = self.tower {
            print = Some(merged(print, tower));
        }
        let mut candidates = ring(inner);
        let Some(print) = print else {
            return self.nearest_free(&candidates, from);
        };
        let c = centre(print);
        let around = inflated(print, OBJECT_MARGIN);
        candidates.extend([
            [c[0], inner[1]],
            [c[0], inner[3]],
            [inner[0], c[1]],
            [inner[2], c[1]],
        ]);
        let beside = [
            [c[0], around[1]],
            [c[0], around[3]],
            [around[0], c[1]],
            [around[2], c[1]],
        ];
        self.nearest_free(&candidates, from)
            .or_else(|| self.nearest_free(&beside, from))
    }

    /// Where the head waits object by object: 10 mm off a corner or the
    /// middle of a side of the copy being printed, the nearest of those the
    /// head has room at beside the other copies and their `towers`, else the
    /// one furthest from them (`wait_point_beside`).
    pub fn beside(
        &self,
        copy: usize,
        towers: &[[f64; 4]],
        room: f64,
        from: [f64; 2],
    ) -> Option<[f64; 2]> {
        let around = ring(inflated(*self.objects.get(copy)?, OBJECT_MARGIN));
        let others = (self.objects.iter().enumerate())
            .filter(|(at, _)| *at != copy)
            .map(|(_, object)| object)
            .chain(towers);
        let off = |p: [f64; 2], b: &[f64; 4]| {
            (p[0] - p[0].clamp(b[0], b[2])).hypot(p[1] - p[1].clamp(b[1], b[3]))
        };
        let clearance = |p: [f64; 2]| (others.clone().map(|b| off(p, b))).fold(f64::MAX, f64::min);
        let mut clear = Vec::new();
        let mut furthest = None;
        let mut most = -1.0;
        for p in around {
            let own = clearance(p);
            if own >= room {
                clear.push(p);
            }
            if own > most + EPSILON && self.free(p) {
                (furthest, most) = (Some(p), own);
            }
        }
        self.nearest_free(&clear, from).or(furthest)
    }

    /// Over the middle of the prime tower, where the head can wait for a
    /// layer on what is printed to be thrown away (`tower_wait_point`).
    pub fn over_tower(&self) -> Option<[f64; 2]> {
        self.tower.map(centre).filter(|at| self.on_bed(*at))
    }
}

/// The target as the block carries it: written to three places and read
/// back in single precision, as the reference's CoolingBuffer has it.
pub(crate) fn target_as_read(target: f64) -> f32 {
    format!("{target:.3}").parse().unwrap_or(0.0)
}

/// The wait of a layer brought to one time (`wait_gcode`), as long as is
/// said.
pub(crate) fn wait(seconds: f64) -> String {
    let ms = (seconds.max(0.0) * 1000.0).round() as i64;
    let said = format!(";CONSISTENT_LAYER_TIME_WAIT {:.2}s\n", ms as f64 / 1000.0);
    if ms > 0 {
        format!("{said}G4 P{ms}\n")
    } else {
        said
    }
}

/// Where a wait over the tower that is there for the time its loops take
/// goes slowly to and fro: from where the head is, `reach` mm along X at
/// most, both in mm, at `fastest` mm/s at most (`ShuttleSpan`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shuttle {
    pub from: [f64; 2],
    pub reach: f64,
    pub fastest: f64,
}

impl Shuttle {
    /// The rest of the wait's line in the block laid out.
    pub(crate) fn said(self) -> String {
        let [x, y] = self.from;
        format!(" {x:.3} {y:.3} {:.3} {:.3}", self.reach, self.fastest)
    }

    /// Out of the block laid out in `text`; none where the head stands.
    pub(crate) fn read(text: &[u8]) -> Option<Self> {
        let line = &text[crate::find(text, DWELL)? + DWELL.len()..];
        let line = std::str::from_utf8(line.split(|byte| *byte == b'\n').next()?).ok()?;
        let mut words = line.split_whitespace().map(|word| word.parse().ok());
        let mut next = || words.next().flatten();
        Some(Self {
            from: [next()?, next()?],
            reach: next()?,
            fastest: next()?,
        })
    }

    /// The travel for a wait of `seconds`: to and fro in an even number of
    /// ways, 20 at most, over a shorter stretch where it would otherwise be
    /// too fast. None where there is no room for it (`shuttle_wait_gcode`).
    pub(crate) fn wait(self, seconds: f64) -> Option<String> {
        Some(Self::comment(seconds) + &self.moves(seconds)?)
    }

    fn comment(seconds: f64) -> String {
        format!(";CONSISTENT_LAYER_TIME_WAIT {seconds:.2}s (travel over the prime tower)\n")
    }

    /// The moves alone (`shuttle_moves`).
    fn moves(self, seconds: f64) -> Option<String> {
        let fastest = self.fastest.max(1.0);
        let length = self.reach.min(seconds.max(0.0) * fastest / 2.0);
        if seconds <= 0.0 || length < 1.0 {
            return None;
        }
        // In single precision, as there.
        let pairs = (seconds as f32 * fastest as f32 / (2.0 * length as f32)).floor();
        let ways = (2 * pairs as usize).clamp(2, 20);
        let feedrate = (ways as f64 * length / seconds * 60.0).round().max(1.0);
        let [x, y] = self.from;
        let mut text = String::new();
        for way in 0..ways {
            let to = if way % 2 == 0 { x + length } else { x };
            text.push_str(&format!("G1 X{to:.3} Y{y:.3} F{feedrate:.0}\n"));
        }
        Some(text)
    }
}

/// The nozzle let cool for the first part of a long wait and heated again
/// for the rest of it, so that it oozes less (`consistent_layer_time_dip`,
/// `Dip`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Dip {
    /// How long before the wait's end it is heated again, and the least
    /// wait it is worth it for, in seconds.
    pub lead: f32,
    pub least: f32,
    /// The lines that set the one temperature and the other.
    pub down: String,
    pub up: String,
}

impl Dip {
    const MARK: &str = " DIP|";

    /// The rest of the wait's line in the block laid out, past the way to
    /// and fro over the tower.
    pub(crate) fn said(&self) -> String {
        let (down, up) = (self.down.trim_end(), self.up.trim_end());
        format!(
            "{}{:.3}|{:.3}|{down}|{up}",
            Self::MARK,
            self.lead,
            self.least
        )
    }

    /// Out of the block laid out in `text`; none where the nozzle is kept
    /// hot.
    fn read(text: &[u8]) -> Option<Self> {
        let line = &text[crate::find(text, DWELL)? + DWELL.len()..];
        let line = std::str::from_utf8(line.split(|byte| *byte == b'\n').next()?).ok()?;
        let mut words = line[line.find(Self::MARK)? + Self::MARK.len()..].split('|');
        Some(Self {
            lead: words.next()?.parse().ok()?,
            least: words.next()?.parse().ok()?,
            down: format!("{}\n", words.next()?),
            up: format!("{}\n", words.next()?),
        })
    }
}

/// What a wait of `seconds` is written as, by what the block in `text` says
/// of it: to and fro over the tower where it `shuttles` and there is room,
/// else standing still, and with the nozzle let cool where that is asked for
/// and the wait is long enough (`wait_dwell_gcode`).
pub(crate) fn waited(text: &[u8], shuttles: bool, seconds: f64) -> String {
    let way = (Shuttle::read(text).filter(|_| shuttles)).filter(|way| way.moves(seconds).is_some());
    let long = seconds as f32;
    let Some(dip) = Dip::read(text).filter(|dip| long >= dip.least && long > dip.lead) else {
        return (way.and_then(|way| way.wait(seconds))).unwrap_or_else(|| wait(seconds));
    };
    let ms = |seconds: f32| (f64::from(seconds) * 1000.0).round() as i64;
    let first = long - dip.lead;
    let whole_ms = ms(long);
    let first_ms = ms(first).clamp(0, whole_ms);
    let part = |seconds: f32, ms: i64| match way.and_then(|way| way.moves(f64::from(seconds))) {
        Some(moves) => moves,
        None if ms > 0 => format!("G4 P{ms}\n"),
        None => String::new(),
    };
    let said = match way {
        Some(_) => Shuttle::comment(seconds),
        None => format!(
            ";CONSISTENT_LAYER_TIME_WAIT {:.2}s\n",
            whole_ms as f64 / 1000.0
        ),
    };
    // The moves before it end first (`M400`), so that the temperature is
    // set when the head is there and not when the line is read.
    format!(
        "{said}M400\n{}{}M400\n{}{}",
        dip.down,
        part(first, first_ms),
        dip.up,
        part(long - first, whole_ms - first_ms)
    )
}

/// `text` with `wait` in the place of the wait's line in its block.
pub(crate) fn with_wait(text: &[u8], wait: &str) -> Option<Vec<u8>> {
    let at = crate::find(text, DWELL)?;
    let end = at + text[at..].iter().position(|byte| *byte == b'\n')? + 1;
    Some([&text[..at], wait.as_bytes(), &text[end..]].concat())
}

/// Keeps or drops the block in `out` (from `start` on): kept with `wait`
/// put in and the feedrate given back after it; dropped without one, with
/// nothing of it left. Returns whether it was kept.
pub(crate) fn settle(out: &mut Vec<u8>, start: usize, wait: Option<&str>) -> bool {
    let find = |from: usize, what: &[u8], out: &[u8]| {
        out[from..]
            .windows(what.len())
            .position(|window| window == what)
            .map(|at| at + from)
    };
    let Some(at) = find(start, START, out) else {
        return false;
    };
    let (Some(dwell_at), Some(end_at)) = (find(at, DWELL, out), find(at, END, out)) else {
        return false;
    };
    let head_end = find(at, b"\n", out).map_or(at, |end| end + 1);
    let header = String::from_utf8_lossy(&out[at + START.len()..head_end]).into_owned();
    // "<target> <feedrate>"
    let feedrate = header.split_whitespace().nth(1).unwrap_or("").to_owned();
    let dwell_end = find(dwell_at, b"\n", out).map_or(end_at, |end| end + 1);
    match wait {
        Some(wait) => {
            let mut kept = Vec::with_capacity(end_at - head_end + wait.len() + 16);
            kept.extend_from_slice(&out[head_end..dwell_at]);
            kept.extend_from_slice(wait.as_bytes());
            kept.extend_from_slice(&out[dwell_end..end_at]);
            if !feedrate.is_empty() {
                kept.extend_from_slice(format!("G1 F{feedrate}\n").as_bytes());
            }
            out.splice(at..end_at + END.len(), kept);
            true
        }
        None => {
            out.drain(at..end_at + END.len());
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The U1's bed with one copy in the middle.
    fn u1(objects: Vec<[f64; 4]>, tower: Option<[f64; 4]>) -> Sites {
        Sites {
            bed: Some([0.5, 1.0, 270.5, 271.0]),
            bed_outline: vec![[0.5, 1.0], [270.5, 1.0], [270.5, 271.0], [0.5, 271.0]],
            objects,
            tower,
            exclusions: Vec::new(),
        }
    }

    /// The figures of the reference's test_min_layer_time_pause.cpp kind: a
    /// copy with another to its right, and a head that needs 40 mm.
    #[test]
    fn by_object_the_head_waits_beside_the_copy_clear_of_the_others() {
        let mut sites = Sites {
            bed: Some([0.0, 0.0, 200.0, 200.0]),
            bed_outline: Vec::new(),
            objects: vec![[90.0, 90.0, 110.0, 110.0], [140.0, 90.0, 160.0, 110.0]],
            tower: None,
            exclusions: Vec::new(),
        };
        // The right side is 20 mm from the other copy: the middle below is
        // 41 mm off it diagonally.
        let from = [111.0, 100.0];
        assert_eq!(sites.beside(0, &[], 0.0, from), Some([120.0, 100.0]));
        assert_eq!(sites.beside(0, &[], 40.0, from), Some([100.0, 80.0]));
        // With no room anywhere the furthest: the first corner of the left.
        assert_eq!(sites.beside(0, &[], 90.0, from), Some([80.0, 80.0]));
        // Another copy's tower counts as the copy does.
        let tower = [[90.0, 40.0, 110.0, 60.0]];
        assert_eq!(sites.beside(0, &tower, 40.0, from), Some([100.0, 120.0]));
        // Off the bed on every side there is nowhere.
        sites.bed = Some([85.0, 85.0, 115.0, 115.0]);
        assert_eq!(sites.beside(0, &[], 0.0, from), None);
        assert_eq!(sites.beside(2, &[], 0.0, from), None);
    }

    #[test]
    fn the_head_parks_at_the_bed_edge_nearest_it_clear_of_the_print() {
        let sites = u1(vec![[105.0, 155.0, 165.0, 195.0]], None);
        // Off the print's right, at the bed's edge level with its middle.
        assert_eq!(sites.park_point([220.0, 175.0]), Some([265.5, 175.0]));
        // Off its back, above its middle.
        assert_eq!(sites.park_point([135.0, 194.0]), Some([135.0, 266.0]));
        // A bed with every spot taken has none.
        let full = u1(vec![[0.0, 0.0, 300.0, 300.0]], None);
        assert_eq!(full.park_point([10.0, 10.0]), None);
    }

    #[test]
    fn the_block_is_kept_with_its_wait_or_goes_without_one() {
        assert_eq!(target_as_read(20.0), 20.0);
        let block = b"G1 X1 Y1 E1\n;_MIN_LAYER_TIME_PAUSE_START 20.000 9634\nG1 E-1.5 F1800\nG1 X5 Y5 F30000\n;_MIN_LAYER_TIME_PAUSE_DWELL\nG1 X1 Y1 F30000\nG1 E1.5 F1800\n;_MIN_LAYER_TIME_PAUSE_END\n;LAYER_CHANGE\n";
        let mut kept = block.to_vec();
        assert!(settle(&mut kept, 0, Some(&wait(10.246))));
        assert_eq!(
            String::from_utf8(kept).unwrap(),
            "G1 X1 Y1 E1\nG1 E-1.5 F1800\nG1 X5 Y5 F30000\n;CONSISTENT_LAYER_TIME_WAIT 10.25s\nG4 P10246\nG1 X1 Y1 F30000\nG1 E1.5 F1800\nG1 F9634\n;LAYER_CHANGE\n"
        );
        let mut dropped = block.to_vec();
        assert!(!settle(&mut dropped, 0, None));
        assert_eq!(
            String::from_utf8(dropped).unwrap(),
            "G1 X1 Y1 E1\n;LAYER_CHANGE\n"
        );
    }

    #[test]
    fn a_long_wait_lets_the_nozzle_cool() {
        // 20 degrees off 220, down at 2 a second and up again at 4: heated
        // 5 s ahead, and not worth it under 30 s.
        let dip = Dip {
            lead: 5.0,
            least: 30.0,
            down: "M104 S200 ; consistent layer time dip\n".into(),
            up: "M104 S220 ; consistent layer time reheat\n".into(),
        };
        let way = Shuttle {
            from: [10.0, 20.0],
            reach: 5.0,
            fastest: 10.0,
        };
        let block = |way: Option<Shuttle>| {
            let way = way.map_or(String::new(), Shuttle::said);
            [
                START,
                b"20 9000\n",
                DWELL,
                way.as_bytes(),
                dip.said().as_bytes(),
                b"\n",
                END,
            ]
            .concat()
        };
        let still = block(None);
        assert_eq!(Dip::read(&still), Some(dip.clone()));
        assert_eq!(Shuttle::read(&still), None);
        assert_eq!(
            waited(&still, false, 40.0),
            ";CONSISTENT_LAYER_TIME_WAIT 40.00s\nM400\n\
             M104 S200 ; consistent layer time dip\nG4 P35000\nM400\n\
             M104 S220 ; consistent layer time reheat\nG4 P5000\n"
        );
        assert_eq!(waited(&still, false, 29.0), wait(29.0));
        // To and fro over the tower for both parts of it.
        let over = block(Some(way));
        assert_eq!(Shuttle::read(&over), Some(way));
        let text = waited(&over, true, 40.0);
        let parts: Vec<&str> = text.split("M400\n").collect();
        assert_eq!(parts.len(), 3);
        assert!(!text.contains("G4"));
        assert_eq!(parts[1].matches("G1 X").count(), 20);
        assert_eq!(parts[2].matches("G1 X").count(), 10);
        assert_eq!(waited(&over, true, 20.0), way.wait(20.0).unwrap());
    }

    #[test]
    fn a_wait_over_the_tower_goes_to_and_fro() {
        let way = Shuttle {
            from: [29.75, 234.75],
            reach: 8.75,
            fastest: 10.0,
        };
        // As the reference has it on a U1: 33.61 s in 20 ways, the most
        // there are, of 8.75 mm.
        let text = way.wait(33.61).unwrap();
        let mut lines = text.lines();
        assert_eq!(
            lines.next(),
            Some(";CONSISTENT_LAYER_TIME_WAIT 33.61s (travel over the prime tower)")
        );
        let lines: Vec<&str> = lines.collect();
        assert_eq!(lines.len(), 20);
        assert_eq!(lines[0], "G1 X38.500 Y234.750 F312");
        assert_eq!(lines[19], "G1 X29.750 Y234.750 F312");
        // A second leaves room for 5 mm out and 5 back at 10 mm/s.
        assert!(way.wait(1.0).unwrap().contains("G1 X34.750 Y234.750 F600"));
        // Under 1 mm it stands.
        assert_eq!(way.wait(0.19), None);
        // Said in the block and read back, and put in the wait's place.
        let block = [
            START,
            b"20.000 9000\nG1 X1\n",
            DWELL,
            way.said().as_bytes(),
            b"\nG1 X2\n",
            END,
        ]
        .concat();
        assert_eq!(Shuttle::read(&block), Some(way));
        let mut out = block.clone();
        assert!(settle(&mut out, 0, Some("wait\n")));
        assert_eq!(out, b"G1 X1\nwait\nG1 X2\nG1 F9000\n");
        let with = with_wait(&block, "wait\n").unwrap();
        assert!(with.ends_with(&[b"G1 X1\nwait\nG1 X2\n", END].concat()));
    }
}
