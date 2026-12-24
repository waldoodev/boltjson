//! How lists, sets and maps are written.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use crate::simd::Simd;
use crate::write::types::like;
use crate::write::{Gap, Out, ToJson, ToKey, write_apart, write_part};

/// Writes the items of a list that has some. This is a function of its own because
/// otherwise the code for lists in lists in lists would all be in one place, and
/// there would be no end to it for types that contain themselves.
#[inline(never)]
fn write_items<'a, S: Simd, T: ToJson + 'a, O: Out>(
    simd: S,
    mut items: impl Iterator<Item = &'a T>,
    out: &mut O,
    mut at: usize,
) -> Result<usize, O::Full> {
    simd.vectorize(
        #[inline(always)]
        || {
            if let Some(first) = items.next() {
                // This is the only one with nothing before it. If it is large, it
                // is better not to have the code for that here twice.
                let before = const { &T::START };
                at = if T::PLAIN {
                    first.write_json(simd, before, out, at)?
                } else {
                    write_apart(simd, first, before, out, at)?
                };
            }
            for item in items {
                let between = const { &Gap::join(&[&T::END, &Gap::new(","), &T::START]) };
                at = write_part::<[T], _, _, _>(simd, item, between, out, at)?;
            }
            const { &T::END }.put(out, at)
        },
    )
}

/// The same for the members of a map.
#[inline(never)]
fn write_members<'a, S: Simd, K: ToKey + 'a, V: ToJson + 'a, O: Out>(
    simd: S,
    members: impl Iterator<Item = (&'a K, &'a V)>,
    out: &mut O,
    mut at: usize,
) -> Result<usize, O::Full> {
    simd.vectorize(
        #[inline(always)]
        || {
            let mut before = const { &Gap::new("\"") };
            for (name, value) in members {
                at = name.write_key(simd, before, out, at)?;
                let between = const { &Gap::join(&[&Gap::new("\":"), &V::START]) };
                at = write_part::<[V], _, _, _>(simd, value, between, out, at)?;
                before = const { &Gap::join(&[&V::END, &Gap::new(",\"")]) };
            }
            const { &V::END }.put(out, at)
        },
    )
}

/// All of these can tell if they are empty and go through what they contain.
macro_rules! lists {
    ($($open:literal $close:literal $write:ident $object:literal:
        $(($($params:tt)*) $type:ty;)+
    )+) => { $($(
        impl<$($params)*> ToJson for $type {
            const START: Gap = Gap::new($open);
            const END: Gap = Gap::new($close);
            const OBJECT: bool = $object;

            #[inline(always)]
            fn write_json<S: Simd, O: Out>(
                &self,
                simd: S,
                before: &Gap,
                out: &mut O,
                at: usize,
            ) -> Result<usize, O::Full> {
                let at = before.put(out, at)?;
                if self.is_empty() { Ok(at) } else { $write(simd, self.iter(), out, at) }
            }
        }
    )+)+ };
}

impl<T: ToJson> ToJson for [T] {
    const START: Gap = Gap::new("[");
    const END: Gap = Gap::new("]");

    #[inline(always)]
    fn write_json<S: Simd, O: Out>(
        &self,
        simd: S,
        before: &Gap,
        out: &mut O,
        at: usize,
    ) -> Result<usize, O::Full> {
        let at = before.put(out, at)?;
        if self.is_empty() {
            return Ok(at);
        }
        match T::write_many(simd, self, out, at) {
            Some(end) => end,
            None => write_items(simd, self.iter(), out, at),
        }
    }
}

impl<T: ToJson, const N: usize> ToJson for [T; N] {
    const START: Gap = <[T]>::START;
    const END: Gap = <[T]>::END;

    #[inline(always)]
    fn write_json<S: Simd, O: Out>(
        &self,
        simd: S,
        before: &Gap,
        out: &mut O,
        at: usize,
    ) -> Result<usize, O::Full> {
        self.as_slice().write_json(simd, before, out, at)
    }

    #[inline(always)]
    fn write_many<S: Simd, O: Out>(
        simd: S,
        items: &[Self],
        out: &mut O,
        at: usize,
    ) -> Option<Result<usize, O::Full>> {
        T::write_rows(simd, items, out, at)
    }
}

lists! {
    "[" "]" write_items false:
        (T: ToJson) VecDeque<T>;
        (T: ToJson) BTreeSet<T>;
        (T: ToJson, H) HashSet<T, H>;
    "{" "}" write_members true:
        (K: ToKey, V: ToJson) BTreeMap<K, V>;
        (K: ToKey, V: ToJson, H) HashMap<K, V, H>;
}

like! {
    (T: ToJson) Vec<T> as [T];
}
