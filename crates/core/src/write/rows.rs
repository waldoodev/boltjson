//! Writing lists of floats: coordinates, measurements, and the vectors that language
//! models turn texts into.
//!
//! A float stands for all numbers that are closer to it than to any other float. The one
//! with the fewest digits gets written, and out of several with so few, the closest one.
//! To find it, the float is multiplied by a power of ten, one for which whole numbers are
//! a little further apart than floats are. So there is at most one whole number that is
//! close enough. If there is one, these are the digits, except for the zeros at the end.
//! If there is none, it takes exactly one more digit.
//!
//! None of this ever has to guess, because all steps either are exact or round only once.
//! That is only possible because very large and very small numbers are left to another
//! way. Most of them have an exponent anyway.
//!
//! Each step has to wait for the one before, so it is done for many numbers before the
//! next one starts. Then there is always something to do.

use crate::simd::{Best, Simd, best};
use crate::write::Out;
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
use crate::write::eights::Eight;
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
use others::Eight;

/// How many numbers are written at once.
pub(super) const CHUNK: usize = 64;

/// No number takes more bytes than this, with all that comes before and after it.
const MOST: usize = 28;

/// How much of the room after the last number can be written to.
const SPARE: usize = 384;

/// Floats that are written this way. As these functions are not generic, there is no code
/// for them in the programs that use this library.
pub(crate) trait Many: Sized {
    /// Writes up to `CHUNK` numbers, each of them with a comma before it. If there are rows,
    /// there is a bracket instead for the first one of each, and `],` after the last one.
    fn write(
        simd: Best,
        numbers: &[Self],
        cuts: &[u8],
        work: &mut [Eight; CHUNK / 8],
        row: &mut Row,
        room: &mut [u8],
    ) -> usize;
}

/// Where the numbers are in their row.
#[cfg_attr(not(any(target_arch = "x86_64", target_arch = "aarch64")), expect(dead_code))]
pub(crate) struct Row {
    /// How many numbers each one has, or 0 if there are no rows.
    pub(super) len: usize,
    /// How many of them are left in this one. If there are no rows, it never ends.
    pub(super) left: usize,
}

/// Memory for numbers on their way to be text. It is only there if it is needed.
#[derive(Default)]
pub struct Work {
    eights: Option<Box<[Eight; CHUNK / 8]>>,
}

impl Work {
    pub(crate) const NONE: Work = Work { eights: None };
}

/// Writes a list of numbers that has some, or of rows with `row` numbers each if that is
/// not 0. The brackets of the list itself are not a part of that, but the one at its start,
/// or a comma to go on with a list, has to be right before `at`. Returns `None` if there is
/// no faster way than one by one.
///
/// If there are `cuts`, they say how many characters at the end of each number to leave away.
/// Other languages have both kinds of numbers in one list, and then the ones without a point
/// need no `.0`.
#[inline(always)]
pub(crate) fn write_many<F: Many, S: Simd, O: Out>(
    simd: S,
    numbers: &[F],
    cuts: &[u8],
    row: usize,
    out: &mut O,
    at: usize,
) -> Option<Result<usize, O::Full>> {
    Some(write_chunks(best(simd)?, numbers, cuts, row, out, at))
}

#[inline(never)]
fn write_chunks<F: Many, O: Out>(
    simd: Best,
    numbers: &[F],
    cuts: &[u8],
    row: usize,
    out: &mut O,
    mut at: usize,
) -> Result<usize, O::Full> {
    let mut place = Row { len: row, left: if row == 0 { usize::MAX } else { row } };
    // Without rows, the comma before the first number is where the bracket of the list is.
    if row == 0 {
        at -= 1;
    }
    let mut cuts = cuts.chunks(CHUNK);
    for (i, part) in numbers.chunks(CHUNK).enumerate() {
        let cuts = cuts.next().unwrap_or_default();
        let (room, work) = out.window_and_work(&mut at, part.len() * MOST + SPARE)?;
        let eights = work.eights.get_or_insert_with(|| Box::new([Eight::NONE; CHUNK / 8]));
        // The bracket of the list, or a comma if these are not its first numbers.
        let before = room[0];
        at += F::write(simd, part, cuts, eights, &mut place, room);
        if i == 0 && row == 0 {
            room[0] = before;
        }
    }
    // There is no other row after the last one, so there is no comma either.
    Ok(if row == 0 { at } else { at - 1 })
}

/// On other processors, numbers are written one by one.
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
mod others {
    use crate::simd::Best;
    use crate::write::rows::{CHUNK, Many, Row};

    #[derive(Clone, Copy)]
    pub(crate) struct Eight;

    impl Eight {
        pub(crate) const NONE: Eight = Eight;
    }

    macro_rules! many {
        ($($type:ty)+) => { $(
            impl Many for $type {
                fn write(
                    simd: Best,
                    _: &[$type],
                    _: &[u8],
                    _: &mut [Eight; CHUNK / 8],
                    _: &mut Row,
                    _: &mut [u8],
                ) -> usize {
                    match simd {}
                }
            }
        )+ };
    }

    many!(f64 f32);
}
