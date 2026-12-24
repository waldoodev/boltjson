//! Writing texts that are not UTF-8.
//!
//! Many languages keep strings with the same number of bytes for each character: one, two or
//! four, depending on the largest one. This here turns 16 characters of two or four bytes into
//! UTF-8 at once. All bytes that one of them could need are put together first, and then a table
//! says which ones to keep. Those of one byte are in `escapes`.

use std::hint::cold_path;

use fearless_simd::prelude::*;
use fearless_simd::{i8x16, i16x16, i32x8, u8x16, u8x32, u16x8, u16x16, u32x4, u32x8, u64x2};

use crate::read::scan::high_bits;
use crate::simd::Simd;
use crate::write::Out;
use crate::write::escapes::{Order, TO_PLACE, in_turns, letter_bits, write_latin};
use crate::write::open::Room;
use crate::write::strings::{ESCAPES, Fixed, LOWEST, TURN, part};

/// So many characters are written in one step.
const STEP: usize = 16;
/// Room for one step, whatever is in it, and a little more.
type StepRoom = [u8; 6 * STEP + 16];

/// Characters whose numbers have one, two or four bytes.
pub trait Character: Copy + Into<u32> {
    /// Writes a text without quotes. Returns where that ends, or `None` if there is something in
    /// it that is no character.
    fn write_all<S: Simd, O: Out>(
        simd: S,
        text: &[Self],
        out: &mut O,
        at: usize,
    ) -> Result<Option<usize>, O::Full>;
}

impl Character for u8 {
    #[inline(always)]
    fn write_all<S: Simd, O: Out>(
        simd: S,
        text: &[u8],
        out: &mut O,
        at: usize,
    ) -> Result<Option<usize>, O::Full> {
        write_latin(simd, text, out, at).map(Some)
    }
}

impl Character for u16 {
    #[inline(always)]
    fn write_all<S: Simd, O: Out>(
        simd: S,
        text: &[u16],
        out: &mut O,
        at: usize,
    ) -> Result<Option<usize>, O::Full> {
        write_characters(simd, text, out, at)
    }
}

impl Character for u32 {
    #[inline(always)]
    fn write_all<S: Simd, O: Out>(
        simd: S,
        text: &[u32],
        out: &mut O,
        at: usize,
    ) -> Result<Option<usize>, O::Full> {
        write_characters(simd, text, out, at)
    }
}

/// Characters of two or four bytes.
trait Large: Character {
    /// Sixteen of them.
    type Row<S: Simd>: Copy;

    fn sixteen<S: Simd>(simd: S, text: &[Self; 16]) -> Self::Row<S>;

    /// Two parts of a text with less than 16 characters. They can overlap.
    fn eights<S: Simd>(simd: S, first: &[Self; 8], last: &[Self; 8]) -> Self::Row<S>;

    /// The same for even less of them. The second half of the row means nothing.
    fn fours<S: Simd>(simd: S, first: [Self; 4], last: [Self; 4]) -> Self::Row<S>;

    /// A row as bytes, if it is all ASCII with nothing to escape, and if it pays to ask.
    fn plain<S: Simd>(row: Self::Row<S>) -> Option<u8x16<S>>;

    fn step<S: Simd>(simd: S, row: Self::Row<S>) -> Step<S>;
}

/// Sixteen characters as UTF-8, with gaps between them and not in order.
struct Step<S: Simd> {
    /// Four bytes for each of them: the only one or the first of four, the last one, the first of
    /// three or the second of four, and the one before the last. The first vector has the first
    /// four characters and those from the ninth on, the other one the rest.
    bytes: [u8x32<S>; 2],
    /// Two bits for each of them. The lower one is set if it has two or three bytes, the other
    /// one if it has three or four.
    sizes: u32,
    /// One bit for each that has four bytes.
    large: u32,
    /// There is something in here that this cannot write.
    is_odd: bool,
}

/// How to bring the bytes of four characters together, for each choice of their sizes.
static ORDERS: [Order; 256] = {
    let mut orders = [Order([0; 16]); 256];
    let mut choice = 0;
    while choice < 256 {
        let (mut i, mut to) = (0, 0);
        while i < 4 {
            let bytes: &[u8] = match choice >> (2 * i) & 3 {
                0 => &[0],
                1 => &[3, 1],
                3 => &[2, 3, 1],
                _ => &[0, 2, 3, 1],
            };
            let mut byte = 0;
            while byte < bytes.len() {
                orders[choice].0[to] = 4 * i as u8 + bytes[byte];
                to += 1;
                byte += 1;
            }
            i += 1;
        }
        choice += 1;
    }
    orders
};

impl<S: Simd> Step<S> {
    /// How many bytes the first characters have.
    #[inline(always)]
    fn len_of(&self, count: usize) -> usize {
        let these = ((1_u64 << (2 * count as u32 % 64)) - 1) as u32;
        let (sizes, large) = (self.sizes & these, self.large & these);
        count + sizes.count_ones() as usize + 2 * large.count_ones() as usize
    }

    #[inline(always)]
    fn order(&self, simd: S, four: u32) -> u8x16<S> {
        let choice = self.sizes >> (8 * four) & 0xFF;
        u8x16::load_array_ref(simd, &ORDERS[choice as usize].0)
    }

    /// Writes all of the characters, from these places on. After each four there are some bytes
    /// that mean nothing.
    #[inline(always)]
    fn put(&self, simd: S, [a, b, c, d]: [usize; 4], room: &mut StepRoom) {
        let order = simd.combine_u8x16(self.order(simd, 0), self.order(simd, 2));
        let (first, third) = self.bytes[0].swizzle_dyn_within_blocks(order).split();
        let order = simd.combine_u8x16(self.order(simd, 1), self.order(simd, 3));
        let (second, fourth) = self.bytes[1].swizzle_dyn_within_blocks(order).split();
        first.store_array(part(room, a % 64));
        second.store_array(part(room, b % 64));
        third.store_array(part(room, c % 64));
        fourth.store_array(part(room, d % 64));
    }

    /// The same for the first eight only.
    #[inline(always)]
    fn put_half(&self, simd: S, [a, b]: [usize; 2], room: &mut StepRoom) {
        let (first, second) = (self.bytes[0].split().0, self.bytes[1].split().0);
        let first = first.swizzle_dyn_within_blocks(self.order(simd, 0));
        let second = second.swizzle_dyn_within_blocks(self.order(simd, 1));
        first.store_array(part(room, a % 64));
        second.store_array(part(room, b % 64));
    }
}

/// The lower byte of each pair of bytes, twice.
static LOWER: [u8; 32] = {
    let mut places = [0; 32];
    let mut i = 0;
    while i < 32 {
        places[i] = (i % 16 / 2 * 2) as u8;
        i += 1;
    }
    places
};

/// The step for characters below U+10000.
#[inline(always)]
fn step_of_pairs<S: Simd>(simd: S, units: u16x16<S>) -> Step<S> {
    // The top bit is set for all that needs three bytes.
    let of_three = units.saturating_add(0x8000 - 0x800) & 0x8000;
    let mut sizes = units.min(0x80) | of_three;
    let lower = units.swizzle_dyn_within_blocks(u8x32::load_array_ref(simd, &LOWER));
    let mut last = lower & 0x3F7F | 0x8000;
    let mut before = (units >> 12 | (units & 0x0FC0) << 2 | 0xC0E0) ^ of_three >> 1;

    // This turns quotes and control characters into the lowest ones of all.
    let turned: i16x16<S> = (units ^ 0x8002).bitcast();
    let odd = turned.simd_lt(0x8021_u16 as i16)
        | units.simd_eq(b'\\' as u16)
        | (units & 0xF800).simd_eq(0xD800);
    let mut is_odd = odd.any_true();
    if is_odd {
        cold_path();
        let bits = letter_bits(simd, (units + TO_PLACE as u16).bitcast());
        let letters = units ^ bits.bitcast::<u16x16<S>>() & 0xFF;
        // Control characters that are still there have no letter, and halves have none either.
        is_odd = (odd & (letters - 0x20).simd_gt(0x7F - 0x20)).any_true();
        last = odd.select(letters << 8, last);
        before = odd.select(u16x16::splat(simd, (b'\\' as u16) << 8), before);
        sizes = odd.select(u16x16::splat(simd, 0x80), sizes);
    }

    let (a, b) = last.interleave(before);
    let bytes = in_turns(simd, a.bitcast::<u8x32<S>>().split(), b.bitcast::<u8x32<S>>().split());
    Step { bytes, sizes: high_bits(sizes.bitcast()), large: 0, is_odd }
}

/// The step for all characters.
#[inline(always)]
fn step_of_fours<S: Simd>(simd: S, [a, b]: [u32x8<S>; 2]) -> Step<S> {
    let (a, b) = (half_of_fours(simd, a), half_of_fours(simd, b));
    let sizes = high_bits(a.sizes.saturating_narrow(b.sizes).bitcast());
    let (first, second) = (a.bytes.bitcast::<u8x32<S>>(), b.bytes.bitcast::<u8x32<S>>());
    Step {
        bytes: in_turns(simd, first.split(), second.split()),
        sizes,
        large: sizes >> 1 & !sizes & 0x5555_5555,
        is_odd: a.is_odd | b.is_odd,
    }
}

struct Half<S: Simd> {
    bytes: u32x8<S>,
    sizes: u32x8<S>,
    is_odd: bool,
}

#[inline(always)]
fn half_of_fours<S: Simd>(simd: S, codes: u32x8<S>) -> Half<S> {
    let zero = u32x8::splat(simd, 0);
    // There is nothing above 0x10FFFF, so the sign does not matter.
    let signed: i32x8<S> = codes.bitcast();
    let of_four = signed.simd_gt(0xFFFF);
    let of_three = signed.simd_gt(0x7FF).select(u32x8::splat(simd, 0x4000_8000), zero);
    let first = of_four.select(codes >> 18 | 0xF0, codes & 0xFF);
    let rest = codes << 8 & 0x3F00 | codes << 4 & 0x3F_0000 | codes << 18 & 0x3F00_0000;
    let marks = of_four.select(u32x8::splat(simd, 0xC080_8000), u32x8::splat(simd, 0xC0E0_8000));
    let mut bytes = first | rest | marks ^ of_three & 0x4000_0000;
    let mut sizes = of_four.select(zero, codes.min(0x80)) | of_three & 0x8000;

    let turned: i32x8<S> = (codes ^ 2).bitcast();
    let odd =
        turned.simd_lt(0x21) | codes.simd_eq(b'\\' as u32) | (codes & 0xFFFF_F800).simd_eq(0xD800);
    let mut is_odd = odd.any_true();
    if is_odd {
        cold_path();
        // This is the same as for pairs.
        let bits = letter_bits(simd, (codes + TO_PLACE as u32).bitcast());
        let letters = codes ^ bits.bitcast::<u32x8<S>>() & 0xFF;
        is_odd = (odd & (letters - 0x20).simd_gt(0x7F - 0x20)).any_true();
        bytes = odd.select(letters << 8 | (b'\\' as u32) << 24, bytes);
        sizes = odd.select(u32x8::splat(simd, 0x80), sizes);
    }
    Half { bytes, sizes, is_odd }
}

impl Large for u16 {
    type Row<S: Simd> = u16x16<S>;

    #[inline(always)]
    fn sixteen<S: Simd>(simd: S, text: &[u16; 16]) -> u16x16<S> {
        u16x16::load_array_ref(simd, text)
    }

    #[inline(always)]
    fn eights<S: Simd>(simd: S, first: &[u16; 8], last: &[u16; 8]) -> u16x16<S> {
        simd.combine_u16x8(u16x8::load_array_ref(simd, first), u16x8::load_array_ref(simd, last))
    }

    #[inline(always)]
    fn fours<S: Simd>(simd: S, first: [u16; 4], last: [u16; 4]) -> u16x16<S> {
        #[inline(always)]
        fn all([a, b, c, d]: [u16; 4]) -> u64 {
            a as u64 | (b as u64) << 16 | (c as u64) << 32 | (d as u64) << 48
        }
        let both = u64x2::load_array(simd, [all(first).to_le(), all(last).to_le()]).bitcast();
        simd.combine_u16x8(both, both)
    }

    #[inline(always)]
    fn plain<S: Simd>(_row: u16x16<S>) -> Option<u8x16<S>> {
        // In languages with such characters, almost every row has some. And where that changes all
        // the time, a wrong guess of the processor costs more than this could save.
        None
    }

    #[inline(always)]
    fn step<S: Simd>(simd: S, row: u16x16<S>) -> Step<S> {
        step_of_pairs(simd, row)
    }
}

impl Large for u32 {
    type Row<S: Simd> = [u32x8<S>; 2];

    #[inline(always)]
    fn sixteen<S: Simd>(simd: S, text: &[u32; 16]) -> [u32x8<S>; 2] {
        let [a, b] = [0, 1].map(|i| &text.as_chunks::<8>().0[i]);
        [u32x8::load_array_ref(simd, a), u32x8::load_array_ref(simd, b)]
    }

    #[inline(always)]
    fn eights<S: Simd>(simd: S, first: &[u32; 8], last: &[u32; 8]) -> [u32x8<S>; 2] {
        [u32x8::load_array_ref(simd, first), u32x8::load_array_ref(simd, last)]
    }

    #[inline(always)]
    fn fours<S: Simd>(simd: S, first: [u32; 4], last: [u32; 4]) -> [u32x8<S>; 2] {
        let both =
            simd.combine_u32x4(u32x4::load_array(simd, first), u32x4::load_array(simd, last));
        [both, both]
    }

    /// Texts that need four bytes per character often are ASCII with an emoji somewhere.
    #[inline(always)]
    fn plain<S: Simd>([a, b]: [u32x8<S>; 2]) -> Option<u8x16<S>> {
        let all: i32x8<S> = (a | b).bitcast();
        if all.simd_gt(0x7F).any_true() {
            return None;
        }
        let (a, b) = a.relaxed_narrow(b).split();
        let bytes = a.relaxed_narrow(b);
        let turned: i8x16<S> = (bytes ^ TURN).bitcast();
        let odd = turned.simd_lt(LOWEST + 1) | bytes.simd_eq(b'\\');
        (!odd.any_true()).then_some(bytes)
    }

    #[inline(always)]
    fn step<S: Simd>(simd: S, [a, b]: [u32x8<S>; 2]) -> Step<S> {
        // Even in texts with such characters, there are none of them in most places.
        let all: i32x8<S> = (a | b).bitcast();
        if all.simd_gt(0xFFFF).any_true() {
            return step_of_fours(simd, [a, b]);
        }
        step_of_pairs(simd, a.relaxed_narrow(b))
    }
}

/// Writes a text and its quotes. Returns where that ends, or `None` if there is something in it
/// that is no character: one half of a surrogate pair.
#[inline(never)]
pub fn write_wide<S: Simd, C: Character, O: Out>(
    simd: S,
    text: &[C],
    out: &mut O,
    mut at: usize,
) -> Result<Option<usize>, O::Full> {
    simd.vectorize(
        #[inline(always)]
        || {
            out.window(&mut at)?[0] = b'"';
            let Some(mut at) = C::write_all(simd, text, out, at + 1)? else { return Ok(None) };
            out.window(&mut at)?[0] = b'"';
            Ok(Some(at + 1))
        },
    )
}

/// Writes a text and its quotes to `room[1..]`, and returns where that ends. This returns `None`
/// if there is not enough room, and also if `write_wide` does.
#[inline(always)]
pub fn put_wide<S: Simd, C: Character>(simd: S, text: &[C], room: &mut Room) -> Option<usize> {
    write_wide(simd, text, &mut Fixed(room), 1).ok()?
}

#[inline(always)]
fn write_characters<S: Simd, C: Large, O: Out>(
    simd: S,
    text: &[C],
    out: &mut O,
    mut at: usize,
) -> Result<Option<usize>, O::Full> {
    if S::SMALL {
        for part in text.chunks(STEP) {
            let Some(len) = write_slowly(part, room_in(out, &mut at)?) else { return Ok(None) };
            at += len;
        }
        return Ok(Some(at));
    }
    if text.len() < STEP {
        let len = put_few(simd, text, room_in(out, &mut at)?);
        return Ok(len.map(|len| at + len));
    }
    // The first step is the short one. This way all others are whole.
    let mut count = (text.len() - 1) % STEP + 1;
    let mut left = text;
    while let Some(these) = left.first_chunk::<STEP>() {
        let room = room_in(out, &mut at)?;
        let row = C::sixteen(simd, these);
        if let Some(bytes) = C::plain(row) {
            bytes.store_array(part(room, 0));
            at += count;
            left = &left[count..];
            count = STEP;
            continue;
        }
        let step = C::step(simd, row);
        if step.is_odd {
            cold_path();
            let Some(len) = write_slowly(&these[..count], room) else { return Ok(None) };
            at += len;
        } else {
            let [b, c, d] = [4, 8, 12].map(|count| step.len_of(count));
            step.put(simd, [0, b, c, d], room);
            at += step.len_of(count);
        }
        left = &left[count..];
        count = STEP;
    }
    Ok(Some(at))
}

#[inline(always)]
fn room_in<'o, O: Out>(out: &'o mut O, at: &mut usize) -> Result<&'o mut StepRoom, O::Full> {
    Ok(part(out.window(at)?, 0))
}

/// Writes less than 16 characters and returns how long that is, or `None` if one of them is none.
#[inline(always)]
fn put_few<S: Simd, C: Large>(simd: S, text: &[C], room: &mut StepRoom) -> Option<usize> {
    let count = text.len();
    let row = if let (Some(first), Some(last)) = (text.first_chunk(), text.last_chunk()) {
        C::eights(simd, first, last)
    } else if let (Some(first), Some(last)) = (text.first_chunk(), text.last_chunk()) {
        C::fours(simd, *first, *last)
    } else if count > 0 {
        // With one or two characters, some of these are the same.
        let all = [text[0], text[count / 2], text[count - 1], text[count - 1]];
        C::fours(simd, all, all)
    } else {
        return Some(0);
    };
    let step = C::step(simd, row);
    if step.is_odd {
        cold_path();
        return write_slowly(text, room);
    }
    if count < 4 {
        step.put_half(simd, [0, 32], room);
        return Some(step.len_of(count));
    }
    // The second part starts before the first one ends. There it is the same.
    let first = step.len_of(4);
    if count < 8 {
        let start = step.len_of(count - 4);
        step.put_half(simd, [0, start], room);
        return Some(start + step.len_of(8) - first);
    }
    let (start, before) = (step.len_of(count - 8), step.len_of(8));
    step.put(simd, [0, first, start, start + step.len_of(12) - before], room);
    Some(start + step.len_of(16) - before)
}

/// Writes characters one after the other, with everything that needs an escape. Returns how long
/// that is, or `None` if one of them is none.
#[inline(never)]
pub(super) fn write_slowly<C: Character>(text: &[C], room: &mut [u8]) -> Option<usize> {
    let mut at = 0;
    for &code in text {
        let code: u32 = code.into();
        let escape = ESCAPES.get(code as usize).copied().unwrap_or(0);
        if escape == 0 {
            let character = char::from_u32(code)?;
            at += character.encode_utf8(part::<4>(room, at)).len();
        } else {
            *part(room, at) = escape.to_le_bytes();
            at += 1 + (escape >> 56) as usize;
        }
    }
    Some(at)
}

#[cfg(test)]
mod tests {
    use fearless_simd::Level;

    use super::*;
    use crate::simd::with_simd;

    /// Writes a text of any kind, both ways. They have to agree if there is enough room.
    fn write<C: Character>(level: Level, text: &[C]) -> Option<Vec<u8>> {
        let mut long = vec![0xEE; 6 * text.len() + 1024];
        let out = &mut Fixed(&mut long);
        let end = with_simd!(level, simd => write_wide(simd, text, out, 1)).ok().unwrap();
        let mut room = [0xEE; 1024];
        let short = with_simd!(level, simd => put_wide(simd, text, &mut room));
        if text.len() < 90 {
            assert_eq!(short, end);
        }
        if let Some(short) = short {
            assert_eq!(room[1..short], long[1..end.unwrap()]);
        }
        end.map(|end| long[1..end].to_vec())
    }

    fn check(level: Level, text: &[char]) {
        let all: String = text.iter().collect();
        let right = serde_json::to_vec(&all).unwrap();
        let fours: Vec<u32> = text.iter().map(|&c| c.into()).collect();
        assert_eq!(write(level, &fours), Some(right.clone()), "{all:?}");
        let twos: Result<Vec<u16>, _> = fours.iter().map(|&code| code.try_into()).collect();
        if let Ok(twos) = twos {
            assert_eq!(write(level, &twos), Some(right.clone()), "{all:?}");
        }
        let ones: Result<Vec<u8>, _> = fours.iter().map(|&code| code.try_into()).collect();
        if let Ok(ones) = ones {
            assert_eq!(write(level, &ones), Some(right), "{all:?}");
        }
    }

    fn levels() -> Vec<Level> {
        vec![Level::new(), Level::baseline()]
    }

    /// Around all borders between sizes, and all that needs an escape.
    const EDGES: [u32; 33] = [
        0, 1, 7, 8, 9, 10, 11, 12, 13, 14, 0x1F, 0x20, 0x21, 0x22, 0x23, 0x5B, 0x5C, 0x5D, 0x7E,
        0x7F, 0x80, 0xBF, 0xC0, 0xFF, 0x100, 0x7FF, 0x800, 0xD7FF, 0xE000, 0xFFFF, 0x1_0000,
        0x3_FFFF, 0x10_FFFF,
    ];

    #[test]
    fn each_character_at_each_place() {
        let edges: Vec<char> = EDGES.map(|code| char::from_u32(code).unwrap()).to_vec();
        for level in levels() {
            for len in 0..52 {
                let plain: Vec<char> = "aąあ🎄éxЖ漢".chars().cycle().take(len).collect();
                check(level, &plain);
                for i in 0..len {
                    for &odd in &edges {
                        let mut text = plain.clone();
                        text[i] = odd;
                        check(level, &text);
                    }
                }
            }
            // All others of the same kind.
            for around in ['a', 'é', 'Ж', '漢', '🎄'] {
                for &odd in &edges {
                    for len in [1, 2, 3, 5, 8, 11, 16, 17, 40] {
                        for i in 0..len {
                            let mut text = vec![around; len];
                            text[i] = odd;
                            check(level, &text);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn all_characters_there_are() {
        let all: Vec<char> = (0..=0x10_FFFF).filter_map(char::from_u32).collect();
        for level in levels() {
            for text in all.chunks(50) {
                check(level, text);
            }
        }
    }

    #[test]
    fn long_texts() {
        let all = "Zażółć gęślą jaźń \"漢字かな\" 🎄🎅 \\ \n plain ascii text ".chars();
        for level in levels() {
            for len in 0..700 {
                let text: Vec<char> = all.clone().cycle().skip(len % 7).take(len).collect();
                check(level, &text);
            }
        }
    }

    #[test]
    fn halves_of_pairs_are_no_characters() {
        for level in levels() {
            for half in [0xD800, 0xDBFF, 0xDC00, 0xDFFF] {
                for len in 1..50 {
                    for i in 0..len {
                        let mut twos = vec![0x6F22_u16; len];
                        twos[i] = half;
                        assert_eq!(write(level, &twos), None);
                        let mut fours = vec![0x1_F384_u32; len];
                        fours[i] = half.into();
                        assert_eq!(write(level, &fours), None);
                        fours.fill(b'a'.into());
                        fours[i] = half.into();
                        assert_eq!(write(level, &fours), None);
                    }
                }
            }
        }
    }
}
