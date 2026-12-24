//! Reading a whole dict or list in one go, for Python without the global lock.
//!
//! These use the same loops as always. But where a loop has to stop, the others can go on only after
//! somebody has written the value that it has stopped at, and by then another thread could have
//! changed the dict. So here, everything after such a value goes to `Later` right away.
#![allow(clippy::too_many_arguments, reason = "a struct for them would only make it slower")]

use std::mem;

use boltjson::__open::{LARGEST_WHOLE, Simd};
use pyo3::prelude::*;
use pyo3::types::PyDict;

use crate::direct::{Direct, SPACE, are_there, known_names, part, start_line};
use crate::later::{Later, NoMemory};
use crate::lock::{Lock, Section};
use crate::objects::{Dict, Entry, Items, List, Seen, Tuple, Walk};
use crate::shapes::{NONE, Shapes, TEXT, Turn};
use crate::{
    Characters, DEEPEST_LINE, Found, Line, MOST_ITEMS, Once, Row, SMALL_TEXT, Spot, Stop, check,
};

/// The longest rows of numbers.
const LONGEST_ROW: usize = 32;

/// From so many floats on, it is better to write them together.
const FEW: usize = 8;

/// Is this the name of an attribute that is not written?
fn is_hidden(name: Seen<'_, '_>) -> bool {
    let Some(name) = name.as_text() else { return false };
    match name.characters() {
        Some(Characters::Ascii(text) | Characters::Utf8(text) | Characters::One(text)) => {
            text.first() == Some(&b'_')
        }
        Some(Characters::Two(text)) => text.first() == Some(&u16::from(b'_')),
        Some(Characters::Four(text)) => text.first() == Some(&u32::from(b'_')),
        None => false,
    }
}

/// Takes a member as it is. If it is known already, `here` is its number, and otherwise `NONE`.
#[cold]
#[inline(never)]
fn take_member(
    entry: Entry<'_, '_>,
    here: u16,
    is_class: bool,
    later: &mut Later,
) -> Result<(), NoMemory> {
    let Entry { name: Some(name), value: Some(value) } = entry else { return Ok(()) };
    if is_class && is_hidden(name) {
        return Ok(());
    }
    later.push_member(name.owned(), value.owned(), here)
}

/// The order of the names of a dict with so many members at this place, if there was one with just
/// the same names before. There has to be a `Lock` for it.
#[inline(always)]
fn order_of<'a, 'py: 'a>(
    members: &(impl Walk<'a, 'py> + Clone),
    count: usize,
    place: u16,
    shapes: &mut Shapes,
) -> Option<u16> {
    let last = shapes.last_order(place);
    let turns = shapes.turns(last);
    if turns.len() == count && are_there(members.clone(), turns, &shapes.members) {
        return Some(last);
    }
    other_order(members.clone(), count, place, shapes)
}

/// The same if the last dict at this place has had other names.
#[inline(never)]
fn other_order<'a, 'py: 'a>(
    members: impl Walk<'a, 'py>,
    count: usize,
    place: u16,
    shapes: &mut Shapes,
) -> Option<u16> {
    let here = shapes.first(place)?;
    let mut spot = Spot { place, position: 0, here, before: NONE, at: 0, depth: 0 };
    // If some members have been deleted, the others are not where they would be.
    if !known_names(members, shapes, &mut spot) || spot.position != count {
        return None;
    }
    shapes.were_known(place, true);
    let order = shapes.order_after(spot.before)?;
    shapes.set_last_order(place, order);
    Some(order)
}

/// Writes the bracket at the end of a dict or a list.
#[inline(always)]
fn close<const PRETTY: bool>(
    bracket: u8,
    room: &mut [u8],
    at: usize,
    depth: usize,
) -> Option<usize> {
    const START: [u8; 2 + 2 * DEEPEST_LINE] = {
        let mut start = [b' '; _];
        start[0] = b'\n';
        start
    };
    let room = room.get_mut(at..)?.first_chunk_mut()?;
    if !PRETTY {
        room[0] = bracket;
        return Some(at + 1);
    }
    *room = START;
    let end = 1 + 2 * depth;
    *room.get_mut(end)? = bracket;
    Some(at + end + 1)
}

impl Direct {
    /// Writes a dict, a list or a tuple that is inside of another one, all of it or nothing. This does
    /// not work if there is something in it that takes longer, or if somebody else has its lock. It
    /// is at this `place` of the document, and its text starts at this place in the room. There are
    /// `depth` others around it. Returns where the text ends.
    ///
    /// The one around it has to be locked, so this must never wait for anything.
    #[inline(never)]
    pub(crate) fn put_inside<'a, 'py: 'a, S: Simd, const PRETTY: bool>(
        &self,
        simd: S,
        value: Seen<'a, 'py>,
        place: u16,
        shapes: &mut Shapes,
        room: &mut [u8],
        at: usize,
        depth: usize,
    ) -> Option<usize> {
        if depth >= DEEPEST_LINE {
            return None;
        }
        if self.is_sorted && value.as_dict().is_some() {
            return self.put_in_order::<_, PRETTY>(simd, value, place, shapes, room, at, depth);
        }
        // If its text is much longer than expected, it is not worth it to go on.
        let most = at + SMALL_TEXT + SPACE;
        let is_cut = most < room.len();
        let room = if is_cut { &mut room[..most] } else { room };
        let (is_dict, is_full);
        if let Some(dict) = value.as_dict() {
            let _lock = Lock::now(value)?;
            let mut spot =
                Spot { place, position: 0, here: NONE, before: NONE, at, depth: depth + 1 };
            spot.here = shapes.first(place)?;
            let stop = if let Some(members) = dict.members() {
                self.known_members::<_, PRETTY>(simd, members, shapes, room, &mut spot)
            } else {
                let members = dict.shared_members()?;
                self.known_members::<_, PRETTY>(simd, members, shapes, room, &mut spot)
            };
            if let Stop::End = stop {
                mem::forget(stop);
                shapes.were_known(place, true);
                return match spot.before {
                    NONE => None,
                    _ => close::<PRETTY>(b'}', room, spot.at, depth),
                };
            }
            (is_dict, is_full) = (true, matches!(stop, Stop::Full));
            // This is not the last reference to the value as long as the dict is locked.
            drop(stop);
        } else {
            let _lock;
            let items = if let Some(list) = value.as_list() {
                _lock = Lock::now(value)?;
                list.items()
            } else {
                value.as_tuple()?.items()
            };
            let first = items.first().copied().flatten()?;
            if first.as_float().is_some() && items.len() >= FEW {
                return None;
            }
            let mut line = Line { position: 0, at, is_first: true, depth: depth + 1 };
            let inside = (&mut *shapes, place);
            let stop =
                self.some_items::<_, PRETTY>(simd, items, usize::MAX, room, &mut line, inside);
            if let Stop::End = stop {
                mem::forget(stop);
                return close::<PRETTY>(b']', room, line.at, depth);
            }
            (is_dict, is_full) = (false, matches!(stop, Stop::Full));
            // The same with the list.
            drop(stop);
        }
        // If there was just no room for it, the next one can be written here again.
        if is_cut || !is_full {
            shapes.set_small(place, is_dict, false);
        }
        None
    }

    /// The same for a dict that has to be in the order of its names.
    #[inline(never)]
    fn put_in_order<'a, 'py: 'a, S: Simd, const PRETTY: bool>(
        &self,
        simd: S,
        value: Seen<'a, 'py>,
        place: u16,
        shapes: &mut Shapes,
        room: &mut [u8],
        at: usize,
        depth: usize,
    ) -> Option<usize> {
        let dict = value.as_dict()?;
        let most = at + SMALL_TEXT + SPACE;
        let is_cut = most < room.len();
        let room = if is_cut { &mut room[..most] } else { room };
        let _lock = Lock::now(value)?;
        let (count, mut line) =
            (dict.len(), Line { position: 0, at, is_first: true, depth: depth + 1 });
        let stop = if let Some(members) = dict.members() {
            let order = order_of(&members, count, place, shapes)?;
            self.ordered_members::<_, PRETTY>(simd, members, shapes, order, room, &mut line)
        } else {
            let members = dict.shared_members()?;
            let order = order_of(&members, count, place, shapes)?;
            self.ordered_members::<_, PRETTY>(simd, members, shapes, order, room, &mut line)
        };
        if let Stop::End = stop {
            mem::forget(stop);
            return match line.position {
                0 => None,
                _ => close::<PRETTY>(b'}', room, line.at, depth),
            };
        }
        if is_cut || !matches!(stop, Stop::Full) {
            shapes.set_small(place, true, false);
        }
        // This is not the last reference to the value as long as the dict is locked.
        drop(stop);
        None
    }

    /// Writes a known member, if its value is a dict or a list that can be written right away.
    /// Its text starts with the byte `first`. Returns where the text ends.
    #[inline(always)]
    pub(crate) fn put_small_member<'a, 'py: 'a, S: Simd, const PRETTY: bool>(
        &self,
        simd: S,
        shapes: &mut Shapes,
        here: u16,
        first: u8,
        value: Seen<'a, 'py>,
        room: &mut [u8],
        at: usize,
        depth: usize,
    ) -> Option<usize> {
        let member = &mut shapes.members[here as usize];
        let (place, len) = (member.place, member.len as usize);
        // If its name is too long to be in the text, the usual way is the only one.
        member.is_small = len > 0;
        if len == 0 {
            return None;
        }
        let line: &mut [u8; SPACE] = part(room, at);
        let start = if PRETTY { start_line(line, first, depth) } else { 0 };
        let text: &mut [u8; TEXT] = part(line, start);
        *text = member.text;
        text[0] = if PRETTY { b' ' } else { first };
        if PRETTY {
            line[start + len] = b' ';
        }
        let start = at + start + len + usize::from(PRETTY);
        let end = self.put_inside::<_, PRETTY>(simd, value, place, shapes, room, start, depth);
        if end.is_none() {
            let are_small = shapes.are_small(place, value.as_dict().is_some());
            shapes.members[here as usize].is_small = are_small;
        }
        end
    }

    /// Writes a dict as it is at this moment, from its first member on. What takes longer goes to
    /// `later`, with everything that comes after it. The spot has to be at the start of the dict.
    ///
    /// If this returns `Once::Full`, nothing has been written.
    #[inline(always)]
    pub fn dict_at_once<'py, S: Simd, const PRETTY: bool>(
        &self,
        simd: S,
        dict: &Bound<'py, PyDict>,
        is_class: bool,
        shapes: &mut Shapes,
        room: &mut [u8],
        spot: &mut Spot,
        later: &mut Later,
    ) -> Once {
        if later.prepare().is_err() {
            return Once::NoMemory;
        }
        let mut section = Section::new();
        let _lock = Lock::new(dict, &mut section);
        // SAFETY: nobody else can change the dict as long as there is this lock. Everything else is
        // the same as in `members`.
        let seen = unsafe { Dict::new(dict) };
        let result = if let Some(members) = seen.members() {
            let stop = self.known_members::<_, PRETTY>(simd, members.clone(), shapes, room, spot);
            if let Stop::End = stop {
                mem::forget(stop);
                return Once::Done;
            }
            self.rest_of_members::<_, PRETTY>(
                simd, members, stop, is_class, shapes, room, spot, later,
            )
        } else {
            self.other_kinds::<_, PRETTY>(simd, dict, seen, is_class, shapes, room, spot, later)
        };
        result.unwrap_or(Once::NoMemory)
    }

    /// The same for a dict that is not of the usual kind. There has to be a `Lock` for it.
    #[inline(never)]
    fn other_kinds<'py, S: Simd, const PRETTY: bool>(
        &self,
        simd: S,
        dict: &Bound<'py, PyDict>,
        seen: Dict<'_, 'py>,
        is_class: bool,
        shapes: &mut Shapes,
        room: &mut [u8],
        spot: &mut Spot,
        later: &mut Later,
    ) -> Result<Once, NoMemory> {
        if let Some(members) = seen.shared_members() {
            let stop = self.known_members::<_, PRETTY>(simd, members.clone(), shapes, room, spot);
            self.rest_of_members::<_, PRETTY>(
                simd, members, stop, is_class, shapes, room, spot, later,
            )
        } else if let Some(members) = seen.hashed_members() {
            let stop = self.known_members::<_, PRETTY>(simd, members.clone(), shapes, room, spot);
            self.rest_of_members::<_, PRETTY>(
                simd, members, stop, is_class, shapes, room, spot, later,
            )
        } else {
            all_as_they_are(dict, is_class, later)
        }
    }

    /// Goes on where the loop has stopped for the first time.
    #[inline(never)]
    fn rest_of_members<'a, 'py: 'a, S: Simd, const PRETTY: bool>(
        &self,
        simd: S,
        members: impl Walk<'a, 'py> + Clone,
        mut stop: Stop<'py>,
        is_class: bool,
        shapes: &mut Shapes,
        room: &mut [u8],
        spot: &mut Spot,
        later: &mut Later,
    ) -> Result<Once, NoMemory> {
        let start = later.mark();
        loop {
            match stop {
                Stop::End => return Ok(Once::Done),
                Stop::Full if later.mark() != start => {}
                Stop::Full if spot.before == NONE => return Ok(Once::Full),
                // From here on, the text goes to `later` as well. There is always more room.
                Stop::Full => later.push(Stop::Full, 0)?,
                Stop::Kind | Stop::Member => {
                    let mut left = members.clone();
                    left.go_to(spot.position);
                    if is_class && left.next().and_then(|entry| entry.name).is_some_and(is_hidden) {
                        spot.position += 1;
                    } else {
                        // There is something to learn, and for that, all others have to come in
                        // their order. This only happens a few times.
                        while let Some(entry) = left.next() {
                            take_member(entry, NONE, is_class, later)?;
                            left.go_on();
                        }
                        return Ok(Once::Done);
                    }
                }
                value => {
                    let is_dict = matches!(value, Stop::Dict(_));
                    let member = &shapes.members[spot.here as usize];
                    let (place, next) = (member.place, member.next);
                    later.push(value, place)?;
                    // If the last one was small, the next one is not left for later.
                    shapes.members[spot.here as usize].is_small = shapes.are_small(place, is_dict);
                    (spot.before, spot.here) = (spot.here, next);
                    spot.position += 1;
                }
            }
            let (is_there, at, members) = (later.mark() != start, spot.at, members.clone());
            let room = if is_there { later.room()? } else { &mut *room };
            spot.at = if is_there { 0 } else { at };
            stop = self.known_members::<_, PRETTY>(simd, members, shapes, room, spot);
            if is_there {
                later.fill(mem::replace(&mut spot.at, at));
            }
        }
    }

    /// The same as `dict_at_once` for a dict that has to be in the order of its names. The line has
    /// to be at the start of the dict. If the order is not known, this returns `None`, and nothing of
    /// the dict is of any use.
    #[inline(always)]
    pub fn ordered_at_once<'py, S: Simd, const PRETTY: bool>(
        &self,
        simd: S,
        dict: &Bound<'py, PyDict>,
        shapes: &mut Shapes,
        place: u16,
        room: &mut [u8],
        line: &mut Line,
        later: &mut Later,
    ) -> Option<Once> {
        if later.prepare().is_err() {
            return Some(Once::NoMemory);
        }
        let mut section = Section::new();
        let _lock = Lock::new(dict, &mut section);
        // SAFETY: the same.
        let seen = unsafe { Dict::new(dict) };
        let (count, inside) = (seen.len(), (shapes, place));
        let result = if let Some(members) = seen.members() {
            self.all_in_order::<_, PRETTY>(simd, members, count, inside, room, line, later)
        } else if let Some(members) = seen.shared_members() {
            self.all_in_order::<_, PRETTY>(simd, members, count, inside, room, line, later)
        } else {
            let members = seen.hashed_members()?;
            self.all_in_order::<_, PRETTY>(simd, members, count, inside, room, line, later)
        };
        result.unwrap_or(Some(Once::NoMemory))
    }

    #[inline(always)]
    fn all_in_order<'a, 'py: 'a, S: Simd, const PRETTY: bool>(
        &self,
        simd: S,
        members: impl Walk<'a, 'py> + Clone,
        count: usize,
        (shapes, place): (&mut Shapes, u16),
        room: &mut [u8],
        line: &mut Line,
        later: &mut Later,
    ) -> Result<Option<Once>, NoMemory> {
        let Some(order) = order_of(&members, count, place, shapes) else { return Ok(None) };
        let stop = {
            let members = members.clone();
            self.ordered_members::<_, PRETTY>(simd, members, shapes, order, room, line)
        };
        match stop {
            Stop::End => {
                mem::forget(stop);
                Ok(Some(Once::Done))
            }
            Stop::Full if line.position == 0 => Ok(Some(Once::Full)),
            _ => self.rest_in_order::<_, PRETTY>(simd, members, stop, shapes, order, line, later),
        }
    }

    /// Goes on where the loop has stopped for the first time.
    #[inline(never)]
    fn rest_in_order<'a, 'py: 'a, S: Simd, const PRETTY: bool>(
        &self,
        simd: S,
        members: impl Walk<'a, 'py> + Clone,
        mut stop: Stop<'py>,
        shapes: &mut Shapes,
        order: u16,
        line: &mut Line,
        later: &mut Later,
    ) -> Result<Option<Once>, NoMemory> {
        let start = later.mark();
        loop {
            match stop {
                Stop::End => return Ok(Some(Once::Done)),
                // From the first stop on, the text goes to `later` as well.
                Stop::Full if later.mark() != start => {}
                Stop::Full => later.push(Stop::Full, 0)?,
                // All names have been there just now, and nobody else can change that.
                Stop::Kind => return Ok(None),
                value => {
                    let Some(&Turn { position, member: here }) =
                        shapes.turns(order).get(line.position)
                    else {
                        return Ok(None);
                    };
                    if let Stop::Member = value {
                        let Some(entry) = members.at(position as usize) else { return Ok(None) };
                        take_member(entry, here, false, later)?;
                    } else {
                        let is_dict = matches!(value, Stop::Dict(_));
                        let place = shapes.members[here as usize].place;
                        later.push(value, place)?;
                        // If the last one was small, the next one is not left for later.
                        shapes.members[here as usize].is_small = shapes.are_small(place, is_dict);
                    }
                    line.position += 1;
                }
            }
            let (at, members, room) = (line.at, members.clone(), later.room()?);
            line.at = 0;
            stop = self.ordered_members::<_, PRETTY>(simd, members, shapes, order, room, line);
            later.fill(mem::replace(&mut line.at, at));
        }
    }

    /// The same as `dict_at_once` for a dict whose names are not remembered. All of its values are
    /// at the place `shared`.
    #[inline(always)]
    pub fn strange_dict_at_once<'py, S: Simd, const PRETTY: bool>(
        &self,
        simd: S,
        dict: &Bound<'py, PyDict>,
        is_class: bool,
        inside: (&mut Shapes, u16),
        room: &mut [u8],
        line: &mut Line,
        later: &mut Later,
    ) -> Once {
        if later.prepare().is_err() {
            return Once::NoMemory;
        }
        let mut section = Section::new();
        let _lock = Lock::new(dict, &mut section);
        // SAFETY: the same.
        let seen = unsafe { Dict::new(dict) };
        let result = if let Some(members) = seen.members() {
            self.all_strangers::<_, PRETTY>(simd, members, is_class, inside, room, line, later)
        } else if let Some(members) = seen.shared_members() {
            self.all_strangers::<_, PRETTY>(simd, members, is_class, inside, room, line, later)
        } else if let Some(members) = seen.hashed_members() {
            self.all_strangers::<_, PRETTY>(simd, members, is_class, inside, room, line, later)
        } else {
            all_as_they_are(dict, is_class, later)
        };
        result.unwrap_or(Once::NoMemory)
    }

    #[inline(always)]
    fn all_strangers<'a, 'py: 'a, S: Simd, const PRETTY: bool>(
        &self,
        simd: S,
        members: impl Walk<'a, 'py> + Clone,
        is_class: bool,
        (shapes, shared): (&mut Shapes, u16),
        room: &mut [u8],
        line: &mut Line,
        later: &mut Later,
    ) -> Result<Once, NoMemory> {
        let start = later.mark();
        loop {
            let (is_there, at) = (later.mark() != start, line.at);
            let stop = {
                let room = if is_there { later.room()? } else { &mut *room };
                line.at = if is_there { 0 } else { at };
                let (members, inside) = (members.clone(), (&mut *shapes, shared));
                self.any_members::<_, PRETTY>(simd, members, is_class, room, line, inside)
            };
            if is_there {
                later.fill(mem::replace(&mut line.at, at));
            }
            match stop {
                Stop::End => return Ok(Once::Done),
                Stop::Full if is_there => {}
                Stop::Full if line.is_first => return Ok(Once::Full),
                Stop::Full => later.push(Stop::Full, 0)?,
                Stop::Kind | Stop::Member => {
                    // Its name is not a simple one, or it is hidden, and then there is nothing.
                    let mut left = members.clone();
                    left.go_to(line.position);
                    let Some(entry) = left.next() else { return Ok(Once::Done) };
                    let before = later.mark();
                    take_member(entry, NONE, is_class, later)?;
                    line.is_first &= later.mark() == before;
                    line.position += 1;
                }
                value => {
                    later.push(value, shared)?;
                    line.position += 1;
                }
            }
        }
    }

    /// Writes the items of a list or a tuple from this place on, like `items`. But this does not
    /// stop at each value that takes longer: some of them go to `later`, with everything that comes
    /// after them. The one that this returns comes after all of that.
    ///
    /// A short list is read in one go, so this can only stop before its first item: if there is no
    /// room for that, or if many numbers could start there.
    #[inline(always)]
    pub fn items_at_once<'py, S: Simd, const PRETTY: bool>(
        &self,
        simd: S,
        row: Row<'_, 'py>,
        look: usize,
        (shapes, place): (&mut Shapes, u16),
        room: &mut [u8],
        line: &mut Line,
        later: &mut Later,
    ) -> Result<Stop<'py>, NoMemory> {
        later.prepare()?;
        let mut section = Section::new();
        let _lock = Lock::of_row(row, &mut section);
        // SAFETY: the same as in `dict_at_once`.
        let items = unsafe { items_of(row) };
        let is_short =
            line.position == 0 && items.len() <= MOST_ITEMS && matches!(row, Row::List(_));
        let look = if is_short && !starts_with_numbers(items) { usize::MAX } else { look };
        let inside = (&mut *shapes, place);
        let stop = self.some_items::<_, PRETTY>(simd, items, look, room, line, inside);
        match stop {
            Stop::End => Ok(stop),
            Stop::Full if !is_short || line.position == 0 => Ok(stop),
            Stop::Float(_) | Stop::List(_) | Stop::Tuple(_) if line.position >= look => Ok(stop),
            _ => {
                let (how, inside) = ((look, is_short), (shapes, place));
                self.rest_of_items::<_, PRETTY>(simd, items, stop, how, inside, line, later)
            }
        }
    }

    #[inline(never)]
    fn rest_of_items<'py, S: Simd, const PRETTY: bool>(
        &self,
        simd: S,
        items: Items<'_, 'py>,
        mut stop: Stop<'py>,
        (look, is_short): (usize, bool),
        (shapes, place): (&mut Shapes, u16),
        line: &mut Line,
        later: &mut Later,
    ) -> Result<Stop<'py>, NoMemory> {
        let start = later.mark();
        let mut left = MOST_ITEMS;
        while is_short || left > 0 {
            match stop {
                Stop::Full if is_short && later.mark() != start => {}
                // From here on, the text goes to `later` as well. There is always more room.
                Stop::Full if is_short => later.push(Stop::Full, 0)?,
                Stop::End | Stop::Full | Stop::Kind | Stop::Member => break,
                Stop::Float(_) | Stop::List(_) | Stop::Tuple(_) if line.position >= look => break,
                value => {
                    later.push(value, 0)?;
                    line.position += 1;
                    left = left.saturating_sub(1);
                }
            }
            let (at, room) = (line.at, later.room()?);
            line.at = 0;
            let inside = (&mut *shapes, place);
            stop = self.some_items::<_, PRETTY>(simd, items, look, room, line, inside);
            later.fill(mem::replace(&mut line.at, at));
        }
        Ok(stop)
    }

    /// Takes the numbers out of some items from this position on: one out of each if `N` is 1, or
    /// else `N` of them, because then the items are lists or tuples themselves. If that is 0, they
    /// have `row` numbers. This stops at any other item, and after so many of them.
    ///
    /// `add` gets each number, and whether it is a whole one. It must not do anything else than to
    /// put it somewhere.
    #[inline(always)]
    pub fn numbers<const N: usize>(
        &self,
        items: Row<'_, '_>,
        position: usize,
        row: usize,
        most: usize,
        mut add: impl FnMut(f64, bool),
    ) -> Found {
        let mut section = Section::new();
        let _lock = Lock::of_row(items, &mut section);
        // SAFETY: the same as in `dict_at_once`.
        let items = unsafe { items_of(items) }.get(position..).unwrap_or_default();
        let mut count = 0;
        for &item in items.iter().take(most) {
            let Some(item) = item else { break };
            if N == 1 {
                let Some((number, is_whole)) = number_of(item) else { break };
                add(number, is_whole);
            } else {
                let mut numbers = [(0.0, false); LONGEST_ROW];
                let row = if N == 0 { row } else { N };
                let Some(numbers) = numbers.get_mut(..row) else { break };
                if !numbers_of(item, numbers) {
                    break;
                }
                numbers.iter().for_each(|&(number, is_whole)| add(number, is_whole));
            }
            count += 1;
        }
        Found { count, is_all: count == items.len() }
    }
}

/// Could these be many numbers or rows of them? The first one shows it.
#[inline(always)]
fn starts_with_numbers(items: Items<'_, '_>) -> bool {
    let Some(&Some(first)) = items.first() else { return false };
    if first.as_float().is_some() {
        return items.len() >= FEW;
    }
    first.as_list().is_some() || first.as_tuple().is_some()
}

/// # Safety
///
/// If this is a list, there has to be a `Lock` for it as long as the items are in use.
#[inline(always)]
unsafe fn items_of<'a, 'py>(row: Row<'a, 'py>) -> Items<'a, 'py> {
    // SAFETY: the caller promises it, and a tuple never changes.
    unsafe {
        match row {
            Row::List(list) => List::new(list).items(),
            Row::Tuple(tuple) => Tuple::new(tuple).items(),
        }
    }
}

/// A number, and whether it is a whole one. There is `None` for all other values, and for whole
/// numbers that are too large to have each of them as a float.
#[inline(always)]
fn number_of(value: Seen<'_, '_>) -> Option<(f64, bool)> {
    if let Some(number) = value.as_float() {
        return Some((number, false));
    }
    let number = value.as_whole()?;
    if number.count_and_sign().0 == 0 {
        return Some((0.0, true));
    }
    let (size, is_negative) = number.size_and_sign()?;
    let number = if is_negative { -(size as f64) } else { size as f64 };
    (size <= LARGEST_WHOLE).then_some((number, true))
}

/// Fills all of this with the numbers of a list or a tuple. Returns `false` if there are not just as
/// many, or if somebody else is using the list right now.
#[inline(always)]
fn numbers_of(value: Seen<'_, '_>, numbers: &mut [(f64, bool)]) -> bool {
    let lock;
    let items = if let Some(list) = value.as_list() {
        lock = Lock::now(value);
        if lock.is_none() {
            return false;
        }
        list.items()
    } else if let Some(tuple) = value.as_tuple() {
        tuple.items()
    } else {
        return false;
    };
    items.len() == numbers.len()
        && items.iter().zip(numbers).all(|(&item, place)| match item.and_then(number_of) {
            Some(number) => {
                *place = number;
                true
            }
            None => false,
        })
}

/// Lets Python say what is in a dict that is of no known kind. There has to be a `Lock` for it.
#[cold]
#[inline(never)]
fn all_as_they_are(
    dict: &Bound<'_, PyDict>,
    is_class: bool,
    later: &mut Later,
) -> Result<Once, NoMemory> {
    let mut position = 0;
    // These can be dropped again right away, because the dict still has both of them.
    while let Some((name, value)) = check::next(dict, &mut position) {
        // SAFETY: this only looks at the characters of a name, and those never change.
        if !is_class || !is_hidden(unsafe { Seen::new(&name) }) {
            later.push_member(name, value, NONE)?;
        }
    }
    Ok(Once::Done)
}
