//! What a type of Python says about JSON.
//!
//! This is worked out once for each type, by the package `boltjson._typed`, and then kept.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use boltjson::__open::{Pack, hash};
use pyo3::exceptions::{PyMemoryError, PyTypeError};
use pyo3::intern;
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyDict, PyList, PyMappingProxy, PyString, PyTuple};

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
    /// The name of this member is in another style than the one in the class.
    pub const LOOSE: u16 = 1 << 10;
    /// It can be a list, or an object.
    pub const LIST: u16 = 1 << 11;
    pub const OBJECT: u16 = 1 << 12;
    /// Somebody else makes such a list of its text.
    pub const LIST_RAW: u16 = 1 << 13;
    /// The same for an object, or it has to be found out first what it is.
    pub const OBJECT_OPEN: u16 = 1 << 14;
    /// This member of a model has more than one name.
    pub const SHARED: u16 = 1 << 15;

    pub const NOBODY: Want = Want { node: u32::MAX, slot: 0, ways: Want::UNUSED };
    /// It is clear already what this object is, so it only has to be stepped over.
    pub const READY: Want = Want { ways: Want::UNUSED | Want::OBJECT_OPEN, ..Want::NOBODY };
    /// The place of all members of a model that it does not know.
    pub const OTHERS: usize = u16::MAX as usize;

    #[inline(always)]
    pub fn has(self, way: u16) -> bool {
        self.ways & way != 0
    }

    #[inline(always)]
    pub fn slot(self) -> usize {
        self.slot as usize
    }

    pub fn node(self) -> u32 {
        self.node
    }

    /// The same, but nobody wants it. It still is known what it is about. With `Mode::Careful`,
    /// some objects have to be looked at first even then, see `Object::Names`.
    pub fn unused(self, mode: Mode) -> Want {
        let kept =
            if mode == Mode::Careful { Want::LOOSE | Want::OBJECT_OPEN } else { Want::LOOSE };
        Want { ways: Want::UNUSED | self.ways & kept, ..self }
    }

    /// The same for an object that nobody has to look at any more.
    pub fn looked_at(self) -> Want {
        Want { ways: self.ways & !Want::OBJECT_OPEN, ..self }
    }

    /// Is this about nothing at all?
    #[inline(always)]
    pub fn is_nobody(self) -> bool {
        self.node == u32::MAX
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
    /// The same in the way that is most usual, but the zone is what this function makes of the
    /// seconds between it and UTC. Those that are known already are in the dict.
    Moment(Py<PyDict>, Py<PyAny>),
    Date,
    Time,
    Uuid(Uuid),
    /// The first one that works.
    First(Box<[Way]>),
    /// Called with the value, and it does not fit if this returns `NotImplemented`.
    Try(Py<PyAny>),
    /// The same with what comes out of another way.
    Then(Box<Way>, Py<PyAny>),
    /// Called with the value as JSON.
    Json(Py<PyAny>),
    /// A whole number between these two.
    Between(i64, i64),
    /// Something that becomes a float between these two. If a side is `open`, it cannot be that
    /// number itself.
    Within {
        low: f64,
        high: f64,
        is_low_open: bool,
        is_high_open: bool,
    },
    /// A string with at least and at most so many characters.
    Length(usize, usize),
    /// The value stays as it is, but only if this knows what to do with it.
    Same(Box<Way>),
    /// Only with `repair=True`: what comes out is not what the type says, so this has changed the
    /// value.
    Changed(Box<Way>),
    /// The value stays as it is. It does not fit, but somebody else can still know what to do with
    /// it.
    Perhaps,
}

/// How to make a UUID.
pub(crate) struct Uuid {
    pub class: Py<PyAny>,
    /// Makes an empty one, sets its number, and says how safe that is. This is much faster than to
    /// call the class.
    pub parts: Option<[Py<PyAny>; 4]>,
}

pub(crate) enum List {
    Never,
    Usual(Want, Option<Py<PyAny>>),
    /// The same, but the items are only what models of pydantic are made of. One function makes a
    /// single model, and one makes all models of a list.
    Models {
        parts: Want,
        make: Py<PyAny>,
        make_all: Py<PyAny>,
        then: Option<Py<PyAny>>,
    },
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
    /// Somebody else reads this list. The function gets its text. There is one item for all of them
    /// or one for each, and they are only here to find names in another style.
    Raw {
        read: Py<PyAny>,
        items: Box<[Want]>,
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
    Pydantic(Pydantic),
    /// A class that nobody knows the parameters of. It gets the members that are there.
    Named {
        class: Py<PyAny>,
        members: Names,
        /// Those that have no default. But it can be that the class does not need them.
        needed: Box<[Py<PyString>]>,
    },
    /// The members tell which class this is.
    Several(Several),
    /// The same as for a list.
    Raw {
        read: Py<PyAny>,
        parts: Parts,
    },
    /// The same, but this is inside of something that somebody else reads. If the object could be
    /// for a class that needs no member at all, somebody has to find out if there is one that it
    /// knows. Otherwise, nobody would notice that the right object is inside of this one.
    Names(Parts),
    /// This becomes a dict where the members that are known have a type. The function gets it.
    Open {
        members: Names,
        other: Want,
        then: Py<PyAny>,
        /// Do the others also get into what the function makes?
        /// If there is nothing here, it refuses an object that has any others.
        keeps: Option<bool>,
    },
}

/// What is known about an object that somebody else reads.
pub(crate) struct Parts {
    pub members: Names,
    /// If it takes any name, this is what the members with all other names are.
    pub other: Option<Want>,
    /// Does it keep members that it does not know? If nobody has said what it takes, then it could.
    keeps: bool,
    /// What the members are called in Python, by the number of the member.
    called: Box<[Py<PyString>]>,
    /// If it can be for several classes, these are all of them. An object is made for one of them,
    /// and `kinds` has its type, if that is known. So the object can tell which one of them it was.
    pub classes: Box<[Want]>,
    pub kinds: Box<[Kind]>,
}

/// What kind of object a class makes.
pub(crate) struct Kind {
    pub class: Option<Py<PyAny>>,
    /// If it is a dict, these names are always in it.
    pub needed: Box<[Py<PyString>]>,
}

/// The classes that an object can be for.
pub(crate) struct Several {
    pub choices: Box<[Choice]>,
    /// If it is for none of them, it becomes a dict. These are the kinds of values in it.
    pub other: Option<(Want, u8)>,
    /// A member that is in all of them, and which of its values is for which class.
    pub tag: Option<(Names, Names)>,
    /// With `repair=True`, this finds out which one of these values is meant if it is written in
    /// another way.
    pub which: Option<Py<PyAny>>,
    /// With `repair=True`, the object can also be there only for one value in it, which starts with
    /// this bracket. This is what the object is for then, if that is possible here.
    pub around: Option<(Option<Want>, u8)>,
    /// With `repair=True`: gets the text of an object, and says what becomes of it without any
    /// changes.
    pub judge: Option<Py<PyAny>>,
    /// If pydantic decides in the end which class an object is for, these two ask it. The first one
    /// gets the text, and the second one gets an object with changes. See `Loose.asked`.
    pub asked: Option<(Py<PyAny>, Py<PyAny>)>,
    /// So many words are needed to have a bit for each member of a class.
    pub words: usize,
    /// What is inside of the members can tell which class it is, see `Choice::inside`.
    pub is_deep: bool,
}

pub(crate) struct Choice {
    pub want: Want,
    /// The names of its members. The slot is the number of the member, see `places`.
    pub members: Names,
    /// Which kinds of values each of them takes, one bit for each kind. The second ones are those
    /// that something can be made of with `repair=True`.
    pub kinds: Box<[(u8, u8)]>,
    /// One bit for each member that has to be there. With `repair=True`, only those of the second
    /// ones are really needed.
    pub needed: Box<[u64]>,
    pub at_least: Box<[u64]>,
    /// The members that can only have a few values, and how these are written.
    pub values: Box<[(usize, Vec<String>)]>,
    /// The members where it matters what is inside of them, because another class has something
    /// else there or does not have them at all. Each one has a bit, and this is the same one in all
    /// classes where the member is the same. The last bit is for all that there is no other one
    /// for.
    inside: Box<[(usize, u64)]>,
}

/// See `Choice::inside`.
const LAST: u32 = u64::BITS - 1;

/// What `Plan.option` says about a class.
type Described =
    (usize, Vec<(String, u8, u8)>, Vec<String>, Vec<(String, Vec<String>)>, Vec<String>, Same);

impl Choice {
    /// For each member, there is a bit in so many words.
    fn new(
        (node, members, needed, values, at_least, same): Described,
        words: usize,
        mode: Mode,
        want: &impl Fn(usize) -> Want,
    ) -> PyResult<Self> {
        let places = places(members.iter().map(|(name, ..)| name), &same);
        let place = |name: &String| places.get(name).copied();
        let bits = |names: Vec<String>| {
            let mut bits = vec![0; words];
            for slot in names.iter().filter_map(place) {
                bits[slot / 64] |= 1 << (slot % 64);
            }
            bits.into_boxed_slice()
        };
        let values = values.into_iter().filter_map(|(name, texts)| Some((place(&name)?, texts)));
        let (values, needed, at_least) = (values.collect(), bits(needed), bits(at_least));
        let kinds = members.iter().map(|(_, fit, possible)| (*fit, *possible)).collect();
        let slot = |(name, ..): &(String, u8, u8)| {
            (name.clone(), Want { slot: places[name] as u16, ..want(node) })
        };
        let members = Names::new(members.iter().map(slot).collect(), mode)?;
        let (want, inside) = (want(node), Box::default());
        Ok(Choice { want, members, kinds, needed, at_least, values, inside })
    }

    /// Finds out what `Node::rules` is for the class.
    fn rules(&self, nodes: &[Node], at: &impl Fn(Want) -> usize) -> Rules {
        let mut rules = Rules::default();
        let members = nodes[at(self.want)].object.members();
        for (name, place) in &self.members.all {
            let member = members.and_then(|members| members.find_exact(name.as_bytes()));
            let Some(member) = member else { continue };
            let (slot, place) = (member.slot(), place.slot());
            let size = rules.kinds.len().max(slot + 1);
            rules.kinds.resize(size, (u8::MAX, u8::MAX));
            rules.kinds[slot] = self.kinds[place];
            for (bits, all) in
                [(&mut rules.needed, &self.needed), (&mut rules.at_least, &self.at_least)]
            {
                bits.resize(size.div_ceil(64), 0);
                bits[slot / 64] |= (all[place / 64] >> (place % 64) & 1) << (slot % 64);
            }
            let is_new = rules.values.iter().all(|(known, _)| *known != slot);
            let values = self.values.iter().find(|(known, _)| *known == place);
            rules.values.extend(values.filter(|_| is_new).map(|(_, all)| (slot, all.clone())));
        }
        rules
    }
}

impl Several {
    /// Which one of the classes this is.
    pub fn place(&self, class: Want) -> Option<usize> {
        self.choices.iter().position(|choice| choice.want.node == class.node)
    }

    /// Is there a class that is fine with any object, because it does not need a member?
    pub fn needs_nothing(&self) -> bool {
        self.choices.iter().any(|choice| choice.needed.iter().all(|bits| *bits == 0))
    }

    /// Is there more than one thing that an object can be?
    pub fn is_choice(&self) -> bool {
        self.choices.len() + self.other.is_some() as usize > 1
    }

    /// Does pydantic decide in the end which class it is?
    pub fn is_asked(&self) -> bool {
        self.asked.is_some()
    }

    /// Is a list wanted here, and one of these objects can be the only thing in it?
    pub fn wants_list(&self) -> bool {
        self.around.is_some_and(|(_, bracket)| bracket == b'[')
    }

    /// The class, if there is only one.
    pub fn only(&self) -> Option<Want> {
        match &*self.choices {
            [only] => Some(only.want),
            _ => None,
        }
    }

    fn new(
        several: &Bound<'_, PyAny>,
        mode: Mode,
        want: &impl Fn(usize) -> Want,
    ) -> PyResult<Self> {
        type Tag = (String, Vec<(String, usize)>);
        let choices = several.get_item(1)?.extract::<Vec<Described>>()?;
        let words = choices.iter().map(|choice| choice.1.len().div_ceil(64)).max().unwrap_or(0);
        let choice = |choice| Choice::new(choice, words, mode, want);
        let tag = several.get_item(3)?.extract::<Option<Tag>>()?.map(|(name, values)| {
            let values = values.into_iter().map(|(text, node)| (text, want(node)));
            let name = Names::new(vec![(name, Want::default())], mode)?;
            PyResult::Ok((name, Names::new(values.collect(), Mode::Strict)?))
        });
        let around = several.get_item(4)?.extract::<Option<(Option<usize>, char)>>()?;
        let other = several.get_item(2)?.extract::<Option<(usize, u8)>>()?;
        Ok(Several {
            choices: choices.into_iter().map(choice).collect::<PyResult<_>>()?,
            other: other.map(|(node, kinds)| (want(node), kinds)),
            tag: tag.transpose()?,
            around: around.map(|(node, bracket)| (node.map(want), bracket as u8)),
            judge: optional(several.get_item(5)?),
            asked: several.get_item(6)?.extract()?,
            which: optional(several.get_item(7)?),
            words,
            is_deep: false,
        })
    }

    /// Finds out what `Choice::inside` is for each class.
    fn inside(&self, nodes: &[Node], at: &impl Fn(Want) -> usize) -> Vec<Box<[(usize, u64)]>> {
        let members_of = |choice: &Choice| nodes[at(choice.want)].object.members();
        // For each name: what these members are, and how often each style of the name is there.
        let mut all = HashMap::<String, (HashSet<usize>, HashMap<&str, usize>)>::new();
        for members in self.choices.iter().filter_map(members_of) {
            for (name, want) in &members.all {
                let (kinds, styles) = all.entry(plain(name)).or_default();
                kinds.insert(at(*want));
                *styles.entry(name).or_default() += 1;
            }
        }
        // It does not matter if nobody knows any names in there, or if it is the same for all.
        all.retain(|_, (kinds, styles)| {
            let is_same = kinds.len() == 1 && styles.values().all(|&n| n == self.choices.len());
            !is_same && kinds.iter().any(|&kind| nodes[kind].has_names)
        });
        let mut bits = HashMap::new();
        let mut inside = |choice: &Choice| {
            let members = members_of(choice);
            let one = |(name, place): &(Box<str>, Want)| {
                let want = members?.find_exact(name.as_bytes())?;
                if !all.contains_key(&plain(name)) {
                    return None;
                }
                let next = bits.len() as u32;
                let bit = *bits.entry((name.clone(), at(want))).or_insert(next);
                Some((place.slot(), 1 << bit.min(LAST)))
            };
            choice.members.all.iter().filter_map(one).collect()
        };
        self.choices.iter().map(&mut inside).collect()
    }

    /// Can another class still be better than the best one so far, because of what is inside of the
    /// members? `seen` has which members are there, and with each class comes how many of them it
    /// knows. If all that matters is also in the best one, then it stays the best one.
    pub fn is_unsure(
        &self,
        seen: &[u64],
        (best, most): (usize, u32),
        mut all: impl Iterator<Item = (usize, u32)>,
    ) -> bool {
        let inside = |class: usize| {
            let seen = &seen[class * self.words..];
            let is_there = |(slot, _): &&(usize, u64)| seen[slot / 64] & 1 << (slot % 64) != 0;
            let there = self.choices[class].inside.iter().filter(is_there);
            there.fold(0, |all, (_, bit)| all | bit)
        };
        if !self.is_deep {
            return false;
        }
        let known = inside(best) & !(1 << LAST);
        all.any(|(class, count)| {
            let other = inside(class);
            other & !known != 0 || count >= most && other != known
        })
    }
}

/// What is clear about an object for one of the classes of a union before its values are read. This
/// is the same as in `Choice`, but it goes by the slots that the members have in the class.
#[derive(Default)]
pub(crate) struct Rules {
    pub needed: Vec<u64>,
    pub at_least: Vec<u64>,
    pub kinds: Vec<(u8, u8)>,
    pub values: Vec<(usize, Vec<String>)>,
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
    /// This is a frozen dataclass whose members can be put into its `__dict__`, see `only_fills` in
    /// `hints.py`.
    pub fills: bool,
    /// Only `__init__` knows what to do if one of these parameters is missing.
    pub only_init: Box<[bool]>,
}

/// How to make a model of pydantic, see `Core` in `models.py`.
pub(crate) struct Pydantic {
    /// Pydantic itself, but only the last step of what it does. This gets the `__dict__` of the
    /// model, a dict with the members that it does not know if it keeps them, and a set with the
    /// names of all members that were there. That is one tuple. If this is not there, the tuple is
    /// all that is needed here, because somebody else makes the model.
    pub make: Option<Py<PyAny>>,
    /// The `__dict__` if all members are missing. Those without a default only keep their place.
    pub start: Py<PyDict>,
    /// By the names that they have in the JSON.
    pub members: Names,
    /// The names that they have in the model.
    pub names: Box<[Py<PyString>]>,
    pub missing: Box<[Missing]>,
    /// There must be no members that it does not know.
    pub is_closed: bool,
    /// If it keeps them, they can be anything.
    pub others: Option<Want>,
}

/// What a member of a model is if it is missing.
pub(crate) enum Missing {
    /// It has to be there.
    Never,
    /// Always the same.
    Same,
    /// This makes a new one for each model.
    Made(Py<PyAny>),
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
    /// If its lists become arrays of numbers, what are these?
    pub pack: Option<Pack>,
    /// Which kinds of values are fine for it without `repair=True`, see `Choice::kinds`.
    pub fits: u8,
    /// Does it know the names of any members, also of those inside of its values?
    has_names: bool,
    /// Does somebody else choose a class for an object, or which of its other members are kept? This
    /// is also about those inside of its values.
    has_choices: bool,
    /// Is it a model of pydantic that is made here, or are there some in it?
    pub has_models: bool,
    /// Only for classes, and only if there is a union of several classes. With `repair=True`, all
    /// classes are in one, even if they are alone there.
    pub rules: Rules,
}

/// What a plan is for.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Mode {
    /// All values have to be what the type says.
    Strict,
    /// The same, but it is an error if an unknown name is a known one in another style. This is the
    /// first try with `repair=True`. Without it, nobody would notice that such a member is not
    /// used.
    Careful,
    /// The second try. Values can also be written in another way.
    Loose,
}

#[pyclass(frozen)]
pub(crate) struct Plan {
    pub mode: Mode,
    nodes: Box<[Node]>,
    /// The number of the first node.
    first: u32,
    pub root: Want,
    /// No code of the user runs while a document is read.
    pub is_quiet: bool,
    /// There are models of pydantic that are made here.
    pub makes_models: bool,
    /// There are objects that could be for several classes. If there is a doubt about something in
    /// one of them, it can still become something else, and then the doubt is gone.
    pub has_unions: bool,
    /// What the models were like when this was made: their attributes, and the one of these that is
    /// another one if somebody lets pydantic work out a model anew.
    models: Box<[(Py<PyMappingProxy>, Py<PyAny>)]>,
    /// The type itself, if the order of the types in its unions matters. For pydantic, it does.
    order: Option<Py<PyAny>>,
}

/// Finds the member of a class by its name.
pub(crate) struct Names {
    all: Box<[(Box<str>, Want)]>,
    /// So many members they are for. One of them can have more than one name.
    members: usize,
    /// Where they are in `all`, by their hash. Free places have a number that is too large.
    table: Box<[u16]>,
    /// The same without anything that is only about the style, except for `Mode::Strict`.
    plain: Option<Box<Names>>,
}

impl Parts {
    /// The name in Python of one of its members.
    pub fn called(&self, member: Want) -> &Py<PyString> {
        &self.called[member.slot()]
    }
}

/// If a member has more than one name, this has the first one of them for each of the others.
type Same = HashMap<String, String>;

/// The numbers of the members. All names of the same member have the same one.
fn places<'a>(names: impl Iterator<Item = &'a String>, same: &Same) -> HashMap<String, usize> {
    let all: HashMap<_, _> = names.enumerate().map(|(i, name)| (name.clone(), i)).collect();
    let first = |(name, i): (&String, &usize)| {
        let first = same.get(name).and_then(|first| all.get(first));
        (name.clone(), *first.unwrap_or(i))
    };
    all.iter().map(first).collect()
}

/// `firstName`, `first-name` and `First Name` are all the same as `first_name`.
pub(crate) fn plain(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

impl Names {
    fn new(all: Vec<(String, Want)>, mode: Mode) -> PyResult<Self> {
        if all.len() >= u16::MAX as usize {
            return Err(PyTypeError::new_err("boltjson cannot read a type with so many members"));
        }
        let plain = matches!(mode, Mode::Careful | Mode::Loose).then(|| {
            let mut names = HashMap::new();
            // A name that nobody wants only counts as it is.
            for (name, want) in all.iter().filter(|(_, want)| !want.is_nobody()) {
                // If two of them are the same then, nobody can tell which one is meant. But they
                // can also be names of the same member.
                let loose = Want { ways: want.ways | Want::LOOSE, ..*want };
                names
                    .entry(plain(name))
                    .and_modify(|known: &mut Option<Want>| *known = known.filter(|k| *k == loose))
                    .or_insert(Some(loose));
            }
            names.remove("");
            let names = names.into_iter().filter_map(|(name, want)| Some((name, want?)));
            Names::new(names.collect(), Mode::Strict).map(Box::new)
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
        let members = all.iter().map(|(_, want)| want.slot).collect::<HashSet<_>>().len();
        let all = all.into_iter().map(|(name, want)| (name.into(), want));
        Ok(Names { all: all.collect(), members, table, plain: plain.transpose()? })
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    /// How many there are.
    #[inline(always)]
    pub fn count(&self) -> usize {
        self.all.len()
    }

    /// So many members they are for.
    pub fn members(&self) -> usize {
        self.members
    }

    /// All of them, in the order of the class.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.all.iter().map(|(name, _)| &**name)
    }

    #[inline(always)]
    pub fn find(&self, name: &[u8]) -> Option<Want> {
        match self.find_exact(name) {
            None => self.plain.as_ref()?.find_plain(name),
            found => found,
        }
    }

    #[inline(always)]
    pub fn find_exact(&self, name: &[u8]) -> Option<Want> {
        let size = self.table.len();
        let mut at = hash(name) as usize % size;
        // There always is a free place, because the table is twice as large as it has to be.
        while let Some((known, want)) = self.all.get(self.table[at] as usize) {
            if known.as_bytes() == name {
                return Some(*want);
            }
            at = (at + 1) % size;
        }
        None
    }

    /// Where this name comes in the class. This is only for members that have several names.
    pub fn place_of(&self, name: &[u8]) -> usize {
        if self.count() == self.members {
            return 0;
        }
        self.all.iter().position(|(known, _)| known.as_bytes() == name).unwrap_or_default()
    }

    #[cold]
    #[inline(never)]
    fn find_plain(&self, name: &[u8]) -> Option<Want> {
        // The same as `plain`, but most names do not need a new string for this.
        let (mut short, mut count) = ([0; 64], 0);
        if name.len() <= short.len() && name.is_ascii() {
            for byte in name.iter().filter(|byte| byte.is_ascii_alphanumeric()) {
                short[count] = byte.to_ascii_lowercase();
                count += 1;
            }
            return self.find_exact(&short[..count]);
        }
        self.find_exact(plain(str::from_utf8(name).ok()?).as_bytes())
    }
}

/// Python thinks that `A | B` is the same as `B | A`. If two types are the same in this way, are all
/// types in them also in the same order?
fn same_order(one: &Bound<'_, PyAny>, other: &Bound<'_, PyAny>) -> bool {
    fn inside<'py>(kind: &Bound<'py, PyAny>) -> Option<Bound<'py, PyTuple>> {
        let args = kind.getattr_opt(intern!(kind.py(), "__args__")).ok().flatten();
        args.and_then(|args| args.cast_into().ok())
    }
    if one.is(other) {
        return true;
    }
    let (Some(one), Some(other)) = (inside(one), inside(other)) else { return true };
    let is_same = |(one, other): (Borrowed<'_, '_, PyAny>, Borrowed<'_, '_, PyAny>)| {
        one.is(&*other) || one.eq(&*other).unwrap_or(false) && same_order(&one, &other)
    };
    one.len() == other.len() && one.iter_borrowed().zip(other.iter_borrowed()).all(is_same)
}

/// How many nodes there are in all plans. The first number is for documents without a type.
static NODES: Mutex<u32> = Mutex::new(1);

/// For which nodes is this true, or for something inside of them?
fn spread(inside: &[Vec<usize>], mut known: Vec<bool>) -> Vec<bool> {
    loop {
        let before = known.clone();
        for (known, inside) in known.iter_mut().zip(inside) {
            *known |= inside.iter().any(|&at| before[at]);
        }
        if known == before {
            return known;
        }
    }
}

impl Plan {
    /// Finds the plan for a type, or makes one. If this `is_raw`, all models of pydantic get the
    /// text of their part. Otherwise, the simple ones are made here.
    #[inline(always)]
    pub fn of<'py>(
        kind: &Bound<'py, PyAny>,
        mode: Mode,
        is_raw: bool,
    ) -> PyResult<Bound<'py, Plan>> {
        static PLANS: [PyOnceLock<Py<PyDict>>; 6] = [const { PyOnceLock::new() }; 6];
        /// If somebody makes new types all the time, they do not stay forever.
        const MOST: usize = 1024;
        let py = kind.py();
        let plans = &PLANS[2 * mode as usize + is_raw as usize];
        let plans = plans.get_or_init(py, || PyDict::new(py).unbind()).bind(py);
        // Some types have something in them that cannot be a key.
        let (mut key, mut known) = (kind.clone(), plans.get_item(kind));
        if let Ok(Some(plan)) = &known
            && !plan.cast::<Plan>()?.get().has_order_of(kind)
        {
            // Python thinks that `A | B` is the same as `B | A`.
            key = types(py)?.call_method1(intern!(py, "ordered"), (kind,))?;
            known = plans.get_item(&key);
        }
        if let Ok(Some(plan)) = &known {
            let plan = plan.cast::<Plan>()?;
            if plan.get().is_current(py) {
                return Ok(plan.clone());
            }
        }
        let plan = Bound::new(py, Plan::new(kind, mode, is_raw)?)?;
        if known.is_ok() {
            if plans.len() >= MOST {
                plans.clear();
            }
            plans.set_item(key, &plan)?;
        }
        Ok(plan)
    }

    #[cold]
    #[inline(never)]
    fn new(kind: &Bound<'_, PyAny>, mode: Mode, is_raw: bool) -> PyResult<Self> {
        let py = kind.py();
        let name = match mode {
            Mode::Strict => "strict",
            Mode::Careful => "careful",
            Mode::Loose => "loose",
        };
        let described = types(py)?.call_method1(intern!(py, "describe"), (kind, name, is_raw))?;
        type Models = Vec<(Py<PyMappingProxy>, Py<PyAny>)>;
        type All<'py> = (Bound<'py, PyList>, usize, bool, bool, Models, bool, Vec<Described>);
        let (nodes, root, is_quiet, makes_models, models, is_ordered, alone) =
            described.extract::<All>()?;
        let (models, order) = (models.into(), is_ordered.then(|| kind.clone().unbind()));
        let first = numbers_for(nodes.len())
            .ok_or_else(|| PyMemoryError::new_err("there have been too many types"))?;
        // What can be done with each node has to be known before the others can say it.
        let ways = nodes.iter().map(|node| ways_of(&node)).collect::<PyResult<Vec<_>>>()?;
        let want =
            |number: usize| Want { node: first + number as u32, slot: 0, ways: ways[number] };
        let nodes = nodes.iter().map(|node| Node::new(&node, mode, &want));
        let mut nodes = nodes.collect::<PyResult<Box<[_]>>>()?;
        let at = |want: Want| (want.node - first) as usize;
        let inside = nodes.iter().map(|node| node.inside().into_iter().map(at).collect());
        let inside = inside.collect::<Vec<Vec<usize>>>();
        let have_names = spread(&inside, nodes.iter().map(Node::knows_names).collect());
        let is_union = |node: &Node| matches!(node.object, Object::Several(_)) || node.is_choice();
        let has_unions = nodes.iter().any(is_union);
        let is_open = |node: &Node| node.is_choice() || has_unions && node.keeps_others();
        let have_choices = spread(&inside, nodes.iter().map(is_open).collect());
        let have_models = spread(&inside, nodes.iter().map(Node::is_model).collect());
        for (i, node) in nodes.iter_mut().enumerate() {
            node.has_names = have_names[i];
            node.has_choices = have_choices[i];
            node.has_models = have_models[i];
        }
        for i in 0..nodes.len() {
            let Object::Several(several) = &nodes[i].object else { continue };
            let inside = several.inside(&nodes, &at);
            let rules = |choice: &Choice| (at(choice.want), choice.rules(&nodes, &at));
            let rules: Vec<_> = several.choices.iter().map(rules).collect();
            if let Object::Several(several) = &mut nodes[i].object {
                several.is_deep = inside.iter().any(|inside| !inside.is_empty());
                for (choice, inside) in several.choices.iter_mut().zip(inside) {
                    choice.inside = inside;
                }
            }
            for (class, rules) in rules {
                nodes[class].rules = rules;
            }
        }
        for class in alone {
            let words = class.1.len().div_ceil(64);
            let choice = Choice::new(class, words, mode, &want)?;
            nodes[at(choice.want)].rules = choice.rules(&nodes, &at);
        }
        let root = want(root);
        Ok(Plan { mode, nodes, first, root, is_quiet, makes_models, has_unions, models, order })
    }

    /// Is this the right plan for a type that is the same for Python?
    #[inline(always)]
    fn has_order_of(&self, kind: &Bound<'_, PyAny>) -> bool {
        self.order.as_ref().is_none_or(|order| same_order(order.bind(kind.py()), kind))
    }

    /// Are the models still what they were when this was made?
    #[inline(always)]
    fn is_current(&self, py: Python<'_>) -> bool {
        for (attributes, known) in &self.models {
            let name = intern!(py, "__pydantic_validator__");
            if !attributes.bind(py).as_any().get_item(name).is_ok_and(|now| now.is(known)) {
                return false;
            }
        }
        true
    }

    /// The number of its node in the list of `describe`.
    pub fn number_of(&self, want: Want) -> u32 {
        want.node - self.first
    }

    #[inline(always)]
    pub fn node(&self, want: Want) -> &Node {
        &self.nodes[(want.node.wrapping_sub(self.first)) as usize]
    }

    /// Does this know the names of any members?
    pub fn has_names(&self, want: Want) -> bool {
        !want.is_nobody() && self.node(want).has_names
    }

    /// Can only the value tell what is left of something in it?
    pub fn has_choices(&self, want: Want) -> bool {
        !want.is_nobody() && self.node(want).has_choices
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

/// The package `boltjson._typed`.
pub(crate) fn types(py: Python<'_>) -> PyResult<&Bound<'_, PyAny>> {
    static TYPES: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
    let package = TYPES.get_or_try_init(py, || {
        let package = py.import("boltjson")?.call_method0("_with_types")?;
        PyResult::Ok(package.unbind())
    })?;
    Ok(package.bind(py))
}

/// Takes so many numbers that nobody had before. Returns the first one of them.
fn numbers_for(count: usize) -> Option<u32> {
    let mut all = NODES.lock().ok()?;
    let first = *all;
    *all = first.checked_add(u32::try_from(count).ok()?).filter(|&next| next < u32::MAX)?;
    Some(first)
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
    let kinds = [(6, Want::LIST, Want::LIST_RAW), (7, Want::OBJECT, Want::OBJECT_OPEN)];
    for (i, fits, more) in kinds {
        let kind = node.get_item(i)?;
        if !kind.is_none() {
            all |= match kind.get_item(0)?.extract::<String>()?.as_str() {
                "raw" | "several" => fits | more,
                "names" if kind.get_item(1)?.is_truthy()? => fits | more,
                _ => fits,
            };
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
        "json" if way.get_item(2)?.is_truthy()? => Want::ALONE,
        "table" if !way.get_item(2)?.is_none() => Want::ALONE,
        "then" => Want::ALONE | inside(&way.get_item(1)?)?,
        "same" | "changed" => inside(&way.get_item(1)?)?,
        "first" => {
            let ways = way.get_item(1)?.try_iter()?.map(|way| inside(&way?));
            ways.collect::<PyResult<Vec<_>>>()?.into_iter().fold(0, |all, bits| all | bits)
        }
        _ => 0,
    })
}

/// A function or a class, or nothing if this is None.
fn optional(value: Bound<'_, PyAny>) -> Option<Py<PyAny>> {
    (!value.is_none()).then(|| value.unbind())
}

impl Node {
    fn new(node: &Bound<'_, PyAny>, mode: Mode, want: &impl Fn(usize) -> Want) -> PyResult<Self> {
        let get = |i: usize| node.get_item(i);
        let list = List::new(&get(6)?, want)?;
        // With `repair=True`, the changes in a list are counted.
        let pack = if mode == Mode::Loose { None } else { list.pack(node.py())? };
        Ok(Node {
            says: get(0)?.extract()?,
            null: Way::new(&get(1)?)?,
            boolean: Way::new(&get(2)?)?,
            whole: Way::new(&get(3)?)?,
            float: Way::new(&get(4)?)?,
            string: Way::new(&get(5)?)?,
            list,
            pack,
            object: Object::new(&get(7)?, mode, want)?,
            fits: get(8)?.extract()?,
            // These are only clear when all of them are there.
            has_names: false,
            has_choices: false,
            has_models: false,
            rules: Rules::default(),
        })
    }

    /// Is this a class that cannot be made without this member?
    pub fn needs(&self, member: Want) -> bool {
        let slot = member.slot();
        self.rules.needed.get(slot / 64).is_some_and(|bits| bits & 1 << (slot % 64) != 0)
    }

    /// Which kinds of values it takes, see `Choice::kinds`.
    pub fn kinds(&self) -> u8 {
        let ways = [&self.null, &self.boolean, &self.whole, &self.float, &self.string];
        let mut all = ways.map(|way| !matches!(way, Way::Never)).to_vec();
        all.push(!matches!(self.list, List::Never));
        all.push(!matches!(self.object, Object::Never));
        all.iter().enumerate().fold(0, |kinds, (i, &takes)| kinds | (takes as u8) << i)
    }

    /// Everything that is wanted of the values in it.
    fn inside(&self) -> Vec<Want> {
        let mut all = match &self.list {
            List::Never => Vec::new(),
            List::Usual(item, _)
            | List::Models { parts: item, .. }
            | List::Set(item)
            | List::FrozenSet(item)
            | List::Tuple(item)
            | List::Only(item) => vec![*item],
            List::Row { items, .. } | List::Raw { items, .. } => items.to_vec(),
        };
        match &self.object {
            Object::Dict { value, .. } => all.push(*value),
            Object::Several(several) => {
                all.extend(several.choices.iter().map(|choice| choice.want));
                all.extend(several.other.iter().map(|(dict, _)| *dict));
                // Models can be in there that are no choice, because only pydantic knows what to do
                // if the member that tells them apart is missing.
                let told = several.tag.iter().flat_map(|(_, classes)| &classes.all);
                all.extend(told.map(|(_, class)| *class));
            }
            object => {
                if let Some(members) = object.members() {
                    all.extend(members.all.iter().map(|(_, want)| *want));
                }
                if let Some(parts) = object.parts() {
                    all.extend(parts.other.iter().chain(&parts.classes));
                }
            }
        }
        all.retain(|want| !want.is_nobody());
        all
    }

    /// A class without any members also knows something: that it takes none.
    fn knows_names(&self) -> bool {
        match &self.object {
            Object::Several(several) => !several.choices.is_empty() || several.tag.is_some(),
            object => object.knows_names(),
        }
    }

    fn is_choice(&self) -> bool {
        self.object.parts().is_some_and(|parts| !parts.classes.is_empty())
    }

    /// Does somebody else keep the members that this does not know? Some versions of pydantic leave
    /// a few of them out.
    fn keeps_others(&self) -> bool {
        self.object.parts().is_some_and(|parts| parts.keeps && !parts.members.is_empty())
    }

    fn is_model(&self) -> bool {
        matches!(self.object, Object::Pydantic(_))
    }
}

impl Way {
    /// What the type says by itself, and what there is besides that with `repair=True`.
    pub fn parts(&self) -> (&Way, &[Way]) {
        let is_new = |way: &Way| matches!(way, Way::Changed(_) | Way::Perhaps);
        match self {
            Way::First(ways) => match ways.iter().position(is_new) {
                None => (self, &[]),
                Some(0) => (&Way::Never, ways),
                Some(at) => (&ways[0], &ways[at..]),
            },
            way if is_new(way) => (&Way::Never, std::slice::from_ref(way)),
            way => (way, &[]),
        }
    }

    fn new(way: &Bound<'_, PyAny>) -> PyResult<Self> {
        if way.is_none() {
            return Ok(Way::Never);
        }
        let get = |i: usize| way.get_item(i);
        let function = || PyResult::Ok(get(1)?.unbind());
        let inside = || PyResult::Ok(Box::new(Way::new(&get(1)?)?));
        Ok(match get(0)?.extract::<String>()?.as_str() {
            "keep" => Way::Keep,
            "float" => Way::Float,
            "digits" => Way::Digits(function()?),
            "table" => Way::Table(get(1)?.cast_into::<PyDict>()?.unbind(), optional(get(2)?)),
            "call" => Way::Call(function()?),
            "number" => Way::Number(function()?),
            "datetime" => Way::DateTime,
            "moment" => Way::Moment(get(1)?.cast_into::<PyDict>()?.unbind(), get(2)?.unbind()),
            "date" => Way::Date,
            "time" => Way::Time,
            "uuid" => Way::Uuid(Uuid { class: function()?, parts: get(2)?.extract()? }),
            "first" => {
                let ways = get(1)?.try_iter()?.map(|way| Way::new(&way?));
                Way::First(ways.collect::<PyResult<_>>()?)
            }
            "try" => Way::Try(function()?),
            "then" => Way::Then(inside()?, get(2)?.unbind()),
            "json" => Way::Json(function()?),
            "between" => Way::Between(get(1)?.extract()?, get(2)?.extract()?),
            "within" => Way::Within {
                low: get(1)?.extract()?,
                high: get(2)?.extract()?,
                is_low_open: get(3)?.extract()?,
                is_high_open: get(4)?.extract()?,
            },
            "length" => Way::Length(get(1)?.extract()?, get(2)?.extract()?),
            "same" => Way::Same(inside()?),
            "changed" => Way::Changed(inside()?),
            "perhaps" => Way::Perhaps,
            other => return Err(PyTypeError::new_err(format!("what is `{other}`?"))),
        })
    }
}

impl List {
    /// Can the numbers of this list go right into an array? See `Arrays` in `values.py`.
    fn pack(&self, py: Python<'_>) -> PyResult<Option<Pack>> {
        let List::Usual(_, Some(make)) = self else { return Ok(None) };
        let Some(pack) = make.bind(py).getattr_opt(intern!(py, "boltjson_pack"))? else {
            return Ok(None);
        };
        Ok(match pack.extract::<Option<String>>()?.as_deref() {
            Some("double") => Some(Pack::Double),
            Some("single") => Some(Pack::Single),
            Some("whole") => Some(Pack::Whole),
            Some("short") => Some(Pack::Short),
            _ => None,
        })
    }

    fn new(list: &Bound<'_, PyAny>, want: &impl Fn(usize) -> Want) -> PyResult<Self> {
        if list.is_none() {
            return Ok(List::Never);
        }
        let get = |i: usize| list.get_item(i);
        let item = || PyResult::Ok(want(get(1)?.extract()?));
        Ok(match get(0)?.extract::<String>()?.as_str() {
            "list" => List::Usual(item()?, optional(get(2)?)),
            "models" => List::Models {
                parts: item()?,
                make: get(2)?.unbind(),
                make_all: get(3)?.unbind(),
                then: optional(get(4)?),
            },
            "set" => List::Set(item()?),
            "frozenset" => List::FrozenSet(item()?),
            "tuple" => List::Tuple(item()?),
            "only" => List::Only(item()?),
            "row" => {
                let items = get(1)?.extract::<Vec<usize>>()?.into_iter().map(want);
                let needed = get(2)?.extract()?;
                List::Row { items: items.collect(), needed, class: optional(get(3)?) }
            }
            "raw" => {
                let items = get(2)?.extract::<Vec<usize>>()?.into_iter().map(want);
                List::Raw { read: get(1)?.unbind(), items: items.collect() }
            }
            other => return Err(PyTypeError::new_err(format!("what is `{other}`?"))),
        })
    }
}

impl Object {
    /// The members that it knows, if it has a place for each of them.
    pub fn members(&self) -> Option<&Names> {
        match self {
            Object::Class(Class { members, .. })
            | Object::Pydantic(Pydantic { members, .. })
            | Object::TypedDict { members, .. }
            | Object::Named { members, .. }
            | Object::Open { members, .. } => Some(members),
            Object::Raw { parts, .. } | Object::Names(parts) => Some(&parts.members),
            Object::Dict { .. } | Object::Several(_) | Object::Never => None,
        }
    }

    /// What is known about it, if somebody else reads it.
    pub fn parts(&self) -> Option<&Parts> {
        match self {
            Object::Raw { parts, .. } | Object::Names(parts) => Some(parts),
            _ => None,
        }
    }

    /// If this is nothing but a dict: what all of its values are.
    pub fn values(&self) -> Option<Want> {
        match self {
            Object::Dict { value, .. } => Some(*value),
            object => object.parts().filter(|parts| parts.members.is_empty())?.other,
        }
    }

    /// Does it refuse an object that has members with other names?
    pub fn refuses(&self) -> bool {
        matches!(self, Object::Open { keeps: None, .. })
    }

    /// Does it keep all members, whatever their names are?
    pub fn keeps_all(&self) -> bool {
        match self {
            Object::Dict { .. } => true,
            Object::Pydantic(Pydantic { others, .. }) => others.is_some(),
            Object::Raw { parts, .. } | Object::Names(parts) => parts.keeps,
            Object::Open { keeps, .. } => *keeps == Some(true),
            _ => false,
        }
    }

    /// Does it take anything, so it says nothing about what an object is?
    pub fn knows_names(&self) -> bool {
        self.members().is_some_and(|members| !members.is_empty() || !self.keeps_all())
    }

    fn new(object: &Bound<'_, PyAny>, mode: Mode, want: &impl Fn(usize) -> Want) -> PyResult<Self> {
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
        let plain = |members: Vec<(String, usize)>, same: &Same| {
            let places = places(members.iter().map(|(name, _)| name), same);
            let place = |(name, node): (String, usize)| {
                let slot = places[&name] as u16;
                (name, Want { slot, ..want(node) })
            };
            members.into_iter().map(place).collect::<Vec<_>>()
        };
        let new = |members| Names::new(members, mode);
        // Both that somebody else reads have these at the same places.
        let parts = || {
            let intern = |name: &String| PyString::intern(object.py(), name).unbind();
            let members = plain(members(2)?, &get(4)?.extract()?);
            let called = get(5)?.extract::<HashMap<String, String>>()?;
            let called = members.iter().map(|(name, _)| called.get(name).unwrap_or(name));
            let called = called.map(intern).collect();
            let kinds = get(6)?.extract::<Vec<(usize, Option<Py<PyAny>>, Vec<String>)>>()?;
            let (classes, kinds): (Vec<_>, Vec<_>) = kinds
                .into_iter()
                .map(|(node, class, needed)| {
                    (node, Kind { class, needed: needed.iter().map(intern).collect() })
                })
                .unzip();
            PyResult::Ok(Parts {
                members: new(members)?,
                other: get(3)?.extract::<Option<usize>>()?.map(want),
                keeps: get(7)?.extract()?,
                called,
                classes: classes.into_iter().map(want).collect(),
                kinds: kinds.into(),
            })
        };
        Ok(match get(0)?.extract::<String>()?.as_str() {
            "dict" => Object::Dict {
                value: want(get(1)?.extract()?),
                name: get(2)?.extract::<Option<usize>>()?.map(want),
                then: optional(get(3)?),
            },
            "typed dict" => Object::TypedDict {
                members: new(plain(members(1)?, &Same::new()))?,
                needed: names(2)?,
            },
            "named" => Object::Named {
                class: get(1)?.unbind(),
                members: new(plain(members(2)?, &Same::new()))?,
                needed: names(3)?,
            },
            "several" => Object::Several(Several::new(object, mode, want)?),
            "model" => {
                let places = get(3)?.extract::<Vec<(u16, bool)>>()?.into_iter();
                let place = |((name, node), (slot, is_shared)): ((String, usize), (u16, bool))| {
                    if slot as usize == Want::OTHERS {
                        return (name, Want::NOBODY);
                    }
                    let mut want = Want { slot, ..want(node) };
                    if is_shared {
                        // It has to come each time, or nobody would see that it is there twice.
                        want.ways |= Want::SHARED | Want::ALONE;
                    }
                    (name, want)
                };
                let members = members(2)?.into_iter().zip(places).map(place).collect();
                let (names, defaults) = (names(4)?, get(5)?.cast_into::<PyDict>()?);
                let made = get(6)?.extract::<Vec<String>>()?;
                let others = get(7)?.extract::<String>()?;
                let (py, start) = (object.py(), PyDict::new(object.py()));
                let mut missing = Vec::new();
                for name in &names {
                    let (value, text) = (defaults.get_item(name)?, name.bind(py).to_str()?);
                    let is_made = made.iter().any(|made| made == text);
                    start.set_item(name, value.as_ref().filter(|_| !is_made))?;
                    missing.push(match value {
                        None => Missing::Never,
                        Some(function) if is_made => Missing::Made(function.unbind()),
                        Some(_) => Missing::Same,
                    });
                }
                Object::Pydantic(Pydantic {
                    make: optional(get(1)?),
                    start: start.unbind(),
                    members: Names::new(members, mode)?,
                    names,
                    missing: missing.into(),
                    is_closed: others == "forbid",
                    others: (others == "allow").then(|| Want { slot: u16::MAX, ..want(0) }),
                })
            }
            "raw" => Object::Raw { read: get(1)?.unbind(), parts: parts()? },
            "names" => Object::Names(parts()?),
            "open" => {
                let left_out = get(4)?.extract::<Vec<String>>()?;
                let mut members = plain(members(1)?, &get(3)?.extract()?);
                for (name, want) in &mut members {
                    if left_out.contains(name) {
                        want.ways |= Want::LEFT_OUT;
                    }
                }
                Object::Open {
                    members: new(members)?,
                    other: want(0),
                    then: get(2)?.unbind(),
                    keeps: get(5)?.extract()?,
                }
            }
            "class" => {
                let texts = get(3)?.extract::<Vec<String>>()?;
                let defaults = get(5)?.cast_into::<PyDict>()?;
                let left_out = get(9)?.extract::<Vec<String>>()?;
                let mut wants = Vec::new();
                for (name, node) in members(2)? {
                    let slot = texts.iter().position(|text| *text == name).unwrap_or(0) as u16;
                    let mut want = Want { slot, ..want(node) };
                    if left_out.contains(&name) {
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
                    new: class.getattr(intern!(class.py(), "__new__"))?.unbind(),
                    only: PyTuple::new(class.py(), [&class])?.unbind(),
                    class: class.unbind(),
                    members: Names::new(wants, mode)?,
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
