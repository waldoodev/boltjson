//! The objects of Python as they are in memory.
//!
//! Lists, tuples, floats and the start of a `str` are laid out in the same way since many years,
//! and PyO3 knows them. The numbers and the insides of a dict are nobody's business as Python sees
//! it, so they can change with each minor version. Here they are for 3.11 to 3.15, always for 64
//! bits, and since 3.14 also for Python without the global lock. `check` compares all of it with
//! what Python says.
//!
//! Without the global lock, other threads can run at any time. A `str`, a number and a tuple never
//! change, apart from the few things in them that are read with `now` here. A list or a dict does
//! not change either as long as there is a `Lock` for it.

use std::marker::PhantomData;
use std::ptr::{self, NonNull};
use std::slice;
#[cfg(Py_GIL_DISABLED)]
use std::sync::atomic::{AtomicIsize, AtomicPtr, Ordering};

use pyo3::ffi;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyInt, PyList, PyString, PyTuple};

use crate::{Characters, kind};

/// Reads something that another thread can be changing right now, if there is no global lock.
///
/// # Safety
///
/// It has to be a part of an object.
#[inline(always)]
unsafe fn now(place: *const isize) -> isize {
    // SAFETY: the caller promises that it is there, and nothing in an object is write-protected.
    #[cfg(Py_GIL_DISABLED)]
    return unsafe { AtomicIsize::from_ptr(place.cast_mut()) }.load(Ordering::Relaxed);
    // SAFETY: the caller promises that it is there.
    #[cfg(not(Py_GIL_DISABLED))]
    return unsafe { place.read() };
}

/// An object that is alive and does not change as long as this is in use.
#[derive(Clone, Copy)]
#[repr(transparent)]
pub(crate) struct Seen<'a, 'py> {
    object: NonNull<ffi::PyObject>,
    lives: PhantomData<(&'a ffi::PyObject, Python<'py>)>,
}

impl<'a, 'py> Seen<'a, 'py> {
    /// # Safety
    ///
    /// No Python code may run and no object may change as long as this, or anything that was found
    /// with it, is in use. Then all of that is alive as well, because this object, or one that is
    /// inside of it, holds a reference.
    ///
    /// Without the global lock, this means that whoever looks into a list or a dict needs a `Lock`
    /// for it. Only `List::len` and `Dict::len` can be asked at any time.
    #[inline(always)]
    pub unsafe fn new<T>(object: &'a Bound<'py, T>) -> Self {
        // SAFETY: there is an object behind each `Bound`.
        let object = unsafe { NonNull::new_unchecked(object.as_ptr()) };
        Seen { object, lives: PhantomData }
    }

    #[inline(always)]
    pub fn address(self) -> usize {
        self.object.as_ptr() as usize
    }

    #[cfg(Py_GIL_DISABLED)]
    #[inline(always)]
    pub fn object(self) -> NonNull<ffi::PyObject> {
        self.object
    }

    /// A new reference.
    #[inline(always)]
    pub fn owned(self) -> Bound<'py, PyAny> {
        // SAFETY: the object is alive, and there is only a `'py` while this thread may use Python.
        unsafe { Bound::from_borrowed_ptr(Python::assume_attached(), self.object.as_ptr()) }
    }

    /// Is this its type, and not just one that was made from it?
    #[inline(always)]
    fn is(self, kind: *const ffi::PyTypeObject) -> bool {
        // SAFETY: each object starts with its type.
        unsafe { ffi::Py_TYPE(self.object.as_ptr()).cast_const() == kind }
    }

    #[inline(always)]
    pub fn as_text(self) -> Option<Text<'a, 'py>> {
        self.is(&raw const ffi::PyUnicode_Type).then_some(Text(self))
    }

    #[inline(always)]
    pub fn as_whole(self) -> Option<Whole<'a, 'py>> {
        self.is(&raw const ffi::PyLong_Type).then_some(Whole(self))
    }

    #[inline(always)]
    pub fn as_dict(self) -> Option<Dict<'a, 'py>> {
        self.is(&raw const ffi::PyDict_Type).then_some(Dict(self))
    }

    #[inline(always)]
    pub fn as_list(self) -> Option<List<'a, 'py>> {
        self.is(&raw const ffi::PyList_Type).then_some(List(self))
    }

    #[inline(always)]
    pub fn as_tuple(self) -> Option<Tuple<'a, 'py>> {
        self.is(&raw const ffi::PyTuple_Type).then_some(Tuple(self))
    }

    #[inline(always)]
    pub fn as_float(self) -> Option<f64> {
        let is_float = self.is(&raw const ffi::PyFloat_Type);
        // SAFETY: this is one.
        is_float.then(|| unsafe { ffi::PyFloat_AS_DOUBLE(self.object.as_ptr()) })
    }
}

/// The address of an object, or 0 if there is none.
#[inline(always)]
pub(crate) fn address(object: Option<Seen<'_, '_>>) -> usize {
    object.map_or(0, Seen::address)
}

/// A `str`.
#[derive(Clone, Copy)]
pub(crate) struct Text<'a, 'py>(Seen<'a, 'py>);

/// In the state of a `str`, the three bits from here on say how many bytes there are for one
/// character. Two bits before them say something about names, and other threads can change that. So
/// without the global lock, there is a byte of its own for it, and `state` does not have it.
pub(crate) const KIND: u32 = if cfg!(Py_GIL_DISABLED) { 0 } else { 2 };
/// After them comes one bit for each of these: the characters come right after the object in
/// memory.
const COMPACT: u32 = 1 << (KIND + 3);
/// All of them are ASCII.
const ASCII: u32 = 1 << (KIND + 4);
/// All of these together.
const LAYOUT: u32 = COMPACT | ASCII | 7 << KIND;

impl<'a, 'py> Text<'a, 'py> {
    /// # Safety
    ///
    /// The same as for `Seen::new`.
    #[inline(always)]
    pub unsafe fn new(text: &'a Bound<'py, PyString>) -> Self {
        // SAFETY: the caller promises it.
        Text(unsafe { Seen::new(text) })
    }

    #[inline(always)]
    pub fn owned(self) -> Bound<'py, PyString> {
        // SAFETY: this is a str.
        unsafe { self.0.owned().cast_into_unchecked() }
    }

    #[inline(always)]
    pub fn py(self) -> Python<'py> {
        // SAFETY: there is only a `'py` while this thread may use Python.
        unsafe { Python::assume_attached() }
    }

    #[inline(always)]
    pub fn address(self) -> usize {
        self.0.address()
    }

    /// The hash, if Python has needed it before. That is always so for the names in a dict.
    #[inline(always)]
    pub fn hash(self) -> Option<isize> {
        // SAFETY: each str starts with this.
        let hash = unsafe { now(&raw const (*self.head()).hash) };
        (hash != -1).then_some(hash)
    }

    #[inline(always)]
    fn head(self) -> *const ffi::PyASCIIObject {
        self.0.object.as_ptr().cast()
    }

    /// The number of characters and the state.
    #[inline(always)]
    pub fn size_and_state(self) -> (usize, u32) {
        // SAFETY: each str starts with these.
        #[cfg(not(Py_GIL_DISABLED))]
        return unsafe { ((*self.head()).length as usize, (*self.head()).state) };
        // The first byte of the state is the one that can change. The compilers for Windows start
        // a new number after it, and all others go on with the next byte.
        #[cfg(Py_GIL_DISABLED)]
        const PLACE: usize = if cfg!(windows) { 4 } else { 1 };
        // SAFETY: the same.
        #[cfg(Py_GIL_DISABLED)]
        return unsafe {
            let state = (&raw const (*self.head()).state).cast::<u8>().add(PLACE);
            ((*self.head()).length as usize, state.read().into())
        };
    }

    /// The text, if all of it is ASCII.
    #[inline(always)]
    pub fn ascii(self) -> Option<&'a [u8]> {
        let (size, state) = self.size_and_state();
        if state & (COMPACT | ASCII) != COMPACT | ASCII {
            return None;
        }
        // SAFETY: that is where the characters are, one byte for each. They never change.
        Some(unsafe { slice::from_raw_parts(self.head().add(1).cast(), size) })
    }

    /// The text, whatever it is. If it is of a class made from `str`, there can be `None`, because
    /// then the characters are somewhere else.
    #[inline(always)]
    pub fn characters(self) -> Option<Characters<'a>> {
        if let Some(text) = self.ascii() {
            return Some(Characters::Ascii(text));
        }
        let (size, state) = self.size_and_state();
        let head = self.head().cast::<ffi::PyCompactUnicodeObject>();
        // SAFETY: this is how all others start. If they are compact, their characters come right
        // after that. Python sets the length before it says where the UTF-8 is, and neither of them
        // changes after that.
        unsafe {
            #[cfg(not(Py_GIL_DISABLED))]
            let utf8 = (*head).utf8;
            #[cfg(Py_GIL_DISABLED)]
            let utf8 = AtomicPtr::from_ptr((&raw const (*head).utf8).cast_mut());
            #[cfg(Py_GIL_DISABLED)]
            let utf8 = utf8.load(Ordering::Acquire);
            if !utf8.is_null() {
                let len = (*head).utf8_length;
                return Some(Characters::Utf8(slice::from_raw_parts(utf8.cast(), len as usize)));
            }
            if state & COMPACT == 0 {
                return None;
            }
            let first = head.add(1);
            Some(match state >> KIND & 7 {
                1 => Characters::One(slice::from_raw_parts(first.cast(), size)),
                2 => Characters::Two(slice::from_raw_parts(first.cast(), size)),
                4 => Characters::Four(slice::from_raw_parts(first.cast(), size)),
                _ => return None,
            })
        }
    }

    /// Is this the same text? Python always keeps the same text in the same way: with as few bytes
    /// for a character as possible.
    #[inline(always)]
    pub fn is_same(self, other: Self) -> bool {
        let ((size, state), (other_size, other_state)) =
            (self.size_and_state(), other.size_and_state());
        if size != other_size || (state ^ other_state) & LAYOUT != 0 || state & COMPACT == 0 {
            return false;
        }
        let bytes = size * (state >> KIND & 7) as usize;
        let characters = |text: Self| {
            let head = text.head();
            // SAFETY: that is where they are, depending on whether all of them are ASCII. They
            // never change.
            unsafe {
                let first = if state & ASCII != 0 {
                    head.add(1).cast()
                } else {
                    head.cast::<ffi::PyCompactUnicodeObject>().add(1).cast()
                };
                slice::from_raw_parts::<u8>(first, bytes)
            }
        };
        characters(self) == characters(other)
    }
}

/// An `int`.
#[derive(Clone, Copy)]
pub(crate) struct Whole<'a, 'py>(Seen<'a, 'py>);

/// Python writes a large number as several digits that have 30 bits each. The lowest one comes
/// first.
#[repr(C)]
pub(crate) struct Digits {
    _head: ffi::PyObject,
    #[cfg(Py_3_12)]
    tag: usize,
    #[cfg(not(Py_3_12))]
    size: isize,
    first: [u32; 1],
}

const BITS: u32 = 30;

impl<'a, 'py> Whole<'a, 'py> {
    /// # Safety
    ///
    /// The same as for `Seen::new`.
    #[inline(always)]
    pub unsafe fn new(number: &'a Bound<'py, PyInt>) -> Self {
        // SAFETY: the caller promises it.
        Whole(unsafe { Seen::new(number) })
    }

    #[inline(always)]
    pub fn owned(self) -> Bound<'py, PyInt> {
        // SAFETY: this is an int.
        unsafe { self.0.owned().cast_into_unchecked() }
    }

    #[inline(always)]
    fn digits(self) -> *const Digits {
        self.0.object.as_ptr().cast()
    }

    /// How many digits there are, and if the number is negative.
    #[inline(always)]
    pub fn count_and_sign(self) -> (usize, bool) {
        // SAFETY: each int starts with this.
        #[cfg(Py_3_12)]
        let tag = unsafe { (*self.digits()).tag };
        // The lowest two bits are 0 for positive numbers, 1 for zero and 2 for negative ones.
        #[cfg(Py_3_12)]
        return (tag >> 3, tag & 2 != 0);
        // SAFETY: the same.
        #[cfg(not(Py_3_12))]
        let size = unsafe { (*self.digits()).size };
        #[cfg(not(Py_3_12))]
        return (size.unsigned_abs(), size < 0);
    }

    /// The size of the number, and if it is negative. There is `None` for zero, and for those that
    /// have more than 64 bits.
    #[inline(always)]
    pub fn size_and_sign(self) -> Option<(u64, bool)> {
        let (count, is_negative) = self.count_and_sign();
        // SAFETY: there are `count` of them, one after the other.
        let digit = |i: usize| unsafe {
            (&raw const (*self.digits()).first).cast::<u32>().add(i).read() as u64
        };
        // Most have only one, so that is asked first.
        if count == 1 {
            return Some((digit(0), is_negative));
        }
        let size = match count {
            2 => digit(0) | digit(1) << BITS,
            3 if digit(2) < 16 => digit(0) | digit(1) << BITS | digit(2) << (2 * BITS),
            _ => return None,
        };
        Some((size, is_negative))
    }

    /// The number, if it is not negative and has up to 128 bits.
    #[inline(always)]
    pub fn unsigned(self) -> Option<u128> {
        let (count, is_negative) = self.count_and_sign();
        if is_negative || count > 5 {
            return None;
        }
        // SAFETY: there are `count` of them, one after the other.
        let digits: &[u32] =
            unsafe { slice::from_raw_parts((&raw const (*self.digits()).first).cast(), count) };
        // Of the fifth one, there is only room for eight bits.
        if digits.get(4).is_some_and(|&digit| digit >= 1 << (128 - 4 * BITS)) {
            return None;
        }
        let part = |i: usize| digits.get(i).map_or(0, |&digit| u128::from(digit));
        let (low, high) = (part(0) | part(1) << BITS, part(2) | part(3) << BITS);
        Some(low | high << (2 * BITS) | part(4) << (4 * BITS))
    }
}

/// A `list`.
#[derive(Clone, Copy)]
pub(crate) struct List<'a, 'py>(Seen<'a, 'py>);

/// The items of a list or a tuple. Those that some other extension has not finished yet can have
/// empty places.
pub(crate) type Items<'a, 'py> = &'a [Option<Seen<'a, 'py>>];

impl<'a, 'py> List<'a, 'py> {
    /// # Safety
    ///
    /// The same as for `Seen::new`.
    #[inline(always)]
    pub unsafe fn new(list: &'a Bound<'py, PyList>) -> Self {
        // SAFETY: the caller promises it.
        List(unsafe { Seen::new(list) })
    }

    #[inline(always)]
    pub fn owned(self) -> Bound<'py, PyList> {
        // SAFETY: this is a list.
        unsafe { self.0.owned().cast_into_unchecked() }
    }

    #[inline(always)]
    fn len(self) -> isize {
        let list = self.0.object.as_ptr().cast::<ffi::PyVarObject>();
        // SAFETY: this is a list, and they all start with this.
        unsafe { now(&raw const (*list).ob_size) }
    }

    #[inline(always)]
    pub fn is_empty(self) -> bool {
        self.len() <= 0
    }

    #[inline(always)]
    pub fn items(self) -> Items<'a, 'py> {
        if self.is_empty() {
            // There is no memory for the items of an empty list.
            return &[];
        }
        let list = self.0.object.as_ptr();
        // SAFETY: that is where the items are, and so many there are. An `Option<Seen>` is a
        // pointer that can be null.
        unsafe {
            let first = (*list.cast::<ffi::PyListObject>()).ob_item;
            slice::from_raw_parts(first.cast(), self.len() as usize)
        }
    }
}

/// A `tuple`.
#[derive(Clone, Copy)]
pub(crate) struct Tuple<'a, 'py>(Seen<'a, 'py>);

impl<'a, 'py> Tuple<'a, 'py> {
    /// # Safety
    ///
    /// The same as for `Seen::new`.
    #[inline(always)]
    pub unsafe fn new(tuple: &'a Bound<'py, PyTuple>) -> Self {
        // SAFETY: the caller promises it.
        Tuple(unsafe { Seen::new(tuple) })
    }

    #[inline(always)]
    pub fn owned(self) -> Bound<'py, PyTuple> {
        // SAFETY: this is a tuple.
        unsafe { self.0.owned().cast_into_unchecked() }
    }

    #[inline(always)]
    pub fn items(self) -> Items<'a, 'py> {
        let tuple = self.0.object.as_ptr();
        // SAFETY: the items are a part of the tuple, and so many there are.
        unsafe {
            let first = &raw const (*tuple.cast::<ffi::PyTupleObject>()).ob_item;
            slice::from_raw_parts(first.cast(), ffi::PyTuple_GET_SIZE(tuple) as usize)
        }
    }
}

/// A `dict`.
#[derive(Clone, Copy)]
pub(crate) struct Dict<'a, 'py>(Seen<'a, 'py>);

/// What a dict points to. After this comes the index with the hashes, and then the entries.
#[repr(C)]
pub(crate) struct Table {
    _references: isize,
    pub log2_size: u8,
    pub log2_index_bytes: u8,
    pub kind: u8,
    _version: u32,
    pub free: isize,
    pub count: isize,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub(crate) struct Entry<'a, 'py> {
    pub name: Option<Seen<'a, 'py>>,
    /// This is empty if the member has been deleted.
    pub value: Option<Seen<'a, 'py>>,
}

/// The entries of the most general kind of dict have the hashes of the names as well.
#[derive(Clone, Copy)]
#[repr(C)]
pub(crate) struct Hashed<'a, 'py> {
    _hash: isize,
    entry: Entry<'a, 'py>,
}

impl<'a, 'py> From<Hashed<'a, 'py>> for Entry<'a, 'py> {
    #[inline(always)]
    fn from(hashed: Hashed<'a, 'py>) -> Self {
        hashed.entry
    }
}

impl<'a, 'py> Dict<'a, 'py> {
    /// # Safety
    ///
    /// The same as for `Seen::new`.
    #[inline(always)]
    pub unsafe fn new(dict: &'a Bound<'py, PyDict>) -> Self {
        // SAFETY: the caller promises it.
        Dict(unsafe { Seen::new(dict) })
    }

    #[inline(always)]
    pub fn owned(self) -> Bound<'py, PyDict> {
        // SAFETY: this is a dict.
        unsafe { self.0.owned().cast_into_unchecked() }
    }

    #[inline(always)]
    fn head(self) -> *const ffi::PyDictObject {
        self.0.object.as_ptr().cast()
    }

    #[inline(always)]
    pub fn len(self) -> usize {
        // SAFETY: each dict starts with this.
        unsafe { now(&raw const (*self.head()).ma_used) as usize }
    }

    /// The member at this position or after it, whatever kind of dict this is, because Python
    /// itself looks for it. The position moves on to the one after it.
    #[inline(always)]
    pub fn next(self, position: &mut usize) -> Option<(Seen<'a, 'py>, Seen<'a, 'py>)> {
        let (mut name, mut value) = (ptr::null_mut(), ptr::null_mut());
        let mut at = *position as ffi::Py_ssize_t;
        // SAFETY: this is a dict, and it works with any position.
        let is_there =
            unsafe { ffi::PyDict_Next(self.0.object.as_ptr(), &mut at, &mut name, &mut value) };
        if is_there == 0 {
            return None;
        }
        *position = at as usize;
        let seen = |object| Some(Seen { object: NonNull::new(object)?, lives: PhantomData });
        Some((seen(name)?, seen(value)?))
    }

    /// If other dicts have the same one, there can be more entries in it at any time, even if this
    /// dict has a `Lock`. So this is no reference, and then nobody must look how many there are.
    #[inline(always)]
    pub fn table(self) -> *const Table {
        // SAFETY: each dict has one, even an empty one.
        unsafe { (*self.head()).ma_keys.cast() }
    }

    #[inline(always)]
    pub fn kind(self) -> u8 {
        // SAFETY: this is a table, and its kind never changes.
        unsafe { (*self.table()).kind }
    }

    /// Where the entries of the table start.
    #[inline(always)]
    fn first_entry<E>(self) -> *const E {
        let table = self.table();
        // No index is smaller than eight bytes, but before 3.12, that of the empty table says so.
        let least = if cfg!(Py_3_12) { 0 } else { 3 };
        // SAFETY: after the table comes the index, and it has so many bytes.
        unsafe {
            let index = table.add(1).cast::<u8>();
            index.add(1 << (*table).log2_index_bytes.max(least)).cast()
        }
    }

    /// # Safety
    ///
    /// This must be how the entries look, and no other dict can have the same table, unless there
    /// is a global lock.
    #[inline(always)]
    unsafe fn entries<E>(self) -> &'a [E] {
        // SAFETY: that is where the entries are, and so many there are.
        unsafe { slice::from_raw_parts(self.first_entry(), (*self.table()).count as usize) }
    }

    /// The members, if this is a dict where they are next to each other.
    #[inline(always)]
    pub fn members(self) -> Option<Members<'a, Entry<'a, 'py>>> {
        if self.kind() != kind::STRINGS || self.shared_values().is_some() {
            return None;
        }
        // SAFETY: this is how they look, and nobody else has a table of this kind.
        let all = unsafe { self.entries::<Entry>() };
        Some(Members { left: all.iter(), all })
    }

    /// The members, if this is a dict where they are next to each other and have their hashes.
    #[inline(always)]
    pub fn hashed_members(self) -> Option<Members<'a, Hashed<'a, 'py>>> {
        if self.kind() != kind::HASHED || self.shared_values().is_some() {
            return None;
        }
        // SAFETY: this is how they look, and nobody else has a table of this kind.
        let all = unsafe { self.entries::<Hashed>() };
        Some(Members { left: all.iter(), all })
    }

    /// The members, if this is a dict that shares its names with others.
    #[inline(always)]
    pub fn shared_members(self) -> Option<SharedMembers<'a, 'py>> {
        if self.kind() != kind::SHARED {
            return None;
        }
        let start = self.shared_values()?.as_ptr();
        // SAFETY: before 3.13, the order of the members comes before the values: the last byte
        // says how long all of that is, the one before that how many members there are, and from
        // there it goes backwards. Since 3.13, there are eight bytes before the values, the first
        // one says how much room there is for values, and the order comes after that room.
        #[cfg(not(Py_3_13))]
        let (values, order) = unsafe { (start.cast(), start.sub(3)) };
        // SAFETY: the same.
        #[cfg(Py_3_13)]
        let (values, order) = unsafe {
            let values = start.add(8);
            (values.cast(), values.add(8 * *start as usize))
        };
        // The names are in entries like the usual ones, just without the values.
        let names = self.first_entry();
        // SAFETY: this is a table.
        #[cfg(not(Py_GIL_DISABLED))]
        let room = unsafe { (*self.table()).count } as usize;
        // Another thread can be adding one right now, for another dict. But the first byte before
        // the values says how many there can be, and it never changes.
        // SAFETY: this is only there since 3.14, so there is such a byte.
        #[cfg(Py_GIL_DISABLED)]
        let room = unsafe { start.read() } as usize;
        Some(SharedMembers { names, room, values, order, position: 0, all: self.len() })
    }

    #[inline(always)]
    fn shared_values(self) -> Option<NonNull<u8>> {
        // SAFETY: each dict has this.
        NonNull::new(unsafe { (*self.head()).ma_values }.cast())
    }
}

/// The members of a dict that are left.
pub(crate) trait Walk<'a, 'py> {
    /// The next one, or `None` after the last one. It stays the next one.
    fn next(&self) -> Option<Entry<'a, 'py>>;

    /// Goes on to the one after it, if there is a next one.
    fn go_on(&mut self);

    /// Goes to the member at this position. Returns `false` if there is none.
    fn go_to(&mut self, position: usize) -> bool;

    /// The position of the next one.
    fn position(&self) -> usize;

    /// The member at any position, whatever the next one is.
    fn at(&self, position: usize) -> Option<Entry<'a, 'py>>;
}

#[derive(Clone)]
pub(crate) struct Members<'a, E> {
    left: slice::Iter<'a, E>,
    all: &'a [E],
}

impl<'a, 'py, E: Copy + Into<Entry<'a, 'py>>> Walk<'a, 'py> for Members<'a, E> {
    #[inline(always)]
    fn next(&self) -> Option<Entry<'a, 'py>> {
        self.left.as_slice().first().map(|&entry| entry.into())
    }

    #[inline(always)]
    fn go_on(&mut self) {
        self.left.next();
    }

    #[inline(always)]
    fn go_to(&mut self, position: usize) -> bool {
        let Some(left) = self.left.as_slice().get(position - self.position()..) else {
            return false;
        };
        self.left = left.iter();
        true
    }

    #[inline(always)]
    fn position(&self) -> usize {
        self.all.len() - self.left.len()
    }

    #[inline(always)]
    fn at(&self, position: usize) -> Option<Entry<'a, 'py>> {
        self.all.get(position).map(|&entry| entry.into())
    }
}

#[derive(Clone)]
pub(crate) struct SharedMembers<'a, 'py> {
    /// Where the names start. There is room for so many of them.
    names: *const Entry<'a, 'py>,
    room: usize,
    values: *const Option<Seen<'a, 'py>>,
    /// Where the first member is in both of them. The other ones come after this one, or before it.
    order: *const u8,
    position: usize,
    all: usize,
}

impl<'a, 'py> Walk<'a, 'py> for SharedMembers<'a, 'py> {
    #[inline(always)]
    fn next(&self) -> Option<Entry<'a, 'py>> {
        self.at(self.position)
    }

    #[inline(always)]
    fn at(&self, position: usize) -> Option<Entry<'a, 'py>> {
        if position >= self.all {
            return None;
        }
        let place = position as isize;
        // SAFETY: there is one byte for each member.
        let i = unsafe { self.order.offset(if cfg!(Py_3_13) { place } else { -place }).read() };
        if i as usize >= self.room {
            return None;
        }
        // SAFETY: so many names there are, or it is one that this dict has. That was there before
        // its value, and it never changes. And there is at least the room for a value.
        unsafe {
            let name = (*self.names.add(i as usize)).name;
            Some(Entry { name, value: self.values.add(i as usize).read() })
        }
    }

    #[inline(always)]
    fn go_on(&mut self) {
        self.position += 1;
    }

    #[inline(always)]
    fn go_to(&mut self, position: usize) -> bool {
        self.position = position;
        position <= self.all
    }

    #[inline(always)]
    fn position(&self) -> usize {
        self.position
    }
}
