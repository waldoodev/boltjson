//! Long lists of numbers, which have a faster way of their own.
//!
//! The result must be the same as with the standard library. And whatever is not as
//! usual must end like it does in the slower way, errors included. Processors without
//! AVX2 only have the slower one, so the two can be compared.
//!
//! `BOLTJSON_ROUNDS=100 cargo test --release` looks a lot longer than usual, and
//! `BOLTJSON_SEED` starts somewhere else.

use std::fmt::{Debug, Display, LowerExp};
use std::str::FromStr;

use boltjson::lab::{Level, read_with};
use boltjson::{Error, ErrorKind, FromJson};

/// Random numbers, the same ones each time.
struct Dice(u64);

impl Dice {
    fn new(seed: u64) -> Dice {
        Dice(setting("BOLTJSON_SEED", 1) * 1_000_003 + seed)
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
    /// True once in `n` times.
    fn once_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }
    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len())]
    }
    /// So many digits, whatever they are.
    fn digits(&mut self, count: usize) -> String {
        (0..count).map(|_| char::from(b'0' + self.below(10) as u8)).collect()
    }
}

fn setting(name: &str, usual: u64) -> u64 {
    std::env::var(name).ok().and_then(|value| value.parse().ok()).unwrap_or(usual)
}

/// A decimal number that is almost in the middle between two binary ones, or right
/// there. `bits` is how many bits those have, `places` how many digits there are
/// after the point. Not every try finds one.
fn near_middle(dice: &mut Dice, bits: u32, places: u32) -> Option<String> {
    // The middle is `odd / 2^(places + shift)`, and the number is `whole / 10^places`.
    // The difference between them depends on `whole * 2^shift - odd * 5^places`.
    let five = 5u128.pow(places);
    let shift = dice.below(bits as usize + 2) as u32;
    let mask = (1u128 << shift) - 1;
    let mut odd = 1 << bits | dice.next() as u128 & ((1 << bits) - 1) | 1;
    let mut difference = 0;
    if shift > 0 {
        difference = (2 * dice.below(8) + 1) as i128 * if dice.once_in(2) { 1 } else { -1 };
        let inverse =
            (0..7).fold(1u128, |n, _| n.wrapping_mul(2u128.wrapping_sub(five.wrapping_mul(n))));
        odd = odd & !mask | (-difference as u128).wrapping_mul(inverse) & mask;
    }
    let whole = (odd * five).wrapping_add_signed(difference);
    assert_eq!(whole & mask, 0);
    let whole = whole >> shift;
    let digits = format!("{whole:0width$}", width = places as usize + 1);
    if odd >> bits != 1 || digits.len() > 21 {
        return None;
    }
    Some(with_point(&digits, places as usize))
}

fn with_point(digits: &str, places: usize) -> String {
    let (whole, fraction) = digits.split_at(digits.len() - places);
    if places == 0 { whole.to_owned() } else { format!("{whole}.{fraction}") }
}

const KINDS: usize = 13;

/// One number of a certain kind.
fn number(dice: &mut Dice, kind: usize) -> String {
    let bits = dice.next();
    let mut text = match kind {
        0 => (bits >> (12 + dice.below(52))).to_string(),
        1 => (dice.below(1000) as f64 / 1000.0).to_string(),
        2 => format!("{}", (bits >> 11) as f64 / (1u64 << 53) as f64),
        3 => format!("{}", (bits >> 40) as f32 / (1u32 << 24) as f32),
        4 => format!("{:.*}", 13 + dice.below(5), (bits >> 11) as f64 / (1u64 << 46) as f64),
        5 => format!("{:.*}", dice.below(22), bits as f64 / 1e18),
        6 => {
            let count = 1 + dice.below(23);
            let digits = dice.digits(count);
            with_point(&digits, dice.below(count))
        }
        7 => loop {
            let places = dice.below(23) as u32;
            if let Some(text) = near_middle(dice, 53, places) {
                break text;
            }
        },
        8 => loop {
            let places = dice.below(23) as u32;
            if let Some(text) = near_middle(dice, 24, places) {
                break text;
            }
        },
        9 => format!("{:e}", f64::from_bits(bits & !(1 << 62))),
        10 => format!("{}e{}", bits >> 44, dice.below(80) as i64 - 40),
        11 => {
            let count = 1 + dice.below(40);
            let digits = dice.digits(count);
            with_point(&digits, dice.below(count))
        }
        _ => dice
            .pick(&[
                "0",
                "0.0",
                "1",
                "1.0",
                "10",
                "0.5",
                "0.1",
                "0.25",
                "1e0",
                "1E+2",
                "255",
                "256",
                "127",
                "128",
                "65535",
                "65536",
                "4294967295",
                "4294967296",
                "2147483647",
                "2147483648",
                "9223372036854775807",
                "9223372036854775808",
                "18446744073709551615",
                "18446744073709551616",
                "9007199254740993",
                "59029.9999999999999999",
                "59030",
                "5902999999999999999",
                "0.0000000000000000000001",
                "0.00000000000000000000001",
            ])
            .to_owned(),
    };
    // Digits by chance can have zeros at the front.
    while text.starts_with('0') && text[1..].starts_with(|c: char| c.is_ascii_digit()) {
        text.remove(0);
    }
    if dice.once_in(3) {
        text.insert(0, '-');
    }
    text
}

/// White space that is the same everywhere in a list, or almost.
struct Spaces {
    usual: [&'static str; 6],
    odd: usize,
}

impl Spaces {
    fn new(dice: &mut Dice) -> Spaces {
        let all: &[&str] = match dice.below(4) {
            0 | 1 => &[""],
            2 => &["", " "],
            _ => {
                &["", " ", "\n", "\r\n\t", "\n        ", "    ", "\n                              "]
            }
        };
        let usual = std::array::from_fn(|_| dice.pick(all));
        Spaces { usual, odd: dice.pick(&[5, 30, 1000, 1000]) }
    }

    fn add(&self, dice: &mut Dice, text: &mut String, place: usize) {
        let odd = dice.once_in(self.odd);
        let rare = ["", " ", "\n", "  ", "\t \r\n", "                                        "];
        text.push_str(if odd { dice.pick(&rare) } else { self.usual[place] });
    }
}

/// A list of numbers, or of rows with `row` numbers each.
fn list(dice: &mut Dice, numbers: &[String], row: usize) -> String {
    let spaces = Spaces::new(dice);
    let mut text = String::from("[");
    spaces.add(dice, &mut text, 0);
    for (i, number) in numbers.iter().enumerate() {
        if row > 0 && i % row == 0 {
            text.push('[');
            spaces.add(dice, &mut text, 1);
        }
        text.push_str(number);
        if row > 0 && (i % row == row - 1 || i == numbers.len() - 1) {
            spaces.add(dice, &mut text, 2);
            text.push(']');
        }
        if i < numbers.len() - 1 {
            let ends_row = (row > 0 && i % row == row - 1) as usize;
            spaces.add(dice, &mut text, 2 + ends_row);
            text.push(',');
            spaces.add(dice, &mut text, 4 + ends_row);
        }
    }
    spaces.add(dice, &mut text, 0);
    text.push(']');
    // With enough text after them, the last numbers can be read in the fast way.
    text.push_str(&" ".repeat(dice.pick(&[0, 1, 200])));
    text
}

/// Makes a mistake.
fn damage(dice: &mut Dice, text: &mut Vec<u8>) {
    if text.is_empty() {
        return;
    }
    let (at, other) = (dice.below(text.len()), dice.below(text.len()));
    let byte = match dice.below(8) {
        0 => dice.next() as u8,
        _ => b"0123456789.,,-+eE[]{}\"\n x"[dice.below(25)],
    };
    match dice.below(8) {
        0 => text.truncate(at),
        1 | 2 => text.insert(at, byte),
        3 => drop(text.remove(at)),
        4 => text.swap(at, other),
        _ => text[at] = byte,
    }
}

/// Values with nothing but numbers in them.
trait Numbers {
    fn add_to(&self, all: &mut Vec<u64>);
}

macro_rules! numbers {
    ($($type:ty: $bits:expr,)+) => { $(
        impl Numbers for $type {
            fn add_to(&self, all: &mut Vec<u64>) {
                all.push($bits(*self) as u64);
            }
        }
    )+ };
}

numbers! {
    f64: f64::to_bits,
    f32: f32::to_bits,
    u64: u64::from,
    i64: i64::from,
    u32: u64::from,
    i32: i64::from,
    u8: u64::from,
    i8: i64::from,
}

impl<T: Numbers, const N: usize> Numbers for [T; N] {
    fn add_to(&self, all: &mut Vec<u64>) {
        self.iter().for_each(|item| item.add_to(all));
    }
}

impl<T: Numbers> Numbers for Vec<T> {
    fn add_to(&self, all: &mut Vec<u64>) {
        all.push(self.len() as u64);
        self.iter().for_each(|item| item.add_to(all));
    }
}

/// Reads a list in all ways there are, and returns the bits of all numbers.
fn read<'a, T: FromJson<'a> + Numbers>(text: &'a [u8]) -> Result<Vec<u64>, Error> {
    let mut results = Vec::new();
    for level in [Level::baseline(), Level::new()] {
        let mut memo = T::Memo::default();
        for _ in 0..2 {
            results.push(read_with::<T>(level, text, &mut memo).map(|value| {
                let mut all = Vec::new();
                value.add_to(&mut all);
                all
            }));
        }
    }
    let first = results.swap_remove(0);
    for result in results {
        assert!(
            result == first,
            "\n{}\n{first:?}\n{result:?}\n{}",
            String::from_utf8_lossy(text),
            std::any::type_name::<T>()
        );
    }
    first
}

/// What the standard library makes of these numbers.
fn wanted<T: FromStr + Numbers>(
    numbers: &[String],
    is_fine: impl Fn(&T) -> bool,
) -> Option<Vec<u64>> {
    let mut all = vec![numbers.len() as u64];
    for number in numbers {
        number.parse::<T>().ok().filter(&is_fine)?.add_to(&mut all);
    }
    Some(all)
}

#[test]
fn both_ways_are_the_same() {
    let mut dice = Dice::new(1);
    for _ in 0..20_000 * setting("BOLTJSON_ROUNDS", 1) {
        let kinds = [dice.below(KINDS), dice.below(KINDS), dice.below(9)];
        let most = dice.pick(&[10, 50, 50, 100]);
        let count = 1 + dice.below(most);
        let odd = dice.pick(&[10, 50, 1000]);
        let numbers: Vec<_> = (0..count)
            .map(|_| {
                let kind = if dice.once_in(odd) { kinds[0] } else { kinds[1 + dice.below(2)] };
                number(&mut dice, kind)
            })
            .collect();
        let row = dice.below(7);
        let mut text = list(&mut dice, &numbers, row).into_bytes();
        let is_whole = dice.below(5) > 1;
        if !is_whole {
            for _ in 0..dice.below(3) {
                damage(&mut dice, &mut text);
            }
        }
        let doubles = read::<Vec<f64>>(&text);
        let floats = read::<Vec<f32>>(&text);
        let whole = read::<Vec<i64>>(&text);
        let positive = read::<Vec<u64>>(&text);
        if is_whole && row == 0 {
            assert_eq!(doubles.ok(), wanted(&numbers, |n: &f64| n.is_finite()));
            assert_eq!(floats.ok(), wanted(&numbers, |n: &f32| n.is_finite()));
            let is_zero = |text: &String| text == "-0";
            if !numbers.iter().any(is_zero) {
                assert_eq!(whole.ok(), wanted(&numbers, |_: &i64| true));
                assert_eq!(positive.ok(), wanted(&numbers, |_: &u64| true));
            }
        }
        let _ = read::<Vec<i32>>(&text);
        let _ = read::<Vec<u32>>(&text);
        let _ = read::<Vec<i8>>(&text);
        let _ = read::<Vec<u8>>(&text);
        let _ = read::<Vec<Vec<f64>>>(&text);
        let _ = read::<Vec<Vec<i64>>>(&text);
        let _ = read::<Vec<[f64; 0]>>(&text);
        let _ = read::<Vec<[f64; 1]>>(&text);
        let pairs = read::<Vec<[f64; 2]>>(&text);
        let _ = read::<Vec<[f32; 2]>>(&text);
        let _ = read::<Vec<[i32; 2]>>(&text);
        let _ = read::<Vec<[f64; 3]>>(&text);
        let _ = read::<Vec<[u8; 3]>>(&text);
        let _ = read::<Vec<[f32; 4]>>(&text);
        let _ = read::<Vec<[u64; 4]>>(&text);
        let _ = read::<Vec<[f64; 5]>>(&text);
        if is_whole && row == 2 && count.is_multiple_of(2) {
            let mut all = wanted(&numbers, |n: &f64| n.is_finite());
            if let Some(all) = &mut all {
                all[0] /= 2;
            }
            assert_eq!(pairs.ok(), all);
        }
    }
}

/// Reads long lists of numbers and compares each one with the standard library.
fn check<T>(numbers: &[String])
where
    T: Numbers + FromStr<Err: Debug> + Display + LowerExp + for<'a> FromJson<'a>,
{
    let text = format!("[{}]{}", numbers.join(","), " ".repeat(200));
    let got = read::<Vec<T>>(text.as_bytes()).unwrap();
    for (number, got) in numbers.iter().zip(&got[1..]) {
        let mut want = Vec::new();
        number.parse::<T>().unwrap().add_to(&mut want);
        assert_eq!(*got, want[0], "{number}");
    }
    assert_eq!(got.len(), numbers.len() + 1);
}

#[test]
fn results_are_the_nearest_ones() {
    let mut dice = Dice::new(2);
    for _ in 0..300 * setting("BOLTJSON_ROUNDS", 1) {
        for kind in 0..9 {
            // If one number is not certain, all those next to it take the slower way.
            // So mix a few difficult ones with many others.
            let difficult = dice.pick(&[1, 10, 1000]);
            let numbers: Vec<_> = (0..200)
                .map(|_| {
                    let kind = if dice.once_in(difficult) { kind } else { 2 };
                    number(&mut dice, kind)
                })
                .collect();
            check::<f64>(&numbers);
            check::<f32>(&numbers);
        }
    }
}

/// The numbers next to a mistake do not change what is said about it.
#[test]
fn mistakes_are_found_where_they_are() {
    let numbers: Vec<_> = (0..100).map(|i| format!("{}.{}", i * 7, i * 31)).collect();
    for i in 0..100 {
        for (wrong, kind, shift) in [
            ("\"1.5\"", ErrorKind::WrongType, 0),
            ("null", ErrorKind::WrongType, 0),
            ("[1.5]", ErrorKind::WrongType, 0),
            ("1e400", ErrorKind::OutOfRange, 0),
            ("01.5", ErrorKind::WrongNumber, 0),
            ("1.5 1.5", ErrorKind::NoComma, 4),
            ("1.5,", ErrorKind::NoValue, 4),
            ("-", ErrorKind::WrongNumber, 1),
            ("1.", ErrorKind::WrongNumber, 2),
            ("1.5.5", ErrorKind::NoComma, 3),
            ("é", ErrorKind::NoValue, 0),
        ] {
            let mut numbers = numbers.clone();
            numbers[i] = wrong.to_owned();
            let text = format!("[{}]", numbers.join(","));
            let position = 1 + numbers[..i].iter().map(|n| n.len() + 1).sum::<usize>() + shift;
            let error = read::<Vec<f64>>(text.as_bytes()).unwrap_err();
            assert_eq!(error, Error { kind, position }, "{wrong} {i}");
        }
    }
}
