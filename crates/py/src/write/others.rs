//! Writing everything that is not one of the usual types.

use std::convert::Infallible;

use boltjson::__open::{self, Out, SMALL, Simd};
use peek::Moment;
use pyo3::exceptions::{PyException, PyTypeError};
use pyo3::intern;
use pyo3::prelude::*;
use pyo3::types::{
    PyBool, PyBytes, PyDate, PyDateTime, PyDict, PyFloat, PyInt, PyList, PyString, PyTime,
};

use crate::options::{
    NON_STR_KEYS, PASSTHROUGH_DATACLASS, PASSTHROUGH_DATETIME, PASSTHROUGH_SUBCLASS,
    SERIALIZE_NUMPY,
};
use crate::write::classes::{Base, Class, Kind};
use crate::write::known::exactly;
use crate::write::steep::{self, STEEP, Unfinished};
use crate::write::texts::{self, Room};
use crate::write::{Writer, after};

/// JSON that is there already, to be copied into a document as it is.
#[pyclass(frozen, module = "boltjson")]
pub(crate) struct Fragment {
    #[pyo3(get)]
    contents: Py<PyAny>,
}

#[pymethods]
impl Fragment {
    #[new]
    #[pyo3(signature = (contents, /))]
    fn new(contents: Py<PyAny>) -> Self {
        Fragment { contents }
    }
}

/// What was done with a value.
pub(super) enum Step<'py> {
    /// It has been written, and this is where it ends.
    Done(usize),
    /// This has to be written instead of it.
    Instead(Bound<'py, PyAny>),
}

/// How often there can be another value instead of a value.
const MOST_STEPS: usize = 254;

/// A name of a member that is not just a str.
enum Name<'py> {
    Str(Bound<'py, PyString>),
    /// A text in quotes, without anything to escape, and how long it is.
    Text(Room, usize),
}

impl Name<'_> {
    /// Puts this text in quotes.
    fn new(text: &[u8]) -> Self {
        let mut room = [b'"'; size_of::<Room>()];
        room[1..][..text.len()].copy_from_slice(text);
        Name::Text(room, text.len() + 2)
    }
}

/// The number that an UUID is.
fn id_of(value: &Bound<'_, PyAny>) -> PyResult<u128> {
    value.getattr(intern!(value.py(), "int"))?.extract()
}

impl<'py, S: Simd, O: Out<Full = Infallible>, const PRETTY: bool> Writer<'_, 'py, S, O, PRETTY> {
    #[inline(always)]
    fn has(&self, option: u32) -> bool {
        self.options & option != 0
    }

    /// Writes a value that is not of a usual type.
    #[inline(never)]
    pub(super) fn other(
        &mut self,
        value: &Bound<'py, PyAny>,
        place: u16,
        at: usize,
    ) -> Option<usize> {
        // Many of these only take some nanoseconds, and just getting everything ready for all that
        // there can be would take as long. So this only finds out which way is the right one, and
        // in most of those there is nothing left of the others.
        if let Some(direct) = self.direct
            && !self.has(PASSTHROUGH_DATETIME)
        {
            match direct.as_moment(value) {
                Some(Moment::Date(date)) => return self.short_date(date, at),
                Some(Moment::Time(time)) => return self.short_date_time(time, at),
                None => {}
            }
        }
        // Some of the others run Python code.
        self.known.calls += 1;
        match self.known.known_class(value) {
            Some(&Class { base: Some(base), .. }) if !self.has(PASSTHROUGH_SUBCLASS) => {
                match base {
                    Base::Str => self.of_str(value, at),
                    _ => self.based(value, base, place, at),
                }
            }
            Some(Class { kind: None, base: None }) => self.of_nobody(value, place, at),
            Some(&Class { kind: Some(kind), base: None }) => match kind {
                Kind::Enum(true) => self.of_enum(value, place, at),
                Kind::Dataclass(place) if !self.has(PASSTHROUGH_DATACLASS) => {
                    self.dataclass(value, place, at)
                }
                Kind::DirectNumber(number) if self.has(SERIALIZE_NUMPY) => {
                    self.single_number(value, number, at)
                }
                Kind::Uuid => self.short_uuid(value, at),
                Kind::Array if self.has(SERIALIZE_NUMPY) => self.direct_array(value, place, at),
                _ => self.any_other(value, place, at),
            },
            _ => self.any_other(value, place, at),
        }
    }

    /// The room that there is for a short text, if there is enough of it.
    #[inline(always)]
    fn room(&mut self, at: usize) -> Option<&mut Room> {
        self.out.all().get_mut(at..)?.first_chunk_mut()
    }

    // These do the same as the ones without `short`, but only if there is nothing to find out and
    // nothing to make room for.

    #[inline(always)]
    fn short_date(&mut self, date: &Bound<'py, PyDate>, at: usize) -> Option<usize> {
        match self.room(at) {
            Some(room) => Some(at + texts::date(date, room)),
            None => self.date(date, at),
        }
    }

    #[inline(never)]
    fn short_date_time(&mut self, time: &Bound<'py, PyDateTime>, at: usize) -> Option<usize> {
        let options = self.options;
        let offset = self.known.known_offset(time);
        if let (Some(offset), Some(room)) = (offset, self.room(at)) {
            return Some(at + texts::date_time(time, offset, options, room));
        }
        self.date_time(time, at)
    }

    #[inline(never)]
    fn short_uuid(&mut self, value: &Bound<'py, PyAny>, at: usize) -> Option<usize> {
        let id = self.known.classes.ids.as_ref().and_then(|id| id.unsigned(value));
        if let (Some(id), Some(room)) = (id, self.room(at)) {
            return Some(at + texts::uuid(id, room));
        }
        self.uuid(value, at)
    }

    #[inline(never)]
    fn of_enum(&mut self, value: &Bound<'py, PyAny>, place: u16, at: usize) -> Option<usize> {
        let class = Class { kind: Some(Kind::Enum(true)), base: None };
        self.first_step(value, Some(class), place, at)
    }

    /// Writes a value that only the function of the user can know.
    #[inline(never)]
    fn of_nobody(&mut self, value: &Bound<'py, PyAny>, place: u16, at: usize) -> Option<usize> {
        self.first_step(value, Some(Class { kind: None, base: None }), place, at)
    }

    #[inline(never)]
    pub(super) fn any_other(
        &mut self,
        value: &Bound<'py, PyAny>,
        place: u16,
        at: usize,
    ) -> Option<usize> {
        let class = self.known.known_class(value).copied();
        self.first_step(value, class, place, at)
    }

    #[inline(always)]
    fn first_step(
        &mut self,
        value: &Bound<'py, PyAny>,
        class: Option<Class>,
        place: u16,
        at: usize,
    ) -> Option<usize> {
        let next = match self.step(value, class, place, at)? {
            Step::Done(at) => return Some(at),
            Step::Instead(next) => next,
        };
        self.usual(&next, place, at).unwrap_or_else(|| self.next_steps(next, place, at))
    }

    /// Writes what there is instead of a value, if that is not of a usual type either.
    #[inline(never)]
    fn next_steps(&mut self, mut value: Bound<'py, PyAny>, place: u16, at: usize) -> Option<usize> {
        // This is no recursion, because it can take many steps, or never come to an end.
        for _ in 0..MOST_STEPS {
            let class = self.known.known_class(&value).copied();
            value = match self.step(&value, class, place, at)? {
                Step::Done(at) => return Some(at),
                Step::Instead(next) => next,
            };
            if let Some(end) = self.usual(&value, place, at) {
                return end;
            }
        }
        self.error("default serializer exceeds recursion limit")
    }

    /// Writes a value that is not of a usual type, or finds out what there is instead of it. If its
    /// `class` is not known yet, this looks at it first.
    #[inline(always)]
    fn step(
        &mut self,
        value: &Bound<'py, PyAny>,
        class: Option<Class>,
        place: u16,
        at: usize,
    ) -> Option<Step<'py>> {
        let Class { kind, base } = match class {
            Some(class) => class,
            None => {
                let class = self.known.look_again(value);
                self.good(class)?
            }
        };
        // What an object is comes before all that its class says.
        if let Some(base) = base
            && !self.has(PASSTHROUGH_SUBCLASS)
        {
            return self.based(value, base, place, at).map(Step::Done);
        }
        if let Some(Kind::Enum(is_usual)) = kind {
            let py = value.py();
            let name = if is_usual { intern!(py, "_value_") } else { intern!(py, "value") };
            let value = value.getattr(name);
            return self.good(value).map(Step::Instead);
        }
        let end = match kind {
            Some(Kind::DateTime) if !self.has(PASSTHROUGH_DATETIME) => {
                self.date_time(exactly(value)?, at)
            }
            Some(Kind::Date) if !self.has(PASSTHROUGH_DATETIME) => self.date(value, at),
            Some(Kind::Time) if !self.has(PASSTHROUGH_DATETIME) => self.clock(value, at),
            Some(Kind::Uuid) => self.uuid(value, at),
            Some(Kind::Dataclass(place)) if !self.has(PASSTHROUGH_DATACLASS) => {
                self.dataclass(value, place, at)
            }
            Some(Kind::Slots(number)) if !self.has(PASSTHROUGH_DATACLASS) => {
                self.slots(value, number, place, at)
            }
            Some(Kind::Tuple) => self.tuple(exactly(value)?, place, at),
            Some(Kind::FrozenDict) => self.frozen_dict(value, place, at),
            Some(Kind::Fragment) => self.fragment(value, at),
            Some(Kind::DirectNumber(number)) if self.has(SERIALIZE_NUMPY) => {
                self.single_number(value, number, at)
            }
            Some(kind @ (Kind::Array | Kind::Number | Kind::Float32 | Kind::DateTime64))
                if self.has(SERIALIZE_NUMPY) =>
            {
                return self.numpy(value, kind, at);
            }
            _ => return self.unknown(value),
        };
        end.map(Step::Done)
    }

    #[inline(never)]
    fn date(&mut self, date: &Bound<'py, PyAny>, mut at: usize) -> Option<usize> {
        let date = exactly::<PyDate>(date)?;
        let Ok(room) = self.out.window(&mut at);
        Some(at + texts::date(date, after::<0, _>(room)))
    }

    #[inline(never)]
    fn date_time(&mut self, time: &Bound<'py, PyDateTime>, mut at: usize) -> Option<usize> {
        // Anybody can write a zone of their own.
        self.known.calls += 1;
        let offset = self.known.offset(time);
        let offset = self.good(offset)?;
        let Ok(room) = self.out.window(&mut at);
        Some(at + texts::date_time(time, offset, self.options, after::<0, _>(room)))
    }

    #[inline(never)]
    fn clock(&mut self, time: &Bound<'py, PyAny>, mut at: usize) -> Option<usize> {
        let time = exactly::<PyTime>(time)?;
        let Ok(room) = self.out.window(&mut at);
        let len = texts::time(time, self.options, after::<0, _>(room));
        Some(at + self.good(len)?)
    }

    #[inline(never)]
    fn uuid(&mut self, id: &Bound<'py, PyAny>, mut at: usize) -> Option<usize> {
        let id = self.good(id_of(id))?;
        let Ok(room) = self.out.window(&mut at);
        Some(at + texts::uuid(id, after::<0, _>(room)))
    }

    /// Writes an object of a class that is made from `str`.
    #[inline(never)]
    fn of_str(&mut self, value: &Bound<'py, PyAny>, at: usize) -> Option<usize> {
        match value.cast::<PyString>() {
            Ok(text) => self.string(text, at),
            Err(error) => self.fail(error.into()),
        }
    }

    /// The same for one that is made from any usual one.
    #[inline(never)]
    fn based(
        &mut self,
        value: &Bound<'py, PyAny>,
        base: Base,
        place: u16,
        at: usize,
    ) -> Option<usize> {
        match base {
            Base::Str => self.of_str(value, at),
            Base::Int => {
                let number = self.good(value.cast::<PyInt>().map_err(PyErr::from))?;
                self.whole(number, at)
            }
            Base::List => {
                let list = self.good(value.cast::<PyList>().map_err(PyErr::from))?;
                self.list(list, place, at)
            }
            Base::Dict => {
                let dict = self.good(value.cast::<PyDict>().map_err(PyErr::from))?;
                self.dict(dict, place, at)
            }
        }
    }

    #[inline(never)]
    fn frozen_dict(&mut self, dict: &Bound<'py, PyAny>, place: u16, at: usize) -> Option<usize> {
        let dict = dict.py().get_type::<PyDict>().call1((dict,));
        let dict = self.good(dict.and_then(|dict| Ok(dict.cast_into::<PyDict>()?)))?;
        self.dict(&dict, place, at)
    }

    #[inline(never)]
    fn fragment(&mut self, fragment: &Bound<'py, PyAny>, at: usize) -> Option<usize> {
        let contents = exactly::<Fragment>(fragment)?.get().contents.bind(fragment.py());
        if let Ok(bytes) = contents.cast::<PyBytes>() {
            return Some(self.copy(bytes.as_bytes(), at));
        }
        if let Ok(text) = contents.cast::<PyString>() {
            return match text.to_str() {
                Ok(text) => Some(self.copy(text.as_bytes(), at)),
                Err(error) => self.not_utf_8(text.py(), error),
            };
        }
        self.error("the contents of a Fragment have to be bytes or str")
    }

    /// The attributes of an object are in a dict that is just like all others.
    #[inline(never)]
    fn dataclass(&mut self, value: &Bound<'py, PyAny>, place: u16, at: usize) -> Option<usize> {
        let dict = value.getattr(intern!(value.py(), "__dict__"));
        let dict = self.good(dict.and_then(|dict| Ok(dict.cast_into::<PyDict>()?)))?;
        self.members::<true>(&dict, place, at)
    }

    #[inline(never)]
    fn slots(
        &mut self,
        value: &Bound<'py, PyAny>,
        number: u16,
        place: u16,
        mut at: usize,
    ) -> Option<usize> {
        let names = self.known.classes.slots[number as usize].clone();
        if self.depth >= STEEP {
            let mut members = Vec::new();
            for name in names.iter() {
                let name = name.bind(value.py());
                if let Some(value) = self.good(value.getattr_opt(name))? {
                    members.push((steep::Name::Object(name.clone().into_any()), value));
                }
            }
            return self.later(Ok(Unfinished::members(members)), at);
        }
        self.depth += 1;
        let shared = self.known.shapes.shared(place);
        let mut is_first = true;
        for name in names.iter() {
            let name = name.bind(value.py());
            // An attribute that is not there is left out, as with all other dataclasses.
            let Some(value) = self.good(value.getattr_opt(name))? else { continue };
            at = self.name(name, is_first, at)?;
            at = self.value(&value, shared, at)?;
            is_first = false;
        }
        self.depth -= 1;
        Some(self.close(*b"{}", is_first, at))
    }

    /// Lets the function of the user make something else of a value.
    #[inline(always)]
    pub(super) fn unknown(&mut self, value: &Bound<'py, PyAny>) -> Option<Step<'py>> {
        match self.default.map(|default| default.call1((value,))) {
            Some(Ok(value)) => Some(Step::Instead(value)),
            Some(Err(cause)) => self.not_serializable(value, Some(cause)),
            None => self.not_serializable(value, None),
        }
    }

    #[cold]
    #[inline(never)]
    fn not_serializable<T>(
        &mut self,
        value: &Bound<'py, PyAny>,
        cause: Option<PyErr>,
    ) -> Option<T> {
        let py = value.py();
        if let Some(cause) = &cause
            && !cause.is_instance_of::<PyException>(py)
        {
            // Things like Ctrl+C are not about this value.
            return self.fail(cause.clone_ref(py));
        }
        let name = value.get_type().name().map(|name| name.to_string()).unwrap_or_default();
        let error = PyTypeError::new_err(format!("Type is not JSON serializable: {name}"));
        if cause.is_some() {
            error.set_cause(py, cause);
        }
        self.fail(error)
    }

    /// Writes a name that is not simply a str, without what is around it.
    #[inline(never)]
    pub(super) fn other_name(&mut self, name: &Bound<'py, PyAny>, mut at: usize) -> Option<usize> {
        if self.has(NON_STR_KEYS)
            && let Some(number) = exactly::<PyInt>(name)
            && let Some(number) = self.up_to_64_bits(number)
        {
            let at = self.byte(b'"', at);
            let at = if number.unsigned_abs() <= SMALL as u64 {
                let Ok(at) = __open::write_small(number, self.out, at);
                at
            } else {
                self.plain(&number, at)
            };
            return Some(self.byte(b'"', at));
        }
        match self.find_name(name)? {
            Name::Str(name) => self.string(&name, at),
            Name::Text(text, len) => {
                let Ok(room) = self.out.window(&mut at);
                *after::<0, _>(room) = text;
                Some(at + len)
            }
        }
    }

    /// The same as an object. This can run Python code.
    pub(super) fn name_as_text(&mut self, name: &Bound<'py, PyAny>) -> Option<Bound<'py, PyAny>> {
        let name = match self.find_name(name)? {
            Name::Str(name) => name,
            // There is nothing but ASCII in these.
            Name::Text(room, len) => {
                PyString::new(name.py(), str::from_utf8(&room[1..len - 1]).unwrap_or_default())
            }
        };
        Some(name.into_any())
    }

    /// Makes a text of a name of any type.
    fn find_name(&mut self, name: &Bound<'py, PyAny>) -> Option<Name<'py>> {
        let mut found = self.name_or_value(name)?;
        // The value of an enum can be another enum. This may never come to an end either.
        for _ in 0..MOST_STEPS {
            match found {
                Ok(name) => return Some(name),
                Err(value) => found = self.name_or_value(&value)?,
            }
        }
        self.error("Recursion limit reached")
    }

    /// The same, or the value that counts instead of an enum.
    fn name_or_value(
        &mut self,
        name: &Bound<'py, PyAny>,
    ) -> Option<Result<Name<'py>, Bound<'py, PyAny>>> {
        if let Some(name) = exactly::<PyString>(name) {
            return Some(Ok(Name::Str(name.clone())));
        }
        // There are zones and errors in here as well.
        self.known.calls += 1;
        let class = self.known.class_of(name);
        let Class { kind, base } = self.good(class)?;
        if let Some(Base::Str) = base {
            let name = self.good(name.cast::<PyString>().map_err(PyErr::from))?;
            return Some(Ok(Name::Str(name.clone())));
        }
        if !self.has(NON_STR_KEYS) {
            return self.error("Dict key must be str");
        }
        if let (Some(Kind::Enum(_)), None) = (kind, base) {
            let value = name.getattr(intern!(name.py(), "value"));
            return self.good(value).map(Err);
        }
        if name.is_none() {
            return Some(Ok(Name::new(b"null")));
        }
        if let Some(flag) = exactly::<PyBool>(name) {
            return Some(Ok(Name::new(if flag.is_true() { b"true" } else { b"false" })));
        }
        if let Some(number) = exactly::<PyFloat>(name) {
            return Some(Ok(Name::new(&boltjson::to_vec(&number.value()))));
        }
        if let Ok(number) = name.cast::<PyInt>() {
            if let Ok(number) = number.extract::<i64>() {
                return Some(Ok(Name::new(&boltjson::to_vec(&number))));
            }
            // This is what `int` itself would write, and not some class made from it.
            let py = number.py();
            let digits = py.get_type::<PyInt>().call_method1(intern!(py, "__repr__"), (number,));
            let digits = digits.and_then(|digits| Ok(digits.cast_into::<PyString>()?));
            return self.good(digits).map(|digits| Ok(Name::Str(digits)));
        }
        let mut room = [0; size_of::<Room>()];
        let len = match kind {
            Some(Kind::DateTime) => {
                let time = exactly::<PyDateTime>(name)?;
                let offset = self.known.offset(time);
                texts::date_time(time, self.good(offset)?, self.options, &mut room)
            }
            Some(Kind::Date) => texts::date(exactly::<PyDate>(name)?, &mut room),
            Some(Kind::Time) => {
                let len = texts::time(exactly::<PyTime>(name)?, self.options, &mut room);
                self.good(len)?
            }
            Some(Kind::Uuid) => texts::uuid(self.good(id_of(name))?, &mut room),
            _ => return self.error("Dict key must a type serializable with OPT_NON_STR_KEYS"),
        };
        Some(Ok(Name::Text(room, len)))
    }
}
