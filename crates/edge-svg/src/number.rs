//! Numbers, lengths and transforms as SVG attributes write them.

use crate::xml::is_space;

/// The number at the start of `text` and what follows it (NanoSVG's
/// `nsvg__parseNumber` and `nsvg__atof`); 0 where there is none. An `e`
/// that starts `em` or `ex` is a unit, not an exponent.
///
/// Not as NanoSVG: it reads the digits after the point as one 64-bit
/// whole number, so that from nineteen of them on the value is wrong
/// (0.12345678901234567890123 comes out as 0.0000922); here they are read
/// as they stand.
pub(crate) fn number(text: &str) -> (f64, &str) {
    let bytes = text.as_bytes();
    let digits = |mut at: usize| {
        while bytes.get(at).is_some_and(u8::is_ascii_digit) {
            at += 1;
        }
        at
    };
    let sign = usize::from(matches!(bytes.first(), Some(b'-' | b'+')));
    let mut end = digits(sign);
    let mut count = end - sign;
    if bytes.get(end) == Some(&b'.') {
        let after = digits(end + 1);
        count += after - end - 1;
        end = after;
    }
    let mantissa = end;
    if matches!(bytes.get(end), Some(b'e' | b'E'))
        && !matches!(bytes.get(end + 1), Some(b'm' | b'x'))
    {
        let from = end + 1 + usize::from(matches!(bytes.get(end + 1), Some(b'-' | b'+')));
        let to = digits(from);
        // An `e` with no digits after it is passed over with its sign.
        end = to;
        if to > from && count > 0 {
            return (text[..to].parse().unwrap_or(0.0), &text[to..]);
        }
    }
    let value = if count > 0 {
        text[..mantissa].parse().unwrap_or(0.0)
    } else {
        0.0
    };
    (value, &text[end..])
}

/// Whether a number starts at `b` (`nsvg__getNextPathItem`).
pub(crate) fn starts_number(b: u8) -> bool {
    b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.')
}

pub(crate) fn skip_separators(text: &str) -> &str {
    let at = text
        .bytes()
        .position(|b| !(is_space(b) || b == b','))
        .unwrap_or(text.len());
    &text[at..]
}

/// What a length is given in (`NSVGunits`).
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Unit {
    User,
    Pt,
    Pc,
    Mm,
    Cm,
    In,
    Percent,
    Em,
    Ex,
}

/// A length and its unit (`nsvg__parseCoordinateRaw`).
pub(crate) fn length(text: &str) -> (f32, Unit) {
    let (value, rest) = number(text.trim_start());
    let unit = match rest.as_bytes() {
        [b'p', b't', ..] => Unit::Pt,
        [b'p', b'c', ..] => Unit::Pc,
        [b'm', b'm', ..] => Unit::Mm,
        [b'c', b'm', ..] => Unit::Cm,
        [b'i', b'n', ..] => Unit::In,
        [b'%', ..] => Unit::Percent,
        [b'e', b'm', ..] => Unit::Em,
        [b'e', b'x', ..] => Unit::Ex,
        _ => Unit::User,
    };
    (value as f32, unit)
}

/// A transform: a point goes to `x·m0 + y·m2 + m4`, `x·m1 + y·m3 + m5`.
pub(crate) type Matrix = [f32; 6];

pub(crate) const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// First `t`, then `s` (`nsvg__xformMultiply`).
pub(crate) fn then(t: &Matrix, s: &Matrix) -> Matrix {
    [
        t[0] * s[0] + t[1] * s[2],
        t[0] * s[1] + t[1] * s[3],
        t[2] * s[0] + t[3] * s[2],
        t[2] * s[1] + t[3] * s[3],
        t[4] * s[0] + t[5] * s[2] + s[4],
        t[4] * s[1] + t[5] * s[3] + s[5],
    ]
}

pub(crate) fn apply(m: &Matrix, x: f32, y: f32) -> [f32; 2] {
    [x * m[0] + y * m[2] + m[4], x * m[1] + y * m[3] + m[5]]
}

/// How long a unit is after it, on average (`nsvg__getAverageScale`).
pub(crate) fn average_scale(m: &Matrix) -> f32 {
    let x = (m[0] * m[0] + m[2] * m[2]).sqrt();
    let y = (m[1] * m[1] + m[3] * m[3]).sqrt();
    (x + y) * 0.5
}

/// A `transform` attribute (`nsvg__parseTransform`). One of its steps with
/// the wrong count of numbers is left out; NanoSVG takes the numbers of the
/// step before it again, or whatever its stack held.
pub(crate) fn transform(mut text: &str) -> Matrix {
    let mut all = IDENTITY;
    while let Some(open) = text.find('(') {
        let name = text[..open].trim_end();
        let Some(close) = text[open..].find(')') else {
            break;
        };
        let mut inside = &text[open + 1..open + close];
        let mut args: Vec<f32> = Vec::new();
        while let Some(at) = inside.bytes().position(starts_number) {
            let (value, rest) = number(&inside[at..]);
            // A lone sign or point is passed over.
            inside = if rest.len() == inside.len() - at {
                &rest[1..]
            } else {
                rest
            };
            args.push(value as f32);
            if args.len() > 6 {
                break;
            }
        }
        let degrees = |angle: f32| angle / 180.0 * std::f32::consts::PI;
        let step = if name.ends_with("matrix") {
            <Matrix>::try_from(args).ok()
        } else if name.ends_with("translate") {
            match args[..] {
                [x] => Some([1.0, 0.0, 0.0, 1.0, x, 0.0]),
                [x, y] => Some([1.0, 0.0, 0.0, 1.0, x, y]),
                _ => None,
            }
        } else if name.ends_with("scale") {
            match args[..] {
                [s] => Some([s, 0.0, 0.0, s, 0.0, 0.0]),
                [x, y] => Some([x, 0.0, 0.0, y, 0.0, 0.0]),
                _ => None,
            }
        } else if name.ends_with("rotate") {
            let about = match args[..] {
                [_] => Some([0.0, 0.0]),
                [_, x, y] => Some([x, y]),
                _ => None,
            };
            about.map(|[x, y]| {
                let (sin, cos) = degrees(args[0]).sin_cos();
                let there = [1.0, 0.0, 0.0, 1.0, -x, -y];
                let turned = then(&there, &[cos, sin, -sin, cos, 0.0, 0.0]);
                then(&turned, &[1.0, 0.0, 0.0, 1.0, x, y])
            })
        } else if name.ends_with("skewX") && args.len() == 1 {
            Some([1.0, 0.0, degrees(args[0]).tan(), 1.0, 0.0, 0.0])
        } else if name.ends_with("skewY") && args.len() == 1 {
            Some([1.0, degrees(args[0]).tan(), 0.0, 1.0, 0.0, 0.0])
        } else {
            None
        };
        if let Some(step) = step {
            all = then(&step, &all);
        }
        text = &text[open + close + 1..];
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_as_written() {
        assert_eq!(number("12.5e2,3"), (1250.0, ",3"));
        assert_eq!(number("-.5-1"), (-0.5, "-1"));
        assert_eq!(number("5.").0, 5.0);
        assert_eq!(number("1em"), (1.0, "em"));
        assert_eq!(number("3e"), (3.0, ""));
        assert_eq!(number("x"), (0.0, "x"));
        let (long, _) = number("0.12345678901234567890123");
        assert!((long - 0.123_456_789).abs() < 1e-9);
    }

    #[test]
    fn transforms_run_right_to_left() {
        let m = transform("translate(10 20) scale(2)");
        assert_eq!(apply(&m, 1.0, 1.0), [12.0, 22.0]);
        let m = transform("rotate(90 5 5)");
        let [x, y] = apply(&m, 5.0, 0.0);
        assert!((x - 10.0).abs() < 1e-5 && (y - 5.0).abs() < 1e-5);
        assert_eq!(transform("matrix(1 2 3) translate()"), IDENTITY);
        assert_eq!(transform("scale(- . +"), IDENTITY);
    }
}
