//! The note at a file's end on how evenly its layers take their time
//! (GCode/LayerTimeSpread.cpp `compute_layer_time_spread` and
//! `format_layer_time_spread_comment`).

/// A layer counts as near the middle one within this many seconds of it.
const BAND: f64 = 2.0;

/// How long each layer takes, by when each starts and the print ends. The
/// first has what comes before it too, and the last what comes after, as the
/// reference books them.
pub(crate) fn times(starts: &[f64], end: f64) -> Vec<f64> {
    (0..starts.len())
        .map(|layer| {
            let from = if layer == 0 { 0.0 } else { starts[layer] };
            starts.get(layer + 1).copied().unwrap_or(end) - from
        })
        .collect()
}

/// The share `p` of the way up the `sorted` times, between the two nearest.
fn percentile(sorted: &[f64], p: f64) -> f64 {
    let at = p * (sorted.len() - 1) as f64;
    let low = at.floor() as usize;
    let high = (low + 1).min(sorted.len() - 1);
    sorted[low] + (sorted[high] - sorted[low]) * (at - low as f64)
}

/// The line, without the first and the last layer, which carry the
/// printer's own G-code, and layers that take no time. No ` = ` in it, so
/// nothing that reads the file's settings takes it for one.
pub(crate) fn said(times: &[f64]) -> String {
    let all = times.len();
    let counted: Vec<(usize, f64)> = (times.iter().copied().enumerate())
        .skip(1)
        .take(all.saturating_sub(2))
        .filter(|(_, time)| *time > 0.0)
        .map(|(layer, time)| (layer + 1, time))
        .collect();
    let (Some((from, _)), Some((to, _))) = (counted.first(), counted.last()) else {
        return format!("; layer time spread: none ({all} layers, first and last left out)\n");
    };
    // The first of those that tie.
    let least = (counted.iter()).fold(counted[0], |a, b| if b.1 < a.1 { *b } else { a });
    let most = (counted.iter()).fold(counted[0], |a, b| if b.1 > a.1 { *b } else { a });
    let mut sorted: Vec<f64> = counted.iter().map(|(_, time)| *time).collect();
    sorted.sort_by(f64::total_cmp);
    let median = percentile(&sorted, 0.5);
    let near = (sorted.iter())
        .filter(|time| (**time - median).abs() <= BAND)
        .count();
    let layers = sorted.len();
    format!(
        "; layer time spread: layers {from}-{to} of {all} ({layers} counted), min {:.1} s (layer {}), \
         p10 {:.1} s, median {median:.1} s, p90 {:.1} s, max {:.1} s (layer {}), max/min {:.1}x, \
         within {BAND:.1} s of median {near}/{layers} ({:.0}%)\n",
        least.1,
        least.0,
        percentile(&sorted, 0.1),
        percentile(&sorted, 0.9),
        most.1,
        most.0,
        most.1 / least.1,
        100.0 * near as f64 / layers as f64,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_layer_runs_to_the_next_and_the_first_from_the_start() {
        assert_eq!(times(&[5.0, 12.0, 20.0], 31.0), [12.0, 8.0, 11.0]);
        assert_eq!(times(&[], 3.0), [0.0; 0]);
    }

    #[test]
    fn the_spread_is_said_as_the_reference_says_it() {
        // Five counted, 4 to 12 s, the layer that takes none left out.
        // Tenths of the way: 0.4 and 3.6 steps up 4, 5, 6, 8, 12.
        let line = said(&[99.0, 6.0, 4.0, 0.0, 12.0, 5.0, 8.0, 50.0]);
        assert_eq!(
            line,
            "; layer time spread: layers 2-7 of 8 (5 counted), min 4.0 s (layer 3), p10 4.4 s, \
             median 6.0 s, p90 10.4 s, max 12.0 s (layer 5), max/min 3.0x, within 2.0 s of median \
             4/5 (80%)\n"
        );
        assert_eq!(
            said(&[3.0, 4.0]),
            "; layer time spread: none (2 layers, first and last left out)\n"
        );
    }
}
