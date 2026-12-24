//! Arrays of numpy.
//!
//! An array knows where its numbers are, how many there are, and what kind of numbers. Numpy tells
//! all of this to other programs as well, but only one by one and in new objects, which takes longer
//! than writing a short array. So this looks at the array itself.
//!
//! As with everything in `places`, nothing here takes a layout for granted. All places are found
//! with some arrays whose contents are known, and if there is any doubt, there are no `Arrays`.

use std::ffi::c_int;
use std::{ptr, slice};

use pyo3::intern;
use pyo3::prelude::*;
use pyo3::types::{PySlice, PyType};

use crate::places::{HEAD, WORD, is_of, size_of_objects};
use crate::{Array, Direct, Element, HAS_LOCK};

/// The first flag of an array: all numbers come one after the other, just as in nested lists.
const IN_ORDER: c_int = 1;

/// How numpy says that numbers have their bytes in the order of this processor, or that they have
/// just one byte.
const USUAL_ORDER: [u8; 2] = *b"=|";

/// All kinds of simple numbers have a number below this one.
const KINDS: usize = 16;

/// A type that is an `Element`.
///
/// # Safety
///
/// There must be `size_of::<Self>()` bytes for each element.
pub unsafe trait Plain: Copy + Default {
    const ELEMENT: Element;

    /// Copies as many elements as there is room for.
    ///
    /// # Safety
    ///
    /// They have to be there.
    unsafe fn copy(from: *const u8, to: &mut [Self]);
}

macro_rules! plain {
    ($($type:ty: $element:ident;)+) => { $(
        // SAFETY: these are the same numbers with the same size.
        unsafe impl Plain for $type {
            const ELEMENT: Element = Element::$element;

            #[inline(always)]
            unsafe fn copy(from: *const u8, to: &mut [Self]) {
                // SAFETY: the caller promises that they are there. Any bytes are a number.
                //
                // Another thread can be changing them right now, because numpy lets others run while
                // it calculates. Then there are some old and some new ones, as with all programs that
                // read arrays. After this, nobody else can change what was copied.
                unsafe { ptr::copy_nonoverlapping(from, to.as_mut_ptr().cast(), size_of_val(to)) }
            }
        }
    )+ };
}

plain! {
    i8: I8;
    i16: I16;
    i32: I32;
    i64: I64;
    u8: U8;
    u16: U16;
    u32: U32;
    u64: U64;
    f32: F32;
    f64: F64;
}

// SAFETY: numpy has one byte for each of them.
unsafe impl Plain for bool {
    const ELEMENT: Element = Element::Bool;

    #[inline(always)]
    unsafe fn copy(from: *const u8, to: &mut [Self]) {
        for (i, to) in to.iter_mut().enumerate() {
            // SAFETY: the caller promises that it is there. This does not rely on it being 0 or 1.
            *to = unsafe { from.add(i).read() } != 0;
        }
    }
}

/// Where arrays have what, as so many bytes after the start of an object.
pub struct Arrays {
    class: Py<PyType>,
    /// The address of the numbers.
    data: usize,
    /// How many dimensions there are, and the address of their lengths.
    count: usize,
    lens: usize,
    flags: usize,
    dtype: usize,
    /// In the dtype, there is a number for each kind of numbers, and the order of their bytes.
    number: usize,
    order: usize,
    elements: [Option<Element>; KINDS],
}

/// What an array says about itself.
struct Raw<'a> {
    data: *const u8,
    lens: &'a [usize],
    element: Element,
}

impl Arrays {
    /// Finds out where all of this is. `class` has to be `numpy.ndarray`.
    ///
    /// Without the global lock, another thread could give an array other numbers at any time, even
    /// while it is being looked at. Numpy has no lock for that, so then it has to be asked.
    pub fn new(_: &Direct, class: &Bound<'_, PyType>) -> PyResult<Option<Self>> {
        if !HAS_LOCK {
            return Ok(None);
        }
        let py = class.py();
        let numpy = py.import(intern!(py, "numpy"))?;
        let some = |at: isize| PySlice::new(py, at, 40, 1);
        let reshape = intern!(py, "reshape");

        let line = numpy.call_method1(intern!(py, "arange"), (840,))?;
        let grid = line.call_method1(reshape, (20, 42))?;
        let deep = line.call_method1(reshape, (5, 6, 7, 4))?;
        let floats = deep.call_method1(intern!(py, "astype"), (intern!(py, "f4"),))?;
        let fixed = numpy.call_method1(intern!(py, "zeros"), ((2, 3, 5),))?;
        fixed.call_method1(intern!(py, "setflags"), (false,))?;
        let part = line.get_item(some(3))?;
        let gaps = grid.get_item((some(1), some(2)))?;
        let turned = deep.getattr(intern!(py, "T"))?;
        let samples = [line, part, grid, gaps, deep, turned, floats, fixed];
        let samples = samples.iter().map(Sample::new).collect::<PyResult<Vec<_>>>()?;

        let size = size_of_objects(class);
        let (Some(size), true) = (size, samples.iter().all(|s| s.object.get_type().is(class)))
        else {
            return Ok(None);
        };
        let find = |get: &dyn Fn(&Sample) -> Expected| only_place(&samples, size, get);
        let all_in_order =
            samples.iter().all(|sample| (sample.flags & IN_ORDER != 0) == sample.is_in_order);
        let (Some(data), Some(count), Some(flags), Some(dtype), Some(lens), true) = (
            find(&|sample| Expected::Word(sample.data)),
            find(&|sample| Expected::Int(sample.shape.len() as c_int)),
            find(&|sample| Expected::Int(sample.flags)),
            find(&|sample| Expected::Word(sample.dtype.as_ptr() as usize)),
            place_of_lens(&samples, size),
            all_in_order,
        ) else {
            return Ok(None);
        };

        let Some((number, order, elements)) = look_at_dtypes(&numpy)? else { return Ok(None) };
        let class = class.clone().unbind();
        Ok(Some(Arrays { class, data, count, lens, flags, dtype, number, order, elements }))
    }

    /// Returns `None` if the numbers are not simply there.
    ///
    /// # Safety
    ///
    /// No Python code may run as long as somebody uses the result.
    #[inline(always)]
    unsafe fn raw<'a>(&self, array: &'a Bound<'_, PyAny>) -> Option<Raw<'a>> {
        if !is_of(array, &self.class) {
            return None;
        }
        let array = array.as_ptr().cast::<u8>().cast_const();
        // SAFETY: all arrays have these at the same places. The dtype is another object that belongs
        // to the array, and there is a length for each dimension.
        unsafe {
            let dtype = array.add(self.dtype).cast::<*const u8>().read();
            let flags = array.add(self.flags).cast::<c_int>().read();
            if flags & IN_ORDER == 0 || dtype.is_null() {
                return None;
            }
            let number = dtype.add(self.number).cast::<c_int>().read();
            let order = dtype.add(self.order).read();
            let element = (*self.elements.get(number as usize)?)?;
            let count = array.add(self.count).cast::<c_int>().read() as usize;
            if !USUAL_ORDER.contains(&order) || !(1..=Array::MOST).contains(&count) {
                return None;
            }
            let lens = array.add(self.lens).cast::<*const usize>().read();
            let data = array.add(self.data).cast::<*const u8>().read();
            Some(Raw { data, lens: slice::from_raw_parts(lens, count), element })
        }
    }

    /// What there is in an array, if this can be read directly.
    #[inline(always)]
    pub fn look(&self, array: &Bound<'_, PyAny>) -> Option<Array> {
        // SAFETY: nothing else happens until this function returns.
        let Raw { lens, element, .. } = unsafe { self.raw(array)? };
        let mut all = [0; Array::MOST];
        for (to, &len) in all.iter_mut().zip(lens) {
            *to = len;
        }
        Some(Array { lens: all, count: lens.len(), element })
    }

    /// Copies the elements from number `start` on. Returns `false` if they are not there, or if they
    /// are something else.
    #[inline(always)]
    pub fn copy<T: Plain>(&self, array: &Bound<'_, PyAny>, start: usize, to: &mut [T]) -> bool {
        // SAFETY: nothing else happens until this function returns.
        let Some(Raw { data, lens, element }) = (unsafe { self.raw(array) }) else { return false };
        let all = lens.iter().try_fold(1_usize, |all, &len| all.checked_mul(len));
        let are_there = all.is_some_and(|all| start <= all && to.len() <= all - start);
        if element != T::ELEMENT || !are_there || to.is_empty() {
            return false;
        }
        // SAFETY: there are so many of them, one after the other, and this is what they are.
        unsafe { T::copy(data.add(start * size_of::<T>()), to) };
        true
    }
}

/// An array that Python has told everything about.
struct Sample<'py> {
    object: Bound<'py, PyAny>,
    data: usize,
    shape: Vec<usize>,
    strides: Vec<isize>,
    flags: c_int,
    is_in_order: bool,
    dtype: Bound<'py, PyAny>,
}

impl<'py> Sample<'py> {
    fn new(array: &Bound<'py, PyAny>) -> PyResult<Self> {
        let py = array.py();
        let about = array.getattr(intern!(py, "__array_interface__"))?;
        let flags = array.getattr(intern!(py, "flags"))?;
        Ok(Sample {
            object: array.clone(),
            data: about.get_item(intern!(py, "data"))?.get_item(0)?.extract()?,
            shape: array.getattr(intern!(py, "shape"))?.extract()?,
            strides: array.getattr(intern!(py, "strides"))?.extract()?,
            flags: flags.getattr(intern!(py, "num"))?.extract()?,
            is_in_order: flags.getattr(intern!(py, "c_contiguous"))?.extract()?,
            dtype: array.getattr(intern!(py, "dtype"))?,
        })
    }

    /// Reads a word of the object itself. It has to be inside of it.
    fn word(&self, place: usize) -> usize {
        // SAFETY: the callers stay below the size of the object, and all of it has been filled.
        unsafe { self.object.as_ptr().byte_add(place).cast::<usize>().read_unaligned() }
    }
}

/// What has to be at a place.
#[derive(PartialEq, Eq)]
enum Expected {
    Word(usize),
    Int(c_int),
    Byte(u8),
}

impl Expected {
    fn size(&self) -> usize {
        match self {
            Expected::Word(_) => WORD,
            Expected::Int(_) => size_of::<c_int>(),
            Expected::Byte(_) => 1,
        }
    }

    /// Is it there? All of these bytes have to be a part of the object.
    fn is_at(&self, object: &Bound<'_, PyAny>, place: usize) -> bool {
        let at = object.as_ptr().cast::<u8>().wrapping_add(place);
        // SAFETY: the callers stay below the size of the object, and all of it has been filled.
        unsafe {
            match self {
                Expected::Word(word) => at.cast::<usize>().read_unaligned() == *word,
                Expected::Int(int) => at.cast::<c_int>().read_unaligned() == *int,
                Expected::Byte(byte) => at.read() == *byte,
            }
        }
    }
}

/// An object, and how many bytes it has.
trait Object<'py> {
    fn object(&self) -> &Bound<'py, PyAny>;
}

impl<'py> Object<'py> for Sample<'py> {
    fn object(&self) -> &Bound<'py, PyAny> {
        &self.object
    }
}

/// The only place where all objects have what is expected. Each of them has `size` bytes.
fn only_place<'py, T: Object<'py>>(
    objects: &[T],
    size: usize,
    expected: impl Fn(&T) -> Expected,
) -> Option<usize> {
    let step = expected(objects.first()?).size();
    let mut places = (HEAD..=size.checked_sub(step)?).step_by(step).filter(|&place| {
        objects.iter().all(|object| expected(object).is_at(object.object(), place))
    });
    let place = places.next()?;
    places.next().is_none().then_some(place)
}

/// Where the arrays have the address of the lengths of their dimensions. Right after that, there is
/// the address of the strides, and both are in the same piece of memory, one after the other.
fn place_of_lens(samples: &[Sample<'_>], size: usize) -> Option<usize> {
    let mut places = (HEAD..=size.checked_sub(2 * WORD)?).step_by(WORD).filter(|&place| {
        samples.iter().all(|sample| {
            let (lens, strides) = (sample.word(place), sample.word(place + WORD));
            lens != 0 && lens % WORD == 0 && lens + sample.shape.len() * WORD == strides
        })
    });
    let place = places.next()?;
    let are_right = samples.iter().all(|sample| {
        let (lens, count) = (sample.word(place) as *const usize, sample.shape.len());
        // SAFETY: eight arrays with one to four dimensions have two addresses here that are just as
        // far away from each other as this says. That is no accident.
        let (lens, strides) = unsafe {
            let strides = lens.add(count).cast::<isize>();
            (slice::from_raw_parts(lens, count), slice::from_raw_parts(strides, count))
        };
        lens == sample.shape && strides == sample.strides
    });
    (places.next().is_none() && are_right).then_some(place)
}

struct Dtype<'py> {
    object: Bound<'py, PyAny>,
    number: c_int,
    order: u8,
}

impl<'py> Object<'py> for Dtype<'py> {
    fn object(&self) -> &Bound<'py, PyAny> {
        &self.object
    }
}

type Dtypes = (usize, usize, [Option<Element>; KINDS]);

/// Where a dtype has its number and the order of the bytes, and which elements these numbers mean.
fn look_at_dtypes(numpy: &Bound<'_, PyModule>) -> PyResult<Option<Dtypes>> {
    let py = numpy.py();
    let (mut dtypes, mut elements) = (Vec::new(), [None; KINDS]);
    // One letter for each simple type of C, and some with their bytes the other way round.
    for name in ["?", "b", "B", "h", "H", "i", "I", "l", "L", "q", "Q", "f", "d", ">h", ">i", ">d"]
    {
        let object = numpy.call_method1(intern!(py, "dtype"), (name,))?;
        let number: c_int = object.getattr(intern!(py, "num"))?.extract()?;
        let order: char = object.getattr(intern!(py, "byteorder"))?.extract()?;
        let Some(place) = elements.get_mut(number as usize) else { return Ok(None) };
        let Some(element) = Element::of(&object)? else { return Ok(None) };
        if place.is_some_and(|known| known != element) {
            return Ok(None);
        }
        *place = Some(element);
        dtypes.push(Dtype { object, number, order: order as u8 });
    }
    let sizes = dtypes.iter().map(|dtype| size_of_objects(&dtype.object.get_type()));
    let Some(size) = sizes.min().flatten() else { return Ok(None) };
    let number = only_place(&dtypes, size, |dtype| Expected::Int(dtype.number));
    let order = only_place(&dtypes, size, |dtype| Expected::Byte(dtype.order));
    Ok(number.zip(order).map(|(number, order)| (number, order, elements)))
}
