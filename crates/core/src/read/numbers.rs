//! How numbers are read.

use crate::error::{ErrorKind, Result};
use crate::read::floats::{self, Float, Problem, eight};
use crate::read::reader::{Place, Reader};
use crate::read::rows::{self, Luck};
use crate::read::{FromJson, plain};
use crate::simd::Simd;

/// Reads a whole number that starts after `skip` characters.
#[inline(always)]
fn whole<S: Simd>(reader: &Reader<S>, place: Place, skip: usize) -> Result<u64> {
    let Some((start, digits)) = reader.scalar(place) else {
        return Err(reader.wrong(place));
    };
    let (start, digits) = (start + skip, digits.get(skip..).unwrap_or_default());
    // Any bits left in the top half of a byte: not a digit.
    let bad = |d: u64| (d.wrapping_add(0x7676_7676_7676_7676) | d) & 0x8080_8080_8080_8080;
    let word = |bytes: &[u8; 8]| u64::from_le_bytes(*bytes) ^ 0x3030_3030_3030_3030;
    let mut errors = 0;
    let (rest, eights) = digits.as_rchunks::<8>();
    if eights.len() > 2 || (eights.len() == 2 && rest.len() > 3) {
        return whole_slowly(reader, place, digits);
    }
    // The digits at the front that do not fill a word.
    let mut total = 0;
    if !rest.is_empty() {
        // There is always something before the value, except at the very start.
        let first = start.checked_sub(8 - rest.len());
        let Some(bytes) = first.and_then(|first| reader.ahead::<8>(first)) else {
            return whole_slowly(reader, place, digits);
        };
        let d = word(bytes) >> (64 - 8 * rest.len()) << (64 - 8 * rest.len());
        errors |= bad(d);
        total = eight(d);
    }
    for digits in eights {
        let d = word(digits);
        errors |= bad(d);
        // This can only be too much if these are no digits.
        total = total.wrapping_mul(100_000_000).wrapping_add(eight(d));
    }
    if errors != 0 || (digits.len() > 1 && digits[0] == b'0') || digits.is_empty() {
        return Err(reader.wrong(place));
    }
    Ok(total)
}

/// Digit by digit, for numbers with 20 digits and at the start of the text.
#[cold]
#[inline(never)]
fn whole_slowly<S: Simd>(reader: &Reader<S>, place: Place, digits: &[u8]) -> Result<u64> {
    if !is_whole(digits) {
        return Err(reader.wrong(place));
    }
    let add = |n: u64, d: &u8| n.checked_mul(10)?.checked_add((d - b'0') as u64);
    let number = digits.iter().try_fold(0, add);
    number.ok_or_else(|| reader.wrong_value(ErrorKind::OutOfRange, place))
}

fn is_whole(digits: &[u8]) -> bool {
    match digits {
        [] => false,
        [b'0', _, ..] => false,
        _ => digits.iter().all(u8::is_ascii_digit),
    }
}

/// The parts of `FromJson` for long lists. The numbers are read as `$wide`, and `$fits`
/// tells whether one of them fits into the real type.
macro_rules! in_lists {
    ($wide:ty, $fits:expr) => {
        const NUMBERS: Option<usize> = Some(0);

        #[inline(always)]
        fn read_more<S: Simd>(
            reader: &mut Reader<'json, S>,
            items: &mut Vec<Self>,
            luck: &mut Luck,
        ) {
            rows::read_more::<S, $wide, _, 0>(reader, items, luck, |items, numbers| {
                let fit = numbers.iter().fold(true, |fit, &n: &$wide| fit & $fits(n));
                if fit {
                    items.extend(numbers.iter().map(|&n| n as Self));
                }
                fit
            });
        }

        #[inline(always)]
        fn read_rows<S: Simd, const N: usize>(
            reader: &mut Reader<'json, S>,
            items: &mut Vec<[Self; N]>,
            luck: &mut Luck,
        ) {
            if N == 0 {
                return;
            }
            rows::read_more::<S, $wide, _, N>(reader, items, luck, |items, numbers| {
                let fit = numbers.iter().fold(true, |fit, &n: &$wide| fit & $fits(n));
                if fit {
                    let rows = numbers.chunks_exact(N);
                    items.extend(rows.map(|row| std::array::from_fn(|i| row[i] as Self)));
                }
                fit
            });
        }
    };
}

macro_rules! unsigned {
    ($($type:ty)+) => { $(
        impl<'json> FromJson<'json> for $type {
            plain!();

            #[inline(always)]
            fn convert_json<S: Simd>(reader: &mut Reader<'json, S>, place: Place) -> Result<Self> {
                let n = whole(reader, place, 0)?;
                n.try_into().map_err(|_| reader.wrong_value(ErrorKind::OutOfRange, place))
            }

            in_lists!(i64, |n| Self::try_from(n).is_ok());
        }
    )+ };
}

macro_rules! signed {
    ($($type:ty)+) => { $(
        impl<'json> FromJson<'json> for $type {
            plain!();

            #[inline(always)]
            fn convert_json<S: Simd>(reader: &mut Reader<'json, S>, place: Place) -> Result<Self> {
                let negative = matches!(reader.scalar(place), Some((_, [b'-', ..])));
                let n = whole(reader, place, negative as usize)?;
                // There is one more number below zero than above.
                let fits = n <= i64::MAX as u64 + negative as u64;
                // Without a branch, because nobody can guess the sign of a number.
                let turn = -(negative as i64);
                let n = (n as i64 ^ turn).wrapping_sub(turn);
                match n.try_into() {
                    Ok(n) if fits => Ok(n),
                    _ => Err(reader.wrong_value(ErrorKind::OutOfRange, place)),
                }
            }

            in_lists!(i64, |n| Self::try_from(n).is_ok());
        }
    )+ };
}

/// These are rare, so the standard library reads them.
macro_rules! large {
    ($($type:ty)+) => { $(
        impl<'json> FromJson<'json> for $type {
            plain!();

            fn convert_json<S: Simd>(reader: &mut Reader<'json, S>, place: Place) -> Result<Self> {
                let text = reader.scalar(place).map_or(&[][..], |(_, text)| text);
                let digits = text.strip_prefix(b"-").unwrap_or(text);
                if !is_whole(digits) || (<$type>::MIN == 0 && digits.len() < text.len()) {
                    return Err(reader.wrong(place));
                }
                let number = str::from_utf8(text).ok().and_then(|text| text.parse().ok());
                number.ok_or_else(|| reader.wrong_value(ErrorKind::OutOfRange, place))
            }
        }
    )+ };
}

unsigned!(u8 u16 u32 u64 usize);
signed!(i8 i16 i32 i64 isize);
large!(u128 i128);

#[inline(always)]
fn float<F: Float, S: Simd>(reader: &Reader<S>, place: Place) -> Result<F> {
    let Some((start, text)) = reader.scalar(place) else {
        return Err(reader.wrong(place));
    };
    let window = reader.bytes(0, start + text.len()).and_then(|text| text.last_chunk());
    floats::parse(reader.simd(), text, window).map_err(|problem| match problem {
        Problem::NotANumber => reader.wrong(place),
        Problem::TooLarge => reader.wrong_value(ErrorKind::OutOfRange, place),
    })
}

macro_rules! floats {
    ($($type:ty)+) => { $(
        impl<'json> FromJson<'json> for $type {
            plain!();

            #[inline(always)]
            fn convert_json<S: Simd>(reader: &mut Reader<'json, S>, place: Place) -> Result<Self> {
                float(reader, place)
            }

            in_lists!(Self, |_| true);
        }
    )+ };
}

floats!(f32 f64);
