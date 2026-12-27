//! Documents whose types are known, read by us and by a program that is as simple as possible.
//!
//! Many of the types have members with the same names, and their objects come at the same places
//! and inside of each other. What was learned about one of them must never be used for another one,
//! whatever was read before.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use boltjson::__open::{Ahead, Maker, Memory, Wide};
use boltjson::Error;
use boltjson::lab::{Level, open_with};

/// What a value can be. Everything else is an error.
#[derive(Debug, Default)]
struct Type {
    null: bool,
    whole: bool,
    float: bool,
    /// Numbers come with all of their digits.
    exact: bool,
    text: bool,
    /// Texts become something that shows which type they had.
    marked: bool,
    /// Each object gets a value that was made for it.
    alone: bool,
    list: Option<List>,
    object: Option<Object>,
    /// The error for a value that does not fit has this number, and does it say very little?
    says: Option<(usize, bool)>,
    /// One of its values is there most of the time, once in so many times it is another one.
    odd: usize,
    usual: usize,
}

#[derive(Debug)]
enum List {
    Of(usize),
    /// Each item has a type of its own.
    Row(Vec<usize>),
    /// Somebody else makes it out of its text.
    Raw,
}

#[derive(Debug)]
enum Object {
    /// The name and the type of each member, and whether it is needed. The name can also be in
    /// another style, but that only counts if the right one is not in the same object.
    Class(Vec<(&'static str, usize, bool)>),
    /// It can have any names.
    Map(usize),
    /// Of these classes, it is the one that knows the most members, out of those that it fits.
    OneOf(Vec<usize>),
    /// Of these, it is the one where the fewest members are missing or `null`. To find that out,
    /// the object has to be read as each of them.
    Best(Vec<usize>),
    /// Of these, it is the last one that it fits. It is also read as all others that it fits, and
    /// each time, the maker only says afterwards that there is something better.
    Last(Vec<usize>),
    /// Somebody else makes it out of its text.
    Raw,
}

#[derive(Clone, Debug, PartialEq)]
enum Value {
    Nothing,
    Null,
    Whole(i64),
    Digits(String),
    Float(f64),
    Text(String),
    List(Vec<Value>),
    /// For both of these, the last one says if there is nothing at all in the object.
    Map(Vec<(Rc<str>, Value)>, bool),
    /// With the number of its class.
    Object(usize, Vec<Value>, bool),
    Raw(String),
}

/// What a value has to become.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Want {
    /// The type after this one.
    number: usize,
    slot: usize,
    is_used: bool,
    /// The name of this member was in another style.
    is_loose: bool,
    /// There could be something better for this object.
    is_open: bool,
}

const NOBODY: Want =
    Want { number: usize::MAX, slot: 0, is_used: false, is_loose: false, is_open: false };

fn wants(number: usize) -> Want {
    Want { number: number + 1, is_used: true, ..Want::default() }
}

#[derive(Clone, Debug, PartialEq)]
enum Problem {
    Json(Error),
    Unfit,
    /// The same with what the type says about it.
    Says(usize, bool),
    /// It is fine, but something else could be better.
    Open,
}

impl From<Error> for Problem {
    fn from(error: Error) -> Self {
        Problem::Json(error)
    }
}

impl From<std::str::Utf8Error> for Problem {
    fn from(_: std::str::Utf8Error) -> Self {
        unreachable!("all texts are UTF-8")
    }
}

#[derive(Clone)]
enum Members {
    Nobody,
    Class(usize, Vec<Value>),
    Map(Vec<(Rc<str>, Value)>),
}

type Model = (Members, Vec<(Rc<str>, Want)>);
type Known = Memory<Rc<str>, Model, Value, Want>;

/// It can make objects whose shape is known in two ways.
struct Strict<'t, const AT_ONCE: bool> {
    types: &'t [Type],
    text: &'t str,
    /// If this is not 0, documents of different types are at different places.
    purpose: u64,
    /// What an object is not, although it was tried.
    failed: HashSet<(usize, usize, usize)>,
    /// What it could be, if there was nothing better.
    passed: Vec<(usize, usize, usize)>,
    /// The objects that are read as one class after the other right now.
    tries: Vec<Try>,
    /// What came out for those that are over. If there is nothing, none of the classes fits.
    decided: HashMap<(usize, usize), Option<usize>>,
    /// The engine says that there is nothing in this object.
    is_empty: bool,
}

/// An object that has to be read as each of some classes.
struct Try {
    start: usize,
    /// What was wanted of it.
    number: usize,
    now: usize,
    /// The next one is at the end.
    left: Vec<usize>,
    /// The best one so far, and how bad that is.
    best: Option<(usize, usize)>,
}

/// How bad an object is for its class. Nothing is better than 0.
fn cost(object: &Value) -> usize {
    let Value::Object(_, members, _) = object else { unreachable!() };
    members.iter().filter(|value| matches!(value, Value::Nothing | Value::Null)).count()
}

type Result<T> = std::result::Result<T, Problem>;

/// The text without the spaces between the values. There are none in our strings.
fn compact(text: &str) -> String {
    text.split_ascii_whitespace().collect()
}

/// The same with the names as they are meant. Only these have escapes.
fn resolved(text: &str) -> String {
    let mut parts = text.split("\\u");
    let mut out = parts.next().unwrap().to_owned();
    for part in parts {
        out.push(char::from_u32(u32::from_str_radix(&part[..4], 16).unwrap()).unwrap());
        out.push_str(&part[4..]);
    }
    out
}

/// What somebody else makes of the text of a list or an object. There is one name that does not
/// fit.
fn of_others(text: String) -> Option<Value> {
    (!text.contains("nobody")).then_some(Value::Raw(text))
}

/// Goes into all lists and objects inside of the one that starts here. Returns its text without the
/// spaces.
fn walk(ahead: &mut dyn Ahead, text: &str, start: usize) -> String {
    let (open, close) = if text[start..].starts_with('{') { ('{', '}') } else { ('[', ']') };
    let (mut out, mut count, mut was_last) = (String::from(open), 0, false);
    let back = ahead.go_into(start);
    loop {
        let value = if open == '{' {
            let Some((name, value)) = ahead.member() else { break };
            out.push_str(if count > 0 { ",\"" } else { "\"" });
            out.push_str(str::from_utf8(name).unwrap());
            out.push_str("\":");
            value
        } else {
            let Some(value) = ahead.item() else { break };
            out.push_str(if count > 0 { "," } else { "" });
            value
        };
        let value = str::from_utf8(value).unwrap().to_owned();
        let place = ahead.place() - value.len();
        assert_eq!(text[place..ahead.place()], value);
        match value.starts_with(['{', '[']) {
            true => out.push_str(&walk(ahead, text, place)),
            false => out.push_str(&value),
        }
        assert_eq!(ahead.place(), place + value.len());
        assert!(!was_last);
        was_last = ahead.is_last();
        count += 1;
    }
    assert_eq!(was_last, count > 0);
    ahead.go_back(back);
    out.push(close);
    out
}

/// Which member of a class this name is for, and if that depends on the others.
fn slot_of(members: &[(&str, usize, bool)], name: &str) -> Option<(usize, bool)> {
    let place = |is_it: &dyn Fn(&str) -> bool| members.iter().position(|(known, ..)| is_it(known));
    let loose = || place(&|known| in_another_style(known) == name);
    place(&|known| known == name).map(|slot| (slot, false)).or(loose().map(|slot| (slot, true)))
}

/// In which order the classes are tried for an object with these members.
fn best_first(types: &[Type], classes: &[usize], names: &[String]) -> Vec<usize> {
    let members = |class: usize| match &types[class].object {
        Some(Object::Class(members)) => members,
        _ => unreachable!(),
    };
    let has =
        |name: &str| names.iter().any(|known| known == name || known == in_another_style(name));
    let mut best: Vec<_> = classes.to_vec();
    best.retain(|&class| members(class).iter().all(|&(name, _, needed)| !needed || has(name)));
    // This keeps the order of those that are equal.
    best.sort_by_key(|&class| {
        let count = members(class).iter().filter(|(name, ..)| has(name)).count();
        (usize::MAX - count, members(class).len())
    });
    best
}

impl<'t, const AT_ONCE: bool> Strict<'t, AT_ONCE> {
    fn kind(&self, want: Want) -> Option<&'t Type> {
        let types = self.types;
        want.is_used.then(|| &types[want.number - 1])
    }

    fn make(&self, want: Want, value: impl FnOnce(&Type) -> Option<Value>) -> Result<Value> {
        match self.kind(want) {
            Some(kind) => value(kind).ok_or(match kind.says {
                Some((number, is_vague)) => Problem::Says(number, is_vague),
                None => Problem::Unfit,
            }),
            None => Ok(Value::Nothing),
        }
    }

    /// What this object can be, without what it is not.
    fn choices(&self, start: usize, want: Want, ahead: &mut dyn Ahead) -> Vec<usize> {
        let mut names = Vec::new();
        while let Some((name, _)) = ahead.member() {
            names.push(str::from_utf8(name).unwrap().to_owned());
        }
        if start % 4 == 1 {
            // Everything in it can be seen from here.
            let (place, all) = (ahead.place(), walk(ahead, self.text, start));
            assert!(resolved(&compact(&self.text[start..])).starts_with(&all), "{all}");
            assert_eq!(ahead.place(), place);
        }
        let kind = &self.kind(want).unwrap().object;
        let Some(Object::OneOf(classes) | Object::Best(classes) | Object::Last(classes)) = kind
        else {
            unreachable!()
        };
        let mut best = best_first(self.types, classes, &names);
        best.retain(|&class| !self.failed.contains(&(start, want.number, class)));
        if let Some(Object::Last(_)) = kind {
            let passed = self.passed.iter().filter(|one| (one.0, one.1) == (start, want.number));
            let passed: Vec<_> = passed.map(|one| one.2).collect();
            best.retain(|class| !passed.contains(class));
            best.extend(passed.last().filter(|_| best.is_empty()));
        }
        best
    }

    /// The next class that an object is read as to find the best one, or that one if there are no
    /// more.
    fn next_try(
        &mut self,
        start: usize,
        want: Want,
        failed: Option<Want>,
        ahead: &mut dyn Ahead,
    ) -> Result<Want> {
        let number = want.number;
        if self.decided.get(&(start, number)) == Some(&None) {
            return Err(Problem::Unfit);
        }
        match failed {
            Some(failed) => {
                // Those that are inside of it are over, too.
                let is_other = |this: &Try| (this.start, this.number) != (start, number);
                while self.tries.last().is_some_and(is_other) {
                    self.tries.pop();
                }
                assert_eq!(self.tries.last().unwrap().now + 1, failed.number);
            }
            None => {
                let mut left = self.choices(start, want, ahead);
                left.reverse();
                self.tries.push(Try { start, number, now: 0, left, best: None });
            }
        }
        let this = self.tries.last_mut().unwrap();
        if let Some(next) = this.left.pop() {
            this.now = next;
            return Ok(Want { number: next + 1, is_open: true, ..want });
        }
        let best = this.best.map(|(_, class)| class);
        self.tries.pop();
        self.decided.insert((start, number), best);
        best.map(|class| Want { number: class + 1, ..want }).ok_or(Problem::Unfit)
    }

    /// This is what has become of the innermost object that could still be something else.
    fn judge(&mut self, value: Value) -> Result<Value> {
        let this = self.tries.last_mut().unwrap();
        assert!(matches!(value, Value::Object(class, ..) if class == this.now));
        let cost = cost(&value);
        if cost == 0 {
            // Nothing can be better than this.
            self.decided.insert((this.start, this.number), Some(this.now));
            self.tries.pop();
            return Ok(value);
        }
        if this.best.is_none_or(|(least, _)| cost < least) {
            this.best = Some((cost, this.now));
        }
        Err(Problem::Open)
    }
}

impl<const AT_ONCE: bool> Maker for Strict<'_, AT_ONCE> {
    type Value = Value;
    type Object = Members;
    type Name = Rc<str>;
    type Model = Model;
    type Kept = Value;
    type Want = Want;
    type Error = Problem;

    const WIDE: usize = 1;

    fn null(&mut self, want: Want) -> Result<Value> {
        self.make(want, |kind| kind.null.then_some(Value::Null))
    }
    fn boolean(&mut self, _: bool, want: Want) -> Result<Value> {
        self.make(want, |_| None)
    }
    fn whole(&mut self, number: i64, want: Want) -> Result<Value> {
        self.make(want, |kind| kind.number(&number.to_string()))
    }
    fn large(&mut self, digits: &str, want: Want) -> Result<Value> {
        self.make(want, |kind| kind.number(digits))
    }
    fn float(&mut self, number: f64, want: Want) -> Result<Value> {
        self.make(want, |kind| kind.float.then_some(Value::Float(number)))
    }
    fn string(&mut self, text: &[u8]) -> Result<Value> {
        Ok(Value::Text(str::from_utf8(text)?.to_owned()))
    }
    fn wide(&mut self, text: Wide<'_>) -> Result<Value> {
        let units = match text {
            Wide::Bytes(text) => text.iter().map(|&byte| byte as u16).collect(),
            Wide::Pairs(text) => {
                let units = text.as_chunks().0.iter().map(|&unit| u16::from_ne_bytes(unit));
                units.skip(1).collect::<Vec<_>>()
            }
        };
        Ok(Value::Text(String::from_utf16(&units).unwrap()))
    }
    fn keep(&mut self, string: &Value) -> Value {
        string.clone()
    }
    fn again(&mut self, string: &Value) -> Value {
        string.clone()
    }
    fn list(&mut self, items: impl ExactSizeIterator<Item = Value>, want: Want) -> Result<Value> {
        let items: Vec<_> = items.collect();
        self.make(want, |kind| match &kind.list {
            Some(List::Row(kinds)) if kinds.len() != items.len() => None,
            Some(_) => Some(Value::List(items)),
            None => None,
        })
    }
    fn floats<const N: usize>(&mut self, numbers: [f64; N], want: Want) -> Result<Value> {
        match self.kind(want).map(|kind| &kind.list) {
            Some(Some(List::Of(item))) if !self.types[*item].exact => {
                let items = numbers.map(|number| self.float(number, wants(*item)));
                Ok(Value::List(items.into_iter().collect::<Result<_>>()?))
            }
            Some(Some(List::Raw)) => Ok(Value::Nothing),
            _ => Err(Problem::Unfit),
        }
    }
    fn wholes<const N: usize>(&mut self, numbers: [i64; N], want: Want) -> Result<Value> {
        match self.kind(want).map(|kind| &kind.list) {
            Some(Some(List::Of(item))) if !self.types[*item].exact => {
                let items = numbers.map(|number| self.whole(number, wants(*item)));
                Ok(Value::List(items.into_iter().collect::<Result<_>>()?))
            }
            Some(Some(List::Raw)) => Ok(Value::Nothing),
            _ => Err(Problem::Unfit),
        }
    }
    fn name(&mut self, text: &[u8], _often: bool, _: Want) -> Result<Rc<str>> {
        Ok(str::from_utf8(text)?.into())
    }
    fn object(&mut self, want: Want) -> Result<Members> {
        Ok(match self.kind(want).map(|kind| kind.object.as_ref().unwrap()) {
            Some(Object::Class(members)) => {
                Members::Class(want.number - 1, vec![Value::Nothing; members.len()])
            }
            Some(Object::Map(_)) => Members::Map(Vec::new()),
            Some(Object::Raw) | None => Members::Nobody,
            Some(_) => panic!("nobody knows yet what this is"),
        })
    }
    fn set(
        &mut self,
        object: &mut Members,
        name: &Rc<str>,
        value: Value,
        member: Want,
    ) -> Result<()> {
        match object {
            Members::Class(_, values) => values[member.slot] = value,
            Members::Map(values) => match values.iter_mut().find(|(known, _)| known == name) {
                Some((_, old)) => *old = value,
                None => values.push((name.clone(), value)),
            },
            Members::Nobody => panic!("nobody uses this"),
        }
        Ok(())
    }
    fn get(&mut self, object: &Members, name: &Rc<str>, member: Want) -> Option<Value> {
        match object {
            Members::Class(_, values) => Some(values[member.slot].clone()),
            Members::Map(values) => {
                values.iter().find(|(known, _)| known == name).map(|(_, value)| value.clone())
            }
            Members::Nobody => None,
        }
    }
    fn count(&mut self, object: &Members) -> usize {
        match object {
            Members::Class(_, values) => values.iter().filter(|v| **v != Value::Nothing).count(),
            Members::Map(values) => values.len(),
            Members::Nobody => 0,
        }
    }
    fn empty(&mut self, want: Want) -> Result<Value> {
        let object = self.object(want)?;
        self.is_empty = true;
        let value = self.finish(object, want);
        self.is_empty = false;
        value
    }
    fn finish(&mut self, object: Members, want: Want) -> Result<Value> {
        let value = self.make(want, |kind| match object {
            Members::Class(number, values) => {
                assert_eq!(number + 1, want.number);
                kind.object_of(number, values, self.is_empty)
            }
            Members::Map(values) => Some(Value::Map(values, self.is_empty)),
            Members::Nobody => Some(Value::Nothing),
        })?;
        if want.is_open { self.judge(value) } else { Ok(value) }
    }
    fn model(&mut self, object: Members, change: &[(&Rc<str>, Want)], _: Want) -> Model {
        (object, change.iter().map(|(name, want)| ((*name).clone(), *want)).collect())
    }
    fn copy(&mut self, model: &Model) -> Result<Members> {
        Ok(model.0.clone())
    }
    fn look_up(&mut self, model: &Model, name: &Rc<str>, member: Want) -> Option<Value> {
        self.get(&model.0, name, member)
    }
    fn nothing(&mut self) -> Value {
        Value::Nothing
    }
    const AT_ONCE: bool = AT_ONCE;
    fn at_once(&mut self, model: &Model, values: &[(u32, Value)], want: Want) -> Result<Value> {
        assert_eq!(values.len(), model.1.len());
        let mut object = model.0.clone();
        for ((name, member), (_, value)) in model.1.iter().zip(values) {
            self.set(&mut object, name, value.clone(), *member)?;
        }
        self.finish(object, want)
    }

    fn uses(&self, want: Want) -> bool {
        want.is_used
    }
    fn is_exact(&self, want: Want) -> bool {
        self.kind(want).is_some_and(|kind| kind.exact)
    }
    fn digits(&mut self, digits: &str, want: Want) -> Result<Value> {
        self.make(want, |kind| kind.number(digits))
    }
    fn text(&mut self, string: Value, want: Want) -> Result<Value> {
        self.make(want, |kind| match string {
            Value::Text(text) => kind.string(text, want.number - 1),
            _ => unreachable!(),
        })
    }
    fn opens(&mut self, want: Want, is_object: bool) -> Result<Want> {
        match self.kind(want) {
            Some(kind) if is_object && kind.object.is_none() => Err(Problem::Unfit),
            Some(kind) if !is_object && kind.list.is_none() => Err(Problem::Unfit),
            _ => Ok(want),
        }
    }
    const CHOOSES: bool = true;
    fn is_open(&self, want: Want) -> bool {
        let object = self.kind(want).and_then(|kind| kind.object.as_ref());
        !matches!(object, None | Some(Object::Class(_) | Object::Map(_)))
    }
    fn known(&mut self, start: usize, want: Want) -> Option<Want> {
        let class = (*self.decided.get(&(start, want.number))?)?;
        Some(Want { number: class + 1, ..want })
    }
    fn choose(
        &mut self,
        start: usize,
        want: Want,
        failed: Option<Want>,
        ahead: &mut dyn Ahead,
    ) -> Result<Want> {
        if self.needs_text(want, true) {
            return if failed.is_none() { Ok(want) } else { Err(Problem::Unfit) };
        }
        if let Some(Type { object: Some(Object::Best(_)), .. }) = self.kind(want) {
            return self.next_try(start, want, failed, ahead);
        }
        let failed = failed.map(|failed| (start, want.number, failed.number - 1));
        if let Some(failed) = failed.filter(|failed| self.passed.last() != Some(failed)) {
            assert!(self.failed.insert(failed), "once is enough");
        }
        match self.choices(start, want, ahead).first() {
            Some(class) => Ok(Want { number: class + 1, ..want }),
            None => Err(Problem::Unfit),
        }
    }
    fn is_unfit(&self, problem: &Problem) -> bool {
        !matches!(problem, Problem::Json(_))
    }
    fn is_vague(&self, problem: &Problem) -> bool {
        matches!(problem, Problem::Says(_, true))
    }
    fn is_sure(&mut self, start: usize, want: Want) -> bool {
        self.passed.iter().any(|one| (one.0, one.1) == (start, want.number))
            || self.tries.last().is_some_and(|this| this.start == start && this.best.is_some())
    }
    fn has_news(&self) -> bool {
        true
    }
    fn confirm(
        &mut self,
        start: usize,
        want: Want,
        now: Want,
        ahead: &mut dyn Ahead,
    ) -> Result<()> {
        if !matches!(&self.kind(want).unwrap().object, Some(Object::Last(_))) {
            return Ok(());
        }
        let this = (start, want.number, now.number - 1);
        if self.passed.contains(&this) {
            // It was read as all of the others before, and nothing is left.
            return Ok(());
        }
        let is_last = self.choices(start, want, ahead) == [this.2];
        self.passed.push(this);
        if is_last { Ok(()) } else { Err(Problem::Open) }
    }
    fn needs_text(&self, want: Want, is_object: bool) -> bool {
        self.kind(want).is_some_and(|kind| match is_object {
            true => matches!(kind.object, Some(Object::Raw)),
            false => matches!(kind.list, Some(List::Raw)),
        })
    }
    fn of_text(
        &mut self,
        place: Range<usize>,
        want: Want,
        is_object: bool,
        ahead: &mut dyn Ahead,
    ) -> Result<Value> {
        assert!(self.needs_text(want, is_object));
        // Everything in it can still be seen.
        let (all, text) = (walk(ahead, self.text, place.start), compact(&self.text[place.clone()]));
        assert_eq!(all, resolved(&text));
        assert_eq!(ahead.place(), place.start + 1);
        of_others(text).ok_or(Problem::Unfit)
    }
    fn item(&mut self, list: Want, index: usize) -> Result<Want> {
        match self.kind(list).map(|kind| kind.list.as_ref().unwrap()) {
            None | Some(List::Raw) => Ok(NOBODY),
            Some(List::Of(item)) => Ok(wants(*item)),
            Some(List::Row(kinds)) => kinds.get(index).map(|&i| wants(i)).ok_or(Problem::Unfit),
        }
    }
    fn are_alike(&self, list: Want) -> bool {
        !matches!(self.kind(list), Some(Type { list: Some(List::Row(_)), .. }))
    }
    fn member(&mut self, object: Want, name: &[u8]) -> Result<Want> {
        let name = str::from_utf8(name)?;
        Ok(match self.kind(object).map(|kind| kind.object.as_ref().unwrap()) {
            Some(Object::Class(members)) => match slot_of(members, name) {
                Some((slot, is_loose)) => Want { slot, is_loose, ..wants(members[slot].1) },
                None => NOBODY,
            },
            Some(Object::Map(kind)) => wants(*kind),
            _ => NOBODY,
        })
    }
    fn depends(&self, member: Want) -> bool {
        member.is_loose
    }
    fn decide(
        &mut self,
        start: usize,
        object: Want,
        member: Want,
        ahead: &mut dyn Ahead,
    ) -> Result<Want> {
        assert!(self.text[start..].starts_with('{'));
        let Some(Object::Class(members)) = &self.kind(object).unwrap().object else {
            unreachable!()
        };
        let mut is_there = false;
        while let Some((name, _)) = ahead.member() {
            is_there |= name == members[member.slot].0.as_bytes();
        }
        Ok(if is_there { NOBODY } else { member })
    }
    fn stays(&self, want: Want) -> bool {
        self.kind(want).is_none_or(|kind| !kind.alone)
    }
    fn purpose(&self) -> u64 {
        self.purpose
    }
}

/// What is in a document.
#[derive(Clone, Debug)]
enum Json {
    Null,
    Number(&'static str),
    Text(&'static str),
    List(Vec<Json>),
    /// With the names, and if there is an escape in them.
    Object(Vec<(&'static str, bool, Json)>),
}

impl Type {
    fn number(&self, digits: &str) -> Option<Value> {
        let is_whole = !digits.contains(['.', 'e']);
        if !self.float && !(self.whole && is_whole) {
            return None;
        }
        Some(match digits.parse() {
            _ if self.exact => Value::Digits(digits.to_owned()),
            Ok(number) if self.whole => Value::Whole(number),
            _ if self.whole && is_whole => Value::Digits(digits.to_owned()),
            _ => Value::Float(digits.parse().unwrap()),
        })
    }

    fn string(&self, text: String, number: usize) -> Option<Value> {
        let text = if self.marked { format!("{text} of {number}") } else { text };
        self.text.then_some(Value::Text(text))
    }

    fn object_of(&self, number: usize, values: Vec<Value>, is_empty: bool) -> Option<Value> {
        let Some(Object::Class(members)) = &self.object else { unreachable!() };
        let mut all = members.iter().zip(&values);
        let is_fine = all.all(|((.., needed), value)| !needed || *value != Value::Nothing);
        is_fine.then_some(Value::Object(number, values, is_empty))
    }
}

/// What has come out for each object, by its type. Many of them inside of each other would take
/// forever without this, because all that could be several classes are read several times.
type Seen = HashMap<(*const Json, usize), Option<Value>>;

/// Reads a document in the most simple way there is.
fn read(types: &[Type], json: &Json, number: usize) -> Option<Value> {
    read_as(types, json, number, &mut Seen::new())
}

fn read_as(types: &[Type], json: &Json, number: usize, seen: &mut Seen) -> Option<Value> {
    if !matches!(json, Json::Object(_)) {
        return read_new(types, json, number, seen);
    }
    if let Some(known) = seen.get(&(json as *const Json, number)) {
        return known.clone();
    }
    let value = read_new(types, json, number, seen);
    seen.insert((json, number), value.clone());
    value
}

fn read_new(types: &[Type], json: &Json, number: usize, seen: &mut Seen) -> Option<Value> {
    let kind = &types[number];
    match json {
        Json::Null => kind.null.then_some(Value::Null),
        Json::Number(digits) => kind.number(digits),
        Json::Text(text) => kind.string((*text).to_owned(), number),
        Json::List(_) if matches!(kind.list, Some(List::Raw)) => raw(json),
        Json::List(items) => {
            let of = |i: usize| match kind.list.as_ref() {
                Some(List::Of(item)) => Some(*item),
                Some(List::Row(kinds)) if kinds.len() == items.len() => Some(kinds[i]),
                _ => None,
            };
            let is_empty = matches!(&kind.list, Some(List::Row(kinds)) if !kinds.is_empty());
            if kind.list.is_none() || items.is_empty() && is_empty {
                return None;
            }
            let items = items.iter().enumerate();
            let items = items.map(|(i, item)| read_as(types, item, of(i)?, seen));
            items.collect::<Option<_>>().map(Value::List)
        }
        Json::Object(members) => match kind.object.as_ref()? {
            Object::Class(known) => {
                let mut values = vec![Value::Nothing; known.len()];
                let has = |right: &str| members.iter().any(|(name, ..)| *name == right);
                for (name, _, value) in members {
                    if let Some((slot, is_loose)) = slot_of(known, name)
                        && !(is_loose && has(known[slot].0))
                    {
                        values[slot] = read_as(types, value, known[slot].1, seen)?;
                    }
                }
                kind.object_of(number, values, members.is_empty())
            }
            Object::Map(item) => {
                let mut values: Vec<(Rc<str>, Value)> = Vec::new();
                for (name, _, value) in members {
                    let value = read_as(types, value, *item, seen)?;
                    match values.iter_mut().find(|(known, _)| **known == **name) {
                        Some((_, old)) => *old = value,
                        None => values.push(((*name).into(), value)),
                    }
                }
                Some(Value::Map(values, members.is_empty()))
            }
            Object::OneOf(classes) | Object::Best(classes) | Object::Last(classes) => {
                let names: Vec<_> = members.iter().map(|(name, ..)| (*name).to_owned()).collect();
                let best = best_first(types, classes, &names);
                let mut fine = best.iter().filter_map(|&class| read_as(types, json, class, seen));
                match kind.object {
                    // Of those that are just as good, this is the first one.
                    Some(Object::Best(_)) => fine.min_by_key(cost),
                    Some(Object::Last(_)) => fine.last(),
                    _ => fine.next(),
                }
            }
            Object::Raw => raw(json),
        },
    }
}

fn raw(json: &Json) -> Option<Value> {
    let mut text = String::new();
    write(json, &[0; 3], &mut text);
    of_others(text)
}

/// Writes a document with so many spaces before a member or an item, after a colon, and before
/// a comma.
fn write(json: &Json, spaces: &[usize; 3], out: &mut String) {
    let gap = |out: &mut String, place: usize| {
        (0..spaces[place]).for_each(|i| out.push(if i == 0 && place == 0 { '\n' } else { ' ' }));
    };
    match json {
        Json::Null => out.push_str("null"),
        Json::Number(digits) => out.push_str(digits),
        Json::Text(text) => {
            out.push('"');
            out.push_str(text);
            out.push('"');
        }
        Json::List(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    gap(out, 2);
                    out.push(',');
                }
                gap(out, 0);
                write(item, spaces, out);
            }
            out.push(']');
        }
        Json::Object(members) => {
            out.push('{');
            for (i, (name, has_escape, value)) in members.iter().enumerate() {
                if i > 0 {
                    gap(out, 2);
                    out.push(',');
                }
                gap(out, 0);
                out.push('"');
                match name.chars().next() {
                    Some(first) if *has_escape => {
                        out.push_str(&format!("\\u{:04x}", first as u32));
                        out.push_str(&name[first.len_utf8()..]);
                    }
                    _ => out.push_str(name),
                }
                out.push_str("\":");
                gap(out, 1);
                write(value, spaces, out);
            }
            gap(out, 2);
            out.push('}');
        }
    }
}

/// Random numbers, the same ones each time.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        // SplitMix64
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// A number below `n`.
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    /// True once in `n` times.
    fn once_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }
    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len())]
    }
}

/// Few enough for most classes to have some of them in common.
const NAMES: [&str; 7] =
    ["id", "unit", "name", "größe", "exactly_eight", "a_name_with_more_than_thirty_two_bytes", "x"];
/// The same in another style.
const OTHERS: [&str; 7] =
    ["ID", "Unit", "NAME", "Größe", "exactlyEight", "aNameWithMoreThanThirtyTwoBytesInAll", "X"];

fn in_another_style(name: &str) -> &'static str {
    NAMES.iter().position(|known| *known == name).map_or("", |i| OTHERS[i])
}

const TEXTS: [&str; 6] = [
    "",
    "yes",
    "a_bit_more_text",
    "żółw",
    "日本",
    "more_than_thirty_two_bytes_of_text_are_in_here",
];
const NUMBERS: [&str; 9] =
    ["0", "7", "-3", "250075927172759552", "18446744073709551616", "0.5", "-1.25", "1e3", "12"];

/// Random types that are made of each other.
fn types(dice: &mut Dice) -> Vec<Type> {
    let count = 3 + dice.below(12);
    let mut types: Vec<_> = (0..count)
        .map(|_| {
            let list = match dice.below(14) {
                0 | 1 => {
                    Some(List::Row((0..1 + dice.below(3)).map(|_| dice.below(count)).collect()))
                }
                2..=8 => Some(List::Of(dice.below(count))),
                9 => Some(List::Raw),
                _ => None,
            };
            let object = match dice.below(15) {
                14 => Some(Object::Last(Vec::new())),
                0 => Some(Object::Map(dice.below(count))),
                1 => Some(Object::Raw),
                2 => Some(Object::OneOf(Vec::new())),
                3 => Some(Object::Best(Vec::new())),
                4..=11 => {
                    let mut names = NAMES.to_vec();
                    let members = (0..1 + dice.below(5)).map(|_| {
                        let name = names.swap_remove(dice.below(names.len()));
                        (name, dice.below(count), dice.once_in(3))
                    });
                    Some(Object::Class(members.collect()))
                }
                _ => None,
            };
            Type {
                null: !dice.once_in(5),
                whole: dice.once_in(2),
                float: dice.once_in(3),
                exact: dice.once_in(8),
                text: dice.once_in(2),
                marked: dice.once_in(3),
                alone: dice.once_in(5),
                list,
                object,
                says: None,
                odd: dice.pick(&[1, 3, 20, 1000]),
                usual: dice.below(100),
            }
        })
        .collect();
    let is_class = |kind: &Type| matches!(kind.object, Some(Object::Class(_)));
    let classes: Vec<_> = (0..count).filter(|&i| is_class(&types[i])).collect();
    for kind in &mut types {
        if let Some(Object::OneOf(choices) | Object::Best(choices) | Object::Last(choices)) =
            &mut kind.object
        {
            *choices = classes.iter().copied().filter(|_| !dice.once_in(3)).collect();
            if choices.is_empty() {
                kind.object = None;
            }
        }
    }
    types
}

/// Makes random documents.
struct Author<'t, 'd> {
    types: &'t [Type],
    dice: &'d mut Dice,
    /// So many values can still come.
    left: usize,
    /// Everything is inside of each other, up to this depth.
    chain: usize,
    /// Something is wrong once in so many times.
    wrong: usize,
    /// The names are in another style once in so many times.
    loose: usize,
}

impl Author<'_, '_> {
    /// A document that mostly fits this type.
    fn json(&mut self, number: usize, depth: usize) -> Json {
        self.left = self.left.saturating_sub(1);
        let number =
            if self.dice.once_in(self.wrong) { self.dice.below(self.types.len()) } else { number };
        let kind = &self.types[number];
        let goes_on = self.left > 0 && depth < if self.chain > 0 { self.chain } else { 9 };
        let is_chosen = |dice: &mut Dice| !dice.once_in(if self.chain > 0 { 50 } else { 4 });
        if goes_on
            && let Some(object) = &kind.object
            && is_chosen(self.dice)
        {
            return self.object(object, depth);
        }
        if goes_on
            && let Some(list) = &kind.list
            && is_chosen(self.dice)
        {
            return self.list(list, depth);
        }
        // Mostly the same one.
        let same = Dice(kind.usual as u64);
        let mut dice = if self.dice.once_in(kind.odd) { Dice(self.dice.next()) } else { same };
        let mut choices = Vec::new();
        if kind.null {
            choices.push(Json::Null);
        }
        if kind.whole || kind.float {
            let numbers = NUMBERS.iter().filter(|text| kind.float || !text.contains(['.', 'e']));
            choices.push(Json::Number(dice.pick(&numbers.copied().collect::<Vec<_>>())));
        }
        if kind.text {
            choices.push(Json::Text(dice.pick(&TEXTS)));
        }
        if choices.is_empty() {
            return if kind.list.is_some() { Json::List(vec![]) } else { Json::Object(vec![]) };
        }
        choices.swap_remove(dice.below(choices.len()))
    }

    fn list(&mut self, list: &List, depth: usize) -> Json {
        Json::List(match list {
            List::Row(kinds) => self.row(kinds, depth),
            List::Raw => {
                let count = 1 + self.dice.below(4);
                let kinds: Vec<_> = (0..count).map(|_| self.dice.below(self.types.len())).collect();
                self.row(&kinds, depth)
            }
            List::Of(item) => {
                let most = if self.chain > 0 {
                    1
                } else {
                    let few = if depth < 2 { 40 } else { 3 };
                    self.dice.pick(&[1, 3, few])
                };
                let count = if self.chain > 0 { 1 } else { self.dice.below(most + 1) };
                (0..count).map(|_| self.json(*item, depth + 1)).collect()
            }
        })
    }

    fn row(&mut self, kinds: &[usize], depth: usize) -> Vec<Json> {
        let next = self.dice.below(kinds.len());
        let kinds = kinds.iter().enumerate();
        kinds.map(|(i, &kind)| self.json(kind, self.below(depth, i == next))).collect()
    }

    fn object(&mut self, object: &Object, depth: usize) -> Json {
        let members: Vec<_> = match object {
            Object::OneOf(classes) | Object::Best(classes) | Object::Last(classes) => {
                let class = self.dice.pick(classes);
                let types = self.types;
                return self.object(types[class].object.as_ref().unwrap(), depth);
            }
            Object::Class(members) => members.iter().map(|&(name, kind, _)| (name, kind)).collect(),
            Object::Map(kind) => (0..self.dice.below(4)).map(|i| (NAMES[i], *kind)).collect(),
            Object::Raw => (0..self.dice.below(4))
                .map(|i| (NAMES[i], self.dice.below(self.types.len())))
                .collect(),
        };
        let mut order: Vec<_> = members;
        for (name, _) in &mut order {
            if self.dice.once_in(self.loose) {
                *name = in_another_style(name);
            }
        }
        if !order.is_empty() && self.dice.once_in(12) {
            let (a, b) = (self.dice.below(order.len()), self.dice.below(order.len()));
            match self.dice.below(5) {
                // One less, one twice, two in another order, or one that nobody knows.
                0 => drop(order.remove(a)),
                1 => order.push(order[a]),
                2 => order.swap(a, b),
                3 => order.insert(a, ("nobody", self.dice.below(self.types.len()))),
                // The same name in two styles.
                _ => {
                    let other = in_another_style(order[a].0);
                    order.insert(b, (other, self.dice.below(self.types.len())));
                }
            }
        }
        let next = self.dice.below(order.len().max(1));
        let members = order.into_iter().enumerate();
        let member = |(i, (name, kind))| {
            let has_escape = self.dice.once_in(50);
            (name, has_escape, self.json(kind, self.below(depth, i == next)))
        };
        Json::Object(members.map(member).collect())
    }

    /// How deep the values in something at this depth are. In a chain, only one of them goes on.
    /// Otherwise, there would be more and more of them.
    fn below(&self, depth: usize, is_next: bool) -> usize {
        if self.chain > 0 && !is_next { self.chain } else { depth + 1 }
    }
}

fn setting(name: &str, usual: u64) -> u64 {
    std::env::var(name).map_or(usual, |text| text.parse().unwrap())
}

/// What is known from earlier documents, for each way of making objects.
#[derive(Default)]
struct Both {
    usual: Known,
    at_once: Known,
}

fn strict<'t, const AT_ONCE: bool>(
    types: &'t [Type],
    text: &'t str,
    purpose: u64,
) -> Strict<'t, AT_ONCE> {
    let (failed, passed, decided) = (HashSet::new(), Vec::new(), HashMap::new());
    Strict { types, text, purpose, failed, passed, tries: Vec::new(), decided, is_empty: false }
}

/// Reads a document in all ways there are and compares the results.
fn compare(types: &[Type], json: &Json, text: &str, purpose: u64, memory: &mut Both, root: usize) {
    let theirs = read(types, json, root);
    let (level, bytes, want) = (Level::new(), text.as_bytes(), wants(root));
    let (mut usual, mut quick) =
        (strict::<false>(types, text, purpose), strict::<true>(types, text, purpose));
    let warm = open_with(level, bytes, &mut usual, &mut memory.usual, want);
    let quick = open_with(level, bytes, &mut quick, &mut memory.at_once, want);
    let mut new = strict::<false>(types, text, purpose);
    let cold = open_with(Level::baseline(), bytes, &mut new, &mut Known::default(), want);
    for (ours, how) in [(warm, "warm"), (quick, "quick"), (cold, "cold")] {
        let ours = match ours {
            Ok(value) => Some(value),
            Err(Problem::Unfit) => None,
            Err(error) => panic!("{error:?}\n{text}"),
        };
        assert_eq!(ours, theirs, "{how}: type {root} of {types:#?}\n{text}");
    }
}

/// If an object fits none of the classes, the error is about the one that was tried first, unless
/// that says very little and a later one says more.
#[test]
fn the_first_error_that_says_something() {
    let class = |member| {
        let object = Some(Object::Class(vec![("id", member, true)]));
        Type { object, ..Type::default() }
    };
    for bits in 0..16 {
        let is_vague = |i: usize| bits >> i & 1 != 0;
        let mut types: Vec<_> = (5..9).map(class).collect();
        types.push(Type { object: Some(Object::OneOf(vec![0, 1, 2, 3])), ..Type::default() });
        let of = |i| Type { whole: true, says: Some((i, is_vague(i))), ..Type::default() };
        types.extend((0..4).map(of));
        let first = (0..4).find(|&i| !is_vague(i)).unwrap_or(0);
        for text in [r#"{"id":"yes"}"#, r#"{"x":[1,{}],"id":"no","name":{"id":5}}"#] {
            let mut maker = strict::<false>(&types, text, 0);
            let mut memory = Known::default();
            let found = open_with(Level::new(), text.as_bytes(), &mut maker, &mut memory, wants(4));
            assert_eq!(found, Err(Problem::Says(first, is_vague(first))), "{bits:b}");
        }
    }
}

#[test]
fn types_do_not_get_mixed_up() {
    let mut dice = Dice(setting("BOLTJSON_SEED", 1));
    let (mut fine, mut wrong) = (0, 0);
    for _ in 0..60 * setting("BOLTJSON_ROUNDS", 1) {
        let types = types(&mut dice);
        let mut memory = Both::default();
        // Mostly there are different places for the documents of each type, as in Python.
        let has_purpose = !dice.once_in(4);
        for _ in 0..150 {
            let root = dice.below(types.len());
            let chain = if dice.once_in(8) { 20 + dice.below(40) } else { 0 };
            let (left, wrong_ones) = (dice.pick(&[5, 60, 300]), dice.pick(&[60, 400, 100_000]));
            let dice = &mut dice;
            let loose = dice.pick(&[1, 8, 1000, 1_000_000]);
            let mut author = Author { types: &types, dice, left, chain, wrong: wrong_ones, loose };
            let json = author.json(root, 0);
            let mut text = String::new();
            let spaces = author.dice.pick(&[[0; 3], [0, 1, 0], [5, 1, 0], [1, 1, 1], [0, 40, 2]]);
            write(&json, &spaces, &mut text);
            let purpose = if has_purpose { root as u64 + 1 } else { 0 };
            match read(&types, &json, root) {
                Some(_) => fine += 1,
                None => wrong += 1,
            }
            compare(&types, &json, &text, purpose, &mut memory, root);
        }
    }
    println!("{fine} documents fit their type, {wrong} do not");
}
