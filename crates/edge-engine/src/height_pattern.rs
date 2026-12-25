//! "Color Pattern...": what a pattern makes of an object, and the pattern as
//! one thing among the object's height ranges (libslic3r's
//! HeightColourPattern.cpp and HeightPatternInput.cpp). A slice knows nothing
//! of it: it reads the ranges.

use std::sync::Arc;

use edge_3mf::{Band, Gap, GapUse, HeightPattern, LayerRange};

use super::{Bed, Failure, Model, refused};

/// Two heights closer than this are one.
const NEAR: f64 = 1e-4;
/// The most bands a count can ask for.
const MOST_BANDS: usize = 1_000_000;

/// Why a pattern makes nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatternProblem {
    NoSequence,
    FilamentsStartAtOne,
    /// A filament the project does not have, and how many it has.
    NoFilament(usize, usize),
    NoBandHeight,
    GapBelowZero,
    SequenceGapBelowZero,
    StartBelowZero,
    NoGapFilament,
    NoSequenceGapFilament,
    NoLayerHeight,
    NoHeight,
    NothingFits,
}

/// The layers an object is laid in without any height range: what a
/// pattern's edges are moved to.
#[derive(Clone, Debug, PartialEq)]
pub struct PatternGrid {
    pub layer_height: f64,
    /// Each layer's top, lowest first.
    pub tops: Vec<f64>,
    pub height: f64,
}

impl PatternGrid {
    pub fn top(&self) -> f64 {
        self.tops.last().copied().unwrap_or(self.height)
    }

    /// The height `layers` layers reach: the grid's own, not a multiple.
    pub fn start_of(&self, layers: f64) -> f64 {
        let skipped = layers.round().max(0.0) as usize;
        match (skipped, self.tops.len()) {
            (0, _) => 0.0,
            (_, 0) => skipped as f64 * self.layer_height,
            (_, count) => self.tops[skipped.min(count) - 1],
        }
    }

    /// The layer's edge nearest to `z`, the upper of two as near.
    fn nearest(&self, z: f64) -> f64 {
        let Some(last) = self.tops.last() else {
            return z;
        };
        if z <= 0.0 {
            return 0.0;
        }
        let at = self.tops.partition_point(|top| *top < z - 1e-9);
        let above = self.tops.get(at).unwrap_or(last);
        let below = if at == 0 { 0.0 } else { self.tops[at - 1] };
        if above - z <= z - below + 1e-9 {
            *above
        } else {
            below
        }
    }
}

/// What a pattern makes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Expansion {
    /// Bands and the gaps that print with a filament of their own, lowest
    /// first.
    pub made: Vec<Band>,
    /// How many of them are bands, and how many were asked for (0 up to the
    /// top).
    pub bands: usize,
    pub planned: usize,
    /// Bands too thin for the layers.
    pub dropped: usize,
    /// Whether the object ended before the last pass did.
    pub cut_off: bool,
    /// Whether the last band ends at the object's top and not its own.
    pub clipped: bool,
    pub last_filament: usize,
}

fn rounded(z: f64) -> f64 {
    (z * 1e6).round() / 1e6
}

fn same(band: &Band, range: &LayerRange) -> bool {
    (band.low - range.min_z).abs() < NEAR && (band.high - range.max_z).abs() < NEAR
}

fn overlaps(range: &LayerRange, band: &Band) -> bool {
    range.min_z < band.high - NEAR && range.max_z > band.low + NEAR
}

fn filament_of(range: &LayerRange) -> usize {
    let held = range.settings.iter().find(|(key, _)| key == "extruder");
    held.and_then(|(_, value)| value.trim().parse().ok())
        .unwrap_or(0)
}

/// Whether a range is still what the pattern wrote: its two settings and
/// nothing else.
fn untouched(band: &Band, range: &LayerRange) -> bool {
    let height = (range.settings.iter())
        .find(|(key, _)| key == "layer_height")
        .and_then(|(_, value)| value.trim().parse::<f64>().ok());
    same(band, range)
        && range.settings.len() == 2
        && filament_of(range) == band.filament
        && height.is_some_and(|height| (height - band.layer_height).abs() < NEAR)
}

fn range_of(band: &Band) -> LayerRange {
    LayerRange {
        min_z: band.low,
        max_z: band.high,
        settings: vec![
            ("extruder".into(), band.filament.to_string()),
            ("layer_height".into(), band.layer_height.to_string()),
        ],
    }
}

/// What is wrong with what was asked for, for a project of `filaments`.
pub fn pattern_problem(pattern: &HeightPattern, filaments: usize) -> Option<PatternProblem> {
    use PatternProblem::*;
    let known = |filament: usize| (filament > filaments).then_some(NoFilament(filament, filaments));
    if pattern.sequence.is_empty() {
        return Some(NoSequence);
    }
    for filament in &pattern.sequence {
        if *filament < 1 {
            return Some(FilamentsStartAtOne);
        }
        if let Some(problem) = known(*filament) {
            return Some(problem);
        }
    }
    // A number that is none is no height either.
    if !(pattern.band > 0.0 && pattern.band.is_finite()) {
        return Some(NoBandHeight);
    }
    let height = |value: f64| value >= 0.0 && value.is_finite();
    if !height(pattern.gap.height) {
        return Some(GapBelowZero);
    }
    if !height(pattern.sequence_gap.height) {
        return Some(SequenceGapBelowZero);
    }
    if !height(pattern.start) {
        return Some(StartBelowZero);
    }
    let gap = |gap: &Gap, none: PatternProblem| match gap.uses {
        GapUse::Fixed if gap.filament < 1 => Some(none),
        GapUse::Fixed => known(gap.filament),
        _ => None,
    };
    gap(&pattern.gap, NoGapFilament).or_else(|| {
        (pattern.sequence_gap.height > 0.0)
            .then(|| gap(&pattern.sequence_gap, NoSequenceGapFilament))
            .flatten()
    })
}

/// The bands and gaps a pattern makes of an object
/// (`expand_height_colour_pattern`).
pub fn expand_pattern(
    pattern: &HeightPattern,
    grid: &PatternGrid,
    filaments: usize,
) -> Result<Expansion, PatternProblem> {
    if let Some(problem) = pattern_problem(pattern, filaments) {
        return Err(problem);
    }
    if grid.layer_height.is_nan() || grid.layer_height <= 0.0 {
        return Err(PatternProblem::NoLayerHeight);
    }
    let top = grid.top();
    if top.is_nan() || top <= 0.0 {
        return Err(PatternProblem::NoHeight);
    }
    let edge = |z: f64| rounded(if pattern.snap { grid.nearest(z) } else { z });
    let count = pattern.sequence.len();
    let mut out = Expansion {
        planned: pattern.repeat.saturating_mul(count).min(MOST_BANDS),
        ..Expansion::default()
    };
    // Each band made with its place among those asked for.
    let mut bands: Vec<(usize, Band)> = Vec::new();
    let mut stopped = false;
    let mut z = pattern.start;
    for at in 0.. {
        if (pattern.repeat > 0 && at >= out.planned) || at >= MOST_BANDS {
            break;
        }
        let low = rounded(z);
        let gap = if (at + 1) % count == 0 {
            &pattern.sequence_gap
        } else {
            &pattern.gap
        };
        z = low + pattern.band + gap.height;
        if low >= top - NEAR {
            stopped = true;
            break;
        }
        let high = rounded(low + pattern.band);
        let band = Band {
            low: edge(low),
            high: edge(high).min(rounded(top)),
            filament: pattern.sequence[at % count],
            layer_height: grid.layer_height,
            gap: false,
        };
        let clipped = high > top + NEAR;
        if band.high - band.low < NEAR {
            out.dropped += 1;
            continue;
        }
        bands.push((at, band));
        out.clipped = clipped;
        out.last_filament = band.filament;
        if clipped {
            stopped = at + 1 < out.planned;
            break;
        }
    }
    out.bands = bands.len();
    if bands.is_empty() {
        return Err(PatternProblem::NothingFits);
    }
    out.cut_off = pattern.repeat > 0 && stopped && out.bands < out.planned;
    // The gaps between two bands; none before the first or after the last.
    // Each kind of gap goes through the sequence by itself, the one inside a
    // pass from the last filament on.
    let (mut inner, mut outer) = (count - 1, 0);
    for (at, (_, band)) in bands.iter().enumerate() {
        if let Some((before, below)) = at.checked_sub(1).map(|at| &bands[at])
            && band.low - below.high > NEAR
        {
            let passes = (before + 1) % count == 0;
            let (gap, cursor) = if passes {
                (&pattern.sequence_gap, &mut outer)
            } else {
                (&pattern.gap, &mut inner)
            };
            let filament = match gap.uses {
                GapUse::Object => None,
                GapUse::Fixed => Some(gap.filament),
                GapUse::Sequence => Some(next_in(
                    &pattern.sequence,
                    cursor,
                    below.filament,
                    band.filament,
                )),
            };
            out.made.extend(filament.map(|filament| Band {
                low: below.high,
                high: band.low,
                filament,
                layer_height: grid.layer_height,
                gap: true,
            }));
        }
        out.made.push(*band);
    }
    Ok(out)
}

/// The sequence's next filament for a gap: one that neither band beside it
/// has, else one the band below has not, else the next.
fn next_in(sequence: &[usize], cursor: &mut usize, below: usize, above: usize) -> usize {
    let from = *cursor;
    let places = || (0..sequence.len()).map(|step| (from + step) % sequence.len());
    let at = places()
        .find(|at| sequence[*at] != below && sequence[*at] != above)
        .or_else(|| places().find(|at| sequence[*at] != below))
        .unwrap_or(from % sequence.len());
    *cursor = at + 1;
    sequence[at]
}

/// The ranges these bands lie over, but those the pattern `own` made, which
/// go as it is made again.
pub fn pattern_clashes(
    ranges: &[LayerRange],
    made: &[Band],
    own: Option<&HeightPattern>,
) -> Vec<[f64; 2]> {
    (ranges.iter())
        .filter(|range| !own.is_some_and(|own| own.made.iter().any(|band| same(band, range))))
        .filter(|range| made.iter().any(|band| overlaps(range, band)))
        .map(|range| [range.min_z, range.max_z])
        .collect()
}

/// Whether a range is a pattern's, still as it wrote it: such a one is shown
/// with its pattern and not by itself.
pub fn pattern_owns(patterns: &[HeightPattern], range: &LayerRange) -> bool {
    (patterns.iter())
        .flat_map(|pattern| &pattern.made)
        .any(|band| untouched(band, range))
}

/// What was done by hand to a range a pattern made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandEdit {
    /// None is at its place: moved or taken away.
    Gone,
    /// It prints with this filament.
    Filament(usize),
    /// It has another layer height, or settings of its own besides.
    Settings,
}

/// The ranges a pattern made that are not as it made them, each with its
/// number among the bands (none for a gap's).
pub fn pattern_edits(
    ranges: &[LayerRange],
    pattern: &HeightPattern,
) -> Vec<(Option<usize>, Band, HandEdit)> {
    let mut number = 0;
    let mut edits = Vec::new();
    for band in &pattern.made {
        number += usize::from(!band.gap);
        let edit = match ranges.iter().find(|range| same(band, range)) {
            None => HandEdit::Gone,
            Some(range) if untouched(band, range) => continue,
            Some(range) if filament_of(range) != band.filament => {
                HandEdit::Filament(filament_of(range))
            }
            Some(_) => HandEdit::Settings,
        };
        edits.push(((!band.gap).then_some(number), *band, edit));
    }
    edits
}

/// What is wrong with a pattern an object has.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PatternHealth {
    pub modified: bool,
    /// The filaments it uses that the project does not have.
    pub missing: Vec<usize>,
    /// Whether it was made for another layer height.
    pub stale: bool,
}

impl PatternHealth {
    pub fn of(
        ranges: &[LayerRange],
        pattern: &HeightPattern,
        filaments: usize,
        layer_height: f64,
    ) -> PatternHealth {
        let mut missing: Vec<usize> = (pattern.made.iter())
            .map(|band| band.filament)
            .filter(|filament| *filament > filaments)
            .collect();
        missing.sort_unstable();
        missing.dedup();
        PatternHealth {
            modified: !pattern_edits(ranges, pattern).is_empty(),
            missing,
            stale: (pattern.made.iter())
                .any(|band| (band.layer_height - layer_height).abs() > NEAR),
        }
    }

    pub fn is_well(&self) -> bool {
        *self == PatternHealth::default()
    }
}

/// The filament changes of an object from one filament to the next, lowest
/// first: it prints with `base` where no band is
/// (`estimate_height_pattern_changes`).
pub fn pattern_changes(made: &[Band], top: f64, base: usize) -> Vec<[usize; 2]> {
    let Some(first) = made.first() else {
        return Vec::new();
    };
    let mut now = if first.low < NEAR {
        first.filament
    } else {
        base
    };
    let mut changes = Vec::new();
    let mut to = |filament: usize| {
        if filament != now {
            changes.push([now, filament]);
            now = filament;
        }
    };
    let mut z = 0.0;
    for band in made {
        if band.low - z > NEAR {
            to(base);
        }
        to(band.filament);
        z = band.high;
    }
    if top - z > NEAR {
        to(base);
    }
    changes
}

impl Model {
    fn patterns_of(&self, object: u64) -> Result<(usize, Vec<HeightPattern>), Failure> {
        let at = self.object_at(object)?;
        Ok((at, self.objects[at].height_patterns().to_vec()))
    }

    fn set_patterns(
        &mut self,
        bed: Option<&Bed>,
        at: usize,
        mut ranges: Vec<LayerRange>,
        patterns: Vec<HeightPattern>,
    ) {
        ranges.sort_by(|a, b| a.min_z.total_cmp(&b.min_z));
        self.settle(bed);
        let kept = self
            .object_kept(at)
            .with_height_ranges(&ranges)
            .with_height_patterns(patterns);
        self.objects[at].kept = Some(Arc::new(kept));
        self.restamp(at);
    }

    /// Gives an object a pattern, in the place of the one of its number, or
    /// a new one (number 0). Every range its bands lie over goes. Answers
    /// its number.
    pub fn set_height_pattern(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
        mut pattern: HeightPattern,
        made: Vec<Band>,
    ) -> Result<u32, Failure> {
        let (at, mut patterns) = self.patterns_of(object)?;
        if made.is_empty() {
            return Err(refused("No band fits inside the object."));
        }
        let mut ranges = self.objects[at].layer_ranges();
        let held = patterns.iter().position(|held| held.id == pattern.id);
        if let Some(held) = held {
            ranges.retain(|range| !patterns[held].made.iter().any(|band| same(band, range)));
        } else {
            pattern.id = patterns.iter().map(|held| held.id).max().unwrap_or(0) + 1;
        }
        ranges.retain(|range| !made.iter().any(|band| overlaps(range, band)));
        ranges.extend(made.iter().map(range_of));
        pattern.made = made;
        let id = pattern.id;
        match held {
            Some(held) => patterns[held] = pattern,
            None => patterns.push(pattern),
        }
        self.set_patterns(bed, at, ranges, patterns);
        Ok(id)
    }

    /// Takes a pattern away: with its ranges, or without, which leaves them
    /// as ranges like any other ("Detach").
    pub fn remove_height_pattern(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
        pattern: u32,
        with_ranges: bool,
    ) -> Result<(), Failure> {
        let (at, mut patterns) = self.patterns_of(object)?;
        let held = (patterns.iter().position(|held| held.id == pattern))
            .ok_or_else(|| refused("the object has no such color pattern"))?;
        let gone = patterns.remove(held);
        let mut ranges = self.objects[at].layer_ranges();
        if with_ranges {
            ranges.retain(|range| !gone.made.iter().any(|band| same(band, range)));
        }
        self.set_patterns(bed, at, ranges, patterns);
        Ok(())
    }

    /// Puts back the ranges of a pattern that were changed by hand, and no
    /// other. What was made by hand over one of them goes.
    pub fn reset_height_pattern_bands(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
        pattern: u32,
    ) -> Result<(), Failure> {
        let (at, patterns) = self.patterns_of(object)?;
        let held = (patterns.iter().find(|held| held.id == pattern))
            .ok_or_else(|| refused("the object has no such color pattern"))?;
        let mut ranges = self.objects[at].layer_ranges();
        for (_, band, _) in pattern_edits(&ranges, held) {
            ranges.retain(|range| !overlaps(range, &band));
            ranges.push(range_of(&band));
        }
        self.set_patterns(bed, at, ranges, patterns);
        Ok(())
    }
}

#[cfg(test)]
#[path = "height_pattern/tests.rs"]
mod tests;
