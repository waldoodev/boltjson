//! What the dicts of all documents so far have looked like.
//!
//! Dicts at the same place mostly have the same names in the same order, and Python has just one
//! string object for each of these names. So it is written down which name comes after which,
//! together with its text. As long as the names have the addresses they are expected to have,
//! there is nothing to look at and nothing to escape, only a few bytes to copy. If a value has
//! always been the same object so far, its text is copied along with the name.
//!
//! All of this only makes it faster. What is written never depends on it.

use std::collections::HashMap;

use pyo3::prelude::*;
use pyo3::types::PyString;

/// The room for the text of a member.
pub const TEXT: usize = 32;
/// No member.
pub const NONE: u16 = 0;
/// The place of the document itself.
pub const ROOT: u16 = 0;
/// The place of the objects of all classes that did not get their own.
const CLASSES: u16 = 1;
/// The place of all other values that did not get their own. What is inside of them is there as
/// well.
const OTHERS: u16 = 2;

/// How many members are remembered at most.
const MOST: usize = 4096;
/// There are no new places after so many. Then those that are already there have to do.
const MOST_PLACES: usize = 1 << 15;
/// The table is at most half full, so that most names are found at once.
const SLOTS: usize = 2 * MOST;
/// So far away from where it should be can a member be in the table.
const STEPS: usize = 16;
/// So many names are remembered for the dicts at one place.
const MOST_NAMES: u16 = 256;
/// After so many lists and dicts in a dict, the values of all others are taken to be alike.
const MOST_NESTED: u8 = 8;
/// If names at some place could not be remembered so often, do not look at them any more.
const MANY_MISSES: u8 = 8;
/// After so many dicts more, give it another try.
const PAUSE: u8 = 64;
/// So many names are in all remembered orders together at most.
const MOST_TURNS: usize = 1 << 16;

/// A member of some dict that has come up before.
#[repr(C, align(64))]
pub struct Member {
    /// What comes before its value: a bracket or a comma, the name in quotes and a colon. If
    /// there is a value that is always the same, it comes after that.
    pub text: [u8; TEXT],
    pub name: Option<Py<PyString>>,
    pub value: Option<Py<PyAny>>,
    /// The member that is expected after this one.
    pub next: u16,
    /// The member before this one, or the place of the dict if this is the first one.
    pub after: u16,
    /// The place of its value.
    pub place: u16,
    /// The last other object that had the same text as the name, more or less.
    pub stranger: u16,
    /// The order for the dicts that end with this member, or 0 if there is none yet. It is set by
    /// `Shapes::add_order`.
    pub order: u16,
    /// How long the text is without the value. If this is 0, only the first byte of it counts.
    pub len: u8,
    /// How long it is with the value.
    pub whole: u8,
    /// For how many values more it is watched if one comes twice in a row.
    pub watched: u8,
    /// The last of them, more or less.
    pub last: u8,
    /// How many values have been remembered.
    pub tries: u8,
    /// Is it worth it to write its value right away if that is a dict or a list? See `are_small`.
    #[cfg(Py_GIL_DISABLED)]
    pub is_small: bool,
}

impl Member {
    /// How often another value is remembered for a member.
    const TRIES: u8 = 8;

    pub const NONE: Member = Member {
        text: [0; TEXT],
        name: None,
        value: None,
        next: NONE,
        after: 0,
        place: 0,
        stranger: 0,
        order: 0,
        len: 0,
        whole: 0,
        watched: 0,
        last: 0,
        tries: 0,
        #[cfg(Py_GIL_DISABLED)]
        is_small: false,
    };

    /// The address of the name, or 0 if there is none.
    #[inline(always)]
    pub fn name_address(&self) -> usize {
        self.name.as_ref().map_or(0, |name| name.as_ptr() as usize)
    }

    /// The address of the value that is a part of the text, or 0 if there is none.
    #[inline(always)]
    pub fn value_address(&self) -> usize {
        self.value.as_ref().map_or(0, |value| value.as_ptr() as usize)
    }

    /// The name, if it is a part of the text.
    #[inline(always)]
    pub fn name_in_text(&self) -> Option<&[u8]> {
        self.text.get(2..(self.len as usize).checked_sub(2)?)
    }

    /// Is there none before it in its dict?
    #[inline(always)]
    pub fn is_first(&self) -> bool {
        self.text[0] == b'{'
    }

    /// Makes this the object that is expected as the name. It must have the same text.
    pub fn rename(&mut self, name: Bound<'_, PyString>) {
        let py = name.py();
        if let Some(old) = self.name.replace(name.unbind()) {
            drop(old.into_bound(py));
        }
    }

    /// Has to be called if the name is another object with the same text. Returns whether it is
    /// worth it to expect that one from now on. There are documents where each name is only there
    /// once, and that is another object each time. So it has to come twice.
    #[inline(always)]
    pub fn has_new_name(&mut self, address: usize) -> bool {
        let stranger = (address >> 4) as u16;
        std::mem::replace(&mut self.stranger, stranger) == stranger
    }

    /// Has to be called for each value as long as the member is watched. Returns whether this one
    /// is the same as the last one, so that it could be worth it to remember it.
    #[inline(always)]
    pub fn has_come_twice(&mut self, address: usize) -> bool {
        self.watched = self.watched.saturating_sub(1);
        let last = (address >> 4) as u8;
        std::mem::replace(&mut self.last, last) == last && self.tries < Self::TRIES
    }
}

/// Some place in documents where dicts can be.
#[derive(Clone, Copy, Default)]
struct Place {
    /// The first member of the dict that came last.
    first: u16,
    /// The place of all values in it that are alike.
    shared: u16,
    /// How many names are remembered.
    names: u16,
    /// How many of them had lists or dicts as values at first.
    nested: u8,
    /// How often in a row there have been names that are not remembered.
    misses: u8,
    /// The order of the last dict that was sorted, or 0 if there was none.
    order: u16,
    /// An order that only this place has, or 0 if there is none. It is for a dict with gaps.
    own: u16,
    /// Was the last list there small, and the last dict?
    #[cfg(Py_GIL_DISABLED)]
    are_small: [bool; 2],
}

/// Where a member is: in a dict at this place, after the member `before`, or as the first one if
/// that is `NONE`.
#[derive(Clone, Copy)]
pub struct Home {
    pub place: u16,
    pub before: u16,
}

impl Home {
    #[inline(always)]
    fn is_first(self) -> bool {
        self.before == NONE
    }

    /// See `Member::after`.
    #[inline(always)]
    pub fn after(self) -> u16 {
        if self.is_first() { self.place } else { self.before }
    }

    /// Where the search in the table starts. Python makes sure that the hashes of names are spread
    /// evenly.
    #[inline(always)]
    fn slot(self, hash: isize) -> usize {
        let after = self.after() as usize * 2 + self.is_first() as usize;
        (hash as usize ^ after.wrapping_mul(0x9E37_79B9)) % SLOTS
    }
}

/// What comes next if a dict is written in the order of its names.
#[derive(Clone, Copy)]
pub struct Turn {
    /// The number of the member in the dict.
    pub position: u16,
    pub member: u16,
}

/// All members that are known.
pub struct Shapes {
    pub members: Vec<Member>,
    /// The orders of the names, for dicts that have to be sorted. A member always comes after the
    /// same ones, so its number stands for a whole row of names.
    orders: Vec<Box<[Turn]>>,
    /// How long all of them are together.
    turns: usize,
    places: Vec<Place>,
    /// Where to find the member with some name after some other one.
    table: Box<[u16; SLOTS]>,
    /// The places of the values, by the place of the dict and the hash of the name. If two names
    /// have the same hash, they just share one.
    inside: HashMap<(u16, isize), u16>,
    /// How many names there have been that were too much for their place.
    refused: usize,
    /// Names that are not expected any more. See `rename_now_and_drop_later`.
    #[cfg(Py_GIL_DISABLED)]
    old_names: Vec<Py<PyString>>,
}

impl Default for Shapes {
    fn default() -> Self {
        // This way it is never on the stack.
        let table = vec![NONE; SLOTS].try_into().expect("it has the right size");
        let mut places = vec![Place::default(); 3];
        places[OTHERS as usize].shared = OTHERS;
        let (members, orders, inside) = (vec![Member::NONE], vec![Box::default()], HashMap::new());
        Shapes {
            members,
            orders,
            turns: 0,
            places,
            table,
            inside,
            refused: 0,
            #[cfg(Py_GIL_DISABLED)]
            old_names: Vec::new(),
        }
    }
}

impl Shapes {
    /// The first member that is expected at a place, or `None` if the names there are other ones
    /// each time.
    #[inline(always)]
    pub fn first(&mut self, place: u16) -> Option<u16> {
        let place = &mut self.places[place as usize];
        if place.misses >= MANY_MISSES {
            place.misses += 1;
            if place.misses < MANY_MISSES + PAUSE {
                return None;
            }
            place.misses = MANY_MISSES - 1;
        }
        Some(place.first)
    }

    /// Are the dicts at this place small, or else the lists? That means that there was nothing in
    /// the last one that takes longer to write, and that its text was not long.
    #[cfg(Py_GIL_DISABLED)]
    #[inline(always)]
    pub fn are_small(&self, place: u16, is_dict: bool) -> bool {
        self.places[place as usize].are_small[usize::from(is_dict)]
    }

    #[cfg(Py_GIL_DISABLED)]
    #[inline(always)]
    pub fn set_small(&mut self, place: u16, is_dict: bool, are_small: bool) {
        self.places[place as usize].are_small[usize::from(is_dict)] = are_small;
    }

    /// Has to be called after each dict: were all names of it known?
    #[inline(always)]
    pub fn were_known(&mut self, place: u16, were_known: bool) {
        let place = &mut self.places[place as usize];
        place.misses = if were_known { 0 } else { place.misses.saturating_add(1) };
    }

    /// Finds a member that has been there before. `has_name` says if it is the right one.
    #[inline(always)]
    pub fn find(&self, hash: isize, home: Home, has_name: impl Fn(&Member) -> bool) -> Option<u16> {
        let start = home.slot(hash);
        for i in 0..STEPS {
            let here = self.table[(start + i) % SLOTS];
            if here == NONE {
                return None;
            }
            let member = self.members.get(here as usize)?;
            let is_there = member.after == home.after() && member.is_first() == home.is_first();
            if is_there && has_name(member) {
                return Some(here);
            }
        }
        None
    }

    /// From now on, `here` is the member that is expected there.
    #[inline(always)]
    pub fn expect(&mut self, home: Home, here: u16) {
        if home.is_first() {
            self.places[home.place as usize].first = here;
        } else {
            self.members[home.before as usize].next = here;
        }
    }

    /// Makes this the object that is expected as the name of a member. It must have the same text.
    ///
    /// Nothing is dropped before `drop_old_names` is called, because this is for those who hold the
    /// lock of a dict.
    #[cfg(Py_GIL_DISABLED)]
    #[inline(never)]
    pub fn rename_now_and_drop_later(&mut self, here: u16, name: impl FnOnce() -> Py<PyString>) {
        // If there is no memory, the old one is as good as the new one.
        if self.old_names.try_reserve(1).is_ok() {
            let old = self.members[here as usize].name.replace(name());
            self.old_names.extend(old);
        }
    }

    /// Has to be called after each document.
    #[cfg(Py_GIL_DISABLED)]
    #[inline(always)]
    pub fn drop_old_names(&mut self) {
        if !self.old_names.is_empty() {
            self.old_names.clear();
        }
    }

    /// Adds a member whose name has this hash. If there is no room for it, this returns `None`.
    pub fn add(&mut self, hash: isize, home: Home, member: Member) -> Option<u16> {
        let here = self.members.len();
        let start = home.slot(hash);
        let mut slots = (start..start + STEPS).map(|i| i % SLOTS);
        let slot = slots.find(|&i| self.table[i] == NONE).filter(|_| here < MOST)?;
        self.table[slot] = here as u16;
        self.members.push(member);
        Some(here as u16)
    }

    /// The order of the last dict at this place, or 0 if there was none.
    #[inline(always)]
    pub fn last_order(&self, place: u16) -> u16 {
        self.places[place as usize].order
    }

    /// From now on, this is the last order at this place.
    pub fn set_last_order(&mut self, place: u16, order: u16) {
        self.places[place as usize].order = order;
    }

    /// The order for dicts with gaps that this place has right now, or 0 if there is none.
    #[inline(always)]
    pub fn order_with_gaps(&self, place: u16) -> u16 {
        self.places[place as usize].own
    }

    /// Adds an order for a dict at this place that has gaps, because some members have been
    /// deleted. Without the gaps, it would be `order`. These are the positions of all members that
    /// are left, and there have to be just as many of them.
    ///
    /// The one that the place has had before is gone after this. So nobody must be in the middle of
    /// it: a dict can be at the same place as another one that is around it.
    pub fn add_order_with_gaps(&mut self, place: u16, order: u16, positions: &[u16]) -> u16 {
        let with_gaps = |turn: &Turn| Turn { position: positions[turn.position as usize], ..*turn };
        let turns = self.turns(order).iter().map(with_gaps).collect::<Box<_>>();
        self.turns += turns.len();
        let own = self.places[place as usize].own;
        if own != 0 {
            let old = std::mem::replace(&mut self.orders[own as usize], turns);
            self.turns -= old.len();
            return own;
        }
        // There are at most two for each member.
        let order = self.orders.len() as u16;
        self.orders.push(turns);
        self.places[place as usize].own = order;
        order
    }

    /// The order for the dicts that end with this member, if it is known.
    #[inline(always)]
    pub fn order_after(&self, last: u16) -> Option<u16> {
        let order = self.members[last as usize].order;
        (order != 0).then_some(order)
    }

    #[inline(always)]
    pub fn turns(&self, order: u16) -> &[Turn] {
        &self.orders[order as usize]
    }

    /// The same, and all members as well.
    #[inline(always)]
    pub fn turns_and_members(&mut self, order: u16) -> (&[Turn], &mut [Member]) {
        (&self.orders[order as usize], &mut self.members)
    }

    /// The members of the dicts that end with this one, from the first one on.
    pub fn row(&self, last: u16) -> Vec<u16> {
        let (mut row, mut here) = (Vec::new(), last);
        while here != NONE {
            row.push(here);
            let member = &self.members[here as usize];
            here = if member.is_first() { NONE } else { member.after };
        }
        row.reverse();
        row
    }

    /// Remembers this order for the dicts that end with this member.
    pub fn add_order(&mut self, last: u16, turns: Box<[Turn]>) -> u16 {
        // There are at most two for each member.
        let order = self.orders.len() as u16;
        self.turns += turns.len();
        self.orders.push(turns);
        self.members[last as usize].order = order;
        order
    }

    /// Is there still room for more orders?
    pub fn has_room_for_orders(&self) -> bool {
        self.turns < MOST_TURNS
    }

    /// The place for the values of the members with this name in the dicts at this place. There is
    /// `None` if they have too many names.
    pub fn place_inside(&mut self, place: u16, hash: isize, is_nested: bool) -> Option<u16> {
        if let Some(&inside) = self.inside.get(&(place, hash)) {
            return Some(inside);
        }
        let home = &mut self.places[place as usize];
        if home.names >= MOST_NAMES {
            self.refused += 1;
            return None;
        }
        home.names += 1;
        home.nested = home.nested.saturating_add(is_nested as u8);
        let are_alike = home.nested > MOST_NESTED;
        let inside = if are_alike { self.shared(place) } else { self.add_place() };
        self.inside.insert((place, hash), inside);
        Some(inside)
    }

    /// The place of all values in a dict that are alike.
    pub fn shared(&mut self, place: u16) -> u16 {
        if self.places[place as usize].shared == ROOT {
            self.places[place as usize].shared = self.add_place();
        }
        self.places[place as usize].shared
    }

    /// A new place, or the one for all others if there is no room any more.
    fn add_place(&mut self) -> u16 {
        self.new_place().unwrap_or(OTHERS)
    }

    /// A new place for the objects of a class. As some of their attributes are not written, it must
    /// never be the place of a dict.
    pub fn add_class(&mut self) -> u16 {
        self.new_place().unwrap_or(CLASSES)
    }

    fn new_place(&mut self) -> Option<u16> {
        let place = self.has_room_for_places().then_some(self.places.len() as u16)?;
        self.places.push(Place::default());
        Some(place)
    }

    fn has_room_for_places(&self) -> bool {
        self.places.len() < MOST_PLACES
    }

    /// Most of what is in here is not needed any more, so it is better to start again.
    #[inline(always)]
    pub fn are_outdated(&self) -> bool {
        self.members.len() + self.refused >= MOST
            || !self.has_room_for_places()
            || !self.has_room_for_orders()
    }
}
