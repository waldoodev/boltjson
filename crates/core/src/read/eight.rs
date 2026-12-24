//! Looking at eight bytes at once, for code that is not worth a vector.
//!
//! A mark is the top bit of a byte. Only the first one is right for sure, there can be wrong ones
//! after it.

/// The same byte eight times.
const fn all(byte: u8) -> u64 {
    byte as u64 * 0x0101_0101_0101_0101
}

/// Marks each byte that is this one.
#[inline(always)]
pub(crate) fn equal(bytes: u64, byte: u8) -> u64 {
    below(bytes ^ all(byte), 1)
}

/// Marks each byte that is smaller than this one, which is ASCII.
#[inline(always)]
pub(crate) fn below(bytes: u64, limit: u8) -> u64 {
    bytes.wrapping_sub(all(limit)) & !bytes & all(0x80)
}

/// Marks what cannot be in a string as it is.
#[inline(always)]
pub(crate) fn special(bytes: u64) -> u64 {
    equal(bytes, b'"') | equal(bytes, b'\\') | below(bytes, 0x20)
}

/// Marks double quotes, backslashes, and the brackets of objects and lists. It also marks `|`.
#[inline(always)]
pub(crate) fn quote_or_bracket(bytes: u64) -> u64 {
    // With this bit, both kinds of brackets are the same, and the backslash is between them.
    let small = (bytes | all(0x20)) & all(0x7F);
    let is_first = small + all(0x80 - b'{');
    let is_behind = small + all(0x80 - b'}' - 1);
    equal(bytes, b'"') | is_first & !is_behind & !bytes & all(0x80)
}

/// The first marked place from here on, or the end of the text.
#[inline(always)]
pub(crate) fn find(text: &[u8], start: usize, marks: impl Fn(u64) -> u64) -> usize {
    let mut at = start;
    while let Some(&bytes) = text.get(at..).and_then(|rest| rest.first_chunk()) {
        let found = marks(u64::from_le_bytes(bytes));
        if found != 0 {
            return at + found.trailing_zeros() as usize / 8;
        }
        at += 8;
    }
    // The last ones, and only zeros after them.
    let rest = text.get(at..).unwrap_or_default();
    let bytes = match text.last_chunk() {
        Some(last) if !rest.is_empty() => u64::from_le_bytes(*last) >> (64 - 8 * rest.len()),
        _ => rest.iter().rev().fold(0, |bytes, &byte| bytes << 8 | u64::from(byte)),
    };
    at + rest.len().min(marks(bytes).trailing_zeros() as usize / 8)
}

/// How many spaces and tabs there are right before the end of the text.
#[inline(always)]
pub(crate) fn spaces_at_end(text: &[u8]) -> usize {
    let mut rest = text;
    while let Some((before, last)) = rest.split_last_chunk()
        && u64::from_le_bytes(*last) == all(b' ')
    {
        rest = before;
    }
    while let [before @ .., b' ' | b'\t'] = rest {
        rest = before;
    }
    text.len() - rest.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All bytes at all places in texts of all lengths, with all kinds of bytes before them.
    fn check(marks: impl Fn(u64) -> u64, is_marked: impl Fn(u8) -> bool) {
        let others: Vec<u8> = (0..=255).filter(|&byte| !is_marked(byte)).collect();
        for byte in 0..=255 {
            for len in 0..20 {
                for at in 0..len {
                    let before = others.iter().cycle().skip(usize::from(byte) * 7 + len);
                    let mut text: Vec<u8> = before.copied().take(len).collect();
                    text[at] = byte;
                    let first = if is_marked(byte) { at } else { len };
                    for start in 0..=at {
                        assert_eq!(find(&text, start, &marks), first, "{byte} {text:?}");
                    }
                    assert_eq!(find(&text, at + 1, &marks), len, "{byte} {text:?}");
                }
            }
        }
        assert_eq!(find(b"abc", 7, &marks), 7);
        assert_eq!(find(b"", 0, &marks), 0);
    }

    #[test]
    fn the_right_bytes_are_marked() {
        check(special, |byte| byte < 0x20 || b"\"\\".contains(&byte));
        check(quote_or_bracket, |byte| b"\"\\[]{}|".contains(&byte));
        check(|bytes| equal(bytes, b'"'), |byte| byte == b'"');
    }

    #[test]
    fn spaces_are_counted() {
        for count in 0..40 {
            for before in ["", "\n", "abc\n", "{", "\u{a0}"] {
                let text = before.to_owned() + &" ".repeat(count);
                assert_eq!(spaces_at_end(text.as_bytes()), count);
                assert_eq!(spaces_at_end((text + "\t  \t").as_bytes()), count + 4);
            }
        }
    }
}
