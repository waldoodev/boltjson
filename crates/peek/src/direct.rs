//! The loops that go through dicts, lists and tuples.
//!
//! Whether a value is a string or a number is only found out once, and then it is written right
//! away. If a loop cannot do that, it hands over what it has found, so nobody has to look at the
//! same value again.

use std::hint::cold_path;

use boltjson::__open::{
    Room, SHORT, Simd, put_float, put_short_here, put_small, put_text, put_tiny, put_whole,
    put_wide,
};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyBool, PyDict, PyInt, PyString};

use crate::lock::{Lock, Section};
use crate::objects::{Dict, Entry, Items, List, Seen, Text, Tuple, Walk, Whole, address};
use crate::shapes::{Home, Member, NONE, Shapes, TEXT, Turn};
use crate::{Characters, DEEPEST_LINE, HAS_LOCK, Line, Spot, Stop, check};
#[cfg(not(Py_GIL_DISABLED))]
use crate::{Row, kind};

/// So much room has to be there for a member or an item, and for the start of a line before it.
pub(crate) const SPACE: usize = LINE + WINDOW;
/// The bracket or the comma at the end of a line, and the spaces that the next one starts with.
const LINE: usize = 2 + 2 * DEEPEST_LINE;
/// A name and the value after it.
const WINDOW: usize = NAME + size_of::<Room>();
/// The longest name with all that is around it.
const NAME: usize = 64;

/// The proof that the objects of this Python look like it is written down here, and what else has
/// to be known about it.
#[derive(Clone, Copy)]
pub struct Direct {
    none: usize,
    yes: usize,
    no: usize,
    /// The address of the number 0. The other small ones come right after it.
    zero: usize,
    /// The loops stop at whole numbers that are larger than this.
    largest: u64,
    /// Are the dicts written in the order of their names?
    #[cfg(Py_GIL_DISABLED)]
    pub(crate) is_sorted: bool,
}

/// The same as a `Stop`, but there is no reference to the value yet. So nothing happens if this is
/// not needed after all. That matters as long as there is a `Lock`, because then no reference must
/// be dropped.
#[derive(Clone, Copy)]
pub(crate) enum Halt<'a, 'py> {
    End,
    Full,
    Kind,
    Member,
    Text(Text<'a, 'py>),
    Whole(Whole<'a, 'py>),
    Float(f64),
    Dict(Dict<'a, 'py>),
    List(List<'a, 'py>),
    Tuple(Tuple<'a, 'py>),
    Other(Seen<'a, 'py>),
}

impl<'py> Halt<'_, 'py> {
    #[inline(always)]
    pub fn owned(self) -> Stop<'py> {
        match self {
            Halt::End => Stop::End,
            Halt::Full => Stop::Full,
            Halt::Kind => Stop::Kind,
            Halt::Member => Stop::Member,
            Halt::Text(text) => Stop::Text(text.owned()),
            Halt::Whole(number) => Stop::Whole(number.owned()),
            Halt::Float(number) => Stop::Float(number),
            Halt::Dict(dict) => Stop::Dict(dict.owned()),
            Halt::List(list) => Stop::List(list.owned()),
            Halt::Tuple(tuple) => Stop::Tuple(tuple.owned()),
            Halt::Other(value) => Stop::Other(value.owned()),
        }
    }
}

/// A text of up to 7 bytes, and how long it is in the last one.
const fn word(text: &str) -> u64 {
    let text = text.as_bytes();
    let mut bytes = [0; 8];
    let mut i = 0;
    while i < text.len() {
        bytes[i] = text[i];
        i += 1;
    }
    bytes[7] = text.len() as u8;
    u64::from_le_bytes(bytes)
}

/// The part of a room from `at` on.
#[inline(always)]
pub(crate) fn part<const LEN: usize>(room: &mut [u8], at: usize) -> &mut [u8; LEN] {
    room[at..].first_chunk_mut().expect("there is more room than that")
}

/// Ends a line with this bracket or comma and starts a new one. Returns where the last byte of that
/// is, because a name or a value always starts with the byte before it.
#[inline(always)]
pub(crate) fn start_line(room: &mut [u8; SPACE], first: u8, depth: usize) -> usize {
    const HALF: usize = LINE / 2;
    const START: [u8; HALF] = {
        let mut start = [b' '; HALF];
        start[1] = b'\n';
        start
    };
    let last = 1 + 2 * (depth % (DEEPEST_LINE + 1));
    *part(room, 0) = START;
    if last >= HALF {
        *part(room, HALF) = [b' '; HALF];
    }
    room[0] = first;
    last
}

impl Direct {
    /// Returns `None` if this is another Python than the ones that are known, or if the user does
    /// not want this. The environment only counts until the first call.
    pub fn new(py: Python<'_>) -> Option<Self> {
        static FOUND: PyOnceLock<Option<Direct>> = PyOnceLock::new();
        let find = || -> PyResult<_> {
            let is_off = std::env::var_os("BOLTJSON_SAFE").is_some_and(|value| value == "1");
            if is_off || !check::is_all_known(py)? {
                return Ok(None);
            }
            let flag = |value| PyBool::new(py, value).as_ptr() as usize;
            let (yes, no, none) = (flag(true), flag(false), py.None().as_ptr() as usize);
            Ok(Some(Direct {
                none,
                yes,
                no,
                zero: check::zero(py),
                largest: u64::MAX,
                #[cfg(Py_GIL_DISABLED)]
                is_sorted: false,
            }))
        };
        // If there was an error, this can be tried again.
        FOUND.get_or_try_init(py, find).unwrap_or(&None).as_ref().copied()
    }

    /// The same, but the loops stop at whole numbers that are larger than this.
    pub fn up_to(self, largest: u64) -> Self {
        Direct { largest, ..self }
    }

    /// The same for documents whose dicts have to be sorted, if that `is_sorted`.
    #[cfg(Py_GIL_DISABLED)]
    pub fn in_order(self, is_sorted: bool) -> Self {
        Direct { is_sorted, ..self }
    }

    /// The characters of a `str`. If it is of a class that was made from `str`, there can be
    /// `None`.
    #[inline(always)]
    pub fn characters<'a>(&self, text: &'a Bound<'_, PyString>) -> Option<Characters<'a>> {
        // SAFETY: the characters of a str never change, and they are there as long as it is. It
        // does not matter what else happens meanwhile.
        unsafe { Text::new(text) }.characters()
    }

    /// The value of a number. If there is `None`, Python has to be asked for it: that is so for 0,
    /// and for some of the largest ones.
    #[inline(always)]
    pub fn whole(&self, number: &Bound<'_, PyInt>) -> Option<i64> {
        // SAFETY: a number never changes.
        let (size, is_negative) = unsafe { Whole::new(number) }.size_and_sign()?;
        let size = i64::try_from(size).ok()?;
        Some(if is_negative { -size } else { size })
    }

    /// The member at this position or after it, whatever kind of dict it is. The position moves on
    /// to the next one.
    #[inline(always)]
    pub fn member<'py>(
        &self,
        dict: &Bound<'py, PyDict>,
        position: &mut usize,
    ) -> Option<(Bound<'py, PyAny>, Bound<'py, PyAny>)> {
        let mut section = Section::new();
        let _lock = Lock::new(dict, &mut section);
        // SAFETY: the same as in `members`.
        let (name, value) = unsafe { Dict::new(dict) }.next(position)?;
        Some((name.owned(), value.owned()))
    }

    /// The `kind` of this dict.
    #[inline(always)]
    pub fn kind(&self, dict: &Bound<'_, PyDict>) -> u8 {
        let mut section = Section::new();
        let _lock = Lock::new(dict, &mut section);
        // SAFETY: the same as in `members`.
        unsafe { Dict::new(dict) }.kind()
    }

    /// Has the dict just the names that this order was made for, each of them at the same position?
    #[cfg(not(Py_GIL_DISABLED))]
    #[inline(always)]
    pub fn has_names(&self, dict: &Bound<'_, PyDict>, shapes: &Shapes, order: u16) -> bool {
        let mut section = Section::new();
        let _lock = Lock::new(dict, &mut section);
        // SAFETY: the same as in `members`.
        let dict = unsafe { Dict::new(dict) };
        let turns = shapes.turns(order);
        if dict.len() != turns.len() {
            return false;
        }
        if let Some(members) = dict.members() {
            are_there(members, turns, &shapes.members)
        } else if let Some(members) = dict.hashed_members() {
            are_there(members, turns, &shapes.members)
        } else if let Some(members) = dict.shared_members() {
            are_there(members, turns, &shapes.members)
        } else {
            false
        }
    }

    /// Goes on through the names of a dict from this spot on, as long as they are known, without
    /// writing anything. Returns whether this came to the end. If not, `member` has to say what
    /// comes next.
    #[inline(always)]
    pub fn names(&self, dict: &Bound<'_, PyDict>, shapes: &mut Shapes, spot: &mut Spot) -> bool {
        let mut section = Section::new();
        let _lock = Lock::new(dict, &mut section);
        // SAFETY: the same as in `members`.
        let dict = unsafe { Dict::new(dict) };
        if let Some(members) = dict.members() {
            known_names(members, shapes, spot)
        } else if let Some(members) = dict.hashed_members() {
            known_names(members, shapes, spot)
        } else if let Some(members) = dict.shared_members() {
            known_names(members, shapes, spot)
        } else {
            false
        }
    }

    /// Writes the members of a dict in this order, from this line on. It must be the order of this
    /// dict, and the dict must not have changed since that was found out.
    #[cfg(not(Py_GIL_DISABLED))]
    #[inline(always)]
    pub fn ordered<'py, S: Simd, const PRETTY: bool>(
        &self,
        simd: S,
        dict: &Bound<'py, PyDict>,
        shapes: &mut Shapes,
        order: u16,
        room: &mut [u8],
        line: &mut Line,
    ) -> Stop<'py> {
        let mut section = Section::new();
        let _lock = Lock::new(dict, &mut section);
        // SAFETY: the same as in `members`.
        let dict = unsafe { Dict::new(dict) };
        let halt = if let Some(members) = dict.members() {
            self.ordered_members::<_, PRETTY>(simd, members, shapes, order, room, line)
        } else if let Some(members) = dict.hashed_members() {
            self.ordered_members::<_, PRETTY>(simd, members, shapes, order, room, line)
        } else if let Some(members) = dict.shared_members() {
            self.ordered_members::<_, PRETTY>(simd, members, shapes, order, room, line)
        } else {
            Halt::Kind
        };
        halt.owned()
    }

    #[inline(always)]
    pub(crate) fn ordered_members<'a, 'py: 'a, S: Simd, const PRETTY: bool>(
        &self,
        simd: S,
        members: impl Walk<'a, 'py>,
        shapes: &mut Shapes,
        order: u16,
        room: &mut [u8],
        line: &mut Line,
    ) -> Halt<'a, 'py> {
        let Some(last) = room.len().checked_sub(SPACE) else { return Halt::Full };
        let (mut turn, mut at) = (line.position, line.at);
        #[cfg_attr(not(Py_GIL_DISABLED), allow(unused_mut))]
        let (mut turns, mut known) = shapes.turns_and_members(order);
        let stop = loop {
            let Some(&Turn { position, member }) = turns.get(turn) else { break Halt::End };
            let entry = members.at(position as usize);
            let Some(Entry { name, value: Some(value) }) = entry else { break Halt::Kind };
            if at > last {
                cold_path();
                break Halt::Full;
            }
            let first = if turn == 0 { b'{' } else { b',' };
            #[cfg(Py_GIL_DISABLED)]
            if known[member as usize].is_small {
                let depth = line.depth;
                let end = self.put_small_member::<_, PRETTY>(
                    simd, shapes, member, first, value, room, at, depth,
                );
                (turns, known) = shapes.turns_and_members(order);
                if let Some(end) = end {
                    (turn, at) = (turn + 1, end);
                    continue;
                }
            }
            let room = part(room, at);
            let (start, first) =
                if PRETTY { (start_line(room, first, line.depth), b' ') } else { (0, first) };
            let member = &mut known[member as usize];
            let (window, first) = (part(room, start), Some(first));
            let (len, stop) =
                self.put_member::<_, PRETTY>(simd, member, name, value, first, window);
            if let Some(stop) = stop {
                at += if len > 0 { start + len } else { 0 };
                break stop;
            }
            at += start + len;
            turn += 1;
        };
        (line.position, line.at) = (turn, at);
        stop
    }

    /// Writes a known member: what comes before its value, and then the value. If the window has to
    /// start with another byte than usual, `first` says which one. Returns how long that is, and
    /// also why it has stopped. Then everything before the value is there, or nothing at all.
    #[inline(always)]
    fn put_member<'a, 'py, S: Simd, const PRETTY: bool>(
        &self,
        simd: S,
        member: &mut Member,
        name: Option<Seen<'a, 'py>>,
        value: Seen<'a, 'py>,
        first: Option<u8>,
        window: &mut [u8; WINDOW],
    ) -> (usize, Option<Halt<'a, 'py>>) {
        window[..TEXT].copy_from_slice(&member.text);
        if let Some(first) = first {
            window[0] = first;
        }
        if member.value_address() == value.address() {
            return (member.whole as usize, None);
        }
        let mut len = member.len as usize % NAME;
        if len == 0 {
            cold_path();
            let first = first.unwrap_or(member.text[0]);
            match name.and_then(|name| put_long_name(simd, name, first, window)) {
                Some(end @ 1..NAME) => len = end,
                _ => return (0, Some(Halt::Member)),
            }
        }
        if member.watched > 0 {
            cold_path();
            if member.has_come_twice(value.address()) {
                return (0, Some(Halt::Member));
            }
        }
        if PRETTY {
            window[len] = b' ';
            len += 1;
        }
        match self.put_or_float(simd, value, part(window, len - 1)) {
            Ok(end) => (len + end - 1, None),
            Err(stop) => (len, Some(stop)),
        }
    }

    /// Writes the members of a dict from this spot on, as long as they are known. It has to be a
    /// dict of this kind, otherwise this stops right away.
    #[cfg(not(Py_GIL_DISABLED))]
    #[inline(always)]
    pub fn members<'py, S: Simd, const KIND: u8, const PRETTY: bool>(
        &self,
        simd: S,
        dict: &Bound<'py, PyDict>,
        shapes: &mut Shapes,
        room: &mut [u8],
        spot: &mut Spot,
    ) -> Stop<'py> {
        let mut section = Section::new();
        let _lock = Lock::new(dict, &mut section);
        // SAFETY: no Python code can run until this function returns, and nothing changes. All
        // that happens is that objects are read, that there are new references to some of them,
        // that some names lose one that only `shapes` has had, and that the engine writes into
        // `room`. It does not know that there is Python at all.
        //
        // Without the global lock, other threads can run some, but they cannot change this dict as
        // long as there is the lock above. And then the old names keep their references for now.
        let dict = unsafe { Dict::new(dict) };
        if KIND == kind::SHARED {
            let Some(members) = dict.shared_members() else { return Stop::Kind };
            return self.known_members::<_, PRETTY>(simd, members, shapes, room, spot).owned();
        }
        if KIND == kind::HASHED {
            let Some(members) = dict.hashed_members() else { return Stop::Kind };
            return self.known_members::<_, PRETTY>(simd, members, shapes, room, spot).owned();
        }
        let Some(members) = dict.members() else { return Stop::Kind };
        self.known_members::<_, PRETTY>(simd, members, shapes, room, spot).owned()
    }

    #[inline(always)]
    pub(crate) fn known_members<'a, 'py: 'a, S: Simd, const PRETTY: bool>(
        &self,
        simd: S,
        mut members: impl Walk<'a, 'py>,
        shapes: &mut Shapes,
        room: &mut [u8],
        spot: &mut Spot,
    ) -> Halt<'a, 'py> {
        let Some(last) = room.len().checked_sub(SPACE) else { return Halt::Full };
        if !members.go_to(spot.position) {
            return Halt::End;
        }
        let (mut here, mut at) = (spot.here, spot.at);
        let mut known = shapes.members.as_mut_slice();
        let stop = loop {
            let Some(entry) = members.next() else { break Halt::End };
            let Some(value) = entry.value else {
                cold_path();
                members.go_on();
                continue;
            };
            let mut member = &mut known[here as usize];
            if member.name_address() != address(entry.name) {
                cold_path();
                if !has_short_name(member, entry.name) {
                    let home = Home { place: spot.place, before: spot.before };
                    here = find(shapes, entry.name, home, here);
                    known = shapes.members.as_mut_slice();
                    if here == NONE {
                        break Halt::Member;
                    }
                    member = &mut known[here as usize];
                }
            }
            if at > last {
                cold_path();
                break Halt::Full;
            }
            #[cfg(Py_GIL_DISABLED)]
            if member.is_small {
                let (first, depth) = (member.text[0], spot.depth);
                let end = self.put_small_member::<_, PRETTY>(
                    simd, shapes, here, first, value, room, at, depth,
                );
                known = shapes.members.as_mut_slice();
                member = &mut known[here as usize];
                if let Some(end) = end {
                    (spot.before, here, at) = (here, member.next, end);
                    members.go_on();
                    continue;
                }
            }
            let room = part(room, at);
            let (start, first) = if PRETTY {
                (start_line(room, member.text[0], spot.depth), Some(b' '))
            } else {
                (0, None)
            };
            let window = part(room, start);
            let (len, stop) =
                self.put_member::<_, PRETTY>(simd, member, entry.name, value, first, window);
            if let Some(stop) = stop {
                at += if len > 0 { start + len } else { 0 };
                break stop;
            }
            at += start + len;
            spot.before = here;
            here = member.next;
            members.go_on();
        };
        (spot.position, spot.here, spot.at) = (members.position(), here, at);
        stop
    }

    /// Writes the members of a dict from this place on, whatever their names are. If this
    /// `is_class`, it stops at those that start with an underscore.
    #[cfg(not(Py_GIL_DISABLED))]
    #[inline(always)]
    pub fn strangers<'py, S: Simd, const PRETTY: bool>(
        &self,
        simd: S,
        dict: &Bound<'py, PyDict>,
        is_class: bool,
        room: &mut [u8],
        line: &mut Line,
    ) -> Stop<'py> {
        let mut section = Section::new();
        let _lock = Lock::new(dict, &mut section);
        // SAFETY: the same as in `members`.
        let dict = unsafe { Dict::new(dict) };
        let halt = if let Some(members) = dict.members() {
            self.any_members::<_, PRETTY>(simd, members, is_class, room, line)
        } else if let Some(members) = dict.hashed_members() {
            self.any_members::<_, PRETTY>(simd, members, is_class, room, line)
        } else if let Some(members) = dict.shared_members() {
            self.any_members::<_, PRETTY>(simd, members, is_class, room, line)
        } else {
            Halt::Kind
        };
        halt.owned()
    }

    #[inline(always)]
    pub(crate) fn any_members<'a, 'py: 'a, S: Simd, const PRETTY: bool>(
        &self,
        simd: S,
        mut members: impl Walk<'a, 'py>,
        is_class: bool,
        room: &mut [u8],
        line: &mut Line,
        #[cfg(Py_GIL_DISABLED)] (shapes, place): (&mut Shapes, u16),
    ) -> Halt<'a, 'py> {
        let Some(last) = room.len().checked_sub(SPACE) else { return Halt::Full };
        if !members.go_to(line.position) {
            return Halt::End;
        }
        let Line { mut at, mut is_first, depth, .. } = *line;
        #[cfg(Py_GIL_DISABLED)]
        let mut are_small = shapes.are_small(place, true);
        let stop = loop {
            let Some(entry) = members.next() else { break Halt::End };
            let Some(value) = entry.value else {
                cold_path();
                members.go_on();
                continue;
            };
            if at > last {
                cold_path();
                break Halt::Full;
            }
            let all = &mut *room;
            let room = part(all, at);
            let first = if is_first { b'{' } else { b',' };
            let (start, first) =
                if PRETTY { (start_line(room, first, depth), b' ') } else { (0, first) };
            let window = part(room, start);
            let end = entry.name.and_then(|name| put_name(simd, name, first, window));
            let Some(mut len @ 1..NAME) = end else { break Halt::Member };
            if is_class && window[2] == b'_' {
                break Halt::Member;
            }
            if PRETTY {
                window[len] = b' ';
                len += 1;
            }
            at += start + len;
            is_first = false;
            #[cfg(Py_GIL_DISABLED)]
            if are_small && value.as_dict().is_some() {
                let end = self.put_inside::<_, PRETTY>(simd, value, place, shapes, all, at, depth);
                if let Some(end) = end {
                    at = end;
                    members.go_on();
                    continue;
                }
                are_small = shapes.are_small(place, true);
            }
            #[cfg(Py_GIL_DISABLED)]
            let window = part::<WINDOW>(all, at - len);
            match self.put_or_float(simd, value, part(window, len - 1)) {
                Ok(end) => at += end - 1,
                Err(stop) => break stop,
            }
            members.go_on();
        };
        *line = Line { position: members.position(), at, is_first, depth };
        stop
    }

    /// Writes the items of a list or a tuple from this place on, each of them after a comma, or
    /// the first one after a bracket. This stops at floats from the position `look` on, because it
    /// can be better to write many of them together.
    #[cfg(not(Py_GIL_DISABLED))]
    #[inline(always)]
    pub fn items<'py, S: Simd, const PRETTY: bool>(
        &self,
        simd: S,
        row: Row<'_, 'py>,
        look: usize,
        room: &mut [u8],
        line: &mut Line,
    ) -> Stop<'py> {
        let mut section = Section::new();
        let _lock = Lock::of_row(row, &mut section);
        // SAFETY: the same as in `members`.
        let items: Items<'_, 'py> = unsafe {
            match row {
                Row::List(list) => List::new(list).items(),
                Row::Tuple(tuple) => Tuple::new(tuple).items(),
            }
        };
        self.some_items::<_, PRETTY>(simd, items, look, room, line).owned()
    }

    #[inline(always)]
    pub(crate) fn some_items<'a, 'py, S: Simd, const PRETTY: bool>(
        &self,
        simd: S,
        items: Items<'a, 'py>,
        look: usize,
        room: &mut [u8],
        line: &mut Line,
        #[cfg(Py_GIL_DISABLED)] (shapes, place): (&mut Shapes, u16),
    ) -> Halt<'a, 'py> {
        let Some(last) = room.len().checked_sub(SPACE) else { return Halt::Full };
        let Line { mut position, mut at, mut is_first, depth } = *line;
        #[cfg(Py_GIL_DISABLED)]
        let mut are_small = shapes.are_small(place, true);
        let stop = loop {
            let Some(&Some(value)) = items.get(position) else { break Halt::End };
            if at > last {
                cold_path();
                break Halt::Full;
            }
            let all = &mut *room;
            let room: &mut [u8; SPACE] = part(all, at);
            room[0] = if is_first { b'[' } else { b',' };
            is_first = false;
            let start = if PRETTY { start_line(room, room[0], depth) } else { 0 };
            at += start;
            #[cfg(Py_GIL_DISABLED)]
            if are_small && value.as_dict().is_some() {
                let start = at + 1;
                let end =
                    self.put_inside::<_, PRETTY>(simd, value, place, shapes, all, start, depth);
                if let Some(end) = end {
                    at = end;
                    position += 1;
                    continue;
                }
                are_small = shapes.are_small(place, true);
            }
            #[cfg(Py_GIL_DISABLED)]
            let (room, start) = (part::<WINDOW>(all, at), 0);
            let room = part(room, start);
            match self.put(simd, value, room) {
                Ok(end) => at += end,
                Err(Halt::Float(number)) if position < look => match put_float(number, room) {
                    Some(end) => at += end,
                    None => {
                        at += 1;
                        break Halt::Float(number);
                    }
                },
                Err(stop) => {
                    at += 1;
                    break stop;
                }
            }
            position += 1;
        };
        *line = Line { position, at, is_first, depth };
        stop
    }

    /// Writes a value to `room[1..]` if it has no others inside, and returns where it ends.
    #[inline(always)]
    fn put<'a, 'py, S: Simd>(
        &self,
        simd: S,
        value: Seen<'a, 'py>,
        room: &mut Room,
    ) -> Result<usize, Halt<'a, 'py>> {
        if let Some(text) = value.as_text() {
            let Some(bytes) = text.ascii() else {
                let end = put_any_text(simd, text, room);
                return end.ok_or(Halt::Text(text));
            };
            if bytes.len() < SHORT {
                room[1] = b'"';
                if let Some(len) = put_short_here(bytes, *b"\"\0", part(room, 2)) {
                    return Ok(len + 3);
                }
            }
            return put_text(simd, bytes, room).ok_or(Halt::Text(text));
        }
        let place = value.address();
        if let Some(number) = value.as_whole() {
            let i = place.wrapping_sub(self.zero) / check::APART;
            if i < check::SMALL {
                return Ok(1 + put_tiny(i, part(room, 1)));
            }
            if let Some((size, is_negative)) = number.size_and_sign() {
                if let Some(end) = put_small(size, is_negative, room) {
                    return Ok(end);
                }
                if size <= self.largest {
                    return Ok(put_whole(simd, size, is_negative, room));
                }
            }
            return Err(Halt::Whole(number));
        }
        // There is no guessing which one of these three it is.
        let text = if place == self.yes { word("true") } else { 0 };
        let text = if place == self.no { word("false") } else { text };
        let text = if place == self.none { word("null") } else { text };
        let text = if text != 0 {
            text
        } else if let Some(dict) = value.as_dict() {
            if dict.len() > 0 {
                return Err(Halt::Dict(dict));
            }
            word("{}")
        } else if let Some(list) = value.as_list() {
            if !list.is_empty() {
                return Err(Halt::List(list));
            }
            word("[]")
        } else if let Some(number) = value.as_float() {
            return Err(Halt::Float(number));
        } else if let Some(tuple) = value.as_tuple() {
            return Err(Halt::Tuple(tuple));
        } else {
            return Err(Halt::Other(value));
        };
        *part(room, 1) = text.to_le_bytes();
        Ok(1 + (text >> 56) as usize)
    }

    #[inline(always)]
    fn put_or_float<'a, 'py, S: Simd>(
        &self,
        simd: S,
        value: Seen<'a, 'py>,
        room: &mut Room,
    ) -> Result<usize, Halt<'a, 'py>> {
        match self.put(simd, value, room) {
            Err(Halt::Float(number)) => put_float(number, room).ok_or(Halt::Float(number)),
            result => result,
        }
    }
}

/// Writes a text that is not ASCII, if it is not too long.
#[inline(never)]
fn put_any_text<S: Simd>(simd: S, text: Text<'_, '_>, room: &mut Room) -> Option<usize> {
    /// There can be escapes, but there is always enough room for so many characters without any.
    const MOST: usize = 160;
    match text.characters()? {
        Characters::Ascii(text) | Characters::Utf8(text) => put_text(simd, text, room),
        Characters::One(text) if text.len() <= MOST => put_wide(simd, text, room),
        Characters::Two(text) if text.len() <= MOST => put_wide(simd, text, room),
        Characters::Four(text) if text.len() <= MOST => put_wide(simd, text, room),
        _ => None,
    }
}

/// Writes `first`, a name in quotes and a colon. Returns how long that is, or `None` if it does not
/// fit or if it is not that simple.
#[inline(always)]
fn put_name<S: Simd>(
    simd: S,
    name: Seen<'_, '_>,
    first: u8,
    window: &mut [u8; WINDOW],
) -> Option<usize> {
    let name = name.as_text()?;
    window[0] = first;
    let end = match name.ascii() {
        Some(text) if text.len() < SHORT => {
            window[1] = b'"';
            return Some(4 + put_short_here(text, *b"\":", part(window, 2))?);
        }
        Some(text) => put_text(simd, text, part(window, 0))?,
        None => put_any_text(simd, name, part(window, 0))?,
    };
    if end >= NAME - 1 {
        return None;
    }
    window[end] = b':';
    Some(end + 1)
}

/// The same for names that are not in the text of a member.
#[inline(never)]
fn put_long_name<S: Simd>(
    simd: S,
    name: Seen<'_, '_>,
    first: u8,
    window: &mut [u8; WINDOW],
) -> Option<usize> {
    put_name(simd, name, first, window)
}

/// Is each of the names where it is expected?
#[inline(always)]
pub(crate) fn are_there<'a, 'py: 'a>(
    members: impl Walk<'a, 'py>,
    turns: &[Turn],
    known: &[Member],
) -> bool {
    turns.iter().all(|turn| {
        let entry = members.at(turn.position as usize);
        let name = entry.map_or(0, |entry| address(entry.name));
        name == known[turn.member as usize].name_address()
    })
}

/// Goes through the names as long as they are known.
#[inline(always)]
pub(crate) fn known_names<'a, 'py: 'a>(
    mut members: impl Walk<'a, 'py>,
    shapes: &mut Shapes,
    spot: &mut Spot,
) -> bool {
    if !members.go_to(spot.position) {
        return false;
    }
    let mut here = spot.here;
    let mut known = shapes.members.as_mut_slice();
    let are_known = loop {
        let Some(entry) = members.next() else { break true };
        if entry.value.is_none() {
            cold_path();
            members.go_on();
            continue;
        }
        let mut member = &mut known[here as usize];
        if member.name_address() != address(entry.name) {
            cold_path();
            if !has_short_name(member, entry.name) {
                let home = Home { place: spot.place, before: spot.before };
                here = find(shapes, entry.name, home, here);
                known = shapes.members.as_mut_slice();
                if here == NONE {
                    break false;
                }
                member = &mut known[here as usize];
            }
        }
        spot.before = here;
        here = member.next;
        members.go_on();
    };
    (spot.position, spot.here) = (members.position(), here);
    are_known
}

/// Is this the name in the text of the member, although it is another object?
#[inline(always)]
fn has_short_name(member: &mut Member, name: Option<Seen<'_, '_>>) -> bool {
    let Some(name) = name.and_then(Seen::as_text) else { return false };
    let Some(known) = member.name_in_text() else { return false };
    let is_it = name.ascii().is_some_and(|text| is_same(known, text));
    if is_it && member.has_new_name(name.address()) {
        if !HAS_LOCK {
            // Then `find` does it.
            return false;
        }
        rename(member, name);
    }
    is_it
}

/// This is not in the loop because it is not needed there most of the time.
#[inline(never)]
fn rename(member: &mut Member, name: Text<'_, '_>) {
    member.rename(name.owned());
}

/// Finds the member with a name that is not the object that was expected at this spot. If it is
/// not known, or if it takes Python to compare it, this returns `NONE`.
#[inline(never)]
fn find(shapes: &mut Shapes, name: Option<Seen<'_, '_>>, home: Home, here: u16) -> u16 {
    let Some(name) = name.and_then(Seen::as_text) else { return NONE };
    let has_name = |member: &Member| has_name(member, name);
    let mut found = here;
    if !has_name(&shapes.members[here as usize]) {
        let find = |hash| shapes.find(hash, home, has_name);
        let Some(other) = name.hash().and_then(find) else { return NONE };
        shapes.expect(home, other);
        found = other;
    }
    let member = &mut shapes.members[found as usize];
    if member.name_address() != name.address() && member.has_new_name(name.address()) {
        #[cfg(not(Py_GIL_DISABLED))]
        rename(member, name);
        // There is a lock right now, so the old name cannot be dropped yet.
        #[cfg(Py_GIL_DISABLED)]
        shapes.rename_now_and_drop_later(found, || name.owned().unbind());
    }
    found
}

/// Is this the name of the member, maybe as another object?
#[inline(always)]
fn has_name(member: &Member, name: Text<'_, '_>) -> bool {
    if member.name_address() == name.address() {
        return true;
    }
    if let (Some(known), Some(text)) = (member.name_in_text(), name.ascii()) {
        return is_same(known, text);
    }
    let Some(known) = &member.name else { return false };
    // SAFETY: the same as for the name that this is compared with.
    unsafe { Text::new(known.bind(name.py())) }.is_same(name)
}

/// Compares two texts. Most are short, and then this is much faster than the usual way, which is a
/// function that has to be called.
#[inline(always)]
fn is_same(a: &[u8], b: &[u8]) -> bool {
    /// Two parts of the same size cover all of it.
    #[inline(always)]
    fn ends<const LEN: usize>(text: &[u8]) -> Option<[&[u8; LEN]; 2]> {
        Some([text.first_chunk()?, text.last_chunk()?])
    }
    if a.len() != b.len() {
        return false;
    }
    if a.len() > 32 {
        return a == b;
    }
    if let (Some(a), Some(b)) = (ends::<16>(a), ends::<16>(b)) {
        let [x, y] = [0, 1].map(|i| u128::from_ne_bytes(*a[i]) ^ u128::from_ne_bytes(*b[i]));
        return x | y == 0;
    }
    if let (Some(a), Some(b)) = (ends::<8>(a), ends::<8>(b)) {
        let [x, y] = [0, 1].map(|i| u64::from_ne_bytes(*a[i]) ^ u64::from_ne_bytes(*b[i]));
        return x | y == 0;
    }
    if let (Some(a), Some(b)) = (ends::<4>(a), ends::<4>(b)) {
        let [x, y] = [0, 1].map(|i| u32::from_ne_bytes(*a[i]) ^ u32::from_ne_bytes(*b[i]));
        return x | y == 0;
    }
    a.iter().zip(b).all(|(a, b)| a == b)
}
