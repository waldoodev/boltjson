//! Dates and times, as in ISO 8601 and RFC 3339.

use pyo3::prelude::*;
use pyo3::types::{PyDate, PyDateTime, PyDelta, PyTime, PyTzInfo};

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
        (hours < 24 && minutes < 60).then(|| Some(sign * (60 * hours + minutes) as i32 * 60))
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

/// Is this a UUID like `12345678-1234-5678-1234-567812345678`, or the same without the hyphens?
pub(crate) fn is_uuid(text: &str) -> bool {
    let text = text.as_bytes();
    let is_hyphen = |i: usize| text.len() == 36 && [8, 13, 18, 23].contains(&i);
    matches!(text.len(), 32 | 36)
        && text.iter().enumerate().all(|(i, byte)| match is_hyphen(i) {
            true => *byte == b'-',
            false => byte.is_ascii_hexdigit(),
        })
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
