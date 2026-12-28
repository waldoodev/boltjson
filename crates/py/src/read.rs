//! Making Python objects from JSON.

use std::borrow::Cow;

use boltjson::__open::{self, Document, Maker, Spaces, Wide};
use boltjson::ErrorKind;
use peek::HAS_LOCK;
use pyo3::buffer::PyBuffer;
use pyo3::exceptions::{
    PyMemoryError, PyRecursionError, PyUnicodeDecodeError, PyUnicodeEncodeError, PyValueError,
};
use pyo3::intern;
use pyo3::prelude::*;
use pyo3::types::{
    PyBool, PyBytes, PyDict, PyFloat, PyInt, PyList, PyNone, PyString, PyTuple, PyType,
};

use crate::errors::{about_input, at_place};
use crate::memory::{Memories, Own, Pause, copy_of, guarded, memories, no_memory, with_memory};
use crate::typed;

/// What is remembered from one document to the next.
type Memory = __open::Memory<Py<PyString>, Py<PyDict>, Py<PyAny>>;

/// Makes Python objects.
pub(crate) struct Objects<'py> {
    py: Python<'py>,
    pause: Pause<'py>,
}

/// Why there is no value.
pub(crate) enum Problem {
    Json(boltjson::Error),
    Python(PyErr),
}

impl Problem {
    /// Is this something that a repair can change?
    #[cold]
    fn is_in_text(&self, py: Python<'_>) -> bool {
        match self {
            Problem::Json(error) => error.kind != ErrorKind::NoMemory,
            Problem::Python(error) => error.is_instance_of::<PyUnicodeDecodeError>(py),
        }
    }
}

impl From<boltjson::Error> for Problem {
    fn from(error: boltjson::Error) -> Self {
        Problem::Json(error)
    }
}

impl From<PyErr> for Problem {
    fn from(error: PyErr) -> Self {
        Problem::Python(error)
    }
}

impl<'py> Maker for Objects<'py> {
    type Value = Bound<'py, PyAny>;
    type Object = Bound<'py, PyDict>;
    type Name = Py<PyString>;
    type Model = Py<PyDict>;
    type Kept = Py<PyAny>;
    type Want = ();
    type Error = Problem;

    const WIDE: usize = 32;

    #[inline(always)]
    fn null(&mut self, _: ()) -> Result<Self::Value, Problem> {
        Ok(self.nothing())
    }

    #[inline(always)]
    fn boolean(&mut self, value: bool, _: ()) -> Result<Self::Value, Problem> {
        Ok(PyBool::new(self.py, value).to_owned().into_any())
    }

    #[inline(always)]
    fn whole(&mut self, number: i64, _: ()) -> Result<Self::Value, Problem> {
        Ok(PyInt::new(self.py, number).into_any())
    }

    fn large(&mut self, digits: &str, _: ()) -> Result<Self::Value, Problem> {
        Ok(self.py.get_type::<PyInt>().call1((digits,))?)
    }

    #[inline(always)]
    fn float(&mut self, number: f64, _: ()) -> Result<Self::Value, Problem> {
        Ok(PyFloat::new(self.py, number).into_any())
    }

    #[inline(always)]
    fn string(&mut self, text: &[u8]) -> Result<Self::Value, Problem> {
        // Python checks if this is UTF-8.
        Ok(PyString::from_bytes(self.py, text)?.into_any())
    }

    #[inline(never)]
    fn wide(&mut self, text: Wide<'_>) -> Result<Self::Value, Problem> {
        Ok(wide_string(self.py, text)?)
    }

    #[inline(always)]
    fn keep(&mut self, string: &Self::Value) -> Py<PyAny> {
        string.clone().unbind()
    }

    #[inline(always)]
    fn again(&mut self, string: &Py<PyAny>) -> Self::Value {
        string.bind(self.py).clone()
    }

    #[inline(always)]
    fn list(
        &mut self,
        items: impl ExactSizeIterator<Item = Self::Value>,
        _: (),
    ) -> Result<Self::Value, Problem> {
        self.pause.count();
        Ok(PyList::new(self.py, items)?.into_any())
    }

    #[inline(always)]
    fn floats<const N: usize>(&mut self, numbers: [f64; N], _: ()) -> Result<Self::Value, Problem> {
        self.pause.count();
        Ok(PyList::new(self.py, numbers)?.into_any())
    }

    #[inline(always)]
    fn wholes<const N: usize>(&mut self, numbers: [i64; N], _: ()) -> Result<Self::Value, Problem> {
        self.pause.count();
        Ok(PyList::new(self.py, numbers)?.into_any())
    }

    fn name(&mut self, text: &[u8], often: bool, _: ()) -> Result<Py<PyString>, Problem> {
        let mut name = PyString::from_bytes(self.py, text)?;
        if often {
            // Names that Python knows already make it faster to look up a member later.
            name = PyString::intern(self.py, name.to_str()?);
        }
        Ok(name.unbind())
    }

    #[inline(always)]
    fn object(&mut self, _: ()) -> Result<Self::Object, Problem> {
        self.pause.count();
        Ok(PyDict::new(self.py))
    }

    #[inline(always)]
    fn set(
        &mut self,
        object: &mut Self::Object,
        name: &Py<PyString>,
        value: Self::Value,
        _: (),
    ) -> Result<(), Problem> {
        Ok(object.set_item(name.bind(self.py), value)?)
    }

    fn get(&mut self, object: &Self::Object, name: &Py<PyString>, _: ()) -> Option<Self::Value> {
        object.get_item(name.bind(self.py)).ok()?
    }

    fn count(&mut self, object: &Self::Object) -> usize {
        object.len()
    }

    #[inline(always)]
    fn finish(&mut self, object: Self::Object, _: ()) -> Result<Self::Value, Problem> {
        Ok(object.into_any())
    }

    fn model(&mut self, object: Self::Object, _: &[(&Py<PyString>, ())], _: ()) -> Py<PyDict> {
        // Without the global lock, a table that others use as well has a lock of its own. That
        // takes longer than what sharing it saves.
        if !HAS_LOCK {
            return object.unbind();
        }
        with_shared_names(&object).unwrap_or(object).unbind()
    }

    #[inline(always)]
    fn copy(&mut self, model: &Py<PyDict>) -> Result<Self::Object, Problem> {
        self.pause.count();
        Ok(model.bind(self.py).copy()?)
    }

    fn look_up(&mut self, model: &Py<PyDict>, name: &Py<PyString>, _: ()) -> Option<Self::Value> {
        model.bind(self.py).get_item(name.bind(self.py)).ok()?
    }

    #[inline(always)]
    fn nothing(&mut self) -> Self::Value {
        PyNone::get(self.py).to_owned().into_any()
    }
}

#[inline(always)]
pub(crate) fn wide_string<'py>(py: Python<'py>, text: Wide<'_>) -> PyResult<Bound<'py, PyAny>> {
    // Python has special code for these two, but not for "utf-16-le".
    let (text, encoding) = match text {
        Wide::Bytes(text) => (text, c"latin-1"),
        Wide::Pairs(text) => (text, c"utf-16"),
    };
    let bytes = PyBytes::new(py, text);
    Ok(PyString::from_encoded_object(&bytes, Some(encoding), None)?.into_any())
}

/// Makes a dict that is the same as this one, but all copies of it use the same table of names.
///
/// Python has such dicts for the attributes of objects, because they are smaller and faster
/// to copy. Otherwise, there is no difference.
pub(crate) fn with_shared_names<'py>(dict: &Bound<'py, PyDict>) -> Option<Bound<'py, PyDict>> {
    // For more names than this, Python does not do it.
    if dict.len() > 29 {
        return None;
    }
    let py = dict.py();
    let class = py.get_type::<PyType>().call1(("Object", PyTuple::empty(py), PyDict::new(py)));
    let class = class.ok()?;
    let fill = || {
        let attributes = class.call0()?.getattr(intern!(py, "__dict__"))?.cast_into::<PyDict>()?;
        for (name, value) in dict {
            attributes.set_item(name, value)?;
        }
        PyResult::Ok(attributes)
    };
    fill().ok()?;
    // Each new object makes the table a little smaller, until there is no more room in it than
    // what the first one has needed.
    for _ in 0..32 {
        class.call0().ok()?;
    }
    let model = fill().ok()?;
    // This should never happen, but wrong objects would be really bad.
    let is_same = model.len() == dict.len()
        && model.iter().zip(dict).all(|((a, x), (b, y))| a.is(&b) && x.is(&y));
    is_same.then_some(model)
}

/// Mostly, just the first one is in use, so all threads learn from each other.
static MEMORIES: Memories<Memory> = memories();
thread_local! {
    static OWN: Own<Memory> = const { Own::new() };
}

/// Reads a JSON document.
///
/// With `repair=True`, a document that is not valid is repaired first. This finds the JSON in
/// answers of language models, closes what is still open, and corrects quotes, commas and much
/// more. Valid documents do not get slower by this.
#[pyfunction]
#[pyo3(signature = (data, /, *, r#type = None, repair = false))]
pub fn loads<'py>(
    data: &Bound<'py, PyAny>,
    r#type: Option<&Bound<'py, PyAny>>,
    repair: bool,
) -> PyResult<Bound<'py, PyAny>> {
    if let Some(kind) = r#type {
        return into_type(data, kind, repair);
    }
    if let Ok(bytes) = data.cast::<PyBytes>() {
        return read(data.py(), bytes.as_bytes(), repair);
    }
    if let Ok(text) = data.cast::<PyString>() {
        return match text.to_str() {
            Ok(text) => read(data.py(), text.as_bytes(), repair),
            Err(error) => read(data.py(), without_utf8(text, error, repair)?.as_bytes(), true),
        };
    }
    read(data.py(), &bytes_of(data)?, repair)
}

#[inline(never)]
fn into_type<'py>(
    data: &Bound<'py, PyAny>,
    kind: &Bound<'py, PyAny>,
    repair: bool,
) -> PyResult<Bound<'py, PyAny>> {
    if let Ok(bytes) = data.cast::<PyBytes>() {
        return typed::read(bytes.as_bytes(), Some(data), kind, repair);
    }
    if let Ok(text) = data.cast::<PyString>() {
        return match text.to_str() {
            Ok(text) => typed::read(text.as_bytes(), Some(data), kind, repair),
            Err(error) => {
                typed::read(without_utf8(text, error, repair)?.as_bytes(), None, kind, true)
            }
        };
    }
    typed::read(&bytes_of(data)?, None, kind, repair)
}

/// Copies the memory that some other object has: a bytearray, a memoryview, an open file.
#[inline(never)]
pub(crate) fn bytes_of(data: &Bound<'_, PyAny>) -> PyResult<Vec<u8>> {
    // This is a copy, because others could change it at any time.
    let copy = PyBuffer::<u8>::get(data).and_then(|buffer| copy_of(&buffer, data.py()));
    copy.map_err(|error| match error.is_instance_of::<PyMemoryError>(data.py()) {
        true => error,
        false => about_input("the input must be bytes, bytearray, memoryview or str"),
    })
}

/// A str can have characters that are only one half, and that is not allowed in UTF-8. This is the
/// same text without them, if it may be repaired.
#[cold]
fn without_utf8(text: &Bound<'_, PyString>, error: PyErr, repair: bool) -> PyResult<String> {
    if !error.is_instance_of::<PyUnicodeEncodeError>(text.py()) {
        return Err(error);
    }
    if !repair {
        return Err(about_input("str is not valid UTF-8: surrogates not allowed"));
    }
    with_whole_characters(text)
}

/// Puts the two halves of a character together, and replaces those that are alone.
fn with_whole_characters(text: &Bound<'_, PyString>) -> PyResult<String> {
    let mut whole = String::new();
    // The last half has nothing wrong if the text only ends too early.
    add_halves(text, &mut None, |c| {
        whole.try_reserve(4).map_err(|_| no_memory())?;
        whole.push(c.unwrap_or(char::REPLACEMENT_CHARACTER));
        Ok(())
    })?;
    Ok(whole)
}

/// Goes over the characters of a text with halves in it. There can be a half from an earlier text,
/// and if this text ends with a first half, then that is there afterwards. For all others that are
/// alone, there is no character.
pub(crate) fn add_halves(
    text: &Bound<'_, PyString>,
    half: &mut Option<u16>,
    mut add: impl FnMut(Option<char>) -> PyResult<()>,
) -> PyResult<()> {
    let encode = intern!(text.py(), "encode");
    let bytes = text.call_method1(encode, ("utf-16-le", "surrogatepass"))?;
    let units = bytes.cast::<PyBytes>()?.as_bytes().as_chunks().0;
    let units = units.iter().map(|&unit| u16::from_le_bytes(unit));
    let mut all = char::decode_utf16(half.take().into_iter().chain(units)).peekable();
    while let Some(c) = all.next() {
        let alone = c.as_ref().err().map(|error| error.unpaired_surrogate());
        match alone {
            Some(first) if first < 0xDC00 && all.peek().is_none() => *half = Some(first),
            _ => add(c.ok())?,
        }
    }
    Ok(())
}

#[inline(always)]
pub(crate) fn read<'py>(py: Python<'py>, text: &[u8], repair: bool) -> PyResult<Bound<'py, PyAny>> {
    let mut spaces = Spaces::new();
    let document = Document::new(text, &mut spaces);
    guarded(|| match read_strictly(py, &document) {
        Ok(value) => Ok(value),
        Err(problem) if repair && problem.is_in_text(py) => {
            let nothing = boltjson::Error { kind: ErrorKind::NoJson, position: 0 };
            read_broken(py, text)?.ok_or_else(|| as_error(py, text, Problem::Json(nothing)))
        }
        Err(problem) => Err(as_error(py, text, problem)),
    })
}

/// The same with a repair, but if there is no JSON in the text, this is not an error.
pub(crate) fn read_if_any<'py>(
    py: Python<'py>,
    text: &[u8],
) -> PyResult<Option<Bound<'py, PyAny>>> {
    match read_strictly(py, &Document::new(text, &mut Spaces::new())) {
        Ok(value) => Ok(Some(value)),
        Err(problem) if problem.is_in_text(py) => read_broken(py, text),
        Err(problem) => Err(as_error(py, text, problem)),
    }
}

#[inline(always)]
fn read_strictly<'py>(
    py: Python<'py>,
    document: &Document<'_>,
) -> Result<Bound<'py, PyAny>, Problem> {
    // A problem is large, so it takes another way out than an object.
    let mut problem = None;
    let value = with_memory(&OWN, &MEMORIES, Memory::default, |memory| {
        let mut objects = Objects { py, pause: Pause::new(py) };
        __open::read(document, &mut objects, memory, ()).map_err(|error| problem = Some(error)).ok()
    });
    value.flatten().ok_or_else(|| {
        problem.unwrap_or_else(|| {
            let message = "too many calls of loads inside of each other";
            Problem::Python(PyRecursionError::new_err(message))
        })
    })
}

/// Repairs a document and reads it again. Returns `None` if there is no JSON in the text.
#[cold]
#[inline(never)]
pub(crate) fn read_broken<'py>(
    py: Python<'py>,
    text: &[u8],
) -> PyResult<Option<Bound<'py, PyAny>>> {
    let new = match __open::repair_broken(&as_text(text)?) {
        Ok(new) => new,
        Err(error) if error.kind == ErrorKind::NoJson => return Ok(None),
        Err(error) => return Err(as_error(py, text, Problem::Json(error))),
    };
    // Only numbers with too many digits, or too many brackets inside of each other, can still be
    // a problem here.
    match read_strictly(py, &Document::new(new.as_bytes(), &mut Spaces::new())) {
        Ok(value) => Ok(Some(value)),
        Err(problem) => Err(as_error(py, new.as_bytes(), problem)),
    }
}

/// Text that is not valid UTF-8 can be repaired as well.
pub(crate) fn as_text(text: &[u8]) -> PyResult<Cow<'_, str>> {
    if let Ok(text) = str::from_utf8(text) {
        return Ok(Cow::Borrowed(text));
    }
    let text = &text[..__open::without_last_breaks(text)];
    let mut new = String::new();
    let mut chunks = text.utf8_chunks().peekable();
    while let Some(chunk) = chunks.next() {
        new.try_reserve(chunk.valid().len() + 3).map_err(|_| no_memory())?;
        new.push_str(chunk.valid());
        // If the text ends in the middle of a character, then nothing is wrong with it.
        let is_cut = || {
            let rest = &text[text.len() - chunk.invalid().len()..];
            str::from_utf8(rest).is_err_and(|error| error.error_len().is_none())
        };
        if !chunk.invalid().is_empty() && (chunks.peek().is_some() || !is_cut()) {
            new.push(char::REPLACEMENT_CHARACTER);
        }
    }
    Ok(Cow::Owned(new))
}

/// Makes valid JSON of a text that is almost JSON, and returns it as a str.
///
/// This is what `loads` does with `repair=True` before it reads the document. Text that is valid
/// already stays as it is.
#[pyfunction]
#[pyo3(signature = (data, /))]
pub fn repair<'py>(data: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyString>> {
    let py = data.py();
    with_text(data, |text| match boltjson::repair(text) {
        Ok(new) => Ok(PyString::new(py, &new)),
        Err(error) => Err(as_error(py, text.as_bytes(), Problem::Json(error))),
    })
}

/// Is a text no valid JSON, so that it has to be repaired? And did it end before the document did?
#[pyfunction]
#[pyo3(signature = (data, /))]
pub fn _look(data: &Bound<'_, PyAny>) -> PyResult<(bool, bool)> {
    with_text(data, |text| {
        // If it is not the same text any more, there was something in it that is no character.
        if matches!(text, Cow::Borrowed(_)) && __open::is_json(text.as_bytes()) {
            return Ok((false, false));
        }
        match __open::repair_and_look(text) {
            Ok((_, is_cut_off)) => Ok((true, is_cut_off)),
            Err(error) => Err(as_error(data.py(), text.as_bytes(), Problem::Json(error))),
        }
    })
}

/// Does something with a text, which gets whole characters before if it has halves in it.
fn with_text<T>(
    data: &Bound<'_, PyAny>,
    run: impl FnOnce(&Cow<'_, str>) -> PyResult<T>,
) -> PyResult<T> {
    let py = data.py();
    let copy;
    let text = if let Ok(bytes) = data.cast::<PyBytes>() {
        as_text(bytes.as_bytes())?
    } else if let Ok(text) = data.cast::<PyString>() {
        match text.to_str() {
            Ok(text) => Cow::Borrowed(text),
            Err(error) if error.is_instance_of::<PyUnicodeEncodeError>(py) => {
                Cow::Owned(with_whole_characters(text)?)
            }
            Err(error) => return Err(error),
        }
    } else {
        copy = bytes_of(data)?;
        as_text(&copy)?
    };
    guarded(|| run(&text))
}

#[cold]
pub(crate) fn as_error(py: Python<'_>, text: &[u8], problem: Problem) -> PyErr {
    match problem {
        Problem::Json(error) if error.kind == ErrorKind::NoMemory => no_memory(),
        Problem::Json(error) => at_place(text, error),
        Problem::Python(error) => of_python(py, text, error),
    }
}

/// Python found something that it cannot make an object of.
#[cold]
fn of_python(py: Python<'_>, text: &[u8], error: PyErr) -> PyErr {
    if error.is_instance_of::<PyUnicodeDecodeError>(py) {
        let position = str::from_utf8(text).map_or_else(|error| error.valid_up_to(), |_| 0);
        return at_place(text, boltjson::Error { kind: ErrorKind::NotUtf8, position });
    }
    if error.is_instance_of::<PyValueError>(py) {
        // There is a limit for the number of digits, because reading them takes long.
        return about_input(&error.value(py).to_string());
    }
    error
}
