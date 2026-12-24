//! What is left of a dict or a list after everything simple in it has been read.
//!
//! Without the global lock, other threads can change a dict at any time, except while somebody holds
//! its lock. But nothing that takes long can be done during that time, and nothing that could wait
//! for another thread. So a dict is read in one go: the text of all simple members is made right
//! away, and there are new references to all other values. After that, nobody has to look at the dict
//! again, and it is written just as it was at that moment.
//!
//! All of this is one after the other in one place, and what is inside of a value comes after it.

use std::ops::Range;

use pyo3::prelude::*;
use pyo3::types::{PyDict, PyInt, PyList, PyString, PyTuple};

use crate::Stop;
#[cfg(direct)]
use crate::{direct::Halt, objects::Seen};

/// So much room there is at least for the next text.
#[cfg_attr(not(direct), allow(dead_code))]
const ROOM: usize = 4096;

/// More room than this is given back after each document.
const MUCH: usize = 1 << 20;

/// The same as in a `Stop`, but it can stay in memory from one call to the next.
#[cfg_attr(not(direct), allow(dead_code))]
enum Value {
    Nothing,
    Text(Py<PyString>),
    Whole(Py<PyInt>),
    Float(f64),
    Dict(Py<PyDict>),
    List(Py<PyList>),
    Tuple(Py<PyTuple>),
    Other(Py<PyAny>),
}

impl Value {
    #[inline(always)]
    fn into_stop(self, py: Python<'_>) -> Stop<'_> {
        match self {
            Value::Nothing => Stop::End,
            Value::Text(text) => Stop::Text(text.into_bound(py)),
            Value::Whole(number) => Stop::Whole(number.into_bound(py)),
            Value::Float(number) => Stop::Float(number),
            Value::Dict(dict) => Stop::Dict(dict.into_bound(py)),
            Value::List(list) => Stop::List(list.into_bound(py)),
            Value::Tuple(tuple) => Stop::Tuple(tuple.into_bound(py)),
            Value::Other(value) => Stop::Other(value.into_bound(py)),
        }
    }
}

struct Waiting {
    /// If this is there, nothing has been written of this member yet.
    name: Option<Py<PyAny>>,
    value: Value,
    /// The place of the value, or the number of the member if there is a name.
    place: u16,
    /// Where the text after it ends.
    end: usize,
}

/// The next value, and the text after it.
pub struct Part<'py> {
    pub what: What<'py>,
    /// This is in `Later::text`.
    pub text: Range<usize>,
}

pub enum What<'py> {
    /// A value, or nothing at all, with its place in the document.
    Value(Stop<'py>, u16),
    /// A member with its name. If it is known already, this is its number, and otherwise `NONE`.
    Member(Bound<'py, PyAny>, Bound<'py, PyAny>, u16),
}

/// There is not enough memory.
pub struct NoMemory;

/// How far it goes at some time.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Mark {
    parts: usize,
    end: usize,
}

#[derive(Default)]
pub struct Later {
    parts: Vec<Waiting>,
    /// All texts, and some room after them.
    text: Vec<u8>,
    /// Where the last one ends.
    end: usize,
}

impl Later {
    #[inline(always)]
    pub fn mark(&self) -> Mark {
        Mark { parts: self.parts.len(), end: self.end }
    }

    /// The parts from this mark on. More can come after them while they are being written.
    #[inline(always)]
    pub fn since(&self, mark: Mark) -> Range<usize> {
        mark.parts..self.parts.len()
    }

    /// Takes a part. The ones after it stay where they are.
    #[inline(always)]
    pub fn take<'py>(&mut self, py: Python<'py>, i: usize) -> Part<'py> {
        let start = if i == 0 { 0 } else { self.parts[i - 1].end };
        let Waiting { name, value, place, end } = &mut self.parts[i];
        let value = std::mem::replace(value, Value::Nothing).into_stop(py);
        let what = match (name.take(), value) {
            (Some(name), Stop::Other(value)) => What::Member(name.into_bound(py), value, *place),
            (_, value) => What::Value(value, *place),
        };
        Part { what, text: start..*end }
    }

    /// All texts. After the last one, there is still some room.
    #[inline(always)]
    pub fn text(&self) -> &[u8] {
        &self.text
    }

    /// Forgets everything that came after this mark.
    #[inline(always)]
    pub fn go_back(&mut self, mark: Mark) {
        self.parts.truncate(mark.parts);
        self.end = mark.end;
    }

    /// Has to be called after each document, even if it could not be written.
    #[inline(always)]
    pub fn finish(&mut self) {
        self.go_back(Mark { parts: 0, end: 0 });
        if self.text.len() > MUCH || self.parts.capacity() > MUCH / size_of::<Waiting>() {
            *self = Later::default();
        }
    }
}

/// These are called while there is a lock, all but the first one. So none of them must ever drop a
/// reference, not even if there is no memory. That is why the room for a value is there before there
/// is a reference to it.
#[cfg(direct)]
impl Later {
    /// Makes sure that there is room for one more part. This has to be called before the lock is
    /// taken, and after that, there always is.
    #[inline(always)]
    pub(crate) fn prepare(&mut self) -> Result<(), NoMemory> {
        if self.parts.len() < self.parts.capacity() {
            return Ok(());
        }
        self.parts.try_reserve(1).map_err(|_| NoMemory)
    }

    #[inline(always)]
    pub(crate) fn push(&mut self, value: Halt<'_, '_>, place: u16) -> Result<(), NoMemory> {
        let value = match value {
            Halt::Text(text) => Value::Text(text.owned().unbind()),
            Halt::Whole(number) => Value::Whole(number.owned().unbind()),
            Halt::Float(number) => Value::Float(number),
            Halt::Dict(dict) => Value::Dict(dict.owned().unbind()),
            Halt::List(list) => Value::List(list.owned().unbind()),
            Halt::Tuple(tuple) => Value::Tuple(tuple.owned().unbind()),
            Halt::Other(value) => Value::Other(value.owned().unbind()),
            Halt::End | Halt::Full | Halt::Kind | Halt::Member => Value::Nothing,
        };
        self.parts.push(Waiting { name: None, value, place, end: self.end });
        self.prepare()
    }

    pub(crate) fn push_member(
        &mut self,
        name: Seen<'_, '_>,
        value: Seen<'_, '_>,
        here: u16,
    ) -> Result<(), NoMemory> {
        let (name, value) = (Some(name.owned().unbind()), Value::Other(value.owned().unbind()));
        self.parts.push(Waiting { name, value, place: here, end: self.end });
        self.prepare()
    }

    /// The room for more text after the last part.
    #[inline(always)]
    pub(crate) fn room(&mut self) -> Result<&mut [u8], NoMemory> {
        if self.text.len() - self.end < ROOM {
            self.grow()?;
        }
        Ok(&mut self.text[self.end..])
    }

    #[cold]
    #[inline(never)]
    fn grow(&mut self) -> Result<(), NoMemory> {
        let more = self.text.len() + 2 * ROOM;
        self.text.try_reserve(more).map_err(|_| NoMemory)?;
        self.text.resize(self.text.len() + more, 0);
        Ok(())
    }

    /// So much of the room has been filled.
    #[inline(always)]
    pub(crate) fn fill(&mut self, len: usize) {
        self.end += len;
        if let Some(last) = self.parts.last_mut() {
            last.end = self.end;
        }
    }
}
