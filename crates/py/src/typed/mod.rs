//! Reading documents right into the classes of the user.

mod errors;
mod inside;
mod losses;
mod maker;
mod plan;
mod times;

use boltjson::__open::{self, Document, Spaces, mistake, repair_broken};
use boltjson::ErrorKind;
use pyo3::exceptions::PyRecursionError;
use pyo3::prelude::*;
use pyo3::types::{PyNotImplemented, PyString};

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
    if let Some(value) = by_pydantic(text, source, kind, &mut plan, &mut failure)? {
        return Ok(value);
    }
    match mode == Mode::Careful && is(py, &failure, Problem::is_in_text) {
        true => read_again(text, kind, false),
        false => Err(as_error(py, text, plan.get(), failure)),
    }
}

/// Is this true for what went wrong?
fn is(py: Python<'_>, failure: &Failure, what: fn(&Problem, Python<'_>) -> bool) -> bool {
    failure.as_ref().is_some_and(|(problem, _)| what(problem, py))
}

/// If there are models that were made here, this is the same again, but now pydantic gets the text
/// of all of them.
fn by_pydantic<'py>(
    text: &[u8],
    source: Option<&Bound<'py, PyAny>>,
    kind: &Bound<'py, PyAny>,
    plan: &mut Bound<'py, Plan>,
    failure: &mut Failure,
) -> PyResult<Option<Bound<'py, PyAny>>> {
    let py = kind.py();
    // If there is only a doubt, then this would not know it better.
    let is_over = is(py, failure, Problem::is_final) || is(py, failure, Problem::is_doubt);
    if !plan.get().makes_models || is_over {
        return Ok(None);
    }
    *plan = Plan::of(kind, plan.get().mode, true)?;
    Ok(read_as(py, text, source, plan.get(), failure))
}

/// The same as `read`, but if the document does not fit as it is, this returns nothing.
#[cold]
fn read_carefully<'py>(
    text: &[u8],
    kind: &Bound<'py, PyAny>,
) -> PyResult<Option<Bound<'py, PyAny>>> {
    let (py, mut plan) = (kind.py(), Plan::of(kind, Mode::Careful, false)?);
    let mut failure = None;
    let mut value = read_as(py, text, None, plan.get(), &mut failure);
    if value.is_none() {
        value = by_pydantic(text, None, kind, &mut plan, &mut failure)?;
    }
    match value {
        None if !is(py, &failure, Problem::is_in_text) => {
            Err(as_error(py, text, plan.get(), failure))
        }
        value => Ok(value),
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
    read_with(py, &mut Typed::new(py, plan, text, source), text, plan, failure)
}

/// The same for `Mode::Loose`, which is not needed often. If this is not the first try, then the
/// text is not fine as it is.
#[cold]
fn read_loosely_as<'py>(
    py: Python<'py>,
    text: &[u8],
    plan: &Plan,
    is_first: bool,
    failure: &mut Failure,
) -> Option<Bound<'py, PyAny>> {
    let mut maker = Typed::new(py, plan, text, None);
    if !is_first {
        maker.is_not_fine();
    }
    read_with(py, &mut maker, text, plan, failure)
}

#[inline(always)]
fn read_with<'py>(
    py: Python<'py>,
    maker: &mut Typed<'py, '_>,
    text: &[u8],
    plan: &Plan,
    failure: &mut Failure,
) -> Option<Bound<'py, PyAny>> {
    let mut spaces = Spaces::new();
    let document = Document::new(text, &mut spaces);
    let value = with_memory(&OWN, &MEMORIES, Memory::default, |memory| {
        let value = __open::read(&document, maker, memory, plan.root);
        value.map_err(|problem| *failure = Some((problem, maker.place))).ok()
    });
    if value.is_none() {
        let error = PyRecursionError::new_err("too many calls of loads inside of each other");
        *failure = Some((error.into(), 0));
    }
    let value = value??;
    if maker.has_doubts() {
        *failure = Some((Problem::Worse(plan.root).into(), 0));
        return None;
    }
    // The document itself is always used, so there is a value.
    Some(value.unwrap_or_else(|| py.None().into_bound(py)))
}

/// Reads an object as if there is nothing around it, for `boltjson/_typed`. Returns
/// `NotImplemented` if it does not fit as it is.
#[pyfunction(name = "_read_alone")]
pub(crate) fn read_alone<'py>(
    text: &[u8],
    kind: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    let not_fine = || PyNotImplemented::get(kind.py()).to_owned().into_any();
    guarded(|| Ok(read_carefully(text, kind)?.unwrap_or_else(not_fine)))
}

/// Reads text that somebody has found inside of a string, for `boltjson/_typed`. It can be broken.
#[pyfunction(name = "_read_loosely")]
pub(crate) fn read_loosely<'py>(
    text: &str,
    kind: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    guarded(|| read_again(text.as_bytes(), kind, true))
}

/// Reads a document that does not fit. It can be broken, or its values can be written in another
/// way than they should be.
#[cold]
#[inline(never)]
fn read_again<'py>(
    text: &[u8],
    kind: &Bound<'py, PyAny>,
    is_within: bool,
) -> PyResult<Bound<'py, PyAny>> {
    let (py, mut failure) = (kind.py(), None);
    let is_json = mistake(text).is_none();
    let plan = || Plan::of(kind, Mode::Loose, true);
    if is_json {
        let plan = plan()?;
        if let Some(value) = read_loosely_as(py, text, plan.get(), is_within, &mut failure) {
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
                && !whole.trim().is_empty()
                && plan()?.get().is_for_one_value() =>
        {
            boltjson::to_string(whole.trim())
        }
        Err(error) => return Err(read::as_error(py, text, read::Problem::Json(error))),
    };
    // Most answers are fine now, and then this is much faster.
    let is_first = is_json || is_within;
    if !is_first && let Some(value) = read_carefully(new.as_bytes(), kind)? {
        return Ok(value);
    }
    let plan = plan()?;
    match read_loosely_as(py, new.as_bytes(), plan.get(), is_first, &mut failure) {
        Some(value) => Ok(value),
        None => Err(as_error(py, new.as_bytes(), plan.get(), failure)),
    }
}
