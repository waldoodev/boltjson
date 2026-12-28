//! Making the objects, once all of their members are there.

use boltjson::__open::Maker;
use peek::HAS_LOCK;
use pyo3::buffer::{Element, PyBuffer};
use pyo3::exceptions::PyTypeError;
use pyo3::intern;
use pyo3::prelude::*;
use pyo3::types::{
    PyBool, PyDict, PyFloat, PyFrozenSet, PyInt, PyList, PyNone, PySet, PyString, PyTuple,
};

use super::{Argument, Typed, Value};
use crate::read::with_shared_names;
use crate::typed::errors::ValidationError;
use crate::typed::maker::problem::{Problem, Result, is_about_value, unfit, user};
use crate::typed::plan::{Class, Missing, Mode, Object, Pydantic, Want, Way};
use crate::typed::times;

/// The members of an object, in the order of the parameters of its class.
pub(crate) struct Members<'py> {
    few: [Value<'py>; FEW],
    many: Vec<Value<'py>>,
    pub(super) count: usize,
    /// Those that a model does not know, but keeps.
    pub(super) others: Option<Bound<'py, PyDict>>,
}

/// With so many of them, no memory has to be allocated.
const FEW: usize = 11;

impl<'py> Members<'py> {
    #[inline(always)]
    pub(super) fn new(count: usize) -> Self {
        let mut many = Vec::new();
        if count > FEW {
            many.resize_with(count, || None);
        }
        Members { few: [const { None }; FEW], many, count, others: None }
    }

    #[inline(always)]
    pub(super) fn all(&self) -> &[Value<'py>] {
        if self.count > FEW { &self.many } else { &self.few[..self.count] }
    }

    #[inline(always)]
    pub(super) fn all_mut(&mut self) -> &mut [Value<'py>] {
        if self.count > FEW { &mut self.many } else { &mut self.few[..self.count] }
    }
}

/// Copies numbers into a new array, which has room for just as many.
pub(super) fn fill<T: Element>(array: &Bound<'_, PyAny>, numbers: &[T]) -> PyResult<()> {
    if numbers.is_empty() {
        return Ok(());
    }
    PyBuffer::<T>::get(array)?.copy_from_slice(array.py(), numbers)
}

pub(crate) enum Model {
    Members {
        /// The values that are always the same.
        stay: Box<[Option<Py<PyAny>>]>,
        /// The places of all the others, in the order in which they come.
        change: Box<[u16]>,
        /// Where all parameters of the class come from. There is nothing if only `object_of` can
        /// make this object.
        sources: Option<Box<[Source]>>,
        /// The same for a model of pydantic.
        ready: Option<Ready>,
    },
    Dict {
        dict: Py<PyDict>,
        /// The names of all members that change.
        change: Box<[Py<PyString>]>,
    },
    Nothing,
}

pub(crate) enum Source {
    /// The value that comes at this place.
    Member(u16),
    /// This one, whatever the values are.
    Always(Py<PyAny>),
}

/// What all models of pydantic with these members have in common.
pub(crate) struct Ready {
    dict: Py<PyDict>,
    /// The names of the members that are there.
    given: Py<PyFrozenSet>,
    /// The places of those that are missing, if something new is made for them each time.
    made: Box<[u16]>,
}

/// Calls something that belongs to the user.
#[inline(always)]
pub(super) fn call<'py>(
    function: &Bound<'py, PyAny>,
    value: impl IntoPyObject<'py>,
) -> Result<Bound<'py, PyAny>> {
    function.call1((value,)).map_err(user)
}

/// What a member is that is missing, if this is something new each time.
#[inline(always)]
fn new_one<'py>(py: Python<'py>, make: &Py<PyAny>) -> Result<Bound<'py, PyAny>> {
    make.bind(py).call0().map_err(user)
}

impl<'py, 'p> Typed<'py, 'p> {
    /// Makes an object of a class.
    #[inline(always)]
    pub(super) fn object_of(
        &mut self,
        class: &Class,
        mut members: Members<'py>,
        want: Want,
    ) -> Result<Value<'py>> {
        let py = self.py;
        let all = members.all();
        if all.is_empty() || all.iter().any(|value| value.is_none()) {
            // Most objects have all of their members.
            if let Some(object) = self.fill_up(class, &mut members, want)? {
                return Ok(Some(object));
            }
        }
        let Some(init) = &class.init else {
            return self.called(class, members).map(Some);
        };
        let none = PyNone::get(py);
        let all = members.all();
        let value = |i: usize| match &all[i] {
            Some(value) => value.as_borrowed(),
            None => none.as_any().as_borrowed(),
        };
        self.new_object(class, init, value).map(Some)
    }

    /// Makes an object with these values for all of its parameters.
    #[inline(always)]
    pub(super) fn new_object<'a>(
        &self,
        class: &Class,
        init: &Py<PyAny>,
        value: impl Fn(usize) -> Argument<'a, 'py>,
    ) -> Result<Bound<'py, PyAny>>
    where
        'py: 'a,
    {
        let (py, count) = (self.py, class.names.len());
        let none = PyNone::get(py);
        let none = none.as_any().as_borrowed();
        let (mut few, mut many) = ([none; FEW], Vec::new());
        let values = if count > FEW {
            many.resize(count, none);
            &mut many
        } else {
            &mut few[..count]
        };
        for (i, to) in values.iter_mut().enumerate() {
            *to = value(i);
        }
        // This is what calling the class does, but without a tuple for the arguments.
        let made = class.new.bind(py).call1(class.only.bind(py)).map_err(user)?;
        if class.fills {
            self.fill(class, values, &made)?;
            return Ok(made);
        }
        let init = init.bind(py);
        macro_rules! with {
            ($([$($value:ident)*])*) => {
                match *values {
                    $([$($value),*] => init.call1((&made, $($value,)*)),)*
                    _ => {
                        let this = [made.as_borrowed()];
                        let all: Vec<_> = this.iter().chain(&*values).collect();
                        init.call1(PyTuple::new(py, all)?)
                    }
                }
            };
        }
        let result = with! {
            []
            [a]
            [a b]
            [a b c]
            [a b c d]
            [a b c d e]
            [a b c d e f]
            [a b c d e f g]
            [a b c d e f g h]
            [a b c d e f g h i]
            [a b c d e f g h i j]
            [a b c d e f g h i j k]
        };
        result.map_err(user)?;
        Ok(made)
    }

    /// Puts what a parameter is by default where nothing is. If only `__init__` itself can do this,
    /// returns the object.
    #[inline(never)]
    fn fill_up(
        &self,
        class: &Class,
        members: &mut Members<'py>,
        want: Want,
    ) -> Result<Option<Bound<'py, PyAny>>> {
        if self.is_in_doubt() && members.all().iter().all(|value| value.is_none()) {
            self.doubt(want)?;
        }
        let mut is_unusual = false;
        for (i, value) in members.all_mut().iter_mut().enumerate() {
            if value.is_none() {
                let Some(default) = &class.defaults[i] else {
                    let name = class.names[i].clone_ref(self.py);
                    return Err(Problem::Missing(name).into());
                };
                *value = Some(default.bind(self.py).clone());
                is_unusual |= class.only_init[i];
            }
        }
        if class.fills && is_unusual {
            let all = std::mem::replace(members, Members::new(0));
            return self.called(class, all).map(Some);
        }
        Ok(None)
    }

    /// Calls a class with all of its parameters.
    #[inline(never)]
    fn called(&self, class: &Class, mut members: Members<'py>) -> Result<Bound<'py, PyAny>> {
        let py = self.py;
        let of = class.class.bind(py);
        let mut values = members.all_mut().iter_mut().map(|value| value.take());
        let args = PyTuple::new(py, values.by_ref().take(class.count).collect::<Vec<_>>())?;
        if class.count == class.names.len() {
            return of.call1(args).map_err(user);
        }
        let named = PyDict::new(py);
        for (name, value) in class.names[class.count..].iter().zip(values) {
            named.set_item(name, value)?;
        }
        of.call(args, Some(&named)).map_err(user)
    }

    /// Does what the `__init__` of a frozen class does. See `only_fills` in `hints.py`.
    #[inline(never)]
    fn fill(
        &self,
        class: &Class,
        values: &[Argument<'_, 'py>],
        object: &Bound<'py, PyAny>,
    ) -> Result<()> {
        let inside = object.getattr(intern!(self.py, "__dict__"))?.cast_into::<PyDict>();
        let inside = inside.map_err(PyErr::from)?;
        for (name, value) in class.names.iter().zip(values) {
            inside.set_item(name, value)?;
        }
        Ok(())
    }

    /// Makes a model of pydantic.
    #[inline(never)]
    pub(super) fn model_of(
        &self,
        of: &Pydantic,
        members: &Members<'py>,
        want: Want,
    ) -> Result<Value<'py>> {
        let py = self.py;
        let (dict, given) = (of.start.bind(py).copy()?, PySet::empty(py)?);
        for (i, value) in members.all().iter().enumerate() {
            let name = &of.names[i];
            match (value, &of.missing[i]) {
                (Some(value), _) => {
                    dict.set_item(name, value)?;
                    given.add(name)?;
                }
                (None, Missing::Never) => {
                    return Err(Problem::Missing(name.clone_ref(py)).into());
                }
                (None, Missing::Same) => {}
                (None, Missing::Made(make)) => dict.set_item(name, new_one(py, make)?)?,
            }
        }
        for name in members.others.iter().flat_map(|others| others.keys()) {
            given.add(name)?;
        }
        if given.is_empty() && self.is_in_doubt() {
            self.doubt(want)?;
        }
        self.finish_model(of, dict, members.others.clone(), given.into_any())
    }

    /// The same if there have been others with these members.
    #[inline(always)]
    pub(super) fn next_model(
        &self,
        of: &Pydantic,
        ready: &Ready,
        change: &[u16],
        values: &[(u32, Value<'py>)],
    ) -> Result<Value<'py>> {
        let (py, dict) = (self.py, ready.dict.bind(self.py).copy()?);
        for (slot, (_, value)) in change.iter().zip(values) {
            dict.set_item(&of.names[*slot as usize], value)?;
        }
        for slot in &ready.made {
            if let Missing::Made(make) = &of.missing[*slot as usize] {
                dict.set_item(&of.names[*slot as usize], new_one(py, make)?)?;
            }
        }
        let given = py.get_type::<PySet>().call1((&ready.given,))?;
        self.finish_model(of, dict, None, given)
    }

    #[inline(always)]
    fn finish_model(
        &self,
        of: &Pydantic,
        dict: Bound<'py, PyDict>,
        others: Option<Bound<'py, PyDict>>,
        given: Bound<'py, PyAny>,
    ) -> Result<Value<'py>> {
        let py = self.py;
        let others = match (of.others, others) {
            (None, _) => py.None().into_bound(py),
            (_, others) => others.unwrap_or_else(|| PyDict::new(py)).into_any(),
        };
        let parts = PyTuple::new(py, [dict.into_any(), others, given])?;
        match &of.make {
            Some(make) => call(make.bind(py), parts).map(Some),
            None => Ok(Some(parts.into_any())),
        }
    }

    /// What can be done before the values are there that change. There is nothing if a member is
    /// missing that has to be there.
    pub(super) fn ready_for(
        &self,
        of: &Pydantic,
        members: &Members<'py>,
        change: &[(&Option<Py<PyString>>, Want)],
    ) -> Option<Ready> {
        let py = self.py;
        let (dict, given) = (of.start.bind(py).copy().ok()?, PySet::empty(py).ok()?);
        let mut made = Vec::new();
        for (i, value) in members.all().iter().enumerate() {
            let changes = change.iter().any(|(_, member)| member.slot() == i);
            if changes || value.is_some() {
                given.add(&of.names[i]).ok()?;
            }
            match (value, &of.missing[i]) {
                _ if changes => {}
                (Some(value), _) => dict.set_item(&of.names[i], value).ok()?,
                (None, Missing::Never) => return None,
                (None, Missing::Same) => {}
                (None, Missing::Made(_)) => made.push(i as u16),
            }
        }
        if self.plan.mode == Mode::Careful && given.is_empty() {
            return None;
        }
        let shared = if HAS_LOCK { with_shared_names(&dict) } else { None };
        Some(Ready {
            dict: shared.unwrap_or(dict).unbind(),
            given: PyFrozenSet::new(py, given).ok()?.unbind(),
            made: made.into(),
        })
    }

    /// The same as `at_once` for all objects that need more work.
    #[inline(never)]
    pub(super) fn one_by_one(
        &mut self,
        stay: &[Option<Py<PyAny>>],
        change: &[u16],
        values: &[(u32, Value<'py>)],
        want: Want,
    ) -> Result<Value<'py>> {
        let mut members = Members::new(stay.len());
        for (member, value) in members.all_mut().iter_mut().zip(stay) {
            *member = value.as_ref().map(|value| value.bind(self.py).clone());
        }
        for (slot, (_, value)) in change.iter().zip(values) {
            members.all_mut()[*slot as usize] = value.clone();
        }
        match &self.plan.node(want).object {
            Object::Class(class) => self.object_of(class, members, want),
            Object::Pydantic(of) => self.model_of(of, &members, want),
            _ => unfit(want),
        }
    }

    /// Everything that is going to be in this dict is there.
    #[inline(always)]
    pub(super) fn finish_dict(&self, dict: Bound<'py, PyDict>, want: Want) -> Result<Value<'py>> {
        match &self.plan.node(want).object {
            Object::Dict { name: None, then: None, .. } => Ok(Some(dict.into_any())),
            // Only names that it knows are in there, so none of them is missing.
            Object::TypedDict { members, .. }
                if dict.len() == members.count() && !dict.is_empty() =>
            {
                Ok(Some(dict.into_any()))
            }
            _ => self.finish_other(dict, want),
        }
    }

    /// The same for everything that needs more work.
    #[inline(never)]
    fn finish_other(&self, dict: Bound<'py, PyDict>, want: Want) -> Result<Value<'py>> {
        let py = self.py;
        let is_missing = |name: &&Py<PyString>| !dict.contains(name).unwrap_or(true);
        let object = &self.plan.node(want).object;
        let has_names = matches!(object, Object::TypedDict { .. } | Object::Named { .. });
        if has_names && dict.is_empty() && self.is_in_doubt() {
            self.doubt(want)?;
        }
        match object {
            Object::Dict { name, then, .. } => {
                let dict = match name {
                    Some(name) => self.renamed(&dict, *name)?,
                    None => dict,
                };
                match then {
                    Some(then) => call(then.bind(py), dict).map(Some),
                    None => Ok(Some(dict.into_any())),
                }
            }
            Object::Open { then, .. } => call(then.bind(py), dict).map(Some),
            Object::TypedDict { needed, .. } => match needed.iter().find(is_missing) {
                Some(name) => Err(Problem::Missing(name.clone_ref(py)).into()),
                None => Ok(Some(dict.into_any())),
            },
            Object::Named { class, needed, .. } => {
                class.bind(py).call((), Some(&dict)).map(Some).map_err(|error| {
                    match needed.iter().find(is_missing) {
                        Some(name) if error.is_instance_of::<PyTypeError>(py) => {
                            Problem::Missing(name.clone_ref(py)).into()
                        }
                        _ => user(error),
                    }
                })
            }
            _ => unfit(want),
        }
    }

    /// A list of models of pydantic. The items are only what they are made of.
    #[inline(never)]
    pub(super) fn models(
        &self,
        items: impl ExactSizeIterator<Item = Value<'py>>,
        [make, make_all]: [&Py<PyAny>; 2],
        then: Option<&Py<PyAny>>,
    ) -> Result<Value<'py>> {
        /// It takes some time to begin with a list. With fewer models, that is not worth it.
        const MANY: usize = 8;
        let py = self.py;
        let models = if items.len() < MANY {
            let (make, mut problem) = (make.bind(py), None);
            let model =
                |parts: Value<'py>| call(make, parts).map_err(|error| problem = Some(error)).ok();
            let models = PyList::new(py, items.map(model))?;
            match problem {
                Some(problem) => return Err(problem),
                None => models.into_any(),
            }
        } else {
            call(make_all.bind(py), PyList::new(py, items)?)?
        };
        match then {
            Some(then) => call(then.bind(py), models).map(Some),
            None => Ok(Some(models)),
        }
    }

    /// A list where each item has a type of its own.
    pub(super) fn row(
        &self,
        items: impl ExactSizeIterator<Item = Value<'py>>,
        needed: usize,
        class: Option<&Py<PyAny>>,
        want: Want,
    ) -> Result<Value<'py>> {
        if items.len() < needed {
            return Err(Problem::Length(want, Some(items.len())).into());
        }
        let row = PyTuple::new(self.py, items)?;
        match class {
            Some(class) => class.bind(self.py).call1(row).map(Some).map_err(user),
            None => Ok(Some(row.into_any())),
        }
    }

    /// What the first one of these ways makes of its value, if there is one that fits.
    #[inline]
    pub(super) fn first_of<'a>(
        &self,
        ways: impl Iterator<Item = (&'a Way, &'a Bound<'py, PyAny>, Option<&'a str>)>,
    ) -> Result<Value<'py>>
    where
        'py: 'a,
    {
        let mut last = None;
        for (way, value, digits) in ways {
            match self.convert(way, value, digits) {
                Ok(None) => {}
                Ok(value) => return Ok(value),
                Err(problem) => match *problem {
                    // If this was JSON in a string, then it is clear what it should be.
                    Problem::User(error)
                        if is_about_value(self.py, &error)
                            && !error.is_instance_of::<ValidationError>(self.py) =>
                    {
                        last = Some(error);
                    }
                    problem => return Err(problem.into()),
                },
            }
        }
        last.map_or(Ok(None), |error| Err(user(error)))
    }

    /// Changes the names of a dict.
    fn renamed(&self, dict: &Bound<'py, PyDict>, want: Want) -> Result<Bound<'py, PyDict>> {
        let new = PyDict::new(self.py);
        for (name, value) in dict {
            new.set_item(self.name_as(&name, want)?, value)?;
        }
        Ok(new)
    }

    /// In JSON, all names are strings, but in Python they can also be numbers and so on. What the
    /// type says by itself comes first, because that is no change.
    fn name_as(&self, name: &Bound<'py, PyAny>, want: Want) -> Result<Bound<'py, PyAny>> {
        let node = self.plan.node(want);
        let (as_text, others) = node.string.parts();
        let problem = match self.convert(as_text, name, None) {
            Ok(Some(name)) => return Ok(name),
            Ok(None) => None,
            Err(problem) if self.is_unfit(&problem) => Some(problem),
            Err(problem) => return Err(problem),
        };
        let text = name.cast::<PyString>().map_err(PyErr::from)?.to_str()?;
        let unfit = || Problem::Key(want, format!("{text:?}")).into();
        let (way, value) = match text {
            "true" | "false" => {
                (&node.boolean, PyBool::new(self.py, text == "true").to_owned().into_any())
            }
            _ if !times::is_number(text) => (&Way::Never, name.clone()),
            _ if text.contains(['.', 'e', 'E']) => {
                (&node.float, self.py.get_type::<PyFloat>().call1((text,))?)
            }
            _ => (&node.whole, self.py.get_type::<PyInt>().call1((text,))?),
        };
        let (as_number, more) = way.parts();
        let ways = others.iter().map(|way| (way, name, None));
        let ways = [(as_number, &value, Some(text))].into_iter().chain(ways);
        let found = self.first_of(ways.chain(more.iter().map(|way| (way, &value, Some(text)))))?;
        found.ok_or_else(|| problem.unwrap_or_else(unfit))
    }
}
