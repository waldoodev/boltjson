//! Resolving the escapes in strings.

use fearless_simd::prelude::*;
use fearless_simd::u8x32;

use crate::read::scan::{ScanError, high_bits, padded, specials};
use crate::simd::Simd;

/// Something that text can be added to.
pub(crate) trait Sink {
    fn add(&mut self, text: &str);
    fn add_char(&mut self, c: char);
}

impl Sink for String {
    #[inline(always)]
    fn add(&mut self, text: &str) {
        self.push_str(text);
    }
    #[inline(always)]
    fn add_char(&mut self, c: char) {
        self.push(c);
    }
}

impl Sink for bumpalo::collections::String<'_> {
    #[inline(always)]
    fn add(&mut self, text: &str) {
        self.push_str(text);
    }
    #[inline(always)]
    fn add_char(&mut self, c: char) {
        self.push(c);
    }
}

/// What the character after a backslash means. All others are 0, and so is the `u`.
const MEANINGS: [u8; 256] = {
    let mut meanings = [0; 256];
    let pairs = [
        (b'"', b'"'),
        (b'\\', b'\\'),
        (b'/', b'/'),
        (b'b', 8),
        (b'f', 12),
        (b'n', b'\n'),
        (b'r', b'\r'),
        (b't', b'\t'),
    ];
    let mut i = 0;
    while i < pairs.len() {
        meanings[pairs[i].0 as usize] = pairs[i].1;
        i += 1;
    }
    meanings
};

/// The values of the hex digits. All others have more than four bits.
const DIGITS: [u8; 256] = {
    let mut digits = [0xFF; 256];
    let mut i = 0;
    while i < 16 {
        digits[b"0123456789abcdef"[i] as usize] = i as u8;
        digits[b"0123456789ABCDEF"[i] as usize] = i as u8;
        i += 1;
    }
    digits
};

/// Four hex digits at `at`.
#[inline(always)]
fn hex4(text: &[u8], at: usize) -> Option<u32> {
    let digits: &[u8; 4] = text.get(at..)?.first_chunk()?;
    let [a, b, c, d] = digits.map(|digit| DIGITS[digit as usize] as u32);
    (a | b | c | d < 16).then_some(a << 12 | b << 8 | c << 4 | d)
}

/// The character whose digits start at `at`, right after `\u`, and where it ends.
#[inline(always)]
fn character(text: &[u8], at: usize) -> Option<(char, usize)> {
    match hex4(text, at)? {
        // This is only the first half of it. The other one has to follow.
        high @ 0xD800..0xDC00 => {
            if text.get(at + 4..at + 6)? != b"\\u" {
                return None;
            }
            let low = hex4(text, at + 6)?.checked_sub(0xDC00).filter(|&low| low < 0x400)?;
            Some((char::from_u32(0x10000 + ((high - 0xD800) << 10) + low)?, at + 10))
        }
        code => Some((char::from_u32(code)?, at + 4)),
    }
}

/// Resolves the escapes in the text of a string. Returns `None` if one is wrong.
pub(crate) fn unescape(raw: &str) -> Option<String> {
    let mut out = String::with_capacity(raw.len());
    let next_slash = |at: usize| raw[at..].find('\\').map_or(raw.len(), |i| at + i);
    unescape_into(raw, &mut out, next_slash)?;
    Some(out)
}

/// The same with a fast way to find the next backslash. Escapes are always
/// longer than what they stand for, so `out` never gets longer than `raw`.
#[inline(always)]
pub(crate) fn unescape_into(
    raw: &str,
    out: &mut impl Sink,
    next_slash: impl Fn(usize) -> usize,
) -> Option<()> {
    let bytes = raw.as_bytes();
    let mut at = 0;
    loop {
        let slash = next_slash(at);
        out.add(raw.get(at..slash)?);
        let Some(&code) = bytes.get(slash + 1) else {
            // Either the end of the text, or a lone backslash there.
            return (slash == raw.len()).then_some(());
        };
        at = slash + 2;
        out.add_char(match MEANINGS[code as usize] {
            0 if code == b'u' => {
                let (c, end) = character(bytes, at)?;
                at = end;
                c
            }
            0 => return None,
            meaning => meaning as char,
        });
    }
}

/// A string whose escapes have been resolved.
pub(crate) struct Resolved {
    /// Where its closing quote is.
    pub(crate) end: usize,
    /// How long the text is.
    pub(crate) len: usize,
    /// Is there anything in it that is not ASCII?
    pub(crate) foreign: bool,
}

/// Puts the text of a string into `out`, up to the closing quote and without its escapes.
///
/// This does not check if it is UTF-8. It is if it was before: what stands for an escape
/// is a whole character, so it can neither repair nor break the ones around it.
#[inline(always)]
pub(crate) fn resolve<S: Simd>(
    simd: S,
    text: &[u8],
    start: usize,
    out: &mut Vec<u8>,
) -> Result<Resolved, ScanError> {
    let (mut at, mut len, mut foreign) = (start, 0, false);
    loop {
        let last;
        let bytes = match text.get(at..).and_then(|text| text.first_chunk::<32>()) {
            Some(bytes) => bytes,
            None => {
                last = padded(text, at)?;
                &last
            }
        };
        // Copy first, and look at it then. There has to be room for one more character.
        let Some(room) = out.get_mut(len..).and_then(|out| out.first_chunk_mut::<36>()) else {
            grow(out)?;
            continue;
        };
        let block = u8x32::load_array_ref(simd, bytes);
        block.store_slice(&mut room[..32]);
        let marks = block.simd_eq(b'"').to_bitmask() as u32 | specials(simd, block);
        let before = marks.wrapping_sub(1) & !marks;
        foreign |= high_bits(block) & before != 0;
        if marks == 0 {
            (at, len) = (at + 32, len + 32);
            continue;
        }
        let count = marks.trailing_zeros() as usize % 32;
        (at, len) = (at + count, len + count);
        match bytes[count] {
            b'"' => return Ok(Resolved { end: at, len, foreign }),
            b'\\' => {}
            _ => return Err(ScanError::ControlCharacter),
        }
        let code = *text.get(at + 1).ok_or(ScanError::UnexpectedEnd)?;
        let meaning = MEANINGS[code as usize];
        if meaning != 0 {
            room[count] = meaning;
            (at, len) = (at + 2, len + 1);
        } else if code == b'u' {
            let (c, end) = character(text, at + 2).ok_or(ScanError::Syntax)?;
            len += c.encode_utf8(&mut room[count..count + 4]).len();
            at = end;
            foreign |= !c.is_ascii();
        } else {
            return Err(ScanError::Syntax);
        }
    }
}

#[cold]
#[inline(never)]
fn grow(out: &mut Vec<u8>) -> Result<(), ScanError> {
    let more = out.len() + 512;
    out.try_reserve_exact(more).map_err(|_| ScanError::NoMemory)?;
    out.resize(out.len() + more, 0);
    Ok(())
}

#[cfg(test)]
mod tests {
    use fearless_simd::Level;

    use super::*;
    use crate::simd::with_simd;

    /// Resolves a string in all the ways there are. The quotes around it are added here.
    fn resolved(raw: &str) -> Option<String> {
        let plain = unescape(raw);
        for level in [Level::new(), Level::baseline()] {
            // What comes after the string must not matter, and neither must its place.
            for (before, after) in [("\"", "\""), (" \"", "\", \"é\\\\\"]"), ("[\"", "\"ąb\"c\"")]
            {
                let text = [before, raw, after].concat();
                let (bytes, start) = (text.as_bytes(), before.len());
                let mut out = Vec::new();
                let result = with_simd!(level, simd => resolve(simd, bytes, start, &mut out));
                match result {
                    Ok(Resolved { end, len, foreign }) => {
                        assert_eq!(end, start + raw.len(), "{raw}");
                        let text = str::from_utf8(&out[..len]).unwrap();
                        assert_eq!(Some(text), plain.as_deref(), "{raw}");
                        assert_eq!(foreign, !text.is_ascii(), "{raw}");
                    }
                    Err(_) => assert_eq!(plain, None, "{raw}"),
                }
            }
        }
        plain
    }

    #[test]
    fn escapes_are_resolved() {
        let same = |raw: &str, want: &str| assert_eq!(resolved(raw).as_deref(), Some(want));
        same("", "");
        same("plain", "plain");
        same(r#"\"\\\/\b\f\n\r\t"#, "\"\\/\u{8}\u{c}\n\r\t");
        same(r"a\u00e9b", "aéb");
        same(r"\uD83D\uDE00!", "😀!");
        same(r"\u0000", "\0");
        same(r"\u20aC\uffff\u007F", "€\u{ffff}\u{7f}");
    }

    #[test]
    fn wrong_escapes_are_refused() {
        for raw in [
            r"\x",
            r"\u",
            r"\u12",
            r"\u12g4",
            r"\uD83D",
            r"\uD83Dx",
            r"\uD83D\n",
            r"\uD83D\u0041",
            r"\uDE00",
            r"\uD83D\uD83D",
            r"\u+123",
            r"\U0041",
        ] {
            assert_eq!(resolved(raw), None, "{raw}");
        }
        // With a quote after it, the last backslash means something else.
        assert_eq!(unescape(r"\"), None);
        assert_eq!(unescape(r"a\"), None);
    }

    #[test]
    fn escapes_are_resolved_at_all_places() {
        let parts = [r"\n", r"\\", r#"\""#, r"\u0105", r"\ud83d\ude00", "é", "→", "😀", "x"];
        for front in 0..70 {
            for part in parts {
                for between in [0, 1, 5, 31] {
                    let (front, between) = ("a".repeat(front), "b".repeat(between));
                    let raw = [&front, part, &between, part, part].concat();
                    assert!(resolved(&raw).is_some());
                    assert_eq!(resolved(&[&raw, r"\q", &between].concat()), None);
                }
            }
        }
    }

    #[test]
    fn strings_have_to_end() {
        let level = Level::new();
        let resolve = |text: &[u8]| {
            let mut out = Vec::new();
            with_simd!(level, simd => resolve(simd, text, 1, &mut out)).map(|resolved| resolved.len)
        };
        for len in 0..70 {
            let text = [&b"\""[..], &b"a".repeat(len)].concat();
            let with = |end: &[u8]| resolve(&[&text, end].concat());
            assert_eq!(with(b""), Err(ScanError::UnexpectedEnd));
            assert_eq!(with(b"\\"), Err(ScanError::UnexpectedEnd));
            assert_eq!(with(b"\\\""), Err(ScanError::UnexpectedEnd));
            assert_eq!(with(b"\n\""), Err(ScanError::ControlCharacter));
            assert_eq!(with(b"\0\""), Err(ScanError::ControlCharacter));
            assert_eq!(with(b"\x1f\""), Err(ScanError::ControlCharacter));
            assert_eq!(with(b"\x7f\""), Ok(len + 1));
        }
    }
}
