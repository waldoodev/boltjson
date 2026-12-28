//! Reading a document while it is still coming in, like the answer of a language model.
//!
//! This looks at each byte only once, no matter how small the pieces are. At any time, it knows
//! what the document is until now, and what of the last value is there already.

use crate::error::{Error, ErrorKind};
use crate::read::check::explain;
use crate::read::eight;
use crate::read::open::DEEPEST;

/// A value that has no others in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Plain<'t> {
    Null,
    Bool(bool),
    Whole(i64),
    /// A whole number that needs more than 64 bits.
    Large(&'t str),
    Float(f64),
    String(&'t str),
}

impl<'t> Plain<'t> {
    /// Returns `None` for numbers that are larger than all floats.
    fn number(digits: &'t str, is_whole: bool) -> Option<Self> {
        if is_whole {
            return Some(digits.parse().map_or(Plain::Large(digits), Plain::Whole));
        }
        digits.parse().ok().filter(|number: &f64| number.is_finite()).map(Plain::Float)
    }
}

/// Keeps what was read.
pub trait Builder {
    type Error: From<Error>;

    /// An object or a list starts. What comes now is in it, until it is closed.
    fn open(&mut self, is_object: bool) -> Result<(), Self::Error>;
    fn close(&mut self);
    /// The name of the next member.
    fn name(&mut self, name: &str) -> Result<(), Self::Error>;
    fn value(&mut self, value: Plain<'_>) -> Result<(), Self::Error>;
}

/// What can come next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    /// A value. If it would be the first one of a list, then this can also be the end of the list.
    Value {
        is_first: bool,
    },
    /// The same for the name of a member.
    Name {
        is_first: bool,
    },
    Colon,
    /// A comma, or the end of what is open.
    Comma,
    /// More of a string.
    String {
        is_name: bool,
    },
    /// More of a number.
    Number(Number),
    /// The document has ended.
    Nothing,
}

/// The last part of a number that is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Number {
    Minus,
    Zero,
    Whole,
    Point,
    Fraction,
    Power,
    Sign,
    Exponent,
}

impl Number {
    /// What the number is with one more byte, if it can go on like this.
    #[inline(always)]
    fn with(self, byte: u8) -> Option<Self> {
        use Number::*;
        Some(match (self, byte) {
            (Minus, b'0') => Zero,
            (Minus | Whole, b'0'..=b'9') => Whole,
            (Zero | Whole, b'.') => Point,
            (Point | Fraction, b'0'..=b'9') => Fraction,
            (Zero | Whole | Fraction, b'e' | b'E') => Power,
            (Power, b'+' | b'-') => Sign,
            (Power | Sign | Exponent, b'0'..=b'9') => Exponent,
            _ => return None,
        })
    }

    fn is_whole(self) -> bool {
        matches!(self, Number::Zero | Number::Whole)
    }

    fn can_end(self) -> bool {
        self.is_whole() || matches!(self, Number::Fraction | Number::Exponent)
    }
}

/// Reads a document that comes in pieces.
///
/// The text is kept by others. All functions get everything that is there until now, from its
/// start.
#[derive(Debug)]
pub struct Live {
    /// Everything before this place was read.
    at: usize,
    next: Next,
    /// What is open: `true` is an object, and `false` is a list.
    open: Vec<bool>,
    /// Where the last string or number starts, without its quote.
    start: usize,
    /// What the last string is up to now. This is only used if it has an escape.
    string: String,
    has_escape: bool,
    /// A preview has skipped a separator or resumed after a repair.
    repaired: bool,
    /// There is something here that the repair could read in another way.
    ambiguous: bool,
}

impl Live {
    /// Reads a document that starts at this place.
    pub fn new(at: usize) -> Self {
        Live {
            at,
            next: Next::Value { is_first: false },
            open: Vec::new(),
            start: at,
            string: String::new(),
            has_escape: false,
            repaired: false,
            ambiguous: false,
        }
    }

    /// Goes on up to the end of the text. It is an error if this cannot be the start of a valid
    /// document any more, and it stays the same error from then on.
    pub fn read<B: Builder>(&mut self, text: &str, builder: &mut B) -> Result<(), B::Error> {
        self.read_with::<false, B>(text, builder)
    }

    /// Like `read`, but an answer being repaired can keep growing after a misplaced separator.
    /// Check `needs_repair` before using the result.
    pub fn read_repairing<B: Builder>(
        &mut self,
        text: &str,
        builder: &mut B,
    ) -> Result<(), B::Error> {
        self.read_with::<true, B>(text, builder)
    }

    /// A broken header can be followed by a long list or object. Repair through its opening
    /// bracket, then keep reading from that point in the original text. This only works at
    /// a container boundary: a partial name, string or number still refers to the old text.
    pub fn resume<B: Builder>(prefix: &str, builder: &mut B) -> Result<Option<Self>, B::Error> {
        let Some(bracket @ (b'[' | b'{')) = prefix.as_bytes().last() else { return Ok(None) };
        let Some(open) = crate::repair::open_prefix(prefix) else { return Ok(None) };
        // The repair must have kept this opener as the value of an object member. It can
        // instead be part of a string, a different document, or prose after the answer.
        if !open.starts_with('{')
            || open.as_bytes().last() != Some(bracket)
            || !open[..open.len() - 1].trim_ascii_end().ends_with(':')
        {
            return Ok(None);
        }
        let mut live = Self::new(0);
        live.read(&open, builder)?;
        if !matches!(live.next, Next::Value { is_first: true } | Next::Name { is_first: true }) {
            return Ok(None);
        }
        live.at = prefix.len();
        live.start = live.at;
        live.repaired = true;
        Ok(Some(live))
    }

    // Keep the extra checks out of the ordinary reader.
    fn read_with<const REPAIR: bool, B: Builder>(
        &mut self,
        text: &str,
        builder: &mut B,
    ) -> Result<(), B::Error> {
        let bytes = text.as_bytes();
        while self.at < bytes.len() {
            match self.next {
                Next::String { is_name } => {
                    let from = self.at;
                    let complete = self.string(text)?;
                    if REPAIR && !self.ambiguous {
                        // The repair may reinterpret escapes or take a bracket in an unfinished
                        // string for its end. Check only what came since the last piece.
                        self.ambiguous = self.has_escape
                            || bytes.get(self.at) == Some(&b'\\')
                            || bytes[from..self.at].iter().any(|&byte| {
                                matches!(byte, b'[' | b']' | b'{' | b'}') || is_name && byte == b':'
                            });
                    }
                    if !complete {
                        return Ok(());
                    }
                    let contents = self.contents(text);
                    if is_name {
                        builder.name(contents)?;
                        self.next = Next::Colon;
                    } else {
                        builder.value(Plain::String(contents))?;
                        self.next = self.after_value();
                    }
                    self.at += 1;
                }
                Next::Number(number) => {
                    let end = self.number(bytes, number);
                    // Repair can keep oversized numbers as strings. Leave very long ones to
                    // it before asking the builder to make a (possibly too large) integer.
                    if REPAIR && self.repaired && self.at - self.start > f64::MAX_10_EXP as usize {
                        self.ambiguous = true;
                        return Ok(());
                    }
                    let Some(number) = end else { return Ok(()) };
                    self.end_of_number(text, number, builder)?;
                }
                _ => {}
            }
            while let Some(b' ' | b'\n' | b'\r' | b'\t') = bytes.get(self.at) {
                self.at += 1;
            }
            let Some(&byte) = bytes.get(self.at) else { return Ok(()) };
            match (self.next, byte, self.open.last()) {
                (Next::Value { is_first: false }, b']', Some(false))
                | (Next::Name { is_first: false }, b'}', Some(true))
                    if REPAIR =>
                {
                    self.repaired = true;
                    // Handle the bracket exactly as if there had been no comma.
                    self.next = Next::Comma;
                    continue;
                }
                // Extra commas before a name or list item have no value of their own.
                // A comma after a colon is different: that member is missing a value.
                (Next::Value { is_first: false }, b',', Some(false))
                | (Next::Name { is_first: false }, b',', Some(true))
                    if REPAIR =>
                {
                    self.repaired = true;
                }
                // Two adjacent objects in a list, without the comma between them.
                (Next::Comma, b'{', Some(false))
                    if REPAIR && text[..self.at].trim_ascii_end().ends_with('}') =>
                {
                    self.repaired = true;
                    self.next = Next::Value { is_first: false };
                    continue;
                }
                (Next::Value { is_first: true }, b']', _)
                | (Next::Name { is_first: true }, b'}', _)
                | (Next::Comma, b']', Some(false))
                | (Next::Comma, b'}', Some(true)) => {
                    builder.close();
                    self.open.pop();
                    self.next = self.after_value();
                }
                (Next::Comma, b',', Some(true)) => self.next = Next::Name { is_first: false },
                (Next::Comma, b',', Some(false)) => self.next = Next::Value { is_first: false },
                (Next::Colon, b':', _) => self.next = Next::Value { is_first: false },
                (Next::Name { .. }, b'"', _) | (Next::Value { .. }, b'"', _) => {
                    self.next = Next::String { is_name: matches!(self.next, Next::Name { .. }) };
                    self.start = self.at + 1;
                    self.has_escape = false;
                }
                (Next::Value { .. }, b'{' | b'[', _) => {
                    let is_object = byte == b'{';
                    if self.open.len() == DEEPEST {
                        return Err(self.mistake(text, ErrorKind::TooDeep).into());
                    }
                    builder.open(is_object)?;
                    self.open.push(is_object);
                    self.next = match is_object {
                        true => Next::Name { is_first: true },
                        false => Next::Value { is_first: true },
                    };
                }
                (Next::Value { .. }, b'-' | b'0'..=b'9', _) => {
                    self.start = self.at;
                    self.next = Next::Number(match byte {
                        b'-' => Number::Minus,
                        b'0' => Number::Zero,
                        _ => Number::Whole,
                    });
                }
                (Next::Value { .. }, b't' | b'f' | b'n', _) => {
                    let (word, value) = word(byte);
                    let rest = &bytes[self.at..];
                    if !rest.starts_with(word.as_bytes()) {
                        // Either the rest is still to come, or this is another word.
                        return match word.as_bytes().starts_with(rest) {
                            true => Ok(()),
                            false => Err(self.mistake(text, ErrorKind::Syntax).into()),
                        };
                    }
                    builder.value(value)?;
                    self.at += word.len() - 1;
                    self.next = self.after_value();
                }
                _ => return Err(self.mistake(text, ErrorKind::Syntax).into()),
            }
            self.at += 1;
        }
        Ok(())
    }

    /// No more text will come. This only makes a difference for a number that is not in a list or
    /// an object, because more digits could have come until now.
    pub fn finish<B: Builder>(&mut self, text: &str, builder: &mut B) -> Result<(), B::Error> {
        match self.next {
            Next::Number(number) if self.open.is_empty() && number.can_end() => {
                self.end_of_number(text, number, builder)
            }
            _ => Ok(()),
        }
    }

    /// Where the document ends, if it is complete.
    pub fn end(&self) -> Option<usize> {
        (self.next == Next::Nothing).then_some(self.at)
    }

    /// After skipping a comma, let the ordinary repair decide the final result and any
    /// preview that can no longer be read unambiguously.
    pub fn needs_repair(&self, text: &str) -> bool {
        if !self.repaired {
            return false;
        }
        if self.ambiguous || self.end().is_some() {
            return true;
        }
        // In a list like ["a", tr the repair can still take the quote for part of the
        // string until it sees the whole word. The same applies to a minus on its own.
        let before = match self.next {
            Next::Number(Number::Exponent) => return self.unfinished(text).is_none(),
            Next::Number(Number::Minus) => self.start,
            Next::Value { is_first: false } if self.at < text.len() => self.at,
            _ => return false,
        };
        self.open.last() == Some(&false)
            && text[..before]
                .trim_end_matches([' ', '\n', '\r', '\t', ',', ']', '}'])
                .ends_with('"')
    }

    /// The last value, if only a part of it is there.
    ///
    /// Nobody knows yet if there is more to come for a number.
    pub fn unfinished<'t>(&'t self, text: &'t str) -> Option<Plain<'t>> {
        match self.next {
            Next::String { is_name: false } => Some(Plain::String(self.contents(text))),
            Next::Number(number) => {
                let digits = &text[self.start..self.at];
                let digits = match number {
                    Number::Minus => return None,
                    Number::Point => return Plain::number(&digits[..digits.len() - 1], false),
                    Number::Power | Number::Sign => digits.split(['e', 'E']).next()?,
                    _ => digits,
                };
                Plain::number(digits, !digits.contains(['.', 'e', 'E']))
            }
            Next::Value { .. } => {
                let rest = &text[self.at..];
                let (word, value) = word(*rest.as_bytes().first()?);
                word.starts_with(rest).then_some(value)
            }
            _ => None,
        }
    }

    fn after_value(&self) -> Next {
        if self.open.is_empty() { Next::Nothing } else { Next::Comma }
    }

    /// Goes on in a string. Returns `true` if its last quote is here.
    fn string(&mut self, text: &str) -> Result<bool, Error> {
        let bytes = text.as_bytes();
        loop {
            let end = eight::find(bytes, self.at, eight::special);
            if self.has_escape {
                self.add(&text[self.at..end])?;
            }
            self.at = end;
            match bytes.get(end) {
                None => return Ok(false),
                Some(b'"') => return Ok(true),
                Some(b'\\') => {}
                Some(_) => return Err(self.mistake(text, ErrorKind::ControlCharacter)),
            }
            let (len, c) = match escape(&bytes[end + 1..]) {
                Escape::Char(len, c) => (len, c),
                Escape::Cut => return Ok(false),
                Escape::Wrong => return Err(self.mistake(text, ErrorKind::WrongEscape)),
            };
            if !self.has_escape {
                self.has_escape = true;
                self.string.clear();
                self.add(&text[self.start..end])?;
            }
            self.add(c.encode_utf8(&mut [0; 4]))?;
            self.at += 1 + len;
        }
    }

    fn add(&mut self, text: &str) -> Result<(), Error> {
        let error = Error { kind: ErrorKind::NoMemory, position: self.at };
        self.string.try_reserve(text.len()).map_err(|_| error)?;
        self.string.push_str(text);
        Ok(())
    }

    /// The part of the last string that was read.
    fn contents<'t>(&'t self, text: &'t str) -> &'t str {
        if self.has_escape { &self.string } else { &text[self.start..self.at] }
    }

    /// Goes on in a number, and returns what it is if it ends here.
    #[inline(always)]
    fn number(&mut self, bytes: &[u8], mut number: Number) -> Option<Number> {
        while let Some(&byte) = bytes.get(self.at) {
            match number.with(byte) {
                Some(next) => number = next,
                None => return Some(number),
            }
            self.at += 1;
        }
        self.next = Next::Number(number);
        None
    }

    fn end_of_number<B: Builder>(
        &mut self,
        text: &str,
        number: Number,
        builder: &mut B,
    ) -> Result<(), B::Error> {
        // If this is a mistake, then the next call has to find the same one again.
        self.next = Next::Number(number);
        if !number.can_end() {
            return Err(self.mistake(text, ErrorKind::Syntax).into());
        }
        let Some(value) = Plain::number(&text[self.start..self.at], number.is_whole()) else {
            let error = Error { kind: ErrorKind::OutOfRange, position: self.start };
            return Err(explain(text.as_bytes(), error).into());
        };
        builder.value(value)?;
        self.next = self.after_value();
        Ok(())
    }

    /// Something is wrong here, so this finds out what it is.
    #[cold]
    fn mistake(&self, text: &str, kind: ErrorKind) -> Error {
        explain(text.as_bytes(), Error { kind, position: self.at })
    }
}

/// The word that starts with this letter, and what it means.
fn word(first: u8) -> (&'static str, Plain<'static>) {
    match first {
        b't' => ("true", Plain::Bool(true)),
        b'f' => ("false", Plain::Bool(false)),
        _ => ("null", Plain::Null),
    }
}

enum Escape {
    /// So many bytes after the backslash stand for this character.
    Char(usize, char),
    /// The rest of it is still to come.
    Cut,
    Wrong,
}

/// Reads an escape. The text starts after its backslash.
fn escape(text: &[u8]) -> Escape {
    let c = match text.first() {
        None => return Escape::Cut,
        Some(&c @ (b'"' | b'\\' | b'/')) => c,
        Some(b'b') => 8,
        Some(b'f') => 12,
        Some(b'n') => b'\n',
        Some(b'r') => b'\r',
        Some(b't') => b'\t',
        Some(b'u') => return unicode(text),
        Some(_) => return Escape::Wrong,
    };
    Escape::Char(1, char::from(c))
}

/// The same for `\u20ac` and `\ud83d\ude00`. The `u` is the first byte.
#[cold]
fn unicode(text: &[u8]) -> Escape {
    let digits = |start: usize| {
        let mut code = 0;
        for i in 0..4 {
            let Some(&digit) = text.get(start + i) else { return Err(Escape::Cut) };
            let digit = char::from(digit).to_digit(16).ok_or(Escape::Wrong)?;
            code = code << 4 | digit;
        }
        Ok(code)
    };
    let both = || {
        let first = digits(1)?;
        if !(0xD800..0xDC00).contains(&first) {
            // The second half of a character cannot be the first one.
            return char::from_u32(first).map(|c| (5, c)).ok_or(Escape::Wrong);
        }
        for (i, wanted) in [(5, b'\\'), (6, b'u')] {
            match text.get(i) {
                None => return Err(Escape::Cut),
                Some(&byte) if byte == wanted => {}
                Some(_) => return Err(Escape::Wrong),
            }
        }
        let second = digits(7)?;
        if !(0xDC00..0xE000).contains(&second) {
            return Err(Escape::Wrong);
        }
        let code = 0x1_0000 + ((first - 0xD800) << 10) + (second - 0xDC00);
        char::from_u32(code).map(|c| (11, c)).ok_or(Escape::Wrong)
    };
    match both() {
        Ok((len, c)) => Escape::Char(len, c),
        Err(problem) => problem,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read::check::first_mistake;

    /// Writes down what comes, as JSON without any spaces.
    #[derive(Default)]
    struct Writer {
        text: String,
        open: Vec<bool>,
        has_name: bool,
    }

    impl Writer {
        fn comma(&mut self) {
            let is_first = self.text.is_empty() || self.text.ends_with(['[', '{']);
            if !is_first && !std::mem::take(&mut self.has_name) {
                self.text.push(',');
            }
        }

        /// The document with this value at its end, and with everything closed.
        fn closed(&self, last: Option<Plain<'_>>) -> String {
            let Writer { text, open, has_name } = self;
            let mut other = Writer { text: text.clone(), open: vec![], has_name: *has_name };
            match last {
                Some(value) => other.value(value).unwrap(),
                // A name without a value is not a member yet.
                None if *has_name => {
                    let start = other.text[..text.len() - 2].rfind('"').unwrap();
                    other.text.truncate(start);
                    other.text.truncate(other.text.trim_end_matches(',').len());
                }
                None => {}
            }
            let closers = open.iter().rev().map(|&is_object| if is_object { '}' } else { ']' });
            other.text.extend(closers);
            other.text
        }
    }

    impl Builder for Writer {
        type Error = Error;

        fn open(&mut self, is_object: bool) -> Result<(), Error> {
            self.comma();
            self.text.push(if is_object { '{' } else { '[' });
            self.open.push(is_object);
            Ok(())
        }

        fn close(&mut self) {
            self.text.push(if self.open.pop().unwrap() { '}' } else { ']' });
        }

        fn name(&mut self, name: &str) -> Result<(), Error> {
            self.comma();
            self.text.push_str(&format!("{name:?}:"));
            self.has_name = true;
            Ok(())
        }

        fn value(&mut self, value: Plain<'_>) -> Result<(), Error> {
            self.comma();
            self.text.push_str(&match value {
                Plain::Null => "null".to_owned(),
                Plain::Bool(value) => value.to_string(),
                Plain::Whole(number) => number.to_string(),
                Plain::Large(number) => number.to_owned(),
                Plain::Float(number) => format!("{number:?}"),
                Plain::String(text) => format!("{text:?}"),
            });
            Ok(())
        }
    }

    /// What is there after each character, and for how many of them it stays like this. Where
    /// something is wrong, there is a `!`, and that is the end.
    fn steps(text: &str) -> String {
        let (mut live, mut writer) = (Live::new(0), Writer::default());
        let mut steps: Vec<(usize, String)> = Vec::new();
        for (at, c) in text.char_indices() {
            let text = &text[..at + c.len_utf8()];
            let is_wrong = live.read(text, &mut writer).is_err();
            let new = match is_wrong {
                true => format!("! {}", writer.closed(live.unfinished(text))),
                false => writer.closed(live.unfinished(text)),
            };
            match steps.last_mut() {
                Some((count, last)) if *last == new => *count += 1,
                _ => steps.push((1, new)),
            }
            if is_wrong {
                break;
            }
        }
        let steps: Vec<_> = steps.iter().map(|(count, text)| format!("{count}: {text}")).collect();
        steps.join(" | ")
    }

    #[test]
    fn values_grow() {
        for (text, expected) in [
            (r#"{"a":"xy"}"#, r#"5: {} | 1: {"a":""} | 1: {"a":"x"} | 3: {"a":"xy"}"#),
            ("[1,20, 3]", "1: [] | 2: [1] | 1: [1,2] | 3: [1,20] | 2: [1,20,3]"),
            ("[-1.5e+1]", "2: [] | 1: [-1] | 1: [-1.0] | 3: [-1.5] | 2: [-15.0]"),
            ("[{},[]]", "1: [] | 3: [{}] | 3: [{},[]]"),
            (" true ", "1:  | 5: true"),
            ("[null", "1: [] | 4: [null]"),
            ("12", "1: 1 | 1: 12"),
            (r#"["a\n\u20ac"#, r#"1: [] | 1: [""] | 2: ["a"] | 6: ["a\n"] | 1: ["a\n€"]"#),
            (r#"["\ud83d\ude00"#, r#"1: [] | 12: [""] | 1: ["😀"]"#),
            (r#"{"a":1,"b":[2"#, r#"5: {} | 6: {"a":1} | 1: {"a":1,"b":[]} | 1: {"a":1,"b":[2]}"#),
            ("[1}", "1: [] | 1: [1] | 1: ! [1]"),
            ("[01", "1: [] | 1: [0] | 1: ! [0]"),
            ("[1.x", "1: [] | 1: [1] | 1: [1.0] | 1: ! [1.0]"),
            ("[-x", "2: [] | 1: ! []"),
            ("[1ex", "1: [] | 2: [1] | 1: ! [1]"),
            ("[\"ab\n", r#"1: [] | 1: [""] | 1: ["a"] | 1: ["ab"] | 1: ! ["ab"]"#),
            (r#"["ab\x"#, r#"1: [] | 1: [""] | 1: ["a"] | 2: ["ab"] | 1: ! ["ab"]"#),
            (r#"{"a" 1"#, "5: {} | 1: ! {}"),
            ("[1,]", "1: [] | 2: [1] | 1: ! [1]"),
            ("nux", "2: null | 1: ! "),
            ("{} {", "3: {} | 1: ! {}"),
        ] {
            assert_eq!(steps(text), expected, "{text}");
        }
    }

    /// Reads the text byte by byte. The mistake has to be found as early as possible, and it has to
    /// be the right one.
    fn check(text: &str) {
        let is_mistake = |error: &Error| error.kind != ErrorKind::UnexpectedEnd;
        let first = (1..=text.len()).find_map(|end| {
            let error = first_mistake(&text.as_bytes()[..end]).filter(is_mistake)?;
            Some((end, error))
        });
        let (mut live, mut writer) = (Live::new(0), Writer::default());
        let found = (1..=text.len())
            .find_map(|end| Some((end, live.read(&text[..end], &mut writer).err()?)));
        assert_eq!(found, first, "{text}");
        if let Some((end, error)) = found {
            // It stays like this, no matter what comes.
            for end in [end, text.len()] {
                assert_eq!(live.read(&text[..end], &mut writer), Err(error), "{text}");
            }
        } else {
            live.finish(text, &mut writer).unwrap();
            let is_valid = first_mistake(text.as_bytes()).is_none();
            assert_eq!(live.end().is_some(), is_valid, "{text}");
        }
    }

    #[test]
    fn mistakes_are_found_as_soon_as_possible() {
        let documents = [
            r#"{"a": [1, -2.5e-3, "x\n\u00e9\ud83d\ude00"], "b": {"c": null, "d": true}, "": false}"#,
            r#" [ [ ] , { } , "" , 0 , -0.0 , 1E9 , [ [ 1 ] ] ] "#,
        ];
        let signs = " ,:[]{}\"\\-+.eEtrufalsn019xud\n\u{1}";
        for document in documents {
            for at in 0..document.len() {
                check(&document[..at]);
                check(&format!("{}{}", &document[..at], &document[at + 1..]));
                for sign in signs.chars() {
                    // A sign that is too much, or that is there instead of another one.
                    check(&format!("{}{sign}{}", &document[..at], &document[at..]));
                    check(&format!("{}{sign}{}", &document[..at], &document[at + 1..]));
                }
            }
        }
    }

    #[test]
    fn there_are_limits_for_the_depth_and_for_numbers() {
        let text = "[".repeat(DEEPEST + 1);
        let mut writer = Writer::default();
        assert!(Live::new(0).read(&text[..DEEPEST], &mut writer).is_ok());
        let error = Live::new(0).read(&text, &mut Writer::default()).unwrap_err();
        assert_eq!(error, Error { kind: ErrorKind::TooDeep, position: DEEPEST });
        let (mut live, mut writer) = (Live::new(0), Writer::default());
        for text in ["[5e308,", "[5e308,", "[5e308, 1]"] {
            let error = live.read(text, &mut writer).unwrap_err();
            assert_eq!(error, Error { kind: ErrorKind::OutOfRange, position: 1 });
        }
    }
}
