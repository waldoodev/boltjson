//! Finding out exactly where a text stops being JSON.
//!
//! The fast code only knows that something is wrong somewhere. Once it gives up,
//! time does not matter any more, so this goes through the text again, one byte
//! after the other and by the letter of the standard.

use crate::error::{Error, ErrorKind, Result};
use crate::read::eight;
use crate::read::open::DEEPEST;
use crate::read::scan::ends_scalar;

/// Turns what the fast code came across into the first real error of the text.
#[cold]
pub(crate) fn explain(text: &[u8], error: Error) -> Error {
    if error.kind == ErrorKind::NoMemory {
        return error;
    }
    if let Err(e) = std::str::from_utf8(text) {
        return Error { kind: ErrorKind::NotUtf8, position: e.valid_up_to() };
    }
    let Err(mistake) = Checker::new(text).document() else { return error };
    use ErrorKind::*;
    if mistake.kind == TooDeep {
        return error;
    }
    // Is it fine up to there, but not what the program asked for? If the mistake is
    // inside of a string, a number or a word, that was no value of another type.
    let is_whole = |value: &[u8]| match value.first() {
        Some(b'"') => Checker::new(value).string().is_ok(),
        _ => value.iter().any(|&byte| ends_scalar(byte)),
    };
    match (error.kind, text.get(error.position..mistake.position)) {
        (NotUtf8 | UnexpectedEnd | Syntax | ControlCharacter | TrailingText, _) => mistake,
        (Missing(_), Some(_)) => error,
        (_, Some(value)) if is_whole(value) => error,
        _ => mistake,
    }
}

/// The first mistake in a text, if there is one.
#[cold]
pub fn mistake(text: &[u8]) -> Option<Error> {
    if let Err(e) = std::str::from_utf8(text) {
        return Some(Error { kind: ErrorKind::NotUtf8, position: e.valid_up_to() });
    }
    Checker::new(text).document().err()
}

/// Is this valid from the start to the end, and can it be read? There are limits for how large
/// numbers are, and for how many values are inside of each other.
pub(crate) fn is_json(text: &[u8]) -> bool {
    let mut checker = Checker::new(text);
    checker.document().is_ok() && !checker.has_infinity
}

/// The same for a value that starts here and that can have anything after it. Returns where it
/// and the space after it end, or where it is not valid.
pub(crate) fn value_end(text: &[u8], start: usize) -> std::result::Result<usize, usize> {
    let mut checker = Checker::new(text);
    checker.at = start;
    let is_value = match checker.document() {
        Ok(()) => true,
        Err(error) => error.kind == ErrorKind::TrailingText,
    };
    if is_value && !checker.has_infinity { Ok(checker.at) } else { Err(checker.at) }
}

/// The first place where this is not valid, or its end if more is needed there.
#[cfg(test)]
pub(crate) fn first_mistake(text: &[u8]) -> Option<Error> {
    Checker::new(text).document().err()
}

struct Checker<'t> {
    text: &'t [u8],
    at: usize,
    /// The closing bracket of each container that is open, and how many there are.
    open: [u8; DEEPEST],
    depth: usize,
    /// There is a number that is too large.
    has_infinity: bool,
}

impl<'t> Checker<'t> {
    fn new(text: &'t [u8]) -> Self {
        Checker { text, at: 0, open: [0; DEEPEST], depth: 0, has_infinity: false }
    }

    fn error(&self, kind: ErrorKind) -> Error {
        Error { kind, position: self.at }
    }

    /// The next byte, which has to be there.
    fn byte(&self) -> Result<u8> {
        self.text.get(self.at).copied().ok_or(self.error(ErrorKind::UnexpectedEnd))
    }

    /// The same kind of error, but at another place.
    fn error_at(&self, kind: ErrorKind, position: usize) -> Error {
        Error { kind, position }
    }

    fn skip_while(&mut self, f: impl Fn(u8) -> bool) {
        while self.text.get(self.at).is_some_and(|&b| f(b)) {
            self.at += 1;
        }
    }

    fn space(&mut self) {
        self.skip_while(|b| matches!(b, b' ' | b'\n' | b'\r' | b'\t'));
    }

    /// The next byte opens a container that is closed by this one.
    fn open(&mut self, close: u8) -> Result<()> {
        let too_deep = self.error(ErrorKind::TooDeep);
        *self.open.get_mut(self.depth).ok_or(too_deep)? = close;
        self.depth += 1;
        self.at += 1;
        Ok(())
    }

    fn document(&mut self) -> Result<()> {
        'value: loop {
            self.space();
            match self.byte()? {
                b'{' => {
                    self.open(b'}')?;
                    self.space();
                    if self.byte()? != b'}' {
                        self.key()?;
                        continue;
                    }
                }
                b'[' => {
                    self.open(b']')?;
                    self.space();
                    if self.byte()? != b']' {
                        continue;
                    }
                }
                b'"' => self.string()?,
                b't' => self.word(b"true")?,
                b'f' => self.word(b"false")?,
                b'n' => self.word(b"null")?,
                b'-' | b'0'..=b'9' => self.number()?,
                _ => return Err(self.error(ErrorKind::NoValue)),
            }
            // A value ends here, or a container without values.
            loop {
                self.space();
                let Some(&close) = self.open[..self.depth].last() else {
                    let done = self.at == self.text.len();
                    return if done { Ok(()) } else { Err(self.error(ErrorKind::TrailingText)) };
                };
                match self.byte()? {
                    b',' => {
                        self.at += 1;
                        if close == b'}' {
                            self.space();
                            self.key()?;
                        }
                        continue 'value;
                    }
                    byte if byte == close => {
                        self.at += 1;
                        self.depth -= 1;
                    }
                    _ => return Err(self.error(ErrorKind::NoComma)),
                }
            }
        }
    }

    /// The name of a member and the colon after it.
    fn key(&mut self) -> Result<()> {
        if self.byte()? != b'"' {
            return Err(self.error(ErrorKind::NoName));
        }
        self.string()?;
        self.space();
        if self.byte()? != b':' {
            return Err(self.error(ErrorKind::NoColon));
        }
        self.at += 1;
        Ok(())
    }

    /// The quote at the start of the string is the next byte.
    fn string(&mut self) -> Result<()> {
        self.at += 1;
        loop {
            self.at = eight::find(self.text, self.at, eight::special);
            match self.byte()? {
                b'"' => {
                    self.at += 1;
                    return Ok(());
                }
                b'\\' => self.escape()?,
                0..0x20 => return Err(self.error(ErrorKind::ControlCharacter)),
                _ => self.at += 1,
            }
        }
    }

    /// The backslash at its start is the next byte. This is also where errors are.
    fn escape(&mut self) -> Result<()> {
        let start = self.at;
        self.at += 1;
        match self.byte()? {
            b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => self.at += 1,
            b'u' => match self.hex4(start)? {
                // One half of a character. The other half has to follow.
                0xD800..0xDC00 => {
                    let is_other = self.byte()? == b'\\' && {
                        self.at += 1;
                        self.byte()? == b'u' && (0xDC00..0xE000).contains(&self.hex4(start)?)
                    };
                    if !is_other {
                        return Err(self.error_at(ErrorKind::WrongEscape, start));
                    }
                }
                0xDC00..0xE000 => return Err(self.error_at(ErrorKind::WrongEscape, start)),
                _ => {}
            },
            _ => return Err(self.error_at(ErrorKind::WrongEscape, start)),
        }
        Ok(())
    }

    /// The `u` and the four digits after it, for an escape that starts at `start`.
    fn hex4(&mut self, start: usize) -> Result<u32> {
        self.at += 1;
        let mut code = 0;
        for _ in 0..4 {
            let digit = (self.byte()? as char).to_digit(16);
            code = code << 4 | digit.ok_or(self.error_at(ErrorKind::WrongEscape, start))?;
            self.at += 1;
        }
        Ok(code)
    }

    fn word(&mut self, word: &[u8]) -> Result<()> {
        let start = self.at;
        for &byte in word {
            if self.byte()? != byte {
                return Err(self.error_at(ErrorKind::NoValue, start));
            }
            self.at += 1;
        }
        if self.text.get(self.at).is_some_and(u8::is_ascii_alphanumeric) {
            return Err(self.error_at(ErrorKind::NoValue, start));
        }
        Ok(())
    }

    fn number(&mut self) -> Result<()> {
        let start = self.at;
        if self.byte()? == b'-' {
            self.at += 1;
            if self.byte()?.is_ascii_alphabetic() {
                return Err(self.error_at(ErrorKind::NoValue, start));
            }
        }
        if self.byte()? == b'0' {
            if self.text.get(self.at + 1).is_some_and(u8::is_ascii_digit) {
                return Err(self.error(ErrorKind::WrongNumber));
            }
            self.at += 1;
        } else {
            self.digits()?;
        }
        let is_whole = !matches!(self.text.get(self.at), Some(b'.' | b'e' | b'E'));
        if self.text.get(self.at) == Some(&b'.') {
            self.at += 1;
            self.digits()?;
        }
        let has_power = matches!(self.text.get(self.at), Some(b'e' | b'E'));
        if has_power {
            self.at += 1;
            if matches!(self.byte()?, b'+' | b'-') {
                self.at += 1;
            }
            self.digits()?;
        }
        if has_power || (!is_whole && self.at - start > f64::MAX_10_EXP as usize) {
            let number = str::from_utf8(&self.text[start..self.at]).unwrap_or_default();
            self.has_infinity |= number.parse().is_ok_and(f64::is_infinite);
        }
        Ok(())
    }

    /// At least one digit.
    fn digits(&mut self) -> Result<()> {
        if !self.byte()?.is_ascii_digit() {
            return Err(self.error(ErrorKind::WrongNumber));
        }
        self.skip_while(|b| b.is_ascii_digit());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(text: &str) -> Option<(ErrorKind, usize)> {
        let mistake = Checker::new(text.as_bytes()).document().err();
        mistake.map(|e| (e.kind, e.position))
    }

    #[test]
    fn json_is_fine() {
        for text in [
            "0",
            "-0",
            "1.5e+3",
            "1E9",
            "true",
            " null ",
            r#""""#,
            r#""\u00e9\uD83D\uDE00\n""#,
            "[]",
            "{}",
            "[ ]",
            "{ }",
            "[[],{}]",
            r#"{"a":[1,2,{"b":null}],"c":"d"}"#,
            "\t[ 1 ,\r\n2 ] ",
        ] {
            assert_eq!(check(text), None, "{text}");
        }
    }

    #[test]
    fn there_are_limits() {
        let digits = "1".repeat(400);
        let deep = |count| "[".repeat(count) + &"]".repeat(count);
        for (text, is_fine) in [
            ("[1e308]", true),
            ("[1e309]", false),
            ("[-1.5E+400, 1]", false),
            ("[1e-400]", true),
            ("[0e400]", true),
            (&digits, true),
            (&(digits.clone() + ".5"), false),
            (&(digits.clone() + "e-200"), true),
            (&("0.".to_owned() + &digits), true),
            (&deep(DEEPEST), true),
            (&deep(DEEPEST + 1), false),
        ] {
            assert_eq!(is_json(text.as_bytes()), is_fine, "{text}");
        }
    }

    #[test]
    fn mistakes_are_found_where_they_are() {
        use ErrorKind::*;
        for (text, kind, position) in [
            ("", UnexpectedEnd, 0),
            ("[1", UnexpectedEnd, 2),
            ("[1,]", NoValue, 3),
            ("[,1]", NoValue, 1),
            ("[1 2]", NoComma, 3),
            ("[1}", NoComma, 2),
            ("{]", NoName, 1),
            (r#"{"a"}"#, NoColon, 4),
            (r#"{"a":1,}"#, NoName, 7),
            ("{1:2}", NoName, 1),
            ("01", WrongNumber, 0),
            ("-00", WrongNumber, 1),
            ("1.", UnexpectedEnd, 2),
            ("[1.]", WrongNumber, 3),
            ("[-]", WrongNumber, 2),
            ("[1e]", WrongNumber, 3),
            ("[-Inf]", NoValue, 1),
            ("+1", NoValue, 0),
            ("tru", UnexpectedEnd, 3),
            ("[nul]", NoValue, 1),
            ("\"a\nb\"", ControlCharacter, 2),
            (r#""\x""#, WrongEscape, 1),
            (r#""\u12""#, WrongEscape, 1),
            (r#""a\uD83D""#, WrongEscape, 2),
            (r#""\uD83D\u0041""#, WrongEscape, 1),
            (r#""\uD83D\n""#, WrongEscape, 1),
            (r#""\uDE00""#, WrongEscape, 1),
            (r#""\uD83D"#, UnexpectedEnd, 7),
            ("{} {}", TrailingText, 3),
        ] {
            assert_eq!(check(text), Some((kind, position)), "{text}");
        }
    }

    #[test]
    fn values_of_another_type_are_whole() {
        use ErrorKind::*;
        for (text, position, kind, right) in [
            (r#"["a"x"#, 1, WrongType, 1),
            (r#"["a\"x"#, 1, UnexpectedEnd, 6),
            (r#"{"a"#, 1, UnexpectedEnd, 3),
            (r#"{"a": "b"#, 6, UnexpectedEnd, 8),
            (r#"{"a": "b\z""#, 6, WrongEscape, 8),
            ("[12", 1, UnexpectedEnd, 3),
            ("[12 x", 1, WrongType, 1),
            ("[tru]", 1, NoValue, 1),
        ] {
            let error = explain(text.as_bytes(), Error { kind: WrongType, position });
            assert_eq!(error, Error { kind, position: right }, "{text}");
        }
    }

    #[test]
    fn reasons_fit_the_mistakes() {
        for (text, reason) in [
            ("", "there is no text to read"),
            (" \n", "there is no text to read"),
            ("[1", "the text ends too early"),
            ("\u{FEFF}{}", "there is a byte order mark at the start"),
            ("[1,]", "there is nothing after this comma"),
            ("{\"a\":1 , }", "there is nothing after this comma"),
            ("[1,,2]", "there should be a value here"),
            ("{\"a\":}", "there should be a value here"),
            ("[1 2]", "there should be a comma or the right bracket here"),
            ("[1}", "there should be a comma or the right bracket here"),
            ("{\"a\" 1}", "there should be a colon here"),
            ("{'a':1}", "strings need double quotes"),
            ("['a']", "strings need double quotes"),
            ("{a:1}", "names need double quotes"),
            ("{1:1}", "names need double quotes"),
            ("{{}}", "there should be a name in double quotes here"),
            ("[1, // one\n2]", "there are no comments in JSON"),
            ("[1 /* one */]", "there are no comments in JSON"),
            ("1 # one", "there are no comments in JSON"),
            ("[True]", "true, false and null are written in small letters"),
            ("[NULL]", "true, false and null are written in small letters"),
            ("[None]", "this is called null in JSON"),
            ("[undefined]", "this is called null in JSON"),
            ("[NaN]", "there is no NaN or Infinity in JSON"),
            ("[-Infinity]", "there is no NaN or Infinity in JSON"),
            ("[nul]", "there should be a value here"),
            ("[truee]", "there should be a value here"),
            ("[+1]", "numbers start with a digit or a minus"),
            ("[.5]", "numbers start with a digit or a minus"),
            ("[-.5]", "there should be a digit here"),
            ("[1.]", "there should be a digit here"),
            ("[012]", "numbers do not start with extra zeros"),
            ("[\"\\x\"]", "there is no such escape in JSON"),
            ("[\"\\ud800\"]", "there is no such escape in JSON"),
            ("[\"a\tb\"]", "control characters need an escape in strings"),
            ("1 2", "there is more text after the end of the document"),
        ] {
            let error = Error { kind: ErrorKind::Syntax, position: 0 };
            let error = explain(text.as_bytes(), error);
            assert_eq!(error.reason(text.as_bytes()), reason, "{text}");
        }
    }
}
