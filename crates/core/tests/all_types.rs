//! Types of all kinds, read and written by us and by Serde.
//!
//! Each test has a few documents for its types. These are changed again and again
//! in random places, so most of the time they fit almost, but not quite. Serde and
//! we have to agree every time: on whether a document fits, on the value, and on
//! the JSON for that value.
//!
//! `BOLTJSON_ROUNDS=100` looks a lot longer than usual, and `BOLTJSON_SEED` starts
//! somewhere else.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::fmt::Debug;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::Arc;

use boltjson::lab::{Level, read_with, to_vec_with};
use boltjson::{Error, ErrorKind, FromJson, ToJson};
use serde::{Deserialize, Serialize};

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
}

fn from_environment(name: &str, otherwise: u64) -> u64 {
    std::env::var(name).map_or(otherwise, |text| text.parse().expect("this is a number"))
}

/// A JSON text taken apart. Names, strings and numbers stay as they are spelled.
#[derive(Clone, Debug)]
enum Tree {
    Leaf(String),
    List(Vec<Tree>),
    Object(Vec<(String, Tree)>),
}

impl Tree {
    fn new(text: &str) -> Tree {
        let mut rest = text;
        let tree = Tree::take(&mut rest);
        assert!(rest.trim().is_empty(), "this is left: {rest}");
        tree
    }

    fn take(rest: &mut &str) -> Tree {
        *rest = rest.trim_start();
        match rest.as_bytes()[0] {
            b'[' => {
                let mut items = Vec::new();
                *rest = rest[1..].trim_start();
                while !rest.starts_with(']') {
                    items.push(Tree::take(rest));
                    *rest = rest.trim_start().trim_start_matches(',').trim_start();
                }
                *rest = &rest[1..];
                Tree::List(items)
            }
            b'{' => {
                let mut members = Vec::new();
                *rest = rest[1..].trim_start();
                while !rest.starts_with('}') {
                    let Tree::Leaf(name) = Tree::take(rest) else { panic!("this is no name") };
                    *rest = rest.trim_start().strip_prefix(':').expect("a colon");
                    members.push((name, Tree::take(rest)));
                    *rest = rest.trim_start().trim_start_matches(',').trim_start();
                }
                *rest = &rest[1..];
                Tree::Object(members)
            }
            b'"' => {
                let mut end = 1;
                while rest.as_bytes()[end] != b'"' {
                    end += if rest.as_bytes()[end] == b'\\' { 2 } else { 1 };
                }
                let (text, after) = rest.split_at(end + 1);
                *rest = after;
                Tree::Leaf(text.to_owned())
            }
            _ => {
                let is_end = |c: char| c.is_whitespace() || ",]}:".contains(c);
                let (text, after) = rest.split_at(rest.find(is_end).unwrap_or(rest.len()));
                *rest = after;
                Tree::Leaf(text.to_owned())
            }
        }
    }

    fn count(&self) -> usize {
        1 + match self {
            Tree::Leaf(_) => 0,
            Tree::List(items) => items.iter().map(Tree::count).sum(),
            Tree::Object(members) => members.iter().map(|(_, value)| value.count()).sum(),
        }
    }

    /// The part with this number, counted from the outside.
    fn part(&mut self, i: &mut usize) -> Option<&mut Tree> {
        if *i == 0 {
            return Some(self);
        }
        *i -= 1;
        match self {
            Tree::Leaf(_) => None,
            Tree::List(items) => items.iter_mut().find_map(|item| item.part(i)),
            Tree::Object(members) => members.iter_mut().find_map(|(_, value)| value.part(i)),
        }
    }

    /// Something in here is different for us than it is for Serde: a member that is
    /// there twice, a negative zero for a whole number, or a number that is too large
    /// for all types in a member that nobody asked for.
    fn is_odd(&self) -> bool {
        // These are names of the same field.
        let first = |name: &str| match name {
            r#""other""# | r#""another""# => r#""aliased""#.to_owned(),
            r#""plain_other""# => r#""aliasedPlain""#.to_owned(),
            r#""bb""# => r#""b""#.to_owned(),
            _ => name.replace("\\u0079", "y"),
        };
        match self {
            Tree::Leaf(text) => text == "-0" || text == "1e400",
            Tree::List(items) => items.iter().any(Tree::is_odd),
            Tree::Object(members) => {
                let names: BTreeSet<_> = members.iter().map(|(name, _)| first(name)).collect();
                // A variant without content has some all the same.
                let is_unit = |(name, value): &(String, Tree)| {
                    name == r#""t""# && matches!(value, Tree::Leaf(text) if text == r#""Unit""#)
                };
                names.len() < members.len()
                    || (members.iter().any(is_unit) && names.contains(r#""c""#))
                    || members.iter().any(|(_, value)| value.is_odd())
            }
        }
    }

    fn write(&self, dice: &mut Dice, spaces: usize, out: &mut String) {
        let mut space = |out: &mut String| {
            for _ in 0..dice.below(spaces + 1) {
                out.push([' ', '\n', '\t', '\r'][dice.below(4)]);
            }
        };
        space(out);
        match self {
            Tree::Leaf(text) => out.push_str(text),
            Tree::List(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    out.push_str(if i > 0 { "," } else { "" });
                    item.write(dice, spaces, out);
                }
                Tree::Leaf("]".into()).write(dice, spaces, out);
            }
            Tree::Object(members) => {
                out.push('{');
                for (i, (name, value)) in members.iter().enumerate() {
                    out.push_str(if i > 0 { "," } else { "" });
                    Tree::Leaf(name.clone()).write(dice, spaces, out);
                    Tree::Leaf(":".into()).write(dice, spaces, out);
                    value.write(dice, spaces, out);
                }
                Tree::Leaf("}".into()).write(dice, spaces, out);
            }
        }
        if self.count() > 0 {
            for _ in 0..dice.below(spaces + 1) {
                out.push(' ');
            }
        }
    }
}

const LEAVES: [&str; 47] = [
    "null",
    "true",
    "false",
    "0",
    "1",
    "-1",
    "7",
    "127",
    "128",
    "-128",
    "-129",
    "255",
    "256",
    "32767",
    "32768",
    "-32768",
    "-32769",
    "65535",
    "65536",
    "2147483647",
    "2147483648",
    "-2147483648",
    "-2147483649",
    "4294967295",
    "4294967296",
    "9223372036854775807",
    "9223372036854775808",
    "-9223372036854775808",
    "-9223372036854775809",
    "18446744073709551615",
    "18446744073709551616",
    "-0",
    "0.5",
    "-0.0",
    "1e5",
    "1E-7",
    "1.5e+10",
    "1e400",
    "\"\"",
    "\"a\"",
    "\"é\"",
    "\"\\n\"",
    "\"\\u0041\"",
    "\"😀\"",
    "\"two words\"",
    "\"1\"",
    "\"true\"",
];

/// Makes documents and judges what has become of them.
struct Judge {
    name: &'static str,
    dice: Dice,
    seeds: Vec<Tree>,
    round: usize,
    rounds: usize,
    accepted: usize,
    /// We took these although Serde did not, for one of the reasons we know.
    odd: usize,
    /// It was the other way round for these.
    lists: usize,
}

impl Judge {
    fn new(name: &'static str, seeds: &[&str]) -> Judge {
        let seed = from_environment("BOLTJSON_SEED", 1).wrapping_mul(0x1234_5678_9ABC_DEF1);
        let name_number = name.bytes().fold(7u64, |n, b| n.wrapping_mul(31).wrapping_add(b.into()));
        Judge {
            name,
            dice: Dice(seed ^ name_number),
            seeds: seeds.iter().map(|text| Tree::new(text)).collect(),
            round: 0,
            rounds: seeds.len() + 1500 * from_environment("BOLTJSON_ROUNDS", 1) as usize,
            accepted: 0,
            odd: 0,
            lists: 0,
        }
    }

    fn any_part(&mut self) -> Tree {
        let mut tree = self.seeds[self.dice.below(self.seeds.len())].clone();
        let mut i = self.dice.below(tree.count());
        tree.part(&mut i).expect("there are that many").clone()
    }

    fn any_name(&mut self) -> String {
        for _ in 0..5 {
            if let Tree::Object(members) = self.any_part()
                && !members.is_empty()
            {
                return members[self.dice.below(members.len())].0.clone();
            }
        }
        ["\"x\"", "\"\"", "\"unknown\"", "\"t\\u0079pe\""][self.dice.below(4)].to_owned()
    }

    fn any_value(&mut self) -> Tree {
        match self.dice.below(8) {
            0 => self.any_part(),
            1 => Tree::Leaf(self.any_name()),
            2 => Tree::Object(vec![(self.any_name(), self.any_part())]),
            3 => Tree::List(vec![]),
            4 => Tree::Object(vec![]),
            _ => Tree::Leaf(LEAVES[self.dice.below(LEAVES.len())].to_owned()),
        }
    }

    /// Changes one place.
    fn change(&mut self, tree: &mut Tree) {
        let mut i = self.dice.below(tree.count());
        let part = tree.part(&mut i).expect("there are that many");
        let (kind, name, value) = (self.dice.below(8), self.any_name(), self.any_value());
        match (part, kind) {
            (Tree::List(items), 0..3) => {
                items.insert(self.dice.below(items.len() + 1), value);
            }
            (Tree::List(items), 3..5) if !items.is_empty() => {
                items.remove(self.dice.below(items.len()));
            }
            (Tree::Object(members), 0..2) => {
                members.insert(self.dice.below(members.len() + 1), (name, value));
            }
            (Tree::Object(members), 2..4) if !members.is_empty() => {
                members.remove(self.dice.below(members.len()));
            }
            (Tree::Object(members), 4) if !members.is_empty() => {
                let i = self.dice.below(members.len());
                members[i].0 = name;
            }
            (Tree::Object(members), 5..7) if !members.is_empty() => {
                let (i, k) = (self.dice.below(members.len()), self.dice.below(members.len()));
                members.swap(i, k);
            }
            (part, _) => *part = value,
        }
    }

    /// The next document.
    fn next(&mut self) -> Option<(Tree, String)> {
        let i = self.round;
        self.round += 1;
        if i >= self.rounds {
            let Judge { name, accepted, odd, lists, .. } = self;
            println!("{name}: {accepted} fit, {odd} only for us, {lists} only for Serde");
            assert!(self.accepted * 20 > self.rounds, "too few documents fit");
            return None;
        }
        let mut tree = self.seeds[i % self.seeds.len()].clone();
        if i >= self.seeds.len() {
            for _ in 0..self.dice.below(4) {
                self.change(&mut tree);
            }
        }
        let mut text = String::new();
        let spaces = [0, 0, 1, 4][self.dice.below(4)];
        tree.write(&mut self.dice, spaces, &mut text);
        Some((tree, text))
    }

    /// `slow` is the same as `ours`, as a simple processor would read it.
    fn compare<T: PartialEq + Debug + Serialize + ToJson>(
        &mut self,
        (tree, text): (&Tree, &str),
        serde: Result<T, serde_json::Error>,
        ours: Result<T, Error>,
        slow: Result<T, Error>,
    ) {
        assert_eq!(ours, slow, "processors differ for {text}");
        match (serde, ours) {
            (Ok(want), Ok(got)) => {
                assert!(got == want || tree.is_odd(), "{got:?} is not {want:?} for {text}");
                self.accepted += 1;
                let want = serde_json::to_string(&got).expect("Serde can write it");
                for level in [Level::new(), Level::baseline()] {
                    let written = String::from_utf8(to_vec_with(level, &got)).expect("UTF-8");
                    assert_eq!(written, want, "for {got:?}");
                }
            }
            (Ok(want), Err(error)) => {
                // Serde also takes lists for structs, `{"Variant":null}` for enums where
                // the name is all there is, and numbers for the names of variants, but
                // these only inside of something that has a tag.
                let (before, value) = text.split_at(error.position);
                let [before, value] =
                    [before, value].map(|text| text.replace(char::is_whitespace, ""));
                let is_unit =
                    value.split_once(':').is_some_and(|(_, rest)| rest.starts_with("null}"));
                let is_known = value.starts_with('[')
                    || (value.starts_with('{') && is_unit)
                    || before.ends_with(r#""kind":"#);
                assert!(
                    is_known && error.kind == ErrorKind::WrongType,
                    "we refuse {text}\nwith {error:?}\nbut it is {want:?}"
                );
                self.lists += 1;
            }
            (Err(error), Ok(got)) => {
                assert!(tree.is_odd(), "we take {text}\nas {got:?}\nbut Serde says {error}");
                self.odd += 1;
            }
            (Err(_), Err(error)) => assert!(error.position <= text.len(), "{error:?} for {text}"),
        }
    }
}

/// Goes through many documents for a type.
macro_rules! judge {
    ($($type:ty: $($seed:expr),+;)+) => { $(
        let mut judge = Judge::new(stringify!($type), &[$($seed),+]);
        while let Some((tree, text)) = judge.next() {
            let serde = serde_json::from_str::<$type>(&text);
            let ours = boltjson::from_str::<$type>(&text);
            let slow = read_with(Level::baseline(), text.as_bytes(), &mut Default::default());
            judge.compare((&tree, &text), serde, ours, slow);
        }
    )+ };
}

#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
struct Numbers {
    a: u8,
    b: u16,
    c: u32,
    d: u64,
    e: usize,
    f: i8,
    g: i16,
    h: i32,
    i: i64,
    j: isize,
    k: f64,
    l: u128,
    m: i128,
    n: Vec<f64>,
}

#[test]
fn numbers() {
    judge! {
        Numbers:
            r#"{"a":1,"b":2,"c":3,"d":4,"e":5,"f":-6,"g":-7,"h":-8,"i":-9,"j":-10,"k":1.1,"l":12,
                "m":-13,"n":[0.1,2,-3e-300]}"#,
            r#"{"a":255,"b":65535,"c":4294967295,"d":18446744073709551615,"e":0,"f":-128,
                "g":-32768,"h":-2147483648,"i":-9223372036854775808,"j":9223372036854775807,
                "k":1.7976931348623157e308,"l":340282366920938463463374607431768211455,
                "m":-170141183460469231731687303715884105728,"n":[5e-324,1e21,123456789.125]}"#,
            r#"{"a":1,"b":2,"c":3,"d":4,"e":5,"f":-6,"g":-7,"h":-8,"i":-9,"j":-10,"k":1.5e+10,"l":12,
                "m":-13,"n":[1e+5,-2.5E+3]}"#;
        Vec<u64>: "[0,1,12,123,1234,12345,123456,1234567,12345678,123456789]", "[]";
        Vec<i32>: "[0,-1,12,-123,1234,-12345,123456,-1234567,12345678,-123456789]", "[]";
        Vec<f32>: "[0.1,-2.5,3e-10,16777217,0.30000001192092896]";
        u8: "7";
        i64: "-7";
        f64: "0.1";
    }
}

/// These only borrow from the text.
#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
struct Texts<'a, 'b> {
    a: String,
    b: Box<str>,
    c: Rc<str>,
    d: Arc<str>,
    e: char,
    #[serde(borrow)]
    f: Cow<'a, str>,
    g: &'b str,
    #[serde(borrow)]
    h: Vec<Cow<'b, str>>,
    i: BTreeMap<&'a str, bool>,
}

#[test]
fn texts() {
    judge! {
        Texts:
            r#"{"a":"a","b":"\\","c":"é\n","d":"","e":"x","f":"\u00e9","g":"plain","h":["a","\t"],
                "i":{"yes":true,"no":false}}"#,
            r#"{"a":"a longer text with many words in it, but \"quotes\" as well","b":"","c":"😀",
                "d":"\ud83d\ude00","e":"\n","f":"","g":"","h":[],"i":{}}"#;
        String: r#""a""#, r#""\u0000""#;
        char: r#""a""#, r#""😀""#;
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
struct Small {
    id: u32,
    name: String,
}

#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
struct Options {
    a: Option<u64>,
    b: Option<String>,
    c: Option<Vec<u8>>,
    d: Option<Box<Small>>,
    e: Option<Option<bool>>,
    f: Option<Small>,
    g: Box<Option<Small>>,
    h: Vec<Option<u8>>,
    i: Option<()>,
    j: Option<(u8, Option<char>)>,
    z: (),
}

#[test]
fn options() {
    judge! {
        Options:
            r#"{"a":1,"b":"b","c":[1,2],"d":{"id":1,"name":"d"},"e":true,"f":{"id":2,"name":"f"},
                "g":{"id":3,"name":"g"},"h":[1,null,3],"i":null,"j":[1,"x"],"z":null}"#,
            r#"{"a":null,"b":null,"c":null,"d":null,"e":null,"f":null,"g":null,"h":[null],
                "i":null,"j":[1,null],"z":null}"#,
            r#"{"g":null,"h":[],"z":null}"#;
        Option<u8>: "1", "null";
        Option<Small>: r#"{"id":1,"name":"a"}"#, "null";
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
struct Lists {
    a: Vec<bool>,
    b: VecDeque<i8>,
    c: BTreeSet<String>,
    d: HashSet<u8>,
    e: [u8; 3],
    f: (u8, String, f64),
    g: Box<[u16]>,
    h: Rc<[Small]>,
    i: Arc<[String]>,
    j: (Small,),
    k: [Vec<u8>; 2],
    l: Vec<Vec<Vec<u8>>>,
    m: [(); 1],
    n: [u8; 0],
}

#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
struct Maps {
    a: BTreeMap<String, Vec<u8>>,
    b: HashMap<u32, Small>,
    c: BTreeMap<char, bool>,
    d: BTreeMap<bool, i8>,
    e: HashMap<Box<str>, HashMap<i16, Option<f64>>>,
    f: BTreeMap<Id, u8>,
    g: BTreeMap<Color, Color>,
    h: BTreeMap<Name, ()>,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, FromJson, ToJson)]
struct Id(u64);

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, FromJson, ToJson)]
#[serde(transparent)]
struct Name {
    text: String,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, FromJson, ToJson)]
#[serde(rename_all = "kebab-case")]
enum Color {
    Red,
    DarkGreen,
    #[serde(rename = "a \"quoted\" name", alias = "quoted")]
    Quoted,
    #[serde(rename = "a name that is longer than thirty-two bytes")]
    Long,
}

#[test]
fn lists_and_maps() {
    judge! {
        Lists:
            r#"{"a":[true,false],"b":[1,-1],"c":["b","a"],"d":[3,1,2],"e":[1,2,3],"f":[1,"f",0.5],
                "g":[1,2],"h":[{"id":1,"name":"h"}],"i":["a","b"],"j":[{"id":1,"name":"j"}],
                "k":[[],[1]],"l":[[[1],[]],[],[[2,3]]],"m":[null],"n":[]}"#,
            r#"{"a":[],"b":[],"c":[],"d":[],"e":[0,0,0],"f":[0,"",0],"g":[],"h":[],"i":[],
                "j":[{"id":0,"name":""}],"k":[[],[]],"l":[],"m":[null],"n":[]}"#;
        Maps:
            r#"{"a":{"x":[1],"":[]},"b":{"1":{"id":1,"name":"b"}},"c":{"x":true,"é":false},
                "d":{"true":1,"false":-1},"e":{"e":{"-5":null,"7":1.5}},"f":{"1":2,"3":4},
                "g":{"red":"dark-green","a \"quoted\" name":"red",
                    "a name that is longer than thirty-two bytes":"a \"quoted\" name"},
                "h":{"x":null}}"#,
            r#"{"a":{},"b":{},"c":{},"d":{},"e":{},"f":{},"g":{},"h":{}}"#;
        Vec<Color>: r#"["red","dark-green","quoted"]"#;
        (u8, (u8, u8)): "[1,[2,3]]";
    }
}

fn seven() -> u8 {
    7
}

fn is_zero(n: &u8) -> bool {
    *n == 0
}

#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
#[serde(rename_all = "camelCase")]
struct Attributes {
    first_name: String,
    #[serde(rename = "type")]
    kind: u8,
    r#match: u8,
    #[serde(default)]
    with_default: Vec<u8>,
    #[serde(default = "seven")]
    with_seven: u8,
    #[serde(rename(serialize = "written", deserialize = "read"))]
    two_names: u8,
    #[serde(alias = "other", alias = "another")]
    aliased: Small,
    #[serde(alias = "plain_other")]
    aliased_plain: u8,
    #[serde(skip)]
    never: PhantomData<fn(Foreign)>,
    #[serde(skip, default = "seven")]
    never_but_seven: u8,
    #[serde(skip_serializing)]
    not_written: Option<u8>,
    #[serde(skip_deserializing)]
    not_read: u8,
    #[serde(rename = "with \"quotes\", a \\, an é and a \n")]
    strange: u8,
    r#struct: PhantomData<Foreign>,
}

/// All fields can come from here.
#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
#[serde(default)]
struct AllDefault {
    a: u8,
    b: String,
    c: Vec<Small>,
    #[serde(default)]
    d: u8,
    #[serde(skip)]
    e: u8,
}

impl Default for AllDefault {
    fn default() -> Self {
        AllDefault { a: 1, b: "b".into(), c: vec![Small { id: 1, name: "c".into() }], d: 4, e: 5 }
    }
}

#[test]
fn attributes() {
    judge! {
        Attributes:
            r#"{"firstName":"a","type":1,"match":2,"withDefault":[3],"withSeven":4,"read":5,
                "aliased":{"id":6,"name":"x"},"aliasedPlain":7,"notWritten":8,"struct":null,
                "with \"quotes\", a \\, an é and a \n":9}"#,
            r#"{"firstName":"a","type":1,"match":2,"read":5,"another":{"id":6,"name":"x"},
                "plain_other":7,"struct":null,"with \"quotes\", a \\, an é and a \n":9}"#;
        Vec<AllDefault>: r#"[{"a":2,"b":"x","c":[],"d":5},{"b":"y"},{"x":1,"y":[2]}]"#;
    }
}

/// Which fields are written depends on the values. All cases that differ for the
/// commas between them: at the start, in between, at the end, and all of them.
#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
struct SkipStart {
    #[serde(skip_serializing_if = "Option::is_none")]
    a: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    b: Option<String>,
    c: u8,
    d: String,
}

#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
struct SkipMiddle {
    a: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    b: Vec<u8>,
    #[serde(default, skip_serializing_if = "is_zero")]
    c: u8,
    d: Small,
}

#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
struct SkipEnd {
    a: String,
    b: Small,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    c: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    d: Option<Small>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
struct SkipAll {
    #[serde(skip_serializing_if = "Option::is_none")]
    a: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    b: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    c: Option<Box<SkipAll>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    d: Option<Vec<SkipAll>>,
}

#[test]
fn fields_that_are_not_always_written() {
    judge! {
        Vec<SkipStart>:
            r#"[{"a":1,"b":"b","c":2,"d":"d"},{"a":1,"c":2,"d":"d"},{"b":"b","c":2,"d":"d"},
                {"c":2,"d":""}]"#;
        Vec<SkipMiddle>:
            r#"[{"a":"a","b":[1],"c":1,"d":{"id":1,"name":"d"}},{"a":"","d":{"id":1,"name":"d"}},
                {"a":"a","b":[],"c":0,"d":{"id":1,"name":""}}]"#;
        Vec<SkipEnd>:
            r#"[{"a":"a","b":{"id":1,"name":"b"},"c":"c","d":{"id":1,"name":"d"}},
                {"a":"a","b":{"id":1,"name":"b"},"c":"","d":null}]"#;
        SkipAll:
            r#"{"a":1,"b":"b","c":{"b":"b","d":[{},{"a":1},{"b":"b"}]},"d":[]}"#,
            r#"{"d":[{"c":{"c":{}}}]}"#;
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
struct Empty {}

#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
struct Unit;

#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
struct Two(u8, String);

#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
struct TwoOfThree(Small, #[serde(skip)] u8, Vec<u8>);

#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
struct New(Small);

#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
#[serde(transparent)]
struct Marked<T> {
    #[serde(skip)]
    marker: PhantomData<T>,
    value: Vec<u8>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
struct Shapes {
    a: Empty,
    b: Unit,
    c: Two,
    d: New,
    e: Marked<Foreign>,
    f: Option<Unit>,
    g: TwoOfThree,
}

/// Serde cannot read or write this one, and neither can we.
#[derive(Debug, PartialEq)]
struct Foreign;

#[test]
fn structs_of_all_shapes() {
    judge! {
        Shapes:
            r#"{"a":{},"b":null,"c":[1,"c"],"d":{"id":1,"name":"d"},"e":[1,2],"f":null,
                "g":[{"id":1,"name":"g"},[1]]}"#;
    }
}

/// `{"Variant": content}`
#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
enum Outside {
    Unit,
    New(u8),
    NewText(String),
    NewSmall(Small),
    List(u8, String),
    Object {
        a: u8,
        #[serde(skip_serializing_if = "Option::is_none")]
        b: Option<String>,
    },
    #[serde(rename = "")]
    NoName(Vec<Outside>),
    Nothing {},
    #[serde(rename_all = "SCREAMING_SNAKE_CASE")]
    Loud {
        one_two: u8,
    },
}

/// `{"type": "Variant", ...}`
#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
#[serde(tag = "type", rename_all = "snake_case", rename_all_fields = "camelCase")]
enum Inside {
    Unit,
    New(Small),
    AsMap(BTreeMap<String, String>),
    AlsoTagged(OtherTag),
    Skips(SkipAll),
    Object {
        some_field: u8,
        b: String,
    },
    AllSkipped {
        #[serde(skip_serializing_if = "Option::is_none")]
        a: Option<u8>,
        #[serde(skip_serializing_if = "Option::is_none")]
        b: Option<String>,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
#[serde(tag = "kind")]
enum OtherTag {
    One,
    Two { a: String },
}

/// `{"type": "Variant", "content": content}`
#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
#[serde(tag = "t", content = "c")]
enum Beside {
    Unit,
    New(u8),
    NewSmall(Small),
    List(u8, String),
    Object { a: u8, b: Vec<Beside> },
}

/// Just `content`.
#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
#[serde(untagged)]
enum Nowhere {
    Unit,
    Number(i64),
    Float(f64),
    Text(String),
    List(u8, String),
    // Before the struct, which Serde would also take for a list.
    Many(Vec<Nowhere>),
    Small(Small),
    Object { a: Box<Nowhere> },
}

/// All of these are plain values.
#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
#[serde(untagged)]
enum TextOrNumber {
    Number(u32),
    Bool(bool),
    Text(String),
}

#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
#[serde(rename_all = "lowercase")]
enum Level3 {
    Low,
    High,
    #[serde(other)]
    Other,
}

#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
struct Enums {
    a: Outside,
    b: Inside,
    c: Beside,
    d: Nowhere,
    e: TextOrNumber,
    f: Option<TextOrNumber>,
    g: Option<Outside>,
    h: Vec<TextOrNumber>,
    i: Level3,
    j: Option<Color>,
}

#[test]
fn enums() {
    judge! {
        Vec<Outside>:
            r#"["Unit",{"New":1},{"NewText":"\n"},{"NewSmall":{"id":1,"name":"x"}},{"List":[1,"x"]},
                {"Object":{"a":1,"b":"b"}},{"Object":{"a":1}},{"":["Unit",{"New":2}]},{"Nothing":{}},
                {"Loud":{"ONE_TWO":1}},{"Unit":null}]"#;
        Vec<Inside>:
            r#"[{"type":"unit"},{"type":"new","id":1,"name":"x"},{"type":"also_tagged","kind":"One"},
                {"kind":"Two","a":"a","type":"also_tagged"},{"type":"skips","b":"b"},
                {"type":"skips"},{"type":"object","someField":1,"b":"b"},
                {"b":"b","type":"object","x":[1,2],"someField":1},{"type":"all_skipped","b":"b"},
                {"type":"all_skipped"},{"type":"something else","x":1}]"#;
        Vec<Beside>:
            r#"[{"t":"Unit"},{"t":"New","c":1},{"c":{"id":1,"name":"x"},"t":"NewSmall"},
                {"t":"List","c":[1,"x"]},{"t":"Object","c":{"a":1,"b":[{"t":"Unit"}]}}]"#;
        Vec<Nowhere>:
            r#"[null,1,-1,1.5,"text",{"id":1,"name":"x"},[1,"x"],{"a":{"a":null}},[1,2,[]]]"#;
        Vec<TextOrNumber>: r#"[1,true,"x",4294967295]"#;
        Enums:
            r#"{"a":"Unit","b":{"type":"unit"},"c":{"t":"Unit"},"d":null,"e":1,"f":"x","g":{"New":1},
                "h":[1,"x"],"i":"low","j":"red"}"#,
            r#"{"a":{"New":1},"b":{"type":"new","id":1,"name":"x"},"c":{"t":"New","c":1},"d":1.5,
                "e":"x","f":null,"g":null,"h":[],"i":"none","j":null}"#;
    }
}

/// A map can take the tag for one of its own members. Serde takes it away first, so
/// there is a difference, but none that matters for writing.
#[test]
fn maps_with_a_tag() {
    let members = BTreeMap::from([("a".to_owned(), "b".to_owned())]);
    for value in [Inside::AsMap(members), Inside::AsMap(BTreeMap::new())] {
        assert_eq!(boltjson::to_vec(&value), serde_json::to_vec(&value).unwrap());
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
#[serde(deny_unknown_fields)]
struct Strict {
    a: u8,
    #[serde(default, alias = "bb")]
    b: Vec<StrictEnum>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
#[serde(tag = "type", deny_unknown_fields)]
enum StrictEnum {
    A { a: u8 },
    B { b: String, c: Option<u8> },
}

#[test]
fn strict_types() {
    judge! {
        Strict:
            r#"{"a":1,"b":[{"type":"A","a":1},{"b":"b","type":"B"},{"type":"B","b":"b","c":1}]}"#,
            r#"{"bb":[],"a":1}"#,
            r#"{"a":1}"#;
    }
}

/// Types with parameters of all kinds.
#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
struct Generic<'a, S, T: Copy, const N: usize>
where
    S: Clone,
{
    #[serde(borrow)]
    a: Cow<'a, str>,
    b: Vec<S>,
    c: Option<T>,
    d: [u8; 2],
    #[serde(default)]
    e: S,
    #[serde(skip)]
    f: PhantomData<[(); N]>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
enum Either<A, B> {
    Left(A),
    Right { b: B },
}

#[test]
fn generic_types() {
    judge! {
        Generic<String, u8, 3>: r#"{"a":"a","b":["x","y"],"c":1,"d":[1,2],"e":"e"}"#;
        Generic<Option<bool>, char, 0>: r#"{"a":"a","b":[true,null],"c":"x","d":[1,2],"e":false}"#;
        Vec<Either<u8, Either<String, Small>>>:
            r#"[{"Left":1},{"Right":{"b":{"Left":"x"}}},
                {"Right":{"b":{"Right":{"b":{"id":1,"name":"x"}}}}}]"#;
    }
}

/// A type of a trait, and a length that Serde cannot handle.
#[test]
fn associated_types() {
    trait Has {
        type Item;
    }
    #[derive(Debug, PartialEq)]
    struct Of;
    impl Has for Of {
        type Item = Vec<u8>;
    }
    #[derive(Debug, PartialEq, FromJson, ToJson)]
    struct Owner<T: Has, const N: usize> {
        item: T::Item,
        list: [u8; N],
    }
    let text = br#"{"item":[1,2],"list":[1,2,3,4]}"#;
    let owner: Owner<Of, 4> = boltjson::from_slice(text).unwrap();
    assert_eq!(owner, Owner { item: vec![1, 2], list: [1, 2, 3, 4] });
    assert_eq!(boltjson::to_vec(&owner), text);
}

/// Types that contain themselves.
#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
struct Node {
    value: i32,
    left: Option<Box<Node>>,
    children: Vec<Node>,
    #[serde(default)]
    named: BTreeMap<String, Node>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
enum Formula {
    Number(f64),
    Sum(Box<Formula>, Box<Formula>),
    Negative(Box<Formula>),
    Call { name: String, with: Vec<Formula> },
}

#[test]
fn types_that_contain_themselves() {
    judge! {
        Node:
            r#"{"value":1,"left":{"value":2,"left":null,"children":[]},"children":[
                {"value":3,"left":null,"children":[{"value":4,"left":null,"children":[]}]}],
                "named":{"a":{"value":5,"left":null,"children":[]}}}"#;
        Formula:
            r#"{"Sum":[{"Number":1},{"Negative":{"Call":{"name":"f","with":[{"Number":0.5}]}}}]}"#;
    }
}

/// Nobody can use up the whole stack with a document that goes on and on.
#[test]
fn there_is_a_limit_for_the_depth() {
    #[derive(Debug, PartialEq, FromJson, ToJson)]
    struct Deep(Vec<Deep>);
    let deep = |depth: usize| "[".repeat(depth) + &"]".repeat(depth);
    // The first one is not inside of anything.
    assert!(boltjson::from_str::<Deep>(&deep(1 + 128)).is_ok());
    for depth in [2 + 128, 100_000] {
        let kind = boltjson::from_str::<Deep>(&deep(depth)).unwrap_err().kind;
        assert_eq!(kind, ErrorKind::TooDeep, "{depth}");
    }

    #[derive(Debug, FromJson)]
    #[allow(dead_code)]
    struct Chain {
        next: Option<Box<Chain>>,
    }
    let text = r#"{"next":"#.repeat(100_000);
    assert_eq!(boltjson::from_str::<Chain>(&text).unwrap_err().kind, ErrorKind::TooDeep);

    // What nobody asked for does not matter.
    let text = format!(r#"{{"x":{},"next":null}}"#, deep(100_000));
    assert!(boltjson::from_str::<Chain>(&text).unwrap().next.is_none());
}

/// Structs with so many fields that the usual way is not enough.
macro_rules! large {
    ($name:ident $values:ident: $($field:ident)+) => {
        #[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
        struct $name { $($field: u16),+ }

        fn $values() -> String {
            let mut count = 0;
            let members = [$(stringify!($field)),+].map(|name| {
                count += 1;
                format!("\"{name}\":{count}")
            });
            format!("{{{}}}", members.join(","))
        }
    };
}

large!(SixtyFour sixty_four:
    a0 a1 a2 a3 a4 a5 a6 a7 b0 b1 b2 b3 b4 b5 b6 b7 c0 c1 c2 c3 c4 c5 c6 c7 d0 d1 d2 d3 d4 d5 d6 d7
    e0 e1 e2 e3 e4 e5 e6 e7 f0 f1 f2 f3 f4 f5 f6 f7 g0 g1 g2 g3 g4 g5 g6 g7 h0 h1 h2 h3 h4 h5 h6 h7);
large!(SixtyFive sixty_five:
    a0 a1 a2 a3 a4 a5 a6 a7 b0 b1 b2 b3 b4 b5 b6 b7 c0 c1 c2 c3 c4 c5 c6 c7 d0 d1 d2 d3 d4 d5 d6 d7
    e0 e1 e2 e3 e4 e5 e6 e7 f0 f1 f2 f3 f4 f5 f6 f7 g0 g1 g2 g3 g4 g5 g6 g7 h0 h1 h2 h3 h4 h5 h6 h7
    i0);
large!(Huge huge:
    a0 a1 a2 a3 a4 a5 a6 a7 b0 b1 b2 b3 b4 b5 b6 b7 c0 c1 c2 c3 c4 c5 c6 c7 d0 d1 d2 d3 d4 d5 d6 d7
    e0 e1 e2 e3 e4 e5 e6 e7 f0 f1 f2 f3 f4 f5 f6 f7 g0 g1 g2 g3 g4 g5 g6 g7 h0 h1 h2 h3 h4 h5 h6 h7
    i0 i1 i2 i3 i4 i5 i6 i7 j0 j1 j2 j3 j4 j5 j6 j7 k0 k1 k2 k3 k4 k5 k6 k7 l0 l1 l2 l3 l4 l5 l6 l7
    m0 m1 m2 m3 m4 m5 m6 m7 n0 n1 n2 n3 n4 n5 n6 n7 o0 o1 o2 o3 o4 o5 o6 o7 p0 p1 p2 p3 p4 p5 p6 p7
    q0 q1 q2 q3 q4 q5 q6 q7 r0 r1 r2 r3 r4 r5 r6 r7 s0 s1 s2 s3 s4 s5 s6 s7 t0 t1 t2 t3 t4 t5 t6 t7);

#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
struct LongNames {
    #[serde(rename = "exactly thirty-one bytes, as is")]
    a: u8,
    #[serde(rename = "exactly thirty-two bytes, as is.")]
    b: String,
    #[serde(rename = "exactly thirty-three bytes, as is")]
    c: u8,
    #[serde(
        rename = "a name of more than one hundred and twenty-eight bytes, which is more than what is usually written in one go, so it needs special care"
    )]
    d: LongerNames,
    #[serde(
        rename = "a second name of more than one hundred and twenty-eight bytes, with an é somewhere, which is more than what is usually written in one"
    )]
    e: Vec<LongerNames>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
struct LongerNames {
    #[serde(
        rename = "the first name of a struct, which is a part of what comes before all of it, of a hundred bytes"
    )]
    a: LongestNames,
}

#[derive(Debug, PartialEq, Serialize, Deserialize, FromJson, ToJson)]
struct LongestNames {
    #[serde(
        rename = "and one more level, where the first name has almost as many bytes as the other one has"
    )]
    a: String,
}

#[test]
fn many_fields_and_long_names() {
    judge! {
        SixtyFour: &sixty_four();
        SixtyFive: &sixty_five();
        Huge: &huge();
    }
    let longest = LongestNames { a: "x".into() };
    let names = LongNames {
        a: 1,
        b: "b".into(),
        c: 2,
        d: LongerNames { a: longest },
        e: (0..3).map(|i| LongerNames { a: LongestNames { a: "y".repeat(i) } }).collect(),
    };
    let text = serde_json::to_string(&names).unwrap();
    judge! { LongNames: &text; }
}

/// Names in our own code do not get mixed up with those in the code around it.
mod other_names {
    #![allow(dead_code, non_camel_case_types)]

    type Result = u8;
    type Option = u16;
    struct Some;
    struct None;
    struct Ok;
    struct Err;
    struct Default;
    struct String;
    struct Vec;
    mod boltjson {}
    mod std {}
    mod core {}

    #[derive(Debug, PartialEq, boltjson_again::FromJson, boltjson_again::ToJson)]
    #[json(crate = "boltjson_again")]
    pub struct Strange<__T, S> {
        pub reader: Result,
        pub memo: Option,
        pub places: u32,
        pub walk: __T,
        pub keys: S,
        pub at: Key,
        pub out: Layout,
        pub before: Gap,
        pub simd: Place,
    }

    #[derive(Debug, PartialEq, boltjson_again::FromJson, boltjson_again::ToJson)]
    #[json(crate = "boltjson_again")]
    pub enum Key {
        Some,
        None,
    }
    #[derive(Debug, PartialEq, boltjson_again::FromJson, boltjson_again::ToJson)]
    #[json(crate = "boltjson_again")]
    pub enum Layout {
        Ok { name: u8, value: u8, is_object: u8 },
        Err(u8, u8),
    }
    #[derive(Debug, PartialEq, boltjson_again::FromJson, boltjson_again::ToJson)]
    #[json(crate = "boltjson_again")]
    pub struct Gap(pub u8);
    #[derive(Debug, PartialEq, boltjson_again::FromJson, boltjson_again::ToJson)]
    #[json(crate = "boltjson_again", untagged)]
    pub enum Place {
        Default(u8),
        Clone(bool),
    }

    use ::boltjson as boltjson_again;
}

#[test]
fn names_do_not_get_mixed_up() {
    use other_names::*;
    let text = br#"{"reader":1,"memo":2,"places":3,"walk":4,"keys":"x","at":"None","out":{"Ok":{"name":1,"value":2,"is_object":3}},"before":5,"simd":true}"#;
    let strange: Strange<u8, String> = boltjson::from_slice(text).unwrap();
    assert_eq!(strange.out, Layout::Ok { name: 1, value: 2, is_object: 3 });
    assert_eq!(strange.simd, Place::Clone(true));
    assert_eq!(boltjson::to_vec(&strange), text);
}

/// Where Serde and we are different on purpose.
#[test]
fn known_differences() {
    // If a member is there twice, the first one counts.
    let text = r#"{"id":1,"name":"a","id":2}"#;
    assert!(serde_json::from_str::<Small>(text).is_err());
    assert_eq!(boltjson::from_str(text), Ok(Small { id: 1, name: "a".into() }));
    #[derive(Debug, PartialEq, FromJson)]
    struct ThreeNames {
        #[json(alias = "b", alias = "c")]
        a: u8,
        #[json(alias = "e")]
        d: Vec<u8>,
    }
    for (text, a, d) in [
        (r#"{"c":1,"b":2,"a":3,"e":[1],"d":[2]}"#, 1, 1),
        (r#"{"d":[2],"b":2,"a":3,"e":[1],"c":1}"#, 2, 2),
        (r#"{"a":3,"e":[1],"d":[2],"c":1,"b":2}"#, 3, 1),
    ] {
        assert_eq!(boltjson::from_str(text), Ok(ThreeNames { a, d: vec![d] }), "{text}");
    }
    // A struct is always an object.
    assert!(serde_json::from_str::<Small>(r#"[1,"a"]"#).is_ok());
    assert!(boltjson::from_str::<Small>(r#"[1,"a"]"#).is_err());
    // What is left out has nothing to do with the rest.
    assert_eq!(serde_json::to_string(&[f64::NAN, f64::INFINITY]).unwrap(), "[null,null]");
    assert_eq!(boltjson::to_vec(&[f64::NAN, f64::INFINITY]), b"[null,null]");
}

#[test]
fn errors_say_what_is_wrong_and_where() {
    use ErrorKind::*;
    #[track_caller]
    fn check<T: for<'a> FromJson<'a> + Debug>(text: &str, kind: ErrorKind, position: usize) {
        assert_eq!(boltjson::from_str::<T>(text).unwrap_err(), Error { kind, position }, "{text}");
    }
    check::<Small>(r#"{"id":1}"#, Missing("name"), 8);
    check::<Small>(r#"{"id":"1","name":"a"}"#, WrongType, 6);
    check::<Small>(r#"{"id":4294967296,"name":"a"}"#, OutOfRange, 6);
    check::<Small>(r#"{"id":1.5,"name":"a"}"#, WrongType, 6);
    check::<Vec<u8>>("[1,2,x]", NoValue, 5);
    check::<Vec<u8>>("[1,2.]", WrongNumber, 5);
    check::<Vec<u8>>("[1,true ,x]", WrongType, 3);
    check::<Vec<u8>>("[1,\"x\"x]", WrongType, 3);
    check::<Vec<u8>>("[1,truex]", NoValue, 3);
    check::<Vec<u8>>("[1,2", UnexpectedEnd, 4);
    check::<[u8; 2]>("[1]", WrongLength, 2);
    check::<[u8; 2]>("[1,2,3]", WrongLength, 4);
    check::<char>(r#""ab""#, WrongLength, 0);
    check::<f32>("1e39", OutOfRange, 0);
    check::<Color>(r#""blue""#, UnknownVariant, 0);
    check::<Outside>(r#"{"Blue":1}"#, UnknownVariant, 1);
    check::<Outside>(r#""New""#, WrongType, 0);
    check::<Beside>(r#"{"t":"New"}"#, Missing("c"), 11);
    check::<Beside>(r#"{"c":1}"#, Missing("t"), 7);
    check::<Nowhere>("true", UnknownVariant, 0);
    check::<Strict>(r#"{"a":1,"c":1}"#, UnknownMember, 7);
    check::<u8>("1 2", TrailingText, 2);
    // The largest ones are read in another way, but they say the same.
    check::<u64>("-5", WrongType, 0);
    check::<u128>("-5", WrongType, 0);
    check::<u64>("18446744073709551616", OutOfRange, 0);
    check::<u128>("340282366920938463463374607431768211456", OutOfRange, 0);
}

/// Texts are searched for control characters in different ways, depending on where they are.
#[test]
fn no_control_character_is_missed() {
    #[derive(Debug, PartialEq, Deserialize, FromJson)]
    struct Text {
        a: String,
    }
    let places = [
        (r#"{"a":""#, r#""}"#),
        (r#"{"a":"\"é"#, r#""}"#),
        (r#"{"b":""#, r#"","a":""}"#),
        (r#"{"b":"\\"#, r#"","a":""}"#),
        (r#"{"b":[""#, r#""],"a":""}"#),
        (r#"{"b":[[],"\n"#, r#""],"a":""}"#),
        (r#"{"b":{"c":""#, r#""},"a":""}"#),
        (r#"{"b":{"c":{},"d":"\t"#, r#""},"a":""}"#),
        (r#"{""#, r#"":1,"a":""}"#),
        (r#"{"a":""}  "#, " "),
    ];
    for byte in (0..0x80).filter(|byte| !b"\"\\".contains(byte)) {
        for len in [0, 1, 7, 15, 16, 31, 32, 33, 50, 62, 63, 64, 65, 100, 130, 200] {
            for (start, end) in places {
                let is_in_a_text = !start.contains('}') || start.contains("{}");
                let start =
                    if is_in_a_text { start.to_string() + &"x".repeat(len) } else { start.into() };
                let text = format!("{start}{}{}{end}", byte as char, "y".repeat(len % 40));
                let found = boltjson::from_str::<Text>(&text);
                assert_eq!(found.is_ok(), serde_json::from_str::<Text>(&text).is_ok(), "{text:?}");
                if byte < 0x20 && is_in_a_text {
                    let error = Error { kind: ErrorKind::ControlCharacter, position: start.len() };
                    assert_eq!(found, Err(error), "{text:?}");
                }
            }
        }
    }
}
