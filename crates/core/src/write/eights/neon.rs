//! Eight numbers at a time, for processors with NEON, which are all from ARM with 64 bits.
//!
//! Its vectors have 16 bytes, so there are two of them for each one with 32. The numbers are in
//! the same order as with AVX2, because that takes no more instructions here either.

use core::arch::aarch64::*;

use crate::write::eights::{FIRST_SMALL, LOG, Range, SHAPE, WHOLE};

/// Eight numbers with 32 bits each.
pub(super) type Words = uint32x4x2_t;
/// Four numbers with 64 bits each, whole ones or others.
pub(super) type Longs = uint64x2x2_t;
pub(super) type Doubles = float64x2x2_t;

fearless_simd::kernel!(
    #[inline(always)]
    pub(super) fn shuffle(token: Neon, digits: uint8x16_t, order: uint8x16_t) -> uint8x16_t {
        let _ = token;
        vqtbl1q_u8(digits, order)
    }
);

fearless_simd::kernel!(
    #[inline(always)]
    pub(super) fn shuffle_wide(
        token: Neon,
        digits: uint8x16x2_t,
        order: uint8x16x2_t,
    ) -> uint8x16x2_t {
        let _ = token;
        uint8x16x2_t(vqtbl1q_u8(digits.0, order.0), vqtbl1q_u8(digits.1, order.1))
    }
);

fearless_simd::kernel!(
    /// How many of the digits are zero before the first other one. If all are, this is more than
    /// 15.
    #[inline(always)]
    pub(super) fn zeros(token: Neon, digits: uint8x16_t) -> usize {
        let _ = token;
        // There are four bits left for each of them after this.
        let others = vreinterpretq_u16_u8(vtstq_u8(digits, digits));
        let others = vreinterpret_u64_u8(vshrn_n_u16::<4>(others));
        vget_lane_u64::<0>(others).trailing_zeros() as usize / 4
    }
);

fearless_simd::kernel!(
    /// Returns how large the numbers are, all their bits, the exponents, and which ones are
    /// zero.
    #[inline(always)]
    pub(super) fn f32_parts(
        token: Neon,
        numbers: float32x4x2_t,
    ) -> (float32x4x2_t, uint32x4x2_t, uint32x4x2_t, uint32x4x2_t) {
        let _ = token;
        let size = float32x4x2_t(vabsq_f32(numbers.0), vabsq_f32(numbers.1));
        let (a, b) = (vreinterpretq_u64_f32(numbers.0), vreinterpretq_u64_f32(numbers.1));
        let bits = uint32x4x2_t(
            vreinterpretq_u32_u64(vzip1q_u64(a, b)),
            vreinterpretq_u32_u64(vzip2q_u64(a, b)),
        );
        let without_sign = [vaddq_u32(bits.0, bits.0), vaddq_u32(bits.1, bits.1)];
        let [a, b] = without_sign;
        (
            size,
            bits,
            uint32x4x2_t(vshrq_n_u32::<24>(a), vshrq_n_u32::<24>(b)),
            uint32x4x2_t(vceqzq_u32(a), vceqzq_u32(b)),
        )
    }
);

fearless_simd::kernel!(
    /// The same for `f64`, but only with the upper half of the bits.
    #[inline(always)]
    pub(super) fn f64_parts(
        token: Neon,
        a: float64x2x2_t,
        b: float64x2x2_t,
    ) -> ([float64x2x2_t; 2], uint32x4x2_t, uint32x4x2_t, uint32x4x2_t) {
        let _ = token;
        let size = [a, b].map(
            #[inline(always)]
            |numbers| float64x2x2_t(vabsq_f64(numbers.0), vabsq_f64(numbers.1)),
        );
        let [(upper_a, exponents_a, is_zero_a), (upper_b, exponents_b, is_zero_b)] =
            [(a.0, b.0), (a.1, b.1)].map(
                #[inline(always)]
                |(a, b)| {
                    let (a, b) = (vreinterpretq_u32_f64(a), vreinterpretq_u32_f64(b));
                    let (lower, upper) = (vuzp1q_u32(a, b), vuzp2q_u32(a, b));
                    let without_sign = vaddq_u32(upper, upper);
                    let is_zero = vceqzq_u32(vorrq_u32(without_sign, lower));
                    (upper, vshrq_n_u32::<21>(without_sign), is_zero)
                },
            );
        (
            size,
            uint32x4x2_t(upper_a, upper_b),
            uint32x4x2_t(exponents_a, exponents_b),
            uint32x4x2_t(is_zero_a, is_zero_b),
        )
    }
);

pub(super) struct Look {
    /// One bit for each number that is very large or very small.
    pub(super) unusual: u32,
    /// How far the exponents are from the first one, multiplied by 16.
    pub(super) scale: Words,
    /// How many bits there are after the point. For zero, this is -1.
    pub(super) bits: Words,
    /// How many places that makes in the text.
    pub(super) places: Words,
    pub(super) shape: Words,
}

fearless_simd::kernel!(
    #[inline(always)]
    pub(super) fn look(
        token: Neon,
        tops: uint32x4x2_t,
        exponents: uint32x4x2_t,
        is_zero: uint32x4x2_t,
        range: Range,
    ) -> Look {
        let _ = token;
        let end = vdupq_n_u32(range.last as u32 + 1);
        let halves = [(tops.0, exponents.0, is_zero.0), (tops.1, exponents.1, is_zero.1)];
        let [a, b] = halves.map(
            #[inline(always)]
            |(tops, exponents, is_zero)| {
                let scale = vsubq_u32(exponents, vdupq_n_u32(range.first as u32));
                // Without a sign, this is very large if the exponent is too small.
                let scale = vminq_u32(scale, end);
                let unusual = vbicq_u32(vceqq_u32(scale, end), is_zero);
                let bits = vsubq_u32(vdupq_n_u32(range.last as u32), scale);
                // This doubles the product and returns its upper half.
                let places = vqdmulhq_n_s16(vreinterpretq_s16_u32(bits), (LOG / 2) as i16);
                let places = vreinterpretq_u32_s16(places);
                let shape = vmulq_n_u32(places, range.shapes as u32);
                let is_negative = vshrq_n_u32::<31>(tops);
                let shape = vmlaq_n_u32(shape, is_negative, range.shapes as u32 / 2);
                (unusual, vshlq_n_u32::<4>(scale), bits, places, shape)
            },
        );
        // 1, 2, 4 and 8 for the first four numbers, and then up to 128.
        let bit = vcombine_u64(vcreate_u64(2 << 32 | 1), vcreate_u64(8 << 32 | 4));
        let bit = vreinterpretq_u32_u64(bit);
        let unusual = vandq_u32(b.0, vshlq_n_u32::<4>(bit));
        let unusual = vorrq_u32(vandq_u32(a.0, bit), unusual);
        Look {
            unusual: vaddvq_u32(unusual),
            scale: uint32x4x2_t(a.1, b.1),
            bits: uint32x4x2_t(a.2, b.2),
            places: uint32x4x2_t(a.3, b.3),
            shape: uint32x4x2_t(a.4, b.4),
        }
    }
);

fearless_simd::kernel!(
    /// Returns the powers of ten for eight numbers, and then half of how far it is from one
    /// number to the next one, multiplied by that as well.
    #[inline(always)]
    pub(super) fn f32_powers(
        token: Neon,
        exponents: uint32x4x2_t,
        bits: uint32x4x2_t,
        places: uint32x4x2_t,
        tables: [uint32x4x2_t; 3],
    ) -> [float64x2x2_t; 4] {
        let _ = token;
        let tables = tables.map(
            #[inline(always)]
            |table| uint8x16x2_t(vreinterpretq_u8_u32(table.0), vreinterpretq_u8_u32(table.1)),
        );
        let halves = [(exponents.0, bits.0, places.0), (exponents.1, bits.1, places.1)];
        let [a, b] = halves.map(
            #[inline(always)]
            |(exponents, bits, places)| {
                let is_large = vcltq_u32(exponents, vdupq_n_u32(FIRST_SMALL as u32));
                // The places of the four bytes of each number. Only the last three bits matter.
                let places = vandq_u32(places, vdupq_n_u32(7));
                let bytes = vmlaq_n_u32(vdupq_n_u32(0x0302_0100), places, 0x0404_0404);
                let [upper, other, lower] = tables.map(
                    #[inline(always)]
                    |table| vreinterpretq_u32_u8(vqtbl2q_u8(table, vreinterpretq_u8_u32(bytes))),
                );
                let upper = veorq_u32(upper, vandq_u32(other, is_large));
                let lower = vandq_u32(lower, is_large);
                // The exponent starts at this bit.
                let half = vsubq_u32(upper, vshlq_n_u32::<20>(bits));
                let half = vsubq_u32(half, vdupq_n_u32(1 << 20));
                [
                    vreinterpretq_f64_u32(vzip1q_u32(lower, upper)),
                    vreinterpretq_f64_u32(vzip2q_u32(lower, upper)),
                    vreinterpretq_f64_u32(vzip1q_u32(lower, half)),
                    vreinterpretq_f64_u32(vzip2q_u32(lower, half)),
                ]
            },
        );
        [
            float64x2x2_t(a[0], b[0]),
            float64x2x2_t(a[1], b[1]),
            float64x2x2_t(a[2], b[2]),
            float64x2x2_t(a[3], b[3]),
        ]
    }
);

fearless_simd::kernel!(
    /// Takes the first ones of each pair, and then the second ones.
    #[inline(always)]
    pub(super) fn turn(token: Neon, a: float64x2x2_t, b: float64x2x2_t) -> [float64x2x2_t; 2] {
        let _ = token;
        [
            float64x2x2_t(vzip1q_f64(a.0, b.0), vzip1q_f64(a.1, b.1)),
            float64x2x2_t(vzip2q_f64(a.0, b.0), vzip2q_f64(a.1, b.1)),
        ]
    }
);

fearless_simd::kernel!(
    #[inline(always)]
    pub(super) fn turn_whole(token: Neon, a: uint64x2x2_t, b: uint64x2x2_t) -> [uint64x2x2_t; 2] {
        let _ = token;
        [
            uint64x2x2_t(vzip1q_u64(a.0, b.0), vzip1q_u64(a.1, b.1)),
            uint64x2x2_t(vzip2q_u64(a.0, b.0), vzip2q_u64(a.1, b.1)),
        ]
    }
);

fearless_simd::kernel!(
    /// Finds the digits of four numbers. The lower half of each result is a whole number.
    #[inline(always)]
    pub(super) fn f32_round(
        token: Neon,
        size: float32x4_t,
        power: float64x2x2_t,
        half: float64x2x2_t,
    ) -> float64x2x2_t {
        let _ = token;
        let whole = vdupq_n_f64(WHOLE);
        let a = (vcvt_f64_f32(vget_low_f32(size)), power.0, half.0);
        let b = (vcvt_high_f64_f32(size), power.1, half.1);
        let [a, b] = [a, b].map(
            #[inline(always)]
            |(size, power, half)| {
                let nearest = vsubq_f64(vfmaq_f64(whole, size, power), whole);
                shorten(token, nearest, vfmsq_f64(nearest, size, power), half)
            },
        );
        float64x2x2_t(a, b)
    }
);

fearless_simd::kernel!(
    /// Adds one more digit, which is 0 for numbers that are near enough to a whole number.
    /// Nothing gets rounded before the last step. `rest` is how much `nearest` is too large.
    #[inline(always)]
    fn shorten(
        token: Neon,
        nearest: float64x2_t,
        rest: float64x2_t,
        half: float64x2_t,
    ) -> float64x2_t {
        let _ = token;
        let ten = vdupq_n_f64(10.0);
        // This compares without the signs.
        let is_far = vcagtq_f64(rest, half);
        let rest = vreinterpretq_f64_u64(vandq_u64(vreinterpretq_u64_f64(rest), is_far));
        vfmsq_f64(vfmaq_f64(vdupq_n_f64(WHOLE), nearest, ten), rest, ten)
    }
);

fearless_simd::kernel!(
    /// Returns the last eight digits of eight numbers and their shapes.
    #[inline(always)]
    pub(super) fn f32_shapes(
        token: Neon,
        a: float64x2x2_t,
        b: float64x2x2_t,
        shape: uint32x4x2_t,
    ) -> (uint32x4x2_t, uint32x4x2_t) {
        let _ = token;
        let [a, b] = [(a.0, b.0, shape.0), (a.1, b.1, shape.1)].map(
            #[inline(always)]
            |(a, b, shape)| {
                let all = vuzp1q_u32(vreinterpretq_u32_f64(a), vreinterpretq_u32_f64(b));
                let has_nine = vcgtq_u32(all, vdupq_n_u32(99_999_999));
                let has_eight = vcgtq_u32(all, vdupq_n_u32(9_999_999));
                let first = vandq_u32(has_nine, vdupq_n_u32(100_000_000));
                // True is -1.
                let shape = vsubq_u32(vsubq_u32(shape, has_nine), has_eight);
                (vsubq_u32(all, first), vshlq_n_u32::<{ SHAPE.ilog2() as i32 }>(shape))
            },
        );
        (uint32x4x2_t(a.0, b.0), uint32x4x2_t(a.1, b.1))
    }
);

fearless_simd::kernel!(
    /// Makes 64 bits of each 32 bits.
    #[inline(always)]
    pub(super) fn even_and_odd(token: Neon, numbers: uint32x4x2_t) -> [uint64x2x2_t; 2] {
        let _ = token;
        let (a, b) = (vreinterpretq_u64_u32(numbers.0), vreinterpretq_u64_u32(numbers.1));
        let lower = vdupq_n_u64(0xFFFF_FFFF);
        [
            uint64x2x2_t(vandq_u64(a, lower), vandq_u64(b, lower)),
            uint64x2x2_t(vshrq_n_u64::<32>(a), vshrq_n_u64::<32>(b)),
        ]
    }
);

fearless_simd::kernel!(
    /// Returns eight digits as characters and then all others that can be in a text.
    #[inline(always)]
    pub(super) fn f32_text(token: Neon, digits: uint64x2x2_t) -> [uint64x2x2_t; 2] {
        let _ = token;
        let zeros = vdupq_n_u64(u64::from_le_bytes([b'0'; 8]));
        let others = vdupq_n_u64(u64::from_le_bytes(*b".10,-\0\0\0"));
        let (a, b) = (vorrq_u64(digits.0, zeros), vorrq_u64(digits.1, zeros));
        [
            uint64x2x2_t(vzip1q_u64(a, others), vzip1q_u64(b, others)),
            uint64x2x2_t(vzip2q_u64(a, others), vzip2q_u64(b, others)),
        ]
    }
);

fearless_simd::kernel!(
    /// Finds the nearest whole numbers after multiplying with a power of ten, and how much they
    /// are too large. The first number has all but the last seven digits. The second one has
    /// these, but it can be negative.
    #[inline(always)]
    pub(super) fn f64_round(
        token: Neon,
        size: float64x2x2_t,
        power: float64x2x2_t,
    ) -> [float64x2x2_t; 3] {
        let _ = token;
        let whole = vdupq_n_f64(WHOLE);
        let [a, b] = [(size.0, power.0), (size.1, power.1)].map(
            #[inline(always)]
            |(size, power)| {
                let front = vfmaq_f64(whole, vmulq_f64(size, power), vdupq_n_f64(1e-7));
                let front = vsubq_f64(front, whole);
                // This is a whole number that is not too large, so nothing is lost. Neither is
                // in the two steps after the next one.
                let less = vfmsq_f64(whole, front, vdupq_n_f64(1e7));
                let back = vfmaq_f64(less, size, power);
                let nearest = vsubq_f64(back, less);
                [front, vsubq_f64(back, whole), vfmsq_f64(nearest, size, power)]
            },
        );
        [float64x2x2_t(a[0], b[0]), float64x2x2_t(a[1], b[1]), float64x2x2_t(a[2], b[2])]
    }
);

fearless_simd::kernel!(
    /// Adds one more digit. Returns the first nine digits and the last eight.
    #[inline(always)]
    pub(super) fn f64_split(
        token: Neon,
        front: float64x2x2_t,
        back: float64x2x2_t,
        rest: float64x2x2_t,
        half: float64x2x2_t,
    ) -> [float64x2x2_t; 2] {
        let halves = [(front.0, back.0, rest.0, half.0), (front.1, back.1, rest.1, half.1)];
        let [a, b] = halves.map(
            #[inline(always)]
            |(front, back, rest, half)| {
                let back = shorten(token, back, rest, half);
                let is_negative = vcltq_f64(back, vdupq_n_f64(WHOLE));
                let [one, all] = [1.0, 1e8].map(
                    #[inline(always)]
                    |number| {
                        let number = vreinterpretq_u64_f64(vdupq_n_f64(number));
                        vreinterpretq_f64_u64(vandq_u64(number, is_negative))
                    },
                );
                (vsubq_f64(front, one), vaddq_f64(back, all))
            },
        );
        [float64x2x2_t(a.0, b.0), float64x2x2_t(a.1, b.1)]
    }
);

fearless_simd::kernel!(
    /// Takes the first one of nine digits away. Returns the others, a number whose lowest
    /// byte is the first digit as a character, and whether it is more than zero.
    #[inline(always)]
    pub(super) fn f64_first(
        token: Neon,
        front: float64x2x2_t,
    ) -> (float64x2x2_t, uint64x2x2_t, uint64x2x2_t) {
        let _ = token;
        let zero = vdupq_n_f64(WHOLE + b'0' as f64);
        let [a, b] = [front.0, front.1].map(
            #[inline(always)]
            |front| {
                // This is never in the middle between two whole numbers.
                let first = vsubq_f64(front, vdupq_n_f64(49_999_999.5));
                let first = vfmaq_f64(zero, first, vdupq_n_f64(1e-8));
                let digit = vsubq_f64(first, zero);
                let front = vaddq_f64(front, vdupq_n_f64(WHOLE));
                let front = vfmsq_f64(front, digit, vdupq_n_f64(1e8));
                (front, vreinterpretq_u64_f64(first), vcgtzq_f64(digit))
            },
        );
        (float64x2x2_t(a.0, b.0), uint64x2x2_t(a.1, b.1), uint64x2x2_t(a.2, b.2))
    }
);

fearless_simd::kernel!(
    #[inline(always)]
    pub(super) fn f64_shapes(
        token: Neon,
        a: uint64x2x2_t,
        b: uint64x2x2_t,
        shape: uint32x4x2_t,
    ) -> uint32x4x2_t {
        let _ = token;
        let [a, b] = [(a.0, b.0, shape.0), (a.1, b.1, shape.1)].map(
            #[inline(always)]
            |(a, b, shape)| {
                // True is -1.
                let is_there = vuzp1q_u32(vreinterpretq_u32_u64(a), vreinterpretq_u32_u64(b));
                vshlq_n_u32::<{ SHAPE.ilog2() as i32 }>(vsubq_u32(shape, is_there))
            },
        );
        uint32x4x2_t(a, b)
    }
);

fearless_simd::kernel!(
    /// Takes `WHOLE` away again.
    #[inline(always)]
    pub(super) fn whole(token: Neon, numbers: float64x2x2_t) -> uint64x2x2_t {
        let _ = token;
        let whole = vdupq_n_u64(WHOLE.to_bits());
        uint64x2x2_t(
            veorq_u64(vreinterpretq_u64_f64(numbers.0), whole),
            veorq_u64(vreinterpretq_u64_f64(numbers.1), whole),
        )
    }
);

fearless_simd::kernel!(
    /// Splits four numbers below 10^8 into two with four digits. The last ones come first.
    #[inline(always)]
    pub(super) fn two_halves(token: Neon, n: uint64x2x2_t) -> uint64x2x2_t {
        let _ = token;
        let [a, b] = [n.0, n.1].map(
            #[inline(always)]
            |n| {
                let n = vreinterpretq_u32_u64(n);
                // The same as n / 10,000. This doubles the product and returns its upper half.
                let first = vqdmulhq_n_s32(vreinterpretq_s32_u32(n), 109_951_163 << 4);
                let first = vshrq_n_u32::<13>(vreinterpretq_u32_s32(first));
                let last = vmlsq_n_u32(n, first, 10_000);
                vreinterpretq_u64_u32(vtrn1q_u32(last, first))
            },
        );
        uint64x2x2_t(a, b)
    }
);

fearless_simd::kernel!(
    /// The digits of numbers with up to four of them, the last one in the lowest byte.
    #[inline(always)]
    pub(super) fn eight_digits(token: Neon, fours: uint64x2x2_t) -> uint64x2x2_t {
        let _ = token;
        let [a, b] = [fours.0, fours.1].map(
            #[inline(always)]
            |fours| {
                // The same as in `two_halves` with smaller numbers.
                let fours = vreinterpretq_u16_u64(fours);
                let first = vqdmulhq_n_s16(vreinterpretq_s16_u16(fours), 5243 << 2);
                let first = vshrq_n_u16::<6>(vreinterpretq_u16_s16(first));
                let twos = vtrn1q_u16(vmlsq_n_u16(fours, first, 100), first);
                let first = vqdmulhq_n_s16(vreinterpretq_s16_u16(twos), 6554 / 2);
                let digits = vmlaq_n_u16(twos, vreinterpretq_u16_s16(first), (1 << 8) - 10);
                vreinterpretq_u64_u16(digits)
            },
        );
        uint64x2x2_t(a, b)
    }
);
