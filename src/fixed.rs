//! Fixed-point navigation and reference orbits, with 832 fractional bits.

use num_bigint::{BigInt, Sign};
use num_traits::{ToPrimitive, Zero};

pub const FRACTION_BITS: usize = 832;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fixed(pub BigInt);

impl Fixed {
    pub fn zero() -> Self {
        Self(BigInt::zero())
    }

    pub fn parse(text: &str) -> Result<Self, &'static str> {
        let text = text.trim();
        if text.is_empty() || text.len() > 450 {
            return Err("Enter a decimal number (up to 450 characters).");
        }
        let (coefficient, exponent) = match text.find(['e', 'E']) {
            Some(i) => (
                &text[..i],
                text[i + 1..]
                    .parse::<i32>()
                    .map_err(|_| "Invalid exponent.")?,
            ),
            None => (text, 0),
        };
        if exponent.unsigned_abs() > 300 {
            return Err("The exponent must be between -300 and 300.");
        }
        let (negative, coefficient) = match coefficient.as_bytes().first() {
            Some(b'-') => (true, &coefficient[1..]),
            Some(b'+') => (false, &coefficient[1..]),
            _ => (false, coefficient),
        };
        let mut digits = String::new();
        let mut decimal_places = 0_i32;
        let mut decimal_seen = false;
        for c in coefficient.chars() {
            if c == '.' && !decimal_seen {
                decimal_seen = true;
            } else if c.is_ascii_digit() {
                digits.push(c);
                if decimal_seen {
                    decimal_places += 1;
                }
            } else {
                return Err("Invalid decimal number.");
            }
        }
        if digits.is_empty() || digits.len() > 400 {
            return Err("Enter a decimal number with at most 400 digits.");
        }
        let mut value = BigInt::parse_bytes(digits.as_bytes(), 10).ok_or("Invalid number.")?;
        let nonzero = !value.is_zero();
        value <<= FRACTION_BITS;
        let decimal_power = exponent - decimal_places;
        if decimal_power >= 0 {
            value *= BigInt::from(10_u8).pow(decimal_power as u32);
        } else {
            value /= BigInt::from(10_u8).pow((-decimal_power) as u32);
        }
        if nonzero && value.is_zero() {
            return Err("The number is too small for the available precision.");
        }
        if negative {
            value = -value;
        }
        Ok(Self(value))
    }

    /// Converts a finite IEEE-754 number without first rounding it to decimal.
    pub fn from_f64(value: f64) -> Self {
        assert!(value.is_finite());
        if value == 0.0 {
            return Self::zero();
        }
        let bits = value.to_bits();
        let raw_exponent = ((bits >> 52) & 0x7ff) as i32;
        let mantissa = bits & ((1_u64 << 52) - 1);
        let (significand, exponent) = if raw_exponent == 0 {
            (mantissa, -1074)
        } else {
            (mantissa | (1_u64 << 52), raw_exponent - 1023 - 52)
        };
        let shift = exponent + FRACTION_BITS as i32;
        let mut value = BigInt::from(significand);
        if shift >= 0 {
            value <<= shift as usize;
        } else {
            value >>= (-shift) as usize;
        }
        if bits >> 63 != 0 {
            value = -value;
        }
        Self(value)
    }

    pub fn to_f64(&self) -> f64 {
        // Keep a guard bit and check for any discarded bits below it.
        // Shifting a negative BigInt first would round towards minus infinity.
        let magnitude = self.0.magnitude();
        let shift = magnitude.bits().saturating_sub(53);
        let mut top = (magnitude >> shift).to_u64().unwrap();
        if shift > 0
            && magnitude.bit(shift - 1)
            && (top & 1 != 0
                || magnitude
                    .trailing_zeros()
                    .is_some_and(|zeros| zeros < shift - 1))
        {
            top += 1;
        }
        let value = top as f64 * 2_f64.powi(shift as i32 - FRACTION_BITS as i32);
        if self.0.sign() == Sign::Minus {
            -value
        } else {
            value
        }
    }

    pub fn decimal(&self, places: usize) -> String {
        let places = places.min(225);
        let half = BigInt::from(1_u8) << (FRACTION_BITS - 1);
        self.decimal_with_bias(places, half)
    }

    /// Keeps enough decimal places for `parse` to recover the exact fixed-point coordinate.
    pub fn storage_decimal(&self) -> String {
        let places = (FRACTION_BITS * 30_103).div_ceil(100_000);
        let round_up = (BigInt::from(1_u8) << FRACTION_BITS) - 1;
        let decimal = self.decimal_with_bias(places, round_up);
        decimal
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    }

    fn decimal_with_bias(&self, places: usize, bias: BigInt) -> String {
        let negative = self.0.sign() == Sign::Minus;
        let value = if negative { -&self.0 } else { self.0.clone() };
        let factor = BigInt::from(10_u8).pow(places as u32);
        let rounded: BigInt = ((value * factor) + bias) >> FRACTION_BITS;
        let digits = rounded.to_str_radix(10);
        let formatted = if places == 0 {
            digits
        } else if digits.len() <= places {
            format!("0.{}{}", "0".repeat(places - digits.len()), digits)
        } else {
            let split = digits.len() - places;
            format!("{}.{}", &digits[..split], &digits[split..])
        };
        if negative && !rounded.is_zero() {
            format!("-{formatted}")
        } else {
            formatted
        }
    }

    pub fn add(&self, rhs: &Self) -> Self {
        Self(&self.0 + &rhs.0)
    }

    pub fn sub(&self, rhs: &Self) -> Self {
        Self(&self.0 - &rhs.0)
    }

    pub fn mul(&self, rhs: &Self) -> Self {
        Self((&self.0 * &rhs.0) >> FRACTION_BITS)
    }

    pub fn twice(&self) -> Self {
        Self(&self.0 << 1_usize)
    }

    /// Interpolate without converting the coordinates themselves to `f64`.
    pub fn interpolate(&self, other: &Self, amount: f64) -> Self {
        if amount <= 0.0 {
            return self.clone();
        }
        if amount >= 1.0 {
            return other.clone();
        }
        let fraction = (amount * (1_u64 << 53) as f64).round() as u64;
        Self(&self.0 + (((&other.0 - &self.0) * fraction) >> 53_usize))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimal_roundtrip_and_small_offsets_survive() {
        let base = Fixed::parse("-1.74919762896578937419423768162729211653261585574161734756645570271259437106847945278504682550816934045282325615313706").unwrap();
        let delta = Fixed::from_f64(1e-113);
        let moved = base.add(&delta);
        assert_ne!(base, moved);
        assert_eq!(base.to_f64(), moved.to_f64());
        let decimal = moved.decimal(130);
        let restored = Fixed::parse(&decimal).unwrap();
        assert!((restored.sub(&moved)).to_f64().abs() < 1e-129);
    }

    #[test]
    fn parse_rejects_bad_inputs() {
        for text in ["", ".", "1.2.3", "NaN", "1e9999", "--2", "1e-300"] {
            assert!(Fixed::parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn conversion_rounds_mirrored_coordinates_to_nearest_even() {
        for s in ["0.3", "1.1", "0.00000001", "1e-180", "999999.3"] {
            let x = Fixed::parse(s).unwrap().to_f64();
            assert_eq!(x, s.parse::<f64>().unwrap());
            assert_eq!(Fixed::parse(&format!("-{s}")).unwrap().to_f64(), -x);
        }
        let one = BigInt::from(1u8) << FRACTION_BITS;
        let half = BigInt::from(1u8) << (FRACTION_BITS - 53);
        for (offset, ulps) in [(1, 0), (3, 2), (5, 2), (7, 4)] {
            let n: BigInt = &one + &half * offset;
            let expected = f64::from_bits(1f64.to_bits() + ulps);
            assert_eq!(Fixed(n.clone()).to_f64(), expected);
            assert_eq!(Fixed(-n).to_f64(), -expected);
        }
        assert_eq!(Fixed(&one + &half + 1u8).to_f64(), 1. + f64::EPSILON);
        assert_eq!(Fixed(&one - &half / 2u8).to_f64(), 1.);
    }

    #[test]
    fn ordinary_arithmetic() {
        let a = Fixed::parse("-1.25").unwrap();
        let b = Fixed::parse("2.5e-1").unwrap();
        assert_eq!(a.add(&b).decimal(4), "-1.0000");
        assert!((a.mul(&b).to_f64() + 0.3125).abs() < 1e-14);
        assert!((Fixed::from_f64(-1e-180).to_f64() + 1e-180).abs() < 1e-194);
    }
}
