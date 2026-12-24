//! Finding out which value is at some place of a document.
//!
//! This is only for messages, so it does not have to be fast. But it has to work for documents of
//! any depth, so it never calls itself.

use std::borrow::Cow;
use std::ops::Range;

use crate::read::scan::ends_scalar;

/// One step on the way from the document to a value inside of it.
#[derive(Clone, Debug, PartialEq)]
pub enum Step<'t> {
    Name(Cow<'t, str>),
    Item(usize),
}

/// A value in a document.
#[derive(Debug, Default, PartialEq)]
pub struct Found<'t> {
    /// The way there.
    pub way: Vec<Step<'t>>,
    /// Its text. If it is a list or an object, this can also be only the bracket at its start.
    pub part: Range<usize>,
    /// Where the list or the object starts that it is in.
    pub around: usize,
}

/// Finds the value that starts or ends at this place. The text has to be valid JSON.
pub fn path(text: &str, place: usize) -> Option<Found<'_>> {
    enum Open {
        /// Where the name of the last member is, with its quotes.
        Object(Range<usize>),
        List(usize),
    }
    let bytes = text.as_bytes();
    // All lists and objects that have not ended yet, and where they start.
    let mut open: Vec<(usize, Open)> = Vec::new();
    let (mut at, mut is_name) = (0, false);
    let part = loop {
        let start = at;
        let first = *bytes.get(at)?;
        at += 1;
        let part = match first {
            b' ' | b'\n' | b'\r' | b'\t' | b':' => continue,
            b',' => {
                match &mut open.last_mut()?.1 {
                    Open::List(count) => *count += 1,
                    Open::Object(_) => is_name = true,
                }
                continue;
            }
            b'[' | b'{' => {
                if start == place {
                    break start..at;
                }
                is_name = first == b'{';
                open.push((start, if is_name { Open::Object(0..0) } else { Open::List(0) }));
                continue;
            }
            b']' | b'}' => {
                is_name = false;
                open.pop()?.0..at
            }
            b'"' => {
                while *bytes.get(at)? != b'"' {
                    at += 1 + (bytes[at] == b'\\') as usize;
                }
                at += 1;
                if std::mem::take(&mut is_name) {
                    if let Some((_, Open::Object(name))) = open.last_mut() {
                        *name = start..at;
                    }
                    continue;
                }
                start..at
            }
            _ => {
                at += bytes[at..].iter().take_while(|&&byte| !ends_scalar(byte)).count();
                start..at
            }
        };
        if part.start == place || part.end == place {
            break part;
        }
    };
    let step = |(_, open): &(usize, Open)| match open {
        Open::List(count) => Some(Step::Item(*count)),
        Open::Object(name) => {
            let raw = text.get(name.clone())?;
            let plain = raw.get(1..raw.len().checked_sub(1)?)?;
            let name = match plain.contains('\\') {
                true => Cow::Owned(crate::from_str::<String>(raw).ok()?),
                false => Cow::Borrowed(plain),
            };
            Some(Step::Name(name))
        }
    };
    let around = open.last().map_or(0, |(start, _)| *start);
    Some(Found { way: open.iter().map(step).collect::<Option<_>>()?, part, around })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All values of a document with the way to each of them.
    fn all<'t>(text: &'t str) -> Vec<(String, &'t str)> {
        let show = |steps: Vec<Step<'t>>| {
            let show = |step| match step {
                Step::Name(name) => format!(".{name}"),
                Step::Item(count) => format!("[{count}]"),
            };
            steps.into_iter().map(show).collect::<String>()
        };
        let mut all: Vec<_> = (0..=text.len())
            .filter_map(|place| path(text, place))
            .map(|found| (show(found.way), &text[found.part]))
            .collect();
        all.dedup();
        all
    }

    #[test]
    fn finds_the_way_to_each_value() {
        assert_eq!(all("5"), [("".into(), "5")]);
        assert_eq!(all(" \"a\" "), [("".into(), "\"a\"")]);
        assert_eq!(
            all(r#"{"a": [1, {"b\"\u00e9": null}, []], "c": {}}"#),
            [
                ("", "{"),
                (".a", "["),
                (".a[0]", "1"),
                (".a[1]", "{"),
                (".a[1].b\"\u{e9}", "null"),
                (".a[1]", r#"{"b\"\u00e9": null}"#),
                (".a[2]", "["),
                (".a[2]", "[]"),
                (".a", r#"[1, {"b\"\u00e9": null}, []]"#),
                (".c", "{"),
                (".c", "{}"),
                ("", r#"{"a": [1, {"b\"\u00e9": null}, []], "c": {}}"#),
            ]
            .map(|(way, part)| (way.to_owned(), part))
        );
    }

    #[test]
    fn deep_documents_are_no_problem() {
        let text = "[".repeat(100_000) + &"]".repeat(100_000);
        assert_eq!(path(&text, 99_999).unwrap().way.len(), 99_999);
        let (way, part) = (vec![Step::Item(0); 99_999], 99_999..100_001);
        assert_eq!(path(&text, 100_001), Some(Found { way, part, around: 99_998 }));
    }

    #[test]
    fn nothing_is_there() {
        for text in ["", " ", "[1", "\"", "{\"a", "]", "[}", "{\"a\\"] {
            assert_eq!(path(text, 77), None, "{text}");
        }
    }
}
