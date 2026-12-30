//! Mixed filaments: rows made of two or more loaded filaments that are laid in
//! turns, so that they look like one blended colour (MixedFilament.cpp).
//!
//! A project keeps its rows in one text, `mixed_filament_definitions`. Those
//! that are on are numbered after the loaded filaments, in their order, and an
//! object, a part, a feature or paint names a mixed filament by that number.
//! What a layer is printed in is worked out here ([`Mixed::at`]); filaments
//! count from 1 and layers from 0 throughout, as in the reference.

mod bias;
mod colour;
mod curve;
mod matching;
mod pigment;
mod row;
mod share;
mod split;

pub use bias::most as most_bias;
pub use colour::blended;
pub use curve::{Curve, Stop};
pub use matching::{Match, Matcher, colour_distance, lab};
pub use row::{Row, Turns, Way};
pub use share::{Band, Owed, Part, Pass, share_band, share_out};
pub use split::{Splitting, Turn};

use crate::{ConfigError, Settings, Value};

/// The setting a project keeps its rows in.
pub const DEFINITIONS: &str = "mixed_filament_definitions";

/// The most layers a turn of three or more filaments spans
/// (MixedFilament.cpp `build_weighted_gradient_sequence`).
const LONGEST_TURN: i32 = 48;

/// Where a layer lies, for the filament a mixed filament gives it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// Counted from the first layer of the object, or of a painted patch.
    pub layer: usize,
    /// The height the layer is printed at, mm.
    pub print_z: f64,
    /// How thick it is, mm.
    pub height: f64,
}

/// A project's mixed filaments, with the settings that say how they are laid.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mixed {
    loaded: usize,
    rows: Vec<Row>,
    dropped: Vec<String>,
    by_height: bool,
    lower: f32,
    upper: f32,
    spread: bool,
    pair_heights: (f32, f32),
    base: f32,
}

impl Mixed {
    /// The rows of `text` over `loaded` filaments, with everything else at the
    /// reference's defaults. A row naming a filament that isn't loaded is left
    /// out, as the reference leaves it ([`Mixed::dropped`]).
    pub fn parse(text: &str, loaded: usize) -> Self {
        let mut mixed = Self {
            loaded,
            lower: 0.04,
            upper: 0.16,
            base: 0.2,
            ..Self::default()
        };
        if loaded < 2 {
            // Nothing can be mixed from one filament, and the reference reads no row.
            mixed.dropped = texts(text).map(str::to_owned).collect();
            return mixed;
        }
        for text in texts(text) {
            match Row::parse(text).filter(|row| row.fits(loaded)) {
                Some(row) => mixed.rows.push(row),
                None => mixed.dropped.push(text.to_owned()),
            }
        }
        row::settle_ids(&mut mixed.rows);
        mixed
    }

    /// The mixed filaments a project's settings have, over the filaments it loads.
    pub fn read(settings: &Settings) -> Result<Self, ConfigError> {
        let text = settings.text(DEFINITIONS).unwrap_or_default();
        if text.trim().is_empty() {
            return Ok(Self {
                loaded: loads(settings),
                ..Self::default()
            });
        }
        let number = |key: &str, usual: f64| -> Result<f32, ConfigError> {
            Ok(settings.float(key)?.unwrap_or(usual) as f32)
        };
        let mut mixed = Self::parse(text, loads(settings));
        mixed.by_height = settings
            .flag("mixed_filament_gradient_mode")?
            .unwrap_or(false);
        mixed.lower = number("mixed_filament_height_lower_bound", 0.04)?.max(0.01);
        mixed.upper = number("mixed_filament_height_upper_bound", 0.16)?.max(mixed.lower);
        mixed.spread = settings
            .flag("mixed_filament_advanced_dithering")?
            .unwrap_or(false);
        mixed.pair_heights = (
            number("mixed_color_layer_height_a", 0.0)?.max(0.0),
            number("mixed_color_layer_height_b", 0.0)?.max(0.0),
        );
        mixed.base = number("layer_height", 0.2)?;
        Ok(mixed)
    }

    /// The rows as the project's setting holds them (`serialize_custom_entries`).
    pub fn text(&self) -> String {
        let rows: Vec<String> = self.rows.iter().map(Row::text).collect();
        rows.join(";")
    }

    /// Writes the rows into a project's settings.
    pub fn write(&self, settings: &mut Settings) {
        settings.insert(DEFINITIONS, Value::One(self.text()));
    }

    /// How many filaments are loaded.
    pub fn loaded(&self) -> usize {
        self.loaded
    }

    /// The highest number a filament has: the loaded ones and the mixed ones.
    pub fn count(&self) -> usize {
        self.loaded + self.rows.iter().filter(|row| row.is_on()).count()
    }

    /// Whether no mixed filament has a number.
    pub fn is_empty(&self) -> bool {
        self.count() == self.loaded
    }

    /// Every row, those that are off or deleted with them.
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// Other rows over the same filaments, laid by the same settings.
    pub fn with_rows(&self, rows: Vec<Row>) -> Self {
        Self {
            rows,
            dropped: Vec::new(),
            ..self.clone()
        }
    }

    /// Gives each row without a lasting number, or with another's, its own.
    pub fn settle_ids(&mut self) {
        row::settle_ids(&mut self.rows);
    }

    /// The rows that couldn't be read, or that name filaments not loaded.
    pub fn dropped(&self) -> &[String] {
        &self.dropped
    }

    /// The first row that is on and has one of its pair past the loaded
    /// filaments: the numbers after it can't be told
    /// (MixedFilamentCliGates.cpp `mixed_definitions_have_slot_without_filament`).
    pub fn without_filament(&self) -> Option<Row> {
        (self.dropped.iter())
            .filter_map(|text| Row::parse(text))
            .find(|row| {
                row.on && !row.deleted && row.a > 0 && row.b > 0 && row.a.max(row.b) > self.loaded
            })
    }

    /// The mixed filaments with their numbers.
    pub fn numbered(&self) -> impl Iterator<Item = (usize, &Row)> {
        let on = self.rows.iter().filter(|row| row.is_on());
        (self.loaded + 1..).zip(on)
    }

    /// The mixed filament with a number, none for a loaded one.
    pub fn row(&self, number: usize) -> Option<&Row> {
        let index = number.checked_sub(self.loaded + 1)?;
        self.rows.iter().filter(|row| row.is_on()).nth(index)
    }

    /// The loaded filaments `number` is laid in, lowest first; a loaded
    /// filament is laid in itself (`expand_virtual_extruder_ids`).
    pub fn made_of(&self, number: usize) -> Vec<usize> {
        self.row(number)
            .map_or_else(|| vec![number], |row| row.made_of(self.loaded))
    }

    /// The loaded filament a whole layer of `number` is printed in, for
    /// anything but a gradient over the object's height, which has to know all
    /// the object's layers ([`Mixed::over_layers`]).
    pub fn at(&self, number: usize, place: Place) -> usize {
        let Some(row) = self.row(number) else {
            return number;
        };
        if !row.custom && (self.pair_heights.0 > 0.0 || self.pair_heights.1 > 0.0) {
            return self.by_pair_heights(row, place.layer);
        }
        self.turn(row, place)
    }

    /// The loaded filament a wall of a layer is printed in: a pattern may have
    /// a group for each wall, `depth` counting from the outermost
    /// (`resolve_perimeter`).
    pub fn at_wall(&self, number: usize, place: Place, depth: usize) -> usize {
        self.row(number)
            .and_then(|row| row.in_group(depth, place.layer, self.loaded))
            .unwrap_or_else(|| self.at(number, place))
    }

    /// Whether the walls of `number` each have a pattern of their own.
    pub fn is_grouped(&self, number: usize) -> bool {
        self.row(number).is_some_and(|row| row.pattern.len() > 1)
    }

    /// Whether `number` goes from one colour to another over the object's height.
    pub fn is_gradient(&self, number: usize) -> bool {
        self.row(number).is_some_and(Row::goes_by_height)
    }

    /// The loaded filament each layer of an object is printed in, its layers
    /// being `heights` thick: a gradient takes a layer at a time from whichever
    /// filament is furthest behind its share (`mixed_z_gradient_layer_picks`,
    /// `mixed_z_gradient_stop_layer_picks`). None where `number` isn't one.
    pub fn over_layers(&self, number: usize, heights: &[f64]) -> Option<Vec<usize>> {
        let row = self.row(number).filter(|row| row.goes_by_height())?;
        let count = heights.len() as f64;
        let filaments: Vec<usize> = if row.stops.is_empty() {
            vec![row.a, row.b]
        } else {
            row.stop_filaments()
        };
        let mut owed = vec![0.0f64; filaments.len()];
        let picks = heights.iter().enumerate().map(|(layer, height)| {
            let height = height.max(0.0);
            let up = (2.0 * layer as f64 + 1.0) / (2.0 * count);
            let shares = row.shares(up, &filaments);
            for (owed, share) in owed.iter_mut().zip(shares) {
                *owed += share * height;
            }
            let mut most = 0;
            for index in 1..owed.len() {
                let ahead = if row.stops.is_empty() { 0.0 } else { 1e-6 };
                if owed[index] > owed[most] + ahead {
                    most = index;
                }
            }
            owed[most] -= height;
            filaments[most]
        });
        Some(picks.collect())
    }

    /// The numbers of the mixed filaments a loaded filament is part of.
    pub fn using(&self, filament: usize) -> Vec<usize> {
        self.numbered()
            .filter(|(_, row)| row.made_of(self.loaded).contains(&filament))
            .map(|(number, _)| number)
            .collect()
    }

    /// The same rows over another list of filaments: `to` says which filament
    /// of the new list each old one is, none where it is gone. A row made of a
    /// filament that is gone goes with it (`remove_physical_filament`).
    ///
    /// Returned with it is what each old number is now, none where nothing is
    /// left of it; the first entry is that of filament 1.
    pub fn moved(
        &self,
        loaded: usize,
        to: impl Fn(usize) -> Option<usize>,
    ) -> (Self, Vec<Option<usize>>) {
        let moved: Vec<Option<Row>> = (self.rows.iter())
            .map(|row| {
                row.moved(self.loaded, &to)
                    .filter(|row| loaded >= 2 && row.fits(loaded))
            })
            .collect();
        let mut numbers: Vec<Option<usize>> = (1..=self.loaded).map(&to).collect();
        let mut next = loaded + 1;
        for (old, new) in self.rows.iter().zip(&moved) {
            if old.is_on() {
                numbers.push(new.as_ref().map(|_| next));
                next += usize::from(new.is_some());
            }
        }
        let mixed = Self {
            loaded,
            rows: moved.into_iter().flatten().collect(),
            ..self.clone()
        };
        (mixed, numbers)
    }

    /// The filament of a layer by the row's own turns (`resolve`).
    fn turn(&self, row: &Row, place: Place) -> usize {
        if !row.pattern.is_empty() {
            let all: Vec<&str> = row.pattern.iter().flatten().map(String::as_str).collect();
            return row
                .token(all[place.layer % all.len()], self.loaded)
                .unwrap_or(row.a);
        }
        if row.takes_several() {
            let turns = in_turns(&row.ids, &row.weights);
            return turns[place.layer % turns.len()];
        }
        let b = if self.by_height && row.custom {
            let (thick_a, thick_b) = self.heights(row);
            let from = place.print_z as f32 - 0.5 * place.height as f32;
            from.max(0.0) % (thick_a + thick_b).max(0.01) >= thick_a
        } else {
            let (of_a, of_b) = self.ratio(row);
            let layer = place.layer as i64;
            if !self.by_height && self.spread && row.custom {
                spread(layer, of_a, of_b)
            } else {
                layer % (of_a + of_b) >= of_a
            }
        };
        if b { row.b } else { row.a }
    }

    /// The rows the reference made by itself, of every pair, take heights of
    /// their own, in whole layers (ToolOrdering.cpp
    /// `resolve_mixed_with_layer_heights`).
    fn by_pair_heights(&self, row: &Row, layer: usize) -> usize {
        let base = self.base.max(0.01);
        let layers = |height: f32| {
            let height = if height > 0.0 { height } else { base };
            ((height / base).round() as usize).max(1)
        };
        let (a, b) = (layers(self.pair_heights.0), layers(self.pair_heights.1));
        if layer % (a + b) < a { row.a } else { row.b }
    }

    /// Of a pair laid by height, the share of the second filament that was asked
    /// for and the one the layers at `places` come to; none for any other row.
    /// Layers thicker than a turn step over whole turns of one of the two.
    pub fn second_by_height(&self, number: usize, places: &[Place]) -> Option<(f64, f64)> {
        let row = self.row(number)?;
        let pair = !row.takes_several();
        if !(self.by_height && row.custom && pair && row.pattern.is_empty())
            || row.goes_by_height()
            || places.is_empty()
        {
            return None;
        }
        let (a, b) = self.heights(row);
        let second = (places.iter())
            .filter(|place| self.at(number, **place) == row.b)
            .count();
        Some((
            f64::from(b / (a + b).max(0.01)),
            second as f64 / places.len() as f64,
        ))
    }

    /// How thick each filament of a pair is laid in the mode that goes by height
    /// (`compute_gradient_heights`).
    fn heights(&self, row: &Row) -> (f32, f32) {
        let of_b = row.mix_b as f32 / 100.0;
        let over = |share: f32| self.lower + share * (self.upper - self.lower);
        (over(1.0 - of_b), over(of_b))
    }

    /// How many layers each filament of a pair takes in turn
    /// (`compute_gradient_ratios`); rows made by the reference itself take one each.
    fn ratio(&self, row: &Row) -> (i64, i64) {
        let (a, b) = if !row.custom {
            (1, 1)
        } else if self.by_height {
            let (a, b) = self.heights(row);
            let unit = a.min(b).max(0.01);
            let layers = |height: f32| ((height / unit).round() as i64).max(1);
            (layers(a), layers(b))
        } else {
            let (of_a, of_b) = (100 - i64::from(row.mix_b), i64::from(row.mix_b));
            let more = (of_a.max(of_b) as f64 / of_a.min(of_b).max(1) as f64).round() as i64;
            match (of_a, of_b) {
                (_, 0) => (1, 0),
                (0, _) => (0, 1),
                _ if of_b >= of_a => (1, more.max(1)),
                _ => (more.max(1), 1),
            }
        };
        let common = common(a, b).max(1);
        (a / common, b / common)
    }
}

/// How many filaments the settings load.
fn loads(settings: &Settings) -> usize {
    let own = settings
        .texts("filament_diameter")
        .map_or(1, <[String]>::len);
    crate::filaments::count(settings).max(own)
}

/// The rows of a definition text, those with nothing in them left out.
fn texts(text: &str) -> impl Iterator<Item = &str> {
    text.split(';').filter(|row| !row.is_empty())
}

/// The greatest number that divides both.
fn common(a: i64, b: i64) -> i64 {
    if b == 0 { a } else { common(b, a % b) }
}

/// Whether a layer goes to the second filament where its layers are spread
/// evenly and every turn starts further on (`use_component_b_advanced_dither`).
fn spread(layer: i64, of_a: i64, of_b: i64) -> bool {
    if of_b <= 0 {
        return false;
    }
    if of_a <= 0 {
        return true;
    }
    let cycle = of_a + of_b;
    let mut step = cycle / 2 + 1;
    while common(step, cycle) != 1 {
        step += 1;
    }
    let phase = (layer / cycle) * (step % cycle) % cycle;
    let at = (layer % cycle + phase) % cycle;
    (at + 1) * of_b / cycle > at * of_b / cycle
}

/// The filaments of a turn of three or more, each as often as its weight says
/// and as evenly spread as can be (`build_weighted_gradient_sequence`).
fn in_turns(ids: &[usize], weights: &[i32]) -> Vec<usize> {
    let mut kept: Vec<(usize, i32)> = (ids.iter().copied())
        .zip(weights.iter().copied())
        .filter(|(_, weight)| *weight > 0)
        .collect();
    if kept.is_empty() {
        kept = ids.iter().map(|id| (*id, 1)).collect();
    }
    let shared = kept
        .iter()
        .fold(0, |all, (_, n)| common(all, i64::from(*n))) as i32;
    for (_, count) in &mut kept {
        *count /= shared;
    }
    let sum = |kept: &[(usize, i32)]| kept.iter().map(|(_, count)| count).sum::<i32>();
    let mut cycle = sum(&kept);
    if cycle > LONGEST_TURN {
        let scale = f64::from(LONGEST_TURN) / f64::from(cycle);
        for (_, count) in &mut kept {
            *count = ((f64::from(*count) * scale).round() as i32).max(1);
        }
        cycle = sum(&kept);
        while cycle > LONGEST_TURN {
            let mut most = 0;
            for index in 1..kept.len() {
                if kept[index].1 > kept[most].1 {
                    most = index;
                }
            }
            if kept[most].1 <= 1 {
                break;
            }
            kept[most].1 -= 1;
            cycle -= 1;
        }
    }
    let mut laid = vec![0; kept.len()];
    (0..cycle)
        .map(|at| {
            let behind = |index: usize| {
                f64::from((at + 1) * kept[index].1) / f64::from(cycle) - f64::from(laid[index])
            };
            let mut most = 0;
            for index in 1..kept.len() {
                if behind(index) > behind(most) {
                    most = index;
                }
            }
            laid[most] += 1;
            kept[most].0
        })
        .collect()
}

#[cfg(test)]
mod tests;
