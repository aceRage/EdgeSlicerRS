//! The mix of loaded filaments that comes nearest to a colour, for "Color
//! Mixing Match" (MixedColorMatchHelpers.cpp `build_best_color_match_recipe`).
//!
//! In two steps, as there. The filaments worth mixing are found by laying
//! every mix of two, or of three, on a coarse lattice of shares and ranking
//! the sets by how near the best of each comes in Oklab (ColorSolver.cpp,
//! AGPL-3.0, Copyright (C) 2026 sentientstardust, in the reference's trimmed
//! copy; `solve_color_solver_top_component_sets`). Then each set is gone
//! through in whole percents and measured by the CIEDE2000 distance. Its
//! kd-trees are for other callers and are not here.

use super::pigment;

/// How many sets of two and of three are gone through in whole percents.
const PAIRS: usize = 8;
const TRIPLES: usize = 12;
/// No more mixes than this are laid on the lattice; it is made coarser first.
const BUDGET: u64 = 200_000;
/// What one distance has to be under another to be the nearer.
const HAIR: f64 = 1e-6;

/// A mix for a colour.
#[derive(Clone, Debug, PartialEq)]
pub struct Match {
    /// Its filaments, by their place in the palette from 0 and rising, each
    /// with its share in percent: two or three of them.
    pub parts: Vec<(usize, i32)>,
    /// How it looks.
    pub colour: [u8; 3],
    /// How far that is from the colour asked for (CIEDE2000).
    pub distance: f64,
}

/// The mixes a palette allows, laid out once for all the colours matched to it.
pub struct Matcher {
    palette: Vec<[u8; 3]>,
    least: i32,
    most: i32,
    pairs: Vec<Set>,
    triples: Vec<Set>,
}

/// One set of filaments and how its mixes look, in Oklab.
struct Set {
    parts: Vec<usize>,
    looks: Vec<[f32; 3]>,
}

impl Matcher {
    /// `palette` is the filaments' colours; a filament in a mix has from
    /// `least` to `most` percent of it (at least 1). None for fewer than two
    /// filaments, or more than 64.
    pub fn new(palette: &[[u8; 3]], least: i32, most: i32) -> Option<Self> {
        if !(2..=64).contains(&palette.len()) {
            return None;
        }
        let (least, most) = (least.clamp(1, 50), most.clamp(50, 100));
        Some(Self {
            pairs: sets(palette, 2, least, most),
            triples: sets(palette, 3, least, most),
            palette: palette.to_vec(),
            least,
            most,
        })
    }

    /// The mix nearest to `colour`; none where the bounds leave no mix. Two
    /// filaments are taken over three that come no more than 0.5 nearer.
    pub fn best(&self, colour: [u8; 3]) -> Option<Match> {
        let nearest = |sets: &[Set], count: usize| {
            let mut best: Option<Match> = None;
            for parts in ranked(sets, colour, count) {
                let found = self.swept(parts, colour);
                if let Some(found) = found
                    && (best.as_ref()).is_none_or(|best| found.distance + HAIR < best.distance)
                {
                    best = Some(found);
                }
            }
            best
        };
        let pair = nearest(&self.pairs, PAIRS);
        if pair.as_ref().is_some_and(|pair| pair.distance <= 0.5) {
            return pair;
        }
        match (pair, nearest(&self.triples, TRIPLES)) {
            (Some(pair), Some(three)) if pair.distance > three.distance + 0.5 => Some(three),
            (Some(pair), _) => Some(pair),
            (None, three) => three,
        }
    }

    /// The best shares of a set, in whole percents.
    fn swept(&self, parts: &[usize], colour: [u8; 3]) -> Option<Match> {
        let target = lab(colour);
        let mut best: Option<Match> = None;
        let mut try_out = |shares: &[i32]| {
            let looks = self.mixed(parts, shares);
            let distance = distance(target, lab(looks));
            if (best.as_ref()).is_none_or(|best| distance + HAIR < best.distance) {
                best = Some(Match {
                    parts: parts.iter().copied().zip(shares.iter().copied()).collect(),
                    colour: looks,
                    distance,
                });
            }
        };
        let allowed = |share: i32| (self.least..=self.most).contains(&share);
        for first in (self.least..=self.most).filter(|first| *first < 100) {
            match parts.len() {
                2 => {
                    // The reference counts up the share of the second.
                    if allowed(100 - first) {
                        try_out(&[100 - first, first]);
                    }
                }
                _ => {
                    for second in self.least..=self.most.min(100 - first - self.least) {
                        if allowed(100 - first - second) {
                            try_out(&[first, second, 100 - first - second]);
                        }
                    }
                }
            }
        }
        best
    }

    fn mixed(&self, parts: &[usize], shares: &[i32]) -> [u8; 3] {
        mixed(&self.palette, parts, shares)
    }
}

/// How filaments look mixed: the first with the second, that with the third
/// (`blend_multi_filament_mixer`).
fn mixed(palette: &[[u8; 3]], parts: &[usize], shares: &[i32]) -> [u8; 3] {
    let mut looks = palette[parts[0]];
    let mut all = f64::from(shares[0]);
    for (part, share) in parts.iter().zip(shares).skip(1) {
        let share = f64::from(*share);
        all += share;
        looks = pigment::mix(looks, palette[*part], (share / all) as f32);
    }
    looks
}

/// Every set of `size` filaments with its mixes on the lattice
/// (`build_color_solver_candidates`).
fn sets(palette: &[[u8; 3]], size: usize, least: i32, most: i32) -> Vec<Set> {
    let count = palette.len();
    if count < size {
        return Vec::new();
    }
    let mut units = match count {
        0..=4 => 40,
        5 => 24,
        6 => 20,
        _ => 12,
    };
    let window = |units: i32| {
        let of = |percent: i32| f64::from(percent) * f64::from(units) / 100.0;
        (of(least).ceil() as i32, of(most).floor() as i32)
    };
    while units > 4 && laid(count, size, units, window(units)) > BUDGET {
        units /= 2;
    }
    let (low, high) = window(units);
    let mut shares = Vec::new();
    for first in low.max(1)..=high {
        if size == 2 {
            shares.push(vec![first, units - first]);
        } else {
            shares.extend(
                (low.max(1)..=high).map(|second| vec![first, second, units - first - second]),
            );
        }
    }
    shares.retain(|shares| (shares.iter()).all(|share| (low.max(1)..=high).contains(share)));
    let mut sets = Vec::new();
    let mut parts: Vec<usize> = (0..size).collect();
    loop {
        sets.push(Set {
            looks: (shares.iter())
                .map(|shares| oklab(mixed(palette, &parts, shares)))
                .collect(),
            parts: parts.clone(),
        });
        // The next set, counting up from the last filament.
        let Some(at) = (0..size).rev().find(|at| parts[*at] < count - size + at) else {
            return sets;
        };
        parts[at] += 1;
        for next in at + 1..size {
            parts[next] = parts[next - 1] + 1;
        }
    }
}

/// How many mixes of up to `size` of `count` filaments the lattice holds
/// (`count_constrained_candidates`, which counts the single ones too).
fn laid(count: usize, size: usize, units: i32, (low, high): (i32, i32)) -> u64 {
    // ways[used][units left out]: shares given to the filaments so far.
    let all = units as usize;
    let mut ways = vec![vec![0u64; all + 1]; size + 1];
    ways[0][0] = 1;
    for _ in 0..count {
        for used in (0..size).rev() {
            for given in 0..=all {
                let so_far = ways[used][given];
                if so_far == 0 {
                    continue;
                }
                for share in low.max(1)..=high.min(units - given as i32) {
                    let slot = &mut ways[used + 1][given + share as usize];
                    *slot = slot.saturating_add(so_far);
                }
            }
        }
    }
    (ways[1..].iter()).fold(0u64, |sum, ways| sum.saturating_add(ways[all]))
}

/// The sets that come nearest to `colour`, the nearest first
/// (`OklabSoftCap4Dark4`: what is lighter or darker weighs at least as much as
/// what is off in hue by a quarter, and one too dark for a strong colour more).
fn ranked(sets: &[Set], colour: [u8; 3], count: usize) -> Vec<&[usize]> {
    let target = oklab(colour);
    let strong = ((target[1].hypot(target[2]) - 0.015) / 0.13).clamp(0.0, 1.0);
    let light = (1.0 + (0.25 - 1.0) * strong).max(1.0);
    let hue = (1.25 + (8.0 - 1.25) * strong).min(4.0);
    let off = |looks: &[f32; 3]| -> f32 {
        let [l, a, b]: [f32; 3] = std::array::from_fn(|axis| looks[axis] - target[axis]);
        let dark = (target[0] - looks[0] - 0.04).max(0.0);
        light * l * l + hue * a * a + hue * b * b + 4.0 * strong * dark * dark
    };
    let mut found: Vec<(f32, u64, &[usize])> = (sets.iter())
        .filter_map(|set| {
            let near = set.looks.iter().map(off).min_by(f32::total_cmp)?;
            let mask = set.parts.iter().fold(0, |mask, part| mask | 1u64 << part);
            Some((near, mask, set.parts.as_slice()))
        })
        .collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    (found.into_iter().take(count))
        .map(|(_, _, parts)| parts)
        .collect()
}

fn oklab(colour: [u8; 3]) -> [f32; 3] {
    let [r, g, b] = colour.map(|part| {
        let part = f32::from(part) / 255.0;
        if part <= 0.04045 {
            part / 12.92
        } else {
            ((part + 0.055) / 1.055).powf(2.4)
        }
    });
    let l = (0.412_221_47 * r + 0.536_332_54 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

/// CIELAB of a colour (ColorSpaceConvert.cpp `RGB2Lab`).
pub fn lab(colour: [u8; 3]) -> [f32; 3] {
    let [r, g, b] = colour.map(|part| {
        let part = f64::from(f32::from(part) / 255.0);
        let straight = if part > 0.04045 {
            ((part + 0.055) / 1.055).powf(2.4)
        } else {
            part / 12.92
        };
        (straight * 100.0) as f32
    });
    let bent = |value: f32, white: f64| {
        let value = f64::from(value) / white;
        if value > 0.008856 {
            value.cbrt()
        } else {
            7.787 * value + 16.0 / 116.0
        }
    };
    let x = bent(0.412453 * r + 0.357580 * g + 0.180423 * b, 95.047);
    let y = bent(0.212671 * r + 0.715160 * g + 0.072169 * b, 100.0);
    let z = bent(0.019334 * r + 0.119193 * g + 0.950227 * b, 108.883);
    [116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)].map(|part| part as f32)
}

/// How far two colours are apart to the eye, CIEDE2000
/// (`color_delta_e00`).
pub fn colour_distance(one: [u8; 3], other: [u8; 3]) -> f64 {
    distance(lab(one), lab(other))
}

/// `DeltaE00`.
fn distance(one: [f32; 3], other: [f32; 3]) -> f64 {
    let [l1, a1, b1] = one.map(f64::from);
    let [l2, a2, b2] = other.map(f64::from);
    let seventh = |c: f64| (c.powi(7) / (c.powi(7) + 25f64.powi(7))).sqrt();
    let light = (l1 + l2) / 2.0;
    let g = (1.0 - seventh((a1.hypot(b1) + a2.hypot(b2)) / 2.0)) / 2.0;
    let (a1, a2) = (a1 * (1.0 + g), a2 * (1.0 + g));
    let (c1, c2) = (a1.hypot(b1), a2.hypot(b2));
    let c = (c1 + c2) / 2.0;
    let turned = |a: f64, b: f64| {
        let angle = b.atan2(a).to_degrees();
        if angle < 0.0 { angle + 360.0 } else { angle }
    };
    let (h1, h2) = (turned(a1, b1), turned(a2, b2));
    let far = (h1 - h2).abs() > 180.0;
    let h = (h1 + h2 + if far { 360.0 } else { 0.0 }) / 2.0;
    let wave = |of: f64| of.to_radians().cos();
    let t = 1.0 - 0.17 * wave(h - 30.0) + 0.24 * wave(2.0 * h) + 0.32 * wave(3.0 * h + 6.0)
        - 0.2 * wave(4.0 * h - 63.0);
    let apart = match h2 - h1 {
        apart if apart.abs() <= 180.0 => apart,
        apart if h2 <= h1 => apart + 360.0,
        apart => apart - 360.0,
    };
    let hue = 2.0 * (c1 * c2).sqrt() * (apart.to_radians() / 2.0).sin();
    let middle = (light - 50.0).powi(2);
    let l = (l2 - l1) / (1.0 + 0.015 * middle / (20.0 + middle).sqrt());
    let c_off = (c2 - c1) / (1.0 + 0.045 * c);
    let h_off = hue / (1.0 + 0.015 * c * t);
    let turn = 30.0 * (-((h - 275.0) / 25.0).powi(2)).exp();
    let both = -2.0 * seventh(c) * (2.0 * turn.to_radians()).sin();
    (l * l + c_off * c_off + h_off * h_off + both * c_off * h_off)
        .max(0.0)
        .sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pairs of CIELAB colours and how far apart they are, from the paper that
    /// tells how to work it out (Sharma, Wu, Dalal 2005, table 1).
    #[test]
    fn the_distance_is_that_of_the_published_pairs() {
        for (one, other, apart) in [
            ([50.0, 2.6772, -79.7751], [50.0, 0.0, -82.7485], 2.0425),
            ([50.0, -1.3802, -84.2814], [50.0, 0.0, -82.7485], 1.0),
            ([50.0, 2.5, 0.0], [73.0, 25.0, -18.0], 27.1492),
            ([50.0, 2.5, 0.0], [58.0, 24.0, 15.0], 19.4535),
            (
                [60.2574, -34.0099, 36.2677],
                [60.4626, -34.1751, 39.4387],
                1.2644,
            ),
            (
                [22.7233, 20.0904, -46.694],
                [23.0331, 14.973, -42.5619],
                2.0373,
            ),
            ([2.0776, 0.0795, -1.135], [0.9033, -0.0636, -0.5514], 0.9082),
        ] {
            let found = distance(one, other);
            assert!((found - apart).abs() < 1e-3, "{one:?}, {other:?}: {found}");
        }
        assert_eq!(colour_distance([10, 200, 90], [10, 200, 90]), 0.0);
    }

    const INKS: [[u8; 3]; 4] = [
        [0, 195, 255],
        [245, 67, 153],
        [250, 231, 39],
        [245, 244, 242],
    ];

    /// With four filaments every set is gone through, so nothing may come
    /// nearer than what is found, but for three that do by no more than 0.5.
    #[test]
    fn nothing_mixed_of_four_comes_nearer() {
        let (least, most) = (15, 85);
        let matcher = Matcher::new(&INKS, least, most).unwrap();
        for colour in [
            [230, 60, 40],
            [60, 160, 70],
            [90, 80, 180],
            [128, 128, 128],
            [0, 0, 0],
        ] {
            let found = matcher.best(colour).unwrap();
            let shares: i32 = found.parts.iter().map(|(_, share)| share).sum();
            assert_eq!(shares, 100, "{found:?}");
            assert!(
                found
                    .parts
                    .iter()
                    .all(|(_, share)| (least..=most).contains(share))
            );
            assert_eq!(found.distance, colour_distance(colour, found.colour));
            let nearest = |size: usize| {
                let mut nearest = f64::MAX;
                for mask in (0u32..16).filter(|mask| mask.count_ones() as usize == size) {
                    let parts: Vec<usize> = (0..4).filter(|at| mask >> at & 1 == 1).collect();
                    for first in least..=most {
                        for second in least..=most {
                            let shares = match size {
                                2 if second == least => vec![first, 100 - first],
                                3 => vec![first, second, 100 - first - second],
                                _ => continue,
                            };
                            if shares.iter().all(|share| (least..=most).contains(share)) {
                                let looks = mixed(&INKS, &parts, &shares);
                                nearest = nearest.min(colour_distance(colour, looks));
                            }
                        }
                    }
                }
                nearest
            };
            let (two, three) = (nearest(2), nearest(3));
            let wanted = if two > three + 0.5 { three } else { two };
            assert!(
                (found.distance - wanted).abs() < 2e-6,
                "{found:?} for {two}, {three}"
            );
        }
    }

    #[test]
    fn a_mix_of_the_filaments_is_found_again() {
        let matcher = Matcher::new(&INKS, 0, 100).unwrap();
        for (parts, shares) in [(vec![0, 2], vec![40, 60]), (vec![1, 3], vec![5, 95])] {
            let found = matcher.best(mixed(&INKS, &parts, &shares)).unwrap();
            assert_eq!(found.distance, 0.0);
            assert_eq!(
                found.parts.iter().map(|(at, _)| *at).collect::<Vec<_>>(),
                parts
            );
        }
        assert!(Matcher::new(&INKS[..1], 0, 100).is_none());
    }
}
