//! Telling what is wrong with a document.

use boltjson::Error;
use pyo3::prelude::*;

mod python {
    pyo3::import_exception!(json, JSONDecodeError);
}

pyo3::create_exception!(
    boltjson,
    JSONDecodeError,
    python::JSONDecodeError,
    "This is not JSON. Has the same attributes as the error of the module `json`."
);

/// An error about the input as a whole.
#[cold]
pub(crate) fn about_input(message: &str) -> PyErr {
    JSONDecodeError::new_err((message.to_owned(), "", 0))
}

/// An error at some place in a document.
#[cold]
pub(crate) fn at_place(text: &[u8], error: Error) -> PyErr {
    let message = error.reason(text);
    // The error of Python counts in characters, so there has to be a text that has some.
    let Ok(document) = str::from_utf8(text) else {
        return about_input(message);
    };
    let place = text.len().min(error.position);
    let place = text[..place].iter().filter(|&&byte| byte as i8 >= -0x40).count();
    JSONDecodeError::new_err((message, document.to_owned(), place))
}
