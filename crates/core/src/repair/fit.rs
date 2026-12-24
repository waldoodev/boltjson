//! Finding out if the rest of a text goes together with what is open.

use super::brackets::Open;
use super::build::Repair;
use super::look::Kind;

/// How well something fits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Fit {
    No,
    /// It could be like this if there is nothing better.
    Maybe,
    /// It looks like it, but the same can be in a text with quotes.
    Likely,
    Sure,
}

/// So many commas in a row are one comma.
const COMMAS: usize = 8;

/// `},],}`: so often, a look goes on after brackets and a comma. Each time takes a bit of the
/// stack, and there can be millions of them. If there are more than this, it is not a text.
const TURNS: usize = 32;

/// Names whose end is missing are not longer than this.
const LONGEST: usize = 64;

impl Repair<'_, '_> {
    /// Could a value end here, if one looks at what comes then?
    pub fn ends(&self, end: usize) -> Fit {
        let text = &self.text;
        if text.is_tired() {
            return Fit::Sure;
        }
        let next = text.skip_after(end);
        if text.stops(next) {
            return Fit::Sure;
        }
        let comma = text.comma(next);
        if comma != 0 {
            return self.goes_on(next + comma, self.open.len());
        }
        if text.closer(next).is_some() {
            return self.closes(next, self.open.len());
        }
        // Everything else means that there is a comma or a bracket missing.
        let has_break = text.breaks(end, next);
        // In `"a": "b": 1`, the second quote is not the end of a string.
        let has_quote = text.quote(next).is_some();
        if text.name(next).is_some() && (has_break || (has_quote && self.is_in_object())) {
            return Fit::Sure;
        }
        let is_value = match self.is_in_object() {
            // `[{"a": "b" {"a": "c"}]`, or `"a": "b" "c"` like in Python
            true => {
                self.is_in_list_of_objects() && text.is_nested(next)
                    || next > end && text.is_string(next)
            }
            false => next > end && text.value(next) || text.is_nested(next),
        };
        // `"a" + "b"`
        let is_sum = text.get(next) == b'+' && text.quote(text.skip(next + 1)).is_some();
        match (is_value || is_sum, has_break) {
            (true, true) => Fit::Sure,
            (true, false) => Fit::Likely,
            (false, true) => Fit::Maybe,
            (false, false) => Fit::No,
        }
    }

    /// Could it go on like this after a comma, if so many brackets are still open?
    pub fn goes_on(&self, start: usize, level: usize) -> Fit {
        self.goes_on_with(start, level, TURNS)
    }

    /// The same for brackets that close something.
    pub fn closes(&self, start: usize, level: usize) -> Fit {
        self.closes_with(start, level, TURNS)
    }

    fn goes_on_with(&self, start: usize, level: usize, turns: usize) -> Fit {
        let text = &self.text;
        if text.is_tired() {
            return Fit::Sure;
        }
        let mut at = text.skip_after(start);
        for _ in 0..COMMAS {
            match text.comma(at) {
                0 => break,
                len => at = text.skip_after(at + len),
            }
        }
        if text.stops(at) || text.dots(at) != 0 {
            return Fit::Sure;
        }
        if text.closer(at).is_some() {
            return match turns.checked_sub(1) {
                Some(turns) => self.closes_with(at, level, turns),
                None => Fit::Sure,
            };
        }
        let has_break = text.breaks(start, at);
        let name = text.name(at);
        // This is right in an object, and in a list whose bracket is missing.
        if name.is_some_and(|name| name.is_quoted || has_break) {
            return Fit::Sure;
        }
        let is_next = match level.checked_sub(1).map(|last| self.open[last].kind) {
            Some(Kind::Object) => {
                let is_name = |at: usize| {
                    let Some((quote, len)) = text.quote(at) else {
                        // `{first name: "a", last name: "b"}`, or the start of a name
                        return self.open[level - 1].is_bare
                            && (text.has_words_and_colon(at) || text.is_end(text.word(at)));
                    };
                    let Some(end) = text.next_quote(at + len, quote) else {
                        // The text ends in the middle of a name.
                        return text.all.len() - at < LONGEST && !text.breaks(at, text.all.len());
                    };
                    let is_last = text.stops(text.skip(end + text.width(end)));
                    is_last || text.is_name_without_colon(at)
                };
                // `{"a": [1], [2]}`: this list was closed too early.
                let is_list = |open: &Open| open.kind == Kind::Array;
                let is_same_list = self.open.get(level).is_some_and(is_list)
                    && matches!(text.opener(at), Some((Kind::Array, _)));
                name.is_some()
                    || is_same_list
                    || is_name(at)
                    || text.has_words_and_member(at)
                    || (self.open[..level - 1].last().is_some_and(|open| open.kind != Kind::Object)
                        && text.is_nested(at))
            }
            Some(_) => text.value(at) || text.is_nested(at) || text.end_without_start(at).is_some(),
            None => text.is_nested(at) || (text.opener(at).is_some() && text.value(at)),
        };
        // It starts where the others start.
        let column = level.checked_sub(1).and_then(|last| self.open[last].column);
        let is_in_line = has_break && column.is_some() && text.column(at) == column;
        match (is_next, has_break) {
            (true, true) => Fit::Sure,
            (true, false) => Fit::Likely,
            (false, true) if is_in_line => Fit::Likely,
            (false, true) => Fit::Maybe,
            (false, false) => Fit::No,
        }
    }

    fn closes_with(&self, start: usize, mut level: usize, turns: usize) -> Fit {
        let text = &self.text;
        let mut at = start;
        while let Some((kind, len)) = text.closer(at) {
            match self.partner(kind, level) {
                Some(index) => level = index,
                // `print("a")` is not JSON.
                None if kind == Kind::Round => return Fit::No,
                // There is one too many.
                None => {}
            }
            at = text.skip_after(at + len);
            if text.is_tired() {
                return Fit::Sure;
            }
        }
        if text.stops(at) {
            return Fit::Sure;
        }
        let has_break = text.breaks(start, at);
        let comma = text.comma(at);
        let fit = if comma != 0 {
            self.goes_on_with(at + comma, level, turns)
        } else if text.name(at).is_some_and(|name| name.is_quoted || has_break)
            || text.is_nested(at)
        {
            Fit::Sure
        } else {
            Fit::No
        };
        if level == 0 && fit <= Fit::Maybe {
            // The document ends here, and there is something else after it. But if there are
            // more brackets later, then this could still be a text about brackets.
            return match (has_break, text.is_last_closer(at)) {
                (true, true) => Fit::Sure,
                (true, false) | (false, true) => Fit::Likely,
                (false, false) => Fit::Maybe,
            };
        }
        if fit == Fit::No && has_break { Fit::Maybe } else { fit }
    }
}
