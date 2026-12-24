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

/// A list or an object that has not ended yet.
enum Open {
    /// Where the name of the last member is, with its quotes.
    Object(Range<usize>),
    List(usize),
}

impl Open {
    /// The step to the last value in it.
    fn step<'t>(&self, text: &'t str) -> Option<Step<'t>> {
        let name = match self {
            Open::List(count) => return Some(Step::Item(*count)),
            Open::Object(name) => name.clone(),
        };
        let raw = text.get(name)?;
        let plain = raw.get(1..raw.len().checked_sub(1)?)?;
        Some(Step::Name(match plain.contains('\\') {
            true => Cow::Owned(crate::from_str::<String>(raw).ok()?),
            false => Cow::Borrowed(plain),
        }))
    }
}

/// Finds the value that starts or ends at this place. The text has to be valid JSON.
pub fn path(text: &str, place: usize) -> Option<Found<'_>> {
    find(text, |part, _| part.start == place || part.end == place)
}

/// Finds the value at the end of this way, or only the bracket at its start. If there are several
/// members with the same name, this is about the first one.
pub fn follow(text: &str, way: &[Step<'_>]) -> Option<Range<usize>> {
    let is_it = |open: &[(usize, Open)]| {
        let mut steps = open.iter().zip(way);
        open.len() == way.len()
            && steps.all(|((_, open), step)| open.step(text).as_ref() == Some(step))
    };
    find(text, |_, open| is_it(open)).map(|found| found.part)
}

/// Goes through all values, and stops at the first one that is right. Lists and objects come twice:
/// first only with their start, and then as a whole.
fn find(text: &str, is_it: impl Fn(&Range<usize>, &[(usize, Open)]) -> bool) -> Option<Found<'_>> {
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
                // Nobody knows yet where it ends.
                if is_it(&(start..start), &open) {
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
        if is_it(&part, &open) {
            break part;
        }
    };
    let around = open.last().map_or(0, |(start, _)| *start);
    let way = open.iter().map(|(_, open)| open.step(text)).collect::<Option<_>>()?;
    Some(Found { way, part, around })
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
    fn each_way_leads_back() {
        let text = r#" {"a": [1, {"b\"\u00e9": null}, []], "c": {"a": 5}, "a": 1} "#;
        for place in 0..text.len() {
            let Some(found) = path(text, place) else { continue };
            let part = follow(text, &found.way).unwrap();
            // For lists and objects, it can be the other bracket. And the second `a` is another one.
            let is_second = text[found.part.clone()] == *"1" && found.way.len() == 1;
            assert!(is_second || part.start == found.part.start, "{place}: {found:?}, {part:?}");
        }
        assert_eq!(follow(text, &[]), Some(1..2));
        assert_eq!(follow(text, &[Step::Name("c".into()), Step::Name("b".into())]), None);
        assert_eq!(follow(text, &[Step::Item(0)]), None);
        assert_eq!(follow(text, &[Step::Name("a".into()), Step::Item(3)]), None);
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
