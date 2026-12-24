//! The members of a dict, one after the other, in the way of Python itself.

use pyo3::prelude::*;
use pyo3::types::PyDict;

/// Does Python make sure that only one thread runs at a time?
pub const HAS_LOCK: bool = cfg!(not(Py_GIL_DISABLED));

#[cfg(not(Py_GIL_DISABLED))]
type Members<'py> = pyo3::types::dict::BoundDictIterator<'py>;
#[cfg(Py_GIL_DISABLED)]
type Members<'py> = std::vec::IntoIter<(Bound<'py, PyAny>, Bound<'py, PyAny>)>;

/// The members of a dict.
#[cfg(not(Py_GIL_DISABLED))]
#[inline(always)]
pub fn members<'py>(dict: &Bound<'py, PyDict>) -> PyResult<Members<'py>> {
    Ok(dict.iter())
}

/// The members of a dict as they are right now. Other threads can change it at any time.
#[cfg(Py_GIL_DISABLED)]
pub fn members<'py>(dict: &Bound<'py, PyDict>) -> PyResult<Members<'py>> {
    use std::cell::RefCell;

    let no_memory = |_| pyo3::exceptions::PyMemoryError::new_err(());
    let members = RefCell::new(Vec::new());
    members.borrow_mut().try_reserve_exact(dict.len()).map_err(no_memory)?;
    dict.locked_for_each(|name, value| {
        let mut members = members.borrow_mut();
        members.try_reserve(1).map_err(no_memory)?;
        members.push((name, value));
        Ok(())
    })?;
    Ok(members.into_inner().into_iter())
}

/// Has somebody added or removed something since the members were taken from it? This does not
/// matter if they are those of an earlier moment anyway.
#[inline(always)]
pub fn has_changed(dict: &Bound<'_, PyDict>, count: usize) -> bool {
    HAS_LOCK && dict.len() != count
}
