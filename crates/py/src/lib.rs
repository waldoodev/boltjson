//! Python face of the engine. No unsafe code in here either.
#![forbid(unsafe_code)]

mod errors;
mod memory;
mod options;
mod read;
mod stream;
mod typed;
mod write;

use pyo3::prelude::*;

#[pymodule]
mod boltjson {
    use pyo3::exceptions::PyTypeError;
    use pyo3::prelude::*;

    /// There is nothing in here. But if a process has several interpreters, PyO3 only lets the
    /// first one have a module like this, which is inside of another one. For all others, the
    /// import ends with an `ImportError`. And it does so before they get anything else from here:
    /// all that is remembered between the calls belongs to the first one.
    #[pymodule]
    mod only_one_interpreter {}

    #[pymodule_export]
    use super::errors::JSONDecodeError;
    #[pymodule_export]
    use super::read::{_look, loads, repair};
    #[pymodule_export]
    use super::stream::Stream;
    #[pymodule_export]
    use super::typed::{ValidationError, read_alone, read_loosely};
    #[cfg(feature = "lab")]
    #[pymodule_export]
    use super::write::written;
    #[pymodule_export]
    use super::write::{Fragment, dumps};

    /// Does writing read the objects of Python right from memory? It is off if the environment has
    /// BOLTJSON_SAFE=1, or if this is a Python that is not known.
    #[pyfunction]
    fn _is_direct(py: Python<'_>) -> bool {
        peek::Direct::new(py).is_some()
    }

    #[pymodule_init]
    fn init(module: &Bound<'_, PyModule>) -> PyResult<()> {
        module.add("JSONEncodeError", module.py().get_type::<PyTypeError>())?;
        module.add("__version__", env!("CARGO_PKG_VERSION"))?;
        crate::memory::prepare();
        crate::typed::finish_class(module.py())?;
        crate::options::add_to(module)
    }
}
