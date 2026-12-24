//! Long lists of whole numbers, and of `true` and `false`. They have a faster way of their own to be
//! written, and there every value must look like it does alone.
//!
//! `BOLTJSON_ROUNDS=100 cargo test --release` looks a lot longer than usual, and `BOLTJSON_SEED` starts
//! somewhere else.

use boltjson::lab::{Level, to_vec_with, write_with};
use boltjson::{Buffer, ToJson};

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
}

fn setting(name: &str, usual: u64) -> u64 {
    std::env::var(name).ok().and_then(|value| value.parse().ok()).unwrap_or(usual)
}

/// Compares what is written in all ways there are with this text.
fn check<T: ToJson + ?Sized>(value: &T, wanted: &str) {
    let same = |found: &[u8], how: &str| {
        if found != wanted.as_bytes() {
            let same = found.iter().zip(wanted.as_bytes()).take_while(|(a, b)| a == b).count();
            let start = same.saturating_sub(30);
            let part = |text: &[u8]| {
                let end = text.len().min(start + 80);
                String::from_utf8_lossy(text.get(start..end).unwrap_or_default()).into_owned()
            };
            panic!("{how}, at {start}\nwanted {}\ngot    {}", part(wanted.as_bytes()), part(found));
        }
    };
    same(&to_vec_with(Level::baseline(), value), "all processors");
    same(&to_vec_with(Level::new(), value), "this processor");
    let mut buffer = Buffer::new();
    for _ in 0..2 {
        same(write_with(Level::new(), value, &mut buffer), "buffer");
    }
}

trait Value: ToJson + Copy {
    /// This number, if there is one of it.
    fn of(number: i128) -> Option<Self>;
    fn random(dice: &mut Dice) -> Self;
    fn text(self) -> String;
}

macro_rules! whole {
    ($($type:ident)+) => { $(
        impl Value for $type {
            fn of(number: i128) -> Option<Self> {
                number.try_into().ok()
            }

            fn random(dice: &mut Dice) -> Self {
                // All lengths are just as likely, and all of them can have a minus sign.
                let size = dice.next() >> dice.below(64);
                let number = if dice.below(2) == 0 { size } else { size.wrapping_neg() };
                match dice.below(4) {
                    0 => (dice.below(2_000) as i128 - 1_000).try_into().unwrap_or(7),
                    _ => number as $type,
                }
            }

            fn text(self) -> String {
                self.to_string()
            }
        }
    )+ };
}

whole!(u8 u16 u32 u64 usize i8 i16 i32 i64 isize);

impl Value for bool {
    fn of(number: i128) -> Option<Self> {
        Some(number & 1 == 1)
    }

    fn random(dice: &mut Dice) -> Self {
        dice.below(2) == 0
    }

    fn text(self) -> String {
        self.to_string()
    }
}

/// Calls a function for each type.
macro_rules! for_all {
    ($check:ident($($argument:expr),*)) => {
        for_all!($check($($argument),*) u8 u16 u32 u64 usize i8 i16 i32 i64 isize bool)
    };
    ($check:ident $arguments:tt $($type:ident)+) => {
        $( for_all!(@ $check $type $arguments); )+
    };
    (@ $check:ident $type:ident ($($argument:expr),*)) => { $check::<$type>($($argument),*) };
}

fn list<T: Value>(values: &[T]) -> String {
    let texts: Vec<_> = values.iter().map(|value| value.text()).collect();
    format!("[{}]", texts.join(","))
}

fn random<T: Value>(dice: &mut Dice, count: usize) -> Vec<T> {
    (0..count).map(|_| T::random(dice)).collect()
}

#[test]
fn all_edges_are_right() {
    fn check_edges<T: Value>() {
        let tens = (0..20).map(|power| 10_i128.pow(power));
        let twos = (0..65).map(|power| 2_i128.pow(power));
        let sizes = tens.chain(twos).chain([999_999, 1_000_000, 2_000, 999_000, 100_100, 1_001]);
        let near = sizes.flat_map(|size| size - 3..size + 4);
        let numbers: Vec<T> = near.flat_map(|n| [n, -n]).filter_map(T::of).collect();
        check(&numbers, &list(&numbers));
        // Each of them alone, and with one before or after it.
        for &number in &numbers {
            check(&[number], &list(&[number]));
            check(&[number, numbers[0]], &list(&[number, numbers[0]]));
            check(&[numbers[1], number], &list(&[numbers[1], number]));
        }
        // Many of the longest ones need the most room.
        for number in
            [i64::MIN.into(), i64::MAX.into(), u64::MAX.into()].into_iter().filter_map(T::of)
        {
            let many = vec![number; 300];
            check(&many, &list(&many));
        }
    }
    for_all!(check_edges());
}

#[test]
fn all_small_numbers_are_right() {
    fn check_small<T: Value>() {
        // This is more than all that types with 16 bits can be.
        let numbers: Vec<T> = (-70_000..70_000).filter_map(T::of).collect();
        check(&numbers, &list(&numbers));
        // Next to the place where another way begins.
        let numbers: Vec<T> =
            (990_000..1_010_000).flat_map(|n| [n, -n]).filter_map(T::of).collect();
        check(&numbers, &list(&numbers));
    }
    for_all!(check_small());
}

#[test]
fn all_lengths_are_right() {
    fn check_lengths<T: Value>(dice: &mut Dice) {
        for count in (0..200).chain([255, 256, 257, 1_000, 5_000]) {
            let values: Vec<T> = random(dice, count);
            let text = list(&values);
            check(&values, &text);
            check(&(1, &values, "a", &values), &format!("[1,{text},\"a\",{text}]"));
            // One value again and again, so that all of them have the same length.
            if let Some(&value) = values.last() {
                let values = vec![value; count];
                check(&values, &list(&values));
            }
        }
    }
    let mut dice = Dice::new(1);
    for _ in 0..setting("BOLTJSON_ROUNDS", 1) {
        for_all!(check_lengths(&mut dice));
    }
}

/// New output is written in pieces of 8192 bytes, so let a list begin at each place of one, and end
/// there as well.
#[test]
fn all_places_are_right() {
    fn check_places<T: Value>(dice: &mut Dice) {
        let values: Vec<T> = random(dice, 100);
        for count in [1, 2, 63, 64, 65, 100] {
            let text = list(&values[..count]);
            for before in (0..70).chain((8192 - text.len() - 80).max(6_000)..8192 + 10) {
                let value = ("x".repeat(before), &values[..count], &values[..count], true);
                check(&value, &format!("[\"{}\",{text},{text},true]", value.0));
            }
        }
    }
    let mut dice = Dice::new(2);
    for_all!(check_places(&mut dice) bool u8 i16 i32 u64 i64);
}

#[test]
fn there_can_be_many_short_lists() {
    fn check_many<T: Value>(dice: &mut Dice) {
        let lists: Vec<Vec<T>> = (0..3_000)
            .map(|_| {
                let count = dice.below(9);
                random(dice, count)
            })
            .collect();
        let texts: Vec<_> = lists.iter().map(|values| list(values)).collect();
        check(&lists, &format!("[{}]", texts.join(",")));
        // Lists of the same length are another type, and there are other ones for those of floats.
        let rows: Vec<[T; 3]> = random(dice, 3_000).as_chunks().0.to_vec();
        let texts: Vec<_> = rows.iter().map(|row| list(row)).collect();
        check(&rows, &format!("[{}]", texts.join(",")));
    }
    let mut dice = Dice::new(3);
    for _ in 0..setting("BOLTJSON_ROUNDS", 1) {
        for_all!(check_many(&mut dice));
    }
}

/// Four of them are written at once.
#[test]
fn all_orders_of_flags_are_right() {
    for count in 0..=9 {
        for bits in 0..1 << count {
            let flags: Vec<_> = (0..count).map(|i| bits >> i & 1 == 1).collect();
            check(&flags, &list(&flags));
        }
    }
}
