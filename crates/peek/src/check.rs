//! Compares what is found in memory with what Python says about the same objects.
//!
//! This runs once in each process, before anything else here is used. Whatever a layout says about
//! sizes is looked at first. Only if that is right, addresses that depend on it are used.

use std::ptr;

use pyo3::ffi;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyInt, PyList, PyString, PyTuple, PyType};

use crate::objects::{Dict, Digits, KIND, List, Text, Tuple, Walk, Whole, address};
use crate::places::are_versions_known;
use crate::{Characters, kind};

/// Is everything where it should be?
///
/// All objects that are looked at in here are new ones, or they never change. So no other thread can
/// be using them, and nothing in here needs a `Lock`.
#[cold]
#[inline(never)]
pub(crate) fn is_all_known(py: Python<'_>) -> PyResult<bool> {
    #[cfg(Py_GIL_DISABLED)]
    if !crate::lock::are_known(py) {
        return Ok(false);
    }
    Ok(are_texts_known(py)?
        && are_numbers_known(py)?
        && are_small_numbers_known(py)
        && are_lists_known(py)?
        && are_dicts_known(py)?
        && are_versions_known(py)?)
}

fn are_texts_known(py: Python<'_>) -> PyResult<bool> {
    let long = "a text that does not fit into the registers of any processor. ".repeat(9);
    let texts =
        ["", "a", "boltjson", &long, "é", "déjà vu", "Zażółć gęślą jaźń", "日本語", "one 🦀"];
    for text in texts {
        let object = PyString::new(py, text);
        if !is_text_known(&object, text) {
            return Ok(false);
        }
        // Now Python has the text as UTF-8 as well.
        if object.to_str()? != text || !is_text_known(&object, text) {
            return Ok(false);
        }
        // Mostly there is no hash until somebody asks for it.
        // SAFETY: nothing changes as long as this is in use.
        let hash = || unsafe { Text::new(&object) }.hash();
        let before = hash();
        let right = object.hash()?;
        if before.is_some_and(|before| before != right) || hash() != Some(right) {
            return Ok(false);
        }
    }
    let class = py.get_type::<PyType>();
    let class = class.call1(("Text", (py.get_type::<PyString>(),), PyDict::new(py)))?;
    for text in texts {
        let object = class.call1((text,))?.cast_into::<PyString>()?;
        // The second time, Python has the text as UTF-8.
        for _ in 0..2 {
            // SAFETY: nothing changes as long as this is in use.
            let is_right = match unsafe { Text::new(&object) }.characters() {
                Some(Characters::Ascii(found) | Characters::Utf8(found)) => {
                    found == text.as_bytes()
                }
                Some(_) => false,
                None => true,
            };
            if !is_right || object.to_str()? != text {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn is_text_known(object: &Bound<'_, PyString>, expected: &str) -> bool {
    // SAFETY: nothing changes here until the end of this function.
    let text = unsafe { Text::new(object) };
    let numbers = || expected.chars().map(u32::from);
    // There are three bits for the bytes of a character, one that is always set here, and one for
    // ASCII. Anything can be before or after them.
    let right = match numbers().max().unwrap_or(0) {
        0..0x80 => 0b11001,
        0x80..0x100 => 0b01001,
        0x100..0x1_0000 => 0b01010,
        _ => 0b01100,
    };
    let (size, state) = text.size_and_state();
    if size != numbers().count() || state >> KIND & 0b11111 != right {
        return false;
    }
    match text.characters() {
        Some(Characters::Ascii(text) | Characters::Utf8(text)) => text == expected.as_bytes(),
        Some(Characters::One(text)) => text.iter().map(|&n| u32::from(n)).eq(numbers()),
        Some(Characters::Two(text)) => text.iter().map(|&n| u32::from(n)).eq(numbers()),
        Some(Characters::Four(text)) => text.iter().copied().eq(numbers()),
        None => false,
    }
}

fn are_numbers_known(py: Python<'_>) -> PyResult<bool> {
    let edges = (0..64).step_by(10).chain([62, 63]).map(|bits| 1_u64 << bits);
    let near_edges = edges.flat_map(|size| [size - 1, size, size + 1]);
    for size in near_edges.chain((0..20).map(|n| n * 100)).chain([u64::MAX]) {
        let positive = PyInt::new(py, size);
        let negative = positive.neg()?.cast_into::<PyInt>()?;
        for (object, is_negative) in [(positive, false), (negative, size > 0)] {
            // SAFETY: nothing changes as long as this is in use.
            let number = unsafe { Whole::new(&object) };
            let count = (u64::BITS - size.leading_zeros()).div_ceil(30) as usize;
            let expected = (size > 0).then_some((size, is_negative));
            if number.count_and_sign() != (count, is_negative) || number.size_and_sign() != expected
            {
                return Ok(false);
            }
        }
    }
    let larger = PyInt::new(py, u128::from(u64::MAX) + 1);
    // SAFETY: the same.
    let larger = unsafe { Whole::new(&larger) };
    Ok(larger.count_and_sign() == (3, false) && larger.size_and_sign().is_none())
}

fn are_lists_known(py: Python<'_>) -> PyResult<bool> {
    for count in [0, 1, 2, 100] {
        let list = PyList::new(py, 1000..1000 + count)?;
        let tuple = PyTuple::new(py, 1000..1000 + count)?;
        // SAFETY: nothing changes as long as this is in use.
        let (items, others) = unsafe { (List::new(&list).items(), Tuple::new(&tuple).items()) };
        let is_right = items.len() == list.len()
            && others.len() == tuple.len()
            && items.iter().zip(&list).all(|(&a, b)| address(a) == b.as_ptr() as usize)
            && others.iter().zip(&tuple).all(|(&a, b)| address(a) == b.as_ptr() as usize);
        if !is_right {
            return Ok(false);
        }
    }
    Ok(true)
}

fn are_dicts_known(py: Python<'_>) -> PyResult<bool> {
    let name = |i: i32| PyString::new(py, &format!("name {i}"));
    for count in [0, 1, 5, 6, 10, 11, 100, 300] {
        let dict = PyDict::new(py);
        for i in 0..count {
            dict.set_item(name(i), i)?;
        }
        if !is_dict_known(&dict, kind::STRINGS, count as usize) {
            return Ok(false);
        }
        for i in (0..count).filter(|i| i % 3 == 1) {
            dict.del_item(name(i))?;
        }
        if !is_dict_known(&dict, kind::STRINGS, count as usize) {
            return Ok(false);
        }
        // Any other name changes all of it. Then there are no deleted members any more.
        dict.set_item(0, 0)?;
        if !is_dict_known(&dict, kind::HASHED, dict.len()) {
            return Ok(false);
        }
        dict.del_item(0)?;
        if !is_dict_known(&dict, kind::HASHED, dict.len() + 1) {
            return Ok(false);
        }
    }
    // The attributes of objects are in dicts that share the table with the names. They can come
    // in any order.
    let class = py.get_type::<PyType>().call1(("Object", PyTuple::empty(py), PyDict::new(py)))?;
    for order in [&[0, 1, 2, 3, 4][..], &[3, 0, 4, 1, 2], &[2, 1]] {
        let object = class.call0()?;
        for &i in order {
            object.setattr(name(i), i)?;
        }
        let dict = object.getattr("__dict__")?.cast_into::<PyDict>()?;
        for dict in [&dict.copy()?, &dict] {
            // SAFETY: nothing changes as long as this is in use.
            let kind = unsafe { Dict::new(dict) }.kind();
            let count = if kind == kind::SHARED { 5 } else { order.len() };
            if !is_dict_known(dict, kind, count) {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// Has the dict a table like this, with so many entries, and are its members the right ones?
fn is_dict_known(object: &Bound<'_, PyDict>, kind: u8, count: usize) -> bool {
    // SAFETY: nothing changes here until the end of this function.
    let dict = unsafe { Dict::new(object) };
    // SAFETY: the same.
    let table = unsafe { &*dict.table() };
    let log2_size = u32::from(table.log2_size);
    let is_right = if count == 0 {
        // This one is the same for all dicts that have always been empty. It has eight bytes for the
        // index, but before 3.12 it does not say so.
        let is_right = |log2_bytes| log2_bytes == 3 || log2_bytes == 0 && !cfg!(Py_3_12);
        log2_size == 0 && is_right(table.log2_index_bytes) && table.free == 0
    } else {
        let log2_bytes = if log2_size < 8 { 0 } else { 1 };
        let most = (2 << log2_size) / 3;
        let all = table.free + table.count;
        (3..16).contains(&log2_size)
            && u32::from(table.log2_index_bytes) == log2_size + log2_bytes
            && table.free >= 0
            && (all == most || kind == kind::SHARED && all <= most.min(30))
    };
    if !is_right || table.kind != kind || table.count != count as isize {
        return false;
    }
    if dict.len() != object.len() || dict.len() > count {
        return false;
    }
    match (dict.members(), dict.hashed_members(), dict.shared_members()) {
        (Some(members), None, None) => are_members_known(object, members),
        (None, Some(members), None) => are_members_known(object, members),
        (None, None, Some(members)) => are_members_known(object, members),
        _ => false,
    }
}

fn are_members_known<'a, 'py>(
    dict: &'a Bound<'py, PyDict>,
    mut members: impl Walk<'a, 'py>,
) -> bool {
    let mut others = 0;
    loop {
        let found = members.next();
        if found.is_some_and(|entry| entry.value.is_none()) {
            members.go_on();
            continue;
        }
        let right = next(dict, &mut others);
        match (found, right) {
            (Some(entry), Some((name, value))) => {
                members.go_on();
                let is_right = address(entry.name) == name.as_ptr() as usize
                    && address(entry.value) == value.as_ptr() as usize
                    && members.position() == others;
                if !is_right {
                    return false;
                }
            }
            (None, None) => return true,
            _ => return false,
        }
    }
}

/// The next member as Python sees it. The position moves on to the one after it.
#[inline(always)]
pub(crate) fn next<'py>(
    dict: &Bound<'py, PyDict>,
    position: &mut usize,
) -> Option<(Bound<'py, PyAny>, Bound<'py, PyAny>)> {
    let (mut name, mut value) = (ptr::null_mut(), ptr::null_mut());
    let mut at = *position as ffi::Py_ssize_t;
    // SAFETY: this is what Python has for it. It works with any position, and if there is a
    // member, the dict has a reference to both of them.
    unsafe {
        if ffi::PyDict_Next(dict.as_ptr(), &mut at, &mut name, &mut value) == 0 {
            return None;
        }
        *position = at as usize;
        let py = dict.py();
        Some((Bound::from_borrowed_ptr(py, name), Bound::from_borrowed_ptr(py, value)))
    }
}

/// Python has made the first `SMALL` numbers before anything else, and it never makes them again.
/// They come right after each other in memory, each of them `APART` bytes from the next one.
fn are_small_numbers_known(py: Python<'_>) -> bool {
    let zero = zero(py);
    (0..SMALL).all(|n| {
        let object = PyInt::new(py, n);
        let is_right = object.as_ptr() as usize == zero + n * APART;
        // Python keeps these anyway. But this way it is sure that there can never be another
        // object at this address.
        let _ = object.into_ptr();
        is_right
    })
}

/// The address of the number 0.
pub(crate) fn zero(py: Python<'_>) -> usize {
    PyInt::new(py, 0).as_ptr() as usize
}

pub(crate) const APART: usize = size_of::<Digits>();
/// Since 3.15, there are some more. But only those with up to three digits are of use here.
pub(crate) const SMALL: usize = if cfg!(Py_3_15) { 1000 } else { 257 };
