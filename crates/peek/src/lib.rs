//! Writes Python's dicts, lists and tuples without asking Python for each of their parts.
//!
//! A call to one of Python's own functions takes longer than writing most values, and it takes
//! several of them to get at just one. So this reads the objects right from memory, like Python
//! itself does.
//!
//! This is the only crate here with unsafe code. These are the rules that make it safe to use:
//!
//! - It only reads. All that ever changes in an object is the count of its references.
//! - While one of the functions in here runs, no Python code can run, so nothing can change. If
//!   something comes up that could run some, the function stops and hands that object over. The
//!   next call starts with reading everything again.
//! - Without the global lock, other threads do run meanwhile. Then a dict or a list is only read
//!   while this thread holds the lock of that object, as Python itself does it. All other objects
//!   that are read here never change.
//! - No address leaves this crate, only new references to objects.
//! - How the objects look in memory is written down for some versions of Python. Before the first
//!   use, `check` compares that with what Python says about many objects. If there is any
//!   difference, or if this is another Python, there is no `Direct`, and with that no way to call
//!   any of this. Then everything goes through the functions of Python.
//!
//! There are also classes whose objects always have the same thing at the same place, like the
//! numbers of numpy. That place is not written down but found, with objects whose contents are
//! known.
//!
//! It is only there for writing. No text from outside ever gets here: reading, repairing and all
//! that does not use this crate.
//!
//! There are two ways to go without it. If the environment has `BOLTJSON_SAFE=1`, there is never a
//! `Direct`, so nothing of this runs. Without the feature `direct`, there is no unsafe code in here
//! at all, and the compiler enforces it.
#![cfg_attr(not(direct), forbid(unsafe_code))]
#![deny(unsafe_op_in_unsafe_fn, clippy::undocumented_unsafe_blocks)]

#[cfg(direct)]
mod arrays;
#[cfg(all(direct, Py_GIL_DISABLED))]
mod at_once;
#[cfg(direct)]
mod check;
#[cfg(direct)]
mod direct;
#[cfg(not(direct))]
#[path = "none.rs"]
mod direct;
#[cfg(Py_GIL_DISABLED)]
#[forbid(unsafe_code)]
mod later;
#[cfg(direct)]
mod lock;
#[forbid(unsafe_code)]
mod members;
#[cfg(direct)]
mod objects;
#[cfg(direct)]
mod places;
#[forbid(unsafe_code)]
pub mod shapes;

use pyo3::intern;
use pyo3::prelude::*;
use pyo3::types::{PyDate, PyDateTime, PyDict, PyInt, PyList, PyString, PyTuple};

#[cfg(direct)]
pub use arrays::{Arrays, Plain};
pub use direct::Direct;
#[cfg(not(direct))]
pub use direct::{Arrays, Numbers, Plain, Slot};
#[cfg(Py_GIL_DISABLED)]
pub use later::{Later, Mark, NoMemory, Part, What};
pub use members::{HAS_LOCK, has_changed, members};
#[cfg(direct)]
pub use places::{Numbers, Slot};

/// The characters of a `str`.
pub enum Characters<'a> {
    Ascii(&'a [u8]),
    /// Somebody has asked Python for this before, so it is there already.
    Utf8(&'a [u8]),
    /// These are the numbers of the characters, with one, two or four bytes for each of them.
    One(&'a [u8]),
    Two(&'a [u16]),
    Four(&'a [u32]),
}

/// What numpy has in an object that is a single number.
#[derive(Clone, Copy)]
pub enum Number {
    Bool(bool),
    Whole(i64),
    Large(u64),
    Single(f32),
    Float(f64),
}

/// What the numbers of numpy are, in an array or alone.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Element {
    Bool,
    I8,
    I16,
    I32,
    I64,
    U8,
    U16,
    U32,
    U64,
    F32,
    F64,
}

impl Element {
    /// How many bytes one of them has.
    pub const fn size(self) -> usize {
        match self {
            Element::Bool | Element::I8 | Element::U8 => 1,
            Element::I16 | Element::U16 => 2,
            Element::I32 | Element::U32 | Element::F32 => 4,
            Element::I64 | Element::U64 | Element::F64 => 8,
        }
    }

    /// Returns `None` if this dtype is another one.
    pub fn of(dtype: &Bound<'_, PyAny>) -> PyResult<Option<Self>> {
        let py = dtype.py();
        let kind: char = dtype.getattr(intern!(py, "kind"))?.extract()?;
        let size: usize = dtype.getattr(intern!(py, "itemsize"))?.extract()?;
        Ok(Some(match (kind, size) {
            ('b', 1) => Element::Bool,
            ('i', 1) => Element::I8,
            ('i', 2) => Element::I16,
            ('i', 4) => Element::I32,
            ('i', 8) => Element::I64,
            ('u', 1) => Element::U8,
            ('u', 2) => Element::U16,
            ('u', 4) => Element::U32,
            ('u', 8) => Element::U64,
            ('f', 4) => Element::F32,
            ('f', 8) => Element::F64,
            _ => return Ok(None),
        }))
    }
}

/// What there is in an array.
pub struct Array {
    /// The lengths of the dimensions, and how many of them there are.
    lens: [usize; Array::MOST],
    count: usize,
    pub element: Element,
}

impl Array {
    /// Arrays with more dimensions than this are left to numpy.
    const MOST: usize = 8;

    #[inline(always)]
    pub fn shape(&self) -> &[usize] {
        &self.lens[..self.count]
    }
}

/// A date, or a date with a time.
pub enum Moment<'a, 'py> {
    Date(&'a Bound<'py, PyDate>),
    Time(&'a Bound<'py, PyDateTime>),
}

/// How a dict keeps its members. Python has the same numbers for it.
pub mod kind {
    /// With their hashes, because some names are no strings. But there are also functions that make
    /// all dicts this way.
    pub const HASHED: u8 = 0;
    /// All names are strings. This is the usual one.
    pub const STRINGS: u8 = 1;
    /// The same, and other dicts use them as well, so the values are somewhere else.
    pub const SHARED: u8 = 2;
}

/// As many lists and dicts can be around a value if they are written line by line.
pub const DEEPEST_LINE: usize = 31;

/// A dict or a list is small if its text is not longer than this. See `shapes::Shapes::are_small`.
#[cfg(Py_GIL_DISABLED)]
pub const SMALL_TEXT: usize = 1024;

/// A list with up to so many items is read in one go. If there are more, it is read in pieces with
/// up to so many values that take longer.
#[cfg(Py_GIL_DISABLED)]
const MOST_ITEMS: usize = 64;

/// How far a dict has been written.
#[derive(Clone, Copy)]
pub struct Spot {
    /// The place of the dict in the document.
    pub place: u16,
    /// Where the next member is, counted like `PyDict_Next` does it.
    pub position: usize,
    /// The member that is expected there, and the one before it.
    pub here: u16,
    pub before: u16,
    /// Where the next text goes.
    pub at: usize,
    /// So many lists and dicts are around the members. This only matters if there are lines.
    pub depth: usize,
}

/// How far a list has been written, or a dict without members that are expected, or one in the
/// order of its names. For that, the position is the number of the next turn.
#[derive(Clone, Copy)]
pub struct Line {
    pub position: usize,
    pub at: usize,
    /// Nothing has been written so far.
    pub is_first: bool,
    /// The same as in a `Spot`.
    pub depth: usize,
}

/// Something with items.
#[derive(Clone, Copy)]
pub enum Row<'a, 'py> {
    List(&'a Bound<'py, PyList>),
    Tuple(&'a Bound<'py, PyTuple>),
}

#[cfg(Py_GIL_DISABLED)]
impl Row<'_, '_> {
    /// Has all of it to be read in one go? Then nobody can change it in between. A tuple never
    /// changes, so it can always be read in pieces.
    #[inline(always)]
    pub fn is_short(self) -> bool {
        match self {
            Row::List(list) => list.len() <= MOST_ITEMS,
            Row::Tuple(_) => false,
        }
    }
}

/// How many numbers there were, or rows of them.
#[cfg(Py_GIL_DISABLED)]
#[derive(Clone, Copy)]
pub struct Found {
    pub count: usize,
    /// Nothing came after them.
    pub is_all: bool,
}

/// How it went with a dict that had to be read at once.
#[cfg(Py_GIL_DISABLED)]
pub enum Once {
    Done,
    /// There is not enough room to begin with.
    Full,
    NoMemory,
}

/// Why it does not go on.
pub enum Stop<'py> {
    /// There is nothing left.
    End,
    /// There is not enough room left.
    Full,
    /// This is a dict of another kind.
    Kind,
    /// `Direct::member` has to say what comes next. Nothing of it has been written so far.
    Member,
    // All others are values that come next. Everything up to them has been written.
    Text(Bound<'py, PyString>),
    Whole(Bound<'py, PyInt>),
    Float(f64),
    Dict(Bound<'py, PyDict>),
    List(Bound<'py, PyList>),
    Tuple(Bound<'py, PyTuple>),
    Other(Bound<'py, PyAny>),
}
