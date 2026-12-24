//! Writing what is in a string, with the escapes that it needs.

use super::out::Out;
use crate::read::eight;

/// Commands of LaTeX that start like an escape of JSON. After a real escape, they would not be
/// words any more: `\times` would be a tab and "imes".
const COMMANDS: [&str; 41] = [
    "bar",
    "begin",
    "beta",
    "big",
    "bigl",
    "bigr",
    "binom",
    "bmod",
    "boldsymbol",
    "bot",
    "bullet",
    "flat",
    "forall",
    "frac",
    "frown",
    "nabla",
    "neq",
    "newline",
    "nonumber",
    "notin",
    "rangle",
    "rceil",
    "rfloor",
    "rho",
    "right",
    "rightarrow",
    "rm",
    "tau",
    "text",
    "textbf",
    "textit",
    "textrm",
    "texttt",
    "tfrac",
    "therefore",
    "theta",
    "tilde",
    "times",
    "triangle",
    "triangleq",
    "trace",
];

/// These could be words, so they only count if there are other commands as well.
const PERHAPS: [&str; 11] =
    ["bf", "ne", "neg", "ni", "nmid", "not", "nu", "tan", "tanh", "to", "top"];

/// Windows has no longer paths than this, unless somebody asks for them.
const LONGEST_PATH: usize = 260;

/// What the backslashes in a string mean.
#[derive(Clone, Copy, Default)]
struct Slashes {
    /// There is a path of Windows in it.
    is_path: bool,
    /// There are some that JSON does not know: in LaTeX, or in a regular expression.
    is_raw: bool,
}

impl Slashes {
    #[cold]
    fn of(text: &str) -> Self {
        let bytes = text.as_bytes();
        let mut slashes = Slashes::default();
        let mut at = 0;
        while let Some(len) = bytes[at..].iter().position(|&byte| byte == b'\\') {
            at += len;
            let Some(&next) = bytes.get(at + 1) else { break };
            slashes.is_raw |= !b"\"\\/bfnrtu'`_\n\r".contains(&next);
            slashes.is_path = slashes.is_path || is_path(bytes, at);
            // Both can be a part of a longer character, but then there is no backslash.
            at += 2;
        }
        slashes
    }

    /// Is this only a backslash with a word after it, even if it looks like an escape?
    fn is_literal(self, rest: &str) -> bool {
        let is_word = rest[1..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_');
        if self.is_path && is_word {
            return true;
        }
        let end = rest.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(rest.len());
        let command = &rest[..end];
        if COMMANDS.contains(&command) {
            return true;
        }
        self.is_raw
            && match rest.as_bytes()[0] {
                b'b' => true,
                b'f' | b'r' => is_word,
                _ => PERHAPS.contains(&command),
            }
    }
}

/// Is this backslash the one of `C:\folder\file`?
fn is_path(text: &[u8], slash: usize) -> bool {
    let is_drive = |at: usize| {
        text[at].is_ascii_alphabetic() && (at == 0 || !text[at - 1].is_ascii_alphanumeric())
    };
    if slash < 2 || text[slash - 1] != b':' || !is_drive(slash - 2) {
        return false;
    }
    // `Q:\nWhy?\nA:` only has ends of lines.
    let rest = &text[slash..text.len().min(slash + LONGEST_PATH)];
    let end = rest.iter().position(|byte| b" \"\n\r\t,;".contains(byte)).unwrap_or(rest.len());
    let is_name = |pair: &[u8]| pair[0] == b'\\' && pair[1].is_ascii_alphanumeric();
    let path = &rest[..end];
    let is_other = |pair: &[u8]| is_name(pair) && pair[1] != b'n';
    path.get(1) != Some(&b'\\') && (path.ends_with(b"\\") || path.windows(2).any(is_other))
}

/// Is there something in this valid document that looks like LaTeX or a path of Windows? Nobody
/// has checked the backslashes then, and it is only by chance that JSON knows all of them.
pub fn is_doubtful(document: &str) -> bool {
    let bytes = document.as_bytes();
    let mut at = 0;
    loop {
        at = eight::find(bytes, at, |bytes| eight::equal(bytes, b'\\'));
        let Some(next) = bytes.get(at + 1) else { return false };
        let is_command = || Slashes::default().is_literal(&document[at + 1..]);
        if matches!(next, b'b' | b'f' | b'n' | b'r' | b't') && is_command() || is_path(bytes, at) {
            return true;
        }
        at += 2;
    }
}

/// What to do with a backslash.
enum Escape {
    /// It is an escape of so many bytes, and everything is right with it.
    Right(usize),
    /// It is a part of the text.
    Slash,
    /// So many bytes are too much.
    Drop(usize),
    /// So many bytes stand for this character.
    Char(usize, char),
}

/// How many bytes with what value the digits after `\u` are.
fn digits(text: &[u8], count: usize) -> Option<u32> {
    let digits = text.get(..count)?;
    let is_hex = digits.iter().all(u8::is_ascii_hexdigit);
    u32::from_str_radix(str::from_utf8(digits).ok()?, 16).ok().filter(|_| is_hex)
}

/// The backslash is the first byte.
fn escape(rest: &str, slashes: Slashes, is_name: bool, is_cut: bool) -> Escape {
    use Escape::*;
    let bytes = rest.as_bytes();
    let Some(&next) = bytes.get(1) else {
        return if is_cut { Drop(1) } else { Slash };
    };
    match next {
        b'"' | b'\\' | b'/' => Right(2),
        b'u' => match digits(&bytes[2..], 4) {
            Some(0xD800..0xDC00) => {
                let second = bytes[6..].strip_prefix(b"\\u").and_then(|rest| digits(rest, 4));
                let is_start = |(at, &byte): (usize, &u8)| match at {
                    0 => byte == b'\\',
                    1 => byte == b'u',
                    _ => byte.is_ascii_hexdigit(),
                };
                match second {
                    Some(0xDC00..0xE000) => Right(12),
                    None if is_cut && bytes[6..].iter().enumerate().all(is_start) => {
                        Drop(bytes.len())
                    }
                    _ => Char(6, char::REPLACEMENT_CHARACTER),
                }
            }
            Some(0xDC00..0xE000) => Char(6, char::REPLACEMENT_CHARACTER),
            Some(_) => Right(6),
            None => {
                let is_start = bytes.len() < 6 && bytes[2..].iter().all(u8::is_ascii_hexdigit);
                if is_cut && is_start { Drop(bytes.len()) } else { Slash }
            }
        },
        b'x' => match digits(&bytes[2..], 2).and_then(char::from_u32) {
            Some(c) => Char(4, c),
            None => Slash,
        },
        b'n' | b'r' | b't' | b'b' | b'f' if !slashes.is_literal(&rest[1..]) => Right(2),
        // A backslash at the end of a line only says that the string goes on.
        b'\'' | b'`' | b'\n' | b'\r' => Drop(1),
        b'_' if is_name || !slashes.is_raw => Drop(1),
        _ if is_name && next.is_ascii_punctuation() => Drop(1),
        _ => Slash,
    }
}

impl Out {
    /// Writes the contents of a string, but not the quotes around it.
    pub fn contents(&mut self, text: &str, is_name: bool, is_cut: bool) {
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
            let slashes = *slashes.get_or_insert_with(|| Slashes::of(text));
            let len = match escape(&text[at..], slashes, is_name, is_cut) {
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
