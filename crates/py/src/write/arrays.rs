//! Writing what numpy has: arrays and single numbers.

use std::convert::Infallible;

use boltjson::__open::{Out, Simd, ToJson};
use peek::{Element, Number, Plain};
use pyo3::buffer::{self, PyBuffer};
use pyo3::intern;
use pyo3::prelude::*;
use pyo3::types::PyInt;

use crate::memory::{copy_of, no_memory};
use crate::write::classes::Kind;
use crate::write::known::exactly;
use crate::write::others::Step;
use crate::write::texts;
use crate::write::{DEEPEST, MANY, Writer, after};

/// A list in an array.
#[derive(Clone, Copy)]
struct Part {
    start: usize,
    count: usize,
    /// If these are all lists of the same short length, this is how long they are, or 1.
    row: usize,
}

/// This is how numpy says that there is no time.
const NO_TIME: i64 = i64::MIN;

/// What came out of something that Python can refuse to do. There is no result if this is not
/// possible at all, and `None` as the result if there was some error.
type Tried = PyResult<Option<Option<usize>>>;

/// Something like `numpy.array(5)` is just a number. It gives no access to its memory.
#[cold]
fn has_no_dimension(array: &Bound<'_, PyAny>) -> bool {
    let count =
        array.getattr(intern!(array.py(), "ndim")).and_then(|count| count.extract::<usize>());
    count.is_ok_and(|count| count == 0)
}

macro_rules! elements {
    ($($room:ident: $type:ty, $element:ident;)+) => {
        /// Memory for what was just copied from an array.
        #[derive(Default)]
        pub(super) struct Rooms {
            $($room: Vec<$type>,)+
        }

        trait Copied: Plain + ToJson {
            fn room(rooms: &mut Rooms) -> &mut Vec<Self>;
        }

        $(
            impl Copied for $type {
                fn room(rooms: &mut Rooms) -> &mut Vec<Self> {
                    &mut rooms.$room
                }
            }
        )+

        impl<'py, S: Simd, O: Out<Full = Infallible>, const PRETTY: bool>
            Writer<'_, 'py, S, O, PRETTY>
        {
            /// Writes an array without the help of numpy. There is `None` if that is not possible,
            /// and `Some(None)` if there was some error.
            #[inline(always)]
            fn without_numpy(
                &mut self,
                value: &Bound<'py, PyAny>,
                at: usize,
            ) -> Option<Option<usize>> {
                let found = self.known.classes.arrays.as_ref()?.look(value)?;
                let shape = found.shape();
                Some(match found.element {
                    $(Element::$element => self.copied::<$type>(value, shape, at),)+
                })
            }
        }
    };
}

elements! {
    flags: bool, Bool;
    i8: i8, I8;
    i16: i16, I16;
    i32: i32, I32;
    i64: i64, I64;
    u8: u8, U8;
    u16: u16, U16;
    u32: u32, U32;
    u64: u64, U64;
    f32: f32, F32;
    f64: f64, F64;
}

impl<'py, S: Simd, O: Out<Full = Infallible>, const PRETTY: bool> Writer<'_, 'py, S, O, PRETTY> {
    /// Writes an array of numpy, if there are such arrays by now.
    #[inline(never)]
    pub(super) fn direct_array(
        &mut self,
        value: &Bound<'py, PyAny>,
        place: u16,
        at: usize,
    ) -> Option<usize> {
        self.without_numpy(value, at).unwrap_or_else(|| self.any_other(value, place, at))
    }

    #[inline(never)]
    fn copied<T: Copied>(
        &mut self,
        array: &Bound<'py, PyAny>,
        shape: &[usize],
        at: usize,
    ) -> Option<usize> {
        let mut room = std::mem::take(T::room(&mut self.known.rooms));
        let end = self.nested(
            shape,
            !PRETTY,
            0,
            at,
            &mut |writer, Part { start, count, row }, mut at| {
                let most = MANY / row * row;
                for first in (0..count).step_by(most) {
                    let len = most.min(count - first);
                    if room.len() < len {
                        if room.try_reserve(len).is_err() {
                            return writer.fail(no_memory());
                        }
                        room.resize(len, T::default());
                    }
                    let items = &mut room[..len];
                    let arrays = writer.known.classes.arrays.as_ref()?;
                    if !arrays.copy(array, start + first, items) {
                        // Nothing runs in between that could change it.
                        return writer.error("the array was changed while it was written");
                    }
                    at = writer.some(items, row, first == 0, at);
                }
                Some(at)
            },
        );
        *T::room(&mut self.known.rooms) = room;
        end
    }

    /// Writes some items of a list, or of rows if there are several numbers in a `row`.
    #[inline(always)]
    fn some<T: ToJson>(&mut self, items: &[T], row: usize, is_first: bool, mut at: usize) -> usize {
        if PRETTY {
            for (i, item) in items.iter().enumerate() {
                at = self.byte(if is_first && i == 0 { b'[' } else { b',' }, at);
                at = self.new_line(at);
                at = self.plain(item, at);
            }
            return at;
        }
        match row {
            2 => self.part(items.as_chunks::<2>().0, is_first, at),
            3 => self.part(items.as_chunks::<3>().0, is_first, at),
            4 => self.part(items.as_chunks::<4>().0, is_first, at),
            _ => self.part(items, is_first, at),
        }
    }

    #[inline(never)]
    pub(super) fn numpy(
        &mut self,
        value: &Bound<'py, PyAny>,
        kind: Kind,
        at: usize,
    ) -> Option<Step<'py>> {
        let py = value.py();
        match kind {
            Kind::Array => {
                // This is for the first one of all, because now it is known how to do that.
                if let Some(end) = self.without_numpy(value, at) {
                    return end.map(Step::Done);
                }
                let end = self.array(value, at);
                if !matches!(end, Ok(Some(_))) && has_no_dimension(value) {
                    // This is what is in there.
                    let number = value.get_item(());
                    return self.good(number).map(Step::Instead);
                }
                match self.good(end)? {
                    Some(end) => end.map(Step::Done),
                    None if self.default.is_some() => self.unknown(value),
                    None => self.error("unsupported datatype in numpy array"),
                }
            }
            Kind::Float32 => {
                let number = value.extract::<f64>();
                let number = self.good(number)? as f32;
                Some(Step::Done(self.plain(&number, at)))
            }
            Kind::DateTime64 => {
                let micros = value
                    .call_method1(intern!(py, "astype"), ("M8[us]",))
                    .and_then(|time| time.call_method1(intern!(py, "astype"), ("i8",))?.extract());
                let micros = self.good(micros)?;
                self.time(micros, at).map(Step::Done)
            }
            _ => {
                // This makes one of Python's own numbers of it.
                let number = value.call_method0(intern!(py, "item"));
                let number = self.good(number)?;
                let Some(whole) = exactly::<PyInt>(&number) else {
                    return Some(Step::Instead(number));
                };
                // The option for the largest numbers is not about those of numpy.
                if let Ok(whole) = whole.extract::<i64>() {
                    return Some(Step::Done(self.plain(&whole, at)));
                }
                let whole = self.good(whole.extract::<u64>())?;
                Some(Step::Done(self.plain(&whole, at)))
            }
        }
    }

    /// Writes a single number of a class that is known by now.
    #[inline(never)]
    pub(super) fn single_number(
        &mut self,
        value: &Bound<'py, PyAny>,
        class: u16,
        at: usize,
    ) -> Option<usize> {
        Some(match self.known.classes.numbers[class as usize].get(value)? {
            Number::Float(number) => self.float(number, at),
            Number::Single(number) => self.plain(&number, at),
            Number::Whole(number) => self.plain(&number, at),
            Number::Large(number) => self.plain(&number, at),
            Number::Bool(flag) => self.plain(&flag, at),
        })
    }

    fn time(&mut self, micros: i64, mut at: usize) -> Option<usize> {
        if micros == NO_TIME {
            return Some(self.plain(&(), at));
        }
        let Ok(room) = self.out.window(&mut at);
        match texts::since_1970(micros, self.options, after::<0, _>(room)) {
            Some(len) => Some(at + len),
            None => self.error("numpy.datetime64 is only supported for the years 0 to 9999"),
        }
    }

    fn array(&mut self, array: &Bound<'py, PyAny>, at: usize) -> Tried {
        let py = array.py();
        let mut array = array.clone();
        let mut dtype = array.getattr(intern!(py, "dtype"))?;
        let is_native: bool = dtype.getattr(intern!(py, "isnative"))?.extract()?;
        let flags = array.getattr(intern!(py, "flags"))?;
        let is_aligned: bool = flags.getattr(intern!(py, "aligned"))?.extract()?;
        // For numpy, an array without any items is aligned wherever it is. PyO3 looks at the
        // address.
        let is_empty = array.getattr(intern!(py, "size"))?.extract::<usize>()? == 0;
        if !is_native || !is_aligned || is_empty {
            // The bytes are in the order of another kind of processor, or the numbers are at odd
            // addresses. A copy has neither.
            let order = dtype.call_method1(intern!(py, "newbyteorder"), ("=",))?;
            array = array.call_method1(intern!(py, "astype"), (order,))?;
            dtype = array.getattr(intern!(py, "dtype"))?;
        }
        let kind: char = dtype.getattr(intern!(py, "kind"))?.extract()?;
        let size: usize = dtype.getattr(intern!(py, "itemsize"))?.extract()?;
        match (kind, size) {
            ('f', 8) => {
                // With the compiler of Microsoft, `longdouble` is the same, but it does not say so.
                array = array.call_method1(intern!(py, "view"), ("f8",))?;
                self.numbers::<f64, _>(&array, |number| number, at)
            }
            ('f', 4) => self.numbers::<f32, _>(&array, |number| number, at),
            ('f', 2) => {
                array = array.call_method1(intern!(py, "astype"), ("f4",))?;
                self.numbers::<f32, _>(&array, |number| number, at)
            }
            ('i', 8) => self.numbers::<i64, _>(&array, |number| number, at),
            ('i', 4) => self.numbers::<i32, _>(&array, |number| number, at),
            ('i', 2) => self.numbers::<i16, _>(&array, |number| number, at),
            ('i', 1) => self.numbers::<i8, _>(&array, |number| number, at),
            ('u', 8) => self.numbers::<u64, _>(&array, |number| number, at),
            ('u', 4) => self.numbers::<u32, _>(&array, |number| number, at),
            ('u', 2) => self.numbers::<u16, _>(&array, |number| number, at),
            ('u', 1) => self.numbers::<u8, _>(&array, |number| number, at),
            ('b', 1) => {
                array = array.call_method1(intern!(py, "view"), ("u1",))?;
                self.numbers::<u8, _>(&array, |number| number != 0, at)
            }
            ('M', 8) => {
                array = array.call_method1(intern!(py, "astype"), ("M8[us]",))?;
                self.times(&array.call_method1(intern!(py, "view"), ("i8",))?, at)
            }
            _ => Ok(None),
        }
    }

    fn numbers<T: buffer::Element + Default, U: ToJson>(
        &mut self,
        array: &Bound<'py, PyAny>,
        convert: impl Fn(T) -> U,
        at: usize,
    ) -> Tried {
        let buffer = PyBuffer::<T>::get(array)?;
        let numbers = copy_of(&buffer, array.py())?;
        // The next ones in the way they get written.
        let mut items = Vec::new();
        self.array_of(buffer.shape(), !PRETTY, at, |writer, Part { start, count, row }, mut at| {
            for (i, numbers) in numbers[start..][..count].chunks(MANY / row * row).enumerate() {
                items.clear();
                items.extend(numbers.iter().map(|&number| convert(number)));
                at = writer.some(&items, row, i == 0, at);
            }
            Some(at)
        })
    }

    fn times(&mut self, array: &Bound<'py, PyAny>, at: usize) -> Tried {
        let buffer = PyBuffer::<i64>::get(array)?;
        let numbers = copy_of(&buffer, array.py())?;
        self.array_of(buffer.shape(), false, at, |writer, Part { start, count, .. }, mut at| {
            for (i, &micros) in numbers[start..][..count].iter().enumerate() {
                at = writer.byte(if i == 0 { b'[' } else { b',' }, at);
                at = writer.line(at);
                at = writer.time(micros, at)?;
            }
            Some(at)
        })
    }

    /// Writes an array that has this shape. The function writes the items of a list, with the
    /// bracket at its start, but not with the one at its end. It can also be given `rows`.
    fn array_of(
        &mut self,
        shape: &[usize],
        rows: bool,
        at: usize,
        mut write: impl FnMut(&mut Self, Part, usize) -> Option<usize>,
    ) -> Tried {
        Ok(Some(self.nested(shape, rows, 0, at, &mut write)))
    }

    fn nested(
        &mut self,
        shape: &[usize],
        rows: bool,
        start: usize,
        mut at: usize,
        write: &mut impl FnMut(&mut Self, Part, usize) -> Option<usize>,
    ) -> Option<usize> {
        let (&len, inside) = shape.split_first()?;
        if len == 0 {
            return Some(self.two(*b"[]", at));
        }
        if self.depth == DEEPEST {
            return self.error("Recursion limit reached");
        }
        self.depth += 1;
        match inside {
            [] => at = write(self, Part { start, count: len, row: 1 }, at)?,
            &[row @ 2..=4] if rows => at = write(self, Part { start, count: len * row, row }, at)?,
            _ => {
                let size: usize = inside.iter().product();
                for i in 0..len {
                    at = self.byte(if i == 0 { b'[' } else { b',' }, at);
                    at = self.line(at);
                    at = self.nested(inside, rows, start + i * size, at, write)?;
                }
            }
        }
        self.depth -= 1;
        at = self.line(at);
        Some(self.byte(b']', at))
    }
}
