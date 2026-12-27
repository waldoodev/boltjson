//! Making objects of the user's classes while a document is being read.

use std::borrow::Cow;
use std::cell::Cell;
use std::cmp::Reverse;
use std::collections::HashMap;
use std::ops::Range;

use boltjson::__open::{Ahead, Maker, Numbers, Pack, Wide, mistake};
use boltjson::{Error, ErrorKind};
use peek::HAS_LOCK;
use pyo3::Borrowed;
use pyo3::buffer::{Element, PyBuffer};
use pyo3::exceptions::{
    PyArithmeticError, PyException, PyMemoryError, PyTypeError, PyUnicodeDecodeError, PyValueError,
};
use pyo3::intern;
use pyo3::prelude::*;
use pyo3::types::{
    PyBool, PyBytes, PyDict, PyFloat, PyFrozenSet, PyInt, PyList, PyNone, PyNotImplemented, PySet,
    PyString, PyTuple,
};

use crate::memory::Pause;
use crate::read::{wide_string, with_shared_names};
use crate::typed::errors::ValidationError;
use crate::typed::inside::{self, Failed, Inside, Known};
use crate::typed::losses::{Became, Losses, Part};
use crate::typed::plan::{
    Choice, Class, List, Missing, Mode, Node, Object, Parts, Plan, Pydantic, Several, Uuid, Want,
    Way,
};
use crate::typed::times;

/// Makes what a plan says.
pub(crate) struct Typed<'py, 'p> {
    py: Python<'py>,
    plan: &'p Plan,
    text: &'p [u8],
    /// The same as an object of Python, if there is one.
    source: Option<&'p Bound<'py, PyAny>>,
    pause: Pause<'py>,
    /// This is only there if an object can be for several classes.
    choosing: Option<Box<Choosing<'p>>>,
    /// With `repair=True`: how much had to be changed so far.
    changes: Cell<Changes>,
    /// Where the last object starts that could be for several classes.
    begun: Cell<usize>,
    /// What `begun` was at the first doubt that is left, see `doubt`.
    doubted: Cell<Option<usize>>,
    /// The object that ends right now has no members.
    is_empty: bool,
    /// Where it went wrong.
    pub place: usize,
}

/// What there is to say about an object for each of the classes that it could be for.
#[derive(Default)]
struct Room {
    /// Which members are there.
    seen: Vec<u64>,
    /// Is everything about them exactly as it should be, and if not, is it possible at all?
    fits: Vec<(bool, bool)>,
    /// How many of them have a name in another style.
    names: Vec<Changes>,
}

thread_local! {
    /// To ask for this memory again for each small document would take longer than reading it.
    static ROOM: Cell<Room> =
        const { Cell::new(Room { seen: Vec::new(), fits: Vec::new(), names: Vec::new() }) };
}

#[derive(Default)]
struct Choosing<'p> {
    /// Some objects where a member has said which class they are for.
    tagged: Vec<Tagged>,
    /// Memory for `look_over`.
    room: Room,
    inside: Inside<'p>,
    /// Members with a name in another style: the class, the member, and the kind of the value.
    loose: Vec<(usize, usize, u8)>,
    /// For each member with such a name that has not ended yet, and that would not have to be
    /// there: how many changes were needed before it.
    optional: Vec<Option<usize>>,
    /// Also those that pydantic would have taken for something else.
    failed: Failed,
    /// Where all objects in `failed` start, in the order in which this came out.
    news: Vec<usize>,
    /// The objects that have not ended yet, if their class is the best one because of what is
    /// inside. There can also be some that are over.
    contests: Vec<Contest>,
    /// The last object was read, but now it turns out that this is a better class for it.
    better: Option<Want>,
    /// With `repair=True`: the class of the last object, if it was clear only in the end.
    chosen: Option<Want>,
    /// For objects with such names that have not ended yet: which members are there with the right
    /// name.
    exact: Vec<Exact>,
    /// The objects that have not ended yet, with `repair=True`.
    trials: Vec<Trial>,
    /// Without any changes: what some objects are, by the place where they start and what was wanted
    /// of them, and if there is a doubt about it. All that is inside of them is clear as well. If
    /// an object around them turns out to be something else, they are read again, and then nobody
    /// has to look at them any more.
    settled: HashMap<(usize, u32), (Want, bool)>,
    /// What came out for some of them, by the place where they start and what was wanted of them.
    /// Also where the last member ends. This is for all that are read again because of the objects
    /// around them.
    decided: HashMap<(usize, u32), (Candidate, usize)>,
    /// What the next object is, if this was found out before it is read.
    ready: Option<Py<PyAny>>,
    /// So many bytes have been read only to find out that something has to be changed in them.
    asked: usize,
    /// So many bytes have been read again to find the best class.
    again: usize,
    /// With `repair=True`, before anything is changed: the objects that have not ended yet, if
    /// there is a class that could know more names in them than the one that they are read as. This
    /// is where they start and what was wanted of them.
    unsure: Vec<(usize, u32)>,
    /// What everything inside of these was read as, in the order of the document.
    became: Vec<(usize, Became)>,
}

impl Choosing<'_> {
    /// This is too much, as a multiple of the document. To get there, it takes many objects inside
    /// of each other that all could be for several classes.
    const MOST_AGAIN: usize = 64;
    /// The same for `asked`. This starts with the objects around all others, so it has to end
    /// before there is no time left for those inside.
    const MOST_ASKED: usize = 8;

    /// If there is an object around this one that is not over, somebody will want to know it.
    fn becomes(&mut self, start: usize, what: Became) {
        if !self.unsure.is_empty() {
            while self.became.pop_if(|(at, _)| *at >= start).is_some() {}
            self.became.push((start, what));
        }
    }
}

impl Drop for Choosing<'_> {
    fn drop(&mut self) {
        /// So many classes are usual.
        const MOST: usize = 256;
        let room = std::mem::take(&mut self.room);
        if room.fits.capacity() <= MOST {
            let _ = ROOM.try_with(|kept| kept.set(room));
        }
    }
}

/// An object whose class depends on what is inside of it. Before that is read, nobody knows if it
/// is what it seems to be.
struct Contest {
    /// Where it starts, and where the last one of its members ends.
    place: Range<usize>,
    want: u32,
    /// How many objects had failed when it was looked at, and how much had been changed by then.
    known: usize,
    before: Changes,
    /// It has been read as one of the classes already, but another one is better.
    is_sound: bool,
}

impl Contest {
    fn is_for(&self, start: usize, want: Want) -> bool {
        self.place.start == start && self.want == want.node()
    }

    /// An object is looked at. Those that are over are not needed any more. If there is something
    /// from inside of this one, then it is read again.
    fn begin(self, all: &mut Vec<Contest>) {
        let (start, mut is_sound) = (self.place.start, self.is_sound);
        let is_old = |last: &mut Contest| last.place.end <= start || last.place.start >= start;
        while let Some(old) = all.pop_if(is_old) {
            is_sound |= old.is_sound && old.place.start == start && old.want == self.want;
        }
        all.push(Contest { is_sound, ..self });
    }
}

/// So many things have been changed.
#[derive(Clone, Copy, Default)]
struct Changes {
    all: usize,
    /// Nothing would fit without these. All others only keep something from getting lost, like a
    /// member that does not have to be there and has a name in another style. They are no reason to
    /// prefer another class that takes whatever comes.
    needed: usize,
}

impl Changes {
    fn and(self, more: Changes) -> Changes {
        Changes { all: self.all + more.all, needed: self.needed + more.needed }
    }

    fn since(self, before: Changes) -> Changes {
        Changes { all: self.all - before.all, needed: self.needed - before.needed }
    }
}

/// A class that an object could be for, and how much has to be changed for that in any case: names
/// that are in another style, for example.
#[derive(Clone, Copy, Default)]
struct Candidate {
    class: Want,
    changes: Changes,
    /// The class would also take the object as it is.
    is_optional: bool,
    /// So many things in it take anything. How good it is depends on the others then.
    vague: u32,
    /// It is the dict of the union.
    is_dict: bool,
}

impl Candidate {
    /// Does it say something if fewer names and values are changed in one of them? Not if it is
    /// only because that one takes whatever comes.
    fn is_like(&self, other: &Candidate) -> bool {
        self.vague == other.vague && !self.is_dict && !other.is_dict
    }
}

/// How good a class seems to be for an object before that is read: is everything possible, how many
/// members does it know, also of what is inside, how many objects would get lost, would it be fine
/// without any changes, and what tells the classes apart if only that is changed what has to be?
/// Only if the first three are the same, the number of changes counts.
type Rank = (bool, u32, Reverse<u32>, bool, inside::Rank);

/// An object that is being read with `repair=True`.
///
/// Values can be changed then, so several classes could take it. It is for the one where the fewest
/// changes are needed, and if that is the same, for the one with the fewest changes at all. To find
/// out which one that is, it is read as each of them, until there is one where nothing has to be
/// changed.
struct Trial {
    start: usize,
    /// Where the last one of its members ends.
    last: usize,
    want: Want,
    /// How much had been changed before it, and how many members were in `Choosing::optional`.
    before: Changes,
    optional: usize,
    now: Candidate,
    /// All that come after this one. The next one is at the end.
    others: Vec<Candidate>,
    /// The best one so far, with all of its changes, and what the object is then.
    best: Option<(Candidate, Changes, Py<PyAny>)>,
    /// It was read to its end, but there could be a better one.
    is_judged: bool,
    /// Was there more than one that seemed to be just as good?
    is_compared: bool,
    /// It could still become something else, or one of the objects around it.
    is_open: bool,
    /// If pydantic decides about it in the end, a class only counts if pydantic also takes the
    /// object for that one.
    is_checked: bool,
}

impl Trial {
    /// With so many changes for the class that comes now, is it no better than the best one so far?
    fn is_worse(&self, changes: Changes) -> bool {
        self.best.as_ref().is_some_and(|(best, fewest, _)| {
            let is_like = best.is_like(&self.now);
            let count = |it: Changes| (it.needed, if is_like { it.all } else { 0 });
            count(changes) >= count(*fewest)
        })
    }

    /// Could one of the others need fewer changes than these?
    fn could_be_better(&self, changes: Changes) -> bool {
        changes.needed > 0 && !self.others.is_empty()
            || changes.all > 0 && self.others.iter().any(|other| other.is_like(&self.now))
    }
}

/// One bit for each member of the object at this place, if it is read as what this node says.
struct Exact {
    place: Range<usize>,
    node: u32,
    slots: Box<[u64]>,
}

/// An object that could be for several classes. This is where it starts and where that member ends,
/// so all others with the same text there are for the same class.
struct Tagged {
    want: Want,
    place: Range<usize>,
    class: Want,
}

impl Tagged {
    /// So many of them are kept, and the text can be so long.
    const MOST: usize = 6;
    const LONGEST: usize = 64;
}

/// A value. There is none if nobody wants it, or if it is not there yet.
pub(crate) type Value<'py> = Option<Bound<'py, PyAny>>;

/// What a function is called with.
type Argument<'a, 'py> = Borrowed<'a, 'py, PyAny>;

/// The members of an object, in the order of the parameters of its class.
pub(crate) struct Members<'py> {
    few: [Value<'py>; FEW],
    many: Vec<Value<'py>>,
    count: usize,
    /// Those that a model does not know, but keeps.
    others: Option<Bound<'py, PyDict>>,
}

/// With so many of them, no memory has to be allocated.
const FEW: usize = 11;

impl<'py> Members<'py> {
    #[inline(always)]
    fn new(count: usize) -> Self {
        let mut many = Vec::new();
        if count > FEW {
            many.resize_with(count, || None);
        }
        Members { few: [const { None }; FEW], many, count, others: None }
    }

    #[inline(always)]
    fn all(&self) -> &[Value<'py>] {
        if self.count > FEW { &self.many } else { &self.few[..self.count] }
    }

    #[inline(always)]
    fn all_mut(&mut self) -> &mut [Value<'py>] {
        if self.count > FEW { &mut self.many } else { &mut self.few[..self.count] }
    }
}

/// Copies numbers into a new array, which has room for just as many.
fn fill<T: Element>(array: &Bound<'_, PyAny>, numbers: &[T]) -> PyResult<()> {
    if numbers.is_empty() {
        return Ok(());
    }
    PyBuffer::<T>::get(array)?.copy_from_slice(array.py(), numbers)
}

pub(crate) enum Unfinished<'py> {
    Members(Members<'py>),
    Dict(Bound<'py, PyDict>),
    /// Nobody wants this object.
    Nothing,
}

pub(crate) enum Model {
    Members {
        /// The values that are always the same.
        stay: Box<[Option<Py<PyAny>>]>,
        /// The places of all the others, in the order in which they come.
        change: Box<[u16]>,
        /// Where all parameters of the class come from. There is nothing if only `object_of` can
        /// make this object.
        sources: Option<Box<[Source]>>,
        /// The same for a model of pydantic.
        ready: Option<Ready>,
    },
    Dict {
        dict: Py<PyDict>,
        /// The names of all members that change.
        change: Box<[Py<PyString>]>,
    },
    Nothing,
}

pub(crate) enum Source {
    /// The value that comes at this place.
    Member(u16),
    /// This one, whatever the values are.
    Always(Py<PyAny>),
}

/// What all models of pydantic with these members have in common.
pub(crate) struct Ready {
    dict: Py<PyDict>,
    /// The names of the members that are there.
    given: Py<PyFrozenSet>,
    /// The places of those that are missing, if something new is made for them each time.
    made: Box<[u16]>,
}

/// Why there is no value.
pub(crate) enum Problem {
    Json(Error),
    /// Something that comes from Python itself.
    Python(PyErr),
    /// The same, but it comes from a class or a function of the user.
    User(PyErr),
    /// This value is not what this node says.
    Unfit(Want),
    /// The object is fine for this class, but pydantic takes it for something else.
    Refused(Want),
    /// The same, but there is no time to find out what pydantic says.
    Unasked(Want),
    /// The object at this node has no such member.
    Missing(Py<PyString>),
    /// A list with a fixed length has less items than it should have, or more if there is no
    /// number.
    Length(Want, Option<usize>),
    /// The name of a member is not what the names of this dict should be.
    Key(Want, String),
    /// The object is for none of the classes at this node. If one of its members should tell which
    /// one it is, this is its name with the text of its value.
    NoneFits(Want, Option<(String, String)>),
    /// Everything is fine with this object, but it could be better for another class, or with some
    /// changes.
    Worse(Want),
    /// Now that everything in this object is known, another class is better. This is never an
    /// error, because the object is read again as that one, see `Typed::confirm`.
    Beaten(Want),
    /// The class that came first does not fit because of this. There are others, but trying them
    /// would take too long.
    NoTime(Box<Problem>),
}

impl From<Error> for Box<Problem> {
    #[cold]
    fn from(error: Error) -> Self {
        Box::new(Problem::Json(error))
    }
}

impl From<PyErr> for Box<Problem> {
    #[cold]
    fn from(error: PyErr) -> Self {
        Box::new(Problem::Python(error))
    }
}

/// Without the box, each value that is read would have to be passed on in memory, because the
/// errors are so large.
type Result<T> = std::result::Result<T, Box<Problem>>;

#[cold]
fn user(error: PyErr) -> Box<Problem> {
    Box::new(Problem::User(error))
}

#[cold]
fn unfit<T>(want: Want) -> Result<T> {
    Err(Box::new(Problem::Unfit(want)))
}

impl Problem {
    /// Is it possible that this is no problem any more if the document is written in another way?
    #[cold]
    pub fn is_in_text(&self, py: Python<'_>) -> bool {
        match self {
            Problem::Json(error) => error.kind != ErrorKind::NoMemory,
            Problem::Python(error) => error.is_instance_of::<PyUnicodeDecodeError>(py),
            Problem::User(error) => is_about_value(py, error),
            _ => true,
        }
    }

    #[cold]
    pub fn is_doubt(&self, _: Python<'_>) -> bool {
        matches!(self, Problem::Worse(_))
    }

    /// Would it be the same with any other plan for this type? It is if this is no JSON, or if it
    /// is not about the document at all.
    #[cold]
    pub fn is_final(&self, py: Python<'_>) -> bool {
        match self {
            Problem::Json(_) => true,
            Problem::Python(error) | Problem::User(error) => {
                !error.is_instance_of::<PyException>(py)
                    || error.is_instance_of::<PyMemoryError>(py)
            }
            _ => false,
        }
    }
}

impl<'py, 'p> Typed<'py, 'p> {
    pub fn new(
        py: Python<'py>,
        plan: &'p Plan,
        text: &'p [u8],
        source: Option<&'p Bound<'py, PyAny>>,
    ) -> Self {
        // Whatever the user's code does with the garbage collector has to stay as it is.
        let pause = if plan.is_quiet { Pause::new(py) } else { Pause::never(py) };
        Typed {
            py,
            plan,
            text,
            source,
            pause,
            choosing: None,
            changes: Cell::default(),
            begun: Cell::default(),
            doubted: Cell::default(),
            is_empty: false,
            place: 0,
        }
    }

    /// Everything fits, but something would be lost. So the next plan has to look at it.
    ///
    /// If an object could be for several classes, then nobody knows yet if this is what it will be
    /// in the end. So it is only written down then.
    #[cold]
    fn doubt(&self, want: Want) -> Result<()> {
        if !self.plan.has_unions {
            return Err(Problem::Worse(want).into());
        }
        self.doubted.set(self.doubted.get().or(Some(self.begun.get())));
        Ok(())
    }

    /// The whole document was read already, and something has to be changed. So nobody has to ask
    /// that again. But if a list is wanted, then an object could still be fine as the only item of
    /// it.
    pub fn is_not_fine(&mut self) {
        let root = self.plan.root;
        if self.several(root).is_some_and(|several| !several.wants_list()) {
            let start = self.text.len() - self.text.trim_ascii_start().len();
            self.choosing.get_or_insert_default().failed.insert((start, root.node()));
        }
    }

    /// Is there a doubt about something that has become a part of the result?
    pub fn has_doubts(&self) -> bool {
        self.doubted.get().is_some()
    }

    /// Nothing in an object is known. Is that a problem? It could be that the right object is
    /// inside of this one.
    fn is_in_doubt(&self) -> bool {
        self.plan.mode == Mode::Careful && !self.is_empty
    }

    /// Something in the document has to be changed.
    #[cold]
    fn changed(&self) {
        self.changes.set(self.changes.get().and(Changes { all: 1, needed: 1 }));
    }

    /// A value that does not just stay as it is.
    #[inline(never)]
    fn other(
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
    fn convert(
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

    /// Makes an object of a class.
    #[inline(always)]
    fn object_of(
        &mut self,
        class: &Class,
        mut members: Members<'py>,
        want: Want,
    ) -> Result<Value<'py>> {
        let py = self.py;
        let all = members.all();
        if all.is_empty() || all.iter().any(|value| value.is_none()) {
            // Most objects have all of their members.
            if let Some(object) = self.fill_up(class, &mut members, want)? {
                return Ok(Some(object));
            }
        }
        let Some(init) = &class.init else {
            return self.called(class, members).map(Some);
        };
        let none = PyNone::get(py);
        let all = members.all();
        let value = |i: usize| match &all[i] {
            Some(value) => value.as_borrowed(),
            None => none.as_any().as_borrowed(),
        };
        self.new_object(class, init, value).map(Some)
    }

    /// Makes an object with these values for all of its parameters.
    #[inline(always)]
    fn new_object<'a>(
        &self,
        class: &Class,
        init: &Py<PyAny>,
        value: impl Fn(usize) -> Argument<'a, 'py>,
    ) -> Result<Bound<'py, PyAny>>
    where
        'py: 'a,
    {
        let (py, count) = (self.py, class.names.len());
        let none = PyNone::get(py);
        let none = none.as_any().as_borrowed();
        let (mut few, mut many) = ([none; FEW], Vec::new());
        let values = if count > FEW {
            many.resize(count, none);
            &mut many
        } else {
            &mut few[..count]
        };
        for (i, to) in values.iter_mut().enumerate() {
            *to = value(i);
        }
        // This is what calling the class does, but without a tuple for the arguments.
        let made = class.new.bind(py).call1(class.only.bind(py)).map_err(user)?;
        if class.fills {
            self.fill(class, values, &made)?;
            return Ok(made);
        }
        let init = init.bind(py);
        macro_rules! with {
            ($([$($value:ident)*])*) => {
                match *values {
                    $([$($value),*] => init.call1((&made, $($value,)*)),)*
                    _ => {
                        let this = [made.as_borrowed()];
                        let all: Vec<_> = this.iter().chain(&*values).collect();
                        init.call1(PyTuple::new(py, all)?)
                    }
                }
            };
        }
        let result = with! {
            []
            [a]
            [a b]
            [a b c]
            [a b c d]
            [a b c d e]
            [a b c d e f]
            [a b c d e f g]
            [a b c d e f g h]
            [a b c d e f g h i]
            [a b c d e f g h i j]
            [a b c d e f g h i j k]
        };
        result.map_err(user)?;
        Ok(made)
    }

    /// Puts what a parameter is by default where nothing is. If only `__init__` itself can do this,
    /// returns the object.
    #[inline(never)]
    fn fill_up(
        &self,
        class: &Class,
        members: &mut Members<'py>,
        want: Want,
    ) -> Result<Option<Bound<'py, PyAny>>> {
        if self.is_in_doubt() && members.all().iter().all(|value| value.is_none()) {
            self.doubt(want)?;
        }
        let mut is_unusual = false;
        for (i, value) in members.all_mut().iter_mut().enumerate() {
            if value.is_none() {
                let Some(default) = &class.defaults[i] else {
                    let name = class.names[i].clone_ref(self.py);
                    return Err(Problem::Missing(name).into());
                };
                *value = Some(default.bind(self.py).clone());
                is_unusual |= class.only_init[i];
            }
        }
        if class.fills && is_unusual {
            let all = std::mem::replace(members, Members::new(0));
            return self.called(class, all).map(Some);
        }
        Ok(None)
    }

    /// Calls a class with all of its parameters.
    #[inline(never)]
    fn called(&self, class: &Class, mut members: Members<'py>) -> Result<Bound<'py, PyAny>> {
        let py = self.py;
        let of = class.class.bind(py);
        let mut values = members.all_mut().iter_mut().map(|value| value.take());
        let args = PyTuple::new(py, values.by_ref().take(class.count).collect::<Vec<_>>())?;
        if class.count == class.names.len() {
            return of.call1(args).map_err(user);
        }
        let named = PyDict::new(py);
        for (name, value) in class.names[class.count..].iter().zip(values) {
            named.set_item(name, value)?;
        }
        of.call(args, Some(&named)).map_err(user)
    }

    /// Does what the `__init__` of a frozen class does. See `only_fills` in `hints.py`.
    #[inline(never)]
    fn fill(
        &self,
        class: &Class,
        values: &[Argument<'_, 'py>],
        object: &Bound<'py, PyAny>,
    ) -> Result<()> {
        let inside = object.getattr(intern!(self.py, "__dict__"))?.cast_into::<PyDict>();
        let inside = inside.map_err(PyErr::from)?;
        for (name, value) in class.names.iter().zip(values) {
            inside.set_item(name, value)?;
        }
        Ok(())
    }

    /// Makes a model of pydantic.
    #[inline(never)]
    fn model_of(&self, of: &Pydantic, members: &Members<'py>, want: Want) -> Result<Value<'py>> {
        let py = self.py;
        let (dict, given) = (of.start.bind(py).copy()?, PySet::empty(py)?);
        for (i, value) in members.all().iter().enumerate() {
            let name = &of.names[i];
            match (value, &of.missing[i]) {
                (Some(value), _) => {
                    dict.set_item(name, value)?;
                    given.add(name)?;
                }
                (None, Missing::Never) => {
                    return Err(Problem::Missing(name.clone_ref(py)).into());
                }
                (None, Missing::Same) => {}
                (None, Missing::Made(make)) => dict.set_item(name, new_one(py, make)?)?,
            }
        }
        for name in members.others.iter().flat_map(|others| others.keys()) {
            given.add(name)?;
        }
        if given.is_empty() && self.is_in_doubt() {
            self.doubt(want)?;
        }
        self.finish_model(of, dict, members.others.clone(), given.into_any())
    }

    /// The same if there have been others with these members.
    #[inline(always)]
    fn next_model(
        &self,
        of: &Pydantic,
        ready: &Ready,
        change: &[u16],
        values: &[(u32, Value<'py>)],
    ) -> Result<Value<'py>> {
        let (py, dict) = (self.py, ready.dict.bind(self.py).copy()?);
        for (slot, (_, value)) in change.iter().zip(values) {
            dict.set_item(&of.names[*slot as usize], value)?;
        }
        for slot in &ready.made {
            if let Missing::Made(make) = &of.missing[*slot as usize] {
                dict.set_item(&of.names[*slot as usize], new_one(py, make)?)?;
            }
        }
        let given = py.get_type::<PySet>().call1((&ready.given,))?;
        self.finish_model(of, dict, None, given)
    }

    #[inline(always)]
    fn finish_model(
        &self,
        of: &Pydantic,
        dict: Bound<'py, PyDict>,
        others: Option<Bound<'py, PyDict>>,
        given: Bound<'py, PyAny>,
    ) -> Result<Value<'py>> {
        let py = self.py;
        let others = match (of.others, others) {
            (None, _) => py.None().into_bound(py),
            (_, others) => others.unwrap_or_else(|| PyDict::new(py)).into_any(),
        };
        let parts = PyTuple::new(py, [dict.into_any(), others, given])?;
        match &of.make {
            Some(make) => call(make.bind(py), parts).map(Some),
            None => Ok(Some(parts.into_any())),
        }
    }

    /// What can be done before the values are there that change. There is nothing if a member is
    /// missing that has to be there.
    fn ready_for(
        &self,
        of: &Pydantic,
        members: &Members<'py>,
        change: &[(&Option<Py<PyString>>, Want)],
    ) -> Option<Ready> {
        let py = self.py;
        let (dict, given) = (of.start.bind(py).copy().ok()?, PySet::empty(py).ok()?);
        let mut made = Vec::new();
        for (i, value) in members.all().iter().enumerate() {
            let changes = change.iter().any(|(_, member)| member.slot() == i);
            if changes || value.is_some() {
                given.add(&of.names[i]).ok()?;
            }
            match (value, &of.missing[i]) {
                _ if changes => {}
                (Some(value), _) => dict.set_item(&of.names[i], value).ok()?,
                (None, Missing::Never) => return None,
                (None, Missing::Same) => {}
                (None, Missing::Made(_)) => made.push(i as u16),
            }
        }
        if self.plan.mode == Mode::Careful && given.is_empty() {
            return None;
        }
        let shared = if HAS_LOCK { with_shared_names(&dict) } else { None };
        Some(Ready {
            dict: shared.unwrap_or(dict).unbind(),
            given: PyFrozenSet::new(py, given).ok()?.unbind(),
            made: made.into(),
        })
    }

    /// The same as `at_once` for all objects that need more work.
    #[inline(never)]
    fn one_by_one(
        &mut self,
        stay: &[Option<Py<PyAny>>],
        change: &[u16],
        values: &[(u32, Value<'py>)],
        want: Want,
    ) -> Result<Value<'py>> {
        let mut members = Members::new(stay.len());
        for (member, value) in members.all_mut().iter_mut().zip(stay) {
            *member = value.as_ref().map(|value| value.bind(self.py).clone());
        }
        for (slot, (_, value)) in change.iter().zip(values) {
            members.all_mut()[*slot as usize] = value.clone();
        }
        match &self.plan.node(want).object {
            Object::Class(class) => self.object_of(class, members, want),
            Object::Pydantic(of) => self.model_of(of, &members, want),
            _ => unfit(want),
        }
    }

    /// Everything that is going to be in this dict is there.
    #[inline(always)]
    fn finish_dict(&self, dict: Bound<'py, PyDict>, want: Want) -> Result<Value<'py>> {
        match &self.plan.node(want).object {
            Object::Dict { name: None, then: None, .. } => Ok(Some(dict.into_any())),
            // Only names that it knows are in there, so none of them is missing.
            Object::TypedDict { members, .. }
                if dict.len() == members.count() && !dict.is_empty() =>
            {
                Ok(Some(dict.into_any()))
            }
            _ => self.finish_other(dict, want),
        }
    }

    /// The same for everything that needs more work.
    #[inline(never)]
    fn finish_other(&self, dict: Bound<'py, PyDict>, want: Want) -> Result<Value<'py>> {
        let py = self.py;
        let is_missing = |name: &&Py<PyString>| !dict.contains(name).unwrap_or(true);
        let object = &self.plan.node(want).object;
        let has_names = matches!(object, Object::TypedDict { .. } | Object::Named { .. });
        if has_names && dict.is_empty() && self.is_in_doubt() {
            self.doubt(want)?;
        }
        match object {
            Object::Dict { name, then, .. } => {
                let dict = match name {
                    Some(name) => self.renamed(&dict, *name)?,
                    None => dict,
                };
                match then {
                    Some(then) => call(then.bind(py), dict).map(Some),
                    None => Ok(Some(dict.into_any())),
                }
            }
            Object::Open { then, .. } => call(then.bind(py), dict).map(Some),
            Object::TypedDict { needed, .. } => match needed.iter().find(is_missing) {
                Some(name) => Err(Problem::Missing(name.clone_ref(py)).into()),
                None => Ok(Some(dict.into_any())),
            },
            Object::Named { class, needed, .. } => {
                class.bind(py).call((), Some(&dict)).map(Some).map_err(|error| {
                    match needed.iter().find(is_missing) {
                        Some(name) if error.is_instance_of::<PyTypeError>(py) => {
                            Problem::Missing(name.clone_ref(py)).into()
                        }
                        _ => user(error),
                    }
                })
            }
            _ => unfit(want),
        }
    }

    /// The same as `member`, but nobody uses this object, or somebody else reads it. There still
    /// can be a name in another style in it, and nobody else would notice that.
    #[cold]
    #[inline(never)]
    fn unused_member(&self, object: Want, name: &[u8]) -> Option<Want> {
        let members = match &self.plan.node(object).object {
            Object::Raw { parts, .. } | Object::Names(parts) => &parts.members,
            Object::Dict { value, .. } => return Some(value.unused(self.plan.mode)),
            _ => return None,
        };
        members.find(name).map(|member| member.unused(self.plan.mode))
    }

    /// What becomes of a member that is for none of those that are known here.
    fn unknown_member(&self, object: Want) -> Result<Want> {
        if object.is_nobody() {
            return Ok(Want::NOBODY);
        }
        Ok(match &self.plan.node(object).object {
            Object::Raw { parts: Parts { other: Some(other), .. }, .. }
            | Object::Names(Parts { other: Some(other), .. }) => other.unused(self.plan.mode),
            Object::Open { other, .. } => *other,
            Object::Pydantic(of) if of.is_closed => return unfit(object),
            Object::Pydantic(of) => of.others.unwrap_or(Want::NOBODY),
            _ => Want::NOBODY,
        })
    }

    /// The same for the items of a list.
    #[cold]
    #[inline(never)]
    fn unused_item(&self, list: Want, index: usize) -> Want {
        self.plan.item_of(list, index).unused(self.plan.mode)
    }

    /// Does one of the members say which class this is for? With its place in the document, this is
    /// all that it takes. If it does not say it exactly as it should be written, the second value
    /// is false.
    ///
    /// The first one says it. If another one says something else, then that is wrong. But pydantic
    /// takes the last one, and what is right for it has to stay right with `repair=True`. Only
    /// then, names in another style count as well, if there is no right one.
    fn told(&self, several: &Several, ahead: &mut dyn Ahead) -> Result<Option<(Told, bool)>> {
        let Some((tag, _)) = &several.tag else { return Ok(None) };
        let (mut told, mut is_right) = (None, false);
        while let Some((name, value)) = ahead.member() {
            let Some(is_loose) = tag.find(name).map(|tag| tag.has(Want::LOOSE)) else { continue };
            if self.plan.mode != Mode::Loose {
                if !is_loose {
                    return told_by(self.py, several, name, value).map(Some);
                }
            } else if !is_right || !is_loose && several.is_asked() {
                let (class, is_exact) = told_by(self.py, several, name, value)?;
                (told, is_right) = (Some((class, is_exact && !is_loose)), !is_loose);
            }
        }
        Ok(told)
    }

    /// Looks over the members of an object that could be for several classes, or for `only` one of
    /// them. What each class has to say about them is in `Choosing` then.
    #[inline(always)]
    fn look_over(&mut self, several: &Several, only: Option<usize>, ahead: &mut dyn Ahead) -> Look {
        let (choices, words) = (&several.choices, several.words);
        let Choosing { room, loose, .. } = &mut **self.choosing.get_or_insert_default();
        if room.fits.capacity() == 0 {
            *room = ROOM.take();
        }
        let Room { seen, fits, names } = room;
        seen.clear();
        seen.resize(words * choices.len(), 0);
        fits.clear();
        fits.resize(choices.len(), (true, true));
        loose.clear();
        let mut look = Look::default();
        while let Some((name, value)) = ahead.member() {
            let value = without_escapes(value);
            let kind = kind_of(&value);
            if look.count == 0 && several.around.is_some() {
                look.first = bracket_of(&value);
            }
            (look.count, look.kinds) = (look.count + 1, look.kinds | kind);
            for (i, choice) in choices.iter().enumerate() {
                if only.is_some_and(|only| only != i) {
                    continue;
                }
                let Some(member) = choice.members.find(name) else { continue };
                let slot = member.slot();
                if member.has(Want::LOOSE) {
                    loose.push((i, slot, kind));
                    continue;
                }
                seen[i * words + slot / 64] |= 1 << (slot % 64);
                let is_one =
                    |texts: &Vec<String>| texts.iter().any(|text| text.as_bytes() == &*value);
                let (fit, possible) = choice.kinds[slot];
                let (is_exact, is_possible) = &mut fits[i];
                *is_possible &= possible & kind != 0;
                *is_exact &= fit & kind != 0
                    && choice.values.iter().all(|(at, texts)| *at != slot || is_one(texts));
            }
        }
        // Names in another style only count if the right ones are not there.
        loose.retain(|&(i, slot, _)| seen[i * words + slot / 64] & 1 << (slot % 64) == 0);
        names.clear();
        names.resize(choices.len(), Changes::default());
        for &(i, slot, kind) in &*loose {
            seen[i * words + slot / 64] |= 1 << (slot % 64);
            // If the class does not need the member, it is also fine without it.
            let is_needed = choices[i].needed[slot / 64] & 1 << (slot % 64) != 0;
            let is_possible = fits[i].1 && choices[i].kinds[slot].1 & kind != 0;
            fits[i] = (fits[i].0 && !is_needed, is_possible);
            names[i] = names[i].and(Changes { all: 1, needed: is_needed as usize });
        }
        look
    }

    /// One of the members has told which class the object is for. `is_first` if this is not the
    /// second try.
    fn class_told(
        &mut self,
        start: usize,
        several: &Several,
        want: Want,
        (told, is_first): (Told, bool),
        ahead: &mut dyn Ahead,
    ) -> Result<Want> {
        let tag = match told {
            // It can only be that one.
            Ok(_) if !is_first => return unfit(want),
            Ok(class) => {
                let place = start..ahead.place();
                // There is no other object like the whole document.
                if start > 0 && place.len() <= Tagged::LONGEST {
                    let tagged = &mut self.choosing.get_or_insert_default().tagged;
                    if tagged.len() < Tagged::MOST {
                        tagged.push(Tagged { want, place, class });
                    }
                }
                return Ok(class);
            }
            Err(tag) => tag,
        };
        // It is for none of the classes, so it can only be a dict.
        let failed = self.choosing.as_ref().map(|choosing| &choosing.failed);
        let has_failed = |dict: Want| failed.is_some_and(|all| all.contains(&(start, dict.node())));
        let mut kinds = 0;
        ahead.go_into(start);
        while let Some((_, value)) = ahead.member() {
            kinds |= kind_of(value);
        }
        let is_right = |&(dict, takes): &(Want, u8)| kinds & !takes == 0 && !has_failed(dict);
        let dict = several.other.filter(is_right).map(|(dict, _)| dict);
        dict.ok_or_else(|| Problem::NoneFits(want, Some(tag)).into())
    }

    /// Finds out which class the object is for that starts at this place.
    fn class_of(
        &mut self,
        start: usize,
        several: &Several,
        want: Want,
        was: Option<Want>,
        ahead: &mut dyn Ahead,
    ) -> Result<Want> {
        if self.plan.mode == Mode::Loose {
            return self.best_class_of(start, several, want, was, ahead);
        }
        let place = (start, want.node());
        if let Some(was) = was {
            let choosing = &mut **self.choosing.get_or_insert_default();
            choosing.failed.insert((start, was.node()));
            choosing.news.push(start);
            choosing.settled.remove(&place);
        }
        if let Some(choosing) = &mut self.choosing {
            while choosing.unsure.pop_if(|(at, _)| *at >= start).is_some() {}
            if let Some((class, _)) = choosing.settled.get(&place) {
                return Ok(*class);
            }
        }
        if let Some((told, _)) = self.told(several, ahead)? {
            return self.class_told(start, several, want, (told, was.is_none()), ahead);
        }
        ahead.go_into(start);
        let look = self.look_over(several, None, ahead);
        let (plan, is_careful) = (self.plan, self.plan.mode == Mode::Careful);
        let Choosing { room, failed, inside, news, contests, unsure, .. } =
            &mut **self.choosing.get_or_insert_default();
        let Room { seen, fits, names } = room;
        let is_left = |class: Want| failed.is_empty() || !failed.contains(&(start, class.node()));
        let dict = several.other.filter(|&(dict, _)| is_left(dict));
        let choices = several.choices.iter().enumerate();
        let count = |i: usize| count_of(&seen[i * several.words..][..several.words]);
        // Those in another style are only a reason to doubt.
        let right = |i: usize| count(i) - names[i].all as u32;
        let is_exact = |&(i, choice): &(usize, &Choice)| {
            let seen = &seen[i * several.words..][..several.words];
            fits[i].0 && has_all(seen, &choice.needed) && is_left(choice.want)
        };
        // As it is, the object could be for these.
        let exact = || choices.clone().filter(is_exact).map(|(i, _)| i);
        let all = |i: usize| (i, count(i));
        let first = exact().map(|i| (i, right(i))).max_by_key(|&(_, count)| count);
        let is_unsure = first.is_some_and(|first| match is_careful {
            true => several.is_unsure(seen, first, (0..several.choices.len()).map(all)),
            false => several.is_unsure(seen, first, exact().map(all)),
        });
        let (mut most, mut looked) = (0, Vec::new());
        if is_unsure {
            // What is inside of the members counts as well.
            let all: Vec<_> =
                if is_careful { (0..several.choices.len()).collect() } else { exact().collect() };
            let wants: Vec<_> = all.iter().map(|&i| several.choices[i].want).collect();
            let (right, others) = inside.look(plan, ahead, failed, start, &wants);
            most = others.iter().map(|known| known.names).max().unwrap_or(0);
            looked = all.into_iter().zip(right.iter().copied()).collect();
            if exact().nth(1).is_some() {
                let (place, known) = (start..ahead.place(), news.len());
                let (want, before) = (want.node(), Changes::default());
                Contest { place, want, known, before, is_sound: false }.begin(contests);
            }
        } else if is_careful {
            most = (0..several.choices.len()).map(count).max().unwrap_or(0);
        }
        // The best one knows the most of the object, and has as few other members as possible.
        let known = |i: usize| match looked.binary_search_by_key(&i, |(at, _)| *at) {
            Ok(at) => looked[at].1,
            // None of them keeps other members, so nobody is better at that.
            Err(_) => Known::new(&several.choices[i].members, right(i), true),
        };
        let rank = |&i: &usize| (known(i).rank(), Reverse(i));
        let takes_all = dict.is_some_and(|(_, takes)| look.kinds & !takes == 0);
        // But a class that knows nothing of it is no better than a dict, where nothing gets lost.
        let is_worth_it = |&best: &usize| known(best).names > 0 || look.count == 0 || !takes_all;
        let best = exact().max_by_key(rank).filter(is_worth_it);
        // Another class could know more of the members, only that not all about them is as it
        // should be. But if nothing gets lost, then the object stays what it is, and this is only
        // clear in the end.
        let is_doubtful = |best| match best {
            Some(best) => known(best).names < most,
            None => dict.is_some_and(|(dict, _)| plan.has_names(dict)),
        };
        if is_careful && is_doubtful(best) {
            unsure.push((start, want.node()));
        }
        let best = best.map(|best| several.choices[best].want);
        if let Some(found) = best.or(dict.map(|(dict, _)| dict)) {
            return Ok(found);
        }
        // If nothing fits, the error is about the class that comes closest, but only the first
        // time.
        let near = |best, (i, choice): (usize, &Choice)| nearest(best, count(i), choice.want);
        let closest = choices.clone().fold((0, None), near).1.or(several.only());
        closest.filter(|_| was.is_none()).ok_or_else(|| Problem::NoneFits(want, None).into())
    }

    /// The same with `repair=True`, where several classes could take the object, see `Trial`.
    fn best_class_of(
        &mut self,
        start: usize,
        several: &Several,
        want: Want,
        was: Option<Want>,
        ahead: &mut dyn Ahead,
    ) -> Result<Want> {
        if let Some(next) = self.next_class(start, want, was) {
            return Ok(next);
        }
        let told = self.told(several, ahead)?;
        ahead.go_into(start);
        let only = told.as_ref().and_then(|(told, _)| several.place(*told.as_ref().ok()?));
        let (look, plan) = (self.look_over(several, only, ahead), self.plan);
        // If a member tells which class it is, then this is the same with and without changes. But
        // pydantic also takes some values that are written in another way.
        let is_told = told.as_ref().is_some_and(|(_, is_exact)| *is_exact);
        if was.is_none()
            && (several.is_asked() || !is_told && self.can_be_fine(several, &look))
            && self.is_fine((start, ahead.place()), several, want)?
        {
            return Ok(Want::READY);
        }
        let Choosing { room, failed, inside, news, contests, .. } =
            &mut **self.choosing.get_or_insert_default();
        let Room { seen, fits, names } = room;
        let is_left = |class: Want| !failed.contains(&(start, class.node()));
        let wants_list = several.wants_list();
        // What has to be changed in any case if it is for this class.
        let candidate = |i: usize| {
            let (seen, choice) = (&seen[i * several.words..][..several.words], &several.choices[i]);
            let missing = seen.iter().zip(&choice.needed).map(|(seen, bits)| bits & !seen);
            let missing = missing.map(|bits| bits.count_ones() as usize).sum::<usize>();
            let changes = names[i].and(Changes { all: missing, needed: missing });
            Candidate { class: choice.want, changes, ..Candidate::default() }
        };
        let unchanged = |class: Want| Candidate { class, ..Candidate::default() };
        let unchanged_dict = |dict: Want| Candidate { is_dict: true, ..unchanged(dict) };
        let dict = several.other.filter(|&(dict, _)| is_left(dict));
        let takes_all = dict.is_some_and(|(_, takes)| look.kinds & !takes == 0);
        let dict = dict.map(|(dict, _)| dict);
        if let Some((told, is_exact)) = told {
            // One of the members tells which class it is, and then it can only be that one. But if
            // this was written in another way, it can also be a dict. And pydantic may see all of
            // it in another way.
            let dict = dict.filter(|_| !is_exact || several.is_asked());
            let class = told.as_ref().ok().filter(|class| is_left(**class));
            let class =
                class.map(|&class| several.place(class).map_or(unchanged(class), candidate));
            let has_more = class.is_some() && dict.is_some();
            let best: Vec<_> =
                class.into_iter().chain(dict.filter(|_| takes_all).map(unchanged_dict)).collect();
            if best.is_empty() {
                let place = (start, ahead.place());
                if let Some(dict) = dict
                    && self.is_taken_for(place, several, dict)?
                {
                    // A dict of pydantic also takes some values that are written in another way.
                    // Then there is nothing wrong with the tag, only with something else.
                    return Ok(self.begin(place, want, vec![unchanged_dict(dict)], true));
                }
                told.map_err(|tag| Problem::NoneFits(want, Some(tag)))?;
                return unfit(want);
            }
            return Ok(self.begin((start, ahead.place()), want, best, has_more));
        }
        // Is this object only there for the one value in it?
        let around = several.around.filter(|(_, bracket)| {
            look.count == 1 && seen.iter().all(|bits| *bits == 0) && look.first == Some(*bracket)
        });
        // If nobody knows anything of that value either, then it is no better than the object
        // itself, but it can be the only way. Nobody looks into a string here.
        let is_easy = |choice: &Choice| {
            let needs_nothing = choice.at_least.iter().all(|bits| *bits == 0);
            needs_nothing && !plan.node(choice.want).object.refuses() && is_left(choice.want)
        };
        // Next to a dict, this one name can also be data. So it has to be something that the dict
        // does not take, and that a class knows.
        let has_dict = several.other.is_some();
        let around = around.filter(|_| {
            wants_list
                || !has_dict && look.kinds & OBJECT == 0
                || !has_dict && !several.choices.iter().any(is_easy)
                || !takes_all
                    && inside.names_for(plan, ahead, (start, true), &[want], false).0[0].names > 0
        });
        let around = around.and_then(|(inside, _)| inside);
        let is_around = around.is_some();
        let (mut ranked, mut closest) = (Vec::new(), (0, None));
        for (i, choice) in several.choices.iter().enumerate() {
            let seen = &seen[i * several.words..][..several.words];
            let count = count_of(seen);
            let keeps_all = look.count == 0 || plan.node(choice.want).object.keeps_all();
            let known = |names: u32| Known::new(&choice.members, names, keeps_all);
            let lost = known(count).lost;
            // A class that needs nothing is fine with any object. But if this one is only there for
            // the value in it, or for a list with nothing else in it, then it is not for a class
            // that knows nothing of it.
            let is_nothing = wants_list && lost > 0;
            let is_fine = has_all(seen, &choice.at_least) && !is_around && !is_nothing;
            if is_fine && is_left(choice.want) {
                let (fits, is_possible) = fits[i];
                let is_exact = fits && has_all(seen, &choice.needed);
                let usual = known(count - (names[i].all - names[i].needed) as u32);
                let rank: Rank = (is_possible, count, Reverse(lost), is_exact, usual.rank());
                ranked.push((rank, i));
            }
            closest = nearest(closest, count, choice.want);
        }
        let first = ranked.iter().map(|&(rank, i)| (rank.0, rank.1, i)).max();
        // The values of a dict can also be classes, and then something in them can get lost.
        let has_names = dict.is_some_and(|dict| plan.has_names(dict));
        let is_unsure = has_names
            || first.is_some_and(|(is_possible, count, first)| {
                let others = ranked.iter().filter(|(rank, _)| rank.0 == is_possible);
                several.is_unsure(seen, (first, count), others.map(|&(rank, i)| (i, rank.1)))
                    || several.is_deep && names.iter().any(|names| names.all > 0)
            });
        let (mut vague, mut of_dict) = (vec![0; several.choices.len()], None);
        if is_unsure {
            // What is inside of the members counts as well.
            let wants = ranked.iter().map(|&(_, i)| several.choices[i].want);
            let wants: Vec<_> = wants.chain(dict.filter(|_| has_names)).collect();
            let (usual, all) = inside.look(plan, ahead, failed, start, &wants);
            of_dict = all.get(ranked.len()).map(|all| (all.names, Reverse(all.lost)));
            for ((rank, i), (usual, all)) in ranked.iter_mut().zip(usual.iter().zip(all)) {
                rank.0 &= !all.is_wrong;
                (rank.1, rank.2, rank.4) = (all.names, Reverse(all.lost), usual.rank());
                vague[*i] = all.vague;
            }
        }
        ranked.sort_by_key(|&(rank, _)| Reverse(rank));
        if is_unsure && ranked.len() + dict.is_some() as usize > 1 {
            let (place, known) = (start..ahead.place(), news.len());
            let (want, before) = (want.node(), self.changes.get());
            Contest { place, want, known, before, is_sound: false }.begin(contests);
        }
        // Those that know most of the members come first, so nothing gets lost.
        let first = ranked.first().map(|(rank, _)| (rank.0, rank.1, rank.2));
        let is_first = |(rank, _): &&(Rank, usize)| Some((rank.0, rank.1, rank.2)) == first;
        let candidate = |i: usize| Candidate { vague: vague[i], ..candidate(i) };
        let mut best: Vec<_> =
            ranked.iter().take_while(is_first).map(|&(_, i)| candidate(i)).collect();
        if let Some(inside) = around.filter(|&inside| is_left(inside)) {
            // If a list is wanted, there is no other way to see this. And a class that needs
            // nothing would also be fine with the object as it is.
            let is_optional = !wants_list && several.needs_nothing();
            let changes = Changes { all: 1, needed: !is_optional as usize };
            best = vec![Candidate { changes, is_optional, ..unchanged(inside) }];
        } else if let Some(dict) = dict {
            if look.count > 0 && first.is_some_and(|(_, known, _)| known == 0) {
                // A class that knows nothing of it is no better than a dict, where nothing gets
                // lost.
                best.clear();
            }
            // Which class would it be without any changes? The dict comes after that one, but only
            // if the class knows something of it.
            let usual = ranked.iter().filter(|(rank, _)| rank.3);
            let usual = usual.max_by_key(|&&(rank, i)| (rank.4, Reverse(i)));
            let knows_nothing = usual.is_some_and(|(rank, _)| rank.4.1 == 0) && look.count > 0;
            let first = first.map(|(_, known, lost)| (known, lost));
            let takes_all = takes_all && of_dict.is_none_or(|of_dict| Some(of_dict) >= first);
            if best.is_empty() || takes_all && knows_nothing {
                best.insert(0, unchanged_dict(dict));
            } else if takes_all && usual.is_none_or(|usual| is_first(&usual)) {
                best.push(Candidate { vague: 1, ..unchanged_dict(dict) });
            }
        }
        if best.is_empty() && was.is_none() && !is_around {
            // Nothing fits. The error is about the class that comes closest, but once is enough.
            let only = several.only().filter(|_| !wants_list);
            let closest = closest.1.or(only).and_then(|class| several.place(class));
            best.extend(closest.map(candidate));
        }
        if best.is_empty() {
            return match wants_list {
                true => unfit(want),
                false => Err(Problem::NoneFits(want, None).into()),
            };
        }
        // Pydantic also has to agree if this is the last one that is left.
        Ok(self.begin((start, ahead.place()), want, best, several.is_choice()))
    }

    /// Could it be that nothing in this object has to be changed? This is only what there is to see
    /// from the outside.
    fn can_be_fine(&self, several: &Several, look: &Look) -> bool {
        let Some(choosing) = &self.choosing else { return false };
        let is_exact = |(i, choice): (usize, &Choice)| {
            let Room { seen, fits, .. } = &choosing.room;
            fits[i].0 && has_all(&seen[i * several.words..][..several.words], &choice.needed)
        };
        let takes_all = several.other.is_some_and(|(_, takes)| look.kinds & !takes == 0);
        takes_all || several.choices.iter().enumerate().any(is_exact)
    }

    /// What is fine as it is stays that. So before an object is read as one of several classes,
    /// this finds out what it is without any changes. If it is fine, then it only has to be stepped
    /// over.
    fn is_fine(
        &mut self,
        (start, last): (usize, usize),
        several: &Several,
        want: Want,
    ) -> Result<bool> {
        let judge = several.judge.as_ref().filter(|_| several.is_choice());
        let Some(judge) = judge else { return Ok(false) };
        let (choosing, place) =
            (&mut **self.choosing.get_or_insert_default(), (start, want.node()));
        let has_time = choosing.asked / Choosing::MOST_ASKED <= self.text.len();
        // Once is enough.
        if !has_time || choosing.failed.contains(&place) {
            return Ok(false);
        }
        let value = judge.bind(self.py).call1((self.text_of(start, last),)).map_err(user)?;
        let choosing = &mut **self.choosing.get_or_insert_default();
        if value.is(&*PyNotImplemented::get(self.py)) {
            choosing.asked += last - start;
            choosing.failed.insert(place);
            return Ok(false);
        }
        // Nobody knows which class this is.
        (choosing.ready, choosing.chosen) = (Some(value.unbind()), None);
        if several.wants_list() {
            // See `decide_on`.
            self.changed();
        }
        Ok(true)
    }

    /// The object that starts at the first place, if the last one of its members ends at the second
    /// one.
    fn text_of(&self, start: usize, last: usize) -> Bound<'py, PyBytes> {
        let rest = self.text.get(last..).unwrap_or_default();
        let spaces = rest.iter().take_while(|byte| byte.is_ascii_whitespace()).count();
        PyBytes::new(self.py, self.text.get(start..last + spaces + 1).unwrap_or_default())
    }

    /// The object at this place, if it has not ended yet. Everything inside of it was read in vain.
    fn trial_at(&mut self, start: usize) -> Option<&mut Trial> {
        let trials = &mut self.choosing.as_mut()?.trials;
        while trials.pop_if(|trial| trial.start > start).is_some() {}
        trials.last_mut().filter(|trial| trial.start == start)
    }

    /// Goes on with an object that was read already. There is nothing if nobody knows yet what to
    /// do with it, or if nothing of what was tried fits.
    fn next_class(&mut self, start: usize, want: Want, was: Option<Want>) -> Option<Want> {
        let Some(was) = was else {
            let decided = &self.choosing.get_or_insert_default().decided;
            let &(now, last) = decided.get(&(start, want.node()))?;
            return Some(self.begin((start, last), want, vec![now], false));
        };
        let trial = self.trial_at(start);
        let is_judged = trial.is_some_and(|trial| std::mem::take(&mut trial.is_judged));
        let choosing = &mut **self.choosing.get_or_insert_default();
        if !is_judged && choosing.failed.insert((start, was.node())) {
            choosing.news.push(start);
        }
        // There are none without `repair=True`, because then nothing can be better than what fits.
        let trial = choosing.trials.last_mut()?;
        choosing.optional.truncate(trial.optional);
        if trial.best.is_some() {
            choosing.again += trial.last - trial.start;
            if choosing.again / Choosing::MOST_AGAIN > self.text.len() {
                // There is no time for more.
                trial.others.clear();
            }
        }
        self.changes.set(trial.before);
        if trial.best.is_none() && trial.others.iter().any(|other| other.vague > 0) {
            // It was only as good as this one, which does not fit. So now there could be better
            // ones.
            trial.others.clear();
        }
        let next = trial.others.pop().or_else(|| trial.best.take().map(|(best, ..)| best));
        let Some(next) = next else {
            choosing.trials.pop();
            return None;
        };
        trial.now = next;
        self.changes.set(trial.before.and(next.changes));
        Some(next.class)
    }

    /// An object is going to be read as the first one of these. Its place goes to the end of its
    /// last member. If it `has_more`, there are others that could be tried if none of these fits.
    fn begin(
        &mut self,
        (start, last): (usize, usize),
        want: Want,
        mut best: Vec<Candidate>,
        has_more: bool,
    ) -> Want {
        let has_time = self.has_time();
        let Choosing { trials, optional, .. } = &mut **self.choosing.get_or_insert_default();
        if !has_time {
            best.truncate(1);
        }
        best.reverse();
        let now = best.pop().expect("there is at least one");
        let before = self.changes.get();
        self.changes.set(before.and(now.changes));
        trials.push(Trial {
            start,
            last,
            want,
            before,
            optional: optional.len(),
            now,
            is_judged: false,
            is_compared: !best.is_empty(),
            is_open: has_more || trials.last().is_some_and(|trial| trial.is_open),
            is_checked: has_more,
            others: best,
            best: None,
        });
        now.class
    }

    /// Is there time to read something again, only to find out what is best?
    fn has_time(&self) -> bool {
        let again = self.choosing.as_ref().map_or(0, |choosing| choosing.again);
        again / Choosing::MOST_AGAIN <= self.text.len()
    }

    fn several(&self, want: Want) -> Option<&'p Several> {
        match &self.plan.node(want).object {
            Object::Several(several) => Some(several),
            _ => None,
        }
    }

    /// All members of an object are there. Returns the object if nothing has to be made of them any
    /// more.
    #[inline(always)]
    fn ends(&mut self, want: Want) -> Result<Value<'py>> {
        if self.plan.mode == Mode::Loose { self.compare(None, want) } else { Ok(None) }
    }

    /// This is what has been made of them.
    #[inline(always)]
    fn made(&mut self, value: Value<'py>, want: Want) -> Result<Value<'py>> {
        match value {
            Some(value) if self.plan.mode == Mode::Loose => self.compare(Some(value), want),
            _ => Ok(value),
        }
    }

    /// Compares an object with what it was as other classes. If something had to be changed for
    /// this one, the next one could be better. In the end, returns the best one.
    ///
    /// This is called twice for each object: before there is a value, because nothing has to be
    /// made of it if it is not the best one, and then with the value.
    #[inline(never)]
    fn compare(&mut self, value: Value<'py>, want: Want) -> Result<Value<'py>> {
        let trials = self.choosing.as_ref().map_or(&[][..], |choosing| &choosing.trials);
        // Those that can only be for one thing are not in there.
        let Some(trial) = trials.last().filter(|trial| trial.now.class.node() == want.node())
        else {
            return Ok(value);
        };
        let mut changes = self.changes.get().since(trial.before);
        if trial.now.is_optional {
            changes.needed = 0;
        }
        let is_worse = trial.is_worse(changes);
        self.changes.set(trial.before.and(changes));
        if !is_worse && let Some(value) = &value {
            self.has_to_be_taken(value, want)?;
        }
        let Some(trial) = self.choosing.as_mut().and_then(|choosing| choosing.trials.last_mut())
        else {
            return Ok(value);
        };
        let is_open = value.is_some() && trial.could_be_better(changes);
        if is_worse && !trial.others.is_empty() || is_open {
            if let Some(value) = value.filter(|_| !is_worse) {
                trial.best = Some((trial.now, changes, value.unbind()));
            }
            trial.is_judged = true;
            return Err(Problem::Worse(want).into());
        }
        if is_worse && let Some((best, fewest, object)) = trial.best.take() {
            trial.now = best;
            self.changes.set(trial.before.and(fewest));
            return self.decide_on(object.into_bound(self.py));
        }
        match value {
            Some(value) => self.decide_on(value),
            None => Ok(None),
        }
    }

    /// A member with a name in another style comes next. If it does not have to be there, then
    /// nothing that is changed in it is needed.
    fn begins_loosely(&mut self, object: Want, member: Want) {
        let is_optional = !self.plan.node(object).needs(member);
        let needed = is_optional.then(|| self.changes.get().needed);
        self.choosing.get_or_insert_default().optional.push(needed);
    }

    /// This is the end of it.
    #[cold]
    #[inline(never)]
    fn ends_loosely(&mut self) {
        let before = self.choosing.as_mut().and_then(|choosing| choosing.optional.pop());
        if let Some(needed) = before.flatten() {
            self.changes.set(Changes { needed, ..self.changes.get() });
        }
    }

    /// It is clear now what the innermost object is.
    fn decide_on(&mut self, value: Bound<'py, PyAny>) -> Result<Value<'py>> {
        if let Some(choosing) = &mut self.choosing
            && let Some(trial) = choosing.trials.pop()
        {
            if choosing.trials.last().is_none_or(|around| !around.is_open) {
                choosing.decided.clear();
            } else if trial.is_compared {
                let place = (trial.start, trial.want.node());
                choosing.decided.insert(place, (trial.now, trial.last));
            }
            choosing.chosen = Some(trial.now.class);
            if self.several(trial.want).is_some_and(Several::wants_list) {
                // This is the same for all classes that it could be for, but not for what is around
                // it.
                self.changed();
            }
        }
        Ok(Some(value))
    }

    /// Pydantic decides about these classes in the end. Would it take the object for this one if
    /// nothing in it is changed?
    fn is_taken_for(
        &mut self,
        (start, last): (usize, usize),
        several: &Several,
        class: Want,
    ) -> Result<bool> {
        let Some((function, _)) = several.asked.as_ref().filter(|_| self.has_time()) else {
            return Ok(false);
        };
        self.choosing.get_or_insert_default().again += last - start;
        let question = (self.text_of(start, last), self.plan.number_of(class));
        let answer = function.bind(self.py).call1(question);
        match answer.and_then(|answer| answer.is_truthy()).map_err(user) {
            Err(error) if self.is_unfit(&error) => Ok(false),
            answer => answer,
        }
    }

    /// What is inside of an object has told which class it is for. But if some of that did not fit
    /// after all, and was read as something else, then another class can be better.
    fn is_still_best(
        &mut self,
        start: usize,
        want: Want,
        now: Want,
        ahead: &mut dyn Ahead,
    ) -> Result<()> {
        let (has_time, several) = (self.has_time(), self.several(want));
        let (Some(choosing), Some(several)) = (&mut self.choosing, several) else { return Ok(()) };
        let Choosing { contests, news, chosen, decided, .. } = &mut **choosing;
        while contests.pop_if(|last| last.place.start > start).is_some() {}
        let Some(contest) = contests.pop_if(|last| last.is_for(start, want)) else {
            return Ok(());
        };
        let is_new = has_time && news[contest.known..].iter().any(|&at| at > start);
        let now = if self.plan.mode == Mode::Loose { chosen.take() } else { Some(now) };
        let Some(now) = now.filter(|_| is_new) else { return Ok(()) };
        // Which one would it be if it was only read now?
        let place = (start, want.node());
        let known = decided.remove(&place);
        let changes = self.changes.replace(contest.before);
        let best = self.class_of(start, several, want, None, ahead)?;
        let Some(choosing) = &mut self.choosing else { return Ok(()) };
        // If there is more than one class left, there is a new contest for this object now.
        let again = choosing.contests.pop_if(|last| last.is_for(start, want));
        // Those that are just as good as this one could need fewer changes.
        let so_far = changes.since(contest.before);
        let is_open = choosing.trials.last().is_some_and(|trial| trial.could_be_better(so_far));
        if best.node() == now.node() && !is_open {
            // It stays what it is.
            choosing.trials.pop();
            choosing.decided.extend(known.map(|known| (place, known)));
            self.changes.set(changes);
            return Ok(());
        }
        choosing.again += contest.place.len();
        choosing.better = Some(best);
        choosing.contests.extend(again.map(|again| Contest { is_sound: true, ..again }));
        Err(Problem::Beaten(want).into())
    }

    /// With `repair=True`, before anything is changed: this is the end of an object that was read
    /// as one of several classes. Does another one know more names than those that are left of it?
    fn is_too_little_left(
        &mut self,
        start: usize,
        want: Want,
        now: Want,
        ahead: &mut dyn Ahead,
    ) -> Result<bool> {
        let (plan, several) = (self.plan, self.several(want));
        let (Some(choosing), Some(several)) = (&mut self.choosing, several) else {
            return Ok(false);
        };
        let Choosing { inside, unsure, became, .. } = &mut **choosing;
        while unsure.pop_if(|(at, _)| *at > start).is_some() {}
        if unsure.pop_if(|last| *last == (start, want.node())).is_none() {
            return Ok(false);
        }
        let classes: Vec<_> = several.choices.iter().map(|choice| choice.want).collect();
        let mut losses = Losses::new(plan, self.text, inside, ahead, became);
        let is_worse = losses.is_worse(start, now, &classes)?;
        if unsure.is_empty() {
            became.clear();
        }
        Ok(is_worse)
    }

    /// This is what has become of the innermost object as this class, with some changes. If
    /// pydantic decides in the end, it could still take it for something else. Then a name that is
    /// right for the class could be wrong there.
    fn has_to_be_taken(&mut self, value: &Bound<'py, PyAny>, class: Want) -> Result<()> {
        let (has_time, plan) = (self.has_time(), self.plan);
        let Some(choosing) = &mut self.choosing else { return Ok(()) };
        let Some(trial) = choosing.trials.last_mut() else { return Ok(()) };
        let Object::Several(several) = &plan.node(trial.want).object else { return Ok(()) };
        let Some((_, function)) = &several.asked else { return Ok(()) };
        if !trial.is_checked {
            return Ok(());
        }
        if !has_time {
            // It could be something else then, so this is better than a guess.
            return Err(Problem::Unasked(class).into());
        }
        choosing.again += trial.last - trial.start;
        let answer = function.bind(self.py).call1((value, plan.number_of(class)));
        match answer.and_then(|answer| answer.is_truthy()).map_err(user)? {
            true => Ok(()),
            false => Err(Problem::Refused(class).into()),
        }
    }

    /// A list of models of pydantic. The items are only what they are made of.
    #[inline(never)]
    fn models(
        &self,
        items: impl ExactSizeIterator<Item = Value<'py>>,
        [make, make_all]: [&Py<PyAny>; 2],
        then: Option<&Py<PyAny>>,
    ) -> Result<Value<'py>> {
        /// It takes some time to begin with a list. With fewer models, that is not worth it.
        const MANY: usize = 8;
        let py = self.py;
        let models = if items.len() < MANY {
            let (make, mut problem) = (make.bind(py), None);
            let model =
                |parts: Value<'py>| call(make, parts).map_err(|error| problem = Some(error)).ok();
            let models = PyList::new(py, items.map(model))?;
            match problem {
                Some(problem) => return Err(problem),
                None => models.into_any(),
            }
        } else {
            call(make_all.bind(py), PyList::new(py, items)?)?
        };
        match then {
            Some(then) => call(then.bind(py), models).map(Some),
            None => Ok(Some(models)),
        }
    }

    /// A list where each item has a type of its own.
    fn row(
        &self,
        items: impl ExactSizeIterator<Item = Value<'py>>,
        needed: usize,
        class: Option<&Py<PyAny>>,
        want: Want,
    ) -> Result<Value<'py>> {
        if items.len() < needed {
            return Err(Problem::Length(want, Some(items.len())).into());
        }
        let row = PyTuple::new(self.py, items)?;
        match class {
            Some(class) => class.bind(self.py).call1(row).map(Some).map_err(user),
            None => Ok(Some(row.into_any())),
        }
    }

    /// What the first one of these ways makes of its value, if there is one that fits.
    #[inline]
    fn first_of<'a>(
        &self,
        ways: impl Iterator<Item = (&'a Way, &'a Bound<'py, PyAny>, Option<&'a str>)>,
    ) -> Result<Value<'py>>
    where
        'py: 'a,
    {
        let mut last = None;
        for (way, value, digits) in ways {
            match self.convert(way, value, digits) {
                Ok(None) => {}
                Ok(value) => return Ok(value),
                Err(problem) => match *problem {
                    // If this was JSON in a string, then it is clear what it should be.
                    Problem::User(error)
                        if is_about_value(self.py, &error)
                            && !error.is_instance_of::<ValidationError>(self.py) =>
                    {
                        last = Some(error);
                    }
                    problem => return Err(problem.into()),
                },
            }
        }
        last.map_or(Ok(None), |error| Err(user(error)))
    }

    /// Changes the names of a dict.
    fn renamed(&self, dict: &Bound<'py, PyDict>, want: Want) -> Result<Bound<'py, PyDict>> {
        let new = PyDict::new(self.py);
        for (name, value) in dict {
            new.set_item(self.name_as(&name, want)?, value)?;
        }
        Ok(new)
    }

    /// In JSON, all names are strings, but in Python they can also be numbers and so on. What the
    /// type says by itself comes first, because that is no change.
    fn name_as(&self, name: &Bound<'py, PyAny>, want: Want) -> Result<Bound<'py, PyAny>> {
        let node = self.plan.node(want);
        let (as_text, others) = node.string.parts();
        let problem = match self.convert(as_text, name, None) {
            Ok(Some(name)) => return Ok(name),
            Ok(None) => None,
            Err(problem) if self.is_unfit(&problem) => Some(problem),
            Err(problem) => return Err(problem),
        };
        let text = name.cast::<PyString>().map_err(PyErr::from)?.to_str()?;
        let unfit = || Problem::Key(want, format!("{text:?}")).into();
        let (way, value) = match text {
            "true" | "false" => {
                (&node.boolean, PyBool::new(self.py, text == "true").to_owned().into_any())
            }
            _ if !times::is_number(text) => (&Way::Never, name.clone()),
            _ if text.contains(['.', 'e', 'E']) => {
                (&node.float, self.py.get_type::<PyFloat>().call1((text,))?)
            }
            _ => (&node.whole, self.py.get_type::<PyInt>().call1((text,))?),
        };
        let (as_number, more) = way.parts();
        let ways = others.iter().map(|way| (way, name, None));
        let ways = [(as_number, &value, Some(text))].into_iter().chain(ways);
        let found = self.first_of(ways.chain(more.iter().map(|way| (way, &value, Some(text)))))?;
        found.ok_or_else(|| problem.unwrap_or_else(unfit))
    }
}

/// What there is to see in an object before it is read.
#[derive(Default)]
struct Look {
    count: usize,
    /// Which kinds of values there are, one bit for each.
    kinds: u8,
    /// What the value of the first member starts with.
    first: Option<u8>,
}

/// The class that one of the members tells, or the name and the text of a value that is for none of
/// them.
type Told = std::result::Result<Want, (String, String)>;

/// What the value of such a member says, and if it is exactly one of the known ones.
fn told_by(py: Python<'_>, several: &Several, name: &[u8], written: &[u8]) -> Result<(Told, bool)> {
    let value = without_escapes(written);
    let classes = several.tag.as_ref().map(|(_, classes)| classes);
    let find = |value: &[u8]| classes?.find_exact(value);
    let mut class = find(&value);
    let is_exact = class.is_some();
    if let (None, Some(which)) = (class, &several.which) {
        let found = call(which.bind(py), PyBytes::new(py, written))?;
        let found = found.cast::<PyString>().ok().map(|found| found.to_str());
        class = find(found.transpose()?.unwrap_or_default().as_bytes());
    }
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    Ok((class.ok_or_else(|| (text(name), text(&value))), is_exact))
}

pub(crate) fn count_of(seen: &[u64]) -> u32 {
    seen.iter().map(|word| word.count_ones()).sum()
}

/// Are all bits of `needed` there?
fn has_all(seen: &[u64], needed: &[u64]) -> bool {
    seen.iter().zip(needed).all(|(seen, bits)| seen & bits == *bits)
}

/// The class that knows most of the members, if there is only one.
fn nearest(best: (u32, Option<Want>), count: u32, class: Want) -> (u32, Option<Want>) {
    match count.cmp(&best.0) {
        std::cmp::Ordering::Greater => (count, Some(class)),
        std::cmp::Ordering::Equal => (count, None),
        std::cmp::Ordering::Less => best,
    }
}

/// Two of the bits in `Choice::kinds`.
pub(crate) const LIST: u8 = 1 << 5;
pub(crate) const OBJECT: u8 = 1 << 6;

/// Which kind of value this is, as one of the bits in `Choice::kinds`.
pub(crate) fn kind_of(value: &[u8]) -> u8 {
    match value.first() {
        Some(b'n') => 1,
        Some(b't' | b'f') => 1 << 1,
        Some(b'"') => 1 << 4,
        Some(b'[') => LIST,
        Some(b'{') => OBJECT,
        _ if value.iter().any(|byte| matches!(byte, b'.' | b'e' | b'E')) => 1 << 3,
        _ => 1 << 2,
    }
}

/// What a list or an object starts with. It can also be in a string.
fn bracket_of(value: &[u8]) -> Option<u8> {
    let text = match value {
        [b'"', text @ .., b'"'] if mistake(text).is_none() => text.trim_ascii_start(),
        text => text,
    };
    text.first().copied()
}

/// The text of a value as somebody would write it who only uses the escapes that are needed.
pub(crate) fn without_escapes(value: &[u8]) -> Cow<'_, [u8]> {
    if value.first() == Some(&b'"')
        && value.contains(&b'\\')
        && let Ok(text) = boltjson::from_slice::<String>(value)
    {
        return Cow::Owned(format!("\"{text}\"").into_bytes());
    }
    Cow::Borrowed(value)
}

/// Calls something that belongs to the user.
#[inline(always)]
fn call<'py>(
    function: &Bound<'py, PyAny>,
    value: impl IntoPyObject<'py>,
) -> Result<Bound<'py, PyAny>> {
    function.call1((value,)).map_err(user)
}

/// What a member is that is missing, if this is something new each time.
#[inline(always)]
fn new_one<'py>(py: Python<'py>, make: &Py<PyAny>) -> Result<Bound<'py, PyAny>> {
    make.bind(py).call0().map_err(user)
}

/// Is this what Python raises if a value is not right?
pub(crate) fn is_about_value(py: Python<'_>, error: &PyErr) -> bool {
    error.is_instance_of::<PyValueError>(py)
        || error.is_instance_of::<PyTypeError>(py)
        || error.is_instance_of::<PyArithmeticError>(py)
}

impl<'py> Maker for Typed<'py, '_> {
    type Value = Value<'py>;
    type Object = Unfinished<'py>;
    type Name = Option<Py<PyString>>;
    type Model = Model;
    type Kept = Py<PyAny>;
    type Want = Want;
    type Error = Box<Problem>;

    const WIDE: usize = 32;

    #[inline(always)]
    fn null(&mut self, want: Want) -> Result<Value<'py>> {
        if want.has(Want::UNUSED) {
            return Ok(None);
        }
        let none = PyNone::get(self.py).to_owned().into_any();
        if want.has(Want::NULL) {
            return Ok(Some(none));
        }
        if want.has(Want::LEFT_OUT) {
            self.changed();
            return Ok(None);
        }
        self.other(|node| &node.null, none, want)
    }

    #[inline(always)]
    fn boolean(&mut self, value: bool, want: Want) -> Result<Value<'py>> {
        if want.has(Want::UNUSED) {
            return Ok(None);
        }
        let value = PyBool::new(self.py, value).to_owned().into_any();
        if want.has(Want::BOOLEAN) {
            return Ok(Some(value));
        }
        self.other(|node| &node.boolean, value, want)
    }

    #[inline(always)]
    fn whole(&mut self, number: i64, want: Want) -> Result<Value<'py>> {
        if want.has(Want::UNUSED) {
            return Ok(None);
        }
        if want.has(Want::AS_FLOAT) {
            return Ok(Some(PyFloat::new(self.py, number as f64).into_any()));
        }
        let value = PyInt::new(self.py, number).into_any();
        if want.has(Want::WHOLE) {
            return Ok(Some(value));
        }
        self.other(|node| &node.whole, value, want)
    }

    fn large(&mut self, digits: &str, want: Want) -> Result<Value<'py>> {
        if want.has(Want::UNUSED) {
            return Ok(None);
        }
        let value = self.py.get_type::<PyInt>().call1((digits,))?;
        self.other(|node| &node.whole, value, want)
    }

    #[inline(always)]
    fn float(&mut self, number: f64, want: Want) -> Result<Value<'py>> {
        if want.has(Want::UNUSED) {
            return Ok(None);
        }
        let value = PyFloat::new(self.py, number).into_any();
        if want.has(Want::FLOAT) {
            return Ok(Some(value));
        }
        self.other(|node| &node.float, value, want)
    }

    #[inline(always)]
    fn string(&mut self, text: &[u8]) -> Result<Value<'py>> {
        // Python checks if this is UTF-8.
        Ok(Some(PyString::from_bytes(self.py, text)?.into_any()))
    }

    #[inline(never)]
    fn wide(&mut self, text: Wide<'_>) -> Result<Value<'py>> {
        Ok(Some(wide_string(self.py, text)?))
    }

    #[inline(always)]
    fn keep(&mut self, string: &Value<'py>) -> Py<PyAny> {
        match string {
            Some(string) => string.clone().unbind(),
            None => self.py.None(),
        }
    }

    #[inline(always)]
    fn again(&mut self, string: &Py<PyAny>) -> Value<'py> {
        Some(string.bind(self.py).clone())
    }

    #[inline(always)]
    fn list(
        &mut self,
        items: impl ExactSizeIterator<Item = Value<'py>>,
        want: Want,
    ) -> Result<Value<'py>> {
        let py = self.py;
        self.pause.count();
        if want.has(Want::UNUSED) {
            return Ok(None);
        }
        Ok(Some(match &self.plan.node(want).list {
            List::Usual(_, None) => PyList::new(py, items)?.into_any(),
            List::Usual(_, Some(class)) => call(class.bind(py), PyList::new(py, items)?)?,
            List::Models { make, make_all, then, .. } => {
                return self.models(items, [make, make_all], then.as_ref());
            }
            // Something in it can have no hash.
            List::Set(_) => PySet::new(py, items).map_err(user)?.into_any(),
            List::FrozenSet(_) => PyFrozenSet::new(py, items).map_err(user)?.into_any(),
            List::Tuple(_) => PyTuple::new(py, items)?.into_any(),
            List::Row { needed, class, .. } => {
                return self.row(items, *needed, class.as_ref(), want);
            }
            List::Only(_) => {
                let mut items = items;
                return match (items.next(), items.next()) {
                    (Some(Some(value)), None) => {
                        self.changed();
                        Ok(Some(value))
                    }
                    _ => unfit(want),
                };
            }
            // See `of_text`.
            List::Raw { .. } => return Ok(None),
            List::Never => return unfit(want),
        }))
    }

    #[inline(always)]
    fn floats<const N: usize>(&mut self, numbers: [f64; N], want: Want) -> Result<Value<'py>> {
        self.pause.count();
        if want.has(Want::UNUSED) {
            return Ok(None);
        }
        match &self.plan.node(want).list {
            List::Usual(item, None) if item.has(Want::FLOAT) => {
                Ok(Some(PyList::new(self.py, numbers)?.into_any()))
            }
            _ => unfit(want),
        }
    }

    #[inline(always)]
    fn wholes<const N: usize>(&mut self, numbers: [i64; N], want: Want) -> Result<Value<'py>> {
        self.pause.count();
        if want.has(Want::UNUSED) {
            return Ok(None);
        }
        match &self.plan.node(want).list {
            List::Usual(item, None) if item.has(Want::WHOLE) => {
                Ok(Some(PyList::new(self.py, numbers)?.into_any()))
            }
            List::Usual(item, None) if item.has(Want::AS_FLOAT) => {
                let numbers = numbers.map(|number| number as f64);
                Ok(Some(PyList::new(self.py, numbers)?.into_any()))
            }
            _ => unfit(want),
        }
    }

    fn name(&mut self, text: &[u8], often: bool, member: Want) -> Result<Self::Name> {
        if member.has(Want::UNUSED) {
            return Ok(None);
        }
        let mut name = PyString::from_bytes(self.py, text)?;
        if often {
            // Names that Python knows already make it faster to look up a member later.
            name = PyString::intern(self.py, name.to_str()?);
        }
        Ok(Some(name.unbind()))
    }

    #[inline(always)]
    fn object(&mut self, want: Want) -> Result<Unfinished<'py>> {
        self.pause.count();
        if want.has(Want::UNUSED) {
            return Ok(Unfinished::Nothing);
        }
        Ok(match &self.plan.node(want).object {
            Object::Class(class) => Unfinished::Members(Members::new(class.names.len())),
            Object::Pydantic(of) => {
                self.pause.count_four();
                Unfinished::Members(Members::new(of.names.len()))
            }
            Object::Raw { .. } => Unfinished::Nothing,
            _ => Unfinished::Dict(PyDict::new(self.py)),
        })
    }

    #[inline(always)]
    fn empty(&mut self, want: Want) -> Result<Value<'py>> {
        let object = self.object(want)?;
        self.is_empty = true;
        let value = self.finish(object, want);
        self.is_empty = false;
        value
    }

    #[inline(always)]
    fn set(
        &mut self,
        object: &mut Unfinished<'py>,
        name: &Self::Name,
        value: Value<'py>,
        member: Want,
    ) -> Result<()> {
        if member.has(Want::LOOSE) {
            self.ends_loosely();
        }
        match (object, name) {
            (Unfinished::Members(members), Some(name)) if member.slot() == Want::OTHERS => {
                let others = members.others.get_or_insert_with(|| PyDict::new(self.py));
                others.set_item(name, value)?;
            }
            (Unfinished::Members(members), _) => {
                let place = &mut members.all_mut()[member.slot()];
                if member.has(Want::SHARED) && place.is_some() {
                    // Pydantic knows which one of its names counts.
                    return unfit(member);
                }
                *place = value;
            }
            (Unfinished::Dict(dict), Some(name)) => dict.set_item(name, value)?,
            _ => {}
        }
        Ok(())
    }

    #[inline(always)]
    fn replace(
        &mut self,
        object: &mut Unfinished<'py>,
        name: &Self::Name,
        value: Value<'py>,
        member: Want,
    ) -> Result<()> {
        match object {
            Unfinished::Members(members) if member.slot() != Want::OTHERS => {
                members.all_mut()[member.slot()] = value;
                Ok(())
            }
            _ => self.set(object, name, value, member),
        }
    }

    fn get(
        &mut self,
        object: &Unfinished<'py>,
        name: &Self::Name,
        member: Want,
    ) -> Option<Value<'py>> {
        match object {
            Unfinished::Members(members) => members.all().get(member.slot()).cloned(),
            Unfinished::Dict(dict) => dict.get_item(name.as_ref()?).ok()?.map(Some),
            Unfinished::Nothing => None,
        }
    }

    fn count(&mut self, object: &Unfinished<'py>) -> usize {
        match object {
            // Nothing is learned about objects with others, because they are not counted.
            Unfinished::Members(members) => members.all().iter().flatten().count(),
            Unfinished::Dict(dict) => dict.len(),
            Unfinished::Nothing => 0,
        }
    }

    #[inline(always)]
    fn finish(&mut self, object: Unfinished<'py>, want: Want) -> Result<Value<'py>> {
        if matches!(object, Unfinished::Nothing) {
            // Nobody wants it, or see `of_text`.
            return Ok(None);
        }
        if let Some(value) = self.ends(want)? {
            return Ok(Some(value));
        }
        let value = match object {
            Unfinished::Members(members) => match &self.plan.node(want).object {
                Object::Class(class) => self.object_of(class, members, want),
                Object::Pydantic(of) => self.model_of(of, &members, want),
                _ => unfit(want),
            },
            Unfinished::Dict(dict) => self.finish_dict(dict, want),
            Unfinished::Nothing => Ok(None),
        };
        self.made(value?, want)
    }

    fn model(
        &mut self,
        object: Unfinished<'py>,
        change: &[(&Self::Name, Want)],
        want: Want,
    ) -> Model {
        match object {
            Unfinished::Members(members) => {
                let source = |class: &Class, i: usize| {
                    if let Some(place) = change.iter().position(|(_, member)| member.slot() == i) {
                        return Some(Source::Member(place as u16));
                    }
                    let default = class.defaults[i].as_ref();
                    let default = default.filter(|_| !(class.fills && class.only_init[i]));
                    let always = members.all()[i].as_ref().map(Bound::as_unbound).or(default)?;
                    Some(Source::Always(always.clone_ref(self.py)))
                };
                // See `fill_up`.
                let is_known = self.plan.mode != Mode::Careful
                    || !change.is_empty()
                    || members.all().iter().any(|value| value.is_some());
                let (mut sources, mut ready) = (None, None);
                match &self.plan.node(want).object {
                    Object::Class(class) if class.init.is_some() && is_known => {
                        sources = (0..members.count).map(|i| source(class, i)).collect();
                    }
                    Object::Pydantic(of) => ready = self.ready_for(of, &members, change),
                    _ => {}
                }
                let stay = members.all().iter().map(|value| value.clone().map(Bound::unbind));
                let change = change.iter().map(|(_, member)| member.slot() as u16);
                Model::Members { stay: stay.collect(), change: change.collect(), sources, ready }
            }
            // See the other maker.
            Unfinished::Dict(dict) => {
                let shared = if HAS_LOCK { with_shared_names(&dict) } else { None };
                let names = change.iter().filter_map(|(name, _)| name.as_ref());
                Model::Dict {
                    dict: shared.unwrap_or(dict).unbind(),
                    change: names.map(|name| name.clone_ref(self.py)).collect(),
                }
            }
            Unfinished::Nothing => Model::Nothing,
        }
    }

    const AT_ONCE: bool = true;

    #[inline(always)]
    fn at_once(
        &mut self,
        model: &Model,
        values: &[(u32, Value<'py>)],
        want: Want,
    ) -> Result<Value<'py>> {
        if want.has(Want::UNUSED) {
            return Ok(None);
        }
        if let Some(value) = self.ends(want)? {
            return Ok(Some(value));
        }
        self.pause.count();
        let py = self.py;
        let value = match (model, &self.plan.node(want).object) {
            (Model::Members { stay, change, sources, .. }, Object::Class(class)) => {
                let is_left_out = |(_, value): &(u32, Value<'py>)| value.is_none();
                match (sources, &class.init) {
                    // Those that are left out get their default, see `Want::LEFT_OUT`.
                    (Some(sources), Some(init))
                        if self.plan.mode != Mode::Loose || !values.iter().any(is_left_out) =>
                    {
                        let none = PyNone::get(py);
                        let value = |i: usize| match &sources[i] {
                            Source::Always(value) => value.bind_borrowed(py),
                            Source::Member(place) => match &values[*place as usize].1 {
                                Some(value) => value.as_borrowed(),
                                None => none.as_any().as_borrowed(),
                            },
                        };
                        self.new_object(class, init, value).map(Some)
                    }
                    _ => self.one_by_one(stay, change, values, want),
                }
            }
            (Model::Members { stay, change, ready, .. }, Object::Pydantic(of)) => {
                // This is the object, its `__dict__`, a set and a tuple.
                self.pause.count_four();
                match ready {
                    Some(ready) => self.next_model(of, ready, change, values),
                    None => self.one_by_one(stay, change, values, want),
                }
            }
            (Model::Dict { dict, change }, _) => {
                let dict = dict.bind(py).copy()?;
                for (name, (_, value)) in change.iter().zip(values) {
                    dict.set_item(name, value)?;
                }
                self.finish_dict(dict, want)
            }
            _ => Ok(None),
        };
        self.made(value?, want)
    }

    #[inline(always)]
    fn copy(&mut self, model: &Model) -> Result<Unfinished<'py>> {
        self.pause.count();
        Ok(match model {
            Model::Members { stay, .. } => {
                let mut members = Members::new(stay.len());
                for (member, value) in members.all_mut().iter_mut().zip(stay) {
                    *member = value.as_ref().map(|value| value.bind(self.py).clone());
                }
                Unfinished::Members(members)
            }
            Model::Dict { dict, .. } => Unfinished::Dict(dict.bind(self.py).copy()?),
            Model::Nothing => Unfinished::Nothing,
        })
    }

    fn look_up(&mut self, model: &Model, name: &Self::Name, member: Want) -> Option<Value<'py>> {
        match model {
            Model::Members { stay, .. } => {
                let value = stay[member.slot()].as_ref();
                Some(value.map(|value| value.bind(self.py).clone()))
            }
            Model::Dict { dict, .. } => dict.bind(self.py).get_item(name.as_ref()?).ok()?.map(Some),
            Model::Nothing => None,
        }
    }

    #[inline(always)]
    fn nothing(&mut self) -> Value<'py> {
        None
    }

    #[inline(always)]
    fn uses(&self, want: Want) -> bool {
        !want.has(Want::UNUSED)
    }

    #[inline(always)]
    fn packs(&self, want: Want) -> Option<Pack> {
        if want.has(Want::UNUSED) { None } else { self.plan.node(want).pack }
    }

    #[inline(never)]
    fn array(&mut self, numbers: Numbers, shape: &[usize], want: Want) -> Result<Value<'py>> {
        let py = self.py;
        let List::Usual(_, Some(make)) = &self.plan.node(want).list else { return unfit(want) };
        let make = make.bind(py);
        let shape = PyTuple::new(py, shape)?;
        let array = make.call_method1(intern!(py, "empty"), (shape,)).map_err(user)?;
        match numbers {
            Numbers::Double(numbers) => fill(&array, &numbers)?,
            Numbers::Single(numbers) => fill(&array, &numbers)?,
            Numbers::Whole(numbers) => fill(&array, &numbers)?,
            Numbers::Short(numbers) => fill(&array, &numbers)?,
        }
        Ok(Some(make.call_method1(intern!(py, "finished"), (array,)).map_err(user)?))
    }

    #[inline(always)]
    fn is_exact(&self, want: Want) -> bool {
        want.has(Want::EXACT)
    }

    fn digits(&mut self, digits: &str, want: Want) -> Result<Value<'py>> {
        let node = self.plan.node(want);
        let (way, value) = if digits.contains(['.', 'e', 'E']) {
            (&node.float, self.py.get_type::<PyFloat>().call1((digits,))?)
        } else {
            (&node.whole, self.py.get_type::<PyInt>().call1((digits,))?)
        };
        match self.convert(way, &value, Some(digits))? {
            Some(value) => Ok(Some(value)),
            None => unfit(want),
        }
    }

    #[inline(always)]
    fn text(&mut self, string: Value<'py>, want: Want) -> Result<Value<'py>> {
        match string {
            Some(string) if !want.has(Want::STRING) => {
                self.other(|node| &node.string, string, want)
            }
            string => Ok(string),
        }
    }

    #[inline(always)]
    fn opens(&mut self, want: Want, is_object: bool) -> Result<Want> {
        let fits = if is_object { Want::OBJECT } else { Want::LIST };
        if want.has(fits | Want::UNUSED) { Ok(want) } else { unfit(want) }
    }

    const CHOOSES: bool = true;

    #[inline(always)]
    fn is_open(&self, want: Want) -> bool {
        want.has(Want::OBJECT_OPEN)
    }

    #[inline(never)]
    fn known(&mut self, start: usize, want: Want) -> Option<Want> {
        self.begun.set(start);
        let text = self.text.get(start..)?;
        let is_same = |known: &&Tagged| {
            known.want == want
                // The value has to end there as well: 1 is not 10.
                && text.strip_prefix(&self.text[known.place.clone()]).is_some_and(|rest| {
                    matches!(rest.first(), Some(b',' | b'}' | b' ' | b'\n' | b'\r' | b'\t'))
                })
        };
        let choosing = self.choosing.as_mut()?;
        let class = choosing.tagged.iter().find(is_same)?.class;
        choosing.becomes(start, Became::Class(class));
        Some(class)
    }

    fn choose(
        &mut self,
        start: usize,
        want: Want,
        failed: Option<Want>,
        ahead: &mut dyn Ahead,
    ) -> Result<Want> {
        let better = self.choosing.as_mut().and_then(|choosing| choosing.better.take());
        self.begun.set(start);
        if failed.is_some() {
            // What it has been so far does not count any more, so all doubts about that are gone.
            self.doubted.set(self.doubted.get().filter(|&at| at < start));
        }
        if better.is_none() && failed.is_some_and(|class| self.plan.node(class).has_models) {
            // Only pydantic can say that something does not fit one of its models, see
            // `by_pydantic`.
            return unfit(want);
        }
        let want = match &self.plan.node(want).object {
            Object::Several(several) => {
                let class = match better {
                    Some(better) => better,
                    None => self.class_of(start, several, want, failed, ahead)?,
                };
                if let Some(choosing) = &mut self.choosing {
                    choosing.becomes(start, Became::Class(class));
                }
                class
            }
            _ if failed.is_some() => return unfit(want),
            _ => want,
        };
        if self.plan.mode != Mode::Careful {
            return Ok(want);
        }
        let members = match &self.plan.node(want).object {
            Object::Raw { parts, .. } if parts.other.is_none() => Some(&parts.members),
            Object::Names(parts) => Some(&parts.members),
            _ => None,
        };
        if let Some(members) = members.filter(|members| !members.is_empty()) {
            let (mut is_new, mut count) = (true, 0);
            while is_new && let Some((name, _)) = ahead.member() {
                is_new = members.find(name).is_none();
                count += 1;
            }
            if is_new && count > 0 {
                // It could be that the right object is inside of this one.
                self.doubt(want)?;
            }
        }
        Ok(if want.has(Want::UNUSED) { want.looked_at() } else { want })
    }

    fn is_unfit(&self, problem: &Box<Problem>) -> bool {
        match &**problem {
            Problem::Json(_) | Problem::Python(_) => false,
            Problem::User(error) => is_about_value(self.py, error),
            _ => true,
        }
    }

    fn is_vague(&self, problem: &Box<Problem>) -> bool {
        matches!(**problem, Problem::Refused(_))
    }

    fn is_sure(&mut self, start: usize, want: Want) -> bool {
        let is_it = |contest: &Contest| contest.is_sound && contest.is_for(start, want);
        self.choosing.as_ref().is_some_and(|choosing| choosing.contests.iter().any(is_it))
            || self.trial_at(start).is_some_and(|trial| trial.best.is_some())
    }

    #[cold]
    fn gives_up(&mut self, problem: Box<Problem>) -> Box<Problem> {
        match *problem {
            Problem::NoTime(_) => problem,
            _ => Box::new(Problem::NoTime(problem)),
        }
    }

    #[inline(always)]
    fn has_news(&self) -> bool {
        let Some(choosing) = &self.choosing else { return false };
        !choosing.news.is_empty() || !choosing.unsure.is_empty()
    }

    fn confirm(
        &mut self,
        start: usize,
        want: Want,
        now: Want,
        ahead: &mut dyn Ahead,
    ) -> Result<()> {
        if self.plan.mode == Mode::Loose {
            return self.is_still_best(start, want, now, ahead);
        }
        let (place, choosing) = ((start, want.node()), self.choosing.as_ref());
        let known = choosing.and_then(|choosing| choosing.settled.get(&place));
        let is_worse = match known {
            Some((_, is_worse)) => *is_worse,
            None => {
                self.is_still_best(start, want, now, ahead)?;
                let is_worse = self.is_too_little_left(start, want, now, ahead)?;
                if let Some(choosing) = &mut self.choosing
                    && choosing.inside.is_busy(ahead)
                {
                    choosing.settled.insert(place, (now, is_worse));
                }
                is_worse
            }
        };
        if is_worse { self.doubt(want) } else { Ok(()) }
    }

    #[inline(always)]
    fn needs_text(&self, want: Want, is_object: bool) -> bool {
        // If an object could be several things, it is clear by now what it is.
        want.has(if is_object { Want::OBJECT_OPEN } else { Want::LIST_RAW })
    }

    #[inline(never)]
    fn of_text(
        &mut self,
        place: Range<usize>,
        want: Want,
        is_object: bool,
        ahead: &mut dyn Ahead,
    ) -> Result<Value<'py>> {
        if want.is_nobody() {
            // This is `Want::READY`.
            let ready = self.choosing.as_mut().and_then(|choosing| choosing.ready.take());
            return Ok(ready.map(|value| value.into_bound(self.py)));
        }
        let node = self.plan.node(want);
        let read = match (&node.list, &node.object) {
            (List::Raw { read, .. }, _) if !is_object => read.bind(self.py),
            (_, Object::Raw { read, .. }) if is_object => read.bind(self.py),
            _ => return unfit(want),
        };
        if is_object && let Some(value) = self.ends(want)? {
            return Ok(Some(value));
        }
        let part = Part { start: place.start, end: place.end, is_object };
        let text = self.text.get(place).unwrap_or_default();
        let value = match self.source {
            // If it is the whole document, there is no need for a copy.
            Some(source) if text.len() == self.text.trim_ascii().len() => call(read, source)?,
            _ => call(read, PyBytes::new(self.py, text))?,
        };
        if self.plan.mode == Mode::Careful && self.plan.has_choices(want) {
            self.begun.set(part.start);
            let choosing = &mut **self.choosing.get_or_insert_default();
            let (plan, inside) = (self.plan, &mut choosing.inside);
            let losses = Losses::new(plan, self.text, inside, ahead, &[]);
            match losses.of_value(part, want, &value)? {
                Some(lost) => {
                    // The doubts so far were about anything that it could have been.
                    let is_new = self.doubted.get().is_some_and(|at| at >= part.start);
                    if is_new && !lost.is_unclear {
                        self.doubted.set(None);
                    }
                    choosing.becomes(part.start, Became::Lost(lost));
                }
                None => self.doubt(want)?,
            }
        }
        if is_object { self.made(Some(value), want) } else { Ok(Some(value)) }
    }

    #[inline(always)]
    fn item(&mut self, list: Want, index: usize) -> Result<Want> {
        if list.has(Want::UNUSED) {
            return Ok(if list.is_nobody() { list } else { self.unused_item(list, index) });
        }
        match &self.plan.node(list).list {
            List::Usual(item, _)
            | List::Models { parts: item, .. }
            | List::Set(item)
            | List::FrozenSet(item)
            | List::Tuple(item) => Ok(*item),
            List::Row { items, .. } => match items.get(index) {
                Some(item) => Ok(*item),
                None => Err(Problem::Length(list, None).into()),
            },
            // If there is more than one, it does not matter any more what they are.
            List::Only(item) => Ok(if index == 0 { *item } else { Want::NOBODY }),
            List::Raw { .. } => Ok(self.unused_item(list, index)),
            List::Never => unfit(list),
        }
    }

    #[inline(always)]
    fn are_alike(&self, list: Want) -> bool {
        list.is_nobody()
            || match &self.plan.node(list).list {
                List::Row { .. } | List::Only(_) => false,
                List::Raw { items, .. } => items.len() < 2,
                _ => true,
            }
    }

    #[inline(always)]
    fn member(&mut self, object: Want, name: &[u8]) -> Result<Want> {
        let member = match object.has(Want::UNUSED) {
            true if object.is_nobody() => None,
            true => self.unused_member(object, name),
            false => match &self.plan.node(object).object {
                Object::Class(Class { members, .. })
                | Object::Pydantic(Pydantic { members, .. })
                | Object::TypedDict { members, .. }
                | Object::Named { members, .. }
                | Object::Open { members, .. } => members.find(name),
                Object::Dict { value, .. } => return Ok(*value),
                Object::Raw { .. } | Object::Names(_) => self.unused_member(object, name),
                // It is clear already which one of them it is.
                Object::Several(_) | Object::Never => None,
            },
        };
        if let Some(member) = member {
            return Ok(member);
        }
        if str::from_utf8(name).is_err() {
            return Err(Error { kind: ErrorKind::NotUtf8, position: 0 }.into());
        }
        self.unknown_member(object)
    }

    #[inline(always)]
    fn depends(&self, member: Want) -> bool {
        member.has(Want::LOOSE)
    }

    /// The name of this member is in another style. That only counts if the right one is not there.
    fn decide(
        &mut self,
        start: usize,
        object: Want,
        member: Want,
        ahead: &mut dyn Ahead,
    ) -> Result<Want> {
        let Some(members) = self.plan.node(object).object.members() else { return Ok(member) };
        let exact = &mut self.choosing.get_or_insert_default().exact;
        // Those that this object is not in are at their end.
        while exact.last().is_some_and(|known| !known.place.contains(&start)) {
            exact.pop();
        }
        let is_same = |known: &Exact| known.place.start == start && known.node == object.node();
        if !exact.last().is_some_and(is_same) {
            // Once for each object is enough, however many such names there are in it.
            let mut slots = vec![0; members.count().div_ceil(64)].into_boxed_slice();
            while let Some((name, _)) = ahead.member() {
                if let Some(slot) = members.find_exact(name).map(Want::slot) {
                    slots[slot / 64] |= 1 << (slot % 64);
                }
            }
            exact.push(Exact { place: start..ahead.place() + 1, node: object.node(), slots });
        }
        let slot = member.slot();
        match exact.last() {
            Some(known) if known.slots[slot / 64] & 1 << (slot % 64) != 0 => {
                self.unknown_member(object)
            }
            _ if self.plan.mode == Mode::Careful => {
                // The next plan knows what to do with it.
                self.doubt(object)?;
                self.unknown_member(object)
            }
            _ => {
                self.begins_loosely(object, member);
                Ok(member)
            }
        }
    }

    #[inline(always)]
    fn stays(&self, want: Want) -> bool {
        // Changes are counted each time.
        !want.has(Want::ALONE) && self.plan.mode != Mode::Loose
    }

    #[inline(always)]
    fn purpose(&self) -> u64 {
        self.plan.number()
    }

    #[inline(always)]
    fn fails_at(&mut self, place: usize) {
        self.place = place;
    }
}
