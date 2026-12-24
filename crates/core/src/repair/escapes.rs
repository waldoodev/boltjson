//! Writing what is in a string, with the escapes that it needs.

use super::out::Out;
use crate::read::eight;

/// Commands of LaTeX that start like an escape of JSON. After a real escape, they would not be
/// words any more: `\times` would be a tab and "imes".
const COMMANDS: [&str; 40] = [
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
];

/// These could be words, so they only count if there are other commands as well.
const PERHAPS: [&str; 11] =
    ["bf", "ne", "neg", "ni", "nmid", "not", "nu", "tan", "tanh", "to", "top"];

/// Windows has no longer paths than this, unless somebody asks for them.
const LONGEST_PATH: usize = 260;

/// What the backslashes in a string mean.
#[derive(Clone, Copy, Default)]
struct Slashes {
    /// There are some that JSON does not know: in LaTeX, or in a regular expression. So nobody has
    /// thought about JSON there, and it is only by chance that it knows some of them.
    is_raw: bool,
    /// The same, and there also is a path of Windows.
    has_path: bool,
    /// Up to here, all of them are in the path that was the last one.
    path: usize,
}

impl Slashes {
    #[cold]
    fn of(text: &str, is_cut: bool) -> Self {
        let bytes = text.as_bytes();
        let mut slashes = Slashes::default();
        let mut at = 0;
        while let Some(len) = bytes[at..].iter().position(|&byte| byte == b'\\') {
            at += len;
            let Some(&next) = bytes.get(at + 1) else { break };
            slashes.is_raw |= !b"\"\\/bfnrtu'`_\n\r".contains(&next);
            slashes.has_path |= end_of_path(bytes, at, is_cut).is_some();
            // Both can be a part of a longer character, but then there is no backslash.
            at += 2;
        }
        slashes.has_path &= slashes.is_raw;
        slashes
    }

    /// Is this only a backslash with a word after it, even if it looks like an escape?
    fn is_literal(&mut self, text: &str, at: usize, is_cut: bool) -> bool {
        if at >= self.path {
            self.path = end_of_path(text.as_bytes(), at, is_cut).unwrap_or(self.path);
        }
        let rest = &text[at + 1..];
        let is_word = rest[1..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_');
        // Names in a path that start like an escape do not go on with a large letter.
        let is_name = is_word && !rest.as_bytes()[1].is_ascii_uppercase();
        at < self.path
            || self.has_path && is_name
            || is_command(text, at)
            || self.is_raw
                && match rest.as_bytes()[0] {
                    b'b' => true,
                    b'f' | b'r' => is_word,
                    _ => PERHAPS.contains(&letters(rest)),
                }
    }
}

/// The word that a text starts with.
fn letters(text: &str) -> &str {
    &text[..text.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(text.len())]
}

/// Does this backslash start a command of LaTeX?
fn is_command(text: &str, slash: usize) -> bool {
    let command = letters(&text[slash + 1..]);
    let (before, after) = (&text[..slash], &text[slash + 1 + command.len()..]);
    let is_first = ["\\n", "\\r", "\\t"].iter().any(|end| before.ends_with(end));
    COMMANDS.contains(&command)
        && match command {
            // In code, there can be something with the name `ext`, `frac`, `au` or `eq` at the start
            // of a line, and there are tables with tabs.
            "text" | "tfrac" => after.trim_start().starts_with('{'),
            "tau" => !is_first && !after.starts_with("\\t"),
            "neq" => {
                !is_first
                    && !before.ends_with(['.', ';', ':', ','])
                    && !after.starts_with(['(', '.', ':', '[', ',', '_'])
                    && !after
                        .trim_start_matches(char::is_numeric)
                        .trim_start_matches(' ')
                        .starts_with(['=', ':'])
            }
            _ => true,
        }
}

/// If this backslash is the first one of a path like `C:\folder\file`, returns where that ends.
///
/// Most of the time, `\t` is a tab and `\n` is the end of a line, also after a letter and a colon.
/// So this is only a path if there is something in it that nobody would write otherwise.
fn end_of_path(text: &[u8], slash: usize, is_cut: bool) -> Option<usize> {
    let [before @ .., drive, b':'] = &text[..slash] else { return None };
    let is_drive = match before {
        // The letter can also be an escape: `\n:`.
        [.., b'\\'] => !b"bfnrt".contains(drive),
        [.., last] => !last.is_ascii_alphanumeric() && *last < 0x80,
        [] => true,
    };
    if !is_drive || !drive.is_ascii_alphabetic() {
        return None;
    }
    let text = &text[..text.len().min(slash + LONGEST_PATH)];
    let (mut end, mut is_path) = (slash, false);
    while text.get(end) == Some(&b'\\') {
        let rest = &text[end + 1..];
        let is_end = |byte: &u8| *byte < b' ' || b" \\\"/,;:*?<>|".contains(byte);
        let name = &rest[..rest.iter().position(is_end).unwrap_or(rest.len())];
        let is_word = |byte: &u8| byte.is_ascii_alphanumeric() || *byte >= 0x80;
        match name {
            // `C:\temp\nDone` ends before the end of the line.
            [b'b' | b'f' | b'n' | b'r' | b't', second, ..] if !second.is_ascii_lowercase() => break,
            [b'b' | b'f' | b'n' | b'r' | b't'] => break,
            [b'u', digits @ ..] if self::digits(digits, 4).is_some() => break,
            // Nobody has a return without a new line, but there are lists like `a:\tfirst`.
            [b't', ..] => is_path |= matches!(drive, b'C'..=b'P' | b'R'..=b'Z' | b'c' | b'd'),
            [b'n', ..] => {}
            [first, ..] if is_word(first) || b"$%~".contains(first) => is_path = true,
            [] => {
                // Only a path can end like this, or a text that is not there completely.
                is_path |= rest.is_empty() && !is_cut && end > slash;
                break;
            }
            _ => break,
        }
        end += 1 + name.len();
    }
    is_path.then_some(end)
}

/// Is there something in this valid document that looks like LaTeX or a path of Windows? Nobody
/// has checked the backslashes then, and it is only by chance that JSON knows all of them.
pub fn is_doubtful(document: &str) -> bool {
    let bytes = document.as_bytes();
    let mut at = 0;
    loop {
        at = eight::find(bytes, at, |bytes| eight::equal(bytes, b'\\'));
        let Some(next) = bytes.get(at + 1) else { return false };
        if matches!(next, b'b' | b'f' | b'n' | b'r' | b't')
            && (is_command(document, at) || end_of_path(bytes, at, false).is_some())
        {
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

/// The backslash is at `at`.
fn escape(text: &str, at: usize, slashes: &mut Slashes, is_name: bool, is_cut: bool) -> Escape {
    use Escape::*;
    let rest = &text[at..];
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
        b'n' | b'r' | b't' | b'b' | b'f' if !slashes.is_literal(text, at, is_cut) => Right(2),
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
            let slashes = slashes.get_or_insert_with(|| Slashes::of(text, is_cut));
            let len = match escape(text, at, slashes, is_name, is_cut) {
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
