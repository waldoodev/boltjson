//! Flying over JSON text, 64 bytes at a time.
//!
//! Most programs want a few fields out of a large document. Everything else only
//! has to be checked and stepped over, so this is the hottest code in the crate.
//!
//! What is checked on the way: strings contain no raw control characters, and
//! every string and bracket is closed. The text is known to be UTF-8 by then.

use crate::simd::Simd;
use fearless_simd::prelude::*;
use fearless_simd::{i8x32, u8x32, u8x64};

pub(crate) const BLOCK: usize = 64;

/// Why a scan stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanError {
    /// The text ended inside a string, an object or an array.
    UnexpectedEnd,
    /// A raw control character inside a string.
    ControlCharacter,
    /// Something outside of a string that is not JSON.
    Syntax,
    /// The text is not UTF-8.
    NotUtf8,
    /// There is not enough memory for the text.
    NoMemory,
}

/// The two halves of a block.
pub(crate) type Block<S> = [u8x32<S>; 2];

#[inline(always)]
pub(crate) fn load<S: Simd>(simd: S, bytes: &[u8; BLOCK]) -> Block<S> {
    [u8x32::from_slice(simd, &bytes[..32]), u8x32::from_slice(simd, &bytes[32..])]
}

/// All bits of each byte that equals `byte`.
#[inline(always)]
pub(crate) fn equal_bytes<S: Simd>([a, b]: Block<S>, byte: u8) -> Block<S> {
    // With `map`, this would not be compiled for the processor that is there.
    [a.simd_eq(byte).to_vector().bitcast(), b.simd_eq(byte).to_vector().bitcast()]
}

/// One bit for each byte whose top bit is set. In text, these are not ASCII.
#[inline(always)]
pub(crate) fn high_bits<S: Simd>(bytes: u8x32<S>) -> u32 {
    let signed: i8x32<S> = bytes.bitcast();
    signed.simd_lt(0).to_bitmask() as u32
}

/// The same for a block.
#[inline(always)]
pub(crate) fn top_bits<S: Simd>([a, b]: Block<S>) -> u64 {
    high_bits(a) as u64 | (high_bits(b) as u64) << 32
}

/// One bit for each byte that equals `byte`.
#[inline(always)]
pub(crate) fn equal<S: Simd>([a, b]: Block<S>, byte: u8) -> u64 {
    let (a, b) = (a.simd_eq(byte).to_bitmask() as u32, b.simd_eq(byte).to_bitmask() as u32);
    a as u64 | (b as u64) << 32
}

/// One bit for each control character.
#[inline(always)]
pub(crate) fn controls<S: Simd>(simd: S, [a, b]: Block<S>) -> u64 {
    // The top bit stays set for bytes below 0x20 only.
    let limit = u8x32::splat(simd, 0x9F);
    top_bits([limit.saturating_sub(a), limit.saturating_sub(b)])
}

/// Bit `i` of the result is the parity of bits `0..=i` of `x`: with quotes as
/// input, the bits between an opening and a closing quote come out set.
#[inline(always)]
pub(crate) fn prefix_xor(mut x: u64) -> u64 {
    x ^= x << 1;
    x ^= x << 2;
    x ^= x << 4;
    x ^= x << 8;
    x ^= x << 16;
    x ^ (x << 32)
}

/// The bytes of a block that belong to strings: from each opening quote up to,
/// but not including, its closing quote. This takes the block to start outside
/// of a string; if it does not, the answer is the exact opposite.
///
/// The caller flips it, so that no block has to wait here for the one before.
#[inline(always)]
pub(crate) fn string_spans<S: Simd>(simd: S, quotes: u64) -> u64 {
    #[cfg(target_arch = "x86_64")]
    {
        // Deal the quotes out in turns, opening and closing. Subtracting the one
        // set from the other fills the space between them.
        fearless_simd::kernel!(
            #[inline(always)]
            fn deal(token: Avx2, quotes: u64) -> u64 {
                let _ = token;
                let opening = core::arch::x86_64::_pdep_u64(0x5555_5555_5555_5555, quotes);
                (quotes & !opening).wrapping_sub(opening)
            }
        );
        if let Some(avx2) = simd.level().as_avx2() {
            return deal(avx2, quotes);
        }
    }
    let _ = simd;
    prefix_xor(quotes)
}

/// Given the backslashes of a block, finds the bytes they escape.
/// `carry` is 1 when the block's first byte is escaped by the block before.
#[inline(always)]
pub(crate) fn escaped_bytes(backslash: u64, carry: &mut u64) -> u64 {
    const ODD: u64 = 0xAAAA_AAAA_AAAA_AAAA;
    let first = *carry;
    let start = backslash & !first;
    let codes = ((start << 1) | ODD).wrapping_sub(start) ^ ODD;
    *carry = (codes & backslash) >> 63;
    codes ^ (backslash | first)
}

/// Replaces each ASCII byte by the table entry for its low hex digit. What other
/// bytes turn into is not defined.
#[inline(always)]
pub(crate) fn by_low_digit<S: Simd>(simd: S, table: &[u8; 16], bytes: u8x32<S>) -> u8x32<S> {
    let table = u8x32::block_splat((*table).simd_into(simd));
    #[cfg(target_arch = "x86_64")]
    {
        use core::arch::x86_64::__m256i;
        // The instruction only looks at the low digit of ASCII bytes by itself.
        fearless_simd::kernel!(
            #[inline(always)]
            fn shuffle(token: Avx2, table: __m256i, bytes: __m256i) -> __m256i {
                let _ = token;
                core::arch::x86_64::_mm256_shuffle_epi8(table, bytes)
            }
        );
        if let Some(avx2) = simd.level().as_avx2() {
            return shuffle(avx2, table.into(), bytes.into()).simd_into(simd);
        }
    }
    table.swizzle_dyn_within_blocks(bytes & u8x32::splat(simd, 0x0F))
}

/// Tells whether any bit is set.
#[inline(always)]
pub(crate) fn any_bit<S: Simd>(simd: S, bytes: u8x32<S>) -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        use core::arch::x86_64::__m256i;
        fearless_simd::kernel!(
            #[inline(always)]
            fn test(token: Avx2, bytes: __m256i) -> bool {
                let _ = token;
                core::arch::x86_64::_mm256_testz_si256(bytes, bytes) == 0
            }
        );
        if let Some(avx2) = simd.level().as_avx2() {
            return test(avx2, bytes.into());
        }
    }
    let _ = simd;
    !bytes.simd_eq(0).all_true()
}

/// One bit for every byte that is a control character.
#[inline(always)]
fn control_characters<S: Simd>(simd: S, block: u8x64<S>) -> u64 {
    // Taking 0x20 away sets the top bit of control characters. It can also be
    // set for bytes that had it from the start; these are not meant.
    let shifted = (block - u8x64::splat(simd, 0x20)) & !block;
    let signed: fearless_simd::i8x64<S> = shifted.bitcast();
    signed.simd_lt(0).to_bitmask()
}

/// What a walk over the text remembers from one block to the next.
struct Walk {
    /// All ones while inside a string at the start of the block, else zero.
    in_string: u64,
    /// 1 when the first byte of the next block is escaped.
    escaped: u64,
    /// Control characters seen inside strings.
    controls: u64,
}

impl Walk {
    #[inline(always)]
    fn new() -> Self {
        Walk { in_string: 0, escaped: 0, controls: 0 }
    }

    /// Takes in one block without backslashes or anything else of interest.
    #[inline(always)]
    fn quiet_block<S: Simd>(&mut self, simd: S, quotes: u64, controls: u64) {
        self.strings(simd, quotes & !self.escaped, controls);
        self.escaped = 0;
    }

    /// Takes in one block and returns its string bytes.
    #[inline(always)]
    fn strings<S: Simd>(&mut self, simd: S, quotes: u64, controls: u64) -> u64 {
        let inside = string_spans(simd, quotes) ^ self.in_string;
        self.controls |= controls & inside;
        self.in_string = ((inside as i64) >> 63) as u64;
        inside
    }
}

/// The last bytes of the text, filled up with spaces.
#[cold]
pub(crate) fn padded<const LEN: usize>(text: &[u8], pos: usize) -> Result<[u8; LEN], ScanError> {
    let rest = text.get(pos..).unwrap_or_default();
    if rest.is_empty() {
        return Err(ScanError::UnexpectedEnd);
    }
    let mut last = [b' '; LEN];
    last[..rest.len()].copy_from_slice(rest);
    Ok(last)
}

/// Tells whether the last byte is a quote that is not escaped.
#[cold]
fn ends_with_quote(text: &[u8]) -> bool {
    match text.split_last() {
        Some((b'"', before)) => before.iter().rev().take_while(|&&b| b == b'\\').count() % 2 == 0,
        _ => false,
    }
}

/// Tells whether this byte can follow a number, `true`, `false` or `null`. Many
/// other characters are taken for one, but none that occurs in any of these.
#[inline(always)]
pub(crate) fn ends_scalar(byte: u8) -> bool {
    // With this bit set, the comma comes before all characters of numbers. As they
    // are, it comes after the plus sign.
    byte | 4 < b'-' || byte | 0x20 > b'z'
}

/// The same for 32 bytes.
#[inline(always)]
pub(crate) fn scalar_ends<S: Simd>(simd: S, bytes: u8x32<S>) -> u32 {
    // As signed numbers, bytes that are not ASCII are less than all others.
    let raised: i8x32<S> = (bytes | u8x32::splat(simd, 4)).bitcast();
    let lower: i8x32<S> = (bytes | u8x32::splat(simd, 0x20)).bitcast();
    (raised.simd_lt(b'-' as i8) | lower.simd_gt(b'z' as i8)).to_bitmask() as u32
}

/// One bit for each quote.
#[inline(always)]
pub(crate) fn quotes<S: Simd>(simd: S, bytes: &[u8; BLOCK]) -> u64 {
    u8x64::load_array_ref(simd, bytes).simd_eq(b'"').to_bitmask()
}

/// Sets the top bit of quotes, backslashes and control characters.
#[inline(always)]
fn marks<S: Simd>(simd: S, bytes: u8x32<S>) -> u8x32<S> {
    let quote_or_slash = bytes.simd_eq(b'"') | bytes.simd_eq(b'\\');
    quote_or_slash.to_vector().bitcast::<u8x32<S>>()
        | u8x32::splat(simd, 0x9F).saturating_sub(bytes)
}

/// One bit for each backslash and each control character.
#[inline(always)]
pub(crate) fn specials<S: Simd>(simd: S, bytes: u8x32<S>) -> u32 {
    let slash: u8x32<S> = bytes.simd_eq(b'\\').to_vector().bitcast();
    // The top bit stays set for bytes below 0x20 only.
    let marked: i8x32<S> = (slash | u8x32::splat(simd, 0x9F).saturating_sub(bytes)).bitcast();
    marked.simd_lt(0).to_bitmask() as u32
}

/// Finds the closing quote of a string whose text starts at `start`, and tells
/// if there are escapes on the way.
#[inline(always)]
pub(crate) fn string_end<S: Simd>(
    simd: S,
    text: &[u8],
    start: usize,
) -> Result<(usize, bool), ScanError> {
    let mut pos = start;
    let mut carry = 0;
    let mut any_slash = false;
    loop {
        let last;
        let bytes = match text.get(pos..).and_then(|t| t.first_chunk::<BLOCK>()) {
            Some(bytes) => bytes,
            None => {
                last = padded(text, pos)?;
                &last
            }
        };
        let block = load(simd, bytes);
        let [a, b] = [marks(simd, block[0]), marks(simd, block[1])];
        if carry != 0 || top_bits([a | b, a | b]) != 0 {
            let slashes = equal(block, b'\\');
            let quotes = equal(block, b'"') & !escaped_bytes(slashes, &mut carry);
            let controls = controls(simd, block);
            // Everything up to the closing quote, or all if it is not here.
            let before = quotes ^ quotes.wrapping_sub(1);
            if controls & before != 0 {
                return Err(ScanError::ControlCharacter);
            }
            any_slash |= slashes & before != 0;
            if quotes != 0 {
                return Ok((pos + quotes.trailing_zeros() as usize, any_slash));
            }
        }
        pos += BLOCK;
    }
}

/// The same for strings without escapes. Also tells if there is anything in it that is
/// not ASCII. `None` means that there is an escape.
#[inline(always)]
pub(crate) fn plain_end<S: Simd>(
    simd: S,
    text: &[u8],
    start: usize,
) -> Result<Option<(usize, bool)>, ScanError> {
    let mut pos = start;
    let mut seen = u8x32::splat(simd, 0);
    loop {
        let last;
        let bytes = match text.get(pos..).and_then(|t| t.first_chunk::<BLOCK>()) {
            Some(bytes) => bytes,
            None => {
                last = padded(text, pos)?;
                &last
            }
        };
        let block = load(simd, bytes);
        let marks = [marks(simd, block[0]), marks(simd, block[1])];
        if high_bits(marks[0] | marks[1]) != 0 {
            let marks = top_bits(marks);
            let before = marks ^ marks.wrapping_sub(1);
            let foreign = top_bits(block) & before != 0 || high_bits(seen) != 0;
            let count = marks.trailing_zeros() as usize % BLOCK;
            return match bytes[count] {
                b'"' => Ok(Some((pos + count, foreign))),
                b'\\' => Ok(None),
                _ => Err(ScanError::ControlCharacter),
            };
        }
        seen |= block[0] | block[1];
        pos += BLOCK;
    }
}

/// Finds the first backslash at or after `start`, or the end of the text.
#[inline(always)]
pub(crate) fn next_slash<S: Simd>(simd: S, text: &[u8], start: usize) -> usize {
    let mut pos = start;
    while let Some(bytes) = text.get(pos..).and_then(|t| t.first_chunk::<32>()) {
        let slashes = u8x32::load_array_ref(simd, bytes).simd_eq(b'\\').to_bitmask();
        if slashes != 0 {
            return pos + slashes.trailing_zeros() as usize;
        }
        pos += 32;
    }
    while text.get(pos).is_some_and(|&b| b != b'\\') {
        pos += 1;
    }
    pos.min(text.len())
}

/// The table entry that lets a first character through; see `find_member`.
/// Returns the position in the table and the bit to set there.
pub(crate) const fn filter_entry(first: u8) -> (usize, u8) {
    let digit = first & 0x0F;
    // Which bits are set once 0x10 has been added? Pick one that few other
    // characters have, and above all neither ':' nor ',', which follow quotes
    // all the time.
    let bit = match first >> 4 {
        7 => 0x80,
        3..=6 if digit != 0x0A => 0x40,
        3 => 0x40,
        2 | 5 | 6 => 0x20,
        _ => 0x10,
    };
    (digit as usize, bit)
}

/// Where a search through the members of an object ended.
pub(crate) enum Stop {
    /// At the opening quote of a key that might be of interest.
    Key(usize),
    /// At the bracket that opens a nested value.
    Open(usize),
    /// After the closing brace of the object.
    End(usize),
}

/// Looks through the members of an object, from `start` on, which is outside of
/// any string and not inside a nested value.
///
/// `filter` says which first characters of keys are of interest. `wide` lets
/// all keys pass that start with a non-ASCII byte.
#[inline(always)]
pub(crate) fn find_member<S: Simd>(
    simd: S,
    text: &[u8],
    start: usize,
    filter: &[u8; 16],
    wide: bool,
) -> Result<Stop, ScanError> {
    // Both kinds of brackets, and the backslash, once 0x20 has been set.
    const MARKS: [u8; 16] = {
        let mut table = [0; 16];
        table[0x0B] = b'{';
        table[0x0C] = b'|';
        table[0x0D] = b'}';
        table
    };
    let mut walk = Walk::new();
    let mut pos = start;
    loop {
        let last;
        let bytes = match text.get(pos..).and_then(|t| t.first_chunk::<{ BLOCK + 1 }>()) {
            Some(bytes) => bytes,
            None => {
                last = padded(text, pos)?;
                &last
            }
        };
        let block = u8x64::from_slice(simd, &bytes[..BLOCK]);
        let next = u8x64::from_slice(simd, &bytes[1..]);
        let quote = block.simd_eq(b'"');
        let look_up = |table: &[u8; 16], bytes: u8x64<S>| {
            let (a, b) = simd.split_u8x64(bytes);
            simd.combine_u8x32(by_low_digit(simd, table, a), by_low_digit(simd, table, b))
        };
        let marks = look_up(&MARKS, block).simd_eq(block | u8x64::splat(simd, 0x20));
        let mut pass = look_up(filter, next) & (next + u8x64::splat(simd, 0x10));
        if wide {
            pass |= next & u8x64::splat(simd, 0x80);
        }
        let first = pass & quote.to_vector().bitcast::<u8x64<S>>();
        let mut quotes = quote.to_bitmask();
        let controls = control_characters(simd, block);
        let (a, b) = simd.split_u8x64(marks.to_vector().bitcast::<u8x64<S>>() | first);
        if !any_bit(simd, a | b) {
            walk.quiet_block(simd, quotes, controls);
            pos += BLOCK;
            continue;
        }

        let marks = marks.to_bitmask();
        let mut first = !first.simd_eq(0).to_bitmask();
        let slashes = marks & block.simd_eq(b'\\').to_bitmask();
        if slashes | walk.escaped != 0 {
            // A key may start with an escaped character, so these are of
            // interest too. The quote can be the last byte of the block before.
            first |= slashes >> 1;
            if slashes & walk.in_string & 1 != 0 && ends_with_quote(&text[start..pos]) {
                return Ok(Stop::Key(pos - 1));
            }
            quotes &= !escaped_bytes(slashes, &mut walk.escaped);
        }
        let earlier = walk.controls;
        let inside = walk.strings(simd, quotes, controls);
        let events = (marks & !inside) | (first & quotes & inside);
        if events != 0 {
            let before = events ^ (events - 1);
            if earlier | (controls & inside & before) != 0 {
                return Err(ScanError::ControlCharacter);
            }
            let i = events.trailing_zeros() as usize;
            return match bytes[i] {
                b'"' => Ok(Stop::Key(pos + i)),
                b'{' | b'[' => Ok(Stop::Open(pos + i)),
                b'}' => Ok(Stop::End(pos + i + 1)),
                _ => Err(ScanError::Syntax),
            };
        }
        pos += BLOCK;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_match_a_simple_loop() {
        // Every pattern of 12 bytes, placed at both ends of a block.
        for pattern in 0..(1u64 << 12) {
            for shift in [0, 52] {
                for start in [0u64, 1] {
                    let slashes = pattern << shift;
                    let mut carry = start;
                    let got = escaped_bytes(slashes, &mut carry);
                    let (mut want, mut next) = (0u64, start == 1);
                    for i in 0..64 {
                        let escaped = next;
                        want |= (escaped as u64) << i;
                        next = !escaped && slashes >> i & 1 == 1;
                    }
                    assert_eq!((got, carry), (want, next as u64), "{slashes:b}");
                }
            }
        }
    }

    #[test]
    fn spans_run_from_quote_to_quote() {
        let level = fearless_simd::Level::new();
        let mut seed = 1u64;
        for round in 0..20_000u64 {
            seed = seed.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(round | 1);
            let quotes = seed & seed.rotate_left(17) & seed.rotate_left(41);
            for start in [0u64, u64::MAX] {
                let (mut want, mut open) = (0u64, start != 0);
                for i in 0..64 {
                    open ^= quotes >> i & 1 == 1;
                    want |= (open as u64) << i;
                }
                assert_eq!(prefix_xor(quotes) ^ start, want);
                let got =
                    crate::simd::with_simd!(level, simd => string_spans(simd, quotes) ^ start);
                assert_eq!(got, want, "{quotes:b} {start}");
            }
        }
    }

    #[test]
    fn numbers_and_words_end_where_they_should() {
        for byte in 0..=u8::MAX {
            let ends = ends_scalar(byte);
            for level in [fearless_simd::Level::new(), fearless_simd::Level::baseline()] {
                let got = crate::simd::with_simd!(level, simd => {
                    scalar_ends(simd, u8x32::splat(simd, byte))
                });
                assert_eq!(got, if ends { u32::MAX } else { 0 }, "{byte:#x}");
            }
            assert!(!ends || !b"0123456789+-.eEtruefalsenull".contains(&byte), "{byte:#x}");
            assert!(ends || !b",]} \n\r\t".contains(&byte), "{byte:#x}");
        }
    }

    #[test]
    fn filter_never_misses_a_first_character() {
        for first in 0x20..0x80u8 {
            let (digit, bit) = filter_entry(first);
            assert!(first.wrapping_add(0x10) & bit != 0, "{first:#x}");
            assert_eq!(digit, (first & 0x0F) as usize);
        }
        // The characters that follow closing quotes must not get in by accident.
        for first in (0x20..0x80u8).filter(|c| !b":,".contains(c)) {
            let (digit, bit) = filter_entry(first);
            for c in *b":," {
                let passes = (c & 0x0F) as usize == digit && c.wrapping_add(0x10) & bit != 0;
                assert!(!passes, "{} lets {} through", first as char, c as char);
            }
        }
    }
}
