//! Reading four numbers of a list at a time.
//!
//! The steps are the same for all processors. What the instructions are for that is in
//! `kernels`, and there is one of these for each kind.

use std::num::NonZeroU64;

use fearless_simd::prelude::*;
use fearless_simd::{f32x4, f64x4, i64x4, u8x16, u8x32, u8x64};

use crate::read::floats::last;
use crate::read::rows::{Fraction, Keep, Many};
use crate::read::scan::scalar_ends;
use crate::simd::{Best, bits, bits64};

#[cfg_attr(target_arch = "x86_64", path = "fours/avx2.rs")]
#[cfg_attr(target_arch = "aarch64", path = "fours/neon.rs")]
mod kernels;
use kernels::*;

macro_rules! many {
    ($($type:ty)+) => { $(
        impl Many for $type {
            fn flat(simd: Best, text: &[u8], start: usize, keep: Keep<$type>) -> Option<usize> {
                read::<$type, 0>(simd, text, start, keep)
            }
            fn twos(simd: Best, text: &[u8], start: usize, keep: Keep<$type>) -> Option<usize> {
                read::<$type, 2>(simd, text, start, keep)
            }
            fn threes(simd: Best, text: &[u8], start: usize, keep: Keep<$type>) -> Option<usize> {
                read::<$type, 3>(simd, text, start, keep)
            }
            fn fours(simd: Best, text: &[u8], start: usize, keep: Keep<$type>) -> Option<usize> {
                read::<$type, 4>(simd, text, start, keep)
            }
        }
    )+ };
}

many!(f64 f32 i64 Fraction);

/// The text that is loaded at once: what comes before the next number, 64 bytes to
/// look for commas, and what can come after the last of these.
type Window = [u8; BACK + 64 + 36];
const BACK: usize = 64;

/// The text between two numbers, which has one comma in it.
struct Gap {
    text: u8x32<Best>,
    /// All bits of the bytes that matter.
    used: u8x32<Best>,
    /// From the end of the number to the comma, and from there to the next number.
    before: usize,
    after: usize,
}

impl Gap {
    /// Finds out what is between the number that ends at `at` and the next one. There
    /// have to be `signs`, with white space around them. Also returns where it ends.
    #[inline(always)]
    fn new(simd: Best, text: &[u8], at: usize, signs: &[u8]) -> Option<(Gap, usize)> {
        let (comma, end) = Gap::places(text, at, signs)?;
        let gap = Gap {
            text: u8x32::load_array_ref(simd, text.get(at..)?.first_chunk()?),
            used: !last(simd, 32 - (end - at)),
            before: comma - at,
            after: end - comma,
        };
        Some((gap, end))
    }

    /// Where the comma is, and the next number.
    fn places(text: &[u8], at: usize, signs: &[u8]) -> Option<(usize, usize)> {
        let (mut end, mut comma) = (at, 0);
        for sign in signs {
            end += space(text.get(end..)?.iter());
            if text.get(end) != Some(sign) {
                return None;
            }
            if *sign == b',' {
                comma = end;
            }
            end += 1;
        }
        end += space(text.get(end..)?.iter());
        (end - at <= 31).then_some((comma, end))
    }
}

/// How much white space there is.
fn space<'a>(text: impl Iterator<Item = &'a u8>) -> usize {
    text.take_while(|b| matches!(b, b' ' | b'\n' | b'\r' | b'\t')).count()
}

/// What is between the numbers in a list, or in rows of `N` numbers if that is not 0.
/// `TIGHT` tells that in a row, there is only a comma.
struct Gaps<const N: usize, const TIGHT: bool> {
    inner: Gap,
    /// This one is between two rows.
    outer: Gap,
}

impl<const N: usize, const TIGHT: bool> Gaps<N, TIGHT> {
    /// How far it is from the comma before number `i` to that number.
    #[inline(always)]
    fn after(&self, i: usize) -> usize {
        match N {
            1.. if i.is_multiple_of(N) => self.outer.after % 32,
            _ if TIGHT => 1,
            _ => self.inner.after % 32,
        }
    }

    /// How far it is from the end of number `i` to the comma after it.
    #[inline(always)]
    fn before(&self, i: usize) -> usize {
        match N {
            1.. if i % N == N - 1 => self.outer.before % 32,
            _ if TIGHT => 0,
            _ => self.inner.before % 32,
        }
    }

    /// Is all as usual after these numbers? The first one of them is number `i`.
    #[inline(always)]
    fn are_usual<const M: usize>(
        &self,
        simd: Best,
        window: &Window,
        i: usize,
        ends: [usize; M],
    ) -> bool {
        let none = u8x32::splat(simd, 0);
        let (mut inner, mut outer) = (none, none);
        for (j, end) in ends.into_iter().enumerate() {
            let Some(text) = window.get(end..).and_then(|text| text.first_chunk()) else {
                return false;
            };
            if N > 0 && (i + j) % N == N - 1 {
                outer |= u8x32::load_array_ref(simd, text) ^ self.outer.text;
            } else if !TIGHT {
                inner |= u8x32::load_array_ref(simd, text) ^ self.inner.text;
            }
        }
        let odd = (inner & self.inner.used) | (outer & self.outer.used);
        is_zero(simd, odd.into())
    }
}

/// Reads numbers, or rows of `N` numbers if that is not 0.
#[inline(always)]
fn read<F: Number, const N: usize>(
    simd: Best,
    text: &[u8],
    start: usize,
    keep: Keep<F>,
) -> Option<usize> {
    simd.vectorize(
        #[inline(always)]
        || read_here::<F, N>(simd, text, start, keep),
    )
}

#[inline(always)]
fn read_here<F: Number, const N: usize>(
    simd: Best,
    text: &[u8],
    start: usize,
    keep: Keep<F>,
) -> Option<usize> {
    // Go back to the end of the last number.
    let mut end = start;
    for sign in if N == 0 { &b","[..] } else { b",]" } {
        end -= space(text.get(..end)?.iter().rev());
        if end == 0 || text[end - 1] != *sign {
            return None;
        }
        end -= 1;
    }
    end -= space(text[..end].iter().rev());
    let signs = if N == 0 { &b","[..] } else { b"],[" };
    let (outer, first) = Gap::new(simd, text, end, signs)?;
    // The other gap is after the next number.
    let next: &[u8; 32] = text.get(first..)?.first_chunk()?;
    let ends = scalar_ends(simd, u8x32::load_array_ref(simd, next));
    let next = &next[..ends.trailing_zeros().min(31) as usize];
    let (inner, _) = Gap::new(simd, text, first + next.len(), b",")?;
    // The others are often like this one.
    let is_simple = next.len() <= 17 && next.contains(&b'.') != F::WHOLE;
    let wait = if is_simple { 0 } else { 32 };
    let is_tight = inner.before + inner.after == 1;
    let end = if is_tight {
        rows::<F, N, true>(simd, text, first, &Gaps { inner, outer }, wait, keep)
    } else {
        rows::<F, N, false>(simd, text, first, &Gaps { inner, outer }, wait, keep)
    };
    // Go back to the bracket at the start of the row.
    Some(end - (first - start))
}

/// Reads rows as long as all is as usual, and returns where the next number starts. At
/// first, the slower way is used for `wait` steps.
#[inline(always)]
fn rows<F: Number, const N: usize, const TIGHT: bool>(
    simd: Best,
    text: &[u8],
    first: usize,
    gaps: &Gaps<N, TIGHT>,
    mut wait: usize,
    keep: Keep<F>,
) -> usize {
    // Steps have whole rows only.
    let fours = if N == 3 { 3 } else { 1 };
    let mut numbers = [[F::default(); 4]; 33];
    let (mut pos, mut kept, mut count) = (first, first, 0);
    // How long to wait after the next number that is not simple.
    let mut pause = wait.max(1);
    loop {
        let Some(room) = numbers.get_mut(count..count + fours) else {
            if !keep(numbers[..count].as_flattened()) {
                return kept;
            }
            (kept, count) = (pos, 0);
            continue;
        };
        let mut next = Some(pos);
        for (i, four) in room.iter_mut().enumerate() {
            let Some(pos) = next else {
                break;
            };
            next = if wait == 0 {
                simple_ones(simd, text, pos, 4 * i, gaps, four)
            } else {
                other_ones::<F, N, TIGHT, false>(simd, text, pos, 4 * i, gaps, four)
                    .or_else(|| rare_ones(simd, text, pos, 4 * i, gaps, four))
            };
        }
        match next {
            Some(next) => {
                (pos, count) = (next, count + fours);
                if wait == 0 {
                    pause = 1;
                } else {
                    wait -= 1;
                }
            }
            None if wait == 0 => (wait, pause) = (pause, (2 * pause).min(64)),
            None => break,
        }
    }
    if keep(numbers[..count].as_flattened()) { pos } else { kept }
}

/// The 16 bytes each that start so many bytes before `a` and `b`.
#[inline(always)]
fn load_two(simd: Best, window: &Window, a: usize, b: usize, back: usize) -> Option<u8x32<Best>> {
    let a = u8x16::load_array_ref(simd, window.get(a - back..)?.first_chunk()?);
    let b = u8x16::load_array_ref(simd, window.get(b - back..)?.first_chunk()?);
    Some(a.combine(b))
}

/// Reads four numbers that are simple: with up to 16 characters besides the minus, and
/// all of them with a point, or none if these are whole numbers. The first one is
/// number `i` of a row, and it starts at `pos`. Returns where the next one starts.
#[inline(always)]
fn simple_ones<F: Number, const N: usize, const TIGHT: bool>(
    simd: Best,
    text: &[u8],
    pos: usize,
    i: usize,
    gaps: &Gaps<N, TIGHT>,
    numbers: &mut [F; 4],
) -> Option<usize> {
    let window: &Window = text.get(pos.checked_sub(BACK)?..)?.first_chunk()?;
    let first = find_commas(simd, window);
    let second = first & first.wrapping_sub(1);
    let third = second & second.wrapping_sub(1);
    let fourth = NonZeroU64::new(third & third.wrapping_sub(1))?.get();
    let commas = [place(first), place(second), place(third), place(fourth)];
    let start = |j: usize| commas[j - 1] + gaps.after(i + j);
    let end = |j: usize| commas[j] - gaps.before(i + j);
    let starts = [BACK, start(1), start(2), start(3)];
    let ends = [end(0), end(1), end(2), end(3)];

    let head = |j: usize| -> Option<i32> {
        Some(i32::from_le_bytes(*window.get(starts[j]..)?.first_chunk()?))
    };
    let signs = signs(simd, [head(0)?, head(1)?, head(2)?, head(3)?])?;
    let negative = sign_bits(simd, signs);
    let len = |j: usize| ends[j].wrapping_sub(starts[j]).wrapping_sub(negative >> j & 1);
    let [a, b, c, d] = [len(0), len(1), len(2), len(3)];
    if a > 16 || b > 16 || c > 16 || d > 16 {
        return None;
    }

    // Two numbers in each vector.
    let ac = load_two(simd, window, ends[0], ends[2], 16)?;
    let bd = load_two(simd, window, ends[1], ends[3], 16)?;
    let (digits, places) = if F::WHOLE {
        let zero = u8x32::splat(simd, b'0');
        let digits = [(ac ^ zero) & last_two(simd, a, c), (bd ^ zero) & last_two(simd, b, d)];
        (digits, [0; 4])
    } else {
        let places = after_points(simd, ac, bd)?;
        if places[0] >= a || places[1] >= b || places[2] >= c || places[3] >= d {
            return None;
        }
        let moved = load_two(simd, window, ends[0], ends[2], 17)?;
        let ac = without_point(simd, ac, moved, last_two(simd, places[0], places[2]));
        let moved = load_two(simd, window, ends[1], ends[3], 17)?;
        let bd = without_point(simd, bd, moved, last_two(simd, places[1], places[3]));
        let digits = [ac & last_two(simd, a - 1, c - 1), bd & last_two(simd, b - 1, d - 1)];
        (digits, places)
    };
    if !all_digits(simd, digits[0].max(digits[1])) || !gaps.are_usual(simd, window, i, ends) {
        return None;
    }
    let digits = tens(simd, digits[0].into(), digits[1].into());
    let next = pos - BACK + commas[3] + gaps.after(i + 4);
    F::from_few(simd, digits, places, signs, numbers).then_some(next)
}

/// The same for numbers with up to 24 characters, with or without a point. With `RARE`,
/// they can also have exponents.
#[inline(always)]
fn other_ones<F: Number, const N: usize, const TIGHT: bool, const RARE: bool>(
    simd: Best,
    text: &[u8],
    pos: usize,
    i: usize,
    gaps: &Gaps<N, TIGHT>,
    numbers: &mut [F; 4],
) -> Option<usize> {
    let one = take_pair::<N, TIGHT, RARE>(simd, text, pos, i, gaps)?;
    let two = take_pair::<N, TIGHT, RARE>(simd, text, one.next, i + 2, gaps)?;
    let signs = signs(simd, [one.heads[0], one.heads[1], two.heads[0], two.heads[1]])?;
    let digits = [one.digits, two.digits];
    let places = [one.places[0], one.places[1], two.places[0], two.places[1]];
    F::from_many(simd, digits, places, signs, numbers).then_some(two.next)
}

/// Reads four numbers that can have exponents.
#[cold]
#[inline(never)]
fn rare_ones<F: Number, const N: usize, const TIGHT: bool>(
    simd: Best,
    text: &[u8],
    pos: usize,
    i: usize,
    gaps: &Gaps<N, TIGHT>,
    numbers: &mut [F; 4],
) -> Option<usize> {
    // More often, this is just the end of the list.
    let next: &[u8; 96] = text.get(pos..)?.first_chunk()?;
    if !next.iter().fold(false, |found, &b| found | (b | 0x20 == b'e')) {
        return None;
    }
    simd.vectorize(
        #[inline(always)]
        || other_ones::<F, N, TIGHT, true>(simd, text, pos, i, gaps, numbers),
    )
}

/// Two numbers that have been taken apart.
struct Pair {
    digits: Eights,
    /// How many places the point has to move to the left.
    places: [usize; 2],
    /// The first four characters.
    heads: [i32; 2],
    /// Where the next number starts.
    next: usize,
}

#[inline(always)]
fn take_pair<const N: usize, const TIGHT: bool, const RARE: bool>(
    simd: Best,
    text: &[u8],
    pos: usize,
    i: usize,
    gaps: &Gaps<N, TIGHT>,
) -> Option<Pair> {
    let window: &Window = text.get(pos.checked_sub(BACK)?..)?.first_chunk()?;
    let first = find_commas(simd, window);
    let second = NonZeroU64::new(first & first.wrapping_sub(1))?.get();
    let commas = [place(first), place(second)];
    let ends = [commas[0] - gaps.before(i), commas[1] - gaps.before(i + 1)];
    let second = commas[0] + gaps.after(i + 1);
    let (a, a_places, a_head) = take_one::<RARE>(simd, window, BACK, ends[0])?;
    let (b, b_places, b_head) = take_one::<RARE>(simd, window, second, ends[1])?;
    if !all_digits(simd, a.max(b)) || !gaps.are_usual(simd, window, i, ends) {
        return None;
    }
    Some(Pair {
        digits: tens(simd, a.into(), b.into()),
        places: [a_places, b_places],
        heads: [a_head, b_head],
        next: pos - BACK + commas[1] + gaps.after(i + 2),
    })
}

/// The digits of one number, how many places the point has to move, and the first four
/// characters.
#[inline(always)]
fn take_one<const RARE: bool>(
    simd: Best,
    window: &Window,
    start: usize,
    end: usize,
) -> Option<(u8x32<Best>, usize, i32)> {
    let head = i32::from_le_bytes(*window.get(start..)?.first_chunk()?);
    let is_negative = head as u8 == b'-';
    let (end, more_places) = if RARE { exponent(window, end)? } else { (end, 0) };
    let len = end.wrapping_sub(start).wrapping_sub(is_negative as usize);
    // With so few digits, no power can be too large.
    if len > 24 {
        return None;
    }
    let text = u8x32::load_array_ref(simd, window.get(end - 32..)?.first_chunk()?);
    let moved = u8x32::load_array_ref(simd, window.get(end - 33..)?.first_chunk()?);
    let points = bits(text.simd_eq(b'.'));
    // There has to be a digit after the point.
    if points >> 31 != 0 {
        return None;
    }
    let places = points.leading_zeros() as usize;
    let has_point = places < len;
    let places = if has_point { places } else { 32 };
    let digits =
        without_point(simd, text, moved, last(simd, places)) & last(simd, len - has_point as usize);
    let places = if more_places > 0 { places % 32 + more_places } else { places };
    if more_places > 0 && places > 22 {
        return None;
    }
    Some((digits, places, head))
}

/// Exponents that make a number a little smaller are common, like `e-05` and `e-7`.
/// Returns where the digits before it end, and how many places it moves the point.
fn exponent(window: &Window, end: usize) -> Option<(usize, usize)> {
    let text: &[u8; 4] = window.get(end.wrapping_sub(4)..)?.first_chunk()?;
    let digit = |byte: u8| (byte - b'0') as usize;
    let (len, places) = match *text {
        [b'e' | b'E', b'-', a @ b'0'..=b'9', b @ b'0'..=b'9'] => (4, 10 * digit(a) + digit(b)),
        [_, b'e' | b'E', b'-', a @ b'0'..=b'9'] => (3, digit(a)),
        _ => return Some((end, 0)),
    };
    (places > 0).then_some((end - len, places))
}

/// One bit for each comma in the 64 bytes that come next.
#[inline(always)]
fn find_commas(simd: Best, window: &Window) -> u64 {
    bits64(u8x64::from_slice(simd, &window[BACK..BACK + 64]).simd_eq(b','))
}

/// Where the first one of these is.
#[inline(always)]
fn place(commas: u64) -> usize {
    BACK + commas.trailing_zeros() as usize
}

/// Turns characters into digits and closes the gap that the point leaves: `fraction`
/// selects the digits after it, and those before it come from `moved`, which is the
/// same text one byte further on. All that is no digit gets a value above 9.
#[inline(always)]
fn without_point(
    simd: Best,
    text: u8x32<Best>,
    moved: u8x32<Best>,
    fraction: u8x32<Best>,
) -> u8x32<Best> {
    ((text & fraction) | (moved & !fraction)) ^ u8x32::splat(simd, b'0')
}

/// Selects the last bytes of both halves, up to all 16 of each.
#[inline(always)]
fn last_two(simd: Best, a: usize, b: usize) -> u8x32<Best> {
    static LAST: [u8; 48] = {
        let mut last = [0xFF; 48];
        let mut i = 0;
        while i < 16 {
            last[i] = 0;
            i += 1;
        }
        last
    };
    let half = |count: usize| u8x16::from_slice(simd, &LAST[count % 32..][..16]);
    half(a).combine(half(b))
}

/// Types that numbers are turned into.
trait Number: Copy + Default {
    /// Most of them have no point.
    const WHOLE: bool = false;

    /// Turns four numbers with up to 16 digits into binary ones, or up to 15 if they have
    /// a point. The point of each one belongs so many `places` further to the left, and
    /// those that are negative have all bits set in `signs`. Returns `false` if it is not
    /// certain that all results are right.
    fn from_few(
        simd: Best,
        digits: Eights,
        places: [usize; 4],
        signs: Signs,
        numbers: &mut [Self; 4],
    ) -> bool;

    /// The same for up to 24 digits. If there is no point, `places` can also be 32.
    fn from_many(
        simd: Best,
        digits: [Eights; 2],
        places: [usize; 4],
        signs: Signs,
        numbers: &mut [Self; 4],
    ) -> bool;
}

impl Number for f64 {
    #[inline(always)]
    fn from_few(
        simd: Best,
        digits: Eights,
        places: [usize; 4],
        signs: Signs,
        numbers: &mut [f64; 4],
    ) -> bool {
        // Both of them fit into a `f64`, so this is rounded only once.
        let result = divide(simd, few_whole(simd, digits), powers(simd, &POWERS, places));
        let result: f64x4<Best> = f64_with_sign(simd, result, signs).simd_into(simd);
        result.store_array(numbers);
        true
    }

    #[inline(always)]
    fn from_many(
        simd: Best,
        digits: [Eights; 2],
        places: [usize; 4],
        signs: Signs,
        numbers: &mut [f64; 4],
    ) -> bool {
        let (sum, is_small) = many_digits(simd, digits);
        let powers = [powers(simd, &INVERSES, places), powers(simd, &POWERS, places)];
        let (result, is_certain) = nearest_f64(simd, sum, powers);
        let result: f64x4<Best> = f64_with_sign(simd, result, signs).simd_into(simd);
        result.store_array(numbers);
        is_small & is_certain
    }
}

impl Number for Fraction {
    #[inline(always)]
    fn from_few(
        simd: Best,
        digits: Eights,
        places: [usize; 4],
        signs: Signs,
        numbers: &mut [Fraction; 4],
    ) -> bool {
        let mut all = [0.0; 4];
        let is_certain = f64::from_few(simd, digits, places, signs, &mut all);
        *numbers = [Fraction(all[0]), Fraction(all[1]), Fraction(all[2]), Fraction(all[3])];
        is_certain
    }

    #[inline(always)]
    fn from_many(
        simd: Best,
        digits: [Eights; 2],
        places: [usize; 4],
        signs: Signs,
        numbers: &mut [Fraction; 4],
    ) -> bool {
        let mut all = [0.0; 4];
        let is_certain = f64::from_many(simd, digits, places, signs, &mut all);
        *numbers = [Fraction(all[0]), Fraction(all[1]), Fraction(all[2]), Fraction(all[3])];
        is_certain & places.iter().all(|&places| places != 32)
    }
}

impl Number for f32 {
    #[inline(always)]
    fn from_few(
        simd: Best,
        digits: Eights,
        places: [usize; 4],
        signs: Signs,
        numbers: &mut [f32; 4],
    ) -> bool {
        let sum = float(simd, few_whole(simd, digits));
        let (result, is_certain) = nearest_f32(simd, sum, powers(simd, &INVERSES, places));
        let result: f32x4<Best> = f32_with_sign(simd, result, signs).simd_into(simd);
        result.store_array(numbers);
        is_certain
    }

    #[inline(always)]
    fn from_many(
        simd: Best,
        digits: [Eights; 2],
        places: [usize; 4],
        signs: Signs,
        numbers: &mut [f32; 4],
    ) -> bool {
        let (sum, is_small) = many_digits(simd, digits);
        let (result, is_certain) = nearest_f32(simd, sum[0], powers(simd, &INVERSES, places));
        let result: f32x4<Best> = f32_with_sign(simd, result, signs).simd_into(simd);
        result.store_array(numbers);
        is_small & is_certain
    }
}

impl Number for i64 {
    const WHOLE: bool = true;

    #[inline(always)]
    fn from_few(
        simd: Best,
        digits: Eights,
        _: [usize; 4],
        signs: Signs,
        numbers: &mut [i64; 4],
    ) -> bool {
        let (result, is_usual) = i64_with_sign(simd, few_whole(simd, digits), signs);
        let result: i64x4<Best> = result.simd_into(simd);
        result.store_array(numbers);
        is_usual
    }

    #[inline(always)]
    fn from_many(
        simd: Best,
        digits: [Eights; 2],
        places: [usize; 4],
        signs: Signs,
        numbers: &mut [i64; 4],
    ) -> bool {
        let (whole, is_small) = many_whole(simd, digits);
        let (result, is_usual) = i64_with_sign(simd, whole, signs);
        let result: i64x4<Best> = result.simd_into(simd);
        result.store_array(numbers);
        is_small & is_usual & places.iter().all(|&places| places == 32)
    }
}

/// Powers of ten, and one divided by them. Up to 10^22, they fit into a `f64` without
/// any rounding. Number 32 is for numbers without a point.
static POWERS: [f64; 64] = table(false);
static INVERSES: [f64; 64] = table(true);

const fn table(inverse: bool) -> [f64; 64] {
    let mut powers = [f64::NAN; 64];
    let (mut i, mut power) = (0, 1.0);
    while i <= 22 {
        powers[i] = if inverse { 1.0 / power } else { power };
        power *= 10.0;
        i += 1;
    }
    powers[32] = 1.0;
    powers
}

#[inline(always)]
fn powers(simd: Best, table: &[f64; 64], places: [usize; 4]) -> Doubles {
    let powers = places.map(
        #[inline(always)]
        |places| table[places % 64],
    );
    pack(simd, powers)
}
