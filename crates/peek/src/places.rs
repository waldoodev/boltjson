//! What always lies at the same place in all objects of a class.
//!
//! Nothing here takes a layout for granted. The place is found with some objects whose contents are
//! known, and if it is not the same one for all of them, there is no `Slot` and no `Numbers`.

use std::num::NonZeroU32;
use std::ptr;
#[cfg(Py_GIL_DISABLED)]
use std::sync::atomic::{AtomicU32, Ordering};

use pyo3::ffi;
use pyo3::intern;
use pyo3::prelude::*;
use pyo3::types::{PyDateTime, PyDelta, PyDict, PyString, PyType, PyTzInfo};

use crate::lock::{Lock, Section};
use crate::objects::Seen;
use crate::{Direct, Element, Moment, Number};

/// Each object starts with the count of its references and its class.
pub(crate) const HEAD: usize = size_of::<ffi::PyObject>();
pub(crate) const WORD: usize = size_of::<usize>();

/// How many bytes each object of a class has, if that is the same for all of them.
pub(crate) fn size_of_objects(class: &Bound<'_, PyType>) -> Option<usize> {
    let class = class.as_type_ptr();
    // SAFETY: each class has these. They never change.
    let (size, item) = unsafe { ((*class).tp_basicsize, (*class).tp_itemsize) };
    if item == 0 { usize::try_from(size).ok() } else { None }
}

#[inline(always)]
pub(crate) fn is_of(object: &Bound<'_, PyAny>, class: &Py<PyType>) -> bool {
    object.get_type_ptr().cast() == class.as_ptr()
}

/// The place of an attribute that points to another object.
pub struct Slot {
    class: Py<PyType>,
    /// So many bytes after the start of the object.
    offset: usize,
}

impl Slot {
    /// Where the zones of `datetime.timezone` keep how far they are away from UTC. This is a part
    /// of Python that is written in C, and it always has been a pointer to a `timedelta`.
    pub fn of_zones(_: &Direct, py: Python<'_>) -> PyResult<Option<Self>> {
        let offsets = [(0, 7200), (0, -34_200), (-1, 60)];
        let zones = offsets.map(|(days, seconds)| -> PyResult<_> {
            let zone = PyTzInfo::fixed_offset(py, PyDelta::new(py, days, seconds, 0, true)?)?;
            let offset = zone.call_method1(intern!(py, "utcoffset"), (py.None(),))?;
            Ok((zone.into_any(), offset))
        });
        let [a, b, c] = zones;
        Ok(Self::find(&[a?, b?, c?]))
    }

    /// Where the objects of a class have the attribute with this name. The class has to be written
    /// in Python, with this name in its `__slots__`. Then Python itself has a pointer there.
    ///
    /// `make` makes an object that has a number as this attribute.
    pub fn of_whole<'py>(
        _: &Direct,
        class: &Bound<'py, PyType>,
        name: &Bound<'py, PyString>,
        make: impl Fn(u128) -> PyResult<Bound<'py, PyAny>>,
    ) -> PyResult<Option<Self>> {
        let py = class.py();
        let slots =
            py.import(intern!(py, "types"))?.getattr(intern!(py, "MemberDescriptorType"))?;
        let own = class.getattr(intern!(py, "__dict__"))?.get_item(name)?;
        if !own.get_type().is(&slots) || !is_written_in_python(class) {
            return Ok(None);
        }
        let mut objects = Vec::new();
        for number in [1 << 127, u128::MAX / 3, u128::MAX] {
            let object = make(number)?;
            let attribute = object.getattr(name)?;
            if !object.get_type().is(class) || attribute.extract::<u128>()? != number {
                return Ok(None);
            }
            objects.push((object, attribute));
        }
        Ok(Self::find(&objects))
    }

    /// Finds the place where each of these objects has a pointer to the one after it here.
    fn find(objects: &[(Bound<'_, PyAny>, Bound<'_, PyAny>)]) -> Option<Self> {
        let class = objects.first()?.0.get_type();
        let size = size_of_objects(&class)?;
        let mut offsets = (HEAD..size).step_by(WORD).filter(|offset| {
            objects.iter().all(|(object, attribute)| {
                // SAFETY: this is a part of the object, and Python has filled all of it.
                let word = || unsafe { object.as_ptr().byte_add(*offset).cast::<usize>().read() };
                let is_inside = offset + WORD <= size && object.get_type().is(&class);
                is_inside && word() == attribute.as_ptr() as usize
            })
        });
        let offset = offsets.next()?;
        let is_only_one = offsets.next().is_none();
        is_only_one.then(|| Slot { class: class.unbind(), offset })
    }

    /// # Safety
    ///
    /// The same as for `Seen::new`.
    #[inline(always)]
    unsafe fn seen<'a, 'py>(&self, object: &'a Bound<'py, PyAny>) -> Option<Seen<'a, 'py>> {
        if !is_of(object, &self.class) {
            return None;
        }
        // SAFETY: all objects of this class have a pointer there, or null if the attribute is not
        // there. The caller promises the rest.
        unsafe { object.as_ptr().byte_add(self.offset).cast::<Option<Seen<'a, 'py>>>().read() }
    }

    /// The attribute of an object, if this is one of exactly this class.
    #[inline(always)]
    pub fn get<'py>(&self, object: &Bound<'py, PyAny>) -> Option<Bound<'py, PyAny>> {
        let mut section = Section::new();
        let _lock = Lock::new(object, &mut section);
        // SAFETY: no Python code runs before there is a new reference to it.
        unsafe { self.seen(object) }.map(Seen::owned)
    }

    /// The attribute of an object as a number, if it is a whole one that is not negative and has up
    /// to 128 bits.
    #[inline(always)]
    pub fn unsigned(&self, object: &Bound<'_, PyAny>) -> Option<u128> {
        let mut section = Section::new();
        let _lock = Lock::new(object, &mut section);
        // SAFETY: nothing else happens until this function returns.
        unsafe { self.seen(object) }?.as_whole()?.unsigned()
    }
}

/// Has somebody written this class in Python? Then it can do anything when an object is made.
fn is_written_in_python(class: &Bound<'_, PyType>) -> bool {
    // SAFETY: this is a class.
    unsafe { ffi::PyType_HasFeature(class.as_type_ptr(), ffi::Py_TPFLAGS_HEAPTYPE) != 0 }
}

/// A class of numpy for single numbers. These come right after the head of each object, in the same
/// way as in an array.
pub struct Numbers {
    class: Py<PyType>,
    element: Element,
}

impl Numbers {
    /// Returns `None` if the numbers of this class are not simple ones, or if they are not there.
    pub fn new(_: &Direct, number: &Bound<'_, PyAny>) -> PyResult<Option<Self>> {
        let py = number.py();
        let class = number.get_type();
        let dtype = number.getattr(intern!(py, "dtype"))?;
        let Some(element) = Element::of(&dtype)? else { return Ok(None) };
        // Those that numpy itself has are not written in Python.
        let has_room = size_of_objects(&class).is_some_and(|all| all >= HEAD + element.size());
        if !has_room || is_written_in_python(&class) {
            return Ok(None);
        }
        let numbers = Numbers { class: class.clone().unbind(), element };
        for number in [0_i64, 1, 85, -86, 1000, -70_000, 1 << 40] {
            let made = match element {
                Element::Bool => class.call1((number != 0,)),
                Element::F32 | Element::F64 => class.call1((number as f64 / 4.0,)),
                _ => class.call1((number,)),
            };
            // Some are too large for some of the classes.
            let Ok(made) = made else { continue };
            let right = made.call_method0(intern!(py, "item"))?.extract::<f64>()?;
            if numbers.get(&made).is_none_or(|found| found.as_float() != right) {
                return Ok(None);
            }
        }
        Ok(Some(numbers))
    }

    /// The number, if this is an object of exactly this class.
    #[inline(always)]
    pub fn get(&self, number: &Bound<'_, PyAny>) -> Option<Number> {
        if !is_of(number, &self.class) {
            return None;
        }
        let place = number.as_ptr().wrapping_byte_add(HEAD);
        // SAFETY: the objects of this class have so many bytes there, and none of them is empty.
        // Any bytes are a number, and for a `bool` this only looks if there is one that is not 0.
        Some(unsafe {
            match self.element {
                Element::Bool => Number::Bool(place.cast::<u8>().read() != 0),
                Element::I8 => Number::Whole(place.cast::<i8>().read().into()),
                Element::I16 => Number::Whole(place.cast::<i16>().read().into()),
                Element::I32 => Number::Whole(place.cast::<i32>().read().into()),
                Element::I64 => Number::Whole(place.cast::<i64>().read()),
                Element::U8 => Number::Whole(place.cast::<u8>().read().into()),
                Element::U16 => Number::Whole(place.cast::<u16>().read().into()),
                Element::U32 => Number::Whole(place.cast::<u32>().read().into()),
                Element::U64 => Number::Large(place.cast::<u64>().read()),
                Element::F32 => Number::Single(place.cast::<f32>().read()),
                Element::F64 => Number::Float(place.cast::<f64>().read()),
            }
        })
    }
}

impl Number {
    fn as_float(self) -> f64 {
        match self {
            Number::Bool(flag) => flag.into(),
            Number::Whole(number) => number as f64,
            Number::Large(number) => number as f64,
            Number::Single(number) => number.into(),
            Number::Float(number) => number,
        }
    }
}

impl Direct {
    /// A number that Python changes whenever something in the class of this object changes, or in
    /// one that it is made from. The interpreter itself uses it for that. Sometimes there is none.
    #[inline(always)]
    pub fn class_version(&self, object: &Bound<'_, PyAny>) -> Option<NonZeroU32> {
        NonZeroU32::new(version_of(object))
    }

    /// The value as a date, if it is exactly that. PyO3 can do this as well, but it takes several
    /// calls for it.
    #[inline(always)]
    pub fn as_moment<'a, 'py>(&self, value: &'a Bound<'py, PyAny>) -> Option<Moment<'a, 'py>> {
        // SAFETY: this is null as long as nobody has used it. What it points to never changes.
        let known = unsafe { ffi::PyDateTimeAPI().as_ref()? };
        let class = value.get_type_ptr();
        if class == known.DateTimeType {
            // SAFETY: it is one.
            Some(Moment::Time(unsafe { value.cast_unchecked() }))
        } else if class == known.DateType {
            // SAFETY: it is one.
            Some(Moment::Date(unsafe { value.cast_unchecked() }))
        } else {
            None
        }
    }

    /// The address of the zone of a time, or 0 if it has none.
    #[inline(always)]
    pub fn zone_address(&self, time: &Bound<'_, PyDateTime>) -> usize {
        // SAFETY: this is a time. If it has a zone, it holds a reference to it.
        let zone = unsafe { ffi::PyDateTime_DATE_GET_TZINFO(time.as_ptr()) };
        let is_there = !ptr::eq(zone, none());
        if is_there { zone as usize } else { 0 }
    }
}

/// The version of the class of this object, or 0 if there is none.
#[inline(always)]
fn version_of(object: &Bound<'_, PyAny>) -> u32 {
    let class = object.get_type_ptr();
    // SAFETY: each class has this.
    #[cfg(not(Py_GIL_DISABLED))]
    return unsafe { (*class).tp_version_tag };
    // SAFETY: the same, and classes are not write-protected. Another thread can be changing it.
    #[cfg(Py_GIL_DISABLED)]
    return unsafe { AtomicU32::from_ptr(&raw mut (*class).tp_version_tag) }
        .load(Ordering::Acquire);
}

/// Where `None` is. Asking PyO3 for it makes a new reference.
#[inline(always)]
fn none() -> *mut ffi::PyObject {
    // SAFETY: it is always there.
    unsafe { ffi::Py_None() }
}

/// Does the version of a class change whenever it should?
pub(crate) fn are_versions_known(py: Python<'_>) -> PyResult<bool> {
    let class = py.get_type::<PyType>();
    let first = class.call1(("First", (py.get_type::<PyAny>(),), PyDict::new(py)))?;
    let second = class.call1(("Second", (&first,), PyDict::new(py)))?;
    let objects = [first.call0()?, second.call0()?];
    // There is one after looking for something in the class.
    let versions = || -> PyResult<[u32; 2]> {
        let mut found = [0; 2];
        for (found, object) in found.iter_mut().zip(&objects) {
            object.get_type().hasattr(intern!(py, "boltjson"))?;
            *found = version_of(object);
        }
        Ok(found)
    };
    let mut before = versions()?;
    if before != versions()? || before[0] == before[1] && before[0] != 0 {
        return Ok(false);
    }
    for i in 0..3 {
        first.setattr(intern!(py, "boltjson"), i)?;
        let now = [0, 1].map(|i| version_of(&objects[i]));
        let later = versions()?;
        let is_new = |i: usize| [now[i], later[i]].iter().all(|&new| new == 0 || new != before[i]);
        if !is_new(0) || !is_new(1) {
            return Ok(false);
        }
        before = later;
    }
    Ok(true)
}
