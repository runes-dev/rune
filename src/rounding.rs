//! Decimal rounding and exact numeric comparison with CPython semantics.

use std::cmp::Ordering;

const LIMB_BASE: u64 = 1_000_000_000;

/// Rounds `value` to `ndigits` decimal places, using the exact decimal
/// expansion of the binary float and round-half-even.
pub fn round_float(value: f64, ndigits: i64) -> f64 {
    if !value.is_finite() || ndigits >= 400 {
        return value;
    }
    let negative = value.is_sign_negative();
    if ndigits <= -400 {
        return if negative { -0.0 } else { 0.0 };
    }
    let (digits, scale) = exact_decimal(value.abs());
    if scale as i64 <= ndigits {
        return value;
    }
    let rounded = round_decimal(&digits, (scale as i64 - ndigits) as usize);
    let text = format_decimal(&rounded, ndigits, negative);
    text.parse::<f64>()
        .unwrap_or(if negative { -0.0 } else { 0.0 })
}

/// Rounds an integer to a power of ten, leaving non-negative digit counts alone.
pub fn round_int(value: i64, ndigits: i64) -> i64 {
    if ndigits >= 0 {
        return value;
    }
    let shift = (-ndigits) as usize;
    if shift >= 19 {
        return 0;
    }
    let digits = value.unsigned_abs().to_string();
    let rounded = format!("{}{}", round_decimal(&digits, shift), "0".repeat(shift));
    if let Ok(parsed) = rounded.parse::<i64>() {
        return if value.is_negative() { -parsed } else { parsed };
    }
    if value.is_negative() {
        i64::MIN
    } else {
        i64::MAX
    }
}

/// Compares an integer with a float exactly, as CPython does for large ints
/// where converting the integer to f64 would lose precision.
pub fn cmp_int_float(integer: i64, float: f64) -> Option<Ordering> {
    if float.is_nan() {
        return None;
    }
    if float.is_infinite() {
        return Some(if float > 0.0 {
            Ordering::Less
        } else {
            Ordering::Greater
        });
    }
    if integer == 0 || float == 0.0 {
        return Some(match (integer.cmp(&0), float.partial_cmp(&0.0)) {
            (_, Some(Ordering::Equal)) => integer.cmp(&0),
            (Ordering::Equal, Some(ordering)) => ordering.reverse(),
            _ => integer.cmp(&0),
        });
    }
    let magnitude = cmp_magnitudes(integer.unsigned_abs(), float.abs());
    Some(match (integer < 0, float.is_sign_negative()) {
        (false, false) => magnitude,
        (false, true) => Ordering::Greater,
        (true, false) => Ordering::Less,
        (true, true) => magnitude.reverse(),
    })
}

fn cmp_magnitudes(integer: u64, float: f64) -> Ordering {
    let (digits, scale) = exact_decimal(float);
    let mut limbs = u64_limbs(integer);
    for _ in 0..scale {
        multiply_small(&mut limbs, 10);
    }
    compare_digits(&limbs_to_decimal(&limbs), &digits)
}

fn compare_digits(left: &str, right: &str) -> Ordering {
    left.len().cmp(&right.len()).then_with(|| left.cmp(right))
}

/// The exact decimal digits of a non-negative float and its decimal scale.
/// Every binary float is `digits / 10^scale` because 1/2^k = 5^k / 10^k.
fn exact_decimal(value: f64) -> (String, usize) {
    let bits = value.to_bits();
    let biased = ((bits >> 52) & 0x7ff) as i32;
    let fraction = bits & ((1u64 << 52) - 1);
    let (mantissa, exponent) = if biased == 0 {
        (fraction, -1074)
    } else {
        (fraction | (1u64 << 52), biased - 1075)
    };
    let mut limbs = u64_limbs(mantissa);
    if exponent >= 0 {
        for _ in 0..exponent {
            multiply_small(&mut limbs, 2);
        }
        (limbs_to_decimal(&limbs), 0)
    } else {
        let scale = (-exponent) as usize;
        for _ in 0..scale {
            multiply_small(&mut limbs, 5);
        }
        (limbs_to_decimal(&limbs), scale)
    }
}

fn u64_limbs(mut value: u64) -> Vec<u32> {
    if value == 0 {
        return vec![0];
    }
    let mut limbs = Vec::new();
    while value > 0 {
        limbs.push((value % LIMB_BASE) as u32);
        value /= LIMB_BASE;
    }
    limbs
}

fn multiply_small(limbs: &mut Vec<u32>, factor: u32) {
    let mut carry = 0u64;
    for limb in limbs.iter_mut() {
        let product = u64::from(*limb) * u64::from(factor) + carry;
        *limb = (product % LIMB_BASE) as u32;
        carry = product / LIMB_BASE;
    }
    if carry > 0 {
        limbs.push(carry as u32);
    }
}

fn limbs_to_decimal(limbs: &[u32]) -> String {
    let Some((&last, rest)) = limbs.split_last() else {
        return "0".to_string();
    };
    let mut text = last.to_string();
    for limb in rest.iter().rev() {
        text.push_str(&format!("{limb:09}"));
    }
    text
}

/// Rounds the integer `digits` to a multiple of `10^shift`, half to even.
fn round_decimal(digits: &str, shift: usize) -> String {
    if shift >= digits.len() + 1 {
        return "0".to_string();
    }
    let cut = digits.len() - shift;
    let (prefix, remainder) = digits.split_at(cut);
    let bytes = remainder.as_bytes();
    let above_half = bytes[0] > b'5';
    let below_half = bytes[0] < b'5';
    let odd = prefix
        .as_bytes()
        .last()
        .is_some_and(|digit| (digit - b'0') % 2 == 1);
    let tie_breaks_up = bytes[0] == b'5' && (bytes[1..].iter().any(|digit| *digit != b'0') || odd);
    let rounded = if above_half || tie_breaks_up {
        increment_decimal(prefix)
    } else {
        prefix.to_string()
    };
    let trimmed = rounded.trim_start_matches('0');
    if trimmed.is_empty() {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}

fn increment_decimal(digits: &str) -> String {
    let mut bytes = digits.as_bytes().to_vec();
    for digit in bytes.iter_mut().rev() {
        if *digit < b'9' {
            *digit += 1;
            return String::from_utf8(bytes).expect("decimal digits stay ASCII");
        }
        *digit = b'0';
    }
    format!(
        "1{}",
        String::from_utf8(bytes).expect("decimal digits stay ASCII")
    )
}

/// Formats rounded integer digits with `ndigits` places after the point.
fn format_decimal(digits: &str, ndigits: i64, negative: bool) -> String {
    let text = if ndigits <= 0 {
        format!("{}{}", digits, "0".repeat((-ndigits) as usize))
    } else {
        let width = ndigits as usize;
        let padded = format!("{:0>width$}", digits, width = width + 1);
        let split = padded.len() - width;
        format!("{}.{}", &padded[..split], &padded[split..])
    };
    if negative {
        format!("-{text}")
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_round_float_uses_exact_binary_value() {
        assert_eq!(round_float(2.675, 2), 2.67);
        assert_eq!(round_float(2.685, 2), 2.69);
        assert_eq!(round_float(-2.675, 2), -2.67);
        assert_eq!(round_float(0.125, 2), 0.12);
        assert_eq!(round_float(0.135, 2), 0.14);
    }

    #[test]
    fn test_round_float_preserves_negative_zero() {
        assert_eq!(round_float(-0.1, 0).to_bits(), (-0.0f64).to_bits());
        assert_eq!(round_float(1e308, -400), 0.0);
    }

    #[test]
    fn test_round_float_handles_small_and_large_scales() {
        assert_eq!(round_float(1234.567, -1), 1230.0);
        assert_eq!(round_float(5e-324, 324), 5e-324);
        assert_eq!(round_float(5e-324, 323), 0.0);
        assert!(round_float(f64::INFINITY, 2).is_infinite());
    }

    #[test]
    fn test_round_int_uses_half_even() {
        assert_eq!(round_int(1234, -2), 1200);
        assert_eq!(round_int(1250, -2), 1200);
        assert_eq!(round_int(1350, -2), 1400);
        assert_eq!(round_int(-1250, -2), -1200);
        assert_eq!(round_int(1234, 2), 1234);
    }
}
