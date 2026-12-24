//! Making objects of the user's classes while a document is being read.

use std::borrow::Cow;
use std::cmp::Reverse;

use boltjson::__open::{Ahead, Maker, Wide, mistake};
use boltjson::{Error, ErrorKind};
use peek::HAS_LOCK;
use pyo3::Borrowed;
use pyo3::exceptions::{PyArithmeticError, PyTypeError, PyUnicodeDecodeError, PyValueError};
use pyo3::intern;
use pyo3::prelude::*;
use pyo3::types::{
    PyBool, PyDict, PyFloat, PyFrozenSet, PyInt, PyList, PyNone, PyNotImplemented, PySet, PyString,
    PyTuple,
};

use crate::memory::Pause;
use crate::read::{wide_string, with_shared_names};
use crate::typed::errors::ValidationError;
use crate::typed::plan::{Class, List, Mode, Node, Object, Plan, Several, Want, Way};
use crate::typed::times;

/// Makes what a plan says.
pub(crate) struct Typed<'py, 'p> {
    py: Python<'py>,
    plan: &'p Plan,
    pause: Pause<'py>,
    /// Where it went wrong.
    pub place: usize,
}

/// A value. There is none if nobody wants it, or if it is not there yet.
pub(crate) type Value<'py> = Option<Bound<'py, PyAny>>;

/// What a function is called with.
type Argument<'a, 'py> = Borrowed<'a, 'py, PyAny>;

/// The members of an object, in the order of the parameters of its class.
pub(crate) struct Members<'py> {
    few: [Value<'py>; FEW],
    many: Vec<Value<'py>>,
    count: usize,
}

/// With so many of them, no memory has to be allocated.
const FEW: usize = 11;

impl<'py> Members<'py> {
    #[inline(always)]
    fn new(count: usize) -> Self {
        let mut many = Vec::new();
        if count > FEW {
            many.resize_with(count, || None);
        }
        Members { few: [const { None }; FEW], many, count }
    }

    #[inline(always)]
    fn all(&self) -> &[Value<'py>] {
        if self.count > FEW { &self.many } else { &self.few[..self.count] }
    }

    #[inline(always)]
    fn all_mut(&mut self) -> &mut [Value<'py>] {
        if self.count > FEW { &mut self.many } else { &mut self.few[..self.count] }
    }
}

pub(crate) enum Unfinished<'py> {
    Members(Members<'py>),
    Dict(Bound<'py, PyDict>),
    /// Nobody wants this object.
    Nothing,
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

/// Why there is no value.
pub(crate) enum Problem {
    Json(Error),
    /// Something that comes from Python itself.
    Python(PyErr),
    /// The same, but it comes from a class or a function of the user.
    User(PyErr),
    /// This value is not what this node says.
    Unfit(Want),
    /// The object at this node has no such member.
    Missing(Py<PyString>),
    /// A list with a fixed length has less items than it should have, or more if there is no
    /// number.
    Length(Want, Option<usize>),
    /// The name of a member is not what the names of this dict should be.
    Key(Want, String),
    /// The object is for none of the classes at this node. If one of its members should tell which
    /// one it is, this is its name with the text of its value.
    NoneFits(Want, Option<(String, String)>),
}

impl From<Error> for Box<Problem> {
    #[cold]
    fn from(error: Error) -> Self {
        Box::new(Problem::Json(error))
    }
}

impl From<PyErr> for Box<Problem> {
    #[cold]
    fn from(error: PyErr) -> Self {
        Box::new(Problem::Python(error))
    }
}

/// Without the box, each value that is read would have to be passed on in memory, because the
/// errors are so large.
type Result<T> = std::result::Result<T, Box<Problem>>;

#[cold]
fn user(error: PyErr) -> Box<Problem> {
    Box::new(Problem::User(error))
}

#[cold]
fn unfit<T>(want: Want) -> Result<T> {
    Err(Box::new(Problem::Unfit(want)))
}

impl Problem {
    /// Is it possible that this is no problem any more if the document is written in another way?
    #[cold]
    pub fn is_in_text(&self, py: Python<'_>) -> bool {
        match self {
            Problem::Json(error) => error.kind != ErrorKind::NoMemory,
            Problem::Python(error) => error.is_instance_of::<PyUnicodeDecodeError>(py),
            Problem::User(error) => is_about_value(py, error),
            _ => true,
        }
    }
}

impl<'py, 'p> Typed<'py, 'p> {
    pub fn new(py: Python<'py>, plan: &'p Plan) -> Self {
        // Whatever the user's code does with the garbage collector has to stay as it is.
        let pause = if plan.is_quiet { Pause::new(py) } else { Pause::never(py) };
        Typed { py, plan, pause, place: 0 }
    }

    /// A value that does not just stay as it is.
    #[inline(never)]
    fn other(
        &mut self,
        way: impl Fn(&Node) -> &Way,
        value: Bound<'py, PyAny>,
        want: Want,
    ) -> Result<Value<'py>> {
        match self.convert(way(self.plan.node(want)), &value, None)? {
            Some(value) => Ok(Some(value)),
            None => unfit(want),
        }
    }

    /// Returns `None` if the value does not fit. Some functions need the digits of a number.
    fn convert(
        &self,
        way: &Way,
        value: &Bound<'py, PyAny>,
        digits: Option<&str>,
    ) -> Result<Value<'py>> {
        let py = self.py;
        let text = || value.cast::<PyString>().ok()?.to_str().ok();
        let not_implemented = PyNotImplemented::get(py);
        let fits = |value: &Bound<'py, PyAny>| !value.is(&*not_implemented);
        Ok(match way {
            Way::Never => None,
            // If all digits count, nobody has looked yet if this is too large.
            Way::Keep if value.extract::<f64>().is_ok_and(f64::is_infinite) => None,
            Way::Keep => Some(value.clone()),
            Way::Float => {
                // Whole numbers can be too large for this.
                let number = value.extract::<f64>().ok();
                number.map(|number| PyFloat::new(py, number).into_any())
            }
            Way::Digits(function) => match digits {
                Some(digits) => Some(call(function.bind(py), digits)?),
                None => Some(call(function.bind(py), value.str()?)?),
            },
            Way::Table(table, more) => match (table.bind(py).get_item(value)?, more) {
                (Some(value), _) => Some(value),
                (None, Some(more)) => Some(call(more.bind(py), value)?),
                (None, None) => None,
            },
            Way::Call(function) => Some(call(function.bind(py), value)?),
            Way::Try(function) => Some(call(function.bind(py), value)?).filter(fits),
            Way::Then(way, function) => match self.convert(way, value, digits)? {
                Some(value) => Some(call(function.bind(py), value)?).filter(fits),
                None => None,
            },
            Way::Number(function) => match text() {
                Some(text) if times::is_number(text) => Some(call(function.bind(py), value)?),
                _ => None,
            },
            Way::Uuid(function) => match text() {
                Some(text) if times::is_uuid(text) => Some(call(function.bind(py), value)?),
                _ => None,
            },
            Way::DateTime => text().and_then(|text| times::date_time(py, text)),
            Way::Date => text().and_then(|text| times::date(py, text)),
            Way::Time => text().and_then(|text| times::time(py, text)),
            Way::First(ways) => {
                let mut last = None;
                for way in ways {
                    match self.convert(way, value, digits) {
                        Ok(None) => {}
                        Ok(value) => return Ok(value),
                        Err(problem) => match *problem {
                            // If this was JSON in a string, then it is clear what it should be.
                            Problem::User(error)
                                if is_about_value(py, &error)
                                    && !error.is_instance_of::<ValidationError>(py) =>
                            {
                                last = Some(error);
                            }
                            problem => return Err(problem.into()),
                        },
                    }
                }
                match last {
                    Some(error) => return Err(user(error)),
                    None => None,
                }
            }
        })
    }

    /// Makes an object of a class.
    #[inline(always)]
    fn object_of(&mut self, class: &Class, mut members: Members<'py>) -> Result<Value<'py>> {
        let py = self.py;
        if members.all().iter().any(|value| value.is_none()) {
            // Most objects have all of their members.
            if let Some(object) = self.fill_up(class, &mut members)? {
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
    fn new_object<'a>(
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
    ) -> Result<Option<Bound<'py, PyAny>>> {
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

    /// Does what the `__init__` of a frozen class does. See `only_fills` in `types.py`.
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

    /// Finds out which class an object is for.
    fn class_of(&self, several: &Several, want: Want, ahead: &mut dyn Ahead) -> Result<Want> {
        let (choices, words) = (&several.choices, several.words);
        // Which members are there, and is everything about them exactly as it should be?
        let mut seen = vec![0_u64; words * choices.len()];
        let mut is_exact = vec![true; choices.len()];
        let (mut count, mut kinds, mut first) = (0, 0, None);
        while let Some((name, value)) = ahead.member() {
            let value = without_escapes(value);
            let kind = kind_of(&value);
            if count == 0 && several.around.is_some() {
                first = bracket_of(&value);
            }
            (count, kinds) = (count + 1, kinds | kind);
            if let Some((tag, classes)) = &several.tag
                && tag.find(name).is_some()
            {
                return classes.find(&value).ok_or_else(|| {
                    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
                    Problem::NoneFits(want, Some((text(name), text(&value)))).into()
                });
            }
            for (i, choice) in choices.iter().enumerate() {
                let Some(member) = choice.members.find(name) else { continue };
                let slot = member.slot();
                seen[i * words + slot / 64] |= 1 << (slot % 64);
                let is_one =
                    |texts: &Vec<String>| texts.iter().any(|text| text.as_bytes() == &*value);
                is_exact[i] &= !member.has(Want::LOOSE)
                    && choice.kinds[slot] & kind != 0
                    && choice.values.iter().all(|(at, texts)| *at != slot || is_one(texts));
            }
        }
        // Is this object only there for the one value in it? If a list is wanted, there is no other
        // way to see this.
        let around = several.around.filter(|(_, bracket)| {
            count == 1 && seen.iter().all(|bits| *bits == 0) && first == Some(*bracket)
        });
        let around = around.and_then(|(inside, _)| inside);
        let wants_list = several.around.is_some_and(|(_, bracket)| bracket == b'[');
        if let Some(inside) = around.filter(|_| wants_list) {
            return Ok(inside);
        }
        // The best one has most of the members, and as few others as possible. But a dict that fits
        // stays a dict. If there is nothing at all, the error is about the class that comes closest.
        let (mut best, mut closest) = (None, (0, None));
        for (i, choice) in choices.iter().enumerate() {
            let seen = &seen[i * words..][..words];
            let has =
                |needed: &[u64]| seen.iter().zip(needed).all(|(seen, bits)| seen & bits == *bits);
            let count = seen.iter().map(|word| word.count_ones()).sum::<u32>();
            let is_exact = is_exact[i] && has(&choice.needed);
            if is_exact || self.plan.mode == Mode::Loose && has(&choice.at_least) {
                let rank = (is_exact, count, Reverse(choice.kinds.len()));
                if best.is_none_or(|(best, _)| rank > best) {
                    best = Some((rank, choice.want));
                }
            }
            if count > closest.0 {
                closest = (count, Some(choice.want));
            } else if count == closest.0 {
                closest.1 = None;
            }
        }
        let only = match &**choices {
            [only] if !wants_list => Some(only.want),
            _ => None,
        };
        let dict = several.other.map(|(want, _)| want);
        let is_dict = several.other.is_some_and(|(_, takes)| kinds & !takes == 0);
        let best = match best {
            Some(((false, ..), _)) if is_dict => dict,
            best => best.map(|(_, want)| want),
        };
        let found = best.or(around).or(dict).or(closest.1).or(only);
        found.ok_or_else(|| match wants_list {
            true => Problem::Unfit(want).into(),
            false => Problem::NoneFits(want, None).into(),
        })
    }

    /// A list where each item has a type of its own.
    fn row(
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

    /// Changes the names of a dict.
    fn renamed(&self, dict: &Bound<'py, PyDict>, want: Want) -> Result<Bound<'py, PyDict>> {
        let new = PyDict::new(self.py);
        for (name, value) in dict {
            new.set_item(self.name_as(&name, want)?, value)?;
        }
        Ok(new)
    }

    /// In JSON, all names are strings, but in Python they can also be numbers and so on.
    fn name_as(&self, name: &Bound<'py, PyAny>, want: Want) -> Result<Bound<'py, PyAny>> {
        let node = self.plan.node(want);
        if let Some(name) = self.convert(&node.string, name, None)? {
            return Ok(name);
        }
        let text = name.cast::<PyString>().map_err(PyErr::from)?.to_str()?;
        let unfit = || Problem::Key(want, format!("{text:?}")).into();
        let (way, value) = match text {
            "true" | "false" => {
                (&node.boolean, PyBool::new(self.py, text == "true").to_owned().into_any())
            }
            _ if !times::is_number(text) => return Err(unfit()),
            _ if text.contains(['.', 'e', 'E']) => {
                (&node.float, self.py.get_type::<PyFloat>().call1((text,))?)
            }
            _ => (&node.whole, self.py.get_type::<PyInt>().call1((text,))?),
        };
        self.convert(way, &value, Some(text))?.ok_or_else(unfit)
    }
}

/// Which kind of value this is, as one of the bits in `Choice::kinds`.
fn kind_of(value: &[u8]) -> u8 {
    match value.first() {
        Some(b'n') => 1,
        Some(b't' | b'f') => 1 << 1,
        Some(b'"') => 1 << 4,
        Some(b'[') => 1 << 5,
        Some(b'{') => 1 << 6,
        _ if value.iter().any(|byte| matches!(byte, b'.' | b'e' | b'E')) => 1 << 3,
        _ => 1 << 2,
    }
}

/// What a list or an object starts with. It can also be in a string.
fn bracket_of(value: &[u8]) -> Option<u8> {
    let text = match value {
        [b'"', text @ .., b'"'] if mistake(text).is_none() => text.trim_ascii_start(),
        text => text,
    };
    text.first().copied()
}

/// The text of a value as somebody would write it who only uses the escapes that are needed.
fn without_escapes(value: &[u8]) -> Cow<'_, [u8]> {
    if value.first() == Some(&b'"')
        && value.contains(&b'\\')
        && let Ok(text) = boltjson::from_slice::<String>(value)
    {
        return Cow::Owned(format!("\"{text}\"").into_bytes());
    }
    Cow::Borrowed(value)
}

/// Calls something that belongs to the user.
#[inline(always)]
fn call<'py>(
    function: &Bound<'py, PyAny>,
    value: impl IntoPyObject<'py>,
) -> Result<Bound<'py, PyAny>> {
    function.call1((value,)).map_err(user)
}

/// Is this what Python raises if a value is not right?
pub(crate) fn is_about_value(py: Python<'_>, error: &PyErr) -> bool {
    error.is_instance_of::<PyValueError>(py)
        || error.is_instance_of::<PyTypeError>(py)
        || error.is_instance_of::<PyArithmeticError>(py)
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
                    (Some(Some(value)), None) => Ok(Some(value)),
                    _ => unfit(want),
                };
            }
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
            _ => Unfinished::Dict(PyDict::new(self.py)),
        })
    }

    #[inline(always)]
    fn set(
        &mut self,
        object: &mut Unfinished<'py>,
        name: &Self::Name,
        value: Value<'py>,
        member: Want,
    ) -> Result<()> {
        match (object, name) {
            (Unfinished::Members(members), _) => {
                let place = &mut members.all_mut()[member.slot()];
                // If there is also one with the exact name, then that is the right one.
                if !member.has(Want::LOOSE) || place.is_none() {
                    *place = value;
                }
            }
            (Unfinished::Dict(dict), Some(name)) => dict.set_item(name, value)?,
            _ => {}
        }
        Ok(())
    }

    fn get(
        &mut self,
        object: &Unfinished<'py>,
        name: &Self::Name,
        member: Want,
    ) -> Option<Value<'py>> {
        match object {
            Unfinished::Members(members) => Some(members.all()[member.slot()].clone()),
            Unfinished::Dict(dict) => dict.get_item(name.as_ref()?).ok()?.map(Some),
            Unfinished::Nothing => None,
        }
    }

    fn count(&mut self, object: &Unfinished<'py>) -> usize {
        match object {
            Unfinished::Members(members) => members.all().iter().flatten().count(),
            Unfinished::Dict(dict) => dict.len(),
            Unfinished::Nothing => 0,
        }
    }

    #[inline(always)]
    fn finish(&mut self, object: Unfinished<'py>, want: Want) -> Result<Value<'py>> {
        let py = self.py;
        let dict = match object {
            Unfinished::Nothing => return Ok(None),
            Unfinished::Dict(dict) => dict,
            Unfinished::Members(members) => {
                let Object::Class(class) = &self.plan.node(want).object else {
                    return unfit(want);
                };
                return self.object_of(class, members);
            }
        };
        match &self.plan.node(want).object {
            Object::Dict { name: None, then: None, .. } => Ok(Some(dict.into_any())),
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
            Object::TypedDict { needed, .. } => {
                for name in needed {
                    if !dict.contains(name)? {
                        return Err(Problem::Missing(name.clone_ref(py)).into());
                    }
                }
                Ok(Some(dict.into_any()))
            }
            Object::Named { class, needed, .. } => {
                class.bind(py).call((), Some(&dict)).map(Some).map_err(|error| {
                    let is_missing = |name: &&Py<PyString>| !dict.contains(name).unwrap_or(true);
                    match needed.iter().find(is_missing) {
                        Some(name) if error.is_instance_of::<PyTypeError>(py) => {
                            Problem::Missing(name.clone_ref(py)).into()
                        }
                        _ => user(error),
                    }
                })
            }
            Object::Several(_) | Object::Class(_) | Object::Never => unfit(want),
        }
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
                let sources = match &self.plan.node(want).object {
                    Object::Class(class) if class.init.is_some() => {
                        (0..members.count).map(|i| source(class, i)).collect()
                    }
                    _ => None,
                };
                let stay = members.all().iter().map(|value| value.clone().map(Bound::unbind));
                let change = change.iter().map(|(_, member)| member.slot() as u16);
                Model::Members { stay: stay.collect(), change: change.collect(), sources }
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
        self.pause.count();
        let py = self.py;
        match (model, &self.plan.node(want).object) {
            (Model::Members { stay, change, sources }, Object::Class(class)) => {
                if let (Some(sources), Some(init)) = (sources, &class.init) {
                    let none = PyNone::get(py);
                    let value = |i: usize| match &sources[i] {
                        Source::Always(value) => value.bind_borrowed(py),
                        Source::Member(place) => match &values[*place as usize].1 {
                            Some(value) => value.as_borrowed(),
                            None => none.as_any().as_borrowed(),
                        },
                    };
                    return self.new_object(class, init, value).map(Some);
                }
                let mut members = Members::new(stay.len());
                for (member, value) in members.all_mut().iter_mut().zip(stay) {
                    *member = value.as_ref().map(|value| value.bind(py).clone());
                }
                for (slot, (_, value)) in change.iter().zip(values) {
                    members.all_mut()[*slot as usize] = value.clone();
                }
                self.object_of(class, members)
            }
            (Model::Dict { dict, change }, _) => {
                let dict = dict.bind(py).copy()?;
                for (name, (_, value)) in change.iter().zip(values) {
                    dict.set_item(name, value)?;
                }
                self.finish(Unfinished::Dict(dict), want)
            }
            _ => Ok(None),
        }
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
        if want.has(Want::UNUSED) {
            return Ok(want);
        }
        let node = self.plan.node(want);
        let fits = match is_object {
            true => !matches!(node.object, Object::Never),
            false => !matches!(node.list, List::Never),
        };
        if fits { Ok(want) } else { unfit(want) }
    }

    const CHOOSES: bool = true;

    #[inline(always)]
    fn is_open(&self, want: Want) -> bool {
        !want.has(Want::UNUSED) && matches!(self.plan.node(want).object, Object::Several(_))
    }

    fn choose(&mut self, want: Want, ahead: &mut dyn Ahead) -> Result<Want> {
        match &self.plan.node(want).object {
            Object::Several(several) => self.class_of(several, want, ahead),
            _ => Ok(want),
        }
    }

    #[inline(always)]
    fn item(&mut self, list: Want, index: usize) -> Result<Want> {
        if list.has(Want::UNUSED) {
            return Ok(list);
        }
        match &self.plan.node(list).list {
            List::Usual(item, _) | List::Set(item) | List::FrozenSet(item) | List::Tuple(item) => {
                Ok(*item)
            }
            List::Row { items, .. } => match items.get(index) {
                Some(item) => Ok(*item),
                None => Err(Problem::Length(list, None).into()),
            },
            // If there is more than one, it does not matter any more what they are.
            List::Only(item) => Ok(if index == 0 { *item } else { Want::NOBODY }),
            List::Never => unfit(list),
        }
    }

    #[inline(always)]
    fn are_alike(&self, list: Want) -> bool {
        list.has(Want::UNUSED)
            || !matches!(self.plan.node(list).list, List::Row { .. } | List::Only(_))
    }

    #[inline(always)]
    fn member(&mut self, object: Want, name: &[u8]) -> Result<Want> {
        let members = match object.has(Want::UNUSED) {
            true => None,
            false => match &self.plan.node(object).object {
                Object::Class(Class { members, .. })
                | Object::TypedDict { members, .. }
                | Object::Named { members, .. } => Some(members),
                Object::Dict { value, .. } => return Ok(*value),
                // It is clear already which one of them it is.
                Object::Several(_) | Object::Never => None,
            },
        };
        if let Some(member) = members.and_then(|members| members.find(name)) {
            if member.has(Want::LOOSE) && self.plan.mode == Mode::Careful {
                return unfit(object);
            }
            return Ok(member);
        }
        if str::from_utf8(name).is_err() {
            return Err(Error { kind: ErrorKind::NotUtf8, position: 0 }.into());
        }
        Ok(Want::NOBODY)
    }

    #[inline(always)]
    fn stays(&self, want: Want) -> bool {
        !want.has(Want::ALONE)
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
