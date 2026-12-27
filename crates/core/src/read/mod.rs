//! Reading JSON into Rust types.

pub(crate) mod arena;
pub(crate) mod arrays;
pub(crate) mod check;
pub(crate) mod eight;
mod escapes;
mod floats;
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
mod fours;
pub(crate) mod keys;
pub(crate) mod layout;
mod lists;
pub(crate) mod memo;
mod numbers;
pub(crate) mod open;
pub(crate) mod path;
mod powers;
pub(crate) mod reader;
mod rows;
pub(crate) mod scan;
pub(crate) mod skip;
mod types;
pub(crate) mod utf16;

use std::borrow::Cow;

use fearless_simd::Level;

use crate::error::Result;
use crate::read::arena::Arena;
use crate::read::check::explain;
use crate::read::reader::{Place, Reader};
use crate::read::rows::Luck;
use crate::simd::{Simd, level, pick_simd};

/// A type that can be read from JSON.
pub trait FromJson<'a>: Sized {
    /// What is worth remembering from one value of this type to the next.
    type Memo: Default + 'static;

    /// Strings, numbers and the like. When one of these is a member of a struct,
    /// the reader only notes its place, and `convert_json` does the rest later.
    const PLAIN: bool = false;

    /// How many plain values are in one of this type, about. If there are many, it
    /// is better to have the code for them in one place only.
    const SIZE: usize = 1;

    /// Reads the value that comes next.
    fn read_json<S: Simd>(reader: &mut Reader<'a, S>, memo: &mut Self::Memo) -> Result<Self>;

    /// Turns a value whose place is known into this type.
    fn convert_json<S: Simd>(reader: &mut Reader<'a, S>, place: Place) -> Result<Self> {
        Err(reader.wrong(place))
    }

    /// For types that are nothing but numbers: how many of them there are in a row, or 0
    /// for a number that is on its own.
    #[doc(hidden)]
    const NUMBERS: Option<usize> = None;

    /// Reads more items of a list if there is a faster way for this type. Stops at the
    /// start of an item, the first one that is not as usual.
    #[doc(hidden)]
    #[inline(always)]
    fn read_more<S: Simd>(_: &mut Reader<'a, S>, _: &mut Vec<Self>, _: &mut Luck) {}

    /// The same for lists of arrays.
    #[doc(hidden)]
    #[inline(always)]
    fn read_rows<S: Simd, const N: usize>(
        _: &mut Reader<'a, S>,
        _: &mut Vec<[Self; N]>,
        _: &mut Luck,
    ) {
    }
}

/// Types with more parts than this have functions of their own, and so do all their
/// parts. With so much code in one place, it would not even be faster.
pub(crate) const LARGE: usize = 24;

/// Reads a value that is a part of the type `C`.
#[inline(always)]
pub fn read_part<'a, C: FromJson<'a>, S: Simd, T: FromJson<'a>>(
    reader: &mut Reader<'a, S>,
    memo: &mut T::Memo,
) -> Result<T> {
    #[inline(never)]
    fn apart<'a, S: Simd, T: FromJson<'a>>(
        reader: &mut Reader<'a, S>,
        memo: &mut T::Memo,
    ) -> Result<T> {
        reader.simd().vectorize(
            #[inline(always)]
            || T::read_json(reader, memo),
        )
    }
    if const { S::SMALL || C::SIZE > LARGE || T::SIZE > LARGE } {
        return apart(reader, memo);
    }
    // The code that looks for the end of any value is long.
    if const { T::PLAIN && C::SIZE > 4 } {
        let place = reader.plain_value_apart()?;
        return T::convert_json(reader, place);
    }
    T::read_json(reader, memo)
}

/// The same for a value whose place is known.
#[inline(always)]
pub fn convert_part<'a, C: FromJson<'a>, S: Simd, T: FromJson<'a>>(
    reader: &mut Reader<'a, S>,
    place: Place,
) -> Result<T> {
    #[inline(never)]
    fn apart<'a, S: Simd, T: FromJson<'a>>(reader: &mut Reader<'a, S>, place: Place) -> Result<T> {
        reader.simd().vectorize(
            #[inline(always)]
            || T::convert_json(reader, place),
        )
    }
    if const { S::SMALL || C::SIZE > LARGE } {
        return apart(reader, place);
    }
    T::convert_json(reader, place)
}

/// The text of a string, or of the name of a member.
#[inline(always)]
pub fn text<'a, S: Simd>(reader: &mut Reader<'a, S>, place: Place) -> Result<Cow<'a, str>> {
    FromJson::convert_json(reader, place)
}

/// Calls `read`, which can fail.
#[inline(always)]
pub fn attempt<T>(read: impl FnOnce() -> Result<T>) -> Option<T> {
    read().ok()
}

/// A type that the names of members can be read as, for maps.
pub trait FromKey<'a>: Sized {
    fn from_key<S: Simd>(reader: &mut Reader<'a, S>, name: Place) -> Result<Self>;
}

/// The parts of `FromJson` that are the same for all plain types.
macro_rules! plain {
    () => {
        type Memo = ();
        const PLAIN: bool = true;

        #[inline(always)]
        fn read_json<S: Simd>(reader: &mut Reader<'json, S>, _: &mut ()) -> Result<Self> {
            let place = reader.plain_value()?;
            Self::convert_json(reader, place)
        }
    };
}
pub(crate) use plain;

/// Reads a value from JSON bytes, which must be UTF-8.
pub fn from_slice<'a, T: FromJson<'a>>(text: &'a [u8]) -> Result<T> {
    read_bytes(text, None)
}

/// Reads a value from JSON text.
pub fn from_str<'a, T: FromJson<'a>>(text: &'a str) -> Result<T> {
    read_document(text, None)
}

/// The same as [`from_slice`], with room for strings that have escapes in them.
///
/// With an arena, `&str` and `Cow<str>` members can hold any string without
/// asking the system for memory.
pub fn from_slice_in<'a, T: FromJson<'a>>(text: &'a [u8], arena: &'a Arena) -> Result<T> {
    read_bytes(text, Some(arena))
}

/// The same as [`from_str`], with room for strings that have escapes in them.
pub fn from_str_in<'a, T: FromJson<'a>>(text: &'a str, arena: &'a Arena) -> Result<T> {
    read_document(text, Some(arena))
}

fn read_document<'a, T: FromJson<'a>>(text: &'a str, arena: Option<&'a Arena>) -> Result<T> {
    // All of these functions make the result in the place where it will stay. A processor has to
    // wait if it copies something that was just written in smaller pieces.
    let mut memo = memo::take::<T, T::Memo>();
    let mut result = pick_simd!(level(), simd => {
        Reader::trusting(simd, text, arena).document(memo.memo())
    });
    memo.put_back();
    if let Err(error) = &mut result {
        *error = explain(text.as_bytes(), *error);
    }
    result
}

/// The same for bytes that still have to be checked.
fn read_bytes<'a, T: FromJson<'a>>(text: &'a [u8], arena: Option<&'a Arena>) -> Result<T> {
    let mut memo = memo::take::<T, T::Memo>();
    let result = read_with(level(), text, arena, memo.memo());
    memo.put_back();
    result
}

/// The same for a given kind of processor and with a memo that the caller has.
#[inline(always)]
pub(crate) fn read_with<'a, T: FromJson<'a>>(
    level: Level,
    text: &'a [u8],
    arena: Option<&'a Arena>,
    memo: &mut T::Memo,
) -> Result<T> {
    let mut result = pick_simd!(level, simd => Reader::new(simd, text, arena).document(memo));
    if let Err(error) = &mut result {
        *error = explain(text, *error);
    }
    result
}
