//! Writing one float at a time.
//!
//! What has to be found is explained in `rows`: the only whole number that is close enough to
//! a float times some power of ten, or, if there is none, one more digit. For one float, the
//! steps cannot be mixed with those of others, so the fewer have to wait for each other, the
//! better. With whole numbers there are very few of them, and all are exact: a float is a
//! whole number with up to 53 bits, the powers of ten are ones with up to 47 (and a power of
//! two), and so one multiplication says it all, without any rounding.

use fearless_simd::prelude::*;
use fearless_simd::{u8x16, u64x2};

use crate::write::digits::{ROOM, THREE};
use crate::write::short::basic;
use crate::write::strings::part;
use crate::write::types::write_short;
use crate::write::{Gap, Out};

/// The exponents that this works for, as they are in the bits of a float: from 2^-16 up to all
/// numbers below 2^53.
const FIRST: usize = 1007;
const LAST: usize = 1075;

/// Writes any number, or `null` for those that JSON does not have. If `at` is not 0, the byte
/// before it has to be there already.
#[inline(always)]
pub(crate) fn write<O: Out>(number: f64, out: &mut O, mut at: usize) -> Result<usize, O::Full> {
    if at > 0 {
        let mut before = at - 1;
        let room = part(out.window(&mut before)?, 0);
        // It can be somewhere else now.
        at = before + 1;
        if let Some(len) = put(number, room) {
            return Ok(before + len);
        }
    }
    write_unusual(number, out, at)
}

#[cold]
#[inline(never)]
fn write_unusual<O: Out>(number: f64, out: &mut O, at: usize) -> Result<usize, O::Full> {
    if !number.is_finite() {
        return write_short(b"null", &Gap::NONE, out, at);
    }
    let mut buffer = zmij::Buffer::new();
    write_short(buffer.format_finite(number).as_bytes(), &Gap::NONE, out, at)
}

/// How to write numbers with some exponent.
#[derive(Clone, Copy)]
struct Scale {
    /// Numbers with 53 bits, moved up by 11 bits, are multiplied by this. The upper 64 bits
    /// of that are a whole number with up to 16 digits then, and the others come after a
    /// point.
    factor: u64,
    /// Where the first digit goes, not counting a sign.
    first: u8,
    /// This is 1 if the first digit is not needed when it is zero.
    can_skip: u8,
    /// How many digits there are from the second one to the point. If the point is before all
    /// of them, this is 16.
    point: u8,
    /// Where the text would end without any digits after the first one.
    end: u8,
    /// So many digits have to be there after the first one.
    least: u8,
}

static SCALES: [Scale; LAST - FIRST + 1] = {
    let none = Scale { factor: 0, first: 0, can_skip: 0, point: 0, end: 0, least: 0 };
    let mut scales = [none; LAST - FIRST + 1];
    let mut i = 0;
    while i <= LAST - FIRST {
        // Floats like this are so many powers of two smaller than a whole number.
        let bits = LAST - FIRST - i;
        // The largest number of places after the point for which whole numbers are still
        // further apart than floats, or just as far.
        let (mut places, mut power) = (0, 1u128);
        while power * 10 <= 1 << bits {
            power *= 10;
            places += 1;
        }
        // 10^places / 2^bits, and 53 more bits.
        let factor = (power << 53) >> bits;
        assert!(factor << bits == power << 53 && factor <= 1 << 53 && factor > (1 << 53) / 10);
        let mut scale = Scale { factor: factor as u64, ..none };
        // There is one digit more than there are places. All in all, it is up to 17.
        if places < 16 {
            // 12.3456, or 0.123456
            let point = 15 - places;
            scale.can_skip = (point > 0) as u8;
            scale.point = point as u8;
            scale.end = 2;
            scale.least = point as u8 + 1;
        } else {
            // 0.00123456
            scale.first = places as u8 - 14;
            scale.point = 16;
            scale.end = scale.first + 1;
        }
        scales[i] = scale;
        i += 1;
    }
    scales
};

/// For each number of digits before a point: these digits, and then the point.
#[repr(align(32))]
struct Point {
    before: [u8; 16],
    point: [u8; 16],
}

static POINTS: [Point; 32] = {
    let mut points = [const { Point { before: [0xFF; 16], point: [0; 16] } }; 32];
    let mut i = 0;
    while i < 16 {
        points[i].point[i] = b'.';
        let mut k = i;
        while k < 16 {
            points[i].before[k] = 0;
            k += 1;
        }
        i += 1;
    }
    points
};

/// The upper and the lower half of a product.
#[inline(always)]
fn multiply(a: u64, b: u64) -> (u64, u64) {
    let product = a as u128 * b as u128;
    ((product >> 64) as u64, product as u64)
}

/// Writes a number to the room after its first byte, and returns where it ends. If it is zero,
/// very large or very small, there is nothing in the room then, and this returns `None`.
#[inline(always)]
pub(super) fn put(number: f64, room: &mut [u8; ROOM]) -> Option<usize> {
    let bits = number.to_bits();
    let scale = SCALES.get(((bits >> 52) as usize & 0x7FF).wrapping_sub(FIRST))?;
    let start = 1 + (bits >> 63) as usize;

    // Multiply the number, and look if a whole number is closer to the result than half of what
    // it would be to the next float. That can never be exactly the same.
    let (whole, rest) = multiply(bits << 11 | 1 << 63, scale.factor);
    let half = scale.factor << 10;
    let (_, is_above) = rest.overflowing_add(half);
    let whole = whole + is_above as u64;
    // If not, it takes one more digit, the closest one. The only ones that are in the middle
    // between two digits are 2.5 and 7.5, and then it has to be the even one.
    const TWENTIETH: u64 = u64::MAX / 20;
    let (last, _) = multiply(rest.wrapping_add(TWENTIETH + (rest >> 63)), 10);
    let last = if is_above | (rest < half) { 0 } else { last };

    // Now this is a fraction, a very little more than the number divided by 10^16. All that is
    // left after multiplying it by a power of ten is digits that come later.
    const TENTHS: u64 = ((1 << 117) / 10u128.pow(16)) as u64 + 1;
    let fraction = multiply(whole << 11, TENTHS).0 + 1;
    let (first, after_first) = multiply(fraction, 10);
    let three = |after: u64| THREE[multiply(after, 1000).0 as usize] as u64;
    let after = |power: u32| fraction.wrapping_mul(10u64.pow(power));
    let middle = three(after(7));
    let digits = [
        three(after_first) | three(after(4)) << 24 | middle << 48,
        middle >> 16 | three(after(10)) << 8 | three(after(13)) << 32 | (last + b'0' as u64) << 56,
    ];

    // How many digits there are up to the last one that is not zero.
    let [a, b] = digits.map(|digits| 2 * (digits ^ u64::from_ne_bytes([b'0'; 8])) + 1);
    let used = if b > 1 { 64 + 7 + b.ilog2() } else { 7 + a.ilog2() } as usize / 8;

    // Make room for the point.
    let simd = basic();
    let digits: u8x16<_> = u64x2::load_array(simd, digits).bitcast();
    let Point { before, point } = &POINTS[scale.point as usize % 32];
    let before = digits & u8x16::load_array_ref(simd, before);
    let after = u8x16::splat(simd, 0).slide::<15>(digits ^ before);
    let text = before | after | u8x16::load_array_ref(simd, point);

    let is_skipped = scale.can_skip as usize & (whole < 10u64.pow(15)) as usize;
    let place = start + scale.first as usize - is_skipped;
    let before = room[0];
    *part(room, start) = *b"0.000000";
    room[place] = b'0' + first as u8;
    text.store_array(part(room, place + 1));
    room[place + 17] = b'0' + last as u8;
    // A zero that is not needed is where the sign or the byte before the number should be.
    room[start - 1] = b'-';
    room[0] = before;
    Some(start + scale.end as usize - is_skipped + used.max(scale.least as usize))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(number: f64) {
        let mut room = [0xEE; ROOM];
        room[0] = b'?';
        let end = put(number, &mut room);
        let is_usual = (FIRST..=LAST).contains(&((number.to_bits() >> 52) as usize & 0x7FF));
        assert_eq!(end.is_some(), is_usual, "{number:?}");
        if let Some(end) = end {
            let text = str::from_utf8(&room[1..end]).unwrap();
            assert_eq!(text, zmij::Buffer::new().format_finite(number), "{number:?}");
            assert_eq!(room[0], b'?');
        }
    }

    fn check_around(number: f64) {
        for number in [number, number.next_up(), number.next_down()] {
            check(number);
            check(-number);
        }
    }

    #[test]
    fn numbers_are_written_right() {
        for number in [0.0, f64::MAX, f64::MIN_POSITIVE, 1e300, 5e-324, 1.0, 0.1, 0.3, 123.456] {
            check_around(number);
        }
        for i in 0..64 {
            check_around(2f64.powi(i));
            check_around(2f64.powi(-i));
        }
        for i in 0..23 {
            let power = 10f64.powi(i);
            for digit in 1..100 {
                check_around(power * digit as f64);
                check_around(digit as f64 / power);
            }
        }
        // Those that are in the middle between two digits.
        for i in 0..1000 {
            for base in [2f64.powi(49), 2f64.powi(50), 2f64.powi(51)] {
                check(base + i as f64 / 8.0);
            }
        }
        for i in 0..200_000 {
            check(i as f64 / 100.0);
            check(i as f64 / 1000.0 + 1_000_000.0);
        }
    }

    #[test]
    fn random_numbers_are_written_right() {
        let rounds: u64 =
            std::env::var("BOLTJSON_ROUNDS").map_or(1, |rounds| rounds.parse().unwrap());
        let mut n = 1u64;
        let mut next = || {
            n = n.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            n ^ n >> 32
        };
        for _ in 0..rounds * 300_000 {
            // Any bits, but with an exponent that is right for this.
            let (exponent, others) = (FIRST as u64 + next() % 69, next() & !(0x7FF << 52));
            check(f64::from_bits(others | exponent << 52));
            // The same with many bits that are zero.
            check(f64::from_bits(others & u64::MAX << (next() % 53) | exponent << 52));
            // Numbers with few digits, and those next to them.
            let digits = next() % 10u64.pow(1 + (next() % 17) as u32);
            check_around(digits as f64 / 10f64.powi((next() % 20) as i32));
        }
    }
}
