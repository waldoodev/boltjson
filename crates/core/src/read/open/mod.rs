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

// These have to be in front of the modules that use them.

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

mod ahead;
mod choice;
mod learn;
mod maker;
mod memory;
mod scalars;
mod steep;
mod walk;

use fearless_simd::prelude::*;
use fearless_simd::{Level, u8x32};

use crate::error::{Error, ErrorKind};
use crate::read::arrays::{Pack, read_array};
use crate::read::check::explain;
use crate::read::escapes::resolve;
use crate::read::open::ahead::{Looks, look_ahead};
use crate::read::open::memory::{
    FACTORS, Known, LONGEST, Luck, NAMES, Spot, inside, items, recycled, root,
};
use crate::read::open::steep::Unfinished;
use crate::read::reader::{Place, Reader, TAIL, WINDOW, put_short};
use crate::read::rows::{Fraction, Many};
use crate::read::{rows, scan};
use crate::simd::{Simd, best, bits, level, pick_simd};

pub use self::maker::{Ahead, Maker};
pub use self::memory::{Memory, hash};

/// So many values can be inside of each other.
pub(crate) const DEEPEST: usize = 1024;

/// Those that are inside of so many others are read in another way, see `steep`.
const STEEP: usize = 32;

/// Buffers for strings that are larger than this do not stay for the next document.
const MOST_KEPT: usize = 4 << 20;

/// The same for the values of lists and objects.
const MOST_VALUES: usize = 1 << 12;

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
}
