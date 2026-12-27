//! Finding out which value is at some place of a document.
//!
//! This is only for messages, so it does not have to be fast. But it has to work for documents of
//! any depth, so it never calls itself.

use std::borrow::Cow;
use std::cell::RefCell;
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

/// Finds the value at the end of this way. If something on the way is missing, this is the value
/// where it should be. If there are several members with the same name, the last one counts. The
/// text has to be valid JSON.
pub fn follow(text: &str, way: &[Step<'_>]) -> Option<Range<usize>> {
    // Everything on the way that is there, from the outside to the inside.
    let found = RefCell::new(Vec::<Range<usize>>::new());
    find(text, |part, open| {
        let mut found = found.borrow_mut();
        let is_on_way = open.last().is_none_or(|(start, inner)| {
            let before = open.len() - 1;
            found.get(before).is_some_and(|around| around.start == *start)
                && inner.step(text).is_some_and(|step| way.get(before) == Some(&step))
        });
        if is_on_way {
            // Lists and objects come a second time when they end, and then all in them is still
            // right.
            if found.get(open.len()).is_none_or(|known| known.start != part.start) {
                found.truncate(open.len());
            }
            match found.get_mut(open.len()) {
                Some(known) => *known = part.clone(),
                None => found.push(part.clone()),
            }
        }
        // There could be another one with the same name.
        false
    });
    found.into_inner().pop()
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
        let a = Step::Name("a".into());
        for place in 0..text.len() {
            let Some(found) = path(text, place) else { continue };
            let part = follow(text, &found.way).unwrap();
            // The second `a` is what counts, and it has nothing inside of it.
            let is_first = found.way.first() == Some(&a) && found.part.start < 40;
            assert_eq!(is_first, part.start != found.part.start, "{place}: {found:?}, {part:?}");
            assert!(!is_first || &text[part] == "1");
        }
        let b = Step::Name("b".into());
        let whole = text.trim();
        for (way, right) in [
            (vec![], whole),
            (vec![a.clone()], "1"),
            (vec![Step::Name("c".into()), a.clone()], "5"),
            // These are not there, so it is about the value where they should be.
            (vec![a.clone(), Step::Item(2)], "1"),
            (vec![Step::Name("c".into()), b.clone()], r#"{"a": 5}"#),
            (vec![Step::Name("c".into()), b.clone(), a.clone()], r#"{"a": 5}"#),
            (vec![Step::Name("c".into()), Step::Item(0)], r#"{"a": 5}"#),
            (vec![Step::Item(0)], whole),
            (vec![b, a], whole),
        ] {
            assert_eq!(follow(text, &way).map(|part| &text[part]), Some(right), "{way:?}");
        }
        let text = "[[1, 2], [], [3, [4, 5]]]";
        let at = |way: &[usize]| {
            let way: Vec<_> = way.iter().map(|&at| Step::Item(at)).collect();
            follow(text, &way).map(|part| &text[part])
        };
        assert_eq!([at(&[0, 1]), at(&[2, 0]), at(&[2, 1, 1])], [Some("2"), Some("3"), Some("5")]);
        assert_eq!([at(&[0, 2]), at(&[1, 0]), at(&[3])], [Some("[1, 2]"), Some("[]"), Some(text)]);
        assert_eq!([at(&[2, 1, 2]), at(&[2, 0, 0])], [Some("[4, 5]"), Some("3")]);
        assert_eq!(follow(" ", &[]), None);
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
