//! Writing values that only another language knows how to go through.

use std::convert::Infallible;

use crate::simd::{Simd, level, with_simd};
use crate::write::digits::{FRONT, ROOM, put_number, put_up_to_nine};
use crate::write::strings::part;
use crate::write::{Out, Sink, Stage, Staged, floats, rows};

/// Goes through a value of another language and writes all that is in it.
pub trait Walker {
    /// Writes the value to the start of `out` and returns where it ends, or `None` if that
    /// did not work.
    fn walk<S: Simd, O: Out<Full = Infallible>>(self, simd: S, out: &mut O) -> Option<usize>;
}

/// Writes a value. Returns the end of the text, everything before that is in `sink` already.
pub fn write<'a>(
    walker: impl Walker,
    stage: &'a mut Stage,
    sink: &mut impl Sink,
) -> Option<&'a [u8]> {
    let out = &mut Staged { stage, sink };
    let end = with_simd!(level(), simd => walker.walk(simd, out))?;
    Some(&stage.room.0[..end])
}

/// Whole numbers up to this one are written by `write_small`.
pub const SMALL: i64 = 999_999_999;

/// Writes a whole number from `-SMALL` to `SMALL`. This is little code without any vectors, so
/// it can be a part of a function that does a lot of other things as well.
#[inline(always)]
pub fn write_small<O: Out>(number: i64, out: &mut O, mut at: usize) -> Result<usize, O::Full> {
    let room = out.window(&mut at)?;
    // The number starts on top of the sign if there should be none.
    room[0] = b'-';
    let start = (number < 0) as usize;
    let size = number.unsigned_abs() as u32;
    Ok(at + start + put_up_to_nine(size, part::<ROOM>(room, start)))
}

/// Room for a single value that has no others inside, and one more byte before it. All functions
/// that get this write the value to `room[1..]` and return where it ends.
pub type Room = [u8; 1024];

/// Writes a whole number of this size, or returns `None` if it is larger than `SMALL`.
#[inline(always)]
pub fn put_small(size: u64, is_negative: bool, room: &mut Room) -> Option<usize> {
    if size > SMALL as u64 {
        return None;
    }
    // The number starts on top of the sign if there should be none.
    room[1] = b'-';
    let start = 1 + is_negative as usize;
    Some(start + put_up_to_nine(size as u32, part::<ROOM>(room, start)))
}

/// The same for any size.
#[inline(never)]
pub fn put_whole<S: Simd>(simd: S, size: u64, is_negative: bool, room: &mut Room) -> usize {
    simd.vectorize(
        #[inline(always)]
        || {
            room[1] = b'-';
            let start = 1 + is_negative as usize;
            start + put_number(simd, size, part::<ROOM>(room, start))
        },
    )
}

/// Writes a float, or returns `None` if that takes more than the usual way.
#[inline(never)]
pub fn put_float(number: f64, room: &mut Room) -> Option<usize> {
    if number == 0.0 {
        let is_negative = number.is_sign_negative();
        *part(room, 1) = if is_negative { *b"-0.0" } else { *b"0.0\0" };
        return Some(4 + is_negative as usize);
    }
    floats::put(number, part(room, 0))
}

/// Writes a number below 1000 to the start of the room, and returns how many digits it has.
#[inline(always)]
pub fn put_tiny(number: usize, room: &mut [u8; 4]) -> usize {
    let text = FRONT[number];
    *room = text.to_le_bytes();
    (text >> 24) as usize
}

/// Writes a float, or `null` if there is no JSON for it.
#[inline(always)]
pub fn write_float<O: Out>(number: f64, out: &mut O, at: usize) -> Result<usize, O::Full> {
    floats::write(number, out, at)
}

/// Whole numbers up to this one are the same as a `f64`.
pub const LARGEST_WHOLE: u64 = (1 << 53) - 1;

/// If `write_numbers` works on this kind of processor.
#[inline(always)]
pub fn has_numbers<S: Simd>(simd: S) -> bool {
    #[cfg(target_arch = "x86_64")]
    return simd.level().as_avx2().is_some();
    #[cfg(not(target_arch = "x86_64"))]
    return {
        let _ = simd;
        false
    };
}

/// Writes many numbers at once, or rows with `row` numbers each if that is not 0. Before them
/// comes this one byte: a bracket for the first ones of a list, or a comma for others. There
/// is nothing after the last one.
///
/// For those that are whole numbers in the other language, `cuts` contains 2 at the same
/// place, for all others it contains 0. It is empty if there are no whole numbers.
#[inline(always)]
pub fn write_numbers<S: Simd, O: Out>(
    simd: S,
    numbers: &[f64],
    cuts: &[u8],
    row: usize,
    before: u8,
    out: &mut O,
    mut at: usize,
) -> Result<usize, O::Full> {
    out.window(&mut at)?[0] = before;
    rows::write_many(simd, numbers, cuts, row, out, at + 1).expect("`has_numbers` was true")
}

#[cfg(test)]
mod tests {
    use fearless_simd::Level;

    use super::*;
    use crate::simd::with_simd;

    fn text(room: &[u8], end: usize) -> &str {
        str::from_utf8(&room[1..end]).unwrap()
    }

    fn check_whole(size: u64, is_negative: bool) {
        let right = if is_negative { format!("-{size}") } else { size.to_string() };
        let mut room = [0xEE; 1024];
        let end = put_small(size, is_negative, &mut room);
        assert_eq!(end.is_some(), size <= SMALL as u64, "{right}");
        if let Some(end) = end {
            assert_eq!(text(&room, end), right);
        }
        for level in [Level::new(), Level::baseline()] {
            let end = with_simd!(level, simd => put_whole(simd, size, is_negative, &mut room));
            assert_eq!(text(&room, end), right);
        }
        assert_eq!(room[0], 0xEE);
    }

    #[test]
    fn whole_numbers() {
        for number in 0..1000 {
            let mut room = [0xEE; 4];
            let len = put_tiny(number, &mut room);
            assert_eq!(str::from_utf8(&room[..len]).unwrap(), number.to_string());
        }
        for power in (0..20).map(|k| 10u64.pow(k)).chain((0..64).map(|k| 1 << k)) {
            for size in (0..5).flat_map(|i| [power.wrapping_sub(i), power.wrapping_add(i)]) {
                check_whole(size, false);
                check_whole(size, size > 0);
            }
        }
        let mut n = 1u64;
        for _ in 0..100_000 {
            n = n.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            check_whole(n >> (n >> 58), n & 1 != 0);
        }
    }

    #[test]
    fn floats_or_nothing() {
        let usual = [0.0, 1.0, 0.1, 1.5, 100.0, 123.456, 1e15, 0.001];
        let odd = [f64::MAX, f64::MIN_POSITIVE, 5e-324, 1e300, 1e-300];
        for number in usual.iter().chain(&odd).flat_map(|&number| [number, -number]) {
            let mut room = [0xEE; 1024];
            let end = put_float(number, &mut room);
            assert!(end.is_some() || odd.contains(&number.abs()), "{number:?}");
            if let Some(end) = end {
                assert_eq!(text(&room, end), serde_json::to_string(&number).unwrap());
            }
            assert_eq!(room[0], 0xEE);
        }
        for number in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(put_float(number, &mut [0; 1024]), None);
        }
    }
}
