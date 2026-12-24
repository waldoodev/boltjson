//! The fast way through dicts and lists.
//!
//! The crate `peek` goes through them for as long as the values are simple. This here does all the
//! rest: values with others inside, those that Python has to help with, and all that has to be
//! remembered or that can go wrong.
//!
//! Without the global lock, most of it is done in `at_once` instead.

use std::convert::Infallible;

use boltjson::__open::{Out, Simd};
use peek::Stop;
#[cfg(not(Py_GIL_DISABLED))]
use peek::{Direct, Line, Row, Spot, kind, shapes::NONE};
use pyo3::prelude::*;
#[cfg(not(Py_GIL_DISABLED))]
use pyo3::types::PyDict;
use pyo3::types::PyString;

use crate::write::Writer;
#[cfg(not(Py_GIL_DISABLED))]
use crate::write::known::{exactly, is};
#[cfg(not(Py_GIL_DISABLED))]
use crate::write::numbers::row_of;
#[cfg(not(Py_GIL_DISABLED))]
use crate::write::{LONG_RUN, OTHERS, classes};

impl<'py, S: Simd, O: Out<Full = Infallible>, const PRETTY: bool> Writer<'_, 'py, S, O, PRETTY> {
    /// Moves all that has been written to the output, so that the loops have room again.
    #[inline(always)]
    pub(super) fn make_room(&mut self, at: &mut usize) {
        let Ok(_) = self.out.long_window(at, 2048);
    }

    /// Writes a value at which a loop has stopped.
    #[inline(always)]
    pub(super) fn stopped(&mut self, value: Stop<'py>, place: u16, at: usize) -> Option<usize> {
        match value {
            Stop::Dict(dict) => self.dict(&dict, place, at),
            Stop::List(list) => self.list(&list, place, at),
            Stop::Tuple(tuple) => self.tuple(&tuple, place, at),
            Stop::Text(text) => self.other_text(&text, at),
            Stop::Whole(number) => self.whole(&number, at),
            Stop::Float(number) => Some(self.float(number, at)),
            Stop::Other(value) => self.other(&value, place, at),
            Stop::End | Stop::Full | Stop::Kind | Stop::Member => Some(at),
        }
    }

    #[inline(never)]
    fn other_text(&mut self, text: &Bound<'py, PyString>, at: usize) -> Option<usize> {
        self.string(text, at)
    }
}

#[cfg(not(Py_GIL_DISABLED))]
impl<'py, S: Simd, O: Out<Full = Infallible>, const PRETTY: bool> Writer<'_, 'py, S, O, PRETTY> {
    #[inline(always)]
    pub(super) fn direct_items(
        &mut self,
        direct: &Direct,
        row: Row<'_, 'py>,
        place: u16,
        at: usize,
    ) -> Option<usize> {
        self.depth += 1;
        let mut line = Line { position: 0, at, is_first: true, depth: self.depth };
        // From this position on, it is worth it to look if there are many numbers.
        let mut look = if self.looks_for_numbers() { 0 } else { usize::MAX };
        loop {
            let room = self.out.all();
            let stop = direct.items::<_, PRETTY>(self.simd, row, look, room, &mut line);
            match stop {
                Stop::End => {
                    std::mem::forget(stop);
                    break;
                }
                Stop::Full | Stop::Kind | Stop::Member => {
                    self.make_room(&mut line.at);
                    continue;
                }
                Stop::Float(_) | Stop::List(_) | Stop::Tuple(_) if line.position >= look => {
                    look = line.position + OTHERS;
                    // The byte before it has been written already.
                    let before = if line.position == 0 { b'[' } else { b',' };
                    let found = self.many_numbers(row, line.position, before, line.at - 1);
                    if let Some((end, next, count)) = found {
                        line.at = end;
                        line.position = next;
                        look = next + if count >= LONG_RUN { 1 } else { OTHERS };
                        continue;
                    }
                    line.at = self.stopped(stop, place, line.at)?;
                }
                value => line.at = self.stopped(value, place, line.at)?,
            }
            line.position += 1;
        }
        self.depth -= 1;
        // It can be empty by now, even if it was not before.
        Some(self.close(*b"[]", line.is_first, line.at))
    }

    /// Writes the items from this position on as long as they are numbers, or rows with some of
    /// them. Returns where the text ends, the position after them, and how many numbers that were.
    /// If it is not worth it, this returns `None`.
    #[inline(never)]
    fn many_numbers(
        &mut self,
        row: Row<'_, 'py>,
        position: usize,
        before: u8,
        at: usize,
    ) -> Option<(usize, usize, usize)> {
        match row {
            Row::List(list) => self.numbers_in(list.iter(), position, before, at),
            Row::Tuple(tuple) => self.numbers_in(tuple.iter(), position, before, at),
        }
    }

    #[inline(always)]
    fn numbers_in(
        &mut self,
        mut items: impl ExactSizeIterator<Item = Bound<'py, PyAny>>,
        position: usize,
        before: u8,
        at: usize,
    ) -> Option<(usize, usize, usize)> {
        let all = items.len();
        let first = items.nth(position)?;
        let row = row_of(&first, items.len())?;
        let (end, next, count) = self.together(first, &mut items, row, before, at);
        (count > 0).then(|| (end, all - items.len() - next.is_some() as usize, count))
    }

    /// Writes the attributes of an object that has a class, or simply a dict.
    #[inline(always)]
    pub(super) fn direct_members(
        &mut self,
        direct: &Direct,
        dict: &Bound<'py, PyDict>,
        is_class: bool,
        place: u16,
        at: usize,
    ) -> Option<usize> {
        self.depth += 1;
        let (count, depth) = (dict.len(), self.depth);
        let Some(here) = self.known.shapes.first(place) else {
            let line = Line { position: 0, at, is_first: true, depth };
            return self.direct_others(direct, dict, is_class, count, place, line);
        };
        let spot = Spot { place, position: 0, here, before: NONE, at, depth };
        self.members_from::<{ kind::STRINGS }>(direct, dict, is_class, count, spot)
    }

    /// The same for a dict that is not of the usual kind.
    #[inline(never)]
    fn other_members(
        &mut self,
        direct: &Direct,
        dict: &Bound<'py, PyDict>,
        is_class: bool,
        count: usize,
        spot: Spot,
    ) -> Option<usize> {
        if direct.kind(dict) == kind::SHARED {
            return self.members_from::<{ kind::SHARED }>(direct, dict, is_class, count, spot);
        }
        self.members_from::<{ kind::HASHED }>(direct, dict, is_class, count, spot)
    }

    /// There is one version of this for each kind of dict. Python code can turn a dict into one of
    /// another kind meanwhile, then this has to ask Python for each of the members that are left.
    #[inline(always)]
    fn members_from<const KIND: u8>(
        &mut self,
        direct: &Direct,
        dict: &Bound<'py, PyDict>,
        is_class: bool,
        count: usize,
        mut spot: Spot,
    ) -> Option<usize> {
        let place = spot.place;
        loop {
            let (shapes, room) = (&mut self.known.shapes, self.out.all());
            let stop = direct.members::<S, KIND, PRETTY>(self.simd, dict, shapes, room, &mut spot);
            match stop {
                Stop::End => {
                    std::mem::forget(stop);
                    break;
                }
                Stop::Full => {
                    self.make_room(&mut spot.at);
                    continue;
                }
                Stop::Kind if KIND == kind::STRINGS && spot.position == 0 => {
                    return self.other_members(direct, dict, is_class, count, spot);
                }
                Stop::Kind | Stop::Member => {
                    let i = spot.position;
                    let Some((name, value)) = direct.member(dict, &mut spot.position) else {
                        break;
                    };
                    if is(&self.known.shapes.members[spot.here as usize].name, &name) {
                        let is_first = spot.before == NONE;
                        spot.at = self.known_member(spot.here, &name, &value, is_first, spot.at)?;
                        // Python code can have run meanwhile, and it can have changed the dict.
                        if dict.len() != count {
                            return self.changed();
                        }
                        let next = self.known.shapes.members[spot.here as usize].next;
                        (spot.before, spot.here) = (spot.here, next);
                        continue;
                    }
                    if is_class && exactly(&name).is_some_and(classes::is_hidden) {
                        continue;
                    }
                    let found = self.known.find(&name, &value, place, spot.before);
                    // This one again, now that it is known what to do with it.
                    spot.position = i;
                    if dict.len() != count {
                        return self.changed();
                    }
                    let Some(found) = found else {
                        self.known.shapes.were_known(place, false);
                        let Spot { position, before, at, depth, .. } = spot;
                        let line = Line { position, at, is_first: before == NONE, depth };
                        return self.direct_others(direct, dict, is_class, count, place, line);
                    };
                    spot.here = found;
                    continue;
                }
                value => {
                    let inside = self.known.shapes.members[spot.here as usize].place;
                    spot.at = self.stopped(value, inside, spot.at)?;
                }
            }
            // Python code can have run meanwhile, and it can have changed the dict.
            if dict.len() != count {
                return self.changed();
            }
            let next = self.known.shapes.members[spot.here as usize].next;
            (spot.before, spot.here) = (spot.here, next);
            spot.position += 1;
        }
        self.known.shapes.were_known(place, true);
        self.depth -= 1;
        Some(self.close(*b"{}", spot.before == NONE, spot.at))
    }

    /// Writes the rest of a dict without remembering anything.
    #[inline(never)]
    fn direct_others(
        &mut self,
        direct: &Direct,
        dict: &Bound<'py, PyDict>,
        is_class: bool,
        count: usize,
        place: u16,
        mut line: Line,
    ) -> Option<usize> {
        let shared = self.known.shapes.shared(place);
        loop {
            let room = self.out.all();
            match direct.strangers::<_, PRETTY>(self.simd, dict, is_class, room, &mut line) {
                Stop::End => break,
                Stop::Full => {
                    self.make_room(&mut line.at);
                    continue;
                }
                Stop::Kind | Stop::Member => {
                    let Some((name, value)) = direct.member(dict, &mut line.position) else {
                        break;
                    };
                    if is_class && exactly(&name).is_some_and(classes::is_hidden) {
                        continue;
                    }
                    line.at = self.name(&name, line.is_first, line.at)?;
                    line.is_first = false;
                    line.at = self.value(&value, shared, line.at)?;
                    if dict.len() != count {
                        return self.changed();
                    }
                    continue;
                }
                value => line.at = self.stopped(value, shared, line.at)?,
            }
            if dict.len() != count {
                return self.changed();
            }
            line.position += 1;
        }
        self.depth -= 1;
        Some(self.close(*b"{}", line.is_first, line.at))
    }
}
