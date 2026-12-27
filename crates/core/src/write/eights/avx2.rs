//! Eight numbers at a time, for processors with AVX2.

use core::arch::x86_64::*;

use crate::write::eights::{FIRST_SMALL, LOG, Range, SHAPE, WHOLE};

/// Eight numbers with 32 bits each.
pub(super) type Words = __m256i;
/// Four numbers with 64 bits each, whole ones or others.
pub(super) type Longs = __m256i;
pub(super) type Doubles = __m256d;

fearless_simd::kernel!(
    #[inline(always)]
    pub(super) fn shuffle(token: Avx2, digits: __m128i, order: __m128i) -> __m128i {
        let _ = token;
        _mm_shuffle_epi8(digits, order)
    }
);

fearless_simd::kernel!(
    #[inline(always)]
    pub(super) fn shuffle_wide(token: Avx2, digits: __m256i, order: __m256i) -> __m256i {
        let _ = token;
        _mm256_shuffle_epi8(digits, order)
    }
);

fearless_simd::kernel!(
    /// How many of the digits are zero before the first other one. If all are, this is more than
    /// 15.
    #[inline(always)]
    pub(super) fn zeros(token: Avx2, digits: __m128i) -> usize {
        let _ = token;
        let others = _mm_movemask_epi8(_mm_cmpgt_epi8(digits, _mm_setzero_si128()));
        others.trailing_zeros() as usize
    }
);

fearless_simd::kernel!(
    /// Returns how large the numbers are, all their bits, the exponents, and which ones are
    /// zero.
    #[inline(always)]
    pub(super) fn f32_parts(token: Avx2, numbers: __m256) -> (__m256, __m256i, __m256i, __m256i) {
        let _ = token;
        let size = _mm256_andnot_ps(_mm256_set1_ps(-0.0), numbers);
        let bits = _mm256_permute4x64_epi64::<0b11_01_10_00>(_mm256_castps_si256(numbers));
        let without_sign = _mm256_add_epi32(bits, bits);
        let is_zero = _mm256_cmpeq_epi32(without_sign, _mm256_setzero_si256());
        (size, bits, _mm256_srli_epi32::<24>(without_sign), is_zero)
    }
);

fearless_simd::kernel!(
    /// The same for `f64`, but only with the upper half of the bits.
    #[inline(always)]
    pub(super) fn f64_parts(
        token: Avx2,
        a: __m256d,
        b: __m256d,
    ) -> ([__m256d; 2], __m256i, __m256i, __m256i) {
        let _ = token;
        let sign = _mm256_set1_pd(-0.0);
        let size = [_mm256_andnot_pd(sign, a), _mm256_andnot_pd(sign, b)];
        let (a, b) = (_mm256_castpd_ps(a), _mm256_castpd_ps(b));
        let lower = _mm256_castps_si256(_mm256_shuffle_ps::<0b10_00_10_00>(a, b));
        let upper = _mm256_castps_si256(_mm256_shuffle_ps::<0b11_01_11_01>(a, b));
        let without_sign = _mm256_add_epi32(upper, upper);
        let all = _mm256_or_si256(without_sign, lower);
        let is_zero = _mm256_cmpeq_epi32(all, _mm256_setzero_si256());
        (size, upper, _mm256_srli_epi32::<21>(without_sign), is_zero)
    }
);

pub(super) struct Look {
    /// One bit for each number that is very large or very small.
    pub(super) unusual: u32,
    /// How far the exponents are from the first one, multiplied by 16.
    pub(super) scale: __m256i,
    /// How many bits there are after the point. For zero, this is -1.
    pub(super) bits: __m256i,
    /// How many places that makes in the text. This is only in the lower 16 bits.
    pub(super) places: __m256i,
    pub(super) shape: __m256i,
}

fearless_simd::kernel!(
    #[inline(always)]
    pub(super) fn look(
        token: Avx2,
        tops: __m256i,
        exponents: __m256i,
        is_zero: __m256i,
        range: Range,
    ) -> Look {
        let _ = token;
        let end = _mm256_set1_epi32(range.last + 1);
        let scale = _mm256_sub_epi32(exponents, _mm256_set1_epi32(range.first));
        // Without a sign, this is very large if the exponent is too small.
        let scale = _mm256_min_epu32(scale, end);
        let unusual = _mm256_andnot_si256(is_zero, _mm256_cmpeq_epi32(scale, end));
        let unusual = _mm256_movemask_ps(_mm256_castsi256_ps(unusual)) as u32;
        let bits = _mm256_sub_epi32(_mm256_set1_epi32(range.last), scale);
        // The upper halves start with the signs. After this, these are 0 or -1.
        let both = _mm256_blend_epi16::<0b10101010>(bits, tops);
        let places = _mm256_mulhi_epi16(both, _mm256_set1_epi32(2 << 16 | LOG));
        let steps = _mm256_set1_epi32((-range.shapes / 2) << 16 | range.shapes);
        let shape = _mm256_madd_epi16(places, steps);
        Look { unusual, scale: _mm256_slli_epi32::<4>(scale), bits, places, shape }
    }
);

fearless_simd::kernel!(
    /// Returns the powers of ten for eight numbers, and then half of how far it is from one
    /// number to the next one, multiplied by that as well.
    #[inline(always)]
    pub(super) fn f32_powers(
        token: Avx2,
        exponents: __m256i,
        bits: __m256i,
        places: __m256i,
        tables: [__m256i; 3],
    ) -> [__m256d; 4] {
        let _ = token;
        let is_large = _mm256_cmpgt_epi32(_mm256_set1_epi32(FIRST_SMALL), exponents);
        let upper = _mm256_permutevar8x32_epi32(tables[0], places);
        let other = _mm256_permutevar8x32_epi32(tables[1], places);
        let upper = _mm256_xor_si256(upper, _mm256_and_si256(other, is_large));
        let lower = _mm256_permutevar8x32_epi32(tables[2], places);
        let lower = _mm256_and_si256(lower, is_large);
        // The exponent starts at this bit.
        let half = _mm256_sub_epi32(upper, _mm256_slli_epi32::<20>(bits));
        let half = _mm256_sub_epi32(half, _mm256_set1_epi32(1 << 20));
        [
            _mm256_castsi256_pd(_mm256_unpacklo_epi32(lower, upper)),
            _mm256_castsi256_pd(_mm256_unpackhi_epi32(lower, upper)),
            _mm256_castsi256_pd(_mm256_unpacklo_epi32(lower, half)),
            _mm256_castsi256_pd(_mm256_unpackhi_epi32(lower, half)),
        ]
    }
);

fearless_simd::kernel!(
    /// Takes the first ones of each pair, and then the second ones.
    #[inline(always)]
    pub(super) fn turn(token: Avx2, a: __m256d, b: __m256d) -> [__m256d; 2] {
        let _ = token;
        [_mm256_unpacklo_pd(a, b), _mm256_unpackhi_pd(a, b)]
    }
);

fearless_simd::kernel!(
    #[inline(always)]
    pub(super) fn turn_whole(token: Avx2, a: __m256i, b: __m256i) -> [__m256i; 2] {
        let _ = token;
        [_mm256_unpacklo_epi64(a, b), _mm256_unpackhi_epi64(a, b)]
    }
);

fearless_simd::kernel!(
    /// Finds the digits of four numbers. The lower half of each result is a whole number.
    #[inline(always)]
    pub(super) fn f32_round(token: Avx2, size: __m128, power: __m256d, half: __m256d) -> __m256d {
        let _ = token;
        let (whole, ten) = (_mm256_set1_pd(WHOLE), _mm256_set1_pd(10.0));
        let size = _mm256_cvtps_pd(size);
        let nearest = _mm256_sub_pd(_mm256_fmadd_pd(size, power, whole), whole);
        let rest = _mm256_fmsub_pd(size, power, nearest);
        shorten(token, nearest, rest, half, ten, whole)
    }
);

fearless_simd::kernel!(
    /// Adds one more digit, which is 0 for numbers that are near enough to a whole number.
    /// Nothing gets rounded before the last step.
    #[inline(always)]
    fn shorten(
        token: Avx2,
        nearest: __m256d,
        rest: __m256d,
        half: __m256d,
        ten: __m256d,
        whole: __m256d,
    ) -> __m256d {
        let _ = token;
        let distance = _mm256_andnot_pd(_mm256_set1_pd(-0.0), rest);
        let rest = _mm256_and_pd(rest, _mm256_cmp_pd::<_CMP_GT_OQ>(distance, half));
        _mm256_fmadd_pd(rest, ten, _mm256_fmadd_pd(nearest, ten, whole))
    }
);

fearless_simd::kernel!(
    /// Returns the last eight digits of eight numbers and their shapes.
    #[inline(always)]
    pub(super) fn f32_shapes(
        token: Avx2,
        a: __m256d,
        b: __m256d,
        shape: __m256i,
    ) -> (__m256i, __m256i) {
        let _ = token;
        let (a, b) = (_mm256_castpd_ps(a), _mm256_castpd_ps(b));
        let all = _mm256_castps_si256(_mm256_shuffle_ps::<0b10_00_10_00>(a, b));
        let has_nine = _mm256_cmpgt_epi32(all, _mm256_set1_epi32(99_999_999));
        let has_eight = _mm256_cmpgt_epi32(all, _mm256_set1_epi32(9_999_999));
        let first = _mm256_and_si256(has_nine, _mm256_set1_epi32(100_000_000));
        // True is -1.
        let shape = _mm256_sub_epi32(_mm256_sub_epi32(shape, has_nine), has_eight);
        let shape = _mm256_slli_epi32::<{ SHAPE.ilog2() as i32 }>(shape);
        (_mm256_sub_epi32(all, first), shape)
    }
);

fearless_simd::kernel!(
    /// Makes 64 bits of each 32 bits.
    #[inline(always)]
    pub(super) fn even_and_odd(token: Avx2, numbers: __m256i) -> [__m256i; 2] {
        let _ = token;
        let even = _mm256_and_si256(numbers, _mm256_set1_epi64x(0xFFFF_FFFF));
        [even, _mm256_srli_epi64::<32>(numbers)]
    }
);

fearless_simd::kernel!(
    /// Returns eight digits as characters and then all others that can be in a text.
    #[inline(always)]
    pub(super) fn f32_text(token: Avx2, digits: __m256i) -> [__m256i; 2] {
        let _ = token;
        let text = _mm256_or_si256(digits, _mm256_set1_epi8(b'0' as i8));
        let others = _mm256_set1_epi64x(i64::from_le_bytes(*b".10,-\0\0\0"));
        [_mm256_unpacklo_epi64(text, others), _mm256_unpackhi_epi64(text, others)]
    }
);

fearless_simd::kernel!(
    /// Finds the nearest whole numbers after multiplying with a power of ten, and what is
    /// missing. The first number has all but the last seven digits. The second one has
    /// these, but it can be negative.
    #[inline(always)]
    pub(super) fn f64_round(token: Avx2, size: __m256d, power: __m256d) -> [__m256d; 3] {
        let _ = token;
        let whole = _mm256_set1_pd(WHOLE);
        let front = _mm256_mul_pd(size, power);
        let front = _mm256_fmadd_pd(front, _mm256_set1_pd(1e-7), whole);
        let front = _mm256_sub_pd(front, whole);
        // This is a whole number that is not too large, so nothing is lost. Neither is in
        // the two steps after the next one.
        let less = _mm256_fnmadd_pd(front, _mm256_set1_pd(1e7), whole);
        let back = _mm256_fmadd_pd(size, power, less);
        let nearest = _mm256_sub_pd(back, less);
        let rest = _mm256_fmsub_pd(size, power, nearest);
        [front, _mm256_sub_pd(back, whole), rest]
    }
);

fearless_simd::kernel!(
    /// Adds one more digit. Returns the first nine digits and the last eight.
    #[inline(always)]
    pub(super) fn f64_split(
        token: Avx2,
        front: __m256d,
        back: __m256d,
        rest: __m256d,
        half: __m256d,
    ) -> [__m256d; 2] {
        let (whole, ten) = (_mm256_set1_pd(WHOLE), _mm256_set1_pd(10.0));
        let back = shorten(token, back, rest, half, ten, whole);
        let is_negative = _mm256_cmp_pd::<_CMP_LT_OQ>(back, whole);
        let back = _mm256_add_pd(back, _mm256_and_pd(is_negative, _mm256_set1_pd(1e8)));
        [_mm256_sub_pd(front, _mm256_and_pd(is_negative, _mm256_set1_pd(1.0))), back]
    }
);

fearless_simd::kernel!(
    /// Takes the first one of nine digits away. Returns the others, a number whose lowest
    /// byte is the first digit as a character, and whether it is more than zero.
    #[inline(always)]
    pub(super) fn f64_first(token: Avx2, front: __m256d) -> (__m256d, __m256i, __m256d) {
        let _ = token;
        let zero = _mm256_set1_pd(WHOLE + b'0' as f64);
        // This is never in the middle between two whole numbers.
        let first = _mm256_sub_pd(front, _mm256_set1_pd(49_999_999.5));
        let first = _mm256_fmadd_pd(first, _mm256_set1_pd(1e-8), zero);
        let digit = _mm256_sub_pd(first, zero);
        let front = _mm256_add_pd(front, _mm256_set1_pd(WHOLE));
        let front = _mm256_fnmadd_pd(digit, _mm256_set1_pd(1e8), front);
        let is_there = _mm256_cmp_pd::<_CMP_GT_OQ>(digit, _mm256_setzero_pd());
        (front, _mm256_castpd_si256(first), is_there)
    }
);

fearless_simd::kernel!(
    #[inline(always)]
    pub(super) fn f64_shapes(token: Avx2, a: __m256d, b: __m256d, shape: __m256i) -> __m256i {
        let _ = token;
        let (a, b) = (_mm256_castpd_ps(a), _mm256_castpd_ps(b));
        // True is -1.
        let is_there = _mm256_castps_si256(_mm256_shuffle_ps::<0b10_00_10_00>(a, b));
        _mm256_slli_epi32::<{ SHAPE.ilog2() as i32 }>(_mm256_sub_epi32(shape, is_there))
    }
);

fearless_simd::kernel!(
    /// Takes `WHOLE` away again.
    #[inline(always)]
    pub(super) fn whole(token: Avx2, numbers: __m256d) -> __m256i {
        let _ = token;
        _mm256_castpd_si256(_mm256_xor_pd(numbers, _mm256_set1_pd(WHOLE)))
    }
);

fearless_simd::kernel!(
    /// Splits four numbers below 10^8 into two with four digits. The last ones come first.
    #[inline(always)]
    pub(super) fn two_halves(token: Avx2, n: __m256i) -> __m256i {
        let _ = token;
        // With n = a * 10000 + b, adding a * (2^32 - 10000) makes it b in the lower and a
        // in the upper half.
        let a = _mm256_mul_epu32(n, _mm256_set1_epi64x(109_951_163));
        let a = _mm256_srli_epi64::<40>(a);
        _mm256_add_epi64(n, _mm256_mul_epu32(a, _mm256_set1_epi64x((1 << 32) - 10_000)))
    }
);

fearless_simd::kernel!(
    /// The digits of numbers with up to four of them, the last one in the lowest byte.
    #[inline(always)]
    pub(super) fn eight_digits(token: Avx2, fours: __m256i) -> __m256i {
        let _ = token;
        // The same as in `two_halves` with smaller numbers. There is a faster way to
        // multiply them if each one is there twice.
        let twice = _mm256_set_epi64x(
            0x0D0C_0D0C_0908_0908,
            0x0504_0504_0100_0100,
            0x0D0C_0D0C_0908_0908,
            0x0504_0504_0100_0100,
        );
        let twice = _mm256_shuffle_epi8(fours, twice);
        let half = _mm256_srli_epi16::<3>(_mm256_mulhi_epu16(twice, _mm256_set1_epi16(5243)));
        let twos = _mm256_mullo_epi16(half, _mm256_set1_epi32((1 << 16) + (1 << 16) - 100));
        let twos = _mm256_add_epi16(fours, twos);
        let half = _mm256_mulhi_epu16(twos, _mm256_set1_epi16(6554));
        let ones = _mm256_mullo_epi16(half, _mm256_set1_epi16((1 << 8) - 10));
        _mm256_add_epi16(twos, ones)
    }
);
