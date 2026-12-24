//! What is there if this is another Python, or if the feature `direct` is off: nothing.
#![cfg_attr(Py_GIL_DISABLED, allow(clippy::too_many_arguments, reason = "it is the same there"))]

use std::num::NonZeroU32;

use boltjson::__open::Simd;
use pyo3::prelude::*;
use pyo3::types::{PyDateTime, PyDict, PyInt, PyString, PyType};

use crate::shapes::Shapes;
use crate::{Array, Characters, Line, Moment, Number, Row, Spot, Stop};
#[cfg(Py_GIL_DISABLED)]
use crate::{Found, Later, NoMemory, Once};

/// There can never be one of these, so the compiler leaves out everything that needs one.
#[derive(Clone, Copy)]
pub enum Direct {}

pub struct Slot(Direct);
pub struct Numbers(Direct);
pub struct Arrays(Direct);

/// All types that an `Element` can be.
pub trait Plain: Copy + Default {}

impl<T: Copy + Default> Plain for T {}

#[allow(unused_variables)]
impl Arrays {
    pub fn new(direct: &Direct, class: &Bound<'_, PyType>) -> PyResult<Option<Self>> {
        match *direct {}
    }

    pub fn look(&self, array: &Bound<'_, PyAny>) -> Option<Array> {
        match self.0 {}
    }

    pub fn copy<T: Plain>(&self, array: &Bound<'_, PyAny>, start: usize, to: &mut [T]) -> bool {
        match self.0 {}
    }
}

#[allow(unused_variables)]
impl Slot {
    pub fn of_zones(direct: &Direct, py: Python<'_>) -> PyResult<Option<Self>> {
        match *direct {}
    }

    pub fn of_whole<'py>(
        direct: &Direct,
        class: &Bound<'py, PyType>,
        name: &Bound<'py, PyString>,
        make: impl Fn(u128) -> PyResult<Bound<'py, PyAny>>,
    ) -> PyResult<Option<Self>> {
        match *direct {}
    }

    pub fn get<'py>(&self, object: &Bound<'py, PyAny>) -> Option<Bound<'py, PyAny>> {
        match self.0 {}
    }

    pub fn unsigned(&self, object: &Bound<'_, PyAny>) -> Option<u128> {
        match self.0 {}
    }
}

#[allow(unused_variables)]
impl Numbers {
    pub fn new(direct: &Direct, number: &Bound<'_, PyAny>) -> PyResult<Option<Self>> {
        match *direct {}
    }

    pub fn get(&self, number: &Bound<'_, PyAny>) -> Option<Number> {
        match self.0 {}
    }
}

#[allow(unused_variables)]
impl Direct {
    pub fn class_version(&self, object: &Bound<'_, PyAny>) -> Option<NonZeroU32> {
        match *self {}
    }

    pub fn as_moment<'a, 'py>(&self, value: &'a Bound<'py, PyAny>) -> Option<Moment<'a, 'py>> {
        match *self {}
    }

    pub fn zone_address(&self, time: &Bound<'_, PyDateTime>) -> usize {
        match *self {}
    }

    pub fn new(py: Python<'_>) -> Option<Self> {
        None
    }

    pub fn up_to(self, largest: u64) -> Self {
        match self {}
    }

    #[cfg(Py_GIL_DISABLED)]
    pub fn in_order(self, is_sorted: bool) -> Self {
        match self {}
    }

    pub fn characters<'a>(&self, text: &'a Bound<'_, PyString>) -> Option<Characters<'a>> {
        match *self {}
    }

    pub fn whole(&self, number: &Bound<'_, PyInt>) -> Option<i64> {
        match *self {}
    }

    pub fn kind(&self, dict: &Bound<'_, PyDict>) -> u8 {
        match *self {}
    }

    pub fn member<'py>(
        &self,
        dict: &Bound<'py, PyDict>,
        position: &mut usize,
    ) -> Option<(Bound<'py, PyAny>, Bound<'py, PyAny>)> {
        match *self {}
    }

    #[cfg(not(Py_GIL_DISABLED))]
    pub fn has_names(&self, dict: &Bound<'_, PyDict>, shapes: &Shapes, order: u16) -> bool {
        match *self {}
    }

    pub fn names(&self, dict: &Bound<'_, PyDict>, shapes: &mut Shapes, spot: &mut Spot) -> bool {
        match *self {}
    }

    #[cfg(not(Py_GIL_DISABLED))]
    pub fn ordered<'py, S: Simd, const PRETTY: bool>(
        &self,
        simd: S,
        dict: &Bound<'py, PyDict>,
        shapes: &mut Shapes,
        order: u16,
        room: &mut [u8],
        line: &mut Line,
    ) -> Stop<'py> {
        match *self {}
    }

    #[cfg(not(Py_GIL_DISABLED))]
    pub fn members<'py, S: Simd, const KIND: u8, const PRETTY: bool>(
        &self,
        simd: S,
        dict: &Bound<'py, PyDict>,
        shapes: &mut Shapes,
        room: &mut [u8],
        spot: &mut Spot,
    ) -> Stop<'py> {
        match *self {}
    }

    #[cfg(not(Py_GIL_DISABLED))]
    pub fn strangers<'py, S: Simd, const PRETTY: bool>(
        &self,
        simd: S,
        dict: &Bound<'py, PyDict>,
        is_class: bool,
        room: &mut [u8],
        line: &mut Line,
    ) -> Stop<'py> {
        match *self {}
    }

    #[cfg(Py_GIL_DISABLED)]
    pub fn dict_at_once<'py, S: Simd, const PRETTY: bool>(
        &self,
        simd: S,
        dict: &Bound<'py, PyDict>,
        is_class: bool,
        shapes: &mut Shapes,
        room: &mut [u8],
        spot: &mut Spot,
        later: &mut Later,
    ) -> Once {
        match *self {}
    }

    #[cfg(Py_GIL_DISABLED)]
    pub fn ordered_at_once<'py, S: Simd, const PRETTY: bool>(
        &self,
        simd: S,
        dict: &Bound<'py, PyDict>,
        shapes: &mut Shapes,
        place: u16,
        room: &mut [u8],
        line: &mut Line,
        later: &mut Later,
    ) -> Option<Once> {
        match *self {}
    }

    #[cfg(Py_GIL_DISABLED)]
    pub fn strange_dict_at_once<'py, S: Simd, const PRETTY: bool>(
        &self,
        simd: S,
        dict: &Bound<'py, PyDict>,
        is_class: bool,
        (shapes, shared): (&mut Shapes, u16),
        room: &mut [u8],
        line: &mut Line,
        later: &mut Later,
    ) -> Once {
        match *self {}
    }

    #[cfg(Py_GIL_DISABLED)]
    pub fn items_at_once<'py, S: Simd, const PRETTY: bool>(
        &self,
        simd: S,
        row: Row<'_, 'py>,
        look: usize,
        (shapes, place): (&mut Shapes, u16),
        room: &mut [u8],
        line: &mut Line,
        later: &mut Later,
    ) -> Result<Stop<'py>, NoMemory> {
        match *self {}
    }

    #[cfg(Py_GIL_DISABLED)]
    pub fn numbers<const N: usize>(
        &self,
        items: Row<'_, '_>,
        position: usize,
        row: usize,
        most: usize,
        (all, cuts): (&mut Vec<f64>, &mut Vec<u8>),
    ) -> Found {
        match *self {}
    }

    #[cfg(not(Py_GIL_DISABLED))]
    pub fn items<'py, S: Simd, const PRETTY: bool>(
        &self,
        simd: S,
        row: Row<'_, 'py>,
        look: usize,
        room: &mut [u8],
        line: &mut Line,
    ) -> Stop<'py> {
        match *self {}
    }
}
