//! Random values, written by us and by serde_json. Both have to write the same
//! bytes, on every kind of processor, into new memory and into old one.
//!
//! `BOLTJSON_ROUNDS=100 cargo test --release` looks a lot longer than usual, and
//! `BOLTJSON_SEED` starts somewhere else.

use boltjson::__private::{Gap, Out, Simd};
use boltjson::lab::{Level, to_vec_with, write_with};
use boltjson::{Buffer, ToJson};
use serde::Serialize;

#[derive(Serialize, ToJson)]
struct Small {
    id: u64,
    name: String,
    ok: bool,
}

#[derive(Serialize, ToJson)]
struct Large {
    text: String,
    small: Small,
    list: Vec<Small>,
    a_name_that_is_longer_than_thirty_two_bytes: u64,
    words: Vec<String>,
    lists: Vec<Vec<u64>>,
    yes: Vec<bool>,
    größe: u64,
}

/// Random numbers, the same ones each time.
struct Dice(u64);

impl Dice {
    fn new(more: u64) -> Dice {
        Dice(from_environment("BOLTJSON_SEED", 1).wrapping_mul(0x1234_5678_9ABC_DEF1) ^ more)
    }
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
    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len())]
    }

    fn number(&mut self) -> u64 {
        // As many small ones as large ones.
        self.next() >> self.below(64)
    }

    fn string(&mut self) -> String {
        let len = match self.below(4) {
            0 => self.below(40),
            1 => (self.pick(&[4, 8, 16, 32, 64, 96, 128, 192, 256]) + self.below(5))
                .saturating_sub(2),
            2 => self.below(300),
            _ => self.pick(&[0, 1, 2, 3, 11, 500, 2000]),
        };
        let one_in = self.pick(&[1, 2, 10, 40, 100_000]);
        let special: &[char] = self.pick(&[
            &['\n', '"', '\\'][..],
            &['\n'],
            &['\u{0}', '\u{8}', '\t', '\n', '\u{b}', '\u{c}', '\r', '\u{1f}', '"', '\\'],
        ]);
        let usual: &[char] = self.pick(&[
            &['a', ' ', '!', '#', '[', ']', '/', '\'', '\u{7f}', '0'][..],
            &['é', '日', '😀', 'x', '\u{80}', '\u{7ff}', '\u{ffff}', '\u{10ffff}'],
        ]);
        let mut text = String::new();
        while text.len() < len {
            let from = if self.below(one_in) == 0 { special } else { usual };
            text.push(self.pick(from));
        }
        text
    }

    fn list<T>(&mut self, mut item: impl FnMut(&mut Dice) -> T) -> Vec<T> {
        let len = self.pick(&[0, 0, 1, 1, 2, 3, 5, 20]);
        (0..len).map(|_| item(self)).collect()
    }

    fn small(&mut self) -> Small {
        Small { id: self.number(), name: self.string(), ok: self.below(2) == 0 }
    }

    fn large(&mut self) -> Large {
        Large {
            text: self.string(),
            small: self.small(),
            list: self.list(Dice::small),
            a_name_that_is_longer_than_thirty_two_bytes: self.number(),
            words: self.list(Dice::string),
            lists: self.list(|dice| dice.list(Dice::number)),
            yes: self.list(|dice| dice.below(2) == 0),
            größe: self.number(),
        }
    }
}

fn from_environment(name: &str, otherwise: u64) -> u64 {
    std::env::var(name).map_or(otherwise, |text| text.parse().expect("this is a number"))
}

/// Both ways to write on both kinds of processors.
struct Ours {
    buffers: [Buffer; 2],
}

impl Ours {
    fn new() -> Self {
        Ours { buffers: [Buffer::new(), Buffer::new()] }
    }

    #[track_caller]
    fn check<T: ToJson + Serialize + ?Sized>(&mut self, value: &T) {
        let want = serde_json::to_vec(value).unwrap();
        for (level, buffer) in [Level::new(), Level::baseline()].into_iter().zip(&mut self.buffers)
        {
            same(&to_vec_with(level, value), &want, level, "new memory");
            same(write_with(level, value, buffer), &want, level, "a buffer");
        }
    }
}

#[track_caller]
fn same(ours: &[u8], want: &[u8], level: Level, place: &str) {
    if ours != want {
        let at = ours.iter().zip(want).take_while(|(a, b)| a == b).count();
        let around = |text: &[u8]| {
            let part = &text[at.saturating_sub(60).min(text.len())..(at + 60).min(text.len())];
            String::from_utf8_lossy(part).into_owned()
        };
        panic!(
            "different from byte {at} on, with {level:?} in {place}\nours: {:?}\nwant: {:?}",
            around(ours),
            around(want)
        );
    }
}

#[test]
fn random_values_are_written_like_serde_does() {
    let mut dice = Dice::new(0);
    let mut ours = Ours::new();
    for round in 0..from_environment("BOLTJSON_ROUNDS", 1) * 300 {
        if round % 10 == 0 {
            ours = Ours::new();
        }
        ours.check(&dice.large());
        ours.check(&dice.list(Dice::large));
        ours.check(&dice.list(Dice::number));
        ours.check(&dice.string());
    }
}

/// One character that is or is not special, at every place in texts of all lengths.
#[test]
fn escapes_are_right_at_every_place() {
    let mut ours = Ours::new();
    let mut text = String::new();
    for len in 0..=200 {
        for at in 0..len {
            for c in ['\n', '\u{1}', '"', '\\', '!', ' ', '\u{7f}'] {
                text.clear();
                text.extend(
                    (0..len).map(|i| if i == at { c } else { (b'a' + i as u8 % 26) as char }),
                );
                // Something before it as well, so that it can lie anywhere.
                ours.check(&*text);
            }
        }
    }
}

/// Every one of the first characters, next to each other and alone.
#[test]
fn all_characters_are_written_right() {
    let mut ours = Ours::new();
    let all: String = (0..0x250).filter_map(char::from_u32).collect();
    for start in (0..all.len()).filter(|&i| all.is_char_boundary(i)) {
        for end in (start..(start + 90).min(all.len())).filter(|&i| all.is_char_boundary(i)) {
            ours.check(&all[start..end]);
        }
    }
}

#[test]
fn long_outputs_are_whole() {
    let mut ours = Ours::new();
    let mut dice = Dice::new(7);
    for len in [8_000, 8_192, 8_193, 16_000, 16_384, 70_000, 1_000_000] {
        // One long string, and then many short ones.
        for one_in in [1, 3, 100, 1_000_000] {
            let mut text = String::new();
            while text.len() < len {
                text.push(if dice.below(one_in) == 0 { '\n' } else { 'x' });
            }
            ours.check(&text);
        }
        let list: Vec<u64> = (0..len / 20).map(|_| dice.number()).collect();
        ours.check(&list);
        let list: Vec<String> = (0..len / 40).map(|i| "y".repeat(i % 70)).collect();
        ours.check(&list);
    }
}

/// What was written before must not show up in what comes next.
#[test]
fn a_small_output_after_a_large_one() {
    let large = vec!["z".repeat(100); 2_000];
    let ours = boltjson::to_vec(&large);
    assert_eq!(ours, serde_json::to_vec(&large).unwrap());
    assert_eq!(boltjson::to_vec("a"), br#""a""#);
    let middle = vec!["z".repeat(100); 100];
    let ours = boltjson::to_vec(&middle);
    assert_eq!(ours, serde_json::to_vec(&middle).unwrap());
    // The memory that the large one needed is not kept.
    assert!(ours.capacity() <= 2 * ours.len());
}

/// All room that there is can be used.
#[test]
fn full_windows() {
    struct Blanks(usize);
    impl ToJson for Blanks {
        fn write_json<S: Simd, O: Out>(
            &self,
            _: S,
            before: &Gap,
            out: &mut O,
            at: usize,
        ) -> Result<usize, O::Full> {
            let mut at = before.put_any(out, at)?;
            let mut left = self.0;
            while left > 0 {
                let room = out.window(&mut at)?;
                let part = left.min(room.len());
                room[..part].fill(b' ');
                at += part;
                left -= part;
            }
            Ok(at)
        }
    }
    for first in (0..600).chain(7000..9000) {
        let ours = boltjson::to_vec(&vec![Blanks(first), Blanks(5000), Blanks(12_000), Blanks(1)]);
        let blanks = |count| " ".repeat(count);
        let expected =
            format!("[{},{},{},{}]", blanks(first), blanks(5000), blanks(12_000), blanks(1));
        assert!(ours == expected.as_bytes(), "{first}");
    }
}

/// A type of somebody else can write JSON on its own while it is being written.
#[test]
fn writing_while_writing() {
    struct Nested;
    impl ToJson for Nested {
        fn write_json<S: Simd, O: Out>(
            &self,
            simd: S,
            before: &Gap,
            out: &mut O,
            at: usize,
        ) -> Result<usize, O::Full> {
            let inner = String::from_utf8(boltjson::to_vec(&[1u64, 2][..])).unwrap();
            inner.len().to_string().parse::<u64>().unwrap().write_json(simd, before, out, at)
        }
    }
    let list = [Nested, Nested];
    assert_eq!(boltjson::to_vec(&list[..]), b"[5,5]");
}
