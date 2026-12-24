//! What kinds of processors there are.
//!
//! All code that depends on a type is there once for each kind, so every kind more
//! makes programs larger and slower to build. On x86 there are two: processors with
//! AVX2, which are most of them since 2013, and all the others.

use std::sync::OnceLock;

use fearless_simd::prelude::*;
use fearless_simd::{Level, mask8x32, mask8x64};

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

#[cfg(target_arch = "aarch64")]
pub(crate) use fearless_simd::aarch64::Neon as Best;
/// Long lists of numbers have code of their own for the processors that most people have. On x86,
/// these are the ones with AVX2, and all of those from ARM with 64 bits.
#[cfg(target_arch = "x86_64")]
pub(crate) use fearless_simd::x86::Avx2 as Best;
/// There is none.
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
#[derive(Clone, Copy)]
pub(crate) enum Best {}

/// Is it one of these?
#[inline(always)]
pub(crate) fn best<S: Simd>(simd: S) -> Option<Best> {
    #[cfg(target_arch = "x86_64")]
    return simd.level().as_avx2();
    #[cfg(target_arch = "aarch64")]
    return simd.level().as_neon();
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    {
        let _ = simd;
        None
    }
}

/// One bit for each byte of a mask.
#[inline(always)]
pub(crate) fn bits<S: Simd>(mask: mask8x32<S>) -> u32 {
    #[cfg(target_arch = "aarch64")]
    if let Some(simd) = mask.token().level().as_neon() {
        return neon::bits(simd, mask.into());
    }
    mask.to_bitmask() as u32
}

/// The same for 64 bytes.
#[inline(always)]
pub(crate) fn bits64<S: Simd>(mask: mask8x64<S>) -> u64 {
    #[cfg(target_arch = "aarch64")]
    if let Some(simd) = mask.token().level().as_neon() {
        return neon::bits64(simd, mask.into());
    }
    mask.to_bitmask()
}

/// These processors have no instruction for it. Here, each byte keeps the one bit that belongs to
/// its place, and then they get added in pairs until all are together.
#[cfg(target_arch = "aarch64")]
mod neon {
    use core::arch::aarch64::*;

    fearless_simd::kernel!(
        #[inline(always)]
        fn places(token: Neon) -> uint8x16_t {
            let _ = token;
            vreinterpretq_u8_u64(vdupq_n_u64(0x8040_2010_0804_0201))
        }
    );

    fearless_simd::kernel!(
        #[inline(always)]
        pub(super) fn bits(token: Neon, mask: int8x16x2_t) -> u32 {
            let [a, b] = [mask.0, mask.1].map(
                #[inline(always)]
                |mask| vandq_u8(vreinterpretq_u8_s8(mask), places(token)),
            );
            let sum = vpaddq_u8(a, b);
            let sum = vpaddq_u8(sum, sum);
            vgetq_lane_u32::<0>(vreinterpretq_u32_u8(vpaddq_u8(sum, sum)))
        }
    );

    fearless_simd::kernel!(
        #[inline(always)]
        pub(super) fn bits64(token: Neon, mask: int8x16x4_t) -> u64 {
            let [a, b, c, d] = [mask.0, mask.1, mask.2, mask.3].map(
                #[inline(always)]
                |mask| vandq_u8(vreinterpretq_u8_s8(mask), places(token)),
            );
            let sum = vpaddq_u8(vpaddq_u8(a, b), vpaddq_u8(c, d));
            vgetq_lane_u64::<0>(vreinterpretq_u64_u8(vpaddq_u8(sum, sum)))
        }
    );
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
