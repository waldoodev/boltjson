//! Finds out what is left of an object after it was read.
//!
//! A class leaves out all members that it does not know, and that is fine. But if the object could
//! be for several classes, then another one can know more of it, and not fit because one of its
//! values is written in another way. Then the rest is gone, and nobody notices. So with
//! `repair=True`, this counts how many of the names that somebody knows are still there. If one of
//! the classes knows more than that, the object is looked at again.
//!
//! For what somebody else has read, like pydantic, the value tells which class an object was made
//! for. Somebody's own functions can make anything of it. Then it only counts what the types say.

use std::cmp::Reverse;
use std::collections::HashSet;

use boltjson::__open::Ahead;
use pyo3::exceptions::PyException;
use pyo3::intern;
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyDict, PyList, PySequence, PyString};

use crate::read::read;
use crate::typed::inside::{DEEPEST, Inside, Known};
use crate::typed::plan::{Kind, Object, Plan, Want};

/// A list or an object of the document: where it starts and ends.
#[derive(Clone, Copy)]
pub(crate) struct Part {
    pub start: usize,
    pub end: usize,
    pub is_object: bool,
}

/// How long the text of this value is, and if it is an object. There is nothing if it is a single
/// value.
fn part_of(text: &[u8]) -> Option<(usize, bool)> {
    matches!(text.first(), Some(b'{' | b'[')).then(|| (text.len(), text[0] == b'{'))
}

/// What is not there any more of something that was read.
#[derive(Clone, Default)]
pub(crate) struct Lost {
    /// All names in these parts of the document are gone. Each one goes from where the value of its
    /// first member starts to where the last one ends, and nothing is in there twice.
    parts: Vec<(usize, usize)>,
    /// Nobody knows what has become of something in it.
    pub is_unclear: bool,
}

/// Is less left of an object than what one of these classes knows?
fn is_less(
    plan: &Plan,
    classes: &[Want],
    (known, names): (&[Known], &[usize]),
    lost: &[(usize, usize)],
) -> bool {
    // A name is known by the place where its member ends.
    let before = |place: usize| names.partition_point(|name| *name <= place);
    let gone = lost.iter().map(|&(start, end)| before(end) - before(start)).sum::<usize>();
    let left = (names.len() - gone) as u32;
    classes.iter().zip(known).any(|(class, known)| {
        // A dict is only for objects that do not fit, or that no class knows anything of. And that
        // is clear before anybody counts.
        known.names > left && plan.node(*class).object.values().is_none()
    })
}

/// What a list or an object of the document was read as.
pub(crate) enum Became {
    /// This one of the classes that it could be for.
    Class(Want),
    /// Somebody else has read it, and this is lost.
    Lost(Lost),
}

/// The document on one side. What was made of it comes with each question.
pub(crate) struct Losses<'a, 'p> {
    plan: &'p Plan,
    text: &'p [u8],
    inside: &'a mut Inside<'p>,
    ahead: &'a mut dyn Ahead,
    /// What is known already about lists and objects in there, in the order of their places.
    became: &'a [(usize, Became)],
    /// If only these names count, then nothing else is looked at.
    names: Option<Vec<usize>>,
    /// What was found so far.
    lost: Lost,
    /// Something in there is not exactly what the text says, so what is around it is not either.
    is_changed: bool,
}

/// There is no need to go on.
enum Stop {
    /// Another class knows more of an object than what is left of it.
    Worse,
    Error(PyErr),
}

impl From<PyErr> for Stop {
    fn from(error: PyErr) -> Self {
        Stop::Error(error)
    }
}

type Result<T> = std::result::Result<T, Stop>;

/// What was made of a part of the document. There is nothing if it was not somebody else who has
/// read it. And if somebody else has, then nobody can be sure that there is a value.
type Made<'py> = Option<Option<Bound<'py, PyAny>>>;

impl<'a, 'p> Losses<'a, 'p> {
    pub fn new(
        plan: &'p Plan,
        text: &'p [u8],
        inside: &'a mut Inside<'p>,
        ahead: &'a mut dyn Ahead,
        became: &'a [(usize, Became)],
    ) -> Self {
        let (names, lost) = (None, Lost::default());
        Losses { plan, text, inside, ahead, became, names, lost, is_changed: false }
    }

    /// Somebody else has made this value. Returns what is lost, or nothing if there is an object in
    /// it that another class knows more of.
    pub fn of_value(
        mut self,
        part: Part,
        want: Want,
        value: &Bound<'_, PyAny>,
    ) -> PyResult<Option<Lost>> {
        match self.look(part, want, Some(Some(value.clone())), DEEPEST) {
            Ok(()) => Ok(Some(self.lost)),
            Err(Stop::Worse) => Ok(None),
            Err(Stop::Error(error)) => Err(error),
        }
    }

    /// The object at this place was read as one of these classes, or as a dict. Does one of them
    /// know more than what is left of it?
    pub fn is_worse(&mut self, start: usize, now: Want, classes: &[Want]) -> PyResult<bool> {
        let (plan, place) = (self.plan, (start, true));
        // The values of a dict can know some names as well, only that it is never better than a
        // class.
        let is_dict = classes.iter().all(|class| class.node() != now.node());
        let all: Vec<_> = classes.iter().copied().chain(is_dict.then_some(now)).collect();
        let (known, names) = self.inside.names_for(plan, &mut *self.ahead, place, &all, true);
        let known = known.to_vec();
        self.names = Some(names.to_vec());
        // It does not matter where it ends, because all of these names are in there.
        let part = Part { start, end: usize::MAX, is_object: true };
        let found = self.look(part, now, None, DEEPEST);
        let names = self.names.take().unwrap_or_default();
        match found {
            Ok(()) => Ok(is_less(plan, classes, (&known, &names), &self.lost.parts)),
            Err(Stop::Worse) => Ok(true),
            Err(Stop::Error(error)) => Err(error),
        }
    }

    fn look(&mut self, part: Part, want: Want, value: Made<'_>, depth: usize) -> Result<()> {
        let is_needed = self.names.as_ref().is_none_or(|names| {
            let next = names.partition_point(|name| *name <= part.start);
            names.get(next).is_some_and(|name| *name <= part.end)
        });
        // If nobody knows any names in there, then nobody leaves them out.
        if !is_needed || !self.plan.has_names(want) {
            return Ok(());
        }
        if value.is_none()
            && let Some(Became::Lost(lost)) = self.became(part.start)
        {
            self.lost.parts.extend_from_slice(&lost.parts);
            self.lost.is_unclear |= lost.is_unclear;
            return Ok(());
        }
        let value = match value {
            Some(Some(value)) => Some(without_roots(value)?),
            value => value,
        };
        let is_there = depth > 0 && !matches!(value, Some(None));
        let value = value.flatten();
        let back = self.ahead.go_into(part.start);
        let (first, was_unclear) = (self.lost.parts.len(), self.lost.is_unclear);
        let was_changed = std::mem::take(&mut self.is_changed);
        let mut is_clear = match part.is_object {
            _ if !is_there => Ok(false),
            true => self.look_at_object(part, want, value.as_ref(), depth - 1),
            false => self.look_at_items(want, value.as_ref(), depth - 1),
        };
        let is_fine = matches!(is_clear, Ok(true)) && self.lost.parts.len() == first;
        if let Some(value) = value.filter(|_| !is_fine && !self.is_changed) {
            // It could have become something else, where nothing is left out.
            let text = self.text.get(part.start..part.end).unwrap_or_default();
            self.is_changed = !is_plain(text, &value)?;
            if !self.is_changed {
                self.lost.parts.truncate(first);
                self.lost.is_unclear = was_unclear;
                is_clear = Ok(true);
            }
        }
        if let Ok(false) = is_clear {
            // Then it should be all that the types know, and nothing else.
            let place = (part.start, part.is_object);
            let ahead = &mut *self.ahead;
            let (_, names) = self.inside.names_for(self.plan, ahead, place, &[want], false);
            let starts = std::iter::once(part.start).chain(names.iter().copied());
            let ends = names.iter().map(|name| name - 1).chain([part.end - 1]);
            self.lost.parts.extend(starts.zip(ends));
            self.lost.is_unclear = true;
        }
        self.is_changed |= was_changed;
        self.ahead.go_back(back);
        is_clear.map(|_| ())
    }

    fn became(&self, start: usize) -> Option<&'a Became> {
        let became = self.became;
        let at = became.binary_search_by_key(&start, |(at, _)| *at).ok()?;
        Some(&became[at].1)
    }

    /// The last list or object that the look ahead came to, if it is so long.
    fn last(&self, (size, is_object): (usize, bool)) -> Part {
        let end = self.ahead.place();
        Part { start: end - size, end, is_object }
    }

    /// Returns if it is clear what has become of the list.
    fn look_at_items(
        &mut self,
        list: Want,
        value: Option<&Bound<'_, PyAny>>,
        depth: usize,
    ) -> Result<bool> {
        // Nobody knows the order of a set.
        let items = value.map(|value| value.cast::<PySequence>()).transpose();
        let Ok(items) = items else { return Ok(false) };
        let mut index = 0;
        while let Some(text) = self.ahead.item() {
            if let Some(part) = part_of(text) {
                let item = items.map(|items| there(items.get_item(index).map(Some))).transpose()?;
                self.look(self.last(part), self.plan.item_of(list, index), item, depth)?;
            }
            index += 1;
        }
        Ok(true)
    }

    /// The same for an object.
    fn look_at_object(
        &mut self,
        part: Part,
        want: Want,
        value: Option<&Bound<'_, PyAny>>,
        depth: usize,
    ) -> Result<bool> {
        let Some(class) = self.class_at(part.start, want, value)? else { return Ok(false) };
        let (plan, first) = (self.plan, self.lost.parts.len());
        let is_clear = match plan.node(class).object.values() {
            Some(values) => self.look_at_values(values, value, depth)?,
            None => self.look_at_members(class, value, depth)?,
        };
        let classes = plan.node(want).object.parts().map_or(&[][..], |parts| &parts.classes);
        if is_clear && classes.len() > 1 && self.lost.parts.len() > first {
            // Pydantic has taken this class, but does another one know more?
            let (ahead, place) = (&mut *self.ahead, (part.start, true));
            let known = self.inside.names_for(plan, ahead, place, classes, true);
            if is_less(plan, classes, known, &self.lost.parts[first..]) {
                return Err(Stop::Worse);
            }
        }
        Ok(is_clear)
    }

    /// The same if it was read as this class.
    fn look_at_members(
        &mut self,
        class: Want,
        value: Option<&Bound<'_, PyAny>>,
        depth: usize,
    ) -> Result<bool> {
        /// A member with its right name.
        struct Member {
            want: Want,
            /// Where the name comes in the class.
            name: usize,
            value: (usize, usize),
            part: Option<Part>,
        }
        let object = &self.plan.node(class).object;
        let Some(members) = object.members() else { return Ok(false) };
        let (mut right, mut loose, mut is_empty) = (Vec::<Member>::new(), Vec::new(), true);
        let others = value.filter(|_| object.keeps_all()).map(others_of).transpose()?.flatten();
        while let Some((name, text)) = self.ahead.member() {
            is_empty = false;
            let (size, part, found) = (text.len(), part_of(text), members.find(name));
            let is_known = found.is_some_and(|want| !want.is_nobody());
            let is_right = is_known && found.is_some_and(|want| !want.has(Want::LOOSE));
            // Another name of a member that is there is never kept.
            let is_kept = match &others {
                Some(others) if !is_right => {
                    others.contains(PyString::from_bytes(others.py(), name)?)?
                }
                _ => object.keeps_all() && (is_known || found.is_none()),
            };
            let name = members.place_of(name);
            let end = self.ahead.place();
            let value = (end - size, end);
            match found.filter(|_| is_known) {
                Some(want) if is_right => {
                    let part = part.map(|part| self.last(part));
                    right.push(Member { want, name, value, part });
                }
                want => {
                    loose.extend(want.map(Want::slot));
                    if !is_kept {
                        self.lost.parts.push(value);
                    }
                }
            }
        }
        // If a member has several names, then the first one in the order of the class counts. And
        // if the same name comes several times, it is the last one.
        right.sort_unstable_by_key(|it| (it.want.slot(), Reverse(it.name), it.value));
        let is_there = |slot: &usize| right.binary_search_by_key(slot, |it| it.want.slot()).is_ok();
        // If it knows nothing of the object and keeps none of it, then the right one could be inside
        // of it.
        let is_kept = others.map_or(object.keeps_all(), |others| !others.is_empty());
        let is_new = right.is_empty() && !is_empty && !is_kept;
        if is_new || !loose.iter().all(is_there) {
            return Err(Stop::Worse);
        }
        for (i, member) in right.iter().enumerate() {
            if right.get(i + 1).is_some_and(|next| next.want.slot() == member.want.slot()) {
                self.lost.parts.push(member.value);
            } else if let Some(part) = member.part {
                let inside = value.zip(object.parts()).map(|(value, parts)| {
                    member_of(value, parts.called(member.want).bind(value.py()))
                });
                self.look(part, member.want, inside.transpose()?, depth)?;
            }
        }
        Ok(true)
    }

    /// The same for a dict that keeps all names.
    fn look_at_values(
        &mut self,
        want: Want,
        value: Option<&Bound<'_, PyAny>>,
        depth: usize,
    ) -> Result<bool> {
        if !self.plan.has_names(want) {
            return Ok(true);
        }
        let dict = value.map(|value| value.cast::<PyDict>()).transpose();
        let Ok(dict) = dict else { return Ok(false) };
        let values = dict.map(|dict| (dict, dict.values()));
        let mut index = 0;
        while let Some((name, text)) = self.ahead.member() {
            if let Some(part) = part_of(text) {
                let value = values.as_ref().map(|(dict, values)| {
                    let value = member_of(dict, &PyString::from_bytes(dict.py(), name)?)?;
                    // The names can be numbers now, but their order is still that of the text.
                    PyResult::Ok(value.or_else(|| values.get_item(index).ok()))
                });
                self.look(self.last(part), want, value.transpose()?, depth)?;
            }
            index += 1;
        }
        Ok(true)
    }

    /// Finds out which class the object at this place has become.
    fn class_at(
        &mut self,
        start: usize,
        want: Want,
        value: Option<&Bound<'_, PyAny>>,
    ) -> Result<Option<Want>> {
        let object = &self.plan.node(want).object;
        if let Object::Several(_) = object {
            return Ok(match self.became(start) {
                Some(Became::Class(class)) => Some(*class),
                _ => None,
            });
        }
        let Some(parts) = object.parts().filter(|parts| !parts.classes.is_empty()) else {
            return Ok(Some(want));
        };
        let Some(value) = value else { return Ok(None) };
        let kind = value.get_type();
        let is_it = |one: &Kind| one.class.as_ref().is_some_and(|one| one.is(&kind));
        let options = parts.classes.iter().zip(&parts.kinds).filter(|(_, one)| is_it(one));
        let options: Vec<_> = options.collect();
        if let (Ok(dict), [_, _, ..]) = (value.cast::<PyDict>(), &*options) {
            for (class, one) in options {
                if self.could_make(start, *class, &one.needed, dict)? {
                    return Ok(Some(*class));
                }
            }
            return Ok(None);
        }
        Ok(options.first().map(|(class, _)| **class))
    }

    /// All kinds of dicts look the same. Only the names in this one can tell if it was made for the
    /// class.
    fn could_make(
        &mut self,
        start: usize,
        class: Want,
        needed: &[Py<PyString>],
        dict: &Bound<'_, PyDict>,
    ) -> Result<bool> {
        for name in needed {
            if !dict.contains(name)? {
                return Ok(false);
            }
        }
        let object = &self.plan.node(class).object;
        let parts = object.parts();
        let (mut known, mut others, mut is_there) = (HashSet::new(), HashSet::new(), true);
        let back = self.ahead.go_into(start);
        while let Some((name, _)) = self.ahead.member() {
            let member = parts.and_then(|parts| Some((parts, parts.members.find_exact(name)?)));
            match member.filter(|(_, member)| !member.is_nobody()) {
                Some((parts, member)) => {
                    known.insert(member.slot());
                    is_there &= dict.contains(parts.called(member))?;
                }
                None if object.keeps_all() => _ = others.insert(name.to_vec()),
                _ => {}
            }
        }
        self.ahead.go_back(back);
        Ok(is_there && known.len() + others.len() == dict.len())
    }
}

/// Is this exactly what the text says?
fn is_plain(text: &[u8], value: &Bound<'_, PyAny>) -> PyResult<bool> {
    if !value.is_exact_instance_of::<PyDict>() && !value.is_exact_instance_of::<PyList>() {
        return Ok(false);
    }
    let plain = read(value.py(), text, false)?;
    Ok(there(value.eq(plain).map(Some))?.unwrap_or_default())
}

/// The value of a member, if there is one.
fn member_of<'py>(
    value: &Bound<'py, PyAny>,
    name: &Bound<'py, PyString>,
) -> PyResult<Option<Bound<'py, PyAny>>> {
    match value.cast::<PyDict>() {
        Ok(dict) => dict.get_item(name),
        Err(_) => there(value.getattr_opt(name)),
    }
}

/// The members that this has kept without knowing them, if there is a place of its own for them.
fn others_of<'py>(value: &Bound<'py, PyAny>) -> PyResult<Option<Bound<'py, PyDict>>> {
    let others = there(value.getattr_opt(intern!(value.py(), "__pydantic_extra__")))?;
    Ok(others.and_then(|others| others.cast_into().ok()))
}

/// A root model is only another name for the value in it.
fn without_roots(value: Bound<'_, PyAny>) -> PyResult<Option<Bound<'_, PyAny>>> {
    let (py, mut value) = (value.py(), value);
    for _ in 0..DEEPEST {
        let is_root = there(value.get_type().getattr_opt(intern!(py, "__pydantic_root_model__")))?;
        if !is_root.is_some_and(|is_root| is_root.is(&*PyBool::new(py, true))) {
            return Ok(Some(value));
        }
        let Some(inside) = there(value.getattr_opt(intern!(py, "root")))? else { break };
        value = inside;
    }
    Ok(None)
}

/// If there is an error, then there is nothing to see.
fn there<T>(found: PyResult<Option<T>>) -> PyResult<Option<T>> {
    found.or_else(|error| {
        let is_usual = Python::attach(|py| error.is_instance_of::<PyException>(py));
        if is_usual { Ok(None) } else { Err(error) }
    })
}
