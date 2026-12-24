//! What a type of Python says about JSON.
//!
//! This is worked out once for each type, by `types.py`, and then kept.

use std::collections::HashMap;
use std::sync::Mutex;

use boltjson::__open::hash;
use pyo3::exceptions::{PyMemoryError, PyTypeError};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyDict, PyList, PyModule, PyString, PyTuple};

/// What a value has to become: a node of the plan. A member of an object also has a place there.
#[derive(Clone, Copy, PartialEq, Default)]
pub(crate) struct Want {
    /// No two plans have the same ones, so what is learned about one type is never used for
    /// another one.
    node: u32,
    slot: u16,
    /// What can be done without looking at the node.
    ways: u16,
}

impl Want {
    pub const NULL: u16 = 1;
    pub const BOOLEAN: u16 = 1 << 1;
    pub const WHOLE: u16 = 1 << 2;
    pub const FLOAT: u16 = 1 << 3;
    pub const STRING: u16 = 1 << 4;
    /// Whole numbers become floats.
    pub const AS_FLOAT: u16 = 1 << 5;
    /// All digits of a number count.
    pub const EXACT: u16 = 1 << 6;
    /// Nobody wants this value. It only has to be valid.
    pub const UNUSED: u16 = 1 << 7;
    /// Something is made of it that only one object can have.
    pub const ALONE: u16 = 1 << 8;
    /// If this member is null, it is taken as if it is not there.
    pub const LEFT_OUT: u16 = 1 << 9;

    pub const NOBODY: Want = Want { node: u32::MAX, slot: 0, ways: Want::UNUSED };

    #[inline(always)]
    pub fn has(self, way: u16) -> bool {
        self.ways & way != 0
    }

    #[inline(always)]
    pub fn slot(self) -> usize {
        self.slot as usize
    }
}

/// What to do with a number, a string, `true`, `false` or `null`.
pub(crate) enum Way {
    /// It does not fit here.
    Never,
    Keep,
    /// A whole number becomes a float.
    Float,
    /// Called with the digits.
    Digits(Py<PyAny>),
    /// One of these, or something that a function knows.
    Table(Py<PyDict>, Option<Py<PyAny>>),
    Call(Py<PyAny>),
    /// A string that is a number for this function.
    Number(Py<PyAny>),
    DateTime,
    Date,
    Time,
    Uuid(Py<PyAny>),
    /// The first one that works.
    First(Box<[Way]>),
    /// Called with the value, and it does not fit if this returns `NotImplemented`.
    Try(Py<PyAny>),
    /// The same with what comes out of another way.
    Then(Box<Way>, Py<PyAny>),
}

pub(crate) enum List {
    Never,
    List(Want, Option<Py<PyAny>>),
    Set(Want),
    FrozenSet(Want),
    Tuple(Want),
    /// This is no list, but a list with nothing else in it is taken as well.
    Only(Want),
    /// Each item has a type of its own, and only the first ones are needed.
    Row {
        items: Box<[Want]>,
        needed: usize,
        class: Option<Py<PyAny>>,
    },
}

pub(crate) enum Object {
    Never,
    Dict {
        value: Want,
        /// What its names become, if they do not stay as they are.
        name: Option<Want>,
        /// This is called with it in the end.
        then: Option<Py<PyAny>>,
    },
    TypedDict {
        members: Names,
        needed: Box<[Py<PyString>]>,
    },
    Class(Class),
    /// A class that nobody knows the parameters of. It gets the members that are there.
    Named {
        class: Py<PyAny>,
        members: Names,
    },
    /// The members tell which class this is.
    Several(Several),
}

/// The classes that an object can be for.
pub(crate) struct Several {
    pub choices: Box<[Choice]>,
    /// If it is for none of them, it becomes a dict.
    pub other: Option<Want>,
    /// A member that is in all of them, and which of its values is for which class.
    pub tag: Option<(Names, Names)>,
    /// The object can also be there only for one value in it. This is what that value is for, and
    /// the bracket that it starts with.
    pub around: Option<(Want, u8)>,
    /// So many numbers are needed to have a bit for each member of a class.
    pub words: usize,
}

pub(crate) struct Choice {
    pub want: Want,
    /// The names of its members. The slot is the number of the member.
    pub members: Names,
    /// One bit for each member that has to be there.
    pub needed: Box<[u64]>,
    /// The members that can only have a few values, and how these are written.
    pub values: Box<[(usize, Vec<String>)]>,
}

impl Several {
    fn new(several: &Bound<'_, PyAny>, want: &impl Fn(usize) -> Want) -> PyResult<Self> {
        type Option_ = (usize, Vec<String>, Vec<String>, Vec<(String, Vec<String>)>);
        type Tag = (String, Vec<(String, usize)>);
        let options = several.get_item(1)?.extract::<Vec<Option_>>()?;
        let around = several.get_item(4)?.extract::<Option<(usize, char)>>()?;
        let is_loose = is_loose(several)?;
        let words = options.iter().map(|option| option.1.len().div_ceil(64)).max().unwrap_or(0);
        let choice = |(node, members, needed, values): Option_| {
            let place = |name: &String| members.iter().position(|member| member == name);
            let mut bits = vec![0; words];
            for slot in needed.iter().filter_map(place) {
                bits[slot / 64] |= 1 << (slot % 64);
            }
            let values =
                values.into_iter().filter_map(|(name, texts)| Some((place(&name)?, texts)));
            let values = values.collect();
            let slots = members.iter().enumerate();
            let slots =
                slots.map(|(i, name)| (name.clone(), Want { slot: i as u16, ..want(node) }));
            let members = Names::new(slots.collect(), is_loose)?;
            PyResult::Ok(Choice { want: want(node), members, needed: bits.into(), values })
        };
        let tag = several.get_item(3)?.extract::<Option<Tag>>()?.map(|(name, values)| {
            let values = values.into_iter().map(|(text, node)| (text, want(node)));
            let name = Names::new(vec![(name, Want::default())], is_loose)?;
            PyResult::Ok((name, Names::new(values.collect(), is_loose)?))
        });
        Ok(Several {
            choices: options.into_iter().map(choice).collect::<PyResult<_>>()?,
            other: several.get_item(2)?.extract::<Option<usize>>()?.map(want),
            tag: tag.transpose()?,
            around: around.map(|(node, bracket)| (want(node), bracket as u8)),
            words,
        })
    }
}

/// How to make the objects of a class.
pub(crate) struct Class {
    pub class: Py<PyAny>,
    /// Its `__init__`, if calling the class does nothing but to make an object with `new` and to
    /// call this then. Here, `only` is the class as the only argument.
    pub init: Option<Py<PyAny>>,
    pub new: Py<PyAny>,
    pub only: Py<PyTuple>,
    pub members: Names,
    /// The parameters of `__init__`, and what they are if they are missing.
    pub names: Box<[Py<PyString>]>,
    pub defaults: Box<[Option<Py<PyAny>>]>,
    /// So many of them come without their names.
    pub count: usize,
    /// This is a frozen dataclass whose members can be put into its `__dict__`, see `types.py`.
    pub fills: bool,
    /// Only `__init__` knows what to do if one of these parameters is missing.
    pub only_init: Box<[bool]>,
}

pub(crate) struct Node {
    /// What should be here, for messages.
    pub says: String,
    pub null: Way,
    pub boolean: Way,
    pub whole: Way,
    pub float: Way,
    pub string: Way,
    pub list: List,
    pub object: Object,
}

#[pyclass(frozen)]
pub(crate) struct Plan {
    nodes: Box<[Node]>,
    /// The number of the first node.
    first: u32,
    pub root: Want,
}

/// Finds the member of a class by its name.
pub(crate) struct Names {
    all: Box<[(Box<str>, Want)]>,
    /// Where they are in `all`, by their hash. Free places have a number that is too large.
    table: Box<[u16]>,
    /// The same without anything that is only about the style, if that does not matter here.
    plain: Option<Box<Names>>,
}

/// `firstName`, `first-name` and `First Name` are all the same as `first_name`.
pub(crate) fn plain(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

impl Names {
    fn new(all: Vec<(String, Want)>, is_loose: bool) -> PyResult<Self> {
        if all.len() >= u16::MAX as usize {
            return Err(PyTypeError::new_err("boltjson cannot read a type with so many members"));
        }
        let plain = is_loose.then(|| {
            let mut names = HashMap::new();
            for (name, want) in &all {
                // If two of them are the same then, nobody can tell which one is meant.
                names.entry(plain(name)).and_modify(|want| *want = None).or_insert(Some(*want));
            }
            names.remove("");
            let names = names.into_iter().filter_map(|(name, want)| Some((name, want?)));
            Names::new(names.collect(), false).map(Box::new)
        });
        let size = (2 * all.len()).next_power_of_two().max(2);
        let mut table = vec![u16::MAX; size].into_boxed_slice();
        for (i, (name, _)) in all.iter().enumerate() {
            let mut at = hash(name.as_bytes()) as usize % size;
            while table[at] != u16::MAX {
                at = (at + 1) % size;
            }
            table[at] = i as u16;
        }
        let all = all.into_iter().map(|(name, want)| (name.into(), want));
        Ok(Names { all: all.collect(), table, plain: plain.transpose()? })
    }

    /// All of them, in the order of the class.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.all.iter().map(|(name, _)| &**name)
    }

    #[inline(always)]
    pub fn find(&self, name: &[u8]) -> Option<Want> {
        let size = self.table.len();
        let mut at = hash(name) as usize % size;
        // There always is a free place, because the table is twice as large as it has to be.
        while let Some((known, want)) = self.all.get(self.table[at] as usize) {
            if known.as_bytes() == name {
                return Some(*want);
            }
            at = (at + 1) % size;
        }
        self.plain.as_ref()?.find_plain(name)
    }

    #[cold]
    #[inline(never)]
    fn find_plain(&self, name: &[u8]) -> Option<Want> {
        self.find(plain(str::from_utf8(name).ok()?).as_bytes())
    }
}

/// How many nodes there are in all plans. The first number is for documents without a type.
static NODES: Mutex<u32> = Mutex::new(1);

impl Plan {
    /// Finds the plan for a type, or makes one. There is another one for `repair=True`.
    #[inline(always)]
    pub fn of<'py>(kind: &Bound<'py, PyAny>, repair: bool) -> PyResult<Bound<'py, Plan>> {
        static PLANS: [PyOnceLock<Py<PyDict>>; 2] = [const { PyOnceLock::new() }; 2];
        /// If somebody makes new types all the time, they do not stay forever.
        const MOST: usize = 1024;
        let py = kind.py();
        let plans = PLANS[repair as usize].get_or_init(py, || PyDict::new(py).unbind()).bind(py);
        // Some types have something in them that cannot be a key.
        let known = plans.get_item(kind);
        if let Ok(Some(plan)) = &known {
            return Ok(plan.cast::<Plan>()?.clone());
        }
        let plan = Bound::new(py, Plan::new(kind, repair)?)?;
        if known.is_ok() {
            if plans.len() >= MOST {
                plans.clear();
            }
            plans.set_item(kind, &plan)?;
        }
        Ok(plan)
    }

    #[cold]
    #[inline(never)]
    fn new(kind: &Bound<'_, PyAny>, repair: bool) -> PyResult<Self> {
        static DESCRIBE: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
        let py = kind.py();
        let describe = DESCRIBE.get_or_try_init(py, || {
            let code = c_str(include_str!("types.py"))?;
            let module = PyModule::from_code(py, &code, c"boltjson/types.py", c"boltjson.types")?;
            PyResult::Ok(module.getattr("describe")?.unbind())
        })?;
        // Strings can have more JSON in them.
        let loads = repair.then(|| wrap_pyfunction!(crate::read::loads, py)).transpose()?;
        let (nodes, root) =
            describe.bind(py).call1((kind, loads))?.extract::<(Bound<PyList>, usize)>()?;
        let first = numbers_for(nodes.len())
            .ok_or_else(|| PyMemoryError::new_err("there have been too many types"))?;
        // What can be done with each node has to be known before the others can say it.
        let ways = nodes.iter().map(|node| ways_of(&node)).collect::<PyResult<Vec<_>>>()?;
        let want =
            |number: usize| Want { node: first + number as u32, slot: 0, ways: ways[number] };
        let nodes = nodes.iter().map(|node| Node::new(&node, &want)).collect::<PyResult<_>>()?;
        Ok(Plan { nodes, first, root: want(root) })
    }

    #[inline(always)]
    pub fn node(&self, want: Want) -> &Node {
        &self.nodes[(want.node.wrapping_sub(self.first)) as usize]
    }

    /// Is this about a value that is neither a list nor an object?
    pub fn is_for_one_value(&self) -> bool {
        let root = self.node(self.root);
        matches!((&root.list, &root.object), (List::Only(_), Object::Never))
    }

    /// A number that no other plan has.
    #[inline(always)]
    pub fn number(&self) -> u64 {
        self.first as u64
    }
}

/// Takes so many numbers that nobody had before. Returns the first one of them.
fn numbers_for(count: usize) -> Option<u32> {
    let mut all = NODES.lock().ok()?;
    let first = *all;
    *all = first.checked_add(u32::try_from(count).ok()?).filter(|&next| next < u32::MAX)?;
    Some(first)
}

fn c_str(text: &str) -> PyResult<std::ffi::CString> {
    std::ffi::CString::new(text).map_err(|_| PyTypeError::new_err("there is a zero in the code"))
}

/// What the maker can do without looking at the node.
fn ways_of(node: &Bound<'_, PyAny>) -> PyResult<u16> {
    let mut all = 0;
    let kept = [Want::NULL, Want::BOOLEAN, Want::WHOLE, Want::FLOAT, Want::STRING];
    for (i, keep) in kept.into_iter().enumerate() {
        let way = node.get_item(1 + i)?;
        if !way.is_none() {
            all |= bits_of(&way, keep)?;
        }
    }
    Ok(all)
}

fn bits_of(way: &Bound<'_, PyAny>, keep: u16) -> PyResult<u16> {
    let inside = |way: &Bound<'_, PyAny>| Ok(bits_of(way, 0)? & (Want::EXACT | Want::ALONE));
    Ok(match way.get_item(0)?.extract::<String>()?.as_str() {
        "keep" => keep,
        "float" => Want::AS_FLOAT,
        "digits" => Want::EXACT,
        "call" | "try" => Want::ALONE,
        "table" if !way.get_item(2)?.is_none() => Want::ALONE,
        "then" => Want::ALONE | inside(&way.get_item(1)?)?,
        "first" => {
            let ways = way.get_item(1)?.try_iter()?.map(|way| inside(&way?));
            ways.collect::<PyResult<Vec<_>>>()?.into_iter().fold(0, |all, bits| all | bits)
        }
        _ => 0,
    })
}

/// Does the description of an object say that this is for `repair=True`?
fn is_loose(object: &Bound<'_, PyAny>) -> PyResult<bool> {
    object.get_item(object.len()? - 1)?.is_truthy()
}

/// A function or a class, or nothing if this is None.
fn optional(value: Bound<'_, PyAny>) -> Option<Py<PyAny>> {
    (!value.is_none()).then(|| value.unbind())
}

impl Node {
    fn new(node: &Bound<'_, PyAny>, want: &impl Fn(usize) -> Want) -> PyResult<Self> {
        let get = |i: usize| node.get_item(i);
        Ok(Node {
            says: get(0)?.extract()?,
            null: Way::new(&get(1)?)?,
            boolean: Way::new(&get(2)?)?,
            whole: Way::new(&get(3)?)?,
            float: Way::new(&get(4)?)?,
            string: Way::new(&get(5)?)?,
            list: List::new(&get(6)?, want)?,
            object: Object::new(&get(7)?, want)?,
        })
    }
}

impl Way {
    fn new(way: &Bound<'_, PyAny>) -> PyResult<Self> {
        if way.is_none() {
            return Ok(Way::Never);
        }
        let get = |i: usize| way.get_item(i);
        let function = || PyResult::Ok(get(1)?.unbind());
        Ok(match get(0)?.extract::<String>()?.as_str() {
            "keep" => Way::Keep,
            "float" => Way::Float,
            "digits" => Way::Digits(function()?),
            "table" => Way::Table(get(1)?.cast_into::<PyDict>()?.unbind(), optional(get(2)?)),
            "call" => Way::Call(function()?),
            "number" => Way::Number(function()?),
            "datetime" => Way::DateTime,
            "date" => Way::Date,
            "time" => Way::Time,
            "uuid" => Way::Uuid(function()?),
            "first" => {
                let ways = get(1)?.try_iter()?.map(|way| Way::new(&way?));
                Way::First(ways.collect::<PyResult<_>>()?)
            }
            "try" => Way::Try(function()?),
            "then" => Way::Then(Box::new(Way::new(&get(1)?)?), get(2)?.unbind()),
            other => return Err(PyTypeError::new_err(format!("what is `{other}`?"))),
        })
    }
}

impl List {
    fn new(list: &Bound<'_, PyAny>, want: &impl Fn(usize) -> Want) -> PyResult<Self> {
        if list.is_none() {
            return Ok(List::Never);
        }
        let get = |i: usize| list.get_item(i);
        let item = || PyResult::Ok(want(get(1)?.extract()?));
        Ok(match get(0)?.extract::<String>()?.as_str() {
            "list" => List::List(item()?, optional(get(2)?)),
            "set" => List::Set(item()?),
            "frozenset" => List::FrozenSet(item()?),
            "tuple" => List::Tuple(item()?),
            "only" => List::Only(item()?),
            "row" => {
                let items = get(1)?.extract::<Vec<usize>>()?.into_iter().map(want);
                let needed = get(2)?.extract()?;
                List::Row { items: items.collect(), needed, class: optional(get(3)?) }
            }
            other => return Err(PyTypeError::new_err(format!("what is `{other}`?"))),
        })
    }
}

impl Object {
    fn new(object: &Bound<'_, PyAny>, want: &impl Fn(usize) -> Want) -> PyResult<Self> {
        if object.is_none() {
            return Ok(Object::Never);
        }
        let get = |i: usize| object.get_item(i);
        // The names of members, and which node each of them has.
        let members = |i: usize| get(i)?.extract::<Vec<(String, usize)>>();
        let names = |i: usize| {
            let names = get(i)?.extract::<Vec<Bound<PyString>>>()?;
            // Python knows most of them already. This makes it faster to look them up later.
            let intern = |name: Bound<PyString>| {
                PyResult::Ok(PyString::intern(name.py(), name.to_str()?).unbind())
            };
            names.into_iter().map(intern).collect::<PyResult<Box<[_]>>>()
        };
        let plain = |members: Vec<(String, usize)>| {
            Names::new(members.into_iter().map(|(name, node)| (name, want(node))).collect(), false)
        };
        Ok(match get(0)?.extract::<String>()?.as_str() {
            "dict" => Object::Dict {
                value: want(get(1)?.extract()?),
                name: get(2)?.extract::<Option<usize>>()?.map(want),
                then: optional(get(3)?),
            },
            "typed dict" => Object::TypedDict { members: plain(members(1)?)?, needed: names(2)? },
            "named" => Object::Named { class: get(1)?.unbind(), members: plain(members(2)?)? },
            "several" => Object::Several(Several::new(object, want)?),
            "class" => {
                let texts = get(3)?.extract::<Vec<String>>()?;
                let defaults = get(5)?.cast_into::<PyDict>()?;
                let is_loose = is_loose(object)?;
                let mut wants = Vec::new();
                for (name, node) in members(2)? {
                    let slot = texts.iter().position(|text| *text == name).unwrap_or(0) as u16;
                    let mut want = Want { slot, ..want(node) };
                    if is_loose && defaults.contains(&name)? {
                        want.ways |= Want::LEFT_OUT;
                    }
                    wants.push((name, want));
                }
                let default = |name: &String| {
                    PyResult::Ok(defaults.get_item(name)?.map(|value| value.unbind()))
                };
                let only_init = get(6)?.extract::<Vec<String>>()?;
                let class = get(1)?;
                Object::Class(Class {
                    init: optional(get(7)?),
                    new: class.getattr("__new__")?.unbind(),
                    only: PyTuple::new(class.py(), [&class])?.unbind(),
                    class: class.unbind(),
                    members: Names::new(wants, is_loose)?,
                    names: names(3)?,
                    defaults: texts.iter().map(default).collect::<PyResult<_>>()?,
                    count: get(4)?.extract()?,
                    fills: get(8)?.extract()?,
                    only_init: texts.iter().map(|name| only_init.contains(name)).collect(),
                })
            }
            other => return Err(PyTypeError::new_err(format!("what is `{other}`?"))),
        })
    }
}
