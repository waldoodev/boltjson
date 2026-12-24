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
use crate::simd::{Best, Simd, best, bits64};

/// Where numbers go. Returns `false` if they do not fit into the type that is asked
/// for. Then none of them is taken.
pub(crate) type Keep<'a, F> = &'a mut dyn FnMut(&[F]) -> bool;

/// Numbers that are read this way: `f64`, `f32`, and `i64` for all whole numbers.
///
/// These functions are not generic, so there is no code for them in the programs that
/// use this library, and nothing to wait for when those are built.
pub(crate) trait Many: Sized {
    /// Reads numbers from a list. The next one is at `start`, and another one is right
    /// before it. Returns where the first one is that has not been taken.
    fn flat(simd: Best, text: &[u8], start: usize, keep: Keep<Self>) -> Option<usize>;
    /// The same for lists of lists with two numbers each.
    fn twos(simd: Best, text: &[u8], start: usize, keep: Keep<Self>) -> Option<usize>;
    fn threes(simd: Best, text: &[u8], start: usize, keep: Keep<Self>) -> Option<usize>;
    fn fours(simd: Best, text: &[u8], start: usize, keep: Keep<Self>) -> Option<usize>;
}

/// A number with a point or an exponent. This is for where whole numbers are something else.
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
                let marks = bits64(block.simd_eq(mark));
                let ends = bits64(block.simd_eq(b']'));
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
    if luck.tries(items.len())
        && let Some(simd) = best(reader.simd())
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
}

/// On other processors, numbers are read one by one.
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
mod others {
    use crate::read::rows::{Fraction, Keep, Many};
    use crate::simd::Best;

    macro_rules! many {
        ($($type:ty)+) => { $(
            impl Many for $type {
                many!(@ $type, flat twos threes fours);
            }
        )+ };
        (@ $type:ty, $($name:ident)+) => { $(
            fn $name(simd: Best, _: &[u8], _: usize, _: Keep<$type>) -> Option<usize> {
                match simd {}
            }
        )+ };
    }

    many!(f64 f32 i64 Fraction);
}
