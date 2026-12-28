//! What is remembered of the documents before.

use std::sync::Arc;

use fearless_simd::prelude::*;
use fearless_simd::u8x32;

use super::MOST_KEPT;
use crate::read::layout::{CHUNK, NONE};
use crate::simd::{Simd, bits};

/// How many names are kept, and how long they can be. In the tests inside of this crate, all of
/// these tables are so small that everything in them is in the way of something else.
pub(super) const NAMES: usize = if cfg!(test) { 5 } else { 1024 };

pub(super) const LONGEST: usize = 64;

/// How many places in documents are told apart.
const SPOTS: usize = if cfg!(test) { 3 } else { 2048 };

/// How many short strings are kept.
pub(super) const STRINGS: usize = if cfg!(test) { 4 } else { 256 };

/// Objects with more members than this are read one member after the other.
pub(super) const MOST_MEMBERS: usize = 256;

/// So many steps are kept. If there are more, everything starts anew.
pub(super) const MOST_STEPS: usize = 1 << 14;

/// There are no longer texts between two values, and no longer values that stay the same.
pub(super) const LONG: usize = 256;

/// How many objects are looked at to find out which values stay the same.
pub(super) const LOOKS: u32 = 8;

/// A stretch of text that comes next, and then either a value or the end of the object.
#[derive(Clone, Copy)]
#[repr(C, align(64))]
pub(super) struct Step<W> {
    /// The last 32 bytes of the text or less.
    pub(super) text: [u8; CHUNK],
    /// One bit for each byte of `text` that is not used.
    pub(super) spare: u32,
    /// Where the text before `text` is kept, and how many chunks that is.
    pub(super) more: u32,
    /// The step after the value that comes next. If there is none, this is the shape of the object.
    pub(super) next: u32,
    /// Where to look for the shapes of objects in that value.
    pub(super) spot: u32,
    /// What is wanted of that value.
    pub(super) want: W,
    /// The member that it belongs to. At the end, this is how many there are.
    pub(super) slot: u16,
    pub(super) chunks: u8,
    /// How many bytes of `text` are used.
    pub(super) len: u8,
    /// The object ends after this.
    pub(super) ends: bool,
    pub(super) luck: Luck,
}

/// What nobody has to know about a step as long as its text is there.
#[derive(Clone, Copy)]
pub(super) struct Owner {
    /// The step that is only about the first member of this one. If there is just one, this
    /// is the step itself.
    pub(super) plain: u32,
    /// The shape that this step belongs to.
    pub(super) shape: u32,
}

/// How often the strings at some place have been there before lately. If this is negative,
/// it is not worth the time to look.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Luck(i8);

impl Luck {
    pub(super) const NEW: Luck = Luck(16);
    /// For names: most objects have less members than this, and all of them are new once.
    const MANY: Luck = Luck(64);

    /// Is it time to look? After a while, there is another chance.
    #[inline(always)]
    pub(super) fn looks(&mut self) -> bool {
        if self.0 < 0 {
            self.0 += 1;
        }
        self.0 >= 0
    }

    #[inline(always)]
    pub(super) fn found(&mut self, is_there: bool) {
        self.0 = match self.0 {
            0 if !is_there => i8::MIN,
            // Something inside of this value can have used it up meanwhile.
            luck if !is_there => luck.saturating_sub(1),
            luck => (luck + 2).min(32),
        };
    }
}

/// What the objects at some place have in common.
pub(super) struct Shape<N, M, W> {
    pub(super) names: Arc<[Known<N, W>]>,
    /// If two shapes have the same number at some member, everything before it is the same.
    pub(super) nodes: Arc<[u32]>,
    /// The text of each value that has always been the same so far.
    pub(super) same: Vec<Option<Box<[u8]>>>,
    /// An object with all members. Those that do not stay the same are null.
    pub(super) model: Option<M>,
    /// The first one of the steps that are about one member each.
    pub(super) plain: u32,
    /// Where to start.
    pub(super) first: u32,
    /// The next shape that objects at this place can have.
    pub(super) other: u32,
    /// How many objects are still looked at.
    pub(super) looks: u32,
    pub(super) uses: u32,
    /// How often a value was not the same.
    pub(super) misses: u32,
}

/// The name of a member with its hash, where to look for the shapes of its values, and what is
/// wanted of them.
pub(super) struct Known<N, W> {
    pub(super) name: N,
    pub(super) hash: u64,
    pub(super) inside: u32,
    pub(super) want: W,
}

/// A name that came up a while ago, with zeros after its text.
pub(super) struct Entry<N> {
    pub(super) text: [u8; LONGEST],
    pub(super) len: usize,
    pub(super) name: Option<N>,
}

/// A short string that came up a while ago: its text with the quote after it, and then zeros.
#[repr(align(64))]
pub(super) struct Recent<K> {
    pub(super) text: [u8; 32],
    pub(super) string: Option<K>,
}

pub(super) const FACTORS: [u64; 3] =
    [0x9E37_79B9_7F4A_7C15, 0xD6E8_FEB8_6659_FD93, 0xC2B2_AE3D_27D4_EB4F];

/// A number that is most likely another one for another name. It does not matter much if it
/// is not: then one of them has to be made anew each time.
#[inline(always)]
pub fn hash(name: &[u8]) -> u64 {
    let len = name.len();
    let four = |at: usize| match name.get(at..at + 4) {
        Some(bytes) => u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as u64,
        None => 0,
    };
    let eight = |at: usize| four(at) | four(at + 4) << 32;
    let [a, b, c] = match len {
        0 => [0; 3],
        1..4 => [name[0], name[len / 2], name[len - 1]].map(u64::from),
        4..8 => [four(0), four(len - 4), 0],
        _ => [eight(0), eight(len - 8), eight(len / 2 - 4)],
    };
    let sum = a.wrapping_mul(FACTORS[0]) ^ b.wrapping_mul(FACTORS[1]).rotate_left(23);
    let sum = (sum ^ c.wrapping_mul(FACTORS[2]).rotate_left(43)).wrapping_add(len as u64);
    (sum ^ sum >> 32).wrapping_mul(FACTORS[1]).rotate_left(32)
}

/// A place in documents. It depends on the names of all members that a value is inside of,
/// because what is found there is mostly alike, and so are the spaces before each line. The
/// place after it is the one of the items if this is a list.
#[derive(Clone, Copy)]
pub(super) struct Spot<W> {
    /// The first step of the shape that came last.
    pub(super) step: u32,
    /// That shape. The others follow one after the other.
    pub(super) shape: u32,
    /// What the names of the last objects were that had no shape.
    pub(super) recent: [u32; 4],
    pub(super) objects: u32,
    pub(super) lessons: u32,
    pub(super) luck: Luck,
    /// The same for the names of the members of objects.
    pub(super) names: Luck,
    /// How many items the last list had whose items are at this place.
    pub(super) length: usize,
    /// What is wanted of the objects whose shapes these are.
    pub(super) want: W,
}

/// The place of the document itself.
pub(super) const ROOT: u32 = 0;

/// The same if documents are read for different purposes. For each of them, this is another place.
#[inline(always)]
pub(super) fn root(purpose: u64) -> u32 {
    if purpose == 0 { ROOT } else { inside(ROOT, b'a', purpose, 0) }
}

/// The place of the values of members with this name, in objects at `spot`. If two places
/// happen to be the same, they just know the shapes of each other.
#[inline(always)]
pub(super) fn inside(spot: u32, first: u8, hash: u64, nested: usize) -> u32 {
    // This is a map if a name is some number, or if there are many lists and objects in it.
    // Its values are alike, whatever their names are.
    let hash = if first.is_ascii_digit() || nested >= 8 { 0 } else { hash };
    let place = (hash ^ spot as u64).wrapping_mul(FACTORS[2]) >> 32;
    2 * (place % SPOTS as u64) as u32 + 2
}

/// The place of the items of a list.
#[inline(always)]
pub(super) fn items(spot: u32) -> u32 {
    // The items of a list in a list are somewhere else.
    if spot & 1 == 0 { spot + 1 } else { inside(spot, b'0', 0, 0) + 1 }
}

/// What is remembered from one document to the next. This is for the names, models and
/// strings of the maker, and for what it wants.
pub struct Memory<N, M, K, W = ()> {
    pub(super) names: Vec<Entry<N>>,
    pub(super) strings: Vec<Recent<K>>,
    pub(super) spots: Vec<Spot<W>>,
    pub(super) shapes: Vec<Shape<N, M, W>>,
    pub(super) steps: Vec<Step<W>>,
    /// The same ones again.
    pub(super) owners: Vec<Owner>,
    /// The first parts of longer texts.
    pub(super) more: Vec<[u8; CHUNK]>,
    pub(super) nodes: u32,
    /// For strings with escapes, and for those that are not ASCII.
    pub(super) scratch: Vec<u8>,
    pub(super) wide: Vec<u8>,
    /// There is nothing in here. It is only the memory for the values of `Open`.
    pub(super) values: Vec<(u32, K)>,
}

/// Makes a Vec of another type that uses the same memory, without what was in it.
///
/// Collecting does that by itself if both types have the same size. Otherwise, the new one just
/// has no memory yet.
#[inline(always)]
pub(super) fn recycled<T, U>(mut used: Vec<T>) -> Vec<U> {
    used.clear();
    used.into_iter().map(|_| unreachable!("there is nothing left")).collect()
}

impl<N, M, K, W> Default for Memory<N, M, K, W> {
    fn default() -> Self {
        Memory {
            names: Vec::new(),
            strings: Vec::new(),
            spots: Vec::new(),
            shapes: Vec::new(),
            steps: Vec::new(),
            owners: Vec::new(),
            more: Vec::new(),
            nodes: 0,
            scratch: Vec::new(),
            wide: Vec::new(),
            values: Vec::new(),
        }
    }
}

impl<N> Entry<N> {
    /// Is this the name from `start` to `end`?
    #[inline(always)]
    pub(super) fn is<S: Simd>(&self, simd: S, text: &[u8], start: usize, end: usize) -> bool {
        let len = end - start;
        if self.len != len || self.name.is_none() {
            return false;
        }
        match text.get(start..).and_then(|text| text.first_chunk()) {
            Some(name) if len < 32 => {
                let known = u8x32::from_slice(simd, &self.text[..32]);
                let same = bits(u8x32::load_array_ref(simd, name).simd_eq(known));
                same.trailing_ones() as usize >= len
            }
            _ => text.get(start..end) == self.text.get(..len),
        }
    }
}

impl<N, M, K, W: Copy + PartialEq + Default> Memory<N, M, K, W> {
    /// Returns `None` if there is not enough memory.
    pub(super) fn start(&mut self) -> Option<()> {
        if self.names.is_empty() || self.steps.len() > MOST_STEPS {
            *self = Memory::default();
            self.names.try_reserve_exact(NAMES).ok()?;
            self.strings.try_reserve_exact(STRINGS).ok()?;
            self.spots.try_reserve_exact(2 * SPOTS + 2).ok()?;
            self.names.resize_with(NAMES, || Entry { text: [0; LONGEST], len: 0, name: None });
            self.strings.resize_with(STRINGS, || Recent { text: [0; 32], string: None });
            let spot = Spot {
                step: NONE,
                shape: NONE,
                recent: [0; 4],
                objects: 0,
                lessons: 0,
                luck: Luck::NEW,
                names: Luck::MANY,
                length: 0,
                want: W::default(),
            };
            self.spots.resize(2 * SPOTS + 2, spot);
        }
        Some(())
    }

    /// Gives back what only a very long string has needed.
    #[inline(always)]
    pub(super) fn finish(&mut self) {
        if self.scratch.len().max(self.wide.len()) > MOST_KEPT {
            (self.scratch, self.wide) = (Vec::new(), Vec::new());
        }
    }

    /// Finds a place for the shapes of objects that something else is wanted of than of those at
    /// this one. A shape knows what its members have to become, so they cannot share it.
    #[cold]
    #[inline(never)]
    pub(super) fn other_spot(&mut self, spot: u32, want: W) -> u32 {
        const TRIES: u32 = 4;
        let near = |i: u32| (spot + 2 * i) % (2 * SPOTS as u32 + 2);
        let is_it = |i: &u32| {
            let known = self.spots[near(*i) as usize].want;
            known == want || known == W::default()
        };
        // If all of them are taken, the one that was here has to go.
        let spot = near((0..TRIES).find(is_it).unwrap_or(0));
        let place = &mut self.spots[spot as usize];
        if place.want != want {
            (place.step, place.shape, place.recent, place.want) = (NONE, NONE, [0; 4], want);
        }
        spot
    }

    /// Adds steps for texts that each have a value or the end after them.
    pub(super) fn add_step(&mut self, text: &[u8], owner: Owner, step: Step<W>) {
        // All chunks but the last one are full.
        let chunks = (text.len() - 1) / CHUNK;
        let (first, last) = text.split_at(chunks * CHUNK);
        let mut step = Step {
            text: [0; CHUNK],
            spare: (u32::MAX as u64).wrapping_shl(last.len() as u32) as u32,
            more: self.more.len() as u32,
            chunks: chunks as u8,
            len: last.len() as u8,
            ..step
        };
        step.text[..last.len()].copy_from_slice(last);
        self.more.extend_from_slice(first.as_chunks().0);
        self.steps.push(step);
        self.owners.push(owner);
    }

    /// The text of a step.
    pub(super) fn text(&self, at: u32) -> Vec<u8> {
        let step = &self.steps[at as usize];
        let mut text = self.more[step.more as usize..][..step.chunks as usize].concat();
        text.extend_from_slice(&step.text[..step.len as usize]);
        text
    }

    /// The shapes that objects at this place can have.
    pub(super) fn shapes_at(&self, spot: u32) -> impl Iterator<Item = u32> {
        let some = |shape: u32| (shape != NONE).then_some(shape);
        std::iter::successors(some(self.spots[spot as usize].shape), move |&shape| {
            some(self.shapes[shape as usize].other)
        })
    }

    /// Puts `shape` before all others. If it is an older version of one, it is not there.
    #[cold]
    #[inline(never)]
    pub(super) fn prefer(&mut self, spot: u32, shape: u32) {
        let before = self.shapes_at(spot).find(|&at| self.shapes[at as usize].other == shape);
        if let Some(before) = before {
            self.shapes[before as usize].other = self.shapes[shape as usize].other;
            self.put_first(spot, shape);
        }
    }

    fn put_first(&mut self, spot: u32, shape: u32) {
        let (spot, known) = (&mut self.spots[spot as usize], &mut self.shapes[shape as usize]);
        known.other = spot.shape;
        (spot.shape, spot.step) = (shape, known.first);
    }

    /// Adds a shape whose steps start with those about one member each.
    pub(super) fn add_shape(&mut self, spot: u32, legs: &[Vec<u8>], shape: Shape<N, M, W>) {
        let id = self.shapes.len() as u32;
        let plain = self.steps.len() as u32;
        for (i, leg) in legs.iter().enumerate() {
            let at = plain + i as u32;
            let name = shape.names.get(i);
            self.add_step(
                leg,
                Owner { plain: at, shape: id },
                Step {
                    ends: name.is_none(),
                    slot: i as u16,
                    next: if name.is_none() { id } else { at + 1 },
                    spot: name.map_or(ROOT, |name| name.inside),
                    want: name.map_or(W::default(), |name| name.want),
                    ..Step::empty()
                },
            );
        }
        self.shapes.push(Shape { plain, first: plain, ..shape });
        self.put_first(spot, id);
    }
}

impl<W: Default> Step<W> {
    pub(super) fn empty() -> Self {
        Step {
            text: [0; CHUNK],
            spare: 0,
            more: 0,
            next: NONE,
            spot: ROOT,
            want: W::default(),
            slot: 0,
            chunks: 0,
            len: 0,
            ends: false,
            luck: Luck::NEW,
        }
    }
}
