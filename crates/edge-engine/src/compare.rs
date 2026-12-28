//! Two prints set against each other, layer by layer (libslic3r
//! `SliceCompare`: Snapshot.cpp, Diff.cpp): what of a print is kept for it,
//! which settings, features and layers are not the same, and which lines of
//! a layer.
//!
//! The reference weighs every line as the first filament; here each is
//! weighed as its own.

use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};

use edge_config::Settings;

use super::{Feature, MoveKind, Toolpath};

/// A line laid, seen from above, in mm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Laid {
    pub from: [f32; 2],
    pub to: [f32; 2],
    pub feature: Feature,
}

impl Laid {
    fn length(&self) -> f64 {
        f64::from(self.to[0] - self.from[0]).hypot(f64::from(self.to[1] - self.from[1]))
    }

    fn middle(&self) -> [f64; 2] {
        [0, 1].map(|axis| f64::from(self.from[axis] + self.to[axis]) / 2.0)
    }

    /// Its ends to a hundredth of a millimetre, whichever way it was laid.
    fn key(&self) -> [i64; 4] {
        let near = |at: [f32; 2]| at.map(|value| (f64::from(value) * 100.0).round() as i64);
        let (from, to) = (near(self.from), near(self.to));
        let ([a, b], [c, d]) = if to < from { (to, from) } else { (from, to) };
        [a, b, c, d]
    }
}

/// What a print spends on something: the seconds its lines take at the
/// speeds they are written with, and the filament in them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spent {
    pub seconds: f64,
    pub mm: f64,
    pub grams: f64,
}

impl Spent {
    fn add(&mut self, other: Spent) {
        self.seconds += other.seconds;
        self.mm += other.mm;
        self.grams += other.grams;
    }
}

/// The lines laid at one height.
#[derive(Clone, Debug, Default)]
pub struct Height {
    pub z: f32,
    pub spent: BTreeMap<Feature, Spent>,
    pub lines: Vec<Laid>,
    /// Which centimetres of the bed a line of it starts or ends in.
    cells: BTreeSet<[i16; 2]>,
    /// The low corner of all its lines and the high one.
    pub reach: Option<[[f32; 2]; 2]>,
}

impl Height {
    pub fn all(&self) -> Spent {
        let mut all = Spent::default();
        self.spent.values().for_each(|spent| all.add(*spent));
        all
    }

    fn supported(&self) -> f64 {
        [Feature::Support, Feature::SupportInterface]
            .iter()
            .filter_map(|feature| Some(self.spent.get(feature)?.seconds))
            .sum()
    }

    /// How much of the bed under the two is under both, from 0 to 1; 1
    /// where one of them has nothing to say.
    fn overlap(&self, other: &Height) -> f64 {
        if self.cells.is_empty() || other.cells.is_empty() {
            return 1.0;
        }
        let both = self.cells.intersection(&other.cells).count();
        both as f64 / (self.cells.len() + other.cells.len() - both) as f64
    }
}

/// What is kept of a print to be set against another.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    /// What it was sliced with, as its G-code has it.
    pub settings: BTreeMap<String, String>,
    pub seconds: f64,
    pub filament: Spent,
    /// The fastest of its moves, in mm/s.
    pub fastest: f64,
    /// By the height in hundredths of a millimetre.
    pub heights: BTreeMap<i32, Height>,
}

impl Snapshot {
    /// Of a print read from its G-code, which takes `seconds`.
    pub fn of(made: &Toolpath, gcode: &[u8], settings: &Settings, seconds: f64) -> Self {
        let list = |key: &str| settings.floats(key).ok().flatten().unwrap_or_default();
        let (diameters, densities) = (list("filament_diameter"), list("filament_density"));
        // Grams in a millimetre of a filament.
        let weight = |filament: u8| {
            let slot = usize::from(filament).saturating_sub(1);
            let of = |list: &[Option<f64>], usual: f64| {
                (list.get(slot).or(list.first()).copied().flatten()).unwrap_or(usual)
            };
            let radius = of(&diameters, 1.75) / 2.0;
            std::f64::consts::PI * radius * radius * of(&densities, 1.24) * 1e-3
        };
        let mut out = Self {
            settings: written(gcode),
            seconds,
            ..Self::default()
        };
        let mut before: Option<[f32; 3]> = None;
        for (step, laid) in made.moves.iter().zip(&made.laid) {
            out.fastest = out.fastest.max(f64::from(step.feedrate));
            let from = before.replace(step.to);
            let (Some(from), true) = (from, step.kind == MoveKind::Extrude && *laid > 0.0) else {
                continue;
            };
            let line = Laid {
                from: [from[0], from[1]],
                to: [step.to[0], step.to[1]],
                feature: step.feature,
            };
            let mm = f64::from(*laid);
            let speed = f64::from(step.feedrate);
            let spent = Spent {
                seconds: if speed > 0.0 {
                    line.length() / speed
                } else {
                    0.0
                },
                mm,
                grams: mm * weight(step.filament),
            };
            out.filament.add(spent);
            let key = (f64::from(step.to[2]) * 100.0).round() as i32;
            let height = out.heights.entry(key).or_insert_with(|| Height {
                z: step.to[2],
                ..Height::default()
            });
            height.spent.entry(step.feature).or_default().add(spent);
            for at in [line.from, line.to] {
                height
                    .cells
                    .insert(at.map(|value| (value / 10.0).floor() as i16));
                let [low, high] = height.reach.get_or_insert([at, at]);
                for axis in 0..2 {
                    low[axis] = low[axis].min(at[axis]);
                    high[axis] = high[axis].max(at[axis]);
                }
            }
            height.lines.push(line);
        }
        out
    }
}

/// The settings a G-code file says it was sliced with, as it writes them:
/// those of its block, else (PrusaSlicer) those among its first and its last
/// 400 lines.
fn written(gcode: &[u8]) -> BTreeMap<String, String> {
    const ENDS: usize = 400;
    let pair = |line: &[u8]| {
        let line = String::from_utf8_lossy(line);
        let (key, value) = line.trim_start().strip_prefix(';')?.split_once('=')?;
        let key = key.trim();
        (!key.is_empty() && !key.contains([' ', '\t']))
            .then(|| (key.to_owned(), value.trim().to_owned()))
    };
    let holds = |line: &[u8], text: &[u8]| line.windows(text.len()).any(|part| part == text);
    let mut out = BTreeMap::new();
    let (mut first, mut last) = (Vec::new(), VecDeque::new());
    let (mut found, mut within) = (false, false);
    for line in gcode.split(|byte| *byte == b'\n') {
        let comment = line.first() == Some(&b';');
        if comment && holds(line, b"CONFIG_BLOCK_START") {
            (found, within) = (true, true);
        } else if comment && holds(line, b"CONFIG_BLOCK_END") {
            within = false;
        } else if within {
            out.extend(pair(line));
        } else if !found {
            if first.len() < ENDS {
                first.push(line);
            }
            last.push_back(line);
            if last.len() > ENDS {
                last.pop_front();
            }
        }
    }
    if !found {
        out.extend(first.into_iter().chain(last).filter_map(pair));
    }
    out
}

/// Whether a setting says which preset or which printer it was, not how the
/// print is made.
fn passed_over(key: &str) -> bool {
    matches!(
        key,
        "filename"
            | "preset_name"
            | "preset_names"
            | "printer_settings_id"
            | "print_settings_id"
            | "filament_settings_id"
            | "different_settings_to_system"
            | "profile_vendor_versions"
            | "flashforge_serial_number"
    ) || key.starts_with("print_host")
        || key.starts_with("printhost_")
}

/// The settings that are not the same in both, with what each says; empty
/// where one does not have it.
pub fn settings_apart<'a>(a: &'a Snapshot, b: &'a Snapshot) -> Vec<[&'a str; 3]> {
    let keys: BTreeSet<&String> = a.settings.keys().chain(b.settings.keys()).collect();
    (keys.into_iter())
        .filter(|key| !passed_over(key) && a.settings.get(*key) != b.settings.get(*key))
        .map(|key| {
            let of = |of: &'a Snapshot| of.settings.get(key).map_or("", String::as_str);
            [key.as_str(), of(a), of(b)]
        })
        .collect()
}

/// What each feature takes in both, the most time first.
pub fn features_apart(a: &Snapshot, b: &Snapshot) -> Vec<(Feature, [Spent; 2])> {
    let mut all: BTreeMap<Feature, [Spent; 2]> = BTreeMap::new();
    for (side, of) in [a, b].into_iter().enumerate() {
        for (feature, spent) in of.heights.values().flat_map(|height| &height.spent) {
            all.entry(*feature).or_default()[side].add(*spent);
        }
    }
    let mut all: Vec<_> = all.into_iter().collect();
    let time = |[a, b]: &[Spent; 2]| a.seconds + b.seconds;
    all.sort_by(|(_, x), (_, y)| time(y).total_cmp(&time(x)));
    all
}

/// What is said of a layer that is not the same in both, in the reference's
/// own words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Relocated,
    GeometryChanged,
    SupportChanged,
    AddedInNewRegion,
}

impl Mark {
    pub fn name(self) -> &'static str {
        match self {
            Mark::Relocated => "RELOCATED",
            Mark::GeometryChanged => "GEOMETRY-CHANGED",
            Mark::SupportChanged => "SUPPORT-CHANGED",
            Mark::AddedInNewRegion => "MATERIAL-ADDED-NEW-REGION",
        }
    }
}

/// A layer of both, or of one alone.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pair {
    /// Its key in [`Snapshot::heights`] of each.
    pub keys: [Option<i32>; 2],
    /// How much more the second takes than the first; nothing for a layer
    /// of one alone, and an overlap of 1.
    pub more: Spent,
    pub overlap: f64,
    pub marks: Vec<Mark>,
    /// In both, and not the same.
    pub changed: bool,
}

/// The layers of both by height, from the bed up: those no more than a
/// twentieth of a millimetre apart go together.
pub fn layers_apart(a: &Snapshot, b: &Snapshot) -> Vec<Pair> {
    /// How far apart two layers may be in mm of filament and in seconds and
    /// be the same.
    const SAME: f64 = 0.5;
    let alone = |keys| Pair {
        keys,
        overlap: 1.0,
        ..Pair::default()
    };
    let mut out = Vec::new();
    let (mut ours, mut theirs) = (a.heights.iter().peekable(), b.heights.iter().peekable());
    loop {
        let ((ka, la), (kb, lb)) = match (ours.peek(), theirs.peek()) {
            (Some(ours), Some(theirs)) => (*ours, *theirs),
            (Some((key, _)), None) => {
                out.push(alone([Some(**key), None]));
                ours.next();
                continue;
            }
            (None, Some((key, _))) => {
                out.push(alone([None, Some(**key)]));
                theirs.next();
                continue;
            }
            (None, None) => return out,
        };
        if (ka - kb).abs() > 5 {
            if ka < kb {
                out.push(alone([Some(*ka), None]));
                ours.next();
            } else {
                out.push(alone([None, Some(*kb)]));
                theirs.next();
            }
            continue;
        }
        let (sa, sb) = (la.all(), lb.all());
        let more = Spent {
            seconds: sb.seconds - sa.seconds,
            mm: sb.mm - sa.mm,
            grams: sb.grams - sa.grams,
        };
        let overlap = la.overlap(lb);
        let mut marks = Vec::new();
        if overlap < 0.5 && more.mm.abs() < SAME {
            marks.push(Mark::Relocated);
        }
        if let (Some(ra), Some(rb)) = (la.reach, lb.reach) {
            let size = |[low, high]: [[f32; 2]; 2], axis: usize| high[axis] - low[axis];
            if (0..2).any(|axis| (size(ra, axis) - size(rb, axis)).abs() > 5.0) {
                marks.push(Mark::GeometryChanged);
            }
        }
        if (lb.supported() - la.supported()).abs() > SAME {
            marks.push(Mark::SupportChanged);
        }
        if overlap < 0.5 && more.mm > SAME {
            marks.push(Mark::AddedInNewRegion);
        }
        out.push(Pair {
            keys: [Some(*ka), Some(*kb)],
            more,
            overlap,
            marks,
            changed: more.mm.abs() > SAME || more.seconds.abs() > SAME || overlap <= 0.85,
        });
        ours.next();
        theirs.next();
    }
}

/// The place in `pairs` of the layer whose time changed most, and among
/// those alike whose filament did; none where no layer changed.
pub fn biggest_change(pairs: &[Pair]) -> Option<usize> {
    let size = |pair: &Pair| (pair.more.seconds.abs(), pair.more.mm.abs());
    let mut most: Option<usize> = None;
    for (at, pair) in pairs.iter().enumerate() {
        if pair.changed && most.is_none_or(|most| size(pair) > size(&pairs[most])) {
            most = Some(at);
        }
    }
    most
}

/// The lines of a layer of both: those of both, those only moved a little
/// (as the first has them), those of the first alone and of the second.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LinesApart {
    pub both: Vec<Laid>,
    pub moved: Vec<Laid>,
    pub only: [Vec<Laid>; 2],
}

/// Sets two layers' lines against each other. One without its like within a
/// hundredth of a millimetre is moved where a line as long lies with its
/// middle no more than 0.3 mm away.
pub fn lines_apart(a: Option<&Height>, b: Option<&Height>) -> LinesApart {
    const MOVED: f64 = 0.3;
    const AS_LONG: f64 = 0.2;
    let lines = |of: Option<&Height>| -> BTreeMap<[i64; 4], Laid> {
        let mut out = BTreeMap::new();
        for line in of.into_iter().flat_map(|height| &height.lines) {
            out.entry(line.key()).or_insert(*line);
        }
        out
    };
    let (ours, mut theirs) = (lines(a), lines(b));
    let mut out = LinesApart::default();
    let mut left = Vec::new();
    for (key, line) in &ours {
        match theirs.remove(key) {
            Some(_) => out.both.push(*line),
            None => left.push(*line),
        }
    }
    let theirs: Vec<Laid> = theirs.into_values().collect();
    let cell = |[x, y]: [f64; 2]| [x.floor() as i32, y.floor() as i32];
    let mut near: BTreeMap<[i32; 2], Vec<usize>> = BTreeMap::new();
    for (at, line) in theirs.iter().enumerate() {
        near.entry(cell(line.middle())).or_default().push(at);
    }
    let mut taken = HashSet::new();
    for line in left {
        let [x, y] = line.middle();
        let [cx, cy] = cell([x, y]);
        let mut best: Option<(f64, usize)> = None;
        for at in (-1..=1)
            .flat_map(|dx| (-1..=1).map(move |dy| [cx + dx, cy + dy]))
            .filter_map(|cell| near.get(&cell))
            .flatten()
        {
            let other = &theirs[*at];
            let [ox, oy] = other.middle();
            let apart = (x - ox).hypot(y - oy);
            if !taken.contains(at)
                && (line.length() - other.length()).abs() < AS_LONG
                && apart <= MOVED
                && best.is_none_or(|(least, _)| apart < least)
            {
                best = Some((apart, *at));
            }
        }
        match best {
            Some((_, at)) => {
                taken.insert(at);
                out.moved.push(line);
            }
            None => out.only[0].push(line),
        }
    }
    out.only[1] = (theirs.into_iter().enumerate())
        .filter(|(at, _)| !taken.contains(at))
        .map(|(_, line)| line)
        .collect();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two layers of a line each, the second of filament 2 and as support;
    /// `shift` moves the first, `more` feeds the second.
    fn print(shift: f64, more: f64, loops: u32) -> Snapshot {
        let gcode = format!(
            "G90\nM82\n;LAYER_CHANGE\n;Z:0.2\n;HEIGHT:0.2\n;TYPE:Outer wall\n;WIDTH:0.4\n\
             G1 X{} Y10 Z0.2 F6000\nG1 X{} Y10 E2 F1200\n\
             ;LAYER_CHANGE\n;Z:0.4\n;HEIGHT:0.2\nT1\n;TYPE:Support\nG92 E0\n\
             G1 X10 Y10 Z0.4 F6000\nG1 X10 Y30 E{} F1200\n\
             ; CONFIG_BLOCK_START\n; wall_loops = {loops}\n; print_host = {shift}\n\
             ; CONFIG_BLOCK_END\n",
            10.0 + shift,
            50.0 + shift,
            1.0 + more,
        );
        let settings = Settings::from_json(
            r#"{"filament_diameter": ["1.75", "1.75"], "filament_density": ["1", "2"]}"#,
        )
        .unwrap();
        let made = super::super::read_toolpath(gcode.as_bytes());
        Snapshot::of(&made, gcode.as_bytes(), &settings, 60.0)
    }

    #[test]
    fn a_print_is_kept_with_what_its_lines_take() {
        let kept = print(0.0, 0.0, 2);
        assert_eq!(kept.settings["wall_loops"], "2");
        assert_eq!(kept.fastest, 100.0);
        assert_eq!(kept.heights.keys().collect::<Vec<_>>(), [&20, &40]);
        let first = &kept.heights[&20];
        assert_eq!(first.lines.len(), 1);
        assert_eq!(first.reach, Some([[10.0, 10.0], [50.0, 10.0]]));
        let wall = first.spent[&Feature::OuterWall];
        assert!((wall.seconds - 2.0).abs() < 1e-6 && (wall.mm - 2.0).abs() < 1e-6);
        // The second filament is twice as heavy: 1 mm of it weighs as 2.
        let support = kept.heights[&40].spent[&Feature::Support];
        assert!((support.grams - wall.grams).abs() < 1e-9);
    }

    #[test]
    fn what_is_not_the_same_is_found() {
        let (a, b) = (print(0.0, 0.0, 2), print(100.0, 1.5, 3));
        // Which printer it goes to is not how it is made.
        assert_eq!(settings_apart(&a, &b), [["wall_loops", "2", "3"]]);
        assert!(settings_apart(&a, &a).is_empty());
        let features = features_apart(&a, &b);
        assert_eq!(features[0].0, Feature::OuterWall);
        assert!((features[1].1[1].mm - features[1].1[0].mm - 1.5).abs() < 1e-6);

        let pairs = layers_apart(&a, &b);
        assert_eq!(pairs.len(), 2);
        assert!(pairs[0].changed && pairs[0].overlap == 0.0);
        assert_eq!(pairs[0].marks, [Mark::Relocated]);
        assert!(pairs[1].changed && pairs[1].marks.is_empty());
        assert!((pairs[1].more.mm - 1.5).abs() < 1e-6);
        // Both take as long as before: the one with more filament in it.
        assert_eq!(biggest_change(&pairs), Some(1));
        let same = layers_apart(&a, &a);
        assert!(same.iter().all(|pair| !pair.changed) && biggest_change(&same).is_none());
    }

    #[test]
    fn a_layer_of_one_alone_stands_alone() {
        let (a, mut b) = (print(0.0, 0.0, 2), print(0.0, 0.0, 2));
        let second = b.heights.remove(&40).unwrap();
        b.heights.insert(46, second.clone());
        let keys = |a: &Snapshot, b: &Snapshot| -> Vec<_> {
            layers_apart(a, b)
                .into_iter()
                .map(|pair| pair.keys)
                .collect()
        };
        assert_eq!(
            keys(&a, &b),
            [[Some(20), Some(20)], [Some(40), None], [None, Some(46)]]
        );
        b.heights.remove(&46);
        b.heights.insert(45, second);
        assert_eq!(keys(&a, &b)[1], [Some(40), Some(45)]);
    }

    #[test]
    fn lines_are_the_same_moved_or_of_one_alone() {
        let first = |shift| print(shift, 0.0, 2).heights.remove(&20);
        let (here, moved, away) = (first(0.0), first(0.2), first(5.0));
        let apart = lines_apart(here.as_ref(), here.as_ref());
        assert_eq!((apart.both.len(), apart.moved.len()), (1, 0));
        let apart = lines_apart(here.as_ref(), moved.as_ref());
        assert_eq!((apart.both.len(), apart.moved.len()), (0, 1));
        assert!(apart.only.iter().all(Vec::is_empty));
        let apart = lines_apart(here.as_ref(), away.as_ref());
        assert_eq!(apart.only.map(|lines| lines[0].from[0]), [10.0, 15.0]);
        let apart = lines_apart(None, here.as_ref());
        assert_eq!([apart.only[0].len(), apart.only[1].len()], [0, 1]);
    }

    #[test]
    fn a_file_without_a_block_has_its_settings_at_its_ends() {
        let mut text = String::from("; layer_height = 0.2\n; a remark = none\n");
        text += &"G1 X1\n".repeat(900);
        text += "; perimeters = 3\n";
        let found = written(text.as_bytes());
        let found: Vec<_> = found
            .iter()
            .map(|(key, value)| [&key[..], &value[..]])
            .collect();
        assert_eq!(found, [["layer_height", "0.2"], ["perimeters", "3"]]);
    }
}
