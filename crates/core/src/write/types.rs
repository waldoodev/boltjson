//! How the other types of the standard library are written.

use std::borrow::Cow;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::Arc;

use crate::simd::Simd;
use crate::write::strings::part;
use crate::write::wholes::{self, Whole};
use crate::write::{Gap, Out, ToJson, ToKey, floats, rows, write_apart, write_part};

impl ToJson for bool {
    const PLAIN: bool = true;

    #[inline(always)]
    fn write_json<S: Simd, O: Out>(
        &self,
        _: S,
        before: &Gap,
        out: &mut O,
        at: usize,
    ) -> Result<usize, O::Full> {
        static WORDS: [[u8; 8]; 2] = [*b"false\0\0\0", *b"true\0\0\0\0"];
        let mut at = before.put_start(out, at)?;
        let room = out.window(&mut at)?;
        let start = before.put_end(room);
        *part(room, start) = WORDS[*self as usize];
        Ok(at + start + 5 - *self as usize)
    }

    #[inline(always)]
    fn write_many<S: Simd, O: Out>(
        _: S,
        items: &[Self],
        out: &mut O,
        at: usize,
    ) -> Option<Result<usize, O::Full>> {
        Some(wholes::write_flags(items, out, at))
    }
}

macro_rules! whole {
    ($($signed:literal: $($type:ty)+;)+) => { $($(
        impl Whole for $type {
            const SIGNED: bool = $signed;

            #[inline(always)]
            fn size(self) -> (u64, bool) {
                // For the types without a sign, this is the number itself.
                if $signed {
                    ((self as i64).unsigned_abs(), (self as i64) < 0)
                } else {
                    (self as u64, false)
                }
            }

            #[inline(always)]
            fn place(self) -> u64 {
                const ZERO: u64 = wholes::ZERO as u64;
                if $signed {
                    (self as i64).wrapping_add(ZERO as i64) as u64
                } else {
                    (self as u64).saturating_add(ZERO)
                }
            }
        }

        impl ToJson for $type {
            const PLAIN: bool = true;

            #[inline(always)]
            fn write_json<S: Simd, O: Out>(
                &self,
                simd: S,
                before: &Gap,
                out: &mut O,
                at: usize,
            ) -> Result<usize, O::Full> {
                let mut at = before.put_start(out, at)?;
                let room = out.window(&mut at)?;
                let start = before.put_end(room);
                Ok(at + wholes::put(simd, *self, room, start))
            }

            #[inline(always)]
            fn write_many<S: Simd, O: Out>(
                simd: S,
                items: &[Self],
                out: &mut O,
                at: usize,
            ) -> Option<Result<usize, O::Full>> {
                Some(wholes::write_numbers(simd, items, out, at))
            }
        }
    )+)+ };
}

whole! {
    false: u8 u16 u32 u64 usize;
    true: i8 i16 i32 i64 isize;
}

/// Writes a text that has nothing to escape and up to 64 characters.
#[inline(always)]
pub(super) fn write_short<O: Out>(
    text: &[u8],
    before: &Gap,
    out: &mut O,
    at: usize,
) -> Result<usize, O::Full> {
    let mut at = before.put_start(out, at)?;
    let room = out.window(&mut at)?;
    let start = before.put_end(room);
    let room: &mut [u8; 64] = part(room, start);
    let len = text.len();
    // Parts of the same size that overlap. This way, it does not matter how long
    // the text is exactly.
    if let (Some(first), Some(last)) = (text.first_chunk::<8>(), text.last_chunk()) {
        if len <= 24 {
            let middle = (len - 8).min(8);
            *part(room, 0) = *first;
            *part::<8>(room, middle) = *text[middle..].first_chunk().expect("it is that long");
            *part::<8>(room, len - 8) = *last;
        } else {
            room[..len].copy_from_slice(text);
        }
    } else if let (Some(first), Some(last)) = (text.first_chunk(), text.last_chunk()) {
        *part::<4>(room, 0) = *first;
        *part::<4>(room, len - 4) = *last;
    } else if len > 0 {
        *part(room, 0) = [text[0], text[len / 2], text[len - 1]];
    }
    Ok(at + start + len)
}

macro_rules! floats {
    ($($type:ty, $write:ident;)+) => { $(
        /// There is no JSON for infinity or for what is not a number, so these
        /// become `null`.
        impl ToJson for $type {
            const PLAIN: bool = true;

            #[inline(always)]
            fn write_json<S: Simd, O: Out>(
                &self,
                simd: S,
                before: &Gap,
                out: &mut O,
                at: usize,
            ) -> Result<usize, O::Full> {
                $write(simd, *self, before, out, at)
            }

            #[inline(always)]
            fn write_many<S: Simd, O: Out>(
                simd: S,
                items: &[Self],
                out: &mut O,
                at: usize,
            ) -> Option<Result<usize, O::Full>> {
                rows::write_many(simd, items, &[], 0, out, at)
            }

            #[inline(always)]
            fn write_rows<const N: usize, S: Simd, O: Out>(
                simd: S,
                rows: &[[Self; N]],
                out: &mut O,
                at: usize,
            ) -> Option<Result<usize, O::Full>> {
                if N == 0 {
                    return None;
                }
                rows::write_many(simd, rows.as_flattened(), &[], N, out, at)
            }
        }
    )+ };
}

floats! {
    f32, write_any;
    f64, write_f64;
}

/// Writes any float.
#[inline(always)]
fn write_any<F: zmij::Float + Into<f64> + Copy, S: Simd, O: Out>(
    _: S,
    number: F,
    before: &Gap,
    out: &mut O,
    at: usize,
) -> Result<usize, O::Full> {
    if !number.into().is_finite() {
        return write_short(b"null", before, out, at);
    }
    let mut buffer = zmij::Buffer::new();
    write_short(buffer.format_finite(number).as_bytes(), before, out, at)
}

/// The same with a faster way for most of them.
#[inline(always)]
fn write_f64<S: Simd, O: Out>(
    _: S,
    number: f64,
    before: &Gap,
    out: &mut O,
    at: usize,
) -> Result<usize, O::Full> {
    let at = before.put(out, at)?;
    floats::write(number, out, at)
}

macro_rules! large {
    ($($type:ty)+) => { $(
        impl ToJson for $type {
            const PLAIN: bool = true;

            fn write_json<S: Simd, O: Out>(
                &self,
                _: S,
                before: &Gap,
                out: &mut O,
                at: usize,
            ) -> Result<usize, O::Full> {
                write_short(self.to_string().as_bytes(), before, out, at)
            }
        }
    )+ };
}

large!(u128 i128);

impl ToJson for char {
    const START: Gap = str::START;
    const END: Gap = str::END;
    const PLAIN: bool = true;

    #[inline(always)]
    fn write_json<S: Simd, O: Out>(
        &self,
        simd: S,
        before: &Gap,
        out: &mut O,
        at: usize,
    ) -> Result<usize, O::Full> {
        self.encode_utf8(&mut [0; 4]).write_json(simd, before, out, at)
    }
}

/// Stands for `null`.
impl ToJson for () {
    const PLAIN: bool = true;

    #[inline(always)]
    fn write_json<S: Simd, O: Out>(
        &self,
        _: S,
        before: &Gap,
        out: &mut O,
        at: usize,
    ) -> Result<usize, O::Full> {
        write_short(b"null", before, out, at)
    }
}

/// This one as well.
impl<T: ?Sized> ToJson for PhantomData<T> {
    const PLAIN: bool = true;

    #[inline(always)]
    fn write_json<S: Simd, O: Out>(
        &self,
        simd: S,
        before: &Gap,
        out: &mut O,
        at: usize,
    ) -> Result<usize, O::Full> {
        ().write_json(simd, before, out, at)
    }
}

impl<T: ToJson> ToJson for Option<T> {
    const START: Gap = T::START;
    const PLAIN: bool = T::PLAIN;
    const SIZE: usize = T::SIZE;

    #[inline(always)]
    fn write_json<S: Simd, O: Out>(
        &self,
        simd: S,
        before: &Gap,
        out: &mut O,
        at: usize,
    ) -> Result<usize, O::Full> {
        let Some(value) = self else {
            // `before` ends with the start of a value that is not there.
            let at = before.put_part(before.len() - const { T::START.len() }, out, at)?;
            return const { &Gap::new("null") }.put(out, at);
        };
        let at = write_part::<T, _, _, _>(simd, value, before, out, at)?;
        if const { T::END.len() == 0 } { Ok(at) } else { const { &T::END }.put(out, at) }
    }
}

/// Types that are written like what they stand for.
macro_rules! like {
    ($(($($params:tt)*) $type:ty as $inner:ty;)+) => { $(
        impl<$($params)*> ToJson for $type {
            const START: Gap = <$inner>::START;
            const END: Gap = <$inner>::END;
            const PLAIN: bool = <$inner>::PLAIN;
            const OBJECT: bool = <$inner>::OBJECT;
            const SIZE: usize = <$inner>::SIZE;

            #[inline(always)]
            fn write_json<S: Simd, O: Out>(
                &self,
                simd: S,
                before: &Gap,
                out: &mut O,
                at: usize,
            ) -> Result<usize, O::Full> {
                <$inner>::write_json(self, simd, before, out, at)
            }
        }
    )+ };
}
pub(super) use like;

like! {
    () String as str;
    (T: ToJson + ?Sized) &T as T;
    (T: ToJson + ?Sized) &mut T as T;
    (T: ToJson + ToOwned + ?Sized) Cow<'_, T> as T;
}

/// The same for types that can contain themselves. Their code cannot be part of
/// itself, so these are written in a function of their own.
macro_rules! pointers {
    ($($pointer:ident)+) => { $(
        impl<T: ToJson + ?Sized> ToJson for $pointer<T> {
            const START: Gap = T::START;
            const END: Gap = T::END;
            const PLAIN: bool = T::PLAIN;
            const OBJECT: bool = T::OBJECT;

            #[inline(always)]
            fn write_json<S: Simd, O: Out>(
                &self,
                simd: S,
                before: &Gap,
                out: &mut O,
                at: usize,
            ) -> Result<usize, O::Full> {
                if T::PLAIN {
                    return T::write_json(self, simd, before, out, at);
                }
                write_apart(simd, &**self, before, out, at)
            }
        }
    )+ };
}

pointers!(Box Rc Arc);

macro_rules! tuples {
    ($(($first:ident $(, $before:ident $name:ident $index:tt)*; $last:ident))+) => { $(
        impl<$first: ToJson $(, $name: ToJson)*> ToJson for ($first, $($name,)*) {
            const START: Gap = Gap::join(&[&Gap::new("["), &$first::START]);
            const END: Gap = Gap::join(&[&$last::END, &Gap::new("]")]);
            const SIZE: usize = $first::SIZE $(+ $name::SIZE)*;

            #[inline(always)]
            fn write_json<S: Simd, O: Out>(
                &self,
                simd: S,
                before: &Gap,
                out: &mut O,
                at: usize,
            ) -> Result<usize, O::Full> {
                let at = write_part::<Self, _, _, _>(simd, &self.0, before, out, at)?;
                $(
                    let between = const {
                        &Gap::join(&[&$before::END, &Gap::new(","), &$name::START])
                    };
                    let at = write_part::<Self, _, _, _>(simd, &self.$index, between, out, at)?;
                )*
                Ok(at)
            }
        }
    )+ };
}

tuples! {
    (A; A)
    (A, A B 1; B)
    (A, A B 1, B C 2; C)
    (A, A B 1, B C 2, C D 3; D)
    (A, A B 1, B C 2, C D 3, D E 4; E)
    (A, A B 1, B C 2, C D 3, D E 4, E F 5; F)
    (A, A B 1, B C 2, C D 3, D E 4, E F 5, F G 6; G)
    (A, A B 1, B C 2, C D 3, D E 4, E F 5, F G 6, G H 7; H)
    (A, A B 1, B C 2, C D 3, D E 4, E F 5, F G 6, G H 7, H I 8; I)
    (A, A B 1, B C 2, C D 3, D E 4, E F 5, F G 6, G H 7, H I 8, I J 9; J)
    (A, A B 1, B C 2, C D 3, D E 4, E F 5, F G 6, G H 7, H I 8, I J 9, J K 10; K)
    (A, A B 1, B C 2, C D 3, D E 4, E F 5, F G 6, G H 7, H I 8, I J 9, J K 10, K L 11; L)
}

/// Types whose text can be the name of a member as it is.
macro_rules! keys {
    ($($type:ty)+) => { $(
        impl ToKey for $type {
            #[inline(always)]
            fn write_key<S: Simd, O: Out>(
                &self,
                simd: S,
                before: &Gap,
                out: &mut O,
                at: usize,
            ) -> Result<usize, O::Full> {
                self.write_json(simd, before, out, at)
            }
        }
    )+ };
}

keys!(str String char bool u8 u16 u32 u64 usize i8 i16 i32 i64 isize u128 i128);

macro_rules! key_pointers {
    ($($type:ty)+) => { $(
        impl<T: ToKey + ?Sized> ToKey for $type {
            #[inline(always)]
            fn write_key<S: Simd, O: Out>(
                &self,
                simd: S,
                before: &Gap,
                out: &mut O,
                at: usize,
            ) -> Result<usize, O::Full> {
                T::write_key(self, simd, before, out, at)
            }
        }
    )+ };
}

key_pointers!(&T &mut T Box<T> Rc<T> Arc<T>);

impl<T: ToKey + ToOwned + ?Sized> ToKey for Cow<'_, T> {
    #[inline(always)]
    fn write_key<S: Simd, O: Out>(
        &self,
        simd: S,
        before: &Gap,
        out: &mut O,
        at: usize,
    ) -> Result<usize, O::Full> {
        T::write_key(self, simd, before, out, at)
    }
}
