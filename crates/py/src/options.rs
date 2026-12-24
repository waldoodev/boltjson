//! The options for writing. They have the same names and numbers as those of orjson.

use pyo3::exceptions::PyTypeError;
use pyo3::prelude::*;
use pyo3::types::PyInt;

macro_rules! options {
    ($($(#[$doc:meta])* $name:ident $python:literal = $value:expr;)+) => {
        $( $(#[$doc])* pub(crate) const $name: u32 = $value; )+
        const ALL: u32 = $( $value )|+;

        /// Adds all of them to the module.
        pub(crate) fn add_to(module: &Bound<'_, PyModule>) -> PyResult<()> {
            $( module.add($python, $name)?; )+
            Ok(())
        }
    };
}

options! {
    /// One line for each value, and two spaces more for each level.
    INDENT_2 "OPT_INDENT_2" = 1;
    /// Times without an offset are UTC.
    NAIVE_UTC "OPT_NAIVE_UTC" = 1 << 1;
    /// Names can be numbers, dates and so on.
    NON_STR_KEYS "OPT_NON_STR_KEYS" = 1 << 2;
    OMIT_MICROSECONDS "OPT_OMIT_MICROSECONDS" = 1 << 3;
    SERIALIZE_NUMPY "OPT_SERIALIZE_NUMPY" = 1 << 4;
    SORT_KEYS "OPT_SORT_KEYS" = 1 << 5;
    /// No whole numbers that JavaScript would not read exactly.
    STRICT_INTEGER "OPT_STRICT_INTEGER" = 1 << 6;
    /// `Z` instead of `+00:00`.
    UTC_Z "OPT_UTC_Z" = 1 << 7;
    /// Classes made from `str`, `int`, `list` and `dict` go to `default`.
    PASSTHROUGH_SUBCLASS "OPT_PASSTHROUGH_SUBCLASS" = 1 << 8;
    /// Dates and times go to `default`.
    PASSTHROUGH_DATETIME "OPT_PASSTHROUGH_DATETIME" = 1 << 9;
    APPEND_NEWLINE "OPT_APPEND_NEWLINE" = 1 << 10;
    /// Dataclasses go to `default`.
    PASSTHROUGH_DATACLASS "OPT_PASSTHROUGH_DATACLASS" = 1 << 11;
    /// These have always been on for a long time, but there is code that still has them.
    SERIALIZE_DATACLASS "OPT_SERIALIZE_DATACLASS" = 0;
    SERIALIZE_UUID "OPT_SERIALIZE_UUID" = 0;
}

/// Reads the argument with the options.
#[inline(always)]
pub(crate) fn read(option: Option<&Bound<'_, PyAny>>) -> PyResult<u32> {
    let Some(option) = option else { return Ok(0) };
    let number = option.cast_exact::<PyInt>().ok().and_then(|option| option.extract().ok());
    number
        .filter(|number: &u32| number & !ALL == 0)
        .ok_or_else(|| PyTypeError::new_err("there is no such option"))
}
