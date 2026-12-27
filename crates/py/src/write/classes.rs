//! What is known about the classes of values, apart from the usual ones.

use std::num::NonZeroU32;
use std::sync::Arc;

use peek::{Arrays, Numbers, Slot};
use pyo3::intern;
use pyo3::prelude::*;
use pyo3::types::{
    IntoPyDict, PyDate, PyDateTime, PyDict, PyInt, PyList, PyString, PyTime, PyTuple, PyType,
};

use crate::write::known::{Known, exactly};
use crate::write::others::Fragment;

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Tuple,
    Fragment,
    /// Python has this since 3.15. It is not made from `dict`.
    FrozenDict,
    DateTime,
    Date,
    Time,
    Uuid,
    /// If this is true, `value` is the usual one, and not one that somebody has written for it.
    Enum(bool),
    /// `zoneinfo.ZoneInfo`. All that its objects can do is what this class has.
    Zone,
    /// With the place of its members.
    Dataclass(u16),
    /// A dataclass whose objects do not have a dict, with its number in `slots`.
    Slots(u16),
    /// Parts of numpy.
    Array,
    Number,
    /// The same, but it can be read directly, with its number in `numbers`.
    DirectNumber(u16),
    Float32,
    DateTime64,
}

/// A usual class that some other class is made from.
#[derive(Clone, Copy)]
pub(super) enum Base {
    Str,
    Int,
    List,
    Dict,
}

#[derive(Clone, Copy)]
pub(super) struct Class {
    pub kind: Option<Kind>,
    pub base: Option<Base>,
}

/// How long something that was found out about a class stays true.
#[derive(Clone, Copy)]
enum Lasts {
    Always,
    /// As long as the class has this version.
    With(NonZeroU32),
    /// Nobody can tell.
    Never,
}

/// Room for one class.
struct Place {
    /// If there is none, this place is free.
    class: Option<Py<PyType>>,
    is: Class,
    lasts: Lasts,
}

/// So many places there are.
const PLACES: usize = 1 << BITS;
const BITS: u32 = 10;

/// The classes that have come up.
pub(super) struct Classes {
    /// Each class is at its `spot`, or at the next place that was free. At least half of them are
    /// free, so every search ends soon.
    places: Box<[Place; PLACES]>,
    count: usize,
    /// The names of the fields of dataclasses that do not have a dict.
    pub slots: Vec<Arc<[Py<PyString>]>>,
    /// How to read the numbers of numpy.
    pub numbers: Vec<Numbers>,
    /// Where an UUID has its number.
    pub ids: Option<Slot>,
    /// How to read arrays of numpy.
    pub arrays: Option<Arrays>,
}

impl Classes {
    /// After so many of them, start again. A program can make new classes all the time, and those
    /// in here stay in memory.
    const MOST: usize = PLACES / 2;

    pub fn new() -> Self {
        let is = Class { kind: None, base: None };
        let places = (0..PLACES).map(|_| Place { class: None, is, lasts: Lasts::Never });
        let places = places.collect::<Box<[_]>>().try_into().ok();
        let places = places.expect("there are just as many");
        let (slots, numbers) = (Vec::new(), Vec::new());
        Classes { places, count: 0, slots, numbers, ids: None, arrays: None }
    }

    /// Where the class with this address is, or the free place that it can have.
    #[inline(always)]
    fn place(&self, class: usize) -> (usize, bool) {
        // The highest bits of this depend on all others.
        let mut at = ((class as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - BITS)) as usize;
        loop {
            let known = self.places[at].class.as_ref().map_or(0, |class| class.as_ptr() as usize);
            if known == class {
                return (at, true);
            }
            if known == 0 {
                return (at, false);
            }
            at = (at + 1) % PLACES;
        }
    }
}

impl Known {
    /// The class of a value.
    pub fn class_of(&mut self, value: &Bound<'_, PyAny>) -> PyResult<Class> {
        match self.known_class(value) {
            Some(class) => Ok(*class),
            None => self.look_again(value),
        }
    }

    /// The class of a value, if it has been there before and is still the same.
    #[inline(always)]
    pub fn known_class(&self, value: &Bound<'_, PyAny>) -> Option<&Class> {
        let (place, is_there) = self.classes.place(value.get_type_ptr() as usize);
        let place = &self.classes.places[place];
        let is_same = is_there
            && match place.lasts {
                Lasts::Always => true,
                Lasts::With(version) => self.class_version(value) == Some(version),
                Lasts::Never => false,
            };
        is_same.then_some(&place.is)
    }

    #[inline(always)]
    fn class_version(&self, value: &Bound<'_, PyAny>) -> Option<NonZeroU32> {
        self.direct.as_ref()?.class_version(value)
    }

    /// Looks at a class for the first time, or once more because it can be another one by now.
    #[inline(never)]
    pub fn look_again(&mut self, value: &Bound<'_, PyAny>) -> PyResult<Class> {
        let class = value.get_type();
        let version = self.class_version(value);
        let (place, is_there) = self.classes.place(class.as_ptr() as usize);
        let is = match self.classes.places[place].is {
            // All that this can become is a dataclass.
            known @ Class { kind: None, .. } if is_there && own_fields(&class)?.is_none() => known,
            _ => {
                if self.classes.count >= Classes::MOST {
                    self.classes = Classes::new();
                }
                self.look_at(value, &class)?
            }
        };
        let can_change = match is {
            Class { kind: None, base } => base.is_none(),
            Class { kind: Some(Kind::Zone), .. } => self.zones.of_zone_info.is_some(),
            Class { kind, .. } => matches!(kind, Some(Kind::Enum(true))),
        };
        let lasts = match version {
            _ if !can_change => Lasts::Always,
            // Looking at it can run Python code, and that can have changed the class meanwhile.
            Some(version) if self.class_version(value) == Some(version) => Lasts::With(version),
            _ => Lasts::Never,
        };
        let (place, is_there) = self.classes.place(class.as_ptr() as usize);
        self.classes.count += usize::from(!is_there);
        self.classes.places[place] = Place { class: Some(class.unbind()), is, lasts };
        Ok(is)
    }

    /// Finds out what kind of class this is.
    fn look_at(&mut self, value: &Bound<'_, PyAny>, class: &Bound<'_, PyType>) -> PyResult<Class> {
        let py = class.py();
        let modules = py.import(intern!(py, "sys"))?.getattr(intern!(py, "modules"))?;
        let modules = modules.cast_into::<PyDict>()?;
        // If there is an object of a class, its module must have been imported by somebody.
        let find = |module: &str, name: &str| -> Option<Bound<'_, PyAny>> {
            // Python remembers each string that it was asked for, but only by its address. So it
            // has to be the same one every time.
            let name = PyString::intern(py, name);
            modules.get_item(module).ok()??.getattr(name).ok()
        };
        let is = |module, name| find(module, name).is_some_and(|known| known.is(class));

        let base = if class.is_subclass_of::<PyString>()? {
            Some(Base::Str)
        } else if class.is_subclass_of::<PyInt>()? {
            Some(Base::Int)
        } else if class.is_subclass_of::<PyList>()? {
            Some(Base::List)
        } else if class.is_subclass_of::<PyDict>()? {
            Some(Base::Dict)
        } else {
            None
        };
        let is_enum = match find("enum", "EnumMeta") {
            Some(meta) => class.is_instance(&meta)?,
            None => false,
        };
        let kind = if class.is(py.get_type::<PyTuple>()) {
            Some(Kind::Tuple)
        } else if class.is(py.get_type::<Fragment>()) {
            Some(Kind::Fragment)
        } else if is("builtins", "frozendict") {
            Some(Kind::FrozenDict)
        } else if let Some(kind) = kind_of_time(value, &modules)? {
            Some(kind)
        } else if is_uuid(class) {
            if self.classes.ids.is_none()
                && let Some(direct) = &self.direct
            {
                let make = |number: u128| {
                    let number = [(intern!(py, "int"), number)].into_py_dict(py)?;
                    class.call((), Some(&number))
                };
                // If this does not work, it is asked for the number each time.
                let slot = Slot::of_whole(direct, class, intern!(py, "int"), make);
                self.classes.ids = slot.unwrap_or_default();
            }
            Some(Kind::Uuid)
        } else if is_enum {
            let usual = find("enum", "Enum");
            Some(Kind::Enum(match usual {
                Some(usual) if self.direct.is_some() => has_usual_value(value, class, &usual)?,
                _ => false,
            }))
        } else if is("zoneinfo", "ZoneInfo")
            && !value.hasattr(intern!(py, "__dict__"))?
            && !value.hasattr(intern!(py, "normalize"))?
        {
            // It is only good as long as the class stays the same, and otherwise nobody knows that.
            self.zones.of_zone_info = match self.class_version(value) {
                Some(_) => Some(class.getattr(intern!(py, "utcoffset"))?.unbind()),
                None => None,
            };
            Some(Kind::Zone)
        } else if let Some(fields) = own_fields(class)? {
            Some(self.dataclass(value, class, &fields, find("dataclasses", "_FIELD"))?)
        } else if is("numpy", "ndarray") {
            if let Some(direct) = &self.direct {
                // If this does not work, numpy is asked for everything each time.
                self.classes.arrays = Arrays::new(direct, class).unwrap_or_default();
            }
            Some(Kind::Array)
        } else if is("numpy", "float32") {
            Some(match self.number(value) {
                Kind::Number => Kind::Float32,
                kind => kind,
            })
        } else if is("numpy", "float16") {
            Some(Kind::Float32)
        } else if is("numpy", "datetime64") {
            Some(Kind::DateTime64)
        } else if is("numpy", "float64") || is("numpy", "bool") || is_whole(class, &find)? {
            Some(self.number(value))
        } else {
            None
        };
        Ok(Class { kind, base })
    }

    /// Finds out how to read the numbers of this class of numpy.
    fn number(&mut self, value: &Bound<'_, PyAny>) -> Kind {
        let numbers = self.direct.and_then(|direct| Numbers::new(&direct, value).ok()?);
        let Some(numbers) = numbers else { return Kind::Number };
        self.classes.numbers.push(numbers);
        Kind::DirectNumber((self.classes.numbers.len() - 1) as u16)
    }

    fn dataclass(
        &mut self,
        value: &Bound<'_, PyAny>,
        class: &Bound<'_, PyType>,
        fields: &Bound<'_, PyDict>,
        normal: Option<Bound<'_, PyAny>>,
    ) -> PyResult<Kind> {
        let py = class.py();
        let has_slots =
            class.getattr(intern!(py, "__dict__"))?.contains(intern!(py, "__slots__"))?;
        if !has_slots && value.getattr_opt(intern!(py, "__dict__"))?.is_some() {
            return Ok(Kind::Dataclass(self.shapes.add_class()));
        }
        let mut names = Vec::new();
        for (name, field) in peek::members(fields)? {
            // There are fields that are not a part of the objects, but only of the class.
            let kind = field.getattr(intern!(py, "_field_type"))?;
            let name = name.cast_into::<PyString>()?;
            if normal.as_ref().is_none_or(|normal| kind.is(normal)) && !is_hidden(&name) {
                names.push(name.unbind());
            }
        }
        self.classes.slots.push(names.into());
        Ok(Kind::Slots((self.classes.slots.len() - 1) as u16))
    }
}

/// Some tools for tests put classes of their own into the module `datetime` for a while. So this
/// does not ask the module but Python itself.
fn kind_of_time(value: &Bound<'_, PyAny>, modules: &Bound<'_, PyDict>) -> PyResult<Option<Kind>> {
    // If nobody has imported it, there is no need to do that now.
    if !modules.contains(intern!(value.py(), "datetime"))? {
        return Ok(None);
    }
    Ok(if exactly::<PyDateTime>(value).is_some() {
        Some(Kind::DateTime)
    } else if exactly::<PyDate>(value).is_some() {
        Some(Kind::Date)
    } else if exactly::<PyTime>(value).is_some() {
        Some(Kind::Time)
    } else {
        None
    })
}

/// The same here: what the module has can be another class at the moment.
fn is_uuid(class: &Bound<'_, PyType>) -> bool {
    is_from(class, "uuid") && class.qualname().is_ok_and(|name| name == "UUID")
}

/// Does a class say that it is from this module?
fn is_from(class: &Bound<'_, PyType>, name: &str) -> bool {
    let module = class.getattr(intern!(class.py(), "__module__"));
    module.is_ok_and(|module| module.cast::<PyString>().is_ok_and(|module| *module == name))
}

/// Names like this are not written if they are in a dataclass.
pub(super) fn is_hidden(name: &Bound<'_, PyString>) -> bool {
    name.to_str().is_ok_and(|name| name.starts_with('_'))
}

/// Has this class itself something with this name, and not only one that it is made from?
fn has_own(class: &Bound<'_, PyAny>, name: &Bound<'_, PyString>) -> PyResult<bool> {
    // Asking for the attribute is slow if it is not there, because then Python makes an error
    // first.
    class.getattr(intern!(class.py(), "__dict__"))?.contains(name)
}

/// The fields of a dataclass. Classes that are only made from one do not count.
fn own_fields<'py>(class: &Bound<'py, PyType>) -> PyResult<Option<Bound<'py, PyDict>>> {
    let name = intern!(class.py(), "__dataclass_fields__");
    if !has_own(class, name)? {
        return Ok(None);
    }
    Ok(class.getattr(name)?.cast_into().ok())
}

/// Is the `value` of an enum the one that all of them have? Then it is only another name for
/// `_value_`.
fn has_usual_value(
    value: &Bound<'_, PyAny>,
    class: &Bound<'_, PyType>,
    usual: &Bound<'_, PyAny>,
) -> PyResult<bool> {
    let name = intern!(value.py(), "value");
    for class in class.mro() {
        if has_own(&class, name)? {
            let is_same = || {
                let other = value.getattr(intern!(value.py(), "_value_"))?;
                Ok::<_, PyErr>(value.getattr(name)?.is(&other))
            };
            return Ok(class.is(usual) && is_same().unwrap_or(false));
        }
    }
    Ok(false)
}

/// Is this one of the many classes that numpy has for whole numbers?
fn is_whole<'py>(
    class: &Bound<'py, PyType>,
    find: &impl Fn(&str, &str) -> Option<Bound<'py, PyAny>>,
) -> PyResult<bool> {
    let Some(whole) = find("numpy", "integer") else { return Ok(false) };
    // If somebody else has made one from these, it is up to them.
    if !class.is_subclass(&whole)? || !is_from(class, "numpy") {
        return Ok(false);
    }
    // Lengths of time are numbers as well, but not without their unit.
    Ok(!match find("numpy", "timedelta64") {
        Some(time) => class.is_subclass(&time)?,
        None => false,
    })
}
