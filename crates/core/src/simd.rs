//! What kinds of processors there are.
//!
//! All code that depends on a type is there once for each kind, so every kind more
//! makes programs larger and slower to build. On x86 there are two: processors with
//! AVX2, which are most of them since 2013, and all the others.

use std::sync::OnceLock;

use fearless_simd::Level;

/// The vector instructions of one kind of processor.
pub trait Simd: fearless_simd::Simd {
    /// Better have less code than be as fast as possible. This is for processors that
    /// hardly anybody has.
    const SMALL: bool;
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
impl Simd for fearless_simd::x86::Avx2 {
    const SMALL: bool = false;
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
impl Simd for fearless_simd::x86::Sse2 {
    const SMALL: bool = true;
}

#[cfg(target_arch = "aarch64")]
impl Simd for fearless_simd::aarch64::Neon {
    const SMALL: bool = false;
}

#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
impl Simd for fearless_simd::wasm32::WasmSimd128 {
    const SMALL: bool = false;
}

#[cfg(not(any(
    target_arch = "x86",
    target_arch = "x86_64",
    target_arch = "aarch64",
    all(target_arch = "wasm32", target_feature = "simd128")
)))]
impl Simd for fearless_simd::Fallback {
    const SMALL: bool = true;
}

/// What this processor can do. Finding out takes a moment, so do it only once.
pub(crate) fn level() -> Level {
    static LEVEL: OnceLock<Level> = OnceLock::new();
    *LEVEL.get_or_init(Level::new)
}

/// Runs code that is made for the kind of processor that is there:
/// `with_simd!(level, simd => code(simd))`
macro_rules! with_simd {
    ($level:expr, $simd:ident => $code:expr) => {
        crate::simd::pick_simd!($level, $simd => fearless_simd::Simd::vectorize(
            $simd,
            #[inline(always)]
            || $code,
        ))
    };
}
pub(crate) use with_simd;

/// Finds out which kind of processor is there. The code itself is not made for that kind, so it
/// has to call `vectorize`.
macro_rules! pick_simd {
    ($level:expr, $simd:ident => $code:expr) => {{
        let level: fearless_simd::Level = $level;
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        let result = if let Some($simd) = level.as_avx2() {
            $code
        } else {
            let $simd = level.as_sse2().expect("all processors of this kind have it");
            $code
        };
        #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
        let result = {
            #[cfg(target_arch = "aarch64")]
            let $simd = level.as_neon().expect("all processors of this kind have it");
            #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
            let $simd = level.as_wasm_simd128().expect("this is only built for such");
            #[cfg(not(any(
                target_arch = "aarch64",
                all(target_arch = "wasm32", target_feature = "simd128")
            )))]
            let $simd = {
                let _ = level;
                fearless_simd::Fallback::new()
            };
            $code
        };
        result
    }};
}
pub(crate) use pick_simd;
