//! Going through an object that looks like the ones before.

use fearless_simd::prelude::*;
use fearless_simd::u8x32;

use super::{Failure, Look, Open};
use crate::error::ErrorKind;
use crate::read::layout::CHUNK;
use crate::read::open::maker::Maker;
use crate::read::open::memory::{Known, Owner};
use crate::simd::{Simd, bits};

/// Which values of an object are there after going through it.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Read {
    /// Only those that do not always stay the same.
    Changes,
    /// Some of the others as well, because the object started like one with another shape.
    More,
    /// The same, because one of them did not stay the same.
    Missed,
}

/// What to do if a text is another one than expected.
enum Way<V> {
    /// Go on with this step of the same shape.
    Plain(u32),
    /// Go on with this step of another shape.
    Other(u32),
    /// The object has been read in another way.
    Done(Option<V>),
}

impl<S: Simd, M: Maker> Open<'_, '_, S, M> {
    /// Goes through an object of a known shape.
    #[inline(always)]
    pub(super) fn walk(&mut self, spot: u32, want: M::Want) -> Option<M::Value> {
        let simd = self.reader.simd();
        let (start, base) = (self.reader.position(), self.values.len());
        // Where the text of the next step belongs.
        let mut pos = start;
        let mut at = self.memory.spots[spot as usize].step;
        let mut read = Read::Changes;
        loop {
            let look = 'same: {
                let Some(step) = self.memory.steps.get(at as usize) else {
                    return self.other_object(spot, start, base, None, want);
                };
                let mut here = pos;
                let more = &self.memory.more;
                if step.chunks != 0
                    && !self.reader.same_chunks(&mut here, more, step.more, step.chunks)
                {
                    break 'same None;
                }
                let Some(window) = self.reader.window(here) else {
                    break 'same None;
                };
                let text = u8x32::from_slice(simd, &window[..CHUNK]);
                let same = text.simd_eq(u8x32::load_array_ref(simd, &step.text));
                if bits(same) | step.spare != u32::MAX {
                    break 'same None;
                }
                let len = step.len as usize % 64;
                here += len;
                if step.ends {
                    self.reader.go_to(here);
                    return self.finish(step.next, spot, start, base, read, want);
                }
                let look = Look::new(simd, window, len);
                // The value itself has to come next, not more space.
                (look.first > b' ').then_some((look, here, *step))
            };
            let Some((look, here, step)) = look else {
                match self.differ(spot, start, base, at, pos, want) {
                    Way::Plain(step) => (at, read) = (step, Read::Missed),
                    Way::Other(step) => (at, read) = (step, Read::More),
                    Way::Done(value) => return value,
                }
                continue;
            };
            let mut luck = step.luck;
            let value = self.value(look, here, step.spot, &mut luck, step.want)?;
            if luck != step.luck {
                self.memory.steps[at as usize].luck = luck;
            }
            if self.maker.uses(step.want) {
                self.add(step.slot as u32, value)?;
            }
            pos = self.reader.position();
            at = step.next;
        }
    }

    /// Makes an object whose members have all been read.
    #[inline(always)]
    pub(super) fn finish(
        &mut self,
        shape: u32,
        spot: u32,
        start: usize,
        base: usize,
        read: Read,
        want: M::Want,
    ) -> Option<M::Value> {
        let known = &mut self.memory.shapes[shape as usize];
        known.uses += 1;
        if M::AT_ONCE
            && read == Read::Changes
            && let Some(model) = &known.model
        {
            let values = self.values.get(base..).unwrap_or_default();
            let value = ok!(self, self.maker.at_once(model, values, want));
            self.values.truncate(base);
            return Some(value);
        }
        let mut object = ok!(
            self,
            match &known.model {
                Some(model) => self.maker.copy(model),
                None => self.maker.object(want),
            }
        );
        for (slot, value) in self.values.drain(base..) {
            let Known { name, want, .. } = &known.names[slot as usize];
            if let Err(error) = self.maker.replace(&mut object, name, value, *want) {
                self.failure = Failure::Maker(error);
                return None;
            }
        }
        if read == Read::Missed || known.looks > 0 {
            self.review(shape, spot, start, &object, want);
        }
        Some(ok!(self, self.maker.finish(object, want)))
    }

    /// The text at `pos` is another one than that of step `at`.
    #[inline(never)]
    fn differ(
        &mut self,
        spot: u32,
        start: usize,
        base: usize,
        at: u32,
        pos: usize,
        want: M::Want,
    ) -> Way<M::Value> {
        let Owner { plain, shape } = self.memory.owners[at as usize];
        let slot = self.memory.steps[at as usize].slot;
        if plain != at {
            // Some value is not the same as always. Take the members one by one.
            return Way::Plain(plain);
        }
        // Another member comes here. Is there a shape with this one after the same others?
        let known = &self.memory.shapes[shape as usize];
        let is_like_it = |&other: &u32| {
            let another = &self.memory.shapes[other as usize];
            other != shape
                && another.nodes.get(slot as usize) == Some(&known.nodes[slot as usize])
                && self.is_next(another.plain + slot as u32, pos)
        };
        let other = self.memory.shapes_at(spot).find(is_like_it);
        if let Some(other) = other {
            let next = self.memory.shapes[other as usize].plain + slot as u32;
            self.memory.prefer(spot, other);
            return match self.fill(shape, slot as u32, Some(other), base) {
                Some(()) => Way::Other(next),
                None => Way::Done(None),
            };
        }
        Way::Done(self.other_object(spot, start, base, Some((shape, slot as u32, pos)), want))
    }

    /// Is this the text of step `at`?
    fn is_next(&self, at: u32, pos: usize) -> bool {
        let step = &self.memory.steps[at as usize];
        let end = pos + step.chunks as usize * CHUNK;
        let after = end + step.len as usize;
        let more = &self.memory.more[step.more as usize..][..step.chunks as usize];
        self.reader.bytes(end, after) == Some(&step.text[..step.len as usize])
            && self.reader.bytes(pos, end) == Some(more.as_flattened())
            // Not if there is more space before the value. That is another text.
            && (step.ends || self.reader.bytes(after, after + 1).is_some_and(|b| b[0] > b' '))
    }

    /// Adds the values that have been left out because they always are the same, for the
    /// first `count` members of an object. Only those that differ are needed if the object
    /// turns out to have the shape `other`.
    pub(super) fn fill(
        &mut self,
        shape: u32,
        count: u32,
        other: Option<u32>,
        base: usize,
    ) -> Option<()> {
        if self.values.try_reserve(count as usize).is_err() {
            return self.error(ErrorKind::NoMemory);
        }
        let known = &self.memory.shapes[shape as usize];
        let Some(model) = &known.model else {
            return Some(());
        };
        if known.same.iter().take(count as usize).all(|same| same.is_none()) {
            return Some(());
        }
        let other = other.map(|other| &self.memory.shapes[other as usize]);
        let is_there = |i: usize| match other {
            // Without a model, all values have to be read.
            Some(other) => other.model.is_some() && other.same[i] == known.same[i],
            None => false,
        };
        let read: Vec<_> = self.values.drain(base..).collect();
        let mut read = read.into_iter().peekable();
        for slot in 0..count {
            let i = slot as usize;
            let Known { name, want, .. } = &known.names[i];
            if let Some(value) = read.next_if(|(at, _)| *at == slot) {
                self.values.push(value);
            } else if !is_there(i) && self.maker.uses(*want) {
                let value = self.maker.look_up(model, name, *want);
                self.values.push((slot, value.expect("the model has all members")));
            }
        }
        Some(())
    }
}
