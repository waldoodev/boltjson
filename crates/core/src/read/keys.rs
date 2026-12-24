//! The member names a struct wants, prepared at compile time.

use fearless_simd::prelude::*;
use fearless_simd::u8x32;

use crate::read::scan::filter_entry;
use crate::simd::Simd;

/// Names up to this long, with their closing quote, are compared in one step.
const HEAD: usize = 32;

/// One name, laid out to fill a cache line.
#[repr(align(64))]
pub struct Key {
    /// The name and its closing quote, or the first bytes of a longer name.
    head: [u8; HEAD],
    /// Lets the first characters of this name and all names after it through.
    filter: [u8; 16],
    name: &'static str,
}

/// The names of up to 64 members, ready for a quick comparison.
pub struct Keys<T: ?Sized = [Key]> {
    /// One bit for each name.
    pub(crate) all: u64,
    /// One bit for each member that is a string, a number or the like.
    pub(crate) plain: u64,
    /// Some name starts with a character that is not ASCII.
    pub(crate) wide: bool,
    keys: T,
}

impl<const N: usize> Keys<[Key; N]> {
    /// Takes the names, and for each whether its type is `FromJson::PLAIN`.
    pub const fn new(names: [&'static str; N], plain: [bool; N]) -> Self {
        assert!(N >= 1 && N <= 64, "structs can have 1 to 64 members");
        let mut keys = [const { Key { head: [0; HEAD], filter: [0; 16], name: "" } }; N];
        let (mut wide, mut bits) = (false, 0);
        let mut i = N;
        while i > 0 {
            i -= 1;
            let name = names[i].as_bytes();
            let mut k = 0;
            while k < HEAD && k <= name.len() {
                keys[i].head[k] = if k < name.len() { name[k] } else { b'"' };
                k += 1;
            }
            keys[i].name = names[i];
            bits |= (plain[i] as u64) << i;
            if i + 1 < N {
                keys[i].filter = keys[i + 1].filter;
            }
            let first = keys[i].head[0];
            if first < 0x80 {
                let (digit, bit) = filter_entry(first);
                keys[i].filter[digit] |= bit;
            } else {
                wide = true;
            }
        }
        Keys { all: u64::MAX >> (64 - N), plain: bits, wide, keys }
    }
}

impl Keys {
    pub(crate) fn len(&self) -> usize {
        self.keys.len()
    }

    /// The filter for all names that are not in `found`, and maybe a few more.
    #[inline(always)]
    pub(crate) fn filter(&self, found: u64) -> &[u8; 16] {
        // `found` lacks at least one name, or there would be nothing to look for.
        &self.keys[found.trailing_ones() as usize].filter
    }

    /// Tells which of the names not in `found` starts at `at`, right behind an
    /// opening quote, and where the text goes on after its closing quote.
    #[inline(always)]
    pub(crate) fn find<S: Simd>(
        &self,
        simd: S,
        text: &[u8],
        at: usize,
        found: u64,
    ) -> Option<(usize, usize)> {
        let Some(head) = text.get(at..).and_then(|t| t.first_chunk::<HEAD>()) else {
            return self.find_slowly(text, at, found);
        };
        let head = u8x32::load_array_ref(simd, head);
        let mut left = !found & self.all;
        while left != 0 {
            let i = left.trailing_zeros() as usize;
            left &= left - 1;
            let key = &self.keys[i];
            let same = head.simd_eq(u8x32::load_array_ref(simd, &key.head)).to_bitmask() as u32;
            let len = key.name.len();
            if len >= HEAD {
                if same == u32::MAX {
                    return self.find_slowly(text, at, found);
                }
            } else if same.trailing_ones() as usize > len {
                return Some((i, at + len + 1));
            }
        }
        // No match so far, but the key could be spelled with escapes.
        let quote = head.simd_eq(b'"').to_bitmask() as u32;
        let slash = head.simd_eq(b'\\').to_bitmask() as u32;
        if quote == 0 || slash & (quote ^ (quote - 1)) != 0 {
            return self.find_slowly(text, at, found);
        }
        None
    }

    /// The same for long names, names with escapes and the end of the text.
    #[cold]
    #[inline(never)]
    fn find_slowly(&self, text: &[u8], at: usize, found: u64) -> Option<(usize, usize)> {
        let rest = text.get(at..)?;
        let mut end = 0;
        while *rest.get(end)? != b'"' {
            end += if rest[end] == b'\\' { 2 } else { 1 };
        }
        let raw = std::str::from_utf8(&rest[..end]).ok()?;
        let name = crate::read::escapes::unescape(raw)?;
        let same = |i: &usize| found >> i & 1 == 0 && self.keys[*i].name == name;
        let i = (0..self.keys.len()).find(same)?;
        Some((i, at + end + 1))
    }
}
