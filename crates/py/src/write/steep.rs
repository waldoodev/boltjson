//! Writing values that are inside of many others.
//!
//! Each list in a list takes some room on the stack if a function calls itself for it. Nobody
//! knows how much of it is left, and running out of it would be the end of the whole program.
//! So from some depth on, the functions for lists, dicts and the like do not go through them
//! any more. They only hand over what is in there, and one function writes it bit by bit. That
//! is slower, but hardly any value is as deep as this.

use std::convert::Infallible;

use boltjson::__open::{Out, Simd};
use peek::DEEPEST_LINE;
use peek::shapes::ROOT;
use pyo3::prelude::*;
use pyo3::types::PyDict;

use crate::memory::collect;
use crate::write::known::exactly;
use crate::write::{DEEPEST, Writer, classes};

/// This is where it starts.
pub(super) const STEEP: usize = DEEPEST_LINE;

/// What is before a value.
pub(super) enum Name<'py> {
    /// There are no names in lists.
    Nothing,
    Object(Bound<'py, PyAny>),
}

/// A list or something with members that has not been written completely.
pub(super) struct Unfinished<'py> {
    rest: std::vec::IntoIter<(Name<'py>, Bound<'py, PyAny>)>,
    /// What comes next: a bracket at first, and then a comma.
    before: u8,
    end: u8,
}

impl<'py> Unfinished<'py> {
    pub fn list(items: impl Iterator<Item = Bound<'py, PyAny>>) -> PyResult<Self> {
        let rest = collect(items.map(|item| (Name::Nothing, item)))?;
        Ok(Unfinished { rest: rest.into_iter(), before: b'[', end: b']' })
    }

    pub fn members(members: Vec<(Name<'py>, Bound<'py, PyAny>)>) -> Self {
        Unfinished { rest: members.into_iter(), before: b'{', end: b'}' }
    }

    /// The attributes of an object that has a `CLASS`, or simply a dict.
    pub fn dict<const CLASS: bool>(dict: &Bound<'py, PyDict>) -> PyResult<Self> {
        let is_visible = |name: &_| !CLASS || !exactly(name).is_some_and(classes::is_hidden);
        // Python code can change the dict as soon as anything else happens, even if a name has to be
        // looked at.
        let members = collect(peek::members(dict)?)?.into_iter();
        let members = members.filter(|(name, _)| is_visible(name));
        let members = collect(members.map(|(name, value)| (Name::Object(name), value)))?;
        Ok(Self::members(members))
    }
}

impl<'py, S: Simd, O: Out<Full = Infallible>, const PRETTY: bool> Writer<'_, 'py, S, O, PRETTY> {
    /// Writes this, or leaves that to the call of `steep` that this comes from.
    #[cold]
    #[inline(never)]
    pub(super) fn later(&mut self, value: PyResult<Unfinished<'py>>, at: usize) -> Option<usize> {
        let value = self.good(value)?;
        if self.depth > STEEP {
            self.waiting = Some(value);
            return Some(at);
        }
        self.steep(value, at)
    }

    #[inline(never)]
    fn steep(&mut self, mut inner: Unfinished<'py>, mut at: usize) -> Option<usize> {
        let mut outer = Vec::new();
        self.depth += 1;
        loop {
            let Some((name, value)) = inner.rest.next() else {
                self.depth -= 1;
                // The brackets have been switched if there is something between them.
                let is_empty = inner.before != b',';
                at = self.close([inner.before, inner.end], is_empty, at);
                match outer.pop() {
                    Some(next) => inner = next,
                    None => return Some(at),
                }
                continue;
            };
            let before = std::mem::replace(&mut inner.before, b',');
            at = match name {
                Name::Object(name) => self.any_name(&name, before, at)?,
                Name::Nothing => {
                    let at = self.byte(before, at);
                    self.line(at)
                }
            };
            at = self.value(&value, ROOT, at)?;
            if let Some(next) = self.waiting.take() {
                if self.depth == DEEPEST {
                    return self.error("Recursion limit reached");
                }
                self.depth += 1;
                outer.push(std::mem::replace(&mut inner, next));
            }
        }
    }
}
