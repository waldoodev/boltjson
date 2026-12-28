//! What can go wrong, and whose fault it is.

use boltjson::{Error, ErrorKind};
use pyo3::exceptions::{
    PyArithmeticError, PyException, PyMemoryError, PyTypeError, PyUnicodeDecodeError, PyValueError,
};
use pyo3::prelude::*;
use pyo3::types::PyString;

use crate::typed::plan::Want;

/// Why there is no value.
pub(crate) enum Problem {
    Json(Error),
    /// Something that comes from Python itself.
    Python(PyErr),
    /// The same, but it comes from a class or a function of the user.
    User(PyErr),
    /// This value is not what this node says.
    Unfit(Want),
    /// The object is fine for this class, but pydantic takes it for something else.
    Refused(Want),
    /// The same, but there is no time to find out what pydantic says.
    Unasked(Want),
    /// The object at this node has no such member.
    Missing(Py<PyString>),
    /// A list with a fixed length has less items than it should have, or more if there is no
    /// number.
    Length(Want, Option<usize>),
    /// The name of a member is not what the names of this dict should be.
    Key(Want, String),
    /// The object is for none of the classes at this node. If one of its members should tell which
    /// one it is, this is its name with the text of its value.
    NoneFits(Want, Option<(String, String)>),
    /// Everything is fine with this object, but it could be better for another class, or with some
    /// changes.
    Worse(Want),
    /// Now that everything in this object is known, another class is better. This is never an
    /// error, because the object is read again as that one, see `Typed::confirm`.
    Beaten(Want),
    /// The class that came first does not fit because of this. There are others, but trying them
    /// would take too long.
    NoTime(Box<Problem>),
}

impl From<Error> for Box<Problem> {
    #[cold]
    fn from(error: Error) -> Self {
        Box::new(Problem::Json(error))
    }
}

impl From<PyErr> for Box<Problem> {
    #[cold]
    fn from(error: PyErr) -> Self {
        Box::new(Problem::Python(error))
    }
}

/// Without the box, each value that is read would have to be passed on in memory, because the
/// errors are so large.
pub(super) type Result<T> = std::result::Result<T, Box<Problem>>;

#[cold]
pub(super) fn user(error: PyErr) -> Box<Problem> {
    Box::new(Problem::User(error))
}

#[cold]
pub(super) fn unfit<T>(want: Want) -> Result<T> {
    Err(Box::new(Problem::Unfit(want)))
}

impl Problem {
    /// Is it possible that this is no problem any more if the document is written in another way?
    #[cold]
    pub fn is_in_text(&self, py: Python<'_>) -> bool {
        match self {
            Problem::Json(error) => error.kind != ErrorKind::NoMemory,
            Problem::Python(error) => error.is_instance_of::<PyUnicodeDecodeError>(py),
            Problem::User(error) => is_about_value(py, error),
            _ => true,
        }
    }

    #[cold]
    pub fn is_doubt(&self, _: Python<'_>) -> bool {
        matches!(self, Problem::Worse(_))
    }

    /// Would it be the same with any other plan for this type? It is if this is no JSON, or if it
    /// is not about the document at all.
    #[cold]
    pub fn is_final(&self, py: Python<'_>) -> bool {
        match self {
            Problem::Json(_) => true,
            Problem::Python(error) | Problem::User(error) => {
                !error.is_instance_of::<PyException>(py)
                    || error.is_instance_of::<PyMemoryError>(py)
            }
            _ => false,
        }
    }
}

/// Is this what Python raises if a value is not right?
pub(crate) fn is_about_value(py: Python<'_>, error: &PyErr) -> bool {
    error.is_instance_of::<PyValueError>(py)
        || error.is_instance_of::<PyTypeError>(py)
        || error.is_instance_of::<PyArithmeticError>(py)
}
