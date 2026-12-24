//! Writing dicts in the order of their names.
//!
//! Most dicts have the same names as others that were there before them. For those, the order is
//! known, and there is nothing to sort any more.

use std::convert::Infallible;

use boltjson::__open::{Out, Simd};
use peek::shapes::{NONE, Turn};
use peek::{Direct, HAS_LOCK, Spot};
#[cfg(not(Py_GIL_DISABLED))]
use peek::{Line, Stop};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyString};

use crate::memory::{collect, no_memory};
use crate::write::Writer;
use crate::write::steep::Rest;

/// If a dict does not have more members than this, it takes hardly any time to look if all of its
/// names are still there.
#[cfg(not(Py_GIL_DISABLED))]
const FEW_NAMES: usize = 64;

/// The text of a name that has been collected.
fn text_of<'a>(name: &'a Bound<'_, PyAny>) -> PyResult<&'a str> {
    name.cast::<PyString>()?.to_str()
}

/// The first eight bytes of a text. The numbers of two texts are in the same order as the texts, but
/// they can be the same.
fn start_of(text: &str) -> u64 {
    let mut start = [0; 8];
    let len = text.len().min(8);
    start[..len].copy_from_slice(&text.as_bytes()[..len]);
    u64::from_be_bytes(start)
}

impl<'py, S: Simd, O: Out<Full = Infallible>, const PRETTY: bool> Writer<'_, 'py, S, O, PRETTY> {
    #[inline(never)]
    pub(super) fn sorted(
        &mut self,
        dict: &Bound<'py, PyDict>,
        place: u16,
        #[cfg_attr(not(Py_GIL_DISABLED), allow(unused_mut))] mut at: usize,
    ) -> Option<usize> {
        if let Some(direct) = self.direct
            && !self.is_steep()
        {
            // Without the global lock, the dict could be another one as soon as its order is known.
            #[cfg(Py_GIL_DISABLED)]
            if let Some(end) = self.sorted_at_once(direct, dict, place, &mut at)? {
                return Some(end);
            }
            #[cfg(not(Py_GIL_DISABLED))]
            if let Some(order) = self.direct_order(direct, dict, place) {
                return self.direct_sorted(direct, dict, place, order, at);
            }
        }
        self.usual_sorted(dict, place, at)
    }

    /// The order of the names, if all of them are known by now.
    #[cfg(not(Py_GIL_DISABLED))]
    #[inline(always)]
    fn direct_order(
        &mut self,
        direct: &Direct,
        dict: &Bound<'py, PyDict>,
        place: u16,
    ) -> Option<u16> {
        let last = self.known.shapes.last_order(place);
        if last != 0 && direct.has_names(dict, &self.known.shapes, last) {
            return Some(last);
        }
        self.new_order(direct, dict, place)
    }

    /// The same if it is not the one of the last dict at this place. All that is new gets learned.
    #[inline(never)]
    pub(super) fn new_order(
        &mut self,
        direct: &Direct,
        dict: &Bound<'py, PyDict>,
        place: u16,
    ) -> Option<u16> {
        let here = self.known.shapes.first(place)?;
        #[cfg(not(Py_GIL_DISABLED))]
        let calls = self.known.calls;
        let mut spot = Spot { place, position: 0, here, before: NONE, at: 0, depth: 0 };
        while !direct.names(dict, &mut self.known.shapes, &mut spot) {
            let (name, value) = direct.member(dict, &mut spot.position)?;
            spot.before = self.known.find_or_miss(&name, &value, place, spot.before)?;
            spot.here = self.known.shapes.members[spot.before as usize].next;
        }
        self.known.shapes.were_known(place, true);
        let mut order = self.known.order_after(dict.py(), spot.before)?;
        if spot.position != dict.len() {
            // Some members have been deleted, so the others are not where they would be.
            #[cfg(not(Py_GIL_DISABLED))]
            if self.in_use.contains(&self.known.shapes.order_with_gaps(place)) {
                return None;
            }
            if !self.known.shapes.has_room_for_orders() {
                return None;
            }
            let (mut position, mut positions) = (0, Vec::new());
            while direct.member(dict, &mut position).is_some() {
                positions.push(u16::try_from(position - 1).ok()?);
            }
            // Somebody can have changed the dict meanwhile.
            if positions.len() != self.known.shapes.turns(order).len() {
                return None;
            }
            order = self.known.shapes.add_order_with_gaps(place, order, &positions);
        }
        // Without the global lock, somebody else has to look at the names again in any case.
        #[cfg(not(Py_GIL_DISABLED))]
        if self.known.calls != calls && !direct.has_names(dict, &self.known.shapes, order) {
            return None;
        }
        self.known.shapes.set_last_order(place, order);
        Some(order)
    }

    #[cfg(not(Py_GIL_DISABLED))]
    #[inline(always)]
    fn direct_sorted(
        &mut self,
        direct: &Direct,
        dict: &Bound<'py, PyDict>,
        place: u16,
        order: u16,
        at: usize,
    ) -> Option<usize> {
        let (count, mut calls) = (dict.len(), self.known.calls);
        let has_gaps = self.known.shapes.order_with_gaps(place) == order;
        if has_gaps {
            self.in_use.push(order);
        }
        self.depth += 1;
        let mut line = Line { position: 0, at, is_first: true, depth: self.depth };
        loop {
            let (shapes, room) = (&mut self.known.shapes, self.out.all());
            let stop = direct.ordered::<_, PRETTY>(self.simd, dict, shapes, order, room, &mut line);
            match stop {
                Stop::End => {
                    std::mem::forget(stop);
                    break;
                }
                Stop::Full => {
                    self.make_room(&mut line.at);
                    continue;
                }
                Stop::Kind => return self.changed(),
                Stop::Member => {
                    let Turn { position, member } = self.known.shapes.turns(order)[line.position];
                    let member_at = direct.member(dict, &mut (position as usize));
                    let Some((name, value)) = member_at else { return self.changed() };
                    let is_first = line.position == 0;
                    line.at = self.known_member(member, &name, &value, is_first, line.at)?;
                }
                value => {
                    let here = self.known.shapes.turns(order)[line.position].member;
                    let inside = self.known.shapes.members[here as usize].place;
                    line.at = self.stopped(value, inside, line.at)?;
                }
            }
            line.position += 1;
            if self.known.calls != calls {
                if count > FEW_NAMES || !direct.has_names(dict, &self.known.shapes, order) {
                    line.at = self.rest_of_sorted(dict, count, order, line)?;
                    break;
                }
                calls = self.known.calls;
            }
        }
        if has_gaps {
            self.in_use.pop();
        }
        self.depth -= 1;
        Some(self.close(*b"{}", false, line.at))
    }

    /// Writes the other members after some Python code has run. It can have changed the dict.
    #[cfg(not(Py_GIL_DISABLED))]
    #[cold]
    #[inline(never)]
    fn rest_of_sorted(
        &mut self,
        dict: &Bound<'py, PyDict>,
        count: usize,
        order: u16,
        mut line: Line,
    ) -> Option<usize> {
        loop {
            if peek::has_changed(dict, count) {
                return self.changed();
            }
            let turn = self.known.shapes.turns(order).get(line.position);
            let Some(&Turn { member, .. }) = turn else { break };
            let name = self.known.shapes.members[member as usize].name.as_ref()?;
            let name = name.bind(dict.py()).clone().into_any();
            let value = self.value_now(dict, &name)?;
            line.at = self.known_member(member, &name, &value, line.position == 0, line.at)?;
            line.position += 1;
        }
        Some(line.at)
    }

    /// The value that comes with this name now.
    fn value_now(
        &mut self,
        dict: &Bound<'py, PyDict>,
        name: &Bound<'py, PyAny>,
    ) -> Option<Bound<'py, PyAny>> {
        match self.good(dict.get_item(name))? {
            None => self.error("dictionary keys changed during iteration"),
            value => value,
        }
    }

    /// Goes the long way, which works for every dict.
    #[inline(never)]
    fn usual_sorted(
        &mut self,
        dict: &Bound<'py, PyDict>,
        place: u16,
        mut at: usize,
    ) -> Option<usize> {
        let (start, first_key, calls) = (self.held.len(), self.keys.len(), self.known.calls);
        let had_others = self.hold(dict)?;
        let count = self.held.len() - start;
        let is_steep = self.is_steep();
        let order = if (self.direct.is_none() || !HAS_LOCK) && !had_others && !is_steep {
            self.order_of_held(dict.py(), start, place)
        } else {
            None
        };
        if order.is_none() {
            self.sort_held(dict.py(), start)?;
        }
        if is_steep {
            let (held, keys) = (&self.held[start..], &self.keys[first_key..]);
            let members = keys.iter().map(|&(_, i)| {
                let (name, value) = &held[i];
                Rest::Member(name.clone(), value.clone())
            });
            let members = collect(members);
            let members = self.good(members)?;
            self.held.truncate(start);
            self.keys.truncate(first_key);
            return self.later(*b"{}", members.into_iter(), at);
        }
        self.depth += 1;
        let shared = self.known.shapes.shared(place);
        // If a name was no str, Python code has made one of it, and that is not in the dict.
        let can_change = HAS_LOCK && !had_others;
        for i in 0..count {
            let (position, member) = match order.map(|order| self.known.shapes.turns(order)[i]) {
                Some(Turn { position, member }) => (position as usize, member),
                None => (self.keys[first_key + i].1, NONE),
            };
            let (name, mut value) = self.held[start + position].clone();
            if can_change && self.known.calls != calls {
                if dict.len() != count {
                    return self.changed();
                }
                value = self.value_now(dict, &name)?;
            }
            at = if member == NONE {
                let at = self.name(&name, i == 0, at)?;
                self.value(&value, shared, at)?
            } else {
                self.known_member(member, &name, &value, i == 0, at)?
            };
        }
        if can_change && dict.len() != count {
            return self.changed();
        }
        self.held.truncate(start);
        self.keys.truncate(first_key);
        self.depth -= 1;
        Some(self.close(*b"{}", count == 0, at))
    }

    /// Collects the members of a dict at the end of `held`. Those names that are no str are turned
    /// into one. Returns if there were any.
    fn hold(&mut self, dict: &Bound<'py, PyDict>) -> Option<bool> {
        let start = self.held.len();
        // Finding the names can run Python code, so have all members first.
        let members = peek::members(dict);
        for member in self.good(members)? {
            if self.held.try_reserve(1).is_err() {
                return self.fail(no_memory());
            }
            self.held.push(member);
        }
        let mut had_others = false;
        for i in start..self.held.len() {
            if !self.held[i].0.is_exact_instance_of::<PyString>() {
                let name = self.held[i].0.clone();
                self.held[i].0 = self.name_as_text(&name)?;
                had_others = true;
            }
        }
        Some(had_others)
    }

    /// The same as `direct_order` for a dict whose members are `held` from `start` on.
    #[inline(always)]
    fn order_of_held(&mut self, py: Python<'py>, start: usize, place: u16) -> Option<u16> {
        let mut here = self.known.shapes.first(place)?;
        let mut before = NONE;
        for (name, value) in &self.held[start..] {
            if self.known.shapes.members[here as usize].name_address() != name.as_ptr() as usize {
                here = self.known.find_or_miss(name, value, place, before)?;
            }
            before = here;
            here = self.known.shapes.members[here as usize].next;
        }
        self.known.shapes.were_known(place, true);
        self.known.order_after(py, before)
    }

    /// Finds the order of the members that are `held` from `start` on, and puts it at the end of
    /// `keys`.
    fn sort_held(&mut self, py: Python<'py>, start: usize) -> Option<()> {
        let first = self.keys.len();
        for i in start..self.held.len() {
            let key = match text_of(&self.held[i].0) {
                Ok(text) => start_of(text),
                Err(error) => return self.not_utf_8(py, error),
            };
            if self.keys.try_reserve(1).is_err() {
                return self.fail(no_memory());
            }
            self.keys.push((key, i - start));
        }
        let held = &self.held[start..];
        let text = |i: usize| text_of(&held[i].0).unwrap_or_default();
        self.keys[first..].sort_unstable_by(|&(a, i), &(b, j)| {
            a.cmp(&b).then_with(|| text(i).cmp(text(j))).then(i.cmp(&j))
        });
        Some(())
    }
}
