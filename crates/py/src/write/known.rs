//! What is remembered from all documents so far. Most of it is in `peek::shapes`.

use std::ptr;

use boltjson::__open::SMALL;
use peek::shapes::{Home, Member, NONE, Shapes, TEXT, Turn};
use peek::{Direct, HAS_LOCK};
use pyo3::PyTypeInfo;
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyDict, PyInt, PyList, PyString};

use crate::write::arrays::Rooms;
use crate::write::classes::Classes;
use crate::write::zones::Zones;

/// So many members can be learned right away. After that, there is one more each time that so many
/// bytes have been written.
const FREE: u64 = 2048;
const BYTES: u64 = 4096;

/// A text that is short enough to be remembered. If Python was asked for it in the usual way, it
/// would keep the UTF-8 in the string, and all strings of the user would need more memory.
fn utf_8(text: &Bound<'_, PyString>) -> Option<String> {
    if text.len().ok()? > TEXT {
        return None;
    }
    let text = text.encode_utf8().ok()?;
    str::from_utf8(text.as_bytes()).ok().map(str::to_owned)
}

/// Keeps a value to know it the next time, if there is room for its text. There are so many spaces
/// before each value.
#[cold]
#[inline(never)]
fn remember(member: &mut Member, value: &Bound<'_, PyAny>, spaces: usize) {
    member.tries += 1;
    let text = if value.is_none() {
        boltjson::to_vec(&())
    } else if let Some(flag) = exactly::<PyBool>(value) {
        boltjson::to_vec(&flag.is_true())
    } else if let Some(text) = exactly::<PyString>(value) {
        match utf_8(text) {
            Some(text) => boltjson::to_vec(&text),
            None => return,
        }
    } else if let Some(number) = exactly::<PyInt>(value) {
        match number.extract::<i64>() {
            // There is an option not to allow all of the others.
            Ok(number) if number.unsigned_abs() <= SMALL as u64 => boltjson::to_vec(&number),
            _ => return,
        }
    } else {
        return;
    };
    let len = member.len as usize;
    let start = len + spaces;
    let end = start + text.len();
    if len > 0 && end <= TEXT {
        member.text[len..start].fill(b' ');
        member.text[start..end].copy_from_slice(&text);
        member.whole = end as u8;
        member.value = Some(value.clone().unbind());
    }
}

pub(super) struct Known {
    pub shapes: Shapes,
    /// How often some Python code can have run. It can change everything that is being written.
    ///
    /// There are more reasons for that than one would think. For example, there is an error if a
    /// number is too large for something, and that is a new object. This can be the moment when the
    /// garbage collector starts, and it runs the code of all objects that it finds.
    pub calls: u64,
    /// How many members have been learned in all this time, and how much has been written.
    learned: u64,
    written: u64,
    pub classes: Classes,
    /// How many spaces there are before each value: one if there are lines, and none otherwise.
    spaces: usize,
    /// Python has just one object for each small whole number, all of them in one row in its
    /// memory. This is the address of 0, or 0 if this Python does it in another way.
    zero: usize,
    /// The fast way through dicts and lists, if there is one.
    pub direct: Option<Direct>,
    pub zones: Zones,
    pub rooms: Rooms,
}

/// Is this the same object?
#[inline(always)]
pub(super) fn is<T>(known: &Option<Py<T>>, object: &Bound<'_, PyAny>) -> bool {
    known.as_ref().map_or(ptr::null_mut(), Py::as_ptr) == object.as_ptr()
}

/// The value as a `T` if it is exactly that, and not of some class made from it.
#[inline(always)]
pub(super) fn exactly<'a, 'py, T: PyTypeInfo>(
    value: &'a Bound<'py, PyAny>,
) -> Option<&'a Bound<'py, T>> {
    // Without this question, there would be an error to make and to drop again.
    if value.is_exact_instance_of::<T>() { value.cast_exact().ok() } else { None }
}

/// The number of small whole numbers, and how far they are apart.
const TINY: usize = 257;
const APART: usize = if HAS_LOCK { 32 } else { 48 };

impl Known {
    pub fn new(py: Python<'_>) -> Self {
        let address = |number: usize| PyInt::new(py, number).as_ptr() as usize;
        let zero = address(0);
        let are_there = (0..TINY).all(|number| address(number) == zero + number * APART);
        Known::with(0, if are_there { zero } else { 0 }, Direct::new(py))
    }

    /// Nothing is known so far.
    fn with(spaces: usize, zero: usize, direct: Option<Direct>) -> Self {
        let (shapes, classes, zones) = (Shapes::default(), Classes::new(), Zones::default());
        let rooms = Rooms::default();
        let (calls, learned, written) = (0, 0, 0);
        Known { shapes, calls, learned, written, classes, spaces, zero, direct, zones, rooms }
    }

    /// The same for documents with lines. Their texts are other ones.
    pub fn for_lines(&self) -> Self {
        Known::with(1, self.zero, self.direct)
    }

    /// The value of a small number, if this is one. There is no need to look at the object,
    /// because its address already says it.
    #[inline(always)]
    pub fn tiny(&self, number: &Bound<'_, PyInt>) -> Option<usize> {
        let distance = (number.as_ptr() as usize).wrapping_sub(self.zero);
        (distance < TINY * APART).then_some(distance / APART)
    }

    /// Has to be called after each document.
    #[inline(always)]
    pub fn finish(&mut self, written: usize) {
        self.written += written as u64;
        if self.shapes.are_outdated() {
            *self = Known::with(self.spaces, self.zero, self.direct);
        }
    }

    /// Has to be called for a value of a member. If the same one comes again and again, its text
    /// is remembered as well.
    #[inline(always)]
    pub fn watch(&mut self, here: u16, value: &Bound<'_, PyAny>) {
        let member = &mut self.shapes.members[here as usize];
        if member.watched > 0 && member.has_come_twice(value.as_ptr() as usize) {
            remember(member, value, self.spaces);
            self.calls += 1;
        }
    }

    /// The order for the dicts that end with this member. If it is not known yet, now it will be.
    #[inline(always)]
    pub fn order_after(&mut self, py: Python<'_>, last: u16) -> Option<u16> {
        self.shapes.order_after(last).or_else(|| self.learn_order(py, last))
    }

    #[cold]
    #[inline(never)]
    fn learn_order(&mut self, py: Python<'_>, last: u16) -> Option<u16> {
        if last == NONE || !self.shapes.has_room_for_orders() {
            return None;
        }
        let mut turns = Vec::new();
        for (i, member) in self.shapes.row(last).into_iter().enumerate() {
            let name = self.shapes.members[member as usize].name.as_ref()?;
            let name = name.bind(py).encode_utf8().ok()?;
            turns.push((name, Turn { position: i as u16, member }));
        }
        turns.sort_unstable_by(|(a, _), (b, _)| a.as_bytes().cmp(b.as_bytes()));
        Some(self.shapes.add_order(last, turns.into_iter().map(|(_, turn)| turn).collect()))
    }

    /// The same as `find`. If this returns `None`, that is remembered as well.
    #[inline(never)]
    pub fn find_or_miss(
        &mut self,
        name: &Bound<'_, PyAny>,
        value: &Bound<'_, PyAny>,
        place: u16,
        before: u16,
    ) -> Option<u16> {
        let found = self.find(name, value, place, before);
        if found.is_none() {
            self.shapes.were_known(place, false);
        }
        found
    }

    /// Finds the member with this name, or learns it. The dict is at this `place`, and `before` is
    /// the member that was before it there. If it is not worth it, this returns `None`.
    #[inline(never)]
    pub fn find(
        &mut self,
        name: &Bound<'_, PyAny>,
        value: &Bound<'_, PyAny>,
        place: u16,
        before: u16,
    ) -> Option<u16> {
        let name = exactly::<PyString>(name)?;
        let (hash, home) = (name.hash().ok()?, Home { place, before });
        let found = match self.shapes.find(hash, home, |member| has_name(member, name)) {
            Some(found) => found,
            None => self.learn(name, value, home, hash)?,
        };
        let member = &mut self.shapes.members[found as usize];
        if !is(&member.name, name) {
            member.rename(name.clone());
        }
        self.shapes.expect(home, found);
        Some(found)
    }

    #[cold]
    #[inline(never)]
    fn learn(
        &mut self,
        name: &Bound<'_, PyString>,
        value: &Bound<'_, PyAny>,
        home: Home,
        hash: isize,
    ) -> Option<u16> {
        if self.learned >= FREE + self.written / BYTES {
            return None;
        }
        let text = utf_8(name);
        // If the names are numbers, there will be another one each time.
        if text.as_ref().is_some_and(|text| text.bytes().next().is_none_or(|b| b.is_ascii_digit()))
        {
            return None;
        }
        let is_nested =
            value.is_exact_instance_of::<PyDict>() || value.is_exact_instance_of::<PyList>();
        let place = self.shapes.place_inside(home.place, hash, is_nested)?;
        let (text, len) = start_text(text.as_deref(), home.before == NONE);
        // If there is no name in the text, there is no room for a value either.
        let watched = if len == 0 { 0 } else { u8::MAX };
        let (name, after) = (Some(name.clone().unbind()), home.after());
        let mut member = Member { text, name, after, place, len, watched, ..Member::NONE };
        remember(&mut member, value, self.spaces);
        self.calls += 1;
        self.learned += 1;
        self.shapes.add(hash, home, member)
    }
}

/// Is this the name of the member, maybe as another object?
fn has_name(member: &Member, name: &Bound<'_, PyString>) -> bool {
    let Some(known) = &member.name else { return false };
    // Python compares its own strings without running any code of others.
    known.is(name) || known.bind(name.py()).as_any().eq(name).unwrap_or(false)
}

/// What comes before the value of a member, and how long that is. If the name is too long or if
/// there is something to escape, there is only the first byte of it, and the length is 0.
fn start_text(name: Option<&str>, is_first: bool) -> ([u8; TEXT], u8) {
    let mut text = [0; TEXT];
    text[0] = if is_first { b'{' } else { b',' };
    let Some(name) = name.map(str::as_bytes) else { return (text, 0) };
    let len = name.len() + 4;
    if len > TEXT || name.iter().any(|&byte| byte < b' ' || byte == b'"' || byte == b'\\') {
        return (text, 0);
    }
    text[1] = b'"';
    text[2..len - 2].copy_from_slice(name);
    text[len - 2] = b'"';
    text[len - 1] = b':';
    (text, len as u8)
}
