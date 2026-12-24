//! Reading numbers with a fraction or an exponent.
//!
//! All digits go through vectors at once. What is left then is a whole number
//! times a power of ten, and one or two multiplications find the binary number
//! that is nearest to it. This part is the algorithm of Eisel and Lemire, see
//! "Number Parsing at a Gigabyte per Second", <https://arxiv.org/abs/2101.11408>.

use std::hint::cold_path;
use std::ops::RangeInclusive;
use std::str::FromStr;

use fearless_simd::prelude::*;
use fearless_simd::u8x32;

use crate::read::powers::{LEAST, POWERS};
use crate::simd::{Simd, bits};

/// The two types of floating-point numbers.
pub(crate) trait Float: FromStr {
    /// How many bits of the mantissa are written down.
    const BITS: u32;
    /// The place of the bit for the sign.
    const SIGN: u32;
    /// What the lowest exponent stands for.
    const LOWEST: i32;
    /// Everything below these powers of ten is zero, and above it is too large.
    const POWERS: RangeInclusive<i32>;
    /// Only with these powers, a decimal number can be exactly in the middle
    /// between two binary ones.
    const TIES: RangeInclusive<i32>;
    /// The bits of infinity.
    const INFINITE: u64 = (u64::MAX >> (64 - Self::SIGN)) >> Self::BITS << Self::BITS;

    fn from_bits(bits: u64) -> Self;
    fn is_finite(&self) -> bool;
}

impl Float for f64 {
    const BITS: u32 = 52;
    const SIGN: u32 = 63;
    const LOWEST: i32 = -1023;
    const POWERS: RangeInclusive<i32> = -342..=308;
    const TIES: RangeInclusive<i32> = -4..=23;

    #[inline(always)]
    fn from_bits(bits: u64) -> f64 {
        f64::from_bits(bits)
    }
    fn is_finite(&self) -> bool {
        f64::is_finite(*self)
    }
}

impl Float for f32 {
    const BITS: u32 = 23;
    const SIGN: u32 = 31;
    const LOWEST: i32 = -127;
    const POWERS: RangeInclusive<i32> = -65..=38;
    const TIES: RangeInclusive<i32> = -17..=10;

    #[inline(always)]
    fn from_bits(bits: u64) -> f32 {
        f32::from_bits(bits as u32)
    }
    fn is_finite(&self) -> bool {
        f32::is_finite(*self)
    }
}

/// Why there is no number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Problem {
    /// This is something else.
    NotANumber,
    TooLarge,
}

/// The number `digits * 10^power`.
#[derive(Clone, Copy)]
struct Decimal {
    digits: u64,
    power: i32,
    negative: bool,
}

/// This much text up to the end of a number is looked at.
pub(crate) const WINDOW: usize = 33;

/// Reads a number. `window` is the text up to its end, if there is that much.
#[inline(always)]
pub(crate) fn parse<F: Float, S: Simd>(
    simd: S,
    text: &[u8],
    window: Option<&[u8; WINDOW]>,
) -> Result<F, Problem> {
    if let Some(window) = window
        && let Some(number) = usual(simd, window, text.len())
    {
        return nearest(number).ok_or(Problem::TooLarge);
    }
    parse_slowly(text)
}

/// Selects the last bytes of 32, up to all of them.
#[inline(always)]
pub(crate) fn last<S: Simd>(simd: S, count: usize) -> u8x32<S> {
    static LAST: [u8; 96] = {
        let mut last = [0xFF; 96];
        let mut i = 0;
        while i < 32 {
            last[i] = 0;
            i += 1;
        }
        last
    };
    u8x32::from_slice(simd, &LAST[count % 64..][..32])
}

/// Reads a number of `len` characters at the end of `window`. This is for those
/// with up to 19 digits and without an exponent, and `None` for all others.
#[inline(always)]
fn usual<S: Simd>(simd: S, window: &[u8; WINDOW], len: usize) -> Option<Decimal> {
    if len == 0 || len >= WINDOW {
        return None;
    }
    let negative = window[WINDOW - len] == b'-';
    let len = len - negative as usize;
    if len == 0 {
        return None;
    }
    let first = window[WINDOW - len];

    // How many digits come after the point? If there is none, this is 32.
    let text = u8x32::from_slice(simd, &window[1..]);
    let point = bits(text.simd_eq(b'.')).leading_zeros() as usize;
    let point = if point < len { point } else { 32 };
    let fraction = point % 32;
    let digits = len.wrapping_sub((point < 32) as usize);
    let whole = digits.wrapping_sub(fraction);
    let wrong = whole.wrapping_sub(1) >= 32 || point == 0 || (first == b'0' && whole > 1);

    // The digits before the point move on by one, so there is no gap any more.
    let moved = u8x32::from_slice(simd, &window[..32]);
    let joined = moved ^ ((moved ^ text) & last(simd, point));
    let values = (joined ^ u8x32::splat(simd, b'0')) & last(simd, digits);
    if wrong || values.simd_gt(9).any_true() {
        return None;
    }
    let [a, b, c, d] = eights(simd, values);
    if a != 0 || b > 1843 {
        // This could be too much for 64 bits.
        return None;
    }
    let digits = b * 10_000_000_000_000_000 + c * 100_000_000 + d;
    Some(Decimal { digits, power: -(fraction as i32), negative })
}

/// Turns 32 digits into four numbers with eight digits each.
#[inline(always)]
fn eights<S: Simd>(simd: S, digits: u8x32<S>) -> [u64; 4] {
    #[cfg(target_arch = "x86_64")]
    if let Some(level) = simd.level().as_avx2() {
        return apart(avx2::eights(level, digits.into()));
    }
    #[cfg(target_arch = "aarch64")]
    if let Some(level) = simd.level().as_neon() {
        return apart(neon::eights(level, digits.into()));
    }
    let _ = simd;
    let digits: [u8; 32] = digits.into();
    let (words, _) = digits.as_chunks::<8>();
    [0, 1, 2, 3].map(|i| eight(u64::from_le_bytes(words[i])))
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
#[inline(always)]
fn apart([one, two]: [u64; 2]) -> [u64; 4] {
    [one & 0xFFFF_FFFF, one >> 32, two & 0xFFFF_FFFF, two >> 32]
}

/// The number that eight digits stand for, the first one in the lowest byte.
#[inline(always)]
pub(crate) fn eight(digits: u64) -> u64 {
    let twos = digits.wrapping_mul(10).wrapping_add(digits >> 8);
    const PAIRS: u64 = 0x0000_00FF_0000_00FF;
    let high = (twos & PAIRS).wrapping_mul(0x000F_4240_0000_0064);
    let low = (twos >> 16 & PAIRS).wrapping_mul(0x0000_2710_0000_0001);
    high.wrapping_add(low) >> 32
}

#[cfg(target_arch = "x86_64")]
mod avx2 {
    use core::arch::x86_64::*;

    fearless_simd::kernel!(
        /// Two numbers with eight digits in each half, the first one below.
        #[inline(always)]
        pub(super) fn eights(token: Avx2, digits: __m256i) -> [u64; 2] {
            let _ = token;
            let twos = _mm256_maddubs_epi16(digits, _mm256_set1_epi16(1 << 8 | 10));
            let fours = _mm256_madd_epi16(twos, _mm256_set1_epi32(1 << 16 | 100));
            let fours = _mm256_packus_epi32(fours, fours);
            let eights = _mm256_madd_epi16(fours, _mm256_set1_epi32(1 << 16 | 10_000));
            let halves = [_mm256_castsi256_si128(eights), _mm256_extracti128_si256::<1>(eights)];
            halves.map(
                #[inline(always)]
                |half| _mm_cvtsi128_si64(half) as u64,
            )
        }
    );
}

#[cfg(target_arch = "aarch64")]
pub(super) mod neon {
    use core::arch::aarch64::*;

    fearless_simd::kernel!(
        /// Turns two times 16 digits into four numbers with eight digits each.
        #[inline(always)]
        pub(in crate::read) fn tens(token: Neon, one: uint8x16_t, two: uint8x16_t) -> uint32x4_t {
            let _ = token;
            let weights = vreinterpretq_u8_u16(vdupq_n_u16(1 << 8 | 10));
            let twos = vpaddq_u8(vmulq_u8(one, weights), vmulq_u8(two, weights));
            // The first one of each pair is in the lower half, and it is worth more.
            let twos = vreinterpretq_u16_u8(twos);
            let first = vandq_u16(twos, vdupq_n_u16(0xFF));
            let fours = vmlaq_n_u16(vshrq_n_u16::<8>(twos), first, 100);
            let fours = vreinterpretq_u32_u16(fours);
            let first = vandq_u32(fours, vdupq_n_u32(0xFFFF));
            vmlaq_n_u32(vshrq_n_u32::<16>(fours), first, 10_000)
        }
    );

    fearless_simd::kernel!(
        /// Two numbers with eight digits in each half, the first one below.
        #[inline(always)]
        pub(super) fn eights(token: Neon, digits: uint8x16x2_t) -> [u64; 2] {
            let eights = vreinterpretq_u64_u32(tens(token, digits.0, digits.1));
            [vgetq_lane_u64::<0>(eights), vgetq_lane_u64::<1>(eights)]
        }
    );
}

/// Finds the binary number that is nearest to a decimal one. If two are, this is
/// the even one. Returns `None` if it is too large.
#[inline(always)]
fn nearest<F: Float>(number: Decimal) -> Option<F> {
    let sign = (number.negative as u64) << F::SIGN;
    if number.digits == 0 || number.power < *F::POWERS.start() {
        return Some(F::from_bits(sign));
    }
    if number.power > *F::POWERS.end() {
        return None;
    }
    let zeros = number.digits.leading_zeros();
    let digits = number.digits << zeros;
    let [five, more] = POWERS[(number.power - LEAST) as usize];
    let product = digits as u128 * five as u128;
    let (mut high, mut low) = ((product >> 64) as u64, product as u64);
    // Rounding needs three bits more than there will be. If all the others are
    // ones, what was left out so far could still make a difference.
    let others = u64::MAX >> (F::BITS + 3);
    if high & others == others {
        cold_path();
        let rest = (digits as u128 * more as u128) >> 64;
        let (sum, carry) = low.overflowing_add(rest as u64);
        (high, low) = (high + carry as u64, sum);
    }
    let top = (high >> 63) as u32;
    let shift = top + 64 - F::BITS - 3;
    let mut mantissa = high >> shift;
    // This is how many bits 10^power has, without using logarithms.
    let size = (number.power * 217_706) >> 16;
    let exponent = size + 63 + top as i32 - zeros as i32 - F::LOWEST;
    if exponent <= 0 {
        // So close to zero that there are fewer bits.
        cold_path();
        let lost = 1 - exponent;
        if lost >= 64 {
            return Some(F::from_bits(sign));
        }
        mantissa >>= lost;
        mantissa = (mantissa + (mantissa & 1)) >> 1;
        return Some(F::from_bits(mantissa | sign));
    }
    if low <= 1 && F::TIES.contains(&number.power) && mantissa & 3 == 1 && mantissa << shift == high
    {
        // Right in the middle, so this goes down to the even one.
        mantissa &= !1;
    }
    mantissa = (mantissa + (mantissa & 1)) >> 1;
    // The highest bit of the mantissa is always set and adds one to the exponent.
    // If rounding made it one bit longer, it adds two, which is right as well.
    let bits = mantissa + ((exponent as u64 - 1) << F::BITS);
    (bits < F::INFINITE).then(|| F::from_bits(bits | sign))
}

/// Reads any number, one character after the other.
#[inline(never)]
fn parse_slowly<F: Float>(text: &[u8]) -> Result<F, Problem> {
    let count = |text: &[u8]| text.iter().take_while(|b| b.is_ascii_digit()).count();
    let (negative, rest) = match text {
        [b'-', rest @ ..] => (true, rest),
        _ => (false, text),
    };
    let (whole, rest) = rest.split_at(count(rest));
    if whole.is_empty() || (whole.len() > 1 && whole[0] == b'0') {
        return Err(Problem::NotANumber);
    }
    let (fraction, rest) = match rest {
        [b'.', rest @ ..] => rest.split_at(count(rest)),
        _ => (&rest[..0], rest),
    };
    if fraction.is_empty() && text.contains(&b'.') {
        return Err(Problem::NotANumber);
    }
    let mut power = -(fraction.len() as i64);
    if let [b'e' | b'E', rest @ ..] = rest {
        let (minus, digits) = match rest {
            [b'-', digits @ ..] => (true, digits),
            [b'+', digits @ ..] => (false, digits),
            _ => (false, rest),
        };
        if digits.is_empty() || count(digits) < digits.len() {
            return Err(Problem::NotANumber);
        }
        let add = |n: i64, d: &u8| n.saturating_mul(10).saturating_add((d - b'0') as i64);
        let exponent = digits.iter().fold(0, add);
        power = power.saturating_add(if minus { -exponent } else { exponent });
    } else if !rest.is_empty() {
        return Err(Problem::NotANumber);
    }

    let add = |n: u64, d: &u8| n.checked_mul(10)?.checked_add((d - b'0') as u64);
    if let Some(digits) = whole.iter().chain(fraction).try_fold(0, add) {
        // Everything beyond these is the same.
        let power = power.clamp(-1000, 1000) as i32;
        return nearest(Decimal { digits, power, negative }).ok_or(Problem::TooLarge);
    }
    // Too many digits. The standard library can handle that.
    let number = str::from_utf8(text).ok().and_then(|text| text.parse::<F>().ok());
    let number = number.ok_or(Problem::NotANumber)?;
    if number.is_finite() { Ok(number) } else { Err(Problem::TooLarge) }
}

#[cfg(test)]
mod tests {
    use std::fmt::Debug;

    use fearless_simd::Level;

    use super::*;
    use crate::simd::with_simd;

    /// Reads a number that has something else before it, and that is the first.
    fn read<F: Float + PartialEq + Debug>(level: Level, number: &str) -> Result<F, Problem> {
        let before = format!("{}{number}", "0.123456,-7.25,".repeat(3));
        let window = before.as_bytes().last_chunk();
        let text = number.as_bytes();
        let result = with_simd!(level, simd => parse(simd, text, window));
        assert_eq!(result, with_simd!(level, simd => parse(simd, text, None)), "{number}");
        result
    }

    /// Compares with the standard library.
    fn check(number: &str) {
        for level in [Level::new(), Level::baseline()] {
            let want: f64 = number.parse().unwrap();
            let want = if want.is_infinite() { Err(Problem::TooLarge) } else { Ok(want) };
            let got = read::<f64>(level, number);
            assert_eq!(got, want, "{number}");
            assert_eq!(
                got.is_ok_and(|n| n.is_sign_negative()),
                number.starts_with('-') && got.is_ok()
            );
            let want: f32 = number.parse().unwrap();
            let want = if want.is_infinite() { Err(Problem::TooLarge) } else { Ok(want) };
            assert_eq!(read::<f32>(level, number), want, "{number}");
        }
    }

    struct Dice(u64);

    impl Dice {
        fn next(&mut self) -> u64 {
            // The numbers of "splitmix64".
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let n = (self.0 ^ self.0 >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            let n = (n ^ n >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
            n ^ n >> 31
        }

        fn below(&mut self, end: u64) -> u64 {
            self.next() % end
        }
    }

    #[test]
    fn random_numbers_are_read_right() {
        let mut dice = Dice(1);
        for _ in 0..200_000 {
            // Any bits, which are mostly very large or very small numbers, and
            // some of a more usual size.
            let any = f64::from_bits(dice.next());
            if any.is_finite() {
                check(&format!("{any:e}"));
            }
            let sign = if dice.below(2) == 0 { "" } else { "-" };
            let number = dice.next() >> dice.below(64);
            check(&format!("{sign}{number}"));
            check(&format!("{sign}{}", number as f64 / 1e9));
            check(&format!("{sign}{}", number as f32 / 1e3));
            let digits = dice.below(25) as usize;
            check(&format!("{sign}{}.{:0digits$}", number >> 40, dice.next() >> dice.below(64)));
            check(&format!("{sign}{number}e{}", dice.below(700) as i64 - 350));
        }
    }

    #[test]
    fn numbers_in_the_middle_are_even() {
        let mut dice = Dice(2);
        for i in 0..100_000 {
            // Two neighbours and the number right between them, which needs one
            // bit more than there is room for.
            let low = 1 << 52 | dice.below(1 << 52);
            for number in [2 * low + 1, (2 * low + 1) << (i % 10)] {
                check(&number.to_string());
                check(&format!("{number}.0"));
                check(&format!("{number}.0000000000000000000000000001"));
                check(&format!("{number}e{}", i % 30));
                check(&format!("{}", (number >> 1) as f64 / 4096.0));
            }
            let low = 1 << 23 | dice.below(1 << 23);
            check(&(2 * low + 1).to_string());
            check(&format!("{}", (2 * low + 1) as f64 / 1024.0));
        }
    }

    #[test]
    fn edges_are_right() {
        for number in [
            "0",
            "-0",
            "0.0",
            "-0.0",
            "0e5",
            "0e-400",
            "0e999999999999999999999",
            "1",
            "-1",
            "0.1",
            "1e23",
            "8.5",
            "2.2250738585072014e-308",
            "2.2250738585072011e-308",
            "5e-324",
            "2e-324",
            "2.4703282292062327e-324",
            "2.4703282292062328e-324",
            "1.7976931348623157e308",
            "1.7976931348623158e308",
            "1.7976931348623159e308",
            "1e308",
            "1e309",
            "-1e309",
            "1e-999",
            "1e999999999999999999999",
            "1e-999999999999999999999",
            "3.4028235e38",
            "3.4028236e38",
            "1.1754944e-38",
            "1e-45",
            "0.7e-45",
            "18446744073709551615",
            "18446744073709551616",
            "1843.9999999999999999",
            "18439999999999999999",
            "18440000000000000000",
            "9007199254740993",
            "9007199254740992.999",
            "123456789012345678901234567890",
            "0.000000000000000000000000000001",
            "0.00000000000000000000000000000000001",
            "7.2057594037927933e16",
            "1E5",
            "1e+5",
            "1.5E-5",
            "9999999999999999999",
            "99999999999999999999999999999999",
            "0.9999999999999999999999999999999",
        ] {
            check(number);
        }
        for power in -400..400 {
            for digits in ["1", "9", "123456789", "1.7976931348623157", "4.9406564584124654"] {
                check(&format!("{digits}e{power}"));
            }
        }
    }

    #[test]
    fn other_text_is_refused() {
        for text in [
            "",
            "-",
            "+",
            "+1",
            "--1",
            "01",
            "-01",
            "00",
            "00.5",
            "1.",
            "-1.",
            ".5",
            "-.5",
            ".",
            "1..2",
            "1.2.3",
            "1e",
            "1e+",
            "1e-",
            "1ee5",
            "1e5.5",
            "1.e5",
            "e5",
            "0x10",
            "1_000",
            "NaN",
            "Infinity",
            "inf",
            "1 2",
            " 1",
            "1a",
            "a1",
            "1/2",
            "1:2",
            "½",
            "1-2",
            "1.-2",
            "\"1\"",
            "null",
            "true",
            "0123456789012345678901234567890123456789",
            "1.2345678901234567890123456789012345x",
        ] {
            for level in [Level::new(), Level::baseline()] {
                assert_eq!(read::<f64>(level, text), Err(Problem::NotANumber), "{text}");
            }
        }
    }
}
