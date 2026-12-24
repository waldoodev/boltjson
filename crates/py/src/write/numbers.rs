//! Lists of numbers, which are written many at a time.

use boltjson::__open::LARGEST_WHOLE;
use pyo3::prelude::*;
use pyo3::types::{PyFloat, PyInt, PyList, PyTuple};

use super::known::exactly;

/// How many numbers are collected before they are written together.
pub(super) const MANY: usize = 1024;

/// With less numbers than this, it is faster to write them one by one.
pub(super) const FEW: usize = 8;

/// The longest rows that are collected as well.
const LONGEST_ROW: usize = 32;

/// Numbers on their way to be text.
#[derive(Default)]
pub(super) struct Numbers {
    pub all: Vec<f64>,
    /// What to cut off from their texts: 2 characters for each whole number, because it has no
    /// point. If there are no whole numbers, this is empty.
    pub cuts: Vec<u8>,
}

impl Numbers {
    pub fn clear(&mut self) {
        self.all.clear();
        self.cuts.clear();
    }

    /// Adds a number. Returns `false` if this is none or if it is too large.
    #[inline(always)]
    fn add(&mut self, item: &Bound<'_, PyAny>) -> bool {
        if let Some(number) = exactly::<PyFloat>(item) {
            self.all.push(number.value());
            return true;
        }
        let Some(Ok(number)) = exactly::<PyInt>(item).map(|number| number.extract::<i64>()) else {
            return false;
        };
        if number.unsigned_abs() > LARGEST_WHOLE {
            return false;
        }
        // All that have been there since the last whole number are floats.
        self.cuts.resize(self.all.len(), 0);
        self.cuts.push(2);
        self.all.push(number as f64);
        true
    }

    /// Adds an item of a list: a number if `N` is 1, or else a list with `N` of them. If that
    /// is 0, there are `row` numbers in it. If it returns `false`, nothing was added.
    #[inline(always)]
    pub fn add_item<const N: usize>(&mut self, item: &Bound<'_, PyAny>, row: usize) -> bool {
        if N == 1 {
            return self.add(item);
        }
        let row = if N == 0 { row } else { N };
        let before = self.all.len();
        if let Some(list) = exactly::<PyList>(item) {
            if list.len() != row {
                return false;
            }
            list.iter().all(|item| self.add(&item));
        } else if let Some(tuple) = exactly::<PyTuple>(item) {
            if tuple.len() != row {
                return false;
            }
            tuple.iter_borrowed().all(|item| self.add(&item));
        }
        if self.all.len() == before + row {
            return true;
        }
        self.all.truncate(before);
        self.cuts.truncate(before);
        false
    }

    /// Makes room for `MANY` numbers. With that, `push` never needs any memory for them.
    #[cfg(Py_GIL_DISABLED)]
    pub fn prepare(&mut self) -> Option<()> {
        self.clear();
        self.all.try_reserve(MANY).ok()?;
        self.cuts.try_reserve(MANY).ok()
    }

    #[cfg(Py_GIL_DISABLED)]
    #[inline(always)]
    pub fn push(&mut self, number: f64, is_whole: bool) {
        if is_whole {
            self.cuts.resize(self.all.len(), 0);
            self.cuts.push(2);
        }
        self.all.push(number);
    }

    /// Call this before they are written.
    pub fn finish(&mut self) {
        if !self.cuts.is_empty() {
            self.cuts.resize(self.all.len(), 0);
        }
    }
}

/// How long the rows are if the items of a list are written many at a time, or 1 if there are
/// no rows. This one is the next item, and there are `left` more after it.
///
/// This is only faster if there are floats, but then there can be whole numbers as well.
#[inline(always)]
pub(super) fn row_of(item: &Bound<'_, PyAny>, left: usize) -> Option<usize> {
    if item.is_exact_instance_of::<PyFloat>() {
        return (left + 1 >= FEW).then_some(1);
    }
    let (row, is_worth_it) = if let Some(list) = exactly::<PyList>(item) {
        (list.len(), has_floats(list.len(), left, list.iter()))
    } else {
        let tuple = exactly::<PyTuple>(item)?;
        (tuple.len(), has_floats(tuple.len(), left, tuple.iter()))
    };
    is_worth_it.then_some(row)
}

/// If there are floats in a row, and enough of them in all rows together.
#[inline(always)]
fn has_floats<'py>(
    row: usize,
    left: usize,
    mut items: impl Iterator<Item = Bound<'py, PyAny>>,
) -> bool {
    (2..=LONGEST_ROW).contains(&row)
        && row * (left + 1) >= FEW
        && items.any(|item| item.is_exact_instance_of::<PyFloat>())
}
