//! Reading documents right into the classes of the user.

mod errors;
mod maker;
mod plan;
mod times;

use boltjson::__open::{self, Document, Spaces, mistake, repair_broken};
use boltjson::ErrorKind;
use pyo3::exceptions::PyRecursionError;
use pyo3::prelude::*;
use pyo3::types::PyString;

use crate::memory::{Memories, Own, guarded, memories, with_memory};
use crate::read::{self, as_text};
use crate::typed::errors::as_error;
pub(crate) use crate::typed::errors::{ValidationError, finish_class};
use crate::typed::maker::{Model, Problem, Typed};
use crate::typed::plan::{Mode, Plan, Want};

/// What is remembered from one document to the next, of whatever type they are.
type Memory = __open::Memory<Option<Py<PyString>>, Model, Py<PyAny>, Want>;

static MEMORIES: Memories<Memory> = memories();
thread_local! {
    static OWN: Own<Memory> = const { Own::new() };
}

/// Reads a document into this type.
///
/// A document that fits is always read in the same way. Only if there is something wrong with it,
/// `repair` gives it another chance. Without that, pydantic has the last word about its models. The
/// `source` is the object that this text comes from, if that has nothing else in it.
pub(crate) fn read<'py>(
    text: &[u8],
    source: Option<&Bound<'py, PyAny>>,
    kind: &Bound<'py, PyAny>,
    repair: bool,
) -> PyResult<Bound<'py, PyAny>> {
    guarded(|| {
        let mode = if repair { Mode::Careful } else { Mode::Strict };
        let (py, plan) = (kind.py(), Plan::of(kind, mode, false)?);
        let mut failure = None;
        match read_as(py, text, source, plan.get(), &mut failure) {
            Some(value) => Ok(value),
            None => go_on(text, source, kind, plan, failure),
        }
    })
}

/// Finds out what can still become of a document that does not fit, or what the error is.
#[cold]
#[inline(never)]
fn go_on<'py>(
    text: &[u8],
    source: Option<&Bound<'py, PyAny>>,
    kind: &Bound<'py, PyAny>,
    mut plan: Bound<'py, Plan>,
    mut failure: Failure,
) -> PyResult<Bound<'py, PyAny>> {
    let (py, mode) = (kind.py(), plan.get().mode);
    let is = |failure: &Failure, what: fn(&Problem, Python<'py>) -> bool| {
        failure.as_ref().is_some_and(|(problem, _)| what(problem, py))
    };
    if plan.get().makes_models && !is(&failure, Problem::is_final) {
        // The same again, but now pydantic gets the text of all its models.
        plan = Plan::of(kind, mode, true)?;
        if let Some(value) = read_as(py, text, source, plan.get(), &mut failure) {
            return Ok(value);
        }
    }
    match mode == Mode::Careful && is(&failure, Problem::is_in_text) {
        true => read_again(text, kind),
        false => Err(as_error(py, text, plan.get(), failure)),
    }
}

/// The place is where a list or an object starts, or where any other value ends.
pub(crate) type Failure = Option<(Box<Problem>, usize)>;

/// If this returns nothing, then `failure` says why.
#[inline(always)]
fn read_as<'py>(
    py: Python<'py>,
    text: &[u8],
    source: Option<&Bound<'py, PyAny>>,
    plan: &Plan,
    failure: &mut Failure,
) -> Option<Bound<'py, PyAny>> {
    let mut spaces = Spaces::new();
    let document = Document::new(text, &mut spaces);
    let value = with_memory(&OWN, &MEMORIES, Memory::default, |memory| {
        let mut maker = Typed::new(py, plan, text, source);
        let value = __open::read(&document, &mut maker, memory, plan.root);
        value.map_err(|problem| *failure = Some((problem, maker.place))).ok()
    });
    if value.is_none() {
        let error = PyRecursionError::new_err("too many calls of loads inside of each other");
        *failure = Some((error.into(), 0));
    }
    // The document itself is always used, so there is a value.
    value?.map(|value| value.unwrap_or_else(|| py.None().into_bound(py)))
}

/// The same for text that somebody has found inside of a string, for `boltjson/_typed`.
#[pyfunction(name = "_read_loosely")]
pub(crate) fn read_loosely<'py>(
    text: &str,
    kind: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    guarded(|| read_again(text.as_bytes(), kind))
}

/// Reads a document that does not fit. It can be broken, or its values can be written in another
/// way than they should be.
#[cold]
#[inline(never)]
fn read_again<'py>(text: &[u8], kind: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    let (py, plan) = (kind.py(), Plan::of(kind, Mode::Loose, true)?);
    let mut failure = None;
    if mistake(text).is_none() {
        if let Some(value) = read_as(py, text, None, plan.get(), &mut failure) {
            return Ok(value);
        }
        // Numbers can still be too large.
        let is_json = |problem: &Problem| matches!(problem, Problem::Json(_));
        if !failure.as_ref().is_some_and(|(problem, _)| is_json(problem)) {
            return Err(as_error(py, text, plan.get(), failure));
        }
    }
    let whole = as_text(text)?;
    let new = match repair_broken(&whole) {
        Ok(new) => new,
        // Somebody who is asked for one word may just say it.
        Err(error)
            if error.kind == ErrorKind::NoJson
                && plan.get().is_for_one_value()
                && !whole.trim().is_empty() =>
        {
            boltjson::to_string(whole.trim())
        }
        Err(error) => return Err(read::as_error(py, text, read::Problem::Json(error))),
    };
    match read_as(py, new.as_bytes(), None, plan.get(), &mut failure) {
        Some(value) => Ok(value),
        None => Err(as_error(py, new.as_bytes(), plan.get(), failure)),
    }
}
