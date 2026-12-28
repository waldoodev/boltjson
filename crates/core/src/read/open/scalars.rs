//! Strings, numbers and words.

use std::ops::Range;

use fearless_simd::prelude::*;
use fearless_simd::u8x32;

use super::{Failure, Open};
use crate::error::{Error, ErrorKind};
use crate::read::FromJson;
use crate::read::escapes::{Resolved, resolve};
use crate::read::open::maker::Maker;
use crate::read::open::memory::{Luck, Memory, STRINGS, hash};
use crate::read::reader::Place;
use crate::read::scan;
use crate::read::scan::ScanError;
use crate::read::utf16::{pays, widen};
use crate::simd::{Simd, bits};

/// Makes a string of a part of `text`. It is `foreign` if there is something in it that is
/// not ASCII.
#[inline(always)]
pub(super) fn make<S: Simd, M: Maker>(
    simd: S,
    maker: &mut M,
    wide: &mut Vec<u8>,
    text: &[u8],
    part: Range<usize>,
    foreign: bool,
) -> Result<M::Value, M::Error> {
    let bytes = text.get(part.clone()).unwrap_or_default();
    if foreign
        && bytes.len() >= M::WIDE
        && pays(simd, bytes)
        && let Some(text) = widen(simd, text, (part.start, part.end), wide)
    {
        return maker.wide(text);
    }
    maker.string(bytes)
}

impl<S: Simd, M: Maker> Open<'_, '_, S, M> {
    /// A string that nobody uses. It only has to be UTF-8, and this is only in question if it is
    /// `foreign`.
    #[inline(always)]
    pub(super) fn unused_string(
        &mut self,
        start: usize,
        end: usize,
        foreign: bool,
    ) -> Option<M::Value> {
        if foreign {
            self.check_utf8(start, end)?;
        }
        Some(self.maker.nothing())
    }

    #[inline(never)]
    fn check_utf8(&mut self, start: usize, end: usize) -> Option<()> {
        let text = self.reader.bytes(start, end).unwrap_or_default();
        match simdutf8::basic::from_utf8(text) {
            Ok(_) => Some(()),
            Err(_) => self.error(ErrorKind::NotUtf8),
        }
    }

    /// Strings with up to 31 bytes. The same one may have been there a moment ago.
    #[inline(always)]
    pub(super) fn short_string(
        &mut self,
        behind: u8x32<S>,
        start: usize,
        len: usize,
        luck: &mut Luck,
        want: M::Want,
    ) -> Option<M::Value> {
        let text = self.reader.bytes(start, start + len).unwrap_or_default();
        let recent = &mut self.memory.strings[hash(text) as usize % STRINGS];
        let known = u8x32::load_array_ref(self.reader.simd(), &recent.text);
        // The quote is a part of the text here, so the length has to be the same as well.
        let same = bits(known.simd_eq(behind));
        if let Some(string) = &recent.string
            && same.trailing_ones() as usize > len
        {
            luck.found(true);
            let string = self.maker.again(string);
            return Some(ok!(self, self.maker.text(string, want)));
        }
        luck.found(false);
        let string = ok!(self, self.maker.string(text));
        recent.text = [0; 32];
        recent.text[..text.len()].copy_from_slice(text);
        recent.text[len % 32] = b'"';
        recent.string = Some(self.maker.keep(&string));
        Some(ok!(self, self.maker.text(string, want)))
    }

    #[inline(always)]
    pub(super) fn number(
        &mut self,
        place: Place,
        is_whole: bool,
        want: M::Want,
    ) -> Option<M::Value> {
        if self.maker.is_exact(want) {
            return self.exact_number(place, want);
        }
        if !is_whole {
            let number = fine!(self, f64::convert_json(&mut self.reader, place));
            return Some(ok!(self, self.maker.float(number, want)));
        }
        match i64::convert_json(&mut self.reader, place) {
            Ok(number) => Some(ok!(self, self.maker.whole(number, want))),
            Err(error) => self.large_number(place, error, want),
        }
    }

    /// A number whose digits all count.
    #[inline(never)]
    fn exact_number(&mut self, place: Place, want: M::Want) -> Option<M::Value> {
        self.reader.simd().vectorize(
            #[inline(always)]
            || self.exact_number_here(place, want),
        )
    }

    #[inline(always)]
    fn exact_number_here(&mut self, place: Place, want: M::Want) -> Option<M::Value> {
        // This only makes sure that it is one. It can be too large for a float.
        let float = f64::convert_json(&mut self.reader, place);
        if !matches!(float, Err(Error { kind: ErrorKind::OutOfRange, .. })) {
            fine!(self, float);
        }
        let digits = self.reader.scalar(place).and_then(|(_, text)| str::from_utf8(text).ok());
        Some(ok!(self, self.maker.digits(digits.unwrap_or_default(), want)))
    }

    /// Whole numbers that do not fit into 64 bits.
    #[cold]
    #[inline(never)]
    fn large_number(&mut self, place: Place, error: Error, want: M::Want) -> Option<M::Value> {
        let digits = self.reader.scalar(place).and_then(|(_, text)| str::from_utf8(text).ok());
        match digits {
            Some(digits) if error.kind == ErrorKind::OutOfRange => {
                Some(ok!(self, self.maker.large(digits, want)))
            }
            _ => self.fail(Failure::Json(error)),
        }
    }

    /// Numbers with more than 31 characters, and everything that is no value at all.
    #[cold]
    #[inline(never)]
    pub(super) fn long_number(&mut self, pos: usize, want: M::Want) -> Option<M::Value> {
        self.reader.simd().vectorize(
            #[inline(always)]
            || self.long_number_here(pos, want),
        )
    }

    #[inline(always)]
    fn long_number_here(&mut self, pos: usize, want: M::Want) -> Option<M::Value> {
        self.reader.go_to(pos);
        let place = fine!(self, self.reader.plain_value());
        let is_mark = |byte: &u8| matches!(byte, b'.' | b'e' | b'E');
        let is_whole = self.reader.scalar(place).is_some_and(|(_, text)| !text.iter().any(is_mark));
        self.number(place, is_whole, want)
    }

    /// Reads `null`, `true` or `false`. If there is something else right after it, this comes
    /// out when the next comma or bracket is not there.
    #[inline(always)]
    pub(super) fn word(&mut self, eight: u64, pos: usize, want: M::Want) -> Option<M::Value> {
        const NULL: u32 = u32::from_le_bytes(*b"null");
        const TRUE: u32 = u32::from_le_bytes(*b"true");
        const FALSE: u64 = u64::from_le_bytes(*b"false\0\0\0");
        // Comparing takes no time if it comes out as expected. Looking for the end would.
        if eight as u32 == NULL {
            self.reader.go_to(pos + 4);
            Some(ok!(self, self.maker.null(want)))
        } else if eight as u32 == TRUE {
            self.reader.go_to(pos + 4);
            Some(ok!(self, self.maker.boolean(true, want)))
        } else if eight << 24 == FALSE << 24 {
            self.reader.go_to(pos + 5);
            Some(ok!(self, self.maker.boolean(false, want)))
        } else {
            self.long_number(pos, want)
        }
    }

    /// Strings with more than 31 bytes.
    #[inline(never)]
    pub(super) fn long_string(&mut self, start: usize, want: M::Want) -> Option<M::Value> {
        self.reader.simd().vectorize(
            #[inline(always)]
            || self.long_string_here(start, want),
        )
    }

    #[inline(always)]
    fn long_string_here(&mut self, start: usize, want: M::Want) -> Option<M::Value> {
        let text = self.reader.text();
        match scan::plain_end(self.reader.simd(), text, start) {
            Ok(Some((end, foreign))) => {
                self.reader.go_to(end + 1);
                if !self.maker.uses(want) {
                    return self.unused_string(start, end, foreign);
                }
                let wide = &mut self.memory.wide;
                let string = ok!(
                    self,
                    make(self.reader.simd(), self.maker, wide, text, start..end, foreign)
                );
                Some(ok!(self, self.maker.text(string, want)))
            }
            Ok(None) => self.escaped_string(start, want),
            Err(error) => self.scan_error(error),
        }
    }

    /// Strings with escapes.
    #[inline(never)]
    pub(super) fn escaped_string(&mut self, start: usize, want: M::Want) -> Option<M::Value> {
        self.reader.simd().vectorize(
            #[inline(always)]
            || self.escaped_string_here(start, want),
        )
    }

    #[inline(always)]
    fn escaped_string_here(&mut self, start: usize, want: M::Want) -> Option<M::Value> {
        let Memory { scratch, wide, .. } = &mut *self.memory;
        match resolve(self.reader.simd(), self.reader.text(), start, scratch) {
            Ok(Resolved { end, len, foreign }) => {
                self.reader.go_to(end + 1);
                if !self.maker.uses(want) {
                    return self.unused_string(start, end, foreign);
                }
                let string =
                    ok!(self, make(self.reader.simd(), self.maker, wide, scratch, 0..len, foreign));
                Some(ok!(self, self.maker.text(string, want)))
            }
            Err(error) => self.scan_error(error),
        }
    }

    #[cold]
    #[inline(never)]
    pub(super) fn scan_error<T>(&mut self, error: ScanError) -> Option<T> {
        let error = self.reader.scan_error(error);
        self.fail(Failure::Json(error))
    }
}
