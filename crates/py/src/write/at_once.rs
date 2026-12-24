//! The fast way through dicts and lists for Python without the global lock.
//!
//! There, other threads can change a dict at any time. So `peek` takes everything out of it at once.
//! What is simple is written right away, and all the rest waits in `Later` until it is written here.
//! By then, it does not matter any more what happens to the dict.

use std::convert::Infallible;
use std::ops::Range;

use boltjson::__open::{Out, Simd};
use peek::shapes::NONE;
use peek::{Direct, Found, Line, Mark, Once, Part, Row, SMALL_TEXT, Spot, Stop, What};
use pyo3::prelude::*;
use pyo3::types::PyDict;

use crate::memory::no_memory;
use crate::write::numbers::{FEW, MANY, row_of};
use crate::write::{LONG_RUN, OTHERS, Writer, after};

/// Texts of up to so many bytes are copied without a look at how long they are.
const SHORT_COPY: usize = 64;

impl<'py, S: Simd, O: Out<Full = Infallible>, const PRETTY: bool> Writer<'_, 'py, S, O, PRETTY> {
    /// Has to be called after each document, even if it could not be written.
    #[inline(always)]
    pub(super) fn clean_up(&mut self) {
        self.later.finish();
        self.known.shapes.drop_old_names();
    }

    /// Copies one of the texts in `later`.
    #[inline(always)]
    fn copy_later(&mut self, text: Range<usize>, mut at: usize) -> usize {
        let len = text.len();
        if len <= SHORT_COPY
            && let Some(text) = self.later.text().get(text.start..)
            && let Some(text) = text.first_chunk::<SHORT_COPY>()
        {
            let Ok(room) = self.out.window(&mut at);
            *after::<0, _>(room) = *text;
            return at + len;
        }
        self.copy_long_later(text, at)
    }

    #[inline(never)]
    fn copy_long_later(&mut self, text: Range<usize>, mut at: usize) -> usize {
        for part in self.later.text()[text].chunks(4096) {
            let Ok(room) = self.out.long_window(&mut at, part.len());
            room[..part.len()].copy_from_slice(part);
            at += part.len();
        }
        at
    }

    /// Writes the attributes of an object that has a class, or simply a dict.
    #[inline(always)]
    pub(super) fn direct_members(
        &mut self,
        direct: &Direct,
        dict: &Bound<'py, PyDict>,
        is_class: bool,
        place: u16,
        mut at: usize,
    ) -> Option<usize> {
        self.depth += 1;
        let Some(here) = self.known.shapes.first(place) else {
            return self.direct_strangers(direct, dict, is_class, place, at);
        };
        let mark = self.later.mark();
        let mut spot = loop {
            // It has to start again if there was no room, because the dict can have changed.
            let mut spot = Spot { place, position: 0, here, before: NONE, at, depth: self.depth };
            let (shapes, room) = (&mut self.known.shapes, self.out.all());
            let (simd, later) = (self.simd, &mut *self.later);
            let once = direct
                .dict_at_once::<_, PRETTY>(simd, dict, is_class, shapes, room, &mut spot, later);
            match once {
                Once::Done => break spot,
                Once::Full => self.make_room(&mut at),
                Once::NoMemory => return self.fail(no_memory()),
            }
        };
        let mut is_empty = spot.before == NONE;
        if self.later.mark() == mark {
            self.known.shapes.were_known(place, true);
            self.known.shapes.set_small(place, true, spot.at - at <= SMALL_TEXT);
        } else {
            spot.at = self.rest_of_dict(dict.py(), mark, spot)?;
            is_empty = false;
        }
        self.depth -= 1;
        Some(self.close(*b"{}", is_empty, spot.at))
    }

    /// Writes all that is left of a dict since this mark. The spot is after its last known member.
    #[inline(never)]
    fn rest_of_dict(&mut self, py: Python<'py>, mark: Mark, spot: Spot) -> Option<usize> {
        let Spot { place, mut before, mut at, .. } = spot;
        // The place of the values, if the names are not remembered any more.
        let mut shared = None;
        for i in self.later.since(mark) {
            let Part { what, text } = self.later.take(py, i);
            at = match what {
                What::Value(value, inside) => self.stopped(value, inside, at)?,
                What::Member(name, value, _) => {
                    let is_first = before == NONE && shared.is_none();
                    let known = match shared {
                        None => self.known.find_or_miss(&name, &value, place, before),
                        Some(_) => None,
                    };
                    if let Some(here) = known {
                        before = here;
                        self.known_member(here, &name, &value, is_first, at)?
                    } else {
                        let shapes = &mut self.known.shapes;
                        let inside = *shared.get_or_insert_with(|| shapes.shared(place));
                        let at = self.name(&name, is_first, at)?;
                        self.value(&value, inside, at)?
                    }
                }
            };
            at = self.copy_later(text, at);
        }
        self.later.go_back(mark);
        if shared.is_none() {
            self.known.shapes.were_known(place, true);
        }
        Some(at)
    }

    /// Writes a dict in the order of its names. If that is not known, this returns `Some(None)`, and
    /// somebody else has to do it. Even then, what has been written before can be at another place,
    /// so `at` can change.
    #[inline(always)]
    pub(super) fn sorted_at_once(
        &mut self,
        direct: &Direct,
        dict: &Bound<'py, PyDict>,
        place: u16,
        at: &mut usize,
    ) -> Option<Option<usize>> {
        let (mark, depth, mut is_new) = (self.later.mark(), self.depth + 1, false);
        let line = loop {
            // The same as with the others.
            let mut line = Line { position: 0, at: *at, is_first: true, depth };
            let (shapes, room) = (&mut self.known.shapes, self.out.all());
            let (simd, later) = (self.simd, &mut *self.later);
            let once = direct
                .ordered_at_once::<_, PRETTY>(simd, dict, shapes, place, room, &mut line, later);
            match once {
                Some(Once::Done) => break line,
                Some(Once::Full) => self.make_room(at),
                Some(Once::NoMemory) => return self.fail(no_memory()),
                None => {
                    self.later.go_back(mark);
                    // If somebody else has changed it once more after this, it is not worth it to
                    // go on in this way.
                    if is_new || self.new_order(direct, dict, place).is_none() {
                        return Some(None);
                    }
                    is_new = true;
                }
            }
        };
        self.depth = depth;
        let mut end = line.at;
        if self.later.mark() == mark {
            self.known.shapes.set_small(place, true, end - *at <= SMALL_TEXT);
        } else {
            end = self.rest_in_order(dict.py(), mark, end == *at, end)?;
        }
        self.depth -= 1;
        Some(Some(self.close(*b"{}", line.position == 0, end)))
    }

    /// Writes all that is left of a sorted dict since this mark. Nothing of the dict has been written
    /// so far if this `is_first`.
    #[inline(never)]
    fn rest_in_order(
        &mut self,
        py: Python<'py>,
        mark: Mark,
        mut is_first: bool,
        mut at: usize,
    ) -> Option<usize> {
        for i in self.later.since(mark) {
            let Part { what, text } = self.later.take(py, i);
            at = match what {
                What::Value(value, inside) => self.stopped(value, inside, at)?,
                What::Member(name, value, here) => {
                    self.known_member(here, &name, &value, is_first, at)?
                }
            };
            is_first = false;
            at = self.copy_later(text, at);
        }
        self.later.go_back(mark);
        Some(at)
    }

    /// Writes a dict without remembering anything.
    #[inline(never)]
    fn direct_strangers(
        &mut self,
        direct: &Direct,
        dict: &Bound<'py, PyDict>,
        is_class: bool,
        place: u16,
        mut at: usize,
    ) -> Option<usize> {
        let shared = self.known.shapes.shared(place);
        let mark = self.later.mark();
        let line = loop {
            // The same as with the others.
            let mut line = Line { position: 0, at, is_first: true, depth: self.depth };
            let (room, simd, later) = (self.out.all(), self.simd, &mut *self.later);
            let inside = (&mut self.known.shapes, shared);
            let once = direct.strange_dict_at_once::<_, PRETTY>(
                simd, dict, is_class, inside, room, &mut line, later,
            );
            match once {
                Once::Done => break line,
                Once::Full => self.make_room(&mut at),
                Once::NoMemory => return self.fail(no_memory()),
            }
        };
        let (mut end, mut is_first) = (line.at, line.at == at);
        for i in self.later.since(mark) {
            let Part { what, text } = self.later.take(dict.py(), i);
            end = match what {
                What::Value(value, inside) => self.stopped(value, inside, end)?,
                What::Member(name, value, _) => {
                    let end = self.name(&name, is_first, end)?;
                    self.value(&value, shared, end)?
                }
            };
            is_first = false;
            end = self.copy_later(text, end);
        }
        self.later.go_back(mark);
        self.depth -= 1;
        Some(self.close(*b"{}", is_first, end))
    }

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
        let mark = self.later.mark();
        // Is all of it written at once, and is it short?
        let (mut is_small, mut start) = (true, at);
        loop {
            let (room, simd, later) = (self.out.all(), self.simd, &mut *self.later);
            let inside = (&mut self.known.shapes, place);
            let stop =
                direct.items_at_once::<_, PRETTY>(simd, row, look, inside, room, &mut line, later);
            let Ok(stop) = stop else { return self.fail(no_memory()) };
            if self.later.mark() != mark {
                is_small = false;
                line.at = self.rest_of_list(row, mark, place, line.at)?;
            }
            match stop {
                Stop::End => {
                    std::mem::forget(stop);
                    break;
                }
                Stop::Full | Stop::Kind | Stop::Member => {
                    is_small &= line.is_first;
                    self.make_room(&mut line.at);
                    if is_small {
                        start = line.at;
                    }
                    continue;
                }
                Stop::Float(_) | Stop::List(_) | Stop::Tuple(_) if line.position >= look => {
                    look = line.position + OTHERS;
                    let found = self.many_numbers(direct, row, line.position, &stop, line.at - 1);
                    if let Some((end, Found { count, is_all }, len)) = found {
                        is_small = false;
                        line.at = end;
                        line.position += count;
                        if is_all {
                            break;
                        }
                        look = line.position + if len >= LONG_RUN { 1 } else { OTHERS };
                        continue;
                    }
                    if line.position == 0 && row.is_short() {
                        // It has to be read in one go. So this starts again, and does not look for
                        // numbers any more.
                        look = usize::MAX;
                        (line.at, line.is_first) = (line.at - 1, true);
                        continue;
                    }
                    line.at = self.stopped(stop, place, line.at)?;
                }
                value => line.at = self.stopped(value, place, line.at)?,
            }
            is_small = false;
            line.position += 1;
        }
        is_small = is_small && line.at - start <= SMALL_TEXT;
        self.known.shapes.set_small(place, false, is_small);
        self.depth -= 1;
        // It can be empty by now, even if it was not before.
        Some(self.close(*b"[]", line.is_first, line.at))
    }

    /// Writes the items of a list that have been left for later since this mark.
    #[inline(never)]
    fn rest_of_list(
        &mut self,
        row: Row<'_, 'py>,
        mark: Mark,
        place: u16,
        mut at: usize,
    ) -> Option<usize> {
        let py = match row {
            Row::List(list) => list.py(),
            Row::Tuple(tuple) => tuple.py(),
        };
        for i in self.later.since(mark) {
            let Part { what, text } = self.later.take(py, i);
            if let What::Value(value, _) = what {
                at = self.stopped(value, place, at)?;
            }
            at = self.copy_later(text, at);
        }
        self.later.go_back(mark);
        Some(at)
    }

    /// Writes the items from this position on as long as they are numbers, or rows with some of
    /// them. `first` is the one at this position, and the byte before it is there already, but not
    /// counted in `at`. Returns where the text ends, how many items that were, and how many numbers.
    /// If it is not worth it, or if a short list has other items as well, this returns `None`.
    #[inline(never)]
    fn many_numbers(
        &mut self,
        direct: &Direct,
        items: Row<'_, 'py>,
        position: usize,
        first: &Stop<'py>,
        at: usize,
    ) -> Option<(usize, Found, usize)> {
        let count = match items {
            Row::List(list) => list.len(),
            Row::Tuple(tuple) => tuple.len(),
        };
        let left = count.saturating_sub(position + 1);
        let row = match first {
            Stop::Float(_) => (left + 1 >= FEW).then_some(1),
            Stop::List(list) => row_of(list.as_any(), left),
            Stop::Tuple(tuple) => row_of(tuple.as_any(), left),
            _ => None,
        }?;
        match row {
            1 => self.numbers_from::<1>(direct, items, position, row, at),
            2 => self.numbers_from::<2>(direct, items, position, row, at),
            3 => self.numbers_from::<3>(direct, items, position, row, at),
            _ => self.numbers_from::<0>(direct, items, position, row, at),
        }
    }

    #[inline(always)]
    fn numbers_from<const N: usize>(
        &mut self,
        direct: &Direct,
        items: Row<'_, 'py>,
        position: usize,
        row: usize,
        mut at: usize,
    ) -> Option<(usize, Found, usize)> {
        let mut before = if position == 0 { b'[' } else { b',' };
        let has_to_be_all = position == 0 && items.is_short();
        let mut count = 0;
        // This way, there always is enough room for them.
        let most = MANY / row;
        self.numbers.prepare()?;
        let is_all = loop {
            let numbers = &mut *self.numbers;
            let found = direct.numbers::<N>(
                items,
                position + count,
                row,
                most,
                #[inline(always)]
                |number, is_whole| numbers.push(number, is_whole),
            );
            if has_to_be_all && !found.is_all {
                self.numbers.clear();
                return None;
            }
            if found.count > 0 {
                count += found.count;
                at = self.collected::<N>(row, before, at);
                before = b',';
            }
            if found.is_all || found.count < most {
                break found.is_all;
            }
        };
        (count > 0).then_some((at, Found { count, is_all }, count * row))
    }
}
