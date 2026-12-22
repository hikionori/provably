use crate::lexical::exponent::{mantissa_exponent, scientific_exponent};

#[test]
fn exponent_boundaries() {
    let limit = i32::MAX as usize;
    let counts = [0, 1, 2, 9, limit - 1, limit, limit + 1, usize::MAX];
    let digits = |n: usize| n.min(limit) as i64;
    let clamp = |n: i64| n.clamp(i32::MIN as i64, i32::MAX as i64) as i32;
    for e in [i32::MIN, i32::MIN + 1, -1, 0, 1, i32::MAX - 1, i32::MAX] {
        for a in counts {
            for b in counts {
                let shift = if a == 0 {
                    -digits(b) - 1
                } else {
                    digits(a - 1)
                };
                assert_eq!(scientific_exponent(e, a, b), clamp(i64::from(e) + shift));

                let delta = digits(a.abs_diff(b));
                let shift = if a > b { -delta } else { delta };
                assert_eq!(mantissa_exponent(e, a, b), clamp(i64::from(e) + shift));
            }
        }
    }
}
