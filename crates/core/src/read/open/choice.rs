//! Objects that can be one of several things.

use std::ops::Range;

use super::{Failure, Open};
use crate::read::open::ahead::LookAhead;
use crate::read::open::maker::{Ahead, Maker};
use crate::simd::Simd;

/// An object that can be one of several things, while it is read as one of them.
pub(super) struct Choice<M: Maker> {
    pub(super) start: usize,
    pub(super) want: M::Want,
    /// What it is read as now.
    pub(super) now: M::Want,
    /// How many values there were before it.
    pub(super) count: usize,
    /// What was wrong when it was read for the first time, and where the reader was then.
    pub(super) first: Option<(Failure<M::Error>, usize)>,
}

impl<S: Simd, M: Maker> Open<'_, '_, S, M> {
    /// A list or an object starts at `pos`. Asks what is wanted of it.
    #[inline(always)]
    pub(super) fn opens(&mut self, pos: usize, want: M::Want, is_object: bool) -> Option<M::Want> {
        match self.maker.opens(want, is_object) {
            Ok(want) => Some(want),
            Err(error) => {
                self.reader.go_to(pos);
                self.fail(Failure::Maker(error))
            }
        }
    }

    /// Reads an object that the maker has to look at first: it can be one of several things, or
    /// somebody else makes it of its text.
    #[inline(never)]
    pub(super) fn open_object(&mut self, pos: usize, spot: u32, want: M::Want) -> Option<M::Value> {
        let depth = self.depth;
        let mut choice = self.first_choice(pos, want)?;
        loop {
            let value = if self.maker.needs_text(choice.now, true) {
                self.of_others(pos, spot, choice.now, true)
            } else {
                self.reader.go_to(pos + 1);
                self.object(spot, choice.now)
            };
            if let Some(value) = value
                && self.is_confirmed(&choice)
            {
                return Some(value);
            }
            self.other_choice(&mut choice)?;
            self.depth = depth;
        }
    }

    /// Finds out what the object at `start` is.
    #[inline(always)]
    pub(super) fn first_choice(&mut self, start: usize, want: M::Want) -> Option<Choice<M>> {
        let now = match self.maker.known(start, want) {
            Some(now) => now,
            None => ok!(self, self.choose(start, want, None)),
        };
        Some(Choice { start, want, now, count: self.values.len(), first: None })
    }

    /// An object is over. Does it stay what it was read as?
    #[inline(always)]
    pub(super) fn is_confirmed(&mut self, choice: &Choice<M>) -> bool {
        !self.maker.has_news() || self.confirm(choice).is_some()
    }

    #[cold]
    #[inline(never)]
    fn confirm(&mut self, choice: &Choice<M>) -> Option<()> {
        let &Choice { start, want, now, .. } = choice;
        let confirm = |maker: &mut M, ahead: &mut dyn Ahead| maker.confirm(start, want, now, ahead);
        match self.look_at(start, confirm) {
            Ok(()) => Some(()),
            Err(error) => self.fail(Failure::Maker(error)),
        }
    }

    /// An object is not what it was read as. If it can be something else, everything is as it was
    /// before it.
    #[cold]
    #[inline(never)]
    pub(super) fn other_choice(&mut self, choice: &mut Choice<M>) -> Option<()> {
        match &self.failure {
            Failure::Maker(error) if self.maker.is_unfit(error) => {}
            // This would be the same for all of them.
            _ => return None,
        }
        let place = self.reader.position();
        let mut last = Some((std::mem::replace(&mut self.failure, Failure::None), place));
        let has_time = self.maker.is_sure(choice.start, choice.want)
            || {
                // This counts once, however many things it can be, because their number does not come
                // from the document. But what is inside of many others can be read again for each of
                // them.
                let count =
                    if choice.first.is_none() { place.saturating_sub(choice.start) } else { 0 };
                let is_vague = |last: &Option<(Failure<M::Error>, usize)>| matches!(last, Some((Failure::Maker(error), _)) if self.maker.is_vague(error));
                if choice.first.is_none() || is_vague(&choice.first) && !is_vague(&last) {
                    choice.first = last.take();
                }
                self.looks.has_time(self.reader.text(), count)
            };
        let next = self.choose(choice.start, choice.want, Some(choice.now)).ok();
        if let Some(now) = next.filter(|_| has_time) {
            choice.now = now;
            self.values.truncate(choice.count);
            return Some(());
        }
        // Nothing is left, or there is no time for it. What was tried first came closest.
        let (mut failure, place) = choice.first.take().or(last)?;
        if next.is_some()
            && let Failure::Maker(error) = failure
        {
            failure = Failure::Maker(self.maker.gives_up(error));
        }
        self.reader.go_to(place);
        self.fail(failure)
    }

    /// Somebody else makes the list or object at `pos` of its text. So this only goes over it.
    #[inline(never)]
    pub(super) fn of_others(
        &mut self,
        pos: usize,
        spot: u32,
        want: M::Want,
        is_object: bool,
    ) -> Option<M::Value> {
        self.reader.go_to(pos + 1);
        if is_object {
            self.object(spot, want)?
        } else {
            self.list(spot, want)?
        };
        let place = pos..self.reader.position();
        Some(ok!(self, self.of_text(place, want, is_object)))
    }

    #[inline(never)]
    pub(super) fn of_text(
        &mut self,
        place: Range<usize>,
        want: M::Want,
        is_object: bool,
    ) -> Result<M::Value, M::Error> {
        self.look_at(place.start, |maker, ahead| {
            maker.of_text(place.clone(), want, is_object, ahead)
        })
    }

    /// Lets the maker look at the object at `pos`.
    #[inline(never)]
    fn choose(
        &mut self,
        pos: usize,
        want: M::Want,
        failed: Option<M::Want>,
    ) -> Result<M::Want, M::Error> {
        self.reader.go_to(pos);
        self.look_at(pos, |maker, ahead| maker.choose(pos, want, failed, ahead))
    }

    /// The same for a member of this object, if it depends on the others what is wanted of it.
    #[cold]
    #[inline(never)]
    pub(super) fn decide(
        &mut self,
        pos: usize,
        object: M::Want,
        member: M::Want,
    ) -> Option<M::Want> {
        let decide =
            |maker: &mut M, ahead: &mut dyn Ahead| maker.decide(pos, object, member, ahead);
        Some(ok!(self, self.look_at(pos, decide)))
    }

    #[inline(always)]
    fn look_at<T>(&mut self, pos: usize, ask: impl FnOnce(&mut M, &mut dyn Ahead) -> T) -> T {
        let place = self.reader.position();
        self.reader.simd().vectorize(
            #[inline(always)]
            || {
                let mut ahead = LookAhead {
                    reader: &mut self.reader,
                    looks: &mut self.looks,
                    scratch: &mut self.memory.scratch,
                    start: pos,
                    at: pos + 1,
                };
                let answer = ask(self.maker, &mut ahead);
                self.reader.go_to(place);
                answer
            },
        )
    }
}
