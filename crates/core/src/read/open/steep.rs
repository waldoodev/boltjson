//! Lists and objects that are inside of many others. These functions do not call themselves.

use super::{DEEPEST, Failure, Open, STEEP};
use crate::error::ErrorKind;
use crate::read::escapes::resolve;
use crate::read::open::choice::Choice;
use crate::read::open::maker::Maker;
use crate::read::open::memory::{Luck, ROOT};
use crate::simd::Simd;

/// A list or an object that has not ended yet, and what is wanted of it.
pub(super) enum Unfinished<M: Maker> {
    /// Where its items start in `values`.
    List(usize, M::Want),
    /// With the name of the member that came last, and what is wanted of that one.
    Object(M::Object, Option<(M::Name, M::Want)>, M::Want),
}

/// A list or an object inside of many others.
struct Inside<M: Maker> {
    what: Unfinished<M>,
    /// Where it starts. For the outermost one, only the caller has to know.
    pub(super) start: usize,
    choice: Option<Box<Choice<M>>>,
}

impl<S: Simd, M: Maker> Open<'_, '_, S, M> {
    /// Reads a list or an object that is inside of many others. The bracket before it is
    /// behind us.
    ///
    /// Nobody knows how much room is left on the stack, and running out of it would be the end
    /// of the whole program. So this never calls itself. It keeps a list of everything that has
    /// not ended yet. That is slower, but hardly any document is as deep as this.
    #[cold]
    #[inline(never)]
    pub(super) fn steep(&mut self, first: Unfinished<M>) -> Option<M::Value> {
        self.reader.simd().vectorize(
            #[inline(always)]
            || self.steep_here(first),
        )
    }

    #[inline(always)]
    fn steep_here(&mut self, first: Unfinished<M>) -> Option<M::Value> {
        // From the outside to the inside.
        let start = self.reader.position() - 1;
        let mut all = vec![Inside { what: first, start, choice: None }];
        loop {
            match self.step(&mut all) {
                Some(None) => {}
                Some(value) => return value,
                None => self.step_back(&mut all)?,
            }
        }
    }

    /// Reads the next value in the innermost one of them, or goes to its end. Returns the value of
    /// the outermost one if this was the end of all.
    #[inline(always)]
    fn step(&mut self, all: &mut Vec<Inside<M>>) -> Option<Option<M::Value>> {
        let value = if let Some(want) = self.goes_on(all.last_mut()?)? {
            let start = self.reader.position();
            let next = match self.reader.text().get(start) {
                Some(b'[') => {
                    let want = self.opens(start, want, false)?;
                    let what = Unfinished::List(self.values.len(), want);
                    Some(Inside { what, start, choice: None })
                }
                Some(b'{') => {
                    let mut want = self.opens(start, want, true)?;
                    let mut choice = None;
                    if M::CHOOSES && self.maker.is_open(want) {
                        let first = choice.insert(Box::new(self.first_choice(start, want)?));
                        want = first.now;
                    }
                    let object = ok!(self, self.maker.object(want));
                    Some(Inside { what: Unfinished::Object(object, None, want), start, choice })
                }
                _ => None,
            };
            if let Some(next) = next {
                if STEEP + all.len() == DEEPEST {
                    return self.error(ErrorKind::TooDeep);
                }
                self.reader.go_to(start + 1);
                all.push(next);
                return Some(None);
            }
            self.next_value(ROOT, &mut { Luck::NEW }, want)?
        } else {
            self.step_out(all)?
        };
        match all.last_mut().map(|inner| &mut inner.what) {
            Some(Unfinished::Object(object, Some((name, member)), _)) => {
                if self.maker.uses(*member) {
                    ok!(self, self.maker.set(object, name, value, *member));
                }
            }
            Some(_) => self.add(0, value)?,
            None => return Some(Some(value)),
        }
        Some(None)
    }

    /// The innermost one of them ends here.
    #[inline(always)]
    fn step_out(&mut self, all: &mut Vec<Inside<M>>) -> Option<M::Value> {
        let Inside { what, start, choice } = all.pop()?;
        let (value, want, is_object) = match what {
            Unfinished::List(base, want) => {
                let items = self.values.drain(base..).map(|(_, value)| value);
                (self.maker.list(items, want), want, false)
            }
            Unfinished::Object(_, None, want) => (self.maker.empty(want), want, true),
            Unfinished::Object(object, _, want) => (self.maker.finish(object, want), want, true),
        };
        let value = match value {
            Ok(_) if M::CHOOSES && !all.is_empty() && self.maker.needs_text(want, is_object) => {
                self.of_text(start..self.reader.position(), want, is_object)
            }
            value => value,
        };
        let is_fine = match &value {
            Ok(_) => choice.as_ref().is_none_or(|choice| self.is_confirmed(choice)),
            Err(_) => false,
        };
        if !is_fine && choice.is_some() {
            // It still can be something else.
            all.push(Inside { what: Unfinished::List(self.values.len(), want), start, choice });
        }
        let value = ok!(self, value);
        is_fine.then_some(value)
    }

    /// Something is wrong. Goes back to the last object that can be something else.
    #[cold]
    #[inline(never)]
    fn step_back(&mut self, all: &mut Vec<Inside<M>>) -> Option<()> {
        while let Some(mut inner) = all.pop() {
            if let Some(choice) = &mut inner.choice
                && self.other_choice(choice).is_some()
            {
                let (start, want) = (choice.start, choice.now);
                self.reader.go_to(start + 1);
                inner.what = Unfinished::Object(ok!(self, self.maker.object(want)), None, want);
                all.push(inner);
                return Some(());
            }
        }
        None
    }

    /// Goes to the next value in a list or an object. Returns what is wanted of it, or nothing if
    /// there is none.
    #[inline(always)]
    fn goes_on(&mut self, inner: &mut Inside<M>) -> Option<Option<M::Want>> {
        let (is_new, end) = match &inner.what {
            Unfinished::List(base, _) => (self.values.len() == *base, b']'),
            Unfinished::Object(_, name, _) => (name.is_none(), b'}'),
        };
        self.reader.space();
        if self.reader.takes(end) {
            return Some(None);
        }
        if !is_new {
            fine!(self, self.reader.expect(b','));
            self.reader.space();
        }
        let (last, object) = match &mut inner.what {
            Unfinished::List(base, want) => {
                return self.item(*want, self.values.len() - *base).map(Some);
            }
            Unfinished::Object(_, last, want) => (last, *want),
        };
        let (start, end, escapes) = self.name()?;
        let want = self.wanted(inner.start, object, start, end, escapes)?;
        let name = if escapes {
            let scratch = &mut self.memory.scratch;
            match resolve(self.reader.simd(), self.reader.text(), start, scratch) {
                Ok(resolved) => &scratch[..resolved.len],
                Err(error) => return self.scan_error(error),
            }
        } else {
            self.reader.bytes(start, end).unwrap_or_default()
        };
        *last = Some((ok!(self, self.maker.name(name, false, want)), want));
        Some(Some(want))
    }
}
