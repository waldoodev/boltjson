//! Reading documents whose type nobody knows before, for other languages.
//!
//! The text is the smaller part of the work here. Making an object for another language
//! takes much longer if its members are put in one by one. It is faster to copy an object
//! that has all of them already, and to change only what is different.
//!
//! So once the same names have come up twice, it is written down what such an object looks
//! like: the text between its values, and the values that stay the same. From then on, most
//! of the way through an object is comparing text. This is like `layout`, only that all
//! members are wanted here.
//!
//! As there, this never changes a result. The same bytes always lead to the same values,
//! and if anything else comes up, the members are read one after the other.
//!
//! The other language can also have types, only that they are not known before the program runs.
//! Then each value comes with what is wanted of it. That is up to the maker, and nothing here
//! looks into it.

use std::ops::Range;
use std::sync::Arc;

use fearless_simd::prelude::*;
use fearless_simd::{Level, u8x32};

use crate::error::{Error, ErrorKind};
use crate::read::FromJson;
use crate::read::arrays::{Numbers, Pack, read_array};
use crate::read::check::explain;
use crate::read::escapes::{Resolved, resolve};
use crate::read::layout::{CHUNK, NONE};
use crate::read::reader::{Place, Reader, TAIL, WINDOW, after_colon, put_short};
use crate::read::rows;
use crate::read::rows::{Fraction, Many};
use crate::read::scan::{self, ScanError};
use crate::read::utf16::{Wide, pays, widen};
use crate::simd::{Simd, best, bits, level, pick_simd};

/// Makes the values of another language.
pub trait Maker {
    type Value;
    /// An object that is not finished yet.
    type Object;
    /// The name of a member, ready to be used many times.
    type Name;
    /// An object to make others from.
    type Model;
    /// A string that is kept, in case that the same one comes again.
    type Kept;
    /// What a value has to become. If all of them are taken as they are, this is `()`, and then
    /// nothing of it is left in the program. The default is none that a value ever has.
    type Want: Copy + PartialEq + Default;
    type Error: From<Error>;

    /// Texts with other characters than ASCII come as wide ones if they are at least this
    /// long. This is only for speed, so they still can come as UTF-8.
    const WIDE: usize;

    fn null(&mut self, want: Self::Want) -> Result<Self::Value, Self::Error>;
    fn boolean(&mut self, value: bool, want: Self::Want) -> Result<Self::Value, Self::Error>;
    fn whole(&mut self, number: i64, want: Self::Want) -> Result<Self::Value, Self::Error>;
    /// For whole numbers of any length.
    fn large(&mut self, digits: &str, want: Self::Want) -> Result<Self::Value, Self::Error>;
    fn float(&mut self, number: f64, want: Self::Want) -> Result<Self::Value, Self::Error>;
    /// The text may be no UTF-8. This has to fail then.
    fn string(&mut self, text: &[u8]) -> Result<Self::Value, Self::Error>;
    fn wide(&mut self, text: Wide<'_>) -> Result<Self::Value, Self::Error>;
    fn keep(&mut self, string: &Self::Value) -> Self::Kept;
    fn again(&mut self, string: &Self::Kept) -> Self::Value;
    fn list(
        &mut self,
        items: impl ExactSizeIterator<Item = Self::Value>,
        want: Self::Want,
    ) -> Result<Self::Value, Self::Error>;
    /// The same for a short list of numbers. This may fail although it is possible: then the list
    /// is read again, one number after the other.
    fn floats<const N: usize>(
        &mut self,
        numbers: [f64; N],
        want: Self::Want,
    ) -> Result<Self::Value, Self::Error>;
    fn wholes<const N: usize>(
        &mut self,
        numbers: [i64; N],
        want: Self::Want,
    ) -> Result<Self::Value, Self::Error>;

    /// Makes the name of a member. Some of them will be used very `often`. As above, this has
    /// to fail if the text is no UTF-8.
    fn name(
        &mut self,
        text: &[u8],
        often: bool,
        member: Self::Want,
    ) -> Result<Self::Name, Self::Error>;
    /// Makes an object without members.
    fn object(&mut self, want: Self::Want) -> Result<Self::Object, Self::Error>;
    /// Adds a member, or replaces the value if there is one with this name already.
    fn set(
        &mut self,
        object: &mut Self::Object,
        name: &Self::Name,
        value: Self::Value,
        member: Self::Want,
    ) -> Result<(), Self::Error>;
    /// The same for an object of a known shape. Each of its names is for another member, so the
    /// only value that can be there already is the one of the model.
    #[inline(always)]
    fn replace(
        &mut self,
        object: &mut Self::Object,
        name: &Self::Name,
        value: Self::Value,
        member: Self::Want,
    ) -> Result<(), Self::Error> {
        self.set(object, name, value, member)
    }
    /// The value of a member that is there.
    fn get(
        &mut self,
        object: &Self::Object,
        name: &Self::Name,
        member: Self::Want,
    ) -> Option<Self::Value>;
    /// How many members with different names there are.
    fn count(&mut self, object: &Self::Object) -> usize;
    fn finish(
        &mut self,
        object: Self::Object,
        want: Self::Want,
    ) -> Result<Self::Value, Self::Error>;

    /// The same for an object without any members.
    #[inline(always)]
    fn empty(&mut self, want: Self::Want) -> Result<Self::Value, Self::Error> {
        let object = self.object(want)?;
        self.finish(object, want)
    }

    /// Keeps an object without lists and objects in it, to make copies later. These are the members
    /// that change, in the order in which they come.
    fn model(
        &mut self,
        object: Self::Object,
        change: &[(&Self::Name, Self::Want)],
        want: Self::Want,
    ) -> Self::Model;
    fn copy(&mut self, model: &Self::Model) -> Result<Self::Object, Self::Error>;
    /// The value of a member of a model.
    fn look_up(
        &mut self,
        model: &Self::Model,
        name: &Self::Name,
        member: Self::Want,
    ) -> Option<Self::Value>;
    /// Holds the place of a member that is not there yet.
    fn nothing(&mut self) -> Self::Value;

    /// Can it make the copy of a model at once, with everything that changes already in it?
    const AT_ONCE: bool = false;
    /// The values are those of all members that change and no others, in the order of `model`.
    #[inline(always)]
    fn at_once(
        &mut self,
        _: &Self::Model,
        _: &[(u32, Self::Value)],
        _: Self::Want,
    ) -> Result<Self::Value, Self::Error> {
        Ok(self.nothing())
    }

    // All of the others are only for makers that want something.

    /// Is this value used at all? If not, it only has to be valid. No string is made for it, and
    /// it does not become a member.
    #[inline(always)]
    fn uses(&self, _: Self::Want) -> bool {
        true
    }
    /// Are the numbers of this list wanted in one piece? Then they come as an `array`, if there is
    /// nothing else in the list. Lists of such lists are fine, but only if all of a level have the
    /// same length. Otherwise it is read like any other list.
    #[inline(always)]
    fn packs(&self, _: Self::Want) -> Option<Pack> {
        None
    }
    fn array(
        &mut self,
        _: Numbers,
        _: &[usize],
        _: Self::Want,
    ) -> Result<Self::Value, Self::Error> {
        Ok(self.nothing())
    }
    /// Is a number wanted with all of its digits? Then it comes as `digits`.
    #[inline(always)]
    fn is_exact(&self, _: Self::Want) -> bool {
        false
    }
    fn digits(&mut self, _: &str, _: Self::Want) -> Result<Self::Value, Self::Error> {
        Ok(self.nothing())
    }
    /// What a string becomes in the end.
    #[inline(always)]
    fn text(&mut self, string: Self::Value, _: Self::Want) -> Result<Self::Value, Self::Error> {
        Ok(string)
    }
    /// A list or an object comes here. Returns what is wanted of it, now that this is known.
    #[inline(always)]
    fn opens(&mut self, want: Self::Want, _is_object: bool) -> Result<Self::Want, Self::Error> {
        Ok(want)
    }
    /// Are there objects that it has to look at before they are read, because they can be one of
    /// several kinds? Or lists and objects that somebody else makes?
    const CHOOSES: bool = false;
    /// Does it have to look at this object first?
    #[inline(always)]
    fn is_open(&self, _: Self::Want) -> bool {
        false
    }
    /// Is it clear already what is wanted of the object at this place of the document?
    #[inline(always)]
    fn known(&mut self, _start: usize, _: Self::Want) -> Option<Self::Want> {
        None
    }
    /// Finds out what is wanted of it. If it was read already as something that did not fit, it has
    /// to be something else now, and if nothing is left, this fails.
    fn choose(
        &mut self,
        _start: usize,
        want: Self::Want,
        _failed: Option<Self::Want>,
        _: &mut dyn Ahead,
    ) -> Result<Self::Want, Self::Error> {
        Ok(want)
    }
    /// Can it be that there is no such error if something else is wanted?
    fn is_unfit(&self, _: &Self::Error) -> bool {
        false
    }
    /// If nothing fits in the end, the first error counts, because what was tried first came
    /// closest. But does this one say so little that a later one is better, if that says more?
    fn is_vague(&self, _: &Self::Error) -> bool {
        false
    }
    /// Is it clear already that the object at this place can be something? Then the maker only
    /// wants to know if something else is better, and `choose` never fails.
    fn is_sure(&mut self, _start: usize, _want: Self::Want) -> bool {
        false
    }
    /// An object is not what it was read as. There could be something else that it fits, but trying
    /// that would take too long. Returns the error for it.
    #[cold]
    fn gives_up(&mut self, error: Self::Error) -> Self::Error {
        error
    }
    /// Can it be that `confirm` has something to say?
    #[inline(always)]
    fn has_news(&self) -> bool {
        false
    }
    /// The object at this place was read as what `choose` said. Is this still the best that it can
    /// be, now that everything in it is known? If not, this fails, and `choose` is asked again, as
    /// if the object did not fit. Then `is_sure` has to be true for it.
    fn confirm(
        &mut self,
        _start: usize,
        _want: Self::Want,
        _now: Self::Want,
        _: &mut dyn Ahead,
    ) -> Result<(), Self::Error> {
        Ok(())
    }
    /// Does somebody else make this list or object of its text? Then it is read as if nobody uses
    /// it, and in the end, `of_text` gets its place in the document, and can look at everything in
    /// it.
    #[inline(always)]
    fn needs_text(&self, _: Self::Want, _is_object: bool) -> bool {
        false
    }
    fn of_text(
        &mut self,
        _: Range<usize>,
        _: Self::Want,
        _is_object: bool,
        _: &mut dyn Ahead,
    ) -> Result<Self::Value, Self::Error> {
        Ok(self.nothing())
    }
    /// What is wanted of an item in a list, and if this is the same for all of them.
    #[inline(always)]
    fn item(&mut self, list: Self::Want, _index: usize) -> Result<Self::Want, Self::Error> {
        Ok(list)
    }
    #[inline(always)]
    fn are_alike(&self, _list: Self::Want) -> bool {
        true
    }
    /// What is wanted of the member with this name. If it is not used, the name may be no UTF-8,
    /// and this has to fail then.
    #[inline(always)]
    fn member(&mut self, object: Self::Want, _name: &[u8]) -> Result<Self::Want, Self::Error> {
        Ok(object)
    }
    /// Does it also depend on the other members of the object what is wanted of this one? Then
    /// nothing is learned about this object.
    #[inline(always)]
    fn depends(&self, _member: Self::Want) -> bool {
        false
    }
    /// Finds it out. The object starts at this place of the document.
    fn decide(
        &mut self,
        _start: usize,
        _object: Self::Want,
        member: Self::Want,
        _: &mut dyn Ahead,
    ) -> Result<Self::Want, Self::Error> {
        Ok(member)
    }
    /// Can several objects have the same value? If not, each of them gets one that was made for it.
    #[inline(always)]
    fn stays(&self, _: Self::Want) -> bool {
        true
    }
    /// A number for all documents that are read for the same purpose.
    #[inline(always)]
    fn purpose(&self) -> u64 {
        0
    }
    /// Reading ended with an error. It is about the list or object that starts at this place, or
    /// about the value that ends here.
    #[inline(always)]
    fn fails_at(&mut self, _position: usize) {}
}

/// The members of an object or the items of a list, before or after it is read.
pub trait Ahead {
    /// Goes to the next member. Returns its name and the text of its value. There is nothing at the
    /// end, or if the text is not JSON.
    fn member(&mut self) -> Option<(&[u8], &[u8])>;
    /// The same for a list. Returns the text of the next item.
    fn item(&mut self) -> Option<&[u8]>;
    /// The place in the document where the last one of them ends.
    fn place(&self) -> usize;
    /// Is there no other one after that?
    fn is_last(&self) -> bool;
    /// Looks at another list or object now, the one that starts at this place. With what this
    /// returns, `go_back` can go on where this was before.
    fn go_into(&mut self, start: usize) -> (usize, usize);
    fn go_back(&mut self, place: (usize, usize));
    /// How long the whole document is.
    fn size(&self) -> usize;
}

/// So many values can be inside of each other.
pub(crate) const DEEPEST: usize = 1024;
/// Those that are inside of so many others are read in another way, see `steep`.
const STEEP: usize = 32;

/// How many names are kept, and how long they can be. In the tests inside of this crate, all of
/// these tables are so small that everything in them is in the way of something else.
const NAMES: usize = if cfg!(test) { 5 } else { 1024 };
const LONGEST: usize = 64;
/// How many places in documents are told apart.
const SPOTS: usize = if cfg!(test) { 3 } else { 2048 };

/// How many short strings are kept.
const STRINGS: usize = if cfg!(test) { 4 } else { 256 };

/// Objects with more members than this are read one member after the other.
const MOST_MEMBERS: usize = 256;
/// So many steps are kept. If there are more, everything starts anew.
const MOST_STEPS: usize = 1 << 14;
/// There are no longer texts between two values, and no longer values that stay the same.
const LONG: usize = 256;
/// How many objects are looked at to find out which values stay the same.
const LOOKS: u32 = 8;

/// Buffers for strings that are larger than this do not stay for the next document.
const MOST_KEPT: usize = 4 << 20;
/// The same for the values of lists and objects.
const MOST_VALUES: usize = 1 << 12;

/// A stretch of text that comes next, and then either a value or the end of the object.
#[derive(Clone, Copy)]
#[repr(C, align(64))]
struct Step<W> {
    /// The last 32 bytes of the text or less.
    text: [u8; CHUNK],
    /// One bit for each byte of `text` that is not used.
    spare: u32,
    /// Where the text before `text` is kept, and how many chunks that is.
    more: u32,
    /// The step after the value that comes next. If there is none, this is the shape of the object.
    next: u32,
    /// Where to look for the shapes of objects in that value.
    spot: u32,
    /// What is wanted of that value.
    want: W,
    /// The member that it belongs to. At the end, this is how many there are.
    slot: u16,
    chunks: u8,
    /// How many bytes of `text` are used.
    len: u8,
    /// The object ends after this.
    ends: bool,
    luck: Luck,
}

/// What nobody has to know about a step as long as its text is there.
#[derive(Clone, Copy)]
struct Owner {
    /// The step that is only about the first member of this one. If there is just one, this
    /// is the step itself.
    plain: u32,
    /// The shape that this step belongs to.
    shape: u32,
}

/// How often the strings at some place have been there before lately. If this is negative,
/// it is not worth the time to look.
#[derive(Clone, Copy, PartialEq)]
struct Luck(i8);

impl Luck {
    const NEW: Luck = Luck(16);
    /// For names: most objects have less members than this, and all of them are new once.
    const MANY: Luck = Luck(64);

    /// Is it time to look? After a while, there is another chance.
    #[inline(always)]
    fn looks(&mut self) -> bool {
        if self.0 < 0 {
            self.0 += 1;
        }
        self.0 >= 0
    }

    #[inline(always)]
    fn found(&mut self, is_there: bool) {
        self.0 = match self.0 {
            0 if !is_there => i8::MIN,
            // Something inside of this value can have used it up meanwhile.
            luck if !is_there => luck.saturating_sub(1),
            luck => (luck + 2).min(32),
        };
    }
}

/// What the objects at some place have in common.
struct Shape<N, M, W> {
    names: Arc<[Known<N, W>]>,
    /// If two shapes have the same number at some member, everything before it is the same.
    nodes: Arc<[u32]>,
    /// The text of each value that has always been the same so far.
    same: Vec<Option<Box<[u8]>>>,
    /// An object with all members. Those that do not stay the same are null.
    model: Option<M>,
    /// The first one of the steps that are about one member each.
    plain: u32,
    /// Where to start.
    first: u32,
    /// The next shape that objects at this place can have.
    other: u32,
    /// How many objects are still looked at.
    looks: u32,
    uses: u32,
    /// How often a value was not the same.
    misses: u32,
}

/// The name of a member with its hash, where to look for the shapes of its values, and what is
/// wanted of them.
struct Known<N, W> {
    name: N,
    hash: u64,
    inside: u32,
    want: W,
}

/// A name that came up a while ago, with zeros after its text.
struct Entry<N> {
    text: [u8; LONGEST],
    len: usize,
    name: Option<N>,
}

/// A short string that came up a while ago: its text with the quote after it, and then zeros.
#[repr(align(64))]
struct Recent<K> {
    text: [u8; 32],
    string: Option<K>,
}

const FACTORS: [u64; 3] = [0x9E37_79B9_7F4A_7C15, 0xD6E8_FEB8_6659_FD93, 0xC2B2_AE3D_27D4_EB4F];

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
struct Spot<W> {
    /// The first step of the shape that came last.
    step: u32,
    /// That shape. The others follow one after the other.
    shape: u32,
    /// What the names of the last objects were that had no shape.
    recent: [u32; 4],
    objects: u32,
    lessons: u32,
    luck: Luck,
    /// The same for the names of the members of objects.
    names: Luck,
    /// How many items the last list had whose items are at this place.
    length: usize,
    /// What is wanted of the objects whose shapes these are.
    want: W,
}

/// The place of the document itself.
const ROOT: u32 = 0;

/// The same if documents are read for different purposes. For each of them, this is another place.
#[inline(always)]
fn root(purpose: u64) -> u32 {
    if purpose == 0 { ROOT } else { inside(ROOT, b'a', purpose, 0) }
}

/// The place of the values of members with this name, in objects at `spot`. If two places
/// happen to be the same, they just know the shapes of each other.
#[inline(always)]
fn inside(spot: u32, first: u8, hash: u64, nested: usize) -> u32 {
    // This is a map if a name is some number, or if there are many lists and objects in it.
    // Its values are alike, whatever their names are.
    let hash = if first.is_ascii_digit() || nested >= 8 { 0 } else { hash };
    let place = (hash ^ spot as u64).wrapping_mul(FACTORS[2]) >> 32;
    2 * (place % SPOTS as u64) as u32 + 2
}

/// The place of the items of a list.
#[inline(always)]
fn items(spot: u32) -> u32 {
    // The items of a list in a list are somewhere else.
    if spot & 1 == 0 { spot + 1 } else { inside(spot, b'0', 0, 0) + 1 }
}

/// What is remembered from one document to the next. This is for the names, models and
/// strings of the maker, and for what it wants.
pub struct Memory<N, M, K, W = ()> {
    names: Vec<Entry<N>>,
    strings: Vec<Recent<K>>,
    spots: Vec<Spot<W>>,
    shapes: Vec<Shape<N, M, W>>,
    steps: Vec<Step<W>>,
    /// The same ones again.
    owners: Vec<Owner>,
    /// The first parts of longer texts.
    more: Vec<[u8; CHUNK]>,
    nodes: u32,
    /// For strings with escapes, and for those that are not ASCII.
    scratch: Vec<u8>,
    wide: Vec<u8>,
    /// There is nothing in here. It is only the memory for the values of `Open`.
    values: Vec<(u32, K)>,
}

/// Makes a Vec of another type that uses the same memory, without what was in it.
///
/// Collecting does that by itself if both types have the same size. Otherwise, the new one just
/// has no memory yet.
#[inline(always)]
fn recycled<T, U>(mut used: Vec<T>) -> Vec<U> {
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
    fn is<S: Simd>(&self, simd: S, text: &[u8], start: usize, end: usize) -> bool {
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
    fn start(&mut self) -> Option<()> {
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
    fn finish(&mut self) {
        if self.scratch.len().max(self.wide.len()) > MOST_KEPT {
            (self.scratch, self.wide) = (Vec::new(), Vec::new());
        }
    }

    /// Finds a place for the shapes of objects that something else is wanted of than of those at
    /// this one. A shape knows what its members have to become, so they cannot share it.
    #[cold]
    #[inline(never)]
    fn other_spot(&mut self, spot: u32, want: W) -> u32 {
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
    fn add_step(&mut self, text: &[u8], owner: Owner, step: Step<W>) {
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
    fn text(&self, at: u32) -> Vec<u8> {
        let step = &self.steps[at as usize];
        let mut text = self.more[step.more as usize..][..step.chunks as usize].concat();
        text.extend_from_slice(&step.text[..step.len as usize]);
        text
    }

    /// The shapes that objects at this place can have.
    fn shapes_at(&self, spot: u32) -> impl Iterator<Item = u32> {
        let some = |shape: u32| (shape != NONE).then_some(shape);
        std::iter::successors(some(self.spots[spot as usize].shape), move |&shape| {
            some(self.shapes[shape as usize].other)
        })
    }

    /// Puts `shape` before all others. If it is an older version of one, it is not there.
    #[cold]
    #[inline(never)]
    fn prefer(&mut self, spot: u32, shape: u32) {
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
    fn add_shape(&mut self, spot: u32, legs: &[Vec<u8>], shape: Shape<N, M, W>) {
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
    fn empty() -> Self {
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

/// A document that is ready to be read.
///
/// The reader always looks at more text than it needs. For a short document, there is a copy with
/// spaces after it, so that it does not have to think about the end all the time.
///
/// It is best to do this before all other preparations: a processor can only read the copy in other
/// pieces than it was written in when all of that has left for the cache, and that takes a while.
/// It is the same with this here, so it is always handed on as a reference.
pub struct Document<'a> {
    text: &'a [u8],
    room: &'a [u8],
}

/// Room for the copy.
pub struct Spaces([u8; TAIL + WINDOW]);

impl Spaces {
    #[inline(always)]
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Spaces([b' '; TAIL + WINDOW])
    }
}

impl<'a> Document<'a> {
    #[inline(always)]
    pub fn new(text: &'a [u8], spaces: &'a mut Spaces) -> Self {
        if text.len() > TAIL {
            return Document { text, room: text };
        }
        put_short(text, &mut spaces.0);
        Document { text, room: &spaces.0 }
    }
}

/// The memory for a maker.
type MemoryOf<M> =
    Memory<<M as Maker>::Name, <M as Maker>::Model, <M as Maker>::Kept, <M as Maker>::Want>;

/// Reads a document. This is fastest with the memory of others like it.
pub fn read<M: Maker>(
    document: &Document<'_>,
    maker: &mut M,
    memory: &mut MemoryOf<M>,
    want: M::Want,
) -> Result<M::Value, M::Error> {
    read_with(level(), document, maker, memory, want)
}

/// The same for a given kind of processor.
pub(crate) fn read_with<M: Maker>(
    level: Level,
    document: &Document<'_>,
    maker: &mut M,
    memory: &mut MemoryOf<M>,
    want: M::Want,
) -> Result<M::Value, M::Error> {
    #[inline(always)]
    fn run<S: Simd, M: Maker>(
        simd: S,
        document: &Document<'_>,
        maker: &mut M,
        memory: &mut MemoryOf<M>,
        want: M::Want,
    ) -> Result<M::Value, Failure<M::Error>> {
        let reader = Reader::new(simd, document.text, None).with_room(document.room);
        let values = recycled(std::mem::take(&mut memory.values));
        let (failure, looks) = (Failure::None, Looks::default());
        let mut open = Open { reader, maker, memory, values, depth: 0, failure, looks };
        let value = open.document(want);
        if value.is_none() {
            open.maker.fails_at(open.reader.position());
        }
        if open.values.capacity() <= MOST_VALUES {
            open.memory.values = recycled(open.values);
        }
        // The failure is large, so do not even touch it if there is none.
        match value {
            Some(value) => Ok(value),
            None => Err(open.failure),
        }
    }
    if memory.start().is_none() {
        return Err(Error { kind: ErrorKind::NoMemory, position: 0 }.into());
    }
    let result = pick_simd!(level, simd => run(simd, document, maker, memory, want));
    memory.finish();
    result.map_err(|failure| match failure {
        Failure::Json(error) => explain(document.text, error).into(),
        Failure::Maker(error) => error,
        Failure::None => unreachable!(),
    })
}

enum Failure<E> {
    None,
    Json(Error),
    Maker(E),
}

/// Reads one document.
///
/// The functions return `None` if something is wrong, and `failure` says what. This is the
/// smallest result there can be, so it stays in a register.
struct Open<'r, 'a, S: Simd, M: Maker> {
    reader: Reader<'a, S>,
    maker: &'r mut M,
    memory: &'r mut MemoryOf<M>,
    /// The values of all lists and objects that have not ended yet, and which member of an
    /// object they belong to.
    values: Vec<(u32, M::Value)>,
    depth: usize,
    failure: Failure<M::Error>,
    looks: Looks,
}

/// Looking ahead is only quick if it is not done over and over again for the same text.
///
/// If many objects are inside of each other and each of them has to be looked at first, then the
/// innermost ones would be stepped over each time. So once it was too much, it is written down
/// where all lists and objects end.
#[derive(Default)]
struct Looks {
    /// So many bytes have been stepped over.
    bytes: usize,
    /// Where each list and object starts and ends, in the order of the text.
    ends: Vec<(usize, usize)>,
    /// So many bytes have been read in vain, because an object was not what it seemed to be.
    vain: usize,
}

impl Looks {
    /// This is too much, as a multiple of the document.
    const MOST: usize = 8;
    /// The same for what was read in vain. To get there, it takes many objects inside of each other
    /// that all are something else than they seem to be.
    const MOST_VAIN: usize = 64;

    /// The end of the value that starts at this place, if it is a list or an object, and if this is
    /// known.
    fn end(&self, start: usize) -> Option<usize> {
        let at = self.ends.binary_search_by_key(&start, |&(start, _)| start).ok()?;
        Some(self.ends[at].1)
    }

    /// So much of an object was read in vain. Is there time to read it as something else?
    fn has_time(&mut self, text: &[u8], count: usize) -> bool {
        self.vain += count;
        self.vain / Looks::MOST_VAIN <= text.len() + TAIL
    }

    /// Another list or object was stepped over.
    fn note(&mut self, text: &[u8], count: usize) {
        self.bytes += count;
        if self.bytes / Looks::MOST > text.len() && self.ends.is_empty() {
            self.write_down(text);
        }
    }

    #[cold]
    #[inline(never)]
    fn write_down(&mut self, text: &[u8]) {
        let (mut open, mut at) = (Vec::new(), 0);
        while let Some(byte) = text.get(at) {
            match byte {
                b'"' => {
                    at += 1;
                    while text.get(at).is_some_and(|&byte| byte != b'"') {
                        at += 1 + (text[at] == b'\\') as usize;
                    }
                }
                b'[' | b'{' => {
                    open.push(self.ends.len());
                    self.ends.push((at, 0));
                }
                b']' | b'}' => match open.pop() {
                    Some(start) => self.ends[start].1 = at + 1,
                    None => break,
                },
                _ => {}
            }
            at += 1;
        }
        // Those that do not end are not in here.
        self.ends.retain(|&(_, end)| end != 0);
    }
}

/// Looks at an object without reading it.
struct LookAhead<'r, 'a, S: Simd> {
    reader: &'r mut Reader<'a, S>,
    looks: &'r mut Looks,
    /// For names with escapes.
    scratch: &'r mut Vec<u8>,
    /// Where it starts, and where it goes on.
    start: usize,
    at: usize,
}

impl<S: Simd> LookAhead<'_, '_, S> {
    /// Where the next member or item starts, or the end of all of them.
    #[inline(always)]
    fn next(&mut self) -> Option<usize> {
        self.reader.go_to(self.at);
        self.reader.space();
        if self.at != self.start + 1 {
            self.reader.expect(b',').ok()?;
            self.reader.space();
        }
        Some(self.reader.position())
    }

    /// Steps over a value.
    #[inline(always)]
    fn step_over(&mut self, value: usize) -> Option<&[u8]> {
        let text = self.reader.text();
        let is_open = matches!(text.get(value), Some(b'{' | b'['));
        self.at = match if is_open { self.looks.end(value) } else { None } {
            Some(end) => end,
            None => self.reader.place(value)?.after(),
        };
        if is_open {
            self.looks.note(text, self.at - value);
        }
        text.get(value..self.at)
    }

    #[inline(always)]
    fn member_here(&mut self) -> Option<(&[u8], &[u8])> {
        let (text, start) = (self.reader.text(), self.next()?);
        if text.get(start) != Some(&b'"') {
            return None;
        }
        let name = self.reader.place(start)?;
        let value = after_colon(text, name.after())?;
        self.step_over(value)?;
        let value = text.get(value..self.at)?;
        if name.has_escapes() {
            let resolved = resolve(self.reader.simd(), text, start + 1, self.scratch).ok()?;
            return Some((&self.scratch[..resolved.len], value));
        }
        Some((text.get(start + 1..name.after() - 1)?, value))
    }

    #[inline(always)]
    fn item_here(&mut self) -> Option<&[u8]> {
        let (text, start) = (self.reader.text(), self.next()?);
        if matches!(text.get(start), None | Some(b']')) {
            return None;
        }
        self.step_over(start)
    }
}

impl<S: Simd> Ahead for LookAhead<'_, '_, S> {
    fn member(&mut self) -> Option<(&[u8], &[u8])> {
        self.reader.simd().vectorize(
            #[inline(always)]
            || self.member_here(),
        )
    }

    fn item(&mut self) -> Option<&[u8]> {
        self.reader.simd().vectorize(
            #[inline(always)]
            || self.item_here(),
        )
    }

    fn go_into(&mut self, start: usize) -> (usize, usize) {
        (std::mem::replace(&mut self.start, start), std::mem::replace(&mut self.at, start + 1))
    }

    fn go_back(&mut self, (start, at): (usize, usize)) {
        (self.start, self.at) = (start, at);
    }

    fn place(&self) -> usize {
        self.at
    }

    fn is_last(&self) -> bool {
        let rest = self.reader.text().get(self.at..).unwrap_or_default();
        let next = rest.iter().find(|byte| !matches!(byte, b' ' | b'\n' | b'\r' | b'\t'));
        next != Some(&b',')
    }

    fn size(&self) -> usize {
        self.reader.text().len()
    }
}

/// The start of a value.
struct Look<S: Simd> {
    first: u8,
    /// The first eight bytes. The lowest one comes first.
    eight: u64,
    /// The first 32 bytes.
    here: u8x32<S>,
    /// The same without the first one.
    behind: u8x32<S>,
}

impl<S: Simd> Look<S> {
    #[inline(always)]
    fn new(simd: S, window: &[u8; WINDOW], at: usize) -> Self {
        let mut eight = [0; 8];
        eight.copy_from_slice(&window[at..at + 8]);
        Look {
            first: window[at],
            eight: u64::from_le_bytes(eight),
            here: u8x32::from_slice(simd, &window[at..at + 32]),
            behind: u8x32::from_slice(simd, &window[at + 1..at + 33]),
        }
    }
}

/// Makes a string of a part of `text`. It is `foreign` if there is something in it that is
/// not ASCII.
#[inline(always)]
fn make<S: Simd, M: Maker>(
    simd: S,
    maker: &mut M,
    wide: &mut Vec<u8>,
    text: &[u8],
    part: Range<usize>,
    foreign: bool,
) -> Result<M::Value, M::Error> {
    let bytes = text.get(part.clone()).unwrap_or_default();
    if foreign
        && bytes.len() >= M::WIDE
        && pays(simd, bytes)
        && let Some(text) = widen(simd, text, (part.start, part.end), wide)
    {
        return maker.wide(text);
    }
    maker.string(bytes)
}

/// Finds out if a text starts with a number, or with a list of a few numbers. Returns how many
/// there are in that list or 0, and whether these are whole numbers.
fn look_ahead(text: &[u8]) -> Option<(usize, bool)> {
    let is_row = text.first() == Some(&b'[');
    let (mut numbers, mut fractions, mut is_fraction) = (0, 0, false);
    for &byte in text[is_row as usize..].iter().take(200) {
        match byte {
            b'0'..=b'9' | b'-' | b'+' | b' ' | b'\n' | b'\r' | b'\t' => {}
            b'.' | b'e' | b'E' => is_fraction = true,
            b',' | b']' => {
                numbers += 1;
                fractions += is_fraction as usize;
                is_fraction = false;
                if byte == b']' || !is_row {
                    let is_usual = fractions == 0 || fractions == numbers;
                    return is_usual.then_some((if is_row { numbers } else { 0 }, fractions == 0));
                }
            }
            _ => return None,
        }
    }
    None
}

/// A list or an object that has not ended yet, and what is wanted of it.
enum Unfinished<M: Maker> {
    /// Where its items start in `values`.
    List(usize, M::Want),
    /// With the name of the member that came last, and what is wanted of that one.
    Object(M::Object, Option<(M::Name, M::Want)>, M::Want),
}

/// An object that can be one of several things, while it is read as one of them.
struct Choice<M: Maker> {
    start: usize,
    want: M::Want,
    /// What it is read as now.
    now: M::Want,
    /// How many values there were before it.
    count: usize,
    /// What was wrong when it was read for the first time, and where the reader was then.
    first: Option<(Failure<M::Error>, usize)>,
}

/// A list or an object inside of many others.
struct Inside<M: Maker> {
    what: Unfinished<M>,
    /// Where it starts. For the outermost one, only the caller has to know.
    start: usize,
    choice: Option<Box<Choice<M>>>,
}

/// Which values of an object are there after going through it.
#[derive(Clone, Copy, PartialEq)]
enum Read {
    /// Only those that do not always stay the same.
    Changes,
    /// Some of the others as well, because the object started like one with another shape.
    More,
    /// The same, because one of them did not stay the same.
    Missed,
}

/// What to do if a text is another one than expected.
enum Way<V> {
    /// Go on with this step of the same shape.
    Plain(u32),
    /// Go on with this step of another shape.
    Other(u32),
    /// The object has been read in another way.
    Done(Option<V>),
}

/// Takes the value out of a result, or notes the error and returns `None`.
macro_rules! ok {
    ($self:ident, $result:expr) => {
        match $result {
            Ok(value) => value,
            Err(error) => return $self.fail(Failure::Maker(error)),
        }
    };
}

/// The same for the reader's errors.
macro_rules! fine {
    ($self:ident, $result:expr) => {
        match $result {
            Ok(value) => value,
            Err(error) => return $self.fail(Failure::Json(error)),
        }
    };
}

impl<S: Simd, M: Maker> Open<'_, '_, S, M> {
    #[cold]
    #[inline(never)]
    fn fail<T>(&mut self, failure: Failure<M::Error>) -> Option<T> {
        self.failure = failure;
        None
    }

    #[cold]
    #[inline(never)]
    fn error<T>(&mut self, kind: ErrorKind) -> Option<T> {
        let error = self.reader.error(kind);
        self.fail(Failure::Json(error))
    }

    #[cold]
    #[inline(never)]
    fn unexpected<T>(&mut self) -> Option<T> {
        let error = self.reader.unexpected();
        self.fail(Failure::Json(error))
    }

    /// Like the `document` of the reader, this starts the code for one kind of processor.
    #[inline(always)]
    fn document(&mut self, want: M::Want) -> Option<M::Value> {
        self.reader.simd().vectorize(
            #[inline(always)]
            || self.document_here(want),
        )
    }

    #[inline(always)]
    fn document_here(&mut self, want: M::Want) -> Option<M::Value> {
        if self.reader.text().len() > TAIL {
            self.reader.start();
        }
        self.reader.space();
        let spot = root(self.maker.purpose());
        let value = self.next_value(spot, &mut { Luck::NEW }, want)?;
        self.reader.space();
        if self.reader.left() != 0 {
            return self.error(ErrorKind::TrailingText);
        }
        // All text is UTF-8: that in strings, or making one of them would have failed, and there
        // is nothing between them that is not JSON.
        Some(value)
    }

    /// Adds a value to those of all lists and objects that have not ended yet.
    #[inline(always)]
    fn add(&mut self, slot: u32, value: M::Value) -> Option<()> {
        if self.values.len() == self.values.capacity() {
            self.more_room()?;
        }
        self.values.push((slot, value));
        Some(())
    }

    #[cold]
    #[inline(never)]
    fn more_room(&mut self) -> Option<()> {
        // This is at least twice as much as before.
        match self.values.try_reserve(64) {
            Ok(()) => Some(()),
            Err(_) => self.error(ErrorKind::NoMemory),
        }
    }

    /// Reads the value that starts right here.
    #[inline(always)]
    fn next_value(&mut self, spot: u32, luck: &mut Luck, want: M::Want) -> Option<M::Value> {
        let pos = self.reader.position();
        let Some(window) = self.reader.window(pos) else {
            return self.unexpected();
        };
        let look = Look::new(self.reader.simd(), window, 0);
        self.value(look, pos, spot, luck, want)
    }

    /// Reads the value that starts at `pos`, and goes on after it.
    #[inline(always)]
    fn value(
        &mut self,
        look: Look<S>,
        pos: usize,
        spot: u32,
        luck: &mut Luck,
        want: M::Want,
    ) -> Option<M::Value> {
        let second = (look.eight >> 8) as u8;
        match look.first {
            b'"' => {
                let quote = bits(look.behind.simd_eq(b'"'));
                let other = scan::specials(self.reader.simd(), look.behind);
                let start = pos + 1;
                // Is there anything special before the quote?
                if other & (quote ^ quote.wrapping_sub(1)) != 0 {
                    return self.escaped_string(start, want);
                }
                if quote == 0 {
                    return self.long_string(start, want);
                }
                let len = quote.trailing_zeros() as usize;
                self.reader.go_to(start + len + 1);
                if !self.maker.uses(want) {
                    let foreign = bits(look.behind.simd_ge(0x80));
                    return self.unused_string(start, start + len, foreign << (31 - len) << 1 != 0);
                }
                if len > 0 && luck.looks() {
                    return self.short_string(look.behind, start, len, luck, want);
                }
                let text = self.reader.bytes(start, start + len).unwrap_or_default();
                let string = ok!(self, self.maker.string(text));
                Some(ok!(self, self.maker.text(string, want)))
            }
            b'{' => {
                let want = self.opens(pos, want, true)?;
                if M::CHOOSES && self.maker.is_open(want) {
                    return self.open_object(pos, spot, want);
                }
                if second == b'}' {
                    self.reader.go_to(pos + 2);
                    return Some(ok!(self, self.maker.empty(want)));
                }
                self.reader.go_to(pos + 1);
                self.object(spot, want)
            }
            b'[' => {
                let want = self.opens(pos, want, false)?;
                if M::CHOOSES && self.maker.needs_text(want, false) {
                    return self.of_others(pos, spot, want, false);
                }
                if let Some(pack) = self.maker.packs(want)
                    && let Some(array) = self.array(pos, pack, want)?
                {
                    return Some(array);
                }
                if second == b']' {
                    self.reader.go_to(pos + 2);
                    return Some(ok!(self, self.maker.list(std::iter::empty(), want)));
                }
                self.reader.go_to(pos + 1);
                self.list(spot, want)
            }
            first if first > b'9' => self.word(look.eight, pos, want),
            _ => {
                let length = scan::scalar_ends(self.reader.simd(), look.here).trailing_zeros();
                if length == 0 || length > 31 {
                    return self.long_number(pos, want);
                }
                let place = Place::scalar(pos, pos + length as usize);
                self.reader.go_to(place.after());
                let marks = look.here.simd_eq(b'.') | (look.here | 0x20).simd_eq(b'e');
                let is_whole = bits(marks) & ((1 << length) - 1) == 0;
                self.number(place, is_whole, want)
            }
        }
    }

    /// Reads all numbers of a list at once. There is nothing if that is not possible.
    #[inline(never)]
    fn array(&mut self, pos: usize, pack: Pack, want: M::Want) -> Option<Option<M::Value>> {
        self.reader.go_to(pos);
        match read_array(&mut self.reader, pack) {
            Some((numbers, shape)) => {
                Some(Some(ok!(self, self.maker.array(numbers, &shape, want))))
            }
            None => Some(None),
        }
    }

    /// A list or an object starts at `pos`. Asks what is wanted of it.
    #[inline(always)]
    fn opens(&mut self, pos: usize, want: M::Want, is_object: bool) -> Option<M::Want> {
        match self.maker.opens(want, is_object) {
            Ok(want) => Some(want),
            Err(error) => {
                self.reader.go_to(pos);
                self.fail(Failure::Maker(error))
            }
        }
    }

    /// Reads an object that the maker has to look at first: it can be one of several things, or
    /// somebody else makes it of its text.
    #[inline(never)]
    fn open_object(&mut self, pos: usize, spot: u32, want: M::Want) -> Option<M::Value> {
        let depth = self.depth;
        let mut choice = self.first_choice(pos, want)?;
        loop {
            let value = if self.maker.needs_text(choice.now, true) {
                self.of_others(pos, spot, choice.now, true)
            } else {
                self.reader.go_to(pos + 1);
                self.object(spot, choice.now)
            };
            if let Some(value) = value
                && self.is_confirmed(&choice)
            {
                return Some(value);
            }
            self.other_choice(&mut choice)?;
            self.depth = depth;
        }
    }

    /// Finds out what the object at `start` is.
    #[inline(always)]
    fn first_choice(&mut self, start: usize, want: M::Want) -> Option<Choice<M>> {
        let now = match self.maker.known(start, want) {
            Some(now) => now,
            None => ok!(self, self.choose(start, want, None)),
        };
        Some(Choice { start, want, now, count: self.values.len(), first: None })
    }

    /// An object is over. Does it stay what it was read as?
    #[inline(always)]
    fn is_confirmed(&mut self, choice: &Choice<M>) -> bool {
        !self.maker.has_news() || self.confirm(choice).is_some()
    }

    #[cold]
    #[inline(never)]
    fn confirm(&mut self, choice: &Choice<M>) -> Option<()> {
        let &Choice { start, want, now, .. } = choice;
        let confirm = |maker: &mut M, ahead: &mut dyn Ahead| maker.confirm(start, want, now, ahead);
        match self.look_at(start, confirm) {
            Ok(()) => Some(()),
            Err(error) => self.fail(Failure::Maker(error)),
        }
    }

    /// An object is not what it was read as. If it can be something else, everything is as it was
    /// before it.
    #[cold]
    #[inline(never)]
    fn other_choice(&mut self, choice: &mut Choice<M>) -> Option<()> {
        match &self.failure {
            Failure::Maker(error) if self.maker.is_unfit(error) => {}
            // This would be the same for all of them.
            _ => return None,
        }
        let place = self.reader.position();
        let mut last = Some((std::mem::replace(&mut self.failure, Failure::None), place));
        let has_time = self.maker.is_sure(choice.start, choice.want)
            || {
                // This counts once, however many things it can be, because their number does not come
                // from the document. But what is inside of many others can be read again for each of
                // them.
                let count =
                    if choice.first.is_none() { place.saturating_sub(choice.start) } else { 0 };
                let is_vague = |last: &Option<(Failure<M::Error>, usize)>| matches!(last, Some((Failure::Maker(error), _)) if self.maker.is_vague(error));
                if choice.first.is_none() || is_vague(&choice.first) && !is_vague(&last) {
                    choice.first = last.take();
                }
                self.looks.has_time(self.reader.text(), count)
            };
        let next = self.choose(choice.start, choice.want, Some(choice.now)).ok();
        if let Some(now) = next.filter(|_| has_time) {
            choice.now = now;
            self.values.truncate(choice.count);
            return Some(());
        }
        // Nothing is left, or there is no time for it. What was tried first came closest.
        let (mut failure, place) = choice.first.take().or(last)?;
        if next.is_some()
            && let Failure::Maker(error) = failure
        {
            failure = Failure::Maker(self.maker.gives_up(error));
        }
        self.reader.go_to(place);
        self.fail(failure)
    }

    /// Somebody else makes the list or object at `pos` of its text. So this only goes over it.
    #[inline(never)]
    fn of_others(
        &mut self,
        pos: usize,
        spot: u32,
        want: M::Want,
        is_object: bool,
    ) -> Option<M::Value> {
        self.reader.go_to(pos + 1);
        if is_object {
            self.object(spot, want)?
        } else {
            self.list(spot, want)?
        };
        let place = pos..self.reader.position();
        Some(ok!(self, self.of_text(place, want, is_object)))
    }

    #[inline(never)]
    fn of_text(
        &mut self,
        place: Range<usize>,
        want: M::Want,
        is_object: bool,
    ) -> Result<M::Value, M::Error> {
        self.look_at(place.start, |maker, ahead| {
            maker.of_text(place.clone(), want, is_object, ahead)
        })
    }

    /// Lets the maker look at the object at `pos`.
    #[inline(never)]
    fn choose(
        &mut self,
        pos: usize,
        want: M::Want,
        failed: Option<M::Want>,
    ) -> Result<M::Want, M::Error> {
        self.reader.go_to(pos);
        self.look_at(pos, |maker, ahead| maker.choose(pos, want, failed, ahead))
    }

    /// The same for a member of this object, if it depends on the others what is wanted of it.
    #[cold]
    #[inline(never)]
    fn decide(&mut self, pos: usize, object: M::Want, member: M::Want) -> Option<M::Want> {
        let decide =
            |maker: &mut M, ahead: &mut dyn Ahead| maker.decide(pos, object, member, ahead);
        Some(ok!(self, self.look_at(pos, decide)))
    }

    #[inline(always)]
    fn look_at<T>(&mut self, pos: usize, ask: impl FnOnce(&mut M, &mut dyn Ahead) -> T) -> T {
        let place = self.reader.position();
        self.reader.simd().vectorize(
            #[inline(always)]
            || {
                let mut ahead = LookAhead {
                    reader: &mut self.reader,
                    looks: &mut self.looks,
                    scratch: &mut self.memory.scratch,
                    start: pos,
                    at: pos + 1,
                };
                let answer = ask(self.maker, &mut ahead);
                self.reader.go_to(place);
                answer
            },
        )
    }

    /// A string that nobody uses. It only has to be UTF-8, and this is only in question if it is
    /// `foreign`.
    #[inline(always)]
    fn unused_string(&mut self, start: usize, end: usize, foreign: bool) -> Option<M::Value> {
        if foreign {
            self.check_utf8(start, end)?;
        }
        Some(self.maker.nothing())
    }

    #[inline(never)]
    fn check_utf8(&mut self, start: usize, end: usize) -> Option<()> {
        let text = self.reader.bytes(start, end).unwrap_or_default();
        match simdutf8::basic::from_utf8(text) {
            Ok(_) => Some(()),
            Err(_) => self.error(ErrorKind::NotUtf8),
        }
    }

    /// Strings with up to 31 bytes. The same one may have been there a moment ago.
    #[inline(always)]
    fn short_string(
        &mut self,
        behind: u8x32<S>,
        start: usize,
        len: usize,
        luck: &mut Luck,
        want: M::Want,
    ) -> Option<M::Value> {
        let text = self.reader.bytes(start, start + len).unwrap_or_default();
        let recent = &mut self.memory.strings[hash(text) as usize % STRINGS];
        let known = u8x32::load_array_ref(self.reader.simd(), &recent.text);
        // The quote is a part of the text here, so the length has to be the same as well.
        let same = bits(known.simd_eq(behind));
        if let Some(string) = &recent.string
            && same.trailing_ones() as usize > len
        {
            luck.found(true);
            let string = self.maker.again(string);
            return Some(ok!(self, self.maker.text(string, want)));
        }
        luck.found(false);
        let string = ok!(self, self.maker.string(text));
        recent.text = [0; 32];
        recent.text[..text.len()].copy_from_slice(text);
        recent.text[len % 32] = b'"';
        recent.string = Some(self.maker.keep(&string));
        Some(ok!(self, self.maker.text(string, want)))
    }

    #[inline(always)]
    fn number(&mut self, place: Place, is_whole: bool, want: M::Want) -> Option<M::Value> {
        if self.maker.is_exact(want) {
            return self.exact_number(place, want);
        }
        if !is_whole {
            let number = fine!(self, f64::convert_json(&mut self.reader, place));
            return Some(ok!(self, self.maker.float(number, want)));
        }
        match i64::convert_json(&mut self.reader, place) {
            Ok(number) => Some(ok!(self, self.maker.whole(number, want))),
            Err(error) => self.large_number(place, error, want),
        }
    }

    /// A number whose digits all count.
    #[inline(never)]
    fn exact_number(&mut self, place: Place, want: M::Want) -> Option<M::Value> {
        self.reader.simd().vectorize(
            #[inline(always)]
            || self.exact_number_here(place, want),
        )
    }

    #[inline(always)]
    fn exact_number_here(&mut self, place: Place, want: M::Want) -> Option<M::Value> {
        // This only makes sure that it is one. It can be too large for a float.
        let float = f64::convert_json(&mut self.reader, place);
        if !matches!(float, Err(Error { kind: ErrorKind::OutOfRange, .. })) {
            fine!(self, float);
        }
        let digits = self.reader.scalar(place).and_then(|(_, text)| str::from_utf8(text).ok());
        Some(ok!(self, self.maker.digits(digits.unwrap_or_default(), want)))
    }

    /// Whole numbers that do not fit into 64 bits.
    #[cold]
    #[inline(never)]
    fn large_number(&mut self, place: Place, error: Error, want: M::Want) -> Option<M::Value> {
        let digits = self.reader.scalar(place).and_then(|(_, text)| str::from_utf8(text).ok());
        match digits {
            Some(digits) if error.kind == ErrorKind::OutOfRange => {
                Some(ok!(self, self.maker.large(digits, want)))
            }
            _ => self.fail(Failure::Json(error)),
        }
    }

    /// Numbers with more than 31 characters, and everything that is no value at all.
    #[cold]
    #[inline(never)]
    fn long_number(&mut self, pos: usize, want: M::Want) -> Option<M::Value> {
        self.reader.simd().vectorize(
            #[inline(always)]
            || self.long_number_here(pos, want),
        )
    }

    #[inline(always)]
    fn long_number_here(&mut self, pos: usize, want: M::Want) -> Option<M::Value> {
        self.reader.go_to(pos);
        let place = fine!(self, self.reader.plain_value());
        let is_mark = |byte: &u8| matches!(byte, b'.' | b'e' | b'E');
        let is_whole = self.reader.scalar(place).is_some_and(|(_, text)| !text.iter().any(is_mark));
        self.number(place, is_whole, want)
    }

    /// Reads `null`, `true` or `false`. If there is something else right after it, this comes
    /// out when the next comma or bracket is not there.
    #[inline(always)]
    fn word(&mut self, eight: u64, pos: usize, want: M::Want) -> Option<M::Value> {
        const NULL: u32 = u32::from_le_bytes(*b"null");
        const TRUE: u32 = u32::from_le_bytes(*b"true");
        const FALSE: u64 = u64::from_le_bytes(*b"false\0\0\0");
        // Comparing takes no time if it comes out as expected. Looking for the end would.
        if eight as u32 == NULL {
            self.reader.go_to(pos + 4);
            Some(ok!(self, self.maker.null(want)))
        } else if eight as u32 == TRUE {
            self.reader.go_to(pos + 4);
            Some(ok!(self, self.maker.boolean(true, want)))
        } else if eight << 24 == FALSE << 24 {
            self.reader.go_to(pos + 5);
            Some(ok!(self, self.maker.boolean(false, want)))
        } else {
            self.long_number(pos, want)
        }
    }

    /// Strings with more than 31 bytes.
    #[inline(never)]
    fn long_string(&mut self, start: usize, want: M::Want) -> Option<M::Value> {
        self.reader.simd().vectorize(
            #[inline(always)]
            || self.long_string_here(start, want),
        )
    }

    #[inline(always)]
    fn long_string_here(&mut self, start: usize, want: M::Want) -> Option<M::Value> {
        let text = self.reader.text();
        match scan::plain_end(self.reader.simd(), text, start) {
            Ok(Some((end, foreign))) => {
                self.reader.go_to(end + 1);
                if !self.maker.uses(want) {
                    return self.unused_string(start, end, foreign);
                }
                let wide = &mut self.memory.wide;
                let string = ok!(
                    self,
                    make(self.reader.simd(), self.maker, wide, text, start..end, foreign)
                );
                Some(ok!(self, self.maker.text(string, want)))
            }
            Ok(None) => self.escaped_string(start, want),
            Err(error) => self.scan_error(error),
        }
    }

    /// Strings with escapes.
    #[inline(never)]
    fn escaped_string(&mut self, start: usize, want: M::Want) -> Option<M::Value> {
        self.reader.simd().vectorize(
            #[inline(always)]
            || self.escaped_string_here(start, want),
        )
    }

    #[inline(always)]
    fn escaped_string_here(&mut self, start: usize, want: M::Want) -> Option<M::Value> {
        let Memory { scratch, wide, .. } = &mut *self.memory;
        match resolve(self.reader.simd(), self.reader.text(), start, scratch) {
            Ok(Resolved { end, len, foreign }) => {
                self.reader.go_to(end + 1);
                if !self.maker.uses(want) {
                    return self.unused_string(start, end, foreign);
                }
                let string =
                    ok!(self, make(self.reader.simd(), self.maker, wide, scratch, 0..len, foreign));
                Some(ok!(self, self.maker.text(string, want)))
            }
            Err(error) => self.scan_error(error),
        }
    }

    #[cold]
    #[inline(never)]
    fn scan_error<T>(&mut self, error: ScanError) -> Option<T> {
        let error = self.reader.scan_error(error);
        self.fail(Failure::Json(error))
    }

    /// Reads a list. The bracket before it is behind us.
    #[inline(never)]
    fn list(&mut self, spot: u32, want: M::Want) -> Option<M::Value> {
        self.reader.simd().vectorize(
            #[inline(always)]
            || self.list_here(items(spot), want),
        )
    }

    #[inline(always)]
    fn list_here(&mut self, items: u32, want: M::Want) -> Option<M::Value> {
        self.reader.space();
        if self.reader.takes(b']') {
            return Some(ok!(self, self.maker.list(std::iter::empty(), want)));
        }
        let base = self.values.len();
        if self.depth == STEEP {
            return self.steep(Unfinished::List(base, want));
        }
        self.depth += 1;
        let Spot { luck: mut strings, length, .. } = self.memory.spots[items as usize];
        let mut luck = rows::Luck::new(length);
        let are_alike = self.maker.are_alike(want);
        let mut item = self.item(want, 0)?;
        // Many numbers at once come without their digits.
        let at_once = are_alike && !self.maker.is_exact(item);
        loop {
            let value = self.next_value(items, &mut strings, item)?;
            self.add(0, value)?;
            self.reader.space();
            if !self.reader.takes(b',') {
                fine!(self, self.reader.expect(b']'));
                break;
            }
            self.reader.space();
            let count = self.values.len() - base;
            if at_once && luck.tries(count) {
                self.numbers(item)?;
                // After them, there can be more space than usual.
                self.reader.space();
                luck.note(count, self.values.len() - base);
            }
            if !are_alike {
                item = self.item(want, count)?;
            }
        }
        self.depth -= 1;
        let spot = &mut self.memory.spots[items as usize];
        (spot.luck, spot.length) = (strings, self.values.len() - base);
        let values = self.values.drain(base..).map(|(_, value)| value);
        Some(ok!(self, self.maker.list(values, want)))
    }

    /// What is wanted of the item that starts right here.
    #[inline(always)]
    fn item(&mut self, list: M::Want, index: usize) -> Option<M::Want> {
        Some(ok!(self, self.maker.item(list, index)))
    }

    /// If the next items of a list are numbers, or rows with a few of them, reads as many as
    /// there are at once.
    #[inline(never)]
    fn numbers(&mut self, item: M::Want) -> Option<()> {
        let Some(simd) = best(self.reader.simd()) else {
            return Some(());
        };
        let (text, start) = (self.reader.text(), self.reader.position());
        let Some((in_row, is_whole)) = look_ahead(&text[start..]) else {
            return Some(());
        };
        let (maker, values) = (&mut *self.maker, &mut self.values);
        let count = values.len();
        let (mut failure, mut is_unusual) = (Failure::None, false);
        // Adds what comes out of `make` to the list.
        macro_rules! rows {
            ($type:ty, $read:ident, |$row:ident: $n:literal| $make:expr) => {
                <$type as Many>::$read(simd, text, start, &mut |numbers| {
                    let rows = numbers.as_chunks::<$n>().0;
                    if values.try_reserve(rows.len()).is_err() {
                        let error = Error { kind: ErrorKind::NoMemory, position: start };
                        failure = Failure::Json(error);
                        return false;
                    }
                    rows.iter().all(|$row| match $make {
                        Ok(value) => {
                            values.push((0, value));
                            true
                        }
                        Err(_) => {
                            is_unusual = true;
                            false
                        }
                    })
                })
            };
        }
        let end = match (in_row, is_whole) {
            (0, true) => rows!(i64, flat, |row: 1| maker.whole(row[0], item)),
            (0, false) => rows!(Fraction, flat, |row: 1| maker.float(row[0].0, item)),
            (2, true) => rows!(i64, twos, |row: 2| maker.wholes(*row, item)),
            (2, false) => rows!(Fraction, twos, |row: 2| maker.floats([row[0].0, row[1].0], item)),
            (3, true) => rows!(i64, threes, |row: 3| maker.wholes(*row, item)),
            (3, false) => {
                rows!(Fraction, threes, |row: 3| {
                    maker.floats([row[0].0, row[1].0, row[2].0], item)
                })
            }
            (4, true) => rows!(i64, fours, |row: 4| maker.wholes(*row, item)),
            (4, false) => {
                rows!(Fraction, fours, |row: 4| {
                    maker.floats([row[0].0, row[1].0, row[2].0, row[3].0], item)
                })
            }
            _ => None,
        };
        if is_unusual {
            // Read them one after the other. If one of them is really wrong, it is clear then
            // where that one is.
            self.values.truncate(count);
            return Some(());
        }
        if !matches!(failure, Failure::None) {
            return self.fail(failure);
        }
        if let Some(end) = end {
            self.reader.go_to(end);
        }
        Some(())
    }

    /// Reads an object. The bracket before it is behind us.
    #[inline(never)]
    fn object(&mut self, spot: u32, want: M::Want) -> Option<M::Value> {
        self.reader.simd().vectorize(
            #[inline(always)]
            || self.object_here(spot, want),
        )
    }

    #[inline(always)]
    fn object_here(&mut self, mut spot: u32, want: M::Want) -> Option<M::Value> {
        if self.depth == STEEP {
            let object = ok!(self, self.maker.object(want));
            return self.steep(Unfinished::Object(object, None, want));
        }
        if self.memory.spots[spot as usize].want != want {
            spot = self.memory.other_spot(spot, want);
        }
        self.depth += 1;
        let value = self.walk(spot, want)?;
        self.depth -= 1;
        Some(value)
    }

    /// Reads a list or an object that is inside of many others. The bracket before it is
    /// behind us.
    ///
    /// Nobody knows how much room is left on the stack, and running out of it would be the end
    /// of the whole program. So this never calls itself. It keeps a list of everything that has
    /// not ended yet. That is slower, but hardly any document is as deep as this.
    #[cold]
    #[inline(never)]
    fn steep(&mut self, first: Unfinished<M>) -> Option<M::Value> {
        self.reader.simd().vectorize(
            #[inline(always)]
            || self.steep_here(first),
        )
    }

    #[inline(always)]
    fn steep_here(&mut self, first: Unfinished<M>) -> Option<M::Value> {
        // From the outside to the inside.
        let start = self.reader.position() - 1;
        let mut all = vec![Inside { what: first, start, choice: None }];
        loop {
            match self.step(&mut all) {
                Some(None) => {}
                Some(value) => return value,
                None => self.step_back(&mut all)?,
            }
        }
    }

    /// Reads the next value in the innermost one of them, or goes to its end. Returns the value of
    /// the outermost one if this was the end of all.
    #[inline(always)]
    fn step(&mut self, all: &mut Vec<Inside<M>>) -> Option<Option<M::Value>> {
        let value = if let Some(want) = self.goes_on(all.last_mut()?)? {
            let start = self.reader.position();
            let next = match self.reader.text().get(start) {
                Some(b'[') => {
                    let want = self.opens(start, want, false)?;
                    let what = Unfinished::List(self.values.len(), want);
                    Some(Inside { what, start, choice: None })
                }
                Some(b'{') => {
                    let mut want = self.opens(start, want, true)?;
                    let mut choice = None;
                    if M::CHOOSES && self.maker.is_open(want) {
                        let first = choice.insert(Box::new(self.first_choice(start, want)?));
                        want = first.now;
                    }
                    let object = ok!(self, self.maker.object(want));
                    Some(Inside { what: Unfinished::Object(object, None, want), start, choice })
                }
                _ => None,
            };
            if let Some(next) = next {
                if STEEP + all.len() == DEEPEST {
                    return self.error(ErrorKind::TooDeep);
                }
                self.reader.go_to(start + 1);
                all.push(next);
                return Some(None);
            }
            self.next_value(ROOT, &mut { Luck::NEW }, want)?
        } else {
            self.step_out(all)?
        };
        match all.last_mut().map(|inner| &mut inner.what) {
            Some(Unfinished::Object(object, Some((name, member)), _)) => {
                if self.maker.uses(*member) {
                    ok!(self, self.maker.set(object, name, value, *member));
                }
            }
            Some(_) => self.add(0, value)?,
            None => return Some(Some(value)),
        }
        Some(None)
    }

    /// The innermost one of them ends here.
    #[inline(always)]
    fn step_out(&mut self, all: &mut Vec<Inside<M>>) -> Option<M::Value> {
        let Inside { what, start, choice } = all.pop()?;
        let (value, want, is_object) = match what {
            Unfinished::List(base, want) => {
                let items = self.values.drain(base..).map(|(_, value)| value);
                (self.maker.list(items, want), want, false)
            }
            Unfinished::Object(_, None, want) => (self.maker.empty(want), want, true),
            Unfinished::Object(object, _, want) => (self.maker.finish(object, want), want, true),
        };
        let value = match value {
            Ok(_) if M::CHOOSES && !all.is_empty() && self.maker.needs_text(want, is_object) => {
                self.of_text(start..self.reader.position(), want, is_object)
            }
            value => value,
        };
        let is_fine = match &value {
            Ok(_) => choice.as_ref().is_none_or(|choice| self.is_confirmed(choice)),
            Err(_) => false,
        };
        if !is_fine && choice.is_some() {
            // It still can be something else.
            all.push(Inside { what: Unfinished::List(self.values.len(), want), start, choice });
        }
        let value = ok!(self, value);
        is_fine.then_some(value)
    }

    /// Something is wrong. Goes back to the last object that can be something else.
    #[cold]
    #[inline(never)]
    fn step_back(&mut self, all: &mut Vec<Inside<M>>) -> Option<()> {
        while let Some(mut inner) = all.pop() {
            if let Some(choice) = &mut inner.choice
                && self.other_choice(choice).is_some()
            {
                let (start, want) = (choice.start, choice.now);
                self.reader.go_to(start + 1);
                inner.what = Unfinished::Object(ok!(self, self.maker.object(want)), None, want);
                all.push(inner);
                return Some(());
            }
        }
        None
    }

    /// Goes to the next value in a list or an object. Returns what is wanted of it, or nothing if
    /// there is none.
    #[inline(always)]
    fn goes_on(&mut self, inner: &mut Inside<M>) -> Option<Option<M::Want>> {
        let (is_new, end) = match &inner.what {
            Unfinished::List(base, _) => (self.values.len() == *base, b']'),
            Unfinished::Object(_, name, _) => (name.is_none(), b'}'),
        };
        self.reader.space();
        if self.reader.takes(end) {
            return Some(None);
        }
        if !is_new {
            fine!(self, self.reader.expect(b','));
            self.reader.space();
        }
        let (last, object) = match &mut inner.what {
            Unfinished::List(base, want) => {
                return self.item(*want, self.values.len() - *base).map(Some);
            }
            Unfinished::Object(_, last, want) => (last, *want),
        };
        let (start, end, escapes) = self.name()?;
        let want = self.wanted(inner.start, object, start, end, escapes)?;
        let name = if escapes {
            let scratch = &mut self.memory.scratch;
            match resolve(self.reader.simd(), self.reader.text(), start, scratch) {
                Ok(resolved) => &scratch[..resolved.len],
                Err(error) => return self.scan_error(error),
            }
        } else {
            self.reader.bytes(start, end).unwrap_or_default()
        };
        *last = Some((ok!(self, self.maker.name(name, false, want)), want));
        Some(Some(want))
    }

    /// Goes through an object of a known shape.
    #[inline(always)]
    fn walk(&mut self, spot: u32, want: M::Want) -> Option<M::Value> {
        let simd = self.reader.simd();
        let (start, base) = (self.reader.position(), self.values.len());
        // Where the text of the next step belongs.
        let mut pos = start;
        let mut at = self.memory.spots[spot as usize].step;
        let mut read = Read::Changes;
        loop {
            let look = 'same: {
                let Some(step) = self.memory.steps.get(at as usize) else {
                    return self.other_object(spot, start, base, None, want);
                };
                let mut here = pos;
                let more = &self.memory.more;
                if step.chunks != 0
                    && !self.reader.same_chunks(&mut here, more, step.more, step.chunks)
                {
                    break 'same None;
                }
                let Some(window) = self.reader.window(here) else {
                    break 'same None;
                };
                let text = u8x32::from_slice(simd, &window[..CHUNK]);
                let same = text.simd_eq(u8x32::load_array_ref(simd, &step.text));
                if bits(same) | step.spare != u32::MAX {
                    break 'same None;
                }
                let len = step.len as usize % 64;
                here += len;
                if step.ends {
                    self.reader.go_to(here);
                    return self.finish(step.next, spot, start, base, read, want);
                }
                let look = Look::new(simd, window, len);
                // The value itself has to come next, not more space.
                (look.first > b' ').then_some((look, here, *step))
            };
            let Some((look, here, step)) = look else {
                match self.differ(spot, start, base, at, pos, want) {
                    Way::Plain(step) => (at, read) = (step, Read::Missed),
                    Way::Other(step) => (at, read) = (step, Read::More),
                    Way::Done(value) => return value,
                }
                continue;
            };
            let mut luck = step.luck;
            let value = self.value(look, here, step.spot, &mut luck, step.want)?;
            if luck != step.luck {
                self.memory.steps[at as usize].luck = luck;
            }
            if self.maker.uses(step.want) {
                self.add(step.slot as u32, value)?;
            }
            pos = self.reader.position();
            at = step.next;
        }
    }

    /// Makes an object whose members have all been read.
    #[inline(always)]
    fn finish(
        &mut self,
        shape: u32,
        spot: u32,
        start: usize,
        base: usize,
        read: Read,
        want: M::Want,
    ) -> Option<M::Value> {
        let known = &mut self.memory.shapes[shape as usize];
        known.uses += 1;
        if M::AT_ONCE
            && read == Read::Changes
            && let Some(model) = &known.model
        {
            let values = self.values.get(base..).unwrap_or_default();
            let value = ok!(self, self.maker.at_once(model, values, want));
            self.values.truncate(base);
            return Some(value);
        }
        let mut object = ok!(
            self,
            match &known.model {
                Some(model) => self.maker.copy(model),
                None => self.maker.object(want),
            }
        );
        for (slot, value) in self.values.drain(base..) {
            let Known { name, want, .. } = &known.names[slot as usize];
            if let Err(error) = self.maker.replace(&mut object, name, value, *want) {
                self.failure = Failure::Maker(error);
                return None;
            }
        }
        if read == Read::Missed || known.looks > 0 {
            self.review(shape, spot, start, &object, want);
        }
        Some(ok!(self, self.maker.finish(object, want)))
    }

    /// The text at `pos` is another one than that of step `at`.
    #[inline(never)]
    fn differ(
        &mut self,
        spot: u32,
        start: usize,
        base: usize,
        at: u32,
        pos: usize,
        want: M::Want,
    ) -> Way<M::Value> {
        let Owner { plain, shape } = self.memory.owners[at as usize];
        let slot = self.memory.steps[at as usize].slot;
        if plain != at {
            // Some value is not the same as always. Take the members one by one.
            return Way::Plain(plain);
        }
        // Another member comes here. Is there a shape with this one after the same others?
        let known = &self.memory.shapes[shape as usize];
        let is_like_it = |&other: &u32| {
            let another = &self.memory.shapes[other as usize];
            other != shape
                && another.nodes.get(slot as usize) == Some(&known.nodes[slot as usize])
                && self.is_next(another.plain + slot as u32, pos)
        };
        let other = self.memory.shapes_at(spot).find(is_like_it);
        if let Some(other) = other {
            let next = self.memory.shapes[other as usize].plain + slot as u32;
            self.memory.prefer(spot, other);
            return match self.fill(shape, slot as u32, Some(other), base) {
                Some(()) => Way::Other(next),
                None => Way::Done(None),
            };
        }
        Way::Done(self.other_object(spot, start, base, Some((shape, slot as u32, pos)), want))
    }

    /// Is this the text of step `at`?
    fn is_next(&self, at: u32, pos: usize) -> bool {
        let step = &self.memory.steps[at as usize];
        let end = pos + step.chunks as usize * CHUNK;
        let after = end + step.len as usize;
        let more = &self.memory.more[step.more as usize..][..step.chunks as usize];
        self.reader.bytes(end, after) == Some(&step.text[..step.len as usize])
            && self.reader.bytes(pos, end) == Some(more.as_flattened())
            // Not if there is more space before the value. That is another text.
            && (step.ends || self.reader.bytes(after, after + 1).is_some_and(|b| b[0] > b' '))
    }

    /// Adds the values that have been left out because they always are the same, for the
    /// first `count` members of an object. Only those that differ are needed if the object
    /// turns out to have the shape `other`.
    fn fill(&mut self, shape: u32, count: u32, other: Option<u32>, base: usize) -> Option<()> {
        if self.values.try_reserve(count as usize).is_err() {
            return self.error(ErrorKind::NoMemory);
        }
        let known = &self.memory.shapes[shape as usize];
        let Some(model) = &known.model else {
            return Some(());
        };
        if known.same.iter().take(count as usize).all(|same| same.is_none()) {
            return Some(());
        }
        let other = other.map(|other| &self.memory.shapes[other as usize]);
        let is_there = |i: usize| match other {
            // Without a model, all values have to be read.
            Some(other) => other.model.is_some() && other.same[i] == known.same[i],
            None => false,
        };
        let read: Vec<_> = self.values.drain(base..).collect();
        let mut read = read.into_iter().peekable();
        for slot in 0..count {
            let i = slot as usize;
            let Known { name, want, .. } = &known.names[i];
            if let Some(value) = read.next_if(|(at, _)| *at == slot) {
                self.values.push(value);
            } else if !is_there(i) && self.maker.uses(*want) {
                let value = self.maker.look_up(model, name, *want);
                self.values.push((slot, value.expect("the model has all members")));
            }
        }
        Some(())
    }

    /// Reads an object one member after the other. The first ones have been read already if
    /// it was like some known shape up to there.
    #[inline(never)]
    fn other_object(
        &mut self,
        spot: u32,
        start: usize,
        base: usize,
        known: Option<(u32, u32, usize)>,
        want: M::Want,
    ) -> Option<M::Value> {
        self.reader.simd().vectorize(
            #[inline(always)]
            || self.other_object_here(spot, start, base, known, want),
        )
    }

    #[inline(always)]
    fn other_object_here(
        &mut self,
        spot: u32,
        start: usize,
        base: usize,
        known: Option<(u32, u32, usize)>,
        want: M::Want,
    ) -> Option<M::Value> {
        let mut object = ok!(self, self.maker.object(want));
        // This tells objects with other names apart, or the same ones in another order.
        let mut order = 0;
        let mix = |order: u64, hash: u64| (order ^ hash).wrapping_mul(FACTORS[0]).rotate_left(29);
        let (mut count, mut used, mut nested) = (0, 0, 0);
        self.reader.go_to(start);
        if let Some((shape, members, pos)) = known {
            self.fill(shape, members, None, base)?;
            let names = &self.memory.shapes[shape as usize].names;
            count = members as usize;
            order = names[..count].iter().fold(order, |order, name| mix(order, name.hash));
            for (slot, value) in self.values.drain(base..) {
                let Known { name, want, .. } = &names[slot as usize];
                if let Err(error) = self.maker.set(&mut object, name, value, *want) {
                    self.failure = Failure::Maker(error);
                    return None;
                }
                used += 1;
            }
            self.reader.go_to(pos);
        }
        loop {
            self.reader.space();
            if self.reader.takes(b'}') {
                break;
            }
            if count > 0 {
                fine!(self, self.reader.expect(b','));
                self.reader.space();
            }
            count += 1;
            let (hash, is_used) = self.member(spot, start - 1, &mut object, &mut nested, want)?;
            order = mix(order, hash);
            used += is_used as usize;
        }
        if count == 0 {
            return Some(ok!(self, self.maker.empty(want)));
        }
        let end = self.reader.position();
        // No name may be there twice.
        if self.wants_lesson(spot, (order >> 32) as u32, count, want)
            && self.maker.count(&object) == used
        {
            self.learn(spot, start, end, want);
            self.reader.go_to(end);
        }
        Some(ok!(self, self.maker.finish(object, want)))
    }

    /// Reads the name of a member and goes on to its value. Returns where the name starts and
    /// ends, and whether there are escapes in it.
    #[inline(always)]
    fn name(&mut self) -> Option<(usize, usize, bool)> {
        let start = self.reader.position() + 1;
        if let Some(window) = self.reader.window(start - 1) {
            let look = Look::new(self.reader.simd(), window, 0);
            let quote = bits(look.behind.simd_eq(b'"'));
            let other = scan::specials(self.reader.simd(), look.behind);
            let is_plain = quote != 0 && other & (quote ^ quote.wrapping_sub(1)) == 0;
            let len = quote.trailing_zeros() as usize % 32;
            if look.first == b'"' && is_plain && window[len + 2] == b':' {
                let end = start + len;
                if window[len + 3] > b' ' {
                    self.reader.go_to(end + 2);
                    return Some((start, end, false));
                }
                if window[len + 3] == b' ' && window[len + 4] > b' ' {
                    self.reader.go_to(end + 3);
                    return Some((start, end, false));
                }
            }
        }
        let place = fine!(self, self.reader.member());
        Some((start, place.after() - 1, place.has_escapes()))
    }

    /// What is wanted of the member whose name is at these places, in the object at `pos`.
    #[inline(always)]
    fn wanted(
        &mut self,
        pos: usize,
        object: M::Want,
        start: usize,
        end: usize,
        escapes: bool,
    ) -> Option<M::Want> {
        let want = if escapes {
            self.escaped_member(object, start)?
        } else {
            let name = self.reader.bytes(start, end).unwrap_or_default();
            ok!(self, self.maker.member(object, name))
        };
        if self.maker.depends(want) { self.decide(pos, object, want) } else { Some(want) }
    }

    /// The same if there are escapes in the name.
    #[cold]
    #[inline(never)]
    fn escaped_member(&mut self, object: M::Want, start: usize) -> Option<M::Want> {
        self.reader.simd().vectorize(
            #[inline(always)]
            || self.escaped_member_here(object, start),
        )
    }

    #[inline(always)]
    fn escaped_member_here(&mut self, object: M::Want, start: usize) -> Option<M::Want> {
        let Memory { scratch, .. } = &mut *self.memory;
        match resolve(self.reader.simd(), self.reader.text(), start, scratch) {
            Ok(resolved) => Some(ok!(self, self.maker.member(object, &scratch[..resolved.len]))),
            Err(error) => self.scan_error(error),
        }
    }

    /// Reads a member of the object at `pos`. Returns the hash of its name, and whether it is used.
    #[inline(always)]
    fn member(
        &mut self,
        spot: u32,
        pos: usize,
        object: &mut M::Object,
        nested: &mut usize,
        want: M::Want,
    ) -> Option<(u64, bool)> {
        let (start, end, escapes) = self.name()?;
        let want = self.wanted(pos, want, start, end, escapes)?;
        let name = self.reader.bytes(start, end).unwrap_or_default();
        let hash = hash(name);
        // If the names are always new, this is a map, and all its values are alike.
        let looks = self.memory.spots[spot as usize].names.looks();
        let first = if looks { name.first().copied().unwrap_or(0) } else { b'0' };
        let inside = inside(spot, first, hash, *nested) as usize;
        let next = self.reader.bytes(self.reader.position(), self.reader.position() + 1);
        *nested += matches!(next, Some(b"{" | b"[")) as usize;
        let mut luck = self.memory.spots[inside].luck;
        let value = self.next_value(inside as u32, &mut luck, want)?;
        self.memory.spots[inside].luck = luck;
        if !self.maker.uses(want) {
            return Some((hash, false));
        }
        if !looks || escapes || name.len() > LONGEST {
            let name = if escapes {
                let scratch = &mut self.memory.scratch;
                match resolve(self.reader.simd(), self.reader.text(), start, scratch) {
                    Ok(resolved) => &scratch[..resolved.len],
                    Err(error) => return self.scan_error(error),
                }
            } else {
                name
            };
            let name = ok!(self, self.maker.name(name, false, want));
            ok!(self, self.maker.set(object, &name, value, want));
            return Some((hash, true));
        }
        let simd = self.reader.simd();
        let entry = &mut self.memory.names[hash as usize % NAMES];
        let is_known = entry.is(simd, self.reader.text(), start, end);
        self.memory.spots[spot as usize].names.found(is_known);
        if !is_known {
            entry.name = Some(ok!(self, self.maker.name(name, false, want)));
            entry.len = name.len();
            entry.text = [0; LONGEST];
            entry.text[..name.len()].copy_from_slice(name);
        }
        if let Some(name) = &entry.name {
            ok!(self, self.maker.set(object, name, value, want));
        }
        Some((hash, true))
    }

    /// Is it worth the time to write down what an object like this looks like?
    #[inline(always)]
    fn wants_lesson(&mut self, spot: u32, order: u32, count: usize, want: M::Want) -> bool {
        let spot = &mut self.memory.spots[spot as usize];
        if spot.want != want {
            // Some object inside of this one has needed the place for something else.
            return false;
        }
        spot.objects += 1;
        // This one alone is not, and there is nothing to learn if they are all different.
        let is_known = spot.recent.contains(&order);
        let place = spot.objects as usize % spot.recent.len();
        spot.recent[place] = order;
        let wants = is_known
            && spot.lessons < 8 + spot.objects / 8
            && (1..=MOST_MEMBERS).contains(&count)
            && self.memory.steps.len() <= MOST_STEPS;
        spot.lessons += wants as u32;
        wants
    }

    /// Writes down what the object between these places looks like. Gives up if there is
    /// something unusual in it.
    #[cold]
    #[inline(never)]
    fn learn(&mut self, spot: u32, start: usize, end: usize, want: M::Want) -> Option<()> {
        self.reader.simd().vectorize(
            #[inline(always)]
            || self.learn_here(spot, start, end, want),
        )
    }

    #[inline(always)]
    fn learn_here(&mut self, spot: u32, start: usize, end: usize, want: M::Want) -> Option<()> {
        let text = self.reader.text();
        let (mut names, mut legs, mut same) = (Vec::new(), Vec::new(), Vec::new());
        let (mut from, mut nested) = (start, 0);
        self.reader.go_to(start);
        loop {
            self.reader.space();
            if self.reader.takes(b'}') {
                break;
            }
            if !names.is_empty() {
                self.reader.expect(b',').ok()?;
                self.reader.space();
            }
            let at = self.reader.position() + 1;
            let name = self.reader.place(at - 1)?;
            if name.has_escapes() {
                return None;
            }
            let raw = text.get(at..at + name.length()?)?;
            let value = after_colon(text, name.after())?;
            let place = self.reader.place(value)?;
            let after = place.after();
            let want = self.maker.member(want, raw).ok()?;
            if self.maker.depends(want) {
                // Another object can start in the same way and have other members after that.
                return None;
            }
            let stays = place.length().is_some_and(|length| length <= LONG);
            same.push((stays && self.maker.stays(want)).then(|| text[value..after].into()));
            legs.push(text[from..value].to_vec());
            let name = self.maker.name(raw, true, want).ok()?;
            let hash = hash(raw);
            let inside = inside(spot, raw.first().copied().unwrap_or(0), hash, nested);
            nested += place.length().is_none() as usize;
            names.push(Known { name, hash, inside, want });
            from = after;
            self.reader.go_to(after);
        }
        legs.push(text[from..end].to_vec());
        if legs.iter().any(|leg| leg.len() > LONG) {
            return None;
        }
        // How much of it is like the shapes that are known here?
        let (mut like, mut most) = (NONE, 0);
        for other in self.memory.shapes_at(spot) {
            let known = &self.memory.shapes[other as usize];
            let steps = known.plain..known.plain + known.nodes.len() as u32;
            let same = steps.zip(&legs).take_while(|(at, leg)| self.memory.text(*at) == **leg);
            let count = same.count();
            if count > most {
                (like, most) = (other, count);
            }
        }
        if most == legs.len() {
            return None;
        }
        let known = self.memory.shapes.get(like as usize).map(|known| known.nodes.clone());
        let nodes = (0..legs.len()).map(|i| match &known {
            _ if i == 0 => 0,
            Some(known) if i <= most => known[i],
            _ => {
                self.memory.nodes += 1;
                self.memory.nodes
            }
        });
        let shape = Shape {
            nodes: nodes.collect(),
            names: names.into(),
            same,
            model: None,
            plain: NONE,
            first: NONE,
            other: NONE,
            looks: LOOKS,
            uses: 0,
            misses: 0,
        };
        self.memory.add_shape(spot, &legs, shape);
        Some(())
    }

    /// Finds out which values stay the same.
    #[cold]
    #[inline(never)]
    fn review(
        &mut self,
        shape: u32,
        spot: u32,
        start: usize,
        object: &M::Object,
        want: M::Want,
    ) -> Option<()> {
        self.reader.simd().vectorize(
            #[inline(always)]
            || self.review_here(shape, spot, start, object, want),
        )
    }

    #[inline(always)]
    fn review_here(
        &mut self,
        shape: u32,
        spot: u32,
        start: usize,
        object: &M::Object,
        want: M::Want,
    ) -> Option<()> {
        if self.memory.spots[spot as usize].shape != shape {
            // This is an older version, or there was another shape at this place meanwhile.
            return None;
        }
        let known = &mut self.memory.shapes[shape as usize];
        if known.looks == 0 {
            known.misses += 1;
            if known.misses < 4 + known.uses / 16 {
                return None;
            }
        }
        // Compare all values with what they have been so far.
        let end = self.reader.position();
        let mut pos = start;
        let mut same = known.same.clone();
        for (i, same) in same.iter_mut().enumerate() {
            let step = &self.memory.steps[known.plain as usize + i];
            pos += step.chunks as usize * CHUNK + step.len as usize;
            let after = self.reader.place(pos)?.after();
            if same.as_deref() != self.reader.bytes(pos, after) {
                *same = None;
            }
            pos = after;
        }
        self.reader.go_to(end);
        if known.looks > 1 {
            // Nothing has been left out of any object yet, so this can change.
            (known.looks, known.same) = (known.looks - 1, same);
        } else if self.memory.steps.len() <= MOST_STEPS {
            (known.looks, known.misses) = (0, 0);
            self.settle(shape, spot, same, object, want).ok()?;
        }
        Some(())
    }

    /// Makes a better version of a shape, one that knows which values stay the same.
    ///
    /// The old version stays as it is, because there can be an object that has been read
    /// halfway with it.
    fn settle(
        &mut self,
        shape: u32,
        spot: u32,
        mut same: Vec<Option<Box<[u8]>>>,
        object: &M::Object,
        want: M::Want,
    ) -> Result<(), M::Error> {
        let memory = &mut *self.memory;
        let known = &memory.shapes[shape as usize];
        let (names, nodes, other) = (known.names.clone(), known.nodes.clone(), known.other);
        let count = names.len();
        let legs: Vec<_> = (0..=count).map(|i| memory.text(known.plain + i as u32)).collect();
        // The texts up to values that change, and the first member of each.
        let (mut texts, mut text, mut first) = (Vec::new(), Vec::new(), 0);
        for (i, leg) in legs.iter().enumerate() {
            text.extend_from_slice(leg);
            // There has to be room for this value and the next text.
            if text.len() > u8::MAX as usize * CHUNK - 2 * LONG && i < count {
                same[i] = None;
            }
            if let Some(Some(same)) = same.get(i) {
                text.extend_from_slice(same);
                continue;
            }
            texts.push((std::mem::take(&mut text), first, i));
            first = i + 1;
        }
        let stays = same.iter().flatten().count() > 0;
        let (mut model, mut change) = (self.maker.object(want)?, Vec::new());
        for (Known { name, want, .. }, same) in names.iter().zip(&same) {
            if !self.maker.uses(*want) {
                continue;
            }
            if same.is_none() {
                change.push((name, *want));
            }
            let value = same.as_ref().and_then(|_| self.maker.get(object, name, *want));
            let value = value.unwrap_or_else(|| self.maker.nothing());
            self.maker.set(&mut model, name, value, *want)?;
        }
        let model = Some(self.maker.model(model, &change, want));

        // The new version takes the place of the old one.
        let id = memory.shapes.len() as u32;
        let shape = Shape {
            names,
            nodes,
            same,
            model,
            plain: NONE,
            first: NONE,
            other: NONE,
            looks: 0,
            uses: 0,
            misses: 0,
        };
        memory.add_shape(spot, &legs, shape);
        memory.shapes[id as usize].other = other;
        if stays {
            let plain = memory.shapes[id as usize].plain;
            let start = memory.steps.len() as u32;
            for (k, (text, first, slot)) in texts.iter().enumerate() {
                let member = memory.steps[plain as usize + slot];
                let at = start + k as u32;
                let next = if member.ends { id } else { at + 1 };
                // If it is about one member only, there is no use in trying it again.
                let again = if first == slot { at } else { plain + *first as u32 };
                memory.add_step(text, Owner { plain: again, shape: id }, Step { next, ..member });
                memory.steps[plain as usize + slot].next = next;
            }
            memory.shapes[id as usize].first = start;
            memory.spots[spot as usize].step = start;
        }
        Ok(())
    }
}
