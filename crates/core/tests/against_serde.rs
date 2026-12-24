//! Random documents, whole and broken, read by us and by serde_json.
//!
//! Three things have to hold for each of them:
//! - What Serde accepts, we accept, with the same result.
//! - What was learned from earlier documents makes no difference at all, and
//!   neither does the kind of processor.
//! - Text that is not UTF-8 is always refused, at the right place.
//!
//! `BOLTJSON_ROUNDS=100 cargo test --release` looks a lot longer than usual, and
//! `BOLTJSON_SEED` starts somewhere else.

use std::borrow::Cow;

use boltjson::lab::{Level, read_with};
use boltjson::{Error, ErrorKind, FromJson};
use serde::Deserialize;

#[derive(Debug, PartialEq, Deserialize, FromJson)]
struct Small<'a> {
    id: u64,
    #[serde(borrow)]
    name: Cow<'a, str>,
    ok: bool,
}

#[derive(Debug, PartialEq, Deserialize, FromJson)]
struct Large<'a> {
    a: u64,
    text: String,
    #[serde(borrow)]
    small: Small<'a>,
    #[serde(borrow)]
    list: Vec<Small<'a>>,
    a_name_that_is_longer_than_thirty_two_bytes: u64,
    words: Vec<String>,
    größe: u64,
    z: bool,
}

#[derive(Debug, PartialEq, Deserialize, FromJson)]
struct Root<'a> {
    #[serde(borrow)]
    items: Vec<Large<'a>>,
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

/// How a document is written.
#[derive(Clone, Copy)]
enum Style {
    Compact,
    Spaced,
    Pretty,
    Messy,
}

struct Writer<'d> {
    dice: &'d mut Dice,
    out: String,
    style: Style,
    depth: usize,
}

impl Writer<'_> {
    /// White space between two parts. `line` says if a pretty document would
    /// start a new line here.
    fn gap(&mut self, line: bool, before_value: bool) {
        match self.style {
            Style::Compact => {}
            Style::Spaced => {
                if before_value {
                    self.out.push(' ');
                }
            }
            Style::Pretty => {
                if line {
                    self.out.push('\n');
                    self.out.extend(std::iter::repeat_n("  ", self.depth));
                } else if before_value {
                    self.out.push(' ');
                }
            }
            Style::Messy => {
                for _ in 0..self.dice.below(4) {
                    let space = self.dice.pick(&[" ", "\t", "\n", "\r", "  "]);
                    self.out.push_str(space);
                }
                if self.dice.once_in(40) {
                    self.out.extend(std::iter::repeat_n(' ', self.dice.below(90)));
                }
            }
        }
    }

    fn string(&mut self) {
        const PIECES: [&str; 26] = [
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
            "id",
            r"\\\\",
            "\u{7f}",
            "https://example.com/a?b=c&d=e",
            "'",
        ];
        self.out.push('"');
        if self.dice.once_in(3) {
            // Often strings are close to 16, 32 or 64 bytes long.
            let len = [15, 16, 17, 30, 31, 32, 33, 62, 63, 64, 65, 66, 127, 128, 129]
                [self.dice.below(15)];
            self.out.extend(std::iter::repeat_n('x', len));
            if self.dice.once_in(3) {
                self.out.push_str(r#"\\\""#);
            }
        } else {
            for _ in 0..[0, 1, 2, 3, 8, 30][self.dice.below(6)] {
                let piece = self.dice.pick(&PIECES);
                self.out.push_str(piece);
            }
        }
        self.out.push('"');
    }

    fn number(&mut self) {
        let any = self.dice.next() >> self.dice.below(64);
        let n = [0, 1, 9, 10, 99_999_999, 100_000_000, u64::MAX, any][self.dice.below(8)];
        self.out.push_str(&n.to_string());
    }

    fn bool(&mut self) {
        let word = self.dice.pick(&["true", "false"]);
        self.out.push_str(word);
    }

    /// A value of any kind, for members that nobody asks for.
    fn anything(&mut self, depth: usize) {
        match self.dice.below(if depth > 3 { 6 } else { 9 }) {
            0 => self.string(),
            1 => self.number(),
            2 => self.bool(),
            3 => self.out.push_str("null"),
            4 => {
                let number = self.dice.pick(&[
                    "-1",
                    "0.5",
                    "-12.25",
                    "1e5",
                    "1e+5",
                    "1E-7",
                    "2.5e+30",
                    "-0",
                    "123456789012345678901234",
                    "0.1234567890123456789012345678901234567890",
                    "3E+2",
                ]);
                self.out.push_str(number);
            }
            5 => self.string(),
            6 => {
                let count = [0, 1, 3, 40][self.dice.below(4)];
                self.list(count, |w| w.anything(depth + 1));
            }
            _ => {
                let mut members = Vec::new();
                for i in 0..self.dice.below(6) {
                    let name = ["id", "x", "text", "name", "a", "ok"][i].to_string();
                    members.push((name, Kind::Anything(depth + 1)));
                }
                self.object(&members);
            }
        }
    }

    fn list(&mut self, count: usize, mut item: impl FnMut(&mut Self)) {
        self.out.push('[');
        self.depth += 1;
        for i in 0..count {
            if i > 0 {
                self.gap(false, false);
                self.out.push(',');
            }
            self.gap(true, i > 0);
            item(self);
        }
        self.depth -= 1;
        self.gap(count > 0, false);
        self.out.push(']');
    }

    fn key(&mut self, name: &str) {
        self.out.push('"');
        if self.dice.once_in(60) {
            // Spelled with an escape.
            let first = name.chars().next().map_or(0, |c| c as u32);
            if first < 0x80 && first != 0 {
                self.out.push_str(&format!("\\u{first:04x}{}", &name[1..]));
            } else {
                self.out.push_str(name);
            }
        } else {
            self.out.push_str(name);
        }
        self.out.push('"');
    }

    fn object(&mut self, members: &[(String, Kind)]) {
        self.out.push('{');
        self.depth += 1;
        for (i, (name, kind)) in members.iter().enumerate() {
            if i > 0 {
                self.gap(false, false);
                self.out.push(',');
            }
            self.gap(true, i > 0);
            self.key(name);
            self.gap(false, false);
            self.out.push(':');
            self.gap(false, true);
            self.value(kind);
        }
        self.depth -= 1;
        self.gap(!members.is_empty(), false);
        self.out.push('}');
    }

    fn value(&mut self, kind: &Kind) {
        match kind {
            Kind::Number => self.number(),
            Kind::Text => self.string(),
            Kind::Bool => self.bool(),
            Kind::Small => {
                let members = small(self.dice);
                self.object(&members);
            }
            Kind::Smalls => {
                let members = small(self.dice);
                let count = [0, 1, 2, 5][self.dice.below(4)];
                self.list(count, |w| {
                    let changed = w.dice.once_in(4).then(|| small(w.dice));
                    w.object(changed.as_ref().unwrap_or(&members));
                });
            }
            Kind::Words => {
                let count = [0, 1, 2, 7][self.dice.below(4)];
                self.list(count, Self::string);
            }
            Kind::Anything(depth) => self.anything(*depth),
        }
    }
}

#[derive(Clone)]
enum Kind {
    Number,
    Text,
    Bool,
    Small,
    Smalls,
    Words,
    Anything(usize),
}

/// Mixes members that nobody asks for in between, and sometimes changes the order.
fn mix(dice: &mut Dice, mut members: Vec<(String, Kind)>, most: usize) -> Vec<(String, Kind)> {
    const OTHERS: [&str; 16] = [
        "",
        "i",
        "idd",
        "id_str",
        "na",
        "names",
        "o",
        "t",
        "texts",
        "b",
        "smal",
        "lis",
        "word",
        "a_name_that_is_longer_than_thirty_two_byte",
        "größer",
        "created_at",
    ];
    if dice.once_in(4) {
        let (i, j) = (dice.below(members.len()), dice.below(members.len()));
        members.swap(i, j);
    }
    let mut others = OTHERS.to_vec();
    for _ in 0..dice.below(most + 1) {
        if others.is_empty() {
            break;
        }
        let name = others.swap_remove(dice.below(others.len()));
        members.insert(dice.below(members.len() + 1), (name.to_string(), Kind::Anything(1)));
    }
    members
}

fn small(dice: &mut Dice) -> Vec<(String, Kind)> {
    let members = [("id", Kind::Number), ("name", Kind::Text), ("ok", Kind::Bool)];
    mix(dice, members.map(|(name, kind)| (name.to_string(), kind)).to_vec(), 5)
}

fn large(dice: &mut Dice) -> Vec<(String, Kind)> {
    let members = [
        ("a", Kind::Number),
        ("text", Kind::Text),
        ("small", Kind::Small),
        ("list", Kind::Smalls),
        ("a_name_that_is_longer_than_thirty_two_bytes", Kind::Number),
        ("words", Kind::Words),
        ("größe", Kind::Number),
        ("z", Kind::Bool),
    ];
    mix(dice, members.map(|(name, kind)| (name.to_string(), kind)).to_vec(), 12)
}

/// A document with a few objects that are mostly alike.
fn document(dice: &mut Dice) -> String {
    let style = [Style::Compact, Style::Spaced, Style::Pretty, Style::Messy][dice.below(4)];
    let mut members = large(dice);
    let count = [0, 1, 2, 4, 9][dice.below(5)];
    let mut w = Writer { dice, out: String::new(), style, depth: 0 };
    w.gap(false, false);
    w.out.push_str("{\"items\":");
    w.list(count, |w| {
        if w.dice.once_in(3) {
            members = large(w.dice);
        }
        w.object(&members);
    });
    w.out.push('}');
    w.gap(false, false);
    w.out
}

/// Breaks a document in a few places, or maybe not.
fn damage(dice: &mut Dice, text: &str) -> Vec<u8> {
    let mut bytes = text.as_bytes().to_vec();
    for _ in 0..1 + dice.below(3) {
        let at = dice.below(bytes.len());
        match dice.below(6) {
            0 => {
                bytes.remove(at);
            }
            1 => bytes[at] = dice.next() as u8,
            2 => bytes[at] = b"{}[]\",:\\ 01e+-.n\n\x1f"[dice.below(18)],
            3 => bytes.insert(at, b"{}[]\",:\\ 01e+-.n\n\x1f"[dice.below(18)]),
            4 => {
                // The same part twice.
                let end = (at + dice.below(80)).min(bytes.len());
                let part = bytes[at..end].to_vec();
                bytes.splice(at..at, part);
            }
            _ => {
                let end = (at + dice.below(80)).min(bytes.len());
                bytes.drain(at..end);
            }
        }
        if bytes.is_empty() {
            return bytes;
        }
    }
    bytes
}

/// Reads a document in every way there is, and compares the results.
#[derive(Default)]
struct Judge {
    /// What was learned from all documents so far.
    memo: <Root<'static> as FromJson<'static>>::Memo,
    slow_memo: <Root<'static> as FromJson<'static>>::Memo,
    /// The documents so far.
    past: Vec<Vec<u8>>,
    /// Documents that we accept although Serde does not.
    lax: Vec<String>,
    accepted: usize,
}

impl Judge {
    fn check(&mut self, bytes: &[u8]) {
        self.past.push(bytes.to_vec());
        let Err(trouble) = self.look_at(bytes) else {
            return;
        };
        // Try to get the same trouble with fewer documents and less text.
        fn trouble_with(texts: &[Vec<u8>]) -> Option<String> {
            let mut judge = Judge::default();
            texts.iter().find_map(|text| judge.look_at(text).err())
        }
        fn shrink<T: Clone>(mut all: Vec<T>, still: impl Fn(&[T]) -> bool) -> Vec<T> {
            let mut size = all.len().div_ceil(2);
            while size > 0 {
                let mut at = 0;
                while at + size <= all.len() {
                    let mut less = all.clone();
                    less.drain(at..at + size);
                    if still(&less) {
                        all = less;
                    } else {
                        at += size;
                    }
                }
                size /= 2;
            }
            all
        }
        let mut texts = shrink(std::mem::take(&mut self.past), |t| trouble_with(t).is_some());
        for i in 0..texts.len() {
            texts[i] = shrink(texts[i].clone(), |text| {
                let mut other = texts.clone();
                other[i] = text.to_vec();
                trouble_with(&other).is_some()
            });
        }
        let small = trouble_with(&texts).unwrap_or(trouble);
        let texts: Vec<_> = texts.iter().map(|t| String::from_utf8_lossy(t)).collect();
        panic!("{small}\nwith {texts:#?}");
    }

    fn look_at(&mut self, bytes: &[u8]) -> Result<(), String> {
        // Nothing is known about this kind of document.
        let first: Result<Root, Error> =
            read_with(Level::baseline(), bytes, &mut Default::default());
        let other = read_with(Level::new(), bytes, &mut Default::default());
        if first != other {
            return Err(format!("processors differ: {first:?}\nand {other:?}"));
        }
        for (level, memo) in
            [(Level::new(), &mut self.memo), (Level::baseline(), &mut self.slow_memo)]
        {
            for round in 0..2 {
                let again: Result<Root, Error> = read_with(level, bytes, memo);
                if first != again {
                    return Err(format!(
                        "round {round}, {level:?}: first {first:?}\nthen {again:?}"
                    ));
                }
            }
        }
        match std::str::from_utf8(bytes) {
            Err(error) => {
                let want = Error { kind: ErrorKind::NotUtf8, position: error.valid_up_to() };
                if first != Err(want) {
                    return Err(format!("not UTF-8: {first:?}\nshould be {want:?}"));
                }
            }
            Ok(text) => match (serde_json::from_str::<Root>(text), first) {
                (Ok(want), Ok(got)) => {
                    if want != got {
                        return Err(format!("Serde has {want:?}\nwe have {got:?}"));
                    }
                    self.accepted += 1;
                }
                (Ok(_), Err(error)) => return Err(format!("we refuse this: {error:?}")),
                (Err(_), Ok(_)) => self.lax.push(text.to_string()),
                (Err(_), Err(_)) => {}
            },
        }
        Ok(())
    }
}

fn rounds(usual: usize) -> usize {
    let times = std::env::var("BOLTJSON_ROUNDS").ok().and_then(|n| n.parse().ok()).unwrap_or(1);
    usual * times
}

fn dice(test: u64) -> Dice {
    let seed: u64 = std::env::var("BOLTJSON_SEED").ok().and_then(|n| n.parse().ok()).unwrap_or(0);
    Dice(seed.wrapping_mul(1_000_003).wrapping_add(test))
}

#[test]
fn whole_documents() {
    let (mut dice, mut judge) = (dice(1), Judge::default());
    let count = rounds(1500);
    for _ in 0..count {
        judge.check(document(&mut dice).as_bytes());
    }
    // Serde refuses none of them, or this test would be worth nothing.
    assert_eq!(judge.accepted, count);
}

#[test]
fn broken_documents() {
    let (mut dice, mut judge) = (dice(2), Judge::default());
    for _ in 0..rounds(150) {
        let text = document(&mut dice);
        for _ in 0..20 {
            judge.check(&damage(&mut dice, &text));
        }
    }
    println!("{} still fine, {} only for us", judge.accepted, judge.lax.len());
    if std::env::var("BOLTJSON_SHOW").is_ok() {
        for text in judge.lax.iter().filter(|text| text.len() < 700).take(20) {
            println!("---\n{text}");
        }
    }
}

#[test]
fn documents_that_end_too_early() {
    let (mut dice, mut judge) = (dice(3), Judge::default());
    for _ in 0..rounds(12) {
        let text = document(&mut dice);
        let text = text.trim_end();
        judge.check(text.as_bytes());
        for end in 0..text.len().min(3000) {
            let part = &text.as_bytes()[..end];
            judge.check(part);
        }
    }
    assert!(judge.lax.is_empty(), "accepted: {:?}", judge.lax[0]);
}
