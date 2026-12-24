//! Turning UTF-8 into other kinds of text.
//!
//! Many languages keep strings with the same number of bytes for each character. From UTF-16,
//! they can make one several times faster than from UTF-8. So for longer texts, it pays to do
//! the first half of the way here, with vectors.

use fearless_simd::prelude::*;
use fearless_simd::{i8x32, i16x16, u8x16, u8x32, u16x8, u16x16};

use crate::read::scan::high_bits;
use crate::simd::Simd;

/// A text that is not UTF-8 any more.
pub enum Wide<'t> {
    /// One byte for each character, because all of them are below U+0100. This is also known
    /// as Latin-1.
    Bytes(&'t [u8]),
    /// UTF-16 after a byte order mark. The two bytes are in the order that numbers have here.
    Pairs(&'t [u8]),
}

/// This is before the text.
const MARK: [u8; 2] = 0xFEFF_u16.to_ne_bytes();

/// So many bytes are looked at in one step. A character that starts in them can end after them.
const STEP: usize = 32;
const AHEAD: usize = STEP + 2;
/// How much room one step needs.
const ROOM: usize = 2 * STEP + 16;

/// For each choice of eight pairs of bytes, how to bring these to the front.
static PACK: [Order; 256] = {
    let mut orders = [Order([0; 16]); 256];
    let mut choice = 0;
    while choice < 256 {
        let (mut from, mut to) = (0, 0);
        while from < 8 {
            if choice >> from & 1 != 0 {
                orders[choice].0[to] = 2 * from as u8;
                orders[choice].0[to + 1] = 2 * from as u8 + 1;
                to += 2;
            }
            from += 1;
        }
        choice += 1;
    }
    orders
};

#[derive(Clone, Copy)]
#[repr(align(16))]
struct Order([u8; 16]);

/// One bit for each byte that is `least` or more. This has to be more than 0x80.
#[inline(always)]
fn at_least<S: Simd>(simd: S, bytes: u8x32<S>, least: u8) -> u32 {
    high_bits(bytes.saturating_sub(u8x32::splat(simd, least - 0x80)))
}

/// The UTF-16 units for the characters that start at each of 16 bytes. The next two bytes
/// after each of them are in `second` and `third`. Where no character starts, or one of four
/// bytes, this is nothing useful.
#[inline(always)]
fn units<S: Simd>(first: u16x16<S>, second: u16x16<S>, third: u16x16<S>) -> u16x16<S> {
    let low = second & 0x3F;
    let of_two = (first & 0x1F) << 6 | low;
    let of_three = first << 12 | low << 6 | third & 0x3F;
    let size: i16x16<S> = first.bitcast();
    let unit = size.simd_gt(0xDF).select(of_three, of_two);
    size.simd_lt(0x80).select(first, unit)
}

/// Writes those of eight units whose bits are set, and returns where the next ones belong.
#[inline(always)]
fn pack<S: Simd>(simd: S, units: u16x8<S>, choice: u32, room: &mut [u8; ROOM], to: usize) -> usize {
    let choice = choice as usize % 256;
    let order = u8x16::load_array_ref(simd, &PACK[choice].0);
    let packed = units.bitcast::<u8x16<S>>().swizzle_dyn_within_blocks(order);
    packed.store_slice(&mut room[to % (2 * STEP)..][..16]);
    to + 2 * choice.count_ones() as usize
}

/// The two units for a character of four bytes.
#[inline(always)]
fn two_units([a, b, c, d]: [u8; 4]) -> Option<[u8; 4]> {
    if a & 0xF8 != 0xF0 || [b, c, d].iter().any(|byte| byte & 0xC0 != 0x80) {
        return None;
    }
    let six = |byte: u8| byte as u32 & 0x3F;
    let code = (a as u32 & 7) << 18 | six(b) << 12 | six(c) << 6 | six(d);
    if !(0x1_0000..0x11_0000).contains(&code) {
        return None;
    }
    let [a, b] = (0xD7C0 + (code >> 10) as u16).to_ne_bytes();
    let [c, d] = (0xDC00 | (code & 0x3FF) as u16).to_ne_bytes();
    Some([a, b, c, d])
}

/// How many characters of two or three bytes start in here? The other number is not 0 if there
/// is one from U+0100 on.
#[inline(always)]
fn count<S: Simd>(simd: S, bytes: &[u8; STEP]) -> (u32, u32) {
    let bytes = u8x32::load_array_ref(simd, bytes);
    let starts = at_least(simd, bytes, 0xC0) & !at_least(simd, bytes, 0xF0);
    (starts.count_ones(), at_least(simd, bytes, 0xC4))
}

/// Is it worth it to go this way? If there are only a few characters that are not ASCII, the
/// usual one is as good, and for those of four bytes it is always better. But one byte for
/// each character is best.
#[inline(always)]
pub(crate) fn pays<S: Simd>(simd: S, text: &[u8]) -> bool {
    const FEW: u32 = 3;
    if S::SMALL {
        return false;
    }
    let (steps, rest) = text.as_chunks();
    let (mut starts, mut wide) = (0, 0);
    for bytes in steps {
        let found = count(simd, bytes);
        (starts, wide) = (starts + found.0, wide | found.1);
        if starts >= FEW {
            return true;
        }
    }
    // Some bytes are counted twice here. This is no exact science.
    if !rest.is_empty()
        && let Some(bytes) = text.last_chunk()
    {
        let found = count(simd, bytes);
        (starts, wide) = (starts + found.0, wide | found.1);
    }
    wide == 0 || starts >= FEW
}

/// What has been found out about a text so far.
struct Notes {
    /// Bits of everything that is wrong.
    wrong: u32,
    /// Bits of all that starts a character from U+0100 on.
    wide: u32,
    /// Bytes at the start of the next step that have to belong to a character before them.
    open: u64,
}

/// Turns the bytes whose bits are set in `inside` into units, if there are no characters of
/// four bytes in these. Returns how much room this has taken.
#[inline(always)]
fn step<S: Simd>(
    simd: S,
    bytes: &[u8; AHEAD],
    inside: u32,
    notes: &mut Notes,
    room: &mut [u8; ROOM],
) -> usize {
    let here = u8x32::from_slice(simd, &bytes[..STEP]);
    let count = inside.count_ones() as usize;
    let high = high_bits(here) & inside;
    if high == 0 {
        let (a, b) = here.widen();
        a.bitcast::<u8x32<S>>().store_slice(&mut room[..32]);
        b.bitcast::<u8x32<S>>().store_slice(&mut room[32..64]);
        notes.wrong |= notes.open as u32;
        notes.open = 0;
        return 2 * count;
    }
    let leads = at_least(simd, here, 0xC0) & inside;
    let threes = at_least(simd, here, 0xE0) & inside;
    notes.wide |= at_least(simd, here, 0xC4) & inside;
    // After the first byte of a character, there have to be one or two more. Everywhere
    // else, there must be none.
    let more = high & !leads;
    let expected = notes.open | (leads as u64) << 1 | (threes as u64) << 2;
    notes.wrong |= (expected as u32 & inside) ^ more;
    notes.open = expected >> count;
    // Some first bytes do not go with all others: these would be longer than needed, or
    // halves of characters.
    let second = u8x32::from_slice(simd, &bytes[1..STEP + 1]);
    let is_small = second.bitcast::<i8x32<S>>().simd_lt(-0x60);
    let too_long = (here & 0xFE).simd_eq(0xC0) | here.simd_eq(0xE0) & is_small;
    let halves = here.simd_eq(0xED) & !is_small;
    notes.wrong |= (too_long | halves).to_bitmask() as u32 & inside;

    let third = u8x32::from_slice(simd, &bytes[2..STEP + 2]);
    let [(a1, b1), (a2, b2), (a3, b3)] = [here.widen(), second.widen(), third.widen()];
    let ((a, b), (c, d)) = (units(a1, a2, a3).split(), units(b1, b2, b3).split());
    let choice = inside & !more;
    let mut len = pack(simd, a, choice, room, 0);
    len = pack(simd, b, choice >> 8, room, len);
    len = pack(simd, c, choice >> 16, room, len);
    pack(simd, d, choice >> 24, room, len)
}

/// Turns the text between two places into one of the other kinds, with room for it in `out`.
/// Returns `None` if it is not UTF-8, if there is no fast way on this processor, or if there is
/// not enough memory for it.
#[inline(always)]
pub(crate) fn widen<'o, S: Simd>(
    simd: S,
    text: &[u8],
    (start, end): (usize, usize),
    out: &'o mut Vec<u8>,
) -> Option<Wide<'o>> {
    if S::SMALL {
        return None;
    }
    let most = MARK.len() + 2 * (end - start) + ROOM;
    if out.len() < most {
        grow(out, most)?;
    }
    let out = out.as_mut_slice();
    out.get_mut(..2)?.copy_from_slice(&MARK);
    let all = text;
    let text = text.get(..end)?;
    let (mut at, mut to) = (start, MARK.len());
    let mut notes = Notes { wrong: 0, wide: 0, open: 0 };
    loop {
        // Most of it goes in full steps. It is known in advance where each of them starts, so
        // the processor can work on several at once.
        while let Some(bytes) = text.get(at..).and_then(|text| text.first_chunk::<AHEAD>()) {
            if at_least(simd, u8x32::from_slice(simd, &bytes[..STEP]), 0xF0) != 0 {
                break;
            }
            let room = out.get_mut(to..)?.first_chunk_mut()?;
            to += step(simd, bytes, u32::MAX, &mut notes, room);
            at += STEP;
        }
        if at >= end {
            break;
        }
        // This is the end of the text, or there is a character of four bytes.
        // There is mostly something after the text, and no need to know what it is.
        let last;
        let bytes: &[u8; AHEAD] = match all.get(at..).and_then(|all| all.first_chunk()) {
            Some(bytes) => bytes,
            None => {
                last = padded(text, at);
                &last
            }
        };
        let left = if end - at < STEP { (1 << (end - at)) - 1 } else { u32::MAX };
        let fours = at_least(simd, u8x32::from_slice(simd, &bytes[..STEP]), 0xF0) & left;
        let inside = left & fours.wrapping_sub(1) & !fours;
        let room = out.get_mut(to..)?.first_chunk_mut()?;
        to += step(simd, bytes, inside, &mut notes, room);
        at += inside.count_ones() as usize;
        if fours != 0 {
            notes.wide = 1;
            notes.wrong |= notes.open as u32;
            notes.open = 0;
            // They often come together.
            while text.get(at).is_some_and(|&byte| byte >= 0xF0) {
                let four = text.get(at..)?.first_chunk()?;
                out.get_mut(to..to + 4)?.copy_from_slice(&two_units(*four)?);
                (at, to) = (at + 4, to + 4);
            }
        }
    }
    if notes.wrong != 0 || notes.open != 0 {
        return None;
    }
    if notes.wide != 0 {
        return Some(Wide::Pairs(out.get(..to)?));
    }
    let len = (to - MARK.len()) / 2;
    narrow(simd, out, len);
    Some(Wide::Bytes(out.get(..len)?))
}

/// Leaves out the second byte of `len` units, which is always 0. All else comes to the front.
#[inline(always)]
fn narrow<S: Simd>(simd: S, text: &mut [u8], len: usize) {
    let mut at = 0;
    while at < len {
        let from = MARK.len() + 2 * at;
        let Some(units) = text.get(from..).and_then(|text| text.first_chunk::<64>()) else {
            return;
        };
        let a: u16x16<S> = u8x32::from_slice(simd, &units[..32]).bitcast();
        let b: u16x16<S> = u8x32::from_slice(simd, &units[32..]).bitcast();
        if let Some(to) = text.get_mut(at..at + 32) {
            a.narrow(b).store_slice(to);
        }
        at += 32;
    }
}

#[cold]
#[inline(never)]
fn grow(out: &mut Vec<u8>, most: usize) -> Option<()> {
    let size = most.checked_next_power_of_two()?;
    out.try_reserve_exact(size - out.len()).ok()?;
    out.resize(size, 0);
    Some(())
}

/// The last bytes of the text with zeros after them.
#[cold]
fn padded(text: &[u8], at: usize) -> [u8; AHEAD] {
    let mut last = [0; AHEAD];
    let rest = text.get(at..).unwrap_or_default();
    let len = rest.len().min(AHEAD);
    last[..len].copy_from_slice(&rest[..len]);
    last
}

#[cfg(test)]
mod tests {
    use fearless_simd::Level;

    use super::*;
    use crate::simd::with_simd;

    /// Turns the text into UTF-16 in the usual way.
    fn usual(text: &str) -> Vec<u8> {
        let units = std::iter::once(0xFEFF).chain(text.encode_utf16());
        units.flat_map(u16::to_ne_bytes).collect()
    }

    /// Does it come out right, whatever is before and after it?
    #[track_caller]
    fn check(text: &[u8], out: &mut Vec<u8>) {
        let right = str::from_utf8(text).ok();
        let around: [(&[u8], &[u8]); 5] = [
            (b"", b""),
            (b"\"", b"\""),
            (b"\xC3", b"\xA9"),
            (b"\xF0\x9F\x98", b"\x80\"\x80\x80\xF0"),
            (b"", "\", \"ąść→😀ąść→😀ąść→😀ąść→😀ąść→😀\"".as_bytes()),
        ];
        for (before, after) in around {
            let all = [before, text, after].concat();
            let place = (before.len(), before.len() + text.len());
            let level = Level::new();
            let wide = with_simd!(level, simd => widen(simd, &all, place, out));
            let level_has_it = with_simd!(level, simd => is_large(simd));
            match (wide, right) {
                (None, None) => {}
                (None, Some(_)) => assert!(!level_has_it, "{text:X?}"),
                (Some(_), None) => panic!("this is not UTF-8: {text:X?}"),
                (Some(Wide::Bytes(bytes)), Some(text)) => {
                    assert!(text.chars().eq(bytes.iter().map(|&byte| byte as char)), "{text:?}");
                }
                (Some(Wide::Pairs(pairs)), Some(text)) => {
                    assert_eq!(pairs, usual(text), "{text:?}");
                    assert!(text.chars().any(|c| c > '\u{FF}'), "{text:?}");
                }
            }
        }
    }

    fn is_large<S: Simd>(_: S) -> bool {
        !S::SMALL
    }

    #[test]
    fn all_characters_come_out_right() {
        let mut out = Vec::new();
        for (i, c) in ('\0'..=char::MAX).enumerate() {
            // This is too much for a build that is not optimized.
            let edge = (c as u32).trailing_zeros() >= 6 || (c as u32).trailing_ones() >= 6;
            if cfg!(debug_assertions) && !edge && i % 97 != 0 {
                continue;
            }
            let text = ["x".repeat(i % 41), c.to_string(), "é".repeat(i % 3)].concat();
            check(text.as_bytes(), &mut out);
        }
    }

    #[test]
    fn texts_of_all_lengths_come_out_right() {
        let mut out = Vec::new();
        for part in ["a", "é", "ź", "→", "😀", "aé", "ża", "a→", "é→a", "→😀", "😀a", "ąaaaaaaaa"]
        {
            for count in 0..140 {
                for front in 0..4 {
                    let text = ["-".repeat(front), part.repeat(count)].concat();
                    check(text.as_bytes(), &mut out);
                    // And without the last byte or the first one.
                    check(&text.as_bytes()[..text.len().saturating_sub(1)], &mut out);
                    check(text.as_bytes().get(1..).unwrap_or_default(), &mut out);
                }
            }
        }
    }

    #[test]
    fn what_is_not_utf_8_is_refused() {
        let edges = [
            0x00, 0x22, 0x7F, 0x80, 0x8F, 0x90, 0x9F, 0xA0, 0xBF, 0xC0, 0xC1, 0xC2, 0xDF, 0xE0,
            0xE1, 0xEC, 0xED, 0xEE, 0xEF, 0xF0, 0xF1, 0xF3, 0xF4, 0xF5, 0xF8, 0xFF,
        ];
        let mut out = Vec::new();
        let mut seed = 1_u64;
        for a in edges {
            for b in edges {
                for c in edges {
                    for d in edges {
                        seed = seed.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(1);
                        let front = (seed >> 58) as usize;
                        let mut text = vec![b'x'; front];
                        text.extend([a, b, c, d]);
                        text.extend("é".repeat((seed >> 50) as usize % 4).as_bytes());
                        if !cfg!(debug_assertions) || seed >> 60 == 0 {
                            check(&text, &mut out);
                        }
                    }
                }
            }
        }
    }
}
