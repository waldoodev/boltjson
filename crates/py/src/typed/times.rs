//! Dates and times, as in ISO 8601 and RFC 3339.

use pyo3::prelude::*;
use pyo3::types::{PyDate, PyDateTime, PyDelta, PyDict, PyTime, PyTzInfo};

/// Takes numbers from the start of a text.
struct Digits<'a>(&'a [u8]);

impl Digits<'_> {
    /// A number with exactly so many digits.
    fn number(&mut self, digits: usize) -> Option<u32> {
        let (number, rest) = self.0.split_at_checked(digits)?;
        self.0 = rest;
        number.iter().try_fold(0, |sum, digit| {
            digit.is_ascii_digit().then(|| 10 * sum + (digit - b'0') as u32)
        })
    }

    /// Is one of these characters next? Goes on after it.
    fn takes(&mut self, any: &[u8]) -> bool {
        match self.0.split_first() {
            Some((first, rest)) if any.contains(first) => {
                self.0 = rest;
                true
            }
            _ => false,
        }
    }

    fn day(&mut self) -> Option<(i32, u8, u8)> {
        let year = self.number(4)?;
        let month = self.takes(b"-").then(|| self.number(2))??;
        let day = self.takes(b"-").then(|| self.number(2))??;
        Some((year as i32, month as u8, day as u8))
    }

    /// Hours, minutes, seconds and microseconds.
    fn time(&mut self) -> Option<(u8, u8, u8, u32)> {
        let hours = self.number(2)?;
        let minutes = self.takes(b":").then(|| self.number(2))??;
        let (mut seconds, mut micros) = (0, 0);
        if self.takes(b":") {
            seconds = self.number(2)?;
            if self.takes(b".,") {
                let count = self.0.iter().take_while(|byte| byte.is_ascii_digit()).count();
                // Python has no more than six digits, and leaves the others out as well.
                micros = self.number(count.min(6))? * 10_u32.pow(6 - count.min(6) as u32);
                self.0 = &self.0[count - count.min(6)..];
                if count == 0 {
                    return None;
                }
            }
        }
        Some((hours as u8, minutes as u8, seconds as u8, micros))
    }

    /// What is after the time: nothing, or how far it is from UTC in seconds.
    fn zone(&mut self) -> Option<Option<i32>> {
        if self.0.is_empty() {
            return Some(None);
        }
        if self.takes(b"Zz") {
            return Some(Some(0));
        }
        let sign = if self.takes(b"-") {
            -1
        } else if self.takes(b"+") {
            1
        } else {
            return None;
        };
        let hours = self.number(2)?;
        let minutes = if self.takes(b":") || !self.0.is_empty() { self.number(2)? } else { 0 };
        // Python itself does not make a zone that is a day away, or more.
        (minutes < 60).then(|| Some(sign * (60 * hours + minutes) as i32 * 60))
    }

    /// The value if there is nothing after it.
    fn all<T>(&self, value: T) -> Option<T> {
        self.0.is_empty().then_some(value)
    }
}

fn zone(py: Python<'_>, seconds: Option<i32>) -> PyResult<Option<Bound<'_, PyTzInfo>>> {
    match seconds {
        None => Ok(None),
        Some(0) => PyTzInfo::utc(py).map(|utc| Some(utc.to_owned())),
        Some(seconds) => {
            PyTzInfo::fixed_offset(py, PyDelta::new(py, 0, seconds, 0, true)?).map(Some)
        }
    }
}

/// If the text is no date with a time, or if there is no such day, this returns `None`.
pub(crate) fn date_time<'py>(py: Python<'py>, text: &str) -> Option<Bound<'py, PyAny>> {
    let mut text = Digits(text.as_bytes());
    let (year, month, day) = text.day()?;
    let (hour, minute, second, micros) = text.takes(b"Tt ").then(|| text.time())??;
    let seconds = text.zone()?;
    let zone = zone(py, text.all(seconds)?).ok()?;
    let new =
        PyDateTime::new(py, year, month, day, hour, minute, second, micros, zone.as_ref()).ok()?;
    Some(new.into_any())
}

/// The same, but only if it is written in the way that is most usual:
/// `2026-12-24T18:30:00.5+01:00`. The zones are those of somebody else.
pub(crate) fn moment<'py>(
    text: &str,
    zones: &Bound<'py, PyDict>,
    zone: &Bound<'py, PyAny>,
) -> Option<Bound<'py, PyAny>> {
    let (day, rest) = text.split_once('T')?;
    let (mut day, mut rest) = (Digits(day.as_bytes()), Digits(rest.as_bytes()));
    let date = day.day()?;
    let (year, month, day) = day.all(date)?;
    let hour = rest.number(2)? as u8;
    let minute = rest.takes(b":").then(|| rest.number(2))?? as u8;
    let second = rest.takes(b":").then(|| rest.number(2))?? as u8;
    let mut micros = 0;
    if rest.takes(b".") {
        let count = rest.0.iter().take_while(|byte| byte.is_ascii_digit()).count();
        let missing = 6_usize.checked_sub(count).filter(|_| count > 0)?;
        micros = rest.number(count)? * 10_u32.pow(missing as u32);
    }
    let seconds = match rest.0 {
        [] => None,
        b"Z" => Some(0),
        [b'+' | b'-', _, _, b':', _, _] => rest.zone()?,
        _ => return None,
    };
    let zone = match seconds {
        None => None,
        Some(seconds) => Some(match zones.get_item(seconds).ok()? {
            Some(zone) => zone,
            None => {
                let new = zone.call1((seconds,)).ok()?;
                zones.set_item(seconds, &new).ok()?;
                new
            }
        }),
    };
    let zone = zone.as_ref().map(|zone| zone.cast::<PyTzInfo>()).transpose().ok()?;
    let new =
        PyDateTime::new(zones.py(), year, month, day, hour, minute, second, micros, zone).ok()?;
    Some(new.into_any())
}

pub(crate) fn date<'py>(py: Python<'py>, text: &str) -> Option<Bound<'py, PyAny>> {
    let mut text = Digits(text.as_bytes());
    let day = text.day()?;
    let (year, month, day) = text.all(day)?;
    Some(PyDate::new(py, year, month, day).ok()?.into_any())
}

pub(crate) fn time<'py>(py: Python<'py>, text: &str) -> Option<Bound<'py, PyAny>> {
    let mut text = Digits(text.as_bytes());
    let (hour, minute, second, micros) = text.time()?;
    let seconds = text.zone()?;
    let zone = zone(py, text.all(seconds)?).ok()?;
    Some(PyTime::new(py, hour, minute, second, micros, zone.as_ref()).ok()?.into_any())
}

/// The number of a UUID like `12345678-1234-5678-1234-567812345678`, or of the same without the
/// hyphens.
pub(crate) fn uuid(text: &str) -> Option<u128> {
    let has_hyphens = text.len() == 36;
    if !has_hyphens && text.len() != 32 {
        return None;
    }
    let mut number = 0;
    for (i, byte) in text.bytes().enumerate() {
        if has_hyphens && matches!(i, 8 | 13 | 18 | 23) {
            if byte != b'-' {
                return None;
            }
            continue;
        }
        number = number << 4 | (byte as char).to_digit(16)? as u128;
    }
    Some(number)
}

/// Is this a number as in JSON?
pub(crate) fn is_number(text: &str) -> bool {
    let first = text.as_bytes().first();
    first.is_some_and(|first| matches!(first, b'-' | b'0'..=b'9'))
        && !text.ends_with(|c: char| !c.is_ascii_digit())
        && match boltjson::from_str::<f64>(text) {
            Ok(_) => true,
            // It is too large for a float, but that is not what this is about.
            Err(error) => error.kind == boltjson::ErrorKind::OutOfRange,
        }
}
