//! What can go wrong.

/// What went wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ErrorKind {
    /// The text is not valid UTF-8.
    NotUtf8,
    /// The text ended too early.
    UnexpectedEnd,
    /// A value should be here, and there is none.
    NoValue,
    /// The name of a member should be here, and there is none.
    NoName,
    /// There is no colon after the name of a member.
    NoColon,
    /// There is neither a comma nor the right bracket after a value.
    NoComma,
    /// This is not how JSON writes numbers.
    WrongNumber,
    /// There is no such escape, or it stands for only one half of a character.
    WrongEscape,
    /// Something here is not JSON.
    Syntax,
    /// A raw control character inside a string.
    ControlCharacter,
    /// There is more text after the end of the document.
    TrailingText,
    /// The value is of another type than the one asked for.
    WrongType,
    /// The number does not fit into the type asked for.
    OutOfRange,
    /// The list has more or fewer items than the type asked for.
    WrongLength,
    /// An enum has no variant like this.
    UnknownVariant,
    /// The object has a member that the struct does not know, and does not allow.
    UnknownMember,
    /// Too many values inside of each other.
    TooDeep,
    /// A `&str` was asked for, but the string has escapes in it, and there is no
    /// arena to keep the resolved text in.
    NeedsArena,
    /// There is not enough memory for all values. This only comes from reading into objects of
    /// another language. Everywhere else, this is the end of the program, as always in Rust.
    NoMemory,
    /// There is nothing in the text that could be repaired.
    NoJson,
    /// The object lacks a member that the struct needs.
    Missing(&'static str),
}

/// An error and the byte position it was found at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Error {
    pub kind: ErrorKind,
    pub position: usize,
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    /// Says what is wrong in more words. This needs the text that was read, because what is
    /// there mostly shows how the mistake came about.
    pub fn reason(&self, text: &[u8]) -> &'static str {
        use ErrorKind::*;
        let place = self.position.min(text.len());
        let before = text[..place].trim_ascii_end().last();
        let rest = &text[place..];
        match (self.kind, rest) {
            (UnexpectedEnd, _) if text.trim_ascii().is_empty() => "there is no text to read",
            (NoValue, [0xEF, 0xBB, 0xBF, ..]) if place == 0 => {
                "there is a byte order mark at the start"
            }
            (NoValue | NoName, [b']' | b'}', ..]) if before == Some(&b',') => {
                "there is nothing after this comma"
            }
            (NoValue | NoName, [b'\'', ..]) => "strings need double quotes",
            (NoValue | NoName | NoColon | NoComma | TrailingText, [b'/' | b'#', ..]) => {
                "there are no comments in JSON"
            }
            (NoName, [b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_' | b'$', ..]) => {
                "names need double quotes"
            }
            (NoValue, _) if says(rest, &["nan", "inf", "-nan", "-inf"]) => {
                "there is no NaN or Infinity in JSON"
            }
            (NoValue, [b'A'..=b'Z', ..]) if says(rest, &["true", "false", "null"]) => {
                "true, false and null are written in small letters"
            }
            (NoValue, _) if says(rest, &["none", "undefined", "nil"]) => {
                "this is called null in JSON"
            }
            (NoValue, [b'+' | b'.', ..]) => "numbers start with a digit or a minus",
            (WrongNumber, [b'0', ..]) => "numbers do not start with extra zeros",
            (kind, _) => kind.reason(),
        }
    }
}

/// If the text starts with one of these words, in small or in capital letters.
fn says(text: &[u8], words: &[&str]) -> bool {
    let is_first = |word: &&str| {
        text.get(..word.len()).is_some_and(|text| text.eq_ignore_ascii_case(word.as_bytes()))
    };
    words.iter().any(is_first)
}

impl ErrorKind {
    fn reason(self) -> &'static str {
        match self {
            ErrorKind::NotUtf8 => "the text is not valid UTF-8",
            ErrorKind::UnexpectedEnd => "the text ends too early",
            ErrorKind::NoValue => "there should be a value here",
            ErrorKind::NoName => "there should be a name in double quotes here",
            ErrorKind::NoColon => "there should be a colon here",
            ErrorKind::NoComma => "there should be a comma or the right bracket here",
            ErrorKind::WrongNumber => "there should be a digit here",
            ErrorKind::WrongEscape => "there is no such escape in JSON",
            ErrorKind::Syntax => "this is not valid JSON",
            ErrorKind::ControlCharacter => "control characters need an escape in strings",
            ErrorKind::TrailingText => "there is more text after the end of the document",
            ErrorKind::WrongType => "this is a value of another type",
            ErrorKind::OutOfRange => "this number is too large",
            ErrorKind::WrongLength => "this list has another length",
            ErrorKind::UnknownVariant => "there is no variant with this name",
            ErrorKind::UnknownMember => "there is no member with this name",
            ErrorKind::TooDeep => "there are too many values inside of each other",
            ErrorKind::NeedsArena => "a string with escapes needs an arena or a Cow",
            ErrorKind::NoMemory => "there is not enough memory",
            ErrorKind::NoJson => "there is no JSON in this text",
            ErrorKind::Missing(_) => "a member is missing in this object",
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.kind {
            ErrorKind::Missing(name) => write!(f, "the member \"{name}\" is missing")?,
            kind => f.write_str(kind.reason())?,
        }
        write!(f, " (at byte {})", self.position)
    }
}

impl std::error::Error for Error {}
