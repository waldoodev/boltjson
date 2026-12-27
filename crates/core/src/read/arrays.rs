//! Lists of numbers, and lists of such lists, for the arrays of another language.
//!
//! An array has all of its numbers in one piece of memory. So nothing has to be made for a single
//! number, and most of the work goes away.

use crate::read::FromJson;
use crate::read::lists::ListMemo;
use crate::read::reader::Reader;
use crate::simd::Simd;

/// What the numbers of an array are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pack {
    Double,
    Single,
    Whole,
    /// Whole numbers with 32 bits.
    Short,
}

/// All numbers of an array, one row after the other.
#[derive(Debug, PartialEq)]
pub enum Numbers {
    Double(Vec<f64>),
    Single(Vec<f32>),
    Whole(Vec<i64>),
    Short(Vec<i32>),
}

/// Lists can be inside of each other up to here. That is as far as every version of numpy goes.
const MOST: usize = 32;

/// Reads the array that starts right here. Also returns its shape: how many items the lists of each
/// level have, from the outside to the inside.
///
/// If anything is not as it has to be, there is nothing. This does not find out what is wrong.
#[inline(never)]
pub(crate) fn read_array<S: Simd>(
    reader: &mut Reader<S>,
    pack: Pack,
) -> Option<(Numbers, Vec<usize>)> {
    let start = reader.position();
    let array = read_any(reader, pack)?;
    // `-0` is a whole number, and those have no zero with a sign.
    let is_fine = !has_signed_zero(reader.simd(), &array.0) || !has_whole_zero(reader, start);
    is_fine.then_some(array)
}

/// The same, but here a `-0` still becomes a zero with a sign.
#[inline(never)]
fn read_any<S: Simd>(reader: &mut Reader<S>, pack: Pack) -> Option<(Numbers, Vec<usize>)> {
    reader.simd().vectorize(
        #[inline(always)]
        || match pack {
            Pack::Double => {
                let (all, shape) = any_rows(reader, |number: f64| number)?;
                Some((Numbers::Double(all), shape))
            }
            Pack::Single => {
                let (all, shape) = any_rows(reader, |number: f64| number as f32)?;
                // Some numbers are too large for this.
                let is_fine = all.iter().fold(true, |is_fine, number| is_fine & number.is_finite());
                is_fine.then_some((Numbers::Single(all), shape))
            }
            Pack::Whole => {
                let (all, shape) = any_rows(reader, |number: i64| number)?;
                Some((Numbers::Whole(all), shape))
            }
            Pack::Short => {
                let mut is_fine = true;
                let as_short = |number: i64| {
                    is_fine &= i32::try_from(number).is_ok();
                    number as i32
                };
                let (all, shape) = any_rows(reader, as_short)?;
                is_fine.then_some((Numbers::Short(all), shape))
            }
        },
    )
}

#[inline(never)]
fn has_signed_zero<S: Simd>(simd: S, numbers: &Numbers) -> bool {
    let (double, single) = ((-0.0_f64).to_bits(), (-0.0_f32).to_bits());
    simd.vectorize(
        #[inline(always)]
        || match numbers {
            Numbers::Double(all) => {
                all.iter().fold(false, |has, it| has | (it.to_bits() == double))
            }
            Numbers::Single(all) => {
                all.iter().fold(false, |has, it| has | (it.to_bits() == single))
            }
            Numbers::Whole(_) | Numbers::Short(_) => false,
        },
    )
}

/// Is there a `-0` between `start` and here? Everybody else makes `0.0` of it. Real data can have a
/// `-0.0` in it, so this looks at many bytes at a time.
#[inline(never)]
fn has_whole_zero<S: Simd>(reader: &Reader<S>, start: usize) -> bool {
    let text = reader.bytes(start, reader.position()).unwrap_or_default();
    let [first, second, third] = [0, 1, 2].map(|at| text.get(at..).unwrap_or_default());
    reader.simd().vectorize(
        #[inline(always)]
        || {
            first.iter().zip(second).zip(third).fold(false, |has, ((first, second), third)| {
                // Only these can come after a number: white space, a comma and a bracket.
                let is_end = (*third <= b' ') | (*third == b',') | (*third == b']');
                has | ((*first == b'-') & (*second == b'0') & is_end)
            })
        },
    )
}

/// Many short rows, like the points of a map, are read faster if it is clear how long they are.
#[inline(always)]
fn any_rows<'json, S: Simd, T: FromJson<'json> + Copy, N>(
    reader: &mut Reader<'json, S>,
    mut as_number: impl FnMut(T) -> N,
) -> Option<(Vec<N>, Vec<usize>)> {
    let start = reader.position();
    let mut opened = 0;
    while reader.takes(b'[') {
        opened += 1;
        reader.space();
    }
    let ahead = reader.text().get(reader.position()..).unwrap_or_default();
    let ahead = &ahead[..ahead.len().min(128)];
    let is_end = |byte: &u8| *byte == b']';
    let count = ahead
        .iter()
        .position(is_end)
        .map_or(0, |end| 1 + ahead[..end].iter().filter(|byte| **byte == b',').count());
    reader.go_to(start);
    match count {
        2 if opened > 1 => rows(reader, 2, |row: [T; 2], all| all.extend(row.map(&mut as_number))),
        3 if opened > 1 => rows(reader, 3, |row: [T; 3], all| all.extend(row.map(&mut as_number))),
        4 if opened > 1 => rows(reader, 4, |row: [T; 4], all| all.extend(row.map(&mut as_number))),
        _ => rows(reader, 1, |number, all| all.push(as_number(number))),
    }
}

/// If each item has more than one number, then it is a list itself.
#[inline(always)]
fn rows<'json, S: Simd, T: FromJson<'json>, N>(
    reader: &mut Reader<'json, S>,
    in_item: usize,
    mut add: impl FnMut(T, &mut Vec<N>),
) -> Option<(Vec<N>, Vec<usize>)> {
    let (mut levels, mut starts) = (0, [0; MOST + 1]);
    loop {
        starts[levels] = reader.position();
        if !reader.takes(b'[') {
            break;
        }
        levels += 1;
        if levels > MOST {
            return None;
        }
        reader.space();
    }
    levels -= (in_item > 1) as usize;
    let row_start = starts[levels.checked_sub(1)?];
    // The innermost list is a row of numbers, and all others only have lists in them.
    reader.go_to(row_start);
    let last = usize::checked_sub(levels, 1)?;
    let (mut all, mut memo) = (Vec::new(), ListMemo::default());
    let (mut shape, mut counts) = (vec![None; levels], vec![0; levels]);
    // All lists of a level need to have the same length.
    let is_even = |known: &mut Option<usize>, count| *known.get_or_insert(count) == count;
    loop {
        let before = reader.left();
        let row = Vec::<T>::read_json(reader, &mut memo).ok()?;
        if !is_even(&mut shape[last], row.len()) {
            return None;
        }
        let count = row.len() * in_item;
        if all.capacity() - all.len() < count {
            // The other rows take about as much text as this one. But there can also be something
            // else after this array, so it only gets much room once it is large itself.
            let rows = 1 + reader.left() / (before - reader.left()).max(1);
            all.reserve(count.max((rows * count).min(8 * all.len())));
        }
        for item in row {
            add(item, &mut all);
        }
        // How many of the lists around it end here?
        let mut level = last;
        loop {
            if level == 0 {
                let in_item = Some(in_item).filter(|count| *count > 1);
                return Some((all, shape.into_iter().flatten().chain(in_item).collect()));
            }
            counts[level - 1] += 1;
            reader.space();
            if reader.takes(b',') {
                break;
            }
            if !reader.takes(b']') {
                return None;
            }
            level -= 1;
            if !is_even(&mut shape[level], std::mem::take(&mut counts[level])) {
                return None;
            }
        }
        // As many have to start again.
        reader.space();
        for _ in level..last {
            if !reader.takes(b'[') {
                return None;
            }
            reader.space();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Numbers, Pack, read_array};
    use crate::read::reader::Reader;
    use crate::simd::{level, pick_simd};

    fn read(text: &str, pack: Pack) -> Option<(Numbers, Vec<usize>, usize)> {
        pick_simd!(level(), simd => {
            let mut reader = Reader::new(simd, text.as_bytes(), None);
            let (numbers, shape) = read_array(&mut reader, pack)?;
            Some((numbers, shape, reader.position()))
        })
    }

    #[test]
    fn arrays_have_a_shape() {
        for (text, numbers, shape) in [
            ("[1, 2.5, -3e2]", vec![1.0, 2.5, -300.0], vec![3]),
            ("[]", vec![], vec![0]),
            ("[[], []]", vec![], vec![2, 0]),
            (
                " [ [ 1 , 2 ] , [ 3 , 4 ] , [ 5 , 6 ] ] ".trim(),
                vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
                vec![3, 2],
            ),
            ("[[[1],[2]],[[3],[4]],[[5],[6]]]", vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0], vec![3, 2, 1]),
            ("[[[[7]]]]", vec![7.0], vec![1, 1, 1, 1]),
        ] {
            let end = text.len();
            assert_eq!(
                read(text, Pack::Double),
                Some((Numbers::Double(numbers.clone()), shape.clone(), end)),
                "{text}"
            );
            let single = numbers.iter().map(|&number| number as f32).collect();
            assert_eq!(
                read(text, Pack::Single),
                Some((Numbers::Single(single), shape, end)),
                "{text}"
            );
        }
        let whole = read("[[1,-2],[9223372036854775807,0]] ", Pack::Whole);
        assert_eq!(whole, Some((Numbers::Whole(vec![1, -2, i64::MAX, 0]), vec![2, 2], 32)));
        let short = read("[[[1,2,3]],[[4,-5,2147483647]]]", Pack::Short);
        let numbers = Numbers::Short(vec![1, 2, 3, 4, -5, i32::MAX]);
        assert_eq!(short, Some((numbers, vec![2, 1, 3], 31)));
    }

    #[test]
    fn anything_else_is_for_somebody_else() {
        let deep = format!("{}1{}", "[".repeat(33), "]".repeat(33));
        for text in [
            "",
            "1",
            "{}",
            "[",
            "[[",
            "[1",
            "[1,",
            "[1,]",
            "[[1],",
            "[[1],]",
            "[[1],[2]",
            "[[1] [2]]",
            "[[1],2]",
            "[1,[2]]",
            "[[1],[2,3]]",
            "[[1,2],[3]]",
            "[[[1],[2]],[[3]]]",
            "[[[1]],[2]]",
            "[[],[1]]",
            "[null]",
            "[\"1\"]",
            "[true]",
            "[1e999]",
            "[[1}]",
            "[[1]}",
            &deep,
        ] {
            for pack in [Pack::Double, Pack::Single, Pack::Whole, Pack::Short] {
                assert_eq!(read(text, pack), None, "{text}");
            }
        }
        assert_eq!(read("[1e39]", Pack::Single), None);
        for pack in [Pack::Double, Pack::Single] {
            for text in ["[-0]", "[1, -0 ]", "[[1,-0],[2,3]]", "[-0.0,-0]"] {
                assert_eq!(read(text, pack), None, "{text}");
            }
            for text in ["[-0.0]", "[1,-0e1]", "[1e-05,-0.0]", "[0]"] {
                assert!(read(text, pack).is_some(), "{text}");
            }
        }
        assert_eq!(read("[1.5]", Pack::Whole), None);
        assert_eq!(read("[1.5]", Pack::Short), None);
        assert_eq!(read("[[1,2],[3,2147483648]]", Pack::Short), None);
        assert_eq!(read("[[1,2],[3,4,5]]", Pack::Short), None);
        assert_eq!(read("[[1,2],[3]]", Pack::Short), None);
        assert_eq!(read("[[1,2],3]", Pack::Short), None);
        assert_eq!(read("[9223372036854775808]", Pack::Whole), None);
    }
}
