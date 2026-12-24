//! Reading long lists of numbers: coordinates, measurements, tokens, and the vectors
//! that language models turn texts into.
//!
//! In such a list, the text between two numbers is always the same, so the commas tell
//! where the numbers are. There is no need to go through them one after the other: four
//! at a time are taken apart and turned into binary numbers. Whatever is not as usual
//! is left to the slower way: the last numbers of the list, large exponents, numbers
//! with very many digits, mistakes.

use fearless_simd::prelude::*;
use fearless_simd::u8x64;

use crate::read::reader::Reader;
use crate::simd::Simd;

/// Where numbers go. Returns `false` if they do not fit into the type that is asked
/// for. Then none of them is taken.
#[cfg(target_arch = "x86_64")]
pub(crate) type Keep<'a, F> = &'a mut dyn FnMut(&[F]) -> bool;

/// Numbers that are read this way: `f64`, `f32`, and `i64` for all whole numbers.
///
/// These functions are not generic, so there is no code for them in the programs that
/// use this library, and nothing to wait for when those are built.
pub(crate) trait Many: Sized {
    /// Reads numbers from a list. The next one is at `start`, and another one is right
    /// before it. Returns where the first one is that has not been taken.
    #[cfg(target_arch = "x86_64")]
    fn flat(simd: Avx2, text: &[u8], start: usize, keep: Keep<Self>) -> Option<usize>;
    /// The same for lists of lists with two numbers each.
    #[cfg(target_arch = "x86_64")]
    fn twos(simd: Avx2, text: &[u8], start: usize, keep: Keep<Self>) -> Option<usize>;
    #[cfg(target_arch = "x86_64")]
    fn threes(simd: Avx2, text: &[u8], start: usize, keep: Keep<Self>) -> Option<usize>;
    #[cfg(target_arch = "x86_64")]
    fn fours(simd: Avx2, text: &[u8], start: usize, keep: Keep<Self>) -> Option<usize>;
}

/// A number with a point or an exponent. This is for where whole numbers are something else.
#[cfg(target_arch = "x86_64")]
#[derive(Clone, Copy, Default)]
pub(crate) struct Fraction(pub(crate) f64);

/// When to try the fast way.
pub struct Luck {
    /// The list should have so many items by then.
    next: usize,
    /// How long to wait after the next failure.
    pause: usize,
}

impl Luck {
    /// `count` is how many items the last list of this kind had.
    pub(crate) fn new(count: usize) -> Luck {
        Luck { next: if count > 8 { 1 } else { 8 }, pause: 1 }
    }

    /// Is it time to try, with so many items in the list?
    #[inline(always)]
    pub(crate) fn tries(&self, count: usize) -> bool {
        count >= self.next
    }

    /// The list had `before` items, and now it has `after`.
    pub(crate) fn note(&mut self, before: usize, after: usize) {
        if after > before {
            // If this was the end of the list, there are two more items at most.
            *self = Luck { next: after + 2, pause: 1 };
        } else {
            *self = Luck { next: after + self.pause, pause: (2 * self.pause).min(256) };
        }
    }
}

/// Counts the items in the rest of a list of numbers, or of rows with so many numbers if
/// that is not 0. `text` starts with an item. If something is wrong with the list, the
/// result can be wrong too, but it is never more than there could be.
#[inline(never)]
pub(crate) fn count<S: Simd>(simd: S, text: &[u8], in_row: usize) -> usize {
    simd.vectorize(
        #[inline(always)]
        || {
            // Each number has a comma after it, or each row has a bracket at the start.
            let mark = if in_row == 0 { b',' } else { b'[' };
            let (blocks, rest) = text.as_chunks::<64>();
            let (mut count, mut is_inside) = ((in_row == 0) as usize, false);
            for (i, block) in blocks.iter().enumerate() {
                let block = u8x64::load_array_ref(simd, block);
                let marks = block.simd_eq(mark).to_bitmask();
                let ends = block.simd_eq(b']').to_bitmask();
                // This sets all bits from the start of a row up to its end. So the first
                // end that gets a bit does not belong to a row.
                let starts = if in_row == 0 { 0 } else { marks };
                let (rows, one) = ends.overflowing_sub(starts);
                let (rows, two) = rows.overflowing_sub(is_inside as u64);
                is_inside = one | two;
                let ends = ends & rows;
                if ends != 0 {
                    count += (marks & (ends ^ (ends - 1))).count_ones() as usize;
                    return count.min(64 * (i + 1) / (2 * in_row + 2) + 1);
                }
                count += marks.count_ones() as usize;
            }
            count += rest.iter().filter(|&&b| b == mark).count();
            count.min(text.len() / (2 * in_row + 2) + 1)
        },
    )
}

/// Reads numbers from a list, or rows of `N` numbers if that is not 0. The reader is at
/// the start of an item. `keep` adds numbers to the list.
#[inline(always)]
pub(crate) fn read_more<S: Simd, F: Many, T, const N: usize>(
    reader: &mut Reader<S>,
    items: &mut Vec<T>,
    luck: &mut Luck,
    keep: impl Fn(&mut Vec<T>, &[F]) -> bool,
) {
    #[cfg(target_arch = "x86_64")]
    if luck.tries(items.len())
        && let Some(simd) = reader.simd().level().as_avx2()
    {
        let read = match N {
            0 => F::flat,
            2 => F::twos,
            3 => F::threes,
            4 => F::fours,
            _ => return,
        };
        let (start, before) = (reader.position(), items.len());
        if reader.check_to(start)
            && let Some(end) = read(simd, reader.text(), start, &mut |numbers| keep(items, numbers))
        {
            // All of it was just numbers. After them, there can be more space than usual.
            reader.go_on_at(end);
            reader.space();
        }
        luck.note(before, items.len());
    }
    #[cfg(not(target_arch = "x86_64"))]
    let _ = (reader, items, luck, keep);
}

/// On other processors, numbers are read one by one for now.
#[cfg(not(target_arch = "x86_64"))]
mod others {
    use crate::read::rows::Many;

    impl Many for f64 {}
    impl Many for f32 {}
    impl Many for i64 {}
}

#[cfg(target_arch = "x86_64")]
use fearless_simd::x86::Avx2;

#[cfg(target_arch = "x86_64")]
mod avx2 {
    use core::arch::x86_64::*;
    use std::num::NonZeroU64;

    use fearless_simd::prelude::*;
    use fearless_simd::x86::Avx2;
    use fearless_simd::{f32x4, f64x4, i64x4, u8x16, u8x32, u8x64};

    use crate::read::floats::last;
    use crate::read::rows::{Fraction, Keep, Many};
    use crate::read::scan::scalar_ends;

    macro_rules! many {
        ($($type:ty)+) => { $(
            impl Many for $type {
                fn flat(simd: Avx2, text: &[u8], start: usize, keep: Keep<$type>) -> Option<usize> {
                    read::<$type, 0>(simd, text, start, keep)
                }
                fn twos(simd: Avx2, text: &[u8], start: usize, keep: Keep<$type>) -> Option<usize> {
                    read::<$type, 2>(simd, text, start, keep)
                }
                fn threes(simd: Avx2, text: &[u8], start: usize, keep: Keep<$type>) -> Option<usize> {
                    read::<$type, 3>(simd, text, start, keep)
                }
                fn fours(simd: Avx2, text: &[u8], start: usize, keep: Keep<$type>) -> Option<usize> {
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
        text: u8x32<Avx2>,
        /// All bits of the bytes that matter.
        used: u8x32<Avx2>,
        /// From the end of the number to the comma, and from there to the next number.
        before: usize,
        after: usize,
    }

    impl Gap {
        /// Finds out what is between the number that ends at `at` and the next one. There
        /// have to be `signs`, with white space around them. Also returns where it ends.
        #[inline(always)]
        fn new(simd: Avx2, text: &[u8], at: usize, signs: &[u8]) -> Option<(Gap, usize)> {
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
            simd: Avx2,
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
        simd: Avx2,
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
        simd: Avx2,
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
        simd: Avx2,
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
    fn load_two(
        simd: Avx2,
        window: &Window,
        a: usize,
        b: usize,
        back: usize,
    ) -> Option<u8x32<Avx2>> {
        let a = u8x16::load_array_ref(simd, window.get(a - back..)?.first_chunk()?);
        let b = u8x16::load_array_ref(simd, window.get(b - back..)?.first_chunk()?);
        Some(a.combine(b))
    }

    /// Reads four numbers that are simple: with up to 16 characters besides the minus, and
    /// all of them with a point, or none if these are whole numbers. The first one is
    /// number `i` of a row, and it starts at `pos`. Returns where the next one starts.
    #[inline(always)]
    fn simple_ones<F: Number, const N: usize, const TIGHT: bool>(
        simd: Avx2,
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
            let ac_points = ac.simd_eq(b'.').to_bitmask() as u32;
            let bd_points = bd.simd_eq(b'.').to_bitmask() as u32;
            // There has to be a digit after the point.
            if (ac_points | bd_points) & 0x8000_8000 != 0 {
                return None;
            }
            let places = [ac_points << 16, bd_points << 16, ac_points, bd_points]
                .map(|points| points.leading_zeros() as usize);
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
        simd: Avx2,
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
        simd: Avx2,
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
        digits: __m256i,
        /// How many places the point has to move to the left.
        places: [usize; 2],
        /// The first four characters.
        heads: [i32; 2],
        /// Where the next number starts.
        next: usize,
    }

    #[inline(always)]
    fn take_pair<const N: usize, const TIGHT: bool, const RARE: bool>(
        simd: Avx2,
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
        simd: Avx2,
        window: &Window,
        start: usize,
        end: usize,
    ) -> Option<(u8x32<Avx2>, usize, i32)> {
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
        let points = text.simd_eq(b'.').to_bitmask() as u32;
        // There has to be a digit after the point.
        if points >> 31 != 0 {
            return None;
        }
        let places = points.leading_zeros() as usize;
        let has_point = places < len;
        let places = if has_point { places } else { 32 };
        let digits = without_point(simd, text, moved, last(simd, places))
            & last(simd, len - has_point as usize);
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
    fn find_commas(simd: Avx2, window: &Window) -> u64 {
        u8x64::from_slice(simd, &window[BACK..BACK + 64]).simd_eq(b',').to_bitmask()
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
        simd: Avx2,
        text: u8x32<Avx2>,
        moved: u8x32<Avx2>,
        fraction: u8x32<Avx2>,
    ) -> u8x32<Avx2> {
        ((text & fraction) | (moved & !fraction)) ^ u8x32::splat(simd, b'0')
    }

    /// Selects the last bytes of both halves, up to all 16 of each.
    #[inline(always)]
    fn last_two(simd: Avx2, a: usize, b: usize) -> u8x32<Avx2> {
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

    #[inline(always)]
    fn all_digits(simd: Avx2, digits: u8x32<Avx2>) -> bool {
        // This way, all values above 9 get the top bit.
        let marked = digits.saturating_add(0x80 - 10);
        movemask(simd, marked.into()) == 0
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
            simd: Avx2,
            digits: __m256i,
            places: [usize; 4],
            signs: __m128i,
            numbers: &mut [Self; 4],
        ) -> bool;

        /// The same for up to 24 digits. If there is no point, `places` can also be 32.
        fn from_many(
            simd: Avx2,
            digits: [__m256i; 2],
            places: [usize; 4],
            signs: __m128i,
            numbers: &mut [Self; 4],
        ) -> bool;
    }

    impl Number for f64 {
        #[inline(always)]
        fn from_few(
            simd: Avx2,
            digits: __m256i,
            places: [usize; 4],
            signs: __m128i,
            numbers: &mut [f64; 4],
        ) -> bool {
            // Both of them fit into a `f64`, so this is rounded only once.
            let result = divide(simd, few_whole(simd, digits), powers(simd, &POWERS, places));
            let result: f64x4<Avx2> = f64_with_sign(simd, result, signs).simd_into(simd);
            result.store_array(numbers);
            true
        }

        #[inline(always)]
        fn from_many(
            simd: Avx2,
            digits: [__m256i; 2],
            places: [usize; 4],
            signs: __m128i,
            numbers: &mut [f64; 4],
        ) -> bool {
            let (sum, is_small) = many_digits(simd, digits);
            let powers = [powers(simd, &INVERSES, places), powers(simd, &POWERS, places)];
            let (result, is_certain) = nearest_f64(simd, sum, powers);
            let result: f64x4<Avx2> = f64_with_sign(simd, result, signs).simd_into(simd);
            result.store_array(numbers);
            is_small & is_certain
        }
    }

    impl Number for Fraction {
        #[inline(always)]
        fn from_few(
            simd: Avx2,
            digits: __m256i,
            places: [usize; 4],
            signs: __m128i,
            numbers: &mut [Fraction; 4],
        ) -> bool {
            let mut all = [0.0; 4];
            let is_certain = f64::from_few(simd, digits, places, signs, &mut all);
            *numbers = [Fraction(all[0]), Fraction(all[1]), Fraction(all[2]), Fraction(all[3])];
            is_certain
        }

        #[inline(always)]
        fn from_many(
            simd: Avx2,
            digits: [__m256i; 2],
            places: [usize; 4],
            signs: __m128i,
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
            simd: Avx2,
            digits: __m256i,
            places: [usize; 4],
            signs: __m128i,
            numbers: &mut [f32; 4],
        ) -> bool {
            let sum = float(simd, few_whole(simd, digits));
            let (result, is_certain) = nearest_f32(simd, sum, powers(simd, &INVERSES, places));
            let result: f32x4<Avx2> = f32_with_sign(simd, result, signs).simd_into(simd);
            result.store_array(numbers);
            is_certain
        }

        #[inline(always)]
        fn from_many(
            simd: Avx2,
            digits: [__m256i; 2],
            places: [usize; 4],
            signs: __m128i,
            numbers: &mut [f32; 4],
        ) -> bool {
            let (sum, is_small) = many_digits(simd, digits);
            let (result, is_certain) = nearest_f32(simd, sum[0], powers(simd, &INVERSES, places));
            let result: f32x4<Avx2> = f32_with_sign(simd, result, signs).simd_into(simd);
            result.store_array(numbers);
            is_small & is_certain
        }
    }

    impl Number for i64 {
        const WHOLE: bool = true;

        #[inline(always)]
        fn from_few(
            simd: Avx2,
            digits: __m256i,
            _: [usize; 4],
            signs: __m128i,
            numbers: &mut [i64; 4],
        ) -> bool {
            let (result, is_usual) = i64_with_sign(simd, few_whole(simd, digits), signs);
            let result: i64x4<Avx2> = result.simd_into(simd);
            result.store_array(numbers);
            is_usual
        }

        #[inline(always)]
        fn from_many(
            simd: Avx2,
            digits: [__m256i; 2],
            places: [usize; 4],
            signs: __m128i,
            numbers: &mut [i64; 4],
        ) -> bool {
            let (whole, is_small) = many_whole(simd, digits);
            let (result, is_usual) = i64_with_sign(simd, whole, signs);
            let result: i64x4<Avx2> = result.simd_into(simd);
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
    fn powers(simd: Avx2, table: &[f64; 64], places: [usize; 4]) -> __m256d {
        let powers = places.map(
            #[inline(always)]
            |places| table[places % 64],
        );
        pack(simd, powers)
    }

    fearless_simd::kernel!(
        #[inline(always)]
        fn pack(token: Avx2, numbers: [f64; 4]) -> __m256d {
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
        fn is_zero(token: Avx2, bits: __m256i) -> bool {
            let _ = token;
            _mm256_testz_si256(bits, bits) == 1
        }
    );

    fearless_simd::kernel!(
        /// Looks at the first characters of four numbers, and sets all bits for those with a
        /// minus. After that, there has to be a digit, and if it is a zero, no other one may
        /// come after it.
        #[inline(always)]
        fn signs(token: Avx2, heads: [i32; 4]) -> Option<__m128i> {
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
        fn sign_bits(token: Avx2, signs: __m128i) -> usize {
            let _ = token;
            _mm_movemask_ps(_mm_castsi128_ps(signs)) as usize
        }
    );

    fearless_simd::kernel!(
        #[inline(always)]
        fn f64_with_sign(token: Avx2, numbers: __m256d, signs: __m128i) -> __m256d {
            let _ = token;
            let signs = _mm256_slli_epi64::<63>(_mm256_cvtepi32_epi64(signs));
            _mm256_xor_pd(numbers, _mm256_castsi256_pd(signs))
        }
    );

    fearless_simd::kernel!(
        #[inline(always)]
        fn f32_with_sign(token: Avx2, numbers: __m128, signs: __m128i) -> __m128 {
            let _ = token;
            _mm_xor_ps(numbers, _mm_castsi128_ps(_mm_slli_epi32::<31>(signs)))
        }
    );

    fearless_simd::kernel!(
        /// Returns `false` if there is a zero with a minus. Not all types can have that.
        #[inline(always)]
        fn i64_with_sign(token: Avx2, numbers: __m256i, signs: __m128i) -> (__m256i, bool) {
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
        fn tens(token: Avx2, one: __m256i, two: __m256i) -> __m256i {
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
        fn few_whole(token: Avx2, digits: __m256i) -> __m256i {
            let _ = token;
            let front = _mm256_mul_epu32(digits, _mm256_set1_epi64x(100_000_000));
            _mm256_add_epi64(front, _mm256_srli_epi64::<32>(digits))
        }
    );

    fearless_simd::kernel!(
        /// Turns whole numbers below 2^52 into `f64`. With the right bits in front of it,
        /// such a number is the same one plus 2^52.
        #[inline(always)]
        fn float(token: Avx2, numbers: __m256i) -> __m256d {
            let _ = token;
            let more = _mm256_set1_pd((1u64 << 52) as f64);
            _mm256_sub_pd(_mm256_or_pd(_mm256_castsi256_pd(numbers), more), more)
        }
    );

    fearless_simd::kernel!(
        #[inline(always)]
        fn divide(token: Avx2, numbers: __m256i, powers: __m256d) -> __m256d {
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
        fn many_digits(token: Avx2, digits: [__m256i; 2]) -> ([__m256d; 2], bool) {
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
        fn nearest_f64(token: Avx2, sum: [__m256d; 2], powers: [__m256d; 2]) -> (__m256d, bool) {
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
        fn nearest_f32(token: Avx2, sum: __m256d, inverse: __m256d) -> (__m128, bool) {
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
        fn many_whole(token: Avx2, digits: [__m256i; 2]) -> (__m256i, bool) {
            let ([high, low], is_small) = two_parts(token, digits, 921);
            let eight = _mm256_set1_epi64x(100_000_000);
            let top = _mm256_mul_epu32(_mm256_srli_epi64::<32>(high), eight);
            let rest = _mm256_add_epi64(_mm256_mul_epu32(high, eight), low);
            (_mm256_add_epi64(_mm256_slli_epi64::<32>(top), rest), is_small)
        }
    );
}
