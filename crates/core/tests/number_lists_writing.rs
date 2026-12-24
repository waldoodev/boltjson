//! Long lists of floats, which have a faster way of their own to be written.
//!
//! Every number must look like it does when it is written alone, which is up to the
//! crate zmij. Processors without AVX2 write all of them like that.
//!
//! `BOLTJSON_ROUNDS=100 cargo test --release` looks a lot longer than usual, and
//! `BOLTJSON_SEED` starts somewhere else. There is a test for every `f32` there is as
//! well: `cargo test --release --test number_lists_writing -- --ignored`

use boltjson::lab::{Level, read_with, to_vec_with, write_with};
use boltjson::{Buffer, FromJson, ToJson};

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
}

fn setting(name: &str, usual: u64) -> u64 {
    std::env::var(name).ok().and_then(|value| value.parse().ok()).unwrap_or(usual)
}

trait Float: ToJson + for<'a> FromJson<'a> + Copy + PartialEq + std::fmt::Display {
    /// The text of one number.
    fn text(self) -> String;
    fn random(dice: &mut Dice, kind: usize) -> Self;
}

macro_rules! floats {
    ($($type:ident $bits:ident: $shift:literal $lowest:literal $powers:literal;)+) => { $(
        impl Float for $type {
            fn text(self) -> String {
                match self.is_finite() {
                    true => zmij::Buffer::new().format(self).to_owned(),
                    false => "null".to_owned(),
                }
            }

            fn random(dice: &mut Dice, kind: usize) -> $type {
                let bits = (dice.next() >> $shift) as $bits;
                let one = (1.0 as $type).to_bits();
                // All bits after the exponent.
                let fraction = bits & ((1 << one.trailing_zeros()) - 1);
                let power = (2.0 as $type).powi($lowest + dice.below($powers) as i32);
                let number = match kind {
                    // Any number that is neither very large nor very small.
                    0 | 1 => $type::from_bits(one | fraction) * power,
                    // Between zero and one, all with the same distance.
                    2 => $type::from_bits(one | fraction) - 1.0,
                    // Not many digits.
                    3 => {
                        let digits = (10u64.pow(1 + dice.below(10) as u32)) as usize;
                        let places = (10.0 as $type).powi(dice.below(12) as i32);
                        dice.below(digits) as $type / places
                    }
                    // Next to a power of two, or right there.
                    4 => $type::from_bits(power.to_bits() + dice.below(5) as $bits - 2),
                    // Only few bits after a power of two.
                    5 => (1 + 2 * dice.below(100)) as $type * power / 64.0,
                    // Next to a number with few digits.
                    6 => {
                        let places = (10.0 as $type).powi(dice.below(12) as i32);
                        let number = (1 + dice.below(1000)) as $type / places;
                        $type::from_bits(number.to_bits() + dice.below(7) as $bits - 3)
                    }
                    // Whole ones.
                    7 => (dice.next() >> (1 + dice.below(63))) as $type,
                    // Any that there are.
                    8 => $type::from_bits(bits),
                    _ => dice.pick(&[
                        0.0, 1.0, 0.1, 0.5, 1e-4, 1e-5, 9.99999e-6, 1e-6, 9.99999e-7, 1e-7, 1e7,
                        16777216.0, 16777215.0, 1e12, 1e13, 1e15, 1e16, 1e17, 1e30,
                        562949953421312.0, 562949953421311.9, $type::MAX, $type::MIN_POSITIVE,
                        $type::from_bits(1), $type::INFINITY, $type::NAN,
                    ]),
                };
                if dice.once_in(3) { -number } else { number }
            }
        }
    )+ };
}

floats! {
    f64 u64: 0 -17 71;
    f32 u32: 32 -20 44;
}

const KINDS: usize = 10;

/// Writes a value in all ways there are and returns the text.
fn write<T: ToJson>(value: &T) -> String {
    let text = to_vec_with(Level::baseline(), value);
    let fast = to_vec_with(Level::new(), value);
    if text != fast {
        let (text, fast) = (String::from_utf8_lossy(&text), String::from_utf8_lossy(&fast));
        let same = text.bytes().zip(fast.bytes()).take_while(|(a, b)| a == b).count();
        let start = text[..same].rfind(',').map_or(0, |at| at + 1);
        let part = |text: &str| text[start.min(text.len())..].chars().take(60).collect::<String>();
        panic!("at {start}\nwanted {}\ngot    {}", part(&text), part(&fast));
    }
    let mut buffer = Buffer::new();
    for _ in 0..2 {
        assert!(write_with(Level::new(), value, &mut buffer) == text);
    }
    String::from_utf8(text).unwrap()
}

/// A list of numbers of a few kinds.
fn list<T: Float>(dice: &mut Dice, count: usize) -> Vec<T> {
    let kinds = [dice.below(KINDS), dice.below(8), dice.below(8)];
    let odd = dice.pick(&[2, 10, 100]);
    let mut kind = || if dice.once_in(odd) { kinds[0] } else { kinds[1 + dice.below(2)] };
    let kinds: Vec<_> = (0..count).map(|_| kind()).collect();
    kinds.into_iter().map(|kind| T::random(dice, kind)).collect()
}

fn check_lists<T: Float>(dice: &mut Dice) {
    let count = dice.pick(&[0, 5, 50, 500]) + dice.below(100);
    let numbers: Vec<T> = list(dice, count);
    let texts: Vec<_> = numbers.iter().map(|number| number.text()).collect();
    let text = write(&numbers);
    assert!(text == format!("[{}]", texts.join(",")), "{text}");

    // Rows of all lengths.
    fn check_rows<T: Float, const N: usize>(numbers: &[T], texts: &[String]) {
        let rows: Vec<[T; N]> = numbers.as_chunks().0.to_vec();
        let wanted: Vec<_> =
            texts.as_chunks::<N>().0.iter().map(|row| format!("[{}]", row.join(","))).collect();
        let text = write(&rows);
        assert!(text == format!("[{}]", wanted.join(",")), "{text}");
        // With something before and after it.
        assert!(write(&(1, rows, 2)) == format!("[1,{text},2]"));
    }
    check_rows::<T, 1>(&numbers, &texts);
    check_rows::<T, 2>(&numbers, &texts);
    check_rows::<T, 3>(&numbers, &texts);
    check_rows::<T, 4>(&numbers, &texts);
    check_rows::<T, 5>(&numbers, &texts);
    check_rows::<T, 16>(&numbers, &texts);
}

#[test]
fn lists_are_like_single_numbers() {
    let mut dice = Dice::new(1);
    for _ in 0..1_000 * setting("BOLTJSON_ROUNDS", 1) {
        check_lists::<f64>(&mut dice);
        check_lists::<f32>(&mut dice);
    }
}

/// So many short lists that some of them start just where the writer needs new room.
#[test]
fn there_can_be_many_short_lists() {
    fn check<T: Float>(dice: &mut Dice) {
        let numbers: Vec<T> = list(dice, 5_000);
        let texts: Vec<_> = numbers.iter().map(|number| number.text()).collect();
        let (mut lists, mut rows, mut wanted) = (vec![], vec![], [String::new(), String::new()]);
        let mut at = 0;
        while at < numbers.len() {
            let end = numbers.len().min(at + dice.below(12));
            lists.push(numbers[at..end].to_vec());
            rows.push(numbers[at..end].as_chunks::<2>().0.to_vec());
            wanted[0] += &format!(",[{}]", texts[at..end].join(","));
            let row = |row: &[String; 2]| format!("[{},{}]", row[0], row[1]);
            let parts: Vec<_> = texts[at..end].as_chunks().0.iter().map(row).collect();
            wanted[1] += &format!(",[{}]", parts.join(","));
            at = end;
        }
        assert!(write(&lists) == format!("[{}]", &wanted[0][1..]));
        assert!(write(&rows) == format!("[{}]", &wanted[1][1..]));
    }
    let mut dice = Dice::new(2);
    for _ in 0..20 * setting("BOLTJSON_ROUNDS", 1) {
        check::<f64>(&mut dice);
        check::<f32>(&mut dice);
    }
}

#[test]
fn lists_can_be_empty() {
    assert_eq!(write(&Vec::<f64>::new()), "[]");
    assert_eq!(write(&[0.5f32; 0]), "[]");
    assert_eq!(write(&vec![[0.5f64; 0]; 3]), "[[],[],[]]");
    assert_eq!(write(&Vec::<[f64; 2]>::new()), "[]");
    assert_eq!(write(&vec![vec![1.0f64], vec![], vec![2.5, -3.0]]), "[[1.0],[],[2.5,-3.0]]");
}

/// Compares each number of a long list with what it looks like alone.
fn check_all<T: Float>(numbers: &[T]) {
    let text = to_vec_with(Level::new(), numbers);
    let text = std::str::from_utf8(&text).unwrap();
    let mut texts = text[1..text.len() - 1].split(',');
    for number in numbers {
        assert_eq!(texts.next().unwrap(), number.text());
    }
    assert!(texts.next().is_none());
}

/// All powers of two, and what is next to them. Their distance to the next smaller
/// number is only half as large as the one to the next larger one.
#[test]
fn powers_of_two_are_right() {
    let near = |bits: u64| (bits - 3..bits + 4).map(f64::from_bits);
    let doubles: Vec<_> = (-70..70).flat_map(|power| near(2f64.powi(power).to_bits())).collect();
    check_all(&doubles);
    let near = |bits: u32| (bits - 3..bits + 4).map(f32::from_bits);
    let floats: Vec<_> = (-70..70).flat_map(|power| near(2f32.powi(power).to_bits())).collect();
    check_all(&floats);
}

/// Every `f32` there is.
#[test]
#[ignore = "takes a while"]
fn all_floats_are_right() {
    const PART: u64 = 1 << 16;
    let next = std::sync::atomic::AtomicU64::new(0);
    let threads = std::thread::available_parallelism().map_or(4, |count| count.get());
    std::thread::scope(|scope| {
        for _ in 0..threads.div_ceil(2) {
            scope.spawn(|| {
                loop {
                    let start = next.fetch_add(PART, std::sync::atomic::Ordering::Relaxed);
                    if start > u32::MAX as u64 {
                        break;
                    }
                    let numbers: Vec<_> =
                        (start..start + PART).map(|bits| f32::from_bits(bits as u32)).collect();
                    check_part(&numbers);
                }
            });
        }
    });
}

fn check_part(numbers: &[f32]) {
    let text = to_vec_with(Level::new(), numbers);
    if text != to_vec_with(Level::baseline(), numbers) {
        check_all(numbers);
        panic!("the list is different, but the numbers in it are not");
    }
    if numbers.iter().all(|number| number.is_finite()) {
        let again: Vec<f32> = read_with(Level::new(), &text, &mut Default::default()).unwrap();
        assert!(again.iter().map(|n| n.to_bits()).eq(numbers.iter().map(|n| n.to_bits())));
    }
}
