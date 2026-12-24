//! How the other types of the standard library are read.

use std::borrow::Cow;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::Arc;

use crate::error::{ErrorKind, Result};
use crate::read::memo::Later;
use crate::read::reader::{Place, Reader};
use crate::read::rows::Luck;
use crate::read::{FromJson, FromKey, plain, read_part};
use crate::simd::Simd;

impl<'json> FromJson<'json> for String {
    plain!();

    #[inline(always)]
    fn convert_json<S: Simd>(reader: &mut Reader<'json, S>, place: Place) -> Result<Self> {
        match reader.simple_string(place) {
            Some(s) => Ok(s.to_owned()),
            None => reader.resolve(place, false).map(Cow::into_owned),
        }
    }
}

impl<'json: 'a, 'a> FromJson<'json> for Cow<'a, str> {
    plain!();

    #[inline(always)]
    fn convert_json<S: Simd>(reader: &mut Reader<'json, S>, place: Place) -> Result<Self> {
        match reader.simple_string(place) {
            Some(s) => Ok(Cow::Borrowed(s)),
            None => reader.resolve(place, true),
        }
    }
}

impl<'json: 'a, 'a> FromJson<'json> for &'a str {
    plain!();

    #[inline(always)]
    fn convert_json<S: Simd>(reader: &mut Reader<'json, S>, place: Place) -> Result<Self> {
        if let Some(s) = reader.simple_string(place) {
            return Ok(s);
        }
        match reader.resolve(place, true)? {
            Cow::Borrowed(s) => Ok(s),
            Cow::Owned(_) => Err(reader.wrong_value(ErrorKind::NeedsArena, place)),
        }
    }
}

macro_rules! from_text {
    ($($type:ty)+) => { $(
        impl<'json> FromJson<'json> for $type {
            plain!();

            #[inline(always)]
            fn convert_json<S: Simd>(reader: &mut Reader<'json, S>, place: Place) -> Result<Self> {
                Ok(<Cow<str>>::convert_json(reader, place)?.into())
            }
        }
    )+ };
}

from_text!(Box<str> Rc<str> Arc<str>);

impl<'json> FromJson<'json> for char {
    plain!();

    fn convert_json<S: Simd>(reader: &mut Reader<'json, S>, place: Place) -> Result<Self> {
        let text = <Cow<str>>::convert_json(reader, place)?;
        let mut characters = text.chars();
        match (characters.next(), characters.next()) {
            (Some(character), None) => Ok(character),
            _ => Err(reader.wrong_value(ErrorKind::WrongLength, place)),
        }
    }
}

impl<'json> FromJson<'json> for bool {
    plain!();

    #[inline(always)]
    fn convert_json<S: Simd>(reader: &mut Reader<'json, S>, place: Place) -> Result<Self> {
        match reader.scalar(place) {
            Some((_, b"false")) => Ok(false),
            Some((_, b"true")) => Ok(true),
            _ => Err(reader.wrong(place)),
        }
    }
}

/// Stands for `null`.
impl<'json> FromJson<'json> for () {
    plain!();

    #[inline(always)]
    fn convert_json<S: Simd>(reader: &mut Reader<'json, S>, place: Place) -> Result<Self> {
        match reader.scalar(place) {
            Some((_, b"null")) => Ok(()),
            _ => Err(reader.wrong(place)),
        }
    }
}

/// This one as well.
impl<'json, T: ?Sized> FromJson<'json> for PhantomData<T> {
    plain!();

    #[inline(always)]
    fn convert_json<S: Simd>(reader: &mut Reader<'json, S>, place: Place) -> Result<Self> {
        <()>::convert_json(reader, place).map(|()| PhantomData)
    }
}

/// `None` stands for `null`, and as a member of a struct also for one that is not
/// there.
impl<'json, T: FromJson<'json>> FromJson<'json> for Option<T> {
    type Memo = T::Memo;
    const PLAIN: bool = T::PLAIN;
    const SIZE: usize = T::SIZE;

    #[inline(always)]
    fn read_json<S: Simd>(reader: &mut Reader<'json, S>, memo: &mut T::Memo) -> Result<Self> {
        if reader.takes_null() { Ok(None) } else { T::read_json(reader, memo).map(Some) }
    }

    #[inline(always)]
    fn convert_json<S: Simd>(reader: &mut Reader<'json, S>, place: Place) -> Result<Self> {
        if place.is_nowhere() || matches!(reader.scalar(place), Some((_, b"null"))) {
            return Ok(None);
        }
        T::convert_json(reader, place).map(Some)
    }
}

/// Reads a value in a function of its own. See `read_items` in `lists.rs`.
#[inline(never)]
fn read_apart<'json, S: Simd, T: FromJson<'json>>(
    reader: &mut Reader<'json, S>,
    memo: &mut Later,
) -> Result<T> {
    reader.simd().vectorize(
        #[inline(always)]
        || {
            reader.deeper(
                #[inline(always)]
                |reader| {
                    memo.with(
                        #[inline(always)]
                        |memo| T::read_json(reader, memo),
                    )
                },
            )
        },
    )
}

macro_rules! pointers {
    ($($pointer:ident)+) => { $(
        impl<'json, T: FromJson<'json>> FromJson<'json> for $pointer<T> {
            type Memo = Later;
            const PLAIN: bool = T::PLAIN;

            #[inline(always)]
            fn read_json<S: Simd>(reader: &mut Reader<'json, S>, memo: &mut Later) -> Result<Self> {
                if T::PLAIN {
                    return memo.with(|memo| T::read_json(reader, memo)).map($pointer::new);
                }
                read_apart(reader, memo).map($pointer::new)
            }

            #[inline(always)]
            fn convert_json<S: Simd>(reader: &mut Reader<'json, S>, place: Place) -> Result<Self> {
                T::convert_json(reader, place).map($pointer::new)
            }
        }
    )+ };
}

pointers!(Box Rc Arc);

impl<'json, T: FromJson<'json>, const N: usize> FromJson<'json> for [T; N] {
    type Memo = T::Memo;
    const NUMBERS: Option<usize> = match T::NUMBERS {
        Some(0) if N > 0 => Some(N),
        _ => None,
    };

    #[inline(always)]
    fn read_json<S: Simd>(reader: &mut Reader<'json, S>, memo: &mut T::Memo) -> Result<Self> {
        reader.expect(b'[')?;
        let mut items = [const { None }; N];
        for (count, item) in items.iter_mut().enumerate() {
            reader.item(count)?;
            *item = Some(T::read_json(reader, memo)?);
        }
        reader.items_end()?;
        Ok(items.map(|item| item.expect("all of them have just been read")))
    }

    #[inline(always)]
    fn read_more<S: Simd>(reader: &mut Reader<'json, S>, items: &mut Vec<Self>, luck: &mut Luck) {
        T::read_rows(reader, items, luck);
    }
}

macro_rules! tuples {
    ($(($($name:ident $index:tt),+))+) => { $(
        impl<'json, $($name: FromJson<'json>),+> FromJson<'json> for ($($name,)+) {
            type Memo = ($($name::Memo,)+);
            const SIZE: usize = 0 $(+ $name::SIZE)+;

            #[inline(always)]
            fn read_json<S: Simd>(
                reader: &mut Reader<'json, S>,
                memo: &mut Self::Memo,
            ) -> Result<Self> {
                reader.expect(b'[')?;
                let items = ($({
                    reader.item($index)?;
                    read_part::<Self, _, _>(reader, &mut memo.$index)?
                },)+);
                reader.items_end()?;
                Ok(items)
            }
        }
    )+ };
}

tuples! {
    (A 0)
    (A 0, B 1)
    (A 0, B 1, C 2)
    (A 0, B 1, C 2, D 3)
    (A 0, B 1, C 2, D 3, E 4)
    (A 0, B 1, C 2, D 3, E 4, F 5)
    (A 0, B 1, C 2, D 3, E 4, F 5, G 6)
    (A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7)
    (A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8)
    (A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9)
    (A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9, K 10)
    (A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9, K 10, L 11)
}

/// Names of members that are what they look like.
macro_rules! text_keys {
    ($($type:ty)+) => { $(
        impl<'json> FromKey<'json> for $type {
            #[inline(always)]
            fn from_key<S: Simd>(reader: &mut Reader<'json, S>, name: Place) -> Result<Self> {
                <$type>::convert_json(reader, name)
            }
        }
    )+ };
}

text_keys!(String Box<str> Rc<str> Arc<str> char);

macro_rules! borrowed_keys {
    ($($type:ty)+) => { $(
        impl<'json: 'a, 'a> FromKey<'json> for $type {
            #[inline(always)]
            fn from_key<S: Simd>(reader: &mut Reader<'json, S>, name: Place) -> Result<Self> {
                <$type>::convert_json(reader, name)
            }
        }
    )+ };
}

borrowed_keys!(&'a str Cow<'a, str>);

/// Numbers and the like can only be names of members with quotes around them.
macro_rules! other_keys {
    ($($type:ty)+) => { $(
        impl<'json> FromKey<'json> for $type {
            #[inline(always)]
            fn from_key<S: Simd>(reader: &mut Reader<'json, S>, name: Place) -> Result<Self> {
                <$type>::convert_json(reader, name.unquoted())
            }
        }
    )+ };
}

other_keys!(bool u8 u16 u32 u64 usize i8 i16 i32 i64 isize u128 i128);
