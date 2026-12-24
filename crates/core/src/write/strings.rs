//! How strings are written.

use std::hint::cold_path;

use fearless_simd::prelude::*;
use fearless_simd::{i8x32, mask8x32, u8x16, u8x32, u64x2};

use crate::simd::Simd;
use crate::write::escapes::{put_block, put_few, put_long};
use crate::write::open::Room;
use crate::write::rows::Work;
use crate::write::{Full, Gap, LONG, Out, ToJson, Window};

/// Room for 64 bytes that are all escaped, in whatever way, and a little more.
pub(super) type Escaped = [u8; 6 * 64 + 16];

/// A part of some room, from `at` on.
#[inline(always)]
pub(super) fn part<const LEN: usize>(room: &mut [u8], at: usize) -> &mut [u8; LEN] {
    room[at..].first_chunk_mut().expect("there is more room than that")
}

/// Finds characters that need an escape: quotes, backslashes and control
/// characters. Collects them over several chunks before it has to look.
struct Watch<S: Simd> {
    lowest: i8x32<S>,
    slashes: mask8x32<S>,
}

/// After this, control characters and quotes are the lowest ones of all, up to
/// `LOWEST`. They count as signed because processors can compare that faster.
#[inline(always)]
pub(super) fn turn<S: Simd>(simd: S, bytes: u8x32<S>) -> i8x32<S> {
    (bytes ^ u8x32::splat(simd, TURN)).bitcast()
}

pub(super) const TURN: u8 = 0x82;
pub(super) const LOWEST: i8 = (b'"' ^ TURN) as i8;

impl<S: Simd> Watch<S> {
    #[inline(always)]
    fn new(simd: S) -> Self {
        Watch { lowest: i8x32::splat(simd, i8::MAX), slashes: mask8x32::splat(simd, false) }
    }

    /// Copies a chunk and looks at it on the way.
    #[inline(always)]
    fn copy(&mut self, simd: S, from: &[u8; 32], to: &mut [u8; 32]) {
        let bytes = u8x32::load_array_ref(simd, from);
        bytes.store_array(to);
        self.look(simd, bytes);
    }

    #[inline(always)]
    fn look(&mut self, simd: S, bytes: u8x32<S>) {
        self.lowest = self.lowest.min(turn(simd, bytes));
        self.slashes |= bytes.simd_eq(b'\\');
    }

    #[inline(always)]
    fn found(&self) -> bool {
        (self.lowest.simd_lt(LOWEST + 1) | self.slashes).any_true()
    }
}

/// Marks the characters that need an escape.
#[inline(always)]
pub(super) fn marks<S: Simd>(simd: S, bytes: u8x32<S>) -> u64 {
    (turn(simd, bytes).simd_lt(LOWEST + 1) | bytes.simd_eq(b'\\')).to_bitmask() as u32 as u64
}

/// Writes the text of a string, with escapes where they are needed.
#[inline(always)]
fn write_string<S: Simd, O: Out>(
    simd: S,
    text: &[u8],
    before: &Gap,
    out: &mut O,
    at: usize,
) -> Result<usize, O::Full> {
    let mut at = before.put_start(out, at)?;
    let room = out.window(&mut at)?;
    let start = before.put_end(room);
    at += start;
    let len = text.len();
    if len >= 32 {
        return write_long(simd, text, out, at);
    }
    let room: &mut Escaped = part(room, start);
    // Two parts of the same size cover it all.
    let dirty = if let (Some(a), Some(b)) = (text.first_chunk(), text.last_chunk()) {
        let (a, b) = (u8x16::load_array_ref(simd, a), u8x16::load_array_ref(simd, b));
        a.store_array(part(room, 0));
        b.store_array(part(room, len % 16));
        let mut watch = Watch::new(simd);
        watch.look(simd, simd.combine_u8x16(a, b));
        watch.found()
    } else {
        copy_short(simd, text, room)
    };
    if dirty {
        cold_path();
        return Ok(at + put_escaped(simd, text, room));
    }
    Ok(at + len)
}

/// Writes a text with less than 32 bytes that has escapes, and returns how long it is then.
#[inline(never)]
fn put_escaped<S: Simd>(simd: S, text: &[u8], room: &mut Escaped) -> usize {
    simd.vectorize(
        #[inline(always)]
        || put_few::<_, false>(simd, text, room),
    )
}

/// Copies less than 16 bytes and returns whether some of them need an escape.
/// What comes after them in `room` means nothing.
#[inline(always)]
fn copy_short<S: Simd>(simd: S, text: &[u8], room: &mut Escaped) -> bool {
    let len = text.len();
    let both = if let (Some(a), Some(b)) = (text.first_chunk(), text.last_chunk()) {
        let (a, b) = (u64::from_le_bytes(*a), u64::from_le_bytes(*b));
        *part(room, 0) = a.to_le_bytes();
        *part(room, len % 8) = b.to_le_bytes();
        [a, b]
    } else if let (Some(a), Some(b)) = (text.first_chunk(), text.last_chunk()) {
        let (a, b) = (u32::from_le_bytes(*a), u32::from_le_bytes(*b));
        *part(room, 0) = a.to_le_bytes();
        *part(room, len % 4) = b.to_le_bytes();
        [a as u64 | (b as u64) << 32; 2]
    } else if len > 0 {
        // With one or two bytes, some of these are the same.
        let all = u32::from_le_bytes([text[0], text[len / 2], text[len - 1], text[len - 1]]);
        *part(room, 0) = all.to_le_bytes();
        [all as u64 | (all as u64) << 32; 2]
    } else {
        return false;
    };
    let both: u8x16<S> = u64x2::load_array(simd, both).bitcast();
    let mut watch = Watch::new(simd);
    watch.look(simd, simd.combine_u8x16(both, both));
    watch.found()
}

/// Writes a text with at least 32 bytes.
#[inline(always)]
fn write_long<S: Simd, O: Out>(
    simd: S,
    text: &[u8],
    out: &mut O,
    mut at: usize,
) -> Result<usize, O::Full> {
    if text.len() < 64 {
        let room = out.window(&mut at)?;
        let mut watch = Watch::new(simd);
        if let (Some(first), Some(last)) = (text.first_chunk(), text.last_chunk()) {
            watch.copy(simd, first, part(room, 0));
            watch.copy(simd, last, part(room, text.len() - 32));
        }
        if watch.found() {
            cold_path();
            return Ok(at + write_end(simd, text, part(room, 0)));
        }
        return Ok(at + text.len());
    }
    if text.len() > LONG {
        cold_path();
        return write_dirty(simd, text, out, at);
    }
    // The first block is the short one. This way all others are whole.
    let first = (text.len() - 1) % 64 + 1;
    let room = out.long_window(&mut at, text.len())?;
    if let (Some(from), Some(to)) = (text.first_chunk(), room.first_chunk_mut())
        && copy_block(simd, from, to)
    {
        return write_dirty(simd, text, out, at);
    }
    let blocks = text[first..].as_chunks::<64>().0;
    let rooms = room[first..].as_chunks_mut::<64>().0;
    for (i, (from, to)) in blocks.iter().zip(rooms).enumerate() {
        if copy_block(simd, from, to) {
            let done = first + 64 * i;
            return write_dirty(simd, &text[done..], out, at + done);
        }
    }
    Ok(at + text.len())
}

/// Copies 64 bytes and returns whether some of them need an escape.
#[inline(always)]
fn copy_block<S: Simd>(simd: S, from: &[u8; 64], to: &mut [u8; 64]) -> bool {
    let mut watch = Watch::new(simd);
    for (from, to) in from.as_chunks().0.iter().zip(to.as_chunks_mut().0) {
        watch.copy(simd, from, to);
    }
    watch.found()
}

/// Marks the characters that need an escape in a text of 32 to 64 bytes.
#[inline(always)]
fn marks_of<S: Simd>(simd: S, text: &[u8]) -> u64 {
    let (Some(first), Some(last)) = (text.first_chunk(), text.last_chunk()) else { return 0 };
    let (first, last) = (u8x32::load_array_ref(simd, first), u8x32::load_array_ref(simd, last));
    marks(simd, first) | marks(simd, last) << ((text.len() - 32) % 64)
}

/// Copies 64 bytes, and marks the characters that need an escape.
#[inline(always)]
fn copy_marked<S: Simd>(simd: S, block: &[u8; 64], room: &mut Escaped) -> u64 {
    let mut found = 0;
    for i in [0, 32] {
        let half = u8x32::from_slice(simd, &block[i..][..32]);
        half.store_array(part(room, i));
        found |= marks(simd, half) << i;
    }
    found
}

/// Usually there are only a few escapes, and then each of them moves what comes after it. If 64
/// bytes have more of them than this, `write::escapes` is faster. What is written that way is in
/// functions of its own: they use so many registers that it takes time to save them.
const FEW: usize = 4;

/// Writes a text with at least 32 bytes that has escapes.
#[inline(never)]
fn write_dirty<S: Simd, O: Out>(
    simd: S,
    text: &[u8],
    out: &mut O,
    at: usize,
) -> Result<usize, O::Full> {
    simd.vectorize(
        #[inline(always)]
        || write_blocks(simd, text, out, at),
    )
}

#[inline(always)]
fn write_blocks<S: Simd, O: Out>(
    simd: S,
    text: &[u8],
    out: &mut O,
    mut at: usize,
) -> Result<usize, O::Full> {
    if text.len() < 64 {
        return Ok(at + write_end(simd, text, part(out.window(&mut at)?, 0)));
    }
    // The first block is the short one. This way all others are whole.
    let mut len = (text.len() - 1) % 64 + 1;
    let mut left = text;
    while let Some(block) = left.first_chunk::<64>() {
        let room: &mut Escaped = part(out.window(&mut at)?, 0);
        let mut found = copy_marked(simd, block, room);
        if found == 0 {
            at += len;
        } else if left.len() == 64 {
            return Ok(at + write_end(simd, block, room));
        } else {
            found &= u64::MAX >> (64 - len);
            let more = found.count_ones() as usize;
            if more > FEW {
                return write_many(simd, left, out, at);
            }
            at += if write_few(found, left, room) {
                len + more
            } else {
                cold_path();
                write_slowly(&block[..len], room)
            };
        }
        left = &left[len..];
        len = 64;
    }
    Ok(at)
}

/// Puts up to `FEW` escapes into a block that is there without them. The text goes on for at least
/// 64 bytes after it. Returns false if some of them have more than two characters.
#[inline(always)]
fn write_few(mut found: u64, text: &[u8], room: &mut Escaped) -> bool {
    let more = found.count_ones();
    let mut all = write_pair(&mut found, text, 0, room);
    if more > 2 {
        all |= write_pair(&mut found, text, 2, room);
    }
    all >> 56 <= 1
}

/// Puts the next two escapes there, which come after `before` others. Each of them moves the rest
/// by one. If there is only one left, or none, the others get a place after the end, where they do
/// no harm: with a text that is new to it, a processor could not guess how many there are. Returns
/// all bits of what has been written.
#[inline(always)]
fn write_pair(found: &mut u64, text: &[u8], before: usize, room: &mut Escaped) -> u64 {
    // The text goes on after the block, so there is something to read here, and what is written for
    // it comes after the end of the block.
    let end = text.len() - 32;
    let mut all = 0;
    for before in [before, before + 1] {
        let after = found.trailing_zeros() as usize + 1;
        *found &= found.wrapping_sub(1);
        let i = after.min(end);
        let escape = ESCAPES[text[i - 1] as usize];
        all |= escape;
        *part(room, i - 1 + before) = escape.to_le_bytes();
        for i in [i, (after + 32).min(end)] {
            let rest = text[i..].first_chunk::<32>().expect("this is not after the end");
            *part(room, i + 1 + before) = *rest;
        }
    }
    all
}

/// Writes a text of 32 to 64 bytes that has escapes, and returns how long it is then.
#[inline(never)]
fn write_end<S: Simd>(simd: S, text: &[u8], room: &mut Escaped) -> usize {
    simd.vectorize(
        #[inline(always)]
        || put_long(simd, text, marks_of(simd, text), room),
    )
}

/// Writes a text with at least 64 bytes that has many escapes.
#[inline(never)]
fn write_many<S: Simd, O: Out>(
    simd: S,
    text: &[u8],
    out: &mut O,
    mut at: usize,
) -> Result<usize, O::Full> {
    simd.vectorize(
        #[inline(always)]
        || {
            let mut len = (text.len() - 1) % 64 + 1;
            let mut left = text;
            while let Some(block) = left.first_chunk() {
                let room = part(out.window(&mut at)?, 0);
                let found = copy_marked(simd, block, room);
                at += if found == 0 {
                    len
                } else {
                    put_block(simd, block, len, found & u64::MAX >> (64 - len), room)
                };
                left = &left[len..];
                len = 64;
            }
            Ok(at)
        },
    )
}

/// Writes a text and its quotes. It has to be UTF-8 already.
#[inline(never)]
pub fn write_text<S: Simd, O: Out>(
    simd: S,
    text: &[u8],
    out: &mut O,
    at: usize,
) -> Result<usize, O::Full> {
    simd.vectorize(
        #[inline(always)]
        || {
            let at = write_string(simd, text, const { &Gap::new("\"") }, out, at)?;
            const { &Gap::new("\"") }.put(out, at)
        },
    )
}

/// Some room of which there is never more.
pub(super) struct Fixed<'a>(pub(super) &'a mut [u8]);

impl Out for Fixed<'_> {
    type Full = Full;

    #[inline(always)]
    fn window(&mut self, at: &mut usize) -> Result<&mut Window, Full> {
        self.0.get_mut(*at..).and_then(|room| room.first_chunk_mut()).ok_or(Full)
    }

    fn all(&mut self) -> &mut [u8] {
        self.0
    }

    fn window_and_work(
        &mut self,
        _at: &mut usize,
        _len: usize,
    ) -> Result<(&mut [u8], &mut Work), Full> {
        Err(Full)
    }
}

/// Writes a text and its quotes to `room[1..]`, and returns where that ends. If it has more than
/// 511 bytes, or if there are too many escapes, this returns `None`, and what is in the room then
/// means nothing.
#[inline(never)]
pub fn put_text<S: Simd>(simd: S, text: &[u8], room: &mut Room) -> Option<usize> {
    simd.vectorize(
        #[inline(always)]
        || {
            let len = text.len();
            room[1] = b'"';
            let is_dirty = if let Some(last) = text.last_chunk::<32>() {
                if len > 511 {
                    return None;
                }
                let mut watch = Watch::new(simd);
                let to = room[2..].as_chunks_mut::<32>().0;
                for (from, to) in text.as_chunks::<32>().0.iter().zip(to) {
                    watch.copy(simd, from, to);
                }
                watch.copy(simd, last, part(room, 2 + (len - 32) % 512));
                watch.found()
            } else {
                // Those that have nothing to escape usually do not get here.
                let end = 2 + put_few::<_, false>(simd, text, part(room, 2));
                room[end % 512] = b'"';
                return Some(end + 1);
            };
            if is_dirty {
                return put_dirty(simd, text, room);
            }
            let end = 2 + len % 512;
            room[end] = b'"';
            Some(end + 1)
        },
    )
}

/// The same for a text with at least 32 bytes that has escapes. The first quotes are there already.
#[inline(never)]
fn put_dirty<S: Simd>(simd: S, text: &[u8], room: &mut Room) -> Option<usize> {
    let end = write_dirty(simd, text, &mut Fixed(room), 2).ok()?;
    *room.get_mut(end)? = b'"';
    Some(end + 1)
}

/// Writes a text of up to 64 bytes, one after the other, and returns how long it
/// is then.
#[inline(never)]
pub(super) fn write_slowly(text: &[u8], room: &mut Escaped) -> usize {
    let mut at = 0;
    for &byte in text {
        let escape = ESCAPES[byte as usize];
        let bytes = if escape == 0 { byte as u64 } else { escape };
        *part(room, at) = bytes.to_le_bytes();
        at += 1 + (escape >> 56) as usize;
    }
    at
}

/// What to write for each byte that needs an escape. The highest byte says how
/// much longer that is than the byte itself.
pub(super) static ESCAPES: [u64; 256] = {
    let mut table = [0; 256];
    let mut byte = 0;
    while byte < 0x20 {
        let digits = b"0123456789abcdef";
        let (high, low) = (digits[byte >> 4], digits[byte & 15]);
        table[byte] = u64::from_le_bytes([b'\\', b'u', b'0', b'0', high, low, 0, 5]);
        byte += 1;
    }
    let short = [
        (0x08, b'b'),
        (0x09, b't'),
        (0x0A, b'n'),
        (0x0C, b'f'),
        (0x0D, b'r'),
        (b'"' as usize, b'"'),
        (b'\\' as usize, b'\\'),
    ];
    let mut i = 0;
    while i < short.len() {
        table[short[i].0] = u64::from_le_bytes([b'\\', short[i].1, 0, 0, 0, 0, 0, 1]);
        i += 1;
    }
    table
};

impl ToJson for str {
    const START: Gap = Gap::new("\"");
    const END: Gap = Gap::new("\"");
    const PLAIN: bool = true;

    #[inline(always)]
    fn write_json<S: Simd, O: Out>(
        &self,
        simd: S,
        before: &Gap,
        out: &mut O,
        at: usize,
    ) -> Result<usize, O::Full> {
        write_string(simd, self.as_bytes(), before, out, at)
    }
}

#[cfg(test)]
mod tests {
    use fearless_simd::Level;

    use super::*;
    use crate::simd::with_simd;
    use crate::write::{Sink, Stage, Staged};

    impl Sink for Vec<u8> {
        fn add(&mut self, text: &[u8]) {
            self.extend_from_slice(text);
        }
    }

    struct Checks {
        level: Level,
        stage: Stage,
    }

    impl Checks {
        /// Writes a text in all ways there are, and compares it with what Serde makes of it.
        fn check(&mut self, text: &str) {
            let right = serde_json::to_vec(text).unwrap();
            let text = text.as_bytes();
            // The second time, the output has to move on somewhere in the text.
            for start in [1, Stage::SIZE - text.len() % 1000] {
                self.stage.room.0[..start].fill(0xEE);
                let mut done = Vec::new();
                let out = &mut Staged { stage: &mut self.stage, sink: &mut done };
                let Ok(end) = with_simd!(self.level, simd => write_text(simd, text, out, start));
                done.extend_from_slice(&self.stage.room.0[..end]);
                assert_eq!(done[start..], right);
                assert!(done[..start].iter().all(|&byte| byte == 0xEE));
            }
            let mut room = [0xEE; 1024];
            match with_simd!(self.level, simd => put_text(simd, text, &mut room)) {
                Some(end) => assert_eq!(room[1..end], right),
                // There is not enough room for more than this.
                None => assert!(right.len() > 512),
            }
            assert_eq!(room[0], 0xEE);
        }
    }

    fn on_all_levels() -> [Checks; 2] {
        [Level::new(), Level::baseline()].map(|level| Checks { level, stage: Stage::new() })
    }

    const ODD: [char; 18] = [
        '\0', '\x01', '\x07', '\x08', '\t', '\n', '\x0B', '\x0C', '\r', '\x0E', '\x1F', ' ', '!',
        '"', '#', '[', '\\', '\x7F',
    ];

    #[test]
    fn each_escape_at_each_place() {
        for mut checks in on_all_levels() {
            for around in ["abcdefg hijk,lmno", "aé漢b🎄", "\"", "x\\\n"] {
                for len in 0..150 {
                    let plain: Vec<char> = around.chars().cycle().take(len).collect();
                    checks.check(&plain.iter().collect::<String>());
                    for i in 0..len {
                        let mut text = plain.clone();
                        text[i] = ODD[(i + len) % ODD.len()];
                        checks.check(&text.iter().collect::<String>());
                    }
                }
            }
            for &odd in &ODD {
                for len in (1..70).chain([127, 128, 129, 200]) {
                    for i in 0..len {
                        let mut text = vec!['a'; len];
                        text[i] = odd;
                        checks.check(&text.iter().collect::<String>());
                    }
                }
            }
        }
    }

    #[test]
    fn many_escapes() {
        let mut n = 1u64;
        let mut next = |below: usize| {
            n = n.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (n >> 33) as usize % below
        };
        for mut checks in on_all_levels() {
            for &odd in &ODD {
                for len in (0..100).chain([500, 509, 510, 511, 512, 513, 1000]) {
                    checks.check(&odd.to_string().repeat(len));
                }
            }
            for round in 0..20_000 {
                // Some have an escape at almost every place, some have hardly any.
                let often = 1 + next(40);
                let len = next(if round % 10 == 0 { 2000 } else { 130 });
                let mut random = |_| match next(often) {
                    0 => ODD[next(ODD.len())],
                    1 => 'é',
                    _ => 'a',
                };
                checks.check(&(0..len).map(&mut random).collect::<String>());
            }
        }
    }
}
