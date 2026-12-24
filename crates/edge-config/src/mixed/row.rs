//! One mixed filament: its text and the filaments it is made of
//! (MixedFilament.cpp `parse_row_definition`, `serialize_custom_entries`).

use std::collections::BTreeSet;

use super::curve::{self, Curve, Stop};

/// How the filaments of a row take turns (`MixedFilament::DistributionMode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Turns {
    /// Three or more, a layer at a time by their weights (`LayerCycle`).
    Cycle,
    /// The pair alone, whatever else the row names (`Simple`).
    #[default]
    Pair,
    /// By a picture laid over the model (`ImageWeighted`).
    Picture,
}

/// How a layer of a row is laid (MixedSublayer.hpp `MixedSublayerMethod`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Way {
    /// As the project's settings say (`Auto`).
    #[default]
    AsSet,
    /// Whole layers in turns (`Cadence`).
    Whole,
    /// Split into layers between two heights (`Subdivide`).
    Split,
    /// Split into one thinner layer for each filament (`Ratio`).
    Shared,
}

/// A mixed filament. Filaments count from 1.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// The two filaments it is made of, in the first place.
    pub a: usize,
    pub b: usize,
    pub on: bool,
    /// Made by hand; otherwise one the reference makes of every pair by itself.
    pub custom: bool,
    /// The share of `b`, percent.
    pub mix_b: i32,
    /// Filaments to take turns, for more than a pair, and their weights in
    /// percent (none where they are all the same).
    pub ids: Vec<usize>,
    pub weights: Vec<i32>,
    pub turns: Turns,
    /// The most layers a layer is split into, 0 for as many as it takes.
    pub most_split: i32,
    /// How far the surface is moved in where each of the pair is laid, mm.
    pub inset_a: f32,
    pub inset_b: f32,
    pub deleted: bool,
    pub by_reference: bool,
    /// A number that stays the row's own as others come and go.
    pub id: u64,
    pub way: Way,
    /// Whether a split layer keeps the filaments in the order Bambu Studio has.
    pub in_order: bool,
    /// Which page of the reference's window made it, -1 for none.
    pub page: i32,
    /// The picture of [`Turns::Picture`], as the reference encodes it.
    pub picture: String,
    /// From one colour at the bottom to the other at the top: the share of `a`
    /// at each, and the curve between them.
    pub gradient: bool,
    pub start: f32,
    pub end: f32,
    pub curve: Curve,
    /// Over each part's own height rather than the object's.
    pub each_part: bool,
    /// A gradient of three or more, and the curves between them.
    pub stops: Vec<Stop>,
    pub stop_curves: Vec<Curve>,
    /// The turns given by hand, a group for each wall from the outermost in.
    /// `1` and `2` are the pair, any other number a filament.
    pub pattern: Vec<Vec<String>>,
}

impl Row {
    /// A pair, `mix_b` percent of the second.
    pub fn pair(a: usize, b: usize, mix_b: i32) -> Self {
        Self {
            a,
            b,
            on: true,
            custom: true,
            mix_b: mix_b.clamp(0, 100),
            ids: Vec::new(),
            weights: Vec::new(),
            turns: Turns::Pair,
            most_split: 0,
            inset_a: 0.0,
            inset_b: 0.0,
            deleted: false,
            by_reference: false,
            id: 0,
            way: Way::AsSet,
            in_order: false,
            page: -1,
            picture: String::new(),
            gradient: false,
            start: 0.8,
            end: 0.2,
            curve: Curve::default(),
            each_part: false,
            stops: Vec::new(),
            stop_curves: Vec::new(),
            pattern: Vec::new(),
        }
    }

    /// Whether it has a number.
    pub fn is_on(&self) -> bool {
        self.on && !self.deleted
    }

    /// A row from its text, none where the reference wouldn't read it.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.strip_suffix(',').unwrap_or(text);
        let fields: Vec<&str> = text.split(',').map(str::trim).collect();
        let whole = |index: usize| fields.get(index)?.parse::<i32>().ok();
        // `a,b,on,mix` is the oldest form.
        let oldest = fields.len() == 4;
        let (custom, mix) = if oldest {
            (1, whole(3)?)
        } else {
            (whole(3)?, whole(4)?)
        };
        let (a, b, on) = (whole(0)?, whole(1)?, whole(2)?);
        if a <= 0 || b <= 0 {
            return None;
        }
        let mut row = Self::pair(a as usize, b as usize, mix);
        row.on = on != 0;
        row.custom = custom != 0;
        row.by_reference = !row.custom;

        let mut tagged = fields.get(5..).unwrap_or_default();
        let mut pattern: Vec<&str> = Vec::new();
        // The sixth was a switch, then a pattern, before fields had letters.
        if let Some(first) = tagged.first()
            && !first.is_empty()
            && !first.starts_with(['g', 'G', 'm', 'M', 'r', 'R'])
        {
            if !matches!(*first, "0" | "1") {
                pattern.push(first);
            }
            tagged = &tagged[1..];
        }
        let (mut ids, mut weights, mut mode) = ("", "", 2);
        let mut slid = false;
        let mut stop_curves: Vec<(usize, Curve)> = Vec::new();
        for field in tagged {
            let mut letters = field.chars().map(|letter| letter.to_ascii_lowercase());
            let (first, second) = (letters.next(), letters.next());
            let rest = |from: usize| field.get(from..).unwrap_or_default().trim();
            match (first, second) {
                (None, _) => {}
                (Some('g'), _) => ids = rest(1),
                (Some('w'), _) => weights = rest(1),
                (Some('m'), _) => mode = rest(1).parse::<i32>().unwrap_or(mode).clamp(0, 3),
                (Some('z'), _) => {
                    row.most_split = rest(1).parse().unwrap_or(row.most_split).max(0);
                }
                (Some('x'), Some(which @ ('a' | 'b'))) if field.len() >= 3 => {
                    if let Ok(inset) = rest(2).parse::<f32>() {
                        let inset = if inset.is_nan() { 0.0 } else { inset };
                        let inset = inset.clamp(-2.0, 2.0);
                        if which == 'a' {
                            row.inset_a = inset;
                        } else {
                            row.inset_b = inset;
                        }
                    }
                }
                (Some('d'), _) => {
                    row.deleted = rest(1)
                        .parse::<i32>()
                        .map_or(row.deleted, |deleted| deleted != 0);
                }
                (Some('o'), _) => {
                    row.by_reference = rest(1)
                        .parse::<i32>()
                        .map_or(row.by_reference, |made| made != 0);
                }
                (Some('u'), _) => row.id = rest(1).parse().unwrap_or(row.id),
                (Some('s'), Some('m' | 'o')) if field.len() >= 3 => {
                    if let Some(number) = digits(rest(2)) {
                        if second == Some('m') {
                            row.way = [Way::AsSet, Way::Whole, Way::Split, Way::Shared]
                                [number.min(3) as usize];
                        } else {
                            row.in_order = number != 0;
                        }
                    }
                }
                (Some('c'), Some('m')) if field.len() >= 3 => {
                    row.page = rest(2).parse::<i32>().unwrap_or(row.page).clamp(-1, 3);
                }
                (Some('i'), Some('r')) => row.picture = rest(2).to_owned(),
                (Some('r'), Some('c')) => row.curve = Curve::read(rest(2)),
                (Some('r'), Some('p')) => row.each_part = rest(2) == "1",
                (Some('r'), Some('s')) => row.stops = Stop::read(rest(2)),
                (Some('r'), Some('k')) => {
                    if let Some((which, curve)) = rest(2).split_once('~')
                        && let Some(which) = digits(which)
                    {
                        stop_curves.push((which as usize, Curve::read(curve)));
                    }
                }
                (Some('r'), _) => {
                    slid |= field.get(1..).is_some_and(|rest| rest.starts_with("1/"));
                    row.read_ends(rest(1));
                }
                _ => pattern.push(field),
            }
        }
        row.ids = read_ids(ids);
        row.weights = read_weights(weights, row.ids.len());
        row.turns = match mode {
            0 => Turns::Cycle,
            // Several filaments within one layer isn't laid by the reference either.
            1 if row.ids.len() >= 3 => Turns::Cycle,
            3 => Turns::Picture,
            _ => Turns::Pair,
        };
        row.pattern = read_pattern(&pattern.join(",")).unwrap_or_default();
        if !row.pattern.is_empty() {
            row.mix_b = share_of_b(&row.pattern);
        }
        if row.deleted {
            row.on = false;
        }
        row.stop_curves = vec![Curve::default(); row.stops.len().saturating_sub(1)];
        for (which, curve) in stop_curves {
            if let Some(slot) = row.stop_curves.get_mut(which) {
                *slot = curve;
            }
        }
        row.settle(slid);
        Some(row)
    }

    /// `on/start/end` of a gradient.
    fn read_ends(&mut self, text: &str) {
        let mut parts = text.splitn(3, '/').map(str::trim);
        let (Some(on), Some(start), Some(end)) = (parts.next(), parts.next(), parts.next()) else {
            return;
        };
        let (Ok(on), Ok(start), Ok(end)) =
            (on.parse::<i32>(), start.parse::<f32>(), end.parse::<f32>())
        else {
            return;
        };
        self.gradient = on != 0;
        let inside = |share: f32| share > 0.0 && share < 1.0;
        if inside(start) {
            self.start = start;
        }
        if inside(end) {
            self.end = end;
        }
        if self.gradient {
            self.start = self.start.clamp(0.01, 0.99);
            self.end = self.end.clamp(0.01, 0.99);
            // Too little to be a gradient.
            self.gradient = (self.start - self.end).abs() >= 0.05;
        }
    }

    /// What follows from the curve and the stops (`apply_row_gradient_curve_tokens`,
    /// `apply_gradient_stop_invariants`); `slid` where the row says it is a gradient.
    fn settle(&mut self, slid: bool) {
        let (stops, curves) = curve::settle(&self.stops, &self.stop_curves);
        let first = stops.first().map_or(0, |stop| stop.filament);
        let second = (stops.iter()).find(|stop| stop.filament != first);
        if let (Some(second), true) = (second, stops.len() >= 3) {
            (self.a, self.b) = (first, second.filament);
            (self.start, self.end) = (0.99, 0.01);
            self.gradient = true;
            self.curve = Curve::default();
            self.ids.clear();
            self.weights.clear();
            self.pattern.clear();
            if self.turns == Turns::Picture {
                self.turns = Turns::Pair;
            }
            self.way = Way::Shared;
            (self.stops, self.stop_curves) = (stops, curves);
            return;
        }
        self.stops.clear();
        self.stop_curves.clear();
        if self.curve.is_straight() {
            self.curve = Curve::default();
            return;
        }
        self.gradient |= slid && self.a != self.b;
        let points = self.curve.points();
        self.start = points[0].1.clamp(0.01, 0.99);
        self.end = points[points.len() - 1].1.clamp(0.01, 0.99);
    }

    /// The row as the project's setting holds it.
    pub fn text(&self) -> String {
        let ids = write_ids(&self.ids);
        let weights: Vec<String> = self.weights.iter().map(i32::to_string).collect();
        let turns = match self.turns {
            Turns::Cycle => 0,
            Turns::Pair => 2,
            Turns::Picture => 3,
        };
        let inset =
            |inset: f32| curve::trimmed(&format!("{:.4}", f64::from(inset.clamp(-2.0, 2.0))));
        let mut text = format!(
            "{},{},{},{},{},0,g{ids},w{},m{turns},z{},xa{},xb{},d{},o{},u{}",
            self.a,
            self.b,
            u8::from(self.on),
            u8::from(self.custom),
            self.mix_b.clamp(0, 100),
            weights.join("/"),
            self.most_split.max(0),
            inset(self.inset_a),
            inset(self.inset_b),
            u8::from(self.deleted),
            u8::from(self.by_reference),
            self.id,
        );
        let mut add = |field: String| {
            text.push(',');
            text.push_str(&field);
        };
        match self.way {
            Way::AsSet => {}
            Way::Whole => add("sm1".to_owned()),
            Way::Split => add("sm2".to_owned()),
            Way::Shared => add("sm3".to_owned()),
        }
        if self.in_order {
            add("so1".to_owned());
        }
        if self.page >= 0 {
            add(format!("cm{}", self.page));
        }
        if !self.picture.is_empty() {
            add(format!("ir{}", self.picture));
        }
        if self.gradient {
            add(format!(
                "r1/{:.4}/{:.4}",
                f64::from(self.start),
                f64::from(self.end)
            ));
            if !self.stops.is_empty() {
                add(format!("rs{}", Stop::text(&self.stops)));
                for (index, curve) in self.stop_curves.iter().enumerate() {
                    if !curve.is_none() {
                        add(format!("rk{index}~{}", curve.text()));
                    }
                }
            } else if !self.curve.is_none() {
                add(format!("rc{}", self.curve.text()));
            }
            if self.each_part {
                add("rp1".to_owned());
            }
        }
        if !self.pattern.is_empty() {
            add(self.pattern_text());
        }
        text
    }

    /// The pattern as it is typed, numbers of two digits in brackets.
    pub fn pattern_text(&self) -> String {
        let groups: Vec<String> = (self.pattern.iter())
            .map(|group| group.iter().map(|token| bracketed(token)).collect())
            .collect();
        groups.join(",")
    }

    /// Takes a pattern as it is typed; false where it isn't one.
    pub fn set_pattern(&mut self, text: &str) -> bool {
        let Some(pattern) = read_pattern(text) else {
            return false;
        };
        self.mix_b = share_of_b(&pattern);
        self.pattern = pattern;
        true
    }

    /// Whether every filament it names is among the loaded ones.
    pub fn fits(&self, loaded: usize) -> bool {
        let good = |filament: usize| (1..=loaded).contains(&filament);
        good(self.a)
            && good(self.b)
            && self.a != self.b
            && self.ids.iter().all(|id| good(*id))
            && self.stops.iter().all(|stop| good(stop.filament))
            && (self.pattern.iter().flatten())
                .all(|token| matches!(token.as_str(), "1" | "2") || token.parse().is_ok_and(good))
    }

    /// Whether it goes from one filament to another over the object's height,
    /// a whole layer at a time (MixedSublayer.cpp `is_simple_gradient`).
    pub fn goes_by_height(&self) -> bool {
        self.gradient
            && self.pattern.is_empty()
            && self.ids.len() < 3
            && self.turns != Turns::Picture
    }

    /// The filament a pattern's token stands for (`physical_filament_from_token`).
    pub(super) fn token(&self, token: &str, loaded: usize) -> Option<usize> {
        match token {
            "1" => Some(self.a),
            "2" => Some(self.b),
            _ => token
                .parse()
                .ok()
                .filter(|filament| (1..=loaded).contains(filament)),
        }
    }

    /// The filament of a layer in the group of a wall, none without a pattern.
    pub(super) fn in_group(&self, depth: usize, layer: usize, loaded: usize) -> Option<usize> {
        let group = (self.pattern.get(depth)).or(self.pattern.last())?;
        self.token(&group[layer % group.len()], loaded)
    }

    /// The filaments of the stops, in the order they are first met.
    pub(super) fn stop_filaments(&self) -> Vec<usize> {
        let mut met = Vec::new();
        for stop in &self.stops {
            if !met.contains(&stop.filament) {
                met.push(stop.filament);
            }
        }
        met
    }

    /// The share of each of `filaments` at a height, 0 at the bottom and 1 at
    /// the top, for a gradient.
    pub(super) fn shares(&self, up: f64, filaments: &[usize]) -> Vec<f64> {
        if self.stops.is_empty() {
            let (start, end) = (f64::from(self.start), f64::from(self.end));
            let of_a = if self.curve.is_none() {
                start + (end - start) * up
            } else {
                f64::from(self.curve.at(up as f32))
            };
            let of_a = of_a.clamp(0.0, 1.0);
            return vec![of_a, 1.0 - of_a];
        }
        let shares = curve::shares(&self.stops, &self.stop_curves, up as f32);
        (filaments.iter())
            .map(|filament| {
                (self.stops.iter().zip(&shares))
                    .filter(|(stop, _)| stop.filament == *filament)
                    .map(|(_, share)| f64::from(*share))
                    .sum()
            })
            .collect()
    }

    /// The loaded filaments it is laid in, lowest first.
    pub fn made_of(&self, loaded: usize) -> Vec<usize> {
        let made: BTreeSet<usize> = if !self.stops.is_empty() {
            self.stops.iter().map(|stop| stop.filament).collect()
        } else if !self.pattern.is_empty() {
            (self.pattern.iter().flatten())
                .map(|token| self.token(token, loaded).unwrap_or(self.a))
                .collect()
        } else if self.turns != Turns::Pair && self.ids.len() >= 3 {
            self.ids.iter().copied().collect()
        } else {
            BTreeSet::from([self.a, self.b])
        };
        made.into_iter().collect()
    }

    /// The row over another list of filaments, none where one it is made of is
    /// gone (`remove_physical_filament`).
    pub(super) fn moved(
        &self,
        loaded: usize,
        to: &impl Fn(usize) -> Option<usize>,
    ) -> Option<Self> {
        let mut row = self.clone();
        if (self.made_of(loaded).iter()).any(|filament| to(*filament).is_none()) {
            return None;
        }
        for stop in &mut row.stops {
            stop.filament = to(stop.filament)?;
        }
        if self.pattern.is_empty() {
            // Filaments a pair names besides its own go with it too, as the
            // reference has it: the row may be set to take turns in them later.
            row.a = to(self.a)?;
            row.b = to(self.b)?;
            row.ids = self
                .ids
                .iter()
                .map(|id| to(*id))
                .collect::<Option<Vec<_>>>()?;
            return Some(row);
        }
        // The filaments a pattern doesn't lay may be gone: they say nothing.
        (row.ids, row.weights) = (
            self.ids.iter().filter_map(|id| to(*id)).collect(),
            Vec::new(),
        );
        if row.ids.len() == self.ids.len() {
            row.weights.clone_from(&self.weights);
        }
        let laid: Vec<Vec<usize>> = (self.pattern.iter())
            .map(|group| {
                (group.iter())
                    .map(|token| to(self.token(token, loaded).unwrap_or(self.a)))
                    .collect::<Option<Vec<_>>>()
            })
            .collect::<Option<_>>()?;
        // `1` and `2` stand for the pair. A filament that now has one of those
        // numbers can only be written so, and then the pair has to be those two.
        let direct = (self.pattern.iter().flatten().zip(laid.iter().flatten()))
            .any(|(token, filament)| !matches!(token.as_str(), "1" | "2") && *filament <= 2);
        match (to(self.a), to(self.b)) {
            (Some(a), Some(b)) if !direct => {
                (row.a, row.b) = (a, b);
                row.pattern = (self.pattern.iter().zip(&laid))
                    .map(|(group, laid)| {
                        (group.iter().zip(laid))
                            .map(|(token, filament)| match token.as_str() {
                                "1" | "2" => token.clone(),
                                _ => filament.to_string(),
                            })
                            .collect()
                    })
                    .collect();
            }
            _ => {
                (row.a, row.b) = (1, 2);
                row.pattern = (laid.iter())
                    .map(|group| group.iter().map(usize::to_string).collect())
                    .collect();
            }
        }
        row.mix_b = share_of_b(&row.pattern);
        Some(row)
    }
}

/// Gives every row a lasting number of its own (`load_custom_entries`).
pub(super) fn settle_ids(rows: &mut [Row]) {
    let mut used = BTreeSet::new();
    let mut next = 1;
    for row in rows {
        if row.id == 0 || used.contains(&row.id) {
            row.id = next;
        }
        used.insert(row.id);
        next = next.max(row.id.saturating_add(1));
    }
}

/// A number of digits alone.
fn digits(text: &str) -> Option<u32> {
    (!text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| text.parse().unwrap_or(u32::MAX))
}

/// Filaments as a row holds them: a digit each, or with `/` between them where
/// any has two (`decode_gradient_component_ids`).
fn read_ids(text: &str) -> Vec<usize> {
    let ids: Vec<usize> = if text.contains('/') {
        let number = |id: &str| {
            let end = id.find(|letter: char| !letter.is_ascii_digit());
            id[..end.unwrap_or(id.len())].parse().unwrap_or(0)
        };
        text.split('/').map(number).collect()
    } else {
        (text.chars())
            .filter_map(|id| id.to_digit(10))
            .map(|id| id as usize)
            .collect()
    };
    let mut kept = Vec::new();
    for id in ids {
        if id > 0 && !kept.contains(&id) {
            kept.push(id);
        }
    }
    kept
}

fn write_ids(ids: &[usize]) -> String {
    let long = ids.iter().any(|id| *id > 9);
    let ids: Vec<String> = ids.iter().map(usize::to_string).collect();
    match (long, ids.len()) {
        (true, 1) => format!("/{}", ids[0]),
        (true, _) => ids.join("/"),
        _ => ids.concat(),
    }
}

/// Weights as whole percents that make 100, none where there isn't one for
/// each filament (`normalize_weight_vector_to_percent`).
fn read_weights(text: &str, count: usize) -> Vec<i32> {
    let weights: Vec<i64> = (text.split(|letter: char| !letter.is_ascii_digit()))
        .filter(|weight| !weight.is_empty())
        .map(|weight| weight.parse::<i32>().unwrap_or(0).into())
        .collect();
    to_percent(&weights, count)
}

/// See [`read_weights`].
fn to_percent(weights: &[i64], count: usize) -> Vec<i32> {
    let sum: i64 = weights.iter().sum();
    if count == 0 || weights.len() != count || sum <= 0 {
        return Vec::new();
    }
    let exact = |weight: i64| 100.0 * weight as f64 / sum as f64;
    let mut percent: Vec<i32> = weights.iter().map(|w| exact(*w).floor() as i32).collect();
    let mut left: Vec<f64> = (weights.iter())
        .map(|weight| exact(*weight) - exact(*weight).floor())
        .collect();
    for _ in 0..100 - percent.iter().sum::<i32>() {
        let mut most: Option<usize> = None;
        for index in 0..left.len() {
            if weights[index] > 0 && most.is_none_or(|most| left[index] > left[most]) {
                most = Some(index);
            }
        }
        let Some(most) = most else { break };
        percent[most] += 1;
        left[most] = 0.0;
    }
    percent
}

/// A pattern's groups and their tokens, none where it isn't a pattern
/// (`normalize_manual_pattern`).
fn read_pattern(text: &str) -> Option<Vec<Vec<String>>> {
    let mut groups = vec![Vec::new()];
    let mut letters = text.chars();
    while let Some(letter) = letters.next() {
        let group: &mut Vec<String> = groups.last_mut()?;
        match letter {
            '1'..='9' => group.push(letter.to_string()),
            ',' if !group.is_empty() => groups.push(Vec::new()),
            '[' => {
                let (number, rest) = letters.as_str().split_once(']')?;
                if number.len() > 2 || number.starts_with('0') || digits(number).is_none() {
                    return None;
                }
                group.push(number.to_owned());
                letters = rest.chars();
            }
            _ => return None,
        }
    }
    (!groups.last()?.is_empty()).then_some(groups)
}

fn bracketed(token: &str) -> String {
    if token.len() > 1 {
        format!("[{token}]")
    } else {
        token.to_owned()
    }
}

/// The share of `2` in a pattern, percent, every group the same
/// (`mix_percent_from_normalized_pattern`).
fn share_of_b(pattern: &[Vec<String>]) -> i32 {
    let shares: f64 = (pattern.iter())
        .map(|group| {
            let of_b = group.iter().filter(|token| *token == "2").count();
            of_b as f64 / group.len() as f64
        })
        .sum();
    (100.0 * shares / pattern.len() as f64).round() as i32
}
