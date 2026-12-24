//! Dates, times and ids as text, each of them in quotes.
//!
//! They are put together in registers, up to eight characters at a time, and not one after the
//! other in memory.

use pyo3::exceptions::PyTypeError;
use pyo3::prelude::*;
use pyo3::types::{PyDate, PyDateAccess, PyDateTime, PyTime, PyTimeAccess, PyTzInfoAccess};

use crate::options::{NAIVE_UTC, OMIT_MICROSECONDS, UTC_Z};

/// Room for one of these texts. The longest are ids with 38 characters.
pub(super) type Room = [u8; 64];

/// Turns four numbers below 100 into eight digits. There are 16 bits for each number, and the first
/// one is in the lowest bits.
#[inline(always)]
const fn digits(numbers: u64) -> u64 {
    // For numbers as small as these, this is the same as a division by ten.
    let tens = (numbers * 103) >> 10 & 0x000F_000F_000F_000F;
    // This is `(number - 10 * tens) * 256 + tens` for each of them.
    (numbers << 8) - tens * (10 * 256 - 1) + 0x3030_3030_3030_3030
}

/// Four small numbers in the way that `digits` wants them.
#[inline(always)]
const fn four([a, b, c, d]: [u32; 4]) -> u64 {
    a as u64 | (b as u64) << 16 | (c as u64) << 32 | (d as u64) << 48
}

/// So many characters of a text, from this one on.
#[inline(always)]
const fn cut<const FROM: u32, const COUNT: u32>(text: u64) -> u64 {
    text >> (8 * FROM) & (u64::MAX >> (64 - 8 * COUNT))
}

/// A text with just this character in it, at this place.
#[inline(always)]
const fn sign<const AT: u32>(character: u8) -> u64 {
    (character as u64) << (8 * AT)
}

#[inline(always)]
fn put(room: &mut Room, at: usize, text: u64) {
    let room = room[at..].first_chunk_mut().expect("there is more room than that");
    *room = text.to_le_bytes();
}

/// A date without what is between its numbers.
#[inline(always)]
fn day_digits([year, month, day]: [u32; 3]) -> u64 {
    digits(four([year / 100, year % 100, month, day]))
}

/// The time of a day in the same way, without the last four digits.
#[inline(always)]
fn clock_digits([hour, minute, second, micros]: [u32; 4]) -> u64 {
    digits(four([hour, minute, second, micros / 10_000]))
}

/// The last four digits of the microseconds.
#[inline(always)]
fn last_digits(micros: u32) -> u64 {
    cut::<0, 4>(digits(four([micros / 100 % 100, micros % 100, 0, 0])))
}

#[inline(always)]
fn has_micros([.., micros]: [u32; 4], options: u32) -> bool {
    micros != 0 && options & OMIT_MICROSECONDS == 0
}

/// `"2026-12` as the start of a date.
#[inline(always)]
fn year_and_month(day: u64) -> u64 {
    sign::<0>(b'"') | cut::<0, 4>(day) << 8 | sign::<5>(b'-') | cut::<4, 2>(day) << 48
}

/// What comes at the end of a time that is so many seconds ahead of UTC, and how long that is.
/// There is no way to write seconds.
#[inline(always)]
fn end_text(seconds: Option<i32>, options: u32) -> (u64, usize) {
    let seconds = match seconds {
        None if options & NAIVE_UTC == 0 => return (sign::<0>(b'"'), 1),
        seconds => seconds.unwrap_or(0),
    };
    // There is nothing after 23:59 either.
    let minutes = ((seconds.unsigned_abs() + 30) / 60).min(24 * 60 - 1);
    if minutes == 0 {
        return match options & UTC_Z {
            0 => (u64::from_le_bytes(*b"+00:00\"\0"), 7),
            _ => (u64::from_le_bytes(*b"Z\"\0\0\0\0\0\0"), 2),
        };
    }
    let digits = digits(four([minutes / 60, minutes % 60, 0, 0]));
    let start = sign::<0>(if seconds < 0 { b'-' } else { b'+' }) | cut::<0, 2>(digits) << 8;
    (start | sign::<3>(b':') | cut::<2, 2>(digits) << 32 | sign::<6>(b'"'), 7)
}

/// `"2026-12-23T18:30:59.123456+01:00"`
#[inline(always)]
fn moment(
    room: &mut Room,
    day: [u32; 3],
    clock: [u32; 4],
    offset: Option<i32>,
    options: u32,
) -> usize {
    let (day, first) = (day_digits(day), clock_digits(clock));
    put(room, 0, year_and_month(day));
    // -23T18:
    let text = sign::<0>(b'-') | cut::<6, 2>(day) << 8 | sign::<3>(b'T');
    put(room, 8, text | cut::<0, 2>(first) << 32 | sign::<6>(b':'));
    // 30:59.12
    let text = cut::<2, 2>(first) | sign::<2>(b':') | cut::<4, 2>(first) << 24;
    put(room, 15, text | sign::<5>(b'.') | cut::<6, 2>(first) << 48);
    let len = if has_micros(clock, options) {
        put(room, 23, last_digits(clock[3]));
        27
    } else {
        20
    };
    let (text, more) = end_text(offset, options);
    put(room, len, text);
    len + more
}

#[inline(always)]
fn day_of(date: &impl PyDateAccess) -> [u32; 3] {
    [date.get_year() as u32, date.get_month().into(), date.get_day().into()]
}

#[inline(always)]
fn clock_of(time: &impl PyTimeAccess) -> [u32; 4] {
    let [hour, minute, second] = [time.get_hour(), time.get_minute(), time.get_second()];
    [hour.into(), minute.into(), second.into(), time.get_microsecond()]
}

// Each of these puts a text into the room and returns how long it is.

/// `"2026-12-23"`
#[inline(always)]
pub(super) fn date(date: &Bound<'_, PyDate>, room: &mut Room) -> usize {
    let day = day_digits(day_of(date));
    put(room, 0, year_and_month(day));
    put(room, 8, sign::<0>(b'-') | cut::<6, 2>(day) << 8 | sign::<3>(b'"'));
    12
}

/// `"18:30:59.123456"`
pub(super) fn time(time: &Bound<'_, PyTime>, options: u32, room: &mut Room) -> PyResult<usize> {
    if time.get_tzinfo().is_some() {
        return Err(PyTypeError::new_err("datetime.time must not have tzinfo set"));
    }
    let clock = clock_of(time);
    let first = clock_digits(clock);
    let text = sign::<0>(b'"') | cut::<0, 2>(first) << 8 | sign::<3>(b':');
    put(room, 0, text | cut::<2, 2>(first) << 32 | sign::<6>(b':'));
    put(room, 7, cut::<4, 2>(first) | sign::<2>(b'.') | cut::<6, 2>(first) << 24);
    if !has_micros(clock, options) {
        put(room, 9, sign::<0>(b'"'));
        return Ok(10);
    }
    put(room, 12, last_digits(clock[3]) | sign::<4>(b'"'));
    Ok(17)
}

/// The time is so many seconds ahead of UTC, if it knows that.
#[inline(always)]
pub(super) fn date_time(
    time: &Bound<'_, PyDateTime>,
    offset: Option<i32>,
    options: u32,
    room: &mut Room,
) -> usize {
    moment(room, day_of(time), clock_of(time), offset, options)
}

/// A time as numpy has it: so many microseconds after the start of 1970. Returns `None` for
/// years that do not have four digits.
#[inline(always)]
pub(super) fn since_1970(micros: i64, options: u32, room: &mut Room) -> Option<usize> {
    let (seconds, micros) = (micros.div_euclid(1_000_000), micros.rem_euclid(1_000_000));
    let (days, second) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    // Count from 0000-03-01 on, so that a day more in February is the last one of a year.
    // There are 146097 days in 400 years.
    let days = days + 719_468;
    let (age, day) = (days.div_euclid(146_097), days.rem_euclid(146_097) as u32);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    // From March on, five months in a row always have 153 days.
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = age * 400 + i64::from(year) + i64::from(month <= 2);
    if !(0..=9999).contains(&year) {
        return None;
    }
    let second = second as u32;
    let clock = [second / 3600, second / 60 % 60, second % 60, micros as u32];
    Some(moment(room, [year as u32, month, day], clock, None, options))
}

/// `"01234567-89ab-cdef-0123-456789abcdef"`
#[inline(always)]
pub(super) fn uuid(id: u128, room: &mut Room) -> usize {
    let (a, b) = (hex((id >> 96) as u32), hex((id >> 64) as u32));
    let (c, d) = (hex((id >> 32) as u32), hex(id as u32));
    put(room, 0, sign::<0>(b'"') | a << 8);
    let text = cut::<7, 1>(a) | sign::<1>(b'-') | cut::<0, 4>(b) << 16;
    put(room, 8, text | sign::<6>(b'-') | cut::<4, 1>(b) << 56);
    put(room, 16, cut::<5, 3>(b) | sign::<3>(b'-') | cut::<0, 4>(c) << 32);
    put(room, 24, sign::<0>(b'-') | cut::<4, 4>(c) << 8 | d << 40);
    put(room, 32, cut::<3, 5>(d) | sign::<5>(b'"'));
    38
}

/// A number as eight digits in base 16.
#[inline(always)]
fn hex(number: u32) -> u64 {
    // Split it in halves again and again. The first one always goes to the lower bits.
    let half = 0x0000_FFFF;
    let number = u64::from(number);
    let number = number >> 16 | (number & half) << 32;
    let half = 0x0000_00FF_0000_00FF;
    let number = number >> 8 & half | (number & half) << 16;
    let half = 0x000F_000F_000F_000F;
    let number = number >> 4 & half | (number & half) << 8;
    let letters = (number + 0x0606_0606_0606_0606) >> 4 & 0x0101_0101_0101_0101;
    let letters = letters * u64::from(b'a' - b'0' - 10);
    number + 0x3030_3030_3030_3030 + letters
}
