//! Four numbers at a time, for processors with AVX2.

use core::arch::x86_64::*;

use fearless_simd::prelude::*;
use fearless_simd::u8x32;
use fearless_simd::x86::Avx2;

use crate::simd::bits;

/// Eight numbers with 32 bits each.
pub(super) type Eights = __m256i;
pub(super) type Doubles = __m256d;
/// For each number, all bits are set if it is negative.
pub(super) type Signs = __m128i;

/// Tells for four texts with 16 characters how many of these come after the last point, or 16 or
/// more if there is none. The first vector has the first and the third text. There has to be
/// something after the point.
#[inline(always)]
pub(super) fn after_points(_: Avx2, ac: u8x32<Avx2>, bd: u8x32<Avx2>) -> Option<[usize; 4]> {
    let (ac, bd) = (bits(ac.simd_eq(b'.')), bits(bd.simd_eq(b'.')));
    if (ac | bd) & 0x8000_8000 != 0 {
        return None;
    }
    Some([ac << 16, bd << 16, ac, bd].map(|points| points.leading_zeros() as usize))
}

/// Whether there is nothing above 9.
#[inline(always)]
pub(super) fn all_digits(simd: Avx2, digits: u8x32<Avx2>) -> bool {
    // This way, all values above 9 get the top bit.
    let marked = digits.saturating_add(0x80 - 10);
    movemask(simd, marked.into()) == 0
}

fearless_simd::kernel!(
    #[inline(always)]
    pub(super) fn pack(token: Avx2, numbers: [f64; 4]) -> __m256d {
        let _ = token;
        let [a, b, c, d] = numbers;
        _mm256_setr_pd(a, b, c, d)
    }
);

fearless_simd::kernel!(
    #[inline(always)]
    fn movemask(token: Avx2, bytes: __m256i) -> i32 {
        let _ = token;
        _mm256_movemask_epi8(bytes)
    }
);

fearless_simd::kernel!(
    #[inline(always)]
    pub(super) fn is_zero(token: Avx2, bits: __m256i) -> bool {
        let _ = token;
        _mm256_testz_si256(bits, bits) == 1
    }
);

fearless_simd::kernel!(
    /// Looks at the first characters of four numbers, and sets all bits for those with a
    /// minus. After that, there has to be a digit, and if it is a zero, no other one may
    /// come after it.
    #[inline(always)]
    pub(super) fn signs(token: Avx2, heads: [i32; 4]) -> Option<__m128i> {
        let _ = token;
        let heads = _mm_setr_epi32(heads[0], heads[1], heads[2], heads[3]);
        let first = _mm_and_si128(heads, _mm_set1_epi32(0xFF));
        let signs = _mm_cmpeq_epi32(first, _mm_set1_epi32(b'-' as i32));
        let fronts = _mm_srlv_epi32(heads, _mm_and_si128(signs, _mm_set1_epi32(8)));
        let fronts = _mm_xor_si128(fronts, _mm_set1_epi32(0x3030));
        let first = _mm_and_si128(fronts, _mm_set1_epi32(0xFF));
        let is_other = _mm_cmpgt_epi32(first, _mm_set1_epi32(9));
        let zeros = _mm_and_si128(fronts, _mm_set1_epi32(0xF0FF));
        let is_long = _mm_cmpeq_epi32(zeros, _mm_setzero_si128());
        let bad = _mm_or_si128(is_other, is_long);
        (_mm_testz_si128(bad, bad) == 1).then_some(signs)
    }
);

fearless_simd::kernel!(
    /// One bit for each negative number.
    #[inline(always)]
    pub(super) fn sign_bits(token: Avx2, signs: __m128i) -> usize {
        let _ = token;
        _mm_movemask_ps(_mm_castsi128_ps(signs)) as usize
    }
);

fearless_simd::kernel!(
    #[inline(always)]
    pub(super) fn f64_with_sign(token: Avx2, numbers: __m256d, signs: __m128i) -> __m256d {
        let _ = token;
        let signs = _mm256_slli_epi64::<63>(_mm256_cvtepi32_epi64(signs));
        _mm256_xor_pd(numbers, _mm256_castsi256_pd(signs))
    }
);

fearless_simd::kernel!(
    #[inline(always)]
    pub(super) fn f32_with_sign(token: Avx2, numbers: __m128, signs: __m128i) -> __m128 {
        let _ = token;
        _mm_xor_ps(numbers, _mm_castsi128_ps(_mm_slli_epi32::<31>(signs)))
    }
);

fearless_simd::kernel!(
    /// Returns `false` if there is a zero with a minus. Not all types can have that.
    #[inline(always)]
    pub(super) fn i64_with_sign(token: Avx2, numbers: __m256i, signs: __m128i) -> (__m256i, bool) {
        let _ = token;
        let signs = _mm256_cvtepi32_epi64(signs);
        let zeros = _mm256_cmpeq_epi64(numbers, _mm256_setzero_si256());
        let result = _mm256_sub_epi64(_mm256_xor_si256(numbers, signs), signs);
        (result, _mm256_testz_si256(zeros, signs) == 1)
    }
);

fearless_simd::kernel!(
    /// Turns digits into numbers with eight digits each. Those of `one` and `two` take
    /// turns, two at a time.
    #[inline(always)]
    pub(super) fn tens(token: Avx2, one: __m256i, two: __m256i) -> __m256i {
        let _ = token;
        let fours = [one, two].map(
            #[inline(always)]
            |digits| {
                let twos = _mm256_maddubs_epi16(digits, _mm256_set1_epi16(1 << 8 | 10));
                _mm256_madd_epi16(twos, _mm256_set1_epi32(1 << 16 | 100))
            },
        );
        let fours = _mm256_packus_epi32(fours[0], fours[1]);
        _mm256_madd_epi16(fours, _mm256_set1_epi32(1 << 16 | 10_000))
    }
);

fearless_simd::kernel!(
    /// Puts together the digits of four numbers that have up to 16.
    #[inline(always)]
    pub(super) fn few_whole(token: Avx2, digits: __m256i) -> __m256i {
        let _ = token;
        let front = _mm256_mul_epu32(digits, _mm256_set1_epi64x(100_000_000));
        _mm256_add_epi64(front, _mm256_srli_epi64::<32>(digits))
    }
);

fearless_simd::kernel!(
    /// Turns whole numbers below 2^52 into `f64`. With the right bits in front of it,
    /// such a number is the same one plus 2^52.
    #[inline(always)]
    pub(super) fn float(token: Avx2, numbers: __m256i) -> __m256d {
        let _ = token;
        let more = _mm256_set1_pd((1u64 << 52) as f64);
        _mm256_sub_pd(_mm256_or_pd(_mm256_castsi256_pd(numbers), more), more)
    }
);

fearless_simd::kernel!(
    #[inline(always)]
    pub(super) fn divide(token: Avx2, numbers: __m256i, powers: __m256d) -> __m256d {
        _mm256_div_pd(float(token, numbers), powers)
    }
);

fearless_simd::kernel!(
    /// Puts together the digits of four numbers that have up to 24, in two parts: the
    /// last eight, and all those before them. Also tells whether the first eight of the
    /// 24 are `most` or less.
    #[inline(always)]
    fn two_parts(token: Avx2, digits: [__m256i; 2], most: i32) -> ([__m256i; 2], bool) {
        let _ = token;
        let front = _mm256_permute2x128_si256::<0x20>(digits[0], digits[1]);
        let back = _mm256_permute2x128_si256::<0x31>(digits[0], digits[1]);
        let too_large = _mm256_cmpgt_epi32(front, _mm256_set1_epi32(most));
        let is_small = _mm256_testz_si256(too_large, too_large) == 1;
        let first = _mm256_srli_epi64::<32>(front);
        let second = _mm256_blend_epi32::<0b1010_1010>(back, _mm256_setzero_si256());
        let first = _mm256_mul_epu32(first, _mm256_set1_epi64x(100_000_000));
        let high = _mm256_add_epi64(first, second);
        ([high, _mm256_srli_epi64::<32>(back)], is_small)
    }
);

fearless_simd::kernel!(
    /// The same as a sum of two `f64`, because so many digits do not fit into one: `rest`
    /// is exactly what gets lost when `all` is rounded. Also tells whether the numbers are
    /// small enough for this.
    #[inline(always)]
    pub(super) fn many_digits(token: Avx2, digits: [__m256i; 2]) -> ([__m256d; 2], bool) {
        // More than this in front, and `high` would not be below 2^52.
        let ([high, low], is_small) = two_parts(token, digits, 45_035_995);
        let (high, low) = (float(token, high), float(token, low));
        let eight = _mm256_set1_pd(1e8);
        let all = _mm256_fmadd_pd(high, eight, low);
        let rest = _mm256_add_pd(_mm256_fmsub_pd(high, eight, all), low);
        ([all, rest], is_small)
    }
);

fearless_simd::kernel!(
    /// Divides four numbers by powers of ten, and also tells whether the results are
    /// the nearest ones for certain.
    #[inline(always)]
    pub(super) fn nearest_f64(
        token: Avx2,
        sum: [__m256d; 2],
        powers: [__m256d; 2],
    ) -> (__m256d, bool) {
        let _ = token;
        let ([all, rest], [inverse, power]) = (sum, powers);
        // This is almost the result. How much is left can be told exactly.
        let near = _mm256_mul_pd(all, inverse);
        let left = _mm256_add_pd(_mm256_fnmadd_pd(near, power, all), rest);
        let left = _mm256_mul_pd(left, inverse);
        // Up to here, `left` can be wrong in its last three bits. If that makes no
        // difference, the result is certain.
        const LITTLE: f64 = 1.0 / (1u64 << 50) as f64;
        let low = _mm256_fmadd_pd(left, _mm256_set1_pd(1.0 - LITTLE), near);
        let high = _mm256_fmadd_pd(left, _mm256_set1_pd(1.0 + LITTLE), near);
        let same = _mm256_movemask_pd(_mm256_cmp_pd::<_CMP_EQ_OQ>(low, high));
        (high, same == 0b1111)
    }
);

fearless_simd::kernel!(
    /// The same for numbers with less precision.
    #[inline(always)]
    pub(super) fn nearest_f32(token: Avx2, sum: __m256d, inverse: __m256d) -> (__m128, bool) {
        let _ = token;
        // Each of the four steps up to here can be wrong by half a bit or one. That
        // only makes a difference right in the middle between two `f32`. There, the 29
        // bits that get lost are a one and then zeros.
        let near = _mm256_mul_pd(sum, inverse);
        let lost = _mm256_slli_epi64::<35>(_mm256_castpd_si256(near));
        let from_middle = _mm256_add_epi64(lost, _mm256_set1_epi64x(16 << 35));
        let is_far = _mm256_cmpgt_epi64(from_middle, _mm256_set1_epi64x(i64::MIN + (32 << 35)));
        let is_far = _mm256_movemask_pd(_mm256_castsi256_pd(is_far));
        (_mm256_cvtpd_ps(near), is_far == 0b1111)
    }
);

fearless_simd::kernel!(
    /// Puts together the digits of four whole numbers that have up to 24. Also tells
    /// whether they fit into a `i64`.
    #[inline(always)]
    pub(super) fn many_whole(token: Avx2, digits: [__m256i; 2]) -> (__m256i, bool) {
        let ([high, low], is_small) = two_parts(token, digits, 921);
        let eight = _mm256_set1_epi64x(100_000_000);
        let top = _mm256_mul_epu32(_mm256_srli_epi64::<32>(high), eight);
        let rest = _mm256_add_epi64(_mm256_mul_epu32(high, eight), low);
        (_mm256_add_epi64(_mm256_slli_epi64::<32>(top), rest), is_small)
    }
);
