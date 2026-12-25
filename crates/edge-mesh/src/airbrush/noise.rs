//! The even noise the bake compares coverage against, and a small stable
//! hash (Airbrush/BlueNoise.cpp): a tile of thresholds made by the
//! void-and-cluster method (Ulichney 1993), the same on every run.

use std::sync::OnceLock;

/// The side of the tile (`BLUE_NOISE_SIZE`).
pub(super) const SIZE: usize = 64;

/// `airbrush_hash`.
pub(super) fn hash(a: u32, b: u32, c: u32) -> u32 {
    let mut h: u32 = 2_166_136_261;
    for v in [a, b, c] {
        h ^= v
            .wrapping_add(0x9E37_79B9)
            .wrapping_add(h << 6)
            .wrapping_add(h >> 2);
        h = h.wrapping_mul(16_777_619);
    }
    h
}

/// The thresholds, row by row: a permutation of the evenly spaced levels
/// between 0 and 1 (`make_blue_noise_mask`). `size` is a power of two.
pub(super) fn mask(size: usize) -> Vec<f32> {
    let n = size * size;
    let sigma = 1.9_f64;
    let kernel: Vec<f64> = (0..n)
        .map(|at| {
            let (dx, dy) = (at % size, at / size);
            let (dx, dy) = (dx.min(size - dx), dy.min(size - dy));
            (-((dx * dx + dy * dy) as f64) / (2.0 * sigma * sigma)).exp()
        })
        .collect();
    // Past about six sigma the kernel is nothing.
    let reach = (size / 2).min((6.0 * sigma).ceil() as usize) as isize;
    let wrap = size as isize - 1;
    let add = |energy: &mut [f64], at: usize, sign: f64| {
        let (x0, y0) = ((at % size) as isize, (at / size) as isize);
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                let to = ((y0 + dy) & wrap) * size as isize + ((x0 + dx) & wrap);
                let by = (dy & wrap) * size as isize + (dx & wrap);
                energy[to as usize] += sign * kernel[by as usize];
            }
        }
    };
    // The set cell of the most energy (the tightest cluster), or the unset
    // one of the least (the largest void); the lowest of equals.
    let extreme = |bits: &[bool], energy: &[f64], want: bool, highest: bool| {
        let mut best: Option<usize> = None;
        for at in 0..n {
            if bits[at] == want
                && best.is_none_or(|b| {
                    if highest {
                        energy[at] > energy[b]
                    } else {
                        energy[at] < energy[b]
                    }
                })
            {
                best = Some(at);
            }
        }
        best.unwrap_or(0)
    };

    // A tenth of the cells to begin with, evened out until nothing moves.
    let mut bits = vec![false; n];
    let mut seed: u32 = 0x2545_F491;
    let mut ones = 0;
    while ones < n / 10 {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let at = (seed >> 8) as usize % n;
        if !bits[at] {
            bits[at] = true;
            ones += 1;
        }
    }
    let mut energy = vec![0.0; n];
    for (at, _) in bits.iter().enumerate().filter(|(_, set)| **set) {
        add(&mut energy, at, 1.0);
    }
    for _ in 0..4 * n {
        let cluster = extreme(&bits, &energy, true, true);
        bits[cluster] = false;
        add(&mut energy, cluster, -1.0);
        let void = extreme(&bits, &energy, false, false);
        bits[void] = true;
        add(&mut energy, void, 1.0);
        if void == cluster {
            break;
        }
    }

    let mut rank = vec![0_usize; n];
    let (mut left, mut e) = (bits.clone(), energy.clone());
    for r in (0..ones).rev() {
        let at = extreme(&left, &e, true, true);
        left[at] = false;
        add(&mut e, at, -1.0);
        rank[at] = r;
    }
    for r in ones..n {
        let at = extreme(&bits, &energy, false, false);
        bits[at] = true;
        add(&mut energy, at, 1.0);
        rank[at] = r;
    }
    rank.into_iter()
        .map(|r| (r as f32 + 0.5) / n as f32)
        .collect()
}

/// The threshold of a cell, the tile set off by the seed
/// (`blue_noise_threshold`).
pub(super) fn threshold(i: i64, j: i64, seed: u32) -> f32 {
    static MASK: OnceLock<Vec<f32>> = OnceLock::new();
    let mask = MASK.get_or_init(|| mask(SIZE));
    let h = hash(seed, 0xA1B2_C3D4, 0);
    let wrap = SIZE as i64 - 1;
    let x = (i + (i64::from(h) & wrap)) & wrap;
    let y = (j + (i64::from(h >> 8) & wrap)) & wrap;
    mask[y as usize * SIZE + x as usize]
}
