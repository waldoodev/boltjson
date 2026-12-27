//! Writing values that are inside of many others.
//!
//! Each list in a list takes some room on the stack if a function calls itself for it. Nobody
//! knows how much of it is left, and running out of it would be the end of the whole program.
//! So once a call has used enough of it, the functions for lists, dicts and the like do not go
//! through them any more. They only put what is in there on a pile, and one function writes the
//! pile from top to bottom.

use std::convert::Infallible;

use boltjson::__open::{Out, Simd};
use peek::DEEPEST_LINE;
use peek::shapes::ROOT;
use pyo3::prelude::*;

use crate::memory::no_memory;
use crate::write::known::exactly;
use crate::write::{DEEPEST, Writer, classes};

/// So many bytes of the stack can be used for one value. This is enough for about 100 lists or 60
/// dicts inside of each other.
const MOST_STACK: usize = 40 << 10;

/// For so few of them, it is always enough, so nobody has to look.
const FEW: usize = 16;

/// Somewhere on the stack, near its end.
#[inline(always)]
pub(super) fn place_on_stack() -> usize {
    let here = 0_u8;
    std::ptr::from_ref(&here).addr()
}

/// Something that has to be written, in a list or in something with members.
pub(super) enum Rest<'py> {
    Item(Bound<'py, PyAny>),
    Member(Bound<'py, PyAny>, Bound<'py, PyAny>),
    /// The same in an object that has a class, so some names are not written.
    Attribute(Bound<'py, PyAny>, Bound<'py, PyAny>),
    /// This was all of it. The rest belongs to what is around it.
    End([u8; 2]),
}

impl<'py, S: Simd, O: Out<Full = Infallible>, const PRETTY: bool> Writer<'_, 'py, S, O, PRETTY> {
    /// Is this too deep for going through a list or a dict in the usual way? Then what is in it has
    /// to go to `later`.
    #[inline(always)]
    pub(super) fn is_steep(&self) -> bool {
        self.depth >= FEW && self.is_far_down()
    }

    #[inline(never)]
    fn is_far_down(&self) -> bool {
        self.is_in_steep
            || PRETTY && self.depth >= DEEPEST_LINE
            || self.depth >= DEEPEST / 2
            || self.top.abs_diff(place_on_stack()) > MOST_STACK
    }

    /// Writes a list or something with members that has this in it, or leaves that to the call of
    /// `steep` that this comes from.
    ///
    /// Python code can change a list or a dict as soon as anything else happens, so all of it goes
    /// on the pile at once.
    #[cold]
    #[inline(never)]
    pub(super) fn later(
        &mut self,
        brackets: [u8; 2],
        mut contents: impl Iterator<Item = Rest<'py>>,
        at: usize,
    ) -> Option<usize> {
        let start = self.pile.len();
        let mut next = Some(Rest::End(brackets));
        while let Some(rest) = next {
            if self.pile.len() == self.pile.capacity()
                && self.pile.try_reserve(1 + contents.size_hint().0).is_err()
            {
                return self.fail(no_memory());
            }
            self.pile.push(rest);
            next = contents.next();
        }
        self.pile[start + 1..].reverse();
        self.is_new = true;
        if self.is_in_steep { Some(at) } else { self.steep(at) }
    }

    /// Writes everything that is on the pile. The functions that this calls can add more to it.
    #[inline(never)]
    fn steep(&mut self, mut at: usize) -> Option<usize> {
        self.is_in_steep = true;
        loop {
            // Something was opened, so what is on top now is the first thing in it.
            let mut is_first = std::mem::take(&mut self.is_new);
            if is_first {
                if self.depth == DEEPEST {
                    return self.error("Recursion limit reached");
                }
                self.depth += 1;
            }
            at = loop {
                match self.pile.pop().expect("there is an end after everything") {
                    Rest::End(brackets) => {
                        self.depth -= 1;
                        at = self.close(brackets, is_first, at);
                        is_first = false;
                        if self.pile.is_empty() {
                            self.is_in_steep = false;
                            return Some(at);
                        }
                    }
                    Rest::Item(value) => {
                        at = self.byte(if is_first { b'[' } else { b',' }, at);
                        at = self.line(at);
                        break self.value(&value, ROOT, at)?;
                    }
                    Rest::Attribute(name, _) if exactly(&name).is_some_and(classes::is_hidden) => {}
                    Rest::Member(name, value) | Rest::Attribute(name, value) => {
                        at = self.name(&name, is_first, at)?;
                        break self.value(&value, ROOT, at)?;
                    }
                }
            };
        }
    }
}
