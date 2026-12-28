//! Putting a document together again: members, items and values.

use super::brackets::Open;
use super::escapes::About;
use super::fit::Fit;
use super::look::{Kind, Quote, Text};
use super::out::Out;
use super::words;

/// How a document starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Start {
    Bracket,
    /// The bracket of the object is missing.
    Member,
    /// The bracket of the list is missing.
    Item,
}

/// Goes over a document and writes a new one.
pub(super) struct Repair<'a, 't> {
    pub text: &'a Text<'t>,
    pub at: usize,
    pub out: Out,
    pub open: Vec<Open>,
    /// The container that was closed last, and where the new text ended then.
    pub closed: Option<(Open, usize)>,
    /// All space before this place is written already.
    pub led: usize,
    /// How many mistakes there were with brackets.
    pub faults: usize,
    /// Trust the indentation more than the brackets.
    pub is_guided: bool,
    /// Would it have made a difference?
    pub is_guide_useful: bool,
    /// Where it changed something last. Once is enough at every place, or it could go back and
    /// forth forever.
    pub guided_at: Option<usize>,
    pub is_too_deep: bool,
    /// The document is in a block of code, so it should be complete.
    pub is_in_block: bool,
    /// The text ended before the document did.
    pub is_cut_off: bool,
    /// The bracket at the start is missing, so it says nothing if there is none at the end.
    pub has_own_start: bool,
}

/// How many quotes a name can have in it.
const COUNT_OF_QUOTES: usize = 8;

/// How long names can be that have spaces in them, but no quotes around them.
const LONGEST_NAME: usize = 128;

/// About as long as it takes to look at so many bytes, there is something to do for every member
/// or item.
const STEPS: usize = 32;

/// So often in a row, a bracket can be closed or opened that is not in the text.
const MOST_WITHOUT_TEXT: usize = 8;

impl<'a, 't> Repair<'a, 't> {
    pub fn new(text: &'a Text<'t>, out: Out, is_guided: bool, is_in_block: bool) -> Self {
        Repair {
            text,
            at: 0,
            out,
            open: Vec::new(),
            closed: None,
            led: 0,
            faults: 0,
            is_guided,
            is_guide_useful: false,
            guided_at: None,
            is_too_deep: false,
            is_in_block,
            is_cut_off: false,
            has_own_start: false,
        }
    }

    /// Repairs the document that starts here.
    pub fn document(&mut self, at: usize, start: Start, end: usize) {
        self.at = at;
        self.led = at;
        self.has_own_start = start != Start::Bracket;
        match start {
            Start::Bracket => self.value(),
            Start::Member => self.open(Kind::Object, 0),
            Start::Item => self.open(Kind::Array, 0),
        }
        self.run(end, usize::MAX);
    }

    /// Goes on until the document ends, up to this place, or until there are too many mistakes.
    pub fn run(&mut self, end: usize, too_many: usize) {
        let mut standing = 0;
        loop {
            while !self.open.is_empty() {
                let is_enough = self.at >= end || self.faults >= too_many;
                if is_enough || self.is_too_deep || self.out.is_full {
                    return;
                }
                self.text.walked(STEPS);
                let before = self.at;
                match self.is_in_object() {
                    true => self.member(),
                    false => self.item(),
                }
                standing = if self.at > before { 0 } else { standing + 1 };
                if standing > MOST_WITHOUT_TEXT {
                    // This should not be possible, but nothing would be worse than to go on like
                    // this forever.
                    debug_assert!(false, "no way forward from {before}");
                    self.skip_nonsense();
                    standing = 0;
                }
            }
            if !self.goes_on_after_end() {
                break;
            }
        }
        self.count_what_is_left();
    }

    pub fn is_in_object(&self) -> bool {
        self.open.last().is_some_and(|open| open.kind == Kind::Object)
    }

    /// Is this an object that is an item of a list?
    pub fn is_in_list_of_objects(&self) -> bool {
        matches!(&self.open[..], [.., list, _] if list.kind != Kind::Object)
    }

    /// Copies the space before this place, so that the new text looks like the old one.
    pub fn lead(&mut self, at: usize) {
        let space = self.text.part(self.led, at);
        let is_space = |byte: &u8| matches!(byte, b' ' | b'\n' | b'\r' | b'\t');
        let len = space.bytes().rev().take_while(is_space).count();
        self.out.add(&space[space.len() - len..]);
        self.led = at;
    }

    // Members and items.

    /// Goes to the next member or item.
    fn next(&mut self) {
        let is_in_object = self.is_in_object();
        let mut is_after = is_in_object || self.open.last().is_some_and(|open| open.count > 0);
        loop {
            self.at = self.text.skip_all(self.at, is_after);
            let comma = self.text.comma(self.at);
            let dots = self.text.dots(self.at);
            if comma != 0 {
                self.at += comma;
                is_after = is_in_object;
                if let Some(open) = self.open.last_mut() {
                    open.has_comma = open.count > 0;
                }
            } else if dots != 0 && (is_in_object || self.text.is_alone(self.at + dots)) {
                self.at += dots;
            } else {
                return;
            }
        }
    }

    /// Everything that members and items have in common before they start. Returns `true` if
    /// there is none.
    fn is_done(&mut self) -> bool {
        self.next();
        let at = self.at;
        if self.text.stops(at) {
            let faults = self.faults;
            self.is_cut_off |= self.open.len() > usize::from(self.has_own_start);
            self.close_down_to(0);
            // If the text ends in the middle of something, then this is not about brackets.
            if !self.is_in_block && !self.text.is_after_closer(at) {
                self.faults = faults;
            }
            return true;
        }
        if let Some((kind, len)) = self.text.closer(at) {
            self.closer(kind, len);
            return true;
        }
        self.is_somewhere_else(at)
    }

    /// Does the indentation say that this is not a part of what is open? Then this changes what is
    /// open, but only if the indentation is what counts.
    fn is_somewhere_else(&mut self, at: usize) -> bool {
        let text = self.text;
        let Some(column) = text.column(at).filter(|_| self.guided_at != Some(at)) else {
            return false;
        };
        let is_here = |open: &Open| open.column == Some(column);
        let first = self.open.last().and_then(|open| open.column);
        let is_inside = first.is_some_and(|first| column >= first);
        // `}},` and then a member of the one that was closed by the second bracket.
        let is_closed_too_early =
            |open: &Open| is_here(open) && (open.kind == Kind::Object) == text.name(at).is_some();
        // It could also be as far to the right as the members of an object around this one.
        let index = match is_inside {
            true if first == Some(column) => None,
            true => self.just_closed().is_some_and(is_closed_too_early).then_some(usize::MAX),
            false if text.is_tired() => None,
            false => {
                let index = self.open.iter().rposition(is_here);
                text.walked(self.open.len() - index.unwrap_or(0));
                index
            }
        };
        let Some(index) = index else { return false };
        self.is_guide_useful = true;
        if self.is_guided {
            self.guided_at = Some(at);
            match is_inside {
                true => self.reopen(),
                false => self.close_down_to(index + 1),
            }
        }
        self.is_guided
    }

    /// Writes what is before a member or an item.
    fn begin(&mut self, at: usize) {
        let column = self.text.column(at);
        let Some(open) = self.open.last_mut() else { return };
        open.count += 1;
        open.has_comma = false;
        if open.count == 1 {
            open.column = column;
        } else {
            self.out.add(",");
        }
        self.lead(at);
    }

    fn member(&mut self) {
        if self.is_done() {
            return;
        }
        let at = self.at;
        if let Some((kind, len)) = self.text.opener(at) {
            return self.opener_instead_of_name(kind, len);
        }
        let text = self.text;
        let name = match text.name(at) {
            Some(name) => Some((name.start, name.end, name.colon)),
            None => self.unclear_name(at),
        };
        let Some((start, end, after)) = name else {
            return self.skip_nonsense();
        };
        let mut value = text.skip_all(after, false);
        let mut has_colon = false;
        while text.colon(value) != 0 {
            value = text.skip_all(value + text.colon(value), false);
            has_colon = true;
        }
        if text.is_fence(value) && self.block(value).is_none() {
            self.at = value;
            return;
        }
        if self.is_cut(value) {
            // Nobody knows what it would have been.
            self.at = text.all.len();
            return;
        }
        let is_missing = text.comma(value) != 0
            || text.closer(value).is_some()
            // `"a":` and then the next member in the next line.
            || (has_colon && text.breaks(after, value) && text.name(value).is_some());
        let is_first = self.open.last().is_some_and(|open| open.count == 0);
        if is_missing && !has_colon {
            // `{1, 2}` and `{"a", "b"}` are sets of Python.
            if is_first {
                return self.change_into_list();
            }
            if text.quote(at).is_none() {
                return self.skip_nonsense();
            }
        }
        if is_missing && start == end && text.quote(at).is_none() {
            // `{:}`
            self.at = value;
            return;
        }
        self.begin(at);
        self.out.add("\"");
        let quote = text.quote(at).and_then(|(quote, _)| quote.byte());
        let about = About { is_name: true, quote, ..About::default() };
        self.out.contents(text.part(start, end), about);
        self.out.add("\":");
        if let Some(open) = self.open.last_mut() {
            open.is_bare = text.quote(at).is_none();
            if is_first {
                open.first = (start, end);
            }
        }
        self.at = value;
        if is_missing {
            self.out.add("null");
        } else {
            self.lead(value);
            self.value();
        }
    }

    /// A name whose end or colon is not where it should be. Returns where it starts and ends,
    /// and where to go on.
    fn unclear_name(&self, at: usize) -> Option<(usize, usize, usize)> {
        let text = self.text;
        let line = text.line_end(at);
        let Some((quote, len)) = text.quote(at) else {
            // `{first name: "x"}`
            let line = line.min(at + LONGEST_NAME);
            let mut colon = at;
            while colon < line && text.colon(colon) == 0 {
                match text.get(colon) {
                    b',' | b'"' | b'\'' | b'{' | b'}' | b'[' | b']' => colon = line,
                    _ => colon += text.width(colon),
                }
            }
            if colon < line && !text.has(colon, "://") {
                return Some((at, at + text.part(at, colon).trim_end().len(), colon));
            }
            // `{a "b"}`, but not `{"x": 1, words "a": 1}`
            let end = text.word(at);
            let next = text.skip(end);
            let is_value = next > end && text.value(next) && text.name(next).is_none();
            return (end > at && (is_value || text.is_alone(end))).then_some((at, end, end));
        };
        let start = at + len;
        let first = text.next_quote(start, quote);
        if let Some(end) = first {
            let after = end + text.width(end);
            let next = text.skip(after);
            let is_clear = text.stops(next)
                || text.comma(next) != 0
                || text.closer(next).is_some()
                || text.value(next) && (next > after || text.quote(next).is_none());
            if text.colon(next) != 0 || (is_clear && !text.breaks(start, end)) {
                return Some((start, end, after));
            }
        }
        // `{"key: "value"}`, `{"key: 1, "b": 2}`
        let end = first.unwrap_or(line).min(line).min(start + LONGEST_NAME);
        let mut colon = start;
        while colon < end && !matches!(text.get(colon), b':' | 0xEF) {
            colon += 1;
        }
        if colon < end && text.colon(colon) != 0 {
            return Some((start, start + text.part(start, colon).trim_end().len(), colon));
        }
        // `{"the "big" one": 1}`
        let end = first.filter(|&end| end < line)?;
        let after = end + text.width(end);
        let mut last = end;
        for _ in 0..COUNT_OF_QUOTES {
            let next = text.next_quote(last + text.width(last), quote);
            let Some(next) = next.filter(|&next| next < line) else { break };
            // `{"a" x, "b": 1}`
            let is_after_comma = text.part(after, next).trim_end().ends_with(',');
            if is_after_comma && text.name(next).is_some() {
                break;
            }
            last = next;
            let after = last + text.width(last);
            if text.colon(text.skip(after)) != 0 {
                return Some((start, last, after));
            }
            if text.is_alone(after) {
                break;
            }
        }
        Some((start, end, after))
    }

    /// `{"a": 1, {"b": 2}`
    fn opener_instead_of_name(&mut self, kind: Kind, len: usize) {
        let is_in_list = self.is_in_list_of_objects();
        let next = self.text.skip(self.at + len);
        let has_lists = matches!(self.text.opener(next), Some((Kind::Array, _)));
        let Some(open) = self.open.last_mut() else { return };
        let is_first = open.count == 0;
        match kind {
            // `[{"a": 1, {"a": 2}]`: the last object is not closed.
            Kind::Object if is_in_list && !is_first => return self.close(None),
            // `{{"a": 1}}` is how templates have it.
            Kind::Object => open.is_double = true,
            _ if is_first => return self.change_into_list(),
            // `{"a": [1], [2]}`
            Kind::Array if self.just_closed().is_some_and(|open| open.kind == Kind::Array) => {
                self.reopen();
                // `{"a": [[1], [2]], [3]}`
                if !has_lists && self.open.last().is_some_and(|open| open.width.is_some()) {
                    return self.close_row();
                }
            }
            _ => self.faults += 1,
        }
        self.at += len;
    }

    /// Something in curly brackets has no names, so it is a list. Nothing is written yet.
    fn change_into_list(&mut self) {
        let Some(open) = self.open.last_mut() else { return };
        open.kind = Kind::Array;
        self.out.set(open.start, b'[');
    }

    /// Goes to the next place that can have a meaning.
    fn skip_nonsense(&mut self) {
        let text = self.text;
        let mut at = self.at;
        loop {
            at += text.width(at);
            let has_meaning = text.stops(at)
                || text.get(at) == b'\n'
                || text.quote(at).is_some()
                || text.comma(at) != 0
                || text.closer(at).is_some()
                || text.opener(at).is_some();
            if has_meaning {
                break;
            }
        }
        self.at = at;
    }

    fn item(&mut self) {
        if self.is_done() {
            return;
        }
        let at = self.at;
        // `Step 1: go"` is a string without its first quote.
        if self.text.end_without_start(at).is_none() && self.text.is_member(at) {
            return self.member_in_list(at);
        }
        if self.text.colon(at) != 0 {
            self.at += self.text.colon(at);
            return;
        }
        if self.is_cut(at) {
            self.at = self.text.all.len();
            return;
        }
        self.begin(at);
        let start = self.out.len();
        let is_list = matches!(self.text.opener(at), Some((Kind::Array, _)));
        if let Some(open) = self.open.last_mut().filter(|open| open.width.is_some()) {
            open.row = match open.row {
                _ if is_list => None,
                Some((start, count)) => Some((start, count + 1)),
                None => Some((start, 1)),
            };
        }
        self.value();
    }

    /// Does the text end before there is a value? One sign alone is not a number yet.
    fn is_cut(&self, at: usize) -> bool {
        let sign = usize::from(matches!(self.text.get(at), b'-' | b'+'));
        self.text.is_end(self.text.skip(at + sign))
    }

    /// `["a": 1]`
    fn member_in_list(&mut self, at: usize) {
        let Some(list) = self.open.last() else { return };
        // If the indentation counts, then it can say that this is an item indeed.
        let column = self.text.column(at).filter(|_| self.is_guided);
        let is_item = column.is_some() && column == list.column;
        let is_in_object = matches!(&self.open[..], [.., open, _] if open.kind == Kind::Object);
        if list.count > 0 && is_in_object && !is_item {
            // `{"a": [1, 2, "b": 3}`: the list is not closed.
            return self.close(None);
        }
        if let (Some(closed), Some(name)) = (self.just_closed(), self.text.name(at)) {
            // `[{"a": 1}, "b": 2}]`: the last object goes on, but not if this is how it starts.
            let is_object = closed.kind == Kind::Object && !is_item;
            let first = self.text.part(closed.first.0, closed.first.1);
            if is_object && first != self.text.part(name.start, name.end) {
                return self.reopen();
            }
        }
        self.faults += 1;
        self.begin(at);
        self.open(Kind::Object, 0);
        // It has no bracket, so it starts where its first member starts.
        let column = self.text.column(at);
        if let Some(open) = self.open.last_mut() {
            open.column = column;
        }
    }

    // Values.

    fn value(&mut self) {
        let text = self.text;
        let at = self.at;
        if let Some((quote, len)) = text.quote(at) {
            return self.string(at, quote, len, false);
        }
        if let Some((kind, len)) = text.opener(at) {
            if let Some(end) = self.end_of_escaped(at + len) {
                return self.contents(at, end, end + 1);
            }
            if kind != Kind::Round || text.holds_values(at + len) {
                return self.open(kind, len);
            }
        }
        if text.get(at) == b'\\'
            && let Some((quote, len)) = text.quote(at + 1)
        {
            return self.string(at + 1, quote, len, true);
        }
        if let Some((start, end, after)) = self.block(at) {
            return self.contents(start, end, after);
        }
        let end = text.word(at);
        let word = text.part(at, end);
        if !word.is_empty() && word.len() <= 2 && word.bytes().all(|b| b"bBuUrRfF".contains(&b)) {
            // `b"text"`, but not `[a", b"]`
            if let Some((quote, len)) = text.quote(end) {
                let first = text.get(end + len);
                let is_start = !matches!(first, b',' | b']' | b'}');
                if is_start && text.next_quote(end + len, quote).is_some() {
                    return self.string(end, quote, len, false);
                }
            }
        }
        if text.call(at).is_some() {
            let next = text.skip(end + 1);
            let is_empty = text.get(next) == b')';
            let is_dict = word == "dict" && (is_empty || text.is_member(next));
            let is_list = matches!(word, "set" | "list" | "tuple" | "frozenset");
            if is_dict || is_list || !is_empty {
                let kind = if is_dict { Kind::Object } else { Kind::Round };
                self.at = end;
                return self.open_as(kind, Kind::Round, 1, true);
            }
        }
        self.bare();
    }

    /// Writes the text between these two places as a string.
    fn contents(&mut self, start: usize, end: usize, after: usize) {
        self.out.add("\"");
        self.out.contents(self.text.part(start, end), About::default());
        self.out.add("\"");
        self.at = after;
    }

    /// `{\"a\": 1}"` is JSON in a string whose first quote is missing. Returns where the last one
    /// is. This is after its bracket.
    fn end_of_escaped(&self, at: usize) -> Option<usize> {
        let text = self.text;
        let next = text.skip(at);
        if text.get(next) != b'\\' || text.get(next + 1) != b'"' || text.is_tired() {
            return None;
        }
        let end = text.next_quote(next, Quote::Double)?;
        (self.ends(end + 1) >= Fit::Likely).then_some(end)
    }

    /// A block of code instead of a string. Returns where its contents are, and where to go on.
    fn block(&self, at: usize) -> Option<(usize, usize, usize)> {
        let text = self.text;
        if !text.is_fence(at) || text.is_tired() {
            return None;
        }
        let line = text.line_end(at);
        let end = text.find(at + 3, "```")?;
        let start = if line < end { line + 1 } else { at + 3 };
        (self.ends(end + 3) >= Fit::Likely).then_some((start, end, end + 3))
    }

    fn string(&mut self, at: usize, quote: Quote, len: usize, is_escaped: bool) {
        self.out.add("\"");
        let mut found = self.find_string(at, quote, len, is_escaped);
        let mut kind = quote;
        loop {
            let about = About { is_cut: found.is_cut, quote: kind.byte(), ..About::default() };
            self.is_cut_off |= found.is_cut;
            self.out.contents(self.text.part(found.start, found.end), about);
            self.at = found.after;
            // `"a" + "b"`
            let mut next = self.text.skip_after(self.at);
            if self.text.get(next) == b'+' {
                next = self.text.skip(next + 1);
            } else if !self.is_in_object() || !self.text.is_string(next) {
                // `"a" "b"` is one string in Python, but in a list, there is only a comma missing.
                break;
            }
            let Some((quote, len)) = self.text.quote(next) else { break };
            found = self.find_string(next, quote, len, false);
            kind = quote;
        }
        self.out.add("\"");
    }

    /// Text without quotes, a number or a word like `true`.
    fn bare(&mut self) {
        let start = self.at;
        let (end, after) = self.find_bare(start);
        let content = self.text.part(start, end).trim_end();
        // `text"`: the first quote is missing.
        let content = match content.strip_suffix(['"', '\'']) {
            Some(rest) if !rest.contains(['"', '\'']) && !rest.is_empty() => rest,
            _ => content,
        };
        self.at = after.max(start + self.text.width(start));
        let cut = || words::cut(content).filter(|_| self.text.is_end(end));
        if let Some(word) = words::known(content).or_else(cut) {
            return self.out.add(word);
        }
        if let Some(number) = words::number(content) {
            return self.out.add(&number);
        }
        self.out.add("\"");
        self.out.contents(content, About::default());
        self.out.add("\"");
    }

    /// Returns where the text ends that starts here, and where to go on.
    fn find_bare(&self, start: usize) -> (usize, usize) {
        let text = self.text;
        let is_in_object = self.is_in_object();
        if let Some(end) = text.plain(start) {
            let next = text.skip_after(end);
            let is_end = match text.comma(next) {
                0 if text.is_alone(end) => true,
                0 if is_in_object => {
                    // `[{"a": 1{"a": 2}]`
                    let is_object = self.is_in_list_of_objects() && text.is_nested(next);
                    is_object || next > end && text.name(next).is_some()
                }
                0 => next > end && (text.plain(next).is_some() || text.value(next)),
                // `1,000` is one number, but not in a list.
                len => {
                    !is_in_object
                        || !text.get(next + len).is_ascii_digit()
                        || self.goes_on(next + len, self.open.len()) != Fit::No
                }
            };
            if is_end {
                return (end, end);
            }
        }
        if let Some(end) = text.end_without_start(start).filter(|_| !is_in_object) {
            return (end, end + text.width(end));
        }
        let mut at = start;
        let mut nested = 0_usize;
        loop {
            if text.stops(at) || text.get(at) == b'\n' {
                return (at, at);
            }
            let is_after_space = at > start && text.before(at).is_some_and(char::is_whitespace);
            if is_after_space && text.comment(at, false).is_some() {
                return (at, at);
            }
            let comma = text.comma(at);
            if comma != 0 {
                let is_end = match (is_in_object, nested) {
                    (false, 0) => true,
                    (true, 0) => {
                        let next = text.skip_after(at + comma);
                        self.goes_on(next, self.open.len()) != Fit::No
                            && !text.has_words_and_member(next)
                    }
                    _ => text.name(text.skip(at + comma)).is_some_and(|name| name.is_quoted),
                };
                if is_end || text.is_tired() {
                    return (at, at);
                }
            } else if let Some((_, len)) = text.quote(at) {
                if is_in_object && is_after_space && text.name(at).is_some() {
                    // `text "b": 1`
                    return (at, at);
                }
                // `text", "b": 1`
                if at > start && self.ends(at + len) >= Fit::Likely {
                    return (at, at + len);
                }
            } else if text.opener(at).is_some() {
                nested += 1;
            } else if text.closer(at).is_some() {
                if nested == 0 && self.closes(at, self.open.len()) != Fit::No {
                    return (at, at);
                }
                nested = nested.saturating_sub(1);
            }
            at += text.width(at);
        }
    }
}
