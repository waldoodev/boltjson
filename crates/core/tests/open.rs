//! Documents whose type nobody knows, read by us and by serde_json.
//!
//! The objects in them are mostly alike, as in real ones, but now and then something is
//! different: a member more or less, another order, a value that was the same a hundred
//! times. What was learned from earlier documents must never make a difference.

use std::rc::Rc;

use boltjson::__open::{Maker, Memory, Wide};
use boltjson::Error;
use boltjson::lab::{Level, open_with};

#[derive(Clone, Debug)]
enum Value {
    Null,
    Bool(bool),
    Whole(i64),
    Large(String),
    Float(f64),
    Text(String),
    List(Vec<Value>),
    Object(Vec<(Rc<str>, Value)>),
}

/// It can make objects whose shape is known in two ways.
struct Simple<const AT_ONCE: bool>;

#[derive(Clone, Debug, PartialEq)]
enum Problem {
    Json(Error),
    /// Some string is no UTF-8.
    Text,
}

impl From<Error> for Problem {
    fn from(error: Error) -> Self {
        Problem::Json(error)
    }
}

impl From<std::str::Utf8Error> for Problem {
    fn from(_: std::str::Utf8Error) -> Self {
        Problem::Text
    }
}

type Members = Vec<(Rc<str>, Value)>;

struct Model {
    members: Members,
    /// The names of those that do not always stay the same.
    change: Vec<Rc<str>>,
}

/// What is known from earlier documents.
type Known = Memory<Rc<str>, Model, Value>;

/// The same for each way of making objects.
#[derive(Default)]
struct Both {
    usual: Known,
    at_once: Known,
}

impl<const AT_ONCE: bool> Maker for Simple<AT_ONCE> {
    type Value = Value;
    type Object = Members;
    type Name = Rc<str>;
    type Model = Model;
    type Kept = Value;
    type Want = ();
    type Error = Problem;

    /// Python has a higher limit, but it should work for all lengths.
    const WIDE: usize = 1;

    fn null(&mut self, _: ()) -> Result<Value, Problem> {
        Ok(Value::Null)
    }
    fn boolean(&mut self, value: bool, _: ()) -> Result<Value, Problem> {
        Ok(Value::Bool(value))
    }
    fn whole(&mut self, number: i64, _: ()) -> Result<Value, Problem> {
        Ok(Value::Whole(number))
    }
    fn large(&mut self, digits: &str, _: ()) -> Result<Value, Problem> {
        Ok(Value::Large(digits.to_owned()))
    }
    fn float(&mut self, number: f64, _: ()) -> Result<Value, Problem> {
        Ok(Value::Float(number))
    }
    fn string(&mut self, text: &[u8]) -> Result<Value, Problem> {
        Ok(Value::Text(str::from_utf8(text)?.to_owned()))
    }
    fn wide(&mut self, text: Wide<'_>) -> Result<Value, Problem> {
        Ok(Value::Text(match text {
            Wide::Bytes(text) => {
                assert!(!text.is_ascii());
                text.iter().map(|&byte| byte as char).collect()
            }
            Wide::Pairs(text) => {
                let units = text.as_chunks().0.iter().map(|&unit| u16::from_ne_bytes(unit));
                let text = String::from_utf16(&units.collect::<Vec<_>>()).unwrap();
                text.strip_prefix('\u{FEFF}').unwrap().to_owned()
            }
        }))
    }
    fn keep(&mut self, string: &Value) -> Value {
        assert!(matches!(string, Value::Text(_)));
        string.clone()
    }
    fn again(&mut self, string: &Value) -> Value {
        string.clone()
    }
    fn list(
        &mut self,
        items: impl ExactSizeIterator<Item = Value>,
        _: (),
    ) -> Result<Value, Problem> {
        let count = items.len();
        let items: Vec<_> = items.collect();
        assert_eq!(items.len(), count);
        Ok(Value::List(items))
    }
    fn floats<const N: usize>(&mut self, numbers: [f64; N], _: ()) -> Result<Value, Problem> {
        Ok(Value::List(numbers.map(Value::Float).into()))
    }
    fn wholes<const N: usize>(&mut self, numbers: [i64; N], _: ()) -> Result<Value, Problem> {
        Ok(Value::List(numbers.map(Value::Whole).into()))
    }
    fn name(&mut self, text: &[u8], _often: bool, _: ()) -> Result<Rc<str>, Problem> {
        Ok(str::from_utf8(text)?.into())
    }
    fn object(&mut self, _: ()) -> Result<Members, Problem> {
        Ok(Vec::new())
    }
    fn set(
        &mut self,
        object: &mut Members,
        name: &Rc<str>,
        value: Value,
        _: (),
    ) -> Result<(), Problem> {
        match object.iter_mut().find(|(known, _)| known == name) {
            Some((_, old)) => *old = value,
            None => object.push((name.clone(), value)),
        }
        Ok(())
    }
    fn get(&mut self, object: &Members, name: &Rc<str>, _: ()) -> Option<Value> {
        object.iter().find(|(known, _)| known == name).map(|(_, value)| value.clone())
    }
    fn count(&mut self, object: &Members) -> usize {
        object.len()
    }
    fn finish(&mut self, object: Members, _: ()) -> Result<Value, Problem> {
        Ok(Value::Object(object))
    }
    fn model(&mut self, object: Members, change: &[(&Rc<str>, ())], _: ()) -> Model {
        let is_nested = |value: &Value| matches!(value, Value::List(_) | Value::Object(_));
        assert!(!object.iter().any(|(_, value)| is_nested(value)));
        Model { members: object, change: change.iter().map(|(name, _)| (*name).clone()).collect() }
    }
    fn copy(&mut self, model: &Model) -> Result<Members, Problem> {
        Ok(model.members.clone())
    }
    fn look_up(&mut self, model: &Model, name: &Rc<str>, _: ()) -> Option<Value> {
        self.get(&model.members, name, ())
    }
    const AT_ONCE: bool = AT_ONCE;
    fn at_once(&mut self, model: &Model, values: &[(u32, Value)], _: ()) -> Result<Value, Problem> {
        assert_eq!(values.len(), model.change.len());
        let mut object = model.members.clone();
        for (name, (_, value)) in model.change.iter().zip(values) {
            self.set(&mut object, name, value.clone(), ())?;
        }
        Ok(Value::Object(object))
    }
    fn nothing(&mut self) -> Value {
        Value::Null
    }
}

/// Are they the same, with the members in the same order?
fn is_same(ours: &Value, theirs: &serde_json::Value) -> bool {
    use serde_json::Value as Theirs;
    match (ours, theirs) {
        (Value::Null, Theirs::Null) => true,
        (Value::Bool(a), Theirs::Bool(b)) => a == b,
        (Value::Text(a), Theirs::String(b)) => a == b,
        (Value::Whole(a), Theirs::Number(b)) => match b.as_i64() {
            Some(b) => *a == b,
            // Serde takes this as a float.
            None => *a == 0 && b.as_f64().is_some_and(|b| b.to_bits() == (-0.0f64).to_bits()),
        },
        (Value::Large(a), Theirs::Number(b)) => match b.as_u64() {
            Some(b) => a.parse() == Ok(b),
            None => a.parse().ok() == b.as_f64(),
        },
        (Value::Float(a), Theirs::Number(b)) => {
            b.is_f64() && b.as_f64().is_some_and(|b| a.to_bits() == b.to_bits())
        }
        (Value::List(a), Theirs::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| is_same(a, b))
        }
        (Value::Object(a), Theirs::Object(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| *a.0 == **b.0 && is_same(&a.1, b.1))
        }
        _ => false,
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
    fn pick<'t, T: ?Sized>(&mut self, from: &[&'t T]) -> &'t T {
        from[self.below(from.len())]
    }
}

/// What the values at some place are like.
enum Kind {
    /// The same text nearly each time.
    Same(String),
    /// One of a few texts.
    Few(Vec<String>),
    /// Any string, number or the like.
    Any,
    List(Box<Kind>),
    Object(Vec<(String, Kind)>),
    /// An object with names that never come again.
    Map(Box<Kind>),
    /// A number of some sort.
    Number(usize),
    /// A list with so many numbers.
    Row(usize, usize),
}

const NAMES: [&str; 24] = [
    "id",
    "a",
    "",
    "name",
    "text",
    "user",
    "created_at",
    "größe",
    "日本",
    "a_b",
    r"with \n escape",
    r"\u0061",
    "exactly_eight",
    "in_reply_to_status_id_str",
    "thirty_one_bytes_long_and_not_m",
    "thirty_two_bytes_long_and_not_mo",
    "thirty_three_bytes_long_and_not_m",
    "profile_background_image_url_https",
    "a name with sixty-four bytes, which is just what fits into it....",
    "a name with more bytes than sixty-four, which are too many to keep it for later",
    "item_00001_of_this_list",
    "item_00002_of_this_list",
    "😀",
    "}",
];

const PIECES: [&str; 27] = [
    "a",
    "Z",
    "0",
    " ",
    "the quick brown fox ",
    "é",
    "日本",
    "😀",
    r"\n",
    r#"\""#,
    r"\\",
    r"\/",
    r"\u00e9",
    r"\uD83D\uDE00",
    r"\u0000",
    "{",
    "}",
    "[",
    "]",
    ",",
    ":",
    "\u{7f}",
    "null",
    "12",
    "Mon Sep 24 03:35:21 +0000 2012",
    "0123456789abcdefghijklmnopqrstuvwxyz",
    "'",
];

const NUMBERS: [&str; 26] = [
    "0",
    "-0",
    "1",
    "-1",
    "12",
    "999",
    "1.0",
    "-0.0",
    "0.5",
    "1e3",
    "1E+3",
    "2.5e-3",
    "250075927172759552",
    "9223372036854775807",
    "-9223372036854775808",
    "9223372036854775808",
    "18446744073709551615",
    "18446744073709551616",
    "-9223372036854775809",
    "123456789012345678901234567890",
    "1e-400",
    "0.000000000000000000000000000000000000000001",
    "3.141592653589793238462643383279",
    "10000000000000000000000000000000000000000000000000000000.5",
    "5e-324",
    "1.7976931348623157e308",
];

struct Writer<'d> {
    dice: &'d mut Dice,
    out: String,
    /// How many spaces there are at different places.
    spaces: [usize; 4],
    is_messy: bool,
    /// Something unexpected comes once in so many times.
    odd: usize,
}

impl Writer<'_> {
    fn gap(&mut self, place: usize) {
        let mut count = self.spaces[place];
        if self.is_messy && self.dice.once_in(20) {
            let most = if self.dice.once_in(5) { 100 } else { 4 };
            count = self.dice.below(most);
        }
        for i in 0..count {
            self.out.push(if i == 0 && place == 0 { '\n' } else { ' ' });
        }
    }

    fn string(&mut self) {
        self.out.push('"');
        let most = self.dice.pick(&[&1, &4, &12]);
        for _ in 0..self.dice.below(*most + 1) {
            let piece = self.dice.pick(&PIECES);
            self.out.push_str(piece);
        }
        self.out.push('"');
    }

    fn scalar(&mut self) {
        match self.dice.below(8) {
            0 => self.out.push_str("null"),
            1 => self.out.push_str("true"),
            2 => self.out.push_str("false"),
            3 => {
                let number = self.dice.pick(&NUMBERS);
                self.out.push_str(number);
            }
            4 => {
                let shift = self.dice.below(64);
                self.out.push_str(&(self.dice.next() as i64 >> shift).to_string());
            }
            5 => {
                let number = f64::from_bits(self.dice.next());
                let number = if number.is_finite() { number } else { 0.25 };
                self.out.push_str(&serde_json::to_string(&number).unwrap());
            }
            _ => self.string(),
        }
    }

    fn number(&mut self, sort: usize) {
        let random = self.dice.next();
        let sign = if random & 1 == 0 { "" } else { "-" };
        let digits = random >> self.dice.pick(&[&4, &30, &50, &60]);
        let places = self.dice.below(12) + 1;
        let number = match sort {
            0 => format!("{sign}{digits}"),
            1 => format!("{sign}{}.{}", digits % 1000, random % 10u64.pow(places as u32)),
            2 => format!("{sign}{}.{:04}", digits % 10, random >> 40 & 0xFFF),
            3 => format!("{sign}0.{digits}"),
            4 => format!("{sign}{}.{}e-{:02}", digits % 10, random >> 30, places),
            5 => format!("{sign}{}e{}", digits % 100, places as i32 - 6),
            6 => return self.number(random as usize / 2 % 6),
            _ => return self.number(if random.is_multiple_of(20) { 0 } else { 2 }),
        };
        self.out.push_str(&number);
    }

    fn value(&mut self, kind: &Kind) {
        if self.dice.once_in(self.odd * 4) {
            match self.dice.below(4) {
                0 => self.out.push_str("{}"),
                1 => self.out.push_str("[ ]"),
                2 => self.out.push_str(r#"[1,{"id":[2]}]"#),
                _ => self.scalar(),
            }
            return;
        }
        match kind {
            Kind::Same(text) => self.out.push_str(text),
            Kind::Few(texts) => {
                let i = self.dice.below(texts.len());
                self.out.push_str(&texts[i]);
            }
            Kind::Any => self.scalar(),
            Kind::Number(sort) => self.number(*sort),
            Kind::Row(count, sort) => {
                self.out.push('[');
                for i in 0..*count {
                    if i > 0 {
                        self.gap(1);
                        self.out.push(',');
                        self.gap(3);
                    }
                    self.number(*sort);
                }
                self.out.push(']');
            }
            Kind::List(kind) => {
                self.out.push('[');
                let is_number = matches!(**kind, Kind::Number(_) | Kind::Row(..));
                let most = self.dice.pick(&[&0, &3, &8, if is_number { &300 } else { &40 }]);
                for i in 0..self.dice.below(*most + 1) {
                    if i > 0 {
                        self.out.push(',');
                    }
                    self.gap(0);
                    self.value(kind);
                    self.gap(1);
                }
                self.out.push(']');
            }
            Kind::Object(members) => {
                self.out.push('{');
                let mut order: Vec<_> = (0..members.len()).collect();
                if self.dice.once_in(self.odd) && !members.is_empty() {
                    match self.dice.below(4) {
                        // One less, one twice, or two in another order.
                        0 | 1 => drop(order.remove(self.dice.below(members.len()))),
                        2 => order.push(self.dice.below(members.len())),
                        _ => order
                            .swap(self.dice.below(members.len()), self.dice.below(members.len())),
                    }
                }
                for (i, &member) in order.iter().enumerate() {
                    let (name, kind) = &members[member];
                    self.member(i == 0, name, kind);
                }
                if self.dice.once_in(self.odd) {
                    let name = self.dice.pick(&NAMES);
                    self.member(order.is_empty(), name, &Kind::Any);
                }
                self.gap(0);
                self.out.push('}');
            }
            Kind::Map(kind) => {
                self.out.push('{');
                for i in 0..self.dice.below(6) {
                    let name = format!("{:x}", self.dice.next());
                    self.member(i == 0, &name, kind);
                }
                self.gap(0);
                self.out.push('}');
            }
        }
    }

    fn member(&mut self, is_first: bool, name: &str, kind: &Kind) {
        if !is_first {
            self.gap(1);
            self.out.push(',');
        }
        self.gap(0);
        self.out.push('"');
        self.out.push_str(name);
        self.out.push('"');
        self.gap(2);
        self.out.push(':');
        self.gap(3);
        self.value(kind);
    }
}

fn writer(dice: &mut Dice) -> Writer<'_> {
    let styles = [[0, 0, 0, 0], [0, 0, 0, 1], [5, 0, 0, 1], [1, 1, 1, 1], [0, 2, 0, 40]];
    let spaces = styles[dice.below(styles.len())];
    let odd = *dice.pick(&[&1, &6, &30, &1000]);
    Writer { is_messy: dice.once_in(6), odd, dice, out: String::new(), spaces }
}

/// The text of a random string, number or the like.
fn scalar(dice: &mut Dice) -> String {
    let mut writer = writer(dice);
    writer.scalar();
    writer.out
}

fn kind(dice: &mut Dice, depth: usize) -> Kind {
    match dice.below(if depth < 4 { 12 } else { 7 }) {
        0..=2 => Kind::Same(scalar(dice)),
        3 => Kind::Few((0..2 + dice.below(3)).map(|_| scalar(dice)).collect()),
        4..=6 => Kind::Any,
        7 | 8 => {
            let item = match dice.below(4) {
                0 => Kind::Number(dice.below(8)),
                1 => Kind::Row(dice.below(6), dice.below(8)),
                _ => kind(dice, depth + 1),
            };
            Kind::List(Box::new(item))
        }
        9 => Kind::Map(Box::new(kind(dice, depth + 1))),
        _ => object(dice, depth),
    }
}

fn object(dice: &mut Dice, depth: usize) -> Kind {
    let most = *dice.pick(&[&3, &6, &20]);
    let mut members: Vec<(String, Kind)> = Vec::new();
    for _ in 0..dice.below(most) + 1 {
        let name = dice.pick(&NAMES);
        if members.iter().all(|(known, _)| *known != name) {
            members.push((name.to_owned(), kind(dice, depth + 1)));
        }
    }
    Kind::Object(members)
}

fn setting(name: &str, usual: u64) -> u64 {
    std::env::var(name).map_or(usual, |text| text.parse().unwrap())
}

/// Reads a document alone, or also inside of so many others that this is done in another way.
fn check(text: &[u8], memory: &mut Both) -> bool {
    let around = [
        ("", "", 0),
        ("[", "]", 40),
        ("{\"a\":", "}", 40),
        ("[ 1, {\"b\\u0061\" :[", "] ,\"c\":{}}\n]", 15),
    ];
    let (before, after, count) = around[text.len() % around.len()];
    if count > 0 {
        let (before, after) = (before.repeat(count), after.repeat(count));
        compare(&[before.as_bytes(), text, after.as_bytes()].concat(), memory);
    }
    compare(text, memory)
}

/// Reads a document without knowing anything from earlier ones.
fn read(text: &[u8]) -> Result<Value, Problem> {
    open_with(Level::new(), text, &mut Simple::<false>, &mut Known::default(), ())
}

/// Reads a document in all ways there are and compares the results.
fn compare(text: &[u8], memory: &mut Both) -> bool {
    let theirs: Result<serde_json::Value, _> = serde_json::from_slice(text);
    let show = || String::from_utf8_lossy(text).into_owned();
    let warm = open_with(Level::new(), text, &mut Simple::<false>, &mut memory.usual, ());
    let quick = open_with(Level::new(), text, &mut Simple::<true>, &mut memory.at_once, ());
    let cold = read(text);
    let slow = open_with(Level::baseline(), text, &mut Simple::<false>, &mut Known::default(), ());
    for (ours, how) in [(&warm, "warm"), (&quick, "quick"), (&cold, "cold"), (&slow, "slow")] {
        match (ours, &theirs) {
            (Ok(ours), Ok(theirs)) => {
                assert!(is_same(ours, theirs), "{how}\n{}\n{ours:?}\n{theirs:?}", show());
            }
            (Err(error), Err(_)) => {
                assert_eq!(Err(error.clone()), cold.clone().map(drop), "{how}");
                assert!(*error != Problem::Text || str::from_utf8(text).is_err(), "{}", show());
            }
            (Ok(_), Err(error)) => panic!("{how}: only fine for us: {error}\n{}", show()),
            (Err(error), Ok(_)) => panic!("{how}: {error:?}\n{}", show()),
        }
    }
    warm.is_ok()
}

#[test]
fn documents_are_read_like_serde_does() {
    let mut dice = Dice(setting("BOLTJSON_SEED", 1));
    let (mut fine, mut broken) = (0, 0);
    // One memory for everything, and one that is new for each kind of document.
    let mut old = Both::default();
    for _ in 0..150 * setting("BOLTJSON_ROUNDS", 1) {
        let root = match dice.below(3) {
            0 => object(&mut dice, 0),
            _ => Kind::List(Box::new(object(&mut dice, 1))),
        };
        let mut new = Both::default();
        for _ in 0..12 {
            let mut writer = writer(&mut dice);
            writer.value(&root);
            let text = writer.out;
            let memory = if dice.once_in(2) { &mut old } else { &mut new };
            assert!(check(text.as_bytes(), memory), "{text}");
            fine += 1;
            // And with something wrong in it.
            for _ in 0..3 {
                let mut text = text.clone().into_bytes();
                if text.is_empty() {
                    continue;
                }
                let at = dice.below(text.len());
                match dice.below(4) {
                    0 => drop(text.remove(at)),
                    1 => text.truncate(at),
                    2 => {
                        text[at] =
                            *dice.pick(&[&b'"', &b'{', &b'}', &b',', &b' ', &b'0', &b'\\', &0xC3])
                    }
                    _ => text.insert(
                        at,
                        *dice.pick(&[&b'"', &b'[', &b']', &b':', &b'x', &b'1', &b'\n']),
                    ),
                }
                broken += !check(&text, memory) as usize;
            }
        }
    }
    println!("{fine} documents, {broken} broken ones");
}

#[test]
fn small_documents() {
    let mut memory = Both::default();
    let texts = [
        "{}",
        "[]",
        " { } ",
        "[ ]",
        "null",
        "true",
        "false",
        "nul",
        "tru",
        "truex",
        "0",
        "-",
        "01",
        "1.",
        ".5",
        "1e",
        "\"\"",
        "\"",
        "\"a",
        "\"\\\"",
        "{",
        "[",
        "]",
        "}",
        "",
        " ",
        "{\"a\"}",
        "{\"a\":}",
        "{\"a\":1,}",
        "{,\"a\":1}",
        "[1,]",
        "[,1]",
        "[1 2]",
        "{\"a\":1 \"b\":2}",
        "{\"a\" 1}",
        "[1}",
        "{\"a\":1]",
        "1 2",
        "{} {}",
        "{1:2}",
        "[[[[]]]]",
        "{\"a\":{\"a\":{}}}",
        "{\"a\":1}",
        "{\"a\": 1}",
        "{\"a\":  1}",
        "{\"a\":1 }",
        "{ \"a\":1}",
        "{\"a\":1,\"a\":2}",
        "{\"a\":1,\"b\":2,\"a\":3}",
        "\"\\ud800\"",
        "\"\\udc00\\ud800\"",
        "\"\t\"",
        "[\"\u{1}\"]",
        "123456789012345678901234567890123",
        "-123456789012345678901234567890123.5e1",
        "1e999",
    ];
    for _ in 0..30 {
        for text in texts {
            check(text.as_bytes(), &mut memory);
        }
    }
}

/// Objects of the same shape inside of each other, while it is still being learned.
#[test]
fn shapes_can_change_while_they_are_in_use() {
    fn nested(dice: &mut Dice, depth: usize, out: &mut String) {
        let kind = dice.below(20);
        *out += &format!("{{\"same\":{},\"more\":\"yes\",", if kind == 0 { 2 } else { 1 });
        *out += "\"inside\":";
        if depth > 0 && !dice.once_in(4) {
            nested(dice, depth - 1, out);
        } else {
            *out += "null";
        }
        *out += &format!(",\"other\":{},\"last\":\"{}\",", kind == 1, dice.below(3));
        *out += &format!("\"a\":1,\"b\":{}}}", if kind == 2 { "[]" } else { "0" });
    }
    let mut dice = Dice(setting("BOLTJSON_SEED", 1));
    for _ in 0..40 {
        let mut memory = Both::default();
        for _ in 0..60 {
            let mut text = String::new();
            nested(&mut dice, 12, &mut text);
            assert!(check(text.as_bytes(), &mut memory));
        }
    }
}

/// If a name comes twice, the last value counts, also if this one is always the same and the other
/// one is not.
#[test]
fn names_can_come_twice() {
    let kinds: [fn(u32) -> String; 3] = [
        |i| format!(r#"{{"a":{i},"b":{i},"a":3}}"#),
        |i| format!(r#"{{"a":3,"b":{i},"a":{i}}}"#),
        |i| format!(r#"{{"a":{i},"b":0,"a":1,"a":{i},"b":true}}"#),
    ];
    for kind in kinds {
        let mut memory = Both::default();
        let all: Vec<_> = (0..60).map(kind).collect();
        for text in &all {
            assert!(check(text.as_bytes(), &mut memory));
        }
        assert!(check(format!("[{}]", all.join(",")).as_bytes(), &mut memory));
    }
}

/// What is always the same gets compared in one go, and there can be a lot of it.
#[test]
fn much_can_stay_the_same() {
    // There are ends of objects everywhere, so it would be noticed if only a part is compared.
    let member = |i| format!("\"{i:02}\":\"{}\",", "}".repeat(240));
    let members: String = (0..40).map(member).collect();
    for more in 0..32 {
        let object = format!("{{{members}\"last\":\"{}\"}}", "}".repeat(more));
        let text = format!("[{}]", vec![object; 20].join(","));
        assert!(check(text.as_bytes(), &mut Both::default()));
    }
}

#[test]
fn there_is_a_limit_for_the_depth() {
    let read = |text: &str| read(text.as_bytes());
    let lists = |count| "[".repeat(count) + "1" + &"]".repeat(count);
    let objects = |count| "{\"a\":".repeat(count) + "1" + &"}".repeat(count);
    let both = |count| "[{\"a\":".repeat(count) + "[]" + &"}]".repeat(count);
    assert!(read(&lists(1024)).is_ok() && read(&objects(1024)).is_ok());
    assert!(read(&both(511)).is_ok());
    for text in [lists(1025), objects(1025), both(512), lists(100_000), "[".repeat(100_000)] {
        let is_too_deep = |error: &Error| error.kind == boltjson::ErrorKind::TooDeep;
        assert!(matches!(read(&text), Err(Problem::Json(error)) if is_too_deep(&error)));
    }
}

/// Some systems give threads only 128 KB.
#[test]
#[cfg_attr(target_family = "wasm", ignore = "there are no threads")]
fn deep_documents_need_little_of_the_stack() {
    let texts = [
        "[".repeat(1024) + &"]".repeat(1024),
        "{\"a\": ".repeat(1024) + "\"b\"" + &" }".repeat(1024),
        "{\"a\":1,\"b\":[".repeat(512) + &"]}".repeat(512),
        "[".repeat(1024),
        "[".repeat(100_000),
        "{\"a\":".repeat(100_000),
    ];
    for (i, text) in texts.into_iter().enumerate() {
        let thread =
            std::thread::Builder::new().stack_size(setting("BOLTJSON_STACK", 112) as usize * 1024);
        let read = move || {
            let result = read(text.as_bytes());
            let is_fine = result.is_ok();
            // This is what would take most of it.
            std::mem::forget(result);
            is_fine
        };
        assert_eq!(thread.spawn(read).unwrap().join().unwrap(), i < 3);
    }
}
