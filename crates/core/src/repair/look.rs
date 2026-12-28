//! Looking at a text without knowing what it is a part of.

use std::cell::Cell;

use super::words;
use crate::read::check::value_end;
use crate::read::eight;

/// What can be open, and has to be closed again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Object,
    Array,
    /// What is in round brackets: a tuple of Python, or something like `ObjectId("5")`.
    Round,
}

/// What a string can start and end with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Quote {
    Double,
    Single,
    /// The ones that text programs make of the first two.
    CurlyDouble,
    CurlySingle,
    Back,
}

impl Quote {
    /// Can a string that starts with this one end with the other one?
    pub fn ends_with(self, other: Quote) -> bool {
        use Quote::*;
        match self {
            Double => other == Double,
            Single => other == Single,
            CurlyDouble => matches!(other, CurlyDouble | Double),
            CurlySingle => matches!(other, CurlySingle | Single),
            Back => matches!(other, Back | Single),
        }
    }

    /// If this is one byte and not the quote of JSON, returns which one.
    pub fn byte(self) -> Option<u8> {
        match self {
            Quote::Single => Some(b'\''),
            Quote::Back => Some(b'`'),
            _ => None,
        }
    }
}

/// The name of a member with a colon after it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Name {
    pub start: usize,
    pub end: usize,
    pub colon: usize,
    pub is_quoted: bool,
}

/// From where to where something was searched for, and it is not in between.
type Gap = Cell<(usize, usize)>;

/// For each byte of a text, all looks at what comes later can take so many steps together.
/// Broken documents usually need about four of them.
pub(super) const STEPS: usize = 32;

/// So many bytes are for free, because looks are more important for short texts. The fuzzer only
/// has short ones, but it should also see what happens without any steps left.
const FREE: usize = if cfg!(fuzzing) { 0 } else { 4096 };

/// Once there are no more steps left, no look goes further than this.
const NEAR: usize = 32;

/// How much can be done for a text.
///
/// Looking at what comes later again and again would take forever for some texts that nobody
/// writes by accident. So all looks are counted, and after too many of them, it is better to
/// guess.
pub(super) struct Effort {
    /// How many steps are left.
    left: Cell<usize>,
    /// How many there were, even without any left. Only tests count them.
    pub taken: Cell<usize>,
}

impl Effort {
    /// Without any steps left, there are still some for each byte, but never more than this.
    pub const MOST: usize = 100;

    pub fn new(all: &str) -> Self {
        Self::with_steps(all.len().saturating_add(FREE).saturating_mul(STEPS))
    }

    pub fn with_steps(count: usize) -> Self {
        Effort { left: Cell::new(count), taken: Cell::new(0) }
    }

    #[inline(always)]
    fn take(&self, steps: usize) {
        self.left.set(self.left.get().saturating_sub(steps));
        if cfg!(any(test, fuzzing)) {
            self.taken.set(self.taken.get() + steps);
        }
    }
}

/// A text. All positions can be behind its end, where there are only zeros.
pub(super) struct Text<'t> {
    pub all: &'t str,
    effort: &'t Effort,
    line: Gap,
    comment: Gap,
    closer: Gap,
    quote: Gap,
    /// Where somebody has looked for a name the last time, and what was there.
    name: Cell<(usize, Option<Name>)>,
}

impl<'t> Text<'t> {
    pub fn new(all: &'t str, effort: &'t Effort) -> Self {
        let gap = || Cell::new((0, 0));
        let name = Cell::new((usize::MAX, None));
        Text { all, effort, line: gap(), comment: gap(), closer: gap(), quote: gap(), name }
    }

    /// The same text, but it ends here.
    pub fn up_to(&self, end: usize) -> Self {
        Text::new(self.part(0, end), self.effort)
    }

    #[inline(always)]
    pub fn get(&self, at: usize) -> u8 {
        self.all.as_bytes().get(at).copied().unwrap_or(0)
    }

    /// The part between two places. There is nothing in it if they are inside of a character.
    pub fn part(&self, start: usize, end: usize) -> &'t str {
        self.all.get(start..end).unwrap_or_default()
    }

    #[inline(always)]
    pub fn has(&self, at: usize, what: &str) -> bool {
        let rest = self.all.as_bytes().get(at..);
        rest.is_some_and(|rest| rest.starts_with(what.as_bytes()))
    }

    pub fn is_end(&self, at: usize) -> bool {
        at >= self.all.len()
    }

    /// The end of the text, or of a block of code in Markdown. Whatever comes then is not JSON.
    pub fn stops(&self, at: usize) -> bool {
        self.is_end(at) || self.is_fence(at)
    }

    pub fn is_fence(&self, at: usize) -> bool {
        self.get(at) == b'`' && self.has(at, "```")
    }

    pub fn is_tired(&self) -> bool {
        self.effort.left.get() == 0
    }

    /// If something is tried out, it should not go further than this, so that there is enough
    /// left for later.
    pub fn longest_trial(&self) -> usize {
        self.effort.left.get() / (8 * STEPS)
    }

    /// Where a look has to end that starts here.
    fn reach(&self, start: usize) -> usize {
        let len = if self.is_tired() { NEAR } else { self.all.len() };
        start.saturating_add(len).min(self.all.len())
    }

    #[inline(always)]
    pub fn walked(&self, steps: usize) {
        self.effort.take(steps);
    }

    /// How many bytes the character has.
    #[inline(always)]
    pub fn width(&self, at: usize) -> usize {
        match self.get(at) {
            0..0xC0 => 1,
            0xC0..0xE0 => 2,
            0xE0..0xF0 => 3,
            0xF0.. => 4,
        }
    }

    fn char(&self, at: usize) -> Option<char> {
        self.all.get(at..)?.chars().next()
    }

    /// The character before this place.
    pub fn before(&self, at: usize) -> Option<char> {
        self.all.get(..at)?.chars().next_back()
    }

    /// How long the space is that starts here, or 0.
    #[inline(always)]
    pub fn space(&self, at: usize) -> usize {
        match self.get(at) {
            b' ' | b'\n' | b'\r' | b'\t' | 0x0B | 0x0C => 1,
            // Some models write the escapes of a string around it as well.
            b'\\' if matches!(self.get(at + 1), b'n' | b'r' | b't') => 2,
            // Markdown has a backslash before some signs.
            b'\\' if matches!(self.get(at + 1), b',' | b':' | b'[' | b']' | b'{' | b'}') => 1,
            0..0x80 => 0,
            _ => self.wide_space(at),
        }
    }

    #[cold]
    fn wide_space(&self, at: usize) -> usize {
        let is_space = |c: &char| {
            c.is_whitespace() || matches!(c, '\u{200B}' | '\u{FEFF}' | '\u{180E}' | '\u{2060}')
        };
        self.char(at).filter(is_space).map_or(0, char::len_utf8)
    }

    /// Is there nothing but space between these two places?
    pub fn is_space(&self, start: usize, end: usize) -> bool {
        self.part(start, end).trim_start().is_empty()
    }

    /// Goes over spaces and comments.
    #[inline(always)]
    pub fn skip(&self, start: usize) -> usize {
        self.skip_up_to(self.reach(start), start, false)
    }

    /// The same where no value can start, so that `#` can only be a comment.
    #[inline(always)]
    pub fn skip_after(&self, start: usize) -> usize {
        self.skip_up_to(self.reach(start), start, true)
    }

    /// The same, but this is not only a look, so it goes to the end in any case. Nobody should do
    /// this again and again for the same places.
    #[inline(always)]
    pub fn skip_all(&self, start: usize, is_after: bool) -> usize {
        self.skip_up_to(self.all.len(), start, is_after)
    }

    #[inline(always)]
    fn skip_up_to(&self, reach: usize, start: usize, is_after: bool) -> usize {
        let mut at = start;
        while at < reach {
            let len = self.space(at);
            if len != 0 {
                at += len;
                continue;
            }
            match self.comment(at, is_after) {
                Some(end) if end <= reach => at = end,
                _ => break,
            }
        }
        self.walked(at - start + 1);
        at
    }

    /// The end of the comment that starts here.
    #[inline(always)]
    pub fn comment(&self, at: usize, is_after: bool) -> Option<usize> {
        match (self.get(at), self.get(at + 1)) {
            (b'#', b' ' | b'#' | b'!') | (b'/', b'/') => Some(self.line_comment(at)),
            (b'#', _) if is_after => Some(self.line_comment(at)),
            (b'/', b'*') => {
                let end = self.search(&self.comment, at + 2, |rest| rest.find("*/"));
                Some((end + 2).min(self.all.len()))
            }
            _ => None,
        }
    }

    #[cold]
    fn line_comment(&self, at: usize) -> usize {
        match self.line_end(at) {
            // Sometimes, the whole text has lost its lines. Nobody can tell where the comment
            // ends then, but certainly before the brackets are closed.
            end if self.is_end(end) => self.next_closer(at),
            end => end,
        }
    }

    /// Where the next bracket is that could close an object or a list, whatever is before it.
    fn next_closer(&self, at: usize) -> usize {
        self.search(&self.closer, at, |rest| rest.find(['}', ']']))
    }

    pub fn line_end(&self, at: usize) -> usize {
        self.search(&self.line, at, |rest| rest.find('\n'))
    }

    /// Finds something, or the end of the text. The answer is the same for all places on the
    /// way there, so it is kept.
    fn search(&self, gap: &Gap, at: usize, find: impl Fn(&str) -> Option<usize>) -> usize {
        let (start, end) = gap.get();
        if (start..end).contains(&at) {
            return end;
        }
        let at = at.min(self.all.len());
        let len = self.all.get(at..).and_then(find);
        let end = len.map_or(self.all.len(), |len| at + len);
        self.walked(end - at);
        gap.set((at, end));
        end
    }

    pub fn find(&self, at: usize, what: &str) -> Option<usize> {
        let mut end = self.reach(at);
        while !self.all.is_char_boundary(end) {
            end -= 1;
        }
        let rest = self.all.get(at..end)?;
        let len = rest.find(what);
        self.walked(len.unwrap_or(rest.len()) + 1);
        Some(at + len?)
    }

    /// Is there an end of a line between these two places?
    #[inline(always)]
    pub fn breaks(&self, start: usize, end: usize) -> bool {
        self.walked(end.saturating_sub(start));
        let between = self.all.as_bytes().get(start..end.min(self.all.len()));
        between.is_some_and(|between| between.contains(&b'\n'))
    }

    /// How far this place is away from the start of its line, if there are only spaces.
    pub fn column(&self, at: usize) -> Option<usize> {
        let before = &self.all.as_bytes()[..at.min(self.all.len())];
        let spaces = eight::spaces_at_end(before);
        self.walked(spaces);
        let is_start = matches!(before[..before.len() - spaces].last(), None | Some(b'\n'));
        is_start.then_some(spaces)
    }

    /// The quote that is here, and how many bytes it has.
    #[inline(always)]
    pub fn quote(&self, at: usize) -> Option<(Quote, usize)> {
        match self.get(at) {
            b'"' => Some((Quote::Double, 1)),
            b'\'' => Some((Quote::Single, 1)),
            b'`' if !self.is_fence(at) => Some((Quote::Back, 1)),
            0xC2 | 0xE2 | 0xEF => self.wide_quote(at),
            _ => None,
        }
    }

    fn wide_quote(&self, at: usize) -> Option<(Quote, usize)> {
        let first = self.char(at)?;
        let quote = match first {
            '“' | '”' | '„' | '‟' | '«' | '»' | '＂' => Quote::CurlyDouble,
            '‘' | '’' | '‚' | '‛' | '＇' => Quote::CurlySingle,
            '´' => Quote::Back,
            _ => return None,
        };
        Some((quote, first.len_utf8()))
    }

    /// Finds out if one of these characters is here. The second one is the wide form that comes
    /// from Chinese and Japanese keyboards. Returns how many bytes it has, or 0.
    #[inline(always)]
    fn sign(&self, at: usize, usual: u8, wide: &str) -> usize {
        match self.get(at) {
            byte if byte == usual => 1,
            0xE3 | 0xEF if self.has(at, wide) => wide.len(),
            _ => 0,
        }
    }

    /// Something between two items. Returns how long it is, or 0.
    pub fn comma(&self, at: usize) -> usize {
        match self.get(at) {
            b',' | b';' => 1,
            0xE3 | 0xEF => {
                let is_here = ["，", "；", "、"].iter().any(|comma| self.has(at, comma));
                if is_here { 3 } else { 0 }
            }
            _ => 0,
        }
    }

    /// Something between a name and its value. Returns how long it is, or 0.
    pub fn colon(&self, at: usize) -> usize {
        match (self.get(at), self.get(at + 1)) {
            (b'=', b'>') => 2,
            (b'=', b'=') => 0,
            (b'=', _) => 1,
            _ => self.sign(at, b':', "："),
        }
    }

    #[inline(always)]
    pub fn opener(&self, at: usize) -> Option<(Kind, usize)> {
        match self.get(at) {
            b'{' => Some((Kind::Object, 1)),
            b'[' => Some((Kind::Array, 1)),
            b'(' => Some((Kind::Round, 1)),
            0xEF => self.wide_bracket(at, ["｛", "［", "（"]),
            _ => None,
        }
    }

    #[inline(always)]
    pub fn closer(&self, at: usize) -> Option<(Kind, usize)> {
        match self.get(at) {
            b'}' => Some((Kind::Object, 1)),
            b']' => Some((Kind::Array, 1)),
            b')' => Some((Kind::Round, 1)),
            0xEF => self.wide_bracket(at, ["｝", "］", "）"]),
            _ => None,
        }
    }

    #[cold]
    fn wide_bracket(&self, at: usize, signs: [&str; 3]) -> Option<(Kind, usize)> {
        let kinds = [Kind::Object, Kind::Array, Kind::Round];
        let index = signs.iter().position(|sign| self.has(at, sign))?;
        Some((kinds[index], signs[index].len()))
    }

    /// Three dots that stand for something that was left out. Returns how long they are, or 0.
    pub fn dots(&self, at: usize) -> usize {
        let is_here = match self.get(at) {
            b'.' => self.has(at, "..."),
            0xE2 => self.has(at, "…"),
            _ => false,
        };
        if is_here { 3 } else { 0 }
    }

    /// The end of the word that starts here. It can be a name without quotes.
    pub fn word(&self, start: usize) -> usize {
        let mut at = start;
        loop {
            match self.get(at) {
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_' | b'$' | b'-' | b'@' => at += 1,
                b'.' if self.dots(at) == 0 => at += 1,
                0..0x80 => break,
                _ => {
                    let is_other = self.space(at) != 0
                        || self.quote(at).is_some()
                        || self.comma(at) + self.colon(at) + self.dots(at) != 0
                        || self.closer(at).or(self.opener(at)).is_some();
                    if is_other {
                        break;
                    }
                    at += self.width(at);
                }
            }
        }
        self.walked(at - start + 1);
        at
    }

    /// The next quote that could be the end of a string whose contents start here.
    pub fn next_quote(&self, start: usize, quote: Quote) -> Option<usize> {
        let end = self.reach(start);
        let near = &self.all.as_bytes()[..end];
        let mut at = start;
        let is_here = |at| self.quote(at).is_some_and(|(found, _)| quote.ends_with(found));
        while at < end {
            if quote == Quote::Double {
                let marks = |bytes| eight::equal(bytes, b'"') | eight::equal(bytes, b'\\');
                at = eight::find(near, at, marks);
            }
            if self.get(at) == b'\\' {
                at += 1;
            } else if is_here(at) {
                break;
            }
            at += self.width(at);
        }
        self.walked(at - start + 1);
        (at < end).then_some(at)
    }

    /// The name that is here, if there is a colon after it.
    #[inline(always)]
    pub fn name(&self, at: usize) -> Option<Name> {
        // Whoever finds out where a value ends looks at the next name already.
        let (last, name) = self.name.get();
        if last == at {
            return name;
        }
        let name = self.find_name(at);
        self.name.set((at, name));
        name
    }

    fn find_name(&self, at: usize) -> Option<Name> {
        let (start, end, after, is_quoted) = match self.quote(at) {
            Some((quote, len)) => {
                let is_same = |at| self.quote(at).is_some_and(|(other, _)| other == quote);
                // Sometimes, all quotes are there twice.
                let is_double = is_same(at + len) && self.word(at + 2 * len) > at + 2 * len;
                let start = if is_double { at + 2 * len } else { at + len };
                let end = self.next_quote(start, quote)?;
                if self.breaks(start, end) {
                    return None;
                }
                let after = end + self.width(end);
                (start, end, if is_double && is_same(after) { after + len } else { after }, true)
            }
            None => {
                let end = self.word(at);
                if end == at {
                    return None;
                }
                // `key": 1`
                let after = self.quote(end).map_or(end, |(_, len)| end + len);
                (at, end, after, after != end)
            }
        };
        let colon = self.skip_after(after);
        let is_name = self.colon(colon) != 0 && !self.has(colon, "://");
        is_name.then_some(Name { start, end, colon, is_quoted })
    }

    /// The end of a number or of a word like `true`.
    pub fn plain(&self, at: usize) -> Option<usize> {
        let sign = usize::from(self.get(at) == b'+');
        let mut end = self.word(at + sign);
        let is_exponent = self.get(end) == b'+' && matches!(self.get(end - 1), b'e' | b'E');
        if is_exponent && !self.get(at + sign).is_ascii_alphabetic() {
            end = self.word(end + 1);
        }
        words::is_plain(self.part(at, end)).then_some(end)
    }

    /// Is there nothing more after this value but what separates it from the next one?
    pub fn is_alone(&self, end: usize) -> bool {
        let next = self.skip_after(end);
        self.stops(next)
            || self.comma(next) != 0
            || self.closer(next).is_some()
            || self.breaks(end, next)
    }

    /// Is this certainly the start of a value?
    pub fn value(&self, at: usize) -> bool {
        self.quote(at).is_some()
            || matches!(self.opener(at), Some((Kind::Object | Kind::Array, _)))
            || self.plain(at).is_some_and(|end| self.is_alone(end))
            || self.call(at).is_some()
    }

    /// Is there a string here that has nothing after it but what separates it from the next one?
    pub fn is_string(&self, at: usize) -> bool {
        let Some((quote, len)) = self.quote(at) else { return false };
        self.next_quote(at + len, quote).is_some_and(|end| self.is_alone(end + self.width(end)))
    }

    /// Something like `ObjectId("5")`, `Point(x=1, y=2)` or `set()`. Returns where its bracket is.
    pub fn call(&self, at: usize) -> Option<usize> {
        if !self.get(at).is_ascii_alphabetic() {
            return None;
        }
        let end = self.word(at);
        (self.get(end) == b'(' && self.holds_values(end + 1)).then_some(end)
    }

    /// Are there values in the round brackets that are open here, or are they a part of a text?
    pub fn holds_values(&self, at: usize) -> bool {
        let next = self.skip(at);
        self.quote(next).is_some()
            || self.opener(next).is_some()
            || self.closer(next).is_some()
            || self.plain(next).is_some_and(|end| self.is_alone(end))
            || self.is_member(next)
    }

    /// Is there the name of a member here, and not a text with a colon in it?
    pub fn is_member(&self, at: usize) -> bool {
        let Some(name) = self.name(at) else { return false };
        if name.is_quoted {
            return true;
        }
        let first = self.get(at);
        let next = name.colon + self.colon(name.colon);
        let is_word = first.is_ascii_alphabetic() || matches!(first, b'_' | b'$') || first >= 0x80;
        let is_apart = self.space(next) != 0 || self.is_end(next) || self.quote(next).is_some();
        is_word && (is_apart || self.opener(next).is_some() || self.plain(next).is_some())
    }

    /// Is there the name of a member here, and a value right after it, but no colon?
    pub fn is_name_without_colon(&self, at: usize) -> bool {
        let Some((quote, len)) = self.quote(at) else { return false };
        let Some(end) = self.next_quote(at + len, quote) else { return false };
        let end = end + self.width(end);
        let next = self.skip(end);
        self.opener(next).is_some()
            || self.plain(next).is_some()
            || next > end && self.is_string(next)
    }

    /// Goes over some words that are in the same line. There must be one at least.
    fn after_words(&self, start: usize) -> Option<usize> {
        let mut at = start;
        let reach = self.reach(start);
        loop {
            let end = self.word(at);
            if end > reach {
                return None;
            }
            if end == at {
                return (at > start).then_some(at);
            }
            let next = self.skip(end);
            if self.breaks(end, next) {
                return None;
            }
            at = next;
        }
    }

    /// Are there some words here, and then a colon?
    pub fn has_words_and_colon(&self, at: usize) -> bool {
        let is_colon = |at| self.colon(at) != 0 && !self.has(at, "://");
        self.after_words(at).is_some_and(is_colon)
    }

    /// Are there some words here that belong to nothing, and then the next member?
    pub fn has_words_and_member(&self, at: usize) -> bool {
        let is_name = |at| self.quote(at).is_some() && self.name(at).is_some();
        self.after_words(at).is_some_and(is_name)
    }

    /// `name: Ann, "age": 5`: the first value can be any text, but there is another member after
    /// it. Returns the name of that one. This starts after the bracket of an object.
    pub fn second_name(&self, start: usize) -> Option<Name> {
        let is_clear = self.is_member(start);
        let is_curly = |found| matches!(found, Some((Kind::Object, _)));
        let (reach, line) = (self.reach(start), self.line_end(start));
        let mut at = start;
        let name = loop {
            if at >= reach || self.is_fence(at) || is_curly(self.opener(at).or(self.closer(at))) {
                break None;
            }
            let comma = self.comma(at);
            if comma == 0 && at != line {
                at += self.width(at);
                continue;
            }
            let next = self.skip_after(at + comma);
            let is_name = |name: &Name| name.is_quoted || is_clear && self.is_member(next);
            let name = self.name(next).filter(is_name);
            if name.is_some() || next > line {
                break name;
            }
            // There were only spaces and comments in between.
            at = next;
        };
        self.walked(at - start);
        name
    }

    /// Does this quote stand before a word? Then it does not end anything.
    pub fn opens(&self, at: usize) -> bool {
        let next = at + self.width(at);
        let has_word = match self.get(next) {
            b',' | b'.' | b';' | b':' | b'!' | b'?' | b')' | b']' | b'}' => false,
            _ => !self.is_end(next) && self.space(next) == 0,
        };
        has_word
            && self.before(at).is_none_or(|c| match c {
                // `"a","b"`, but not `"like this," or that`
                ',' | ';' => self.word(next) > next,
                _ => !c.is_alphanumeric() && !".!?)]}%'".contains(c),
            })
    }

    /// Is there JSON inside of this bracket, even if it is somewhere in another text?
    pub fn is_nested(&self, at: usize) -> bool {
        self.nested_quote(at).is_some()
    }

    /// The first quote in the JSON that is inside of this bracket, if it is JSON, and its place.
    pub fn nested_quote(&self, mut at: usize) -> Option<(Quote, usize)> {
        for _ in 0..4 {
            let (kind, len) = self.opener(at)?;
            let next = self.skip(at + len);
            if let Some((quote, _)) = self.quote(next) {
                let is_json = match kind {
                    Kind::Object => self.name(next).is_some(),
                    Kind::Array => self.opens(next),
                    Kind::Round => false,
                };
                return is_json.then_some((quote, next));
            }
            if kind == Kind::Object {
                // `{a": 1}`
                let name = self.name(next).filter(|name| name.is_quoted);
                return name.map(|name| (Quote::Double, name.end));
            }
            at = next;
        }
        None
    }

    /// `text"`: the first quote of this string is missing. Returns where the last one is.
    pub fn end_without_start(&self, start: usize) -> Option<usize> {
        let is_word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        if !is_word(self.char(start)) {
            return None;
        }
        let end = self.search(&self.quote, start, |_| {
            let mut at = start;
            while !self.is_end(at) {
                match self.get(at) {
                    b'\\' => at += 1,
                    b'\n' | b'[' | b'{' => return Some(at - start),
                    // `don't`
                    b'\'' if is_word(self.before(at)) && is_word(self.char(at + 1)) => {}
                    _ if self.quote(at).is_some() => return Some(at - start),
                    _ => {}
                }
                at += self.width(at);
            }
            None
        });
        let is_end = self.quote(end).is_some() && !self.opens(end);
        (is_end && self.is_alone(end + self.width(end))).then_some(end)
    }

    /// Is there a closing bracket before this place, and only space in between?
    pub fn is_after_closer(&self, at: usize) -> bool {
        self.part(0, at).trim_end().ends_with(['}', ']', ')'])
    }

    /// Are there no more brackets that close something?
    pub fn is_last_closer(&self, at: usize) -> bool {
        self.is_end(self.next_closer(at))
    }

    /// Where the bracket that is open here is closed, if this is in the same line.
    pub fn end_in_line(&self, start: usize) -> Option<usize> {
        self.end_of(start, true)
    }

    /// The same for any line, or only for this one.
    pub fn end_of(&self, start: usize, is_in_line: bool) -> Option<usize> {
        if let Some(end) = self.end_of_valid(start) {
            return Some(end).filter(|&end| !is_in_line || !self.breaks(start, end));
        }
        if !self.is_tired()
            && let Ok(end) = self.closer_of(start, is_in_line, true)
        {
            return end;
        }
        // If a quote is missing somewhere, it is better not to look at them at all.
        self.closer_of(start, is_in_line, false).ok().flatten()
    }

    /// Where the list or object ends that starts here, if nothing is wrong with it.
    pub fn end_of_valid(&self, start: usize) -> Option<usize> {
        if !matches!(self.get(start), b'{' | b'[') || self.is_tired() {
            return None;
        }
        let end = value_end(self.all.as_bytes(), start);
        self.walked(end.unwrap_or_else(|end| end) - start);
        Some(start + self.part(start, end.ok()?).trim_ascii_end().len())
    }

    /// Is there a string at this place, if a list or an object starts at the other one?
    pub fn is_in_string(&self, start: usize, inside: usize) -> bool {
        let mut at = start;
        while at < inside {
            self.walked(1);
            // The one in `don't` is none.
            let quote =
                self.quote(at).filter(|_| !self.before(at).is_some_and(char::is_alphanumeric));
            let end = quote.map(|(quote, len)| self.next_quote(at + len, quote));
            at = match end {
                Some(Some(end)) if end < inside => end,
                Some(_) => return true,
                None => at,
            };
            at += self.width(at);
        }
        false
    }

    /// Can this quote be the first one of a string? There has to be a bracket, a comma or a colon
    /// before it.
    fn can_be_first(&self, start: usize, at: usize) -> bool {
        self.part(start, at).trim_end().ends_with(['{', '[', ',', ':'])
    }

    /// Finds the bracket for the one that is here. There is none if the text ends before it, and it
    /// is an error if this is not clear. Those in strings only count if nobody looks at the quotes.
    fn closer_of(
        &self,
        start: usize,
        is_in_line: bool,
        has_strings: bool,
    ) -> Result<Option<usize>, ()> {
        let reach = self.reach(start);
        let mut open = 0_usize;
        let mut at = start;
        while at < reach {
            let width = self.width(at);
            if has_strings && self.get(at) == b'"' {
                match self.next_quote(at + 1, Quote::Double) {
                    Some(end) if !is_in_line || !self.breaks(at, end) => at = end,
                    // The text can end in the middle of a string.
                    None if !self.is_tired() && self.can_be_first(start, at) => return Ok(None),
                    _ => break,
                }
            } else if self.opener(at).is_some() {
                open += 1;
            } else if self.closer(at).is_some() {
                open = open.saturating_sub(1);
                if open == 0 {
                    self.walked(at - start);
                    return Ok(Some(at + width));
                }
            } else if is_in_line && self.get(at) == b'\n' {
                break;
            }
            at += width;
        }
        self.walked(at - start);
        if at >= self.all.len() { Ok(None) } else { Err(()) }
    }

    /// The word after the three signs that start a block of code, and where its contents are.
    pub fn fence(&self, at: usize) -> (&'t str, usize) {
        let rest = self.part(at, self.all.len()).trim_start_matches('`');
        let start = self.all.len() - rest.len();
        let is_name = |c: char| c.is_ascii_alphanumeric() || "+-_.".contains(c);
        let len = rest.find(|c| !is_name(c)).unwrap_or(rest.len());
        self.walked(start + len - at);
        (&rest[..len], self.skip_all(start + len, false))
    }

    /// Where the block of code ends whose contents start here.
    pub fn end_of_block(&self, inside: usize) -> usize {
        let mut nested = 0;
        let mut at = inside;
        while let Some(fence) = self.find(at, "```").filter(|_| !self.is_tired()) {
            let (name, _) = self.fence(fence);
            at = fence + 3;
            while self.get(at) == b'`' {
                at += 1;
            }
            if self.column(fence).is_none() {
                continue;
            }
            if !name.is_empty() {
                // This is another block, in a string.
                nested += 1;
            } else if nested == 0 {
                return fence;
            } else {
                nested -= 1;
            }
        }
        self.all.len()
    }
}
