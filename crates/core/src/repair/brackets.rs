//! Brackets that are missing, too many, or of the wrong kind.

use super::build::Repair;
use super::look::Kind;
use super::out::Out;
use crate::read::open::DEEPEST;

/// A bracket that is open.
#[derive(Clone, Copy)]
pub(super) struct Open {
    /// What it is in the new text. A set of Python looks like an object, but is a list.
    pub kind: Kind,
    /// What closes it.
    pub bracket: Kind,
    /// Where its bracket is in the new text.
    pub start: usize,
    /// How many items or members it has until now.
    pub count: usize,
    /// Is there a comma after the last one?
    pub has_comma: bool,
    /// Where the name of the first member is.
    pub first: (usize, usize),
    /// How far the first one is away from the start of its line.
    pub column: Option<usize>,
    /// These are the round brackets after the name of a function.
    is_call: bool,
    /// Its bracket is there twice.
    pub is_double: bool,
    /// The names of its members have no quotes.
    pub is_bare: bool,
    /// How many items its first list has.
    pub width: Option<usize>,
    /// Where the items after its last list start in the new text, and how many there are.
    pub row: Option<(usize, usize)>,
}

/// A trial does not look at more than this.
const LONGEST_TRIAL: usize = 1 << 14;

/// If there is no time to look at all brackets that are open, then so many are enough.
const LAST: usize = 16;

/// The size of what is copied for each of them, in steps.
const STEPS: usize = 8;

impl Repair<'_, '_> {
    pub fn open(&mut self, kind: Kind, len: usize) {
        self.open_as(kind, kind, len, false);
    }

    /// Opens something of this kind that is closed by such a bracket.
    pub fn open_as(&mut self, kind: Kind, bracket: Kind, len: usize, is_call: bool) {
        let start = self.out.len();
        self.out.add(if kind == Kind::Object { "{" } else { "[" });
        self.at += len;
        if self.open.try_reserve(1).is_err() {
            self.out.is_full = true;
            return;
        }
        self.open.push(Open {
            kind,
            bracket,
            start,
            count: 0,
            has_comma: false,
            first: (0, 0),
            column: None,
            is_call,
            is_double: false,
            is_bare: false,
            width: None,
            row: None,
        });
        self.is_too_deep |= self.open.len() > DEEPEST;
    }

    /// Closes the last bracket. If the one that closes it is in the text, then it is here.
    pub fn close(&mut self, at: Option<usize>) {
        let Some(open) = self.open.pop() else { return };
        match at {
            Some(at) => self.lead(at),
            None => self.faults += 1,
        }
        // `(5)` is 5, but `(5,)` is a list.
        let is_only_one = open.kind == Kind::Round && open.count == 1;
        if open.kind == Kind::Object {
            self.out.add("}");
        } else if is_only_one && (open.is_call || !open.has_comma) {
            self.out.set(open.start, b' ');
        } else {
            self.out.add("]");
        }
        if let Some(list) = self.open.last_mut().filter(|_| open.kind == Kind::Array) {
            list.width.get_or_insert(open.count);
        }
        self.closed = Some((open, self.out.len()));
    }

    /// Closes everything that is inside of the one with this number, which stays open.
    pub fn close_down_to(&mut self, count: usize) {
        while self.open.len() > count {
            self.close(None);
        }
    }

    /// The last one of the first ones that are open that is closed by a bracket like this.
    pub fn partner(&self, kind: Kind, count: usize) -> Option<usize> {
        let first = if self.text.is_tired() { count.saturating_sub(LAST) } else { 0 };
        let open = &self.open[first..count];
        let index = open.iter().rposition(|open| open.bracket == kind);
        self.text.walked(open.len() - index.unwrap_or(0));
        Some(first + index?)
    }

    /// There is a closing bracket here.
    pub fn closer(&mut self, kind: Kind, len: usize) {
        let last = self.open.len().checked_sub(1);
        let own = self.partner(kind, self.open.len());
        let partner = self.text.column(self.at).and_then(|column| self.partner_at(column));
        if partner.is_some() && partner != own {
            self.is_guide_useful = true;
            if self.is_guided {
                return self.close_with(partner, kind, len);
            }
        }
        let choice = if own == last { own } else { self.choose(kind, len, own, partner) };
        self.close_with(choice, kind, len);
    }

    /// In most documents, a bracket at the start of a line is as far to the right as the line that
    /// has the other bracket.
    fn partner_at(&self, column: usize) -> Option<usize> {
        let is_partner = |index: &usize| match index {
            0 => self.open[0].column.is_some_and(|first| column < first),
            _ => self.open[index - 1].column == Some(column),
        };
        (0..self.open.len()).rev().take(8).find(is_partner)
    }

    /// The bracket that is here closes the one with this number, or nothing at all.
    fn close_with(&mut self, index: Option<usize>, kind: Kind, len: usize) {
        let at = self.at;
        self.at += len;
        let Some((index, &open)) = index.and_then(|index| Some((index, self.open.get(index)?)))
        else {
            self.faults += 1;
            return;
        };
        self.close_down_to(index + 1);
        self.faults += usize::from(open.bracket != kind);
        self.close(Some(at));
        if open.is_double {
            match self.text.closer(self.text.skip_after(self.at)) {
                Some((Kind::Object, len)) => self.at = self.text.skip_after(self.at) + len,
                _ => self.faults += 1,
            }
        }
    }

    /// Finds out which bracket should be closed by one that does not go with the last one.
    ///
    /// The brackets in between could be missing, it could be of the wrong kind, or it could be one
    /// too many. What it is shows only later, so this tries it out: the best one has the fewest
    /// other mistakes after it.
    fn choose(
        &self,
        kind: Kind,
        len: usize,
        own: Option<usize>,
        partner: Option<usize>,
    ) -> Option<usize> {
        let last = self.open.len().checked_sub(1);
        let choices = [own, partner, last].into_iter().filter(Option::is_some).chain([None]);
        if self.out.is_trial() || self.text.is_tired() {
            return choices.into_iter().find(|&choice| self.fits(choice, len)).unwrap_or(own);
        }
        let end = self.at + self.text.longest_trial().min(LONGEST_TRIAL);
        let mut best = own;
        let mut least = usize::MAX;
        for choice in choices {
            let faults = self.trial(choice, kind, len, end, least);
            if faults < least {
                (best, least) = (choice, faults);
            }
        }
        best
    }

    /// How many mistakes would there be up to this place? It does not matter how many exactly if
    /// there are too many.
    fn trial(
        &self,
        choice: Option<usize>,
        kind: Kind,
        len: usize,
        end: usize,
        too_many: usize,
    ) -> usize {
        let mut open = Vec::new();
        if open.try_reserve(self.open.len() + 8).is_err() {
            return too_many;
        }
        open.extend_from_slice(&self.open);
        let mut other = Repair {
            out: Out::trial(self.out.len()),
            open,
            faults: 0,
            is_guide_useful: false,
            is_too_deep: false,
            ..*self
        };
        other.close_with(choice, kind, len);
        other.run(end, too_many);
        self.text.walked(self.open.len() * STEPS);
        if other.is_too_deep { too_many } else { other.faults }
    }

    /// Does what comes after this bracket go together with what would be open then?
    fn fits(&self, choice: Option<usize>, len: usize) -> bool {
        let text = self.text;
        let next = text.skip_after(self.at + len);
        let next = text.skip_after(next + text.comma(next));
        // If it closes one, then all before it stay open.
        let count = choice.unwrap_or(self.open.len());
        let Some(open) = count.checked_sub(1).map(|last| &self.open[last]) else {
            return text.stops(next);
        };
        match text.closer(next) {
            Some((kind, _)) => open.bracket == kind,
            None => (open.kind == Kind::Object) == text.name(next).is_some(),
        }
    }

    /// A bracket was closed too early, so this opens it again.
    pub fn reopen(&mut self) {
        let Some((open, _)) = self.closed.take() else { return };
        self.faults += 1;
        self.out.remove_last();
        self.open.push(open);
    }

    /// `[[1, 2], 3, 4], [5, 6]]`: the first bracket of the second line of a table is missing.
    pub fn close_row(&mut self) {
        let Some(list) = self.open.last_mut() else { return };
        if let Some((start, _)) = list.row.take().filter(|(_, count)| list.width == Some(*count)) {
            self.out.insert(start, b'[');
            self.out.add("]");
        }
    }

    /// What was closed last, if there is nothing after it yet.
    pub fn just_closed(&self) -> Option<&Open> {
        let (open, end) = self.closed.as_ref()?;
        // There is no bracket at the end of these.
        let has_bracket = open.kind != Kind::Round;
        (*end == self.out.len() && has_bracket).then_some(open)
    }

    /// Finds out if the document goes on, even though all brackets are closed:
    /// `{"a": 1}, "b": 2}`.
    pub fn goes_on_after_end(&mut self) -> bool {
        let text = self.text;
        let Some(closed) = self.just_closed() else { return false };
        let mut at = self.at;
        let mut has_comma = false;
        loop {
            at = text.skip_all(at, true);
            match (text.comma(at), text.closer(at)) {
                (0, Some((Kind::Object | Kind::Array, len))) => at += len,
                (0, _) => break,
                (len, _) => {
                    at += len;
                    has_comma = true;
                }
            }
        }
        let has_more = has_comma || !text.is_last_closer(at);
        let is_next = match closed.kind {
            Kind::Object => {
                let is_name = text.name(at).is_some_and(|name| name.is_quoted);
                has_more && (is_name || has_comma && text.is_name_without_colon(at))
            }
            _ => has_comma && text.value(at) && text.opener(at).is_none(),
        };
        if is_next {
            self.at = at;
            self.reopen();
        }
        is_next
    }

    /// Brackets and commas right after the end say that something is wrong.
    pub fn count_what_is_left(&mut self) {
        let mut at = self.at;
        for _ in 0..4 {
            at = self.text.skip_after(at);
            let len = self.text.closer(at).map_or(self.text.comma(at), |(_, len)| len);
            if len == 0 {
                break;
            }
            self.faults += 1;
            at += len;
        }
    }
}
