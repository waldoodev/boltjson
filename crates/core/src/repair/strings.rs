//! Finding out where a string ends, even if there are quotes in it, or if there is none at its
//! end.

use super::build::Repair;
use super::fit::Fit;
use super::look::{Kind, Quote};
use crate::read::eight;

/// Where the contents of a string are.
#[derive(Clone, Copy, Debug)]
pub(super) struct Found {
    pub start: usize,
    pub end: usize,
    /// Where to go on after it.
    pub after: usize,
    /// The text ends in the middle of the string.
    pub is_cut: bool,
}

/// What the scan of a string has seen so far.
#[derive(Default)]
struct Seen {
    /// The last quote in the string was one before a word, so the next one is after it.
    is_inside: bool,
    /// How many brackets are open in JSON that is inside of the string.
    nested: usize,
    /// How many other brackets are open in the string.
    others: usize,
    /// From where to where there are brackets that close something, but not something that was
    /// opened in the string. These are only the last ones without anything in between.
    strays: Option<(usize, usize)>,
    /// How many quotes there were, without the ones in JSON.
    count: usize,
    /// The last one of them.
    last: Option<Found>,
    /// How many quotes had a backslash.
    escaped: usize,
    /// The first place where the string could have ended.
    maybe: Option<Found>,
    /// The same, but only if the JSON inside of the string is not really JSON.
    unlikely: Option<Found>,
}

impl Seen {
    /// Quotes in a text come in pairs, so one that is left over is the end.
    fn left_over(&self) -> Option<Found> {
        self.last.filter(|_| self.count % 2 == 1)
    }
}

impl Repair<'_, '_> {
    /// Finds the end of the string that starts with the quote that is here.
    ///
    /// With `is_escaped`, there is a backslash before both of its quotes.
    pub fn find_string(&self, at: usize, quote: Quote, len: usize, is_escaped: bool) -> Found {
        let text = &self.text;
        let is_quote = |at| text.quote(at).is_some_and(|(other, _)| quote.ends_with(other));
        let mut start = at + len;
        let mut is_double = false;
        if is_quote(start) && !is_escaped {
            let second = start + text.width(start);
            if let Some(found) = self.triple(at, second) {
                return found;
            }
            if self.ends(second) != Fit::No {
                return Found { start, end: start, after: second, is_cut: false };
            }
            let next = text.next_quote(second, quote).filter(|_| text.space(second) == 0);
            if let Some(after) = next.map(|end| end + text.width(end)) {
                // `""text""` or `""text"`, but not `""text" and more"`
                is_double = is_quote(after);
                if is_double || self.ends(after) >= Fit::Likely {
                    start = second;
                }
            }
        }
        let mut seen = Seen::default();
        let mut at = start;
        loop {
            let next = self.next_special(at, quote);
            text.walked(next.saturating_sub(at) + 1);
            at = next;
            if text.is_end(at) {
                break;
            }
            let width = text.width(at);
            match text.get(at) {
                b'\\' => {
                    let next = at + 1;
                    if is_quote(next) {
                        let after = next + text.width(next);
                        if is_escaped && self.ends(after) >= Fit::Likely {
                            return Found { start, end: at, after, is_cut: false };
                        }
                        seen.escaped += 1;
                    }
                    at = next + text.width(next);
                    continue;
                }
                b'{' | b'[' if seen.nested > 0 => seen.nested += 1,
                // JSON with other quotes in it is not a problem.
                b'{' | b'[' if self.has_json(at, quote) => {
                    if let Some(found) = self.end_before_brackets(start, at, &seen) {
                        return found;
                    }
                    seen.nested = 1;
                    seen.strays = None;
                }
                b'{' | b'[' => seen.others += 1,
                b'}' | b']' if seen.nested > 0 => {
                    seen.nested -= 1;
                    if seen.nested == 0 {
                        // It was JSON indeed.
                        seen.unlikely = None;
                    }
                }
                b'}' | b']' if seen.others > 0 => seen.others -= 1,
                b'}' | b']' => {
                    let is_next = |&(_, end): &(usize, usize)| text.is_space(end, at);
                    let first = seen.strays.filter(is_next).map_or(at, |(first, _)| first);
                    seen.strays = Some((first, at + width));
                }
                _ if is_quote(at) => {
                    let mut after = at + width;
                    if is_double && is_quote(after) {
                        after += text.width(after);
                    }
                    if let Some(found) = self.judge(start, at, after, quote, &mut seen) {
                        return found;
                    }
                    seen.strays = None;
                }
                _ => {}
            }
            at += width;
        }
        self.guess(start, &seen)
    }

    /// The next byte that could mean something.
    #[inline(always)]
    fn next_special(&self, at: usize, quote: Quote) -> usize {
        let bytes = self.text.all.as_bytes();
        if quote == Quote::Double {
            return eight::find(bytes, at, eight::quote_or_bracket);
        }
        let rest = bytes.get(at..).unwrap_or_default();
        let is_special =
            |byte: &u8| b"\"\\{[}]'`".contains(byte) || matches!(byte, 0xC2 | 0xE2 | 0xEF);
        rest.iter().position(is_special).map_or(bytes.len(), |len| at + len)
    }

    /// Is there JSON inside of this bracket that has the same quotes as the string around it?
    fn has_json(&self, at: usize, quote: Quote) -> bool {
        let Some((other, place)) = self.text.nested_quote(at) else { return false };
        // A quote in a comment before it could be the end of the string.
        quote.ends_with(other) && self.text.next_quote(at, quote) == Some(place)
    }

    /// `"""text"""`
    fn triple(&self, first: usize, second: usize) -> Option<Found> {
        let text = &self.text;
        let marks = ["\"\"\"", "'''"].into_iter().find(|marks| text.has(first, marks))?;
        let start = second + 1;
        if text.is_tired() {
            return None;
        }
        let end = text.find(start, marks)?;
        let after = end + marks.len();
        (self.ends(after) != Fit::No).then_some(Found { start, end, after, is_cut: false })
    }

    /// Decides if the string ends at this quote.
    fn judge(
        &self,
        start: usize,
        at: usize,
        after: usize,
        quote: Quote,
        seen: &mut Seen,
    ) -> Option<Found> {
        let text = &self.text;
        let found = Found { start, end: at, after, is_cut: false };
        let fit = self.ends(after);
        let is_end = match fit {
            Fit::Sure => true,
            Fit::Likely => !seen.is_inside,
            _ => !seen.is_inside && seen.others == 0 && self.has_own_closer(after),
        };
        if is_end && (seen.nested == 0 || text.is_tired()) {
            // `"she said "hi"}`: one quote is there for two. But the first one after a word can
            // only be the end.
            let end = if seen.is_inside && seen.nested == 0 { after } else { at };
            return Some(Found { end, ..found });
        }
        // `"text""`: there is one too many, unless the first one means inches.
        let is_twice = text.quote(after).is_some_and(|(other, _)| quote.ends_with(other));
        if is_twice && !seen.is_inside && seen.nested == 0 {
            let is_inch = text.before(at).is_some_and(|c| c.is_ascii_digit());
            let last = after + text.width(after);
            if !is_inch && self.ends(last) == Fit::Sure {
                return Some(Found { after: last, ..found });
            }
        }
        if let Some(found) = self.missing_end(start, at, quote, seen) {
            return Some(found);
        }
        if seen.nested == 0 {
            seen.count += 1;
            seen.last = Some(found);
        }
        if fit != Fit::No {
            let place = if seen.nested == 0 { &mut seen.maybe } else { &mut seen.unlikely };
            place.get_or_insert(found);
        }
        seen.is_inside = !seen.is_inside && text.opens(at);
        None
    }

    /// Is there a bracket after this quote that closes the last one that is open?
    fn has_own_closer(&self, after: usize) -> bool {
        let text = &self.text;
        let Some((kind, len)) = text.closer(text.skip_after(after)) else { return false };
        let is_own = self.open.last().is_some_and(|open| open.bracket == kind);
        // `endswith("}")` is a part of a program.
        is_own && text.quote(after + len).is_none()
    }

    /// Finds out if this quote is not the end of this string, but the start of the next one.
    fn missing_end(&self, start: usize, at: usize, quote: Quote, seen: &mut Seen) -> Option<Found> {
        let text = &self.text;
        if seen.nested > 0 || text.is_tired() {
            return None;
        }
        if let Some(found) = self.end_before_brackets(start, at, seen) {
            return Some(found);
        }
        let first = at + text.width(at);
        let next = text.next_quote(first, quote).map(|end| end + text.width(end));
        let is_next = if self.is_in_object() {
            if let Some(found) = self.end_before_bare_name(start, at, next, seen) {
                return Some(found);
            }
            text.name(at).is_some()
        } else {
            let ends = |end| text.is_alone(end) && self.ends(end) >= Fit::Likely;
            !seen.is_inside && text.opens(at) && next.is_some_and(ends)
        };
        if !is_next {
            return None;
        }
        let before = text.part(start, at).trim_end();
        let content = before.trim_end_matches([',', '，']).trim_end();
        let end = start + content.len();
        let has_comma = content.len() < before.len();
        let mut found = Found { start, end, after: end, is_cut: false };
        if has_comma || text.breaks(start + before.len(), at) {
            // `"a": "C:\new\", "b": 1`: this backslash was not meant for the quote.
            if content.ends_with("\\\"") && seen.escaped % 2 == 1 {
                found.end -= 1;
            }
            // A quote at the end of an earlier line is a better end, and so is one that is not
            // one of a pair.
            let other = seen.maybe.filter(|_| !seen.is_inside).or(seen.left_over());
            return other.or(Some(found));
        }
        // `"a": "text "b": 1`
        let is_text = content.ends_with(|c: char| c.is_alphanumeric() || ".!?)%".contains(c));
        if is_text && self.is_in_object() && content.len() < at - start {
            seen.maybe.get_or_insert(found);
        }
        None
    }

    /// `[{"a": "x}, {"a": "y"}]` or `{"a": ["x], "b": 1}`: the brackets do not belong to the
    /// string. Here is the next quote, or a bracket with JSON in it.
    fn end_before_brackets(&self, start: usize, at: usize, seen: &Seen) -> Option<Found> {
        let text = &self.text;
        let (first, last) = seen.strays?;
        let between = text.part(last, at);
        let is_comma = |c: char| matches!(c, ',' | '，' | ';');
        if text.is_tired() || !between.chars().all(|c| c.is_whitespace() || is_comma(c)) {
            return None;
        }
        let mut level = self.open.len();
        let mut place = first;
        while place < last {
            if let Some((kind, len)) = text.closer(place) {
                level = level.checked_sub(1)?;
                if self.open[level].bracket != kind {
                    return None;
                }
                place += len;
            } else {
                place += text.width(place);
            }
        }
        let is_next = match level.checked_sub(1).map(|last| self.open[last].kind) {
            Some(Kind::Object) => text.quote(at).is_some() && text.name(at).is_some(),
            Some(_) => text.opener(at).is_some() || text.is_string(at),
            None => text.opener(at).is_some(),
        };
        if !is_next || !(between.contains(is_comma) || text.breaks(last, at)) {
            return None;
        }
        let end = start + text.part(start, first).trim_end().len();
        Some(seen.left_over().unwrap_or(Found { start, end, after: first, is_cut: false }))
    }

    /// `"a": "x, b: "y"`: the last quote of the first one is missing, and all quotes of the next
    /// name.
    fn end_before_bare_name(
        &self,
        start: usize,
        at: usize,
        next: Option<usize>,
        seen: &Seen,
    ) -> Option<Found> {
        let text = &self.text;
        let before = text.part(start, at).trim_end().strip_suffix([':', '：'])?.trim_end();
        let rest = before.trim_end_matches(|c: char| c.is_alphanumeric() || c == '_');
        let content = rest.trim_end().strip_suffix([',', '，'])?.trim_end();
        let is_name = rest.len() < before.len() && !seen.is_inside && text.opens(at);
        if !is_name || self.ends(next?) != Fit::Sure {
            return None;
        }
        let end = start + content.len();
        Some(Found { start, end, after: end, is_cut: false })
    }

    /// There was no good place for the end of the string in the whole rest of the text.
    fn guess(&self, start: usize, seen: &Seen) -> Found {
        let text = &self.text;
        text.walked(text.all.len() - start);
        let is_whole = text.all.trim_end().trim_end_matches('`').trim_end().ends_with(['}', ']']);
        let left_over = seen.left_over().filter(|_| is_whole);
        let maybe = match self.is_in_object() && !is_whole {
            // The rest of the text is missing, so this can be a string without an end.
            true => None,
            false => seen.maybe.or(left_over).or(seen.unlikely),
        };
        maybe.unwrap_or_else(|| self.rest(start))
    }

    /// Everything up to the end of the text belongs to the string, except for the brackets that
    /// close what is open.
    fn rest(&self, start: usize) -> Found {
        let text = &self.text;
        let all = text.part(start, text.all.len()).trim_end();
        let count = |signs: [char; 2]| all.matches(signs).count();
        // Some of them could belong to brackets in the string.
        let mut others = count(['}', ']']).saturating_sub(count(['{', '[']));
        let without_fence = all.strip_suffix("```").map_or(all, str::trim_end);
        let mut content = without_fence;
        for open in &self.open {
            let closer = match open.bracket {
                Kind::Object => '}',
                Kind::Array => ']',
                Kind::Round => ')',
            };
            match content.strip_suffix(closer) {
                Some(rest) if others > 0 => content = rest.trim_end(),
                _ => break,
            }
            others -= 1;
        }
        if content.len() == without_fence.len() {
            let end = text.all.len();
            // The space before the end of a block does not belong to the string.
            let content = if self.is_in_block { start + all.len() } else { end };
            return Found { start, end: content, after: end, is_cut: true };
        }
        let content = content.trim_end_matches([',', '，']).trim_end();
        let end = start + content.len();
        Found { start, end, after: end, is_cut: false }
    }
}
