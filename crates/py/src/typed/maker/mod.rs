//! Making objects of the user's classes while a document is being read.

mod choosing;
mod making;
mod problem;
mod trial;
mod values;

use std::cell::Cell;
use std::ops::Range;

use boltjson::__open::{Ahead, Maker, Numbers, Pack, Wide};
use boltjson::{Error, ErrorKind};
use peek::HAS_LOCK;
use pyo3::prelude::*;
use pyo3::types::{
    PyBool, PyBytes, PyDict, PyFloat, PyFrozenSet, PyInt, PyList, PyNone, PySet, PyString, PyTuple,
};
use pyo3::{Borrowed, intern};

use crate::memory::Pause;
use crate::read::{wide_string, with_shared_names};
use crate::typed::losses::{Became, Losses, Part};
use crate::typed::maker::choosing::Tagged;
use crate::typed::maker::making::{call, fill};
use crate::typed::maker::problem::{Result, unfit, user};
use crate::typed::maker::trial::{Changes, Choosing, Contest, Exact};
use crate::typed::plan::{Class, List, Mode, Object, Parts, Plan, Pydantic, Want};

pub(crate) use self::choosing::{LIST, OBJECT, count_of, kind_of, without_escapes};
pub(crate) use self::making::{Members, Model, Source};
pub(crate) use self::problem::{Problem, is_about_value};

/// Makes what a plan says.
pub(crate) struct Typed<'py, 'p> {
    py: Python<'py>,
    plan: &'p Plan,
    text: &'p [u8],
    /// The same as an object of Python, if there is one.
    source: Option<&'p Bound<'py, PyAny>>,
    pause: Pause<'py>,
    /// This is only there if an object can be for several classes.
    choosing: Option<Box<Choosing<'p>>>,
    /// With `repair=True`: how much had to be changed so far.
    changes: Cell<Changes>,
    /// Where the last object starts that could be for several classes.
    begun: Cell<usize>,
    /// What `begun` was at the first doubt that is left, see `doubt`.
    doubted: Cell<Option<usize>>,
    /// The object that ends right now has no members.
    is_empty: bool,
    /// Where it went wrong.
    pub place: usize,
}

/// A value. There is none if nobody wants it, or if it is not there yet.
pub(crate) type Value<'py> = Option<Bound<'py, PyAny>>;

/// What a function is called with.
type Argument<'a, 'py> = Borrowed<'a, 'py, PyAny>;

pub(crate) enum Unfinished<'py> {
    Members(Members<'py>),
    Dict(Bound<'py, PyDict>),
    /// Nobody wants this object.
    Nothing,
}

impl<'py> Maker for Typed<'py, '_> {
    type Value = Value<'py>;
    type Object = Unfinished<'py>;
    type Name = Option<Py<PyString>>;
    type Model = Model;
    type Kept = Py<PyAny>;
    type Want = Want;
    type Error = Box<Problem>;

    const WIDE: usize = 32;

    #[inline(always)]
    fn null(&mut self, want: Want) -> Result<Value<'py>> {
        if want.has(Want::UNUSED) {
            return Ok(None);
        }
        let none = PyNone::get(self.py).to_owned().into_any();
        if want.has(Want::NULL) {
            return Ok(Some(none));
        }
        if want.has(Want::LEFT_OUT) {
            self.changed();
            return Ok(None);
        }
        self.other(|node| &node.null, none, want)
    }

    #[inline(always)]
    fn boolean(&mut self, value: bool, want: Want) -> Result<Value<'py>> {
        if want.has(Want::UNUSED) {
            return Ok(None);
        }
        let value = PyBool::new(self.py, value).to_owned().into_any();
        if want.has(Want::BOOLEAN) {
            return Ok(Some(value));
        }
        self.other(|node| &node.boolean, value, want)
    }

    #[inline(always)]
    fn whole(&mut self, number: i64, want: Want) -> Result<Value<'py>> {
        if want.has(Want::UNUSED) {
            return Ok(None);
        }
        if want.has(Want::AS_FLOAT) {
            return Ok(Some(PyFloat::new(self.py, number as f64).into_any()));
        }
        let value = PyInt::new(self.py, number).into_any();
        if want.has(Want::WHOLE) {
            return Ok(Some(value));
        }
        self.other(|node| &node.whole, value, want)
    }

    fn large(&mut self, digits: &str, want: Want) -> Result<Value<'py>> {
        if want.has(Want::UNUSED) {
            return Ok(None);
        }
        let value = self.py.get_type::<PyInt>().call1((digits,))?;
        self.other(|node| &node.whole, value, want)
    }

    #[inline(always)]
    fn float(&mut self, number: f64, want: Want) -> Result<Value<'py>> {
        if want.has(Want::UNUSED) {
            return Ok(None);
        }
        let value = PyFloat::new(self.py, number).into_any();
        if want.has(Want::FLOAT) {
            return Ok(Some(value));
        }
        self.other(|node| &node.float, value, want)
    }

    #[inline(always)]
    fn string(&mut self, text: &[u8]) -> Result<Value<'py>> {
        // Python checks if this is UTF-8.
        Ok(Some(PyString::from_bytes(self.py, text)?.into_any()))
    }

    #[inline(never)]
    fn wide(&mut self, text: Wide<'_>) -> Result<Value<'py>> {
        Ok(Some(wide_string(self.py, text)?))
    }

    #[inline(always)]
    fn keep(&mut self, string: &Value<'py>) -> Py<PyAny> {
        match string {
            Some(string) => string.clone().unbind(),
            None => self.py.None(),
        }
    }

    #[inline(always)]
    fn again(&mut self, string: &Py<PyAny>) -> Value<'py> {
        Some(string.bind(self.py).clone())
    }

    #[inline(always)]
    fn list(
        &mut self,
        items: impl ExactSizeIterator<Item = Value<'py>>,
        want: Want,
    ) -> Result<Value<'py>> {
        let py = self.py;
        self.pause.count();
        if want.has(Want::UNUSED) {
            return Ok(None);
        }
        Ok(Some(match &self.plan.node(want).list {
            List::Usual(_, None) => PyList::new(py, items)?.into_any(),
            List::Usual(_, Some(class)) => call(class.bind(py), PyList::new(py, items)?)?,
            List::Models { make, make_all, then, .. } => {
                return self.models(items, [make, make_all], then.as_ref());
            }
            // Something in it can have no hash.
            List::Set(_) => PySet::new(py, items).map_err(user)?.into_any(),
            List::FrozenSet(_) => PyFrozenSet::new(py, items).map_err(user)?.into_any(),
            List::Tuple(_) => PyTuple::new(py, items)?.into_any(),
            List::Row { needed, class, .. } => {
                return self.row(items, *needed, class.as_ref(), want);
            }
            List::Only(_) => {
                let mut items = items;
                return match (items.next(), items.next()) {
                    (Some(Some(value)), None) => {
                        self.changed();
                        Ok(Some(value))
                    }
                    _ => unfit(want),
                };
            }
            // See `of_text`.
            List::Raw { .. } => return Ok(None),
            List::Never => return unfit(want),
        }))
    }

    #[inline(always)]
    fn floats<const N: usize>(&mut self, numbers: [f64; N], want: Want) -> Result<Value<'py>> {
        self.pause.count();
        if want.has(Want::UNUSED) {
            return Ok(None);
        }
        match &self.plan.node(want).list {
            List::Usual(item, None) if item.has(Want::FLOAT) => {
                Ok(Some(PyList::new(self.py, numbers)?.into_any()))
            }
            _ => unfit(want),
        }
    }

    #[inline(always)]
    fn wholes<const N: usize>(&mut self, numbers: [i64; N], want: Want) -> Result<Value<'py>> {
        self.pause.count();
        if want.has(Want::UNUSED) {
            return Ok(None);
        }
        match &self.plan.node(want).list {
            List::Usual(item, None) if item.has(Want::WHOLE) => {
                Ok(Some(PyList::new(self.py, numbers)?.into_any()))
            }
            List::Usual(item, None) if item.has(Want::AS_FLOAT) => {
                let numbers = numbers.map(|number| number as f64);
                Ok(Some(PyList::new(self.py, numbers)?.into_any()))
            }
            _ => unfit(want),
        }
    }

    fn name(&mut self, text: &[u8], often: bool, member: Want) -> Result<Self::Name> {
        if member.has(Want::UNUSED) {
            return Ok(None);
        }
        let mut name = PyString::from_bytes(self.py, text)?;
        if often {
            // Names that Python knows already make it faster to look up a member later.
            name = PyString::intern(self.py, name.to_str()?);
        }
        Ok(Some(name.unbind()))
    }

    #[inline(always)]
    fn object(&mut self, want: Want) -> Result<Unfinished<'py>> {
        self.pause.count();
        if want.has(Want::UNUSED) {
            return Ok(Unfinished::Nothing);
        }
        Ok(match &self.plan.node(want).object {
            Object::Class(class) => Unfinished::Members(Members::new(class.names.len())),
            Object::Pydantic(of) => {
                self.pause.count_four();
                Unfinished::Members(Members::new(of.names.len()))
            }
            Object::Raw { .. } => Unfinished::Nothing,
            _ => Unfinished::Dict(PyDict::new(self.py)),
        })
    }

    #[inline(always)]
    fn empty(&mut self, want: Want) -> Result<Value<'py>> {
        let object = self.object(want)?;
        self.is_empty = true;
        let value = self.finish(object, want);
        self.is_empty = false;
        value
    }

    #[inline(always)]
    fn set(
        &mut self,
        object: &mut Unfinished<'py>,
        name: &Self::Name,
        value: Value<'py>,
        member: Want,
    ) -> Result<()> {
        if member.has(Want::LOOSE) {
            self.ends_loosely();
        }
        match (object, name) {
            (Unfinished::Members(members), Some(name)) if member.slot() == Want::OTHERS => {
                let others = members.others.get_or_insert_with(|| PyDict::new(self.py));
                others.set_item(name, value)?;
            }
            (Unfinished::Members(members), _) => {
                let place = &mut members.all_mut()[member.slot()];
                if member.has(Want::SHARED) && place.is_some() {
                    // Pydantic knows which one of its names counts.
                    return unfit(member);
                }
                *place = value;
            }
            (Unfinished::Dict(dict), Some(name)) => dict.set_item(name, value)?,
            _ => {}
        }
        Ok(())
    }

    #[inline(always)]
    fn replace(
        &mut self,
        object: &mut Unfinished<'py>,
        name: &Self::Name,
        value: Value<'py>,
        member: Want,
    ) -> Result<()> {
        match object {
            Unfinished::Members(members) if member.slot() != Want::OTHERS => {
                members.all_mut()[member.slot()] = value;
                Ok(())
            }
            _ => self.set(object, name, value, member),
        }
    }

    fn get(
        &mut self,
        object: &Unfinished<'py>,
        name: &Self::Name,
        member: Want,
    ) -> Option<Value<'py>> {
        match object {
            Unfinished::Members(members) => members.all().get(member.slot()).cloned(),
            Unfinished::Dict(dict) => dict.get_item(name.as_ref()?).ok()?.map(Some),
            Unfinished::Nothing => None,
        }
    }

    fn count(&mut self, object: &Unfinished<'py>) -> usize {
        match object {
            // Nothing is learned about objects with others, because they are not counted.
            Unfinished::Members(members) => members.all().iter().flatten().count(),
            Unfinished::Dict(dict) => dict.len(),
            Unfinished::Nothing => 0,
        }
    }

    #[inline(always)]
    fn finish(&mut self, object: Unfinished<'py>, want: Want) -> Result<Value<'py>> {
        if matches!(object, Unfinished::Nothing) {
            // Nobody wants it, or see `of_text`.
            return Ok(None);
        }
        if let Some(value) = self.ends(want)? {
            return Ok(Some(value));
        }
        let value = match object {
            Unfinished::Members(members) => match &self.plan.node(want).object {
                Object::Class(class) => self.object_of(class, members, want),
                Object::Pydantic(of) => self.model_of(of, &members, want),
                _ => unfit(want),
            },
            Unfinished::Dict(dict) => self.finish_dict(dict, want),
            Unfinished::Nothing => Ok(None),
        };
        self.made(value?, want)
    }

    fn model(
        &mut self,
        object: Unfinished<'py>,
        change: &[(&Self::Name, Want)],
        want: Want,
    ) -> Model {
        match object {
            Unfinished::Members(members) => {
                let source = |class: &Class, i: usize| {
                    if let Some(place) = change.iter().position(|(_, member)| member.slot() == i) {
                        return Some(Source::Member(place as u16));
                    }
                    let default = class.defaults[i].as_ref();
                    let default = default.filter(|_| !(class.fills && class.only_init[i]));
                    let always = members.all()[i].as_ref().map(Bound::as_unbound).or(default)?;
                    Some(Source::Always(always.clone_ref(self.py)))
                };
                // See `fill_up`.
                let is_known = self.plan.mode != Mode::Careful
                    || !change.is_empty()
                    || members.all().iter().any(|value| value.is_some());
                let (mut sources, mut ready) = (None, None);
                match &self.plan.node(want).object {
                    Object::Class(class) if class.init.is_some() && is_known => {
                        sources = (0..members.count).map(|i| source(class, i)).collect();
                    }
                    Object::Pydantic(of) => ready = self.ready_for(of, &members, change),
                    _ => {}
                }
                let stay = members.all().iter().map(|value| value.clone().map(Bound::unbind));
                let change = change.iter().map(|(_, member)| member.slot() as u16);
                Model::Members { stay: stay.collect(), change: change.collect(), sources, ready }
            }
            // See the other maker.
            Unfinished::Dict(dict) => {
                let shared = if HAS_LOCK { with_shared_names(&dict) } else { None };
                let names = change.iter().filter_map(|(name, _)| name.as_ref());
                Model::Dict {
                    dict: shared.unwrap_or(dict).unbind(),
                    change: names.map(|name| name.clone_ref(self.py)).collect(),
                }
            }
            Unfinished::Nothing => Model::Nothing,
        }
    }

    const AT_ONCE: bool = true;

    #[inline(always)]
    fn at_once(
        &mut self,
        model: &Model,
        values: &[(u32, Value<'py>)],
        want: Want,
    ) -> Result<Value<'py>> {
        if want.has(Want::UNUSED) {
            return Ok(None);
        }
        if let Some(value) = self.ends(want)? {
            return Ok(Some(value));
        }
        self.pause.count();
        let py = self.py;
        let value = match (model, &self.plan.node(want).object) {
            (Model::Members { stay, change, sources, .. }, Object::Class(class)) => {
                let is_left_out = |(_, value): &(u32, Value<'py>)| value.is_none();
                match (sources, &class.init) {
                    // Those that are left out get their default, see `Want::LEFT_OUT`.
                    (Some(sources), Some(init))
                        if self.plan.mode != Mode::Loose || !values.iter().any(is_left_out) =>
                    {
                        let none = PyNone::get(py);
                        let value = |i: usize| match &sources[i] {
                            Source::Always(value) => value.bind_borrowed(py),
                            Source::Member(place) => match &values[*place as usize].1 {
                                Some(value) => value.as_borrowed(),
                                None => none.as_any().as_borrowed(),
                            },
                        };
                        self.new_object(class, init, value).map(Some)
                    }
                    _ => self.one_by_one(stay, change, values, want),
                }
            }
            (Model::Members { stay, change, ready, .. }, Object::Pydantic(of)) => {
                // This is the object, its `__dict__`, a set and a tuple.
                self.pause.count_four();
                match ready {
                    Some(ready) => self.next_model(of, ready, change, values),
                    None => self.one_by_one(stay, change, values, want),
                }
            }
            (Model::Dict { dict, change }, _) => {
                let dict = dict.bind(py).copy()?;
                for (name, (_, value)) in change.iter().zip(values) {
                    dict.set_item(name, value)?;
                }
                self.finish_dict(dict, want)
            }
            _ => Ok(None),
        };
        self.made(value?, want)
    }

    #[inline(always)]
    fn copy(&mut self, model: &Model) -> Result<Unfinished<'py>> {
        self.pause.count();
        Ok(match model {
            Model::Members { stay, .. } => {
                let mut members = Members::new(stay.len());
                for (member, value) in members.all_mut().iter_mut().zip(stay) {
                    *member = value.as_ref().map(|value| value.bind(self.py).clone());
                }
                Unfinished::Members(members)
            }
            Model::Dict { dict, .. } => Unfinished::Dict(dict.bind(self.py).copy()?),
            Model::Nothing => Unfinished::Nothing,
        })
    }

    fn look_up(&mut self, model: &Model, name: &Self::Name, member: Want) -> Option<Value<'py>> {
        match model {
            Model::Members { stay, .. } => {
                let value = stay[member.slot()].as_ref();
                Some(value.map(|value| value.bind(self.py).clone()))
            }
            Model::Dict { dict, .. } => dict.bind(self.py).get_item(name.as_ref()?).ok()?.map(Some),
            Model::Nothing => None,
        }
    }

    #[inline(always)]
    fn nothing(&mut self) -> Value<'py> {
        None
    }

    #[inline(always)]
    fn uses(&self, want: Want) -> bool {
        !want.has(Want::UNUSED)
    }

    #[inline(always)]
    fn packs(&self, want: Want) -> Option<Pack> {
        if want.has(Want::UNUSED) { None } else { self.plan.node(want).pack }
    }

    #[inline(never)]
    fn array(&mut self, numbers: Numbers, shape: &[usize], want: Want) -> Result<Value<'py>> {
        let py = self.py;
        let List::Usual(_, Some(make)) = &self.plan.node(want).list else { return unfit(want) };
        let make = make.bind(py);
        let shape = PyTuple::new(py, shape)?;
        let array = make.call_method1(intern!(py, "empty"), (shape,)).map_err(user)?;
        match numbers {
            Numbers::Double(numbers) => fill(&array, &numbers)?,
            Numbers::Single(numbers) => fill(&array, &numbers)?,
            Numbers::Whole(numbers) => fill(&array, &numbers)?,
            Numbers::Short(numbers) => fill(&array, &numbers)?,
        }
        Ok(Some(make.call_method1(intern!(py, "finished"), (array,)).map_err(user)?))
    }

    #[inline(always)]
    fn is_exact(&self, want: Want) -> bool {
        want.has(Want::EXACT)
    }

    fn digits(&mut self, digits: &str, want: Want) -> Result<Value<'py>> {
        let node = self.plan.node(want);
        let (way, value) = if digits.contains(['.', 'e', 'E']) {
            (&node.float, self.py.get_type::<PyFloat>().call1((digits,))?)
        } else {
            (&node.whole, self.py.get_type::<PyInt>().call1((digits,))?)
        };
        match self.convert(way, &value, Some(digits))? {
            Some(value) => Ok(Some(value)),
            None => unfit(want),
        }
    }

    #[inline(always)]
    fn text(&mut self, string: Value<'py>, want: Want) -> Result<Value<'py>> {
        match string {
            Some(string) if !want.has(Want::STRING) => {
                self.other(|node| &node.string, string, want)
            }
            string => Ok(string),
        }
    }

    #[inline(always)]
    fn opens(&mut self, want: Want, is_object: bool) -> Result<Want> {
        let fits = if is_object { Want::OBJECT } else { Want::LIST };
        if want.has(fits | Want::UNUSED) { Ok(want) } else { unfit(want) }
    }

    const CHOOSES: bool = true;

    #[inline(always)]
    fn is_open(&self, want: Want) -> bool {
        want.has(Want::OBJECT_OPEN)
    }

    #[inline(never)]
    fn known(&mut self, start: usize, want: Want) -> Option<Want> {
        self.begun.set(start);
        let text = self.text.get(start..)?;
        let is_same = |known: &&Tagged| {
            known.want == want
                // The value has to end there as well: 1 is not 10.
                && text.strip_prefix(&self.text[known.place.clone()]).is_some_and(|rest| {
                    matches!(rest.first(), Some(b',' | b'}' | b' ' | b'\n' | b'\r' | b'\t'))
                })
        };
        let choosing = self.choosing.as_mut()?;
        let class = choosing.tagged.iter().find(is_same)?.class;
        choosing.becomes(start, Became::Class(class));
        Some(class)
    }

    fn choose(
        &mut self,
        start: usize,
        want: Want,
        failed: Option<Want>,
        ahead: &mut dyn Ahead,
    ) -> Result<Want> {
        let better = self.choosing.as_mut().and_then(|choosing| choosing.better.take());
        self.begun.set(start);
        if failed.is_some() {
            // What it has been so far does not count any more, so all doubts about that are gone.
            self.doubted.set(self.doubted.get().filter(|&at| at < start));
        }
        if better.is_none() && failed.is_some_and(|class| self.plan.node(class).has_models) {
            // Only pydantic can say that something does not fit one of its models, see
            // `by_pydantic`.
            return unfit(want);
        }
        let want = match &self.plan.node(want).object {
            Object::Several(several) => {
                let class = match better {
                    Some(better) => better,
                    None => self.class_of(start, several, want, failed, ahead)?,
                };
                if let Some(choosing) = &mut self.choosing {
                    choosing.becomes(start, Became::Class(class));
                }
                class
            }
            _ if failed.is_some() => return unfit(want),
            _ => want,
        };
        if self.plan.mode != Mode::Careful {
            return Ok(want);
        }
        let members = match &self.plan.node(want).object {
            Object::Raw { parts, .. } if parts.other.is_none() => Some(&parts.members),
            Object::Names(parts) => Some(&parts.members),
            _ => None,
        };
        if let Some(members) = members.filter(|members| !members.is_empty()) {
            let (mut is_new, mut count) = (true, 0);
            while is_new && let Some((name, _)) = ahead.member() {
                is_new = members.find(name).is_none();
                count += 1;
            }
            if is_new && count > 0 {
                // It could be that the right object is inside of this one.
                self.doubt(want)?;
            }
        }
        Ok(if want.has(Want::UNUSED) { want.looked_at() } else { want })
    }

    fn is_unfit(&self, problem: &Box<Problem>) -> bool {
        match &**problem {
            Problem::Json(_) | Problem::Python(_) => false,
            Problem::User(error) => is_about_value(self.py, error),
            _ => true,
        }
    }

    fn is_vague(&self, problem: &Box<Problem>) -> bool {
        matches!(**problem, Problem::Refused(_))
    }

    fn is_sure(&mut self, start: usize, want: Want) -> bool {
        let is_it = |contest: &Contest| contest.is_sound && contest.is_for(start, want);
        self.choosing.as_ref().is_some_and(|choosing| choosing.contests.iter().any(is_it))
            || self.trial_at(start).is_some_and(|trial| trial.best.is_some())
    }

    #[cold]
    fn gives_up(&mut self, problem: Box<Problem>) -> Box<Problem> {
        match *problem {
            Problem::NoTime(_) => problem,
            _ => Box::new(Problem::NoTime(problem)),
        }
    }

    #[inline(always)]
    fn has_news(&self) -> bool {
        let Some(choosing) = &self.choosing else { return false };
        !choosing.news.is_empty() || !choosing.unsure.is_empty()
    }

    fn confirm(
        &mut self,
        start: usize,
        want: Want,
        now: Want,
        ahead: &mut dyn Ahead,
    ) -> Result<()> {
        if self.plan.mode == Mode::Loose {
            return self.is_still_best(start, want, now, ahead);
        }
        let (place, choosing) = ((start, want.node()), self.choosing.as_ref());
        let known = choosing.and_then(|choosing| choosing.settled.get(&place));
        let is_worse = match known {
            Some((_, is_worse)) => *is_worse,
            None => {
                self.is_still_best(start, want, now, ahead)?;
                let is_worse = self.is_too_little_left(start, want, now, ahead)?;
                if let Some(choosing) = &mut self.choosing
                    && choosing.inside.is_busy(ahead)
                {
                    choosing.settled.insert(place, (now, is_worse));
                }
                is_worse
            }
        };
        if is_worse { self.doubt(want) } else { Ok(()) }
    }

    #[inline(always)]
    fn needs_text(&self, want: Want, is_object: bool) -> bool {
        // If an object could be several things, it is clear by now what it is.
        want.has(if is_object { Want::OBJECT_OPEN } else { Want::LIST_RAW })
    }

    #[inline(never)]
    fn of_text(
        &mut self,
        place: Range<usize>,
        want: Want,
        is_object: bool,
        ahead: &mut dyn Ahead,
    ) -> Result<Value<'py>> {
        if want.is_nobody() {
            // This is `Want::READY`.
            let ready = self.choosing.as_mut().and_then(|choosing| choosing.ready.take());
            return Ok(ready.map(|value| value.into_bound(self.py)));
        }
        let node = self.plan.node(want);
        let read = match (&node.list, &node.object) {
            (List::Raw { read, .. }, _) if !is_object => read.bind(self.py),
            (_, Object::Raw { read, .. }) if is_object => read.bind(self.py),
            _ => return unfit(want),
        };
        if is_object && let Some(value) = self.ends(want)? {
            return Ok(Some(value));
        }
        let part = Part { start: place.start, end: place.end, is_object };
        let text = self.text.get(place).unwrap_or_default();
        let value = match self.source {
            // If it is the whole document, there is no need for a copy.
            Some(source) if text.len() == self.text.trim_ascii().len() => call(read, source)?,
            _ => call(read, PyBytes::new(self.py, text))?,
        };
        if self.plan.mode == Mode::Careful && self.plan.has_choices(want) {
            self.begun.set(part.start);
            let choosing = &mut **self.choosing.get_or_insert_default();
            let (plan, inside) = (self.plan, &mut choosing.inside);
            let losses = Losses::new(plan, self.text, inside, ahead, &[]);
            match losses.of_value(part, want, &value)? {
                Some(lost) => {
                    // The doubts so far were about anything that it could have been.
                    let is_new = self.doubted.get().is_some_and(|at| at >= part.start);
                    if is_new && !lost.is_unclear {
                        self.doubted.set(None);
                    }
                    choosing.becomes(part.start, Became::Lost(lost));
                }
                None => self.doubt(want)?,
            }
        }
        if is_object { self.made(Some(value), want) } else { Ok(Some(value)) }
    }

    #[inline(always)]
    fn item(&mut self, list: Want, index: usize) -> Result<Want> {
        if list.has(Want::UNUSED) {
            return Ok(if list.is_nobody() { list } else { self.unused_item(list, index) });
        }
        match &self.plan.node(list).list {
            List::Usual(item, _)
            | List::Models { parts: item, .. }
            | List::Set(item)
            | List::FrozenSet(item)
            | List::Tuple(item) => Ok(*item),
            List::Row { items, .. } => match items.get(index) {
                Some(item) => Ok(*item),
                None => Err(Problem::Length(list, None).into()),
            },
            // If there is more than one, it does not matter any more what they are.
            List::Only(item) => Ok(if index == 0 { *item } else { Want::NOBODY }),
            List::Raw { .. } => Ok(self.unused_item(list, index)),
            List::Never => unfit(list),
        }
    }

    #[inline(always)]
    fn are_alike(&self, list: Want) -> bool {
        list.is_nobody()
            || match &self.plan.node(list).list {
                List::Row { .. } | List::Only(_) => false,
                List::Raw { items, .. } => items.len() < 2,
                _ => true,
            }
    }

    #[inline(always)]
    fn member(&mut self, object: Want, name: &[u8]) -> Result<Want> {
        let member = match object.has(Want::UNUSED) {
            true if object.is_nobody() => None,
            true => self.unused_member(object, name),
            false => match &self.plan.node(object).object {
                Object::Class(Class { members, .. })
                | Object::Pydantic(Pydantic { members, .. })
                | Object::TypedDict { members, .. }
                | Object::Named { members, .. }
                | Object::Open { members, .. } => members.find(name),
                Object::Dict { value, .. } => return Ok(*value),
                Object::Raw { .. } | Object::Names(_) => self.unused_member(object, name),
                // It is clear already which one of them it is.
                Object::Several(_) | Object::Never => None,
            },
        };
        if let Some(member) = member {
            return Ok(member);
        }
        if str::from_utf8(name).is_err() {
            return Err(Error { kind: ErrorKind::NotUtf8, position: 0 }.into());
        }
        self.unknown_member(object)
    }

    #[inline(always)]
    fn depends(&self, member: Want) -> bool {
        member.has(Want::LOOSE)
    }

    /// The name of this member is in another style. That only counts if the right one is not there.
    fn decide(
        &mut self,
        start: usize,
        object: Want,
        member: Want,
        ahead: &mut dyn Ahead,
    ) -> Result<Want> {
        let Some(members) = self.plan.node(object).object.members() else { return Ok(member) };
        let exact = &mut self.choosing.get_or_insert_default().exact;
        // Those that this object is not in are at their end.
        while exact.last().is_some_and(|known| !known.place.contains(&start)) {
            exact.pop();
        }
        let is_same = |known: &Exact| known.place.start == start && known.node == object.node();
        if !exact.last().is_some_and(is_same) {
            // Once for each object is enough, however many such names there are in it.
            let mut slots = vec![0; members.count().div_ceil(64)].into_boxed_slice();
            while let Some((name, _)) = ahead.member() {
                if let Some(slot) = members.find_exact(name).map(Want::slot) {
                    slots[slot / 64] |= 1 << (slot % 64);
                }
            }
            exact.push(Exact { place: start..ahead.place() + 1, node: object.node(), slots });
        }
        let slot = member.slot();
        match exact.last() {
            Some(known) if known.slots[slot / 64] & 1 << (slot % 64) != 0 => {
                self.unknown_member(object)
            }
            _ if self.plan.mode == Mode::Careful => {
                // The next plan knows what to do with it.
                self.doubt(object)?;
                self.unknown_member(object)
            }
            _ => {
                self.begins_loosely(object, member);
                Ok(member)
            }
        }
    }

    #[inline(always)]
    fn stays(&self, want: Want) -> bool {
        // Changes are counted each time.
        !want.has(Want::ALONE) && self.plan.mode != Mode::Loose
    }

    #[inline(always)]
    fn purpose(&self) -> u64 {
        self.plan.number()
    }

    #[inline(always)]
    fn fails_at(&mut self, place: usize) {
        self.place = place;
    }
}

impl<'py, 'p> Typed<'py, 'p> {
    pub fn new(
        py: Python<'py>,
        plan: &'p Plan,
        text: &'p [u8],
        source: Option<&'p Bound<'py, PyAny>>,
    ) -> Self {
        // Whatever the user's code does with the garbage collector has to stay as it is.
        let pause = if plan.is_quiet { Pause::new(py) } else { Pause::never(py) };
        Typed {
            py,
            plan,
            text,
            source,
            pause,
            choosing: None,
            changes: Cell::default(),
            begun: Cell::default(),
            doubted: Cell::default(),
            is_empty: false,
            place: 0,
        }
    }

    /// Everything fits, but something would be lost. So the next plan has to look at it.
    ///
    /// If an object could be for several classes, then nobody knows yet if this is what it will be
    /// in the end. So it is only written down then.
    #[cold]
    fn doubt(&self, want: Want) -> Result<()> {
        if !self.plan.has_unions {
            return Err(Problem::Worse(want).into());
        }
        self.doubted.set(self.doubted.get().or(Some(self.begun.get())));
        Ok(())
    }

    /// The whole document was read already, and something has to be changed. So nobody has to ask
    /// that again. But if a list is wanted, then an object could still be fine as the only item of
    /// it.
    pub fn is_not_fine(&mut self) {
        let root = self.plan.root;
        if self.several(root).is_some_and(|several| !several.wants_list()) {
            let start = self.text.len() - self.text.trim_ascii_start().len();
            self.choosing.get_or_insert_default().failed.insert((start, root.node()));
        }
    }

    /// Is there a doubt about something that has become a part of the result?
    pub fn has_doubts(&self) -> bool {
        self.doubted.get().is_some()
    }

    /// Nothing in an object is known. Is that a problem? It could be that the right object is
    /// inside of this one.
    fn is_in_doubt(&self) -> bool {
        self.plan.mode == Mode::Careful && !self.is_empty
    }

    /// Something in the document has to be changed.
    #[cold]
    fn changed(&self) {
        self.changes.set(self.changes.get().and(Changes { all: 1, needed: 1 }));
    }

    /// The same as `member`, but nobody uses this object, or somebody else reads it. There still
    /// can be a name in another style in it, and nobody else would notice that.
    #[cold]
    #[inline(never)]
    fn unused_member(&self, object: Want, name: &[u8]) -> Option<Want> {
        let members = match &self.plan.node(object).object {
            Object::Raw { parts, .. } | Object::Names(parts) => &parts.members,
            Object::Dict { value, .. } => return Some(value.unused(self.plan.mode)),
            _ => return None,
        };
        members.find(name).map(|member| member.unused(self.plan.mode))
    }

    /// What becomes of a member that is for none of those that are known here.
    fn unknown_member(&self, object: Want) -> Result<Want> {
        if object.is_nobody() {
            return Ok(Want::NOBODY);
        }
        Ok(match &self.plan.node(object).object {
            Object::Raw { parts: Parts { other: Some(other), .. }, .. }
            | Object::Names(Parts { other: Some(other), .. }) => other.unused(self.plan.mode),
            Object::Open { other, .. } => *other,
            Object::Pydantic(of) if of.is_closed => return unfit(object),
            Object::Pydantic(of) => of.others.unwrap_or(Want::NOBODY),
            _ => Want::NOBODY,
        })
    }

    /// The same for the items of a list.
    #[cold]
    #[inline(never)]
    fn unused_item(&self, list: Want, index: usize) -> Want {
        self.plan.item_of(list, index).unused(self.plan.mode)
    }
}
