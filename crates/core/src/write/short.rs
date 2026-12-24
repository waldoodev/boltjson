//! Short strings, written right where they are needed.
//!
//! The usual way uses the widest vectors that a processor has. As a program has to work on
//! others as well, that is always a call to another function, and for just a few letters, the
//! call takes longer than all the rest. This here uses only what all processors of a kind
//! have, so it can be a part of any function.

use fearless_simd::prelude::*;
use fearless_simd::{Level, i8x16, mask8x16, u8x16, u64x2};

use crate::write::strings::{LOWEST, TURN, part};

/// Texts with less bytes than this are short.
pub const SHORT: usize = 32;

/// Room for a short text with whatever is in it, and a little more.
pub type ShortRoom = [u8; 6 * SHORT + 32];

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
type Basic = fearless_simd::x86::Sse2;
#[cfg(target_arch = "aarch64")]
type Basic = fearless_simd::aarch64::Neon;
#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
type Basic = fearless_simd::wasm32::WasmSimd128;
#[cfg(not(any(
    target_arch = "x86",
    target_arch = "x86_64",
    target_arch = "aarch64",
    all(target_arch = "wasm32", target_feature = "simd128")
)))]
type Basic = fearless_simd::Fallback;

/// The vectors that are always there. Asking for them costs nothing, because the compiler
/// knows the answer.
#[inline(always)]
pub(super) fn basic() -> Basic {
    let level = Level::baseline();
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    let basic = level.as_sse2();
    #[cfg(target_arch = "aarch64")]
    let basic = level.as_neon();
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    let basic = level.as_wasm_simd128();
    #[cfg(not(any(
        target_arch = "x86",
        target_arch = "x86_64",
        target_arch = "aarch64",
        all(target_arch = "wasm32", target_feature = "simd128")
    )))]
    let basic = {
        let _ = level;
        Some(fearless_simd::Fallback::new())
    };
    basic.expect("this program was built for processors that have it")
}

/// Writes a text and two more bytes. Returns how long the text is, or `None` if it is not
/// short or if something in it needs an escape. Then what is in the room means nothing.
///
/// This is a function of its own, because otherwise the compiler keeps the constants of it in
/// registers all through the function that uses it, and has to save what was in there before.
#[inline(never)]
pub fn put_short(text: &[u8], after: [u8; 2], room: &mut ShortRoom) -> Option<usize> {
    put_short_here(text, after, room)
}

/// The same as a part of the function that needs it. This is better in loops that write many of
/// them.
#[inline(always)]
pub fn put_short_here(text: &[u8], after: [u8; 2], room: &mut ShortRoom) -> Option<usize> {
    let simd = basic();
    let len = text.len();
    if len >= SHORT {
        return None;
    }
    // Two parts of the same size cover it all.
    let found = if let (Some(a), Some(b)) = (text.first_chunk(), text.last_chunk()) {
        *part::<16>(room, 0) = *a;
        *part::<16>(room, len % 16) = *b;
        marks(simd, u8x16::load_array_ref(simd, a)) | marks(simd, u8x16::load_array_ref(simd, b))
    } else {
        let both = if let (Some(a), Some(b)) = (text.first_chunk(), text.last_chunk()) {
            *part::<8>(room, 0) = *a;
            *part::<8>(room, len % 8) = *b;
            [u64::from_le_bytes(*a), u64::from_le_bytes(*b)]
        } else if let (Some(a), Some(b)) = (text.first_chunk(), text.last_chunk()) {
            *part::<4>(room, 0) = *a;
            *part::<4>(room, len % 4) = *b;
            [u32::from_le_bytes(*a) as u64 | (u32::from_le_bytes(*b) as u64) << 32; 2]
        } else if len > 0 {
            // With one or two bytes, some of these are the same.
            let all = u32::from_le_bytes([text[0], text[len / 2], text[len - 1], text[len - 1]]);
            *part(room, 0) = all.to_le_bytes();
            [all as u64 | (all as u64) << 32; 2]
        } else {
            *part(room, 0) = after;
            return Some(0);
        };
        marks(simd, u64x2::load_array(simd, both).bitcast())
    };
    *part(room, len) = after;
    if found.any_true() { None } else { Some(len) }
}

/// Marks the characters that need an escape.
#[inline(always)]
fn marks(simd: Basic, bytes: u8x16<Basic>) -> mask8x16<Basic> {
    let turned: i8x16<Basic> = (bytes ^ u8x16::splat(simd, TURN)).bitcast();
    turned.simd_lt(LOWEST + 1) | bytes.simd_eq(b'\\')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_texts_are_written_right() {
        let mut texts: Vec<String> = Vec::new();
        for len in 0..SHORT + 2 {
            let plain: String = ('a'..='z').cycle().take(len).collect();
            for i in 0..len {
                for odd in ['"', '\\', '\n', '\0', '\u{1f}', ' ', '\u{7f}', '!', '#', '[', ']'] {
                    let mut text = plain.clone();
                    text.replace_range(i..=i, &odd.to_string());
                    // One more a few places after it.
                    if i + 5 < len {
                        text.replace_range(i + 5..i + 6, "\"");
                    }
                    texts.push(text);
                }
            }
            texts.push(plain);
            texts.push("\u{1}".repeat(len));
            texts.push("é".repeat(len / 2));
        }
        for text in &texts {
            let right = serde_json::to_string(text).unwrap();
            let mut room = [0xEE; 6 * SHORT + 32];
            let len = put_short(text.as_bytes(), *b"\":", &mut room);
            let is_plain = right.len() == text.len() + 2;
            assert_eq!(len, (is_plain && text.len() < SHORT).then_some(text.len()), "{text:?}");
            if let Some(len) = len {
                assert_eq!(&room[..len], text.as_bytes());
                assert_eq!(&room[len..len + 2], b"\":");
            }
        }
    }
}
