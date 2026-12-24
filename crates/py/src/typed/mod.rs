//! Reading documents right into the classes of the user.

mod maker;
mod plan;
mod times;

use boltjson::__open::{self, Document, Spaces};
use pyo3::exceptions::{PyRecursionError, PyUnicodeDecodeError};
use pyo3::prelude::*;
use pyo3::types::PyString;

use crate::errors::about_input;
use crate::memory::{Memories, Own, guarded, memories, with_memory};
use crate::read;
use crate::typed::maker::{Model, Problem, Typed};
use crate::typed::plan::{Plan, Want};

/// What is remembered from one document to the next, of whatever type they are.
type Memory = __open::Memory<Option<Py<PyString>>, Model, Py<PyAny>, Want>;

static MEMORIES: Memories<Memory> = memories();
thread_local! {
    static OWN: Own<Memory> = const { Own::new() };
}

/// Reads a document into this type.
pub(crate) fn read<'py>(
    text: &[u8],
    kind: &Bound<'py, PyAny>,
    _repair: bool,
) -> PyResult<Bound<'py, PyAny>> {
    let py = kind.py();
    let plan = Plan::of(kind)?;
    let plan = plan.get();
    let mut spaces = Spaces::new();
    let document = Document::new(text, &mut spaces);
    guarded(|| {
        let mut problem = None;
        let value = with_memory(&OWN, &MEMORIES, Memory::default, |memory| {
            let mut maker = Typed::new(py, plan);
            let value = __open::read(&document, &mut maker, memory, plan.root);
            value.map_err(|error| problem = Some((error, maker.place))).ok()
        });
        match value {
            None => Err(PyRecursionError::new_err("too many calls of loads inside of each other")),
            Some(Some(Some(value))) => Ok(value),
            Some(Some(None)) => Ok(py.None().into_bound(py)),
            Some(None) => Err(problem.map_or_else(
                || about_input("there is nothing"),
                |(problem, place)| as_error(py, text, problem, place),
            )),
        }
    })
}

#[cold]
fn as_error(py: Python<'_>, text: &[u8], problem: Problem, place: usize) -> PyErr {
    match problem {
        Problem::Json(error) => read::as_error(py, text, read::Problem::Json(error)),
        Problem::Python(error) if error.is_instance_of::<PyUnicodeDecodeError>(py) => {
            read::as_error(py, text, read::Problem::Python(error))
        }
        Problem::Python(error) | Problem::User(error) => error,
        Problem::Unfit(_) => about_input(&format!("wrong type at {place}")),
        Problem::Missing(name) => about_input(&format!("{name} is missing at {place}")),
        Problem::Length(_) => about_input(&format!("wrong length at {place}")),
    }
}
