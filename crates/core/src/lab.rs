//! Entry points for tests and benchmarks. Not part of the public interface.

pub use fearless_simd::Level;

use crate::error::Result;
use crate::read::FromJson;
use crate::read::open::{Document, Maker, Memory, Spaces};
use crate::write::{Buffer, ToJson};

/// Reads a document the way a processor of this level does it, with a memo that
/// the caller keeps.
pub fn read_with<'a, T: FromJson<'a>>(
    level: Level,
    text: &'a [u8],
    memo: &mut T::Memo,
) -> Result<T> {
    crate::read::read_with(level, text, None, memo)
}

/// The same for a document whose type nobody knows.
pub fn open_with<M: Maker>(
    level: Level,
    text: &[u8],
    maker: &mut M,
    memory: &mut Memory<M::Name, M::Model, M::Kept, M::Want>,
    want: M::Want,
) -> std::result::Result<M::Value, M::Error> {
    let mut spaces = Spaces::new();
    crate::read::open::read_with(level, &Document::new(text, &mut spaces), maker, memory, want)
}

/// Writes a value the way a processor of this level does it.
pub fn to_vec_with<T: ToJson + ?Sized>(level: Level, value: &T) -> Vec<u8> {
    crate::write::to_vec_with(level, value)
}

/// The same with a buffer.
pub fn write_with<'a, T: ToJson + ?Sized>(
    level: Level,
    value: &T,
    buffer: &'a mut Buffer,
) -> &'a [u8] {
    buffer.write_with(level, value)
}

/// Writes a value into memory that is there already, and returns how long it is.
pub fn write_into<T: ToJson + ?Sized>(value: &T, bytes: &mut [u8]) -> Option<usize> {
    crate::write::write_into(Level::new(), value, bytes, &mut Default::default())
}
