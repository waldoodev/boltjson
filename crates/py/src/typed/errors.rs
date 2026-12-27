//! Telling which value does not fit, and why.

use std::fmt::Write;

use boltjson::__open::{Found, Step, follow, mistake, path};
use pyo3::intern;
use pyo3::prelude::*;
use pyo3::types::PyTuple;

use crate::errors::{JSONDecodeError, at_place};
use crate::read;
use crate::typed::Failure;
use crate::typed::maker::{Problem, is_about_value};
use crate::typed::plan::{Object, Plan, types};

pyo3::create_exception!(
    boltjson,
    ValidationError,
    JSONDecodeError,
    "This is JSON, but it does not fit the type. `path` says where: a tuple of names and indexes."
);

/// What the class has besides that. Without `__reduce__`, a copy would have no `path`.
pub(crate) fn finish_class(py: Python<'_>) -> PyResult<()> {
    let class = py.get_type::<ValidationError>();
    let reduce = c"lambda e: (type(e), (e.msg, e.doc, e.pos), {'path': e.path})";
    class.setattr("__reduce__", py.eval(reduce, None, None)?)?;
    class.setattr("path", PyTuple::empty(py))
}

#[cold]
#[inline(never)]
pub(crate) fn as_error(py: Python<'_>, text: &[u8], plan: &Plan, failure: Failure) -> PyErr {
    let (problem, place) = failure.expect("there always is a reason");
    let (problem, has_time) = match *problem {
        Problem::NoTime(problem) => (*problem, false),
        problem => (problem, true),
    };
    let problem = match problem {
        Problem::Json(error) => return read::as_error(py, text, read::Problem::Json(error)),
        Problem::Python(error) => return read::as_error(py, text, read::Problem::Python(error)),
        Problem::User(error) if !is_about_value(py, &error) => return error,
        problem => problem,
    };
    // First of all, it has to be JSON. If it is not, the error is the same as without a type.
    if let Some(error) = mistake(text) {
        return at_place(text, error);
    }
    let text = str::from_utf8(text).unwrap_or_default();
    let Found { mut way, mut part, around } = path(text, place).unwrap_or_default();
    let mut cause = None;
    let mut message = match problem {
        Problem::Unfit(want) | Problem::Worse(want) | Problem::Beaten(want) => {
            let is = Short(&text[part.clone()]);
            format!("{} should be {}, but this is {is}", Place(&way), plan.node(want).says)
        }
        Problem::Refused(want) => {
            let says = &plan.node(want).says;
            format!("{} looks like {says}, but pydantic takes it for something else", Place(&way))
        }
        Problem::Unasked(want) => {
            let says = &plan.node(want).says;
            format!(
                "{} looks like {says}, but asking pydantic about it takes too long",
                Place(&way)
            )
        }
        Problem::Missing(name) => {
            way.push(Step::Name(name.to_string().into()));
            format!("{} is missing", Place(&way))
        }
        Problem::Length(want, count) => {
            if count.is_none() {
                // The place is that of the first item that is too much.
                way.pop();
                part = around..around + 1;
            }
            let has = match count {
                None => "more items".to_owned(),
                Some(0) => "no items".to_owned(),
                Some(1) => "only one item".to_owned(),
                Some(count) => format!("only {count} items"),
            };
            format!("{} should be {}, but it has {has}", Place(&way), plan.node(want).says)
        }
        Problem::NoneFits(want, tag) => match (tag, &plan.node(want).object) {
            (Some((name, value)), Object::Several(several)) => {
                way.push(Step::Name(name.into()));
                let known = several.tag.iter().flat_map(|(_, classes)| classes.names());
                let known =
                    known.map(|text| Short(text).to_string()).collect::<Vec<_>>().join(", ");
                format!("{} should be one of {known}, but this is {}", Place(&way), Short(&value))
            }
            _ => {
                let says = &plan.node(want).says;
                format!("{} should be {says}, but its members are for none of them", Place(&way))
            }
        },
        Problem::Key(want, name) => {
            let says = &plan.node(want).says;
            format!("the name {} in {} should be {says}", Short(&name), Place(&way))
        }
        Problem::User(error) if error.value(py).hasattr(intern!(py, "errors")).unwrap_or(false) => {
            // This comes from pydantic, and that knows more about it.
            let of = (&text[part.clone()], error.value(py));
            let found = types(py).and_then(|types| types.call_method1(intern!(py, "explain"), of));
            type Explained = (Vec<String>, Vec<Option<usize>>, String);
            let message = match found.and_then(|found| found.extract::<Explained>()) {
                Ok((names, items, reason)) => {
                    way.extend(names.into_iter().zip(items).map(|(name, item)| match item {
                        Some(item) => Step::Item(item),
                        None => Step::Name(name.into()),
                    }));
                    part = follow(text, &way).unwrap_or(part);
                    match reason.is_empty() {
                        true => format!("{} is missing", Place(&way)),
                        false => format!("{}: {reason}", Place(&way)),
                    }
                }
                Err(_) => format!("{}: {}", Place(&way), error.value(py)),
            };
            cause = Some(error);
            message
        }
        Problem::User(error) => {
            // If this was JSON inside of a string, then the place in there is of no use here.
            let value = error.value(py);
            let reason = value.getattr_opt(intern!(py, "msg")).ok().flatten();
            let reason = reason.filter(|_| error.is_instance_of::<ValidationError>(py));
            let message = format!("{}: {}", Place(&way), reason.as_ref().unwrap_or(value));
            cause = Some(error);
            message
        }
        Problem::Json(_) | Problem::Python(_) | Problem::NoTime(_) => unreachable!("they are gone"),
    };
    if !has_time {
        message += ", and trying all other classes takes too long";
    }
    let place = text[..part.start].chars().count();
    let new = ValidationError::new_err((message, text.to_owned(), place));
    let add_way = || new.value(py).setattr(intern!(py, "path"), way_of(py, &way)?);
    if let Err(error) = add_way() {
        return error;
    }
    new.set_cause(py, cause);
    new
}

/// The way to a value for programs: `("users", 3, "name")`.
fn way_of<'py>(py: Python<'py>, way: &[Step<'_>]) -> PyResult<Bound<'py, PyTuple>> {
    let step = |step: &Step<'_>| match step {
        Step::Name(name) => Ok(name.into_pyobject(py)?.into_any()),
        Step::Item(at) => Ok(at.into_pyobject(py)?.into_any()),
    };
    PyTuple::new(py, way.iter().map(step).collect::<PyResult<Vec<_>>>()?)
}

/// The same for people: `users[3].name`.
struct Place<'a, 't>(&'a [Step<'t>]);

impl std::fmt::Display for Place<'_, '_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.0.is_empty() {
            return f.write_str("the document");
        }
        for (i, step) in self.0.iter().enumerate() {
            match step {
                Step::Item(at) => write!(f, "[{at}]")?,
                Step::Name(name) if is_simple(name) => {
                    if i > 0 {
                        f.write_char('.')?;
                    }
                    f.write_str(name)?;
                }
                Step::Name(name) => write!(f, "[{name:?}]")?,
            }
        }
        Ok(())
    }
}

/// Can this be the name of an attribute?
fn is_simple(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name.chars().all(|c| c == '_' || c.is_alphanumeric())
}

/// The text of a value, but only its start if it is long.
struct Short<'a>(&'a str);

impl std::fmt::Display for Short<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        const MOST: usize = 60;
        match self.0.as_bytes().first() {
            Some(b'{') => return f.write_str("an object"),
            Some(b'[') => return f.write_str("a list"),
            _ => {}
        }
        match self.0.char_indices().nth(MOST) {
            Some((end, _)) => write!(f, "{}...", &self.0[..end]),
            None => f.write_str(self.0),
        }
    }
}
