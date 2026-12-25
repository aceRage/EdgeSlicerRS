//! The long integers of the Voronoi library, whose sums and products are
//! this repository's own (`vendor/boostvoronoi`).

use boostvoronoi::extended_scalar::extended_int::ExtendedInt;

/// Numbers of one chunk and of two, with chunks of all ones and all zeros
/// among them, where a carry or a borrow runs on.
const NUMBERS: [i64; 14] = [
    0,
    1,
    -1,
    7,
    -40_000_000,
    0xFFFF_FFFF,
    0x1_0000_0000,
    -0x1_0000_0001,
    0x7FFF_FFFF_0000_0000,
    0x7FFF_FFFF_FFFF_FFFF,
    -0x7FFF_FFFF_FFFF_FFFF,
    0x0000_0001_FFFF_FFFF,
    -123_456_789_012_345,
    3_037_000_500,
];

#[test]
fn sums_and_products_are_exact() {
    for a in NUMBERS {
        for b in NUMBERS {
            let (long_a, long_b) = (ExtendedInt::from(a), ExtendedInt::from(b));
            // Short enough to have as a float to the last bit.
            for (long, short) in [
                (&long_a + &long_b, i128::from(a) + i128::from(b)),
                (&long_a - &long_b, i128::from(a) - i128::from(b)),
                (&long_a * &long_b, i128::from(a) * i128::from(b)),
            ] {
                assert_eq!(long.is_zero(), short == 0, "{a} {b}");
                assert_eq!(long.is_neg(), short < 0, "{a} {b}");
                assert!((long.d() / short as f64 - 1.0).abs() < 1e-15 || short == 0);
            }
            // And of any length: (a + b)^8 - (a - b)^8 worked out two ways.
            let square = |x: &ExtendedInt| x * x;
            let (sum, less) = (square(&(&long_a + &long_b)), square(&(&long_a - &long_b)));
            let (sum4, less4) = (square(&sum), square(&less));
            let one = &square(&sum4) - &square(&less4);
            let other = &(&(&sum4 + &less4) * &(&sum + &less)) * &(&sum - &less);
            // A number may keep a chunk of nothing at its top, so both are
            // compared on top of one that is longer than either.
            let longer = [(); 5]
                .iter()
                .fold(ExtendedInt::from(i64::MAX), |x, ()| square(&x));
            assert!(
                (&(&one + &longer) - &(&other + &longer)).is_zero(),
                "{a} {b}"
            );
            let off = &other + &ExtendedInt::from(1_i64);
            assert!(
                !(&(&one + &longer) - &(&off + &longer)).is_zero(),
                "{a} {b}"
            );
        }
    }
}
