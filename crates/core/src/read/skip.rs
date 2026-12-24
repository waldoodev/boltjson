//! Stepping over objects and arrays that nobody asked for.
//!
//! In most programs this is where the time goes, so it is done in two loops. The
//! first one is for text without brackets of the kind that matters and without
//! backslashes, and does as little as possible. As soon as it meets one, the
//! second one takes over, which counts brackets without branching on them:
//! nested values come and go too irregularly for the processor to foresee.

use fearless_simd::prelude::*;
use fearless_simd::u8x32;

use crate::read::scan::{
    BLOCK, Block, ScanError, any_bit, by_low_digit, controls, equal, equal_bytes, escaped_bytes,
    load, padded, string_spans, top_bits,
};
use crate::simd::Simd;

/// Steps over the rest of a container whose opening bracket sits right before
/// `start`: an object, or else an array. Returns the position after its closing
/// bracket.
#[inline(always)]
pub(crate) fn skip_container<S: Simd>(
    simd: S,
    text: &[u8],
    start: usize,
    object: bool,
) -> Result<usize, ScanError> {
    // A backslash and both brackets end in different hex digits, so a table can
    // name the one character of interest for each digit.
    const fn table(open: u8, close: u8) -> [u8; 16] {
        let mut table = [0xFF; 16];
        table[(b'\\' & 0x0F) as usize] = b'\\';
        table[(open & 0x0F) as usize] = open;
        table[(close & 0x0F) as usize] = close;
        table
    }
    let (marks, open, close) = if object {
        (const { &table(b'{', b'}') }, b'{', b'}')
    } else {
        (const { &table(b'[', b']') }, b'[', b']')
    };
    let (blocks, _) = text.get(start..).unwrap_or_default().as_chunks::<BLOCK>();
    // All ones while inside a string at the start of a block, else zero.
    let mut in_string = 0u64;
    // Control characters inside the strings of the blocks so far.
    let mut errors = 0u64;
    let mut at = 0;
    while let Some(bytes) = blocks.get(at) {
        let [a, b] = load(simd, bytes);
        let marked: Block<S> = [
            by_low_digit(simd, marks, a).simd_eq(a).to_vector().bitcast(),
            by_low_digit(simd, marks, b).simd_eq(b).to_vector().bitcast(),
        ];
        if any_bit(simd, marked[0] | marked[1]) {
            break;
        }
        let inside = string_spans(simd, equal([a, b], b'"')) ^ in_string;
        errors |= controls(simd, [a, b]) & inside;
        in_string = (inside as i64 >> 63) as u64;
        at += 1;
    }

    let mut depth = 1;
    let mut escaped = 0;
    loop {
        let last;
        let bytes = match blocks.get(at) {
            Some(bytes) => bytes,
            None => {
                last = padded(text, start + at * BLOCK)?;
                &last
            }
        };
        let block = load(simd, bytes);
        let mut quotes = equal(block, b'"');
        let slash = equal_bytes(block, b'\\');
        if escaped != 0 || any_bit(simd, slash[0] | slash[1]) {
            quotes &= !escaped_bytes(top_bits(slash), &mut escaped);
        }
        let inside = string_spans(simd, quotes) ^ in_string;
        let wrong = controls(simd, block) & inside;
        in_string = (inside as i64 >> 63) as u64;
        let opened = equal(block, open) & !inside;
        let closed = equal(block, close) & !inside;
        if closed.count_ones() as usize >= depth {
            // It may end here. Go through the closing brackets one by one.
            let mut left = closed;
            while left != 0 {
                let before = left ^ (left - 1);
                let (opened, closed) = (opened & before, closed & before);
                if depth + opened.count_ones() as usize == closed.count_ones() as usize {
                    if errors | (wrong & before) != 0 {
                        return Err(ScanError::ControlCharacter);
                    }
                    return Ok(start + at * BLOCK + left.trailing_zeros() as usize + 1);
                }
                left &= left - 1;
            }
        }
        errors |= wrong;
        depth = depth + opened.count_ones() as usize - closed.count_ones() as usize;
        at += 1;
    }
}

/// Large containers that were stepped over before. In real data the same one
/// often comes again: a retweet, an author, a product.
///
/// The text from its start on alone decides where a container ends. So when it
/// has been here before, byte for byte, there is no need to look at it closely.
pub(crate) struct Seen {
    /// Where containers started, and how long they were.
    places: [(u32, u32); Seen::PLACES],
}

impl Seen {
    const PLACES: usize = 64;
    /// This much of a container decides about its place in the table.
    const HEAD: usize = 256;
    /// Smaller ones are not worth it.
    pub(crate) const LEAST: usize = 512;
    /// How many misses in a row it takes to give up on a member.
    pub(crate) const LUCK: u8 = 16;

    #[cold]
    #[inline(never)]
    pub(crate) fn new() -> Self {
        Seen { places: [(0, 0); Seen::PLACES] }
    }

    /// The place in the table for the container at `start`.
    #[inline(always)]
    fn place(text: &[u8], start: usize) -> Option<usize> {
        let head: &[u8; Seen::HEAD] = text.get(start..)?.first_chunk()?;
        let (words, _) = head.as_chunks::<8>();
        // Half of the head is enough to see a difference in any longer value.
        let mut sum = 0u64;
        for i in 0..words.len() / 2 {
            sum = sum.wrapping_add(u64::from_le_bytes(words[2 * i + 1]).rotate_left(i as u32 * 11));
        }
        let mixed = (sum ^ sum >> 32).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        Some((mixed >> 58) as usize % Seen::PLACES)
    }

    /// Returns the end of the container at `start` if it was here before.
    #[inline(always)]
    pub(crate) fn find<S: Simd>(&self, simd: S, text: &[u8], start: usize) -> Option<usize> {
        let (from, len) = self.places[Seen::place(text, start)?];
        let (from, len) = (from as usize, len as usize);
        // It has to be an earlier one, not this one itself.
        if len == 0 || from + len > start {
            return None;
        }
        let (old, new) = (text.get(from..from + len)?, text.get(start..start + len)?);
        same_bytes(simd, old, new).then_some(start + len)
    }

    /// Remembers a container.
    #[inline(always)]
    pub(crate) fn add(&mut self, text: &[u8], start: usize, end: usize) {
        if let Some(place) = Seen::place(text, start)
            && let (Ok(from), Ok(len)) = (u32::try_from(start), u32::try_from(end - start))
        {
            self.places[place] = (from, len);
        }
    }
}

/// Compares two texts of the same length, 128 bytes at a time.
#[inline(always)]
fn same_bytes<S: Simd>(simd: S, a: &[u8], b: &[u8]) -> bool {
    let ((a, a_rest), (b, b_rest)) = (a.as_chunks::<128>(), b.as_chunks::<128>());
    for (a, b) in a.iter().zip(b) {
        let differ = |i: usize| {
            u8x32::from_slice(simd, &a[i..i + 32]) ^ u8x32::from_slice(simd, &b[i..i + 32])
        };
        if any_bit(simd, differ(0) | differ(32) | differ(64) | differ(96)) {
            return false;
        }
    }
    a_rest == b_rest
}
