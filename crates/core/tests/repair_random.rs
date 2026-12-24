//! The repair with texts that are broken at random. Whatever comes in, it has to end, and what
//! comes out has to be JSON.
//!
//! `BOLTJSON_ROUNDS=100` looks a lot longer than usual, and `BOLTJSON_SEED` starts somewhere else.
//! `BOLTJSON_PATIENCE=50` lets everything take 50 times as long, for computers that are not real.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use boltjson::ErrorKind;

struct Dice(u64);

impl Dice {
    fn new(more: u64) -> Self {
        Dice(setting("BOLTJSON_SEED", 1).wrapping_mul(0x1234_5678_9ABC_DEF1) ^ more)
    }

    fn roll(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut n = self.0;
        n = (n ^ (n >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        n = (n ^ (n >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        n ^ (n >> 31)
    }

    /// Any number that is smaller than this one.
    fn below(&mut self, end: usize) -> usize {
        (self.roll() % end.max(1) as u64) as usize
    }

    fn one_of<T: Copy>(&mut self, all: &[T]) -> T {
        all[self.below(all.len())]
    }
}

fn setting(name: &str, usual: u64) -> u64 {
    std::env::var(name).ok().and_then(|n| n.parse().ok()).unwrap_or(usual)
}

const DOCUMENTS: [&str; 10] = [
    r#"{"name": "f", "arguments": {"city": "Paris", "days": 3, "ok": true, "x": null}}"#,
    "{\n  \"a\": {\n    \"b\": [1, 2.5, -3e2],\n    \"c\": \"one\"\n  },\n  \"d\": [\n    \"x\",\n    \"y, z\"\n  ]\n}",
    "[\n    {\n        \"id\": 1,\n        \"tags\": [\"a\", \"b\"]\n    },\n    {\n        \"id\": 2,\n        \"tags\": []\n    }\n]",
    r#"{"text": "she said \"hi\", then left", "code": "d[\"a\"] = {\"b\": 1}\nprint(d)\n", "n": 1}"#,
    r#"{"args": "{\"a\": [1, 2], \"b\": {\"c\": \"d\"}}", "path": "C:\\new\\test.txt", "id": 5}"#,
    r#"{"table": [[1, 2, 3], [4, 5, 6], [7, 8, 9]], "rows": 3, "名": "żółw 😀"}"#,
    "Sure! Here it is:\n\n```json\n{\n  \"a\": [\n    \"it's\",\n    \"b\"\n  ],\n  \"c\": \"d\"\n}\n```\n\nMore?",
    "{'a': (1, 2), 'b': {'c': None, 'd': True}, 'e': \"it's\", 'f': ['x', 'y']}",
    "{\n  // who\n  name: 'Ann', /* and */ age: 30, # years\n  list: [1, 2, 3,],\n}",
    "{\"a\": 1}\n{\"a\": 2}\n{\"a\": [{\"b\": \"c\"}]}\n",
];

/// What can be put into a text somewhere.
const PARTS: [&str; 74] = [
    "{",
    "}",
    "[",
    "]",
    "(",
    ")",
    "\"",
    "'",
    "`",
    "```",
    "\\",
    ",",
    ":",
    "\n",
    " ",
    "//",
    "/*",
    "*/",
    "#",
    "...",
    "“",
    "”",
    "‘",
    "«",
    "：",
    "，",
    "｛",
    "］",
    "a",
    "\"a\"",
    "'b'",
    "1",
    "-",
    "+",
    ".",
    "0x",
    "e",
    "true",
    "None",
    "\\u",
    "\\ud83d",
    "\\n",
    "\\\"",
    "\\\\",
    "é",
    "名",
    "😀",
    "\0",
    "\u{1}",
    "\u{feff}",
    "\u{a0}",
    "\r\n",
    "\t",
    "json",
    "```json\n",
    "\n```\n",
    "&quot;",
    "</think>",
    ";",
    "=",
    "=>",
    "dict(",
    "set(",
    "b\"",
    "\"\"\"",
    "'''",
    "\"a\": ",
    "a: ",
    "\", \"",
    "}, {",
    "],\n  [",
    "\n    ",
    "\n  \"c\": ",
    "undefined",
];

/// Repairs texts one after the other, and says which one it is if something goes wrong.
struct Checker {
    /// How many there were, and the last one.
    current: Arc<Mutex<(usize, String)>>,
}

impl Checker {
    fn new() -> Self {
        let current = Arc::new(Mutex::new((0, String::new())));
        let watched = Arc::downgrade(&current);
        let watch = move || {
            let mut last = usize::MAX;
            loop {
                std::thread::sleep(Duration::from_secs(10 * setting("BOLTJSON_PATIENCE", 1)));
                let Some(current) = watched.upgrade() else { return };
                let current = current.lock().unwrap();
                if current.0 == last {
                    println!("this takes forever: {:?}", current.1);
                    std::process::exit(1);
                }
                last = current.0;
            }
        };
        // WebAssembly has no threads. There, nobody watches.
        let _ = std::thread::Builder::new().spawn(watch);
        Checker { current }
    }

    fn check(&self, text: &str) {
        {
            let mut current = self.current.lock().unwrap();
            current.0 += 1;
            text.clone_into(&mut current.1);
        }
        let result = std::panic::catch_unwind(|| boltjson::repair(text));
        match result.unwrap_or_else(|_| panic!("it panicked with {text:?}")) {
            Ok(json) => is_right(&json, text),
            Err(error) => {
                let is_fine = matches!(error.kind, ErrorKind::NoJson | ErrorKind::TooDeep);
                assert!(is_fine, "{error}: {text:?}");
            }
        }
    }
}

/// The new text has to be valid, and then nothing more happens with it.
fn is_right(json: &str, text: &str) {
    let again = boltjson::repair(json).unwrap_or_else(|e| panic!("{e}: {json} of {text:?}"));
    assert_eq!(again, json, "of {text:?}");
    if depth(json) < 120 {
        let value: Result<serde_json::Value, _> = serde_json::from_str(json);
        assert!(value.is_ok(), "{}: {json} of {text:?}", value.unwrap_err());
    }
}

/// How many brackets are open at the same time.
fn depth(json: &str) -> usize {
    let (mut most, mut now, mut is_in_string, mut is_escaped) = (0, 0_usize, false, false);
    for byte in json.bytes() {
        match byte {
            _ if is_escaped => is_escaped = false,
            b'\\' => is_escaped = is_in_string,
            b'"' => is_in_string = !is_in_string,
            b'{' | b'[' if !is_in_string => now += 1,
            b'}' | b']' if !is_in_string => now -= 1,
            _ => {}
        }
        most = most.max(now);
    }
    most
}

/// Any place in the text that is not inside of a character.
fn place(text: &str, dice: &mut Dice) -> usize {
    let mut at = dice.below(text.len() + 1);
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn damage(text: &mut String, dice: &mut Dice) {
    let start = place(text, dice);
    let len: usize = text[start..].chars().take(dice.below(12)).map(char::len_utf8).sum();
    let end = start + len;
    match dice.below(6) {
        0 | 1 => text.replace_range(start..end, ""),
        2 | 3 => text.insert_str(start, dice.one_of(&PARTS)),
        4 => {
            let copy = text[start..end].to_owned();
            text.insert_str(end, &copy);
        }
        _ => {
            let copy = text[start..end].to_owned();
            text.replace_range(start..end, "");
            let other = place(text, dice);
            text.insert_str(other, &copy);
        }
    }
}

#[test]
fn damaged_documents() {
    let checker = Checker::new();
    let rounds = setting("BOLTJSON_ROUNDS", 1) * 3_000;
    let mut dice = Dice::new(1);
    for _ in 0..rounds {
        let mut text = dice.one_of(&DOCUMENTS).to_owned();
        for _ in 0..=dice.below(4) {
            damage(&mut text, &mut dice);
        }
        if dice.below(4) == 0 {
            let end = place(&text, &mut dice);
            text.truncate(end);
        }
        checker.check(&text);
    }
}

#[test]
fn any_parts() {
    let checker = Checker::new();
    let rounds = setting("BOLTJSON_ROUNDS", 1) * 6_000;
    let mut dice = Dice::new(2);
    for _ in 0..rounds {
        // Few different ones make it more likely that they mean something together.
        let kinds: Vec<&str> = (0..2 + dice.below(12)).map(|_| dice.one_of(&PARTS)).collect();
        let text: String = (0..1 + dice.below(30)).map(|_| dice.one_of(&kinds)).collect();
        checker.check(&text);
    }
}

/// How long it takes for each byte of a text in which something comes again and again.
fn time_for(start: &str, unit: &str, end: &str, len: usize) -> f64 {
    let text = start.to_owned() + &unit.repeat(len / unit.len() + 1) + end;
    let started = Instant::now();
    _ = std::hint::black_box(boltjson::repair(&text));
    started.elapsed().as_nanos() as f64 / text.len() as f64
}

/// Nobody should be able to keep a computer busy with a text that is made for it.
#[test]
fn long_texts_do_not_take_forever() {
    let units = [
        "([",
        ",[",
        "-[",
        "'[",
        "{[，",
        "[\u{1}",
        "{\\\"",
        "{\"a\": [1}, ",
        "[1, 2}, ",
        "{\"a\": \"b\"c\", ",
        "a, b\", ",
        "a 1 ",
        "a: b, ",
        "\"a\": ```",
        "\"```set(",
        "```json\n{",
        "\n```\n(`\0",
        "```+[[",
        "[{```",
        "\"\"\"｛",
        "'\r\n：[",
        "*/«dict(\r\n//",
        ".}, {None\u{a0}\n//}, {",
        "C:\\",
        "C:\\n",
        "{a\": 1}{",
        " ,//{",
        " \u{a0}#{,",
        " {)='b'，/*",
        "{a: b, c",
        "{a: b,\n\"c\": d}",
    ];
    // Most of them need less than 50, but with a mistake, this one gets larger with the text.
    let (limit, mut slowest) = (800.0 * setting("BOLTJSON_PATIENCE", 1) as f64, 0.0_f64);
    for unit in PARTS.into_iter().chain(units) {
        for start in ["", "[", "{\"a\": \""] {
            let mut time = time_for(start, unit, "", 300_000);
            if time > limit {
                // Maybe the computer was busy with something else.
                time = time_for(start, unit, "", 300_000);
            }
            assert!(time < limit, "{time} ns for each byte of {start:?} {unit:?}");
            slowest = slowest.max(time);
        }
    }
    println!("never more than {slowest:.0} ns for each byte");
}

/// The same signs again and again must not take more and more of the stack. Some systems give
/// threads only 128 KB, and if that is not enough, the whole program ends.
#[test]
#[cfg_attr(target_family = "wasm", ignore = "there are no threads")]
fn long_texts_need_little_of_the_stack() {
    let signs = [
        "{", "}", "[", "]", "(", ")", ",", ":", "\"", "'", "\n", " ", "a", "1", "\"a\"", "\"a\": ",
        "a: ", "//", "```", "...", "\\\"",
    ];
    let repair_all = move || {
        for first in signs {
            for second in signs {
                for start in ["", "[", "{\"a\": \"b", "{\"a\": \"b\"", "{\"a\": b"] {
                    let text = start.to_owned() + &(first.to_owned() + second).repeat(5_000);
                    _ = boltjson::repair(&text);
                }
            }
        }
    };
    let size = setting("BOLTJSON_STACK", 112) as usize * 1024;
    std::thread::Builder::new().stack_size(size).spawn(repair_all).unwrap().join().unwrap();
}

/// Shows if the time for each byte stays the same for longer texts. `BOLTJSON_UNITS` is a list
/// in JSON of what the texts are made of: something for the start, and what comes after it again
/// and again.
#[test]
#[ignore = "somebody has to look at it"]
fn times_of_some_texts() {
    let units = std::env::var("BOLTJSON_UNITS").unwrap_or(r#"[["", "(["]]"#.to_owned());
    let units: Vec<(String, String)> = serde_json::from_str(&units).unwrap();
    for (start, unit) in units {
        let lens = [1_000, 4_000, 16_000, 64_000, 256_000, 1_000_000];
        let times = lens.map(|len| format!("{:8.1}", time_for(&start, &unit, "", len)));
        println!("{} ns for each byte of {start:?} {unit:?}", times.join(" "));
    }
}

/// Shows the texts that take the longest time for each byte. Run it like this:
///
/// `cargo test --release -p boltjson --test repair_random -- --ignored --nocapture slowest`
#[test]
#[ignore = "this takes a minute, and somebody has to look at it"]
fn slowest_texts() {
    let len = setting("BOLTJSON_LENGTH", 100_000) as usize;
    let mut dice = Dice::new(3);
    let mut units: Vec<String> = PARTS.iter().map(|&part| part.to_owned()).collect();
    for first in PARTS {
        units.extend(PARTS.iter().map(|second| first.to_owned() + second));
    }
    for _ in 0..setting("BOLTJSON_ROUNDS", 1) * 5_000 {
        units.push((0..3 + dice.below(6)).map(|_| dice.one_of(&PARTS)).collect());
    }
    let threads = 6;
    let measure = |units: &[String]| {
        let mut times = Vec::new();
        for unit in units {
            for (start, end) in [("", ""), ("{\"a\": \"", ""), ("[", "]"), ("{\"a\": ", "}")] {
                times.push((time_for(start, unit, end, len), start.to_owned() + "\0" + unit));
            }
        }
        times
    };
    let mut times: Vec<(f64, String)> = std::thread::scope(|scope| {
        let parts = units.chunks(units.len().div_ceil(threads));
        let running: Vec<_> = parts.map(|part| scope.spawn(move || measure(part))).collect();
        running.into_iter().flat_map(|thread| thread.join().unwrap()).collect()
    });
    times.sort_by(|a, b| b.0.total_cmp(&a.0));
    println!("ns for each byte, and for each one of a text that is ten times as long");
    for (time, unit) in times.iter().take(100) {
        let (start, unit) = unit.split_once('\0').unwrap();
        let end = if start == "[" { "]" } else { "" };
        println!("{time:8.1} {:8.1} {start:?} {unit:?}", time_for(start, unit, end, 10 * len));
    }
    println!("{:8.1} in the middle", times[times.len() / 2].0);
}

#[test]
fn all_beginnings() {
    let checker = Checker::new();
    for document in DOCUMENTS {
        for (end, _) in document.char_indices() {
            checker.check(&document[..end]);
            checker.check(&document[end..]);
        }
    }
}

#[test]
fn many_brackets() {
    let checker = Checker::new();
    for count in [100, 1022, 1023, 1024, 1025, 1026, 5000] {
        for (open, close) in
            [("[", "]"), ("{\"a\":", "}"), ("(", ")"), ("[(", ")]"), ("[{\"a\":[", "")]
        {
            checker.check(&open.repeat(count));
            checker.check(&(open.repeat(count) + "1" + &close.repeat(count)));
            checker.check(
                &("x\n".to_owned() + &open.repeat(count) + "\"1" + &close.repeat(count) + "\n[1]"),
            );
        }
    }
}
