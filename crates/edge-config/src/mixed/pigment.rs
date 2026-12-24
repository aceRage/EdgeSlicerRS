//! How two pigments look mixed, for the colour a mixed filament is shown in:
//! filament_mixer_model.h, a polynomial of the fourth degree in the two colours
//! and the share of the second (MIT, Copyright (c) 2026 Justin Hayes; its terms
//! are at the head of that file and of `pigment.txt`, which holds its numbers).

use std::sync::LazyLock;

/// The powers of the seven inputs in each term, and its weight in red, green
/// and blue.
static TERMS: LazyLock<Vec<([usize; 7], [f64; 3])>> = LazyLock::new(|| {
    (include_str!("pigment.txt").lines())
        .filter(|line| !line.starts_with('#'))
        .map(|line| {
            let mut words = line.split(' ');
            let mut powers = [0; 7];
            for (power, digit) in powers.iter_mut().zip(words.next().unwrap_or("").bytes()) {
                *power = usize::from(digit - b'0');
            }
            let weights = [(); 3].map(|()| {
                (words.next().and_then(|word| word.parse().ok())).expect("a table of numbers")
            });
            (powers, weights)
        })
        .collect()
});

/// `a` with a share of `b` in it, from 0 to 1 (`filament_mixer::lerp`).
pub(super) fn mix(a: [u8; 3], b: [u8; 3], share: f32) -> [u8; 3] {
    if share <= 0.0 {
        return a;
    }
    if share >= 1.0 {
        return b;
    }
    let [ar, ag, ab] = a.map(f64::from);
    let [br, bg, bb] = b.map(f64::from);
    let inputs = [ar, ag, ab, br, bg, bb, f64::from(share)];
    let mut sums = [0.0f64; 3];
    for (powers, weights) in TERMS.iter() {
        let mut term = 1.0f64;
        for (input, power) in inputs.iter().zip(powers) {
            // Multiplied out one by one, as the reference does it.
            let mut raised = 1.0f64;
            for _ in 0..*power {
                raised *= input;
            }
            term *= raised;
        }
        for (sum, weight) in sums.iter_mut().zip(weights) {
            *sum += term * weight;
        }
    }
    sums.map(|sum| sum.clamp(0.0, 255.0) as u8)
}
