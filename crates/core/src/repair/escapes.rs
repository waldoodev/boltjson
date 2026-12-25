//! Writing what is in a string, with the escapes that it needs.

use super::out::Out;
use super::slashes::{Slashes, hex};
use crate::read::eight;

/// What is known about the contents of a string.
#[derive(Clone, Copy, Default)]
pub(super) struct About {
    /// It is the name of a member.
    pub is_name: bool,
    /// The end of the text is missing.
    pub is_cut: bool,
    /// The quote around it, if it is not one of JSON.
    pub quote: Option<u8>,
}

/// What to do with a backslash.
enum Escape {
    /// It is an escape of so many bytes, and everything is right with it.
    Right(usize),
    /// It is a part of the text.
    Slash,
    /// The same with two of them.
    Twice,
    /// So many bytes are too much.
    Drop(usize),
    /// So many bytes stand for this character.
    Char(usize, char),
}

/// The backslash is at `at`.
fn escape(text: &str, at: usize, slashes: &mut Slashes<'_>, about: About) -> Escape {
    use Escape::*;
    let bytes = &text.as_bytes()[at..];
    let Some(&next) = bytes.get(1) else {
        return if about.is_cut { Drop(1) } else { Slash };
    };
    let is_path = slashes.is_in_path(at);
    match next {
        b'\\' if !about.is_name && slashes.is_twice(at) => Twice,
        b'"' | b'\\' | b'/' => Right(2),
        b'u' => match hex(&bytes[2..], 4) {
            Some(0xD800..0xDC00) => {
                let second = bytes[6..].strip_prefix(b"\\u").and_then(|rest| hex(rest, 4));
                let is_start = |(at, &byte): (usize, &u8)| match at {
                    0 => byte == b'\\',
                    1 => byte == b'u',
                    _ => byte.is_ascii_hexdigit(),
                };
                match second {
                    Some(0xDC00..0xE000) => Right(12),
                    None if about.is_cut && bytes[6..].iter().enumerate().all(is_start) => {
                        Drop(bytes.len())
                    }
                    _ => Char(6, char::REPLACEMENT_CHARACTER),
                }
            }
            Some(0xDC00..0xE000) => Char(6, char::REPLACEMENT_CHARACTER),
            Some(_) => Right(6),
            None => {
                let is_start = bytes.len() < 6 && bytes[2..].iter().all(u8::is_ascii_hexdigit);
                if about.is_cut && is_start { Drop(bytes.len()) } else { Slash }
            }
        },
        b'x' => match hex(&bytes[2..], 2).and_then(char::from_u32) {
            Some(c) if !is_path && !slashes.is_code(at, about.quote == Some(b'\'')) => Char(4, c),
            _ => Slash,
        },
        b'n' | b'r' | b't' | b'b' | b'f' if !slashes.is_literal(at) => Right(2),
        b'\'' | b'`' => {
            let is_needed = about.is_name || about.quote == Some(next);
            if !is_needed && slashes.is_quote_of_code(at) { Slash } else { Drop(1) }
        }
        // A backslash at the end of a line only says that the string goes on.
        b'\n' | b'\r' if !slashes.is_long_command(at) => Drop(1),
        b'_' if about.is_name || slashes.is_markdown(at) => Drop(1),
        _ if about.is_name && next.is_ascii_punctuation() => Drop(1),
        _ => Slash,
    }
}

impl Out {
    /// Writes the contents of a string, but not the quotes around it.
    pub fn contents(&mut self, text: &str, about: About) {
        if self.is_trial() {
            return self.add(text);
        }
        let bytes = text.as_bytes();
        let mut slashes = None;
        let mut done = 0;
        let mut at = 0;
        loop {
            at = eight::find(bytes, at, eight::special);
            let Some(&byte) = bytes.get(at) else { break };
            if byte != b'\\' {
                self.add(&text[done..at]);
                self.char(char::from(byte));
                at += 1;
                done = at;
                continue;
            }
            let slashes = slashes.get_or_insert_with(|| Slashes::of(text, about.is_cut));
            let len = match escape(text, at, slashes, about) {
                Escape::Right(len) => {
                    at += len;
                    continue;
                }
                Escape::Slash => {
                    // This is copied with what comes before it, and then there is another one.
                    at += 1;
                    self.add(&text[done..at]);
                    done = at - 1;
                    continue;
                }
                Escape::Twice => {
                    at += 2;
                    self.add(&text[done..at]);
                    done = at - 2;
                    continue;
                }
                Escape::Drop(len) => {
                    self.add(&text[done..at]);
                    len
                }
                Escape::Char(len, c) => {
                    self.add(&text[done..at]);
                    self.char(c);
                    len
                }
            };
            at += len;
            done = at;
        }
        self.add(&text[done..]);
    }

    /// Writes a character that is not allowed in a string without an escape.
    fn char(&mut self, c: char) {
        match c {
            '"' => self.add("\\\""),
            '\\' => self.add("\\\\"),
            '\n' => self.add("\\n"),
            '\r' => self.add("\\r"),
            '\t' => self.add("\\t"),
            '\u{8}' => self.add("\\b"),
            '\u{C}' => self.add("\\f"),
            '\0'..' ' => self.add(&format!("\\u{:04x}", u32::from(c))),
            _ => self.add(c.encode_utf8(&mut [0; 4])),
        }
    }
}

/// Takes away one layer of escapes, for a document that is written like the contents of a
/// string: `{\"a\": 1}`. Returns `None` if there is not enough memory.
pub(super) fn unescaped(text: &str) -> Option<String> {
    // It can only get shorter.
    let mut new = String::new();
    new.try_reserve_exact(text.len()).ok()?;
    let mut rest = text;
    while let Some(at) = rest.find('\\') {
        new.push_str(&rest[..at]);
        let bytes = &rest.as_bytes()[at + 1..];
        let (len, c) = match bytes.first() {
            Some(b'"') => (2, '"'),
            Some(b'\\') => (2, '\\'),
            Some(b'/') => (2, '/'),
            Some(b'n') => (2, '\n'),
            Some(b'r') => (2, '\r'),
            Some(b't') => (2, '\t'),
            // The others stay, so that they are escapes in the document.
            _ => (1, '\\'),
        };
        new.push(c);
        rest = &rest[at + len..];
    }
    new.push_str(rest);
    Some(new)
}

/// The same for a document that went through a web page: `{&quot;a&quot;: 1}`.
pub(super) fn without_entities(text: &str) -> Option<String> {
    const ENTITIES: [(&str, char); 10] = [
        ("&quot;", '"'),
        ("&#34;", '"'),
        ("&#x22;", '"'),
        ("&apos;", '\''),
        ("&#39;", '\''),
        ("&#x27;", '\''),
        ("&lt;", '<'),
        ("&gt;", '>'),
        ("&nbsp;", ' '),
        ("&amp;", '&'),
    ];
    let mut new = String::new();
    new.try_reserve_exact(text.len()).ok()?;
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        new.push_str(&rest[..at]);
        rest = &rest[at..];
        let found = ENTITIES.iter().find(|(entity, _)| rest.starts_with(entity));
        let (len, c) = found.map_or((1, '&'), |(entity, c)| (entity.len(), *c));
        new.push(c);
        rest = &rest[len..];
    }
    new.push_str(rest);
    Some(new)
}
