//! Reading a document while it is still coming in.

use std::ffi::CStr;

use boltjson::__open::{Builder, Live, Plain, end_of_thoughts, is_doubtful, start_of_document};
use boltjson::{Error, ErrorKind};
use pyo3::exceptions::{PyMemoryError, PyUnicodeEncodeError, PyValueError};
use pyo3::prelude::*;
use pyo3::pyclass::{PyTraverseError, PyVisit};
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyBool, PyBytes, PyDict, PyFloat, PyInt, PyList, PyNone, PyString};

use crate::memory::{guarded, no_memory};
use crate::read::{Problem, add_halves, as_error, bytes_of, read, read_broken, read_if_any};

/// Reads a document while it is still coming in, like the answer of a language model.
///
/// `feed` takes the next piece of the text, and `value` is what the document says until now. All
/// that is open is closed there, and a string that is not complete is there as far as it goes.
/// As long as the text is valid, each byte is read only once, no matter how small the pieces are.
///
/// With `repair=True`, the text can also be everything else that `loads` can repair. The reader
/// can skip extra commas and resume at a list or object after repairing earlier text. Ambiguous
/// input can still require reading the whole text again on each look at `value`.
#[pyclass(module = "boltjson")]
pub struct Stream {
    /// Everything that came until now.
    text: String,
    cut: Option<Cut>,
    repair: bool,
    state: State,
    /// Without a repair, nothing can come after a mistake.
    mistake: Option<Error>,
    /// Up to here, thoughts before the answer do not end.
    thoughts: usize,
    /// Where the document starts.
    start: usize,
    /// Where to look next for a container that we can resume reading after a repair.
    resume_from: usize,
    live: Live,
    tree: Tree,
    pending: Pending,
}

/// What is left for the next look at the value.
#[derive(Clone, Copy)]
enum Pending {
    Nothing,
    /// `feed` has already read the new text. Only the unfinished value needs updating.
    Show,
    /// A failed operation left text that still has to be read.
    Read,
}

/// The start of a character. The rest of it should be in the next piece.
#[derive(Clone, Copy)]
enum Cut {
    /// So many bytes of it.
    Bytes([u8; 3], usize),
    /// The first half of it, if the text is a str.
    Half(u16),
}

/// How to go on.
#[derive(Clone, Copy)]
enum State {
    /// Nobody knows yet where the document starts.
    Searching,
    /// The reader can go on where it stopped.
    Reading,
    /// It has ended, and nothing after it matters, up to this place.
    Complete(usize),
    /// The whole text has to be repaired whenever somebody wants to see what is in it.
    Broken,
    Closed,
}

#[pymethods]
impl Stream {
    #[new]
    #[pyo3(signature = (*, repair = false))]
    fn new(repair: bool) -> Self {
        Stream {
            text: String::new(),
            cut: None,
            repair,
            state: State::first(repair),
            mistake: None,
            thoughts: 0,
            start: 0,
            resume_from: 0,
            live: Live::new(0),
            tree: Tree::default(),
            pending: Pending::Nothing,
        }
    }

    /// Takes the next piece of the text: a str, bytes, bytearray or memoryview.
    ///
    /// Without `repair=True`, this raises a `JSONDecodeError` as soon as the text cannot be the
    /// start of a valid document any more. Then `value` is what comes before the mistake.
    #[pyo3(signature = (data, /))]
    fn feed(&mut self, data: &Bound<'_, PyAny>) -> PyResult<()> {
        let py = data.py();
        self.check(py)?;
        if matches!(self.state, State::Closed) {
            return Err(PyValueError::new_err("this stream is closed"));
        }
        let (len, cut) = (self.text.len(), self.cut);
        let result = self.add(data).and_then(|()| self.attempt(py, Self::go_on));
        if let Err(error) = result {
            self.pending = Pending::Read;
            if error.is_instance_of::<PyMemoryError>(py) {
                // It is as if this piece did not come, so everybody can try again.
                self.text.truncate(len);
                self.cut = cut;
            }
            return Err(error);
        }
        self.pending = Pending::Show;
        self.check(py)
    }

    /// What the document says until now, or None if there is nothing yet.
    ///
    /// As long as the document is valid, this is the same object every time, and it grows.
    #[getter]
    fn value<'py>(&mut self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        if !matches!(self.pending, Pending::Nothing) {
            self.attempt(py, Self::show)?;
            self.pending = Pending::Nothing;
        }
        Ok(self.tree.root(py))
    }

    /// Says that nothing more will come, and returns the document.
    ///
    /// This is the same as what `loads` returns for the whole text, or the same error. After this,
    /// `value` stays as it is. If there is an error, nothing changes.
    fn close<'py>(&mut self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.check(py)?;
        if self.cut.is_some() && !self.repair {
            return Err(self.error(py, Problem::Json(self.no_character())));
        }
        self.attempt(py, Self::finish)?;
        if !self.is_complete() {
            // The end of a text can change what its start means.
            let root = read(py, self.text.as_bytes(), self.repair)?;
            self.tree = Tree { root: Some(root.unbind()), ..Tree::default() };
        }
        self.state = State::Closed;
        self.pending = Pending::Nothing;
        Ok(self.tree.root(py))
    }

    fn __traverse__(&self, visit: PyVisit<'_>) -> Result<(), PyTraverseError> {
        visit.call(&self.tree.root)?;
        self.tree.open.iter().try_for_each(|open| match open {
            Open::List(list) => visit.call(list),
            Open::Object(dict, _) => visit.call(dict),
        })
    }

    fn __clear__(&mut self) {
        self.tree = Tree::default();
    }
}

impl State {
    fn first(repair: bool) -> Self {
        if repair { State::Searching } else { State::Reading }
    }
}

impl Stream {
    fn check(&self, py: Python<'_>) -> PyResult<()> {
        match self.mistake {
            Some(mistake) => Err(self.error(py, Problem::Json(mistake))),
            None => Ok(()),
        }
    }

    #[cold]
    fn error(&self, py: Python<'_>, problem: Problem) -> PyErr {
        as_error(py, self.text.as_bytes(), problem)
    }

    /// What is wrong if something at the end of the text is not a character.
    fn no_character(&self) -> Error {
        Error { kind: ErrorKind::NotUtf8, position: self.text.len() }
    }

    /// Does something that makes objects, and this can always fail.
    #[inline(always)]
    fn attempt(
        &mut self,
        py: Python<'_>,
        work: fn(&mut Self, Python<'_>) -> PyResult<()>,
    ) -> PyResult<()> {
        let result = guarded(|| work(self, py));
        if result.is_err() {
            // Nobody knows how far this came, so everything has to be read again.
            self.state = State::first(self.repair);
            self.start_at(0);
            self.pending = Pending::Read;
        }
        result
    }

    fn start_at(&mut self, start: usize) {
        (self.start, self.live, self.tree) = (start, Live::new(start), Tree::default());
        self.resume_from = start;
    }

    /// Reads what is new, as long as it does not depend on what comes later.
    fn go_on(&mut self, py: Python<'_>) -> PyResult<()> {
        if self.repair {
            return self.go_on_repairing(py);
        }
        if matches!(self.state, State::Reading) {
            let result = self.live.read(&self.text, &mut Growing { py, tree: &mut self.tree });
            if let Some(mistake) = self.mistake_of(py, result)? {
                self.mistake.get_or_insert(mistake);
            }
        }
        Ok(())
    }

    fn go_on_repairing(&mut self, py: Python<'_>) -> PyResult<()> {
        if matches!(self.state, State::Searching) {
            // Words could also be the start of a sentence.
            let is_start = |c: char| matches!(c, '{' | '[' | '"' | '-' | '0'..='9');
            if !self.text.trim_ascii_start().starts_with(is_start) {
                return Ok(());
            }
            self.state = State::Reading;
        }
        if matches!(self.state, State::Reading) {
            let mut growing = Growing { py, tree: &mut self.tree };
            let result = self.live.read_repairing(&self.text, &mut growing);
            if self.mistake_of(py, result)?.is_some() || self.live.needs_repair(&self.text) {
                self.state = State::Broken;
            } else if let Some(end) = self.live.end().filter(|_| self.start > 0) {
                // Only a document with a prefix can have a closing fence. For bare values,
                // let the reader see any trailing text even if it comes in a later piece.
                self.state = if is_doubtful(&self.text[self.start..end]) {
                    State::Broken
                } else {
                    State::Complete(end)
                };
            }
        }
        if let State::Complete(end) = self.state {
            self.state = match self.is_quiet_after(end) {
                true => State::Complete(self.text.len()),
                false => State::Broken,
            };
        }
        Ok(())
    }

    /// A mistake in the text is nothing special, but everything else is.
    fn mistake_of(&self, py: Python<'_>, result: Result<(), Problem>) -> PyResult<Option<Error>> {
        match result {
            Ok(()) => Ok(None),
            Err(Problem::Json(error)) if error.kind != ErrorKind::NoMemory => Ok(Some(error)),
            Err(problem) => Err(self.error(py, problem)),
        }
    }

    /// Is there nothing new after the document but the end of a block of code?
    fn is_quiet_after(&self, end: usize) -> bool {
        let rest = &self.text[end..];
        rest.chars().all(|c| c == '`' || c.is_whitespace())
    }

    /// Look only at newly arrived openers. Space out attempts so that a document with
    /// many mistakes cannot make us replay all earlier members for each new member.
    fn resume(&mut self, py: Python<'_>) -> PyResult<()> {
        if self.resume_from >= self.text.len() {
            return Ok(());
        }
        let from = self.text.ceil_char_boundary(self.resume_from);
        let ends = self.text[from..].match_indices(['[', '{']).map(|(i, _)| from + i + 1);
        self.resume_from = self.text.len();
        let Some(end) = ends.rev().find(|&at| self.text[..at - 1].trim_ascii_end().ends_with(':'))
        else {
            return Ok(());
        };
        self.resume_from = self.text.len().saturating_mul(2);
        let mut tree = Tree::default();
        match Live::resume(&self.text[..end], &mut Growing { py, tree: &mut tree }) {
            Ok(Some(live)) => {
                self.live = live;
                self.tree = tree;
                self.state = State::Reading;
                self.go_on_repairing(py)?;
            }
            Ok(None) | Err(Problem::Json(_)) => {}
            Err(Problem::Python(error)) if error.is_instance_of::<PyValueError>(py) => {}
            Err(Problem::Python(error)) => return Err(error),
        }
        Ok(())
    }

    /// Makes the tree say the same as the text.
    fn show(&mut self, py: Python<'_>) -> PyResult<()> {
        if matches!(self.pending, Pending::Read) {
            self.go_on(py)?;
        }
        if matches!(self.state, State::Searching) {
            if self.is_thinking() {
                return Ok(());
            }
            if let Some(start) = start_of_document(&self.text) {
                self.start_at(start);
                self.state = State::Reading;
                self.go_on(py)?;
            }
        }
        if matches!(self.state, State::Broken) && self.live.end().is_none() {
            self.resume(py)?;
        }
        match self.state {
            State::Reading => match self.live.unfinished(&self.text) {
                Some(value) => Growing { py, tree: &mut self.tree }.put_part(value)?,
                None if self.tree.part.is_some() => {
                    // This looked like the start of a word, but now there is a mistake in it.
                    self.start_at(0);
                    self.go_on(py)?;
                }
                None => {}
            },
            State::Searching | State::Broken => {
                self.tree = Tree::default();
                let root = if matches!(self.state, State::Broken) {
                    read_broken(py, self.text.as_bytes())?
                } else {
                    read_if_any(py, self.text.as_bytes())?
                };
                self.tree.root = root.map(Bound::unbind);
            }
            State::Complete(_) | State::Closed => {}
        }
        Ok(())
    }

    /// Is there nothing but thoughts until now? There can be JSON in them, but this is not the
    /// answer.
    fn is_thinking(&mut self) -> bool {
        let Some(tag) = end_of_thoughts(&self.text) else { return false };
        // The start of the tag can be in the last piece.
        let from = self.text.floor_char_boundary(self.thoughts.saturating_sub(tag.len()));
        let end = self.text[from..].find(tag);
        self.thoughts = end.map_or(self.text.len(), |at| from + at + tag.len());
        end.is_none()
    }

    /// Reads what can only be read once it is clear that nothing more comes.
    fn finish(&mut self, py: Python<'_>) -> PyResult<()> {
        self.go_on(py)?;
        if matches!(self.state, State::Reading) {
            let result = self.live.finish(&self.text, &mut Growing { py, tree: &mut self.tree });
            self.mistake_of(py, result)?;
        }
        Ok(())
    }

    fn is_complete(&self) -> bool {
        match self.state {
            State::Closed => true,
            State::Reading => self.live.end().is_some(),
            // A prefix can contain another document that was overlooked while streaming.
            State::Complete(_) | State::Searching | State::Broken => false,
        }
    }

    // The text.

    fn add(&mut self, data: &Bound<'_, PyAny>) -> PyResult<()> {
        let py = data.py();
        if let Ok(bytes) = data.cast::<PyBytes>() {
            return self.add_bytes(py, bytes.as_bytes());
        }
        let Ok(text) = data.cast::<PyString>() else {
            return self.add_bytes(py, &bytes_of(data)?);
        };
        match text.to_str() {
            Ok("") => Ok(()),
            Ok(text) => {
                if self.cut.take().is_some() {
                    self.add_wrong(py)?;
                }
                self.add_text(text)
            }
            Err(error) if error.is_instance_of::<PyUnicodeEncodeError>(py) => {
                let mut half = match self.cut.take() {
                    Some(Cut::Half(half)) => Some(half),
                    Some(Cut::Bytes(..)) => {
                        self.add_wrong(py)?;
                        None
                    }
                    None => None,
                };
                let result = add_halves(text, &mut half, |c| match c {
                    Some(c) => self.add_text(c.encode_utf8(&mut [0; 4])),
                    None => self.add_wrong(py),
                });
                self.cut = half.map(Cut::Half);
                result
            }
            Err(error) => Err(error),
        }
    }

    fn add_bytes(&mut self, py: Python<'_>, new: &[u8]) -> PyResult<()> {
        if new.is_empty() {
            return Ok(());
        }
        let mut whole = Vec::new();
        let mut rest = new;
        match self.cut.take() {
            Some(Cut::Bytes(start, len)) => {
                whole.try_reserve_exact(len + new.len()).map_err(|_| no_memory())?;
                whole.extend_from_slice(&start[..len]);
                whole.extend_from_slice(new);
                rest = &whole;
            }
            Some(Cut::Half(_)) => self.add_wrong(py)?,
            None => {}
        }
        loop {
            let error = match str::from_utf8(rest) {
                Ok(text) => return self.add_text(text),
                Err(error) => error,
            };
            let (valid, others) = rest.split_at(error.valid_up_to());
            self.add_text(str::from_utf8(valid).unwrap_or_default())?;
            let Some(len) = error.error_len() else {
                let mut start = [0; 3];
                start[..others.len()].copy_from_slice(others);
                self.cut = Some(Cut::Bytes(start, others.len()));
                return Ok(());
            };
            self.add_wrong(py)?;
            rest = &others[len..];
        }
    }

    fn add_text(&mut self, text: &str) -> PyResult<()> {
        self.text.try_reserve(text.len()).map_err(|_| no_memory())?;
        self.text.push_str(text);
        Ok(())
    }

    /// Here is something that is not a character.
    #[cold]
    fn add_wrong(&mut self, py: Python<'_>) -> PyResult<()> {
        if self.repair {
            return self.add_text("\u{FFFD}");
        }
        self.mistake = Some(self.no_character());
        self.check(py)
    }
}

/// What was read until now.
#[derive(Default)]
struct Tree {
    root: Option<Py<PyAny>>,
    open: Vec<Open>,
    names: Names,
    /// The last value, if it is there already, but not complete.
    part: Option<Part>,
}

enum Part {
    Short,
    /// Only a long string needs a second reference for appending the next piece.
    Long(Py<PyAny>, usize),
}

/// Something that is not complete yet.
enum Open {
    List(Py<PyList>),
    /// With the name of the last member.
    Object(Py<PyDict>, Option<Py<PyString>>),
}

impl Tree {
    fn root<'py>(&self, py: Python<'py>) -> Bound<'py, PyAny> {
        match &self.root {
            Some(root) => root.bind(py).clone(),
            None => PyNone::get(py).to_owned().into_any(),
        }
    }
}

/// The last names, because most of them come again.
struct Names([Option<Py<PyString>>; 64]);

impl Default for Names {
    fn default() -> Self {
        Names([const { None }; 64])
    }
}

impl Names {
    /// Longer ones do not come again that often.
    const LONGEST: usize = 64;

    fn get(&mut self, py: Python<'_>, name: &str) -> Py<PyString> {
        if name.len() > Self::LONGEST {
            return PyString::new(py, name).unbind();
        }
        let mix = |mix: u32, byte| (mix ^ u32::from(byte)).wrapping_mul(0x0100_0193);
        let place = name.bytes().fold(0, mix) >> 26;
        let known = &mut self.0[place as usize];
        match known {
            Some(known) if known.bind(py).to_str().is_ok_and(|known| known == name) => {
                known.clone_ref(py)
            }
            _ => known.insert(PyString::new(py, name).unbind()).clone_ref(py),
        }
    }
}

/// Puts new values into the tree.
struct Growing<'a, 'py> {
    py: Python<'py>,
    tree: &'a mut Tree,
}

impl<'py> Growing<'_, 'py> {
    fn object_of(&self, value: Plain<'_>) -> PyResult<Bound<'py, PyAny>> {
        let py = self.py;
        Ok(match value {
            Plain::Null => PyNone::get(py).to_owned().into_any(),
            Plain::Bool(value) => PyBool::new(py, value).to_owned().into_any(),
            Plain::Whole(number) => PyInt::new(py, number).into_any(),
            Plain::Large(digits) => py.get_type::<PyInt>().call1((digits,))?,
            Plain::Float(number) => PyFloat::new(py, number).into_any(),
            Plain::String(text) => PyString::new(py, text).into_any(),
        })
    }

    /// Adds a value to what is open. If a part of it is there already, this takes its place.
    fn put(&mut self, value: Bound<'py, PyAny>) -> PyResult<()> {
        let has_part = self.tree.part.take().is_some();
        match self.tree.open.last() {
            None => self.tree.root = Some(value.unbind()),
            Some(Open::Object(dict, name)) => dict.bind(self.py).set_item(name, value)?,
            Some(Open::List(list)) => {
                let list = list.bind(self.py);
                // Others can change this list as well, so it could be empty.
                match list.len().checked_sub(1).filter(|_| has_part) {
                    Some(last) => list.set_item(last, value)?,
                    None => list.append(value)?,
                }
            }
        }
        Ok(())
    }

    /// The same for a value that is not complete.
    fn put_part(&mut self, value: Plain<'_>) -> PyResult<()> {
        let len = match value {
            Plain::String(text) if self.add_to_string(text)? => return Ok(()),
            Plain::String(text) => text.len(),
            _ => 0,
        };
        let value = match self.object_of(value) {
            // Python does not want to read numbers with thousands of digits.
            Err(error) if error.is_instance_of::<PyValueError>(self.py) => return Ok(()),
            value => value?,
        };
        let part = if len >= 2048 { Part::Long(value.clone().unbind(), len) } else { Part::Short };
        self.put(value)?;
        self.tree.part = Some(part);
        Ok(())
    }

    /// If most of a long string is there already, this only adds the rest. Otherwise, somebody
    /// who looks at a long text after each word would wait for a copy of all of it each time.
    fn add_to_string(&mut self, text: &str) -> PyResult<bool> {
        let py = self.py;
        let Some(Part::Long(last, len)) = self.tree.part.as_ref() else {
            return Ok(false);
        };
        let (container, place) = match self.tree.open.last() {
            Some(Open::Object(dict, Some(name))) => {
                (dict.bind(py).as_any(), name.bind(py).clone().into_any())
            }
            Some(Open::List(list)) => (list.bind(py).as_any(), PyInt::new(py, -1).into_any()),
            _ => return Ok(false),
        };
        // Others can put something else there at any time.
        if !container.get_item(&place).is_ok_and(|value| value.is(last)) {
            return Ok(false);
        }
        let more = PyString::new(py, &text[*len..]);
        // This has to go now, because nobody else may have this string.
        self.tree.part = None;
        let value = adder(py)?.call1((container, place, more))?.unbind();
        self.tree.part = Some(Part::Long(value, text.len()));
        Ok(true)
    }
}

/// Python can make a string longer without copying it. But it only does this for `+=`, and only
/// if there is nothing but one variable that has the string.
const ADD: &CStr = c"
def add(container, place, more):
    text = container[place]
    container[place] = None
    text += more
    container[place] = text
    return text
";

fn adder(py: Python<'_>) -> PyResult<&Bound<'_, PyAny>> {
    static ADDER: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
    let adder = ADDER.get_or_try_init(py, || {
        let names = PyDict::new(py);
        py.run(ADD, Some(&names), None)?;
        PyResult::Ok(names.as_any().get_item("add")?.unbind())
    })?;
    Ok(adder.bind(py))
}

impl Builder for Growing<'_, '_> {
    type Error = Problem;

    fn open(&mut self, is_object: bool) -> Result<(), Problem> {
        self.tree.open.try_reserve(1).map_err(|_| no_memory())?;
        let (value, open) = if is_object {
            let dict = PyDict::new(self.py);
            (dict.clone().into_any(), Open::Object(dict.unbind(), None))
        } else {
            let list = PyList::empty(self.py);
            (list.clone().into_any(), Open::List(list.unbind()))
        };
        self.put(value)?;
        self.tree.open.push(open);
        Ok(())
    }

    fn close(&mut self) {
        self.tree.open.pop();
    }

    fn name(&mut self, name: &str) -> Result<(), Problem> {
        let new = self.tree.names.get(self.py, name);
        if let Some(Open::Object(_, name)) = self.tree.open.last_mut() {
            *name = Some(new);
        }
        Ok(())
    }

    fn value(&mut self, value: Plain<'_>) -> Result<(), Problem> {
        Ok(self.put(self.object_of(value)?)?)
    }
}
