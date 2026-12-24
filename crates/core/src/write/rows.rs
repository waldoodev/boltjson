//! Writing lists of floats: coordinates, measurements, and the vectors that language
//! models turn texts into.
//!
//! A float stands for all numbers that are closer to it than to any other float. The one
//! with the fewest digits gets written, and out of several with so few, the closest one.
//! To find it, the float is multiplied by a power of ten, one for which whole numbers are
//! a little further apart than floats are. So there is at most one whole number that is
//! close enough. If there is one, these are the digits, except for the zeros at the end.
//! If there is none, it takes exactly one more digit.
//!
//! None of this ever has to guess, because all steps either are exact or round only once.
//! That is only possible because very large and very small numbers are left to another
//! way. Most of them have an exponent anyway.
//!
//! Each step has to wait for the one before, so it is done for many numbers before the
//! next one starts. Then there is always something to do.

use crate::simd::Simd;
use crate::write::Out;

/// How many numbers are written at once.
#[cfg(target_arch = "x86_64")]
const CHUNK: usize = 64;

/// No number takes more bytes than this, with all that comes before and after it.
#[cfg(target_arch = "x86_64")]
const MOST: usize = 28;

/// How much of the room after the last number can be written to.
#[cfg(target_arch = "x86_64")]
const SPARE: usize = 384;

/// Floats that are written this way. As these functions are not generic, there is no code
/// for them in the programs that use this library.
pub(crate) trait Many: Sized {
    /// Writes up to `CHUNK` numbers, each of them with a comma before it. If there are rows,
    /// there is a bracket instead for the first one of each, and `],` after the last one.
    #[cfg(target_arch = "x86_64")]
    fn write(
        simd: Avx2,
        numbers: &[Self],
        cuts: &[u8],
        work: &mut [Eight; CHUNK / 8],
        row: &mut Row,
        room: &mut [u8],
    ) -> usize;
}

/// Where the numbers are in their row.
#[cfg(target_arch = "x86_64")]
pub(crate) struct Row {
    /// How many numbers each one has, or 0 if there are no rows.
    len: usize,
    /// How many of them are left in this one. If there are no rows, it never ends.
    left: usize,
}

/// Memory for numbers on their way to be text. It is only there if it is needed.
#[derive(Default)]
pub struct Work {
    #[cfg(target_arch = "x86_64")]
    eights: Option<Box<[Eight; CHUNK / 8]>>,
}

impl Work {
    pub(crate) const NONE: Work = Work {
        #[cfg(target_arch = "x86_64")]
        eights: None,
    };
}

/// Writes a list of numbers that has some, or of rows with `row` numbers each if that is
/// not 0. The brackets of the list itself are not a part of that, but the one at its start,
/// or a comma to go on with a list, has to be right before `at`. Returns `None` if there is
/// no faster way than one by one.
///
/// If there are `cuts`, they say how many characters at the end of each number to leave away.
/// Other languages have both kinds of numbers in one list, and then the ones without a point
/// need no `.0`.
#[inline(always)]
pub(crate) fn write_many<F: Many, S: Simd, O: Out>(
    simd: S,
    numbers: &[F],
    cuts: &[u8],
    row: usize,
    out: &mut O,
    at: usize,
) -> Option<Result<usize, O::Full>> {
    #[cfg(target_arch = "x86_64")]
    if let Some(simd) = simd.level().as_avx2() {
        return Some(write_chunks(simd, numbers, cuts, row, out, at));
    }
    let _ = (simd, numbers, cuts, row, out, at);
    None
}

#[cfg(target_arch = "x86_64")]
#[inline(never)]
fn write_chunks<F: Many, O: Out>(
    simd: Avx2,
    numbers: &[F],
    cuts: &[u8],
    row: usize,
    out: &mut O,
    mut at: usize,
) -> Result<usize, O::Full> {
    let mut place = Row { len: row, left: if row == 0 { usize::MAX } else { row } };
    // Without rows, the comma before the first number is where the bracket of the list is.
    if row == 0 {
        at -= 1;
    }
    let mut cuts = cuts.chunks(CHUNK);
    for (i, part) in numbers.chunks(CHUNK).enumerate() {
        let cuts = cuts.next().unwrap_or_default();
        let (room, work) = out.window_and_work(&mut at, part.len() * MOST + SPARE)?;
        let eights = work.eights.get_or_insert_with(|| Box::new([Eight::NONE; CHUNK / 8]));
        // The bracket of the list, or a comma if these are not its first numbers.
        let before = room[0];
        at += F::write(simd, part, cuts, eights, &mut place, room);
        if i == 0 && row == 0 {
            room[0] = before;
        }
    }
    // There is no other row after the last one, so there is no comma either.
    Ok(if row == 0 { at } else { at - 1 })
}

/// On other processors, numbers are written one by one for now.
#[cfg(not(target_arch = "x86_64"))]
mod others {
    use crate::write::rows::Many;

    impl Many for f64 {}
    impl Many for f32 {}
}

#[cfg(target_arch = "x86_64")]
use avx2::Eight;
#[cfg(target_arch = "x86_64")]
use fearless_simd::x86::Avx2;

#[cfg(target_arch = "x86_64")]
mod avx2 {
    use core::arch::x86_64::*;

    use fearless_simd::prelude::*;
    use fearless_simd::x86::Avx2;
    use fearless_simd::{f32x4, f32x8, f64x2, f64x4, u8x16, u8x32, u32x8, u64x2, u64x4};

    use crate::write::rows::{CHUNK, Many, Row};
    use crate::write::strings::part;

    /// Eight numbers on their way to be text. Where there are 32 bits for each of them, their
    /// order is the one of `PLACE`.
    #[repr(align(32))]
    #[derive(Clone, Copy)]
    pub(crate) struct Eight {
        /// One bit for each one that is very large or very small.
        unusual: u32,
        /// How large they are, without the sign.
        size: [[f64; 4]; 2],
        size_f32: [[f32; 4]; 2],
        /// Where to find what they are multiplied by.
        scale: [u32; 8],
        /// That is a power of ten.
        power: [[f64; 4]; 2],
        /// How far it is from one of the numbers to the middle between it and the next one,
        /// multiplied by that as well.
        half: [[f64; 4]; 2],
        /// All digits as one or two numbers, and how much is still missing.
        front: [[f64; 4]; 2],
        back: [[f64; 4]; 2],
        rest: [[f64; 4]; 2],
        back_f32: [u32; 8],
        /// The first digit as a character. All others follow one by one.
        first: [[u64; 4]; 2],
        digits: [[u64; 4]; 2],
        /// What the text is put together from: 16 bytes for each number, first those of
        /// numbers 0 and 2, then 1 and 3, 4 and 6, 5 and 7.
        parts: [[u64; 4]; 4],
        /// Where to find what the text looks like.
        shape: [u32; 8],
    }

    impl Eight {
        pub(crate) const NONE: Eight = Eight {
            unusual: 0,
            size: [[0.0; 4]; 2],
            size_f32: [[0.0; 4]; 2],
            scale: [0; 8],
            power: [[0.0; 4]; 2],
            half: [[0.0; 4]; 2],
            front: [[0.0; 4]; 2],
            back: [[0.0; 4]; 2],
            rest: [[0.0; 4]; 2],
            back_f32: [0; 8],
            first: [[0; 4]; 2],
            digits: [[0; 4]; 2],
            parts: [[0; 4]; 4],
            shape: [0; 8],
        };

        /// What the text of number `j` is put together from.
        #[inline(always)]
        fn part(&self, j: usize) -> &[u64; 2] {
            &self.parts[j / 4 * 2 + j % 2].as_chunks().0[j % 4 / 2]
        }
    }

    /// Where each number is in vectors with 32 bits for each of them. Most instructions do
    /// not move anything from one half of a vector to the other. This is what comes out if
    /// they make one vector of two that have 64 bits for each number.
    const PLACE: [usize; 8] = [0, 1, 4, 5, 2, 3, 6, 7];

    #[inline(always)]
    fn load(simd: Avx2, numbers: &[f64; 4]) -> __m256d {
        f64x4::load_array_ref(simd, numbers).into()
    }

    #[inline(always)]
    fn store(simd: Avx2, numbers: __m256d, to: &mut [f64; 4]) {
        f64x4::simd_from(simd, numbers).store_array(to);
    }

    #[inline(always)]
    fn load_u32(simd: Avx2, numbers: &[u32; 8]) -> __m256i {
        u32x8::load_array_ref(simd, numbers).into()
    }

    #[inline(always)]
    fn store_u32(simd: Avx2, numbers: __m256i, to: &mut [u32; 8]) {
        u32x8::simd_from(simd, numbers).store_array(to);
    }

    #[inline(always)]
    fn load_u64(simd: Avx2, numbers: &[u64; 4]) -> __m256i {
        u64x4::load_array_ref(simd, numbers).into()
    }

    #[inline(always)]
    fn store_u64(simd: Avx2, numbers: __m256i, to: &mut [u64; 4]) {
        u64x4::simd_from(simd, numbers).store_array(to);
    }

    macro_rules! many {
        ($($type:ty)+) => { $(
            impl Many for $type {
                fn write(
                    simd: Avx2,
                    numbers: &[$type],
                    cuts: &[u8],
                    work: &mut [Eight; CHUNK / 8],
                    row: &mut Row,
                    room: &mut [u8],
                ) -> usize {
                    simd.vectorize(
                        #[inline(always)]
                        || write(simd, numbers, cuts, work, row, room),
                    )
                }
            }
        )+ };
    }

    many!(f64 f32);

    #[inline(always)]
    fn write<F: Number>(
        simd: Avx2,
        numbers: &[F],
        cuts: &[u8],
        work: &mut [Eight; CHUNK / 8],
        row: &mut Row,
        room: &mut [u8],
    ) -> usize {
        let work = &mut work[..numbers.len().div_ceil(8)];
        let (eights, rest) = numbers.as_chunks();
        let mut unusual = 0;
        for (numbers, eight) in eights.iter().zip(&mut *work) {
            F::look_at(simd, numbers, eight);
            unusual |= eight.unusual;
        }
        if !rest.is_empty() {
            let numbers = std::array::from_fn(|i| rest.get(i).copied().unwrap_or_default());
            let eight = &mut work[eights.len()];
            F::look_at(simd, &numbers, eight);
            unusual |= eight.unusual;
        }
        F::find_digits(simd, work);
        if F::CUTS && !cuts.is_empty() {
            return put_all::<F, ANY, false, true>(simd, numbers, cuts, work, row, room);
        }
        match (unusual, row.len) {
            (0, 0) => put_all::<F, 0, true, false>(simd, numbers, cuts, work, row, room),
            (0, 2) => put_all::<F, 2, true, false>(simd, numbers, cuts, work, row, room),
            (0, _) => put_all::<F, ANY, true, false>(simd, numbers, cuts, work, row, room),
            _ => put_all::<F, ANY, false, false>(simd, numbers, cuts, work, row, room),
        }
    }

    /// Writes the text of all numbers. `ROW` is how many of them there are in a row, or 0 if
    /// there are no rows, or `ANY` if that is not known here. With `USUAL`, there are none
    /// that are very large or very small. The `cuts` are only used with `CUT`.
    #[inline(always)]
    fn put_all<F: Number, const ROW: usize, const USUAL: bool, const CUT: bool>(
        simd: Avx2,
        numbers: &[F],
        cuts: &[u8],
        work: &[Eight],
        row: &mut Row,
        room: &mut [u8],
    ) -> usize {
        let last = room.len().checked_sub(ROOM).expect("there is more room than that");
        let mut at = 0;
        for (i, eight) in work.iter().enumerate() {
            for j in 0..8 {
                assert!(at as usize <= last);
                let room = part(room, at as usize);
                let len = if USUAL || eight.unusual >> PLACE[j] & 1 == 0 {
                    F::put(simd, eight, j, room)
                } else {
                    put_other(numbers[8 * i + j], room)
                };
                let len = if CUT { len - cuts.get(8 * i + j).unwrap_or(&0) } else { len };
                at += u32::from(len);
                let (is_first, is_last) = match ROW {
                    0 => continue,
                    ANY => {
                        let left = row.left;
                        row.left -= 1;
                        (left == row.len, left == 1)
                    }
                    _ => (j % ROW == 0, j % ROW == ROW - 1),
                };
                if is_first {
                    room[0] = b'[';
                }
                if is_last {
                    *part(room, len as usize) = *b"],";
                    at += 2;
                    row.left = row.len;
                }
            }
        }
        // There can be up to seven zeros that do not belong there.
        let zeros = 8 * work.len() - numbers.len();
        at as usize - 4 * zeros - 2 * zeros.checked_div(row.len).unwrap_or(0)
    }

    const ANY: usize = 1;

    /// Much more than one number needs. With so much, there is less to check.
    const ROOM: usize = 320;

    /// Writes a comma and then any number that there is. Returns how long that is.
    #[cold]
    #[inline(never)]
    fn put_other<F: Number>(number: F, room: &mut [u8; ROOM]) -> u8 {
        let mut buffer = zmij::Buffer::new();
        let text = if number.is_finite() { buffer.format_finite(number) } else { "null" };
        room[0] = b',';
        room[1..][..text.len()].copy_from_slice(text.as_bytes());
        text.len() as u8 + 1
    }

    /// The number of places after the point for a float like this: whole numbers are as far
    /// apart as 2^`bits` of them. This is `bits` * log10(2), but as so much of 2^16.
    const LOG: i32 = 1233 << 4;

    const fn places(bits: i32) -> i32 {
        (bits * LOG) >> 16
    }

    const fn power(places: i32) -> f64 {
        let (mut power, mut i) = (1.0, 0);
        while i < places {
            power *= 10.0;
            i += 1;
        }
        power
    }

    /// There are this many different texts, if all digits look the same.
    const SHAPES: usize = 128;

    /// Each of them has a description with so many bytes.
    const SHAPE: usize = 128;

    /// Where the digits of a number go.
    #[derive(Clone, Copy)]
    struct Layout {
        /// Where it starts, after a comma and the sign.
        start: i32,
        /// The place of the first digit. The ones after the point are one place further. It
        /// can be before the start, and then it is a zero that is not needed.
        first: i32,
        point: i32,
    }

    impl Layout {
        /// For numbers with one digit and then `digits` more, of which `places` + 1 are after
        /// the point. The first ones can be zero, but not more than `zeros` of them.
        const fn new(digits: i32, places: i32, zeros: i32, is_negative: bool) -> Layout {
            let start = 1 + is_negative as i32;
            // How many digits the point is away from the first one.
            let before = digits - 1 - places;
            if places < 0 {
                // This stands for zero.
                Layout { start, first: start, point: start + 1 }
            } else if before < 0 {
                Layout { start, first: start - before, point: start + 1 }
            } else {
                // One zero has to stay if there is nothing else before the point.
                let zeros = if zeros < before { zeros } else { before };
                Layout { start, first: start - zeros, point: start + before - zeros + 1 }
            }
        }

        /// What is at this place: a comma, the sign, the point, a digit from `first` on, or
        /// one of the zeros before and after all digits.
        const fn at(self, place: i32) -> Part {
            if place == 0 {
                Part::Comma
            } else if place < self.start {
                Part::Minus
            } else if place == self.point {
                Part::Point
            } else {
                Part::Digit(place - self.first - (place > self.point) as i32)
            }
        }

        /// How long a text is with so many digits.
        const fn len(self, digits: i32) -> u8 {
            let len = self.first + digits + 1;
            // There is always at least one digit after the point.
            if len < self.point + 2 { self.point as u8 + 2 } else { len as u8 }
        }
    }

    enum Part {
        Comma,
        Minus,
        Point,
        /// The first digit is 0. If this is less, or if there are not so many digits, it is a
        /// zero.
        Digit(i32),
    }

    /// Types that are written.
    trait Number: zmij::Float + Copy + Default {
        /// If there can be `cuts`.
        const CUTS: bool;
        fn is_finite(self) -> bool;
        /// Finds out how large eight numbers are.
        fn look_at(simd: Avx2, numbers: &[Self; 8], eight: &mut Eight);
        fn find_digits(simd: Avx2, work: &mut [Eight]);
        /// Writes a comma and then number `j`. Returns how long that is.
        fn put(simd: Avx2, eight: &Eight, j: usize, room: &mut [u8; ROOM]) -> u8;
    }

    /// The numbers that are neither very large nor very small.
    struct Range {
        /// The first exponent, the way it is stored.
        first: i32,
        /// How many there are after that. For the last one, all numbers are whole.
        last: i32,
        /// How many shapes there are for each number of places, one half of them with and the
        /// other one without a minus sign.
        shapes: i32,
    }

    /// Numbers from 2^-16 on and below 2^24. They have up to nine digits, and the first one is
    /// a zero or a one.
    const F32: Range = Range { first: 127 - 16, last: 23 + 16, shapes: 8 };

    /// Numbers from 2^-16 on and below 2^53. They have up to 17 digits.
    const F64: Range = Range { first: 1023 - 16, last: 52 + 16, shapes: 4 };

    impl Number for f32 {
        const CUTS: bool = false;

        fn is_finite(self) -> bool {
            self.is_finite()
        }

        #[inline(always)]
        fn look_at(simd: Avx2, numbers: &[f32; 8], eight: &mut Eight) {
            // The upper halves of the powers of ten before 10^8, what is different for those
            // from there on, and their lower halves. For the ones before, there is nothing in
            // the lower halves.
            const TABLES: [[u32; 8]; 3] = {
                let (mut tables, mut i) = ([[0; 8]; 3], 0);
                while i < 8 {
                    let (small, large) = (power(i).to_bits(), power(8 + i).to_bits());
                    assert!(small as u32 == 0);
                    tables[0][i as usize] = (small >> 32) as u32;
                    tables[1][i as usize] = ((small ^ large) >> 32) as u32;
                    tables[2][i as usize] = large as u32;
                    i += 1;
                }
                tables
            };
            let tables = TABLES.each_ref().map(
                #[inline(always)]
                |table| load_u32(simd, table),
            );
            let numbers = f32x8::load_array_ref(simd, numbers).into();
            let (size, tops, exponents, is_zero) = f32_parts(simd, numbers);
            let look = look(simd, tops, exponents, is_zero, F32);
            let [a, b, c, d] = f32_powers(simd, exponents, look.bits, look.places, tables);
            let size = f32x8::simd_from(simd, size);
            size.store_slice(eight.size_f32.as_flattened_mut());
            eight.unusual = look.unusual;
            store_u32(simd, look.shape, &mut eight.shape);
            store(simd, a, &mut eight.power[0]);
            store(simd, b, &mut eight.power[1]);
            store(simd, c, &mut eight.half[0]);
            store(simd, d, &mut eight.half[1]);
        }

        #[inline(always)]
        fn find_digits(simd: Avx2, work: &mut [Eight]) {
            for eight in &mut *work {
                let [a, b] = [0, 1].map(
                    #[inline(always)]
                    |i| {
                        let size = f32x4::load_array_ref(simd, &eight.size_f32[i]).into();
                        let (power, half) = (load(simd, &eight.power[i]), &eight.half[i]);
                        f32_round(simd, size, power, load(simd, half))
                    },
                );
                let shape = load_u32(simd, &eight.shape);
                let (back, shape) = f32_shapes(simd, a, b, shape);
                store_u32(simd, back, &mut eight.back_f32);
                store_u32(simd, shape, &mut eight.shape);
            }
            for eight in &mut *work {
                let [even, odd] = even_and_odd(simd, load_u32(simd, &eight.back_f32));
                store_u64(simd, two_halves(simd, even), &mut eight.digits[0]);
                store_u64(simd, two_halves(simd, odd), &mut eight.digits[1]);
            }
            for eight in &mut *work {
                let even = eight_digits(simd, load_u64(simd, &eight.digits[0]));
                let odd = eight_digits(simd, load_u64(simd, &eight.digits[1]));
                store_u64(simd, even, &mut eight.digits[0]);
                store_u64(simd, odd, &mut eight.digits[1]);
                let [a, c] = f32_text(simd, even);
                let [b, d] = f32_text(simd, odd);
                store_u64(simd, a, &mut eight.parts[0]);
                store_u64(simd, b, &mut eight.parts[1]);
                store_u64(simd, c, &mut eight.parts[2]);
                store_u64(simd, d, &mut eight.parts[3]);
            }
        }

        #[inline(always)]
        fn put(simd: Avx2, eight: &Eight, j: usize, room: &mut [u8; ROOM]) -> u8 {
            /// What a text looks like.
            #[repr(align(128))]
            struct Shape {
                /// Which one of the parts each character is.
                order: [u8; 16],
                /// How long the text is. There is one for each number of bits that are zero at
                /// the end of the digits.
                len: [u8; 65],
            }

            /// For each number of places, there is one for each number of digits, and then the
            /// same with a minus sign.
            static SHAPES: [Shape; self::SHAPES] = {
                let mut shapes = [const { Shape { order: [0; 16], len: [0; 65] } }; self::SHAPES];
                let mut i = 0;
                while i < self::SHAPES as i32 {
                    // The last ones are for zero.
                    let places = if i / 8 == 15 { -1 } else { i / 8 };
                    let zeros = if i % 4 < 2 { 2 - i % 4 } else { 0 };
                    let layout = Layout::new(8, places, zeros, i % 8 / 4 == 1);
                    let shape = &mut shapes[i as usize];
                    let mut k = 0;
                    while k < 16 {
                        let part = match layout.at(k) {
                            // The last digit comes first.
                            Part::Digit(digit @ 1..=8) => 8 - digit,
                            Part::Point => 8,
                            Part::Digit(0) if zeros == 0 => 9,
                            Part::Digit(_) => 10,
                            Part::Comma => 11,
                            Part::Minus => 12,
                        };
                        shape.order[k as usize] = part as u8;
                        k += 1;
                    }
                    k = 0;
                    while k <= 64 {
                        shape.len[k as usize] = layout.len(9 - k / 8);
                        k += 1;
                    }
                    i += 1;
                }
                shapes
            };
            let shape = &SHAPES[eight.shape[PLACE[j]] as usize / SHAPE % self::SHAPES];
            let parts: u8x16<Avx2> = u64x2::load_array_ref(simd, eight.part(j)).bitcast();
            let order = u8x16::load_array_ref(simd, &shape.order);
            let text: u8x16<Avx2> = shuffle(simd, parts.into(), order.into()).simd_into(simd);
            text.store_array(part(room, 0));
            // Numbers 0, 4, 2 and 6, then 1, 5, 3 and 7.
            let digits = eight.digits[j % 2][j % 4 / 2 * 2 + j / 4];
            shape.len[digits.trailing_zeros() as usize]
        }
    }

    impl Number for f64 {
        const CUTS: bool = true;

        fn is_finite(self) -> bool {
            self.is_finite()
        }

        #[inline(always)]
        fn look_at(simd: Avx2, numbers: &[f64; 8], eight: &mut Eight) {
            let (halves, _) = numbers.as_chunks();
            let (a, b) = (load(simd, &halves[0]), load(simd, &halves[1]));
            let ([a, b], tops, exponents, is_zero) = f64_parts(simd, a, b);
            let look = look(simd, tops, exponents, is_zero, F64);
            store(simd, a, &mut eight.size[0]);
            store(simd, b, &mut eight.size[1]);
            eight.unusual = look.unusual;
            store_u32(simd, look.scale, &mut eight.scale);
            store_u32(simd, look.shape, &mut eight.shape);
        }

        #[inline(always)]
        fn find_digits(simd: Avx2, work: &mut [Eight]) {
            for eight in &mut *work {
                for i in 0..2 {
                    f64_scales(simd, eight, i);
                }
            }
            for eight in &mut *work {
                for i in 0..2 {
                    let (size, power) = (load(simd, &eight.size[i]), load(simd, &eight.power[i]));
                    let [front, back, rest] = f64_round(simd, size, power);
                    store(simd, front, &mut eight.front[i]);
                    store(simd, back, &mut eight.back[i]);
                    store(simd, rest, &mut eight.rest[i]);
                }
            }
            for eight in &mut *work {
                for i in 0..2 {
                    let (front, back) = (load(simd, &eight.front[i]), load(simd, &eight.back[i]));
                    let (rest, half) = (load(simd, &eight.rest[i]), load(simd, &eight.half[i]));
                    let [front, back] = f64_split(simd, front, back, rest, half);
                    store(simd, front, &mut eight.front[i]);
                    store(simd, back, &mut eight.back[i]);
                }
            }
            for eight in &mut *work {
                let (a, first_a, is_there_a) = f64_first(simd, load(simd, &eight.front[0]));
                let (b, first_b, is_there_b) = f64_first(simd, load(simd, &eight.front[1]));
                store(simd, a, &mut eight.front[0]);
                store(simd, b, &mut eight.front[1]);
                store_u64(simd, first_a, &mut eight.first[0]);
                store_u64(simd, first_b, &mut eight.first[1]);
                let shape = load_u32(simd, &eight.shape);
                let shape = f64_shapes(simd, is_there_a, is_there_b, shape);
                store_u32(simd, shape, &mut eight.shape);
            }
            for eight in &mut *work {
                for i in 0..2 {
                    let front = whole(simd, load(simd, &eight.front[i]));
                    let back = whole(simd, load(simd, &eight.back[i]));
                    store_u64(simd, two_halves(simd, front), &mut eight.parts[2 * i]);
                    store_u64(simd, two_halves(simd, back), &mut eight.parts[2 * i + 1]);
                }
            }
            for eight in &mut *work {
                for i in 0..2 {
                    let front = eight_digits(simd, load_u64(simd, &eight.parts[2 * i]));
                    let back = eight_digits(simd, load_u64(simd, &eight.parts[2 * i + 1]));
                    let [a, b] = turn_whole(simd, back, front);
                    store_u64(simd, a, &mut eight.parts[2 * i]);
                    store_u64(simd, b, &mut eight.parts[2 * i + 1]);
                }
            }
        }

        #[inline(always)]
        fn put(simd: Avx2, eight: &Eight, j: usize, room: &mut [u8; ROOM]) -> u8 {
            let digits = u64x2::load_array_ref(simd, eight.part(j)).bitcast();
            let first = eight.first[j / 4][j % 4] as u8;
            put_f64(simd, digits, first, eight.shape[PLACE[j]] as usize / SHAPE, room)
        }
    }

    /// What the text of a `f64` looks like.
    #[repr(align(128))]
    struct Shape {
        /// Which digit each character is, not counting the first one. For those that
        /// are none of them, this is more than 127.
        order: [u8; 32],
        /// What to combine that with: all others, and what makes characters of digits.
        text: [u8; 32],
        /// Where the first digit goes. If it is a zero that is not needed, this is
        /// where it does not matter.
        first: u8,
        /// How long the text is. There is one for each number of digits that are zero
        /// at the end. If there are none but zeros, their number is 32.
        len: [u8; 33],
    }
    /// For each number of places, there is one without and one with the first digit,
    /// and then the same with a minus sign.
    static F64_SHAPES: [Shape; self::SHAPES] = {
        let mut shapes =
            [const { Shape { order: [0x80; 32], text: [b'0'; 32], first: 64, len: [0; 33] } };
                self::SHAPES];
        let mut i = 0;
        while i < self::SHAPES as i32 {
            // The last ones are for zero.
            let places = if i / 4 == 31 { -1 } else { i / 4 };
            let layout = Layout::new(16, places, 1 - i % 2, i % 4 / 2 == 1);
            let shape = &mut shapes[i as usize];
            let mut k = 0;
            while k < 32 {
                match layout.at(k) {
                    // The last digit comes first.
                    Part::Digit(digit @ 1..=16) => {
                        shape.order[k as usize] = 16 - digit as u8;
                    }
                    Part::Digit(0) => shape.first = k as u8,
                    Part::Digit(_) => {}
                    Part::Comma => shape.text[k as usize] = b',',
                    Part::Minus => shape.text[k as usize] = b'-',
                    Part::Point => shape.text[k as usize] = b'.',
                }
                k += 1;
            }
            k = 0;
            while k <= 32 {
                shape.len[k as usize] = layout.len(if k < 16 { 17 - k } else { 1 });
                k += 1;
            }
            i += 1;
        }
        shapes
    };

    /// Writes a comma and then a number, of which these are the first digit and all others.
    /// Returns how long that is.
    #[inline(always)]
    fn put_f64(
        simd: Avx2,
        digits: u8x16<Avx2>,
        first: u8,
        shape: usize,
        room: &mut [u8; ROOM],
    ) -> u8 {
        let shape = &F64_SHAPES[shape % SHAPES];
        let used = not_zero(simd, digits.into());
        let order = u8x32::load_array_ref(simd, &shape.order);
        let text = shuffle_wide(simd, u8x32::block_splat(digits).into(), order.into());
        let text = u8x32::simd_from(simd, text) | u8x32::load_array_ref(simd, &shape.text);
        text.store_array(part(room, 0));
        room[shape.first as usize] = first;
        shape.len[used.trailing_zeros() as usize]
    }

    /// A power of ten, and then how far it is from one of the numbers to the middle
    /// between it and the next one, multiplied by that as well.
    #[repr(align(16))]
    struct Scale([f64; 2]);
    static F64_SCALES: [Scale; 128] = {
        let mut scales = [const { Scale([0.0; 2]) }; 128];
        let (mut half, mut bits) = (0.5, 0);
        while bits <= F64.last {
            let power = power(places(bits));
            // Whole numbers have to be further apart than floats, but not ten times.
            assert!(2.0 * half * power <= 1.0 && 20.0 * half * power > 1.0);
            scales[(F64.last - bits) as usize].0 = [power, half * power];
            half /= 2.0;
            bits += 1;
        }
        scales
    };

    /// Looks up what four of the numbers are multiplied by.
    #[inline(always)]
    fn f64_scales(simd: Avx2, eight: &mut Eight, i: usize) {
        let scale = |j: usize| &F64_SCALES[eight.scale[PLACE[4 * i + j]] as usize / 16 % 128].0;
        let both = |j: usize| {
            let (low, high) = (f64x2::load_array_ref(simd, scale(j)), scale(j + 2));
            low.combine(f64x2::load_array_ref(simd, high)).into()
        };
        let [power, half] = turn(simd, both(0), both(1));
        store(simd, power, &mut eight.power[i]);
        store(simd, half, &mut eight.half[i]);
    }

    fearless_simd::kernel!(
        #[inline(always)]
        fn shuffle(token: Avx2, digits: __m128i, order: __m128i) -> __m128i {
            let _ = token;
            _mm_shuffle_epi8(digits, order)
        }
    );

    fearless_simd::kernel!(
        #[inline(always)]
        fn shuffle_wide(token: Avx2, digits: __m256i, order: __m256i) -> __m256i {
            let _ = token;
            _mm256_shuffle_epi8(digits, order)
        }
    );

    fearless_simd::kernel!(
        /// One bit for each digit that is not zero.
        #[inline(always)]
        fn not_zero(token: Avx2, digits: __m128i) -> u32 {
            let _ = token;
            _mm_movemask_epi8(_mm_cmpgt_epi8(digits, _mm_setzero_si128())) as u32
        }
    );

    fearless_simd::kernel!(
        /// Returns how large the numbers are, all their bits, the exponents, and which ones are
        /// zero.
        #[inline(always)]
        fn f32_parts(token: Avx2, numbers: __m256) -> (__m256, __m256i, __m256i, __m256i) {
            let _ = token;
            let size = _mm256_andnot_ps(_mm256_set1_ps(-0.0), numbers);
            let bits = _mm256_permute4x64_epi64::<0b11_01_10_00>(_mm256_castps_si256(numbers));
            let without_sign = _mm256_add_epi32(bits, bits);
            let is_zero = _mm256_cmpeq_epi32(without_sign, _mm256_setzero_si256());
            (size, bits, _mm256_srli_epi32::<24>(without_sign), is_zero)
        }
    );

    fearless_simd::kernel!(
        /// The same for `f64`, but only with the upper half of the bits.
        #[inline(always)]
        fn f64_parts(
            token: Avx2,
            a: __m256d,
            b: __m256d,
        ) -> ([__m256d; 2], __m256i, __m256i, __m256i) {
            let _ = token;
            let sign = _mm256_set1_pd(-0.0);
            let size = [_mm256_andnot_pd(sign, a), _mm256_andnot_pd(sign, b)];
            let (a, b) = (_mm256_castpd_ps(a), _mm256_castpd_ps(b));
            let lower = _mm256_castps_si256(_mm256_shuffle_ps::<0b10_00_10_00>(a, b));
            let upper = _mm256_castps_si256(_mm256_shuffle_ps::<0b11_01_11_01>(a, b));
            let without_sign = _mm256_add_epi32(upper, upper);
            let all = _mm256_or_si256(without_sign, lower);
            let is_zero = _mm256_cmpeq_epi32(all, _mm256_setzero_si256());
            (size, upper, _mm256_srli_epi32::<21>(without_sign), is_zero)
        }
    );

    struct Look {
        /// One bit for each number that is very large or very small.
        unusual: u32,
        /// How far the exponents are from the first one, multiplied by 16.
        scale: __m256i,
        /// How many bits there are after the point. For zero, this is -1.
        bits: __m256i,
        /// How many places that makes in the text. This is only in the lower 16 bits.
        places: __m256i,
        shape: __m256i,
    }

    fearless_simd::kernel!(
        #[inline(always)]
        fn look(
            token: Avx2,
            tops: __m256i,
            exponents: __m256i,
            is_zero: __m256i,
            range: Range,
        ) -> Look {
            let _ = token;
            let end = _mm256_set1_epi32(range.last + 1);
            let scale = _mm256_sub_epi32(exponents, _mm256_set1_epi32(range.first));
            // Without a sign, this is very large if the exponent is too small.
            let scale = _mm256_min_epu32(scale, end);
            let unusual = _mm256_andnot_si256(is_zero, _mm256_cmpeq_epi32(scale, end));
            let unusual = _mm256_movemask_ps(_mm256_castsi256_ps(unusual)) as u32;
            let bits = _mm256_sub_epi32(_mm256_set1_epi32(range.last), scale);
            // The upper halves start with the signs. After this, these are 0 or -1.
            let both = _mm256_blend_epi16::<0b10101010>(bits, tops);
            let places = _mm256_mulhi_epi16(both, _mm256_set1_epi32(2 << 16 | LOG));
            let steps = _mm256_set1_epi32((-range.shapes / 2) << 16 | range.shapes);
            let shape = _mm256_madd_epi16(places, steps);
            Look { unusual, scale: _mm256_slli_epi32::<4>(scale), bits, places, shape }
        }
    );

    /// From this exponent on, the power of ten for a `f32` is less than 10^8.
    const FIRST_SMALL: i32 = F32.first + F32.last - 26;
    const _: () = assert!(places(26) == 7 && places(27) == 8);

    fearless_simd::kernel!(
        /// Returns the powers of ten for eight numbers, and then half of how far it is from one
        /// number to the next one, multiplied by that as well.
        #[inline(always)]
        fn f32_powers(
            token: Avx2,
            exponents: __m256i,
            bits: __m256i,
            places: __m256i,
            tables: [__m256i; 3],
        ) -> [__m256d; 4] {
            let _ = token;
            let is_large = _mm256_cmpgt_epi32(_mm256_set1_epi32(FIRST_SMALL), exponents);
            let upper = _mm256_permutevar8x32_epi32(tables[0], places);
            let other = _mm256_permutevar8x32_epi32(tables[1], places);
            let upper = _mm256_xor_si256(upper, _mm256_and_si256(other, is_large));
            let lower = _mm256_permutevar8x32_epi32(tables[2], places);
            let lower = _mm256_and_si256(lower, is_large);
            // The exponent starts at this bit.
            let half = _mm256_sub_epi32(upper, _mm256_slli_epi32::<20>(bits));
            let half = _mm256_sub_epi32(half, _mm256_set1_epi32(1 << 20));
            [
                _mm256_castsi256_pd(_mm256_unpacklo_epi32(lower, upper)),
                _mm256_castsi256_pd(_mm256_unpackhi_epi32(lower, upper)),
                _mm256_castsi256_pd(_mm256_unpacklo_epi32(lower, half)),
                _mm256_castsi256_pd(_mm256_unpackhi_epi32(lower, half)),
            ]
        }
    );

    fearless_simd::kernel!(
        /// Takes the first ones of each pair, and then the second ones.
        #[inline(always)]
        fn turn(token: Avx2, a: __m256d, b: __m256d) -> [__m256d; 2] {
            let _ = token;
            [_mm256_unpacklo_pd(a, b), _mm256_unpackhi_pd(a, b)]
        }
    );

    fearless_simd::kernel!(
        #[inline(always)]
        fn turn_whole(token: Avx2, a: __m256i, b: __m256i) -> [__m256i; 2] {
            let _ = token;
            [_mm256_unpacklo_epi64(a, b), _mm256_unpackhi_epi64(a, b)]
        }
    );

    /// If this is added to a number that is not too large, there are no bits left for anything
    /// after the point. So the sum is rounded to the nearest whole number, and that is what is
    /// in its lowest bits then.
    const WHOLE: f64 = (3u64 << 51) as f64;

    fearless_simd::kernel!(
        /// Finds the digits of four numbers. The lower half of each result is a whole number.
        #[inline(always)]
        fn f32_round(token: Avx2, size: __m128, power: __m256d, half: __m256d) -> __m256d {
            let _ = token;
            let (whole, ten) = (_mm256_set1_pd(WHOLE), _mm256_set1_pd(10.0));
            let size = _mm256_cvtps_pd(size);
            let nearest = _mm256_sub_pd(_mm256_fmadd_pd(size, power, whole), whole);
            let rest = _mm256_fmsub_pd(size, power, nearest);
            shorten(token, nearest, rest, half, ten, whole)
        }
    );

    fearless_simd::kernel!(
        /// Adds one more digit, which is 0 for numbers that are near enough to a whole number.
        /// Nothing gets rounded before the last step.
        #[inline(always)]
        fn shorten(
            token: Avx2,
            nearest: __m256d,
            rest: __m256d,
            half: __m256d,
            ten: __m256d,
            whole: __m256d,
        ) -> __m256d {
            let _ = token;
            let distance = _mm256_andnot_pd(_mm256_set1_pd(-0.0), rest);
            let rest = _mm256_and_pd(rest, _mm256_cmp_pd::<_CMP_GT_OQ>(distance, half));
            _mm256_fmadd_pd(rest, ten, _mm256_fmadd_pd(nearest, ten, whole))
        }
    );

    fearless_simd::kernel!(
        /// Returns the last eight digits of eight numbers and their shapes.
        #[inline(always)]
        fn f32_shapes(token: Avx2, a: __m256d, b: __m256d, shape: __m256i) -> (__m256i, __m256i) {
            let _ = token;
            let (a, b) = (_mm256_castpd_ps(a), _mm256_castpd_ps(b));
            let all = _mm256_castps_si256(_mm256_shuffle_ps::<0b10_00_10_00>(a, b));
            let has_nine = _mm256_cmpgt_epi32(all, _mm256_set1_epi32(99_999_999));
            let has_eight = _mm256_cmpgt_epi32(all, _mm256_set1_epi32(9_999_999));
            let first = _mm256_and_si256(has_nine, _mm256_set1_epi32(100_000_000));
            // True is -1.
            let shape = _mm256_sub_epi32(_mm256_sub_epi32(shape, has_nine), has_eight);
            let shape = _mm256_slli_epi32::<{ SHAPE.ilog2() as i32 }>(shape);
            (_mm256_sub_epi32(all, first), shape)
        }
    );

    fearless_simd::kernel!(
        /// Makes 64 bits of each 32 bits.
        #[inline(always)]
        fn even_and_odd(token: Avx2, numbers: __m256i) -> [__m256i; 2] {
            let _ = token;
            let even = _mm256_and_si256(numbers, _mm256_set1_epi64x(0xFFFF_FFFF));
            [even, _mm256_srli_epi64::<32>(numbers)]
        }
    );

    fearless_simd::kernel!(
        /// Returns eight digits as characters and then all others that can be in a text.
        #[inline(always)]
        fn f32_text(token: Avx2, digits: __m256i) -> [__m256i; 2] {
            let _ = token;
            let text = _mm256_or_si256(digits, _mm256_set1_epi8(b'0' as i8));
            let others = _mm256_set1_epi64x(i64::from_le_bytes(*b".10,-\0\0\0"));
            [_mm256_unpacklo_epi64(text, others), _mm256_unpackhi_epi64(text, others)]
        }
    );

    fearless_simd::kernel!(
        /// Finds the nearest whole numbers after multiplying with a power of ten, and what is
        /// missing. The first number has all but the last seven digits. The second one has
        /// these, but it can be negative.
        #[inline(always)]
        fn f64_round(token: Avx2, size: __m256d, power: __m256d) -> [__m256d; 3] {
            let _ = token;
            let whole = _mm256_set1_pd(WHOLE);
            let front = _mm256_mul_pd(size, power);
            let front = _mm256_fmadd_pd(front, _mm256_set1_pd(1e-7), whole);
            let front = _mm256_sub_pd(front, whole);
            // This is a whole number that is not too large, so nothing is lost. Neither is in
            // the two steps after the next one.
            let less = _mm256_fnmadd_pd(front, _mm256_set1_pd(1e7), whole);
            let back = _mm256_fmadd_pd(size, power, less);
            let nearest = _mm256_sub_pd(back, less);
            let rest = _mm256_fmsub_pd(size, power, nearest);
            [front, _mm256_sub_pd(back, whole), rest]
        }
    );

    fearless_simd::kernel!(
        /// Adds one more digit. Returns the first nine digits and the last eight.
        #[inline(always)]
        fn f64_split(
            token: Avx2,
            front: __m256d,
            back: __m256d,
            rest: __m256d,
            half: __m256d,
        ) -> [__m256d; 2] {
            let (whole, ten) = (_mm256_set1_pd(WHOLE), _mm256_set1_pd(10.0));
            let back = shorten(token, back, rest, half, ten, whole);
            let is_negative = _mm256_cmp_pd::<_CMP_LT_OQ>(back, whole);
            let back = _mm256_add_pd(back, _mm256_and_pd(is_negative, _mm256_set1_pd(1e8)));
            [_mm256_sub_pd(front, _mm256_and_pd(is_negative, _mm256_set1_pd(1.0))), back]
        }
    );

    fearless_simd::kernel!(
        /// Takes the first one of nine digits away. Returns the others, a number whose lowest
        /// byte is the first digit as a character, and whether it is more than zero.
        #[inline(always)]
        fn f64_first(token: Avx2, front: __m256d) -> (__m256d, __m256i, __m256d) {
            let _ = token;
            let zero = _mm256_set1_pd(WHOLE + b'0' as f64);
            // This is never in the middle between two whole numbers.
            let first = _mm256_sub_pd(front, _mm256_set1_pd(49_999_999.5));
            let first = _mm256_fmadd_pd(first, _mm256_set1_pd(1e-8), zero);
            let digit = _mm256_sub_pd(first, zero);
            let front = _mm256_add_pd(front, _mm256_set1_pd(WHOLE));
            let front = _mm256_fnmadd_pd(digit, _mm256_set1_pd(1e8), front);
            let is_there = _mm256_cmp_pd::<_CMP_GT_OQ>(digit, _mm256_setzero_pd());
            (front, _mm256_castpd_si256(first), is_there)
        }
    );

    fearless_simd::kernel!(
        #[inline(always)]
        fn f64_shapes(token: Avx2, a: __m256d, b: __m256d, shape: __m256i) -> __m256i {
            let _ = token;
            let (a, b) = (_mm256_castpd_ps(a), _mm256_castpd_ps(b));
            // True is -1.
            let is_there = _mm256_castps_si256(_mm256_shuffle_ps::<0b10_00_10_00>(a, b));
            _mm256_slli_epi32::<{ SHAPE.ilog2() as i32 }>(_mm256_sub_epi32(shape, is_there))
        }
    );

    fearless_simd::kernel!(
        /// Takes `WHOLE` away again.
        #[inline(always)]
        fn whole(token: Avx2, numbers: __m256d) -> __m256i {
            let _ = token;
            _mm256_castpd_si256(_mm256_xor_pd(numbers, _mm256_set1_pd(WHOLE)))
        }
    );

    fearless_simd::kernel!(
        /// Splits four numbers below 10^8 into two with four digits. The last ones come first.
        #[inline(always)]
        fn two_halves(token: Avx2, n: __m256i) -> __m256i {
            let _ = token;
            // With n = a * 10000 + b, adding a * (2^32 - 10000) makes it b in the lower and a
            // in the upper half.
            let a = _mm256_mul_epu32(n, _mm256_set1_epi64x(109_951_163));
            let a = _mm256_srli_epi64::<40>(a);
            _mm256_add_epi64(n, _mm256_mul_epu32(a, _mm256_set1_epi64x((1 << 32) - 10_000)))
        }
    );

    fearless_simd::kernel!(
        /// The digits of numbers with up to four of them, the last one in the lowest byte.
        #[inline(always)]
        fn eight_digits(token: Avx2, fours: __m256i) -> __m256i {
            let _ = token;
            // The same as in `two_halves` with smaller numbers. There is a faster way to
            // multiply them if each one is there twice.
            let twice = _mm256_set_epi64x(
                0x0D0C_0D0C_0908_0908,
                0x0504_0504_0100_0100,
                0x0D0C_0D0C_0908_0908,
                0x0504_0504_0100_0100,
            );
            let twice = _mm256_shuffle_epi8(fours, twice);
            let half = _mm256_srli_epi16::<3>(_mm256_mulhi_epu16(twice, _mm256_set1_epi16(5243)));
            let twos = _mm256_mullo_epi16(half, _mm256_set1_epi32((1 << 16) + (1 << 16) - 100));
            let twos = _mm256_add_epi16(fours, twos);
            let half = _mm256_mulhi_epu16(twos, _mm256_set1_epi16(6554));
            let ones = _mm256_mullo_epi16(half, _mm256_set1_epi16((1 << 8) - 10));
            _mm256_add_epi16(twos, ones)
        }
    );
}
