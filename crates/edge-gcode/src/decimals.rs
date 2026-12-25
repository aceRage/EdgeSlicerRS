//! Numbers of a fixed count of decimals. Nearly everything in a G-code
//! file is one, and the standard formatter, which works for any number and
//! any count, took a quarter of the time of writing the layers.

use std::io::Write;

/// Puts `value` at the end of `out` with `places` decimals, five at most:
/// what `{:.places$}` writes, to the digit.
pub(crate) fn put(out: &mut Vec<u8>, value: f64, places: usize) {
    const SCALES: [f64; 6] = [1.0, 10.0, 100.0, 1e3, 1e4, 1e5];
    /// More than a product below a thousand million is rounded by.
    const DOUBT: f64 = 1e-6;
    let scaled = value.abs() * SCALES[places];
    let whole = scaled.floor();
    let over = scaled - whole;
    // Too large for the product to say which way it goes, no number, or as
    // good as halfway between two: the standard formatter goes by the
    // number itself.
    if !(scaled < 1e9 && (over - 0.5).abs() > DOUBT) {
        write!(out, "{value:.places$}").expect("a list of bytes takes all");
        return;
    }
    let mut left = whole as u64 + u64::from(over > 0.5);
    // From the last digit back: ten at most, a point and a sign.
    let mut text = [b'0'; 12];
    let mut at = text.len();
    let mut digit = |byte: u8| {
        at -= 1;
        text[at] = byte;
    };
    for _ in 0..places {
        digit(b'0' + (left % 10) as u8);
        left /= 10;
    }
    if places > 0 {
        digit(b'.');
    }
    loop {
        digit(b'0' + (left % 10) as u8);
        left /= 10;
        if left == 0 {
            break;
        }
    }
    if value.is_sign_negative() {
        digit(b'-');
    }
    out.extend_from_slice(&text[at..]);
}

/// Puts a word at the end of `out`: what it begins with, the space before
/// it included, and its number.
pub(crate) fn word(out: &mut Vec<u8>, name: &str, value: f64, places: usize) {
    out.extend_from_slice(name.as_bytes());
    put(out, value, places);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same(value: f64) {
        for places in 0..6 {
            let mut out = Vec::new();
            put(&mut out, value, places);
            assert_eq!(
                String::from_utf8(out).unwrap(),
                format!("{value:.places$}"),
                "{value:e} to {places}"
            );
        }
    }

    #[test]
    fn a_number_is_written_as_the_standard_formatter_writes_it() {
        // Nothing, halves that are held exactly and ones that are not, what
        // rounds up into another digit, what is too large, and no numbers.
        for value in [
            0.0,
            0.5,
            1.5,
            2.5,
            0.125,
            0.375,
            0.0625,
            0.15625,
            0.000_05,
            0.000_005,
            1.005,
            2.675,
            0.999_999_9,
            9.999_95,
            99.999_5,
            999.999_999,
            1e4,
            9_999.999_99,
            999_999.999,
            1e9,
            1e15,
            1.8e19,
            1e300,
            5e-324,
            f64::EPSILON,
            f64::INFINITY,
            f64::NAN,
        ] {
            same(value);
            same(-value);
        }
        // Coordinates, and the numbers beside each: halfway between two
        // thousandths and the next on either side.
        let mut seed = 1_u64;
        for _ in 0..40_000 {
            seed = seed
                .wrapping_mul(0x5851_F42D_4C95_7F2D)
                .wrapping_add(0x1405_7B7E_F767_814F);
            let value = (seed >> 24) as f64 / 1e9 - 500.0;
            same(value);
            same(value / 1e4);
            let half = ((value * 1e3).floor() + 0.5) / 1e3;
            same(half);
            same(half.next_up());
            same(half.next_down());
        }
    }
}
