//! A layer split into one thinner layer for each filament of a mix
//! (MixedSublayer.cpp, `MixedSublayerMethod::Ratio`): how thick each is and
//! which goes first.

use super::{Mixed, Row, Way};

const EPSILON: f64 = 1e-6;

/// A filament of a mix on one layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub filament: usize,
    /// Its share of the layer; those of a layer come to 1.
    pub share: f64,
    /// The thinnest it is laid, in mm.
    pub thinnest: f64,
}

/// What one filament lays of a layer, over what those before it laid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pass {
    pub filament: usize,
    /// How thick it is, in mm.
    pub height: f64,
}

/// What a mix is owed from layer to layer going up an object
/// (`MixedRatioRowState`).
#[derive(Clone, Debug, Default)]
pub struct Owed {
    /// How much more (or less) than was laid each filament should have had, in
    /// mm, in the order of the layer's parts.
    carried: Vec<f64>,
    /// The filament on top of the layer below.
    last: Option<usize>,
}

impl Mixed {
    /// How the layers of `number` are laid, with what the project's settings
    /// say where the row leaves it to them (`mixed_sublayer_effective_method`):
    /// `shared` for `enable_mixed_color_sublayer`, `split` for
    /// `dithering_local_z_mode`. Never [`Way::AsSet`].
    pub fn way(&self, number: usize, shared: bool, split: bool) -> Way {
        let Some(row) = self.row(number) else {
            return Way::Whole;
        };
        match row.way {
            Way::AsSet if split => Way::Split,
            Way::AsSet if shared => Way::Shared,
            Way::AsSet if row.gradient && row.a != row.b => Way::Split,
            Way::AsSet => Way::Whole,
            own => own,
        }
    }

    /// The share each filament of `number` has of a layer, `up` being how far up
    /// a gradient it is, from 0 to 1 (`mixed_ratio_components`). A filament with
    /// none of a gradient's layer is listed all the same, so that the list is
    /// the same on every layer. Empty where fewer than two filaments are left,
    /// and for a row whose layers cannot be split so (a pattern, a picture).
    pub fn shares(&self, number: usize, up: Option<f64>) -> Vec<(usize, f64)> {
        let Some(row) = self.row(number).filter(|row| row.splits()) else {
            return Vec::new();
        };
        let up = up.filter(|_| row.gradient);
        let asked: Vec<(usize, f64)> = if !row.stops.is_empty() {
            let filaments = row.stop_filaments();
            let shares = match up {
                Some(up) => row.shares(up, &filaments),
                None => (filaments.iter())
                    .map(|own| {
                        (row.stops.iter())
                            .filter(|stop| stop.filament == *own)
                            .count() as f64
                    })
                    .collect(),
            };
            filaments.into_iter().zip(shares).collect()
        } else if row.takes_several() {
            let weights: Vec<f64> = (row.weights.iter())
                .map(|weight| f64::from((*weight).max(0)))
                .collect();
            let even = weights.len() != row.ids.len() || weights.iter().sum::<f64>() <= 0.0;
            (row.ids.iter().enumerate())
                .map(|(at, filament)| (*filament, if even { 1.0 } else { weights[at] }))
                .collect()
        } else if let Some(up) = up {
            let shares = row.shares(up, &[row.a, row.b]);
            [row.a, row.b].into_iter().zip(shares).collect()
        } else {
            let second = f64::from(row.mix_b.clamp(0, 100)) / 100.0;
            vec![(row.a, 1.0 - second), (row.b, second)]
        };
        let mut parts: Vec<(usize, f64)> = Vec::new();
        for (filament, share) in asked {
            let loaded = (1..=self.loaded).contains(&filament);
            if !loaded || (up.is_none() && share <= EPSILON) {
                continue;
            }
            match parts.iter_mut().find(|part| part.0 == filament) {
                Some(part) => part.1 += share,
                None => parts.push((filament, share)),
            }
        }
        let all: f64 = parts.iter().map(|part| part.1).sum();
        if parts.len() < 2 || all <= EPSILON {
            return Vec::new();
        }
        for part in &mut parts {
            part.1 /= all;
        }
        parts
    }
}

impl Row {
    /// Whether its layers can be split at all: not where a pattern or a picture
    /// says what is laid where (`local_z_eligible_mixed_row`).
    pub fn splits(&self) -> bool {
        self.pattern.is_empty() && self.turns != super::Turns::Picture
    }

    /// Whether it is made of three or more by their weights. The reference
    /// keeps to the first two of them where the row says "simple" (`m2`), but
    /// for Ratio layers (`mixed_ratio_components`); the only rows of three that
    /// say so are those it makes of Bambu Studio's, whose third filament it
    /// then never lays.
    pub fn takes_several(&self) -> bool {
        self.ids.len() >= 3
    }
}

/// How a layer `height` thick is shared out, from the bottom up
/// (`plan_mixed_ratio_layer`). A filament whose part would be thinner than it
/// may be is left out and has it on a later layer; where all would be, the one
/// owed most has the layer to itself. The heights always come to `height`.
///
/// `ascending` puts the lowest filament number at the bottom; otherwise the
/// filament on top of the layer below goes on, so that no layer begins with a
/// change of filament.
pub fn share_out(parts: &[Part], height: f64, ascending: bool, owed: &mut Owed) -> Vec<Pass> {
    let count = parts.len();
    if count == 0 || height <= EPSILON {
        return Vec::new();
    }
    if owed.carried.len() != count {
        owed.carried = vec![0.0; count];
    }
    // What a filament that has none of this layer is still owed goes to the
    // others by their shares: kept, it would come out much later as a layer of
    // a colour the gradient has left behind.
    let has_some = |part: &Part| part.share > EPSILON;
    let active: f64 = (parts.iter().filter(|part| has_some(part)))
        .map(|part| part.share)
        .sum();
    let mut left = 0.0;
    for (part, carried) in parts.iter().zip(&mut owed.carried) {
        if !has_some(part) {
            left += std::mem::take(carried);
        }
    }
    if active > EPSILON && left != 0.0 {
        for (part, carried) in parts.iter().zip(&mut owed.carried) {
            if has_some(part) {
                *carried += left * part.share / active;
            }
        }
    }
    let wanted: Vec<f64> = (parts.iter().zip(&owed.carried))
        .map(|(part, carried)| part.share * height + carried)
        .collect();
    // Those thick enough share the layer; one that the sharing makes too thin
    // drops out, the thinnest first.
    let mut taking: Vec<bool> = (parts.iter().zip(&wanted))
        .map(|(part, wanted)| wanted + EPSILON >= part.thinnest.max(EPSILON))
        .collect();
    let mut heights = vec![0.0; count];
    loop {
        let all: f64 = (wanted.iter().zip(&taking))
            .filter(|(_, takes)| **takes)
            .map(|(wanted, _)| wanted)
            .sum();
        if all <= EPSILON {
            taking.fill(false);
            break;
        }
        for (own, (wanted, takes)) in heights.iter_mut().zip(wanted.iter().zip(&taking)) {
            *own = if *takes { height * wanted / all } else { 0.0 };
        }
        let mut worst: Option<usize> = None;
        for at in 0..count {
            if taking[at]
                && heights[at] + EPSILON < parts[at].thinnest
                && worst.is_none_or(|worst| heights[at] < heights[worst])
            {
                worst = Some(at);
            }
        }
        let Some(worst) = worst else {
            break;
        };
        taking[worst] = false;
    }
    if !taking.contains(&true) {
        let mut most: Option<usize> = None;
        for at in 0..count {
            if has_some(&parts[at]) && most.is_none_or(|most| wanted[at] > wanted[most] + EPSILON) {
                most = Some(at);
            }
        }
        heights.fill(0.0);
        heights[most.unwrap_or(0)] = height;
    }
    for ((carried, wanted), laid) in owed.carried.iter_mut().zip(&wanted).zip(&heights) {
        *carried = wanted - laid;
    }

    let mut order: Vec<usize> = (0..count).filter(|at| heights[*at] > EPSILON).collect();
    order.sort_by_key(|at| parts[*at].filament);
    if let Some(last) = owed.last.filter(|_| !ascending)
        && let Some(first) = order.iter().position(|at| parts[*at].filament >= last)
    {
        order.rotate_left(first);
    }
    let mut under = 0.0;
    let passes: Vec<Pass> = (order.iter().enumerate())
        .map(|(place, at)| {
            // The last to the layer's own top, whatever rounding left.
            let own = match place + 1 == order.len() {
                true => height - under,
                false => heights[*at],
            };
            under += own;
            Pass {
                filament: parts[*at].filament,
                height: own,
            }
        })
        .collect();
    owed.last = passes.last().map(|pass| pass.filament).or(owed.last);
    passes
}

/// How what a wider nozzle lays several layers of together is shared out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Band {
    /// Its passes from the bottom up, one alone where it stays whole.
    pub passes: Vec<Pass>,
    /// Whether the first had to be another than the order asked for.
    pub turned: bool,
}

/// [`share_out`] for `height` of several layers laid together, all but the
/// `under` lowest of it in the layer it is laid on (`plan_mixed_ratio_band`).
/// What is beside it is printed up to there by then, so the first pass has to
/// reach that high: the first that does in their order begins, and where none
/// does all of it goes to the filament that is owed most.
pub fn share_band(
    parts: &[Part],
    height: f64,
    under: f64,
    ascending: bool,
    owed: &mut Owed,
) -> Band {
    let before = owed.clone();
    let mut passes = share_out(parts, height, ascending, owed);
    let first = (passes.iter()).position(|pass| pass.height + EPSILON >= under);
    if let Some(first) = first.filter(|first| *first > 0) {
        passes.rotate_left(first);
        owed.last = passes.last().map(|pass| pass.filament);
        return Band {
            passes,
            turned: true,
        };
    }
    if first.is_none() && !passes.is_empty() {
        *owed = before;
        if owed.carried.len() != parts.len() {
            owed.carried = vec![0.0; parts.len()];
        }
        let mut most: Option<usize> = None;
        for (at, part) in parts.iter().enumerate() {
            owed.carried[at] += part.share * height;
            // Never one that has nothing of it, as in a layer of its own; the
            // reference does not ask here.
            if part.share > EPSILON
                && most.is_none_or(|most| owed.carried[at] > owed.carried[most] + EPSILON)
            {
                most = Some(at);
            }
        }
        let most = most.unwrap_or(0);
        owed.carried[most] -= height;
        let filament = parts[most].filament;
        owed.last = Some(filament);
        passes = vec![Pass { filament, height }];
    }
    Band {
        passes,
        turned: false,
    }
}
