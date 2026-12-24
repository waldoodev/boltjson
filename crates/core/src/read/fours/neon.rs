//! Four numbers at a time, for processors with NEON, which are all from ARM with 64 bits.
//!
//! Its vectors have 16 bytes, so there are two of them for each one with 32.

use core::arch::aarch64::*;

use fearless_simd::aarch64::Neon;
use fearless_simd::prelude::*;
use fearless_simd::{f64x4, i32x4, u8x32, u32x4};

use crate::read::floats::neon::tens as two_tens;

/// Eight numbers with 32 bits each.
pub(super) type Eights = uint32x4x2_t;
pub(super) type Doubles = float64x2x2_t;
/// For each number, all bits are set if it is negative.
pub(super) type Signs = uint32x4_t;

fearless_simd::kernel!(
    /// Tells for four texts with 16 characters how many of these come after the last point, or 16
    /// or more if there is none. The first pair has the first and the third text. There has to be
    /// something after the point.
    #[inline(always)]
    pub(super) fn after_points(
        token: Neon,
        ac: u8x32<Neon>,
        bd: u8x32<Neon>,
    ) -> Option<[usize; 4]> {
        let _ = token;
        let (ac, bd): (uint8x16x2_t, uint8x16x2_t) = (ac.into(), bd.into());
        let places = [ac.0, bd.0, ac.1, bd.1].map(
            #[inline(always)]
            |text| {
                // This leaves four bits for each character.
                let points = vreinterpretq_u16_u8(vceqq_u8(text, vdupq_n_u8(b'.')));
                let points = vreinterpret_u64_u8(vshrn_n_u16::<4>(points));
                vget_lane_u64::<0>(points).leading_zeros() as usize / 4
            },
        );
        (!places.contains(&0)).then_some(places)
    }
);

fearless_simd::kernel!(
    /// Whether there is nothing above 9.
    #[inline(always)]
    pub(super) fn all_digits(token: Neon, digits: u8x32<Neon>) -> bool {
        let _ = token;
        let digits: uint8x16x2_t = digits.into();
        vmaxvq_u8(vmaxq_u8(digits.0, digits.1)) <= 9
    }
);

fearless_simd::kernel!(
    #[inline(always)]
    pub(super) fn is_zero(token: Neon, bits: uint8x16x2_t) -> bool {
        let _ = token;
        vmaxvq_u32(vreinterpretq_u32_u8(vorrq_u8(bits.0, bits.1))) == 0
    }
);

fearless_simd::kernel!(
    #[inline(always)]
    pub(super) fn pack(token: Neon, numbers: [f64; 4]) -> float64x2x2_t {
        f64x4::load_array(token, numbers).into()
    }
);

fearless_simd::kernel!(
    /// Looks at the first characters of four numbers, and sets all bits for those with a
    /// minus. After that, there has to be a digit, and if it is a zero, no other one may
    /// come after it.
    #[inline(always)]
    pub(super) fn signs(token: Neon, heads: [i32; 4]) -> Option<uint32x4_t> {
        let heads = vreinterpretq_u32_s32(i32x4::load_array(token, heads).into());
        let first = vandq_u32(heads, vdupq_n_u32(0xFF));
        let signs = vceqq_u32(first, vdupq_n_u32(b'-' as u32));
        // To the left by less than nothing is to the right.
        let shift = vandq_s32(vreinterpretq_s32_u32(signs), vdupq_n_s32(-8));
        let fronts = veorq_u32(vshlq_u32(heads, shift), vdupq_n_u32(0x3030));
        let first = vandq_u32(fronts, vdupq_n_u32(0xFF));
        let is_other = vcgtq_u32(first, vdupq_n_u32(9));
        let is_long = vceqzq_u32(vandq_u32(fronts, vdupq_n_u32(0xF0FF)));
        (vmaxvq_u32(vorrq_u32(is_other, is_long)) == 0).then_some(signs)
    }
);

fearless_simd::kernel!(
    /// One bit for each negative number.
    #[inline(always)]
    pub(super) fn sign_bits(token: Neon, signs: uint32x4_t) -> usize {
        let places = u32x4::load_array(token, [1, 2, 4, 8]).into();
        vaddvq_u32(vandq_u32(signs, places)) as usize
    }
);

fearless_simd::kernel!(
    #[inline(always)]
    fn wide_signs(token: Neon, signs: uint32x4_t) -> int64x2x2_t {
        let _ = token;
        let signs = vreinterpretq_s32_u32(signs);
        int64x2x2_t(vmovl_s32(vget_low_s32(signs)), vmovl_high_s32(signs))
    }
);

fearless_simd::kernel!(
    #[inline(always)]
    pub(super) fn f64_with_sign(
        token: Neon,
        numbers: float64x2x2_t,
        signs: uint32x4_t,
    ) -> float64x2x2_t {
        let signs = wide_signs(token, signs);
        let [a, b] = [(numbers.0, signs.0), (numbers.1, signs.1)].map(
            #[inline(always)]
            |(numbers, signs)| {
                let numbers = vreinterpretq_s64_f64(numbers);
                vreinterpretq_f64_s64(veorq_s64(numbers, vshlq_n_s64::<63>(signs)))
            },
        );
        float64x2x2_t(a, b)
    }
);

fearless_simd::kernel!(
    #[inline(always)]
    pub(super) fn f32_with_sign(
        token: Neon,
        numbers: float32x4_t,
        signs: uint32x4_t,
    ) -> float32x4_t {
        let _ = token;
        let numbers = vreinterpretq_u32_f32(numbers);
        vreinterpretq_f32_u32(veorq_u32(numbers, vshlq_n_u32::<31>(signs)))
    }
);

fearless_simd::kernel!(
    /// Returns `false` if there is a zero with a minus. Not all types can have that.
    #[inline(always)]
    pub(super) fn i64_with_sign(
        token: Neon,
        numbers: uint64x2x2_t,
        signs: uint32x4_t,
    ) -> (int64x2x2_t, bool) {
        let signs = wide_signs(token, signs);
        let [(a, a_zeros), (b, b_zeros)] = [(numbers.0, signs.0), (numbers.1, signs.1)].map(
            #[inline(always)]
            |(numbers, signs)| {
                let numbers = vreinterpretq_s64_u64(numbers);
                let zeros = vandq_u64(vceqzq_s64(numbers), vreinterpretq_u64_s64(signs));
                (vsubq_s64(veorq_s64(numbers, signs), signs), zeros)
            },
        );
        let zeros = vreinterpretq_u32_u64(vorrq_u64(a_zeros, b_zeros));
        (int64x2x2_t(a, b), vmaxvq_u32(zeros) == 0)
    }
);

fearless_simd::kernel!(
    /// Turns digits into numbers with eight digits each. Those of `one` and `two` take
    /// turns, two at a time.
    #[inline(always)]
    pub(super) fn tens(token: Neon, one: uint8x16x2_t, two: uint8x16x2_t) -> uint32x4x2_t {
        uint32x4x2_t(two_tens(token, one.0, two.0), two_tens(token, one.1, two.1))
    }
);

fearless_simd::kernel!(
    /// Puts together the digits of four numbers that have up to 16.
    #[inline(always)]
    pub(super) fn few_whole(token: Neon, digits: uint32x4x2_t) -> uint64x2x2_t {
        let _ = token;
        let [a, b] = [digits.0, digits.1].map(
            #[inline(always)]
            |digits| {
                let digits = vreinterpretq_u64_u32(digits);
                vmlal_n_u32(vshrq_n_u64::<32>(digits), vmovn_u64(digits), 100_000_000)
            },
        );
        uint64x2x2_t(a, b)
    }
);

fearless_simd::kernel!(
    #[inline(always)]
    pub(super) fn float(token: Neon, numbers: uint64x2x2_t) -> float64x2x2_t {
        let _ = token;
        float64x2x2_t(vcvtq_f64_u64(numbers.0), vcvtq_f64_u64(numbers.1))
    }
);

fearless_simd::kernel!(
    #[inline(always)]
    pub(super) fn divide(
        token: Neon,
        numbers: uint64x2x2_t,
        powers: float64x2x2_t,
    ) -> float64x2x2_t {
        let numbers = float(token, numbers);
        float64x2x2_t(vdivq_f64(numbers.0, powers.0), vdivq_f64(numbers.1, powers.1))
    }
);

fearless_simd::kernel!(
    /// Puts together the digits of four numbers that have up to 24, in two parts: the
    /// last eight, and all those before them. Also tells whether the first eight of the
    /// 24 are `most` or less.
    #[inline(always)]
    fn two_parts(token: Neon, digits: [uint32x4x2_t; 2], most: u32) -> ([uint64x2x2_t; 2], bool) {
        let _ = token;
        let [one, two] = digits;
        // The first half of a vector has the first 16 digits of 32, and the second one the rest.
        let too_large = vcgtq_u32(vmaxq_u32(one.0, two.0), vdupq_n_u32(most));
        let is_small = vmaxvq_u32(too_large) == 0;
        let [(a_high, a_low), (b_high, b_low)] = [one, two].map(
            #[inline(always)]
            |digits| {
                let (front, back) =
                    (vreinterpretq_u64_u32(digits.0), vreinterpretq_u64_u32(digits.1));
                let second = vandq_u64(back, vdupq_n_u64(u32::MAX as u64));
                let high = vmlal_n_u32(second, vshrn_n_u64::<32>(front), 100_000_000);
                (high, vshrq_n_u64::<32>(back))
            },
        );
        ([uint64x2x2_t(a_high, b_high), uint64x2x2_t(a_low, b_low)], is_small)
    }
);

fearless_simd::kernel!(
    /// The same as a sum of two `f64`, because so many digits do not fit into one: `rest`
    /// is exactly what gets lost when `all` is rounded. Also tells whether the numbers are
    /// small enough for this.
    #[inline(always)]
    pub(super) fn many_digits(
        token: Neon,
        digits: [uint32x4x2_t; 2],
    ) -> ([float64x2x2_t; 2], bool) {
        // More than this in front, and `high` would not be below 2^52.
        let ([high, low], is_small) = two_parts(token, digits, 45_035_995);
        let (high, low) = (float(token, high), float(token, low));
        let [(a, a_rest), (b, b_rest)] = [(high.0, low.0), (high.1, low.1)].map(
            #[inline(always)]
            |(high, low)| {
                let eight = vdupq_n_f64(1e8);
                let all = vfmaq_f64(low, high, eight);
                (all, vsubq_f64(low, vfmsq_f64(all, high, eight)))
            },
        );
        ([float64x2x2_t(a, b), float64x2x2_t(a_rest, b_rest)], is_small)
    }
);

fearless_simd::kernel!(
    /// Divides four numbers by powers of ten, and also tells whether the results are
    /// the nearest ones for certain.
    #[inline(always)]
    pub(super) fn nearest_f64(
        token: Neon,
        sum: [float64x2x2_t; 2],
        powers: [float64x2x2_t; 2],
    ) -> (float64x2x2_t, bool) {
        let ([all, rest], [inverse, power]) = (sum, powers);
        let (a, a_same) = two_nearest_f64(token, [all.0, rest.0], inverse.0, power.0);
        let (b, b_same) = two_nearest_f64(token, [all.1, rest.1], inverse.1, power.1);
        let same = vreinterpretq_u32_u64(vandq_u64(a_same, b_same));
        (float64x2x2_t(a, b), vminvq_u32(same) != 0)
    }
);

fearless_simd::kernel!(
    #[inline(always)]
    fn two_nearest_f64(
        token: Neon,
        sum: [float64x2_t; 2],
        inverse: float64x2_t,
        power: float64x2_t,
    ) -> (float64x2_t, uint64x2_t) {
        let _ = token;
        let [all, rest] = sum;
        // This is almost the result. How much is left can be told exactly.
        let near = vmulq_f64(all, inverse);
        let left = vaddq_f64(vfmsq_f64(all, near, power), rest);
        let left = vmulq_f64(left, inverse);
        // Up to here, `left` can be wrong in its last three bits. If that makes no
        // difference, the result is certain.
        const LITTLE: f64 = 1.0 / (1u64 << 50) as f64;
        let low = vfmaq_f64(near, left, vdupq_n_f64(1.0 - LITTLE));
        let high = vfmaq_f64(near, left, vdupq_n_f64(1.0 + LITTLE));
        (high, vceqq_f64(low, high))
    }
);

fearless_simd::kernel!(
    /// The same for numbers with less precision.
    #[inline(always)]
    pub(super) fn nearest_f32(
        token: Neon,
        sum: float64x2x2_t,
        inverse: float64x2x2_t,
    ) -> (float32x4_t, bool) {
        let (a, a_is_far) = two_nearest_f32(token, sum.0, inverse.0);
        let (b, b_is_far) = two_nearest_f32(token, sum.1, inverse.1);
        let is_far = vreinterpretq_u32_u64(vandq_u64(a_is_far, b_is_far));
        (vcvt_high_f32_f64(vcvt_f32_f64(a), b), vminvq_u32(is_far) != 0)
    }
);

fearless_simd::kernel!(
    #[inline(always)]
    fn two_nearest_f32(
        token: Neon,
        sum: float64x2_t,
        inverse: float64x2_t,
    ) -> (float64x2_t, uint64x2_t) {
        let _ = token;
        // Each of the four steps up to here can be wrong by half a bit or one. That
        // only makes a difference right in the middle between two `f32`. There, the 29
        // bits that get lost are a one and then zeros.
        let near = vmulq_f64(sum, inverse);
        let lost = vshlq_n_s64::<35>(vreinterpretq_s64_f64(near));
        let from_middle = vaddq_s64(lost, vdupq_n_s64(16 << 35));
        (near, vcgtq_s64(from_middle, vdupq_n_s64(i64::MIN + (32 << 35))))
    }
);

fearless_simd::kernel!(
    /// Puts together the digits of four whole numbers that have up to 24. Also tells
    /// whether they fit into a `i64`.
    #[inline(always)]
    pub(super) fn many_whole(token: Neon, digits: [uint32x4x2_t; 2]) -> (uint64x2x2_t, bool) {
        let ([high, low], is_small) = two_parts(token, digits, 921);
        let [a, b] = [(high.0, low.0), (high.1, low.1)].map(
            #[inline(always)]
            |(high, low)| {
                let top = vmull_n_u32(vshrn_n_u64::<32>(high), 100_000_000);
                let rest = vmlal_n_u32(low, vmovn_u64(high), 100_000_000);
                vaddq_u64(vshlq_n_u64::<32>(top), rest)
            },
        );
        (uint64x2x2_t(a, b), is_small)
    }
);
