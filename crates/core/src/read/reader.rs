//! Walking through one JSON text.

use std::borrow::Cow;

use fearless_simd::prelude::*;
use fearless_simd::u8x32;

use crate::error::{Error, ErrorKind, Result};
use crate::read::FromJson;
use crate::read::arena::Arena;
use crate::read::escapes::unescape_into;
use crate::read::keys::Keys;
use crate::read::layout::{CHUNK, Layout, Leg, NONE, Then};
use crate::read::scan::{self, ScanError, Stop};
use crate::read::skip::{Seen, skip_container};

const VARIES: u8 = crate::read::layout::Step::VARIES;
use crate::simd::Simd;

/// Where in the text a value is. For strings, this is without the quotes.
///
/// The top bits of `end` tell what kind of value it is. They are clear for
/// numbers and such. Code for one kind can take its own bit away and use the
/// place: with any other kind, it would be far outside of the text.
#[derive(Clone, Copy, Debug, Default)]
pub struct Place {
    start: usize,
    end: usize,
}

impl Place {
    /// No value. A real one never starts and ends at 0.
    pub const NOWHERE: Place = Place { start: 0, end: 0 };
    const STRING: usize = 1 << (usize::BITS - 1);
    const ESCAPES: usize = 1 << (usize::BITS - 2);
    const NESTED: usize = 1 << (usize::BITS - 3);

    pub(crate) fn string(start: usize, end: usize, escapes: bool) -> Place {
        let kind = if escapes { Place::STRING | Place::ESCAPES } else { Place::STRING };
        Place { start, end: end | kind }
    }

    /// A number, `true`, `false` or `null`.
    pub(crate) fn scalar(start: usize, end: usize) -> Place {
        Place { start, end }
    }

    /// Where the text goes on after the value.
    pub(crate) fn after(self) -> usize {
        let end = self.end & !(Place::STRING | Place::ESCAPES | Place::NESTED);
        end + (self.end & Place::STRING != 0) as usize
    }

    /// Where the value starts, with its quote if it has one.
    fn first(self) -> usize {
        self.start - (self.end & Place::STRING != 0) as usize
    }

    /// Whether this is a string with escapes in it.
    #[inline(always)]
    pub(crate) fn has_escapes(self) -> bool {
        self.end & Place::ESCAPES != 0
    }

    /// The length of a string, a number or the like.
    pub(crate) fn length(self) -> Option<usize> {
        let end = self.end & !(Place::STRING | Place::ESCAPES);
        (self.end & Place::NESTED == 0).then(|| end - self.start)
    }

    /// Nothing was found.
    #[inline(always)]
    pub fn is_nowhere(self) -> bool {
        self.end == 0
    }

    /// The one that comes first in the text, if there are any.
    #[inline(always)]
    pub fn or(self, other: Place) -> Place {
        let is_later = other.is_nowhere() || self.start < other.start;
        if !self.is_nowhere() && is_later { self } else { other }
    }

    /// The text of a string as if there were no quotes around it.
    #[inline(always)]
    pub(crate) fn unquoted(self) -> Place {
        Place { start: self.start, end: self.end ^ Place::STRING }
    }
}

/// So many values can be inside of each other, if they are of types that can go on
/// like that forever. Without a limit, a document could use up the whole stack.
const DEEPEST: usize = 128;

/// How far the reader has got in an object.
pub struct Walk {
    /// The next step in the layout.
    at: u32,
    /// One bit for each member that has been found.
    found: u64,
}

/// Positions from here on stand for errors.
const FAILED: usize = usize::MAX - 1;

fn failure(end: usize) -> ScanError {
    if end == FAILED { ScanError::UnexpectedEnd } else { ScanError::ControlCharacter }
}

/// This much is looked at in one step: 32 bytes of text, the first byte of a
/// value and the first 32 bytes of a string. The rest saves some checks: with
/// this, any six-bit number is fine for the length of the text.
pub(crate) const WINDOW: usize = 64 + 33;
/// So much of the end of the text is kept with spaces after it.
pub(crate) const TAIL: usize = 128;

/// So many of the parts that were checked last are kept.
const PARTS: usize = 4;
/// Once there is less checked text than this ahead, some more gets checked.
const NEAR: usize = 1024;
/// Text is checked up to about here.
const AHEAD: usize = 2048;

/// Walks through one JSON text and hands out its values.
pub struct Reader<'a, S: Simd> {
    simd: S,
    text: &'a [u8],
    /// The same, but there can be spaces after it.
    room: &'a [u8],
    pos: usize,
    /// The text up to here is known to be UTF-8.
    checked: usize,
    /// The parts that were checked last, and where they start.
    ///
    /// Checking the text bit by bit, right before it is needed, means that all
    /// of it is in the fastest cache when the real work starts. And what has
    /// been here before, byte for byte, does not have to be checked at all.
    parts: [(usize, &'a str); PARTS],
    newest: usize,
    arena: Option<&'a Arena>,
    depth: usize,
    /// There is none until something large enough was stepped over.
    seen: Option<Seen>,
    /// The last bytes of the text with spaces after them. This way the walk goes on up to the end.
    /// `start` makes it.
    tail: Option<[u8; TAIL + WINDOW]>,
    /// Where they are in the text.
    tail_start: usize,
}

impl<'a, S: Simd> Reader<'a, S> {
    #[inline(always)]
    pub(crate) fn new(simd: S, text: &'a [u8], arena: Option<&'a Arena>) -> Self {
        Reader {
            simd,
            text,
            room: text,
            pos: 0,
            checked: 0,
            parts: [(0, ""); PARTS],
            newest: 0,
            arena,
            depth: 0,
            seen: None,
            tail: None,
            tail_start: text.len().saturating_sub(TAIL),
        }
    }

    /// Uses a copy of the text that has enough spaces after it. Then `start` is not needed.
    #[inline(always)]
    pub(crate) fn with_room(self, room: &'a [u8]) -> Self {
        Reader { room, ..self }
    }

    /// This comes before anything is read. It is not done above, because the reader can still move
    /// after that.
    #[inline(always)]
    pub(crate) fn start(&mut self) {
        let (text, tail) = (self.text, self.tail.insert([b' '; TAIL + WINDOW]));
        match text.last_chunk::<TAIL>() {
            Some(last) => tail[..TAIL].copy_from_slice(last),
            None => put_short(text, tail),
        }
    }

    /// The same for text that is known to be UTF-8 already.
    #[inline(always)]
    pub(crate) fn trusting(simd: S, text: &'a str, arena: Option<&'a Arena>) -> Self {
        let mut reader = Reader::new(simd, text.as_bytes(), arena);
        reader.parts[0] = (0, text);
        reader.checked = text.len();
        reader
    }

    /// Reads the whole document.
    ///
    /// Only here, the code for one kind of processor starts, and it gets nothing but an address. A
    /// processor has to wait if it copies something that was just written in smaller pieces, and
    /// for a small document that would be a good part of the time.
    #[inline(always)]
    pub(crate) fn document<T: FromJson<'a>>(&mut self, memo: &mut T::Memo) -> Result<T> {
        self.simd.vectorize(
            #[inline(always)]
            || self.document_here(memo),
        )
    }

    #[inline(always)]
    fn document_here<T: FromJson<'a>>(&mut self, memo: &mut T::Memo) -> Result<T> {
        self.start();
        self.space();
        let mut value = T::read_json(self, memo);
        if value.is_ok()
            && let Some(kind) = self.finish()
        {
            value = Err(self.error(kind));
        }
        value
    }

    /// Checks what comes after the value.
    #[inline(always)]
    fn finish(&mut self) -> Option<ErrorKind> {
        self.space();
        if self.pos != self.text.len() {
            return Some(ErrorKind::TrailingText);
        }
        (!self.check_to(self.text.len())).then_some(ErrorKind::NotUtf8)
    }

    /// Checks if the text up to `end` is UTF-8.
    #[inline(always)]
    pub(crate) fn check_to(&mut self, end: usize) -> bool {
        self.checked >= end || self.check_part(end)
    }

    /// Checks if the text up to about `goal` is UTF-8.
    #[cold]
    #[inline(never)]
    fn check_about(&mut self, goal: usize) -> bool {
        self.simd.vectorize(
            #[inline(always)]
            || self.check_about_here(goal),
        )
    }

    #[inline(always)]
    fn check_about_here(&mut self, goal: usize) -> bool {
        const LAST: usize = 64;
        let mut end = goal.min(self.text.len());
        if end < self.text.len() {
            // Best stop at a quote. Then no string is spread over two parts.
            let last = self.text.get(end - LAST..).and_then(|t| t.first_chunk::<LAST>());
            let quotes = last.map_or(0, |last| scan::quotes(self.simd, last));
            if quotes != 0 {
                end -= quotes.leading_zeros() as usize + 1;
            } else {
                // Or at least between two characters.
                while end > self.checked && self.text[end] & 0xC0 == 0x80 {
                    end -= 1;
                }
            }
        }
        self.check_to(end)
    }

    #[inline(never)]
    fn check_part(&mut self, end: usize) -> bool {
        let Ok(part) = simdutf8::basic::from_utf8(&self.text[self.checked..end]) else {
            return false;
        };
        self.newest = (self.newest + 1) % PARTS;
        self.parts[self.newest] = (self.checked, part);
        self.checked = end;
        true
    }

    /// The text from `start` to `end`, which must be known to be UTF-8.
    #[inline(always)]
    pub(crate) fn str(&mut self, start: usize, end: usize) -> Option<&'a str> {
        // Count the parts that start later. This way, there is no guessing.
        let part = |back: usize| self.parts[self.newest.wrapping_sub(back) % PARTS];
        let later = |back: usize| (start < part(back).0) as usize;
        let (from, part) = part(later(0) + later(1) + later(2));
        match part.get(start.wrapping_sub(from)..end.wrapping_sub(from)) {
            Some(s) => Some(s),
            None => self.other_str(start, end),
        }
    }

    /// The same for text that has not been checked yet, or a long time ago, or
    /// that is spread over two parts.
    #[cold]
    #[inline(never)]
    fn other_str(&mut self, start: usize, end: usize) -> Option<&'a str> {
        let bytes = self.text.get(start..end)?;
        if end > self.checked {
            self.check_about(self.pos + AHEAD);
            let (from, part) = self.parts[self.newest];
            if let Some(s) = part.get(start.wrapping_sub(from)..end.wrapping_sub(from)) {
                return Some(s);
            }
        }
        simdutf8::basic::from_utf8(bytes).ok()
    }

    #[inline(always)]
    pub(crate) fn simd(&self) -> S {
        self.simd
    }

    /// Where the reader is.
    #[inline(always)]
    pub fn position(&self) -> usize {
        self.pos
    }

    /// Continues at another place, where it has been before.
    #[inline(always)]
    pub fn go_to(&mut self, pos: usize) {
        self.pos = pos;
    }

    /// All of the text.
    #[inline(always)]
    pub(crate) fn text(&self) -> &'a [u8] {
        self.text
    }

    /// Continues further on, after text that is known to be ASCII. What comes before
    /// that must have been checked.
    #[cfg(target_arch = "x86_64")]
    #[inline(always)]
    pub(crate) fn go_on_at(&mut self, pos: usize) {
        self.checked = self.checked.max(pos);
        self.pos = pos;
    }

    /// Reads something that is one level further inside.
    #[inline(always)]
    pub(crate) fn deeper<T>(&mut self, read: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if self.depth == DEEPEST {
            return Err(self.error(ErrorKind::TooDeep));
        }
        self.depth += 1;
        let value = read(self);
        self.depth -= 1;
        value
    }

    #[cold]
    #[inline(never)]
    pub(crate) fn error(&self, kind: ErrorKind) -> Error {
        // The walk can end up in the spaces that it puts after the text.
        Error { kind, position: self.pos.min(self.text.len()) }
    }

    /// For places where a value of the right type should have started or ended.
    #[cold]
    #[inline(never)]
    pub(crate) fn unexpected(&self) -> Error {
        let kind = match self.text.get(self.pos) {
            None => ErrorKind::UnexpectedEnd,
            Some(b'"' | b'{' | b'[' | b't' | b'f' | b'n' | b'-' | b'0'..=b'9') => {
                ErrorKind::WrongType
            }
            Some(_) => ErrorKind::Syntax,
        };
        self.error(kind)
    }

    #[cold]
    #[inline(never)]
    pub(crate) fn scan_error(&self, error: ScanError) -> Error {
        self.error(match error {
            ScanError::UnexpectedEnd => ErrorKind::UnexpectedEnd,
            ScanError::ControlCharacter => ErrorKind::ControlCharacter,
            ScanError::Syntax => ErrorKind::Syntax,
            ScanError::NotUtf8 => ErrorKind::NotUtf8,
            ScanError::NoMemory => ErrorKind::NoMemory,
        })
    }

    /// The next byte, or 0 at the end. A real 0 is not valid outside of strings.
    #[inline(always)]
    pub(crate) fn byte(&self) -> u8 {
        self.text.get(self.pos).copied().unwrap_or(0)
    }

    /// How many bytes there are up to the end.
    #[inline(always)]
    pub(crate) fn left(&self) -> usize {
        self.text.len().saturating_sub(self.pos)
    }

    /// The bytes from `start` to `end`.
    #[inline(always)]
    pub(crate) fn bytes(&self, start: usize, end: usize) -> Option<&'a [u8]> {
        self.text.get(start..end)
    }

    #[inline(always)]
    pub(crate) fn ahead<const LEN: usize>(&self, pos: usize) -> Option<&'a [u8; LEN]> {
        self.text.get(pos..)?.first_chunk()
    }

    #[inline(always)]
    pub(crate) fn window(&self, pos: usize) -> Option<&[u8; WINDOW]> {
        match self.room.get(pos..)?.first_chunk() {
            Some(window) => Some(window),
            None => self.last_window(pos),
        }
    }

    #[cold]
    #[inline(never)]
    fn last_window(&self, pos: usize) -> Option<&[u8; WINDOW]> {
        self.tail.as_ref()?.get(pos.checked_sub(self.tail_start)?..)?.first_chunk()
    }

    /// Steps over white space.
    #[inline(always)]
    pub(crate) fn space(&mut self) {
        if self.byte() <= b' ' {
            while let Some(bytes) = self.ahead::<32>(self.pos) {
                let v = u8x32::load_array_ref(self.simd, bytes);
                let white =
                    v.simd_eq(b' ') | v.simd_eq(b'\n') | v.simd_eq(b'\r') | v.simd_eq(b'\t');
                let count = (white.to_bitmask() as u32).trailing_ones() as usize;
                self.pos += count;
                if count < 32 {
                    return;
                }
            }
            while matches!(self.byte(), b' ' | b'\n' | b'\r' | b'\t') {
                self.pos += 1;
            }
        }
    }

    /// Steps over `byte`, which must come next.
    #[inline(always)]
    pub fn expect(&mut self, byte: u8) -> Result<()> {
        if self.byte() != byte {
            return Err(self.unexpected());
        }
        self.pos += 1;
        Ok(())
    }

    /// Steps over `byte` if it comes next.
    #[inline(always)]
    pub(crate) fn takes(&mut self, byte: u8) -> bool {
        let is_next = self.byte() == byte;
        self.pos += is_next as usize;
        is_next
    }

    /// Steps over `null` if it comes next.
    #[inline(always)]
    pub(crate) fn takes_null(&mut self) -> bool {
        let is_next = self.ahead(self.pos) == Some(b"null");
        self.pos += if is_next { 4 } else { 0 };
        is_next
    }

    /// Goes to the item `count` of a list with a fixed length.
    #[inline(always)]
    pub fn item(&mut self, count: usize) -> Result<()> {
        self.space();
        if self.byte() == b']' {
            return Err(self.error(ErrorKind::WrongLength));
        }
        if count > 0 {
            self.expect(b',')?;
            self.space();
        }
        Ok(())
    }

    /// Goes to the end of such a list.
    #[inline(always)]
    pub fn items_end(&mut self) -> Result<()> {
        self.space();
        if self.byte() == b',' {
            return Err(self.error(ErrorKind::WrongLength));
        }
        self.expect(b']')
    }

    /// Reads the name of a member and goes on to its value.
    #[inline(always)]
    pub fn member(&mut self) -> Result<Place> {
        if self.byte() != b'"' {
            return Err(self.unexpected());
        }
        let name = self.plain_value()?;
        match after_colon(self.text, self.pos) {
            Some(value) => self.pos = value,
            None => {
                self.space();
                return Err(self.unexpected());
            }
        }
        Ok(name)
    }

    /// Steps over an object.
    pub fn object(&mut self) -> Result<()> {
        if self.byte() != b'{' {
            return Err(self.unexpected());
        }
        self.plain_value().map(|_| ())
    }

    /// Checks some more text if there is only little of it left that is known to be UTF-8.
    #[inline(always)]
    pub(crate) fn check_ahead(&mut self) -> Result<()> {
        if self.pos + NEAR > self.checked
            && self.checked < self.text.len()
            && !self.check_about(self.pos + AHEAD)
        {
            return Err(self.error(ErrorKind::NotUtf8));
        }
        Ok(())
    }

    /// Enters an object.
    #[inline(always)]
    pub fn enter(&mut self, keys: &'static Keys, layout: &mut Layout) -> Result<Walk> {
        self.expect(b'{')?;
        self.check_ahead()?;
        layout.start(keys);
        Ok(Walk { at: 0, found: 0 })
    }

    /// Walks on through an object and notes the places of the values that `keys`
    /// asks for. Stops at values that their own type has to read, and returns
    /// which member it is, or `None` after the end of the object.
    ///
    /// This is one function for all types, so it stays in the fastest cache.
    #[inline(never)]
    pub fn walk(
        &mut self,
        keys: &'static Keys,
        layout: &mut Layout,
        walk: &mut Walk,
        places: &mut [Place],
    ) -> Result<Option<usize>> {
        self.simd.vectorize(
            #[inline(always)]
            || self.walk_here(keys, layout, walk, places),
        )
    }

    #[inline(always)]
    fn walk_here(
        &mut self,
        keys: &'static Keys,
        layout: &mut Layout,
        walk: &mut Walk,
        places: &mut [Place],
    ) -> Result<Option<usize>> {
        let simd = self.simd;
        // The next step, and where the text belongs that it is about: right
        // after the last value.
        let (mut at, mut start) = (walk.at, self.pos);
        let mut found = walk.found;
        loop {
            let (steps, more) = (layout.steps.as_mut_slice(), layout.more.as_slice());
            while let Some(step) = steps.get_mut(at as usize) {
                let mut pos = start;
                if step.chunks != 0 && !self.same_chunks(&mut pos, more, step.more, step.chunks) {
                    at = step.other;
                    continue;
                }
                let Some(window) = self.window(pos) else {
                    break;
                };
                let here = u8x32::from_slice(simd, &window[..CHUNK]);
                let same = here.simd_eq(u8x32::load_array_ref(simd, &step.text));
                if same.to_bitmask() as u32 | step.spare != u32::MAX {
                    at = step.other;
                    continue;
                }
                let len = step.len as usize % 64;
                let slot = step.slot as usize;
                pos += len;
                if step.then != Then::Value {
                    match step.then {
                        // The value itself has to come next, not more space.
                        Then::Pause if window[len] <= b' ' => {
                            at = step.other;
                            continue;
                        }
                        Then::Pause => {
                            self.pos = pos;
                            *walk = Walk { at: step.next, found: step.found };
                            return Ok(Some(slot));
                        }
                        Then::End => {
                            self.pos = pos;
                            return Ok(None);
                        }
                        _ => {
                            self.pos = pos;
                            return self.leave_object(&mut step.luck);
                        }
                    }
                }

                // Many values always have the same length: dates, ids. So go on
                // with that one right away. The processor checks it on the side,
                // while the other way it has to wait for the text before it even
                // knows where the next value is.
                let length = step.length as usize % 32;
                let usual = 1u32 << length;
                let below = usual ^ (usual - 1);
                let place;
                if window[len] == b'"' {
                    let v = u8x32::from_slice(simd, &window[len + 1..len + 33]);
                    let quote = v.simd_eq(b'"').to_bitmask() as u32;
                    let other = scan::specials(simd, v);
                    pos += 1;
                    if ((quote ^ usual) | other) & below == 0 {
                        place = Place::string(pos, pos + length, false);
                        pos += length + 1;
                    } else {
                        step.length = VARIES;
                        // A quote, and nothing special before it?
                        if quote != 0 && other & (quote ^ (quote - 1)) == 0 {
                            let length = quote.trailing_zeros() as usize;
                            place = Place::string(pos, pos + length, false);
                            pos += length + 1;
                        } else {
                            let end = self.far_quote(pos);
                            if end >= FAILED {
                                break;
                            }
                            place = Place { start: pos, end: end | Place::STRING };
                            pos = place.after();
                        }
                    }
                } else if window[len] | 0x20 == b'{' {
                    let Ok(end) = self.skip(pos, &mut step.luck) else {
                        break;
                    };
                    place = Place { start: pos, end: end | Place::NESTED };
                    pos = end;
                } else {
                    let v = u8x32::from_slice(simd, &window[len..len + 32]);
                    let ends = scan::scalar_ends(simd, v);
                    if (ends ^ usual) & below == 0 {
                        place = Place { start: pos, end: pos + length };
                        pos += length;
                    } else {
                        let length = ends.trailing_zeros() as usize;
                        if length == 0 {
                            // More space, most likely.
                            at = step.other;
                            continue;
                        }
                        step.length = VARIES;
                        if length > 31 {
                            break;
                        }
                        place = Place { start: pos, end: pos + length };
                        pos += length;
                    }
                }
                if let Some(entry) = places.get_mut(slot) {
                    *entry = place;
                }
                found = step.found;
                at = step.next;
                start = pos;
            }

            // Something new. The search starts right after the last wanted value,
            // just as if nothing had been learned. So it always comes to the same
            // result, even if the text is broken.
            for place in places.iter().take(keys.len()) {
                self.pos = self.pos.max(place.after());
            }
            let Some(next) = self.search(keys, layout, &mut found)? else {
                return Ok(None);
            };
            at = if layout.steps.is_empty() { NONE } else { layout.entry(found, keys.all) };
            if keys.plain >> next & 1 == 0 {
                *walk = Walk { at, found };
                return Ok(Some(next));
            }
            let place = self.plain_value()?;
            if let Some(entry) = places.get_mut(next) {
                *entry = place;
            }
            start = self.pos;
        }
    }

    /// Does the same as `walk`, but takes one member after the other. This is for
    /// objects with more names than `Keys` can have, or where no others are allowed.
    /// All of `parts` but the last one have 64 names. `found` has the bits for each.
    #[inline(never)]
    pub fn walk_slowly(
        &mut self,
        parts: &[&'static Keys],
        strict: bool,
        found: &mut [u64],
        places: &mut [Place],
    ) -> Result<Option<usize>> {
        self.simd.vectorize(
            #[inline(always)]
            || loop {
                let is_first = self.text[self.pos - 1] == b'{';
                self.space();
                if self.takes(b'}') {
                    return Ok(None);
                }
                if !is_first {
                    self.expect(b',')?;
                    self.space();
                }
                let start = self.pos + 1;
                let name = self.member()?;
                let mut slot = None;
                for (i, (keys, found)) in parts.iter().zip(&mut *found).enumerate() {
                    if *found != keys.all
                        && let Some((k, _)) = keys.find(self.simd, self.text, start, *found)
                    {
                        *found |= 1 << k;
                        slot = Some((64 * i + k, keys.plain >> k & 1 == 1));
                        break;
                    }
                }
                match slot {
                    Some((slot, false)) => return Ok(Some(slot)),
                    Some((slot, true)) => {
                        let place = self.plain_value()?;
                        if let Some(entry) = places.get_mut(slot) {
                            *entry = place;
                        }
                    }
                    None if strict => return Err(self.unknown_member(name)),
                    None => {
                        self.plain_value()?;
                    }
                }
            },
        )
    }

    /// Goes to the value of the only member that `keys` asks for. After that value,
    /// `leave` steps over the rest of the object.
    #[inline(always)]
    pub fn go_to_member(
        &mut self,
        keys: &'static Keys,
        layout: &mut Layout,
        name: &'static str,
    ) -> Result<Walk> {
        let mut walk = self.enter(keys, layout)?;
        match self.walk(keys, layout, &mut walk, &mut [])? {
            Some(_) => Ok(walk),
            None => Err(self.error(ErrorKind::Missing(name))),
        }
    }

    #[inline(always)]
    pub fn leave(
        &mut self,
        keys: &'static Keys,
        layout: &mut Layout,
        mut walk: Walk,
    ) -> Result<()> {
        self.walk(keys, layout, &mut walk, &mut []).map(|_| ())
    }

    /// Finds the text of the member that tells which variant of an enum this is,
    /// and then goes back to the start of the object.
    #[inline(always)]
    pub fn tag(
        &mut self,
        keys: &'static Keys,
        layout: &mut Layout,
        name: &'static str,
    ) -> Result<Place> {
        let start = self.pos;
        self.go_to_member(keys, layout, name)?;
        let place = self.plain_value()?;
        self.pos = start;
        Ok(place)
    }

    /// Reads the name of a variant, which is either all there is, or the name of the
    /// only member of an object. Returns whether there is such an object.
    #[inline(always)]
    pub fn variant(&mut self) -> Result<(Place, bool)> {
        if self.byte() == b'"' {
            return Ok((self.plain_value()?, false));
        }
        self.expect(b'{')?;
        self.space();
        Ok((self.member()?, true))
    }

    /// Steps over the end of that object.
    #[inline(always)]
    pub fn variant_end(&mut self) -> Result<()> {
        self.space();
        self.expect(b'}')
    }

    #[cold]
    #[inline(never)]
    pub fn unknown_variant(&self, place: Place) -> Error {
        self.wrong_value(ErrorKind::UnknownVariant, place)
    }

    #[cold]
    #[inline(never)]
    pub fn unknown_member(&self, name: Place) -> Error {
        self.wrong_value(ErrorKind::UnknownMember, name)
    }

    /// None of the variants is like the value that comes next.
    #[cold]
    #[inline(never)]
    pub fn no_variant(&self) -> Error {
        self.error(ErrorKind::UnknownVariant)
    }

    /// Compares the first parts of a longer text and steps over them. These are `count` of
    /// `more`, from number `from` on.
    #[inline(always)]
    pub(crate) fn same_chunks(
        &self,
        pos: &mut usize,
        more: &[[u8; CHUNK]],
        from: u32,
        count: u8,
    ) -> bool {
        let (from, count) = (from as usize, count as usize);
        let end = *pos + count * CHUNK;
        let (Some(known), Some(here)) = (more.get(from..from + count), self.text.get(*pos..end))
        else {
            return false;
        };
        let mut differ = u8x32::splat(self.simd, 0);
        for (a, b) in here.as_chunks::<CHUNK>().0.iter().zip(known) {
            differ |= u8x32::load_array_ref(self.simd, a) ^ u8x32::load_array_ref(self.simd, b);
        }
        *pos = end;
        !scan::any_bit(self.simd, differ)
    }

    /// Finds the end of a longer string whose text starts at `start`. Sets
    /// `Place::ESCAPES` if there are escapes in it; `FAILED` and above are errors.
    #[inline(never)]
    fn far_quote(&self, start: usize) -> usize {
        self.simd.vectorize(
            #[inline(always)]
            move || match scan::string_end(self.simd, self.text, start) {
                Ok((end, escapes)) => end | if escapes { Place::ESCAPES } else { 0 },
                Err(_) => FAILED,
            },
        )
    }

    /// Finds out where the value at `pos` is, whatever it is.
    #[inline(always)]
    pub(crate) fn place(&mut self, pos: usize) -> Option<Place> {
        let text = self.text;
        match *text.get(pos)? {
            b'"' => {
                let (end, escapes) = scan::string_end(self.simd, text, pos + 1).ok()?;
                Some(Place::string(pos + 1, end, escapes))
            }
            b'{' | b'[' => {
                Some(Place { start: pos, end: self.skip(pos, &mut 1).ok()? | Place::NESTED })
            }
            _ => {
                let length = text[pos..].iter().take_while(|&&b| !scan::ends_scalar(b)).count();
                (length > 0).then_some(Place { start: pos, end: pos + length })
            }
        }
    }

    /// The same as `plain_value` for places where speed is not everything.
    #[inline(never)]
    pub(crate) fn plain_value_apart(&mut self) -> Result<Place> {
        self.simd.vectorize(
            #[inline(always)]
            || self.plain_value(),
        )
    }

    /// Finds out where the next value is and steps over it.
    #[inline(always)]
    pub fn plain_value(&mut self) -> Result<Place> {
        let Some(place) = self.place(self.pos) else {
            return Err(self.unexpected());
        };
        self.pos = place.after();
        Ok(place)
    }

    /// Searches for the next wanted member and writes down the way there.
    #[inline(never)]
    fn search(
        &mut self,
        keys: &'static Keys,
        layout: &mut Layout,
        found: &mut u64,
    ) -> Result<Option<usize>> {
        self.simd.vectorize(
            #[inline(always)]
            || {
                if *found == keys.all {
                    return self.leave_object(&mut 1);
                }
                let start = self.pos;
                let next = self.search_here(keys, *found)?;
                let before = *found;
                if let Some(next) = next {
                    *found |= 1 << next;
                }
                if layout.wants_lesson() {
                    let target = self.pos;
                    self.lesson(keys, layout, (start, target), next, before);
                    self.pos = target;
                }
                Ok(next)
            },
        )
    }

    /// Writes down the way from `start` to `target`, where the value of member
    /// `next` starts, or where the object ends. Only learns from proper JSON:
    /// the search is not that strict about what nobody asked for.
    #[inline(never)]
    fn lesson(
        &mut self,
        keys: &'static Keys,
        layout: &mut Layout,
        way: (usize, usize),
        next: Option<usize>,
        found: u64,
    ) {
        self.simd.vectorize(
            #[inline(always)]
            || self.lesson_here(keys, layout, way, next, found),
        )
    }

    #[inline(always)]
    fn lesson_here(
        &mut self,
        keys: &'static Keys,
        layout: &mut Layout,
        (start, target): (usize, usize),
        next: Option<usize>,
        found: u64,
    ) {
        const MOST: usize = 24;
        let text = self.text;
        // What nobody wants to know goes to the place after all others.
        let nobody = keys.len() as u8;
        let mut legs =
            [Leg { text: b"", then: Then::Value, slot: nobody, length: None, found }; MOST];
        let (mut count, mut from) = (0, start);
        self.pos = start;
        // There is a comma before each member but the first one.
        let mut comma = text[start - 1] != b'{';
        loop {
            self.space();
            if self.byte() == b'}' {
                if next.is_some() || self.pos + 1 != target {
                    return;
                }
                break;
            }
            if comma {
                if self.byte() != b',' {
                    return;
                }
                self.pos += 1;
                self.space();
            }
            comma = true;
            let key = self.pos;
            if self.byte() != b'"' {
                return;
            }
            let Some(key_end) = self.place(key).map(Place::after) else {
                return;
            };
            let Some(value) = after_colon(text, key_end) else {
                return;
            };
            if value >= target {
                if next.is_none() || value != target {
                    return;
                }
                break;
            }
            let Some(place) = self.place(value) else {
                return;
            };
            let end = place.after();
            if layout.changes(&text[key..key_end], &text[value..end]) {
                if count + 1 == MOST {
                    return;
                }
                legs[count].text = &text[from..value];
                legs[count].length = place.length();
                count += 1;
                from = end;
            }
            self.pos = end;
        }
        let last = &mut legs[count];
        last.text = &text[from..target];
        match next {
            Some(next) => {
                last.slot = next as u8;
                last.found |= 1 << next;
                if keys.plain >> next & 1 == 1 {
                    last.length = self.place(target).and_then(Place::length);
                } else {
                    last.then = Then::Pause;
                }
            }
            None => last.then = Then::End,
        }
        let first = layout.entry(found, keys.all);
        if first != NONE {
            layout.learn(first, &legs[..=count], keys.all);
        }
    }

    #[inline(always)]
    fn search_here(&mut self, keys: &'static Keys, found: u64) -> Result<Option<usize>> {
        let (simd, text) = (self.simd, self.text);
        if text[self.pos - 1] != b'{' {
            if self.byte() != b',' {
                self.space();
                if self.byte() == b'}' {
                    self.pos += 1;
                    return Ok(None);
                }
            }
            self.expect(b',')?;
        }
        let filter = keys.filter(found);
        let mut pos = self.pos;
        loop {
            let next = match scan::find_member(simd, text, pos, filter, keys.wide) {
                Ok(Stop::Key(quote)) => {
                    if let Some((next, after)) = keys.find(simd, text, quote + 1, found)
                        && let Some(value) = after_colon(text, after)
                    {
                        self.pos = value;
                        return Ok(Some(next));
                    }
                    // Not one of ours, or a string that is no key.
                    scan::string_end(simd, text, quote + 1).map(|(end, _)| end + 1)
                }
                Ok(Stop::Open(at)) => self.skip(at, &mut 1),
                Ok(Stop::End(end)) => {
                    self.pos = end;
                    return Ok(None);
                }
                Err(e) => Err(e),
            };
            pos = match next {
                Ok(pos) => pos,
                Err(e) => return Err(self.scan_error(e)),
            };
        }
    }

    /// Steps over the container at `at`, or over the rest of the object that
    /// goes on there. As long as there is `luck`, this looks for the same one
    /// among those that were here before.
    #[inline(always)]
    fn skip(&mut self, at: usize, luck: &mut u8) -> std::result::Result<usize, ScanError> {
        let look = *luck != 0;
        if look {
            let end = self.seen_before(at);
            if end != 0 {
                *luck = Seen::LUCK;
                // The same bytes have been checked before.
                if !self.check_to(at) {
                    return Err(ScanError::NotUtf8);
                }
                self.checked = self.checked.max(end);
                return Ok(end);
            }
            *luck -= 1;
        }
        let end = self.skip_far(at);
        if end >= FAILED {
            return Err(failure(end));
        }
        if look && !self.remember(at, end) {
            *luck = 0;
        }
        Ok(end)
    }

    /// The end of the container at `at` if the same one was here before, or 0.
    #[inline(never)]
    fn seen_before(&self, at: usize) -> usize {
        self.simd.vectorize(
            #[inline(always)]
            move || {
                let seen = self.seen.as_ref();
                seen.and_then(|seen| seen.find(self.simd, self.text, at)).unwrap_or(0)
            },
        )
    }

    /// Remembers the container that was stepped over if it is large enough. Returns whether it is.
    #[inline(never)]
    fn remember(&mut self, at: usize, end: usize) -> bool {
        let is_large = end - at >= Seen::LEAST;
        if is_large {
            self.seen.get_or_insert_with(Seen::new).add(self.text, at, end);
        }
        is_large
    }

    /// Steps over the container at `at`, or over the rest of an object if there
    /// is no bracket. Returns the position after it; `FAILED` and above are
    /// errors.
    ///
    /// With two arguments and one result everything stays in registers, and as
    /// a function of its own this gets machine code without compromises.
    #[inline(never)]
    fn skip_far(&self, at: usize) -> usize {
        self.simd.vectorize(
            #[inline(always)]
            move || {
                let text = self.text;
                let (start, object) = match text.get(at) {
                    Some(b'{') => (at + 1, true),
                    Some(b'[') => (at + 1, false),
                    _ => (at, true),
                };
                match skip_container(self.simd, text, start, object) {
                    Ok(end) => end,
                    Err(ScanError::ControlCharacter) => FAILED + 1,
                    Err(_) => FAILED,
                }
            },
        )
    }

    /// Goes to the end of an object from which nothing more is needed.
    #[inline(always)]
    fn leave_object(&mut self, luck: &mut u8) -> Result<Option<usize>> {
        if self.byte() != b',' {
            if self.text[self.pos - 1] == b'{' {
                // Nothing is wanted from this object at all.
                self.pos -= 1;
            } else {
                self.space();
                if self.byte() != b',' {
                    self.expect(b'}')?;
                    return Ok(None);
                }
            }
        }
        match self.skip(self.pos, luck) {
            Ok(end) => {
                self.pos = end;
                Ok(None)
            }
            Err(e) => Err(self.scan_error(e)),
        }
    }

    /// What is wrong with a value that cannot be converted.
    #[cold]
    #[inline(never)]
    pub fn wrong(&self, place: Place) -> Error {
        if place.is_nowhere() {
            return self.error(ErrorKind::Missing(""));
        }
        self.wrong_value(ErrorKind::WrongType, place)
    }

    /// The same for a value of the right type.
    #[cold]
    #[inline(never)]
    pub(crate) fn wrong_value(&self, kind: ErrorKind, place: Place) -> Error {
        Error { kind, position: place.first() }
    }

    /// Names the member that an error is about.
    #[cold]
    #[inline(never)]
    pub fn name_missing(&self, error: Error, name: &'static str) -> Error {
        match error.kind {
            ErrorKind::Missing("") => self.error(ErrorKind::Missing(name)),
            _ => error,
        }
    }

    /// The text of a number, `true`, `false` or `null`, and where it starts.
    #[inline(always)]
    pub(crate) fn scalar(&self, place: Place) -> Option<(usize, &'a [u8])> {
        Some((place.start, self.bytes(place.start, place.end)?))
    }

    /// The text of a string, unless there are escapes in it.
    #[inline(always)]
    pub(crate) fn simple_string(&mut self, place: Place) -> Option<&'a str> {
        self.str(place.start, place.end ^ Place::STRING)
    }

    /// The text of a string with escapes, after resolving them.
    #[inline(never)]
    pub(crate) fn resolve(&mut self, place: Place, borrow: bool) -> Result<Cow<'a, str>> {
        self.simd.vectorize(
            #[inline(always)]
            || {
                let kind = Place::STRING | Place::ESCAPES;
                let Some(raw) = self.str(place.start, place.end ^ kind) else {
                    return Err(self.wrong(place));
                };
                let next_slash = |at| scan::next_slash(self.simd, raw.as_bytes(), at);
                let resolved = match self.arena {
                    Some(arena) if borrow => arena.unescape(raw, next_slash).map(Cow::Borrowed),
                    _ => {
                        let mut out = String::with_capacity(raw.len());
                        unescape_into(raw, &mut out, next_slash).map(|()| Cow::Owned(out))
                    }
                };
                resolved.ok_or(Error { kind: ErrorKind::Syntax, position: place.start })
            },
        )
    }
}

/// Copies a text of up to `TAIL` bytes to a place that is full of spaces.
#[inline(always)]
pub(crate) fn put_short(text: &[u8], out: &mut [u8; TAIL + WINDOW]) {
    /// Texts from `N` to `2 * N` bytes: the first ones and the last ones. Some can be in both.
    #[inline(always)]
    fn put<const N: usize>(text: &[u8], out: &mut [u8; TAIL + WINDOW]) -> bool {
        let (Some(first), Some(last)) = (text.first_chunk::<N>(), text.last_chunk::<N>()) else {
            return false;
        };
        let at = (text.len() - N) % (TAIL + 1);
        out[..N].copy_from_slice(first);
        out[at..at + N].copy_from_slice(last);
        true
    }
    const { assert!(TAIL == 2 * 64) };
    if put::<64>(text, out) || put::<32>(text, out) || put::<16>(text, out) || put::<8>(text, out) {
        return;
    }
    // All eight bytes will be read at once, so they are written at once as well.
    const SPACES: u64 = u64::from_le_bytes([b' '; 8]);
    let word = text.iter().rev().fold(SPACES, |word, &byte| word << 8 | byte as u64);
    out[..8].copy_from_slice(&word.to_le_bytes());
}

/// Finds the value that follows a key. `at` is right after its closing quote.
/// If the text ends after the colon, this is where it ends.
#[inline(always)]
pub(crate) fn after_colon(text: &[u8], at: usize) -> Option<usize> {
    match text.get(at..)? {
        [b':', b' ', value, ..] if *value > b' ' => Some(at + 2),
        [b':', value, ..] if *value > b' ' => Some(at + 1),
        rest => {
            let white = |b: &u8| matches!(b, b' ' | b'\n' | b'\r' | b'\t');
            let colon = rest.iter().position(|b| !white(b))?;
            if rest[colon] != b':' {
                return None;
            }
            let rest = &rest[colon + 1..];
            let value = rest.iter().position(|b| !white(b)).unwrap_or(rest.len());
            Some(at + colon + 1 + value)
        }
    }
}
