//! The colours of a picture (ImageTrace.cpp `compute_palette`): k-means
//! over a histogram, in CIE Lab, where distances are as the eye sees them
//! (delta E). Nothing in it is random. Points that only blend their
//! neighbours (softened edges, glow) are left out, so that they cannot
//! crowd out small colours that are there.

use crate::picture::Picture;

/// Points fainter than this are clear (`ALPHA_SOLID`).
const SOLID: u8 = 128;
/// Colours nearer than this are one, delta E squared (`MERGE_DIST2`).
const MERGE: f64 = 10.0 * 10.0;

pub(crate) type Lab = [f64; 3];

fn apart(a: Lab, b: Lab) -> f64 {
    let [x, y, z] = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    x * x + y * y + z * z
}

fn to_linear(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// sRGB, 0 to 255, in CIE Lab (D65).
fn to_lab(rgb: [f64; 3]) -> Lab {
    let [r, g, b] = rgb.map(|c| to_linear(c.clamp(0.0, 255.0) / 255.0));
    let x = (0.412_456_4 * r + 0.357_576_1 * g + 0.180_437_5 * b) / 0.95047;
    let y = 0.212_672_9 * r + 0.715_152_2 * g + 0.072_175 * b;
    let z = (0.019_333_9 * r + 0.119_192 * g + 0.950_304_1 * b) / 1.08883;
    let [x, y, z] = [x, y, z].map(|t| {
        if t > 0.008856 {
            t.cbrt()
        } else {
            7.787 * t + 16.0 / 116.0
        }
    });
    [116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)]
}

/// CIE Lab in sRGB, 0 to 255.
pub(crate) fn to_rgb(lab: Lab) -> [f64; 3] {
    let y = (lab[0] + 16.0) / 116.0;
    let [x, y, z] = [y + lab[1] / 500.0, y, y - lab[2] / 200.0].map(|f| {
        if f * f * f > 0.008856 {
            f * f * f
        } else {
            (f - 16.0 / 116.0) / 7.787
        }
    });
    let [x, z] = [x * 0.95047, z * 1.08883];
    [
        3.240_454_2 * x - 1.537_138_5 * y - 0.498_531_4 * z,
        -0.969_266 * x + 1.876_010_8 * y + 0.041_556 * z,
        0.055_643_4 * x - 0.204_025_9 * y + 1.057_225_2 * z,
    ]
    .map(|c| {
        let c = c.clamp(0.0, 1.0);
        let c = if c <= 0.003_130_8 {
            12.92 * c
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        };
        (c * 255.0).clamp(0.0, 255.0)
    })
}

/// The colour of every point in Lab, a run of one colour worked out once.
fn labs(picture: &Picture) -> Vec<Lab> {
    let mut before: Option<([u8; 3], Lab)> = None;
    picture
        .points()
        .map(|[r, g, b, _]| match before {
            Some((rgb, lab)) if rgb == [r, g, b] => lab,
            _ => {
                let lab = to_lab([r, g, b].map(f64::from));
                before = Some(([r, g, b], lab));
                lab
            }
        })
        .collect()
}

struct Bin {
    weight: f64,
    colour: Lab,
}

/// `Palette`.
#[derive(Clone, Debug, Default)]
pub(crate) struct Palette {
    pub centres: Vec<Lab>,
    weights: Vec<f64>,
}

fn nearest(centres: &[Lab], colour: Lab) -> usize {
    let mut best = (0, f64::MAX);
    for (i, centre) in centres.iter().enumerate() {
        let d = apart(*centre, colour);
        if d < best.1 {
            best = (i, d);
        }
    }
    best.0
}

/// The first of the largest.
fn largest(weights: &[f64]) -> usize {
    let mut at = 0;
    for (i, weight) in weights.iter().enumerate() {
        if *weight > weights[at] {
            at = i;
        }
    }
    at
}

impl Palette {
    /// The colours moved to the middle of what is nearest to each, over and
    /// over; one that nothing is nearest to goes (`lloyd`).
    fn settle(&mut self, bins: &[Bin], rounds: usize) {
        for _ in 0..rounds {
            let mut sums = vec![([0.0; 3], 0.0); self.centres.len()];
            for bin in bins {
                let (sum, weight) = &mut sums[nearest(&self.centres, bin.colour)];
                for (sum, c) in sum.iter_mut().zip(bin.colour) {
                    *sum += c * bin.weight;
                }
                *weight += bin.weight;
            }
            let mut next = Palette::default();
            let mut changed = false;
            for (before, (sum, weight)) in self.centres.iter().zip(sums) {
                if weight <= 0.0 {
                    changed = true;
                    continue;
                }
                let centre = sum.map(|c| c / weight);
                changed |= apart(centre, *before) > 1e-6;
                next.centres.push(centre);
                next.weights.push(weight);
            }
            *self = next;
            if !changed {
                break;
            }
        }
    }

    fn remove(&mut self, at: usize) {
        self.centres.remove(at);
        self.weights.remove(at);
    }

    /// The nearest colour of every point, none for a clear one
    /// (`label_pixels`).
    pub fn labels(&self, picture: &Picture) -> Vec<Option<usize>> {
        let mut before: Option<([u8; 3], usize)> = None;
        picture
            .points()
            .map(|[r, g, b, a]| {
                if a < SOLID {
                    return None;
                }
                Some(match before {
                    Some((rgb, label)) if rgb == [r, g, b] => label,
                    _ => {
                        let label = nearest(&self.centres, to_lab([r, g, b].map(f64::from)));
                        before = Some(([r, g, b], label));
                        label
                    }
                })
            })
            .collect()
    }

    /// Up to `count` colours. `on_ground`: the most common one is the
    /// background and left out later, so that a small colour's share is
    /// measured against the drawing alone.
    pub fn of(picture: &Picture, count: usize, on_ground: bool) -> Self {
        let lab = labs(picture);
        let blend = blends(picture, &lab);
        let mut bins = histogram(picture, Some(&blend));
        if bins.is_empty() {
            // Nothing but blends: noise. Every point counts.
            bins = histogram(picture, None);
        }
        let mut palette = Self::default();
        if bins.is_empty() || count == 0 {
            return palette;
        }
        palette.centres = seeds(&bins, count);
        palette.settle(&bins, 50);
        palette.merge(&bins, on_ground);
        palette.drop_blends(picture, &bins);
        palette
    }

    /// Colours with next to no share, or all but the same as another, put
    /// in with the nearest.
    fn merge(&mut self, bins: &[Bin], on_ground: bool) {
        const LEAST_SHARE: f64 = 0.004;
        let total: f64 = self.weights.iter().sum();
        while self.centres.len() > 1 {
            let mut of = total;
            if on_ground {
                of -= self.weights[largest(&self.weights)];
            }
            let mut smallest = 0;
            for (i, weight) in self.weights.iter().enumerate() {
                if *weight < self.weights[smallest] {
                    smallest = i;
                }
            }
            let mut pair: Option<(usize, usize)> = None;
            if self.weights[smallest] < LEAST_SHARE * of {
                let mut best = f64::MAX;
                for (i, centre) in self.centres.iter().enumerate() {
                    let d = apart(*centre, self.centres[smallest]);
                    if i != smallest && d < best {
                        best = d;
                        pair = Some((smallest, i));
                    }
                }
            } else {
                let mut best = MERGE;
                for i in 0..self.centres.len() {
                    for j in i + 1..self.centres.len() {
                        let d = apart(self.centres[i], self.centres[j]);
                        if d < best {
                            best = d;
                            pair = Some((i, j));
                        }
                    }
                }
            }
            let Some((a, b)) = pair else {
                return;
            };
            let (wa, wb) = (self.weights[a], self.weights[b]);
            for c in 0..3 {
                self.centres[b][c] =
                    (self.centres[a][c] * wa + self.centres[b][c] * wb) / (wa + wb).max(1e-9);
            }
            self.weights[b] = wa + wb;
            self.remove(a);
            self.settle(bins, 10);
        }
    }

    /// Colours that only blend two others where these meet go
    /// (`remove_edge_blends`): one between two others of which almost every
    /// point touches both. A colour that is there covers areas, and a thin
    /// line of its own touches only what it is drawn on.
    fn drop_blends(&mut self, picture: &Picture, bins: &[Bin]) {
        const LEAST_TOUCHING: f64 = 0.75;
        let (w, h) = (picture.width(), picture.height());
        while self.centres.len() >= 3 {
            let labels = self.labels(picture);
            // The colours round each point, one bit for each.
            let around = |at: usize| {
                let (x, y) = (at % w, at / w);
                let mut mask = 0u32;
                for y in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                    for x in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                        if let Some(label) = labels[y * w + x] {
                            mask |= 1 << label;
                        }
                    }
                }
                mask
            };
            // Softened edges blend sRGB values: "between" is decided there.
            let rgb: Vec<[f64; 3]> = self.centres.iter().map(|c| to_rgb(*c)).collect();
            let mut worst: Option<(usize, f64)> = None;
            for c in 0..rgb.len() {
                let pairs = between(&rgb, c);
                if pairs.is_empty() {
                    continue;
                }
                let (mut all, mut touching) = (0u32, 0u32);
                for (at, label) in labels.iter().enumerate() {
                    if *label == Some(c) {
                        all += 1;
                        let around = around(at);
                        touching += u32::from(pairs.iter().any(|both| around & both == *both));
                    }
                }
                if all == 0 {
                    continue;
                }
                let share = f64::from(touching) / f64::from(all);
                if share >= LEAST_TOUCHING && worst.is_none_or(|(_, before)| share > before) {
                    worst = Some((c, share));
                }
            }
            let Some((at, _)) = worst else {
                return;
            };
            self.remove(at);
            self.settle(bins, 10);
        }
    }
}

/// The pairs of colours that colour `c` lies between, a bit for each of
/// the two.
fn between(rgb: &[[f64; 3]], c: usize) -> Vec<u32> {
    let mut pairs = Vec::new();
    for a in 0..rgb.len() {
        for b in a + 1..rgb.len() {
            if a == c || b == c {
                continue;
            }
            let long = apart(rgb[a], rgb[b]);
            if long < 1.0 {
                continue;
            }
            let (t, off) = along(rgb[a], rgb[b], rgb[c], long);
            // Within a fifth of their distance from the line.
            if (0.1..=0.9).contains(&t) && off <= 0.04 * long {
                pairs.push(1 << a | 1 << b);
            }
        }
    }
    pairs
}

/// How far along from `a` to `b` a colour is, and how far off that line,
/// squared.
fn along(a: Lab, b: Lab, colour: Lab, long: f64) -> (f64, f64) {
    let way = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let t = (0..3).map(|i| (colour[i] - a[i]) * way[i]).sum::<f64>() / long;
    let closest = [a[0] + t * way[0], a[1] + t * way[1], a[2] + t * way[2]];
    (t, apart(colour, closest))
}

/// Points whose colour is on the way between two opposite neighbours, one
/// or two points off, that differ clearly (`blend_pixels`). A smooth
/// gradient's are not: its neighbours differ little.
fn blends(picture: &Picture, lab: &[Lab]) -> Vec<bool> {
    const LEAST_STEP: f64 = 12.0 * 12.0;
    const MOST_OFF: f64 = 0.25 * 0.25;
    let (w, h) = (picture.width() as i64, picture.height() as i64);
    let solid: Vec<bool> = picture.points().map(|[.., a]| a >= SOLID).collect();
    let at = |x: i64, y: i64| (y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) as usize;
    let is = |x: i64, y: i64| {
        let own = at(x, y);
        solid[own]
            && (1..=2).any(|r| {
                [(r, 0), (0, r), (r, r), (r, -r)].iter().any(|(dx, dy)| {
                    let (a, b) = (at(x - dx, y - dy), at(x + dx, y + dy));
                    if !solid[a] || !solid[b] {
                        return false;
                    }
                    let long = apart(lab[a], lab[b]);
                    if long < LEAST_STEP {
                        return false;
                    }
                    let (t, off) = along(lab[a], lab[b], lab[own], long);
                    t > 0.1 && t < 0.9 && off <= MOST_OFF * long
                })
            })
    };
    (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| is(x, y))
        .collect()
}

/// Five bits a channel, each bin the mean of what is in it.
fn histogram(picture: &Picture, without: Option<&[bool]>) -> Vec<Bin> {
    let mut bins = vec![([0.0; 3], 0.0); 32 * 32 * 32];
    for (at, [r, g, b, a]) in picture.points().enumerate() {
        if a < SOLID || without.is_some_and(|blend| blend[at]) {
            continue;
        }
        let [i, j, k] = [r, g, b].map(|c| usize::from(c >> 3));
        let (sum, weight) = &mut bins[i << 10 | j << 5 | k];
        for (sum, c) in sum.iter_mut().zip([r, g, b]) {
            *sum += f64::from(c);
        }
        *weight += 1.0;
    }
    bins.into_iter()
        .filter(|(_, weight)| *weight > 0.0)
        .map(|(sum, weight)| Bin {
            weight,
            colour: to_lab(sum.map(|c| c / weight)),
        })
        .collect()
}

/// Where the k-means starts: the most common colour, then over and over
/// the one furthest from those, weighed by the root of its count. A colour
/// with next to no share of the drawing (all that is not the most common
/// one) is noise; its count is that of the colours round it, as one
/// colour's points spread over several bins.
fn seeds(bins: &[Bin], count: usize) -> Vec<Lab> {
    let weights: Vec<f64> = bins.iter().map(|bin| bin.weight).collect();
    let first = bins[largest(&weights)].colour;
    let drawing: f64 = bins
        .iter()
        .filter(|bin| apart(bin.colour, first) >= MERGE)
        .map(|bin| bin.weight)
        .sum();
    let around = crowds(bins);
    let mut seeds = vec![first];
    while seeds.len() < count {
        let mut best: Option<(f64, Lab)> = None;
        for (bin, around) in bins.iter().zip(&around) {
            if *around < 0.003 * drawing {
                continue;
            }
            let near = seeds
                .iter()
                .map(|seed| apart(*seed, bin.colour))
                .fold(f64::MAX, f64::min);
            let score = near * bin.weight.sqrt();
            if near >= MERGE && best.is_none_or(|(before, _)| score > before) {
                best = Some((score, bin.colour));
            }
        }
        // Fewer colours than asked for.
        let Some((_, colour)) = best else {
            break;
        };
        seeds.push(colour);
    }
    seeds
}

/// How many points are of each bin's colour or near it: in its cell of the
/// Lab space and the 26 about it, each 8 delta E wide.
fn crowds(bins: &[Bin]) -> Vec<f64> {
    const CELL: f64 = 8.0;
    // L from 0 to 100, a and b from -128 to 128, and an empty cell round.
    const SIZES: [usize; 3] = [14, 33, 33];
    let cell = |c: Lab| {
        let from = [c[0], c[1] + 128.0, c[2] + 128.0];
        [0, 1, 2].map(|i| ((from[i] / CELL).floor().max(0.0) as usize).min(SIZES[i] - 1) + 1)
    };
    let index = |[l, a, b]: [usize; 3]| (l * (SIZES[1] + 2) + a) * (SIZES[2] + 2) + b;
    let mut grid = vec![0.0; (SIZES[0] + 2) * (SIZES[1] + 2) * (SIZES[2] + 2)];
    for bin in bins {
        grid[index(cell(bin.colour))] += bin.weight;
    }
    bins.iter()
        .map(|bin| {
            let [l, a, b] = cell(bin.colour);
            let mut sum = 0.0;
            for l in l - 1..=l + 1 {
                for a in a - 1..=a + 1 {
                    sum += grid[index([l, a, b - 1])..=index([l, a, b + 1])]
                        .iter()
                        .sum::<f64>();
                }
            }
            sum
        })
        .collect()
}
