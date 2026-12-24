//! Making JSON from Python objects.

mod arrays;
#[cfg(Py_GIL_DISABLED)]
mod at_once;
mod classes;
mod direct;
mod known;
mod numbers;
mod others;
mod sorted;
mod steep;
mod texts;
mod zones;

use std::convert::Infallible;

use boltjson::__open::{
    self, Character, Gap, LARGEST_WHOLE, Out, SMALL, Simd, Sink, Stage, ToJson, Walker, Window,
};
#[cfg(Py_GIL_DISABLED)]
use peek::Later;
use peek::shapes::{NONE, ROOT, TEXT};
use peek::{Characters, DEEPEST_LINE, Direct, Row};
use pyo3::exceptions::{PyException, PyMemoryError, PyTypeError};
use pyo3::prelude::*;
use pyo3::types::bytes::PyBytesWriter;
use pyo3::types::{PyBool, PyBytes, PyDict, PyFloat, PyInt, PyList, PyString, PyTuple};

use crate::memory::{Memories, Own, guarded, memories, no_memory, with_memory};
use crate::options::{self, APPEND_NEWLINE, INDENT_2, SORT_KEYS, STRICT_INTEGER};
use known::{Known, exactly, is};
use numbers::{MANY, Numbers, row_of};
use steep::{Rest, place_on_stack};

pub(crate) use others::Fragment;

const NOT_UTF_8: &str = "str is not valid UTF-8: surrogates not allowed";
const TOO_LARGE: &str = "Integer exceeds 53-bit range";
/// So many values can be inside of each other.
const DEEPEST: usize = 1024;
/// After so many other items of a list, there is another look if numbers follow.
const OTHERS: usize = 64;
/// If there have been so many numbers, there is another look right after the next item.
const LONG_RUN: usize = 32;

/// The part of a room that comes after so many bytes.
#[inline(always)]
fn after<const BYTES: usize, const LEN: usize>(room: &mut Window) -> &mut [u8; LEN] {
    room[BYTES..].first_chunk_mut().expect("there is more room than that")
}

/// Goes through a value. The functions return `None` if something is wrong, and `failure` says
/// what.
struct Writer<'r, 'py, S, O, const PRETTY: bool> {
    simd: S,
    out: &'r mut O,
    known: &'r mut Known,
    numbers: &'r mut Numbers,
    /// So many lists, dicts and so on are around the value.
    depth: usize,
    /// Where the stack was at the start.
    top: usize,
    /// What `steep` has to write. The next one is on top.
    pile: Vec<Rest<'py>>,
    /// Is `steep` just writing it?
    is_in_steep: bool,
    /// Is this the start of something?
    is_new: bool,
    /// The members of all dicts that are just being sorted, and what they are sorted by.
    held: Vec<(Bound<'py, PyAny>, Bound<'py, PyAny>)>,
    keys: Vec<(u64, usize)>,
    /// The orders of all dicts around this place that have gaps. Nobody must change them.
    #[cfg(not(Py_GIL_DISABLED))]
    in_use: Vec<u16>,
    /// What has been taken out of the dicts and lists around this place, but is not written yet.
    #[cfg(Py_GIL_DISABLED)]
    later: &'r mut Later,
    /// The fast way through dicts and lists. If there is none, this goes through them on its own.
    direct: Option<&'r Direct>,
    options: u32,
    default: Option<&'r Bound<'py, PyAny>>,
    failure: &'r mut Option<PyErr>,
}

impl<'py, S: Simd, O: Out<Full = Infallible>, const PRETTY: bool> Writer<'_, 'py, S, O, PRETTY> {
    #[cold]
    #[inline(never)]
    fn fail<T>(&mut self, error: PyErr) -> Option<T> {
        *self.failure = Some(error);
        None
    }

    #[cold]
    #[inline(never)]
    fn error<T>(&mut self, message: &'static str) -> Option<T> {
        self.fail(PyTypeError::new_err(message))
    }

    /// The result of some Python function, if it worked.
    fn good<T>(&mut self, result: PyResult<T>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(error) => self.fail(error),
        }
    }

    #[inline(always)]
    fn byte(&mut self, byte: u8, mut at: usize) -> usize {
        let Ok(room) = self.out.window(&mut at);
        room[0] = byte;
        at + 1
    }

    #[inline(always)]
    fn two(&mut self, bytes: [u8; 2], mut at: usize) -> usize {
        let Ok(room) = self.out.window(&mut at);
        room[..2].copy_from_slice(&bytes);
        at + 2
    }

    /// Copies a text of any length.
    fn copy(&mut self, text: &[u8], mut at: usize) -> usize {
        for part in text.chunks(4096) {
            let Ok(room) = self.out.long_window(&mut at, part.len());
            room[..part.len()].copy_from_slice(part);
            at += part.len();
        }
        at
    }

    /// Starts a new line if there are any.
    #[inline(always)]
    fn line(&mut self, at: usize) -> usize {
        if PRETTY { self.new_line(at) } else { at }
    }

    /// Ends a list or a dict.
    #[inline(always)]
    fn close(&mut self, brackets: [u8; 2], is_empty: bool, mut at: usize) -> usize {
        const START: [u8; 2 + 2 * DEEPEST_LINE] = {
            let mut start = [b' '; _];
            start[0] = b'\n';
            start
        };
        if is_empty {
            return self.two(brackets, at);
        }
        if PRETTY && self.depth <= DEEPEST_LINE {
            let Ok(room) = self.out.window(&mut at);
            *after::<0, _>(room) = START;
            let end = 1 + 2 * self.depth;
            room[end] = brackets[1];
            return at + end + 1;
        }
        let at = self.line(at);
        self.byte(brackets[1], at)
    }

    #[inline(never)]
    fn new_line(&mut self, mut at: usize) -> usize {
        at = self.byte(b'\n', at);
        let mut left = 2 * self.depth;
        while left > 0 {
            let Ok(room) = self.out.window(&mut at);
            let part = left.min(room.len());
            room[..part].fill(b' ');
            at += part;
            left -= part;
        }
        at
    }

    /// What is between a name and its value.
    #[inline(always)]
    fn colon(&mut self, at: usize) -> usize {
        if PRETTY { self.two(*b": ", at) } else { self.byte(b':', at) }
    }

    /// Writes a value that Rust knows as well.
    #[inline(always)]
    fn plain<T: ToJson + ?Sized>(&mut self, value: &T, at: usize) -> usize {
        let (simd, out) = (self.simd, &mut *self.out);
        simd.vectorize(
            #[inline(always)]
            || {
                let Ok(at) = value.write_json(simd, const { &T::START }, out, at);
                let Ok(at) = const { &T::END }.put_any(out, at);
                at
            },
        )
    }

    #[inline(never)]
    fn float(&mut self, number: f64, at: usize) -> usize {
        let Ok(at) = __open::write_float(number, self.out, at);
        at
    }

    /// Writes some items of a list. There is no bracket after them, but one before the first.
    #[inline(always)]
    fn part<T: ToJson>(&mut self, items: &[T], is_first: bool, at: usize) -> usize {
        let before = if is_first { const { &Gap::new("[") } } else { const { &Gap::new(",") } };
        let (simd, out) = (self.simd, &mut *self.out);
        let Ok(at) = simd.vectorize(
            #[inline(always)]
            || items.write_json(simd, before, out, at),
        );
        at
    }

    #[inline(always)]
    fn value(&mut self, value: &Bound<'py, PyAny>, place: u16, at: usize) -> Option<usize> {
        match self.usual(value, place, at) {
            Some(end) => end,
            None => self.other(value, place, at),
        }
    }

    /// Writes a value of one of the usual types. For all others, this returns `None`.
    #[inline(always)]
    fn usual(
        &mut self,
        value: &Bound<'py, PyAny>,
        place: u16,
        mut at: usize,
    ) -> Option<Option<usize>> {
        if let Some(text) = exactly::<PyString>(value) {
            return Some(self.string(text, at));
        }
        if let Some(number) = exactly::<PyInt>(value) {
            return Some(self.whole(number, at));
        }
        // There is no guessing which one of these three it is.
        let word = {
            let (address, py) = (value.as_ptr(), value.py());
            let is_true = address == PyBool::new(py, true).as_ptr();
            let is_false = address == PyBool::new(py, false).as_ptr();
            let word = if is_true { u64::from_le_bytes(*b"true\0\0\0\x04") } else { 0 };
            let word = if is_false { u64::from_le_bytes(*b"false\0\0\x05") } else { word };
            if value.is_none() { u64::from_le_bytes(*b"null\0\0\0\x04") } else { word }
        };
        if word != 0 {
            let Ok(room) = self.out.window(&mut at);
            room[..8].copy_from_slice(&word.to_le_bytes());
            return Some(Some(at + (word >> 56) as usize));
        }
        Some(if let Some(dict) = exactly::<PyDict>(value) {
            if dict.is_empty() {
                return Some(Some(self.two(*b"{}", at)));
            }
            self.dict(dict, place, at)
        } else if let Some(list) = exactly::<PyList>(value) {
            if list.is_empty() {
                return Some(Some(self.two(*b"[]", at)));
            }
            self.list(list, place, at)
        } else {
            let number = exactly::<PyFloat>(value)?;
            Some(self.float(number.value(), at))
        })
    }

    #[inline(always)]
    fn string(&mut self, text: &Bound<'py, PyString>, mut at: usize) -> Option<usize> {
        let text = match self.direct.and_then(|direct| direct.characters(text)) {
            Some(Characters::Ascii(text) | Characters::Utf8(text)) => text,
            Some(Characters::One(text)) => return self.wide(text, at),
            Some(Characters::Two(text)) => return self.wide(text, at),
            Some(Characters::Four(text)) => return self.wide(text, at),
            None => match text.to_str() {
                Ok(text) => text.as_bytes(),
                Err(error) => return self.not_utf_8(text.py(), error),
            },
        };
        let Ok(room) = self.out.window(&mut at);
        room[0] = b'"';
        match __open::put_short(text, *b"\"\0", after::<1, _>(room)) {
            Some(len) => Some(at + len + 2),
            None => Some(self.any_string(text, at)),
        }
    }

    /// Strings that are long or that have something to escape.
    #[inline(never)]
    fn any_string(&mut self, text: &[u8], at: usize) -> usize {
        let Ok(at) = __open::write_text(self.simd, text, self.out, at);
        at
    }

    /// Strings that are not UTF-8 yet.
    #[inline(always)]
    fn wide<C: Character>(&mut self, text: &[C], at: usize) -> Option<usize> {
        let Ok(end) = __open::write_wide(self.simd, text, self.out, at);
        if end.is_none() { self.error(NOT_UTF_8) } else { end }
    }

    #[cold]
    #[inline(never)]
    fn not_utf_8<T>(&mut self, py: Python<'py>, error: PyErr) -> Option<T> {
        if error.is_instance_of::<PyMemoryError>(py) {
            // Python keeps the UTF-8 of a text, and it can be a long one.
            return self.fail(error);
        }
        self.error(NOT_UTF_8)
    }

    #[inline(always)]
    fn whole(&mut self, number: &Bound<'py, PyInt>, mut at: usize) -> Option<usize> {
        if let Some(number) = self.known.tiny(number) {
            let Ok(room) = self.out.window(&mut at);
            return Some(at + __open::put_tiny(number, after::<0, _>(room)));
        }
        match self.up_to_64_bits(number) {
            Some(number) if number.unsigned_abs() <= SMALL as u64 => {
                let Ok(at) = __open::write_small(number, self.out, at);
                Some(at)
            }
            Some(number) => self.large(number, at),
            None => self.huge(number, at),
        }
    }

    /// The value of a number, if it is not larger than that. One of the bits is for the sign.
    #[inline(always)]
    fn up_to_64_bits(&self, number: &Bound<'py, PyInt>) -> Option<i64> {
        let known = self.direct.and_then(|direct| direct.whole(number));
        known.or_else(|| number.extract().ok())
    }

    #[inline(never)]
    fn large(&mut self, number: i64, at: usize) -> Option<usize> {
        if self.options & STRICT_INTEGER != 0 && number.unsigned_abs() > LARGEST_WHOLE {
            return self.error(TOO_LARGE);
        }
        Some(self.plain(&number, at))
    }

    /// Whole numbers that do not fit into 64 bits with a sign.
    #[cold]
    #[inline(never)]
    fn huge(&mut self, number: &Bound<'py, PyInt>, at: usize) -> Option<usize> {
        if self.options & STRICT_INTEGER != 0 {
            return self.error(TOO_LARGE);
        }
        // There was an error already, because it does not fit into 64 bits with a sign.
        self.known.calls += 1;
        if let Ok(number) = number.extract::<u64>() {
            return Some(self.plain(&number, at));
        }
        let digits = self.good(number.str())?;
        Some(self.copy(digits.to_string_lossy().as_bytes(), at))
    }

    // The functions that go through lists and dicts do not use any vectors themselves, so there
    // is nothing more around them than around any other function.

    #[inline(never)]
    fn list(&mut self, list: &Bound<'py, PyList>, place: u16, at: usize) -> Option<usize> {
        // Other threads could change the list in between, but nobody can change a tuple.
        #[cfg(Py_GIL_DISABLED)]
        if self.is_steep() || self.direct.is_none() {
            return self.tuple(&list.to_tuple(), place, at);
        }
        if self.is_steep() {
            return self.later(*b"[]", list.iter().map(Rest::Item), at);
        }
        if let Some(direct) = self.direct {
            return self.direct_items(direct, Row::List(list), place, at);
        }
        self.items(list.iter(), place, at)
    }

    #[inline(never)]
    fn tuple(&mut self, tuple: &Bound<'py, PyTuple>, place: u16, at: usize) -> Option<usize> {
        if self.is_steep() {
            return self.later(*b"[]", tuple.iter().map(Rest::Item), at);
        }
        if let Some(direct) = self.direct {
            return self.direct_items(direct, Row::Tuple(tuple), place, at);
        }
        self.items(tuple.iter(), place, at)
    }

    #[inline(never)]
    fn items(
        &mut self,
        mut items: impl ExactSizeIterator<Item = Bound<'py, PyAny>>,
        place: u16,
        mut at: usize,
    ) -> Option<usize> {
        let Some(mut item) = items.next() else { return Some(self.two(*b"[]", at)) };
        self.depth += 1;
        let mut before = b'[';
        loop {
            let mut others = OTHERS;
            if self.looks_for_numbers()
                && let Some(row) = row_of(&item, items.len())
            {
                let (end, next, count) = self.together(item, &mut items, row, before, at);
                at = end;
                let Some(next) = next else { break };
                item = next;
                if count > 0 {
                    before = b',';
                }
                if count >= LONG_RUN {
                    others = 1;
                }
            }
            // The compiler keeps this in registers, because it never leaves this function.
            let mut rest = items;
            let next = loop {
                at = self.byte(before, at);
                at = self.line(at);
                before = b',';
                at = self.value(&item, place, at)?;
                let next = rest.next();
                others -= 1;
                match next {
                    Some(next) if others > 0 => item = next,
                    next => break next,
                }
            };
            items = rest;
            let Some(next) = next else { break };
            item = next;
        }
        self.depth -= 1;
        Some(self.close(*b"[]", false, at))
    }

    /// If it can be worth it to look if there are many numbers in a list. If each of them is on a
    /// line of its own, it never is, and not all processors have a faster way for them.
    #[inline(always)]
    fn looks_for_numbers(&self) -> bool {
        !PRETTY && __open::has_numbers(self.simd)
    }

    /// Writes this item and the next ones as long as they are numbers, or rows with so many of
    /// them if `row` is not 1. Returns the first other item, and how many there were before it.
    #[inline(never)]
    fn together(
        &mut self,
        item: Bound<'py, PyAny>,
        items: &mut impl Iterator<Item = Bound<'py, PyAny>>,
        row: usize,
        before: u8,
        at: usize,
    ) -> (usize, Option<Bound<'py, PyAny>>, usize) {
        match row {
            1 => self.collect::<1>(item, items, row, before, at),
            2 => self.collect::<2>(item, items, row, before, at),
            3 => self.collect::<3>(item, items, row, before, at),
            _ => self.collect::<0>(item, items, row, before, at),
        }
    }

    #[inline(always)]
    fn collect<const N: usize>(
        &mut self,
        mut item: Bound<'py, PyAny>,
        items: &mut impl Iterator<Item = Bound<'py, PyAny>>,
        row: usize,
        mut before: u8,
        mut at: usize,
    ) -> (usize, Option<Bound<'py, PyAny>>, usize) {
        self.numbers.clear();
        let mut count = 0;
        let next = loop {
            if !self.numbers.add_item::<N>(&item, row) {
                break Some(item);
            }
            if self.numbers.all.len() + row > MANY {
                count += self.numbers.all.len();
                at = self.collected::<N>(row, before, at);
                before = b',';
            }
            match items.next() {
                Some(next) => item = next,
                None => break None,
            }
        };
        if !self.numbers.all.is_empty() {
            count += self.numbers.all.len();
            at = self.collected::<N>(row, before, at);
        }
        if next.is_some() {
            // It could be a number that is too large, and then there was an error.
            self.known.calls += 1;
        }
        (at, next, count)
    }

    /// Writes the numbers that were collected.
    #[inline(always)]
    fn collected<const N: usize>(&mut self, row: usize, before: u8, at: usize) -> usize {
        self.numbers.finish();
        let Numbers { all, cuts } = &*self.numbers;
        let row = if N == 1 { 0 } else { row };
        let Ok(at) = __open::write_numbers(self.simd, all, cuts, row, before, self.out, at);
        self.numbers.clear();
        at
    }

    #[inline(never)]
    fn dict(&mut self, dict: &Bound<'py, PyDict>, place: u16, at: usize) -> Option<usize> {
        if self.options & SORT_KEYS != 0 {
            return self.sorted(dict, place, at);
        }
        self.members::<false>(dict, place, at)
    }

    /// Writes the attributes of an object that has a `CLASS`, or simply a dict.
    #[inline(always)]
    fn members<const CLASS: bool>(
        &mut self,
        dict: &Bound<'py, PyDict>,
        place: u16,
        at: usize,
    ) -> Option<usize> {
        if self.is_steep() {
            let members = peek::members(dict);
            let members = self.good(members)?;
            return match CLASS {
                true => self.later(*b"{}", members.map(|(n, v)| Rest::Attribute(n, v)), at),
                false => self.later(*b"{}", members.map(|(n, v)| Rest::Member(n, v)), at),
            };
        }
        if let Some(direct) = self.direct {
            return self.direct_members(direct, dict, CLASS, place, at);
        }
        self.usual_members::<CLASS>(dict, place, at)
    }

    #[inline(never)]
    fn usual_members<const CLASS: bool>(
        &mut self,
        dict: &Bound<'py, PyDict>,
        place: u16,
        mut at: usize,
    ) -> Option<usize> {
        self.depth += 1;
        let members = peek::members(dict);
        let mut members = self.good(members)?;
        let count = members.len();
        let Some(mut here) = self.known.shapes.first(place) else {
            return self.others::<CLASS>(dict, members, count, (count, true), place, at);
        };
        let mut before = NONE;
        for i in 0..count {
            let Some((name, value)) = members.next() else { return self.changed() };
            if !is(&self.known.shapes.members[here as usize].name, &name) {
                if CLASS && exactly(&name).is_some_and(classes::is_hidden) {
                    continue;
                }
                match self.known.find(&name, &value, place, before) {
                    Some(found) => here = found,
                    None => {
                        self.known.shapes.were_known(place, false);
                        let rest = std::iter::once((name, value)).chain(members);
                        let left = (count - i, before == NONE);
                        return self.others::<CLASS>(dict, rest, count, left, place, at);
                    }
                }
            }
            let known = &self.known.shapes.members[here as usize];
            let (next, inside) = (known.next, known.place);
            let len = known.len as usize;
            if PRETTY {
                let (whole, is_known) = (known.whole as usize, is(&known.value, &value));
                at = self.known_name(here, &name, before == NONE, at)?;
                if is_known {
                    let text = self.known.shapes.members[here as usize].text;
                    at = self.copy(&text[len + 1..whole], at);
                    (before, here) = (here, next);
                    continue;
                }
            } else {
                let Ok(room) = self.out.window(&mut at);
                room[..TEXT].copy_from_slice(&known.text);
                if is(&known.value, &value) {
                    at += known.whole as usize;
                    (before, here) = (here, next);
                    continue;
                }
                at += len;
                if len == 0 {
                    at = self.name(&name, before == NONE, at)?;
                }
            }
            at = self.value(&value, inside, at)?;
            self.known.watch(here, &value);
            // Python code can have run meanwhile, and it can have changed the dict.
            if peek::has_changed(dict, count) {
                return self.changed();
            }
            (before, here) = (here, next);
        }
        self.known.shapes.were_known(place, true);
        self.depth -= 1;
        Some(self.close(*b"{}", before == NONE, at))
    }

    #[cold]
    fn changed<T>(&mut self) -> Option<T> {
        self.error("dictionary changed size during iteration")
    }

    /// Writes the name of a known member and what is around it.
    #[inline(always)]
    fn known_name(
        &mut self,
        here: u16,
        name: &Bound<'py, PyAny>,
        is_first: bool,
        mut at: usize,
    ) -> Option<usize> {
        let known = &self.known.shapes.members[here as usize];
        let (text, len) = (known.text, known.len as usize);
        if len == 0 {
            return self.name(name, is_first, at);
        }
        at = self.byte(if is_first { b'{' } else { b',' }, at);
        at = self.line(at);
        let Ok(room) = self.out.window(&mut at);
        room[..TEXT - 1].copy_from_slice(&text[1..]);
        at += len - 1;
        Some(if PRETTY { self.byte(b' ', at) } else { at })
    }

    /// Writes a known member that needs more than the usual care. This can run Python code.
    #[inline(never)]
    fn known_member(
        &mut self,
        here: u16,
        name: &Bound<'py, PyAny>,
        value: &Bound<'py, PyAny>,
        is_first: bool,
        at: usize,
    ) -> Option<usize> {
        let at = self.known_name(here, name, is_first, at)?;
        let inside = self.known.shapes.members[here as usize].place;
        let at = self.value(value, inside, at)?;
        self.known.watch(here, value);
        Some(at)
    }

    /// Writes the name of a member and what is around it.
    #[inline(always)]
    fn name(&mut self, name: &Bound<'py, PyAny>, is_first: bool, mut at: usize) -> Option<usize> {
        let before = if is_first { b'{' } else { b',' };
        let Some(text) = exactly::<PyString>(name) else {
            return self.any_name(name, before, at);
        };
        let text = match self.direct.and_then(|direct| direct.characters(text)) {
            Some(Characters::Ascii(text) | Characters::Utf8(text)) => text,
            Some(_) => return self.any_name(name, before, at),
            None => match text.to_str() {
                Ok(text) => text.as_bytes(),
                Err(error) => return self.not_utf_8(name.py(), error),
            },
        };
        if !PRETTY {
            let Ok(room) = self.out.window(&mut at);
            room[..2].copy_from_slice(&[before, b'"']);
            if let Some(len) = __open::put_short(text, *b"\":", after::<2, _>(room)) {
                return Some(at + len + 4);
            }
        }
        self.any_name(name, before, at)
    }

    /// Names of any kind.
    #[inline(never)]
    fn any_name(&mut self, name: &Bound<'py, PyAny>, before: u8, at: usize) -> Option<usize> {
        let at = self.byte(before, at);
        let at = self.line(at);
        let at = match exactly::<PyString>(name) {
            Some(name) => self.string(name, at)?,
            None => self.other_name(name, at)?,
        };
        Some(self.colon(at))
    }

    /// Writes the rest of a dict without remembering anything. It had so many members at first, and
    /// there are so many `left`. Nothing has been written so far if this `is_first`.
    #[inline(never)]
    fn others<const CLASS: bool>(
        &mut self,
        dict: &Bound<'py, PyDict>,
        mut members: impl Iterator<Item = (Bound<'py, PyAny>, Bound<'py, PyAny>)>,
        count: usize,
        (left, mut is_first): (usize, bool),
        place: u16,
        mut at: usize,
    ) -> Option<usize> {
        let shared = self.known.shapes.shared(place);
        for _ in 0..left {
            if peek::has_changed(dict, count) {
                return self.changed();
            }
            let Some((name, value)) = members.next() else { return self.changed() };
            if CLASS && exactly(&name).is_some_and(classes::is_hidden) {
                continue;
            }
            at = self.name(&name, is_first, at)?;
            at = self.value(&value, shared, at)?;
            is_first = false;
        }
        self.depth -= 1;
        Some(self.close(*b"{}", is_first, at))
    }
}

/// Starts the way through a value. This is always handed on as a reference: a processor has to wait
/// if it copies something that was just written in smaller pieces.
struct Walk<'r, 'py> {
    value: &'r Bound<'py, PyAny>,
    default: Option<&'r Bound<'py, PyAny>>,
    learned: &'r mut Learned,
    failure: &'r mut Option<PyErr>,
    options: u32,
}

impl Walk<'_, '_> {
    #[inline(always)]
    fn start<S: Simd, O: Out<Full = Infallible>, const PRETTY: bool>(
        &mut self,
        simd: S,
        out: &mut O,
    ) -> Option<usize> {
        let Walk { value, default, ref mut learned, ref mut failure, options } = *self;
        let Learned {
            known,
            for_lines,
            numbers,
            #[cfg(Py_GIL_DISABLED)]
            later,
        } = &mut **learned;
        let known = if PRETTY {
            for_lines.get_or_insert_with(|| Box::new(known.for_lines()))
        } else {
            known
        };
        let (pile, held, keys) = (Vec::new(), Vec::new(), Vec::new());
        let largest = if options & STRICT_INTEGER != 0 { LARGEST_WHOLE } else { u64::MAX };
        let direct = known.direct.map(|direct| direct.up_to(largest));
        #[cfg(Py_GIL_DISABLED)]
        let direct = direct.map(|direct| direct.in_order(options & SORT_KEYS != 0));
        let mut writer = Writer::<_, _, PRETTY> {
            simd,
            out,
            known,
            numbers,
            depth: 0,
            top: place_on_stack(),
            pile,
            is_in_steep: false,
            is_new: false,
            held,
            keys,
            #[cfg(not(Py_GIL_DISABLED))]
            in_use: Vec::new(),
            #[cfg(Py_GIL_DISABLED)]
            later,
            direct: direct.as_ref(),
            options,
            default,
            failure,
        };
        let at = writer.value(value, ROOT, 0);
        #[cfg(Py_GIL_DISABLED)]
        writer.clean_up();
        let at = at?;
        Some(if options & APPEND_NEWLINE != 0 { writer.byte(b'\n', at) } else { at })
    }

    #[inline(never)]
    fn start_pretty<S: Simd, O: Out<Full = Infallible>>(
        &mut self,
        simd: S,
        out: &mut O,
    ) -> Option<usize> {
        simd.vectorize(
            #[inline(always)]
            || self.start::<_, _, true>(simd, out),
        )
    }
}

impl Walker for &mut Walk<'_, '_> {
    #[inline(always)]
    fn walk<S: Simd, O: Out<Full = Infallible>>(self, simd: S, out: &mut O) -> Option<usize> {
        if self.options & INDENT_2 != 0 {
            return self.start_pretty(simd, out);
        }
        self.start::<_, _, false>(simd, out)
    }
}

/// Where the text goes if there is much of it.
struct Long<'a, 'py> {
    /// A bytes object that is not finished yet. It is only there if a long text was expected.
    bytes: Option<&'a mut PyBytesWriter<'py>>,
    /// Otherwise it is collected here.
    text: Vec<u8>,
    /// There was not enough memory at some time.
    failure: Option<PyErr>,
}

impl Long<'_, '_> {
    /// Adds the end of the text and makes an object of all of it.
    #[inline(never)]
    fn finish<'py>(self, py: Python<'py>, end: &[u8]) -> PyResult<Bound<'py, PyBytes>> {
        if let Some(error) = self.failure {
            return Err(error);
        }
        PyBytes::new_with_writer(py, self.text.len() + end.len(), |bytes| {
            bytes.write_bytes(&self.text)?;
            bytes.write_bytes(end)
        })
    }
}

impl Sink for Long<'_, '_> {
    fn add(&mut self, text: &[u8]) {
        if self.failure.is_some() {
            return;
        }
        match &mut self.bytes {
            Some(bytes) => self.failure = bytes.write_bytes(text).err(),
            None if self.text.try_reserve(text.len()).is_err() => self.failure = Some(no_memory()),
            None => self.text.extend_from_slice(text),
        }
    }
}

/// What is remembered from one document to the next.
struct Learned {
    known: Known,
    /// The same for documents with lines, if there has been one.
    for_lines: Option<Box<Known>>,
    numbers: Numbers,
    /// This is empty between two documents, but its memory stays.
    #[cfg(Py_GIL_DISABLED)]
    later: Later,
}

impl Learned {
    /// Has to be called after each document.
    #[inline(always)]
    fn finish(&mut self, options: u32, written: usize) {
        if options & INDENT_2 == 0 {
            self.known.finish(written);
        } else if let Some(known) = &mut self.for_lines {
            known.finish(written);
        }
    }
}

/// What is kept from one document to the next.
struct Memory {
    learned: Learned,
    stage: Stage,
    /// How long the last long text was, or 0 if the last one was short.
    expected: usize,
}

impl Memory {
    fn new(py: Python<'_>) -> Self {
        let (known, numbers) = (Known::new(py), Numbers::default());
        let learned = Learned {
            known,
            for_lines: None,
            numbers,
            #[cfg(Py_GIL_DISABLED)]
            later: Later::default(),
        };
        Memory { learned, stage: Stage::new(), expected: 0 }
    }
}

static MEMORIES: Memories<Memory> = memories();
thread_local! {
    static OWN: Own<Memory> = const { Own::new() };
}

/// Writes a value as JSON.
#[pyfunction]
#[pyo3(signature = (obj, /, default=None, option=None))]
pub fn dumps<'py>(
    obj: &Bound<'py, PyAny>,
    default: Option<&Bound<'py, PyAny>>,
    option: Option<&Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyBytes>> {
    let options = options::read(option)?;
    let new = || Memory::new(obj.py());
    guarded(|| {
        // An error is large, so it takes another way out than an object.
        let mut failure = None;
        let bytes = with_memory(&OWN, &MEMORIES, new, |memory| {
            write(memory, obj, default, options).map_err(|error| failure = Some(error)).ok()
        });
        bytes.flatten().ok_or_else(|| {
            failure.unwrap_or_else(|| PyTypeError::new_err("Recursion limit reached"))
        })
    })
}

#[inline(always)]
fn write<'py>(
    memory: &mut Memory,
    value: &Bound<'py, PyAny>,
    default: Option<&Bound<'py, PyAny>>,
    options: u32,
) -> PyResult<Bound<'py, PyBytes>> {
    let py = value.py();
    let Memory { learned, stage, expected } = memory;
    let mut failure = None;
    let walk = &mut Walk { value, default, learned, failure: &mut failure, options };
    let (mut is_started, mut is_done) = (false, false);
    // If something goes wrong, do not count on a long text any more.
    let last = std::mem::take(expected);
    let ready = (last != 0).then(|| {
        // There is some more room than what the last one needed.
        PyBytes::new_with_writer(py, last + last / 16, |bytes| {
            is_started = true;
            let mut long = Long { bytes: Some(bytes), text: Vec::new(), failure: None };
            if let Some(end) = __open::write(&mut *walk, stage, &mut long) {
                long.add(end);
                is_done = true;
            }
            long.failure.map_or(Ok(()), Err)
        })
    });
    let bytes = match ready {
        Some(Ok(bytes)) => is_done.then_some(bytes),
        Some(Err(error)) if is_started => return Err(error),
        // The last text was short, or there is not enough memory for another long one. But who
        // knows if this will be one.
        _ => {
            let mut long = Long { bytes: None, text: Vec::new(), failure: None };
            match __open::write(walk, stage, &mut long) {
                None => None,
                Some(end) if long.text.is_empty() && long.failure.is_none() => {
                    Some(PyBytes::new(py, end))
                }
                Some(end) => Some(long.finish(py, end)?),
            }
        }
    };
    let Some(bytes) = bytes else {
        let failure = failure.unwrap_or_else(|| PyTypeError::new_err("this cannot be written"));
        return Err(as_type_error(py, failure));
    };
    let len = bytes.as_bytes().len();
    *expected = if len > 8192 { len } else { 0 };
    learned.finish(options, len);
    Ok(bytes)
}

/// Values can have code of their own that runs into errors. Those become the cause of the one
/// kind of error that tells that something cannot be written.
#[cold]
fn as_type_error(py: Python<'_>, error: PyErr) -> PyErr {
    let is_about_value = error.is_instance_of::<PyException>(py) // and not Ctrl+C
        && !error.is_instance_of::<PyMemoryError>(py);
    if !is_about_value || error.is_instance_of::<PyTypeError>(py) {
        return error;
    }
    let outer = PyTypeError::new_err(format!("a value cannot be written because of {error}"));
    outer.set_cause(py, Some(error));
    outer
}

/// Writes a value, but throws the text away and only says how long it is. How long getting
/// memory for large results takes depends on what has been there before, so this shows small
/// differences much better.
#[cfg(feature = "lab")]
#[pyfunction]
pub fn written(obj: &Bound<'_, PyAny>) -> PyResult<usize> {
    struct Nothing(usize);
    impl Sink for Nothing {
        fn add(&mut self, text: &[u8]) {
            self.0 += text.len();
        }
    }
    with_memory(
        &OWN,
        &MEMORIES,
        || Memory::new(obj.py()),
        |memory| {
            let Memory { learned, stage, .. } = memory;
            let (mut nothing, mut failure) = (Nothing(0), None);
            let walk =
                &mut Walk { value: obj, default: None, learned, failure: &mut failure, options: 0 };
            let end = __open::write(walk, stage, &mut nothing).map(|end| end.len());
            end.map(|end| nothing.0 + end).ok_or_else(|| failure.expect("there is a reason"))
        },
    )
    .expect("this is no call inside of another one")
}
