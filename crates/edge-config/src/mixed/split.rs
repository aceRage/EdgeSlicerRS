//! A layer split into thinner ones that go through the filaments of a mix in
//! turn (PrintObjectSlice.cpp `build_local_z_plan`,
//! `MixedSublayerMethod::Subdivide`): each as thick as the filament's part of
//! the mix says, between the least and the most the project allows. A filament
//! may come more than once in a layer.

use super::{Mixed, Pass, Row, Turns, common};

const EPSILON: f64 = 1e-4;

/// How a project has layers split.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Splitting {
    /// The least a thinner layer is, in mm (`mixed_filament_height_lower_bound`).
    pub least: f64,
    /// The most (`mixed_filament_height_upper_bound`).
    pub most: f64,
    /// How thick the first and the second filament are to be, whatever the mix
    /// is; none where 0 (`mixed_color_layer_height_a`, `_b`).
    pub asked: [f64; 2],
    /// Whether three or more share a layer among them all, what one is short of
    /// going over to the next (`dithering_local_z_direct_multicolor`), and not
    /// two of them by turns.
    pub direct: bool,
}

/// Where a mix is in its turns, going up an object.
#[derive(Clone, Debug, Default)]
pub struct Turn {
    /// The thinner layers laid so far, or the layers where two of several share
    /// each.
    count: usize,
    /// What each filament is short of, in mm.
    short: Vec<f64>,
}

/// Two filaments that share a layer, and how much of a hundred the second has.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pair {
    a: usize,
    b: usize,
    second: i32,
}

impl Mixed {
    /// What a layer `height` thick of `number` is laid in, from the bottom up;
    /// a single one, or none, where it is not split. `up` is how far up a
    /// gradient it is, from 0 to 1. `alone` says that no other split mix is on
    /// the layer: of two unlike thinner layers the lower one is then the
    /// thinner. The first filament of a single one is not to be used: such a
    /// layer goes to the filament whose turn it is.
    pub fn split_up(
        &self,
        number: usize,
        how: &Splitting,
        height: f64,
        up: Option<f64>,
        alone: bool,
        turn: &mut Turn,
    ) -> Vec<Pass> {
        let Some(row) = self.row(number).filter(|row| row.splits()) else {
            return Vec::new();
        };
        let least = how.least.max(0.01);
        let most = how.most.max(least);
        let [first, second] = how.asked.map(|asked| asked.max(0.0));
        let asked = first > EPSILON || second > EPSILON;
        let several = row.ids.len() >= 3 && row.ids.iter().all(|id| self.is_loaded(*id));
        let settled = |heights: Vec<f64>| settled(heights, height, least, most);
        if several && how.direct && !asked {
            let weights = row.weights_of_ids();
            let heights = settled(row.shared_heights(&weights, height, least, most));
            let filaments = shared_filaments(&row.ids, &weights, &heights, &mut turn.short);
            return passes(filaments, heights);
        }
        let cycle = if several { row.pairs() } else { Vec::new() };
        let pair = match cycle.is_empty() {
            true => Pair {
                a: row.a,
                b: row.b,
                second: row.mix_b.clamp(0, 100),
            },
            false => cycle[turn.count % cycle.len()],
        };
        if pair.a == pair.b || !self.is_loaded(pair.a) || !self.is_loaded(pair.b) {
            return Vec::new();
        }
        // Each at least as a hundredth, both being there.
        let ramp = up.filter(|_| row.gradient && row.a != row.b).map(|up| {
            let of_a = row.shares(up, &[row.a, row.b])[0].clamp(0.01, 0.99);
            [of_a * height, (1.0 - of_a) * height]
        });
        let wanted = ramp.unwrap_or_else(|| {
            let of_b = f64::from(pair.second) / 100.0;
            [1.0 - of_b, of_b].map(|part| least + part * (most - least))
        });
        let mut heights = settled(if asked {
            as_asked(height, least, most, first, second)
        } else if ramp.is_some() {
            in_two(height, least, most, wanted[1], wanted[0])
        } else if cycle.is_empty() {
            alternating(height, least, most, wanted[0], wanted[1])
        } else {
            in_two(height, least, most, wanted[0], wanted[1])
        });
        if alone && ramp.is_none() && !asked && heights.len() == 2 && heights[0] > heights[1] {
            heights.swap(0, 1);
        }
        let a_first = match ramp {
            _ if asked => true,
            // The second is below, as thick as it is to be.
            Some(_) => false,
            None => starts_with_a(&heights, wanted, turn.count),
        };
        turn.count += match cycle.is_empty() {
            true => heights.len(),
            false => 1,
        };
        let filaments = (0..heights.len()).map(|at| match (at % 2 == 0) == a_first {
            true => pair.a,
            false => pair.b,
        });
        passes(filaments.collect(), heights)
    }

    fn is_loaded(&self, filament: usize) -> bool {
        (1..=self.loaded).contains(&filament)
    }
}

impl Row {
    /// How much of each of its three or more filaments there is; as much of each
    /// where that isn't said (`decode_gradient_component_weights`).
    fn weights_of_ids(&self) -> Vec<i32> {
        let weights: Vec<i32> = self.weights.iter().map(|weight| (*weight).max(0)).collect();
        match weights.len() == self.ids.len() && weights.iter().any(|weight| *weight > 0) {
            true => weights,
            false => vec![1; self.ids.len()],
        }
    }

    /// Which two of three or more share each layer, layer by layer over again
    /// (`build_local_z_pair_cycle_for_row`). Of four or more the first two and
    /// the next two do; the others are not laid, as in the reference.
    fn pairs(&self) -> Vec<Pair> {
        if self.turns == Turns::Pair {
            return Vec::new();
        }
        let weights = self.weights_of_ids();
        let which: &[(usize, usize)] = match self.ids.len() {
            0..=2 => return Vec::new(),
            3 => &[(0, 1), (0, 2), (1, 2)],
            _ => &[(0, 1), (2, 3)],
        };
        let pairs: Vec<Option<Pair>> = (which.iter())
            .map(|(a, b)| {
                let of_b = f64::from(weights[*b]) / f64::from((weights[*a] + weights[*b]).max(1));
                (self.ids[*a] != self.ids[*b]).then_some(Pair {
                    a: self.ids[*a],
                    b: self.ids[*b],
                    second: ((100.0 * of_b).round() as i32).clamp(1, 99),
                })
            })
            .collect();
        // None at all where two of them are the same.
        let Some(pairs) = pairs.into_iter().collect::<Option<Vec<_>>>() else {
            return Vec::new();
        };
        let counts = which
            .iter()
            .map(|(a, b)| (weights[*a] + weights[*b]).max(1))
            .collect();
        let longest = match self.most_split {
            2.. => (self.most_split as usize / 2).max(1),
            _ => super::LONGEST_TURN as usize,
        };
        (spread_out(counts, longest.min(super::LONGEST_TURN as usize)).into_iter())
            .map(|at| pairs[at])
            .collect()
    }

    /// How thick the thinner layers are that three or more share by `weights`,
    /// the thickest first (`build_local_z_direct_multicolor_pass_heights`).
    fn shared_heights(&self, weights: &[i32], height: f64, least: f64, most: f64) -> Vec<f64> {
        let (fewest, greatest) = counts(height, least, most);
        let weights: Vec<f64> = (weights.iter())
            .filter(|weight| **weight > 0)
            .map(|weight| f64::from(*weight))
            .collect();
        let all: f64 = weights.iter().sum();
        let mut bins: Vec<f64> = weights.iter().map(|own| height * own / all).collect();
        let ideal: usize = (bins.iter())
            .map(|own| ((own - EPSILON) / most).ceil().max(1.0) as usize)
            .sum();
        let mut limit = greatest;
        if self.most_split >= 2 {
            limit = limit.min(self.most_split as usize);
        }
        let limit = limit.max(fewest);
        let wanted = bins.len().max(ideal).clamp(fewest, limit);
        while bins.len() > wanted {
            bins.sort_by(f64::total_cmp);
            let two = bins.remove(0) + bins.remove(0);
            bins.push(two);
        }
        while bins.len() < wanted {
            let mut thickest = 0;
            for at in 1..bins.len() {
                if bins[at] > bins[thickest] {
                    thickest = at;
                }
            }
            let own = bins[thickest];
            if own < 2.0 * least - EPSILON {
                break;
            }
            bins[thickest] = (own * 0.5).clamp(least, own - least);
            bins.push(own - bins[thickest]);
        }
        bins.sort_by(|a, b| b.total_cmp(a));
        for own in &mut bins {
            *own = own.clamp(least, most);
        }
        if fitted(&mut bins, height, least, most) {
            return bins;
        }
        (fewest..=wanted)
            .rev()
            .find_map(|count| {
                let mut even = vec![height / count as f64; count];
                fitted(&mut even, height, least, most).then_some(even)
            })
            .unwrap_or_else(|| evenly(height, least, most))
    }
}

fn passes(filaments: Vec<usize>, heights: Vec<f64>) -> Vec<Pass> {
    (filaments.into_iter().zip(heights))
        .map(|(filament, height)| Pass { filament, height })
        .collect()
}

/// The fewest and the most thinner layers there can be.
fn counts(height: f64, least: f64, most: f64) -> (usize, usize) {
    let fewest = ((height - EPSILON) / most).ceil().max(1.0) as usize;
    let greatest = ((height + EPSILON) / least).floor().max(1.0) as usize;
    (fewest, greatest)
}

/// Makes `heights` come to `height`, from the last one on, and says whether they
/// can within the bounds (`fit_pass_heights_to_interval`).
fn fitted(heights: &mut [f64], height: f64, least: f64, most: f64) -> bool {
    let within = |own: f64| own >= least - EPSILON && own <= most + EPSILON;
    let mut left = height - heights.iter().sum::<f64>();
    let Some(last) = heights.last_mut() else {
        return false;
    };
    if left.abs() > EPSILON {
        if within(*last + left) {
            *last += left;
            left = 0.0;
        } else {
            for own in heights.iter_mut().rev() {
                let room = if left > 0.0 {
                    most - *own
                } else {
                    *own - least
                };
                if left.abs() <= EPSILON || room <= EPSILON {
                    continue;
                }
                let take = room.min(left.abs()).copysign(left);
                *own += take;
                left -= take;
            }
        }
    }
    left.abs() <= 1e-6 && heights.iter().all(|own| within(*own))
}

/// `heights` within the bounds, or as many as fit, all alike, where they can't be
/// (`sanitize_local_z_pass_heights`).
fn settled(mut heights: Vec<f64>, height: f64, least: f64, most: f64) -> Vec<f64> {
    for own in &mut heights {
        *own = own.clamp(least, most);
    }
    match fitted(&mut heights, height, least, most) {
        true => heights,
        false => evenly(height, least, most),
    }
}

/// Thinner layers all alike (`build_uniform_local_z_pass_heights`).
fn evenly(height: f64, least: f64, most: f64) -> Vec<f64> {
    let (fewest, greatest) = counts(height, least, most);
    let mut count = fewest;
    if greatest >= fewest {
        let middle = (height / (0.5 * (least + most))).round().max(1.0) as usize;
        count = middle.clamp(fewest, greatest);
    }
    if count == 1 && height >= 2.0 * least - EPSILON && greatest >= 2 {
        count = 2;
    }
    vec![height / count as f64; count]
}

/// Two in turns, as thick to each other as `a` and `b` are; as often as comes
/// nearest to that (`build_local_z_alternating_pass_heights`).
fn alternating(height: f64, least: f64, most: f64, a: f64, b: f64) -> Vec<f64> {
    if height < 2.0 * least - EPSILON {
        return vec![height];
    }
    let of_a = a / (a + b);
    let (fewest, greatest) = counts(height, least, most);
    // Always as many of the one as of the other.
    let greatest = (greatest / 2).max(1);
    let fewest = fewest.div_ceil(2).max(1).min(greatest);
    let middle = (height / (0.5 * (least + most))).round().max(2.0) as usize;
    let middle = middle.div_ceil(2).clamp(fewest, greatest);
    struct Best {
        heights: Vec<f64>,
        off: f64,
        far: usize,
        thickest: f64,
    }
    let mut best: Option<Best> = None;
    for pairs in fewest..=greatest {
        let both = height / pairs as f64;
        let (low, high) = (least.max(both - most), most.min(both - least));
        if low > high + EPSILON {
            continue;
        }
        let own_a = (both * of_a).max(low).min(high);
        let mut heights = [own_a, both - own_a].repeat(pairs);
        if !fitted(&mut heights, height, least, most) {
            continue;
        }
        let own = Best {
            heights,
            off: (own_a / both - of_a).abs(),
            far: pairs.abs_diff(middle),
            thickest: own_a.max(both - own_a),
        };
        // Nearest to the mix, then to the middle thickness, then the thinnest,
        // then the most.
        let better = best.as_ref().is_none_or(|best| {
            let alike = |a: f64, b: f64| (a - b).abs() <= 1e-6;
            if !alike(own.off, best.off) {
                own.off < best.off
            } else if own.far != best.far {
                own.far < best.far
            } else {
                own.thickest < best.thickest || alike(own.thickest, best.thickest)
            }
        });
        if better {
            best = Some(own);
        }
    }
    best.map_or_else(|| evenly(height, least, most), |best| best.heights)
}

/// One of each, as thick to each other as `a` and `b` are
/// (`build_local_z_two_pass_heights`).
fn in_two(height: f64, least: f64, most: f64, a: f64, b: f64) -> Vec<f64> {
    if height < 2.0 * least - EPSILON || height > 2.0 * most + EPSILON {
        return vec![height];
    }
    let (low, high) = (least.max(height - most), most.min(height - least));
    if low > high + EPSILON {
        return vec![height];
    }
    let own_a = (height * a / (a + b)).max(low).min(high);
    let mut heights = vec![own_a, height - own_a];
    match fitted(&mut heights, height, least, most) {
        true => heights,
        false => vec![height],
    }
}

/// As thick as the project asks, in turns, what is left coming last
/// (`build_local_z_pass_heights`).
fn as_asked(height: f64, least: f64, most: f64, a: f64, b: f64) -> Vec<f64> {
    let unit: Vec<f64> = ([a, b].into_iter())
        .filter(|own| *own > EPSILON)
        .map(|own| own.clamp(least, most))
        .collect();
    let mut heights = Vec::new();
    let mut laid = 0.0;
    for own in unit.iter().cycle() {
        if laid + own >= height - EPSILON {
            break;
        }
        heights.push(*own);
        laid += own;
    }
    if height - laid > EPSILON {
        heights.push(height - laid);
    }
    match fitted(&mut heights, height, least, most) {
        true => heights,
        false => evenly(height, least, most),
    }
}

/// Whether the first filament is below: where that brings each nearer to how
/// thick it is `wanted`, and in turns where both are to be alike
/// (`choose_local_z_start_with_component_a`).
fn starts_with_a(heights: &[f64], wanted: [f64; 2], count: usize) -> bool {
    let off = |first: usize| -> f64 {
        (heights.iter().enumerate())
            .map(|(at, own)| (own - wanted[(at + first) % 2]).abs())
            .sum()
    };
    let (a_first, b_first) = (off(0), off(1));
    if (a_first - b_first).abs() > 1e-6 {
        a_first < b_first
    } else if (wanted[0] - wanted[1]).abs() <= 1e-6 {
        count.is_multiple_of(2)
    } else {
        wanted[0] >= wanted[1]
    }
}

/// Which filament has each of `heights`: always the one that is shortest of what
/// its weight gives it, though rather not the same twice running
/// (`build_local_z_direct_multicolor_sequence`).
fn shared_filaments(
    ids: &[usize],
    weights: &[i32],
    heights: &[f64],
    short: &mut Vec<f64>,
) -> Vec<usize> {
    let parts: Vec<(usize, f64)> = (ids.iter().copied())
        .zip(weights.iter().map(|weight| f64::from(*weight)))
        .filter(|(_, weight)| *weight > 0.0)
        .collect();
    let count = parts.len();
    if short.len() != count {
        *short = vec![0.0; count];
    }
    let height: f64 = heights.iter().sum();
    let all: f64 = parts.iter().map(|part| part.1).sum();
    for (own, (_, weight)) in short.iter_mut().zip(&parts) {
        *own += height * weight / all;
    }
    let mut before = None;
    let filaments = (heights.iter())
        .map(|height| {
            let score = |at: usize| match before == Some(at) {
                true => short[at] - 0.35 * height,
                false => short[at],
            };
            let mut best = 0;
            for at in 1..count {
                let alike = |a: f64, b: f64| (a - b).abs() <= 1e-9;
                let better = if !alike(score(at), score(best)) {
                    score(at) > score(best)
                } else if !alike(short[at], short[best]) {
                    short[at] > short[best]
                } else {
                    parts[at].0 < parts[best].0
                };
                if better {
                    best = at;
                }
            }
            short[best] -= height;
            before = Some(best);
            parts[best].0
        })
        .collect();
    let over = short.iter().sum::<f64>() / count.max(1) as f64;
    for own in short.iter_mut() {
        *own -= over;
    }
    filaments
}

/// Each of `counts` by its place, as often as it says and evenly spread, no
/// longer than `longest` in all (`build_weighted_gradient_sequence`,
/// `reduce_weight_counts_to_cycle_limit` of PrintObjectSlice.cpp).
fn spread_out(mut counts: Vec<i32>, longest: usize) -> Vec<usize> {
    let shared = (counts.iter()).fold(0, |all, own| common(all, i64::from(*own))) as i32;
    for own in &mut counts {
        *own /= shared.max(1);
    }
    let sum = |counts: &[i32]| counts.iter().sum::<i32>() as usize;
    if sum(&counts) > longest {
        counts = match longest < counts.len() {
            // Once each, those there is most of.
            true => {
                let mut order: Vec<usize> = (0..counts.len()).collect();
                order.sort_by_key(|at| (-counts[*at], *at));
                let mut kept = vec![0; counts.len()];
                for at in &order[..longest] {
                    kept[*at] = 1;
                }
                kept
            }
            // Once each, and what is left by what each has more than that.
            false => {
                let more: Vec<i32> = counts.iter().map(|own| own - 1).collect();
                let slots = longest - counts.len();
                let all = f64::from(more.iter().sum::<i32>());
                let exact: Vec<f64> = (more.iter())
                    .map(|own| slots as f64 * f64::from(*own) / all)
                    .collect();
                let mut kept: Vec<i32> = exact.iter().map(|own| 1 + own.floor() as i32).collect();
                let mut order: Vec<usize> = (0..counts.len()).filter(|at| more[*at] > 0).collect();
                order.sort_by(|a, b| {
                    (exact[*b].fract().total_cmp(&exact[*a].fract()))
                        .then(more[*b].cmp(&more[*a]))
                        .then(a.cmp(b))
                });
                let missing = longest.saturating_sub(sum(&kept));
                for at in order.into_iter().take(missing) {
                    kept[at] += 1;
                }
                kept
            }
        };
    }
    let cycle = sum(&counts);
    let mut laid = vec![0; counts.len()];
    (0..cycle)
        .map(|turn| {
            let behind = |at: usize| {
                (turn + 1) as f64 * f64::from(counts[at]) / cycle as f64 - f64::from(laid[at])
            };
            let mut most = usize::MAX;
            for at in (0..counts.len()).filter(|at| counts[*at] > 0) {
                if most == usize::MAX || behind(at) > behind(most) {
                    most = at;
                }
            }
            laid[most] += 1;
            most
        })
        .collect()
}
