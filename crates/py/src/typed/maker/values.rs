//! Single values that are not yet what the class wants.

use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyFloat, PyNotImplemented, PyString};

use super::{Typed, Value};
use crate::typed::maker::making::call;
use crate::typed::maker::problem::{Result, unfit};
use crate::typed::plan::{Node, Uuid, Want, Way};
use crate::typed::times;

impl<'py, 'p> Typed<'py, 'p> {
    /// A value that does not just stay as it is.
    #[inline(never)]
    pub(super) fn other(
        &mut self,
        way: impl Fn(&Node) -> &Way,
        value: Bound<'py, PyAny>,
        want: Want,
    ) -> Result<Value<'py>> {
        match self.convert(way(self.plan.node(want)), &value, None)? {
            Some(value) => Ok(Some(value)),
            None => unfit(want),
        }
    }

    /// Returns `None` if the value does not fit. Some functions need the digits of a number.
    pub(super) fn convert(
        &self,
        way: &Way,
        value: &Bound<'py, PyAny>,
        digits: Option<&str>,
    ) -> Result<Value<'py>> {
        let py = self.py;
        let text = || value.cast::<PyString>().ok()?.to_str().ok();
        let not_implemented = PyNotImplemented::get(py);
        let fits = |value: &Bound<'py, PyAny>| !value.is(&*not_implemented);
        Ok(match way {
            Way::Never => None,
            // If all digits count, nobody has looked yet if this is too large.
            Way::Keep if value.cast::<PyFloat>().is_ok_and(|it| it.value().is_infinite()) => None,
            Way::Keep => Some(value.clone()),
            Way::Float => {
                // Whole numbers can be too large for this.
                let number = value.extract::<f64>().ok();
                number.map(|number| PyFloat::new(py, number).into_any())
            }
            Way::Digits(function) => match digits {
                Some(digits) => Some(call(function.bind(py), digits)?),
                None => Some(call(function.bind(py), value.str()?)?),
            },
            Way::Table(table, more) => match (table.bind(py).get_item(value)?, more) {
                (Some(value), _) => Some(value),
                (None, Some(more)) => Some(call(more.bind(py), value)?),
                (None, None) => None,
            },
            Way::Call(function) => Some(call(function.bind(py), value)?),
            Way::Try(function) => Some(call(function.bind(py), value)?).filter(fits),
            Way::Then(way, function) => match self.convert(way, value, digits)? {
                Some(value) => Some(call(function.bind(py), value)?).filter(fits),
                None => None,
            },
            Way::Number(function) => match text() {
                Some(text) if times::is_number(text) => Some(call(function.bind(py), value)?),
                _ => None,
            },
            Way::Uuid(Uuid { class, parts }) => {
                let Some(number) = text().and_then(times::uuid) else {
                    return Ok(None);
                };
                let class = class.bind(py);
                let Some([new, set_number, set_safety, unknown]) = parts else {
                    return call(class, value).map(Some);
                };
                let made = new.bind(py).call1((class,))?;
                set_number.bind(py).call1((&made, number))?;
                set_safety.bind(py).call1((&made, unknown))?;
                Some(made)
            }
            Way::DateTime => text().and_then(|text| times::date_time(py, text)),
            Way::Moment(zones, zone) => {
                text().and_then(|text| times::moment(text, zones.bind(py), zone.bind(py)))
            }
            Way::Date => text().and_then(|text| times::date(py, text)),
            Way::Time => text().and_then(|text| times::time(py, text)),
            Way::First(ways) => self.first_of(ways.iter().map(|way| (way, value, digits)))?,
            Way::Json(function) => {
                let json = match text() {
                    Some(text) => boltjson::to_string(text),
                    None if value.is_none() => "null".to_owned(),
                    None => value.repr()?.to_str()?.to_ascii_lowercase(),
                };
                Some(call(function.bind(py), PyBytes::new(py, json.as_bytes()))?)
            }
            Way::Between(low, high) => {
                let number = value.extract::<i64>().ok();
                number.filter(|number| (low..=high).contains(&number)).map(|_| value.clone())
            }
            Way::Within { low, high, is_low_open, is_high_open } => {
                let fits = |&number: &f64| {
                    (if *is_low_open { number > *low } else { number >= *low })
                        && if *is_high_open { number < *high } else { number <= *high }
                };
                let number = value.extract::<f64>().ok().filter(fits);
                number.map(|number| PyFloat::new(py, number).into_any())
            }
            Way::Length(low, high) => (*low..=*high).contains(&value.len()?).then(|| value.clone()),
            Way::Same(way) => self.convert(way, value, digits)?.map(|_| value.clone()),
            Way::Changed(way) => {
                let new = self.convert(way, value, digits)?;
                if let Some(new) = &new {
                    let is_same = new.get_type().is(value.get_type()) && new.eq(value)?;
                    if !is_same {
                        self.changed();
                    }
                }
                new
            }
            Way::Perhaps => {
                self.changed();
                Some(value.clone())
            }
        })
    }
}
