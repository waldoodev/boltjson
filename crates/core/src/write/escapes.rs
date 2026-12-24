//! Texts whose characters become one or two bytes each: those with something to escape, and
//! Latin-1, which is how some languages keep strings without characters above U+00FF.
//!
//! This does not look for the characters that need an escape one by one. Each of them gets
//! another byte before it, and then a table says which ones of these to keep. So it does not
//! matter how many there are.

use std::hint::{black_box, cold_path};

use fearless_simd::prelude::*;
use fearless_simd::{mask8x32, u8x16, u8x32, u64x4};

use crate::read::scan::high_bits;
use crate::simd::Simd;
use crate::write::Out;
use crate::write::strings::{Escaped, marks, part, write_slowly};
use crate::write::wide;

/// So many characters are written in one step.
const STEP: usize = 32;
/// Room for one step, and a little more.
type StepRoom = [u8; 2 * STEP + 16];

/// Control characters that are escaped with a letter are turned into it by these bits. There is
/// 0 for all others. This is the same twice, because vectors want it like that.
static TO_LETTER: [u8; 32] = {
    let mut bits = [0; 32];
    let all = [(8, b'b'), (9, b't'), (10, b'n'), (12, b'f'), (13, b'r')];
    let mut i = 0;
    while i < all.len() {
        let (code, letter) = all[i];
        bits[code] = letter ^ code as u8;
        bits[16 + code] = bits[code];
        i += 1;
    }
    bits
};

/// A character plus this is its place in there, for `letter_bits`.
pub(super) const TO_PLACE: u8 = 0x70;

/// Looks up the bits for 32 places at once.
#[inline(always)]
pub(super) fn letter_bits<S: Simd>(simd: S, places: u8x32<S>) -> u8x32<S> {
    let bits = u8x32::load_array_ref(simd, &TO_LETTER);
    #[cfg(target_arch = "x86_64")]
    if simd.level().as_avx2().is_some() {
        // This instruction only looks at the lower four bits of a place, and if the top bit is
        // set, it finds 0. So this works for all characters.
        return bits.swizzle_dyn_within_blocks(places);
    }
    // Other processors do something else with places that are not in the table.
    let is_there = (places & 0xF0).simd_eq(TO_PLACE).to_vector().bitcast::<u8x32<S>>();
    bits.swizzle_dyn_within_blocks(places & 0x0F) & is_there
}

/// How to pick bytes out of 16 of them.
#[derive(Clone, Copy)]
#[repr(align(16))]
pub(super) struct Order(pub(super) [u8; 16]);

/// Which bytes to keep out of eight pairs, for each choice of those that need both. All others
/// only need the second one.
static ORDERS: [Order; 256] = {
    let mut orders = [Order([0; 16]); 256];
    let mut choice = 0;
    while choice < 256 {
        let (mut pair, mut to) = (0, 0);
        while pair < 8 {
            if choice >> pair & 1 != 0 {
                orders[choice].0[to] = 2 * pair as u8;
                to += 1;
            }
            orders[choice].0[to] = 2 * pair as u8 + 1;
            to += 1;
            pair += 1;
        }
        choice += 1;
    }
    orders
};

/// For the upper four bits of a character in Latin-1: the byte that comes before the last one.
/// For ASCII that is a backslash, if there is any.
static BEFORE: [u8; 32] = by_upper_bits([b'\\', 0xC2, 0xC3]);
/// The same for the bits that are the same in the last byte.
static KEPT: [u8; 32] = by_upper_bits([0xFF, 0xBF, 0xBF]);

/// The first value is for ASCII, the second one for all below U+00C0.
const fn by_upper_bits(values: [u8; 3]) -> [u8; 32] {
    let mut table = [0; 32];
    let mut i = 0;
    while i < 32 {
        table[i] = values[match i % 16 {
            0..8 => 0,
            8..12 => 1,
            _ => 2,
        }];
        i += 1;
    }
    table
}

/// Thirty-two characters with a byte before each of them.
struct Step<S: Simd> {
    /// The first vector has the first eight pairs and those from the 17th on, the other one the
    /// rest.
    pairs: [u8x32<S>; 2],
    /// One bit for each character that needs both of its bytes.
    both: u32,
    /// Those that need more than two bytes.
    odd: mask8x32<S>,
}

/// If the compiler knew what is in here, it would mix this with other bytes in a slower way.
#[inline(always)]
fn backslashes<S: Simd>(simd: S) -> u8x32<S> {
    u8x32::splat(simd, black_box(b'\\'))
}

/// For the halves of two vectors: the first ones, and then the second ones.
#[inline(always)]
pub(super) fn in_turns<S: Simd>(
    simd: S,
    (a, b): (u8x16<S>, u8x16<S>),
    (c, d): (u8x16<S>, u8x16<S>),
) -> [u8x32<S>; 2] {
    [simd.combine_u8x16(a, c), simd.combine_u8x16(b, d)]
}

impl<S: Simd> Step<S> {
    /// There is one bit in `both` for each character that needs an escape.
    #[inline(always)]
    fn new<const LATIN: bool>(
        simd: S,
        text: u8x32<S>,
        mut both: u32,
        backslashes: u8x32<S>,
    ) -> Self {
        let mut last = text ^ letter_bits(simd, text.saturating_add(TO_PLACE));
        // Control characters that are still there have no letter.
        let odd = last.simd_lt(0x20);
        let mut before = backslashes;
        if LATIN {
            both |= high_bits(text);
            let upper = text >> 4;
            before = u8x32::load_array_ref(simd, &BEFORE).swizzle_dyn_within_blocks(upper);
            last &= u8x32::load_array_ref(simd, &KEPT).swizzle_dyn_within_blocks(upper);
        }
        let (a, b) = before.interleave(last);
        Step { pairs: in_turns(simd, a.split(), b.split()), both, odd }
    }

    /// How many bytes the first characters have.
    #[inline(always)]
    fn len_of(&self, count: usize) -> usize {
        let these = ((1_u64 << (count as u32 % 64)) - 1) as u32;
        count + (self.both & these).count_ones() as usize
    }

    /// Where each eight of them start.
    #[inline(always)]
    fn places(&self) -> [usize; 4] {
        [0, self.len_of(8), self.len_of(16), self.len_of(24)]
    }

    #[inline(always)]
    fn order(&self, simd: S, eight: u32) -> u8x16<S> {
        let choice = self.both >> (8 * eight) & 0xFF;
        u8x16::load_array_ref(simd, &ORDERS[choice as usize].0)
    }

    /// Writes all of the characters, from these places on. After each eight there are some bytes
    /// that mean nothing.
    #[inline(always)]
    fn put(&self, simd: S, [a, b, c, d]: [usize; 4], room: &mut StepRoom) {
        let order = simd.combine_u8x16(self.order(simd, 0), self.order(simd, 2));
        let (first, third) = self.pairs[0].swizzle_dyn_within_blocks(order).split();
        let order = simd.combine_u8x16(self.order(simd, 1), self.order(simd, 3));
        let (second, fourth) = self.pairs[1].swizzle_dyn_within_blocks(order).split();
        first.store_array(part(room, a % 64));
        second.store_array(part(room, b % 64));
        third.store_array(part(room, c % 64));
        fourth.store_array(part(room, d % 64));
    }

    /// The same for the first 16 only.
    #[inline(always)]
    fn put_half(&self, simd: S, [a, b]: [usize; 2], room: &mut StepRoom) {
        let (first, second) = (self.pairs[0].split().0, self.pairs[1].split().0);
        let first = first.swizzle_dyn_within_blocks(self.order(simd, 0));
        let second = second.swizzle_dyn_within_blocks(self.order(simd, 1));
        first.store_array(part(room, a % 64));
        second.store_array(part(room, b % 64));
    }
}

/// Writes up to 64 characters one after the other, and returns how long that is.
#[inline(always)]
fn put_slowly<const LATIN: bool>(text: &[u8], room: &mut Escaped) -> usize {
    if LATIN {
        // All characters in Latin-1 are real ones.
        return wide::write_slowly(text, room).unwrap_or(0);
    }
    write_slowly(text, room)
}

/// Writes less than 32 characters and returns how long that is.
#[inline(always)]
pub(super) fn put_few<S: Simd, const LATIN: bool>(
    simd: S,
    text: &[u8],
    room: &mut Escaped,
) -> usize {
    let count = text.len();
    if S::SMALL {
        return put_slowly::<LATIN>(text, room);
    }
    // Two parts of the same size cover it all. The second part starts before the first one ends.
    // There it is the same.
    if let (Some(a), Some(b)) = (text.first_chunk(), text.last_chunk()) {
        let (a, b) = (u8x16::load_array_ref(simd, a), u8x16::load_array_ref(simd, b));
        let both = simd.combine_u8x16(a, b);
        let step = Step::new::<LATIN>(simd, both, marks(simd, both) as u32, backslashes(simd));
        if step.odd.any_true() {
            cold_path();
            return put_slowly::<LATIN>(text, room);
        }
        let (start, before) = (step.len_of(count - 16), step.len_of(16));
        let places = [0, step.len_of(8), start, start + step.len_of(24) - before];
        step.put(simd, places, part(room, 0));
        return start + step.len_of(32) - before;
    }
    // Vectors that are not full have something in them that needs no care.
    let twice = |part: u32| part as u64 | (part as u64) << 32;
    let (a, b, size) = if let (Some(a), Some(b)) = (text.first_chunk(), text.last_chunk()) {
        (u64::from_le_bytes(*a), u64::from_le_bytes(*b), 8)
    } else if let (Some(a), Some(b)) = (text.first_chunk(), text.last_chunk()) {
        (twice(u32::from_le_bytes(*a)), twice(u32::from_le_bytes(*b)), 4)
    } else if count > 0 {
        // With one or two bytes, some of these are the same.
        let all = [text[0], text[count / 2], text[count - 1], text[count - 1]];
        let all = twice(u32::from_le_bytes(all));
        (all, all, count)
    } else {
        return 0;
    };
    let both = u64x4::load_array(simd, [a, b, a, b]).bitcast();
    let step = Step::new::<LATIN>(simd, both, marks(simd, both) as u32, backslashes(simd));
    if step.odd.any_true() {
        cold_path();
        return put_slowly::<LATIN>(text, room);
    }
    let start = step.len_of(count - size);
    step.put_half(simd, [0, start], part(room, 0));
    start + step.len_of(8 + size) - step.len_of(8)
}

/// Writes the first `len` characters of a block in UTF-8, and returns how long that is then. After
/// it there are some bytes that mean nothing. `found` has one bit for each of the characters that
/// needs an escape.
#[inline(always)]
pub(super) fn put_block<S: Simd>(
    simd: S,
    block: &[u8; 64],
    len: usize,
    found: u64,
    room: &mut Escaped,
) -> usize {
    if let ([first, last], _) = block.as_chunks()
        && put_two(simd, first, last, STEP, found, room)
    {
        return len + found.count_ones() as usize;
    }
    put_slowly::<false>(&block[..len], room)
}

/// The same for a whole text of 32 to 64 bytes.
#[inline(always)]
pub(super) fn put_long<S: Simd>(simd: S, text: &[u8], found: u64, room: &mut Escaped) -> usize {
    if let (Some(first), Some(last)) = (text.first_chunk(), text.last_chunk())
        && put_two(simd, first, last, text.len() - STEP, found, room)
    {
        return text.len() + found.count_ones() as usize;
    }
    put_slowly::<false>(text, room)
}

/// Writes two steps. The second one starts after so many bytes of the first one, and those that are
/// in both of them are written twice. Returns false if there is something that takes another way.
#[inline(always)]
fn put_two<S: Simd>(
    simd: S,
    first: &[u8; STEP],
    last: &[u8; STEP],
    skip: usize,
    found: u64,
    room: &mut Escaped,
) -> bool {
    if S::SMALL {
        return false;
    }
    let skip = skip % 64;
    let slashes = backslashes(simd);
    let first = u8x32::load_array_ref(simd, first);
    let first = Step::new::<false>(simd, first, found as u32, slashes);
    let last = u8x32::load_array_ref(simd, last);
    let last = Step::new::<false>(simd, last, (found >> skip) as u32, slashes);
    if (first.odd | last.odd).any_true() {
        cold_path();
        return false;
    }
    let start = skip + (found & ((1 << skip) - 1)).count_ones() as usize;
    first.put(simd, first.places(), part(room, 0));
    last.put(simd, last.places(), part(room, start % 128));
    true
}

/// Writes a text in Latin-1.
#[inline(always)]
pub(super) fn write_latin<S: Simd, O: Out>(
    simd: S,
    text: &[u8],
    out: &mut O,
    mut at: usize,
) -> Result<usize, O::Full> {
    if text.len() < STEP {
        let room = part(out.window(&mut at)?, 0);
        return Ok(at + put_few::<_, true>(simd, text, room));
    }
    let slashes = backslashes(simd);
    // The first step is the short one. This way all others are whole.
    let mut count = (text.len() - 1) % STEP + 1;
    let mut left = text;
    while let Some(these) = left.first_chunk() {
        let room: &mut Escaped = part(out.window(&mut at)?, 0);
        let these_all = u8x32::load_array_ref(simd, these);
        let step = Step::new::<true>(simd, these_all, marks(simd, these_all) as u32, slashes);
        if S::SMALL || step.odd.any_true() {
            cold_path();
            at += put_slowly::<true>(&these[..count], room);
        } else {
            step.put(simd, step.places(), part(room, 0));
            at += step.len_of(count);
        }
        left = &left[count..];
        count = STEP;
    }
    Ok(at)
}

#[cfg(test)]
mod tests {
    use fearless_simd::Level;

    use super::*;
    use crate::simd::with_simd;

    /// If one of them is not found, the text is still right, but that takes much longer.
    #[test]
    fn letters_are_found_on_all_processors() {
        for byte in 0..=u8::MAX {
            let letter = match byte {
                8 => b'b',
                9 => b't',
                10 => b'n',
                12 => b'f',
                13 => b'r',
                other => other,
            };
            for level in [Level::new(), Level::baseline()] {
                let mut letters = [0; 32];
                with_simd!(level, simd => {
                    let text = u8x32::splat(simd, byte);
                    let bits = letter_bits(simd, text.saturating_add(TO_PLACE));
                    (text ^ bits).store_array(&mut letters);
                });
                assert_eq!(letters, [letter; 32], "{byte}");
            }
        }
    }
}
