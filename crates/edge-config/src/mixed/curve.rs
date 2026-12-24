//! The share of a gradient's filaments over the object's height: a curve
//! between two, or stops of several (MixedFilament.cpp).

/// The most points a curve has (MixedFilament.hpp `kMixedGradientCurveMaxPoints`).
const MOST_POINTS: usize = 16;
/// Points nearer than this are one (`kMixedGradientCurveMinDx`).
const NEAREST: f32 = 0.01;
/// The most stops a gradient has (`kMixedGradientMaxStops`).
const MOST_STOPS: usize = 8;

/// The first filament's share, 0 to 1, over the height, 0 at the bottom and 1
/// at the top. Without points it isn't one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Curve(Vec<(f32, f32)>);

impl Curve {
    /// A curve through points (`normalize_mixed_gradient_curve`): in order, no
    /// two on top of each other, and reaching from the bottom to the top.
    pub fn through(points: &[(f32, f32)]) -> Self {
        let mut sorted: Vec<(f32, f32)> = (points.iter())
            .filter(|(x, y)| x.is_finite() && y.is_finite())
            .map(|(x, y)| (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)))
            .collect();
        sorted.sort_by(|left, right| left.0.total_cmp(&right.0));
        let mut merged: Vec<(f32, f32)> = Vec::new();
        for (x, y) in sorted {
            match merged.last_mut() {
                // The later one stays, and an end stays at the end.
                Some(last) if x - last.0 < NEAREST => {
                    let at = match last.0 {
                        from if from <= 0.0 => 0.0,
                        _ if x >= 1.0 => 1.0,
                        from => from,
                    };
                    *last = (at, y);
                }
                _ => merged.push((x, y)),
            }
        }
        let (Some(first), Some(last)) = (merged.first().copied(), merged.last().copied()) else {
            return Self::default();
        };
        if first.0 > 0.0 {
            merged.insert(0, (0.0, first.1));
        }
        if last.0 < 1.0 {
            merged.push((1.0, last.1));
        }
        if merged.len() > MOST_POINTS {
            let top = merged[merged.len() - 1];
            merged.truncate(MOST_POINTS - 1);
            merged.push(top);
        }
        Self(merged)
    }

    /// The points, bottom first.
    pub fn points(&self) -> &[(f32, f32)] {
        &self.0
    }

    /// Whether there is a curve at all.
    pub fn is_none(&self) -> bool {
        self.0.len() < 2
    }

    /// A curve as a row holds it, `x:y_x:y`; no curve where it can't be read.
    pub(super) fn read(text: &str) -> Self {
        let number = |text: &str| text.trim().parse::<f64>().ok().map(|number| number as f32);
        let points: Option<Vec<(f32, f32)>> = (text.split('_'))
            .map(|point| {
                let (x, y) = point.split_once(':')?;
                Some((number(x)?, number(y)?))
            })
            .collect();
        match points {
            Some(points) if points.len() >= 2 => Self::through(&points),
            _ => Self::default(),
        }
    }

    pub(super) fn text(&self) -> String {
        let points: Vec<String> = (self.0.iter())
            .map(|(x, y)| format!("{}:{}", short(*x), short(*y)))
            .collect();
        points.join("_")
    }

    /// The share at a height (`evaluate_mixed_gradient_curve`): smooth through
    /// the points and never past them.
    pub fn at(&self, up: f32) -> f32 {
        let points = &self.0;
        let (Some(first), Some(last)) = (points.first(), points.last()) else {
            return 0.5;
        };
        let up = up.clamp(0.0, 1.0);
        if points.len() == 1 || up <= first.0 {
            return first.1;
        }
        if up >= last.0 {
            return last.1;
        }
        let wide: Vec<f32> = (points.windows(2))
            .map(|pair| (pair[1].0 - pair[0].0).max(1e-6))
            .collect();
        let steep: Vec<f32> = (points.windows(2).zip(&wide))
            .map(|(pair, wide)| (pair[1].1 - pair[0].1) / wide)
            .collect();
        // Fritsch-Butland tangents, so that it never overshoots.
        let ends = steep.len() - 1;
        let tangent = |index: usize| {
            if index == 0 {
                return steep[0];
            }
            if index > ends {
                return steep[ends];
            }
            let (before, after) = (steep[index - 1], steep[index]);
            if before * after <= 0.0 {
                return 0.0;
            }
            let nearer = 2.0 * wide[index] + wide[index - 1];
            let further = wide[index] + 2.0 * wide[index - 1];
            (nearer + further) / (nearer / before + further / after)
        };
        let mut part = 0;
        while part + 2 < points.len() && up > points[part + 1].0 {
            part += 1;
        }
        let (from, to) = (points[part], points[part + 1]);
        let s = (up - from.0) / wide[part];
        let (s2, s3) = (s * s, s * s * s);
        let share = (2.0 * s3 - 3.0 * s2 + 1.0) * from.1
            + (s3 - 2.0 * s2 + s) * wide[part] * tangent(part)
            + (-2.0 * s3 + 3.0 * s2) * to.1
            + (s3 - s2) * wide[part] * tangent(part + 1);
        share.clamp(from.1.min(to.1), from.1.max(to.1))
    }

    /// Whether its two ends say all of it, within the 1 to 99 % those are held
    /// to (`mixed_gradient_curve_is_linear`).
    pub(super) fn is_straight(&self) -> bool {
        let (Some(first), Some(last)) = (self.0.first(), self.0.last()) else {
            return true;
        };
        let beyond = |share: f32| !(0.01 - 1e-4..=0.99 + 1e-4).contains(&share);
        if self.is_none() {
            return true;
        }
        if beyond(first.1) || beyond(last.1) {
            return false;
        }
        let wide = last.0 - first.0;
        wide <= 0.0
            || self.0.iter().all(|(x, y)| {
                let straight = first.1 + (last.1 - first.1) * (x - first.0) / wide;
                (y - straight).abs() <= 1e-3
            })
    }

    /// Whether it goes straight from all of one filament to all of the next, as
    /// between two stops without a curve (`is_default_transition_curve`).
    fn is_plain(&self) -> bool {
        let (Some(first), Some(last)) = (self.0.first(), self.0.last()) else {
            return true;
        };
        let falls = last.1 - first.1;
        self.is_none()
            || ((first.1 - 1.0).abs() <= 1e-4
                && last.1.abs() <= 1e-4
                && (self.0.iter()).all(|(x, y)| (y - (first.1 + falls * x)).abs() <= 1e-3))
    }
}

/// A filament of a gradient of several, and the heights it is laid alone
/// between, 0 at the bottom and 1 at the top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stop {
    pub filament: usize,
    pub from: f32,
    pub to: f32,
}

impl Stop {
    /// Stops as a row holds them, `filament:from:to_…`; none where they can't
    /// be read (`decode_mixed_gradient_stops`).
    pub(super) fn read(text: &str) -> Vec<Self> {
        let read = |text: &str| {
            let mut parts = text.splitn(3, ':');
            let filament = parts.next()?;
            if filament.len() > 3 || !filament.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            Some(Self {
                filament: filament.parse().ok()?,
                from: parts.next()?.parse::<f64>().ok()? as f32,
                to: parts.next()?.parse::<f64>().ok()? as f32,
            })
        };
        text.split('_')
            .map(read)
            .collect::<Option<_>>()
            .unwrap_or_default()
    }

    pub(super) fn text(stops: &[Self]) -> String {
        let stops: Vec<String> = (stops.iter())
            .map(|stop| format!("{}:{}:{}", stop.filament, short(stop.from), short(stop.to)))
            .collect();
        stops.join("_")
    }
}

/// Stops in order from the bottom to the top, with a curve for each way from
/// one to the next (`normalize_mixed_gradient_stops`).
pub(super) fn settle(stops: &[Stop], curves: &[Curve]) -> (Vec<Stop>, Vec<Curve>) {
    let mut kept: Vec<Stop> = Vec::new();
    let mut between: Vec<Curve> = Vec::new();
    for (index, stop) in stops.iter().enumerate() {
        if stop.filament == 0 || kept.len() == MOST_STOPS {
            continue;
        }
        if !kept.is_empty() {
            let curve = curves.get(index - 1).map(|curve| Curve::through(&curve.0));
            between.push(curve.filter(|curve| !curve.is_plain()).unwrap_or_default());
        }
        kept.push(*stop);
    }
    let mut before = 0.0f32;
    for stop in &mut kept {
        let held = |at: f32, otherwise: f32| {
            if at.is_finite() {
                at.clamp(0.0, 1.0)
            } else {
                otherwise
            }
        };
        stop.from = held(stop.from, before).max(before);
        stop.to = held(stop.to, stop.from).max(stop.from);
        before = stop.to;
    }
    if let Some(first) = kept.first_mut() {
        first.from = 0.0;
    }
    if let Some(last) = kept.last_mut() {
        last.to = 1.0;
    }
    (kept, between)
}

/// The share of each stop at a height (`evaluate_mixed_gradient_stops`).
pub(super) fn shares(stops: &[Stop], curves: &[Curve], up: f32) -> Vec<f32> {
    let mut shares = vec![0.0; stops.len()];
    let up = if up.is_finite() {
        up.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let Some(at) = (stops.iter().position(|stop| up <= stop.to)).or(stops.len().checked_sub(1))
    else {
        return shares;
    };
    if at == 0 || up >= stops[at].from {
        shares[at] = 1.0;
        return shares;
    }
    let (from, to) = (stops[at - 1].to, stops[at].from);
    let along = if to - from > 1e-6 {
        ((up - from) / (to - from)).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let before = match curves.get(at - 1).filter(|curve| !curve.is_none()) {
        Some(curve) => curve.at(along).clamp(0.0, 1.0),
        None => 1.0 - along,
    };
    shares[at - 1] = before;
    shares[at] = 1.0 - before;
    shares
}

/// A share as a row holds it: four decimals, without the last zeros.
fn short(share: f32) -> String {
    trimmed(&format!("{:.4}", f64::from(share.clamp(0.0, 1.0))))
}

/// A decimal number without the zeros at its end.
pub(super) fn trimmed(number: &str) -> String {
    let short = number.trim_end_matches('0').trim_end_matches('.');
    match short {
        "" | "-0" => "0".to_owned(),
        _ => short.to_owned(),
    }
}
