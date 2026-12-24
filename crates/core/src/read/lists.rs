//! How lists, sets and maps are read.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::hash::{BuildHasher, Hash};
use std::rc::Rc;
use std::sync::Arc;

use crate::error::Result;
use crate::read::memo::Later;
use crate::read::reader::Reader;
use crate::read::rows::{self, Luck};
use crate::read::{FromJson, FromKey, read_part};
use crate::simd::Simd;

/// What is remembered from one list to the next.
#[derive(Default)]
pub struct ListMemo {
    item: Later,
    /// How many items the last one had.
    count: usize,
    /// The one before had just as many.
    is_steady: bool,
    /// Two to the power of this is less than the bytes that each one took.
    shift: u32,
}

impl ListMemo {
    /// Lists tend to be as long as the last one, if there is enough text left.
    #[inline(always)]
    fn expected(&self, bytes: usize) -> usize {
        self.count.min(bytes >> self.shift)
    }

    #[inline(always)]
    fn note(&mut self, count: usize, bytes: usize) {
        self.is_steady = count == self.count;
        self.count = count;
        self.shift = bytes.ilog2().saturating_sub(count.ilog2() + 1);
    }
}

/// Reads the items of a list that has some. It is a function of its own because
/// otherwise the code for lists in lists in lists would all be in one place, and
/// there would be no end to it for types that contain themselves.
#[inline(never)]
fn read_items<'json, S: Simd, T: FromJson<'json>>(
    reader: &mut Reader<'json, S>,
    memo: &mut ListMemo,
) -> Result<Vec<T>> {
    reader.simd().vectorize(
        #[inline(always)]
        || {
            let bytes = reader.left();
            let expected = match T::NUMBERS {
                // It is quick to count these, and much quicker than to move them later.
                Some(in_row) if !memo.is_steady => {
                    let text = reader.text().get(reader.position()..).unwrap_or_default();
                    rows::count(reader.simd(), text, in_row)
                }
                _ => memo.expected(bytes),
            };
            let mut items = Vec::with_capacity(expected);
            let mut luck = Luck::new(expected);
            reader.deeper(
                #[inline(always)]
                |reader| {
                    memo.item.with(
                        #[inline(always)]
                        |item: &mut T::Memo| loop {
                            T::read_more(reader, &mut items, &mut luck);
                            items.push(read_part::<Vec<T>, _, _>(reader, item)?);
                            reader.space();
                            if reader.takes(b']') {
                                return Ok(());
                            }
                            reader.expect(b',')?;
                            reader.space();
                        },
                    )
                },
            )?;
            memo.note(items.len(), bytes - reader.left());
            if items.len() < items.capacity() / 2 {
                items.shrink_to_fit();
            }
            Ok(items)
        },
    )
}

/// Reads the members of an object that has some, and calls `add` for each.
#[inline(never)]
fn read_members<'json, S: Simd, K: FromKey<'json>, V: FromJson<'json>>(
    reader: &mut Reader<'json, S>,
    memo: &mut ListMemo,
    mut add: impl FnMut(K, V),
) -> Result<()> {
    reader.simd().vectorize(
        #[inline(always)]
        || {
            let (bytes, mut count) = (reader.left(), 0);
            reader.deeper(
                #[inline(always)]
                |reader| {
                    memo.item.with(
                        #[inline(always)]
                        |item: &mut V::Memo| loop {
                            let name = reader.member()?;
                            let value = read_part::<Vec<V>, _, _>(reader, item)?;
                            add(K::from_key(reader, name)?, value);
                            count += 1;
                            reader.space();
                            if reader.takes(b'}') {
                                return Ok(());
                            }
                            reader.expect(b',')?;
                            reader.space();
                        },
                    )
                },
            )?;
            memo.note(count, bytes - reader.left());
            Ok(())
        },
    )
}

/// Steps over the bracket that opens a list or an object, and returns whether it
/// ends right away.
#[inline(always)]
fn starts_empty<S: Simd>(reader: &mut Reader<S>, open: u8, close: u8) -> Result<bool> {
    reader.expect(open)?;
    reader.space();
    Ok(reader.takes(close))
}

impl<'json, T: FromJson<'json>> FromJson<'json> for Vec<T> {
    type Memo = ListMemo;

    #[inline(always)]
    fn read_json<S: Simd>(reader: &mut Reader<'json, S>, memo: &mut ListMemo) -> Result<Self> {
        if starts_empty(reader, b'[', b']')? {
            return Ok(Vec::new());
        }
        read_items(reader, memo)
    }
}

/// Types that can be made from a `Vec` of their items.
macro_rules! from_vec {
    ($(($($params:tt)*) $type:ty;)+) => { $(
        impl<'json, T: FromJson<'json>, $($params)*> FromJson<'json> for $type {
            type Memo = ListMemo;

            #[inline(always)]
            fn read_json<S: Simd>(
                reader: &mut Reader<'json, S>,
                memo: &mut ListMemo,
            ) -> Result<Self> {
                Ok(Vec::read_json(reader, memo)?.into())
            }
        }
    )+ };
}

from_vec! {
    () VecDeque<T>;
    () Box<[T]>;
    () Rc<[T]>;
    () Arc<[T]>;
}

impl<'json, T: FromJson<'json> + Ord> FromJson<'json> for BTreeSet<T> {
    type Memo = ListMemo;

    #[inline(always)]
    fn read_json<S: Simd>(reader: &mut Reader<'json, S>, memo: &mut ListMemo) -> Result<Self> {
        Ok(Vec::read_json(reader, memo)?.into_iter().collect())
    }
}

impl<'json, T, H> FromJson<'json> for HashSet<T, H>
where
    T: FromJson<'json> + Eq + Hash,
    H: BuildHasher + Default,
{
    type Memo = ListMemo;

    #[inline(always)]
    fn read_json<S: Simd>(reader: &mut Reader<'json, S>, memo: &mut ListMemo) -> Result<Self> {
        Ok(Vec::read_json(reader, memo)?.into_iter().collect())
    }
}

impl<'json, K, V, H> FromJson<'json> for HashMap<K, V, H>
where
    K: FromKey<'json> + Eq + Hash,
    V: FromJson<'json>,
    H: BuildHasher + Default,
{
    type Memo = ListMemo;

    #[inline(always)]
    fn read_json<S: Simd>(reader: &mut Reader<'json, S>, memo: &mut ListMemo) -> Result<Self> {
        if starts_empty(reader, b'{', b'}')? {
            return Ok(HashMap::default());
        }
        let expected = memo.expected(reader.left());
        let mut map = HashMap::with_capacity_and_hasher(expected, H::default());
        read_members(reader, memo, |name, value| {
            map.insert(name, value);
        })?;
        Ok(map)
    }
}

impl<'json, K: FromKey<'json> + Ord, V: FromJson<'json>> FromJson<'json> for BTreeMap<K, V> {
    type Memo = ListMemo;

    #[inline(always)]
    fn read_json<S: Simd>(reader: &mut Reader<'json, S>, memo: &mut ListMemo) -> Result<Self> {
        let mut map = BTreeMap::new();
        if !starts_empty(reader, b'{', b'}')? {
            read_members(reader, memo, |name, value| {
                map.insert(name, value);
            })?;
        }
        Ok(map)
    }
}
