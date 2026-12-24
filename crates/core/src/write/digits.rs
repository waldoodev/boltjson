//! Turning numbers into text.
//!
//! Most numbers in JSON documents are small, so three digits at a time come from
//! a table, which takes just a few instructions. Large ones like ids have eight
//! or sixteen digits at the end that are worked out together with vectors.

use crate::simd::Simd;
#[cfg(target_arch = "x86_64")]
use fearless_simd::{prelude::*, u8x16, u64x2};

/// Room for a number. It takes 20 bytes at most, but with this many the compiler
/// sees that no length from a table can be too large.
pub(crate) const ROOM: usize = 320;

/// The first number with more than eight digits.
const EIGHT: u64 = 100_000_000;

/// The numbers below 1000 as text, the first character in the lowest byte. The
/// highest byte says how many there are.
pub(crate) static FRONT: [u32; 1000] = {
    let mut table = [0; 1000];
    let mut n = 0;
    while n < 1000 {
        let len = if n < 10 {
            1
        } else if n < 100 {
            2
        } else {
            3
        };
        table[n as usize] = three_digits(n) >> (8 * (3 - len)) | len << 24;
        n += 1;
    }
    table
};

/// The same, but always with three characters.
pub(crate) static THREE: [u32; 1000] = {
    let mut table = [0; 1000];
    let mut n = 0;
    while n < 1000 {
        table[n as usize] = three_digits(n);
        n += 1;
    }
    table
};

const fn three_digits(n: u32) -> u32 {
    u32::from_le_bytes([
        b'0' + (n / 100) as u8,
        b'0' + (n / 10 % 10) as u8,
        b'0' + (n % 10) as u8,
        0,
    ])
}

/// Writes a number and returns how many digits it has. Some bytes after it get
/// written to as well.
#[inline(always)]
pub(crate) fn put_number<S: Simd>(simd: S, n: u64, room: &mut [u8; ROOM]) -> usize {
    if n < 1_000_000_000 {
        return put_up_to_nine(n as u32, room);
    }
    let (front, last) = (n / EIGHT, n % EIGHT);
    if front < EIGHT {
        let len = put_up_to_nine(front as u32, room);
        put_eight(simd, last, &mut room[len..]);
        return len + 8;
    }
    let (front, middle) = (front / EIGHT, front % EIGHT);
    let len = put_up_to_nine(front as u32, room);
    put_sixteen(simd, [middle, last], &mut room[len..]);
    len + 16
}

/// Writes a number below a billion.
#[inline(always)]
pub(crate) fn put_up_to_nine(n: u32, room: &mut [u8; ROOM]) -> usize {
    if n < 1000 {
        return put_front(n, room);
    }
    let (front, last) = (n / 1000, n % 1000);
    if front < 1000 {
        let len = put_front(front, room);
        put_three(last, &mut room[len..]);
        return len + 3;
    }
    let len = put_front(front / 1000, room);
    put_three(front % 1000, &mut room[len..]);
    put_three(last, &mut room[len + 3..]);
    len + 6
}

/// Writes a number below 1000.
#[inline(always)]
fn put_front(n: u32, room: &mut [u8]) -> usize {
    let text = FRONT[n as usize];
    room[..4].copy_from_slice(&text.to_le_bytes());
    (text >> 24) as usize
}

/// The same, but always with three digits.
#[inline(always)]
fn put_three(n: u32, room: &mut [u8]) {
    room[..4].copy_from_slice(&THREE[n as usize].to_le_bytes());
}

/// Writes a number below 10^8, always with eight digits. The eight bytes after
/// that are written to as well.
#[inline(always)]
fn put_eight<S: Simd>(simd: S, n: u64, room: &mut [u8]) {
    #[cfg(target_arch = "x86_64")]
    if simd.level().as_avx2().is_some() {
        return put_sixteen(simd, [n, 0], room);
    }
    let _ = simd;
    room[..8].copy_from_slice(&digits_of(n).to_le_bytes());
}

/// Writes two numbers below 10^8 with eight digits each.
#[inline(always)]
fn put_sixteen<S: Simd>(simd: S, numbers: [u64; 2], room: &mut [u8]) {
    let room: &mut [u8; 16] = room.first_chunk_mut().expect("there is more room than that");
    #[cfg(target_arch = "x86_64")]
    if let Some(level) = simd.level().as_avx2() {
        let digits = avx2::digits_of(level, u64x2::load_array(simd, numbers).into());
        let digits: u8x16<S> = digits.simd_into(simd);
        digits.store_array(room);
        return;
    }
    let _ = simd;
    room[..8].copy_from_slice(&digits_of(numbers[0]).to_le_bytes());
    room[8..].copy_from_slice(&digits_of(numbers[1]).to_le_bytes());
}

/// The eight digits of a number below 10^8 as text, the first one in the lowest
/// byte.
#[inline(always)]
fn digits_of(n: u64) -> u64 {
    // Split it in halves again and again: into two numbers of four digits, then
    // four of two digits, then eight of one. The first half always ends up in
    // the lower bits.
    let half = (n * 109_951_163) >> 40;
    let fours = (n << 32).wrapping_sub(half * ((10_000 << 32) - 1));
    let half = (fours * 5243) >> 19 & 0x0000_007F_0000_007F;
    let twos = (fours << 16).wrapping_sub(half * ((100 << 16) - 1));
    let half = (twos * 103) >> 10 & 0x000F_000F_000F_000F;
    (twos << 8).wrapping_sub(half * ((10 << 8) - 1)) | 0x3030_3030_3030_3030
}

/// The same for two numbers at a time.
#[cfg(target_arch = "x86_64")]
mod avx2 {
    use core::arch::x86_64::*;

    fearless_simd::kernel!(
        #[inline(always)]
        pub(super) fn digits_of(token: Avx2, n: __m128i) -> __m128i {
            let _ = token;
            // With n = a * 10000 + b, adding a * (2^32 - 10000) makes it b in the
            // lower and a in the upper half. Then the same with smaller numbers.
            let half = _mm_srli_epi64::<40>(_mm_mul_epu32(n, _mm_set1_epi64x(109_951_163)));
            let fours = _mm_mul_epu32(half, _mm_set1_epi64x((1 << 32) - 10_000));
            let fours = _mm_add_epi64(n, fours);
            let half = _mm_srli_epi16::<3>(_mm_mulhi_epu16(fours, _mm_set1_epi32(5243)));
            let twos = _mm_mullo_epi32(half, _mm_set1_epi32((1 << 16) - 100));
            let twos = _mm_add_epi32(fours, twos);
            let half = _mm_mulhi_epu16(twos, _mm_set1_epi16(6554));
            let ones = _mm_mullo_epi16(half, _mm_set1_epi16((1 << 8) - 10));
            let ones = _mm_add_epi16(twos, ones);
            // So far the last digit comes first.
            let turn = _mm_set_epi64x(0x0809_0A0B_0C0D_0E0F, 0x0001_0203_0405_0607);
            _mm_or_si128(_mm_shuffle_epi8(ones, turn), _mm_set1_epi8(b'0' as i8))
        }
    );
}

#[cfg(test)]
mod tests {
    use fearless_simd::Level;

    use super::*;
    use crate::simd::with_simd;

    #[test]
    fn numbers_are_written_right() {
        let mut numbers: Vec<u64> = (0..200_000).collect();
        // The edges of all lengths, and then random ones of any length.
        for power in (0..20).map(|k| 10u64.pow(k)).chain((0..64).map(|k| 1 << k)) {
            numbers.extend((0..5).flat_map(|i| [power.wrapping_sub(i), power.wrapping_add(i)]));
        }
        let mut n = 1u64;
        for _ in 0..300_000 {
            n = n.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            numbers.push(n >> (n >> 58));
        }
        for level in [Level::new(), Level::baseline()] {
            for &n in &numbers {
                let mut room = [0; ROOM];
                let len = with_simd!(level, simd => put_number(simd, n, &mut room));
                assert_eq!(std::str::from_utf8(&room[..len]).unwrap(), n.to_string());
            }
        }
    }
}
