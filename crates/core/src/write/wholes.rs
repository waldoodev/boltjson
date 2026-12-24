//! Writing lists of whole numbers, and of `true` and `false`.
//!
//! One by one, each of them would have to ask for room again, and to write what comes before it.
//! Here, there is room for many of them at once, and the comma before each one is a part of the
//! same few bytes.

use crate::simd::Simd;
use crate::write::Out;
use crate::write::digits::{FRONT, ROOM, THREE, put_number};
use crate::write::strings::part;

/// How many values are written at once.
const CHUNK: usize = 64;

/// No number takes more bytes than this, with the comma before it.
const MOST: usize = 21;

/// Goes through some values, up to `CHUNK` at once. `write` gets the room for them and returns how
/// much of it was used. It writes a comma before each of them, and `spare` is how many bytes it
/// needs after the last one.
///
/// The brackets of the list are not a part of that, but the one at its start, or a comma to go on
/// with a list, has to be right before `at`. That is where the first comma goes for a moment.
#[inline(always)]
fn write_chunks<T, O: Out>(
    values: &[T],
    most: usize,
    spare: usize,
    out: &mut O,
    mut at: usize,
    write: impl Fn(&[T], &mut [u8]) -> usize,
) -> Result<usize, O::Full> {
    at -= 1;
    for (i, values) in values.chunks(CHUNK).enumerate() {
        let room = out.long_window(&mut at, values.len() * most + spare)?;
        let before = room[0];
        at += write(values, room);
        if i == 0 {
            room[0] = before;
        }
    }
    Ok(at)
}

/// A type for whole numbers.
pub(super) trait Whole: Copy {
    /// If there can be a minus sign.
    const SIGNED: bool;

    /// How large the number is, and if there is a minus sign.
    fn size(self) -> (u64, bool);

    /// Where the number is in `NEXT`. If it is not in there, this is larger than the table.
    fn place(self) -> u64;
}

/// Writes a number and returns where it ends.
#[inline(always)]
pub(super) fn put<S: Simd, T: Whole>(simd: S, number: T, room: &mut [u8], mut at: usize) -> usize {
    let (size, is_negative) = number.size();
    if T::SIGNED {
        // The number starts on top of the sign if there should be none. Nobody can guess that, so
        // it is faster not to ask.
        room[at] = b'-';
        at += is_negative as usize;
    }
    at + put_number(simd, size, part::<ROOM>(room, at))
}

/// Writes all numbers of a list that has some.
#[inline(never)]
pub(super) fn write_numbers<S: Simd, T: Whole, O: Out>(
    simd: S,
    numbers: &[T],
    out: &mut O,
    at: usize,
) -> Result<usize, O::Full> {
    simd.vectorize(
        #[inline(always)]
        || {
            write_chunks(
                numbers,
                MOST,
                ROOM,
                out,
                at,
                #[inline(always)]
                |numbers, room| {
                    let mut end = 0;
                    for &number in numbers {
                        end = put_next(simd, number, room, end);
                    }
                    end
                },
            )
        },
    )
}

/// Writes a comma and a number, and returns where it ends.
#[inline(always)]
fn put_next<S: Simd, T: Whole>(simd: S, number: T, room: &mut [u8], at: usize) -> usize {
    // Nobody can guess the sign, but the table knows both.
    if let Some(text) = usize::try_from(number.place()).ok().and_then(|place| NEXT.get(place)) {
        *part(room, at) = text.to_le_bytes();
        return at + (text >> 56) as usize;
    }
    let (size, is_negative) = number.size();
    if size < 1_000_000 {
        let (front, last) = (size as usize / 1000, size as usize % 1000);
        let text = NEXT[if is_negative { ZERO - front } else { ZERO + front }];
        *part(room, at) = text.to_le_bytes();
        let at = at + (text >> 56) as usize;
        *part(room, at) = THREE[last].to_le_bytes();
        return at + 3;
    }
    room[at] = b',';
    put(simd, number, room, at + 1)
}

/// The numbers from -999 to 999 as text, with a comma before each one. The highest byte says how
/// long that is.
static NEXT: [u64; 2 * ZERO + 1] = {
    let mut table = [0; _];
    let mut n = 0;
    while n <= ZERO {
        let (text, len) = (FRONT[n] as u64 & 0xFF_FFFF, FRONT[n] as u64 >> 24);
        table[ZERO - n] = b',' as u64 | (b'-' as u64) << 8 | text << 16 | (len + 2) << 56;
        // This comes last, because there is no sign before 0.
        table[ZERO + n] = b',' as u64 | text << 8 | (len + 1) << 56;
        n += 1;
    }
    table
};

/// Where 0 is in there.
pub(super) const ZERO: usize = 999;

/// All lists of four of them, with a comma before each one. The last byte says how long it is.
static FOUR: [[u8; 32]; 16] = {
    let mut lists = [[0; 32]; 16];
    let mut i = 0;
    while i < lists.len() {
        let (mut len, mut k) = (0, 0);
        while k < 4 {
            let text: &[u8] = if i >> k & 1 == 1 { b",true" } else { b",false" };
            let mut j = 0;
            while j < text.len() {
                lists[i][len + j] = text[j];
                j += 1;
            }
            len += text.len();
            k += 1;
        }
        lists[i][31] = len as u8;
        i += 1;
    }
    lists
};

/// Writes all of a list that has some.
#[inline(never)]
pub(super) fn write_flags<O: Out>(
    flags: &[bool],
    out: &mut O,
    at: usize,
) -> Result<usize, O::Full> {
    write_chunks(
        flags,
        ",false".len(),
        FOUR[0].len(),
        out,
        at,
        #[inline(always)]
        |flags, room| {
            let mut end = 0;
            let (fours, rest) = flags.as_chunks();
            for &[a, b, c, d] in fours {
                let i = a as usize | (b as usize) << 1 | (c as usize) << 2 | (d as usize) << 3;
                let text = &FOUR[i];
                *part(room, end) = *text;
                end += text[31] as usize;
            }
            for &flag in rest {
                *part(room, end) = if flag { *b",true\0\0\0" } else { *b",false\0\0" };
                end += 6 - flag as usize;
            }
            end
        },
    )
}
