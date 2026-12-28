//! Making JSON of texts that are only almost JSON, as language models often write them.
//!
//! This goes over a text once, and writes a new one while it does. It always knows which
//! brackets are open. Whenever something does not fit, it looks at what comes next, and takes the
//! explanation that keeps the most: a quote without a backslash, a bracket that is missing, or
//! something that was never meant to be JSON.
//!
//! The new text is always valid. The time it takes only depends on how long the text is.

mod brackets;
mod build;
mod escapes;
mod find;
mod fit;
mod look;
mod out;
mod slashes;
mod strings;
mod words;

use std::borrow::Cow;

use build::{Repair, Start};
pub use find::end_of_thoughts;
use find::{Place, after_thinking, find_document, without_disguise};
use look::{Effort, Text};
use out::Out;
pub use slashes::is_doubtful;

use crate::error::{Error, ErrorKind, Result};
use crate::read::check::is_json;

/// Makes valid JSON of a text that is almost JSON.
///
/// This is for the answers of language models, and for what people write by hand. It finds the
/// JSON in a longer text, closes what is still open if the text ends too early, and repairs
/// quotes, commas, brackets, comments, words of Python and much more.
///
/// ```
/// let answer = "Sure! ```json\n{'name': 'Ann', \"quote\": \"she said \"hi\"\", \"tags\": [1, 2,";
/// let json = boltjson::repair(answer)?;
/// assert_eq!(json, r#"{"name": "Ann", "quote": "she said \"hi\"", "tags": [1, 2]}"#);
/// # Ok::<_, boltjson::Error>(())
/// ```
///
/// Text that is valid already stays as it is. If there are several documents, the result is a
/// list of them. It is only an error if there is no JSON in the text at all.
pub fn repair(text: &str) -> Result<Cow<'_, str>> {
    if is_json(text.as_bytes()) {
        return Ok(Cow::Borrowed(text));
    }
    repair_broken(text).map(Cow::Owned)
}

/// How long the text is without line breaks at its end, and without the space after them.
///
/// Files end with one, and so does what `echo` writes. If the document was cut off, this break
/// would look like a part of its last text, or like the end of its last word.
pub fn without_last_breaks(text: &[u8]) -> usize {
    let end = text.trim_ascii_end().len();
    let space = &text[end..];
    let first = space.iter().position(|byte| matches!(byte, b'\n' | b'\r'));
    end + first.unwrap_or(space.len())
}

/// The same for a text that is not valid for sure.
pub fn repair_broken(text: &str) -> Result<String> {
    repair_and_look(text).map(|(new, _)| new)
}

/// The same, and it also says if the text ended before the document did, so that something can be
/// missing.
pub fn repair_and_look(text: &str) -> Result<(String, bool)> {
    let text = &text[..without_last_breaks(text.as_bytes())];
    // The whole document can be the contents of a string, and that can be in a string again.
    let mut inner = None;
    for _ in 0..3 {
        match without_disguise(inner.as_deref().unwrap_or(text)) {
            Some(text) => inner = Some(text),
            None => break,
        }
    }
    all_documents(inner.as_deref().unwrap_or(text))
}

/// Where the document starts, if this is the start of a text, and if the rest of it probably does
/// not change that.
pub fn start_of_document(start: &str) -> Option<usize> {
    let effort = Effort::new(start);
    let text = Text::new(start, &effort);
    let place = find_document(&text, after_thinking(&text), false)?;
    (place.is_sure && place.start == Start::Bracket).then_some(place.at)
}

/// Repair up to an opening bracket without inventing closing brackets for the stream.
/// A choice between conflicting brackets can depend on what follows, so do not resume
/// from a prefix where that choice has already had to be made.
pub(crate) fn open_prefix(prefix: &str) -> Option<String> {
    let effort = Effort::new(prefix);
    let text = Text::new(prefix, &effort);
    let place = find_document(&text, after_thinking(&text), false)?;
    if !place.is_sure || place.start != Start::Bracket || place.limit < prefix.len() {
        return None;
    }
    let mut out = Out::with_room(prefix.len() + 64);
    out.add(" ");
    let mut repair = Repair::new(&text, out, false, false);
    repair.document(place.at, place.start, prefix.len());
    if repair.faults != 0
        || repair.is_too_deep
        || repair.out.is_full
        || text.is_tired()
        || repair.at != prefix.len()
        || repair.open.len() < 2
    {
        return None;
    }
    String::from_utf8(repair.out.finish(None)).ok()
}

fn all_documents(all: &str) -> Result<(String, bool)> {
    // What is around the documents should not use up what is needed for them.
    let (outside, inside) = (Effort::new(all), Effort::new(all));
    let result = all_with(all, [&outside, &inside]);
    if cfg!(fuzzing) {
        let steps = outside.taken.get() + inside.taken.get();
        let most = all.len() * (2 * look::STEPS + Effort::MOST) + 1000;
        assert!(steps <= most, "{steps} steps for {} bytes", all.len());
    }
    result
}

fn all_with(all: &str, [outside, inside]: [&Effort; 2]) -> Result<(String, bool)> {
    let error = |kind| Error { kind, position: 0 };
    let mut out = Out::with_room(all.len() + 64);
    // If there are several documents, then this is the bracket of a list.
    out.add(" ");
    let (mut count, mut is_cut_off) = (0, false);
    let (around, text) = (Text::new(all, outside), Text::new(all, inside));
    let mut from = after_thinking(&around);
    while let Some(place) = find_document(&around, from, count > 0) {
        if count > 0 {
            out.add(", ");
        }
        let is_cut;
        (out, from, is_cut) = document(&text, &place, out)?;
        is_cut_off |= is_cut;
        // The next one cannot be at the same place.
        from = from.max(place.at + text.width(place.at));
        count += 1;
    }
    if count == 0 {
        (count, is_cut_off) = find::single_values(&around, &mut out);
    }
    match count {
        0 => return Err(error(ErrorKind::NoJson)),
        1 => {}
        _ => out.add("]"),
    }
    if out.is_full {
        return Err(error(ErrorKind::NoMemory));
    }
    let bracket = (count > 1).then_some(b'[');
    let new = String::from_utf8(out.finish(bracket)).map_err(|_| error(ErrorKind::NotUtf8))?;
    Ok((new, is_cut_off))
}

/// Repairs one document, and adds it to the others. If the brackets do not fit together, the
/// indentation can say where the mistake is.
///
/// Returns the text with the new document, where to go on, and if the end of it is missing.
fn document(whole: &Text<'_>, place: &Place, mut out: Out) -> Result<(Out, usize, bool)> {
    let start = out.len();
    let has_limit = place.limit < whole.all.len();
    let block = whole.up_to(place.limit);
    let text = if has_limit { &block } else { whole };
    if let Some(end) = end_of_valid(text, place.at) {
        out.add(text.part(place.at, end));
        return Ok((out, end, false));
    }
    let run = |text: &Text<'_>, out: Out, is_guided: bool| {
        let mut repair = Repair::new(text, out, is_guided, has_limit);
        repair.document(place.at, place.start, usize::MAX);
        let Repair { out, at, faults, is_guide_useful, is_too_deep, is_cut_off, .. } = repair;
        (out, Run { at, faults, is_guide_useful, is_too_deep, is_cut_off })
    };
    let (mut out, mut best) = run(text, out, false);
    let others = [
        (text, true, best.is_guide_useful),
        // What looks like the end of the block could be in a string.
        (whole, false, has_limit),
        (whole, true, has_limit),
    ];
    for (text, is_guided, _) in others.into_iter().filter(|(.., is_useful)| *is_useful) {
        let is_same = text.all.len() == place.limit;
        if best.faults == 0 || best.is_too_deep || out.is_full || text.is_tired() {
            break;
        }
        let (new, other) = run(text, Out::default(), is_guided);
        let is_better = other.faults < best.faults || is_same && other.faults == best.faults;
        if is_better && !other.is_too_deep && !new.is_full {
            out = new.replace_end(out, start);
            best = other;
        }
    }
    if best.is_too_deep {
        return Err(Error { kind: ErrorKind::TooDeep, position: best.at });
    }
    Ok((out, best.at, best.is_cut_off))
}

/// Often, nothing is wrong with a document, but there is other text around it. Returns where it
/// ends then.
fn end_of_valid(text: &Text<'_>, at: usize) -> Option<usize> {
    let end = text.end_of_valid(at)?;
    let next = text.skip_after(end);
    // `{"a": 1}, "b": 2}`, or `{"a": "print("}")"}`
    let has_more = text.quote(end).is_some()
        || text.comma(next) != 0
        || text.closer(next).is_some()
        || text.name(next).is_some_and(|name| name.is_quoted);
    (!has_more && !is_doubtful(text.part(at, end))).then_some(end)
}

/// How it went.
struct Run {
    /// Where the document ends.
    at: usize,
    faults: usize,
    is_guide_useful: bool,
    is_too_deep: bool,
    is_cut_off: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything that means something to the repair.
    #[rustfmt::skip]
    const PARTS: [&str; 45] = [
        "{", "}", "[", "]", "(", ")", "\"", "'", "`", "```", "\\", ",", ":", "=", "\n", " ",
        "//", "/*", "*/", "#", "...", "“", "”", "：", "，", "｛", "］", "a", "\"a\"", "1", "-",
        "\\\"", "\\n", "名", "\u{a0}", "\"a\": ", "a: ", "a(", "\"\"\"", "b\"", "\n    ",
        "\n```\n", "```json\n", "\n\"a\": 1,", "http://",
    ];

    /// Nobody should be able to keep a computer busy with a long text that is made for it. So even
    /// if there are no steps left from the start, no text may need too many for each byte.
    #[test]
    fn steps_for_each_byte() {
        let mut most = 0;
        for first in PARTS {
            for second in PARTS {
                let unit = first.to_owned() + second;
                for end in [" ", "\u{a0}", "a", "\"", "\\\"", "]", "{", "//", "1,\n"] {
                    let text = unit.repeat(1500 / unit.len()) + &end.repeat(1500 / end.len());
                    let [outside, inside] = [Effort::with_steps(0), Effort::with_steps(0)];
                    _ = all_with(&text, [&outside, &inside]);
                    let steps = (outside.taken.get() + inside.taken.get()) / text.len();
                    assert!(steps <= Effort::MOST, "{steps}: {unit:?} and then {end:?}");
                    most = most.max(steps);
                }
            }
        }
        // If this gets much smaller, the limit can be smaller as well.
        assert!(most > Effort::MOST / 2, "never more than {most}");
    }
}
