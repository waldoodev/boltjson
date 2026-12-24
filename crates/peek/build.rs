//! Finds out if this is a Python whose objects are known.

use std::env;

use pyo3_build_config::{BuildFlag, PythonImplementation};

/// The minor versions whose layouts are written down in `src/objects.rs`. Before adding a new one
/// here, compare its headers: `cpython/unicodeobject.h`, `cpython/longintrepr.h` and
/// `internal/pycore_dict.h`. For the versions without the global lock, there is `cpython/lock.h` as
/// well.
const KNOWN: std::ops::RangeInclusive<u8> = 11..=15;
const KNOWN_WITHOUT_LOCK: std::ops::RangeInclusive<u8> = 14..=15;

fn main() {
    pyo3_build_config::use_pyo3_cfgs();
    println!("cargo::rustc-check-cfg=cfg(direct)");

    let python = pyo3_build_config::get();
    let version = python.version();
    let flags = &python.build_flags().0;
    let has_no_lock = python.is_free_threaded() || flags.contains(&BuildFlag::Py_GIL_DISABLED);
    let known = if has_no_lock { KNOWN_WITHOUT_LOCK } else { KNOWN };
    let is_usual = matches!(python.implementation(), PythonImplementation::CPython);
    let target = |what: &str| env::var(format!("CARGO_CFG_TARGET_{what}")).unwrap_or_default();
    let is_known = is_usual
        && version.major == 3
        && known.contains(&version.minor)
        && target("POINTER_WIDTH") == "64"
        && target("ENDIAN") == "little";
    if is_known && env::var_os("CARGO_FEATURE_DIRECT").is_some() {
        println!("cargo::rustc-cfg=direct");
    }
}
